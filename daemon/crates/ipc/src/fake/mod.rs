//! Der Fake-Daemon: dieselbe Schnittstelle, eine Datei statt eines Proxys.
//!
//! Der Fake erfüllt [`DaemonApi`] und läuft im echten Binary hinter dem echten
//! Socket (`humanitld --fake <session.jsonl>`). Die Oberfläche sieht keinen
//! Unterschied: Flows kommen mit ihrem Timing an, Holds sind echt (der
//! Zeitgeber läuft, `Decide` beendet den Hold, ein Ablauf blockt), Regeln
//! liegen im Speicher, Sandbox und Terminal antworten plausibel.
//!
//! Was der Fake nicht hat: einen Proxy, eine Sandbox, ein Sprachmodell, eine
//! Datenbank. Er ist das Werkzeug, mit dem die Oberfläche gebaut wird, bevor
//! es diese Dinge gibt (HUM-005).

pub mod player;
mod projects;
mod sessions;
pub mod state;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use humanitl_config::{Sources, load};
use humanitl_core::diagnostics::codes;
use humanitl_core::{Decision, DecisionSource, Diagnostic, FlowId, RuleId, Severity};
use tokio::sync::mpsc;
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tokio_stream::wrappers::{BroadcastStream, UnboundedReceiverStream};

use crate::convert;
use crate::convert::{after, before, diagnostic_to_proto, lagged_event, matches_filter, timestamp};
use crate::server_stub::{BoxStream, DaemonApi};
use crate::v1;
use crate::validate;
use crate::{PROTO_MAJOR, PROTO_MINOR};

pub use crate::convert::EditedRequestError;
pub use player::{Gates, PlayerOptions, Session, SessionError};
pub use state::{FakeFlow, FakeState, SessionMeta, StoredResponse};

/// Die mitgelieferte Regel, die `models.dev` blockt.
///
/// Die Sitzungsdatei `fixtures/sessions/mixed.jsonl` verweist auf diese Id;
/// so zeigt die Oberfläche zu der automatischen Entscheidung die Regel, die
/// sie getroffen hat.
pub const BUNDLED_BLOCK_RULE: &str = "018f0000-0000-7000-8000-0000000000a1";

/// Die mitgelieferte Regel für die Durchreiche zum Sprachmodell.
pub const BUNDLED_PASSTHROUGH_RULE: &str = "018f0000-0000-7000-8000-0000000000a2";

/// Wie der Fake läuft.
#[derive(Debug, Clone, Copy)]
pub struct FakeOptions {
    /// Zeitraffer für die Zeitstempel der Datei.
    pub speed: f64,
    /// Die Datei nach dem Ende neu starten.
    pub repeat: bool,
    /// Auch die Wartezeiten raffen.
    pub scale_timeouts: bool,
    /// Die Wartezeit für `hold`-Zeilen ohne eigenen Wert.
    pub hold_timeout: Duration,
    /// Kapazität des Ereignis-Rundfunks (`limits.event_buffer`).
    pub event_buffer: usize,
}

impl Default for FakeOptions {
    fn default() -> Self {
        Self {
            speed: 1.0,
            repeat: false,
            scale_timeouts: false,
            hold_timeout: Duration::from_secs(300),
            event_buffer: 1024,
        }
    }
}

impl FakeOptions {
    /// Die Einstellungen des Abspielers, die daraus folgen.
    #[must_use]
    fn player(self) -> PlayerOptions {
        PlayerOptions {
            speed: self.speed,
            repeat: self.repeat,
            scale_timeouts: self.scale_timeouts,
            hold_timeout: self.hold_timeout,
        }
    }
}

/// Ein Daemon, der eine aufgezeichnete Sitzung spielt.
#[derive(Debug)]
pub struct FakeDaemon {
    state: Arc<FakeState>,
    session: Arc<Session>,
    options: FakeOptions,
    /// Dieselbe Grenze, die der echte Dienst aus `limits.hold_body_cap_bytes`
    /// bekommt. Der Fake liest keine Konfiguration und nimmt deshalb die
    /// Vorgabe; ohne sie fehlte ihm die Prüfung ganz, und eine bearbeitete
    /// Anfrage beliebiger Größe käme durch, die der Daemon mit `IPC_004`
    /// ablehnt.
    body_cap_bytes: u64,
    /// Dasselbe Budget, mit dem der echte Dienst einen Body für
    /// `BodyRef.decoded` entpackt (`limits.preview_cap_bytes` und
    /// `limits.max_decompress_ratio`). Ohne es entpackte der Fake ohne Grenze,
    /// und eine Bombe im Skript fiele erst gegen den Daemon auf (HUM-119).
    decode_cap_bytes: usize,
    max_decompress_ratio: u32,
    /// Die Bitten von `humanitl app` an eine verbundene App, wie im Daemon
    /// (HUM-539).
    app_requests: crate::app_requests::AppRequests,
    /// Das Gedächtnis von `Sessions` (GitHub #144), wie im Daemon.
    status: crate::status::StatusService,
    /// Der Vermerk des ersten Laufs (GitHub #231), im Speicher statt im
    /// Datenverzeichnis: Der Fake schreibt keine Datei.
    onboarding: std::sync::Mutex<Option<crate::onboarding::Finished>>,
}

impl FakeDaemon {
    /// Der Server, dem ein `LlmKey` gilt, wie im echten Dienst: der
    /// genannte, sonst der aktive, ohne Einträge keiner (HUM-289).
    fn key_target(&self, named: &str) -> Result<Option<String>, Diagnostic> {
        if !named.is_empty() {
            humanitl_config::servers::check_name(named)?;
            return Ok(Some(named.to_owned()));
        }
        let table = self.state.llm_servers();
        if !humanitl_config::servers::has_servers(&table) {
            return Ok(None);
        }
        humanitl_config::servers::active_name(&table)
            .map(Some)
            .ok_or_else(|| {
                Diagnostic::builder(codes::CONFIG_021, Severity::Error)
                    .why("LlmKey changed nothing: no model server is active".to_owned())
                    .build()
            })
    }

    /// `LlmKey` für den Schlüssel eines Servers im Fake: nur die Aussage
    /// „hinterlegt", nie der Schlüssel.
    /// `LlmKey` mit `agent` (GitHub #199), wie der Dienst: nur für einen
    /// Agenten, der mit seinem eigenen Anbieter spricht.
    fn agent_key(
        &self,
        agent: &str,
        op: Option<v1::llm_key_request::Op>,
    ) -> Result<v1::LlmKeyStatus, Diagnostic> {
        let registry = humanitl_sandbox::AdapterRegistry::builtin();
        let Some(adapter) = registry.get(agent) else {
            return Err(Diagnostic::builder(codes::CONFIG_021, Severity::Error)
                .why(format!(
                    "LlmKey changed nothing: there is no agent {agent:?}"
                ))
                .build());
        };
        if adapter.uses_model_server() {
            return Err(Diagnostic::builder(codes::CONFIG_021, Severity::Error)
                .why(format!(
                    "LlmKey changed nothing: {} reaches a model only through the model server",
                    adapter.descriptor().display_name()
                ))
                .build());
        }
        match op {
            Some(v1::llm_key_request::Op::Status(_)) => {}
            Some(v1::llm_key_request::Op::Set(set)) => {
                humanitl_config::secret::ApiKey::from_pasted(&set.key)?;
                self.state.set_agent_key(agent, true);
            }
            Some(v1::llm_key_request::Op::Remove(_)) => self.state.set_agent_key(agent, false),
            None => {
                return Err(Diagnostic::builder(codes::CONFIG_020, Severity::Error)
                    .why(
                        "LlmKey changed nothing: the request names no operation (status, set or \
                         remove)"
                            .to_owned(),
                    )
                    .build());
            }
        }
        Ok(if self.state.agent_key_set(agent) {
            v1::LlmKeyStatus {
                set: true,
                store: v1::LlmKeyStore::SecretService as i32,
                key_ref: format!("secret-service:humanitl/agent-{agent}"),
                diagnostics: Vec::new(),
            }
        } else {
            v1::LlmKeyStatus::default()
        })
    }

    fn server_key(
        &self,
        server: &str,
        op: Option<v1::llm_key_request::Op>,
    ) -> Result<v1::LlmKeyStatus, Diagnostic> {
        use humanitl_config::secret::KeyRef;
        use humanitl_config::servers;

        let table = self.state.llm_servers();
        let status = |key_ref: Option<KeyRef>, state: &FakeState| match key_ref {
            Some(key_ref) => v1::LlmKeyStatus {
                set: state.server_key(key_ref.name()),
                store: v1::LlmKeyStore::SecretService as i32,
                key_ref: key_ref.to_string(),
                diagnostics: Vec::new(),
            },
            None => v1::LlmKeyStatus::default(),
        };
        match op {
            Some(v1::llm_key_request::Op::Status(_)) => {
                Ok(status(servers::key_ref_of(&table, server)?, &self.state))
            }
            Some(v1::llm_key_request::Op::Set(set)) => {
                humanitl_config::secret::ApiKey::from_pasted(&set.key)?;
                let name = servers::key_name_for(&table, server)?;
                let key_ref = KeyRef::secret_service(&name);
                let edits = servers::set_key_ref(&table, server, key_ref.as_ref())?;
                if let Some(after) = humanitl_config::edit::apply_edits(&table, &edits) {
                    self.state.set_llm_servers(after);
                }
                self.state.set_server_key(&name, true);
                Ok(status(key_ref, &self.state))
            }
            Some(v1::llm_key_request::Op::Remove(_)) => {
                if let Some(key_ref) = servers::key_ref_of(&table, server)? {
                    self.state.set_server_key(key_ref.name(), false);
                }
                let edits = servers::set_key_ref(&table, server, None)?;
                if let Some(after) = humanitl_config::edit::apply_edits(&table, &edits) {
                    self.state.set_llm_servers(after);
                }
                Ok(v1::LlmKeyStatus::default())
            }
            None => Err(Diagnostic::builder(codes::CONFIG_020, Severity::Error)
                .why(
                    "LlmKey changed nothing: the request names no operation (status, set or \
                     remove)"
                        .to_owned(),
                )
                .build()),
        }
    }

    /// Ob die Probe im Fake einen hinterlegten Schlüssel hätte: der des
    /// genannten Servers, sonst der flache (HUM-289).
    fn probe_has_key(&self, endpoint: &str, server: &str) -> Result<bool, Diagnostic> {
        if server.is_empty() {
            return Ok(self.state.llm_key_set());
        }
        let table = self.state.llm_servers();
        let key_ref = humanitl_config::servers::key_ref_of(&table, server).map_err(|_unknown| {
            Diagnostic::builder(codes::CONFIG_021, Severity::Error)
                .why(format!(
                    "the probe sent no key: there is no server named {server}"
                ))
                .build()
        })?;
        // Wie der Dienst: nur an die Herkunft des Eintrags selbst.
        let entry_origin = humanitl_config::servers::list(&table)
            .servers
            .into_iter()
            .find(|entry| entry.name == server)
            .and_then(|entry| entry.endpoint)
            .and_then(|text| url::Url::parse(&text).ok())
            .map(|url| url.origin());
        let same_origin = entry_origin.is_some_and(|origin| {
            url::Url::parse(endpoint).is_ok_and(|probed| probed.origin() == origin)
        });
        Ok(same_origin && key_ref.is_some_and(|key_ref| self.state.server_key(key_ref.name())))
    }

    /// Setzt `llm.endpoint` und `llm.models` der gedachten Konfiguration auf
    /// die des aktiven Servers in `table`, oder nimmt sie heraus.
    fn follow_active(&self, table: &toml::Table) {
        let list = humanitl_config::servers::list(table);
        let active = list
            .active
            .as_deref()
            .and_then(|name| list.servers.iter().find(|entry| entry.name == name));
        match active.and_then(|entry| entry.endpoint.clone()) {
            Some(endpoint) => self.state.set_config("llm.endpoint".to_owned(), endpoint),
            None => self.state.remove_config("llm.endpoint"),
        }
        match active.filter(|entry| !entry.models.is_empty()) {
            Some(entry) => self.state.set_config(
                "llm.models".to_owned(),
                serde_json::Value::from(entry.models.clone()).to_string(),
            ),
            None => self.state.remove_config("llm.models"),
        }
    }

