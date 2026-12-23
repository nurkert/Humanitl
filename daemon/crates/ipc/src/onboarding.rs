//! `Onboarding`: the state of the first-run flow (GitHub #231, O.2 in #86).
//!
//! The app (O.4) and `humanitl setup` (O.5) show the same five screens and
//! decide nothing themselves (ADR-018). Everything they need comes from here,
//! in one answer:
//!
//! - **The isolation levels** as `SandboxBackends` lists them without a plan,
//!   and [`recommended`]: the strongest level a start takes after [`finish`]
//!   with it, never below any layer's `sandbox.min_isolation`. A company
//!   lock of a key [`finish`] would have to write narrows it: under a lock
//!   of the minimum only that value, under a lock of `sandbox.backend` only
//!   the level of that backend.
//! - **One entry per known agent**, in the order of the adapter registry:
//!   where its program is ([`presence`]: the depot's installed version,
//!   otherwise the same search with the same trust rules a start makes on
//!   the host, for the configured `agent.command` where it names the agent), the one sentence of its
//!   adapter descriptor, why it cannot be installed in isolation here
//!   ([`isolation_unavailable`]), its sign-in form, whether a sign-in is
//!   stored, its last maintenance run with the progress line, why the copy in
//!   isolation would not start here (`cannot_start`, GitHub #307), the hosts
//!   its version check may contact ([`version_check_hosts`]) and those an
//!   update may contact ([`update_hosts`], GitHub #223).
//! - **Whether the service keeps agents up to date** ([`agent_updates`],
//!   GitHub #223): the effective `agents.auto_update` and a company lock of
//!   it. The flow asks the question once and writes the answer with
//!   `SetConfig`; [`finish`] never touches it.
//! - **Whether the flow ran**, from a small record in the data directory of
//!   the background service ([`humanitl_config::Paths::onboarding_path`]),
//!   never in `config.toml`, so a company policy file does not have to know
//!   it.
//!
//! [`finish`] is the one write of the flow, and it only ever raises. The
//! issue asked for `sandbox.min_isolation` alone; that is not enough, since
//! `sandbox.backend = auto` never picks the backend of a stronger level, and
//! a raised minimum alone would make every start fail with `SANDBOX_035`. So
//! [`finish`] writes, in the user's `config.toml`, `sandbox.backend` when the
//! chosen level needs another backend than the selected one, and
//! `sandbox.min_isolation` when the level is stronger than the minimum, the
//! same two keys the isolation cards of #156 write for a project ([`plan`]).
//! A level below the one a start has today writes nothing. A level that does
//! not start here is refused with `SANDBOX_056` before anything is written.
//! While the configuration still names the removed isolation level (GitHub
//! #297), the answer carries `SANDBOX_057` and [`finish`] refuses with it
//! until the person chose a level ([`plan_finish`]).
//! [`reset`] removes the record and touches no setting.
//!
//! Nothing here asks a vendor for anything: no version check, no download.
//! Every function iterates over the adapter registry; none names an agent.
//!
//! # The light form (GitHub #237)
//!
//! Measuring the levels starts short helper programs on the host for every
//! sandbox backend. A client that polls once a second while an install
//! goes asks with `OnboardingRequest.Status.light`; the service then takes
//! the levels from [`LastLevels`], the last measurement, and reads only
//! what a run changes fresh: the agents with their maintenance run, sign-in
//! and presence, the configuration and the record. Every full answer
//! (`status` without `light`, `finish`, `reset`) measures and replaces the
//! kept levels. Without a kept measurement, after a restart of the service
//! for example, the light form measures once and keeps it: an answer
//! without levels would look like "no level starts here", and a client that
//! reconnects in the middle of an install polls with the light form before
//! it reads the full one. The levels of the light form can be older than a
//! change of `sandbox.*` since the last full answer; the client reads the
//! full form when it enters the screen and once after a run ended.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use humanitl_config::agents::{AgentSource, SourceLock};
use humanitl_config::{Config, MinIsolation, Origin, Paths, PolicyLocks, Resolved};
use humanitl_core::diagnostics::codes::{
    AGENT_001, AGENT_006, AGENT_023, AGENT_024, CONFIG_003, CONFIG_015, DOCTOR_014, SANDBOX_012,
    SANDBOX_013, SANDBOX_035, SANDBOX_056, SANDBOX_060,
};
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_sandbox::agent::depot::own_kernel::WayOut;
use humanitl_sandbox::{AdapterRegistry, AgentAdapter, AgentCapabilities};

use crate::projects::proposal::AgentFacts;
use crate::{convert, v1};

/// The key of the minimum [`finish`] raises.
pub const MIN_ISOLATION_KEY: &str = "sandbox.min_isolation";

