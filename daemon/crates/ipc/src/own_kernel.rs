//! The ways out of the isolation level "Own kernel" (GitHub #321).
//!
//! A start that the level refuses, because something is missing on this
//! computer (`SANDBOX_045`) or because it does not carry the agent of the
//! session (`AGENT_015`), names what to change instead. That depends on where
//! the values come from: a value written to `config.toml` changes nothing
//! while a layer above it sets another, and a setting for one project cannot
//! go below the minimum of all projects. Every layer that asks for the level
//! is therefore named, from the lowest to the highest, because only in that
//! order each change is accepted. A step stands beside the sentence only when
//! it leads to a start, and nothing here changes anything by itself.

use std::collections::BTreeMap;
use std::path::Path;

use humanitl_config::agents::{AgentSource, SourceLock, SourceOrigin, effective_source};
use humanitl_config::isolation_levels::level_words;
use humanitl_config::{
    Config, LevelLayer, MinIsolation, Origin, Paths, Resolved, SandboxBackendName, SandboxRef,
};
use humanitl_core::block::sanitize_note;
use humanitl_core::diagnostics::codes::SANDBOX_045;
use humanitl_core::shell::shell_path;
use humanitl_core::{Diagnostic, FixAction};
use humanitl_sandbox::agent::depot::own_kernel::{DETAILS, Obstacle, WayOut};
use humanitl_sandbox::agent::depot::{DepotSession, recipe};
use humanitl_sandbox::doctor::BackendGroup;
use humanitl_sandbox::{AUTO_BACKEND, IsolationLevel, PLATFORM_BACKEND_NAME, VM_BACKEND};

use crate::onboarding::{BACKEND_KEY, MIN_ISOLATION_KEY};

/// The values behind the isolation level of a start.
#[derive(Debug, Clone, Copy)]
pub struct Levels<'a> {
    /// The resolved group `sandbox`.
    pub sandbox: &'a SandboxRef,
    /// Which layer set each value.
    pub origins: &'a BTreeMap<String, Origin>,
    /// Every layer that sets the isolation level.
    pub layers: &'a [LevelLayer],
    /// The backend the sandbox profile asks for.
    pub profile_backend: &'a str,
    /// The project folder, for a value set for the project; empty for none.
    pub folder: &'a Path,
}

impl<'a> Levels<'a> {
    /// The values of this resolution, without a sandbox profile and a folder.
    #[must_use]
    pub fn of(resolved: &'a Resolved) -> Self {
        Self {
            sandbox: &resolved.config.sandbox,
            origins: &resolved.origins,
            layers: &resolved.level_layers,
            profile_backend: AUTO_BACKEND,
            folder: Path::new(""),
        }
    }

    /// Whether the layers give the level of the group: the strictest minimum
    /// and the topmost backend. A group resolved for another start does not
    /// match them.
    pub(crate) fn explain_the_level(&self) -> bool {
        let of = |key: &'static str| {
            self.layers
                .iter()
                .filter(move |layer| layer.key == key)
                .map(|layer| layer.value.as_str())
        };
        let minimum = of(MIN_ISOLATION_KEY)
            .filter_map(MinIsolation::parse)
            .max()
            .unwrap_or_default();
        let backend = of(BACKEND_KEY).next_back().unwrap_or(AUTO_BACKEND);
        minimum == self.sandbox.min_isolation.max(MinIsolation::default())
            && backend == humanitl_sandbox::backend_name(self.sandbox.backend)
    }
}

/// What a start path knows about its agent and the values behind it.
#[derive(Debug, Clone, Copy)]
pub struct Start<'a> {
    /// The resolved configuration.
    pub config: &'a Config,
    /// The values behind its isolation level.
    pub levels: Levels<'a>,
    /// The company lock of the agents' sources.
    pub lock: &'a SourceLock,
    /// The service's paths and environment.
    pub paths: &'a Paths,
}

/// The way out for `session`, or nothing: it runs at another level, or
/// nothing about its agent is in the way.
///
/// The agent of this computer comes first, because the level then stays as
/// strong as it was asked for; the lower level follows.
#[must_use]
pub fn way_out(start: &Start<'_>, session: &DepotSession) -> Option<WayOut> {
    let chosen =
        humanitl_sandbox::choose_backend(&start.config.sandbox, start.levels.profile_backend)
            .ok()?;
    if chosen.isolation != IsolationLevel::Kernel {
        return None;
    }
    let obstacle = Obstacle::of_session(session)?;
    let lower = lower_level(&start.levels);
    let locked_source = obstacle
        .source()
        .and_then(|(agent, _)| Some((agent, start.lock.for_agent(agent)?.by.as_str())));
    let Some((agent, by)) = locked_source else {
        let source = obstacle
            .source()
            .and_then(|(agent, _)| source_way(start, agent));
        return Some(match source {
            Some(source) => WayOut {
                sentence: format!("{}. {}", source.sentence, lower.way.sentence),
                fix: source.fix.or(lower.way.fix),
            },
            None => lower.way,
        });
    };
    let fixed = format!(
        "The company lock {} fixes the source of {} to the isolated installation",
        sanitize_note(by),
        shown(agent)
    );
    Some(if lower.locked {
        WayOut {
            sentence: format!(
                "{fixed}. {}. No session can start under these company settings",
                lower.way.sentence
            ),
            fix: None,
        }
    } else {
        WayOut {
            sentence: format!("{fixed}. {}", lower.way.sentence),
            fix: lower.way.fix,
        }
    })
}

