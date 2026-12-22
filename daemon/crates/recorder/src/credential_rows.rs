//! Entfernt Zugangsdaten in Kopfzeilen, die eine frühere Fassung im Klartext
//! aufgezeichnet hat, einmal nach der Aktualisierung (GitHub #312).
//!
//! `migrations/V16__credential_headers.sql` merkt die Schritte in
//! `pending_steps` vor. Der Start wartet auf keinen davon: Der Schreib-Thread
//! macht zwischen seinen Aufträgen je ein kleines Stück ([`Rework::advance`]),
//! und jedes Stück ist eine eigene Transaktion mit seinem Stand darin. Endet
//! der Prozess, geht es beim nächsten Start dort weiter. Gezeigt werden die
//! Werte schon vorher nicht mehr, das Lesen maskiert sie ebenso.
//!
//! 1. `mask_headers` schreibt `messages.headers_json` neu; `secure_delete`
//!    nullt dabei die alte Fassung.
//! 2. `clear_prefixes` nimmt Funden in solchen Kopfzeilen den Anfang des Werts.
//! 3. `rewrite_file` beseitigt, was vor GitHub #281 gelöscht wurde, als es
//!    `secure_delete` noch nicht gab. Bis [`REWRITE_AT_MOST`] schreibt ein
//!    `VACUUM` die ganze Datei neu. Bei einer größeren hielte das den
//!    Schreib-Thread zu lange auf; dort überschreibt
//!    [`Rework::blank_free_pages`] die freien Seiten nach und nach.
//! 4. `truncate_log` kürzt das Write-Ahead-Log, in dem noch alte Seiten stehen.
//!
//! `VACUUM` legt seine Kopie im Speicher an (`temp_store`), nicht in einem
//! temporären Verzeichnis: Das kann auf einem anderen, unverschlüsselten
//! Datenträger liegen.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension as _, params};

use crate::error::{RecorderError, storage_failed};
use crate::message::encode_pairs;
use crate::query::{decode_headers, in_credential_header, masked};
use crate::schema::{BUSY_TIMEOUT, truncate_wal};

/// So viele Zeilen gehen höchstens in ein Stück.
const ROWS: i64 = 500;

/// So viele Bytes gehen ungefähr höchstens in ein Stück: Ein `UPDATE` schreibt
/// die ganze Zeile neu, auch ihren Body.
const BYTES: i64 = 1024 * 1024;

/// Bis zu dieser Größe schreibt ein `VACUUM` die Datei neu. Es hält den
/// Schreib-Thread auf und braucht so viel Arbeitsspeicher wie die Datei groß
/// ist (Messung in ADR-0008).
const REWRITE_AT_MOST: u64 = 64 * 1024 * 1024;

/// So viel Platz bleibt neben der Kopie frei.
const SPARE_SPACE: u64 = 32 * 1024 * 1024;

/// Die Pause nach einem Kürzen des Logs, das ein Leser aufhielt.
const LOG_PAUSE: Duration = Duration::from_secs(5);

/// Die kürzeste Pause zwischen zwei Stücken.
const PAUSE: Duration = Duration::from_millis(10);

/// Der nächste Schritt, wenn der Platz fehlt.
const FREE_UP_SPACE: &str = "free up space, then restart the background service";

/// Die Nacharbeit einer Aktualisierung, solange sie aussteht.
#[derive(Debug)]
pub struct Rework {
    db: PathBuf,
    /// Der freie Platz an einem Pfad; eigene Funktion für Tests.
    free_space: fn(&Path) -> Option<u64>,
    /// Woran das Neuschreiben der Datei scheiterte; der Rest geht weiter.
    skipped: Option<RecorderError>,
    started: Instant,
}

/// Wie es nach einem Stück weitergeht.
#[derive(Debug)]
pub enum Next {
    /// Das nächste Stück, frühestens nach dieser Pause.
    After(Duration),
    /// Für diesen Lauf ist Schluss; steht ein Fehler da, holt der nächste
    /// Start den Rest nach.
    Over(Option<RecorderError>),
}