    /// Baut den Fake über einer eingelesenen Sitzung.
    #[must_use]
    pub fn new(session: Session, options: FakeOptions) -> Self {
        let meta = session.meta().unwrap_or_default();
        let state = Arc::new(FakeState::new(meta, options.event_buffer));
        state.set_rules(bundled_rules());
        Self {
            state,
            session: Arc::new(session),
            options,
            body_cap_bytes: humanitl_config::Limits::default().hold_body_cap_bytes,
            decode_cap_bytes: usize::try_from(humanitl_config::Limits::default().preview_cap_bytes)
                .unwrap_or(usize::MAX),
            max_decompress_ratio: humanitl_config::Limits::default().max_decompress_ratio,
            app_requests: crate::app_requests::AppRequests::new(),
            status: crate::status::StatusService::new(),
            onboarding: std::sync::Mutex::new(None),
        }
    }

    /// Der Zustand hinter dem Fake; gedacht für Tests.
    #[must_use]
    pub fn state(&self) -> &Arc<FakeState> {
        &self.state
    }

    /// Die eingelesene Sitzung.
    #[must_use]
    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }

    /// Startet den Abspieler im Hintergrund.
    ///
    /// Der Abspieler läuft losgelöst weiter, auch wenn der Aufrufer das
    /// zurückgegebene Handle fallen lässt; es dient nur dem, der auf das
    /// Ende warten oder abbrechen will.
    // Das Handle ist absichtlich optional (Start-und-vergessen), ein
    // `#[must_use]` würde jeden Aufrufer zu einem `let _` zwingen.
    #[allow(clippy::must_use_candidate)]
    pub fn start(&self) -> tokio::task::JoinHandle<()> {
        self.start_with(Gates::default())
    }

    /// Startet den Abspieler wie [`FakeDaemon::start`], aber mit
    /// Haltepunkten, die der Aufrufer über [`Gates::release`] freigibt.
    #[allow(clippy::must_use_candidate)]
    pub fn start_with(&self, gates: Gates) -> tokio::task::JoinHandle<()> {
        let session = Arc::clone(&self.session);
        let state = Arc::clone(&self.state);
        let options = self.options.player();
        tokio::spawn(async move { player::play(session, state, options, gates).await })
    }
}

/// Die erfundenen Zeilen der Tabelle „Changed files".
///
/// Eigene Funktion, damit `fake_summary` lesbar bleibt: Die Zeilen sind Daten,
/// nicht Verhalten.
fn fake_changes() -> Vec<v1::FileChange> {
    vec![
        v1::FileChange {
            path: "fake/notes.md".to_owned(),
            path_hash: "00000000000000f1".to_owned(),
            mangled: false,
            kind: v1::FileChangeKind::Added as i32,
            size: 118,
            git_metadata: false,
            unprotected_by: String::new(),
            unscanned: v1::ScanSkip::Unspecified as i32,
        },
        v1::FileChange {
            path: ".git/hooks/pre-commit".to_owned(),
            path_hash: "00000000000000f2".to_owned(),
            mangled: false,
            kind: v1::FileChangeKind::Added as i32,
            size: 42,
            git_metadata: false,
            unprotected_by: ".git/hooks".to_owned(),
            unscanned: v1::ScanSkip::Unspecified as i32,
        },
        v1::FileChange {
            path: "fake/dump.bin".to_owned(),
            path_hash: "00000000000000f5".to_owned(),
            mangled: false,
            kind: v1::FileChangeKind::Added as i32,
            size: 9_000_000,
            git_metadata: false,
            unprotected_by: String::new(),
            // Die Zeile, die zeigt, was „nicht durchsucht" heisst: In
            // dieser Datei wurde nichts gefunden, weil in ihr nichts
            // gesucht wurde. Die Oberflaeche muss das anders zeichnen
            // als eine Datei ohne Fund.
            unscanned: v1::ScanSkip::TooLarge as i32,
        },
        v1::FileChange {
            path: ".git/index".to_owned(),
            path_hash: "00000000000000f3".to_owned(),
            mangled: false,
            kind: v1::FileChangeKind::Modified as i32,
            size: 4096,
            git_metadata: true,
            unprotected_by: String::new(),
            unscanned: v1::ScanSkip::Unspecified as i32,
        },
    ]
}

/// Die Regeln, die der Fake von Anfang an kennt.
fn bundled_rules() -> Vec<v1::Rule> {
    vec![
        v1::Rule {
            rule_id: BUNDLED_BLOCK_RULE.to_owned(),
            action: v1::RuleAction::Block as i32,
            matcher: Some(v1::RuleMatcher {
                host: "models.dev".to_owned(),
                ..v1::RuleMatcher::default()
            }),
            expires: Some(never()),
            bundled: true,
            note: "Modellkatalog wird lokal mitgeliefert".to_owned(),
            ..v1::Rule::default()
        },
        v1::Rule {
            rule_id: BUNDLED_PASSTHROUGH_RULE.to_owned(),
            action: v1::RuleAction::Allow as i32,
            matcher: Some(v1::RuleMatcher {
                host: "ip:192.168.1.50".to_owned(),
                ..v1::RuleMatcher::default()
            }),
            expires: Some(never()),
            bundled: true,
            allow_private: true,
            note: "Durchreiche zum Sprachmodell".to_owned(),
            ..v1::Rule::default()
        },
    ]
}

/// Die Gültigkeit „für immer" in ihrer Wire-Form.
fn never() -> v1::RuleExpiry {
    v1::RuleExpiry {
        expiry: Some(v1::rule_expiry::Expiry::Never(())),
    }
}

/// Ein Befund, wenn ein Flow nicht mehr wartet oder gar nicht existiert.
fn not_held(id: FlowId, reason: &str) -> Diagnostic {
    Diagnostic::builder(codes::IPC_003, Severity::Error)
        .why(format!("flow {id} {reason}"))
        .build()
}

#[tonic::async_trait]
impl DaemonApi for FakeDaemon {
    async fn info(&self) -> v1::Info {
        v1::Info {
            daemon_version: env!("CARGO_PKG_VERSION").to_owned(),
            proto_major: PROTO_MAJOR,
            proto_minor: PROTO_MINOR,
            capabilities: vec![
                "fake".to_owned(),
                "proxy.h1".to_owned(),
                "findings.regex".to_owned(),
                "sandbox.run".to_owned(),
                "sandbox.bwrap".to_owned(),
                "intercept.pause".to_owned(),
                crate::status::CAPABILITY.to_owned(),
            ],
            session_id: self.state.session().id.to_string(),
            // Wie der echte Dienst: der Stand der Pause in jedem `GetInfo`
            // (HUM-407).
            intercept: Some(crate::intercept::stamped(
                crate::convert::intercept_status_to_proto(self.state.intercept_status()),
                &self.state.session().id.to_string(),
            )),
        }
    }

    fn sessions(
        &self,
        request: v1::SessionsRequest,
    ) -> Result<BoxStream<v1::SessionsEvent>, Diagnostic> {
        Ok(self.status.answer(
            Arc::new(sessions::FakeStatusSource {
                state: Arc::clone(&self.state),
            }),
            request,
        ))
    }

    fn subscribe(&self, request: v1::SubscribeRequest) -> BoxStream<v1::FlowEvent> {
        let include_passthrough = request.include_passthrough;
        let state = Arc::clone(&self.state);
        let live =
            BroadcastStream::new(self.state.subscribe()).filter_map(move |item| match item {
                Ok(event) if keeps(&state, &event, include_passthrough) => Some(event),
                Ok(_) => None,
                Err(BroadcastStreamRecvError::Lagged(dropped)) => Some(lagged_event(dropped)),
            });
        let backlog = self.backlog(&request);
        // Die Bitten von `humanitl app` nur an den Strom einer App (HUM-539).
        if request.desktop_app {
            let asked = self.app_requests.stream().filter_map(Result::ok);
            return Box::pin(tokio_stream::iter(backlog).chain(live.merge(asked)));
        }
        Box::pin(tokio_stream::iter(backlog).chain(live))
    }

    async fn list_flows(&self, request: v1::ListFlowsRequest) -> Result<v1::FlowPage, Diagnostic> {
        // Ein Schlüssel, den niemand sortieren kann, wird abgelehnt und nicht
        // durch einen anderen ersetzt (`crate::validate::order_by`); vorher sah
        // der Fake nur nach, ob irgendwo `desc` stand.
        let (_, descending) = validate::order_by(&request.order_by)?;
        Ok(self.page(&request, descending))
    }

    async fn get_flow(&self, id: FlowId) -> Result<v1::FlowDetail, Diagnostic> {
        self.state
            .detail(id)
            .ok_or_else(|| not_held(id, "is unknown to the fake background service"))
    }

    fn get_body(&self, body: v1::BodyRef) -> Result<BoxStream<v1::BodyChunk>, Diagnostic> {
        // Ein gekürzter Hash wurde vorher mit Nullen aufgefüllt und konnte
        // damit einen fremden Body treffen. Der echte Dienst lehnt ihn mit
        // `IPC_005` ab, und hier gilt dasselbe.
        let sha256 = validate::body_hash(&body)?;
        let data = self.state.blob(&sha256).unwrap_or_default();
        // Entpacken über dieselbe Funktion wie der echte Dienst: Der Fake soll
        // hier nichts eigenes können und nichts weniger (HUM-119).
        let (data, encoding_left) = crate::body::deliver(
            &body,
            data,
            self.decode_cap_bytes,
            self.max_decompress_ratio,
        );
        Ok(Box::pin(tokio_stream::iter(crate::body::chunks(
            &data,
            &encoding_left,
        ))))
    }

    async fn decide(&self, request: v1::DecideRequest) -> Result<v1::DecideResponse, Diagnostic> {
        // Dieselben Prüfungen in derselben Reihenfolge wie im echten Dienst,
        // und vor jeder Wirkung: eine Anfrage, die nicht ausführbar ist, legt
        // auch keine Regel an (`crate::validate`, CONVENTIONS 4.12).
        let decision = match validate::decide_plan(&request, self.body_cap_bytes)? {
            validate::DecidePlan::Decide(decision) => decision,
            validate::DecidePlan::RefuseEach(diagnostic) => {
                return Ok(v1::DecideResponse {
                    results: request
                        .flow_ids
                        .iter()
                        .map(|text| refused(text, &diagnostic))
                        .collect(),
                    created_rule_id: String::new(),
                    created_rule: None,
                });
            }
        };
        let created = self.remember(request.remember.as_ref())?;
        let mut results = Vec::with_capacity(request.flow_ids.len());
        let mut refusals = Vec::new();
        for text in &request.flow_ids {
            let (result, refusal) =
                self.decide_one(text, &decision, &request.acknowledged_findings);
            results.push(result);
            refusals.push(refusal);
        }
        if results.iter().all(|result| !result.applied) {
            // Nichts entschieden heißt: die Anfrage hat nichts bewirkt. Die
            // Regel, die nur zu dieser Entscheidung gehörte, wird deshalb
            // wieder zurückgenommen, und der Aufruf endet mit dem Befund des
            // ersten Flows — genau wie im echten Dienst.
            if let Some(rule) = created.as_ref() {
                self.forget(&rule.rule_id);
            }
            return Err(refusals.into_iter().flatten().next().unwrap_or_else(|| {
                Diagnostic::builder(codes::IPC_003, Severity::Error)
                    .why("no flow of this request could be decided".to_owned())
                    .build()
            }));
        }
        Ok(v1::DecideResponse {
            results,
            created_rule_id: created
                .as_ref()
                .map(|rule| rule.rule_id.clone())
                .unwrap_or_default(),
            created_rule: created,
        })
    }

