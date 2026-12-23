//! Tests of the ways out of the isolation level "Own kernel" (GitHub #321),
//! with configurations resolved from their layers. Where a step is named it is
//! taken, layer by layer as the commands do it, and the start is tried again.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use humanitl_config::agents::{AgentSource, LockScope, SourceLock};
use humanitl_config::{Env, Paths, PolicyLocks, ProfileSource, ProjectChoice, Resolved, Sources};
use humanitl_core::diagnostics::codes::{SANDBOX_035, SANDBOX_045};
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_sandbox::agent::depot::own_kernel::WayOut;
use humanitl_sandbox::agent::depot::{DepotMount, DepotSession};
use humanitl_sandbox::doctor::{BackendCheckId, BackendGroup, CheckOutcome};
use humanitl_sandbox::{AUTO_BACKEND, IsolationLevel, PLATFORM_BACKEND_NAME, VM_BACKEND};

use super::{
    Levels, Start, lower_level, lower_minimum, way_out, with_lower_level, with_lower_level_in,
};

const AGENT: &str = "claude";
const BACKEND: &str = "sandbox.backend";
const FLOOR: &str = "sandbox.min_isolation";
const FOLDER: &str = "/home/x/my project";
const COMPANY: &str = "/etc/humanitl/policy.toml";

/// The layers of one configuration.
#[derive(Debug, Clone, Default)]
struct Layers {
    global: Vec<(&'static str, String)>,
    profile: String,
    choice: Vec<(&'static str, String)>,
    env: Vec<(&'static str, &'static str)>,
    company: Vec<(&'static str, &'static str)>,
}

fn own_kernel() -> Vec<(&'static str, String)> {
    vec![
        (BACKEND, VM_BACKEND.to_owned()),
        (FLOOR, "kernel".to_owned()),
    ]
}

fn only(key: &'static str) -> Vec<(&'static str, String)> {
    own_kernel()
        .into_iter()
        .filter(|(k, _)| *k == key)
        .collect()
}

impl Layers {
    /// Resolves them as the background service does.
    fn load(&self) -> Result<Resolved, Diagnostic> {
        let dir = tempfile::tempdir().unwrap();
        let global = dir.path().join("config.toml");
        let text: String = self
            .global
            .iter()
            .flat_map(|(key, value)| [*key, " = \"", value.as_str(), "\"\n"])
            .collect();
        std::fs::write(&global, text).unwrap();
        let mut sources = Sources::empty()
            .with_env(Env::from_pairs(self.env.iter().copied()))
            .with_policy(
                self.company
                    .iter()
                    .fold(PolicyLocks::none(), |locks, (key, value)| {
                        locks.with(*key, *value, COMPANY)
                    }),
            );
        sources.global_toml = Some(global);
        if !self.profile.is_empty() {
            let file = dir.path().join("strict.toml");
            std::fs::write(&file, &self.profile).unwrap();
            sources = sources.with_profiles([ProfileSource::File(file)]);
        }
        if !self.choice.is_empty() {
            sources = sources.with_project_choice(Some(ProjectChoice::from_pairs(
                self.choice
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.clone())),
            )?));
        }
        humanitl_config::load(&sources)
    }

    /// Takes `fix` as a person would: `config.toml`, the choice for the
    /// project or the environment. Every command must be accepted in turn.
    fn take(&mut self, fix: &FixAction) {
        let set = |values: &mut Vec<(&'static str, String)>, key: &str, value: &str| {
            let key = [BACKEND, FLOOR].into_iter().find(|k| *k == key).unwrap();
            values.retain(|(k, _)| *k != key);
            values.push((key, value.to_owned()));
        };
        match fix {
            FixAction::ChangeSetting { key, value } => set(&mut self.global, key, value),
            FixAction::SetEnv { key, value } => {
                let value: &'static str = value.clone().leak();
                let entry = self.env.iter_mut().find(|(k, _)| k == key).unwrap();
                entry.1 = value;
            }
            FixAction::CopyCommand(line) => {
                for command in line.split(" && ") {
                    if let Some(rest) = command.strip_prefix("humanitl config set ") {
                        let (key, value) = rest.split_once(' ').unwrap();
                        set(&mut self.global, key, value);
                    } else {
                        assert_eq!(command, format!("humanitl settings --project '{FOLDER}'"));
                        // The settings of a project write both keys.
                        self.choice = vec![
                            (BACKEND, AUTO_BACKEND.to_owned()),
                            (FLOOR, "namespaces".to_owned()),
                        ];
                        self.load().expect("the choice is accepted");
                    }
                }
            }
            other => panic!("unexpected step {other:?}"),
        }
    }
}

