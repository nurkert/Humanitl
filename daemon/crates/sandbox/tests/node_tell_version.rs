//! `agent::node::tell_version` tells a version in place of a program and stays
//! in test code (GitHub #307).
//!
//! The function starts nothing, and a build for release does not have it.
//! Still nothing outside a test may call it: a version nobody measured would
//! refuse a start. This test reads the sources and names every other caller.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

/// Built at run time, so this file is no hit of its own.
fn needle() -> String {
    ["tell", "version("].join("_")
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() != "target" {
                sources(&path, out);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Mutation proof: a call in `ipc/src/agents.rs` turns this red.
#[test]
fn only_tests_tell_a_version() {
    let daemon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&daemon, &mut files);
    let mut calls = 0;
    for file in files {
        let relative = file.strip_prefix(&daemon).unwrap().to_path_buf();
        let is_test = relative
            .components()
            .any(|part| part.as_os_str() == "tests" || part.as_os_str() == "tests.rs");
        let text = std::fs::read_to_string(&file).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap();
        for line in if is_test { &text } else { code }.lines() {
            if line.contains(&needle()) && !line.trim_start().starts_with("//") {
                calls += usize::from(is_test);
                let defines = relative.ends_with("sandbox/src/agent/node/host.rs")
                    && line.starts_with("pub fn ");
                assert!(is_test || defines, "{}: {line}", relative.display());
            }
        }
    }
    assert!(calls > 0, "the search finds the tests");
}