    async fn rules(&self, request: v1::RulesRequest) -> Result<v1::RulesResponse, Diagnostic> {
        // Ohne Operation ist es keine Anfrage, auch nicht im Fake: der echte
        // Dienst antwortet `IPC_005`, nicht mit der Liste.
        validate::rules_op(&request)?;
        self.apply_rules_op(request)
    }

    fn sandbox(&self, request: v1::SandboxRequest) -> BoxStream<v1::SandboxEvent> {
        Box::pin(tokio_stream::iter(self.sandbox_events(&request)))
    }

    fn terminal(&self, input: BoxStream<v1::TerminalInput>) -> BoxStream<v1::TerminalOutput> {
        let (tx, rx) = mpsc::unbounded_channel();
        // Gezählt wie im echten Dienst, solange der Strom steht (#13).
        let state = Arc::clone(&self.state);
        state.count_terminal_client(true);
        tokio::spawn(async move {
            echo_terminal(input, tx).await;
            state.count_terminal_client(false);
        });
        Box::pin(UnboundedReceiverStream::new(rx))
    }

    /// Dieser Fake hat kein Audit-Log und sagt das (`IPC_006`).
    ///
    /// Bis HUM-051 antwortete er mit `ok: true` und lauter Nullen. Die
    /// Oberfläche las daraus „Verifiziert · 0 Records" und nach einem Export
    /// „Exportiert · 0 Records · Pfad", obwohl nichts geprüft und nichts
    /// geschrieben war. Eine Kette, die es nicht gibt, ist weder heil noch
    /// leer; sie fehlt (`backlog/CONVENTIONS.md` 4.13).
    async fn audit(&self, request: v1::AuditRequest) -> Result<v1::AuditResponse, Diagnostic> {
        let operation = match request.op {
            Some(v1::audit_request::Op::Verify(())) => "verify",
            Some(v1::audit_request::Op::Export(_)) => "export",
            Some(v1::audit_request::Op::Head(())) => "head",
            Some(v1::audit_request::Op::Query(_)) => "query",
            None => "no operation",
        };
        Err(Diagnostic::builder(codes::IPC_006, Severity::Error)
            .why(format!(
                "the fake background service keeps no audit log, so Audit({operation}) has nothing to \
                 check, list or write"
            ))
            .build())
    }

    async fn get_config(
        &self,
        request: v1::GetConfigRequest,
    ) -> Result<v1::ConfigSnapshot, Diagnostic> {
        let mut snapshot =
            Self::config_snapshot(self.state.config_overrides(), request.include_schema)?;
        // Derselbe Katalog wie im Dienst (HUM-534), ohne Sperre und ohne
        // `sandbox.mode`: Der Fake nennt `sandbox.disposable` nicht.
        if request.include_catalog {
            snapshot.catalog = Some(crate::config_rpc::catalog_for(
                &snapshot,
                &request.language,
                &crate::config_rpc::CatalogScope::default(),
            ));
        }
        Ok(snapshot)
    }

    /// `SetConfig` mit derselben Tür wie der Daemon (HUM-151, HUM-069): Was
    /// [`crate::config_rpc::accepted`] und [`crate::config_rpc::form_value`]
    /// ablehnen, lehnt auch der Fake ab. Er schreibt keine Datei, sondern hält
    /// den Wert im Speicher; eine Oberfläche, die gegen ihn übt, sieht dieselben
    /// Antworten wie gegen den echten Dienst.
    async fn set_config(
        &self,
        request: v1::SetConfigRequest,
    ) -> Result<v1::ConfigSnapshot, Diagnostic> {
        // Dieselbe Prüfung wie der Dienst (HUM-289): Ein Wert für die Ansicht
        // eines Servers geht nicht in die eines anderen.
        let expected = request.expected_server.trim();
        if expected.is_empty()
            && humanitl_config::servers::is_server_setting(&request.key)
            && humanitl_config::servers::has_servers(&self.state.llm_servers())
        {
            return Err(Diagnostic::builder(codes::CONFIG_021, Severity::Error)
                .why(format!(
                    "{} was not written: saved model servers exist, and the request names none",
                    request.key
                ))
                .build());
        }
        if !expected.is_empty() {
            let active = humanitl_config::servers::active_name(&self.state.llm_servers())
                .unwrap_or_default();
            if active != expected {
                return Err(Diagnostic::builder(codes::CONFIG_021, Severity::Error)
                    .why(format!(
                        "{} was not written: it was entered for the server {expected}, and the \
                         active server is {} now",
                        request.key,
                        if active.is_empty() {
                            "none"
                        } else {
                            active.as_str()
                        }
                    ))
                    .build());
            }
        }
        let mut overrides = self.state.config_overrides();
        let stored = if request
            .key
            .starts_with(crate::config_rpc::SANDBOX_ENV_PREFIX)
        {
            crate::config_rpc::accepted(&request.key, &request.value)?;
            Some(request.value.clone())
        } else {
            let (_field, value) = crate::config_rpc::form_value(&request.key, &request.value)?;
            match value {
                serde_json::Value::Null => None,
                serde_json::Value::String(text) => Some(text),
                other => Some(other.to_string()),
            }
        };
        match &stored {
            Some(value) => overrides.insert(request.key.clone(), value.clone()),
            None => overrides.remove(&request.key),
        };
        let snapshot = Self::config_snapshot(overrides, false)?;
        let key = request.key.clone();
        match stored {
            Some(value) => self.state.set_config(request.key, value),
            None => self.state.remove_config(&request.key),
        }
        // Wie der Dienst (HUM-534): Jeder Abonnent erfährt die Änderung.
        self.state
            .emit(crate::config_events::event(v1::flow_event::ConfigChanged {
                keys: vec![key],
                project_id: String::new(),
            }));
        Ok(snapshot)
    }

    /// Der Zugangsschlüssel im Fake: nur die Aussage „gesetzt", nie der
    /// Schlüssel (HUM-140). Was der echte Dienst an einem Schlüssel ablehnt,
    /// lehnt auch der Fake ab ([`humanitl_config::secret::ApiKey::from_pasted`]).
    async fn llm_key(&self, request: v1::LlmKeyRequest) -> Result<v1::LlmKeyStatus, Diagnostic> {
        if !request.agent.trim().is_empty() {
            return self.agent_key(request.agent.trim(), request.op);
        }
        if let Some(server) = self.key_target(request.server.trim())? {
            // Wie der Dienst: Mit gespeicherten Servern setzt und entfernt
            // `LlmKey` nur mit Namen (HUM-289).
            if request.server.trim().is_empty()
                && !matches!(request.op, Some(v1::llm_key_request::Op::Status(_)))
            {
                return Err(Diagnostic::builder(codes::CONFIG_021, Severity::Error)
                    .why(
                        "LlmKey changed nothing: saved model servers exist, and the request \
                         names none"
                            .to_owned(),
                    )
                    .build());
            }
            return self.server_key(&server, request.op);
        }
        match request.op {
            Some(v1::llm_key_request::Op::Status(_)) => {}
            Some(v1::llm_key_request::Op::Set(set)) => {
                humanitl_config::secret::ApiKey::from_pasted(&set.key)?;
                self.state.set_llm_key(true);
            }
            Some(v1::llm_key_request::Op::Remove(_)) => self.state.set_llm_key(false),
            None => {
                return Err(Diagnostic::builder(codes::CONFIG_020, Severity::Error)
                    .why(
                        "LlmKey changed nothing: the request names no operation (status, set or \
                         remove)"
                            .to_owned(),
                    )
                    .build());
            }
        }
        Ok(if self.state.llm_key_set() {
            v1::LlmKeyStatus {
                set: true,
                store: v1::LlmKeyStore::SecretService as i32,
                key_ref: "secret-service:humanitl/llm".to_owned(),
                diagnostics: Vec::new(),
            }
        } else {
            v1::LlmKeyStatus::default()
        })
    }

    /// Die gespeicherten Modellserver über der Tabelle im Speicher, mit
    /// denselben Rechnungen wie der echte Dienst (HUM-289).
    async fn llm_servers(
        &self,
        request: v1::LlmServersRequest,
    ) -> Result<v1::LlmServerList, Diagnostic> {
        let table = self.state.llm_servers();
        let planned = crate::llm_servers::plan(&table, &request)?;
        let after =
            humanitl_config::edit::apply_edits(&table, &planned.edits).ok_or_else(|| {
                Diagnostic::builder(codes::CONFIG_015, Severity::Error)
                    .why("the model servers of the fake were not changed".to_owned())
                    .build()
            })?;
        if let Some(key_ref) = planned.delete_key {
            self.state.set_server_key(key_ref.name(), false);
        }
        self.state.set_llm_servers(after.clone());
        // `GetConfig` zeigt danach die Ansicht des aktiven Servers, wie der
        // Dienst sie in `config.toml` schreibt.
        self.follow_active(&after);
        // Der Fake hat kein Profilverzeichnis; kein Profil wählt einen
        // seiner Server (HUM-400), und eine Zuordnung oder Bestätigung
        // (HUM-405) prüft nur den Namen und schreibt nichts.
        Ok(crate::llm_servers::listing(
            &humanitl_config::servers::list(&after),
            &std::collections::BTreeMap::new(),
            &crate::llm_servers::Users::default(),
            Vec::new(),
        ))
    }

    /// Die Pause des Abfangens über dem Stand des Fakes (HUM-407); jeder
    /// Wechsel geht wie im echten Dienst als `FlowEvent.intercept` in den
    /// Strom.
    async fn intercept(
        &self,
        request: v1::InterceptRequest,
    ) -> Result<v1::InterceptStatus, Diagnostic> {
        let status = match crate::intercept::operation(&request)? {
            crate::intercept::Operation::Status => self.state.intercept_status(),
            crate::intercept::Operation::Change(change) => self.state.set_intercept(change),
        };
        Ok(crate::intercept::stamped(
            crate::convert::intercept_status_to_proto(status),
            &self.state.session().id.to_string(),
        ))
    }

    /// Alle Zeilen des Doctors, keine davon gemessen (HUM-075).
    ///
    /// Der Fake hat keine Maschine, die er lesen könnte. Bis zum 2026-09-05
    /// meldete er dafür fünf grüne Zeilen — genau die Lüge, gegen die der
    /// echte Doctor gebaut ist: `ok`, weil niemand nachgesehen hat. Jetzt
    /// trägt jede Zeile `WARN` und den Befund `DOCTOR_012`, mit demselben Text
    /// wie überall im Fake. Eine Oberfläche, die gegen ihn übt, sieht damit
    /// den Zustand, den sie auch auf einem Rechner ohne Messung sehen würde.
    ///
    /// Die Kennungen sind [`humanitl_sandbox::doctor::CheckId::ALL`] und
    /// nicht eine eigene Liste: Sonst zeigte der Fake Zeilen, die es beim
    /// Daemon nicht gibt, oder ließe welche aus.
    async fn doctor(&self) -> v1::DoctorReport {
        use humanitl_sandbox::doctor::{CheckId, CheckOutcome};

        let mut report = v1::DoctorReport {
            checks: CheckId::ALL
                .into_iter()
                .map(|id| {
                    crate::convert::doctor_check_to_proto(&CheckOutcome::unmeasured(
                        id,
                        NOTHING_MEASURED,
                        &["humanitl", "doctor"],
                    ))
                })
                .collect(),
            // Der Fake hat keine Backends, die er fragen könnte (HUM-436).
            backends: Vec::new(),
        };
        // Die Zeile des Wegs hinaus, wie im echten Daemon (HUM-511): Der
        // Fake geht direkt.
        crate::egress::insert_doctor_line(&mut report, &humanitl_config::EgressConfig::default());
        // Der gespielte Agent bleibt im eigenen Netz (HUM-516).
        crate::cloud::insert_doctor_line(&mut report, &humanitl_config::Config::default(), None);
        // Der Fake hat keine Regel-Datei (HUM-561); die Zeile sagt das.
        crate::rules_doctor::insert_doctor_line(&mut report, std::path::Path::new(""));
        // Der Fake hat kein Sandbox-Profil, in dem er die Programme für eine
        // Installation in Isolation suchen könnte (GitHub #188); die Zeile
        // sagt, dass nichts gemessen ist.
        crate::agent_install::insert_doctor_line(
            &mut report,
            None,
            &crate::doctor_agents::DoctorAgents::default(),
        );
        report
    }

