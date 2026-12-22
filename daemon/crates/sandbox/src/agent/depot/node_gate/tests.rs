//! An installed version against the Node.js of a session (GitHub #307), with
//! a stand-in `node` whose version is told. No program runs.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;

use humanitl_core::FixAction;
use humanitl_core::diagnostics::codes::{AGENT_006, AGENT_024};

use super::*;
use crate::agent::depot::recipe::{CODEX_VENDOR, DepotRecipe, VendorInstaller, known_agents};
use crate::agent::depot::store::tests::{filled_version, installed_version};
use crate::agent::{Mount, SandboxView};

/// Every built-in agent that comes as an npm package.
fn packaged() -> Vec<&'static KnownAgent> {
    known_agents()
        .iter()
        .filter(|agent| package_json_path(agent).is_some())
        .collect()
}

/// A computer whose `/usr/bin/node` is of the version `version`, or names
/// none (`Some("")`), or is not there. The version is told, no program
/// starts ([`node::tell_version`]).
fn computer(base: &Path, version: Option<&str>) -> HostSearch {
    let base = base.canonicalize().unwrap();
    let bin = base.join("usr/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let program = bin.join("node");
    node::tell_version(&program, version);
    if version.is_some() {
        std::fs::write(&program, "a stand-in").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    } else {
        let _ = std::fs::remove_file(&program);
    }
    HostSearch::new(
        SandboxView::new(vec![Mount::new(base.join("usr"), "/usr")], Vec::new()),
        "/usr/local/bin:/usr/bin",
    )
}

/// Writes the `package.json` of `version` with `engines`, with the
/// permissions the takeover gives (the depot refuses group-writable ones).
fn package(agent: &KnownAgent, depot: &Depot, version: &str, engines: &str) {
    let top = depot.program_dir().join(version);
    let file = top.join(package_json_path(agent).unwrap());
    let dir = file.parent().unwrap();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        &file,
        format!(r#"{{"name":"x","version":"{version}"{engines}}}"#),
    )
    .unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    for dir in dir.ancestors().take_while(|dir| *dir != top) {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}

const ASKS: &str = r#","engines":{"node":">=22.19.0"}"#;

/// GitHub #307 for a version that is installed: too old and missing are
/// said, new enough, unknown and a package that names nothing are not.
/// Every npm-shipped agent gets the same answer.
///
/// Mutation proof: `SessionNode::Found` without the comparison turns the
/// second half red, a `finding` that leaves `Missing` out the first.
#[test]
fn an_installed_version_is_held_to_its_own_package() {
    let agents = packaged();
    assert!(!agents.is_empty(), "an agent comes as an npm package");
    for agent in agents {
        let base = tempfile::tempdir().unwrap();
        let depot = filled_version(base.path(), agent.id, agent.program, "1.11.0");
        package(agent, &depot, "1.11.0", ASKS);
        let check = |answer: Option<&str>| {
            installed_finding(agent, &depot, "1.11.0", &computer(base.path(), answer))
        };

        let old = check(Some("v20.19.2")).unwrap();
        assert_eq!(old.code, AGENT_024);
        assert_eq!(old.severity, Severity::Blocking);
        for part in [
            &format!("{} 1.11.0 needs Node.js 22.19 or newer", agent.display_name),
            "this computer has 20.19.2 (",
            "no session starts with it",
            "then start the session again. Or run `humanitl agents update ",
            "it looks for an older release that runs with this Node.js.",
        ] {
            assert!(old.why.contains(part), "{part} in {}", old.why);
        }
        assert!(matches!(old.fix, Some(FixAction::OpenUrl(_))));

        let none = check(None).unwrap();
        assert_eq!(none.code, AGENT_006);
        assert!(
            none.why.contains("it looks in /usr/local/bin:/usr/bin"),
            "{}",
            none.why
        );
        assert!(!none.why.contains("Or run"), "{}", none.why);

        assert_eq!(check(Some("v22.19.0")), None);
        assert_eq!(check(Some("v25.0.0")), None);
        assert_eq!(check(Some("")), None, "it names no version");

        for engines in [
            "",
            r#","engines":{}"#,
            r#","engines":{"node":"a recent one"}"#,
            r#","engines":["node >= 22"]"#,
        ] {
            package(agent, &depot, "1.11.0", engines);
            assert_eq!(check(Some("v18.0.0")), None, "{engines}");
            assert_eq!(check(None), None, "{engines}");
        }
    }
}

/// A preview and a start of an installed agent say it in place of a session
/// that would crash, and the start leaves no work directory behind. Without
/// the session's search nothing is claimed.
///
/// Mutation proof: without the look in `plan_session` both plans succeed and
/// this turns red.
#[test]
fn a_start_on_a_node_that_is_too_old_is_refused() {
    use humanitl_config::agents::{AgentSource, SourceLock};
    use humanitl_config::{Config, Env, Paths};

    let agent = packaged().remove(0);
    let base = tempfile::tempdir().unwrap();
    let paths = Paths::new(Env::from_pairs([
        ("HOME", base.path().join("home").to_str().unwrap()),
        ("XDG_DATA_HOME", base.path().join("data").to_str().unwrap()),
        ("XDG_RUNTIME_DIR", base.path().join("run").to_str().unwrap()),
    ]));
    let depot = filled_version(&paths.data_dir(), agent.id, agent.program, "1.11.0");
    package(agent, &depot, "1.11.0", ASKS);
    let mut config = Config::default();
    config.agents.source = AgentSource::Depot;
    let command = [std::ffi::OsString::from(agent.program)];
    let plan = |purpose, programs: Option<&HostSearch>| {
        crate::agent::depot::plan_session(&crate::agent::depot::DepotInput {
            config: &config,
            lock: &SourceLock::none(),
            paths: &paths,
            session: humanitl_core::ids::SessionId::nil(),
            adapter: agent.id,
            command: &command,
            from_caller: false,
            purpose,
            programs,
            keys: None,
        })
    };
    let old = computer(base.path(), Some("v20.19.2"));
    for purpose in [
        crate::agent::depot::Purpose::Preview,
        crate::agent::depot::Purpose::Start,
    ] {
        let found = plan(purpose, Some(&old)).unwrap_err();
        assert_eq!(found.code, AGENT_024, "{}", found.why);
    }
    assert!(!base.path().join("run").exists(), "no work directory");
    let preview = crate::agent::depot::Purpose::Preview;
    plan(preview, None).unwrap();
    plan(preview, Some(&computer(base.path(), Some("v22.19.0")))).unwrap();
}

/// Where the installation still holds a version that runs, the way back to
/// it is the next step; one that does not run is not offered.
///
/// Mutation proof: `kept_that_runs` without the range offers 1.10.0 and this
/// turns red.
#[test]
fn a_kept_version_that_runs_is_the_way_back() {
    let agent = packaged().remove(0);
    let base = tempfile::tempdir().unwrap();
    let depot = filled_version(base.path(), agent.id, agent.program, "1.9.0");
    package(agent, &depot, "1.9.0", r#","engines":{"node":">=20"}"#);
    for version in ["1.10.0", "1.11.0"] {
        installed_version(base.path(), &depot, agent.program, version);
        package(agent, &depot, version, ASKS);
    }
    let search = computer(base.path(), Some("v20.19.2"));
    let found = installed_finding(agent, &depot, "1.11.0", &search).unwrap();
    assert!(found.why.contains("take version 1.9.0"), "{}", found.why);
    assert_eq!(
        found.fix,
        Some(FixAction::CopyCommand(format!(
            "humanitl agents update {} --version 1.9.0",
            agent.id
        )))
    );
}

/// The second agent that can come from npm is read by the same rule: the
/// path follows from the recipe, not from a name.
#[test]
fn the_path_of_the_package_follows_from_the_recipe() {
    let VendorInstaller {
        source: VendorSource::Npm { package, .. },
        ..
    } = CODEX_VENDOR
    else {
        panic!("the vendor's installer is npm");
    };
    let agent = known_agents()
        .iter()
        .find(|agent| {
            agent
                .recipe
                .and_then(|recipe: DepotRecipe| recipe.vendor)
                .is_some_and(|vendor| vendor == CODEX_VENDOR)
        })
        .unwrap();
    assert_eq!(
        package_json_path(agent).unwrap(),
        Path::new(".npm-global/lib/node_modules")
            .join(package)
            .join("package.json")
    );
}
