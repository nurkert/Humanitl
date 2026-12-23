//! The agent depot (ADR-0023, HUM-518): an agent installed and logged in once
//! under the daemon's data directory, taken by every sandbox from there.
//!
//! Nothing here is on by default. `agents.source = "host"` keeps today's
//! behaviour, and a session without a depot agent carries an empty
//! [`DepotSession`], which changes no plan by a byte.
//!
//! The parts:
//!
//! - [`recipe`]: one declarative entry per agent; nothing else names an agent.
//! - [`store`]: the layout on disk and its checks (`AGENT_008`, `AGENT_013`).
//! - `tree`: the trust check of a version directory before every bind.
//! - [`scratch`]: the session's writable copy of the configuration.
//! - [`guard`]: the one check of the final plan request (`AGENT_017`) that
//!   every [`crate::SandboxBackend::plan`] calls first.
//! - [`plan_session`]: what a start path asks before it plans; the daemon and
//!   the local CLI call it alike.
//! - [`maintenance`]: install and update as a maintenance run in a sandbox,
//!   the version pinned (HUM-519).
//! - [`host_programs`]: the programs of the host an install run needs,
//!   looked up before the run starts (`AGENT_021`, GitHub #188);
//!   [`run_output`] keeps the end of a failed run's output for `AGENT_011`;
//!   [`run_step`] names the step a running install or update is at
//!   (GitHub #247).
//! - [`adopt`]: the takeover of a run's result: tree checks, manifest,
//!   `program/<version>/` and the switch of `current`, with a journal.
//! - [`node_gate`]: whether an agent that comes as an npm package runs on
//!   the Node.js of this computer, before and after its install (GitHub
//!   #307).
//! - [`verify`]: the vendor's signature, checked by the daemon with the
//!   host's `gpg` on its own copy; the run reports no verdict.
//! - `checksums`: a vendor's list of checksums instead of a signature
//!   (HUM-566), checked by the daemon on its own copy.
//! - [`credential`]: the guard of the one file a session writes back, the
//!   credential file, checked against the adapter's format (HUM-520);
//!   [`writeback`] watches it in a running session.
//! - [`credential_export`]: an agent's export of its credentials after a
//!   login turned into its credential file (GitHub #266).
//! - [`account`]: login and configuration as maintenance runs of the depot
//!   program (HUM-520); [`login_url`] reads the URLs a login prints and
//!   checks a pasted callback.
//! - [`sign_in`]: a sign-in that ends in one token the background service
//!   keeps in the keyring instead of a credential file (GitHub #191).
//! - `session_config`: what the person stored, for the adapter that lays its
//!   settings over it, and the place of a managed file in the session's copy
//!   (GitHub #303).
//! - [`seal`]: the credential files encrypted at rest with a key from the
//!   system keyring (`agents.encrypt_credentials`, HUM-523).
//! - [`version_check`]: whether a vendor names a newer version, and what
//!   the background service remembers of its checks and automatic updates
//!   (`agents.auto_update`, GitHub #203); the request itself is the
//!   background service's.
//!
//! **Never on the host.** No function here starts anything from the depot,
//! not even `--version`: the version comes from `manifest.json`.

pub mod account;
pub mod adopt;
pub(crate) mod checksums;
pub mod credential;
pub mod credential_export;
pub mod guard;
pub mod host_programs;
pub mod login_url;
pub mod maintenance;
pub mod node_gate;
pub mod own_kernel;
pub mod recipe;
pub mod run_output;
pub mod run_step;
pub mod scratch;
pub mod seal;
pub(crate) mod session_config;
pub mod sign_in;
pub mod store;
pub(crate) mod tree;
pub mod verify;
pub mod version_check;
pub mod writeback;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use humanitl_config::agents::{SourceLock, effective_source};
use humanitl_config::{Config, Paths};
use humanitl_core::diagnostics::codes::{AGENT_013, AGENT_015, AGENT_017};
use humanitl_core::ids::SessionId;
use humanitl_core::{Diagnostic, FixAction, Severity};

