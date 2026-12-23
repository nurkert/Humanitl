#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;

const FOLDER: u32 = 0o040_000;
const FILE: u32 = 0o100_000;

/// The account 1000 with the groups 1000 and 27.
fn person() -> Account {
    Account {
        uid: 1000,
        groups: Some(vec![27, 1000]),
    }
}

/// Owner, group and mode decide who can change a file or folder.
#[test]
fn owner_group_and_mode_say_who_can_change_a_file() {
    let part = |uid, gid, mode, listed| Part {
        uid,
        gid,
        mode,
        listed,
    };
    let changes = |uid, gid, mode| can_change(&person(), part(uid, gid, mode, false));
    for kind in [FOLDER, FILE] {
        assert!(!changes(0, 0, kind | 0o755));
        assert!(!changes(1001, 1001, kind | 0o755), "another account");
        assert!(changes(1000, 0, kind | 0o555), "its own, read-only");
        assert!(changes(0, 0, kind | 0o757), "open to everybody");
        assert!(changes(0, 27, kind | 0o775), "a group of the account");
        assert!(!changes(0, 30_000, kind | 0o775), "a group it is not in");
    }
    // The Nix store, whose build group can add to it and replace nothing.
    assert!(!changes(0, 27, FOLDER | 0o1775));
    assert!(changes(0, 27, FILE | 0o1775), "no meaning on a file");
    assert!(changes(0, 0, FOLDER | 0o1777), "open to everybody");
    // An access list may name the account; the group bits are its mask.
    assert!(can_change(&person(), part(0, 0, FOLDER | 0o775, true)));
    assert!(can_change(&person(), part(0, 0, FOLDER | 0o1775, true)));
    assert!(!can_change(&person(), part(0, 0, FOLDER | 0o755, true)));
}

fn can_change(account: &Account, part: Part) -> bool {
    account.can_change_alone(part) || account.can_change_by_group(part)
}

/// In the hardened unit every foreign group has the overflow number. The
/// group of a file counts there when the process has such a group itself, and
/// always where the groups cannot be told.
#[test]
fn a_group_that_cannot_be_told_apart_is_the_accounts() {
    let part = Part {
        uid: 65534,
        gid: 65534,
        mode: FOLDER | 0o775,
        listed: false,
    };
    let with = |groups: Option<Vec<u32>>| Account { uid: 1000, groups };
    assert!(can_change(&with(Some(vec![1000, 65534])), part));
    assert!(can_change(&with(None), part));
    assert!(!can_change(&with(Some(vec![1000])), part));
    let closed = Part {
        mode: FOLDER | 0o755,
        ..part
    };
    assert!(!can_change(&with(None), closed), "root's tools still count");
}

