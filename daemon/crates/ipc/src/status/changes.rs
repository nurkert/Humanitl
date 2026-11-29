//! Die Zählung der Änderungen einer Schicht (ADR-0026 Punkt 1, `changes`).
//!
//! Die obere Schicht einer Arbeitskopie ist ein Verzeichnis, das der Agent
//! beschreibt. Gezählt werden ihre Einträge, und dabei gilt, was für jeden
//! Weg durch einen Baum des Agenten gilt: Kein symbolischer Verweis wird
//! verfolgt, die Zählung hält bei [`MAX_ENTRIES`] an, sie läuft höchstens alle
//! [`RECOUNT_EVERY`] und nur abseits der Laufzeit
//! (`tokio::task::spawn_blocking`, der Aufrufer sorgt dafür). `since` ist die
//! Uhr des Daemons beim ersten Zählen einer Änderung, nie eine Dateizeit: Die
//! Zeiten seiner Dateien setzt der Agent.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::snapshot::{LayerCount, LayerFacts};

/// Höchstens so viele Einträge werden gezählt; darüber `truncated`.
pub const MAX_ENTRIES: u32 = 10_000;

/// Höchstens so oft wird eine Schicht neu gezählt.
pub const RECOUNT_EVERY: Duration = Duration::from_secs(5);

/// Die gemerkten Zählungen, je Schicht.
#[derive(Debug, Default)]
pub struct LayerCounter {
    counted: Mutex<HashMap<String, Counted>>,
}

#[derive(Debug, Clone, Copy)]
struct Counted {
    at: Instant,
    count: LayerCount,
}

impl LayerCounter {
    /// Die Zählungen von `layers`, in derselben Reihenfolge. Blockiert, wenn
    /// eine Schicht neu gezählt wird; eine Zählung, die jünger ist als
    /// [`RECOUNT_EVERY`], gilt weiter. Schichten, die nicht mehr genannt
    /// werden, vergisst der Zähler.
    pub fn counts(&self, layers: &[LayerFacts], now: SystemTime) -> Vec<LayerCount> {
        let mut counted = self.counted.lock().unwrap_or_else(PoisonError::into_inner);
        counted.retain(|key, _| layers.iter().any(|layer| layer.key == *key));
        layers
            .iter()
            .map(|layer| {
                let Some(dir) = layer.dir.as_deref() else {
                    return LayerCount::default();
                };
                let earlier = counted.get(&layer.key).copied();
                if let Some(earlier) = earlier
                    && earlier.at.elapsed() < RECOUNT_EVERY
                {
                    return earlier.count;
                }
                let (count, truncated) = count_entries(dir, MAX_ENTRIES);
                let since = earlier
                    .and_then(|earlier| earlier.count.since)
                    .or_else(|| (count > 0).then_some(now));
                let fresh = LayerCount {
                    count,
                    truncated,
                    since: if count > 0 { since } else { None },
                };
                counted.insert(
                    layer.key.clone(),
                    Counted {
                        at: Instant::now(),
                        count: fresh,
                    },
                );
                fresh
            })
            .collect()
    }
}

/// Zählt die Einträge unter `dir`, ohne einem symbolischen Verweis zu
/// folgen, bis höchstens `limit`. Ein Verzeichnis, das sich nicht lesen
/// lässt, zählt mit, sein Inhalt nicht.
#[must_use]
pub fn count_entries(dir: &Path, limit: u32) -> (u32, bool) {
    let mut count: u32 = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            if count >= limit {
                return (count, true);
            }
            count += 1;
            // `file_type` des Eintrags folgt keinem Verweis.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(entry.path());
            }
        }
    }
    (count, false)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::time::SystemTime;

    use super::{LayerCounter, MAX_ENTRIES, count_entries};
    use crate::status::snapshot::LayerFacts;

    #[test]
    fn counts_every_entry_and_follows_no_link() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("a")).unwrap();
        std::fs::write(dir.path().join("a/one"), "1").unwrap();
        std::fs::write(dir.path().join("two"), "2").unwrap();
        let outside = tempfile::tempdir().unwrap();
        for index in 0..20 {
            std::fs::write(outside.path().join(index.to_string()), "x").unwrap();
        }
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        // a, a/one, two, link; nichts hinter dem Verweis.
        assert_eq!(count_entries(dir.path(), MAX_ENTRIES), (4, false));
    }

    #[test]
    fn stops_at_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        for index in 0..12 {
            std::fs::write(dir.path().join(index.to_string()), "x").unwrap();
        }
        assert_eq!(count_entries(dir.path(), 10), (10, true));
    }

    /// `since` ist die Uhr des Daemons beim ersten Zählen und bleibt; eine
    /// Zählung gilt bis zur nächsten erlaubten.
    #[test]
    fn since_is_the_first_count_and_a_recount_waits() {
        let dir = tempfile::tempdir().unwrap();
        let layer = LayerFacts {
            key: "run".to_owned(),
            dir: Some(dir.path().to_path_buf()),
            reviewable: false,
            from_session_id: String::new(),
        };
        let counter = LayerCounter::default();
        let empty = counter.counts(std::slice::from_ref(&layer), SystemTime::UNIX_EPOCH);
        assert_eq!(empty[0].count, 0);
        assert_eq!(empty[0].since, None);

        std::fs::write(dir.path().join("new"), "x").unwrap();
        let soon = counter.counts(std::slice::from_ref(&layer), SystemTime::UNIX_EPOCH);
        assert_eq!(soon[0].count, 0, "a recount waits five seconds");
    }
}
