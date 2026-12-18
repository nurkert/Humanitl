//! Die Schritte, die ein laufender Installations- oder Updatelauf meldet
//! (GitHub #247).
//!
//! Neben der englischen Zeile (`AgentMaintenance.progress`), die das
//! Terminal druckt, trägt der Fortschritt eines Laufs seinen Schritt als
//! Schlüssel mit Werten (`AgentMaintenance.step`). Die App setzt daraus einen
//! Satz in ihrer Sprache zusammen und zeigt die englische Zeile nur für einen
//! Schlüssel, den sie nicht kennt.
//!
//! **Ein Schritt ohne Schlüssel kann nicht entstehen.** Jeder Schritt ist
//! eine Variante von [`RunStep`]. Schlüssel, Werte und englischer Satz kommen
//! aus demselben `match` je Variante; eine neue Variante ohne sie übersetzt
//! nicht. Der Test `every_step_has_a_key_and_both_texts` geht über jede
//! Variante (seine Liste hält ein erschöpfendes `match` vollständig) und
//! verlangt einen eigenen Schlüssel und je eine Zeile in `app_en.arb` und
//! `app_de.arb` mit genau den Platzhaltern der Werte.

use super::recipe::KnownAgent;

/// Ein Schritt eines laufenden Installations- oder Updatelaufs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunStep {
    /// Das Installationsprogramm des Anbieters läuft in seiner Sandbox. Die
    /// englische Zeile ist dann die letzte, die es ausgab, solange es schon
    /// eine gab.
    RunInstaller {
        /// Der Name des Agenten zur Anzeige.
        agent: String,
    },
    /// Der Dienst prüft, was der Lauf ablegte: Ergebnis, Signatur oder
    /// Prüfsummen, den Baum des Programms.
    CheckFiles {
        /// Der Name des Agenten zur Anzeige.
        agent: String,
    },
    /// Der Dienst legt die geprüfte Version in die isolierte Installation
    /// und schaltet auf sie um.
    StoreVersion {
        /// Der Name des Agenten zur Anzeige.
        agent: String,
        /// Die Version, die danach gilt.
        version: String,
    },
}

impl RunStep {
    /// Der erste Schritt eines Laufs von `agent`.
    #[must_use]
    pub fn run_installer(agent: &KnownAgent) -> Self {
        Self::RunInstaller {
            agent: agent.display_name.to_owned(),
        }
    }

