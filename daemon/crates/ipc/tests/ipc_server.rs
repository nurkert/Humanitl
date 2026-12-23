//! Der echte gRPC-Dienst über einen echten Unix-Socket (HUM-018).
//!
//! Diese Tests sprechen den Daemon so an, wie die Oberfläche und die CLI es
//! tun: über [`humanitl_ipc::client`], über den Socket, mit dem Token aus der
//! Token-Datei. Was hier grün ist, ist am fertigen Vertrag grün und nicht nur
//! an einer Rust-Signatur.
//!
//! Kein Proxy und keine Sandbox: die Flows entstehen direkt in Registry und
//! Halte-Warteschlange. Der Weg Client, Proxy, Hold, Entscheidung, Antwort
//! gehört zu HUM-021 (Demo-Skript M1) und den Escape-Tests.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use humanitl_config::{Config, Limits};
use humanitl_core::{
    Authority, BodyRef, Decision, Flow, FlowId, HostName, HttpRequest, Method, Scheme, SessionId,
    TransitionInput,
};
use humanitl_ipc::client::Client;
use humanitl_ipc::{IpcServer, auth, client, v1};
use humanitl_proxy::registry::FlowRecord;
use humanitl_proxy::{ConnMeta, FlowRegistry, HoldQueue};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_stream::StreamExt as _;
use tonic::Code;

#[path = "ipc_server/agent_version.rs"]
mod agent_version;

/// Ein laufender Daemon auf einem Socket in einem Wegwerf-Verzeichnis.
struct Daemon {
    _dir: tempfile::TempDir,
    socket: PathBuf,
    token_path: PathBuf,
    queue: Arc<HoldQueue>,
    stop: Option<oneshot::Sender<()>>,
    join: JoinHandle<Result<(), humanitl_core::Diagnostic>>,
}

impl Daemon {
    /// Startet den Dienst und wartet, bis Socket und Token da sind.
    async fn start(limits: &Limits) -> Self {
        Self::start_with(limits, |server| server).await
    }

    /// Wie [`Daemon::start`], mit einem letzten Schritt am Dienst, bevor er
    /// läuft — etwa eigenen Pfaden.
    async fn start_with(limits: &Limits, configure: impl FnOnce(IpcServer) -> IpcServer) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("daemon.sock");
        let token_path = dir.path().join("token");
        let queue = Arc::new(HoldQueue::with_registry(
            limits,
            Arc::new(FlowRegistry::new(limits)),
        ));
        let config = Config {
            limits: limits.clone(),
            ..Config::default()
        };
        let server = configure(IpcServer::new(
            Arc::clone(&queue),
            &config,
            Some(SessionId::new()),
        ));

        let (stop, wait) = oneshot::channel();
        let join = {
            let socket = socket.clone();
            let token_path = token_path.clone();
            tokio::spawn(async move {
                humanitl_ipc::serve(&socket, &token_path, server, async move {
                    let _ = wait.await;
                })
                .await
            })
        };
        await_file(&socket).await;
        await_file(&token_path).await;
        Self {
            _dir: dir,
            socket,
            token_path,
            queue,
            stop: Some(stop),
            join,
        }
    }

    /// Der Daemon mit den Vorgabewerten.
    async fn new() -> Self {
        Self::start(&Limits::default()).await
    }

    /// Das Token dieses Laufs.
    fn token(&self) -> String {
        auth::read_token(&self.token_path).unwrap()
    }

    /// Ein Client mit dem richtigen Token.
    async fn client(&self) -> Client {
        client::connect_at(&self.socket, &self.token())
            .await
            .unwrap()
    }

    /// Gibt das Signal und wartet, bis der Dienst aufgeräumt hat.
    ///
    /// Der Abbau ist bewusst geordnet (`serve_with_incoming_shutdown`): der
    /// Dienst wartet auf offene Verbindungen. Jeder Test lässt seinen Client
    /// deshalb vorher fallen; bleibt einer offen, läuft hier die Frist ab und
    /// der Test scheitert, statt für immer zu hängen.
    async fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        tokio::time::timeout(Duration::from_secs(10), self.join)
            .await
            .expect("the daemon must stop within ten seconds")
            .unwrap()
            .unwrap();
    }
}

/// Wartet, bis eine Datei auftaucht; höchstens fünf Sekunden.
async fn await_file(path: &Path) {
    for _ in 0..500 {
        if path.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{} never appeared", path.display());
}

/// Ein gerade angekommener Flow.
fn received(session: SessionId, host: &str) -> Flow {
    let request = HttpRequest::new(
        Method::POST,
        Scheme::Https,
        Authority::with_scheme(HostName::Dns(host.to_owned()), Scheme::Https),
        "/v1/chat",
    )
    .with_body(BodyRef::detached([0; 32], 11));
    Flow::new(FlowId::new(), session, SystemTime::now(), request)
}

/// Ein analysierter Flow, bereit zum Halten.
fn analyzed(session: SessionId, host: &str) -> Flow {
    let mut flow = received(session, host);
    flow.apply(
        TransitionInput::Analyze { findings: vec![] },
        SystemTime::now(),
    )
    .unwrap();
    flow
}

/// Der Name der Variante eines Wire-Ereignisses.
fn event_name(event: &v1::FlowEvent) -> &'static str {
    use v1::flow_event::Event;

    match event.event.as_ref() {
        Some(Event::Received(_)) => "received",
        Some(Event::Analyzed(_)) => "analyzed",
        Some(Event::Held(_)) => "held",
        Some(Event::Decided(_)) => "decided",
        Some(Event::Forwarded(_)) => "forwarded",
        Some(Event::ResponseHeaders(_)) => "response_headers",
        Some(Event::ResponseChunk(_)) => "response_chunk",
        Some(Event::Recorded(_)) => "recorded",
        Some(Event::TimedOut(_)) => "timed_out",
        Some(Event::Lagged(_)) => "lagged",
        Some(Event::Diagnostic(_)) => "diagnostic",
        Some(Event::FlowDiagnostic(_)) => "flow_diagnostic",
        Some(Event::RulesChanged(_)) => "rules_changed",
        Some(Event::AgentAsk(_)) => "agent_ask",
        Some(Event::Failed(_)) => "failed",
        Some(Event::Intercept(_)) => "intercept",
        Some(Event::ConfigChanged(_)) => "config_changed",
        Some(Event::OpenInApp(_)) => "open_in_app",
        None => "none",
    }
}

/// Das nächste Ereignis des Stroms, mit Frist.
async fn next_event(stream: &mut tonic::Streaming<v1::FlowEvent>) -> v1::FlowEvent {
    tokio::time::timeout(Duration::from_secs(1), stream.next())
        .await
        .expect("an event must arrive within a second")
        .expect("the stream must not end")
        .expect("the stream must not fail")
}

#[tokio::test]
async fn get_info_requires_a_token() {
    let daemon = Daemon::new().await;

    // Ohne Kopfzeile.
    let channel = client::channel(&daemon.socket).await.unwrap();
    let mut bare = v1::humanitl_client::HumanitlClient::new(channel);
    let error = bare.get_info(()).await.unwrap_err();
    assert_eq!(error.code(), Code::Unauthenticated);
    let diagnostic = humanitl_ipc::diagnostic_from_status(&error).expect("details");
    assert_eq!(diagnostic.code, "IPC_001");

    // Mit falscher Kopfzeile.
    let mut wrong = client::connect_at(&daemon.socket, "00").await.unwrap();
    assert_eq!(
        wrong.get_info(()).await.unwrap_err().code(),
        Code::Unauthenticated
    );

    // Mit der richtigen.
    let info = daemon
        .client()
        .await
        .get_info(())
        .await
        .unwrap()
        .into_inner();
    assert_eq!(info.proto_major, humanitl_ipc::PROTO_MAJOR);
    assert!(!info.session_id.is_empty());

    drop(bare);
    drop(wrong);
    daemon.shutdown().await;
}

