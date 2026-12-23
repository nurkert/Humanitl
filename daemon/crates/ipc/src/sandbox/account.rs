//! Anmeldung, Konfigurationslauf und Rückschrift der Zugangsdatei im Daemon
//! (HUM-520, ADR-0023 Punkte 4, 5 und 7).
//!
//! - **Anmeldung und Konfigurationslauf** sind Wartungsläufe wie Installation
//!   und Update ([`super::maintenance`]), aber mit dem Programm des Depots
//!   und einer schreibbaren Kopie seiner Konfiguration
//!   ([`humanitl_sandbox::agent::depot::account`]). Nach einer Anmeldung
//!   geht nur die vom Wächter geprüfte Zugangsdatei ins Depot; nach einem
//!   Konfigurationslauf wartet die Änderung im Zustand `confirm` auf die
//!   Bestätigung des Menschen.
//! - **URLs einer Anmeldung.** Die Ausgabe des Laufs geht auf dem Weg zum
//!   Terminal an einem Leser vorbei, der die URLs sammelt; offen dürfen
//!   Clients nur die zu den Anmeldehosts des Adapters (`openable`).
//! - **Callback.** Eine eingefügte URL wird geprüft und im Lauf mit einem
//!   Prozess an `127.0.0.1` zugestellt, nie über einen weitergeleiteten Port,
//!   und nur, wenn das Backend der Sandbox ein eigenes Loopback gibt.
//! - **Rückschrift aus jeder Sitzung.** Startet eine Sitzung einen Agenten
//!   aus dem Depot, beobachtet der Wächter die eine Zugangsdatei ihrer Kopie
//!   ([`humanitl_sandbox::agent::depot::writeback`]), außer
//!   `agents.<id>.credential_writeback = false`. Jedes Ergebnis geht über den
//!   Kanal der Sandbox-Meldungen ins Audit-Log, mit den SHA-256 alt und neu,
//!   nie dem Inhalt; eine Ablehnung steht bis zur nächsten Übernahme im
//!   Status des Agenten.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use humanitl_config::Config;
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, SandboxNotice, Severity};
use humanitl_sandbox::agent::depot::account::{self, AgentRun, ConfigChange};
use humanitl_sandbox::agent::depot::credential::{Refused, Taken};
use humanitl_sandbox::agent::depot::login_url::{self, RejectionScan};
use humanitl_sandbox::agent::depot::sign_in::{Caught, KeptNote, TokenCatcher};
use humanitl_sandbox::agent::depot::writeback::{Outcome, Writeback};
use humanitl_sandbox::agent::depot::{
    Depot, KnownAgent, LoginRecipe, MaintenanceTask, SignInRejection, TokenSignIn,
};
use humanitl_sandbox::{OutputChunk, SandboxHandle};

use super::maintenance::{
    Job, RunShape, STATE_CONFIRM, STATE_DONE, STATE_FAILED, STATE_RUNNING, Staged,
};
use super::{Inner, SandboxService, joined_failed, lock};
use crate::session::SessionRequest;
use crate::{convert, v1};

/// Wie viel Ausgabe einer Anmeldung der Leser der URLs zurückhält.
const LOGIN_TEXT_CAP: usize = 64 * 1024;

/// Wie lange die Ausgabe einer Anmeldung mit Token still sein muss, bevor
/// der Fänger einen zurückgehaltenen Anfang des Präfixes weitergibt
/// (GitHub #191).
const HELD_QUIET: std::time::Duration = std::time::Duration::from_millis(200);

/// Wie lange das Zustellen eines Callbacks höchstens dauert.
const DELIVERY_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Die abgelehnten Rückschriften je Agent, bis zur nächsten Übernahme.
pub(super) type Refusals = Arc<Mutex<BTreeMap<String, Diagnostic>>>;

/// Die URLs, die ein Anmeldelauf bisher ausgab.
pub(super) type LoginUrls = Arc<Mutex<Vec<v1::AgentLoginUrl>>>;

/// Der Gerätecode, den ein Anmeldelauf bisher ausgab (GitHub #236), auch
/// bevor sein Eintrag steht.
pub(super) type DeviceCodeSlot = Arc<Mutex<Option<v1::AgentDeviceCode>>>;

/// Die letzte Ablehnung eines eingefügten Codes in einem Anmeldelauf
/// (GitHub #268), auch bevor sein Eintrag steht.
pub(super) type RejectionSlot = Arc<Mutex<Option<v1::AgentSignInRejection>>>;

/// Was der Leser einer Anmeldung sammelt: ihre URLs, ihren Gerätecode und
/// die letzte Ablehnung eines Codes.
pub(super) struct LoginReading {
    pub(super) urls: LoginUrls,
    pub(super) device_code: DeviceCodeSlot,
    pub(super) rejection: RejectionSlot,
}

/// Was eine Anmeldung mit Token ausgab (GitHub #191): gesetzt vom Leser,
/// sobald die Ausgabe zu Ende ist, bevor er seinen Sender fallen lässt.
pub(super) type CaughtSlot = Arc<Mutex<Option<Caught>>>;