use self::credential::NoLogin;
pub use self::maintenance::{
    Committed, DepotMaintenance, Maintenance, MaintenanceRequest, MaintenanceRun, MaintenanceTask,
};
pub use self::recipe::{
    ChecksumList, ConfigRun, CredentialExport, DepotRecipe, DeviceCodeForm, ExportForm,
    HostPlatform, HostProgram, InstallAnchor, InstallHost, InstallPath, InstallRecipe, KnownAgent,
    LatestVersion, LoginCallback, LoginFlow, LoginRecipe, RejectionNext, RejectionReason,
    ReleaseDigest, SignInRejection, SignedManifest, TokenSignIn, VendorInstaller, VendorSource,
    VendorVersion, known_agents, known_agents_of,
};
pub use self::run_output::{RunEnd, RunOutput, RunTail};
pub use self::run_step::RunStep;
pub use self::scratch::Scratch;
pub use self::store::{Depot, Installed, Manifest, Reservation};
use crate::agent::{AGENT_PROGRAM_DIR, AgentAdapter, AgentContext, SandboxFile};

/// Where the session's copy of the configuration lies in the sandbox,
/// writable. Under `/run/humanitl`, which never comes from the host.
pub const DEPOT_CONFIG_DST: &str = "/run/humanitl/agent-config";

/// An agent whose program must not come from the host in this session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservedAgent {
    /// Its identifier.
    pub agent: String,
    /// Its program's file name.
    pub program: String,
    /// The host install locations its recipe lists.
    pub host_installs: Vec<PathBuf>,
    /// The policy that fixes it, if one does.
    pub locked_by: Option<String>,
}

impl ReservedAgent {
    /// Its host install locations that exist, resolved ([`HostMask`]).
    fn masks(&self) -> Vec<HostMask> {
        self.host_installs
            .iter()
            .filter_map(|listed| {
                let meta = std::fs::metadata(listed).ok()?;
                let target = std::fs::canonicalize(listed).ok()?;
                Some(HostMask {
                    target,
                    listed: listed.clone(),
                    dir: meta.is_dir(),
                })
            })
            .collect()
    }
}

/// The depot's mount kind of the daemon (next to the single-file
/// [`crate::agent::AgentProgram`]): one resolved version directory, read-only
/// at [`AGENT_PROGRAM_DIR`], and the session's scratch, writable at
/// [`DEPOT_CONFIG_DST`]. No adapter can add it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotMount {
    /// The agent.
    pub agent: String,
    /// The version, from `manifest.json`.
    pub version: String,
    /// `program/<version>/` on the host, resolved; never `current`.
    pub program_dir: PathBuf,
    /// The program's file name in it.
    pub program: String,
    /// The scratch on the host, bound writable at [`DEPOT_CONFIG_DST`];
    /// `None` for an agent whose configuration no variable moves
    /// ([`DepotRecipe::config_env`], `agy`, HUM-517): nothing would read a
    /// copy, so none is made and none is mounted.
    pub scratch: Option<PathBuf>,
    /// What the agent gets in its environment: the configuration variable
    /// and the self-update switches.
    pub env: Vec<(String, String)>,
}

impl DepotMount {
    /// The program's place in the sandbox.
    #[must_use]
    pub fn program_dst(&self) -> PathBuf {
        Path::new(AGENT_PROGRAM_DIR).join(&self.program)
    }
}

/// A host install location that exists and is masked.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HostMask {
    /// The resolved place on the host, the one a mount covers.
    pub target: PathBuf,
    /// The location as the recipe lists it (a link, perhaps).
    pub listed: PathBuf,
    /// Whether the target is a directory.
    pub dir: bool,
}