#[tokio::test]
async fn socket_and_token_are_private_to_the_user() {
    let daemon = Daemon::new().await;

    assert_eq!(auth::file_mode(&daemon.socket).unwrap(), 0o600);
    assert_eq!(auth::file_mode(&daemon.token_path).unwrap(), 0o600);
    assert_eq!(daemon.token().len(), auth::TOKEN_BYTES * 2);

    daemon.shutdown().await;
}

#[tokio::test]
async fn shutdown_removes_socket_and_token() {
    let daemon = Daemon::new().await;
    let socket = daemon.socket.clone();
    let token = daemon.token_path.clone();

    daemon.shutdown().await;

    assert!(!socket.exists(), "the socket must not outlive the daemon");
    assert!(!token.exists(), "a stray token is a key to nothing");
}

#[tokio::test]
async fn subscribe_delivers_received_analyzed_and_held() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;
    let mut stream = client
        .subscribe(v1::SubscribeRequest::default())
        .await
        .unwrap()
        .into_inner();

    let session = SessionId::new();
    let mut flow = received(session, "api.example.com");
    let id = flow.id;
    daemon
        .queue
        .registry()
        .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
    daemon.queue.publish(flow.received_event());
    let analyzed = flow
        .apply(
            TransitionInput::Analyze { findings: vec![] },
            SystemTime::now(),
        )
        .unwrap();
    daemon.queue.publish(analyzed);
    let held = daemon
        .queue
        .hold(&mut flow, Instant::now() + Duration::from_secs(30))
        .unwrap();

    assert_eq!(event_name(&next_event(&mut stream).await), "received");
    assert_eq!(event_name(&next_event(&mut stream).await), "analyzed");
    let event = next_event(&mut stream).await;
    assert_eq!(event_name(&event), "held");
    let Some(v1::flow_event::Event::Held(details)) = event.event else {
        panic!("held");
    };
    assert_eq!(details.flow_id, id.to_string());
    assert!(details.deadline.is_some(), "a held flow shows its deadline");
    assert_eq!(details.queue_count, 1);

    drop(held);
    drop(stream);
    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn decide_allow_wakes_the_held_flow_and_shows_up_in_the_stream() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;
    let mut stream = client
        .subscribe(v1::SubscribeRequest::default())
        .await
        .unwrap()
        .into_inner();

    let session = SessionId::new();
    let mut flow = analyzed(session, "api.example.com");
    let id = flow.id;
    daemon
        .queue
        .registry()
        .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
    let held = daemon
        .queue
        .hold(&mut flow, Instant::now() + Duration::from_secs(30))
        .unwrap();
    assert_eq!(event_name(&next_event(&mut stream).await), "held");

    let request = v1::DecideRequest {
        flow_ids: vec![id.to_string()],
        decision: Some(v1::decide_request::Decision::Allow(())),
        ..v1::DecideRequest::default()
    };
    let (decision, response) = tokio::join!(held, client.decide(request));

    assert_eq!(decision, Decision::Allow);
    let response = response.unwrap().into_inner();
    assert_eq!(response.results.len(), 1);
    assert!(response.results[0].applied);
    assert!(
        response.created_rule.is_none(),
        "remember arrives with HUM-027"
    );

    let event = next_event(&mut stream).await;
    assert_eq!(event_name(&event), "decided");
    let Some(v1::flow_event::Event::Decided(details)) = event.event else {
        panic!("decided");
    };
    assert_eq!(details.kind, v1::DecisionKind::Allow as i32);
    assert_eq!(details.source, v1::DecisionSource::User as i32);

    drop(stream);
    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn decide_block_carries_the_note_to_the_stream() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;
    let mut stream = client
        .subscribe(v1::SubscribeRequest::default())
        .await
        .unwrap()
        .into_inner();

    let session = SessionId::new();
    let mut flow = analyzed(session, "models.dev");
    let id = flow.id;
    daemon
        .queue
        .registry()
        .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
    let held = daemon
        .queue
        .hold(&mut flow, Instant::now() + Duration::from_secs(30))
        .unwrap();
    assert_eq!(event_name(&next_event(&mut stream).await), "held");

    let request = v1::DecideRequest {
        flow_ids: vec![id.to_string()],
        decision: Some(v1::decide_request::Decision::Block(
            v1::decide_request::Block {
                // Der Zeilenumbruch darf den Header nicht erreichen (HUM-072).
                note: "kein Katalog\nbitte".to_owned(),
            },
        )),
        ..v1::DecideRequest::default()
    };
    let (decision, response) = tokio::join!(held, client.decide(request));
    assert!(matches!(decision, Decision::Block { .. }));
    assert!(response.unwrap().into_inner().results[0].applied);

    let event = next_event(&mut stream).await;
    let Some(v1::flow_event::Event::Decided(details)) = event.event else {
        panic!("decided");
    };
    assert_eq!(details.kind, v1::DecisionKind::Block as i32);
    assert_eq!(details.block_reason, v1::BlockReason::User as i32);
    assert_eq!(details.note, "kein Katalog bitte");

    drop(stream);
    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn decide_for_a_flow_that_is_not_held_is_failed_precondition() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;

    let error = client
        .decide(v1::DecideRequest {
            flow_ids: vec![FlowId::new().to_string()],
            decision: Some(v1::decide_request::Decision::Allow(())),
            ..v1::DecideRequest::default()
        })
        .await
        .unwrap_err();

    assert_eq!(error.code(), Code::FailedPrecondition);
    let diagnostic = humanitl_ipc::diagnostic_from_status(&error).expect("details");
    assert_eq!(diagnostic.code, "IPC_003");

    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn a_decide_without_a_decision_or_a_flow_id_is_ipc_004() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;

    // Fehlende Entscheidung: wird nie zu `Allow` ergaenzt.
    let error = client
        .decide(v1::DecideRequest {
            flow_ids: vec![FlowId::new().to_string()],
            decision: None,
            ..v1::DecideRequest::default()
        })
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::InvalidArgument);
    let diagnostic = humanitl_ipc::diagnostic_from_status(&error).expect("details");
    assert_eq!(diagnostic.code, "IPC_004");
    assert!(
        diagnostic.why.contains("without a decision"),
        "{diagnostic:?}"
    );

    // Keine Flow-Id: die Anfrage meint niemanden.
    let error = client
        .decide(v1::DecideRequest {
            flow_ids: Vec::new(),
            decision: Some(v1::decide_request::Decision::Allow(())),
            ..v1::DecideRequest::default()
        })
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::InvalidArgument);
    let diagnostic = humanitl_ipc::diagnostic_from_status(&error).expect("details");
    assert_eq!(diagnostic.code, "IPC_004");

    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn an_edited_request_over_the_body_cap_is_invalid_argument() {
    let limits = Limits {
        hold_body_cap_bytes: 32,
        ..Limits::default()
    };
    let daemon = Daemon::start(&limits).await;
    let mut client = daemon.client().await;

    let error = client
        .decide(v1::DecideRequest {
            flow_ids: vec![FlowId::new().to_string()],
            decision: Some(v1::decide_request::Decision::AllowEdited(
                v1::EditedRequest {
                    method: v1::Method::Post as i32,
                    url: "https://api.example.com/v1/chat".to_owned(),
                    body: vec![b'x'; 33],
                    ..v1::EditedRequest::default()
                },
            )),
            ..v1::DecideRequest::default()
        })
        .await
        .unwrap_err();

    assert_eq!(error.code(), Code::InvalidArgument);
    let diagnostic = humanitl_ipc::diagnostic_from_status(&error).expect("details");
    assert_eq!(diagnostic.code, "IPC_004");
    assert!(
        diagnostic.why.contains("hold_body_cap_bytes"),
        "{diagnostic:?}"
    );

    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn an_unreadable_edited_request_is_refused_not_turned_into_an_allow() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;

    let error = client
        .decide(v1::DecideRequest {
            flow_ids: vec![FlowId::new().to_string()],
            decision: Some(v1::decide_request::Decision::AllowEdited(
                v1::EditedRequest {
                    method: v1::Method::Unspecified as i32,
                    url: "https://api.example.com/".to_owned(),
                    ..v1::EditedRequest::default()
                },
            )),
            ..v1::DecideRequest::default()
        })
        .await
        .unwrap_err();

    assert_eq!(error.code(), Code::InvalidArgument);
    let diagnostic = humanitl_ipc::diagnostic_from_status(&error).expect("details");
    assert_eq!(diagnostic.code, "IPC_004");
    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn an_edited_request_for_more_than_one_flow_is_refused_per_flow() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;
    let ids = vec![FlowId::new().to_string(), FlowId::new().to_string()];

    // Der Vertrag verlangt hier ein Ergebnis je Flow, keinen Fehler für den
    // ganzen Aufruf; entschieden wird trotzdem nichts.
    let response = client
        .decide(v1::DecideRequest {
            flow_ids: ids.clone(),
            decision: Some(v1::decide_request::Decision::AllowEdited(
                v1::EditedRequest {
                    method: v1::Method::Post as i32,
                    url: "https://api.example.com/v1/chat".to_owned(),
                    ..v1::EditedRequest::default()
                },
            )),
            ..v1::DecideRequest::default()
        })
        .await
        .unwrap()
        .into_inner();

    assert_eq!(response.results.len(), 2);
    for (result, id) in response.results.iter().zip(&ids) {
        assert!(!result.applied, "nothing is decided");
        assert_eq!(&result.flow_id, id);
        assert_eq!(result.diagnostic.as_ref().unwrap().code, "IPC_002");
    }

    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn list_flows_answers_from_the_registry() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;
    let session = SessionId::new();
    for host in ["a.example.com", "b.example.com", "b.example.com"] {
        let flow = analyzed(session, host);
        daemon
            .queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
    }

    let page = client
        .list_flows(v1::ListFlowsRequest::default())
        .await
        .unwrap()
        .into_inner();
    assert_eq!(page.total, 3);
    assert_eq!(page.flows.len(), 3);
    assert!(page.next_cursor.is_empty());
    assert_eq!(
        page.flows[0].state,
        v1::FlowState::Analyzed as i32,
        "the state comes from the registry, not from a guess"
    );
    assert_eq!(page.flows[0].session_id, session.to_string());

    let filtered = client
        .list_flows(v1::ListFlowsRequest {
            filter: "host:b.example.com".to_owned(),
            ..v1::ListFlowsRequest::default()
        })
        .await
        .unwrap()
        .into_inner();
    assert_eq!(filtered.total, 2);

    drop(client);
    daemon.shutdown().await;
}

