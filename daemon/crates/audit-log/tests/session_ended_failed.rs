//! `session.ended` vor und nach dem Feld `failed` (GitHub #145).
//!
//! `tests/fixtures/session-ended-before-failed.jsonl` hat ein Schreiber von
//! vor #145 geschrieben, mit dem Schlüssel der Tests: `daemon.started`,
//! `session.started`, ein `flow.failed`, `session.ended` **ohne** `failed`,
//! `daemon.stopped` und der Anker. Die Datei bleibt, wie sie ist; wer sie neu
//! schreibt, prüft hier nichts mehr.
//!
//! Gezeigt wird: Die alte Kette hält, der JSONL-Export ist Byte für Byte die
//! Datei und setzt kein `"failed":0` ein, und ein heutiger Schreiber hängt an
//! dieselbe Kette eine Sitzung mit `failed` an, die ebenso hält. Eine Kette
//! aus beiden Fassungen ist der Alltag nach einem Update.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use humanitl_audit::kinds::{SessionEnded, SessionStarted};
use humanitl_audit::{
    AuditKey, AuditRecord, AuditVerifier, ExportFormat, KeyOrigin, RecordKind, TimeRange,
    VerifyStatus,
};
use humanitl_audit_log::{AuditWriter, VerifyFile as _, WriterOptions};
use humanitl_core::SessionId;

/// Der Schlüssel, mit dem die Datei geschrieben wurde.
const KEY: [u8; 32] = [7; 32];

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/session-ended-before-failed.jsonl")
}

/// Die Datei in einem Wegwerf-Verzeichnis, damit ein Schreiber sie verlängern
/// darf, ohne das Original anzufassen.
fn copy() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("audit").join("audit.jsonl");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::copy(fixture(), &log).unwrap();
    (dir, log)
}

fn records(text: &str) -> Vec<AuditRecord> {
    text.lines()
        .map(|line| AuditRecord::from_line(line.as_bytes()).unwrap())
        .collect()
}

fn ended(records: &[AuditRecord]) -> Vec<&AuditRecord> {
    records
        .iter()
        .filter(|record| record.body.kind == "session.ended")
        .collect()
}

#[test]
fn a_session_ended_without_failed_verifies_and_exports_unchanged() {
    let original = std::fs::read_to_string(fixture()).unwrap();
    let old = records(&original);
    let before = ended(&old);
    assert_eq!(before.len(), 1);
    assert!(
        before[0].body.data.get("failed").is_none(),
        "the fixture must be the old form: {}",
        before[0].body.data
    );
    assert!(
        old.iter().any(|record| record.body.kind == "flow.failed"),
        "the old session failed one flow and did not count it"
    );

    let (dir, log) = copy();
    let report = AuditVerifier::verify(&log, Some(&KEY), &[]).unwrap();
    assert_eq!(report.status, VerifyStatus::Ok, "{report:?}");
    assert_eq!(report.records, 6);

    // JSONL ist die Kette selbst: dieselben Bytes, kein eingesetztes `0`.
    let jsonl = dir.path().join("export.jsonl");
    let count = humanitl_audit_log::export::export(
        &log,
        ExportFormat::Jsonl,
        &TimeRange::ALL,
        &jsonl,
        None,
    )
    .unwrap();
    assert_eq!(count, 6);
    let exported = std::fs::read_to_string(&jsonl).unwrap();
    assert_eq!(exported, original);
    assert!(!exported.contains("\"failed\""), "{exported}");

    // Das CSV trägt `failed` nicht als Spalte; die Zeile steht trotzdem da.
    let csv = dir.path().join("export.csv");
    humanitl_audit_log::export::export(&log, ExportFormat::Csv, &TimeRange::ALL, &csv, None)
        .unwrap();
    let csv = std::fs::read_to_string(&csv).unwrap();
    assert_eq!(csv.lines().count(), 7, "{csv}");
    assert!(csv.contains(",session.ended,"), "{csv}");
}

#[test]
fn a_new_session_ended_with_failed_continues_the_old_chain() {
    let (_dir, log) = copy();
    let key = AuditKey::from_bytes(KEY, KeyOrigin::File);
    let (writer, notes) =
        AuditWriter::open(&log, &key, WriterOptions::default(), &[], None).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let session = SessionId::new();
    let handle = writer.handle();
    handle.record(
        Some(session),
        RecordKind::SessionStarted(SessionStarted {
            profile: "default".to_owned(),
            agent: "opencode".to_owned(),
            work_dir_hash: "0".repeat(64),
            work_mode: "rw".to_owned(),
            llm_endpoint_host: None,
            sandbox_backend: None,
            argv_hash: None,
        }),
    );
    handle.record(
        Some(session),
        RecordKind::SessionEnded(SessionEnded {
            flows_total: 2,
            failed: 2,
            ..SessionEnded::default()
        }),
    );
    writer.stop("sigterm").unwrap();

    let report = AuditVerifier::verify(&log, Some(&KEY), &[]).unwrap();
    assert_eq!(report.status, VerifyStatus::Ok, "{report:?}");

    let all = records(&std::fs::read_to_string(&log).unwrap());
    let both = ended(&all);
    assert_eq!(both.len(), 2);
    assert!(
        both[0].body.data.get("failed").is_none(),
        "the old one stays"
    );
    assert_eq!(both[1].body.data["failed"], 2);
}
