//! Tests of the `Onboarding` RPC (GitHub #231): with stand-in programs on a
//! stand-in `PATH`, stand-in backend lists and a depot filled by hand. No
//! vendor program and no vendor script runs here.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use humanitl_config::agents::SourceLock;
use humanitl_config::{LlmConfig, PolicyLocks, RemovedRuntime, SandboxBackendName};
use humanitl_core::rule::Rule;
use humanitl_sandbox::agent::depot::KnownAgent;
use humanitl_sandbox::agent::depot::seal::CredentialKeys;
use humanitl_sandbox::{
    AgentContext, AgentDescriptor, PLATFORM_BACKEND_NAME, REMOVED_BACKEND, SandboxFile, VM_BACKEND,
};

use super::*;

/// Paths in `dir`, with `bin` under it as the whole `PATH`.
fn paths(dir: &Path) -> Paths {
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    Paths::new(humanitl_config::Env::from_pairs([
        ("HOME", dir.display().to_string()),
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        ("XDG_DATA_HOME", dir.join("data").display().to_string()),
        ("XDG_RUNTIME_DIR", dir.join("run").display().to_string()),
        ("PATH", dir.join("bin").display().to_string()),
    ]))
}

/// Keys without any keyring: the person's keyring is never asked.
fn no_keyring() -> CredentialKeys {
    CredentialKeys::new(
        humanitl_config::secret::KeyStore::for_paths(&Paths::new(
            humanitl_config::Env::from_pairs([("XDG_DATA_HOME", "/nonexistent-onboarding-231")]),
        ))
        .with_secret_tool(None),
    )
}

fn backend(
    name: &str,
    level: v1::IsolationLevel,
    available: bool,
    findings: &[&str],
) -> v1::SandboxBackend {
    v1::SandboxBackend {
        name: name.to_owned(),
        isolation_level: level as i32,
        available,
        selected: false,
        diagnostics: findings
            .iter()
            .map(|code| v1::Diagnostic {
                code: (*code).to_owned(),
                why: format!("stand-in finding {code}"),
                ..v1::Diagnostic::default()
            })
            .collect(),
    }
}

/// Linux on x86-64 with `sandbox.backend = auto`: the backend of the
/// system is selected and the namespaces start; the kernel level is offered,
/// and starts only with a usable `/dev/kvm`.
fn linux(kvm: bool, minimum: v1::IsolationLevel) -> v1::SandboxBackendList {
    let below = |level: v1::IsolationLevel| (level as i32) < (minimum as i32);
    let namespaces = v1::IsolationLevel::Namespaces;
    let floor: &[&str] = if below(namespaces) {
        &["SANDBOX_035"]
    } else {
        &[]
    };
    let mut system = backend(PLATFORM_BACKEND_NAME, namespaces, !below(namespaces), floor);
    system.selected = true;
    v1::SandboxBackendList {
        backends: vec![
            system,
            backend("container", namespaces, !below(namespaces), floor),
            if kvm {
                backend(VM_BACKEND, v1::IsolationLevel::Kernel, true, &[])
            } else {
                backend(
                    VM_BACKEND,
                    v1::IsolationLevel::Kernel,
                    false,
                    &["SANDBOX_045"],
                )
            },
        ],
        min_isolation: minimum as i32,
        auto_backend: PLATFORM_BACKEND_NAME.to_owned(),
    }
}

/// [`linux`] with `sandbox.backend` on the VM backend of the kernel level.
fn linux_on_the_vm() -> v1::SandboxBackendList {
    let mut list = linux(true, v1::IsolationLevel::Policy);
    list.backends[0].selected = false;
    list.backends[2].selected = true;
    list
}

/// A copy of a native program of this system, executable, as `path`: a
/// start takes it, unlike a script.
fn native(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::copy("/bin/true", path)
        .or_else(|_| std::fs::copy("/usr/bin/true", path))
        .unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn config_with(paths: &Paths, text: &str) -> Resolved {
    let file = paths.config_path();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    crate::agents::resolved(paths).unwrap()
}

struct Fixture {
    registry: AdapterRegistry,
    paths: Paths,
    resolved: Resolved,
    backends: v1::SandboxBackendList,
    agents: v1::AgentsStatus,
    locks: PolicyLocks,
    source_lock: SourceLock,
    no_isolated_installs: bool,
}

impl Fixture {
    fn new(paths: Paths, backends: v1::SandboxBackendList) -> Self {
        let resolved = crate::agents::resolved(&paths).unwrap();
        Self::with(paths, resolved, backends)
    }

    fn with(paths: Paths, resolved: Resolved, backends: v1::SandboxBackendList) -> Self {
        let agents = crate::agents::status(
            &paths,
            &resolved.config,
            &SourceLock::none(),
            None,
            &no_keyring(),
        );
        Self {
            registry: AdapterRegistry::builtin(),
            paths,
            resolved,
            backends,
            agents,
            locks: PolicyLocks::none(),
            source_lock: SourceLock::none(),
            no_isolated_installs: false,
        }
    }

    fn context(&self) -> Context<'_> {
        Context {
            registry: &self.registry,
            paths: &self.paths,
            resolved: &self.resolved,
            backends: &self.backends,
            agents: &self.agents,
            locks: &self.locks,
            source_lock: &self.source_lock,
            no_isolated_installs: self.no_isolated_installs,
        }
    }

    fn status(&self) -> v1::OnboardingStatus {
        answer(
            &self.context(),
            Some(v1::onboarding_request::Op::Status(
                v1::onboarding_request::Status::default(),
            )),
        )
        .unwrap()
    }

    fn finish(&self, level: v1::IsolationLevel) -> Result<v1::OnboardingStatus, Diagnostic> {
        self.finish_with(level, false)
    }

    fn finish_with(
        &self,
        level: v1::IsolationLevel,
        level_chosen: bool,
    ) -> Result<v1::OnboardingStatus, Diagnostic> {
        answer(
            &self.context(),
            Some(v1::onboarding_request::Op::Finish(
                v1::onboarding_request::Finish {
                    level: level as i32,
                    level_chosen,
                },
            )),
        )
    }
}

fn entry<'a>(status: &'a v1::OnboardingStatus, agent: &str) -> &'a v1::OnboardingAgent {
    status
        .agents
        .iter()
        .find(|entry| entry.agent == agent)
        .unwrap()
}