    /// Meldet den Endpunkt der Sitzungsdatei, sonst nichts Gemessenes.
    ///
    /// Host und Port kommen aus der Kopfzeile der Datei. Die Modelle hat
    /// niemand abgefragt, darum tragen sie den Vermerk aus
    /// `NOTHING_MEASURED`; die Latenz ist 0, denn eine Zahl sähe in einem
    /// Screenshot wie eine Messung aus.
    fn discover_llm(&self, _request: v1::DiscoverRequest) -> BoxStream<v1::DiscoverResult> {
        let endpoint = self.state.session().llm_endpoint;
        let (host, port) = split_endpoint(&endpoint);
        Box::pin(tokio_stream::iter(vec![v1::DiscoverResult {
            host,
            port,
            product: v1::LlmProduct::Ollama as i32,
            models: ["qwen2.5-coder:14b", "llama3.1:8b"]
                .into_iter()
                .map(|model| format!("{NOTHING_MEASURED}: {model}"))
                .collect(),
            latency_ms: 0,
            auth_required: false,
        }]))
    }

    /// Antwortet, ohne den Endpunkt zu fragen — der Fake fasst kein Netz an.
    ///
    /// Die Modellnamen tragen deshalb den Vermerk `NOTHING_MEASURED`, und
    /// die Latenz bleibt 0: Eine Zahl sähe in einem Screenshot wie eine
    /// Messung aus, und der Fake misst nichts. Was er liefert, ist die Form
    /// der Antwort, damit die Oberfläche sie zeichnen kann.
    async fn probe_llm(
        &self,
        request: v1::ProbeLlmRequest,
    ) -> Result<v1::ProbeLlmResponse, Diagnostic> {
        // Was der echte Dienst nicht lesen kann, beantwortet auch der Fake
        // nicht mit einer erfundenen Modellliste: `LLM_007`, wie dort. Ein
        // leerer Endpunkt ist keine URL und wird nicht durch den der Sitzung
        // ersetzt — sonst übte die Oberfläche gegen einen Fehlerfall, den sie
        // nie zu sehen bekommt.
        let endpoint = validate::llm_endpoint(&request.endpoint)?.to_string();
        // Ob der Endpunkt privat ist, wird am Namen entschieden und nicht
        // geraten: Ein `api.openai.com` als privat auszuweisen wäre eine
        // Behauptung über die Welt, und der Fake misst nichts
        // (`backlog/CONVENTIONS.md` 4.13). Ohne Auflösung bleibt der Name als
        // Beleg, und alles andere zählt als nicht privat — die vorsichtige
        // Seite, denn nur dann warnt die Oberfläche mit `LLM_006`.
        let endpoint_is_private = looks_private(&endpoint);
        let stored_key = self.probe_has_key(&endpoint, request.server.trim())?;
        let mut diagnostics = Vec::new();
        if !endpoint_is_private && !endpoint.is_empty() {
            diagnostics.push(diagnostic_to_proto(
                &Diagnostic::builder(codes::LLM_006, Severity::Info)
                    .why(format!(
                        "{endpoint} is not on a private network. Traffic to this address \
                         bypasses the queue, so only put a machine you control here."
                    ))
                    .build(),
            ));
        }
        Ok(v1::ProbeLlmResponse {
            models: ["qwen2.5-coder:14b", "llama3.1:8b"]
                .into_iter()
                .map(|model| format!("{NOTHING_MEASURED}: {model}"))
                .collect(),
            flavor: v1::LlmProduct::Ollama as i32,
            diagnostic: diagnostics.first().cloned(),
            latency_ms: 0,
            diagnostics,
            endpoint_is_private,
            // Der Fake schickt nichts; er sagt nur, was der Daemon täte.
            key_sent: !request.api_key.is_empty() || (request.use_stored_key && stored_key),
            // Der Fake antwortet immer mit einer Modellliste.
            answer: String::new(),
        })
    }

    /// Die Zusammenfassung des simulierten Laufs.
    ///
    /// Dieselbe Reihenfolge wie beim echten Dienst: erst die Kennung lesen
    /// (`IPC_005`), dann nachsehen, ob es zu ihr etwas gibt (`SANDBOX_027`).
    /// Der Fake fuehrt genau einen Lauf; jede andere Kennung ist eine, zu der
    /// er nichts hat, und eine erfundene Antwort darauf brachte der Oberflaeche
    /// bei, dass es immer eine gibt.
    async fn get_session_summary(
        &self,
        request: v1::SessionSummaryRef,
    ) -> Result<v1::SessionSummary, Diagnostic> {
        let wanted = validate::sandbox_id(&request.sandbox_id)?;
        let (sandbox_id, _) = self.state.sandbox();
        if wanted != sandbox_id {
            return Err(crate::server::unknown_summary(wanted));
        }
        Ok(self.fake_summary())
    }

    /// Die Backends dieses Systems (HUM-432), ohne das System zu fragen: Der
    /// Fake spielt ein System, auf dem alles installiert ist. Das Backend
    /// des Systems ist gewählt und verfügbar; die Container-Engine ist, wie
    /// im echten Daemon seit HUM-448, in ihrer gemeinsamen Stufe verfügbar,
    /// das VM-Backend der Kernel-Stufe seit HUM-449 ebenso. Untergrenze,
    /// Zulassung und Laufzeiten kommen aus derselben Liste wie im echten Daemon
    /// ([`humanitl_sandbox::list_backends_with`]), damit der Fake keine
    /// Codes erfindet. Ein Plan ändert hier nichts: Der Fake kennt keine
    /// Projekt-Profile (HUM-440).
    async fn sandbox_backends(
        &self,
        _request: v1::SandboxBackendsRequest,
    ) -> Result<v1::SandboxBackendList, Diagnostic> {
        Ok(fake_backend_list())
    }

    /// Der Entscheidungs-Proxy (HUM-511): Der Fake hat keinen und keinen
    /// Schlüsselbund. `status` nennt den direkten Weg, `check` antwortet
    /// wie ein Daemon ohne `egress.proxy` mit `PROXY_017`, und Zugangsdaten
    /// legt er nicht ab (`IPC_006`).
    async fn egress(&self, request: v1::EgressRequest) -> Result<v1::EgressStatus, Diagnostic> {
        let direct = crate::egress::route(&humanitl_config::EgressConfig::default());
        let status = v1::EgressStatus {
            configured: Some(direct.clone()),
            active: Some(direct),
            ..v1::EgressStatus::default()
        };
        match request.op {
            Some(v1::egress_request::Op::Status(_)) => Ok(status),
            Some(v1::egress_request::Op::CheckConnection(_)) => {
                Err(crate::egress::nothing_to_check())
            }
            Some(v1::egress_request::Op::SetAuth(_) | v1::egress_request::Op::RemoveAuth(_)) => {
                Err(Diagnostic::builder(codes::IPC_006, Severity::Error)
                    .why(
                        "the fake background service has no keyring for proxy credentials"
                            .to_owned(),
                    )
                    .build())
            }
            None => Err(crate::egress::no_operation()),
        }
    }

    /// Das Projektregister (HUM-532): Der Fake kennt genau das Projekt
    /// seiner Sitzung (`projects::answer`); speichern kann er nichts.
    async fn projects(
        &self,
        request: v1::ProjectsRequest,
    ) -> Result<v1::ProjectsResponse, Diagnostic> {
        if let Some(v1::projects_request::Op::OpenInApp(asked)) = &request.op {
            return self.app_requests.open_in_app(asked);
        }
        projects::answer(&self.state, request)
    }

    /// Das Agent-Depot (HUM-518): Der Fake hat keines und keine Sperre;
    /// `status` nennt jeden bekannten Agenten mit der Quelle `host`, Quelle
    /// setzen und Entfernen gehen an keine Datei (`IPC_006`).
    async fn agents(&self, request: v1::AgentsRequest) -> Result<v1::AgentsStatus, Diagnostic> {
        match request.op {
            // No run goes here, so a cancel changes nothing (GitHub #236).
            Some(v1::agents_request::Op::Status(_) | v1::agents_request::Op::Cancel(_)) => {
                Ok(fake_agents_status(&fake_paths()))
            }
            Some(_) => Err(Diagnostic::builder(codes::IPC_006, Severity::Error)
                .why(
                    "the fake background service has no agents installed in isolation to change"
                        .to_owned(),
                )
                .build()),
            None => Err(Diagnostic::builder(codes::CONFIG_003, Severity::Error)
                .why("the request names no operation".to_owned())
                .build()),
        }
    }

    /// Der erste Lauf (GitHub #231), wie im echten Daemon
    /// ([`crate::onboarding`]): an der Liste der Backends des Fakes, an den
    /// Agenten ohne Depot und ohne Programm auf dem Rechner, mit der
    /// Vorgabe als Untergrenze. `finish` lehnt eine Stufe, die nicht
    /// startet, mit demselben Befund ab und hält den Vermerk im Speicher;
    /// eine Einstellung schreibt der Fake nicht. Er misst nichts, also
    /// antwortet die leichte Form (`Status.light`, GitHub #237) wie die
    /// volle.
    async fn onboarding(
        &self,
        request: v1::OnboardingRequest,
    ) -> Result<v1::OnboardingStatus, Diagnostic> {
        let paths = fake_paths();
        let config = humanitl_config::Config::default();
        let backends = fake_backend_list();
        let agents = fake_agents_status(&paths);
        let registry = humanitl_sandbox::AdapterRegistry::builtin();
        let locks = humanitl_config::PolicyLocks::none();
        let context = crate::onboarding::Context {
            registry: &registry,
            paths: &paths,
            config: &config,
            backends: &backends,
            agents: &agents,
            locks: &locks,
            no_isolated_installs: cfg!(target_os = "macos"),
        };
        let mut record = self
            .onboarding
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let level = match request.op {
            Some(v1::onboarding_request::Op::Status(asked)) => {
                crate::onboarding::level_of(asked.level)
            }
            Some(v1::onboarding_request::Op::Finish(finish)) => {
                let level = crate::onboarding::level_of(finish.level).ok_or_else(|| {
                    Diagnostic::builder(codes::CONFIG_003, Severity::Error)
                        .why(
                            "`finish` names no isolation level; it takes policy, namespaces or kernel"
                                .to_owned(),
                        )
                        .build()
                })?;
                // Der Fake schreibt keine Einstellung; er vermerkt die Stufe,
                // die der echte Dienst vermerkte.
                let planned = crate::onboarding::plan(
                    &backends,
                    config.sandbox.min_isolation,
                    &locks,
                    level,
                )?;
                *record = Some(crate::onboarding::Finished {
                    at: jiff::Timestamp::now().to_string(),
                    level: planned.level,
                });
                None
            }
            Some(v1::onboarding_request::Op::Reset(_)) => {
                *record = None;
                None
            }
            None => {
                return Err(Diagnostic::builder(codes::CONFIG_003, Severity::Error)
                    .why("the request names no operation".to_owned())
                    .build());
            }
        };
        Ok(crate::onboarding::status_with(
            &context,
            level,
            record.clone(),
        ))
    }
}

impl FakeDaemon {
    /// Die Ereignisse, die ein Abonnent vor dem Strom nachgeliefert bekommt.
    ///
    /// `since_flow_id` heißt: „ich kenne alles bis hierher". Der Fake liefert
    /// darum für jeden jüngeren Flow ein `Received`; den Rest holt sich der
    /// Client über `ListFlows`.
    fn backlog(&self, request: &v1::SubscribeRequest) -> Vec<v1::FlowEvent> {
        if request.since_flow_id.is_empty() {
            return Vec::new();
        }
        let Ok(since) = FlowId::parse(&request.since_flow_id) else {
            return Vec::new();
        };
        self.state
            .summaries()
            .into_iter()
            .filter(|summary| {
                FlowId::parse(&summary.flow_id).is_ok_and(|id| id > since)
                    && (request.include_passthrough || !summary.passthrough)
            })
            .map(|summary| v1::FlowEvent {
                at: summary.received_at,
                event: Some(v1::flow_event::Event::Received(v1::flow_event::Received {
                    summary: Some(summary),
                    domain: None,
                })),
            })
            .collect()
    }

