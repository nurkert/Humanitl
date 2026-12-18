//! Woher das Programm eines Agenten kommt: vom Host oder aus dem Depot
//! (ADR-0023, HUM-518).
//!
//! Der Abschnitt `agents` steht neben `agent`. `agent` wählt den Adapter, der
//! eine Sitzung begleitet (`agent.adapter`, `agent.command`); `agents` sagt je
//! bekanntem Agenten, ob sein Programm, seine Konfiguration und seine
//! Anmeldung vom Host kommen (`host`, die Vorgabe, das Verhalten vor dem
//! Depot) oder aus dem Depot unter dem Datenordner des Daemons (`depot`).
//!
//! Die wirksame Quelle beantwortet [`effective_source`] aus drei Eingaben, in
//! dieser Rangfolge:
//!
//! 1. die Sperre einer Firmenvorgabe ([`SourceLock`]); sie darf nur `depot`
//!    nennen,
//! 2. `agents.<id>.source`,
//! 3. `agents.source`, sonst die Vorgabe `host`.
//!
//! Die Firmen-Vorgabedatei gibt es noch nicht (BACKLOG Abschnitt 9, Punkt 21).
//! Bis dahin ist die Sperre ein Wert, den Tests setzen; [`SourceLock::of_policy`]
//! ist die eine Stelle, an der die Datei später gelesen wird. Jeder Schreibweg
//! der Einstellung ruft [`refuse_locked_write`]: `humanitl agents source`,
//! `humanitl config set`, die generische Einstellungszeile der App und
//! `ChangeSetting`.

use std::collections::BTreeMap;

use humanitl_core::diagnostics::codes::{AGENT_010, AGENT_015};
use humanitl_core::{Diagnostic, FixAction, Severity};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::Config;
use crate::paths::Paths;

/// Woher das Programm eines Agenten kommt.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AgentSource {
    /// Vom Host, wie vor der isolierten Installation: Der Adapter sucht das Programm im `PATH`
    /// und in den Programmordnern des Nutzers (HUM-278).
    #[default]
    Host,
    /// Isoliert installiert, unter dem Datenordner des Hintergrunddienstes; nichts davon läuft je außerhalb einer
    /// Sandbox.
    Depot,
}

impl AgentSource {
    /// Der Name, wie ihn `config.toml`, die Leitung und die CLI schreiben.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Depot => "depot",
        }
    }

    /// Liest den Namen.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "host" => Some(Self::Host),
            "depot" => Some(Self::Depot),
            _ => None,
        }
    }
}

/// Die Agenten, die `agents.<id>` kennt, in der Reihenfolge der Anzeige:
/// die Tabelle der Kennungen aus `humanitl-core` ([`humanitl_core::agents`]),
/// die ein Test des Sandbox-Crates gegen das Register der Adapter hält. Das
/// Schema kennt jeden, auch ohne Rezept.
pub const KNOWN_AGENTS: &[&str] = humanitl_core::agents::AGENT_IDS;

