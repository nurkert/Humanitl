//! The host programs an install run needs, looked up before the run starts
//! (GitHub #188).
//!
//! The sandbox of an install or update brings no programs: it sees the
//! host's `/usr` read-only, and the recipe's script downloads and unpacks
//! with what lies there (`curl`, `tar` with `gzip` or `unzip`,
//! `sha256sum`). Where the
//! vendor signs, the daemon checks the signature with the host's `gpg`
//! ([`super::verify`]). On a machine that was just set up one of them can be
//! missing, a desktop install of Debian or Ubuntu has no `curl`, and the run
//! then ended within a second with a status nobody could read.
//!
//! So the daemon looks each program up before any sandbox starts, and
//! refuses with `AGENT_021`, which names every missing one:
//!
//! - A program of the script ([`InstallRecipe::host_programs`]) is looked up
//!   **the way the run finds it**: in the `PATH` of the run's sandbox, over
//!   the trees of the host that sandbox sees ([`HostSearch`]). The `PATH` of
//!   the daemon says nothing about it: a `curl` in `~/.local/bin` is on the
//!   daemon's path and not in the sandbox.
//! - `gpg` is looked up the way [`super::verify::host_gpg`] finds it, in the
//!   daemon's fixed places, because the daemon runs it, not the sandbox.
//!
//! A place the daemon cannot look into counts as found: a refusal needs
//! evidence, and the run itself then names the cause (its last output is in
//! `AGENT_011`). The same holds for a whole run whose sandbox does not start
//! from the system folders of this computer
//! ([`crate::Backend::sees_host_system`], a sandbox that starts from an
//! image): what lies in `/usr` here says nothing about that run, so the
//! programs of the script are not looked up ([`HostSearch::measures`]) and
//! the doctor's line says "not measured". `gpg` is still checked: the daemon
//! runs it on the host whatever the sandbox starts from.
//!
//! The fix is the install command of the system's package manager
//! ([`Installer::of_this_computer`]): under Linux the one whose family
//! `/etc/os-release` names ([`PackageManager::identified`]), under macOS
//! Homebrew where its `brew` lies in one of its two places (GitHub #267);
//! elsewhere there is none, and the sentence says why. No character of
//! `os-release` and no name out of a recipe reaches the command: the family
//! selects one of five fixed verbs, and the package names are the ones of the
//! table [`package`]. A program the table does not know gives no command at
//! all.
//!
//! The doctor's line names, for every missing program, only the agents whose
//! recipe needs it (GitHub #267): a missing `npm` concerns the agents that
//! install with it, not every agent with a recipe.

use std::path::Path;

use humanitl_core::diagnostics::codes::{AGENT_021, DOCTOR_012};
use humanitl_core::{Diagnostic, FixAction, Severity};

use super::recipe::{HostPlatform, InstallRecipe, KnownAgent};
use super::verify;
use crate::agent::{SandboxLookup, SandboxView, effective_sandbox_path};
use crate::os_release::PackageManager;
use crate::profile::SandboxProfile;

/// The program that checks a vendor's signature. The daemon runs it on the
/// host; no script calls it.
pub const GPG: &str = "gpg";

/// The identifier of the line `humanitl doctor` shows for this check.
pub const DOCTOR_ID: &str = "agent_install";

/// Where the shell of a run looks when the profile sets no `[env].PATH`.
///
/// The run's command is `/bin/sh -c`, and a shell that starts without `PATH`
/// takes a list of its own. Which one depends on the shell behind the host's
/// `/bin/sh`. Measured on 2026-12-12 with `env -i <shell> -c 'echo $PATH'`
/// on Debian:
///
/// - dash 0.5: `/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`
/// - bash 5 (also as `sh`):
///   `/usr/local/bin:/usr/local/sbin:/usr/bin:/usr/sbin:/bin:/sbin:.`
/// - busybox ash: `/sbin:/usr/sbin:/bin:/usr/bin`
///
/// The list here is their union without the relative entry. A refusal needs
/// a program that no shell would find, so the lookup takes every place one
/// of them searches; the C library's own list (`/bin:/usr/bin`,
/// [`crate::agent::DEFAULT_SANDBOX_PATH`]) is part of it. An end-to-end test
/// of the daemon holds the list to what the run's shell reports.
pub const SHELL_DEFAULT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// Where an install run looks for a program of the host: the trees its
/// sandbox sees, and its search path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostSearch {
    view: SandboxView,
    path: String,
    /// Whether the run's sandbox starts from the system folders of this
    /// computer; without that nothing here can be looked up.
    host_system: bool,
}

impl HostSearch {
    /// The search of a run under `profile`: the profile without its
    /// extensions (`mounts.extra_ro`, `mounts.extra_rw`), as a maintenance
    /// run gets it, and the profile's `[env].PATH`; without one, the places
    /// the run's shell then searches ([`SHELL_DEFAULT_PATH`]). `sandbox.env`
    /// of `config.toml` does not reach a maintenance run and is not read
    /// here; a test of the daemon holds a run to that.
    #[must_use]
    pub fn of_profile(profile: &SandboxProfile) -> Self {
        let mut run = profile.clone();
        run.mounts.extra_ro.clear();
        run.mounts.extra_rw.clear();
        let path = effective_sandbox_path(run.env.get("PATH").map(String::as_str))
            .unwrap_or_else(|| SHELL_DEFAULT_PATH.to_owned());
        Self {
            view: SandboxView::of_platform(&run, None),
            path,
            host_system: true,
        }
    }

    /// A search over `view` with the search path `path`.
    #[must_use]
    pub fn new(view: SandboxView, path: impl Into<String>) -> Self {
        Self {
            view,
            path: path.into(),
            host_system: true,
        }
    }

    /// The same search for a run on a backend that answers `sees` to
    /// [`crate::Backend::sees_host_system`]. With `false` the sandbox starts
    /// from something else than this computer's system folders, and no
    /// program of the script is looked up.
    #[must_use]
    pub fn seeing_host_system(mut self, sees: bool) -> Self {
        self.host_system = sees;
        self
    }

    /// Whether this search can say anything about the programs of a script:
    /// `false` where the run's sandbox does not start from the system
    /// folders of this computer.
    #[must_use]
    pub const fn measures(&self) -> bool {
        self.host_system
    }

    /// The search path of the run, for a finding.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether the run finds `program`. Only the absolute entries of the
    /// path count: a relative one points into the run's work directory,
    /// which is new and empty. A place that cannot be read counts as found,
    /// and so does every program where the search cannot measure
    /// ([`Self::measures`]).
    #[must_use]
    pub fn finds(&self, program: &str) -> bool {
        if !self.host_system {
            return true;
        }
        let mut unknown = false;
        for entry in std::env::split_paths(&self.path) {
            if !entry.is_absolute() {
                continue;
            }
            match self.view.look_up(&entry.join(program)) {
                SandboxLookup::Startable(_) => return true,
                SandboxLookup::Unknown => unknown = true,
                SandboxLookup::NotExecutable(_) | SandboxLookup::Missing => {}
            }
        }
        unknown
    }

