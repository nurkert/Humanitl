//! Konfigurations-Typen mit Schema und Sichtbarkeitsstufen; speist TOML, CLI und
//! Settings-Oberfläche.
//!
//! Siehe `docs/ARCHITECTURE.md` für die Schichtung und `backlog/CONVENTIONS.md`
//! Abschnitt 3.1 für die erlaubten Abhängigkeiten dieser Crate.
//!
//! Eine Konfigurationsquelle, drei Sichtbarkeitsstufen (ADR-011). Die
//! Einstellungen sind Rust-Typen; daraus entstehen das TOML-Schema, die
//! Prüfung, der Einstellungs-Bildschirm und `docs/CONFIG.md`. Nichts davon wird
//! doppelt gepflegt.
//!
//! Aufbau:
//!
//! - [`model`] die Typen mit ihren Vorgabewerten
//! - [`tier`] die drei Sichtbarkeitsstufen
//! - [`scope`] die Vertrauensgrenze des Projekt-Profils
//! - [`pending`] ob ein Schlüssel heute einen Leser hat
//! - [`schema`] das JSON-Schema und der Durchlauf durch seine Felder
//! - [`alias`] alte Schlüsselnamen, die weiter funktionieren
//! - [`mod@env`] die Umgebung als Wert statt als globaler Zustand
//! - [`paths`] die Pfade nach XDG
//! - [`private_dir`] das private Laufzeitverzeichnis, angelegt und geprüft
//! - [`mod@load`] die sieben Ebenen der Präzedenz
//! - [`profile`] Profile: `default`, `llm-only`, eigene und das des Projekts
//! - [`project_choice`] die Projektwahl, die der Daemon je Projekt hält
//! - [`policy`] die Sperren einer Firmenvorgabe, die oberste Ebene
//! - [`catalog`] der Einstellungskatalog, aus dem App und TUI zeichnen
//! - [`mod@resolve`] welche Profile gelten und woher sie kommen
//! - [`origin`] die Herkunft je Feld
//! - [`edit`] der eine Wert, den der Daemon in `config.toml` schreibt
//! - [`value`] ein Wert aus Text, gelesen und geprüft nach dem Schema
//! - [`secret`] der Zugangsschlüssel des Modells: Verweis, Schlüsselbund, Datei
//! - [`llm_endpoint`] die eine Lesart von `llm.endpoint`: Basis, Präfix, Pfade
//! - [`pasted`] was eine Zwischenablage an einem eingefügten Wert hinterlässt
//! - [`servers`] gespeicherte Modellserver und der aktive davon
//! - [`assign`] wer welchen Server nutzt: Profil, Projekt, Bestätigung
//! - [`prefix`] die feste Tabelle nach der Präfixtaste des Terminals
//!
//! ```
//! use humanitl_config::{Env, Sources, load};
//!
//! let sources = Sources::empty()
//!     .with_env(Env::from_pairs([("HUMANITL_HOLD__TIMEOUT_SECS", "42")]));
//! let resolved = load(&sources)?;
//!
//! assert_eq!(resolved.config.hold.timeout_secs, 42);
//! assert_eq!(
//!     resolved.origin("hold.timeout_secs").map(ToString::to_string),
//!     Some("env HUMANITL_HOLD__TIMEOUT_SECS".to_owned())
//! );
//! # Ok::<(), humanitl_core::Diagnostic>(())
//! ```
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod agents;
pub mod alias;
pub mod assign;
pub mod catalog;
pub mod edit;
pub mod env;
mod floor;
pub mod inference;
pub mod isolation_levels;
pub mod llm_endpoint;
pub mod load;
pub mod model;
mod named_profile;
pub mod origin;
pub mod pasted;
pub mod paths;
pub mod pending;
pub mod policy;
pub mod prefix;
pub mod private_dir;
pub mod profile;
pub mod project_choice;
pub mod resolve;
pub mod schema;
pub mod scope;
pub mod secret;
pub mod servers;
/// Werkzeug, das nur die Unit-Tests dieser Crate benutzen (HUM-267).
#[cfg(test)]
pub(crate) mod test_support;
pub mod tier;
mod validate;
pub mod value;
pub mod write_check;

pub use crate::validate::{
    HostResources, image_names_registry, image_pinned_by_digest, loader_variable_refused,
    nameserver_address, nameserver_refused, resources_within_host, test_ca_is_absolute,
};

pub use crate::agents::{
    AgentInference, AgentInstall, AgentOptionValue, AgentSource, AgentSourceSettings, AgentsConfig,
    AutoUpdate, EffectiveSource, KeyOrigin, LockScope, Locked, SourceLock, SourceOrigin,
    apply_own_key, effective_source, key_origin, own_key_ref,
};
pub use crate::alias::{ALIASES, Alias, Retired, RetiredShape};
pub use crate::env::{Env, LOADER_ENV_KEYS, is_loader_key};
pub use crate::load::{
    DEFAULT_ENV_PREFIX, ENV_SEPARATOR, PROFILE_SECTION, Sources, load, retired_values,
};
pub use crate::model::{
    AgentBriefing, AgentRef, AskMode, AuditConfig, Config, DetachKeys, EgressConfig, Experimental,
    FindingsConfig, HoldConfig, IpPreference, Language, Limits, LlmCloud, LlmConfig, LlmServer,
    MinIsolation, OnClose, PodmanConfig, PodmanRootfs, PodmanRuntime, ProxyResolve,
    PseudonymConfig, QemuConfig, RecorderConfig, ResolverConfig, SandboxBackendName, SandboxMode,
    SandboxRef, StatusField, StatusLine, TerminalConfig, Theme, TlsConfig, UiConfig, UpdateConfig,
    WorkMode,
};
pub use crate::origin::{Origin, Resolved, SESSION_SETTING_KEYS, SettingLevel, visible_level};
pub use crate::paths::{
    APP_DIR, DIR_MODE, DataLocation, FILE_MODE, MAC_APP_DIR, Paths, RuntimeDir,
};
pub use crate::pending::{PENDING_ISSUE_KEY, Readiness};
pub use crate::profile::{
    BUILTIN_PROFILES, ConfigOverlay, DEFAULT_PROFILE, PROFILE_KEYS, PROFILE_RULES_SECTION, Profile,
    ProfileRules, ProfileSource, ProfileSummary, RULES_DOCUMENT_VERSION, builtin_names,
    builtin_text,
};
pub use crate::project_choice::{
    LockedValue, PROJECT_CHOICE_KEYS, PolicyLocks, ProjectChoice, check_choice, check_source_lock,
    is_choice_key,
};
pub use crate::resolve::{
    ProfileSelection, available_profiles, discover, discover_with, profile_exists, profile_layers,
    profile_servers, resolve, resolve_with_choice, sources_for, sources_with_global,
};
pub use crate::schema::{Field, json_schema};
pub use crate::scope::{PROJECT_SCOPE_KEY, ProjectScope};
pub use crate::tier::{TIER_KEY, Tier};
