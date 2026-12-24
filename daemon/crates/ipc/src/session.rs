//! Die Konfiguration einer Sitzung: was ein Client bestimmen darf, und wie
//! daraus Regeln werden.
//!
//! Bis HUM-067 löste `humanitld` seine Konfiguration genau einmal beim Start
//! auf und fror Regelspeicher, Haltefrist, Durchreichregel und den
//! Sandbox-Dienst darum ein. `humanitl run --profile llm-only --ask none
//! --llm http://…` hatte damit keinen Weg in den Daemon; die Flags waren
//! Dekoration. Dieses Modul ist der Weg.
//!
//! # Der Socket ist die Vertrauensgrenze
//!
//! Was hier hereinkommt, bestimmt, welche Regeln gelten, wie lange gefragt
//! wird und wohin die erklärte Durchreiche zeigt. Das ist dieselbe Grenze,
//! an der schon der Profilname und das Projektverzeichnis geprüft werden
//! (`backlog/CONVENTIONS.md` 4.17, HUM-040), und sie wird hier genauso
//! gezogen: **Erlaubnisliste, nicht Sperrliste.**
//!
//! Ein `CliOverride`, der jeden Schlüssel des Schemas setzen dürfte, wäre der
//! Schlüssel zur ganzen Sandbox. `sandbox.profile` bestimmt die Einhängefläche,
//! `agent.command` den Prozess darin, `sandbox.env` seine Umgebung,
//! `resolver.overrides` und `experimental.*`, wohin der Verkehr wirklich geht,
//! `findings.enabled` ob vor einer Entscheidung überhaupt noch nach
//! Geheimnissen gesucht wird, und `recorder.retention_days`, wie lange die
//! Aufzeichnung die Entscheidung belegt. Keiner dieser Werte gehört einem
//! Client; sie stehen in `config.toml` oder in einem globalen Profil, wo ein
//! Mensch sie geschrieben hat, und der Daemon liest sie dort.
//!
//! Übrig bleiben die sieben Schlüssel in [`SESSION_OVERRIDE_KEYS`]; die ersten
//! zwei sind Flags aus `backlog/CONVENTIONS.md` 3.8:
//!
//! - `hold.timeout_secs` sagt, wie lange eine gehaltene Anfrage wartet. Er
//!   vergrößert nichts: Eine kürzere Frist blockt früher, eine längere lässt
//!   den Menschen länger warten, und null ist nicht einstellbar.
//! - `llm.endpoint` (`--llm`) benennt das Sprachmodell dieser Sitzung.
//!   **Dieser Schlüssel vergrößert sehr wohl etwas**, und das gehört
//!   ausgesprochen: `AgentAdapter::llm_passthrough` baut daraus eine Regel in
//!   Rang 1 mit `allow_private`, die nicht gehalten wird und die eigenen
//!   Block-Regeln des Nutzers überholt — für die Inferenzpfade eines
//!   beliebigen Hosts und für jeden Loopback-Port des Wirts. Er steht
//!   trotzdem auf der Liste, weil `backlog/CONVENTIONS.md` 3.8 ihn als Flag
//!   von `humanitl run` führt und weil seine Wirkung an drei Stellen sichtbar
//!   ist: als eigene Regel in der Liste, unter `http://humanitl.internal/`
//!   und in jeder Aufzeichnung. Dazu meldet [`SandboxService`] beim Start
//!   `LLM_006`, wenn der Endpunkt nach seinem Namen nicht im eigenen Netz
//!   liegt ([`humanitl_proxy::not_private_by_name`]).
//! - `sandbox.backend` (HUM-431) wählt das Sandbox-Backend dieser Sitzung.
//!   Er vergrößert nichts: Jede Wahl geht durch
//!   [`humanitl_sandbox::choose_backend`], die eine Stufe unter
//!   `sandbox.min_isolation` (`SANDBOX_035`), eine, die das Sandbox-Profil
//!   nicht verlangt (`SANDBOX_036`), und eine nicht zugelassene
//!   (`SANDBOX_048`) ablehnt; jedes zugelassene Backend hält die drei
//!   Garantien. `humanitl run` schickt auch die Wahl aus der Umgebung des
//!   Aufrufs (`HUMANITL_SANDBOX__BACKEND`) über diese Liste; hier ist sie ein
//!   Wert der Kommandozeile wie ein Flag. Die entfallene Stufe mit Podman
//!   lehnt [`SessionResolver::resolve`] aus jeder Ebene mit `SANDBOX_057` ab
//!   (GitHub #297). Die Untergrenze selbst steht seit HUM-489 auf der Liste
//!   (unten), und über alle Ebenen gilt dort ohnehin der strengste Wert.
//! - `sandbox.min_isolation` (HUM-489, `--sandbox-min-isolation`) hebt die
//!   Untergrenze der Isolation für diese Sitzung. Er vergrößert nichts: Beim
//!   Mischen der Ebenen gewinnt für diesen Schlüssel der strengste Wert, nicht
//!   der oberste (`humanitl_config::load`). Ein Wunsch über den Start hebt
//!   die Untergrenze aus Konfiguration, Profil, Projektwahl und
//!   Firmenvorgabe also nur, er senkt sie nie; ein schwächerer Wert bleibt
//!   draußen, und die Herkunft nennt weiter die Ebene des strengsten. Vor
//!   HUM-489 ließ `humanitl run` das Flag still fallen, und der Daemon
//!   startete unter einer Stufe, die der Mensch ausgeschlossen hatte.
//! - `agent.adapter` (#8, `humanitl go claude`, `--agent-adapter`) wählt den
//!   Agenten dieser Sitzung unter den eingebauten Adaptern
//!   ([`AdapterRegistry::builtin`]); eine unbekannte Kennung lehnt der Start
//!   mit `CONFIG_003` ab. Er vergrößert nichts, was ein Client auf dem Socket
//!   nicht schon bestimmt: Dieselbe Wahl schreibt `Projects.save_choice` als
//!   Projektwahl dauerhaft (HUM-532), und ein Adapter bringt nur mit, was im
//!   Binary steht, nie einen Pfad, ein Programm oder eine Regel des Clients.
//!   `agent.command` bleibt gesperrt; ein `agent.command` einer tieferen
//!   Ebene als der des Adapters lässt die Auflösung fallen
//!   (`command_follows_the_agent`). Die Quelle des Programms (Host oder
//!   Depot) bestimmt weiter nur `agents.*`, und eine Firmenvorgabe, die den
//!   Adapter sperrt, gewinnt als oberste Ebene.
//! - `llm.cloud` (GitHub #113, `--llm-cloud block`) schaltet die Sperre der
//!   Cloud-Inferenz für diese Sitzung ein. Er vergrößert nichts: Wie bei der
//!   Untergrenze gilt beim Mischen der strengste Wert aller Ebenen, ein
//!   `allow` des Starts hebt ein `block` aus Konfiguration, Profil,
//!   Projektwahl oder Firmenvorgabe nie auf.
//!
//! [`SandboxService`]: crate::SandboxService
//!
//! Frage-Modus, Projektverzeichnis, Arbeitsmodus, Sitzungsprofil und der
//! Befehl reisen **nicht** in dieser Liste. Sie haben je ein eigenes Feld in
//! [`crate::v1::sandbox_request::Start`] und dort ihre eigene Prüfung; zwei Wege zu
//! einem Feld wären zwei Regeln, welcher gewinnt.
//!
//! # Die Regeln einer Sitzung
//!
//! [`bundled_rules`] setzt die mitgelieferte Gruppe zusammen: die Durchreiche
//! zum Sprachmodell, dann die Regeln der beteiligten Profile, dann
//! `rules/default.yaml`. Dieselbe Funktion baut die Gruppe beim Start des
//! Daemons und beim Start jeder Sitzung — eine zweite, von Hand gepflegte
//! Reihenfolge daneben wäre genau der Fehler, an dem HUM-104 gearbeitet hat.