impl SandboxService {
    /// Stellt eine eingefügte Callback-URL in den laufenden Anmeldelauf von
    /// `agent` zu (HUM-520 Punkt 2).
    ///
    /// # Errors
    ///
    /// `AGENT_014` ohne laufenden Anmeldelauf dieses Agenten, ohne Callback
    /// des Adapters, auf einem Backend ohne eigenes Loopback, für eine andere
    /// URL als den Callback, oder wenn das Zustellen scheitert.
    pub async fn deliver_callback(&self, agent: &str, url: &str) -> Result<(), Diagnostic> {
        let inner = Arc::clone(&self.inner);
        let agent = agent.trim().to_owned();
        let url = url.to_owned();
        tokio::task::spawn_blocking(move || inner.deliver_callback(&agent, &url))
            .await
            .map_err(|error| joined_failed(&error))?
    }

    /// Die abgelehnten Rückschriften je Agent seit der letzten Übernahme.
    #[must_use]
    pub fn writeback_refusals(&self) -> BTreeMap<String, Diagnostic> {
        lock(&self.inner.writeback_refusals).clone()
    }

    /// Hält fest, dass die wartende Konfiguration von `agent` übernommen
    /// (`accepted`) oder verworfen ist; `waited` sagt, ob vor der
    /// Entscheidung ein Vorschlag auf der Platte lag. Siehe `decide_slot`.
    pub fn config_decided(&self, agent: &str, accepted: bool, waited: bool) {
        decide_slot(&mut lock(&self.inner.maintenance), agent, accepted, waited);
    }
}

/// Der Gerätecode einer Anmeldung, wie der Status ihn nennt (GitHub #236);
/// bereinigt und maskiert wird er beim Lesen des Status.
fn device_code_to_proto(found: login_url::DeviceCode) -> v1::AgentDeviceCode {
    v1::AgentDeviceCode {
        code: found.code,
        address: found.address.map(|url| v1::AgentLoginUrl {
            url: url.url,
            openable: url.openable,
        }),
    }
}

/// Hält eine Ablehnung fest, die der Leser einer Anmeldung fand (GitHub
/// #268): Grund und nächsten Schritt aus der Erklärung des Adapters, und
/// den Zähler um eins höher als bei der Ablehnung davor.
fn counted(slot: &RejectionSlot, found: &SignInRejection) -> v1::AgentSignInRejection {
    let mut last = lock(slot);
    let count = last
        .as_ref()
        .map_or(0, |before| before.count)
        .saturating_add(1);
    let now = v1::AgentSignInRejection {
        reason: found.reason.as_str().to_owned(),
        next: found.next.as_str().to_owned(),
        count,
    };
    *last = Some(now.clone());
    now
}

/// Der Eintrag eines Agenten nach Übernehmen oder Verwerfen (HUM-521): ein
/// wartender Lauf steht danach auf `done` oder `discarded`. Lag der
/// Vorschlag nur auf der Platte (nach einem Neustart), ersetzt das Ergebnis
/// einen beendeten Lauf im Speicher, etwa ein späteres Update, statt dessen
/// Ergebnis stehen zu lassen. Ein laufender Lauf bleibt, wie er ist.
pub(super) fn decide_slot(
    runs: &mut BTreeMap<String, v1::AgentMaintenance>,
    agent: &str,
    accepted: bool,
    waited: bool,
) {
    let state = if accepted {
        STATE_DONE
    } else {
        crate::agents::DISCARDED
    };
    let agent = agent.trim();
    match runs.get_mut(agent) {
        Some(run) if run.state == STATE_CONFIRM => state.clone_into(&mut run.state),
        Some(run) if run.state == STATE_RUNNING => {}
        _ if waited => {
            runs.insert(
                agent.to_owned(),
                v1::AgentMaintenance {
                    task: MaintenanceTask::Config.as_str().to_owned(),
                    state: state.to_owned(),
                    ..v1::AgentMaintenance::default()
                },
            );
        }
        _ => {}
    }
}

impl Inner {
    /// Bereitet eine Anmeldung oder einen Konfigurationslauf vor.
    pub(super) fn stage_agent(
        &self,
        entry: &'static KnownAgent,
        task: MaintenanceTask,
    ) -> Result<Staged, Diagnostic> {
        // Ein Anmelde- oder Konfigurationslauf schreibt die Zugangsdatei ins
        // Depot: erst muss das Depot so verschlüsselt sein, wie
        // `config.toml` sagt, sonst läuft er nicht (HUM-523, Review).
        humanitl_sandbox::agent::depot::seal::reconcile(&self.paths, &self.credential_keys)?;
        let config = self
            .resolver
            .resolve(&SessionRequest::default())
            .map(|resolved| resolved.config)?;
        // The run starts the agent itself, on the Node.js a session finds
        // (GitHub #307). Without an installed version `prepare` says so.
        let depot = humanitl_sandbox::agent::depot::Depot::of(&self.paths, entry.id);
        if let Ok(installed) = depot.installed()
            && let Some(programs) =
                crate::agent_install::configured_session_search(&self.paths, &config)
            && let Some(found) = humanitl_sandbox::agent::depot::node_gate::installed_finding(
                entry,
                &depot,
                &installed.version,
                &programs,
            )
        {
            return Err(found);
        }
        let run = account::prepare(
            &self.paths,
            entry,
            task,
            self.session,
            Some(self.credential_keys.clone()),
        )?;
        if run.token_form().is_some() {
            sign_in_allowed(&config, entry)?;
        }
        let mut prepared = self.run_session(
            &config,
            &RunShape {
                home: run.home(),
                agent: run.agent(),
                command: run.command(),
                env: run.env(),
                mount: Some(run.mount()),
            },
        )?;
        // A sign-in that prints a token gets a terminal wide enough for any
        // token of its form, fixed for the run, so no wrap cuts it
        // (GitHub #191).
        prepared.fixed_terminal = run
            .token_form()
            .map(|form| (form.terminal_columns(), super::DEFAULT_TERMINAL_SIZE.1));
        let rules = self.apply_run_rules(&config, run.session_rules())?;
        Ok(Staged {
            job: Job::Agent(Box::new(run)),
            prepared,
            rules,
            ended_early: Arc::default(),
        })
    }

