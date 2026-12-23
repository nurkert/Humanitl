//! Install and update of a depot agent as a maintenance run (ADR-0023
//! point 5, HUM-519).
//!
//! An install never runs on the host. The daemon prepares a run
//! ([`prepare`]) whose parts a sandbox session carries like any other:
//!
//! - a work directory of its own as `HOME` ([`MaintenanceRun::home`], bound
//!   writable at [`MAINTENANCE_HOME_DST`]); no project, no data of the host;
//! - one command, `/bin/sh -c <script>` ([`MaintenanceRun::command`]): the
//!   adapter's [`InstallRecipe::script`], which only downloads; the run
//!   reports no verdict, and the daemon reads none from it;
//! - the variables of the recipe's contract ([`MaintenanceRun::env`]);
//! - `allow` rules for exactly the recipe's hosts, valid for this run's
//!   session and no other ([`MaintenanceRun::session_rules`]); every other
//!   request of the run is held like in any session, and nothing touches the
//!   stored rules.
//!
//! After the run the daemon takes the result over ([`MaintenanceRun::commit`]):
//! the tree checks of [`super::adopt`] on a copy of its own, the vendor's
//! signature checked by the daemon with the host's `gpg` on that copy
//! ([`super::verify`]), the checksum against the verified manifest, the
//! manifest of the depot, `program/<version>/`, then `current`. Every
//! failure is `AGENT_011` with its step, and leaves the depot as it was.
//!
//! Before the run starts, the caller asks
//! [`MaintenanceRun::check_host_programs`]: a program of the host the run
//! needs and will not find is `AGENT_021`, and no sandbox starts (GitHub
//! #188, [`super::host_programs`]). A run that ended with an error names its
//! exit status and the end of its output in `AGENT_011`
//! ([`super::run_output`]).
//!
//! An agent that comes as an npm package runs on the Node.js of this
//! computer. Where the one a session finds is too old for the release, the
//! run ends with `AGENT_024` before anything is taken over (GitHub #307,
//! [`super::node_gate`]).
//!
//! A prepared run holds two locks until it is committed or dropped: the
//! maintenance lock of the agent (one run or switch at a time) and a shared
//! reservation of the depot, so `agents remove` cannot pull the depot from
//! under an update.
//!
//! **The version is pinned.** `install` refuses a depot that holds a version
//! already; only `update` changes it. An update to a version the depot still
//! holds switches back without a run ([`Maintenance::Switch`]).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};

use humanitl_config::Paths;
use humanitl_core::diagnostics::codes::{AGENT_008, AGENT_015, AGENT_018};
use humanitl_core::ids::{RuleId, SessionId};
use humanitl_core::rule::{Action, Expiry, HostPattern, Matcher, Rule};
use humanitl_core::{Diagnostic, FixAction, HostName, Method, Scheme, Severity};

use super::adopt::{self, Staging, Step, failed};
use super::host_programs::{self, HostSearch};
use super::node_gate::{Look, NodeGate};
use super::recipe::{
    HostPlatform, InstallAnchor, InstallPath, InstallRecipe, KnownAgent, VendorInstaller,
    VendorSource, VendorVersion,
};
use super::run_output::RunEnd;
use super::run_step::RunStep;
use super::store::{Depot, MANIFEST_CAP, MANIFEST_FILE, Manifest, Reservation, version_name_ok};
use super::verify;
use crate::agent::node::SessionNode;

/// Where the run's work directory lies in the sandbox: its `HOME`. Under
/// `/run/humanitl`, which never comes from the host.
pub const MAINTENANCE_HOME_DST: &str = "/run/humanitl/agent-home";

/// The result directory, relative to `HOME`.
pub const OUT_DIR: &str = "out";

/// The home of a vendor's installer inside the run's work directory
/// (GitHub #202): empty at the start, its content the tree the daemon takes
/// over.
pub const VENDOR_HOME_DIR: &str = "home";

/// The answer of the vendor's program to its version words, relative to the
/// result directory (GitHub #202).
pub const VERSION_OUTPUT: &str = "version-output";

/// The mark the run's `sudo` leaves in the work directory (GitHub #202).
pub const SUDO_MARK: &str = "sudo-asked";

/// The mark a recipe leaves in the work directory when the vendor's version
/// is one Humanitl does not install (GitHub #266): the finding then
/// suggests no command, since the same install would fail the same way.
pub const UNSUPPORTED_MARK: &str = "unsupported-version";

/// The variables of the recipe's contract.
pub const ENV_VERSION: &str = "HUMANITL_DEPOT_VERSION";
/// The vendor's name of the platform.
pub const ENV_PLATFORM: &str = "HUMANITL_DEPOT_PLATFORM";
/// The result directory in the sandbox.
pub const ENV_OUT: &str = "HUMANITL_DEPOT_OUT";

/// What a maintenance run does (ADR-0023 point 5). A caller that maps a
/// task to words of its own (`as_str`, the protocol's operations) matches
/// every variant, so a new one shows up there at compile time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaintenanceTask {
    /// The first install; refused when the depot holds a version.
    Install,
    /// A new version, or back to one the depot holds.
    Update,
    /// A login with the depot program (HUM-520, [`super::account`]): only
    /// the checked credential file goes back.
    Login,
    /// A run of the agent on a writable copy of its configuration, taken
    /// over only after confirmation (HUM-520, [`super::account`]).
    Config,
}

impl MaintenanceTask {
    /// The word of the CLI: `install`, `update`, `login` or `config`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Update => "update",
            Self::Login => "login",
            Self::Config => "config",
        }
    }

    /// Whether the run starts the depot program (login and configuration)
    /// rather than an install recipe.
    #[must_use]
    pub const fn runs_agent(self) -> bool {
        matches!(self, Self::Login | Self::Config)
    }
}

/// The session kind of a maintenance run: which agent, which task. A
/// session of this kind has no `/work`, its `HOME` is the run's work
/// directory, its network goes only through the proxy, and it carries no
/// briefing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotMaintenance {
    /// The agent's identifier.
    pub agent: String,
    /// The task.
    pub task: MaintenanceTask,
}

/// What [`prepare`] decided.
#[derive(Debug)]
pub enum Maintenance {
    /// A run in a sandbox.
    Run(Box<MaintenanceRun>),
    /// The depot holds the asked version already: `current` switches to it
    /// without a run ([`switch`]).
    Switch {
        /// The version.
        version: String,
    },
    /// The asked version is the current one; nothing to do.
    Current {
        /// The version.
        version: String,
    },
}