    /// Eine Seite der Flow-Historie.
    fn page(&self, request: &v1::ListFlowsRequest, descending: bool) -> v1::FlowPage {
        let since = FlowId::parse(&request.since_flow_id).ok();
        let cursor = FlowId::parse(&request.cursor).ok();
        // Der Cursor zeigt auf das letzte gelieferte Element; die nächste Seite liegt
        // in Sortierrichtung dahinter, also bei absteigender Reihenfolge davor.
        let mut flows: Vec<v1::FlowSummary> = self
            .state
            .summaries()
            .into_iter()
            .filter(|summary| request.include_passthrough || !summary.passthrough)
            .filter(|summary| matches_filter(summary, &request.filter))
            .filter(|summary| after(summary, since))
            .filter(|summary| {
                if descending {
                    before(summary, cursor)
                } else {
                    after(summary, cursor)
                }
            })
            .collect();
        if descending {
            flows.reverse();
        }

        let total = u64::try_from(flows.len()).unwrap_or(u64::MAX);
        let limit = match request.limit {
            0 => 200,
            other => usize::try_from(other.min(1000)).unwrap_or(200),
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
            // Der Fake haelt alles im Speicher und zaehlt genau.
            capped: false,
        }
    }

    /// Legt die Regel aus `remember` an, falls eine mitkam.
    ///
    /// Die Regel läuft durch [`convert::rule_from_proto`] und wieder zurück,
    /// wie im echten Dienst. Das ist keine Formsache: Der Konverter erzwingt
    /// `bundled = false` und `passthrough_llm = false`. Der Fake legte die
    /// Nachricht vorher unverändert ab, und ein Client konnte sich damit eine
    /// mitgelieferte, unlöschbare Regel und eine Durchreichregel zum
    /// Sprachmodell bauen — beides verbietet `rules.proto`.
    ///
    /// # Errors
    ///
    /// [`Diagnostic`] mit `IPC_005`, wenn die Regel nicht lesbar ist.
    fn remember(&self, rule: Option<&v1::Rule>) -> Result<Option<v1::Rule>, Diagnostic> {
        let Some(wire) = rule else {
            return Ok(None);
        };
        let mut wire = wire.clone();
        if wire.rule_id.is_empty() {
            wire.rule_id = RuleId::new().to_string();
        }
        let stored = convert::rule_to_proto(&self.read_rule(&wire)?);
        self.state.with_rules(|rules| rules.push(stored.clone()));
        self.state.emit_rules_changed(SystemTime::now());
        Ok(Some(stored))
    }

    /// Nimmt eine gerade angelegte Regel wieder zurück.
    fn forget(&self, rule_id: &str) {
        self.state
            .with_rules(|rules| rules.retain(|rule| rule.rule_id != rule_id));
        self.state.emit_rules_changed(SystemTime::now());
    }

    /// Entscheidet genau einen Flow.
    ///
    /// Der Befund kommt zusätzlich zum Ergebnis zurück, weil `Decide` ihn
    /// braucht, falls die Anfrage als Ganzes nichts bewirkt hat.
    fn decide_one(
        &self,
        text: &str,
        decision: &Decision,
        acknowledged: &[u32],
    ) -> (v1::DecideResult, Option<Diagnostic>) {
        let id = match validate::flow_id(text) {
            Ok(id) => id,
            Err(diagnostic) => return (refused(text, &diagnostic), Some(diagnostic)),
        };
        if !self.state.is_held(id) {
            let reason = if self.state.knows(id) {
                "is no longer held"
            } else {
                "is unknown to the fake background service"
            };
            let diagnostic = not_held(id, reason);
            return (refused(text, &diagnostic), Some(diagnostic));
        }

        // Ein Index, der keinen Fund trifft, ist ein Fehler der Anfrage und
        // entscheidet nichts, wie im echten Daemon (`IPC_004`, HUM-160).
        if let Err((index, findings)) = self.state.set_acknowledged(id, acknowledged) {
            let diagnostic = Diagnostic::builder(codes::IPC_004, Severity::Error)
                .why(format!(
                    "flow {id} has {findings} finding(s), so there is no finding {index} to \
                     acknowledge"
                ))
                .build();
            return (refused(text, &diagnostic), Some(diagnostic));
        }

        let at = SystemTime::now();
        // Der Body einer bearbeiteten Anfrage wird abgelegt, damit `GetBody`
        // ihn liefert; alles andere hat [`crate::validate`] schon gelesen.
        if let Decision::AllowEdited { request } = decision {
            self.state.set_edited(id, (**request).clone());
        }
        let allow = decision.is_allow();
        if self
            .state
            .advance(
                id,
                humanitl_core::TransitionInput::Decide {
                    decision: decision.clone(),
                    source: DecisionSource::User,
                },
                at,
            )
            .is_err()
        {
            let diagnostic = not_held(id, "cannot be decided in its current state");
            return (refused(text, &diagnostic), Some(diagnostic));
        }
        if allow {
            self.state.complete_allowed(id, at);
        } else {
            self.state.complete_refused(id, at);
        }
        (
            v1::DecideResult {
                flow_id: text.to_owned(),
                applied: true,
                diagnostic: None,
            },
            None,
        )
    }

    /// Führt eine Regel-Operation aus.
    ///
    /// # Errors
    ///
    /// [`Diagnostic`], wenn die Operation eine Regel oder eine Probe trägt, die
    /// sich nicht lesen lässt — mit denselben Codes wie im echten Dienst.
    fn apply_rules_op(&self, request: v1::RulesRequest) -> Result<v1::RulesResponse, Diagnostic> {
        let mut dry_run_matches = Vec::new();
        let mut test = None;
        match request.op {
            None | Some(v1::rules_request::Op::List(())) => {}
            // `add` und `update` gehen durch denselben Leser wie `remember`.
            // Ohne ihn legte der Fake die Nachricht der Leitung wörtlich ab,
            // und ein Client konnte sich hier eine mitgelieferte (unlöschbare)
            // Regel oder die Durchreiche zum Sprachmodell selbst geben —
            // dieselbe Lücke wie in `remember`, nur eine Tür weiter.
            Some(v1::rules_request::Op::Add(mut wire)) => {
                if wire.rule_id.is_empty() {
                    wire.rule_id = RuleId::new().to_string();
                }
                let rule = convert::rule_to_proto(&self.read_rule(&wire)?);
                self.state.with_rules(|rules| rules.push(rule));
                self.state.emit_rules_changed(SystemTime::now());
            }
            Some(v1::rules_request::Op::Update(wire)) => {
                let rule = convert::rule_to_proto(&self.read_rule(&wire)?);
                self.state.with_rules(|rules| {
                    if let Some(slot) = rules.iter_mut().find(|old| old.rule_id == rule.rule_id) {
                        *slot = rule;
                    }
                });
                self.state.emit_rules_changed(SystemTime::now());
            }
            // Eine mitgelieferte Regel ist unlöschbar. Der Fake behielt sie
            // stillschweigend und antwortete `Ok`; der echte Dienst sagt
            // `RULES_010` und schlägt eine eigene Regel davor vor. Der Befund
            // kommt aus derselben Funktion wie dort, damit es ihn nur einmal
            // gibt.
            Some(v1::rules_request::Op::Remove(id)) => {
                if let Some(bundled) = self
                    .state
                    .rules()
                    .iter()
                    .find(|rule| rule.rule_id == id && rule.bundled)
                {
                    return Err(humanitl_proxy::rules_store::immutable_bundled(
                        &self.read_rule(bundled)?,
                        "removed",
                    ));
                }
                self.state
                    .with_rules(|rules| rules.retain(|rule| rule.rule_id != id));
                self.state.emit_rules_changed(SystemTime::now());
            }
            Some(v1::rules_request::Op::Reorder(order)) => {
                self.state
                    .with_rules(|rules| reorder(rules, &order.rule_ids_in_order));
                self.state.emit_rules_changed(SystemTime::now());
            }
            Some(v1::rules_request::Op::MakePermanent(id)) => {
                self.state.with_rules(|rules| {
                    if let Some(rule) = rules.iter_mut().find(|rule| rule.rule_id == id) {
                        rule.expires = Some(never());
                    }
                });
                self.state.emit_rules_changed(SystemTime::now());
            }
            Some(v1::rules_request::Op::DryRun(dry_run)) => {
                // Ein Probelauf ohne lesbare Regel ist keiner. Der Fake lieferte
                // still eine leere Trefferliste, und die sieht aus wie „diese
                // Regel trifft nichts".
                let rule = self.read_rule(validate::dry_run_rule(&dry_run)?)?;
                dry_run_matches = self.dry_run(&convert::rule_to_proto(&rule), dry_run.limit);
            }
            Some(v1::rules_request::Op::Test(probe)) => {
                test = Some(self.test(&probe)?);
            }
            // Der Fake hat keine Datei: neu zu laden heißt hier, den Stand zu
            // melden, den er ohnehin hat. Ein `UNIMPLEMENTED` wäre falsch,
            // weil die Oberfläche gegen den Fake übt, was der Daemon kann.
            Some(v1::rules_request::Op::Reload(())) => {
                self.state.emit_rules_changed(SystemTime::now());
            }
            // Der Fake meldet dieselben Codes wie der echte Daemon
            // (`backlog/CONVENTIONS.md` 4.12): abschalten geht nur bei
            // mitgelieferten Regeln, alles andere bleibt unverändert.
            Some(v1::rules_request::Op::SetDisabled(request)) => {
                self.state.with_rules(|rules| {
                    if let Some(rule) = rules
                        .iter_mut()
                        .find(|rule| rule.rule_id == request.rule_id && rule.bundled)
                    {
                        rule.disabled = request.disabled;
                    }
                });
                self.state.emit_rules_changed(SystemTime::now());
            }
        }
        Ok(v1::RulesResponse {
            rules: self.state.rules(),
            dry_run_scanned: u32::try_from(self.state.summaries().len()).unwrap_or(u32::MAX),
            dry_run_matches,
            diagnostic: None,
            diagnostics: Vec::new(),
            test,
        })
    }

    /// Liest eine Regel von der Leitung, mit denselben Codes wie der echte
    /// Dienst (`RULES_003` für ein Host-Muster, sonst `IPC_005`).
    fn read_rule(&self, wire: &v1::Rule) -> Result<humanitl_core::rule::Rule, Diagnostic> {
        validate::rule(wire, self.state.session().id)
    }

    /// Fragt den Regelsatz des Fakes, was er zu einer Anfrage sagt.
    ///
    /// Ausgewertet wird mit derselben Engine wie im Daemon: Die Oberfläche soll
    /// gegen den Fake nichts üben, was der echte Daemon anders beantwortet
    /// (`backlog/CONVENTIONS.md` 4.11). Eine Regel im Satz, die sich nicht
    /// lesen lässt, wird übergangen; ohne Treffer gilt `ask` — nie `allow`.
    ///
    /// # Errors
    ///
    /// [`Diagnostic`] mit `IPC_005`, wenn Methode oder URL der Probe nicht
    /// lesbar sind. Vorher kam `Ok` mit leerem Ergebnis heraus, und das sieht
    /// für den Menschen aus wie „keine Regel trifft".
    fn test(&self, probe: &v1::rules_request::Test) -> Result<v1::RuleTest, Diagnostic> {
        let session = self.state.session().id;
        let (method, scheme, authority, path) = validate::rule_probe(probe)?;
        let rules = self.state.rules();
        let set = humanitl_rules::RuleSet::from_rules(
            rules
                .iter()
                .filter_map(|rule| convert::rule_from_proto(rule, session).ok()),
        );
        let mut key = humanitl_rules::RequestKey::new(
            &authority.host,
            &method,
            &path,
            scheme,
            authority.port,
        );
        if v1::Upgrade::try_from(probe.upgrade) == Ok(v1::Upgrade::Websocket) {
            key = key.with_upgrade(humanitl_core::Upgrade::WebSocket);
        }
        let verdict = set.evaluate(&key, jiff::Timestamp::now(), session);
        let matching = verdict
            .rule()
            .and_then(|id| rules.iter().find(|rule| rule.rule_id == id.to_string()));
        Ok(v1::RuleTest {
            action: convert::action_to_proto(verdict.action()) as i32,
            matched: matches!(verdict, humanitl_rules::Verdict::Matched { .. }),
            rule_id: verdict.rule().map(|id| id.to_string()).unwrap_or_default(),
            position: matching.map_or(0, |rule| rule.position),
        })
    }

