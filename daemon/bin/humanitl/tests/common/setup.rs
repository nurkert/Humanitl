//! Der Fake hinter `humanitl setup` (GitHub #240): Installationen mit
//! Platzhaltern statt Programmen eines Anbieters, Anmeldung über `LlmKey`,
//! und ein Protokoll jeder Anfrage an `Agents`, `LlmKey` und `Onboarding`.
//!
//! Eine Installation läuft zwei Fragen nach ihrem Stand lang und ist dann
//! fertig, mit der Version `1.0.0-stand-in`; die erste eines Agenten aus
//! [`SetupTweaks::fail_first`] scheitert mit `AGENT_011`. Mit
//! [`SetupTweaks::endless`] endet keine. Nichts davon lädt oder startet ein
//! Programm.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction};
use humanitl_ipc::fake::FakeDaemon;
use humanitl_ipc::{DaemonApi, v1};

/// Wie der Fake von `setup` abweicht.
#[derive(Clone, Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches of a test double"
)]
pub struct SetupTweaks {
    /// Die erste Installation dieser Agenten scheitert.
    pub fail_first: Vec<&'static str>,
    /// Keine Installation endet.
    pub endless: bool,
    /// Die Strecke lief schon, mit der Stufe `namespaces`.
    pub finished: bool,
    /// `Onboarding` antwortet `UNIMPLEMENTED`, wie ein Dienst vor 1.70.
    pub unimplemented: bool,
    /// Kein Backend dieser Stufen startet: Die Liste nennt jedes als nicht
    /// verfügbar, mit einem Grund.
    pub unstartable: Vec<v1::IsolationLevel>,
    /// Die Konfiguration nennt noch die entfallene Isolationsstufe, bis ein
    /// `finish` mit gewählter Stufe kommt (GitHub #297).
    pub removed_level: bool,
    /// Diese Änderungen einer Konfiguration von `claude` warten; ein zweiter
    /// Eintrag löst den ersten ab, sobald eine Zustimmung kommt.
    pub waiting: Vec<v1::AgentMaintenance>,
    /// `GetInfo` nennt diese Minor des Vertrags: ein älterer Dienst.
    pub minor: Option<u32>,
    /// Die gespeicherte Konfiguration jedes Agenten.
    pub stored: Vec<v1::AgentConfigChange>,
    /// Dasselbe wie `removed_level` aus der Umgebung des Dienstes: `finish`
    /// lehnt jede Wahl ab.
    pub removed_by_environment: bool,
    /// Isoliert installiert, nicht angemeldet, mit einem hinterlegten
    /// Zugangsschlüssel (GitHub #320).
    pub keyed: Option<&'static str>,
    /// Die Einstellungen verlangen `kernel`, und jedes Backend startet;
    /// `finish` lehnt eine niedrigere Stufe ab (GitHub #321).
    pub asks_for_kernel: bool,
    /// Einstellungen, die schon jemand gesetzt hat: Schlüssel und Wert.
    pub set: Vec<(&'static str, &'static str)>,
    /// `SetConfig` lehnt jeden Schlüssel ab, wie bei einer Datei, die sich
    /// nicht schreiben lässt (GitHub #344).
    pub refuse_set: bool,
}

/// Ein Wartungslauf des Fakes.
#[derive(Clone, Debug)]
struct Run {
    sandbox: String,
    task: String,
    /// Wie oft nach ihm gefragt wurde.
    polls: u32,
    /// Ob er scheitert.
    fails: bool,
    /// `running`, `done` oder `failed`.
    state: String,
}