/// What a session gets from the depot, part of
/// [`crate::profile::SessionContext`]. Empty: nothing changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DepotSession {
    /// The agents whose source is the depot or locked there.
    pub reserved: Vec<ReservedAgent>,
    /// The configured agent of the session, when it is one of `reserved`.
    pub session_agent: Option<String>,
    /// Whether the command is the agent's own (not a caller's shell).
    pub agent_command: bool,
    /// The agent's own command as this plan judged and rewrote it, before an
    /// adapter wraps it for the system (on macOS `OpenCode`'s launcher on the
    /// shared loopback puts `/bin/sh -c ...` in front). The guard judges these
    /// words when the final command ends with them; empty for a caller's
    /// command.
    pub agent_words: Vec<OsString>,
    /// The version directory and scratch of the session's depot agent.
    pub mount: Option<DepotMount>,
    /// `config/` of the installation on the host behind the copy of
    /// [`DepotSession::mount`]; Humanitl only reads there (GitHub #303).
    pub stored_config: Option<PathBuf>,
    /// The work directory of a maintenance run (HUM-563): the run's `HOME`,
    /// bound writable at [`maintenance::MAINTENANCE_HOME_DST`] in the place
    /// of a project. Only the daemon sets it; `None` for every other
    /// session. See [`guard::work_place`].
    pub maintenance_home: Option<PathBuf>,
    /// The agent a login or configuration run starts from the depot
    /// (HUM-520): such a run carries the depot mount of exactly this agent
    /// beside its work directory. Only the daemon sets it, together with
    /// [`DepotSession::maintenance_home`]; `None` for an install run and for
    /// every other session.
    pub maintenance_program: Option<String>,
    /// The names under which the person signed in to a provider, for an agent
    /// whose credential file is a map of logins
    /// ([`CredentialFormat::entries`](credential::CredentialFormat::entries),
    /// GitHub #304); never a value of the file. Read once, at the start, from
    /// the fresh copy before the sandbox runs: afterwards the agent may write
    /// the copy, so nothing reads it for this again. Empty in a preview.
    pub stored_logins: Vec<String>,
    /// The way out the refusal at the isolation level "Own kernel" names
    /// ([`own_kernel::Obstacle::finding`]). The start path sets it, because
    /// only it knows where the values come from; `None` names none.
    pub own_kernel_way: Option<own_kernel::WayOut>,
}

