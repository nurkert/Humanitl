//! An agent from an npm package on a Node.js that is too old, as a person
//! sees it who has installed it already (GitHub #307). The install itself and
//! a session are in `depot_maintenance.rs`; here no program runs, on every
//! platform.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use humanitl_config::agents::SourceLock;
use humanitl_config::{Config, Env, Paths};
use humanitl_core::Diagnostic;
use humanitl_ipc::agents::answer;
use humanitl_ipc::v1;
use humanitl_sandbox::agent::depot::node_gate;
use humanitl_sandbox::agent::depot::seal::CredentialKeys;

fn paths(dir: &Path) -> Paths {
    Paths::new(Env::from_pairs([
        ("HOME", dir.display().to_string()),
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        ("XDG_DATA_HOME", dir.join("data").display().to_string()),
        ("XDG_RUNTIME_DIR", dir.join("run").display().to_string()),
    ]))
}

/// Keys without any keyring: the person's keyring is never asked.
fn no_keyring() -> CredentialKeys {
    CredentialKeys::new(
        humanitl_config::secret::KeyStore::for_paths(&paths(Path::new("/nonexistent")))
            .with_secret_tool(None),
    )
}

/// pi 2.1.0 as an isolated installation holds it, asking for Node.js 22.19.
/// Nothing of it runs.
fn install_pi(paths: &Paths, base: &Path) {
    let depot = paths.agents_dir().join("pi");
    let version = depot.join("program/2.1.0");
    let known = humanitl_sandbox::agent::depot::known_agents()
        .iter()
        .find(|agent| agent.id == "pi")
        .unwrap();
    let file = version.join(node_gate::package_json_path(known).unwrap());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::create_dir_all(depot.join("credentials")).unwrap();
    std::os::unix::fs::symlink("program/2.1.0", depot.join("current")).unwrap();
    for (path, text) in [
        (&file, r#"{"engines":{"node":">=22.19.0"}}"#),
        (
            &version.join("manifest.json"),
            r#"{"version":"2.1.0","signature":"unsigned"}"#,
        ),
    ] {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let above = file.ancestors().skip(1);
    for dir in above
        .take_while(|dir| *dir != base)
        .chain([depot.join("credentials").as_path()])
    {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}

/// GitHub #307: an agent from an npm package that is installed in isolation
/// and needs a newer Node.js than a session finds says so in the status, in
/// the doctor's line and in the start proposal, first and with both versions;
/// on a Node.js that is new enough none of them says a word about it.
///
/// Mutation proofs: without the finding in `agent_status` the status is
/// silent, without the look in `depot_state` the proposal calls the agent
/// ready; each turns this red.
#[test]
fn an_installed_agent_on_a_node_that_is_too_old_says_so_everywhere() {
    // Not in the system's temporary directory: a sandbox covers `/tmp`.
    let dir = tempfile::Builder::new()
        .prefix("agent-node-307")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let root = dir.path().canonicalize().unwrap();
    let base = root.join("home");
    let paths = paths(&base);
    install_pi(&paths, &base);

    // A profile that shows the stand-in's folder. Nothing runs the
    // stand-in: its version is told below.
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("node"), "a stand-in").unwrap();
    std::fs::set_permissions(bin.join("node"), std::fs::Permissions::from_mode(0o755)).unwrap();
    show_folder(&paths, "extra_ro", &bin);
    let config = with_path(&paths, &bin.display().to_string());
    let look = |node: &str| {
        humanitl_sandbox::agent::node::tell_version(&bin.join("node"), Some(node));
        pi_of(&paths, &config)
    };

    let (status, proposed) = look("v20.19.2");
    assert_eq!(status[0].code, "AGENT_024", "{status:?}");
    assert!(
        status[0]
            .why
            .contains("needs Node.js 22.19 or newer, and this computer has 20.19.2"),
        "{}",
        status[0].why
    );
    assert_eq!(proposed.unwrap_err().code.as_str(), "AGENT_024");

    let (status, proposed) = look("v22.19.0");
    assert!(
        status.iter().all(|found| found.code != "AGENT_024"),
        "{status:?}"
    );
    proposed.unwrap();
}

/// GitHub #307: the status and the start proposal look for the Node.js of a
/// session, also in a folder the sandbox may write to (`mounts.extra_rw`)
/// and in the project, where `sandbox.env.PATH` leads. A `node` planted there
/// would leave a mark; it never runs on this computer, and nothing is said
/// against the agent.
///
/// Mutation proof: `HostNode::at` without its check together with `first`
/// that goes on where it returns `Unknown` runs it and turns this red.
#[test]
fn a_status_never_runs_a_node_an_agent_could_have_written() {
    let dir = tempfile::Builder::new()
        .prefix("agent-node-307")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let root = dir.path().canonicalize().unwrap();
    let base = root.join("home");
    let paths = paths(&base);
    install_pi(&paths, &base);
    let mark = root.join("ran");
    let shared = root.join("shared");
    std::fs::create_dir_all(&shared).unwrap();
    let node = shared.join("node");
    let planted = format!("#!/bin/sh\n: > '{}'\necho v18.0.0\n", mark.display());
    std::fs::write(&node, planted).unwrap();
    std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
    show_folder(&paths, "extra_rw", &shared);

    for path in [
        shared.display().to_string(),
        format!("/work/bin:{}", shared.display()),
        "/work/bin:/usr/bin".to_owned(),
    ] {
        let config = with_path(&paths, &path);
        let (status, proposed) = pi_of(&paths, &config);
        assert!(
            status.iter().all(|found| found.code != "AGENT_024"),
            "{path}: {status:?}"
        );
        proposed.unwrap();
        assert!(!mark.exists(), "{path} ran the planted node");
    }
}

/// The bundled sandbox profile of `paths` with `folder` under `key`.
fn show_folder(paths: &Paths, key: &str, folder: &Path) {
    let bundled =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox/default.toml");
    let profiles = paths.profiles_dir().join("sandbox");
    std::fs::create_dir_all(&profiles).unwrap();
    let text = std::fs::read_to_string(bundled).unwrap();
    let changed = text.replace(
        &format!("{key} = []"),
        &format!("{key} = [\"{}\"]", folder.display()),
    );
    assert_ne!(changed, text);
    std::fs::write(profiles.join("default.toml"), changed).unwrap();
    humanitl_ipc::sandbox::load_profile(paths, "default").unwrap();
}

/// pi from the isolated installation, with `path` as `sandbox.env.PATH`.
fn with_path(paths: &Paths, path: &str) -> Config {
    std::fs::create_dir_all(paths.config_path().parent().unwrap()).unwrap();
    std::fs::write(
        paths.config_path(),
        format!("[agents.pi]\nsource = \"depot\"\n\n[sandbox.env]\nPATH = \"{path}\"\n"),
    )
    .unwrap();
    let mut config = Config::default();
    config
        .sandbox
        .env
        .insert("PATH".to_owned(), path.to_owned());
    config
}

/// What the status says about pi, and whether the proposal takes it.
fn pi_of(paths: &Paths, config: &Config) -> (Vec<v1::Diagnostic>, Result<(), Diagnostic>) {
    let lock = SourceLock::none();
    let status = answer(
        paths,
        &lock,
        None,
        &no_keyring(),
        Some(v1::agents_request::Op::Status(
            v1::agents_request::Status::default(),
        )),
    )
    .unwrap();
    let entry = status
        .agents
        .into_iter()
        .find(|entry| entry.agent == "pi")
        .unwrap();
    assert_eq!(entry.version, "2.1.0", "the version stays in the status");
    let proposed = humanitl_ipc::projects::proposal::agents(paths, config, &lock)
        .into_iter()
        .find(|agent| agent.id == "pi")
        .unwrap()
        .depot;
    (entry.diagnostics, proposed.map(|_| ()))
}