/// Was der Fake weiß und mitschreibt.
#[derive(Debug, Default)]
pub struct SetupState {
    /// Jede Anfrage an `Agents`, `LlmKey` und `Onboarding`, in Reihenfolge,
    /// als kurze Zeile (`agents.install pi`, `onboarding.finish namespaces`).
    pub calls: Vec<String>,
    /// Jeder gespeicherte Schlüssel: Agent und Schlüssel.
    pub keys: Vec<(String, String)>,
    /// Je `finish`, ob der Client die Stufe als gewählt schickte.
    pub chosen: Vec<bool>,
    tweaks: SetupTweaks,
    attempts: BTreeMap<String, u32>,
    installed: BTreeSet<String>,
    signed: BTreeSet<String>,
    sources: BTreeMap<String, String>,
    runs: BTreeMap<String, Run>,
    started: bool,
    next: u32,
}

/// Der geteilte Stand.
pub type SetupFake = Arc<Mutex<SetupState>>;

/// Ein neuer Stand mit diesen Abweichungen.
pub fn setup_fake(tweaks: SetupTweaks) -> SetupFake {
    Arc::new(Mutex::new(SetupState {
        tweaks,
        ..SetupState::default()
    }))
}

/// Liest den Stand.
pub fn lock(fake: &SetupFake) -> std::sync::MutexGuard<'_, SetupState> {
    fake.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Die Version jeder Installation des Fakes.
pub const VERSION: &str = "1.0.0-stand-in";

impl SetupState {
    /// Ob `Onboarding` `UNIMPLEMENTED` antwortet.
    pub const fn unimplemented(&self) -> bool {
        self.tweaks.unimplemented
    }

    /// Die Einstellungen, die schon jemand gesetzt hat.
    pub fn already_set(&self) -> Vec<(&'static str, &'static str)> {
        self.tweaks.set.clone()
    }

    /// Der Befund, mit dem `SetConfig` ablehnt; `None`, wenn es schreibt.
    pub fn set_refusal(&self) -> Option<Diagnostic> {
        self.tweaks.refuse_set.then(|| {
            Diagnostic::builder(codes::CONFIG_003, humanitl_core::Severity::Error)
                .why("the stand-in settings file cannot be written".to_owned())
                .build()
        })
    }

    /// Jede Frage nach dem Stand bringt laufende Installationen weiter.
    fn advance(&mut self) {
        let endless = self.tweaks.endless;
        let mut installed = Vec::new();
        for (agent, run) in &mut self.runs {
            if run.state != "running" || endless {
                continue;
            }
            run.polls += 1;
            if run.polls >= 2 {
                if run.fails {
                    "failed".clone_into(&mut run.state);
                } else {
                    "done".clone_into(&mut run.state);
                    installed.push(agent.clone());
                }
            }
        }
        self.installed.extend(installed);
    }

    /// Der Lauf von `agent` in der Wire-Form.
    fn maintenance(&self, agent: &str) -> Option<v1::AgentMaintenance> {
        if let Some(waiting) = self.tweaks.waiting.first().filter(|_| agent == "claude") {
            return Some(waiting.clone());
        }
        let run = self.runs.get(agent)?;
        let failed = run.state == "failed";
        Some(v1::AgentMaintenance {
            sandbox_id: run.sandbox.clone(),
            task: run.task.clone(),
            state: run.state.clone(),
            version: if run.state == "done" {
                VERSION.to_owned()
            } else {
                String::new()
            },
            progress: if run.state == "running" {
                format!("stand-in installer: step {}", run.polls + 1)
            } else {
                String::new()
            },
            diagnostics: if failed {
                vec![humanitl_ipc::diagnostic_to_proto(
                    &Diagnostic::builder(codes::AGENT_011, humanitl_core::Severity::Error)
                        .why(format!(
                            "the stand-in installer of {agent} failed on purpose; nothing was \
                             taken over"
                        ))
                        .build(),
                )]
            } else {
                Vec::new()
            },
            ..v1::AgentMaintenance::default()
        })
    }

