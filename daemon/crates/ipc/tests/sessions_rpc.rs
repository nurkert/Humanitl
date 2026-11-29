//! `Sessions` von Ende zu Ende über dem Fake (GitHub #144): derselbe Bau wie
//! im Daemon, über einer gespielten Sitzung mit echten Holds, deren Fristen
//! wirklich ablaufen.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use humanitl_ipc::fake::{FakeDaemon, FakeOptions, Session};
use humanitl_ipc::{DaemonApi, DaemonService, v1};
use tokio_stream::StreamExt as _;
use tonic::Request;

/// Zwei Anfragen, die gehalten werden: Die erste läuft nach 1,5 s ab, die
/// zweite wartet eine Minute.
const TWO_HOLDS: &str = r#"
{"t_ms":0,"type":"session","session_id":"018f0144-0000-7000-8000-000000000001"}
{"t_ms":400,"type":"request","flow_id":"018f0144-0000-7000-8000-000000010000","method":"GET","host":"registry.npmjs.org","path":"/lodash"}
{"t_ms":410,"type":"findings","flow_id":"018f0144-0000-7000-8000-000000010000","findings":[]}
{"t_ms":420,"type":"hold","flow_id":"018f0144-0000-7000-8000-000000010000","timeout_ms":1500}
{"t_ms":900,"type":"request","flow_id":"018f0144-0000-7000-8000-000000020000","method":"GET","host":"pypi.org","path":"/simple/"}
{"t_ms":910,"type":"findings","flow_id":"018f0144-0000-7000-8000-000000020000","findings":[]}
{"t_ms":920,"type":"hold","flow_id":"018f0144-0000-7000-8000-000000020000","timeout_ms":60000}
"#;

/// Der Flow, dessen Frist abläuft.
const EXPIRES: &str = "018f0144-0000-7000-8000-000000010000";

fn daemon() -> Arc<FakeDaemon> {
    let session = Session::parse(TWO_HOLDS).expect("the session parses");
    Arc::new(FakeDaemon::new(session, FakeOptions::default()))
}

fn snapshot(event: &v1::SessionsEvent) -> Option<&v1::SessionStatus> {
    match event.event.as_ref()? {
        v1::sessions_event::Event::Snapshot(status) => Some(status),
        _ => None,
    }
}

/// Ohne `follow` mit einer laufenden Sitzung: genau ein `snapshot` und ein
/// `daemon`, dann endet der Strom.
#[tokio::test]
async fn without_follow_one_running_session_gives_one_snapshot_and_one_daemon() {
    let daemon = daemon();
    let service = DaemonService::new(Arc::clone(&daemon), "token");
    let mut request = Request::new(v1::SessionsRequest::default());
    request
        .metadata_mut()
        .insert(humanitl_ipc::TOKEN_METADATA_KEY, "token".parse().unwrap());
    let stream = v1::humanitl_server::Humanitl::sessions(&service, request)
        .await
        .expect("the call is answered")
        .into_inner();
    let events: Vec<v1::SessionsEvent> = tokio::time::timeout(
        Duration::from_secs(10),
        stream.map(|event| event.expect("no error")).collect(),
    )
    .await
    .expect("the stream ends by itself");

    assert_eq!(events.len(), 2, "{events:?}");
    let status = snapshot(&events[0]).expect("first the snapshot");
    assert_eq!(status.session_id, "018f0144-0000-7000-8000-000000000001");
    assert_eq!(status.state, v1::SandboxState::Running as i32);
    assert_eq!(status.holds.as_ref().map(|holds| holds.count), Some(0));
    let Some(v1::sessions_event::Event::Daemon(service_status)) = &events[1].event else {
        panic!("then the daemon: {events:?}");
    };
    assert_eq!(service_status.sessions, 1);
    assert_eq!(service_status.state, v1::ServiceState::Running as i32);
}

/// Mit `follow`: zwei Anfragen gehalten, eine Frist läuft ab. Die Zahl der
/// Holds geht 0, 1, 2, 1; `last_block` nennt die abgelaufene Frist, und
/// `expiries.count` steht auf 1.
#[tokio::test]
async fn follow_shows_holds_rise_and_fall_and_a_passed_deadline() {
    let daemon = daemon();
    let mut stream = daemon
        .sessions(v1::SessionsRequest {
            session_ids: Vec::new(),
            follow: true,
        })
        .expect("the fake answers");
    let mut counts: Vec<u32> = Vec::new();
    let mut last = None;
    let mut player = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, stream.next()).await {
        let Some(status) = snapshot(&event) else {
            // Der erste Stand ist da; erst jetzt beginnt die Sitzung.
            if player.is_none() {
                player = Some(daemon.start());
            }
            continue;
        };
        let count = status.holds.as_ref().map_or(0, |holds| holds.count);
        if counts.last() != Some(&count) {
            counts.push(count);
        }
        last = Some(status.clone());
        if counts == [0, 1, 2, 1]
            && status
                .expiries
                .as_ref()
                .is_some_and(|expiries| expiries.count == 1)
        {
            break;
        }
    }
    assert_eq!(counts, [0, 1, 2, 1]);
    let last = last.expect("snapshots came");
    let block = last.last_block.expect("a request was not delivered");
    assert_eq!(block.flow_id, EXPIRES);
    assert_eq!(block.host, "registry.npmjs.org");
    assert_eq!(block.outcome, v1::WhyOutcome::DeadlinePassed as i32);
    let expiries = last.expiries.expect("expiries");
    assert_eq!(expiries.count, 1);
    assert!(expiries.last_at.is_some());
    let holds = last.holds.expect("holds");
    assert_eq!(
        holds.nearest_flow_id,
        "018f0144-0000-7000-8000-000000020000"
    );
    assert!(holds.nearest_deadline.is_some());
    assert!(
        last.revision >= 4,
        "one revision per change: {}",
        last.revision
    );
}

/// `Info.capabilities` nennt `sessions.status`.
#[tokio::test]
async fn the_fake_names_the_capability() {
    let info = daemon().info().await;
    assert!(
        info.capabilities
            .iter()
            .any(|name| name == "sessions.status"),
        "{:?}",
        info.capabilities
    );
}
