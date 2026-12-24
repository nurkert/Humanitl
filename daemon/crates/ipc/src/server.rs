//! Der echte gRPC-Dienst über Registry und Halte-Warteschlange (HUM-018).
//!
//! [`IpcServer`] ist die Oberfläche, die Sprint 1 braucht: `GetInfo`,
//! `Subscribe`, `Decide`, `ListFlows`. Jede weitere RPC des Vertrags antwortet
//! mit `UNIMPLEMENTED` und nennt das Issue, das sie bringt — ein leerer
//! Erfolg wäre schlimmer als ein klarer Fehler, weil ein Client ihn für eine
//! Antwort hielte.
//!
//! # Warum hier tonic steht und nicht [`DaemonApi`](crate::DaemonApi)
//!
//! Der Fake benutzt den generischen Dienst [`DaemonService`](crate::DaemonService)
//! über dem Port [`DaemonApi`](crate::DaemonApi). Dieser Dienst kann das nicht:
//! der Port hat für Ströme und für `GetInfo`/`Doctor` keinen Fehlerweg, und
//! genau den braucht `UNIMPLEMENTED`. Der echte Dienst erfüllt deshalb den
//! erzeugten tonic-Trait selbst. Die Token-Prüfung bleibt trotzdem an einer
//! Stelle: sie liegt in [`crate::auth`] und hängt hier als Interceptor vor
//! jeder RPC, damit kein Endpunkt vergessen werden kann.
//!
//! # Zustand
//!
//! Alles im Speicher, nichts persistent (der Recorder kommt mit HUM-026). Der
//! Dienst hält keinen eigenen Zustand: er liest die
//! [`FlowRegistry`] und entscheidet über die
//! [`HoldQueue`]. Beide teilen sich einen einzigen
//! Rundfunk-Kanal; der Dienst öffnet keinen zweiten, sondern nimmt die
//! Registry der Warteschlange ([`HoldQueue::registry`]).

use std::fs::Permissions;
use std::future::Future;
use std::net::Ipv4Addr;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use bytes::Bytes;
use dashmap::DashMap;
use humanitl_audit::RecordKind;
use humanitl_audit::kinds::LlmDiscover;
use humanitl_audit_log::AuditHandle;
use humanitl_config::Config;
use humanitl_config::secret::{ApiKey, KeyRef, KeyStore};
use humanitl_core::diagnostics::codes;
use humanitl_core::ids::SandboxId;
use humanitl_core::{
    BodyRef, Decision, DecisionSource, Diagnostic, FixAction, FlowEvent, FlowId, FlowState,
    HostName, SessionId, Severity,
};
use humanitl_proxy::egress::Egress;
use humanitl_proxy::hold::NotHeld;
use humanitl_proxy::rules_store::RulesStore;
use humanitl_proxy::{
    CONNECT_TIMEOUT, ClientTls, Direct, FlowFilter, FlowRegistry, HoldQueue, LlmProbe, Resolver,
    ResolverPort, Scan, SelfUpdate, Subnet, UpdateSource, Upstream,
};
use humanitl_recorder::{
    Cursor, CursorKey, Dir, FlowDetail as RecordedDetail, FlowQuery, Recorder, SortKey,
};
use humanitl_sandbox::doctor::Probe as DoctorProbe;
use tokio::net::UnixListener;
use tokio::sync::oneshot;
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tokio_stream::wrappers::{BroadcastStream, UnixListenerStream};
use tonic::transport::Server;
use tonic::{Request, Response, Status};
use zeroize::Zeroizing;

use crate::audit::AuditService;
use crate::domains::DomainTable;
use crate::rules::RulesService;
use crate::sandbox::SandboxService;
use crate::server_stub::{BoxStream, diagnostic_to_status};
use crate::{
    PROTO_MAJOR, PROTO_MINOR, auth, config_rpc, convert, llm_key, llm_servers, rules, v1, validate,
};

/// Was dieser Daemon in M1 kann.
///
/// Die Liste ist eine Zusage, keine Absichtserklärung: `findings.regex` fehlt,
/// solange die zugehörige RPC `UNIMPLEMENTED` liefert (HUM-025). Ein Client,
/// der danach schaltet, soll nicht in einen Fehler laufen. `sandbox.run` und
/// sein alter Name kommen erst mit
/// [`IpcServer::with_sandbox`] dazu, also genau dann, wenn dieser Daemon
/// wirklich eine Sandbox planen und starten kann (HUM-040, HUM-376).
pub const CAPABILITIES: &[&str] = &["hold", "proxy.h1", crate::status::CAPABILITY];

/// Vorgabe für `ListFlowsRequest.limit`, wie im Vertrag beschrieben.
pub const DEFAULT_PAGE_LIMIT: usize = 200;

/// Obergrenze für `ListFlowsRequest.limit`, wie im Vertrag beschrieben.
pub const MAX_PAGE_LIMIT: u32 = 1000;

/// So viele Bytes trägt ein Stück eines Bodys über die Leitung (`GetBody`).
///
/// Groß genug, damit ein Body von einigen Megabyte nicht in tausend Nachrichten
/// zerfällt, klein genug, damit der erste Teil sofort beim Client ist. Die
/// Zahl steht in [`crate::body`], weil der Fake dieselbe braucht.
pub use crate::body::BODY_CHUNK_BYTES;

/// So lange darf eine offene Verbindung den Abbau nach dem Signal aufhalten.
///
/// Nach `SIGTERM` nimmt der Dienst nichts Neues mehr an und lässt laufende
/// Aufrufe zu Ende gehen. Ohne Frist hinge er an einem Client, der seine
/// Verbindung offen lässt — `systemctl stop humanitld` würde dann warten, bis
/// die Oberfläche sich schließt. Nach dieser Frist endet der Dienst, und
/// Socket und Token verschwinden in jedem Fall.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Der gRPC-Dienst des echten Daemons.
///
/// Billig zu bauen und an eine Laufzeit zu hängen; alles Geteilte liegt hinter
/// `Arc`.
#[derive(Debug)]
pub struct IpcServer {
    registry: Arc<FlowRegistry>,
    queue: Arc<HoldQueue>,
    info: v1::Info,
    body_cap_bytes: u64,
    /// `limits.preview_cap_bytes` und `limits.max_decompress_ratio`: das
    /// Budget, mit dem `GetBody` einen Body für `decoded = true` entpackt.
    /// Dasselbe wie beim Scan, damit ein Rumpf, den die Detektoren gesehen
    /// haben, in der Oberfläche genauso weit reicht (HUM-119).
    decode_cap_bytes: usize,
    max_decompress_ratio: u32,
    rules: Option<RulesService>,
    recorder: Option<Recorder>,
    domains: Option<Arc<DomainTable>>,
    /// Die host-seitige Probe des LLM-Endpunkts (HUM-039).
    ///
    /// Sie hängt am Dienst und nicht am Proxy, weil sie nichts mit einem Fluss
    /// zu tun hat: Sie beantwortet eine Frage, die ein Mensch im Setup stellt,
    /// bevor überhaupt eine Sandbox läuft. `None` nur, wenn sich der
    /// Verbindungsstapel aus der Konfiguration nicht bauen ließ; der Grund
    /// steht dann in `llm_probe_error` und geht als Antwort an den Aufrufer,
    /// statt still zu verschwinden.
    llm_probe: Option<Arc<LlmProbe>>,
    /// Netz und Signatur der Updates (HUM-382); `None`, wenn der Stapel
    /// nicht gebaut werden konnte.
    self_update: Option<Arc<SelfUpdate>>,
    /// Was der Daemon über Updates weiß, und wo er läuft.
    updates: Arc<UpdateSetup>,
    llm_probe_error: Option<Diagnostic>,
    /// Die Sandbox dieser Sitzung: Einhängungen, Umgebung, Kommandozeile,
    /// Start und Stopp (HUM-040). `None` in einem Daemon, der ohne Sandbox
    /// läuft; `Sandbox` antwortet dann mit `IPC_006` statt mit einer
    /// erfundenen Momentaufnahme.
    sandbox: Option<SandboxService>,
    /// Wohin Regeländerungen und Netzsuchen als Audit-Records gehen (HUM-050).
    /// `None` im Fake und in Tests ohne Audit-Log.
    audit: Option<AuditHandle>,
    /// Wer die `Audit`-RPC beantwortet (HUM-156). `None` in einem Daemon ohne
    /// Audit-Log; `Audit` antwortet dann mit `IPC_006` wie der Fake, statt
    /// eine leere, heile Kette zu behaupten.
    audit_log: Option<AuditService>,
    /// Woraus `Doctor` seinen Bericht baut (HUM-075).
    doctor: DoctorSetup,
    /// Das Gedächtnis der Suche der Sandbox-Backends, geteilt von `Doctor`
    /// und `SandboxBackends` (HUM-502): Die Backends suchen nebeneinander,
    /// ein Ergebnis gilt kurz, und eine Suche, die über die Frist des
    /// Aufrufers hinaus läuft, endet im Hintergrund für die nächste Antwort.
    searches: humanitl_sandbox::BackendSearches,
    /// Die letzte Messung der Stufen für `Onboarding` (GitHub #237): Die
    /// leichte Form, mit der ein Client während eines Laufs nachfragt, nimmt
    /// sie, statt die Backends neu zu suchen.
    onboarding_levels: crate::onboarding::LastLevels,
    bodies: BodyIndex,
    /// Wo der Zugangsschlüssel des Modells liegt (HUM-140). `None` heißt:
    /// der Speicher der Pfade dieses Dienstes ([`KeyStore::for_paths`]);
    /// Tests setzen eine Attrappe ein.
    keys: Option<KeyStore>,
    /// Die Pause des Abfangens dieser Sitzung (HUM-407). Nur dieser Dienst
    /// setzt sie, also nur ein Client am Socket des Daemons; `None` in einem
    /// Daemon ohne Proxy-Sitzung, und `Intercept` antwortet dann `IPC_006`.
    intercept: Option<Arc<humanitl_core::InterceptPause>>,
    /// Der Weg hinaus des Verkehrs des Agenten seit dem Start des Daemons
    /// (HUM-511): direkt, oder über `egress.proxy`.
    egress: v1::EgressRoute,
    /// Die Änderungen der Konfiguration für `FlowEvent.config_changed`
    /// (HUM-534).
    config_events: crate::config_events::ConfigEvents,
    /// Die Bitten von `humanitl app` an die verbundene Desktop-App
    /// (HUM-539, `Projects.open_in_app`).
    app_requests: crate::app_requests::AppRequests,
    /// Die Sperren einer Firmenvorgabe; `None` heißt die Vorgabe an den
    /// Pfaden dieses Dienstes ([`humanitl_config::PolicyLocks::of_policy`]).
    /// Tests setzen eine.
    policy_locks: Option<humanitl_config::PolicyLocks>,
    /// Das Gedächtnis der RPC `Sessions` (GitHub #144): `revision` und die
    /// Zählung der Schichten, für jeden Abonnenten dieselben.
    status: crate::status::StatusService,
    /// Wann zuletzt ein Abonnent hinter den Ereignisstrom fiel (`LIMIT_006`),
    /// für die Probleme des Hintergrunddiensts.
    lags: Arc<LagRecord>,
    /// Was die Anfragen jeder Sitzung ergaben, unabhängig davon, wie lange
    /// die Registry sie behält (GitHub #144).
    ledger: Arc<crate::status::outcomes::Ledger>,
    /// Die festgelegten Uhrzeiten der Fristen (GitHub #144).
    deadlines: Arc<crate::status::outcomes::Deadlines>,
    /// Versionsprüfung und automatisches Update isoliert installierter
    /// Agenten (GitHub #203): eine Prüfung zur Zeit, und im Test eine
    /// Stellvertreter-Adresse statt der Anbieter und ein Stellvertreter des
    /// Wartungslaufs.
    agent_updates: AgentUpdateSetup,
}

/// Woraus [`crate::agent_updates::AgentUpdates`] gebaut wird (GitHub #203).
#[derive(Clone, Default)]
struct AgentUpdateSetup {
    gates: Arc<crate::agent_updates::Gates>,
    base: Option<url::Url>,
    runner: Option<crate::agent_updates::Runner>,
}

impl std::fmt::Debug for AgentUpdateSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentUpdateSetup")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

/// Wann zuletzt ein Abonnent hinter den Ereignisstrom fiel (GitHub #144).
#[derive(Debug, Default)]
struct LagRecord {
    /// Sekunden seit 1970; 0, solange keiner fiel.
    last: std::sync::atomic::AtomicU64,
    /// Wie viele Ereignisse dabei zusammen fehlten.
    dropped: std::sync::atomic::AtomicU64,
}

impl LagRecord {
    /// So lange gilt ein übergelaufener Puffer als Problem.
    const RECENT: Duration = Duration::from_secs(60);

    fn note(&self, dropped: u64) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        self.last.store(now, std::sync::atomic::Ordering::Relaxed);
        self.dropped
            .fetch_add(dropped, std::sync::atomic::Ordering::Relaxed);
    }

    /// `LIMIT_006`, wenn in der letzten Minute ein Abonnent zurückfiel.
    fn problem(&self) -> Option<Diagnostic> {
        let last = self.last.load(std::sync::atomic::Ordering::Relaxed);
        if last == 0 {
            return None;
        }
        let at = std::time::UNIX_EPOCH + Duration::from_secs(last);
        let recent = std::time::SystemTime::now()
            .duration_since(at)
            .map_or(true, |since| since < Self::RECENT);
        recent.then(|| {
            Diagnostic::builder(codes::LIMIT_006, Severity::Warning)
                .why(format!(
                    "a client fell behind the event stream within the last minute and reloads; {} \
                     events were dropped for it so far (limits.event_buffer)",
                    self.dropped.load(std::sync::atomic::Ordering::Relaxed)
                ))
                .build()
        })
    }
}

/// Woraus der Update-RPC liest (HUM-382).
#[derive(Debug)]
struct UpdateSetup {
    /// Der Stand: letzte Antwort, letzter Versuch, ein laufendes `Apply`.
    updater: crate::update::Updater,
    /// Der Pfad des Daemons, aus dem [`crate::update::detect`] den Weg liest.
    exe: std::path::PathBuf,
    /// Der Rechner, im Test ein Baum unter einem Wegwerf-Verzeichnis.
    host: crate::update::Host,
}

/// Was der Doctor über diese Installation wissen muss.
///
/// Drei Werte aus der Konfiguration und die Pfade dieses Prozesses. Sie liegen
/// hier und nicht in der Prüfung, weil die Prüfung nichts über Konfiguration
/// wissen soll: Sie liest die Maschine, und wonach sie sucht, sagt ihr der,
/// der sie ruft.
#[derive(Debug, Clone)]
struct DoctorSetup {
    /// Die Pfade und die Umgebung dieses Daemons.
    paths: humanitl_config::Paths,
    /// `agent.adapter`.
    adapter: String,
    /// Das erste Wort von `agent.command`, wenn es die Kommandozeile ersetzt.
    agent_command: Option<String>,
    /// `llm.endpoint`, als Text.
    llm_endpoint: Option<String>,
    /// Die Befunde der letzten Ladung; darunter der eines `llm.endpoint`,
    /// den sie beiseitegelegt hat (HUM-283).
    load_diagnostics: Vec<Diagnostic>,
}

impl DoctorSetup {
    /// The same setup with the configuration as it stands on disk now
    /// (HUM-277).
    ///
    /// The values above are those of the daemon's start; after `SetConfig`
    /// the `llm` line still said "llm.endpoint is not set" until the daemon
    /// restarted. Only when the configuration cannot be resolved do the start
    /// values stay. Blocking: it reads files.
    fn refreshed(mut self) -> Self {
        if let Ok(now) = humanitl_config::resolve(
            &humanitl_config::ProfileSelection::default(),
            None,
            self.paths.env(),
            &[],
        ) {
            // `depot` für einen Agenten ohne Rezept: ein Hinweis beim Laden
            // (HUM-518).
            let notices = humanitl_sandbox::agent::depot::load_notices(&now.config);
            self.adapter = now.config.agent.adapter;
            self.agent_command = now
                .config
                .agent
                .command
                .and_then(|words| words.into_iter().next());
            self.llm_endpoint = now.config.llm.endpoint.as_ref().map(ToString::to_string);
            self.load_diagnostics = now.diagnostics;
            self.load_diagnostics.extend(notices);
        }
        self
    }

    /// Was der Daemon über den Endpunkt des Sprachmodells sagen darf.
    ///
    /// Nie mehr als „er steht in der Konfiguration": Gemessen wird er über
    /// `ProbeLlm`, auf ausdrücklichen Wunsch eines Menschen.
    fn llm_facts(&self) -> humanitl_sandbox::doctor::LlmFacts {
        humanitl_sandbox::doctor::LlmFacts::from_config(
            self.llm_endpoint.clone(),
            &self.load_diagnostics,
            humanitl_sandbox::doctor::PROBE_LLM_COMMAND,
        )
    }
}

/// Wo ein Body liegt, den dieser Dienst schon einmal ausgeliefert hat.
///
/// `GetBody` bekommt nur einen [`v1::BodyRef`], also Prüfsumme und Größe. Ein
/// großer Body steht damit fest: Er liegt unter seiner Prüfsumme im
/// Blob-Speicher. Ein kleiner steht als Spalte in der Zeile seiner Nachricht,
/// und die findet man ohne Flow und Richtung nicht wieder — die Aufzeichnung
/// kennt keinen Weg von der Prüfsumme zur Nachricht (siehe Bericht zu
/// HUM-026).
///
/// Deshalb merkt sich der Dienst beim Ausliefern eines `FlowDetail`, zu
/// welchem Flow und welcher Richtung jede Prüfsumme gehört. Der Weg des
/// Klienten ist ohnehin `GetFlow` und dann `GetBody`: Vorher kennt er keinen
/// [`v1::BodyRef`], den er verlangen könnte. Gespeichert werden nur die
/// Kennungen, nie Inhalt; ein Eintrag kostet gut fünfzig Bytes.
type BodyIndex = DashMap<[u8; 32], (FlowId, Dir)>;

impl IpcServer {
    /// Der Dienst über einer Warteschlange und ihrer Registry.
    ///
    /// Die Registry kommt aus [`HoldQueue::registry`]: Warteschlange und
    /// Verzeichnis teilen sich einen Rundfunk-Kanal, und ein zweiter Kanal
    /// würde die Reihenfolge der Ereignisse je Flow zerreißen (HUM-016).
    #[must_use]
    pub fn new(queue: Arc<HoldQueue>, config: &Config, session: Option<SessionId>) -> Self {
        let registry = Arc::clone(queue.registry());
        let self_update = build_self_update(config, UpdateSource::github())
            .inspect_err(|diagnostic| {
                tracing::warn!(
                    code = %diagnostic.code,
                    why = %diagnostic.why,
                    "updates are not available in this background service"
                );
            })
            .ok()
            .map(Arc::new);
        let probe = build_llm_probe(config).map(Arc::new);
        if let Err(diagnostic) = probe.as_ref() {
            tracing::warn!(
                code = %diagnostic.code,
                why = %diagnostic.why,
                "the LLM endpoint probe is not available in this background service"
            );
        }
        let server = Self {
            registry,
            queue,
            info: v1::Info {
                daemon_version: env!("CARGO_PKG_VERSION").to_owned(),
                proto_major: PROTO_MAJOR,
                proto_minor: PROTO_MINOR,
                capabilities: CAPABILITIES
                    .iter()
                    .map(|name| (*name).to_owned())
                    // Updates von Humanitl selbst (HUM-382): ein Client fragt,
                    // bevor er den Hinweis und die Einstellung zeigt.
                    .chain(self_update.is_some().then(|| "update".to_owned()))
                    .collect(),
                session_id: session.map(|id| id.to_string()).unwrap_or_default(),
                // Erst `get_info` trägt den Stand der Pause ein, so wie er
                // in diesem Augenblick gilt.
                intercept: None,
            },
            body_cap_bytes: config.limits.hold_body_cap_bytes,
            decode_cap_bytes: usize::try_from(config.limits.preview_cap_bytes)
                .unwrap_or(usize::MAX),
            max_decompress_ratio: config.limits.max_decompress_ratio,
            rules: None,
            recorder: None,
            domains: None,
            llm_probe: probe.as_ref().ok().map(Arc::clone),
            llm_probe_error: probe.err(),
            self_update,
            updates: Arc::new(UpdateSetup {
                updater: crate::update::Updater::new(env!("CARGO_PKG_VERSION")),
                exe: std::env::current_exe().unwrap_or_default(),
                host: crate::update::Host::this(),
            }),
            sandbox: None,
            audit: None,
            audit_log: None,
            doctor: DoctorSetup {
                paths: humanitl_config::Paths::from_process(),
                adapter: config.agent.adapter.clone(),
                agent_command: config
                    .agent
                    .command
                    .as_ref()
                    .and_then(|words| words.first())
                    .cloned(),
                llm_endpoint: config.llm.endpoint.as_ref().map(ToString::to_string),
                load_diagnostics: Vec::new(),
            },
            searches: humanitl_sandbox::BackendSearches::new(),
            onboarding_levels: crate::onboarding::LastLevels::new(),
            bodies: BodyIndex::new(),
            keys: None,
            intercept: None,
            egress: crate::egress::route(&config.egress),
            config_events: crate::config_events::ConfigEvents::new(),
            app_requests: crate::app_requests::AppRequests::new(),
            policy_locks: None,
            status: crate::status::StatusService::new(),
            lags: Arc::new(LagRecord::default()),
            ledger: Arc::default(),
            deadlines: Arc::default(),
            agent_updates: AgentUpdateSetup::default(),
        };
        feed_ledger(&server.registry, Arc::clone(&server.ledger));
        server
    }

    /// Derselbe Dienst mit diesen Sperren einer Firmenvorgabe (HUM-534); für
    /// Tests, bis es die Vorgabedatei gibt.
    #[must_use]
    pub fn with_policy_locks(mut self, locks: humanitl_config::PolicyLocks) -> Self {
        self.policy_locks = Some(locks);
        self
    }

    /// Der Sender von `FlowEvent.config_changed` (HUM-534); der Daemon hängt
    /// an ihn die Beobachtung von `config.toml`
    /// ([`crate::config_events::watch_file`]).
    #[must_use]
    pub fn config_events(&self) -> crate::config_events::ConfigEvents {
        self.config_events.clone()
    }

    /// Beobachtet die `config.toml` dieses Dienstes und meldet jede Änderung
    /// auf der Platte als `FlowEvent.config_changed` (HUM-534); etwa
    /// `humanitl config set`, das die Datei selbst schreibt. Läuft, bis der
    /// Rückgabewert abgebrochen wird oder die Laufzeit endet.
    #[must_use]
    pub fn watch_config_file(&self) -> tokio::task::JoinHandle<()> {
        crate::config_events::watch_file(
            self.config_events.clone(),
            self.doctor.paths.config_path(),
        )
    }

    /// Die Sperren einer Firmenvorgabe, gesetzt oder aus den Pfaden.
    fn policy_locks(&self) -> humanitl_config::PolicyLocks {
        self.policy_locks
            .clone()
            .unwrap_or_else(|| humanitl_config::PolicyLocks::of_policy(&self.doctor.paths))
    }

    /// Derselbe Dienst mit diesem Speicher für den Zugangsschlüssel; für
    /// Tests, die den Schlüsselbund des Menschen nicht anfassen dürfen.
    #[must_use]
    pub fn with_key_store(mut self, keys: KeyStore) -> Self {
        self.keys = Some(keys);
        self
    }

    /// Die Sperre der Quelle der Agenten (HUM-518): die des Dienstes der
    /// Sandbox, sonst die der Vorgabe an diesen Pfaden.
    /// Woraus `Projects` antwortet (HUM-532).
    ///
    /// `deadline` is the caller's (`grpc-timeout`): a start proposal waits
    /// for the backend search at most until then (HUM-502, HUM-536).
    fn projects_context(&self, deadline: Option<Instant>) -> crate::projects::Context {
        crate::projects::Context {
            recorder: self.recorder.clone(),
            paths: self.doctor.paths.clone(),
            locks: self.policy_locks(),
            activity: self
                .sandbox
                .as_ref()
                .and_then(SandboxService::project_activity),
            sandbox: self.sandbox.clone(),
            audit: self.audit.clone(),
            proposal: crate::projects::proposal::Ports {
                backends: crate::projects::proposal::BackendFacts::Searches {
                    searches: self.searches.clone(),
                    deadline,
                },
                source_lock: self.source_lock(),
            },
        }
    }

    fn source_lock(&self) -> humanitl_config::agents::SourceLock {
        self.sandbox.as_ref().map_or_else(
            || humanitl_config::agents::SourceLock::of_policy(&self.doctor.paths),
            SandboxService::source_lock,
        )
    }

    /// Der Speicher des Zugangsschlüssels, gesetzt oder aus den Pfaden.
    fn key_store(&self) -> KeyStore {
        self.keys
            .clone()
            .unwrap_or_else(|| KeyStore::for_paths(&self.doctor.paths))
    }

    /// Der Schlüssel der verschlüsselten Zugangsdateien (HUM-523): der des
    /// Sandbox-Dienstes, damit Start, Rückschrift und Umschalten denselben
    /// Speicher teilen; ohne Dienst einer aus [`Self::key_store`].
    fn credential_keys(&self) -> humanitl_sandbox::agent::depot::seal::CredentialKeys {
        self.sandbox.as_ref().map_or_else(
            || {
                humanitl_sandbox::agent::depot::seal::CredentialKeys::new(self.key_store())
                    .with_setting(crate::agents::setting(&self.doctor.paths))
            },
            SandboxService::credential_keys,
        )
    }

    /// Der Schlüssel, den eine Probe mitschickt (HUM-140).
    ///
    /// Ein Schlüssel im Auftrag geht an genau den Endpunkt des Auftrags: Der
    /// Mensch hat ihn eben eingetippt, und gespeichert wird er hier nicht. Der
    /// hinterlegte geht nur an einen Endpunkt mit derselben Herkunft wie
    /// `llm.endpoint`, also wie der aktive Server; ein Client, der einen
    /// anderen Host nennt, bekommt die Probe ohne Schlüssel, und `key_sent`
    /// sagt es. Nennt der Auftrag einen gespeicherten Server (`server`,
    /// HUM-289), gilt dasselbe mit dessen Endpunkt und dessen Schlüssel: Ein
    /// Schlüssel geht nie an die Herkunft eines anderen Servers.
    ///
    /// # Errors
    ///
    /// `CONFIG_020` für einen Schlüssel im Auftrag, der keiner ist,
    /// `CONFIG_021` für einen Server, den es nicht gibt, und `LLM_009`, wenn
    /// der hinterlegte Schlüssel verlangt, aber nicht zu holen ist.
    async fn probe_key(
        &self,
        endpoint: &url::Url,
        typed: &str,
        use_stored_key: bool,
        server: &str,
    ) -> Result<Option<ApiKey>, Diagnostic> {
        if !typed.is_empty() {
            return ApiKey::from_pasted(typed).map(Some);
        }
        if !use_stored_key {
            return Ok(None);
        }
        let paths = self.doctor.paths.clone();
        let keys = self.key_store();
        let endpoint = endpoint.clone();
        let server = server.trim().to_owned();
        tokio::task::spawn_blocking(move || {
            let Ok(resolved) = humanitl_config::resolve(
                &humanitl_config::ProfileSelection::default(),
                None,
                paths.env(),
                &[],
            ) else {
                return Ok(None);
            };
            let llm = resolved.config.llm;
            // Welcher Endpunkt und welcher Verweis zusammengehören: ohne
            // Namen der Server, den diese Auflösung wählt (`llm.server` aus
            // `config.toml` oder dem Profil `default`, sonst der aktive; die
            // flachen Schlüssel sind seine Ansicht, HUM-400), mit Namen
            // genau dieser Eintrag. Eine Datei ohne
            // Einträge kennt nur den abgeleiteten Server `default`.
            let (configured, reference) = if server.is_empty()
                || (llm.servers.is_empty() && server == humanitl_config::servers::MIGRATED_NAME)
            {
                // Dieselbe Regel wie beim Start (HUM-289): Der Verweis wirkt
                // nur mit dem Endpunkt desselben Eintrags.
                if !llm.key_goes_with_endpoint() {
                    return Ok(None);
                }
                (llm.endpoint, llm.api_key_ref)
            } else {
                let Some(entry) = llm.servers.get(&server) else {
                    return Err(Diagnostic::builder(
                        humanitl_core::diagnostics::codes::CONFIG_021,
                        humanitl_core::Severity::Error,
                    )
                    .why(format!(
                        "the probe sent no key: there is no server named {server}"
                    ))
                    .fix(humanitl_core::FixAction::CopyCommand(
                        "humanitl llm server ls".to_owned(),
                    ))
                    .build());
                };
                // Ein Verweis, den ein anderer Eintrag auch trägt, wirkt für
                // keinen (HUM-289, Review C).
                let shared = llm
                    .servers
                    .values()
                    .filter(|other| {
                        other.api_key_ref.is_some() && other.api_key_ref == entry.api_key_ref
                    })
                    .count()
                    > 1;
                let endpoint = entry
                    .endpoint
                    .as_deref()
                    .and_then(|text| url::Url::parse(text).ok());
                (endpoint, entry.api_key_ref.clone().filter(|_| !shared))
            };
            let same_origin = configured
                .as_ref()
                .is_some_and(|configured| configured.origin() == endpoint.origin());
            let key_ref = reference.as_deref().and_then(KeyRef::parse);
            match key_ref {
                // Eine Probe öffnet nie ein Fenster des Schlüsselbunds (GitHub
                // #334).
                Some(key_ref) if same_origin => keys.lookup_without_window(&key_ref).map(Some),
                _ => Ok(None),
            }
        })
        .await
        .unwrap_or_else(|error| Err(unfinished("ProbeLlm", &error)))
    }

    /// Derselbe Dienst über einer Warteschlange, in der nie etwas hängt.
    ///
    /// Für einen Aufrufer, der nur aus der Aufzeichnung antwortet — `GetFlow`,
    /// `GetBody`, `ListFlows` — und keinen laufenden Proxy hat. Die
    /// Warteschlange gehört sonst dem Proxy, und ohne ihn gibt es nichts zu
    /// halten. Sie steht hier, damit ein solcher Aufrufer sie nicht selbst
    /// bauen und dafür `humanitl-proxy` kennen muss: Die Kopplung an dieses
    /// Crate wächst nicht mehr (`tools/coupling-baseline.toml`, HUM-145).
    #[must_use]
    pub fn over_the_recording(config: &Config, session: Option<SessionId>) -> Self {
        let registry = Arc::new(FlowRegistry::new(&config.limits));
        let queue = Arc::new(HoldQueue::with_registry(&config.limits, registry));
        Self::new(queue, config, session)
    }

