//! Agents installed in isolation kept up to date (GitHub #203, takes #125).
//!
//! Two things happen here, both only when a person allowed them:
//!
//! - **The version check.** The background service asks an agent's vendor
//!   for its current version at the address of the recipe's
//!   [`humanitl_sandbox::agent::depot::LatestVersion`], the same one the
//!   install asks without a version, for the version only. On its own only
//!   with `agents.auto_update` `notify` or `install` (per agent
//!   `agents.<id>.auto_update`), for an installed agent, at most once a day;
//!   on request (`AgentsRequest.Status.check_versions`) always. With the default
//!   `off` nothing leaves on its own
//!   ([`humanitl_sandbox::agent::depot::version_check::should_ask`]).
//! - **The automatic update.** With `install` and a newer version, the
//!   background service runs `Agents.update` to exactly that version: the
//!   same maintenance run with the same checks as a manual update. Only
//!   while no session runs and none holds the agent's installation; a
//!   session started meanwhile takes the version `current` names, which is
//!   the old one until the update is taken over, and keeps it to its end.
//!   The previous version stays in the depot for `agents update --version`.
//!   A failed update changes nothing and is tried again only after the next
//!   check, never every hour.
//!
//! What was asked and what came of it lies in
//! [`humanitl_sandbox::agent::depot::version_check::UpdateStates`]; every
//! `Agents` answer carries it ([`AgentUpdates::annotate`]).
//!
//! The request itself is the background service's own connection
//! ([`Fetch`], built by the server over the same stack as its own update
//! check); this module never names it.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use humanitl_config::{AutoUpdate, Config, Paths};
use humanitl_core::diagnostics::codes::{AGENT_011, CLI_005};
use humanitl_core::{Diagnostic, Severity};
use humanitl_sandbox::agent::depot::version_check::{
    self, AgentUpdateState, AutoUpdateRecord, NOTICE_FOR, UpdateStates,
};
use humanitl_sandbox::agent::depot::{Depot, KnownAgent, LatestVersion, known_agents};
use url::Url;

use crate::sandbox::maintenance::{STATE_DEFERRED, STATE_DONE, STATE_FAILED, STATE_RUNNING};
use crate::{SandboxService, convert, v1};

/// A future of this module, boxed: the request and the run come from the
/// server.
pub type Pending<T> = Pin<Box<dyn Future<Output = Result<T, Diagnostic>> + Send>>;

