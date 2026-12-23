//! What puts something in place of a program of the host stays in test code:
//! `agent::node::tell_version` a version (GitHub #307), and in
//! `humanitl_config::system_tool` the stand-ins of a tool of the system.
//!
//! A build for release has none of them. Still nothing outside a test may
//! call them: a version nobody measured would refuse a start, and a stand-in
//! is started. This test reads the sources and names every other caller.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

/// Whether the file holds nothing but tests, by its name or its folder.
fn is_test(relative: &Path) -> bool {
    relative.components().any(|part| {
        let part = part.as_os_str().to_string_lossy();
        let part = part.strip_suffix(".rs").unwrap_or(&part);
        part == "tests" || part.ends_with("_tests") || part == "test_support" || part == "test_vm"
    })
}

/// The lines of a file without the items that only a test build has: from
/// `#[cfg(test)]` or `#[cfg(all(test, …))]` to the end of the item, which
/// rustfmt puts at the indentation of the attribute.
fn code_of(text: &str) -> String {
    let mut code = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let start = line.trim_start();
        if !start.starts_with("#[cfg(test)]") && !start.starts_with("#[cfg(all(test") {
            code.push_str(line);
            code.push('\n');
            continue;
        }
        let indent = &line[..line.len() - start.len()];
        let mut first = true;
        for line in lines.by_ref() {
            let Some(rest) = line.strip_prefix(indent) else {
                continue;
            };
            if first && rest.starts_with(['/', '#']) {
                continue;
            }
            let whole = first && (rest.ends_with([';', ',']) || rest.ends_with("{}"));
            first = false;
            if whole || ["}", "};", ");"].contains(&rest) {
                break;
            }
        }
    }
    code
}

#[test]
fn only_the_items_of_a_test_build_are_left_out() {
    let text = "a();\n#[cfg(test)]\n#[path = \"x\"]\nmod t {\n    b();\n}\nc();\n    #[cfg(test)]\n    \
                fn d(\n    ) {\n        e();\n    }\n    f();\n#[cfg(test)]\nmod g;\nh();\n";
    assert_eq!(code_of(text), "a();\nc();\n    f();\nh();\n");
}

/// The calls, built at run time, so this file is no hit of its own.
fn needles() -> [String; 3] {
    [
        ["tell", "version("].join("_"),
        ["stand", "in("].join("_"),
        ["stand", "ins", "in("].join("_"),
    ]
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

#[test]
fn only_tests_put_something_in_place_of_a_program() {
    let daemon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&daemon, &mut files);
    for needle in needles() {
        let mut calls = 0;
        for file in &files {
            let relative = file.strip_prefix(&daemon).unwrap();
            let text = std::fs::read_to_string(file).unwrap();
            let code = code_of(&text);
            calls += usize::from(text.contains(&needle));
            if is_test(relative) {
                continue;
            }
            for line in code.lines().map(str::trim_start) {
                let defines = line.starts_with("pub fn ") || line.starts_with("fn is_");
                assert!(
                    !line.contains(&needle)
                        || line.starts_with("//")
                        || defines
                        || line.contains("is_stand_in("),
                    "{}: {line}",
                    relative.display()
                );
            }
        }
        assert!(calls > 1, "the search finds the tests that use {needle}");
    }
}

/// The files that may start a program whose path is no literal, each with the
/// reason. Everything else goes through `humanitl_config::system_tool` or
/// `humanitl_config::host_program`, or names an absolute path. A name without
/// a folder is a file of a backend in this crate.
const STARTS: &[(&str, &str)] = &[
    (
        "bin/humanitl-shim/src/guest.rs",
        "the command inside the sandbox",
    ),
    (
        "bin/humanitl/src/cmd/app.rs",
        "the app, found as a shell finds it",
    ),
    ("bin/humanitl/src/cmd/config.rs", "the editor of the person"),
    (
        "bin/humanitl/src/cmd/daemon.rs",
        "systemctl by its found place",
    ),
    (
        "bin/humanitl/src/cmd/moderate.rs",
        "the editor of the person",
    ),
    ("crates/config/src/host_program.rs", "the rule itself"),
    ("crates/config/src/system_tool.rs", "the rule itself"),
    (
        "crates/ipc/src/update.rs",
        "programs of macOS by a fixed path",
    ),
    (
        "crates/sandbox/src/bin/escape-launch.rs",
        "a tool of the escape tests",
    ),
    ("crates/sandbox/src/bwrap.rs", "the found backend"),
    ("prerequisites.rs", "the found backend"),
    ("programs.rs", "the loader by a fixed path"),
    ("crates/sandbox/src/shell.rs", "the planned command"),
    ("xtask/src/docs.rs", "a tool of the repository"),
];

fn is_listed(relative: &Path, file: &str) -> bool {
    let of_a_backend = !file.contains('/') && relative.starts_with("crates/sandbox/src");
    relative == Path::new(file) || (of_a_backend && relative.ends_with(file))
}

/// Every other start names an absolute path as a literal.
#[test]
fn a_program_is_started_by_the_rule_or_by_its_whole_path() {
    let daemon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&daemon, &mut files);
    let start = ["Command", "new("].join("::");
    let mut used = Vec::new();
    for file in files {
        let relative = file.strip_prefix(&daemon).unwrap();
        if is_test(relative) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        for after in code_of(&text).split(&start).skip(1) {
            if after.trim_start().starts_with("\"/") {
                continue;
            }
            let named = STARTS.iter().find(|(file, _)| is_listed(relative, file));
            let call = after.lines().next().unwrap();
            assert!(named.is_some(), "{}: {call}", relative.display());
            assert!(!call.starts_with('"'), "{}: {call}", relative.display());
            used.push(relative.to_path_buf());
        }
    }
    for (file, _) in STARTS {
        assert!(
            used.iter().any(|used| is_listed(used, file)),
            "{file} starts nothing of its own any more"
        );
    }
}