/// `refused` with the way to a lower level, when it is the refusal of a
/// computer that lacks something for "Own kernel". Its own step, which keeps
/// the level, stays first; the reasons ([`DETAILS`]) stay last.
#[must_use]
pub fn with_lower_level(levels: &Levels<'_>, mut refused: Diagnostic) -> Diagnostic {
    if refused.code != SANDBOX_045 {
        return refused;
    }
    let way = lower_level(levels).way;
    refused.why = match refused.why.split_once(DETAILS) {
        Some((plain, details)) => format!("{plain} {}.{DETAILS}{details}", way.sentence),
        None => format!("{}. {}", refused.why, way.sentence),
    };
    refused.fix = refused.fix.or(way.fix);
    refused
}

/// The groups of the doctor with the way to a lower level in every refusal of
/// a computer that lacks something ([`with_lower_level`]), when the
/// configuration asks for "Own kernel". Otherwise nothing waits for that
/// level, and the groups stay as they are.
#[must_use]
pub fn with_lower_level_in(levels: &Levels<'_>, groups: Vec<BackendGroup>) -> Vec<BackendGroup> {
    if changes(levels).is_empty() {
        return groups;
    }
    groups
        .into_iter()
        .map(|mut group| {
            group.checks = group
                .checks
                .into_iter()
                .map(|check| check.map_diagnostic(|found| with_lower_level(levels, found)))
                .collect();
            group
        })
        .collect()
}

/// The way to a level below "Own kernel".
#[derive(Debug, Clone, PartialEq)]
pub struct Lower {
    /// The sentence and the step.
    pub way: WayOut,
    /// Whether a company lock holds the level.
    pub locked: bool,
}

/// What must change for a start at the level of this system.
#[must_use]
pub fn lower_level(levels: &Levels<'_>) -> Lower {
    lower(levels, &changes(levels))
}

/// What must change below the settings of the project, so that they may
/// choose the level of this system: the minimum of the other layers, and a
/// backend only from a layer above the project, which sets its own.
#[must_use]
pub fn lower_minimum(resolved: &Resolved) -> Lower {
    let levels = Levels::of(resolved);
    let project = Origin::ProjectChoice.rank();
    let mut changes = changes(&levels);
    changes.retain(|c| {
        *c.origin != Origin::ProjectChoice && (c.key != BACKEND_KEY || c.origin.rank() > project)
    });
    lower(&levels, &changes)
}

/// The level of this system, as `sandbox.min_isolation` writes it.
fn system_level() -> MinIsolation {
    let level = humanitl_sandbox::isolation_of(PLATFORM_BACKEND_NAME);
    MinIsolation::ALL
        .into_iter()
        .find(|floor| IsolationLevel::from(*floor) == level)
        .unwrap_or_default()
}

/// One value that asks for "Own kernel", and the one to write there instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Change<'a> {
    key: &'static str,
    value: &'static str,
    origin: &'a Origin,
}

/// Every value that asks for the level, from the lowest layer to the highest,
/// in one layer the minimum first: the minimum of every layer counts, of the
/// backend only the value that applies. The settings of the project write both
/// keys, so once they change anyway, a backend of a layer below them stays:
/// changing it too would lower other projects for nothing.
fn changes<'a>(levels: &Levels<'a>) -> Vec<Change<'a>> {
    let sandbox = levels.sandbox;
    // A configuration without layers was built by hand; its values count as
    // those of the file.
    let origin_of = |key: &str| levels.origins.get(key).unwrap_or(&Origin::Global);
    let of = |key: &'static str| levels.layers.iter().filter(move |layer| layer.key == key);
    let mut changes = Vec::new();
    if sandbox.min_isolation == MinIsolation::Kernel {
        let change = |origin| Change {
            key: MIN_ISOLATION_KEY,
            value: system_level().as_str(),
            origin,
        };
        changes.extend(
            of(MIN_ISOLATION_KEY)
                .filter(|layer| MinIsolation::parse(&layer.value) == Some(MinIsolation::Kernel))
                .map(|layer| change(&layer.origin)),
        );
        if changes.is_empty() {
            changes.push(change(origin_of(MIN_ISOLATION_KEY)));
        }
    }
    if humanitl_sandbox::backend_name(sandbox.backend) == VM_BACKEND {
        changes.push(Change {
            key: BACKEND_KEY,
            value: AUTO_BACKEND,
            origin: of(BACKEND_KEY)
                .next_back()
                .map_or_else(|| origin_of(BACKEND_KEY), |layer| &layer.origin),
        });
    }
    let project = Origin::ProjectChoice.rank();
    if changes.iter().any(|c| *c.origin == Origin::ProjectChoice) {
        changes.retain(|c| c.key != BACKEND_KEY || c.origin.rank() >= project);
    }
    changes.sort_by_key(|change| change.origin.rank());
    changes
}