/// A prepared run: its work directory, command, environment and rules. The
/// work directory goes with this value.
#[derive(Debug)]
pub struct MaintenanceRun {
    agent: &'static KnownAgent,
    install: InstallRecipe,
    /// The vendor's installer, when the run takes that path (GitHub #202);
    /// `install` is then its [`VendorInstaller::run_recipe`].
    vendor: Option<VendorInstaller>,
    kind: DepotMaintenance,
    requested: Option<String>,
    session: SessionId,
    platform: &'static str,
    depot: Depot,
    work: PathBuf,
    /// The host's `gpg`, which verifies a signed recipe's download.
    gpg: Option<humanitl_config::system_tool::SystemTool>,
    /// The Node.js a session would start the agent with (GitHub #307);
    /// unknown until [`MaintenanceRun::with_session_node`].
    node: SessionNode,
    /// Held from preparing to the end: one run or switch per agent at a
    /// time.
    _lock: Reservation,
    /// A shared reservation of the depot from preparing to the takeover:
    /// a removal waits for it.
    hold: Option<Reservation>,
}

/// What a takeover changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    /// The version `current` names now.
    pub version: String,
    /// The version it named before, if any.
    pub previous: Option<String>,
    /// The versions removed because no session used them.
    pub pruned: Vec<String>,
    /// The manifest written.
    pub manifest: Manifest,
}

/// What a caller asks.
#[derive(Debug, Clone, Copy)]
pub struct MaintenanceRequest<'a> {
    /// The daemon's paths.
    pub paths: &'a Paths,
    /// The agent's identifier.
    pub agent: &'a str,
    /// Install or update.
    pub task: MaintenanceTask,
    /// The version asked for; `None` for the vendor's current one.
    pub version: Option<&'a str>,
    /// The session the run will be.
    pub session: SessionId,
    /// The install path the person chose, `agents.<id>.install`
    /// (GitHub #202).
    pub install: humanitl_config::AgentInstall,
}

/// Prepares an install or update of `request.agent`.
///
/// # Errors
///
/// `CONFIG`-free findings only: `AGENT_015` for an agent without an install
/// recipe or a platform the vendor does not build for, `AGENT_011` at the
/// step `pin` for an install over an installed version or a version name
/// that is none, `AGENT_008` for an update without an install, `AGENT_013`
/// for a depot that fails its checks, `AGENT_011` at the step `run` while
/// another run of the agent is prepared.
pub fn prepare(request: &MaintenanceRequest<'_>) -> Result<Maintenance, Diagnostic> {
    prepare_at(
        request,
        Depot::of(request.paths, request.agent),
        host_platform(),
    )
}

/// [`prepare`] for the agent `entry` names, its install recipe included;
/// `request.agent` is ignored. The daemon takes its agents from
/// [`super::known_agents`]; its end-to-end tests give a stand-in recipe this way
/// (HUM-563).
///
/// # Errors
///
/// As [`prepare`].
pub fn prepare_known(
    request: &MaintenanceRequest<'_>,
    entry: &'static KnownAgent,
) -> Result<Maintenance, Diagnostic> {
    prepare_for(
        request,
        entry,
        Depot::of(request.paths, entry.id),
        host_platform(),
    )
}

/// [`prepare`] with an explicit depot and platform; for tests.
pub(crate) fn prepare_at(
    request: &MaintenanceRequest<'_>,
    depot: Depot,
    platform: Option<HostPlatform>,
) -> Result<Maintenance, Diagnostic> {
    let agent = super::recipe::known(request.agent).ok_or_else(|| {
        Diagnostic::builder(AGENT_015, Severity::Error)
            .why(format!(
                "{:?} is no agent of the isolated installation",
                request.agent
            ))
            .build()
    })?;
    prepare_for(request, agent, depot, platform)
}

pub(crate) fn prepare_for(
    request: &MaintenanceRequest<'_>,
    agent: &'static KnownAgent,
    depot: Depot,
    platform: Option<HostPlatform>,
) -> Result<Maintenance, Diagnostic> {
    if request.task.runs_agent() {
        return Err(Diagnostic::builder(AGENT_015, Severity::Error)
            .why(format!(
                "a {} run of {} is no install; it is prepared as a run of the agent",
                request.task.as_str(),
                agent.display_name
            ))
            .build());
    }
    let path = agent
        .recipe
        .ok_or(super::recipe::NoInstallPath(
            crate::agent::descriptor::NO_RECIPE,
        ))
        .and_then(|recipe| recipe.install_path(request.install))
        .map_err(|why| no_install_recipe(agent, request.install, why.0))?;
    let (install, vendor) = match path {
        InstallPath::Verified(install) => (install, None),
        InstallPath::Vendor(vendor) => (vendor.run_recipe(), Some(vendor)),
    };
    if let Some(version) = request.version
        && !version_name_ok(version)
    {
        return Err(failed(
            agent.id,
            Step::Pin,
            &format!("{version:?} is no version name"),
        ));
    }
    if let (Some(version), Some(vendor)) = (request.version, vendor) {
        takes_version(request, agent, &vendor, version)?;
    }
    let platform_name = platform
        .and_then(|platform| {
            install
                .platforms
                .iter()
                .find(|(known, _)| *known == platform)
                .map(|(_, name)| *name)
        })
        .ok_or_else(|| {
            Diagnostic::builder(AGENT_015, Severity::Error)
                .why(format!(
                    "the vendor of {} builds for no platform the background service runs on ({:?})",
                    agent.display_name, platform
                ))
                .build()
        })?;
    if let Some(decided) = pinned(request, agent, &depot)? {
        return Ok(decided);
    }
    let lock = maintenance_lock(&depot)?;
    let hold = depot.reserve_for_session()?;
    let work = work_dir(request.paths, agent.id, request.session);
    let _ = std::fs::remove_dir_all(&work);
    for dir in [
        work.parent().map(Path::to_path_buf),
        Some(work.clone()),
        Some(work.join(OUT_DIR)),
    ]
    .into_iter()
    .flatten()
    {
        adopt::make_dir(&dir).map_err(|err| {
            failed(
                agent.id,
                Step::Run,
                &format!("{} cannot be created ({err})", dir.display()),
            )
        })?;
    }
    Ok(Maintenance::Run(Box::new(MaintenanceRun {
        agent,
        install,
        vendor,
        kind: DepotMaintenance {
            agent: agent.id.to_owned(),
            task: request.task,
        },
        requested: request.version.map(ToOwned::to_owned),
        session: request.session,
        platform: platform_name,
        depot,
        work,
        gpg: super::verify::host_gpg(),
        node: SessionNode::Unknown,
        _lock: lock,
        hold: Some(hold),
    })))
}

/// A version asked for goes only to a vendor's installer that can fetch one
/// (GitHub #202); a script that installs only the vendor's current version
/// is refused before anything runs.
fn takes_version(
    request: &MaintenanceRequest<'_>,
    agent: &KnownAgent,
    vendor: &VendorInstaller,
    version: &str,
) -> Result<(), Diagnostic> {
    if vendor.takes_version() {
        return Ok(());
    }
    let mut found = failed(
        agent.id,
        Step::Pin,
        &format!(
            "version {version} was asked for, and the vendor's install script of {} installs \
             only the vendor's current version",
            agent.display_name
        ),
    );
    found.fix = Some(FixAction::CopyCommand(format!(
        "humanitl agents {} {}",
        request.task.as_str(),
        agent.id
    )));
    Err(found)
}