fn levels(resolved: &Resolved) -> Levels<'_> {
    Levels {
        folder: Path::new(FOLDER),
        ..Levels::of(resolved)
    }
}

fn level_of(resolved: &Resolved) -> Option<IsolationLevel> {
    humanitl_sandbox::choose_backend(&resolved.config.sandbox, AUTO_BACKEND)
        .ok()
        .map(|choice| choice.isolation)
}

fn command(line: &str) -> FixAction {
    FixAction::CopyCommand(line.to_owned())
}

/// Where the level may come from: the name of the case, its layers, the
/// commands of the step (empty for a setting or a variable) and a part of the
/// sentence.
fn cases() -> [(&'static str, Layers, String, &'static str); 7] {
    let project = format!("humanitl settings --project '{FOLDER}'");
    let floor = "humanitl config set sandbox.min_isolation namespaces";
    let backend = "humanitl config set sandbox.backend auto";
    let all_projects = "this lowers the minimum isolation for all projects";
    [
        (
            "the first run chose the level",
            Layers {
                global: own_kernel(),
                ..Layers::default()
            },
            format!("{floor} && {backend}"),
            all_projects,
        ),
        (
            "and the project as well",
            Layers {
                global: own_kernel(),
                choice: own_kernel(),
                ..Layers::default()
            },
            format!("{floor} && {project}"),
            all_projects,
        ),
        (
            "the minimum of all projects, the backend of this one",
            Layers {
                global: only(FLOOR),
                choice: only(BACKEND),
                ..Layers::default()
            },
            format!("{floor} && {project}"),
            all_projects,
        ),
        (
            "the backend of all projects, the minimum of this one",
            Layers {
                global: only(BACKEND),
                choice: only(FLOOR),
                ..Layers::default()
            },
            project.clone(),
            "this lowers the minimum isolation of this project",
        ),
        (
            "only this project",
            Layers {
                choice: own_kernel(),
                ..Layers::default()
            },
            project.clone(),
            "this lowers the minimum isolation of this project",
        ),
        (
            "the backend alone",
            Layers {
                global: only(BACKEND),
                ..Layers::default()
            },
            String::new(),
            "for a single start, add --backend ",
        ),
        (
            "a variable of the environment",
            Layers {
                env: vec![("HUMANITL_SANDBOX__BACKEND", VM_BACKEND)],
                ..Layers::default()
            },
            String::new(),
            "set the environment variable HUMANITL_SANDBOX__BACKEND to auto",
        ),
    ]
}

/// Every layer that asks for "Own kernel" is named, in the order in which a
/// change is accepted, and the step, once taken, leads to a start at the level
/// "Namespaces". The lowered minimum is said in plain words.
///
/// Mutation proof: take only the topmost layer in `changes`, sort the layers
/// the other way round, or keep a backend below the settings of the project.
#[test]
fn the_step_to_a_lower_level_leads_to_a_start() {
    for (name, mut layers, commands, says) in cases() {
        let resolved = layers.load().unwrap();
        assert_eq!(level_of(&resolved), Some(IsolationLevel::Kernel), "{name}");
        let lower = lower_level(&levels(&resolved));
        assert!(!lower.locked, "{name}");
        let WayOut { sentence, fix } = lower.way;
        assert!(sentence.contains(says), "{name}: {sentence}");
        assert_eq!(
            sentence.contains("--backend"),
            resolved.config.sandbox.min_isolation < humanitl_config::MinIsolation::Kernel,
            "a flag for one start does not pass the minimum: {name}: {sentence}"
        );
        let fix = fix.unwrap_or_else(|| panic!("{name}: {sentence}"));
        if !commands.is_empty() {
            assert_eq!(fix, command(&commands), "{name}");
        }
        let elsewhere = |layers: &Layers| {
            let other = Layers {
                choice: Vec::new(),
                ..layers.clone()
            };
            level_of(&other.load().unwrap())
        };
        let before = elsewhere(&layers);
        layers.take(&fix);
        let after = layers.load().unwrap();
        assert_eq!(level_of(&after), Some(IsolationLevel::Namespaces), "{name}");
        // What the step does to a project without a choice of its own, the
        // sentence says.
        assert!(
            before == elsewhere(&layers)
                || [
                    "for all projects",
                    "every project without a choice of its own"
                ]
                .iter()
                .any(|said| sentence.contains(said)),
            "{name}: {sentence}"
        );
    }
}