/// The sentence and the step for `changes`.
fn lower(levels: &Levels<'_>, changes: &[Change<'_>]) -> Lower {
    if let Some((change, by)) = changes.iter().find_map(|change| match change.origin {
        Origin::Policy(by) => Some((change, by)),
        _ => None,
    }) {
        return Lower {
            way: WayOut {
                sentence: format!(
                    "The company lock {} fixes {} to the isolation level \"Own kernel\", so only \
                     your company can allow a lower one",
                    sanitize_note(by),
                    change.key
                ),
                fix: None,
            },
            locked: true,
        };
    }
    let name = level_words(system_level()).name;
    if !starts_after(levels) {
        return Lower {
            way: WayOut {
                sentence: format!(
                    "The sandbox profile itself asks for this level; to start at the level \
                     \"{name}\", choose another sandbox profile"
                ),
                fix: None,
            },
            locked: false,
        };
    }
    let mut places: Vec<Place<'_>> = Vec::new();
    for change in changes {
        match places
            .iter_mut()
            .find(|place| place.origin == change.origin)
        {
            Some(place) => place.changes.push(change),
            None => places.push(Place {
                origin: change.origin,
                changes: vec![change],
            }),
        }
    }
    let words: Vec<String> = places.iter().map(|place| place.words(levels)).collect();
    // The flag belongs to the start of a session in a folder.
    let single = !levels.folder.as_os_str().is_empty();
    Lower {
        way: WayOut {
            sentence: format!(
                "To start at the lower level \"{name}\", {}{}",
                words.join(", then "),
                consequence(changes, single)
            ),
            fix: step(levels, &places),
        },
        locked: false,
    }
}

/// Whether the backend of this system starts once every value of the
/// configuration that asks for more is changed.
fn starts_after(levels: &Levels<'_>) -> bool {
    let after = SandboxRef {
        backend: SandboxBackendName::Auto,
        min_isolation: system_level(),
        ..levels.sandbox.clone()
    };
    humanitl_sandbox::choose_backend(&after, levels.profile_backend).is_ok()
}

/// What all the changes mean beyond this start, in plain words.
fn consequence(changes: &[Change<'_>], single: bool) -> String {
    let everywhere = |change: &Change<'_>| {
        !matches!(
            change.origin,
            Origin::ProjectChoice | Origin::ProfileProject(_) | Origin::Cli
        )
    };
    let of = |key: &'static str| changes.iter().filter(move |change| change.key == key);
    let mut parts = Vec::new();
    if of(MIN_ISOLATION_KEY).any(everywhere) {
        parts.push("this lowers the minimum isolation for all projects".to_owned());
    } else if of(MIN_ISOLATION_KEY).next().is_some() {
        parts.push("this lowers the minimum isolation of this project".to_owned());
    }
    if of(BACKEND_KEY).any(everywhere) {
        parts.push(format!(
            "every project without a choice of its own then starts at \"{}\"",
            level_words(system_level()).name
        ));
    }
    let mut said = parts.join(", and ");
    if !said.is_empty() {
        said.insert_str(0, "; ");
    }
    if single && of(MIN_ISOLATION_KEY).next().is_none() {
        said.push_str("; for a single start, add --backend ");
        said.push_str(PLATFORM_BACKEND_NAME);
    }
    said
}

/// One layer and what changes there.
struct Place<'a> {
    origin: &'a Origin,
    changes: Vec<&'a Change<'a>>,
}