/// The pin of the version (ADR-0023 point 5): an install over an installed
/// version is refused, an update needs an install; an update to the current
/// version or to one the depot holds needs no run. `None`: a run follows.
fn pinned(
    request: &MaintenanceRequest<'_>,
    agent: &KnownAgent,
    depot: &Depot,
) -> Result<Option<Maintenance>, Diagnostic> {
    let installed = match depot.installed() {
        Ok(installed) => Some(installed),
        Err(found) if found.code == AGENT_008 => None,
        Err(found) => return Err(found),
    };
    match (request.task, &installed) {
        (MaintenanceTask::Install, Some(installed)) => {
            let mut found = failed(
                agent.id,
                Step::Pin,
                &format!(
                    "the isolated installation holds version {} already, and only an update \
                     changes it",
                    installed.version
                ),
            );
            found.fix = Some(FixAction::CopyCommand(format!(
                "humanitl agents update {}",
                agent.id
            )));
            return Err(found);
        }
        (MaintenanceTask::Update, None) => {
            return Err(Diagnostic::builder(AGENT_008, Severity::Error)
                .why(format!(
                    "the isolated installation holds no version of {} to update",
                    agent.display_name
                ))
                .fix(FixAction::CopyCommand(format!(
                    "humanitl agents install {}",
                    agent.id
                )))
                .build());
        }
        (MaintenanceTask::Update, Some(installed)) => {
            if let Some(version) = request.version {
                if version == installed.version {
                    return Ok(Some(Maintenance::Current {
                        version: version.to_owned(),
                    }));
                }
                if std::fs::symlink_metadata(depot.program_dir().join(version))
                    .is_ok_and(|meta| meta.is_dir())
                {
                    return Ok(Some(Maintenance::Switch {
                        version: version.to_owned(),
                    }));
                }
            }
        }
        (MaintenanceTask::Install, None)
        | (MaintenanceTask::Login | MaintenanceTask::Config, _) => {}
    }
    Ok(None)
}

/// Switches `current` to a version the depot holds, after checking it like
/// a start would (an update back, `agents update <id> --version <old>`).
///
/// # Errors
///
/// `AGENT_013` for a depot or version that fails its checks, `AGENT_011`
/// when the switch fails.
pub fn switch(paths: &Paths, agent: &str, version: &str) -> Result<Committed, Diagnostic> {
    switch_in(&Depot::of(paths, agent), version)
}

pub(crate) fn switch_in(depot: &Depot, version: &str) -> Result<Committed, Diagnostic> {
    // Serialised with every run of the agent: a takeover and its pruning
    // never see `current` change under them.
    let _lock = maintenance_lock(depot)?;
    let _hold = depot.reserve_for_session()?;
    adopt::recover(depot);
    let previous = depot.installed()?.version;
    let manifest = super::store::read_manifest(depot, version)?;
    switch_or_back(depot, version, Some(&previous)).map_err(|failed| failed.found)?;
    Ok(Committed {
        version: version.to_owned(),
        previous: Some(previous),
        pruned: Vec::new(),
        manifest,
    })
}

impl MaintenanceRun {
    /// The session kind.
    #[must_use]
    pub fn kind(&self) -> &DepotMaintenance {
        &self.kind
    }