/// `Doctor` prueft die Maschine, auf der der Daemon laeuft (HUM-075).
///
/// Was hier gemessen wird, haengt vom Rechner ab; was der Test festhaelt,
/// haengt es nicht: elf Zeilen in fester Reihenfolge, jede mit einem der drei
/// Zustaende, jede nicht-gruene mit einem Befund, der `why` und `fix` traegt,
/// und keine gruene mit einem Befund. Und zwei Zeilen sind hier nie gemessen:
/// Der Daemon kann nicht sagen, ob ein Client ihn erreicht, und er baut ohne
/// ausdruecklichen Auftrag keine Verbindung zum Sprachmodell auf.
#[tokio::test]
async fn doctor_reports_every_check_and_measures_no_network() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;

    let report = client
        .doctor(v1::DoctorRequest::default())
        .await
        .expect("Doctor answers since HUM-075")
        .into_inner();

    let ids: Vec<&str> = report
        .checks
        .iter()
        .map(|check| check.id.as_str())
        .collect();
    // Hinter `llm` die Zeile des Wegs hinaus (HUM-511), die der Inferenz
    // (HUM-516), die der Regel-Datei (HUM-561) und die der Programme fuer
    // eine Installation in Isolation (GitHub #188).
    let expected: Vec<&str> = humanitl_sandbox::doctor::CheckId::ALL
        .iter()
        .flat_map(|id| {
            let after: &[&str] = if id.as_str() == "llm" {
                &["egress", "inference", "rules", "agent_install"]
            } else {
                &[]
            };
            std::iter::once(id.as_str()).chain(after.iter().copied())
        })
        .collect();
    assert_eq!(ids, expected, "the order is the display order");

    for check in &report.checks {
        let status = v1::CheckStatus::try_from(check.status)
            .unwrap_or_else(|_| panic!("{} carries an unknown status", check.id));
        assert_ne!(
            status,
            v1::CheckStatus::Unspecified,
            "{} was left unspecified",
            check.id
        );
        if status == v1::CheckStatus::Ok {
            // Eine grüne Zeile trägt höchstens einen Hinweis (GitHub #265),
            // etwa für einen Agenten, den niemand gewählt hat.
            assert!(
                check
                    .diagnostic
                    .as_ref()
                    .is_none_or(|found| found.severity == v1::Severity::Info as i32),
                "{} is green and still carries a finding above a notice",
                check.id
            );
            continue;
        }
        let diagnostic = check
            .diagnostic
            .as_ref()
            .unwrap_or_else(|| panic!("{} is not green and carries no finding", check.id));
        assert!(!diagnostic.why.is_empty(), "{} has no why", check.id);
        assert!(diagnostic.fix.is_some(), "{} has no fix", check.id);
        assert!(!check.evidence.is_empty(), "{} has no evidence", check.id);
    }

    let llm = report
        .checks
        .iter()
        .find(|check| check.id == "llm")
        .expect("the llm line");
    let code = llm
        .diagnostic
        .as_ref()
        .map(|diagnostic| diagnostic.code.clone())
        .unwrap_or_default();
    // Ohne Endpunkt ist die Zeile grün, wenn der Agent der Vorgabe seinen
    // eigenen Anbieter hat (GitHub #265); das hängt vom Rechner ab, auf dem
    // der Test läuft. Angesprochen wird der Endpunkt nie.
    if llm.status == v1::CheckStatus::Ok as i32 {
        assert!(
            llm.evidence.contains("own provider"),
            "a green llm line without a probe names the agent's own provider: {}",
            llm.evidence
        );
    } else {
        assert_eq!(llm.status, v1::CheckStatus::Warn as i32);
        assert!(
            code == "DOCTOR_013" || code == "DOCTOR_008",
            "the daemon never contacts the endpoint on its own, it says so: {code}"
        );
    }

    let line = report
        .checks
        .iter()
        .find(|check| check.id == "daemon")
        .expect("the daemon line");
    assert!(
        line.evidence
            .starts_with(humanitl_sandbox::doctor::NOT_MEASURED),
        "a daemon cannot measure whether a client reaches it: {}",
        line.evidence
    );

    assert_backend_groups(&report);

    drop(client);
    daemon.shutdown().await;
}

