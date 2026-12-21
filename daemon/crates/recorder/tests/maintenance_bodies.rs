//! Die Wartung des Agent-Depots behält keine Bodies (GitHub #281).
//!
//! Zwei Hälften: Eine Aufzeichnung mit [`BodyRecording::Dropped`] schreibt
//! Kopfzeilen und Größen, aber keinen Body, weder inline noch als Datei; und
//! beim Öffnen fallen die Bodies, die eine frühere Fassung für Sitzungen ohne
//! Projektstart aufgezeichnet hat, samt den Dateien, auf die danach niemand
//! mehr zeigt.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use humanitl_core::http::HeaderValue;
use humanitl_core::{
    Authority, BodyRecording, Finding, FindingKind, FindingLocation, FlowEvent, FlowId, HeaderMap,
    HostName, HttpRequest, Method, Scheme, SessionId, Tier,
};
use humanitl_recorder::{BlobStore, Dir, Recorder, RecorderSettings, SessionMeta};
use sha2::Digest as _;

/// Inline bis 64 Bytes, gespeichert bis 64 KiB.
fn settings() -> RecorderSettings {
    RecorderSettings::new(64, 64 * 1024, 0)
}

struct Store {
    _dir: tempfile::TempDir,
    db: PathBuf,
    blobs: PathBuf,
}

impl Store {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("humanitl.db");
        let blobs = dir.path().join("blobs");
        Self {
            _dir: dir,
            db,
            blobs,
        }
    }

    fn open(&self) -> Recorder {
        Recorder::open(&self.db, &self.blobs, settings()).unwrap()
    }

    fn conn(&self) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        conn
    }

    /// `(dir, body_inline IS NOT NULL, blob_sha256 IS NOT NULL, size)` je
    /// Nachricht des Flows, sortiert nach Richtung.
    fn messages(&self, flow: &str) -> Vec<(String, bool, bool, i64)> {
        let conn = self.conn();
        let mut statement = conn
            .prepare(
                "SELECT dir, body_inline IS NOT NULL, blob_sha256 IS NOT NULL, size \
                 FROM messages WHERE flow_id = ?1 ORDER BY dir",
            )
            .unwrap();
        statement
            .query_map([flow], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// Alle Dateien im Blob-Speicher, Temp-Dateien eingeschlossen.
    fn blob_files(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.push(path);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.blobs, &mut out);
        out
    }
}

fn session(recorder: &Recorder, work_dir: &str) -> SessionId {
    let id = SessionId::new();
    recorder.start_session(&SessionMeta {
        id,
        started_at: SystemTime::now(),
        sandbox_profile: "default".to_owned(),
        llm_endpoint: None,
        work_dir: work_dir.to_owned(),
        agent: String::new(),
    });
    id
}

fn received(recorder: &Recorder) -> FlowId {
    let flow = FlowId::new();
    recorder.apply(&FlowEvent::Received {
        flow_id: flow,
        at: SystemTime::now(),
        request: Box::new(HttpRequest::new(
            Method::POST,
            Scheme::Https,
            Authority::with_scheme(HostName::parse("auth.example").unwrap(), Scheme::Https),
            "/token",
        )),
    });
    flow
}

fn json_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", HeaderValue::from_static("application/json"));
    headers
}

/// Ein Flow mit kleiner Anfrage (inline), großer gepufferter Anfrage als
/// bearbeitete Fassung (Blob) und gestreamter großer Antwort (Temp-Datei,
/// dann Blob), alles über `recorder`.
async fn exchange(recorder: &Recorder, response: &[u8]) -> FlowId {
    let flow = received(recorder);
    recorder
        .store_message(
            flow,
            Dir::Request,
            &json_headers(),
            Bytes::from_static(b"{\"code\":\"abc\"}"),
        )
        .await
        .unwrap();
    recorder
        .store_message(
            flow,
            Dir::RequestEdited,
            &json_headers(),
            Bytes::from(vec![b'r'; 500]),
        )
        .await
        .unwrap();
    let mut sink = recorder.begin_response(flow, &json_headers());
    for piece in response.chunks(100) {
        sink.chunk(piece);
    }
    sink.finish(200).unwrap();
    recorder.flush().await;
    flow
}

