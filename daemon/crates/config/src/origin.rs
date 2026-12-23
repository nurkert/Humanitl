//! Woher ein Wert kommt.
//!
//! Ohne Herkunft ist eine aufgelöste Konfiguration eine Behauptung: Der Nutzer
//! sieht 42 und weiß nicht, ob er das selbst eingetragen hat, ob es aus einem
//! Profil kommt oder ob eine Umgebungsvariable aus einem Skript mitredet. Jede
//! Auflösung merkt sich deshalb für jedes Blattfeld die Ebene, die den Wert
//! zuletzt gesetzt hat.

use core::fmt;
use std::collections::BTreeMap;
use std::path::PathBuf;

use humanitl_core::Diagnostic;
use humanitl_core::block::sanitize_note;

use crate::model::Config;
use crate::profile::Profile;

/// Die sichtbaren Ebenen des Glossars (`docs/GLOSSARY.md`, „Setting levels").
const DEFAULT_LEVEL: &str = "Default";
const MINE_LEVEL: &str = "Mine (all projects)";
const PROJECT_LEVEL: &str = "This project";
const SESSION_LEVEL: &str = "Only this session";
const COMPANY_LEVEL: &str = "Company (locked)";

/// Die Ebene, aus der ein Wert stammt.
///
/// [`Origin::rank`] fasst die Varianten zu Bändern zusammen; innerhalb eines
/// Bandes sagt der Rang nichts, weil zwei Profil-Ebenen dasselbe Band teilen.
/// Wer wissen muss, welche von zwei Ebenen gewonnen hat, liest den
/// Ebenen-Index aus [`mod@crate::load`], nicht den Rang.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// Der eingebaute Vorgabewert aus `impl Default`.
    Default,
    /// Die globale `config.toml`.
    Global,
    /// Ein mitgeliefertes Profil in seiner eingebetteten Fassung, mit seinem Namen.
    ProfileBuiltin(String),
    /// Ein Profil aus dem Konfigurationsverzeichnis, mit seinem Namen.
    ProfileGlobal(String),
    /// Das Profil des Projekts, mit seinem Pfad.
    ProfileProject(PathBuf),
    /// Die Projektwahl, die der Daemon auf dem Host hält (HUM-532); über dem
    /// Projekt-Profil, unter Umgebung und Kommandozeile.
    ProjectChoice,
    /// Eine Umgebungsvariable, mit ihrem Namen.
    Env(String),
    /// Ein Argument der Kommandozeile.
    Cli,
    /// Eine Sperre der Firmenvorgabe (HUM-534), mit der Vorgabe, die sperrt;
    /// über allen anderen Ebenen.
    Policy(String),
}

impl Origin {
    /// Das Band, in dem die Ebene liegt; klein bedeutet: wird von jedem
    /// höheren Band überschrieben.
    ///
    /// Ein Band, keine Ordnung über alle Ebenen: Die beiden Profil-Ebenen
    /// (`default` und das gewählte Profil) teilen sich den Rang 2, denn welche
    /// von ihnen aus einer Datei und welche aus der Einbettung kommt, sagt
    /// nichts darüber, welche höher liegt — ein eigenes `default.toml` unter
    /// einem eingebetteten `llm-only` ist der Normalfall. Wer wissen muss,
    /// welche von zwei Ebenen gewonnen hat, fragt nicht den Rang, sondern die
    /// Reihenfolge, in der [`mod@crate::load`] sie auflegt; dort wird der
    /// Ebenen-Index mitgeführt.
    #[must_use]
    pub const fn rank(&self) -> u8 {
        match self {
            Self::Default => 0,
            Self::Global => 1,
            Self::ProfileBuiltin(_) | Self::ProfileGlobal(_) => 2,
            Self::ProfileProject(_) => 3,
            Self::ProjectChoice => 4,
            Self::Env(_) => 5,
            Self::Cli => 6,
            Self::Policy(_) => 7,
        }
    }