    /// Ein Leser zwischen Lauf und Terminal, der die URLs einer Anmeldung
    /// sammelt. Zurück kommen der Sender für den Start und die gesammelten
    /// URLs; der Leser trägt sie auch in den laufenden Lauf ein.
    pub(super) fn read_login_urls(
        self: &Arc<Self>,
        login: &LoginRecipe,
        forward: std::sync::mpsc::Sender<OutputChunk>,
    ) -> (std::sync::mpsc::Sender<OutputChunk>, LoginReading) {
        // Der Faden braucht eine eigene Kopie der Erklärung.
        let login = *login;
        let (tx, rx) = std::sync::mpsc::channel::<OutputChunk>();
        let urls: LoginUrls = Arc::new(Mutex::new(Vec::new()));
        let found = Arc::clone(&urls);
        let device_code: DeviceCodeSlot = Arc::new(Mutex::new(None));
        let code_found = Arc::clone(&device_code);
        let rejection: RejectionSlot = Arc::new(Mutex::new(None));
        let rejection_found = Arc::clone(&rejection);
        let inner = Arc::clone(self);
        let agent_of_run = |runs: &BTreeMap<String, v1::AgentMaintenance>| {
            runs.iter()
                .find(|(_, run)| {
                    run.state == STATE_RUNNING && run.task == MaintenanceTask::Login.as_str()
                })
                .map(|(agent, _)| agent.clone())
        };
        let spawned = std::thread::Builder::new()
            .name("login-urls".to_owned())
            .spawn(move || {
                let mut text = String::new();
                let mut scan = RejectionScan::new();
                for chunk in rx {
                    let piece = String::from_utf8_lossy(&chunk.bytes);
                    // A line with which the agent rejected a pasted code
                    // (GitHub #268): only its reason and the count go on,
                    // never the line or the code.
                    let rejected = scan
                        .feed(&piece, &login)
                        .map(|found| counted(&rejection_found, found));
                    text.push_str(&piece);
                    if text.len() > LOGIN_TEXT_CAP {
                        let mut cut = text.len() - LOGIN_TEXT_CAP;
                        while !text.is_char_boundary(cut) {
                            cut += 1;
                        }
                        text.drain(..cut);
                    }
                    let now: Vec<v1::AgentLoginUrl> = login_url::login_urls(&text, &login)
                        .into_iter()
                        .map(|url| v1::AgentLoginUrl {
                            url: url.url,
                            openable: url.openable,
                        })
                        .collect();
                    {
                        let mut seen = lock(&found);
                        for url in now {
                            if !seen.iter().any(|known| known.url == url.url) {
                                seen.push(url);
                            }
                        }
                    }
                    let snapshot = lock(&found).clone();
                    // The one-time code of a device flow (GitHub #236), once
                    // printed; a later code replaces it, and none that fell
                    // out of the window takes it away. Never logged.
                    let code = login_url::device_code(&text, &login).map(device_code_to_proto);
                    if code.is_some() {
                        lock(&code_found).clone_from(&code);
                    }
                    {
                        let mut runs = lock(&inner.maintenance);
                        if let Some(agent) = agent_of_run(&runs)
                            && let Some(run) = runs.get_mut(&agent)
                        {
                            run.login_urls = snapshot;
                            if code.is_some() {
                                run.device_code = code;
                            }
                            if rejected.is_some() {
                                run.sign_in_rejection = rejected;
                            }
                        }
                    }
                    if forward.send(chunk).is_err() {
                        // Nobody reads the terminal any more; the URLs are
                        // still collected.
                    }
                }
            });
        drop(spawned);
        (
            tx,
            LoginReading {
                urls,
                device_code,
                rejection,
            },
        )
    }

    /// Der Fänger des Tokens einer Anmeldung, die in einem endet
    /// (GitHub #191), als erster Leser der Ausgabe: Jedes Stück geht mit
    /// maskiertem Token weiter, an alle späteren Leser, das Terminal und
    /// seinen Ring. Das Token bleibt im Speicher des Fängers, bis der Lauf
    /// zu Ende ist. Für jeden anderen Lauf geht die Ausgabe unverändert
    /// durch, und `None` kommt zurück.
    ///
    /// # Errors
    ///
    /// `AGENT_014`, wenn sich der Faden nicht anlegen lässt: Ohne ihn liefe
    /// das Token unmaskiert ins Terminal, also startet der Lauf nicht; die
    /// Regeln des Laufs gehen dann wieder hinaus.
    pub(super) fn catch_sign_in(
        &self,
        staged: &Staged,
        forward: std::sync::mpsc::Sender<OutputChunk>,
    ) -> Result<(std::sync::mpsc::Sender<OutputChunk>, Option<CaughtSlot>), Diagnostic> {
        let Job::Agent(run) = &staged.job else {
            return Ok((forward, None));
        };
        let Some(form) = run.token_form() else {
            return Ok((forward, None));
        };
        let agent = run.agent().id;
        catch_tokens(form, forward)
            .map(|(tx, slot)| (tx, Some(slot)))
            .map_err(|error| {
                self.unwind_rules(staged);
                account::login_failed(
                    run.agent(),
                    &run.recipe(),
                    &format!(
                        "the reader that masks the token of {agent} in the login run's output could \
                         not start ({error}), so the sign-in did not start"
                    ),
                    true,
                )
            })
    }

