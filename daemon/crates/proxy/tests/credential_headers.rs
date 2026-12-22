//! Zugangsdaten in Kopfzeilen: unverändert zum Ziel, nie in eine Datei
//! (GitHub #312).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::path::Path;

use humanitl_core::http::HeaderValue;
use humanitl_core::{
    Authority, Decision, HeaderMap, HeaderName, HostName, HttpRequest, Method, Scheme, SecretMasks,
};
use support::{FakeUpstream, Proxy, ProxyBuilder};

/// Kommt in jedem Geheimnis dieser Tests vor.
const MARKER: &str = "zq-credential-9917";

/// Was ein Agent mit eigener Anmeldung schicken kann.
fn credentials() -> Vec<(&'static str, String)> {
    [
        ("authorization", "Bearer "),
        ("cookie", "sid="),
        ("x-api-key", ""),
        ("x-goog-api-key", ""),
        ("private-token", ""),
    ]
    .into_iter()
    .map(|(name, head)| (name, format!("{head}{MARKER}-{name}")))
    .collect()
}

/// Schickt die Kopfzeilen an `/echo`; der Fake-Upstream nennt, was ankam.
async fn send(proxy: &Proxy, upstream: &FakeUpstream) -> String {
    let mut events = proxy.events();
    let port = upstream.port();
    let mut head =
        format!("GET http://127.0.0.1:{port}/echo HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\n");
    for (name, value) in credentials() {
        for part in [name, ": ", value.as_str(), "\r\n"] {
            head.push_str(part);
        }
    }
    head.push_str("proxy-authorization: Basic ");
    head.push_str(MARKER);
    head.push_str("\r\nconnection: close\r\n\r\n");
    let answer = proxy.raw_exchange(&head, b"").await;
    events.wait_for("recorded").await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    proxy.recorder.as_ref().unwrap().flush().await;
    answer
}

fn assert_arrived(answer: &str) {
    for (name, value) in credentials() {
        assert!(answer.contains(&value), "{name} arrives as sent: {answer}");
    }
    assert!(!answer.contains('•'), "{answer}");
}

/// Keine Datei unter `dir` trägt [`MARKER`]; die Kopfzeilen stehen maskiert.
fn assert_not_on_disk(dir: &Path) {
    let mut files = 0;
    let mut masked = false;
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            files += 1;
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            assert!(!text.contains(MARKER), "{} has it", path.display());
            masked |= text.contains("Bearer ••••") && text.contains("sid=••••");
        }
    }
    assert!(files > 0 && masked, "the recording was searched");
}

/// Die Antwort des Fake-Upstreams nennt die Kopfzeilen im Rumpf, und Rümpfe
/// maskiert die Aufzeichnung nicht; deshalb eine Sitzung ohne Bodies.
fn recording() -> ProxyBuilder {
    ProxyBuilder::new()
        .recording(true)
        .session_kind(humanitl_proxy::SessionKind::Maintenance)
}

#[tokio::test(flavor = "multi_thread")]
async fn credentials_reach_the_target_and_no_file() {
    let upstream = FakeUpstream::matrix().await;
    let proxy = recording().passthrough().start().await;
    assert_arrived(&send(&proxy, &upstream).await);
    assert_not_on_disk(&proxy.data_dir());
}

/// Eine Oberfläche sieht die gehaltene Anfrage maskiert und schickt sie nach
/// einer Bearbeitung so zurück: Zum Ziel geht der Wert des Agenten.
///
/// Mutationsbeweis: Ohne `restore_headers` in `apply_edit` kommen die Punkte
/// beim Ziel an (rot).
#[tokio::test(flavor = "multi_thread")]
async fn an_edit_of_the_masked_view_sends_the_values_of_the_agent() {
    let upstream = FakeUpstream::matrix().await;
    let proxy = recording().start().await;
    let mut shown = HeaderMap::new();
    for (name, value) in credentials() {
        let text = SecretMasks::default().header_text(name, value.as_bytes());
        shown.append(
            HeaderName::from_static(name),
            HeaderValue::from_bytes(text.as_bytes()).unwrap(),
        );
    }
    shown.append("x-edited-by", HeaderValue::from_static("a-person"));
    let authority = Authority::new(HostName::parse("127.0.0.1").unwrap(), upstream.port());
    let _decider = proxy.decide_with(Decision::AllowEdited {
        request: Box::new(
            HttpRequest::new(Method::GET, Scheme::Http, authority, "/echo").with_headers(shown),
        ),
    });
    let answer = send(&proxy, &upstream).await;
    assert_arrived(&answer);
    assert!(answer.contains("a-person"), "{answer}");
    assert_not_on_disk(&proxy.data_dir());
}