    /// Probelauf einer Regel gegen die bekannten Flows.
    ///
    /// Der Fake vergleicht nur den Host, und zwar wörtlich oder als Suffix
    /// eines `**`-Musters. Die richtige Auswertung steht in `humanitl-rules`;
    /// hier geht es darum, dass die Oberfläche eine Liste zum Anzeigen hat.
    fn dry_run(&self, rule: &v1::Rule, limit: u32) -> Vec<v1::FlowSummary> {
        let Some(pattern) = rule.matcher.as_ref() else {
            return Vec::new();
        };
        let limit = match limit {
            0 => 500,
            other => usize::try_from(other).unwrap_or(500),
        };
        self.state
            .summaries()
            .into_iter()
            .filter(|summary| {
                summary
                    .authority
                    .as_ref()
                    .is_some_and(|authority| host_matches(&pattern.host, &authority.host))
            })
            .take(limit)
            .collect()
    }

    /// Die Ereignisse, die eine Sandbox-Operation erzeugt.
    fn sandbox_events(&self, request: &v1::SandboxRequest) -> Vec<v1::SandboxEvent> {
        use v1::sandbox_request::Op;

        match &request.op {
            Some(Op::Start(start)) => {
                self.state.set_sandbox_state(v1::SandboxState::Running);
                // Dieselbe Reihenfolge wie beim echten Dienst: Die drei
                // Garantien stehen zwischen `starting` und `running`, damit
                // niemand `running` sieht, bevor er die Ergebnisse gesehen
                // hat (HUM-041).
                let mut events = vec![self.sandbox_status(v1::SandboxState::Starting)];
                events.extend(isolation_checks());
                events.push(self.sandbox_status(v1::SandboxState::Running));
                events.push(sandbox_log(format!(
                    "started {} in {}",
                    start.command.join(" "),
                    start.work_dir
                )));
                events
            }
            Some(Op::Stop(())) => {
                self.state.set_sandbox_state(v1::SandboxState::Stopped);
                vec![
                    self.sandbox_status(v1::SandboxState::Stopping),
                    self.sandbox_status(v1::SandboxState::Stopped),
                    // Wie beim echten Dienst kommt die Zusammenfassung, sobald
                    // der Lauf endet, ohne dass ein Client danach fragt
                    // (HUM-043). Der Bildschirm haette sonst nichts zu zeigen.
                    v1::SandboxEvent {
                        event: Some(v1::sandbox_event::Event::Summary(self.fake_summary())),
                    },
                ]
            }
            Some(Op::IsolationCheck(())) => isolation_checks(),
            // Der Fake spielt eine laufende Sitzung und geht nie (HUM-284).
            Some(Op::RetireIfIdle(())) => vec![v1::SandboxEvent {
                event: Some(v1::sandbox_event::Event::Retire(
                    v1::sandbox_event::Retire { retired: false },
                )),
            }],
            // Der Fake startet keine Wegwerf-Sandbox; es wartet nie etwas
            // (HUM-350). Derselbe Befund wie beim echten Dienst ohne Schicht.
            Some(Op::Changes(()) | Op::ApplyChanges(_) | Op::DiscardChanges(_)) => {
                vec![v1::SandboxEvent {
                    event: Some(v1::sandbox_event::Event::Diagnostic(diagnostic_to_proto(
                        &crate::disposable::nothing_pending(),
                    ))),
                }]
            }
            // Der Fake hat keine Container-Engine und zieht nichts (HUM-439):
            // Ein Verweis mit Digest und Registry kommt als erfundenes
            // Ergebnis zurück, unübersehbar erfunden (CONVENTIONS 4.7), jeder
            // andere mit demselben Befund wie beim echten Dienst.
            Some(Op::ImagePull(pull)) => vec![fake_image_pull(&pull.reference, &pull.pull_id)],
            // Ein Ziehen des Fakes ist zu Ende, sobald es geantwortet hat; ein
            // Abbruch findet also nie ein laufendes und antwortet wie der
            // echte Dienst nach dem Ende: `cancelled = false` (HUM-457). Eine
            // fehlende oder unlesbare Kennung ist auf beiden Seiten `IPC_005`.
            Some(Op::CancelImagePull(cancel)) => {
                let event = match crate::validate::cancel_pull_id(&cancel.pull_id) {
                    Ok(_) => v1::sandbox_event::Event::ImagePullCancelled(
                        v1::sandbox_event::ImagePullCancelled::default(),
                    ),
                    Err(diagnostic) => {
                        v1::sandbox_event::Event::Diagnostic(diagnostic_to_proto(&diagnostic))
                    }
                };
                vec![v1::SandboxEvent { event: Some(event) }]
            }
            Some(Op::Argv(())) => argv_lines(&self.state.session().work_dir),
            // Wie `argv`, mit dem Ordner des Plans, wenn er einen nennt
            // (HUM-567); Backend und Werte der Sitzung kennt der Fake nicht.
            Some(Op::ArgvPlan(plan)) => {
                if plan.work_dir.trim().is_empty() {
                    argv_lines(&self.state.session().work_dir)
                } else {
                    argv_lines(&plan.work_dir)
                }
            }
            Some(Op::Plan(plan)) => vec![self.sandbox_status_for(
                self.state.sandbox().1,
                Some(&plan.work_dir),
                Some(&plan.work_mode),
            )],
            _ => vec![self.sandbox_status(self.state.sandbox().1)],
        }
    }

    /// Die erfundene Zusammenfassung des simulierten Laufs (HUM-043).
    ///
    /// Vollstaendig, weil das Sheet sonst nichts zu zeigen haette, und
    /// unuebersehbar erfunden (CONVENTIONS 4.7): Die Pfade sagen `fake`. Sie
    /// deckt die drei Faelle ab, die die Oberflaeche unterscheiden muss —
    /// eine geaenderte Datei, ein Fund, ein Symlink nach draussen — und den
    /// Fall, dass ueber einem Pfad keine Maske lag.
    /// Gebaut wird die Wire-Form von Hand und nicht ueber
    /// `humanitl_sandbox::summary::SessionSummary`: Erfundene Daten gehoeren in
    /// den Fake, nicht in die Crate, die die echten baut.
    fn fake_summary(&self) -> v1::SessionSummary {
        let session = self.state.session();
        let (sandbox_id, _) = self.state.sandbox();
        v1::SessionSummary {
            session_id: session.id.to_string(),
            sandbox_id: sandbox_id.to_string(),
            created: Some(timestamp(SystemTime::now())),
            work_dir: session.work_dir.clone(),
            changes: fake_changes(),
            findings: vec![v1::SummaryFinding {
                path: "fake/notes.md".to_owned(),
                path_hash: "00000000000000f1".to_owned(),
                mangled: false,
                line: 3,
                kind: "api_key:fake".to_owned(),
                tier: v1::FindingTier::Regex as i32,
                display_prefix: "fake_key…".to_owned(),
                value_hash: "0".repeat(64),
            }],
            symlinks: vec![v1::SymlinkEscape {
                path: "fake/outside".to_owned(),
                path_hash: "00000000000000f4".to_owned(),
                mangled: false,
                target: "/etc".to_owned(),
                escapes: true,
                fix_command: format!("rm -- {}/fake/outside", session.work_dir),
            }],
            unprotected: vec![".git/hooks".to_owned(), ".idea".to_owned()],
            scanned_bytes: 160,
            truncated: false,
            diagnostics: vec![
                diagnostic_to_proto(
                    &Diagnostic::builder(codes::SANDBOX_022, Severity::Warning)
                        .why(
                            "the agent created a symlink fake/outside pointing outside the \
                             project (/etc); do not follow it"
                                .to_owned(),
                        )
                        .build(),
                ),
                diagnostic_to_proto(
                    &Diagnostic::builder(codes::SANDBOX_023, Severity::Warning)
                        .why(
                            "1 potential secret(s) were written into the project during this \
                             session"
                                .to_owned(),
                        )
                        .build(),
                ),
                diagnostic_to_proto(
                    &Diagnostic::builder(codes::SANDBOX_028, Severity::Warning)
                        .why(
                            "1 changed file(s) were not searched for secrets; the first is \
                             fake/dump.bin (larger than the scan reads). Nothing was found in \
                             them because nothing was looked at."
                                .to_owned(),
                        )
                        .build(),
                ),
            ],
        }
    }

    /// Der Zustand der simulierten Sandbox als Ereignis.
    ///
    /// Die Momentaufnahme ist vollstaendig, weil der Bildschirm sonst nichts
    /// zu zeigen haette: dieselben Einhaengungen, dieselbe Umgebung und
    /// dieselbe Kommandozeile, die ein echter Start haette, nur als Fake
    /// gekennzeichnet (CONVENTIONS 4.7).
    fn sandbox_status(&self, state: v1::SandboxState) -> v1::SandboxEvent {
        self.sandbox_status_for(state, None, None)
    }

    /// Dieselbe Momentaufnahme fuer ein Projektverzeichnis, das noch nicht
    /// gilt (`SandboxRequest.Plan`).
    fn sandbox_status_for(
        &self,
        state: v1::SandboxState,
        work_dir: Option<&str>,
        work_mode: Option<&str>,
    ) -> v1::SandboxEvent {
        sandbox_status_of(&self.state, state, work_dir, work_mode)
    }