/// Erzeugt aus der Tabelle der Agenten in `humanitl-core`
/// ([`humanitl_core::with_agent_ids`]) das Feld `agents.<id>` in
/// [`AgentsConfig`] und dessen Zweig in [`AgentsConfig::settings`]. Dieses
/// Crate nennt keinen Agenten selbst (GitHub #197); ein Feld je Agent statt
/// einer Tabelle, damit das Schema jedes Blatt nennt.
macro_rules! known_agents {
    ($($id:ident => $doc:literal),+ $(,)?) => {
        /// `agents.<id>.source` je bekanntem Agenten, in derselben
        /// Reihenfolge: die Schlüssel, die die Projekteinstellungen über die Quelle
        /// trägt (GitHub #15, ADR-0023 Nachtrag).
        pub const SOURCE_KEYS: [&str; [$(stringify!($id)),+].len()] =
            [$(concat!("agents.", stringify!($id), ".source")),+];

        /// Der Abschnitt `agents`: die Quelle je Agent (ADR-0023).
        #[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
        #[serde(default, deny_unknown_fields)]
        pub struct AgentsConfig {
            /// Woher die Agenten kommen, für jeden, der unter `agents.<id>.source` nichts sagt: `host` (Vorgabe) sucht das Programm auf dem Rechner, `depot` nimmt Programm, Konfiguration und Anmeldung aus der isolierten Installation unter dem Datenordner des Hintergrunddienstes (`humanitl agents status`). Im Profil im Repository gesperrt.
            #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
            pub source: AgentSource,
            /// Ob die Zugangsdateien isoliert installierter Agenten verschlüsselt liegen (ChaCha20-Poly1305, HUM-523). Der Schlüssel liegt nur im Schlüsselbund des Systems, nie in einer Datei neben den Daten; ohne erreichbaren Schlüsselbund lehnt der Hintergrunddienst `true` ab. Umschalten über `humanitl config set agents.encrypt_credentials` oder den Schalter im Abschnitt Agenten: Der Hintergrunddienst verschlüsselt oder entschlüsselt dabei die vorhandenen Dateien. Der Hintergrunddienst entschlüsselt für jede Session in ihre Arbeitskopie. Im Profil im Repository gesperrt.
            #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
            pub encrypt_credentials: bool,
            /// Ob der Hintergrunddienst isoliert installierte Agenten aktuell hält (GitHub #203). `off` (Vorgabe) schickt keine Anfrage von sich aus: Nach einer neueren Version wird nur gefragt, wenn du selbst prüfst (`humanitl agents status --check`, „Nach Updates suchen“). `notify` fragt höchstens einmal am Tag je installiertem Agenten beim Anbieter nach dessen aktueller Version, an derselben Stelle, die seine Installation nimmt (nur die Version, kein Download), und zeigt eine neuere an. `install` fragt ebenso und installiert eine neuere Version in einem Wartungslauf mit denselben Prüfungen wie `humanitl agents update`, nur solange keine Session läuft; die vorige Version bleibt für `humanitl agents update --version`. Nie während einer Session, nie durch den Agenten selbst. Je Agent überschreibbar (`agents.<id>.auto_update`). Im Profil im Repository gesperrt.
            #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
            pub auto_update: AutoUpdate,
            $(
                #[doc = $doc]
                #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
                pub $id: AgentSourceSettings,
            )+
        }

        impl AgentsConfig {
            /// Die Einstellungen eines bekannten Agenten.
            #[must_use]
            pub fn settings(&self, agent: &str) -> Option<&AgentSourceSettings> {
                match agent {
                    $(stringify!($id) => Some(&self.$id),)+
                    _ => None,
                }
            }
        }
    };
}

humanitl_core::with_agent_ids!(known_agents);