/// Fills the depot of `agent` with one installed version, as an install
/// leaves it.
fn fill_depot(paths: &Paths, agent: &str) {
    let depot = paths.agents_dir().join(agent);
    let version = depot.join("program/2.1.0");
    for dir in [
        paths.agents_dir(),
        depot.clone(),
        depot.join("program"),
        version.clone(),
        depot.join("credentials"),
    ] {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(
        version.join("manifest.json"),
        r#"{"version":"2.1.0","signature":"verified"}"#,
    )
    .unwrap();
    std::fs::set_permissions(
        version.join("manifest.json"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    std::os::unix::fs::symlink("program/2.1.0", depot.join("current")).unwrap();
}

/// Acceptance criterion: on a machine without any agent every agent is
/// `none`, `recommended` is the strongest level an agent starts on, `finished`
/// is empty, and every agent carries its adapter's sentence.
#[test]
fn a_machine_without_agents_shows_none_and_the_strongest_startable_level() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(paths(dir.path()), linux(true, v1::IsolationLevel::Policy));
    let status = fixture.status();
    let ids: Vec<&str> = status.agents.iter().map(|a| a.agent.as_str()).collect();
    assert_eq!(ids, AdapterRegistry::builtin().ids());
    for agent in &status.agents {
        assert_eq!(
            agent.presence,
            v1::OnboardingPresence::None as i32,
            "{agent:?}"
        );
        assert!(!agent.about.is_empty(), "{agent:?}");
        assert!(!agent.signed_in);
        assert!(agent.maintenance.is_none());
    }
    assert_eq!(status.recommended, v1::IsolationLevel::Namespaces as i32);
    assert!(status.finished.is_none());
    assert_eq!(status.backends.as_ref(), Some(&fixture.backends));
    let registry = AdapterRegistry::builtin();
    let claude = entry(&status, "claude");
    assert_eq!(
        claude.about,
        registry.get("claude").unwrap().descriptor().about
    );
    assert_eq!(claude.login_flow, v1::AgentLoginFlow::PastedCode as i32);
}

/// Acceptance criterion: an agent on the host `PATH` is `host`, found by
/// the search of a start: a script of the name, a file that is not
/// executable and a program in a folder others can write to are not.
#[test]
fn an_agent_on_the_host_path_is_host() {
    let dir = tempfile::tempdir().unwrap();
    let first = paths(dir.path());
    native(&dir.path().join("bin/codex"));
    crate::test_support::write_executable(&dir.path().join("bin/pi"), "#!/bin/sh\nexit 0\n");
    std::fs::write(dir.path().join("bin/claude"), "not a program").unwrap();
    let status = Fixture::new(first, linux(false, v1::IsolationLevel::Policy)).status();
    assert_eq!(
        entry(&status, "codex").presence,
        v1::OnboardingPresence::Host as i32
    );
    for agent in ["pi", "claude"] {
        assert_eq!(
            entry(&status, agent).presence,
            v1::OnboardingPresence::None as i32,
            "{agent}"
        );
    }
    // The same program in a folder every user can write to is passed over.
    std::fs::set_permissions(
        dir.path().join("bin"),
        std::fs::Permissions::from_mode(0o777),
    )
    .unwrap();
    let status = Fixture::new(paths(dir.path()), linux(false, v1::IsolationLevel::Policy)).status();
    assert_eq!(
        entry(&status, "codex").presence,
        v1::OnboardingPresence::None as i32
    );
}

/// The configured `agent.command` of an agent is the program a start runs,
/// so it is the one searched for that agent, and only for it.
#[test]
fn the_configured_command_of_an_agent_is_searched() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let own = dir.path().join("tools/my-pi");
    native(&own);
    let text = format!(
        "[agent]\nadapter = \"pi\"\ncommand = [\"{}\", \"--quiet\"]\n",
        own.display()
    );
    let config = config_with(&paths, &text);
    let status = Fixture::with(paths, config, linux(false, v1::IsolationLevel::Policy)).status();
    assert_eq!(
        entry(&status, "pi").presence,
        v1::OnboardingPresence::Host as i32
    );
    assert_eq!(
        entry(&status, "codex").presence,
        v1::OnboardingPresence::None as i32
    );
}

/// Acceptance criterion: an agent with a depot version is `depot`, also when
/// the host has it too.
#[test]
fn an_agent_with_a_depot_version_is_depot() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill_depot(&paths, "pi");
    crate::test_support::write_executable(&dir.path().join("bin/pi"), "#!/bin/sh\nexit 0\n");
    let status = Fixture::new(paths, linux(false, v1::IsolationLevel::Policy)).status();
    assert_eq!(
        entry(&status, "pi").presence,
        v1::OnboardingPresence::Depot as i32
    );
    assert_eq!(
        entry(&status, "codex").presence,
        v1::OnboardingPresence::None as i32
    );
}

/// GitHub #307: an installed copy whose Node.js is too old or missing says
/// so in the first run; any other finding of its status stays there, and an
/// agent that is not installed says nothing.
///
/// Mutation proof: `cannot_start: None`, or the finding without the look at
/// its code, turns this red.
#[test]
fn an_installed_copy_that_does_not_start_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill_depot(&paths, "pi");
    let mut fixture = Fixture::new(paths, linux(false, v1::IsolationLevel::Policy));
    let mut said = |agent: &str, codes: &[&str]| {
        let entry = fixture
            .agents
            .agents
            .iter_mut()
            .find(|entry| entry.agent == agent)
            .unwrap();
        entry.diagnostics = codes
            .iter()
            .map(|code| v1::Diagnostic {
                code: (*code).to_owned(),
                ..v1::Diagnostic::default()
            })
            .collect();
        let status = status(&fixture.context(), None);
        super::tests::entry(&status, agent)
            .cannot_start
            .clone()
            .map(|found| found.code)
    };
    assert_eq!(said("pi", &[]), None);
    assert_eq!(said("pi", &["AGENT_009"]), None);
    for code in ["AGENT_024", "AGENT_006"] {
        assert_eq!(said("pi", &["AGENT_009", code]).as_deref(), Some(code));
    }
    assert_eq!(said("codex", &["AGENT_024"]), None, "not installed");
}

