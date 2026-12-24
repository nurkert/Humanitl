//! Der Erweiterungspunkt für Agenten (`backlog/CONVENTIONS.md` 3.10).
//!
//! Humanitl startet nicht irgendein Programm, sondern einen bekannten Agenten
//! mit bekannten Eigenheiten. Was ein Agent braucht, damit er in der Sandbox
//! anläuft — sein Kommando, seine Umgebung, seine Konfigurationsdateien —, und
//! was er von sich aus ins Netz tut, weiß nur sein Adapter. Der Daemon kennt
//! ihn als [`AgentAdapter`] und fügt seine Beiträge in den `LaunchPlan` ein.
//!
//! Die Zusagen, die kein Compiler prüft und die jeder Adapter einhalten muss:
//!
//! 1. **Keine neue Tür.** Ein Adapter fügt keine Bridge und keine
//!    seccomp-Familie hinzu. Beides kommt aus dem Profil
//!    ([`crate::profile`]), und das Profil kennt genau eine Bridge.
//! 2. **Nichts nach `/work`.** Jede Datei aus [`AgentAdapter::files`] liegt
//!    außerhalb des Projektverzeichnisses; sonst schriebe Humanitl in ein
//!    Repository, das ihm nicht gehört, und der Agent könnte seine eigene
//!    Konfiguration umschreiben. [`SandboxFile::is_outside_work`] hält das
//!    fest, [`files_inside_work`] prüft es.
//! 3. **Kein Netz in der Vorprüfung.** [`AgentAdapter::preflight`] läuft auf
//!    dem Host, bevor irgendetwas startet. Es darf den Dateibaum ansehen und
//!    sonst nichts. Ob der LLM-Endpunkt antwortet, beantwortet die Probe aus
//!    HUM-039, nicht der Adapter.
//!
//! The MVP shipped two adapters, [`opencode::OpenCodeAdapter`] and
//! [`pi::PiAdapter`] (HUM-274); [`claude::ClaudeCodeAdapter`] (HUM-514) is
//! the third, [`codex::CodexAdapter`] (HUM-515) the fourth,
//! [`agy::AntigravityAdapter`] (HUM-517) the fifth. Further ones do not
//! touch this core.

pub mod agy;
pub mod briefing;
pub mod claude;
pub mod cloud;
pub mod codex;
pub mod common;
pub mod connection_check;
pub mod depot;
pub mod descriptor;
pub mod inference;
pub mod locate;
pub mod node;
pub mod opencode;
pub mod opencode_models;
pub mod passthrough;
pub mod pi;
pub mod pi_config;
pub mod skill;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use humanitl_config::secret::ApiKey;
use std::collections::BTreeMap;

use humanitl_config::{
    AgentBriefing, AgentInference, AgentOptionValue, HoldConfig, Language, LlmConfig,
};
use humanitl_core::rule::Rule;
use humanitl_core::{Diagnostic, SessionId};

pub use crate::agent::agy::AntigravityAdapter;
pub use crate::agent::claude::ClaudeCodeAdapter;
pub use crate::agent::codex::CodexAdapter;
pub use crate::agent::descriptor::{AgentCapabilities, AgentDescriptor};
pub use crate::agent::locate::{
    AGENT_PROGRAM_DIR, AgentProgram, bind_agent_program, plan_agent_program, plan_configured_agent,
};
pub use crate::agent::opencode::OpenCodeAdapter;
pub use crate::agent::pi::PiAdapter;

/// Der Ort in der Sandbox, an dem das Projekt liegt.
///
/// Dasselbe wie [`crate::profile::WORK_DST`]; hier noch einmal als Pfad, damit
/// [`AgentContext::work_dir_sandbox`] einen Vorgabewert hat.
pub const WORK_DIR_SANDBOX: &str = crate::profile::WORK_DST;

/// Das Heimatverzeichnis des Agenten in der Sandbox.
///
/// Eine tmpfs, damit `~/.config` und `~/.local/share` des Agenten nicht auf dem
/// Host landen. Derselbe Wert wie [`crate::bwrap_args::DEFAULT_HOME`].
pub const AGENT_HOME: &str = crate::bwrap_args::DEFAULT_HOME;

/// Das Verzeichnis, in dem die Dateien der Adapter in der Sandbox liegen.
///
/// Unter `/etc`, nicht unter `/work` und nicht unter [`AGENT_HOME`]: der Agent
/// soll seine eigene Konfiguration lesen und nicht ändern können.
pub const AGENT_CONFIG_DIR: &str = "/etc/humanitl";

/// Rechte einer Datei, die der Agent nur lesen darf.
///
/// Der Wert dokumentiert die Absicht und wird nicht angewandt: die Dateien
/// kommen als `--ro-bind-data` in die Sandbox, und `bwrap` bestimmt den Modus
/// selbst (gemessen 0600, nur lesbar eingehängt). Wer den Modus wirklich
/// setzen will, braucht einen anderen Mechanismus als einen Deskriptor.
pub const MODE_READ_ONLY: u32 = 0o444;

/// Ziele, die kein Adapter belegen darf: die Sandbox setzt sie selbst.
///
/// Der Proxy-Socket, die CA, ihr Bündel, der Shim und die drei
/// Identitätsdateien. Eine Adapter-Datei mit demselben Ziel stünde in der
/// Argumentliste dahinter und verdeckte sie.
pub const RESERVED_FILE_TARGETS: &[&str] = &[
    crate::profile::PROXY_SOCKET_DST,
    crate::profile::CA_CERT_DST,
    crate::profile::CA_BUNDLE_DST,
    crate::profile::SHIM_DST,
    crate::bwrap_args::PASSWD_DST,
    crate::bwrap_args::GROUP_DST,
    crate::bwrap_args::HOSTS_DST,
];

/// Bäume, die kein Adapter belegen darf.
///
/// `/proc`, `/sys` und `/dev` gehören dem Kern, `/run/humanitl` der Sandbox
/// selbst.
pub const RESERVED_FILE_TREES: &[&str] = &["/proc", "/sys", "/dev", "/run/humanitl"];

/// Alles, was ein Adapter über die Sitzung wissen muss, für die er vorbereiten
/// soll.
///
/// `backlog/sprint-3.md` (HUM-037) nennt diesen Typ `SessionContext`. Der Name
/// ist in dieser Crate schon vergeben: [`crate::profile::SessionContext`] ist
/// der Kontext des Launchers (Host-Pfade von Socket, CA und Shim,
/// `backlog/CONVENTIONS.md` 4.12), und der Adapter braucht etwas anderes. Beide
/// Kontexte gehören zur selben Sitzung und entstehen nebeneinander im Daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentContext {
    /// Die Sitzung, zu der diese Sandbox gehört.
    pub session: SessionId,
    /// Das Projektverzeichnis auf dem Host.
    pub work_dir_host: PathBuf,
    /// Das Projektverzeichnis in der Sandbox, immer [`WORK_DIR_SANDBOX`].
    pub work_dir_sandbox: PathBuf,
    /// Der LLM-Endpunkt und seine Modelle aus der Konfiguration.
    ///
    /// `llm.models` leer heißt „kein Modell konfiguriert" und führt zu
    /// `LLM_004`; der Agent bekommt dann ein Platzhalter-Modell.
    pub llm: LlmConfig,
    /// Ersetzt die Kommandozeile des Adapters vollständig (`agent.command`).
    pub agent_command_override: Option<Vec<OsString>>,
    /// Woher dieses Kommando kommt: aus `agent.command` oder von der
    /// Kommandozeile des Aufrufers.
    ///
    /// Ein Befund über ein Kommando, das der Aufrufer selbst hinter `--`
    /// geschrieben hat, darf nicht `agent.command` anfassen -- die Einstellung
    /// hat damit nichts zu tun, und ein Vorschlag, sie zu ändern, änderte auch
    /// nichts (HUM-135).
    pub agent_command_from_caller: bool,
    /// Der Port, auf dem die Bridge in der Sandbox lauscht
    /// ([`crate::profile::PROXY_PORT`]).
    pub proxy_port: u16,
    /// Das CA-Zertifikat in der Sandbox
    /// ([`crate::profile::CA_CERT_DST`]).
    pub ca_path_sandbox: PathBuf,
    /// Die Sprache des Nutzers, für Texte, die der Agent zu sehen bekommt.
    pub language: Language,
    /// Wie eine Anfrage angehalten und beantwortet wird (`hold`).
    ///
    /// Das Briefing nennt die Frist (`hold.timeout_secs`) und den Ask-Modus
    /// (`hold.ask_mode`), und beide Angaben müssen die sein, nach denen der
    /// Proxy tatsächlich arbeitet: ein Agent, dem eine falsche Frist genannt
    /// wird, bricht zu früh ab oder wartet auf eine Frage, die niemand stellt
    /// (HUM-071). Mit `ask_mode = upstream` ist die Frist die, nach der der
    /// Agent die Antwort des Entscheidungs-Proxys abwartet
    /// ([`HoldConfig::for_agent`], HUM-512).
    pub hold: HoldConfig,
    /// Ob die Instruktionsdatei angelegt wird (`agent.briefing`).
    pub briefing: AgentBriefing,
    /// Der Suchpfad des Hosts (`$PATH`), aus dem [`AgentAdapter::preflight`]
    /// das Kommando sucht.
    ///
    /// Der Wert wird hereingereicht, statt ihn hier aus der Prozessumgebung zu
    /// lesen: `humanitl_config::Env` ist die einzige Stelle, die die Umgebung
    /// liest (`backlog/CONVENTIONS.md` 4.11). Nebenbei kann ein Test damit
    /// einen Pfad ohne den Agenten vorgeben, ohne die Umgebung des Prozesses
    /// anzufassen.
    ///
    /// `None` heißt „Suchpfad unbekannt", nicht „Suchpfad leer". Die
    /// Vorprüfung sucht dann nicht und meldet nichts; ein Befund über ein
    /// fehlendes Programm braucht einen Beleg. Wer die Prüfung will, setzt den
    /// Pfad mit [`AgentContext::with_host_path`].
    pub host_path: Option<OsString>,
    /// Das Heimatverzeichnis des Agenten in der Sandbox.
    ///
    /// Aus `[env].HOME` des Profils beziehungsweise `sandbox.env`; Vorgabe
    /// [`AGENT_HOME`]. Der Adapter setzt `HOME` und die `XDG_*`-Variablen
    /// darauf und legt seine zweite Kopie der Konfiguration darunter ab; ein
    /// anderes `HOME` im Profil liefe sonst ins Leere.
    pub home: PathBuf,
    /// Das Konfigurationsverzeichnis, das der Agent wirklich sieht.
    ///
    /// `None` heißt: aus [`AgentContext::home`] abgeleitet, also
    /// `<home>/.config`. Etwas anderes steht hier, wenn `sandbox.env` ein
    /// eigenes `XDG_CONFIG_HOME` setzt — und das ist kein Sonderfall, sondern
    /// der Fall, der sonst still schiefgeht: `sandbox.env` wird **nach** dem
    /// Beitrag des Adapters in die Umgebung gelegt und gewinnt. Der Agent
    /// suchte seine Konfiguration und seine Einweisung dann in einem
    /// Verzeichnis, in das die Sandbox nichts eingehängt hat; die Dateien
    /// lägen da, würden aber nie gelesen, und niemand merkte es. Deshalb
    /// entscheidet dieser Wert, wohin [`AgentAdapter::files`] schreibt.
    ///
    /// Lies ihn über [`AgentContext::config_home`], nicht aus dem Feld.
    pub config_home: Option<PathBuf>,
    /// Was die Sandbox vom Dateibaum des Hosts sieht: die Einhängungen des
    /// Profils, seine Verweise und was es überdeckt
    /// ([`SandboxView::of_profile`]).
    ///
    /// Ob ein Programm des Hosts drinnen erreichbar ist, beantwortet
    /// [`SandboxView::resolve`] und nicht ein Namensvergleich: Ein Verweis des
    /// Profils führt in eine Einhängung hinein, ein tmpfs überdeckt eine, und
    /// der Projektbaum liegt drinnen unter einem anderen Namen. Ohne
    /// Einhängungen heißt es „nicht bekannt": die Vorprüfung schweigt dann,
    /// genau wie bei [`AgentContext::host_path`].
    pub sandbox_view: SandboxView,
    /// Der Suchpfad, der in der Sandbox gilt (`[env].PATH` des Profils).
    ///
    /// Ein nacktes Kommando löst der Agent in der Sandbox gegen diesen Pfad
    /// auf und nicht gegen den des Hosts. Die Vorprüfung muss deshalb dieselbe
    /// Frage stellen: Bis zum 2026-09-07 suchte sie nur in
    /// [`AgentContext::host_path`], fand dort einen Wrapper unter `$HOME`, den
    /// keine Einhängung deckt, und meldete `AGENT_004` für einen Start, der
    /// funktioniert hätte — das gemountete Verzeichnis stand im PATH der
    /// Sandbox (HUM-139).
    ///
    /// `None` heißt „Suchpfad der Sandbox unbekannt", nicht „leer": dann wird
    /// dort nicht gesucht, und es bleibt beim Weg über den Host.
    pub sandbox_path: Option<OsString>,
    /// Was der Agent vom Zugangsschlüssel des Modells bekommt (HUM-140).
    ///
    /// Der Daemon holt den Schlüssel beim Start aus dem Schlüsselbund
    /// (`humanitl_config::secret`); ein Plan ohne Start bekommt nur die
    /// Ansage, dass einer käme ([`AgentKey::Withheld`]), damit Dateiliste und
    /// Kommandozeile dieselben sind wie beim Start, ohne dass für eine Anzeige
    /// ein Geheimnis gelesen wird.
    pub llm_key: AgentKey,
    /// The token of the agent's sign-in (GitHub #191), only when
    /// [`AgentAdapter::takes_sign_in`] says the session gets it; the same
    /// three states as [`AgentContext::llm_key`]. The adapter lays it into
    /// the sandbox as a secret file and its launcher moves it into the
    /// agent's variable; never into `argv`, the plan's environment or a
    /// configuration file.
    pub sign_in: AgentKey,
    /// The user's home on the host (`$HOME` of the daemon), whose per-user
    /// bin directories [`locate::plan_agent_program`] searches after
    /// [`AgentContext::host_path`] (HUM-278). Without it they are not searched.
    pub host_home: Option<PathBuf>,
    /// Who may own a program the daemon binds into the sandbox; `None` means
    /// the user this process runs as ([`locate::Trust::of_this_process`]).
    pub trust: Option<locate::Trust>,
    /// The agent's own options (`agents.<id>.options.*` of the adapter of
    /// this session, GitHub #199), as the configuration holds them; an
    /// option that is not set is missing. Read one through
    /// [`AgentContext::option`], which falls back to the default the
    /// adapter's descriptor declares.
    pub options: BTreeMap<String, AgentOptionValue>,
    /// Where the agent sends its inference (`agents.<id>.inference` of the
    /// adapter of this session, GitHub #112). Read it through
    /// [`AgentContext::model_server`].
    pub inference: AgentInference,
    /// The names under which the person signed in to a provider in the
    /// isolated installation ([`depot::DepotSession::stored_logins`],
    /// GitHub #304); names only, never a key. Empty for an agent of this
    /// computer and for an agent that keeps one login.
    pub stored_logins: Vec<String>,
    /// The files [`AgentAdapter::stored_files`] names, as the person stored
    /// them in the isolated installation (GitHub #303); empty for an agent
    /// of this computer. Read one through [`AgentContext::stored`].
    pub stored_config: Vec<StoredFile>,
}