/// Was `agents.<id>` für einen Agenten sagt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AgentSourceSettings {
    /// Woher dieser Agent kommt, `host` oder `depot`; ungesetzt gilt `agents.source`. Zurück auf `host` behält die isolierte Installation, bis `humanitl agents remove` sie entfernt. Im Profil im Repository gesperrt; die Projekteinstellungen des Erststart-Bildschirms dürfen sie je Projekt setzen, eine Sperre der Firma nicht.
    #[schemars(
        schema_with = "optional_source_schema",
        extend("x-tier" = "advanced", "x-project-scope" = "denied")
    )]
    pub source: Option<AgentSource>,
    /// Ob eine Session die geprüfte Zugangsdatei des Agenten in die isolierte Installation zurückschreiben darf, damit eine erneuerte Anmeldung die Session überdauert. Der Wächter lässt nur diese eine Datei durch, im Format des Adapters, nie älter und nie von einem anderen Konto (HUM-520); mit `false` bleibt nichts einer Session in der isolierten Installation. Im Profil im Repository gesperrt.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub credential_writeback: bool,
    /// Wohin dieser Agent seine Inferenz schickt (GitHub #112). `model-server` (Vorgabe) nimmt nur den Modellserver, den Humanitl einstellt (`llm.endpoint`); ein Agent, der nur so ein Modell erreicht (`OpenCode`, pi), startet ohne ihn nicht (`LLM_012`). `own` lässt den Agenten seine eigenen Provider nutzen, bei `OpenCode` etwa dessen Provider `opencode` (`OpenCode Zen`) mit seinen freien Modellen: Humanitl schreibt ihm dann weder Provider noch Modell und reicht nur die Inferenz-Pfade dieser Provider ungehalten durch. Prompts und gelesene Dateien gehen dann an den Anbieter, erst nach dem Hinweis auf Cloud-Inferenz (`LLM_010`) und einer Bestätigung (`LLM_011`). Jeder andere Anbieter, den der Agent selbst anspricht, wird wie jede andere Anfrage gehalten. Ein Agent ohne diesen Modus in Humanitl startet mit `own` nicht (`LLM_013`). Im Profil im Repository gesperrt: wohin Prompts und Dateien gehen, entscheidet der Nutzer.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub inference: AgentInference,
    /// Verweis auf den eigenen Zugangsschlüssel dieses Agenten im Schlüsselbund (GitHub #199), in der Form von `llm.api_key_ref`; nie der Schlüssel selbst. Gesetzt mit `humanitl agents key set <agent>` (der Schlüssel kommt über die Standardeingabe) oder im Anmeldeschritt der geführten Einrichtung. Eine Session dieses Agenten bekommt dann diesen Schlüssel statt `llm.api_key_ref`, und der Agent spricht mit seinem eigenen Anbieter statt mit dem Modellserver; `llm.api_key_ref` bleibt der Rückfall für jeden Agenten ohne eigenen Schlüssel und der Schlüssel des Modellservers. Nur für einen Agenten, der ein Modell nicht allein über den Modellserver erreicht. Im Profil im Repository gesperrt.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub api_key_ref: Option<String>,
    /// Die eigenen Optionen dieses Agenten (GitHub #199), `agents.<id>.options.<name>`. Welche es gibt, mit Typ, Vorgabe und einem Satz, erklärt der Adapter des Agenten; Katalog, Einstellungen und `docs/CONFIG.md` zeigen sie. Ein unbekannter Name oder ein Wert außerhalb der erklärten lässt den Start mit `CONFIG_003` ablehnen. Im Profil im Repository gesperrt.
    #[schemars(
        schema_with = "options_schema",
        extend("x-tier" = "advanced", "x-project-scope" = "denied")
    )]
    pub options: BTreeMap<String, AgentOptionValue>,
    /// Wie dieser Agent in Isolation installiert wird (GitHub #202). `verified` (Vorgabe) nimmt den geprüften Weg, wo der Anbieter eine Prüfung anbietet (Signatur, Prüfsummenliste oder Release-Digest); ein Agent, dessen Anbieter keine anbietet, hat nur das Installationsskript des Anbieters, und Status und geführte Einrichtung sagen das. `vendor-script` nimmt das Installationsskript des Anbieters (oder sein npm-Paket) auch dort, wo es einen geprüften Weg gibt: Es läuft nur im Wartungslauf, in einer Sandbox ohne Projekt mit eigenem leerem Home, und ihm wird über TLS vertraut wie der Anleitung des Anbieters, ohne eigene Prüfung des Hintergrunddienstes. Im Profil im Repository gesperrt.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub install: AgentInstall,
    /// Ob der Hintergrunddienst diesen Agenten aktuell hält (GitHub #203), `off`, `notify` oder `install`; ungesetzt gilt `agents.auto_update`. Im Profil im Repository gesperrt.
    #[schemars(
        schema_with = "optional_auto_update_schema",
        extend("x-tier" = "expert", "x-project-scope" = "denied")
    )]
    pub auto_update: Option<AutoUpdate>,
}

/// Ob der Hintergrunddienst einen isoliert installierten Agenten aktuell
/// hält (`agents.auto_update`, `agents.<id>.auto_update`, GitHub #203).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AutoUpdate {
    /// Keine Anfrage von sich aus; nach einer neueren Version wird nur auf
    /// Wunsch gefragt.
    #[default]
    Off,
    /// Höchstens einmal am Tag nach der aktuellen Version fragen und eine
    /// neuere zeigen; nichts installieren.
    Notify,
    /// Wie `notify`, und eine neuere Version in einem Wartungslauf
    /// installieren, solange keine Sitzung läuft.
    Install,
}

impl AutoUpdate {
    /// Der Name, wie ihn `config.toml`, die Leitung und die CLI schreiben.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Notify => "notify",
            Self::Install => "install",
        }
    }

    /// Ob der Hintergrunddienst von sich aus nach der Version fragt.
    #[must_use]
    pub const fn checks(self) -> bool {
        !matches!(self, Self::Off)
    }
}

impl AgentsConfig {
    /// Der wirksame Wert für `agent` (GitHub #203): `agents.<id>.auto_update`,
    /// sonst `agents.auto_update`, sonst `off`.
    #[must_use]
    pub fn auto_update_of(&self, agent: &str) -> AutoUpdate {
        self.settings(agent)
            .and_then(|settings| settings.auto_update)
            .unwrap_or(self.auto_update)
    }
}

/// Das Schema von `agents.<id>.auto_update`: ein Wert der Aufzählung oder
/// nichts, als ein Knoten ohne `anyOf` wie [`optional_source_schema`].
fn optional_auto_update_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": ["string", "null"],
        "enum": ["off", "notify", "install", null],
    })
}