/// GitHub #321: "Own kernel" is recommended only when an agent that is here
/// starts there. The service says it per agent and source: the program on
/// this computer starts on every level that starts here, the isolated
/// installation on every one but the own kernel, with the reason.
///
/// Mutation proof: pass `true` for `own_kernel` in [`status_with`], and the
/// recommendation of a computer without an agent turns red; drop the obstacle
/// in [`agent_starts`], and the levels of the isolated installation do.
#[test]
fn own_kernel_is_recommended_only_where_an_agent_starts() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let kernel = v1::IsolationLevel::Kernel as i32;
    let namespaces = v1::IsolationLevel::Namespaces as i32;
    let status = |paths: &Paths, text: &str| {
        let config = config_with(paths, text);
        Fixture::with(
            paths.clone(),
            config,
            linux(true, v1::IsolationLevel::Policy),
        )
        .status()
    };

    fill_depot(&paths, "claude");
    let isolated = status(&paths, "[agents]\nsource = \"depot\"\n");
    assert_eq!(isolated.recommended, namespaces);
    let starts = &entry(&isolated, "claude").starts;
    assert_eq!(
        starts.iter().map(|s| s.source.as_str()).collect::<Vec<_>>(),
        ["host", "depot"]
    );
    assert!(starts[1].present, "{starts:?}");
    assert_eq!(starts[1].levels, [namespaces]);
    let why = starts[1].not_own_kernel.as_ref().unwrap();
    assert_eq!(why.code, "AGENT_015");

    agent_on_the_host(dir.path());
    let here = status(&paths, "");
    assert_eq!(here.recommended, kernel);
    let starts = &entry(&here, "opencode").starts;
    assert!(starts[0].present, "{starts:?}");
    assert_eq!(starts[0].levels, [namespaces, kernel]);
    assert!(starts[0].not_own_kernel.is_none());
}

/// A program of an agent in a folder a start on this computer searches.
fn agent_on_the_host(home: &Path) {
    native(&home.join(".local/bin/opencode"));
}

/// Acceptance criterion: the kernel level is offered, but `/dev/kvm` is not
/// usable: it is never recommended, and namespaces are.
#[test]
fn a_kernel_level_that_cannot_start_is_never_recommended() {
    let none = PolicyLocks::none();
    let without = linux(false, v1::IsolationLevel::Policy);
    assert_eq!(
        recommended(&without, MinIsolation::Policy, &none, true),
        Some(MinIsolation::Namespaces)
    );
    assert_eq!(
        recommended(
            &linux(true, v1::IsolationLevel::Policy),
            MinIsolation::Policy,
            &none,
            true
        ),
        Some(MinIsolation::Kernel)
    );
    // A minimum of "Own kernel" where it cannot start leaves nothing to
    // recommend: never a level below the minimum, never one that does not
    // start.
    assert_eq!(
        recommended(
            &linux(false, v1::IsolationLevel::Kernel),
            MinIsolation::Kernel,
            &none,
            true
        ),
        None
    );
    // A backend still being checked or not admitted is no start either.
    let mut checking = linux(true, v1::IsolationLevel::Policy);
    checking.backends[2] = backend(
        VM_BACKEND,
        v1::IsolationLevel::Kernel,
        false,
        &["DOCTOR_012"],
    );
    assert_eq!(
        recommended(&checking, MinIsolation::Policy, &none, true),
        Some(MinIsolation::Namespaces)
    );
}

/// Acceptance criterion: a minimum of a layer and a locked minimum. Under
/// a minimum of namespaces the backends below it are still startable for
/// the flow; under a company lock only the locked value is recommended.
#[test]
fn the_recommendation_respects_every_minimum_and_a_lock() {
    let list = linux(true, v1::IsolationLevel::Namespaces);
    assert_eq!(
        recommended(&list, MinIsolation::Namespaces, &PolicyLocks::none(), true),
        Some(MinIsolation::Kernel)
    );
    let locked =
        PolicyLocks::none().with(MIN_ISOLATION_KEY, "namespaces", "/etc/humanitl/policy.toml");
    assert_eq!(
        recommended(&list, MinIsolation::Namespaces, &locked, true),
        Some(MinIsolation::Namespaces)
    );
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let config = config_with(&paths, "[sandbox]\nmin_isolation = \"namespaces\"\n");
    let mut fixture = Fixture::with(paths, config, list);
    fixture.locks =
        PolicyLocks::none().with(MIN_ISOLATION_KEY, "namespaces", "/etc/humanitl/policy.toml");
    assert_eq!(
        fixture.status().recommended,
        v1::IsolationLevel::Namespaces as i32
    );
    // Raising the locked minimum is refused, and nothing is written.
    let before = std::fs::read(fixture.paths.config_path()).unwrap();
    let refused = fixture.finish(v1::IsolationLevel::Kernel).unwrap_err();
    assert_eq!(refused.code.as_str(), "AGENT_010", "{refused:?}");
    assert_eq!(std::fs::read(fixture.paths.config_path()).unwrap(), before);
    assert!(record(&fixture.paths).is_none());
}

/// Acceptance criterion: `finish` with a weaker level than the effective
/// minimum writes nothing to `config.toml`, and the record names the
/// level that applies.
///
/// Mutation proof: without the early return for a level below the level
/// of today in [`plan`] (`if false` for `if level < today`), the record
/// names the weaker level and this fails.
#[test]
fn finish_with_a_weaker_level_writes_nothing_to_the_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let text = "# mine\n[sandbox]\nmin_isolation = \"kernel\"  # keep\n";
    let config = config_with(&paths, text);
    let fixture = Fixture::with(paths, config, linux(true, v1::IsolationLevel::Kernel));
    let status = fixture.finish(v1::IsolationLevel::Namespaces).unwrap();
    assert_eq!(
        std::fs::read_to_string(fixture.paths.config_path()).unwrap(),
        text
    );
    let finished = status.finished.unwrap();
    assert_eq!(finished.level, v1::IsolationLevel::Kernel as i32);
    assert!(
        finished.at.parse::<jiff::Timestamp>().is_ok(),
        "{}",
        finished.at
    );
    // The record lies in the data directory, never beside `config.toml`.
    assert!(fixture.paths.onboarding_path().exists());
    assert!(
        !fixture
            .paths
            .config_path()
            .with_file_name("onboarding.toml")
            .exists()
    );
    // The kernel policy does not exist on Linux: refused, and the record of
    // the run before stays as it was.
    let refused = fixture.finish(v1::IsolationLevel::Policy).unwrap_err();
    assert_eq!(refused.code.as_str(), "SANDBOX_056");
    assert_eq!(
        std::fs::read_to_string(fixture.paths.config_path()).unwrap(),
        text
    );
}

/// The level equal to the minimum: nothing written, the flow counts as run.
#[test]
fn finish_with_the_present_minimum_writes_nothing_either() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let text = "[sandbox]\nmin_isolation = \"namespaces\"\n";
    let config = config_with(&paths, text);
    let fixture = Fixture::with(paths, config, linux(true, v1::IsolationLevel::Namespaces));
    let status = fixture.finish(v1::IsolationLevel::Namespaces).unwrap();
    assert_eq!(
        std::fs::read_to_string(fixture.paths.config_path()).unwrap(),
        text
    );
    assert_eq!(
        status.finished.unwrap().level,
        v1::IsolationLevel::Namespaces as i32
    );
}

