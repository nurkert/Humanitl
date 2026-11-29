//! Die englischen Beschreibungen der Konfigurationsschlüssel für die
//! Handbuchseite und die verborgenen Konfigurations-Flags (GitHub #137).
//!
//! Das Schema trägt seine Beschreibungen auf Deutsch (die Doc-Kommentare in
//! `humanitl_config::model`, daraus `docs/CONFIG.md`). Die Kommandozeile
//! spricht Englisch, also steht je Schlüssel ein englischer Text in
//! `daemon/bin/humanitl/man/config-keys.en.toml`. Die Schlüssel eines Agenten
//! (`agents.claude.source`, `agents.pi.source`, ...) teilen sich einen Eintrag
//! unter `agents.<id>.…`.
//!
//! Die Texte stehen in einer Datendatei und nicht als Rust-Literale: Sie
//! nennen die Schlüssel jedes Sandbox-Backends beim Namen, und das ist
//! Dokumentation, keine Kopplung an
//! einen Adapter (`tools/check_coupling.py` zählt Quelltext). Die
//! Begriffsprüfung liest die Datei als eigene Fläche `cli-man`
//! (`tools/terms-surfaces.toml`).
//!
//! Der Test `every_schema_key_has_an_english_description` in [`super`] fällt,
//! sobald das Schema einen Schlüssel bekommt, der in der Datei fehlt, und
//! sobald die Datei einen Schlüssel nennt, den das Schema nicht mehr kennt.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Die Datei mit den Texten, ins Programm übersetzt.
const SOURCE: &str = include_str!("../../man/config-keys.en.toml");

/// Die Tabelle `[descriptions]` der Datei als Eintrag und Text.
///
/// # Errors
///
/// Wenn die Datei kein TOML ist, die Tabelle fehlt oder ein Wert kein Text ist.
fn parse(source: &str) -> Result<BTreeMap<String, String>, String> {
    let table: toml::Table = toml::from_str(source).map_err(|error| error.to_string())?;
    let Some(toml::Value::Table(descriptions)) = table.get("descriptions") else {
        return Err("the table [descriptions] is missing".to_owned());
    };
    descriptions
        .iter()
        .map(|(key, value)| match value {
            toml::Value::String(text) => Ok((key.clone(), text.clone())),
            _ => Err(format!("{key} is not a string")),
        })
        .collect()
}

/// Alle Einträge: Schema-Pfad (oder `agents.<id>.…`) und Beschreibung.
///
/// Eine Datei, die sich nicht lesen lässt, hat der Test längst gemeldet; im
/// Programm bleiben die Beschreibungen dann leer, statt dass `--help` fällt.
#[must_use]
pub fn descriptions() -> &'static BTreeMap<String, String> {
    static TEXTS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    TEXTS.get_or_init(|| parse(SOURCE).unwrap_or_default())
}

/// Der Eintrag, unter dem ein Schema-Pfad steht: `agents.claude.source` wird
/// `agents.<id>.source`, jeder andere Pfad steht für sich.
#[must_use]
pub fn entry_key(path: &str) -> String {
    let mut parts = path.splitn(3, '.');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("agents"), Some(_), Some(rest)) => format!("agents.<id>.{rest}"),
        _ => path.to_owned(),
    }
}

/// Die englische Beschreibung eines Schema-Pfads, falls es eine gibt.
#[must_use]
pub fn description(path: &str) -> Option<&'static str> {
    descriptions().get(&entry_key(path)).map(String::as_str)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{SOURCE, entry_key, parse};

    /// Die Datei lässt sich lesen; sonst stünden im Programm leere Texte.
    #[test]
    fn the_file_parses() {
        let texts = parse(SOURCE).expect("config-keys.en.toml parses");
        assert!(!texts.is_empty());
        assert!(parse("[descriptions]\nx = 1\n").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn the_keys_of_one_agent_share_an_entry() {
        assert_eq!(entry_key("agents.claude.source"), "agents.<id>.source");
        assert_eq!(entry_key("agents.source"), "agents.source");
        assert_eq!(entry_key("hold.timeout_secs"), "hold.timeout_secs");
    }
}