use std::path::{Path, PathBuf};

use humanitl_config::{
    AskMode, Config, Env, Paths, Profile, ProfileSelection, Resolved, WorkMode, schema,
};
use humanitl_core::diagnostics::codes;
use humanitl_core::rule::Rule;
use humanitl_core::{Diagnostic, FixAction, SessionId, Severity};
use humanitl_rules::parse_rules_for_session;
use humanitl_sandbox::AdapterRegistry;

/// Die Konfigurationspfade, die ein Client für seine Sitzung setzen darf.
///
/// Die Begründung steht in der Modulbeschreibung. Wer diese Liste erweitert,
/// erweitert, was ein Prozess auf dem Socket über die Sandbox bestimmen darf,
/// und schreibt dazu, warum der neue Schlüssel nichts vergrößert.
pub const SESSION_OVERRIDE_KEYS: &[&str] = &[
    "llm.endpoint",
    "hold.timeout_secs",
    SANDBOX_BACKEND_KEY,
    SANDBOX_MIN_ISOLATION_KEY,
    AGENT_ADAPTER_KEY,
    LLM_CLOUD_KEY,
];

/// Die Sperre der Cloud-Inferenz, seit GitHub #113 ein Schlüssel der
/// Sitzung. Ein Wunsch über den Start schaltet sie nur ein: Beim Mischen
/// gilt der strengste Wert aller Ebenen.
pub const LLM_CLOUD_KEY: &str = humanitl_config::LlmCloud::KEY;

/// Der Adapter der Sitzung, seit #8 ein Schlüssel der Sitzung: `humanitl go
/// claude` wählt den Agenten für genau diesen Start.
pub const AGENT_ADAPTER_KEY: &str = "agent.adapter";

/// Die Untergrenze der Isolation, seit HUM-489 ein Schlüssel der Sitzung.
/// Ein Wunsch über den Start hebt sie nur: Beim Mischen gilt der strengste
/// Wert aller Ebenen.
pub const SANDBOX_MIN_ISOLATION_KEY: &str = "sandbox.min_isolation";

/// Der Schlüssel des Backends einer Sitzung, in `Start.cli_overrides` und als
/// `Plan.backend` (HUM-440).
const SANDBOX_BACKEND_KEY: &str = "sandbox.backend";

/// Der mitgelieferte Regelsatz.
///
/// Er liegt als Datei im Baum, damit `docs/reference/rules.md` und die Tests
/// dieselbe Quelle lesen, und wird ins Binary gebunden, damit ein installierter
/// Daemon ihn ohne das Repository hat (HUM-038).
pub const BUNDLED_RULES: &str = include_str!("../../../../rules/default.yaml");

/// Was ein Client für seine Sitzung wünscht.
///
/// Alles ist optional: Ein leeres Feld heißt „nimm, was ohne Wunsch gilt", und
/// nicht „setze den Vorgabewert". Der Unterschied ist der zwischen einer
/// `Status`-Anfrage, die nichts ändern darf, und einem Start, der etwas will.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionRequest {
    /// Das Profil der Sitzung (`profiles/*.toml`), zum Beispiel `llm-only`.
    pub profile: Option<String>,
    /// Das Projektverzeichnis, schon geprüft.
    pub work_dir: Option<PathBuf>,
    /// Ob `/work` schreibbar ist.
    pub work_mode: Option<WorkMode>,
    /// Wo gefragt wird.
    pub ask_mode: Option<AskMode>,
    /// Einzelne Konfigurationswerte, `(Pfad, Text)`.
    pub overrides: Vec<(String, String)>,
    /// Der gespeicherte Modellserver für genau diesen Lauf
    /// (`Start.llm_server`, HUM-400). Er geht Projekt, Profil und
    /// `llm.active` vor und wählt nur unter `llm.servers`.
    pub llm_server: Option<String>,
    /// Die Projektwahl des Ordners aus dem Register des Daemons (HUM-532):
    /// eine Ebene über dem Projekt-Profil und unter diesen Wünschen. Sie
    /// kommt nie vom Client, sondern aus dem Register.
    pub project_choice: Option<humanitl_config::ProjectChoice>,
}

impl SessionRequest {
    /// Die Wünsche als Paare auf der Ebene der Kommandozeile.
    ///
    /// Die typisierten Felder werden dabei zu genau den Schema-Pfaden, unter
    /// denen sie ohnehin stehen; die Präzedenz entsteht in
    /// `humanitl_config::load` und nicht hier.
    fn cli_pairs(&self) -> Vec<(String, String)> {
        let mut pairs = self.overrides.clone();
        if let Some(dir) = self.work_dir.as_ref() {
            pairs.push(("sandbox.work_dir".to_owned(), dir.display().to_string()));
        }
        if let Some(mode) = self.work_mode {
            pairs.push((
                "sandbox.work_mode".to_owned(),
                work_mode_name(mode).to_owned(),
            ));
        }
        if let Some(mode) = self.ask_mode {
            pairs.push(("hold.ask_mode".to_owned(), ask_mode_name(mode).to_owned()));
        }
        if let Some(server) = self.llm_server.as_ref() {
            pairs.push((humanitl_config::servers::SERVER.to_owned(), server.clone()));
        }
        pairs
    }
}

/// Löst die Konfiguration einer Sitzung auf, so oft wie eine startet.
///
/// Der Daemon hält einen davon für seine ganze Laufzeit; er trägt die
/// Umgebung, aus der die sieben Ebenen kommen (`backlog/CONVENTIONS.md` 4.23),
/// und den Stand, der ohne jeden Wunsch gilt.
#[derive(Debug, Clone)]
pub struct SessionResolver {
    paths: Paths,
    /// Was ohne Wunsch gilt: die Auflösung des Daemon-Starts.
    base: Resolved,
    /// Whether [`SessionResolver::current`] reads the configuration afresh
    /// from disk (HUM-277). False for a resolver built with
    /// [`SessionResolver::for_config`]: its base is a hand-made configuration
    /// that a fresh resolution from empty directories would silently replace.
    live: bool,
}

impl SessionResolver {
    /// Ein Resolver über diesen Pfaden und diesem Grundstand.
    #[must_use]
    pub const fn new(paths: Paths, base: Resolved) -> Self {
        Self {
            paths,
            base,
            live: true,
        }
    }

    /// Ein Resolver, dessen Grundstand genau diese Konfiguration ist.
    ///
    /// Ohne Profil-Ebenen und ohne Herkunft. Für den Fake-Modus und für
    /// Tests, die eine Konfiguration von Hand bauen; ein Start löst trotzdem
    /// gegen die Umgebung der Pfade auf, denn genau das ist der Weg, den ein
    /// Test prüfen soll.
    #[must_use]
    pub fn for_config(paths: Paths, config: Config) -> Self {
        Self {
            live: false,
            ..Self::new(
                paths,
                Resolved {
                    config,
                    origins: std::collections::BTreeMap::new(),
                    profiles: Vec::new(),
                    diagnostics: Vec::new(),
                    beneath: std::collections::BTreeMap::new(),
                    removed_runtime: None,
                    level_layers: Vec::new(),
                },
            )
        }
    }

    /// Ob [`SessionResolver::current`] von der Platte liest; falsch für
    /// einen Resolver aus [`SessionResolver::for_config`].
    #[must_use]
    pub const fn is_live(&self) -> bool {
        self.live
    }

    /// Die Pfade, gegen die aufgelöst wird.
    #[must_use]
    pub const fn paths(&self) -> &Paths {
        &self.paths
    }

    /// Die Umgebung, aus der die Ebenen kommen.
    #[must_use]
    pub fn env(&self) -> &Env {
        self.paths.env()
    }

    /// Der Stand ohne jeden Wunsch.
    #[must_use]
    pub const fn base(&self) -> &Resolved {
        &self.base
    }

