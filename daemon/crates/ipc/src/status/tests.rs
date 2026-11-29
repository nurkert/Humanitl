//! Die Zusagen von `Sessions` an einer Quelle, die der Test in der Hand hat:
//! zusammenfassen, nur das Neueste, die Größe, `revision`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use humanitl_config::{AgentSource, AskMode, MinIsolation, Origin};
use humanitl_core::Diagnostic;
use prost::Message as _;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tokio_stream::StreamExt as _;

use super::snapshot::{
    AgentFacts, FolderFacts, Hold, Holding, Inputs, LayerCount, LayerFacts, Outcomes, SessionFacts,
    build,
};
use super::{StatusService, StatusSource, Wakes};
use crate::v1;

pub(crate) const SESSION: &str = "018f0000-0000-7000-8000-00000000a144";

/// Eine Sitzung mit `holds` gehaltenen Anfragen, deren Zahl der Test setzt.
struct Counted {
    holds: AtomicU32,
    wake: broadcast::Sender<v1::FlowEvent>,
    flows: Mutex<Vec<v1::FlowSummary>>,
}

impl Counted {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            holds: AtomicU32::new(0),
            wake: broadcast::channel(4096).0,
            flows: Mutex::new(Vec::new()),
        })
    }

    fn set(&self, holds: u32) {
        self.holds.store(holds, Ordering::SeqCst);
        let _ = self.wake.send(v1::FlowEvent::default());
    }
}

/// Eine laufende Sitzung ohne Besonderheiten.
pub(crate) fn facts() -> SessionFacts {
    SessionFacts {
        sandbox: v1::sandbox_event::Status {
            state: v1::SandboxState::Running as i32,
            sandbox_id: "018f0000-0000-7000-8000-00000000b144".to_owned(),
            session_id: SESSION.to_owned(),
            backend: "platform".to_owned(),
            isolation_level: v1::IsolationLevel::Namespaces as i32,
            sandbox_mode: "direct".to_owned(),
            work_mode: "rw".to_owned(),
            ask_mode: "ui".to_owned(),
            terminal_clients: 1,
            ..v1::sandbox_event::Status::default()
        },
        project_id: String::new(),
        project_dir: "/home/someone/project".to_owned(),
        origins: BTreeMap::new(),
        beneath: BTreeMap::new(),
        min_isolation: MinIsolation::Namespaces,
        floor_met: true,
        agent: AgentFacts {
            id: "claude".to_owned(),
            source: AgentSource::Host,
            source_key: String::new(),
            locked_by: None,
            version: None,
        },
        folder: FolderFacts {
            working_copy: false,
            read_only: false,
            notice: None,
        },
        ask_mode: AskMode::Ui,
        timeout_secs: 300,
        detached_at: None,
        layers: Vec::new(),
        llm_host: None,
    }
}

impl StatusSource for Counted {
    fn sessions(&self) -> Vec<SessionFacts> {
        vec![facts()]
    }

    fn holding(&self) -> Holding {
        let count = self.holds.load(Ordering::SeqCst);
        Holding {
            holds: (0..count)
                .map(|index| Hold {
                    flow_id: format!("flow-{index:03}"),
                    session_id: SESSION.to_owned(),
                    deadline: SystemTime::UNIX_EPOCH + Duration::from_secs(u64::from(index) + 1),
                })
                .collect(),
            queue_bytes: u64::from(count) * 10,
        }
    }

    fn outcomes(&self, session_id: &str, detached: Option<SystemTime>) -> Outcomes {
        Outcomes::from_flows(&self.flows.lock().unwrap(), session_id, detached)
    }

    fn paused(&self) -> bool {
        false
    }

    fn problems(&self) -> Vec<Diagnostic> {
        Vec::new()
    }

    fn version(&self) -> String {
        "0.0.0-test".to_owned()
    }

    fn wakes(&self) -> Wakes {
        Wakes::Wire(self.wake.subscribe())
    }
}

fn snapshot_of(event: &v1::SessionsEvent) -> Option<&v1::SessionStatus> {
    match event.event.as_ref()? {
        v1::sessions_event::Event::Snapshot(status) => Some(status),
        _ => None,
    }
}

fn holds_in(status: &v1::SessionStatus) -> u32 {
    status.holds.as_ref().map_or(0, |holds| holds.count)
}