/// The key of the backend [`finish`] sets for a stronger level.
pub const BACKEND_KEY: &str = "sandbox.backend";

/// The value of [`BACKEND_KEY`] that means the backend of this system.
const AUTO: &str = "auto";

/// What one answer is measured against.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    /// The adapters whose agents the answer lists.
    pub registry: &'a AdapterRegistry,
    /// Where the record, the depot and `config.toml` lie, and the
    /// environment whose `PATH` and `HOME` the host search reads.
    pub paths: &'a Paths,
    /// The configuration without a project, as it lies on disk.
    pub resolved: &'a Resolved,
    /// The levels of this computer, as `SandboxBackends` answers without a
    /// plan.
    pub backends: &'a v1::SandboxBackendList,
    /// The agents as `Agents.status` answers, with the maintenance runs of
    /// this background service.
    pub agents: &'a v1::AgentsStatus,
    /// The company locks.
    pub locks: &'a PolicyLocks,
    /// The company lock of the agents' sources.
    pub source_lock: &'a SourceLock,
    /// Whether installs in isolation do not exist on this system (macOS).
    pub no_isolated_installs: bool,
}

/// The last measurement of the isolation levels, shared by every answer of
/// one background service (GitHub #237, see the module documentation).
#[derive(Debug, Clone, Default)]
pub struct LastLevels {
    inner: Arc<LastLevelsInner>,
}

#[derive(Debug, Default)]
struct LastLevelsInner {
    kept: Mutex<Option<v1::SandboxBackendList>>,
    /// How often [`LastLevels::levels`] called its measurement.
    measured: AtomicUsize,
}

impl LastLevels {
    /// Nothing measured yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The levels of one answer. The full form (`light` false) calls
    /// `measure` and keeps the result; the light form takes the kept
    /// result and calls `measure` only when there is none yet. A failed
    /// measurement keeps what was kept before.
    ///
    /// # Errors
    ///
    /// The finding of `measure`.
    pub fn levels(
        &self,
        light: bool,
        measure: impl FnOnce() -> Result<v1::SandboxBackendList, Diagnostic>,
    ) -> Result<v1::SandboxBackendList, Diagnostic> {
        if light && let Some(kept) = self.kept().clone() {
            return Ok(kept);
        }
        self.inner.measured.fetch_add(1, Ordering::Relaxed);
        let measured = measure()?;
        *self.kept() = Some(measured.clone());
        Ok(measured)
    }