/// Acceptance criterion: `finish` with a stronger level raises
/// `sandbox.min_isolation` in the user's `config.toml`, and a level the
/// selected backend does not have sets `sandbox.backend` to one that has it,
/// since `auto` never picks it and the raised minimum alone would stop
/// every start (`SANDBOX_035`). The rest of the file stays.
///
/// The VM backend is a valid value of `sandbox.backend` only on Linux on
/// x86-64; the write goes through the same check as `SetConfig`.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn finish_with_a_stronger_level_raises_the_minimum_and_sets_its_backend() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    agent_on_the_host(dir.path());
    let config = config_with(&paths, "# mine\n[hold]\nask_mode = \"ui\"\n");
    let fixture = Fixture::with(paths, config, linux(true, v1::IsolationLevel::Policy));
    // The VM backend is not selected; the kernel level is recommended
    // because `finish` selects it.
    assert_eq!(
        fixture.status().recommended,
        v1::IsolationLevel::Kernel as i32
    );
    fixture.finish(v1::IsolationLevel::Kernel).unwrap();
    let written = std::fs::read_to_string(fixture.paths.config_path()).unwrap();
    assert!(
        written.starts_with("# mine\n[hold]\nask_mode = \"ui\"\n"),
        "{written}"
    );
    let reread = crate::agents::configured(&fixture.paths).unwrap();
    assert_eq!(reread.sandbox.min_isolation, MinIsolation::Kernel);
    assert!(
        written.contains(&format!("backend = \"{VM_BACKEND}\"")),
        "{written}"
    );
    assert_eq!(record(&fixture.paths).unwrap().level, MinIsolation::Kernel);
}

/// A stronger level the selected backend has: only the minimum is written,
/// the backend stays `auto`.
#[test]
fn finish_keeps_the_selected_backend_when_it_has_the_level() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let config = config_with(&paths, "[hold]\nask_mode = \"ui\"\n");
    let fixture = Fixture::with(paths, config, linux(true, v1::IsolationLevel::Policy));
    fixture.finish(v1::IsolationLevel::Namespaces).unwrap();
    let written = std::fs::read_to_string(fixture.paths.config_path()).unwrap();
    assert!(
        written.contains("min_isolation = \"namespaces\""),
        "{written}"
    );
    assert!(!written.contains("backend"), "{written}");
}

/// Never weaker, also for the backend: with the VM backend selected, a
/// `finish` with namespaces writes no backend and no minimum, and the
/// record names the level a start keeps.
///
/// Mutation proof: with `level < minimum` instead of `level < today` in
/// [`plan`], the backend of the system is written back and this fails.
#[test]
fn finish_never_moves_the_backend_to_a_weaker_level() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let text = "# the backend of the kernel level is chosen elsewhere\n";
    agent_on_the_host(dir.path());
    let config = config_with(&paths, text);
    let fixture = Fixture::with(paths, config, linux_on_the_vm());
    assert_eq!(
        fixture.status().recommended,
        v1::IsolationLevel::Kernel as i32
    );
    let status = fixture.finish(v1::IsolationLevel::Namespaces).unwrap();
    assert_eq!(
        std::fs::read_to_string(fixture.paths.config_path()).unwrap(),
        text
    );
    assert_eq!(
        status.finished.unwrap().level,
        v1::IsolationLevel::Kernel as i32
    );
}

/// A company lock of `sandbox.backend`: only the level of the locked
/// backend starts after `finish`, so it is the one recommended, and a
/// stronger one is refused without a write.
#[test]
fn a_locked_backend_keeps_its_level() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let text = "[hold]\nask_mode = \"ui\"\n";
    let config = config_with(&paths, text);
    let mut fixture = Fixture::with(paths, config, linux(true, v1::IsolationLevel::Policy));
    fixture.locks = PolicyLocks::none().with(BACKEND_KEY, "auto", "/etc/humanitl/policy.toml");
    assert_eq!(
        fixture.status().recommended,
        v1::IsolationLevel::Namespaces as i32
    );
    let refused = fixture.finish(v1::IsolationLevel::Kernel).unwrap_err();
    assert_eq!(refused.code.as_str(), "AGENT_010", "{refused:?}");
    assert_eq!(
        std::fs::read_to_string(fixture.paths.config_path()).unwrap(),
        text
    );
    assert!(record(&fixture.paths).is_none());
}

/// Acceptance criterion: `finish` with a level that cannot start here
/// refuses with a diagnostic and writes nothing, neither the setting nor
/// the record.
#[test]
fn finish_with_a_level_that_cannot_start_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let text = "[hold]\nask_mode = \"ui\"\n";
    let config = config_with(&paths, text);
    let fixture = Fixture::with(paths, config, linux(false, v1::IsolationLevel::Policy));
    let refused = fixture.finish(v1::IsolationLevel::Kernel).unwrap_err();
    assert_eq!(refused.code.as_str(), "SANDBOX_056");
    assert!(refused.why.contains("Own kernel"), "{}", refused.why);
    assert!(
        refused.why.contains("stand-in finding SANDBOX_045"),
        "{}",
        refused.why
    );
    assert!(refused.fix.is_some());
    assert_eq!(
        std::fs::read_to_string(fixture.paths.config_path()).unwrap(),
        text
    );
    assert!(record(&fixture.paths).is_none());
    let unnamed = fixture.finish(v1::IsolationLevel::Unspecified).unwrap_err();
    assert_eq!(unnamed.code.as_str(), "CONFIG_003");
}

/// Acceptance criterion: `reset` forgets `finished` and leaves
/// `config.toml` byte for byte as it was, after a `finish` that raised the
/// minimum there.
#[test]
fn reset_forgets_the_run_and_changes_no_setting() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let config = config_with(&paths, "[hold]\nask_mode = \"ui\"\n");
    let fixture = Fixture::with(paths, config, linux(true, v1::IsolationLevel::Policy));
    fixture.finish(v1::IsolationLevel::Namespaces).unwrap();
    let before = std::fs::read(fixture.paths.config_path()).unwrap();
    let status = answer(
        &fixture.context(),
        Some(v1::onboarding_request::Op::Reset(
            v1::onboarding_request::Reset {},
        )),
    )
    .unwrap();
    assert!(status.finished.is_none());
    assert!(!fixture.paths.onboarding_path().exists());
    assert_eq!(std::fs::read(fixture.paths.config_path()).unwrap(), before);
    // A second reset finds nothing to remove and is fine.
    reset(&fixture.paths).unwrap();
}