    /// Kurzname der Ebene in `snake_case`, ohne den veränderlichen Teil.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Global => "global",
            Self::ProfileBuiltin(_) => "profile_builtin",
            Self::ProfileGlobal(_) => "profile_global",
            Self::ProfileProject(_) => "profile_project",
            // So nennen ADR-0024 und HUM-532 die Herkunft auf der Leitung.
            Self::ProjectChoice => "project-choice",
            Self::Env(_) => "env",
            Self::Cli => "cli",
            Self::Policy(_) => "policy",
        }
    }

    /// Die Ebene in den Worten des Glossars, für Menschen (#175).
    ///
    /// Die sichtbare Ebene nach ADR-0025 Punkt 6 und `docs/GLOSSARY.md`
    /// („Setting levels"), dahinter die Marke, die sagt, woher genau der Wert
    /// kommt: „This project, from the repository PATH", „Company (locked),
    /// from NAME", „Mine (all projects), from config.toml". Umgebung und
    /// Kommandozeile sind keine Ebene; ein Wert aus der Umgebung zeigt
    /// „overridden by environment variable NAME".
    ///
    /// Das ist der Text der Sätze, des `config`-Befehls ohne `--json`, des
    /// Doctors und der TUI. Das Feld `origin` von `--json` trägt weiter
    /// [`Display`](fmt::Display), denn Skripte vergleichen es.
    #[must_use]
    // terms: diagnostic: the label becomes part of the `why` of diagnostics
    pub fn label(&self) -> String {
        // Name, Pfad und Variable kommen aus Dateisystem, Umgebung oder
        // Firmenvorgabe; ohne Steuerzeichen erreicht das Label ein Terminal
        // sicher, auch über Doctor und `config get` (#175).
        let clean = sanitize_note;
        match self {
            Self::Default => DEFAULT_LEVEL.to_owned(),
            Self::Global => format!("{MINE_LEVEL}, from config.toml"),
            Self::ProfileBuiltin(name) => {
                format!("{MINE_LEVEL}, from the bundled profile {}", clean(name))
            }
            Self::ProfileGlobal(name) => format!("{MINE_LEVEL}, from profile {}", clean(name)),
            Self::ProfileProject(path) => format!(
                "{PROJECT_LEVEL}, from the repository {}",
                clean(&path.display().to_string())
            ),
            Self::ProjectChoice => PROJECT_LEVEL.to_owned(),
            Self::Env(key) => format!("overridden by environment variable {}", clean(key)),
            Self::Cli => format!("{SESSION_LEVEL}, from the command line"),
            Self::Policy(by) => format!("{COMPANY_LEVEL}, from {}", clean(by)),
        }
    }

    /// Die kurze Form von [`Origin::label`] für eine schmale Spalte (#175),
    /// höchstens 19 Zeichen: die Ebene ohne Namen und Pfad. Ein Wert aus dem
    /// Repository bleibt auch hier von der eigenen Projektwahl
    /// unterscheidbar („This project (repo)"), denn ein geklontes Repository
    /// zählt als Angreifer. Das ganze Label gehört daneben in die Erklärung.
    #[must_use]
    pub const fn short_label(&self) -> &'static str {
        match self {
            Self::Default => DEFAULT_LEVEL,
            Self::Global | Self::ProfileBuiltin(_) | Self::ProfileGlobal(_) => MINE_LEVEL,
            Self::ProfileProject(_) => "This project (repo)",
            Self::ProjectChoice => PROJECT_LEVEL,
            Self::Env(_) => "Overridden by env",
            Self::Cli => SESSION_LEVEL,
            Self::Policy(_) => COMPANY_LEVEL,
        }
    }

    /// Ob die Ebene ein Profil ist.
    #[must_use]
    pub const fn is_profile(&self) -> bool {
        matches!(
            self,
            Self::ProfileBuiltin(_) | Self::ProfileGlobal(_) | Self::ProfileProject(_)
        )
    }
}

/// Eine sichtbare Ebene eines Werts (ADR-0025 Punkt 1, `docs/GLOSSARY.md`
/// „Setting levels"); auf der Leitung `SettingLevel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingLevel {
    /// Die Ebene ist nicht bekannt: ein Hinweis (Umgebung, Kommandozeile),
    /// dessen Ebene darunter der Aufrufer nicht kennt.
    Unknown,
    /// Standard.
    Default,
    /// Meins (alle Projekte).
    Mine,
    /// Dieses Projekt.
    ThisProject,
    /// Nur diese Session.
    ThisSession,
    /// Firma (gesperrt).
    Company,
}

/// Die Schlüssel der vier Einstellungen einer Sitzung (ADR-0025 Punkt 2):
/// Modellserver, Isolation, Ordner, Netz. Kommt ihr Wert von der
/// Kommandozeile, hat ihn ein Client für genau diesen Start gewählt, und er
/// steht auf der Ebene „Nur diese Session".
pub const SESSION_SETTING_KEYS: [&str; 6] = [
    "llm.server",
    "sandbox.min_isolation",
    "sandbox.backend",
    "sandbox.mode",
    "sandbox.work_mode",
    "hold.ask_mode",
];