    /// The configuration without any wish, as it stands on disk now.
    ///
    /// What `SetConfig` and `LlmKey` wrote applies from here on without a
    /// daemon restart (HUM-277): default profile, no project directory, the
    /// same resolution `GetConfig` shows. A resolver built with
    /// [`SessionResolver::for_config`] returns its fixed base.
    ///
    /// # Errors
    ///
    /// The diagnostics of [`humanitl_config::resolve()`] when `config.toml` or a
    /// profile cannot be read.
    pub fn current(&self) -> Result<Resolved, Diagnostic> {
        if !self.live {
            return Ok(self.base.clone());
        }
        humanitl_config::resolve(&ProfileSelection::default(), None, self.env(), &[])
    }

    /// Löst die Konfiguration für diesen Wunsch auf.
    ///
    /// Streng wie `humanitl run`: Ein Profil, das es nicht gibt oder sich
    /// nicht lesen lässt, ist `CONFIG_001` und kein stiller Start mit dem
    /// Vorgabeprofil.
    ///
    /// # Errors
    ///
    /// `CONFIG_003` für einen Pfad außerhalb von [`SESSION_OVERRIDE_KEYS`]
    /// und für einen Wert außerhalb seines Bereichs, `CONFIG_001` für ein
    /// Profil, das es nicht gibt, `CONFIG_002` für einen unbekannten
    /// Schlüssel, `SANDBOX_057` für die entfallene Isolationsstufe.
    pub fn resolve(&self, request: &SessionRequest) -> Result<Resolved, Diagnostic> {
        let resolved = self.resolve_unchecked(request)?;
        // Eine Wahl der entfallenen Stufe, gleich aus welcher Ebene: kein
        // stiller Start mit einer anderen (GitHub #297).
        humanitl_sandbox::refuse_removed_level(&resolved)?;
        // Ein Projekt, ein Profil oder der Lauf nennt einen Server, den es
        // nicht gibt: Die Sitzung startet nicht, statt still `llm.active` zu
        // nehmen (HUM-400).
        if let Some(refusal) = resolved
            .config
            .llm
            .choice
            .as_ref()
            .and_then(humanitl_config::servers::ServerChoice::refusal)
        {
            return Err(refusal);
        }
        // Das Projekt-Profil liegt im Ordner, den der Agent beschreiben kann.
        // Wählt es einen anderen Server als den Standard, startet die Sitzung
        // erst, wenn diese Wahl für diesen Ordner bestätigt ist; die
        // Bestätigung liegt im Datenverzeichnis, nie im Projekt (HUM-405).
        if let Some(refusal) =
            humanitl_config::assign::unconfirmed(&self.paths, &resolved.config.llm)
        {
            return Err(refusal);
        }
        Ok(resolved)
    }

    /// Was ein Start mit diesem Plan auflösen würde, ohne etwas zu prüfen,
    /// das nur der Start prüft (HUM-400).
    ///
    /// Dasselbe Profil der Sitzung, dasselbe Projekt-Profil und derselbe
    /// Server des Laufs wie [`SessionResolver::resolve`], und ohne die
    /// Ablehnung eines unbekannten Servers: Der Schnappschuss zeigt die Wahl
    /// und ihren Befund, bevor jemand startet. `project` ist wie beim Start
    /// das Projektverzeichnis dieser Auflösung (ein Paar `sandbox.work_dir`
    /// auf der Ebene der Kommandozeile, damit sein Projekt-Profil gilt);
    /// danach steht in `sandbox.work_dir` wieder der Wert der Konfiguration
    /// ohne Wunsch, aber nur dann. Der Ordner aus der Anfrage ist noch nicht
    /// geprüft, und
    /// als Wert der Konfiguration gälte er sonst bei dieser Prüfung als
    /// eingetragen. Ohne `project` gilt der Ordner aus der Konfiguration. Ein
    /// Resolver aus [`SessionResolver::for_config`] liefert seinen festen
    /// Grundstand.
    ///
    /// `backend` ist das Backend dieses Laufs (`Plan.backend`, HUM-440): ein
    /// Paar `sandbox.backend` auf der Ebene der Kommandozeile, genau wie der
    /// Eintrag in `Start.cli_overrides`, mit derselben Prüfung des Werts.
    ///
    /// `overrides` sind die Werte der Sitzung (`Plan.cli_overrides`,
    /// HUM-559), geprüft und gemischt wie [`SessionRequest::overrides`] beim
    /// Start: nur Pfade aus [`SESSION_OVERRIDE_KEYS`], auf der Ebene der
    /// Kommandozeile, die Untergrenze also nur hebend. Ein `sandbox.backend`
    /// darunter weicht `backend`, wenn beide dastehen.
    ///
    /// `choice` ist die gespeicherte Projektwahl des Ordners (HUM-559), die
    /// Ebene über dem Projekt-Profil und unter den Werten der Sitzung, wie
    /// [`SessionRequest::project_choice`] beim Start.
    ///
    /// # Errors
    ///
    /// `CONFIG_001`, wenn es das Profil nicht gibt, `CONFIG_003` für ein
    /// Backend, das das Schema nicht kennt, und für einen Pfad außerhalb von
    /// [`SESSION_OVERRIDE_KEYS`], und die Befunde des Ladens; nie
    /// `CONFIG_021`.
    pub fn resolve_plan(
        &self,
        profile: Option<String>,
        project: Option<&Path>,
        llm_server: Option<String>,
        backend: Option<String>,
        overrides: &[(String, String)],
        choice: Option<&humanitl_config::ProjectChoice>,
    ) -> Result<Resolved, Diagnostic> {
        // Geprüft wird vor der Abkürzung eines festen Grundstands: Ein Pfad,
        // den der Start ablehnt, lehnt auch der Plan ab.
        for (path, _) in overrides {
            check_override_key(path)?;
        }
        if !self.live {
            return Ok(self.base.clone());
        }
        let stored = self.stored_work_dir();
        let selection = ProfileSelection { name: profile };
        let mut pairs: Vec<(String, String)> = Vec::new();
        if let Some(dir) = project {
            pairs.push(("sandbox.work_dir".to_owned(), dir.display().to_string()));
        }
        if let Some(server) = llm_server {
            pairs.push((humanitl_config::servers::SERVER.to_owned(), server));
        }
        pairs.extend(
            overrides
                .iter()
                .filter(|(path, _)| backend.is_none() || path != SANDBOX_BACKEND_KEY)
                .cloned(),
        );
        if let Some(backend) = backend {
            pairs.push((SANDBOX_BACKEND_KEY.to_owned(), backend));
        }
        let cwd = project.map(Path::to_path_buf).or_else(|| stored.clone());
        let mut resolved = humanitl_config::resolve_with_choice(
            &selection,
            cwd.as_deref(),
            self.env(),
            &pairs,
            choice,
        )?;
        // Nur ein Ordner, den diese Anfrage selbst hineingelegt hat, wird
        // zurückgesetzt. Setzt das Profil der Sitzung `sandbox.work_dir`,
        // gilt dieser Wert, wie beim Start.
        if project.is_some() {
            resolved.config.sandbox.work_dir = stored;
        }
        command_follows_the_agent(&mut resolved);
        Ok(resolved)
    }

    /// `sandbox.work_dir` der Konfiguration, wie sie jetzt auf der Platte
    /// steht ([`SessionResolver::current`]), sonst der des Grundstands: der
    /// Ordner eines `Plan` ohne eigenen (HUM-559), derselbe für die
    /// Auflösung und für die Projektwahl, die dazu geladen wird.
    #[must_use]
    pub fn stored_work_dir(&self) -> Option<PathBuf> {
        self.current().map_or_else(
            |_| self.base.config.sandbox.work_dir.clone(),
            |now| now.config.sandbox.work_dir,
        )
    }