/// A layer no command writes is named with its place, and there is no step
/// that would change only a part.
#[test]
fn a_place_without_a_command_is_named_and_leaves_no_step() {
    let resolved = Layers {
        global: own_kernel(),
        profile: "[config.sandbox]\nmin_isolation = \"kernel\"\n".to_owned(),
        ..Layers::default()
    }
    .load()
    .unwrap();
    let way = lower_level(&levels(&resolved)).way;
    assert_eq!(way.fix, None, "{}", way.sentence);
    let file = way.sentence.find("in config.toml").unwrap();
    let profile = way.sentence.find("in the profile strict").unwrap();
    assert!(file < profile, "{}", way.sentence);

    // Where the sandbox profile itself asks for the level, no setting helps.
    let resolved = Layers {
        global: only(BACKEND),
        ..Layers::default()
    }
    .load()
    .unwrap();
    let way = lower_level(&Levels {
        profile_backend: VM_BACKEND,
        ..levels(&resolved)
    })
    .way;
    assert_eq!(way.fix, None);
    assert!(
        way.sentence.contains("choose another sandbox profile"),
        "{}",
        way.sentence
    );
}

/// A company lock on either key: no lower level is suggested, no flag and no
/// step, and the sentence says who can change it.
///
/// Mutation proof: skip the look for `Origin::Policy` in `lower`.
#[test]
fn a_company_lock_suggests_no_lower_level() {
    for (key, value) in [(FLOOR, "kernel"), (BACKEND, VM_BACKEND)] {
        let resolved = Layers {
            global: own_kernel(),
            company: vec![(key, value)],
            ..Layers::default()
        }
        .load()
        .unwrap();
        let lower = lower_level(&levels(&resolved));
        assert!(lower.locked, "{key}");
        assert_eq!(lower.way.fix, None, "{key}");
        let sentence = lower.way.sentence;
        assert!(sentence.contains(COMPANY), "{sentence}");
        assert!(sentence.contains("only your company"), "{sentence}");
        assert!(!sentence.contains("--backend"), "{sentence}");
        assert!(!sentence.contains("To start"), "{sentence}");
    }
    // A lock below the level does not hold it, but no command writes a locked
    // key.
    let resolved = Layers {
        global: only(FLOOR),
        company: vec![(FLOOR, "namespaces"), (BACKEND, VM_BACKEND)],
        ..Layers::default()
    }
    .load()
    .unwrap();
    assert!(lower_level(&levels(&resolved)).locked);
    let resolved = Layers {
        global: own_kernel(),
        company: vec![(FLOOR, "namespaces")],
        ..Layers::default()
    }
    .load()
    .unwrap();
    let lower = lower_level(&levels(&resolved));
    assert!(!lower.locked);
    assert_eq!(lower.way.fix, None);
    assert!(
        lower.way.sentence.contains("config.toml with an editor"),
        "{}",
        lower.way.sentence
    );
}