/// The cases of `isolation_unavailable`: macOS for every agent with a
/// recipe, "Own kernel" when measured at that level, and nothing otherwise.
/// The reason comes with `AGENT_023`, and the fix is the install command of
/// the adapter.
#[test]
fn the_isolation_obstacle_follows_system_and_level() {
    let dir = tempfile::tempdir().unwrap();
    agent_on_the_host(dir.path());
    let mut fixture = Fixture::new(paths(dir.path()), linux(true, v1::IsolationLevel::Policy));
    // Recommended is the kernel level, so without a level asked for the
    // agents are measured against it.
    for agent in &fixture.status().agents {
        assert_eq!(
            agent.isolation_unavailable_reason,
            v1::OnboardingIsolationUnavailable::OwnKernel as i32,
            "{agent:?}"
        );
        let finding = agent.isolation_unavailable.as_ref().unwrap();
        assert_eq!(finding.code, "AGENT_023");
        assert!(finding.fix.is_some());
    }
    let at_namespaces = answer(
        &fixture.context(),
        Some(v1::onboarding_request::Op::Status(
            v1::onboarding_request::Status {
                level: v1::IsolationLevel::Namespaces as i32,
                light: false,
            },
        )),
    )
    .unwrap();
    for agent in &at_namespaces.agents {
        assert!(agent.isolation_unavailable.is_none(), "{agent:?}");
        assert_eq!(agent.isolation_unavailable_reason, 0);
    }
    fixture.no_isolated_installs = true;
    for agent in &fixture.status().agents {
        assert_eq!(
            agent.isolation_unavailable_reason,
            v1::OnboardingIsolationUnavailable::Macos as i32,
            "{agent:?}"
        );
    }
}

/// An adapter without a recipe: its reason is "no recipe", before macOS
/// and the level.
#[test]
fn an_agent_without_a_recipe_cannot_be_installed_in_isolation() {
    let capabilities = AgentCapabilities::of(&NoRecipe);
    let (reason, finding) =
        isolation_unavailable(&NoRecipe, &capabilities, true, Some(MinIsolation::Kernel)).unwrap();
    assert_eq!(reason, v1::OnboardingIsolationUnavailable::NoRecipe);
    assert!(finding.why.contains("No Recipe Agent"), "{}", finding.why);
    assert_eq!(
        finding.fix,
        Some(FixAction::CopyCommand("install-no-recipe".to_owned()))
    );
}

/// A maintenance run of this background service stands at its agent, with
/// its progress line; nothing else is invented.
#[test]
fn a_running_install_stands_at_its_agent() {
    let dir = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(paths(dir.path()), linux(false, v1::IsolationLevel::Policy));
    let run = v1::AgentMaintenance {
        sandbox_id: "0190-standin".to_owned(),
        task: "install".to_owned(),
        state: "running".to_owned(),
        progress: "Downloading 18 of 42 MB".to_owned(),
        ..v1::AgentMaintenance::default()
    };
    let runs = std::collections::BTreeMap::from([("codex".to_owned(), run.clone())]);
    crate::agents::with_maintenance(&mut fixture.agents, &runs);
    let status = fixture.status();
    assert_eq!(entry(&status, "codex").maintenance.as_ref(), Some(&run));
    assert!(entry(&status, "claude").maintenance.is_none());
}

/// A record that cannot be read counts as none.
#[test]
fn an_unreadable_record_counts_as_not_finished() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let file = paths.onboarding_path();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "finished_at = [").unwrap();
    assert!(record(&paths).is_none());
    std::fs::write(&file, "finished_at = \"x\"\nlevel = \"strong\"\n").unwrap();
    assert!(record(&paths).is_none());
}

fn level_name_round_trip(level: MinIsolation) -> Option<MinIsolation> {
    level_of(level_to_proto(level) as i32)
}

#[test]
fn levels_go_to_the_wire_and_back() {
    for level in MinIsolation::ALL {
        assert_eq!(level_name_round_trip(level), Some(level));
    }
    assert_eq!(level_of(0), None);
    assert_eq!(level_of(99), None);
}

const NO_RECIPE: AgentDescriptor = AgentDescriptor {
    known: KnownAgent {
        id: "no-recipe-231",
        display_name: "No Recipe Agent",
        program: "no-recipe-agent",
        host_installs: &[],
        recipe: None,
    },
    install_command: "install-no-recipe",
    docs_url: "https://example.test/no-recipe",
    about: "A stand-in without a recipe.",
    visible_env: &[],
    user_bin_dirs: &[],
    fullscreen_tui: false,
    native_program: true,
    launch_scripts: &[],
    version_probe_env: &[],
    system_config_dirs: &[],
    options: &[],
};

/// An adapter that brings only its description, without a recipe.
struct NoRecipe;

impl AgentAdapter for NoRecipe {
    fn descriptor(&self) -> &'static AgentDescriptor {
        &NO_RECIPE
    }
    fn command(&self, _ctx: &AgentContext) -> Vec<OsString> {
        vec![OsString::from(NO_RECIPE.program())]
    }
    fn env(&self, _ctx: &AgentContext) -> Vec<(String, String)> {
        Vec::new()
    }
    fn files(&self, _ctx: &AgentContext) -> Result<Vec<SandboxFile>, Diagnostic> {
        Ok(Vec::new())
    }
    fn default_rules(&self) -> &'static str {
        ""
    }
    fn llm_passthrough(&self, _llm: &LlmConfig) -> Vec<Rule> {
        Vec::new()
    }
    fn preflight(&self, _ctx: &AgentContext) -> Vec<Diagnostic> {
        Vec::new()
    }
}