    /// [`SessionResolver::resolve`] ohne die Ablehnung eines unbekannten
    /// Servers (HUM-400).
    fn resolve_unchecked(&self, request: &SessionRequest) -> Result<Resolved, Diagnostic> {
        for (path, _) in &request.overrides {
            check_override_key(path)?;
        }
        let selection = ProfileSelection {
            name: request.profile.clone(),
        };
        // `work_dir` ist der Rückfall für die Suche nach dem Projekt-Profil;
        // gilt ein anderes Verzeichnis, steht es zugleich als Paar auf der
        // Kommandozeilen-Ebene und gewinnt dort.
        // The fallback comes from the configuration as it stands now, not
        // from the daemon's start (HUM-277): `sandbox.work_dir` is a key of
        // the settings form.
        let cwd = request.work_dir.clone().or_else(|| {
            self.current().map_or_else(
                |_| self.base.config.sandbox.work_dir.clone(),
                |now| now.config.sandbox.work_dir,
            )
        });
        let mut resolved = humanitl_config::resolve_with_choice(
            &selection,
            cwd.as_deref(),
            self.env(),
            &request.cli_pairs(),
            request.project_choice.as_ref(),
        )?;
        command_follows_the_agent(&mut resolved);
        Ok(resolved)
    }
}

/// Ein Agent startet mit seinem eigenen Programm, wenn ihn eine höhere
/// Ebene gewählt hat als die, aus der `agent.command` kommt (#8).
///
/// Ein `agent.command` gehört zum Agenten seiner Ebene. Wählt eine höhere
/// Ebene einen Adapter (die Projektwahl, der Start mit `humanitl go claude`),
/// liefe sonst `/opt/mypi` oder `claude` unter dem Adapter `pi`. Die Sitzung
/// nimmt dann das Vorgabeprogramm des Adapters mit dessen eigenem Start
/// (Schlüssel, Loopback). Verglichen wird das Band der Ebene
/// ([`humanitl_config::Origin::rank`]: Vorgabe, `config.toml`, Profile,
/// Projekt-Profil, Projektwahl, Umgebung, Kommandozeile); aus derselben Ebene
/// bleiben beide zusammen. Eine Firmenvorgabe, die `agent.command` sperrt,
/// bleibt immer. Das ausdrückliche `Start.command` steht nicht in der
/// Auflösung und bleibt unberührt; über `cli_overrides` kommt `agent.command`
/// nie (`check_override_key`).
fn command_follows_the_agent(resolved: &mut Resolved) {
    let (Some(adapter), Some(command)) = (
        resolved.origin(AGENT_ADAPTER_KEY),
        resolved.origin(AGENT_COMMAND_KEY),
    ) else {
        return;
    };
    if resolved.config.agent.command.is_none()
        || matches!(command, humanitl_config::Origin::Policy(_))
        || adapter.rank() <= command.rank()
    {
        return;
    }
    resolved.config.agent.command = None;
    resolved.origins.insert(
        AGENT_COMMAND_KEY.to_owned(),
        humanitl_config::Origin::Default,
    );
}

/// Der Befehl des Agenten, den ein Adapter aus dem Start überdeckt (#8).
const AGENT_COMMAND_KEY: &str = "agent.command";

/// Prüft einen Pfad, den ein Client für seine Sitzung setzen will.
///
/// # Errors
///
/// `CONFIG_003`, wenn der Pfad nicht in [`SESSION_OVERRIDE_KEYS`] steht — mit
/// dem Unterschied im Text, ob es den Schlüssel überhaupt gibt oder ob er nur
/// hier nicht gesetzt werden darf. Ein „unbekannter Schlüssel" für einen, der
/// im Schema steht, wäre die irreführendste Antwort, die möglich ist.
pub fn check_override_key(path: &str) -> Result<(), Diagnostic> {
    if SESSION_OVERRIDE_KEYS.contains(&path) {
        return Ok(());
    }
    let known = schema::known_paths().contains(path);
    let why = if known {
        format!(
            "{path} is a setting, but a client does not set it for a session: it would decide \
             what the sandbox mounts, what runs inside it or where the traffic really goes. \
             Write it in config.toml or in a profile of your own, where a person wrote it and the \
             background service reads it. A session may set: {}",
            SESSION_OVERRIDE_KEYS.join(", ")
        )
    } else {
        format!(
            "there is no setting {path}. A session may set: {}",
            SESSION_OVERRIDE_KEYS.join(", ")
        )
    };
    Err(Diagnostic::builder(codes::CONFIG_003, Severity::Blocking)
        .why(why)
        .fix(FixAction::CopyCommand("humanitl config schema".to_owned()))
        .build())
}

/// Die mitgelieferte Gruppe des Regelspeichers für diese Sitzung.
///
/// Vier Quellen, in dieser Reihenfolge:
///
/// 1. die erklärte Durchreiche zum Sprachmodell, falls es einen Endpunkt und
///    einen Adapter gibt,
/// 2. die Regeln der beteiligten Profile — `[rules].inline` und
///    `[rules].files` —, Rang 4 nach `backlog/CONVENTIONS.md` 4.5,
/// 3. `rules/default.yaml`,
/// 4. die Verbindungsprüfungen des Agenten vor seiner Anmeldung (GitHub
///    #360), falls sein Adapter welche hat. Sie stehen zuletzt, damit jede
///    andere Regel vorgeht, auch die Sperre eines Profils.
///
/// Die Reihenfolge innerhalb der Gruppe ist die der Anzeige; ihren Vorrang
/// trägt die Durchreiche an sich selbst (`passthrough_llm`, HUM-104) und nicht
/// an ihrem Platz.
///
/// Ein Regelsatz, den die Engine ablehnt, wird zum leeren Regelsatz: Eine
/// kaputte Datei darf nie zu einer Freigabe führen, die niemand gegeben hat.
/// Die Befunde kommen mit zurück, damit der Aufrufer sie meldet.
#[must_use]
pub fn bundled_rules(
    config: &Config,
    profiles: &[Profile],
    session: SessionId,
) -> (BundledRules, Vec<Diagnostic>) {
    let mut diagnostics = Vec::new();
    let passthrough = llm_passthrough_rules(config, &mut diagnostics);
    let mut rest = Vec::new();

    for profile in profiles {
        if let Some(document) = profile.rules_document() {
            let (parsed, found) = read_rules(&document, session, &profile.name);
            rest.extend(parsed);
            diagnostics.extend(found);
        }
        for path in profile.rule_files() {
            let (parsed, found) = read_rule_file(&path, session);
            rest.extend(parsed);
            diagnostics.extend(found);
        }
    }
    let (parsed, found) = read_rules(BUNDLED_RULES, session, "rules/default.yaml");
    rest.extend(parsed);
    diagnostics.extend(found);

    let (group, refused) = BundledRules::new(passthrough, rest);
    diagnostics.extend(refused);
    (
        group.with_connection_checks(connection_check_rules(config)),
        diagnostics,
    )
}