/// Je Backend eine Gruppe (HUM-436): dieselbe Zusage für jede Zeile, nur das
/// gewählte Backend kann rot sein, und ohne `probe` startet nichts, also steht
/// unter einer Stufe, die noch nicht zugelassen ist, keine Zeile `probe`.
fn assert_backend_groups(report: &v1::DoctorReport) {
    let names: Vec<&str> = report
        .backends
        .iter()
        .map(|group| group.name.as_str())
        .collect();
    assert_eq!(names, humanitl_sandbox::LISTED_BACKENDS, "one group each");
    assert_eq!(
        report
            .backends
            .iter()
            .filter(|group| group.selected)
            .count(),
        1,
        "{:?}",
        report.backends
    );
    for group in &report.backends {
        assert!(!group.checks.is_empty(), "{} has no line", group.name);
        for check in &group.checks {
            if check.status == v1::CheckStatus::Ok as i32 {
                assert!(check.diagnostic.is_none(), "{}/{}", group.name, check.id);
                continue;
            }
            let diagnostic = check
                .diagnostic
                .as_ref()
                .unwrap_or_else(|| panic!("{}/{} carries no finding", group.name, check.id));
            assert!(!diagnostic.why.is_empty(), "{}/{}", group.name, check.id);
            // The one finding without a step (GitHub #321): this distribution
            // has no package the level needs, and the sentence says so.
            let no_step = diagnostic.code == "SANDBOX_045"
                && diagnostic
                    .why
                    .contains("so this level cannot be used on this version of the system");
            assert!(
                diagnostic.fix.is_some() || no_step,
                "{}/{}",
                group.name,
                check.id
            );
            assert!(
                group.selected || check.status != v1::CheckStatus::Fail as i32,
                "{}/{} fails although the backend is not chosen",
                group.name,
                check.id
            );
        }
    }
    for group in &report.backends {
        let admitted = group
            .checks
            .iter()
            .find(|check| check.id == "admitted")
            .expect("the admission line");
        if admitted.status == v1::CheckStatus::Ok as i32 {
            continue;
        }
        assert_eq!(admitted.status, v1::CheckStatus::Warn as i32);
        assert_eq!(
            admitted.diagnostic.as_ref().map(|d| d.code.as_str()),
            Some("SANDBOX_048")
        );
        assert!(
            group.checks.iter().all(|check| check.id != "probe"),
            "nothing was asked to start: {group:?}"
        );
    }
}

#[cfg(target_os = "linux")]
/// Ein Ordner, in dem jedes Programm, das wie ein Sandbox-Backend heißt, 10 s
/// schläft, mit dem Laufzeitverzeichnis darin: Die Suche dieser Backends
/// braucht 10 s, und nichts landet im Laufzeitverzeichnis des Menschen.
fn slow_backend_programs(dir: &Path) -> humanitl_config::Paths {
    use std::os::unix::fs::PermissionsExt as _;

    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    humanitl_config::system_tool::stand_ins_in(&bin);
    let sleep = ["/bin/sleep", "/usr/bin/sleep"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .expect("sleep is installed");
    for name in humanitl_sandbox::LISTED_BACKENDS {
        let program = bin.join(name);
        std::fs::write(&program, format!("#!/bin/sh\nexec {sleep} 10\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    humanitl_config::Paths::new(humanitl_config::Env::from_pairs([
        ("HOME", dir.join("home").display().to_string()),
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        ("XDG_DATA_HOME", dir.join("data").display().to_string()),
        ("XDG_RUNTIME_DIR", dir.join("run").display().to_string()),
        ("PATH", bin.display().to_string()),
    ]))
}

#[cfg(target_os = "linux")]
/// Ob die Zeile oder der Befund „wird geprüft" sagt (HUM-502).
fn still_being_checked(diagnostic: Option<&v1::Diagnostic>) -> bool {
    diagnostic.is_some_and(|d| d.code == "DOCTOR_012" && d.why.contains("still being checked"))
}

/// HUM-502: Mit der Frist der App (5 s im Kopf `grpc-timeout`) antworten
/// `Doctor` und `SandboxBackends` in der Frist, auch wenn Programme der
/// Backends 10 s brauchen. Ein Backend, dessen Suche noch läuft, steht als
/// „wird geprüft" da, jedes andere vollständig. Mutationsbeweis: ohne die
/// Frist aus dem Kopf (Suche ohne Frist) scheitern beide Aufrufe mit
/// `DeadlineExceeded`.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_slow_backend_tips_neither_doctor_nor_the_backend_list() {
    let dir = tempfile::tempdir().unwrap();
    let paths = slow_backend_programs(dir.path());
    let daemon = daemon_over(&paths).await;
    let mut client = daemon.client().await;
    let deadline = Duration::from_secs(5);

    let mut request = tonic::Request::new(v1::DoctorRequest { probe: false });
    request.set_timeout(deadline);
    let started = Instant::now();
    let report = client
        .doctor(request)
        .await
        .expect("doctor answers")
        .into_inner();
    assert!(started.elapsed() < deadline, "{:?}", started.elapsed());
    assert_eq!(
        report.backends.len(),
        humanitl_sandbox::LISTED_BACKENDS.len()
    );
    let mut pending = 0;
    for group in &report.backends {
        let available = group
            .checks
            .iter()
            .find(|check| check.id == "available")
            .unwrap_or_else(|| panic!("{} has no line available: {group:?}", group.name));
        if still_being_checked(available.diagnostic.as_ref()) {
            pending += 1;
            assert_eq!(available.status, v1::CheckStatus::Warn as i32, "{group:?}");
            assert!(available.evidence.contains("still being checked"));
        } else {
            assert!(
                available
                    .diagnostic
                    .as_ref()
                    .is_none_or(|d| d.code != "DOCTOR_012")
            );
        }
    }
    assert!(
        pending > 0,
        "the slow search is pending: {:?}",
        report.backends
    );

    let mut request = tonic::Request::new(v1::SandboxBackendsRequest::default());
    request.set_timeout(deadline);
    let started = Instant::now();
    let list = client
        .sandbox_backends(request)
        .await
        .expect("the list answers")
        .into_inner();
    assert!(started.elapsed() < deadline, "{:?}", started.elapsed());
    assert_eq!(list.backends.len(), humanitl_sandbox::LISTED_BACKENDS.len());
    let mut pending = 0;
    for backend in &list.backends {
        if backend
            .diagnostics
            .iter()
            .any(|d| still_being_checked(Some(d)))
        {
            pending += 1;
            assert!(!backend.available, "{backend:?}");
        } else {
            assert!(
                backend.diagnostics.iter().all(|d| d.code != "DOCTOR_012"),
                "{backend:?}"
            );
        }
    }
    assert!(
        pending > 0,
        "the slow search is pending: {:?}",
        list.backends
    );
    // Unter Linux auf x86-64 heißt das Programm der Kernel-Stufe anders als
    // das Backend; ihre Suche ist schnell fertig, und ihr Eintrag vollständig.
    if humanitl_sandbox::LISTED_BACKENDS.len() > 2 {
        assert!(pending < list.backends.len(), "{:?}", list.backends);
    }

    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn every_other_rpc_says_which_issue_brings_it() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;

    // `Audit` antwortet seit HUM-156 (`tests/audit_rpc.rs`), `GetConfig` seit
    // HUM-069 (`set_config_writes_a_form_setting_and_get_config_reads_it`).

    // `GetFlow` und `GetBody` gibt es seit HUM-026. Dieser Daemon läuft ohne
    // Aufzeichnung: Ein unbekannter Flow ist dann `NOT_FOUND`, und ein Body hat
    // gar keinen Ort, was der Befund `RECORDER_001` sagt.
    let unknown = client
        .get_flow(v1::FlowRef {
            flow_id: humanitl_core::FlowId::new().to_string(),
        })
        .await
        .map(|_| ())
        .unwrap_err();
    assert_eq!(unknown.code(), Code::NotFound, "{unknown}");
    // Die Prüfsumme muss lesbar sein, damit der Befund von der fehlenden
    // Aufzeichnung handelt: eine unlesbare wäre `IPC_005`, bevor der Dienst
    // überhaupt nach einer Aufzeichnung sieht (`humanitl_ipc::validate`).
    let without_recording = client
        .get_body(v1::BodyRef {
            sha256: vec![0u8; 32],
            ..v1::BodyRef::default()
        })
        .await
        .map(|_| ())
        .unwrap_err();
    assert!(
        without_recording.message().contains("RECORDER_001"),
        "{without_recording}"
    );

    // `Rules` gibt es seit HUM-027. Dieser Daemon läuft nur ohne
    // Regelspeicher, und das sagt er, statt eine leere Liste zu liefern;
    // `tests/rules_rpc.rs` prüft den Fall mit Speicher.
    let without_store = client
        .rules(v1::RulesRequest {
            op: Some(v1::rules_request::Op::List(())),
        })
        .await
        .map(|_| ())
        .unwrap_err();
    assert_eq!(without_store.code(), Code::InvalidArgument);
    assert!(
        without_store.message().contains("rule store"),
        "{without_store}"
    );

    drop(client);
    daemon.shutdown().await;
}

