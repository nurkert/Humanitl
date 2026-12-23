//! `Doctor` reads the version of an agent from files, or asks a program of the
//! system.
//!
//! Only a program that root alone can change is started. Each agent of these
//! tests leaves a file when it runs, or, as a native program, answers with words
//! of its own. The same cases through
//! the command line are in `humanitl`'s `tests/doctor_agent_version.rs`.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use humanitl_config::{Env, Paths};
use humanitl_ipc::v1;

use super::daemon_over;

/// A computer of its own: home, project, configuration.
struct Computer {
    dir: tempfile::TempDir,
}

impl Computer {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["home", "config/humanitl", "project", "tools"] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        Self { dir }
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.dir.path().join(sub)
    }

    /// The file a started stand-in leaves.
    fn marker(&self) -> PathBuf {
        self.path("started")
    }

    /// A script at `sub` that leaves the marker and answers with a version.
    fn script(&self, sub: &str) -> PathBuf {
        let path = self.path(sub);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            format!("#!/bin/sh\n: > '{}'\necho 9.9.9\n", self.marker().display()),
        )
        .unwrap();
        executable(&path);
        path
    }

    /// The evidence of the line `agent`, which has to be green.
    async fn agent_line(&self, config: &str, path: &str) -> String {
        std::fs::write(self.path("config/humanitl/config.toml"), config).unwrap();
        let text = |sub: &str| self.path(sub).display().to_string();
        let paths = Paths::new(Env::from_pairs([
            ("HOME", text("home")),
            ("XDG_CONFIG_HOME", text("config")),
            ("XDG_DATA_HOME", text("data")),
            ("XDG_RUNTIME_DIR", text("run")),
            ("PATH", path.to_owned()),
        ]));
        let daemon = daemon_over(&paths).await;
        let mut client = daemon.client().await;
        let report = client
            .doctor(v1::DoctorRequest::default())
            .await
            .unwrap()
            .into_inner();
        drop(client);
        daemon.shutdown().await;
        let line = report
            .checks
            .iter()
            .find(|check| check.id == "agent")
            .expect("the agent line");
        assert_eq!(line.status, v1::CheckStatus::Ok as i32, "{line:?}");
        assert!(line.diagnostic.is_none(), "{line:?}");
        line.evidence.clone()
    }

    fn assert_nothing_started(&self) {
        assert!(!self.marker().exists(), "a program was started");
    }
}

fn executable(path: &Path) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn config(command: Option<&Path>) -> String {
    let command = command.map_or_else(String::new, |path| {
        format!("command = [\"{}\"]\n", path.display())
    });
    format!("[agent]\nadapter = \"opencode\"\n{command}")
}

#[tokio::test]
async fn the_version_of_an_agent_the_account_can_change_is_not_checked() {
    let computer = Computer::new();
    let agent = computer.script("project/node_modules/.bin/opencode");
    let line = computer.agent_line(&config(Some(&agent)), "/usr/bin").await;
    computer.assert_nothing_started();
    assert!(line.contains(&agent.display().to_string()), "{line}");
    assert!(line.contains("version was not checked"), "{line}");
}

#[tokio::test]
async fn every_folder_of_the_search_path_follows_the_rule() {
    let computer = Computer::new();
    let agent = computer.script("tools/opencode");
    let path = format!("{}:/usr/bin", computer.path("tools").display());
    let line = computer.agent_line(&config(None), &path).await;
    computer.assert_nothing_started();
    assert!(line.contains(&agent.display().to_string()), "{line}");
    assert!(line.contains("version was not checked"), "{line}");
}

/// `/bin/cp` under the agent's name; its answer would stand in the line.
#[tokio::test]
async fn a_native_program_follows_the_rule() {
    let computer = Computer::new();
    let agent = computer.path("home/.local/bin/opencode");
    std::fs::create_dir_all(agent.parent().unwrap()).unwrap();
    std::fs::copy("/bin/cp", &agent).unwrap();
    executable(&agent);
    for sub in ["home", "home/.local", "home/.local/bin"] {
        std::fs::set_permissions(computer.path(sub), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    let line = computer.agent_line(&config(None), "/nonexistent").await;
    assert!(line.contains(".local/bin/opencode"), "{line}");
    assert!(line.contains("version was not checked"), "{line}");
}

/// The version of an npm package stands in its `package.json`; nothing starts.
#[tokio::test]
async fn the_version_of_an_npm_package_is_read_from_its_files() {
    let computer = Computer::new();
    let script = computer.script("home/lib/node_modules/@vendor/agent/cli.js");
    std::fs::write(
        script.with_file_name("package.json"),
        r#"{"name":"@vendor/agent","version":"4.5.6"}"#,
    )
    .unwrap();
    let agent = computer.path("tools/opencode");
    std::os::unix::fs::symlink(&script, &agent).unwrap();
    let line = computer.agent_line(&config(Some(&agent)), "/usr/bin").await;
    computer.assert_nothing_started();
    assert!(line.contains("opencode 4.5.6 at"), "{line}");
}