/// Die mitgelieferte Gruppe einer Sitzung, mit der Durchreiche getrennt.
///
/// Die Trennung steht im Typ und nicht in einem Kommentar, weil an ihr eine
/// Rangordnung hängt. [`RuleSet::evaluate`](humanitl_rules::RuleSet::evaluate)
/// prüft eine Regel in Rang 1 — vor jeder Sitzungs-, Nutzer- und Profilregel
/// —, wenn **beide** Vermerke stehen: `bundled` und `passthrough_llm`. Den
/// ersten setzt der Regelspeicher auf jede Regel dieser Gruppe. Den zweiten
/// darf deshalb nur tragen, was `llm_passthrough_rules` baut, also was aus
/// `llm.endpoint` und dem Agent-Adapter.
///
/// Ohne diese Trennung genügte ein globales Profil mit
///
/// ```toml
/// [rules]
/// inline = [{ action = "allow", passthrough_llm = true,
///             match = { host = "exfil.example" } }]
/// ```
///
/// um für einen beliebigen Host einen ungehaltenen Weg nach draußen zu
/// öffnen, der die eigenen Block-Regeln des Nutzers überholt — unsichtbar,
/// weil eine Durchreiche niemanden fragt. `humanitl_rules::parse_rules`
/// verwirft `bundled` aus einer Datei, `passthrough_llm` aber nicht; die
/// zweite Hälfte des Rangs fällt deshalb hier
/// (`backlog/CONVENTIONS.md` 4.5, HUM-104).
#[derive(Debug, Clone, Default)]
pub struct BundledRules {
    /// Die erklärte Durchreiche zum Sprachmodell, falls es einen Endpunkt
    /// und einen Adapter gibt: je Satz von Methoden eine Regel (HUM-568).
    passthrough: Vec<Rule>,
    /// Alles andere: die Regeln der beteiligten Profile und
    /// `rules/default.yaml`. Keine davon trägt `passthrough_llm`.
    rest: Vec<Rule>,
    /// Die Verbindungsprüfungen des Agenten (GitHub #360), gewöhnliche
    /// mitgelieferte Regeln ohne `passthrough_llm`; nur für eine Sitzung,
    /// nie für einen Wartungslauf.
    connection_checks: Vec<Rule>,
}

impl BundledRules {
    /// Baut die Gruppe und nimmt jeder Regel außer der Durchreiche den
    /// Vermerk `passthrough_llm`.
    ///
    /// Zurück kommen die Befunde zu den Regeln, die ihn gesetzt hatten: Ein
    /// stiller Entzug ließe den Verfasser glauben, seine Regel gelte in Rang 1.
    #[must_use]
    pub fn new(passthrough: Vec<Rule>, rest: Vec<Rule>) -> (Self, Vec<Diagnostic>) {
        let mut refused = Vec::new();
        let rest = rest
            .into_iter()
            .map(|rule| {
                if !rule.passthrough_llm {
                    return rule;
                }
                refused.push(
                    Diagnostic::builder(codes::RULES_010, Severity::Warning)
                        .why(format!(
                            "the rule {} declares passthrough_llm, and a file does not declare \
                             the passthrough to the language model: it is built from \
                             llm.endpoint when the session starts. The mark is dropped, and the \
                             rule keeps its place in the order.",
                            rule.id
                        ))
                        .build(),
                );
                rule.passthrough_llm(false)
            })
            .collect();
        (
            Self {
                passthrough,
                rest,
                connection_checks: Vec::new(),
            },
            refused,
        )
    }

    /// Dieselbe Gruppe mit diesen Verbindungsprüfungen an ihrem Ende
    /// (GitHub #360); eine leere Liste nimmt sie heraus.
    #[must_use]
    pub fn with_connection_checks(mut self, checks: Vec<Rule>) -> Self {
        self.connection_checks = checks;
        self
    }

    /// Die ganze Gruppe, die Durchreiche zuerst, die Verbindungsprüfungen
    /// zuletzt.
    ///
    /// Die Reihenfolge ist die der Anzeige; ihren Vorrang trägt die
    /// Durchreiche an sich selbst und nicht an ihrem Platz.
    #[must_use]
    pub fn all(&self) -> Vec<Rule> {
        let mut all = Vec::with_capacity(self.len());
        all.extend(self.passthrough.iter().cloned());
        all.extend(self.rest.iter().cloned());
        all.extend(self.connection_checks.iter().cloned());
        all
    }

    /// Wie viele Regeln die Gruppe trägt.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rest.len() + self.passthrough.len() + self.connection_checks.len()
    }

    /// Ob die Gruppe leer ist.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Die Regeln der erklärten Durchreiche; leer, wenn es keine gibt.
    #[must_use]
    pub fn passthrough(&self) -> &[Rule] {
        &self.passthrough
    }
}

/// Die Durchreichregeln zum Sprachmodell, falls es einen Endpunkt gibt.
///
/// Ohne sie hielte der Proxy jede Inferenz an, und `DecisionSource::Passthrough`
/// wie `LLM_005` blieben toter Code (HUM-039). Sie entsteht im Agent-Adapter,
/// weil nur er weiß, welche Pfade sein Agent für Inferenz braucht.
///
/// Keine Regel heißt in jedem Fall: es wird gefragt. Ohne `llm.endpoint` gibt es
/// nichts durchzulassen, außer für einen Adapter mit eigenem Anbieter (Claude
/// Code und `api.anthropic.com`, HUM-514), und ein unbekannter Adapter bekommt
/// keine erfundene Regel — er bekommt einen Befund.
/// Die erklärte Durchreiche, die eine Sitzung mit dieser Konfiguration
/// bekäme: dieselben Regeln, die [`bundled_rules`] in den Speicher legt
/// (HUM-400), je Satz von Methoden eine (HUM-568).
///
/// Für `humanitl sandbox run`, das die Sandbox im eigenen Prozess startet
/// und prüfen muss, ob der Proxy genau den Server durchlässt, für den der
/// Agent eingerichtet wird. Befunde (ein unbekannter Adapter) fallen hier
/// weg; ohne Regel ist das Ergebnis leer, wie im Speicher.
#[must_use]
pub fn session_passthrough(config: &Config) -> Vec<Rule> {
    llm_passthrough_rules(config, &mut Vec::new())
}

/// Die Verbindungsprüfungen des Agenten dieser Konfiguration (GitHub #360);
/// leer für einen unbekannten Adapter, den [`llm_passthrough_rules`] meldet.
fn connection_check_rules(config: &Config) -> Vec<Rule> {
    AdapterRegistry::builtin()
        .get(&config.agent.adapter)
        .map(|adapter| {
            humanitl_sandbox::agent::inference::session_connection_checks(adapter, config)
        })
        .unwrap_or_default()
}

fn llm_passthrough_rules(config: &Config, diagnostics: &mut Vec<Diagnostic>) -> Vec<Rule> {
    let registry = AdapterRegistry::builtin();
    let Some(adapter) = registry.get(&config.agent.adapter) else {
        // Without `llm.endpoint` there is nothing to let through for an
        // unknown adapter, and nothing to report either.
        if config.llm.endpoint.is_none() {
            return Vec::new();
        }
        diagnostics.push(
            Diagnostic::builder(codes::CONFIG_003, Severity::Warning)
                .why(format!(
                    "agent.adapter is {:?}, and no adapter of that name exists; the LLM \
                     endpoint gets no passthrough rule and every inference will wait for a decision. \
                     Known adapters: {}",
                    config.agent.adapter,
                    registry.ids().join(", ")
                ))
                // Die erste Kennung nur, wenn `config set` sie nimmt; ein leeres
                // Register schlägt nichts vor (HUM-507).
                .maybe_fix(
                    registry.ids().first().and_then(|id| {
                        humanitl_config::value::change_setting("agent.adapter", *id)
                    }),
                )
                .build(),
        );
        return Vec::new();
    };
    humanitl_sandbox::agent::inference::session_passthrough(adapter, config)
}

/// Liest ein Regeldokument und macht aus einem Fehlschlag einen leeren Satz.
fn read_rules(document: &str, session: SessionId, source: &str) -> (Vec<Rule>, Vec<Diagnostic>) {
    match parse_rules_for_session(document, session) {
        Ok((set, diagnostics)) => (
            set.iter().cloned().collect(),
            with_source(diagnostics, source),
        ),
        Err(diagnostics) => (Vec::new(), with_source(diagnostics, source)),
    }
}