/// A configuration file the person stored in the agent's isolated
/// installation, for the adapter that lays its own settings over it
/// (GitHub #303).
///
/// It may hold secrets: no finding quotes it, `Debug` names its length only,
/// and a sandbox file made from it is a [`SandboxFile::private_text`].
#[derive(Clone, PartialEq, Eq)]
pub struct StoredFile {
    /// The agent it belongs to.
    pub agent: String,
    /// Its name in the configuration directory.
    pub name: &'static str,
    /// Its path on the host, for a finding.
    pub path: PathBuf,
    /// Its content.
    pub content: zeroize::Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for StoredFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredFile")
            .field("path", &self.path)
            .field("content", &format_args!("<{} bytes>", self.content.len()))
            .finish_non_exhaustive()
    }
}

/// Der Zugangsschlüssel des Modells, so weit ihn ein Adapter sehen darf
/// (HUM-140).
///
/// Der Adapter legt ihn als Datei in die Sandbox ([`SandboxFile::secret`]) und
/// verweist in seiner Konfiguration darauf; in `argv` und in der Umgebung, die
/// `bwrap` über `--setenv` und damit über seine Kommandozeile bekommt, steht er
/// nie.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AgentKey {
    /// Kein Schlüssel konfiguriert.
    #[default]
    None,
    /// Ein Schlüssel ist konfiguriert, aber dieser Kontext baut nur einen
    /// Plan: Die Datei entsteht leer.
    Withheld,
    /// Der Schlüssel selbst, für einen Start.
    Key(ApiKey),
}

impl AgentKey {
    /// Ob überhaupt ein Schlüssel im Spiel ist.
    #[must_use]
    pub const fn is_some(&self) -> bool {
        !matches!(self, Self::None)
    }

    /// Der Inhalt der Datei in der Sandbox: der Schlüssel, oder nichts für
    /// einen Plan.
    #[must_use]
    pub fn file_content(&self) -> Vec<u8> {
        match self {
            Self::Key(key) => key.expose().as_bytes().to_vec(),
            Self::None | Self::Withheld => Vec::new(),
        }
    }
}

impl AgentContext {
    /// Ein Kontext mit den Vorgaben der Sandbox: `/work`, der Proxy-Port und
    /// die CA aus dem Profil.
    ///
    /// Alles Weitere setzt der Aufrufer; ohne `llm.endpoint` gibt es keine
    /// Passthrough-Regel, und ohne `models` läuft das Platzhalter-Modell.
    #[must_use]
    pub fn new(session: SessionId, work_dir_host: PathBuf, llm: LlmConfig) -> Self {
        Self {
            session,
            work_dir_host,
            work_dir_sandbox: PathBuf::from(WORK_DIR_SANDBOX),
            llm,
            agent_command_override: None,
            agent_command_from_caller: false,
            proxy_port: crate::profile::PROXY_PORT,
            ca_path_sandbox: PathBuf::from(crate::profile::CA_CERT_DST),
            language: Language::En,
            hold: HoldConfig::default(),
            briefing: AgentBriefing::default(),
            home: PathBuf::from(AGENT_HOME),
            config_home: None,
            host_path: None,
            sandbox_view: SandboxView::default(),
            sandbox_path: None,
            llm_key: AgentKey::None,
            sign_in: AgentKey::None,
            host_home: None,
            trust: None,
            options: BTreeMap::new(),
            inference: AgentInference::default(),
            stored_logins: Vec::new(),
            stored_config: Vec::new(),
        }
    }

    /// Sets what the person stored in the isolated installation
    /// (GitHub #303).
    #[must_use]
    pub fn with_stored_config(mut self, files: Vec<StoredFile>) -> Self {
        self.stored_config = files;
        self
    }

    /// The stored file `name`, when the session's agent is installed in
    /// isolation and the person stored one.
    #[must_use]
    pub fn stored(&self, name: &str) -> Option<&StoredFile> {
        self.stored_config.iter().find(|file| file.name == name)
    }

    /// Sets the names of the stored logins (GitHub #304).
    #[must_use]
    pub fn with_stored_logins(mut self, names: Vec<String>) -> Self {
        self.stored_logins = names;
        self
    }

    /// Sets the user's home on the host, for the per-user bin directories
    /// (HUM-278).
    #[must_use]
    pub fn with_host_home(mut self, home: Option<PathBuf>) -> Self {
        self.host_home = home;
        self
    }

    /// Sets who may own a program bound into the sandbox; for tests.
    #[must_use]
    pub const fn with_trust(mut self, trust: locate::Trust) -> Self {
        self.trust = Some(trust);
        self
    }

    /// Setzt, was der Agent vom Zugangsschlüssel des Modells bekommt.
    #[must_use]
    pub fn with_llm_key(mut self, key: AgentKey) -> Self {
        self.llm_key = key;
        self
    }

    /// Sets what the agent gets of its sign-in token (GitHub #191).
    #[must_use]
    pub fn with_sign_in(mut self, token: AgentKey) -> Self {
        self.sign_in = token;
        self
    }

    /// Setzt `llm.models`.
    #[must_use]
    pub fn with_models(mut self, models: Vec<String>) -> Self {
        self.llm.models = models;
        self
    }

    /// Setzt den Override aus `agent.command`.
    #[must_use]
    pub fn with_command_override(mut self, command: Option<Vec<OsString>>) -> Self {
        self.agent_command_override = command;
        self.agent_command_from_caller = false;
        self
    }

    /// Setzt das Kommando, das der Aufrufer hinter `--` genannt hat.
    ///
    /// Dasselbe Feld wie [`AgentContext::with_command_override`], aber mit der
    /// Herkunft: Die Vorprüfung prüft dann den Pfad, der wirklich startet, und
    /// ihre Befunde reden nicht von einer Einstellung, die niemand gesetzt hat.
    #[must_use]
    pub fn with_command_from_caller(mut self, command: Vec<OsString>) -> Self {
        self.agent_command_override = Some(command);
        self.agent_command_from_caller = true;
        self
    }

    /// Setzt den Suchpfad des Hosts, aus dem die Vorprüfung das Kommando sucht.
    #[must_use]
    pub fn with_host_path(mut self, path: Option<OsString>) -> Self {
        self.host_path = path;
        self
    }

    /// Setzt die Sprache des Nutzers.
    #[must_use]
    pub const fn with_language(mut self, language: Language) -> Self {
        self.language = language;
        self
    }

    /// Setzt die Halte-Einstellungen, aus denen das Briefing Frist und
    /// Ask-Modus nimmt.
    #[must_use]
    pub fn with_hold(mut self, hold: HoldConfig) -> Self {
        self.hold = hold;
        self
    }

    /// Setzt die Einstellungen der Instruktionsdatei (`agent.briefing`).
    #[must_use]
    pub fn with_briefing(mut self, briefing: AgentBriefing) -> Self {
        self.briefing = briefing;
        self
    }

    /// Sets the agent's own options (`agents.<id>.options.*`, GitHub #199).
    #[must_use]
    pub fn with_options(mut self, options: BTreeMap<String, AgentOptionValue>) -> Self {
        self.options = options;
        self
    }

    /// The value of the agent's own option `name` as text: the configured
    /// one, else the default `declared` names (GitHub #199). An adapter
    /// passes the declaration from its own descriptor.
    #[must_use]
    pub fn option(&self, declared: &descriptor::AgentOption) -> String {
        self.options
            .get(declared.name)
            .map_or_else(|| declared.default.to_owned(), AgentOptionValue::as_text)
    }

    /// Sets where the agent sends its inference (`agents.<id>.inference`,
    /// GitHub #112).
    #[must_use]
    pub const fn with_inference(mut self, mode: AgentInference) -> Self {
        self.inference = mode;
        self
    }

    /// The model server the adapter writes into the agent's configuration:
    /// `llm.endpoint`, and only with `agents.<id>.inference = "model-server"`
    /// (GitHub #112).
    ///
    /// `None` means: write no provider and no model of Humanitl. That is the
    /// case with `own` (the agent keeps its own providers) and without an
    /// endpoint, where the agent the daemon starts itself is refused with
    /// `LLM_012` and a shell of the caller starts without a provider. Never
    /// a made-up address such as the proxy port: a provider that points
    /// nowhere starts and fails at every prompt.
    #[must_use]
    pub fn model_server(&self) -> Option<&url::Url> {
        match self.inference {
            AgentInference::ModelServer => self.llm.endpoint.as_ref(),
            AgentInference::Own => None,
        }
    }

    /// Setzt das Heimatverzeichnis des Agenten in der Sandbox.
    ///
    /// Ein leerer oder relativer Pfad wird abgelehnt und [`AGENT_HOME`]
    /// beibehalten: eine Konfiguration an einem relativen Ort fände der Agent
    /// nirgends wieder.
    #[must_use]
    pub fn with_home(mut self, home: PathBuf) -> Self {
        if home.is_absolute() {
            self.home = home;
        }
        self
    }

    /// Setzt das Konfigurationsverzeichnis, das der Agent wirklich sieht.
    ///
    /// Ein relativer Pfad wird verworfen und der abgeleitete beibehalten: in
    /// der Sandbox gibt es kein Arbeitsverzeichnis, auf das sich ein relativer
    /// `XDG_CONFIG_HOME` verlässlich bezöge.
    #[must_use]
    pub fn with_config_home(mut self, config_home: Option<PathBuf>) -> Self {
        self.config_home = config_home.filter(|path| path.is_absolute());
        self
    }

    /// Das Konfigurationsverzeichnis des Agenten, abgeleitet oder gesetzt.
    #[must_use]
    pub fn config_home(&self) -> PathBuf {
        self.config_home
            .clone()
            .unwrap_or_else(|| self.home.join(".config"))
    }

    /// Setzt, was die Sandbox vom Dateibaum sieht
    /// ([`SandboxView::of_profile`]).
    #[must_use]
    pub fn with_sandbox_view(mut self, view: SandboxView) -> Self {
        self.sandbox_view = view;
        self
    }

    /// Setzt den Suchpfad, der in der Sandbox gilt (`[env].PATH` des Profils).
    #[must_use]
    pub fn with_sandbox_path(mut self, path: Option<OsString>) -> Self {
        self.sandbox_path = path;
        self
    }

    /// Setzt das Arbeitsverzeichnis, das die Sandbox wirklich hat
    /// (`[mounts].work.dst`, Vorgabe [`WORK_DIR_SANDBOX`]).
    ///
    /// Der Launcher setzt `--chdir` auf diesen Pfad; ein relativer Eintrag im
    /// Suchpfad der Sandbox zeigt dorthin. Ein leerer oder relativer Wert wird
    /// abgelehnt: Ein Arbeitsverzeichnis ohne Wurzel gäbe es drinnen nicht.
    #[must_use]
    pub fn with_work_dir_sandbox(mut self, dst: PathBuf) -> Self {
        if dst.is_absolute() {
            self.work_dir_sandbox = dst;
        }
        self
    }

    /// Der Suchpfad der Sandbox, wie er wirklich gilt, ohne jede Erklärung.
    ///
    /// Für alles, was jemand kopiert und einträgt: In einem
    /// [`humanitl_core::FixAction`] stünde sonst der erklärende Zusatz aus
    /// [`AgentContext::sandbox_path_display`] mitten in der Konfiguration des
    /// Nutzers.
    #[must_use]
    pub fn sandbox_path_value(&self) -> String {
        self.sandbox_path.as_ref().map_or_else(
            || DEFAULT_SANDBOX_PATH.to_owned(),
            |path| path.to_string_lossy().into_owned(),
        )
    }

    /// Der Suchpfad der Sandbox als Text, für Befunde.
    ///
    /// `unknown`, wenn der Aufrufer ihn nicht hereingereicht hat: Ein Befund
    /// nennt, was er weiß, und behauptet keinen leeren Pfad.
    #[must_use]
    pub fn sandbox_path_display(&self) -> String {
        self.sandbox_path.as_ref().map_or_else(
            || format!("{DEFAULT_SANDBOX_PATH} (no PATH set, the C library falls back to this)"),
            |path| path.to_string_lossy().into_owned(),
        )
    }

    /// Sucht ein nacktes Kommando im Suchpfad der Sandbox und gibt den Pfad
    /// zurück, unter dem die Datei auf dem **Host** liegt.
    ///
    /// Die Kurzform von [`AgentContext::look_up_in_sandbox_path`] für den
    /// Fall, dass nur der startbare Treffer zählt; `None` heißt „nicht
    /// startbar", gleich aus welchem der drei Gründe. Die Vorprüfung selbst
    /// nimmt die lange Form, weil sie die Gründe auseinanderhalten muss.
    #[must_use]
    pub fn resolve_in_sandbox_path(&self, command: &OsStr) -> Option<PathBuf> {
        match self.look_up_in_sandbox_path(command) {
            SandboxLookup::Startable(path) => Some(path),
            SandboxLookup::NotExecutable(_) | SandboxLookup::Missing | SandboxLookup::Unknown => {
                None
            }
        }
    }