/// The refusal of a computer that lacks something keeps its own step and gets
/// the way to a lower level; without a step of its own it gets that one too.
#[test]
fn a_computer_that_lacks_something_gets_the_way_to_a_lower_level() {
    let resolved = Layers {
        global: own_kernel(),
        ..Layers::default()
    }
    .load()
    .unwrap();
    let refused = |code, fix: Option<FixAction>| {
        Diagnostic::builder(code, Severity::Blocking)
            .why("Nothing was started".to_owned())
            .maybe_fix(fix)
            .build()
    };
    let bare = with_lower_level(&levels(&resolved), refused(SANDBOX_045, None));
    assert!(
        bare.why.contains("To start at the lower level"),
        "{}",
        bare.why
    );
    assert!(
        matches!(bare.fix, Some(FixAction::CopyCommand(_))),
        "{bare:?}"
    );
    let own = command("sudo apt install something");
    let with = with_lower_level(&levels(&resolved), refused(SANDBOX_045, Some(own.clone())));
    assert_eq!(with.fix, Some(own));
    assert_eq!(with.why, bare.why);
    let mut long = refused(SANDBOX_045, None);
    long.why = "Missing: a program. Details: the level needs it".to_owned();
    let (plain, details) = with_lower_level(&levels(&resolved), long)
        .why
        .split_once(" Details: ")
        .map(|(plain, details)| (plain.to_owned(), details.to_owned()))
        .unwrap();
    assert!(
        plain.starts_with("Missing: a program. To start at the lower level"),
        "{plain}"
    );
    assert_eq!(details, "the level needs it");
    let other = refused(SANDBOX_035, None);
    assert_eq!(with_lower_level(&levels(&resolved), other.clone()), other);
}

/// The doctor names the same way, in every line of the level, when the
/// configuration asks for it, and leaves its lines alone when nothing does.
///
/// Mutation proof: drop the question for `changes` in `with_lower_level_in`.
#[test]
fn the_doctor_names_the_lower_level_only_where_the_level_is_asked_for() {
    let groups = || {
        let line = |code| {
            let found = Diagnostic::builder(code, Severity::Blocking)
                .why("Nothing was started".to_owned())
                .build();
            CheckOutcome::warn(BackendCheckId::Available, "missing", found)
        };
        vec![BackendGroup {
            name: VM_BACKEND,
            stage: VM_BACKEND.to_owned(),
            selected: false,
            checks: vec![
                CheckOutcome::ok(BackendCheckId::Admitted, "admitted"),
                line(SANDBOX_045),
                line(SANDBOX_035),
            ],
        }]
    };
    let calm = Layers::default().load().unwrap();
    assert_eq!(
        with_lower_level_in(&Levels::of(&calm), groups()),
        groups(),
        "nothing asks for the level"
    );
    for key in [FLOOR, BACKEND] {
        let asked = Layers {
            global: only(key),
            ..Layers::default()
        }
        .load()
        .unwrap();
        let shown = with_lower_level_in(&Levels::of(&asked), groups());
        let checks = &shown[0].checks;
        assert_eq!(checks[0], groups()[0].checks[0], "{key}");
        assert_eq!(checks[2], groups()[0].checks[2], "{key}");
        let found = checks[1].diagnostic().unwrap();
        assert!(
            found.why.contains("To start at the lower level"),
            "{key}: {}",
            found.why
        );
        assert!(found.fix.is_some(), "{key}: {found:?}");
    }
}

/// What the settings of a project cannot lower themselves: the minimum of the
/// other layers, without the values of the project.
#[test]
fn the_minimum_of_all_projects_is_lowered_outside_the_project() {
    let mut layers = Layers {
        global: own_kernel(),
        choice: own_kernel(),
        ..Layers::default()
    };
    let fix = lower_minimum(&layers.load().unwrap()).way.fix.unwrap();
    assert_eq!(
        fix,
        FixAction::ChangeSetting {
            key: FLOOR.to_owned(),
            value: "namespaces".to_owned()
        }
    );
    layers.take(&fix);
    layers.choice = vec![
        (BACKEND, AUTO_BACKEND.to_owned()),
        (FLOOR, "namespaces".to_owned()),
    ];
    let after = layers.load().unwrap();
    assert_eq!(level_of(&after), Some(IsolationLevel::Namespaces));
}

/// A company lock on the backend leaves the project no lower level, whatever
/// the minimum is.
#[test]
fn a_locked_backend_makes_a_lower_minimum_useless() {
    let resolved = Layers {
        global: only(FLOOR),
        company: vec![(BACKEND, VM_BACKEND)],
        ..Layers::default()
    }
    .load()
    .unwrap();
    let lower = lower_minimum(&resolved);
    assert!(lower.locked);
    assert_eq!(lower.way.fix, None, "{}", lower.way.sentence);
    assert!(
        lower.way.sentence.contains("only your company"),
        "{}",
        lower.way.sentence
    );
}

