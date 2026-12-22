//! Whether an agent that comes as an npm package runs on the Node.js of this
//! computer: before an install or update is taken over, and for a version
//! that is installed already (GitHub #307).
//!
//! **Before an install.** The run's script asks npm first for what the
//! registry says about the release (`npm view`, inside the maintenance
//! sandbox, the same address the install asks anyway) and leaves the answer
//! in the run's work directory: [`RELEASE_FILE`] for the release npm is about
//! to install, [`RELEASES_FILE`] for the others. The daemon reads them while
//! the run goes ([`NodeGate::look`]) and ends it where the Node.js of a
//! session is too old, before npm has downloaded the agent. The takeover
//! looks again, and once more at the package itself, so a run that ended
//! before the daemon looked is refused all the same. The script decides
//! nothing.
//!
//! **What the answer is trusted with.** Version numbers and a range of
//! version numbers, each parsed strictly ([`Range`], [`Release`]); no text of
//! the registry reaches a finding. An answer that is missing, too large or
//! says nothing readable holds nothing up.
//!
//! **An installed version** is judged by its own `package.json` in the
//! isolated installation ([`installed_finding`]). It lies there for versions
//! an earlier Humanitl installed too, and the manifest carries its SHA-256,
//! so nothing is recorded a second time.

use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};

use humanitl_core::{Diagnostic, Severity};

use super::adopt::{self, open_dir, read_small};
use super::host_programs::HostSearch;
use super::maintenance::MaintenanceTask;
use super::recipe::{KnownAgent, VendorSource};
use super::store::Depot;
use crate::agent::node::{self, Needs, Outcome, Range, Release, SessionNode};

/// What npm said about the release it is about to install, relative to the
/// run's work directory; written whole or not at all, and after
/// [`RELEASES_FILE`].
pub const RELEASE_FILE: &str = "npm-release.json";

/// What npm said about every release.
pub const RELEASES_FILE: &str = "npm-releases.json";

/// Where npm puts the packages of a run, relative to the run's home and to
/// the version in the isolated installation.
const NODE_MODULES: &str = ".npm-global/lib/node_modules";

/// The `package.json` of the agent's npm package, relative to the top of an
/// installed version; `None` for an agent that comes another way.
#[must_use]
pub fn package_json_path(agent: &KnownAgent) -> Option<PathBuf> {
    match agent.recipe?.vendor?.source {
        VendorSource::Npm { package, .. } => {
            Some(Path::new(NODE_MODULES).join(package).join("package.json"))
        }
        VendorSource::Script { .. } => None,
    }
}

/// What [`NodeGate::look`] found.
#[derive(Debug, Clone, PartialEq)]
pub enum Look {
    /// The run has not asked yet.
    Waiting,
    /// Nothing against the release, or nothing known of it.
    Passed,
    /// The release does not run on the Node.js of a session.
    Refused(Box<Diagnostic>),
}

/// The check of one install or update run.
#[derive(Debug, Clone)]
pub struct NodeGate {
    agent: &'static KnownAgent,
    task: MaintenanceTask,
    requested: Option<String>,
    current: Option<String>,
    work: PathBuf,
    node: SessionNode,
}

impl NodeGate {
    /// The check of a run of `task` with the work directory `work`, for the
    /// Node.js `node` of a session. `requested` is the version asked for,
    /// `current` the one installed now.
    pub(crate) const fn new(
        agent: &'static KnownAgent,
        task: MaintenanceTask,
        requested: Option<String>,
        current: Option<String>,
        work: PathBuf,
        node: SessionNode,
    ) -> Self {
        Self {
            agent,
            task,
            requested,
            current,
            work,
            node,
        }
    }

    /// Reads what the run learned about the release.
    ///
    /// Blocking: reads files.
    #[must_use]
    pub fn look(&self) -> Look {
        let answer = match self.read(RELEASE_FILE) {
            Ok(Some(answer)) => answer,
            Ok(None) => return Look::Waiting,
            // Too large, a link, no file: nothing is known.
            Err(()) => return Look::Passed,
        };
        let release = serde_json::from_slice(&answer)
            .ok()
            .and_then(|value: serde_json::Value| Published::read(the_one(&value)?));
        let Some(release) = release.filter(|release| {
            self.requested
                .as_ref()
                .is_none_or(|asked| *asked == release.version.to_string())
        }) else {
            return Look::Passed;
        };
        self.judge(release.version, &release.range)
            .map_or(Look::Passed, |found| Look::Refused(Box::new(found)))
    }

    /// Judges the package a run left, by its own `package.json` in the
    /// program tree `tree`.
    pub(crate) fn look_at_tree(
        &self,
        tree: std::os::fd::BorrowedFd<'_>,
        version: &str,
    ) -> Option<Diagnostic> {
        let bytes = read_small(
            tree,
            &package_json_path(self.agent)?,
            node::PACKAGE_JSON_CAP,
        )
        .ok()
        .flatten()?;
        self.judge(Release::parse(version)?, &node::range_in(&bytes)?)
    }