    /// The agent this run installs or updates.
    #[must_use]
    pub fn agent(&self) -> &'static KnownAgent {
        self.agent
    }

    /// The hosts the run may reach without a hold, from the recipe.
    #[must_use]
    pub fn hosts(&self) -> Vec<&'static str> {
        self.install.hosts.iter().map(|host| host.host).collect()
    }

    /// The work directory on the host, bound writable at
    /// [`MAINTENANCE_HOME_DST`] as the run's `HOME`.
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.work
    }

    /// The command of the run.
    #[must_use]
    pub fn command(&self) -> Vec<OsString> {
        vec![
            OsString::from("/bin/sh"),
            OsString::from("-c"),
            OsString::from(self.script()),
        ]
    }

    /// The variables of the run, for a `HOME` at [`MAINTENANCE_HOME_DST`].
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        self.env_for(Path::new(MAINTENANCE_HOME_DST))
    }

    /// The variables of the run for a `HOME` at `home`.
    pub(crate) fn env_for(&self, home: &Path) -> Vec<(String, String)> {
        let mut env = vec![
            ("HOME".to_owned(), home.display().to_string()),
            (
                ENV_VERSION.to_owned(),
                self.requested.clone().unwrap_or_default(),
            ),
            (ENV_PLATFORM.to_owned(), self.platform.to_owned()),
            (ENV_OUT.to_owned(), home.join(OUT_DIR).display().to_string()),
        ];
        if let Some(vendor) = &self.vendor {
            env.extend(self.vendor_env(vendor));
        }
        env
    }

    /// The variables of [`super::recipe::VENDOR_RUN_SCRIPT`] (GitHub #202):
    /// what runs, with which words, where the program lands, and how its
    /// version is asked inside the run. Every value is data of the
    /// descriptor or a checked version name; the words are plain tokens.
    fn vendor_env(&self, vendor: &VendorInstaller) -> Vec<(String, String)> {
        let (kind, source, shell) = match vendor.source {
            VendorSource::Script { url, shell, .. } => ("script", url, shell),
            VendorSource::Npm { package, .. } => ("npm", package, ""),
        };
        let probe = match vendor.version {
            VendorVersion::Program { args } => args.join(" "),
            VendorVersion::File { .. } => String::new(),
        };
        let probe_env = self
            .agent
            .recipe
            .map(|recipe| {
                recipe
                    .update_off
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        vec![
            ("HUMANITL_VENDOR_KIND".to_owned(), kind.to_owned()),
            ("HUMANITL_VENDOR_SOURCE".to_owned(), source.to_owned()),
            ("HUMANITL_VENDOR_SHELL".to_owned(), shell.to_owned()),
            (
                "HUMANITL_VENDOR_ARGS".to_owned(),
                vendor.args(self.requested.as_deref()).join(" "),
            ),
            (
                "HUMANITL_VENDOR_PROGRAM".to_owned(),
                vendor.program.to_owned(),
            ),
            ("HUMANITL_VENDOR_PROBE".to_owned(), probe),
            (
                "HUMANITL_VENDOR_NODE".to_owned(),
                if self.node == SessionNode::Unknown {
                    ""
                } else {
                    "known"
                }
                .to_owned(),
            ),
            ("HUMANITL_VENDOR_PROBE_ENV".to_owned(), probe_env),
            // npm and node read no system bundle; the proxy's CA comes this
            // way, as for a session of a Node agent.
            (
                "NODE_EXTRA_CA_CERTS".to_owned(),
                crate::profile::CA_CERT_DST.to_owned(),
            ),
        ]
    }

    /// The anchor of this run's install (GitHub #202).
    #[must_use]
    pub fn anchor(&self) -> Option<InstallAnchor> {
        if self.vendor.is_some() {
            Some(InstallAnchor::VendorScript)
        } else {
            InstallAnchor::of(&self.install)
        }
    }

    /// The script: the recipe in a subshell under `set -eu`. It only
    /// downloads; whatever else it writes, the daemon reads no verdict from
    /// it.
    #[must_use]
    pub fn script(&self) -> String {
        format!(
            "set -eu\numask 077\nout=\"${ENV_OUT}\"\nmkdir -p \"$out\"\n(\n{}\n)\n",
            self.install.script.trim_end()
        )
    }

    /// The same run, whose release has to run on the Node.js a session finds
    /// with `search` (GitHub #307). Only an npm package asks for one; for
    /// every other install nothing is looked up and nothing changes.
    ///
    /// Blocking: may start `node --version`.
    #[must_use]
    pub fn with_session_node(mut self, search: &HostSearch) -> Self {
        if self.installs_with_npm() {
            self.node = SessionNode::measure(search);
        }
        self
    }

    fn installs_with_npm(&self) -> bool {
        self.vendor
            .is_some_and(|vendor| matches!(vendor.source, VendorSource::Npm { .. }))
    }

    /// The check of the release against the Node.js of a session, for whoever
    /// watches the run; `None` when there is nothing to check.
    #[must_use]
    pub fn node_gate(&self) -> Option<NodeGate> {
        (self.installs_with_npm() && self.node != SessionNode::Unknown).then(|| {
            NodeGate::new(
                self.agent,
                self.kind.task,
                self.requested.clone(),
                self.depot.current_version(),
                self.work.clone(),
                self.node.clone(),
            )
        })
    }

    /// The same run with another `gpg` on the host; for tests.
    #[cfg(test)]
    pub(crate) fn with_gpg(
        mut self,
        gpg: Option<humanitl_config::system_tool::SystemTool>,
    ) -> Self {
        self.gpg = gpg;
        self
    }

    /// The programs of the host this run needs and will not find: those of
    /// the recipe's script as `search` finds them, and `gpg` for a signed
    /// recipe as the daemon found it when it prepared the run.
    #[must_use]
    pub fn missing_host_programs(&self, search: &HostSearch) -> Vec<&'static str> {
        search.missing(&self.install, self.platform, self.gpg.is_some())
    }

    /// Refuses the run before any sandbox starts when a program of the host
    /// is missing (GitHub #188).
    ///
    /// # Errors
    ///
    /// `AGENT_021`, naming every missing program, with the install command
    /// of the system's package manager where one is known
    /// ([`host_programs::Installer::of_this_computer`]).
    pub fn check_host_programs(&self, search: &HostSearch) -> Result<(), Diagnostic> {
        self.check_host_programs_with(search, host_programs::Installer::of_this_computer())
    }

    pub(crate) fn check_host_programs_with(
        &self,
        search: &HostSearch,
        installer: Option<host_programs::Installer>,
    ) -> Result<(), Diagnostic> {
        let missing = self.missing_host_programs(search);
        if missing.is_empty() {
            return Ok(());
        }
        Err(host_programs::refused(
            &format!(
                "the {} of {}",
                self.kind.task.as_str(),
                self.agent.display_name
            ),
            &missing,
            search,
            installer,
            Severity::Error,
        ))
    }

    /// The `allow` rules of this run: one per recipe host, `GET` and `HEAD`
    /// over HTTPS on port 443, valid only for this session
    /// ([`Expiry::Session`]). The caller adds them to the session's rules,
    /// never to the stored ones.
    #[must_use]
    pub fn session_rules(&self) -> Vec<Rule> {
        session_rules(self.agent, &self.install, self.session)
    }

    /// Takes the result of a finished run over into the depot.
    ///
    /// `end` is how the run ended ([`RunEnd`]); a run whose command did not
    /// end with status 0, or whose sandbox failed an isolation check, is
    /// refused before anything is read, and the finding carries the exit
    /// status and the end of the run's output ([`RunEnd::cause`]).
    ///
    /// # Errors
    ///
    /// `AGENT_011` with the step that failed; `AGENT_024` or `AGENT_006` when
    /// the release does not run on the Node.js of a session (GitHub #307),
    /// whichever way the run ended. The depot is then unchanged.
    pub fn commit(self, end: &RunEnd) -> Result<Committed, Diagnostic> {
        self.commit_reporting(end, &mut |_| {})
    }

    /// Wie [`MaintenanceRun::commit`]; `report` erfährt jeden Schritt der
    /// Übernahme, bevor er beginnt (GitHub #247): erst
    /// [`RunStep::CheckFiles`], dann [`RunStep::StoreVersion`], wenn eine
    /// neue Version abgelegt oder auf eine behaltene umgeschaltet wird.
    ///
    /// # Errors
    ///
    /// Wie [`MaintenanceRun::commit`].
    pub fn commit_reporting(
        self,
        end: &RunEnd,
        report: &mut dyn FnMut(RunStep),
    ) -> Result<Committed, Diagnostic> {
        self.commit_reporting_at(end.clone(), &now(), report)
    }

    /// [`MaintenanceRun::commit`] zu einer festen Zeit, ohne Schritte; für
    /// Tests.
    #[cfg(test)]
    pub(crate) fn commit_at(
        self,
        end: impl Into<RunEnd>,
        at: &str,
    ) -> Result<Committed, Diagnostic> {
        self.commit_reporting_at(end, at, &mut |_| {})
    }

    fn commit_reporting_at(
        mut self,
        end: impl Into<RunEnd>,
        at: &str,
        report: &mut dyn FnMut(RunStep),
    ) -> Result<Committed, Diagnostic> {
        let agent = self.agent.id;
        let end = end.into();
        // Before the end of the run counts: whoever watched it may have ended
        // it for this reason.
        let gate = self.node_gate();
        if let Some(Look::Refused(found)) = gate.as_ref().map(NodeGate::look) {
            return Err(*found);
        }
        if !end.succeeded() {
            let mut cause = end.cause();
            let mut found_fix = true;
            if self.vendor.is_some() && std::fs::symlink_metadata(self.work.join(SUDO_MARK)).is_ok()
            {
                cause.push_str(
                    "; the vendor's install script asked for sudo, which a maintenance run never \
                     has: it runs without any privilege, and an install that needs one cannot be \
                     taken over",
                );
                found_fix = false;
            }
            if std::fs::symlink_metadata(self.work.join(UNSUPPORTED_MARK)).is_ok() {
                found_fix = false;
            }
            let mut found = failed(agent, Step::Run, &cause);
            if !found_fix {
                found.fix = None;
            }
            return Err(found);
        }
        let name = self.agent.display_name;
        report(RunStep::CheckFiles {
            agent: name.to_owned(),
        });
        let result = self.read_result()?;
        // The package itself, for a run that learned nothing from the
        // registry before.
        if let Some(found) =
            gate.and_then(|gate| gate.look_at_tree(result.program.as_fd(), &result.version))
        {
            return Err(found);
        }
        let depot = self.depot.clone();
        // The signature first: the version of a signed install is the one
        // the verified manifest names, and every decision below uses it.
        let verified = self.verify_download(&depot, &result)?;
        self.check_list(&result)?;
        adopt::recover(&depot);
        let previous = match depot.installed() {
            Ok(installed) => Some(installed.version),
            Err(found) if found.code == AGENT_008 => None,
            Err(found) => return Err(found),
        };
        let version = result.version.clone();
        match (self.kind.task, &previous) {
            (MaintenanceTask::Install, Some(_)) => {
                return Err(failed(
                    agent,
                    Step::Pin,
                    "another run installed a version meanwhile, and only an update changes it",
                ));
            }
            (MaintenanceTask::Update, None) => {
                return Err(failed(
                    agent,
                    Step::Pin,
                    "the isolated installation holds no installed version any more, so there is \
                     nothing to update",
                ));
            }
            _ => {}
        }
        if previous.as_deref() == Some(version.as_str()) {
            let manifest = super::store::read_manifest(&depot, &version)?;
            return Ok(Committed {
                version,
                previous,
                pruned: Vec::new(),
                manifest,
            });
        }
        report(RunStep::StoreVersion {
            agent: name.to_owned(),
            version: version.clone(),
        });
        let manifest = if std::fs::symlink_metadata(depot.program_dir().join(&version)).is_ok() {
            // Back to a version the depot still holds, checked at its own
            // install: the download is discarded.
            let kept = super::store::read_manifest(&depot, &version)?;
            switch_or_back(&depot, &version, previous.as_deref()).map_err(|failed| failed.found)?;
            kept
        } else {
            let (staging, manifest) = self.stage(&depot, result, verified.as_ref(), at)?;
            publish(&depot, staging, &version, &mut self.hold)?;
            manifest
        };
        // The takeover is done; the pruning needs the depot for itself.
        drop(self.hold.take());
        let pruned = prune_unused(&depot, &[version.as_str()], previous.as_deref());
        Ok(Committed {
            version,
            previous,
            pruned,
            manifest,
        })
    }

    /// Reads what the run left: the version, the program tree, and for a
    /// signed recipe the files to verify. No verdict of the run is read.
    fn read_result(&self) -> Result<RunResult, Diagnostic> {
        let agent = self.agent.id;
        let home = adopt::open_dir(&self.work).map_err(|err| {
            failed(
                agent,
                Step::Result,
                &format!("the working directory of the maintenance run cannot be opened ({err})"),
            )
        })?;
        let out =
            adopt::open_dir_at(home.as_fd(), std::ffi::OsStr::new(OUT_DIR)).map_err(|err| {
                failed(
                    agent,
                    Step::Result,
                    &format!("{OUT_DIR}/ cannot be opened ({err})"),
                )
            })?;
        let read = |rel: &str| {
            adopt::read_small(out.as_fd(), Path::new(rel), adopt::SMALL_FILE_CAP)
                .map_err(|what| failed(agent, Step::Result, &what))
        };
        let version = if let Some(vendor) = &self.vendor {
            self.vendor_version(vendor, home.as_fd(), out.as_fd())?
        } else {
            let version = read("version")?.ok_or_else(|| {
                failed(agent, Step::Result, "the maintenance run named no version")
            })?;
            String::from_utf8_lossy(&version).trim().to_owned()
        };
        if !version_name_ok(&version) {
            return Err(failed(
                agent,
                Step::Result,
                &format!("the maintenance run named {version:?}, which is no version name"),
            ));
        }
        if let Some(asked) = &self.requested
            && *asked != version
        {
            return Err(failed(
                agent,
                Step::Pin,
                &format!(
                    "version {asked} was asked for, and the maintenance run installed {version}"
                ),
            ));
        }
        let signed = if self.install.signature.is_some() {
            let mut files = Vec::new();
            for name in [verify::MANIFEST, verify::SIGNATURE, verify::KEY] {
                let bytes = read(&format!("signed/{name}"))?.ok_or_else(|| {
                    failed(
                        agent,
                        Step::Signature,
                        &format!("the maintenance run left no signed/{name} of the vendor"),
                    )
                })?;
                files.push((name, bytes));
            }
            Some(files)
        } else {
            None
        };
        // The vendor's installer wrote into its own home; a verified
        // recipe's run leaves its tree under `out/program/`.
        let (parent, tree) = if self.vendor.is_some() {
            (home.as_fd(), VENDOR_HOME_DIR)
        } else {
            (out.as_fd(), "program")
        };
        let program = adopt::open_dir_at(parent, std::ffi::OsStr::new(tree)).map_err(|err| {
            failed(
                agent,
                Step::Result,
                &format!("{tree}/ cannot be opened ({err})"),
            )
        })?;
        let checked = if self.install.checksums.is_some() || self.install.release_digest.is_some() {
            Some(self.read_checked(out.as_fd())?)
        } else {
            None
        };
        Ok(RunResult {
            version,
            signed,
            checked,
            program,
        })
    }

    /// The version of a vendor's install (GitHub #202): from the vendor's
    /// version file in the run's home, read without following a link, or
    /// from the program's answer the run asked inside its sandbox. Like an
    /// unsigned recipe's version it is the run's word, checked for its form
    /// and against the version asked for.
    fn vendor_version(
        &self,
        vendor: &VendorInstaller,
        home: std::os::fd::BorrowedFd<'_>,
        out: std::os::fd::BorrowedFd<'_>,
    ) -> Result<String, Diagnostic> {
        let agent = self.agent.id;
        match vendor.version {
            VendorVersion::File { path, pointer } => {
                let rel = Path::new(VENDOR_HOME_DIR).join(path);
                let bytes = adopt::read_small(home, &rel, adopt::SMALL_FILE_CAP)
                    .map_err(|what| failed(agent, Step::Result, &what))?
                    .ok_or_else(|| {
                        failed(
                            agent,
                            Step::Result,
                            &format!("the vendor's install left no version file {path}"),
                        )
                    })?;
                match pointer {
                    Some(pointer) => adopt::vendor_version(&bytes, pointer)
                        .map_err(|why| failed(agent, Step::Result, &why)),
                    None => Ok(String::from_utf8_lossy(&bytes)
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .trim_start_matches('v')
                        .to_owned()),
                }
            }
            VendorVersion::Program { args } => {
                let bytes =
                    adopt::read_small(out, Path::new(VERSION_OUTPUT), adopt::SMALL_FILE_CAP)
                        .map_err(|what| failed(agent, Step::Result, &what))?
                        .unwrap_or_default();
                version_in_output(&String::from_utf8_lossy(&bytes)).ok_or_else(|| {
                    failed(
                        agent,
                        Step::Result,
                        &format!(
                            "{} {} named no version inside the maintenance run",
                            vendor.program,
                            args.join(" ")
                        ),
                    )
                })
            }
        }
    }

    /// Reads the files of a checksum list from the run's result: metadata
    /// and list as bytes, the archive only as its SHA-256, which the daemon
    /// computes from the bytes it reads (HUM-566).
    fn read_checked(&self, out: std::os::fd::BorrowedFd<'_>) -> Result<Checked, Diagnostic> {
        let agent = self.agent.id;
        let missing = |name: &str| {
            failed(
                agent,
                Step::Checksum,
                &format!(
                    "the maintenance run left no {}/{name} of the vendor",
                    super::checksums::DIR
                ),
            )
        };
        let path = |name: &str| Path::new(super::checksums::DIR).join(name);
        let read = |name: &str| {
            adopt::read_small(out, &path(name), adopt::SMALL_FILE_CAP)
                .map_err(|what| failed(agent, Step::Checksum, &what))?
                .ok_or_else(|| missing(name))
        };
        let metadata = read(super::checksums::METADATA)?;
        // GitHub's release digest (#110) has no list: metadata and archive
        // are the whole chain.
        let list = if self.install.checksums.is_some() {
            read(super::checksums::LIST)?
        } else {
            Vec::new()
        };
        let archive_sha256 = adopt::sha256_at(
            out,
            &path(super::checksums::ARCHIVE),
            adopt::MAX_PROGRAM_BYTES,
        )
        .map_err(|what| failed(agent, Step::Checksum, &what))?
        .ok_or_else(|| missing(super::checksums::ARCHIVE))?;
        Ok(Checked {
            metadata,
            list,
            archive_sha256,
        })
    }

    /// Checks the chain of a checksum list on the daemon's own reading
    /// ([`super::checksums::check`]) or of GitHub's release digest
    /// ([`super::checksums::check_release_digest`]); nothing for a recipe
    /// without either.
    fn check_list(&self, result: &RunResult) -> Result<(), Diagnostic> {
        let agent = self.agent.id;
        let Some(checked) = &result.checked else {
            return Ok(());
        };
        let found = if let Some(spec) = self.install.checksums {
            super::checksums::check(
                &spec,
                self.platform,
                &result.version,
                &checked.metadata,
                &checked.list,
                &checked.archive_sha256,
            )
        } else if let Some(spec) = self.install.release_digest {
            super::checksums::check_release_digest(
                &spec,
                self.platform,
                &result.version,
                &checked.metadata,
                &checked.archive_sha256,
            )
        } else {
            return Ok(());
        };
        found.map_err(|found| match found {
            super::checksums::Failed::Version(what) => failed(agent, Step::Pin, &what),
            super::checksums::Failed::Checksum(what) => failed(agent, Step::Checksum, &what),
        })
    }

    /// Copies the program tree into a staging directory with its checks,
    /// verifies the vendor's signature on a copy of the daemon's own, compares
    /// the staged program's SHA-256 with the verified manifest, and writes the
    /// depot's manifest into the staging directory.
    fn stage(
        &self,
        depot: &Depot,
        result: RunResult,
        verified: Option<&Verified>,
        at: &str,
    ) -> Result<(Staging, Manifest), Diagnostic> {
        let agent = self.agent.id;
        let staging = Staging::new(depot).map_err(|err| private(agent, &err))?;
        let mut files = BTreeMap::new();
        let rules = if self.vendor.is_some() {
            adopt::TreeRules::vendor_home(
                &Path::new(MAINTENANCE_HOME_DST).join(VENDOR_HOME_DIR),
                super::recipe::SHELL_PROFILE_FILES,
            )
        } else {
            adopt::TreeRules::default()
        };
        adopt::take_tree_with(
            agent,
            result.program.as_fd(),
            staging.path(),
            &mut files,
            &rules,
        )?;
        // A vendor's installer may reach its program through a link inside
        // the tree (npm's `bin/`): the file it names counts.
        let program_file = if self.vendor.is_some() {
            adopt::resolve_inside(staging.path(), self.install.program)
        } else {
            Some(self.install.program.to_owned())
        };
        let Some(sum) = program_file.and_then(|file| files.get(&file).cloned()) else {
            return Err(failed(
                agent,
                Step::Result,
                &format!(
                    "the program tree holds no regular file {}",
                    self.install.program
                ),
            ));
        };
        if self.vendor.is_some() && !adopt::executable_inside(staging.path(), self.install.program)
        {
            return Err(failed(
                agent,
                Step::Result,
                &format!(
                    "{} in the program tree is not executable",
                    self.install.program
                ),
            ));
        }
        for path in self.install.expected {
            let present = if self.vendor.is_some() {
                adopt::resolve_inside(staging.path(), path)
                    .is_some_and(|file| files.contains_key(&file))
            } else {
                files.contains_key(*path)
            };
            if !present {
                return Err(failed(
                    agent,
                    Step::Tree,
                    &format!(
                        "the program tree holds no regular file {path}, which the recipe \
                         expects beside the program"
                    ),
                ));
            }
        }
        self.name_program(staging.path())?;
        if let Some(verified) = verified
            && sum != verified.checksum
        {
            return Err(failed(
                agent,
                Step::Checksum,
                &format!(
                    "the SHA-256 of {} is {sum}, and the vendor's signed manifest names {}",
                    self.install.program, verified.checksum
                ),
            ));
        }
        let signed_by = verified.map(|verified| verified.signed_by.clone());
        let manifest = Manifest {
            version: result.version,
            source: self.install.source.to_owned(),
            files,
            signature: if signed_by.is_some() {
                "verified".to_owned()
            } else {
                "unsigned".to_owned()
            },
            signed_by: signed_by.unwrap_or_default(),
            installed_at: at.to_owned(),
            anchor: self
                .anchor()
                .map(InstallAnchor::as_str)
                .unwrap_or_default()
                .to_owned(),
        };
        write_manifest(&staging.path().join(MANIFEST_FILE), &manifest)
            .and_then(|()| {
                adopt::sync_dir(staging.path())
                    .map_err(|err| format!("the staging directory cannot be synced ({err})"))
            })
            .map_err(|what| failed(agent, Step::Commit, &what))?;
        Ok((staging, manifest))
    }

    /// Puts the daemon's link `<program>` at the top of the staged tree to
    /// [`InstallRecipe::program`] where that lies deeper (`codex ->
    /// bin/codex`, HUM-566), so the session finds the program by its name.
    /// The run may not name it itself: an entry of that name in the tree is
    /// refused.
    fn name_program(&self, staged: &Path) -> Result<(), Diagnostic> {
        let agent = self.agent.id;
        let Some(name) = self.agent.recipe.map(|recipe| recipe.program) else {
            return Ok(());
        };
        if name == self.install.program {
            return Ok(());
        }
        let link = staged.join(name);
        if std::fs::symlink_metadata(&link).is_ok() {
            return Err(failed(
                agent,
                Step::Tree,
                &format!(
                    "program/{name} exists in the tree, and only the background service names the \
                     program (a link to {})",
                    self.install.program
                ),
            ));
        }
        std::os::unix::fs::symlink(self.install.program, &link)
            .and_then(|()| adopt::sync_dir(staged))
            .map_err(|err| {
                failed(
                    agent,
                    Step::Commit,
                    &format!("the link program/{name} cannot be made ({err})"),
                )
            })
    }

    /// Verifies a signed recipe's download on the daemon's own copy
    /// ([`verify::verify`]) and reads version and checksum from the verified
    /// manifest. The version must be the one the run named (and so the one
    /// asked for): a run cannot label an authentic older release as a newer
    /// one. `None` for an unsigned recipe.
    fn verify_download(
        &self,
        depot: &Depot,
        result: &RunResult,
    ) -> Result<Option<Verified>, Diagnostic> {
        let agent = self.agent.id;
        let (Some(signature), Some(signed)) = (self.install.signature, &result.signed) else {
            return Ok(None);
        };
        let verify_dir = Staging::for_verify(depot).map_err(|err| private(agent, &err))?;
        for (name, bytes) in signed {
            write_private(&verify_dir.path().join(name), bytes)
                .map_err(|what| failed(agent, Step::Signature, &what))?;
        }
        verify::verify(self.gpg.as_ref(), verify_dir.path(), signature.fingerprint)
            .map_err(|why| failed(agent, Step::Signature, &why))?;
        // Version and checksum come from the bytes gpg verified, the
        // daemon's copy, never from the run's directory again.
        let manifest = signed
            .iter()
            .find(|(name, _)| *name == verify::MANIFEST)
            .map(|(_, bytes)| bytes.as_slice())
            .unwrap_or_default();
        let version = adopt::vendor_version(manifest, signature.version_pointer)
            .map_err(|why| failed(agent, Step::Signature, &why))?;
        if version != result.version {
            return Err(failed(
                agent,
                Step::Signature,
                &format!(
                    "the maintenance run named version {}, and the vendor's signed manifest names \
                     {version}",
                    result.version
                ),
            ));
        }
        let checksum = adopt::vendor_checksum(manifest, signature.checksum_pointer, self.platform)
            .map_err(|why| failed(agent, Step::Checksum, &why))?;
        Ok(Some(Verified {
            checksum,
            signed_by: signature.fingerprint.to_owned(),
        }))
    }
}

