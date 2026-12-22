//! Zugangsdaten in Kopfzeilen stehen in keiner Datei der Aufzeichnung
//! (GitHub #312): neue nie, alte nach dem nächsten Öffnen nicht mehr.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use humanitl_core::credential_header::CREDENTIAL_HEADERS;
use humanitl_core::http::{HeaderName, HeaderValue};
use humanitl_core::{
    Authority, FlowEvent, FlowId, HeaderMap, HostName, HttpRequest, Method, Scheme, SessionId,
};
use humanitl_recorder::{Dir, Recorder, RecorderSettings, SessionMeta};

/// Kommt in jedem Geheimnis dieser Tests vor.
const MARKER: &str = "zq-credential-9917";

struct Store {
    dir: tempfile::TempDir,
    db: PathBuf,
}

impl Store {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("humanitl.db");
        Self { dir, db }
    }

    fn open(&self) -> Recorder {
        let settings = RecorderSettings::new(64, 64 * 1024, 0);
        Recorder::open(&self.db, &self.dir.path().join("blobs"), settings).unwrap()
    }

    /// Öffnet die Aufzeichnung und wartet, bis die Nacharbeit fertig ist oder
    /// aufgibt.
    fn open_and_finish(&self) -> Recorder {
        let recorder = self.open();
        for _ in 0..6_000 {
            if self.pending() == 0 || recorder.old_credentials().is_some() {
                return recorder;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the work after the update never ends");
    }

    fn log(&self) -> PathBuf {
        self.dir.path().join("humanitl.db-wal")
    }

    fn sql(&self, sql: &str) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.execute_batch(sql).unwrap();
    }

    fn headers(&self) -> Vec<String> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let mut rows = conn
            .prepare("SELECT headers_json FROM messages ORDER BY flow_id, dir")
            .unwrap();
        rows.query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn pending(&self) -> i64 {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.query_row("SELECT COUNT(*) FROM pending_steps", [], |row| row.get(0))
            .unwrap()
    }

    /// Jede Datei unter dem Datenordner, die [`MARKER`] trägt.
    fn files_with_marker(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else if std::fs::read(&path)
                    .unwrap()
                    .windows(MARKER.len())
                    .any(|window| window == MARKER.as_bytes())
                {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        walk(self.dir.path(), &mut found);
        found
    }

    /// Eine Datenbank, wie eine Fassung vor GitHub #312 sie hinterließ: zwei
    /// Nachrichten im Klartext und eine gelöschte, deren Bytes noch in freien
    /// Seiten stehen, weil es `secure_delete` da nicht gab.
    async fn old(&self) {
        {
            let recorder = self.open();
            for _ in 0..3 {
                message(&recorder, &HeaderMap::new()).await;
            }
            recorder.flush().await;
        }
        let filler = MARKER.repeat(2_000);
        self.sql(&format!(
            "PRAGMA secure_delete = OFF;
             UPDATE messages SET headers_json =
               '[[\"Authorization\",\"Bearer {MARKER}\"],[\"accept\",\"*/*\"]]';
             UPDATE messages SET headers_json = '[[\"cookie\",\"sid={filler}\"]]'
               WHERE rowid = (SELECT MAX(rowid) FROM messages);
             DELETE FROM messages WHERE rowid = (SELECT MAX(rowid) FROM messages);
             DROP TABLE pending_steps;
             PRAGMA user_version = 15;"
        ));
    }

    /// Dieselbe Aufzeichnung, wie ein hart beendeter Hintergrunddienst sie
    /// hinterlässt: mit einem langen Write-Ahead-Log voller alter Seiten.
    fn with_a_long_log(&self) -> Self {
        let writer = rusqlite::Connection::open(&self.db).unwrap();
        writer
            .execute_batch("PRAGMA wal_autocheckpoint = 0;")
            .unwrap();
        for turn in 0..400 {
            writer
                .execute("UPDATE sessions SET agent = ?1", [format!("agent-{turn}")])
                .unwrap();
            writer
                .execute(
                    "UPDATE messages SET headers_json = headers_json || ?1",
                    [if turn % 2 == 0 { " " } else { "\n" }],
                )
                .unwrap();
        }
        // Der Zustand auf der Platte, während der Schreiber noch lebt.
        let store = Self::new();
        for end in ["", "-wal"] {
            let name = format!("humanitl.db{end}");
            std::fs::copy(self.dir.path().join(&name), store.dir.path().join(&name)).unwrap();
        }
        assert!(
            store.files_with_marker().contains(&store.log()),
            "the old log"
        );
        store
    }

    fn assert_clean(&self) {
        assert_eq!(self.files_with_marker(), Vec::<PathBuf>::new());
        assert_eq!(
            self.headers(),
            vec![r#"[["Authorization","Bearer ••••",18],["accept","*/*"]]"#; 2]
        );
        assert_eq!(self.pending(), 0);
        let mode = std::fs::metadata(&self.db).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

/// Ein Flow mit einer Anfrage und diesen Kopfzeilen.
async fn message(recorder: &Recorder, headers: &HeaderMap) -> FlowId {
    let session = SessionId::new();
    recorder.start_session(&SessionMeta {
        id: session,
        started_at: SystemTime::now(),
        sandbox_profile: "default".to_owned(),
        llm_endpoint: None,
        work_dir: "/home/x/projekt".to_owned(),
        agent: String::new(),
    });
    let flow = FlowId::new();
    let authority = Authority::with_scheme(HostName::parse("api.example").unwrap(), Scheme::Https);
    recorder.apply(&FlowEvent::Received {
        flow_id: flow,
        at: SystemTime::now(),
        request: Box::new(
            HttpRequest::new(Method::POST, Scheme::Https, authority, "/v1")
                .with_headers(headers.clone()),
        ),
    });
    recorder
        .store_message(flow, Dir::Request, headers, Bytes::from_static(b"{}"))
        .await
        .unwrap();
    flow
}

/// Jede Kopfzeile der Liste, in Anfrage und gestreamter Antwort: Der Wert
/// steht in keiner Datei, auch nicht im Write-Ahead-Log.
///
/// Mutationsbeweis: Fehlt ein Name in der Liste, die `header_text` prüft,
/// ist der Test für ihn rot.
#[tokio::test]
async fn no_credential_header_reaches_a_file() {
    // Eigene Namen statt der Liste des Kerns: Wer dort einen streicht, macht
    // den Test rot.
    let names = [
        "authorization",
        "proxy-authorization",
        "cookie",
        "set-cookie",
        "x-api-key",
        "x-goog-api-key",
        "api-key",
        "x-amz-security-token",
        "private-token",
        "job-token",
        "cf-aig-authorization",
        "cf-access-client-secret",
        "cf-access-jwt-assertion",
        "cf-access-token",
        "x-auth-token",
        "x-access-token",
        "x-csrf-token",
        "x-xsrf-token",
        "x-vault-token",
        "x-gitlab-token",
        "x-registry-auth",
        "ocp-apim-subscription-key",
        "x-functions-key",
        "x-forwarded-authorization",
    ];
    assert_eq!(names, CREDENTIAL_HEADERS);
    for name in names {
        let store = Store::new();
        let recorder = store.open();
        let value = match name {
            "cookie" | "set-cookie" => format!("sid={MARKER}"),
            _ => format!("Bearer {MARKER}"),
        };
        let mut headers = HeaderMap::new();
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::from_str(&value).unwrap(),
        );
        let flow = message(&recorder, &headers).await;
        let mut sink = recorder.begin_response(flow, &headers);
        sink.chunk(b"ok");
        sink.finish(200).unwrap();
        recorder.flush().await;
        assert_eq!(store.files_with_marker(), Vec::<PathBuf>::new(), "{name}");
        assert_eq!(store.headers().len(), 2);
        assert!(store.headers().iter().all(|json| json.contains("••••")));
        drop(recorder);
        assert_eq!(store.files_with_marker(), Vec::<PathBuf>::new(), "{name}");
    }
}

/// Der nächste Start maskiert, was früher im Klartext stand, auch in freien
/// Seiten und im Log, und danach nie wieder.
///
/// Mutationsbeweis: Ohne `mask_rows` steht der Wert in den Zeilen, ohne
/// `rewrite_file` in einer freien Seite (rot).
#[tokio::test]
async fn the_next_start_masks_old_credentials_once() {
    let store = Store::new();
    store.old().await;
    assert!(!store.files_with_marker().is_empty(), "the old state");
    drop(store.open_and_finish());
    store.assert_clean();

    // Ein zweiter Start sieht keine Zeile mehr an.
    store.sql("UPDATE messages SET headers_json = '[[\"cookie\",\"a=b\"]]'");
    drop(store.open_and_finish());
    assert_eq!(store.headers(), vec![r#"[["cookie","a=b"]]"#; 2]);
}

/// Funde in solchen Kopfzeilen verlieren den Anfang des Werts, alte bei der
/// Migration; ein Fund an anderer Stelle behält ihn.
#[tokio::test]
async fn a_finding_in_a_credential_header_shows_no_start_of_the_value() {
    let store = Store::new();
    store.old().await;
    store.sql(
        "INSERT INTO findings
           (flow_id, idx, kind, location, span_start, span_end, tier, value_hash, display_prefix)
         SELECT flow_id, 0, 'user_term', 'header:x-api-key', 0, 6, 'user_term', x'00', 'short1'
           FROM messages WHERE dir = 'request' LIMIT 1;
         INSERT INTO findings
           (flow_id, idx, kind, location, span_start, span_end, tier, value_hash, display_prefix)
         SELECT flow_id, 1, 'user_term', 'body', 0, 6, 'user_term', x'00', 'short2'
           FROM findings LIMIT 1;",
    );
    drop(store.open_and_finish());
    let conn = rusqlite::Connection::open(&store.db).unwrap();
    let shown: Vec<String> = conn
        .prepare("SELECT display_prefix FROM findings ORDER BY idx")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(shown, ["", "short2"]);
}

/// Endet der Hintergrunddienst zwischen zwei Schritten, holt der nächste
/// Start den Rest nach. Die Zustände sind die, die eine Transaktion
/// hinterlassen kann: nur vorgemerkt, und maskiert, aber nicht neu
/// geschrieben.
#[tokio::test]
async fn a_start_that_was_cut_off_is_finished_by_the_next() {
    let store = Store::new();
    store.old().await;
    store.sql(include_str!("../migrations/V16__credential_headers.sql"));
    store.sql("PRAGMA user_version = 16;");
    drop(store.open_and_finish());
    store.assert_clean();

    let store = Store::new();
    store.old().await;
    store.sql(include_str!("../migrations/V16__credential_headers.sql"));
    store.sql(
        "PRAGMA secure_delete = OFF;
         UPDATE messages SET headers_json = '[[\"Authorization\",\"Bearer ••••\",18],[\"accept\",\"*/*\"]]';
         DELETE FROM pending_steps WHERE step = 'mask_headers';
         PRAGMA user_version = 16;",
    );
    assert!(!store.files_with_marker().is_empty(), "a free page has it");
    drop(store.open_and_finish());
    store.assert_clean();
}

/// Ein Hintergrunddienst, der hart beendet wurde, lässt ein langes
/// Write-Ahead-Log liegen. Auch darin steht danach nichts mehr, schon
/// während die Aufzeichnung offen ist.
///
/// Mutationsbeweis: Ohne `truncate_wal` steht der Wert noch im Log (rot).
#[tokio::test]
async fn the_log_of_a_killed_process_keeps_nothing() {
    let old = Store::new();
    old.old().await;
    let store = old.with_a_long_log();

    let recorder = store.open_and_finish();
    store.assert_clean();
    drop(recorder);
    store.assert_clean();
}

/// Lässt sich ein Schritt nicht ausführen, startet die Aufzeichnung trotzdem,
/// zeigt den Wert nicht, und der nächste Start holt den Schritt nach.
#[tokio::test]
async fn a_step_that_fails_waits_for_the_next_start() {
    let store = Store::new();
    store.old().await;
    // Eine Tabelle, die jedes Schreiben der Kopfzeilen ablehnt.
    store.sql(
        "CREATE TRIGGER refuse BEFORE UPDATE OF headers_json ON messages
         BEGIN SELECT RAISE(ABORT, 'no'); END;",
    );
    let recorder = store.open_and_finish();
    assert_eq!(store.pending(), 4);
    let found = recorder.old_credentials().expect("it is reported");
    assert_eq!(found.code.as_str(), "RECORDER_006");
    assert!(found.fix.is_some());
    let page = recorder
        .list_flows(&humanitl_recorder::FlowQuery::default())
        .await
        .unwrap();
    let mut shown = 0;
    for row in &page.rows {
        let detail = recorder.get_flow(row.id).await.unwrap().unwrap();
        shown += detail.messages.len();
        assert!(!format!("{detail:?}").contains(MARKER));
    }
    assert_eq!(shown, 2);
    drop(recorder);
    store.sql("DROP TRIGGER refuse;");
    drop(store.open_and_finish());
    store.assert_clean();
}

/// Eine große alte Aufzeichnung hält niemanden auf: Die Nacharbeit beginnt
/// nach dem Öffnen, neue Flows und das Lesen kommen dazwischen dran, ein Ende
/// mittendrin geht sofort, und der nächste Start macht dort weiter.
///
/// Mutationsbeweis: Läuft die Nacharbeit im Öffnen zu Ende, steht nichts mehr
/// aus (rot); ohne Stand in der Datenbank beginnt der zweite Lauf von vorn
/// (rot).
#[tokio::test]
async fn a_large_recording_is_cleaned_while_it_records() {
    let store = Store::new();
    store.old().await;
    store.sql(&format!(
        "PRAGMA foreign_keys = OFF;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20000)
         INSERT INTO messages (flow_id, dir, headers_json, body_inline, size)
         SELECT 'f' || i, 'request', '[[\"cookie\",\"a={MARKER}\"]]', randomblob(4000), 4000
           FROM n;"
    ));
    let position = |step: &str| -> Option<i64> {
        let conn = rusqlite::Connection::open(&store.db).unwrap();
        conn.query_row(
            "SELECT position FROM pending_steps WHERE step = ?1",
            [step],
            |row| row.get(0),
        )
        .ok()
    };
    let recorder = store.open();
    assert_eq!(store.pending(), 4, "opening waits for nothing");

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("x-api-key"),
        HeaderValue::from_static(MARKER),
    );
    let waiting = Instant::now();
    while position("mask_headers").is_some_and(|at| at < 1000) {
        assert!(waiting.elapsed() < Duration::from_secs(30), "no progress");
        std::thread::sleep(Duration::from_millis(5));
    }
    let flow = message(&recorder, &headers).await;
    recorder.flush().await;
    let detail = recorder.get_flow(flow).await.unwrap().unwrap();
    assert_eq!(detail.messages.len(), 1, "a new flow is recorded meanwhile");
    let reached = position("mask_headers").expect("the work still runs");

    let stopping = Instant::now();
    drop(recorder);
    assert!(stopping.elapsed() < Duration::from_secs(2));
    let kept = position("mask_headers").expect("the rest is left");
    assert!(kept >= reached && kept > 1000, "{kept} after {reached}");

    let recorder = store.open();
    assert!(position("mask_headers").is_none_or(|at| at >= kept));
    drop(recorder);
    drop(store.open_and_finish());
    assert_eq!(store.files_with_marker(), Vec::<PathBuf>::new());
    assert_eq!(store.pending(), 0);
    let conn = rusqlite::Connection::open(&store.db).unwrap();
    let (all, whole): (i64, String) = conn
        .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
        .and_then(|all| conn.query_row("PRAGMA quick_check", [], |row| Ok((all, row.get(0)?))))
        .unwrap();
    assert_eq!((all, whole.as_str()), (20_003, "ok"));
}