impl DepotSession {
    /// Whether the depot plays no part in this session.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.reserved.is_empty() && self.mount.is_none() && self.maintenance_home.is_none()
    }

    /// The host install locations to mask: those of every reserved agent that
    /// exist on the host, resolved. A missing one is skipped: there is nothing
    /// to reach, and the backend could not create a mount point under a
    /// read-only `/usr` (`EROFS`). Files come before directories, so a file
    /// whose link leads into a masked directory is covered before the
    /// directory is.
    #[must_use]
    pub fn masks(&self) -> Vec<HostMask> {
        let mut masks: Vec<HostMask> = self
            .reserved
            .iter()
            .flat_map(ReservedAgent::masks)
            .collect();
        masks.sort_by(|a, b| (a.dir, &a.target).cmp(&(b.dir, &b.target)));
        masks.dedup_by(|a, b| a.target == b.target);
        masks
    }

    /// The files of `adapter`, each where the agent of this session reads it
    /// (GitHub #303), made with what the person stored in the isolated
    /// installation ([`AgentAdapter::stored_files`]).
    ///
    /// The adapter lays its configuration under the directory its own
    /// variable names ([`AgentAdapter::managed_dir_env`]). When the depot
    /// points exactly that variable at the copy ([`DEPOT_CONFIG_DST`]), the
    /// files move with it, to the same place below. Every other file, and
    /// every file of a session without a copy, stays where it is. Inside the
    /// copy, which the agent may write, each file stays read-only: the
    /// backends lay adapter files after the depot's mounts.
    ///
    /// A stored file that cannot be used stops the agent. A caller's shell,
    /// which gets the agent only beside it, starts without the stored
    /// content, and the finding goes into `warnings`: the rule
    /// [`plan_session`] follows for an isolated installation it cannot use.
    ///
    /// # Errors
    ///
    /// Those of [`AgentAdapter::files`], and `AGENT_013` for a stored file
    /// that cannot be read or used.
    pub fn adapter_files(
        &self,
        adapter: &dyn AgentAdapter,
        ctx: &AgentContext,
        warnings: &mut Vec<Diagnostic>,
    ) -> Result<Vec<SandboxFile>, Diagnostic> {
        let Some(dir) = self.moved_dir(adapter.managed_dir_env(), &adapter.env(ctx)) else {
            return adapter.files(ctx);
        };
        let mut files = match self.with_stored(adapter, ctx) {
            Ok(files) => files,
            Err(mut found) if self.beside_a_shell(ctx) => {
                found.severity = Severity::Warning;
                warnings.push(found);
                adapter.files(ctx)?
            }
            Err(found) => return Err(found),
        };
        for file in &mut files {
            if let Ok(rest) = file.dst.strip_prefix(&dir) {
                file.dst = Path::new(DEPOT_CONFIG_DST).join(rest);
            }
        }
        Ok(files)
    }

    /// The adapter's files, made with the stored ones it asks for.
    fn with_stored(
        &self,
        adapter: &dyn AgentAdapter,
        ctx: &AgentContext,
    ) -> Result<Vec<SandboxFile>, Diagnostic> {
        let mut stored = Vec::new();
        if let Some(config) = &self.stored_config {
            for name in adapter.stored_files(ctx) {
                stored.extend(session_config::read_stored(adapter.id(), config, name)?);
            }
        }
        adapter.files(&ctx.clone().with_stored_config(stored))
    }

    /// Whether the session runs a command of the caller that is not the
    /// agent of the mount.
    fn beside_a_shell(&self, ctx: &AgentContext) -> bool {
        let command = ctx.agent_command_override.as_deref().unwrap_or_default();
        ctx.agent_command_from_caller
            && self
                .mount
                .as_ref()
                .zip(command.first())
                .is_none_or(|(mount, word)| word != OsStr::new(&mount.program))
    }

    /// The directory of the variable `managed` in `adapter_env`, when this
    /// session points that variable at the copy.
    fn moved_dir(
        &self,
        managed: Option<&str>,
        adapter_env: &[(String, String)],
    ) -> Option<PathBuf> {
        let managed = managed?;
        self.env()
            .iter()
            .any(|(key, value)| key == managed && value == DEPOT_CONFIG_DST)
            .then(|| adapter_env.iter().find(|(key, _)| key == managed))?
            .map(|(_, dir)| PathBuf::from(dir))
    }

    /// Prepares the place of every managed file inside the copy, right
    /// before the backend lays it there: a link at the place goes, one on the
    /// way is refused ([`session_config::clear_target`]). Only the session's
    /// copy changes, never the installation.
    ///
    /// # Errors
    ///
    /// `AGENT_013` with the path in the installation.
    pub(crate) fn clear_targets(&self, files: &[SandboxFile]) -> Result<(), Diagnostic> {
        let Some(mount) = &self.mount else {
            return Ok(());
        };
        let Some(copy) = &mount.scratch else {
            return Ok(());
        };
        let installed = self.stored_config.as_deref().unwrap_or(copy);
        for file in files.iter().filter(|file| self.in_copy(&file.dst)) {
            let dst = crate::profile::normalize(&file.dst);
            if let Ok(rel) = dst.strip_prefix(DEPOT_CONFIG_DST) {
                session_config::clear_target(&mount.agent, copy, installed, rel)?;
            }
        }
        Ok(())
    }

    /// Whether `dst` lies inside the session's copy of the configuration,
    /// the one place under `/run/humanitl` an adapter file may take.
    pub(crate) fn in_copy(&self, dst: &Path) -> bool {
        let dst = crate::profile::normalize(dst);
        self.mount
            .as_ref()
            .is_some_and(|mount| mount.scratch.is_some())
            && dst != Path::new(DEPOT_CONFIG_DST)
            && dst.starts_with(DEPOT_CONFIG_DST)
    }

    /// The variables the depot adds to the session's environment.
    #[must_use]
    pub fn env(&self) -> &[(String, String)] {
        self.mount
            .as_ref()
            .map_or(&[], |mount| mount.env.as_slice())
    }
}