    /// The programs a run of `install` for the vendor's platform name
    /// `platform` needs and does not find, in the recipe's order; `gpg` last,
    /// when the recipe declares a signature and `gpg` is `None`
    /// ([`super::verify::host_gpg`]).
    #[must_use]
    pub fn missing(
        &self,
        install: &InstallRecipe,
        platform: &str,
        gpg: Option<&Path>,
    ) -> Vec<&'static str> {
        let mut missing: Vec<&'static str> = install
            .host_programs
            .iter()
            .filter(|program| program.needed_for(platform) && !self.finds(program.name))
            .map(|program| program.name)
            .collect();
        if install.signature.is_some() && gpg.is_none() {
            missing.push(GPG);
        }
        missing
    }
}

/// Where Homebrew puts `brew`: `/opt/homebrew` on Apple silicon,
/// `/usr/local` on Intel.
pub const HOMEBREW_BREW: [&str; 2] = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"];

/// Who installs a missing program on this computer: the package manager of
/// a Linux family, or Homebrew under macOS (GitHub #267).
///
/// Like [`PackageManager`] it carries nothing read from the computer: the
/// variant is chosen, and every word of a command comes from this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installer {
    /// The package manager whose family `/etc/os-release` names.
    System(PackageManager),
    /// Homebrew under macOS. It installs as the user, without `sudo`.
    Homebrew,
}

impl From<PackageManager> for Installer {
    fn from(manager: PackageManager) -> Self {
        Self::System(manager)
    }
}

impl Installer {
    /// Every installer, in a fixed order, for tests that hold the table of
    /// [`package`] to all of them.
    pub const ALL: [Self; 5] = [
        Self::System(PackageManager::Apt),
        Self::System(PackageManager::Dnf),
        Self::System(PackageManager::Pacman),
        Self::System(PackageManager::Zypper),
        Self::Homebrew,
    ];

    /// The installer of this computer: under macOS Homebrew where `brew`
    /// lies in one of [`HOMEBREW_BREW`], elsewhere the package manager
    /// `/etc/os-release` names; `None` when neither is known.
    #[must_use]
    pub fn of_this_computer() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Self::homebrew_in(&HOMEBREW_BREW)
        } else {
            PackageManager::identified().map(Self::System)
        }
    }

    /// Homebrew when one of `places` is a file, `None` otherwise.
    #[must_use]
    pub fn homebrew_in<P: AsRef<Path>>(places: &[P]) -> Option<Self> {
        places
            .iter()
            .any(|place| place.as_ref().is_file())
            .then_some(Self::Homebrew)
    }

    /// The command that installs `packages`; every word is a fixed string of
    /// this binary.
    #[must_use]
    pub fn install_packages(self, packages: &[&'static str]) -> String {
        match self {
            Self::System(manager) => manager.install_packages(packages),
            Self::Homebrew => std::iter::once("brew install")
                .chain(packages.iter().copied())
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

/// Why no install command is offered where [`Installer::of_this_computer`]
/// knows none.
fn no_installer() -> &'static str {
    if cfg!(target_os = "macos") {
        "; Homebrew was not found (no brew in /opt/homebrew/bin or /usr/local/bin), so no \
         install command is offered: install them with the package manager of this system"
    } else {
        "; /etc/os-release names no system that installs with apt, dnf, pacman or zypper, so \
         no install command is offered: install them with the package manager of this system"
    }
}

/// The package that brings `program` with `installer`; `None` for a program
/// this table does not know.
///
/// The table is closed on purpose. The names end up in a command a person
/// runs with `sudo`, so each one is written here and none is taken from a
/// recipe: a recipe that declares a new program gets no command until the
/// program has a line here, and a test holds every recipe to that.
///
/// `gpg`: `gnupg` on Debian and its family (a metapackage that depends on
/// the package `gpg`, which holds `/usr/bin/gpg`) and on Arch, `gnupg2` on
/// Fedora and its family, `gpg2` on openSUSE. `sha256sum` and `sha512sum`
/// come with `coreutils` everywhere. `curl`, `tar`, `gzip`, `unzip` and
/// `bash` are packages of their own name in all four families. `node` is
/// `nodejs` and `npm` is `npm` on Debian, Fedora and Arch; openSUSE names
/// them by version, so there they get no command (GitHub #202).
///
/// Homebrew (GitHub #267): the formula `node` brings `node` and `npm`,
/// `gnupg` brings `gpg`, `bash` is `bash`. macOS brings `curl`, `tar`,
/// `gzip` and `unzip` itself, and the formulae of `curl` and `unzip` are
/// keg-only, their programs never on the search path; the one of
/// `coreutils` names its programs `gsha256sum`. None of these gets a
/// command there: one that installs a program the run still does not find
/// would read as the fix.
#[must_use]
pub fn package(program: &str, installer: Installer) -> Option<&'static str> {
    use PackageManager::{Apt, Dnf, Pacman, Zypper};
    let manager = match installer {
        Installer::System(manager) => manager,
        Installer::Homebrew => {
            return match program {
                "node" | "npm" => Some("node"),
                GPG => Some("gnupg"),
                "bash" => Some("bash"),
                _ => None,
            };
        }
    };
    Some(match (program, manager) {
        (GPG, Apt | Pacman) => "gnupg",
        (GPG, Dnf) => "gnupg2",
        (GPG, Zypper) => "gpg2",
        ("sha256sum" | "sha512sum", _) => "coreutils",
        ("bash", _) => "bash",
        // The vendor's npm package (GitHub #202). openSUSE names its
        // packages by version (`nodejs22`), so there is no one name there.
        ("node", Apt | Dnf | Pacman) => "nodejs",
        ("npm", Apt | Dnf | Pacman) => "npm",
        ("curl", _) => "curl",
        ("tar", _) => "tar",
        ("gzip", _) => "gzip",
        ("unzip", _) => "unzip",
        _ => return None,
    })
}

/// The command that installs the packages of `missing` with `installer`,
/// each package once, in the order of `missing`.
///
/// # Errors
///
/// The programs [`package`] knows no package for. There is then no command:
/// one that installs only a part would read as the whole fix.
pub fn install_command<'a>(
    missing: &[&'a str],
    installer: Installer,
) -> Result<String, Vec<&'a str>> {
    let mut packages: Vec<&'static str> = Vec::new();
    let mut unknown: Vec<&'a str> = Vec::new();
    for program in missing {
        match package(program, installer) {
            Some(package) if !packages.contains(&package) => packages.push(package),
            Some(_) => {}
            None => unknown.push(program),
        }
    }
    if unknown.is_empty() {
        Ok(installer.install_packages(&packages))
    } else {
        Err(unknown)
    }
}

