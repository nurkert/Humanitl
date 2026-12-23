//! What may be started on this computer to learn a version (GitHub #307).
//! The planted programs here leave a mark when they run; the mark must never
//! appear.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;

use super::*;
use crate::agent::Mount;

/// A `node` that leaves `mark` behind when it runs and names an old version.
fn plant(path: &Path, mark: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        path,
        format!("#!/bin/sh\n: > '{}'\necho v18.0.0\n", mark.display()),
    )
    .unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A folder that lies on the way to the first match and that an agent could
/// write to, or that may hold something else in a session, leaves the answer
/// unknown once a `node` lies there. One that holds none is passed over,
/// whoever may write to it, and so is one that is missing under a mount; an
/// entry that leads into the project is unknown either way.
///
/// Mutation proofs: `continue` in place of `return Found::Unknown` for the
/// first check or for the match turns this red; `HostNode::at` without
/// `settled` starts the planted program and leaves the mark; without
/// `holds_no` the folder of the group is unknown, and with `true` in its
/// place the planted `node` and the dangling link are passed over.
#[test]
fn a_folder_an_agent_could_write_to_makes_the_answer_unknown() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path().canonicalize().unwrap();
    let mark = base.join("ran");
    let system = base.join("usr/bin");
    std::fs::create_dir_all(&system).unwrap();
    std::fs::write(system.join("node"), "a stand-in").unwrap();
    std::fs::set_permissions(system.join("node"), std::fs::Permissions::from_mode(0o755)).unwrap();
    tell_version(&system.join("node"), Some("20.19.2"));
    plant(&base.join("project/node"), &mark);
    plant(&base.join("own/node"), &mark);
    std::fs::create_dir_all(base.join("empty")).unwrap();
    std::fs::create_dir_all(base.join("project/bin")).unwrap();
    std::fs::create_dir_all(base.join("usr/tmp")).unwrap();
    // As `/usr/local/bin` of an older Debian: open to its group.
    let staff = base.join("usr/local/bin");
    std::fs::create_dir_all(&staff).unwrap();
    std::fs::set_permissions(&staff, std::fs::Permissions::from_mode(0o2775)).unwrap();
    std::fs::create_dir_all(base.join("dangling")).unwrap();
    std::os::unix::fs::symlink("nowhere", base.join("dangling/node")).unwrap();
    std::fs::write(base.join("file"), "").unwrap();
    let view = SandboxView::new(
        vec![
            Mount::new(base.join("usr"), "/usr"),
            Mount::new(base.join("own"), "/own"),
            Mount::new(base.join("empty"), "/empty"),
            Mount::new(base.join("dangling"), "/dangling"),
            Mount::new(base.join("file"), "/file"),
            Mount::new(base.join("project"), "/work"),
        ],
        Vec::new(),
    )
    .with_covered(vec![PathBuf::from("/usr/tmp")]);
    let search = |path: &str| {
        let found = first(
            &view,
            Path::new("/work"),
            std::env::split_paths(path),
            OsStr::new("node"),
        );
        match found {
            Found::Program(_, node) => node.version().map(|version| version.to_string()),
            Found::Nothing => Some("nothing".to_owned()),
            Found::Unknown => None,
        }
    };

    let known = Some("20.19.2".to_owned());
    assert_eq!(search("/usr/bin"), known);
    assert_eq!(search("/usr/sbin:/usr/bin"), known, "not there");
    assert_eq!(search("/usr/local/bin:/usr/bin"), known, "holds none");
    assert_eq!(search("/empty:/usr/bin"), known, "holds none");
    assert_eq!(search("/usr/bin:/work:/own"), known, "after the match");
    for path in [
        "/work:/usr/bin",
        "/work/bin:/usr/bin",
        "/usr/../work:/usr/bin",
        ":/usr/bin",
        ".:/usr/bin",
        "bin:/usr/bin",
        "/own:/usr/bin",
        "/dangling:/usr/bin",
        "/file:/usr/bin",
        "/usr/tmp:/usr/bin",
        "/not/mounted:/usr/bin",
    ] {
        assert_eq!(search(path), None, "{path}");
    }
    assert_eq!(search("/usr/local/bin"), Some("nothing".to_owned()));
    assert_eq!(search("/usr/local/bin:/own"), None, "not nothing");
    assert!(!mark.exists(), "a program an agent could write was started");
}