    /// Was eine Anmeldung auf dem Weg zum Terminal braucht: den Sender für
    /// den Start (an einem Leser der URLs vorbei), die gesammelten URLs und ob
    /// ein Client das Feld zum Einfügen der Callback-URL zeigt. Für jeden
    /// anderen Lauf geht die Ausgabe unverändert durch.
    pub(super) fn login_output(
        self: &Arc<Self>,
        staged: &Staged,
        output: std::sync::mpsc::Sender<OutputChunk>,
    ) -> (
        std::sync::mpsc::Sender<OutputChunk>,
        Option<LoginReading>,
        bool,
    ) {
        let Job::Agent(run) = &staged.job else {
            return (output, None, false);
        };
        let Some(login) = run.login() else {
            return (output, None, false);
        };
        let paste =
            login_url::callback_offered(Some(login), staged.prepared.backend.own_loopback());
        let (tx, reading) = self.read_login_urls(login, output);
        (tx, Some(reading), paste)
    }

    /// Übernimmt das Ergebnis einer Anmeldung oder eines Konfigurationslaufs.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn finish_agent_run(
        self: &Arc<Self>,
        run: AgentRun,
        succeeded: bool,
        own_loopback: bool,
        mut outcome: v1::AgentMaintenance,
        warnings: &[Diagnostic],
        mut found: Vec<v1::Diagnostic>,
        caught: Option<CaughtSlot>,
    ) -> v1::AgentMaintenance {
        let agent = run.agent().id;
        if let Some(current) = lock(&self.maintenance).get(agent) {
            outcome.login_urls.clone_from(&current.login_urls);
            outcome.callback_paste = false;
            outcome
                .sign_in_rejection
                .clone_from(&current.sign_in_rejection);
        }
        let store = self.keys.clone();
        let result = tokio::task::spawn_blocking(move || {
            take_over(run, succeeded, own_loopback, caught.as_ref(), &store)
        })
        .await;
        let finished = match result {
            Ok(finished) => finished,
            Err(error) => {
                found.insert(0, convert::diagnostic_to_proto(&joined_failed(&error)));
                STATE_FAILED.clone_into(&mut outcome.state);
                outcome.diagnostics = found;
                return outcome;
            }
        };
        let warned = || warnings.iter().map(convert::diagnostic_to_proto);
        match finished {
            Finished::Token(kept) => {
                self.token_outcome(agent, *kept, &mut outcome, warnings, found);
            }
            Finished::Login(login) => match *login {
                Ok(done) => {
                    self.report_writeback(agent, &Ok(done.taken));
                    STATE_DONE.clone_into(&mut outcome.state);
                    outcome.diagnostics = warned().collect();
                    tracing::info!(
                        session = %self.session,
                        agent,
                        named = ?done.named,
                        "a login into the agent depot was taken over"
                    );
                }
                Err(failed) => {
                    if let Some(refused) = failed.refused {
                        self.report_writeback(agent, &Err(refused));
                    }
                    if let Some(stored) = failed.stored {
                        self.report_writeback(agent, &Ok(stored));
                    }
                    if let Some(restored) = failed.restored {
                        self.report_writeback(agent, &Ok(restored));
                    }
                    found.insert(0, convert::diagnostic_to_proto(&failed.found));
                    found.extend(warned());
                    STATE_FAILED.clone_into(&mut outcome.state);
                    outcome.diagnostics = found;
                }
            },
            Finished::Config(config) => match *config {
                Ok(proposal) => {
                    if let Some(credential) = &proposal.credential {
                        self.report_writeback(agent, credential);
                    }
                    if proposal.changes.is_empty() {
                        STATE_DONE
                    } else {
                        STATE_CONFIRM
                    }
                    .clone_into(&mut outcome.state);
                    put_config_changes(&mut outcome, &self.paths, agent, &proposal.changes);
                    outcome.diagnostics = warned().collect();
                }
                Err(refused) => {
                    found.insert(0, convert::diagnostic_to_proto(&refused));
                    found.extend(warned());
                    STATE_FAILED.clone_into(&mut outcome.state);
                    outcome.diagnostics = found;
                }
            },
        }
        // A sign-in that went through has no rejection left to show
        // (GitHub #268).
        if outcome.state == STATE_DONE {
            outcome.sign_in_rejection = None;
        }
        outcome
    }

    /// Das Ergebnis einer Anmeldung, die in einem Token endet (GitHub #191):
    /// `done` mit dem Hinweis, wo es liegt, oder `failed` mit der Ursache.
    /// Weder der Status noch das Log tragen das Token.
    fn token_outcome(
        &self,
        agent: &str,
        kept: Result<KeptNote, Diagnostic>,
        outcome: &mut v1::AgentMaintenance,
        warnings: &[Diagnostic],
        mut found: Vec<v1::Diagnostic>,
    ) {
        let warned = warnings.iter().map(convert::diagnostic_to_proto);
        match kept {
            Ok(note) => {
                STATE_DONE.clone_into(&mut outcome.state);
                outcome.diagnostics = note
                    .iter()
                    .map(convert::diagnostic_to_proto)
                    .chain(warned)
                    .collect();
                tracing::info!(
                    session = %self.session,
                    agent,
                    "the token of a sign-in was stored in the keyring"
                );
            }
            Err(refused) => {
                tracing::warn!(
                    session = %self.session,
                    agent,
                    code = %refused.code.as_str(),
                    "the token of a sign-in was not stored"
                );
                found.insert(0, convert::diagnostic_to_proto(&refused));
                found.extend(warned);
                STATE_FAILED.clone_into(&mut outcome.state);
                outcome.diagnostics = found;
            }
        }
    }

    /// Meldet ein Ergebnis des Wächters ins Audit-Log und in den Status.
    pub(super) fn report_writeback(&self, agent: &str, result: &Result<Taken, Refused>) {
        report(
            self.sandbox_notices.as_ref(),
            &self.writeback_refusals,
            agent,
            result,
        );
    }

    /// Die Beobachtung der Zugangsdatei für eine Sitzung mit `agent` aus dem
    /// Depot; `None`, wenn `agents.<id>.credential_writeback = false` ist
    /// oder der Adapter kein Format der Zugangsdatei angibt.
    pub(super) fn writeback_for(&self, config: &Config, agent: &str) -> Option<Writeback> {
        let enabled = config
            .agents
            .settings(agent)
            .is_none_or(|settings| settings.credential_writeback);
        if !enabled {
            return None;
        }
        let recipe = self.depot_agent(agent)?.recipe?;
        let notices = self.sandbox_notices.clone();
        let refusals = Arc::clone(&self.writeback_refusals);
        Writeback::for_agent(
            Depot::of(&self.paths, agent),
            &recipe,
            self.session,
            Arc::new(move |outcome: &Outcome| {
                report(notices.as_ref(), &refusals, &outcome.agent, &outcome.result);
            }),
            Some(self.credential_keys.clone()),
        )
    }

    /// Ein Agent des Depots, wie dieser Dienst ihn kennt
    /// ([`super::SandboxPorts::depot_agents`]).
    fn depot_agent(&self, agent: &str) -> Option<&'static KnownAgent> {
        self.depot_agents.iter().find(|known| known.id == agent)
    }

    /// Siehe [`SandboxService::deliver_callback`]. Blockiert.
    fn deliver_callback(&self, agent: &str, url: &str) -> Result<(), Diagnostic> {
        let refused = |why: String| {
            Diagnostic::builder(codes::AGENT_014, Severity::Error)
                .why(why)
                .fix(FixAction::CopyCommand(format!(
                    "humanitl agents login {agent}"
                )))
                .build()
        };
        let run = lock(&self.maintenance).get(agent).cloned().ok_or_else(|| {
            refused(format!(
                "no login run of {agent:?} runs in this background service"
            ))
        })?;
        if run.task != MaintenanceTask::Login.as_str() || run.state != STATE_RUNNING {
            return Err(refused(format!(
                "no login run of {agent} runs in this background service; the last maintenance run is a {} run in \
                 state {}",
                run.task, run.state
            )));
        }
        let callback = self
            .depot_agent(agent)
            .and_then(|known| known.recipe)
            .and_then(|recipe| recipe.login_run)
            .and_then(|login| login.callback)
            .ok_or_else(|| {
                refused(format!(
                    "the adapter of {agent} waits for no callback; its login runs without one"
                ))
            })?;
        if !run.callback_paste {
            return Err(refused(
                "the backend of this login run shares the host's loopback (Seatbelt); only the \
                 device flow works there, and no callback is delivered"
                    .to_owned(),
            ));
        }
        let inside = login_url::check_callback(url, &callback)?;
        let handle: Arc<SandboxHandle> = lock(&self.running)
            .as_ref()
            .filter(|running| running.handle.id.to_string() == run.sandbox_id)
            .map(|running| Arc::clone(&running.handle))
            .ok_or_else(|| refused("the login run has ended".to_owned()))?;
        let shell = handle.open_shell(&login_url::delivery_command(&inside), 80, 24)?;
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("login-callback".to_owned())
            .spawn(move || {
                let mut output = Vec::new();
                let code = shell.pump(|bytes| {
                    if output.len() < 4096 {
                        output.extend_from_slice(bytes);
                    }
                });
                let _ = done_tx.send((code, output));
            });
        if spawned.is_err() {
            return Err(refused("no thread to deliver the callback".to_owned()));
        }
        match done_rx.recv_timeout(DELIVERY_WAIT) {
            Ok((0, _)) => {
                tracing::info!(session = %self.session, agent, "a login callback was delivered");
                Ok(())
            }
            Ok((code, output)) => Err(refused(format!(
                "the callback did not reach the agent inside the login run (curl ended with \
                 {code}: {})",
                String::from_utf8_lossy(&output).trim()
            ))),
            Err(_) => Err(refused(format!(
                "the callback was not delivered within {} s",
                DELIVERY_WAIT.as_secs()
            ))),
        }
    }
}