    /// Derselbe Dienst über der Sandbox dieser Sitzung (HUM-040).
    ///
    /// Mit ihr beantwortet `Sandbox` die Momentaufnahme aus dem Profil, das
    /// auch startet, und startet und stoppt sie. Ohne sie bleibt es bei
    /// `IPC_006`: ein Daemon, der keine Sandbox hat, soll das sagen, statt
    /// eine leere Tabelle zu zeigen, die wie „nichts eingehängt" aussieht.
    #[must_use]
    pub fn with_sandbox(mut self, sandbox: SandboxService) -> Self {
        // Neutral, whatever backend this system has (HUM-376); the old name
        // stays as an alias for clients that ask by the old name.
        self.info.capabilities.push("sandbox.run".to_owned());
        self.info.capabilities.push("sandbox.bwrap".to_owned());
        // Further shells in the running sandbox (HUM-299): a client asks
        // before it offers the action.
        self.info.capabilities.push("sandbox.exec".to_owned());
        // The disposable sandbox (HUM-350): a client asks before it offers
        // the switch and the changes panel. On Linux with the overlay, on
        // macOS with an APFS clone (HUM-374).
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            self.info.capabilities.push("sandbox.disposable".to_owned());
        }
        self.sandbox = Some(sandbox);
        self
    }

    /// Derselbe Dienst, der jeden Anbieter unter `base` statt an seiner
    /// Adresse nach der aktuellen Version fragt (`<base><agent>`), und, mit
    /// `runner`, ein automatisches Update durch diesen Stellvertreter statt
    /// eines Wartungslaufs laufen lässt; für Tests (GitHub #203). Die
    /// Anfrage geht über den Stapel aus [`IpcServer::with_update_source`].
    #[must_use]
    pub fn with_agent_update_stand_ins(
        mut self,
        base: url::Url,
        runner: Option<crate::agent_updates::Runner>,
    ) -> Self {
        self.agent_updates.base = Some(base);
        self.agent_updates.runner = runner;
        self
    }

    /// What `Agents` hands into a running maintenance run: a pasted
    /// callback (HUM-520) and a cancel (GitHub #236). Either becomes a read
    /// of the state afterwards; every other operation stays as it is.
    async fn hand_to_running_run(
        &self,
        op: Option<v1::agents_request::Op>,
    ) -> Result<Option<v1::agents_request::Op>, Status> {
        let after = || {
            Some(v1::agents_request::Op::Status(
                v1::agents_request::Status::default(),
            ))
        };
        match op {
            Some(v1::agents_request::Op::DeliverCallback(callback)) => {
                let sandbox = self
                    .sandbox
                    .as_ref()
                    .ok_or_else(|| diagnostic_to_status(&crate::agents::no_sandbox_service()))?;
                sandbox
                    .deliver_callback(&callback.agent, &callback.url)
                    .await
                    .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
                Ok(after())
            }
            Some(v1::agents_request::Op::Cancel(wish)) => {
                if let Some(sandbox) = self.sandbox.as_ref() {
                    sandbox
                        .cancel_maintenance(&wish.agent)
                        .await
                        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
                } else if humanitl_sandbox::agent::depot::recipe::known(wish.agent.trim()).is_none()
                {
                    // The same answer as with a sandbox service.
                    return Err(diagnostic_to_status(&crate::agents::not_an_isolated_agent(
                        &wish.agent,
                    )));
                }
                // Without a sandbox service no run goes, so there is
                // nothing to cancel.
                Ok(after())
            }
            other => Ok(other),
        }
    }

    /// Versionsprüfung und automatische Updates dieses Dienstes
    /// (GitHub #203), über demselben Stapel wie die eigene Update-Prüfung.
    fn agent_updates(&self) -> crate::agent_updates::AgentUpdates {
        let fetch = self.self_update.as_ref().map(|self_update| {
            let self_update = Arc::clone(self_update);
            let fetch: crate::agent_updates::Fetch =
                Arc::new(move |url: url::Url, cap: u64, hosts: Vec<&'static str>| {
                    let self_update = Arc::clone(&self_update);
                    Box::pin(async move { self_update.vendor_answer(&url, cap, &hosts).await })
                        as crate::agent_updates::Pending<Vec<u8>>
                });
            fetch
        });
        crate::agent_updates::AgentUpdates::new(
            self.doctor.paths.clone(),
            fetch,
            Arc::clone(&self.agent_updates.gates),
        )
        .with_base(self.agent_updates.base.clone())
    }

    /// Eine Runde der automatischen Updates (GitHub #203): die fälligen
    /// Prüfungen, dann ein Update je Agent mit `install` und neuerer
    /// Version, solange keine Sitzung läuft. Mit `agents.auto_update = "off"`
    /// geht keine Anfrage hinaus. Zurück kommen die Agenten, für die ein
    /// Update lief.
    pub async fn agent_update_tick(&self) -> Vec<&'static str> {
        agent_update_round(
            self.agent_updates(),
            self.doctor.paths.clone(),
            self.sandbox.clone(),
            self.agent_updates.runner.clone(),
        )
        .await
    }

    /// Die Aufgabe, die [`IpcServer::agent_update_tick`] `first` nach dem
    /// Start und danach alle `every` ausführt, bis der Daemon endet. Im
    /// Betrieb sind das zehn Minuten ([`crate::agent_updates::FIRST_ROUND`])
    /// und eine Stunde ([`crate::agent_updates::TICK`]); nur ein Testbau des
    /// Daemons verkürzt beide (GitHub #206). Der Daemon startet sie neben dem
    /// Dienst. Jede Runde schreibt eine Zeile `own timer fired` mit dem Ziel
    /// `humanitl::timer` auf Stufe `debug`, an der der End-to-End-Test
    /// `no_request_on_its_own` die Runden zählt.
    pub fn agent_update_loop(
        &self,
        first: Duration,
        every: Duration,
    ) -> impl std::future::Future<Output = ()> + Send + 'static {
        let updates = self.agent_updates();
        let paths = self.doctor.paths.clone();
        let sandbox = self.sandbox.clone();
        let runner = self.agent_updates.runner.clone();
        async move {
            // The first round only after a while (GitHub #203, review).
            let mut rounds = tokio::time::interval_at(tokio::time::Instant::now() + first, every);
            rounds.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                rounds.tick().await;
                // Ziel und Text wie `pace::fired` in `humanitld`
                // (`bin/humanitld/src/pace.rs`, `LOG_TARGET`); der Test
                // `no_request_on_its_own` zählt genau diese Zeile.
                tracing::debug!(
                    target: "humanitl::timer",
                    timer = "agent_updates",
                    "own timer fired"
                );
                let _tried = agent_update_round(
                    updates.clone(),
                    paths.clone(),
                    sandbox.clone(),
                    runner.clone(),
                )
                .await;
            }
        }
    }

    /// Derselbe Dienst über anderen Pfaden als denen des Prozesses.
    ///
    /// Gegen sie prüft `Doctor`, und in ihre `config.toml` schreibt
    /// `SetConfig`. Der Daemon braucht das nicht; Tests setzen hier ein
    /// Wegwerf-Verzeichnis, damit keiner die Konfiguration eines Menschen
    /// berührt.
    #[must_use]
    pub fn with_paths(mut self, paths: humanitl_config::Paths) -> Self {
        self.doctor.paths = paths;
        self
    }

    /// Derselbe Dienst mit einer anderen Probe; für Tests.
    ///
    /// Der Daemon braucht das nicht: [`IpcServer::new`] baut die Probe aus
    /// derselben Konfiguration, aus der auch der Proxy seine Ports baut.
    #[must_use]
    pub fn with_llm_probe(mut self, probe: LlmProbe) -> Self {
        self.llm_probe = Some(Arc::new(probe));
        self.llm_probe_error = None;
        self
    }

    /// Derselbe Dienst mit einer anderen Update-Quelle und einem anderen
    /// Ort der Installation; für Tests gegen einen Fake von GitHub am
    /// Loopback (HUM-382).
    ///
    /// `public_key` ist die rohe öffentliche Hälfte eines Testschlüssels,
    /// `allow_private` erlaubt Loopback und Klartext. `exe` und `root`
    /// ersetzen den Pfad des Daemons und die Wurzel, unter der die Ablage der
    /// Paketmanager gesucht wird.
    ///
    /// # Errors
    ///
    /// Wie der Verbindungsstapel des Daemons.
    pub fn with_update_source(
        mut self,
        config: &Config,
        latest_url: url::Url,
        download_prefix: String,
        public_key: [u8; 32],
        exe: std::path::PathBuf,
        root: std::path::PathBuf,
    ) -> Result<Self, Diagnostic> {
        let source = UpdateSource {
            latest_url,
            download_prefix,
            public_key,
            allow_private: true,
        };
        self.self_update = Some(Arc::new(build_self_update(config, Ok(source))?));
        self.updates = Arc::new(UpdateSetup {
            updater: crate::update::Updater::new(env!("CARGO_PKG_VERSION")),
            exe,
            host: crate::update::Host {
                root,
                macos: cfg!(target_os = "macos"),
            },
        });
        Ok(self)
    }

    /// Derselbe Dienst, der aus der Aufzeichnung liest.
    ///
    /// Mit ihr beantworten `ListFlows`, `GetFlow` und `GetBody` aus der
    /// Datenbank statt aus dem Speicher: Die Historie überlebt damit einen
    /// Neustart, und die Oberfläche hält nie mehr als eine Seite (ADR-008).
    /// Ohne sie bleibt es bei der Registry der laufenden Sitzung — der Weg,
    /// den der Fake und die Tests gehen.
    #[must_use]
    pub fn with_recorder(mut self, recorder: Recorder) -> Self {
        self.recorder = Some(recorder);
        self
    }

    /// Derselbe Dienst mit dem Domain-Katalog (HUM-031).
    ///
    /// Dieselbe Tabelle, die der Proxy beim Eintreffen eines Flows füllt; hier
    /// wird sie nur gelesen.
    #[must_use]
    pub fn with_domains(mut self, domains: Arc<DomainTable>) -> Self {
        self.domains = Some(domains);
        self
    }

    /// Die Aufzeichnung, sofern eine verdrahtet ist.
    #[must_use]
    pub const fn recorder(&self) -> Option<&Recorder> {
        self.recorder.as_ref()
    }

    /// Derselbe Dienst mit einem Regelspeicher.
    ///
    /// Ohne ihn antwortet `Rules` mit `IPC_005` und `Decide` lehnt ein
    /// `remember` ab, statt es stillschweigend zu verwerfen. Der Recorder ist
    /// die Quelle des Probelaufs; fehlt er, prüft `dry_run` null Flows.
    #[must_use]
    pub fn with_rules(mut self, store: Arc<RulesStore>, recorder: Option<Recorder>) -> Self {
        let service = RulesService::new(store, recorder);
        self.rules = Some(match self.audit.clone() {
            Some(audit) => service.with_audit(audit),
            None => service,
        });
        self
    }

    /// Derselbe Dienst mit der Pause des Abfangens dieser Sitzung (HUM-407).
    ///
    /// Es ist dieselbe Pause, die die Halte-Pipeline liest
    /// (`SessionSettings::with_pause` im Proxy); erst mit ihr nennt
    /// `Info` die Fähigkeit `intercept.pause`, und erst dann macht die
    /// Oberfläche die Pille der Kopfleiste zu einem Knopf.
    #[must_use]
    pub fn with_intercept(mut self, pause: Arc<humanitl_core::InterceptPause>) -> Self {
        self.info.capabilities.push("intercept.pause".to_owned());
        self.intercept = Some(pause);
        self
    }

    /// Derselbe Dienst mit dem Audit-Log (HUM-050).
    ///
    /// Dorthin gehen die Änderungen des Regel-RPC (`rule.*`) und jede Suche
    /// nach Sprachmodellen im eigenen Netz (`llm.discover`, HUM-076). Die
    /// Reihenfolge der Bausteine ist gleich: Ein schon verdrahteter
    /// Regel-Dienst bekommt das Log nachgereicht.
    #[must_use]
    pub fn with_audit(mut self, audit: AuditHandle) -> Self {
        if let Some(rules) = self.rules.take() {
            self.rules = Some(rules.with_audit(audit.clone()));
        }
        self.audit = Some(audit);
        self
    }

    /// Derselbe Dienst, der `Audit` beantwortet (HUM-156): Prüfung mit
    /// Schlüssel und Ankern, Ende, Seiten und Export der Kette. Die Fähigkeit
    /// `audit` in `Info` kommt erst hier dazu, wie die Fähigkeit der Sandbox
    /// mit [`IpcServer::with_sandbox`].
    #[must_use]
    pub fn with_audit_log(mut self, service: AuditService) -> Self {
        self.info.capabilities.push("audit".to_owned());
        self.audit_log = Some(service);
        self
    }

    /// Der Regel-Dienst, sobald einer verdrahtet ist.
    #[must_use]
    pub const fn rules_service(&self) -> Option<&RulesService> {
        self.rules.as_ref()
    }

    /// Der Regel-Dienst oder der Befund, dass dieser Daemon keinen hat.
    fn rules_or_refuse(&self) -> Result<&RulesService, Diagnostic> {
        self.rules.as_ref().ok_or_else(rules::no_store)
    }

    /// Die Selbstauskunft, die `GetInfo` liefert.
    #[must_use]
    pub const fn info(&self) -> &v1::Info {
        &self.info
    }

    /// Setzt in ein aufgezeichnetes Detail die Kopfzeilen der Anfrage aus der
    /// Live-Registry, solange über den Flow noch nicht entschieden ist
    /// (HUM-250, aus dem Review von HUM-058).
    ///
    /// Die Aufzeichnung eines gehaltenen Flows kann unvollständig sein: Die
    /// Zeile steht, die Nachricht mit den Kopfzeilen fehlt, weil ihr Schreiben
    /// scheiterte oder noch im Schreib-Thread wartet. Eine Anfrage ohne
    /// Kopfzeilen verschwiege ein `Upgrade: websocket`, und die Oberfläche
    /// hielte sie deshalb auf allen Wegen gehalten (`requestIsReadable`). Die
    /// Registry kennt die Anfrage, über die entschieden wird, vollständig.
    ///
    /// Sie verlässt den Daemon in derselben Form, in der sie aus der
    /// Aufzeichnung käme: jedes Geheimnis der Masken als `••••`
    /// ([`Recorder::masked_headers`], HUM-140). Ziel und Pfad bleiben die der
    /// Zeile, die schon maskiert sind; ein fehlender Body-Verweis kommt aus
    /// der Registry.
    fn with_live_request(
        &self,
        recorder: &Recorder,
        id: FlowId,
        mut detail: v1::FlowDetail,
    ) -> v1::FlowDetail {
        let Some(record) = self.registry.get(id) else {
            return detail;
        };
        if !matches!(
            record.state,
            FlowState::Received | FlowState::Analyzed { .. } | FlowState::Held { .. }
        ) {
            return detail;
        }
        let live = masked_request(recorder, &record.request);
        let request = detail.request.get_or_insert_with(Default::default);
        request.headers = live.headers;
        if request.body.is_none() {
            request.body = live.body;
        }
        detail
    }

    /// Das Detail eines Flows, den nur die Registry kennt, weil seine Zeile
    /// nie geschrieben wurde: der Rückfall von `GetFlow`, und während einer
    /// Störung der Aufzeichnung der übliche Weg (HUM-250, Review).
    ///
    /// Mit Aufzeichnung verlässt es den Daemon in derselben Form, in der es
    /// aus der Aufzeichnung käme: Ziel, Pfad, Kopfzeilen und die Angaben zum
    /// Body gehen durch die Masken (HUM-140), ebenso das `why` jedes Befunds
    /// (HUM-256). Ohne Aufzeichnung gibt es keine
    /// Masken, und das Detail bleibt, wie die Registry es kennt.
    fn registry_detail(
        &self,
        mut detail: v1::FlowDetail,
        request: &humanitl_core::HttpRequest,
        diagnostics: &[Diagnostic],
    ) -> v1::FlowDetail {
        if let Some(recorder) = self.recorder.as_ref() {
            detail.request = Some(masked_request(recorder, request));
            // Die Befunde wie aus der Aufzeichnung, `why` maskiert (HUM-256).
            detail.diagnostics = diagnostics
                .iter()
                .map(|diagnostic| masked_diagnostic(recorder, diagnostic))
                .collect();
            let masks = recorder.masks();
            if let Some(summary) = detail.summary.as_mut() {
                summary.path = masks.apply(&summary.path).into_owned();
                // Die registrierbare Domain entsteht aus dem Hostnamen; ein
                // Schlüssel als Label stünde dort sonst im Klartext (Review).
                summary.apex = masks.apply_host(&summary.apex).into_owned();
                if let Some(authority) = summary.authority.as_mut() {
                    mask_authority(&masks, authority);
                }
            }
            if let Some(domain) = detail.domain.as_mut() {
                domain.apex = masks.apply_host(&domain.apex).into_owned();
            }
        }
        detail
    }

    /// Führt die Befunde der Aufzeichnung mit denen der Registry zusammen
    /// (HUM-057, HUM-256).
    ///
    /// Seit HUM-256 stehen die Befunde eines Flusses in der Aufzeichnung und
    /// kommen nach einem Neustart des Daemons von dort. Die Registry bleibt
    /// der Rückfall für die laufende Sitzung: Der Schreib-Thread bündelt, eine
    /// Zeile kann scheitern, und ein Befund kann in der einen Liste stehen und
    /// in der anderen nicht. Die Länge allein sagt deshalb nicht, welche
    /// Liste die vollständige ist; zwei gleich lange Listen können
    /// Verschiedenes enthalten. Zusammengeführt wird nach Gleichheit der
    /// Befunde in der Wire-Form ([`merge_diagnostics`]).
    ///
    /// Aus der Registry verlassen sie den Daemon in der Form, in der sie aus
    /// der Aufzeichnung kämen: `why` maskiert ([`Recorder::masked_why`]).
    fn with_live_diagnostics(
        &self,
        recorder: &Recorder,
        id: FlowId,
        mut detail: v1::FlowDetail,
    ) -> v1::FlowDetail {
        // Die Masken von jetzt auch über die aufgezeichneten Befunde: Ein
        // Schlüssel, der nach dem Schreiben dazukam, stünde sonst dort im
        // Klartext, und dieselbe Meldung aus der Registry wäre nicht mehr
        // gleich und erschiene doppelt (HUM-256, Review).
        for diagnostic in &mut detail.diagnostics {
            diagnostic.why = humanitl_core::sanitize_note(&recorder.masked_why(&diagnostic.why));
        }
        if let Some(record) = self.registry.get(id) {
            let live: Vec<v1::Diagnostic> = record
                .diagnostics
                .iter()
                .map(|diagnostic| masked_diagnostic(recorder, diagnostic))
                .collect();
            detail.diagnostics = merge_diagnostics(&detail.diagnostics, &live);
        }
        detail
    }

    /// Der Ereignisstrom eines Abonnenten.
    ///
    /// Ein zu langsamer Zuhörer verliert die ältesten Ereignisse; der
    /// Rundfunk meldet das als `Lagged`. Daraus wird ein reguläres
    /// [`FlowEvent::Lagged`] — dasselbe, was
    /// [`humanitl_proxy::hold::next_event`] einem Zuhörer ohne Strom liefert.
    /// Der Strom endet dabei nicht: der Client lädt mit `ListFlows` nach.
    fn event_stream(
        &self,
        request: &v1::SubscribeRequest,
    ) -> BoxStream<Result<v1::FlowEvent, Status>> {
        let registry = Arc::clone(&self.registry);
        let domains = self.domains.clone();
        let include_passthrough = request.include_passthrough;
        let recorder = self.recorder.clone();
        // Jeder Wechsel der Pause nennt den Daemon, von dem er stammt
        // (HUM-407): dieselbe Kennung wie `Info.session_id`.
        let instance = self.info.session_id.clone();
        let lags = Arc::clone(&self.lags);
        let live = BroadcastStream::new(self.registry.subscribe()).map(move |item| {
            let event = match item {
                Ok(event) => event,
                Err(BroadcastStreamRecvError::Lagged(n)) => {
                    log_lagged(n);
                    lags.note(n);
                    // Unter den verlorenen Ereignissen kann der eine Befund
                    // sein, mit dem eine Störung der Aufzeichnung begann; er
                    // kommt nur einmal. Hinter `Lagged` folgt deshalb, was
                    // noch gestört ist, damit kein Client grün bleibt, während
                    // nichts aufgezeichnet wird (HUM-250, Review). War der
                    // erste Befund noch nicht verloren, kommt er so doppelt;
                    // das ist gewollt und harmlos, denn die Oberfläche hält
                    // die Störung als Zustand, und ein zweites
                    // `RECORDER_003` ändert ihn nicht (`recorder_health.dart`).
                    let mut events = vec![Ok(convert::flow_event_to_proto(
                        &FlowEvent::Lagged { n },
                        &registry,
                        domains.as_deref(),
                    ))];
                    events.extend(outage_events(
                        recorder.as_ref(),
                        &registry,
                        domains.as_deref(),
                    ));
                    return events;
                }
            };
            // Ereignisse eines Durchreich-Flows (LLM-Passthrough) sieht nur,
            // wer sie ausdruecklich verlangt; `ListFlows` und der Rueckstand
            // filtern genauso, damit der Strom nicht stiller ist als die
            // Liste.
            //
            // Ein Befund ist davon ausgenommen, und zwar immer. `LLM_005`
            // warnt vor genau der Anfrage, die hier versteckt wird; ihn
            // mitzuverstecken kehrte die Zusage aus `docs/SECURITY.md` 3.1 um
            // („ein Treffer erzeugt eine Warnung") und liesse den Menschen
            // ohne die eine Meldung zurueck, die er sehen muss. Eingeklappt
            // heisst nicht stumm (HUM-039).
            // Eine Meldung des Sandbox-Backends ist für das Audit-Log und
            // erreicht keinen Client (HUM-477).
            if matches!(event, FlowEvent::Sandbox { .. }) {
                return Vec::new();
            }
            let hidden = !include_passthrough
                && !matches!(event, FlowEvent::Diagnostic { .. })
                && event.flow_id().is_some_and(|id| {
                    registry.get(id).is_some_and(|record| {
                        convert::record_to_summary(&record, domains.as_deref()).passthrough
                    })
                });
            if hidden {
                return Vec::new();
            }
            vec![Ok(crate::intercept::stamp_event(
                convert::flow_event_to_proto(&event, &registry, domains.as_deref()),
                &instance,
            ))]
        });
        // Erst zusammenführen, dann auflösen: `Lagged` und die nachgelieferte
        // Störung sind ein Stück und gehen als eines durch `merge`. Würde
        // vorher aufgelöst, könnte eine Regeländerung zwischen beide fallen
        // (HUM-250, Review Runde 2).
        let merged: Pin<Box<dyn tokio_stream::Stream<Item = Vec<_>> + Send>> =
            match self.rules.as_ref().map(RulesService::store) {
                None => Box::pin(live),
                Some(store) => Box::pin(
                    live.merge(rules_changed_stream(Arc::clone(store)).map(|event| vec![event])),
                ),
            };
        // Die Änderungen der Konfiguration (HUM-534) reisen im selben Strom
        // wie die der Regeln: ein Abonnement je Client.
        let merged: Pin<Box<dyn tokio_stream::Stream<Item = Vec<_>> + Send>> =
            Box::pin(merged.merge(self.config_events.stream().map(|event| vec![event])));
        // Die Bitten von `humanitl app` (HUM-539) bekommt nur der Strom der
        // Desktop-App; sein Empfänger zählt sie als verbunden.
        let merged: Pin<Box<dyn tokio_stream::Stream<Item = Vec<_>> + Send>> =
            if request.desktop_app {
                Box::pin(merged.merge(self.app_requests.stream().map(|event| vec![event])))
            } else {
                merged
            };
        Box::pin(tokio_stream::iter(self.backlog(request)).chain(Flatten::new(merged)))
    }

    /// Was ein Abonnent vor dem Strom nachgeliefert bekommt.
    ///
    /// Zuerst die Befunde einer laufenden Störung der Aufzeichnung (HUM-250):
    /// Sie gingen einmal in den Strom, als die Störung begann, und ein Client,
    /// der sich danach verbindet, hätte sie sonst nie gesehen. Er zeigte dann
    /// „alles wird aufgezeichnet", während nichts ankommt.
    ///
    /// Danach die Flows: `since_flow_id` heißt „ich kenne alles bis hierher".
    /// Für jeden jüngeren Flow kommt ein `Received`; den Rest holt der Client
    /// über `ListFlows`. Genau so verhält sich der Fake, damit die Oberfläche
    /// keinen Unterschied sieht.
    fn backlog(&self, request: &v1::SubscribeRequest) -> Vec<Result<v1::FlowEvent, Status>> {
        let mut events = outage_events(
            self.recorder.as_ref(),
            &self.registry,
            self.domains.as_deref(),
        );
        events.extend(self.received_since(request));
        events
    }

    /// Ein `Received` für jeden Flow nach `since_flow_id`.
    fn received_since(&self, request: &v1::SubscribeRequest) -> Vec<Result<v1::FlowEvent, Status>> {
        if request.since_flow_id.is_empty() {
            return Vec::new();
        }
        let Ok(since) = FlowId::parse(&request.since_flow_id) else {
            return Vec::new();
        };
        self.summaries()
            .into_iter()
            .filter(|summary| request.include_passthrough || !summary.passthrough)
            .filter(|summary| FlowId::parse(&summary.flow_id).is_ok_and(|id| id > since))
            .map(|summary| {
                Ok(v1::FlowEvent {
                    at: summary.received_at,
                    event: Some(v1::flow_event::Event::Received(v1::flow_event::Received {
                        summary: Some(summary),
                        domain: None,
                    })),
                })
            })
            .collect()
    }

    /// Alle bekannten Flows als Zeilen, nach Ankunft aufsteigend.
    ///
    /// Die Registry sortiert für ihre eigene Sicht die wartenden Flows nach
    /// Frist nach vorn (HUM-016). Die Liste des Vertrags ist dagegen nach
    /// Ankunft geordnet, weil `cursor` und `since_flow_id` auf Flow-Ids
    /// zeigen; [`FlowId`] ist ein UUID der Fassung 7 und damit selbst die Zeitachse.
    fn summaries(&self) -> Vec<v1::FlowSummary> {
        summaries_of(&self.registry, self.domains.as_deref())
    }

    /// Die Quelle der RPC `Sessions` über diesem Dienst (GitHub #144).
    fn status_source(&self) -> Arc<dyn crate::status::StatusSource> {
        Arc::new(DaemonStatusSource {
            queue: Arc::clone(&self.queue),
            registry: Arc::clone(&self.registry),
            sandbox: self.sandbox.clone(),
            intercept: self.intercept.clone(),
            recorder: self.recorder.clone(),
            audit: self.audit.clone(),
            lags: Arc::clone(&self.lags),
            version: self.info.daemon_version.clone(),
            ledger: Arc::clone(&self.ledger),
            deadlines: Arc::clone(&self.deadlines),
        })
    }

    /// Eine Seite der Flow-Historie.
    fn page(&self, request: &v1::ListFlowsRequest, descending: bool) -> v1::FlowPage {
        let since = FlowId::parse(&request.since_flow_id).ok();
        let cursor = FlowId::parse(&request.cursor).ok();
        // Der Cursor zeigt auf das letzte gelieferte Element; die nächste Seite
        // liegt in Sortierrichtung dahinter, bei absteigender Reihenfolge also
        // davor.
        let mut flows: Vec<v1::FlowSummary> = self
            .summaries()
            .into_iter()
            .filter(|summary| request.include_passthrough || !summary.passthrough)
            .filter(|summary| convert::matches_filter(summary, &request.filter))
            .filter(|summary| convert::after(summary, since))
            .filter(|summary| {
                if descending {
                    convert::before(summary, cursor)
                } else {
                    convert::after(summary, cursor)
                }
            })
            .collect();
        if descending {
            flows.reverse();
        }

        let total = u64::try_from(flows.len()).unwrap_or(u64::MAX);
        let limit = match request.limit {
            0 => DEFAULT_PAGE_LIMIT,
            other => usize::try_from(other.min(MAX_PAGE_LIMIT)).unwrap_or(DEFAULT_PAGE_LIMIT),
        };
        let next_cursor = if flows.len() > limit {
            flows
                .get(limit - 1)
                .map(|summary| summary.flow_id.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        flows.truncate(limit);
        v1::FlowPage {
            flows,
            next_cursor,
            total,
            // Die Registry zaehlt, was sie hat: die Zahl ist exakt.
            capped: false,
        }
    }

    /// Eine Seite der Flow-Historie aus der Aufzeichnung.
    ///
    /// Gefiltert, sortiert und geschnitten wird in `SQLite`; hier wird nur
    /// übersetzt. Vor dem Lesen steht ein [`Recorder::flush`]: Der Schreiber
    /// bündelt Schreibvorgänge, und eine Liste, die den gerade entschiedenen
    /// Flow noch nicht kennt, wäre für den Menschen ein verschwundener Flow.
    ///
    /// `since_flow_id` wird auf der Seite angewandt, nicht in der Abfrage: Die
    /// Aufzeichnung blättert nach Zeit, und der Anker ist eine Flow-Id. Weil
    /// eine [`FlowId`] ein UUID der Fassung 7 ist, ist ihre Ordnung die der
    /// Ankunft; die Zeilen davor fallen damit richtig weg. `total` bleibt die
    /// Zahl, die der Filter trifft.
    async fn recorded_page(
        &self,
        recorder: &Recorder,
        request: &v1::ListFlowsRequest,
    ) -> Result<v1::FlowPage, Diagnostic> {
        let query = flow_query(request)?;
        recorder.flush().await;
        let page = recorder
            .list_flows(&query)
            .await
            .map_err(humanitl_recorder::RecorderError::into_diagnostic)?;
        let since = FlowId::parse(&request.since_flow_id).ok();
        let flows = page
            .rows
            .iter()
            .filter(|row| since.is_none_or(|anchor| row.id > anchor))
            .map(|row| {
                let mut summary = convert::recorded_summary_to_proto(row);
                // Die harte Sperre kennt nur die laufende Sitzung, wie
                // `findings_truncated`: Die Tabelle `flows` führt sie nicht, und
                // ein Client, der nach der Ansage im Strom nachlädt, muss sie in
                // der Zeile finden (HUM-159).
                summary.send_refusal = self
                    .registry
                    .get(row.id)
                    .and_then(|record| record.send_refusal)
                    .as_ref()
                    .map(convert::diagnostic_to_proto);
                summary
            })
            .collect();
        Ok(v1::FlowPage {
            flows,
            next_cursor: page.next.as_ref().map(encode_cursor).unwrap_or_default(),
            total: page.total_estimate,
            // Der Recorder zaehlt nur bis zu seiner Obergrenze; ist sie
            // erreicht, ist `total` eine Untergrenze und die Oberflaeche muss
            // das sagen statt es zu raten (CONVENTIONS 4.13).
            capped: page.capped,
        })
    }

    /// Ein Flow mit allem, was zu ihm aufgezeichnet wurde.
    async fn recorded_detail(
        &self,
        recorder: &Recorder,
        id: FlowId,
    ) -> Result<Option<v1::FlowDetail>, Diagnostic> {
        recorder.flush().await;
        let Some(detail) = recorder
            .get_flow(id)
            .await
            .map_err(humanitl_recorder::RecorderError::into_diagnostic)?
        else {
            return Ok(None);
        };
        for message in &detail.messages {
            self.bodies.insert(message.body.sha256, (id, message.dir));
        }
        let preview = preview_of(recorder, &detail).await;
        Ok(Some(convert::recorded_detail_to_proto(
            &detail,
            self.domain_of(id, &detail.summary.host),
            // Nur die Registry der laufenden Sitzung weiß, ob der Scan die
            // ganze Anfrage gesehen hat; die Tabelle `flows` führt die Spalte
            // nicht (siehe Bericht zu HUM-026).
            self.registry.get(id).is_some_and(|r| r.findings_truncated),
            preview,
        )))
    }

    /// Die abgelegte Zusammenfassung eines Sandbox-Laufs (HUM-043).
    ///
    /// Sie kommt aus der Aufzeichnung und nicht aus dem laufenden Dienst: Ein
    /// Lauf, der längst beendet ist, hat keinen Zustand mehr, den man fragen
    /// könnte, und `humanitl sessions summary <id>` fragt gerade nach so einem.
    /// Der Text in der Zeile ist die serialisierte
    /// [`humanitl_sandbox::summary::SessionSummary`]; die Befunde
    /// (`SANDBOX_022` bis `SANDBOX_026`) rechnet die Übersetzung daraus, damit
    /// die Kommandozeile ein dünner Client bleibt (ADR-018).
    async fn stored_summary(
        recorder: &Recorder,
        sandbox: SandboxId,
    ) -> Result<v1::SessionSummary, Diagnostic> {
        // Die Zusammenfassung entsteht am Ende eines Laufs und geht über
        // denselben Schreib-Thread wie alles andere; ohne `flush` fände ein
        // Client, der sofort nach dem Ereignis fragt, seine eigene Zeile nicht.
        recorder.flush().await;
        let row = recorder
            .get_session_summary(sandbox)
            .await
            .map_err(humanitl_recorder::RecorderError::into_diagnostic)?
            .ok_or_else(|| unknown_summary(sandbox))?;
        let summary: humanitl_sandbox::summary::SessionSummary = serde_json::from_str(&row.json)
            .map_err(|error| {
                Diagnostic::builder(codes::RECORDER_003, Severity::Error)
                    .why(format!(
                        "the stored summary of sandbox {sandbox} cannot be read back ({error}); \
                         the recording holds a text that this version does not understand"
                    ))
                    .build()
            })?;
        Ok(convert::session_summary_to_proto(&summary, row.created))
    }

    /// Was der Katalog zu diesem Flow sagt.
    ///
    /// Für einen Flow dieser Sitzung die Antwort, die beim Eintreffen entstand;
    /// für einen älteren dieselbe Auskunft ohne die Zähler, denn die gehören
    /// dieser Sitzung. Ohne Katalog bleibt das Feld leer, statt einen Apex zu
    /// raten.
    fn domain_of(&self, id: FlowId, host: &str) -> Option<v1::DomainInfo> {
        let domains = self.domains.as_ref()?;
        let info = domains.get(id).or_else(|| {
            HostName::parse(host)
                .ok()
                .map(|host| domains.describe(&host))
        })?;
        Some(convert::domain_to_proto(&info))
    }

    /// Die Bytes hinter einem [`v1::BodyRef`].
    ///
    /// Zwei Wege, und der erste ist der genaue: Kennt der Dienst die Nachricht,
    /// zu der die Prüfsumme gehört ([`BodyIndex`]), liest er sie über deren
    /// Verweis und bekommt damit auch einen Body, der in der Datenbank steht.
    /// Sonst bleibt der Blob-Speicher, in dem jeder große Body unter seiner
    /// Prüfsumme liegt.
    async fn read_body(
        &self,
        recorder: &Recorder,
        wire: &v1::BodyRef,
    ) -> Result<Bytes, Diagnostic> {
        let sha256 = body_hash(wire)?;
        if let Some(entry) = self.bodies.get(&sha256) {
            let (flow, dir) = *entry.value();
            drop(entry);
            recorder.flush().await;
            let detail = recorder
                .get_flow(flow)
                .await
                .map_err(humanitl_recorder::RecorderError::into_diagnostic)?;
            if let Some(message) = detail
                .as_ref()
                .and_then(|detail| detail.messages.iter().find(|m| m.dir == dir))
                && message.body.sha256 == sha256
            {
                return recorder
                    .read_body(&message.body)
                    .await
                    .map_err(humanitl_recorder::RecorderError::into_diagnostic);
            }
        }
        let body = BodyRef {
            sha256,
            size: wire.size,
            inline: None,
            content_type: (!wire.content_type.is_empty()).then(|| wire.content_type.clone()),
            truncated: wire.truncated,
        };
        recorder
            .read_body(&body)
            .await
            .map_err(humanitl_recorder::RecorderError::into_diagnostic)
    }

    /// Entscheidet genau einen Flow.
    ///
    /// Der Befund kommt zusätzlich zum Ergebnis zurück, weil `Decide`
    /// ihn braucht, falls die Anfrage als Ganzes nichts bewirkt hat.
    ///
    /// `acknowledged` sind die bestätigten Funde aus
    /// `DecideRequest.acknowledged_findings`; [`validate::decide_plan`] hat
    /// schon geprüft, dass sie nur mit `allow` und einer Id kommen (HUM-160).
    fn decide_one(
        &self,
        text: &str,
        decision: &Decision,
        acknowledged: &[u32],
    ) -> (v1::DecideResult, Option<Diagnostic>) {
        let id = match validate::flow_id(text) {
            Ok(id) => id,
            Err(diagnostic) => return refused(text, diagnostic),
        };
        match self.queue.decide_acknowledging(
            id,
            decision.clone(),
            DecisionSource::User,
            acknowledged,
        ) {
            Ok(()) => (
                v1::DecideResult {
                    flow_id: text.to_owned(),
                    applied: true,
                    diagnostic: None,
                },
                None,
            ),
            Err(error) => refused(text, not_held(&error)),
        }
    }
}

/// Die Befunde einer laufenden Störung der Aufzeichnung als Ereignisse des
/// Stroms, ältester zuerst; leer ohne Aufzeichnung oder ohne Störung
/// (HUM-250).
fn outage_events(
    recorder: Option<&Recorder>,
    registry: &FlowRegistry,
    domains: Option<&DomainTable>,
) -> Vec<Result<v1::FlowEvent, Status>> {
    recorder
        .map(Recorder::outage)
        .unwrap_or_default()
        .into_iter()
        .map(|(at, diagnostic)| {
            Ok(convert::flow_event_to_proto(
                &FlowEvent::Diagnostic {
                    flow_id: None,
                    at,
                    diagnostic: Box::new(diagnostic),
                },
                registry,
                domains,
            ))
        })
        .collect()
}

/// Ein Strom aus Listen, Element für Element (HUM-250).
///
/// `tokio-stream` hat kein `flat_map`; der Ereignisstrom braucht es, weil auf
/// ein verlorenes Stück (`Lagged`) mehrere Ereignisse folgen können.
struct Flatten<T> {
    inner: Pin<Box<dyn tokio_stream::Stream<Item = Vec<T>> + Send>>,
    pending: std::collections::VecDeque<T>,
}

impl<T> Flatten<T> {
    fn new(inner: Pin<Box<dyn tokio_stream::Stream<Item = Vec<T>> + Send>>) -> Self {
        Self {
            inner,
            pending: std::collections::VecDeque::new(),
        }
    }
}

impl<T: Unpin> tokio_stream::Stream for Flatten<T> {
    type Item = T;

    fn poll_next(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<T>> {
        loop {
            if let Some(item) = self.pending.pop_front() {
                return std::task::Poll::Ready(Some(item));
            }
            match self.inner.as_mut().poll_next(cx) {
                std::task::Poll::Ready(Some(items)) => self.pending.extend(items),
                std::task::Poll::Ready(None) => return std::task::Poll::Ready(None),
                std::task::Poll::Pending => return std::task::Poll::Pending,
            }
        }
    }
}

/// Eine Anfrage aus der Registry in ihrer Wire-Form, so maskiert, wie die
/// Aufzeichnung sie schriebe (HUM-140, HUM-250).
///
/// Kopfzeilen über [`Recorder::masked_headers`], Pfad und Ziel über die
/// Masken der Aufzeichnung, dazu `content_type` und `content_encoding` des
/// Body-Verweises: Ein Geheimnis, das der Agent in eine dieser Stellen
/// schreibt, verließe den Daemon sonst im Klartext, während dieselbe Anfrage
/// aus der Aufzeichnung maskiert käme.
fn masked_request(recorder: &Recorder, request: &humanitl_core::HttpRequest) -> v1::HttpRequest {
    let masks = recorder.masks();
    let mut wire = convert::request_to_proto(request);
    wire.headers = recorder
        .masked_headers(&request.headers)
        .iter()
        .map(convert::shown_header_to_proto)
        .collect();
    wire.path_and_query = masks.apply(&wire.path_and_query).into_owned();
    if let Some(authority) = wire.authority.as_mut() {
        mask_authority(&masks, authority);
    }
    if let Some(body) = wire.body.as_mut() {
        body.content_type = masks.apply(&body.content_type).into_owned();
        body.content_encoding = masks.apply(&body.content_encoding).into_owned();
    }
    wire
}

/// Die Zeile des Doctors, solange Zugangsdaten einer früheren Fassung noch in
/// der Aufzeichnung stehen können (`RECORDER_006`, GitHub #312). Sonst fehlt
/// sie.
fn old_credentials_line(found: &Diagnostic) -> v1::DoctorCheck {
    v1::DoctorCheck {
        id: "recording".to_owned(),
        status: v1::CheckStatus::Warn.into(),
        evidence: "sign-in data of an earlier version may still be in the recording".to_owned(),
        diagnostic: Some(convert::diagnostic_to_proto(found)),
    }
}

/// Zwei Listen von Befunden desselben Flusses als eine, in der Reihenfolge
/// ihres Eintreffens, jeder Befund einmal, höchstens
/// [`humanitl_core::MAX_FLOW_DIAGNOSTICS`] (HUM-256, Review).
///
/// Beide Listen sind Teilfolgen derselben Folge: `HoldQueue::publish` schreibt
/// Registry und Aufzeichnung unter einer Sperre in derselben Reihenfolge, nur
/// kann in jeder ein Befund fehlen. Gleich heißt gleich in der Wire-Form
/// (Code, Schwere, Überschrift, maskiertes `why`, Vorschlag, Adresse); eine
/// eigene laufende Nummer je Befund gibt es nicht. Stehen beide Köpfe gleich
/// da, ist es derselbe Befund; sonst kommt zuerst der Kopf der Aufzeichnung,
/// wenn er in der Registry nicht mehr folgt, und andernfalls der Kopf der
/// Registry, der in der Aufzeichnung fehlt.
fn merge_diagnostics(recorded: &[v1::Diagnostic], live: &[v1::Diagnostic]) -> Vec<v1::Diagnostic> {
    let mut merged = Vec::with_capacity(recorded.len().max(live.len()));
    let (mut i, mut j) = (0, 0);
    while i < recorded.len() && j < live.len() {
        if recorded[i] == live[j] {
            merged.push(recorded[i].clone());
            i += 1;
            j += 1;
        } else if !live[j..].contains(&recorded[i]) {
            merged.push(recorded[i].clone());
            i += 1;
        } else {
            merged.push(live[j].clone());
            j += 1;
        }
    }
    merged.extend_from_slice(&recorded[i..]);
    merged.extend_from_slice(&live[j..]);
    merged.truncate(humanitl_core::MAX_FLOW_DIAGNOSTICS);
    merged
}

/// Ein Befund aus der Registry in seiner Wire-Form, mit dem `why`, das die
/// Aufzeichnung schriebe (HUM-256): Ein Schlüssel im Host oder Pfad, den der
/// Satz nennt, verließe den Daemon sonst im Klartext, während derselbe Befund
/// aus der Aufzeichnung maskiert käme.
fn masked_diagnostic(recorder: &Recorder, diagnostic: &Diagnostic) -> v1::Diagnostic {
    let mut wire = convert::diagnostic_to_proto(diagnostic);
    wire.why = humanitl_core::sanitize_note(&recorder.masked_why(&diagnostic.why));
    wire
}

/// Ziel und Anzeigename durch die Masken, wie `flows.host` und
/// `flows.host_display` in der Aufzeichnung (HUM-140).
fn mask_authority(masks: &humanitl_core::SecretMasks, authority: &mut v1::Authority) {
    authority.host = masks.apply_host(&authority.host).into_owned();
    authority.display_host = masks.apply_host(&authority.display_host).into_owned();
}

/// Ein unbekannter Flow als `NOT_FOUND`, mit seinem Befund in den Details.
///
/// Die Ausnahme selbst steht in [`crate::server_stub::get_flow_status`], damit
/// der Fake sie nicht ein zweites Mal beschreiben muss.
fn unknown_flow(id: FlowId) -> Status {
    crate::server_stub::get_flow_status(&not_held(&NotHeld::Unknown { id }))
}

/// Die Protokollzeile zu einem Abonnenten, den der Rundfunk überholt hat:
/// `LIMIT_006`, nur `info` (HUM-057).
///
/// Der Abonnent selbst bekommt `Lagged` und lädt mit `ListFlows` nach; der
/// Proxy hat auf ihn nicht gewartet. Die Zeile sagt nur, dass es geschah und
/// wie viele Ereignisse fehlten, damit eine dauerhaft zu langsame Oberfläche
/// im Protokoll auffällt und nicht nur als flackernde Liste.
fn log_lagged(dropped: u64) {
    tracing::info!(
        code = codes::LIMIT_006.as_str(),
        dropped,
        "a subscriber fell behind the event stream (limits.event_buffer) and reloads with \
         ListFlows; no request was delayed"
    );
}

/// Ein Befund für einen Lauf, zu dem keine Zusammenfassung vorliegt.
///
/// Der Grund nennt beide Möglichkeiten, weil dieser Dienst sie nicht
/// unterscheiden kann: Es gab den Lauf nie auf diesem Rechner, oder es gab ihn
/// und er hinterließ keine Zusammenfassung (Projekt nur lesbar eingehängt,
/// Daemon ohne Aufzeichnung, Lauf älter als HUM-043).
pub(crate) fn unknown_summary(sandbox: SandboxId) -> Diagnostic {
    Diagnostic::builder(codes::SANDBOX_027, Severity::Error)
        .why(format!(
            "no summary is recorded for sandbox {sandbox}; either this machine never ran it, or \
             the session left none — a project mounted read-only cannot change, and a background service without \
             a recording keeps nothing"
        ))
        .build()
}

/// Ein Befund für einen Flow, der nicht mehr wartet (`FailedPrecondition`).
///
/// Eine Bestätigung, die zu diesem Flow nicht passt, ist dagegen ein Fehler der
/// Anfrage: `IPC_004` (`InvalidArgument`), und der Flow wartet weiter (HUM-160).
///
/// Ein `Allow` auf einen Flow unter der harten Sperre ist keins von beiden: Der
/// Flow wartet, und die Anfrage war richtig gestellt, nur darf er so nicht
/// hinaus. Die Antwort ist dann der Befund `HOLD_004` vom Flow selbst, mit Art
/// und Ort des Geheimnisses und dem Vorschlag, den Schalter umzulegen
/// (HUM-159).
fn not_held(error: &NotHeld) -> Diagnostic {
    if let NotHeld::SendRefused { refusal, .. } = error {
        return refusal.as_ref().clone();
    }
    let code = if error.is_bad_request() {
        codes::IPC_004
    } else {
        codes::IPC_003
    };
    Diagnostic::builder(code, Severity::Error)
        .why(error.to_string())
        .build()
}

/// Ein abgelehntes Einzelergebnis einer Entscheidung, samt seinem Befund.
fn refused(flow_id: &str, diagnostic: Diagnostic) -> (v1::DecideResult, Option<Diagnostic>) {
    let result = v1::DecideResult {
        flow_id: flow_id.to_owned(),
        applied: false,
        diagnostic: Some(convert::diagnostic_to_proto(&diagnostic)),
    };
    (result, Some(diagnostic))
}

/// `FlowEvent.config_changed` nach einem erfolgreichen `Projects` (HUM-534):
/// für `save_choice` die Schlüssel der Projektwahl mit dem Projekt, für
/// `cleanup` je Projekt, dessen Wahl oder Registereintrag gelöscht wurde.
pub(crate) fn publish_project_changes(
    events: &crate::config_events::ConfigEvents,
    saved: Option<&str>,
    response: &v1::ProjectsResponse,
) {
    if let Some(project) = saved {
        events.publish(humanitl_config::PROJECT_CHOICE_KEYS, project.trim());
    }
    let Some(cleaned) = &response.cleaned else {
        return;
    };
    let mut seen = std::collections::BTreeSet::new();
    for outcome in &cleaned.outcomes {
        if outcome.deleted
            && matches!(outcome.kind.as_str(), "project_choice" | "register_entry")
            && !outcome.project_id.is_empty()
            && seen.insert(outcome.project_id.clone())
        {
            events.publish(humanitl_config::PROJECT_CHOICE_KEYS, &outcome.project_id);
        }
    }
}

/// Der Strom der Regeländerungen als Ereignis des Vertrags.
///
/// Eine Regeländerung ist kein Flow-Ereignis; sie hat weder Flow noch Zustand.
/// Sie reist trotzdem im selben Strom, damit ein Client genau ein Abonnement
/// braucht (`backlog/sprint-2.md`, HUM-027). Der Inhalt ist nur die Revision:
/// Wer sie sieht, lädt die Liste über `Rules{list}` nach.
///
/// Fällt ein Zuhörer zurück, bekommt er statt der verpassten Zwischenstände
/// den aktuellen Stand — mehr braucht er nicht, weil er ohnehin nachlädt.
fn rules_changed_stream(store: Arc<RulesStore>) -> BoxStream<Result<v1::FlowEvent, Status>> {
    let stream = BroadcastStream::new(store.subscribe()).map(move |item| {
        let revision = match item {
            Ok(revision) => revision,
            Err(BroadcastStreamRecvError::Lagged(_)) => store.revision(),
        };
        Ok(v1::FlowEvent {
            at: Some(convert::timestamp(std::time::SystemTime::now())),
            event: Some(v1::flow_event::Event::RulesChanged(
                v1::flow_event::RulesChanged { revision },
            )),
        })
    });
    Box::pin(stream)
}

/// Die Anfrage an die Aufzeichnung, aus der Anfrage des Vertrags.
///
/// Der Filter wird durchgereicht, wie er ist: Seine Grammatik ist dieselbe für
/// Oberfläche, `ListFlows` und Kommandozeile (`backlog/sprint-2.md` HUM-026),
/// und ein unbekannter Schlüssel ist dort ein Befund mit `RECORDER_002`, nicht
/// eine stillschweigend leere Liste. Ohne `include_passthrough` kommt
/// `passthrough:false` dazu — derselbe Filter, den auch der Ereignisstrom legt.
///
/// # Errors
///
/// `IPC_005`, wenn `order_by` oder `cursor` nicht lesbar sind.
fn flow_query(request: &v1::ListFlowsRequest) -> Result<FlowQuery, Diagnostic> {
    let mut filter = request.filter.trim().to_owned();
    if !request.include_passthrough {
        if !filter.is_empty() {
            filter.push(' ');
        }
        filter.push_str("passthrough:false");
    }
    let (sort, desc) = order_of(&request.order_by)?;
    let cursor = if request.cursor.is_empty() {
        None
    } else {
        Some(decode_cursor(&request.cursor)?)
    };
    Ok(FlowQuery {
        filter,
        sort,
        desc,
        limit: request.limit,
        cursor,
    })
}

/// Sortierschlüssel und Richtung aus `ListFlowsRequest.order_by`.
///
/// Leer heißt „nach Ankunft, neueste zuerst". Ein Schlüssel, den die
/// Aufzeichnung nicht sortieren kann, wird abgelehnt und nicht durch einen
/// anderen ersetzt: Eine Liste in einer Reihenfolge, die niemand verlangt hat,
/// sähe aus wie die verlangte.
///
/// # Errors
///
/// `IPC_005` mit der Liste der gültigen Schlüssel.
fn order_of(order_by: &str) -> Result<(SortKey, bool), Diagnostic> {
    let (key, descending) = validate::order_by(order_by)?;
    let sort = match key {
        "host" => SortKey::Host,
        "duration" => SortKey::Duration,
        "size" => SortKey::Size,
        // `received_at` und alles, was [`crate::validate::order_by`] darauf
        // abbildet. Ein anderer Name kommt von dort nicht zurück.
        _ => SortKey::Ts,
    };
    Ok((sort, descending))
}

/// Der Cursor der nächsten Seite als Text des Vertrags.
///
/// Er trägt genau die drei Felder, die die Aufzeichnung braucht
/// (`backlog/CONVENTIONS.md` 4.14), und ist für den Klienten undurchsichtig:
/// Er reicht ihn zurück, wie er ihn bekommen hat.
fn encode_cursor(cursor: &Cursor) -> String {
    let sort = match &cursor.sort {
        None => String::new(),
        Some(CursorKey::Int(value)) => format!("i{value}"),
        Some(CursorKey::Text(value)) => format!("t{value}"),
    };
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(format!("{}\u{1f}{}\u{1f}{sort}", cursor.ts, cursor.id))
}

/// Liest einen Cursor zurück.
///
/// # Errors
///
/// `IPC_005`, wenn der Text nicht von [`encode_cursor`] stammt. Geraten wird
/// nichts: Ein halb gelesener Cursor lieferte eine Seite, die weder lückenlos
/// noch doppelfrei wäre.
fn decode_cursor(text: &str) -> Result<Cursor, Diagnostic> {
    let refuse = || {
        Diagnostic::builder(codes::IPC_005, Severity::Error)
            .why(format!(
                "{text:?} is not a cursor from this background service; ask again without a cursor to \
                 start at the first page"
            ))
            .build()
    };
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_error| refuse())?;
    let decoded = String::from_utf8(raw).map_err(|_error| refuse())?;
    let mut parts = decoded.split('\u{1f}');
    let ts: i64 = parts
        .next()
        .ok_or_else(refuse)?
        .parse()
        .map_err(|_error| refuse())?;
    let id = parts.next().ok_or_else(refuse)?.to_owned();
    let sort = match parts.next().unwrap_or_default() {
        "" => None,
        rest => match rest.split_at(1) {
            ("i", value) => Some(CursorKey::Int(value.parse().map_err(|_error| refuse())?)),
            ("t", value) => Some(CursorKey::Text(value.to_owned())),
            _ => return Err(refuse()),
        },
    };
    if parts.next().is_some() {
        return Err(refuse());
    }
    Ok(Cursor { ts, id, sort })
}

/// Die Prüfsumme aus einem [`v1::BodyRef`].
///
/// # Errors
///
/// `IPC_005`, wenn sie keine 32 Bytes hat. Ein gekürzter Hash zeigte auf einen
/// anderen Inhalt oder auf keinen.
fn body_hash(wire: &v1::BodyRef) -> Result<[u8; 32], Diagnostic> {
    validate::body_hash(wire)
}

/// Der Anfang des Anfrage-Bodys für die Anzeige.
///
/// Steht der Body in der Datenbank, kommt er von dort; sonst aus dem
/// Blob-Speicher. Scheitert das Lesen, bleibt die Vorschau leer und der Grund
/// steht im Protokoll: Der vollständige Inhalt kommt ohnehin über `GetBody`,
/// und eine erfundene Vorschau wäre schlimmer als keine.
async fn preview_of(recorder: &Recorder, detail: &RecordedDetail) -> String {
    let Some(message) = detail
        .messages
        .iter()
        .find(|message| message.dir == Dir::Request)
    else {
        return String::new();
    };
    if let Some(inline) = message.body.inline.as_ref() {
        return convert::body_preview(inline);
    }
    if message.body.size == 0 {
        return String::new();
    }
    match recorder.read_body(&message.body).await {
        Ok(bytes) => convert::body_preview(&bytes),
        Err(error) => {
            tracing::warn!(
                flow = %detail.summary.id,
                why = %error,
                "the request body could not be read for the preview"
            );
            String::new()
        }
    }
}

/// Jeder Flow der Registry in ihrer Wire-Form, nach Ankunft.
fn summaries_of(registry: &FlowRegistry, domains: Option<&DomainTable>) -> Vec<v1::FlowSummary> {
    let mut rows = registry.list(&FlowFilter::default());
    rows.sort_unstable_by_key(|row| row.id);
    rows.into_iter()
        .filter_map(|row| registry.get(row.id))
        .map(|record| convert::record_to_summary(&record, domains))
        .collect()
}

/// Füttert das Gedächtnis der Enden mit jedem Ereignis der Registry, im
/// selben Augenblick, in dem die Registry es fortschreibt (GitHub #144):
/// Der Datensatz ist dann noch da, auch wenn die Registry ihn gleich danach
/// vergisst, und kein Rückstand eines Zuhörers verliert ein Ende.
fn feed_ledger(registry: &FlowRegistry, ledger: Arc<crate::status::outcomes::Ledger>) {
    registry.observe_with(Arc::new(move |event, record| {
        // Was das Ledger nicht braucht (`ResponseChunk` vor allem), kostet
        // unter der Sperre des Datensatzes nichts.
        if !crate::status::outcomes::Ledger::wants(event) {
            return;
        }
        let facts = crate::status::outcomes::FlowFacts {
            session_id: record.session.to_string(),
            host: record.request.authority.host.to_string(),
            error: record.error.clone().unwrap_or_default(),
            passthrough: record.decision_source == Some(humanitl_core::DecisionSource::Passthrough),
            peer: record.peer,
            code: record
                .send_refusal
                .as_ref()
                .map(|diagnostic| diagnostic.code.as_str().to_owned())
                .unwrap_or_default(),
        };
        let id = record.id;
        ledger.observe(event, &|flow| (flow == id).then(|| facts.clone()));
    }));
}

/// Woraus der echte Daemon den Stand seiner Sitzungen baut (GitHub #144):
/// die Sandbox für die Sitzung, die Warteschlange für die gehaltenen
/// Anfragen, die Registry für die Flows, und für die Probleme des Diensts
/// Aufzeichnung, Audit-Log und Ereignisstrom.
struct DaemonStatusSource {
    queue: Arc<HoldQueue>,
    registry: Arc<FlowRegistry>,
    sandbox: Option<SandboxService>,
    intercept: Option<Arc<humanitl_core::InterceptPause>>,
    recorder: Option<Recorder>,
    audit: Option<AuditHandle>,
    lags: Arc<LagRecord>,
    version: String,
    ledger: Arc<crate::status::outcomes::Ledger>,
    deadlines: Arc<crate::status::outcomes::Deadlines>,
}

impl crate::status::StatusSource for DaemonStatusSource {
    fn sessions(&self) -> Vec<crate::status::snapshot::SessionFacts> {
        let sessions: Vec<crate::status::snapshot::SessionFacts> = self
            .sandbox
            .as_ref()
            .and_then(SandboxService::status_facts)
            .into_iter()
            .collect();
        // Eine Sitzung, die nicht mehr läuft, braucht ihre Liste der letzten
        // Enden nicht mehr (GitHub #144).
        let live: Vec<String> = sessions
            .iter()
            .map(|facts| facts.sandbox.session_id.clone())
            .collect();
        self.ledger.compact(&live);
        sessions
    }

    fn holding(&self) -> crate::status::snapshot::Holding {
        // Die Frist steht in der Warteschlange als `Instant`; ihre Uhrzeit
        // wird einmal festgelegt und bleibt (`Deadlines`).
        let holds: Vec<crate::status::snapshot::Hold> = self
            .queue
            .pending_ids()
            .into_iter()
            .filter_map(|id| {
                let deadline = self.queue.deadline(id)?;
                let session = self.registry.get(id)?.session;
                let flow_id = id.to_string();
                Some(crate::status::snapshot::Hold {
                    deadline: self.deadlines.wall(&flow_id, deadline),
                    flow_id,
                    session_id: session.to_string(),
                })
            })
            .collect();
        let held: Vec<String> = holds.iter().map(|hold| hold.flow_id.clone()).collect();
        self.deadlines.keep_only(&held);
        crate::status::snapshot::Holding {
            holds,
            queue_bytes: self.queue.queue_bytes(),
        }
    }

    fn outcomes(
        &self,
        session_id: &str,
        detached: Option<std::time::SystemTime>,
    ) -> crate::status::outcomes::Outcomes {
        self.ledger.outcomes(session_id, detached)
    }

    fn paused(&self) -> bool {
        self.intercept
            .as_deref()
            .is_some_and(|pause| pause.status().paused_since.is_some())
    }

    fn problems(&self) -> Vec<Diagnostic> {
        let mut problems: Vec<Diagnostic> = self
            .recorder
            .as_ref()
            .map(Recorder::outage)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, diagnostic)| diagnostic)
            .collect();
        if let Some(dropped) = self
            .audit
            .as_ref()
            .map(AuditHandle::dropped)
            .filter(|dropped| *dropped > 0)
        {
            problems.push(
                Diagnostic::builder(codes::AUDIT_006, Severity::Error)
                    .why(format!(
                        "{dropped} audit event(s) were never written: the audit writer had \
                         already ended"
                    ))
                    .build(),
            );
        }
        if let Some(lost) = self
            .audit
            .as_ref()
            .map(AuditHandle::events_dropped)
            .filter(|lost| *lost > 0)
        {
            problems.push(
                Diagnostic::builder(codes::LIMIT_006, Severity::Warning)
                    .why(format!(
                        "{lost} flow event(s) never reached the tamper-evident log: its writer \
                         fell behind the event stream, and the log records only the gap \
                         (audit.events_dropped)"
                    ))
                    .build(),
            );
        }
        problems.extend(self.lags.problem());
        problems
    }

    fn version(&self) -> String {
        self.version.clone()
    }

    fn wakes(&self) -> crate::status::Wakes {
        crate::status::Wakes::Core(self.registry.subscribe())
    }
}