/// The file itself is held to the rule as well, whatever folder it was found
/// in: a link of a system folder to a file of the person starts nothing.
///
/// Mutation proof: `HostNode::at` without `settled` turns this red.
#[test]
fn a_file_of_the_person_is_never_a_host_node() {
    let base = tempfile::tempdir().unwrap();
    let mark = base.path().join("ran");
    let node = base.path().join("node");
    plant(&node, &mark);
    assert_eq!(HostNode::at(&node, &[]), None);
    assert_eq!(
        HostNode::at(Path::new("/usr/bin/env"), &[]),
        None,
        "no node"
    );
    assert!(!mark.exists());
}

/// An answer is remembered for an unchanged file and for a short time, also
/// the one that there is none.
///
/// Mutation proofs: `known` without the comparison of the state or of the
/// time, and `keep` only for an answer, each turn this red.
#[test]
fn an_answer_is_remembered_briefly_and_for_the_same_file() {
    let node = Path::new("/usr/bin/node");
    let state = FileState {
        file: (1, 2, 3),
        modified: (4, 5),
        changed: (6, 7),
    };
    let now = Instant::now();
    let version = Release::parse("20.19.2");
    for answer in [version, None] {
        let mut answers = Answers::default();
        assert_eq!(answers.known(node, state, now), None);
        answers.keep(node, state, answer, now);
        assert_eq!(answers.known(node, state, now), Some(answer));
        let late = now + ANSWER_FOR;
        assert_eq!(answers.known(node, state, late), None, "it expires");
        for other in [
            FileState {
                file: (1, 9, 3),
                ..state
            },
            FileState {
                modified: (4, 6),
                ..state
            },
            FileState {
                changed: (6, 8),
                ..state
            },
        ] {
            assert_eq!(answers.known(node, other, now), None, "{other:?}");
        }
    }
}

/// A program replaced in place, with its size and the time of its content
/// kept, is another file: the change of the entry itself shows.
///
/// Mutation proof: a `FileState` without the time of that change is equal,
/// and this turns red.
#[test]
fn a_file_changed_behind_its_time_is_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let node = dir.path().join("node");
    std::fs::write(&node, "echo v20.19.2").unwrap();
    let before = FileState::of(&node).unwrap();
    let written = std::fs::metadata(&node).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(50));
    std::fs::write(&node, "echo v22.19.0").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&node)
        .unwrap()
        .set_modified(written)
        .unwrap();
    let after = FileState::of(&node).unwrap();
    assert_eq!(before.file, after.file);
    assert_eq!(before.modified, after.modified);
    assert_ne!(before, after);
}

/// The answer is one version and nothing else, from a program that ended
/// well, in time, and within the bound.
///
/// Mutation proof: without the look at the bound the first version in a
/// longer answer is named and this turns red.
#[test]
fn an_answer_is_bounded_in_time_and_size() {
    let answer = |script: &str| {
        let mut command = std::process::Command::new("/bin/sh");
        command.arg("-c").arg(script).env_clear();
        answer_of(command, Duration::from_secs(10)).map(|version| version.to_string())
    };
    assert_eq!(answer("echo v20.19.2").as_deref(), Some("20.19.2"));
    assert_eq!(answer("echo v20.19.2; exit 1"), None);
    assert_eq!(answer("echo snap 2.70"), None);
    assert_eq!(answer("exit 0"), None);
    // The program outlives its closed output, so only the bound refuses it.
    let padded = "trap '' PIPE; echo v20.19.2; i=0; while [ $i -lt 6000 ]; do echo; i=$((i+1)); done 2> /dev/null; :";
    assert_eq!(answer(padded), None, "more than the bound");

    let mut slow = std::process::Command::new("/bin/sleep");
    slow.arg("30").env_clear();
    let began = Instant::now();
    assert_eq!(answer_of(slow, Duration::from_millis(200)), None);
    assert!(began.elapsed() < Duration::from_secs(20));
}
