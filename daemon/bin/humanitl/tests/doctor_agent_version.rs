//! `humanitl doctor` without a background service reads the version of an
//! agent from files, or asks a program of the system.
//!
//! Only a program that root alone can change is started. Each agent of these
//! tests leaves a file when it runs, or, as a native program, answers with words
//! of its own. The same cases over the
//! contract are in `humanitl-ipc`'s `tests/ipc_server/agent_version.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use common::{Harness, stdout};

fn executable(path: &Path) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn marker(harness: &Harness) -> PathBuf {
    harness.path("started")
}

/// A script that leaves the marker and answers with a version.
fn script(harness: &Harness, sub: &str) -> PathBuf {
    let path = harness.path(sub);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\n: > '{}'\necho 9.9.9\n",
            marker(harness).display()
        ),
    )
    .unwrap();
    executable(&path);
    path
}

/// The evidence of the line `agent`, which has to be green.
fn agent_line(harness: &Harness, config: &str, path: &str) -> String {
    std::fs::write(harness.path("config/humanitl/config.toml"), config).unwrap();
    let output = harness
        .command()
        .args(["doctor", "--json"])
        .env("PATH", path)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_str(stdout(&output).trim()).unwrap();
    assert_eq!(report["source"], "local", "{report}");
    let line = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "agent")
        .expect("the agent line")
        .clone();
    assert_eq!(line["status"], "ok", "{line}");
    line["evidence"].as_str().unwrap().to_owned()
}

/// Without a sandbox profile the search is the one of this computer.
const NO_PROFILE: &str = "[sandbox]\nprofile = \"none-such\"\n";

/// A folder of `mounts.extra_rw` that the sandbox's search path names. It
/// lies outside `/tmp`, which the sandbox covers with one of its own.
fn writable_folder(harness: &Harness) -> (tempfile::TempDir, PathBuf, String) {
    let shared = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let folder = std::fs::canonicalize(shared.path()).unwrap();
    let profile = harness.path("config/humanitl/profiles/sandbox/default.toml");
    let text = std::fs::read_to_string(&profile).unwrap();
    let wider = text.replace(
        "extra_rw = []",
        &format!("extra_rw = [\"{}\"]", folder.display()),
    );
    assert_ne!(text, wider);
    std::fs::write(&profile, wider).unwrap();
    let config = format!(
        "[agent]\nadapter = \"opencode\"\n[sandbox.env]\nPATH = \"{}:/usr/bin\"\n",
        folder.display()
    );
    (shared, folder, config)
}

#[test]
fn the_version_of_an_agent_the_account_can_change_is_not_checked() {
    let harness = Harness::new();
    let agent = script(&harness, "work/node_modules/.bin/opencode");
    for command in [
        agent.display().to_string(),
        "node_modules/.bin/opencode".to_owned(),
    ] {
        let config =
            format!("[agent]\nadapter = \"opencode\"\ncommand = [\"{command}\"]\n{NO_PROFILE}");
        let line = agent_line(&harness, &config, "/usr/bin");
        assert!(!marker(&harness).exists(), "a program was started: {line}");
        assert!(line.contains("node_modules/.bin/opencode"), "{line}");
        assert!(line.contains("version was not checked"), "{line}");
    }
}

#[test]
fn every_folder_of_the_search_path_follows_the_rule() {
    let harness = Harness::new();
    let agent = script(&harness, "work/tools/opencode");
    let path = format!("{}:/usr/bin", agent.parent().unwrap().display());
    let config = format!("[agent]\nadapter = \"opencode\"\n{NO_PROFILE}");
    let line = agent_line(&harness, &config, &path);
    assert!(!marker(&harness).exists(), "a program was started: {line}");
    assert!(line.contains("version was not checked"), "{line}");
}

#[test]
fn a_script_in_a_mount_follows_the_rule() {
    let harness = Harness::new();
    let (_shared, folder, config) = writable_folder(&harness);
    script(&harness, folder.join("opencode").to_str().unwrap());
    let line = agent_line(&harness, &config, &format!("{}:/usr/bin", folder.display()));
    assert!(!marker(&harness).exists(), "a program was started: {line}");
    assert!(line.contains("version was not checked"), "{line}");
}

/// `/bin/cp` under the agent's name; its answer would stand in the line.
#[test]
fn a_native_program_in_a_mount_follows_the_rule() {
    let harness = Harness::new();
    let (_shared, folder, config) = writable_folder(&harness);
    let agent = folder.join("opencode");
    std::fs::copy("/bin/cp", &agent).unwrap();
    executable(&agent);
    let line = agent_line(&harness, &config, &format!("{}:/usr/bin", folder.display()));
    assert!(line.contains(&agent.display().to_string()), "{line}");
    assert!(line.contains("version was not checked"), "{line}");
}