/// `AGENT_021`: `what` ("the install of `OpenCode`") needs the programs
/// `missing`, and no sandbox was started. `installer` is the one of this
/// computer ([`Installer::of_this_computer`]); without one, or for a program
/// [`package`] knows no package for, the finding carries no command and says
/// why.
#[must_use]
pub fn refused(
    what: &str,
    missing: &[&'static str],
    search: &HostSearch,
    installer: Option<Installer>,
    severity: Severity,
) -> Diagnostic {
    let script: Vec<&str> = missing
        .iter()
        .copied()
        .filter(|name| *name != GPG)
        .collect();
    let mut looked = Vec::new();
    if !script.is_empty() {
        looked.push(format!(
            "the sandbox of such a session looks for {} in {} and sees only the system folders of this computer",
            script.join(", "),
            search.path()
        ));
    }
    if missing.contains(&GPG) {
        looked.push(format!(
            "the background service checks the vendor's signature with gpg and looks for it at {}",
            verify::GPG_PLACES.join(", ")
        ));
    }
    let (command, no_command) = match installer.map(|installer| install_command(missing, installer))
    {
        Some(Ok(command)) => (Some(command), String::new()),
        Some(Err(unknown)) => (
            None,
            format!(
                "; no package is known here for {}, so no install command is offered: install \
                 them with the package manager of this system",
                unknown.join(", ")
            ),
        ),
        None => (None, no_installer().to_owned()),
    };
    let found = Diagnostic::builder(AGENT_021, severity).why(format!(
        "{what} needs programs of this computer that are missing: {}; {}; no sandbox was started, \
         and the isolated installation is as it was{no_command}",
        missing.join(", "),
        looked.join(", and ")
    ));
    match command {
        Some(command) => found.fix(FixAction::CopyCommand(command)),
        None => found,
    }
    .build()
}

/// What the line `agent_install` of `humanitl doctor` says: the same lookup
/// as before a run, for every agent that has an install recipe.
#[derive(Debug, Clone, PartialEq)]
pub struct DoctorLine {
    /// What was found, in one line.
    pub evidence: String,
    /// `AGENT_021` when a program is missing, a warning where a chosen agent
    /// that is not installed yet needs it and else a notice (GitHub #265);
    /// `DOCTOR_012` as a warning when nothing could be looked at
    /// ([`unmeasured`]); `None` when all are there or nothing is to check.
    pub finding: Option<Diagnostic>,
}

/// Why the line is "not measured" where the run's sandbox does not start
/// from the system folders of this computer.
pub const NOT_FROM_HOST: &str = "the sandbox of a maintenance session starts from an image and \
                                 not from the system folders of this computer, so the programs \
                                 an install needs are looked for in the image";

/// The line of a check that looked at nothing: "not measured" with the
/// reason `why`, and `DOCTOR_012` as a warning, never an `OK`
/// ([`crate::doctor::NOT_MEASURED`]). `fix` is what a person can do about
/// it, where there is something.
#[must_use]
pub fn unmeasured(why: &str, fix: Option<FixAction>) -> DoctorLine {
    let found = Diagnostic::builder(DOCTOR_012, Severity::Warning).why(format!(
        "the check {DOCTOR_ID} could not be performed: {why}"
    ));
    DoctorLine {
        evidence: format!("{}: {why}", crate::doctor::NOT_MEASURED),
        finding: Some(
            match fix {
                Some(fix) => found.fix(fix),
                None => found,
            }
            .build(),
        ),
    }
}

/// What a missing program means for one agent in the doctor's line
/// (GitHub #265).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stake {
    /// Chosen by the person, to come from the isolated installation and not
    /// installed there yet: a missing program stops the install they need.
    Needed,
    /// Neither chosen nor installed: an install the person may start later.
    Optional,
    /// Installed in isolation already: only an update needs the programs.
    Installed,
}