/// What the daemon verified of a signed download.
#[derive(Debug)]
struct Verified {
    /// The program's SHA-256 in the verified manifest.
    checksum: String,
    /// The fixed key that signed it.
    signed_by: String,
}

/// `AGENT_011` at the step `commit` for a private directory that cannot be
/// made.
fn private(agent: &str, err: &std::io::Error) -> Diagnostic {
    failed(
        agent,
        Step::Commit,
        &format!("a private directory of the takeover cannot be created ({err})"),
    )
}

/// What a failed switch left.
#[derive(Debug)]
struct SwitchFailed {
    found: Diagnostic,
    /// `current` may name the new version: setting it back failed too.
    uncertain: bool,
}

/// Switches `current` to `version`; when that fails, sets it back to
/// `previous`, since the `rename` may have happened before the failure.
/// When setting it back fails too, the finding says the depot may be
/// switched ([`adopt::uncertain`]).
fn switch_or_back(
    depot: &Depot,
    version: &str,
    previous: Option<&str>,
) -> Result<(), SwitchFailed> {
    adopt::switch_current(depot, version).map_err(|what| back(depot, version, previous, &what))
}

/// Sets `current` back after `what` failed; the finding to report.
fn back(depot: &Depot, version: &str, previous: Option<&str>, what: &str) -> SwitchFailed {
    match adopt::roll_back(depot, previous) {
        Ok(()) => SwitchFailed {
            found: failed(depot.agent(), Step::Commit, what),
            uncertain: false,
        },
        Err(undo) => SwitchFailed {
            found: adopt::uncertain(depot.agent(), version, what, &undo),
            uncertain: true,
        },
    }
}