impl Rework {
    /// Die Nacharbeit an `db`, wenn eine aussteht.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Storage`], wenn die Vormerkungen nicht lesbar sind.
    pub fn pending(conn: &Connection, db: &Path) -> Result<Option<Self>, RecorderError> {
        Ok(current_step(conn)?.map(|_step| Self {
            db: db.to_path_buf(),
            free_space,
            skipped: None,
            started: Instant::now(),
        }))
    }

    /// Macht das nächste Stück.
    ///
    /// Scheitert eines, etwa am Platz, bleibt nichts davon stehen, auch kein
    /// langes Log.
    pub fn advance(&mut self, conn: &Connection) -> Next {
        let began = Instant::now();
        match self.piece(conn) {
            // Höchstens die halbe Zeit des Threads.
            Ok(None) => Next::After(began.elapsed().max(PAUSE)),
            Ok(Some(next)) => next,
            Err(err) => {
                let _ignored = conn.execute_batch("ROLLBACK;");
                let _ignored = truncate_log(conn);
                Next::Over(Some(err))
            }
        }
    }

    fn piece(&mut self, conn: &Connection) -> Result<Option<Next>, RecorderError> {
        let Some((step, from)) = current_step(conn)? else {
            tracing::info!(
                seconds = self.started.elapsed().as_secs(),
                "recorder removed the credentials an earlier version recorded in headers"
            );
            return Ok(Some(Next::Over(None)));
        };
        match step.as_str() {
            "mask_headers" => mask_headers(conn, from)?,
            "clear_prefixes" => clear_prefixes(conn, from)?,
            "rewrite_file" if self.skipped.is_none() && !blanking(conn)? => {
                self.rewrite_file(conn)?;
            }
            "rewrite_file" => return self.blank_free_pages(conn),
            _ => {
                if truncate_log(conn).is_err() {
                    return Ok(Some(Next::After(LOG_PAUSE)));
                }
                done(conn, &step)?;
                truncate_log(conn)?;
            }
        }
        Ok(None)
    }

    /// Schreibt eine kleine Datei als Ganzes neu. Fehlt dafür der Platz,
    /// werden wenigstens die freien Seiten überschrieben.
    fn rewrite_file(&mut self, conn: &Connection) -> Result<(), RecorderError> {
        let size = file_size(conn)?;
        if size > REWRITE_AT_MOST {
            return run(
                conn,
                "CREATE TABLE IF NOT EXISTS blank_pages (filler BLOB);",
            );
        }
        let dir = self.db.parent().unwrap_or(&self.db);
        let needed = size + SPARE_SPACE;
        if let Some(free) = (self.free_space)(dir)
            && free < needed
        {
            self.skipped = Some(storage_failed(format!(
                "writing the recording anew needs {} MB of free space in {}, and {} MB are free; \
                 {FREE_UP_SPACE}",
                needed.div_ceil(1_000_000),
                dir.display(),
                free / 1_000_000
            )));
            return Ok(());
        }
        run(conn, "PRAGMA temp_store = MEMORY;")?;
        let rewritten = run(conn, "VACUUM;");
        let _ignored = run(conn, "PRAGMA temp_store = DEFAULT;");
        match rewritten {
            Ok(()) => done(conn, "rewrite_file"),
            Err(err) => {
                self.skipped = Some(err);
                let _ignored = truncate_log(conn);
                Ok(())
            }
        }
    }