impl Place<'_> {
    /// What to do there, as part of a sentence.
    fn words(&self, levels: &Levels<'_>) -> String {
        let values = self
            .changes
            .iter()
            .map(|change| format!("{} to {}", change.key, change.value))
            .collect::<Vec<_>>()
            .join(" and ");
        match self.origin {
            Origin::ProjectChoice => "choose it in the settings of this project".to_owned(),
            Origin::Cli => "leave out the isolation level given for this start".to_owned(),
            Origin::Env(name) => format!(
                "set the environment variable {} to {}",
                sanitize_note(name),
                self.changes[0].value
            ),
            Origin::ProfileGlobal(name) => {
                format!("set {values} in the profile {}", sanitize_note(name))
            }
            Origin::ProfileProject(path) => format!(
                "set {values} in {}",
                sanitize_note(&path.display().to_string())
            ),
            // With a company lock of the same key no command writes it.
            _ if self.by_hand(levels) => format!("set {values} in config.toml with an editor"),
            _ => format!("set {values} in config.toml"),
        }
    }

    /// Whether a company lock of one of the keys refuses to write it.
    fn by_hand(&self, levels: &Levels<'_>) -> bool {
        self.changes.iter().any(|change| {
            levels
                .layers
                .iter()
                .any(|layer| layer.key == change.key && matches!(layer.origin, Origin::Policy(_)))
        })
    }
}

/// The step for `places`: none unless it changes every one of them.
fn step(levels: &Levels<'_>, places: &[Place<'_>]) -> Option<FixAction> {
    if let [place] = places
        && let [change] = place.changes.as_slice()
    {
        match place.origin {
            Origin::Env(name) => {
                return Some(FixAction::SetEnv {
                    key: name.clone(),
                    value: change.value.to_owned(),
                });
            }
            Origin::Default | Origin::Global | Origin::ProfileBuiltin(_)
                if !place.by_hand(levels) =>
            {
                return humanitl_config::value::change_setting(change.key, change.value);
            }
            _ => {}
        }
    }
    let mut commands = Vec::new();
    for place in places {
        match place.origin {
            Origin::ProjectChoice => commands.push(project_settings(levels.folder)),
            Origin::Default | Origin::Global | Origin::ProfileBuiltin(_)
                if !place.by_hand(levels) =>
            {
                commands.extend(
                    place.changes.iter().map(|change| {
                        format!("humanitl config set {} {}", change.key, change.value)
                    }),
                );
            }
            _ => return None,
        }
    }
    (!commands.is_empty()).then(|| FixAction::CopyCommand(commands.join(" && ")))
}

/// The way that takes `agent` from this computer: only where it is here and
/// nothing else would then be in the way.
fn source_way(start: &Start<'_>, agent: &str) -> Option<WayOut> {
    let known = recipe::known(agent)?;
    let here = crate::onboarding::on_host(start.paths.env(), start.config, agent, known.program);
    if !here || Obstacle::of_choice(start.config, start.lock, agent, AgentSource::Host).is_some() {
        return None;
    }
    let host = AgentSource::Host.as_str();
    let key = format!("agents.{agent}.source");
    let write = Some(FixAction::CopyCommand(format!(
        "humanitl agents source {agent} {host}"
    )));
    // The agent's own key wins over `agents.source` from any layer.
    let own = effective_source(agent, start.config, start.lock).origin == SourceOrigin::Agent;
    let (place, fix) = match start.levels.origins.get(&key).filter(|_| own) {
        Some(Origin::Policy(_)) => return None,
        Some(Origin::Cli) => ("; its source was given for this start".to_owned(), None),
        Some(Origin::ProjectChoice) => (
            " in the settings of this project".to_owned(),
            Some(FixAction::CopyCommand(project_settings(
                start.levels.folder,
            ))),
        ),
        Some(Origin::Env(name)) => (
            format!(
                " with the environment variable {} set to {host}",
                sanitize_note(name)
            ),
            Some(FixAction::SetEnv {
                key: name.clone(),
                value: host.to_owned(),
            }),
        ),
        Some(Origin::ProfileGlobal(name)) => (
            format!(
                " with {key} set to {host} in the profile {}",
                sanitize_note(name)
            ),
            None,
        ),
        Some(Origin::ProfileProject(path)) => (
            format!(
                " with {key} set to {host} in {}",
                sanitize_note(&path.display().to_string())
            ),
            None,
        ),
        Some(Origin::Default | Origin::Global | Origin::ProfileBuiltin(_)) | None => {
            (", for all projects".to_owned(), write)
        }
    };
    Some(WayOut {
        sentence: format!("Take {} from this computer instead{place}", shown(agent)),
        fix,
    })
}

fn shown(agent: &str) -> &str {
    recipe::known(agent).map_or(agent, |known| known.display_name)
}

/// The settings of this project, where a value set for it changes.
fn project_settings(folder: &Path) -> String {
    if folder.as_os_str().is_empty() {
        "humanitl settings".to_owned()
    } else {
        format!("humanitl settings --project {}", shell_path(folder))
    }
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests;