    /// Schlägt ein Kommando so nach, wie die Sandbox es nachschlägt.
    ///
    /// Drei Arten von Einträgen, am 2026-09-13 an einer echten Sandbox
    /// gemessen (`bwrap … --chdir /work`, `execvp` im Shim):
    ///
    /// - Ein absoluter Eintrag ist ein Pfad **der Sandbox** und wird über
    ///   [`AgentContext::search_view`] aufgelöst: Er zählt, wenn eine
    ///   Einhängung ihn deckt oder ein Verweis des Profils dorthin führt.
    ///   Gemessen: mit `PATH=/bin` und dem Verweis `usr/bin /bin` des Profils
    ///   startete `/bin/env` in der Sandbox.
    /// - Ein relativer Eintrag wird beim `exec` gegen das Arbeitsverzeichnis
    ///   der Sandbox aufgelöst ([`AgentContext::work_dir_sandbox`], `--chdir`).
    ///   Gemessen: `PATH=bin` startete `/work/bin/opencode`.
    /// - Ein leerer Eintrag ist nach POSIX das Arbeitsverzeichnis. Gemessen:
    ///   `PATH=:/usr/bin` startete `/work/opencode`.
    ///
    /// Ein Kommando **mit** Trennzeichen wird nicht im Suchpfad gesucht,
    /// sondern relativ zum Arbeitsverzeichnis (`agent.command =
    /// ["./bin/opencode"]` startet drinnen `/work/bin/opencode`); ein
    /// absolutes gar nicht, denn dessen Pfad gilt drinnen wie draußen, und
    /// darüber entscheidet [`AgentContext::reaches_program`].
    ///
    /// Die Reihenfolge der Ergebnisse ist Absicht: Ein startbarer Treffer
    /// gewinnt, dann zählt Unentscheidbares, dann „da, aber nicht ausführbar",
    /// zuletzt „nicht da". Wer über einem unlesbaren Eintrag einen Befund
    /// erhöbe, behauptete etwas über ein Verzeichnis, in das er nicht sehen
    /// konnte.
    #[must_use]
    pub fn look_up_in_sandbox_path(&self, command: &OsStr) -> SandboxLookup {
        let named = Path::new(command);
        if named.is_absolute() {
            return SandboxLookup::Missing;
        }
        let view = self.search_view();
        if named.components().count() > 1 {
            return view.look_up(&self.work_dir_sandbox.join(named));
        }
        // Ohne `[env].PATH` im Profil hat die Sandbox keinen Suchpfad, und
        // `execvp` nimmt die Vorgabe der C-Bibliothek. Am 2026-09-13 gemessen:
        // `bwrap … --clearenv -- env echo` läuft, und `getconf PATH` drinnen
        // sagt `/bin:/usr/bin`.
        let path = self
            .sandbox_path
            .clone()
            .unwrap_or_else(|| OsString::from(DEFAULT_SANDBOX_PATH));
        let mut unknown = false;
        let mut dead: Option<PathBuf> = None;
        for entry in std::env::split_paths(&path) {
            match view.look_up(&self.entry_in_sandbox(&entry).join(command)) {
                SandboxLookup::Startable(found) => return SandboxLookup::Startable(found),
                SandboxLookup::Unknown => unknown = true,
                SandboxLookup::NotExecutable(found) => dead = dead.or(Some(found)),
                SandboxLookup::Missing => {}
            }
        }
        if unknown {
            return SandboxLookup::Unknown;
        }
        dead.map_or(SandboxLookup::Missing, SandboxLookup::NotExecutable)
    }

    /// Der Eintrag des Suchpfads als Pfad in der Sandbox.
    ///
    /// Leer und relativ zeigen auf das Arbeitsverzeichnis, absolut auf sich
    /// selbst.
    fn entry_in_sandbox(&self, entry: &Path) -> PathBuf {
        if entry.as_os_str().is_empty() {
            self.work_dir_sandbox.clone()
        } else if entry.is_absolute() {
            entry.to_path_buf()
        } else {
            self.work_dir_sandbox.join(entry)
        }
    }

    /// Die Sicht für die Suche: die des Profils und zusätzlich der
    /// Projektbaum an seinem Ort in der Sandbox.
    ///
    /// Der Projektbaum steht nicht in [`AgentContext::sandbox_view`], weil er
    /// drinnen einen anderen Namen trägt (`/work`); jene Sicht beantwortet die
    /// Frage, ob ein Pfad des Hosts drinnen derselbe ist.
    #[must_use]
    pub fn search_view(&self) -> SandboxView {
        let mut view = self.sandbox_view.clone().with_mount(Mount::new(
            self.work_dir_host.clone(),
            self.work_dir_sandbox.clone(),
        ));
        view.writable.push(self.work_dir_host.clone());
        view
    }

    /// Wahr, wenn die Sandbox dieses Programm unter demselben Pfad erreicht.
    ///
    /// Entschieden wird Schritt für Schritt, wie in der Sandbox selbst
    /// ([`SandboxView::resolve`]), nicht am kanonischen Pfad des Hosts: Eine
    /// Kette von Verweisen, deren Zwischenschritt die Einhängungen verlässt,
    /// landet auf dem Host wieder drinnen und drinnen im Nichts. Am 2026-09-13
    /// gemessen: `readlink -f` endet unter der Einhängung, `exec` in der
    /// Sandbox endet mit 127.
    ///
    /// Unentscheidbares zählt als erreichbar; ein Befund braucht einen Beleg.
    #[must_use]
    pub fn reaches_program(&self, host: &Path) -> bool {
        self.sandbox_view.reaches(host)
    }
}

/// Eine Datei, die der Daemon vor dem `exec` in die Sandbox schreibt.
///
/// Der Inhalt steht im Speicher und kommt über einen Deskriptor in die Sandbox
/// (`bwrap --file FD DST`), nie über einen Pfad auf dem Host. Damit liegt die
/// Datei auf einer tmpfs, überlebt die Sitzung nicht und lässt sich vom Agenten
/// nicht durch einen Symlink umlenken.
///
/// Die `Debug`-Form nennt nur die Länge des Inhalts: Eine Datei kann den
/// Zugangsschlüssel des Modells tragen ([`SandboxFile::secret`]), und ein
/// `{plan:?}` in einem Log darf ihn nicht zeigen.
#[derive(Clone, PartialEq, Eq)]
pub struct SandboxFile {
    /// Der Ort in der Sandbox, immer absolut.
    pub dst: PathBuf,
    /// Der Inhalt.
    pub content: Vec<u8>,
    /// Die Rechte, üblicherweise [`MODE_READ_ONLY`].
    pub mode: u32,
    /// Ob der Inhalt ein Geheimnis ist (HUM-140). Eine solche Datei zeigt
    /// keine Oberfläche mit Inhalt, und ein Test findet sie daran.
    pub secret: bool,
    /// Whether the content is text whose sandbox paths a backend without a
    /// mount table maps to their real places (macOS). False for a key, whose
    /// bytes must stay as they are.
    pub text: bool,
}

impl Drop for SandboxFile {
    /// Der Inhalt einer Datei mit Geheimnis wird beim Fallenlassen
    /// überschrieben (HUM-140, Review).
    fn drop(&mut self) {
        if self.secret {
            zeroize::Zeroize::zeroize(&mut self.content);
        }
    }
}

impl std::fmt::Debug for SandboxFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SandboxFile")
            .field("dst", &self.dst)
            .field("content", &format_args!("<{} bytes>", self.content.len()))
            .field("mode", &format_args!("{:o}", self.mode))
            .field("secret", &self.secret)
            .field("text", &self.text)
            .finish()
    }
}

impl SandboxFile {
    /// Eine Datei, die der Agent nur lesen darf.
    #[must_use]
    pub fn read_only(dst: impl Into<PathBuf>, content: impl Into<Vec<u8>>) -> Self {
        Self {
            dst: dst.into(),
            content: content.into(),
            mode: MODE_READ_ONLY,
            secret: false,
            text: true,
        }
    }

    /// A read-only text file that carries what the person wrote and may
    /// therefore hold a secret (GitHub #303): treated like
    /// [`SandboxFile::secret`] everywhere, its paths mapped like those of
    /// [`SandboxFile::read_only`].
    #[must_use]
    pub fn private_text(dst: impl Into<PathBuf>, content: impl Into<Vec<u8>>) -> Self {
        let mut file = Self::read_only(dst, content);
        file.secret = true;
        file
    }

    /// Eine nur lesbare Datei mit einem Geheimnis.
    ///
    /// Sie kommt wie jede Adapter-Datei aus einem memfd, nie aus einem Pfad
    /// des Hosts. Wer in der Sandbox lebt, ist der Agent, und der braucht den
    /// Schlüssel; was die Markierung schützt, ist alles außerhalb: die
    /// `Debug`-Form, die Momentaufnahme und die Kommandozeile.
    #[must_use]
    pub fn secret(dst: impl Into<PathBuf>, content: impl Into<Vec<u8>>) -> Self {
        Self {
            dst: dst.into(),
            content: content.into(),
            mode: MODE_READ_ONLY,
            secret: true,
            text: false,
        }
    }

    /// Wahr, wenn die Datei außerhalb des Projektverzeichnisses liegt.
    ///
    /// Die zweite Zusage dieses Moduls. Ein Adapter, der nach `/work` schriebe,
    /// änderte ein Repository, das ihm nicht gehört, und der Agent könnte seine
    /// eigene Konfiguration mit einem Commit überschreiben.
    ///
    /// Verglichen wird der normalisierte Pfad: `/etc/../work/x` liegt unter
    /// `/work`, auch wenn es nicht danach aussieht.
    #[must_use]
    pub fn is_outside_work(&self, work_dir_sandbox: &Path) -> bool {
        let dst = crate::profile::normalize(&self.dst);
        dst.is_absolute() && !dst.starts_with(crate::profile::normalize(work_dir_sandbox))
    }

    /// Wahr, wenn die Datei ein Ziel überdeckt, das die Sandbox selbst setzt.
    ///
    /// Die Adapter-Dateien stehen in der Argumentliste nach dem Proxy-Socket,
    /// der CA und dem Shim; eine Datei mit demselben Ziel verdeckte sie. Heute
    /// kann das nicht vorkommen, weil es einen eingebauten Adapter mit
    /// Konstanten gibt — genau deshalb ist es billig, den Weg jetzt zu
    /// schließen, statt ihn dem zweiten Adapter zu überlassen.
    #[must_use]
    pub fn overlays_a_sandbox_path(&self) -> bool {
        let dst = crate::profile::normalize(&self.dst);
        RESERVED_FILE_TARGETS
            .iter()
            .any(|reserved| dst == crate::profile::normalize(Path::new(reserved)))
            || RESERVED_FILE_TREES
                .iter()
                .any(|tree| dst.starts_with(crate::profile::normalize(Path::new(tree))))
    }
}

/// Die Umgebungsvariable mit dem zweiten Port der Sitzung unter macOS
/// (HUM-365): dem einzigen, auf dem ein Agent selbst lauschen darf.
pub const ENV_AGENT_PORT: &str = "HUMANITL_AGENT_PORT";

/// Der Port, über den ein Agent in Humanitl hineinwächst.
///
/// Ein Adapter ist zustandslos: jede Methode bekommt den [`AgentContext`] und
/// gibt einen Wert zurück. Was er tut, ist damit für einen Test vollständig
/// beobachtbar, ohne dass eine Sandbox startet.
pub trait AgentAdapter: Send + Sync {
    /// Die Beschreibung des Agenten als Daten (GitHub #197): Kennung, Name,
    /// Programm, Installation, Dokumentation, sichtbare Variablen und das
    /// Rezept des Depots. Die eine Stelle, an der ein Agent beschrieben ist;
    /// die Methoden unten, die nur Daten liefern, lesen sie und werden nicht
    /// überschrieben.
    fn descriptor(&self) -> &'static AgentDescriptor;