/// The background service's own request: the answer to a `GET` of the
/// address, at most `cap` bytes, following a redirect only to one of the
/// hosts.
pub type Fetch = Arc<dyn Fn(Url, u64, Vec<&'static str>) -> Pending<Vec<u8>> + Send + Sync>;

/// An update of one agent to one version, answered with the outcome once
/// the run ended.
pub type Runner =
    Arc<dyn Fn(&'static KnownAgent, String) -> Pending<v1::AgentMaintenance> + Send + Sync>;

/// How often the background service looks whether something is due.
pub const TICK: Duration = Duration::from_secs(60 * 60);

/// The first round after the background service started: not at once, so a
/// person who starts a session right after a restart never meets an update.
pub const FIRST_ROUND: Duration = Duration::from_secs(10 * 60);

/// How long an automatic update may take before it counts as failed.
const OUTCOME_WAIT: Duration = Duration::from_secs(15 * 60);

/// How often the end of a run is looked for.
const OUTCOME_POLL: Duration = Duration::from_millis(500);

/// The version checks and automatic updates of one background service.
#[derive(Clone)]
pub struct AgentUpdates {
    paths: Paths,
    fetch: Option<Fetch>,
    /// In tests: every vendor's address becomes `<base><agent>`.
    base: Option<Url>,
    agents: &'static [KnownAgent],
    gates: Arc<Gates>,
}

/// One check at a time, and one round of updates at a time. Apart: a
/// person's check never waits for an update that runs for minutes.
///
/// Also the memory of the last automatic attempt per agent (seconds since
/// the epoch): once a day holds even when the state file cannot be written.
#[derive(Debug, Default)]
pub struct Gates {
    check: tokio::sync::Mutex<()>,
    update: tokio::sync::Mutex<()>,
    attempts: std::sync::Mutex<std::collections::BTreeMap<String, u64>>,
}

impl std::fmt::Debug for AgentUpdates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentUpdates")
            .field("paths", &self.paths)
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

/// What a check found for one agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// The agent.
    pub agent: &'static str,
    /// Whether a request went out.
    pub asked: bool,
}

impl AgentUpdates {
    /// The checks of the background service with `paths`; without `fetch`
    /// nothing is ever asked.
    #[must_use]
    pub fn new(paths: Paths, fetch: Option<Fetch>, gates: Arc<Gates>) -> Self {
        Self {
            paths,
            fetch,
            base: None,
            agents: known_agents(),
            gates,
        }
    }

    /// The same, asking `<base><agent>` instead of each vendor; for tests
    /// against a stand-in on the loopback.
    #[must_use]
    pub fn with_base(mut self, base: Option<Url>) -> Self {
        self.base = base;
        self
    }

    fn states(&self) -> UpdateStates {
        UpdateStates::of(&self.paths)
    }

    /// The address asked for `agent`, and the hosts a redirect may lead to.
    fn address(&self, agent: &KnownAgent) -> Option<(Url, Vec<&'static str>)> {
        let recipe = agent.recipe?;
        let latest = recipe.latest?;
        let url = match &self.base {
            Some(base) => base.join(agent.id).ok()?,
            None => Url::parse(latest.url).ok()?,
        };
        let hosts = recipe
            .install
            .iter()
            .flat_map(|install| install.hosts.iter())
            .chain(recipe.vendor.iter().flat_map(|vendor| vendor.hosts.iter()))
            .map(|host| host.host)
            .collect();
        Some((url, hosts))
    }

    /// Asks every installed agent's vendor whose check is due (GitHub
    /// #203): with `asked`, every one, or only `only` when it names one;
    /// otherwise only those whose `agents.auto_update` is not `off`, once a
    /// day. Each answer or failure is noted; a failure never stops the next
    /// agent.
    ///
    /// An automatic request is noted before it leaves, in memory and in the
    /// state file, and the later of the two counts: a state file that cannot
    /// be written never turns once a day into every round. When neither can
    /// be noted, the request does not leave.
    pub async fn check(&self, config: &Config, asked: bool, only: Option<&str>) -> Vec<Checked> {
        let _gate = self.gates.check.lock().await;
        let mut out = Vec::new();
        for agent in self.agents {
            if only.is_some_and(|wanted| wanted != agent.id) {
                continue;
            }
            let Some((url, hosts)) = self.address(agent) else {
                continue;
            };
            let Some(latest) = agent.recipe.and_then(|recipe| recipe.latest) else {
                continue;
            };
            let installed = Depot::of(&self.paths, agent.id).installed().is_ok();
            let states = self.states();
            let mut state = states.get(agent.id);
            let remembered = self
                .gates
                .attempts
                .lock()
                .ok()
                .and_then(|attempts| attempts.get(agent.id).copied());
            state.checked_at = state.checked_at.max(remembered.unwrap_or(0));
            let now = unix_now();
            let mode = config.agents.auto_update_of(agent.id);
            if !version_check::should_ask(mode, asked, installed, &state, now) {
                out.push(Checked {
                    agent: agent.id,
                    asked: false,
                });
                continue;
            }
            let Some(fetch) = self.fetch.as_ref() else {
                continue;
            };
            if !asked && !self.note_attempt(&states, agent.id, now) {
                tracing::warn!(
                    agent = agent.id,
                    "the attempt of a version check could not be noted; no request leaves"
                );
                continue;
            }
            let answer = fetch(url, LatestVersion::CAP, hosts)
                .await
                .map_err(|found| version_check::check_failed(found.why))
                .and_then(|body| version_check::read_answer(&latest, &body));
            let noted = states.update(agent.id, |state| match &answer {
                Ok(version) => state.answered(version.clone(), now),
                Err(found) => state.failed(found, now),
            });
            match (&answer, noted) {
                (Ok(version), Ok(_)) => tracing::info!(
                    agent = agent.id,
                    latest = %version,
                    "the vendor named its current version"
                ),
                (Err(found), _) => tracing::info!(
                    agent = agent.id,
                    code = %found.code,
                    why = %found.why,
                    "the version check failed"
                ),
                (Ok(_), Err(found)) => tracing::warn!(
                    agent = agent.id,
                    why = %found.why,
                    "the answer of the version check could not be noted"
                ),
            }
            out.push(Checked {
                agent: agent.id,
                asked: true,
            });
        }
        out
    }

    /// Notes an automatic attempt for `agent` at `now`, in memory and in the
    /// state file; true when at least one of them took it.
    fn note_attempt(&self, states: &UpdateStates, agent: &str, now: u64) -> bool {
        let in_memory = self.gates.attempts.lock().is_ok_and(|mut attempts| {
            attempts.insert(agent.to_owned(), now);
            true
        });
        let in_file = states
            .update(agent, |state| state.checked_at = now)
            .inspect_err(|found| {
                tracing::warn!(agent, why = %found.why, "the attempt could not be written");
            })
            .is_ok();
        in_memory || in_file
    }

    /// One round of the background service (GitHub #203): the checks that
    /// are due, then for every agent with `install` and a newer version an
    /// update, when `runner` is there and `free(agent)` says no session
    /// runs and none holds the agent. Returns the agents updated or tried;
    /// nothing while another round still updates.
    pub async fn tick(
        &self,
        config: &Config,
        runner: Option<&Runner>,
        free: &(dyn Fn(&str) -> bool + Send + Sync),
    ) -> Vec<&'static str> {
        let Ok(_round) = self.gates.update.try_lock() else {
            return Vec::new();
        };
        let _checked = self.check(config, false, None).await;
        let mut tried = Vec::new();
        let Some(runner) = runner else {
            return tried;
        };
        for agent in self.agents {
            if config.agents.auto_update_of(agent.id) != AutoUpdate::Install {
                continue;
            }
            let Ok(installed) = Depot::of(&self.paths, agent.id).installed() else {
                continue;
            };
            let states = self.states();
            let state = states.get(agent.id);
            let now = unix_now();
            if !version_check::newer(&installed.version, &state.latest)
                || state.failed_recently(&state.latest, now)
            {
                continue;
            }
            if !free(agent.id) {
                tracing::info!(
                    agent = agent.id,
                    latest = %state.latest,
                    "a newer version waits until no session runs"
                );
                continue;
            }
            let latest = state.latest.clone();
            tracing::info!(
                agent = agent.id,
                from = %installed.version,
                to = %latest,
                "an automatic update starts"
            );
            let record = match runner(agent, latest.clone()).await {
                // A start came first, or broke the run off: nothing was
                // taken over, nothing failed, the next round tries again.
                Err(found) if found.code == CLI_005 => continue,
                Ok(outcome) if outcome.state == STATE_DEFERRED => {
                    tracing::info!(agent = agent.id, "the automatic update gave way to a start");
                    continue;
                }
                Ok(outcome) if outcome.state == STATE_DONE => AutoUpdateRecord {
                    at: unix_now(),
                    ok: true,
                    version: if outcome.version.is_empty() {
                        latest
                    } else {
                        outcome.version
                    },
                    previous: if outcome.previous.is_empty() {
                        installed.version
                    } else {
                        outcome.previous
                    },
                    code: String::new(),
                    why: String::new(),
                },
                Ok(outcome) => {
                    let cause = outcome.diagnostics.first().map_or_else(
                        || {
                            (
                                AGENT_011.as_str().to_owned(),
                                format!("the update ended as {:?}", outcome.state),
                            )
                        },
                        |found| (found.code.clone(), found.why.clone()),
                    );
                    failed_record(latest, installed.version, cause)
                }
                Err(found) => failed_record(
                    latest,
                    installed.version,
                    (found.code.as_str().to_owned(), found.why),
                ),
            };
            if record.ok {
                tracing::info!(agent = agent.id, version = %record.version, "the automatic update was taken over");
            } else {
                tracing::warn!(
                    agent = agent.id,
                    code = %record.code,
                    why = %record.why,
                    "the automatic update failed; the previous version stays"
                );
            }
            // Under the check gate: a person's check writes the same file.
            let _gate = self.gates.check.lock().await;
            if let Err(found) = states.update(agent.id, |state| state.last_update = Some(record)) {
                tracing::warn!(agent = agent.id, why = %found.why, "the automatic update could not be noted");
            }
            tried.push(agent.id);
        }
        tried
    }

    /// Puts what is known into each entry of `status`: the mode, the last
    /// answer and whether it is newer than the installed version, the last
    /// failure of a check, and the last automatic update while it is
    /// younger than [`NOTICE_FOR`] and still true.
    pub fn annotate(&self, status: &mut v1::AgentsStatus, config: &Config) {
        let known = self.states().load();
        let now = unix_now();
        for entry in &mut status.agents {
            let agent = self.agents.iter().find(|known| known.id == entry.agent);
            let available = agent
                .and_then(|known| known.recipe)
                .is_some_and(|recipe| recipe.latest.is_some());
            let state = known.get(&entry.agent).cloned().unwrap_or_default();
            entry.version_check = Some(version_check_to_proto(
                config.agents.auto_update_of(&entry.agent),
                available,
                &entry.version,
                &state,
            ));
            // Shown while it is recent and still true: a finished update
            // while its version is installed, a failed one while the
            // installed version is not the one it went for (a manual
            // update since, "Try again", ends the notice).
            entry.auto_update = state
                .last_update
                .as_ref()
                .filter(|last| now.saturating_sub(last.at) < NOTICE_FOR.as_secs())
                .filter(|last| last.ok == (entry.version == last.version))
                .map(auto_update_to_proto);
        }
    }
}