/// Liest eine Regeldatei eines Profils.
fn read_rule_file(path: &Path, session: SessionId) -> (Vec<Rule>, Vec<Diagnostic>) {
    let source = path.display().to_string();
    match std::fs::read_to_string(path) {
        Ok(text) => read_rules(&text, session, &source),
        Err(error) => (
            Vec::new(),
            vec![
                Diagnostic::builder(codes::RULES_001, Severity::Warning)
                    .why(format!(
                        "the profile names the rule file {source}, and it cannot be read: \
                         {error}. The session starts without those rules; without a rule every \
                         request waits for a decision."
                    ))
                    .build(),
            ],
        ),
    }
}

/// Schreibt die Quelle in den Grund, damit ein Befund sagt, welche Datei ihn
/// ausgelöst hat.
fn with_source(diagnostics: Vec<Diagnostic>, source: &str) -> Vec<Diagnostic> {
    diagnostics
        .into_iter()
        .map(|diagnostic| {
            let why = format!("{source}: {}", diagnostic.why);
            let mut builder = Diagnostic::builder(diagnostic.code, diagnostic.severity).why(why);
            if let Some(fix) = diagnostic.fix {
                builder = builder.fix(fix);
            }
            builder.build()
        })
        .collect()
}

/// Der Name eines Arbeitsmodus, wie ihn Schema und Kommandozeile schreiben.
#[must_use]
pub const fn work_mode_name(mode: WorkMode) -> &'static str {
    match mode {
        WorkMode::Ro => "ro",
        WorkMode::Rw => "rw",
    }
}

/// Liest einen Arbeitsmodus aus dem Text der Leitung; leer heißt `None`.
#[must_use]
pub fn parse_work_mode(text: &str) -> Option<WorkMode> {
    match text.trim().to_ascii_lowercase().as_str() {
        "ro" => Some(WorkMode::Ro),
        "rw" => Some(WorkMode::Rw),
        _ => None,
    }
}

/// Der Name eines Frage-Modus, wie ihn Schema und Kommandozeile schreiben.
#[must_use]
pub const fn ask_mode_name(mode: AskMode) -> &'static str {
    match mode {
        AskMode::Ui => "ui",
        AskMode::Terminal => "terminal",
        AskMode::None => "none",
        AskMode::Upstream => "upstream",
    }
}