    /// Die Kennung, unter der der Adapter in `agent.adapter` steht.
    fn id(&self) -> &'static str {
        self.descriptor().id()
    }

    /// Das Kommando, das der Shim nach seccomp startet.
    ///
    /// Bei gesetztem [`AgentContext::agent_command_override`] genau dieses.
    fn command(&self, ctx: &AgentContext) -> Vec<OsString>;

    /// Das Kommando, nachdem sein Programm gebunden ist, für eine Sandbox auf
    /// geteiltem Loopback (HUM-365). Fast jeder Adapter lässt es, wie es ist.
    fn on_shared_loopback(&self, command: Vec<OsString>) -> Vec<OsString> {
        command
    }

    /// Words the daemon puts in front of the agent's final command, after its
    /// program is bound (HUM-514): a shell inside the sandbox that moves a
    /// secret from a sandbox file into the agent's environment and `exec`s
    /// the agent, for an agent that reads its key only from the environment.
    /// The shape is `[/bin/sh, -c, script, name]`, the one
    /// [`shown_program`] sees through. Empty for almost every adapter.
    ///
    /// The words never carry the secret itself: `bwrap` carries its
    /// arguments and its `--setenv` values on its own command line, which
    /// every process of the same user reads in `/proc/<pid>/cmdline`.
    fn launcher(&self, _ctx: &AgentContext) -> Vec<OsString> {
        Vec::new()
    }

    /// Die Umgebungsvariablen des Agenten, zusätzlich zum Env-Kit, das der
    /// Launcher setzt (`humanitl_proxy::ca::ENV_KIT`, HUM-014).
    fn env(&self, ctx: &AgentContext) -> Vec<(String, String)>;

    /// Die Dateien, die vor dem `exec` in der Sandbox liegen müssen.
    ///
    /// # Errors
    ///
    /// Ein [`Diagnostic`], wenn eine mitgelieferte Vorlage nicht die erwartete
    /// Form hat (`AGENT_003`). Das ist ein Fehler im Build, keine
    /// Nutzereingabe: die Vorlagen liegen unter `agents/` und sind
    /// einkompiliert.
    fn files(&self, ctx: &AgentContext) -> Result<Vec<SandboxFile>, Diagnostic>;

    /// The variable whose directory [`AgentAdapter::files`] lays the managed
    /// configuration under, for an adapter that does so (GitHub #303). When
    /// it is the one the recipe points at the session's copy
    /// ([`depot::DepotRecipe::config_env`]), the files go there with it.
    /// `None`, the default: the managed files lie elsewhere and never move.
    fn managed_dir_env(&self) -> Option<&'static str> {
        None
    }

    /// The files at the top of that directory which
    /// [`AgentAdapter::files`] combines with what the person stored in the
    /// isolated installation; it finds them through
    /// [`AgentContext::stored`]. Empty for almost every adapter.
    fn stored_files(&self, _ctx: &AgentContext) -> &'static [&'static str] {
        &[]
    }

    /// Der mitgelieferte Regelsatz des Adapters, im Format von `rules.yaml`.
    ///
    /// Der Adapter liefert den Text, nicht die fertigen [`Rule`]-Werte:
    /// `humanitl-sandbox` darf laut `tools/deps-allow.toml` nicht von
    /// `humanitl-rules` abhängen, und ein zweiter YAML-Leser für Regeln wäre
    /// genau die Doppelung, die `docs/ARCHITECTURE.md` Abschnitt 4 verbietet.
    /// Der Daemon liest den Text mit `humanitl_rules::parse_rules` und stellt
    /// das Ergebnis vor die Regeln des Nutzers.
    fn default_rules(&self) -> &'static str;

    /// Die Passthrough-Regeln für den LLM-Endpunkt des Nutzers (HUM-039),
    /// je Satz von Methoden eine, jede nur auf den Pfaden, auf denen der
    /// Agent genau diese Methoden braucht (HUM-568, [`passthrough`]).
    ///
    /// Leer, wenn `llm.endpoint` nicht gesetzt oder sein Host unlesbar ist:
    /// ohne Endpunkt gibt es nichts durchzulassen, und eine Regel auf einen
    /// erfundenen Host wäre schlimmer als keine.
    fn llm_passthrough(&self, llm: &LlmConfig) -> Vec<Rule>;

    /// The rules for the connection checks the agent does before its sign-in
    /// (GitHub #360, [`connection_check`]), for a session whose inference
    /// goes to the agent's own vendor.
    ///
    /// Only for an agent that ends when such a check is held, measured and
    /// named in the adapter's module comment. Plain bundled rules, never
    /// `passthrough_llm`: a check is no inference, and every rule of the
    /// person goes first. Empty, the default, for every other agent and with
    /// a server of the person's own. [`inference::session_connection_checks`]
    /// takes them out under `llm.cloud = "block"`.
    fn connection_checks(&self, _llm: &LlmConfig) -> Vec<Rule> {
        Vec::new()
    }

    /// Der Endpunkt, an den der Agent seine Inferenz schickt (HUM-516).
    ///
    /// Daraus folgt der Hinweis auf Cloud-Inferenz ([`cloud::cloud_inference`]).
    /// Die Vorgabe ist `llm.endpoint`, der Endpunkt, den `OpenCode` und pi
    /// bekommen. Ein Adapter, dessen Agent ohne `llm.endpoint` einen eigenen
    /// Anbieter anspricht, etwa Claude Code `api.anthropic.com`, nennt hier
    /// diesen. `None` heißt: kein Endpunkt, also kein Hinweis.
    fn inference_endpoint(&self, llm: &LlmConfig) -> Option<url::Url> {
        llm.endpoint.clone()
    }

    /// Whether the agent reaches a model only through the model server
    /// Humanitl sets, `llm.endpoint` (GitHub #112).
    ///
    /// True for an adapter that writes `llm.endpoint` into the agent's
    /// provider configuration and has no other route (`OpenCode`, pi). With
    /// `agents.<id>.inference = "model-server"` and no endpoint, such an
    /// agent does not start (`LLM_012`, [`inference::finding`]) instead of
    /// starting against nothing. False, the default, for an adapter whose
    /// agent has a vendor of its own without `llm.endpoint` (Claude Code,
    /// Codex, `agy`; see [`AgentAdapter::inference_endpoint`]).
    fn uses_model_server(&self) -> bool {
        false
    }

    /// The agent's own providers, for `agents.<id>.inference = "own"`
    /// (GitHub #112).
    ///
    /// **What a new adapter declares here.** Exactly the provider endpoints
    /// the agent's own client calls for inference, measured or sourced and
    /// named in the adapter's module comment: one host, scheme and port, and
    /// per set of methods the exact paths ([`inference::OwnInference`]). From that one
    /// declaration [`inference::session_passthrough`] builds the passthrough,
    /// [`inference::session_endpoint`] the cloud notice (`LLM_010`) and its
    /// confirmation (`LLM_011`), and [`inference::finding`] offers the mode
    /// in the fix of `LLM_012`. The adapter itself only leaves out what it
    /// would otherwise force on the agent (provider, model, catalog) when
    /// [`AgentContext::model_server`] is `None`.
    ///
    /// `None`, the default, means the adapter has no such mode: a start with
    /// `own` is refused with `LLM_013`, never moved to the model server or
    /// to a passthrough of a whole host.
    fn own_inference(&self) -> Option<inference::OwnInference> {
        None
    }

    /// The header, in lower case, in which the agent sends its key to
    /// [`AgentAdapter::inference_endpoint`] (HUM-514). There and only there
    /// the key is no finding (`SecretMasks::expected_in`); in any other
    /// header or at any other target it stays one. `authorization` for a
    /// bearer token, the default; Claude Code with `ANTHROPIC_API_KEY` says
    /// `x-api-key`.
    fn key_header(&self, _llm: &LlmConfig) -> &'static str {
        "authorization"
    }

    /// The token of the agent's sign-in, if its recipe ends the login in one
    /// the background service keeps (GitHub #191, [`depot::TokenSignIn`]).
    /// Data of the descriptor, not overridden.
    fn sign_in_form(&self) -> Option<depot::TokenSignIn> {
        self.descriptor()
            .known
            .recipe
            .and_then(|recipe| recipe.login_run)
            .and_then(|login| login.token)
    }

    /// Whether a session gets the stored sign-in token (GitHub #191), the one
    /// rule of which credential a session gets: `llm` is the configuration
    /// of the session after its own key was applied
    /// (`humanitl_config::apply_own_key`), `key` what it gets of an access
    /// key. A gateway (`llm.endpoint`) or a stored key wins when the person
    /// chose it; only without either the token. False, the default, for an
    /// adapter without [`AgentAdapter::sign_in_form`].
    fn takes_sign_in(&self, _llm: &LlmConfig, _key: &AgentKey) -> bool {
        false
    }

    /// Vorprüfung auf dem Host, vor dem Start. Leer heißt: nichts gefunden.
    ///
    /// Fasst das Netz nicht an. Ein Befund mit
    /// [`humanitl_core::Severity::Blocking`] verhindert den Start.
    fn preflight(&self, ctx: &AgentContext) -> Vec<Diagnostic>;

    /// Das Programm, das dieser Adapter begleitet, ohne Pfad.
    ///
    /// Daran wird entschieden, ob ein genanntes Kommando der Agent dieses
    /// Adapters ist ([`AgentAdapter::is_agent_command`]).
    fn program(&self) -> &'static str {
        self.descriptor().program()
    }

    /// The command that installs the program where the sandbox finds it.
    ///
    /// It stands in the fix of `AGENT_001` and of `DOCTOR_007`; a suggestion
    /// that installs the program under `$HOME` would end in `AGENT_004`.
    fn install_command(&self) -> &'static str {
        self.descriptor().install_command
    }

    /// The documentation of the agent; stands in `docs` of its findings.
    fn docs_url(&self) -> &'static str {
        self.descriptor().docs_url
    }

    /// Whether the program is one native executable, which the daemon can
    /// bind into the sandbox from a per-user directory (HUM-278).
    ///
    /// False for a script such as pi, a Node entry point that needs its
    /// `node_modules` (HUM-274): pointing `agent.command` at it does not help,
    /// so `AGENT_001` and `DOCTOR_007` offer the installer instead.
    fn is_native_program(&self) -> bool {
        self.descriptor().native_program
    }

    /// Wahr, wenn dieses Kommando der Agent dieses Adapters ist.
    ///
    /// Ein leeres Kommando ist er immer: Dann setzt der Adapter es selbst.
    /// Sonst entscheidet der Dateiname, nicht der Pfad -- `opencode`,
    /// `/usr/local/bin/opencode` und `./opencode` sind derselbe Agent, und wer
    /// `bash` startet, ist keiner.
    ///
    /// **Warum am Kommando und nicht daran, ob eines genannt wurde.** Bis zum
    /// 2026-09-07 trug der Adapter nur bei, wenn niemand ein Kommando nannte;
    /// `humanitl run -- opencode` -- die Zeile, die ein Mensch schreibt --
    /// startete den Agenten damit ohne seine Konfiguration: ohne den Anbieter
    /// für die Durchreiche, ohne den mitgelieferten Modellkatalog, ohne die
    /// abgeschaltete Sitzungsfreigabe (HUM-135).
    fn is_agent_command(&self, command: &[std::ffi::OsString]) -> bool {
        let Some(first) = command.first() else {
            return true;
        };
        std::path::Path::new(first)
            .file_name()
            .is_some_and(|name| name == self.program())
    }

    /// Wahr, wenn der Agent ein Vollbild-TUI ist.
    ///
    /// `humanitl run --ask terminal` verweigert dann den Dienst mit `CLI_002`
    /// und schlägt `--ask ui` oder `--ask none` vor: in einem Vollbild-TUI wäre
    /// die Frage nach einer Entscheidung nicht zu sehen
    /// (`backlog/CONVENTIONS.md` 4.10, HUM-067).
    fn is_fullscreen_tui(&self) -> bool {
        self.descriptor().fullscreen_tui
    }

    /// What this agent declares for running from the depot (ADR-0023,
    /// HUM-518): the program's name in a version directory, the variable of
    /// its configuration directory, the switch against self-update. `None`
    /// knows only the source `host`; `depot` is then `AGENT_015`.
    ///
    /// The declarations live as data in the adapter's
    /// [`AgentAdapter::descriptor`]; an adapter overrides this only for what
    /// cannot be data.
    fn depot_recipe(&self) -> Option<depot::DepotRecipe> {
        self.descriptor().recipe()
    }
}

/// `agent.command` mit genau dem einen Programm `program` als
/// `ChangeSetting`, so geschrieben, wie `humanitl config set` eine Liste
/// liest: als JSON (HUM-507).
///
/// `serde_json` setzt Anführungszeichen und Rückstriche im Namen so, dass
/// die Liste lesbar bleibt; was `config set` trotzdem ablehnte, wird kein
/// Vorschlag.
#[must_use]
pub(crate) fn command_fix(program: &str) -> Option<humanitl_core::FixAction> {
    let list = serde_json::to_string(&[program]).ok()?;
    humanitl_config::value::change_setting("agent.command", list)
}

/// Wahr, wenn dieses Kommando der Agent dieser Konfiguration ist.
///
/// Eine Stelle für beide Seiten: Der Daemon entscheidet damit, ob der Adapter
/// beiträgt, und `humanitl sandbox argv` zeigt dasselbe. Standen die beiden
/// auseinander, zeigte die Vorschau eine Umgebung, die der Start nicht baut
/// (HUM-135).
///
/// Zwei Namen zählen: der des Adapters (`opencode`) und der aus
/// `agent.command`, denn wer sein Programm dort benennt, startet mit
/// `humanitl run` genau dieses.
#[must_use]
pub fn command_is_the_agent(config: &humanitl_config::Config, command: &[OsString]) -> bool {
    if AdapterRegistry::builtin()
        .get(&config.agent.adapter)
        .is_some_and(|adapter| adapter.is_agent_command(command))
    {
        return true;
    }
    let Some(own) = config
        .agent
        .command
        .as_ref()
        .and_then(|parts| parts.first())
    else {
        return false;
    };
    let Some(named) = command.first() else {
        return false;
    };
    std::path::Path::new(named).file_name() == std::path::Path::new(own).file_name()
}

/// The scripts of an adapter's shell in front of the agent, from the
/// descriptors of the built-in adapters ([`AgentDescriptor::launch_scripts`]):
/// a start on a shared loopback (HUM-365) or a key launcher (HUM-514).
/// [`shown_program`] sees through exactly these.
fn launch_scripts() -> &'static [&'static str] {
    static SCRIPTS: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(|| {
        AdapterRegistry::builtin()
            .descriptors()
            .flat_map(|descriptor| descriptor.launch_scripts.iter().copied())
            .collect()
    });
    &SCRIPTS
}

/// The program of a command, also when an adapter's shell stands in front
/// of it (`[/bin/sh, -c, script, name, program, ...]`, see
/// [`AgentAdapter::launcher`]); for the sessions list and the status.
#[must_use]
pub fn shown_program(command: &[OsString]) -> Option<&OsString> {
    match command {
        [_, _, script, _, program, ..] if launch_scripts().iter().any(|known| script == *known) => {
            Some(program)
        }
        _ => command.first(),
    }
}

/// Die eingebauten Adapter.
///
/// Eine Liste statt einer Map: es sind wenige, die Reihenfolge ist die der
/// Anzeige, und `agent.adapter` wird einmal pro Sitzung aufgelöst.
///
/// [`AdapterRegistry::builtin`] ist die einzige Liste der Agenten (GitHub
/// #197). Jede andere Aufzählung wird aus den Beschreibungen der Adapter
/// abgeleitet ([`AdapterRegistry::descriptors`]); ein neuer Agent bringt sein
/// Modul, eine Zeile in [`AdapterRegistry::builtin`] und eine Zeile in der
/// Tabelle der Kennungen von `humanitl-core` mit, sonst nichts.
pub struct AdapterRegistry {
    adapters: Vec<Box<dyn AgentAdapter>>,
}

impl AdapterRegistry {
    /// Die Adapter, die mit Humanitl ausgeliefert werden.
    #[must_use]
    pub fn builtin() -> Self {
        Self {
            adapters: vec![
                Box::new(OpenCodeAdapter::new()),
                Box::new(PiAdapter::new()),
                Box::new(ClaudeCodeAdapter::new()),
                Box::new(CodexAdapter::new()),
                Box::new(AntigravityAdapter::new()),
            ],
        }
    }

    /// Eine Registry aus vorgegebenen Adaptern; für Tests.
    #[must_use]
    pub fn from_adapters(adapters: Vec<Box<dyn AgentAdapter>>) -> Self {
        Self { adapters }
    }

    /// Der Adapter zu einer Kennung.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&dyn AgentAdapter> {
        self.adapters
            .iter()
            .find(|adapter| adapter.id() == id)
            .map(AsRef::as_ref)
    }

    /// Die Kennungen aller Adapter, in der Reihenfolge der Liste.
    #[must_use]
    pub fn ids(&self) -> Vec<&'static str> {
        self.adapters.iter().map(|adapter| adapter.id()).collect()
    }

    /// Die Beschreibungen aller Adapter, in der Reihenfolge der Liste.
    pub fn descriptors(&self) -> impl Iterator<Item = &'static AgentDescriptor> + '_ {
        self.adapters.iter().map(|adapter| adapter.descriptor())
    }

    /// Der erste Adapter der Liste: der, den ein Vorschlag nennt, wenn
    /// sonst keiner gewählt ist.
    #[must_use]
    pub fn first(&self) -> Option<&dyn AgentAdapter> {
        self.adapters.first().map(AsRef::as_ref)
    }

    /// Wahr, wenn die Registry keinen Adapter kennt.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.adapters.is_empty()
    }

    /// Die Anzahl der Adapter.
    #[must_use]
    pub fn len(&self) -> usize {
        self.adapters.len()
    }
}

impl Default for AdapterRegistry {
    /// Wie [`AdapterRegistry::builtin`].
    fn default() -> Self {
        Self::builtin()
    }
}

impl core::fmt::Debug for AdapterRegistry {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AdapterRegistry")
            .field("ids", &self.ids())
            .finish()
    }
}