/// Whether a plan only shows the session or starts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A preview or snapshot: no scratch is created.
    Preview,
    /// A start: the scratch is created.
    Start,
}

/// What a start path hands [`plan_session`].
#[derive(Debug)]
pub struct DepotInput<'a> {
    /// The resolved configuration.
    pub config: &'a Config,
    /// The lock of a company policy.
    pub lock: &'a SourceLock,
    /// The daemon's paths.
    pub paths: &'a Paths,
    /// The session.
    pub session: SessionId,
    /// `agent.adapter`.
    pub adapter: &'a str,
    /// The command as the start path built it.
    pub command: &'a [OsString],
    /// Whether the command came from the caller (`run --`).
    pub from_caller: bool,
    /// Preview or start.
    pub purpose: Purpose,
    /// Where a program of this session looks for another one of this
    /// computer: an agent from an npm package for its Node.js (GitHub #307).
    /// `None` when the session's sandbox profile is not known; nothing is
    /// then said about Node.js.
    pub programs: Option<&'a host_programs::HostSearch>,
    /// The key of sealed credential files (HUM-523); a start opens them into
    /// the session's scratch with it. `None` without keyring access: a
    /// sealed depot then refuses the start (`AGENT_020`).
    pub keys: Option<&'a seal::CredentialKeys>,
}

/// What [`plan_session`] answers.
#[derive(Debug, Default)]
pub struct DepotPlan {
    /// For [`crate::profile::SessionContext::agent_depot`].
    pub session: DepotSession,
    /// The command, with a bare depot program name pointed at its place.
    pub command: Vec<OsString>,
    /// Whether the start path may bind its configured agent from the host
    /// (HUM-278, HUM-280); false when that agent comes from the depot.
    pub host_bind: bool,
    /// The session's scratch, for a start with a mount.
    pub scratch: Option<Scratch>,
    /// Notices for the session.
    pub warnings: Vec<Diagnostic>,
}

/// The agents whose source is the depot or locked there.
fn reserved_agents(config: &Config, lock: &SourceLock) -> Vec<ReservedAgent> {
    known_agents()
        .iter()
        .filter_map(|agent| {
            let source = effective_source(agent.id, config, lock);
            source.is_depot().then(|| ReservedAgent {
                agent: agent.id.to_owned(),
                program: agent.program.to_owned(),
                host_installs: agent.host_installs.iter().map(PathBuf::from).collect(),
                locked_by: source.locked.map(|locked| locked.by),
            })
        })
        .collect()
}

