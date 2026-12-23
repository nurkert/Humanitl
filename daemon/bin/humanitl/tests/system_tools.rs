//! What the command line starts without a person naming it is a tool the
//! account cannot change.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::os::unix::fs::PermissionsExt as _;

use common::{FakeServer, Harness, code, stderr, stdout};

/// Every `systemctl` of the test leaves a file when it runs.
#[test]
fn daemon_status_starts_only_a_tool_the_account_cannot_change() {
    let harness = Harness::new();
    let _server = FakeServer::start(&harness);
    let dir = harness.path("work/tools");
    let marker = harness.path("started");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("systemctl");
    let text = format!("#!/bin/sh\n: > '{}'\necho active\n", marker.display());
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let output = harness
        .command()
        .args(["--json", "daemon", "status"])
        .env("PATH", &dir)
        .output()
        .unwrap();
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert!(
        !marker.exists(),
        "a tool the account can change was started"
    );
    let info: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert!(info["unit"].is_null(), "{info}");
}