/// Prüft die zweite Zusage dieses Moduls für eine Liste von Dateien.
///
/// Gibt die Ziele zurück, die im Projektverzeichnis lägen. Eine leere Liste ist
/// der Normalfall; alles andere ist ein Fehler im Adapter, kein Zustand der
/// Sitzung, und wird im Test aufgedeckt statt zur Laufzeit stillschweigend
/// geschrieben.
#[must_use]
pub fn files_inside_work<'a>(files: &'a [SandboxFile], work_dir_sandbox: &Path) -> Vec<&'a Path> {
    files
        .iter()
        .filter(|file| !file.is_outside_work(work_dir_sandbox))
        .map(|file| file.dst.as_path())
        .collect()
}

/// Die Ziele, die ein Adapter nicht belegen darf.
///
/// Siehe [`SandboxFile::overlays_a_sandbox_path`]. Eine leere Liste ist der
/// Normalfall; alles andere ist ein Fehler im Adapter.
#[must_use]
pub fn files_on_reserved_targets(files: &[SandboxFile]) -> Vec<&Path> {
    files
        .iter()
        .filter(|file| file.overlays_a_sandbox_path())
        .map(|file| file.dst.as_path())
        .collect()
}

/// Sucht ein Kommando im Suchpfad des Hosts.
///
/// Ein Name ohne `/` wird in den Einträgen von `path` gesucht, ein Name mit `/`
/// unverändert geprüft. Zurück kommt der erste Treffer, der eine Datei ist.
/// Ohne `path` wird nur der Fall mit `/` beantwortet: diese Crate liest die
/// Prozessumgebung nicht.
#[must_use]
pub fn find_in_path(command: &OsStr, path: Option<&OsStr>) -> Option<PathBuf> {
    let candidate = Path::new(command);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }

    let path = path?;
    std::env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(candidate))
        .find(|full| full.is_file())
}

/// Wahr, wenn dieser Pfad auf eine Datei zeigt, die dieser Prozess starten
/// kann.
///
/// Gefragt wird mit `access(EXEC_OK)` und nicht am Modus: `mode & 0o111` hieße
/// „irgendwer darf", und eine Datei, die nur das Bit für andere trägt, ließe
/// sich von diesem Nutzer nicht starten. Dieselbe Prüfung wie in
/// `BwrapBackend::find_program` und im Doctor. Ein Verzeichnis zählt nicht:
/// `exec` braucht eine Datei, und ein Verzeichnis trägt das Bit fast immer.
#[must_use]
pub fn is_executable_file(path: &Path) -> bool {
    path.is_file() && rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
}

/// Der Suchpfad, den die C-Bibliothek nimmt, wenn keiner gesetzt ist.
///
/// `confstr(_CS_PATH)`; am 2026-09-13 in der Sandbox gemessen (`getconf PATH`
/// nach `--clearenv`). Ein Profil ohne `[env].PATH` ist gültig, und `execvp`
/// sucht dann trotzdem — über den Verweis `/bin` des Profils in die
/// Einhängung `/usr` hinein.
pub const DEFAULT_SANDBOX_PATH: &str = "/bin:/usr/bin";

/// Wo die Sandbox dieses Systems ein Skript samt Paket findet, für die Befunde.
pub const SCRIPT_PLACE: &str = if cfg!(target_os = "macos") {
    "can only read outside /Users and /Volumes, such as under /opt/homebrew or /usr/local"
} else {
    "only finds under one of its mounts, such as /usr/local"
};

/// Der Suchpfad, unter dem das `exec` auf diesem System läuft, aus dem
/// eingestellten (`sandbox.env.PATH` vor `[env].PATH`).
///
/// Unter Linux ist es der eingestellte. Unter macOS hängt der Plan die
/// Suchpfade des Systems an ([`crate::seatbelt::session_search_path`]), und die
/// Vorprüfung beantwortet sonst die falsche Frage (HUM-139, HUM-377).
#[must_use]
pub fn effective_sandbox_path(configured: Option<&str>) -> Option<String> {
    if cfg!(target_os = "macos") {
        Some(crate::seatbelt::session_search_path(configured))
    } else {
        configured.map(str::to_owned)
    }
}

/// Wie viele Verweise eine Auflösung folgen darf, bevor sie aufgibt.
///
/// Derselbe Deckel wie `ELOOP` im Kern (40).
const MAX_SYMLINK_HOPS: usize = 40;

/// Ein Baum des Hosts an seinem Ort in der Sandbox.
///
/// Quelle und Ziel sind bei den Nur-Lese-Einhängungen derselbe Pfad; beim
/// Projektbaum nicht: Er liegt auf dem Host irgendwo und in der Sandbox unter
/// `/work`. Die Unterscheidung ist keine Feinheit, sondern der Unterschied
/// zwischen zwei Verweisen, die gleich aussehen: `bin/opencode` auf
/// `/work/tools/opencode` startet in der Sandbox, `bin/opencode` auf
/// `/home/u/proj/tools/opencode` nicht, weil es `/home/u/proj` drinnen nicht
/// gibt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    /// Der Baum auf dem Host.
    pub src: PathBuf,
    /// Sein Ort in der Sandbox.
    pub dst: PathBuf,
}

impl Mount {
    /// Eine Einhängung, die auf dem Host und in der Sandbox denselben Pfad hat.
    #[must_use]
    pub fn same_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        Self {
            src: path.clone(),
            dst: path,
        }
    }

    /// Eine Einhängung mit eigenem Ziel.
    #[must_use]
    pub fn new(src: impl Into<PathBuf>, dst: impl Into<PathBuf>) -> Self {
        Self {
            src: src.into(),
            dst: dst.into(),
        }
    }
}

/// Was aus einem Pfad in der Sandbox wird.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// Die Sandbox erreicht ihn; hier liegt er auf dem Host.
    Host(PathBuf),
    /// In der Sandbox gibt es ihn nicht.
    Absent,
    /// Unentscheidbar: Der Host gibt über eine Stelle des Weges keine Auskunft.
    ///
    /// Nicht dasselbe wie [`Reach::Absent`], und deshalb ein eigener Fall: Wer
    /// aus einer unlesbaren Stelle einen blockierenden Befund macht, verbietet
    /// einen Start wegen einer Behauptung, die er nicht belegen kann
    /// (`backlog/CONVENTIONS.md` 4.13).
    Unknown,
}

/// Was das Nachschlagen einer Datei ergeben hat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxLookup {
    /// Es gibt sie in der Sandbox nicht.
    Missing,
    /// Die Sandbox kann sie starten; hier liegt sie auf dem Host.
    Startable(PathBuf),
    /// Sie ist da, und dieser Nutzer darf sie nicht ausführen.
    NotExecutable(PathBuf),
    /// Unentscheidbar; es wird nichts behauptet.
    Unknown,
}

/// Was die Sandbox vom Dateibaum des Hosts sieht.
///
/// Zwei Quellen, beide aus dem Profil: die Bäume, die eingehängt sind
/// (`[mounts].ro`, `[mounts].extra_ro`, dazu der Projektbaum der Sitzung), und
/// die Verweise, die die Sandbox selbst anlegt (`[mounts].symlinks`). Mehr
/// braucht die Frage nicht, die dieser Typ beantwortet: Findet ein `exec` in
/// der Sandbox diesen Pfad, und wo liegt er dann auf dem Host?
///
/// **Gerechnet wird in Pfaden der Sandbox.** Ein Verweis trägt den Text seines
/// Ziels, und den liest der Kern drinnen, nicht draußen; erst nach der
/// Auflösung wird auf den Host abgebildet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxView {
    /// Die Bäume, die in der Sandbox ankommen.
    pub mounts: Vec<Mount>,
    /// Die Verweise des Profils als Paare aus Ort und Ziel, beide in Pfaden
    /// der Sandbox; das Ziel ist relativ zum Elternverzeichnis des Verweises
    /// oder absolut.
    pub symlinks: Vec<(PathBuf, PathBuf)>,
    /// Orte in der Sandbox, die etwas anderes überdeckt: `[mounts].tmpfs` und
    /// die Masken aus `[mounts].masked_files`.
    ///
    /// Sie liegen **über** den Einhängungen. Was der Host darunter hat, ist
    /// drinnen nicht zu sehen: Das ausgelieferte Profil legt ein tmpfs über
    /// `/work/.direnv` und `/work/.git/hooks`, und ein Kommando von dort
    /// scheiterte drinnen mit 127, während der Host es findet (HUM-043,
    /// HUM-139).
    pub covered: Vec<PathBuf>,
    /// Ob die Sicht aus dem Seatbelt-Profil stammt ([`SandboxView::of_seatbelt`]).
    /// Es gibt dann keine Einhängungen, und die Befunde sagen das so.
    pub seatbelt: bool,
    /// Die Bäume des Hosts, in die die Sandbox schreiben darf, soweit bekannt:
    /// `[mounts].extra_rw` und der Projektordner. Ein Programm von dort startet
    /// der Daemon nie selbst ([`node`], GitHub #307).
    pub writable: Vec<PathBuf>,
}

impl SandboxView {
    /// Eine Sicht aus Einhängungen und Verweisen.
    #[must_use]
    pub fn new(mounts: Vec<Mount>, symlinks: Vec<(PathBuf, PathBuf)>) -> Self {
        Self {
            mounts,
            symlinks,
            covered: Vec::new(),
            seatbelt: false,
            writable: Vec::new(),
        }
    }

    /// Eine Sicht, deren Einhängungen auf beiden Seiten denselben Pfad haben.
    #[must_use]
    pub fn same_path(roots: Vec<PathBuf>, symlinks: Vec<(PathBuf, PathBuf)>) -> Self {
        Self::new(roots.into_iter().map(Mount::same_path).collect(), symlinks)
    }

    /// Die Sicht, die dieses Profil beschreibt: seine Nur-Lese-Einhängungen
    /// und seine Verweise.
    ///
    /// Der Projektbaum gehört nicht dazu; er kommt aus der Sitzung und geht
    /// über [`SandboxView::with_mount`] dazu.
    #[must_use]
    pub fn of_profile(profile: &crate::profile::SandboxProfile) -> Self {
        Self::same_path(
            profile
                .mounts
                .ro
                .iter()
                .chain(&profile.mounts.extra_ro)
                // Schreibbar eingehängt ist genauso eingehängt: `extra_rw`
                // kommt als `--bind path path` in die Sandbox und ist dort
                // unter demselben Namen da. Fehlte es hier, verböte die
                // Vorprüfung einen Start, der läuft (HUM-139).
                .chain(&profile.mounts.extra_rw)
                .cloned()
                .collect(),
            profile
                .mounts
                .symlinks
                .iter()
                .map(|link| (link.link.clone(), PathBuf::from(&link.target)))
                .collect(),
        )
        .with_covered(
            profile
                .mounts
                .tmpfs
                .iter()
                .cloned()
                .chain(profile.effective_masked_files())
                .collect(),
        )
    }

    /// Die Sicht, gegen die dieses System urteilt: unter macOS die des
    /// Seatbelt-Profils, sonst die Einhängungen des Profils.
    ///
    /// `work` ist der Projektordner, soweit bekannt: Unter macOS liegt er unter
    /// seinem eigenen Pfad, ein Kommando mit diesem Pfad startet also.
    #[must_use]
    pub fn of_platform(profile: &crate::profile::SandboxProfile, work: Option<&Path>) -> Self {
        let mut view = if cfg!(target_os = "macos") {
            Self::of_seatbelt(profile, work)
        } else {
            Self::of_profile(profile)
        };
        view.writable.clone_from(&profile.mounts.extra_rw);
        view.writable.extend(work.map(Path::to_path_buf));
        view
    }

    /// Die Sicht des Seatbelt-Profils (HUM-377): Es gibt keine Einhängungen,
    /// und lesen darf der Agent alles außer
    /// [`crate::seatbelt::PRIVATE_TREES`]; darin nur den Projektordner und die
    /// zusätzlichen Ordner des Profils, aufgelöst wie im Plan.
    ///
    /// Die Einhängungen des Linux-Profils (`/usr`, `/etc/ssl`) und seine
    /// Verweise (`/bin` auf `usr/bin`) gelten hier nicht. Wer gegen sie urteilt,
    /// hält `/opt/homebrew/bin/opencode` für unerreichbar, obwohl es startet.
    #[must_use]
    pub fn of_seatbelt(profile: &crate::profile::SandboxProfile, work: Option<&Path>) -> Self {
        let private: Vec<PathBuf> = crate::seatbelt::PRIVATE_TREES
            .iter()
            .map(PathBuf::from)
            .collect();
        let work = work.and_then(|work| work.canonicalize().ok());
        let granted = profile
            .mounts
            .extra_ro
            .iter()
            .chain(&profile.mounts.extra_rw)
            .filter_map(|path| path.canonicalize().ok())
            .chain(work.clone())
            .collect();
        // Das Projekt ist unter seinem echten Pfad erlaubt, also gelten seine
        // Masken auch dort und nicht nur unter `/work`: Sonst bestünde ein
        // Skript in `.git/hooks` die Vorprüfung und das Profil verböte es.
        let in_project = work.map_or_else(Vec::new, |work| {
            crate::seatbelt::masks_in_project(profile, &work)
        });
        Self::readable_beside(Path::new("/"), &private, granted).with_covered(
            profile
                .mounts
                .tmpfs
                .iter()
                .cloned()
                .chain(profile.effective_masked_files())
                .filter(|path| path.starts_with(crate::profile::WORK_DST))
                .chain(in_project)
                .collect(),
        )
    }

    /// Alles unter `root` außer `private`, dazu `granted`. Ein Baum, der sich
    /// nicht lesen lässt, ergibt die leere Sicht, und die heißt „unbekannt".
    fn readable_beside(root: &Path, private: &[PathBuf], granted: Vec<PathBuf>) -> Self {
        let mut roots = Vec::new();
        let mut symlinks = Vec::new();
        collect_readable(root, private, &mut roots, &mut symlinks);
        if roots.is_empty() {
            return Self::default();
        }
        roots.extend(granted);
        let mut view = Self::same_path(roots, symlinks);
        view.seatbelt = true;
        view
    }

    /// Dieselbe Sicht mit einer Einhängung mehr.
    #[must_use]
    pub fn with_mount(mut self, mount: Mount) -> Self {
        self.mounts.push(mount);
        self
    }

    /// Dieselbe Sicht mit Orten, die etwas anderes überdeckt.
    #[must_use]
    pub fn with_covered(mut self, covered: Vec<PathBuf>) -> Self {
        self.covered = covered;
        self
    }