    /// Die effektive Konfiguration des Fakes.
    ///
    /// Vorgabewerte aus `humanitl-config` plus die Werte, die `SetConfig`
    /// angenommen hat. Der Fake liest keine Datei und keine Umgebungsvariable:
    /// er soll auf jeder Maschine dasselbe zeigen.
    ///
    /// Angenommen werden seit HUM-151 nur Variablen unter `sandbox.env`. Beim
    /// Daemon stehen sie danach in `config.toml`; der Fake legt sie dort ab, wo
    /// die Auflösung eine Zeile aus `config.toml` ablegen würde, samt Herkunft
    /// `global`. Über die Kommandozeilen-Ebene ginge es nicht: Ein Pfad in eine
    /// freie Tabelle ist dort kein Schlüssel des Schemas (`CONFIG_002`).
    ///
    /// # Errors
    ///
    /// Der Befund aus `humanitl-config`, wenn sich schon die Vorgaben nicht
    /// laden lassen.
    fn config_snapshot(
        overrides: BTreeMap<String, String>,
        include_schema: bool,
    ) -> Result<v1::ConfigSnapshot, Diagnostic> {
        // Die Werte des Formulars gehen als Ebene in die Ladung, damit die
        // Prüfung der Konfiguration sie sieht wie beim echten Dienst.
        let form: Vec<(String, String)> = overrides
            .iter()
            .filter(|(key, _)| crate::config_rpc::is_form_key(key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let mut resolved = load(&Sources::empty().with_cli(form))?;
        for (key, value) in overrides {
            if let Some(name) = key.strip_prefix(crate::config_rpc::SANDBOX_ENV_PREFIX) {
                resolved.config.sandbox.env.insert(name.to_owned(), value);
                resolved
                    .origins
                    .insert("sandbox.env".to_owned(), humanitl_config::Origin::Global);
            }
        }
        convert::config_snapshot_to_proto(&resolved, include_schema)
    }
}

/// Dieselbe Momentaufnahme fuer ein Projektverzeichnis, das noch nicht
/// gilt (`SandboxRequest.Plan`).
pub(crate) fn sandbox_status_of(
    fake: &FakeState,
    state: v1::SandboxState,
    work_dir: Option<&str>,
    work_mode: Option<&str>,
) -> v1::SandboxEvent {
    let session = fake.session();
    let (sandbox_id, _) = fake.sandbox();
    let running = matches!(
        state,
        v1::SandboxState::Running | v1::SandboxState::Stopping
    );
    // Wie der Daemon (HUM-293): der Ordner dieses Plans, sonst der der
    // laufenden Sitzung, sonst der, den `SetConfig` als
    // `sandbox.work_dir` angenommen hat, sonst der der Aufnahme.
    let stored = (!running)
        .then(|| {
            fake.config_overrides()
                .get(humanitl_sandbox::WORK_DIR_KEY)
                .cloned()
        })
        .flatten();
    let work_dir = work_dir
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
        .map(ToOwned::to_owned)
        .or(stored)
        .unwrap_or(session.work_dir);
    let work_mode = work_mode
        .map(str::trim)
        .filter(|mode| matches!(*mode, "ro" | "rw"))
        .unwrap_or("rw")
        .to_owned();
    v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::Status(
            v1::sandbox_event::Status {
                state: state as i32,
                sandbox_id: sandbox_id.to_string(),
                session_id: session.id.to_string(),
                backend: "bwrap".to_owned(),
                // Die Stufe dieses Backends, wie im echten Daemon (HUM-432).
                isolation_level: v1::IsolationLevel::Namespaces.into(),
                // Der Fake geht direkt hinaus, wie ein Daemon ohne
                // `egress.proxy` (HUM-511).
                egress: Some(crate::egress::route(
                    &humanitl_config::EgressConfig::default(),
                )),
                // Ohne Entscheidungs-Proxy fragt der Fake in der
                // Oberfläche, wie die Vorgabe (HUM-512).
                ask_mode: "ui".to_owned(),
                policy_text: String::new(),
                door: "socket_file /run/humanitl/proxy.sock".to_owned(),
                llm_endpoint: session.llm_endpoint,
                started_at: running.then(|| timestamp(fake.started_at())),
                profile: FAKE_PROFILE.to_owned(),
                mounts: fake_mounts(&work_dir, &work_mode),
                env: fake_env(),
                argv_preview: fake_argv_line(&work_dir, &work_mode),
                agent_running: running,
                work_dir,
                work_mode,
                // Der gespielte Agent versucht nichts am Proxy vorbei; die
                // Meldung steht trotzdem, wie in einer echten Sandbox
                // (HUM-138).
                refusals: running.then(|| v1::sandbox_event::Refusals {
                    reporting: v1::RefusalReporting::On as i32,
                    ..Default::default()
                }),
                // Der gespielte Agent fragt kein Modell; also scheitert auch
                // keine Durchreiche (HUM-251).
                llm: None,
                // Der Fake kennt keine Wegwerf-Sandbox (HUM-350); jeder
                // Start ist direkt, ohne Rückfall und ohne Hinweis
                // (HUM-357).
                sandbox_mode: "direct".to_owned(),
                sandbox_mode_notice: None,
                // Der Fake kennt weder Projekt- noch Profilwahl (HUM-400):
                // Es gilt sein aktiver Server, als Vorgabe.
                llm_server: humanitl_config::servers::active_name(&fake.llm_servers()).map(
                    |name| v1::LlmServerChoice {
                        name,
                        source: v1::llm_server_choice::Source::Default.into(),
                        detail: String::new(),
                        refusal: None,
                        unconfirmed: None,
                        project_dir: String::new(),
                        project_path: String::new(),
                    },
                ),
                // Der gespielte Agent fragt kein Modell außerhalb dieses
                // Rechners (HUM-516).
                cloud_inference: None,
                // Die offenen Ströme von `Terminal` (#13), nur solange
                // die Sandbox läuft.
                terminal_clients: if running { fake.terminal_clients() } else { 0 },
            },
        )),
    }
}

/// Ein abgelehntes Einzelergebnis einer Entscheidung.
fn refused(flow_id: &str, diagnostic: &Diagnostic) -> v1::DecideResult {
    v1::DecideResult {
        flow_id: flow_id.to_owned(),
        applied: false,
        diagnostic: Some(diagnostic_to_proto(diagnostic)),
    }
}

/// Ob ein Ereignis den Filter des Abonnenten übersteht.
///
/// Ohne `include_passthrough` fällt der gesamte Verkehr zum Sprachmodell weg,
/// nicht nur sein `Received`: sonst bekäme die Oberfläche Ereignisse zu einem
/// Flow, den sie nie gesehen hat.
///
/// Ein Befund bleibt trotzdem, auch am durchgereichten Flow. `LLM_005` warnt
/// vor genau der Anfrage, die der Filter versteckt; sie mitzuverstecken
/// nähme dem Menschen die einzige Meldung, die er dazu bekommt (HUM-039). Der
/// echte Daemon macht es genauso (`IpcServer::event_stream`).
fn keeps(state: &FakeState, event: &v1::FlowEvent, include_passthrough: bool) -> bool {
    if include_passthrough || is_diagnostic(event) {
        return true;
    }
    event_flow_id(event).is_none_or(|id| !state.is_passthrough(id))
}

/// Ob eine Adresse nach dem eigenen Netz aussieht, allein nach dem Namen.
///
/// Dieselben Namensräume wie in `humanitl_proxy::llm_probe`, nur ohne die
/// Auflösung: Der Fake fasst kein Netz an, also kann er die Adresse hinter
/// einem Namen nicht kennen. Ein IP-Literal aus RFC 1918, Loopback,
/// Link-Local oder CGNAT zählt trotzdem, weil es sich selbst beantwortet.
fn looks_private(endpoint: &str) -> bool {
    let Ok(url) = url::Url::parse(endpoint) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return humanitl_core::ip_is_private(ip);
    }
    let host = host.to_ascii_lowercase();
    host == "localhost"
        || [".local", ".lan", ".home.arpa", ".internal"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
}

/// Ob ein Wire-Ereignis ein Befund ist, mit oder ohne Flow.
fn is_diagnostic(event: &v1::FlowEvent) -> bool {
    matches!(
        event.event.as_ref(),
        Some(v1::flow_event::Event::Diagnostic(_) | v1::flow_event::Event::FlowDiagnostic(_))
    )
}

/// Der Flow, zu dem ein Wire-Ereignis gehört.
fn event_flow_id(event: &v1::FlowEvent) -> Option<FlowId> {
    use v1::flow_event::Event;

    let text = match event.event.as_ref()? {
        Event::Received(received) => received.summary.as_ref()?.flow_id.as_str(),
        Event::Analyzed(analyzed) => analyzed.flow_id.as_str(),
        Event::Held(held) => held.flow_id.as_str(),
        Event::Decided(decided) => decided.flow_id.as_str(),
        Event::ResponseHeaders(headers) => headers.flow_id.as_str(),
        Event::ResponseChunk(chunk) => chunk.flow_id.as_str(),
        Event::Failed(failed) => failed.flow_id.as_str(),
        Event::Forwarded(reference) | Event::Recorded(reference) | Event::TimedOut(reference) => {
            reference.flow_id.as_str()
        }
        Event::FlowDiagnostic(diagnostic) => diagnostic.flow_id.as_str(),
        Event::Lagged(_)
        | Event::Diagnostic(_)
        | Event::RulesChanged(_)
        | Event::AgentAsk(_)
        | Event::Intercept(_)
        | Event::ConfigChanged(_)
        | Event::OpenInApp(_) => {
            return None;
        }
    };
    FlowId::parse(text).ok()
}

/// Ob ein Host zu einem Muster passt, grob.
fn host_matches(pattern: &str, host: &str) -> bool {
    match pattern.strip_prefix("**.") {
        Some(apex) => host == apex || host.ends_with(&format!(".{apex}")),
        None => match pattern.strip_prefix("*.") {
            Some(apex) => host.ends_with(&format!(".{apex}")),
            None => pattern == host || pattern.strip_prefix("ip:") == Some(host),
        },
    }
}

/// Ordnet die Regeln nach einer Liste von Ids um.
fn reorder(rules: &mut Vec<v1::Rule>, order: &[String]) {
    let mut sorted = Vec::with_capacity(rules.len());
    for id in order {
        if let Some(position) = rules.iter().position(|rule| &rule.rule_id == id) {
            sorted.push(rules.remove(position));
        }
    }
    sorted.append(rules);
    *rules = sorted;
}

/// Das Präfix jedes Belegs aus dem Fake: hier wurde nichts gemessen.
///
/// Wie in [`DaemonApi::doctor`]; ein Beleg, der wie eine echte Messung
/// aussieht, wäre in einem Screenshot oder einem Fehlerbericht nicht mehr von
/// einer zu unterscheiden.
const NOTHING_MEASURED: &str = "fake daemon: nothing was measured";

/// Ein Beleg, der sagt, was der echte Daemon ausführen würde.
fn would_run(command: &str) -> String {
    format!("{NOTHING_MEASURED} (would run: {command})")
}

/// Die drei Garantien, im Fake immer grün und als Fake gekennzeichnet.
fn isolation_checks() -> Vec<v1::SandboxEvent> {
    [
        (v1::IsolationCheck::NoNetworkInterface, "ip link"),
        (v1::IsolationCheck::SingleSocket, "ss -x"),
        (
            v1::IsolationCheck::SeccompActive,
            "grep Seccomp /proc/<agent>/status",
        ),
    ]
    .into_iter()
    .map(|(check, command)| v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::Check(v1::CheckResult {
            check: check as i32,
            passed: true,
            evidence: would_run(command),
            diagnostic: None,
        })),
    })
    .collect()
}

/// Eine Zeile im Log der simulierten Sandbox.
fn sandbox_log(line: String) -> v1::SandboxEvent {
    v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::Log(v1::sandbox_event::LogLine {
            at: Some(timestamp(SystemTime::now())),
            line,
        })),
    }
}

/// Das Sandbox-Profil, das der Fake vorgibt zu lesen.
const FAKE_PROFILE: &str = "default";

/// Die Einhaengungen, die ein echter Start haette. Dieselbe Liste, aus der
/// [`fake_argv_line`] ihre Zeile baut: eine Tabelle, die etwas anderes sagt
/// als die Kommandozeile daneben, waere schlimmer als keine.
fn fake_mounts(work_dir: &str, work_mode: &str) -> Vec<v1::Mount> {
    let work = if work_mode == "ro" {
        v1::MountMode::Ro
    } else {
        v1::MountMode::Rw
    };
    vec![
        mount("/usr", "/usr", v1::MountMode::Ro, v1::ValueOrigin::Profile),
        mount(
            "/etc/ssl",
            "/etc/ssl",
            v1::MountMode::Ro,
            v1::ValueOrigin::Profile,
        ),
        mount("", "/tmp", v1::MountMode::Tmpfs, v1::ValueOrigin::Profile),
        mount(
            "",
            "/dev/shm",
            v1::MountMode::Tmpfs,
            v1::ValueOrigin::Profile,
        ),
        mount("", "/proc", v1::MountMode::Proc, v1::ValueOrigin::Profile),
        mount("", "/dev", v1::MountMode::Dev, v1::ValueOrigin::Profile),
        mount(work_dir, "/work", work, v1::ValueOrigin::Session),
        mount(
            "",
            "/work/.git/config",
            v1::MountMode::Masked,
            v1::ValueOrigin::Profile,
        ),
        mount(
            "",
            "/work/.envrc",
            v1::MountMode::Masked,
            v1::ValueOrigin::Profile,
        ),
        mount(
            "$XDG_RUNTIME_DIR/humanitl/proxy/proxy.sock",
            "/run/humanitl/proxy.sock",
            v1::MountMode::Ro,
            v1::ValueOrigin::Session,
        ),
        mount(
            "$XDG_DATA_HOME/humanitl/ca/ca.crt",
            "/etc/humanitl/ca.crt",
            v1::MountMode::Ro,
            v1::ValueOrigin::Session,
        ),
        mount(
            "/usr/lib/humanitl/humanitl-shim",
            "/run/humanitl/humanitl-shim",
            v1::MountMode::Ro,
            v1::ValueOrigin::Session,
        ),
        mount(
            "",
            "/etc/humanitl/AGENTS.md",
            v1::MountMode::Masked,
            v1::ValueOrigin::Adapter,
        ),
    ]
}

