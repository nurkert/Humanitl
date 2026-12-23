#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;

use super::*;

const PERSON: u32 = 1000;

const LINUX: Owners = Owners {
    root: 0,
    only_below: None,
    me: PERSON,
    homebrew: &[],
};

const MACOS: Owners = Owners {
    root: 0,
    only_below: None,
    me: PERSON,
    homebrew: &["/opt/homebrew", "/usr/local"],
};

/// Whether `owners` trust `path`, where every part of it is root's with
/// `0755` except the ones named.
fn trusts(
    owners: &Owners,
    path: &str,
    others: &[(&str, u32, u32, u32)],
    writable: &[&str],
) -> bool {
    let others: BTreeMap<&Path, Rights> = others
        .iter()
        .map(|(part, uid, gid, mode)| {
            (
                Path::new(*part),
                Rights {
                    uid: *uid,
                    gid: *gid,
                    mode: *mode,
                },
            )
        })
        .collect();
    let writable: Vec<PathBuf> = writable.iter().map(PathBuf::from).collect();
    owners.alone_write(Path::new(path), &writable, |part| {
        Some(others.get(part).copied().unwrap_or(Rights {
            uid: 0,
            gid: 0,
            mode: 0o40_755,
        }))
    })
}

/// The rule: the file and every folder above it are root's, and nobody else
/// may write to any of them.
#[test]
fn only_a_file_that_root_alone_can_change_is_started() {
    let node = "/usr/bin/node";
    assert!(trusts(&LINUX, node, &[], &[]));
    for part in ["/", "/usr", "/usr/bin", "/usr/bin/node"] {
        for (uid, mode) in [(PERSON, 0o755), (0, 0o775), (0, 0o757), (0, 0o1777)] {
            assert!(
                !trusts(&LINUX, node, &[(part, uid, 0, mode)], &[]),
                "{part} of {uid} with {mode:o}"
            );
        }
    }
    let unknown = LINUX.alone_write(Path::new(node), &[], |_| None);
    assert!(!unknown, "a part nothing is known of");
}

/// Homebrew's prefixes under macOS, which are the person's own: they count,
/// but nothing above or beside them does, and not where a sandbox writes.
#[test]
fn homebrew_counts_only_where_no_sandbox_writes() {
    let node = "/opt/homebrew/Cellar/node/25.0.0/bin/node";
    let brewed: Vec<(&str, u32, u32, u32)> = Path::new(node)
        .ancestors()
        .filter(|part| part.starts_with("/opt/homebrew"))
        .map(|part| (part.to_str().unwrap(), PERSON, ADMIN_GROUP, 0o775))
        .collect();
    assert!(trusts(&MACOS, node, &brewed, &[]));
    assert!(trusts(&MACOS, node, &brewed, &["/Users/x/project"]));
    for writable in ["/opt", "/opt/homebrew", "/opt/homebrew/Cellar/node"] {
        assert!(!trusts(&MACOS, node, &brewed, &[writable]), "{writable}");
    }
    assert!(!trusts(&LINUX, node, &brewed, &[]), "only under macOS");
    assert!(trusts(
        &MACOS.knowing(Writable::Only(&[])),
        node,
        &brewed,
        &[]
    ));
    let unknown = MACOS.knowing(Writable::Unknown);
    assert!(!trusts(&unknown, node, &brewed, &[]), "nobody can tell");
    assert!(trusts(&unknown, node, &[], &[]), "root's file still counts");

    let with = |uid, gid, mode| {
        let mut parts = brewed.clone();
        parts[1] = (parts[1].0, uid, gid, mode);
        trusts(&MACOS, node, &parts, &[])
    };
    assert!(with(0, 0, 0o755));
    assert!(!with(PERSON, ADMIN_GROUP, 0o777));
    assert!(!with(PERSON, 20, 0o775), "a group that is not admin");
    assert!(!with(PERSON + 1, ADMIN_GROUP, 0o755), "another person");
    let mut above = brewed.clone();
    above.push(("/opt", PERSON, ADMIN_GROUP, 0o755));
    assert!(!trusts(&MACOS, node, &above, &[]), "the folder above it");
}

/// Who root is under Linux: account 0 where it is mapped; in the hardened
/// unit (`PrivateUsers=yes`) the overflow account, and then only below
/// `/usr`. Root itself and the overflow account cannot tell their files from
/// root's, so they start nothing.
#[test]
fn the_hardened_unit_knows_root_only_as_a_stranger_below_usr() {
    let first = Owners::on_linux(PERSON, "         0          0 4294967295\n", 65534).unwrap();
    assert_eq!((first.root, first.only_below), (0, None));

    let unit = Owners::on_linux(PERSON, "      1000       1000          1\n", 65534).unwrap();
    assert_eq!((unit.root, unit.only_below), (65534, Some("/usr")));
    let strangers = |path: &'static str| -> Vec<(&'static str, u32, u32, u32)> {
        Path::new(path)
            .ancestors()
            .map(|part| (part.to_str().unwrap(), 65534, 65534, 0o755))
            .collect()
    };
    for (path, trusted) in [
        ("/usr/bin/node", true),
        ("/usr/local/bin/node", true),
        ("/home/other/bin/node", false),
        ("/opt/node/bin/node", false),
    ] {
        assert_eq!(
            trusts(&unit, path, &strangers(path), &[]),
            trusted,
            "{path}"
        );
    }

    assert!(Owners::on_linux(0, "0 0 4294967295", 65534).is_none());
    assert!(Owners::on_linux(0, "0 1000 1", 65534).is_none());
    assert!(Owners::on_linux(65534, "65534 1000 1", 65534).is_none());
    assert!(Owners::on_linux(PERSON, "", 65534).is_none());
}

/// A program in `folder` that would name itself.
fn plant(folder: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// A file of the person is no [`HostProgram`], under its own name or behind
/// a link, and neither is a folder or a missing file. `/bin/sh` is one, with
/// its links resolved; root itself cannot tell its files from the system's.
#[test]
fn a_file_of_the_person_is_no_host_program() {
    let dir = tempfile::tempdir().unwrap();
    let own = plant(dir.path(), "tool");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&own, &link).unwrap();
    for path in [&own, &link, &dir.path().join("none")] {
        for writable in [Writable::Only(&[]), Writable::Unknown] {
            assert_eq!(HostProgram::at(path, writable), None, "{}", path.display());
        }
    }
    assert_eq!(HostProgram::at(Path::new("/usr"), Writable::Unknown), None);
    if rustix::process::geteuid().is_root() {
        return;
    }
    let shell = HostProgram::at(Path::new("/bin/sh"), Writable::Unknown).unwrap();
    assert_eq!(shell.path(), std::fs::canonicalize("/bin/sh").unwrap());
}

/// A call takes nothing along and stands in no project.
#[test]
fn a_call_of_a_host_program_takes_nothing_along() {
    let shell = HostProgram(PathBuf::from("/bin/sh"));
    let output = shell
        .command()
        .args([
            "-c",
            "pwd; echo \"${HOME-none} ${CARGO_MANIFEST_DIR-none}\"",
        ])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "/\nnone none\n");
}