/// Pfade in einem Wegwerf-Verzeichnis, damit kein Test die Konfiguration eines
/// Menschen berührt.
fn scratch_paths(dir: &Path) -> humanitl_config::Paths {
    humanitl_config::Paths::new(humanitl_config::Env::from_pairs([
        ("HOME", dir.join("home").display().to_string()),
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        ("XDG_DATA_HOME", dir.join("data").display().to_string()),
    ]))
}

/// Ein Daemon, der gegen diese Pfade prüft und schreibt.
async fn daemon_over(paths: &humanitl_config::Paths) -> Daemon {
    let paths = paths.clone();
    Daemon::start_with(&Limits::default(), move |server| server.with_paths(paths)).await
}

fn set_request(key: &str, value: &str) -> v1::SetConfigRequest {
    v1::SetConfigRequest {
        key: key.to_owned(),
        value: value.to_owned(),
        expected_server: String::new(),
    }
}

/// Der Befund, der im Status mitreist.
fn finding_of(status: &tonic::Status) -> v1::Diagnostic {
    humanitl_ipc::server_stub::diagnostic_from_status(status)
        .expect("the finding travels in the details of the status")
}

#[tokio::test]
async fn set_config_writes_the_ca_variable_and_a_new_resolution_sees_it() {
    let dir = tempfile::tempdir().unwrap();
    let paths = scratch_paths(dir.path());
    let before = "# written by a person\n[hold]\ntimeout_secs = 42\n";
    std::fs::create_dir_all(paths.config_dir()).unwrap();
    std::fs::write(paths.config_path(), before).unwrap();
    let daemon = daemon_over(&paths).await;
    let mut client = daemon.client().await;

    let snapshot = client
        .set_config(set_request(
            "sandbox.env.CURL_CA_BUNDLE",
            "/etc/humanitl/ca.crt",
        ))
        .await
        .unwrap()
        .into_inner();

    let text = std::fs::read_to_string(paths.config_path()).unwrap();
    assert!(
        text.starts_with(before),
        "the person's lines stay first: {text}"
    );
    assert!(
        text.contains("CURL_CA_BUNDLE = \"/etc/humanitl/ca.crt\""),
        "{text}"
    );
    assert!(
        snapshot
            .toml
            .contains("CURL_CA_BUNDLE = \"/etc/humanitl/ca.crt\""),
        "the answer is the resolution after the write: {}",
        snapshot.toml
    );
    assert!(
        snapshot
            .origins
            .iter()
            .any(|origin| origin.key == "sandbox.env" && origin.origin == "global"),
        "{:?}",
        snapshot.origins
    );
    // Derselbe Weg wie `humanitl config get`: lokal aufgelöst, ohne Daemon.
    let resolved = humanitl_config::resolve(
        &humanitl_config::ProfileSelection::default(),
        None,
        paths.env(),
        &[],
    )
    .unwrap();
    assert_eq!(
        resolved
            .config
            .sandbox
            .env
            .get("CURL_CA_BUNDLE")
            .map(String::as_str),
        Some("/etc/humanitl/ca.crt")
    );

    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn set_config_refuses_everything_outside_the_form_and_the_ca_path() {
    let dir = tempfile::tempdir().unwrap();
    let paths = scratch_paths(dir.path());
    let daemon = daemon_over(&paths).await;
    let mut client = daemon.client().await;

    for (key, value) in [
        ("sandbox.env.CURL_CA_BUNDLE", "/tmp/other.crt"),
        ("sandbox.profile", "llm-only"),
        // Den Verweis auf den Zugangsschlüssel schreibt nur `LlmKey` (HUM-140).
        ("llm.api_key_ref", "file:llm"),
        ("sandbox.env.LD_PRELOAD", "/etc/humanitl/ca.crt"),
        ("sandbox.env.curl_ca_bundle", "/etc/humanitl/ca.crt"),
    ] {
        let refused = client
            .set_config(set_request(key, value))
            .await
            .unwrap_err();
        assert_eq!(refused.code(), Code::InvalidArgument, "{key}");
        assert_eq!(finding_of(&refused).code, "CONFIG_014", "{key}");
    }
    assert!(!paths.config_path().exists(), "nothing was written");

    drop(client);
    daemon.shutdown().await;
}

/// Eine Einstellung des Formulars über den Draht: geschrieben, mit
/// Kommentar, und `GetConfig` sieht sie danach (HUM-069).
#[tokio::test]
async fn set_config_writes_a_form_setting_and_get_config_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let paths = scratch_paths(dir.path());
    std::fs::create_dir_all(paths.config_dir()).unwrap();
    std::fs::write(paths.config_path(), "# mine\n[hold]\ntimeout_secs = 300\n").unwrap();
    let daemon = daemon_over(&paths).await;
    let mut client = daemon.client().await;

    client
        .set_config(set_request("hold.timeout_secs", "15"))
        .await
        .unwrap();
    let refused = client
        .set_config(set_request("hold.ask_mode", "sometimes"))
        .await
        .unwrap_err();
    assert_eq!(finding_of(&refused).code, "CONFIG_003");

    let text = std::fs::read_to_string(paths.config_path()).unwrap();
    assert_eq!(text, "# mine\n[hold]\ntimeout_secs = 15\n");
    let snapshot = client
        .get_config(v1::GetConfigRequest::default())
        .await
        .unwrap()
        .into_inner();
    let values: serde_json::Value = serde_json::from_str(&snapshot.values_json).unwrap();
    assert_eq!(values["hold"]["timeout_secs"], 15);
    assert_eq!(values["hold"]["ask_mode"], "ui");

    drop(client);
    daemon.shutdown().await;
}

/// `LlmKey` über den Draht: Ohne Schlüsselbund (diese Pfade haben keinen
/// Suchpfad, auch nicht für den von macOS) landet der Schlüssel in der Datei
/// `0600`, die Antwort sagt es, und weder sie noch `config.toml` trägt ihn
/// (HUM-140).
#[tokio::test]
async fn llm_key_over_the_wire_never_carries_the_key_back() {
    const KEY: &str = "sk-wire-0123456789abcdef";
    let dir = tempfile::tempdir().unwrap();
    let paths = scratch_paths(dir.path());
    let daemon = daemon_over(&paths).await;
    let mut client = daemon.client().await;

    let stored = client
        .llm_key(v1::LlmKeyRequest {
            op: Some(v1::llm_key_request::Op::Set(v1::llm_key_request::Set {
                key: KEY.to_owned(),
            })),
            ..v1::LlmKeyRequest::default()
        })
        .await
        .unwrap()
        .into_inner();
    assert!(stored.set);
    assert_eq!(stored.store, v1::LlmKeyStore::File as i32);
    assert_eq!(stored.diagnostics[0].code, "CONFIG_019");
    assert!(!format!("{stored:?}").contains(KEY));

    let config = std::fs::read_to_string(paths.config_path()).unwrap();
    assert!(config.contains("api_key_ref = \"file:llm\""), "{config}");
    assert!(!config.contains(KEY), "{config}");
    let file = paths.key_dir().join("llm.key");
    let mode =
        std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o600);

    let status = client
        .llm_key(v1::LlmKeyRequest {
            op: Some(v1::llm_key_request::Op::Status(
                v1::llm_key_request::Status {},
            )),
            ..v1::LlmKeyRequest::default()
        })
        .await
        .unwrap()
        .into_inner();
    assert!(status.set);
    assert!(!format!("{status:?}").contains(KEY));

    drop(client);
    daemon.shutdown().await;
}