/// Zerlegt einen Body in die Stücke, die `GetBody` streamt.
///
/// Die Stückelung selbst steht in [`crate::body::chunks`], damit der Fake
/// dieselbe benutzt; hier wird sie nur in den Strom gelegt, den tonic will.
fn body_stream(bytes: &Bytes, encoding_left: &str) -> BoxStream<Result<v1::BodyChunk, Status>> {
    let chunks: Vec<Result<v1::BodyChunk, Status>> = crate::body::chunks(bytes, encoding_left)
        .into_iter()
        .map(Ok)
        .collect();
    Box::pin(tokio_stream::iter(chunks))
}

/// Die Liste der Backends, gemessen an `sandbox` und der Anforderung des
/// Sandbox-Profils (HUM-432, HUM-440).
fn listed_backends(
    sandbox: &humanitl_config::SandboxRef,
    profile_backend: &str,
    paths: &humanitl_config::Paths,
    searches: &humanitl_sandbox::BackendSearches,
    deadline: Option<Instant>,
) -> v1::SandboxBackendList {
    convert::backend_list_to_proto(
        &humanitl_sandbox::list_backends_within(
            sandbox,
            profile_backend,
            paths,
            searches,
            deadline,
        ),
        humanitl_sandbox::IsolationLevel::from(sandbox.min_isolation),
    )
}