/// Which agents are reserved, which one the session takes from the depot,
/// and its mount (ADR-0023 points 1 and 3).
///
/// Without any agent on `depot` the answer is empty and the command stays as
/// it is: the plan is the one of today, byte for byte.
///
/// # Errors
///
/// `AGENT_015` when the session's own agent comes from the depot and has no
/// recipe, `AGENT_008` when it is not installed, `AGENT_013` when its depot
/// fails a check, `AGENT_024` when its npm package needs a newer Node.js than
/// the session finds and `AGENT_006` when it finds none (GitHub #307), `AGENT_017` when the agent's own command names a host
/// program of a depot agent.
pub fn plan_session(input: &DepotInput<'_>) -> Result<DepotPlan, Diagnostic> {
    let reserved = reserved_agents(input.config, input.lock);
    let mut plan = DepotPlan {
        command: input.command.to_vec(),
        host_bind: true,
        ..DepotPlan::default()
    };
    if reserved.is_empty() {
        return Ok(plan);
    }
    let is_reserved = |id: &str| reserved.iter().any(|agent| agent.agent == id);
    // The agent the start path would bind from the host: `agent.command`'s
    // program when it names a known agent, otherwise the adapter's.
    let configured = input
        .config
        .agent
        .command
        .as_ref()
        .and_then(|parts| parts.first())
        .and_then(|first| Path::new(first).file_name())
        .and_then(recipe::by_program)
        .map_or(input.adapter, |agent| agent.id);
    let session_agent = is_reserved(configured).then(|| configured.to_owned());
    plan.host_bind = session_agent.is_none();

    let first = input.command.first().map(OsString::as_os_str);
    let bare = first.filter(|word| !word.as_encoded_bytes().contains(&b'/'));
    let named = bare
        .and_then(recipe::by_program)
        .filter(|agent| is_reserved(agent.id));
    let agent_command = !input.from_caller;

    let target = if let Some(agent) = named {
        // The command names a depot agent by its bare name. A missing or
        // broken depot is then its own finding; only a named agent without a
        // recipe is left to the guard (`AGENT_017`, a host program).
        Some((agent, agent_command || agent.recipe.is_some()))
    } else if let Some(id) = session_agent.as_deref() {
        if agent_command && let Some(word) = first {
            // The agent's own command names something else than its depot
            // program: a host path, a wrapper, another program.
            return Err(host_program(id, word));
        }
        // A caller's shell gets the configured agent beside it, if it can.
        recipe::known(id).map(|agent| (agent, agent_command))
    } else {
        None
    };

    if let Some((agent, required)) = target {
        match mount_for(input, agent, &mut plan) {
            Ok(()) => {}
            Err(found) if required => return Err(found),
            Err(mut found) => {
                found.severity = Severity::Warning;
                plan.warnings.push(found);
            }
        }
        if let (Some(mount), Some(word)) = (&plan.session.mount, bare)
            && word == OsStr::new(&mount.program)
            && let Some(slot) = plan.command.first_mut()
        {
            *slot = mount.program_dst().into_os_string();
        }
    }
    plan.session.reserved = reserved;
    plan.session.session_agent = session_agent;
    plan.session.agent_command = agent_command;
    if agent_command {
        plan.session.agent_words.clone_from(&plan.command);
    }
    Ok(plan)
}

/// The mount of `agent` from its depot, with the scratch for a start.
fn mount_for(
    input: &DepotInput<'_>,
    agent: &KnownAgent,
    plan: &mut DepotPlan,
) -> Result<(), Diagnostic> {
    let Some(recipe) = agent.recipe else {
        return Err(no_recipe(agent));
    };
    let depot = Depot::of(input.paths, agent.id);
    // A start reserves the depot before it reads it, and holds the
    // reservation until the sandbox ends: `remove` waits for it.
    let reservation = match input.purpose {
        Purpose::Preview => None,
        Purpose::Start => Some(depot.reserve_for_session()?),
    };
    let installed = depot.installed()?;
    if let Some(found) = input.programs.and_then(|programs| {
        node_gate::installed_finding(agent, &depot, &installed.version, programs)
    }) {
        return Err(found);
    }
    let copied = recipe.config_env.is_some();
    let scratch_path = copied.then(|| scratch::scratch_path(input.paths, input.session));
    let scratch = match reservation {
        None => None,
        Some(reservation) if copied => Some(scratch::create(
            input.paths,
            input.session,
            &depot,
            Some(reservation),
            input.keys,
        )?),
        // No copy: the reservation alone goes with the sandbox.
        Some(reservation) => Some(Scratch::reservation_only(reservation)),
    };
    if copied && let Some(scratch) = &scratch {
        plan.session.stored_logins =
            stored_logins(agent, &recipe, scratch.path(), &mut plan.warnings);
    }
    let mut env: Vec<(String, String)> = recipe
        .config_env
        .map(|key| (key.to_owned(), DEPOT_CONFIG_DST.to_owned()))
        .into_iter()
        .collect();
    env.extend(
        recipe
            .update_off
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned())),
    );
    plan.session.stored_config = copied.then(|| depot.config_dir());
    plan.session.mount = Some(DepotMount {
        agent: agent.id.to_owned(),
        version: installed.version,
        program_dir: installed.dir,
        program: recipe.program.to_owned(),
        scratch: scratch_path,
        env,
    });
    plan.scratch = scratch;
    Ok(())
}

