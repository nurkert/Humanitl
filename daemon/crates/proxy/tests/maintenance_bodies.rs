//! Die Wartung des Agent-Depots behält keine Bodies (GitHub #281).
//!
//! Der Handler liest die Art der Sitzung, wenn er einen Flow ihr zuordnet,
//! und die Aufzeichnung schreibt danach Anfrage und Antwort mit Kopfzeilen
//! und Größe, aber ohne Body. Eine Sitzung mit Projekt zeichnet die Bodies
//! auf wie immer.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use humanitl_core::{FlowEvent, FlowId};
use humanitl_findings::FindingsSettings;
use humanitl_proxy::{SessionKind, SessionState, Tier1Scanner};
use humanitl_recorder::{Dir, MessageRecord};
use hyper::StatusCode;
use support::{FakeUpstream, Proxy, ProxyBuilder, body_string, post};

/// Was ein Austausch mit dem Anmelde-Endpunkt eines Herstellers trägt.
const SECRET: &str = r#"{"grant_type":"authorization_code","code":"never-recorded"}"#;

async fn proxy(kind: SessionKind) -> Proxy {
    ProxyBuilder::new()
        .passthrough()
        .recording(true)
        .session_kind(kind)
        .start()
        .await
}

/// Schickt `SECRET` an `/echo` und liefert die aufgezeichneten Nachrichten
/// des Flows, Anfrage zuerst.
async fn exchange(proxy: &Proxy, upstream: &FakeUpstream) -> (FlowId, Vec<MessageRecord>) {
    let mut events = proxy.events();
    let mut client = proxy.client().await;
    let response = client
        .send(post(
            &format!("http://127.0.0.1:{}/echo", upstream.port()),
            SECRET,
        ))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_string(response.into_body()).await, SECRET);
    let FlowEvent::Recorded { flow_id, .. } = events.wait_for("recorded").await else {
        panic!("recorded is recorded");
    };
    let recorder = proxy.recorder.as_ref().expect("recording is on");
    recorder.flush().await;
    let mut messages = recorder.get_flow(flow_id).await.unwrap().unwrap().messages;
    messages.sort_by_key(|message| message.dir != Dir::Request);
    (flow_id, messages)
}

fn len() -> u64 {
    u64::try_from(SECRET.len()).unwrap()
}

/// Ein Flow der Wartung steht mit Methode, Host, Pfad, Status und Größen in
/// der Aufzeichnung, aber ohne ein Byte seiner Bodies.
///
/// Mutationsbeweis: Setzt `FlowHandler::new_flow` die Art der Sitzung nicht
/// an den Flow, oder gibt `FlowHandler::recorder_of` die Aufzeichnung ohne
/// `with_bodies` weiter, ist der Test rot.
#[tokio::test(flavor = "multi_thread")]
async fn a_maintenance_flow_leaves_no_body_in_the_store() {
    let upstream = FakeUpstream::plain().await;
    let proxy = proxy(SessionKind::Maintenance).await;
    let (flow, messages) = exchange(&proxy, &upstream).await;

    assert_eq!(
        messages
            .iter()
            .map(|message| (
                message.dir,
                message.body.size,
                message.body.inline.is_some()
            ))
            .collect::<Vec<_>>(),
        [(Dir::Request, len(), false), (Dir::Response, len(), false)]
    );
    let detail = proxy
        .recorder
        .as_ref()
        .unwrap()
        .get_flow(flow)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detail.summary.method, "POST");
    assert_eq!(detail.summary.path, "/echo");
    assert_eq!(detail.summary.status, Some(200));
    assert_eq!(detail.summary.request_size, len());
    assert_eq!(detail.summary.response_size, Some(len()));
    // Und nirgends sonst: keine Datei im Blob-Speicher.
    let blobs = proxy.data_dir().join("blobs");
    let files = walk(&blobs);
    assert!(files.is_empty(), "{files:?}");
}

