//! Blob-Dateien, die eine Migration zum Löschen vorgemerkt hat (GitHub #281).
//!
//! Eine Migration ist `SQL` und kann keine Datei löschen. Nimmt sie einer
//! Nachricht ihren Body (`migrations/V15__maintenance_bodies.sql`), merkt sie die
//! Prüfsumme in `pending_blob_removals` vor, und [`remove_pending_blobs`]
//! entfernt die Datei beim Öffnen der Aufzeichnung, wenn keine Zeile in
//! `messages` sie mehr nennt. Die Vormerkung fällt danach in jedem Fall; eine
//! Datei, die noch jemand nennt, bleibt. Scheitert das Löschen, bleibt die
//! Vormerkung für den nächsten Start stehen.

use rusqlite::Connection;

use crate::blob::{BlobRemoval, BlobStore};
use crate::error::{RecorderError, storage_failed};

/// Was [`remove_pending_blobs`] getan hat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PendingRemoval {
    /// Entfernte Dateien.
    pub removed: u64,
    /// Dateien, die sich nicht entfernen ließen; ihre Vormerkung bleibt für
    /// den nächsten Start.
    pub kept: u64,
}

/// Entfernt die vorgemerkten Blob-Dateien, auf die keine Zeile mehr zeigt,
/// und leert ihre Vormerkungen.
///
/// Ohne Vormerkung geschieht nichts, und ein zweiter Aufruf findet keine.
/// Eine Datei, die sich nicht entfernen lässt, hält das Öffnen nicht auf:
/// Sie steht mit ihrem Grund als Warnung im Protokoll, ihre Vormerkung bleibt
/// stehen, und die übrigen kommen trotzdem dran.
///
/// # Errors
///
/// [`RecorderError::Storage`], wenn die Datenbank die Vormerkungen nicht
/// liefert oder nicht löscht.
pub fn remove_pending_blobs(
    conn: &Connection,
    blobs: &BlobStore,
) -> Result<PendingRemoval, RecorderError> {
    let pending = pending(conn)?;
    let mut done = PendingRemoval::default();
    for raw in &pending {
        // Eine Zeile, die keine Prüfsumme ist, nennt keine Datei; sie fällt.
        if let Ok(sha256) = <[u8; 32]>::try_from(raw.as_slice()) {
            match blobs.remove_if_unused(&sha256, || unreferenced(conn, &sha256)) {
                Ok(BlobRemoval::Removed) => done.removed += 1,
                Ok(BlobRemoval::Used | BlobRemoval::Absent) => {}
                Ok(BlobRemoval::Reserved) => {
                    done.kept += 1;
                    continue;
                }
                Err(err) => {
                    let diagnostic = err.into_diagnostic();
                    tracing::warn!(
                        blob = %crate::blob::hex_encode(&sha256),
                        code = diagnostic.code.as_str(),
                        why = %diagnostic.why,
                        "a body file of a maintenance session stays until the next start"
                    );
                    done.kept += 1;
                    continue;
                }
            }
        }
        conn.execute(
            "DELETE FROM pending_blob_removals WHERE sha256 = ?1",
            rusqlite::params![raw],
        )
        .map_err(|err| {
            storage_failed(format!(
                "could not clear a pending removal of a body file ({err})"
            ))
        })?;
    }
    Ok(done)
}

/// Die vorgemerkten Prüfsummen.
fn pending(conn: &Connection) -> Result<Vec<Vec<u8>>, RecorderError> {
    let mut statement = conn
        .prepare("SELECT sha256 FROM pending_blob_removals")
        .map_err(|err| {
            storage_failed(format!(
                "could not list the pending removals of body files ({err})"
            ))
        })?;
    let rows = statement
        .query_map([], |row| row.get::<_, Vec<u8>>(0))
        .map_err(|err| {
            storage_failed(format!(
                "could not read the pending removals of body files ({err})"
            ))
        })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(
            row.map_err(|err| storage_failed(format!("could not read a blob reference ({err})")))?,
        );
    }
    Ok(out)
}

/// Wahr, wenn keine Zeile in `messages` den Blob mehr nennt.
fn unreferenced(conn: &Connection, sha256: &[u8; 32]) -> Result<bool, RecorderError> {
    conn.query_row(
        "SELECT COUNT(*) FROM messages WHERE blob_sha256 = ?1",
        rusqlite::params![sha256.as_slice()],
        |row| row.get::<_, i64>(0),
    )
    .map(|used| used == 0)
    .map_err(|err| {
        storage_failed(format!(
            "could not check whether a blob is still referenced ({err})"
        ))
    })
}