/// The light form takes the kept levels (GitHub #237): a counter in the
/// measurement counts one measurement for the full answer and none for the
/// light answers after it; the first light answer without a kept
/// measurement measures once; a full answer always measures and replaces
/// the kept levels; a failed measurement keeps the levels before it.
///
/// Mutation proof: making `levels` ignore `light` counts 3 after the two
/// light answers and fails; dropping the `kept` store makes the light
/// answer after the first one measure again and fails.
#[test]
fn the_light_form_measures_no_backend_after_a_full_one() {
    let levels = LastLevels::new();
    let counted = std::cell::Cell::new(0_usize);
    let measure = |list: v1::SandboxBackendList| {
        let counted = &counted;
        move || {
            counted.set(counted.get() + 1);
            Ok(list)
        }
    };
    let first = linux(false, v1::IsolationLevel::Policy);
    assert_eq!(levels.levels(false, measure(first.clone())).unwrap(), first);
    assert_eq!(counted.get(), 1);
    for _ in 0..2 {
        let later = linux(true, v1::IsolationLevel::Policy);
        assert_eq!(levels.levels(true, measure(later)).unwrap(), first);
    }
    assert_eq!(counted.get(), 1, "a light status measures none");
    assert_eq!(levels.measurements(), 1);

    let second = linux(true, v1::IsolationLevel::Namespaces);
    assert_eq!(
        levels.levels(false, measure(second.clone())).unwrap(),
        second
    );
    assert_eq!(counted.get(), 2, "a full status measures again");
    let failed = levels.levels(false, || Err(refused("the measurement broke off")));
    assert!(failed.is_err());
    assert_eq!(
        levels.levels(true, measure(first)).unwrap(),
        second,
        "a failed measurement keeps the levels before it"
    );

    let fresh = LastLevels::new();
    let counted_fresh = std::cell::Cell::new(0_usize);
    for _ in 0..2 {
        let list = second.clone();
        let answered = fresh
            .levels(true, || {
                counted_fresh.set(counted_fresh.get() + 1);
                Ok(list)
            })
            .unwrap();
        assert_eq!(answered, second);
    }
    assert_eq!(
        counted_fresh.get(),
        1,
        "without a kept measurement the light form measures once"
    );
}

/// Only `status` with `light` asks for the light form.
#[test]
fn only_a_status_with_light_is_light() {
    let light = v1::onboarding_request::Op::Status(v1::onboarding_request::Status {
        level: 0,
        light: true,
    });
    assert!(asks_light(Some(&light)));
    let full = v1::onboarding_request::Op::Status(v1::onboarding_request::Status::default());
    assert!(!asks_light(Some(&full)));
    let finish = v1::onboarding_request::Op::Finish(v1::onboarding_request::Finish {
        level: v1::IsolationLevel::Policy as i32,
        level_chosen: false,
    });
    assert!(!asks_light(Some(&finish)));
    assert!(!asks_light(None));
}

/// Each agent names every host its version check may contact (GitHub
/// #223): first the host of the address its recipe declares, then each host
/// a redirect may lead to, which are also the hosts of an update; nothing
/// for an agent whose vendor names no version the service can read.
#[test]
fn each_agent_names_every_host_its_check_and_update_may_contact() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(paths(dir.path()), linux(false, v1::IsolationLevel::Policy));
    let status = fixture.status();
    let registry = AdapterRegistry::builtin();
    let claude = entry(&status, "claude");
    assert_eq!(claude.version_check_hosts[0], "downloads.claude.ai");
    let redirects = registry
        .get("claude")
        .unwrap()
        .descriptor()
        .known
        .recipe
        .unwrap()
        .download_hosts();
    assert!(!redirects.is_empty());
    for host in &redirects {
        assert!(
            claude.version_check_hosts.iter().any(|named| named == host),
            "a redirect may lead to {host}, and the question names it"
        );
    }
    assert_eq!(claude.update_hosts, redirects);
    let agy = entry(&status, "agy");
    assert!(
        agy.version_check_hosts.is_empty(),
        "the Antigravity CLI names no version of its own and is never asked"
    );
    for agent in &status.agents {
        let mut seen = std::collections::BTreeSet::new();
        for host in agent.version_check_hosts.iter().chain(&agent.update_hosts) {
            assert!(
                !host.contains('/') && !host.contains(':'),
                "{}: a host, not an address: {host}",
                agent.agent
            );
        }
        for host in &agent.version_check_hosts {
            assert!(seen.insert(host), "{}: {host} twice", agent.agent);
        }
    }
}

/// The question about agent updates (GitHub #223): the default `off`, a
/// value written in `config.toml`, and under a company lock the locked
/// value with the lock. `finish` writes nothing of it.
#[test]
fn the_question_about_agent_updates_says_the_value_and_its_lock() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let fresh = Fixture::new(paths.clone(), linux(false, v1::IsolationLevel::Policy));
    let updates = fresh.status().agent_updates.unwrap();
    assert_eq!(updates.mode, "off");
    assert!(updates.lock.is_none());

    let config = config_with(&paths, "[agents]\nauto_update = \"notify\"\n");
    let mut written = Fixture::with(
        paths.clone(),
        config,
        linux(false, v1::IsolationLevel::Policy),
    );
    assert_eq!(written.status().agent_updates.unwrap().mode, "notify");

    written.locks = PolicyLocks::none().with(AUTO_UPDATE_KEY, "off", "/etc/humanitl/policy.toml");
    let locked = written.status().agent_updates.unwrap();
    assert_eq!(locked.mode, "off", "the locked value, not the written one");
    let lock = locked.lock.unwrap();
    assert_eq!(lock.locked_by, "/etc/humanitl/policy.toml");
    assert!(lock.read_only);
    // The reason speaks the glossary, as the start proposal does (#258).
    assert_eq!(lock.reason, "your company fixes this to off");
}

/// `finish` never writes `agents.auto_update` (GitHub #223): the answer is
/// written only by the person's choice through `SetConfig`.
#[test]
fn finish_leaves_the_agent_updates_alone() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let fixture = Fixture::new(paths.clone(), linux(false, v1::IsolationLevel::Policy));
    let done = fixture.finish(v1::IsolationLevel::Namespaces).unwrap();
    assert_eq!(done.agent_updates.unwrap().mode, "off");
    let written = std::fs::read_to_string(paths.config_path()).unwrap_or_default();
    assert!(!written.contains("auto_update"), "{written}");
}