    fn judge(&self, version: Release, range: &Range) -> Option<Diagnostic> {
        let agent = self.agent;
        let version_text = version.to_string();
        node::finding(
            &Needs {
                name: agent.display_name,
                version: Some(&version_text),
                range,
            },
            &self.node,
            || Outcome {
                so: match (self.task, &self.current) {
                    (MaintenanceTask::Update, Some(current)) => {
                        format!("nothing was changed and version {current} stays installed")
                    }
                    _ => "nothing was installed".to_owned(),
                },
                then: format!("{} {} again", self.task.as_str(), agent.display_name),
                older: self.older(version).map(|older| {
                    let command = version_command(self.task, agent, &older);
                    (older, command)
                }),
                ask: None,
                severity: Severity::Error,
            },
        )
    }

    /// The newest release before `version` that names a range the Node.js of
    /// a session is in. A release that names none is not offered: nobody
    /// knows whether it runs.
    fn older(&self, version: Release) -> Option<String> {
        let SessionNode::Found { version: there, .. } = &self.node else {
            return None;
        };
        let answer = self.read(RELEASES_FILE).ok().flatten()?;
        let newest = match serde_json::from_slice(&answer).ok()? {
            serde_json::Value::Array(all) => all.iter().filter_map(Published::read).collect(),
            one => Vec::from_iter(Published::read(&one)),
        }
        .into_iter()
        .filter(|release| release.version < version && release.range.holds(*there))
        .map(|release| release.version)
        .max()?
        .to_string();
        // The one that is installed stays anyway.
        (self.current.as_ref() != Some(&newest)).then_some(newest)
    }

    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, ()> {
        let dir = open_dir(&self.work).map_err(|_| ())?;
        read_small(dir.as_fd(), Path::new(name), adopt::SMALL_FILE_CAP).map_err(|_| ())
    }
}

/// The release in an answer about one: npm 12 puts it into an array, older
/// ones give it bare. More than one is no answer.
fn the_one(answer: &serde_json::Value) -> Option<&serde_json::Value> {
    match answer {
        serde_json::Value::Array(all) => match all.as_slice() {
            [one] => Some(one),
            _ => None,
        },
        one => Some(one),
    }
}

/// One release as `npm view <spec> name version engines.node --json` names
/// it.
struct Published {
    version: Release,
    range: Range,
}

impl Published {
    /// `None` for a pre-release and for one without a readable range.
    fn read(value: &serde_json::Value) -> Option<Self> {
        Some(Self {
            version: Release::parse(value.get("version")?.as_str()?)?,
            range: Range::parse(value.get("engines.node")?.as_str()?)?,
        })
    }
}

/// The command that brings `version`.
fn version_command(task: MaintenanceTask, agent: &KnownAgent, version: &str) -> String {
    format!(
        "humanitl agents {} {} --version {version}",
        task.as_str(),
        agent.id
    )
}

/// Why version `version` in the isolated installation of `agent` does not
/// start here: the Node.js a session finds with `search` is too old for its
/// package (`AGENT_024`), or there is none (`AGENT_006`). `None` when it
/// starts, when the agent comes another way, and when nothing is known.
///
/// Where the installation still holds another version that does run, the
/// finding offers to go back to it.
///
/// Blocking: reads the package's `package.json`, and only where it names a
/// range may start the system's `node --version`.
#[must_use]
pub fn installed_finding(
    agent: &KnownAgent,
    depot: &Depot,
    version: &str,
    search: &HostSearch,
) -> Option<Diagnostic> {
    let range = installed_range(agent, depot, version)?;
    let node = SessionNode::measure(search);
    node::finding(
        &Needs {
            name: agent.display_name,
            version: Some(version),
            range: &range,
        },
        &node,
        || Outcome {
            so: "no session starts with it".to_owned(),
            then: "start the session again".to_owned(),
            older: kept_that_runs(agent, depot, version, &node).map(|kept| {
                let command = version_command(MaintenanceTask::Update, agent, &kept);
                (kept, command)
            }),
            // The run ends in this check again, which then knows the
            // registry's releases ([`NodeGate::older`]).
            ask: Some(format!("humanitl agents update {}", agent.id)),
            severity: Severity::Blocking,
        },
    )
}

/// The newest other version the installation holds that runs on `node`.
fn kept_that_runs(
    agent: &KnownAgent,
    depot: &Depot,
    version: &str,
    node: &SessionNode,
) -> Option<String> {
    let SessionNode::Found { version: there, .. } = node else {
        return None;
    };
    depot.versions().into_iter().find(|kept| {
        kept != version
            && installed_range(agent, depot, kept).is_some_and(|range| range.holds(*there))
    })
}

fn installed_range(agent: &KnownAgent, depot: &Depot, version: &str) -> Option<Range> {
    let path = package_json_path(agent)?;
    let dir = open_dir(&depot.program_dir().join(version)).ok()?;
    node::range_in(
        &read_small(dir.as_fd(), &path, node::PACKAGE_JSON_CAP)
            .ok()
            .flatten()?,
    )
}

#[cfg(test)]
mod tests;