/// Der Faden, der die Tokens der Form `form` aus der Ausgabe fängt
/// (GitHub #191): Jedes Stück geht maskiert an `forward`; am Ende der
/// Ausgabe steht, was er fing, in der zurückgegebenen Ablage, bevor er
/// `forward` fallen lässt. Wer die Ausgabe zu Ende gelesen hat, findet es
/// also dort.
///
/// # Errors
///
/// Der Fehler beim Anlegen des Fadens.
pub(super) fn catch_tokens(
    form: TokenSignIn,
    forward: std::sync::mpsc::Sender<OutputChunk>,
) -> std::io::Result<(std::sync::mpsc::Sender<OutputChunk>, CaughtSlot)> {
    let (tx, rx) = std::sync::mpsc::channel::<OutputChunk>();
    let slot: CaughtSlot = Arc::new(Mutex::new(None));
    let into = Arc::clone(&slot);
    std::thread::Builder::new()
        .name("sign-in-token".to_owned())
        .spawn(move || {
            let mut catcher = TokenCatcher::new(form);
            let mut stream = humanitl_sandbox::OutputStream::Stdout;
            loop {
                let shown = match rx.recv_timeout(HELD_QUIET) {
                    Ok(chunk) => {
                        stream = chunk.stream;
                        catcher.push(&chunk.bytes)
                    }
                    // Quiet for a moment: a held start of the prefix (a
                    // prompt ending in `s` or `sk-`) goes out.
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => catcher.flush_held(),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                };
                if !shown.is_empty() {
                    // Nobody reads the terminal any more: the token is still
                    // caught.
                    let _ = forward.send(OutputChunk {
                        stream,
                        bytes: shown,
                    });
                }
            }
            let (rest, caught) = catcher.finish();
            if !rest.is_empty() {
                let _ = forward.send(OutputChunk {
                    stream,
                    bytes: rest,
                });
            }
            // Before the sender goes: whoever read the output to its end
            // finds what was caught.
            *lock(&into) = Some(caught);
            drop(forward);
        })?;
    Ok((tx, slot))
}