    /// Trägt Depot, Anmeldung, Quelle und Lauf in eine Antwort von
    /// `Agents` ein.
    fn patch_agents(&self, status: &mut v1::AgentsStatus) {
        for entry in &mut status.agents {
            if self.installed.contains(&entry.agent) {
                VERSION.clone_into(&mut entry.version);
            }
            entry.logged_in = self.signed.contains(&entry.agent);
            entry.uses_stored_key = self.tweaks.keyed == Some(entry.agent.as_str());
            if entry.uses_stored_key {
                VERSION.clone_into(&mut entry.version);
                "depot".clone_into(&mut entry.source);
            }
            if let Some(source) = self.sources.get(&entry.agent) {
                entry.source.clone_from(source);
            }
            entry.maintenance = self.maintenance(&entry.agent);
            entry.config_files.clone_from(&self.tweaks.stored);
        }
    }

    /// Dasselbe für eine Antwort von `Onboarding`.
    fn patch_onboarding(&self, status: &mut v1::OnboardingStatus) {
        for entry in &mut status.agents {
            if self.installed.contains(&entry.agent) {
                entry.presence = v1::OnboardingPresence::Depot as i32;
            }
            entry.signed_in = self.signed.contains(&entry.agent);
            entry.uses_stored_key = self.tweaks.keyed == Some(entry.agent.as_str());
            if entry.uses_stored_key {
                entry.presence = v1::OnboardingPresence::Depot as i32;
            }
            entry.maintenance = self.maintenance(&entry.agent);
        }
    }
}

/// Der Name einer Stufe der Wire-Form.
fn level_word(raw: i32) -> String {
    humanitl_ipc::onboarding::level_of(raw).map_or_else(
        || "unspecified".to_owned(),
        |level| level.as_str().to_owned(),
    )
}

/// `Agents` mit dem Stand des Fakes.
pub async fn agents(
    fake: &SetupFake,
    inner: &FakeDaemon,
    request: v1::AgentsRequest,
) -> Result<v1::AgentsStatus, Diagnostic> {
    let status_op = v1::AgentsRequest {
        op: Some(v1::agents_request::Op::Status(
            v1::agents_request::Status::default(),
        )),
    };
    let mut status = inner.agents(status_op).await?;
    let mut state = lock(fake);
    match request.op {
        Some(v1::agents_request::Op::Status(asked)) => {
            state.calls.push(format!(
                "agents.status check_versions={}",
                asked.check_versions
            ));
            state.advance();
        }
        Some(v1::agents_request::Op::SetSource(set)) => {
            state
                .calls
                .push(format!("agents.set_source {} {}", set.agent, set.source));
            state.sources.insert(set.agent, set.source);
        }
        Some(v1::agents_request::Op::Install(wish)) => {
            state.calls.push(format!("agents.install {}", wish.agent));
            let attempt = state.attempts.entry(wish.agent.clone()).or_default();
            *attempt += 1;
            let fails = *attempt == 1 && state.tweaks.fail_first.contains(&wish.agent.as_str());
            state.next += 1;
            let run = Run {
                sandbox: format!("maintenance-{}", state.next),
                task: "install".to_owned(),
                polls: 0,
                fails,
                state: "running".to_owned(),
            };
            state.runs.insert(wish.agent, run);
        }
        Some(v1::agents_request::Op::Login(wish)) => {
            state.calls.push(format!("agents.login {}", wish.agent));
            return Err(
                Diagnostic::builder(codes::IPC_006, humanitl_core::Severity::Error)
                    .why("the fake background service runs no sign-in".to_owned())
                    .build(),
            );
        }
        // Wie der Dienst: Eine Zustimmung gilt nur für das, was wartet. Ein
        // zweiter Eintrag steht für einen Lauf, der endet, während die Frage
        // steht.
        Some(v1::agents_request::Op::ConfigAccept(wish)) => {
            state.calls.push(format!(
                "agents.config_accept {} {}",
                wish.agent, wish.config_proposal
            ));
            if state.tweaks.waiting.len() > 1 {
                state.tweaks.waiting.remove(0);
            }
            let waits = state.tweaks.waiting.first();
            if waits.is_none_or(|run| {
                run.config_proposal != wish.config_proposal
                    || run
                        .config_changes_omitted
                        .is_some_and(|left| left.command_files > 0)
                    || run
                        .config_changes
                        .iter()
                        .any(|file| file.command_keys_omitted > 0)
            }) {
                return Err(
                    Diagnostic::builder(codes::AGENT_019, humanitl_core::Severity::Error)
                        .why("the waiting changes are not the ones that were shown".to_owned())
                        .build(),
                );
            }
            state.tweaks.waiting.clear();
        }
        // Der Lauf ist sofort vorbei, seine Änderungen warten.
        Some(v1::agents_request::Op::Config(wish)) => {
            state.calls.push(format!("agents.config {}", wish.agent));
        }
        Some(v1::agents_request::Op::ConfigDiscard(wish)) => {
            state
                .calls
                .push(format!("agents.config_discard {}", wish.agent));
            state.tweaks.waiting.clear();
        }
        Some(v1::agents_request::Op::ConfigShow(_)) | None => {}
        Some(other) => {
            state.calls.push(format!("agents.other {other:?}"));
            return Err(
                Diagnostic::builder(codes::IPC_006, humanitl_core::Severity::Error)
                    .why("the fake background service does not do this".to_owned())
                    .build(),
            );
        }
    }
    state.patch_agents(&mut status);
    Ok(status)
}