/// Wie ein Agent in Isolation installiert wird (`agents.<id>.install`,
/// GitHub #202).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AgentInstall {
    /// Der geprüfte Weg, wo der Anbieter eine Prüfung anbietet.
    #[default]
    Verified,
    /// Das Installationsskript oder npm-Paket des Anbieters, nur im
    /// Wartungslauf.
    VendorScript,
}

impl AgentInstall {
    /// Der Name, wie ihn `config.toml` und `humanitl config set` schreiben.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::VendorScript => "vendor-script",
        }
    }
}

impl AgentsConfig {
    /// `agents.<id>.install` eines Agenten; ein unbekannter Agent nimmt die
    /// Vorgabe `verified` (GitHub #202).
    #[must_use]
    pub fn install(&self, agent: &str) -> AgentInstall {
        self.settings(agent)
            .map_or(AgentInstall::default(), |settings| settings.install)
    }
}

/// Der Wert einer eigenen Option eines Agenten (`agents.<id>.options.<name>`,
/// GitHub #199): ein Schalter, eine ganze Zahl oder ein Text. Welche Werte
/// gelten, erklärt der Adapter; dieses Crate kennt ihn nicht.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AgentOptionValue {
    /// Ein Schalter.
    Bool(bool),
    /// Eine ganze Zahl.
    Integer(i64),
    /// Ein Text, auch der Wert einer Auswahl.
    Text(String),
}

impl AgentOptionValue {
    /// Der Wert als Text, wie `humanitl config set` ihn nimmt.
    #[must_use]
    pub fn as_text(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Integer(value) => value.to_string(),
            Self::Text(value) => value.clone(),
        }
    }
}

/// Das Schema von `agents.<id>.options`: eine offene Gruppe, deren Namen
/// der Adapter erklärt (`x-open-group`). Das Laden zerlegt sie wie eine
/// Gruppe, jeder Name ist ein eigenes Blatt mit eigener Herkunft
/// ([`crate::schema::field`]); eine höhere Ebene ersetzt so nur die Optionen,
/// die sie nennt, nie die ganze Tabelle.
fn options_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "x-open-group": true,
        "additionalProperties": { "type": ["boolean", "integer", "string"] },
        "default": {},
    })
}

/// Woher der Zugangsschlüssel einer Session dieses Agenten kommt
/// (GitHub #199).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOrigin {
    /// Kein Schlüssel: weder ein eigener noch `llm.api_key_ref`.
    None,
    /// Der eigene Schlüssel des Agenten, `agents.<id>.api_key_ref`.
    Agent,
    /// Der gemeinsame Rückfall, `llm.api_key_ref`.
    Shared,
}

impl KeyOrigin {
    /// Das Wort, wie es Status, Leitung und CLI führen: `own` für
    /// `agents.<id>.api_key_ref`, `shared` für `llm.api_key_ref`, leer ohne
    /// Schlüssel. Den Verweis selbst trägt `AgentDepot.key_ref`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Agent => "own",
            Self::Shared => "shared",
        }
    }
}

/// Woher der Schlüssel einer Session von `agent` käme (GitHub #199).
///
/// Die Rangfolge: der eigene Schlüssel des Agenten
/// (`agents.<id>.api_key_ref`) vor dem gemeinsamen (`llm.api_key_ref`). Den
/// eigenen nimmt nur ein Agent, der mit seinem eigenen Anbieter spricht
/// (`own_provider`, die Antwort seines Adapters); einer, der ein Modell nur
/// über den Modellserver erreicht, nimmt immer den gemeinsamen.
#[must_use]
pub fn key_origin(config: &Config, agent: &str, own_provider: bool) -> KeyOrigin {
    if own_provider && own_key_ref(config, agent).is_some() {
        return KeyOrigin::Agent;
    }
    if config.llm.api_key_ref.is_some() {
        KeyOrigin::Shared
    } else {
        KeyOrigin::None
    }
}

/// `agents.<id>.api_key_ref`, wenn er gesetzt und nicht leer ist.
#[must_use]
pub fn own_key_ref<'a>(config: &'a Config, agent: &str) -> Option<&'a str> {
    config
        .agents
        .settings(agent)
        .and_then(|settings| settings.api_key_ref.as_deref())
        .filter(|reference| !reference.trim().is_empty())
}