/// Ein Eintrag der Einhaengetabelle.
fn mount(src: &str, dst: &str, mode: v1::MountMode, origin: v1::ValueOrigin) -> v1::Mount {
    v1::Mount {
        dst: dst.to_owned(),
        src: src.to_owned(),
        mode: mode as i32,
        origin: origin as i32,
        link_target: String::new(),
        profile_path: String::new(),
    }
}

/// Die Umgebung, die die Sandbox setzt, alphabetisch.
///
/// Zwei Werte sind zurueckgehalten, und beide sind mit Absicht so benannt, dass
/// keine Regel ueber verdaechtige Endungen sie faende: `AWS_ACCESS_KEY_ID`
/// endet auf `_ID`, `DATABASE_URL` traegt das Passwort in der URL. So zeigt
/// auch der Fake, dass die Vorgabe „zurueckgehalten" lautet (CONVENTIONS 4.17).
fn fake_env() -> Vec<v1::EnvVar> {
    [
        ("AWS_ACCESS_KEY_ID", "", v1::ValueOrigin::User, true),
        ("DATABASE_URL", "", v1::ValueOrigin::User, true),
        ("HOME", "/home/agent", v1::ValueOrigin::Profile, false),
        (
            "HTTPS_PROXY",
            "http://127.0.0.1:3128",
            v1::ValueOrigin::Profile,
            false,
        ),
        (
            "HTTP_PROXY",
            "http://127.0.0.1:3128",
            v1::ValueOrigin::Profile,
            false,
        ),
        ("NO_PROXY", "", v1::ValueOrigin::Profile, false),
        (
            "OPENCODE_CONFIG",
            "/etc/humanitl/opencode.json",
            v1::ValueOrigin::Adapter,
            false,
        ),
        ("PATH", "/usr/bin:/bin", v1::ValueOrigin::Profile, false),
        (
            "SSL_CERT_FILE",
            "/etc/humanitl/ca.crt",
            v1::ValueOrigin::Profile,
            false,
        ),
        ("TERM", "xterm-256color", v1::ValueOrigin::Profile, false),
        ("USER", "agent", v1::ValueOrigin::Profile, false),
    ]
    .into_iter()
    .map(|(key, value, origin, withheld)| v1::EnvVar {
        key: key.to_owned(),
        value: value.to_owned(),
        origin: origin as i32,
        withheld,
    })
    .collect()
}

/// Die Kommandozeile als eine Zeile, so wie eine Shell sie liest.
fn fake_argv_line(work_dir: &str, work_mode: &str) -> String {
    let work_flag = if work_mode == "ro" {
        "--ro-bind"
    } else {
        "--bind"
    };
    format!(
        "bwrap --unshare-all --die-with-parent --new-session --cap-drop ALL --disable-userns \
         --hostname sandbox --ro-bind /usr /usr --ro-bind /etc/ssl /etc/ssl --proc /proc --dev /dev \
         --tmpfs /tmp --tmpfs /dev/shm {work_flag} {work_dir} /work \
         --ro-bind $XDG_RUNTIME_DIR/humanitl/proxy/proxy.sock /run/humanitl/proxy.sock \
         --ro-bind $XDG_DATA_HOME/humanitl/ca/ca.crt /etc/humanitl/ca.crt \
         --ro-bind /usr/lib/humanitl/humanitl-shim /run/humanitl/humanitl-shim \
         --clearenv --setenv HTTP_PROXY http://127.0.0.1:3128 \
         --setenv AWS_ACCESS_KEY_ID '<withheld>' \
         --setenv DATABASE_URL '<withheld>' --chdir /work \
         -- /run/humanitl/humanitl-shim --proxy-port 3128 -- opencode"
    )
}

/// Die erfundene Antwort auf `image_pull` (HUM-439): Der Digest ist der des
/// Verweises, die Kennung sagt `fake`. Eine unlesbare `pull_id` ist wie
/// beim echten Dienst `IPC_005` (HUM-457).
fn fake_image_pull(reference: &str, pull_id: &str) -> v1::SandboxEvent {
    if let Err(diagnostic) = crate::validate::pull_id(pull_id) {
        return v1::SandboxEvent {
            event: Some(v1::sandbox_event::Event::Diagnostic(diagnostic_to_proto(
                &diagnostic,
            ))),
        };
    }
    let pinned = humanitl_config::image_pinned_by_digest(reference);
    let digest = reference
        .rsplit_once("@sha256:")
        .map(|(_, hex)| format!("sha256:{hex}"));
    let event = match digest {
        Some(digest) if pinned => {
            v1::sandbox_event::Event::ImagePulled(v1::sandbox_event::ImagePulled {
                reference: reference.to_owned(),
                digest,
                image_id: "fake-image".to_owned(),
            })
        }
        _ => v1::sandbox_event::Event::Diagnostic(diagnostic_to_proto(
            &Diagnostic::builder(codes::CONFIG_003, Severity::Error)
                .why(format!(
                    "{reference:?} is not pinned by digest; the fake background service pulls nothing, and an \
                     image is only ever named as NAME@sha256: and 64 hex digits"
                ))
                .build(),
        )),
    };
    v1::SandboxEvent { event: Some(event) }
}

/// Die Kommandozeile, die der echte Launcher bauen würde, Zeile für Zeile als
/// Fake gekennzeichnet.
fn argv_lines(work_dir: &str) -> Vec<v1::SandboxEvent> {
    [
        "bwrap".to_owned(),
        "--unshare-all".to_owned(),
        "--cap-drop ALL".to_owned(),
        "--hostname sandbox".to_owned(),
        format!("--bind {work_dir} /work"),
        "--ro-bind /usr /usr".to_owned(),
        "--tmpfs /tmp".to_owned(),
        "--bind $XDG_RUNTIME_DIR/humanitl/proxy/<session>.sock /run/humanitl/proxy.sock".to_owned(),
        "/usr/local/bin/humanitl-shim".to_owned(),
    ]
    .into_iter()
    .map(|line| v1::SandboxEvent {
        event: Some(v1::sandbox_event::Event::ArgvLine(would_run(&line))),
    })
    .collect()
}

/// Spiegelt die Eingabe des Terminals zurück.
/// `Ctrl+D`: das Byte, an dem die Sitzung des Fakes endet.
const EOT: u8 = 0x04;

async fn echo_terminal(
    mut input: BoxStream<v1::TerminalInput>,
    out: mpsc::UnboundedSender<v1::TerminalOutput>,
) {
    use v1::terminal_input::Input;
    use v1::terminal_output::Output;

    while let Some(item) = input.next().await {
        let sent = match item.input {
            Some(Input::Open(open)) => {
                let resize = Output::Resize(v1::terminal_output::Resize {
                    cols: open.cols.max(80),
                    rows: open.rows.max(24),
                });
                out.send(v1::TerminalOutput {
                    output: Some(resize),
                })
                .and_then(|()| {
                    out.send(v1::TerminalOutput {
                        output: Some(Output::Data(
                            b"humanitl fake terminal: input is echoed\r\n".to_vec(),
                        )),
                    })
                })
                // Und ein Hinweis, damit ein Client den Weg üben kann, den es
                // ohne laufende Sandbox sonst nirgends gibt: Die Zeile zu
                // einem gehaltenen Fluss kommt als eigener Rahmen und nicht
                // als Bytes, und jeder Client entscheidet selbst, ob er sie
                // zwischen die Bytes schreibt (die Kommandozeile) oder eigene
                // Fläche dafür hat (die Oberfläche). Sie nennt den Fake, weil
                // hinter ihr kein Fluss steht.
                .and_then(|()| {
                    out.send(v1::TerminalOutput {
                        output: Some(Output::Notice(
                            "[humanitl] fake background service: a request would wait for you here"
                                .to_owned(),
                        )),
                    })
                })
            }
            // `Ctrl+D` beendet die Sitzung. Der echte Dienst endet, wenn der
            // Agent endet; der Fake hat keinen Agenten und braucht trotzdem
            // einen Weg, an dem ein Client das Ende einer Sitzung üben kann --
            // sonst gäbe es das Ende nur, indem der Client selbst geht, und
            // das ist ein anderer Ablauf (`daemon/bin/humanitl/tests/tty.rs`).
            // `EOT` ist dafür das ehrliche Byte: Es heißt „Ende der
            // Übertragung", und ein Agent, der es bekäme, endete auch. Genau
            // dieses eine Byte und nicht „irgendwo darin": Im Rohmodus kommt
            // jeder Tastendruck einzeln, und ein eingefügter Text, in dem
            // zufällig ein `0x04` steckt, soll keine Sitzung beenden.
            Some(Input::Data(data)) if data == [EOT] => {
                let _ = out.send(v1::TerminalOutput {
                    output: Some(Output::Exit(v1::terminal_output::Exit { code: 0 })),
                });
                return;
            }
            Some(Input::Data(data)) => out.send(v1::TerminalOutput {
                output: Some(Output::Data(data)),
            }),
            Some(Input::Resize(resize)) => out.send(v1::TerminalOutput {
                output: Some(Output::Resize(v1::terminal_output::Resize {
                    cols: resize.cols,
                    rows: resize.rows,
                })),
            }),
            Some(Input::Close(())) | None => {
                let _ = out.send(v1::TerminalOutput {
                    output: Some(Output::Exit(v1::terminal_output::Exit { code: 0 })),
                });
                return;
            }
        };
        if sent.is_err() {
            return;
        }
    }
}

/// Trennt `http://host:port` in Host und Port.
fn split_endpoint(endpoint: &str) -> (String, u32) {
    let rest = endpoint
        .split_once("://")
        .map_or(endpoint, |(_, rest)| rest)
        .trim_end_matches('/');
    let rest = rest.split('/').next().unwrap_or(rest);
    match rest.rsplit_once(':') {
        Some((host, port)) => (host.to_owned(), port.parse().unwrap_or(11434)),
        None => (rest.to_owned(), 11434),
    }
}

/// Die Pfade des Fakes: ein Datenverzeichnis, das es nicht gibt, und keine
/// Umgebung, damit nichts vom Rechner des Menschen in eine Antwort kommt.
fn fake_paths() -> humanitl_config::Paths {
    humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
        "XDG_DATA_HOME",
        "/nonexistent-humanitl-fake",
    )]))
}

/// Die Backends des Fakes: ein System, auf dem alles installiert ist
/// (siehe `sandbox_backends`).
fn fake_backend_list() -> v1::SandboxBackendList {
    let sandbox = humanitl_config::SandboxRef::default();
    let entries =
        humanitl_sandbox::list_backends_with(&sandbox, humanitl_sandbox::AUTO_BACKEND, |_| None);
    crate::convert::backend_list_to_proto(
        &entries,
        humanitl_sandbox::IsolationLevel::from(sandbox.min_isolation),
    )
}

/// Der Stand der Agenten des Fakes: kein Depot, keine Anmeldung.
fn fake_agents_status(paths: &humanitl_config::Paths) -> v1::AgentsStatus {
    // Kein Schlüsselbund: Der Fake fragt nie den des Menschen.
    let keys = humanitl_sandbox::agent::depot::seal::CredentialKeys::new(
        humanitl_config::secret::KeyStore::for_paths(paths).with_secret_tool(None),
    );
    crate::agents::status(
        paths,
        &humanitl_config::Config::default(),
        &humanitl_config::agents::SourceLock::none(),
        None,
        &keys,
    )
}
