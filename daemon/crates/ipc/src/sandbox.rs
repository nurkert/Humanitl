//! Die `Sandbox`-RPC: was der Agent bekommt, und Start und Stopp (HUM-040).
//!
//! Der Bildschirm „Sandbox" beantwortet eine einzige Frage: bekommt der Agent
//! die ganze Platte? Alles, was er dafür zeigt, kommt von hier, und zwar aus
//! genau der Kommandozeile, die auch startet — die Liste der Einhängungen wird
//! aus dem Argumentvektor gelesen und nicht daneben ein zweites Mal geführt.
//! Ein Mount, der in der Zeile steht, steht damit auch in der Tabelle; einen
//! zu vergessen, ist strukturell nicht möglich.
//!
//! Die Umgebung geht denselben Weg: [`SandboxProfile::effective_env`] liefert
//! genau die Paare, die `--setenv` in die Zeile schreibt.
//!
//! # Warum die Werte nach einer Erlaubnisliste gehen
//!
//! Zurückgehalten wird nach [`visible_env`], nicht nach einer Liste
//! verdächtiger Namen. Eine Liste verdächtiger Namen ist prinzipiell
//! unvollständig, und die Lücken sind genau die gefährlichen:
//! `AWS_ACCESS_KEY_ID` endet auf `_ID`, `DATABASE_URL` trägt das Passwort in
//! der URL, `GH_PAT` und `AUTHORIZATION` heißen nach gar nichts. Zwei der drei
//! Quellen der Umgebung sind offen — `[env]` eines eigenen Profils und
//! `sandbox.env` aus `config.toml`, und genau dort landet später die
//! Zugangsdaten-Injektion —, also kann keine Namensregel sie ausschöpfen.
//!
//! Gezeigt wird deshalb nur, was der Bildschirm zum Beweis braucht: wohin der
//! Agent darf (Proxy), wem er glaubt (Zertifikate), wo er steht (Pfade,
//! Sprache) und was der Adapter zur Steuerung setzt. Jeder andere Wert bleibt
//! zurück, auch ein harmloser. Die Vorgabe steht damit auf der sicheren Seite:
//! eine neue Variable ist stumm, nicht versehentlich sichtbar (CONVENTIONS
//! 4.13, „Voreinstellungen stehen auf der sicheren Seite").
//!
//! Dieselben Werte stehen auch in der angezeigten Kommandozeile nicht: dort
//! ersetzt [`WITHHELD_PLACEHOLDER`] sie. Sonst wäre die Zeile die Hintertür,
//! durch die ein Geheimnis den Bildschirm doch verlässt — und sie ist das eine
//! Stück dieses Bildschirms, das man in die Zwischenablage legt und in ein
//! Ticket klebt.
//!
//! # Was dieses Modul nicht tut
//!
//! Es hängt kein Terminal an (HUM-042) und es schreibt keine Konfiguration
//! (`SetConfig`, HUM-069). Das Projektverzeichnis, das die Oberfläche wählt,
//! reist deshalb in [`v1::sandbox_request::Plan`] und in
//! [`v1::sandbox_request::Start`] mit und gilt für die laufende Sitzung;
//! dauerhaft wird es erst mit dem Einstellungs-Bildschirm.
//!
//! # Die drei Garantien
//!
//! Gemessen wird in der Sandbox, die läuft: Der Shim schreibt seine Prüfzeilen
//! von innen, [`SandboxBackend::isolation_check`] faltet sie zu den drei
//! Garantien, und dieses Modul reicht sie als [`v1::CheckResult`] weiter. Es
//! prüft nichts selbst; eine zweite Prüfpipeline neben der vorhandenen wäre
//! eine zweite Wahrheit über dieselbe Sandbox.
//!
//! Fail-closed: Ist eine Garantie rot oder fehlt der Bericht, wird die Sandbox
//! beendet und der Zustand ist `failed` — wie `enforce_isolation` es auf der
//! Kommandozeile tut (HUM-041).
//!
//! **Was das nicht heißt.** Der Shim erzwingt nichts: Er schreibt seine fünf
//! Zeilen und `exec`t den Agenten unmittelbar danach (HUM-012, CONVENTIONS
//! 4.12). Der Wirt liest den Bericht erst danach. Zwischen dem `exec` und dem
//! `SIGKILL` liegt deshalb ein Fenster, in dem der Agent läuft, die Brücke
//! steht und der Proxy annimmt — Millisekunden im Normalfall, im Fall
//! `SANDBOX_015` mit genau dem zweiten Socket, den die Prüfung beanstandet.
//! Die obere Schranke ist beim Prozess-Backend die Summe zweier Fristen:
//! `REPORT_TIMEOUT` (5 s), bis ein ausbleibender Bericht als ausgeblieben
//! gilt, plus `KILL_GRACE` (5 s), die `terminate` nach dem `SIGKILL` auf das
//! Einsammeln wartet — zusammen **bis zu 10 s**. Beendet ein Dienstverwalter
//! oder eine Container-Engine die Sandbox, kommen die Fristen ihrer Befehle
//! hinzu, als Budget und nicht als Schranke (`docs/SECURITY.md` Abschnitt 4:
//! 40 s auf der Kernel-Stufe, etwa 95 s mit einer Container-Engine): Ein Befehl, der über
//! seine Frist hängt, wird danach ohne Grenze abgewartet. Ohne belegtes Ende
//! bleibt die Sandbox registriert
//! (`kill_verdict`).
//!
//! Das Fenster wird hier so klein wie möglich gehalten (der Dienst tötet ohne
//! Gnadenfrist und wartet nur einmal), aber es wird hier nicht geschlossen:
//! Dazu müsste der Proxy Verbindungen ablehnen, solange die Isolation nicht
//! belegt ist, und `humanitl-proxy` liegt innerhalb dieser Crate
//! (Abhängigkeitsrichtung, `tools/deps-allow.toml`). Es steht als eigenes
//! Issue offen und ist in `docs/SECURITY.md` und `docs/THREAT-MODEL.md`
//! benannt.
//!
//! **Derselbe Bau steht auf jedem Weg in die Sandbox.** `humanitl sandbox
//! run` und `escape-launch` starten ebenso erst und prüfen danach; sie töten
//! sogar mit Gnadenfrist (`SandboxHandle::kill`), ihre Schranke ist also
//! 5 s + 5 s + 5 s = bis zu 15 s. Keiner der drei Wege ist fail-closed in dem
//! Sinn, dass der Befehl nicht liefe.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime};

use humanitl_config::agents::SourceLock;
use humanitl_config::secret::{KeyRef, KeyStore};
use humanitl_config::{AskMode, Config, SandboxMode, WorkMode};
use humanitl_core::diagnostics::codes;
use humanitl_core::ids::{SandboxId, SessionId};
use humanitl_core::{Diagnostic, FixAction, FlowEvent, SandboxNoticeSink, Severity};
use humanitl_proxy::rules_store::RulesStore;
use humanitl_proxy::session::{SessionSettings, SessionState};
use humanitl_recorder::Recorder;
use humanitl_sandbox::summary::SessionSummary;
use humanitl_sandbox::{
    AdapterRegistry, AgentContext, AgentKey, Backend, CheckResult, DisposableLayer, IsolationCheck,
    KILL_GRACE, LaunchOptions, MountPolicy, PlanPreview, PlanRequest, PolicyMode, PolicyOrigin,
    PolicyRow, SANDBOX_SHELL, SandboxBackend, SandboxFile, SandboxHandle, SandboxProfile,
    SessionContext, StdioMode, TerminalTransport, Termination, WorkDirSource, check_project_dir,
    shell_line,
};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use crate::exec::ShellRegistry;
use crate::llm_reach::LlmReach;
use crate::server_stub::BoxStream;
use crate::session::{
    SessionRequest, SessionResolver, ask_mode_name, bundled_rules, parse_ask_mode, parse_work_mode,
    work_mode_name,
};
use crate::summary::SummaryWatch;
use crate::terminal::{HeldNotices, TerminalHub};
use crate::v1;

mod account;
pub(crate) use account::config_change_to_proto;
mod cleanup;
pub(crate) mod maintenance;
mod project;
mod proposal;
mod status_facts;

/// Der Name des Shims, wie er neben dem Daemon oder im Systempfad liegt.
const SHIM_BINARY: &str = "humanitl-shim";

/// Wo ein installiertes Humanitl den Shim ablegt, in dieser Reihenfolge.
const SHIM_DIRS: &[&str] = &[
    "/usr/lib/humanitl",
    "/usr/libexec/humanitl",
    "/usr/local/lib/humanitl",
];

/// Wo ein installiertes Humanitl die Sandbox-Profile ablegt.
const PROFILE_DIRS: &[&str] = &["/usr/share/humanitl", "/usr/local/share/humanitl"];

/// Das Unterverzeichnis der Sandbox-Profile.
const PROFILE_SUBDIR: &str = "profiles/sandbox";

/// Wie viele Elternverzeichnisse des Binaries nach `profiles/sandbox`
/// abgesucht werden.
const TREE_DEPTH: usize = 6;

/// Der Name des CA-Bundles im CA-Verzeichnis; dieselbe Datei wie
/// `humanitl_proxy::ca::BUNDLE_FILE`.
const CA_BUNDLE_FILE: &str = "ca-bundle.crt";

/// Was in der angezeigten Kommandozeile anstelle eines zurückgehaltenen Werts
/// steht.
///
/// Die Zeile ist Anzeige und nie Ausführung — gestartet wird immer die Liste
/// aus [`SandboxProfile::to_bwrap_args`] —, und sie ist das eine Stück dieses
/// Bildschirms, das ein Mensch in die Zwischenablage legt. Ein Wert, den die
/// Umgebungstabelle zurückhält und die Zeile daneben ausschreibt, wäre
/// zurückgehalten nur dem Namen nach.
pub const WITHHELD_PLACEHOLDER: &str = "<withheld>";

/// Die Variablen, deren **Wert** die Oberfläche sehen darf.
///
/// Vier Gruppen, und jede beantwortet eine Frage des Bildschirms:
///
/// 1. **Wohin darf der Agent** — die Proxy-Variablen. Sie sind der Beleg, dass
///    aller Verkehr auf den Loopback zum Shim zeigt.
/// 2. **Wem glaubt er** — die Zertifikatspfade. Sie belegen, dass er der CA
///    dieser Sitzung glaubt und keiner anderen.
/// 3. **Wo steht er** — Heimat, Pfad, Sprache, Terminal, die XDG-Verzeichnisse.
/// 4. **Was steuert ihn** — die Variablen des Shims und die des Adapters.
///
/// Verglichen wird ohne Rücksicht auf Groß- und Kleinschreibung: das Profil
/// setzt `HTTP_PROXY` und `http_proxy` nebeneinander, und beide meinen
/// dasselbe. Ein Name, der hier fehlt, wird zurückgehalten — auch ein
/// harmloser. Das ist der Preis dafür, dass ein gefährlicher nie durchrutscht.
///
/// Die Namen des Shims stehen als Konstanten und nicht als Text: Wer eine
/// davon umbenennt, bricht den Bau, statt sie still von der Liste zu nehmen.
/// Die Namen der Adapter kommen aus ihren Beschreibungen
/// ([`humanitl_sandbox::AgentDescriptor::visible_env`], GitHub #197); die
/// ganze Liste ist [`visible_env`].
pub static BASE_VISIBLE_ENV: &[&str] = &[
    // 1. Wohin darf der Agent.
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "FTP_PROXY",
    // Lenkt Nodes eingebautes `fetch` auf dieselben Proxy-Variablen (HUM-304).
    "NODE_USE_ENV_PROXY",
    // 2. Wem glaubt er.
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "CURL_CA_BUNDLE",
    "REQUESTS_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
    "DENO_CERT",
    "GIT_SSL_CAINFO",
    "CARGO_HTTP_CAINFO",
    "PIP_CERT",
    "NPM_CONFIG_CAFILE",
    "NIX_SSL_CERT_FILE",
    "AWS_CA_BUNDLE",
    // 3. Wo steht er.
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "PATH",
    "PWD",
    "TMPDIR",
    "TERM",
    "COLORTERM",
    "LANG",
    "LC_ALL",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    // 4a. Was steuert ihn: die Sitzung und der Shim.
    "HUMANITL",
    ENV_SESSION,
    humanitl_sandbox::ENV_BRIDGES,
    humanitl_sandbox::ENV_SECCOMP_FAMILIES,
    humanitl_sandbox::ENV_SECCOMP_TYPES,
    humanitl_sandbox::ENV_SECCOMP_DENY,
    humanitl_sandbox::ENV_REPORT_FD,
    humanitl_sandbox::agent::ENV_AGENT_PORT,
];

/// Die Variable, die allein die Sitzung kennt.
const ENV_SESSION: &str = "HUMANITL_SESSION";

/// Die Variablen, deren **Wert** die Oberfläche sehen darf, für die Adapter
/// eines Registers: [`BASE_VISIBLE_ENV`] und dahinter je Adapter
/// [`humanitl_sandbox::AgentDescriptor::visible_env`] (GitHub #197). Keine
/// dieser Variablen trägt einen Wert, den der Mensch nicht sehen soll; sie
/// schalten Selbstaktualisierung, Telemetrie und Rechte ab, und genau das
/// will der Bildschirm belegen. Die Schlüsselvariablen eines Adapters stehen
/// nie in seiner Beschreibung: Der Plan trägt sie nie, eine Shell in der
/// Sandbox setzt sie.
#[must_use]
pub fn visible_env_of(registry: &AdapterRegistry) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = BASE_VISIBLE_ENV.to_vec();
    for name in registry
        .descriptors()
        .flat_map(|descriptor| descriptor.visible_env.iter().copied())
    {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// [`visible_env_of`] für die eingebauten Adapter, einmal berechnet.
#[must_use]
pub fn visible_env() -> &'static [&'static str] {
    static NAMES: std::sync::LazyLock<Vec<&'static str>> =
        std::sync::LazyLock::new(|| visible_env_of(&AdapterRegistry::builtin()));
    &NAMES
}

/// Was [`Inner::kill_and_fail`] hinterlässt: die Protokollzeile des Stopps,
/// den Zustand `failed` und die Befunde des Abbaus.
type KilledAfterCheck = (Option<String>, v1::sandbox_event::Status, Vec<Diagnostic>);

/// So viele Ereignisse darf ein Sandbox-Strom puffern, bevor der Erzeuger
/// wartet. Ein Start schickt eine Handvoll; die Reserve fängt einen Client
/// ab, der langsamer liest, als der Start meldet.
const EVENT_BUFFER: usize = 32;

/// Wie lange der Faden der verweigerten Versuche auf einen neuen Stand
/// wartet, bevor er nachsieht, ob noch jemand zuhört (HUM-138).
const REFUSALS_POLL: Duration = Duration::from_secs(1);

/// Wie lange nach dem Ende der Sandbox noch auf die letzten Zeilen über
/// verweigerte Versuche gewartet wird. Der Shim schreibt sie, nachdem der
/// Agent gegangen ist; die Pipe schließt kurz danach mit der Sandbox.
const REFUSALS_DRAIN: Duration = Duration::from_secs(2);

/// Die Geometrie, mit der eine Sitzung startet, bevor ein Client seine eigene
/// nennt.
///
/// Achtzig mal vierundzwanzig ist die Größe, die jedes Terminal kennt und die
/// jedes TUI ohne Nachfrage bedienen kann. Der erste Schreiber ersetzt sie mit
/// seinem `Open` (HUM-042).
pub const DEFAULT_TERMINAL_SIZE: (u16, u16) = (80, 24);

/// Der Code, mit dem ein Terminal endet, dessen Sitzung keinen Status mehr
/// hergab.
///
/// Erreichbar nur, wenn der wartende Faden den Status nicht mehr findet;
/// `128` ist die Stelle, an der die Signalcodes beginnen, und heißt hier
/// „beendet, Grund unbekannt".
const EXIT_UNKNOWN: i32 = 128;

/// Ob der Name auf der Erlaubnisliste steht ([`visible_env`]).
///
/// Die Frage lautet bewusst nicht „ist das ein Geheimnis?", sondern „brauche
/// ich das als Beleg?" — die erste ist nicht beantwortbar, die zweite schon.
#[must_use]
pub fn is_visible_env_name(key: &str) -> bool {
    visible_env()
        .iter()
        .any(|visible| visible.eq_ignore_ascii_case(key))
}

/// Ob der **Wert** dieser Variablen den Daemon verlassen darf.
///
/// Zwei Bedingungen, und beide müssen gelten: Der Name steht auf
/// [`visible_env`], **und** den Wert hat nicht ein Mensch geschrieben.
///
/// Der Name allein genügt nicht. `HTTP_PROXY` steht auf der Liste, weil der
/// Daemon dort `http://127.0.0.1:3128` hinschreibt und das der Beleg dafür
/// ist, dass aller Verkehr durch den Shim geht — aber derselbe Name in
/// `sandbox.env` oder in einem eigenen Profil kann
/// `http://nutzer:passwort@host` lauten, und dann stünde ein Zugangsdatum
/// unter einem erlaubten Namen auf dem Schirm und in der kopierbaren Zeile.
/// Ein erlaubter Name sagt nichts über den Wert, der darunter steht; deshalb
/// entscheidet die Herkunft mit.
///
/// [`v1::ValueOrigin::User`] ist alles, was ein Mensch geschrieben hat: `[env]`
/// eines eigenen Profils und `sandbox.env` aus `config.toml`. Eine Herkunft,
/// die der Dienst nicht zuordnen konnte, zählt ebenfalls als `User` — eine
/// unbekannte Quelle ist der Fall, in dem die Vorgabe zurückhalten muss.
#[must_use]
pub fn shows_env_value(key: &str, origin: v1::ValueOrigin) -> bool {
    matches!(
        origin,
        v1::ValueOrigin::Profile | v1::ValueOrigin::Adapter | v1::ValueOrigin::Session
    ) && is_visible_env_name(key)
}

/// Wer den Wert jeder Umgebungsvariablen einer Sitzung zuletzt geschrieben
/// hat, als Grundlage für [`shows_env_value`].
///
/// Die Reihenfolge ist die, in der [`SandboxProfile::effective_env`]
/// zusammenführt: Profil, dann die Sitzung (Kennung, Adapter, `sandbox.env`),
/// dann der Shim. Der letzte Schreiber gewinnt, hier wie dort. `sandbox.env`
/// (`user_keys`) steht in `config.toml` und ist von Hand geschrieben; es
/// überschreibt Profil und Adapter, also auch deren Herkunft. Genau dort
/// landet später die Zugangsdaten-Injektion.
///
/// Daemon und Kommandozeile (`humanitl sandbox argv`, HUM-450) bauen die
/// Tabelle mit dieser einen Funktion, damit beide dieselbe Entscheidung
/// treffen und keine zweite Liste daneben entsteht.
#[must_use]
pub fn env_origins<'a>(
    profile: &SandboxProfile,
    profile_origin: v1::ValueOrigin,
    adapter_keys: impl IntoIterator<Item = &'a str>,
    user_keys: impl IntoIterator<Item = &'a str>,
) -> BTreeMap<String, v1::ValueOrigin> {
    let mut origins: BTreeMap<String, v1::ValueOrigin> = BTreeMap::new();
    for key in profile.env.keys() {
        origins.insert(key.clone(), profile_origin);
    }
    origins.insert(ENV_SESSION.to_owned(), v1::ValueOrigin::Session);
    for key in adapter_keys {
        origins.insert(key.to_owned(), v1::ValueOrigin::Adapter);
    }
    for key in user_keys {
        origins.insert(key.to_owned(), v1::ValueOrigin::User);
    }
    for key in humanitl_sandbox::RESERVED_ENV {
        origins.insert((*key).to_owned(), v1::ValueOrigin::Session);
    }
    origins
}

/// Wer den Wert dieser Variablen geschrieben hat, nach `origins`
/// ([`env_origins`]); ein Schlüssel, der dort fehlt, zählt als von Hand
/// geschrieben, damit die Vorgabe zurückhält.
#[must_use]
pub fn origin_in(origins: &BTreeMap<String, v1::ValueOrigin>, key: &str) -> v1::ValueOrigin {
    origins.get(key).copied().unwrap_or(v1::ValueOrigin::User)
}

/// Ersetzt in der Zeile der Vorschau jeden Wert, den [`shows_env_value`] mit
/// der Herkunft aus `origins` zurückhält, durch [`WITHHELD_PLACEHOLDER`].
///
/// Die eine Stelle für Daemon und Kommandozeile (HUM-429, HUM-450): Die
/// Vorschau des Daemons und `humanitl sandbox argv` halten so dieselben Werte
/// mit demselben Platzhalter zurück.
pub fn withhold_hidden(preview: &mut PlanPreview, origins: &BTreeMap<String, v1::ValueOrigin>) {
    preview.withhold(
        |key| shows_env_value(key, origin_in(origins, key)),
        WITHHELD_PLACEHOLDER,
    );
}

/// Die Zeile eines echten Plans zur Anzeige, mit derselben Entscheidung wie
/// [`withhold_hidden`] (HUM-450): `humanitl sandbox run -v` und
/// `humanitl sandbox check -v` zeigen so keinen Wert, den die Vorschau
/// zurückhält. Gestartet wird weiter `plan.argv` unverändert.
#[must_use]
pub fn withheld_plan_line(
    plan: &humanitl_sandbox::LaunchPlan,
    origins: &BTreeMap<String, v1::ValueOrigin>,
) -> String {
    plan.withheld_argv_line(
        |key| shows_env_value(key, origin_in(origins, key)),
        WITHHELD_PLACEHOLDER,
    )
}

/// Die laufende Sandbox dieser Sitzung.
#[derive(Debug)]
struct Running {
    handle: Arc<SandboxHandle>,
    /// Das Backend, das diese Sandbox gestartet hat.
    ///
    /// Es wird gehalten und nicht neu gesucht: Geprüft wird mit dem Backend,
    /// das gestartet hat. Die Frist, innerhalb deren der Bericht des Shims
    /// eintreffen muss, kommt aus den [`LaunchOptions`] des Starts
    /// (`LaunchOptions::report_timeout`) und reist mit dem Plan im `handle`
    /// (HUM-428); die Prüfung misst so unter denselben Bedingungen, unter
    /// denen gestartet wurde.
    backend: Backend,
    started_at: SystemTime,
    profile: String,
    work_dir: PathBuf,
    /// Woher `work_dir` kam (HUM-293), für jeden Befund über ihn.
    work_dir_source: WorkDirSource,
    work_mode: WorkMode,
    /// Das Terminal dieser Sitzung: der eine Filter, der Ringpuffer und die
    /// Clients, die zusehen (HUM-042).
    terminal: TerminalHub,
    /// Die Terminals der weiteren Shells dieser Sitzung (HUM-299).
    shells: ShellRegistry,
    /// Was ein Befund braucht, wenn der Agent nie läuft (HUM-137).
    agent: AgentFacts,
    /// Der Agent, dessen Depot diese Sitzung eingehängt hat (HUM-518);
    /// `humanitl agents remove` lehnt ab, solange sie läuft.
    depot_agent: Option<String>,
    /// Was der Start für den Status dieser Sitzung festhält (GitHub #144).
    marks: status_facts::StartMarks,
}

impl Running {
    /// Wie viele Clients am Terminal des Agenten hängen (#13), für den
    /// Schnappschuss und den Eintrag des Registers.
    fn terminal_clients(&self) -> u32 {
        u32::try_from(self.terminal.clients()).unwrap_or(u32::MAX)
    }
}

/// Das Kommando dieser Sitzung und der `PATH`, unter dem es gesucht wird.
///
/// Beides wird beim Start festgehalten und nicht beim Ende neu gebaut: Am Ende
/// kann die Konfiguration schon eine andere sein, und der Befund
/// [`humanitl_sandbox::did_not_start`] muss über das Kommando reden, das
/// wirklich gestartet wurde.
#[derive(Debug, Clone)]
struct AgentFacts {
    /// Das erste Wort hinter dem Shim.
    command: String,
    /// Der `PATH` der Sandbox, wie der Bildschirm ihn zeigen darf.
    path: String,
}

impl AgentFacts {
    /// Kommando und `PATH` des Plans, der gleich startet.
    fn of(prepared: &Prepared) -> Self {
        Self {
            command: humanitl_sandbox::agent::shown_program(&prepared.session.command)
                .map(|command| command.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: sandbox_path_of(prepared),
        }
    }
}

/// Was die `Sandbox`-RPC beantwortet.
///
/// Billig zu klonen; der Zustand liegt hinter einem `Arc`. Der Dienst hält
/// höchstens eine laufende Sandbox: eine Sitzung, ein Agent.
#[derive(Debug, Clone)]
pub struct SandboxService {
    inner: Arc<Inner>,
}

/// Was der Mensch für den nächsten Start gewählt hat.
///
/// Profil und Modus stehen hier und nicht in `config.toml`; sie gelten für
/// diese Sitzung des Daemons.
///
/// **Der Projektordner steht nicht hier** (HUM-293). Er hat genau eine Quelle,
/// `sandbox.work_dir` in `config.toml`, und die Oberfläche schreibt ihn mit
/// `SetConfig`. Bis HUM-293 merkte sich der Daemon den Ordner aus
/// `Sandbox(Plan)` an dieser Stelle; die Oberfläche startete dann in ihm,
/// `humanitl sandbox run` aber im aktuellen Verzeichnis, und `SANDBOX_006`
/// nannte `sandbox.work_dir` für einen Pfad, der in keiner Datei stand. Ein
/// `work_dir` in `Plan` gilt nur für diesen einen Plan, eines in `Start` nur
/// für diesen einen Start ([`Pending::starting_work_dir`]).
#[derive(Debug, Default)]
struct Pending {
    profile: Option<String>,
    /// Der geprüfte Ordner, den der Start nennt, der gerade den Anspruch
    /// hält (`--work` oder das aktuelle Verzeichnis von `humanitl run`).
    ///
    /// Mit ihm steht seine Quelle, damit ein Befund während des Starts
    /// `--work` oder die Datei nennt und nicht „die Anfrage".
    ///
    /// Er lebt, bis die Sandbox steht: [`Inner::launch`] leert ihn, sobald
    /// `Running::work_dir` ihn nennt, und [`StartClaim`] beim Loslassen,
    /// falls der Start vorher scheitert. Ein `Plan` ohne Ordner, der danach
    /// kommt, auch im Fenster der Zusammenfassung nach dem Ende, zeigt den
    /// laufenden oder den gespeicherten Ordner; ein Ordner eines Aufrufs wird
    /// nie zum Ordner des nächsten.
    starting_work_dir: Option<(PathBuf, WorkDirSource)>,
    work_mode: Option<WorkMode>,
    /// Ob gerade ein Start läuft, der noch kein Handle hat.
    ///
    /// `self.running` wird erst gesetzt, wenn `bwrap` steht; zwischen der
    /// Frage „läuft schon eine?" und dieser Zuweisung liegen die Auflösung der
    /// Sitzung und der Start selbst. Zwei gleichzeitige `Start` kämen ohne
    /// diesen Anspruch beide daran vorbei, beide starteten, der zweite
    /// überschriebe `running` — und der erste Prozess liefe weiter, ohne dass
    /// ihn noch jemand beenden könnte. Der Anspruch wird unter demselben
    /// Schloss gesetzt, unter dem er geprüft wird.
    claimed: bool,
}

/// Was ein geglückter Start dem Aufrufer mitgibt.
///
/// Alles drei überlebt den Start und wird danach gebraucht: die Befunde des
/// Plans gehören in den Ereignisstrom, der Schnappschuss in die
/// Zusammenfassung am Ende, und die Kennung des Laufs braucht beide. Sie
/// stehen hier und nicht in [`Running`]: Ein Stopp räumt `running` weg, bevor
/// die begleitende Aufgabe fertig ist, und die Zusammenfassung wäre dann
/// verloren — mitsamt dem einzigen Schnappschuss, den es von vorher gibt.
#[derive(Debug)]
struct Launched {
    /// Befunde, die den Start nicht verhindert haben: eine aufgehobene Maske
    /// (`SANDBOX_020`), ein Kernel ohne `openat2` (`SANDBOX_021`), ein
    /// Projektverzeichnis, das sich nicht lesen ließ (`SANDBOX_011`).
    warnings: Vec<Diagnostic>,
    /// Der Blick auf `/work`, sobald der Lauf endet; `None`, wenn das Projekt
    /// nur lesbar eingehängt ist oder sich nicht lesen ließ.
    watch: Option<SummaryWatch>,
    /// Die Kennung dieses Laufs, zugleich der Schlüssel der Zusammenfassung.
    sandbox: SandboxId,
    /// Die Schicht einer Wegwerf-Sandbox (HUM-350); `None` für jeden anderen
    /// Lauf. Sie steht hier und nicht in [`Running`], aus demselben Grund
    /// wie der Schnappschuss: Ein Stopp räumt `running` weg, und die
    /// Änderungen dürfen dabei nicht verloren gehen.
    disposable: Option<crate::disposable::Waiting>,
}

/// Der Zuhörer für den Stand der Durchreiche eines Laufs (HUM-251).
///
/// Er entsteht vor dem Start des Agenten ([`Inner::listen_llm`]), beginnt zu
/// melden mit [`LlmWatch::run`] und endet mit [`LlmWatch::finish`]. Fällt er
/// ohne `finish` weg (ein früher Ausstieg aus `attend`, ein Start, der
/// scheitert, eine Aufgabe, die abgebrochen wird), bricht er seine Aufgabe
/// beim Fallenlassen selbst ab und leert den Stand: Ein Befund aus einem Lauf,
/// der nicht mehr läuft, wäre eine Behauptung über nichts.
#[derive(Debug)]
struct LlmWatch {
    inner: Arc<Inner>,
    /// Der Empfänger, bis [`LlmWatch::run`] ihn in die Aufgabe übergibt.
    events: Option<tokio::sync::broadcast::Receiver<FlowEvent>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl LlmWatch {
    /// Liest den Ereignisstrom, auch was seit der Anmeldung schon wartet, und
    /// schickt eine neue Momentaufnahme in den Strom dieses Starts, sobald
    /// sich `Status.llm` ändert.
    ///
    /// Wie bei den verweigerten Versuchen bekommt nur dieser eine Strom die
    /// Änderung; jeder andere Client liest den Befund, wenn er die
    /// Momentaufnahme holt.
    fn run(&mut self, plan: &v1::sandbox_request::Plan, tx: &mpsc::Sender<v1::SandboxEvent>) {
        let Some(mut events) = self.events.take() else {
            return;
        };
        let this = Arc::clone(&self.inner);
        let plan = plan.clone();
        let tx = tx.clone();
        self.task = Some(tokio::spawn(async move {
            loop {
                let event = match events.recv().await {
                    Ok(event) => event,
                    // Verpasste Ereignisse lassen den Stand, wie er ist; die
                    // nächste Durchreiche entscheidet ihn neu.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                };
                if !this.llm_reach.observe(&event) || tx.is_closed() {
                    continue;
                }
                send_snapshot(&this, &plan, &tx).await;
            }
        }));
    }

    /// Beendet den Zuhörer am Ende des Agenten. Stand ein Befund, geht eine
    /// Momentaufnahme ohne ihn in den Strom, damit die Oberfläche die Zeile
    /// nicht rot stehen lässt, nachdem der Lauf vorbei ist.
    async fn finish(
        mut self,
        plan: &v1::sandbox_request::Plan,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        if let Some(task) = self.task.take() {
            task.abort();
            // Bis der Abbruch gegriffen hat; danach schreibt die Aufgabe
            // nichts mehr in den Strom. Den Stand schützt ohnehin `end`.
            let _ = task.await;
        }
        if self.inner.llm_reach.end() {
            send_snapshot(&self.inner, plan, tx).await;
        }
    }
}

impl Drop for LlmWatch {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.inner.llm_reach.end();
    }
}

/// Schickt die Momentaufnahme von `plan` in `tx`; scheitert ihr Bau, geht
/// nichts, denn die nächste Momentaufnahme sagt dasselbe.
async fn send_snapshot(
    inner: &Arc<Inner>,
    plan: &v1::sandbox_request::Plan,
    tx: &mpsc::Sender<v1::SandboxEvent>,
) {
    let inner = Arc::clone(inner);
    let wanted = plan.clone();
    let status = tokio::task::spawn_blocking(move || inner.snapshot(&wanted)).await;
    if let Ok(Ok(status)) = status {
        let _ = tx.send(status_event(status)).await;
    }
}

/// Der Anspruch auf den nächsten Start, solange er gehalten wird.
///
/// Er gibt sich beim Fallenlassen selbst frei, damit kein Fehlerpfad ihn
/// vergisst: Ein Anspruch, der nach einem gescheiterten Start liegen bliebe,
/// verweigerte jeden weiteren Start bis zum Ende des Daemons.
#[derive(Debug)]
struct StartClaim {
    inner: Arc<Inner>,
}

impl Drop for StartClaim {
    fn drop(&mut self) {
        let mut pending = lock(&self.inner.pending);
        pending.claimed = false;
        pending.starting_work_dir = None;
        drop(pending);
        self.inner.bump_generation();
    }
}

#[derive(Debug)]
struct Inner {
    /// Die Sperre der Quelle der Agenten (HUM-518, [`SandboxPorts::source_lock`]).
    source_lock: SourceLock,
    /// Der Weg hinaus des Verkehrs des Agenten, wie er beim Start des Daemons
    /// galt (HUM-511): Der Proxy baut ihn einmal, ein `SetConfig` ändert ihn
    /// erst mit dem Neustart.
    egress: v1::EgressRoute,
    /// Die Konfiguration, die gerade gilt.
    ///
    /// Sie steht hinter einem Schloss und nicht als Wert, weil ein Start sie
    /// ersetzt: `humanitl run --profile llm-only --ask none --llm …` löst für
    /// seine Sitzung neu auf, und was der Bildschirm danach zeigt, ist die
    /// Sitzung, die läuft, und nicht die Auflösung des Daemon-Starts
    /// (HUM-067).
    config: RwLock<Arc<Config>>,
    /// Whether the slot holds the configuration a start published for its
    /// session (HUM-277). Set by [`Inner::apply_session`], cleared when the
    /// next start takes its claim. A `Plan` answers from the slot only while
    /// this is set and that session still holds claim or handle; otherwise it
    /// resolves the configuration afresh ([`Inner::plan_config`]).
    session_config: std::sync::atomic::AtomicBool,
    /// Counts every change of who holds the sandbox and which configuration
    /// is published: claim, release, publication, handle set and cleared
    /// (HUM-277). A `Plan` built across such a change is built again
    /// ([`Inner::consistent`]).
    generation: std::sync::atomic::AtomicU64,
    /// Woher eine neue Auflösung kommt.
    resolver: SessionResolver,
    paths: humanitl_config::Paths,
    session: SessionId,
    running: Mutex<Option<Running>>,
    /// Der Befund, an dem [`Inner::kill_and_fail`] den laufenden Start
    /// beendet hat, bis [`Inner::accompany`] ihn in die Zusammenfassung legt.
    /// Er gehört in die Aufzeichnung, denn der Ereignisstrom bringt ihn nur
    /// dem, der noch liest.
    stopped_by: Mutex<Option<Diagnostic>>,
    pending: Mutex<Pending>,
    /// Der Regelspeicher der Sitzung, falls einer geführt wird.
    ///
    /// Ein Start ersetzt seine mitgelieferte Gruppe: die Durchreiche zum
    /// Sprachmodell dieser Sitzung und die Regeln ihrer Profile. Ohne
    /// Speicher — im Fake-Modus und in Tests — bleibt die Auflösung ohne
    /// Wirkung auf die Regeln.
    rules: Option<Arc<RulesStore>>,
    /// Der Stand, den Proxy und Meta-Endpunkt lesen.
    settings: Option<Arc<SessionSettings>>,
    /// Woher die Hinweiszeilen im Terminal kommen (HUM-042).
    notices: Option<HeldNotices>,
    /// Wohin das Backend meldet, was ins Audit-Log gehört (HUM-477).
    sandbox_notices: Option<SandboxNoticeSink>,
    /// Wohin die Zusammenfassung eines Laufs geht (HUM-043).
    ///
    /// Ohne Aufzeichnung entsteht sie trotzdem und reist als Ereignis; nur
    /// nachschlagen lässt sie sich später nicht. Das ist der Fall im
    /// Fake-Modus und in Tests.
    recorder: Option<Recorder>,
    /// Wo der Zugangsschlüssel des Modells liegt (HUM-140).
    ///
    /// Ein Start holt ihn hier, gibt ihn dem Adapter und nimmt ihn vorher in
    /// die Masken der Aufzeichnung auf; ein Plan liest ihn nie.
    keys: KeyStore,
    /// Der Schlüssel der verschlüsselten Zugangsdateien des Depots
    /// (HUM-523), aus demselben Schlüsselbund; einmal gelesen, bleibt er im
    /// Speicher dieses Dienstes.
    credential_keys: humanitl_sandbox::agent::depot::seal::CredentialKeys,
    /// Ob dieser Dienst seinen Abschied schon begonnen hat (HUM-142).
    ///
    /// Ab da startet nichts Neues mehr: Eine Sandbox, die nach dem Abschied
    /// anfinge, bekäme keinen geordneten mehr, sondern nur noch das `SIGKILL`,
    /// das `--die-with-parent` an das Ende des Daemons hängt. Gesetzt wird das
    /// in [`Inner::shutdown`], gelesen in [`Inner::claim_start`].
    leaving: std::sync::atomic::AtomicBool,
    /// Ob sich der Dienst ohne Sitzung verabschiedet hat (HUM-284).
    ///
    /// Gesetzt in [`Inner::retire_if_idle`], gelesen von
    /// [`SandboxService::retired`]: Der Daemon wartet darauf wie auf ein
    /// Signal und geht dann denselben Abschied.
    retired: tokio::sync::watch::Sender<bool>,
    /// Ob die Durchreiche an das Modell im laufenden Lauf zuletzt scheiterte
    /// (HUM-251); `Status.llm` liest es.
    llm_reach: LlmReach,
    /// Die obere Schicht einer beendeten Wegwerf-Sandbox, deren Änderungen
    /// auf den Menschen warten (HUM-350). Höchstens eine; ein neuer Start
    /// mit wartenden Änderungen wird abgelehnt.
    disposable: Mutex<Option<crate::disposable::Waiting>>,
    /// Das Backend, das Plan und Start nehmen, statt es auf dem System zu
    /// suchen ([`SandboxPorts::backend`]).
    backend: Option<Backend>,
    /// Wie das Terminal reist ([`SandboxPorts::terminal`]).
    terminal: TerminalTransport,
    /// Die Ziehen eines Abbilds, die gerade laufen, nach ihrer Kennung
    /// (HUM-457); `cancel_image_pull` bricht über sie ab.
    image_pulls: crate::image_pulls::ImagePulls,
    /// Das Projekt des letzten Starts im Register (HUM-532); `Projects.list`
    /// nennt daran die laufende Sitzung und wartende Änderungen.
    project: Mutex<Option<humanitl_core::ProjectId>>,
    /// Die Agenten, deren Rezept ein Wartungslauf nimmt (HUM-563,
    /// [`SandboxPorts::depot_agents`]).
    depot_agents: &'static [humanitl_sandbox::agent::depot::KnownAgent],
    /// Der letzte Wartungslauf je Agent in diesem Daemon (HUM-563): läuft,
    /// fertig oder gescheitert, mit seinen Befunden. `Agents` nennt ihn.
    maintenance: Mutex<BTreeMap<String, v1::AgentMaintenance>>,
    /// Das Ende der Ausgabe des letzten Laufs je Agent, der eines behält
    /// (Installation und Update, GitHub #188); seine letzte Zeile ist der
    /// Fortschritt eines laufenden (`AgentMaintenance.progress`, GitHub #231).
    run_tails: Mutex<BTreeMap<String, Arc<Mutex<humanitl_sandbox::agent::depot::RunTail>>>>,
    /// Der Schritt des letzten Installations- oder Updatelaufs je Agent
    /// (GitHub #247): `run_installer` ab dem Start, dann die Schritte der
    /// Übernahme. Ein laufender nennt ihn als `AgentMaintenance.step`; ein
    /// Lauf ohne Schritt (Anmeldung, Konfiguration) nimmt ihn heraus.
    run_steps: Mutex<BTreeMap<String, humanitl_sandbox::agent::depot::RunStep>>,
    /// Where the running maintenance run of each agent stands between its
    /// sandbox and its takeover (GitHub #236): cancelled by a person, or
    /// being taken over. Changed only under the lock of
    /// [`Inner::maintenance`], taken first, so a cancel and the start of a
    /// takeover never cross. A new run of the agent clears it.
    run_phases: Mutex<BTreeMap<String, maintenance::RunPhase>>,
    /// The automatic update that holds the start slot now (GitHub #203); a
    /// person's start pre-empts it ([`Inner::preempt_automatic`]).
    automatic: Mutex<Option<maintenance::AutoUpdateRun>>,
    /// Die abgelehnten Rückschriften der Zugangsdatei je Agent, bis zur
    /// nächsten Übernahme (HUM-520); `Agents` nennt sie im Status.
    writeback_refusals: account::Refusals,
    /// Die Herkunft jedes Werts der Konfiguration, die ein Start für seine
    /// Sitzung veröffentlicht hat (GitHub #144); daraus liest der Status die
    /// Ebene eines Werts. Neben [`Inner::config`] gesetzt.
    origins: RwLock<Arc<status_facts::SessionOrigins>>,
    /// Was der Status einer Sitzung aus ihrem Plan liest, gemerkt je
    /// [`Inner::generation`] (GitHub #144): Der Plan liest Profile von der
    /// Platte und wird nur neu gebaut, wenn sich die Sitzung ändert.
    status_cache: Mutex<Option<status_facts::Cached>>,
}

/// Woran der Dienst hängt, wenn eine Sitzung startet.
///
/// Beide sind wahlfrei, weil beide fehlen dürfen: Im Fake-Modus und in Tests
/// gibt es keinen Regelspeicher und keinen laufenden Proxy, und ein Start
/// bleibt dort ein Start ohne Wirkung auf sie. Sie stehen zusammen in einem
/// Typ und nicht als zwei Argumente, damit ein dritter Anschluss die Signatur
/// nicht wieder ändert.
#[derive(Debug, Clone, Default)]
pub struct SandboxPorts {
    /// Der Regelspeicher, dessen mitgelieferte Gruppe ein Start ersetzt: die
    /// Durchreiche zum Sprachmodell dieser Sitzung und die Regeln ihrer
    /// Profile.
    pub rules: Option<Arc<RulesStore>>,
    /// Der Stand, den Proxy und Meta-Endpunkt lesen: Frage-Modus, Haltefrist
    /// und Sprachmodell.
    pub settings: Option<Arc<SessionSettings>>,
    /// Woher die Hinweiszeilen im Terminal kommen: der Ereignisstrom und die
    /// Registry, aus der sich ein gehaltener Fluss auflösen lässt (HUM-042).
    ///
    /// Ohne diesen Anschluss läuft die Sitzung ohne Hinweise. Das ist der
    /// Fall im Fake-Modus und in Tests; ein Daemon mit Proxy hat beide.
    pub notices: Option<HeldNotices>,
    /// Wohin die Zusammenfassung eines Laufs geht (HUM-043).
    ///
    /// Ohne Aufzeichnung entsteht sie trotzdem und reist als Ereignis; nur
    /// `GetSessionSummary` findet sie später nicht mehr.
    pub recorder: Option<Recorder>,
    /// Wo der Zugangsschlüssel des Modells liegt (HUM-140). Ohne Angabe der
    /// Speicher der Pfade des Resolvers; Tests setzen eine Attrappe ein.
    pub keys: Option<KeyStore>,
    /// Das Backend, mit dem Plan und Start laufen, statt es auf dem System
    /// zu suchen (HUM-435). Ohne Angabe sucht der Dienst es wie immer.
    ///
    /// Gesetzt wird es nur von der Escape-Suite, damit ESC-5 das Terminal
    /// einer Stufe prüfen kann, die noch nicht zugelassen ist; der Daemon
    /// setzt es nie. Die Wahl aus `sandbox.backend` gilt trotzdem: Ein Start
    /// mit einem anderen Backend als dem gewählten scheitert, und Untergrenze
    /// und Sandbox-Profil prüft [`humanitl_sandbox::choose_backend`] wie
    /// sonst. Übergangen wird allein `SANDBOX_048`, und nur für genau das
    /// Backend, das die Konfiguration nennt. Ein nicht zugelassenes Backend
    /// lässt sich außerhalb der Suite gar nicht bauen
    /// (`humanitl_sandbox::UNADMITTED_BACKENDS_BUILT`).
    pub backend: Option<Backend>,
    /// Wie das Terminal reist (HUM-443). Die Vorgabe ist der Deskriptor;
    /// den Strom setzen die Terminal-Tests, damit beide Modi dieselben
    /// Prüfungen bestehen, und die Kernel-Stufe kennt nur ihn.
    pub terminal: TerminalTransport,
    /// Die Sperre der Quelle der Agenten durch eine Firmenvorgabe (HUM-518).
    /// Ohne Angabe [`SourceLock::of_policy`]; die Tests setzen sie, bis es
    /// die Vorgabedatei gibt.
    pub source_lock: Option<SourceLock>,
    /// Der Kanal vom Backend in den Ereignisstrom der Sitzung (HUM-477):
    /// Jeder Start gibt ihn dem Backend mit ([`LaunchOptions::notices`]),
    /// und der Daemon schreibt, was darüber kommt, ins Audit-Log. Ohne
    /// diesen Anschluss meldet das Backend nichts; so im Fake-Modus und in
    /// den meisten Tests.
    pub sandbox_notices: Option<SandboxNoticeSink>,
    /// Die Agenten, deren Installationsrezept ein Wartungslauf nimmt
    /// (HUM-563). Ohne Angabe [`humanitl_sandbox::agent::depot::known_agents`]; die
    /// Ende-zu-Ende-Tests setzen ein Rezept, das von einem Stellvertreter
    /// lädt statt vom Anbieter.
    pub depot_agents: Option<&'static [humanitl_sandbox::agent::depot::KnownAgent]>,
}

impl SandboxPorts {
    /// Ohne Anschlüsse: ein Dienst, dessen Start nichts außerhalb der Sandbox
    /// ändert.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Dieselben Anschlüsse mit einem Regelspeicher.
    #[must_use]
    pub fn with_rules(mut self, rules: Arc<RulesStore>) -> Self {
        self.rules = Some(rules);
        self
    }

    /// Dieselben Anschlüsse mit dem Stand der Sitzung.
    #[must_use]
    pub fn with_settings(mut self, settings: Arc<SessionSettings>) -> Self {
        self.settings = Some(settings);
        self
    }

    /// Dieselben Anschlüsse mit der Quelle der Terminal-Hinweise.
    #[must_use]
    pub fn with_notices(mut self, notices: HeldNotices) -> Self {
        self.notices = Some(notices);
        self
    }

    /// Dieselben Anschlüsse mit der Aufzeichnung, in der die Zusammenfassung
    /// eines Laufs liegen bleibt (HUM-043).
    #[must_use]
    pub fn with_recorder(mut self, recorder: Recorder) -> Self {
        self.recorder = Some(recorder);
        self
    }

    /// Dieselben Anschlüsse mit diesem Speicher für den Zugangsschlüssel.
    #[must_use]
    pub fn with_keys(mut self, keys: KeyStore) -> Self {
        self.keys = Some(keys);
        self
    }

    /// Dieselben Anschlüsse mit diesem Backend (HUM-435, nur die
    /// Escape-Suite; siehe [`SandboxPorts::backend`]).
    #[must_use]
    pub fn with_backend(mut self, backend: Backend) -> Self {
        self.backend = Some(backend);
        self
    }

    /// Dieselben Anschlüsse mit diesem Weg des Terminals
    /// ([`SandboxPorts::terminal`]).
    #[must_use]
    pub fn with_terminal(mut self, terminal: TerminalTransport) -> Self {
        self.terminal = terminal;
        self
    }

    /// Dieselben Anschlüsse mit dieser Sperre der Quelle
    /// ([`SandboxPorts::source_lock`]).
    #[must_use]
    pub fn with_source_lock(mut self, lock: SourceLock) -> Self {
        self.source_lock = Some(lock);
        self
    }

    /// Dieselben Anschlüsse mit diesem Kanal in den Ereignisstrom
    /// ([`SandboxPorts::sandbox_notices`], HUM-477).
    #[must_use]
    pub fn with_sandbox_notices(mut self, sink: SandboxNoticeSink) -> Self {
        self.sandbox_notices = Some(sink);
        self
    }

    /// Dieselben Anschlüsse mit diesen Agenten für Wartungsläufe
    /// ([`SandboxPorts::depot_agents`], HUM-563).
    #[must_use]
    pub fn with_depot_agents(
        mut self,
        agents: &'static [humanitl_sandbox::agent::depot::KnownAgent],
    ) -> Self {
        self.depot_agents = Some(agents);
        self
    }
}

impl SandboxService {
    /// Der Dienst für die Sitzung [`session`](SessionId).
    ///
    /// Der Resolver ersetzt die eingefrorene [`Config`] der ersten Fassung:
    /// Jeder Start löst für seine Sitzung neu auf, sonst hätten `--profile`,
    /// `--ask` und `--llm` keinen Weg in den Daemon.
    #[must_use]
    pub fn new(resolver: SessionResolver, session: SessionId, ports: SandboxPorts) -> Self {
        let paths = resolver.paths().clone();
        let config = Arc::new(resolver.base().config.clone());
        let keys = ports.keys.unwrap_or_else(|| KeyStore::for_paths(&paths));
        let credential_keys =
            humanitl_sandbox::agent::depot::seal::CredentialKeys::new(keys.clone())
                .with_setting(crate::agents::setting(&paths));
        let egress = crate::egress::route(&config.egress);
        let source_lock = ports
            .source_lock
            .unwrap_or_else(|| SourceLock::of_policy(&paths));
        // Arbeitsordner des Agent-Depots, deren Sitzung einen Absturz nicht
        // überlebt hat, gehen beim Start des Dienstes (HUM-518).
        humanitl_sandbox::agent::depot::scratch::sweep_stale(&paths.agent_scratch_dir());
        Self {
            inner: Arc::new(Inner {
                source_lock,
                egress,
                config: RwLock::new(config),
                session_config: std::sync::atomic::AtomicBool::new(false),
                generation: std::sync::atomic::AtomicU64::new(0),
                resolver,
                paths,
                session,
                running: Mutex::new(None),
                stopped_by: Mutex::new(None),
                pending: Mutex::new(Pending::default()),
                rules: ports.rules,
                settings: ports.settings,
                notices: ports.notices,
                sandbox_notices: ports.sandbox_notices,
                recorder: ports.recorder,
                credential_keys,
                keys,
                leaving: std::sync::atomic::AtomicBool::new(false),
                retired: tokio::sync::watch::Sender::new(false),
                llm_reach: LlmReach::default(),
                disposable: Mutex::new(None),
                backend: ports.backend,
                terminal: ports.terminal,
                image_pulls: crate::image_pulls::ImagePulls::default(),
                project: Mutex::new(None),
                depot_agents: ports
                    .depot_agents
                    .unwrap_or(humanitl_sandbox::agent::depot::known_agents()),
                maintenance: Mutex::new(BTreeMap::new()),
                run_tails: Mutex::new(BTreeMap::new()),
                run_steps: Mutex::new(BTreeMap::new()),
                run_phases: Mutex::new(BTreeMap::new()),
                automatic: Mutex::new(None),
                writeback_refusals: Arc::default(),
                origins: RwLock::new(Arc::default()),
                status_cache: Mutex::new(None),
            }),
        }
    }

    /// Das Terminal der laufenden Sitzung.
    ///
    /// `sandbox_id` ist leer („die Sitzung, die läuft") oder nennt genau sie;
    /// ein Daemon führt eine. Jede andere Kennung ist eine Anfrage nach einer
    /// Sitzung, die es hier nicht gibt.
    ///
    /// # Errors
    ///
    /// `IPC_006`, wenn keine Sitzung läuft oder eine andere gemeint ist —
    /// derselbe Befund, mit dem `Sandbox` antwortet, wenn dieser Daemon keine
    /// Sandbox hat.
    pub fn terminal(&self, sandbox_id: &str) -> Result<TerminalHub, Diagnostic> {
        self.inner.terminal(sandbox_id)
    }

    /// Die Sperre der Quelle der Agenten, mit der dieser Dienst startet
    /// (HUM-518); `Agents` und `SetConfig` lehnen mit derselben ab.
    #[must_use]
    pub fn source_lock(&self) -> SourceLock {
        self.inner.source_lock.clone()
    }

    /// Whether a start could be claimed now (HUM-521): no session runs, no
    /// start is being claimed, the daemon is not leaving. The same question
    /// `claim_start` asks, without claiming; `Agents` offers its runs only
    /// then.
    #[must_use]
    pub fn can_start(&self) -> bool {
        !(lock(&self.inner.pending).claimed || self.inner.is_running() || self.inner.is_leaving())
    }

    /// Der Schlüssel der verschlüsselten Zugangsdateien (HUM-523), mit dem
    /// Speicher dieses Dienstes; `Agents.set_encryption` schaltet mit ihm.
    #[must_use]
    pub fn credential_keys(&self) -> humanitl_sandbox::agent::depot::seal::CredentialKeys {
        self.inner.credential_keys.clone()
    }

    /// Der Agent, dessen Depot die laufende Sitzung eingehängt hat
    /// (HUM-518), oder dessen Wartungslauf gerade geht, bis zur Übernahme
    /// (HUM-563); `None` ohne beides. `agents remove` lehnt dann ab.
    #[must_use]
    pub fn depot_in_use(&self) -> Option<String> {
        lock(&self.inner.running)
            .as_ref()
            .filter(|running| running.handle.try_wait().is_none())
            .and_then(|running| running.depot_agent.clone())
            .or_else(|| maintenance::running_agent(&lock(&self.inner.maintenance)))
    }

    /// Das Backend, das das Sandbox-Profil mit diesem Namen verlangt
    /// (`[sandbox] backend`, `auto` für keines), gesucht wie beim Start
    /// (HUM-432, für `SandboxBackends`). Blockierend: liest eine Datei.
    ///
    /// # Errors
    ///
    /// `CONFIG_001` oder `CONFIG_003`, wenn es das Profil nicht gibt oder
    /// sich nicht lesen lässt.
    pub fn profile_backend(&self, name: &str) -> Result<String, Diagnostic> {
        self.inner.profile_backend(name)
    }

    /// Die Gruppe `sandbox` und die Anforderung des Sandbox-Profils, die ein
    /// Start mit diesem Plan bekäme (HUM-440, für `SandboxBackends` mit
    /// Plan). Blockierend: liest Konfiguration und Profil.
    ///
    /// Dieselbe Auflösung wie der Schnappschuss eines `Plan`
    /// (`Inner::plan_config`): Projekt-Profil des Ordners, Profil der
    /// Sitzung und `Plan.backend`, und während eine Sitzung läuft deren
    /// Konfiguration. Der Wunsch wird wie dort geprüft, aber nicht gemerkt.
    /// Ein Sandbox-Profil, das sich nicht lesen lässt, verlangt kein Backend,
    /// wie in der Liste ohne Plan: Den Befund dazu nennt der Plan.
    ///
    /// # Errors
    ///
    /// Die Befunde des Plans: `CONFIG_001` und `CONFIG_003` für Profil der
    /// Sitzung und Backend, `CONFIG_003` für einen Profilnamen, der keiner
    /// ist, `SANDBOX_006` für einen Ordner, der kein Projekt sein darf.
    pub fn plan_sandbox(
        &self,
        plan: &v1::sandbox_request::Plan,
    ) -> Result<(humanitl_config::SandboxRef, String), Diagnostic> {
        self.inner.plan_sandbox(plan)
    }

    /// Das Terminal, das ein `Open` meint: mit `shell_id` das einer weiteren
    /// Shell (HUM-299), sonst das des Agenten.
    ///
    /// # Errors
    ///
    /// `IPC_006` wie [`SandboxService::terminal`], und für eine Kennung,
    /// unter der keine Shell (mehr) lebt.
    pub fn terminal_for(&self, open: &v1::terminal_input::Open) -> Result<TerminalHub, Diagnostic> {
        let hub = self.inner.terminal(&open.sandbox_id)?;
        let wanted = open.shell_id.trim();
        if wanted.is_empty() {
            return Ok(hub);
        }
        let Some(shells) = self.inner.running_shells() else {
            return Err(crate::exec::no_such_shell(wanted, hub.sandbox(), &[]));
        };
        shells
            .get(wanted)
            .ok_or_else(|| crate::exec::no_such_shell(wanted, hub.sandbox(), &shells.ids()))
    }

    /// Öffnet eine weitere Shell in der laufenden Sandbox (HUM-299).
    ///
    /// Die Shell bekommt ein Terminal wie das des Agenten und, wie dieses,
    /// die Hinweiszeilen zu gehaltenen Flüssen. Ihr Leser läuft, bis sie
    /// endet; dann nimmt er ihr Terminal aus der Ablage.
    ///
    /// # Errors
    ///
    /// `IPC_006`, wenn keine Sitzung läuft oder eine andere gemeint ist;
    /// `TERM_002`, wenn die Sandbox keine Tür hat, beendet ist, schon vier
    /// weitere Shells offen sind oder der Shim ablehnt.
    pub async fn exec(&self, request: v1::ExecRequest) -> Result<v1::ExecResponse, Diagnostic> {
        let inner = Arc::clone(&self.inner);
        let opened = tokio::task::spawn_blocking(move || inner.open_shell(&request))
            .await
            .map_err(|err| {
                Diagnostic::builder(codes::TERM_002, Severity::Error)
                    .why(format!("opening the shell did not finish: {err}"))
                    .build()
            })??;
        let response = opened.response.clone();
        let notices = self
            .inner
            .notices
            .clone()
            .map(|notices| tokio::spawn(notices.run(opened.hub.clone())));
        tokio::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || opened.run()).await;
            if let Some(task) = notices {
                task.abort();
            }
        });
        Ok(response)
    }

    /// Beendet die laufende Sandbox dieser Sitzung, mit Frist, und sagt, was
    /// es dazu gebraucht hat.
    ///
    /// Das ist der Abschied des Daemons (HUM-142): Er geht denselben Weg wie
    /// `Sandbox(Stop)` — `SIGTERM`, nach [`KILL_GRACE`] `SIGKILL` —, nur ohne
    /// Ereignisstrom, weil ihm niemand mehr zuhört. Die Reihenfolge ist
    /// festgelegt: **erst das Kind, dann der eigene Abschied.** Das Backend
    /// startet mit `--die-with-parent`; ein Daemon, der zuerst geht, ließe ein
    /// Kind zurück, das an ihm hing.
    ///
    /// Blockierend und nach oben beschränkt: zweimal [`KILL_GRACE`], also
    /// höchstens zehn Sekunden. Läuft keine Sandbox, geschieht nichts.
    ///
    /// Zurück kommt ein `SANDBOX_029`, wenn `SIGTERM` nicht gereicht hat oder
    /// der Prozess auch nach `SIGKILL` nicht eingesammelt war; sonst `None`.
    /// Der Aufrufer protokolliert ihn — ein Abschied, den niemand nennt, ist
    /// derselbe Hänger ohne Meldung wie vorher, nur kürzer.
    #[must_use]
    pub fn shutdown(&self) -> Option<Diagnostic> {
        self.inner.shutdown()
    }

    /// Schiebt den Riegel vor, ohne schon zu beenden (HUM-142).
    ///
    /// Ab hier bekommt kein `Start` mehr einen Anspruch: Eine Sandbox, die
    /// jetzt noch anfinge, bekäme keinen geordneten Abschied mehr, sondern nur
    /// das `SIGKILL`, das `--die-with-parent` an das Ende des Daemons hängt.
    ///
    /// Der Riegel gehört an das Signal und nicht in den Abschied selbst:
    /// Zwischen dem Signal und dem ersten Griff von [`SandboxService::shutdown`]
    /// läuft der Ausklang des gRPC-Dienstes, und eine Verbindung, die dort noch
    /// offen ist, könnte in genau dieser Lücke starten.
    ///
    /// Mehrfach zu rufen kostet nichts; [`SandboxService::shutdown`] setzt
    /// denselben Riegel noch einmal.
    pub fn begin_leaving(&self) {
        self.inner
            .leaving
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Ob der Abschied schon begonnen hat.
    ///
    /// Für den Aufrufer, der das Signal verdrahtet, und für seine Tests.
    #[must_use]
    pub fn is_leaving(&self) -> bool {
        self.inner.is_leaving()
    }

    /// Schiebt den Riegel vor, aber nur, wenn keine Sitzung läuft (HUM-284).
    ///
    /// Das ist der Abschied eines Daemons, dessen Programm ein Paket-Update
    /// ersetzt hat: Er geht, sobald niemand mehr in einer Sitzung arbeitet,
    /// und die Socket-Aktivierung startet bei der nächsten Verbindung das
    /// neue Programm. Eine Sitzung hält ihn, solange sie einen Anspruch oder
    /// ein Handle hat; auch eine, deren Agent sich beendet hat, denn ihr
    /// Terminal und ihre Zusammenfassung sieht ein Mensch noch an.
    ///
    /// Prüfen und Riegeln geschehen unter demselben Schloss, unter dem ein
    /// `Start` seinen Anspruch nimmt: Ein `Start`, der gleichzeitig anklopft,
    /// bekommt entweder seinen Anspruch, und dann geht der Daemon nicht, oder
    /// er findet den Riegel vor. Zurück kommt, ob der Riegel jetzt steht.
    #[must_use]
    pub fn retire_if_idle(&self) -> bool {
        self.inner.retire_if_idle()
    }

    /// Führt `work` nur aus, solange keine Sitzung die Sandbox hält oder
    /// startet, und hält während der Arbeit jeden neuen Start an derselben
    /// Stelle zurück wie [`SandboxService::retire_if_idle`] (HUM-289): Das
    /// Entfernen des aktiven Modellservers kann so nie zwischen die Auflösung
    /// eines Starts und dessen Sitzung geraten. `false`, wenn nicht
    /// ausgeführt.
    ///
    /// Blockiert, solange `work` läuft; ein Start wartet so lange.
    pub fn while_idle(&self, work: &mut dyn FnMut()) -> bool {
        self.inner.while_idle(work)
    }

    /// Wie [`SandboxService::while_idle`], aber nur ein Start mit Anspruch
    /// hält die Arbeit auf, eine laufende Sitzung nicht (HUM-289): Sie hat
    /// Konfiguration und Schlüssel schon, ein Start dagegen löst gerade auf
    /// und holt den Schlüssel erst noch.
    pub fn while_no_start(&self, work: &mut dyn FnMut()) -> bool {
        self.inner.while_no_start(work)
    }

    /// Wartet, bis [`SandboxService::retire_if_idle`] den Dienst ohne Sitzung
    /// verabschiedet hat (HUM-284), über `SandboxRequest.retire_if_idle` oder
    /// den Wächter über ein ersetztes Programm. Der Daemon wartet darauf neben
    /// `SIGTERM`; danach ist der Abschied derselbe.
    pub async fn retired(&self) {
        let mut retired = self.inner.retired.subscribe();
        let _ = retired.wait_for(|retired| *retired).await;
    }

    /// Der Ereignisstrom einer Sandbox-Operation.
    #[must_use]
    pub fn stream(&self, request: v1::SandboxRequest) -> BoxStream<v1::SandboxEvent> {
        use v1::sandbox_request::Op;

        let inner = Arc::clone(&self.inner);
        let (tx, rx) = mpsc::channel(EVENT_BUFFER);
        match request.op {
            Some(Op::Start(start)) => {
                // Auf dem Heap: Der Start trägt mehrere Momentaufnahmen und
                // liegt über der Grenze von `clippy::large_futures`.
                tokio::spawn(async move { Box::pin(inner.start(start, tx)).await });
            }
            Some(Op::Stop(())) => {
                tokio::spawn(async move { inner.stop(tx).await });
            }
            // Ein Schloss und ein Ereignis: Das blockiert nicht, und die
            // Antwort passt in den leeren Puffer (HUM-284).
            Some(Op::RetireIfIdle(())) => {
                let retired = inner.retire_if_idle();
                let _ = tx.try_send(retire_event(retired));
            }
            // Lesen heisst hier: ein Profil von der Platte lesen und eine
            // Kommandozeile bauen. Das ist blockierende Arbeit und gehoert
            // deshalb auf einen eigenen Faden, nicht in die Ereignisschleife.
            // Davor die gespeicherte Projektwahl wie beim Start (HUM-567):
            // `argv` für den eingestellten Ordner, `argv_plan` für den
            // Ordner und die Werte seines Plans.
            Some(Op::Argv(())) => {
                Inner::spawn_argv(inner, v1::sandbox_request::Plan::default(), tx);
            }
            Some(Op::ArgvPlan(plan)) => {
                Inner::spawn_argv(inner, plan, tx);
            }
            // Erst die gespeicherte Projektwahl des Ordners wie beim Start
            // (HUM-559): Sie liegt in der Aufzeichnung, die asynchron liest.
            Some(Op::Plan(plan)) => {
                tokio::spawn(async move {
                    let loaded = inner.plan_project_choice(&plan).await;
                    let _ = tokio::task::spawn_blocking(move || {
                        let choice = loaded.as_ref();
                        inner.snapshot_or_diagnostic_with(&plan, choice, &tx);
                    })
                    .await;
                });
            }
            // Die drei Garantien werden an der laufenden Sandbox gemessen.
            // Das ist blockierende Arbeit — der Bericht des Shims wird mit
            // Frist gelesen — und gehört deshalb auf einen eigenen Faden.
            Some(Op::IsolationCheck(())) => {
                tokio::task::spawn_blocking(move || inner.isolation_check(&tx));
            }
            // Die Wegwerf-Sandbox (HUM-350): Lesen, Prüfen und Schreiben im
            // Projekt sind blockierende Arbeit.
            Some(Op::Changes(())) => {
                tokio::task::spawn_blocking(move || inner.disposable_changes(&tx));
            }
            Some(Op::ApplyChanges(request)) => {
                tokio::task::spawn_blocking(move || inner.apply_changes(&request, &tx));
            }
            Some(Op::DiscardChanges(request)) => {
                tokio::task::spawn_blocking(move || inner.discard_changes(&request, &tx));
            }
            // Ziehen heisst: ein Programm starten und bis zu einer halben
            // Stunde warten (HUM-439).
            //
            // Angemeldet wird das Ziehen hier, bevor die Antwort auf den Aufruf
            // hinausgeht (HUM-457): Ein Client, der erst nach dieser Antwort
            // abbricht, wie die Kommandozeile, findet es dann sicher unter
            // seiner Kennung.
            Some(Op::ImagePull(request)) => {
                match crate::validate::pull_id(&request.pull_id)
                    .and_then(|id| inner.image_pulls.register(id))
                {
                    Ok(slot) => Inner::spawn_image_pull(inner, request, slot, tx),
                    Err(diagnostic) => {
                        let _ = tx.try_send(diagnostic_event(&diagnostic));
                    }
                }
            }
            // Die Konfiguration eines Starts auflösen, ohne etwas gelten zu
            // lassen (HUM-516): Dateien lesen, also auf einen eigenen Faden.
            // Erst der zuletzt benutzte Agent wie beim Start (GitHub #214):
            // Er liegt in der Aufzeichnung, die asynchron liest.
            Some(Op::CheckCloudInference(start)) => {
                tokio::spawn(async move {
                    let last_used = inner.last_used_agent().await;
                    let _ = tokio::task::spawn_blocking(move || {
                        let checked = last_used.and_then(|last_used| {
                            inner.check_cloud_inference(&start, last_used.as_deref())
                        });
                        let event = match checked {
                            Ok(cloud_inference) => v1::SandboxEvent {
                                event: Some(v1::sandbox_event::Event::CloudInferenceCheck(
                                    v1::sandbox_event::CloudInferenceCheck { cloud_inference },
                                )),
                            },
                            Err(diagnostic) => diagnostic_event(&diagnostic),
                        };
                        let _ = tx.blocking_send(event);
                    })
                    .await;
                });
            }
            // Eine Datei im Datenverzeichnis schreiben (HUM-516).
            Some(Op::AcknowledgeCloudInference(request)) => {
                tokio::task::spawn_blocking(move || {
                    let _ = tx.blocking_send(crate::cloud::acknowledge(&inner.paths, &request));
                });
            }
            // Der Abbruch wartet auf das Ende des Ziehens, nicht auf einen
            // Faden: Das Ziehen läuft auf seinem eigenen (HUM-457).
            Some(Op::CancelImagePull(request)) => {
                tokio::spawn(async move {
                    let event = inner.cancel_image_pull(&request).await;
                    let _ = tx.send(event).await;
                });
            }
            // `Sandbox{status}` ohne laufende Sandbox: aufgelöst ohne
            // zuletzt benutzten Agenten, ohne Ebene `agent.adapter` also mit
            // dem ersten bereiten, anders als ein `Plan` mit Ordner (GitHub
            // #214). Die Angleichung, samt gespeicherter Ordnerwahl in der
            // Frage nach der Cloud-Inferenz, ist ein eigenes Issue.
            _ => {
                tokio::task::spawn_blocking(move || {
                    inner.snapshot_or_diagnostic(&v1::sandbox_request::Plan::default(), &tx);
                });
            }
        }
        Box::pin(ReceiverStream::new(rx))
    }
}

impl Inner {
    /// Nimmt den Anspruch auf den nächsten Start, wenn er frei ist.
    ///
    /// Prüfen und Setzen geschehen unter demselben Schloss; deshalb gewinnt
    /// von zwei gleichzeitigen Startversuchen genau einer, und der andere
    /// bekommt `CLI_005`. Ein laufender Agent hält den Anspruch ebenso wie
    /// ein Start, der gerade erst beginnt.
    ///
    /// Dies und [`Inner::retire_if_idle`] sind die einzigen Stellen, an denen
    /// `pending` und `running` ineinander gehalten werden, und die Reihenfolge
    /// ist beide Male `pending` vor `running`. Jede andere Stelle nimmt sie
    /// nacheinander (`work_dir`, `work_mode`, `profile_name`), also gibt es
    /// keinen Weg, sie andersherum zu halten.
    fn claim_start(self: &Arc<Self>) -> Option<StartClaim> {
        let mut pending = lock(&self.pending);
        if pending.claimed || self.is_running() || self.is_leaving() {
            return None;
        }
        pending.claimed = true;
        // The slot still holds the previous session's configuration; until
        // this start publishes its own, a `Plan` resolves afresh.
        self.session_config
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.bump_generation();
        Some(StartClaim {
            inner: Arc::clone(self),
        })
    }

    /// Ob ein Start gerade seinen Anspruch hält. Nimmt nur `pending`.
    fn start_claimed(&self) -> bool {
        lock(&self.pending).claimed
    }

    /// Siehe [`SandboxService::retire_if_idle`].
    ///
    /// Dieselbe Reihenfolge der Schlösser wie in [`Inner::claim_start`]:
    /// `pending` vor `running`.
    fn while_no_start(&self, work: &mut dyn FnMut()) -> bool {
        let pending = lock(&self.pending);
        if pending.claimed {
            return false;
        }
        work();
        drop(pending);
        true
    }

    fn while_idle(&self, work: &mut dyn FnMut()) -> bool {
        let pending = lock(&self.pending);
        if pending.claimed || lock(&self.running).is_some() {
            return false;
        }
        work();
        drop(pending);
        true
    }

    fn retire_if_idle(&self) -> bool {
        let pending = lock(&self.pending);
        if self.is_leaving() {
            return true;
        }
        if pending.claimed || lock(&self.running).is_some() {
            return false;
        }
        // Wartende Änderungen einer Wegwerf-Sandbox halten den Daemon
        // (HUM-350): Sein Abschied verwürfe sie, und eine Paketaktualisierung
        // ist kein Grund dafür.
        if lock(&self.disposable).is_some() {
            return false;
        }
        self.leaving
            .store(true, std::sync::atomic::Ordering::SeqCst);
        drop(pending);
        self.retired.send_replace(true);
        true
    }

    /// Die Konfiguration, die gerade gilt.
    ///
    /// Ein Aufrufer nimmt sie einmal und liest daraus alles, was er braucht:
    /// Zwei Zugriffe in derselben Antwort könnten sonst zwei verschiedene
    /// Sitzungen zeigen, wenn dazwischen eine startet.
    fn config(&self) -> Arc<Config> {
        self.config.read().map_or_else(
            |poisoned| Arc::clone(&poisoned.into_inner()),
            |slot| Arc::clone(&slot),
        )
    }

    /// Das Backend, das das Sandbox-Profil mit diesem Namen verlangt
    /// ([`SandboxService::profile_backend`]).
    fn profile_backend(&self, name: &str) -> Result<String, Diagnostic> {
        let (path, _) = self.profile_path(name)?;
        Ok(SandboxProfile::load(&path)?.sandbox.backend)
    }

    /// Die Gruppe `sandbox` und die Anforderung des Sandbox-Profils eines
    /// Starts mit diesem Plan ([`SandboxService::plan_sandbox`]). Ein
    /// Sandbox-Profil, das sich nicht lesen lässt, verlangt hier kein
    /// Backend: Die Liste bleibt stehen, und den Befund nennt der Plan.
    fn plan_sandbox(
        &self,
        plan: &v1::sandbox_request::Plan,
    ) -> Result<(humanitl_config::SandboxRef, String), Diagnostic> {
        self.plan_sandbox_with(plan, ProfileRead::Tolerant, Ok(&NO_PROJECT))
    }

    /// [`Inner::plan_sandbox`] mit der Wahl, was ein Sandbox-Profil heißt,
    /// das sich nicht lesen lässt: [`ProfileRead::Tolerant`] verlangt dann
    /// kein Backend, [`ProfileRead::Strict`] gibt seinen Befund zurück, wie
    /// der Start ihn gäbe (HUM-500, für das Ziehen). `choice` ist die
    /// gespeicherte Projektwahl des Ordners ([`Inner::plan_project_choice`],
    /// HUM-567); eine, die nicht lud, ist der Befund.
    fn plan_sandbox_with(
        &self,
        plan: &v1::sandbox_request::Plan,
        read: ProfileRead,
        choice: ChoiceLoad<'_>,
    ) -> Result<(humanitl_config::SandboxRef, String), Diagnostic> {
        self.consistent_with(
            plan,
            choice,
            |config, refused| {
                if let Some(found) = refused {
                    return Err(found.clone());
                }
                let wish = self.plan_choice(config, plan)?;
                let name = self.profile_name(config, &self.staged(&wish), plan);
                let profile_backend = match (self.profile_backend(&name), read) {
                    (Ok(backend), _) => backend,
                    (Err(found), ProfileRead::Strict) => return Err(found),
                    (Err(_), ProfileRead::Tolerant) => humanitl_sandbox::AUTO_BACKEND.to_owned(),
                };
                Ok((config.sandbox.clone(), profile_backend))
            },
            drop,
        )
    }

    /// Der Plan eines Ziehens (HUM-567): Ein Ordner darin wählt Projekt-Profil
    /// und gespeicherte Projektwahl wie beim Start, und ein Ordner, den der
    /// Start ablehnt, hält auch das Ziehen auf (`SANDBOX_006`): Ein Ziehen
    /// für einen anderen Ordner träfe den Start nicht.
    ///
    /// Eine Ausnahme: Ein Ordner, der nur das aktuelle Verzeichnis des
    /// Aufrufers ist (`WorkDirSource::CurrentDir`), etwa das
    /// Heimatverzeichnis selbst, wählt kein Projekt. Die Kommandozeile
    /// schickt den Ordner, in dem `humanitl run` desselben Aufrufs startete,
    /// auch wenn niemand ihn genannt hat; ein Ziehen aus einem beliebigen
    /// Verzeichnis nimmt dann den eingestellten Ordner wie ohne Ordner, wie
    /// vor HUM-567. Blockierend: liest Konfiguration und Ordner.
    ///
    /// # Errors
    ///
    /// `SANDBOX_006` für einen genannten Ordner, den der Start ablehnt.
    fn pull_plan(
        &self,
        mut plan: v1::sandbox_request::Plan,
    ) -> Result<v1::sandbox_request::Plan, Diagnostic> {
        let dir = plan.work_dir.trim();
        if dir.is_empty() {
            return Ok(plan);
        }
        let from = crate::work_dir::source_from_proto(plan.work_dir_source.as_ref());
        let configured = self.resolver.stored_work_dir();
        match crate::work_dir::check_requested(
            &self.paths,
            configured.as_deref(),
            Path::new(dir),
            &from,
        ) {
            Ok(_) => Ok(plan),
            Err(_) if matches!(from, humanitl_sandbox::WorkDirSource::CurrentDir) => {
                plan.work_dir.clear();
                plan.work_dir_source = None;
                Ok(plan)
            }
            Err(refused) => Err(refused),
        }
    }

    /// Das Backend eines Ziehens (HUM-439, HUM-500).
    ///
    /// Das gesetzte ([`SandboxPorts::backend`], nur die Escape-Suite und
    /// Tests), sonst das, das ein Start bekäme: mit `plan` dieselbe Auflösung
    /// wie [`Inner::plan_sandbox`] samt `Plan.backend`, `Plan.cli_overrides`,
    /// der gespeicherten Projektwahl `choice` (HUM-567), Untergrenze,
    /// Zulassung und der Anforderung des Sandbox-Profils; ohne Plan
    /// `sandbox.backend` der Konfiguration auf der Platte, wie vor HUM-500.
    /// Gesucht wird wie beim Start über [`Backend::detect`], ohne Rückfall:
    /// Was die Suche ablehnt, zieht nicht.
    ///
    /// # Errors
    ///
    /// Die Befunde des Plans (`CONFIG_003` für ein Backend, das das Schema
    /// nicht kennt), des Sandbox-Profils (`CONFIG_001`, `CONFIG_003`), der Wahl (`SANDBOX_035`, `SANDBOX_036`, `SANDBOX_048`)
    /// und der Suche.
    fn pull_backend(
        &self,
        plan: Option<&v1::sandbox_request::Plan>,
        choice: ChoiceLoad<'_>,
    ) -> Result<Backend, Diagnostic> {
        if let Some(given) = &self.backend {
            return Ok(given.clone());
        }
        let (sandbox, profile_backend) = match plan {
            // Ein Sandbox-Profil, das sich nicht lesen lässt, hält das
            // Ziehen auf wie den Start: Seine Anforderung an das Backend ist
            // unbekannt, und ein Ziehen mit einem anderen Backend träfe den
            // Start nicht.
            Some(plan) => self.plan_sandbox_with(plan, ProfileRead::Strict, choice)?,
            // Wie eine Vorschau: die Konfiguration, wie sie jetzt auf der
            // Platte steht, damit ein eben gesetztes Abbild ohne Neustart
            // gilt.
            None => (
                self.plan_config(&v1::sandbox_request::Plan::default())
                    .0
                    .sandbox
                    .clone(),
                humanitl_sandbox::AUTO_BACKEND.to_owned(),
            ),
        };
        let choice = humanitl_sandbox::choose_backend(&sandbox, &profile_backend)?;
        Backend::detect(choice.name, self.paths.clone(), &sandbox)
    }

    /// The configuration a `Plan` or `Argv` answers from, taken once
    /// (HUM-277).
    ///
    /// While a session holds claim or handle and has published its
    /// configuration, that one: the snapshot shows what runs. Otherwise the
    /// configuration as it stands on disk now, so a value `SetConfig` or
    /// `LlmKey` wrote since the daemon started shows without a restart; a
    /// start that holds its claim but has not published yet resolves the
    /// same file. The whole snapshot is built from this one value, never from
    /// a second read of the slot, so endpoint and preview cannot come from two
    /// configurations.
    ///
    /// Since HUM-400 the fresh resolution is the one a start with this plan
    /// would get: the session profile (`Plan.session_profile`), the project
    /// profile of the plan's folder (or the stored one) and the server of the
    /// run (`Plan.llm_server`), so preview, `opencode.json`, endpoint and
    /// server all name the same saved server. Since HUM-440 the backend of
    /// the run (`Plan.backend`) joins them, as `sandbox.backend` in
    /// `Start.cli_overrides` would: choice, preflight and snapshot are the
    /// ones of a start on that backend. Since HUM-559 the session values of
    /// the run (`Plan.cli_overrides`) join them as `Start.cli_overrides`
    /// would, above all the floor `sandbox.min_isolation`, so a preview with
    /// a raised floor refuses with `SANDBOX_035` where the start does. A
    /// resolution that fails falls back to the slot; the second value is its
    /// diagnostic when the plan asked for a session profile, a backend or
    /// session values (`CONFIG_001` for a profile that does not exist,
    /// `CONFIG_003` for a backend the schema does not know or a path a
    /// session may not set), otherwise the start reports it itself.
    fn plan_config(&self, plan: &v1::sandbox_request::Plan) -> (Arc<Config>, Option<Diagnostic>) {
        self.plan_config_with(plan, Ok(&NO_PROJECT))
    }

    /// [`Inner::plan_config`] with the saved project choice of the plan's
    /// folder as the layer above the project profile and below the session
    /// values, as the start resolves it (HUM-559,
    /// [`Inner::plan_project_choice`]). A choice that did not load
    /// (`CONFIG_024`) is the diagnostic of the plan, as it stops the start;
    /// the configuration beside it is the one without the choice.
    fn plan_config_with(
        &self,
        plan: &v1::sandbox_request::Plan,
        choice: ChoiceLoad<'_>,
    ) -> (Arc<Config>, Option<Diagnostic>) {
        if self.holds_session_config() {
            return (self.config(), None);
        }
        let (choice, last_used, unloaded) = match choice {
            Ok(project) => (project.choice.as_ref(), project.last_used.as_deref(), None),
            Err(refusal) => (None, None, Some(refusal.clone())),
        };
        let project = self.plan_project(plan);
        let profile = non_empty(&plan.session_profile);
        // Unverändert wie in `Start.cli_overrides`: Nur der leere Text heißt
        // keine Wahl; ein Name mit Leerzeichen ist dort `CONFIG_003` und hier
        // ebenso.
        let backend = (!plan.backend.is_empty()).then(|| plan.backend.clone());
        // Die Werte der Sitzung wie in `session_request` beim Start
        // (HUM-559): derselbe getrimmte Pfad, derselbe ungetrimmte Wert.
        let overrides: Vec<(String, String)> = plan
            .cli_overrides
            .iter()
            .map(|entry| (entry.path.trim().to_owned(), entry.value.clone()))
            .collect();
        let asked = profile.is_some() || backend.is_some() || !overrides.is_empty();
        match self.resolver.resolve_plan(
            profile,
            project.as_deref(),
            non_empty(&plan.llm_server),
            backend,
            &overrides,
            choice,
        ) {
            Ok(mut now) => {
                // Der Agent, den der Start nähme (GitHub #214): Vorschau und
                // Start nennen denselben.
                self.pick_default_agent(&mut now, last_used);
                (Arc::new(now.config), unloaded)
            }
            Err(diagnostic) => {
                tracing::debug!(
                    code = %diagnostic.code,
                    why = %diagnostic.why,
                    "configuration not read afresh; the previous one answers"
                );
                (self.config(), unloaded.or(asked.then_some(diagnostic)))
            }
        }
    }

    /// The project folder a `Plan` names for its resolution: the folder of
    /// the request, else the one of the start that holds the claim. `None`
    /// leaves it to [`SessionResolver::stored_work_dir`], as
    /// [`SessionResolver::resolve_plan`] does.
    fn plan_project(&self, plan: &v1::sandbox_request::Plan) -> Option<PathBuf> {
        non_empty(&plan.work_dir).map(PathBuf::from).or_else(|| {
            lock(&self.pending)
                .starting_work_dir
                .as_ref()
                .map(|(dir, _)| dir.clone())
        })
    }

    /// Puts the configuration as it stands on disk into the slot, for the
    /// start that holds the claim (HUM-277).
    ///
    /// The check of the project directory in [`Inner::remember`] reads the
    /// slot; without this it would still see the configuration of the
    /// daemon's start. A handle whose agent has exited does not stop it: the
    /// claim was granted because nothing runs, and this start replaces that
    /// session ([`start_may_refresh`]). A resolution that fails keeps the
    /// slot, and the start reports it.
    fn refresh_for_start(&self) {
        if !start_may_refresh(&self.running_facts()) {
            return;
        }
        if let Ok(now) = self.resolver.current() {
            let mut slot = self.config.write().unwrap_or_else(PoisonError::into_inner);
            *slot = Arc::new(now.config);
        }
    }

    /// Prüft den Wunsch eines Starts und merkt ihn sich für diesen Start.
    ///
    /// Leere Felder ändern nichts: `Status` schickt einen leeren Wunsch und
    /// darf die Wahl nicht löschen. Ein Ordner gilt nur für den Start, der
    /// den Anspruch hält ([`Pending::starting_work_dir`], HUM-293).
    ///
    /// **Geprüft wird vor dem Merken, und gemerkt wird nur ein Wunsch, der
    /// ganz durchkommt.** Der Socket ist die Vertrauensgrenze, nicht die
    /// Oberfläche: Was hier hereinkommt, entscheidet, welches Profil die
    /// Sandbox stellt und welches Verzeichnis sie als `/work` sieht. Ein
    /// halb übernommener Wunsch hinterließe einen Zustand, den niemand
    /// gewählt hat.
    ///
    /// # Errors
    ///
    /// `CONFIG_003`, wenn der Profilname kein Name ist, `SANDBOX_006`, wenn
    /// das Verzeichnis keines ist, das ein Projekt sein darf.
    fn remember(&self, plan: &v1::sandbox_request::Plan) -> Result<Option<PathBuf>, Diagnostic> {
        self.remember_with(&self.config(), plan)
    }

    /// [`Inner::remember`] against this configuration.
    fn remember_with(
        &self,
        config: &Config,
        plan: &v1::sandbox_request::Plan,
    ) -> Result<Option<PathBuf>, Diagnostic> {
        let wish = self.plan_choice(config, plan)?;
        self.commit(&wish);
        let mut pending = lock(&self.pending);
        pending.starting_work_dir = wish.work_dir.clone().map(|dir| {
            (
                dir,
                wish.work_dir_source
                    .clone()
                    .unwrap_or(WorkDirSource::Request),
            )
        });
        drop(pending);
        Ok(wish.work_dir)
    }

    /// What this wish chooses, checked against `config`, without writing
    /// anything (HUM-277). Fields the wish leaves empty stay `None`.
    fn plan_choice(
        &self,
        config: &Config,
        plan: &v1::sandbox_request::Plan,
    ) -> Result<PlanChoice, Diagnostic> {
        let profile = match plan.profile.trim() {
            "" => None,
            name => {
                check_profile_name(name)?;
                Some(name.to_owned())
            }
        };
        let (work_dir, work_dir_source) = match plan.work_dir.trim() {
            "" => (None, None),
            dir => {
                let from = crate::work_dir::source_from_proto(plan.work_dir_source.as_ref());
                (
                    Some(self.check_work_dir(config, Path::new(dir), &from)?),
                    Some(from),
                )
            }
        };
        let work_mode = match plan.work_mode.trim().to_ascii_lowercase().as_str() {
            "ro" => Some(WorkMode::Ro),
            "rw" => Some(WorkMode::Rw),
            _ => None,
        };
        Ok(PlanChoice {
            profile,
            work_dir,
            work_dir_source,
            work_mode,
        })
    }

    /// Writes the profile and mode of a checked choice into `pending`, in
    /// one locked step. The folder of a choice is never kept (HUM-293); the
    /// caller carries the checked folder of **this** wish on, rather than
    /// fetching it from `pending` later, when another call could have put a
    /// different one there.
    fn commit(&self, wish: &PlanChoice) {
        let mut pending = lock(&self.pending);
        if let Some(profile) = &wish.profile {
            pending.profile = Some(profile.clone());
        }
        if let Some(mode) = wish.work_mode {
            pending.work_mode = Some(mode);
        }
    }

    /// The choices in `pending` now.
    fn pending_choice(&self) -> PlanChoice {
        let pending = lock(&self.pending);
        let (work_dir, work_dir_source) = pending
            .starting_work_dir
            .clone()
            .map_or((None, None), |(dir, from)| (Some(dir), Some(from)));
        PlanChoice {
            profile: pending.profile.clone(),
            work_dir,
            work_dir_source,
            work_mode: pending.work_mode,
        }
    }

    /// `pending` as it would stand after committing `wish`, without writing.
    fn staged(&self, wish: &PlanChoice) -> PlanChoice {
        let now = self.pending_choice();
        PlanChoice {
            profile: wish.profile.clone().or(now.profile),
            work_dir_source: if wish.work_dir.is_some() {
                wish.work_dir_source.clone()
            } else {
                now.work_dir_source
            },
            work_dir: wish.work_dir.clone().or(now.work_dir),
            work_mode: wish.work_mode.or(now.work_mode),
        }
    }

    /// Prüft ein Projektverzeichnis, das über die RPC hereinkommt, gegen
    /// `config` ([`crate::work_dir::check_requested`]). `from` ist die
    /// Quelle, die der Client nennt; sie steht in jedem Befund (HUM-293).
    ///
    /// # Errors
    ///
    /// `SANDBOX_006` mit dem Grund, in der Sprache des Nutzers.
    fn check_work_dir(
        &self,
        config: &Config,
        dir: &Path,
        from: &WorkDirSource,
    ) -> Result<PathBuf, Diagnostic> {
        crate::work_dir::check_requested(&self.paths, config.sandbox.work_dir.as_deref(), dir, from)
    }

    /// Der Schnappschuss zu diesem Wunsch, oder der Befund, der ihn verhindert.
    fn snapshot_or_diagnostic(
        &self,
        plan: &v1::sandbox_request::Plan,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        self.snapshot_or_diagnostic_with(plan, Ok(&NO_PROJECT), tx);
    }

    /// [`Inner::snapshot_or_diagnostic`] mit der Projektwahl des Ordners
    /// (HUM-559).
    fn snapshot_or_diagnostic_with(
        &self,
        plan: &v1::sandbox_request::Plan,
        choice: ChoiceLoad<'_>,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        for event in self.consistent_plan_with(plan, choice, || {}) {
            let _ = tx.blocking_send(event);
        }
    }

    /// Die gespeicherte Projektwahl des Ordners eines `Plan`, wie
    /// [`Inner::start_project`] sie für den Start lädt (HUM-559): Ohne sie
    /// zeigte die Vorschau eine Untergrenze, die der Start mit der Wahl
    /// darüber nicht hat.
    ///
    /// Der Ordner ist der, mit dem der Plan auflöst ([`Inner::plan_project`],
    /// sonst `sandbox.work_dir` der Konfiguration, wie sie jetzt auf der
    /// Platte steht, wie der Start nach `refresh_for_start`), ungeprüft wie
    /// in `plan_config`: Er wählt hier nur Zeile und Projekt-Profil; geprüft
    /// wird er im Plan danach und beim Start.
    ///
    /// Keine Wahl, solange eine Sitzung ihre Konfiguration veröffentlicht hat
    /// (dann antwortet deren Konfiguration), ohne Register, Ordner oder
    /// bekannten Ordner. Dazu der zuletzt benutzte Agent wie beim Start
    /// (GitHub #214), außer ohne Register und solange eine Sitzung ihre
    /// Konfiguration veröffentlicht hat.
    ///
    /// # Errors
    ///
    /// Wie der Start ([`Inner::project_in`]): `CONFIG_024` für eine
    /// gespeicherte Wahl, die nicht mehr lädt, und der Befund der
    /// Aufzeichnung. Der Plan scheitert dann wie der Start, statt ohne die
    /// Wahl eine schwächere Untergrenze zu zeigen.
    async fn plan_project_choice(
        &self,
        plan: &v1::sandbox_request::Plan,
    ) -> Result<PlanProject, Diagnostic> {
        if self.recorder.is_none() || self.holds_session_config() {
            return Ok(PlanProject::default());
        }
        let dir = self
            .plan_project(plan)
            .or_else(|| self.resolver.stored_work_dir())
            .filter(|dir| !dir.as_os_str().is_empty());
        match dir {
            Some(dir) => {
                let project = self.project_in(&dir).await?;
                Ok(PlanProject {
                    choice: project.choice,
                    last_used: project.last_agent,
                })
            }
            None => Ok(PlanProject {
                choice: None,
                last_used: self.last_used_agent().await?,
            }),
        }
    }

    /// The events of a `Plan`, built until claim, publication and handle held
    /// still (HUM-277).
    ///
    /// No build writes `pending`: each stages its choice and builds the
    /// snapshot from it, and only the answered build commits it. A directory
    /// one configuration allowed and the next refuses is never left for a
    /// later start to inherit, however many `Plan`s run at once.
    /// `between` runs after each build; tests use it to change the session at
    /// exactly that point.
    #[cfg(test)]
    fn consistent_plan(
        &self,
        plan: &v1::sandbox_request::Plan,
        between: impl FnMut(),
    ) -> Vec<v1::SandboxEvent> {
        self.consistent_plan_with(plan, Ok(&NO_PROJECT), between)
    }

    /// [`Inner::consistent_plan`] mit der Projektwahl des Ordners (HUM-559).
    fn consistent_plan_with(
        &self,
        plan: &v1::sandbox_request::Plan,
        choice: ChoiceLoad<'_>,
        mut between: impl FnMut(),
    ) -> Vec<v1::SandboxEvent> {
        let (events, wish) = self.consistent_with(
            plan,
            choice,
            |config, refused| {
                let built = self.plan_events(config, refused, plan);
                between();
                built
            },
            drop,
        );
        if let Some(wish) = wish {
            self.commit(&wish);
        }
        events
    }

    /// Builds with one configuration, and again when claim, publication or
    /// handle changed meanwhile (HUM-277).
    ///
    /// Without this a `Plan` could take its configuration before a start
    /// publishes and its running facts after: a new sandbox id beside the old
    /// endpoint. At most [`SNAPSHOT_ATTEMPTS`] builds; a daemon that changes
    /// its session that often answers with the last one.
    #[cfg(test)]
    fn consistent<T>(
        &self,
        plan: &v1::sandbox_request::Plan,
        build: impl FnMut(&Arc<Config>, Option<&Diagnostic>) -> T,
        discard: impl FnMut(T),
    ) -> T {
        self.consistent_with(plan, Ok(&NO_PROJECT), build, discard)
    }

    /// [`Inner::consistent`] with the project choice of the plan's folder
    /// (HUM-559).
    fn consistent_with<T>(
        &self,
        plan: &v1::sandbox_request::Plan,
        choice: ChoiceLoad<'_>,
        mut build: impl FnMut(&Arc<Config>, Option<&Diagnostic>) -> T,
        mut discard: impl FnMut(T),
    ) -> T {
        let mut attempt = 1;
        loop {
            let before = self.generation();
            let (config, refused) = self.plan_config_with(plan, choice);
            let answer = build(&config, refused.as_ref());
            if self.generation() == before || attempt >= SNAPSHOT_ATTEMPTS {
                return answer;
            }
            discard(answer);
            attempt += 1;
        }
    }

    fn generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn bump_generation(&self) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// The events of a `Plan`, from this one configuration.
    fn plan_events(
        &self,
        config: &Arc<Config>,
        refused: Option<&Diagnostic>,
        plan: &v1::sandbox_request::Plan,
    ) -> (Vec<v1::SandboxEvent>, Option<PlanChoice>) {
        let mut events = Vec::new();
        // Ein Profil der Sitzung, das sich nicht auflösen lässt (HUM-400):
        // derselbe Befund wie beim Start, und kein Schnappschuss, der ein
        // anderes Profil zeigte.
        let wish = match refused.map_or_else(
            || self.plan_choice(config, plan),
            |found| Err(found.clone()),
        ) {
            Ok(wish) => wish,
            Err(diagnostic) => {
                events.push(diagnostic_event(&diagnostic));
                // Der abgelehnte Wunsch steht in keiner Momentaufnahme: Sie zeigte
                // sonst das Verzeichnis, das gerade verweigert wurde.
                events.push(status_event(self.plan_failed_status(
                    config,
                    &self.pending_choice(),
                    &v1::sandbox_request::Plan::default(),
                    &diagnostic,
                )));
                return (events, None);
            }
        };
        let staged = self.staged(&wish);
        // Erst die Befunde, dann der Zustand: Der Client trägt die Befunde des
        // laufenden Vorgangs am Zustand mit, und einer, der nach dem Zustand
        // käme, stünde ohne ihn da.
        events.extend(self.preflight(config).iter().map(diagnostic_event));
        match self.snapshot_with_config(config, &staged, plan, None) {
            Ok(status) => events.push(status_event(status)),
            Err(diagnostic) => {
                events.push(diagnostic_event(&diagnostic));
                events.push(status_event(self.plan_failed_status(
                    config,
                    &staged,
                    plan,
                    &diagnostic,
                )));
            }
        }
        (events, Some(wish))
    }

    /// [`Inner::failed_status_with`] für einen `Plan` oder `Status`.
    ///
    /// Hält gerade ein Start seinen Anspruch und noch kein Handle, ist der
    /// Zustand `starting`, auch wenn der Plan dieses Aufrufers nicht aufgeht
    /// (HUM-284): Wer fragt, ob eine Sitzung läuft, darf in diesem Fenster
    /// nicht „keine" lesen. Der Start selbst meldet sein Scheitern weiter mit
    /// `failed` ([`Inner::failed_status`]).
    fn plan_failed_status(
        &self,
        config: &Config,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
        diagnostic: &Diagnostic,
    ) -> v1::sandbox_event::Status {
        let mut status = self.failed_status_with(config, choice, plan, diagnostic);
        if status.sandbox_id.is_empty() && self.start_claimed() {
            status.state = v1::SandboxState::Starting.into();
        }
        status
    }

    /// Was einem Start im Weg steht, bevor jemand ihn versucht.
    ///
    /// Heute genau eine Frage: Gibt es das Sandbox-Backend des Systems, und
    /// ist es neu genug (`Backend::detect`, `SANDBOX_001` bis `SANDBOX_003`)? Der
    /// Schnappschuss selbst kommt auch ohne `bwrap` zustande — er zeigt, was
    /// starten *würde* —, aber die Schaltfläche gehört dann aus, und der Grund
    /// dazu (`docs/UX.md` 5.3). Die drei Garantien prüft HUM-041, und sie
    /// lassen sich ohnehin erst an einer laufenden Sandbox prüfen.
    ///
    /// Gefragt wird das Backend, das `sandbox.backend` wählt (HUM-431). Was
    /// die Wahl selbst ablehnt (`SANDBOX_034` bis `SANDBOX_036`,
    /// `SANDBOX_048`), meldet der Schnappschuss, der daran scheitert; hier
    /// steht nur, was einem gebauten Backend auf diesem System fehlt, damit
    /// kein Befund zweimal kommt.
    fn preflight(&self, config: &Config) -> Vec<Diagnostic> {
        let Ok(choice) =
            humanitl_sandbox::choose_backend(&config.sandbox, humanitl_sandbox::AUTO_BACKEND)
        else {
            return Vec::new();
        };
        match Backend::detect(choice.name, self.paths.clone(), &config.sandbox) {
            Err(diagnostic)
                if Backend::fallback(choice.name, self.paths.clone(), &config.sandbox).is_ok() =>
            {
                vec![diagnostic]
            }
            Ok(_) | Err(_) => Vec::new(),
        }
    }

    /// `image_pull` (HUM-567): erst der Ordner des Plans
    /// ([`Inner::pull_plan`], Dateien, also auf einem eigenen Faden), dann
    /// die gespeicherte Projektwahl des Ordners wie beim Start
    /// ([`Inner::plan_project_choice`]), dann das Ziehen auf einem eigenen
    /// Faden ([`Inner::image_pull`]). Ein Ordner, den der Start ablehnt, ist
    /// der Befund, und nichts wird gezogen.
    fn spawn_image_pull(
        inner: Arc<Self>,
        mut request: v1::sandbox_request::ImagePull,
        slot: crate::image_pulls::PullSlot,
        tx: mpsc::Sender<v1::SandboxEvent>,
    ) {
        tokio::spawn(async move {
            if let Some(plan) = request.plan.take() {
                let folder_check = Arc::clone(&inner);
                let Ok(checked) =
                    tokio::task::spawn_blocking(move || folder_check.pull_plan(plan)).await
                else {
                    return;
                };
                match checked {
                    Ok(plan) => request.plan = Some(plan),
                    Err(refused) => {
                        drop(slot);
                        let _ = tx.send(diagnostic_event(&refused)).await;
                        return;
                    }
                }
            }
            let loaded = match request.plan.as_ref() {
                Some(plan) => inner.plan_project_choice(plan).await,
                None => Ok(PlanProject::default()),
            };
            let _ = tokio::task::spawn_blocking(move || {
                let choice = loaded.as_ref();
                inner.image_pull(&request, choice, slot, &tx);
            })
            .await;
        });
    }

    /// `argv` und `argv_plan` (HUM-567): erst die gespeicherte Projektwahl
    /// des Ordners wie für einen `Plan` ([`Inner::plan_project_choice`]),
    /// dann die Kommandozeile auf einem eigenen Faden ([`Inner::argv`]).
    fn spawn_argv(
        inner: Arc<Self>,
        plan: v1::sandbox_request::Plan,
        tx: mpsc::Sender<v1::SandboxEvent>,
    ) {
        tokio::spawn(async move {
            let loaded = inner.plan_project_choice(&plan).await;
            let _ = tokio::task::spawn_blocking(move || {
                let choice = loaded.as_ref();
                inner.argv(&plan, choice, &tx);
            })
            .await;
        });
    }

    /// Die Kommandozeile, Argument für Argument, als eigene Ereignisse.
    ///
    /// Aufgelöst wie ein `Plan` mit diesem Plan ([`Inner::consistent_with`]):
    /// Ordner, Profil, `Plan.backend`, `Plan.cli_overrides` und die
    /// gespeicherte Projektwahl `choice` (HUM-567). Eine Wahl, die nicht
    /// lud, und ein Wert, den der Start ablehnt, sind der Befund statt einer
    /// Zeile.
    fn argv(
        &self,
        plan: &v1::sandbox_request::Plan,
        choice: ChoiceLoad<'_>,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        match self.consistent_with(
            plan,
            choice,
            |config, refused| match refused {
                Some(diagnostic) => Err(diagnostic.clone()),
                None => self.prepare_keyed_with(
                    config,
                    &self.pending_choice(),
                    plan,
                    &[],
                    KeyNeed::Plan,
                ),
            },
            drop,
        ) {
            Ok(prepared) => {
                for arg in prepared.argv() {
                    let line = arg.to_string_lossy().into_owned();
                    if tx
                        .blocking_send(v1::SandboxEvent {
                            event: Some(v1::sandbox_event::Event::ArgvLine(line)),
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }
            Err(diagnostic) => {
                let _ = tx.blocking_send(diagnostic_event(&diagnostic));
            }
        }
    }

    /// Startet die Sandbox und meldet `starting`, dann `running`.
    ///
    /// Läuft schon eine, ist der Start keine Änderung: Der Strom meldet den
    /// laufenden Zustand und endet. Die Oberfläche schaltet die Schaltfläche
    /// ohnehin ab; ein Befund an dieser Stelle wäre ein Fehler ohne Ursache.
    ///
    /// **Die Reihenfolge ist eine Aussage.** Geprüft wird, bevor irgendetwas
    /// gilt: erst der Profilname und das Projektverzeichnis (der Socket ist
    /// die Vertrauensgrenze, `backlog/CONVENTIONS.md` 4.17), dann die
    /// Konfiguration dieser Sitzung. Erst wenn beides durchkommt, gelten die
    /// Regeln der Sitzung, ihre Haltefrist und ihre Durchreiche; ein halb
    /// übernommener Wunsch hinterließe einen Zustand, den niemand gewählt hat.
    /// Löst `project_id` eines Starts in den Ordner des Registers auf
    /// (HUM-537). Lehnt der Daemon ab, schickt er Befund und
    /// `Status(failed)` wie bei einem Ordner, den der Start ablehnt, und die
    /// Antwort ist `false`.
    async fn resolve_project_id_or_refuse(
        &self,
        start: &mut v1::sandbox_request::Start,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) -> bool {
        let Err(diagnostic) = self.resolve_project_id(start).await else {
            return true;
        };
        self.refuse_before_plan(&diagnostic, tx).await;
        false
    }

    /// Ein Start, den der Daemon ablehnt, bevor es einen Plan gibt: der
    /// Befund, dann `Status(failed)`.
    async fn refuse_before_plan(
        &self,
        diagnostic: &Diagnostic,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        let _ = tx.send(diagnostic_event(diagnostic)).await;
        let _ = tx
            .send(status_event(self.failed_status(
                &v1::sandbox_request::Plan::default(),
                diagnostic,
            )))
            .await;
    }

    async fn start(
        self: Arc<Self>,
        mut start: v1::sandbox_request::Start,
        tx: mpsc::Sender<v1::SandboxEvent>,
    ) {
        // Ein Projekt an seiner Kennung (HUM-537): erst der Ordner aus dem
        // Register, dann alles Weitere wie bei einem Start mit Ordner.
        if !self.resolve_project_id_or_refuse(&mut start, &tx).await {
            return;
        }
        let plan = plan_of(&start);
        // `direct` or `disposable` (HUM-350); a word that is neither ends the
        // start before it claims anything. The buffer is empty here.
        let Ok(mode) = crate::disposable::parse_mode(&start.sandbox_mode)
            .map_err(|diagnostic| tx.try_send(diagnostic_event(&diagnostic)))
        else {
            return;
        };
        // Der Anspruch zuerst, vor jeder Prüfung, die etwas merkt: Ein
        // zweiter Start soll `pending` nicht anfassen, während der erste
        // daraus seine Sitzung auflöst.
        // Ein automatisches Update weicht dem Start eines Menschen
        // (GitHub #203): es wird abgebrochen, nichts davon übernommen, und
        // die Sitzung startet mit der alten Version.
        let claim = match self.claim_start() {
            Some(claim) => Some(claim),
            None => self.preempt_automatic().await,
        };
        let Some(_claim) = claim else {
            // Der Befund zuerst, dann der Zustand. Die Oberfläche schaltet die
            // Schaltfläche ohnehin ab und sieht ihn selten; `humanitl run`
            // dagegen bekäme sonst nur einen laufenden Zustand ohne Ausgabe
            // und ohne Exit-Code und wüsste nicht, warum (HUM-067).
            let refused = if self.is_leaving() {
                leaving_daemon()
            } else {
                already_running(&self.running_facts())
            };
            let _ = tx.send(diagnostic_event(&refused)).await;
            let this = Arc::clone(&self);
            let plan = plan.clone();
            let tx = tx.clone();
            let _ =
                tokio::task::spawn_blocking(move || this.snapshot_or_diagnostic(&plan, &tx)).await;
            return;
        };

        // What `SetConfig` wrote since the daemon started counts for the
        // check of the project directory, too (HUM-277).
        {
            let this = Arc::clone(&self);
            let _ = tokio::task::spawn_blocking(move || this.refresh_for_start()).await;
        }
        let work_dir = match self.remember(&plan) {
            Ok(work_dir) => work_dir,
            Err(diagnostic) => {
                self.refuse_before_plan(&diagnostic, &tx).await;
                return;
            }
        };

        // Erst das Projekt (HUM-532), dann die Konfiguration der Sitzung.
        let Some(project) = self.settle_session(&start, work_dir, &plan, &tx).await else {
            return;
        };

        let starting = {
            let this = Arc::clone(&self);
            let plan = plan.clone();
            tokio::task::spawn_blocking(move || {
                this.snapshot_with(&plan, Some(v1::SandboxState::Starting))
            })
            .await
        };
        match starting {
            Ok(Ok(status)) => {
                if tx.send(status_event(status)).await.is_err() {
                    return;
                }
            }
            Ok(Err(diagnostic)) => {
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                let _ = tx
                    .send(status_event(self.failed_status(&plan, &diagnostic)))
                    .await;
                return;
            }
            Err(error) => {
                let diagnostic = joined_failed(&error);
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                return;
            }
        }

        // Der Zuhörer der Durchreiche vor dem Agenten, damit keine erste
        // Anfrage an ihm vorbeigeht (HUM-251).
        let llm = self.listen_llm();
        let this = Arc::clone(&self);
        let launch_plan = plan.clone();
        let command: Vec<OsString> = start.command.iter().map(OsString::from).collect();
        // Die Ausgabe des Agenten läuft über einen eigenen Kanal, nicht über
        // den gesammelten Puffer: Der Puffer gibt erst nach dem Ende etwas
        // heraus und ist gedeckelt, und ein Mensch, der `humanitl run` tippt,
        // will sehen, was gerade geschieht.
        let (output_tx, output_rx) = std::sync::mpsc::channel();
        let launched = tokio::task::spawn_blocking(move || {
            this.launch(&launch_plan, &command, mode, Some(output_tx))
        })
        .await;
        match launched {
            Ok(Ok(run)) => {
                // Die Befunde des Plans zuerst: eine aufgehobene Maske
                // (`SANDBOX_020`) und ein Kernel ohne `openat2`
                // (`SANDBOX_021`) gehören zu dem Lauf, der gerade beginnt, und
                // nicht hinter seine Ausgabe.
                for diagnostic in &run.warnings {
                    if tx.send(diagnostic_event(diagnostic)).await.is_err() {
                        break;
                    }
                }
                self.accompany(&plan, &project, run, output_rx, llm, &tx)
                    .await;
            }
            Ok(Err(diagnostic)) => {
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                let _ = tx
                    .send(status_event(self.failed_status(&plan, &diagnostic)))
                    .await;
            }
            Err(error) => {
                let diagnostic = joined_failed(&error);
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
            }
        }
    }

    /// Begleitet die gestartete Sitzung bis zum Ende des Agenten und danach
    /// bis zur Zusammenfassung.
    ///
    /// Die Reihenfolge ist eine Aussage: erst die Zeile für das Log, dann die
    /// drei Garantien (eine rote beendet die Sitzung hier), dann `running`,
    /// und erst danach die Ausgabe. Wer `running` sieht, hat die drei
    /// Ergebnisse schon gesehen.
    ///
    /// **Dies ist der Wach-Task auf den Lauf**, und es braucht keinen zweiten:
    /// [`SandboxService::stream`] startet [`Inner::start`] in einer eigenen
    /// Aufgabe, die nicht am Ereignisstrom des Clients hängt. Wer seinen Strom
    /// schließt, beendet damit weder das Lesen der Ausgabe
    /// ([`Inner::stream_output`] merkt es sich in `forward`) noch diese
    /// Aufgabe. Die Zusammenfassung entsteht deshalb auch dann, wenn niemand
    /// mehr zusieht, und sie entsteht auf **beiden** Wegen hinaus: nach einem
    /// gewöhnlichen Ende ebenso wie nach einer roten Garantie. Was der Agent in
    /// den Millisekunden bis zum `SIGKILL` geschrieben hat, gehört zu dem, was
    /// ein Mensch danach sehen muss.
    async fn accompany(
        self: &Arc<Self>,
        plan: &v1::sandbox_request::Plan,
        project: &project::StartProject,
        run: Launched,
        output: std::sync::mpsc::Receiver<humanitl_sandbox::OutputChunk>,
        llm: Option<LlmWatch>,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        let watch = run.watch;
        let sandbox = run.sandbox;
        let disposable = run.disposable;
        let work_dir = lock(&self.running)
            .as_ref()
            .map(|running| running.work_dir.clone());
        // Ein Rest aus einem Lauf ohne Zusammenfassung (Wartung des Depots)
        // gehört nicht zu diesem.
        lock(&self.stopped_by).take();
        self.attend(plan, Some(project), output, llm, tx).await;
        // Der Befund, an dem dieser Lauf beendet wurde, geht in die
        // Aufzeichnung, gleich ob noch jemand am Strom liest.
        let stopped = lock(&self.stopped_by)
            .take()
            .map(|diagnostic| humanitl_sandbox::StopFinding::of(&diagnostic));
        if let Some(mut waiting) = disposable {
            waiting.stopped_by = stopped;
            self.settle_disposable(waiting, tx).await;
        } else {
            let stopped = stopped.map(|finding| (finding, work_dir.unwrap_or_default()));
            self.summarize(watch, sandbox, stopped, tx).await;
        }
    }

    /// Nach dem Ende einer Wegwerf-Sandbox: die Grenze anhalten, die Schicht
    /// ablegen und die Änderungen einmal schicken, ohne dass ein Client
    /// fragen muss (HUM-350).
    async fn settle_disposable(
        self: &Arc<Self>,
        mut waiting: crate::disposable::Waiting,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        if let Some(guard) = waiting.guard.take() {
            guard.stop();
            if let Some(tripped) = guard.tripped() {
                let _ = tx.send(diagnostic_event(&tripped)).await;
            }
        }
        // Der Klon unter macOS geht aus der Reichweite der Sandbox, bevor
        // ihn jemand liest (HUM-374). Scheitert das, liest ihn niemand, und
        // der Mensch sieht warum.
        #[cfg(target_os = "macos")]
        if let Err(diagnostic) = waiting.layer.seal() {
            let _ = tx.send(diagnostic_event(&diagnostic)).await;
        }
        let this = Arc::clone(self);
        let listed = tokio::task::spawn_blocking(move || {
            let changes = waiting.changes();
            // Ein Lauf ohne Änderungen hinterlässt nichts zu entscheiden: Die
            // Schicht geht sofort, die Aufzeichnung sagt `no_changes`, und
            // der nächste Start mit der Vorgabe `auto` wartet auf nichts
            // (HUM-357).
            if let Ok(listed) = &changes
                && crate::disposable::nothing_to_decide(listed)
            {
                tracing::info!(
                    session = %this.session,
                    sandbox = %waiting.sandbox,
                    "a disposable sandbox ended without changes; its layer is gone"
                );
                return Err(this.drop_layer(waiting, crate::disposable::NO_CHANGES));
            }
            tracing::info!(
                session = %this.session,
                sandbox = %waiting.sandbox,
                layer = %waiting.layer.dir().display(),
                "the changes of a disposable sandbox wait for apply or discard"
            );
            *lock(&this.disposable) = Some(waiting);
            Ok(changes)
        })
        .await;
        let event = match listed {
            Ok(Ok(Ok(changes))) => v1::SandboxEvent {
                event: Some(v1::sandbox_event::Event::Changes(changes)),
            },
            Ok(Ok(Err(diagnostic)) | Err(Some(diagnostic))) => diagnostic_event(&diagnostic),
            // Nichts zu entscheiden und die Schicht ist weg: kein Panel.
            Ok(Err(None)) => return,
            Err(error) => diagnostic_event(&joined_failed(&error)),
        };
        let _ = tx.send(event).await;
    }

    /// Der Lauf selbst: Log-Zeile, Garantien, `running`, Ausgabe, Exit-Code.
    ///
    /// `llm` ist der Zuhörer der Durchreiche, angemeldet vor dem Start des
    /// Agenten; ein früher Ausstieg lässt ihn fallen, und das leert den Stand.
    ///
    /// Kein Schritt hier hängt daran, ob der Client seinen Strom noch liest:
    /// Garantien, Projektregister, `running` und das Lesen der Ausgabe laufen
    /// für einen geschlossenen Strom genauso, nur ohne Ereignisse.
    async fn attend(
        self: &Arc<Self>,
        plan: &v1::sandbox_request::Plan,
        project: Option<&project::StartProject>,
        output: std::sync::mpsc::Receiver<humanitl_sandbox::OutputChunk>,
        mut llm: Option<LlmWatch>,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        // Die Zeile, die der Log-Reiter zeigt. Der leere Zustand dort
        // verspricht sie („ein Start und ein Stopp schreiben je eine Zeile"),
        // also muss es sie geben; das Terminal des Agenten ist etwas anderes
        // und läuft über `Terminal`.
        if let Some(line) = self.started_line() {
            let _ = tx.send(log_event(line)).await;
        }
        if !self.check_isolation_or_kill(plan, tx).await {
            return;
        }
        // Der Ordner ist eingehängt: noch derselbe, und der Start steht im
        // Register, sonst endet die Sandbox hier (HUM-532). Ein Wartungslauf
        // des Depots hat kein Projekt (HUM-563).
        if let Some(project) = project
            && !self.settle_project(plan, project, tx).await
        {
            return;
        }
        let this = Arc::clone(self);
        let running_plan = plan.clone();
        let running = tokio::task::spawn_blocking(move || this.snapshot(&running_plan)).await;
        if let Ok(Ok(status)) = running {
            let _ = tx.send(status_event(status)).await;
        }
        // Das Terminal dieser Sitzung, und die Hinweise darin. Der Zuhörer der
        // Warteschlange wird hier angemeldet und nicht im Start-Faden: Er
        // gehört in die Ereignisschleife und nicht auf den blockierenden
        // Faden, der `bwrap` startet.
        let Ok(hub) = self.terminal("") else {
            // Zwischen Start und hier hat jemand die Sitzung beendet.
            return;
        };
        // Die Aufgabe hängt an der Warteschlange, und die lebt länger als
        // diese Sitzung. Ohne den Abbruch bliebe je beendeter Sitzung eine
        // Aufgabe stehen, die einen `TerminalHub` hält — und mit ihm den
        // `SandboxHandle` und die Herrscherseite des Pseudoterminals. Sie
        // könnte außerdem noch in den Ring einer Sitzung schreiben, die es
        // nicht mehr gibt.
        let notices = self
            .notices
            .clone()
            .map(|notices| tokio::spawn(notices.run(hub.clone())));
        let refusals = self.forward_refusals(tx);
        if let Some(llm) = llm.as_mut() {
            llm.run(plan, tx);
        }
        let first = self.stream_output(output, hub, tx).await;
        if let Some(task) = notices {
            task.abort();
        }
        // Vor dem Exit-Code: Ein Client, der beim Exit aufhört zu lesen, soll
        // die Zeile „LLM“ nicht rot stehen lassen (HUM-251).
        if let Some(llm) = llm {
            llm.finish(plan, tx).await;
        }
        // Der letzte Stand der verweigerten Versuche vor dem Exit-Code, damit
        // ein Client, der beim Exit aufhört zu lesen, ihn noch hat (HUM-138).
        if let Some(task) = refusals {
            let _ = tokio::time::timeout(REFUSALS_DRAIN + REFUSALS_POLL, task).await;
        }
        self.report_exit(&first, tx).await;
    }

    /// Prüft das Projekt dieses Starts ([`Inner::start_project`]), löst die
    /// Konfiguration der Sitzung mit seiner Projektwahl auf, sendet ihre
    /// Befunde und gibt das Projekt zurück, wenn der Start weitergehen darf.
    ///
    /// Auflösen liest Dateien und gehört deshalb auf einen eigenen Faden.
    async fn settle_session(
        self: &Arc<Self>,
        start: &v1::sandbox_request::Start,
        work_dir: Option<PathBuf>,
        plan: &v1::sandbox_request::Plan,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) -> Option<project::StartProject> {
        let mut project = self.project_or_refuse(plan, tx).await?;
        project.own_command = !start.command.is_empty();
        let this = Arc::clone(self);
        let wish = start.clone();
        let choice = project.choice.clone();
        let chosen = choice.clone();
        let last_agent = project.last_agent.clone();
        let last_used = last_agent.clone();
        let applied = tokio::task::spawn_blocking(move || {
            this.apply_session_with_choice(&wish, work_dir, chosen, last_used.as_deref())
        })
        .await;
        match applied {
            Ok(Ok(diagnostics)) => {
                for diagnostic in &diagnostics {
                    if tx.send(diagnostic_event(diagnostic)).await.is_err() {
                        return None;
                    }
                }
                Some(project)
            }
            Ok(Err(diagnostic)) => {
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                let mut failed = self.failed_status(plan, &diagnostic);
                // Nach `LLM_011` nennt der Schnappschuss, was zu bestätigen
                // ist (HUM-516): Ein Client, der den Hinweis übersprungen hat,
                // kann ihn so zeigen und es noch einmal versuchen.
                if diagnostic.code == humanitl_core::diagnostics::codes::LLM_011 {
                    let this = Arc::clone(self);
                    let wish = start.clone();
                    failed.cloud_inference = tokio::task::spawn_blocking(move || {
                        this.check_cloud_inference_with(&wish, choice, last_agent.as_deref())
                            .ok()
                            .flatten()
                    })
                    .await
                    .ok()
                    .flatten();
                }
                let _ = tx.send(status_event(failed)).await;
                None
            }
            Err(error) => {
                let diagnostic = joined_failed(&error);
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                None
            }
        }
    }

    /// Löst die Konfiguration dieser Sitzung auf und lässt sie gelten.
    ///
    /// Drei Dinge ändern sich damit für die Dauer der Sitzung, und alle drei
    /// hängen an derselben Auflösung:
    ///
    /// 1. **Die Konfiguration**, aus der Kommandozeile, Umgebung, Profilen und
    ///    `config.toml` (`backlog/CONVENTIONS.md` 4.23). Alles, was der Dienst
    ///    danach liest — Adapter, Befehl, Umgebung, Sprachmodell —, kommt aus
    ///    ihr.
    /// 2. **Die mitgelieferte Gruppe des Regelspeichers**: die Durchreiche zum
    ///    Sprachmodell dieser Sitzung und die Regeln ihrer Profile (Rang 4).
    ///    Ohne diesen Schritt brächte `--profile llm-only` seine Blockregel
    ///    nicht mit, und `--llm` zeigte auf ein Modell, zu dem keine
    ///    Durchreiche führt.
    /// 3. **Frage-Modus und Haltefrist**, die der Proxy je gehaltenem Fluss
    ///    liest, und der Endpunkt, den `http://humanitl.internal/` nennt.
    ///
    /// Zurück kommen die Befunde, die die Auflösung überlebt haben: ein
    /// verdecktes Profil, ein Projekt-Profil aus fremdem Besitz, eine
    /// Regeldatei, die sich nicht lesen ließ. Sie halten den Start nicht auf,
    /// aber sie werden gesagt.
    ///
    /// # Errors
    ///
    /// `CONFIG_001` bis `CONFIG_003`, wenn Profil, Frage-Modus oder ein
    /// Konfigurationswert des Clients nicht durchkommen.
    #[cfg(test)]
    fn apply_session(
        &self,
        start: &v1::sandbox_request::Start,
        work_dir: Option<PathBuf>,
    ) -> Result<Vec<Diagnostic>, Diagnostic> {
        self.apply_session_with_choice(start, work_dir, None, None)
    }

    /// [`Inner::apply_session`] mit der Projektwahl des Ordners als Ebene
    /// über dem Projekt-Profil (HUM-532) und dem Agenten des letzten Starts
    /// auf diesem Rechner (GitHub #200, [`Inner::resolve_start`]).
    fn apply_session_with_choice(
        &self,
        start: &v1::sandbox_request::Start,
        work_dir: Option<PathBuf>,
        choice: Option<humanitl_config::ProjectChoice>,
        last_used: Option<&str>,
    ) -> Result<Vec<Diagnostic>, Diagnostic> {
        let mut request = session_request(start, work_dir)?;
        request.project_choice = choice;
        let resolved = self.resolve_start(&request, last_used)?;
        // Geht die Inferenz an einen Anbieter außerhalb dieses Rechners, und
        // hat niemand diese Kombination bestätigt, startet nichts, bis der
        // Client den Hinweis gezeigt oder bestätigt hat (HUM-516). Entschieden
        // an der ganz aufgelösten Konfiguration, `--llm URL` eingeschlossen,
        // und vor allem, was die Sitzung gelten lässt. Mit `llm.cloud =
        // "block"` startet eine Inferenz hinaus gar nicht, auch nicht
        // bestätigt (`LLM_014`, GitHub #113).
        crate::cloud::gate(&self.paths, &resolved, start)?;
        self.apply_resolved(resolved)
    }

    /// `SandboxRequest.check_cloud_inference` (HUM-516): wohin die Inferenz
    /// eines Starts mit genau diesen Angaben ginge, aus derselben Auflösung
    /// wie [`Inner::apply_session`], ohne etwas gelten zu lassen oder zu
    /// merken. Der Ordner ist der der Anfrage, ungeprüft: Er wählt hier nur
    /// das Projekt-Profil; geprüft wird er beim Start.
    ///
    /// `last_used` ist der Agent des letzten Starts mit Agent auf diesem
    /// Rechner ([`Inner::last_used_agent`]): Ohne Ebene, die `agent.adapter`
    /// setzt, prüft die Frage den Agenten, den der Start nähme (GitHub
    /// #214), nicht den ersten des Registers.
    fn check_cloud_inference(
        &self,
        start: &v1::sandbox_request::Start,
        last_used: Option<&str>,
    ) -> Result<Option<v1::CloudInference>, Diagnostic> {
        self.check_cloud_inference_with(start, None, last_used)
    }

    /// [`Inner::check_cloud_inference`] mit der Projektwahl des Starts, der
    /// gerade an `LLM_011` scheiterte (HUM-532).
    fn check_cloud_inference_with(
        &self,
        start: &v1::sandbox_request::Start,
        choice: Option<humanitl_config::ProjectChoice>,
        last_used: Option<&str>,
    ) -> Result<Option<v1::CloudInference>, Diagnostic> {
        let work_dir = non_empty(&start.work_dir).map(PathBuf::from);
        let mut request = session_request(start, work_dir)?;
        request.project_choice = choice;
        let resolved = self.resolve_start(&request, last_used)?;
        // Unter der Sperre gibt es nichts zu bestätigen (GitHub #113): Der
        // Client bekommt `LLM_014` statt einer Frage, deren Antwort nichts
        // ändert.
        crate::cloud::lock(&resolved)?;
        Ok(crate::cloud::status(&self.paths, &resolved.config))
    }

    /// Die Auflösung eines Starts: wie [`SessionResolver::resolve`], und
    /// setzt keine Ebene `agent.adapter`, der Agent, den der Startvorschlag
    /// für denselben Ordner zeigte (GitHub #200): zuletzt benutzt, sonst der
    /// erste bereite. So startet `humanitl run`, ein bekannter Ordner ohne
    /// gespeicherte Wahl und ein Start über die Projekt-Kennung denselben
    /// Agenten, den `Projects.proposal` nennt. Ein Resolver mit festem
    /// Grundstand (Fake, Tests mit Konfiguration von Hand) bleibt, wie er
    /// ist.
    ///
    /// # Errors
    ///
    /// Die Befunde von [`SessionResolver::resolve`].
    fn resolve_start(
        &self,
        request: &SessionRequest,
        last_used: Option<&str>,
    ) -> Result<humanitl_config::Resolved, Diagnostic> {
        let mut resolved = self.resolver.resolve(request)?;
        self.pick_default_agent(&mut resolved, last_used);
        // Erst wenn der Agent feststeht: sein eigener Schlüssel vor
        // `llm.api_key_ref` (GitHub #199). Alles danach, Durchreiche,
        // Hinweis auf Cloud-Inferenz und Schlüssel, liest diese eine
        // Konfiguration.
        if let Some(notice) = with_own_key(&mut resolved.config) {
            resolved.diagnostics.push(notice);
        }
        Ok(resolved)
    }

    /// Setzt keine Ebene `agent.adapter`, den Agenten der Vorgabe ein, wie
    /// der Startvorschlag ihn wählt ([`crate::projects::proposal::default_agent`]):
    /// zuletzt benutzt, sonst der erste bereite. Start
    /// ([`Inner::resolve_start`]), Vorschau ([`Inner::plan_config_with`])
    /// und Frage nach der Cloud-Inferenz nehmen diese eine Stelle, damit sie
    /// denselben Agenten nennen (GitHub #200, #214). Ein Resolver mit festem
    /// Grundstand (Fake, Tests mit Konfiguration von Hand) bleibt, wie er
    /// ist.
    fn pick_default_agent(
        &self,
        resolved: &mut humanitl_config::Resolved,
        last_used: Option<&str>,
    ) {
        use crate::projects::proposal::{agents, default_agent};
        if !self.resolver.is_live() {
            return;
        }
        let facts = agents(&self.paths, &resolved.config, &self.source_lock);
        let pick = default_agent::pick(resolved, &facts, last_used);
        default_agent::apply(resolved, pick.as_ref());
    }

    /// Der zweite Teil von [`Inner::apply_session`]: Regeln, Haltung und
    /// Konfiguration der aufgelösten Sitzung gelten lassen.
    fn apply_resolved(
        &self,
        resolved: humanitl_config::Resolved,
    ) -> Result<Vec<Diagnostic>, Diagnostic> {
        // `upstream` reicht jede Anfrage ohne Regel an den Entscheidungs-
        // Proxy weiter (HUM-512). Die Prüfung beim Laden kennt nur
        // `egress.proxy` in `config.toml`; geht der laufende Daemon noch
        // direkt hinaus (die Einstellung wirkt erst nach seinem Neustart),
        // verließe eine solche Anfrage den Rechner ohne jede Entscheidung.
        if resolved.config.hold.ask_mode == AskMode::Upstream && self.egress.proxy.is_empty() {
            return Err(upstream_without_active_proxy());
        }
        let mut diagnostics = resolved.diagnostics.clone();

        if let Some(store) = self.rules.as_ref() {
            let (rules, found) = bundled_rules(&resolved.config, &resolved.profiles, self.session);
            diagnostics.extend(found);
            store.set_bundled(&rules.all());
            tracing::info!(
                session = %self.session,
                rules = rules.len(),
                profiles = resolved.profiles.len(),
                "session rules installed"
            );
        }
        // Was `--llm` aufmacht, wird gesagt, bevor der Agent läuft: Die
        // Durchreiche steht in Rang 1, wird nicht gehalten und überholt die
        // eigenen Block-Regeln des Nutzers. Geprüft wird ohne Auflösung — ein
        // Name verlässt den Rechner erst, wenn eine Anfrage freigegeben ist
        // (ADR-006).
        if let Some(endpoint) = resolved.config.llm.endpoint.as_ref()
            && let Some(diagnostic) = humanitl_proxy::not_private_by_name(endpoint)
        {
            diagnostics.push(diagnostic);
        }
        if let Some(settings) = self.settings.as_ref() {
            settings.set(
                SessionState::for_config(
                    resolved.config.hold.ask_mode,
                    resolved.config.hold.timeout_secs,
                    llm_authority(&resolved.config),
                )
                // Der Name des Sprachmodells steht für den Endpunkt dieser
                // Sitzung, und nur, wenn er auf dem Loopback liegt (HUM-387).
                .with_llm_alias(&resolved.config.llm),
            );
        }
        tracing::info!(
            session = %self.session,
            ask_mode = ask_mode_name(resolved.config.hold.ask_mode),
            timeout_secs = resolved.config.hold.timeout_secs,
            profiles = ?resolved.profiles.iter().map(|profile| profile.name.as_str()).collect::<Vec<_>>(),
            "session configuration resolved"
        );

        let mut origins = self.origins.write().unwrap_or_else(PoisonError::into_inner);
        *origins = Arc::new(status_facts::SessionOrigins {
            origins: resolved.origins,
            beneath: resolved.beneath,
        });
        drop(origins);
        let mut slot = self.config.write().unwrap_or_else(PoisonError::into_inner);
        *slot = Arc::new(resolved.config);
        drop(slot);
        self.session_config
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.bump_generation();
        Ok(diagnostics)
    }

    /// Reicht die Ausgabe des Agenten weiter, bis sein Strom endet.
    ///
    /// Der Faden liest die rohen Stücke **einmal** und bedient damit zwei
    /// Wege mit zwei Zusagen:
    ///
    /// - Das Terminal ([`TerminalHub::feed`]) bekommt jedes Stück, solange die
    ///   Sitzung läuft. Es filtert mit
    ///   [`humanitl_core::TerminalPolicy::FullScreen`], legt das Ergebnis in
    ///   seinen Ringpuffer und schickt es an jeden, der zusieht.
    /// - Der Ereignisstrom dieses Starts bekommt dieselben Bytes durch
    ///   [`humanitl_core::TerminalPolicy::ColourOnly`], je Strom einen Filter:
    ///   Wer `humanitl run` tippt, schreibt sie unverändert in sein eigenes
    ///   Terminal, und dort darf keine Folge landen, die eine Zeile
    ///   überschreibt, die schon steht (`backlog/CONVENTIONS.md` 4.26).
    ///
    /// Ein Client, der seinen Ereignisstrom schließt, beendet deshalb **nicht**
    /// das Lesen: Das Terminal hängt daran, und es gehört nicht dem, der als
    /// erster gestartet hat.
    ///
    /// Blockierend, denn der Kanal des Lesers ist einer der Standardbibliothek;
    /// das Warten gehört deshalb auf einen eigenen Faden.
    ///
    /// Zurück kommt, ob überhaupt ein Byte kam. Daran entscheidet
    /// [`Inner::report_exit`] den Fall ohne Bericht des Shims (HUM-137);
    /// gelesen wird es hier, weil nur dieser Faden jedes Stück sieht.
    async fn stream_output(
        &self,
        rx: std::sync::mpsc::Receiver<humanitl_sandbox::OutputChunk>,
        hub: TerminalHub,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) -> humanitl_sandbox::FirstOutput {
        let tx = tx.clone();
        let handle = self.running_handle();
        let read = tokio::task::spawn_blocking(move || {
            let mut first = humanitl_sandbox::FirstOutput::default();
            let mut stdout = humanitl_core::TerminalFilter::new();
            let mut stderr = humanitl_core::TerminalFilter::new();
            let mut forward = true;
            while let Ok(chunk) = rx.recv() {
                first.observe(&chunk.bytes);
                // Am Pseudoterminal gibt es einen Strom; die Unterscheidung
                // bleibt für einen Aufrufer, der Pipes benutzt.
                hub.feed(&chunk.bytes);
                if !forward {
                    continue;
                }
                let (stream, filtered) = match chunk.stream {
                    humanitl_sandbox::OutputStream::Stdout => {
                        (v1::OutputStream::Stdout, stdout.push(&chunk.bytes))
                    }
                    humanitl_sandbox::OutputStream::Stderr => {
                        (v1::OutputStream::Stderr, stderr.push(&chunk.bytes))
                    }
                };
                if filtered.is_empty() {
                    continue;
                }
                if tx.blocking_send(output_event(stream, filtered)).is_err() {
                    forward = false;
                }
            }
            // Was am Ende noch zurückgehalten wird: eine angefangene Folge,
            // die nie geschlossen wurde, gehört dem Menschen und nicht dem
            // Filter — außer sie ist eine der gesperrten.
            for (stream, mut filter) in [
                (v1::OutputStream::Stdout, stdout),
                (v1::OutputStream::Stderr, stderr),
            ] {
                let rest = filter.flush();
                if !rest.is_empty() && forward {
                    let _ = tx.blocking_send(output_event(stream, rest));
                }
            }
            // Das Ende der Sitzung gehört auch denen, die am Terminal hängen.
            // Es kommt aus derselben Quelle wie `SandboxEvent.exit`, damit
            // beide Wege dieselbe Zahl nennen.
            if let Some(handle) = handle {
                let code = match handle.wait() {
                    Ok(status) => exit_code_of(status),
                    Err(diagnostic) => {
                        hub.diagnostic(&diagnostic);
                        handle.try_wait().map_or(EXIT_UNKNOWN, exit_code_of)
                    }
                };
                hub.finish(code);
            }
            first
        })
        .await;
        // Ein Faden, der nicht zurückkam, hat nichts gesehen, das sich belegen
        // ließe. Gezählt wird das als geschrieben: Ohne Beleg, dass der Agent
        // schwieg, steht kein Befund, der das behauptet.
        read.unwrap_or_else(|_| humanitl_sandbox::FirstOutput::unknown())
    }

    /// Meldet den Exit-Code des Agenten, sobald er beendet ist.
    ///
    /// Ein Signal wird nach POSIX-Sitte auf `128 + n` abgebildet; so liest es
    /// jede Shell, und so gibt `humanitl run` es weiter.
    ///
    /// **Ein Agent, der nie gelaufen ist, wird gesagt** (HUM-137). Meldet der
    /// Shim auf dem Berichtskanal ein gescheitertes `exec`, oder endet der
    /// Agent mit `127` oder `126`, ohne dass [`Inner::stream_output`] ein
    /// einziges Byte gesehen hat, geht vor dem Exit-Code `AGENT_005` hinaus,
    /// denselben Weg wie jeder andere Befund des Starts. Der Zustand bleibt,
    /// was er ist: Die Sandbox steht, und ihre Garantien gelten.
    async fn report_exit(
        &self,
        first: &humanitl_sandbox::FirstOutput,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        let Some((handle, agent)) = self.running_agent() else {
            return;
        };
        let report = Arc::clone(&handle);
        let settle = Arc::clone(&handle);
        let waited = tokio::task::spawn_blocking(move || handle.wait()).await;
        // Endete der Client ohne Stopp, entfernt das Backend einen Container
        // danach selbst (HUM-452). Was dabei scheiterte, gehört vor den
        // Exit-Code, damit ein Client, der beim Exit aufhört zu lesen, es hat.
        let settled = tokio::task::spawn_blocking(move || {
            let _ = settle.wait_teardown();
            teardown_findings(&settle)
        })
        .await;
        for finding in settled.iter().flatten() {
            let _ = tx.send(diagnostic_event(finding)).await;
        }
        let code = match waited {
            Ok(Ok(status)) => exit_code_of(status),
            Ok(Err(diagnostic)) => {
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                return;
            }
            Err(error) => {
                let diagnostic = joined_failed(&error);
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                return;
            }
        };
        // Der ganze Bericht, bis die Pipe zu ist: Die Zeile `EXEC fail` kommt
        // nach den Prüfungen, und nur sie belegt, dass das `exec` scheiterte.
        let exec = tokio::task::spawn_blocking(move || {
            report
                .report_after_exit(humanitl_sandbox::STATUS_DRAIN)
                .exec_failed
        })
        .await
        .unwrap_or_default();
        if let Some(diagnostic) =
            humanitl_sandbox::did_not_start(code, exec, first, &agent.command, &agent.path)
        {
            tracing::warn!(
                session = %self.session,
                code,
                command = %agent.command,
                "the agent ended before it wrote anything"
            );
            let _ = tx.send(diagnostic_event(&diagnostic)).await;
        }
        let _ = tx
            .send(v1::SandboxEvent {
                event: Some(v1::sandbox_event::Event::Exit(v1::sandbox_event::Exit {
                    code,
                })),
            })
            .await;
    }

    /// Misst die drei Garantien der gerade gestarteten Sandbox, sendet sie und
    /// sagt, ob der Start weitergehen darf.
    ///
    /// Die drei Ereignisse stehen zwischen `Status(starting)` und
    /// `Status(running)`: Wer `running` sieht, hat die drei Ergebnisse schon
    /// gesehen. Ist eines rot oder fehlt der Bericht, endet der Start hier —
    /// die Sandbox wird beendet, der Befund reist als eigenes Ereignis, und
    /// der Zustand ist `failed`. Ein „trotzdem starten" gibt es nicht
    /// (BACKLOG.md 4.1, `docs/SECURITY.md` Abschnitt 1); dieselbe Regel wie
    /// `enforce_isolation` auf der Kommandozeile. Zum Fenster zwischen `exec`
    /// und `SIGKILL` siehe die Modulbeschreibung.
    ///
    /// **Die Zustellung eines Ereignisses entscheidet nie über das Ergebnis.**
    /// Das Urteil fällt an den gemessenen Ergebnissen, und eine rote oder
    /// fehlende Garantie beendet die Sandbox, bevor das erste Ergebnis in den
    /// Strom geht. Ob der Client noch liest, ob er seinen Strom geschlossen
    /// hat oder ob sein Puffer voll ist, ändert daran nichts; das Senden ist
    /// danach nur noch der Versuch, es ihm zu sagen. Der Befund geht zudem in
    /// die Zusammenfassung des Laufs ([`Inner::accompany`]), damit ihn auch
    /// findet, wer nicht mehr zugehört hat.
    ///
    /// Kommt der Faden, der beendet, nicht zurück, beendet
    /// [`Inner::kill_again`] die Sandbox ein zweites Mal an dem Griff, der
    /// vorher gemerkt wurde. Ist ihr Ende danach nicht belegt (kein
    /// Exit-Status, und `/proc` kennt den Prozess noch oder lässt sich nicht
    /// lesen), auf beiden Wegen, ist `SANDBOX_029` blockierend, und der Griff
    /// bleibt in `running`, bis ein Stopp ihn räumt ([`kill_verdict`]).
    ///
    /// Antwortet `true`, wenn der Start weitergehen darf, und `false`, wenn
    /// die Sandbox nicht mehr läuft (rot, nicht gemessen oder zwischendurch
    /// gestoppt). Mit dem Strom des Clients hat die Antwort nichts zu tun.
    async fn check_isolation_or_kill(
        self: &Arc<Self>,
        plan: &v1::sandbox_request::Plan,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) -> bool {
        let this = Arc::clone(self);
        let measured = tokio::task::spawn_blocking(move || this.measure_isolation()).await;
        let results = match measured {
            // Zwischen Start und Messung hat jemand gestoppt. Der Stopp hat
            // seinen eigenen Zustand gesendet; daraus einen blockierenden
            // Befund zu machen hieße, dem Menschen einen Fehler zu melden,
            // den er selbst ausgelöst hat.
            Ok(None) => return false,
            // Dasselbe, wenn der Stopp während der Messung kam: Dann fehlen
            // dem Bericht womöglich Zeilen, und das ist kein Befund über die
            // Sandbox. Sie ist dann nicht mehr die laufende und endet durch
            // den Stopp.
            Ok(Some((handle, _))) if !self.holds(&handle) => return false,
            Ok(Some((_, results))) => results,
            // Der Faden selbst kam nicht durch. Gemessen ist damit nichts, und
            // nichts gemessen heißt hier nicht bestanden.
            Err(error) => {
                self.stop_after_failed_check(plan, &joined_failed(&error), tx)
                    .await;
                return false;
            }
        };
        // Erst das Urteil und das Beenden, dann die Ereignisse: So hängt
        // weder das eine noch das andere an einem Client, der nicht mehr
        // liest, und das Fenster bis zum `SIGKILL` wartet auf keinen Strom.
        let killed = match first_failure(&results) {
            Some(diagnostic) => {
                let closed = self.kill_after_failed_check(plan, &diagnostic).await;
                Some((diagnostic, closed))
            }
            None => None,
        };
        for result in &results {
            // Nach bestem Bemühen, wie die Ausgabe in `stream_output`.
            let _ = tx.send(check_event(result)).await;
        }
        let Some((diagnostic, closed)) = killed else {
            return true;
        };
        self.report_failed_check(&diagnostic, closed, tx).await;
        false
    }

    /// Beendet die Sandbox nach einer roten Prüfung und meldet den Befund.
    async fn stop_after_failed_check(
        self: &Arc<Self>,
        plan: &v1::sandbox_request::Plan,
        diagnostic: &Diagnostic,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        let closed = self.kill_after_failed_check(plan, diagnostic).await;
        self.report_failed_check(diagnostic, closed, tx).await;
    }

    /// Beendet die Sandbox nach einer roten Prüfung, ohne Ereignisstrom:
    /// [`Inner::kill_and_fail`] auf einem eigenen Faden, und
    /// [`Inner::kill_again`], wenn dieser Faden nicht zurückkommt.
    ///
    /// Das Ergebnis liegt auf dem Heap: Es wartet über die Sendungen in
    /// [`Inner::check_isolation_or_kill`], und `clippy::large_futures` zählt
    /// den Zustand darin in jeden Aufrufer bis hinauf zu [`Inner::start`].
    async fn kill_after_failed_check(
        self: &Arc<Self>,
        plan: &v1::sandbox_request::Plan,
        diagnostic: &Diagnostic,
    ) -> Box<KilledAfterCheck> {
        // Vorher gemerkt: Kommt der Faden nicht zurück, ist offen, wie weit
        // er kam, und der zweite Griff braucht die Sandbox, auch wenn sie
        // schon aus `running` verschwunden ist.
        let handle = self.running_handle();
        let this = Arc::clone(self);
        let owned_plan = plan.clone();
        let owned_diagnostic = diagnostic.clone();
        let joined =
            tokio::task::spawn_blocking(move || this.kill_and_fail(&owned_plan, &owned_diagnostic))
                .await;
        let killed = match joined {
            Ok(killed) => killed,
            Err(error) => self.kill_again(handle, plan, diagnostic, &error).await,
        };
        Box::new(killed)
    }

    /// Der zweite Griff, wenn der Faden von [`Inner::kill_and_fail`] nicht
    /// zurückkam (Panik oder Abbruch der Laufzeit), womöglich vor dem
    /// `SIGKILL`.
    ///
    /// Zuerst geht sofort ein `SIGKILL` an den gestarteten Prozess
    /// ([`SandboxHandle::kill_now`]), ohne zu warten und ohne Befehl an einen
    /// Dienstverwalter oder eine Engine: Das blockiert die Ereignisschleife
    /// nicht. Das begrenzte Beenden über das Backend und das Warten auf das
    /// Ende laufen danach auf einem eigenen Faden ([`end_after_failed_check`]).
    ///
    /// Belegt ist das Ende nur mit Exit-Status oder wenn `/proc` den Prozess
    /// nicht mehr kennt. Sonst, und auch wenn dieser zweite Faden scheitert,
    /// bleibt der Griff in `running`, `SANDBOX_029` ist blockierend, und es
    /// steht keine Zeile „stopped" im Protokoll: Solange der Prozess leben
    /// könnte, nimmt der Daemon keinen neuen Start an (`CLI_005`), und erst
    /// ein `Sandbox(Stop)` räumt den Griff ([`Inner::stop`]).
    async fn kill_again(
        self: &Arc<Self>,
        handle: Option<Arc<SandboxHandle>>,
        plan: &v1::sandbox_request::Plan,
        diagnostic: &Diagnostic,
        error: &tokio::task::JoinError,
    ) -> KilledAfterCheck {
        tracing::error!(
            session = %self.session,
            error = %error,
            "the thread that stops a sandbox after a failed check did not return; stopping it again"
        );
        self.record_stop(diagnostic);
        let mut teardown = vec![joined_failed(error)];
        let Some(handle) = handle else {
            return (None, self.failed_status(plan, diagnostic), teardown);
        };
        handle.kill_now();
        let waiting = Arc::clone(&handle);
        let ended = tokio::task::spawn_blocking(move || end_after_failed_check(&waiting)).await;
        let confirmed = match ended {
            Ok((confirmed, findings)) => {
                teardown.extend(findings);
                confirmed
            }
            Err(second) => {
                tracing::error!(
                    session = %self.session,
                    sandbox = %handle.id,
                    error = %second,
                    "the second thread that stops a sandbox did not return either; it stays registered"
                );
                teardown.push(joined_failed(&second));
                teardown.push(end_not_confirmed(handle.id, handle.pid));
                false
            }
        };
        let stopped = if confirmed && self.holds(&handle) {
            let line = self.stopped_line();
            self.clear_running();
            line
        } else {
            None
        };
        (stopped, self.failed_status(plan, diagnostic), teardown)
    }

    /// Hält den Befund fest, an dem der laufende Start beendet wird: im
    /// Protokoll des Daemons und für die Zusammenfassung des Laufs.
    fn record_stop(&self, diagnostic: &Diagnostic) {
        tracing::warn!(
            session = %self.session,
            code = %diagnostic.code,
            why = %diagnostic.why,
            "a starting sandbox was stopped"
        );
        *lock(&self.stopped_by) = Some(diagnostic.clone());
    }

    /// Sagt dem Client, was [`Inner::kill_after_failed_check`] getan hat.
    /// Jedes `send` ist ein Versuch; das Beenden ist zu diesem Zeitpunkt
    /// schon geschehen, und was daran scheiterte, steht in den Befunden.
    async fn report_failed_check(
        &self,
        diagnostic: &Diagnostic,
        closed: Box<KilledAfterCheck>,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        // Erst der Befund, dann der Zustand: Der Client trägt die Befunde des
        // laufenden Vorgangs am Zustand mit.
        let _ = tx.send(diagnostic_event(diagnostic)).await;
        let (stopped, status, teardown) = *closed;
        for warning in &teardown {
            let _ = tx.send(diagnostic_event(warning)).await;
        }
        if let Some(line) = stopped {
            let _ = tx.send(log_event(line)).await;
        }
        let _ = tx.send(status_event(status)).await;
    }

    /// Beendet die Sandbox und liefert ihre Protokollzeile und den Zustand
    /// `failed` dazu.
    ///
    /// Der Zustand behält Einhängungen, Umgebung und Kommandozeile: Sie kommen
    /// aus dem Profil und nicht aus dem toten Prozess, und genau sie braucht,
    /// wer verstehen will, warum eine Garantie nicht galt. Erst wenn sich das
    /// Profil nicht mehr lesen lässt, bleibt der karge Zustand aus
    /// [`Inner::failed_status`].
    fn kill_and_fail(
        &self,
        plan: &v1::sandbox_request::Plan,
        diagnostic: &Diagnostic,
    ) -> KilledAfterCheck {
        // Zuerst festgehalten: Was danach auch scheitert, der Befund steht.
        self.record_stop(diagnostic);
        let mut teardown = Vec::new();
        let mut confirmed = true;
        if let Some(handle) = self.running_handle() {
            // Ohne Gnadenfrist und nur einmal gewartet; siehe
            // [`end_after_failed_check`].
            (confirmed, teardown) = end_after_failed_check(&handle);
        }
        // „stopped" und das Räumen von `running` nur nach einem belegten
        // Ende. Ohne Beleg bleibt der Griff stehen: Ein neuer Start wäre
        // sonst angenommen, während der erste Prozess womöglich noch läuft.
        let stopped = if confirmed {
            let line = self.stopped_line();
            self.clear_running();
            line
        } else {
            None
        };
        let status = self
            .snapshot_with(plan, Some(v1::SandboxState::Failed))
            .unwrap_or_else(|_| self.failed_status(plan, diagnostic));
        (stopped, status, teardown)
    }

    /// `Op::IsolationCheck`: die drei Garantien der laufenden Sandbox.
    ///
    /// Gemessen wird in der Sandbox, die läuft, und nicht auf dem Wirt: Die
    /// Prüfzeilen schreibt der Shim von innen, `SandboxBackend::isolation_check`
    /// faltet sie zu den drei Garantien.
    ///
    /// Läuft keine Sandbox, sendet dieser Zweig **kein** Ergebnis, sondern den
    /// Zustand. Drei graue Ergebnisse zu schicken hieße, „nicht gemessen" als
    /// Messung auszugeben, und die Oberfläche sähe den Unterschied zu einem
    /// bestandenen Durchlauf nicht mehr (CONVENTIONS 4.13, „Nie mehr behaupten
    /// als bewiesen ist").
    fn isolation_check(&self, tx: &mpsc::Sender<v1::SandboxEvent>) {
        let Some((backend, handle)) = self.running_parts() else {
            self.snapshot_or_diagnostic(&v1::sandbox_request::Plan::default(), tx);
            return;
        };
        for result in &backend.isolation_check(&handle) {
            if tx.blocking_send(check_event(result)).is_err() {
                return;
            }
        }
    }

    /// Die drei Garantien der laufenden Sandbox, oder `None`, wenn keine mehr
    /// gehalten wird.
    ///
    /// `None` und nicht die leere Liste: Die leere Liste heißt „gemessen und
    /// nichts bekommen" und ist [`first_failure`] ein Grund, den Start zu
    /// beenden. Dass zwischen Start und Messung jemand gestoppt hat, ist
    /// etwas anderes und darf nicht als Fehlschlag der Sandbox erscheinen.
    ///
    /// Mit den Ergebnissen kommt der Griff, an dem gemessen wurde: Ob er
    /// danach noch der laufende ist, entscheidet [`Inner::holds`].
    fn measure_isolation(&self) -> Option<(Arc<SandboxHandle>, Vec<CheckResult>)> {
        self.running_parts().map(|(backend, handle)| {
            let results = backend.isolation_check(&handle);
            (handle, results)
        })
    }

    /// Ob `handle` noch die laufende Sandbox dieses Dienstes ist.
    fn holds(&self, handle: &Arc<SandboxHandle>) -> bool {
        lock(&self.running)
            .as_ref()
            .is_some_and(|running| Arc::ptr_eq(&running.handle, handle))
    }

    /// Beendet die laufende Sandbox und meldet `stopping`, dann `stopped`.
    ///
    /// **Das Beenden hängt an nichts, was ein Client tut.** Bis HUM-142 kehrte
    /// diese Funktion zurück, sobald der Ereignisstrom weg war — und genau das
    /// ist der Alltagsfall: `humanitl run` schickt an seiner Zeitschranke sein
    /// `Sandbox(Stop)` und endet, der Empfänger fällt weg, `tx.send`
    /// scheitert, und die Sandbox lief weiter. Wer den Strom fallen lässt,
    /// bekommt seither keine Ereignisse mehr, aber der Abschied läuft zu Ende.
    async fn stop(self: Arc<Self>, tx: mpsc::Sender<v1::SandboxEvent>) {
        let plan = v1::sandbox_request::Plan::default();
        let handle = self.running_handle();
        let Some(handle) = handle else {
            let this = Arc::clone(&self);
            let tx = tx.clone();
            let _ =
                tokio::task::spawn_blocking(move || this.snapshot_or_diagnostic(&plan, &tx)).await;
            return;
        };

        {
            let this = Arc::clone(&self);
            let plan = plan.clone();
            if let Ok(Ok(status)) = tokio::task::spawn_blocking(move || {
                this.snapshot_with(&plan, Some(v1::SandboxState::Stopping))
            })
            .await
            {
                let _ = tx.send(status_event(status)).await;
            }
        }

        let ended = tokio::task::spawn_blocking(move || farewell(&handle)).await;
        let stopped = self.stopped_line();
        self.clear_running();
        match &ended {
            Ok(farewell) => {
                for event in farewell.events() {
                    let _ = tx.send(event).await;
                }
            }
            // Ein Faden, der nicht zurückkam, ist derselbe Befund wie überall
            // sonst in dieser Datei; verschwiegen wäre er ein Stopp, der ohne
            // Grund nichts gesagt hat.
            Err(error) => {
                let _ = tx.send(diagnostic_event(&joined_failed(error))).await;
            }
        }
        if let Some(line) = stopped {
            let _ = tx.send(log_event(line)).await;
        }

        let this = Arc::clone(&self);
        if let Ok(Ok(status)) = tokio::task::spawn_blocking(move || this.snapshot(&plan)).await {
            let _ = tx.send(status_event(status)).await;
        }
    }

    /// Beendet die laufende Sandbox dieser Sitzung, ohne Ereignisstrom.
    ///
    /// Der Weg des Daemons, der selbst endet; siehe
    /// [`SandboxService::shutdown`].
    fn shutdown(&self) -> Option<Diagnostic> {
        // Zuerst der Riegel, dann das Beenden: Ein `Start`, der nach dieser
        // Zeile anklopft, bekommt keinen Anspruch mehr und läuft deshalb nicht
        // in einen Abschied hinein, der ihn nicht mehr sieht. Im Daemon steht
        // er längst ([`SandboxService::begin_leaving`] am Signal); dieser
        // zweite Griff kostet nichts und deckt jeden anderen Aufrufer.
        self.leaving
            .store(true, std::sync::atomic::Ordering::SeqCst);
        // Die Warnungen der Engine stehen schon im Protokoll
        // ([`teardown_findings`]); einen Strom gibt es hier nicht.
        let ended = self.running_handle().and_then(|handle| {
            let ended = farewell(&handle);
            self.clear_running();
            ended.finding
        });
        // Die obere Schicht liegt im Arbeitsspeicher und gehört zu diesem
        // Daemon; mit ihm geht sie (HUM-350). Die Aufzeichnung sagt es.
        if let Some(waiting) = lock(&self.disposable).take() {
            self.drop_layer(waiting, "discarded");
        }
        ended
    }

    /// Baut die Zusammenfassung dieses Laufs, legt sie ab und schickt sie.
    ///
    /// Sie entsteht **nach** dem Ende des Prozesses: [`Inner::attend`] kehrt
    /// erst zurück, wenn der Strom der Ausgabe zu Ende ist und `wait` den
    /// Status hat, und `kill_and_fail` wartet auf das Einsammeln. Ein zweiter
    /// Schnappschuss über einen Baum, in den noch geschrieben wird, wäre eine
    /// Aussage über einen Zeitpunkt, der schon vorbei ist.
    ///
    /// Die Befunde reisen zweimal, aus einer Quelle: als eigene
    /// `Diagnostic`-Ereignisse, damit jeder Client sie sieht, der Befunde
    /// ohnehin liest (`humanitl run`, der Sandbox-Bildschirm), und in der
    /// Nachricht selbst, weil `GetSessionSummary` keinen Ereignisstrom hat und
    /// dieselbe Auskunft geben muss. Gerechnet werden sie an einer Stelle,
    /// [`SessionSummary::diagnostics`].
    ///
    /// `stopped` ist der Befund, an dem der Daemon den Lauf beendet hat, mit
    /// dem Projektverzeichnis. Er steht in der Zusammenfassung
    /// ([`SessionSummary::stopped_by`]), und ohne Blick auf den Baum (ein nur
    /// lesbar eingehängtes Projekt) oder wenn der Blick scheitert, entsteht
    /// eine Zusammenfassung, die nur ihn trägt: Wer den Strom geschlossen
    /// hatte, findet ihn sonst nirgends.
    async fn summarize(
        self: &Arc<Self>,
        watch: Option<SummaryWatch>,
        sandbox: SandboxId,
        stopped: Option<(humanitl_sandbox::StopFinding, PathBuf)>,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        let built = match watch {
            Some(watch) => self.build_summary(watch, sandbox, tx).await,
            None => None,
        };
        let summary = match (built, stopped) {
            (Some(mut summary), stopped) => {
                summary.stopped_by = stopped.map(|(finding, _)| finding);
                summary
            }
            (None, Some((finding, work_dir))) => {
                let mut summary = SessionSummary::new(self.session, sandbox, &work_dir);
                summary.stopped_by = Some(finding);
                summary
            }
            (None, None) => return,
        };
        // Erst ablegen, dann senden: Ein Client, der das Ereignis sieht und
        // sofort `GetSessionSummary` ruft, soll die Zeile schon finden.
        self.store_summary(&summary, tx).await;
        // Den Befund des Beendens hat der Strom schon getragen, als er
        // entstand; hier nur die aus dem Projektverzeichnis.
        for diagnostic in &summary.worktree_diagnostics() {
            if tx.send(diagnostic_event(diagnostic)).await.is_err() {
                return;
            }
        }
        let _ = tx
            .send(v1::SandboxEvent {
                event: Some(v1::sandbox_event::Event::Summary(
                    crate::convert::session_summary_to_proto(&summary, SystemTime::now()),
                )),
            })
            .await;
    }

    /// Der zweite Schnappschuss über das Projekt und der Fundscan; `None`
    /// nach einem Befund, der dann im Strom steht.
    async fn build_summary(
        &self,
        watch: SummaryWatch,
        sandbox: SandboxId,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) -> Option<SessionSummary> {
        let settings = match crate::summary::findings_settings(&self.config()) {
            Ok(settings) => settings,
            Err(diagnostic) => {
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                return None;
            }
        };
        let session = self.session;
        // Der zweite Schnappschuss läuft über den Baum und liest Dateien; das
        // gehört auf einen eigenen Faden.
        let built =
            tokio::task::spawn_blocking(move || watch.finish(session, sandbox, &settings)).await;
        match built {
            Ok(Ok(summary)) => Some(summary),
            Ok(Err(diagnostic)) => {
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                None
            }
            Err(error) => {
                let _ = tx.send(diagnostic_event(&joined_failed(&error))).await;
                None
            }
        }
    }

    /// Legt die Zusammenfassung in der Aufzeichnung ab, wenn es eine gibt.
    ///
    /// Ohne Aufzeichnung geschieht nichts: Der Lauf ist trotzdem
    /// zusammengefasst, nur nicht nachschlagbar. Ein Fehler beim Serialisieren
    /// ist ein Befund und kein stiller Verlust — sonst hielte ein Mensch ein
    /// leeres `humanitl sessions summary` für einen Lauf ohne Änderungen.
    async fn store_summary(&self, summary: &SessionSummary, tx: &mpsc::Sender<v1::SandboxEvent>) {
        let Some(recorder) = self.recorder.as_ref() else {
            return;
        };
        match serde_json::to_string(summary) {
            Ok(json) => recorder.store_session_summary(self.session, summary.sandbox, &json),
            Err(error) => {
                let diagnostic = Diagnostic::builder(codes::RECORDER_003, Severity::Warning)
                    .why(format!(
                        "the summary of sandbox {} could not be written to the recording \
                         ({error}); it is in this event stream and nowhere else",
                        summary.sandbox
                    ))
                    .build();
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
            }
        }
    }

    /// Startet die geplante Sandbox und merkt sie sich.
    ///
    /// Die Sitzung läuft an einem Pseudoterminal (HUM-042): Der Agent bekommt
    /// ein Terminal, und der Daemon hält dessen andere Seite. Das ist die
    /// Voraussetzung für alles, was `Terminal` kann — ohne Terminal gibt es
    /// keine Eingabe, keine Geometrie und für ein Vollbild-TUI keinen Grund
    /// zu starten.
    ///
    /// `output` bekommt jedes Stück Ausgabe, sobald es gelesen ist. Es ist
    /// **roh**: Wer es weitergibt, filtert es für seinen Weg selbst. Der
    /// Ereignisstrom der Sandbox nimmt
    /// [`humanitl_core::TerminalPolicy::ColourOnly`]
    /// ([`Inner::stream_output`]), das Terminal
    /// [`humanitl_core::TerminalPolicy::FullScreen`] ([`TerminalHub`]). Zwei
    /// Wege, zwei Zusagen, ein Strom.
    ///
    /// Blockierend, und mit dem Schnappschuss des Projektverzeichnisses darin:
    /// Der Aufrufer ruft es auf einem eigenen Faden.
    fn launch(
        &self,
        plan: &v1::sandbox_request::Plan,
        command: &[OsString],
        mode: Option<SandboxMode>,
        output: Option<humanitl_sandbox::OutputSink>,
    ) -> Result<Launched, Diagnostic> {
        let prepared = self.prepare_keyed(plan, command, KeyNeed::Start)?;
        // Der Wunsch des Starts, sonst `sandbox.mode` aus derselben Aufnahme
        // der Konfiguration, die den Plan gebaut hat (HUM-357).
        let wanted = mode.unwrap_or(prepared.wanted_mode);
        // Warten Änderungen eines früheren Laufs, entscheidet erst der Mensch
        // über sie, und zwar vor der Auflösung: Auch eine Vorgabe, die
        // zurückfiele, ließe den Agenten sonst direkt in einen Ordner
        // schreiben, über dem Änderungen liegen, die niemand gesehen hat. Nur
        // ein ausdrückliches `direct` geht.
        self.pending_guard(wanted)?;
        // Aufgelöst gegen das, was das System kann. Ein ausdrückliches
        // `disposable`, das nicht geht, endet hier mit `SANDBOX_030`; die
        // Vorgabe `auto` fällt auf `direct` zurück und sagt es mit
        // `SANDBOX_033`.
        let mut choice = prepared.mode_choice(wanted)?;
        if choice.is_disposable() {
            match self.launch_disposable(&prepared, plan, output.clone()) {
                Ok(launched) => return Ok(launched),
                Err(failure) => match crate::disposable::fallback_after(wanted, failure) {
                    Ok(notice) => {
                        choice = humanitl_sandbox::ModeChoice {
                            mode: SandboxMode::Direct,
                            notice: Some(notice),
                        }
                    }
                    Err(diagnostic) => return Err(diagnostic),
                },
            }
        }
        let mut launched = self
            .launch_with(&prepared, plan, None, None, output)
            .map(|(run, _)| run)?;
        if let Some(notice) = choice.notice {
            tracing::info!(why = %notice.why, "sandbox.mode auto runs direct");
            self.mark_folder_notice(&notice);
            launched.warnings.push(notice);
        }
        Ok(launched)
    }

    /// Wartende Änderungen sperren jeden Start außer einem ausdrücklichen
    /// `direct` (HUM-357); siehe [`crate::disposable::pending_guard`].
    fn pending_guard(&self, wanted: SandboxMode) -> Result<(), Diagnostic> {
        let pending = lock(&self.disposable)
            .as_ref()
            .map(|waiting| waiting.sandbox);
        crate::disposable::pending_guard(wanted, pending)
    }

    /// Der Start einer Wegwerf-Sandbox: die obere Schicht vor dem Plan, damit
    /// der Plan sie nennt, und jeder Weg hinaus vor dem Handle räumt sie
    /// wieder weg (HUM-350).
    ///
    /// Ein Fehler trägt, ob die Sandbox schon lief
    /// ([`crate::disposable::SetupFailure`]): Nur davor darf die Vorgabe
    /// `auto` noch auf `direct` zurückfallen (HUM-357). Unter macOS entsteht
    /// hier der Klon; scheitert er, gilt dasselbe (HUM-374).
    fn launch_disposable(
        &self,
        prepared: &Prepared,
        plan: &v1::sandbox_request::Plan,
        output: Option<humanitl_sandbox::OutputSink>,
    ) -> Result<Launched, crate::disposable::SetupFailure> {
        use crate::disposable::SetupFailure::{After, Before};
        // Der Projektordner, einmal geöffnet (C1): Grundlage, Diff und
        // Übernahme arbeiten an diesem Deskriptor, nie wieder am Pfad, und
        // das Backend muss genau diesen Ort einhängen.
        let lower =
            humanitl_sandbox::worktree::open_root(&prepared.session.work_src).map_err(Before)?;
        let resolved = pinned_path(&lower).map_err(Before)?;
        if let Some(approved) = prepared.options.approved_work_dir.as_deref()
            && approved != resolved.as_path()
        {
            return Err(Before(moved_work_dir(approved, &resolved)));
        }
        // Die Grundlage vor dem Start (C3, O5): Was der Mensch ab jetzt
        // ändert, ist ein Konflikt, auch in den ersten Augenblicken des Laufs.
        let baseline = humanitl_sandbox::disposable::baseline_at(std::os::fd::AsFd::as_fd(&lower));
        #[cfg(target_os = "macos")]
        let layer = humanitl_sandbox::Layer::clone_project(
            &self.paths.runtime_dir().path,
            std::os::fd::AsFd::as_fd(&lower),
            &resolved,
            humanitl_sandbox::clone_masks(&prepared.profile, &resolved),
        )
        .map_err(Before)?;
        // Die Masken des Profils: Der Scan schreibt auf, unter und über ihnen
        // nichts. Liegen sie über dem Overlay, erreicht die obere Schicht sie
        // nie; unter der Kernel-Stufe liegen sie in der unteren Schicht, und
        // Root im Gast könnte an ihnen vorbei schreiben (HUM-446). Der Scan
        // vergleicht sie genau; ein Projekt, das Schreibweisen gleichsetzt,
        // startet deshalb nicht als Wegwerf-Sandbox (HUM-482).
        #[cfg(not(target_os = "macos"))]
        let layer = {
            let masks = humanitl_sandbox::clone_masks(&prepared.profile, &resolved);
            #[cfg(target_os = "linux")]
            humanitl_sandbox::disposable::refuse_case_folding(
                std::os::fd::AsFd::as_fd(&lower),
                &masks,
            )
            .map_err(Before)?;
            humanitl_sandbox::Layer::create(&self.paths.runtime_dir().path)
                .map_err(Before)?
                .with_masks(masks)
        };
        let meta = lower
            .try_clone()
            .map(std::fs::File::from)
            .and_then(|file| file.metadata())
            .map_err(|err| {
                Before(
                    Diagnostic::builder(codes::SANDBOX_030, Severity::Blocking)
                        .why(format!(
                            "the opened project folder cannot be inspected ({err})"
                        ))
                        .build(),
                )
            })?;
        let pin = PinnedWork {
            path: &resolved,
            dev: std::os::unix::fs::MetadataExt::dev(&meta),
            ino: std::os::unix::fs::MetadataExt::ino(&meta),
        };
        match self.launch_with(prepared, plan, Some(layer.dirs()), Some(pin), output) {
            Ok((mut run, handle)) => {
                // Ab hier läuft die Sandbox: Was jetzt scheitert, fällt nie
                // mehr auf `direct` zurück.
                let pinned = Pinned { lower, baseline };
                run.disposable = Some(
                    self.watch_layer(layer, handle, prepared, pinned)
                        .map_err(After)?,
                );
                Ok(run)
            }
            Err(diagnostic) => {
                if let Err((layer, failed)) = layer.discard() {
                    tracing::warn!(
                        layer = %layer.dir().display(),
                        why = %failed.why,
                        "the upper layer of a failed disposable start stays until the next daemon start"
                    );
                }
                // `SANDBOX_030` kommt aus `launch_with` nur aus der Prüfung
                // des Plans, vor dem Start von bubblewrap; jeder andere
                // Befund zählt, als liefe die Sandbox schon.
                if diagnostic.code == codes::SANDBOX_030 {
                    Err(Before(diagnostic))
                } else {
                    Err(After(diagnostic))
                }
            }
        }
    }

    /// Die Grundlage und die Grenze einer gestarteten Wegwerf-Sandbox.
    ///
    /// Die Grundlage entsteht hier, nach dem Start: Der Agent schreibt nie in
    /// das Projekt, sie hält nur fest, was der **Mensch** währenddessen
    /// ändert. Lässt sich das Projekt nicht lesen oder die Schicht nicht
    /// messen, endet die Sandbox, denn ohne Grundlage gäbe es keine sichere
    /// Übernahme und ohne Messung keine Grenze. Unter macOS gibt es keine
    /// Grenze: Das Volume des Klons teilt der Agent mit dem Rest des Rechners,
    /// und `SizeGuard` misst ein ganzes Dateisystem (HUM-374).
    fn watch_layer(
        &self,
        layer: humanitl_sandbox::Layer,
        handle: Arc<SandboxHandle>,
        prepared: &Prepared,
        pinned: Pinned,
    ) -> Result<crate::disposable::Waiting, Diagnostic> {
        let guarded = if cfg!(target_os = "macos") {
            Ok(None)
        } else {
            let stop = Arc::clone(&handle);
            // Gemessen gegen den Stand beim Anlegen der Schicht (C4, O4).
            humanitl_sandbox::SizeGuard::start(&layer, move || {
                let _ = stop.kill();
            })
            .map(Some)
        };
        let guard = match guarded {
            Ok(guard) => guard,
            Err(diagnostic) => {
                let _ = handle.kill();
                let _ = teardown_findings(&handle);
                self.clear_running();
                if let Err((layer, failed)) = layer.discard() {
                    tracing::warn!(
                        layer = %layer.dir().display(),
                        why = %failed.why,
                        "the upper layer of a failed disposable start stays until the next daemon start"
                    );
                }
                return Err(diagnostic);
            }
        };
        // Die Startzeit des ersten Prozesses (O11): Eine wiederverwendete
        // Nummer ist später nicht mehr diese Sandbox.
        let child_start = handle.child_pid().and_then(|pid| {
            humanitl_sandbox::disposable::start_ticks(std::path::Path::new("/proc"), pid)
        });
        Ok(crate::disposable::Waiting {
            sandbox: handle.id,
            layer,
            work_dir: prepared.session.work_src.clone(),
            lower: pinned.lower,
            baseline: pinned.baseline,
            handle,
            child_start,
            guard,
            stopped_by: None,
        })
    }

    /// Der Start selbst, mit der Schicht, wenn es eine gibt.
    fn launch_with(
        &self,
        prepared: &Prepared,
        plan: &v1::sandbox_request::Plan,
        overlay: Option<humanitl_sandbox::OverlayDirs>,
        pinned: Option<PinnedWork<'_>>,
        output: Option<humanitl_sandbox::OutputSink>,
    ) -> Result<(Launched, Arc<SandboxHandle>), Diagnostic> {
        let mut options = prepared.options.clone();
        let (cols, rows) = prepared.fixed_terminal.unwrap_or(DEFAULT_TERMINAL_SIZE);
        options.stdio = StdioMode::Pty { cols, rows };
        options.terminal = self.terminal;
        if let Some(pin) = &pinned {
            options.approved_work_dir = Some(pin.path.to_path_buf());
        }
        let marks = status_facts::StartMarks::of(overlay.as_ref());
        // Das Backend hängt nur den Ordner ein, den der Daemon schon offen
        // hält (Review Runde 2): gleicher Ort und gleicher Inode.
        #[cfg(target_os = "linux")]
        if let Some(dirs) = overlay {
            options.disposable = Some(humanitl_sandbox::DisposableLayer::Overlay(dirs));
            if let Some(pin) = &pinned {
                options.expected_work_inode = Some((pin.dev, pin.ino));
            }
        }
        // Unter macOS ist die obere Schicht der Klon: Er wird das Projekt der
        // Sandbox (HUM-374).
        #[cfg(target_os = "macos")]
        if let Some(dirs) = overlay {
            options.disposable = Some(humanitl_sandbox::DisposableLayer::Clone(dirs.upper));
        }
        // Der Zuhörer steht nur in den Optionen dieses Starts und nicht in
        // etwas, das gehalten wird: Ein gehaltener Sender schlösse seinen
        // Kanal nie, und wer auf dessen Ende wartet, wartete für immer. Die
        // Frist für den Bericht des Shims reist mit dem Plan im Handle; die
        // Prüfung misst also unter denselben Bedingungen wie gestartet.
        options.output_sink = output;
        let backend = prepared.backend.clone();
        let launch = backend.plan(&PlanRequest::new(
            &prepared.profile,
            &prepared.session,
            &options,
        ))?;
        drop(options);
        // No start against a missing model server (GitHub #112), and no
        // install run without the host programs it needs (GitHub #188):
        // after the backend's plan, so its own refusals come first, and
        // before the snapshot and the launch, so nothing runs.
        prepared.refusal.clone().map_or(Ok(()), Err)?;
        let mut warnings = prepared.warnings.clone();
        warnings.extend(launch.warnings.iter().cloned());
        // **Der Schnappschuss steht zwischen Planen und Starten.** Vorher gibt
        // es `LaunchPlan::unprotected` noch nicht, und nachher wäre er falsch:
        // Was der Agent in der Zwischenzeit schreibt, stünde als „war schon
        // da" im Baum und fehlte am Ende im Unterschied. Er kostet einen Lauf
        // über das Projekt und verzögert den Start um genau diesen Lauf; die
        // Budgets aus `SnapshotLimits` decken ihn nach oben (HUM-043).
        // Eine Wegwerf-Sandbox schreibt nicht in das Projekt; was sie
        // hinterlässt, zeigt die obere Schicht (HUM-350).
        let watched = if marks.working_copy {
            Ok(None)
        } else {
            crate::summary::SummaryWatch::start(
                &prepared.session.work_src,
                prepared.session.work_mode,
                &launch.unprotected,
            )
        };
        let watch = match watched {
            Ok(watch) => watch,
            // Ohne ersten Schnappschuss gibt es später keinen Vergleich. Der
            // Start geht trotzdem weiter: Ein Projektverzeichnis, das sich
            // nicht lesen lässt, ist ein Grund für einen Befund und keiner,
            // dem Menschen die Sitzung zu verweigern.
            Err(diagnostic) => {
                warnings.push(diagnostic);
                None
            }
        };
        if let Some(watch) = watch.as_ref() {
            tracing::info!(
                session = %self.session,
                entries = watch.entries(),
                work_dir = %prepared.session.work_src.display(),
                "project snapshot taken before the sandbox starts"
            );
        }
        let agent = AgentFacts::of(prepared);
        // Die Quelle, solange `running` noch leer ist: danach nennte
        // [`Inner::work_dir_source`] die der laufenden Sitzung.
        let work_dir_source = self.work_dir_source(&self.config(), &self.pending_choice(), plan);
        let handle = backend.launch(&launch)?;
        self.hand_scratch(prepared, &handle);
        let sandbox = handle.id;
        let handle = Arc::new(handle);
        let started = Arc::clone(&handle);
        let notices = self.config().ui.terminal_notices;
        let terminal = match prepared.fixed_terminal {
            Some((cols, rows)) => TerminalHub::fixed(Arc::clone(&handle), cols, rows, notices),
            None => TerminalHub::new(
                Arc::clone(&handle),
                DEFAULT_TERMINAL_SIZE.0,
                DEFAULT_TERMINAL_SIZE.1,
                notices,
            ),
        };
        let mut running = lock(&self.running);
        self.bump_generation();
        *running = Some(Running {
            handle,
            backend,
            started_at: SystemTime::now(),
            profile: prepared.profile.name.clone(),
            work_dir: prepared.session.work_src.clone(),
            work_dir_source,
            work_mode: prepared.session.work_mode,
            terminal,
            shells: ShellRegistry::for_sandbox(sandbox),
            agent,
            depot_agent: prepared.depot_agent(),
            marks,
        });
        drop(running);
        // Ab hier nennt die laufende Sandbox den Ordner; der des Starts gilt
        // für nichts mehr (HUM-293). `pending` erst nach `running`
        // losgelassen: Die Reihenfolge der Schlösser ist sonst überall
        // `pending` vor `running`.
        lock(&self.pending).starting_work_dir = None;
        Ok((
            Launched {
                warnings,
                watch,
                sandbox,
                disposable: None,
            },
            started,
        ))
    }

    /// Die Schicht, die die Zeile einer Wegwerf-Sandbox zeigt (HUM-350): an
    /// der Stelle der Kennung, die erst der Start vergibt, steht `LAYER`.
    fn overlay_preview(&self, disposable: bool) -> Option<humanitl_sandbox::OverlayDirs> {
        // Unter macOS gibt es keine Mount-Zeile, die sie zeigen könnte.
        let possible = cfg!(target_os = "linux");
        (possible && disposable).then(|| {
            let layer = self
                .paths
                .runtime_dir()
                .path
                .join(humanitl_sandbox::disposable::DISPOSABLE_DIR)
                .join("LAYER");
            humanitl_sandbox::OverlayDirs {
                upper: layer.join("upper"),
                work: layer.join("work"),
            }
        })
    }

    /// `Op::ImagePull`: zieht ein Abbild auf ausdrücklichen Wunsch (HUM-439).
    ///
    /// Das Backend ist das eines Starts mit `ImagePull.plan`
    /// ([`Inner::pull_backend`], HUM-500), samt der gespeicherten
    /// Projektwahl `choice` des Ordners (HUM-567): Vor der Zulassung der
    /// Container-Engine lehnt das mit `SANDBOX_048` ab, und es wird nichts
    /// gezogen. Ein Start zieht nie;
    /// nur diese Operation tut es, und das Netz nutzt dabei die Engine
    /// selbst, nicht der Proxy.
    ///
    /// Mit `pull_id` ist das Ziehen abbrechbar (HUM-457): Es steht unter
    /// seiner Kennung in [`crate::image_pulls::ImagePulls`], von der Anmeldung
    /// in [`SandboxService::stream`] an, bis es zurückkehrt (`slot`).
    fn image_pull(
        &self,
        request: &v1::sandbox_request::ImagePull,
        choice: ChoiceLoad<'_>,
        slot: crate::image_pulls::PullSlot,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        let backend = self.pull_backend(request.plan.as_ref(), choice);
        let pulled =
            backend.and_then(|backend| backend.pull_image(&request.reference, slot.cancel()));
        // Erst jetzt ist das Ziehen zu Ende; ein wartender Abbruch erfährt es
        // hier und antwortet.
        drop(slot);
        let event = match pulled {
            Ok(pulled) => {
                tracing::info!(
                    reference = %pulled.reference,
                    digest = %pulled.digest,
                    "an image was pulled on request, directly and not through the proxy"
                );
                v1::SandboxEvent {
                    event: Some(v1::sandbox_event::Event::ImagePulled(
                        v1::sandbox_event::ImagePulled {
                            reference: pulled.reference,
                            digest: pulled.digest,
                            image_id: pulled.id,
                        },
                    )),
                }
            }
            Err(diagnostic) => diagnostic_event(&diagnostic),
        };
        let _ = tx.blocking_send(event);
    }

    /// `Op::CancelImagePull`: bricht das Ziehen mit dieser Kennung ab und
    /// antwortet, wenn es zu Ende ist (HUM-457). `cancelled = true` nur, wenn
    /// der Adapter die Engine wirklich unterbrochen hat; läuft unter der
    /// Kennung keines, oder endete es von selbst, ist die Antwort
    /// `cancelled = false`, kein Befund ([`crate::image_pulls`]).
    async fn cancel_image_pull(
        &self,
        request: &v1::sandbox_request::CancelImagePull,
    ) -> v1::SandboxEvent {
        let id = match crate::validate::cancel_pull_id(&request.pull_id) {
            Ok(id) => id,
            Err(diagnostic) => return diagnostic_event(&diagnostic),
        };
        match self
            .image_pulls
            .cancel(id, crate::image_pulls::CANCEL_WAIT)
            .await
        {
            Ok(interrupted) => {
                match interrupted {
                    Some(0) => {
                        tracing::info!(pull_id = %id, "an image pull was cancelled on request");
                    }
                    Some(alive) => tracing::warn!(
                        pull_id = %id,
                        alive,
                        "an image pull was cancelled, but processes of it still ran"
                    ),
                    None => {}
                }
                image_pull_cancelled_event(interrupted)
            }
            Err(diagnostic) => diagnostic_event(&diagnostic),
        }
    }

    /// `Op::Changes`: die wartenden Änderungen einer Wegwerf-Sandbox
    /// (HUM-350).
    fn disposable_changes(&self, tx: &mpsc::Sender<v1::SandboxEvent>) {
        let slot = lock(&self.disposable);
        let event = match slot.as_ref().map(crate::disposable::Waiting::changes) {
            None => diagnostic_event(&crate::disposable::nothing_pending()),
            Some(Ok(changes)) => v1::SandboxEvent {
                event: Some(v1::sandbox_event::Event::Changes(changes)),
            },
            Some(Err(diagnostic)) => diagnostic_event(&diagnostic),
        };
        drop(slot);
        let _ = tx.blocking_send(event);
    }

    /// `Op::ApplyChanges`: schreibt die gewählten Änderungen und verwirft den
    /// Rest (HUM-350). Scheitert eine Prüfung vor dem ersten Schreiben, bleibt
    /// alles, wie es war.
    fn apply_changes(
        &self,
        request: &v1::sandbox_request::ApplyChanges,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        let mut slot = lock(&self.disposable);
        let Some(waiting) = slot.as_ref() else {
            drop(slot);
            let _ = tx.blocking_send(diagnostic_event(&crate::disposable::nothing_pending()));
            return;
        };
        let applied = match waiting.apply(request) {
            Ok(applied) => applied,
            Err(diagnostic) => {
                drop(slot);
                let _ = tx.blocking_send(diagnostic_event(&diagnostic));
                return;
            }
        };
        let mut events = Vec::new();
        if let Some(failed) = &applied.failed {
            events.push(diagnostic_event(failed));
        }
        if let Some(record) = applied.record
            && let Some(waiting) = slot.take()
        {
            tracing::info!(
                session = %self.session,
                sandbox = %waiting.sandbox,
                applied = record.applied.len(),
                discarded = record.discarded.len(),
                "the changes of a disposable sandbox were applied"
            );
            if let Some(diagnostic) = self.finish_layer(waiting, record) {
                events.push(diagnostic_event(&diagnostic));
            }
        }
        drop(slot);
        events.push(v1::SandboxEvent {
            event: Some(v1::sandbox_event::Event::ChangesOutcome(applied.outcome)),
        });
        for event in events {
            let _ = tx.blocking_send(event);
        }
    }

    /// `Op::DiscardChanges`: verwirft alle wartenden Änderungen (HUM-350).
    fn discard_changes(
        &self,
        request: &v1::sandbox_request::DiscardChanges,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) {
        let mut slot = lock(&self.disposable);
        let checked = match slot.as_ref() {
            None => Err(crate::disposable::nothing_pending()),
            Some(waiting) => {
                crate::disposable::check_id(waiting, &request.sandbox_id).and_then(|()| {
                    humanitl_sandbox::disposable::ensure_ended(&waiting.handle, waiting.child_start)
                })
            }
        };
        if let Err(diagnostic) = checked {
            drop(slot);
            let _ = tx.blocking_send(diagnostic_event(&diagnostic));
            return;
        }
        let Some(waiting) = slot.take() else {
            return;
        };
        drop(slot);
        let sandbox = waiting.sandbox;
        let discarded = waiting.discarded_paths();
        let failed = self.drop_layer(waiting, "discarded");
        // Was sich nicht entfernen ließ, ist nicht verworfen: kein Erfolg.
        if let Some(diagnostic) = &failed {
            let _ = tx.blocking_send(diagnostic_event(diagnostic));
            return;
        }
        let _ = tx.blocking_send(v1::SandboxEvent {
            event: Some(v1::sandbox_event::Event::ChangesOutcome(
                crate::disposable::outcome(sandbox, "discarded", Vec::new(), discarded),
            )),
        });
    }

    /// Verwirft eine Schicht und hält es in der Aufzeichnung fest.
    fn drop_layer(&self, waiting: crate::disposable::Waiting, outcome: &str) -> Option<Diagnostic> {
        let record = humanitl_sandbox::DisposableRecord {
            outcome: outcome.to_owned(),
            applied: Vec::new(),
            discarded: waiting.discarded_paths(),
        };
        tracing::info!(
            session = %self.session,
            sandbox = %waiting.sandbox,
            discarded = record.discarded.len(),
            "the changes of a disposable sandbox were discarded"
        );
        self.finish_layer(waiting, record)
    }

    /// Entfernt die Schicht und legt die Entscheidung in der Aufzeichnung
    /// ab. Eine Schicht, die sich nicht entfernen lässt, ist ein Befund; sie
    /// verschwindet spätestens beim nächsten Start des Daemons.
    fn finish_layer(
        &self,
        waiting: crate::disposable::Waiting,
        record: humanitl_sandbox::DisposableRecord,
    ) -> Option<Diagnostic> {
        // Geschriebenes bleibt geschrieben; verworfen ist erst, was weg ist.
        let claims_gone = record.outcome != "applied";
        let summary = waiting.summary(self.session, record);
        let failed = waiting
            .layer
            .discard()
            .err()
            .map(|(_, diagnostic)| diagnostic);
        if let Some(recorder) = self.recorder.as_ref()
            && (failed.is_none() || !claims_gone)
            && let Ok(json) = serde_json::to_string(&summary)
        {
            recorder.store_session_summary(self.session, summary.sandbox, &json);
        }
        failed
    }

    /// Der Schnappschuss, wie ihn die Oberfläche zeigt.
    fn snapshot(
        &self,
        plan: &v1::sandbox_request::Plan,
    ) -> Result<v1::sandbox_event::Status, Diagnostic> {
        self.snapshot_with(plan, None)
    }

    /// Derselbe Schnappschuss, mit einem Zustand, den der Aufrufer kennt und
    /// der Prozessliste noch nicht ansieht (`starting`, `stopping`).
    fn snapshot_with(
        &self,
        plan: &v1::sandbox_request::Plan,
        state: Option<v1::SandboxState>,
    ) -> Result<v1::sandbox_event::Status, Diagnostic> {
        self.snapshot_with_config(&self.config(), &self.pending_choice(), plan, state)
    }

    /// [`Inner::snapshot_with`] from this one configuration: preview and
    /// endpoint come from the same value (HUM-277).
    fn snapshot_with_config(
        &self,
        config: &Arc<Config>,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
        state: Option<v1::SandboxState>,
    ) -> Result<v1::sandbox_event::Status, Diagnostic> {
        let prepared = self.prepare_keyed_with(config, choice, plan, &[], KeyNeed::Plan)?;
        let shown = prepared.shown();
        let Facts {
            id,
            started_at,
            held,
            agent_running,
            terminal_clients,
            ..
        } = self.running_facts();
        // Der Zustand kommt vom gehaltenen Handle, nicht von der Lebendigkeit
        // des Kindes: Eine Sitzung, deren Agent sich beendet hat, läuft weiter
        // — sie hat eine Kennung, eine Startzeit und einen Stopp, der noch
        // etwas tut. `agent_running` sagt allein, ob darin noch jemand
        // arbeitet. Beides zu vermengen hieße, `stopped` mit einer Startzeit
        // zu melden (Review Codex, Befund 4).
        //
        // Ein Start, der seinen Anspruch hält, aber noch kein Handle abgelegt
        // hat, ist `starting` und nicht `stopped` (HUM-284): Ein zweiter
        // Client, der in diesem Fenster fragt (`postinst` vor einem Neustart,
        // die Statusleiste), sähe sonst keine Sitzung, wo eine anläuft.
        let state = state.unwrap_or_else(|| {
            if held {
                v1::SandboxState::Running
            } else if self.start_claimed() {
                v1::SandboxState::Starting
            } else {
                v1::SandboxState::Stopped
            }
        });
        Ok(v1::sandbox_event::Status {
            state: state.into(),
            sandbox_id: id.unwrap_or_default(),
            session_id: self.session.to_string(),
            backend: prepared.backend.name().to_owned(),
            // Die Stufe des Backends, das diese Momentaufnahme gebaut hat;
            // dasselbe, das startet oder läuft (HUM-432).
            isolation_level: crate::convert::isolation_level_to_proto(prepared.backend.isolation())
                .into(),
            egress: Some(self.egress.clone()),
            llm_endpoint: config
                .llm
                .endpoint
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            work_dir: prepared.session.work_src.display().to_string(),
            work_mode: work_mode_name(prepared.session.work_mode).to_owned(),
            started_at: started_at.map(crate::convert::timestamp),
            profile: prepared.profile.name.clone(),
            mounts: shown.mounts,
            env: shown.env,
            argv_preview: shell_line(&shown.argv),
            policy_text: shown.policy_text,
            door: shown.door,
            agent_running,
            refusals: self.running_refusals(),
            llm: self
                .llm_reach
                .current()
                .as_ref()
                .map(crate::convert::diagnostic_to_proto),
            sandbox_mode: prepared.plan_mode.mode.as_str().to_owned(),
            sandbox_mode_notice: prepared
                .plan_mode
                .notice
                .as_ref()
                .map(crate::convert::diagnostic_to_proto),
            llm_server: crate::convert::session_server_to_proto(&self.paths, &config.llm),
            // Wer eine Anfrage ohne Regel entscheidet (HUM-512), aus derselben
            // Konfiguration wie der Rest dieser Momentaufnahme.
            ask_mode: ask_mode_name(config.hold.ask_mode).to_owned(),
            // Wohin die Inferenz geht (HUM-516), aus derselben Konfiguration
            // wie `llm_endpoint`.
            cloud_inference: crate::cloud::status(&self.paths, config),
            // Wer am Terminal des Agenten hängt (#13); ohne Sandbox niemand.
            terminal_clients,
        })
    }

    /// Ob der Platz der Konfiguration gerade die einer Sitzung hält: ein
    /// Start mit Anspruch oder eine gehaltene Sandbox, die ihre schon
    /// abgelegt hat (HUM-277).
    fn holds_session_config(&self) -> bool {
        let held = {
            let pending = lock(&self.pending);
            let held = pending.claimed || lock(&self.running).is_some();
            drop(pending);
            held
        };
        held && self
            .session_config
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Der Schnappschuss, den ein Befund übrig lässt: alles, was ohne Profil
    /// noch bekannt ist, und der Zustand `failed`.
    ///
    /// Ein leerer Zustand wäre hier falsch. Die Oberfläche muss sagen können,
    /// welches Projektverzeichnis und welches Profil gemeint waren, sonst
    /// steht der Befund über einem Bildschirm ohne Bezug.
    fn failed_status(
        &self,
        plan: &v1::sandbox_request::Plan,
        diagnostic: &Diagnostic,
    ) -> v1::sandbox_event::Status {
        self.failed_status_with(&self.config(), &self.pending_choice(), plan, diagnostic)
    }

    /// [`Inner::failed_status`] from this configuration.
    fn failed_status_with(
        &self,
        config: &Config,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
        _diagnostic: &Diagnostic,
    ) -> v1::sandbox_event::Status {
        let Facts {
            id,
            started_at,
            agent_running,
            ..
        } = self.running_facts();
        v1::sandbox_event::Status {
            state: v1::SandboxState::Failed.into(),
            sandbox_id: id.unwrap_or_default(),
            session_id: self.session.to_string(),
            backend: humanitl_sandbox::PLATFORM_BACKEND_NAME.to_owned(),
            // Ein Befund ohne gebautes Backend nennt keine Stufe (HUM-432):
            // Die Stufe des Systems wäre eine Behauptung über ein Backend,
            // das womöglich gar nicht gewählt war.
            isolation_level: v1::IsolationLevel::Unspecified.into(),
            egress: Some(self.egress.clone()),
            llm_endpoint: config
                .llm
                .endpoint
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            work_dir: self.work_dir(config, choice, plan).display().to_string(),
            work_mode: work_mode_name(self.work_mode(config, choice, plan)).to_owned(),
            started_at: started_at.map(crate::convert::timestamp),
            profile: self.profile_name(config, choice, plan),
            mounts: Vec::new(),
            env: Vec::new(),
            argv_preview: String::new(),
            policy_text: String::new(),
            door: String::new(),
            agent_running,
            refusals: self.running_refusals(),
            llm: self
                .llm_reach
                .current()
                .as_ref()
                .map(crate::convert::diagnostic_to_proto),
            // Ohne Plan kein aufgelöster Modus (HUM-357).
            sandbox_mode: String::new(),
            sandbox_mode_notice: None,
            llm_server: crate::convert::session_server_to_proto(&self.paths, &config.llm),
            // Leer im Schnappschuss eines Befunds (HUM-512): Welche Sitzung
            // gemeint war, ist hier nicht sicher.
            ask_mode: String::new(),
            // Ebenso der Hinweis auf Cloud-Inferenz (HUM-516).
            cloud_inference: None,
            // Und wer am Terminal hängt (#13): Im Schnappschuss eines
            // Befunds ist nicht sicher, welche Sitzung gemeint war.
            terminal_clients: 0,
        }
    }

    /// Die Protokollzeile eines Starts; `None`, wenn nichts läuft.
    fn started_line(&self) -> Option<String> {
        let running = lock(&self.running);
        running.as_ref().map(|running| {
            format!(
                "sandbox {} started, pid {}, profile {}, work dir {}",
                running.handle.id,
                running.handle.pid,
                running.profile,
                running.work_dir.display()
            )
        })
    }

    /// Die Protokollzeile eines Stopps; `None`, wenn nichts lief.
    fn stopped_line(&self) -> Option<String> {
        let running = lock(&self.running);
        running.as_ref().map(|running| {
            let exit = running
                .handle
                .try_wait()
                .and_then(|status| status.code())
                .map_or_else(|| "signal".to_owned(), |code| code.to_string());
            format!("sandbox {} stopped, exit {}", running.handle.id, exit)
        })
    }

    /// Id, Startzeit, ob eine Sandbox gehalten wird und ob darin noch etwas
    /// läuft.
    fn running_facts(&self) -> Facts {
        let running = lock(&self.running);
        running
            .as_ref()
            .map_or_else(Facts::default, |running| Facts {
                id: Some(running.handle.id.to_string()),
                started_at: Some(running.started_at),
                held: true,
                agent_running: running.handle.try_wait().is_none(),
                terminal_clients: running.terminal_clients(),
                work_dir: Some(running.work_dir.clone()),
            })
    }

    /// Ob der Abschied schon begonnen hat; siehe [`Inner::leaving`].
    fn is_leaving(&self) -> bool {
        self.leaving.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn is_running(&self) -> bool {
        lock(&self.running)
            .as_ref()
            .is_some_and(|running| running.handle.try_wait().is_none())
    }

    /// Die Ablage der weiteren Shells der laufenden Sitzung (HUM-299).
    fn running_shells(&self) -> Option<ShellRegistry> {
        lock(&self.running)
            .as_ref()
            .map(|running| running.shells.clone())
    }

    /// Öffnet eine weitere Shell; siehe [`SandboxService::exec`]. Blockiert.
    fn open_shell(&self, request: &v1::ExecRequest) -> Result<crate::exec::Opened, Diagnostic> {
        // The same answer as `Terminal`: no session, or another one meant.
        let hub = self.terminal(&request.sandbox_id)?;
        let Some((handle, shells)) = lock(&self.running)
            .as_ref()
            .map(|running| (Arc::clone(&running.handle), running.shells.clone()))
        else {
            return Err(no_terminal(
                "no sandbox is running in this session, so there is nothing to open a shell in"
                    .to_owned(),
            ));
        };
        if handle.id != hub.sandbox() {
            return Err(no_terminal(
                "the session changed while the shell was being opened".to_owned(),
            ));
        }
        crate::exec::open(&handle, hub.sandbox(), &shells, request, hub.notices())
    }

    /// Gibt den Arbeitsordner des Depots an die Sandbox; der Wächter der
    /// Rückschrift beobachtet seine Zugangsdatei bis zum Ende (HUM-520).
    fn hand_scratch(&self, prepared: &Prepared, handle: &SandboxHandle) {
        let writeback = prepared
            .depot_agent()
            .and_then(|agent| self.writeback_for(&self.config(), &agent));
        prepared.hand_scratch_to(handle, writeback);
    }

    /// Das Terminal der laufenden Sitzung; siehe [`SandboxService::terminal`].
    fn terminal(&self, sandbox_id: &str) -> Result<TerminalHub, Diagnostic> {
        let Some(running) = lock(&self.running)
            .as_ref()
            .map(|running| running.terminal.clone())
        else {
            return Err(no_terminal(
                "no sandbox is running in this session, so there is no terminal to open again"
                    .to_owned(),
            ));
        };
        let wanted = sandbox_id.trim();
        if !wanted.is_empty() && wanted != running.sandbox().to_string() {
            return Err(no_terminal(format!(
                "this background service runs sandbox {}, not {wanted}",
                running.sandbox()
            )));
        }
        Ok(running)
    }

    /// Das Handle der laufenden Sandbox und was ein Befund über ihren Agenten
    /// braucht, unter einem Schloss.
    fn running_agent(&self) -> Option<(Arc<SandboxHandle>, AgentFacts)> {
        lock(&self.running)
            .as_ref()
            .map(|running| (Arc::clone(&running.handle), running.agent.clone()))
    }

    fn running_handle(&self) -> Option<Arc<SandboxHandle>> {
        lock(&self.running)
            .as_ref()
            .map(|running| Arc::clone(&running.handle))
    }

    /// Der Stand der verweigerten Versuche der laufenden Sandbox, für die
    /// Momentaufnahme (HUM-138); `None`, wenn keine läuft.
    fn running_refusals(&self) -> Option<v1::sandbox_event::Refusals> {
        self.running_handle()
            .map(|handle| crate::convert::refusals_to_proto(&handle.report().refusals))
    }

    /// Reicht jeden neuen Stand der verweigerten Versuche in den Strom dieses
    /// Starts, bis der Bericht der Sandbox zu ist (HUM-138).
    ///
    /// **Nur dieser eine Strom bekommt die laufenden Stände**, der des Starts,
    /// der die Sitzung begonnen hat. Ein zweites Fenster oder `humanitl run`
    /// neben der Oberfläche sieht den Stand nur in der Momentaufnahme
    /// (`Status.refusals`), wenn es sie holt; ihn über den Hub an jeden
    /// Zuhörer zu verteilen, ist HUM-202.
    ///
    /// Jede Nachricht trägt den ganzen Stand; der Shim fasst höchstens alle
    /// zwei Sekunden zusammen, also kommt auch hier keine Flut an. Meldet die
    /// Sandbox nicht (`REFUSALS off`), geht einmal `SANDBOX_019` voraus, damit
    /// eine leere Liste nicht als „nichts versucht" gelesen wird.
    ///
    /// Der Faden endet, wenn die Pipe des Berichts zu ist, wenn niemand mehr
    /// zuhört, oder [`REFUSALS_DRAIN`] nach dem Ende der Sandbox, falls die
    /// Pipe dann noch jemand hält.
    fn forward_refusals(
        &self,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let handle = self.running_handle()?;
        let tx = tx.clone();
        Some(tokio::task::spawn_blocking(move || {
            let mut seen = 0;
            let mut warned = false;
            let mut ended: Option<Instant> = None;
            loop {
                let (refusals, closed) = handle.wait_refusals(seen, REFUSALS_POLL);
                if refusals.generation > seen {
                    seen = refusals.generation;
                    if !warned && let Some(diagnostic) = refusals.unreported() {
                        warned = true;
                        let _ = tx.blocking_send(diagnostic_event(&diagnostic));
                    }
                    let event = v1::SandboxEvent {
                        event: Some(v1::sandbox_event::Event::Refusals(
                            crate::convert::refusals_to_proto(&refusals),
                        )),
                    };
                    if tx.blocking_send(event).is_err() {
                        return;
                    }
                }
                if closed || tx.is_closed() {
                    return;
                }
                if handle.try_wait().is_some() {
                    let since = *ended.get_or_insert_with(Instant::now);
                    if since.elapsed() >= REFUSALS_DRAIN {
                        return;
                    }
                }
            }
        }))
    }

    /// Meldet den Zuhörer für den Stand der Durchreiche an und beginnt den
    /// Lauf ohne Befund (HUM-251); `None` ohne Warteschlange (Fake-Modus,
    /// Tests), denn dann gibt es keine Durchreiche.
    ///
    /// **Vor dem Start des Agenten zu rufen.** Ein Agent, der sofort ein
    /// totes Modell fragt, erzeugt `Decided` und `Failed` in den ersten
    /// Millisekunden; ein Zuhörer, der sich erst nach der Prüfung der
    /// Garantien anmeldet, verpasste genau diese und meldete nie `LLM_001`.
    /// Der Empfänger puffert, was bis zu [`LlmWatch::run`] eintrifft.
    fn listen_llm(self: &Arc<Self>) -> Option<LlmWatch> {
        // Erst der Zuhörer, dann der neue Stand: Ein Ereignis dazwischen
        // gehörte sonst zu keinem Lauf.
        let events = self.notices.as_ref()?.subscribe();
        let endpoint = self
            .config()
            .llm
            .endpoint
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        self.llm_reach.begin(&endpoint);
        Some(LlmWatch {
            inner: Arc::clone(self),
            events: Some(events),
            task: None,
        })
    }

    /// Das Backend, das gestartet hat, und sein Handle; beides oder nichts.
    fn running_parts(&self) -> Option<(Backend, Arc<SandboxHandle>)> {
        lock(&self.running)
            .as_ref()
            .map(|running| (running.backend.clone(), Arc::clone(&running.handle)))
    }

    fn clear_running(&self) {
        *lock(&self.running) = None;
        self.bump_generation();
    }

    /// Profil, Sitzung und Backend für diesen Wunsch.
    #[cfg(test)]
    fn prepare_with_command(
        &self,
        plan: &v1::sandbox_request::Plan,
        command: &[OsString],
    ) -> Result<Prepared, Diagnostic> {
        self.prepare_keyed(plan, command, KeyNeed::Plan)
    }

    /// Wie `prepare_with_command`, und für einen Start mit dem
    /// Zugangsschlüssel des Modells ([`KeyNeed::Start`]).
    fn prepare_keyed(
        &self,
        plan: &v1::sandbox_request::Plan,
        command: &[OsString],
        need: KeyNeed,
    ) -> Result<Prepared, Diagnostic> {
        // Eine Aufnahme der Konfiguration für den ganzen Aufbau: Ein Start,
        // der dazwischenkommt, darf nicht die Hälfte einer Kommandozeile
        // ersetzen.
        self.prepare_keyed_with(&self.config(), &self.pending_choice(), plan, command, need)
    }

    /// [`Inner::prepare_keyed`] from this one configuration (HUM-277).
    fn prepare_keyed_with(
        &self,
        config: &Arc<Config>,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
        command: &[OsString],
        need: KeyNeed,
    ) -> Result<Prepared, Diagnostic> {
        self.prepare_picking(config, choice, plan, command, need, &BackendPick::Detect)
    }

    /// [`Inner::prepare_keyed_with`] with a choice of how the backend is
    /// searched: afresh like every start, or through the memory of the
    /// backend search until a deadline (HUM-536, the start proposal).
    fn prepare_picking(
        &self,
        config: &Arc<Config>,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
        command: &[OsString],
        need: KeyNeed,
        pick: &BackendPick<'_>,
    ) -> Result<Prepared, Diagnostic> {
        // Der eigene Schlüssel des Agenten auch für einen Plan ohne
        // aufgelöste Sitzung (GitHub #199).
        let config = with_own_key_shared(config);
        let policy = MountPolicy::from_paths(&self.paths);
        let name = self.profile_name(&config, choice, plan);
        let (profile_path, profile_origin) = self.profile_path(&name)?;
        let profile = SandboxProfile::load_validated(&profile_path, &policy)?;

        let work_src = self.work_dir(&config, choice, plan);
        // Dieselbe Regel, die das Sandbox-Backend beim Start anlegt (HUM-262),
        // und schon hier, damit `Sandbox(Plan)` und `Sandbox(Status)` einen Ordner nie
        // grün zeigen, den der Start danach verweigert. Ein Wunsch über die
        // RPC ist in `check_work_dir` schon geprüft; ein Ordner aus
        // `config.toml` kam bisher ungeprüft bis zum Start durch; seit
        // HUM-294 geht er unten durch alle drei Stufen, auch beim Plan, und
        // ein gespeicherter Ordner, den es nicht mehr gibt, ist dann schon im
        // Plan `SANDBOX_006`. Kein Ordner
        // ist für einen Plan kein Befund, sondern eine offene Wahl: Die
        // Momentaufnahme nennt dann keinen, und das Setup verlangt einen.
        // Der Start prüft dazu, dass der Ordner da ist. Der Befund nennt die
        // Quelle des Pfades (HUM-293); gesucht wird sie erst, wenn es einen
        // Befund gibt, denn für einen Ordner aus der Konfiguration heißt das,
        // sie noch einmal zu lesen.
        if need == KeyNeed::Start {
            with_source(
                |from| check_project_dir(&policy, &work_src, from),
                || self.work_dir_source(&config, choice, plan),
            )?;
        } else if !work_src.as_os_str().is_empty() {
            with_source(
                |from| policy.check_work_dir_from(&work_src, from),
                || self.work_dir_source(&config, choice, plan),
            )?;
        }
        // Der gespeicherte Ordner bekommt bei jedem Plan und Start die ganze
        // Prüfung eines Ordners über die RPC, auch die dritte Stufe (unter
        // dem Heimatverzeichnis oder erklärt), und das gegen seinen heutigen
        // aufgelösten Pfad (HUM-294). Sonst hängte ein Start, nachdem ein
        // Elternverzeichnis durch einen Verweis nach außerhalb ersetzt wurde,
        // den neuen Ort ein, den nie jemand gewählt hat.
        // Der aufgelöste Ort, der hier freigegeben ist, reist zum Backend: Es
        // bindet den Ordner nur, wenn sein geöffneter Deskriptor genau dort
        // liegt. Ein Verweis, der zwischen dieser Prüfung und dem Öffnen in
        // den Pfad kommt, erreicht die Sandbox so nicht (HUM-294, Review). Ein
        // Ordner aus der Anfrage ist schon der aufgelöste, den
        // `check_work_dir` freigegeben hat; die Vorgabe aus dem aktuellen
        // Verzeichnis prüft nur die Politik, wie bisher.
        let approved = if self.is_stored_work_dir(&config, choice, plan, &work_src) {
            Some(with_source(
                |from| {
                    crate::work_dir::check_requested(&self.paths, Some(&work_src), &work_src, from)
                },
                || self.work_dir_source(&config, choice, plan),
            )?)
        } else {
            choice
                .work_dir
                .as_ref()
                .filter(|checked| **checked == work_src)
                .cloned()
        };
        let work_mode = self.work_mode(&config, choice, plan);
        // Every session gets the adapter's contribution, whatever its command
        // (HUM-280). `humanitl run -- opencode` starts the same agent as
        // `humanitl run` (HUM-135), and since HUM-280 `humanitl run -- bash`
        // is a shell in which the person starts that agent by hand: with the
        // same model, key file, CA and configuration files, and with the
        // configured agent bound on `PATH`. The caller's own command is still
        // never bound.
        //
        // An adapter that does not exist is `CONFIG_003` for every command;
        // without that, an empty command would silently start a shell.
        let agent = self.agent_contribution(&config, &work_src, &profile, command, need)?;
        if agent.keyless && need == KeyNeed::Start {
            self.passthrough_without_key(&config);
        }

        let mut session_env = vec![(ENV_SESSION.to_owned(), self.session.to_string())];
        session_env.extend(agent.env.iter().cloned());
        session_env.extend(
            config
                .sandbox
                .env
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );

        // Wer welchen Wert geschrieben hat ([`env_origins`]): dieselbe
        // Funktion, mit der `humanitl sandbox argv` zurückhält (HUM-450). Zwei
        // Läufe über dieselbe Reihenfolge sind der Preis dafür, dass die Werte
        // weiter aus genau einer Quelle kommen
        // (`SandboxProfile::effective_env`) statt aus einer zweiten Kopie.
        let env_origin = env_origins(
            &profile,
            profile_origin,
            agent.env.iter().map(|(key, _)| key.as_str()),
            config.sandbox.env.keys().map(String::as_str),
        );

        let session = SessionContext {
            session: self.session,
            work_src,
            work_mode,
            proxy_socket_src: self.paths.proxy_socket(),
            ca_cert_src: self.paths.ca_cert_path(),
            ca_bundle_src: self.paths.ca_dir().join(CA_BUNDLE_FILE),
            shim_src: shim_path(),
            session_env,
            // A bound program rewrote the adapter's command; the caller's own
            // words would name the host path the sandbox does not have. A
            // caller's command is never rewritten: it comes back unchanged
            // from the adapter, and the bind beside it serves `PATH` only.
            // The depot points a bare name of its agent at the program's
            // place in the sandbox (HUM-518), the caller's command included.
            command: with_launcher(
                &config,
                &agent.launcher,
                if agent.program.is_some() || agent.depot.mount.is_some() {
                    agent.command.clone()
                } else {
                    Self::command(&config, command, &agent.command)
                },
            ),
            files: agent.files,
            agent_program: agent.program,
            agent_depot: agent.depot,
        };
        let warnings = agent.warnings;
        let refusal = agent.refusal;
        let depot_scratch = Mutex::new(agent.scratch);

        // Ein Schnappschuss ist eine Anzeige, kein Start: Ohne `bwrap` steht
        // die Zeile trotzdem da, und der Start scheitert später mit dem
        // Befund, der dazu gehört (`SANDBOX_001`).
        //
        // Welches Backend, entscheidet `sandbox.backend` mit der Untergrenze
        // und dem Sandbox-Profil (HUM-431). Was die Wahl ablehnt, lehnt
        // Vorschau und Start ab; zurückgefallen wird nur von der Prüfung des
        // Systems auf dasselbe Backend ohne Prüfung, nie auf ein anderes.
        let backend = self.pick_backend(&config, &profile, pick)?;
        let options = LaunchOptions {
            approved_work_dir: approved,
            // Der Kanal in den Ereignisstrom reist mit jedem Plan; der Start
            // nimmt dieselben Optionen (HUM-477).
            notices: self.sandbox_notices.clone(),
            ..LaunchOptions::default()
        };

        Ok(self.with_plan_mode(Prepared {
            env_origin,
            depot_scratch,
            warnings,
            profile,
            session,
            backend,
            options,
            overlay_preview: None,
            wanted_mode: config.sandbox.mode,
            refusal,
            fixed_terminal: None,
            plan_mode: humanitl_sandbox::ModeChoice {
                mode: SandboxMode::Direct,
                notice: None,
            },
        }))
    }

    /// The backend of a preparation: the given one (escape suite), else the
    /// one `sandbox.backend` chooses with floor and sandbox profile, found as
    /// `pick` says; a search that fails falls back to the unchecked backend
    /// for the preview, never for the kernel level under the memory.
    fn pick_backend(
        &self,
        config: &Config,
        profile: &SandboxProfile,
        pick: &BackendPick<'_>,
    ) -> Result<Backend, Diagnostic> {
        if let Some(given) = &self.backend {
            given_backend(given, &config.sandbox, &profile.sandbox.backend)?;
            Ok(given.clone())
        } else {
            let choice =
                humanitl_sandbox::choose_backend(&config.sandbox, &profile.sandbox.backend)?;
            Ok(match pick {
                BackendPick::Detect => {
                    Backend::detect(choice.name, self.paths.clone(), &config.sandbox).or_else(
                        |_| Backend::fallback(choice.name, self.paths.clone(), &config.sandbox),
                    )?
                }
                BackendPick::Searched { searches, deadline } => searches
                    .backend_within(choice.name, &config.sandbox, &self.paths, *deadline)
                    .or_else(|found| {
                        // Der Rückfall ohne Prüfung, wie beim Plan, aber nie
                        // für die Kernel-Stufe: Ihr Rückfall sucht selbst,
                        // und das kann dauern. Dann bleibt der Befund der
                        // Suche (`SANDBOX_045`, `DOCTOR_012`).
                        if choice.name == humanitl_sandbox::VM_BACKEND {
                            return Err(found);
                        }
                        Backend::fallback(choice.name, self.paths.clone(), &config.sandbox)
                    })?,
            })
        }
    }

    /// Der Modus, den ein Start ohne eigenen Wunsch bekäme, und die Schicht,
    /// die die Zeile dann zeigt (HUM-357). Ein ausdrückliches `disposable`,
    /// das hier nicht geht, zeigt die Zeile weiter mit Overlay und nennt den
    /// Befund, mit dem der Start ablehnen wird.
    fn with_plan_mode(&self, mut prepared: Prepared) -> Prepared {
        prepared.plan_mode = prepared
            .mode_choice(prepared.wanted_mode)
            .unwrap_or_else(|refusal| humanitl_sandbox::ModeChoice {
                mode: SandboxMode::Disposable,
                notice: Some(refusal),
            });
        // Warten Änderungen, lehnt der nächste Start ohne `direct` ab; die
        // Momentaufnahme sagt das, statt einen Modus ohne Hinweis zu nennen
        // (HUM-357, Review).
        if let Err(pending) = self.pending_guard(prepared.wanted_mode) {
            prepared.plan_mode.notice = Some(pending);
        }
        prepared.overlay_preview = self.overlay_preview(prepared.plan_mode.is_disposable());
        prepared
    }

    /// Was der Agent-Adapter zu dieser Sitzung beiträgt.
    fn agent_contribution(
        &self,
        config: &Config,
        work_src: &Path,
        profile: &SandboxProfile,
        command: &[OsString],
        need: KeyNeed,
    ) -> Result<AgentContribution, Diagnostic> {
        let registry = AdapterRegistry::builtin();
        let adapter =
            registry.get(&config.agent.adapter).ok_or_else(|| {
                Diagnostic::builder(codes::CONFIG_003, Severity::Blocking)
                    .why(format!(
                        "agent.adapter is {:?}, and no adapter of that name exists; known: {}",
                        config.agent.adapter,
                        registry.ids().join(", ")
                    ))
                    // Die erste Kennung nur, wenn `config set` sie nimmt; ein leeres
                    // Register schlägt nichts vor (HUM-507).
                    .maybe_fix(registry.ids().first().and_then(|id| {
                        humanitl_config::value::change_setting("agent.adapter", *id)
                    }))
                    .build()
            })?;

        // Die eigenen Optionen des Agenten gegen seine Erklärung (GitHub
        // #199), bevor irgendetwas davon in die Sandbox geht.
        let options = checked_options(config, adapter)?;
        // A shell from the caller does not wait for a locked or missing key
        // (HUM-280): it starts without one and says so. The agent the daemon
        // starts itself still stops with `LLM_009`, because without the key
        // it would only fail at its first request.
        let mut warnings = Vec::new();
        let key = match self.agent_key(config, need) {
            Ok(key) => key,
            Err(found) if !command.is_empty() && found.code == codes::LLM_009 => {
                warnings.push(started_without_key(found));
                AgentKey::None
            }
            Err(found) => return Err(found),
        };
        // A reference without a delivered key (the store gave none out, or
        // the key belongs to another endpoint) is no key for the session:
        // the adapter sees the configuration without it, so its files,
        // environment and passthrough are those of a session without a key
        // (HUM-517, review).
        let keyless = config.llm.api_key_ref.is_some() && matches!(key, AgentKey::None);
        let mut llm = config.llm.clone();
        llm.api_key_ref = llm.api_key_ref.filter(|_| !keyless);
        let sign_in = self.agent_sign_in(adapter, &llm, &key, need, &mut warnings);

        let ctx = AgentContext::new(self.session, work_src.to_path_buf(), llm)
            // Das Kommando, das wirklich läuft: das genannte, sonst das der
            // Konfiguration. Der Adapter prüft damit den Pfad, der gestartet
            // wird, und nicht einen anderen, den er auf dem Host fände
            // (`AGENT_004` nannte sonst eine Datei, die niemand aufrufen
            // wollte). Die Herkunft geht mit: Ein Befund über ein Kommando von
            // der Kommandozeile darf nicht `agent.command` anfassen.
            .with_host_path(self.paths.env().non_empty("PATH").map(OsString::from))
            .with_host_home(self.paths.env().non_empty("HOME").map(PathBuf::from))
            .with_language(config.ui.language)
            .with_hold(config.hold.for_agent(&config.egress))
            .with_briefing(config.agent.briefing.clone())
            .with_options(options)
            .with_inference(config.agents.inference(&config.agent.adapter))
            .with_home(
                config
                    .sandbox
                    .env
                    .get("HOME")
                    .or_else(|| profile.env.get("HOME"))
                    .map_or_else(
                        || PathBuf::from(humanitl_sandbox::DEFAULT_HOME),
                        PathBuf::from,
                    ),
            )
            .with_config_home(config.sandbox.env.get("XDG_CONFIG_HOME").map(PathBuf::from))
            // Was die Sandbox sieht, kommt aus dem Profil: Einhängungen, Verweise
            // und Überdeckungen in einem Stück (HUM-139). Der Suchpfad ist der
            // wirksame, also `sandbox.env` vor `[env]` des Profils — dieselbe
            // Reihenfolge, die der Start selbst anwendet; eine Vorprüfung gegen
            // einen anderen PATH als den, unter dem das `exec` läuft, beantwortet
            // die falsche Frage.
            .with_sandbox_view(humanitl_sandbox::SandboxView::of_platform(
                profile,
                Some(work_src),
            ))
            .with_sandbox_path(
                humanitl_sandbox::agent::effective_sandbox_path(
                    config
                        .sandbox
                        .env
                        .get("PATH")
                        .or_else(|| profile.env.get("PATH"))
                        .map(String::as_str),
                )
                .map(OsString::from),
            )
            .with_work_dir_sandbox(profile.mounts.work.dst.clone())
            .with_llm_key(key)
            .with_sign_in(sign_in);
        let ctx = if command.is_empty() {
            ctx.with_command_override(
                config
                    .agent
                    .command
                    .as_ref()
                    .map(|parts| parts.iter().map(OsString::from).collect()),
            )
        } else {
            ctx.with_command_from_caller(command.to_vec())
        };
        // An agent outside the sandbox's mounts, for example in
        // `~/.opencode/bin`, is bound read-only as one file and the command
        // points at it (HUM-278). A command from the caller stays as it is
        // and is never bound; the configured agent is bound beside it, so a
        // shell finds it on `PATH` (HUM-280). An agent from the depot is
        // never searched or bound on the host (HUM-518, `plan_depot`).
        let depot = self.plan_depot(config, adapter, &ctx, need)?;
        warnings.extend(depot.warnings);
        let mut command = depot.command;
        let program = depot
            .host_bind
            .then(|| host_program(config, &ctx, adapter, &mut command))
            .flatten();
        if cfg!(target_os = "macos") && !ctx.agent_command_from_caller {
            command = adapter.on_shared_loopback(command);
        }
        Ok(AgentContribution {
            command,
            program,
            env: adapter.env(&ctx),
            files: adapter.files(&ctx)?,
            warnings,
            depot: depot.session,
            scratch: depot.scratch,
            launcher: adapter.launcher(&ctx),
            keyless,
            refusal: start_refusal(need, adapter, &ctx),
        })
    }

    /// Puts the passthrough of a session without a key in place of the one
    /// `apply_resolved` installed from the key reference (HUM-517, review):
    /// a passthrough an adapter declares only with a key (the Gemini API for
    /// `agy`, Codex's own provider) must not stay open, unheld, for a
    /// session whose key never arrived. The rest of the bundled group stays
    /// as it is; the next session installs its own group.
    fn passthrough_without_key(&self, config: &Config) {
        let Some(store) = self.rules.as_ref() else {
            return;
        };
        let mut keyless = config.clone();
        keyless.llm.api_key_ref = None;
        let rest = store
            .list()
            .into_iter()
            // The bundled group: `set_bundled` marks every rule of it.
            .filter(|stored| stored.rule.bundled && !stored.rule.passthrough_llm)
            .map(|stored| stored.rule);
        let bundled: Vec<humanitl_core::rule::Rule> = crate::session::session_passthrough(&keyless)
            .into_iter()
            .chain(rest)
            .collect();
        store.set_bundled(&bundled);
    }

    /// Das Agent-Depot dieser Sitzung (HUM-518), mit der Sperre des
    /// Dienstes; nur ein Start legt den Arbeitsordner an.
    fn plan_depot(
        &self,
        config: &Config,
        adapter: &dyn humanitl_sandbox::agent::AgentAdapter,
        ctx: &AgentContext,
        need: KeyNeed,
    ) -> Result<humanitl_sandbox::agent::depot::DepotPlan, Diagnostic> {
        use humanitl_sandbox::agent::depot::{DepotInput, Purpose, plan_session, seal};
        let purpose = if need == KeyNeed::Start {
            Purpose::Start
        } else {
            Purpose::Preview
        };
        let mut warnings = Vec::new();
        // Ein `agents.encrypt_credentials`, das von Hand in `config.toml`
        // kam, gilt ab dem nächsten Start (HUM-523). Scheitert das
        // Nachziehen, startet die Sitzung mit dem Stand auf der Platte, und
        // der Befund steht dabei.
        if purpose == Purpose::Start
            && let Err(mut found) = seal::reconcile(&self.paths, &self.credential_keys)
        {
            found.severity = Severity::Warning;
            warnings.push(found);
        }
        let mut plan = plan_session(&DepotInput {
            config,
            lock: &self.source_lock,
            paths: &self.paths,
            session: self.session,
            adapter: adapter.id(),
            command: &adapter.command(ctx),
            from_caller: ctx.agent_command_from_caller,
            purpose,
            keys: Some(&self.credential_keys),
        })?;
        plan.warnings.extend(warnings);
        Ok(plan)
    }

    /// Was der Adapter vom Zugangsschlüssel des Modells bekommt (HUM-140).
    ///
    /// Ein Plan bekommt nur die Ansage, ein Start den Schlüssel selbst. Bevor
    /// ihn der Adapter sieht, steht er in den Masken der Aufzeichnung: Die
    /// erste Anfrage des Agenten an das Modell trägt ihn schon.
    ///
    /// # Errors
    ///
    /// `LLM_009`, wenn der Speicher den Schlüssel nicht herausgibt, und
    /// `CONFIG_003`, wenn `llm.api_key_ref` kein Verweis ist (die Prüfung der
    /// Konfiguration lässt das nicht zu; ein Resolver ohne sie schon).
    fn agent_key(&self, config: &Config, need: KeyNeed) -> Result<AgentKey, Diagnostic> {
        let Some(text) = config.llm.api_key_ref.as_deref() else {
            return Ok(AgentKey::None);
        };
        // Status and session decide alike which key a session would get
        // ([`announced_key`], GitHub #191); only the lookup follows here.
        let key_ref = KeyRef::parse(text).ok_or_else(|| {
            Diagnostic::builder(codes::CONFIG_003, Severity::Error)
                .why(format!(
                    "llm.api_key_ref = {text:?} is not a reference to an access key; it takes \
                     secret-service:humanitl/NAME, keychain:humanitl/NAME or file:NAME"
                ))
                .fix(FixAction::CopyCommand("humanitl llm key set".to_owned()))
                .build()
        })?;
        // Die Regel des Ladens, noch einmal an der Stelle, die den Schlüssel
        // holt (HUM-289): Er geht nur mit dem Endpunkt desselben Eintrags.
        if !config.llm.key_goes_with_endpoint() {
            tracing::warn!(
                key_ref = %key_ref,
                "the access key does not belong to the configured endpoint; it is not given to \
                 the agent"
            );
            return Ok(AgentKey::None);
        }
        if need == KeyNeed::Plan {
            return Ok(AgentKey::Withheld);
        }
        let key = self.keys.lookup(&key_ref)?;
        if let Some(recorder) = &self.recorder {
            let (authority, header) = key_target(config);
            recorder.mask_secret_in(key.expose(), authority.as_deref(), header);
        }
        Ok(AgentKey::Key(key))
    }

    /// The token of the stored sign-in of `adapter` for this session
    /// (GitHub #191), by its one rule (`AgentAdapter::takes_sign_in`) over
    /// the session's model configuration and key: `None` when the adapter
    /// has no such sign-in, a gateway or a key wins, or none is stored;
    /// [`AgentKey::Withheld`] for a plan, which reads no secret; the token
    /// for a start, masked in the recording at its target from here on.
    ///
    /// A token the store does not give out costs the start nothing: the
    /// session starts without it, the agent asks for a sign-in, and a
    /// warning says why.
    fn agent_sign_in(
        &self,
        adapter: &dyn humanitl_sandbox::AgentAdapter,
        llm: &humanitl_config::LlmConfig,
        key: &AgentKey,
        need: KeyNeed,
        warnings: &mut Vec<Diagnostic>,
    ) -> AgentKey {
        let Some(form) = adapter.sign_in_form() else {
            return AgentKey::None;
        };
        if !adapter.takes_sign_in(llm, key)
            || humanitl_sandbox::agent::depot::sign_in::stored(
                &self.paths,
                adapter.id(),
                &form,
                SystemTime::now(),
            )
            .is_none()
        {
            return AgentKey::None;
        }
        if need == KeyNeed::Plan {
            return AgentKey::Withheld;
        }
        match humanitl_sandbox::agent::depot::sign_in::lookup(&self.paths, &self.keys, adapter.id())
        {
            Ok(Some(token)) => {
                if let Some(recorder) = &self.recorder {
                    let authority = adapter.inference_endpoint(llm).and_then(|endpoint| {
                        Some(format!(
                            "{}:{}",
                            endpoint.host_str()?,
                            endpoint.port_or_known_default()?
                        ))
                    });
                    recorder.mask_secret_in(token.expose(), authority.as_deref(), "authorization");
                }
                AgentKey::Key(token)
            }
            Ok(None) => AgentKey::None,
            Err(found) => {
                warnings.push(
                    Diagnostic::builder(codes::AGENT_014, Severity::Warning)
                        .why(format!(
                            "the stored sign-in of {} could not be read ({}); the session starts \
                             without it, and the agent asks for a sign-in",
                            adapter.id(),
                            found.why
                        ))
                        .fix(FixAction::CopyCommand(format!(
                            "humanitl agents login {}",
                            adapter.id()
                        )))
                        .build(),
                );
                AgentKey::None
            }
        }
    }

    /// Der Befehl in der Sandbox: der des Aufrufers, sonst der des Adapters,
    /// sonst der aus `agent.command`, sonst die Shell.
    fn command(
        config: &Config,
        requested: &[OsString],
        from_adapter: &[OsString],
    ) -> Vec<OsString> {
        if !requested.is_empty() {
            return requested.to_vec();
        }
        if !from_adapter.is_empty() {
            return from_adapter.to_vec();
        }
        config
            .agent
            .command
            .as_ref()
            .filter(|command| !command.is_empty())
            .map_or_else(
                || vec![OsString::from(SANDBOX_SHELL)],
                |command| command.iter().map(OsString::from).collect(),
            )
    }

    /// Der Profilname dieses Wunsches, sonst der der laufenden Sandbox, sonst
    /// der zuletzt gewählte, sonst der der Konfiguration.
    ///
    /// Die Reihenfolge ist eine Aussage: Was läuft, gilt vor dem, was gewählt
    /// ist, und das vor dem, was konfiguriert ist. Sonst zeigte der Bildschirm
    /// während einer Sitzung das Profil, das beim nächsten Start gälte, und
    /// nicht das, unter dem der Agent gerade arbeitet.
    fn profile_name(
        &self,
        config: &Config,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
    ) -> String {
        if !plan.profile.trim().is_empty() {
            return plan.profile.trim().to_owned();
        }
        if let Some(running) = lock(&self.running).as_ref() {
            return running.profile.clone();
        }
        if let Some(chosen) = choice.profile.clone() {
            return chosen;
        }
        config.sandbox.profile.clone()
    }

    /// Das Projektverzeichnis dieses Wunsches, sonst das der laufenden
    /// Sandbox, sonst das des Starts, der gerade anläuft, sonst
    /// `sandbox.work_dir` der Konfiguration, sonst der leere Pfad.
    ///
    /// Der leere Pfad heißt „niemand hat gewählt": Das Setup verlangt dann
    /// eine Auswahl (`CONFIG_013`), und ein Start lehnt mit `SANDBOX_053` ab
    /// (HUM-532). Das Arbeitsverzeichnis des Daemons ist nie die Vorgabe: Ein
    /// Starter des Desktops startet ihn irgendwo, und der Agent sähe einen
    /// Ordner, den niemand gewählt hat (bis HUM-532 die Vorgabe aus HUM-262).
    fn work_dir(
        &self,
        config: &Config,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
    ) -> PathBuf {
        // Der Wunsch dieses Aufrufs, aber in der Fassung, die `check_work_dir`
        // aufgelöst hat: `remember` hat ihn unmittelbar davor abgelegt. Die
        // rohe Zeichenkette der Leitung wird nie eingehängt — sonst prüfte
        // der Dienst den aufgelösten Pfad und hängte den geschriebenen ein,
        // und die Prüfung sagte über die Einhängung nichts aus.
        if !plan.work_dir.trim().is_empty()
            && let Some(checked) = choice.work_dir.clone()
        {
            return checked;
        }
        if let Some(running) = lock(&self.running).as_ref() {
            return running.work_dir.clone();
        }
        if let Some(starting) = choice.work_dir.clone() {
            return starting;
        }
        config.sandbox.work_dir.clone().unwrap_or_default()
    }

    /// Ob `work_src` der Ordner aus `sandbox.work_dir` ist (HUM-294): kein
    /// Ordner in der Anfrage, keiner eines laufenden Starts, keine laufende
    /// Sitzung, und die Konfiguration nennt genau ihn. Einen Ordner aus der
    /// Anfrage hat [`crate::work_dir::check_requested`] schon geprüft, den
    /// einer laufenden Sitzung prüfte ihr Start.
    fn is_stored_work_dir(
        &self,
        config: &Config,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
        work_src: &Path,
    ) -> bool {
        plan.work_dir.trim().is_empty()
            && choice.work_dir.is_none()
            && lock(&self.running).is_none()
            && config.sandbox.work_dir.as_deref() == Some(work_src)
    }

    /// Woher der Ordner kommt, den [`Self::work_dir`] für diesen Wunsch
    /// nennt (HUM-293): die Quelle, die der Client zu seinem `work_dir`
    /// angibt, sonst die Herkunft von `sandbox.work_dir`, sonst das aktuelle
    /// Verzeichnis des Daemons.
    ///
    /// Für `sandbox.work_dir` liest das die Konfiguration noch einmal; die
    /// Aufnahme im Dienst kennt Werte, aber nicht ihre Herkunft. Scheitert
    /// das Lesen, ist die Quelle die Datei, die `SetConfig` schreibt.
    fn work_dir_source(
        &self,
        config: &Config,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
    ) -> WorkDirSource {
        if !plan.work_dir.trim().is_empty() && choice.work_dir.is_some() {
            return choice.work_dir_source.clone().unwrap_or_else(|| {
                crate::work_dir::source_from_proto(plan.work_dir_source.as_ref())
            });
        }
        if let Some(running) = lock(&self.running).as_ref() {
            return running.work_dir_source.clone();
        }
        if choice.work_dir.is_some() {
            return choice
                .work_dir_source
                .clone()
                .unwrap_or(WorkDirSource::Request);
        }
        if config.sandbox.work_dir.is_none() {
            return WorkDirSource::CurrentDir;
        }
        let file = self.paths.config_path();
        match self.resolver.current() {
            Ok(now) if now.config.sandbox.work_dir.is_some() => {
                crate::work_dir::configured_source(&now, &file)
            }
            Ok(_) | Err(_) => WorkDirSource::ConfigFile(file),
        }
    }

    /// Der Modus dieses Wunsches, sonst der der laufenden Sandbox, sonst der
    /// zuletzt gewählte, sonst der der Konfiguration.
    fn work_mode(
        &self,
        config: &Config,
        choice: &PlanChoice,
        plan: &v1::sandbox_request::Plan,
    ) -> WorkMode {
        match plan.work_mode.trim().to_ascii_lowercase().as_str() {
            "ro" => WorkMode::Ro,
            "rw" => WorkMode::Rw,
            _ => {
                if let Some(running) = lock(&self.running).as_ref() {
                    return running.work_mode;
                }
                choice.work_mode.unwrap_or(config.sandbox.work_mode)
            }
        }
    }

    /// Die Datei des Sandbox-Profils samt der Herkunft ihrer Werte; dieselbe
    /// Suche wie in der Kommandozeile, damit beide dieselbe Politik lesen.
    ///
    /// Der eigene Ordner des Nutzers steht vorn und gilt als von Hand
    /// geschrieben ([`v1::ValueOrigin::User`]); die Verzeichnisse einer
    /// Installation und der Arbeitsbaum liefern das mitgelieferte Profil.
    ///
    /// # Errors
    ///
    /// `CONFIG_003`, wenn der Name kein Name ist ([`check_profile_name`]),
    /// `CONFIG_001`, wenn es die Datei nirgends gibt.
    fn profile_path(&self, name: &str) -> Result<(PathBuf, v1::ValueOrigin), Diagnostic> {
        sandbox_profile_path(&self.paths, name)
    }
}

/// Das Sandbox-Profil `name`, geladen und geprüft wie vor einem Start; für die
/// Doctor-Zeile `agent_install` (GitHub #188), die es ohne Dienst braucht.
///
/// # Errors
///
/// `CONFIG_001`, wenn es kein solches Profil gibt, und die Befunde von
/// [`SandboxProfile::load_validated`].
pub fn load_profile(
    paths: &humanitl_config::Paths,
    name: &str,
) -> Result<SandboxProfile, Diagnostic> {
    let (path, _) = sandbox_profile_path(paths, name)?;
    SandboxProfile::load_validated(&path, &MountPolicy::from_paths(paths))
}

/// Wo das Sandbox-Profil `name` liegt, und woher es kommt; siehe
/// `Inner::profile_path`. Eine freie Funktion, weil auch die Doctor-Zeile
/// `agent_install` das Profil braucht, ohne dass ein Dienst läuft (GitHub
/// #188).
fn sandbox_profile_path(
    paths: &humanitl_config::Paths,
    name: &str,
) -> Result<(PathBuf, v1::ValueOrigin), Diagnostic> {
    check_profile_name(name)?;
    let file = format!("{name}.toml");
    let own = paths.profiles_dir().join("sandbox").join(&file);
    if own.is_file() {
        return Ok((own, v1::ValueOrigin::User));
    }
    let mut candidates = vec![own];
    candidates.extend(tree_dirs().map(|dir| dir.join(&file)));
    candidates.extend(
        PROFILE_DIRS
            .iter()
            .map(|dir| Path::new(dir).join(PROFILE_SUBDIR).join(&file)),
    );
    candidates
        .iter()
        .find(|path| path.is_file())
        .map(|path| (path.clone(), v1::ValueOrigin::Profile))
        .ok_or_else(|| {
            let looked = candidates
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            Diagnostic::builder(codes::CONFIG_001, Severity::Blocking)
                .why(format!(
                    "no sandbox profile {name}; looked at {looked}. A profile from the \
                     working directory is not searched"
                ))
                .fix(FixAction::ChangeSetting {
                    key: "sandbox.profile".to_owned(),
                    value: "default".to_owned(),
                })
                .build()
        })
}

/// Was von der laufenden Sandbox bekannt ist.
#[derive(Debug, Default)]
struct Facts {
    /// Die Kennung der Sandbox, solange eine gehalten wird.
    id: Option<String>,
    /// Wann sie gestartet wurde.
    started_at: Option<SystemTime>,
    /// Ob überhaupt eine gehalten wird. Das ist der Zustand.
    held: bool,
    /// Ob in ihr noch ein Prozess lebt. Das ist etwas anderes.
    agent_running: bool,
    /// Wie viele Clients an ihrem Terminal hängen (#13).
    terminal_clients: u32,
    /// Ihr Projektordner auf dem Host, für den Befund eines zweiten Starts
    /// (`CLI_005`, #13).
    work_dir: Option<PathBuf>,
}

/// The agent program bound from the host (HUM-278, HUM-280): beside a
/// caller's command the configured agent, otherwise the command's own
/// program, which then names its place in the sandbox.
fn host_program(
    config: &Config,
    ctx: &AgentContext,
    adapter: &dyn humanitl_sandbox::agent::AgentAdapter,
    command: &mut [OsString],
) -> Option<humanitl_sandbox::agent::AgentProgram> {
    if ctx.agent_command_from_caller {
        humanitl_sandbox::agent::plan_configured_agent(
            ctx,
            adapter,
            config
                .agent
                .command
                .as_ref()
                .map(|parts| parts.iter().map(OsString::from).collect()),
        )
    } else {
        humanitl_sandbox::agent::bind_agent_program(ctx, command)
    }
}

/// No start against a missing model server and no `own` for an agent
/// without own providers (GitHub #112): the one check of the adapter's
/// preflight a start of the daemon makes itself
/// ([`humanitl_sandbox::agent::inference::finding`]), for the agent the
/// daemon starts. A plan carries none and still shows the session; the
/// start refuses after the backend's plan, so a refusal of the backend or of
/// its limits still comes first ([`Inner::launch_with`]).
fn start_refusal(
    need: KeyNeed,
    adapter: &dyn humanitl_sandbox::AgentAdapter,
    ctx: &AgentContext,
) -> Option<Diagnostic> {
    (need == KeyNeed::Start)
        .then(|| humanitl_sandbox::agent::inference::finding(adapter, ctx))
        .flatten()
}

/// Was der Agent-Adapter beisteuert.
#[derive(Debug, Default)]
struct AgentContribution {
    command: Vec<OsString>,
    /// The agent program bound from outside the mounts (HUM-278).
    program: Option<humanitl_sandbox::agent::AgentProgram>,
    env: Vec<(String, String)>,
    files: Vec<SandboxFile>,
    /// Findings that do not stop the start, such as a shell without the key
    /// (HUM-280).
    warnings: Vec<Diagnostic>,
    /// What the session gets from the agent depot (HUM-518).
    depot: humanitl_sandbox::agent::depot::DepotSession,
    /// The depot's scratch of a start, handed to the sandbox at its launch.
    scratch: Option<humanitl_sandbox::agent::depot::Scratch>,
    /// The adapter's words in front of the agent's final command
    /// ([`humanitl_sandbox::AgentAdapter::launcher`], HUM-514).
    launcher: Vec<OsString>,
    /// `llm.api_key_ref` is set and no key reached the session (HUM-517).
    keyless: bool,
    /// Why the agent of a start has nowhere to send its inference
    /// (`LLM_012`, `LLM_013`, GitHub #112); only for a start.
    refusal: Option<Diagnostic>,
}

/// The final command with the adapter's launcher in front, when the command
/// is the configured agent (HUM-514). A caller's shell or another program
/// stays as it is: the launcher hands a secret to the agent and to nothing
/// else.
fn with_launcher(config: &Config, launcher: &[OsString], command: Vec<OsString>) -> Vec<OsString> {
    if launcher.is_empty() || !humanitl_sandbox::agent::command_is_the_agent(config, &command) {
        return command;
    }
    launcher.iter().cloned().chain(command).collect()
}

/// Was ein Sandbox-Profil, das sich nicht lesen lässt, beim Auflösen eines
/// Plans heißt ([`Inner::plan_sandbox_with`], HUM-500).
#[derive(Clone, Copy, Debug)]
enum ProfileRead {
    /// Es verlangt kein Backend: die Liste der Backends.
    Tolerant,
    /// Sein Befund gilt, wie beim Start: das Ziehen eines Abbilds.
    Strict,
}

/// Prüft ein gesetztes Backend gegen die Wahl aus `sandbox.backend`
/// (HUM-435, [`SandboxPorts::backend`]).
///
/// Die Wahl läuft wie ohne gesetztes Backend durch
/// [`humanitl_sandbox::choose_backend`], mit Sandbox-Profil und Untergrenze.
/// Nennt sie ein anderes Backend, scheitert der Start mit `SANDBOX_034`,
/// statt still eines zu nehmen, das niemand gewählt hat. `SANDBOX_048` gilt
/// als erfüllt, wenn die Konfiguration genau dieses Backend nennt: Die Wahl
/// prüft die Zulassung zuletzt, alles davor hat dann schon gehalten.
fn given_backend(
    given: &Backend,
    sandbox: &humanitl_config::SandboxRef,
    profile_backend: &str,
) -> Result<(), Diagnostic> {
    let choice = humanitl_sandbox::choose_backend(sandbox, profile_backend);
    given_against_choice(choice.map(|choice| choice.name), given.name(), sandbox)
}

/// [`given_backend`] nach der Wahl: `choice` ist ihr Ergebnis, `given` der
/// Name des gesetzten Backends. Getrennt, damit die Tests die Ablehnung
/// einer nicht zugelassenen Stufe (`SANDBOX_048`) einsetzen können, die seit
/// HUM-449 keine Stufe dieses Builds mehr auslöst (HUM-493).
fn given_against_choice(
    choice: Result<&'static str, Diagnostic>,
    given: &'static str,
    sandbox: &humanitl_config::SandboxRef,
) -> Result<(), Diagnostic> {
    let chosen = match choice {
        Ok(chosen) => chosen,
        Err(refused)
            if refused.code == codes::SANDBOX_048
                && humanitl_sandbox::backend_name(sandbox.backend) == given =>
        {
            given
        }
        Err(refused) => return Err(refused),
    };
    if chosen == given {
        return Ok(());
    }
    Err(Diagnostic::builder(codes::SANDBOX_034, Severity::Blocking)
        .why(format!(
            "this service starts with the backend {given:?}, and sandbox.backend chose {chosen:?}"
        ))
        .maybe_fix(humanitl_config::value::change_setting(
            "sandbox.backend",
            given,
        ))
        .build())
}

fn started_without_key(mut found: Diagnostic) -> Diagnostic {
    found.severity = Severity::Warning;
    found.why = format!(
        "{}; the session starts anyway, without the key, and an agent started in it has no          access key for the model; a passthrough to the model that needs the key is not set",
        found.why
    );
    found
}

/// Profil, Sitzung und Backend eines Schnappschusses.
#[derive(Debug)]
struct Prepared {
    profile: SandboxProfile,
    session: SessionContext,
    backend: Backend,
    /// Die Optionen, mit denen jeder Start aus diesem Plan beginnt: der
    /// geprüfte Projektordner (HUM-294). Was nur ein Start weiß
    /// (Pseudoterminal, Schicht, Zuhörer), kommt dort dazu.
    options: LaunchOptions,
    /// Der Arbeitsordner des Agent-Depots eines Starts (HUM-518): Er geht
    /// beim Start an die Sandbox, sonst mit diesem Plan.
    depot_scratch: Mutex<Option<humanitl_sandbox::agent::depot::Scratch>>,
    /// Wer den Wert jeder Umgebungsvariablen zuletzt geschrieben hat.
    ///
    /// Dieselbe Reihenfolge, in der [`SandboxProfile::effective_env`]
    /// zusammenführt; der letzte Schreiber gewinnt. Ein Schlüssel, der hier
    /// fehlt, gilt als von Hand geschrieben und wird zurückgehalten.
    env_origin: BTreeMap<String, v1::ValueOrigin>,
    /// Befunde der Vorbereitung, die den Start nicht aufhalten (HUM-280).
    warnings: Vec<Diagnostic>,
    /// Die Schicht, die die Zeile zeigt, wenn der Plan eine Wegwerf-Sandbox
    /// ist (HUM-350, HUM-357). Die echte entsteht erst beim Start und trägt
    /// dann eine eigene Kennung an der Stelle von `LAYER`.
    overlay_preview: Option<humanitl_sandbox::OverlayDirs>,
    /// `sandbox.mode` aus der Aufnahme der Konfiguration, die diesen Plan
    /// gebaut hat (HUM-357).
    wanted_mode: SandboxMode,
    /// [`Prepared::wanted_mode`], aufgelöst gegen das System: der Modus eines
    /// Starts ohne eigenen Wunsch, mit dem Grund einer Abweichung (HUM-357).
    plan_mode: humanitl_sandbox::ModeChoice,
    /// Why the agent of this start has nowhere to send its inference
    /// (`LLM_012`, `LLM_013`, GitHub #112). [`Inner::launch_with`] refuses
    /// the start with it after the backend's plan; a plan carries none.
    refusal: Option<Diagnostic>,
    /// A terminal size the run keeps for its whole life, `None` for the
    /// default size that clients change (GitHub #191: the sign-in with a
    /// token gets a terminal wide enough for any token).
    fixed_terminal: Option<(u16, u16)>,
}

/// Was ein Schnappschuss über den Plan sagt, aus einem Guss.
#[derive(Debug)]
struct Shown {
    argv: Vec<OsString>,
    mounts: Vec<v1::Mount>,
    env: Vec<v1::EnvVar>,
    policy_text: String,
    door: String,
}

impl Prepared {
    /// The agent whose depot this plan mounts (HUM-518).
    fn depot_agent(&self) -> Option<String> {
        let mount = self.session.agent_depot.mount.as_ref()?;
        Some(mount.agent.clone())
    }

    /// Der Arbeitsordner des Depots geht mit der Sandbox (HUM-518); bis
    /// zum Start räumt ihn sein Wert weg, wenn Plan oder Start scheitern.
    fn hand_scratch_to(
        &self,
        handle: &SandboxHandle,
        writeback: Option<humanitl_sandbox::agent::depot::writeback::Writeback>,
    ) {
        if let Some(scratch) = lock(&self.depot_scratch).take() {
            scratch.hand_to_with(handle, writeback);
        }
    }

    /// Profil, Sitzung und Optionen dieses Plans als Anfrage an das Backend.
    fn request(&self) -> PlanRequest<'_> {
        PlanRequest::new(&self.profile, &self.session, &self.options)
    }

    /// Löst `wanted` für diesen Plan auf (HUM-357); siehe
    /// [`humanitl_sandbox::resolve_mode`].
    fn mode_choice(&self, wanted: SandboxMode) -> Result<humanitl_sandbox::ModeChoice, Diagnostic> {
        humanitl_sandbox::resolve_mode(wanted, || self.disposable_support())
    }

    /// Ob dieser Plan eine Wegwerf-Sandbox bekommen kann: unter Linux ein
    /// Sandbox-Backend mit Overlay, das Projekt schreibbar, das
    /// Laufzeitverzeichnis auf tmpfs (HUM-357); unter macOS ein schreibbares
    /// Projekt (HUM-374).
    ///
    /// Das Laufzeitverzeichnis, unter dem die Schicht entstünde, kommt aus
    /// den Pfaden des Backends; der Dienst gibt ihm seine eigenen
    /// (`Backend::detect`).
    fn disposable_support(&self) -> Result<(), Diagnostic> {
        self.backend.disposable_support(&self.request())
    }

    /// Wer den Wert dieser Variablen geschrieben hat; unbekannt zählt als
    /// von Hand geschrieben, damit die Vorgabe zurückhält.
    fn origin_of(&self, key: &str) -> v1::ValueOrigin {
        origin_in(&self.env_origin, key)
    }

    /// Ob der Wert dieser Variablen angezeigt werden darf.
    fn shows(&self, key: &str) -> bool {
        shows_env_value(key, self.origin_of(key))
    }

    /// Was eine Sitzung mit diesem Plan täte, vom Backend und ohne
    /// Seiteneffekt (HUM-429), mit [`WITHHELD_PLACEHOLDER`] anstelle jedes
    /// Werts in der Zeile, den auch die Umgebungstabelle zurückhält.
    ///
    /// Der Daemon startet jede Sitzung an seinem eigenen Pseudoterminal; die
    /// Vorschau fragt deshalb mit einem, damit die Zeile die ist, die
    /// startet (HUM-280). Eine Wegwerf-Sandbox zeigt ihre Schicht
    /// ([`Prepared::overlay_preview`]).
    ///
    /// **Nur zur Anzeige.** Gestartet wird der Plan, den das Backend beim
    /// Start selbst baut; diese Zeile geht an die Oberfläche und über sie in
    /// die Zwischenablage.
    fn preview(&self) -> PlanPreview {
        let mut options = self.options.clone();
        options.stdio = StdioMode::Pty {
            cols: PREVIEW_COLS,
            rows: PREVIEW_ROWS,
        };
        if let Some(overlay) = &self.overlay_preview {
            options.disposable = Some(DisposableLayer::Overlay(overlay.clone()));
        }
        let mut preview =
            self.backend
                .preview(&PlanRequest::new(&self.profile, &self.session, &options));
        // Dieselbe Entscheidung wie in der Umgebungstabelle
        // ([`Prepared::shows`]) und keine zweite daneben: Wo die Tabelle
        // Punkte zeigt und die Zeile den Wert, wäre die Zusage gebrochen.
        withhold_hidden(&mut preview, &self.env_origin);
        preview
    }

    /// Die vollständige Kommandozeile der Vorschau, `argv[0]` ist das
    /// Programm ([`Prepared::preview`]).
    fn argv(&self) -> Vec<OsString> {
        self.preview().argv
    }

    /// Was der Schnappschuss von diesem Plan zeigt: alles aus derselben
    /// Vorschau des Backends, für jedes Backend gleich (HUM-429).
    fn shown(&self) -> Shown {
        let preview = self.preview();
        Shown {
            mounts: preview.policy.iter().map(mount_of_row).collect(),
            env: env_of(self, &preview),
            door: preview.door.describe(),
            policy_text: preview.policy_text.unwrap_or_default(),
            argv: preview.argv,
        }
    }
}

/// Die Geometrie, mit der die Vorschau nach einem Pseudoterminal fragt. Sie
/// steht nirgends in der Zeile; es zählt nur, dass es eines gibt.
const PREVIEW_COLS: u16 = 80;
/// Siehe [`PREVIEW_COLS`].
const PREVIEW_ROWS: u16 = 24;

/// Eine Zeile der Tabelle des Backends als Zeile des Protokolls.
///
/// Was vor dem Ziel steht, ist je nach Art etwas anderes, und nur in einem
/// Fall ein Pfad auf dem Rechner: Eine Datei aus dem Speicher hat keine
/// Quelle, und das Ziel eines Verweises liegt in der Sandbox und bekommt ein
/// eigenes Feld (Review Codex, Befund 5). Die Namen aus der Profildatei
/// stehen getrennt (HUM-376).
fn mount_of_row(row: &PolicyRow) -> v1::Mount {
    let mode = match row.mode {
        PolicyMode::ReadOnly => v1::MountMode::Ro,
        PolicyMode::ReadWrite => v1::MountMode::Rw,
        PolicyMode::Denied => v1::MountMode::Denied,
        PolicyMode::Masked => v1::MountMode::Masked,
        PolicyMode::Tmpfs => v1::MountMode::Tmpfs,
        PolicyMode::Symlink => v1::MountMode::Symlink,
        PolicyMode::Proc => v1::MountMode::Proc,
        PolicyMode::Dev => v1::MountMode::Dev,
        PolicyMode::Image => v1::MountMode::Image,
    };
    let origin = match row.origin {
        PolicyOrigin::Profile => v1::ValueOrigin::Profile,
        PolicyOrigin::Session => v1::ValueOrigin::Session,
        PolicyOrigin::User => v1::ValueOrigin::User,
        PolicyOrigin::Adapter => v1::ValueOrigin::Adapter,
    };
    let text = |path: Option<&PathBuf>| {
        path.map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    v1::Mount {
        dst: row.target.to_string_lossy().into_owned(),
        src: text(row.source.as_ref()),
        mode: mode.into(),
        origin: origin.into(),
        link_target: text(row.link.as_ref()),
        profile_path: row.names.join(", "),
    }
}

/// Die Umgebung, die der Agent wirklich bekommt, alphabetisch,
/// zurückgehaltene ohne Wert.
///
/// Was niemand zugeordnet hat, gilt als von Hand geschrieben. Nur was allein
/// das Backend setzt ([`PlanPreview::backend_env`]), zählt zur Sitzung.
fn env_of(prepared: &Prepared, preview: &PlanPreview) -> Vec<v1::EnvVar> {
    preview
        .env
        .iter()
        .map(|(key, value)| {
            let origin = if preview.backend_env.contains(key) {
                v1::ValueOrigin::Session
            } else {
                prepared.origin_of(key)
            };
            let withheld = !shows_env_value(key, origin);
            v1::EnvVar {
                key: key.clone(),
                value: if withheld {
                    String::new()
                } else {
                    value.clone()
                },
                origin: origin.into(),
                withheld,
            }
        })
        .collect()
}

/// Der `PATH` der Sandbox/// Die Umgebung, die `--setenv` setzt, alphabetisch, zurückgehaltene ohne Wert.
/// Der `PATH` der Sandbox, so wie der Bildschirm ihn zeigen darf.
///
/// Dieselbe Quelle wie die Umgebungstabelle ([`env_of`]) und dieselbe Regel:
/// Ein Wert, den die Tabelle zurückhält, steht auch in keinem Befund. Setzt
/// niemand `PATH`, gilt der Rückfall der C-Bibliothek, und der Satz sagt das.
fn sandbox_path_of(prepared: &Prepared) -> String {
    let path = prepared
        .profile
        .effective_env(&prepared.session, Some(0))
        .into_iter()
        .find(|(key, _)| key == "PATH");
    match path {
        None => format!(
            "{} (no PATH is set, the C library falls back to this)",
            humanitl_sandbox::agent::DEFAULT_SANDBOX_PATH
        ),
        Some((_, value)) if prepared.shows("PATH") => value,
        Some(_) => {
            format!("{WITHHELD_PLACEHOLDER} (set by hand in sandbox.env or a profile of your own)")
        }
    }
}

/// Ein Profilname ist ein Name, kein Pfad./// Ein Profilname ist ein Name, kein Pfad.
///
/// Ohne diese Prüfung machte `format!("{name}.toml")` aus `/tmp/evil` den Pfad
/// `/tmp/evil.toml` — `Path::join` ersetzt die Basis, sobald das Angehängte
/// absolut ist —, und `..` liefe aus dem Suchpfad heraus. Wer den Namen setzt,
/// bestimmt Einhängungen und Umgebung der Sandbox; geprüft wird deshalb an der
/// Stelle, die aus dem Namen einen Pfad macht, und nicht erst dort, wo ein
/// Mensch tippt. Dieselbe Regel wie für die Profile der Sitzung
/// (`humanitl_config::profile::check_name`).
///
/// # Errors
///
/// `CONFIG_003` mit dem beanstandeten Namen.
fn check_profile_name(name: &str) -> Result<(), Diagnostic> {
    humanitl_config::profile::check_name(name, "the Sandbox request")
}

/// Der Befund, wenn es kein Terminal gibt, an das man sich hängen könnte.
///
/// Derselbe Code wie bei einer `Sandbox`-Anfrage an einen Daemon ohne
/// Sandbox: Die Frage ist dieselbe — „diese Fähigkeit gibt es hier gerade
/// nicht" —, und ein eigener Code dafür wäre eine Unterscheidung ohne
/// Unterschied.
fn no_terminal(why: String) -> Diagnostic {
    Diagnostic::builder(codes::IPC_006, Severity::Error)
        .why(why)
        .build()
}

/// Der Befund für einen Start, während schon eine Sitzung läuft
/// ([`second_start_refused`] mit dem, was von ihr bekannt ist).
fn already_running(facts: &Facts) -> Diagnostic {
    second_start_refused(
        facts.id.as_deref().unwrap_or("unknown"),
        facts.work_dir.as_deref(),
    )
}

/// `CLI_005` für einen Start neben der Sitzung `sandbox_id` im Ordner
/// `work_dir`. Öffentlich, damit ein Fake denselben Befund schickt wie der
/// Daemon.
///
/// Der Daemon führt genau eine Sitzung; eine zweite bekäme eine Sandbox, die
/// einem anderen Projektverzeichnis gehört. Seit #13 nennt der Befund den Weg
/// zu der laufenden: `humanitl go` in ihrem Ordner hängt sich an sie an,
/// statt zu starten, und `humanitl sandbox attach` tut es von überall. Der
/// Fix ist `humanitl go --dir ORDNER`, wenn sich der Ordner als ein
/// wörtliches Wort kopieren lässt
/// ([`humanitl_sandbox::summary::literal_word`]), sonst `humanitl sandbox
/// attach`. Einen Befehl, der eine fremde Sitzung beendet, nennt er weiter
/// nicht: Wer sie gestartet hat, beendet sie dort (HUM-067).
#[must_use]
pub fn second_start_refused(sandbox_id: &str, work_dir: Option<&Path>) -> Diagnostic {
    let place = work_dir.map_or_else(String::new, |dir| {
        format!(
            " in {}",
            humanitl_core::block::sanitize_note(&dir.display().to_string())
        )
    });
    let fix = work_dir
        .and_then(humanitl_sandbox::summary::literal_word)
        .map_or_else(
            || "humanitl sandbox attach".to_owned(),
            |dir| format!("humanitl go --dir {dir}"),
        );
    Diagnostic::builder(codes::CLI_005, Severity::Blocking)
        .why(format!(
            "a session is already running in this background service (sandbox {sandbox_id}{place}); it keeps \
             its own project folder, and a second one would not get it. humanitl go at a \
             terminal in its folder opens it again; humanitl sandbox attach does from anywhere, \
             also without a terminal. End it where it was started, or watch it in the app."
        ))
        .fix(FixAction::CopyCommand(fix))
        .build()
}

/// Dieser Daemon endet gerade und startet nichts mehr (HUM-142).
///
/// `IPC_006` und nicht `CLI_005`: Es steht keine Sitzung im Weg, sondern
/// dieser Daemon kann es nicht mehr — eine Aussage ueber ihn und nicht ueber
/// die Anfrage. Eine Sandbox, die nach dem Abschied anfinge, bekaeme keinen
/// geordneten mehr.
fn leaving_daemon() -> Diagnostic {
    Diagnostic::builder(codes::IPC_006, Severity::Blocking)
        .why(
            "this background service is shutting down and starts no new sandbox; a session that began now \
             would not get an orderly end. Start it again once the background service runs."
                .to_owned(),
        )
        .build()
}

/// `CONFIG_003`: `hold.ask_mode = "upstream"`, aber der laufende Daemon geht
/// direkt hinaus (HUM-512).
///
/// `egress.proxy` steht womöglich schon in `config.toml`, wirkt aber erst nach
/// dem Neustart des Daemons (HUM-511). Bis dahin gibt es keinen Proxy, der
/// entscheiden könnte; der Start verweigert, statt Anfragen ohne Regel
/// unentschieden hinauszulassen.
fn upstream_without_active_proxy() -> Diagnostic {
    Diagnostic::builder(codes::CONFIG_003, Severity::Blocking)
        .why(
            "hold.ask_mode = \"upstream\" hands every request without a rule to the decision \
             proxy, but the running background service still sends requests directly; egress.proxy takes \
             effect only after the background service restarts",
        )
        .fix(FixAction::CopyCommand(
            humanitl_core::diagnostics::RESTART_DAEMON_COMMAND.to_owned(),
        ))
        .build()
}

/// Ein Feld der Leitung als Wunsch: leer heißt „kein Wunsch".
fn non_empty(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Der Sprachmodell-Endpunkt als `host:port`, wie ihn `humanitl.internal`
/// zeigt.
///
/// Ohne `llm.endpoint` und bei einer Adresse ohne Host gibt es nichts zu
/// zeigen; `/` schreibt dann `llm=none`, statt einen Endpunkt zu erfinden.
fn llm_authority(config: &Config) -> Option<String> {
    let endpoint = config.llm.endpoint.as_ref()?;
    let host = endpoint.host_str()?;
    Some(match endpoint.port_or_known_default() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

/// Beendet diese Sandbox mit Frist und sagt, wenn es dazu Gewalt gebraucht hat.
///
/// **Der eine Weg hinaus.** `Sandbox(Stop)` und der Abschied des Daemons gehen
/// beide hier hindurch, damit es keinen zweiten Weg gibt, auf dem die Frist
/// fehlt (HUM-142): `SIGTERM`, nach [`KILL_GRACE`] `SIGKILL`, obere Schranke
/// zweimal [`KILL_GRACE`]. Der einzige Weg ohne Gnadenfrist bleibt
/// [`Inner::kill_and_fail`], und der hat seinen Grund (eine rote Garantie).
///
/// Bleibt der Exit-Status aus, wird **gefragt statt behauptet**: Erst
/// [`SandboxHandle::process_alive`] entscheidet, ob hier ein Prozess
/// überlebt hat oder ob nur sein Status ausblieb (siehe [`Termination::Stuck`]).
///
/// Blockierend: `terminate` wartet auf das Einsammeln durch den Faden, der die
/// Sandbox gestartet hat.
fn farewell(handle: &SandboxHandle) -> Farewell {
    let started = Instant::now();
    let ended = handle.terminate(KILL_GRACE);
    // `u64` und nicht `u128`: `tracing` kennt keinen `u128` und schriebe die
    // Zahl als Zeichenkette ins JSON, während jeder Nachbar eine Zahl ist.
    // Dieselbe Umrechnung wie in `humanitl_proxy::llm_probe`.
    let took = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let alive = (!ended.ended()).then(|| handle.process_alive()).flatten();
    log_farewell(handle.id, handle.pid, ended, took, alive);
    Farewell {
        finding: farewell_finding(handle.id, handle.pid, ended, took, alive),
        teardown: teardown_findings(handle),
    }
}

/// Was ein Abschied zu sagen hat: der Befund zum Beenden selbst
/// (`SANDBOX_029`) und die Warnungen der Engine zu einem Container, der
/// womöglich geblieben ist (`SANDBOX_041`, HUM-433).
#[derive(Debug, Default)]
struct Farewell {
    finding: Option<Diagnostic>,
    teardown: Vec<Diagnostic>,
}

impl Farewell {
    /// Die Ereignisse für den Strom: erst der Befund zum Beenden, dann die
    /// Warnungen der Engine.
    fn events(&self) -> Vec<v1::SandboxEvent> {
        self.finding
            .iter()
            .chain(&self.teardown)
            .map(diagnostic_event)
            .collect()
    }
}

/// Nimmt die Warnungen, die das Beenden über eine Container-Engine
/// hinterließ (HUM-433), auch das Entfernen nach einem Ende ohne Stopp
/// (HUM-452), und schreibt jede ins Protokoll des Daemons: Auch
/// ohne Zuhörer am Ereignisstrom bleibt so eine Spur, dass ein Container
/// seine Sitzung überlebt haben könnte.
fn teardown_findings(handle: &SandboxHandle) -> Vec<Diagnostic> {
    let warnings = handle.take_teardown_warnings();
    for warning in &warnings {
        tracing::warn!(
            sandbox = %handle.id,
            code = %warning.code,
            why = %warning.why,
            "the container of a sandbox may have outlived its session"
        );
    }
    warnings
}

/// Die eine Zeile, die jeder Abschied im Protokoll hinterlässt.
///
/// Sie steht im Protokoll des Daemons auch dann, wenn niemand mehr am
/// Ereignisstrom hängt — und genau dann ist sie die einzige Spur. Ohne
/// Exit-Status bekommt sie die andere Stufe und den anderen Satz: Beendet ist
/// die Sandbox dann nicht nachweislich, und das darf keine Zeile behaupten.
///
/// `took` ist `u64` und nicht `u128`, weil `tracing` keinen `u128` kennt und
/// die Zahl sonst als Zeichenkette im JSON stünde, während jeder Nachbar eine
/// Zahl ist. Der Test dazu liest die erzeugte Zeile und nicht den Typ.
fn log_farewell(sandbox: SandboxId, pid: u32, ended: Termination, took: u64, alive: Option<bool>) {
    if ended.ended() {
        tracing::info!(
            sandbox = %sandbox,
            pid = pid,
            outcome = %ended,
            took_ms = took,
            "sandbox ended"
        );
    } else {
        tracing::warn!(
            sandbox = %sandbox,
            pid = pid,
            outcome = %ended,
            took_ms = took,
            alive = ?alive,
            "sandbox without an exit status after SIGKILL"
        );
    }
}

/// Der Befund zu einem Abschied, ohne die Sandbox dazu.
///
/// Steht für sich, damit die Zuordnung von Ausgang zu Code, Stufe und Text
/// geprüft werden kann, ohne eine Sandbox zu starten: Die Verzweigung ist die
/// Aussage, nicht das Beenden.
///
/// `alive` ist, was [`SandboxHandle::process_alive`] nach einem ausbleibenden
/// Exit-Status gesagt hat: `Some(true)` ein Prozess, der noch da ist,
/// `Some(false)` einer, der weg oder ein Zombie ist, `None` keine Auskunft.
fn farewell_finding(
    sandbox: SandboxId,
    pid: u32,
    ended: Termination,
    took: u64,
    alive: Option<bool>,
) -> Option<Diagnostic> {
    if !ended.escalated() {
        return None;
    }
    if ended.ended() {
        return Some(
            Diagnostic::builder(codes::SANDBOX_029, Severity::Warning)
                .why(format!(
                    "sandbox {sandbox} (pid {pid}) did not answer SIGTERM within {} s, so it was \
                     killed; the farewell took {took} ms in total. An agent that catches the \
                     signal gets that deadline and not a second longer",
                    KILL_GRACE.as_secs()
                ))
                .build(),
        );
    }
    // Kein Exit-Status. Ob das an einem überlebenden Prozess liegt oder an
    // einem Leser, der noch an einem Deskriptor hängt, entscheidet die Frage
    // nach dem Prozess — nicht die ausgebliebene Antwort.
    let survived = alive == Some(true);
    let severity = if survived {
        Severity::Blocking
    } else {
        Severity::Warning
    };
    let state = match alive {
        Some(true) => "and it is still there",
        Some(false) => "but it is gone; only its status never arrived",
        None => "and whether it is still there could not be read from /proc",
    };
    let finding = Diagnostic::builder(codes::SANDBOX_029, severity).why(format!(
        "sandbox {sandbox} (pid {pid}) reported no exit status {took} ms after SIGTERM and \
         SIGKILL, {state}"
    ));
    // Ein Fix nur, wenn es etwas zu sehen gibt. `kill -9` wäre keiner: Genau
    // das hat `terminate` schon geschickt, und einen Prozess, den es nicht
    // beendet hat, beendet ein zweites auch nicht.
    Some(if survived {
        finding
            .fix(FixAction::CopyCommand(format!("ps -o stat= -p {pid}")))
            .build()
    } else {
        finding.build()
    })
}

/// Beendet die Sandbox nach einer roten oder fehlenden Garantie und sagt, ob
/// ihr Ende belegt ist, mit den Befunden dazu. Blockierend.
///
/// Ohne Gnadenfrist: `kill()` schickte `SIGTERM` und wartete [`KILL_GRACE`]
/// auf ein geordnetes Ende, Sekunden, in denen der Agent weiterläuft, die
/// Brücke steht und der Proxy annimmt; `terminate(ZERO)` eskaliert sofort auf
/// `SIGKILL`. Und nur einmal gewartet: `terminate` kehrt zurück, wenn der
/// Prozess weg ist oder [`KILL_GRACE`] nach dem `SIGKILL` abgelaufen ist; ein
/// zweites, unbegrenztes `wait()` nähme dem Client bei einem Prozess im
/// D-Zustand auch noch den Befund. Das Urteil fällt [`kill_verdict`].
fn end_after_failed_check(handle: &SandboxHandle) -> (bool, Vec<Diagnostic>) {
    let started = Instant::now();
    let ended = handle.terminate(Duration::ZERO);
    let took = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let alive = (!ended.ended()).then(|| handle.process_alive()).flatten();
    log_farewell(handle.id, handle.pid, ended, took, alive);
    let (confirmed, finding) = kill_verdict(handle.id, handle.pid, ended, took, alive);
    let mut findings: Vec<Diagnostic> = finding.into_iter().collect();
    findings.extend(teardown_findings(handle));
    (confirmed, findings)
}

/// Ob das Beenden nach einer roten Prüfung belegt ist, und der Befund, wenn
/// es keinen Exit-Status gab.
///
/// Belegt ist es mit Exit-Status oder, ohne ihn, wenn `/proc` den Prozess
/// nicht mehr kennt (`alive == Some(false)`, nur der Status blieb aus; dann
/// bleibt `SANDBOX_029` eine Warnung). Lebt er noch oder lässt sich das nicht
/// lesen, ist das Ende nicht belegt und `SANDBOX_029` blockierend: Eine
/// Sandbox mit unbelegter Isolation, deren Ende auch nicht belegt ist, darf
/// nicht als beendet gelten.
fn kill_verdict(
    sandbox: SandboxId,
    pid: u32,
    ended: Termination,
    took: u64,
    alive: Option<bool>,
) -> (bool, Option<Diagnostic>) {
    if ended.ended() {
        return (true, None);
    }
    let confirmed = alive == Some(false);
    let finding = farewell_finding(sandbox, pid, ended, took, alive).map(|mut finding| {
        if !confirmed {
            finding.severity = Severity::Blocking;
        }
        finding
    });
    (confirmed, finding)
}

/// `SANDBOX_029`, blockierend, wenn nicht einmal feststeht, ob das zweite
/// Beenden durchkam: Der Faden, der darauf wartet, kam nicht zurück.
fn end_not_confirmed(sandbox: SandboxId, pid: u32) -> Diagnostic {
    Diagnostic::builder(codes::SANDBOX_029, Severity::Blocking)
        .why(format!(
            "sandbox {sandbox} (pid {pid}) was sent SIGKILL after a failed isolation check, but \
             whether it ended could not be confirmed: the thread that waits for its end did not \
             return. It stays registered, so no new start is accepted until a stop ends it"
        ))
        .fix(FixAction::CopyCommand(format!("ps -o stat= -p {pid}")))
        .build()
}

/// Der Exit-Code eines Prozesses: sein eigener, oder `128 + Signal`.
///
/// Über 255 gibt es keinen; `ExitStatus::code` liefert nie mehr, und ein
/// Signal wird nach POSIX-Sitte auf `128 + n` abgebildet. Dieselbe Zuordnung
/// wie in `humanitl sandbox run`.
fn exit_code_of(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt as _;

    if let Some(code) = status.code() {
        return code;
    }
    status.signal().map_or(1, |signal| 128 + signal)
}

/// Ein Stück gefilterte Ausgabe als Ereignis.
fn output_event(stream: v1::OutputStream, data: Vec<u8>) -> v1::SandboxEvent {
    v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::Output(
            v1::sandbox_event::OutputChunk {
                stream: stream.into(),
                data,
            },
        )),
    }
}

/// Der Shim auf dem Host: neben dem Daemon, sonst in einer Installation.
fn shim_path() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(SHIM_BINARY));
        // Und ein Verzeichnis darüber. Ein Cargo-Testbinary liegt in
        // `target/<profil>/deps/`, der Shim daneben in `target/<profil>/`;
        // ohne diesen Kandidaten findet ein Integrationstest den Shim nie und
        // könnte den Start nur gegen einen erfundenen prüfen.
        if let Some(up) = dir.parent() {
            candidates.push(up.join(SHIM_BINARY));
        }
    }
    candidates.extend(SHIM_DIRS.iter().map(|dir| Path::new(dir).join(SHIM_BINARY)));
    candidates
        .iter()
        .find(|path| is_executable(path))
        .cloned()
        .or_else(|| candidates.first().cloned())
        .unwrap_or_else(|| Path::new(SHIM_DIRS[0]).join(SHIM_BINARY))
}

/// Ob dieser Pfad eine Datei ist, die sich ausführen lässt.
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;

    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// Die Kandidaten für `profiles/sandbox` im Baum über dem Binary.
fn tree_dirs() -> impl Iterator<Item = PathBuf> {
    std::env::current_exe().ok().into_iter().flat_map(|exe| {
        exe.ancestors()
            .skip(1)
            .take(TREE_DEPTH)
            .map(|dir| dir.join(PROFILE_SUBDIR))
            .collect::<Vec<PathBuf>>()
    })
}

/// Ein Schnappschuss als Ereignis.
/// Runs `check` without a source first and, only when it refuses, again with
/// the source `from` finds (HUM-293). Finding the source of a configured
/// folder reads the configuration once more; a folder that passes needs none.
///
/// # Errors
///
/// The refusal of `check` with the source in it.
fn with_source<T>(
    check: impl Fn(&WorkDirSource) -> Result<T, Diagnostic>,
    from: impl FnOnce() -> WorkDirSource,
) -> Result<T, Diagnostic> {
    match check(&WorkDirSource::Request) {
        Ok(passed) => Ok(passed),
        Err(_) => check(&from()),
    }
}

/// Profile, project directory and mode a `Plan` chooses, staged before it is
/// committed to `pending` (HUM-277). The directory is never committed; it
/// belongs to this one call (HUM-293).
#[derive(Debug, Clone, Default)]
struct PlanChoice {
    profile: Option<String>,
    work_dir: Option<PathBuf>,
    /// Where `work_dir` came from (HUM-293); set exactly when it is.
    work_dir_source: Option<WorkDirSource>,
    work_mode: Option<WorkMode>,
}

/// How a preparation finds its backend.
enum BackendPick<'a> {
    /// Afresh, as every start and `Plan` does.
    Detect,
    /// Through the memory of the backend search, waiting at most until
    /// `deadline` (HUM-502, HUM-536).
    Searched {
        searches: &'a humanitl_sandbox::BackendSearches,
        deadline: Option<Instant>,
    },
}

/// How often a `Plan` is built before it answers with what it has
/// ([`Inner::consistent`], HUM-277).
const SNAPSHOT_ATTEMPTS: usize = 3;

/// Whether a start that holds the claim reads the configuration afresh
/// (HUM-277).
///
/// Yes unless an agent still runs, which the claim already rules out. A
/// handle that is still held after its agent exited is a finished session
/// this start replaces; checking a new project directory against that
/// session's configuration would refuse what `SetConfig` just allowed.
const fn start_may_refresh(facts: &Facts) -> bool {
    !facts.agent_running
}

/// Die Antwort auf `SandboxRequest.retire_if_idle` (HUM-284).
/// Der geöffnete Projektordner einer Wegwerf-Sandbox und seine Grundlage,
/// beide vor dem Start genommen (HUM-350).
struct Pinned {
    lower: std::os::fd::OwnedFd,
    baseline: humanitl_sandbox::worktree::TreeSnapshot,
}

/// Wo der geöffnete Projektordner liegt.
#[cfg(target_os = "macos")]
fn pinned_path(lower: &std::os::fd::OwnedFd) -> Result<PathBuf, Diagnostic> {
    humanitl_sandbox::disposable::fd_path(std::os::fd::AsFd::as_fd(lower)).map_err(|err| {
        Diagnostic::builder(codes::SANDBOX_030, Severity::Blocking)
            .why(format!(
                "where the opened project folder lies cannot be read ({err}); the working \
                 copy needs it to clone exactly that folder"
            ))
            .build()
    })
}

/// Wo der geöffnete Projektordner liegt.
#[cfg(not(target_os = "macos"))]
fn pinned_path(lower: &std::os::fd::OwnedFd) -> Result<PathBuf, Diagnostic> {
    use std::os::fd::AsRawFd as _;

    std::fs::read_link(format!("/proc/self/fd/{}", lower.as_raw_fd())).map_err(|err| {
        Diagnostic::builder(codes::SANDBOX_030, Severity::Blocking)
            .why(format!(
                "where the opened project folder lies cannot be read ({err}); the working \
                 copy needs it to mount exactly that folder"
            ))
            .build()
    })
}

/// Der Projektordner liegt nicht mehr dort, wo er geprüft wurde.
fn moved_work_dir(approved: &std::path::Path, now: &std::path::Path) -> Diagnostic {
    Diagnostic::builder(codes::SANDBOX_006, Severity::Blocking)
        .why(format!(
            "the project folder was checked at {}, but once opened it lies at {}; a symbolic \
             link in its path leads elsewhere now, so it is not mounted",
            approved.display(),
            now.display()
        ))
        .fix(humanitl_sandbox::choose_folder_fix())
        .build()
}

/// Der Projektordner, den der Daemon vor dem Start geöffnet hält: sein Ort
/// und sein Inode, damit das Backend genau ihn einhängt (HUM-350).
#[derive(Debug, Clone, Copy)]
struct PinnedWork<'a> {
    path: &'a std::path::Path,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    dev: u64,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    ino: u64,
}

/// Der Plan, den ein Start mit sich trägt.
/// Die Auflösung, die ein Start mit diesen Angaben verlangt: Profil der
/// Sitzung, Ordner, Modus, Frage-Modus, Werte der Kommandozeile und Server.
///
/// Eine Stelle für den Start ([`Inner::apply_session`]) und die Frage nach
/// der Cloud-Inferenz ([`Inner::check_cloud_inference`], HUM-516), damit
/// beide dieselbe Konfiguration sehen.
fn session_request(
    start: &v1::sandbox_request::Start,
    work_dir: Option<PathBuf>,
) -> Result<SessionRequest, Diagnostic> {
    Ok(SessionRequest {
        profile: non_empty(&start.session_profile),
        // Beim Start ist das Verzeichnis zu diesem Zeitpunkt geprüft:
        // `remember` hat es aufgelöst und unter demselben Schloss
        // zurückgegeben, unter dem es abgelegt wurde. Der geprüfte Pfad reist
        // weiter, nie der geschriebene, und nie einer, den inzwischen jemand
        // anders hineingelegt hat.
        work_dir,
        work_mode: parse_work_mode(&start.work_mode),
        ask_mode: parse_ask_mode(&start.ask_mode)?,
        overrides: start
            .cli_overrides
            .iter()
            .map(|entry| (entry.path.trim().to_owned(), entry.value.clone()))
            .collect(),
        // Der Server dieses Laufs (HUM-400). Was die Auflösung daraus, aus
        // dem Projekt und den Profilen wählt, ist der Server der Sitzung:
        // ihre Durchreiche, ihr Schlüssel, ihr Ziel der Maske. Ein Name ohne
        // Eintrag lehnt hier ab (`CONFIG_021`).
        llm_server: non_empty(&start.llm_server),
        // Die Projektwahl kommt nie aus der Anfrage, sondern aus dem
        // Register (HUM-532); der Start setzt sie danach.
        project_choice: None,
    })
}

/// Was ein `Plan` über das Projekt seines Ordners weiß, bevor er auflöst,
/// wie der Start ([`project::StartProject`]).
#[derive(Debug, Default)]
struct PlanProject {
    /// Die gespeicherte Projektwahl des Ordners (HUM-559).
    choice: Option<humanitl_config::ProjectChoice>,
    /// Der Agent des letzten Starts mit Agent auf diesem Rechner: Ohne
    /// Ebene, die `agent.adapter` setzt, wählt der Plan ihn wie der Start
    /// (GitHub #214, [`Inner::pick_default_agent`]).
    last_used: Option<String>,
}

/// Ein Plan ohne Projekt: keine Wahl, kein zuletzt benutzter Agent.
static NO_PROJECT: PlanProject = PlanProject {
    choice: None,
    last_used: None,
};

/// Das Projekt eines `Plan` (HUM-559, GitHub #214): geladen, oder der
/// Befund, an dem auch der Start scheiterte.
type ChoiceLoad<'a> = Result<&'a PlanProject, &'a Diagnostic>;

fn plan_of(start: &v1::sandbox_request::Start) -> v1::sandbox_request::Plan {
    v1::sandbox_request::Plan {
        profile: start.profile.clone(),
        work_dir: start.work_dir.clone(),
        work_mode: start.work_mode.clone(),
        work_dir_source: start.work_dir_source.clone(),
        llm_server: start.llm_server.clone(),
        session_profile: start.session_profile.clone(),
        // Das Backend eines Starts steht in `cli_overrides` und gilt über
        // die Konfiguration der Sitzung, die `apply_session` auflöst
        // (HUM-440); der Plan braucht es nicht ein zweites Mal.
        backend: String::new(),
        // Ebenso alle Werte der Sitzung (HUM-559): Sie gelten über
        // `apply_session`, und ein Wert, den der Start ablehnt, lehnt er dort
        // ab, nicht ein zweites Mal im Plan.
        cli_overrides: Vec::new(),
    }
}

fn retire_event(retired: bool) -> v1::SandboxEvent {
    v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::Retire(
            v1::sandbox_event::Retire { retired },
        )),
    }
}

fn status_event(status: v1::sandbox_event::Status) -> v1::SandboxEvent {
    v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::Status(status)),
    }
}

/// Eine Protokollzeile als Ereignis.
fn log_event(line: String) -> v1::SandboxEvent {
    v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::Log(v1::sandbox_event::LogLine {
            at: Some(crate::convert::timestamp(SystemTime::now())),
            line,
        })),
    }
}

/// Die Antwort auf `cancel_image_pull` (HUM-457): `None`, wenn der Adapter
/// nichts unterbrochen hat, sonst die Zahl der Prozesse, die danach noch
/// liefen.
fn image_pull_cancelled_event(interrupted: Option<usize>) -> v1::SandboxEvent {
    v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::ImagePullCancelled(
            v1::sandbox_event::ImagePullCancelled {
                cancelled: interrupted.is_some(),
                still_running: interrupted
                    .map_or(0, |alive| u32::try_from(alive).unwrap_or(u32::MAX)),
            },
        )),
    }
}

/// Ein Befund als Ereignis.
fn diagnostic_event(diagnostic: &Diagnostic) -> v1::SandboxEvent {
    v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::Diagnostic(
            crate::convert::diagnostic_to_proto(diagnostic),
        )),
    }
}

/// Ein Ergebnis einer Isolationsprüfung als Ereignis.
fn check_event(result: &CheckResult) -> v1::SandboxEvent {
    v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::Check(
            crate::convert::check_result_to_proto(result),
        )),
    }
}

/// Der Befund, der einen Start beendet, oder `None`, wenn alle drei Garantien
/// belegt sind.
///
/// **Kein Ergebnis ist nicht dasselbe wie ein gutes Ergebnis.** Eine leere
/// Liste heißt, dass nichts gemessen wurde — keine laufende Sandbox, kein
/// Bericht —, und das ist `SANDBOX_013` und kein Durchlauf.
///
/// Ein rotes Ergebnis ohne eigenen `Diagnostic` bleibt rot.
/// [`SandboxBackend::isolation_check`] legt zu jedem roten Ergebnis einen an;
/// ein zweites Backend (ADR-005 nennt Docker als späteren Kandidaten) muss das
/// nicht tun, und diese Stelle darf aus einem fehlenden Befund keinen
/// bestandenen Start machen. Geprüft wird deshalb `passed`, nie das
/// Vorhandensein des Befunds.
fn first_failure(results: &[CheckResult]) -> Option<Diagnostic> {
    let missing: Vec<&str> = IsolationCheck::ALL
        .iter()
        .filter(|check| !results.iter().any(|result| result.check == **check))
        .map(|check| check.as_str())
        .collect();
    if !missing.is_empty() {
        return Some(
            Diagnostic::builder(codes::SANDBOX_013, Severity::Blocking)
                .why(format!(
                    "the sandbox reported no result for {}; nothing about {} is proven",
                    missing.join(", "),
                    if missing.len() == IsolationCheck::ALL.len() {
                        "its isolation"
                    } else {
                        "those guarantees"
                    }
                ))
                .build(),
        );
    }
    results.iter().find(|result| !result.passed).map(|result| {
        result.diagnostic.clone().unwrap_or_else(|| {
            Diagnostic::builder(code_of(result.check), Severity::Blocking)
                .why(format!(
                    "{}: {} (the backend reported no diagnostic of its own)",
                    result.check.as_str(),
                    result.evidence
                ))
                .build()
        })
    })
}

/// Der Diagnostic-Code einer Garantie, als Boden für ein Backend, das keinen
/// eigenen Befund mitschickt.
///
/// Die Zuordnung steht in `daemon/crates/sandbox/src/bwrap.rs` und in
/// `codes.rs`; hier steht sie nur, damit ein rotes Ergebnis auch ohne Befund
/// den Code trägt, der zu seiner Garantie gehört (CONVENTIONS 4.11).
const fn code_of(check: IsolationCheck) -> humanitl_core::DiagnosticCode {
    match check {
        IsolationCheck::NoNetworkInterface => codes::SANDBOX_014,
        IsolationCheck::SingleSocket => codes::SANDBOX_015,
        IsolationCheck::SeccompActive => codes::SANDBOX_016,
    }
}

/// Der Befund, wenn der Arbeitsfaden selbst nicht durchkam.
fn joined_failed(error: &tokio::task::JoinError) -> Diagnostic {
    Diagnostic::builder(codes::SANDBOX_012, Severity::Blocking)
        .why(format!("the thread preparing the sandbox failed: {error}"))
        .build()
}

/// `host:port` von `llm.endpoint`, wie `Authority` es schreibt: das Ziel, an
/// das der Zugangsschlüssel gehört (HUM-140).
fn endpoint_authority(config: &Config) -> Option<String> {
    config
        .llm
        .endpoint_authority()
        .map(|authority| authority.to_string())
}

/// Host and port the agent of this configuration sends its key to, and the
/// header it sends it in (HUM-514): both from its adapter, from the same
/// endpoint its passthrough, briefing and cloud notice resolve to
/// (`AgentAdapter::inference_endpoint`, `AgentAdapter::key_header`). That
/// is `llm.endpoint` and `Authorization` for every adapter but Claude Code,
/// which without a gateway says `api.anthropic.com:443` and `X-Api-Key`.
/// There, and only there, the key is no finding. An unknown adapter keeps
/// `llm.endpoint` and `Authorization`.
fn key_target(config: &Config) -> (Option<String>, &'static str) {
    let registry = AdapterRegistry::builtin();
    let Some(adapter) = registry.get(&config.agent.adapter) else {
        return (
            endpoint_authority(config),
            humanitl_core::secret_mask::KEY_HEADER_DEFAULT,
        );
    };
    // With the agent's own providers (GitHub #112) the agent gets no key of
    // Humanitl at all, so the key is expected nowhere and stays a finding
    // at every target, the provider's host included.
    if config.agents.inference(adapter.id()) == humanitl_config::AgentInference::Own {
        return (None, adapter.key_header(&config.llm));
    }
    let authority = adapter
        .inference_endpoint(&config.llm)
        .and_then(|endpoint| {
            let host = humanitl_core::HostName::parse(endpoint.host_str()?).ok()?;
            let port = endpoint.port_or_known_default()?;
            Some(humanitl_core::Authority::new(host, port).to_string())
        });
    (authority, adapter.key_header(&config.llm))
}

/// Whether a session with `config` (after [`with_own_key`]) gets an access
/// key, without reading it: [`AgentKey::Withheld`] when `llm.api_key_ref`
/// names one in the form of a reference and it goes with the configured
/// endpoint (HUM-289), otherwise [`AgentKey::None`]. The same rule as the
/// start's (`Inner::agent_key`), for the status of a sign-in (GitHub #191).
#[must_use]
pub fn announced_key(config: &Config) -> AgentKey {
    let referenced = config
        .llm
        .api_key_ref
        .as_deref()
        .is_some_and(|text| KeyRef::parse(text).is_some());
    if referenced && config.llm.key_goes_with_endpoint() {
        AgentKey::Withheld
    } else {
        AgentKey::None
    }
}

/// Richtet die Konfiguration einer Sitzung auf den eigenen Schlüssel ihres
/// Agenten aus (GitHub #199, [`humanitl_config::apply_own_key`]): Den nimmt
/// nur ein Agent, der mit seinem eigenen Anbieter spricht, nie einer, der ein
/// Modell nur über den Modellserver erreicht.
///
/// Wurde für diese Session ein Modellserver ausdrücklich genannt
/// (`llm.server`: `--llm`, `Start.llm_server`, `Plan.llm_server`, ein Profil
/// oder das Projekt), den der eigene Schlüssel aus der Session nimmt, sagt
/// es der Hinweis `LLM_015`; still fällt keine Wahl weg.
pub fn with_own_key(config: &mut Config) -> Option<Diagnostic> {
    let agent = config.agent.adapter.clone();
    let named = config.llm.server.clone();
    let own_provider = AdapterRegistry::builtin()
        .get(&agent)
        .is_some_and(|adapter| !adapter.uses_model_server());
    let origin = humanitl_config::apply_own_key(config, &agent, own_provider);
    let server = named.filter(|_| origin == humanitl_config::KeyOrigin::Agent)?;
    Some(
        Diagnostic::builder(codes::LLM_015, Severity::Info)
            .why(format!(
                "the model server {server} named for this session is not used: {agent} has its \
                 own key (agents.{agent}.api_key_ref) and speaks to its own provider"
            ))
            .fix(FixAction::CopyCommand(format!(
                "humanitl agents key remove {agent}"
            )))
            .build(),
    )
}

/// [`with_own_key`] auf einer geteilten Konfiguration: dieselbe, wenn sich
/// nichts ändert (nach `resolve_start` ändert der zweite Aufruf nichts mehr).
fn with_own_key_shared(config: &Arc<Config>) -> Arc<Config> {
    let mut own = (**config).clone();
    with_own_key(&mut own);
    if own == **config {
        Arc::clone(config)
    } else {
        Arc::new(own)
    }
}

/// Die eigenen Optionen des Agenten dieser Sitzung, geprüft gegen die
/// Erklärung seines Adapters (GitHub #199).
///
/// # Errors
///
/// `CONFIG_003` aus [`humanitl_sandbox::agent::descriptor::check_options`].
fn checked_options(
    config: &Config,
    adapter: &dyn humanitl_sandbox::agent::AgentAdapter,
) -> Result<std::collections::BTreeMap<String, humanitl_config::AgentOptionValue>, Diagnostic> {
    let options = agent_options(config);
    humanitl_sandbox::agent::descriptor::check_options(adapter.descriptor(), &options)?;
    Ok(options)
}

/// Die eigenen Optionen des Agenten dieser Sitzung
/// (`agents.<id>.options.*`, GitHub #199); leer für einen unbekannten.
#[must_use]
pub fn agent_options(
    config: &Config,
) -> std::collections::BTreeMap<String, humanitl_config::AgentOptionValue> {
    config
        .agents
        .settings(&config.agent.adapter)
        .map(|settings| settings.options.clone())
        .unwrap_or_default()
}

/// Ob eine Vorbereitung den Zugangsschlüssel des Modells braucht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyNeed {
    /// Eine Momentaufnahme oder ein Plan: nichts startet, also wird kein
    /// Geheimnis gelesen.
    Plan,
    /// Ein Start: Der Agent bekommt den Schlüssel.
    Start,
}

/// Ein vergifteter Mutex ist kein Grund, den Zustand zu verlieren: Alles
/// darin sind Werte, kein halb geschriebener Zustand.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_sandbox::agent::{agy, claude, codex, opencode, pi};

    use super::*;

    /// Ein Argument der Testzeile.
    fn as_os(text: &str) -> OsString {
        OsString::from(text)
    }

    /// GitHub #197: Die Liste der sichtbaren Variablen kommt seitdem aus den
    /// Beschreibungen der Adapter. Sie ist dieselbe wie vorher, die Liste der
    /// Basis und dahinter die 24 Namen der Adapter in ihrer alten
    /// Reihenfolge; ein Name, der aus einer Beschreibung fällt, würde sonst
    /// still zurückgehalten, und einer, der hinzukommt, still sichtbar.
    #[test]
    fn the_visible_names_are_the_base_and_the_former_adapter_names_in_order() {
        let adapters = [
            opencode::ENV_DISABLE_AUTOUPDATE,
            opencode::ENV_MODELS_PATH,
            opencode::ENV_DISABLE_MODELS_FETCH,
            opencode::ENV_CONFIG,
            opencode::ENV_AUTO_SHARE,
            opencode::ENV_DISABLE_SHARE,
            opencode::ENV_ENABLE_EXA,
            opencode::ENV_ENABLE_PARALLEL,
            opencode::ENV_DISABLE_LSP_DOWNLOAD,
            opencode::ENV_PERMISSION,
            opencode::ENV_BASH_DEFAULT_TIMEOUT_MS,
            opencode::ENV_MANAGED_CONFIG_DIR,
            pi::ENV_AGENT_DIR,
            pi::ENV_OFFLINE,
            pi::ENV_SKIP_VERSION_CHECK,
            pi::ENV_TELEMETRY,
            claude::ENV_CONFIG_DIR,
            claude::ENV_NONESSENTIAL_TRAFFIC,
            claude::ENV_DISABLE_UPDATES,
            claude::ENV_BASE_URL,
            claude::ENV_MODEL,
            codex::ENV_CODEX_HOME,
            codex::ENV_CA_CERTIFICATE,
            agy::ENV_DISABLE_AUTO_UPDATE,
            agy::ENV_BASE_URL,
        ];
        assert_eq!(adapters.len(), 25);
        let wanted: Vec<&str> = BASE_VISIBLE_ENV.iter().copied().chain(adapters).collect();
        assert_eq!(visible_env(), wanted.as_slice());
    }

    #[test]
    fn only_the_values_on_the_allow_list_are_shown() {
        for visible in [
            "HTTP_PROXY",
            "http_proxy",
            "SSL_CERT_FILE",
            "PATH",
            "HOME",
            "HUMANITL_SESSION",
            "OPENCODE_PERMISSION",
            "OPENCODE_EXPERIMENTAL_BASH_DEFAULT_TIMEOUT_MS",
        ] {
            assert!(
                shows_env_value(visible, v1::ValueOrigin::Profile),
                "{visible} from the bundled profile is evidence"
            );
            // Derselbe Name, von Hand geschrieben: der Wert bleibt zurück.
            // Ein erlaubter Name sagt nichts über den Wert darunter.
            assert!(
                !shows_env_value(visible, v1::ValueOrigin::User),
                "{visible} written by a person is not evidence"
            );
        }
        // Die Namen, an denen eine Liste verdächtiger Endungen scheitert. Kein
        // einziger endet auf `_TOKEN`, `_KEY`, `_SECRET` oder `PASSWORD`, und
        // alle tragen ein Geheimnis. Sie sind der Grund für die Richtung
        // dieser Regel und dürfen nie sichtbar werden.
        for withheld in [
            "AWS_ACCESS_KEY_ID",
            "OPENAI_API_KEY_BASE",
            "DATABASE_URL",
            "AUTHORIZATION",
            "GH_PAT",
            "APIKEY",
            "TOKEN",
            "KEY",
            "SECRET",
            "GITHUB_TOKEN",
        ] {
            assert!(
                !shows_env_value(withheld, v1::ValueOrigin::Profile),
                "{withheld} must stay withheld"
            );
        }
    }

    /// Die Mutationsprobe zur Richtung der Regel.
    ///
    /// Sie schlägt fehl, sobald jemand die Erlaubnisliste wieder in eine Liste
    /// verdächtiger Endungen dreht: Die vier Namen hier tragen ein Geheimnis
    /// und passen auf keine der Endungen, die eine solche Liste hätte.
    #[test]
    fn a_deny_list_of_suffixes_would_miss_these_and_the_allow_list_does_not() {
        const SUFFIXES: &[&str] = &["_TOKEN", "_KEY", "_SECRET", "PASSWORD"];
        for name in [
            "AWS_ACCESS_KEY_ID",
            "DATABASE_URL",
            "GH_PAT",
            "AUTHORIZATION",
        ] {
            let upper = name.to_ascii_uppercase();
            assert!(
                !SUFFIXES.iter().any(|suffix| upper.ends_with(suffix)),
                "{name} would slip through a suffix rule"
            );
            assert!(
                !shows_env_value(name, v1::ValueOrigin::Profile),
                "{name} is withheld anyway"
            );
        }
    }

    /// Die Tabelle ist die Tabelle des Backends, Zeile für Zeile, und kein
    /// Flag der Zeile wird dafür gelesen (HUM-429). Eine Datei aus dem
    /// Speicher hat keine Quelle auf dem Rechner, und das Ziel eines
    /// Verweises steht in seinem eigenen Feld.
    #[test]
    fn the_mount_table_is_the_policy_of_the_backend_preview() {
        let prepared = default_prepared(false);
        let preview = prepared.preview();
        let mounts = prepared.shown().mounts;
        assert_eq!(mounts.len(), preview.policy.len());
        for (mount, row) in mounts.iter().zip(&preview.policy) {
            assert_eq!(mount.dst, row.target.to_string_lossy(), "{row:?}");
        }
        for mount in &mounts {
            match v1::MountMode::try_from(mount.mode) {
                Ok(v1::MountMode::Masked | v1::MountMode::Tmpfs) => {
                    assert_eq!(mount.src, "", "{}", mount.dst);
                }
                Ok(v1::MountMode::Symlink) => {
                    assert_eq!(mount.src, "", "{}", mount.dst);
                    assert!(!mount.link_target.is_empty(), "{}", mount.dst);
                }
                _ => assert!(mount.link_target.is_empty(), "{}", mount.dst),
            }
        }
        // Nichts aus dem Befehl hinter dem `--` der Zeile wird eine Zeile.
        let mut prepared = default_prepared(false);
        prepared.session.command = ["--ro-bind", "/etc/shadow", "/etc/shadow"]
            .into_iter()
            .map(as_os)
            .collect();
        assert!(
            prepared
                .shown()
                .mounts
                .iter()
                .all(|mount| mount.dst != "/etc/shadow")
        );
    }

    /// Ein Dienst über einem Wegwerf-XDG mit dem mitgelieferten Profil.
    fn service_for(home: &tempfile::TempDir, adapter: &str) -> SandboxService {
        service_with(home, adapter, None, SandboxPorts::none())
    }

    /// Der Endpunkt, zu dem der Schlüssel in [`service_with`] gehört.
    const KEYED_ENDPOINT: &str = "https://api.example.com/v1";

    /// Wie [`service_for`], mit einem Verweis auf den Zugangsschlüssel und
    /// eigenen Anschlüssen (HUM-140).
    fn service_with(
        home: &tempfile::TempDir,
        adapter: &str,
        api_key_ref: Option<&str>,
        ports: SandboxPorts,
    ) -> SandboxService {
        service_configured(home, adapter, api_key_ref, ports, |_| {})
    }

    /// Wie [`service_with`], und `tweak` darf die Konfiguration danach noch
    /// ändern.
    fn service_configured(
        home: &tempfile::TempDir,
        adapter: &str,
        api_key_ref: Option<&str>,
        ports: SandboxPorts,
        tweak: impl FnOnce(&mut humanitl_config::Config),
    ) -> SandboxService {
        let config_home = home.path().join("config");
        let profile_dir = config_home.join("humanitl/profiles/sandbox");
        std::fs::create_dir_all(&profile_dir).unwrap();
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox");
        std::fs::copy(shipped.join("default.toml"), profile_dir.join("test.toml")).unwrap();

        let env = humanitl_config::Env::from_pairs([
            ("HOME", home.path().display().to_string()),
            ("XDG_CONFIG_HOME", config_home.display().to_string()),
            (
                "XDG_DATA_HOME",
                home.path().join("data").display().to_string(),
            ),
            (
                "XDG_RUNTIME_DIR",
                home.path().join("run").display().to_string(),
            ),
        ]);
        let mut config = humanitl_config::Config::default();
        "test".clone_into(&mut config.sandbox.profile);
        adapter.clone_into(&mut config.agent.adapter);
        config.sandbox.work_dir = Some(home.path().join("project"));
        config.llm.api_key_ref = api_key_ref.map(ToOwned::to_owned);
        // Ein Schlüssel gehört zu einem Endpunkt: An dessen Host und Port ist
        // er in `Authorization` kein Fund (HUM-140).
        if api_key_ref.is_some() {
            config.llm.endpoint = Some(url::Url::parse(KEYED_ENDPOINT).unwrap());
        }
        std::fs::create_dir_all(home.path().join("project")).unwrap();
        tweak(&mut config);

        SandboxService::new(
            crate::session::SessionResolver::for_config(humanitl_config::Paths::new(env), config),
            SessionId::new(),
            ports,
        )
    }

    /// Eine Attrappe von `secret-tool`, die ihre Einträge unter `dir/keyring`
    /// ablegt. Der Schlüsselbund des Menschen bleibt unberührt.
    fn fake_secret_tool(dir: &Path) -> PathBuf {
        let store = dir.join("keyring");
        std::fs::create_dir_all(&store).unwrap();
        let script = dir.join("secret-tool");
        let body = format!(
            "#!/bin/sh\nfor last; do :; done\ncase \"$1\" in\n  store) cat > '{0}'/\"$last\" ;;\n  \
             lookup) [ -f '{0}'/\"$last\" ] || exit 1; cat '{0}'/\"$last\" ;;\n  clear) rm -f \
             '{0}'/\"$last\" ;;\nesac\n",
            store.display()
        );
        crate::test_support::write_executable(&script, &body);
        script
    }

    /// Ein `tracing`-Schreiber in einen geteilten Puffer.
    #[derive(Clone, Default)]
    struct LogBuffer(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for LogBuffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The start gets the stored key only together with the endpoint of the
    /// same saved server (HUM-289, review A): an endpoint that is not the
    /// active server's leaves the agent without a key.
    #[test]
    fn the_start_withholds_a_key_that_belongs_to_another_endpoint() {
        const KEY: &str = "sk-sandbox-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let stored = keys
            .store(&humanitl_config::secret::ApiKey::new(KEY).unwrap())
            .unwrap();
        let key_ref = stored.key_ref.to_string();
        let service = service_with(
            &home,
            "opencode",
            Some(&key_ref),
            SandboxPorts::none().with_keys(keys),
        );
        let mut config = (*service.inner.config()).clone();
        config.llm.servers.insert(
            "cloud".to_owned(),
            humanitl_config::LlmServer {
                endpoint: Some(KEYED_ENDPOINT.to_owned()),
                models: Vec::new(),
                api_key_ref: Some(key_ref.clone()),
                local: false,
            },
        );
        config.llm.active = Some("cloud".to_owned());
        assert!(matches!(
            service.inner.agent_key(&config, KeyNeed::Start).unwrap(),
            AgentKey::Key(_)
        ));
        config.llm.endpoint = Some(url::Url::parse("http://192.168.1.20:11434/").unwrap());
        assert!(
            matches!(
                service.inner.agent_key(&config, KeyNeed::Start).unwrap(),
                AgentKey::None
            ),
            "the key went to the agent beside an endpoint of another origin"
        );
    }

    /// The session's server gets its key, not the globally active one
    /// (HUM-400). A project chose `cloud` while `home` is active: the start
    /// hands the agent the key of `cloud` beside the endpoint of `cloud`, and
    /// never the key of `home` beside it.
    ///
    /// Mutation proof: a check against `llm.active` instead of the session's
    /// choice withholds the key of `cloud` here and fails the first assert.
    #[test]
    fn the_session_server_gets_its_key_and_not_the_active_one() {
        const KEY: &str = "sk-sandbox-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let stored = keys
            .store(&humanitl_config::secret::ApiKey::new(KEY).unwrap())
            .unwrap();
        let key_ref = stored.key_ref.to_string();
        let service = service_with(
            &home,
            "opencode",
            Some(&key_ref),
            SandboxPorts::none().with_keys(keys),
        );
        let mut config = (*service.inner.config()).clone();
        config.llm.servers.insert(
            "home".to_owned(),
            humanitl_config::LlmServer {
                endpoint: Some("http://192.168.1.20:11434".to_owned()),
                models: Vec::new(),
                api_key_ref: Some("file:home".to_owned()),
                local: false,
            },
        );
        config.llm.servers.insert(
            "cloud".to_owned(),
            humanitl_config::LlmServer {
                endpoint: Some(KEYED_ENDPOINT.to_owned()),
                models: Vec::new(),
                api_key_ref: Some(key_ref.clone()),
                local: false,
            },
        );
        config.llm.active = Some("home".to_owned());
        config.llm.server = Some("cloud".to_owned());
        assert!(
            matches!(
                service.inner.agent_key(&config, KeyNeed::Start).unwrap(),
                AgentKey::Key(_)
            ),
            "the session's server did not get its key"
        );

        // The key of the active server beside the endpoint of the session's
        // server goes nowhere.
        config.llm.api_key_ref = Some("file:home".to_owned());
        assert!(matches!(
            service.inner.agent_key(&config, KeyNeed::Start).unwrap(),
            AgentKey::None
        ));
    }

    /// Der Zugangsschlüssel kommt aus der Attrappe des Speichers in eine
    /// Datei der Sandbox, auf die `opencode.json` verweist, und sonst
    /// nirgendwohin: nicht in `argv`, nicht in die Umgebung, nicht ins Log und
    /// nicht im Klartext in die Aufzeichnung (HUM-140).
    #[tokio::test]
    async fn the_key_reaches_a_sandbox_file_and_nothing_else() {
        const KEY: &str = "sk-sandbox-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let stored = keys
            .store(&humanitl_config::secret::ApiKey::new(KEY).unwrap())
            .unwrap();
        let recorder = Recorder::open(
            &home.path().join("data/humanitl.db"),
            &home.path().join("data/blobs"),
            humanitl_recorder::RecorderSettings::default(),
        )
        .unwrap();
        let key_ref = stored.key_ref.to_string();
        let service = service_with(
            &home,
            "opencode",
            Some(&key_ref),
            SandboxPorts::none()
                .with_keys(keys)
                .with_recorder(recorder.clone()),
        );

        let log = LogBuffer::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();
        let prepared = tracing::subscriber::with_default(subscriber, || {
            tracing::info!("preparing the sandbox");
            service
                .inner
                .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
        })
        .expect("the session is prepared");

        // In der Sandbox: eine Datei mit dem Schlüssel, und die Konfiguration
        // des Agenten verweist nur auf sie.
        let secret = prepared
            .session
            .files
            .iter()
            .find(|file| file.secret)
            .expect("the key travels as a file");
        assert_eq!(secret.dst, Path::new(opencode::API_KEY_DST));
        assert_eq!(secret.content, KEY.as_bytes());
        let config = prepared
            .session
            .files
            .iter()
            .find(|file| file.dst == Path::new(opencode::CONFIG_DST))
            .expect("opencode.json is there");
        let config = String::from_utf8_lossy(&config.content);
        assert!(
            config.contains("{file:/etc/humanitl/opencode/llm-api-key}"),
            "{config}"
        );
        assert!(!config.contains(KEY), "{config}");

        // Nicht in `argv`, nicht in der Umgebung, nicht in einer Debug-Form.
        let argv = shell_line(&prepared.argv());
        assert!(!argv.contains(KEY), "the key reached argv: {argv}");
        for (name, value) in &prepared.session.session_env {
            assert!(
                !value.contains(KEY),
                "the key reached the environment as {name}"
            );
        }
        let debug = format!("{:?}", prepared.session);
        assert!(!debug.contains(KEY), "the key shows in a Debug form");

        // Nicht im Log.
        let logged = String::from_utf8_lossy(&lock(&log.0)).into_owned();
        assert!(
            logged.contains("preparing the sandbox"),
            "the log was captured"
        );
        assert!(!logged.contains(KEY), "the key reached the log: {logged}");

        // Nicht im Klartext in der Aufzeichnung: Der Start hat ihn in die
        // Masken gelegt, bevor der Agent ihn sieht.
        assert_eq!(
            recorded_authorization(&recorder, KEY).await,
            vec![("authorization".to_owned(), "Bearer ••••".to_owned())]
        );

        // Kein Fund ist er nur an seinem eigenen Ziel: Host und Port von
        // `llm.endpoint`, mit dem Standardport des Schemas.
        let hash = humanitl_core::http::sha256(KEY.as_bytes());
        let masks = recorder.masks();
        assert!(masks.expected_at(&hash, "api.example.com:443"));
        assert!(!masks.expected_at(&hash, "evil.example:443"));
    }

    /// With `agent.adapter = "pi"` the key takes the same way: a file of the
    /// sandbox, read by the command `models.json` names, and nothing else
    /// (HUM-274, HUM-140).
    #[test]
    fn the_key_reaches_pi_through_a_sandbox_file_only() {
        const KEY: &str = "sk-pi-sandbox-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let stored = keys
            .store(&humanitl_config::secret::ApiKey::new(KEY).unwrap())
            .unwrap();
        let key_ref = stored.key_ref.to_string();
        let service = service_with(
            &home,
            "pi",
            Some(&key_ref),
            SandboxPorts::none().with_keys(keys),
        );
        let prepared = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("the session is prepared");

        let secret = prepared
            .session
            .files
            .iter()
            .find(|file| file.secret)
            .expect("the key travels as a file");
        assert_eq!(secret.dst, Path::new(pi::API_KEY_DST));
        assert_eq!(secret.content, KEY.as_bytes());
        let models = prepared
            .session
            .files
            .iter()
            .find(|file| file.dst.ends_with(".pi/agent/models.json"))
            .expect("models.json is there");
        let models = String::from_utf8_lossy(&models.content);
        assert!(
            models.contains("\"apiKey\": \"!cat \\\"$HUMANITL_PI_KEY_FILE\\\"\""),
            "{models}"
        );
        assert!(
            models.contains("\"baseUrl\": \"https://api.example.com/v1\""),
            "{models}"
        );
        assert!(!models.contains(KEY), "{models}");

        let argv = shell_line(&prepared.argv());
        assert!(!argv.contains(KEY), "the key reached argv: {argv}");
        #[cfg(not(target_os = "macos"))]
        assert!(
            argv.contains("PI_OFFLINE"),
            "the adapter contributed: {argv}"
        );
        // Unter macOS steht die Umgebung nicht in der Zeile (HUM-376).
        #[cfg(target_os = "macos")]
        assert!(
            prepared
                .shown()
                .env
                .iter()
                .any(|entry| entry.key == "PI_OFFLINE"),
            "the adapter contributed"
        );
        for (name, value) in &prepared.session.session_env {
            assert!(
                !value.contains(KEY),
                "the key reached the environment as {name}"
            );
        }
    }

    /// With `agent.adapter = "claude"` and no `llm.endpoint` the key travels
    /// as a sandbox file, and the launcher in front of the agent moves it
    /// into `ANTHROPIC_API_KEY` inside the sandbox: it is in no `argv`, in no
    /// variable of the plan, and no finding in `X-Api-Key` at
    /// `api.anthropic.com:443` only (HUM-514).
    ///
    /// Mutation proofs: the key as a `--setenv` value (`ANTHROPIC_API_KEY`
    /// in the adapter's `env`) turns the `argv` assert red; dropping the
    /// launcher in `with_launcher` turns the command assert red;
    /// `endpoint_authority` instead of `inference_authority` in `agent_key`
    /// turns the mask assert red.
    #[tokio::test]
    async fn the_key_reaches_claude_code_through_a_file_and_its_launcher_only() {
        const KEY: &str = "sk-ant-sandbox-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let stored = keys
            .store(&humanitl_config::secret::ApiKey::new(KEY).unwrap())
            .unwrap();
        let recorder = Recorder::open(
            &home.path().join("data/humanitl.db"),
            &home.path().join("data/blobs"),
            humanitl_recorder::RecorderSettings::default(),
        )
        .unwrap();
        let key_ref = stored.key_ref.to_string();
        let service = service_configured(
            &home,
            "claude",
            Some(&key_ref),
            SandboxPorts::none()
                .with_keys(keys)
                .with_recorder(recorder.clone()),
            |config| config.llm.endpoint = None,
        );
        let prepared = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("the session is prepared");

        let secret = prepared
            .session
            .files
            .iter()
            .find(|file| file.secret)
            .expect("the key travels as a file");
        assert_eq!(secret.dst, Path::new(claude::API_KEY_DST));
        assert_eq!(secret.content, KEY.as_bytes());

        let command: Vec<String> = prepared
            .session
            .command
            .iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            command.get(..4),
            Some(
                &[
                    "/bin/sh".to_owned(),
                    "-c".to_owned(),
                    claude::KEY_START_API_KEY.to_owned(),
                    "claude".to_owned(),
                ][..]
            ),
            "the launcher stands in front of the agent: {command:?}"
        );
        assert_eq!(
            humanitl_sandbox::agent::shown_program(&prepared.session.command)
                .map(|program| program.to_string_lossy().into_owned())
                .as_deref()
                .and_then(|program| Path::new(program).file_name())
                .and_then(|name| name.to_str()),
            Some("claude")
        );

        let argv = shell_line(&prepared.argv());
        assert!(!argv.contains(KEY), "the key reached argv: {argv}");
        for (name, value) in &prepared.session.session_env {
            assert!(
                !value.contains(KEY),
                "the key reached the environment as {name}"
            );
            assert_ne!(name, claude::ENV_API_KEY, "the plan sets the key variable");
        }
        #[cfg(not(target_os = "macos"))]
        assert!(
            argv.contains(claude::ENV_NONESSENTIAL_TRAFFIC),
            "the adapter contributed: {argv}"
        );

        let hash = humanitl_core::http::sha256(KEY.as_bytes());
        let masks = recorder.masks();
        assert!(masks.expected_in(&hash, "api.anthropic.com:443", "x-api-key"));
        assert!(
            !masks.expected_at(&hash, "api.anthropic.com:443"),
            "the key goes in X-Api-Key, not in Authorization"
        );
        assert!(!masks.expected_in(&hash, "api.example.com:443", "x-api-key"));
    }

    /// `llm.endpoint` on the Anthropic host but another port and a path is a
    /// gateway (HUM-514, review): the key goes as `ANTHROPIC_AUTH_TOKEN`
    /// with `ANTHROPIC_BASE_URL`, and mask, header and passthrough name that
    /// same target, never the default API on port 443.
    ///
    /// Mutation proof: `is_direct_api` that compares only the host turns the
    /// launcher, environment and mask asserts red.
    #[tokio::test]
    async fn an_anthropic_host_on_another_port_is_a_gateway_for_claude_code() {
        const KEY: &str = "sk-ant-gateway-0123456789abcdef";
        const ENDPOINT: &str = "https://api.anthropic.com:8443/tenant/v1";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let stored = keys
            .store(&humanitl_config::secret::ApiKey::new(KEY).unwrap())
            .unwrap();
        let recorder = Recorder::open(
            &home.path().join("data/humanitl.db"),
            &home.path().join("data/blobs"),
            humanitl_recorder::RecorderSettings::default(),
        )
        .unwrap();
        let key_ref = stored.key_ref.to_string();
        let service = service_configured(
            &home,
            "claude",
            Some(&key_ref),
            SandboxPorts::none()
                .with_keys(keys)
                .with_recorder(recorder.clone()),
            |config| config.llm.endpoint = Some(url::Url::parse(ENDPOINT).unwrap()),
        );
        let prepared = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("the session is prepared");
        assert_eq!(
            prepared
                .session
                .command
                .get(2)
                .map(|word| word.to_string_lossy().into_owned()),
            Some(claude::KEY_START_AUTH_TOKEN.to_owned())
        );
        assert!(
            prepared
                .session
                .session_env
                .iter()
                .any(|(name, value)| name == claude::ENV_BASE_URL
                    && value == "https://api.anthropic.com:8443/tenant"),
            "{:?}",
            prepared.session.session_env
        );
        let hash = humanitl_core::http::sha256(KEY.as_bytes());
        let masks = recorder.masks();
        assert!(masks.expected_at(&hash, "api.anthropic.com:8443"));
        assert!(!masks.expected_in(&hash, "api.anthropic.com:443", "x-api-key"));
        assert!(!masks.expected_at(&hash, "api.anthropic.com:443"));

        let config = (*service.inner.config()).clone();
        let rules = crate::session::session_passthrough(&config);
        let [rule] = rules.as_slice() else {
            panic!("one passthrough rule: {rules:?}");
        };
        assert_eq!(rule.matcher.port, Some(8443));
        assert_eq!(
            rule.matcher.methods,
            Some(vec![humanitl_core::Method::POST])
        );
        assert_eq!(
            rule.matcher.path_prefixes,
            ["/tenant/v1/messages?", "/tenant/v1/messages/count_tokens?"]
        );
    }

    /// A caller's shell gets no launcher: the key goes to the agent, not to
    /// any program the caller names (HUM-514).
    #[test]
    fn a_shell_of_the_caller_gets_no_claude_launcher() {
        let mut config = humanitl_config::Config::default();
        "claude".clone_into(&mut config.agent.adapter);
        let launcher = vec![
            OsString::from("/bin/sh"),
            OsString::from("-c"),
            OsString::from(claude::KEY_START_API_KEY),
            OsString::from("claude"),
        ];
        let shell = vec![OsString::from("bash")];
        assert_eq!(with_launcher(&config, &launcher, shell.clone()), shell);
        let agent = vec![OsString::from("/run/humanitl/agent/claude")];
        assert_eq!(
            with_launcher(&config, &launcher, agent.clone()).len(),
            launcher.len() + agent.len()
        );
    }

    /// A token of the documented form of `claude setup-token`; no real one
    /// (GitHub #191).
    const SIGN_IN_TOKEN: &str = "sk-ant-oat01-StandIn_0123456789-abcdefghijKLMNOP";

    /// Stores [`SIGN_IN_TOKEN`] as the subscription sign-in of Claude Code
    /// under the data directory of [`service_configured`].
    fn store_sign_in(home: &tempfile::TempDir, keys: &KeyStore) {
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        humanitl_sandbox::agent::depot::sign_in::keep(
            &paths,
            keys,
            "claude",
            &humanitl_config::secret::ApiKey::new(SIGN_IN_TOKEN).unwrap(),
            std::time::SystemTime::now(),
        )
        .expect("the token is kept");
    }

    /// GitHub #191: with a stored subscription sign-in and neither a gateway
    /// nor a key, a session of Claude Code gets the token as a sandbox file,
    /// and the launcher in front of the agent moves it into
    /// `CLAUDE_CODE_OAUTH_TOKEN`: it is in no `argv`, no variable of the
    /// plan, no other file of the session, no `Debug` form and no log line,
    /// and the recording masks it in `Authorization` at the Anthropic API.
    /// A plan reads no secret: the file is there, empty.
    ///
    /// Mutation proofs: the token as a plan variable (`ENV_OAUTH_TOKEN` in
    /// the adapter's `env`) turns the environment assert red; the token
    /// file without the launcher (`KEY_START_OAUTH_TOKEN` left out of
    /// `launcher`) turns the command assert red.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn the_subscription_token_reaches_claude_code_through_a_file_and_its_launcher_only() {
        let home = tempfile::TempDir::new().unwrap();
        let keys = KeyStore::for_paths(&humanitl_config::Paths::new(
            humanitl_config::Env::from_pairs([(
                "XDG_DATA_HOME",
                home.path().join("data").display().to_string(),
            )]),
        ))
        .with_secret_tool(Some(fake_secret_tool(home.path())));
        store_sign_in(&home, &keys);
        let recorder = Recorder::open(
            &home.path().join("data/humanitl.db"),
            &home.path().join("data/blobs"),
            humanitl_recorder::RecorderSettings::default(),
        )
        .unwrap();
        let service = service_configured(
            &home,
            "claude",
            None,
            SandboxPorts::none()
                .with_keys(keys)
                .with_recorder(recorder.clone()),
            |_| {},
        );
        let log = LogBuffer::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();
        let prepared = tracing::subscriber::with_default(subscriber, || {
            tracing::info!("preparing the sandbox");
            service
                .inner
                .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
        })
        .expect("the session is prepared");

        let secrets: Vec<(&Path, &[u8])> = prepared
            .session
            .files
            .iter()
            .filter(|file| file.secret)
            .map(|file| (file.dst.as_path(), file.content.as_slice()))
            .collect();
        assert_eq!(
            secrets,
            vec![(Path::new(claude::OAUTH_TOKEN_DST), SIGN_IN_TOKEN.as_bytes())]
        );
        let command: Vec<String> = prepared
            .session
            .command
            .iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            command.get(..4),
            Some(
                &[
                    "/bin/sh".to_owned(),
                    "-c".to_owned(),
                    claude::KEY_START_OAUTH_TOKEN.to_owned(),
                    "claude".to_owned(),
                ][..]
            ),
            "the launcher stands in front of the agent: {command:?}"
        );
        let argv = shell_line(&prepared.argv());
        let debug = format!("{:?}", prepared.session);
        let logged = String::from_utf8_lossy(&lock(&log.0)).into_owned();
        assert!(
            logged.contains("preparing the sandbox"),
            "the log was captured"
        );
        assert!(
            !argv.contains(SIGN_IN_TOKEN),
            "the token reached argv: {argv}"
        );
        assert!(
            !debug.contains(SIGN_IN_TOKEN),
            "the token shows in a Debug form"
        );
        assert!(!logged.contains(SIGN_IN_TOKEN), "the token reached the log");
        for (name, value) in &prepared.session.session_env {
            assert!(
                !value.contains(SIGN_IN_TOKEN),
                "the token reached the environment as {name}"
            );
            assert_ne!(name, claude::ENV_OAUTH_TOKEN, "the plan sets the variable");
        }
        for file in prepared.session.files.iter().filter(|file| !file.secret) {
            assert!(
                !String::from_utf8_lossy(&file.content).contains(SIGN_IN_TOKEN),
                "the token in {}",
                file.dst.display()
            );
        }
        let hash = humanitl_core::http::sha256(SIGN_IN_TOKEN.as_bytes());
        assert!(
            recorder
                .masks()
                .expected_in(&hash, "api.anthropic.com:443", "authorization")
        );

        // A plan reads no secret: the file stands there, empty.
        let plan = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Plan)
            .expect("the plan is prepared");
        let planned: Vec<(&Path, usize)> = plan
            .session
            .files
            .iter()
            .filter(|file| file.secret)
            .map(|file| (file.dst.as_path(), file.content.len()))
            .collect();
        assert_eq!(planned, vec![(Path::new(claude::OAUTH_TOKEN_DST), 0)]);
    }

    /// GitHub #191, the one rule of which credential a session of Claude
    /// Code gets: an own key (`agents.claude.api_key_ref`) or a gateway in
    /// `llm.endpoint` the person chose wins, and the session gets that and
    /// not the token; without them, the token. One case each.
    ///
    /// Mutation proof: `takes_sign_in` that ignores the key, or the gateway,
    /// gives the token to that session as well and turns its case red.
    #[test]
    #[allow(clippy::too_many_lines, clippy::type_complexity)]
    fn a_key_or_a_gateway_goes_before_the_subscription_token() {
        type Tweak = Box<dyn FnOnce(&mut humanitl_config::Config)>;
        const OWN: &str = "sk-ant-own-0123456789abcdef";
        const GATEWAY_KEY: &str = "sk-gateway-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let keys = KeyStore::for_paths(&humanitl_config::Paths::new(
            humanitl_config::Env::from_pairs([(
                "XDG_DATA_HOME",
                home.path().join("data").display().to_string(),
            )]),
        ))
        .with_secret_tool(Some(fake_secret_tool(home.path())));
        store_sign_in(&home, &keys);
        let own_ref = keys
            .store_named(
                "agent-claude",
                &humanitl_config::secret::ApiKey::new(OWN).unwrap(),
            )
            .unwrap()
            .key_ref
            .to_string();
        let gateway_ref = keys
            .store_named(
                "llm",
                &humanitl_config::secret::ApiKey::new(GATEWAY_KEY).unwrap(),
            )
            .unwrap()
            .key_ref
            .to_string();

        let cases: Vec<(&str, Option<String>, Tweak, &str, &[u8])> = vec![
            (
                "own key",
                None,
                Box::new(move |config: &mut humanitl_config::Config| {
                    config.agents.claude.api_key_ref = Some(own_ref);
                }),
                claude::API_KEY_DST,
                OWN.as_bytes(),
            ),
            (
                "gateway",
                Some(gateway_ref),
                Box::new(|_: &mut humanitl_config::Config| {}),
                claude::API_KEY_DST,
                GATEWAY_KEY.as_bytes(),
            ),
            (
                "neither",
                None,
                Box::new(|_: &mut humanitl_config::Config| {}),
                claude::OAUTH_TOKEN_DST,
                SIGN_IN_TOKEN.as_bytes(),
            ),
        ];
        let token_hash = humanitl_core::http::sha256(SIGN_IN_TOKEN.as_bytes());
        for (round, (case, shared, tweak, dst, content)) in cases.into_iter().enumerate() {
            let recorder = Recorder::open(
                &home.path().join(format!("data/humanitl-{round}.db")),
                &home.path().join(format!("data/blobs-{round}")),
                humanitl_recorder::RecorderSettings::default(),
            )
            .unwrap();
            let service = service_configured(
                &home,
                "claude",
                shared.as_deref(),
                SandboxPorts::none()
                    .with_keys(keys.clone())
                    .with_recorder(recorder.clone()),
                tweak,
            );
            let prepared = service
                .inner
                .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
                .expect("the session is prepared");
            let secrets: Vec<(&Path, &[u8])> = prepared
                .session
                .files
                .iter()
                .filter(|file| file.secret)
                .map(|file| (file.dst.as_path(), file.content.as_slice()))
                .collect();
            assert_eq!(secrets, vec![(Path::new(dst), content)], "{case}");
            let script = prepared
                .session
                .command
                .get(2)
                .map(|word| word.to_string_lossy().into_owned())
                .unwrap_or_default();
            assert_eq!(
                script.contains(claude::ENV_OAUTH_TOKEN),
                dst == claude::OAUTH_TOKEN_DST,
                "{case}: {script}"
            );
            // Where a key wins, the token is not even read from the store.
            assert_eq!(
                recorder
                    .masks()
                    .expected_in(&token_hash, "api.anthropic.com:443", "authorization"),
                dst == claude::OAUTH_TOKEN_DST,
                "{case}: the token was read"
            );
        }
    }

    /// GitHub #199: two agents with two keys of their own, and a shared key
    /// for the model server beside them. A session of each agent gets its
    /// own agent's key, never the other's and never the shared one; the
    /// model server drops out of the session, so the own key never goes to
    /// the server's endpoint. The key is in no `argv`, no variable of the
    /// plan, no `Debug` form and no log line.
    ///
    /// Mutation proofs: a `key_origin` that takes `llm.api_key_ref` before
    /// `agents.<id>.api_key_ref` gives both sessions the shared key and turns
    /// the content asserts red; dropping `with_own_key` in `prepare_picking`
    /// does the same.
    #[test]
    fn two_agents_with_two_keys_each_get_their_own() {
        const SHARED: &str = "sk-shared-server-0123456789abcdef";
        const CLAUDE_KEY: &str = "sk-ant-own-0123456789abcdef";
        const CODEX_KEY: &str = "sk-proj-own-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let store = |name: &str, key: &str| {
            keys.store_named(name, &humanitl_config::secret::ApiKey::new(key).unwrap())
                .unwrap()
                .key_ref
                .to_string()
        };
        let shared = store("llm", SHARED);
        let claude_ref = store("agent-claude", CLAUDE_KEY);
        let codex_ref = store("agent-codex", CODEX_KEY);

        for (agent, own, other) in [
            ("claude", CLAUDE_KEY, CODEX_KEY),
            ("codex", CODEX_KEY, CLAUDE_KEY),
        ] {
            let (claude_ref, codex_ref) = (claude_ref.clone(), codex_ref.clone());
            let service = service_configured(
                &home,
                agent,
                Some(&shared),
                SandboxPorts::none().with_keys(keys.clone()),
                move |config| {
                    config.agents.claude.api_key_ref = Some(claude_ref);
                    config.agents.codex.api_key_ref = Some(codex_ref);
                },
            );
            let log = LogBuffer::default();
            let writer = log.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_writer(move || writer.clone())
                .finish();
            let prepared = tracing::subscriber::with_default(subscriber, || {
                tracing::info!("preparing the sandbox");
                service.inner.prepare_keyed(
                    &v1::sandbox_request::Plan::default(),
                    &[],
                    KeyNeed::Start,
                )
            })
            .expect("the session is prepared");

            let secrets: Vec<&[u8]> = prepared
                .session
                .files
                .iter()
                .filter(|file| file.secret)
                .map(|file| file.content.as_slice())
                .collect();
            assert_eq!(secrets, vec![own.as_bytes()], "{agent} got another key");
            let argv = shell_line(&prepared.argv());
            let debug = format!("{:?}", prepared.session);
            let logged = String::from_utf8_lossy(&lock(&log.0)).into_owned();
            assert!(
                logged.contains("preparing the sandbox"),
                "the log was captured"
            );
            for key in [own, other, SHARED] {
                assert!(!argv.contains(key), "{agent}: a key reached argv: {argv}");
                assert!(!debug.contains(key), "{agent}: a key shows in a Debug form");
                assert!(!logged.contains(key), "{agent}: a key reached the log");
                for (name, value) in &prepared.session.session_env {
                    assert!(!value.contains(key), "{agent}: a key reached {name}");
                }
            }
            for file in prepared.session.files.iter().filter(|file| !file.secret) {
                let text = String::from_utf8_lossy(&file.content);
                for key in [own, other, SHARED] {
                    assert!(
                        !text.contains(key),
                        "{agent}: a key in {}",
                        file.dst.display()
                    );
                }
                assert!(
                    !text.contains("api.example.com"),
                    "{agent}: the model server is still in {}",
                    file.dst.display()
                );
            }
        }
    }

    /// GitHub #199, review: a model server named for the session does not
    /// fall away silently when the agent's own key takes the session; the
    /// notice `LLM_015` names it. Without a named server, and without an own
    /// key, there is no notice.
    #[test]
    fn a_named_server_dropped_by_the_own_key_is_said() {
        let mut config = humanitl_config::Config::default();
        "claude".clone_into(&mut config.agent.adapter);
        config.llm.server = Some("home".to_owned());
        config.agents.claude.api_key_ref = Some("file:agent-claude".to_owned());
        let notice = with_own_key(&mut config.clone()).expect("a notice");
        assert_eq!(notice.code, codes::LLM_015);
        assert_eq!(notice.severity, Severity::Info);
        assert!(notice.why.contains("home"), "{}", notice.why);
        let mut unnamed = config.clone();
        unnamed.llm.server = None;
        assert!(with_own_key(&mut unnamed).is_none());
        let mut shared = config;
        shared.agents.claude.api_key_ref = None;
        assert!(with_own_key(&mut shared).is_none());
    }

    /// GitHub #199: an agent that reaches a model only through the model
    /// server keeps the server's key and the server, even with an own
    /// reference written by hand.
    #[test]
    fn an_agent_of_the_model_server_keeps_the_shared_key() {
        const SHARED: &str = "sk-shared-server-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let shared = keys
            .store(&humanitl_config::secret::ApiKey::new(SHARED).unwrap())
            .unwrap()
            .key_ref
            .to_string();
        let own = keys
            .store_named(
                "agent-opencode",
                &humanitl_config::secret::ApiKey::new("sk-own-0123456789abcdef").unwrap(),
            )
            .unwrap()
            .key_ref
            .to_string();
        let service = service_configured(
            &home,
            "opencode",
            Some(&shared),
            SandboxPorts::none().with_keys(keys),
            move |config| config.agents.opencode.api_key_ref = Some(own),
        );
        let prepared = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("the session is prepared");
        let secret = prepared
            .session
            .files
            .iter()
            .find(|file| file.secret)
            .expect("the key travels as a file");
        assert_eq!(secret.content, SHARED.as_bytes());
    }

    /// GitHub #199: an option the adapter does not declare, or a value
    /// outside the declared ones, refuses the start with `CONFIG_003`; the
    /// old `agent.pi.web_access` reaches the adapter as its option.
    #[test]
    fn an_undeclared_option_refuses_the_start() {
        let home = tempfile::TempDir::new().unwrap();
        let service = service_configured(&home, "claude", None, SandboxPorts::none(), |config| {
            config.agents.claude.options.insert(
                "web_access".to_owned(),
                humanitl_config::AgentOptionValue::Text("on".to_owned()),
            );
        });
        let Err(refused) =
            service
                .inner
                .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
        else {
            panic!("an option claude does not know refuses the start");
        };
        assert_eq!(refused.code, codes::CONFIG_003);
        assert!(
            refused.why.contains("agents.claude.options.web_access"),
            "{}",
            refused.why
        );
    }

    /// With `agent.adapter = "codex"` and no `llm.endpoint` the key travels
    /// as a sandbox file, the launcher in front of the agent moves it into
    /// `OPENAI_API_KEY` inside the sandbox, and its mask names
    /// `Authorization` at `api.openai.com:443`, where Codex's own provider
    /// sends it (HUM-515): in no `argv`, in no variable of the plan.
    ///
    /// Mutation proofs: the key in the adapter's `env` turns the `argv`
    /// assert red; `resolved_base` that ignores the key reference (the
    /// `ChatGPT` backend) turns the mask assert red.
    #[tokio::test]
    async fn the_key_reaches_codex_through_a_file_and_its_launcher_only() {
        const KEY: &str = "sk-proj-sandbox-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let stored = keys
            .store(&humanitl_config::secret::ApiKey::new(KEY).unwrap())
            .unwrap();
        let recorder = Recorder::open(
            &home.path().join("data/humanitl.db"),
            &home.path().join("data/blobs"),
            humanitl_recorder::RecorderSettings::default(),
        )
        .unwrap();
        let key_ref = stored.key_ref.to_string();
        let service = service_configured(
            &home,
            "codex",
            Some(&key_ref),
            SandboxPorts::none()
                .with_keys(keys)
                .with_recorder(recorder.clone()),
            |config| config.llm.endpoint = None,
        );
        let prepared = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("the session is prepared");

        let secret = prepared
            .session
            .files
            .iter()
            .find(|file| file.secret)
            .expect("the key travels as a file");
        assert_eq!(secret.dst, Path::new(codex::API_KEY_DST));
        assert_eq!(secret.content, KEY.as_bytes());
        assert_eq!(
            prepared
                .session
                .command
                .get(2)
                .map(|word| word.to_string_lossy().into_owned()),
            Some(codex::KEY_START.to_owned()),
            "the launcher stands in front of the agent"
        );
        let argv = shell_line(&prepared.argv());
        assert!(!argv.contains(KEY), "the key reached argv: {argv}");
        for (name, value) in &prepared.session.session_env {
            assert!(
                !value.contains(KEY),
                "the key reached the environment as {name}"
            );
            assert_ne!(name, codex::ENV_API_KEY, "the plan sets the key variable");
        }
        let hash = humanitl_core::http::sha256(KEY.as_bytes());
        let masks = recorder.masks();
        assert!(masks.expected_at(&hash, "api.openai.com:443"));
        assert!(!masks.expected_at(&hash, "chatgpt.com:443"));
        let config = (*service.inner.config()).clone();
        let routes: Vec<_> = crate::session::session_passthrough(&config)
            .into_iter()
            .map(|rule| (rule.matcher.methods, rule.matcher.path_prefixes))
            .collect();
        assert_eq!(
            routes,
            [
                (
                    Some(vec![humanitl_core::Method::POST]),
                    vec!["/v1/responses?".to_owned()]
                ),
                (
                    Some(vec![humanitl_core::Method::GET]),
                    vec!["/v1/models?".to_owned()]
                ),
            ]
        );
    }

    /// With `agent.adapter = "agy"` and no `llm.endpoint` the key travels as
    /// a sandbox file, the launcher in front of the agent writes the
    /// settings and moves the key into `GEMINI_API_KEY` inside the sandbox,
    /// and its mask names `x-goog-api-key` at
    /// `generativelanguage.googleapis.com:443`, where the Gemini API takes it
    /// (HUM-517): in no `argv`, in no variable of the plan.
    ///
    /// Mutation proofs: the key in the adapter's `env` turns the `argv`
    /// assert red; `key_header` left at `authorization` turns the mask
    /// assert red.
    #[tokio::test]
    async fn the_key_reaches_agy_through_a_file_and_its_launcher_only() {
        const KEY: &str = "AIza-sandbox-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let stored = keys
            .store(&humanitl_config::secret::ApiKey::new(KEY).unwrap())
            .unwrap();
        let recorder = Recorder::open(
            &home.path().join("data/humanitl.db"),
            &home.path().join("data/blobs"),
            humanitl_recorder::RecorderSettings::default(),
        )
        .unwrap();
        let key_ref = stored.key_ref.to_string();
        let service = service_configured(
            &home,
            "agy",
            Some(&key_ref),
            SandboxPorts::none()
                .with_keys(keys)
                .with_recorder(recorder.clone()),
            |config| config.llm.endpoint = None,
        );
        let prepared = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("the session is prepared");

        let secret = prepared
            .session
            .files
            .iter()
            .find(|file| file.secret)
            .expect("the key travels as a file");
        assert_eq!(secret.dst, Path::new(agy::API_KEY_DST));
        assert_eq!(secret.content, KEY.as_bytes());
        assert_eq!(
            prepared
                .session
                .command
                .get(2)
                .map(|word| word.to_string_lossy().into_owned()),
            Some(agy::KEY_START.to_owned()),
            "the launcher stands in front of the agent"
        );
        let argv = shell_line(&prepared.argv());
        assert!(!argv.contains(KEY), "the key reached argv: {argv}");
        for (name, value) in &prepared.session.session_env {
            assert!(
                !value.contains(KEY),
                "the key reached the environment as {name}"
            );
            assert_ne!(name, agy::ENV_API_KEY, "the plan sets the key variable");
            assert_ne!(name, "DBUS_SESSION_BUS_ADDRESS");
        }
        let hash = humanitl_core::http::sha256(KEY.as_bytes());
        let masks = recorder.masks();
        assert!(masks.expected_in(
            &hash,
            "generativelanguage.googleapis.com:443",
            "x-goog-api-key"
        ));
        assert!(
            !masks.expected_at(&hash, "generativelanguage.googleapis.com:443"),
            "the key goes in x-goog-api-key, not in Authorization"
        );
        let config = (*service.inner.config()).clone();
        let rules = crate::session::session_passthrough(&config);
        let [generate, list] = rules.as_slice() else {
            panic!("two passthrough rules: {rules:?}");
        };
        assert_eq!(
            generate.matcher.methods,
            Some(vec![humanitl_core::Method::POST])
        );
        assert_eq!(
            generate.matcher.path_prefixes,
            ["/v1beta/models/", "/v1/models/"]
        );
        assert!(generate.matcher.path.is_some(), "only the generate calls");
        assert_eq!(list.matcher.methods, Some(vec![humanitl_core::Method::GET]));
        assert_eq!(
            list.matcher.path_prefixes,
            ["/v1beta/models?", "/v1/models?"]
        );
    }

    /// Zeichnet eine Anfrage mit `Authorization: Bearer <key>` auf und liest
    /// ihre Kopfzeilen aus der Aufzeichnung zurück.
    async fn recorded_authorization(recorder: &Recorder, key: &str) -> Vec<(String, String)> {
        recorder.start_session(&humanitl_recorder::SessionMeta {
            id: SessionId::new(),
            started_at: SystemTime::now(),
            sandbox_profile: "test".to_owned(),
            llm_endpoint: None,
            work_dir: "/work".to_owned(),
            agent: "opencode".to_owned(),
        });
        let flow = humanitl_core::FlowId::new();
        let request = humanitl_core::HttpRequest::new(
            humanitl_core::Method::POST,
            humanitl_core::Scheme::Http,
            humanitl_core::Authority::new(
                humanitl_core::HostName::parse("192.168.1.20").unwrap(),
                11434,
            ),
            "/v1/chat/completions",
        );
        recorder.apply(&humanitl_core::FlowEvent::Received {
            flow_id: flow,
            at: SystemTime::now(),
            request: Box::new(request),
        });
        let mut headers = humanitl_core::HeaderMap::new();
        headers.insert(
            "authorization",
            humanitl_core::http::HeaderValue::from_str(&format!("Bearer {key}")).unwrap(),
        );
        recorder
            .store_message(
                flow,
                humanitl_recorder::Dir::Request,
                &headers,
                bytes::Bytes::new(),
            )
            .await
            .unwrap();
        recorder.flush().await;
        let detail = recorder.get_flow(flow).await.unwrap().unwrap();
        detail
            .messages
            .first()
            .expect("the request is recorded")
            .headers
            .clone()
    }

    /// Der Kanal in den Ereignisstrom aus den Anschlüssen steht in den
    /// Optionen jedes Plans, und `launch_with` gibt genau diese dem Backend
    /// (HUM-477). Ohne Anschluss steht dort keiner.
    #[test]
    fn the_sandbox_notices_reach_the_launch_options() {
        let home = tempfile::TempDir::new().unwrap();
        let sink = humanitl_core::SandboxNoticeSink::announcing(|_| {});
        let service = service_with(
            &home,
            "opencode",
            None,
            SandboxPorts::none().with_sandbox_notices(sink),
        );
        let prepared = service
            .inner
            .prepare_with_command(&v1::sandbox_request::Plan::default(), &[])
            .expect("a plan");
        assert!(prepared.options.notices.is_some());

        let without = service_for(&home, "opencode");
        let prepared = without
            .inner
            .prepare_with_command(&v1::sandbox_request::Plan::default(), &[])
            .expect("a plan");
        assert!(prepared.options.notices.is_none());
    }

    /// Ein Plan liest den Schlüssel nie: Die Datei steht da, damit Plan und
    /// Start dieselbe Kommandozeile haben, aber leer (HUM-140). Ein Start ohne
    /// Schlüssel im Speicher bricht mit `LLM_009` samt Vorschlag ab.
    #[test]
    fn a_plan_announces_the_key_file_but_reads_no_key() {
        let home = tempfile::TempDir::new().unwrap();
        // Ein Schlüsselbund ohne Eintrag: Läse der Plan, bräche er mit
        // `LLM_009`.
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let service = service_with(
            &home,
            "opencode",
            Some("secret-service:humanitl/llm"),
            SandboxPorts::none().with_keys(keys),
        );
        let prepared = service
            .inner
            .prepare_with_command(&v1::sandbox_request::Plan::default(), &[])
            .expect("a plan needs no key");
        let secret = prepared
            .session
            .files
            .iter()
            .find(|file| file.secret)
            .expect("the plan shows the key file");
        assert!(secret.content.is_empty());

        let refused = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect_err("a start without the key stops");
        assert_eq!(refused.code, codes::LLM_009);
        assert_eq!(
            refused.fix,
            Some(FixAction::CopyCommand("humanitl llm key set".to_owned()))
        );
    }

    /// A caller's command starts without the key when the store does not
    /// give it out, and says so with `LLM_009` as a warning; the agent the
    /// daemon starts itself still stops (HUM-280).
    #[test]
    fn a_shell_starts_without_a_key_the_store_does_not_give() {
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let service = service_with(
            &home,
            "opencode",
            Some("secret-service:humanitl/llm"),
            SandboxPorts::none().with_keys(keys),
        );
        let shell = service
            .inner
            .prepare_keyed(
                &v1::sandbox_request::Plan::default(),
                &[OsString::from("bash")],
                KeyNeed::Start,
            )
            .expect("a shell starts without the key");
        assert!(
            !shell.session.files.iter().any(|file| file.secret),
            "no key file without a key"
        );
        let warning = shell
            .warnings
            .iter()
            .find(|found| found.code == codes::LLM_009)
            .expect("the start says it has no key");
        assert_eq!(warning.severity, Severity::Warning);
        assert!(warning.why.contains("without the key"), "{}", warning.why);

        let refused = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect_err("the agent itself still stops");
        assert_eq!(refused.code, codes::LLM_009);
    }

    /// A key reference whose key never reached the session (`LLM_009` for a
    /// caller's shell) leaves no passthrough that only a key opens
    /// (HUM-517, review): for `agy` the Gemini API is held again, the seed
    /// carries no `modelProvider`, and the rest of the bundled group stays.
    /// With the key delivered the passthrough stands.
    ///
    /// Mutation proof: dropping the call of `passthrough_without_key` turns
    /// the first assert red. The seed follows the delivered key itself
    /// (`AgentContext::llm_key`).
    #[test]
    fn a_session_without_its_key_keeps_no_keyed_passthrough() {
        let home = tempfile::TempDir::new().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let keys =
            KeyStore::for_paths(&paths).with_secret_tool(Some(fake_secret_tool(home.path())));
        let store = Arc::new(RulesStore::in_memory(SessionId::new()));
        let service = service_configured(
            &home,
            "agy",
            Some("secret-service:humanitl/gemini"),
            SandboxPorts::none()
                .with_keys(keys)
                .with_rules(Arc::clone(&store)),
            |config| config.llm.endpoint = None,
        );
        let config = (*service.inner.config()).clone();
        let keyed = crate::session::session_passthrough(&config);
        assert!(!keyed.is_empty(), "a keyed passthrough");
        let other = humanitl_core::rule::Rule::new(
            humanitl_core::RuleId::new(),
            humanitl_core::rule::Action::Allow,
            humanitl_core::rule::Matcher::host(humanitl_core::rule::HostPattern::Exact(
                humanitl_core::HostName::parse("example.com").unwrap(),
            )),
        );
        store.set_bundled(&[keyed, vec![other.clone()]].concat());

        let shell = service
            .inner
            .prepare_keyed(
                &v1::sandbox_request::Plan::default(),
                &[OsString::from("bash")],
                KeyNeed::Start,
            )
            .expect("a shell starts without the key");
        let bundled: Vec<_> = store
            .list()
            .into_iter()
            .filter(|stored| stored.rule.bundled)
            .map(|stored| stored.rule)
            .collect();
        assert!(
            !bundled.iter().any(|rule| rule.passthrough_llm),
            "the Gemini API stays open without a key: {bundled:?}"
        );
        assert!(bundled.iter().any(|rule| rule.id == other.id));
        let seed = shell
            .session
            .files
            .iter()
            .find(|file| file.dst == Path::new(agy::SETTINGS_SEED_DST))
            .expect("the settings seed");
        let seed = String::from_utf8_lossy(&seed.content).into_owned();
        assert!(!seed.contains("modelProvider"), "{seed}");
    }

    /// HUM-532: Ohne gewählten Ordner nennt der Plan keinen, gleich in
    /// welchem Verzeichnis der Daemon läuft; das Setup verlangt dann eine
    /// Auswahl, statt das Arbeitsverzeichnis des Daemons vorzuschlagen.
    #[test]
    fn the_daemons_working_directory_is_never_the_project() {
        let home = tempfile::TempDir::new().unwrap();
        let service = service_for(&home, "opencode");
        let inner = &service.inner;
        let mut config = (*inner.config()).clone();
        config.sandbox.work_dir = None;
        let plan = v1::sandbox_request::Plan::default();
        assert_eq!(
            inner.work_dir(&config, &inner.pending_choice(), &plan),
            PathBuf::new()
        );
        let project = home.path().join("project");
        config.sandbox.work_dir = Some(project.clone());
        assert_eq!(
            inner.work_dir(&config, &inner.pending_choice(), &plan),
            project
        );
    }

    /// Die Namen der Umgebung, die eine Sitzung mit diesem Kommando bekäme.
    fn env_keys_for(service: &SandboxService, command: &[&str]) -> Vec<String> {
        let command: Vec<OsString> = command.iter().map(|arg| OsString::from(*arg)).collect();
        let prepared = service
            .inner
            .prepare_with_command(&v1::sandbox_request::Plan::default(), &command)
            .expect("the session is prepared");
        prepared
            .session
            .session_env
            .iter()
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// Der genannte Agent bekommt seine Umgebung, ein anderes Kommando nicht
    /// (HUM-135).
    ///
    /// Bis zum 2026-09-07 hing der Beitrag daran, ob **irgendein** Kommando
    /// genannt wurde; `humanitl run -- opencode` startete den Agenten damit
    /// ohne die Konfiguration, die dieses Produkt für ihn baut.
    #[test]
    fn a_named_agent_still_gets_its_environment() {
        let home = tempfile::TempDir::new().unwrap();
        // A model server, so the agent the daemon starts itself is not refused
        // with `LLM_012` and gets its catalog path (GitHub #112).
        let service = service_configured(&home, "opencode", None, SandboxPorts::none(), |config| {
            config.llm.endpoint = Some(url::Url::parse("http://192.168.1.50:11434").unwrap());
        });

        for named in [
            vec!["opencode"],
            vec!["opencode", "run", "say hello"],
            vec!["/usr/local/bin/opencode", "--version"],
            vec![],
        ] {
            let keys = env_keys_for(&service, &named);
            for wanted in [
                "OPENCODE_CONFIG",
                "OPENCODE_MODELS_PATH",
                "OPENCODE_DISABLE_MODELS_FETCH",
            ] {
                assert!(
                    keys.iter().any(|key| key == wanted),
                    "{named:?} is the agent, so it needs {wanted}: {keys:?}"
                );
            }
        }

        // Since HUM-280 a command of its own gets the same contribution: a
        // shell in which the person starts the agent by hand needs the same
        // configuration as the agent the daemon starts.
        for other in [vec!["bash"], vec!["sh", "-c", "opencode"]] {
            let keys = env_keys_for(&service, &other);
            assert!(
                keys.iter().any(|key| key == "OPENCODE_CONFIG"),
                "{other:?} is a shell for the agent: {keys:?}"
            );
        }
    }

    /// A native executable in a per-user bin directory, as the ELF check
    /// wants it (HUM-278).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn native_program(dir: &Path, name: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::create_dir_all(dir).unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = dir.join(name);
        std::fs::copy("/bin/true", &path)
            .or_else(|_| std::fs::copy("/usr/bin/true", &path))
            .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// A session started with a caller's command binds the configured agent
    /// by HUM-278's rules and puts its directory first on `PATH`; the
    /// caller's own command is not bound and not rewritten (HUM-280).
    // Plant mit dem Linux-Sandbox-Backend (HUM-312).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_callers_command_gets_the_configured_agent_on_its_path() {
        let home = tempfile::TempDir::new().unwrap();
        // A name no system has under `/usr`, so the sandbox cannot start it
        // as it is and the search goes to the per-user directories.
        let agent = native_program(&home.path().join(".opencode/bin"), "hum280-agent");
        let elsewhere = native_program(&home.path().join("tools"), "hum280-tool");
        let service = service_configured(&home, "opencode", None, SandboxPorts::none(), |c| {
            c.agent.command = Some(vec!["hum280-agent".to_owned()]);
        });

        for caller in [
            vec![OsString::from("bash")],
            vec![elsewhere.clone().into_os_string(), OsString::from("-v")],
        ] {
            let prepared = service
                .inner
                .prepare_with_command(&v1::sandbox_request::Plan::default(), &caller)
                .expect("the session is prepared");
            let program = prepared
                .session
                .agent_program
                .clone()
                .unwrap_or_else(|| panic!("{caller:?}: the configured agent is bound"));
            assert_eq!(program.dst, Path::new("/run/humanitl/agent/hum280-agent"));
            assert_eq!(program.host, agent.canonicalize().unwrap());
            assert_eq!(
                prepared.session.command, caller,
                "the caller's command is neither bound nor rewritten"
            );

            let env = prepared.profile.effective_env(&prepared.session, None);
            let path = env
                .iter()
                .find(|(key, _)| key == "PATH")
                .map(|(_, value)| value.clone())
                .expect("the sandbox has a PATH");
            assert!(
                path.starts_with("/run/humanitl/agent:"),
                "{caller:?}: the bind is first on PATH: {path}"
            );
            assert!(
                env.iter().any(|(key, _)| key == "OPENCODE_CONFIG"),
                "{caller:?}: the adapter's configuration is there"
            );

            let argv = prepared.argv();
            let elsewhere = elsewhere.as_os_str();
            assert!(
                !argv
                    .windows(2)
                    .any(|w| w[0].to_string_lossy().contains("bind") && w[1] == elsewhere),
                "{caller:?}: the caller's file is never bound: {argv:?}"
            );
            assert!(
                argv.iter()
                    .any(|arg| arg == humanitl_sandbox::SHIM_CONTROLLING_TERMINAL),
                "the screen's line asks for the controlling terminal, as the start does"
            );
        }
    }

    /// Ein Adapter, den es nicht gibt, bleibt ein Befund und wird nicht still
    /// zur Shell.
    #[test]
    fn an_unknown_adapter_is_still_config_003() {
        let home = tempfile::TempDir::new().unwrap();
        let service = service_for(&home, "there-is-no-such-adapter");
        let diagnostic = service
            .inner
            .prepare_with_command(&v1::sandbox_request::Plan::default(), &[])
            .expect_err("an adapter that does not exist stops the start");
        assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
    }

    /// Der Plan eines Dienstes mit `tweak` und einem Sandbox-Backend der Fassung
    /// `version`, ohne ein echtes zu fragen (HUM-357).
    #[cfg(target_os = "linux")]
    fn plan_with(
        home: &tempfile::TempDir,
        version: humanitl_sandbox::Version,
        tweak: impl FnOnce(&mut humanitl_config::Config),
    ) -> (SandboxService, Prepared) {
        let service = service_configured(home, "opencode", None, SandboxPorts::none(), tweak);
        let mut prepared = service
            .inner
            .prepare_with_command(&v1::sandbox_request::Plan::default(), &[])
            .expect("the plan");
        // Eine bestimmte Fassung gibt es nur am konkreten Backend.
        prepared.backend = Backend::from(humanitl_sandbox::BwrapBackend::unchecked(
            "bwrap",
            version,
            service.inner.paths.clone(),
        ));
        (service, prepared)
    }

    /// Ob das Laufzeitverzeichnis der Testdienste auf tmpfs liegt.
    #[cfg(target_os = "linux")]
    fn runtime_on_tmpfs(home: &tempfile::TempDir) -> bool {
        humanitl_sandbox::disposable::require_tmpfs(&home.path().join("run")).is_ok()
    }

    /// Die Vorgabe `auto` löst der Daemon gegen das System auf (HUM-357):
    /// eine Wegwerf-Sandbox mit `--overlay`, schreibbarem Projekt und
    /// Laufzeitverzeichnis auf tmpfs, sonst `direct` mit `SANDBOX_033`, das
    /// den Grund nennt; ein altes bubblewrap und ein nur lesbares Projekt
    /// nennen je ihren eigenen.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_default_mode_resolves_against_the_system() {
        use humanitl_sandbox::Version;

        let home = tempfile::TempDir::new().unwrap();
        let (_service, prepared) = plan_with(&home, Version(0, 11, 0), |_| {});
        assert_eq!(prepared.wanted_mode, SandboxMode::Auto);
        let choice = prepared.mode_choice(SandboxMode::Auto).unwrap();
        if runtime_on_tmpfs(&home) {
            assert_eq!(choice.mode, SandboxMode::Disposable, "{choice:?}");
            assert!(choice.notice.is_none());
        } else {
            assert_eq!(choice.mode, SandboxMode::Direct);
            let notice = choice.notice.expect("the notice");
            assert_eq!(notice.code.as_str(), "SANDBOX_033");
            assert!(notice.why.contains("not on tmpfs"), "{}", notice.why);
        }

        let (_service, prepared) = plan_with(&home, Version(0, 9, 0), |_| {});
        let choice = prepared.mode_choice(SandboxMode::Auto).unwrap();
        assert_eq!(choice.mode, SandboxMode::Direct);
        let notice = choice.notice.expect("old bubblewrap");
        assert_eq!(notice.code.as_str(), "SANDBOX_033");
        assert_eq!(notice.severity, Severity::Warning);
        assert!(notice.why.contains("bubblewrap 0.9.0"), "{}", notice.why);

        let (_service, prepared) = plan_with(&home, Version(0, 11, 0), |config| {
            config.sandbox.work_mode = WorkMode::Ro;
        });
        let choice = prepared.mode_choice(SandboxMode::Auto).unwrap();
        assert_eq!(choice.mode, SandboxMode::Direct);
        let notice = choice.notice.expect("read-only project");
        assert_eq!(notice.code.as_str(), "SANDBOX_033");
        assert!(notice.why.contains("read-only"), "{}", notice.why);
    }

    /// Ein ausdrückliches `disposable`, aus der Konfiguration oder dem Start,
    /// lehnt ab, wo es nicht geht (HUM-357); `direct` fragt nichts.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_explicit_disposable_still_refuses_where_it_cannot_run() {
        use humanitl_sandbox::Version;

        let home = tempfile::TempDir::new().unwrap();
        let (_service, prepared) = plan_with(&home, Version(0, 9, 0), |config| {
            config.sandbox.mode = SandboxMode::Disposable;
        });
        let refused = prepared
            .mode_choice(prepared.wanted_mode)
            .expect_err("explicit disposable on bubblewrap 0.9");
        assert_eq!(refused.code.as_str(), "SANDBOX_030");
        let direct = prepared.mode_choice(SandboxMode::Direct).unwrap();
        assert_eq!(direct.mode, SandboxMode::Direct);
        assert!(direct.notice.is_none());
    }

    /// Die Momentaufnahme nennt den Modus des nächsten Starts und den Grund
    /// einer Abweichung (HUM-357): `direct` ohne Hinweis, wenn es gewählt
    /// ist; ein ausdrückliches `disposable` vor einem nur lesbaren Projekt
    /// bleibt `disposable` und nennt das `SANDBOX_030`, mit dem der Start
    /// ablehnen wird.
    #[test]
    fn the_snapshot_names_the_resolved_mode_and_its_reason() {
        let home = tempfile::TempDir::new().unwrap();
        let service = service_configured(&home, "opencode", None, SandboxPorts::none(), |config| {
            config.sandbox.mode = SandboxMode::Direct;
        });
        let status = service
            .inner
            .snapshot(&v1::sandbox_request::Plan::default())
            .unwrap();
        assert_eq!(status.sandbox_mode, "direct");
        assert!(status.sandbox_mode_notice.is_none());

        let service = service_configured(&home, "opencode", None, SandboxPorts::none(), |config| {
            config.sandbox.mode = SandboxMode::Disposable;
            config.sandbox.work_mode = WorkMode::Ro;
        });
        let status = service
            .inner
            .snapshot(&v1::sandbox_request::Plan::default())
            .unwrap();
        assert_eq!(status.sandbox_mode, "disposable");
        let notice = status.sandbox_mode_notice.expect("the refusal to come");
        assert_eq!(notice.code, "SANDBOX_030");

        // Die Vorgabe: was immer das System hier kann, nie `auto`, und ein
        // `direct` nur mit Grund.
        let service = service_configured(&home, "opencode", None, SandboxPorts::none(), |_| {});
        let status = service
            .inner
            .snapshot(&v1::sandbox_request::Plan::default())
            .unwrap();
        assert!(
            matches!(status.sandbox_mode.as_str(), "direct" | "disposable"),
            "{}",
            status.sandbox_mode
        );
        if cfg!(target_os = "linux") && status.sandbox_mode == "direct" {
            assert_eq!(
                status.sandbox_mode_notice.expect("the reason").code,
                "SANDBOX_033"
            );
        }
    }

    /// Das mitgelieferte Profil `default` mit einer Sitzung, die alles
    /// trägt, was die Tabelle kennt: eine Datei des Adapters, ein gebundenes
    /// Programm des Agenten, eine Erweiterung des Nutzers je Art und, auf
    /// Wunsch, die Schicht einer Wegwerf-Sandbox (HUM-429).
    fn default_prepared(disposable: bool) -> Prepared {
        let text = include_str!("../../../../profiles/sandbox/default.toml");
        let mut profile = SandboxProfile::parse(text, Path::new("default.toml"))
            .expect("the bundled profile parses");
        profile.mounts.extra_ro.push(PathBuf::from("/opt/tools"));
        profile.mounts.extra_rw.push(PathBuf::from("/srv/data"));
        let mut prepared = preview_prepared();
        prepared.profile = profile;
        prepared.session.files = vec![humanitl_sandbox::SandboxFile {
            dst: PathBuf::from("/etc/humanitl/opencode/models.json"),
            content: b"{}".to_vec(),
            mode: 0o444,
            secret: false,
        }];
        prepared.session.agent_program = Some(humanitl_sandbox::agent::AgentProgram::new(
            PathBuf::from("/home/u/.local/bin/opencode"),
            std::ffi::OsStr::new("opencode"),
        ));
        if disposable {
            prepared.overlay_preview = Some(humanitl_sandbox::OverlayDirs {
                upper: PathBuf::from("/run/user/1000/humanitl/disposable/LAYER/upper"),
                work: PathBuf::from("/run/user/1000/humanitl/disposable/LAYER/work"),
            });
        }
        prepared
    }

    /// Ein Wert, den die Umgebungstabelle zurückhält, steht auch in der Zeile
    /// nicht, bei jedem Backend, das Werte in der Zeile trägt; ein Wert, den
    /// sie zeigt, bleibt stehen (HUM-429: die Stellen nennt die Vorschau,
    /// entschieden wird nur in [`Prepared::shows`]).
    #[test]
    fn a_withheld_value_is_withheld_in_the_line_too() {
        let mut prepared = default_prepared(false);
        prepared.profile.env.insert(
            "HTTP_PROXY".to_owned(),
            "http://user:secret@host:1".to_owned(),
        );
        prepared
            .env_origin
            .insert("HTTP_PROXY".to_owned(), v1::ValueOrigin::User);
        prepared
            .env_origin
            .insert("HOME".to_owned(), v1::ValueOrigin::Profile);
        let shown = prepared.shown();
        let line = shell_line(&shown.argv);
        assert!(!line.contains("secret"), "{line}");
        let entry = shown
            .env
            .iter()
            .find(|entry| entry.key == "HTTP_PROXY")
            .expect("the variable is in the table");
        assert!(entry.withheld && entry.value.is_empty());
        if cfg!(target_os = "linux") {
            assert!(
                line.contains(&format!("--setenv HTTP_PROXY '{WITHHELD_PLACEHOLDER}'")),
                "{line}"
            );
            assert!(line.contains("--setenv HOME /home/agent"), "{line}");
            assert_eq!(
                prepared.shown().door,
                "socket_file /run/humanitl/proxy.sock"
            );
        }
    }

    /// Die Tabelle als Text, eine Zeile je Einhängung, alle Felder.
    #[cfg(target_os = "linux")]
    fn mount_lines(mounts: &[v1::Mount]) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        for mount in mounts {
            let _ = writeln!(
                out,
                "{} {} {} src={} link={} profile={}",
                v1::MountMode::try_from(mount.mode).map_or("?", |mode| mode.as_str_name()),
                v1::ValueOrigin::try_from(mount.origin).map_or("?", |origin| origin.as_str_name()),
                mount.dst,
                mount.src,
                mount.link_target,
                mount.profile_path
            );
        }
        out
    }

    /// Die Mounttabelle des Profils `default` ist dieselbe wie vor HUM-429,
    /// als die Tabelle noch aus den Flags der bwrap-Zeile gelesen wurde: Die
    /// Erwartung ist der Stand vor dem Umbau, festgehalten in
    /// `tests/snapshots/`. Eine Zeile mehr oder weniger, ein anderes Feld,
    /// eine andere Reihenfolge färbt den Test rot.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_mount_table_of_the_default_profile_is_the_one_before_hum_429() {
        for (disposable, expected) in [
            (false, include_str!("../tests/snapshots/default.mounts.txt")),
            (
                true,
                include_str!("../tests/snapshots/default-disposable.mounts.txt"),
            ),
        ] {
            let shown = mount_lines(&default_prepared(disposable).shown().mounts);
            assert_eq!(shown, expected, "disposable: {disposable}");
        }
    }

    /// Ein Profil ohne Datei, nur für die Tabellenfunktionen.
    fn preview_prepared() -> Prepared {
        let profile = SandboxProfile::parse("version = 1\nname = \"test\"\n", Path::new("<test>"))
            .expect("the minimal profile parses");
        let session = SessionContext {
            session: SessionId::nil(),
            work_src: PathBuf::from("/home/u/proj"),
            work_mode: WorkMode::Rw,
            proxy_socket_src: PathBuf::from("/run/user/1000/humanitl/proxy/proxy.sock"),
            ca_cert_src: PathBuf::from("/home/u/.local/share/humanitl/ca/ca.crt"),
            ca_bundle_src: PathBuf::from("/home/u/.local/share/humanitl/ca/ca-bundle.crt"),
            shim_src: PathBuf::from("/usr/lib/humanitl/humanitl-shim"),
            session_env: Vec::new(),
            command: Vec::new(),
            files: Vec::new(),
            agent_depot: humanitl_sandbox::agent::depot::DepotSession::default(),
            agent_program: None,
        };
        let paths =
            humanitl_config::Paths::new(humanitl_config::Env::from_pairs([("HOME", "/home/u")]));
        Prepared {
            profile,
            session,
            backend: Backend::fallback(
                humanitl_sandbox::AUTO_BACKEND,
                paths,
                &humanitl_config::SandboxRef::default(),
            )
            .expect("this build knows auto"),
            options: LaunchOptions::default(),
            depot_scratch: Mutex::new(None),
            env_origin: BTreeMap::new(),
            warnings: Vec::new(),
            overlay_preview: None,
            wanted_mode: SandboxMode::Direct,
            refusal: None,
            fixed_terminal: None,
            plan_mode: humanitl_sandbox::ModeChoice {
                mode: SandboxMode::Direct,
                notice: None,
            },
        }
    }

    /// Der `PATH` im Befund `AGENT_005` folgt derselben Regel wie die
    /// Umgebungstabelle (HUM-137): gezeigt, wenn das mitgelieferte Profil ihn
    /// setzt, zurückgehalten, wenn ein Mensch ihn geschrieben hat, und der
    /// Rückfall der C-Bibliothek, wenn niemand ihn setzt.
    #[test]
    fn the_sandbox_path_in_a_finding_obeys_the_table() {
        let mut prepared = preview_prepared();
        assert!(
            sandbox_path_of(&prepared).starts_with(humanitl_sandbox::agent::DEFAULT_SANDBOX_PATH),
            "{}",
            sandbox_path_of(&prepared)
        );

        prepared
            .profile
            .env
            .insert("PATH".to_owned(), "/opt/agent/bin:/usr/bin".to_owned());
        prepared
            .env_origin
            .insert("PATH".to_owned(), v1::ValueOrigin::Profile);
        assert_eq!(sandbox_path_of(&prepared), "/opt/agent/bin:/usr/bin");

        prepared
            .env_origin
            .insert("PATH".to_owned(), v1::ValueOrigin::User);
        let withheld = sandbox_path_of(&prepared);
        assert!(withheld.starts_with(WITHHELD_PLACEHOLDER), "{withheld}");
        assert!(!withheld.contains("/opt/agent/bin"), "{withheld}");
    }

    /// Unter bwrap sind Projekt und Proxy-Socket Einhängungen der Sitzung;
    /// unter Seatbelt prüft das `the_snapshot_shows_seatbelt_and_never_a_linux_line`.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_work_mount_and_the_proxy_socket_come_from_the_session() {
        let mounts = default_prepared(false).shown().mounts;
        let origin = |dst: &str| {
            mounts
                .iter()
                .find(|mount| mount.dst == dst)
                .map(|mount| mount.origin)
                .expect("the mount is in the table")
        };
        assert_eq!(origin("/usr"), v1::ValueOrigin::Profile as i32);
        assert_eq!(origin("/work"), v1::ValueOrigin::Session as i32);
        assert_eq!(
            origin("/run/humanitl/proxy.sock"),
            v1::ValueOrigin::Session as i32
        );
    }

    /// Unter macOS zeigt der Schnappschuss, was läuft: `sandbox-exec`, das
    /// Profil und die echten Pfade, keine Linux-Zeile (HUM-376).
    #[cfg(target_os = "macos")]
    #[test]
    fn the_snapshot_shows_seatbelt_and_never_a_linux_line() {
        let mut prepared = preview_prepared();
        for key in humanitl_sandbox::RESERVED_ENV {
            prepared
                .env_origin
                .insert((*key).to_owned(), v1::ValueOrigin::Session);
        }
        let shown = prepared.shown();
        let line = shell_line(&shown.argv);
        assert!(line.starts_with("/usr/bin/sandbox-exec -f "), "{line}");
        assert!(!line.contains("--unshare"), "{line}");
        assert!(shown.policy_text.contains("(deny default)"));

        let work = shown
            .mounts
            .iter()
            .find(|mount| mount.profile_path == "/work")
            .expect("the project is a row");
        // Aufgelöst: Unter macOS liegt `/home` hinter einem Verweis.
        assert!(work.dst.ends_with("/home/u/proj"), "{}", work.dst);
        assert_eq!(work.src, work.dst);
        assert_eq!(work.mode, v1::MountMode::Rw as i32);
        assert_eq!(work.origin, v1::ValueOrigin::Session as i32);
        let users = shown
            .mounts
            .iter()
            .find(|mount| mount.dst == "/Users")
            .expect("the private trees are rows");
        assert_eq!(users.mode, v1::MountMode::Denied as i32);

        let env = |key: &str| shown.env.iter().find(|entry| entry.key == key);
        let tmpdir = env("TMPDIR").expect("the backend sets TMPDIR");
        assert!(!tmpdir.withheld);
        assert!(tmpdir.value.ends_with("/tmp/"), "{}", tmpdir.value);
        assert_eq!(tmpdir.origin, v1::ValueOrigin::Session as i32);

        // Platzhalter sind keine Geheimnisse: Der Bildschirm nennt sie.
        for (key, placeholder) in [
            (humanitl_sandbox::agent::ENV_AGENT_PORT, "AGENT_PORT"),
            (humanitl_sandbox::ENV_REPORT_FD, "REPORT_FD"),
        ] {
            let entry = env(key).expect("the backend sets it");
            assert!(!entry.withheld, "{key}");
            assert_eq!(entry.value, placeholder);
        }
    }

    /// Ein Ergebnis der Isolationsprüfung, wie es vom Backend käme.
    fn result(check: IsolationCheck, passed: bool) -> CheckResult {
        CheckResult {
            check,
            passed,
            evidence: format!("{} evidence", check.as_str()),
            diagnostic: (!passed).then(|| {
                Diagnostic::builder(code_of(check), Severity::Blocking)
                    .why(format!("{} failed", check.as_str()))
                    .build()
            }),
        }
    }

    /// Alle drei Garantien belegt: der Start darf weitergehen.
    #[test]
    fn three_green_checks_let_the_start_through() {
        let green: Vec<CheckResult> = IsolationCheck::ALL
            .iter()
            .map(|&check| result(check, true))
            .collect();
        assert!(first_failure(&green).is_none());
    }

    /// **Kein Ergebnis ist nicht dasselbe wie ein gutes Ergebnis.**
    ///
    /// Die Mutationsprobe dazu: Wer `first_failure` so schriebe, dass es über
    /// eine leere Liste iteriert und `None` findet, liefe hier auf. Eine
    /// Sandbox ohne Bericht startete dann mit drei unbelegten Garantien.
    #[test]
    fn a_report_that_never_arrived_is_never_a_pass() {
        let diagnostic = first_failure(&[]).expect("no measurement is not a pass");
        assert_eq!(diagnostic.code, codes::SANDBOX_013);
        assert_eq!(diagnostic.severity, Severity::Blocking);
        assert!(!diagnostic.why.is_empty(), "a finding without a why");
    }

    /// Zwei grüne Ergebnisse sind kein Durchlauf.
    ///
    /// Der Start prüft drei Garantien, nicht „so viele, wie ankamen". Ein
    /// abgerissener Strom oder ein Backend, das eine Zeile verschluckt, darf
    /// nicht als bestandener Start enden — gezählt wird gegen
    /// [`IsolationCheck::ALL`], nie gegen die Länge der Liste.
    #[test]
    fn two_green_results_out_of_three_are_not_a_pass() {
        for missing in IsolationCheck::ALL {
            let results: Vec<CheckResult> = IsolationCheck::ALL
                .iter()
                .filter(|check| *check != &missing)
                .map(|&check| result(check, true))
                .collect();
            assert_eq!(results.len(), 2);
            let diagnostic = first_failure(&results)
                .unwrap_or_else(|| panic!("{} was never measured", missing.as_str()));
            assert_eq!(diagnostic.code, codes::SANDBOX_013);
            assert!(
                diagnostic.why.contains(missing.as_str()),
                "the finding names the guarantee nobody measured: {}",
                diagnostic.why
            );
        }
    }

    /// Der erste rote Befund ist der, der den Start beendet, und er trägt den
    /// Code seiner Garantie.
    #[test]
    fn the_first_red_check_is_the_reason_the_start_ends() {
        let results = vec![
            result(IsolationCheck::NoNetworkInterface, true),
            result(IsolationCheck::SingleSocket, false),
            result(IsolationCheck::SeccompActive, false),
        ];
        let diagnostic = first_failure(&results).expect("a red check stops the start");
        assert_eq!(diagnostic.code, codes::SANDBOX_015);
    }

    /// Die zweite Mutationsprobe: Rot bleibt rot, auch ohne Befund daneben.
    ///
    /// Wer `passed` gegen `diagnostic.is_some()` tauschte — naheliegend, weil
    /// [`SandboxBackend::isolation_check`] zu jedem roten Ergebnis einen Befund
    /// legt —, ließe ein Backend, das keinen mitschickt, mit einer roten
    /// Garantie durchstarten.
    #[test]
    fn a_red_check_without_a_diagnostic_still_stops_the_start() {
        let results = vec![
            result(IsolationCheck::NoNetworkInterface, true),
            result(IsolationCheck::SingleSocket, true),
            CheckResult {
                check: IsolationCheck::SeccompActive,
                passed: false,
                evidence: "seccomp_applied FAIL: Seccomp:0".to_owned(),
                diagnostic: None,
            },
        ];
        let diagnostic = first_failure(&results).expect("passed decides, not the diagnostic");
        assert_eq!(diagnostic.code, codes::SANDBOX_016);
        assert_eq!(diagnostic.severity, Severity::Blocking);
    }

    /// Jede Garantie hat ihren eigenen Code; zwei Garantien teilen sich keinen.
    #[test]
    fn every_guarantee_has_its_own_code() {
        let codes: Vec<&str> = IsolationCheck::ALL
            .iter()
            .map(|&check| code_of(check).as_str())
            .collect();
        assert_eq!(codes, vec!["SANDBOX_014", "SANDBOX_015", "SANDBOX_016"]);
    }

    /// Jeder Ausgang eines Abschieds bekommt genau den Befund, der zu ihm
    /// gehört (`SANDBOX_029`, HUM-142).
    ///
    /// Geprüft wird die Verzweigung und nicht das Beenden: Ob aus einem
    /// Ausgang ein Befund wird, welche Stufe er trägt und was er behauptet,
    /// hängt an [`farewell_finding`] allein. Ein `SIGTERM`, das reichte, ist
    /// kein Befund; ein `SIGKILL`, das wirkte, ist eine Warnung; und ein
    /// ausbleibender Exit-Status ist nur dann blockierend, wenn der Prozess
    /// wirklich noch da ist.
    /// HUM-433: Die Warnung der Engine zu einem Container, der seine
    /// Sitzung überlebt haben könnte, erreicht den Ereignisstrom, nach dem
    /// Befund zum Beenden selbst.
    #[test]
    fn a_teardown_warning_of_the_engine_reaches_the_event_stream() {
        use humanitl_core::Severity;
        use humanitl_core::diagnostics::codes::{SANDBOX_029, SANDBOX_041};

        let finding = Diagnostic::builder(SANDBOX_029, Severity::Warning)
            .why("SIGKILL was needed")
            .build();
        let warning = Diagnostic::builder(SANDBOX_041, Severity::Warning)
            .why("the container humanitl-x may still be there")
            .build();
        let farewell = Farewell {
            finding: Some(finding),
            teardown: vec![warning],
        };
        let codes: Vec<String> = farewell
            .events()
            .into_iter()
            .map(|event| match event.event {
                Some(v1::sandbox_event::Event::Diagnostic(diagnostic)) => diagnostic.code,
                other => panic!("not a diagnostic: {other:?}"),
            })
            .collect();
        assert_eq!(codes, ["SANDBOX_029", "SANDBOX_041"]);
        assert!(Farewell::default().events().is_empty());
    }

    /// Nach einer roten Prüfung gilt eine Sandbox nur mit Beleg als beendet:
    /// mit Exit-Status, oder ohne ihn, wenn `/proc` den Prozess nicht mehr
    /// kennt. Sonst bleibt der Griff stehen, und `SANDBOX_029` ist
    /// blockierend, auch wenn sich der Zustand nicht lesen ließ.
    #[test]
    fn a_kill_after_a_failed_check_counts_only_when_its_end_is_proven() {
        let sandbox = SandboxId::nil();
        for ended in [
            Termination::AlreadyEnded,
            Termination::Term,
            Termination::Kill,
        ] {
            assert_eq!(
                kill_verdict(sandbox, 7, ended, 5, None),
                (true, None),
                "{ended:?} has an exit status"
            );
        }

        let (confirmed, finding) = kill_verdict(sandbox, 7, Termination::Stuck, 5_004, Some(true));
        assert!(!confirmed, "a process that is still there is not stopped");
        let finding = finding.expect("a survivor is a finding");
        assert_eq!(finding.code.as_str(), "SANDBOX_029");
        assert_eq!(finding.severity, Severity::Blocking);

        let (confirmed, finding) = kill_verdict(sandbox, 7, Termination::Stuck, 5_004, None);
        assert!(!confirmed, "an unreadable state is no proof of an end");
        assert_eq!(
            finding.map(|finding| finding.severity),
            Some(Severity::Blocking),
            "and it blocks, unlike after an ordinary stop"
        );

        let (confirmed, finding) = kill_verdict(sandbox, 7, Termination::Stuck, 5_004, Some(false));
        assert!(confirmed, "gone from /proc; only the status is missing");
        assert_eq!(
            finding.map(|finding| finding.severity),
            Some(Severity::Warning)
        );

        let unknown = end_not_confirmed(sandbox, 7);
        assert_eq!(unknown.code.as_str(), "SANDBOX_029");
        assert_eq!(unknown.severity, Severity::Blocking);
    }

    #[test]
    fn every_way_out_of_a_farewell_has_its_own_finding() {
        let sandbox = SandboxId::nil();

        assert!(
            farewell_finding(sandbox, 7, Termination::Term, 12, None).is_none(),
            "SIGTERM was enough; there is nothing to report"
        );
        assert!(
            farewell_finding(sandbox, 7, Termination::AlreadyEnded, 0, None).is_none(),
            "nothing was running; there is nothing to report"
        );

        let killed = farewell_finding(sandbox, 7, Termination::Kill, 5_012, None)
            .expect("an agent that had to be killed is a finding");
        assert_eq!(killed.code.as_str(), "SANDBOX_029");
        assert_eq!(killed.severity, Severity::Warning);
        assert!(killed.why.contains("pid 7"), "{}", killed.why);
        assert!(
            killed.why.contains("5012 ms in total"),
            "the finding names the measured time: {}",
            killed.why
        );
        assert!(killed.fix.is_none(), "a killed process needs no command");

        let survived = farewell_finding(sandbox, 7, Termination::Stuck, 10_004, Some(true))
            .expect("a process that outlived SIGKILL is a finding");
        assert_eq!(survived.severity, Severity::Blocking, "{}", survived.why);
        assert!(
            survived.why.contains("no exit status") && survived.why.contains("still there"),
            "the finding says what was measured and what follows from it: {}",
            survived.why
        );
        assert!(
            matches!(
                survived.fix.as_ref(),
                Some(FixAction::CopyCommand(command)) if command == "ps -o stat= -p 7"
            ),
            "the fix asks after the state of the process, it does not repeat the kill: {:?}",
            survived.fix
        );

        // Derselbe Ausgang, aber der Prozess ist weg: Dann ist nur der Status
        // ausgeblieben, und das ist keine blockierende Aussage über einen
        // Prozess, der stehen geblieben wäre.
        let only_the_status = farewell_finding(sandbox, 7, Termination::Stuck, 10_004, Some(false))
            .expect("a missing exit status is still worth saying");
        assert_eq!(
            only_the_status.severity,
            Severity::Warning,
            "{}",
            only_the_status.why
        );
        assert!(
            only_the_status.why.contains("it is gone"),
            "{}",
            only_the_status.why
        );
        assert!(
            !only_the_status.why.contains("still there"),
            "nothing claims a process that is not there: {}",
            only_the_status.why
        );
        assert!(only_the_status.fix.is_none());

        // Und ohne Auskunft aus `/proc` wird weder das eine noch das andere
        // behauptet.
        let unknown = farewell_finding(sandbox, 7, Termination::Stuck, 10_004, None)
            .expect("a missing exit status is still worth saying");
        assert_eq!(unknown.severity, Severity::Warning);
        assert!(unknown.why.contains("could not be read"), "{}", unknown.why);
    }

    /// Ein Protokoll, das sich nach dem Lauf lesen lässt.
    #[derive(Clone, Default)]
    struct Collected(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Collected {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Collected {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    /// Die Zeile, die `run` schreibt, als JSON.
    fn logged_json(run: impl FnOnce()) -> serde_json::Value {
        let sink = Collected::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(sink.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, run);
        let written = lock(&sink.0).clone();
        let line = String::from_utf8(written).expect("the log is text");
        serde_json::from_str(line.trim()).unwrap_or_else(|error| {
            panic!("the daemon writes one JSON line per event ({error}): {line}")
        })
    }

    /// Die gemessene Zeit steht als **Zahl** im Protokoll (HUM-142).
    ///
    /// `tracing` kennt keinen `u128`: Wer die Millisekunden so übergibt,
    /// bekommt sie als Zeichenkette ins JSON, während jeder Nachbar eine Zahl
    /// ist — `"took_ms":"0"` neben `"pid":4711`. Wer das Protokoll auswertet,
    /// müsste dann genau dieses eine Feld anders lesen als alle anderen.
    /// Geprüft wird deshalb die erzeugte Zeile und nicht der Typ im Quelltext.
    #[test]
    fn the_measured_time_is_a_number_in_the_log() {
        let ended = logged_json(|| {
            log_farewell(SandboxId::nil(), 4_711, Termination::Kill, 5_012, None);
        });
        let fields = &ended["fields"];
        assert_eq!(fields["message"], "sandbox ended", "{ended}");
        assert!(
            fields["took_ms"].is_u64(),
            "took_ms is a number, like its neighbours: {ended}"
        );
        assert_eq!(fields["took_ms"].as_u64(), Some(5_012), "{ended}");
        assert!(fields["pid"].is_u64(), "{ended}");
        assert_eq!(fields["outcome"], "sigkill", "{ended}");

        // Und der andere Zweig behauptet kein Ende, sondern nennt den
        // fehlenden Status.
        let stuck = logged_json(|| {
            log_farewell(
                SandboxId::nil(),
                4_711,
                Termination::Stuck,
                10_004,
                Some(true),
            );
        });
        assert_eq!(
            stuck["fields"]["message"], "sandbox without an exit status after SIGKILL",
            "{stuck}"
        );
        assert_eq!(stuck["level"], "WARN", "{stuck}");
        assert!(stuck["fields"]["took_ms"].is_u64(), "{stuck}");
    }

    /// Ein Faden, der abgestürzt ist, wird zu einem Befund und nicht zu
    /// Schweigen (HUM-142).
    ///
    /// `Inner::stop` schickt ihn seit diesem Issue in den Ereignisstrom, wie
    /// es `start` und `report_exit` längst tun. Geprüft wird hier die Quelle
    /// des Befunds an einem echten `JoinError`; dass der Zweig in `stop` ihn
    /// sendet, steht als Form neben den beiden anderen Stellen.
    #[tokio::test]
    async fn a_thread_that_died_becomes_a_finding() {
        let error = tokio::task::spawn_blocking(|| panic!("simulated panic"))
            .await
            .expect_err("the task panicked");
        assert!(error.is_panic(), "a panic, not a cancellation");

        let finding = joined_failed(&error);

        assert_eq!(finding.code.as_str(), "SANDBOX_012");
        assert_eq!(finding.severity, Severity::Blocking);
        assert!(
            finding.why.contains("thread preparing the sandbox failed"),
            "the finding says which thread and that it failed: {}",
            finding.why
        );
    }

    /// GitHub #203, review: a person's start pre-empts an automatic update
    /// that holds the start slot. The run is told it gave way (`deferred`),
    /// the start waits until the run released its claim, and then gets the
    /// claim; a manual run (no registration) is never broken off and the
    /// start keeps its `CLI_005`. Mutation proof: without the pre-emption in
    /// `start`, i.e. `preempt_automatic` answering `None`, this turns red.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_preempts_an_automatic_update_but_not_a_manual_one() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let home = tempfile::tempdir().unwrap();
        let service = service_for(&home, "opencode");

        // A manual run holds the slot: nothing is broken off.
        let manual = service.inner.claim_start().expect("the claim is free");
        assert!(service.inner.preempt_automatic().await.is_none());
        drop(manual);

        // A slow automatic run holds it: it gives way.
        let deferred = Arc::new(AtomicBool::new(false));
        let claim = service.inner.claim_start().expect("the claim is free");
        *lock(&service.inner.automatic) = Some(maintenance::AutoUpdateRun::new(
            "claude",
            Arc::clone(&deferred),
        ));
        let inner = Arc::clone(&service.inner);
        let told = Arc::clone(&deferred);
        let run = tokio::spawn(async move {
            // The run ends only once it is told, as a stopped sandbox does;
            // bounded, so a broken pre-emption cannot hang the test.
            for _ in 0..200 {
                if told.load(Ordering::SeqCst) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            lock(&inner.automatic).take();
            drop(claim);
        });
        let started = service.inner.preempt_automatic().await;
        assert!(started.is_some(), "the start gets the slot");
        assert!(
            deferred.load(Ordering::SeqCst),
            "the run was told to give way"
        );
        run.await.unwrap();
        drop(started);

        // The same through `Start`: no `CLI_005` while an automatic run
        // holds the slot; what follows the claim is no business of this
        // test (no backend here).
        let deferred = Arc::new(AtomicBool::new(false));
        let claim = service.inner.claim_start().expect("the claim is free");
        *lock(&service.inner.automatic) = Some(maintenance::AutoUpdateRun::new(
            "claude",
            Arc::clone(&deferred),
        ));
        let inner = Arc::clone(&service.inner);
        let told = Arc::clone(&deferred);
        let run = tokio::spawn(async move {
            for _ in 0..200 {
                if told.load(Ordering::SeqCst) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            lock(&inner.automatic).take();
            drop(claim);
        });
        let work = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::channel(EVENT_BUFFER);
        let starting = tokio::spawn(Arc::clone(&service.inner).start(
            v1::sandbox_request::Start {
                work_dir: work.path().display().to_string(),
                ..v1::sandbox_request::Start::default()
            },
            tx,
        ));
        let first = tokio::time::timeout(std::time::Duration::from_secs(20), rx.recv())
            .await
            .expect("the start answers");
        let refused = matches!(
            first.and_then(|event| event.event),
            Some(v1::sandbox_event::Event::Diagnostic(found)) if found.code == "CLI_005"
        );
        assert!(!refused, "the start was refused beside an automatic update");
        assert!(deferred.load(Ordering::SeqCst));
        run.await.unwrap();
        drop(rx);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(20), starting).await;
    }

    /// Ein Daemon, dessen Programm ersetzt wurde, geht nur ohne Sitzung
    /// (HUM-284).
    ///
    /// Solange ein Start seinen Anspruch hält, bleibt er und startet weiter;
    /// ist der Anspruch frei, steht der Riegel, und kein späterer Start bekommt
    /// noch einen.
    #[test]
    fn a_replaced_daemon_retires_only_without_a_session() {
        let home = tempfile::tempdir().unwrap();
        let service = service_for(&home, "opencode");

        let claim = service.inner.claim_start().expect("the claim is free");
        assert!(
            !service.retire_if_idle(),
            "a start that holds its claim keeps the daemon"
        );
        assert!(!service.is_leaving(), "and nothing is barred");
        drop(claim);

        assert!(service.retire_if_idle(), "without a session it retires");
        assert!(service.is_leaving());
        assert!(
            service.inner.claim_start().is_none(),
            "after retiring no start gets a claim any more"
        );
        assert!(service.retire_if_idle(), "asking twice changes nothing");
    }

    /// Die Zustände aller Momentaufnahmen einer Antwort auf `Status`.
    async fn status_states(service: &SandboxService) -> Vec<v1::SandboxState> {
        use tokio_stream::StreamExt as _;

        let events: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest {
                op: Some(v1::sandbox_request::Op::Status(())),
            })
            .collect()
            .await;
        events
            .iter()
            .filter_map(|event| match &event.event {
                Some(v1::sandbox_event::Event::Status(status)) => {
                    v1::SandboxState::try_from(status.state).ok()
                }
                _ => None,
            })
            .collect()
    }

    /// `Status.llm` aus der Antwort auf `Status`, wie sie jeder andere Client
    /// liest.
    async fn status_llm(service: &SandboxService) -> Option<v1::Diagnostic> {
        use tokio_stream::StreamExt as _;

        let events: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest {
                op: Some(v1::sandbox_request::Op::Status(())),
            })
            .collect()
            .await;
        let mut last = None;
        for event in events {
            if let Some(v1::sandbox_event::Event::Status(status)) = event.event {
                last = Some(status.llm);
            }
        }
        last.expect("the answer carries a snapshot")
    }

    /// Die nächste Momentaufnahme im Strom des Starts.
    async fn next_status(rx: &mut mpsc::Receiver<v1::SandboxEvent>) -> v1::sandbox_event::Status {
        loop {
            let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("a snapshot within ten seconds")
                .expect("the stream is open");
            if let Some(v1::sandbox_event::Event::Status(status)) = event.event {
                return status;
            }
        }
    }

    /// HUM-251: Scheitert die Durchreiche an der Verbindung, steht `LLM_001`
    /// mit `ChangeSetting` auf `llm.endpoint` am Status, im Strom des Starts
    /// wie in der Momentaufnahme jedes anderen Clients; die nächste Antwort
    /// einer Durchreiche nimmt ihn weg.
    ///
    /// Die Ereignisse gehen durch eine echte Warteschlange und in der Form,
    /// in der der Proxy sie für eine Durchreiche veröffentlicht
    /// (`Decided` mit `DecisionSource::Passthrough`, danach `Failed`
    /// beziehungsweise `ResponseHeaders`), und der Zuhörer ist derselbe, den
    /// `start` vor dem Agenten anmeldet und `attend` laufen lässt.
    ///
    /// Die erste Anfrage scheitert, **bevor** der Zuhörer liest: So sieht es
    /// aus, wenn ein Agent sofort ein totes Modell fragt, während der Dienst
    /// noch die Garantien prüft. Ein Zuhörer, der sich erst beim Lesen
    /// anmeldete, verpasste sie.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_passthrough_sets_llm_001_on_the_status_and_an_answer_removes_it() {
        let home = tempfile::tempdir().unwrap();
        let notices = HeldNotices::detached();
        let service = service_with(
            &home,
            "opencode",
            None,
            SandboxPorts::none().with_notices(notices.clone()),
        );
        assert_eq!(status_llm(&service).await, None, "nothing failed yet");

        let (tx, mut rx) = mpsc::channel(16);
        let plan = v1::sandbox_request::Plan::default();
        let mut watch = service.inner.listen_llm().expect("a queue to listen to");

        let first = humanitl_core::FlowId::new();
        unreachable_passthrough(&notices, first);
        watch.run(&plan, &tx);
        let pushed = next_status(&mut rx).await;
        let llm = pushed.llm.expect("LLM_001 travels in the snapshot");
        assert_eq!(llm.code, "LLM_001");
        let endpoint = service
            .inner
            .config()
            .llm
            .endpoint
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        // Die geltende Adresse als Wert; ohne sie das Feld (HUM-507), nie
        // ein `ChangeSetting` mit leerem Wert.
        let expected = if endpoint.is_empty() {
            v1::fix_action::Action::EditSetting(v1::fix_action::EditSetting {
                key: "llm.endpoint".to_owned(),
            })
        } else {
            v1::fix_action::Action::ChangeSetting(v1::fix_action::ChangeSetting {
                key: "llm.endpoint".to_owned(),
                value: endpoint,
            })
        };
        assert_eq!(llm.fix.and_then(|fix| fix.action), Some(expected));
        assert_eq!(
            status_llm(&service).await.map(|llm| llm.code),
            Some("LLM_001".to_owned()),
            "every other client reads it from the snapshot"
        );

        let second = humanitl_core::FlowId::new();
        notices.publish(passthrough(second));
        notices.publish(FlowEvent::ResponseHeaders {
            flow_id: second,
            at: SystemTime::now(),
            status: 200,
        });
        let pushed = next_status(&mut rx).await;
        assert_eq!(pushed.llm, None, "an answer takes it away");
        assert_eq!(status_llm(&service).await, None);
        watch.finish(&plan, &tx).await;
    }

    /// Eine Freigabe der Durchreiche, wie der Proxy sie veröffentlicht.
    fn passthrough(flow_id: humanitl_core::FlowId) -> FlowEvent {
        FlowEvent::Decided {
            flow_id,
            at: SystemTime::now(),
            decision: humanitl_core::Decision::Allow,
            source: humanitl_core::DecisionSource::Passthrough,
            findings: humanitl_core::DecidedFindings::default(),
        }
    }

    /// Eine Durchreiche, an der niemand die Verbindung annahm.
    fn unreachable_passthrough(notices: &HeldNotices, flow_id: humanitl_core::FlowId) {
        notices.publish(passthrough(flow_id));
        notices.publish(FlowEvent::Failed {
            flow_id,
            at: SystemTime::now(),
            error: humanitl_core::UpstreamError::Connect,
        });
    }

    /// HUM-251: Endet der Agent, solange `LLM_001` steht, geht noch eine
    /// Momentaufnahme ohne ihn in den Strom des Starts; sonst bliebe die
    /// Zeile „LLM“ nach dem Ende rot. Auch jede spätere Momentaufnahme liest
    /// den geleerten Stand.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_end_of_the_agent_sends_a_snapshot_without_llm_001() {
        let home = tempfile::tempdir().unwrap();
        let notices = HeldNotices::detached();
        let service = service_with(
            &home,
            "opencode",
            None,
            SandboxPorts::none().with_notices(notices.clone()),
        );
        let (tx, mut rx) = mpsc::channel(16);
        let plan = v1::sandbox_request::Plan::default();
        let mut watch = service.inner.listen_llm().expect("a queue to listen to");
        watch.run(&plan, &tx);
        unreachable_passthrough(&notices, humanitl_core::FlowId::new());
        assert!(
            next_status(&mut rx).await.llm.is_some(),
            "the finding stands"
        );

        watch.finish(&plan, &tx).await;
        let pushed = tokio::time::timeout(Duration::from_secs(1), next_status(&mut rx))
            .await
            .expect("a snapshot after the end");
        assert_eq!(pushed.llm, None, "the end clears the line");
        assert_eq!(status_llm(&service).await, None);

        // Ohne Befund schuldet das Ende niemandem eine Momentaufnahme.
        let mut quiet = service.inner.listen_llm().expect("a queue to listen to");
        quiet.run(&plan, &tx);
        quiet.finish(&plan, &tx).await;
        assert!(rx.try_recv().is_err(), "nothing to say, nothing sent");
    }

    /// HUM-251: Fällt der Zuhörer ohne `finish` weg (ein früher Ausstieg,
    /// eine abgebrochene Aufgabe), bricht er seine Aufgabe ab und leert den
    /// Stand; ein Ereignis danach setzt nichts mehr.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_watch_stops_listening_and_clears_the_finding() {
        let home = tempfile::tempdir().unwrap();
        let notices = HeldNotices::detached();
        let service = service_with(
            &home,
            "opencode",
            None,
            SandboxPorts::none().with_notices(notices.clone()),
        );
        let (tx, mut rx) = mpsc::channel(16);
        let plan = v1::sandbox_request::Plan::default();
        let mut watch = service.inner.listen_llm().expect("a queue to listen to");
        watch.run(&plan, &tx);
        unreachable_passthrough(&notices, humanitl_core::FlowId::new());
        assert!(next_status(&mut rx).await.llm.is_some());

        drop(watch);
        assert_eq!(
            service.inner.llm_reach.current(),
            None,
            "dropping clears it"
        );
        // Die abgebrochene Aufgabe lässt ihren Sender los, sobald der
        // Abbruch greift; danach erreicht kein Ereignis mehr den Stand.
        tokio::time::sleep(Duration::from_millis(100)).await;
        unreachable_passthrough(&notices, humanitl_core::FlowId::new());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            service.inner.llm_reach.current(),
            None,
            "nobody listens any more"
        );
        assert!(rx.try_recv().is_err(), "and nothing is sent");
    }

    /// Ein Start, der seinen Anspruch hält und noch kein Handle hat, ist für
    /// jeden anderen Client `starting`, nie `stopped` (HUM-284).
    ///
    /// In genau diesem Fenster fragte `postinst` vor einem Neustart; las es
    /// `stopped`, startete es den Daemon mitten in einem Start neu.
    #[tokio::test]
    async fn a_held_claim_is_starting_for_every_other_client() {
        let home = tempfile::tempdir().unwrap();
        let service = service_for(&home, "opencode");

        let claim = service.inner.claim_start().expect("the claim is free");
        let held = status_states(&service).await;
        assert!(!held.is_empty(), "the answer carries a snapshot");
        assert!(
            held.iter()
                .all(|state| *state == v1::SandboxState::Starting),
            "a claimed start is starting: {held:?}"
        );
        drop(claim);

        let free = status_states(&service).await;
        assert!(
            free.iter()
                .all(|state| *state != v1::SandboxState::Starting),
            "without the claim nothing starts: {free:?}"
        );
    }

    /// `SandboxRequest.retire_if_idle` antwortet mit genau einem `Retire`:
    /// falsch, solange ein Start seinen Anspruch hält, wahr ohne ihn, und
    /// dann endet das Warten auf [`SandboxService::retired`] (HUM-284).
    #[tokio::test]
    async fn retire_if_idle_answers_over_the_wire_and_releases_the_daemon() {
        use tokio_stream::StreamExt as _;

        async fn ask(service: &SandboxService) -> Vec<bool> {
            let events: Vec<v1::SandboxEvent> = service
                .stream(v1::SandboxRequest {
                    op: Some(v1::sandbox_request::Op::RetireIfIdle(())),
                })
                .collect()
                .await;
            events
                .iter()
                .map(|event| match &event.event {
                    Some(v1::sandbox_event::Event::Retire(retire)) => retire.retired,
                    other => panic!("only a Retire answers, not {other:?}"),
                })
                .collect()
        }

        let home = tempfile::tempdir().unwrap();
        let service = service_for(&home, "opencode");
        let claim = service.inner.claim_start().expect("the claim is free");
        assert_eq!(ask(&service).await, vec![false], "a claimed start keeps it");
        let waiting = tokio::time::timeout(Duration::from_millis(50), service.retired()).await;
        assert!(waiting.is_err(), "a busy daemon is not released");
        drop(claim);

        assert_eq!(ask(&service).await, vec![true]);
        tokio::time::timeout(Duration::from_secs(5), service.retired())
            .await
            .expect("the retired daemon is released to its farewell");
    }

    /// Ein Daemon, der sich verabschiedet, startet keine neue Sandbox mehr
    /// (HUM-142).
    ///
    /// Der Riegel schließt das Fenster zwischen dem Abschied und dem Ende des
    /// Prozesses: Ein `Start`, der dort anklopfte, bekäme keinen geordneten
    /// Abschied mehr, sondern nur noch das `SIGKILL` am Ende des Daemons.
    #[test]
    fn a_daemon_that_is_leaving_starts_no_new_sandbox() {
        let home = tempfile::tempdir().unwrap();
        let service = service_for(&home, "opencode");

        let claim = service.inner.claim_start();
        assert!(claim.is_some(), "a fresh service takes the next start");
        drop(claim);

        assert!(
            service.shutdown().is_none(),
            "nothing was running, so there is nothing to report"
        );

        assert!(
            service.inner.is_leaving(),
            "the farewell has begun and says so"
        );
        assert!(
            service.inner.claim_start().is_none(),
            "after the farewell no start gets a claim any more"
        );
        let refused = leaving_daemon();
        assert_eq!(refused.code.as_str(), "IPC_006");
        assert!(
            refused.why.contains("shutting down"),
            "the caller is told why, and it is not CLI_005: {}",
            refused.why
        );
    }

    /// Ohne laufende Sandbox ist nichts gemessen — und nichts gemessen wird
    /// nicht als Ergebnis gesendet.
    ///
    /// Drei graue `CheckResult` wären auf der Leitung nicht von drei
    /// gemessenen zu unterscheiden; die Oberfläche bekommt stattdessen den
    /// Zustand, der sagt, dass nichts läuft (CONVENTIONS 4.13).
    #[tokio::test]
    async fn isolation_check_without_a_running_sandbox_reports_no_result() {
        use tokio_stream::StreamExt as _;

        let paths =
            humanitl_config::Paths::new(humanitl_config::Env::from_pairs([("HOME", "/home/u")]));
        let service = SandboxService::new(
            crate::session::SessionResolver::for_config(paths, Config::default()),
            SessionId::nil(),
            SandboxPorts::none(),
        );
        let events: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest {
                op: Some(v1::sandbox_request::Op::IsolationCheck(())),
            })
            .collect()
            .await;
        assert!(
            !events
                .iter()
                .any(|event| matches!(event.event, Some(v1::sandbox_event::Event::Check(_)))),
            "no sandbox ran, so nothing was measured: {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|event| matches!(event.event, Some(v1::sandbox_event::Event::Status(_)))),
            "the answer says what the state is: {events:?}"
        );
    }

    /// A service over a live resolver: the configuration comes from
    /// `config.toml` in `home`, as in the daemon, and not from a hand-made
    /// [`Config`] (HUM-277).
    /// A start whose client showed the notice on cloud inference without
    /// asking (HUM-516): these tests start against endpoints outside this
    /// machine and are about something else.
    fn notice_shown(provider: &str) -> v1::sandbox_request::Start {
        v1::sandbox_request::Start {
            cloud_notice_shown: Some(v1::CloudNoticeFor {
                agent: "opencode".to_owned(),
                provider: provider.to_owned(),
            }),
            ..v1::sandbox_request::Start::default()
        }
    }

    fn live_service(
        home: &tempfile::TempDir,
        ports: SandboxPorts,
    ) -> (SandboxService, humanitl_config::Paths) {
        live_service_with(home, ports, &[])
    }

    /// [`live_service`] with these variables added to its environment, such
    /// as a `PATH` (HUM-440).
    fn live_service_with(
        home: &tempfile::TempDir,
        ports: SandboxPorts,
        extra: &[(&str, String)],
    ) -> (SandboxService, humanitl_config::Paths) {
        let config_home = home.path().join("config");
        let profile_dir = config_home.join("humanitl/profiles/sandbox");
        std::fs::create_dir_all(&profile_dir).unwrap();
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox");
        std::fs::copy(shipped.join("default.toml"), profile_dir.join("test.toml")).unwrap();
        let project = home.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let env = humanitl_config::Env::from_pairs(
            [
                ("HOME", home.path().display().to_string()),
                ("XDG_CONFIG_HOME", config_home.display().to_string()),
                (
                    "XDG_DATA_HOME",
                    home.path().join("data").display().to_string(),
                ),
                (
                    "XDG_RUNTIME_DIR",
                    home.path().join("run").display().to_string(),
                ),
            ]
            .into_iter()
            .chain(extra.iter().map(|(key, value)| (*key, value.clone()))),
        );
        let paths = humanitl_config::Paths::new(env);
        std::fs::write(
            paths.config_path(),
            format!(
                "[sandbox]\nprofile = \"test\"\nwork_dir = {:?}\n\n[agent]\nadapter = \"opencode\"\n",
                project.display().to_string()
            ),
        )
        .unwrap();
        // What the daemon read at its start: no endpoint, no key.
        let at_start = humanitl_config::resolve(
            &humanitl_config::ProfileSelection::default(),
            None,
            paths.env(),
            &[],
        )
        .unwrap();
        assert!(at_start.config.llm.endpoint.is_none());
        let service = SandboxService::new(
            crate::session::SessionResolver::new(paths.clone(), at_start),
            SessionId::new(),
            ports,
        );
        (service, paths)
    }

    /// Two saved servers in `config.toml` of a [`live_service`]; `home` is
    /// active (HUM-400).
    fn save_two_servers(paths: &humanitl_config::Paths) {
        let mut text = std::fs::read_to_string(paths.config_path()).unwrap();
        text.push_str(
            "\n[llm]\nactive = \"home\"\n\n[llm.servers.home]\nendpoint = \
             \"http://home.lan:11434\"\nmodels = [\"qwen3\"]\n\n[llm.servers.work]\nendpoint = \
             \"https://llm.work.example/v1\"\nmodels = [\"big\"]\n",
        );
        std::fs::write(paths.config_path(), text).unwrap();
    }

    /// The events of a `Plan`.
    fn plan_events_of(
        service: &SandboxService,
        plan: &v1::sandbox_request::Plan,
    ) -> Vec<v1::SandboxEvent> {
        service.inner.consistent_plan(plan, || {})
    }

    fn status_of(events: &[v1::SandboxEvent]) -> v1::sandbox_event::Status {
        events
            .iter()
            .find_map(|event| match &event.event {
                Some(v1::sandbox_event::Event::Status(status)) => Some(status.clone()),
                _ => None,
            })
            .expect("a Plan answers with a status")
    }

    /// A plan builds its whole snapshot from one resolution (HUM-400,
    /// review): the project chooses `work`, and the endpoint, the server and
    /// the `opencode.json` of the preview all name `work`, never `home`.
    ///
    /// Mutation proof: a preview from the configuration without the project
    /// (as before the review) writes `home.lan` into `opencode.json` here.
    #[test]
    fn a_plan_builds_endpoint_server_and_preview_from_one_resolution() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        save_two_servers(&paths);
        // The stored project chooses nothing; the folder of this plan
        // chooses `work`.
        let other = home.path().join("other");
        std::fs::create_dir_all(other.join(".humanitl")).unwrap();
        std::fs::write(
            other.join(".humanitl/profile.toml"),
            "[config.llm]\nserver = \"work\"\n",
        )
        .unwrap();

        let plan = v1::sandbox_request::Plan {
            work_dir: other.display().to_string(),
            ..v1::sandbox_request::Plan::default()
        };
        let status = status_of(&plan_events_of(&service, &plan));
        assert_eq!(status.llm_endpoint, "https://llm.work.example/v1");
        let server = status.llm_server.expect("the server stands");
        assert_eq!(server.name, "work");
        assert_eq!(server.source, v1::llm_server_choice::Source::Project as i32);

        let prepared = service.inner.consistent(
            &plan,
            |config, _| {
                service.inner.prepare_keyed_with(
                    config,
                    &service.inner.pending_choice(),
                    &plan,
                    &[],
                    KeyNeed::Plan,
                )
            },
            drop,
        );
        let prepared = prepared.expect("the preview is built");
        let opencode_json = prepared
            .session
            .files
            .iter()
            .find(|file| file.dst == Path::new(opencode::CONFIG_DST))
            .expect("opencode.json is there");
        let text = String::from_utf8_lossy(&opencode_json.content);
        assert!(text.contains("llm.work.example"), "{text}");
        assert!(!text.contains("home.lan"), "{text}");
    }

    /// A plan names a session profile, and the snapshot is the one a start
    /// with that profile would get, with the server the profile chooses
    /// (HUM-400, review). An unknown profile is `CONFIG_001`, as at the start.
    #[test]
    fn a_plan_takes_the_session_profile_and_its_server() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        save_two_servers(&paths);
        std::fs::write(
            paths.profiles_dir().join("team.toml"),
            "[config.llm]\nserver = \"work\"\n",
        )
        .unwrap();

        let without = status_of(&plan_events_of(
            &service,
            &v1::sandbox_request::Plan::default(),
        ));
        assert_eq!(
            without.llm_server.map(|server| server.name).as_deref(),
            Some("home"),
            "without the profile the active server"
        );

        let status = status_of(&plan_events_of(
            &service,
            &v1::sandbox_request::Plan {
                session_profile: "team".to_owned(),
                ..v1::sandbox_request::Plan::default()
            },
        ));
        let server = status.llm_server.expect("the server stands");
        assert_eq!(server.name, "work");
        assert_eq!(server.source, v1::llm_server_choice::Source::Profile as i32);
        assert_eq!(server.detail, "team");
        assert_eq!(status.llm_endpoint, "https://llm.work.example/v1");

        let events = plan_events_of(
            &service,
            &v1::sandbox_request::Plan {
                session_profile: "nope".to_owned(),
                ..v1::sandbox_request::Plan::default()
            },
        );
        assert!(
            events.iter().any(|event| matches!(
                &event.event,
                Some(v1::sandbox_event::Event::Diagnostic(found)) if found.code == "CONFIG_001"
            )),
            "{events:?}"
        );
    }

    /// The codes of the diagnostics among `events`.
    #[cfg(target_os = "linux")]
    fn codes_of(events: &[v1::SandboxEvent]) -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match &event.event {
                Some(v1::sandbox_event::Event::Diagnostic(found)) => Some(found.code.clone()),
                _ => None,
            })
            .collect()
    }

    /// A plan names the backend of the run, and snapshot and preflight are
    /// the ones of a start on that backend, as with `sandbox.backend` in
    /// `Start.cli_overrides` (HUM-440). A name the schema does not know is
    /// `CONFIG_003`, as at the start.
    ///
    /// Mutation proof: dropping `Plan.backend` from the resolution in
    /// `plan_config` answers the plan with the second backend exactly like
    /// the plan without one.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_plan_takes_the_backend_of_the_run() {
        let home = tempfile::TempDir::new().unwrap();
        // Ein leerer Suchpfad: Jede Suche sagt, was ihrem Backend fehlt.
        let bin = home.path().join("empty-bin");
        std::fs::create_dir_all(&bin).unwrap();
        let (service, _paths) = live_service_with(
            &home,
            SandboxPorts::none(),
            &[("PATH", bin.display().to_string())],
        );
        let other = humanitl_sandbox::LISTED_BACKENDS
            .iter()
            .copied()
            .find(|name| *name != humanitl_sandbox::PLATFORM_BACKEND_NAME)
            .expect("Linux lists a second backend");

        let setting = plan_events_of(&service, &v1::sandbox_request::Plan::default());
        assert_eq!(
            status_of(&setting).backend,
            humanitl_sandbox::PLATFORM_BACKEND_NAME
        );
        let setting_codes = codes_of(&setting);
        assert!(!setting_codes.is_empty(), "{setting:?}");

        let chosen = plan_events_of(
            &service,
            &v1::sandbox_request::Plan {
                backend: other.to_owned(),
                ..v1::sandbox_request::Plan::default()
            },
        );
        // Solange das zweite Backend nicht zugelassen ist, lehnt die Wahl
        // selbst ab (`SANDBOX_048`) wie beim Start; danach nennt der
        // Schnappschuss es, und seine Suche sagt, was ihm fehlt. Beides ist
        // nicht der Befund des Backends der Einstellung.
        let chosen_codes = codes_of(&chosen);
        assert!(
            status_of(&chosen).backend == other || chosen_codes.contains(&"SANDBOX_048".to_owned()),
            "{chosen:?}"
        );
        assert!(
            !setting_codes.contains(&"SANDBOX_048".to_owned()),
            "{setting:?}"
        );
        assert!(!chosen_codes.is_empty(), "{chosen:?}");
        assert_ne!(chosen_codes, setting_codes, "{chosen:?}");

        let unknown = plan_events_of(
            &service,
            &v1::sandbox_request::Plan {
                backend: "nonsense".to_owned(),
                ..v1::sandbox_request::Plan::default()
            },
        );
        assert!(
            codes_of(&unknown).contains(&"CONFIG_003".to_owned()),
            "{unknown:?}"
        );

        // Wie in `Start.cli_overrides`: kein Trimmen, ` name ` ist unbekannt.
        let padded = plan_events_of(
            &service,
            &v1::sandbox_request::Plan {
                backend: format!(" {} ", humanitl_sandbox::PLATFORM_BACKEND_NAME),
                ..v1::sandbox_request::Plan::default()
            },
        );
        assert!(
            codes_of(&padded).contains(&"CONFIG_003".to_owned()),
            "{padded:?}"
        );
    }

    /// The folder of a plan is resolved like the start's, and still checked
    /// against the configuration without the wish (HUM-400, review): a
    /// folder outside the home directory stays `SANDBOX_006`.
    ///
    /// Mutation proof: leaving the plan's folder in `sandbox.work_dir` after
    /// the resolution makes it count as the configured folder, and the plan
    /// accepts it.
    #[test]
    fn the_folder_of_a_plan_is_not_taken_for_the_configured_one() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, _paths) = live_service(&home, SandboxPorts::none());
        let (_outside, _canonical, plan) = outside_dir();
        let events = plan_events_of(&service, &plan);
        assert!(
            events.iter().any(|event| matches!(
                &event.event,
                Some(v1::sandbox_event::Event::Diagnostic(found)) if found.code == "SANDBOX_006"
            )),
            "{events:?}"
        );
    }

    /// A session profile that sets `sandbox.work_dir` moves the folder of
    /// the plan, as it moves the start's (HUM-400, review round 2).
    ///
    /// Mutation proof: resetting the folder after every resolution, not only
    /// after one the plan injected, previews the stored folder here.
    #[test]
    fn a_session_profile_folder_reaches_the_plan() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let elsewhere = home.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let elsewhere = elsewhere.canonicalize().unwrap();
        std::fs::write(
            paths.profiles_dir().join("team.toml"),
            format!(
                "[config.sandbox]\nwork_dir = {:?}\n",
                elsewhere.display().to_string()
            ),
        )
        .unwrap();
        let status = status_of(&plan_events_of(
            &service,
            &v1::sandbox_request::Plan {
                session_profile: "team".to_owned(),
                ..v1::sandbox_request::Plan::default()
            },
        ));
        assert_eq!(status.work_dir, elsewhere.display().to_string());
    }

    /// The `llm_endpoint` of the snapshot a `Plan` returns.
    async fn planned_endpoint(service: &SandboxService) -> String {
        use tokio_stream::StreamExt as _;

        let events: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest {
                op: Some(v1::sandbox_request::Op::Plan(
                    v1::sandbox_request::Plan::default(),
                )),
            })
            .collect()
            .await;
        events
            .into_iter()
            .find_map(|event| match event.event {
                Some(v1::sandbox_event::Event::Status(status)) => Some(status.llm_endpoint),
                _ => None,
            })
            .expect("a Plan answers with a status")
    }

    /// The owner's report of 2026-10-22 (HUM-277): endpoint and key saved
    /// through `SetConfig` and `LlmKey` reach the next `Plan` and the next
    /// start of the running daemon, without a restart. The start hands the
    /// new key to the sandbox file and expects its mask at the new endpoint.
    #[tokio::test]
    async fn saved_settings_reach_the_next_plan_and_start_without_a_restart() {
        const KEY: &str = "sk-saved-later-0123456789abcdef";
        let home = tempfile::TempDir::new().unwrap();
        let recorder = Recorder::open(
            &home.path().join("data/humanitl.db"),
            &home.path().join("data/blobs"),
            humanitl_recorder::RecorderSettings::default(),
        )
        .unwrap();
        let keys_for = |paths: &humanitl_config::Paths| {
            KeyStore::for_paths(paths).with_secret_tool(Some(fake_secret_tool(home.path())))
        };
        let probe_paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            home.path().join("data").display().to_string(),
        )]));
        let (service, paths) = live_service(
            &home,
            SandboxPorts::none()
                .with_keys(keys_for(&probe_paths))
                .with_recorder(recorder.clone()),
        );
        assert_eq!(planned_endpoint(&service).await, "", "nothing is set yet");

        // The settings form: endpoint through `SetConfig`, key through `LlmKey`.
        crate::config_rpc::set(&paths, "llm.endpoint", "https://llm.example.net/api/v1/")
            .expect("SetConfig writes");
        crate::llm_key::answer(
            &paths,
            &keys_for(&probe_paths),
            v1::LlmKeyRequest {
                op: Some(v1::llm_key_request::Op::Set(v1::llm_key_request::Set {
                    key: KEY.to_owned(),
                })),
                ..v1::LlmKeyRequest::default()
            },
        )
        .expect("LlmKey stores");

        assert_eq!(
            planned_endpoint(&service).await,
            "https://llm.example.net/api/v1/",
            "the next Plan names the saved endpoint"
        );

        // The next start: its resolution sets the slot the sandbox is built from.
        service
            .inner
            .apply_session(
                &notice_shown("llm.example.net"),
                Some(home.path().join("project")),
            )
            .expect("the session resolves");
        let prepared = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("the session is prepared");
        let secret = prepared
            .session
            .files
            .iter()
            .find(|file| file.secret)
            .expect("the key file");
        assert_eq!(
            secret.content,
            KEY.as_bytes(),
            "the new key reaches the agent"
        );
        let hash = humanitl_core::http::sha256(KEY.as_bytes());
        assert!(
            recorder.masks().expected_at(&hash, "llm.example.net:443"),
            "the new key is masked at the new endpoint"
        );
    }

    /// `humanitl run --llm https://api.openai.com/v1` with a local saved
    /// endpoint (HUM-516, review): the start is decided from its fully
    /// resolved configuration, `cli_overrides` included. The check before the
    /// start names the provider, and the start itself refuses without an
    /// answer of the client and passes with one.
    #[tokio::test]
    async fn a_cloud_endpoint_from_the_command_line_meets_the_gate() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        crate::config_rpc::set(&paths, "llm.endpoint", "http://192.168.1.20:11434/")
            .expect("SetConfig writes");
        let start = v1::sandbox_request::Start {
            cli_overrides: vec![v1::sandbox_request::CliOverride {
                path: "llm.endpoint".to_owned(),
                value: "https://api.openai.com/v1".to_owned(),
            }],
            ..v1::sandbox_request::Start::default()
        };
        let checked = service
            .inner
            .check_cloud_inference(&start, None)
            .expect("the start resolves")
            .expect("the override leads outside");
        assert_eq!(checked.provider, "api.openai.com");
        assert!(!checked.acknowledged);
        assert!(
            service
                .inner
                .check_cloud_inference(&v1::sandbox_request::Start::default(), None)
                .expect("resolves")
                .is_none(),
            "the saved endpoint alone stays local"
        );

        let refused = service
            .inner
            .apply_session(&start, Some(home.path().join("project")))
            .expect_err("nobody answered the notice");
        assert_eq!(refused.code, humanitl_core::diagnostics::codes::LLM_011);

        let shown = v1::sandbox_request::Start {
            cloud_notice_shown: Some(v1::CloudNoticeFor {
                agent: checked.agent.clone(),
                provider: checked.provider.clone(),
            }),
            ..start
        };
        service
            .inner
            .apply_session(&shown, Some(home.path().join("project")))
            .expect("the notice was shown");
    }

    /// The cloud lock in the start path (GitHub #113): `llm.cloud = "block"`
    /// set globally, in the project profile, in the project choice or for the
    /// session refuses a confirmed start with a model server outside with
    /// `LLM_014`, naming the level; a session's `allow` does not lift a
    /// global `block`; a local model server starts unchanged under the lock.
    ///
    /// Mutation proof: without the lock check in `cloud::gate`, the
    /// confirmed start passes and the test turns red.
    #[tokio::test]
    async fn the_cloud_lock_refuses_a_confirmed_start_on_every_level() {
        let confirmed = |cli: &[(&str, &str)]| v1::sandbox_request::Start {
            cli_overrides: cli
                .iter()
                .map(|(path, value)| v1::sandbox_request::CliOverride {
                    path: (*path).to_owned(),
                    value: (*value).to_owned(),
                })
                .collect(),
            acknowledge_cloud_inference: Some(v1::CloudNoticeFor {
                agent: "opencode".to_owned(),
                provider: "api.openai.com".to_owned(),
            }),
            ..v1::sandbox_request::Start::default()
        };
        let locked = |refused: Diagnostic, level: &str| {
            assert_eq!(refused.code, humanitl_core::diagnostics::codes::LLM_014);
            assert!(refused.why.contains("api.openai.com"), "{}", refused.why);
            assert!(refused.why.contains(level), "{level}: {}", refused.why);
            assert!(refused.why.contains("was ignored"), "{}", refused.why);
        };
        let cloud = "https://api.openai.com/v1";

        // Global, and a session's `allow` does not lift it.
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        crate::config_rpc::set(&paths, "llm.endpoint", cloud).expect("SetConfig writes");
        crate::config_rpc::set(&paths, "llm.cloud", "block").expect("SetConfig writes");
        let project = home.path().join("project");
        for start in [confirmed(&[]), confirmed(&[("llm.cloud", "allow")])] {
            locked(
                service
                    .inner
                    .apply_session(&start, Some(project.clone()))
                    .expect_err("locked globally"),
                "config.toml",
            );
        }
        let checked = service
            .inner
            .check_cloud_inference(&confirmed(&[]), None)
            .expect_err("nothing to confirm under the lock");
        assert_eq!(checked.code, humanitl_core::diagnostics::codes::LLM_014);
        assert!(checked.why.contains("config.toml"), "{}", checked.why);
        assert!(
            !humanitl_config::inference::is_acknowledged(&paths, "opencode", "api.openai.com"),
            "a confirmation under the lock is not stored"
        );
        // A local model server starts unchanged under the lock.
        service
            .inner
            .apply_session(
                &confirmed(&[("llm.endpoint", "http://192.168.1.20:11434/")]),
                Some(project.clone()),
            )
            .expect("a local model server is not locked");

        // The session alone, the project choice alone, the project profile
        // alone.
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        crate::config_rpc::set(&paths, "llm.endpoint", cloud).expect("SetConfig writes");
        let project = home.path().join("project");
        locked(
            service
                .inner
                .apply_session(&confirmed(&[("llm.cloud", "block")]), Some(project.clone()))
                .expect_err("locked for the session"),
            "Only this session, from the command line",
        );
        let choice = humanitl_config::ProjectChoice::from_pairs([("llm.cloud", "block")]).unwrap();
        locked(
            service
                .inner
                .apply_session_with_choice(
                    &confirmed(&[]),
                    Some(project.clone()),
                    Some(choice),
                    None,
                )
                .expect_err("locked by the project choice"),
            "This project",
        );
        std::fs::create_dir_all(project.join(".humanitl")).unwrap();
        std::fs::write(
            project.join(".humanitl/profile.toml"),
            "[config.llm]\ncloud = \"block\"\n",
        )
        .unwrap();
        let start = v1::sandbox_request::Start {
            work_dir: project.display().to_string(),
            ..confirmed(&[])
        };
        locked(
            service
                .inner
                .apply_session(&start, Some(project.clone()))
                .expect_err("locked by the project profile"),
            "This project, from the repository",
        );
        // Without any lock the same confirmed start passes the gate.
        std::fs::remove_file(project.join(".humanitl/profile.toml")).unwrap();
        service
            .inner
            .apply_session(&confirmed(&[]), Some(project))
            .expect("confirmed and not locked");
    }

    /// The interleaving of the review (HUM-277): endpoint B is saved, a start
    /// takes its claim but has not published its configuration, and a `Plan`
    /// arrives. The `Plan` answers with B from one fresh read, not with the
    /// stale slot, and does not touch the slot. Once the start published its
    /// session, a `Plan` shows that session even when the file moved on; after
    /// the claim is gone it reads the file again.
    #[tokio::test]
    async fn a_plan_beside_a_claimed_start_answers_from_one_configuration() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let claim = service.inner.claim_start().expect("the claim is free");
        crate::config_rpc::set(&paths, "llm.endpoint", "https://b.example.net/v1/")
            .expect("SetConfig writes");

        assert_eq!(
            planned_endpoint(&service).await,
            "https://b.example.net/v1/",
            "an unpublished start does not hide the saved endpoint"
        );
        assert!(
            service.inner.config().llm.endpoint.is_none(),
            "the Plan read afresh and left the slot to the start"
        );

        service
            .inner
            .apply_session(
                &notice_shown("b.example.net"),
                Some(home.path().join("project")),
            )
            .expect("the session resolves");
        crate::config_rpc::set(&paths, "llm.endpoint", "https://c.example.net/v1/")
            .expect("SetConfig writes");
        assert_eq!(
            planned_endpoint(&service).await,
            "https://b.example.net/v1/",
            "a published session shows what it runs with"
        );

        drop(claim);
        assert_eq!(
            planned_endpoint(&service).await,
            "https://c.example.net/v1/",
            "without claim or handle the Plan reads the file again"
        );

        // The next start takes its claim: the previous session's slot no
        // longer answers, even before this start publishes its own.
        let again = service.inner.claim_start().expect("the claim is free");
        crate::config_rpc::set(&paths, "llm.endpoint", "https://d.example.net/v1/")
            .expect("SetConfig writes");
        assert_eq!(
            planned_endpoint(&service).await,
            "https://d.example.net/v1/",
            "a new claim retires the previous session's configuration"
        );
        drop(again);
    }

    /// A start that holds its claim blocks every switch and every removal
    /// that deletes a key (HUM-289, review): it has resolved the active
    /// server and fetches that server's key only later. Once it is gone, the
    /// same requests go through.
    #[tokio::test]
    async fn a_claimed_start_blocks_switching_and_key_deleting_removals() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        let open = crate::llm_servers::OPEN;
        for (name, endpoint) in [
            ("home", "http://home.lan:11434/"),
            ("cloud", "https://api.example.com/v1"),
        ] {
            crate::llm_servers::answer(
                &paths,
                &keys,
                &open,
                &v1::LlmServersRequest {
                    op: Some(v1::llm_servers_request::Op::Add(
                        v1::llm_servers_request::Add {
                            name: name.to_owned(),
                            endpoint: endpoint.to_owned(),
                            models: Vec::new(),
                            activate: false,
                            local: false,
                        },
                    )),
                },
            )
            .expect("the server is saved");
        }
        let idle = |work: &mut dyn FnMut()| service.while_idle(work);
        let no_start = |work: &mut dyn FnMut()| service.while_no_start(work);
        let gates = crate::llm_servers::Gates {
            idle: &idle,
            no_start: &no_start,
        };
        let activate = v1::LlmServersRequest {
            op: Some(v1::llm_servers_request::Op::Activate(
                v1::llm_servers_request::Activate {
                    name: "cloud".to_owned(),
                },
            )),
        };
        let remove_home = v1::LlmServersRequest {
            op: Some(v1::llm_servers_request::Op::Remove(
                v1::llm_servers_request::Remove {
                    name: "home".to_owned(),
                    delete_key: true,
                    replacement: String::new(),
                },
            )),
        };

        let claim = service.inner.claim_start().expect("the claim is free");
        let refused = crate::llm_servers::answer(&paths, &keys, &gates, &activate).unwrap_err();
        assert_eq!(refused.code, codes::CONFIG_021);
        let refused = crate::llm_servers::answer(&paths, &keys, &gates, &remove_home).unwrap_err();
        assert_eq!(refused.code, codes::CONFIG_021);
        let remove_cloud = v1::LlmServersRequest {
            op: Some(v1::llm_servers_request::Op::Remove(
                v1::llm_servers_request::Remove {
                    name: "cloud".to_owned(),
                    delete_key: true,
                    replacement: String::new(),
                },
            )),
        };
        let refused = crate::llm_servers::answer(&paths, &keys, &gates, &remove_cloud).unwrap_err();
        assert_eq!(
            refused.code,
            codes::CONFIG_021,
            "a key went away under a start"
        );
        let table = crate::llm_servers::read_table(&paths).unwrap();
        assert_eq!(
            table["llm"]["servers"].as_table().map(toml::Table::len),
            Some(2)
        );
        assert_eq!(
            humanitl_config::servers::active_name(&table).as_deref(),
            Some("home"),
            "the server the start resolved changed under it"
        );
        drop(claim);

        crate::llm_servers::answer(&paths, &keys, &gates, &activate).expect("no start, a switch");
        crate::llm_servers::answer(&paths, &keys, &gates, &remove_home)
            .expect("no start, a removal");
    }

    /// `while_idle` runs nothing while a start holds its claim, and runs the
    /// work once the claim is gone (HUM-289, review E).
    #[tokio::test]
    async fn while_idle_refuses_while_a_start_holds_its_claim() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, _paths) = live_service(&home, SandboxPorts::none());
        let claim = service.inner.claim_start().expect("the claim is free");
        let mut ran = false;
        assert!(!service.while_idle(&mut || ran = true));
        assert!(!ran, "the work ran beside a claimed start");
        drop(claim);
        assert!(service.while_idle(&mut || ran = true));
        assert!(ran);
    }

    /// Switching the active model server while a session runs (HUM-289):
    /// the running session keeps the server, endpoint and key it started
    /// with; the next one gets the new server.
    #[tokio::test]
    async fn activating_another_server_leaves_the_running_session_alone() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        let add = |name: &str, endpoint: &str| v1::LlmServersRequest {
            op: Some(v1::llm_servers_request::Op::Add(
                v1::llm_servers_request::Add {
                    name: name.to_owned(),
                    endpoint: endpoint.to_owned(),
                    models: Vec::new(),
                    activate: false,
                    local: false,
                },
            )),
        };
        crate::llm_servers::answer(
            &paths,
            &keys,
            &crate::llm_servers::OPEN,
            &add("home", "http://home.lan:11434/"),
        )
        .expect("the first server is saved and active");
        crate::llm_servers::answer(
            &paths,
            &keys,
            &crate::llm_servers::OPEN,
            &add("cloud", "https://api.example.com/v1"),
        )
        .expect("the second server is saved");

        let claim = service.inner.claim_start().expect("the claim is free");
        service
            .inner
            .apply_session(&notice_shown("home.lan"), Some(home.path().join("project")))
            .expect("the session resolves");
        crate::llm_servers::answer(
            &paths,
            &keys,
            &crate::llm_servers::OPEN,
            &v1::LlmServersRequest {
                op: Some(v1::llm_servers_request::Op::Activate(
                    v1::llm_servers_request::Activate {
                        name: "cloud".to_owned(),
                    },
                )),
            },
        )
        .expect("the switch is written");

        assert_eq!(
            service
                .inner
                .config()
                .llm
                .endpoint
                .as_ref()
                .map(url::Url::as_str),
            Some("http://home.lan:11434/"),
            "the running session switched its server"
        );
        assert_eq!(
            planned_endpoint(&service).await,
            "http://home.lan:11434/",
            "the snapshot of the running session shows its own server"
        );
        drop(claim);
        assert_eq!(
            planned_endpoint(&service).await,
            "https://api.example.com/v1",
            "the next session gets the new server"
        );
    }

    /// The second interleaving of the review (HUM-277): a `Plan` takes its
    /// configuration, then a start claims and publishes endpoint B before the
    /// `Plan` reads its running facts. The build is repeated, and the answer
    /// comes from B, not from the configuration taken before.
    #[tokio::test]
    async fn a_plan_across_a_publication_is_built_again() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let inner = Arc::clone(&service.inner);
        let mut claim = None;
        let mut builds = 0;
        let plan = v1::sandbox_request::Plan::default();
        let endpoint = inner.consistent(
            &plan,
            |config, _| {
                builds += 1;
                if builds == 1 {
                    // In the middle of the first build a start claims and
                    // publishes its session with B.
                    crate::config_rpc::set(&paths, "llm.endpoint", "https://b.example.net/v1/")
                        .expect("SetConfig writes");
                    claim = inner.claim_start();
                    inner
                        .apply_session(
                            &notice_shown("b.example.net"),
                            Some(home.path().join("project")),
                        )
                        .expect("the session resolves");
                }
                config.llm.endpoint.as_ref().map(ToString::to_string)
            },
            drop,
        );
        assert_eq!(builds, 2, "the build across the publication is repeated");
        assert_eq!(endpoint.as_deref(), Some("https://b.example.net/v1/"));
        drop(claim);

        // Bounded: a session that changes on every build gets the last one.
        let mut restless = 0;
        inner.consistent(
            &plan,
            |_, _| {
                restless += 1;
                inner.bump_generation();
            },
            drop,
        );
        assert_eq!(restless, SNAPSHOT_ATTEMPTS);
    }

    /// A second start names the folder of the running session and the way
    /// to it (GitHub #13): `humanitl go --dir FOLDER` as the fix when the
    /// folder copies as one literal word, `humanitl sandbox attach`
    /// otherwise, and `humanitl sandbox attach` in the text either way.
    ///
    /// Mutation proof: the fix of before #13 (none) fails the first
    /// assertion on `fix`; quoting with `{dir:?}` fails the second.
    #[test]
    fn a_second_start_names_the_way_to_the_running_session() {
        use humanitl_core::FixAction;

        let refused = already_running(&Facts {
            id: Some("sbx".to_owned()),
            work_dir: Some(PathBuf::from("/home/dev/my api")),
            ..Facts::default()
        });
        assert_eq!(refused.code, codes::CLI_005);
        assert_eq!(
            refused.fix,
            Some(FixAction::CopyCommand(
                "humanitl go --dir '/home/dev/my api'".to_owned()
            ))
        );
        assert!(
            refused.why.contains("sandbox sbx in /home/dev/my api"),
            "{}",
            refused.why
        );
        assert!(
            refused.why.contains("humanitl sandbox attach"),
            "{}",
            refused.why
        );

        let plain = second_start_refused("sbx", Some(Path::new("/home/dev/api")));
        assert_eq!(
            plain.fix,
            Some(FixAction::CopyCommand(
                "humanitl go --dir /home/dev/api".to_owned()
            ))
        );
        // Ein Ordner, der sich nicht wörtlich kopieren lässt, steht nicht im
        // Befehl.
        let odd = second_start_refused("sbx", Some(Path::new("/home/dev/it's\nhere")));
        assert_eq!(
            odd.fix,
            Some(FixAction::CopyCommand("humanitl sandbox attach".to_owned()))
        );
        let unknown = already_running(&Facts::default());
        assert_eq!(
            unknown.fix,
            Some(FixAction::CopyCommand("humanitl sandbox attach".to_owned()))
        );
    }

    /// A start after an agent that exited, without a Stop in between, reads
    /// the saved configuration: the exited session is replaced, and only an
    /// agent that still runs keeps its configuration (HUM-277).
    #[test]
    fn a_start_after_an_exited_agent_reads_afresh() {
        let exited = Facts {
            id: Some("old".to_owned()),
            started_at: Some(SystemTime::now()),
            held: true,
            agent_running: false,
            ..Facts::default()
        };
        assert!(
            start_may_refresh(&exited),
            "the held handle of an exited agent"
        );
        let running = Facts {
            agent_running: true,
            ..exited
        };
        assert!(!start_may_refresh(&running), "an agent that still runs");
        assert!(start_may_refresh(&Facts::default()), "nothing held");
    }

    /// The start that holds the claim puts the saved configuration into the
    /// slot before it checks the project directory (HUM-277).
    #[test]
    fn the_claimed_start_refreshes_the_slot() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let claim = service.inner.claim_start().expect("the claim is free");
        crate::config_rpc::set(&paths, "llm.endpoint", "https://b.example.net/v1/")
            .expect("SetConfig writes");
        service.inner.refresh_for_start();
        assert_eq!(
            service
                .inner
                .config()
                .llm
                .endpoint
                .as_ref()
                .map(url::Url::as_str),
            Some("https://b.example.net/v1/")
        );
        drop(claim);
    }

    /// Writes `sandbox.work_dir` the way a person declares it, past the check
    /// of `SetConfig` (`humanitl config set`, an editor): a folder outside the
    /// home directory gets into the file only this way (HUM-293).
    fn declare_work_dir(paths: &humanitl_config::Paths, dir: &Path) {
        humanitl_config::edit::set_value(
            &paths.config_path(),
            &["sandbox".to_owned(), "work_dir".to_owned()],
            Some(&toml::Value::String(dir.display().to_string())),
            |_| Ok(()),
        )
        .expect("the file is written");
    }

    /// A directory outside the home directory, and the `Plan` that names it.
    fn outside_dir() -> (tempfile::TempDir, PathBuf, v1::sandbox_request::Plan) {
        let outside = tempfile::TempDir::new().unwrap();
        let canonical = outside.path().canonicalize().unwrap();
        let plan = v1::sandbox_request::Plan {
            work_dir: canonical.display().to_string(),
            ..v1::sandbox_request::Plan::default()
        };
        (outside, canonical, plan)
    }

    /// The third and fourth interleavings of the review (HUM-277):
    /// configuration A allows a directory outside the home directory, two
    /// `Plan`s with different profiles build with A at the same time, and a
    /// start publishes B, which refuses the directory, before either build is
    /// answered. Both builds are thrown away; neither profile nor directory
    /// stays in `pending` for a later start to inherit.
    #[tokio::test]
    async fn discarded_plan_builds_leave_no_choice_behind() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let (_outside, canonical, plan) = outside_dir();
        declare_work_dir(&paths, &canonical);
        let project = home.path().join("project");
        let inner = Arc::clone(&service.inner);
        let first = v1::sandbox_request::Plan {
            profile: "first".to_owned(),
            ..plan.clone()
        };
        let second = v1::sandbox_request::Plan {
            profile: "second".to_owned(),
            ..plan
        };
        let mut claim = None;
        let mut outer_builds = 0;
        let mut inner_builds = 0;
        let mut second_events = Vec::new();
        let first_events = inner.consistent_plan(&first, || {
            outer_builds += 1;
            if outer_builds > 1 {
                return;
            }
            // While the first build waits, the second Plan builds, and a
            // start publishes B in the middle of that build.
            second_events = inner.consistent_plan(&second, || {
                inner_builds += 1;
                if inner_builds == 1 {
                    crate::config_rpc::set(
                        &paths,
                        "sandbox.work_dir",
                        &project.display().to_string(),
                    )
                    .expect("SetConfig writes");
                    claim = inner.claim_start();
                    inner
                        .apply_session(&notice_shown("b.example.net"), Some(project.clone()))
                        .expect("the session resolves");
                }
            });
        });
        assert_eq!(
            (outer_builds, inner_builds),
            (2, 2),
            "both builds are repeated"
        );
        for events in [&first_events, &second_events] {
            assert!(
                events.iter().any(|event| matches!(
                    event.event,
                    Some(v1::sandbox_event::Event::Diagnostic(_))
                )),
                "the answered build refuses the directory: {events:?}"
            );
        }
        let pending = inner.pending_choice();
        assert_eq!(pending.work_dir, None, "no thrown-away directory stays");
        assert_eq!(pending.profile, None, "no thrown-away profile stays");
        drop(claim);
    }

    /// The folder of a `Plan` belongs to that one call (HUM-293): it is not
    /// kept, and the next `Plan` without a folder shows `sandbox.work_dir`
    /// again. Before HUM-293 the daemon kept it, the app started in it and
    /// the command line did not, so two places picked the folder by two
    /// rules.
    #[tokio::test]
    async fn a_plans_folder_is_not_kept_for_the_next_call() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, _paths) = live_service(&home, SandboxPorts::none());
        let inner = Arc::clone(&service.inner);
        let other = home.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let plan = v1::sandbox_request::Plan {
            work_dir: other.display().to_string(),
            ..v1::sandbox_request::Plan::default()
        };
        let events = inner.consistent_plan(&plan, || {});
        let shown = |events: &[v1::SandboxEvent]| {
            events
                .iter()
                .find_map(|event| match &event.event {
                    Some(v1::sandbox_event::Event::Status(status)) => Some(status.work_dir.clone()),
                    _ => None,
                })
                .expect("a snapshot")
        };
        assert_eq!(
            shown(&events),
            other.canonicalize().unwrap().display().to_string()
        );
        assert_eq!(inner.pending_choice().work_dir, None, "nothing is kept");
        let events = inner.consistent_plan(&v1::sandbox_request::Plan::default(), || {});
        assert_eq!(
            shown(&events),
            home.path().join("project").display().to_string(),
            "the next Plan shows sandbox.work_dir"
        );
    }

    /// The folder a start names lives exactly as long as its claim
    /// (HUM-293): `--work` overrides the stored folder for one call.
    #[tokio::test]
    async fn a_starts_folder_lives_as_long_as_its_claim() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, _paths) = live_service(&home, SandboxPorts::none());
        let inner = Arc::clone(&service.inner);
        let other = home.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let start = v1::sandbox_request::Plan {
            work_dir: other.display().to_string(),
            ..v1::sandbox_request::Plan::default()
        };
        let claim = inner.claim_start().expect("the claim is free");
        let checked = inner.remember(&start).expect("a folder under home");
        assert_eq!(checked, Some(other.canonicalize().unwrap()));
        assert_eq!(inner.pending_choice().work_dir, checked, "while it starts");
        drop(claim);
        assert_eq!(inner.pending_choice().work_dir, None, "and not after");
    }

    /// While a start holds its folder, a finding about it names the source
    /// the client gave, not "the request" (review HUM-293).
    #[tokio::test]
    async fn a_starting_folder_keeps_its_source() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, _paths) = live_service(&home, SandboxPorts::none());
        let inner = Arc::clone(&service.inner);
        let other = home.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let start = v1::sandbox_request::Plan {
            work_dir: other.display().to_string(),
            work_dir_source: Some(crate::work_dir::source_to_proto(&WorkDirSource::Flag)),
            ..v1::sandbox_request::Plan::default()
        };
        let claim = inner.claim_start().expect("the claim is free");
        inner.remember(&start).expect("a folder under home");
        let config = inner.config();
        let choice = inner.pending_choice();
        assert_eq!(
            inner.work_dir_source(&config, &choice, &start),
            WorkDirSource::Flag
        );
        assert_eq!(
            inner.work_dir_source(&config, &choice, &v1::sandbox_request::Plan::default()),
            WorkDirSource::Flag,
            "a Plan without a folder during the start names it too"
        );
        drop(claim);
    }

    /// Every refusal of a folder over the socket names the source the client
    /// gave (HUM-293); a client without one gets "the request".
    #[tokio::test]
    async fn a_refused_folder_names_the_source_of_the_request() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, _paths) = live_service(&home, SandboxPorts::none());
        let inner = Arc::clone(&service.inner);
        let plan = |source: Option<v1::WorkDirSource>| v1::sandbox_request::Plan {
            work_dir: home.path().display().to_string(),
            work_dir_source: source,
            ..v1::sandbox_request::Plan::default()
        };
        let current = crate::work_dir::source_to_proto(&WorkDirSource::CurrentDir);
        let refused = inner
            .remember(&plan(Some(current)))
            .expect_err("home is no project");
        assert_eq!(refused.code, codes::SANDBOX_006);
        assert!(
            refused.why.contains("from the current directory"),
            "{}",
            refused.why
        );
        assert!(!refused.why.contains("sandbox.work_dir"), "{}", refused.why);
        let refused = inner.remember(&plan(None)).expect_err("home is no project");
        assert!(
            refused.why.contains("from the work_dir of the request"),
            "{}",
            refused.why
        );
    }

    /// A configured folder the start refuses names the file it stands in
    /// (HUM-293).
    #[tokio::test]
    async fn a_refused_configured_folder_names_its_file() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        declare_work_dir(&paths, home.path());
        let inner = Arc::clone(&service.inner);
        inner.refresh_for_start();
        let Err(refused) =
            inner.prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
        else {
            panic!("home is no project");
        };
        assert_eq!(refused.code, codes::SANDBOX_006);
        let named = format!("sandbox.work_dir in {}", paths.config_path().display());
        assert!(refused.why.contains(&named), "{}", refused.why);
    }

    /// A folder chosen in the app is stored resolved (HUM-293); when a parent
    /// of it is later replaced by a link to a place outside the home
    /// directory, the same text names another folder. The next start refuses
    /// it and names the config file (HUM-294).
    #[tokio::test]
    async fn a_stored_folder_moved_out_of_home_by_a_link_is_refused_at_start() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let parent = home.path().join("projects");
        std::fs::create_dir_all(parent.join("x")).unwrap();
        crate::config_rpc::set(
            &paths,
            "sandbox.work_dir",
            &parent.join("x").display().to_string(),
        )
        .expect("SetConfig stores a folder under home");
        let inner = Arc::clone(&service.inner);
        inner.refresh_for_start();
        let prepared = inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("the chosen folder starts");
        assert_eq!(
            prepared.options.approved_work_dir.as_deref(),
            Some(parent.join("x").canonicalize().unwrap().as_path()),
            "the backend mounts only the folder checked here"
        );

        let outside = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(outside.path().join("projects/x")).unwrap();
        std::fs::remove_dir_all(&parent).unwrap();
        std::os::unix::fs::symlink(outside.path().join("projects"), &parent).unwrap();
        inner.refresh_for_start();
        let Err(refused) =
            inner.prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
        else {
            panic!("the link leads out of home");
        };
        assert_eq!(refused.code, codes::SANDBOX_006);
        let named = format!("sandbox.work_dir in {}", paths.config_path().display());
        assert!(refused.why.contains(&named), "{}", refused.why);
        assert!(
            refused
                .why
                .contains("a symbolic link in its path leads elsewhere"),
            "{}",
            refused.why
        );
        // The plan says the same, so Setup never shows the folder green.
        let Err(planned) =
            inner.prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Plan)
        else {
            panic!("the plan refuses it too");
        };
        assert_eq!(planned.code, codes::SANDBOX_006);
    }

    /// A folder outside the home directory that a person declared, with
    /// `humanitl config set` or by hand, under the path it really has, still
    /// starts (HUM-294); written through a link, it is refused with the path
    /// to declare instead.
    #[tokio::test]
    async fn a_declared_folder_outside_home_still_starts() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let (outside, canonical, _plan) = outside_dir();
        declare_work_dir(&paths, &canonical);
        let inner = Arc::clone(&service.inner);
        inner.refresh_for_start();
        let prepared = inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("a declared folder outside home starts");
        assert_eq!(prepared.session.work_src, canonical);

        let link_outside = tempfile::TempDir::new().unwrap();
        let through = link_outside.path().join("link");
        std::os::unix::fs::symlink(outside.path(), &through).unwrap();
        declare_work_dir(&paths, &through);
        inner.refresh_for_start();
        let Err(refused) =
            inner.prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
        else {
            panic!("a declaration through a link names another path");
        };
        assert_eq!(refused.code, codes::SANDBOX_006);
        assert!(
            refused.why.contains(&format!(
                "humanitl config set sandbox.work_dir {}",
                canonical.display()
            )),
            "{}",
            refused.why
        );
    }

    /// `humanitl run --config other.toml` sends the folder of `other.toml`
    /// with that file as its source (HUM-296). Only the daemon's own config
    /// file declares a folder outside the home directory, so the start is
    /// refused, and the fix is the command that writes the folder into that
    /// file. After that declaration the same request starts.
    #[tokio::test]
    async fn a_folder_outside_home_from_a_named_config_file_names_the_daemons_file() {
        let home = tempfile::TempDir::new().unwrap();
        let (service, paths) = live_service(&home, SandboxPorts::none());
        let (_outside, canonical, mut start) = outside_dir();
        let named = home.path().join("other.toml");
        start.work_dir_source = Some(crate::work_dir::source_to_proto(
            &WorkDirSource::ConfigFile(named.clone()),
        ));
        let inner = Arc::clone(&service.inner);
        let refused = inner
            .remember(&start)
            .expect_err("a file the client names declares nothing");
        assert_eq!(refused.code, codes::SANDBOX_006);
        let daemon_file = paths.config_path();
        assert!(
            refused
                .why
                .contains(&format!("sandbox.work_dir in {}", named.display())),
            "{}",
            refused.why
        );
        assert!(
            refused.why.contains(&format!(
                "only in the config file of the background service {}",
                daemon_file.display()
            )),
            "{}",
            refused.why
        );
        assert_eq!(
            refused.fix,
            Some(FixAction::CopyCommand(format!(
                "humanitl --config {} config set sandbox.work_dir {}",
                daemon_file.display(),
                canonical.display()
            ))),
            "the fix names the daemon's file"
        );

        declare_work_dir(&paths, &canonical);
        inner.refresh_for_start();
        assert_eq!(
            inner
                .remember(&start)
                .expect("declared in the daemon's file"),
            Some(canonical)
        );
    }

    // ---- HUM-518: every start path of the daemon follows the depot ----

    /// Claude Code in the depot under the service's data directory, filled
    /// by hand until HUM-519 installs.
    fn fill_claude_depot(home: &tempfile::TempDir) {
        use std::os::unix::fs::PermissionsExt as _;
        let depot = home.path().join("data/humanitl/agents/claude");
        let version = depot.join("program/1.0.0");
        for dir in [
            home.path().join("data/humanitl/agents"),
            depot.clone(),
            depot.join("program"),
            version.clone(),
            depot.join("config"),
            depot.join("credentials"),
        ] {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::fs::write(version.join("claude"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(
            version.join("claude"),
            std::fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        std::fs::write(version.join("manifest.json"), r#"{"version":"1.0.0"}"#).unwrap();
        std::fs::set_permissions(
            version.join("manifest.json"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        std::os::unix::fs::symlink("program/1.0.0", depot.join("current")).unwrap();
    }

    fn depot_lock() -> SourceLock {
        SourceLock::none()
            .lock(
                humanitl_config::agents::LockScope::All,
                humanitl_config::agents::AgentSource::Depot,
                "/etc/humanitl/policy.toml",
            )
            .unwrap()
    }

    /// The final plan request of a start path, judged by the depot's guard,
    /// the first step of every backend's plan. `Ok` holds the command the
    /// session starts.
    fn start_path(
        home: &tempfile::TempDir,
        lock: Option<SourceLock>,
        agent_command: Option<&[&str]>,
        caller: &[&str],
        tweak: impl FnOnce(&mut humanitl_config::Config),
    ) -> Result<Vec<String>, Diagnostic> {
        let ports = lock.map_or_else(SandboxPorts::none, |lock| {
            SandboxPorts::none().with_source_lock(lock)
        });
        let command = agent_command.map(|words| words.iter().map(|w| (*w).to_owned()).collect());
        let service = service_configured(home, "opencode", None, ports, |config| {
            config.agent.command = command;
            tweak(config);
        });
        let caller: Vec<OsString> = caller.iter().map(OsString::from).collect();
        let prepared = service.inner.prepare_keyed(
            &v1::sandbox_request::Plan::default(),
            &caller,
            KeyNeed::Plan,
        )?;
        // The first step of every backend's plan (HUM-518); the rest of the
        // plan needs a start, which a preview does not make.
        humanitl_sandbox::agent::depot::guard::check(&prepared.request())?;
        Ok(prepared
            .session
            .command
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .collect())
    }

    fn claude_depot(config: &mut humanitl_config::Config) {
        config.agents.claude.source = Some(humanitl_config::agents::AgentSource::Depot);
    }

    /// The configured program (`agent.command` with the bare name) starts the
    /// depot program with its arguments.
    #[test]
    fn the_configured_agent_starts_from_the_depot() {
        let home = tempfile::tempdir().unwrap();
        fill_claude_depot(&home);
        let command = start_path(
            &home,
            None,
            Some(&["claude", "--model", "x"]),
            &[],
            claude_depot,
        )
        .unwrap();
        // On macOS the adapter's launcher on the shared loopback stands in
        // front (`/bin/sh -c ...`); the agent's words end the command.
        let expected = ["/run/humanitl/agent/claude", "--model", "x"];
        if cfg!(target_os = "macos") {
            assert!(
                command.ends_with(&expected.map(String::from)),
                "{command:?}"
            );
        } else {
            assert_eq!(command, expected);
        }
    }

    /// `agent.command` with a host path, and `run --` with a host path, a
    /// program of the host or the host program of another depot agent: one
    /// guard, `AGENT_017`. Under the lock the same with
    /// `agents.claude.source = "host"` below it.
    #[test]
    fn every_daemon_start_path_refuses_a_host_program() {
        let home = tempfile::tempdir().unwrap();
        fill_claude_depot(&home);
        let all_depot = |config: &mut humanitl_config::Config| {
            config.agents.source = humanitl_config::agents::AgentSource::Depot;
        };
        let host_below = |config: &mut humanitl_config::Config| {
            config.agents.claude.source = Some(humanitl_config::agents::AgentSource::Host);
        };
        for (lock, tweak) in [
            (None, all_depot as fn(&mut humanitl_config::Config)),
            (
                Some(depot_lock()),
                host_below as fn(&mut humanitl_config::Config),
            ),
        ] {
            let found = start_path(
                &home,
                lock.clone(),
                Some(&["/home/u/.local/bin/claude"]),
                &[],
                tweak,
            )
            .unwrap_err();
            assert_eq!(
                found.code.as_str(),
                "AGENT_017",
                "agent.command: {}",
                found.why
            );
            // pi has a depot recipe since GitHub #202 and, uninstalled, ends
            // at `AGENT_008` before the guard; a host path is the case here.
            let caller = &["/usr/local/bin/claude"][..];
            let found = start_path(&home, lock.clone(), None, caller, tweak).unwrap_err();
            assert_eq!(
                found.code.as_str(),
                "AGENT_017",
                "run -- {caller:?}: {}",
                found.why
            );
            let command =
                start_path(&home, lock.clone(), None, &["claude", "-p", "hi"], tweak).unwrap();
            assert_eq!(command, ["/run/humanitl/agent/claude", "-p", "hi"]);
        }
    }

    /// Without a model server the agent the daemon starts itself is refused
    /// with `LLM_012`, a plan still shows the session, and a command of the
    /// caller still starts (GitHub #112).
    #[test]
    fn a_start_without_a_model_server_is_refused_and_a_plan_is_not() {
        let home = tempfile::tempdir().unwrap();
        let service = service_for(&home, "opencode");
        let start = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .expect("the preparation runs; the launch refuses");
        let refused = start
            .refusal
            .as_ref()
            .expect("no start against a missing model server");
        assert_eq!(refused.code, codes::LLM_012);
        assert_eq!(refused.severity, Severity::Blocking);
        let plan = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Plan)
            .expect("a plan still shows the session");
        assert!(plan.refusal.is_none());
        let shell = service
            .inner
            .prepare_keyed(
                &v1::sandbox_request::Plan::default(),
                &[OsString::from("bash")],
                KeyNeed::Start,
            )
            .expect("a shell of the caller starts");
        assert!(shell.refusal.is_none());
        let served = service_configured(&home, "opencode", None, SandboxPorts::none(), |config| {
            config.llm.endpoint = Some(url::Url::parse("http://192.168.1.50:11434").unwrap());
        })
        .inner
        .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
        .expect("a model server starts");
        assert!(served.refusal.is_none());
    }

    /// The app starts through `Sandbox(Start)`, which prepares with
    /// [`KeyNeed::Start`]: the same guard, and the scratch exists only for a
    /// start.
    #[test]
    fn the_start_of_the_app_takes_the_depot_and_creates_the_scratch() {
        let home = tempfile::tempdir().unwrap();
        fill_claude_depot(&home);
        let service = service_configured(&home, "opencode", None, SandboxPorts::none(), |config| {
            claude_depot(config);
            config.agent.command = Some(vec!["claude".to_owned()]);
        });
        let prepared = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
            .unwrap();
        let mount = prepared.session.agent_depot.mount.clone().unwrap();
        assert!(mount.program_dir.ends_with("program/1.0.0"));
        assert!(
            mount.scratch.as_ref().unwrap().is_dir(),
            "a start copies the configuration"
        );
        assert!(
            prepared.session.agent_program.is_none(),
            "nothing of the host"
        );
        drop(prepared);
        assert!(
            !mount.scratch.as_ref().unwrap().exists(),
            "an unlaunched plan takes its scratch along"
        );

        let refused = service_configured(
            &home,
            "opencode",
            None,
            SandboxPorts::none().with_source_lock(depot_lock()),
            |_| {},
        )
        .inner
        .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Start)
        .unwrap_err();
        // OpenCode has a recipe (#110) but no depot here: under the lock it
        // does not start from the host either.
        assert_eq!(refused.code.as_str(), "AGENT_008");
    }

    /// AC1: without `agents.*` the plan of a host agent is the one of today.
    #[test]
    fn without_a_depot_the_session_carries_no_depot() {
        let home = tempfile::tempdir().unwrap();
        let service = service_for(&home, "opencode");
        let prepared = service
            .inner
            .prepare_keyed(&v1::sandbox_request::Plan::default(), &[], KeyNeed::Plan)
            .unwrap();
        assert!(prepared.session.agent_depot.is_empty());
    }
}

/// Ein gesetztes Backend gegen die Wahl aus `sandbox.backend` (HUM-435).
#[cfg(all(test, target_os = "linux"))]
mod given_backend_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_config::{Env, Paths, SandboxBackendName, SandboxRef};
    use humanitl_sandbox::{AUTO_BACKEND, Backend, SEATBELT_BACKEND};

    use super::{Diagnostic, Severity, codes, given_against_choice, given_backend};

    /// Das Backend des Systems, ohne es auf dem System zu prüfen.
    fn system_backend() -> Backend {
        Backend::fallback(
            AUTO_BACKEND,
            Paths::new(Env::from_pairs([("HOME", "/nonexistent")])),
            &SandboxRef::default(),
        )
        .unwrap()
    }

    fn sandbox(backend: SandboxBackendName) -> SandboxRef {
        SandboxRef {
            backend,
            ..SandboxRef::default()
        }
    }

    /// Die Wahl nennt dasselbe Backend: Der Start nimmt das gesetzte.
    #[test]
    fn the_chosen_backend_is_accepted() {
        given_backend(
            &system_backend(),
            &sandbox(SandboxBackendName::Auto),
            AUTO_BACKEND,
        )
        .unwrap();
    }

    /// Die Wahl nennt ein anderes Backend: Der Start scheitert, statt eines
    /// zu nehmen, das niemand gewählt hat.
    ///
    /// Mutationsbeweis: Ohne den Vergleich `chosen == given.name()` in
    /// `given_backend` startete hier das Backend des Systems.
    #[test]
    fn another_chosen_backend_is_refused() {
        let refused = given_backend(
            &system_backend(),
            &sandbox(SandboxBackendName::Seatbelt),
            AUTO_BACKEND,
        )
        .unwrap_err();
        assert_eq!(refused.code, codes::SANDBOX_034);
    }

    /// Das Sandbox-Profil verlangt ein anderes Backend: dieselbe Ablehnung
    /// wie ohne gesetztes Backend.
    #[test]
    fn the_profile_requirement_still_holds() {
        let refused = given_backend(
            &system_backend(),
            &sandbox(SandboxBackendName::Auto),
            SEATBELT_BACKEND,
        )
        .unwrap_err();
        assert_eq!(refused.code, codes::SANDBOX_036);
    }

    /// Die Ablehnung einer Stufe, die nicht zugelassen ist.
    fn not_admitted() -> Diagnostic {
        Diagnostic::builder(codes::SANDBOX_048, Severity::Blocking)
            .why("not admitted yet")
            .build()
    }

    /// Die Escape-Suite setzt eine Stufe vor ihrer Zulassung als Backend des
    /// Dienstes (HUM-435): `SANDBOX_048` gilt als erfüllt, wenn die
    /// Konfiguration genau dieses Backend nennt, für jedes andere bleibt die
    /// Ablehnung stehen. Seit HUM-449 löst keine Stufe dieses Builds
    /// `SANDBOX_048` mehr aus; der Test setzt die Ablehnung deshalb selbst ein
    /// (HUM-493). Mutationsbeweis: Ohne den Zweig für `SANDBOX_048` scheitert
    /// der erste Fall, ohne den Vergleich mit dem Namen aus der Konfiguration
    /// startet der zweite.
    #[test]
    fn an_unadmitted_given_backend_starts_only_when_the_configuration_names_it() {
        given_against_choice(
            Err(not_admitted()),
            SEATBELT_BACKEND,
            &sandbox(SandboxBackendName::Seatbelt),
        )
        .unwrap();

        let refused = given_against_choice(
            Err(not_admitted()),
            SEATBELT_BACKEND,
            &sandbox(SandboxBackendName::Bubblewrap),
        )
        .unwrap_err();
        assert_eq!(refused.code, codes::SANDBOX_048);

        let refused = given_against_choice(
            Err(not_admitted()),
            SEATBELT_BACKEND,
            &sandbox(SandboxBackendName::Auto),
        )
        .unwrap_err();
        assert_eq!(refused.code, codes::SANDBOX_048);
    }
}

/// Der Abbruch eines Ziehens über die Operation des Dienstes (HUM-457).
#[cfg(test)]
mod image_pull_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use tokio_stream::StreamExt as _;

    use super::*;

    fn service() -> SandboxService {
        let paths =
            humanitl_config::Paths::new(humanitl_config::Env::from_pairs([("HOME", "/home/u")]));
        SandboxService::new(
            crate::session::SessionResolver::for_config(paths, Config::default()),
            SessionId::nil(),
            SandboxPorts::none(),
        )
    }

    async fn answer(
        service: &SandboxService,
        op: v1::sandbox_request::Op,
    ) -> Vec<v1::SandboxEvent> {
        service
            .stream(v1::SandboxRequest { op: Some(op) })
            .collect()
            .await
    }

    fn cancel(pull_id: &str) -> v1::sandbox_request::Op {
        v1::sandbox_request::Op::CancelImagePull(v1::sandbox_request::CancelImagePull {
            pull_id: pull_id.to_owned(),
        })
    }

    fn codes_of(events: &[v1::SandboxEvent]) -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match &event.event {
                Some(v1::sandbox_event::Event::Diagnostic(diagnostic)) => {
                    Some(diagnostic.code.clone())
                }
                _ => None,
            })
            .collect()
    }

    fn cancelled(events: &[v1::SandboxEvent]) -> Option<bool> {
        match events {
            [
                v1::SandboxEvent {
                    event: Some(v1::sandbox_event::Event::ImagePullCancelled(answer)),
                },
            ] => Some(answer.cancelled),
            _ => None,
        }
    }

    /// Ein Abbruch über den Strom trifft das laufende Ziehen mit seiner
    /// Kennung, antwortet erst nach dessen Ende und dann mit `true`.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_cancel_reaches_the_running_pull_and_answers_after_its_end() {
        let service = service();
        let id = uuid::Uuid::now_v7();
        let inner = Arc::clone(&service.inner);
        let (registered, ready) = std::sync::mpsc::channel();
        let (ended, ended_seen) = std::sync::mpsc::channel();
        // Das Ziehen auf seinem Faden: Es endet erst, wenn das Zeichen kam.
        let pulling = std::thread::spawn(move || {
            let slot = inner.image_pulls.register(Some(id)).expect("registered");
            registered.send(()).unwrap();
            while !slot.cancel().is_cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            slot.cancel().mark_interrupted(0);
            ended.send(()).unwrap();
        });
        ready.recv().unwrap();
        let events = answer(&service, cancel(&id.to_string())).await;
        assert_eq!(cancelled(&events), Some(true), "{events:?}");
        assert!(
            ended_seen.try_recv().is_ok(),
            "the answer came before the pull ended"
        );
        pulling.join().unwrap();
        // Danach läuft unter der Kennung nichts: kein Fehler, nur `false`.
        let events = answer(&service, cancel(&id.to_string())).await;
        assert_eq!(cancelled(&events), Some(false), "{events:?}");
    }

    /// Eine fehlende oder unlesbare Kennung ist `IPC_005`, beim Abbruch wie
    /// beim Ziehen; unter einer laufenden Kennung beginnt kein zweites.
    #[tokio::test(flavor = "multi_thread")]
    async fn unreadable_or_taken_ids_are_ipc_005() {
        let service = service();
        for bad in ["", "not-a-uuid"] {
            let events = answer(&service, cancel(bad)).await;
            assert_eq!(codes_of(&events), ["IPC_005"], "{bad:?}: {events:?}");
        }
        let pull = |pull_id: String| {
            v1::sandbox_request::Op::ImagePull(v1::sandbox_request::ImagePull {
                reference: String::new(),
                pull_id,
                plan: None,
            })
        };
        let events = answer(&service, pull("not-a-uuid".to_owned())).await;
        assert_eq!(codes_of(&events), ["IPC_005"], "{events:?}");
        let id = uuid::Uuid::now_v7();
        let _running = service.inner.image_pulls.register(Some(id)).unwrap();
        let events = answer(&service, pull(id.to_string())).await;
        assert_eq!(codes_of(&events), ["IPC_005"], "{events:?}");
    }
}