    /// Löst einen Pfad **der Sandbox** so auf, wie die Sandbox ihn auflöst.
    ///
    /// Schritt für Schritt, weil nur so die Zwischenschritte geprüft sind und
    /// `..` an der richtigen Stelle wirkt. Der kanonische Pfad des Hosts
    /// beantwortet die Frage nicht: Eine Kette wie `/mnt/opencode` auf
    /// `/außerhalb/link` auf `/mnt/echt` endet für `readlink -f` unter der
    /// Einhängung und in der Sandbox im Nichts. Am 2026-09-13 gemessen: `exec`
    /// endet mit 127.
    ///
    /// Die Fälle je Pfadstück:
    ///
    /// 1. `..` geht einen Schritt zurück — **nach** den Verweisen davor, wie
    ///    im Kern. `/m/link/../real` folgt erst `link`.
    /// 2. Ein Verweis des Profils wird ersetzt.
    /// 3. Ein Stück, das zu einer Einhängung hinführt oder ihr Ziel ist, gilt
    ///    als Verzeichnis: `bwrap` legt es selbst an. Ein Verweis des Hosts an
    ///    dieser Stelle (`/home` auf `/var/home`) zählt nicht.
    /// 4. Unterhalb einer Einhängung entscheidet der Host, auch über seine
    ///    Verweise; ihr Ziel gilt wieder in Pfaden der Sandbox.
    /// 5. Alles andere gibt es in der Sandbox nicht.
    #[must_use]
    pub fn resolve(&self, in_sandbox: &Path) -> Reach {
        if !in_sandbox.is_absolute() {
            return Reach::Absent;
        }
        let mut rest = parts_of(in_sandbox);
        let mut at = PathBuf::from("/");
        let mut hops = 0_usize;
        while let Some(part) = rest.pop() {
            if part == OsStr::new("..") {
                at.pop();
                continue;
            }
            let next = at.join(part);
            if let Some(target) = self.symlink_at(&next) {
                hops += 1;
                if hops > MAX_SYMLINK_HOPS {
                    return Reach::Unknown;
                }
                follow(&mut rest, &mut at, &target);
                continue;
            }
            // Überdeckt: Darunter liegt in der Sandbox ein leeres tmpfs oder
            // eine leere Datei, nicht das, was der Host hier hat.
            if self.is_covered(&next) {
                return Reach::Absent;
            }
            if self.leads_to_a_mount(&next) {
                at = next;
                continue;
            }
            let Some(host) = self.host_of(&next) else {
                return Reach::Absent;
            };
            match std::fs::symlink_metadata(&host) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    hops += 1;
                    if hops > MAX_SYMLINK_HOPS {
                        return Reach::Unknown;
                    }
                    let Ok(target) = std::fs::read_link(&host) else {
                        return Reach::Unknown;
                    };
                    follow(&mut rest, &mut at, &target);
                }
                Ok(_) => at = next,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Reach::Absent;
                }
                // Keine Auskunft, keine Behauptung: Eine Einhängung, in die
                // dieser Prozess nicht hineinsehen darf, ist kein Beleg dafür,
                // dass der Agent fehlt.
                Err(_) => return Reach::Unknown,
            }
        }
        self.host_of(&at).map_or(Reach::Absent, Reach::Host)
    }

    /// Schlägt eine Datei nach und unterscheidet „nicht da", „da, aber nicht
    /// ausführbar" und „unentscheidbar".
    #[must_use]
    pub fn look_up(&self, in_sandbox: &Path) -> SandboxLookup {
        match self.resolve(in_sandbox) {
            Reach::Absent => SandboxLookup::Missing,
            Reach::Unknown => SandboxLookup::Unknown,
            Reach::Host(host) => {
                if is_executable_file(&host) {
                    SandboxLookup::Startable(host)
                } else if host.is_file() {
                    SandboxLookup::NotExecutable(host)
                } else {
                    SandboxLookup::Missing
                }
            }
        }
    }

    /// Der Ort auf dem Host, an dem diese Datei liegt, wenn die Sandbox sie
    /// starten kann.
    ///
    /// Zurück kommt der **aufgelöste** Pfad, nicht der genannte. Wer
    /// `/bin/opencode` fragt, bekommt `/usr/bin/opencode`: Nur diesen Pfad
    /// kann der Aufrufer auf dem Host auch selbst anfassen, etwa um
    /// `--version` zu lesen.
    #[must_use]
    pub fn startable(&self, in_sandbox: &Path) -> Option<PathBuf> {
        match self.look_up(in_sandbox) {
            SandboxLookup::Startable(host) => Some(host),
            SandboxLookup::Missing | SandboxLookup::NotExecutable(_) | SandboxLookup::Unknown => {
                None
            }
        }
    }

    /// Wahr, solange nicht feststeht, dass die Sandbox diesen Pfad **nicht**
    /// hat.
    ///
    /// Unentscheidbares zählt als erreichbar: Ein Befund über ein fehlendes
    /// Programm braucht einen Beleg.
    #[must_use]
    pub fn reaches(&self, in_sandbox: &Path) -> bool {
        !matches!(self.resolve(in_sandbox), Reach::Absent)
    }

    /// Wahr, wenn feststeht, dass es diesen Ordner in der Sandbox nicht gibt,
    /// weil der Host ihn dort nicht hat, wo er eingehängt wäre (GitHub #307).
    /// Ein Ordner ohne Einhängung oder unter einem tmpfs zählt nicht: Den kann
    /// die Sitzung selbst anlegen. Unter macOS sieht sie den Host selbst.
    pub(crate) fn shows_that_there_is_no(&self, in_sandbox: &Path) -> bool {
        let here = if self.seatbelt {
            Some(in_sandbox.to_path_buf())
        } else {
            self.host_of(in_sandbox)
                .filter(|_| !self.is_covered(in_sandbox))
        };
        here.is_some_and(|here| {
            std::fs::symlink_metadata(here)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        })
    }

    /// Wahr, wenn an dieser Stelle etwas anderes liegt als das, was der Host
    /// dort hat.
    fn is_covered(&self, in_sandbox: &Path) -> bool {
        let path = crate::profile::normalize(in_sandbox);
        self.covered
            .iter()
            .any(|over| path.starts_with(crate::profile::normalize(over)))
    }

    /// Wahr, wenn dieser Pfad der Sandbox zu einer Einhängung hinführt oder
    /// ihr Ziel ist.
    fn leads_to_a_mount(&self, in_sandbox: &Path) -> bool {
        let path = crate::profile::normalize(in_sandbox);
        self.mounts
            .iter()
            .any(|mount| crate::profile::normalize(&mount.dst).starts_with(&path))
    }

    /// Der Ort auf dem Host, an dem dieser Pfad der Sandbox liegt.
    ///
    /// Die längste passende Einhängung gewinnt, damit eine Einhängung in einer
    /// anderen die äußere nicht überstimmt.
    fn host_of(&self, in_sandbox: &Path) -> Option<PathBuf> {
        let path = crate::profile::normalize(in_sandbox);
        self.mounts
            .iter()
            .filter_map(|mount| {
                let dst = crate::profile::normalize(&mount.dst);
                path.strip_prefix(&dst)
                    .ok()
                    .map(|rest| (dst.components().count(), mount.src.join(rest)))
            })
            .max_by_key(|(depth, _)| *depth)
            .map(|(_, host)| host)
    }

    /// Das Ziel eines Verweises, den das Profil an dieser Stelle anlegt.
    fn symlink_at(&self, in_sandbox: &Path) -> Option<PathBuf> {
        let path = crate::profile::normalize(in_sandbox);
        self.symlinks
            .iter()
            .find(|(link, _)| crate::profile::normalize(link) == path)
            .map(|(_, target)| target.clone())
    }
}

/// Sammelt, was unter `dir` lesbar ist: jeden Eintrag außer `private`, und wo
/// ein privater Baum tiefer liegt, die Einträge des Ordners dazwischen.
/// Verweise wie `/tmp` auf `private/tmp` werden als Verweise geführt, damit
/// die Auflösung ihnen folgt und im privaten Baum endet.
fn collect_readable(
    dir: &Path,
    private: &[PathBuf],
    roots: &mut Vec<PathBuf>,
    symlinks: &mut Vec<(PathBuf, PathBuf)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if private.contains(&path) {
            continue;
        }
        if let Ok(target) = std::fs::read_link(&path) {
            symlinks.push((path, target));
        } else if private.iter().any(|tree| tree.starts_with(&path)) {
            collect_readable(&path, private, roots, symlinks);
        } else {
            roots.push(path);
        }
    }
}

/// Setzt die Auflösung hinter einem Verweis fort.
///
/// Ein absolutes Ziel beginnt wieder an der Wurzel der Sandbox, ein relatives
/// im Verzeichnis des Verweises. In beiden Fällen kommen die Stücke des Ziels
/// vor den Rest des Weges, damit ein `..` dahinter auf das Ergebnis wirkt.
fn follow(rest: &mut Vec<OsString>, at: &mut PathBuf, target: &Path) {
    let full = if target.is_absolute() {
        target.to_path_buf()
    } else {
        at.join(target)
    };
    rest.extend(parts_of(&full));
    *at = PathBuf::from("/");
}