/// Richtet die Konfiguration einer Session von `agent` auf dessen eigenen
/// Schlüssel aus (GitHub #199), und gibt zurück, woher der Schlüssel kommt.
///
/// Mit eigenem Schlüssel ([`KeyOrigin::Agent`]) steht er an der Stelle von
/// `llm.api_key_ref`, und der Modellserver fällt für diese Session weg
/// (`llm.endpoint`, `llm.models`, `llm.servers`, die Wahl des Servers): Der
/// eigene Schlüssel gehört zum eigenen Anbieter des Agenten und geht nie an
/// einen Modellserver, für den ihn niemand eingegeben hat. Alles, was danach
/// den Schlüssel, die Durchreiche, den Hinweis auf Cloud-Inferenz oder die
/// Maske der Aufzeichnung liest, liest dieselbe Konfiguration. Ohne eigenen
/// Schlüssel bleibt alles, wie es ist. Ein zweiter Aufruf ändert nichts mehr.
pub fn apply_own_key(config: &mut Config, agent: &str, own_provider: bool) -> KeyOrigin {
    let origin = key_origin(config, agent, own_provider);
    if origin != KeyOrigin::Agent {
        return origin;
    }
    let reference = own_key_ref(config, agent).map(ToOwned::to_owned);
    config.llm.api_key_ref = reference;
    config.llm.endpoint = None;
    config.llm.models = Vec::new();
    config.llm.servers = BTreeMap::new();
    config.llm.active = None;
    config.llm.server = None;
    config.llm.choice = None;
    origin
}

/// Wohin ein Agent seine Inferenz schickt (`agents.<id>.inference`,
/// GitHub #112).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AgentInference {
    /// Nur an den Modellserver, den Humanitl einstellt (`llm.endpoint`).
    #[default]
    ModelServer,
    /// An die eigenen Provider des Agenten, soweit sein Adapter sie in
    /// Humanitl kennt; Humanitl schreibt ihm weder Provider noch Modell.
    Own,
}

impl AgentInference {
    /// Der Name, wie ihn `config.toml` und `humanitl config set` schreiben.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModelServer => "model-server",
            Self::Own => "own",
        }
    }
}

impl AgentsConfig {
    /// `agents.<id>.inference` eines Agenten; ein unbekannter Agent nimmt
    /// die Vorgabe `model-server` (GitHub #112).
    #[must_use]
    pub fn inference(&self, agent: &str) -> AgentInference {
        self.settings(agent)
            .map_or(AgentInference::default(), |settings| settings.inference)
    }
}

/// Das Schema von `agents.<id>.source`: eine Zeichenkette aus der Aufzählung
/// oder nichts, als ein Knoten ohne `anyOf`, damit der Durchlauf des Schemas
/// ihn als Blatt sieht (`tests/config_readers.rs`).
fn optional_source_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": ["string", "null"],
        "enum": ["host", "depot", null],
    })
}

impl Default for AgentSourceSettings {
    fn default() -> Self {
        Self {
            source: None,
            credential_writeback: true,
            inference: AgentInference::default(),
            api_key_ref: None,
            options: BTreeMap::new(),
            install: AgentInstall::default(),
            auto_update: None,
        }
    }
}

/// Wofür eine Sperre gilt.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum LockScope {
    /// Für jeden Agenten.
    All,
    /// Für einen Agenten, mit seiner Kennung.
    Agent(String),
}

/// Eine Sperre der Quelle durch eine Vorgabe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    /// Wer sperrt, so wie Status, App und CLI es nennen: die Vorgabedatei.
    pub by: String,
}

impl Locked {
    /// Die Quelle, auf die jede Sperre festlegt. [`SourceLock::lock`] baut
    /// nur Sperren auf `depot` (ADR-0023 Punkt 1); Texte über eine Sperre
    /// nehmen den Wert von hier, statt ihn zu wiederholen.
    pub const SOURCE: AgentSource = AgentSource::Depot;
}

/// Die Sperren der Firma. Jede nennt `depot`; eine auf `host` lässt
/// sich nicht bauen ([`SourceLock::lock`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceLock {
    all: Option<Locked>,
    agents: BTreeMap<String, Locked>,
}

impl SourceLock {
    /// Keine Sperre.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Die Sperren aus der Firmen-Vorgabedatei.
    ///
    /// Die Datei gibt es noch nicht (BACKLOG Abschnitt 9, Punkt 21); bis dahin
    /// ist das immer [`SourceLock::none`]. Hintergrunddienst und CLI lesen die Sperre nur
    /// hier, damit die Datei später an genau einer Stelle dazukommt.
    #[must_use]
    pub fn of_policy(paths: &Paths) -> Self {
        let _ = paths;
        Self::none()
    }