/// Die sichtbare Ebene und die Marke des Werts von `key`, dessen Herkunft
/// `origin` ist (ADR-0025 Punkt 1).
///
/// - `Default` ist Standard; `Global` und die Profile der Sitzung sind
///   Meins, ein Profil mit der Marke „from profile NAME" (mitgeliefert:
///   „from the bundled profile NAME"); `ProjectChoice` ist Dieses Projekt,
///   `ProfileProject` dasselbe mit der Marke „from the repository";
///   `Policy(by)` ist Firma mit dem Namen der Vorgabe als Marke.
/// - `Cli` auf einem der [`SESSION_SETTING_KEYS`] ist Nur diese Session.
/// - `Env` und `Cli` auf jedem anderen Schlüssel sind Hinweise, keine Ebene:
///   Die Ebene ist die, die der Wert ohne sie hätte, also die von `beneath`,
///   und die Marke sagt „overridden by environment variable NAME" oder
///   „overridden by a flag of the command line". Kennt der Aufrufer die Ebene
///   darunter nicht (`beneath` ist `None`), bleibt sie
///   [`SettingLevel::Unknown`]; geraten wird sie nie.
///
/// Dieselbe Funktion bedient den Status einer Sitzung (GitHub #144) und
/// später den Katalog von `GetConfig` (ADR-0025 Punkt 11).
#[must_use]
pub fn visible_level(
    origin: &Origin,
    key: &str,
    beneath: Option<&Origin>,
) -> (SettingLevel, Option<String>) {
    let clean = sanitize_note;
    match origin {
        Origin::Default => (SettingLevel::Default, None),
        Origin::Global => (SettingLevel::Mine, None),
        Origin::ProfileBuiltin(name) => (
            SettingLevel::Mine,
            Some(format!("from the bundled profile {}", clean(name))),
        ),
        Origin::ProfileGlobal(name) => (
            SettingLevel::Mine,
            Some(format!("from profile {}", clean(name))),
        ),
        Origin::ProfileProject(_) => (
            SettingLevel::ThisProject,
            Some("from the repository".to_owned()),
        ),
        Origin::ProjectChoice => (SettingLevel::ThisProject, None),
        Origin::Cli if SESSION_SETTING_KEYS.contains(&key) => (SettingLevel::ThisSession, None),
        Origin::Cli => (
            level_beneath(key, beneath),
            Some("overridden by a flag of the command line".to_owned()),
        ),
        Origin::Env(name) => (
            level_beneath(key, beneath),
            Some(format!(
                "overridden by environment variable {}",
                clean(name)
            )),
        ),
        Origin::Policy(by) => (SettingLevel::Company, Some(clean(by))),
    }
}

/// Die Ebene unter einem Hinweis; ein Hinweis darunter zählt nicht noch
/// einmal.
fn level_beneath(key: &str, beneath: Option<&Origin>) -> SettingLevel {
    match beneath {
        Some(Origin::Env(_) | Origin::Cli) | None => SettingLevel::Unknown,
        Some(origin) => visible_level(origin, key, None).0,
    }
}

/// Der Wert des Feldes `origin` von `humanitl config get --json` und
/// `list --json`, sonst nichts: Skripte vergleichen ihn, darum bleibt er
/// Zeichen für Zeichen, wie er ist (#168, #175). Was Menschen lesen, baut
/// [`Origin::label`]; dieser Text gehört in keinen Satz.
impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::Global => f.write_str("config.toml"),
            Self::ProfileBuiltin(name) => write!(f, "profile builtin {name}"),
            Self::ProfileGlobal(name) => write!(f, "profile {name}"),
            Self::ProfileProject(path) => write!(f, "project profile {}", path.display()),
            Self::ProjectChoice => f.write_str("project choice"),
            Self::Env(key) => write!(f, "env {key}"),
            Self::Cli => f.write_str("command line"),
            Self::Policy(by) => write!(f, "company policy {by}"),
        }
    }
}