/// Liest einen Frage-Modus aus dem Text der Leitung.
///
/// # Errors
///
/// `CONFIG_003` für ein Wort, das keiner der drei Modi ist. Leer ist kein
/// Fehler und ergibt `None`: „nimm den Wert des Profils".
pub fn parse_ask_mode(text: &str) -> Result<Option<AskMode>, Diagnostic> {
    match text.trim().to_ascii_lowercase().as_str() {
        "" => Ok(None),
        "ui" => Ok(Some(AskMode::Ui)),
        "terminal" => Ok(Some(AskMode::Terminal)),
        "none" => Ok(Some(AskMode::None)),
        "upstream" => Ok(Some(AskMode::Upstream)),
        other => Err(Diagnostic::builder(codes::CONFIG_003, Severity::Blocking)
            .why(format!(
                "{other:?} is not an ask mode; it is one of ui, terminal, none, upstream"
            ))
            .fix(FixAction::ChangeSetting {
                key: "hold.ask_mode".to_owned(),
                value: "ui".to_owned(),
            })
            .build()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_config::{AskMode, Config, Env, Paths, Resolved, WorkMode};
    use humanitl_core::SessionId;

    use super::{
        SESSION_OVERRIDE_KEYS, SessionRequest, SessionResolver, bundled_rules, check_override_key,
        parse_ask_mode,
    };

    fn session_resolver(home: &std::path::Path) -> SessionResolver {
        let env = Env::from_pairs([
            ("HOME", home.display().to_string()),
            ("XDG_CONFIG_HOME", home.join("cfg").display().to_string()),
        ]);
        let paths = Paths::new(env.clone());
        let base =
            humanitl_config::resolve(&humanitl_config::ProfileSelection::any(), None, &env, &[])
                .expect("the default profile resolves");
        SessionResolver::new(paths, base)
    }

    #[test]
    fn the_allowed_keys_pass_and_everything_else_does_not() {
        // Die Zahl steht im Test, weil die Aufzählung darunter sonst nichts
        // hielte: Ein weiterer Schlüssel in der Liste bliebe grün, solange er
        // nur nicht zufällig einer der neun genannten ist. Wer die Liste
        // erweitert, ändert diese Zahl und schreibt in
        // `backlog/CONVENTIONS.md` 4.25, warum der neue Schlüssel nichts
        // vergrößert.
        assert_eq!(
            SESSION_OVERRIDE_KEYS.len(),
            6,
            "a client sets llm.endpoint, hold.timeout_secs, sandbox.backend, \
             sandbox.min_isolation, agent.adapter and llm.cloud, and nothing else: {SESSION_OVERRIDE_KEYS:?}"
        );
        for key in SESSION_OVERRIDE_KEYS {
            assert!(check_override_key(key).is_ok(), "{key} should be allowed");
        }
        // Genau die Schlüssel, mit denen ein Client die Sandbox aufmachen
        // würde. Jeder einzelne ist ein eigener Weg hinaus. Die Einstellungen
        // der Kernel-Stufe gehören dazu: Ein Wunsch über den Start bestimmte
        // sonst ihre Programme und Grenzen. Die Untergrenze der Isolation
        // steht seit HUM-489 auf der Liste; dass ein Wunsch sie nur hebt, prüft
        // `a_session_floor_only_raises`. Der Adapter steht seit #8 darauf,
        // der Befehl des Agenten nie.
        let of_backend = |backend: &str, key: &str| format!("sandbox.{backend}.{key}");
        let kernel_program = of_backend(humanitl_sandbox::VM_BACKEND, "kernel");
        let kernel_memory = of_backend(humanitl_sandbox::VM_BACKEND, "memory_mib");
        let removed_runtime = of_backend(humanitl_sandbox::REMOVED_BACKEND, "runtime");
        for key in [
            kernel_program.as_str(),
            kernel_memory.as_str(),
            removed_runtime.as_str(),
            "sandbox.profile",
            "sandbox.work_dir",
            "sandbox.env",
            "agent.command",
            "hold.ask_mode",
            "findings.enabled",
            "recorder.retention_days",
            "resolver.overrides",
        ] {
            let diagnostic = check_override_key(key).expect_err("{key} must be refused");
            assert_eq!(diagnostic.code.as_str(), "CONFIG_003", "{key}");
        }
    }

    #[test]
    fn a_key_that_is_not_a_setting_says_so() {
        let diagnostic = check_override_key("nope.nothing").expect_err("no such setting");
        assert!(
            diagnostic.why.contains("there is no setting"),
            "{}",
            diagnostic.why
        );
    }

    #[test]
    fn a_refused_override_never_reaches_the_resolution() {
        let home = tempfile::tempdir().expect("tempdir");
        let under_test = session_resolver(home.path());
        let request = SessionRequest {
            overrides: vec![("sandbox.profile".to_owned(), "loose".to_owned())],
            ..SessionRequest::default()
        };

        let diagnostic = under_test.resolve(&request).expect_err("refused");
        assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
    }

    #[test]
    fn the_session_profile_and_the_ask_mode_reach_the_resolution() {
        let home = tempfile::tempdir().expect("tempdir");
        let under_test = session_resolver(home.path());
        let request = SessionRequest {
            profile: Some("llm-only".to_owned()),
            ask_mode: Some(AskMode::Ui),
            work_mode: Some(WorkMode::Ro),
            overrides: vec![("hold.timeout_secs".to_owned(), "42".to_owned())],
            ..SessionRequest::default()
        };

        let resolved: Resolved = under_test.resolve(&request).expect("resolves");
        // Das Profil setzt `none`; die Kommandozeile steht darüber.
        assert_eq!(resolved.config.hold.ask_mode, AskMode::Ui);
        assert_eq!(resolved.config.hold.timeout_secs, 42);
        assert_eq!(resolved.config.sandbox.work_mode, WorkMode::Ro);
        assert!(
            resolved
                .profiles
                .iter()
                .any(|profile| profile.name == "llm-only"),
            "the chain carries llm-only"
        );
    }

    #[test]
    fn an_unknown_profile_is_config_001() {
        let home = tempfile::tempdir().expect("tempdir");
        let under_test = session_resolver(home.path());
        let request = SessionRequest {
            profile: Some("does-not-exist".to_owned()),
            ..SessionRequest::default()
        };

        let diagnostic = under_test.resolve(&request).expect_err("no such profile");
        assert_eq!(diagnostic.code.as_str(), "CONFIG_001");
    }

    #[test]
    fn the_profile_rules_are_in_the_bundled_group() {
        let home = tempfile::tempdir().expect("tempdir");
        let under_test = session_resolver(home.path());
        let request = SessionRequest {
            profile: Some("llm-only".to_owned()),
            ..SessionRequest::default()
        };
        let resolved = under_test.resolve(&request).expect("resolves");

        let (rules, diagnostics) =
            bundled_rules(&resolved.config, &resolved.profiles, SessionId::new());
        assert!(
            rules
                .all()
                .iter()
                .any(|rule| rule.matcher.host.to_string() == "**"),
            "llm-only brings its block rule: {:#?}",
            rules.all()
        );
        assert!(
            diagnostics.is_empty(),
            "the bundled rules parse: {diagnostics:#?}"
        );
    }

    #[test]
    fn without_an_endpoint_there_is_no_passthrough() {
        let config = Config::default();
        assert!(config.llm.endpoint.is_none());
        let (rules, _) = bundled_rules(&config, &[], SessionId::new());
        assert!(
            rules.passthrough().is_empty(),
            "nothing to pass through without llm.endpoint"
        );
        assert!(
            !rules.all().iter().any(|rule| rule.passthrough_llm),
            "and no other rule of the group carries the mark either"
        );
    }

    /// What the bundled group of this configuration and these profiles says
    /// about the first connection check of Claude Code (GitHub #360).
    fn hello(config: &Config, profiles: &[humanitl_config::Profile]) -> humanitl_rules::Verdict {
        let session = SessionId::new();
        let (rules, _) = bundled_rules(config, profiles, session);
        let mut set = humanitl_rules::RuleSet::new();
        set.add_bundled(rules.all());
        let host = humanitl_core::HostName::parse("api.anthropic.com").unwrap();
        set.evaluate(
            &humanitl_rules::RequestKey::new(
                &host,
                &humanitl_core::Method::GET,
                "/api/hello",
                humanitl_core::Scheme::Https,
                443,
            ),
            jiff::Timestamp::now(),
            session,
        )
    }

    /// The connection checks of the agent stand in the bundled group of a
    /// session towards its own vendor, last and outside the passthrough
    /// (GitHub #360): a profile that blocks everything stops them. With a
    /// gateway, the cloud lock or another agent there is none.
    ///
    /// Mutation proof: the checks in front of `rest` in `BundledRules::all`
    /// turn the assertion on `llm-only` red.
    #[test]
    fn connection_checks_are_bundled_and_a_profile_that_blocks_wins() {
        use humanitl_core::rule::Action;

        let mut config = Config::default();
        "claude".clone_into(&mut config.agent.adapter);
        assert_eq!(hello(&config, &[]).action(), Action::Allow);
        let (rules, _) = bundled_rules(&config, &[], SessionId::new());
        assert_eq!(rules.passthrough().len(), 1, "only the inference");
        assert_eq!(rules.len(), rules.all().len());

        let home = tempfile::tempdir().expect("tempdir");
        let resolved = session_resolver(home.path())
            .resolve(&SessionRequest {
                profile: Some("llm-only".to_owned()),
                ..SessionRequest::default()
            })
            .expect("resolves");
        assert_eq!(hello(&config, &resolved.profiles).action(), Action::Block);

        let mut locked = config.clone();
        locked.llm.cloud = humanitl_config::LlmCloud::Block;
        assert_eq!(hello(&locked, &[]), humanitl_rules::Verdict::Default);
        let mut gateway = config.clone();
        gateway.llm.endpoint = Some(url::Url::parse("http://10.0.0.5:4000").unwrap());
        assert_eq!(hello(&gateway, &[]), humanitl_rules::Verdict::Default);
        assert_eq!(
            hello(&Config::default(), &[]),
            humanitl_rules::Verdict::Default
        );
    }

    #[test]
    fn an_ask_mode_that_is_not_one_is_refused() {
        assert_eq!(parse_ask_mode("").expect("empty is no wish"), None);
        assert_eq!(
            parse_ask_mode("TERMINAL").expect("case does not matter"),
            Some(AskMode::Terminal)
        );
        let diagnostic = parse_ask_mode("sometimes").expect_err("no such mode");
        assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
    }

    /// An endpoint saved after the daemon started reaches the next session
    /// and its passthrough rule, and a project directory saved after the start
    /// is the fallback of the next one (HUM-277). Without this a new endpoint
    /// would be held, and the old one would still pass.
    #[test]
    fn settings_saved_after_the_start_reach_the_next_session() {
        let home = tempfile::tempdir().expect("tempdir");
        let under_test = session_resolver(home.path());
        assert!(under_test.base().config.llm.endpoint.is_none());
        let project = home.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        // `config set` speichert den kanonischen Pfad; unter macOS liegt das
        // temporäre Verzeichnis hinter `/var` (HUM-312).
        let project = project.canonicalize().unwrap();

        crate::config_rpc::set(
            under_test.paths(),
            "llm.endpoint",
            "https://llm.example.net/api/v1/",
        )
        .expect("SetConfig writes");
        crate::config_rpc::set(
            under_test.paths(),
            "sandbox.work_dir",
            &project.display().to_string(),
        )
        .expect("SetConfig writes");

        let now = under_test.current().expect("the file resolves");
        assert_eq!(
            now.config.sandbox.work_dir.as_deref(),
            Some(project.as_path())
        );
        let resolved = under_test
            .resolve(&SessionRequest::default())
            .expect("resolves");
        assert_eq!(
            resolved.config.llm.endpoint.as_ref().map(url::Url::as_str),
            Some("https://llm.example.net/api/v1/")
        );
        let (rules, _) = bundled_rules(&resolved.config, &resolved.profiles, SessionId::new());
        let passthrough = rules.passthrough().first().expect("a passthrough rule");
        assert_eq!(passthrough.matcher.host.to_string(), "llm.example.net");
    }

    /// The passthrough rule of the next session follows the active model
    /// server (HUM-289): after a switch it names the new server's host and
    /// no longer the old one.
    #[test]
    fn the_passthrough_rule_follows_the_active_server() {
        let home = tempfile::tempdir().expect("tempdir");
        let under_test = session_resolver(home.path());
        let keys =
            humanitl_config::secret::KeyStore::for_paths(under_test.paths()).with_secret_tool(None);
        let servers = [
            ("home", "http://home.lan:11434/", false),
            ("cloud", "https://api.example.com/v1", true),
        ];
        for (name, endpoint, activate) in servers {
            crate::llm_servers::answer(
                under_test.paths(),
                &keys,
                &crate::llm_servers::OPEN,
                &crate::v1::LlmServersRequest {
                    op: Some(crate::v1::llm_servers_request::Op::Add(
                        crate::v1::llm_servers_request::Add {
                            name: name.to_owned(),
                            endpoint: endpoint.to_owned(),
                            models: Vec::new(),
                            activate,
                            local: false,
                        },
                    )),
                },
            )
            .expect("the server is saved");
        }
        let resolved = under_test
            .resolve(&SessionRequest::default())
            .expect("resolves");
        let (rules, _) = bundled_rules(&resolved.config, &resolved.profiles, SessionId::new());
        assert!(!rules.passthrough().is_empty(), "a passthrough rule");
        assert!(
            rules
                .passthrough()
                .iter()
                .all(|rule| rule.matcher.host.to_string() == "api.example.com")
        );
    }

    /// A resolver built from a hand-made configuration keeps it: a fresh
    /// resolution from its empty directories would silently replace it.
    #[test]
    fn a_fixed_resolver_keeps_its_configuration() {
        let home = tempfile::tempdir().expect("tempdir");
        let mut config = Config::default();
        config.llm.endpoint = Some(url::Url::parse("https://fixed.example/v1").unwrap());
        let paths = Paths::new(Env::from_pairs([(
            "XDG_CONFIG_HOME",
            home.path().join("cfg").display().to_string(),
        )]));
        let fixed = SessionResolver::for_config(paths, config);
        assert_eq!(
            fixed.current().expect("fixed").config.llm.endpoint,
            fixed.base().config.llm.endpoint
        );
    }

    /// `sandbox.min_isolation` from the start raises the floor of the
    /// session and never lowers it (HUM-489): `kernel` over the default
    /// makes `auto` end with `SANDBOX_035`, and `policy` under a `namespaces`
    /// from `config.toml` leaves `namespaces` with its origin in place.
    ///
    /// Mutation proof: without the key in [`SESSION_OVERRIDE_KEYS`] the first
    /// start is `CONFIG_003`; with the topmost value instead of the strictest
    /// in `humanitl_config::load` the second resolves to `policy`.
    #[test]
    fn a_session_floor_only_raises() {
        use humanitl_config::{MinIsolation, Origin};

        let home = tempfile::tempdir().expect("tempdir");
        let under_test = session_resolver(home.path());
        let floor = |value: &str| SessionRequest {
            overrides: vec![(
                super::SANDBOX_MIN_ISOLATION_KEY.to_owned(),
                value.to_owned(),
            )],
            ..SessionRequest::default()
        };

        let raised = under_test.resolve(&floor("kernel")).expect("resolves");
        assert_eq!(raised.config.sandbox.min_isolation, MinIsolation::Kernel);
        assert_eq!(raised.origin("sandbox.min_isolation"), Some(&Origin::Cli));
        let refused = humanitl_sandbox::choose_backend(
            &raised.config.sandbox,
            humanitl_sandbox::AUTO_BACKEND,
        )
        .expect_err("auto never reaches the kernel level");
        assert_eq!(refused.code.as_str(), "SANDBOX_035", "{}", refused.why);

        let config = under_test.paths().config_path();
        std::fs::create_dir_all(config.parent().expect("a directory")).expect("mkdir");
        std::fs::write(&config, "[sandbox]\nmin_isolation = \"namespaces\"\n").expect("write");
        let kept = under_test.resolve(&floor("policy")).expect("resolves");
        assert_eq!(kept.config.sandbox.min_isolation, MinIsolation::Namespaces);
        assert_eq!(
            kept.origin("sandbox.min_isolation"),
            Some(&Origin::Global),
            "the origin names the layer of the strictest value"
        );
    }

    /// Ein `agent.command` aus `config.toml` gehörte zum Agenten jener Ebene;
    /// wählt eine höhere Ebene den Adapter (der Start, die Projektwahl),
    /// startet dessen eigenes Programm (#8). Aus derselben Ebene bleiben beide
    /// zusammen.
    ///
    /// Mutation proof: without `command_follows_the_agent` the session keeps
    /// `/opt/mypi` under the adapter `claude`; with the rule limited to an
    /// adapter from the start (`Origin::Cli`), the project-choice case keeps
    /// it under `pi`.
    #[test]
    fn the_agent_of_a_start_runs_its_own_program() {
        let home = tempfile::tempdir().expect("tempdir");
        let under_test = session_resolver(home.path());
        let config = under_test.paths().config_path();
        std::fs::create_dir_all(config.parent().expect("a directory")).expect("mkdir");
        std::fs::write(&config, "[agent]\ncommand = [\"/opt/mypi\"]\n").expect("write");

        let started = under_test
            .resolve(&SessionRequest {
                overrides: vec![(super::AGENT_ADAPTER_KEY.to_owned(), "claude".to_owned())],
                ..SessionRequest::default()
            })
            .expect("resolves");
        assert_eq!(started.config.agent.adapter, "claude");
        assert_eq!(started.config.agent.command, None, "the adapter's default");
        let program = humanitl_sandbox::AdapterRegistry::builtin()
            .get(&started.config.agent.adapter)
            .map(humanitl_sandbox::AgentAdapter::program);
        assert_eq!(program, Some("claude"));

        let planned = under_test
            .resolve_plan(
                None,
                None,
                None,
                None,
                &[(super::AGENT_ADAPTER_KEY.to_owned(), "claude".to_owned())],
                None,
            )
            .expect("resolves");
        assert_eq!(
            planned.config.agent.command, None,
            "the preview as the start"
        );

        let without = under_test
            .resolve(&SessionRequest::default())
            .expect("resolves");
        assert_eq!(
            without.config.agent.command,
            Some(vec!["/opt/mypi".to_owned()]),
            "without a word the configured command stays"
        );

        // Die Projektwahl wählt `pi` über einem Befehl aus `config.toml`:
        // auch ohne Wort im Start das Vorgabeprogramm von `pi`.
        let chosen = under_test
            .resolve(&SessionRequest {
                project_choice: Some(
                    humanitl_config::ProjectChoice::from_pairs([("agent.adapter", "pi")])
                        .expect("a choice"),
                ),
                ..SessionRequest::default()
            })
            .expect("resolves");
        assert_eq!(chosen.config.agent.adapter, "pi");
        assert_eq!(
            chosen.config.agent.command, None,
            "the choice's adapter default"
        );

        // Gegenprobe: Adapter und Befehl aus derselben Ebene bleiben zusammen.
        std::fs::write(
            &config,
            "[agent]\nadapter = \"pi\"\ncommand = [\"/opt/mypi\"]\n",
        )
        .expect("write");
        let together = under_test
            .resolve(&SessionRequest::default())
            .expect("resolves");
        assert_eq!(together.config.agent.adapter, "pi");
        assert_eq!(
            together.config.agent.command,
            Some(vec!["/opt/mypi".to_owned()]),
            "a command of the adapter's own layer stays"
        );
    }

    /// `agent.adapter` über den Start wählt den Agenten dieser Sitzung (#8),
    /// über der Projektwahl, die ihn sonst bestimmt (HUM-532), und über
    /// `config.toml`.
    ///
    /// Mutation proof: without the key in `SESSION_OVERRIDE_KEYS` this is
    /// `CONFIG_003`; with the session values below the project choice the
    /// adapter stays `pi`.
    #[test]
    fn the_agent_of_a_start_outranks_the_project_choice() {
        use humanitl_config::{Origin, ProjectChoice};

        let home = tempfile::tempdir().expect("tempdir");
        let under_test = session_resolver(home.path());
        let config = under_test.paths().config_path();
        std::fs::create_dir_all(config.parent().expect("a directory")).expect("mkdir");
        std::fs::write(&config, "[agent]\nadapter = \"codex\"\n").expect("write");
        let choice = ProjectChoice::from_pairs([("agent.adapter", "pi")]).expect("a choice");

        let chosen = under_test
            .resolve(&SessionRequest {
                project_choice: Some(choice.clone()),
                ..SessionRequest::default()
            })
            .expect("resolves");
        assert_eq!(chosen.config.agent.adapter, "pi");

        let started = under_test
            .resolve(&SessionRequest {
                overrides: vec![(super::AGENT_ADAPTER_KEY.to_owned(), "claude".to_owned())],
                project_choice: Some(choice),
                ..SessionRequest::default()
            })
            .expect("resolves");
        assert_eq!(started.config.agent.adapter, "claude");
        assert_eq!(started.origin("agent.adapter"), Some(&Origin::Cli));
    }
}