/// `LlmKey` mit `agent`: merkt den Schlüssel und zählt den Agenten als
/// angemeldet.
pub fn llm_key(fake: &SetupFake, request: &v1::LlmKeyRequest) -> Option<v1::LlmKeyStatus> {
    if request.agent.trim().is_empty() {
        return None;
    }
    let mut state = lock(fake);
    let agent = request.agent.trim().to_owned();
    match &request.op {
        Some(v1::llm_key_request::Op::Set(set)) => {
            state.calls.push(format!("llm_key.set {agent}"));
            state.keys.push((agent.clone(), set.key.clone()));
            state.signed.insert(agent.clone());
        }
        _ => state.calls.push(format!("llm_key.other {agent}")),
    }
    Some(v1::LlmKeyStatus {
        set: state.signed.contains(&agent),
        key_ref: format!("keyring:humanitl/agent-{agent}"),
        ..v1::LlmKeyStatus::default()
    })
}

/// Der Befund des Dienstes, solange die entfallene Isolationsstufe in der
/// Konfiguration steht (GitHub #297), oder in der Umgebung des Dienstes, wo
/// keine Wahl des Clients sie ersetzt.
fn removed_level(from_environment: bool) -> Diagnostic {
    Diagnostic::builder(codes::SANDBOX_057, humanitl_core::Severity::Blocking)
        .why("this version no longer has the saved isolation level".to_owned())
        .fix(if from_environment {
            FixAction::SetEnv {
                key: "HUMANITL_SANDBOX__BACKEND".to_owned(),
                value: humanitl_sandbox::PLATFORM_BACKEND_NAME.to_owned(),
            }
        } else {
            FixAction::ChangeSetting {
                key: "sandbox.backend".to_owned(),
                value: humanitl_sandbox::PLATFORM_BACKEND_NAME.to_owned(),
            }
        })
        .build()
}