/// Eine aufgelöste Konfiguration mit Herkunft je Blattfeld.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    /// Die zusammengesetzte Konfiguration.
    pub config: Config,
    /// Für jedes Blattfeld des Schemas die Ebene, die den Wert gesetzt hat.
    pub origins: BTreeMap<String, Origin>,
    /// Die Profile, die gewirkt haben, von der niedrigsten Ebene zur höchsten;
    /// das Projekt-Profil steht zuletzt.
    pub profiles: Vec<Profile>,
    /// Befunde, die das Laden überlebt hat: veraltete Schlüssel, Ersatzpfade.
    pub diagnostics: Vec<Diagnostic>,
    /// Für jedes Feld, das die Umgebung oder die Kommandozeile gesetzt hat,
    /// die Ebene, aus der der Wert ohne sie käme (ADR-0025 Punkt 1, GitHub
    /// #144): Umgebung und Kommandozeile sind Hinweise, und
    /// [`visible_level`] zeigt die Ebene darunter.
    pub beneath: BTreeMap<String, Origin>,
    /// Ein Rest der entfallenen Isolationsstufe (GitHub #297), der eine Stufe
    /// verlangte und nicht nur einstellte (GitHub #297). Der Start hält daran
    /// an (`SANDBOX_057`), solange niemand `sandbox.backend` gewählt hat;
    /// `None` ohne einen solchen Rest.
    pub removed_runtime: Option<RemovedRuntime>,
    /// Every layer that sets the isolation level, from the lowest to the
    /// highest (GitHub #321).
    pub level_layers: Vec<LevelLayer>,
}

/// One layer that sets `sandbox.backend` or `sandbox.min_isolation`.
///
/// [`Resolved::origins`] names only the layer that won. Whoever wants to
/// leave a level needs all of them: the minimum is the strictest of every
/// layer, and the value beneath a changed one applies next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelLayer {
    /// The setting, `sandbox.backend` or `sandbox.min_isolation`.
    pub key: String,
    /// Its value in this layer.
    pub value: String,
    /// The layer.
    pub origin: Origin,
}

/// Eine Laufzeit der entfallenen Isolationsstufe, die eine Ebene noch
/// verlangt ([`Resolved::removed_runtime`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedRuntime {
    /// Die Ebene, in der sie steht.
    pub origin: Origin,
    /// Ob sie einen eigenen Gastkern verlangte.
    pub own_kernel: bool,
}

impl Resolved {
    /// Die Kette der Profil-Ebenen, von der niedrigsten zur höchsten.
    ///
    /// Die Antwort auf „warum ist diese Sandbox so": Sie nennt jede Ebene, die
    /// ein Profil beigesteuert hat, in der Reihenfolge, in der sie aufgelegt
    /// wurden.
    #[must_use]
    pub fn profile_chain(&self) -> Vec<Origin> {
        self.profiles
            .iter()
            .map(|profile| profile.source.origin())
            .collect()
    }