    /// Der Schlüssel, unter dem ein Client den Satz in seiner Sprache
    /// findet: Kleinbuchstaben und `_`, einmalig je Variante.
    #[must_use]
    pub const fn key(&self) -> &'static str {
        match self {
            Self::RunInstaller { .. } => "run_installer",
            Self::CheckFiles { .. } => "check_files",
            Self::StoreVersion { .. } => "store_version",
        }
    }

    /// Die Werte des Satzes, mit dem Namen ihres Platzhalters.
    #[must_use]
    pub fn values(&self) -> Vec<(&'static str, &str)> {
        match self {
            Self::RunInstaller { agent } | Self::CheckFiles { agent } => {
                vec![("agent", agent.as_str())]
            }
            Self::StoreVersion { agent, version } => {
                vec![("agent", agent.as_str()), ("version", version.as_str())]
            }
        }
    }

    /// Der englische Satz des Schritts, wie das Terminal ihn druckt.
    #[must_use]
    pub fn english(&self) -> String {
        match self {
            Self::RunInstaller { agent } => format!("Running the installer of {agent}"),
            Self::CheckFiles { agent } => format!("Checking the files of {agent}"),
            Self::StoreVersion { agent, version } => {
                format!("Storing {agent} {version} in the isolated installation")
            }
        }
    }

    /// Die englische Zeile des Fortschritts: im Schritt
    /// [`RunStep::RunInstaller`] die letzte Zeile des Installationsprogramms,
    /// sobald es eine gab, sonst und in jedem anderen Schritt der Satz des
    /// Schritts.
    #[must_use]
    pub fn line(&self, output: Option<String>) -> String {
        match (self, output) {
            (Self::RunInstaller { .. }, Some(line)) if !line.is_empty() => line,
            _ => self.english(),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::RunStep;
    use std::collections::{BTreeMap, BTreeSet};

    /// Ein Beispiel je Variante. Das erschöpfende `match` in [`index`]
    /// übersetzt nicht mehr, sobald eine Variante dazukommt; der Test prüft,
    /// dass jede Nummer hier vorkommt.
    fn examples() -> Vec<RunStep> {
        vec![
            RunStep::RunInstaller {
                agent: "pi".to_owned(),
            },
            RunStep::CheckFiles {
                agent: "pi".to_owned(),
            },
            RunStep::StoreVersion {
                agent: "pi".to_owned(),
                version: "0.9.1".to_owned(),
            },
        ]
    }

    /// Die Nummer der Variante; ohne Platzhalter `_`, damit eine neue
    /// Variante hier auffällt.
    const fn index(step: &RunStep) -> usize {
        match step {
            RunStep::RunInstaller { .. } => 0,
            RunStep::CheckFiles { .. } => 1,
            RunStep::StoreVersion { .. } => 2,
        }
    }

    /// Wie viele Varianten [`index`] kennt.
    const VARIANTS: usize = 3;

    /// Der Name der Zeile in den ARB-Dateien: `agentRunStep` und der
    /// Schlüssel in CamelCase, `check_files` wird `agentRunStepCheckFiles`.
    fn arb_key(key: &str) -> String {
        let mut name = String::from("agentRunStep");
        for part in key.split('_') {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                name.extend(first.to_uppercase());
                name.push_str(chars.as_str());
            }
        }
        name
    }

    fn arb(language: &str) -> BTreeMap<String, serde_json::Value> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../../app/l10n/app_{language}.arb"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    /// Die Platzhalter `{name}` eines ARB-Satzes.
    fn placeholders(text: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else { break };
            found.insert(after[..end].to_owned());
            rest = &after[end + 1..];
        }
        found
    }

    /// GitHub #247: Jeder Schritt, den Installation und Update melden, hat
    /// einen eigenen Schlüssel, einen englischen Satz mit jedem Wert und je
    /// einen Satz in `app_en.arb` und `app_de.arb` mit genau den Platzhaltern
    /// seiner Werte. Fehlt einer Variante der Schlüssel oder ihre Zeile in
    /// einer ARB-Datei, scheitert dieser Test.
    #[test]
    fn every_step_has_a_key_and_both_texts() {
        let examples = examples();
        let covered: BTreeSet<usize> = examples.iter().map(index).collect();
        assert_eq!(
            covered,
            (0..VARIANTS).collect::<BTreeSet<_>>(),
            "every variant of RunStep needs an example here"
        );
        let en = arb("en");
        let de = arb("de");
        let mut keys = BTreeSet::new();
        for step in &examples {
            let key = step.key();
            assert!(
                !key.is_empty() && key.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{step:?} has no usable key: {key:?}"
            );
            assert!(keys.insert(key), "the key {key} stands twice");
            let english = step.english();
            let names: BTreeSet<String> = step
                .values()
                .iter()
                .map(|(name, value)| {
                    assert!(
                        english.contains(value),
                        "the English line of {key} leaves out {name}"
                    );
                    (*name).to_owned()
                })
                .collect();
            let name = arb_key(key);
            for (language, messages) in [("en", &en), ("de", &de)] {
                let text = messages
                    .get(&name)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_else(|| panic!("app_{language}.arb has no {name} for {key}"));
                assert_eq!(
                    placeholders(text),
                    names,
                    "{name} in app_{language}.arb names other values than the step {key}"
                );
            }
        }
    }

    /// Im ersten Schritt ist die Zeile die des Installationsprogramms, sobald
    /// es eine gab; jeder andere Schritt druckt seinen eigenen Satz.
    #[test]
    fn the_installer_line_stands_only_while_the_installer_runs() {
        let run = RunStep::RunInstaller {
            agent: "pi".to_owned(),
        };
        assert_eq!(run.line(None), "Running the installer of pi");
        assert_eq!(
            run.line(Some("added 12 packages".to_owned())),
            "added 12 packages"
        );
        let check = RunStep::CheckFiles {
            agent: "pi".to_owned(),
        };
        assert_eq!(
            check.line(Some("added 12 packages".to_owned())),
            "Checking the files of pi"
        );
    }
}
