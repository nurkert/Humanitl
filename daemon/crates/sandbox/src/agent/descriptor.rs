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
    /// Ein Satz auf Englisch, was der Agent ist; die Strecke des ersten
    /// Laufs zeigt ihn unter dem Namen (GitHub #231). Die Übersetzung
    /// hält die App unter `agentAbout` in ihren ARB-Dateien (GitHub #271);
    /// für einen Agenten, den sie nicht kennt, zeigt sie diesen Satz, die
    /// Kommandozeile zeigt ihn immer. Leer, wenn es keinen gibt.
    pub about: &'static str,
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
    /// Die eigenen Optionen des Agenten (`agents.<id>.options.<name>`,
    /// GitHub #199): Name, Typ, Vorgabe, Sperre im Profil im Repository und
    /// ein Satz. Katalog, Einstellungen, Vorprüfung und `docs/CONFIG.md`
    /// lesen sie nur von hier.
    pub options: &'static [AgentOption],
}

/// Eine eigene Option eines Agenten (`agents.<id>.options.<name>`,
/// GitHub #199), wie sein Adapter sie erklärt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentOption {
    /// Der Name unter `agents.<id>.options`, etwa `web_access`.
    pub name: &'static str,
    /// Welche Werte die Option nimmt.
    pub kind: OptionKind,
    /// Die Vorgabe als Text, wie `humanitl config set` sie nähme.
    pub default: &'static str,
    /// Ob das Profil im Repository die Option setzen darf. Heute ist jede
    /// gesperrt: Die Konfiguration sperrt `agents.<id>.options` als Ganzes,
    /// weil sie die Erklärungen der Adapter nicht kennt; ein Test hält jede
    /// Erklärung darauf (`every_option_is_locked_in_the_project`).
    pub project_locked: bool,
    /// Der Name der Zeile in den Einstellungen, englisch und deutsch.
    pub title: Localized,
    /// Ein Satz dazu, englisch und deutsch.
    pub help: Localized,
}

/// Ein Text in den beiden Sprachen der Oberfläche.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Localized {
    /// Englisch, die Quelle.
    pub en: &'static str,
    /// Deutsch.
    pub de: &'static str,
}

/// Welche Werte eine Option nimmt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionKind {
    /// Ein Schalter, `true` oder `false`.
    Switch,
    /// Einer dieser Werte.
    Choice(&'static [&'static str]),
}

impl AgentOption {
    /// Ob `value` ein Wert ist, den die Option nimmt.
    #[must_use]
    pub fn takes(&self, value: &humanitl_config::AgentOptionValue) -> bool {
        use humanitl_config::AgentOptionValue;
        match (self.kind, value) {
            (OptionKind::Switch, AgentOptionValue::Bool(_)) => true,
            (OptionKind::Choice(values), AgentOptionValue::Text(text)) => {
                values.contains(&text.as_str())
            }
            _ => false,
        }
    }

    /// Die Werte, wie ein Befund sie aufzählt.
    #[must_use]
    pub fn values(&self) -> Vec<&'static str> {
        match self.kind {
            OptionKind::Switch => vec!["true", "false"],
            OptionKind::Choice(values) => values.to_vec(),
        }
    }
}