/// Makes a staged version the current one: the depot's directories (only
/// now, so a refused first install leaves no depot), the journal, the
/// `rename` into `program/<version>/`, the switch of `current`, the end of
/// the journal. A failure undoes what this call did: a depot it created
/// goes, a version it placed goes ([`adopt::recover`]).
fn publish(
    depot: &Depot,
    staging: Staging,
    version: &str,
    hold: &mut Option<Reservation>,
) -> Result<(), Diagnostic> {
    let created = !depot.exists();
    let previous = depot.current_version();
    let mut placed = false;
    let done = (|| {
        ensure_layout(depot).map_err(|what| failed(depot.agent(), Step::Commit, &what))?;
        adopt::begin_journal(depot, version)?;
        staging.place(depot, version)?;
        placed = true;
        Ok(())
    })()
    .map_err(|found| SwitchFailed {
        found,
        uncertain: false,
    })
    .and_then(|()| {
        switch_or_back(depot, version, previous.as_deref())?;
        // `current` names the new version now; a journal that cannot end
        // sets it back, so the answer "unchanged" stays true.
        adopt::end_journal(depot).map_err(|what| back(depot, version, previous.as_deref(), &what))
    });
    match done {
        Ok(()) => Ok(()),
        // The depot may be switched: nothing is removed under it.
        Err(SwitchFailed {
            found,
            uncertain: true,
        }) => Err(found),
        Err(SwitchFailed { found, .. }) => {
            // `current` named the new version for a moment, and a session may
            // have started on it: what this call placed goes only under the
            // depot's exclusive lock, which the run's own shared hold would
            // block. A version a session uses stays for a later pruning.
            drop(hold.take());
            if created {
                adopt::remove_unused_depot(depot);
            } else {
                adopt::recover(depot);
                // The journal may be gone already (its end failed after the
                // removal); the version this call placed goes all the same.
                if placed {
                    adopt::remove_unused_version(depot, version);
                }
            }
            Err(found)
        }
    }
}