/// Looks up the host programs of every agent in `agents` that installs on
/// `platform`, and `gpg` as `gpg` says ([`super::verify::host_gpg`]).
///
/// Never a failure: no start of a session depends on these programs, only
/// an install or update in isolation. Under macOS there is nothing to
/// check: install runs are refused there (`AGENT_015`). Where `search`
/// cannot measure ([`HostSearch::measures`]) the line says so
/// ([`NOT_FROM_HOST`]) unless `gpg` is missing, which is then the finding.
///
/// A missing program names only the agents whose recipe needs it (GitHub
/// #267). Programs that the same agents need stand together; where the
/// missing programs concern different agents, each group says which.
///
/// Which agents the finding names, and how loud it is, follows their
/// [`Stake`] (GitHub #265): where a [`Stake::Needed`] agent misses a
/// program, a warning that names only such agents; otherwise a notice
/// (`Severity::Info`) that names the agents not installed yet, or, where
/// only installed agents miss one, those for their update.
#[must_use]
pub fn doctor_line(
    agents: &[(KnownAgent, Stake)],
    platform: Option<HostPlatform>,
    search: &HostSearch,
    gpg: Option<&Path>,
    installer: Option<Installer>,
) -> DoctorLine {
    if cfg!(target_os = "macos") {
        return DoctorLine {
            evidence: "not needed on macOS: agents are not installed in isolation there yet"
                .to_owned(),
            finding: None,
        };
    }
    let mut names: Vec<&str> = Vec::new();
    let mut needed: Vec<&'static str> = Vec::new();
    // Every missing program with the agents that need it, in the order the
    // programs were first found missing.
    let mut missing: Vec<(&'static str, Vec<(&str, Stake)>)> = Vec::new();
    for (agent, stake) in agents {
        // The path an install takes by default (GitHub #202): the verified
        // recipe, or the vendor's installer where there is none.
        let Some(install) = agent
            .recipe
            .and_then(|recipe| {
                recipe
                    .install_path(humanitl_config::AgentInstall::Verified)
                    .ok()
            })
            .map(|path| match path {
                super::recipe::InstallPath::Verified(install) => install,
                super::recipe::InstallPath::Vendor(vendor) => vendor.run_recipe(),
            })
        else {
            continue;
        };
        let Some((_, vendor)) = install
            .platforms
            .iter()
            .find(|(known, _)| Some(*known) == platform)
        else {
            continue;
        };
        names.push(agent.display_name);
        let programs = install
            .host_programs
            .iter()
            .filter(|program| program.needed_for(vendor))
            .map(|program| program.name)
            .chain(install.signature.map(|_| GPG));
        for program in programs {
            if !needed.contains(&program) {
                needed.push(program);
            }
        }
        for program in search.missing(&install, vendor, gpg) {
            match missing.iter_mut().find(|(known, _)| *known == program) {
                Some((_, by)) => by.push((agent.display_name, *stake)),
                None => missing.push((program, vec![(agent.display_name, *stake)])),
            }
        }
    }
    if names.is_empty() {
        return DoctorLine {
            evidence: "no agent has a recipe for installing in isolation on this system".to_owned(),
            finding: None,
        };
    }
    if missing.is_empty() && !search.measures() {
        return unmeasured(NOT_FROM_HOST, None);
    }
    if missing.is_empty() {
        return DoctorLine {
            evidence: format!(
                "{} found for installing {} in isolation",
                needed.join(", "),
                names.join(", ")
            ),
            finding: None,
        };
    }
    // The loudest stake decides, and only its agents are named; `missing`
    // holds at least one agent here, so the fallback is never taken.
    let stake = [Stake::Needed, Stake::Optional, Stake::Installed]
        .into_iter()
        .find(|stake| {
            missing
                .iter()
                .any(|(_, by)| by.iter().any(|(_, of)| of == stake))
        })
        .unwrap_or(Stake::Needed);
    let concerned: Vec<(&'static str, Vec<&str>)> = missing
        .iter()
        .filter_map(|(program, by)| {
            let agents: Vec<&str> = by
                .iter()
                .filter(|(_, of)| *of == stake)
                .map(|(name, _)| *name)
                .collect();
            (!agents.is_empty()).then_some((*program, agents))
        })
        .collect();
    missing_line(&concerned, search, installer, stake)
}

/// The line when programs are missing: each group of programs with the
/// agents that need them ([`missing_by_agents`]), and `AGENT_021` with the
/// install command of all of them; a warning for [`Stake::Needed`], else a
/// notice.
fn missing_line(
    missing: &[(&'static str, Vec<&str>)],
    search: &HostSearch,
    installer: Option<Installer>,
    stake: Stake,
) -> DoctorLine {
    let (verb, severity) = match stake {
        Stake::Needed => ("installing", Severity::Warning),
        Stake::Optional => ("installing", Severity::Info),
        Stake::Installed => ("updating", Severity::Info),
    };
    let programs: Vec<&'static str> = missing.iter().map(|(program, _)| *program).collect();
    let concerned = missing_by_agents(missing);
    DoctorLine {
        evidence: concerned
            .iter()
            .map(|(programs, agents)| {
                format!(
                    "{} missing for {verb} {} in isolation",
                    programs.join(", "),
                    agents.join(", ")
                )
            })
            .collect::<Vec<_>>()
            .join("; "),
        finding: Some(refused(
            &listing(
                &concerned
                    .iter()
                    .map(|(programs, agents)| {
                        if concerned.len() == 1 {
                            format!("{verb} {} in isolation", agents.join(", "))
                        } else {
                            format!(
                                "{verb} {} in isolation ({})",
                                agents.join(", "),
                                programs.join(", ")
                            )
                        }
                    })
                    .collect::<Vec<_>>(),
            ),
            &programs,
            search,
            installer,
            severity,
        )),
    }
}

/// The missing programs grouped by the agents that need them: programs
/// with the same agents stand in one group, in the order of `missing`.
fn missing_by_agents<'a>(
    missing: &[(&'static str, Vec<&'a str>)],
) -> Vec<(Vec<&'static str>, Vec<&'a str>)> {
    let mut groups: Vec<(Vec<&'static str>, Vec<&'a str>)> = Vec::new();
    for (program, agents) in missing {
        match groups.iter_mut().find(|(_, by)| by == agents) {
            Some((programs, _)) => programs.push(program),
            None => groups.push((vec![*program], agents.clone())),
        }
    }
    groups
}

/// Reiht Satzteile wie in einem englischen Satz: `a`, `a and b`,
/// `a, b, and c`.
fn listing(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;

    use super::*;
    use crate::agent::Mount;
    use crate::agent::depot::recipe::{
        CLAUDE_INSTALL, CODEX_INSTALL, HostPlatform, HostProgram, OPENCODE_INSTALL, known_agents,
    };

    /// One program every stand-in host of these tests has.
    const PRESENT: &[HostProgram] = &[HostProgram::always("present")];

    /// A program that is there and one that is not, `curl`, which has a
    /// package; for the doctor's line, which has nothing to look up under
    /// macOS.
    #[cfg(not(target_os = "macos"))]
    const ONE_MISSING: &[HostProgram] =
        &[HostProgram::always("present"), HostProgram::always("curl")];

    /// Programs that are needed for one platform only.
    const BY_PLATFORM: &[HostProgram] = &[
        HostProgram::always("present"),
        HostProgram::always("no-such-program-188"),
        HostProgram::only_for("no-such-unzip-188", ".zip"),
        HostProgram::only_for("no-such-tar-188", ".tar.gz"),
    ];

    /// A host whose `/usr/bin` holds `present` (executable) and `plain` (a
    /// file without the bit), and whose `home/bin`, which no sandbox sees,
    /// holds `onlyhost`. The search is the bundled profile's: `/usr`
    /// mounted, `/bin` a link to `usr/bin`.
    fn host() -> (tempfile::TempDir, HostSearch) {
        let dir = tempfile::tempdir().unwrap();
        // Resolved: under macOS the temporary directory lies behind a link
        // (`/var` to `/private/var`).
        let root = dir.path().canonicalize().unwrap();
        let put = |rel: &str, mode: u32| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        put("usr/bin/present", 0o755);
        put("usr/bin/plain", 0o644);
        put("home/bin/onlyhost", 0o755);
        let view = SandboxView::new(
            vec![Mount::new(root.join("usr"), "/usr")],
            vec![(PathBuf::from("/bin"), PathBuf::from("usr/bin"))],
        );
        (dir, HostSearch::new(view, "/usr/local/bin:/usr/bin:/bin"))
    }

    fn recipe(programs: &'static [HostProgram]) -> InstallRecipe {
        InstallRecipe {
            host_programs: programs,
            signature: None,
            ..CLAUDE_INSTALL
        }
    }

    /// The pitfall of the issue: the lookup is the run's, not the daemon's.
    /// A program outside the sandbox's trees is missing although it exists
    /// on the host, and one in `/usr/bin` is found through `/bin` too.
    #[test]
    fn a_program_is_looked_up_the_way_the_run_finds_it() {
        let (dir, search) = host();
        assert!(search.finds("present"));
        assert!(!search.finds("no-such-program-188"));
        assert!(
            !search.finds("plain"),
            "a file without the bit does not start"
        );
        assert!(dir.path().join("home/bin/onlyhost").is_file());
        assert!(!search.finds("onlyhost"), "outside the sandbox's trees");

        let through_link = HostSearch::new(search.view.clone(), "/bin");
        assert!(through_link.finds("present"));
        // A relative entry points into the run's empty work directory.
        let relative = HostSearch::new(search.view.clone(), "usr/bin:");
        assert!(!relative.finds("present"));
    }

    #[test]
    fn every_missing_program_is_named_and_only_for_its_platform() {
        let (_dir, search) = host();
        let install = recipe(BY_PLATFORM);
        assert_eq!(
            search.missing(&install, "linux-x64.tar.gz", None),
            ["no-such-program-188", "no-such-tar-188"]
        );
        assert_eq!(
            search.missing(&install, "darwin-arm64.zip", None),
            ["no-such-program-188", "no-such-unzip-188"]
        );
    }

    /// `gpg` is the daemon's program: needed exactly when the recipe
    /// declares a signature, and found where `verify` finds it.
    #[test]
    fn gpg_is_needed_exactly_for_a_signed_recipe() {
        let (_dir, search) = host();
        let signed = InstallRecipe {
            host_programs: PRESENT,
            ..CLAUDE_INSTALL
        };
        assert!(signed.signature.is_some());
        assert_eq!(search.missing(&signed, "linux-x64", None), [GPG]);
        assert!(
            search
                .missing(&signed, "linux-x64", Some(Path::new("/usr/bin/gpg")))
                .is_empty()
        );
        assert!(
            search
                .missing(&recipe(PRESENT), "linux-x64", None)
                .is_empty()
        );
    }

    #[test]
    fn the_fix_is_the_command_of_the_package_manager_os_release_names() {
        let (_dir, search) = host();
        let missing = ["curl", "sha256sum", "unzip", GPG];
        for (manager, command) in [
            (
                PackageManager::Apt,
                "sudo apt install curl coreutils unzip gnupg",
            ),
            (
                PackageManager::Dnf,
                "sudo dnf install curl coreutils unzip gnupg2",
            ),
            (
                PackageManager::Pacman,
                "sudo pacman -S curl coreutils unzip gnupg",
            ),
            (
                PackageManager::Zypper,
                "sudo zypper install curl coreutils unzip gpg2",
            ),
        ] {
            let found = refused(
                "the install of Stand-in",
                &missing,
                &search,
                Some(manager.into()),
                Severity::Error,
            );
            assert_eq!(found.code, AGENT_021);
            assert_eq!(found.fix, Some(FixAction::CopyCommand(command.to_owned())));
            assert_eq!(
                install_command(&missing, manager.into()).as_deref(),
                Ok(command)
            );
            for program in missing {
                assert!(found.why.contains(program), "{program} in {}", found.why);
            }
            assert!(found.why.contains("/usr/local/bin:/usr/bin:/bin"));
            assert!(found.why.contains("/usr/bin/gpg"), "{}", found.why);
            assert!(!found.why.contains("no install command"), "{}", found.why);
        }
    }

    /// Two programs of one package give the package once.
    #[test]
    fn a_package_is_named_once() {
        assert_eq!(
            install_command(
                &["sha256sum", "sha256sum", "curl"],
                PackageManager::Apt.into()
            )
            .as_deref(),
            Ok("sudo apt install coreutils curl")
        );
    }

    /// Review of GitHub #188: no name out of a recipe becomes a package
    /// name in a command a person runs with `sudo`. A program the table
    /// does not know gives no command, not even for the programs it knows,
    /// and the finding says why.
    ///
    /// Mutation proof: with a last arm in `package` that gives a package
    /// for any name, a command is offered and this fails.
    #[test]
    fn a_program_without_a_package_gives_no_command_and_the_sentence_says_so() {
        let (_dir, search) = host();
        for manager in PackageManager::ALL {
            assert_eq!(package("no-such-program-188", manager.into()), None);
            assert_eq!(package("curl; rm -rf ~", manager.into()), None);
            assert_eq!(
                install_command(&["curl", "no-such-program-188"], manager.into()),
                Err(vec!["no-such-program-188"])
            );
            let found = refused(
                "the install of Stand-in",
                &["curl", "no-such-program-188"],
                &search,
                Some(manager.into()),
                Severity::Error,
            );
            assert_eq!(found.fix, None, "{found:?}");
            assert!(
                found.why.contains(
                    "no package is known here for no-such-program-188, so no install command is \
                     offered"
                ),
                "{}",
                found.why
            );
            assert!(!found.why.contains("/etc/os-release"), "{}", found.why);
        }
    }

    /// Every program a known recipe declares, and `gpg`, has its package
    /// for every package manager: a recipe that grows a program without a
    /// line in [`package`] would silently lose its fix command.
    #[test]
    fn every_declared_program_has_a_package_for_every_manager() {
        let declared = known_agents()
            .iter()
            .filter_map(|agent| agent.recipe.and_then(|recipe| recipe.install))
            .flat_map(|install| install.host_programs.iter().map(|program| program.name))
            .chain([GPG]);
        let mut seen = 0;
        for program in declared {
            seen += 1;
            for manager in PackageManager::ALL {
                let package = package(program, manager.into());
                assert!(package.is_some(), "{program} with {manager:?}");
                let package = package.unwrap();
                assert!(
                    !package.is_empty()
                        && package
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                    "{package:?} for {program}"
                );
            }
        }
        assert!(seen > 3, "the known recipes declare programs");
    }

    #[test]
    fn without_a_known_family_there_is_no_command_and_the_sentence_says_so() {
        let (_dir, search) = host();
        let found = refused(
            "the install of Stand-in",
            &["curl"],
            &search,
            None,
            Severity::Error,
        );
        assert_eq!(found.fix, None);
        assert!(found.why.contains("curl"), "{}", found.why);
        assert!(
            found.why.contains("no install command is offered"),
            "{}",
            found.why
        );
        // Only what is missing is explained: no word about gpg here.
        assert!(!found.why.contains("gpg"), "{}", found.why);
    }

    /// The words of a script that are commands: split at blanks and at the
    /// shell's punctuation.
    fn words(script: &str) -> Vec<&str> {
        script
            .split(|c: char| c.is_whitespace() || "()|;&$`\"'<>=".contains(c))
            .filter(|word| !word.is_empty())
            .collect()
    }

    /// The declared programs are data, and this holds them to the scripts:
    /// every program beyond the POSIX utilities that a script of the daemon
    /// calls is declared, and nothing is declared that the script does not
    /// call. A recipe that grows a `jq` or a `wget` without declaring it
    /// fails here.
    #[test]
    fn the_recipes_declare_what_their_scripts_call() {
        const BEYOND_POSIX: &[&str] = &[
            "curl",
            "wget",
            "tar",
            "unzip",
            "gzip",
            "gunzip",
            "xz",
            "bzip2",
            "zstd",
            "sha256sum",
            "shasum",
            "openssl",
            "gpg",
            "gpgv",
            "jq",
            "python3",
            "perl",
            "node",
            "npm",
            "git",
        ];
        let recipes = [OPENCODE_INSTALL, CODEX_INSTALL, CLAUDE_INSTALL];
        let known: Vec<InstallRecipe> = known_agents()
            .iter()
            .filter_map(|agent| agent.recipe.and_then(|recipe| recipe.install))
            .collect();
        assert_eq!(known.len(), recipes.len(), "a new recipe belongs here");
        for install in known {
            let called = words(install.script);
            let declared: Vec<&str> = install.host_programs.iter().map(|p| p.name).collect();
            for program in BEYOND_POSIX {
                // GNU tar unpacks a `.tar.gz` through an external `gzip`
                // (measured on 2026-12-12 with tar 1.35: without one on the
                // path, `tar (child): gzip: Cannot exec`). A script that
                // calls `tar -xzf` needs `gzip` without naming it.
                let needed =
                    called.contains(program) || (*program == "gzip" && called.contains(&"-xzf"));
                assert_eq!(
                    needed,
                    declared.contains(program),
                    "{program} in the script of {} and in its host_programs",
                    install.source
                );
            }
            for program in &declared {
                assert!(
                    BEYOND_POSIX.contains(program),
                    "{program} is declared and not in the list of this test"
                );
            }
            // No script calls gpg; the daemon does.
            assert!(!declared.contains(&GPG));
        }
    }

    /// `OpenCode` unpacks a `.tar.gz` with `tar` and its `gzip` on Linux
    /// and a `.zip` with `unzip` on macOS: a Linux host without `unzip`
    /// installs it.
    #[test]
    fn opencode_needs_tar_on_linux_and_unzip_only_for_a_zip() {
        let platform = |wanted: HostPlatform| {
            OPENCODE_INSTALL
                .platforms
                .iter()
                .find(|(platform, _)| *platform == wanted)
                .map(|(_, name)| *name)
                .unwrap()
        };
        let needed = |name: &str| -> Vec<&str> {
            OPENCODE_INSTALL
                .host_programs
                .iter()
                .filter(|program| program.needed_for(name))
                .map(|program| program.name)
                .collect()
        };
        assert_eq!(
            needed(platform(HostPlatform::LinuxX64)),
            ["curl", "sha256sum", "tar", "gzip"]
        );
        let codex: Vec<&str> = CODEX_INSTALL
            .host_programs
            .iter()
            .filter(|program| program.needed_for("x86_64-unknown-linux-musl"))
            .map(|program| program.name)
            .collect();
        assert_eq!(codex, ["curl", "sha256sum", "tar", "gzip"]);
        assert_eq!(
            needed(platform(HostPlatform::MacArm64)),
            ["curl", "sha256sum", "unzip"]
        );
    }

    /// The doctor's line: one lookup for every agent with a recipe, a
    /// warning that names what is missing, and nothing to say where no agent
    /// installs.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_doctor_line_warns_about_every_missing_program() {
        use crate::agent::depot::recipe::DepotRecipe;
        let (_dir, search) = host();
        let stand_in = |install: InstallRecipe| KnownAgent {
            id: "standin",
            display_name: "Stand-in",
            recipe: Some(DepotRecipe {
                install: Some(install),
                ..known_agents()
                    .iter()
                    .find_map(|agent| agent.recipe)
                    .expect("a known agent has a recipe")
            }),
            ..known_agents()[0]
        };
        let signed = stand_in(InstallRecipe {
            host_programs: ONE_MISSING,
            ..CLAUDE_INSTALL
        });
        let line = doctor_line(
            &[(signed, Stake::Needed)],
            Some(HostPlatform::LinuxX64),
            &search,
            None,
            Some(PackageManager::Dnf.into()),
        );
        assert_eq!(
            line.evidence,
            "curl, gpg missing for installing Stand-in in isolation"
        );
        let warning = line.finding.unwrap();
        assert_eq!(warning.code, AGENT_021);
        assert_eq!(warning.severity, Severity::Warning);
        assert_eq!(
            warning.fix,
            Some(FixAction::CopyCommand(
                "sudo dnf install curl gnupg2".to_owned()
            ))
        );

        let fine = stand_in(InstallRecipe {
            host_programs: PRESENT,
            ..CLAUDE_INSTALL
        });
        let line = doctor_line(
            &[(fine, Stake::Needed)],
            Some(HostPlatform::LinuxX64),
            &search,
            Some(Path::new("/usr/bin/gpg")),
            None,
        );
        assert_eq!(
            line.evidence,
            "present, gpg found for installing Stand-in in isolation"
        );
        assert_eq!(line.finding, None);

        // No recipe for this platform, or no agent at all: nothing to check.
        for line in [
            doctor_line(&[(fine, Stake::Needed)], None, &search, None, None),
            doctor_line(&[], Some(HostPlatform::LinuxX64), &search, None, None),
        ] {
            assert_eq!(line.finding, None);
            assert!(
                line.evidence.starts_with("no agent has a recipe"),
                "{}",
                line.evidence
            );
        }
    }

    /// Review of GitHub #188: a sandbox that starts from an image does not
    /// see `/usr` of this computer. A host without a program of the script
    /// then refuses nothing, because the run finds the program in the image
    /// or names its own cause; `gpg` is still checked, the daemon runs it
    /// here.
    ///
    /// Mutation proof: without the early return in `finds` the first
    /// assertion fails with the two missing programs.
    #[test]
    fn a_run_that_does_not_start_from_this_computer_skips_the_scripts_programs() {
        let (_dir, search) = host();
        let install = recipe(BY_PLATFORM);
        assert_eq!(
            search.missing(&install, "linux-x64.tar.gz", None),
            ["no-such-program-188", "no-such-tar-188"],
            "the control: this host lacks them"
        );
        let elsewhere = search.seeing_host_system(false);
        assert!(!elsewhere.measures());
        assert!(
            elsewhere
                .missing(&install, "linux-x64.tar.gz", None)
                .is_empty()
        );
        let signed = InstallRecipe {
            host_programs: BY_PLATFORM,
            ..CLAUDE_INSTALL
        };
        assert_eq!(elsewhere.missing(&signed, "linux-x64.tar.gz", None), [GPG]);
        assert!(
            elsewhere
                .missing(&signed, "linux-x64.tar.gz", Some(Path::new("/usr/bin/gpg")))
                .is_empty()
        );
        assert!(elsewhere.seeing_host_system(true).measures());
    }

    /// The doctor's line for such a run: "not measured" with the reason, a
    /// warning with `DOCTOR_012` and never an `OK`; a missing `gpg` is still
    /// the finding.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_doctor_line_is_not_measured_where_the_run_does_not_start_from_this_computer() {
        use crate::agent::depot::recipe::DepotRecipe;
        let (_dir, search) = host();
        let elsewhere = search.seeing_host_system(false);
        let needy = KnownAgent {
            id: "standin",
            display_name: "Stand-in",
            recipe: Some(DepotRecipe {
                install: Some(InstallRecipe {
                    host_programs: ONE_MISSING,
                    ..CLAUDE_INSTALL
                }),
                ..known_agents()
                    .iter()
                    .find_map(|agent| agent.recipe)
                    .expect("a known agent has a recipe")
            }),
            ..known_agents()[0]
        };
        let line = doctor_line(
            &[(needy, Stake::Needed)],
            Some(HostPlatform::LinuxX64),
            &elsewhere,
            Some(Path::new("/usr/bin/gpg")),
            Some(PackageManager::Apt.into()),
        );
        assert_eq!(
            line.evidence,
            format!("{}: {NOT_FROM_HOST}", crate::doctor::NOT_MEASURED)
        );
        assert!(line.evidence.starts_with("not measured: "));
        let warning = line.finding.expect("not measured is never an OK");
        assert_eq!(warning.code, DOCTOR_012);
        assert_eq!(warning.severity, Severity::Warning);
        assert!(warning.why.contains(NOT_FROM_HOST), "{}", warning.why);
        assert_eq!(warning.fix, None);

        // Without gpg the line names it: that check does not depend on
        // what the sandbox starts from.
        let line = doctor_line(
            &[(needy, Stake::Needed)],
            Some(HostPlatform::LinuxX64),
            &elsewhere,
            None,
            Some(PackageManager::Apt.into()),
        );
        assert_eq!(
            line.evidence,
            "gpg missing for installing Stand-in in isolation"
        );
        let warning = line.finding.unwrap();
        assert_eq!(warning.code, AGENT_021);
        assert_eq!(
            warning.fix,
            Some(FixAction::CopyCommand("sudo apt install gnupg".to_owned()))
        );
        assert!(!warning.why.contains("curl"), "{}", warning.why);
    }

    /// Review of GitHub #188: a profile without `[env].PATH` leaves the
    /// search to the run's shell, and the lookup then takes every place a
    /// shell searches on its own, not only the C library's two.
    ///
    /// Mutation proof: with `DEFAULT_SANDBOX_PATH` as the fallback a program
    /// in `/usr/local/bin` or `/usr/sbin` counts as missing and this fails.
    #[cfg(target_os = "linux")]
    #[test]
    fn without_a_path_in_the_profile_the_search_is_the_shells_own() {
        let bundled =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox/default.toml");
        let mut profile: SandboxProfile =
            toml::from_str(&std::fs::read_to_string(bundled).unwrap()).unwrap();
        assert!(profile.env.remove("PATH").is_some());
        let search = HostSearch::of_profile(&profile);
        assert_eq!(search.path(), SHELL_DEFAULT_PATH);
        let entries: Vec<&str> = SHELL_DEFAULT_PATH.split(':').collect();
        // What dash, bash and busybox search without a `PATH`.
        for shell_default in [
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            "/usr/local/bin:/usr/local/sbin:/usr/bin:/usr/sbin:/bin:/sbin:.",
            "/sbin:/usr/sbin:/bin:/usr/bin",
            crate::agent::DEFAULT_SANDBOX_PATH,
        ] {
            for entry in shell_default.split(':').filter(|entry| *entry != ".") {
                assert!(entries.contains(&entry), "{entry} of {shell_default}");
            }
        }
        // A program only in a place the C library's list lacks is found.
        let (dir, host) = host();
        let sbin = HostSearch::new(host.view.clone(), SHELL_DEFAULT_PATH);
        assert!(sbin.finds("present"));
        let only_local = SandboxView::new(
            vec![Mount::new(
                dir.path().canonicalize().unwrap().join("usr/bin"),
                "/usr/local/sbin",
            )],
            Vec::new(),
        );
        assert!(HostSearch::new(only_local.clone(), SHELL_DEFAULT_PATH).finds("present"));
        assert!(
            !HostSearch::new(only_local, crate::agent::DEFAULT_SANDBOX_PATH).finds("present"),
            "the control: the C library's list does not reach it"
        );
    }

    /// The bundled profile gives the search the issue describes: the host's
    /// `/usr` and the profile's own `PATH`, without the profile's
    /// extensions. Linux only: under macOS the search path and the view are
    /// those of Seatbelt, which has no mounts.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_search_of_a_profile_leaves_its_extensions_out() {
        let bundled =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox/default.toml");
        let mut profile: SandboxProfile =
            toml::from_str(&std::fs::read_to_string(bundled).unwrap()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("extra-tool-188");
        std::fs::write(&tool, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        profile.mounts.extra_ro.push(dir.path().to_path_buf());
        profile.env.insert(
            "PATH".to_owned(),
            format!("{}:/usr/bin", dir.path().display()),
        );
        let search = HostSearch::of_profile(&profile);
        assert_eq!(search.path(), format!("{}:/usr/bin", dir.path().display()));
        assert!(
            !search.finds("extra-tool-188"),
            "a maintenance run gets no extra mounts"
        );
        if Path::new("/usr/bin/env").is_file() {
            assert!(search.finds("env"));
        }
    }

    /// GitHub #267: the programs of an npm recipe get the install command of
    /// every platform the issue names, Debian and Ubuntu, Fedora, Arch and
    /// macOS with Homebrew, and the finding carries it.
    ///
    /// Mutation proof: without the arm `"node" | "npm"` of Homebrew in
    /// `package` the last command is missing and this fails.
    #[test]
    fn node_and_npm_have_a_command_on_every_named_platform() {
        let (_dir, search) = host();
        let missing = ["npm", "node"];
        for (installer, command) in [
            (PackageManager::Apt.into(), "sudo apt install npm nodejs"),
            (PackageManager::Dnf.into(), "sudo dnf install npm nodejs"),
            (PackageManager::Pacman.into(), "sudo pacman -S npm nodejs"),
            (Installer::Homebrew, "brew install node"),
        ] {
            assert_eq!(
                install_command(&missing, installer).as_deref(),
                Ok(command),
                "{installer:?}"
            );
            let found = refused(
                "the install of Stand-in",
                &missing,
                &search,
                Some(installer),
                Severity::Error,
            );
            assert_eq!(found.fix, Some(FixAction::CopyCommand(command.to_owned())));
        }
        assert_eq!(
            install_command(&["npm", "node", GPG, "bash"], Installer::Homebrew).as_deref(),
            Ok("brew install node gnupg bash")
        );
    }

    /// Homebrew gets no command for a program macOS brings itself or whose
    /// formula would not put it on the search path: such a command would
    /// read as the fix and change nothing for the run.
    #[test]
    fn homebrew_gets_no_command_for_a_program_it_would_not_put_on_the_path() {
        for program in ["curl", "tar", "gzip", "unzip", "sha256sum", "sha512sum"] {
            assert_eq!(package(program, Installer::Homebrew), None, "{program}");
        }
        assert_eq!(
            install_command(&["node", "curl"], Installer::Homebrew),
            Err(vec!["curl"])
        );
        for installer in Installer::ALL {
            assert_eq!(package("curl; rm -rf ~", installer), None);
        }
        assert_eq!(
            Installer::Homebrew.install_packages(&["node"]),
            "brew install node",
            "Homebrew installs as the user, without sudo"
        );
    }

    /// Homebrew is the installer where `brew` lies in one of its places,
    /// and none where it does not.
    #[test]
    fn homebrew_is_found_by_its_brew() {
        let dir = tempfile::tempdir().unwrap();
        let brew = dir.path().join("brew");
        assert_eq!(Installer::homebrew_in(&[&brew]), None);
        std::fs::write(&brew, b"#!/bin/sh\n").unwrap();
        assert_eq!(
            Installer::homebrew_in(&[dir.path().join("none"), brew]),
            Some(Installer::Homebrew)
        );
        assert_eq!(
            Installer::homebrew_in(&[dir.path()]),
            None,
            "a directory is no brew"
        );
    }

    /// GitHub #267: the doctor's line names for a missing program only the
    /// agents whose recipe needs it. An agent that finds everything is not
    /// named, and an agent that needs another missing program stands in its
    /// own group.
    ///
    /// Mutation proof: with every agent with a recipe in each group (the
    /// former `names` instead of the agents per program) the evidence names
    /// `Fine` and `Signed` next to `npm` and this fails.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_doctor_line_names_only_the_agents_that_need_a_missing_program() {
        use crate::agent::depot::recipe::DepotRecipe;
        const NODE: &[HostProgram] = &[
            HostProgram::always("present"),
            HostProgram::always("npm"),
            HostProgram::always("node"),
        ];
        let (_dir, search) = host();
        let base = known_agents()
            .iter()
            .find_map(|agent| agent.recipe)
            .expect("a known agent has a recipe");
        let stand_in =
            |id: &'static str, programs: &'static [HostProgram], signed: bool| KnownAgent {
                id,
                display_name: id,
                recipe: Some(DepotRecipe {
                    install: Some(InstallRecipe {
                        host_programs: programs,
                        signature: if signed {
                            CLAUDE_INSTALL.signature
                        } else {
                            None
                        },
                        ..CLAUDE_INSTALL
                    }),
                    ..base
                }),
                ..known_agents()[0]
            };
        let agents = [
            (stand_in("Node1", NODE, false), Stake::Needed),
            (stand_in("Fine", PRESENT, false), Stake::Needed),
            (stand_in("Signed", PRESENT, true), Stake::Needed),
            (stand_in("Node2", NODE, false), Stake::Needed),
        ];
        let line = doctor_line(
            &agents,
            Some(HostPlatform::LinuxX64),
            &search,
            None,
            Some(PackageManager::Apt.into()),
        );
        assert_eq!(
            line.evidence,
            "npm, node missing for installing Node1, Node2 in isolation; gpg missing for \
             installing Signed in isolation"
        );
        let warning = line.finding.unwrap();
        assert_eq!(warning.code, AGENT_021);
        assert_eq!(
            warning.fix,
            Some(FixAction::CopyCommand(
                "sudo apt install npm nodejs gnupg".to_owned()
            ))
        );
        assert!(
            warning
                .why
                .starts_with("installing Node1, Node2 in isolation (npm, node) and installing Signed in isolation (gpg) needs"),
            "{}",
            warning.why
        );
        assert!(!warning.why.contains("Fine"), "{}", warning.why);

        // With gpg there, only the npm agents are named.
        let line = doctor_line(
            &agents,
            Some(HostPlatform::LinuxX64),
            &search,
            Some(Path::new("/usr/bin/gpg")),
            Some(Installer::Homebrew),
        );
        assert_eq!(
            line.evidence,
            "npm, node missing for installing Node1, Node2 in isolation"
        );
        let warning = line.finding.unwrap();
        assert!(
            warning
                .why
                .starts_with("installing Node1, Node2 in isolation needs"),
            "{}",
            warning.why
        );
        assert_eq!(
            warning.fix,
            Some(FixAction::CopyCommand("brew install node".to_owned()))
        );
    }

    /// GitHub #265: `AGENT_021` warns only where an agent that the person
    /// chose and that is not installed yet needs the missing program, and
    /// it names only such agents. Without one it is a notice (`Info`) that
    /// names the agents not installed yet; where only installed agents miss
    /// a program, it names those for their update.
    ///
    /// Mutation proof: with `Severity::Warning` for every stake in
    /// `missing_line` the second case is a warning and this fails; without
    /// the filter on the deciding stake in `doctor_line` the first case names
    /// `Other` and this fails.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_finding_follows_the_stake_of_the_agents() {
        use crate::agent::depot::recipe::DepotRecipe;
        const NODE: &[HostProgram] = &[HostProgram::always("present"), HostProgram::always("npm")];
        let (_dir, search) = host();
        let base = known_agents()
            .iter()
            .find_map(|agent| agent.recipe)
            .expect("a known agent has a recipe");
        let stand_in = |name: &'static str| KnownAgent {
            id: name,
            display_name: name,
            recipe: Some(DepotRecipe {
                install: Some(InstallRecipe {
                    host_programs: NODE,
                    signature: None,
                    ..CLAUDE_INSTALL
                }),
                ..base
            }),
            ..known_agents()[0]
        };
        let line = |agents: &[(KnownAgent, Stake)]| {
            doctor_line(
                agents,
                Some(HostPlatform::LinuxX64),
                &search,
                Some(Path::new("/usr/bin/gpg")),
                Some(PackageManager::Apt.into()),
            )
        };

        let chosen = line(&[
            (stand_in("Chosen"), Stake::Needed),
            (stand_in("Other"), Stake::Optional),
            (stand_in("Done"), Stake::Installed),
        ]);
        assert_eq!(
            chosen.evidence,
            "npm missing for installing Chosen in isolation"
        );
        let found = chosen.finding.unwrap();
        assert_eq!(found.code, AGENT_021);
        assert_eq!(found.severity, Severity::Warning);
        assert!(!found.why.contains("Other"), "{}", found.why);
        assert!(!found.why.contains("Done"), "{}", found.why);

        let unchosen = line(&[
            (stand_in("Other"), Stake::Optional),
            (stand_in("Done"), Stake::Installed),
        ]);
        assert_eq!(
            unchosen.evidence,
            "npm missing for installing Other in isolation"
        );
        let found = unchosen.finding.unwrap();
        assert_eq!(found.severity, Severity::Info);
        assert!(!found.why.contains("Done"), "{}", found.why);
        assert_eq!(
            found.fix,
            Some(FixAction::CopyCommand("sudo apt install npm".to_owned()))
        );

        let installed = line(&[(stand_in("Done"), Stake::Installed)]);
        assert_eq!(
            installed.evidence,
            "npm missing for updating Done in isolation"
        );
        assert_eq!(installed.finding.unwrap().severity, Severity::Info);
    }

    #[test]
    fn groups_read_as_an_english_listing() {
        let parts = |n: usize| (1..=n).map(|i| format!("p{i}")).collect::<Vec<_>>();
        assert_eq!(listing(&parts(1)), "p1");
        assert_eq!(listing(&parts(2)), "p1 and p2");
        assert_eq!(listing(&parts(3)), "p1, p2, and p3");
    }
}