/// Die Liste der Backends ohne Plan: an der Konfiguration ohne Wunsch, wie
/// sie jetzt auf der Platte steht. `SandboxBackends` ohne Plan und
/// `Onboarding` (GitHub #231) antworten damit.
///
/// Blockiert: Die Suche startet kurze Programme.
fn backends_without_plan(
    paths: &humanitl_config::Paths,
    service: Option<&SandboxService>,
    searches: &humanitl_sandbox::BackendSearches,
    deadline: Option<Instant>,
) -> Result<v1::SandboxBackendList, Diagnostic> {
    let resolved = humanitl_config::resolve(
        &humanitl_config::ProfileSelection::default(),
        None,
        paths.env(),
        &[],
    )?;
    let sandbox = resolved.config.sandbox;
    // Was das Sandbox-Profil verlangt, wie beim Start (`SANDBOX_036`). Ohne
    // Sandbox-Dienst und bei einem Profil, das sich nicht lesen lässt,
    // verlangt es nichts: Den Befund dazu nennt der Plan, und der Start
    // scheitert an ihm, welches Backend auch gewählt ist.
    let profile_backend = service
        .and_then(|service| service.profile_backend(&sandbox.profile).ok())
        .unwrap_or_else(|| humanitl_sandbox::AUTO_BACKEND.to_owned());
    Ok(listed_backends(
        &sandbox,
        &profile_backend,
        paths,
        searches,
        deadline,
    ))
}

/// Die Stufen für den ersten Lauf: wie [`backends_without_plan`], und jede
/// Stufe unter dem eigenen Kernel, die dort startbar heißt, hat einmal eine
/// leere Sandbox gestartet (GitHub #346,
/// [`crate::onboarding::checked_by_a_start`]). Ein gelungener Start gilt aus
/// dem Zwischenspeicher des Doctors weiter.
fn started_levels(
    paths: &humanitl_config::Paths,
    service: Option<&SandboxService>,
    searches: &humanitl_sandbox::BackendSearches,
    deadline: Option<Instant>,
    sandbox: &humanitl_config::SandboxRef,
) -> Result<v1::SandboxBackendList, Diagnostic> {
    let mut list = backends_without_plan(paths, service, searches, deadline)?;
    let shim = humanitl_sandbox::doctor::locate_shim();
    crate::onboarding::checked_by_a_start(&mut list, |name| {
        let Some(&listed) = humanitl_sandbox::LISTED_BACKENDS
            .iter()
            .find(|listed| **listed == name)
        else {
            return Ok(());
        };
        humanitl_sandbox::doctor::start_check(listed, sandbox, paths, &shim)
    });
    Ok(list)
}

/// Die Zeilen von `Doctor`, die aus der Konfiguration kommen, hinter denen
/// der Maschine: der Weg hinaus, je Agent der isolierten Installation eine
/// Zeile, die Inferenz, die Regel-Datei und die Programme für eine
/// Installation in Isolation. `chosen` sagt, welche Agenten der Mensch
/// gewählt hat (GitHub #265); `resolved` ist die Konfiguration ohne Projekt.
fn configured_lines(
    report: &mut v1::DoctorReport,
    setup: &DoctorSetup,
    lock: &humanitl_config::agents::SourceLock,
    resolved: Option<&humanitl_config::Resolved>,
    chosen: &crate::doctor_agents::DoctorAgents,
) {
    // Der Weg hinaus, wie die Datei ihn jetzt sagt (HUM-511).
    let egress = crate::egress::configured(&setup.paths)
        .map(|config| config.egress)
        .unwrap_or_default();
    crate::egress::insert_doctor_line(report, &egress);
    // Je Agent aus dem Depot eine Zeile (HUM-518): Version und
    // Anmeldung aus dem Depot, nie aus einem Start des Programms.
    let agents = crate::agents::configured(&setup.paths);
    if let Ok(config) = &agents {
        crate::agents::insert_doctor_lines(report, &setup.paths, config, lock, chosen);
    }
    // Wohin die Inferenz des Agenten der Vorgabe geht (HUM-516,
    // GitHub #265), aus der Konfiguration ohne Projekt, wie sie
    // jetzt auf der Platte steht.
    if let Some(resolved) = resolved {
        crate::cloud::insert_doctor_line(
            report,
            chosen.config(),
            resolved.origin(humanitl_config::LlmCloud::KEY),
        );
    }
    // Ob `rules.yaml` sich lesen lässt, und welche Regel fehlt
    // (HUM-561); frisch von der Platte, wie der nächste Start sie
    // läse.
    crate::rules_doctor::insert_doctor_line(report, &setup.paths.rules_path());
    // Die Programme dieses Rechners, die eine Installation in
    // Isolation braucht (GitHub #188), gesucht wie vor einem
    // Lauf: im Sandbox-Profil der Konfiguration.
    let search = agents.ok().and_then(|config| {
        crate::sandbox::load_profile(&setup.paths, &config.sandbox.profile)
            .ok()
            .map(|profile| crate::agent_install::host_search(&profile))
    });
    crate::agent_install::insert_doctor_line(report, search.as_ref(), chosen);
    // Eine gespeicherte Wahl der entfallenen Stufe (GitHub #297).
    if let Some(resolved) = resolved {
        crate::removed_level::insert_doctor_line(report, resolved);
    }
}

#[tonic::async_trait]
impl v1::humanitl_server::Humanitl for IpcServer {
    type SubscribeStream = BoxStream<Result<v1::FlowEvent, Status>>;
    type GetBodyStream = BoxStream<Result<v1::BodyChunk, Status>>;
    type SandboxStream = BoxStream<Result<v1::SandboxEvent, Status>>;
    type TerminalStream = BoxStream<Result<v1::TerminalOutput, Status>>;
    type DiscoverLlmStream = BoxStream<Result<v1::DiscoverResult, Status>>;
    type UpdateStream = BoxStream<Result<v1::UpdateEvent, Status>>;
    type SessionsStream = BoxStream<Result<v1::SessionsEvent, Status>>;

    /// Der Stand jeder Sitzung (GitHub #144, [`crate::status`]).
    async fn sessions(
        &self,
        request: Request<v1::SessionsRequest>,
    ) -> Result<Response<Self::SessionsStream>, Status> {
        let stream = self
            .status
            .answer(self.status_source(), request.into_inner())
            .map(Ok);
        Ok(Response::new(Box::pin(stream)))
    }

    async fn get_info(&self, _request: Request<()>) -> Result<Response<v1::Info>, Status> {
        let mut info = self.info.clone();
        // Der Stand der Pause reist mit jedem `GetInfo`, also mit jedem
        // Herzschlag der Oberfläche (HUM-407).
        info.intercept = self.intercept.as_deref().map(|pause| {
            crate::intercept::stamped(
                crate::convert::intercept_status_to_proto(pause.status()),
                &info.session_id,
            )
        });
        Ok(Response::new(info))
    }

    async fn subscribe(
        &self,
        request: Request<v1::SubscribeRequest>,
    ) -> Result<Response<Self::SubscribeStream>, Status> {
        Ok(Response::new(self.event_stream(&request.into_inner())))
    }