/// A file of the daemon, `0600`, written once.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|err| format!("{} cannot be written ({err})", path.display()))
}

/// What a run left, as the daemon read it.
#[derive(Debug)]
struct RunResult {
    version: String,
    /// For a signed recipe: manifest, signature and key, by their names in
    /// [`verify`].
    signed: Option<Vec<(&'static str, Vec<u8>)>>,
    /// For a recipe with a checksum list: what the daemon read of it.
    checked: Option<Checked>,
    /// The program tree, opened without following a link.
    program: std::os::fd::OwnedFd,
}

/// The files of a checksum list as the daemon read them (HUM-566).
#[derive(Debug)]
struct Checked {
    metadata: Vec<u8>,
    list: Vec<u8>,
    /// The archive's SHA-256, computed by the daemon.
    archive_sha256: String,
}

impl Drop for MaintenanceRun {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

/// The session rules of a run of `agent`.
pub(crate) fn session_rules(
    agent: &KnownAgent,
    install: &InstallRecipe,
    session: SessionId,
) -> Vec<Rule> {
    install
        .hosts
        .iter()
        .filter_map(|host| {
            let name = HostName::parse(host.host).ok()?;
            Some(
                Rule::new(
                    RuleId::new(),
                    Action::Allow,
                    Matcher::host(HostPattern::Exact(name))
                        .with_methods(vec![Method::GET, Method::HEAD])
                        .with_scheme(Scheme::Https)
                        .with_port(443),
                )
                .with_expiry(Expiry::Session(session))
                .with_note(format!(
                    "Install and update of {} in the depot, this run only. Source: {}",
                    agent.display_name, host.evidence
                )),
            )
        })
        .collect()
}

/// The work directory of a run, under the daemon's data directory and
/// beside the depots, never inside one.
pub(crate) fn work_dir(paths: &Paths, agent: &str, session: SessionId) -> PathBuf {
    let data = std::fs::canonicalize(paths.data_dir()).unwrap_or_else(|_| paths.data_dir());
    data.join("agents")
        .join(".maintenance")
        .join(format!("{agent}-{session}"))
}

/// One run per agent at a time: an exclusive lock on
/// `agents/<id>.maintenance.lock`.
pub(crate) fn maintenance_lock(depot: &Depot) -> Result<Reservation, Diagnostic> {
    depot.lock_named("maintenance").map_err(|found| {
        if found.code == AGENT_018 {
            failed(
                depot.agent(),
                Step::Run,
                "another install, update or switch of this agent runs",
            )
        } else {
            found
        }
    })
}

/// Creates the depot's directories, `0700`, where they are missing.
/// Each directory it creates is synced, and so is its parent, which holds
/// the new entry.
fn ensure_layout(depot: &Depot) -> Result<(), String> {
    let parent = depot.root().parent().unwrap_or(depot.root()).to_path_buf();
    for dir in [
        parent,
        depot.root().to_path_buf(),
        depot.program_dir(),
        depot.config_dir(),
        depot.credentials_dir(),
    ] {
        let new = std::fs::symlink_metadata(&dir).is_err();
        adopt::make_dir(&dir)
            .map_err(|err| format!("{} cannot be created ({err})", dir.display()))?;
        if new {
            for synced in [Some(dir.as_path()), dir.parent()].into_iter().flatten() {
                adopt::sync_dir(synced)
                    .map_err(|err| format!("{} cannot be synced ({err})", synced.display()))?;
            }
        }
    }
    Ok(())
}

/// Writes the manifest of a staged version. One larger than a start reads
/// ([`MANIFEST_CAP`]) is refused here, before anything is published.
fn write_manifest(path: &Path, manifest: &Manifest) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let text = serde_json::to_string_pretty(manifest)
        .map_err(|err| format!("the manifest cannot be written ({err})"))?;
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MANIFEST_CAP {
        return Err(format!(
            "the program brings {} files, and their list ({MANIFEST_FILE}) would have {} bytes; \
             a session reads at most {MANIFEST_CAP}, so the agent would not start",
            manifest.files.len(),
            text.len()
        ));
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|err| format!("the manifest cannot be written ({err})"))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|err| format!("the manifest cannot be written ({err})"))
}