/// Eine Aufzeichnung ohne Bodies schreibt die Zeilen mit voller Größe, aber
/// ohne Inhalt, und legt keine Datei an, auch keine Temp-Datei.
///
/// Mutationsbeweis: Prüft `Recorder::store_message` die Einstellung nicht,
/// oder reicht `Recorder::begin` sie nicht an den Mitschnitt weiter, ist der
/// Test rot.
#[tokio::test]
async fn a_flow_without_bodies_leaves_no_body_in_the_store() {
    let store = Store::new();
    let recorder = store.open();
    session(&recorder, "");
    let flow = exchange(
        &recorder.with_bodies(BodyRecording::Dropped),
        &[b'x'; 1_000],
    )
    .await;

    assert_eq!(
        store.messages(&flow.to_string()),
        [
            ("request".to_owned(), false, false, 14),
            ("request_edited".to_owned(), false, false, 500),
            ("response".to_owned(), false, false, 1_000),
        ]
    );
    assert!(store.blob_files().is_empty(), "{:?}", store.blob_files());

    // Die Größe der Antwort steht auch am Flow, wie bei jedem anderen.
    let size: i64 = store
        .conn()
        .query_row(
            "SELECT response_size FROM flows WHERE id = ?1",
            [flow.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(size, 1_000);

    // Gelesen sieht die Nachricht leer aus, nicht wie ein anderer Body.
    let detail = recorder.get_flow(flow).await.unwrap().unwrap();
    for message in &detail.messages {
        assert!(message.body.inline.is_none());
        assert_eq!(message.body.sha256, [0; 32]);
    }
}

/// Dieselben Nachrichten über die gewöhnliche Aufzeichnung behalten ihre
/// Bodies: inline der kleine, als Datei die großen.
///
/// Gegenprobe zu `a_flow_without_bodies_leaves_no_body_in_the_store`: Der
/// gewöhnliche Weg bleibt, wie er war.
#[tokio::test]
async fn an_ordinary_flow_keeps_its_bodies() {
    let store = Store::new();
    let recorder = store.open();
    session(&recorder, "/home/x/projekt");
    let flow = exchange(&recorder, &[b'x'; 1_000]).await;

    assert_eq!(
        store.messages(&flow.to_string()),
        [
            ("request".to_owned(), true, false, 14),
            ("request_edited".to_owned(), false, true, 500),
            ("response".to_owned(), false, true, 1_000),
        ]
    );
    assert_eq!(store.blob_files().len(), 2);
    // `with_bodies(Kept)` ist dasselbe wie das Original.
    let again = exchange(&recorder.with_bodies(BodyRecording::Kept), &[b'y'; 1_000]).await;
    assert_eq!(store.messages(&again.to_string()).len(), 3);
    assert!(
        store
            .messages(&again.to_string())
            .iter()
            .all(|(_, inline, blob, _)| inline ^ blob)
    );
}

/// Was eine frühere Fassung für eine Sitzung ohne Projektstart aufzeichnete,
/// fällt beim nächsten Öffnen (Migration V15) samt den Dateien, auf die
/// danach niemand mehr zeigt; eine Sitzung mit Projekt behält alles, auch
/// einen Blob, den beide teilen. Der Schritt läuft einmal: Ein zweites Öffnen
/// ändert nichts, auch nicht an Bodies, die danach in einer Sitzung ohne
/// Projekt entstanden.
///
/// Mutationsbeweis: Ohne das `UPDATE` in `V15__maintenance_bodies.sql`
/// bleiben die Bodies (rot); trifft es jede Sitzung statt nur die ohne
/// Projekt, verliert auch die gewöhnliche ihre (rot); ohne
/// `remove_pending_blobs` in `Recorder::open` bleibt die Datei nur der
/// Wartung liegen (rot).
#[tokio::test]
async fn the_next_start_removes_old_bodies_of_maintenance_sessions_once() {
    let store = Store::new();
    let shared = vec![b's'; 700];
    let (maintenance, ordinary, only_maintenance) = {
        let recorder = store.open();
        // So schrieb eine frühere Fassung: mit Bodies, auch in der Wartung.
        session(&recorder, "");
        let maintenance = exchange(&recorder, &shared).await;
        let only_maintenance = exchange(&recorder, &[b'm'; 900]).await;
        session(&recorder, "/home/x/projekt");
        let ordinary = exchange(&recorder, &shared).await;
        recorder.flush().await;
        (maintenance, ordinary, only_maintenance)
    };
    // Die Datenbank, wie V14 sie hinterließ.
    store
        .conn()
        .execute_batch("DROP TABLE pending_blob_removals; PRAGMA user_version = 14;")
        .unwrap();
    let shared_sha: [u8; 32] = sha2::Sha256::digest(&shared).into();
    let maintenance_sha: [u8; 32] = sha2::Sha256::digest([b'm'; 900]).into();
    let edited_sha: [u8; 32] = sha2::Sha256::digest([b'r'; 500]).into();
    let blobs = BlobStore::open(&store.blobs).unwrap();
    assert!(blobs.contains(&maintenance_sha));

    let reopened = store.open();
    let after_first = (
        store.messages(&maintenance.to_string()),
        store.messages(&only_maintenance.to_string()),
        store.messages(&ordinary.to_string()),
    );
    // Ein Flow ohne Projekt, der nach der Migration mit Bodies entsteht
    // (etwa Verkehr ohne Sandbox in einem Test): Ihn nimmt kein späterer
    // Start mehr; über Bodies entscheidet ab hier die Art der Sitzung.
    session(&reopened, "");
    let later = exchange(&reopened, &[b'l'; 800]).await;
    let later_rows = store.messages(&later.to_string());
    assert!(later_rows.iter().all(|(_, inline, blob, _)| inline ^ blob));
    drop(reopened);
    for flow in [&after_first.0, &after_first.1] {
        assert_eq!(
            flow.iter()
                .map(|(dir, inline, blob, size)| (dir.as_str(), *inline, *blob, *size))
                .collect::<Vec<_>>(),
            [
                ("request", false, false, 14),
                ("request_edited", false, false, 500),
                ("response", false, false, flow[2].3),
            ]
        );
    }
    assert_eq!(after_first.0[2].3, 700);
    assert_eq!(after_first.1[2].3, 900);
    assert_eq!(
        after_first.2,
        [
            ("request".to_owned(), true, false, 14),
            ("request_edited".to_owned(), false, true, 500),
            ("response".to_owned(), false, true, 700),
        ]
    );
    // Die Datei nur der Wartung ist weg; die geteilten bleiben, weil die
    // Sitzung mit Projekt sie noch nennt.
    assert!(!blobs.contains(&maintenance_sha));
    assert!(blobs.contains(&shared_sha));
    assert!(blobs.contains(&edited_sha));
    let files = store.blob_files().len();

    // Ein zweiter Start findet nichts mehr und ändert nichts.
    drop(store.open());
    assert_eq!(store.messages(&maintenance.to_string()), after_first.0);
    assert_eq!(store.messages(&only_maintenance.to_string()), after_first.1);
    assert_eq!(store.messages(&ordinary.to_string()), after_first.2);
    assert_eq!(store.messages(&later.to_string()), later_rows);
    assert_eq!(store.blob_files().len(), files);
}

/// Die Datenbank, wie V14 sie hinterließ: ohne Vormerkungen, Stand 14.
fn back_to_v14(store: &Store) {
    store
        .conn()
        .execute_batch("DROP TABLE pending_blob_removals; PRAGMA user_version = 14;")
        .unwrap();
}

/// Ein Fund im Body und einer in einer Kopfzeile.
fn findings() -> Vec<Finding> {
    vec![
        Finding::new(
            FindingKind::Jwt,
            0..10,
            FindingLocation::Body,
            Tier::Checksum,
            "bodysecretvalue",
        ),
        Finding::new(
            FindingKind::Jwt,
            0..10,
            FindingLocation::Header(humanitl_core::http::HeaderName::from_static(
                "authorization",
            )),
            Tier::Checksum,
            "headersecretvalue",
        ),
    ]
}

/// `(location, display_prefix, length of value_hash)` je Fund des Flows.
fn stored_findings(store: &Store, flow: FlowId) -> Vec<(String, String, usize)> {
    let conn = store.conn();
    let mut statement = conn
        .prepare(
            "SELECT location, display_prefix, value_hash FROM findings \
             WHERE flow_id = ?1 ORDER BY idx",
        )
        .unwrap();
    statement
        .query_map([flow.to_string()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, Vec<u8>>(2)?.len()))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Ein Fund im Body eines Flows ohne Bodies steht ohne den Anfang des
/// Werts; sein Hash bleibt, und ein Fund in einer Kopfzeile behält beides.
/// Die gewöhnliche Aufzeichnung behält den Anfang auch im Body.
///
/// Mutationsbeweis: Leert `Recorder::store_findings` den Anfang nicht, ist
/// der Test rot.
#[tokio::test]
async fn a_body_finding_without_bodies_keeps_no_part_of_the_value() {
    let store = Store::new();
    let recorder = store.open();
    session(&recorder, "");
    let dropped = recorder.with_bodies(BodyRecording::Dropped);
    let flow = received(&dropped);
    dropped.store_findings(flow, &findings());
    let kept = received(&recorder);
    recorder.store_findings(kept, &findings());
    recorder.flush().await;

    assert_eq!(
        stored_findings(&store, flow),
        [
            ("body".to_owned(), String::new(), 32),
            (
                "header:authorization".to_owned(),
                findings_prefix("headersecretvalue"),
                32
            ),
        ]
    );
    assert_eq!(
        stored_findings(&store, kept),
        [
            ("body".to_owned(), findings_prefix("bodysecretvalue"), 32),
            (
                "header:authorization".to_owned(),
                findings_prefix("headersecretvalue"),
                32
            ),
        ]
    );
}

/// Der Anfang, den [`Finding::new`] für `value` speichert.
fn findings_prefix(value: &str) -> String {
    Finding::new(
        FindingKind::Jwt,
        0..1,
        FindingLocation::Body,
        Tier::Regex,
        value,
    )
    .display_prefix
}

/// Die Migration nimmt den alten Funden im Body einer Sitzung ohne Projekt
/// den Anfang des Werts; Funde in Kopfzeilen und alle Funde einer Sitzung
/// mit Projekt bleiben, wie sie waren.
///
/// Mutationsbeweis: Ohne das `UPDATE findings` in
/// `V15__maintenance_bodies.sql` behält der alte Fund seinen Anfang (rot).
#[tokio::test]
async fn the_next_start_removes_the_value_start_of_old_body_findings() {
    let store = Store::new();
    let (maintenance, ordinary) = {
        let recorder = store.open();
        session(&recorder, "");
        let maintenance = received(&recorder);
        recorder.store_findings(maintenance, &findings());
        session(&recorder, "/home/x/projekt");
        let ordinary = received(&recorder);
        recorder.store_findings(ordinary, &findings());
        recorder.flush().await;
        (maintenance, ordinary)
    };
    back_to_v14(&store);
    drop(store.open());

    assert_eq!(
        stored_findings(&store, maintenance),
        [
            ("body".to_owned(), String::new(), 32),
            (
                "header:authorization".to_owned(),
                findings_prefix("headersecretvalue"),
                32
            ),
        ]
    );
    assert_eq!(
        stored_findings(&store, ordinary)[0],
        ("body".to_owned(), findings_prefix("bodysecretvalue"), 32)
    );
}

/// Wahr, wenn `needle` irgendwo in der Datei `path` steht; eine fehlende
/// Datei enthält nichts.
fn file_contains(path: &Path, needle: &[u8]) -> bool {
    std::fs::read(path).is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle))
}

/// Was die Migration herausnimmt, steht danach weder in der Datei der
/// Datenbank noch im Write-Ahead-Log: nicht in einer freien Seite, nicht in
/// einer alten Fassung einer Seite.
///
/// Mutationsbeweis: Ohne `secure_delete=ON` in `schema::configure` bleibt
/// der Body in einer freien Stelle der Seite stehen (rot); ohne
/// `schema::truncate_wal` nach V15 steht die alte Fassung der Seite noch in
/// der Datei, während die neue im Log wartet (rot).
#[tokio::test]
async fn the_removed_bodies_leave_no_bytes_in_the_database_files() {
    const MARKER: &[u8] = b"zq-maintenance-marker-7731";
    let store = Store::new();
    {
        // Ein großer Body inline in der Zeile: Bei einer kürzeren neuen
        // Fassung der Zeile bliebe ohne `secure_delete` ein Teil davon in
        // der freigegebenen Stelle der Seite stehen.
        let recorder = Recorder::open(
            &store.db,
            &store.blobs,
            RecorderSettings::new(4 * 1024, 64 * 1024, 0),
        )
        .unwrap();
        session(&recorder, "");
        let flow = received(&recorder);
        let mut body = b"{\"code\":\"".to_vec();
        for _ in 0..60 {
            body.extend_from_slice(MARKER);
        }
        body.extend_from_slice(b"\"}");
        recorder
            .store_message(flow, Dir::Request, &json_headers(), Bytes::from(body))
            .await
            .unwrap();
        recorder.flush().await;
    }
    back_to_v14(&store);
    let wal = store.db.with_extension("db-wal");
    assert!(
        file_contains(&store.db, MARKER) || file_contains(&wal, MARKER),
        "the old body is on disk before the migration"
    );

    let reopened = store.open();
    assert!(!file_contains(&store.db, MARKER), "database file");
    assert!(!file_contains(&wal, MARKER), "write-ahead log");
    drop(reopened);
    assert!(
        !file_contains(&store.db, MARKER),
        "database file after close"
    );
    assert!(!file_contains(&wal, MARKER), "write-ahead log after close");
}

/// Eine vorgemerkte Datei, die sich nicht löschen lässt, hält das Öffnen
/// nicht auf: Die Aufzeichnung öffnet, die übrigen Dateien fallen im selben
/// Start, die Vormerkung der einen bleibt, und der nächste Start, bei dem
/// das Löschen geht, holt es nach.
///
/// Mutationsbeweis: Reicht `remove_pending_blobs` den Fehler der Datei
/// weiter (`Err(err) => return Err(err)`), bleibt die zweite Datei liegen
/// (rot).
#[tokio::test]
async fn a_body_file_that_cannot_be_removed_does_not_stop_the_start() {
    let store = Store::new();
    {
        let recorder = store.open();
        session(&recorder, "");
        exchange(&recorder, &[b'm'; 900]).await;
    }
    back_to_v14(&store);
    let blobs = BlobStore::open(&store.blobs).unwrap();
    let response: [u8; 32] = sha2::Sha256::digest([b'm'; 900]).into();
    let edited: [u8; 32] = sha2::Sha256::digest([b'r'; 500]).into();
    // Die Vormerkungen kommen nach Prüfsumme geordnet; die erste ist die,
    // die sich nicht löschen lässt.
    let (stuck, other, stuck_bytes) = if response < edited {
        (response, edited, vec![b'm'; 900])
    } else {
        (edited, response, vec![b'r'; 500])
    };
    let path = blobs.path(&stuck);
    // An der Stelle der Datei ein Verzeichnis mit Inhalt: Löschen scheitert
    // auch für root.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("keep"), b"x").unwrap();

    let reopened = Recorder::open(&store.db, &store.blobs, settings())
        .expect("a body file that stays does not fail the start");
    drop(reopened);
    let pending = |store: &Store, sha: &[u8; 32]| -> i64 {
        store
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM pending_blob_removals WHERE sha256 = ?1",
                [sha.as_slice()],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert_eq!(pending(&store, &stuck), 1, "the removal stays pending");
    assert_eq!(pending(&store, &other), 0);
    assert!(
        !blobs.contains(&other),
        "the other file goes in the same start"
    );

    std::fs::remove_dir_all(&path).unwrap();
    std::fs::write(&path, stuck_bytes).unwrap();
    drop(store.open());
    assert_eq!(pending(&store, &stuck), 0);
    assert!(!path.exists(), "the next start removes it");
}

/// Ein Body, der nicht aufgezeichnet wurde, liest sich als leer: kein
/// Fehler einer fehlenden Datei, obwohl die Größe nicht null ist.
///
/// Mutationsbeweis: Ohne den Vergleich mit `NOT_RECORDED` in
/// `Recorder::read_body` sucht sie die Datei der Prüfsumme aus Nullen und
/// scheitert (rot).
#[tokio::test]
async fn a_body_that_was_not_recorded_reads_as_empty() {
    let store = Store::new();
    let recorder = store.open();
    session(&recorder, "");
    let flow = exchange(
        &recorder.with_bodies(BodyRecording::Dropped),
        &[b'x'; 1_000],
    )
    .await;
    let detail = recorder.get_flow(flow).await.unwrap().unwrap();
    assert_eq!(detail.messages.len(), 3);
    for message in &detail.messages {
        assert!(message.body.size > 0);
        assert_eq!(
            recorder.read_body(&message.body).await.unwrap(),
            Bytes::new()
        );
    }
}