    /// Eine Seite der Flow-Historie.
    ///
    /// Mit Aufzeichnung kommt sie aus der Datenbank und umfasst damit auch
    /// frühere Sitzungen; ohne sie aus der Registry dieser Sitzung.
    async fn list_flows(
        &self,
        request: Request<v1::ListFlowsRequest>,
    ) -> Result<Response<v1::FlowPage>, Status> {
        let request = request.into_inner();
        // Der Sortierschlüssel wird geprüft, bevor feststeht, woher die Seite
        // kommt: Ohne Aufzeichnung antwortete der Dienst sonst auf einen
        // Schlüssel, den er nicht sortieren kann, mit der Vorgabereihenfolge —
        // also anders als mit Aufzeichnung und anders als der Fake.
        let (_, descending) = validate::order_by(&request.order_by)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let Some(recorder) = self.recorder.as_ref() else {
            return Ok(Response::new(self.page(&request, descending)));
        };
        self.recorded_page(recorder, &request)
            .await
            .map(Response::new)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))
    }

    /// Entscheidet einen oder mehrere wartende Flows.
    ///
    /// Ein Stapel entscheidet, soweit er kann: jedes Ergebnis trägt seinen
    /// eigenen Befund. Hat die Anfrage aber gar nichts bewirkt — der häufigste
    /// Fall ist die einzelne Id eines Flows, der nicht mehr wartet —, dann ist
    /// das ein Fehler der Anfrage und kein Erfolg mit leerem Inhalt: der
    /// Aufruf endet mit dem Befund des ersten Flows, bei `IPC_003` also mit
    /// `FailedPrecondition`.
    async fn decide(
        &self,
        request: Request<v1::DecideRequest>,
    ) -> Result<Response<v1::DecideResponse>, Status> {
        let request = request.into_inner();
        // Erst lesen, dann wirken: die Prüfungen und ihre Reihenfolge stehen in
        // [`crate::validate`] und gelten für den Fake genauso.
        let decision = match validate::decide_plan(&request, self.body_cap_bytes)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?
        {
            validate::DecidePlan::Decide(decision) => decision,
            validate::DecidePlan::RefuseEach(diagnostic) => {
                let results = request
                    .flow_ids
                    .iter()
                    .map(|text| refused(text, diagnostic.clone()).0)
                    .collect();
                return Ok(Response::new(v1::DecideResponse {
                    results,
                    created_rule_id: String::new(),
                    created_rule: None,
                }));
            }
        };

        // Erst die Regel, dann die Entscheidung: scheitert das Anlegen, wird
        // nichts entschieden (`backlog/sprint-2.md`, HUM-027). Der umgekehrte
        // Weg hinterließe einen freigegebenen Flow und einen Menschen, der
        // glaubt, die Freigabe gelte ab jetzt für alle.
        let created = match request.remember.as_ref() {
            None => None,
            Some(rule) => {
                let service = self
                    .rules_or_refuse()
                    .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
                Some(
                    service
                        .remember(rule)
                        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?,
                )
            }
        };

        let (results, refusals): (Vec<v1::DecideResult>, Vec<Option<Diagnostic>>) = request
            .flow_ids
            .iter()
            .map(|text| self.decide_one(text, &decision, &request.acknowledged_findings))
            .unzip();

        if results.iter().all(|result| !result.applied) {
            // Nichts entschieden heißt: die Anfrage hat nichts bewirkt. Die
            // Regel, die nur zu dieser Entscheidung gehörte, wird deshalb
            // wieder zurückgenommen.
            if let (Some(rule), Some(service)) = (created.as_ref(), self.rules.as_ref())
                && let Ok(id) = humanitl_core::RuleId::parse(&rule.rule_id)
            {
                service.forget(id);
            }
            let first = refusals
                .into_iter()
                .flatten()
                .next()
                .unwrap_or_else(|| not_held(&NotHeld::Unknown { id: FlowId::nil() }));
            return Err(diagnostic_to_status(&first));
        }

        Ok(Response::new(v1::DecideResponse {
            results,
            created_rule_id: created
                .as_ref()
                .map(|rule| rule.rule_id.clone())
                .unwrap_or_default(),
            created_rule: created,
        }))
    }

    /// Alles, was zu einem Flow aufgezeichnet wurde.
    ///
    /// Ohne Aufzeichnung bleibt der Datensatz der laufenden Sitzung; er trägt
    /// die Anfrage, aber weder Antwort-Kopfzeilen noch Funde. Kennt weder die
    /// Aufzeichnung noch die Registry den Flow, ist das `NOT_FOUND` und kein
    /// leerer Erfolg: Ein leeres Detail sähe aus wie ein Flow ohne Inhalt.
    async fn get_flow(
        &self,
        request: Request<v1::FlowRef>,
    ) -> Result<Response<v1::FlowDetail>, Status> {
        let request = request.into_inner();
        let id = validate::flow_id(&request.flow_id)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        if let Some(recorder) = self.recorder.as_ref()
            && let Some(detail) = self
                .recorded_detail(recorder, id)
                .await
                .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?
        {
            let detail = self.with_live_request(recorder, id, detail);
            return Ok(Response::new(
                self.with_live_diagnostics(recorder, id, detail),
            ));
        }
        self.registry
            .get(id)
            .map(|record| {
                let detail = convert::record_to_detail(&record, self.domains.as_deref());
                Response::new(self.registry_detail(detail, &record.request, &record.diagnostics))
            })
            .ok_or_else(|| unknown_flow(id))
    }

    /// Der Inhalt eines Bodys, in Stücken.
    ///
    /// Ohne Aufzeichnung gibt es keinen Ort, an dem ein Body läge: Der Proxy
    /// hält ihn nur, solange die Anfrage läuft. Das ist dann kein
    /// `UNIMPLEMENTED` — die RPC gibt es —, sondern der Befund, dass dieser
    /// Daemon ohne Aufzeichnung läuft.
    ///
    /// Mit `BodyRef.decoded` nimmt der Daemon die Kodierung aus
    /// `BodyRef.content_encoding` ab, soweit er sie kann, und sagt in jedem
    /// Stück, was noch darauf liegt ([`crate::body::deliver`], HUM-119).
    /// Gespeichert bleibt, was auf der Leitung war; entpackt wird erst hier,
    /// beim Ausliefern.
    async fn get_body(
        &self,
        request: Request<v1::BodyRef>,
    ) -> Result<Response<Self::GetBodyStream>, Status> {
        let wire = request.into_inner();
        // Erst die Anfrage lesen, dann nachsehen, ob dieser Daemon sie
        // beantworten kann: Ein `sha256`, das keines ist, bleibt auch mit
        // Aufzeichnung unlesbar, und der Fake — der keine hat — antwortet
        // sonst auf dieselbe Anfrage etwas anderes.
        body_hash(&wire).map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let recorder = self.recorder.as_ref().ok_or_else(|| {
            diagnostic_to_status(
                &Diagnostic::builder(codes::RECORDER_001, Severity::Error)
                    .why(
                        "this background service runs without a recording; bodies are only kept while the \
                         request is in flight"
                            .to_owned(),
                    )
                    .build(),
            )
        })?;
        let bytes = self
            .read_body(recorder, &wire)
            .await
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let (bytes, encoding_left) = crate::body::deliver(
            &wire,
            bytes,
            self.decode_cap_bytes,
            self.max_decompress_ratio,
        );
        Ok(Response::new(body_stream(&bytes, &encoding_left)))
    }

    /// Liest oder ändert den Regelsatz.
    ///
    /// Jede Antwort trägt den vollständigen Regelsatz danach. Was die Anfrage
    /// nicht ausführen konnte, ist ein Fehler des Aufrufs, kein Erfolg mit
    /// leerem Inhalt; nur `reload` legt seine Befunde in die Antwort, weil
    /// dabei die alten Regeln in Kraft bleiben und der Client sie sehen soll.
    async fn rules(
        &self,
        request: Request<v1::RulesRequest>,
    ) -> Result<Response<v1::RulesResponse>, Status> {
        // Die Prüfung „ohne Operation ist keine Anfrage" steht genau einmal, in
        // [`crate::validate::rules_op`], und wird genau einmal gerufen, aus
        // [`RulesService::apply`]. Sie hier zusätzlich zu wiederholen, machte
        // ihre Entfernung dort unbemerkbar.
        let service = self
            .rules_or_refuse()
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        service
            .apply(request.into_inner())
            .await
            .map(Response::new)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))
    }

    /// Was der Agent bekommt, und Start und Stopp (HUM-040).
    ///
    /// Der Strom endet, wenn die Operation beantwortet ist; er bleibt nicht
    /// offen. Ein Client, der zusehen will, fragt nach jeder Änderung erneut —
    /// die Ereignisse einer laufenden Sitzung (Terminal, Isolationsprüfungen)
    /// kommen mit HUM-041 und HUM-042 dazu.
    async fn sandbox(
        &self,
        request: Request<v1::SandboxRequest>,
    ) -> Result<Response<Self::SandboxStream>, Status> {
        let sandbox = self.sandbox.as_ref().ok_or_else(|| {
            diagnostic_to_status(
                &Diagnostic::builder(codes::IPC_006, Severity::Error)
                    .why(
                        "this background service runs without a sandbox, so it cannot say what an agent \
                         would get or start one"
                            .to_owned(),
                    )
                    .build(),
            )
        })?;
        Ok(Response::new(Box::pin(
            sandbox.stream(request.into_inner()).map(Ok),
        )))
    }

    /// Das Terminal der laufenden Sitzung (HUM-042).
    ///
    /// Ein Schreiber, beliebig viele Leser. Der Strom endet mit `close`, mit
    /// dem Agenten oder mit einem Befund; er schließt nie das Pseudoterminal.
    /// Ohne Sandbox antwortet er wie die `Sandbox`-RPC mit `IPC_006` —
    /// hier allerdings als `Diagnostic` im Strom und nicht als Status, denn
    /// der Vertrag hat für diesen Fall ein Feld
    /// (`TerminalOutput.diagnostic`), und ein Client, der schon liest, soll
    /// den Grund an derselben Stelle finden wie jeden anderen.
    async fn terminal(
        &self,
        request: Request<tonic::Streaming<v1::TerminalInput>>,
    ) -> Result<Response<Self::TerminalStream>, Status> {
        let sandbox = self.sandbox.clone();
        let input = crate::server_stub::plain_stream(request.into_inner());
        let open = move |wanted: &v1::terminal_input::Open| {
            match sandbox.as_ref() {
            Some(sandbox) => sandbox.terminal_for(wanted),
            None => Err(Diagnostic::builder(codes::IPC_006, Severity::Error)
                .why(
                    "this background service runs without a sandbox, so there is no terminal to open again"
                        .to_owned(),
                )
                .build()),
        }
        };
        Ok(Response::new(Box::pin(
            crate::terminal::serve(open, input).map(Ok),
        )))
    }

    /// Prüfung, Ende, Seiten und Export der Audit-Kette (HUM-156,
    /// [`crate::audit`]).
    ///
    /// Eine gebrochene Kette ist eine Antwort (`ok: false` samt `AUDIT_001`),
    /// kein Fehler. Ein Fehler ist, was nicht geht: eine Anfrage, die so nicht
    /// gilt, ein Log, das sich nicht lesen lässt, ein Export, der sich nicht
    /// schreiben lässt.
    async fn audit(
        &self,
        request: Request<v1::AuditRequest>,
    ) -> Result<Response<v1::AuditResponse>, Status> {
        let Some(service) = self.audit_log.as_ref() else {
            return Err(diagnostic_to_status(
                &Diagnostic::builder(codes::IPC_006, Severity::Error)
                    .why(
                        "this background service runs without an audit log, so there is no chain to check, \
                         list or write"
                            .to_owned(),
                    )
                    .build(),
            ));
        };
        service
            .answer(&request.into_inner())
            .await
            .map(Response::new)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))
    }

    /// Die Konfiguration, wie der nächste Start sie lädt, frisch aus den
    /// Dateien (HUM-069, [`config_rpc::snapshot`]).
    ///
    /// Frisch und nicht aus der Auflösung des Daemon-Starts: Das Formular
    /// zeigt, was in `config.toml` steht, und ein `SetConfig` von eben gehört
    /// dazu, auch wenn der laufende Daemon den Wert erst nach seinem Neustart
    /// liest.
    async fn get_config(
        &self,
        request: Request<v1::GetConfigRequest>,
    ) -> Result<Response<v1::ConfigSnapshot>, Status> {
        let v1::GetConfigRequest {
            include_schema,
            project_id,
            include_catalog,
            language,
        } = request.into_inner();
        let paths = self.doctor.paths.clone();
        // Die Konfiguration eines Projekts aus dem Register (HUM-532) oder
        // eines Ordners (HUM-534): sein Projekt-Profil und, im Register,
        // seine Projektwahl mit der Herkunft `project-choice`. Ein
        // unbekanntes Projekt löst ohne Wahl auf, ohne Fehler.
        let target = crate::projects::config_target(self.recorder.as_ref(), &project_id)
            .await
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let locks = self.policy_locks();
        let scope = config_rpc::CatalogScope {
            policy: locks.clone(),
            source_lock: self.source_lock(),
            offers_disposable: self
                .info
                .capabilities
                .iter()
                .any(|name| name == "sandbox.disposable"),
        };
        let mut snapshot = tokio::task::spawn_blocking(move || match target {
            crate::projects::ConfigTarget::Project(row) => {
                config_rpc::project_snapshot(&paths, &locks, &row)
            }
            crate::projects::ConfigTarget::Folder(folder) => {
                config_rpc::folder_snapshot(&paths, &locks, &folder)
            }
            crate::projects::ConfigTarget::Global => config_rpc::snapshot_with(&paths, &locks),
        })
        .await
        .map_err(|error| diagnostic_to_status(&unfinished("GetConfig", &error)))?;
        if include_schema {
            snapshot.json_schema = humanitl_config::json_schema().to_string();
        }
        if include_catalog {
            snapshot.catalog = Some(config_rpc::catalog_for(&snapshot, &language, &scope));
        }
        Ok(Response::new(snapshot))
    }

    /// Setzt eine Einstellung des Formulars oder eine CA-Variable der Sandbox
    /// in `config.toml`, und nur diese (HUM-151, HUM-069, [`config_rpc`]).
    ///
    /// Die Datei wird in [`tokio::task::spawn_blocking`] gelesen und
    /// geschrieben, wie die Prüfungen des Doctors.
    async fn set_config(
        &self,
        request: Request<v1::SetConfigRequest>,
    ) -> Result<Response<v1::ConfigSnapshot>, Status> {
        let v1::SetConfigRequest {
            key,
            value,
            expected_server,
        } = request.into_inner();
        let paths = self.doctor.paths.clone();
        let lock = self.source_lock();
        let policy = self.policy_locks();
        let written = key.clone();
        let snapshot = tokio::task::spawn_blocking(move || {
            config_rpc::set_locked(&paths, &key, &value, &expected_server, &lock, &policy)
        })
        .await
        .map_err(|error| diagnostic_to_status(&unfinished("SetConfig", &error)))?
        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        // Nur die globale Ebene: `SetConfig` schreibt nie eine Projektwahl.
        self.config_events.publish([written], "");
        Ok(Response::new(snapshot))
    }

    /// Prüft die Maschine, auf der dieser Daemon läuft (HUM-075).
    ///
    /// Derselbe Bericht, den `humanitl doctor` ausgibt: Beide rufen
    /// [`humanitl_sandbox::doctor::run`] über denselben [`DoctorProbe`], und
    /// keiner von beiden hat eine eigene Prüfung (ADR-018).
    ///
    /// Zwei Dinge sind hier anders als in der Kommandozeile, und beide sind
    /// Tatsachen und keine Wahl:
    ///
    /// - Die Zeile `daemon` ist nicht gemessen. Wer diese Antwort liest, hat
    ///   den Daemon erreicht; ein Daemon kann aber nicht sagen, ob ein anderer
    ///   Client ihn erreicht. Der Beleg sagt genau das.
    /// - Die Zeile `llm` ist nicht gemessen. Der Auftrag (`DoctorRequest`)
    ///   hat kein Feld, in dem jemand um eine Verbindung bitten könnte — und
    ///   eine Verbindung, um die niemand gebeten hat, baut dieser Daemon nicht
    ///   auf. Gemessen wird sie über `ProbeLlm` (HUM-039).
    ///
    /// Dazu je Sandbox-Backend eine Gruppe (HUM-436,
    /// [`humanitl_sandbox::doctor::backend_groups`]), gemessen an der
    /// Konfiguration ohne Projekt, wie sie jetzt auf der Platte steht. Mit
    /// `DoctorRequest.probe` startet der Daemon je zugelassenem, verfügbarem
    /// Backend eine leere Sandbox mit seinem Shim; ohne startet er nichts.
    /// Lässt sich die Konfiguration nicht lesen, fehlen die Gruppen, und der
    /// Rest des Berichts steht trotzdem da.
    ///
    /// Die Prüfungen lesen Dateien und starten kurze Programme; das läuft in
    /// [`tokio::task::spawn_blocking`], damit eine hängende Probe die Laufzeit
    /// nicht anhält.
    ///
    /// Die Backends suchen nebeneinander, neben den Zeilen der Maschine, und
    /// über das Gedächtnis des Daemons (HUM-502,
    /// [`humanitl_sandbox::BackendSearches`]). Nennt der Aufrufer eine Frist
    /// (`grpc-timeout`, die App immer), antwortet der Daemon in ihr: Eine
    /// Suche, die dann noch läuft, steht als Zeile `available` ohne Messung
    /// da, und die übrigen Gruppen sind vollständig (Modul `deadline`).
    /// Ohne Frist, wie aus der Kommandozeile, wartet er auf jede Suche.
    async fn doctor(
        &self,
        request: Request<v1::DoctorRequest>,
    ) -> Result<Response<v1::DoctorReport>, Status> {
        let deadline = crate::deadline::search_deadline(request.metadata(), Instant::now());
        let probe = request.into_inner().probe;
        let setup = self.doctor.clone();
        let lock = self.source_lock();
        let searches = self.searches.clone();
        let socket = setup.paths.daemon_socket();
        let daemon = humanitl_sandbox::doctor::DaemonFacts::NotTried {
            socket,
            why: "this report comes from the background service itself, which cannot tell whether a client \
                  reaches it"
                .to_owned(),
        };
        // Der zuletzt benutzte Agent zählt für den Agenten der Vorgabe wie
        // beim Start (GitHub #214) und als gewählt (GitHub #265). Lässt sich
        // die Aufzeichnung nicht lesen oder fehlt sie, zählt jeder Agent als
        // gewählt, damit kein echtes Problem zum Hinweis wird.
        let last_used: Option<Option<String>> = match self.recorder.as_ref() {
            Some(recorder) => recorder.last_started_agent().await.ok(),
            None => None,
        };
        let old_credentials = self
            .recorder
            .as_ref()
            .and_then(humanitl_recorder::Recorder::old_credentials);
        let report = tokio::task::spawn_blocking(move || {
            let setup = setup.refreshed();
            let resolved = humanitl_config::resolve(
                &humanitl_config::ProfileSelection::default(),
                None,
                setup.paths.env(),
                &[],
            )
            .ok();
            let sandbox = resolved
                .as_ref()
                .map(|resolved| resolved.config.sandbox.clone());
            // Welche Agenten der Mensch gewählt hat (GitHub #265): Nur sie
            // warnen oder scheitern, und die Zeilen `agent`, `llm` und
            // `inference` sprechen vom Agenten der Vorgabe.
            let chosen = resolved.as_ref().map_or_else(
                crate::doctor_agents::DoctorAgents::default,
                |resolved| {
                    crate::doctor_agents::DoctorAgents::of(
                        &setup.paths,
                        resolved,
                        &lock,
                        last_used
                            .as_ref()
                            .map_or(crate::doctor_agents::LastUsed::Unknown, |last| {
                                crate::doctor_agents::LastUsed::Known(last.as_deref())
                            }),
                    )
                },
            );
            let mode = if probe {
                humanitl_sandbox::doctor::ProbeMode::Start {
                    shim: humanitl_sandbox::doctor::locate_shim(),
                }
            } else {
                humanitl_sandbox::doctor::ProbeMode::Cached
            };
            // Die Backends suchen, während die Zeilen der Maschine gelesen
            // werden (HUM-502): Beides zusammen bleibt so unter der Frist
            // des Aufrufers, nicht unter der Summe.
            std::thread::scope(|scope| {
                let groups = scope.spawn(|| {
                    sandbox.as_ref().map(|sandbox| {
                        humanitl_sandbox::doctor::backend_groups_within(
                            sandbox,
                            &setup.paths,
                            &mode,
                            &searches,
                            deadline,
                        )
                    })
                });
                let (adapter, llm) = if resolved.is_some() {
                    (
                        chosen.default_agent().to_owned(),
                        setup.llm_facts().for_agent(chosen.config()),
                    )
                } else {
                    (setup.adapter.clone(), setup.llm_facts())
                };
                let machine = DoctorProbe::new(setup.paths.env())
                    .with_agent(adapter, setup.agent_command.clone())
                    .with_isolated_agent(chosen.default_isolated());
                let mut report = convert::doctor_report_to_proto(&humanitl_sandbox::doctor::run(
                    &machine.collect(daemon, llm),
                ));
                configured_lines(&mut report, &setup, &lock, resolved.as_ref(), &chosen);
                report
                    .checks
                    .extend(old_credentials.as_ref().map(old_credentials_line));
                if let (Ok(Some(groups)), Some(resolved)) = (groups.join(), resolved.as_ref()) {
                    let levels = crate::own_kernel::Levels::of(resolved);
                    let groups = crate::own_kernel::with_lower_level_in(&levels, groups);
                    report.backends = convert::doctor_backends_to_proto(&groups);
                }
                report
            })
        })
        .await
        .map_err(|error| Status::internal(format!("the doctor did not finish: {error}")))?;
        Ok(Response::new(report))
    }

    /// Sucht LLM-Server im eigenen Netz (HUM-076).
    ///
    /// Nur auf ausdrücklichen Wunsch: Diese RPC ist der Klick, und ohne sie
    /// entsteht keine einzige Verbindung. Der Scan läuft im Daemon, im
    /// Host-Netz, nie in der Sandbox; er ist kein Fluss und erscheint in keiner
    /// Warteschlange.
    ///
    /// Das Netz kommt aus der Anfrage oder, wenn sie keines nennt, aus der
    /// Vorgaberoute. Weiter als ein `/24` geht die Suche nicht — die Weigerung
    /// steht als `LLM_008` in der Antwort, statt still ein größeres Netz
    /// abzuklopfen.
    async fn discover_llm(
        &self,
        request: Request<v1::DiscoverRequest>,
    ) -> Result<Response<Self::DiscoverLlmStream>, Status> {
        let request = request.into_inner();
        let probe = self.llm_probe.as_ref().ok_or_else(|| {
            let diagnostic = self.llm_probe_error.clone().unwrap_or_else(no_probe);
            diagnostic_to_status(&diagnostic)
        })?;
        // Ein Port jenseits von `u16` ist keine Portnummer. Er wird nicht
        // still übergangen, sonst fiele eine Liste aus lauter Unsinn auf die
        // Vorgabe zurück und der Aufrufer hielte sie für befolgt.
        let ports: Vec<u16> = request
            .ports
            .iter()
            .map(|port| {
                u16::try_from(*port).map_err(|_error| {
                    diagnostic_to_status(
                        &Diagnostic::builder(codes::LLM_008, Severity::Error)
                            .why(format!("{port} is not a port number"))
                            .build(),
                    )
                })
            })
            .collect::<Result<Vec<u16>, Status>>()?;

        // Das eigene Netz steht immer fest, auch wenn der Aufrufer eines
        // nennt: Ein fremdes `/24` ist genauso breit wie das eigene und
        // trotzdem das Netz von jemand anderem. Die Suche bleibt darin, und
        // die Schleife gehört dazu — dort läuft Ollama, wenn es auf demselben
        // Rechner läuft.
        let local = humanitl_proxy::local_net()
            .await
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let loopback = Subnet::local_24(Ipv4Addr::LOCALHOST);
        let subnet = if request.subnet.is_empty() {
            local.subnet
        } else {
            let asked = Subnet::parse(&request.subnet)
                .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
            if !local.subnet.contains(asked) && !loopback.contains(asked) {
                return Err(diagnostic_to_status(
                    &Diagnostic::builder(codes::LLM_008, Severity::Error)
                        .why(format!(
                            "{asked} is not inside the network of this machine ({}): the search \
                             stays in the network it belongs to, and scanning someone else's is \
                             not what this button promises",
                            local.subnet
                        ))
                        .build(),
                ));
            }
            asked
        };
        tracing::info!(
            %subnet,
            interface = %local.interface,
            "searching for LLM servers"
        );
        let scan = Scan::new(subnet)
            .with_ports(ports)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?
            .first(vec![Ipv4Addr::LOCALHOST, local.own]);

        // Ein eigener Egress für den Scan: Er trägt die kurze Frist der Suche
        // (200 ms), während die Probe die längere der Verbindung behält.
        let sweep: Arc<dyn Egress> = Arc::new(Direct::new(CONNECT_TIMEOUT));
        let probe = Arc::clone(probe);
        // Zwei Kanäle statt einem: Dazwischen zählt `relay_scan` die Treffer
        // und vermerkt die Suche im Audit-Log, sobald sie endet (HUM-076,
        // HUM-050). Geht der Aufrufer, lässt das Relais den inneren Empfänger
        // fallen, und der Scan bricht ab wie vorher.
        let (found_tx, found_rx) = tokio::sync::mpsc::channel(16);
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        let searched = LlmDiscover {
            subnet: subnet.to_string(),
            ports: scan.ports.clone(),
            found: 0,
        };
        tokio::spawn(relay_scan(found_rx, tx, self.audit.clone(), searched));
        tokio::spawn(async move { humanitl_proxy::discover(probe, sweep, &scan, found_tx).await });
        Ok(Response::new(Box::pin(
            tokio_stream::wrappers::ReceiverStream::new(rx)
                .map(|found| Ok(convert::found_to_proto(&found))),
        )))
    }

    /// Prüft genau den Endpunkt, den der Aufrufer nennt (HUM-039).
    ///
    /// Nichts davon läuft in der Sandbox, nichts davon ändert etwas: zwei
    /// `GET` auf zwei feste Pfade, keine Weiterleitung, und ein
    /// Zugangsschlüssel nur, wenn der Auftrag ihn verlangt
    /// (`IpcServer::probe_key`, HUM-140). Was der Endpunkt nicht beantwortet
    /// hat, steht als Befund in der Antwort und nie als erfundene Modellliste.
    async fn probe_llm(
        &self,
        request: Request<v1::ProbeLlmRequest>,
    ) -> Result<Response<v1::ProbeLlmResponse>, Status> {
        let mut request = request.into_inner();
        // Der eingetippte Schlüssel verlässt die Nachricht sofort in eine
        // Hülle, die beim Fallenlassen überschrieben wird, auch auf jedem
        // frühen Rückweg unten (HUM-140, Review).
        let typed = Zeroizing::new(std::mem::take(&mut request.api_key));
        // Dieselbe Reihenfolge wie beim Fake und wie bei `GetBody` und `Rules`:
        // erst die Anfrage lesen, dann fragen, ob dieser Daemon sie beantworten
        // kann. Ein Endpunkt, der keine URL ist, bleibt auch mit Probe keine;
        // andersherum antwortete ein Daemon ohne Probe auf denselben Unsinn
        // `IPC_006`, der Fake dagegen `LLM_007`.
        let endpoint = validate::llm_endpoint(&request.endpoint)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let probe = self.llm_probe.as_ref().ok_or_else(|| {
            let diagnostic = self.llm_probe_error.clone().unwrap_or_else(no_probe);
            diagnostic_to_status(&diagnostic)
        })?;
        // Die Probe klemmt die Frist selbst auf `MAX_TIMEOUT_MS`; hier steht
        // nur die Umrechnung, und `0` heißt die Vorgabe.
        let timeout = match request.timeout_ms {
            0 => None,
            ms => Some(Duration::from_millis(u64::from(ms))),
        };
        let key = self
            .probe_key(&endpoint, &typed, request.use_stored_key, &request.server)
            .await
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let result = probe
            .probe_with_key(&endpoint, timeout, key.as_ref())
            .await
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        Ok(Response::new(convert::probe_result_to_proto(&result)))
    }

    /// Der Zugangsschlüssel des Modells: Stand, setzen, entfernen (HUM-140,
    /// [`llm_key`]). Keine Antwort trägt den Schlüssel.
    async fn llm_key(
        &self,
        request: Request<v1::LlmKeyRequest>,
    ) -> Result<Response<v1::LlmKeyStatus>, Status> {
        let request = request.into_inner();
        let paths = self.doctor.paths.clone();
        let keys = self.key_store();
        let changes = !matches!(request.op, Some(v1::llm_key_request::Op::Status(_)) | None);
        let touched = crate::policy_guard::of_llm_key(&request);
        // Eine Sperre der Firmenvorgabe gilt vor dem Schlüsselbund (HUM-534).
        crate::policy_guard::refuse(&touched, &self.policy_locks())
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let status = tokio::task::spawn_blocking(move || llm_key::answer(&paths, &keys, request))
            .await
            .map_err(|error| diagnostic_to_status(&unfinished("LlmKey", &error)))?
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        if changes {
            self.config_events.publish(touched, "");
        }
        Ok(Response::new(status))
    }

    /// Der Entscheidungs-Proxy hinter Humanitl (HUM-511, [`crate::egress`]):
    /// Stand, Prüfung der Verbindung, Zugangsdaten. Keine Antwort trägt die
    /// Zugangsdaten.
    async fn egress(
        &self,
        request: Request<v1::EgressRequest>,
    ) -> Result<Response<v1::EgressStatus>, Status> {
        let mut request = request.into_inner();
        let paths = self.doctor.paths.clone();
        let keys = self.key_store();
        let active = self.egress.clone();
        let check = matches!(request.op, Some(v1::egress_request::Op::CheckConnection(_)));
        let checked = if check {
            // Die Datei, wie sie jetzt steht: Wer eben den Proxy eingetragen
            // hat, prüft ihn vor dem Neustart.
            let config = {
                let paths = paths.clone();
                tokio::task::spawn_blocking(move || crate::egress::configured(&paths))
                    .await
                    .map_err(|error| diagnostic_to_status(&unfinished("Egress", &error)))?
                    .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?
            };
            Some(Upstream::check_decision_proxy(&config, Some(keys.clone())).await)
        } else {
            None
        };
        let op = request.op.take();
        crate::policy_guard::refuse(
            crate::policy_guard::of_egress(op.as_ref()),
            &self.policy_locks(),
        )
        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let changes = matches!(
            op,
            Some(v1::egress_request::Op::SetAuth(_) | v1::egress_request::Op::RemoveAuth(_))
        );
        let mut status =
            tokio::task::spawn_blocking(move || crate::egress::answer(&paths, &keys, &active, op))
                .await
                .map_err(|error| diagnostic_to_status(&unfinished("Egress", &error)))?
                .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        if let Some(result) = checked {
            let (host, port) = Upstream::CHECK_TARGET;
            status.check_target = format!("{host}:{port}");
            match result {
                Ok(()) => status.reachable = true,
                Err(diagnostic) => status
                    .diagnostics
                    .insert(0, convert::diagnostic_to_proto(&diagnostic)),
            }
        }
        if changes {
            self.config_events.publish(["egress.proxy_auth_ref"], "");
        }
        Ok(Response::new(status))
    }

    /// Das Agent-Depot (HUM-518, [`crate::agents`]): Stand, Quelle setzen,
    /// Depot entfernen. Nichts davon startet ein Programm aus dem Depot.
    async fn agents(
        &self,
        request: Request<v1::AgentsRequest>,
    ) -> Result<Response<v1::AgentsStatus>, Status> {
        let op = request.into_inner().op;
        // Der Schlüssel, den `SetSource` schreibt (Review HUM-534): Er reist
        // mit `config_changed`; eine leere Liste bleibt dem Unbekannten.
        let written = match &op {
            Some(v1::agents_request::Op::SetSource(set)) => {
                Some(format!("agents.{}.source", set.agent.trim()))
            }
            Some(v1::agents_request::Op::SetEncryption(_)) => {
                Some(humanitl_sandbox::agent::depot::seal::SETTING.to_owned())
            }
            _ => None,
        };
        crate::policy_guard::refuse(
            crate::policy_guard::of_agents(op.as_ref()),
            &self.policy_locks(),
        )
        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        // Install and update are a maintenance session of the sandbox
        // service (HUM-563); the answer is the state once the run stands.
        let op = match crate::agents::maintenance_of(op.as_ref()) {
            Some((task, wish)) => {
                let sandbox = self
                    .sandbox
                    .as_ref()
                    .ok_or_else(|| diagnostic_to_status(&crate::agents::no_sandbox_service()))?;
                sandbox
                    .maintain(
                        &wish.agent,
                        task,
                        crate::agents::wanted_version(&wish.version),
                    )
                    .await
                    .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
                Some(v1::agents_request::Op::Status(
                    v1::agents_request::Status::default(),
                ))
            }
            None => op,
        };
        let op = self.hand_to_running_run(op).await?;
        // Auf Wunsch eines Menschen jeden Anbieter nach seiner aktuellen
        // Version fragen (GitHub #203), auch mit `agents.auto_update = "off"`.
        let updates = self.agent_updates();
        if let Some(v1::agents_request::Op::Status(status)) = &op
            && status.check_versions
        {
            let only = Some(status.agent.trim().to_owned()).filter(|agent| !agent.is_empty());
            let read = self.doctor.paths.clone();
            let config = tokio::task::spawn_blocking(move || crate::agents::configured(&read))
                .await
                .map_err(|error| diagnostic_to_status(&unfinished("Agents", &error)))?
                .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
            let _checked = updates.check(&config, true, only.as_deref()).await;
        }
        let decided = crate::agents::config_decision_of(op.as_ref());
        let paths = self.doctor.paths.clone();
        let lock = self.source_lock();
        let in_use = self.sandbox.as_ref().and_then(SandboxService::depot_in_use);
        let keys = self.credential_keys();
        let asked = decided.as_ref().map(|(agent, _)| agent.clone());
        let (mut status, waited) = tokio::task::spawn_blocking(move || {
            // Ob vor der Entscheidung ein Vorschlag auf der Platte lag
            // (HUM-521): nur dann ersetzt ihr Ergebnis einen beendeten Lauf.
            let waited = asked
                .as_deref()
                .and_then(humanitl_sandbox::agent::depot::recipe::known)
                .is_some_and(|agent| {
                    humanitl_sandbox::agent::depot::account::pending_dir(&paths, agent.id).is_dir()
                });
            crate::agents::answer(&paths, &lock, in_use.as_deref(), &keys, op).map(|mut state| {
                // Was über neuere Versionen bekannt ist (GitHub #203); eine
                // Konfiguration, die sich nicht lesen lässt, zeigt `off`.
                let config = crate::agents::configured(&paths).unwrap_or_default();
                updates.annotate(&mut state, &config);
                (state, waited)
            })
        })
        .await
        .map_err(|error| diagnostic_to_status(&unfinished("Agents", &error)))?
        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        if let Some(sandbox) = self.sandbox.as_ref() {
            if let Some((agent, accepted)) = decided.as_ref() {
                sandbox.config_decided(agent, *accepted, waited);
            }
            crate::agents::with_maintenance(&mut status, &sandbox.maintenance_runs());
            crate::agents::with_writeback_refusals(&mut status, &sandbox.writeback_refusals());
        }
        // Läufe nur, wenn der Daemon jetzt eine Sitzung starten könnte
        // (HUM-521); ohne Sandbox-Dienst nie.
        crate::agents::with_startable(
            &mut status,
            self.sandbox.as_ref().is_some_and(SandboxService::can_start),
        );
        if let Some(key) = written {
            self.config_events.publish([key], "");
        }
        Ok(Response::new(status))
    }

    /// Das Projektregister (HUM-532, [`crate::projects`]): Liste, ein
    /// Projekt mit seiner Wahl, Projektwahl speichern. Nichts davon löscht.
    async fn projects(
        &self,
        request: Request<v1::ProjectsRequest>,
    ) -> Result<Response<v1::ProjectsResponse>, Status> {
        let deadline = crate::deadline::search_deadline(request.metadata(), Instant::now());
        let request = request.into_inner();
        // Die Bitte an die App braucht weder Aufzeichnung noch Register
        // (HUM-539).
        if let Some(v1::projects_request::Op::OpenInApp(asked)) = &request.op {
            return self
                .app_requests
                .open_in_app(asked)
                .map(Response::new)
                .map_err(|diagnostic| diagnostic_to_status(&diagnostic));
        }
        let saving = matches!(&request.op, Some(v1::projects_request::Op::SaveChoice(_)));
        let response = crate::projects::answer(self.projects_context(deadline), request)
            .await
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        // Das Projekt aus der Antwort, nicht aus der Anfrage: Eine Wahl, die
        // an ihrem Ordner gespeichert wurde, trägt keine Kennung (HUM-538).
        let saved = if saving {
            response
                .project
                .as_ref()
                .map(|project| project.project_id.clone())
        } else {
            None
        };
        publish_project_changes(&self.config_events, saved.as_deref(), &response);
        Ok(Response::new(response))
    }

    /// Der erste Lauf (GitHub #231, [`crate::onboarding`]): Stand, Ende,
    /// zurücksetzen. Die Stufen wie `SandboxBackends` ohne Plan, die Agenten
    /// wie `Agents.status` samt den Wartungsläufen dieses Dienstes. Fragt
    /// keinen Anbieter und startet nichts außer der Suche der Backends und
    /// einer leeren Sandbox je Stufe unter dem eigenen Kernel, solange keine
    /// gelungene im Zwischenspeicher des Doctors steht (GitHub #346); die
    /// leichte Form (`Status.light`, GitHub #237) nimmt die Stufen aus der
    /// letzten Messung und startet nichts.
    async fn onboarding(
        &self,
        request: Request<v1::OnboardingRequest>,
    ) -> Result<Response<v1::OnboardingStatus>, Status> {
        let deadline = crate::deadline::search_deadline(request.metadata(), Instant::now());
        let op = request.into_inner().op;
        let finishing = matches!(op, Some(v1::onboarding_request::Op::Finish(_)));
        let light = crate::onboarding::asks_light(op.as_ref());
        let levels = self.onboarding_levels.clone();
        let paths = self.doctor.paths.clone();
        let service = self.sandbox.clone();
        let searches = self.searches.clone();
        let lock = self.source_lock();
        let locks = self.policy_locks();
        let in_use = self.sandbox.as_ref().and_then(SandboxService::depot_in_use);
        let keys = self.credential_keys();
        let runs = self
            .sandbox
            .as_ref()
            .map(SandboxService::maintenance_runs)
            .unwrap_or_default();
        let (status, changed) = tokio::task::spawn_blocking(move || {
            let registry = humanitl_sandbox::AdapterRegistry::builtin();
            // Stufen, Konfiguration und Agenten, wie sie jetzt auf der Platte
            // stehen; nach `finish` noch einmal, damit die Antwort die
            // gehobene Untergrenze schon zeigt. Die leichte Form nimmt die
            // Stufen der letzten Messung.
            let measure = |light: bool| {
                let resolved = crate::agents::resolved(&paths)?;
                let backends = levels.levels(light, || {
                    started_levels(
                        &paths,
                        service.as_ref(),
                        &searches,
                        deadline,
                        &resolved.config.sandbox,
                    )
                })?;
                let mut agents = crate::agents::status(
                    &paths,
                    &resolved.config,
                    &lock,
                    in_use.as_deref(),
                    &keys,
                );
                crate::agents::with_maintenance(&mut agents, &runs);
                Ok::<_, Diagnostic>((resolved, backends, agents))
            };
            let answer = |measured: &(
                humanitl_config::Resolved,
                v1::SandboxBackendList,
                v1::AgentsStatus,
            ),
                          op: Option<v1::onboarding_request::Op>| {
                let (resolved, backends, agents) = measured;
                let context = crate::onboarding::Context {
                    registry: &registry,
                    paths: &paths,
                    resolved,
                    backends,
                    agents,
                    locks: &locks,
                    source_lock: &lock,
                    no_isolated_installs: cfg!(target_os = "macos"),
                };
                crate::onboarding::answer(&context, op)
            };
            let measured = measure(light)?;
            let before = (
                measured.0.config.sandbox.min_isolation,
                measured.0.config.sandbox.backend,
            );
            let status = answer(&measured, op)?;
            if !finishing {
                return Ok::<_, Diagnostic>((status, Vec::new()));
            }
            // Die Stufen hängen am gewählten Backend und an der Untergrenze.
            // Blieben beide, gilt die Messung von eben: Eine zweite Suche
            // kostete auf einem beschäftigten Rechner Sekunden, in denen die
            // Person auf „Weiter" wartet (GitHub #274).
            let written = crate::agents::resolved(&paths)?.config.sandbox;
            let same = (written.min_isolation, written.backend) == before;
            let after = measure(same)?;
            let mut changed = Vec::new();
            if after.0.config.sandbox.backend != before.1 {
                changed.push(crate::onboarding::BACKEND_KEY);
            }
            if after.0.config.sandbox.min_isolation != before.0 {
                changed.push(crate::onboarding::MIN_ISOLATION_KEY);
            }
            let status = answer(
                &after,
                Some(v1::onboarding_request::Op::Status(
                    v1::onboarding_request::Status::default(),
                )),
            )?;
            Ok((status, changed))
        })
        .await
        .map_err(|error| diagnostic_to_status(&unfinished("Onboarding", &error)))?
        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        if !changed.is_empty() {
            self.config_events.publish(changed, "");
        }
        Ok(Response::new(status))
    }

    /// Die Pause des Abfangens (HUM-407, [`crate::intercept`]): lesen,
    /// pausieren, wieder einschalten. Jeder Wechsel geht zusätzlich als
    /// `FlowEvent.intercept` an alle Abonnenten und ins Audit-Log.
    async fn intercept(
        &self,
        request: Request<v1::InterceptRequest>,
    ) -> Result<Response<v1::InterceptStatus>, Status> {
        crate::intercept::answer(
            self.intercept.as_deref(),
            &request.into_inner(),
            &self.info.session_id,
        )
        .map(Response::new)
        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))
    }

    /// Die Sandbox-Backends dieses Systems (HUM-432,
    /// [`humanitl_sandbox::list_backends`]).
    ///
    /// Ohne Plan gemessen an der Konfiguration ohne Wunsch, wie sie jetzt
    /// auf der Platte steht, mit dem Projekt-Profil des gespeicherten
    /// Ordners: Ihr `sandbox.backend` ist das gewählte, ihre
    /// Untergrenze die, an der jeder Eintrag gemessen wird, und ihr
    /// Sandbox-Profil das, dessen Anforderung an das Backend gilt. Mit Plan
    /// (HUM-440) an der Konfiguration, die ein Start mit diesem Plan bekäme
    /// ([`crate::SandboxService::plan_sandbox`]): Ein Projekt-Profil, das die
    /// Untergrenze hebt, steht damit schon in der Liste und nicht erst im
    /// Befund des Starts, auch für einen anderen Ordner, ein Profil der
    /// Sitzung oder `Plan.backend`. Ein Daemon ohne Sandbox-Dienst kennt keinen Plan
    /// und antwortet wie ohne. Die Antwort fragt das System wie die Suche vor
    /// einem Start und startet nichts; das läuft in
    /// [`tokio::task::spawn_blocking`], weil die Suche kurze Programme
    /// startet. Die Antwort braucht keine laufende Sandbox: Welche Backends
    /// es gibt, ist eine Tatsache des Systems.
    ///
    /// Die Suche teilt das Gedächtnis mit `Doctor` und hält die Frist des
    /// Aufrufers wie dort (HUM-502): Ein Backend, dessen Suche noch läuft,
    /// steht als nicht verfügbar mit `DOCTOR_012` („still being checked")
    /// da, die übrigen vollständig.
    async fn sandbox_backends(
        &self,
        request: Request<v1::SandboxBackendsRequest>,
    ) -> Result<Response<v1::SandboxBackendList>, Status> {
        let deadline = crate::deadline::search_deadline(request.metadata(), Instant::now());
        let paths = self.doctor.paths.clone();
        let service = self.sandbox.clone();
        let searches = self.searches.clone();
        let plan = request.into_inner().plan;
        let list = tokio::task::spawn_blocking(move || match (plan, service.as_ref()) {
            (Some(plan), Some(service)) => {
                let (sandbox, profile_backend) = service.plan_sandbox(&plan)?;
                Ok::<_, Diagnostic>(listed_backends(
                    &sandbox,
                    &profile_backend,
                    &paths,
                    &searches,
                    deadline,
                ))
            }
            (_, service) => backends_without_plan(&paths, service, &searches, deadline),
        })
        .await
        .map_err(|error| Status::internal(format!("the backend list did not finish: {error}")))?
        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        Ok(Response::new(list))
    }

    /// Die gespeicherten Modellserver (HUM-289, [`llm_servers`]). Ein
    /// Wechsel gilt ab der nächsten Sitzung; keine Antwort trägt einen
    /// Schlüssel.
    async fn llm_servers(
        &self,
        request: Request<v1::LlmServersRequest>,
    ) -> Result<Response<v1::LlmServerList>, Status> {
        let request = request.into_inner();
        let changes = !matches!(
            request.op,
            Some(v1::llm_servers_request::Op::List(_)) | None
        );
        crate::policy_guard::refuse(
            crate::policy_guard::of_llm_servers(&request),
            &self.policy_locks(),
        )
        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let paths = self.doctor.paths.clone();
        let keys = self.key_store();
        let sandbox = self.sandbox.clone();
        let list = tokio::task::spawn_blocking(move || {
            // Den aktiven Server entfernt der Dienst nur, solange keine
            // Sitzung läuft oder startet (HUM-289, Review E).
            let idle = |work: &mut dyn FnMut()| match &sandbox {
                Some(sandbox) => sandbox.while_idle(work),
                None => llm_servers::always_idle(work),
            };
            let no_start = |work: &mut dyn FnMut()| match &sandbox {
                Some(sandbox) => sandbox.while_no_start(work),
                None => llm_servers::always_idle(work),
            };
            let gates = llm_servers::Gates {
                idle: &idle,
                no_start: &no_start,
            };
            llm_servers::answer(&paths, &keys, &gates, &request)
        })
        .await
        .map_err(|error| diagnostic_to_status(&unfinished("LlmServers", &error)))?
        .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        if changes {
            self.config_events.publish(
                [
                    "llm.servers",
                    "llm.active",
                    "llm.server",
                    "llm.endpoint",
                    "llm.models",
                    "llm.api_key_ref",
                ],
                "",
            );
        }
        Ok(Response::new(list))
    }

    /// Updates von Humanitl selbst (HUM-382).
    ///
    /// `Check` fragt GitHub, wenn `force` gesetzt ist oder `update.check` an
    /// ist (Vorgabe aus, GitHub #204) und der letzte Versuch einen Tag
    /// zurückliegt, und antwortet sonst
    /// mit dem gemerkten Stand. `Apply` prüft das Manifest neu, lädt, prüft
    /// und tauscht; der Strom trägt den Fortschritt.
    async fn update(
        &self,
        request: Request<v1::UpdateRequest>,
    ) -> Result<Response<Self::UpdateStream>, Status> {
        let Some(self_update) = self.self_update.clone() else {
            return Err(diagnostic_to_status(
                &Diagnostic::builder(codes::UPDATE_001, Severity::Error)
                    .why(
                        "this background service could not build its connection to GitHub"
                            .to_owned(),
                    )
                    .build(),
            ));
        };
        match request.into_inner().op {
            Some(v1::update_request::Op::Check(check)) => {
                let event = self.update_check(&self_update, &check).await?;
                Ok(Response::new(Box::pin(tokio_stream::once(Ok(event)))))
            }
            Some(v1::update_request::Op::Apply(apply)) => {
                let rx = self.update_apply(self_update, &apply).await?;
                Ok(Response::new(Box::pin(
                    tokio_stream::wrappers::ReceiverStream::new(rx),
                )))
            }
            None => Err(diagnostic_to_status(
                &Diagnostic::builder(codes::IPC_006, Severity::Error)
                    .why("an Update request needs check or apply".to_owned())
                    .build(),
            )),
        }
    }

    /// Eine weitere Shell in der laufenden Sandbox (HUM-299).
    ///
    /// Ohne Sandbox wie `Terminal`: `IPC_006`. Jeder Befund geht als Status
    /// hinaus; die Antwort trägt die Kennung, unter der `Terminal` das
    /// Terminal der Shell öffnet.
    async fn exec(
        &self,
        request: Request<v1::ExecRequest>,
    ) -> Result<Response<v1::ExecResponse>, Status> {
        let Some(sandbox) = self.sandbox.as_ref() else {
            return Err(diagnostic_to_status(
                &Diagnostic::builder(codes::IPC_006, Severity::Error)
                    .why(
                        "this background service runs without a sandbox, so there is nothing to open a shell \
                         in"
                        .to_owned(),
                    )
                    .build(),
            ));
        };
        sandbox
            .exec(request.into_inner())
            .await
            .map(Response::new)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))
    }

    /// Was ein Sandbox-Lauf im Projektverzeichnis hinterlassen hat.
    ///
    /// Dieselbe Reihenfolge wie bei `GetBody` und `ProbeLlm`: erst die Anfrage
    /// lesen, dann fragen, ob dieser Daemon sie beantworten kann. Eine Kennung,
    /// die keine ist, bleibt auch mit Aufzeichnung keine; andersherum
    /// antwortete ein Daemon ohne Aufzeichnung auf denselben Unsinn
    /// `RECORDER_001` und der Fake `IPC_005`.
    async fn get_session_summary(
        &self,
        request: Request<v1::SessionSummaryRef>,
    ) -> Result<Response<v1::SessionSummary>, Status> {
        let sandbox = validate::sandbox_id(&request.into_inner().sandbox_id)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let recorder = self.recorder.as_ref().ok_or_else(|| {
            diagnostic_to_status(
                &Diagnostic::builder(codes::RECORDER_001, Severity::Error)
                    .why(
                        "this background service runs without a recording, so no summary of an earlier \
                         sandbox run was kept"
                            .to_owned(),
                    )
                    .build(),
            )
        })?;
        Self::stored_summary(recorder, sandbox)
            .await
            .map(Response::new)
            .map_err(|diagnostic| crate::server_stub::missing_status(&diagnostic))
    }
}

/// Der Befund, wenn der Arbeitsfaden einer RPC nicht zu Ende kam (Panik oder
/// Abbruch beim Beenden des Daemons). Geschrieben ist dann nichts, oder es ist
/// nicht bekannt; der Befund sagt das, statt einen nackten `INTERNAL` zu
/// schicken (HUM-069, Review).
fn unfinished(rpc: &str, error: &tokio::task::JoinError) -> Diagnostic {
    Diagnostic::builder(codes::IPC_006, Severity::Error)
        .why(format!(
            "{rpc} did not finish: its worker thread ended early ({error}); nothing it did can \
             be relied on, so read the state again or repeat the call"
        ))
        .fix(FixAction::CopyCommand("humanitl daemon status".to_owned()))
        .build()
}

/// Baut den Verbindungsstapel der Endpunkt-Probe aus der Konfiguration.
///
/// Ein **eigener** Stapel, nicht der des Proxys, und zwar mit Absicht: Der
/// Zähler des Proxy-Resolvers belegt, dass vor einer Freigabe kein Name
/// aufgelöst wird (ADR-006, Escape-Test 3). Eine Auflösung, die ein Mensch im
/// Setup selbst angestoßen hat, gehört nicht in diesen Beweis. Die
/// Einstellungen sind dieselben (`resolver.*`, `limits.*`), also verhält sich
/// die Probe gegenüber `ollama.lan` genauso wie später der Proxy.
///
/// Die Vertrauensanker sind die des Upstreams, nicht die Humanitl-CA: Die
/// Probe redet mit dem Endpunkt, nicht mit dem Agenten. Welche das sind,
/// entscheidet `tls.trust_system_store` wie im Proxy (HUM-257).
fn build_llm_probe(config: &Config) -> Result<LlmProbe, Diagnostic> {
    let resolver = Arc::new(ResolverPort::from_config(&config.resolver)?);
    let client_tls = ClientTls::configured(config.tls.trust_system_store, &[], false)?;
    let upstream = Upstream::new(
        Arc::new(Direct::new(Duration::from_secs(
            config.limits.connect_timeout_secs,
        ))),
        resolver as Arc<dyn Resolver>,
        client_tls,
        config.resolver.prefer,
        Duration::from_secs(config.limits.header_timeout_secs),
    );
    Ok(LlmProbe::new(upstream))
}

impl IpcServer {
    /// Wo der Daemon vermerkt, welche Version er zuletzt an welches Ziel
    /// installiert hat (HUM-382, Untergrenze gegen Downgrades).
    fn update_ledger(&self) -> std::path::PathBuf {
        self.doctor.paths.data_dir().join("update-installed.json")
    }