/// While the configuration still names the removed isolation level (GitHub
/// #297), the flow never replaces it by itself: without a level the person
/// chose, `finish` is `SANDBOX_057` and writes neither a setting nor the
/// record, whatever the level is. The status carries the same finding. A
/// chosen level is written with its backend by name, never as `auto`.
///
/// Mutation proof: without the check of `chosen` in [`plan_finish`] the
/// first `finish` writes a backend nobody chose.
#[test]
fn finish_never_replaces_the_removed_level_without_a_choice() {
    let saved = format!("[sandbox]\nbackend = {REMOVED_BACKEND:?}\n");
    let policy = format!("{saved}min_isolation = \"policy\"\n");
    for text in [&saved, &policy, &String::new()] {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let mut resolved = config_with(&paths, text);
        let mut list = linux(true, v1::IsolationLevel::Policy);
        list.backends[0].selected = text.is_empty();
        if text.is_empty() {
            // Only its runtime is left in the file.
            resolved.removed_runtime = Some(RemovedRuntime {
                origin: Origin::Global,
                own_kernel: true,
            });
        }
        let fixture = Fixture::with(paths, resolved, list);
        assert_eq!(fixture.status().removed_level.unwrap().code, "SANDBOX_057");
        for level in [
            v1::IsolationLevel::Policy,
            v1::IsolationLevel::Namespaces,
            v1::IsolationLevel::Kernel,
        ] {
            let refused = fixture.finish(level).unwrap_err();
            assert_eq!(refused.code.as_str(), "SANDBOX_057", "{text}: {level:?}");
        }
        assert_eq!(
            &std::fs::read_to_string(fixture.paths.config_path()).unwrap(),
            text
        );
        assert!(record(&fixture.paths).is_none());

        if text.is_empty() && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            // The runtime asked for an own kernel, which this system does not
            // offer: no weaker value is written in its place.
            let refused = fixture
                .finish_with(v1::IsolationLevel::Namespaces, true)
                .unwrap_err();
            assert_eq!(refused.code.as_str(), "SANDBOX_057");
            continue;
        }
        fixture
            .finish_with(v1::IsolationLevel::Namespaces, true)
            .unwrap();
        let written = std::fs::read_to_string(fixture.paths.config_path()).unwrap();
        assert!(
            written.contains(&format!("backend = \"{PLATFORM_BACKEND_NAME}\"")),
            "{written}"
        );
        let after = crate::agents::resolved(&fixture.paths).unwrap();
        humanitl_sandbox::refuse_removed_level(&after).unwrap();
        assert_eq!(after.config.sandbox.min_isolation, MinIsolation::Namespaces);
        assert_eq!(
            record(&fixture.paths).unwrap().level,
            MinIsolation::Namespaces
        );
    }
}

/// A chosen level below the minimum takes the minimum, with a backend that
/// has it; nothing is weakened on the way out of the removed level.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn a_choice_after_the_removed_level_keeps_the_minimum() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let text = format!("[sandbox]\nbackend = {REMOVED_BACKEND:?}\nmin_isolation = \"kernel\"\n");
    let resolved = config_with(&paths, &text);
    let mut list = linux(true, v1::IsolationLevel::Kernel);
    list.backends[0].selected = false;
    let fixture = Fixture::with(paths, resolved, list);
    fixture
        .finish_with(v1::IsolationLevel::Namespaces, true)
        .unwrap();
    let after = crate::agents::configured(&fixture.paths).unwrap();
    assert_eq!(
        humanitl_sandbox::backend_name(after.sandbox.backend),
        VM_BACKEND
    );
    assert_eq!(after.sandbox.min_isolation, MinIsolation::Kernel);
}

/// Where `config.toml` cannot end it, because the environment names the
/// removed level or asks for an own kernel, even a chosen level is refused
/// and nothing is written.
#[test]
fn a_choice_the_environment_overrides_is_refused() {
    for own_kernel in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::new(paths(dir.path()), linux(true, v1::IsolationLevel::Policy));
        if own_kernel {
            fixture.resolved.removed_runtime = Some(RemovedRuntime {
                origin: Origin::Env("RUNTIME".to_owned()),
                own_kernel,
            });
        } else {
            fixture.resolved.config.sandbox.backend = SandboxBackendName::Removed;
            fixture
                .resolved
                .origins
                .insert(BACKEND_KEY.to_owned(), Origin::Env("BACKEND".to_owned()));
        }
        let refused = fixture
            .finish_with(v1::IsolationLevel::Namespaces, true)
            .unwrap_err();
        assert_eq!(refused.code.as_str(), "SANDBOX_057", "{own_kernel}");
        assert!(!fixture.paths.config_path().exists(), "{own_kernel}");
        assert!(record(&fixture.paths).is_none(), "{own_kernel}");
    }
}

/// GitHub #320: the first-run flow learns for every agent installed in
/// isolation that it uses the configured model server, and that nothing is
/// stored for it; without a server neither holds.
///
/// Mutation proof: without the field in `agent` every first assert is red.
#[test]
fn an_agent_on_the_model_server_needs_no_sign_in_in_the_flow() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    for id in AdapterRegistry::builtin().ids() {
        fill_depot(&paths, id);
    }
    let bare = Fixture::new(paths.clone(), linux(false, v1::IsolationLevel::Policy)).status();
    assert!(bare.agents.iter().all(|agent| !agent.uses_model_server));
    let resolved = config_with(
        &paths,
        "[llm]\nendpoint = \"http://127.0.0.1:9/v1\"\napi_key_ref = \"secret-service:humanitl/llm\"\n",
    );
    let served = Fixture::with(
        paths.clone(),
        resolved,
        linux(false, v1::IsolationLevel::Policy),
    )
    .status();
    for agent in &served.agents {
        assert_eq!(agent.presence, v1::OnboardingPresence::Depot as i32);
        assert!(agent.uses_model_server, "{agent:?}");
        assert!(!agent.uses_stored_key, "{agent:?}");
        assert!(!agent.signed_in, "{agent:?}");
    }
    let resolved = config_with(
        &paths,
        "[agents.claude]\napi_key_ref = \"secret-service:humanitl/agent-claude\"\n",
    );
    let keyed = Fixture::with(paths, resolved, linux(false, v1::IsolationLevel::Policy)).status();
    for agent in &keyed.agents {
        assert_eq!(agent.uses_stored_key, agent.agent == "claude", "{agent:?}");
        assert!(!agent.uses_model_server, "{agent:?}");
    }
}

/// The recommendation looks at the source a start takes (GitHub #321): a copy
/// on this computer does not count while the settings take the agent from its
/// isolated installation.
///
/// Mutation proof: count a source other than the one a start takes in
/// `default_agent::ready`.
#[test]
fn a_copy_a_start_does_not_take_is_no_reason_for_own_kernel() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill_depot(&paths, "claude");
    native(&dir.path().join(".local/bin/claude"));
    let recommended = |text: &str| {
        let config = config_with(&paths, text);
        Fixture::with(
            paths.clone(),
            config,
            linux(true, v1::IsolationLevel::Policy),
        )
        .status()
        .recommended
    };
    let namespaces = v1::IsolationLevel::Namespaces as i32;
    for fixed in [
        "[agents.claude]\nsource = \"depot\"\n",
        "[agents]\nsource = \"depot\"\n",
    ] {
        assert_eq!(recommended(fixed), namespaces, "{fixed}");
    }
    // Without that setting a start takes the copy on this computer.
    assert_eq!(recommended(""), v1::IsolationLevel::Kernel as i32);
}

