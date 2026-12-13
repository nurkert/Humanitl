//! Die Wörter der drei Isolationsstufen für die Kommandozeile und die
//! Terminal-Ansichten (GitHub #156).
//!
//! Eine Tabelle, damit Name und Satz einer Stufe an genau einer Stelle
//! stehen: `humanitl sandbox backends` überschreibt seine Gruppen damit, der
//! Erststart-Bildschirm im Terminal setzt den Satz unter die Stufe. Die Sätze
//! sind die englischen der Spalte „Card sentence" in `docs/GLOSSARY.md`,
//! Abschnitt „Isolation levels"; ein Test hält beide gleich, und die
//! Begriffsprüfung (`tools/check_terms.py`, Fläche `cli`) liest diese Datei.

use crate::model::MinIsolation;

/// Name und Satz einer Isolationsstufe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelWords {
    /// Die Stufe, wie `sandbox.min_isolation` sie schreibt.
    pub level: MinIsolation,
    /// Der Name, wie die Statuszeile ihn zeigt („Namespaces (shared kernel)").
    pub name: &'static str,
    /// Der eine Satz, nach dem ein Mensch die Stufe wählen kann.
    pub sentence: &'static str,
}

/// Die drei Stufen, von schwach nach stark.
pub const ISOLATION_LEVEL_WORDS: [LevelWords; 3] = [
    LevelWords {
        level: MinIsolation::Policy,
        name: "Kernel policy",
        sentence: "The macOS kernel limits what the agent may read, write and reach, but the \
                   agent runs on your kernel and your real paths.",
    },
    LevelWords {
        level: MinIsolation::Namespaces,
        name: "Namespaces (shared kernel)",
        sentence: "The agent gets its own view of the files and no network of its own, but \
                   shares your computer's kernel.",
    },
    LevelWords {
        level: MinIsolation::Kernel,
        name: "Own kernel",
        sentence: "The agent runs on its own kernel in a micro-VM; this costs extra packages, \
                   more memory and a longer start.",
    },
];

/// Name und Satz von `level`.
#[must_use]
pub fn level_words(level: MinIsolation) -> &'static LevelWords {
    match level {
        MinIsolation::Policy => &ISOLATION_LEVEL_WORDS[0],
        MinIsolation::Namespaces => &ISOLATION_LEVEL_WORDS[1],
        MinIsolation::Kernel => &ISOLATION_LEVEL_WORDS[2],
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{ISOLATION_LEVEL_WORDS, MinIsolation, level_words};

    /// Das Glossar, aus dem die Sätze stammen.
    const GLOSSARY: &str = include_str!("../../../../docs/GLOSSARY.md");

    /// Die Spalte „Card sentence" der Tabelle „Isolation levels", je Stufe
    /// der englische Satz.
    fn glossary_sentence(level: &str) -> String {
        let section = GLOSSARY
            .split("## Isolation levels")
            .nth(1)
            .and_then(|rest| rest.split("\n## ").next())
            .expect("the glossary has the section Isolation levels");
        let mut header: Vec<&str> = Vec::new();
        for line in section.lines().filter(|line| line.starts_with('|')) {
            let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
            if header.is_empty() {
                header = cells;
                continue;
            }
            if cells.first() == Some(&format!("`{level}`").as_str()) {
                let column = header
                    .iter()
                    .position(|name| *name == "Card sentence (en)")
                    .expect("the table has the column Card sentence (en)");
                return cells[column].to_owned();
            }
        }
        panic!("no row for {level}");
    }

    #[test]
    fn the_sentences_are_those_of_the_glossary() {
        for words in ISOLATION_LEVEL_WORDS {
            assert_eq!(
                words.sentence,
                glossary_sentence(words.level.as_str()),
                "{}",
                words.level.as_str()
            );
        }
    }

    /// Ein Satz je Stufe, höchstens 25 Wörter (GitHub #156).
    #[test]
    fn every_sentence_is_one_sentence_of_at_most_25_words() {
        for words in ISOLATION_LEVEL_WORDS {
            assert!(
                words.sentence.split_whitespace().count() <= 25,
                "{}",
                words.sentence
            );
            assert!(words.sentence.ends_with('.'), "{}", words.sentence);
            assert_eq!(
                words.sentence.matches(". ").count(),
                0,
                "{}",
                words.sentence
            );
        }
    }

    #[test]
    fn the_table_runs_from_weak_to_strong() {
        let levels: Vec<MinIsolation> = ISOLATION_LEVEL_WORDS
            .iter()
            .map(|words| words.level)
            .collect();
        assert_eq!(levels, MinIsolation::ALL);
        for level in MinIsolation::ALL {
            assert_eq!(level_words(level).level, level);
        }
    }
}