    /// Der AppImage-Pfad einer Anfrage, wenn er leer ist oder der Daemon ihm
    /// traut ([`crate::update::appimage_trusted`]).
    fn trusted_appimage<'a>(&self, requested: &'a str) -> Result<&'a str, Diagnostic> {
        if requested.is_empty() {
            return Ok(requested);
        }
        let data = self.doctor.paths.data_dir();
        if crate::update::appimage_trusted(
            Path::new(requested),
            &data.join(crate::update::APPIMAGE_RECORD),
            &self.update_ledger(),
        ) {
            Ok(requested)
        } else {
            Err(Diagnostic::builder(codes::UPDATE_004, Severity::Error)
                .why(
                    "the AppImage named in the request is not the one this background service was installed \
                     from; start Humanitl from its AppImage once, then update"
                        .to_owned(),
                )
                .build())
        }
    }

    /// `Update(Check)` (HUM-382): fragt, wenn es fällig oder verlangt ist,
    /// und antwortet mit dem Stand.
    async fn update_check(
        &self,
        self_update: &SelfUpdate,
        check: &v1::update_request::Check,
    ) -> Result<v1::UpdateEvent, Status> {
        let updates = &self.updates;
        // Dieselbe Rückholung wie vor `Apply`, aber nur, wenn gerade keines
        // läuft: Ein laufender Tausch ist kein stehen gebliebener.
        // Ein AppImage-Pfad, dem der Daemon nicht traut, zählt für `Check`
        // nicht: weder Rückholung noch Erkennung über ihn.
        let appimage = self.trusted_appimage(&check.appimage).unwrap_or_default();
        if let Ok(_guard) = Arc::clone(&updates.updater.applying).try_lock_owned() {
            update_recover(updates, appimage)
                .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        }
        let install = update_install(updates, appimage);
        let paths = self.doctor.paths.clone();
        // Kam das Lesen nicht zu Ende, gilt die Vorgabe: aus (GitHub #204).
        let enabled = tokio::task::spawn_blocking(move || update_check_enabled(&paths))
            .await
            .unwrap_or(false);
        let now = std::time::SystemTime::now();
        if check.force || (enabled && updates.updater.due(now)) {
            updates.updater.attempted(now);
            match self_update.latest(install.manifest()).await {
                Ok(release) => {
                    let version = release.version.to_string();
                    let floor = crate::update::installed_floor(
                        &install,
                        env!("CARGO_PKG_VERSION"),
                        &self.update_ledger(),
                    );
                    updates.updater.record(
                        crate::update::Offer {
                            newer: crate::update::above_floor(&version, floor),
                            version,
                            size: release.size,
                        },
                        now,
                    );
                }
                Err(diagnostic) if check.force => {
                    return Err(diagnostic_to_status(&diagnostic));
                }
                Err(diagnostic) => tracing::info!(
                    code = %diagnostic.code,
                    why = %diagnostic.why,
                    "the daily update check failed"
                ),
            }
        }
        Ok(v1::UpdateEvent {
            event: Some(v1::update_event::Event::Status(
                updates.updater.status(&install),
            )),
        })
    }

    /// `Update(Apply)` (HUM-382): alle Prüfungen vor dem ersten Byte, dann
    /// eine Aufgabe, die lädt, prüft und tauscht.
    async fn update_apply(
        &self,
        self_update: Arc<SelfUpdate>,
        apply: &v1::update_request::Apply,
    ) -> Result<tokio::sync::mpsc::Receiver<Result<v1::UpdateEvent, Status>>, Status> {
        let Ok(guard) = Arc::clone(&self.updates.updater.applying).try_lock_owned() else {
            return Err(diagnostic_to_status(
                &Diagnostic::builder(codes::UPDATE_005, Severity::Error)
                    .why("another update is being installed right now".to_owned())
                    .build(),
            ));
        };
        // Unter der Sperre und vor allem anderen, auch vor jeder Anfrage ins
        // Netz: einen stehen gebliebenen Tausch zurückholen. Erst danach gibt
        // es ein Ziel, das die Erkennung findet (Review zu HUM-382).
        // Ein AppImage-Pfad aus der Anfrage, der nicht vermerkt ist, wird vor
        // jeder Änderung im Dateisystem abgelehnt.
        let appimage = self
            .trusted_appimage(&apply.appimage)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        update_recover(&self.updates, appimage)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let install = update_install(&self.updates, appimage);
        crate::update::refusal(&install)
            .map_or(Ok(()), |diagnostic| Err(diagnostic_to_status(&diagnostic)))?;
        let release = self_update
            .latest(install.manifest())
            .await
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let version = release.version.to_string();
        let ledger = self.update_ledger();
        let floor = crate::update::installed_floor(&install, env!("CARGO_PKG_VERSION"), &ledger);
        crate::update::offer_matches(&apply.version, &version, floor)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        if matches!(install, crate::update::Install::AppBundle(_)) {
            crate::update::macos_at_least(&release.min_os)
                .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        }
        let work = crate::update::Workdir::create(&self.doctor.paths.runtime_dir().path)
            .map_err(|diagnostic| diagnostic_to_status(&diagnostic))?;
        let (tx, rx) = tokio::sync::mpsc::channel(32);
        let total = release.size;
        let dest = work.path().join("download");
        let fetch = {
            let tx = tx.clone();
            let dest = dest.clone();
            async move {
                let step = (total / 100).max(256 * 1024);
                let mut next = 0;
                self_update
                    .download(&release, &dest, |done| {
                        if done >= next || done == total {
                            next = done.saturating_add(step);
                            crate::update::send_progress(
                                &tx,
                                v1::UpdateStage::Downloading,
                                done,
                                total,
                            );
                        }
                    })
                    .await
            }
        };
        tokio::spawn(crate::update::finish_apply(
            fetch, install, version, work, dest, total, tx, guard, ledger,
        ));
        Ok(rx)
    }
}

/// Eine Runde der automatischen Updates (GitHub #203). Die Konfiguration
/// wird je Runde neu gelesen; lässt sie sich nicht lesen, gilt die Vorgabe
/// `off`, und nichts geht hinaus.
async fn agent_update_round(
    updates: crate::agent_updates::AgentUpdates,
    paths: humanitl_config::Paths,
    sandbox: Option<SandboxService>,
    runner: Option<crate::agent_updates::Runner>,
) -> Vec<&'static str> {
    let read = paths.clone();
    let Ok(Ok(config)) =
        tokio::task::spawn_blocking(move || crate::agents::configured(&read)).await
    else {
        return Vec::new();
    };
    let runner = runner.or_else(|| sandbox.clone().map(crate::agent_updates::runner_of));
    let free = move |agent: &str| crate::agent_updates::free_of(&paths, sandbox.as_ref(), agent);
    updates.tick(&config, runner.as_ref(), &free).await
}

/// Baut den Verbindungsstapel der Updates (HUM-382).
///
/// Wie bei der Endpunkt-Probe ein eigener Stapel mit dem Egress `Direct`:
/// Die Frage nach einem Release ist die eine Verbindung, die der Daemon für
/// sich selbst aufbaut, und sie geht nie über den Proxy der Sandbox. Die
/// Vertrauensanker entscheidet `tls.trust_system_store` wie überall.
fn build_self_update(
    config: &Config,
    source: Result<UpdateSource, Diagnostic>,
) -> Result<SelfUpdate, Diagnostic> {
    let source = source?;
    let resolver = Arc::new(ResolverPort::from_config(&config.resolver)?);
    let client_tls = ClientTls::configured(config.tls.trust_system_store, &[], false)?;
    let upstream = Upstream::new(
        Arc::new(Direct::new(Duration::from_secs(
            config.limits.connect_timeout_secs,
        ))),
        resolver as Arc<dyn Resolver>,
        client_tls,
        config.resolver.prefer,
        Duration::from_secs(config.limits.header_timeout_secs),
    );
    Ok(SelfUpdate::new(upstream, source, env!("CARGO_PKG_VERSION")))
}

/// Der Befund für einen Daemon ohne Endpunkt-Probe.
///
/// `IPC_006` und nicht `IPC_005`: Der Regel-RPC hat damit nichts zu tun, und
/// ein Code, der „Rules-Anfrage ungültig" heißt, schickte den Leser an die
/// falsche Stelle.
fn no_probe() -> Diagnostic {
    Diagnostic::builder(codes::IPC_006, Severity::Error)
        .why(
            "this background service runs without an endpoint probe; llm.endpoint cannot be tested here"
                .to_owned(),
        )
        .build()
}

/// Reicht die Treffer einer Netzsuche an den Aufrufer weiter und vermerkt die
/// Suche im Audit-Log, sobald sie endet (HUM-076, HUM-050).
///
/// Genau ein `llm.discover` je Suche, auch wenn der Aufrufer vorher geht: Die
/// Verbindungsversuche ins Netz haben dann trotzdem stattgefunden. `found`
/// zählt jeden Server, der geantwortet hat, bevor die Suche endete. Der Record
/// ist abgeschickt, bevor der Strom des Aufrufers endet; wer das Ende sieht,
/// findet ihn im Log.
async fn relay_scan<T: Send + 'static>(
    mut found: tokio::sync::mpsc::Receiver<T>,
    out: tokio::sync::mpsc::Sender<T>,
    audit: Option<AuditHandle>,
    mut searched: LlmDiscover,
) {
    while let Some(server) = found.recv().await {
        searched.found += 1;
        if out.send(server).await.is_err() {
            break;
        }
    }
    // Geht der Aufrufer, endet mit diesem Empfänger auch der Scan: Er fängt
    // nichts mehr an und bricht ab, was noch läuft.
    drop(found);
    if let Some(audit) = audit {
        audit.record(None, RecordKind::LlmDiscover(searched));
    }
    drop(out);
}

/// Bindet einen Unix-Socket mit `0600`.
///
/// Scheitert das Setzen der Rechte, bleibt kein offener Socket zurück: ein
/// Socket, den die halbe Maschine öffnen darf, wäre der bequemste Weg an jeder
/// Entscheidung vorbei.
///
/// # Errors
///
/// [`Diagnostic`] mit `DAEMON_004`, wenn Binden oder `chmod` scheitert.
pub fn bind_socket(path: &Path) -> Result<UnixListener, Diagnostic> {
    let listener = UnixListener::bind(path).map_err(|error| {
        Diagnostic::builder(codes::DAEMON_004, Severity::Blocking)
            .why(format!(
                "cannot bind the socket {}: {error}",
                path.display()
            ))
            .build()
    })?;
    if let Err(error) = std::fs::set_permissions(path, Permissions::from_mode(auth::TOKEN_MODE)) {
        drop(listener);
        let _ = std::fs::remove_file(path);
        return Err(Diagnostic::builder(codes::DAEMON_004, Severity::Blocking)
            .why(format!(
                "cannot set 0600 on the socket {}: {error}",
                path.display()
            ))
            .build());
    }
    Ok(listener)
}

/// Bedient den Vertrag auf `socket`, bis `shutdown` fertig ist.
///
/// Reihenfolge, und sie ist wichtig: erst das Token schreiben, dann den Socket
/// binden. Ein Client, der auf den Socket wartet, findet die Datei sonst noch
/// nicht, wenn der Dienst schon antwortet.
///
/// Aufgeräumt wird, was dieser Aufruf angelegt hat: Socket und Token
/// verschwinden, wenn der Dienst endet, auch wenn er mit einem Fehler endet.
/// Eine liegen gebliebene Token-Datei wäre ein Schlüssel zu einem Dienst, den
/// es nicht mehr gibt.
///
/// # Errors
///
/// [`Diagnostic`] mit `DAEMON_004`, wenn Token oder Socket nicht angelegt
/// werden können, und mit `DAEMON_001`, wenn tonic den Dienst abbricht.
pub async fn serve(
    socket: &Path,
    token_path: &Path,
    server: IpcServer,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), Diagnostic> {
    let token = auth::new_token()?;
    auth::write_token(token_path, &token)?;
    let listener = match bind_socket(socket) {
        Ok(listener) => listener,
        Err(diagnostic) => {
            let _ = std::fs::remove_file(token_path);
            return Err(diagnostic);
        }
    };
    tracing::info!(
        socket = %socket.display(),
        token = %token_path.display(),
        "listening"
    );

    let service =
        v1::humanitl_server::HumanitlServer::with_interceptor(server, auth::TokenAuth::new(token));
    // Das Signal wird abgezweigt: tonic hört auf, Verbindungen anzunehmen, und
    // hier beginnt zugleich die Frist aus `SHUTDOWN_GRACE`.
    let (fired, started) = oneshot::channel();
    let signal = async move {
        shutdown.await;
        let _ = fired.send(());
    };
    let serving = Server::builder()
        .add_service(service)
        .serve_with_incoming_shutdown(UnixListenerStream::new(listener), signal);
    tokio::pin!(serving);

    let outcome = tokio::select! {
        result = &mut serving => result,
        _ = started => drain(&mut serving).await,
    };

    let result = outcome.map_err(|error| {
        Diagnostic::builder(codes::DAEMON_001, Severity::Blocking)
            .title("gRPC server aborted")
            .why(format!("serving {} failed: {error}", socket.display()))
            .build()
    });
    let _ = std::fs::remove_file(socket);
    let _ = std::fs::remove_file(token_path);
    tracing::info!("stopped, socket and token removed");
    result
}

/// Lässt laufenden Aufrufen die Frist aus [`SHUTDOWN_GRACE`] und endet dann.
async fn drain<F>(serving: &mut F) -> Result<(), tonic::transport::Error>
where
    F: Future<Output = Result<(), tonic::transport::Error>> + Unpin,
{
    if let Ok(result) = tokio::time::timeout(SHUTDOWN_GRACE, serving).await {
        return result;
    }
    tracing::warn!(
        grace_secs = SHUTDOWN_GRACE.as_secs(),
        "a client kept its connection open past the grace period; closing anyway"
    );
    Ok(())
}

/// Der Weg dieser Installation; `appimage` aus dem Auftrag, leer heißt keins.
fn update_install(updates: &UpdateSetup, appimage: &str) -> crate::update::Install {
    let appimage = (!appimage.is_empty()).then(|| Path::new(appimage));
    crate::update::detect(&updates.exe, appimage, &updates.host)
}

/// [`crate::update::recover_local`] für diese Installation.
fn update_recover(updates: &UpdateSetup, appimage: &str) -> Result<(), Diagnostic> {
    let appimage = (!appimage.is_empty()).then(|| Path::new(appimage));
    crate::update::recover_local(&updates.exe, appimage, &updates.host)
}