/// The names for [`DepotSession::stored_logins`], from the fresh copy at
/// `copy`. A login that cannot be used is a warning and no names: the agent
/// starts, and may fail over a login its configuration does not know.
fn stored_logins(
    agent: &KnownAgent,
    recipe: &DepotRecipe,
    copy: &Path,
    warnings: &mut Vec<Diagnostic>,
) -> Vec<String> {
    let (Some(file), Some(format)) = (recipe.credential_file, recipe.credential_format) else {
        return Vec::new();
    };
    let warning = Diagnostic::builder(AGENT_013, Severity::Warning);
    let warning = match credential::entry_names(copy, file, &format) {
        Ok(names) => return names,
        Err(NoLogin::Damaged) => {
            let (why, fix) = credential::damaged_login(agent);
            warning.why(why).fix(fix)
        }
        Err(NoLogin::Unread(what)) => warning.why(format!(
            "the stored login of {} could not be read for this session: {file} {what}; the agent \
             may end at its start",
            agent.display_name
        )),
    };
    warnings.push(warning.build());
    Vec::new()
}

/// `AGENT_015` for an agent without a recipe.
fn no_recipe(agent: &KnownAgent) -> Diagnostic {
    Diagnostic::builder(AGENT_015, Severity::Blocking)
        .why(format!(
            "the source of {} is the copy installed in isolation, and its adapter brings no recipe for the isolated installation yet; \
             nothing on this computer is started instead",
            agent.display_name
        ))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents source {} host",
            agent.id
        )))
        .build()
}

/// `AGENT_017` for a command that names a host program of a depot agent.
pub(crate) fn host_program(agent: &str, named: &OsStr) -> Diagnostic {
    let program = recipe::known(agent).map_or(agent, |known| known.program);
    Diagnostic::builder(AGENT_017, Severity::Blocking)
        .why(format!(
            "the source of {agent} is the copy installed in isolation, and the command names {}, a program of the \
             host; only the copy installed in isolation, by its bare name {program}, starts",
            named.to_string_lossy()
        ))
        .maybe_fix(crate::agent::command_fix(program))
        .build()
}

/// The notices at load (HUM-518): `depot` for an agent without a recipe is
/// valid, says `AGENT_015` as a warning, and a start with it stops there.
/// Daemon and CLI add them to what loading the configuration reports.
#[must_use]
pub fn load_notices(config: &Config) -> Vec<Diagnostic> {
    humanitl_config::agents::depot_notices(config, |agent| {
        recipe::known(agent).is_some_and(|known| known.recipe.is_some())
    })
}

/// `AGENT_017` for a bind that brings a host install of a depot agent into
/// the sandbox under another path.
pub(crate) fn host_bind(agent: &str, src: &Path, dst: &Path) -> Diagnostic {
    Diagnostic::builder(AGENT_017, Severity::Blocking)
        .why(format!(
            "the source of {agent} is the copy installed in isolation, and the plan binds {} at {}, which is or holds \
             a host install of it; only the copy installed in isolation starts",
            src.display(),
            dst.display()
        ))
        .build()
}

/// The agents as the status lists them: every registered one.
#[must_use]
pub fn registered() -> &'static [KnownAgent] {
    known_agents()
}

#[cfg(test)]
mod tests;
