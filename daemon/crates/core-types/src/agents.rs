//! Die Kennungen der eingebauten Agenten (GitHub #197).
//!
//! Was ein Agent ist, beschreibt sein Adapter im Sandbox-Crate: dort steht
//! je Agent ein `AgentDescriptor`, und `AdapterRegistry::builtin` ist die
//! einzige Liste der Adapter. `humanitl-config` darf das Sandbox-Crate nicht
//! kennen (Abhängigkeitsrichtung, `tools/deps-allow.toml`), braucht die
//! Kennungen aber für die Felder `agents.<id>` seines Schemas. Darum stehen
//! die Kennungen ein zweites Mal hier, als kleine Tabelle ohne jedes andere
//! Wissen; ein Test des Sandbox-Crates hält sie gegen die Adapter des
//! Registers, in derselben Reihenfolge.
//!
//! Ein neuer Agent kommt mit seinem Adapter-Modul, einer Zeile in
//! `AdapterRegistry::builtin` und einer Zeile hier dazu (ADR-0015, ADR-0023).
//! Der Text hinter der Kennung ist die Beschreibung des Feldes
//! `agents.<id>` im Schema und in `docs/CONFIG.md`.

/// Ruft das Makro `$callback` mit der Tabelle der Agenten auf, eine Zeile
/// `kennung => "Beschreibung"` je Agent, in der Reihenfolge des Registers.
///
/// Die Tabelle ist ein Makro statt einer Konstante, weil `humanitl-config`
/// aus jeder Kennung ein Feld seines Schemas macht, und ein Feldname muss
/// zur Übersetzungszeit ein Bezeichner sein.
#[macro_export]
macro_rules! with_agent_ids {
    ($callback:ident) => {
        $callback! {
            opencode => "`OpenCode`.",
            pi => "pi.",
            claude => "Claude Code.",
            codex => "Codex.",
            agy => "Die Antigravity CLI (`agy`).",
        }
    };
}

macro_rules! agent_ids_const {
    ($($id:ident => $doc:literal),+ $(,)?) => {
        /// Die Kennungen der eingebauten Agenten, in der Reihenfolge von
        /// `AdapterRegistry::builtin`.
        pub const AGENT_IDS: &[&str] = &[$(stringify!($id)),+];
    };
}

with_agent_ids!(agent_ids_const);

#[cfg(test)]
mod tests {
    use super::AGENT_IDS;

    /// Jede Kennung ist ein gültiger Wert von `agent.adapter` und kommt nur
    /// einmal vor.
    #[test]
    fn the_ids_are_distinct_plain_names() {
        for (index, id) in AGENT_IDS.iter().enumerate() {
            assert!(!id.is_empty());
            assert!(
                id.bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()),
                "{id}"
            );
            assert!(!AGENT_IDS[..index].contains(id), "{id} twice");
        }
    }
}