#[tokio::test]
async fn set_config_on_a_file_it_cannot_edit_is_config_015_and_the_file_stays() {
    let dir = tempfile::tempdir().unwrap();
    let paths = scratch_paths(dir.path());
    let before = "sandbox = \"not a table\"\n";
    std::fs::create_dir_all(paths.config_dir()).unwrap();
    std::fs::write(paths.config_path(), before).unwrap();
    let daemon = daemon_over(&paths).await;
    let mut client = daemon.client().await;

    let refused = client
        .set_config(set_request(
            "sandbox.env.CURL_CA_BUNDLE",
            "/etc/humanitl/ca.crt",
        ))
        .await
        .unwrap_err();

    assert_eq!(refused.code(), Code::FailedPrecondition);
    assert_eq!(finding_of(&refused).code, "CONFIG_015");
    assert_eq!(
        std::fs::read_to_string(paths.config_path()).unwrap(),
        before
    );

    drop(client);
    daemon.shutdown().await;
}

/// „Trotzdem senden" über den Draht (HUM-160): Eine Bestätigung, die keinen
/// Fund trifft oder nicht zu `allow` gehört, ist `IPC_004` und lässt den Flow
/// warten; die gültige kommt als `unresolved_findings = 0` im Strom an.
#[tokio::test]
async fn an_acknowledgement_travels_and_a_wrong_one_is_ipc_004() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;
    let mut stream = client
        .subscribe(v1::SubscribeRequest::default())
        .await
        .unwrap()
        .into_inner();

    let session = SessionId::new();
    let mut flow = received(session, "api.example.com");
    flow.apply(
        TransitionInput::Analyze {
            findings: vec![humanitl_core::Finding::new(
                humanitl_core::FindingKind::Email,
                0..17,
                humanitl_core::FindingLocation::Body,
                humanitl_core::Tier::Regex,
                "alice@example.org",
            )],
        },
        SystemTime::now(),
    )
    .unwrap();
    let id = flow.id;
    daemon
        .queue
        .registry()
        .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
    let held = daemon
        .queue
        .hold(&mut flow, Instant::now() + Duration::from_secs(30))
        .unwrap();
    assert_eq!(event_name(&next_event(&mut stream).await), "held");

    let decide = |decision, acknowledged: Vec<u32>| v1::DecideRequest {
        flow_ids: vec![id.to_string()],
        decision: Some(decision),
        acknowledged_findings: acknowledged,
        ..v1::DecideRequest::default()
    };
    for (decision, acknowledged) in [
        (v1::decide_request::Decision::Allow(()), vec![1]),
        (
            v1::decide_request::Decision::Block(v1::decide_request::Block::default()),
            vec![0],
        ),
    ] {
        let error = client
            .decide(decide(decision, acknowledged))
            .await
            .unwrap_err();
        assert_eq!(error.code(), Code::InvalidArgument);
        let diagnostic = humanitl_ipc::diagnostic_from_status(&error).expect("details");
        assert_eq!(diagnostic.code, "IPC_004", "{diagnostic:?}");
    }
    assert_eq!(daemon.queue.pending_ids(), vec![id], "still held");

    let (decision, response) = tokio::join!(
        held,
        client.decide(decide(v1::decide_request::Decision::Allow(()), vec![0]))
    );
    assert_eq!(decision, Decision::Allow);
    assert!(response.unwrap().into_inner().results[0].applied);
    let event = next_event(&mut stream).await;
    let Some(v1::flow_event::Event::Decided(details)) = event.event else {
        panic!("decided");
    };
    assert_eq!(details.unresolved_findings, Some(0));

    drop(stream);
    drop(client);
    daemon.shutdown().await;
}