    /// Fügt eine Sperre hinzu.
    ///
    /// # Errors
    ///
    /// `AGENT_010`, wenn die Sperre `host` nennt: Eine Vorgabe darf den
    /// Agenten nur in die isolierte Installation zwingen, nie auf den Host (ADR-0023 Punkt 1).
    pub fn lock(
        mut self,
        scope: LockScope,
        source: AgentSource,
        by: impl Into<String>,
    ) -> Result<Self, Diagnostic> {
        let by = by.into();
        if source != Locked::SOURCE {
            return Err(Diagnostic::builder(AGENT_010, Severity::Error)
                .why(format!(
                    "the company lock {by} fixes an agent source to `{}`, the source on this \
                     computer; a lock may only fix it to the isolated installation, so this lock \
                     is refused",
                    source.as_str()
                ))
                .build());
        }
        let locked = Locked { by };
        match scope {
            LockScope::All => self.all = Some(locked),
            LockScope::Agent(agent) => {
                self.agents.insert(agent, locked);
            }
        }
        Ok(self)
    }

    /// Die Sperre, die für diesen Agenten gilt: die eigene vor der für alle.
    #[must_use]
    pub fn for_agent(&self, agent: &str) -> Option<&Locked> {
        self.agents.get(agent).or(self.all.as_ref())
    }

    /// Ob irgendeine Sperre besteht.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.all.is_none() && self.agents.is_empty()
    }
}

/// Welche Stelle die wirksame Quelle bestimmt hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceOrigin {
    /// Nichts gesetzt: die Vorgabe `host`.
    Default,
    /// `agents.source`.
    AllAgents,
    /// `agents.<id>.source`.
    Agent,
    /// Die Sperre einer Vorgabe.
    Lock,
}

impl SourceOrigin {
    /// Der Name, wie ihn Status und Leitung führen.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::AllAgents => "agents.source",
            Self::Agent => "agents.<id>.source",
            Self::Lock => "policy",
        }
    }
}

/// Die wirksame Quelle eines Agenten, mit Herkunft und Sperre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveSource {
    /// Host oder isoliert installiert.
    pub source: AgentSource,
    /// Welche Stelle das entschieden hat.
    pub origin: SourceOrigin,
    /// Die Sperre, wenn eine gilt; dann ist `source` immer `depot`.
    pub locked: Option<Locked>,
}

impl EffectiveSource {
    /// Ob das Programm dieses Agenten aus der isolierten Installation kommen muss.
    #[must_use]
    pub fn is_depot(&self) -> bool {
        self.source == AgentSource::Depot
    }
}

/// Die wirksame Quelle eines Agenten (ADR-0023 Punkt 1): die Sperre vor
/// `agents.<id>.source` vor `agents.source`, sonst `host`.
///
/// Eine unbekannte Kennung hat keine eigene Einstellung; für sie gelten
/// `agents.source` und eine Sperre für alle.
#[must_use]
pub fn effective_source(agent: &str, config: &Config, lock: &SourceLock) -> EffectiveSource {
    if let Some(locked) = lock.for_agent(agent) {
        return EffectiveSource {
            source: AgentSource::Depot,
            origin: SourceOrigin::Lock,
            locked: Some(locked.clone()),
        };
    }
    if let Some(source) = config
        .agents
        .settings(agent)
        .and_then(|settings| settings.source)
    {
        return EffectiveSource {
            source,
            origin: SourceOrigin::Agent,
            locked: None,
        };
    }
    let origin = if config.agents.source == AgentSource::default() {
        SourceOrigin::Default
    } else {
        SourceOrigin::AllAgents
    };
    EffectiveSource {
        source: config.agents.source,
        origin,
        locked: None,
    }
}

/// Der Befund für einen Start oder Schreibweg, den eine Sperre ablehnt.
#[must_use]
pub fn locked_refusal(agent: &str, locked: &Locked, what: &str) -> Diagnostic {
    Diagnostic::builder(AGENT_010, Severity::Blocking)
        .why(format!(
            "the company lock {} fixes the source of the agent {agent} to the isolated installation; {what} is \
             refused",
            locked.by
        ))
        .build()
}