fn failed_record(version: String, previous: String, cause: (String, String)) -> AutoUpdateRecord {
    AutoUpdateRecord {
        at: unix_now(),
        ok: false,
        version,
        previous,
        code: cause.0,
        why: cause.1,
    }
}

/// What a client gets of a check.
fn version_check_to_proto(
    mode: AutoUpdate,
    available: bool,
    installed: &str,
    state: &AgentUpdateState,
) -> v1::AgentVersionCheck {
    v1::AgentVersionCheck {
        mode: mode.as_str().to_owned(),
        available,
        latest: state.latest.clone(),
        newer: version_check::newer(installed, &state.latest),
        checked_at: if state.checked_at == 0 {
            String::new()
        } else {
            rfc3339(state.checked_at)
        },
        diagnostics: state
            .check_failure()
            .iter()
            .map(convert::diagnostic_to_proto)
            .collect(),
    }
}

/// What a client gets of the last automatic update.
fn auto_update_to_proto(last: &AutoUpdateRecord) -> v1::AgentAutoUpdate {
    let diagnostics = if last.ok {
        Vec::new()
    } else {
        let code = humanitl_core::diagnostics::codes::lookup_str(&last.code)
            .map_or(AGENT_011, |info| info.code);
        vec![convert::diagnostic_to_proto(
            &Diagnostic::builder(code, Severity::Warning)
                .why(last.why.clone())
                .build(),
        )]
    };
    v1::AgentAutoUpdate {
        state: if last.ok { STATE_DONE } else { STATE_FAILED }.to_owned(),
        version: last.version.clone(),
        previous: last.previous.clone(),
        at: rfc3339(last.at),
        diagnostics,
    }
}