/// Die harte Sperre über den Draht (HUM-159): Ein `Decide(Allow)` auf einen
/// Flow, der ein bestätigtes Geheimnis trägt, endet mit `HOLD_004` und nicht
/// mit `IPC_003`, auch mit bestätigtem Fund und auch in einer Sammelanfrage;
/// der Flow bleibt gehalten, und `AllowEdited` geht durch.
///
/// Den Befund setzt im Daemon der Proxy-Handler nach dem Scan an den Flow
/// (`check_allow` in `humanitl-proxy`); hier steht er von Hand dort, weil
/// dieser Test Warteschlange und gRPC-Schicht prüft und keinen Proxy startet.
/// Geprüft wird, dass er unverändert beim Client ankommt.
#[tokio::test]
async fn allow_with_checksum_secret_refused_over_grpc() {
    let daemon = Daemon::new().await;
    let mut client = daemon.client().await;
    let session = SessionId::new();
    let mut flow = secret_flow(session);
    let id = flow.id;
    let mut clean = analyzed(session, "api.example.com");
    let clean_id = clean.id;
    for held in [&flow, &clean] {
        daemon
            .queue
            .registry()
            .insert(FlowRecord::new(held, &ConnMeta::plain(session)));
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let held = daemon.queue.hold(&mut flow, deadline).unwrap();
    let clean_held = daemon.queue.hold(&mut clean, deadline).unwrap();

    let allow = |ids: Vec<String>, acknowledged: Vec<u32>| v1::DecideRequest {
        flow_ids: ids,
        decision: Some(v1::decide_request::Decision::Allow(())),
        acknowledged_findings: acknowledged,
        ..v1::DecideRequest::default()
    };
    for acknowledged in [vec![], vec![0]] {
        let error = client
            .decide(allow(vec![id.to_string()], acknowledged))
            .await
            .unwrap_err();
        assert_eq!(error.code(), Code::FailedPrecondition);
        let diagnostic = humanitl_ipc::diagnostic_from_status(&error).expect("details");
        assert_eq!(diagnostic.code, "HOLD_004", "{diagnostic:?}");
        assert_eq!(diagnostic.why, SECRET_WHY);
    }
    assert!(daemon.queue.pending_ids().contains(&id), "still held");

    // In einer Sammelanfrage geht der andere Flow durch, dieser nicht.
    let (clean_decision, batch) = tokio::join!(
        clean_held,
        client.decide(allow(vec![id.to_string(), clean_id.to_string()], vec![]))
    );
    assert_eq!(clean_decision, Decision::Allow);
    let results = batch.unwrap().into_inner().results;
    assert!(!results[0].applied);
    assert_eq!(results[0].diagnostic.as_ref().unwrap().code, "HOLD_004");
    assert!(results[1].applied);
    assert_eq!(daemon.queue.pending_ids(), vec![id], "still held");

    let (decision, response) = tokio::join!(
        held,
        client.decide(v1::DecideRequest {
            flow_ids: vec![id.to_string()],
            decision: Some(v1::decide_request::Decision::AllowEdited(
                v1::EditedRequest {
                    method: v1::Method::Post as i32,
                    url: "https://bank.example/v1/chat".to_owned(),
                    ..v1::EditedRequest::default()
                },
            )),
            ..v1::DecideRequest::default()
        })
    );
    assert!(response.unwrap().into_inner().results[0].applied);
    assert!(
        matches!(decision, Decision::AllowEdited { .. }),
        "the edited release is not refused: {decision:?}"
    );

    drop(client);
    daemon.shutdown().await;
}

/// Der Satz des Befunds `HOLD_004`, wie der Proxy ihn für eine IBAN im Rumpf
/// baut.
const SECRET_WHY: &str = "the request carries a checksum-confirmed iban in the body and \
                          hold.hard_block_checksum_secrets is on, so it cannot leave this \
                          machine unchanged; nothing was sent";

/// Ein analysierter Flow mit einer bestätigten IBAN unter der harten Sperre.
fn secret_flow(session: SessionId) -> Flow {
    use humanitl_core::diagnostics::codes::HOLD_004;
    use humanitl_core::{
        Diagnostic, Finding, FindingKind, FindingLocation, FixAction, Severity, Tier,
    };

    let mut flow = received(session, "bank.example");
    flow.apply(
        TransitionInput::Analyze {
            findings: vec![Finding::new(
                FindingKind::Iban,
                0..22,
                FindingLocation::Body,
                Tier::Checksum,
                "GB82 WEST 1234 5698 7654 32",
            )],
        },
        SystemTime::now(),
    )
    .unwrap();
    flow.send_refusal = Some(
        Diagnostic::builder(HOLD_004, Severity::Blocking)
            .why(SECRET_WHY.to_owned())
            .fix(FixAction::ChangeSetting {
                key: "hold.hard_block_checksum_secrets".to_owned(),
                value: "false".to_owned(),
            })
            .build(),
    );
    flow
}

/// Die harte Sperre steht in der Zeile (HUM-159): Ein Client, der die Ansage
/// im Strom verpasst hat, liest `FlowSummary.send_refusal` aus `ListFlows`,
/// mit Aufzeichnung (Zeile aus der Datenbank, Sperre aus der Registry) und
/// ohne (Zeile aus der Registry). Ein Flow ohne Sperre trägt das Feld nicht.
#[tokio::test]
async fn list_flows_carries_the_hard_block_of_a_held_flow() {
    use humanitl_recorder::{Recorder, RecorderSettings, SessionMeta};

    let dir = tempfile::tempdir().unwrap();
    let recorder = Recorder::open(
        &dir.path().join("humanitl.db"),
        &dir.path().join("blobs"),
        RecorderSettings::default(),
    )
    .unwrap();
    let session = SessionId::new();
    recorder.start_session(&SessionMeta {
        id: session,
        started_at: SystemTime::now(),
        sandbox_profile: "default".to_owned(),
        llm_endpoint: None,
        work_dir: "/work".to_owned(),
        agent: "opencode".to_owned(),
    });
    let with_recording = {
        let recorder = recorder.clone();
        Daemon::start_with(&Limits::default(), move |server| {
            server.with_recorder(recorder)
        })
        .await
    };
    for (daemon, recorded) in [(with_recording, true), (Daemon::new().await, false)] {
        let mut secret = secret_flow(session);
        let mut clean = analyzed(session, "api.example.com");
        for flow in [&secret, &clean] {
            if recorded {
                recorder.apply(&flow.received_event());
            }
            daemon
                .queue
                .registry()
                .insert(FlowRecord::new(flow, &ConnMeta::plain(session)));
        }
        let (secret_id, clean_id) = (secret.id, clean.id);
        let deadline = Instant::now() + Duration::from_secs(30);
        let held = daemon.queue.hold(&mut secret, deadline).unwrap();
        let clean_held = daemon.queue.hold(&mut clean, deadline).unwrap();

        let mut client = daemon.client().await;
        let page = client
            .list_flows(v1::ListFlowsRequest::default())
            .await
            .unwrap()
            .into_inner();
        let row = |id: FlowId| {
            page.flows
                .iter()
                .find(|row| row.flow_id == id.to_string())
                .unwrap_or_else(|| panic!("recorded={recorded}: {id} is listed"))
        };
        let refusal = row(secret_id)
            .send_refusal
            .as_ref()
            .unwrap_or_else(|| panic!("recorded={recorded}: the row carries the hard block"));
        assert_eq!(refusal.code, "HOLD_004", "recorded={recorded}");
        assert_eq!(refusal.why, SECRET_WHY, "recorded={recorded}");
        assert!(
            row(clean_id).send_refusal.is_none(),
            "recorded={recorded}: a flow without a secret carries no block"
        );

        drop((held, clean_held, client));
        daemon.shutdown().await;
    }
}

/// Das Detail eines Flusses trägt die Befunde, die der Proxy ihm zugeordnet
/// hat (HUM-057, HUM-058 Zeile 9), mit Aufzeichnung (Detail aus der Datenbank,
/// Befunde aus der Registry) und ohne (alles aus der Registry). Die
/// Aufzeichnung führt keine Befunde; ohne die Registry stünde ein am Cap
/// geblockter Fluss in der Historie ohne `LIMIT_001` und ohne den Vorschlag
/// einer Regel `stream: true`.
#[tokio::test]
async fn get_flow_carries_the_diagnostics_of_the_flow() {
    use humanitl_core::diagnostics::codes::LIMIT_001;
    use humanitl_core::{Diagnostic, FlowEvent, Severity};
    use humanitl_recorder::{Recorder, RecorderSettings, SessionMeta};

    let dir = tempfile::tempdir().unwrap();
    let recorder = Recorder::open(
        &dir.path().join("humanitl.db"),
        &dir.path().join("blobs"),
        RecorderSettings::default(),
    )
    .unwrap();
    let session = SessionId::new();
    recorder.start_session(&SessionMeta {
        id: session,
        started_at: SystemTime::now(),
        sandbox_profile: "default".to_owned(),
        llm_endpoint: None,
        work_dir: "/work".to_owned(),
        agent: "opencode".to_owned(),
    });
    let with_recording = {
        let recorder = recorder.clone();
        Daemon::start_with(&Limits::default(), move |server| {
            server.with_recorder(recorder)
        })
        .await
    };
    for (daemon, recorded) in [(with_recording, true), (Daemon::new().await, false)] {
        let flow = analyzed(session, "upload.example.com");
        if recorded {
            recorder.apply(&flow.received_event());
            recorder.flush().await;
        }
        daemon
            .queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
        daemon.queue.publish(FlowEvent::Diagnostic {
            flow_id: Some(flow.id),
            at: SystemTime::now(),
            diagnostic: Box::new(
                Diagnostic::builder(LIMIT_001, Severity::Warning)
                    .why("the request body is 41943040 bytes".to_owned())
                    .build(),
            ),
        });

        let mut client = daemon.client().await;
        let detail = client
            .get_flow(v1::FlowRef {
                flow_id: flow.id.to_string(),
            })
            .await
            .unwrap()
            .into_inner();
        let codes: Vec<&str> = detail
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.as_str())
            .collect();
        assert_eq!(codes, ["LIMIT_001"], "recorded={recorded}");

        drop(client);
        daemon.shutdown().await;
    }
}