/// Übernimmt eine Anmeldung oder einen Konfigurationslauf; blockiert.
/// Eine Anmeldung, die in einem Token endet, behält das Token aus `caught`
/// (GitHub #191), keine Zugangsdatei geht zurück.
fn take_over(
    run: AgentRun,
    succeeded: bool,
    own_loopback: bool,
    caught: Option<&CaughtSlot>,
    store: &humanitl_config::secret::KeyStore,
) -> Finished {
    match (run.task(), caught) {
        (MaintenanceTask::Login, Some(caught)) if run.token_form().is_some() => {
            let caught = lock(caught).take().unwrap_or_default();
            Finished::Token(Box::new(run.commit_token(
                succeeded,
                own_loopback,
                &caught,
                store,
                std::time::SystemTime::now(),
            )))
        }
        (MaintenanceTask::Login, _) => {
            Finished::Login(Box::new(run.commit_login(succeeded, own_loopback)))
        }
        _ => Finished::Config(Box::new(run.finish_config(succeeded))),
    }
}

/// Was nach einem Lauf des Agenten feststeht.
enum Finished {
    Token(Box<Result<KeptNote, Diagnostic>>),
    Login(Box<Result<account::LoginDone, account::LoginFailed>>),
    Config(Box<Result<account::ConfigProposal, Diagnostic>>),
}

/// Ein Ergebnis des Wächters: ins Audit-Log über den Kanal der
/// Sandbox-Meldungen, eine Ablehnung in den Status, eine Übernahme löscht sie.
fn report(
    notices: Option<&humanitl_core::SandboxNoticeSink>,
    refusals: &Refusals,
    agent: &str,
    result: &Result<Taken, Refused>,
) {
    let notice = match result {
        Ok(Taken::Nothing) => return,
        Ok(Taken::Stored {
            old, new, warning, ..
        }) => {
            lock(refusals).remove(agent);
            if let Some(warning) = warning {
                tracing::warn!(agent, %warning, "the credential file is in place, but not synced");
            }
            tracing::info!(agent, sha256_old = ?old, sha256_new = %new, "the credential file went back into the depot");
            SandboxNotice::CredentialWriteback {
                agent: agent.to_owned(),
                accepted: true,
                code: None,
                sha256_old: old.clone(),
                // Empty when a failed login removed its new file again.
                sha256_new: (!new.is_empty()).then(|| new.clone()),
            }
        }
        Err(refused) => {
            lock(refusals).insert(agent.to_owned(), refused.found.clone());
            tracing::warn!(agent, code = %refused.found.code.as_str(), why = %refused.found.why, "the credential file was not taken back");
            SandboxNotice::CredentialWriteback {
                agent: agent.to_owned(),
                accepted: false,
                code: Some(refused.found.code.as_str().to_owned()),
                sha256_old: refused.old.clone(),
                sha256_new: refused.new.clone(),
            }
        }
    };
    if let Some(notices) = notices {
        notices.report(notice);
    }
}

/// Eine Änderung der Konfiguration im Protokoll.
pub(crate) fn config_change_to_proto(change: &ConfigChange) -> v1::AgentConfigChange {
    v1::AgentConfigChange {
        path: change.path.clone(),
        change: change.change.as_str().to_owned(),
        keys: change.keys.clone(),
        command_keys: change.command_keys.clone(),
        keys_omitted: u32::try_from(change.omitted).unwrap_or(u32::MAX),
        unchecked: change
            .unchecked
            .map_or_else(String::new, |why| why.as_str().to_owned()),
        command_keys_omitted: u32::try_from(change.commands_omitted).unwrap_or(u32::MAX),
    }
}