/// Eine Sitzung mit Projekt zeichnet dieselben Bodies auf wie immer.
///
/// Mutationsbeweis: Lässt `FlowHandler::new_flow` die Bodies jedes Flows
/// fallen, ist der Test rot.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_flow_keeps_its_bodies() {
    let upstream = FakeUpstream::plain().await;
    let proxy = proxy(SessionKind::Project).await;
    let (_, messages) = exchange(&proxy, &upstream).await;

    assert_eq!(
        messages
            .iter()
            .map(|message| (message.dir, message.body.inline.as_deref()))
            .collect::<Vec<_>>(),
        [
            (Dir::Request, Some(SECRET.as_bytes())),
            (Dir::Response, Some(SECRET.as_bytes())),
        ]
    );
}

/// Was gilt, entscheidet der Start der Sitzung: Nach dem Wechsel zur
/// Wartung behält der nächste Flow keinen Body, nach dem Wechsel zurück
/// wieder alle.
#[tokio::test(flavor = "multi_thread")]
async fn the_kind_of_the_session_that_runs_decides() {
    let upstream = FakeUpstream::plain().await;
    let proxy = proxy(SessionKind::Project).await;
    let state = || SessionState::for_config(humanitl_config::AskMode::Ui, 30, None);

    proxy.settings.set(state().for_maintenance());
    let (_, maintenance) = exchange(&proxy, &upstream).await;
    proxy.settings.set(state());
    let (_, project) = exchange(&proxy, &upstream).await;

    assert!(
        maintenance
            .iter()
            .all(|message| message.body.inline.is_none())
    );
    assert!(project.iter().all(|message| message.body.inline.is_some()));
}

/// Ein Fund im Body eines Flows der Wartung steht ohne den Anfang des Werts,
/// mit Art, Ort und Hash; in einer Sitzung mit Projekt behält er ihn.
///
/// Mutationsbeweis: Gibt der Handler die Funde über `self.inner.recorder`
/// statt über `FlowHandler::recorder_of` weiter, behält der Fund der Wartung
/// seinen Anfang (rot).
#[tokio::test(flavor = "multi_thread")]
async fn a_maintenance_flow_keeps_no_part_of_a_found_value() {
    const TOKEN_BODY: &str = r#"{"note":"ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8"}"#;
    let upstream = FakeUpstream::plain().await;
    let mut prefixes = Vec::new();
    for kind in [SessionKind::Maintenance, SessionKind::Project] {
        let proxy = ProxyBuilder::new()
            .passthrough()
            .recording(true)
            .scanner(Arc::new(
                Tier1Scanner::new(&FindingsSettings::default()).unwrap(),
            ))
            .session_kind(kind)
            .start()
            .await;
        let mut events = proxy.events();
        let mut client = proxy.client().await;
        let response = client
            .send(post(
                &format!("http://127.0.0.1:{}/echo", upstream.port()),
                TOKEN_BODY,
            ))
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let FlowEvent::Recorded { flow_id, .. } = events.wait_for("recorded").await else {
            panic!("recorded is recorded");
        };
        let recorder = proxy.recorder.as_ref().expect("recording is on");
        recorder.flush().await;
        let findings = recorder.get_flow(flow_id).await.unwrap().unwrap().findings;
        let body: Vec<_> = findings
            .iter()
            .filter(|finding| finding.location == "body")
            .collect();
        assert!(!body.is_empty(), "the token is found: {findings:?}");
        assert!(body.iter().all(|finding| finding.value_hash != [0; 32]));
        prefixes.push(
            body.iter()
                .map(|finding| finding.display_prefix.clone())
                .collect::<Vec<_>>(),
        );
    }
    assert!(prefixes[0].iter().all(String::is_empty), "{prefixes:?}");
    assert!(
        prefixes[1].iter().all(|prefix| !prefix.is_empty()),
        "{prefixes:?}"
    );
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}