/// `Onboarding` des Fakes mit dem Stand von `setup`.
pub async fn onboarding(
    fake: &SetupFake,
    inner: &FakeDaemon,
    request: v1::OnboardingRequest,
) -> Result<v1::OnboardingStatus, Diagnostic> {
    let first = {
        let mut state = lock(fake);
        let first = !state.started && state.tweaks.finished;
        state.started = true;
        match &request.op {
            Some(v1::onboarding_request::Op::Status(asked)) => {
                state
                    .calls
                    .push(format!("onboarding.status {}", level_word(asked.level)));
                state.advance();
            }
            Some(v1::onboarding_request::Op::Finish(asked)) => {
                state
                    .calls
                    .push(format!("onboarding.finish {}", level_word(asked.level)));
                state.chosen.push(asked.level_chosen);
                let fixed = state.tweaks.removed_by_environment;
                if fixed || (state.tweaks.removed_level && !asked.level_chosen) {
                    return Err(removed_level(fixed));
                }
                state.tweaks.removed_level = false;
                if state.tweaks.asks_for_kernel && asked.level != v1::IsolationLevel::Kernel as i32
                {
                    return Err(Diagnostic::builder(
                        codes::SANDBOX_056,
                        humanitl_core::Severity::Error,
                    )
                    .why("the settings ask for a higher isolation level".to_owned())
                    .build());
                }
            }
            Some(v1::onboarding_request::Op::Reset(_)) => {
                state.calls.push("onboarding.reset".to_owned());
            }
            None => {}
        }
        first
    };
    if first {
        inner
            .onboarding(v1::OnboardingRequest {
                op: Some(v1::onboarding_request::Op::Finish(
                    v1::onboarding_request::Finish {
                        level: v1::IsolationLevel::Namespaces as i32,
                        level_chosen: false,
                    },
                )),
            })
            .await?;
    }
    let mut status = inner.onboarding(request).await?;
    let state = lock(fake);
    state.patch_onboarding(&mut status);
    let fixed = state.tweaks.removed_by_environment;
    if fixed || state.tweaks.removed_level {
        status.removed_level = Some(humanitl_ipc::convert::diagnostic_to_proto(&removed_level(
            fixed,
        )));
    }
    if let Some(list) = status.backends.as_mut() {
        if state.tweaks.asks_for_kernel {
            list.min_isolation = v1::IsolationLevel::Kernel as i32;
            for backend in &mut list.backends {
                backend.available = true;
            }
        }
        for backend in &mut list.backends {
            if state
                .tweaks
                .unstartable
                .iter()
                .any(|level| *level as i32 == backend.isolation_level)
            {
                backend.available = false;
                backend.selected = false;
                backend.diagnostics = vec![v1::Diagnostic {
                    code: "SANDBOX_045".to_owned(),
                    why: "this stand-in computer has no KVM".to_owned(),
                    ..v1::Diagnostic::default()
                }];
            }
        }
    }
    drop(state);
    Ok(status)
}

/// Der Dienst vor dem gRPC-Server: mit `refuse_onboarding` antwortet
/// `Onboarding` mit `UNIMPLEMENTED`, wie ein Dienst, der die RPC nicht kennt;
/// alles andere geht unverändert durch.
#[derive(Clone)]
pub struct Gate<S> {
    /// Der Dienst.
    pub inner: S,
    /// Ob `Onboarding` fehlt.
    pub refuse_onboarding: bool,
}

/// Der Pfad der RPC auf der Leitung.
const ONBOARDING_PATH: &str = "/humanitl.v1.Humanitl/Onboarding";

impl<S, B> tonic::codegen::Service<tonic::codegen::http::Request<B>> for Gate<S>
where
    S: tonic::codegen::Service<
            tonic::codegen::http::Request<B>,
            Response = tonic::codegen::http::Response<tonic::body::Body>,
            Error = std::convert::Infallible,
            Future = tonic::codegen::BoxFuture<
                tonic::codegen::http::Response<tonic::body::Body>,
                std::convert::Infallible,
            >,
        >,
{
    type Response = tonic::codegen::http::Response<tonic::body::Body>;
    type Error = std::convert::Infallible;
    type Future = tonic::codegen::BoxFuture<Self::Response, Self::Error>;

    fn poll_ready(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: tonic::codegen::http::Request<B>) -> Self::Future {
        if self.refuse_onboarding && request.uri().path() == ONBOARDING_PATH {
            return Box::pin(async {
                Ok(tonic::Status::unimplemented("Onboarding is not known here").into_http())
            });
        }
        self.inner.call(request)
    }
}

impl<S: tonic::server::NamedService> tonic::server::NamedService for Gate<S> {
    const NAME: &'static str = S::NAME;
}