/// Trägt die wartenden Änderungen in den Eintrag eines Laufs: die Liste, ihr
/// Kennzeichen, mit dem eine Zustimmung sie nennt, und den Ordner, in dem die
/// Dateien warten.
pub(crate) fn put_config_changes(
    run: &mut v1::AgentMaintenance,
    paths: &humanitl_config::Paths,
    agent: &str,
    changes: &account::ConfigChanges,
) {
    run.config_changes = changes.files.iter().map(config_change_to_proto).collect();
    if changes.is_empty() {
        return;
    }
    run.config_proposal.clone_from(&changes.id);
    run.config_dir = account::pending_dir(paths, agent).display().to_string();
    run.config_changes_omitted = config_omitted_to_proto(changes.omitted);
}

/// Was eine zu lange Liste auslässt, im Protokoll; `None`, wenn sie
/// vollständig ist.
pub(crate) fn config_omitted_to_proto(omitted: account::Omitted) -> Option<v1::AgentConfigOmitted> {
    let count = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
    (omitted.files > 0).then(|| v1::AgentConfigOmitted {
        files: count(omitted.files),
        command_files: count(omitted.command_files),
        command_keys: count(omitted.command_keys),
        unchecked: count(omitted.unchecked),
    })
}

/// Ob eine Anmeldung mit Token hier laufen darf (GitHub #191): Eine
/// Firmenvorgabe gilt für sie wie für jede Sitzung. Unter `llm.cloud =
/// "block"` entstünde ein Zugang für Inferenz außerhalb dieses Rechners
/// (`LLM_014`).
///
/// Eine Sperre der Quelle verbietet die Anmeldung nicht: Sie hält den Agenten
/// immer in der isolierten Installation, nie auf diesem Rechner
/// ([`humanitl_config::agents::SourceLock::lock`] lehnt `host` mit
/// `AGENT_010` ab, und [`humanitl_config::agents::effective_source`] gibt
/// unter einer Sperre immer `depot`). Der Zweig, der unter einer Sperre auf
/// `host` ablehnte, war nicht erreichbar und ist mit #258 entfallen.
fn sign_in_allowed(config: &Config, entry: &KnownAgent) -> Result<(), Diagnostic> {
    if config.llm.cloud == humanitl_config::LlmCloud::Block {
        return Err(Diagnostic::builder(codes::LLM_014, Severity::Error)
            .why(format!(
                "llm.cloud = \"block\" keeps inference on this machine and the own network, \
                 and the sign-in of {} with a subscription is a credential for inference at \
                 its vendor, so it does not start",
                entry.display_name
            ))
            .build());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// #258: Eine Anmeldung läuft, solange `llm.cloud` nicht `block` ist;
    /// darunter lehnt sie `LLM_014` ab und nennt den Agenten.
    ///
    /// Mutationsbeweis: Ohne die Prüfung von `llm.cloud` in
    /// [`sign_in_allowed`] ist dieser Test rot.
    #[test]
    fn a_sign_in_runs_unless_cloud_inference_is_blocked() {
        let entry = humanitl_sandbox::agent::depot::recipe::known("claude").unwrap();
        let mut config = Config::default();
        assert!(sign_in_allowed(&config, entry).is_ok());

        config.llm.cloud = humanitl_config::LlmCloud::Block;
        let refused = sign_in_allowed(&config, entry).unwrap_err();
        assert_eq!(refused.code, codes::LLM_014);
        assert!(refused.why.contains(entry.display_name), "{}", refused.why);
    }

    /// #258: Eine Sperre der Quelle hält jeden Agenten in der isolierten
    /// Installation, auch wenn `config.toml` ihn auf diesem Rechner sucht,
    /// und eine Sperre auf `host` gibt es nicht. Darum fehlt
    /// [`sign_in_allowed`] der frühere Zweig, der unter einer Sperre auf
    /// `host` die Anmeldung ablehnte: Er war nicht erreichbar.
    ///
    /// Mutationsbeweis: Gäbe `effective_source` unter einer Sperre die Quelle
    /// aus `config.toml` zurück, oder nähme `SourceLock::lock` auch `host`,
    /// wäre dieser Test rot.
    #[test]
    fn a_source_lock_never_points_a_sign_in_at_this_computer() {
        use humanitl_config::agents::{AgentSource, LockScope, SourceLock, effective_source};

        let config = Config::default();
        assert_eq!(config.agents.source, AgentSource::Host);
        let lock = SourceLock::none()
            .lock(
                LockScope::All,
                AgentSource::Depot,
                "/etc/humanitl/policy.toml",
            )
            .unwrap();
        for entry in humanitl_sandbox::agent::depot::recipe::known_agents() {
            let source = effective_source(entry.id, &config, &lock);
            assert!(source.locked.is_some(), "{}", entry.id);
            assert!(source.is_depot(), "{}: a lock means depot", entry.id);
        }

        for scope in [LockScope::All, LockScope::Agent("claude".to_owned())] {
            let refused = SourceLock::none()
                .lock(scope, AgentSource::Host, "/etc/humanitl/policy.toml")
                .unwrap_err();
            assert_eq!(refused.code, codes::AGENT_010);
        }
    }

    fn run(task: &str, state: &str) -> v1::AgentMaintenance {
        v1::AgentMaintenance {
            sandbox_id: "s1".to_owned(),
            task: task.to_owned(),
            state: state.to_owned(),
            version: "2.1.0".to_owned(),
            ..v1::AgentMaintenance::default()
        }
    }

    /// HUM-521 (Review): Nach einem Neustart wartet ein Vorschlag auf der
    /// Platte, im Speicher steht ein späteres Update. Die Entscheidung
    /// ersetzt dessen Ergebnis; ohne Vorschlag bleibt es.
    #[test]
    fn a_decision_on_a_disk_proposal_replaces_an_ended_run() {
        let mut runs = BTreeMap::from([("claude".to_owned(), run("update", STATE_DONE))]);
        decide_slot(&mut runs, "claude", true, true);
        assert_eq!(runs["claude"].task, "config");
        assert_eq!(runs["claude"].state, STATE_DONE);
        assert!(runs["claude"].version.is_empty());

        let mut runs = BTreeMap::from([("claude".to_owned(), run("update", STATE_DONE))]);
        decide_slot(&mut runs, "claude", false, true);
        assert_eq!(runs["claude"].task, "config");
        assert_eq!(runs["claude"].state, crate::agents::DISCARDED);

        let mut runs = BTreeMap::from([("claude".to_owned(), run("update", STATE_DONE))]);
        decide_slot(&mut runs, "claude", false, false);
        assert_eq!(
            runs["claude"].task, "update",
            "nothing waited, nothing replaced"
        );

        let mut runs = BTreeMap::from([("claude".to_owned(), run("config", STATE_CONFIRM))]);
        decide_slot(&mut runs, "claude", false, true);
        assert_eq!(runs["claude"].state, crate::agents::DISCARDED);
        assert_eq!(runs["claude"].sandbox_id, "s1");

        let mut runs = BTreeMap::from([("claude".to_owned(), run("login", STATE_RUNNING))]);
        decide_slot(&mut runs, "claude", true, true);
        assert_eq!(runs["claude"].state, STATE_RUNNING);
    }

    /// GitHub #191: Der Fänger liest vor jedem anderen Leser. Was er
    /// weitergibt, an das Terminal, seinen Ring und jede Aufzeichnung der
    /// Ausgabe, trägt das Token nur maskiert, auch zerteilt; was er fing,
    /// liegt in der Ablage, sobald die Ausgabe zu Ende gelesen ist.
    ///
    /// Mutationsbeweis: Ein Faden, der die Stücke unverändert weitergibt
    /// (`chunk.bytes` statt `shown`), ist hier rot.
    #[test]
    fn the_catcher_forwards_the_output_with_the_token_masked() {
        const TOKEN: &str = "sk-ant-oat01-StandIn_0123456789-abcdefghijKLMNOP";
        let (forward, terminal) = std::sync::mpsc::channel();
        let (tx, slot) = catch_tokens(
            humanitl_sandbox::agent::depot::recipe::CLAUDE_SETUP_TOKEN,
            forward,
        )
        .unwrap();
        let text = format!("Your token:\r\n{TOKEN}\r\n\r\nDone.\r\n");
        let (first, second) = text.as_bytes().split_at(30);
        for piece in [first, second] {
            tx.send(OutputChunk {
                stream: humanitl_sandbox::OutputStream::Stdout,
                bytes: piece.to_vec(),
            })
            .unwrap();
        }
        drop(tx);
        let seen: Vec<u8> = terminal.iter().flat_map(|chunk| chunk.bytes).collect();
        let seen = String::from_utf8(seen).unwrap();
        assert!(!seen.contains("StandIn"), "{seen}");
        assert!(seen.contains("sk-ant-oat01-•"), "{seen}");
        assert!(seen.ends_with("Done.\r\n"), "{seen}");
        let caught = lock(&slot).take().expect("caught before the end");
        assert_eq!(
            caught
                .token(&humanitl_sandbox::agent::depot::recipe::CLAUDE_SETUP_TOKEN)
                .unwrap()
                .expose(),
            TOKEN
        );
    }

    /// Jede Übernahme und jede Ablehnung geht als Meldung ins Audit-Log,
    /// mit den SHA-256 und nie dem Inhalt; eine Ablehnung steht im Status,
    /// bis eine Übernahme sie löscht.
    #[test]
    fn every_outcome_reaches_the_audit_channel_and_a_refusal_the_status() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let seen = Arc::clone(&seen);
            humanitl_core::SandboxNoticeSink::announcing(move |event| {
                if let humanitl_core::FlowEvent::Sandbox { notice, .. } = event {
                    seen.lock().unwrap().push(notice);
                }
            })
        };
        let refusals: Refusals = Arc::default();
        let refused = Refused {
            found: Diagnostic::builder(codes::AGENT_012, Severity::Warning)
                .why("no".to_owned())
                .build(),
            old: Some("aa".to_owned()),
            new: Some("bb".to_owned()),
        };
        report(Some(&sink), &refusals, "claude", &Err(refused));
        assert!(lock(&refusals).contains_key("claude"));
        report(Some(&sink), &refusals, "claude", &Ok(Taken::Nothing));
        report(
            Some(&sink),
            &refusals,
            "claude",
            &Ok(Taken::Stored {
                old: Some("aa".to_owned()),
                new: "cc".to_owned(),
                account: Some("someone".to_owned()),
                warning: None,
            }),
        );
        assert!(lock(&refusals).is_empty());
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(
            seen[0],
            SandboxNotice::CredentialWriteback {
                agent: "claude".to_owned(),
                accepted: false,
                code: Some("AGENT_012".to_owned()),
                sha256_old: Some("aa".to_owned()),
                sha256_new: Some("bb".to_owned()),
            }
        );
        let text = format!("{:?}", seen[1]);
        assert!(
            !text.contains("someone"),
            "the account never reaches the log: {text}"
        );
    }
}