/// `update.check` aus der Konfiguration, wie sie jetzt auf der Platte steht;
/// unlesbar heißt aus, wie die Vorgabe: Ohne eine Zustimmung, die sich lesen
/// lässt, geht keine Frage hinaus (GitHub #204).
fn update_check_enabled(paths: &humanitl_config::Paths) -> bool {
    humanitl_config::resolve(
        &humanitl_config::ProfileSelection::default(),
        None,
        paths.env(),
        &[],
    )
    .is_ok_and(|resolved| resolved.config.update.check)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::sync::Arc;
    use std::time::SystemTime;

    use humanitl_config::{Config, Limits};
    use humanitl_core::diagnostics::codes;
    use humanitl_core::{
        Authority, BodyRef, Diagnostic, Flow, FlowEvent, FlowId, HostName, HttpRequest, Method,
        Scheme, SessionId, Severity, TransitionInput,
    };
    use humanitl_proxy::ConnMeta;
    use humanitl_proxy::registry::FlowRecord;
    use tonic::Request;

    use super::{CAPABILITIES, FlowRegistry, HoldQueue, IpcServer, unfinished};
    use crate::v1;
    use crate::v1::humanitl_server::Humanitl as _;

    /// Ein Audit-Log in einem Wegwerf-Verzeichnis und seine Zeilen der Art
    /// `llm.discover`.
    fn discover_log() -> (tempfile::TempDir, humanitl_audit_log::AuditWriter) {
        let dir = tempfile::tempdir().unwrap();
        let key = humanitl_audit::AuditKey::from_bytes([1; 32], humanitl_audit::KeyOrigin::File);
        let (writer, _) = humanitl_audit_log::AuditWriter::open(
            &dir.path().join("audit.jsonl"),
            &key,
            humanitl_audit_log::WriterOptions::default(),
            &[],
            None,
        )
        .unwrap();
        (dir, writer)
    }

    fn discover_lines(writer: humanitl_audit_log::AuditWriter) -> Vec<String> {
        writer.handle().sync().unwrap();
        let path = writer.path().to_path_buf();
        drop(writer);
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter(|line| line.contains("\"kind\":\"llm.discover\""))
            .map(str::to_owned)
            .collect()
    }

    /// Eine Netzsuche hinterlässt genau einen `llm.discover`, mit Netz, Ports
    /// und der Zahl der Treffer — auch dann, wenn der Aufrufer vorher geht
    /// (HUM-076: „Audit-Eintrag vorhanden").
    #[tokio::test]
    async fn a_discover_scan_leaves_exactly_one_audit_record() {
        let searched = humanitl_audit::kinds::LlmDiscover {
            subnet: "192.168.1.0/24".to_owned(),
            ports: vec![11434, 8080],
            found: 0,
        };

        // Der Aufrufer bleibt bis zum Ende: zwei Treffer, ein Record.
        let (_dir, writer) = discover_log();
        let (found_tx, found_rx) = tokio::sync::mpsc::channel(16);
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let relay = tokio::spawn(super::relay_scan(
            found_rx,
            tx,
            Some(writer.handle()),
            searched.clone(),
        ));
        found_tx.send("a").await.unwrap();
        found_tx.send("b").await.unwrap();
        drop(found_tx);
        assert_eq!(rx.recv().await, Some("a"));
        assert_eq!(rx.recv().await, Some("b"));
        assert_eq!(rx.recv().await, None);
        relay.await.unwrap();
        let lines = discover_lines(writer);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("\"subnet\":\"192.168.1.0/24\""),
            "{}",
            lines[0]
        );
        assert!(lines[0].contains("\"ports\":[11434,8080]"), "{}", lines[0]);
        assert!(lines[0].contains("\"found\":2"), "{}", lines[0]);

        // Der Aufrufer geht nach dem ersten Treffer: trotzdem genau einer.
        let (_dir, writer) = discover_log();
        let (found_tx, found_rx) = tokio::sync::mpsc::channel(16);
        let (tx, rx) = tokio::sync::mpsc::channel::<&str>(16);
        drop(rx);
        let relay = tokio::spawn(super::relay_scan(
            found_rx,
            tx,
            Some(writer.handle()),
            searched,
        ));
        found_tx.send("a").await.unwrap();
        relay.await.unwrap();
        assert!(
            found_tx.send("b").await.is_err(),
            "the scan is told to stop once the caller left"
        );
        let lines = discover_lines(writer);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("\"found\":1"), "{}", lines[0]);
    }

    /// Derselbe Record über die RPC selbst, gegen die Schleife.
    ///
    /// Ohne Vorgaberoute hat der Rechner kein eigenes Netz; dann weigert sich
    /// der Dienst mit `LLM_008`, es findet keine Suche statt, und im Log steht
    /// auch keine. Beide Ausgänge werden geprüft, keiner ist ein stilles Grün.
    #[tokio::test]
    async fn the_discover_rpc_writes_its_audit_record() {
        use tokio_stream::StreamExt as _;

        let (_dir, writer) = discover_log();
        let queue = queue();
        let server = server(&queue).with_audit(writer.handle());
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        let answer = server
            .discover_llm(Request::new(v1::DiscoverRequest {
                subnet: "127.0.0.1/32".to_owned(),
                ports: vec![u32::from(port)],
            }))
            .await;
        match answer {
            Err(status) => {
                assert!(status.message().contains("LLM_008"), "{}", status.message());
                assert!(discover_lines(writer).is_empty(), "no search, no record");
            }
            Ok(stream) => {
                let results: Vec<_> = stream.into_inner().collect().await;
                assert!(results.iter().all(Result::is_ok), "{results:?}");
                let lines = discover_lines(writer);
                assert_eq!(lines.len(), 1, "{lines:?}");
                assert!(
                    lines[0].contains("\"subnet\":\"127.0.0.1/32\""),
                    "{}",
                    lines[0]
                );
                assert!(
                    lines[0].contains(&format!("\"ports\":[{port}]")),
                    "{}",
                    lines[0]
                );
            }
        }
    }

    fn queue() -> Arc<HoldQueue> {
        let limits = Limits::default();
        Arc::new(HoldQueue::with_registry(
            &limits,
            Arc::new(FlowRegistry::new(&limits)),
        ))
    }

    fn server(queue: &Arc<HoldQueue>) -> IpcServer {
        IpcServer::new(
            Arc::clone(queue),
            &Config::default(),
            Some(SessionId::new()),
        )
    }

    fn analyzed(session: SessionId, host: &str) -> Flow {
        let request = HttpRequest::new(
            Method::GET,
            Scheme::Https,
            Authority::with_scheme(HostName::Dns(host.to_owned()), Scheme::Https),
            "/v1/x",
        )
        .with_body(BodyRef::detached([0; 32], 7));
        let mut flow = Flow::new(FlowId::new(), session, SystemTime::now(), request);
        flow.apply(
            TransitionInput::Analyze { findings: vec![] },
            SystemTime::now(),
        )
        .unwrap();
        flow
    }

    #[tokio::test]
    async fn get_info_carries_the_intercept_status_of_this_daemon() {
        let queue = queue();
        let pause = Arc::new(humanitl_core::InterceptPause::new());
        let server = server(&queue).with_intercept(Arc::clone(&pause));
        let info = server
            .get_info(Request::new(()))
            .await
            .unwrap()
            .into_inner();
        let status = info.intercept.expect("the daemon can pause");
        assert!(!status.paused);
        assert_eq!(status.instance, info.session_id);
        pause.pause();
        let info = server
            .get_info(Request::new(()))
            .await
            .unwrap()
            .into_inner();
        let status = info.intercept.unwrap();
        assert!(status.paused && status.paused_since.is_some());
        assert_eq!(status.revision, 1);
        assert_eq!(status.instance, info.session_id);
    }

    #[tokio::test]
    async fn get_info_names_the_contract_and_the_session() {
        let queue = queue();
        let server = server(&queue);
        let info = server
            .get_info(Request::new(()))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(info.proto_major, crate::PROTO_MAJOR);
        assert_eq!(info.proto_minor, crate::PROTO_MINOR);
        // Dazu `update`, weil der Stapel der Updates gebaut werden konnte
        // (HUM-382).
        let mut expected: Vec<&str> = CAPABILITIES.to_vec();
        expected.push("update");
        assert_eq!(info.capabilities, expected);
        // Der Stand der Sitzungen (GitHub #144).
        assert!(
            info.capabilities
                .iter()
                .any(|name| name == "sessions.status")
        );
        assert!(!info.session_id.is_empty());
    }

    /// Ohne Sandbox gibt es keine Sitzung zu melden; `Sessions` antwortet mit
    /// dem Stand des Hintergrunddiensts allein und endet (GitHub #144).
    #[tokio::test]
    async fn sessions_without_a_sandbox_answer_with_the_daemon_alone() {
        use tokio_stream::StreamExt as _;
        let queue = queue();
        let server = server(&queue);
        let events: Vec<v1::SessionsEvent> = server
            .sessions(Request::new(v1::SessionsRequest::default()))
            .await
            .unwrap()
            .into_inner()
            .map(Result::unwrap)
            .collect()
            .await;
        assert_eq!(events.len(), 1, "{events:?}");
        let Some(v1::sessions_event::Event::Daemon(daemon)) = &events[0].event else {
            panic!("only the daemon: {events:?}");
        };
        assert_eq!(daemon.sessions, 0);
        assert_eq!(daemon.state, v1::ServiceState::Running as i32);
        assert_eq!(daemon.version, env!("CARGO_PKG_VERSION"));
    }

    /// Treibt `flow` durch `inputs` und veröffentlicht jedes Ereignis, wie
    /// es der Handler täte.
    fn drive(queue: &HoldQueue, flow: &mut Flow, inputs: Vec<TransitionInput>) {
        for input in inputs {
            let event = flow.apply(input, SystemTime::now()).unwrap();
            queue.publish(event);
        }
    }

    /// Wartet, bis `ready` gilt, höchstens zwei Sekunden.
    async fn until(mut ready: impl FnMut() -> bool) {
        for _ in 0..200 {
            if ready() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// Eine abgelaufene Frist und die letzte nicht zugestellte Anfrage
    /// bleiben im Status, auch wenn die Registry den Flow vergisst
    /// (`limits.registry_max_finished_flows = 1`, GitHub #144).
    /// Mutationsbeweis: Wer `outcomes` aus den Zeilen der Registry liest
    /// (`Outcomes::from_flows`), verliert beides und macht diesen Test rot.
    #[tokio::test]
    async fn expiries_and_the_last_block_outlive_the_registry() {
        let limits = Limits {
            registry_max_finished_flows: 1,
            ..Limits::default()
        };
        let queue = Arc::new(HoldQueue::with_registry(
            &limits,
            Arc::new(FlowRegistry::new(&limits)),
        ));
        let session = SessionId::new();
        let server = IpcServer::new(Arc::clone(&queue), &Config::default(), Some(session));
        let source = server.status_source();

        let mut expired = analyzed(session, "expired.example");
        queue
            .registry()
            .insert(FlowRecord::new(&expired, &ConnMeta::plain(session)));
        queue.publish(expired.received_event());
        drive(
            &queue,
            &mut expired,
            vec![
                TransitionInput::Hold {
                    deadline: std::time::Instant::now(),
                    queue_bytes: 0,
                    queue_count: 1,
                },
                TransitionInput::Timeout,
                TransitionInput::Record,
            ],
        );
        let mut delivered = analyzed(session, "delivered.example");
        queue
            .registry()
            .insert(FlowRecord::new(&delivered, &ConnMeta::plain(session)));
        queue.publish(delivered.received_event());
        drive(
            &queue,
            &mut delivered,
            vec![
                TransitionInput::Hold {
                    deadline: std::time::Instant::now() + std::time::Duration::from_secs(60),
                    queue_bytes: 0,
                    queue_count: 1,
                },
                TransitionInput::Decide {
                    decision: humanitl_core::Decision::Allow,
                    source: humanitl_core::DecisionSource::User,
                },
                TransitionInput::Forward,
                TransitionInput::Respond { status: 200 },
                TransitionInput::Record,
            ],
        );
        let key = session.to_string();
        until(|| {
            queue.registry().get(expired.id).is_none()
                && source.outcomes(&key, None).last_failure.is_some()
        })
        .await;
        assert!(
            queue.registry().get(expired.id).is_none(),
            "the registry forgot the expired flow"
        );
        let outcomes = source.outcomes(&key, None);
        assert_eq!(outcomes.expired, 1);
        let last = outcomes.last_failure.expect("the last block stays");
        assert_eq!(last.flow_id, expired.id.to_string());
        assert_eq!(last.host, "expired.example");
        assert_eq!(last.outcome, humanitl_core::why::WhyOutcome::DeadlinePassed);
    }

    /// Eine Antwort der Durchreiche hält fest, mit welcher Adresse der Weg zu
    /// ihrem Host verband (GitHub #144): Aus ihr wird die Lage des
    /// Modellservers.
    #[tokio::test]
    async fn an_answered_passthrough_tells_the_status_where_the_model_server_is() {
        let queue = queue();
        let session = SessionId::new();
        let server = IpcServer::new(Arc::clone(&queue), &Config::default(), Some(session));
        let source = server.status_source();
        let key = session.to_string();
        assert_eq!(source.outcomes(&key, None).llm_peer, None);

        let mut flow = analyzed(session, "llama.example");
        queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
        queue.publish(flow.received_event());
        drive(
            &queue,
            &mut flow,
            vec![
                TransitionInput::Decide {
                    decision: humanitl_core::Decision::Allow,
                    source: humanitl_core::DecisionSource::Passthrough,
                },
                TransitionInput::Forward,
            ],
        );
        let public: std::net::IpAddr = "93.184.216.34".parse().unwrap();
        queue.registry().set_peer(flow.id, public);
        drive(
            &queue,
            &mut flow,
            vec![TransitionInput::Respond { status: 200 }],
        );
        until(|| source.outcomes(&key, None).llm_peer.is_some()).await;
        assert_eq!(
            source.outcomes(&key, None).llm_peer,
            Some(("llama.example".to_owned(), public))
        );
        assert_eq!(
            humanitl_core::net::reach_of(public),
            humanitl_core::net::Reach::Cloud
        );
    }

    /// Die Quelle des Daemons mit einer erfundenen Sitzung davor.
    struct WithSession {
        inner: Arc<dyn crate::status::StatusSource>,
        session: String,
    }
    impl crate::status::StatusSource for WithSession {
        fn sessions(&self) -> Vec<crate::status::snapshot::SessionFacts> {
            let mut facts = crate::status::tests::facts();
            facts.sandbox.session_id.clone_from(&self.session);
            vec![facts]
        }
        fn holding(&self) -> crate::status::snapshot::Holding {
            self.inner.holding()
        }
        fn outcomes(
            &self,
            session_id: &str,
            detached: Option<SystemTime>,
        ) -> crate::status::outcomes::Outcomes {
            self.inner.outcomes(session_id, detached)
        }
        fn paused(&self) -> bool {
            self.inner.paused()
        }
        fn problems(&self) -> Vec<Diagnostic> {
            self.inner.problems()
        }
        fn version(&self) -> String {
            self.inner.version()
        }
        fn wakes(&self) -> crate::status::Wakes {
            self.inner.wakes()
        }
    }

    /// Ein gehaltener Flow, dessen Frist nur herunterzählt, ändert den Stand
    /// nicht: Die Uhrzeit seiner Frist steht fest (GitHub #144).
    /// Mutationsbeweis: Wer sie bei jedem Bau aus „jetzt plus Rest" rechnet,
    /// erzeugt mit jedem Takt einen neuen Schnappschuss und macht diesen Test
    /// rot.
    #[tokio::test(start_paused = true)]
    async fn a_countdown_sends_no_second_snapshot() {
        use tokio_stream::StreamExt as _;

        let queue = queue();
        let session = SessionId::new();
        let server = IpcServer::new(Arc::clone(&queue), &Config::default(), Some(session));
        let mut flow = analyzed(session, "held.example");
        queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
        queue.publish(flow.received_event());
        let holder = Arc::clone(&queue);
        let (held_tx, held_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
            let waiting = holder.hold(&mut flow, deadline).unwrap();
            let _ = held_tx.send(());
            let _ = waiting.await;
        });
        held_rx.await.unwrap();

        let source = Arc::new(WithSession {
            inner: server.status_source(),
            session: session.to_string(),
        });
        let mut stream = crate::status::StatusService::new().answer(
            source,
            v1::SessionsRequest {
                session_ids: Vec::new(),
                follow: true,
            },
        );
        let mut snapshots = Vec::new();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while let Some(event) = stream.next().await {
                if let Some(v1::sessions_event::Event::Snapshot(status)) = event.event {
                    snapshots.push(status);
                }
            }
        })
        .await;
        assert_eq!(
            snapshots.len(),
            1,
            "a countdown is no change: {snapshots:?}"
        );
        assert_eq!(
            snapshots[0].holds.as_ref().map(|holds| holds.count),
            Some(1)
        );
    }

    /// Ereignisse, die das Audit-Log nie erreichten (`audit.events_dropped`),
    /// sind ein Problem des Hintergrunddiensts (GitHub #144).
    #[tokio::test]
    async fn events_the_audit_log_lost_are_a_problem_of_the_daemon() {
        let (_dir, writer) = discover_log();
        let queue = queue();
        let server = server(&queue).with_audit(writer.handle());
        assert!(server.status_source().problems().is_empty());
        writer.handle().record(
            None,
            humanitl_audit::RecordKind::AuditEventsDropped(
                humanitl_audit::kinds::AuditEventsDropped {
                    dropped: 9,
                    open_flows: 1,
                },
            ),
        );
        let problems = server.status_source().problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].code, codes::LIMIT_006);
        assert!(
            problems[0].why.contains("9 flow event"),
            "{}",
            problems[0].why
        );
    }

    /// Ein Abonnent, der hinter den Ereignisstrom fiel, ist eine Minute lang
    /// ein Problem des Hintergrunddiensts (`LIMIT_006`, GitHub #144).
    #[test]
    fn a_recent_lag_is_a_problem_of_the_daemon() {
        let lags = super::LagRecord::default();
        assert!(lags.problem().is_none());
        lags.note(7);
        let problem = lags.problem().expect("a recent lag");
        assert_eq!(problem.code, codes::LIMIT_006);
        assert!(problem.why.contains('7'), "{}", problem.why);
    }

    /// `Doctor` antwortet seit HUM-075 und misst dabei nichts im Netz.
    ///
    /// Der ganze Bericht wird in `tests/ipc_server.rs` geprüft; hier steht die
    /// eine Zusage, die kein Rechner verwässern kann: Der Daemon baut von sich
    /// aus keine Verbindung zum Sprachmodell auf, und die Zeile `llm` sagt
    /// genau das, statt eine Messung zu behaupten.
    #[tokio::test]
    async fn doctor_answers_and_never_contacts_the_endpoint_by_itself() {
        let queue = queue();
        // Its own directories: since HUM-277 the doctor reads config.toml
        // afresh, and the configuration of the person running the tests is
        // none of this test's business.
        let dir = tempfile::tempdir().unwrap();
        let server = server(&queue).with_paths(humanitl_config::Paths::new(
            humanitl_config::Env::from_pairs([
                ("HOME", dir.path().display().to_string()),
                (
                    "XDG_CONFIG_HOME",
                    dir.path().join("config").display().to_string(),
                ),
            ]),
        ));
        let report = server
            .doctor(Request::new(v1::DoctorRequest::default()))
            .await
            .expect("Doctor answers")
            .into_inner();
        let llm = report
            .checks
            .iter()
            .find(|check| check.id == "llm")
            .expect("the llm line");
        assert_ne!(llm.status, v1::CheckStatus::Ok as i32, "{llm:?}");
        assert!(
            llm.evidence
                .starts_with(humanitl_sandbox::doctor::NOT_MEASURED)
                || llm.evidence.contains("not set"),
            "{}",
            llm.evidence
        );
    }

    /// Ein Arbeitsfaden, der nicht zu Ende kam, ist ein Befund mit Grund und
    /// nicht ein nackter `INTERNAL` (HUM-069, Review).
    #[tokio::test]
    async fn an_unfinished_worker_is_a_diagnostic_with_why() {
        let error = tokio::task::spawn_blocking(|| panic!("the worker panics"))
            .await
            .expect_err("the worker panicked");
        let diagnostic = unfinished("SetConfig", &error);
        assert_eq!(diagnostic.code, codes::IPC_006);
        assert!(
            diagnostic.why.contains("SetConfig did not finish"),
            "{}",
            diagnostic.why
        );
        assert!(diagnostic.fix.is_some());
    }

    /// `GetConfig` antwortet seit HUM-069 mit den Werten der Datei, als
    /// JSON, und mit der Datei selbst; das Schema nur auf Wunsch.
    #[tokio::test]
    async fn get_config_answers_with_the_values_and_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([
            ("HOME", dir.path().display().to_string()),
            (
                "XDG_CONFIG_HOME",
                dir.path().join("config").display().to_string(),
            ),
        ]));
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(paths.config_path(), "[ui]\ntheme = \"light\"\n").unwrap();
        let queue = queue();
        let server = server(&queue).with_paths(paths.clone());

        let snapshot = server
            .get_config(Request::new(v1::GetConfigRequest::default()))
            .await
            .unwrap()
            .into_inner();
        let values: serde_json::Value = serde_json::from_str(&snapshot.values_json).unwrap();
        assert_eq!(values["ui"]["theme"], "light");
        assert_eq!(
            snapshot.config_path,
            paths.config_path().display().to_string()
        );
        assert!(snapshot.json_schema.is_empty());

        let with_schema = server
            .get_config(Request::new(v1::GetConfigRequest {
                include_schema: true,
                ..v1::GetConfigRequest::default()
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(with_schema.json_schema.contains("api_key_ref"));
    }

    /// `Doctor` reads the configuration afresh (HUM-277): after
    /// `SetConfig llm.endpoint` the `llm` line names the new endpoint instead
    /// of "llm.endpoint is not set" from the daemon's start.
    #[tokio::test]
    async fn doctor_names_an_endpoint_saved_after_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([
            ("HOME", dir.path().display().to_string()),
            (
                "XDG_CONFIG_HOME",
                dir.path().join("config").display().to_string(),
            ),
            (
                "XDG_DATA_HOME",
                dir.path().join("data").display().to_string(),
            ),
            (
                "XDG_RUNTIME_DIR",
                dir.path().join("run").display().to_string(),
            ),
        ]));
        let queue = queue();
        // The daemon started without an endpoint (`Config::default()`).
        let server = server(&queue).with_paths(paths);
        let llm_line = |report: &v1::DoctorReport| {
            report
                .checks
                .iter()
                .find(|check| check.id == "llm")
                .expect("the llm line")
                .clone()
        };
        let before = server
            .doctor(Request::new(v1::DoctorRequest::default()))
            .await
            .unwrap()
            .into_inner();
        assert!(
            !llm_line(&before).evidence.contains("llm.example.net"),
            "{:?}",
            llm_line(&before)
        );

        server
            .set_config(Request::new(v1::SetConfigRequest {
                key: "llm.endpoint".to_owned(),
                value: "https://llm.example.net/api/v1/".to_owned(),
                expected_server: String::new(),
            }))
            .await
            .expect("SetConfig writes");
        let after = server
            .doctor(Request::new(v1::DoctorRequest::default()))
            .await
            .unwrap()
            .into_inner();
        let line = llm_line(&after);
        let said = format!(
            "{} {}",
            line.evidence,
            line.diagnostic
                .as_ref()
                .map(|diagnostic| diagnostic.why.as_str())
                .unwrap_or_default()
        );
        assert!(said.contains("llm.example.net"), "{line:?}");
        assert!(!said.contains("not set"), "{line:?}");
    }

    /// Ein Netz, das weiter ist als ein `/24`, wird abgelehnt, bevor irgendein
    /// Paket entsteht (HUM-076).
    ///
    /// Die Weigerung ist kein `UNIMPLEMENTED` und kein leerer Strom: Sie nennt
    /// den Grund, damit ein Mensch versteht, dass die Suche im eigenen Netz
    /// bleibt und nicht, dass sein Server nicht gefunden wurde.
    #[tokio::test]
    async fn a_network_wider_than_a_24_is_refused_before_anything_connects() {
        let queue = queue();
        let server = server(&queue);
        for subnet in [
            "10.0.0.0/8",
            "192.168.0.0/16",
            "nonsense",
            "192.168.2.0/33",
            // Genauso breit wie ein eigenes Netz und trotzdem fremdes: Der
            // Scan bleibt in dem Netz, in dem dieser Rechner steht.
            "8.8.8.0/24",
        ] {
            let status = server
                .discover_llm(Request::new(v1::DiscoverRequest {
                    subnet: subnet.to_owned(),
                    ports: Vec::new(),
                }))
                .await
                .err()
                .unwrap_or_else(|| panic!("{subnet} is not a local network"));
            assert_ne!(status.code(), tonic::Code::Unimplemented);
            assert!(status.message().contains("LLM_008"), "{}", status.message());
        }
    }

    /// Mehr Ports, als die Zusage nennt, werden abgelehnt.
    ///
    /// Die Dauer des Scans hängt an ihrer Zahl: Jeder Port multipliziert die
    /// Verbindungsversuche, und „unter fünf Sekunden" ist eine Aussage über
    /// vier davon. Eine Liste aus der Anfrage eines Clients darf sie nicht
    /// aushebeln (Review Codex, 2026-09-06).
    #[tokio::test]
    async fn more_ports_than_the_promise_are_refused() {
        let queue = queue();
        let server = server(&queue);
        for ports in [
            vec![1, 2, 3, 4, 5],
            vec![0],
            vec![70000],
            (1..=1000).collect::<Vec<u32>>(),
        ] {
            let status = server
                .discover_llm(Request::new(v1::DiscoverRequest {
                    subnet: String::new(),
                    ports,
                }))
                .await
                .err()
                .expect("more ports than the search asks");
            assert!(status.message().contains("LLM_008"), "{}", status.message());
        }
    }

    /// Ohne Sandbox sagt der Dienst, dass er keine hat.
    ///
    /// Nicht `UNIMPLEMENTED`: Die RPC gibt es, dieser Daemon hat nur nichts,
    /// wovon er berichten könnte. Eine leere Momentaufnahme wäre die falsche
    /// Antwort — sie sähe aus wie „nichts eingehängt".
    #[tokio::test]
    async fn without_a_sandbox_the_rpc_says_the_daemon_has_none() {
        let queue = queue();
        let server = server(&queue);
        let status = server
            .sandbox(Request::new(v1::SandboxRequest::default()))
            .await
            .err()
            .expect("a daemon without a sandbox must refuse");
        let diagnostic =
            crate::diagnostic_from_status(&status).expect("the refusal carries a diagnostic");
        assert_eq!(diagnostic.code, codes::IPC_006.to_string());
    }

    /// `SandboxBackends` über den Pfaden eines Wegwerf-Verzeichnisses, mit
    /// genau diesem Ordner als `PATH` (HUM-432).
    #[cfg(target_os = "linux")]
    async fn backends_with_path(
        home: &std::path::Path,
        bin: &std::path::Path,
    ) -> v1::SandboxBackendList {
        let env = humanitl_config::Env::from_pairs([
            ("HOME", home.display().to_string()),
            ("XDG_CONFIG_HOME", home.join("config").display().to_string()),
            ("PATH", bin.display().to_string()),
            ("XDG_RUNTIME_DIR", home.join("run").display().to_string()),
        ]);
        let queue = queue();
        let server = server(&queue).with_paths(humanitl_config::Paths::new(env));
        server
            .sandbox_backends(Request::new(v1::SandboxBackendsRequest::default()))
            .await
            .expect("the list answers without a sandbox")
            .into_inner()
    }

    /// `Onboarding.status` in der vollen (`light` falsch) oder leichten Form.
    #[cfg(target_os = "linux")]
    async fn onboarding_status(server: &IpcServer, light: bool) -> v1::OnboardingStatus {
        server
            .onboarding(Request::new(v1::OnboardingRequest {
                op: Some(v1::onboarding_request::Op::Status(
                    v1::onboarding_request::Status { level: 0, light },
                )),
            }))
            .await
            .expect("the state answers without a sandbox")
            .into_inner()
    }

    /// Die leichte Form misst kein Backend (GitHub #237): Nach der vollen
    /// Form zählt der Zähler der Messung genau eine, auch nach zwei leichten
    /// Antworten, und die tragen dieselben Stufen samt Empfehlung und
    /// dieselben Agenten. Ohne Messung misst die leichte Form einmal und
    /// hält sie fest; jede volle Form misst neu.
    ///
    /// Mutation proof: dropping the `light` branch in
    /// `onboarding::LastLevels::levels` (every answer measures) turns the
    /// count after the light answers into 3 and fails.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn the_light_onboarding_status_measures_no_backend() {
        let home = tempfile::tempdir().expect("tempdir");
        let bin = home.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let env = humanitl_config::Env::from_pairs([
            ("HOME", home.path().display().to_string()),
            (
                "XDG_CONFIG_HOME",
                home.path().join("config").display().to_string(),
            ),
            ("PATH", bin.display().to_string()),
            (
                "XDG_RUNTIME_DIR",
                home.path().join("run").display().to_string(),
            ),
        ]);
        let paths = humanitl_config::Paths::new(env);
        let queue = queue();
        let service = server(&queue).with_paths(paths.clone());

        let full = onboarding_status(&service, false).await;
        assert_eq!(service.onboarding_levels.measurements(), 1);
        assert!(!full.agents.is_empty(), "{full:?}");
        for _ in 0..2 {
            let light = onboarding_status(&service, true).await;
            assert_eq!(light.backends, full.backends);
            assert_eq!(light.recommended, full.recommended);
            assert_eq!(light.agents, full.agents);
        }
        assert_eq!(
            service.onboarding_levels.measurements(),
            1,
            "a light status measures none"
        );
        onboarding_status(&service, false).await;
        assert_eq!(service.onboarding_levels.measurements(), 2);

        // Ein Dienst ohne Messung: Die erste leichte Antwort misst einmal.
        let fresh = server(&queue).with_paths(paths);
        let first = onboarding_status(&fresh, true).await;
        assert!(first.backends.is_some());
        onboarding_status(&fresh, true).await;
        assert_eq!(fresh.onboarding_levels.measurements(), 1);
    }

    /// Ein `finish`, das weder Backend noch Untergrenze ändert, sucht die
    /// Backends einmal (GitHub #274). Zwei Suchen hintereinander brauchten
    /// auf einem beschäftigten Rechner länger, als die Anwendung wartet. Das
    /// erste `finish` hebt die Untergrenze und misst danach neu.
    ///
    /// Braucht das Sandbox-Backend dieses Rechners; ohne eines sagt er es und endet.
    ///
    /// Mutation proof: `measure(false)` after `finish` counts two.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_finish_that_changes_no_level_measures_once() {
        let home = tempfile::tempdir().expect("tempdir");
        let env = humanitl_config::Env::from_pairs([
            ("HOME", home.path().display().to_string()),
            ("PATH", std::env::var("PATH").unwrap_or_default()),
            (
                "XDG_RUNTIME_DIR",
                home.path().join("run").display().to_string(),
            ),
        ]);
        let queue = queue();
        let service = server(&queue).with_paths(humanitl_config::Paths::new(env));
        let namespaces = v1::IsolationLevel::Namespaces as i32;
        let full = onboarding_status(&service, false).await;
        if full.recommended < namespaces {
            eprintln!("skipped: no isolation level starts on this machine");
            return;
        }
        let finish = || {
            Request::new(v1::OnboardingRequest {
                op: Some(v1::onboarding_request::Op::Finish(
                    v1::onboarding_request::Finish {
                        level: namespaces,
                        level_chosen: true,
                    },
                )),
            })
        };
        let first = service.onboarding(finish()).await.expect("taken");
        assert!(first.into_inner().finished.is_some());
        let before = service.onboarding_levels.measurements();
        let second = service.onboarding(finish()).await.expect("taken again");
        assert!(second.into_inner().finished.is_some());
        assert_eq!(service.onboarding_levels.measurements(), before + 1);
    }

    #[cfg(target_os = "linux")]
    fn backend<'a>(list: &'a v1::SandboxBackendList, name: &str) -> &'a v1::SandboxBackend {
        list.backends
            .iter()
            .find(|backend| backend.name == name)
            .unwrap_or_else(|| panic!("{name} is not listed: {list:?}"))
    }

    #[cfg(target_os = "linux")]
    fn codes_of(diagnostics: &[v1::Diagnostic]) -> Vec<&str> {
        diagnostics.iter().map(|d| d.code.as_str()).collect()
    }

    /// Die Liste antwortet auch, solange die entfallene Stufe gespeichert ist
    /// (GitHub #297): Jedes Backend dieses Systems steht da, die entfallene
    /// nicht, und keines gilt als gewählt. Das Backend des Systems fehlt in
    /// diesem `PATH` und trägt den Befund seiner Suche.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn sandbox_backends_answers_with_a_saved_removed_level_and_selects_none() {
        let home = tempfile::tempdir().expect("tempdir");
        let bin = home.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let list = backends_with_path(home.path(), &bin).await;
        let names: Vec<&str> = list.backends.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, humanitl_sandbox::LISTED_BACKENDS);
        assert!(!names.contains(&humanitl_sandbox::REMOVED_BACKEND));
        assert_eq!(list.min_isolation, v1::IsolationLevel::Policy as i32);
        let system = backend(&list, humanitl_sandbox::PLATFORM_BACKEND_NAME);
        assert!(system.selected && !system.available, "{system:?}");
        assert_eq!(codes_of(&system.diagnostics), ["SANDBOX_001"]);
        assert_eq!(
            system.isolation_level,
            v1::IsolationLevel::Namespaces as i32
        );

        let config = home.path().join("config/humanitl");
        std::fs::create_dir_all(&config).expect("config dir");
        std::fs::write(
            config.join("config.toml"),
            format!(
                "[sandbox]\nbackend = \"{}\"\n",
                humanitl_sandbox::REMOVED_BACKEND
            ),
        )
        .expect("config.toml");
        let list = backends_with_path(home.path(), &bin).await;
        assert!(list.backends.iter().all(|b| !b.selected), "{list:?}");
        assert_eq!(list.backends.len(), humanitl_sandbox::LISTED_BACKENDS.len());
    }

    /// Ein Sandbox-Profil, das ein anderes Backend verlangt, macht das gewählte
    /// in der Liste unverfügbar (`SANDBOX_036`), wie der Start
    /// es ablehnte; ohne diesen Befund sagte die Liste `available` voraus,
    /// wo der Start scheitert (HUM-432).
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[tokio::test]
    async fn sandbox_backends_names_the_requirement_of_the_sandbox_profile() {
        let home = tempfile::tempdir().expect("tempdir");
        let config_home = home.path().join("config");
        let profiles = config_home.join("humanitl/profiles/sandbox");
        std::fs::create_dir_all(&profiles).expect("profiles");
        let bundled = include_str!("../../../../profiles/sandbox/default.toml");
        assert!(bundled.contains("backend = \"auto\""));
        std::fs::write(
            profiles.join("wants-system.toml"),
            bundled.replacen(
                "backend = \"auto\"",
                &format!("backend = \"{}\"", humanitl_sandbox::PLATFORM_BACKEND_NAME),
                1,
            ),
        )
        .expect("profile");
        let env = humanitl_config::Env::from_pairs([
            ("HOME", home.path().display().to_string()),
            ("XDG_CONFIG_HOME", config_home.display().to_string()),
            ("PATH", home.path().join("bin").display().to_string()),
        ]);
        std::fs::write(
            config_home.join("humanitl/config.toml"),
            format!(
                "[sandbox]\nbackend = \"{}\"\nprofile = \"wants-system\"\n",
                other_backend()
            ),
        )
        .expect("config.toml");
        let paths = humanitl_config::Paths::new(env);
        let service = crate::SandboxService::new(
            crate::session::SessionResolver::for_config(paths.clone(), Config::default()),
            humanitl_core::SessionId::new(),
            crate::sandbox::SandboxPorts::none(),
        );
        let queue = queue();
        let list = server(&queue)
            .with_paths(paths)
            .with_sandbox(service)
            .sandbox_backends(Request::new(v1::SandboxBackendsRequest::default()))
            .await
            .expect("the list answers")
            .into_inner();
        let other = backend(&list, other_backend());
        assert!(other.selected && !other.available, "{other:?}");
        assert!(
            codes_of(&other.diagnostics).contains(&"SANDBOX_036"),
            "{other:?}"
        );
        let system = backend(&list, humanitl_sandbox::PLATFORM_BACKEND_NAME);
        assert!(
            !codes_of(&system.diagnostics).contains(&"SANDBOX_036"),
            "{system:?}"
        );
    }

    /// Das Backend der Liste neben dem des Systems (HUM-440).
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn other_backend() -> &'static str {
        humanitl_sandbox::LISTED_BACKENDS
            .iter()
            .copied()
            .find(|name| *name != humanitl_sandbox::PLATFORM_BACKEND_NAME)
            .expect("Linux lists a second backend")
    }

    /// Ein Sandbox-Dienst über einem Resolver, der von der Platte liest, wie
    /// im Daemon, mit einem leeren Ordner als `PATH` (HUM-440).
    #[cfg(target_os = "linux")]
    fn live_sandbox(
        home: &std::path::Path,
        config_home: &std::path::Path,
    ) -> (humanitl_config::Paths, crate::SandboxService) {
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let env = humanitl_config::Env::from_pairs([
            ("HOME", home.display().to_string()),
            ("XDG_CONFIG_HOME", config_home.display().to_string()),
            ("XDG_DATA_HOME", home.join("data").display().to_string()),
            ("XDG_RUNTIME_DIR", home.join("run").display().to_string()),
            ("PATH", bin.display().to_string()),
        ]);
        let paths = humanitl_config::Paths::new(env);
        let at_start = humanitl_config::resolve(
            &humanitl_config::ProfileSelection::default(),
            None,
            paths.env(),
            &[],
        )
        .expect("the configuration resolves");
        let service = crate::SandboxService::new(
            crate::session::SessionResolver::new(paths.clone(), at_start),
            humanitl_core::SessionId::new(),
            crate::sandbox::SandboxPorts::none(),
        );
        (paths, service)
    }

    /// Mit Plan misst die Liste an der Konfiguration eines Starts mit diesem
    /// Plan (HUM-440): Das Projekt-Profil des Ordners im Plan hebt die
    /// Untergrenze auf `kernel`, und jedes Backend der Liste außer dem
    /// VM-Backend der Kernel-Stufe ist dann mit der Stufe seiner gewählten
    /// Laufzeit unverfügbar mit `SANDBOX_035`; das VM-Backend erfüllt sie und
    /// scheitert nur an der Zulassung.
    /// Ohne Plan bleibt die
    /// Antwort die der Konfiguration ohne Wunsch, deren gespeicherter Ordner
    /// kein Projekt-Profil hat. `Plan.backend` wählt in der Liste,
    /// `auto_backend` nennt das Backend hinter `auto`.
    ///
    /// Mutation proof: die Liste mit Plan aus der Konfiguration ohne Wunsch
    /// (wie vor HUM-440) nennt hier die Untergrenze `policy` und kein
    /// `SANDBOX_035`.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[tokio::test]
    async fn sandbox_backends_with_a_plan_measures_against_the_project() {
        let home = tempfile::tempdir().expect("tempdir");
        let config_home = home.path().join("config");
        std::fs::create_dir_all(config_home.join("humanitl")).expect("config dir");
        let project = home.path().join("project");
        std::fs::create_dir_all(&project).expect("project");
        let raised = home.path().join("raised");
        std::fs::create_dir_all(raised.join(".humanitl")).expect("raised");
        std::fs::write(
            raised.join(".humanitl/profile.toml"),
            "[config.sandbox]\nmin_isolation = \"kernel\"\n",
        )
        .expect("project profile");
        std::fs::write(
            config_home.join("humanitl/config.toml"),
            format!(
                "[sandbox]\nwork_dir = {:?}\n",
                project.display().to_string()
            ),
        )
        .expect("config.toml");
        let (paths, service) = live_sandbox(home.path(), &config_home);
        let queue = queue();
        let server = server(&queue).with_paths(paths).with_sandbox(service);
        let ask = |plan: Option<v1::sandbox_request::Plan>| {
            server.sandbox_backends(Request::new(v1::SandboxBackendsRequest { plan }))
        };

        let without = ask(None).await.expect("the list answers").into_inner();
        assert_eq!(without.min_isolation, v1::IsolationLevel::Policy as i32);
        assert_eq!(
            without.auto_backend,
            humanitl_sandbox::PLATFORM_BACKEND_NAME
        );
        for entry in &without.backends {
            assert!(
                !codes_of(&entry.diagnostics).contains(&"SANDBOX_035"),
                "{entry:?}"
            );
        }

        let in_raised = v1::sandbox_request::Plan {
            work_dir: raised.display().to_string(),
            ..v1::sandbox_request::Plan::default()
        };
        let with = ask(Some(in_raised.clone()))
            .await
            .expect("the list answers")
            .into_inner();
        assert_eq!(with.min_isolation, v1::IsolationLevel::Kernel as i32);
        assert_eq!(with.auto_backend, humanitl_sandbox::PLATFORM_BACKEND_NAME);
        for name in humanitl_sandbox::LISTED_BACKENDS {
            let entry = backend(&with, name);
            assert!(!entry.available, "{entry:?}");
            assert_eq!(
                codes_of(&entry.diagnostics).contains(&"SANDBOX_035"),
                *name != humanitl_sandbox::VM_BACKEND,
                "{entry:?}"
            );
        }
        let other = other_backend();
        assert!(backend(&with, humanitl_sandbox::PLATFORM_BACKEND_NAME).selected);

        let chosen = ask(Some(v1::sandbox_request::Plan {
            backend: other.to_owned(),
            ..in_raised
        }))
        .await
        .expect("the list answers")
        .into_inner();
        assert!(backend(&chosen, other).selected, "{chosen:?}");
        assert!(
            !backend(&chosen, humanitl_sandbox::PLATFORM_BACKEND_NAME).selected,
            "{chosen:?}"
        );
    }

    /// Ein Endpunkt, der keine URL ist, wird gelesen, bevor der Dienst nach
    /// seiner Probe sieht.
    ///
    /// Die Reihenfolge ist beobachtbar und deshalb Teil des Vertrags: Ein
    /// Daemon ohne Probe antwortete sonst `IPC_006` („diese Fähigkeit fehlt"),
    /// wo der Fake `LLM_007` sagt — auf dieselbe Anfrage zwei Antworten. Der
    /// Fake hat nie eine Probe, also prüft `tests/fake_parity.rs` nur die
    /// Fassung mit Probe; diese Zeile deckt die ohne ab.
    #[tokio::test]
    async fn an_unreadable_endpoint_is_refused_before_the_probe_is_looked_up() {
        let queue = queue();
        let mut server = server(&queue);
        server.llm_probe = None;
        server.llm_probe_error = None;

        let Err(status) = server
            .probe_llm(Request::new(v1::ProbeLlmRequest {
                endpoint: "not-a-url".to_owned(),
                timeout_ms: 0,
                ..v1::ProbeLlmRequest::default()
            }))
            .await
        else {
            panic!("an endpoint that is no url is refused, probe or not");
        };
        let diagnostic = crate::server_stub::diagnostic_from_status(&status)
            .expect("the status carries the diagnostic");
        assert_eq!(
            diagnostic.code,
            codes::LLM_007.as_str(),
            "a daemon without a probe must still say what is wrong with the request"
        );
    }

    /// `ProbeLlm` gibt es (HUM-039), und was es nicht lesen kann, lehnt es
    /// ab, statt zu raten.
    #[tokio::test]
    async fn probe_llm_refuses_an_endpoint_it_cannot_read() {
        let queue = queue();
        let server = server(&queue);
        for endpoint in ["", "not-a-url", "ftp://model.lan/"] {
            let Err(status) = server
                .probe_llm(Request::new(v1::ProbeLlmRequest {
                    endpoint: endpoint.to_owned(),
                    timeout_ms: 50,
                    ..v1::ProbeLlmRequest::default()
                }))
                .await
            else {
                panic!("an endpoint that is no http url is refused: {endpoint:?}");
            };
            assert_ne!(
                status.code(),
                tonic::Code::Unimplemented,
                "the rpc exists: {endpoint:?}"
            );
            let diagnostic = crate::server_stub::diagnostic_from_status(&status)
                .expect("the status carries the diagnostic");
            assert_eq!(
                diagnostic.code, "LLM_007",
                "nothing was measured, so no code may claim a measurement — {endpoint:?}: {}",
                diagnostic.why
            );
        }
    }

    /// Ein Ziel, an dem niemand lauscht, ist `LLM_001` samt einem `curl` —
    /// kein Fehler des Nutzers und keine erfundene Modellliste.
    #[tokio::test(flavor = "multi_thread")]
    async fn probe_llm_reports_an_endpoint_that_does_not_answer() {
        let queue = queue();
        let server = server(&queue);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let port = listener.local_addr().expect("an address").port();
        drop(listener);

        let Err(status) = server
            .probe_llm(Request::new(v1::ProbeLlmRequest {
                endpoint: format!("http://127.0.0.1:{port}"),
                timeout_ms: 2_000,
                ..v1::ProbeLlmRequest::default()
            }))
            .await
        else {
            panic!("nothing is listening on {port}, so the probe must refuse");
        };
        let diagnostic = crate::server_stub::diagnostic_from_status(&status)
            .expect("the status carries the diagnostic");
        assert_eq!(diagnostic.code, "LLM_001", "{}", diagnostic.why);
        assert!(
            matches!(
                diagnostic.fix.as_ref().and_then(|fix| fix.action.as_ref()),
                Some(v1::fix_action::Action::CopyCommand(_))
            ),
            "the fix is a command the human can run: {:?}",
            diagnostic.fix
        );
    }

    #[tokio::test]
    async fn without_a_recording_a_flow_detail_is_not_found_and_a_body_says_why() {
        // `GetFlow` und `GetBody` sind kein `UNIMPLEMENTED` mehr (HUM-026). Ohne
        // Aufzeichnung antwortet der Dienst aus der Registry dieser Sitzung, und
        // was auch die nicht kennt, ist `NOT_FOUND` — nie ein leeres Detail, das
        // wie ein Flow ohne Inhalt aussähe.
        let queue = queue();
        let server = server(&queue);

        let status = server
            .get_flow(Request::new(v1::FlowRef {
                flow_id: FlowId::new().to_string(),
            }))
            .await
            .unwrap_err();
        assert_eq!(status.code(), tonic::Code::NotFound, "{status}");

        // Ein Body dagegen hat ohne Aufzeichnung überhaupt keinen Ort: Der Proxy
        // hält ihn nur, solange die Anfrage läuft. Das sagt der Befund. Die
        // Prüfsumme muss dafür lesbar sein — eine unlesbare wäre `IPC_005`,
        // bevor der Dienst überhaupt nach einer Aufzeichnung sieht.
        let refused = server
            .get_body(Request::new(v1::BodyRef {
                sha256: vec![0u8; 32],
                ..v1::BodyRef::default()
            }))
            .await;
        let Err(status) = refused else {
            panic!("a daemon without a recording has no body to hand out")
        };
        assert!(status.message().contains("RECORDER_001"), "{status}");
    }

    #[tokio::test]
    async fn a_flow_of_this_session_is_answered_from_the_registry() {
        let queue = queue();
        let server = server(&queue);
        let session = SessionId::new();
        let flow = analyzed(session, "api.github.com");
        let id = flow.id;
        queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));

        let detail = server
            .get_flow(Request::new(v1::FlowRef {
                flow_id: id.to_string(),
            }))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(detail.summary.expect("a summary").flow_id, id.to_string());
        assert!(!detail.findings_truncated, "nothing was cut short");
    }

    #[tokio::test]
    async fn rules_without_a_store_name_the_reason_instead_of_answering_empty() {
        // `Rules` ist kein `UNIMPLEMENTED` mehr (HUM-027). Ein Daemon ohne
        // Regelspeicher sagt das; eine leere Liste sähe aus wie „keine Regeln".
        let queue = queue();
        let server = server(&queue);
        let status = server
            .rules(Request::new(v1::RulesRequest {
                op: Some(v1::rules_request::Op::List(())),
            }))
            .await
            .unwrap_err();
        assert_eq!(status.code(), tonic::Code::InvalidArgument);
        assert!(status.message().contains("IPC_005"), "{status}");
        assert!(status.message().contains("rule store"), "{status}");
    }

    #[tokio::test]
    async fn a_decision_without_a_decision_field_is_refused() {
        let queue = queue();
        let server = server(&queue);
        let status = server
            .decide(Request::new(v1::DecideRequest {
                flow_ids: vec![FlowId::new().to_string()],
                ..v1::DecideRequest::default()
            }))
            .await
            .unwrap_err();
        assert_eq!(status.code(), tonic::Code::InvalidArgument);
        assert!(status.message().contains("never an allow"), "{status}");
        assert!(status.message().contains("IPC_004"), "{status}");
    }

    #[tokio::test]
    async fn a_decision_for_a_flow_that_is_not_held_is_failed_precondition() {
        let queue = queue();
        let server = server(&queue);
        let status = server
            .decide(Request::new(v1::DecideRequest {
                flow_ids: vec![FlowId::new().to_string()],
                decision: Some(v1::decide_request::Decision::Allow(())),
                ..v1::DecideRequest::default()
            }))
            .await
            .unwrap_err();
        assert_eq!(status.code(), tonic::Code::FailedPrecondition);
    }

    #[tokio::test]
    async fn an_edited_body_over_the_cap_is_invalid_argument() {
        let queue = queue();
        let config = Config {
            limits: Limits {
                hold_body_cap_bytes: 16,
                ..Limits::default()
            },
            ..Config::default()
        };
        let server = IpcServer::new(Arc::clone(&queue), &config, None);

        let status = server
            .decide(Request::new(v1::DecideRequest {
                flow_ids: vec![FlowId::new().to_string()],
                decision: Some(v1::decide_request::Decision::AllowEdited(
                    v1::EditedRequest {
                        method: v1::Method::Post as i32,
                        url: "https://example.com/x".to_owned(),
                        body: vec![b'x'; 17],
                        ..v1::EditedRequest::default()
                    },
                )),
                ..v1::DecideRequest::default()
            }))
            .await
            .unwrap_err();
        assert_eq!(status.code(), tonic::Code::InvalidArgument);
        assert!(status.message().contains("hold_body_cap_bytes"), "{status}");
    }

    #[tokio::test]
    async fn a_slow_listener_gets_a_lagged_event_and_reloads_with_list_flows() {
        use tokio_stream::StreamExt as _;

        let limits = Limits {
            event_buffer: 8,
            ..Limits::default()
        };
        let queue = Arc::new(HoldQueue::with_registry(
            &limits,
            Arc::new(FlowRegistry::new(&limits)),
        ));
        let config = Config {
            limits,
            ..Config::default()
        };
        let server = IpcServer::new(Arc::clone(&queue), &config, None);
        // Der Strom wird angelegt und dann nicht gelesen: genau der Zuhörer,
        // den der Rundfunk überholt.
        let mut stream = server.event_stream(&v1::SubscribeRequest::default());

        let session = SessionId::new();
        for _ in 0..20 {
            let flow = analyzed(session, "example.com");
            queue
                .registry()
                .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
            queue.publish(flow.received_event());
        }

        let event = stream.next().await.expect("the stream stays open").unwrap();
        let Some(v1::flow_event::Event::Lagged(lagged)) = event.event else {
            panic!("the first event after the overrun is Lagged, got {event:?}");
        };
        assert!(lagged.dropped > 0, "Lagged names how many events are gone");

        // Nachladen: die Registry kennt jeden Flow, auch die verpassten.
        assert_eq!(
            server.page(&v1::ListFlowsRequest::default(), true).total,
            20
        );
    }

    /// `event_buffer = 8`, der Abonnent liest nicht, 50 Flüsse entstehen: Das
    /// erste gelesene Ereignis ist `Lagged` mit mindestens 42 verlorenen, danach
    /// kommen die aktuellen (HUM-057).
    #[tokio::test]
    async fn subscriber_lag_gets_lagged_event() {
        use tokio_stream::StreamExt as _;

        let limits = Limits {
            event_buffer: 8,
            ..Limits::default()
        };
        let queue = Arc::new(HoldQueue::with_registry(
            &limits,
            Arc::new(FlowRegistry::new(&limits)),
        ));
        let config = Config {
            limits,
            ..Config::default()
        };
        let server = IpcServer::new(Arc::clone(&queue), &config, None);
        let mut stream = server.event_stream(&v1::SubscribeRequest::default());

        let session = SessionId::new();
        let mut ids = Vec::new();
        for _ in 0..50 {
            let flow = analyzed(session, "example.com");
            ids.push(flow.id.to_string());
            queue
                .registry()
                .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
            queue.publish(flow.received_event());
        }

        let first = stream.next().await.expect("the stream stays open").unwrap();
        let Some(v1::flow_event::Event::Lagged(lagged)) = first.event else {
            panic!("the first event after the overrun is Lagged, got {first:?}");
        };
        assert!(lagged.dropped >= 42, "dropped {}", lagged.dropped);

        // Danach die aktuellen: die Flüsse, die nach dem Überlauf noch im
        // Puffer standen, bis zum letzten.
        let dropped = usize::try_from(lagged.dropped).unwrap();
        for expected in &ids[dropped..] {
            let event = stream.next().await.expect("the stream stays open").unwrap();
            let Some(v1::flow_event::Event::Received(received)) = event.event else {
                panic!("a current Received after Lagged, got {event:?}");
            };
            let id = received
                .summary
                .as_ref()
                .map(|summary| summary.flow_id.clone())
                .unwrap_or_default();
            assert_eq!(&id, expected);
        }
    }

    /// GitHub #312: Ließen sich die Zugangsdaten einer früheren Fassung nicht
    /// aus der Aufzeichnung entfernen, steht es im Doctor, mit einem nächsten
    /// Schritt; sonst fehlt die Zeile.
    #[tokio::test]
    async fn the_doctor_says_when_old_credentials_stay_in_the_recording() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("humanitl.db");
        let open = || {
            humanitl_recorder::Recorder::open(
                &db,
                &dir.path().join("blobs"),
                humanitl_recorder::RecorderSettings::default(),
            )
            .unwrap()
        };
        let line = async |recorder: &humanitl_recorder::Recorder| {
            let server =
                IpcServer::new(queue(), &Config::default(), None).with_recorder(recorder.clone());
            let report = server
                .doctor(Request::new(v1::DoctorRequest::default()))
                .await
                .unwrap()
                .into_inner();
            report
                .checks
                .into_iter()
                .find(|check| check.id == "recording")
        };
        let recorder = open();
        assert_eq!(line(&recorder).await, None);
        drop(recorder);

        // Eine alte Zeile, die sich nicht ändern lässt.
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch(
                "PRAGMA foreign_keys = OFF;
                 INSERT INTO messages (flow_id, dir, headers_json, size)
                   VALUES ('f', 'request', '[[\"cookie\",\"a=b\"]]', 0);
                 CREATE TRIGGER refuse BEFORE UPDATE ON messages
                   BEGIN SELECT RAISE(ABORT, 'no'); END;
                 DROP TABLE pending_steps;
                 PRAGMA user_version = 15;",
            )
            .unwrap();
        let recorder = open();
        for _ in 0..500 {
            if recorder.old_credentials().is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let line = line(&recorder).await.expect("the line");
        assert_eq!(line.status, i32::from(v1::CheckStatus::Warn));
        let found = line.diagnostic.expect("the finding");
        assert_eq!(found.code, "RECORDER_006");
        assert!(found.fix.is_some());
    }

    /// Ging der eine Befund einer Störung der Aufzeichnung mit einem
    /// Überlauf verloren, folgt er hinter `Lagged` erneut (HUM-250, Review):
    /// Sonst bliebe die Oberfläche grün, während nichts aufgezeichnet wird.
    #[tokio::test]
    async fn a_lag_during_a_recorder_outage_repeats_the_outage() {
        use tokio_stream::StreamExt as _;

        let limits = Limits {
            event_buffer: 8,
            ..Limits::default()
        };
        let queue = Arc::new(HoldQueue::with_registry(
            &limits,
            Arc::new(FlowRegistry::new(&limits)),
        ));
        let config = Config {
            limits,
            ..Config::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let recorder = humanitl_recorder::Recorder::open(
            &dir.path().join("humanitl.db"),
            &dir.path().join("blobs"),
            humanitl_recorder::RecorderSettings::default(),
        )
        .unwrap();
        let server =
            IpcServer::new(Arc::clone(&queue), &config, None).with_recorder(recorder.clone());
        // Der Strom steht, bevor die Störung beginnt: Der Rückstand beim
        // Abonnieren ist leer, und nur die Wiederholung kann sie bringen.
        let mut stream = server.event_stream(&v1::SubscribeRequest::default());

        let session = SessionId::new();
        // Ohne Sitzung scheitert die Zeile: die Störung.
        recorder.apply(&analyzed(session, "lost.example").received_event());
        recorder.flush().await;
        assert_eq!(recorder.outage().len(), 1);
        for _ in 0..50 {
            let flow = analyzed(session, "example.com");
            queue
                .registry()
                .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
            queue.publish(flow.received_event());
        }

        let first = stream.next().await.expect("the stream stays open").unwrap();
        assert!(
            matches!(first.event, Some(v1::flow_event::Event::Lagged(_))),
            "{first:?}"
        );
        let second = stream.next().await.expect("the stream stays open").unwrap();
        let Some(v1::flow_event::Event::Diagnostic(diagnostic)) = second.event else {
            panic!("the outage follows the lag, got {second:?}");
        };
        assert_eq!(diagnostic.code, "RECORDER_003");
    }

    /// Das Detail trägt die Befunde, die am Fluss stehen: ein am Cap
    /// geblockter Fluss `LIMIT_001` mit dem Regelvorschlag `stream: true`, ein
    /// anderer keinen (HUM-057, HUM-058 Zeile 9).
    #[tokio::test]
    async fn the_detail_carries_the_diagnostics_of_its_flow() {
        let queue = queue();
        let server = server(&queue);
        let session = SessionId::new();
        let at_cap = analyzed(session, "upload.example.com");
        let quiet = analyzed(session, "upload.example.com");
        for flow in [&at_cap, &quiet] {
            queue
                .registry()
                .insert(FlowRecord::new(flow, &ConnMeta::plain(session)));
        }
        let rule = humanitl_core::Rule::new(
            humanitl_core::RuleId::new(),
            humanitl_core::Action::Ask,
            humanitl_core::Matcher::host(humanitl_core::HostPattern::Exact(HostName::Dns(
                "upload.example.com".to_owned(),
            ))),
        )
        .with_stream(true);
        queue.publish(FlowEvent::Diagnostic {
            flow_id: Some(at_cap.id),
            at: SystemTime::now(),
            diagnostic: Box::new(
                Diagnostic::builder(codes::LIMIT_001, Severity::Warning)
                    .why("the request body is 41943040 bytes".to_owned())
                    .fix(humanitl_core::FixAction::AddRule(Box::new(rule)))
                    .build(),
            ),
        });

        let detail = |id: FlowId| {
            let server = &server;
            async move {
                server
                    .get_flow(Request::new(v1::FlowRef {
                        flow_id: id.to_string(),
                    }))
                    .await
                    .unwrap()
                    .into_inner()
            }
        };
        let blocked = detail(at_cap.id).await;
        assert_eq!(blocked.diagnostics.len(), 1, "{:?}", blocked.diagnostics);
        let limit = &blocked.diagnostics[0];
        assert_eq!(limit.code, "LIMIT_001");
        let Some(v1::fix_action::Action::AddRule(suggested)) =
            limit.fix.as_ref().and_then(|fix| fix.action.clone())
        else {
            panic!("the fix is a rule, got {:?}", limit.fix);
        };
        assert!(suggested.stream, "the suggestion streams");
        assert_eq!(suggested.action, v1::RuleAction::Ask as i32);

        assert!(detail(quiet.id).await.diagnostics.is_empty());
    }

    /// Eine Aufzeichnung in `dir` mit laufender Sitzung `session`.
    fn recording_in(dir: &std::path::Path, session: SessionId) -> humanitl_recorder::Recorder {
        let recorder = humanitl_recorder::Recorder::open(
            &dir.join("humanitl.db"),
            &dir.join("blobs"),
            humanitl_recorder::RecorderSettings::default(),
        )
        .unwrap();
        recorder.start_session(&humanitl_recorder::SessionMeta {
            id: session,
            started_at: SystemTime::now(),
            sandbox_profile: "default".to_owned(),
            llm_endpoint: None,
            work_dir: "/w".to_owned(),
            agent: "opencode".to_owned(),
        });
        recorder
    }

    /// `GetFlow` über eine Anfrage.
    async fn get_flow(server: &IpcServer, id: FlowId) -> v1::FlowDetail {
        server
            .get_flow(Request::new(v1::FlowRef {
                flow_id: id.to_string(),
            }))
            .await
            .unwrap()
            .into_inner()
    }

    /// Nach einem Neustart des Daemons kommen die Befunde eines Flusses aus
    /// der Aufzeichnung: dieselben, in derselben Reihenfolge, mit demselben
    /// `fix` in der Wire-Form wie aus der Registry vorher (HUM-256).
    #[tokio::test]
    async fn get_flow_after_a_restart_takes_the_diagnostics_from_the_recording() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionId::new();
        let flow = analyzed(session, "upload.example.com");
        let rule = humanitl_core::Rule::new(
            humanitl_core::RuleId::new(),
            humanitl_core::Action::Ask,
            humanitl_core::Matcher::host(humanitl_core::HostPattern::Exact(HostName::Dns(
                "upload.example.com".to_owned(),
            )))
            .with_path_prefixes(vec!["/v1".to_owned()]),
        )
        .with_stream(true)
        .with_expiry(humanitl_core::Expiry::Session(session))
        .created_from(flow.id);
        let offered = [
            Diagnostic::builder(codes::LIMIT_001, Severity::Warning)
                .why("the request body is 41943040 bytes".to_owned())
                .fix(humanitl_core::FixAction::AddRule(Box::new(rule)))
                .build(),
            Diagnostic::builder(codes::LIMIT_004, Severity::Warning)
                .why("the response went silent".to_owned())
                .fix(humanitl_core::FixAction::ChangeSetting {
                    key: "limits.body_timeout_secs".to_owned(),
                    value: "60".to_owned(),
                })
                .build(),
        ];
        let before = {
            let recorder = recording_in(dir.path(), session);
            let queue = Arc::new(
                HoldQueue::with_registry(
                    &Limits::default(),
                    Arc::new(FlowRegistry::new(&Limits::default())),
                )
                .recording(recorder.clone()),
            );
            queue
                .registry()
                .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
            queue.publish(flow.received_event());
            for diagnostic in &offered {
                queue.publish(FlowEvent::Diagnostic {
                    flow_id: Some(flow.id),
                    at: SystemTime::now(),
                    diagnostic: Box::new(diagnostic.clone()),
                });
            }
            let server = server(&queue).with_recorder(recorder);
            get_flow(&server, flow.id).await.diagnostics
        };
        assert_eq!(before.len(), 2, "{before:?}");

        // Der neue Daemon: dieselbe Datei, eine leere Registry.
        let queue = queue();
        let server = server(&queue).with_recorder(recording_in(dir.path(), SessionId::new()));
        assert!(queue.registry().get(flow.id).is_none());
        let after = get_flow(&server, flow.id).await.diagnostics;
        let expected: Vec<v1::Diagnostic> = offered
            .iter()
            .map(crate::convert::diagnostic_to_proto)
            .collect();
        assert_eq!(after, expected, "the same diagnostics, order and fix");
        assert_eq!(before, after, "and what the running daemon showed");
    }

    /// Die Registry bleibt der Rückfall der laufenden Sitzung: Kennt sie mehr
    /// Befunde als die Aufzeichnung, gelten ihre, und ihr `why` verlässt den
    /// Daemon maskiert wie aus der Aufzeichnung (HUM-256).
    #[tokio::test]
    async fn the_registry_stays_the_fallback_and_is_masked_like_the_recording() {
        const SECRET: &str = "sk-live-0123456789abcdef";
        let dir = tempfile::tempdir().unwrap();
        let session = SessionId::new();
        let recorder = recording_in(dir.path(), session);
        recorder.mask_secret(SECRET, None);
        let queue = Arc::new(
            HoldQueue::with_registry(
                &Limits::default(),
                Arc::new(FlowRegistry::new(&Limits::default())),
            )
            .recording(recorder.clone()),
        );
        let flow = analyzed(session, "upload.example.com");
        queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
        queue.publish(flow.received_event());
        // Der erste Befund geht in beide, der zweite nur in die Registry, wie
        // bei einer Zeile, deren Schreiben scheiterte.
        queue.publish(FlowEvent::Diagnostic {
            flow_id: Some(flow.id),
            at: SystemTime::now(),
            diagnostic: Box::new(
                Diagnostic::builder(codes::FINDINGS_002, Severity::Warning)
                    .why("the scan stopped early".to_owned())
                    .build(),
            ),
        });
        queue.registry().record(&FlowEvent::Diagnostic {
            flow_id: Some(flow.id),
            at: SystemTime::now(),
            diagnostic: Box::new(
                Diagnostic::builder(codes::LIMIT_001, Severity::Warning)
                    .why(format!("the request to /v1?key={SECRET} is too large"))
                    .build(),
            ),
        });
        let server = server(&queue).with_recorder(recorder);

        let shown = get_flow(&server, flow.id).await.diagnostics;
        let codes: Vec<&str> = shown.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(
            codes,
            ["FINDINGS_002", "LIMIT_001"],
            "the registry knows more"
        );
        assert_eq!(shown[1].why, "the request to /v1?key=•••• is too large");

        // Ein Fluss ohne Zeile, den nur die Registry kennt: derselbe Schutz.
        let unrecorded = analyzed(session, "upload.example.com");
        queue
            .registry()
            .insert(FlowRecord::new(&unrecorded, &ConnMeta::plain(session)));
        queue.registry().record(&FlowEvent::Diagnostic {
            flow_id: Some(unrecorded.id),
            at: SystemTime::now(),
            diagnostic: Box::new(
                Diagnostic::builder(codes::LIMIT_001, Severity::Warning)
                    .why(format!("key {SECRET}"))
                    .build(),
            ),
        });
        let shown = get_flow(&server, unrecorded.id).await.diagnostics;
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert_eq!(shown[0].why, "key ••••");
    }

    /// Gleich lange Listen mit verschiedenem Inhalt: Ein Befund steht nur in
    /// der Aufzeichnung, ein anderer nur in der Registry. `GetFlow` zeigt
    /// beide, in Reihenfolge, statt einen nach der Länge zu verwerfen (HUM-256,
    /// Review).
    #[tokio::test]
    async fn equal_length_lists_are_merged_by_identity() {
        let dir = tempfile::tempdir().unwrap();
        let session = SessionId::new();
        let recorder = recording_in(dir.path(), session);
        let queue = Arc::new(
            HoldQueue::with_registry(
                &Limits::default(),
                Arc::new(FlowRegistry::new(&Limits::default())),
            )
            .recording(recorder.clone()),
        );
        let flow = analyzed(session, "upload.example.com");
        queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
        queue.publish(flow.received_event());
        let scan = Diagnostic::builder(codes::FINDINGS_002, Severity::Warning)
            .why("the scan stopped early".to_owned())
            .build();
        let blocking = Diagnostic::builder(codes::LIMIT_001, Severity::Warning)
            .why("the request body is 41943040 bytes".to_owned())
            .build();
        // Nur in der Aufzeichnung, wie ein Befund vor dem Datensatz.
        recorder.store_diagnostic(flow.id, &scan, |_| String::new());
        // Nur in der Registry, wie eine Zeile, deren Schreiben scheiterte.
        queue.registry().record(&FlowEvent::Diagnostic {
            flow_id: Some(flow.id),
            at: SystemTime::now(),
            diagnostic: Box::new(blocking),
        });
        let server = server(&queue).with_recorder(recorder);

        let shown = get_flow(&server, flow.id).await.diagnostics;
        let codes: Vec<&str> = shown.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["FINDINGS_002", "LIMIT_001"]);
    }

    /// Ein Schlüssel, der erst nach dem Schreiben eines Befunds zu den Masken
    /// kommt, steht auch im aufgezeichneten `why` maskiert, und der Befund
    /// erscheint einmal, nicht als zwei verschiedene Fassungen (HUM-256,
    /// Review).
    #[tokio::test]
    async fn a_mask_added_after_recording_applies_and_keeps_one_copy() {
        const SECRET: &str = "sk-live-0123456789abcdef";
        let dir = tempfile::tempdir().unwrap();
        let session = SessionId::new();
        let recorder = recording_in(dir.path(), session);
        let queue = Arc::new(
            HoldQueue::with_registry(
                &Limits::default(),
                Arc::new(FlowRegistry::new(&Limits::default())),
            )
            .recording(recorder.clone()),
        );
        let flow = analyzed(session, "upload.example.com");
        queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
        queue.publish(flow.received_event());
        queue.publish(FlowEvent::Diagnostic {
            flow_id: Some(flow.id),
            at: SystemTime::now(),
            diagnostic: Box::new(
                Diagnostic::builder(codes::LIMIT_001, Severity::Warning)
                    .why(format!("key {SECRET}"))
                    .build(),
            ),
        });
        recorder.flush().await;
        recorder.mask_secret(SECRET, None);
        let server = server(&queue).with_recorder(recorder);

        let shown = get_flow(&server, flow.id).await.diagnostics;
        let whys: Vec<&str> = shown.iter().map(|d| d.why.as_str()).collect();
        assert_eq!(whys, ["key ••••"]);
    }

    /// Das Zusammenführen hält die Reihenfolge, nimmt jeden Befund einmal und
    /// hält die Grenze ein.
    #[test]
    fn merging_keeps_order_drops_duplicates_and_caps() {
        let d = |why: &str| v1::Diagnostic {
            code: "LIMIT_004".to_owned(),
            why: why.to_owned(),
            ..v1::Diagnostic::default()
        };
        let whys = |list: Vec<v1::Diagnostic>| -> Vec<String> {
            list.into_iter().map(|diagnostic| diagnostic.why).collect()
        };
        assert_eq!(
            whys(super::merge_diagnostics(
                &[d("a"), d("c"), d("d")],
                &[d("b"), d("c"), d("e")]
            )),
            ["a", "b", "c", "d", "e"]
        );
        assert_eq!(
            whys(super::merge_diagnostics(
                &[d("a"), d("b")],
                &[d("a"), d("b")]
            )),
            ["a", "b"]
        );
        let many: Vec<v1::Diagnostic> = (0..20).map(|n| d(&n.to_string())).collect();
        assert_eq!(
            super::merge_diagnostics(&many, &[]).len(),
            humanitl_core::MAX_FLOW_DIAGNOSTICS
        );
    }

    /// Ein durchgereichter Fluss ist eingeklappt, seine Warnung nicht.
    ///
    /// Der Filter für `include_passthrough: false` versteckt jedes Ereignis
    /// eines Durchreich-Flusses. Ein Befund darf davon nie betroffen sein:
    /// `LLM_005` warnt vor genau der Anfrage, die hier versteckt wird, und mit
    /// ihr zu verschwinden kehrte die Zusage aus `docs/SECURITY.md` 3.1 um
    /// („ein Treffer erzeugt eine Warnung"). Geprüft wird über
    /// [`IpcServer::event_stream`], nicht über den rohen Rundfunk: Nur der
    /// Strom des Dienstes trägt den Filter, und nur seine Zustellung zählt.
    #[tokio::test]
    async fn a_warning_survives_the_passthrough_filter_that_hides_its_flow() {
        let queue = queue();
        let session = SessionId::new();
        let server = IpcServer::new(Arc::clone(&queue), &Config::default(), Some(session));
        let mut stream = server.event_stream(&v1::SubscribeRequest::default());

        let mut flow = analyzed(session, "192.168.1.50");
        queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
        // Erst die Entscheidung: Danach steht `passthrough = true` am
        // Datensatz, und genau in diesem Zustand liest die Filter-Closure
        // beim Pollen.
        let decided = flow
            .apply(
                TransitionInput::Decide {
                    decision: humanitl_core::Decision::Allow,
                    source: humanitl_core::DecisionSource::Passthrough,
                },
                SystemTime::now(),
            )
            .unwrap();
        queue.publish(decided);
        queue.publish(FlowEvent::Diagnostic {
            flow_id: Some(flow.id),
            at: SystemTime::now(),
            diagnostic: Box::new(
                Diagnostic::builder(codes::LLM_005, Severity::Warning)
                    .why("two potential secrets".to_owned())
                    .build(),
            ),
        });
        queue.publish(FlowEvent::Recorded {
            flow_id: flow.id,
            at: SystemTime::now(),
        });

        let mut seen = Vec::new();
        while let Ok(Some(event)) = tokio::time::timeout(
            std::time::Duration::from_millis(500),
            tokio_stream::StreamExt::next(&mut stream),
        )
        .await
        {
            let event = event.unwrap();
            let Some(inner) = event.event else { continue };
            seen.push(inner);
            if seen.len() == 1 {
                break;
            }
        }

        let Some(v1::flow_event::Event::FlowDiagnostic(warning)) = seen.first() else {
            panic!("the only event that reaches a default subscriber is the warning: {seen:?}");
        };
        assert_eq!(
            warning.flow_id,
            flow.id.to_string(),
            "and it names the flow it warns about, so the details are reachable"
        );
        assert_eq!(
            warning.diagnostic.as_ref().map(|d| d.code.as_str()),
            Some("LLM_005")
        );
    }

    /// Mit `include_passthrough` kommt alles durch, die Warnung eingeschlossen.
    #[tokio::test]
    async fn with_include_passthrough_the_whole_flow_arrives() {
        let queue = queue();
        let session = SessionId::new();
        let server = IpcServer::new(Arc::clone(&queue), &Config::default(), Some(session));
        let mut stream = server.event_stream(&v1::SubscribeRequest {
            include_passthrough: true,
            ..v1::SubscribeRequest::default()
        });

        let mut flow = analyzed(session, "192.168.1.50");
        queue
            .registry()
            .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
        let decided = flow
            .apply(
                TransitionInput::Decide {
                    decision: humanitl_core::Decision::Allow,
                    source: humanitl_core::DecisionSource::Passthrough,
                },
                SystemTime::now(),
            )
            .unwrap();
        queue.publish(decided);

        let event = tokio::time::timeout(
            std::time::Duration::from_millis(500),
            tokio_stream::StreamExt::next(&mut stream),
        )
        .await
        .expect("an event")
        .expect("the stream stays open")
        .unwrap();
        assert!(
            matches!(event.event, Some(v1::flow_event::Event::Decided(_))),
            "{event:?}"
        );
    }

    #[tokio::test]
    /// Ohne `order_by` gilt „nach Ankunft, neueste zuerst".
    ///
    /// Die Registry sortierte hier bis HUM-022 aufsteigend, weil sie nur nach
    /// dem Wort `desc` sah; die Aufzeichnung, der Fake und die Beschreibung des
    /// Vertrags sagten absteigend. Der Schlüssel wird jetzt an einer Stelle
    /// gelesen ([`crate::validate::order_by`]), und alle drei sagen dasselbe.
    async fn list_flows_orders_by_arrival_and_honours_the_limit() {
        let queue = queue();
        let server = server(&queue);
        let session = SessionId::new();
        let mut ids = Vec::new();
        for host in ["a.example.com", "b.example.com", "c.example.com"] {
            let flow = analyzed(session, host);
            ids.push(flow.id);
            queue
                .registry()
                .insert(FlowRecord::new(&flow, &ConnMeta::plain(session)));
        }

        let page = server.page(&v1::ListFlowsRequest::default(), true);
        assert_eq!(page.total, 3);
        let order: Vec<String> = page.flows.iter().map(|row| row.flow_id.clone()).collect();
        let expected: Vec<String> = ids.iter().map(ToString::to_string).collect();
        let newest_first: Vec<String> = expected.iter().rev().cloned().collect();
        assert_eq!(order, newest_first);

        let filtered = server.page(
            &v1::ListFlowsRequest {
                filter: "host:b.example.com".to_owned(),
                ..v1::ListFlowsRequest::default()
            },
            true,
        );
        assert_eq!(filtered.flows.len(), 1);

        let first = server.page(
            &v1::ListFlowsRequest {
                limit: 2,
                ..v1::ListFlowsRequest::default()
            },
            true,
        );
        assert_eq!(first.flows.len(), 2);
        assert_eq!(first.next_cursor, newest_first[1]);
    }

    /// Ein hinterlegter Schlüssel geht nur an die Herkunft seines eigenen
    /// Servers (HUM-289): ohne Namen der des aktiven, mit Namen der dieses
    /// Eintrags, und keiner an die Herkunft eines anderen.
    #[tokio::test]
    async fn a_stored_key_goes_only_to_the_origin_of_its_own_server() {
        const HOME_KEY: &str = "sk-home-0123456789abcdef";
        const CLOUD_KEY: &str = "sk-cloud-0123456789abcdef";
        let dir = tempfile::tempdir().unwrap();
        let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([
            ("HOME", dir.path().display().to_string()),
            (
                "XDG_CONFIG_HOME",
                dir.path().join("config").display().to_string(),
            ),
            (
                "XDG_DATA_HOME",
                dir.path().join("data").display().to_string(),
            ),
        ]));
        let keys = humanitl_config::secret::KeyStore::for_paths(&paths).with_secret_tool(None);
        for (name, key) in [("llm", HOME_KEY), ("cloud", CLOUD_KEY)] {
            keys.store_named(name, &humanitl_config::secret::ApiKey::new(key).unwrap())
                .unwrap();
        }
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(
            paths.config_path(),
            r#"[llm]
active = "home"
endpoint = "http://home.lan:11434/"
api_key_ref = "file:llm"
[llm.servers.home]
endpoint = "http://home.lan:11434/"
api_key_ref = "file:llm"
[llm.servers.cloud]
endpoint = "https://api.example.com/v1"
api_key_ref = "file:cloud"
"#,
        )
        .unwrap();
        let queue = queue();
        let server = server(&queue).with_paths(paths).with_key_store(keys);
        let home = url::Url::parse("http://home.lan:11434/v1").unwrap();
        let cloud = url::Url::parse("https://api.example.com/v1").unwrap();
        let sent =
            |key: Option<humanitl_config::secret::ApiKey>| key.map(|key| key.expose().to_owned());

        let active = server.probe_key(&home, "", true, "").await.unwrap();
        assert_eq!(sent(active).as_deref(), Some(HOME_KEY));
        let elsewhere = server.probe_key(&cloud, "", true, "").await.unwrap();
        assert!(
            elsewhere.is_none(),
            "the key of the active server went to the origin of another server"
        );

        let own = server.probe_key(&cloud, "", true, "cloud").await.unwrap();
        assert_eq!(
            sent(own).as_deref(),
            Some(CLOUD_KEY),
            "a saved server is probed with its own key"
        );
        let crossed = server.probe_key(&home, "", true, "cloud").await.unwrap();
        assert!(
            crossed.is_none(),
            "the key of a saved server went to the origin of the active one"
        );

        let unknown = server.probe_key(&home, "", true, "nope").await.unwrap_err();
        assert_eq!(unknown.code, codes::CONFIG_021);
    }

    /// `humanitl app` (HUM-539): Nur ein Strom mit `desktop_app` gilt als
    /// verbundene App und bekommt die Bitte; ein anderer Abonnent, etwa das
    /// CLI unter `--ask`, weder das eine noch das andere. Ohne Aufzeichnung,
    /// denn die Bitte braucht das Register nicht.
    #[tokio::test]
    async fn open_in_app_reaches_only_a_desktop_app_stream() {
        use tokio_stream::StreamExt as _;

        let limits = Limits::default();
        let queue = Arc::new(HoldQueue::with_registry(
            &limits,
            Arc::new(FlowRegistry::new(&limits)),
        ));
        let server = IpcServer::new(Arc::clone(&queue), &Config::default(), None);
        let ask = |path: &str| v1::ProjectsRequest {
            op: Some(v1::projects_request::Op::OpenInApp(
                v1::projects_request::OpenInApp {
                    path: path.to_owned(),
                },
            )),
        };

        let _cli = server.event_stream(&v1::SubscribeRequest::default());
        let alone = server.projects(Request::new(ask("/home/dev/api"))).await;
        assert!(
            !alone.unwrap().into_inner().app_reached,
            "a stream without desktop_app is no app"
        );

        let mut app = server.event_stream(&v1::SubscribeRequest {
            desktop_app: true,
            ..v1::SubscribeRequest::default()
        });
        let reached = server.projects(Request::new(ask("/home/dev/api"))).await;
        assert!(reached.unwrap().into_inner().app_reached);
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let event = app.next().await.unwrap().unwrap();
                if let Some(v1::flow_event::Event::OpenInApp(open)) = event.event {
                    return open.path;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(event, "/home/dev/api");

        let relative = server.projects(Request::new(ask("api"))).await.unwrap_err();
        assert_eq!(relative.code(), tonic::Code::InvalidArgument);
    }
}
