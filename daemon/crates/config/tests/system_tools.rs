//! The keyring is asked through a tool the account cannot change, or not at
//! all.
//!
//! Every program of the test leaves a file when it runs. The test calls itself
//! in a process of its own, with a working directory of its own. Linux only: macOS has its own program.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

use humanitl_config::secret::{ApiKey, KeyStore, StoreKind};
use humanitl_config::{Env, Paths};

const SEARCH: &str = "HUMANITL_CHILD_SEARCH";
const HOME: &str = "HUMANITL_CHILD_HOME";

/// Stores a key with the keyring program found in the search path of the
/// caller; only in a process of its own.
#[test]
fn child_that_stores_a_key() {
    let (Ok(search), Ok(home)) = (std::env::var(SEARCH), std::env::var(HOME)) else {
        return;
    };
    let paths = Paths::new(Env::from_pairs([("PATH", search), ("HOME", home)]));
    let key = ApiKey::new("sk-test-0123456789abcdef").unwrap();
    let stored = KeyStore::for_paths(&paths).store(&key).unwrap();
    assert_eq!(stored.key_ref.store(), StoreKind::File, "the fallback file");
    let note = stored.note.unwrap();
    assert!(note.why.contains("secret-tool"), "{}", note.why);
}

fn store_with(search: &str, dir: &Path) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_that_stores_a_key"])
        .current_dir(dir)
        .env(SEARCH, search)
        .env(HOME, dir)
        .output()
        .unwrap();
    assert!(
        !dir.join("started").exists(),
        "a tool the account can change was started"
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

/// A script `name` in `dir` that leaves the marker.
fn script(dir: &Path, name: &str) {
    let path = dir.join(name);
    let marker = dir.join("started");
    std::fs::write(&path, format!("#!/bin/sh\n: > '{}'\n", marker.display())).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Only a tool the account cannot change is started; the folder of the name
/// counts like the file.
#[test]
fn only_a_tool_the_account_cannot_change_is_started() {
    let dir = tempfile::tempdir().unwrap();
    script(dir.path(), "secret-tool");
    store_with(&dir.path().display().to_string(), dir.path());

    std::fs::remove_file(dir.path().join("secret-tool")).unwrap();
    std::os::unix::fs::symlink("/bin/sh", dir.path().join("secret-tool")).unwrap();
    script(dir.path(), "store");
    store_with(&dir.path().display().to_string(), dir.path());
}