/// The update of one agent as the sandbox service runs it: `Agents.update`
/// to `version`, then waiting for its end, at most 15 minutes.
#[must_use]
pub fn runner_of(sandbox: SandboxService) -> Runner {
    Arc::new(move |agent: &'static KnownAgent, version: String| {
        let sandbox = sandbox.clone();
        Box::pin(async move {
            // A person's start breaks the run off and sets this (GitHub #203).
            let deferred = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let started = sandbox
                .maintain_automatic(agent.id, version, Arc::clone(&deferred))
                .await?;
            if started.state != STATE_RUNNING {
                return Ok(started);
            }
            let until = tokio::time::Instant::now() + OUTCOME_WAIT;
            while tokio::time::Instant::now() < until {
                tokio::time::sleep(OUTCOME_POLL).await;
                let run = sandbox.maintenance_runs().get(agent.id).cloned();
                let ended = run.as_ref().is_none_or(|run| run.state != STATE_RUNNING);
                if !ended {
                    continue;
                }
                // Broken off by a start: the service forgot the run.
                if deferred.load(std::sync::atomic::Ordering::SeqCst)
                    && run.as_ref().is_none_or(|run| run.state != STATE_DONE)
                {
                    return Ok(v1::AgentMaintenance {
                        task: started.task.clone(),
                        state: STATE_DEFERRED.to_owned(),
                        ..v1::AgentMaintenance::default()
                    });
                }
                if let Some(run) = run {
                    return Ok(run);
                }
            }
            Err(Diagnostic::builder(AGENT_011, Severity::Error)
                .why(format!(
                    "the update of {} did not end within {} minutes",
                    agent.display_name,
                    OUTCOME_WAIT.as_secs() / 60
                ))
                .build())
        }) as Pending<v1::AgentMaintenance>
    })
}

/// Whether nothing stands in the way of an update of `agent` now: the
/// sandbox service could start (no session, no run, no start being
/// claimed), and no session holds the agent's installation, a local
/// `humanitl sandbox run` included.
#[must_use]
pub fn free_of(paths: &Paths, sandbox: Option<&SandboxService>, agent: &str) -> bool {
    !Depot::of(paths, agent).in_use()
        && sandbox.is_none_or(|service| {
            service.can_start() && service.depot_in_use().as_deref() != Some(agent)
        })
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn rfc3339(secs: u64) -> String {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
    humanitl_core::time::rfc3339_secs(humanitl_core::time::from_system_time(at))
}