    /// Das Profil einer Ebene, an seinem Namen.
    #[must_use]
    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|profile| profile.source.name() == name)
    }

    /// Die Herkunft eines Feldes, angesprochen mit seinem Pfad, zum Beispiel
    /// `hold.timeout_secs`.
    ///
    /// Ein Pfad, den das Schema nicht kennt, hat keine Herkunft.
    #[must_use]
    pub fn origin(&self, path: &str) -> Option<&Origin> {
        self.origins.get(path)
    }

    /// Die Herkunft, die der Wert von `path` ohne Umgebung und Kommandozeile
    /// hätte; `None`, wenn keine von beiden ihn gesetzt hat.
    #[must_use]
    pub fn beneath(&self, path: &str) -> Option<&Origin> {
        self.beneath.get(path)
    }

    /// Alle Felder, die nicht mehr auf dem Vorgabewert stehen, in Pfad-Reihenfolge.
    #[must_use]
    pub fn changed(&self) -> Vec<(&str, &Origin)> {
        self.origins
            .iter()
            .filter(|(_, origin)| **origin != Origin::Default)
            .map(|(path, origin)| (path.as_str(), origin))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::PathBuf;

    use super::Origin;

    #[test]
    fn ranks_follow_the_precedence_of_conventions_44() {
        let ladder = [
            Origin::Default,
            Origin::Global,
            Origin::ProfileGlobal("work".to_owned()),
            Origin::ProfileProject(PathBuf::from("/p/.humanitl/profile.toml")),
            Origin::ProjectChoice,
            Origin::Env("HUMANITL_HOLD__TIMEOUT_SECS".to_owned()),
            Origin::Cli,
        ];
        for pair in ladder.windows(2) {
            assert!(
                pair[0].rank() < pair[1].rank(),
                "{:?} must rank below {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    /// Die beiden Profil-Ebenen liegen im selben Band. Ein Rang, der eine
    /// eingebettete Ebene grundsätzlich unter eine Datei stellte, wäre falsch:
    /// ein eigenes `default.toml` (Ebene 3) unter einem eingebetteten
    /// `llm-only` (Ebene 4) ist der Normalfall.
    #[test]
    fn the_two_profile_layers_share_one_band() {
        assert_eq!(
            Origin::ProfileBuiltin("llm-only".to_owned()).rank(),
            Origin::ProfileGlobal("default".to_owned()).rank()
        );
    }

    /// Jede Variante einmal, mit dem veränderlichen Teil.
    fn every_variant() -> [Origin; 9] {
        [
            Origin::Default,
            Origin::Global,
            Origin::ProfileBuiltin("llm-only".to_owned()),
            Origin::ProfileGlobal("work".to_owned()),
            Origin::ProfileProject(PathBuf::from("/p/.humanitl/profile.toml")),
            Origin::ProjectChoice,
            Origin::Env("HUMANITL_HOLD__TIMEOUT_SECS".to_owned()),
            Origin::Cli,
            Origin::Policy("acme".to_owned()),
        ]
    }

    /// Das Feld `origin` von `humanitl config get --json` und `list --json`
    /// ist dieser Text, und Skripte vergleichen ihn (#175): Er bleibt Zeichen
    /// für Zeichen, auch wenn die Wörter für Menschen sich ändern.
    #[test]
    fn the_json_origin_stays_byte_for_byte() {
        let pinned: Vec<String> = every_variant().iter().map(ToString::to_string).collect();
        assert_eq!(
            pinned,
            [
                "default",
                "config.toml",
                "profile builtin llm-only",
                "profile work",
                "project profile /p/.humanitl/profile.toml",
                "project choice",
                "env HUMANITL_HOLD__TIMEOUT_SECS",
                "command line",
                "company policy acme",
            ]
        );
    }

    /// Was Menschen lesen, sind die Ebenen des Glossars mit ihrer Marke
    /// (ADR-0025 Punkt 6, `docs/GLOSSARY.md` „Setting levels").
    #[test]
    fn the_label_speaks_the_glossary() {
        let labels: Vec<String> = every_variant().iter().map(Origin::label).collect();
        assert_eq!(
            labels,
            [
                "Default",
                "Mine (all projects), from config.toml",
                "Mine (all projects), from the bundled profile llm-only",
                "Mine (all projects), from profile work",
                "This project, from the repository /p/.humanitl/profile.toml",
                "This project",
                "overridden by environment variable HUMANITL_HOLD__TIMEOUT_SECS",
                "Only this session, from the command line",
                "Company (locked), from acme",
            ]
        );
    }

    /// Ein Pfad mit ESC, OSC und Zeilenumbruch wird im Label zu Text ohne
    /// Steuerzeichen (#175): Das Label geht ungefiltert in Doctor und
    /// `config get`.
    #[test]
    fn the_label_carries_no_control_characters() {
        let hostile = [
            Origin::ProfileProject(PathBuf::from(
                "/p/\u{1b}[2J\u{1b}]0;owned\u{7}\nx/.humanitl/profile.toml",
            )),
            Origin::ProfileGlobal("a\u{1b}[31mb".to_owned()),
            Origin::ProfileBuiltin("a\rb".to_owned()),
            Origin::Env("HUMANITL_X\u{9b}2J".to_owned()),
            Origin::Policy("acme\u{1b}]8;;http://x\u{7}".to_owned()),
        ];
        for origin in hostile {
            let label = origin.label();
            assert!(
                !label.chars().any(char::is_control),
                "{origin:?} gave {label:?}"
            );
        }
        assert_eq!(
            Origin::ProfileProject(PathBuf::from("/p/a\nb/.humanitl/profile.toml")).label(),
            "This project, from the repository /p/a b/.humanitl/profile.toml"
        );
    }

    /// Die kurze Form passt in die Spalte der TUI und hält die Herkunft aus
    /// dem Repository von der eigenen Projektwahl getrennt.
    #[test]
    fn the_short_label_fits_and_keeps_the_repository_apart() {
        for origin in every_variant() {
            assert!(origin.short_label().len() <= 19, "{origin:?}");
        }
        assert_ne!(
            Origin::ProfileProject(PathBuf::from("/p/.humanitl/profile.toml")).short_label(),
            Origin::ProjectChoice.short_label()
        );
    }

    use super::{SettingLevel, visible_level};

    #[test]
    fn default_is_the_level_default() {
        assert_eq!(
            visible_level(&Origin::Default, "hold.ask_mode", None),
            (SettingLevel::Default, None)
        );
    }

    #[test]
    fn global_is_mine_without_a_mark() {
        assert_eq!(
            visible_level(&Origin::Global, "hold.ask_mode", None),
            (SettingLevel::Mine, None)
        );
    }

    #[test]
    fn a_bundled_profile_is_mine_with_its_name() {
        assert_eq!(
            visible_level(
                &Origin::ProfileBuiltin("llm-only".to_owned()),
                "hold.ask_mode",
                None
            ),
            (
                SettingLevel::Mine,
                Some("from the bundled profile llm-only".to_owned())
            )
        );
    }

    #[test]
    fn a_profile_of_the_user_is_mine_with_its_name() {
        assert_eq!(
            visible_level(
                &Origin::ProfileGlobal("work".to_owned()),
                "hold.ask_mode",
                None
            ),
            (SettingLevel::Mine, Some("from profile work".to_owned()))
        );
    }

    #[test]
    fn the_project_profile_is_this_project_from_the_repository() {
        assert_eq!(
            visible_level(
                &Origin::ProfileProject(PathBuf::from("/p/.humanitl/profile.toml")),
                "sandbox.mode",
                None
            ),
            (
                SettingLevel::ThisProject,
                Some("from the repository".to_owned())
            )
        );
    }

    #[test]
    fn the_project_choice_is_this_project_without_a_mark() {
        assert_eq!(
            visible_level(&Origin::ProjectChoice, "sandbox.mode", None),
            (SettingLevel::ThisProject, None)
        );
    }

    #[test]
    fn a_company_policy_is_company_with_its_name() {
        assert_eq!(
            visible_level(&Origin::Policy("acme".to_owned()), "sandbox.mode", None),
            (SettingLevel::Company, Some("acme".to_owned()))
        );
    }

    /// Die vier Einstellungen einer Sitzung stehen von der Kommandozeile auf
    /// „Nur diese Session"; jeder andere Schlüssel ist dort ein Hinweis.
    #[test]
    fn the_command_line_is_this_session_only_on_the_session_keys() {
        for key in super::SESSION_SETTING_KEYS {
            assert_eq!(
                visible_level(&Origin::Cli, key, None),
                (SettingLevel::ThisSession, None),
                "{key}"
            );
        }
        assert_eq!(
            visible_level(&Origin::Cli, "hold.timeout_secs", Some(&Origin::Global)),
            (
                SettingLevel::Mine,
                Some("overridden by a flag of the command line".to_owned())
            )
        );
        assert_eq!(
            visible_level(&Origin::Cli, "llm.endpoint", None),
            (
                SettingLevel::Unknown,
                Some("overridden by a flag of the command line".to_owned())
            )
        );
    }

    /// Die Umgebung ist ein Hinweis, auch auf einem Schlüssel der Sitzung;
    /// die Ebene ist die darunter, und ohne sie wird keine geraten.
    #[test]
    fn the_environment_is_a_hint_over_the_level_beneath() {
        let env = Origin::Env("HUMANITL_HOLD__ASK_MODE".to_owned());
        assert_eq!(
            visible_level(&env, "hold.ask_mode", Some(&Origin::ProjectChoice)),
            (
                SettingLevel::ThisProject,
                Some("overridden by environment variable HUMANITL_HOLD__ASK_MODE".to_owned())
            )
        );
        assert_eq!(
            visible_level(&env, "hold.ask_mode", None).0,
            SettingLevel::Unknown
        );
        assert_eq!(
            visible_level(&env, "hold.ask_mode", Some(&Origin::Default)).0,
            SettingLevel::Default
        );
    }

    #[test]
    fn a_mark_carries_no_control_characters() {
        let (_, mark) = visible_level(
            &Origin::ProfileGlobal("a\u{1b}[31mb".to_owned()),
            "hold.ask_mode",
            None,
        );
        assert!(!mark.unwrap().chars().any(char::is_control));
    }

    #[test]
    fn display_names_the_concrete_source() {
        assert_eq!(Origin::Global.to_string(), "config.toml");
        assert_eq!(
            Origin::Env("HUMANITL_UI__THEME".to_owned()).to_string(),
            "env HUMANITL_UI__THEME"
        );
        assert_eq!(Origin::Cli.kind(), "cli");
    }
}