/// Lehnt ab, was eine Sperre umginge: `host` für `agents.source` oder für
/// `agents.<id>.source` eines gesperrten Agenten (ADR-0023 Punkt 1).
///
/// `path` ist der kanonische Schlüssel, `value` der neue Wert als Text, `None`
/// für das Entfernen. Jeder Schreibweg ruft genau diese Funktion: `humanitl
/// agents source`, `humanitl config set`, die Einstellungszeile der App und
/// `ChangeSetting` über die RPC.
///
/// # Errors
///
/// `AGENT_010`, dessen `why` die Vorgabe nennt; ohne `fix`.
pub fn refuse_locked_write(
    path: &str,
    value: Option<&str>,
    lock: &SourceLock,
) -> Result<(), Diagnostic> {
    if lock.is_empty() || value.map(str::trim) != Some(AgentSource::Host.as_str()) {
        return Ok(());
    }
    let what = format!("setting {path} to `host`, the source on this computer,");
    if path == "agents.source" {
        let first = lock
            .all
            .iter()
            .map(|locked| ("every agent", locked))
            .chain(
                lock.agents
                    .iter()
                    .map(|(agent, locked)| (agent.as_str(), locked)),
            )
            .next();
        if let Some((agent, locked)) = first {
            return Err(locked_refusal(agent, locked, &what));
        }
        return Ok(());
    }
    let Some(agent) = path
        .strip_prefix("agents.")
        .and_then(|rest| rest.strip_suffix(".source"))
    else {
        return Ok(());
    };
    match lock.for_agent(agent) {
        Some(locked) => Err(locked_refusal(agent, locked, &what)),
        None => Ok(()),
    }
}