/// Die Namen eines Pfades, das letzte Stück zuerst.
///
/// `.` fällt weg, `..` bleibt: Es wirkt erst beim Gehen, nach den Verweisen
/// davor. Wer es vorher wegrechnet, beantwortet eine andere Frage als der Kern
/// — `/m/link/../real` ist nicht `/m/real`, wenn `link` aus der Einhängung
/// herausführt.
fn parts_of(path: &Path) -> Vec<OsString> {
    path.components()
        .filter_map(|part| match part {
            std::path::Component::Normal(name) => Some(name.to_os_string()),
            std::path::Component::ParentDir => Some(OsString::from("..")),
            _ => None,
        })
        .rev()
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::ffi::{OsStr, OsString};
    use std::path::{Path, PathBuf};

    use humanitl_config::LlmConfig;
    use humanitl_core::SessionId;

    use super::{
        AdapterRegistry, AgentContext, SandboxFile, SandboxLookup, SandboxView, files_inside_work,
        find_in_path, is_executable_file,
    };

    /// Ein Kontext mit einem Projektverzeichnis, das es nicht gibt.
    fn context() -> AgentContext {
        AgentContext::new(
            SessionId::nil(),
            PathBuf::from("/home/u/proj"),
            LlmConfig::default(),
        )
    }

    /// The header every adapter names for its key is one the recording always
    /// masks, also when the agent signs in on its own and Humanitl knows no
    /// key (GitHub #312).
    #[test]
    fn the_key_header_of_every_adapter_is_masked_by_its_name() {
        let gateway = LlmConfig {
            endpoint: Some("https://gateway.example/v1".parse().unwrap()),
            ..LlmConfig::default()
        };
        for id in AdapterRegistry::builtin().ids() {
            let registry = AdapterRegistry::builtin();
            let adapter = registry.get(id).unwrap();
            for llm in [&LlmConfig::default(), &gateway] {
                let header = adapter.key_header(llm);
                assert!(
                    humanitl_core::credential_header::is_credential_header(header),
                    "{id}: add {header} to CREDENTIAL_HEADERS"
                );
            }
        }
    }

    /// Ein ausführbares Programm in diesem Verzeichnis.
    fn program(dir: &Path, name: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;

        let path = dir.join(name);
        std::fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Ein Baum wie unter macOS: `tree/Users` und `tree/private/tmp` sind zu,
    /// `tree/tmp` führt dorthin, `tree/opt` ist frei.
    fn mac_tree() -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for sub in [
            "Users/me/tools",
            "opt/homebrew/bin",
            "private/tmp",
            "private/etc",
        ] {
            std::fs::create_dir_all(root.join(sub)).unwrap();
        }
        std::os::unix::fs::symlink("private/tmp", root.join("tmp")).unwrap();
        for file in [
            "opt/homebrew/bin/opencode",
            "Users/me/tools/x",
            "private/tmp/y",
        ] {
            crate::test_support::write_program(&root.join(file), "#!/bin/sh\n");
        }
        let private = vec![root.join("Users"), root.join("private/tmp")];
        (dir, private)
    }

    #[test]
    fn seatbelt_opens_what_the_profile_does_not_deny() {
        let (dir, private) = mac_tree();
        let root = dir.path().canonicalize().unwrap();
        let view = SandboxView::readable_beside(&root, &private, Vec::new());
        assert!(view.seatbelt);
        let homebrew = root.join("opt/homebrew/bin/opencode");
        assert_eq!(
            view.look_up(&homebrew),
            SandboxLookup::Startable(homebrew.clone())
        );
        assert_eq!(
            view.look_up(&root.join("Users/me/tools/x")),
            SandboxLookup::Missing
        );
        assert_eq!(
            view.look_up(&root.join("private/tmp/y")),
            SandboxLookup::Missing
        );
        assert_eq!(
            view.look_up(&root.join("tmp/y")),
            SandboxLookup::Missing,
            "a link at the root leads into the denied tree"
        );
    }

    #[test]
    fn seatbelt_opens_a_folder_the_profile_grants_inside_a_denied_tree() {
        let (dir, private) = mac_tree();
        let root = dir.path().canonicalize().unwrap();
        let tools = root.join("Users/me/tools");
        let view = SandboxView::readable_beside(&root, &private, vec![tools.clone()]);
        assert_eq!(
            view.look_up(&tools.join("x")),
            SandboxLookup::Startable(tools.join("x"))
        );
    }

    /// `humanitl sandbox run -- opencode` unter macOS, mit dem Programm an
    /// diesem Ort des Baums.
    fn seatbelt_findings(
        root: &Path,
        private: &[PathBuf],
        dir: &Path,
        sandbox_path: &Path,
    ) -> Vec<humanitl_core::Diagnostic> {
        let view = SandboxView::readable_beside(root, private, Vec::new());
        let ctx = AgentContext::new(SessionId::nil(), root.join("work"), LlmConfig::default())
            .with_command_from_caller(vec![OsString::from("opencode")])
            .with_host_path(Some(dir.as_os_str().to_owned()))
            .with_sandbox_view(view)
            .with_sandbox_path(Some(sandbox_path.as_os_str().to_owned()));
        super::AgentAdapter::preflight(&super::OpenCodeAdapter::new(), &ctx)
    }

    #[test]
    fn a_homebrew_agent_passes_the_preflight_under_seatbelt() {
        let (dir, private) = mac_tree();
        let root = dir.path().canonicalize().unwrap();
        let bin = root.join("opt/homebrew/bin");
        let findings = seatbelt_findings(&root, &private, &bin, &bin);
        assert!(
            findings
                .iter()
                .all(|found| found.code.as_str() != "AGENT_004"),
            "{findings:?}"
        );
    }

    #[test]
    fn an_agent_in_a_denied_tree_gets_a_finding_about_seatbelt_and_not_about_mounts() {
        let (dir, private) = mac_tree();
        let root = dir.path().canonicalize().unwrap();
        let bin = root.join("Users/me/tools");
        crate::test_support::write_program(&bin.join("opencode"), "#!/bin/sh\n");
        let findings = seatbelt_findings(&root, &private, &bin, &root.join("private/etc"));
        let found = findings
            .iter()
            .find(|found| found.code.as_str() == "AGENT_004")
            .expect("AGENT_004");
        assert!(found.why.contains("Seatbelt"), "{}", found.why);
        assert!(!found.why.contains("mounts only"), "{}", found.why);
    }

    #[test]
    fn an_unreadable_root_is_the_unknown_view_and_not_a_finding() {
        let view = SandboxView::readable_beside(Path::new("/does/not/exist"), &[], Vec::new());
        assert_eq!(view, SandboxView::default());
    }

    #[test]
    fn a_program_under_a_project_mask_is_not_startable_under_its_real_path() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(work.join(".git/hooks")).unwrap();
        let hook = work.join(".git/hooks/pre-commit");
        let tool = work.join("tool");
        crate::test_support::write_program(&hook, "#!/bin/sh\n");
        crate::test_support::write_program(&tool, "#!/bin/sh\n");
        let mut profile =
            crate::profile::SandboxProfile::parse("version = 1\nname = \"x\"\n", Path::new("<t>"))
                .unwrap();
        for mask in ["/work/.git/hooks", "/work/.absent"] {
            profile.mounts.tmpfs.push(PathBuf::from(mask));
        }

        let view = SandboxView::of_seatbelt(&profile, Some(&work));

        assert_eq!(view.look_up(&hook), SandboxLookup::Missing);
        assert_eq!(view.look_up(&tool), SandboxLookup::Startable(tool.clone()));
        assert!(view.covered.contains(&PathBuf::from("/work/.git/hooks")));
        assert!(
            !view.covered.contains(&work.join(".absent")),
            "only what exists, as in the plan"
        );
    }

    #[test]
    fn the_seatbelt_view_ignores_the_mounts_and_links_of_the_linux_profile() {
        let profile = crate::profile::SandboxProfile::parse(
            "version = 1\nname = \"x\"\n[mounts]\nro = [\"/usr\"]\n\
             symlinks = [[\"usr/bin\", \"/bin\"]]\n",
            Path::new("<t>"),
        )
        .unwrap();
        let view = SandboxView::of_seatbelt(&profile, None);
        assert!(view.seatbelt);
        // Unter Linux ist `/bin` auf vielen Systemen selbst ein Verweis; die Aussage
        // gilt dem macOS-Host.
        if cfg!(target_os = "macos") {
            assert!(view.symlink_at(Path::new("/bin")).is_none());
        }
    }

    #[test]
    fn files_outside_work_are_accepted() {
        let files = vec![
            SandboxFile::read_only("/etc/humanitl/opencode/opencode.json", b"{}".to_vec()),
            SandboxFile::read_only("/home/agent/.config/opencode/.keep", Vec::new()),
        ];
        assert!(files_inside_work(&files, Path::new("/work")).is_empty());
    }

    #[test]
    fn a_file_in_work_is_reported() {
        let files = vec![SandboxFile::read_only(
            "/work/opencode.json",
            b"{}".to_vec(),
        )];
        assert_eq!(
            files_inside_work(&files, Path::new("/work")),
            vec![Path::new("/work/opencode.json")]
        );
    }

    /// Der Suchpfad der Sandbox entscheidet, nicht die Liste der Einhängungen
    /// (HUM-139).
    ///
    /// `mounted_without_path` liegt vorn in den Einhängungen und trägt
    /// dasselbe Programm; wer nur die Einhängungen durchsucht, gibt diesen
    /// Pfad zurück und liegt falsch: In der Sandbox findet `execvp` nur, was
    /// im PATH steht.
    #[test]
    fn resolve_in_sandbox_path_follows_the_sandbox_path() {
        let on_path = tempfile::tempdir().unwrap();
        let mounted_without_path = tempfile::tempdir().unwrap();
        program(on_path.path(), "opencode");
        program(mounted_without_path.path(), "opencode");

        let ctx = context()
            .with_sandbox_view(SandboxView::same_path(
                vec![
                    mounted_without_path.path().to_path_buf(),
                    on_path.path().to_path_buf(),
                ],
                Vec::new(),
            ))
            .with_sandbox_path(Some(OsString::from(on_path.path())));

        assert_eq!(
            ctx.resolve_in_sandbox_path(OsStr::new("opencode")),
            Some(on_path.path().join("opencode"))
        );
    }

    /// Ein Eintrag, den keine Einhängung deckt, ist drinnen nicht da — auch
    /// dann nicht, wenn die Datei darin in eine Einhängung zeigt.
    ///
    /// Der Fallstrick von HUM-139: Zählte so ein Eintrag als Treffer,
    /// verschwände der Befund, den HUM-135 gebaut hat. In der Sandbox gibt es
    /// das Verzeichnis nicht, also findet `execvp` dort nichts, egal was auf
    /// dem Host darin steht.
    #[test]
    fn resolve_in_sandbox_path_ignores_an_entry_without_a_mount() {
        let mounted = tempfile::tempdir().unwrap();
        let unmounted = tempfile::tempdir().unwrap();
        let target = program(mounted.path(), "opencode");
        std::os::unix::fs::symlink(&target, unmounted.path().join("opencode")).unwrap();

        let ctx = context()
            .with_sandbox_view(SandboxView::same_path(
                vec![mounted.path().to_path_buf()],
                Vec::new(),
            ))
            .with_sandbox_path(Some(OsString::from(unmounted.path())));

        assert_eq!(ctx.resolve_in_sandbox_path(OsStr::new("opencode")), None);
    }

    /// Relative und leere Einträge zeigen auf das Arbeitsverzeichnis der
    /// Sandbox, und dessen Host-Seite ist das Projektverzeichnis (HUM-139).
    ///
    /// Am 2026-09-13 an einer echten Sandbox gemessen: `bwrap … --chdir /work`
    /// mit `PATH=bin` startete `/work/bin/opencode`, mit `PATH=:/usr/bin`
    /// startete es `/work/opencode`.
    #[test]
    fn resolve_in_sandbox_path_resolves_relative_entries_against_work() {
        let work = tempfile::tempdir().unwrap();
        std::fs::create_dir(work.path().join("bin")).unwrap();
        program(&work.path().join("bin"), "opencode");
        program(work.path(), "opencode");

        let relative = AgentContext::new(
            SessionId::nil(),
            work.path().to_path_buf(),
            LlmConfig::default(),
        )
        .with_sandbox_path(Some(OsString::from("bin")));
        assert_eq!(
            relative.resolve_in_sandbox_path(OsStr::new("opencode")),
            Some(work.path().join("bin").join("opencode"))
        );

        let empty = AgentContext::new(
            SessionId::nil(),
            work.path().to_path_buf(),
            LlmConfig::default(),
        )
        .with_sandbox_path(Some(OsString::from(":/usr/bin")));
        assert_eq!(
            empty.resolve_in_sandbox_path(OsStr::new("opencode")),
            Some(work.path().join("opencode"))
        );
    }

    /// Ein Symlink, der aus der Einhängung herausführt, ist kein Treffer.
    ///
    /// Auf dem Host ist er ausführbar, in der Sandbox fehlt sein Ziel;
    /// gemessen endete dieses `exec` mit 127.
    #[test]
    fn resolve_in_sandbox_path_refuses_a_symlink_out_of_the_mount() {
        let mounted = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = program(outside.path(), "opencode");
        std::os::unix::fs::symlink(&target, mounted.path().join("opencode")).unwrap();

        let ctx = context()
            .with_sandbox_view(SandboxView::same_path(
                vec![mounted.path().to_path_buf()],
                Vec::new(),
            ))
            .with_sandbox_path(Some(OsString::from(mounted.path())));

        assert_eq!(ctx.resolve_in_sandbox_path(OsStr::new("opencode")), None);
    }

    /// Eine Kette von Verweisen, deren Zwischenschritt die Einhängungen
    /// verlässt, ist kein Treffer (HUM-139).
    ///
    /// Am 2026-09-13 gemessen: `readlink -f` auf dem Host endet unter der
    /// Einhängung und der Host startet die Datei, während `exec` in der
    /// Sandbox am Zwischenschritt mit 127 endet. Ein kanonischer Pfad vom Host
    /// beantwortet diese Frage deshalb nicht.
    #[test]
    fn a_symlink_chain_through_the_outside_is_not_reachable() {
        let mounted = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let real = program(mounted.path(), "real-opencode");
        std::os::unix::fs::symlink(&real, outside.path().join("hop")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("hop"), mounted.path().join("opencode"))
            .unwrap();

        let view = SandboxView::same_path(vec![mounted.path().to_path_buf()], Vec::new());
        assert_eq!(
            std::fs::canonicalize(mounted.path().join("opencode")).unwrap(),
            std::fs::canonicalize(&real).unwrap(),
            "the host resolves the chain to a file under the mount"
        );
        assert!(
            !view.reaches(&mounted.path().join("opencode")),
            "the hop in the middle is not in the sandbox"
        );
    }

    /// Ein Symlink auf dem Weg zu einer Einhängung zählt nicht: `bwrap` legt
    /// dort ein echtes Verzeichnis an (HUM-139).
    ///
    /// Auf Fedora Silverblue, Bazzite und `SteamOS` ist `/home` ein Verweis auf
    /// `/var/home`; ein Projekt auf einer zweiten Platte sieht genauso aus.
    /// Würde die Vorprüfung dem Verweis folgen, verglich sie `/var/home/…` mit
    /// der Wurzel `/home/…` und verweigerte einen Start, der läuft.
    #[test]
    fn a_symlink_above_a_mount_does_not_hide_it() {
        let base = tempfile::tempdir().unwrap();
        let real = base.path().join("var-home");
        std::fs::create_dir_all(real.join("u/proj/bin")).unwrap();
        let link = base.path().join("home");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let binary = program(&link.join("u/proj/bin"), "opencode");

        let root = link.join("u/proj");
        let view = SandboxView::same_path(vec![root], Vec::new());
        assert!(
            view.startable(&binary).is_some(),
            "the mount root lies behind a symlink of the host, and the sandbox has it as a \
             directory"
        );
    }

    /// Ein Verweis, den das Profil anlegt, führt in die Einhängung (HUM-139).
    ///
    /// `profiles/sandbox/default.toml` legt `/bin` auf `usr/bin` und hängt
    /// `/usr` ein; `[env].PATH` nennt `/bin`. Am 2026-09-13 gemessen: In einer
    /// Sandbox mit diesem Verweis startete `PATH=/bin` das Programm aus
    /// `/usr/bin`.
    #[test]
    fn a_symlink_of_the_profile_leads_into_the_mount() {
        let base = tempfile::tempdir().unwrap();
        let usr_bin = base.path().join("usr/bin");
        std::fs::create_dir_all(&usr_bin).unwrap();
        let binary = program(&usr_bin, "opencode");

        let view = SandboxView::same_path(
            vec![base.path().join("usr")],
            vec![(base.path().join("bin"), PathBuf::from("usr/bin"))],
        );
        assert_eq!(
            view.resolve(&base.path().join("bin/opencode")),
            super::Reach::Host(binary),
            "the link of the profile leads to the mounted directory"
        );
    }

    /// Das Arbeitsverzeichnis der Sandbox kommt aus dem Profil, nicht aus
    /// einer Konstanten (HUM-139).
    ///
    /// `[mounts].work.dst` ist einstellbar, und der Launcher setzt `--chdir`
    /// darauf. Gemessen werden beide Formen, die dorthin zeigen: der relative
    /// Eintrag `bin` über das Arbeitsverzeichnis und der absolute Eintrag
    /// `/workspace/bin`, der nur trägt, wenn das Profil wirklich gilt.
    #[test]
    fn the_work_directory_of_the_profile_carries_both_forms_of_an_entry() {
        let work = tempfile::tempdir().unwrap();
        std::fs::create_dir(work.path().join("bin")).unwrap();
        let binary = program(&work.path().join("bin"), "opencode");

        let with_dst = |entry: &str| {
            AgentContext::new(
                SessionId::nil(),
                work.path().to_path_buf(),
                LlmConfig::default(),
            )
            .with_work_dir_sandbox(PathBuf::from("/workspace"))
            .with_sandbox_path(Some(OsString::from(entry)))
            .resolve_in_sandbox_path(OsStr::new("opencode"))
        };

        assert_eq!(with_dst("bin"), Some(binary.clone()), "the relative entry");
        assert_eq!(
            with_dst("/workspace/bin"),
            Some(binary),
            "the absolute entry that names the work directory of the profile"
        );
    }

    /// Zurück kommt der aufgelöste Pfad, nicht der genannte (HUM-139).
    ///
    /// Wer `/bin/opencode` sucht, bekommt `/usr/bin/opencode`. Nur den kann
    /// der Aufrufer auf dem Host anfassen: `/bin` ist ein Verweis, den das
    /// Profil in der Sandbox anlegt, und auf diesem Rechner muss es ihn nicht
    /// geben.
    #[test]
    fn the_sandbox_path_gives_back_the_resolved_place_on_the_host() {
        let base = tempfile::tempdir().unwrap();
        let usr_bin = base.path().join("usr/bin");
        std::fs::create_dir_all(&usr_bin).unwrap();
        let binary = program(&usr_bin, "opencode");

        let ctx = context()
            .with_sandbox_view(SandboxView::same_path(
                vec![base.path().join("usr")],
                vec![(base.path().join("bin"), PathBuf::from("usr/bin"))],
            ))
            .with_sandbox_path(Some(OsString::from(base.path().join("bin"))));

        assert_eq!(
            ctx.resolve_in_sandbox_path(OsStr::new("opencode")),
            Some(binary),
            "the link of the profile is followed before the path is handed back"
        );
    }

    /// Ein relatives Kommando startet im Arbeitsverzeichnis der Sandbox
    /// (HUM-139).
    ///
    /// `agent.command = ["./bin/opencode"]` startet drinnen
    /// `/work/bin/opencode`, weil der Launcher `--chdir` auf `/work` setzt.
    /// Der Pfad des Hosts sagt darüber nichts: Dort hängt er am
    /// Arbeitsverzeichnis des Daemons.
    #[test]
    fn a_relative_command_is_looked_up_in_the_work_directory() {
        let work = tempfile::tempdir().unwrap();
        std::fs::create_dir(work.path().join("bin")).unwrap();
        let binary = program(&work.path().join("bin"), "opencode");

        let ctx = AgentContext::new(
            SessionId::nil(),
            work.path().to_path_buf(),
            LlmConfig::default(),
        );
        assert_eq!(
            ctx.resolve_in_sandbox_path(OsStr::new("./bin/opencode")),
            Some(binary),
            "a command with a separator is resolved against the work directory"
        );
        assert_eq!(
            ctx.resolve_in_sandbox_path(OsStr::new("/usr/bin/opencode")),
            None,
            "an absolute command is the question of reaches_program, not of the search"
        );
    }

    /// Eine Datei im Suchpfad der Sandbox ohne Ausführungsrecht ist da, nicht
    /// verschwunden (HUM-139).
    #[test]
    fn a_file_without_the_execute_bit_is_found_but_not_startable() {
        use std::os::unix::fs::PermissionsExt as _;

        let mounted = tempfile::tempdir().unwrap();
        let binary = mounted.path().join("opencode");
        std::fs::write(&binary, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o644)).unwrap();

        let ctx = context()
            .with_sandbox_view(SandboxView::same_path(
                vec![mounted.path().to_path_buf()],
                Vec::new(),
            ))
            .with_sandbox_path(Some(OsString::from(mounted.path())));

        assert_eq!(
            ctx.look_up_in_sandbox_path(OsStr::new("opencode")),
            super::SandboxLookup::NotExecutable(binary)
        );
    }

    /// Die Sicht kommt aus dem Profil: Einhängungen, Verweise und
    /// Überdeckungen (HUM-139).
    ///
    /// `extra_rw` gehört dazu. Es kommt als `--bind path path` in die Sandbox
    /// und ist dort unter demselben Namen da; fehlte es, verböte die
    /// Vorprüfung einen Start, der läuft — dieselbe Fehlerart, für die es
    /// dieses Issue gibt.
    #[test]
    fn the_view_of_a_profile_carries_mounts_symlinks_and_covers() {
        let profile = crate::profile::SandboxProfile::parse(
            concat!(
                "version = 1\n",
                "name = \"test\"\n",
                "[mounts]\n",
                "ro = [\"/usr\"]\n",
                "extra_ro = [\"/opt/tools\"]\n",
                "extra_rw = [\"/opt/scratch\"]\n",
                "symlinks = [[\"usr/bin\", \"/bin\"]]\n",
                "tmpfs = [\"/tmp\", \"/var/tmp\", \"/dev/shm\", \"/home/agent\", \"/work/.direnv\"]\n",
            ),
            Path::new("<test>"),
        )
        .unwrap();

        let view = SandboxView::of_profile(&profile);
        assert_eq!(
            view.mounts,
            vec![
                super::Mount::same_path("/usr"),
                super::Mount::same_path("/opt/tools"),
                super::Mount::same_path("/opt/scratch"),
            ],
            "a read-write mount is a mount"
        );
        assert_eq!(
            view.symlinks,
            vec![(PathBuf::from("/bin"), PathBuf::from("usr/bin"))]
        );
        assert!(
            view.covered.contains(&PathBuf::from("/work/.direnv")),
            "a tmpfs covers what the host has there: {:?}",
            view.covered
        );
        assert!(
            view.covered.contains(&PathBuf::from("/work/.envrc")),
            "the mandatory masks cover single files: {:?}",
            view.covered
        );
    }

    /// Ein tmpfs überdeckt, was der Host an dieser Stelle hat (HUM-139).
    ///
    /// Das ausgelieferte Profil legt eines über `/work/.direnv`,
    /// `/work/.git/hooks` und `/work/.vscode` (HUM-043). Ein Kommando von dort
    /// findet der Host, und drinnen endet der Start mit 127.
    #[test]
    fn a_tmpfs_hides_what_the_host_has_under_it() {
        let work = tempfile::tempdir().unwrap();
        std::fs::create_dir(work.path().join(".direnv")).unwrap();
        program(&work.path().join(".direnv"), "opencode");

        let view = SandboxView::new(vec![super::Mount::new(work.path(), "/work")], Vec::new());
        assert!(
            view.startable(Path::new("/work/.direnv/opencode"))
                .is_some(),
            "without the cover the host decides"
        );

        let covered = view.with_covered(vec![PathBuf::from("/work/.direnv")]);
        assert_eq!(
            covered.look_up(Path::new("/work/.direnv/opencode")),
            SandboxLookup::Missing,
            "the tmpfs is empty inside, whatever the host has there"
        );
    }

    /// Ohne `[env].PATH` sucht die Sandbox im Pfad der C-Bibliothek
    /// (HUM-139).
    ///
    /// Ein Profil ohne `[env].PATH` ist gültig. Am 2026-09-13 gemessen:
    /// `bwrap … --clearenv -- env echo` läuft, und `getconf PATH` drinnen sagt
    /// `/bin:/usr/bin`. Wer hier `Missing` meldete, fiele auf den Host zurück
    /// und verböte mit `AGENT_004` einen Start, der funktioniert.
    #[test]
    fn without_a_path_the_sandbox_searches_the_default_of_the_c_library() {
        let base = tempfile::tempdir().unwrap();
        let usr_bin = base.path().join("usr/bin");
        std::fs::create_dir_all(&usr_bin).unwrap();
        let binary = program(&usr_bin, "opencode");

        // `/bin` ist der Verweis des Profils, `/usr` die Einhängung; beide
        // unter einer eigenen Wurzel, damit der Test nichts vom Rechner nimmt.
        let view = SandboxView::same_path(
            vec![base.path().join("usr")],
            vec![(PathBuf::from("/bin"), base.path().join("usr/bin"))],
        );
        let ctx = context().with_sandbox_view(view);

        assert_eq!(ctx.sandbox_path, None, "the profile names no PATH");
        assert_eq!(
            ctx.resolve_in_sandbox_path(OsStr::new("opencode")),
            Some(binary),
            "execvp falls back to /bin:/usr/bin"
        );
        assert!(
            ctx.sandbox_path_display()
                .contains(super::DEFAULT_SANDBOX_PATH),
            "the findings name the path that really applies: {}",
            ctx.sandbox_path_display()
        );
    }

    /// `..` wirkt nach dem Verweis davor, nicht davor (HUM-139).
    ///
    /// So arbeitet der Kern: `/m/link/../real` folgt erst `link`. Führt der
    /// Verweis aus der Einhängung heraus, landet der Schritt zurück draußen
    /// und nicht bei `/m/real`. Wer `..` vorher wegrechnet, beantwortet eine
    /// andere Frage und lässt einen Pfad durch, den die Sandbox nicht hat.
    #[test]
    fn a_parent_step_applies_after_the_symlink_before_it() {
        let mounted = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(mounted.path().join("real")).unwrap();
        program(&mounted.path().join("real"), "opencode");
        std::os::unix::fs::symlink(outside.path(), mounted.path().join("link")).unwrap();

        let view = SandboxView::same_path(vec![mounted.path().to_path_buf()], Vec::new());
        assert_eq!(
            view.look_up(&mounted.path().join("link/../real/opencode")),
            SandboxLookup::Missing,
            "the link leaves the mount, so the step back lands outside"
        );
        assert!(
            view.startable(&mounted.path().join("real/opencode"))
                .is_some(),
            "the same file without the detour is there"
        );
    }

    /// Ein Verweis im Projektbaum gilt in Pfaden der Sandbox (HUM-139).
    ///
    /// `bin/opencode` auf `/work/tools/opencode` startet drinnen, weil es
    /// `/work` dort gibt. Derselbe Verweis auf den Host-Pfad desselben Baums
    /// ist drinnen kaputt: Diesen Pfad gibt es in der Sandbox nicht.
    #[test]
    fn a_symlink_in_the_work_tree_is_read_in_sandbox_paths() {
        let work = tempfile::tempdir().unwrap();
        std::fs::create_dir(work.path().join("bin")).unwrap();
        std::fs::create_dir(work.path().join("tools")).unwrap();
        let real = program(&work.path().join("tools"), "opencode");

        let view = SandboxView::new(vec![super::Mount::new(work.path(), "/work")], Vec::new());

        std::os::unix::fs::symlink("/work/tools/opencode", work.path().join("bin/opencode"))
            .unwrap();
        assert_eq!(
            view.startable(Path::new("/work/bin/opencode")),
            Some(real),
            "the target names the path the sandbox has"
        );

        std::fs::remove_file(work.path().join("bin/opencode")).unwrap();
        std::os::unix::fs::symlink(
            work.path().join("tools/opencode"),
            work.path().join("bin/opencode"),
        )
        .unwrap();
        assert_eq!(
            view.look_up(Path::new("/work/bin/opencode")),
            SandboxLookup::Missing,
            "the target names a path of the host, and the sandbox has no such place"
        );
    }

    /// Was sich nicht lesen lässt, wird nicht behauptet (HUM-139).
    ///
    /// Ein Verzeichnis ohne Leserecht ist kein Beleg dafür, dass der Agent
    /// fehlt. `backlog/CONVENTIONS.md` 4.13: Ein Befund braucht einen Beleg.
    #[test]
    fn a_directory_that_cannot_be_read_stays_unknown() {
        use std::os::unix::fs::PermissionsExt as _;

        let mounted = tempfile::tempdir().unwrap();
        let closed = mounted.path().join("closed");
        std::fs::create_dir(&closed).unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();

        let view = SandboxView::same_path(vec![mounted.path().to_path_buf()], Vec::new());
        let lookup = view.look_up(&closed.join("opencode"));
        // Als `root` ist alles lesbar; dann ist die Antwort „nicht da", und
        // der Test misst nichts. Das sagt er, statt grün zu behaupten.
        if rustix::process::getuid().is_root() {
            assert_eq!(lookup, SandboxLookup::Missing);
        } else {
            assert_eq!(lookup, SandboxLookup::Unknown);
        }
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    /// Ausführbar heißt: **dieser** Nutzer darf, nicht irgendwer.
    #[test]
    fn is_executable_file_asks_access_and_not_the_mode_bits() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let others_only = dir.path().join("others-only");
        std::fs::write(&others_only, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&others_only, std::fs::Permissions::from_mode(0o601)).unwrap();
        assert!(
            std::fs::metadata(&others_only)
                .unwrap()
                .permissions()
                .mode()
                & 0o111
                != 0,
            "the fixture carries an x bit for others"
        );
        assert!(
            !is_executable_file(&others_only),
            "the owner of this file may not execute it"
        );

        assert!(is_executable_file(&program(dir.path(), "mine")));
        assert!(!is_executable_file(dir.path()), "a directory is not a file");
    }

    #[test]
    fn find_in_path_needs_a_path_for_a_bare_name() {
        assert_eq!(find_in_path(&OsString::from("opencode"), None), None);
    }

    #[test]
    fn find_in_path_finds_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("opencode");
        std::fs::write(&binary, b"#!/bin/sh\n").unwrap();
        let path = OsString::from(format!("/nonexistent:{}", dir.path().display()));
        assert_eq!(
            find_in_path(&OsString::from("opencode"), Some(&path)),
            Some(binary)
        );
    }

    #[test]
    fn find_in_path_takes_an_explicit_path_as_is() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("opencode");
        std::fs::write(&binary, b"#!/bin/sh\n").unwrap();
        assert_eq!(
            find_in_path(binary.as_os_str(), None),
            Some(PathBuf::from(&binary))
        );
        assert_eq!(
            find_in_path(dir.path().join("missing").as_os_str(), None),
            None
        );
    }

    /// Die Tabelle der Kennungen in `humanitl-core`, aus der
    /// `humanitl-config` die Felder `agents.<id>` macht, ist das Register:
    /// dieselben Kennungen in derselben Reihenfolge (GitHub #197). Ein Adapter
    /// ohne Zeile dort, oder eine Zeile ohne Adapter, färbt den Test rot.
    #[test]
    fn the_core_id_table_is_the_registry() {
        assert_eq!(
            super::AdapterRegistry::builtin().ids(),
            humanitl_core::agents::AGENT_IDS,
            "humanitl_core::with_agent_ids! and AdapterRegistry::builtin drifted"
        );
    }

    /// Jeder Adapter liefert, was seine Beschreibung sagt; die Methoden, die
    /// nur Daten sind, überschreibt keiner (GitHub #197).
    #[test]
    fn every_adapter_answers_from_its_descriptor() {
        let registry = super::AdapterRegistry::builtin();
        for adapter in registry.ids().into_iter().filter_map(|id| registry.get(id)) {
            let descriptor = adapter.descriptor();
            let id = descriptor.id();
            assert_eq!(adapter.id(), id);
            assert_eq!(adapter.program(), descriptor.program(), "{id}");
            assert_eq!(
                adapter.install_command(),
                descriptor.install_command,
                "{id}"
            );
            assert_eq!(adapter.docs_url(), descriptor.docs_url, "{id}");
            assert_eq!(
                adapter.is_native_program(),
                descriptor.native_program,
                "{id}"
            );
            assert_eq!(
                adapter.is_fullscreen_tui(),
                descriptor.fullscreen_tui,
                "{id}"
            );
            assert_eq!(adapter.depot_recipe(), descriptor.recipe(), "{id}");
            assert!(!descriptor.display_name().is_empty(), "{id}");
            for name in descriptor.visible_env {
                assert!(
                    !name.contains("KEY") && !name.contains("TOKEN"),
                    "{id}: {name} looks like a secret and must not be visible"
                );
            }
        }
    }

    /// Die abgeleiteten Listen sind die, die bis GitHub #197 von Hand
    /// standen: Reine Umstellung, kein neues Verhalten.
    #[test]
    fn the_derived_lists_are_the_former_hand_written_ones() {
        assert_eq!(
            super::locate::user_bin_dir_names(),
            [".opencode/bin", ".local/bin", "bin"]
        );
        let scripts = [
            super::opencode::SHARED_LOOPBACK_START,
            super::claude::KEY_START_API_KEY,
            super::claude::KEY_START_AUTH_TOKEN,
            // GitHub #191: the token of the subscription sign-in.
            super::claude::KEY_START_OAUTH_TOKEN,
            // GitHub #320: a server of one's own without a key.
            super::claude::KEY_START_NO_KEY,
            super::codex::KEY_START,
            super::agy::KEY_START,
        ];
        assert_eq!(super::launch_scripts(), scripts);
        assert_eq!(
            super::depot::known_agents()
                .iter()
                .map(|agent| (agent.id, agent.display_name, agent.program))
                .collect::<Vec<_>>(),
            [
                ("opencode", "OpenCode", "opencode"),
                ("pi", "pi", "pi"),
                ("claude", "Claude Code", "claude"),
                ("codex", "Codex", "codex"),
                ("agy", "Antigravity CLI", "agy"),
            ]
        );
    }
}