/// `GetFlow` über einen gehaltenen Flow, dessen Aufzeichnung nur die Zeile
/// und keine Nachricht hat, liefert die Kopfzeilen aus der Live-Registry
/// (HUM-250, aus dem Review von HUM-058).
///
/// Ohne sie käme eine nachgebaute Anfrage ohne Kopfzeilen zurück, und ein
/// `Upgrade: websocket` der gehaltenen bliebe verschwiegen. Die Kopfzeilen
/// gehen dabei durch dieselben Masken wie in die Aufzeichnung: Der
/// Zugangsschlüssel steht als `••••` da, nie im Klartext (HUM-140).
#[tokio::test]
#[allow(clippy::too_many_lines)] // Aufbau, Abfrage und drei Prüfungen gehören zusammen.
async fn get_flow_of_a_held_flow_takes_the_request_from_the_registry() {
    use humanitl_core::HeaderMap;
    use humanitl_core::http::HeaderValue;
    use humanitl_recorder::{Recorder, RecorderSettings, SessionMeta};

    const SECRET: &str = "sk-live-0123456789abcdef";

    let dir = tempfile::tempdir().unwrap();
    let recorder = Recorder::open(
        &dir.path().join("humanitl.db"),
        &dir.path().join("blobs"),
        RecorderSettings::default(),
    )
    .unwrap();
    recorder.mask_secret(SECRET, None);
    let session = SessionId::new();
    recorder.start_session(&SessionMeta {
        id: session,
        started_at: SystemTime::now(),
        sandbox_profile: "default".to_owned(),
        llm_endpoint: None,
        work_dir: "/work".to_owned(),
        agent: "opencode".to_owned(),
    });
    let daemon = {
        let recorder = recorder.clone();
        Daemon::start_with(&Limits::default(), move |server| {
            server.with_recorder(recorder)
        })
        .await
    };

    let mut headers = HeaderMap::new();
    headers.insert("host", HeaderValue::from_static("ws.example.com"));
    headers.insert("connection", HeaderValue::from_static("Upgrade"));
    headers.insert("upgrade", HeaderValue::from_static("websocket"));
    headers.insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {SECRET}")).unwrap(),
    );
    headers.insert(
        "content-encoding",
        HeaderValue::from_str(&format!("x-{SECRET}")).unwrap(),
    );
    let mut body = BodyRef::detached([0; 32], 0);
    body.content_type = Some(format!("text/plain; k={SECRET}"));
    let request = HttpRequest::new(
        Method::GET,
        Scheme::Https,
        Authority::with_scheme(HostName::Dns("ws.example.com".to_owned()), Scheme::Https),
        "/v1/realtime",
    )
    .with_headers(headers)
    .with_body(body);
    let mut flow = Flow::new(FlowId::new(), session, SystemTime::now(), request);
    flow.apply(
        TransitionInput::Analyze { findings: vec![] },
        SystemTime::now(),
    )
    .unwrap();
    let id = flow.id;
    // Nur die Zeile, keine Nachricht: so sieht eine Aufzeichnung aus, deren
    // Kopfzeilen nicht geschrieben wurden.
    recorder.apply(&flow.received_event());
    recorder.flush().await;
    daemon
        .queue
        .registry()
        .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
    let held = daemon
        .queue
        .hold(&mut flow, Instant::now() + Duration::from_secs(30))
        .unwrap();

    let mut client = daemon.client().await;
    let detail = client
        .get_flow(v1::FlowRef {
            flow_id: id.to_string(),
        })
        .await
        .unwrap()
        .into_inner();
    let request = detail.request.expect("the detail carries the request");
    let shown: Vec<(String, String)> = request
        .headers
        .iter()
        .map(|header| {
            (
                header.name.clone(),
                String::from_utf8_lossy(&header.value).into_owned(),
            )
        })
        .collect();
    assert!(
        shown.contains(&("upgrade".to_owned(), "websocket".to_owned())),
        "{shown:?}"
    );
    assert!(
        shown.contains(&("authorization".to_owned(), "Bearer ••••".to_owned())),
        "{shown:?}"
    );
    assert!(
        !shown.iter().any(|(_, value)| value.contains(SECRET)),
        "the key never leaves in clear: {shown:?}"
    );
    // Auch die Angaben zum Body kommen maskiert (HUM-250, Review).
    let body = request.body.expect("the live body reference");
    assert_eq!(body.content_type, "text/plain; k=••••");
    assert_eq!(body.content_encoding, "x-••••");

    drop(held);
    drop(client);
    daemon.shutdown().await;
}

/// Während einer Störung fehlt die Zeile des Flows ganz, und `GetFlow` fällt
/// auf die Registry zurück. Auch dort verlässt der Zugangsschlüssel den
/// Daemon nur maskiert: in Kopfzeilen, Pfad und Ziel (HUM-250, Review).
#[tokio::test]
async fn get_flow_from_the_registry_alone_is_masked_like_the_recording() {
    use humanitl_core::HeaderMap;
    use humanitl_core::http::HeaderValue;
    use humanitl_recorder::{Recorder, RecorderSettings};

    const SECRET: &str = "sk-live-0123456789abcdef";

    let dir = tempfile::tempdir().unwrap();
    let recorder = Recorder::open(
        &dir.path().join("humanitl.db"),
        &dir.path().join("blobs"),
        RecorderSettings::default(),
    )
    .unwrap();
    recorder.mask_secret(SECRET, None);
    let daemon = {
        let recorder = recorder.clone();
        Daemon::start_with(&Limits::default(), move |server| {
            server.with_recorder(recorder)
        })
        .await
    };

    let mut headers = HeaderMap::new();
    headers.insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {SECRET}")).unwrap(),
    );
    let request = HttpRequest::new(
        Method::GET,
        Scheme::Https,
        Authority::with_scheme(HostName::Dns("api.example.com".to_owned()), Scheme::Https),
        format!("/v1/x?key={SECRET}"),
    )
    .with_headers(headers)
    .with_body(BodyRef::detached([0; 32], 0));
    let session = SessionId::new();
    let flow = Flow::new(FlowId::new(), session, SystemTime::now(), request);
    // Keine Zeile in der Aufzeichnung: nur die Registry kennt den Flow.
    daemon
        .queue
        .registry()
        .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));

    let mut client = daemon.client().await;
    let detail = client
        .get_flow(v1::FlowRef {
            flow_id: flow.id.to_string(),
        })
        .await
        .unwrap()
        .into_inner();
    let shown = format!("{detail:?}");
    assert!(!shown.contains(SECRET), "the key leaves in clear: {shown}");
    let request = detail.request.expect("the detail carries the request");
    assert_eq!(request.path_and_query, "/v1/x?key=••••");
    assert!(
        request.headers.iter().any(
            |header| header.name == "authorization" && header.value == "Bearer ••••".as_bytes()
        ),
        "{:?}",
        request.headers
    );

    drop(client);
    daemon.shutdown().await;
}

/// Wer sich während einer Störung der Aufzeichnung verbindet, bekommt ihren
/// Befund als erstes Ereignis, obwohl er im Strom längst vorbei ist
/// (HUM-250).
#[tokio::test]
async fn a_late_subscriber_hears_of_a_running_recorder_outage() {
    use humanitl_recorder::{Recorder, RecorderSettings};

    let dir = tempfile::tempdir().unwrap();
    let recorder = Recorder::open(
        &dir.path().join("humanitl.db"),
        &dir.path().join("blobs"),
        RecorderSettings::default(),
    )
    .unwrap();
    // Ein Flow ohne Sitzung: Seine Zeile scheitert, und die Aufzeichnung ist
    // gestört, bis eine Transaktion wieder ohne Fehler durchgeht.
    recorder.apply(&received(SessionId::new(), "api.example.com").received_event());
    recorder.flush().await;
    assert_eq!(recorder.outage().len(), 1);

    let daemon = {
        let recorder = recorder.clone();
        Daemon::start_with(&Limits::default(), move |server| {
            server.with_recorder(recorder)
        })
        .await
    };
    let mut client = daemon.client().await;
    let mut stream = client
        .subscribe(v1::SubscribeRequest::default())
        .await
        .unwrap()
        .into_inner();
    let first = next_event(&mut stream).await;
    let Some(v1::flow_event::Event::Diagnostic(diagnostic)) = first.event else {
        panic!("the outage comes first, got {first:?}");
    };
    assert_eq!(diagnostic.code, "RECORDER_003");

    drop(stream);
    drop(client);
    daemon.shutdown().await;
}

/// Ein Schlüssel als registrierbarer Hostname steht auch im Rückfall von
/// `GetFlow` in keiner Domain im Klartext: weder in `summary.apex` noch in
/// `domain.apex` (HUM-250, Review Runde 2).
#[tokio::test]
async fn get_flow_from_the_registry_masks_a_secret_in_the_apex() {
    use humanitl_recorder::{Recorder, RecorderSettings};

    const SECRET: &str = "sk-live-0123456789abcdef";

    let dir = tempfile::tempdir().unwrap();
    let recorder = Recorder::open(
        &dir.path().join("humanitl.db"),
        &dir.path().join("blobs"),
        RecorderSettings::default(),
    )
    .unwrap();
    recorder.mask_secret(SECRET, None);
    let daemon = {
        let recorder = recorder.clone();
        Daemon::start_with(&Limits::default(), move |server| {
            server.with_recorder(recorder)
        })
        .await
    };
    let session = SessionId::new();
    let flow = received(session, &format!("{SECRET}.com"));
    daemon
        .queue
        .registry()
        .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));

    let mut client = daemon.client().await;
    let detail = client
        .get_flow(v1::FlowRef {
            flow_id: flow.id.to_string(),
        })
        .await
        .unwrap()
        .into_inner();
    let shown = format!("{detail:?}");
    assert!(!shown.contains(SECRET), "the key leaves in clear: {shown}");

    drop(client);
    daemon.shutdown().await;
}