    /// How many measurements [`Self::levels`] made so far.
    #[must_use]
    pub fn measurements(&self) -> usize {
        self.inner.measured.load(Ordering::Relaxed)
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Option<v1::SandboxBackendList>> {
        self.inner
            .kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Starts one empty sandbox of every level below the own kernel that the
/// list calls startable, before the first run offers or confirms it
/// (GitHub #346). `start` starts the backend of that name and answers why it
/// did not; the service passes `humanitl_sandbox::doctor::start_check`.
///
/// A backend that does not start is no longer available, and its finding
/// comes first, so the screen names the reason the way it names what the own
/// kernel lacks, and neither [`recommended`] nor `finish` offers the level.
/// The own kernel has its own checks before every start (GitHub #321).
pub fn checked_by_a_start(
    backends: &mut v1::SandboxBackendList,
    start: impl Fn(&str) -> Result<(), Diagnostic>,
) {
    for backend in &mut backends.backends {
        if level_of(backend.isolation_level) == Some(MinIsolation::Kernel) || !startable(backend) {
            continue;
        }
        if let Err(found) = start(&backend.name) {
            backend.available = false;
            backend
                .diagnostics
                .insert(0, convert::diagnostic_to_proto(&did_not_start(found)));
        }
    }
}

/// The finding of a start check as the first run shows it (GitHub #346): a
/// specific cause, such as `AppArmor` (`SANDBOX_058`) or a missing user
/// namespace (`SANDBOX_003`), stays as it is. A generic failure of the start
/// (`SANDBOX_012`, `SANDBOX_013`, `DOCTOR_014`), whose title speaks of the
/// launcher, becomes `SANDBOX_060` in plain words, with the backend's own
/// line in the sentence behind "Details".
fn did_not_start(found: Diagnostic) -> Diagnostic {
    let generic = [SANDBOX_012, SANDBOX_013, DOCTOR_014];
    if !generic.contains(&found.code) {
        return found;
    }
    Diagnostic::builder(SANDBOX_060, Severity::Error)
        .why(format!(
            "an empty sandbox of this isolation level did not start on this computer; {}: {}",
            found.code, found.why
        ))
        .fix(FixAction::CopyCommand("humanitl doctor --probe".to_owned()))
        .build()
}

/// Whether `op` asks for the light form of `status`.
#[must_use]
pub fn asks_light(op: Option<&v1::onboarding_request::Op>) -> bool {
    matches!(op, Some(v1::onboarding_request::Op::Status(asked)) if asked.light)
}

/// Answers one request.
///
/// Blocking: reads files and, for `finish`, writes `config.toml` and the
/// record. The service calls it in [`tokio::task::spawn_blocking`].
///
/// # Errors
///
/// `CONFIG_003` without an operation or for `finish` without a level;
/// the findings of [`finish`] and [`reset`].
pub fn answer(
    context: &Context<'_>,
    op: Option<v1::onboarding_request::Op>,
) -> Result<v1::OnboardingStatus, Diagnostic> {
    match op {
        Some(v1::onboarding_request::Op::Status(asked)) => {
            Ok(status(context, level_of(asked.level)))
        }
        Some(v1::onboarding_request::Op::Finish(finish_op)) => {
            let level = level_of(finish_op.level).ok_or_else(|| {
                refused("`finish` names no isolation level; it takes policy, namespaces or kernel")
            })?;
            finish(
                context,
                level,
                finish_op.level_chosen,
                &jiff::Timestamp::now().to_string(),
            )?;
            Ok(status(context, None))
        }
        Some(v1::onboarding_request::Op::Reset(_)) => {
            reset(context.paths)?;
            Ok(status(context, None))
        }
        None => Err(refused("the request names no operation")),
    }
}

/// The whole state. `level` is the one the agents' isolation is measured
/// against; without one the level the flow set, before the first run the
/// recommended one.
#[must_use]
pub fn status(context: &Context<'_>, level: Option<MinIsolation>) -> v1::OnboardingStatus {
    status_with(context, level, record(context.paths))
}

/// [`status`] with `finished` instead of the record on disk; the fake
/// background service keeps its record in memory.
#[must_use]
pub fn status_with(
    context: &Context<'_>,
    level: Option<MinIsolation>,
    finished: Option<Finished>,
) -> v1::OnboardingStatus {
    let facts = agent_facts(context);
    // An agent that is here and that the level carries, from the source a
    // start takes it from.
    let own_kernel = facts
        .iter()
        .any(|agent| crate::projects::proposal::default_agent::ready(agent, true));
    let starts = agent_starts(context, facts);
    let recommended = recommended(
        context.backends,
        context.resolved.config.sandbox.min_isolation,
        context.locks,
        own_kernel,
    );
    let measured = level
        .or(finished.as_ref().map(|done| done.level))
        .or(recommended);
    v1::OnboardingStatus {
        backends: Some(context.backends.clone()),
        recommended: recommended.map_or(v1::IsolationLevel::Unspecified, level_to_proto) as i32,
        agents: context
            .registry
            .ids()
            .into_iter()
            .filter_map(|id| context.registry.get(id))
            .map(|adapter| agent(context, adapter, measured, &starts))
            .collect(),
        finished: finished.map(|done| v1::OnboardingFinished {
            at: done.at,
            level: level_to_proto(done.level) as i32,
        }),
        agent_updates: Some(agent_updates(&context.resolved.config, context.locks)),
        removed_level: humanitl_sandbox::refuse_removed_level(context.resolved)
            .err()
            .as_ref()
            .map(convert::diagnostic_to_proto),
    }
}

/// The key the question about agent updates writes (GitHub #223).
pub const AUTO_UPDATE_KEY: &str = "agents.auto_update";

/// The question about agent updates (GitHub #223): the effective
/// `agents.auto_update`, under a company lock the locked value with the
/// lock. A client asks only without a lock; the answer goes through
/// `SetConfig`, which refuses a locked key on its own.
#[must_use]
pub fn agent_updates(config: &Config, locks: &PolicyLocks) -> v1::OnboardingAgentUpdates {
    let locked = locks.covering(AUTO_UPDATE_KEY);
    v1::OnboardingAgentUpdates {
        mode: locked.map_or_else(
            || config.agents.auto_update.as_str().to_owned(),
            |(_, locked)| locked.value.clone(),
        ),
        lock: locked.map(|(_, locked)| v1::SettingLock {
            locked_by: humanitl_core::block::sanitize_note(&locked.by),
            read_only: true,
            reason: humanitl_core::block::sanitize_note(&format!(
                "your company fixes this to {}",
                locked.value
            )),
        }),
    }
}

/// The hosts a version check of `adapter` may contact (GitHub #223): the
/// host of the address its recipe declares, then every host a redirect may
/// lead to ([`humanitl_sandbox::agent::depot::DepotRecipe::download_hosts`]),
/// each once. Empty when the vendor names no version the service can read,
/// and then the service never asks.
#[must_use]
pub fn version_check_hosts(adapter: &dyn AgentAdapter) -> Vec<String> {
    let Some(recipe) = adapter.descriptor().known.recipe else {
        return Vec::new();
    };
    let Some(latest) = recipe.latest else {
        return Vec::new();
    };
    let mut hosts = vec![latest.host().to_owned()];
    for host in recipe.download_hosts() {
        if !hosts.iter().any(|known| known == host) {
            hosts.push(host.to_owned());
        }
    }
    hosts
}

/// The hosts an update of `adapter` may contact in its maintenance run
/// (GitHub #223): those of its install recipes, each once.
#[must_use]
pub fn update_hosts(adapter: &dyn AgentAdapter) -> Vec<String> {
    adapter
        .descriptor()
        .known
        .recipe
        .map(|recipe| {
            recipe
                .download_hosts()
                .into_iter()
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The strongest level a start takes after [`finish`] with it: one
/// [`plan`] accepts and that does not stay below the level of today, never
/// below `minimum`. "Own kernel" only with `own_kernel`: an agent of this
/// computer starts there (GitHub #321). `None` when no level starts here.
#[must_use]
pub fn recommended(
    backends: &v1::SandboxBackendList,
    minimum: MinIsolation,
    locks: &PolicyLocks,
    own_kernel: bool,
) -> Option<MinIsolation> {
    [
        MinIsolation::Kernel,
        MinIsolation::Namespaces,
        MinIsolation::Policy,
    ]
    .into_iter()
    .filter(|level| *level >= minimum && (*level != MinIsolation::Kernel || own_kernel))
    .find(|level| {
        plan(backends, minimum, locks, *level).is_ok_and(|planned| planned.level == *level)
    })
}

/// What [`finish`] writes for one level, as [`plan`] decides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The value for `sandbox.backend`, `auto` for the backend of this
    /// system; `None` keeps the selected backend.
    pub backend: Option<String>,
    /// The value for `sandbox.min_isolation`; `None` keeps it.
    pub minimum: Option<MinIsolation>,
    /// The level a start has afterwards; the record names it.
    pub level: MinIsolation,
}

/// Decides what [`finish`] with `level` writes, writing nothing itself.
///
/// - No backend starts `level` here: `SANDBOX_056`.
/// - `level` is below the level a start has today (the selected backend's,
///   at least `minimum`): nothing to write, the level of today stays. The
///   flow never weakens a setting.
/// - Otherwise the backend: the selected one when it has `level` and
///   starts, else the first that does in the order of the list, written as
///   `auto` when it is the backend of this system. The minimum: `level`
///   when it is stronger than `minimum`.
/// - A company lock of a key that would be written: `AGENT_010`.
///
/// # Errors
///
/// `SANDBOX_056` and `AGENT_010` as above.
pub fn plan(
    backends: &v1::SandboxBackendList,
    minimum: MinIsolation,
    locks: &PolicyLocks,
    level: MinIsolation,
) -> Result<Plan, Diagnostic> {
    let first = first_startable(backends, level)?;
    let selected = backends.backends.iter().find(|backend| backend.selected);
    let today = selected
        .and_then(|backend| level_of(backend.isolation_level))
        .map_or(minimum, |selected_level| selected_level.max(minimum));
    // The one write of the flow only ever raises (#190).
    if level < today {
        return Ok(Plan {
            backend: None,
            minimum: None,
            level: today,
        });
    }
    let keeps = selected.is_some_and(|backend| {
        level_of(backend.isolation_level) == Some(level) && startable(backend)
    });
    let backend = (!keeps).then(|| {
        if first.name == backends.auto_backend {
            AUTO.to_owned()
        } else {
            first.name.clone()
        }
    });
    unlocked(
        Plan {
            backend,
            minimum: (level > minimum).then_some(level),
            level,
        },
        locks,
    )
}

/// [`plan`] for [`finish`], which also knows what the configuration says.
///
/// While it still names the removed isolation level (GitHub #297), the level
/// of today is none, and the flow never settles on another one by itself:
/// only a level the person chose (`chosen`) ends that, at least as strong as
/// the minimum, and its backend is written by name, never as `auto`. Where
/// writing `config.toml` would not end it, because another layer names the
/// removed level or asks for more than the chosen one, nothing is written.
///
/// # Errors
///
/// `SANDBOX_057` as above, `SANDBOX_056` for a chosen level below the one the
/// settings ask for, and the findings of [`plan`].
pub fn plan_finish(
    context: &Context<'_>,
    level: MinIsolation,
    chosen: bool,
) -> Result<Plan, Diagnostic> {
    let minimum = context.resolved.config.sandbox.min_isolation;
    let Err(removed) = humanitl_sandbox::refuse_removed_level(context.resolved) else {
        let planned = plan(context.backends, minimum, context.locks, level)?;
        if chosen && level < planned.level {
            return Err(stays(context, planned.level));
        }
        return Ok(planned);
    };
    if !chosen || !matches!(removed.fix, Some(FixAction::ChangeSetting { .. })) {
        return Err(removed);
    }
    let level = level.max(minimum);
    let backend = first_startable(context.backends, level)?.name.clone();
    let mut after = context.resolved.clone();
    after.config.sandbox.backend =
        serde_json::from_value(serde_json::Value::String(backend.clone())).map_err(|_| removed)?;
    after.origins.insert(BACKEND_KEY.to_owned(), Origin::Global);
    humanitl_sandbox::refuse_removed_level(&after)?;
    unlocked(
        Plan {
            backend: Some(backend),
            minimum: (level > minimum).then_some(level),
            level,
        },
        context.locks,
    )
}

/// `SANDBOX_056`: the person chose a lower level than the settings ask for.
/// The flow never lowers a setting, and it does not count as finished with a
/// level nobody chose; the sentence says how to lower it.
fn stays(context: &Context<'_>, today: MinIsolation) -> Diagnostic {
    let way = if today == MinIsolation::Kernel {
        crate::own_kernel::lower_level(&crate::own_kernel::Levels::of(context.resolved)).way
    } else {
        WayOut {
            sentence: "Change sandbox.min_isolation and sandbox.backend in the settings first"
                .to_owned(),
            fix: None,
        }
    };
    Diagnostic::builder(SANDBOX_056, Severity::Error)
        .why(format!(
            "the settings ask for the isolation level \"{}\", and the setup never lowers a \
             setting; no isolation setting was changed, and the setup is not finished. {}",
            humanitl_config::isolation_levels::level_words(today).name,
            way.sentence
        ))
        .maybe_fix(way.fix)
        .build()
}

/// The first backend of `level` that starts here, in the order of the list.
fn first_startable(
    backends: &v1::SandboxBackendList,
    level: MinIsolation,
) -> Result<&v1::SandboxBackend, Diagnostic> {
    let of_level: Vec<&v1::SandboxBackend> = backends
        .backends
        .iter()
        .filter(|backend| level_of(backend.isolation_level) == Some(level))
        .collect();
    of_level
        .iter()
        .copied()
        .find(|backend| startable(backend))
        .ok_or_else(|| does_not_start(&of_level, level))
}

/// `planned`, unless a company lock covers a key it writes (`AGENT_010`).
fn unlocked(planned: Plan, locks: &PolicyLocks) -> Result<Plan, Diagnostic> {
    let keys = planned
        .backend
        .as_ref()
        .map(|_| BACKEND_KEY)
        .into_iter()
        .chain(planned.minimum.map(|_| MIN_ISOLATION_KEY));
    humanitl_config::policy::refuse_locked_keys(keys, locks)?;
    Ok(planned)
}

/// Whether a backend starts here without further setup: it is available,
/// or the one thing against it is that it lies below the present minimum
/// (`SANDBOX_035`), which the level the flow sets would raise or keep.
fn startable(backend: &v1::SandboxBackend) -> bool {
    backend.available
        || (!backend.diagnostics.is_empty()
            && backend
                .diagnostics
                .iter()
                .all(|found| found.code == SANDBOX_035.as_str()))
}

/// `SANDBOX_056` for `level`, with what the first backend of that level
/// lacks and `humanitl doctor`, which names every requirement of the level.
fn does_not_start(of_level: &[&v1::SandboxBackend], level: MinIsolation) -> Diagnostic {
    let words = humanitl_config::isolation_levels::level_words(level);
    let lacks = of_level
        .iter()
        .flat_map(|backend| backend.diagnostics.iter())
        .find(|found| found.code != SANDBOX_035.as_str());
    let why = lacks.map_or_else(
        || {
            format!(
                "the isolation level \"{}\" does not exist on this computer; no isolation setting was changed",
                words.name
            )
        },
        |found| {
            format!(
                "the isolation level \"{}\" does not start on this computer: {}; no isolation setting was changed",
                words.name, found.why
            )
        },
    );
    Diagnostic::builder(SANDBOX_056, Severity::Error)
        .why(why)
        .fix(FixAction::CopyCommand("humanitl doctor".to_owned()))
        .build()
}

/// Records that the flow ran with `level` at the time `at` (RFC 3339).
///
/// Writes what [`plan_finish`] decides into the user's `config.toml`, both keys in
/// one write through the same check as `SetConfig`, then the record. A
/// weaker level than the one of today writes no setting, and the record
/// names the level of today. When the record cannot be written after the
/// setting was, the setting stays and the flow counts as not finished; the
/// next `finish` with the same level writes no setting again, only the
/// record. Returns the level a start has afterwards.
///
/// # Errors
///
/// The findings of [`plan_finish`]; those of writing `config.toml` or the record.
pub fn finish(
    context: &Context<'_>,
    level: MinIsolation,
    chosen: bool,
    at: &str,
) -> Result<MinIsolation, Diagnostic> {
    let planned = plan_finish(context, level, chosen)?;
    write_settings(context.paths, &planned)?;
    write_record(
        context.paths,
        &Finished {
            at: at.to_owned(),
            level: planned.level,
        },
    )?;
    Ok(planned.level)
}

/// Forgets that the flow ran. Changes no setting.
///
/// # Errors
///
/// `CONFIG_015` when the record exists and cannot be removed.
pub fn reset(paths: &Paths) -> Result<(), Diagnostic> {
    let file = paths.onboarding_path();
    match std::fs::remove_file(&file) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(Diagnostic::builder(CONFIG_015, Severity::Error)
            .why(format!(
                "{} could not be removed ({error}); the setup still counts as finished",
                file.display()
            ))
            .build()),
    }
}

/// That the flow ran: when, and the minimum that applied afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    /// RFC 3339.
    pub at: String,
    /// The level a start has after the flow.
    pub level: MinIsolation,
}

/// The record, if the flow ran. A record that cannot be read counts as
/// none: the flow then shows again, which is the harmless side.
#[must_use]
pub fn record(paths: &Paths) -> Option<Finished> {
    let file = paths.onboarding_path();
    let text = std::fs::read_to_string(&file).ok()?;
    let table = humanitl_config::edit::parse_text(&file, &text).ok()?;
    let at = table.get(FIELD_AT)?.as_str()?.to_owned();
    let level = MinIsolation::parse(table.get(FIELD_LEVEL)?.as_str()?)?;
    Some(Finished { at, level })
}

/// The field of the time in the record.
const FIELD_AT: &str = "finished_at";
/// The field of the level in the record.
const FIELD_LEVEL: &str = "level";

fn write_record(paths: &Paths, finished: &Finished) -> Result<(), Diagnostic> {
    humanitl_config::edit::edit_with(
        &paths.onboarding_path(),
        |_| {
            Ok(vec![
                humanitl_config::edit::Edit::new(
                    vec![FIELD_AT.to_owned()],
                    Some(toml::Value::String(finished.at.clone())),
                ),
                humanitl_config::edit::Edit::new(
                    vec![FIELD_LEVEL.to_owned()],
                    Some(toml::Value::String(finished.level.as_str().to_owned())),
                ),
            ])
        },
        |_| Ok(()),
    )
    .map(|_written| ())
}

/// Writes the keys of `planned` into the user's `config.toml` in one write,
/// each through the same check as `SetConfig`. Nothing when it keeps both.
fn write_settings(paths: &Paths, planned: &Plan) -> Result<(), Diagnostic> {
    let mut edits = Vec::new();
    if let Some(backend) = &planned.backend {
        edits.push((BACKEND_KEY, backend.clone()));
    }
    if let Some(minimum) = planned.minimum {
        edits.push((MIN_ISOLATION_KEY, minimum.as_str().to_owned()));
    }
    if edits.is_empty() {
        return Ok(());
    }
    let file = paths.config_path();
    humanitl_config::edit::edit_with(
        &file,
        |_| {
            Ok(edits
                .iter()
                .map(|(key, value)| {
                    humanitl_config::edit::Edit::new(
                        key.split('.').map(ToOwned::to_owned).collect(),
                        Some(toml::Value::String(value.clone())),
                    )
                })
                .collect())
        },
        |candidate| {
            edits
                .iter()
                .try_for_each(|(key, _)| crate::config_rpc::probe(paths, &file, candidate, key))
        },
    )
    .map(|_written| ())
}

/// The entry of one adapter, its isolation measured against `level`.
fn agent(
    context: &Context<'_>,
    adapter: &dyn AgentAdapter,
    level: Option<MinIsolation>,
    starts: &BTreeMap<String, Vec<v1::OnboardingAgentStart>>,
) -> v1::OnboardingAgent {
    let descriptor = adapter.descriptor();
    let depot = context
        .agents
        .agents
        .iter()
        .find(|entry| entry.agent == descriptor.id());
    let capabilities = AgentCapabilities::of(adapter);
    let unavailable =
        isolation_unavailable(adapter, &capabilities, context.no_isolated_installs, level);
    let (reason, finding) = unavailable.map_or((None, None), |(reason, finding)| {
        (Some(reason), Some(finding))
    });
    v1::OnboardingAgent {
        agent: descriptor.id().to_owned(),
        display_name: descriptor.display_name().to_owned(),
        presence: presence(
            context.paths.env(),
            &program_of(
                &context.resolved.config,
                descriptor.id(),
                descriptor.program(),
            ),
            depot.is_some_and(|entry| !entry.version.is_empty()),
            &humanitl_sandbox::agent::locate::Trust::of_this_process(),
        ) as i32,
        about: descriptor.about.to_owned(),
        isolation_unavailable: finding.as_ref().map(convert::diagnostic_to_proto),
        isolation_unavailable_reason: reason
            .unwrap_or(v1::OnboardingIsolationUnavailable::Unspecified)
            as i32,
        login_flow: crate::agents::capabilities_to_proto(&capabilities).login_flow,
        signed_in: depot.is_some_and(|entry| entry.logged_in),
        maintenance: depot.and_then(|entry| entry.maintenance.clone()),
        version_check_hosts: version_check_hosts(adapter),
        update_hosts: update_hosts(adapter),
        cannot_start: depot.and_then(cannot_start),
        starts: starts.get(descriptor.id()).cloned().unwrap_or_default(),
        uses_model_server: depot.is_some_and(|entry| entry.uses_model_server),
        uses_stored_key: depot.is_some_and(|entry| entry.uses_stored_key),
    }
}

/// Where every agent is, as the start proposal measures it, with the search of
/// a start for the program on this computer ([`on_host`]).
fn agent_facts(context: &Context<'_>) -> Vec<AgentFacts> {
    let config = &context.resolved.config;
    let mut all = crate::projects::proposal::agents_in(
        context.registry,
        context.paths,
        config,
        context.source_lock,
    );
    // Whether `agents.source` is set says its layer, not its value.
    let all_set = context
        .resolved
        .origin("agents.source")
        .is_some_and(|origin| *origin != Origin::Default);
    for facts in &mut all {
        facts.fixed |= all_set;
        let program = context
            .registry
            .get(&facts.id)
            .map_or("", |adapter| adapter.descriptor().program());
        if facts.host.is_ok() && !on_host(context.paths.env(), config, &facts.id, program) {
            facts.host = Err(Diagnostic::builder(AGENT_001, Severity::Blocking)
                .why(format!(
                    "{} on this computer is no program a session can start",
                    facts.display_name
                ))
                .build());
        }
    }
    all
}

/// Whether a start finds the program of agent `id` on this computer, by the
/// same search as [`presence`].
pub(crate) fn on_host(
    env: &humanitl_config::Env,
    config: &Config,
    id: &str,
    program: &str,
) -> bool {
    presence(
        env,
        &program_of(config, id, program),
        false,
        &humanitl_sandbox::agent::locate::Trust::of_this_process(),
    ) == v1::OnboardingPresence::Host
}

/// Per agent and source, on which isolation levels it starts on this computer
/// (GitHub #321), by the rule of the start proposal and of the start itself
/// ([`humanitl_sandbox::agent::depot::own_kernel`]).
///
/// The levels are those of the backends that start here; whether the agent is
/// here from that source stands beside them, so a client can say what an
/// install would lead to.
fn agent_starts(
    context: &Context<'_>,
    facts: Vec<AgentFacts>,
) -> BTreeMap<String, Vec<v1::OnboardingAgentStart>> {
    let mut here: Vec<i32> = context
        .backends
        .backends
        .iter()
        .filter(|backend| startable(backend))
        .map(|backend| backend.isolation_level)
        .collect();
    here.sort_unstable();
    here.dedup();
    facts
        .into_iter()
        .map(|facts| {
            let starts = [AgentSource::Host, AgentSource::Depot]
                .into_iter()
                .map(|source| {
                    let refused = match source {
                        AgentSource::Host => facts.locked_by.is_some(),
                        AgentSource::Depot => context.no_isolated_installs,
                    };
                    let obstacle = facts.own_kernel.of(source);
                    v1::OnboardingAgentStart {
                        source: source.as_str().to_owned(),
                        present: match source {
                            AgentSource::Host => facts.host.is_ok(),
                            AgentSource::Depot => facts.depot.is_ok(),
                        },
                        levels: here
                            .iter()
                            .copied()
                            .filter(|level| {
                                !refused
                                    && (obstacle.is_none()
                                        || *level != v1::IsolationLevel::Kernel as i32)
                            })
                            .collect(),
                        not_own_kernel: obstacle.map(convert::diagnostic_to_proto),
                    }
                })
                .collect();
            (facts.id, starts)
        })
        .collect()
}

/// Why the version of `entry` in isolation does not start on this computer:
/// the finding about its Node.js the status already carries (GitHub #307).
fn cannot_start(entry: &v1::AgentDepot) -> Option<v1::Diagnostic> {
    entry
        .diagnostics
        .iter()
        .find(|found| {
            !entry.version.is_empty()
                && [AGENT_006, AGENT_024]
                    .iter()
                    .any(|code| found.code == code.as_str())
        })
        .cloned()
}

/// The program a start of agent `id` runs: the first word of the
/// configured `agent.command` when the configuration names this agent,
/// otherwise the adapter's program.
fn program_of(config: &Config, id: &str, program: &str) -> String {
    config
        .agent
        .command
        .as_ref()
        .filter(|_| config.agent.adapter == id)
        .and_then(|command| command.first())
        .filter(|first| !first.is_empty())
        .map_or_else(|| program.to_owned(), Clone::clone)
}

/// Where the program of an agent is: in isolation when the depot holds a
/// version; otherwise on this computer when the search of a start accepts
/// `command` with `trust` (an absolute path checked as it is, a bare name in
/// the `PATH` of the background service and the user's program folders);
/// otherwise nowhere. The search is the one of the start
/// ([`humanitl_sandbox::agent::locate::search`]): a file a start would
/// pass over (a script, a folder others can write to) is no program here.
#[must_use]
pub fn presence(
    env: &humanitl_config::Env,
    command: &str,
    in_depot: bool,
    trust: &humanitl_sandbox::agent::locate::Trust,
) -> v1::OnboardingPresence {
    use humanitl_sandbox::agent::locate;
    if in_depot {
        return v1::OnboardingPresence::Depot;
    }
    let named = Path::new(command);
    let found = if named.is_absolute() {
        locate::check_program(named, trust).is_ok()
    } else if named.components().count() == 1 {
        let dirs = locate::search_dirs(
            env.non_empty("PATH").map(std::ffi::OsStr::new),
            env.non_empty("HOME").map(Path::new),
        );
        locate::search(named.as_os_str(), &dirs, trust)
            .found
            .is_some()
    } else {
        false
    };
    if found {
        v1::OnboardingPresence::Host
    } else {
        v1::OnboardingPresence::None
    }
}

/// Why `adapter`'s agent cannot be installed in isolation here, measured
/// against `level`: no recipe, no installs in isolation on this system, or
/// the level "Own kernel", which cannot bind a copy installed in isolation
/// yet. `None` when it can. The fix, where there is one, is the install
/// command on this computer from the adapter's descriptor.
#[must_use]
pub fn isolation_unavailable(
    adapter: &dyn AgentAdapter,
    capabilities: &AgentCapabilities,
    no_isolated_installs: bool,
    level: Option<MinIsolation>,
) -> Option<(v1::OnboardingIsolationUnavailable, Diagnostic)> {
    let name = adapter.descriptor().display_name();
    let (reason, why) = if let Err(refusal) = capabilities.isolated_install {
        (
            v1::OnboardingIsolationUnavailable::NoRecipe,
            format!("{name} cannot be installed in isolation: {refusal}"),
        )
    } else if no_isolated_installs {
        (
            v1::OnboardingIsolationUnavailable::Macos,
            format!(
                "{name} cannot be installed in isolation on macOS yet: the sandbox there cannot give \
                 the install a working folder of its own"
            ),
        )
    } else if level == Some(MinIsolation::Kernel) {
        (
            v1::OnboardingIsolationUnavailable::OwnKernel,
            format!(
                "the isolation level \"Own kernel\" cannot bind a copy of {name} installed in \
                 isolation yet; at that level it starts from this computer"
            ),
        )
    } else {
        return None;
    };
    let install = adapter.install_command();
    let finding = Diagnostic::builder(AGENT_023, Severity::Info)
        .why(why)
        .maybe_fix((!install.is_empty()).then(|| FixAction::CopyCommand(install.to_owned())))
        .build();
    Some((reason, finding))
}

/// The level on the wire.
#[must_use]
pub const fn level_to_proto(level: MinIsolation) -> v1::IsolationLevel {
    match level {
        MinIsolation::Policy => v1::IsolationLevel::Policy,
        MinIsolation::Namespaces => v1::IsolationLevel::Namespaces,
        MinIsolation::Kernel => v1::IsolationLevel::Kernel,
    }
}

/// The level of the wire value `raw`; `None` for `UNSPECIFIED` and for a
/// value this background service does not know.
#[must_use]
pub fn level_of(raw: i32) -> Option<MinIsolation> {
    match v1::IsolationLevel::try_from(raw).ok()? {
        v1::IsolationLevel::Unspecified => None,
        v1::IsolationLevel::Policy => Some(MinIsolation::Policy),
        v1::IsolationLevel::Namespaces => Some(MinIsolation::Namespaces),
        v1::IsolationLevel::Kernel => Some(MinIsolation::Kernel),
    }
}

fn refused(why: &str) -> Diagnostic {
    Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(why.to_owned())
        .build()
}

#[cfg(test)]
mod tests;