/// 100 Ereignisse in 100 ms ergeben höchstens einen Schnappschuss je 250 ms,
/// und der letzte ist vollständig. Mutationsbeweis: Wer jede Änderung sofort
/// schickt (`MIN_GAP` auf null), macht diesen Test rot.
#[tokio::test(start_paused = true)]
async fn a_burst_is_coalesced_to_four_per_second_and_the_last_is_complete() {
    let source = Counted::new();
    let service = StatusService::new();
    let mut stream = service.answer(
        Arc::clone(&source) as Arc<dyn StatusSource>,
        v1::SessionsRequest {
            session_ids: Vec::new(),
            follow: true,
        },
    );
    let received: Arc<Mutex<Vec<(Instant, u32)>>> = Arc::default();
    let reader = {
        let received = Arc::clone(&received);
        tokio::spawn(async move {
            while let Some(event) = stream.next().await {
                if let Some(status) = snapshot_of(&event) {
                    received
                        .lock()
                        .unwrap()
                        .push((Instant::now(), holds_in(status)));
                }
            }
        })
    };
    // Der erste Stand ist da, bevor der Schwall beginnt.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let start = Instant::now();
    for holds in 1..=100 {
        source.set(holds);
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert!(Instant::now() - start <= Duration::from_millis(110));
    tokio::time::sleep(Duration::from_secs(2)).await;
    reader.abort();

    let received = received.lock().unwrap().clone();
    assert!(
        received.len() >= 2,
        "the first state and the burst: {received:?}"
    );
    for pair in received.windows(2) {
        assert!(
            pair[1].0 - pair[0].0 >= Duration::from_millis(250),
            "two snapshots closer than 250 ms: {received:?}"
        );
    }
    let burst: Vec<&(Instant, u32)> = received.iter().filter(|(at, _)| *at >= start).collect();
    assert!(
        burst.len() <= 2,
        "100 events within 100 ms give at most one snapshot per 250 ms: {received:?}"
    );
    assert_eq!(
        received.last().map(|(_, holds)| *holds),
        Some(100),
        "the last snapshot carries the newest state: {received:?}"
    );
}

/// Ein Abonnent, der zwei Sekunden nicht liest, bekommt danach den neuesten
/// Stand und keinen Rückstand.
#[tokio::test(start_paused = true)]
async fn a_subscriber_that_does_not_read_gets_the_newest_not_a_backlog() {
    let source = Counted::new();
    let service = StatusService::new();
    let mut stream = service.answer(
        Arc::clone(&source) as Arc<dyn StatusSource>,
        v1::SessionsRequest {
            session_ids: vec![SESSION.to_owned()],
            follow: true,
        },
    );
    let first = stream.next().await.unwrap();
    assert_eq!(holds_in(snapshot_of(&first).unwrap()), 0);
    let daemon = stream.next().await.unwrap();
    assert!(matches!(
        daemon.event,
        Some(v1::sessions_event::Event::Daemon(_))
    ));

    for holds in 1..=20 {
        source.set(holds);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;

    let next = stream.next().await.unwrap();
    let status = snapshot_of(&next).expect("a snapshot comes first");
    assert_eq!(holds_in(status), 20, "the newest state, not the oldest");
    assert!(status.revision > 1);
    // Danach wartet höchstens der Stand des Diensts, kein weiterer der
    // Sitzung.
    let rest = tokio::time::timeout(Duration::from_millis(100), async {
        let mut rest = Vec::new();
        while let Some(event) = stream.next().await {
            rest.push(event);
        }
        rest
    })
    .await
    .unwrap_or_default();
    assert!(
        rest.iter().all(|event| snapshot_of(event).is_none()),
        "no backlog of older snapshots: {rest:?}"
    );
}

/// Ohne `follow` je Sitzung ein Schnappschuss und einmal der Dienst, dann
/// das Ende; `revision` steigt nur mit dem Inhalt.
#[tokio::test]
async fn without_follow_one_snapshot_one_daemon_and_the_end() {
    let source = Counted::new();
    let service = StatusService::new();
    let ask = || {
        service.answer(
            Arc::clone(&source) as Arc<dyn StatusSource>,
            v1::SessionsRequest::default(),
        )
    };
    let events: Vec<v1::SessionsEvent> = ask().collect().await;
    assert_eq!(events.len(), 2, "{events:?}");
    let first = snapshot_of(&events[0]).unwrap().clone();
    assert!(matches!(
        events[1].event,
        Some(v1::sessions_event::Event::Daemon(_))
    ));
    assert!(first.server_time.is_some());

    let again: Vec<v1::SessionsEvent> = ask().collect().await;
    assert_eq!(
        snapshot_of(&again[0]).unwrap().revision,
        first.revision,
        "the same content keeps its revision"
    );
    source.set(1);
    let changed: Vec<v1::SessionsEvent> = ask().collect().await;
    assert_eq!(
        snapshot_of(&changed[0]).unwrap().revision,
        first.revision + 1
    );
}

/// Ein Schnappschuss mit jedem Feld bleibt unter 4 KiB.
#[test]
fn a_snapshot_with_every_field_stays_under_four_kib() {
    let facts = full_facts();
    let status = build(&Inputs {
        facts: &facts,
        holding: &full_holding(),
        outcomes: &Outcomes::from_flows(&[blocked_flow()], SESSION, Some(SystemTime::UNIX_EPOCH)),
        paused: true,
        layers: &full_counts(),
        now: SystemTime::now(),
    });
    assert!(status.last_block.is_some());
    assert!(status.model_server.is_some());
    assert_eq!(status.changes.len(), 2);
    assert!(
        status
            .expiries
            .as_ref()
            .is_some_and(|expiries| expiries.since_detach.is_some())
    );
    let size = status.encoded_len();
    assert!(size < 4096, "a full snapshot is {size} bytes");
}

fn long(prefix: &str) -> String {
    format!("{prefix}-{}", "x".repeat(60))
}

fn notice(code: &str) -> v1::Diagnostic {
    v1::Diagnostic {
        code: code.to_owned(),
        severity: v1::Severity::Warning as i32,
        title: "a title of usual length".to_owned(),
        why: "x".repeat(240),
        ..v1::Diagnostic::default()
    }
}

/// Eine Sitzung, in der jedes Feld gesetzt ist, mit langen Werten.
fn full_facts() -> SessionFacts {
    let mut facts = facts();
    facts.project_id = "018f0000-0000-7000-8000-00000000c144".to_owned();
    facts.project_dir = format!("/home/someone/{}", "p".repeat(120));
    facts.sandbox.llm_server = Some(v1::LlmServerChoice {
        name: long("server"),
        ..v1::LlmServerChoice::default()
    });
    facts.sandbox.llm_endpoint = "http://192.168.1.50:11434".to_owned();
    facts.sandbox.llm = Some(notice("LLM_001"));
    facts.folder.notice = Some(notice("SANDBOX_033"));
    facts.sandbox.cloud_inference = Some(v1::CloudInference {
        agent: "claude".to_owned(),
        provider: "api.anthropic.com".to_owned(),
        acknowledged: true,
        notice: Some(notice("LLM_010")),
    });
    facts.sandbox.started_at = Some(crate::convert::timestamp(SystemTime::now()));
    facts.sandbox.terminal_clients = 0;
    facts.detached_at = Some(SystemTime::now());
    facts.llm_host = Some("192.168.1.50".to_owned());
    facts.agent.version = Some("2.1.3".to_owned());
    facts.agent.source = AgentSource::Depot;
    facts.agent.locked_by = Some(long("policy"));
    facts.origins.insert(
        "hold.ask_mode".to_owned(),
        Origin::Policy(long("company-policy")),
    );
    facts.origins.insert(
        "sandbox.min_isolation".to_owned(),
        Origin::ProfileGlobal(long("profile")),
    );
    facts.origins.insert(
        "sandbox.mode".to_owned(),
        Origin::ProfileProject(long("/repo").into()),
    );
    facts.layers = vec![
        LayerFacts {
            key: "run".to_owned(),
            dir: None,
            reviewable: false,
            from_session_id: String::new(),
        },
        LayerFacts {
            key: "earlier".to_owned(),
            dir: None,
            reviewable: true,
            from_session_id: SESSION.to_owned(),
        },
    ];
    facts
}

fn full_counts() -> [LayerCount; 2] {
    [
        LayerCount {
            count: 10_000,
            truncated: true,
            since: Some(SystemTime::now()),
        },
        LayerCount {
            count: 42,
            truncated: false,
            since: Some(SystemTime::now()),
        },
    ]
}

fn full_holding() -> Holding {
    Holding {
        holds: vec![Hold {
            flow_id: "018f0000-0000-7000-8000-00000000d144".to_owned(),
            session_id: SESSION.to_owned(),
            deadline: SystemTime::now(),
        }],
        queue_bytes: u64::MAX,
    }
}

fn blocked_flow() -> v1::FlowSummary {
    v1::FlowSummary {
        flow_id: "018f0000-0000-7000-8000-00000000e144".to_owned(),
        session_id: SESSION.to_owned(),
        received_at: Some(crate::convert::timestamp(SystemTime::now())),
        authority: Some(v1::Authority {
            host: format!("{}.example.org", "h".repeat(200)),
            ..v1::Authority::default()
        }),
        decision: v1::DecisionKind::TimedOut as i32,
        block_reason: v1::BlockReason::Timeout as i32,
        send_refusal: Some(notice("HOLD_004")),
        ..v1::FlowSummary::default()
    }
}

/// Hält der Bau nicht, endet der Strom von `follow`, statt für immer zu
/// warten.
#[tokio::test]
async fn the_follow_stream_ends_when_its_task_ends() {
    struct Broken;
    impl StatusSource for Broken {
        fn sessions(&self) -> Vec<SessionFacts> {
            panic!("the build fails");
        }
        fn holding(&self) -> Holding {
            Holding::default()
        }
        fn outcomes(&self, _session_id: &str, _detached: Option<SystemTime>) -> Outcomes {
            Outcomes::default()
        }
        fn paused(&self) -> bool {
            false
        }
        fn problems(&self) -> Vec<Diagnostic> {
            Vec::new()
        }
        fn version(&self) -> String {
            String::new()
        }
        fn wakes(&self) -> Wakes {
            Wakes::None
        }
    }
    let mut stream = StatusService::new().answer(
        Arc::new(Broken),
        v1::SessionsRequest {
            session_ids: Vec::new(),
            follow: true,
        },
    );
    let end = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("the stream ends");
    assert!(end.is_none());
}

/// Die ausgegebenen `revision` steigen um genau eins je Schnappschuss, auch
/// wenn das Zusammenfassen Stände überspringt. Mutationsbeweis: Wer sie beim
/// Bauen vergibt statt beim Senden, verbraucht Nummern für Stände, die nie
/// hinausgehen, und macht diesen Test rot.
#[tokio::test(start_paused = true)]
async fn the_revisions_that_go_out_rise_by_exactly_one() {
    let source = Counted::new();
    let service = StatusService::new();
    let mut stream = service.answer(
        Arc::clone(&source) as Arc<dyn StatusSource>,
        v1::SessionsRequest {
            session_ids: Vec::new(),
            follow: true,
        },
    );
    let revisions: Arc<Mutex<Vec<u64>>> = Arc::default();
    let reader = {
        let revisions = Arc::clone(&revisions);
        tokio::spawn(async move {
            while let Some(event) = stream.next().await {
                if let Some(status) = snapshot_of(&event) {
                    revisions.lock().unwrap().push(status.revision);
                }
            }
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    for round in 0..4_u32 {
        // Drei Änderungen dicht hintereinander: Gesendet wird höchstens der
        // erste und der letzte Stand, gebaut werden alle.
        for step in 1..=3 {
            source.set(round * 10 + step);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    reader.abort();
    let revisions = revisions.lock().unwrap().clone();
    assert!(revisions.len() >= 4, "{revisions:?}");
    let expected: Vec<u64> = (1..=revisions.len() as u64).collect();
    assert_eq!(revisions, expected);
}

/// Der Status ordnet einen Modellserver mit Namen erst nach einer Verbindung
/// ein: vorher „not checked yet", nach einer Antwort von einer öffentlichen
/// Adresse CLOUD.
#[test]
fn a_named_model_server_is_unknown_until_a_connection_then_cloud() {
    let mut facts = facts();
    facts.llm_host = Some("llama.example".to_owned());
    facts.sandbox.llm_endpoint = "http://llama.example:11434".to_owned();
    let reach = |outcomes: &Outcomes| {
        build(&Inputs {
            facts: &facts,
            holding: &Holding::default(),
            outcomes,
            paused: false,
            layers: &[],
            now: SystemTime::now(),
        })
        .model_server
        .expect("a model server")
        .reach
    };
    assert_eq!(reach(&Outcomes::default()), v1::Reach::Unknown as i32);
    let connected = Outcomes {
        llm_peer: Some(("llama.example".to_owned(), "93.184.216.34".parse().unwrap())),
        ..Outcomes::default()
    };
    assert_eq!(reach(&connected), v1::Reach::Cloud as i32);
    // Eine Verbindung zu einem anderen Host sagt nichts über diesen.
    let elsewhere = Outcomes {
        llm_peer: Some(("other.example".to_owned(), "10.0.0.2".parse().unwrap())),
        ..Outcomes::default()
    };
    assert_eq!(reach(&elsewhere), v1::Reach::Unknown as i32);
}