/// Removes old versions when no session holds the depot: every version but
/// the current and the previous one, which stays for a way back. A session
/// that runs keeps its version: then nothing is removed now. What is kept is
/// decided under the exclusive lock, with `current` as it lies on disk then.
pub(crate) fn prune_unused(depot: &Depot, keep: &[&str], previous: Option<&str>) -> Vec<String> {
    let Ok(_exclusive) = depot.reserve(true) else {
        return Vec::new();
    };
    let Some(current) = depot.current_version() else {
        return Vec::new();
    };
    let mut kept: Vec<&str> = keep.to_vec();
    kept.push(current.as_str());
    kept.extend(previous);
    adopt::prune(depot, &kept)
}

fn no_install_recipe(
    agent: &KnownAgent,
    wanted: humanitl_config::AgentInstall,
    reason: &str,
) -> Diagnostic {
    let why = if agent.recipe.is_none() {
        format!(
            "the adapter of {} brings no recipe for installing in isolation yet; nothing is installed",
            agent.display_name
        )
    } else {
        format!(
            "{} cannot be installed in isolation with agents.{}.install = \"{}\": {reason}",
            agent.display_name,
            agent.id,
            wanted.as_str()
        )
    };
    // The other path, where the recipe has one.
    let other = match wanted {
        humanitl_config::AgentInstall::Verified => humanitl_config::AgentInstall::VendorScript,
        humanitl_config::AgentInstall::VendorScript => humanitl_config::AgentInstall::Verified,
    };
    let fix = agent
        .recipe
        .and_then(|recipe| recipe.install_path(other).ok())
        .and_then(|_| {
            humanitl_config::value::change_setting(
                &format!("agents.{}.install", agent.id),
                other.as_str(),
            )
        });
    Diagnostic::builder(AGENT_015, Severity::Error)
        .why(why)
        .maybe_fix(fix)
        .build()
}

/// The first word of a program's answer that is a version name, a leading
/// `v` dropped (GitHub #202): `2.1.90 (Claude Code)` names `2.1.90`.
#[must_use]
pub fn version_in_output(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || "(),;:\"'[]".contains(c))
        .map(|word| word.strip_prefix('v').unwrap_or(word))
        .find(|word| {
            word.starts_with(|c: char| c.is_ascii_digit())
                && word.contains('.')
                && version_name_ok(word)
        })
        .map(ToOwned::to_owned)
}

/// The platform the daemon runs on, in the daemon's names; `None` for one
/// no recipe knows.
#[must_use]
pub fn host_platform() -> Option<HostPlatform> {
    let musl = |arch: &str| Path::new(&format!("/lib/ld-musl-{arch}.so.1")).exists();
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") if musl("x86_64") => Some(HostPlatform::LinuxX64Musl),
        ("linux", "x86_64") => Some(HostPlatform::LinuxX64),
        ("linux", "aarch64") if musl("aarch64") => Some(HostPlatform::LinuxArm64Musl),
        ("linux", "aarch64") => Some(HostPlatform::LinuxArm64),
        ("macos", "x86_64") => Some(HostPlatform::MacX64),
        ("macos", "aarch64") => Some(HostPlatform::MacArm64),
        _ => None,
    }
}

/// Now, RFC 3339 in UTC, whole seconds.
fn now() -> String {
    humanitl_core::time::rfc3339_secs(humanitl_core::time::from_system_time(
        std::time::SystemTime::now(),
    ))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod package_tests;

#[cfg(test)]
mod opencode_tests;

#[cfg(test)]
mod cause_tests;

#[cfg(test)]
mod vendor_tests;