/// Every folder a path passes counts, also behind a link: the one that holds
/// the name, the one of the file, the ones between and above.
///
/// The files belong to the account of this test, and the question is asked
/// for another one.
#[test]
fn every_folder_on_the_way_to_the_file_counts() {
    // Below the crate, since `/tmp` is open to everybody.
    let dir = tempfile::tempdir_in(".").unwrap();
    let dir = fs::canonicalize(dir.path()).unwrap();
    for folder in ["names", "between", "above/files"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    let file = dir.join("above/files/tool");
    fs::write(&file, "").unwrap();
    symlink("../above", dir.join("between/folder")).unwrap();
    let name = dir.join("names/tool");
    symlink("./../between/folder/files/tool", &name).unwrap();

    let other = Account {
        uid: rustix::process::geteuid().as_raw().wrapping_add(1),
        groups: Some(Vec::new()),
    };
    assert!(other.open_parts(&name).is_empty());
    for part in [
        "names",
        "between",
        "above",
        "above/files",
        "above/files/tool",
    ] {
        let part = dir.join(part);
        let before = fs::metadata(&part).unwrap().permissions();
        fs::set_permissions(&part, Permissions::from_mode(0o757)).unwrap();
        assert!(!other.open_parts(&name).is_empty(), "{}", part.display());
        fs::set_permissions(&part, before).unwrap();
    }
    assert!(other.open_parts(&name).is_empty());
    assert!(
        !Account::of_this_process().open_parts(&name).is_empty(),
        "its own"
    );

    assert!(
        !other.open_parts(&dir.join("none")).is_empty(),
        "nothing there"
    );
    symlink("round", dir.join("round")).unwrap();
    assert!(!other.open_parts(&dir.join("round")).is_empty(), "a circle");
}

/// An access list on a folder or file is seen where the group bits, then its
/// mask, allow writing.
#[cfg(target_os = "linux")]
#[test]
fn an_access_list_counts_where_its_mask_allows_writing() {
    let dir = tempfile::tempdir_in(".").unwrap();
    let dir = fs::canonicalize(dir.path()).unwrap();
    let file = dir.join("tool");
    fs::write(&file, "").unwrap();
    fs::set_permissions(&file, Permissions::from_mode(0o755)).unwrap();
    let other = Account {
        uid: rustix::process::geteuid().as_raw().wrapping_add(1),
        groups: Some(Vec::new()),
    };
    assert!(other.open_parts(&file).is_empty());

    // Version 2; per entry a tag, a permission and an id.
    let list = |mask: u16| {
        let none = u32::MAX;
        let entries: [(u16, u16, u32); 5] = [
            (0x01, 7, none),
            (0x02, 7, other.uid),
            (0x04, 5, none),
            (0x10, mask, none),
            (0x20, 5, none),
        ];
        let mut bytes = 2_u32.to_le_bytes().to_vec();
        for (tag, allowed, id) in entries {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(allowed.to_le_bytes());
            bytes.extend(id.to_le_bytes());
        }
        bytes
    };
    for part in [&dir, &file] {
        let name = "system.posix_acl_access";
        let set =
            |mask| rustix::fs::setxattr(part, name, &list(mask), rustix::fs::XattrFlags::empty());
        if set(7) == Err(rustix::io::Errno::NOTSUP) {
            eprintln!("skipping: this file system has no access lists");
            return;
        }
        assert_eq!(other.open_parts(&file).len(), 1, "{}", part.display());
        set(5).unwrap();
        assert!(other.open_parts(&file).is_empty(), "the mask forbids it");
        rustix::fs::removexattr(part, name).unwrap();
    }
}

/// In a sticky folder the entry has to belong to the owner of the folder.
#[test]
fn an_entry_of_a_sticky_folder_belongs_to_the_owner_of_the_folder() {
    let dir = tempfile::tempdir_in(".").unwrap();
    let dir = fs::canonicalize(dir.path()).unwrap();
    let store = dir.join("store");
    fs::create_dir(&store).unwrap();
    fs::set_permissions(&store, Permissions::from_mode(0o1775)).unwrap();
    let tool = plant(&store, "tool");
    let other = Account {
        uid: rustix::process::geteuid().as_raw().wrapping_add(1),
        groups: Some(vec![fs::metadata(&store).unwrap().gid()]),
    };
    let open = |path: &Path| -> Vec<PathBuf> {
        let parts = other.open_parts(path).into_iter();
        parts.map(|part| part.path).collect()
    };
    let parts = open(&tool);
    assert!(
        !parts.contains(&store) && !parts.contains(&tool),
        "{parts:?}"
    );

    // `/tmp` belongs to root, a file of this test in it does not.
    let tmp = fs::canonicalize("/tmp").unwrap();
    let file = tempfile::NamedTempFile::new_in(&tmp).unwrap();
    if !rustix::process::geteuid().is_root() {
        assert_eq!(open(file.path()), [tmp, file.path().to_path_buf()]);
    }
}

/// What only the permission of the group opens can be closed by one command;
/// a file of the account cannot.
#[test]
fn a_passed_over_program_names_what_lets_it_count() {
    let dir = tempfile::tempdir_in(".").unwrap();
    let dir = fs::canonicalize(dir.path()).unwrap();
    let place = plant(&dir.join("a b"), "sh");
    let gid = fs::metadata(&dir).unwrap().gid();
    for folder in [dir.clone(), dir.join("a b")] {
        fs::set_permissions(folder, Permissions::from_mode(0o775)).unwrap();
    }
    let member = Account {
        uid: rustix::process::geteuid().as_raw().wrapping_add(1),
        groups: Some(vec![gid]),
    };
    let sh = PathBuf::from("/bin/sh");
    let tool = member.first_tool("sh", [place.clone(), sh]).unwrap();
    let over = tool.passed_over().unwrap();
    assert_eq!(over.program, place);
    // The folders above may be open to the same group.
    let folders = [dir.clone(), dir.join("a b")];
    assert!(over.open_to_group.ends_with(&folders), "{over:?}");
    let command = over.closing_command().unwrap();
    assert!(command.starts_with("sudo chmod g-w "), "{command}");
    assert!(command.contains('\''), "quoted for a shell: {command}");
    assert!(over.note_beside_an_old_one().contains("once the group"));

    let own = Account {
        uid: member.uid.wrapping_sub(1),
        groups: Some(vec![gid]),
    };
    let none = own.first_tool("sh", [place]).unwrap_err();
    let over = none.passed_over.unwrap();
    assert_eq!(over.closing_command(), None);
    assert!(over.note_beside_an_old_one().contains("newer package"));
}

/// Root can change every program. The words say so and name no package.
#[test]
fn as_root_the_finding_says_so() {
    let root = Account {
        uid: 0,
        groups: Some(vec![0]),
    };
    let none = root.first_tool("sh", ["/bin/sh".into()]).unwrap_err();
    assert!(none.because_of_root());
    let text = none.to_string();
    assert!(text.contains(AS_ROOT), "{text}");
    assert!(!text.contains("package"), "{text}");
    let none = root.first_tool("sh", ["/none/sh".into()]).unwrap_err();
    assert!(!none.because_of_root(), "it is not there");
}

/// A program `name` in `folder`.
fn plant(folder: &Path, name: &str) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let path = folder.join(name);
    fs::write(&path, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
    path
}

/// The first program the account cannot change wins, given under its own
/// name; without one there is none, and the first one passed over is named.
#[test]
fn the_search_takes_the_first_program_the_account_cannot_change() {
    let dir = tempfile::tempdir().unwrap();
    let own = plant(&dir.path().join("own"), "sh");
    let link = dir.path().join("links/sh");
    fs::create_dir(link.parent().unwrap()).unwrap();
    symlink("/bin/sh", &link).unwrap();
    let search = |parts: &[&Path]| {
        let path = std::env::join_paths(parts).unwrap();
        find_tool(path.to_str().unwrap(), "sh")
    };
    let (a, b) = (own.parent().unwrap(), link.parent().unwrap());

    let none = search(&[Path::new("/nonexistent"), b, a]).unwrap_err();
    assert_eq!(none.passed_over.as_ref().unwrap().program, link);
    let text = none.to_string();
    assert!(text.contains(link.to_str().unwrap()), "{text}");
    assert!(text.contains("install the package"), "{text}");
    assert_eq!(
        search(&[]).unwrap_err().to_string(),
        "there is no sh of the system"
    );
    fs::set_permissions(&own, Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        search(&[a]).unwrap_err().passed_over,
        None,
        "not executable"
    );

    if !rustix::process::geteuid().is_root() {
        let system = fs::canonicalize("/bin").unwrap().join("sh");
        let found = search(&[b, Path::new("/bin")]).unwrap();
        assert_eq!(found.path(), system);
        assert_eq!(found.passed_over().unwrap().program, link);
    }
}

/// Entries that lead into the folder of the process do not count.
#[test]
fn a_relative_entry_of_the_search_path_does_not_count() {
    let here = tempfile::tempdir_in(".").unwrap();
    plant(here.path(), "tool");
    stand_ins_in(here.path());
    let relative = here.path().file_name().unwrap().to_str().unwrap();
    assert!(Path::new(relative).join("tool").is_file());
    let whole = fs::canonicalize(relative).unwrap();
    assert!(find_tool(whole.to_str().unwrap(), "tool").is_ok());
    for search in [relative, ""] {
        let none = find_tool(search, "tool").unwrap_err();
        assert_eq!(none.passed_over, None, "{search:?}");
    }
}

/// A call takes nothing of this process along.
#[test]
fn a_call_of_a_tool_takes_nothing_along() {
    let output = SystemTool::stand_in("/bin/sh")
        .command()
        .args(["-c", "echo \"${HOME-none} ${CARGO_MANIFEST_DIR-none}\""])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "none none\n");
}