    /// Überschreibt freie Seiten mit Nullen, je Aufruf ein Stück: Eine
    /// Hilfstabelle nimmt sie auf, bis keine mehr frei ist, und gibt sie
    /// wieder her. Die Datei wächst dabei höchstens um wenige Seiten.
    fn blank_free_pages(&mut self, conn: &Connection) -> Result<Option<Next>, RecorderError> {
        run(
            conn,
            "CREATE TABLE IF NOT EXISTS blank_pages (filler BLOB);",
        )?;
        let (_, emptying) = current_step(conn)?.unwrap_or_default();
        if emptying == 0 {
            let page = pragma(conn, "page_size")?;
            let free = pragma(conn, "freelist_count")?;
            if free > 0 {
                let bytes = (free * page).min(BYTES);
                return execute(
                    conn,
                    "INSERT INTO blank_pages (filler) VALUES (zeroblob(?1))",
                    params![bytes],
                )
                .map(|_rows| None);
            }
            advance_to(conn, "rewrite_file", 1)?;
            return Ok(None);
        }
        let removed = execute(
            conn,
            "DELETE FROM blank_pages WHERE rowid = (SELECT MAX(rowid) FROM blank_pages)",
            [],
        )?;
        if removed > 0 {
            return Ok(None);
        }
        let small = file_size(conn)? <= REWRITE_AT_MOST;
        run(conn, "BEGIN IMMEDIATE; DROP TABLE blank_pages;")?;
        if self.skipped.is_none() && !small {
            done(conn, "rewrite_file")?;
            run(conn, "COMMIT;")?;
            return Ok(None);
        }
        // Das Neuschreiben steht weiter aus. Bei einer kleinen Datei gilt das
        // auch ohne `skipped`: Dann hat ein früherer Lauf es ausgelassen und
        // endete, bevor er es sagen konnte.
        advance_to(conn, "rewrite_file", 0)?;
        run(conn, "COMMIT;")?;
        let Some(err) = self.skipped.take() else {
            return Ok(None);
        };
        let _ignored = truncate_log(conn);
        Ok(Some(Next::Over(Some(err))))
    }
}

/// Wie groß die Datei der Aufzeichnung ist, in Bytes.
fn file_size(conn: &Connection) -> Result<u64, RecorderError> {
    let size = pragma(conn, "page_count")?.saturating_mul(pragma(conn, "page_size")?);
    Ok(u64::try_from(size).unwrap_or(u64::MAX))
}

/// Der freie Platz für diesen Nutzer an `path`.
fn free_space(path: &Path) -> Option<u64> {
    let stat = rustix::fs::statvfs(path).ok()?;
    Some(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Ob das Überschreiben der freien Seiten schon läuft.
fn blanking(conn: &Connection) -> Result<bool, RecorderError> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'blank_pages')",
        [],
        |row| row.get(0),
    )
    .map_err(|err| unreadable(&err))
}

/// Streicht alle Vormerkungen: Eine Datenbank, die dieser Start angelegt hat,
/// trägt nichts Altes.
///
/// # Errors
///
/// [`RecorderError::Storage`] bei einem Fehler der Datenbank.
pub fn nothing_old(conn: &Connection) -> Result<(), RecorderError> {
    run(conn, "DELETE FROM pending_steps;")
}

/// Maskiert die nächsten Zeilen ab `from`.
///
/// Gelesen wird ohne Annahme über den Typ: Eine Zeile, die kein Text oder kein
/// `JSON` ist, zeigt keine Kopfzeilen und hält die übrigen nicht auf. Sie wird
/// leer, weil sich nicht sagen lässt, was darin steht.
fn mask_headers(conn: &Connection, from: i64) -> Result<(), RecorderError> {
    let mut end = None;
    let mut bytes = 0;
    let mut changed = Vec::new();
    {
        let mut select = conn
            .prepare_cached(
                "SELECT rowid, headers_json, COALESCE(LENGTH(body_inline), 0) FROM messages \
                 WHERE rowid >= ?1 ORDER BY rowid LIMIT ?2",
            )
            .map_err(|err| unreadable(&err))?;
        let mut rows = select
            .query(params![from, ROWS])
            .map_err(|err| unreadable(&err))?;
        while bytes < BYTES
            && let Some(row) = rows.next().map_err(|err| unreadable(&err))?
        {
            let rowid: i64 = row.get(0).map_err(|err| unreadable(&err))?;
            let old = row.get_ref(1).map_err(|err| unreadable(&err))?;
            let new = masked_json(old.as_str().unwrap_or_default());
            if old.as_str() != Ok(new.as_str()) {
                changed.push((rowid, new));
                bytes += row.get::<_, i64>(2).map_err(|err| unreadable(&err))?;
            }
            end = Some(rowid);
        }
    }
    in_transaction(conn, || {
        for (rowid, json) in &changed {
            execute(
                conn,
                "UPDATE messages SET headers_json = ?2 WHERE rowid = ?1",
                params![rowid, json],
            )?;
        }
        go_on(conn, "mask_headers", end)
    })
}