/// Prüft die eigenen Optionen eines Agenten gegen seine Erklärung
/// (GitHub #199), bevor eine Sitzung startet.
///
/// # Errors
///
/// `CONFIG_003` für einen Namen, den der Adapter nicht erklärt, und für
/// einen Wert außerhalb der erklärten; der Vorschlag setzt die Vorgabe.
/// Abgelehnt statt übergangen: Ein Tippfehler wie `of` statt `off` ließe
/// sonst still die Vorgabe gelten, und die kann mehr laden, als der Mensch
/// wollte.
pub fn check_options(
    descriptor: &AgentDescriptor,
    options: &std::collections::BTreeMap<String, humanitl_config::AgentOptionValue>,
) -> Result<(), humanitl_core::Diagnostic> {
    use humanitl_core::diagnostics::codes::CONFIG_003;
    use humanitl_core::{Diagnostic, FixAction, Severity};
    let id = descriptor.id();
    for (name, value) in options {
        let key = format!("agents.{id}.options.{name}");
        let Some(declared) = descriptor.options.iter().find(|option| option.name == name) else {
            let known: Vec<&str> = descriptor
                .options
                .iter()
                .map(|option| option.name)
                .collect();
            return Err(Diagnostic::builder(CONFIG_003, Severity::Blocking)
                .why(format!(
                    "{key} is not an option of {}; it knows {}",
                    descriptor.display_name(),
                    if known.is_empty() {
                        "none".to_owned()
                    } else {
                        known.join(", ")
                    }
                ))
                .fix(FixAction::CopyCommand(format!(
                    "humanitl config set {key} -"
                )))
                .build());
        };
        if !declared.takes(value) {
            return Err(Diagnostic::builder(CONFIG_003, Severity::Blocking)
                .why(format!(
                    "{key} = {} is not a value of the option; it takes {}",
                    value.as_text(),
                    declared.values().join(", ")
                ))
                .maybe_fix(humanitl_config::value::change_setting(
                    &key,
                    declared.default,
                ))
                .build());
        }
    }
    Ok(())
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

/// Warum ein Agent ohne Rezept nicht in Isolation installiert wird.
pub const NO_RECIPE: &str = "the adapter brings no recipe for the isolated installation yet";

/// Warum ein Rezept ohne Installation und ohne eigenen Grund nicht
/// installiert.
pub const NO_INSTALL: &str = "the recipe of the isolated installation brings no install yet";

/// Was ein Agent kann (GitHub #198): die Beschreibung und die Erklärungen
/// seines Adapters, unabhängig vom Stand des Depots. Status, CLI und App
/// lesen Anmeldeform und Fähigkeiten nur von hier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentCapabilities {
    /// Wie sich der Agent in einem Anmeldelauf anmeldet; `None` ohne Rezept.
    pub login_flow: Option<LoginFlow>,
    /// `Ok` mit einer Installation im Rezept, geprüft oder über das
    /// Installationsskript des Anbieters (GitHub #202), sonst der Grund
    /// dagegen.
    pub isolated_install: Result<(), &'static str>,
    /// Ob der Adapter eigene Anbieter erklärt
    /// ([`super::AgentAdapter::own_inference`]).
    pub own_inference: bool,
    /// Ob der Agent ein Modell nur über `llm.endpoint` erreicht
    /// ([`super::AgentAdapter::uses_model_server`]).
    pub needs_model_server: bool,
    /// Ob der Agent ein Vollbild-TUI ist.
    pub fullscreen_tui: bool,
    /// Die Dokumentation des Agenten.
    pub docs_url: &'static str,
    /// Der Befehl, der das Programm auf diesem Rechner installiert.
    pub install_hint: &'static str,
    /// Die Form des Tokens, wenn die Anmeldung in einem endet, das der
    /// Hintergrunddienst hält ([`super::AgentAdapter::sign_in_form`],
    /// GitHub #191); `None` sonst.
    pub token_sign_in: Option<super::depot::TokenSignIn>,
}

impl AgentCapabilities {
    /// Ob der Agent einen eigenen Zugangsschlüssel nimmt
    /// (`agents.<id>.api_key_ref`, GitHub #199): wahr für einen Agenten,
    /// der mit seinem eigenen Anbieter spricht, falsch für einen, der ein
    /// Modell nur über den Modellserver erreicht.
    #[must_use]
    pub const fn own_key(&self) -> bool {
        !self.needs_model_server
    }
}