/// Die Hinweise beim Laden: `depot` für einen Agenten, dessen Adapter noch
/// kein Rezept für eine isolierte Installation hat. Gültig bleibt die Einstellung; der Start
/// antwortet mit `AGENT_015`. Ob es ein Rezept gibt, sagt `has_recipe`, die
/// Schicht, die das Rezeptverzeichnis kennt (`humanitl_sandbox`); diese Crate
/// führt keine Liste davon.
#[must_use]
pub fn depot_notices(config: &Config, has_recipe: impl Fn(&str) -> bool) -> Vec<Diagnostic> {
    KNOWN_AGENTS
        .iter()
        .filter(|agent| !has_recipe(agent))
        .filter(|agent| {
            config
                .agents
                .settings(agent)
                .and_then(|settings| settings.source)
                == Some(AgentSource::Depot)
        })
        .map(|agent| {
            Diagnostic::builder(AGENT_015, Severity::Warning)
                .why(format!(
                    "agents.{agent}.source is `depot`, and the adapter of {agent} brings no recipe \
                     for the isolated installation yet; a start with this agent stops with AGENT_015"
                ))
                .fix(FixAction::CopyCommand(format!(
                    "humanitl agents source {agent} host"
                )))
                .build()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn config(all: Option<AgentSource>, claude: Option<AgentSource>) -> Config {
        let mut config = Config::default();
        if let Some(all) = all {
            config.agents.source = all;
        }
        config.agents.claude.source = claude;
        config
    }

    fn locked_all() -> SourceLock {
        SourceLock::none()
            .lock(
                LockScope::All,
                AgentSource::Depot,
                "/etc/humanitl/policy.toml",
            )
            .unwrap()
    }

    #[test]
    fn the_default_is_host() {
        let found = effective_source("claude", &Config::default(), &SourceLock::none());
        assert_eq!(found.source, AgentSource::Host);
        assert_eq!(found.origin, SourceOrigin::Default);
        assert_eq!(found.locked, None);
    }

    #[test]
    fn agents_source_applies_to_every_agent_and_the_own_setting_wins() {
        let all_depot = config(Some(AgentSource::Depot), None);
        for agent in KNOWN_AGENTS {
            let found = effective_source(agent, &all_depot, &SourceLock::none());
            assert_eq!(found.source, AgentSource::Depot, "{agent}");
            assert_eq!(found.origin, SourceOrigin::AllAgents);
        }
        let own = config(Some(AgentSource::Depot), Some(AgentSource::Host));
        let found = effective_source("claude", &own, &SourceLock::none());
        assert_eq!(found.source, AgentSource::Host);
        assert_eq!(found.origin, SourceOrigin::Agent);
        assert_eq!(
            effective_source("codex", &own, &SourceLock::none()).source,
            AgentSource::Depot
        );
    }

    /// Mutationsbeweis: Wer die Sperre in `effective_source` übergeht, färbt
    /// diesen Test rot.
    #[test]
    fn the_lock_beats_both_settings() {
        let host_everywhere = config(Some(AgentSource::Host), Some(AgentSource::Host));
        let found = effective_source("claude", &host_everywhere, &locked_all());
        assert_eq!(found.source, AgentSource::Depot);
        assert_eq!(found.origin, SourceOrigin::Lock);
        assert_eq!(
            found.locked.map(|locked| locked.by).as_deref(),
            Some("/etc/humanitl/policy.toml")
        );
        let only_codex = SourceLock::none()
            .lock(
                LockScope::Agent("codex".to_owned()),
                AgentSource::Depot,
                "policy",
            )
            .unwrap();
        assert!(effective_source("codex", &host_everywhere, &only_codex).is_depot());
        assert!(!effective_source("claude", &host_everywhere, &only_codex).is_depot());
    }

    #[test]
    fn a_lock_on_host_is_refused() {
        let refused = SourceLock::none()
            .lock(LockScope::All, AgentSource::Host, "policy")
            .unwrap_err();
        assert_eq!(refused.code, AGENT_010);
        assert!(
            refused
                .why
                .contains("only fix it to the isolated installation"),
            "{}",
            refused.why
        );
    }

    #[test]
    fn every_write_of_host_is_refused_under_the_lock_and_names_the_policy() {
        let lock = locked_all();
        for path in [
            "agents.source",
            "agents.claude.source",
            "agents.opencode.source",
        ] {
            let refused = refuse_locked_write(path, Some("host"), &lock).unwrap_err();
            assert_eq!(refused.code, AGENT_010, "{path}");
            assert!(refused.why.contains("/etc/humanitl/policy.toml"));
            assert!(refused.fix.is_none(), "no way around the policy");
        }
        assert_eq!(
            refuse_locked_write("agents.claude.source", Some(" host "), &lock)
                .unwrap_err()
                .code,
            AGENT_010,
            "a value with spaces is the same host"
        );
        assert!(refuse_locked_write("agents.claude.source", Some("depot"), &lock).is_ok());
        assert!(
            refuse_locked_write("agents.claude.credential_writeback", Some("host"), &lock).is_ok()
        );
        assert!(refuse_locked_write("agents.source", Some("host"), &SourceLock::none()).is_ok());
    }

    #[test]
    fn a_lock_for_one_agent_refuses_its_key_and_the_key_for_all() {
        let lock = SourceLock::none()
            .lock(
                LockScope::Agent("claude".to_owned()),
                AgentSource::Depot,
                "policy",
            )
            .unwrap();
        assert!(refuse_locked_write("agents.claude.source", Some("host"), &lock).is_err());
        assert!(refuse_locked_write("agents.codex.source", Some("host"), &lock).is_ok());
        assert!(refuse_locked_write("agents.source", Some("host"), &lock).is_err());
    }

    /// GitHub #199: the agent's own key comes before `llm.api_key_ref`, and
    /// with it the model server drops out of the session, so the own key
    /// never goes to a server it was not entered for. Mutation proof: a
    /// `key_origin` that checks `llm.api_key_ref` first colours this red.
    #[test]
    fn the_own_key_comes_before_the_shared_one_and_drops_the_model_server() {
        let mut config = Config::default();
        config.llm.api_key_ref = Some("file:llm".to_owned());
        config.llm.endpoint = Some(url::Url::parse("http://127.0.0.1:11434/v1").unwrap());
        config.llm.models = vec!["qwen".to_owned()];
        config.agents.claude.api_key_ref = Some("file:agent-claude".to_owned());

        assert_eq!(key_origin(&config, "claude", true), KeyOrigin::Agent);
        assert_eq!(key_origin(&config, "codex", true), KeyOrigin::Shared);
        // An agent that reaches a model only through the server keeps the
        // server's key, even with an own reference written by hand.
        assert_eq!(key_origin(&config, "claude", false), KeyOrigin::Shared);

        let mut claude = config.clone();
        assert_eq!(apply_own_key(&mut claude, "claude", true), KeyOrigin::Agent);
        assert_eq!(claude.llm.api_key_ref.as_deref(), Some("file:agent-claude"));
        assert_eq!(claude.llm.endpoint, None);
        assert!(claude.llm.models.is_empty());
        let again = claude.clone();
        apply_own_key(&mut claude, "claude", true);
        assert_eq!(claude, again, "a second call changes nothing");

        let mut codex = config.clone();
        assert_eq!(apply_own_key(&mut codex, "codex", true), KeyOrigin::Shared);
        assert_eq!(codex, config, "without an own key nothing changes");

        let mut none = Config::default();
        assert_eq!(apply_own_key(&mut none, "codex", true), KeyOrigin::None);
    }

    #[test]
    fn depot_without_a_recipe_is_a_notice_at_load() {
        let mut config = Config::default();
        config.agents.opencode.source = Some(AgentSource::Depot);
        config.agents.claude.source = Some(AgentSource::Depot);
        let notices = depot_notices(&config, |agent| agent == "claude");
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].code, AGENT_015);
        assert_eq!(notices[0].severity, Severity::Warning);
        assert!(notices[0].why.contains("agents.opencode.source"));
    }
}