/// `headers_json` mit maskierten Zugangsdaten.
fn masked_json(json: &str) -> String {
    let headers: Vec<_> = decode_headers(json).into_iter().map(masked).collect();
    encode_pairs(&headers)
}

/// Nimmt den nächsten Funden in solchen Kopfzeilen den Anfang des Werts.
fn clear_prefixes(conn: &Connection, from: i64) -> Result<(), RecorderError> {
    let rows: Vec<(i64, String)> = conn
        .prepare_cached(
            "SELECT rowid, location FROM findings WHERE rowid >= ?1 ORDER BY rowid LIMIT ?2",
        )
        .and_then(|mut select| {
            select
                .query_map(params![from, ROWS], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .map_err(|err| unreadable(&err))?;
    in_transaction(conn, || {
        for (rowid, _) in rows.iter().filter(|(_, place)| in_credential_header(place)) {
            execute(
                conn,
                "UPDATE findings SET display_prefix = '' WHERE rowid = ?1",
                [rowid],
            )?;
        }
        go_on(conn, "clear_prefixes", rows.last().map(|(rowid, _)| *rowid))
    })
}

/// Der erste ausstehende Schritt und sein Stand.
fn current_step(conn: &Connection) -> Result<Option<(String, i64)>, RecorderError> {
    conn.query_row(
        "SELECT step, position FROM pending_steps ORDER BY turn LIMIT 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(|err| unreadable(&err))
}

/// Merkt, dass `step` hinter der Zeile `end` weitergeht; ohne Zeile ist er
/// fertig.
fn go_on(conn: &Connection, step: &str, end: Option<i64>) -> Result<(), RecorderError> {
    match end.and_then(|rowid| rowid.checked_add(1)) {
        Some(next) => advance_to(conn, step, next),
        None => done(conn, step),
    }
}

/// Merkt den Stand von `step`.
fn advance_to(conn: &Connection, step: &str, position: i64) -> Result<(), RecorderError> {
    execute(
        conn,
        "UPDATE pending_steps SET position = ?2 WHERE step = ?1",
        params![step, position],
    )
    .map(|_rows| ())
}

/// Streicht die Vormerkung von `step`.
fn done(conn: &Connection, step: &str) -> Result<(), RecorderError> {
    execute(conn, "DELETE FROM pending_steps WHERE step = ?1", [step]).map(|_rows| ())
}

/// Kürzt das Log, ohne lange auf einen Leser zu warten.
fn truncate_log(conn: &Connection) -> Result<(), RecorderError> {
    let _ignored = conn.busy_timeout(PAUSE);
    let result = truncate_wal(conn);
    let _ignored = conn.busy_timeout(BUSY_TIMEOUT);
    result
}

/// Führt `work` in einer Transaktion aus.
fn in_transaction(
    conn: &Connection,
    work: impl FnOnce() -> Result<(), RecorderError>,
) -> Result<(), RecorderError> {
    run(conn, "BEGIN IMMEDIATE;")?;
    work()?;
    run(conn, "COMMIT;")
}

/// Der Wert eines `PRAGMA`, das eine Zahl nennt.
fn pragma(conn: &Connection, name: &str) -> Result<i64, RecorderError> {
    conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
        .map_err(|err| unreadable(&err))
}

fn execute(
    conn: &Connection,
    sql: &str,
    values: impl rusqlite::Params,
) -> Result<usize, RecorderError> {
    conn.prepare_cached(sql)
        .and_then(|mut statement| statement.execute(values))
        .map_err(|err| not_written(&err))
}

/// Führt Anweisungen ohne Ergebnis aus.
fn run(conn: &Connection, sql: &str) -> Result<(), RecorderError> {
    conn.execute_batch(sql).map_err(|err| not_written(&err))
}

fn unreadable(err: &rusqlite::Error) -> RecorderError {
    storage_failed(format!("could not read the old recording ({err})"))
}

fn not_written(err: &rusqlite::Error) -> RecorderError {
    let mut why = format!("could not rewrite the old recording without credentials ({err})");
    if err.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull) {
        why.push_str("; ");
        why.push_str(FREE_UP_SPACE);
    }
    storage_failed(why)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::schema::{migrate, open_write, sibling};

    const MARKER: &[u8] = b"zq-credential-9917";

    /// Eine Datenbank mit einer alten Zeile und einer ohne `secure_delete`
    /// gelöschten.
    fn old(dir: &Path) -> (Connection, PathBuf) {
        let db = dir.join("humanitl.db");
        let conn = open_write(&db).unwrap();
        migrate(&conn, &db).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF; PRAGMA secure_delete = OFF;
             INSERT INTO messages (flow_id, dir, headers_json, size) VALUES
               ('a', 'request', '[[\"cookie\",\"a=zq-credential-9917\"]]', 0),
               ('b', 'request', '[[\"cookie\",\"' ||
                  replace(hex(zeroblob(20000)), '00', 'zq-credential-9917') || '\"]]', 0);
             DELETE FROM messages WHERE flow_id = 'b';
             PRAGMA secure_delete = ON;",
        )
        .unwrap();
        (conn, db)
    }

    fn finish(work: &mut Rework, conn: &Connection) -> Option<RecorderError> {
        for _ in 0..10_000 {
            if let Next::Over(err) = work.advance(conn) {
                return err;
            }
        }
        panic!("the work never ends");
    }

    fn holds_marker(path: &Path) -> bool {
        std::fs::read(path)
            .unwrap_or_default()
            .windows(MARKER.len())
            .any(|window| window == MARKER)
    }

    /// Fehlt der Platz für eine Kopie, sind die Zeilen trotzdem maskiert, die
    /// freien Seiten leer und das Log kurz; der Befund nennt den Platz, und
    /// das Neuschreiben bleibt für den nächsten Start.
    ///
    /// Mutationsbeweis: Ohne `blank_free_pages` steht der Wert in der Datei
    /// (rot).
    #[test]
    fn without_space_everything_but_the_rewrite_happens() {
        let dir = tempfile::tempdir().unwrap();
        let (conn, db) = old(dir.path());
        assert!(holds_marker(&db) || holds_marker(&sibling(&db, "-wal")));
        let mut work = Rework::pending(&conn, &db).unwrap().unwrap();
        work.free_space = |_| Some(20_000_000);
        let failed = finish(&mut work, &conn).expect("the space is missing");
        let why = failed.into_diagnostic().why;
        assert!(why.contains("20 MB are free"), "{why}");
        assert!(why.contains(FREE_UP_SPACE), "{why}");
        assert!(!holds_marker(&db));
        assert_eq!(std::fs::metadata(sibling(&db, "-wal")).unwrap().len(), 0);
        assert_eq!(
            current_step(&conn).unwrap(),
            Some(("rewrite_file".to_owned(), 0))
        );
        let ok: String = conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(ok, "ok");

        let mut work = Rework::pending(&conn, &db).unwrap().unwrap();
        assert!(finish(&mut work, &conn).is_none());
        assert!(Rework::pending(&conn, &db).unwrap().is_none());
        assert!(!holds_marker(&db));
    }

    /// Endet der Prozess, während er statt des Neuschreibens die freien Seiten
    /// überschreibt, bleibt das Neuschreiben ausstehend und der Befund
    /// bestehen, gleich an welcher Stelle er endete.
    #[test]
    fn a_kill_while_blanking_does_not_finish_the_rewrite() {
        for pieces in 0..50 {
            let dir = tempfile::tempdir().unwrap();
            let (conn, db) = old(dir.path());
            let mut work = Rework::pending(&conn, &db).unwrap().unwrap();
            work.free_space = |_| Some(20_000_000);
            let mut over = false;
            for _ in 0..pieces {
                over |= matches!(work.advance(&conn), Next::Over(_));
            }
            drop(work);

            let mut work = Rework::pending(&conn, &db).unwrap().unwrap();
            work.free_space = |_| Some(20_000_000);
            let failed = finish(&mut work, &conn).expect("the space is still missing");
            assert!(failed.into_diagnostic().why.contains("20 MB are free"));

            let mut work = Rework::pending(&conn, &db).unwrap().unwrap();
            assert!(finish(&mut work, &conn).is_none());
            assert!(Rework::pending(&conn, &db).unwrap().is_none());
            if over {
                assert!(pieces > 5, "the kill must also hit the blanking");
                return;
            }
        }
        panic!("the work never ends");
    }

    /// Eine volle Platte mitten im Maskieren hinterlässt kein Log und keinen
    /// halben Schritt.
    #[test]
    fn a_full_disk_leaves_no_long_log() {
        let dir = tempfile::tempdir().unwrap();
        let (conn, db) = old(dir.path());
        conn.execute_batch(
            "CREATE TABLE grow (x BLOB);
             CREATE TRIGGER full BEFORE UPDATE OF headers_json ON messages
             BEGIN INSERT INTO grow VALUES (zeroblob(50000000)); END;",
        )
        .unwrap();
        let limit = pragma(&conn, "page_count").unwrap() + 100;
        pragma(&conn, &format!("max_page_count = {limit}")).unwrap();
        let mut work = Rework::pending(&conn, &db).unwrap().unwrap();
        let failed = finish(&mut work, &conn).expect("the file is full");
        let why = failed.into_diagnostic().why;
        assert!(why.contains("disk is full"), "{why}");
        assert!(why.contains(FREE_UP_SPACE), "{why}");
        assert_eq!(std::fs::metadata(sibling(&db, "-wal")).unwrap().len(), 0);
        let (step, _) = current_step(&conn).unwrap().unwrap();
        assert_eq!(step, "mask_headers");
    }

    /// Eine Zeile, die sich nicht lesen lässt, hält die übrigen nicht auf.
    #[test]
    fn an_unreadable_row_does_not_stop_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let (conn, db) = old(dir.path());
        conn.execute_batch(
            "INSERT INTO messages (rowid, flow_id, dir, headers_json, size)
             VALUES (-1, 'c', 'request', x'ff7a712d63726564656e7469616c2d39393137', 0);",
        )
        .unwrap();
        let mut work = Rework::pending(&conn, &db).unwrap().unwrap();
        assert!(finish(&mut work, &conn).is_none());
        let rows: Vec<String> = conn
            .prepare("SELECT headers_json FROM messages ORDER BY rowid")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rows, ["[]", r#"[["cookie","a=••••",18]]"#]);
        assert!(!holds_marker(&db));
    }

    /// The copy `VACUUM` works with is no file, inside or outside the data
    /// folder: `SQLite` opens such a file without a name, so only the open
    /// descriptors of the process show it.
    #[cfg(target_os = "linux")]
    #[test]
    fn writing_anew_leaves_no_temporary_file_anywhere() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let (conn, db) = old(dir.path());
        run(
            &conn,
            "CREATE TABLE filler (content BLOB);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 40)
             INSERT INTO filler SELECT randomblob(1000000) FROM n;",
        )
        .unwrap();
        let mut work = Rework::pending(&conn, &db).unwrap().unwrap();
        let finished = AtomicBool::new(false);
        let (looks, seen) = std::thread::scope(|scope| {
            let watch = scope.spawn(|| {
                let (mut looks, mut seen) = (0, Vec::new());
                while !finished.load(Ordering::Relaxed) {
                    looks += 1;
                    let open = std::fs::read_dir("/proc/self/fd").unwrap();
                    seen.extend(
                        open.flatten()
                            .filter(|fd| {
                                std::fs::metadata(fd.path())
                                    .is_ok_and(|file| file.is_file() && file.len() > 1_000_000)
                            })
                            .filter_map(|fd| std::fs::read_link(fd.path()).ok())
                            .filter(|path| path.to_string_lossy().ends_with(" (deleted)")),
                    );
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                (looks, seen)
            });
            let failed = finish(&mut work, &conn);
            finished.store(true, Ordering::Relaxed);
            assert!(failed.is_none());
            watch.join().unwrap()
        });
        assert!(looks > 10, "{looks} looks");
        assert_eq!(seen, Vec::<PathBuf>::new());
        assert!(!holds_marker(&db));
    }
}