impl AgentCapabilities {
    /// Die Fähigkeiten von `adapter`, aus seinen Methoden, damit ein Adapter,
    /// der eine davon überschreibt, auch hier so erscheint.
    #[must_use]
    pub fn of(adapter: &dyn super::AgentAdapter) -> Self {
        let recipe = adapter.depot_recipe();
        Self {
            login_flow: recipe.map(|recipe| recipe.login),
            // Either path counts (GitHub #202): a verified recipe or the
            // vendor's own installer, run only in the maintenance run.
            isolated_install: match recipe {
                None => Err(NO_RECIPE),
                Some(recipe) => recipe
                    .install_path(humanitl_config::AgentInstall::Verified)
                    .map(|_| ())
                    .map_err(|why| why.0),
            },
            own_inference: adapter.own_inference().is_some(),
            needs_model_server: adapter.uses_model_server(),
            fullscreen_tui: adapter.is_fullscreen_tui(),
            docs_url: adapter.docs_url(),
            install_hint: adapter.install_command(),
            token_sign_in: adapter.sign_in_form(),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::agent::AdapterRegistry;

    fn of(id: &str) -> AgentCapabilities {
        AgentCapabilities::of(AdapterRegistry::builtin().get(id).unwrap())
    }

    /// GitHub #198: every login form a recipe declares appears, each from
    /// its adapter's recipe, and an agent without a recipe has none.
    #[test]
    fn the_capabilities_follow_the_adapter() {
        assert_eq!(of("claude").login_flow, Some(LoginFlow::PastedCode));
        assert_eq!(of("codex").login_flow, Some(LoginFlow::DeviceCode));
        assert_eq!(of("agy").login_flow, Some(LoginFlow::ApiKeyOnly));
        assert_eq!(of("opencode").login_flow, Some(LoginFlow::TerminalPrompt));
        // GitHub #202: pi and the Antigravity CLI install through the
        // vendor's own installer.
        assert_eq!(of("pi").login_flow, Some(LoginFlow::ApiKeyOnly));
        for id in ["pi", "agy", "claude", "codex", "opencode"] {
            assert_eq!(of(id).isolated_install, Ok(()), "{id}");
        }
        assert!(of("opencode").own_inference && of("opencode").needs_model_server);
        assert!(!of("claude").own_inference && !of("claude").needs_model_server);
        assert!(of("pi").needs_model_server && !of("pi").own_inference);
    }

    /// Each field is the adapter's own answer, for every built-in adapter.
    #[test]
    fn every_field_is_the_adapters_answer() {
        let registry = AdapterRegistry::builtin();
        for id in registry.ids() {
            let adapter = registry.get(id).unwrap();
            let caps = AgentCapabilities::of(adapter);
            assert_eq!(caps.fullscreen_tui, adapter.is_fullscreen_tui(), "{id}");
            assert_eq!(caps.docs_url, adapter.docs_url(), "{id}");
            assert_eq!(caps.install_hint, adapter.install_command(), "{id}");
            assert_eq!(
                caps.own_inference,
                adapter.own_inference().is_some(),
                "{id}"
            );
            assert_eq!(caps.needs_model_server, adapter.uses_model_server(), "{id}");
            assert_eq!(
                caps.login_flow,
                adapter.depot_recipe().map(|recipe| recipe.login),
                "{id}"
            );
        }
    }

    /// GitHub #231: every built-in agent says in one English sentence what
    /// it is, and the sentence does not repeat across agents.
    #[test]
    fn every_built_in_agent_has_one_sentence_about_it() {
        let mut seen = std::collections::BTreeSet::new();
        for descriptor in AdapterRegistry::builtin().descriptors() {
            let about = descriptor.about;
            assert!(!about.trim().is_empty(), "{}", descriptor.id());
            assert!(about.ends_with('.'), "{}: {about}", descriptor.id());
            assert!(about.is_ascii(), "{}: {about}", descriptor.id());
            assert!(seen.insert(about), "{} repeats {about}", descriptor.id());
        }
    }

    /// GitHub #271: the app shows the same English sentence and a German one
    /// for every built-in agent (`agentAbout` in its ARB files), so a new
    /// agent does not bring an English line into the German app.
    #[test]
    fn the_app_has_every_sentence_in_both_languages() {
        let arb = |language: &str| -> String {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../../app/l10n/app_{language}.arb"));
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let messages: serde_json::Value = serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            messages["agentAbout"]
                .as_str()
                .unwrap_or_else(|| panic!("app_{language}.arb has no agentAbout"))
                .to_owned()
        };
        let (en, de) = (arb("en"), arb("de"));
        for descriptor in AdapterRegistry::builtin().descriptors() {
            let (id, about) = (descriptor.id(), descriptor.about);
            assert!(en.contains(&format!(" {id}{{{about}}}")), "{id}: {en}");
            assert!(de.contains(&format!(" {id}{{")), "{id}: {de}");
            assert!(!de.contains(about), "{id} is English in app_de.arb");
        }
    }

    /// GitHub #199: an agent's own key only for an agent that speaks to its
    /// own provider.
    #[test]
    fn only_an_agent_with_its_own_provider_takes_an_own_key() {
        assert!(of("claude").own_key() && of("codex").own_key() && of("agy").own_key());
        assert!(!of("opencode").own_key() && !of("pi").own_key());
    }

    fn options(
        pairs: &[(&str, humanitl_config::AgentOptionValue)],
    ) -> std::collections::BTreeMap<String, humanitl_config::AgentOptionValue> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect()
    }

    /// GitHub #199: a declared option with a declared value passes; an
    /// unknown name and a value outside the declared ones refuse the start
    /// with `CONFIG_003`, and the refusal names the key.
    #[test]
    fn options_are_checked_against_the_declaration() {
        use humanitl_config::AgentOptionValue;
        let registry = AdapterRegistry::builtin();
        let pi = registry.get("pi").unwrap().descriptor();
        assert!(check_options(pi, &options(&[])).is_ok());
        assert!(
            check_options(
                pi,
                &options(&[("web_access", AgentOptionValue::Text("off".to_owned()))])
            )
            .is_ok()
        );
        let typo = check_options(
            pi,
            &options(&[("web_access", AgentOptionValue::Text("of".to_owned()))]),
        )
        .unwrap_err();
        assert_eq!(typo.code.as_str(), "CONFIG_003");
        assert!(
            typo.why.contains("agents.pi.options.web_access"),
            "{}",
            typo.why
        );
        assert!(typo.why.contains("auto, on, off"), "{}", typo.why);
        let unknown =
            check_options(pi, &options(&[("colour", AgentOptionValue::Bool(true))])).unwrap_err();
        assert!(
            unknown.why.contains("agents.pi.options.colour"),
            "{}",
            unknown.why
        );
        let claude = registry.get("claude").unwrap().descriptor();
        assert!(
            check_options(
                claude,
                &options(&[("web_access", AgentOptionValue::Text("on".to_owned()))])
            )
            .is_err(),
            "an option of another agent is unknown here"
        );
    }

    /// Every option the adapters declare is locked in the profile in the
    /// repository: the configuration locks `agents.<id>.options` as a
    /// whole (GitHub #199). An option that wants to be open there needs the
    /// configuration to learn it first.
    #[test]
    fn every_option_is_locked_in_the_project() {
        for descriptor in AdapterRegistry::builtin().descriptors() {
            for option in descriptor.options {
                assert!(option.project_locked, "{}.{}", descriptor.id(), option.name);
                let field = humanitl_config::schema::field(&format!(
                    "agents.{}.options.{}",
                    descriptor.id(),
                    option.name
                ))
                .expect("an option is a key of the configuration");
                assert_eq!(
                    field.project_scope,
                    humanitl_config::scope::ProjectScope::Denied
                );
            }
        }
    }

    /// Every declared option: a name the configuration takes, a default it
    /// takes itself, texts in both languages, and a paragraph in
    /// `docs/CONFIG.md` and its English translation under its new name.
    #[test]
    fn every_declared_option_is_documented() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let de = std::fs::read_to_string(root.join("docs/CONFIG.md")).unwrap();
        let en = std::fs::read_to_string(root.join("docs/translations/en/CONFIG.md")).unwrap();
        let mut seen = 0;
        for descriptor in AdapterRegistry::builtin().descriptors() {
            for option in descriptor.options {
                seen += 1;
                assert!(humanitl_config::schema::is_option_name(option.name));
                assert!(option.values().contains(&option.default), "{}", option.name);
                for text in [
                    option.title.en,
                    option.title.de,
                    option.help.en,
                    option.help.de,
                ] {
                    assert!(!text.trim().is_empty(), "{}", option.name);
                }
                let key = format!("`agents.{}.options.{}`", descriptor.id(), option.name);
                assert!(de.contains(&key), "docs/CONFIG.md lacks {key}");
                assert!(
                    en.contains(&key),
                    "docs/translations/en/CONFIG.md lacks {key}"
                );
            }
        }
        assert!(seen > 0, "no adapter declares an option");
    }
}