/// A session with the isolated agent, resolved from `global`.
fn way_of_agent(
    on_host: bool,
    global: &[(&'static str, &str)],
    choice: &[(&'static str, &str)],
    company: Vec<(&'static str, &'static str)>,
    lock: &SourceLock,
) -> Option<WayOut> {
    let home = tempfile::tempdir().unwrap();
    if on_host {
        let program = home.path().join(".local/bin").join(AGENT);
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::copy("/bin/true", &program).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let owned = |values: &[(&'static str, &str)]| {
        values
            .iter()
            .map(|(key, value)| (*key, (*value).to_owned()))
            .collect::<Vec<_>>()
    };
    let resolved = Layers {
        global: owned(global),
        choice: owned(choice),
        company,
        ..Layers::default()
    }
    .load()
    .unwrap();
    let session = DepotSession {
        mount: Some(DepotMount {
            agent: AGENT.to_owned(),
            version: "1.0.0".to_owned(),
            program_dir: PathBuf::from("/nonexistent"),
            program: AGENT.to_owned(),
            scratch: None,
            env: Vec::new(),
        }),
        ..DepotSession::default()
    };
    way_out(
        &Start {
            config: &resolved.config,
            levels: levels(&resolved),
            lock,
            paths: &Paths::new(Env::from_pairs([
                ("HOME", home.path().display().to_string()),
                ("PATH", "/nonexistent".to_owned()),
            ])),
        },
        &session,
    )
}

/// The agent on this computer comes first, at the place that sets its source,
/// and the lower level is named beside it.
///
/// Mutation proof: write `config.toml` for every origin.
#[test]
fn the_agent_on_this_computer_is_chosen_where_its_source_is_set() {
    let own = "agents.claude.source";
    let none = SourceLock::none();
    let level = (BACKEND, VM_BACKEND);
    let way = way_of_agent(true, &[level, (own, "depot")], &[], Vec::new(), &none).unwrap();
    assert_eq!(way.fix, Some(command("humanitl agents source claude host")));
    assert!(
        way.sentence
            .contains("from this computer instead, for all projects"),
        "{}",
        way.sentence
    );
    assert!(
        way.sentence.contains("To start at the lower level"),
        "{}",
        way.sentence
    );

    let way = way_of_agent(true, &[level], &[(own, "depot")], Vec::new(), &none).unwrap();
    let project = command(&format!("humanitl settings --project '{FOLDER}'"));
    assert_eq!(way.fix, Some(project));

    // Not on this computer: only the lower level is left.
    let way = way_of_agent(false, &[level, (own, "depot")], &[], Vec::new(), &none).unwrap();
    assert!(
        way.sentence.starts_with("To start at the lower level"),
        "{}",
        way.sentence
    );
    assert_eq!(
        way.fix,
        Some(FixAction::ChangeSetting {
            key: BACKEND.to_owned(),
            value: AUTO_BACKEND.to_owned()
        })
    );
    // At another level nothing is in the way.
    assert_eq!(
        way_of_agent(true, &[(own, "depot")], &[], Vec::new(), &none),
        None
    );
}

/// A company lock on the source leaves the lower level; one on the level too
/// leaves nothing, and the sentence says so.
///
/// Mutation proof: take the sentence of the first branch for both.
#[test]
fn locks_on_source_and_level_leave_no_start() {
    let lock = SourceLock::none()
        .lock(LockScope::All, AgentSource::Depot, COMPANY)
        .unwrap();
    let level = (BACKEND, VM_BACKEND);
    let way = way_of_agent(true, &[level], &[], Vec::new(), &lock).unwrap();
    assert!(
        way.sentence.contains("fixes the source"),
        "{}",
        way.sentence
    );
    assert!(way.fix.is_some());

    let way = way_of_agent(true, &[level], &[], vec![(FLOOR, "kernel")], &lock).unwrap();
    assert_eq!(way.fix, None);
    assert!(
        way.sentence
            .ends_with("No session can start under these company settings"),
        "{}",
        way.sentence
    );
    assert!(
        !way.sentence.contains(PLATFORM_BACKEND_NAME),
        "{}",
        way.sentence
    );
}