/// A script of the agent's name is no agent for a start, so it is none for
/// the recommendation either (GitHub #321): one answer, one search.
///
/// Mutation proof: leave `on_host` out of `agent_facts`.
#[test]
fn a_script_of_the_name_is_no_agent_for_the_recommendation() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    crate::test_support::write_executable(&dir.path().join("bin/codex"), "#!/bin/sh\nexit 0\n");
    let status = Fixture::new(paths, linux(true, v1::IsolationLevel::Policy)).status();
    let codex = entry(&status, "codex");
    assert_eq!(codex.presence, v1::OnboardingPresence::None as i32);
    assert!(!codex.starts[0].present, "{codex:?}");
    assert_eq!(status.recommended, v1::IsolationLevel::Namespaces as i32);
}

/// A person who chooses a lower level than the settings ask for gets no
/// finished setup (GitHub #321): the sentence says that the setting stays and
/// how to change it, and nothing is written.
///
/// Mutation proof: drop the comparison with the planned level in
/// `plan_finish`.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn a_chosen_lower_level_says_that_the_setting_stays() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let text = format!("[sandbox]\nbackend = \"{VM_BACKEND}\"\nmin_isolation = \"kernel\"\n");
    let config = config_with(&paths, &text);
    let mut list = linux(true, v1::IsolationLevel::Kernel);
    list.backends[0].selected = false;
    list.backends[2].selected = true;
    let fixture = Fixture::with(paths, config, list);
    let refused = fixture
        .finish_with(v1::IsolationLevel::Namespaces, true)
        .unwrap_err();
    assert_eq!(refused.code.as_str(), "SANDBOX_056", "{refused:?}");
    for part in [
        "the setup never lowers a setting",
        "no isolation setting was changed",
        "To start at the lower level \"Namespaces",
        "for all projects",
    ] {
        assert!(refused.why.contains(part), "{part}: {}", refused.why);
    }
    assert!(refused.fix.is_some());
    assert_eq!(
        std::fs::read_to_string(fixture.paths.config_path()).unwrap(),
        text
    );
    assert!(record(&fixture.paths).is_none());
}

/// Where nothing can be installed in isolation, no level starts an agent from
/// there (GitHub #321).
#[test]
fn without_isolated_installs_their_source_has_no_levels() {
    let dir = tempfile::tempdir().unwrap();
    let mut fixture = Fixture::new(paths(dir.path()), linux(true, v1::IsolationLevel::Policy));
    fixture.no_isolated_installs = true;
    for agent in fixture.status().agents {
        assert!(!agent.starts[0].levels.is_empty(), "{agent:?}");
        assert!(agent.starts[1].levels.is_empty(), "{agent:?}");
    }
}

/// Acceptance criterion (GitHub #346): before the first run offers or
/// confirms a level, it has started a sandbox of that level once. A start
/// that fails takes the level away and names the reason first, as the own
/// kernel names what it lacks; `finish` then refuses with that reason.
#[test]
fn a_level_whose_sandbox_does_not_start_is_neither_offered_nor_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let config = config_with(&paths, "");
    let mut backends = linux(false, v1::IsolationLevel::Policy);
    let started = std::cell::RefCell::new(Vec::new());
    checked_by_a_start(&mut backends, |name| {
        started.borrow_mut().push(name.to_owned());
        Err(Diagnostic::builder(
            humanitl_core::diagnostics::codes::SANDBOX_012,
            Severity::Blocking,
        )
        .why("Can't mount on symlink destination")
        .build())
    });
    // Only what the list calls startable, never the own kernel.
    assert_eq!(
        started.into_inner(),
        [PLATFORM_BACKEND_NAME.to_owned(), "container".to_owned()]
    );
    let system = &backends.backends[0];
    assert!(!system.available);
    // In plain words, with the sandbox backend's line behind it (GitHub #346).
    assert_eq!(system.diagnostics[0].code, "SANDBOX_060");
    assert!(
        system.diagnostics[0]
            .why
            .contains("SANDBOX_012: Can't mount on symlink destination"),
        "{}",
        system.diagnostics[0].why
    );
    let fixture = Fixture::with(paths, config, backends);
    let status = fixture.status();
    assert_ne!(status.recommended, v1::IsolationLevel::Namespaces as i32);
    let refused = fixture.finish(v1::IsolationLevel::Namespaces).unwrap_err();
    assert_eq!(refused.code.as_str(), "SANDBOX_056");
    assert!(
        refused.why.contains("Can't mount on symlink destination"),
        "{}",
        refused.why
    );
    assert!(record(&fixture.paths).is_none());
}

/// A start that works changes nothing, and a backend below the minimum
/// whose only finding is the minimum (`SANDBOX_035`) is still started: it
/// stays startable for a level the run may confirm.
#[test]
fn a_level_whose_sandbox_starts_stays_as_it_was() {
    let mut backends = linux(true, v1::IsolationLevel::Namespaces);
    let before = backends.clone();
    let started = std::cell::RefCell::new(0_usize);
    checked_by_a_start(&mut backends, |_| {
        *started.borrow_mut() += 1;
        Ok(())
    });
    assert_eq!(backends, before);
    assert_eq!(started.into_inner(), 2);
    let mut below = linux(true, v1::IsolationLevel::Kernel);
    let started = std::cell::RefCell::new(0_usize);
    checked_by_a_start(&mut below, |_| {
        *started.borrow_mut() += 1;
        Ok(())
    });
    assert_eq!(started.into_inner(), 2, "SANDBOX_035 alone is startable");
}

/// A specific cause keeps its own code: the start check passes it on
/// unchanged, so the card names it (GitHub #346).
#[test]
fn a_specific_cause_of_a_failed_start_keeps_its_code() {
    use humanitl_core::diagnostics::codes::{SANDBOX_003, SANDBOX_058};

    for code in [SANDBOX_003, SANDBOX_058] {
        let found = Diagnostic::builder(code, Severity::Blocking)
            .why("user namespaces are off")
            .fix(FixAction::CopyCommand("load the profile".to_owned()))
            .build();
        let mut backends = linux(false, v1::IsolationLevel::Policy);
        checked_by_a_start(&mut backends, |_| Err(found.clone()));
        let shown = &backends.backends[0];
        assert!(!shown.available);
        assert_eq!(
            shown.diagnostics[0],
            crate::convert::diagnostic_to_proto(&found)
        );
    }
}
