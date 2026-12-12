//! Was Humanitl über einen Agenten weiß, als Daten (GitHub #197).
//!
//! Jeder Adapter beschreibt seinen Agenten mit genau einem
//! [`AgentDescriptor`], der neben seinem Code steht (`agent/<id>.rs`) und den
//! [`AgentAdapter::descriptor`] zurückgibt. [`AdapterRegistry::builtin`] ist
//! die einzige Liste der Agenten; was sonst einen Agenten aufzählt, leitet
//! sich daraus ab:
//!
//! - die bekannten Agenten des Depots ([`super::depot::recipe::known_agents`]),
//! - die Programmordner des Nutzers ([`super::locate::user_bin_dirs`]),
//! - die Skripte vor dem Agenten ([`super::shown_program`]),
//! - die Schalter der Versionsprobe des Doktors,
//! - die sichtbaren Umgebungsvariablen und die Auswahl von `agent.adapter`
//!   im IPC-Crate.
//!
//! `humanitl-config` darf dieses Crate nicht kennen; seine Felder
//! `agents.<id>` kommen aus der Tabelle der Kennungen in `humanitl-core`
//! ([`humanitl_core::agents::AGENT_IDS`]), die ein Test gegen das Register
//! hält. Kein Code außerhalb von `agent/<id>.rs`, der Rezepte in
//! `agent/depot/recipe.rs` und dieser Tabelle nennt einen Agenten beim
//! Namen; `tools/check_agent_names.py` prüft das.
//!
//! [`AgentAdapter::descriptor`]: super::AgentAdapter::descriptor
//! [`AdapterRegistry::builtin`]: super::AdapterRegistry::builtin

use super::depot::recipe::{DepotRecipe, KnownAgent, LoginFlow};

/// Die Beschreibung eines Agenten: alles, was nicht Verhalten ist.
///
/// Eine reine Datenstruktur, als `const` im Modul des Adapters. Das Verhalten
/// (Kommando, Umgebung, Dateien, Vorprüfung) bleibt in den Methoden von
/// [`super::AgentAdapter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentDescriptor {
    /// Kennung, Anzeigename, Programm, Installationen auf dem Host und das
    /// Rezept des Depots: der Teil, den das Depot liest (ADR-0023).
    pub known: KnownAgent,
    /// Der Befehl, der das Programm dort installiert, wo die Sandbox es
    /// findet; steht im Vorschlag von `AGENT_001` und `DOCTOR_007`.
    pub install_command: &'static str,
    /// Die Dokumentation des Agenten; steht in `docs` seiner Befunde.
    pub docs_url: &'static str,
    /// Die Variablen, die der Adapter setzt und deren Wert der Bildschirm
    /// der Sitzung zeigen darf: keine trägt ein Geheimnis. Namen, kein
    /// Präfix, damit ein künftiges `<AGENT>_API_KEY` nie von selbst sichtbar
    /// wird.
    pub visible_env: &'static [&'static str],
    /// Programmordner unter `$HOME`, in die der Installer des Herstellers das
    /// Programm legt; sie werden vor den allgemeinen Ordnern durchsucht
    /// ([`super::locate::user_bin_dirs`]).
    pub user_bin_dirs: &'static [&'static str],
    /// Ob der Agent ein Vollbild-TUI ist (`CLI_002`, HUM-067).
    pub fullscreen_tui: bool,
    /// Ob das Programm eine einzelne native Datei ist, die der Daemon in die
    /// Sandbox binden kann (HUM-278); falsch für ein Skript wie pi.
    pub native_program: bool,
    /// Die Skripte der Shell, die der Adapter vor das Programm setzt
    /// ([`super::AgentAdapter::launcher`],
    /// [`super::AgentAdapter::on_shared_loopback`]); [`super::shown_program`]
    /// sieht durch genau diese hindurch.
    pub launch_scripts: &'static [&'static str],
    /// Variablen, mit denen `<agent> --version` auf dem Host ohne Update-
    /// Prüfung und Nebenverkehr startet (GitHub #204): dieselben Schalter,
    /// die der Adapter einer Sitzung setzt.
    pub version_probe_env: &'static [(&'static str, &'static str)],
    /// Systemweite Konfigurationsordner unter `/etc`, die der Agent liest
    /// und die Seatbelt deshalb auf die eigene Kopie der Sitzung umlenkt.
    pub system_config_dirs: &'static [&'static str],
}

impl AgentDescriptor {
    /// Die Kennung, wie sie in `agent.adapter` und `agents.<id>` steht.
    #[must_use]
    pub const fn id(&self) -> &'static str {
        self.known.id
    }

    /// Der Name, den Status, CLI und App zeigen; ein Produktname, nicht
    /// übersetzt.
    #[must_use]
    pub const fn display_name(&self) -> &'static str {
        self.known.display_name
    }

    /// Das Programm ohne Pfad.
    #[must_use]
    pub const fn program(&self) -> &'static str {
        self.known.program
    }

    /// Das Rezept für das Depot, sobald jeder Wert belegt ist.
    #[must_use]
    pub const fn recipe(&self) -> Option<DepotRecipe> {
        self.known.recipe
    }

    /// Wie sich der Agent in einem Wartungslauf anmeldet; `None` ohne
    /// Rezept.
    #[must_use]
    pub fn login_flow(&self) -> Option<LoginFlow> {
        self.known.recipe.map(|recipe| recipe.login)
    }
}
