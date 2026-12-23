//! The tools of the system: the programs the background service and the
//! command line start without a person naming one, such as the program of a
//! sandbox backend, the service manager's or the one of the keyring.
//!
//! One rule for every search ([`find_tool`]): the search path is walked in its
//! order, and **the first program counts that the account of this process
//! cannot change**. Neither the folder that holds the name, nor the file it
//! leads to, nor any folder or link on the way may be the account's own, be
//! writable for everybody or for a group the account belongs to. An entry of
//! the search path that is itself a link stands for the folder it leads to:
//! the program is started from there. Where no such program lies there is
//! none ([`NoTool`]). The first program passed over is kept either way
//! ([`PassedOver`]), so that a finding can name it.
//!
//! What is read are owner, mode and the groups of this process, not whether a
//! write would succeed: the hardened unit sees most folders read-only, and
//! owner and mode are the same there. In the unit (`PrivateUsers=yes`) every
//! foreign group carries the kernel's overflow number, among the groups of the
//! process as on a file, so a group that cannot be told apart counts as the
//! account's.
//!
//! A POSIX access control list can name further accounts and groups. It is not
//! taken apart: a file or folder that has one and whose group bits (then the
//! mask of the list) allow writing counts as the account's. The lists of macOS
//! and of `NFSv4` are no part of the mode and are not read.
//!
//! In a folder with the sticky bit only the owner of an entry or of the folder
//! can replace the entry. There the group does not count, and the entry has to
//! belong to the owner of the folder: this is how a multi-user Nix store
//! belongs to its build group.
//!
//! [`HostProgram`](crate::host_program::HostProgram) is the stricter rule for
//! agents and Node.js. What a person starts through the command line (their
//! editor, the app) is found as their shell finds it, and a program a person
//! names in a setting is taken as named.

use std::ffi::OsString;
use std::fmt;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::host_program::is_executable_file;

/// As many links as the kernel follows.
const MAX_LINKS: usize = 40;

/// What decides who may change a file.
#[derive(Debug, Clone, Copy)]
struct Part {
    uid: u32,
    gid: u32,
    mode: u32,
    /// Has an access control list, or it could not be told.
    listed: bool,
}

impl Part {
    fn sticky_folder(self) -> bool {
        self.mode & 0o170_000 == 0o040_000 && self.mode & 0o1000 != 0
    }
}

/// Whether the file has a POSIX access control list. Asked with a buffer too
/// small for any: only "no data" and "not supported here" say there is none.
#[cfg(target_os = "linux")]
fn has_access_list(path: &Path) -> bool {
    use rustix::io::Errno;
    let answer = rustix::fs::getxattr(path, "system.posix_acl_access", &mut [0_u8; 1]);
    !matches!(answer, Err(Errno::NODATA | Errno::NOTSUP))
}

#[cfg(not(target_os = "linux"))]
const fn has_access_list(_path: &Path) -> bool {
    false
}

/// A part of a way to a program that the account can change.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Open {
    path: PathBuf,
    /// Only the permission of the group opens it.
    by_group: bool,
}

/// The account of this process and its groups.
#[derive(Debug, Clone)]
struct Account {
    uid: u32,
    /// `None`: they cannot be told, and every group counts as one of them.
    groups: Option<Vec<u32>>,
}

impl Account {
    fn of_this_process() -> Self {
        // macOS names at most 16 groups of an account.
        let groups = if cfg!(target_os = "macos") {
            None
        } else {
            rustix::process::getgroups().ok()
        };
        Self {
            uid: rustix::process::geteuid().as_raw(),
            groups: groups.map(|groups| {
                groups
                    .into_iter()
                    .chain([rustix::process::getegid()])
                    .map(rustix::process::Gid::as_raw)
                    .collect()
            }),
        }
    }

    /// Whether the permission of the group lets this account change the file,
    /// or what the folder holds.
    fn can_change_by_group(&self, part: Part) -> bool {
        let member = || {
            self.groups
                .as_ref()
                .is_none_or(|groups| groups.contains(&part.gid))
        };
        part.mode & 0o020 != 0 && (part.listed || (!part.sticky_folder() && member()))
    }

    /// Whether this account can change it whatever the group may do.
    const fn can_change_alone(&self, part: Part) -> bool {
        part.uid == self.uid || part.mode & 0o002 != 0
    }

    /// What this account can change on the way `path` leads: folders, links
    /// and the file at its end. Follows the path as the kernel does and looks
    /// at every part it meets. Empty: nothing.
    fn open_parts(&self, path: &Path) -> Vec<Open> {
        let mut open = Vec::new();
        let mut rest = parts(path);
        let mut at = PathBuf::new();
        let mut links = 0;
        // The owner of a sticky folder, while its entry is looked at.
        let mut keeper = None;
        while let Some(part) = rest.pop() {
            let owner = keeper.take();
            if part == ".." {
                at.pop();
                continue;
            }
            // `/` replaces what was there, as an absolute link does.
            at.push(&part);
            let closed = |by_group| Open {
                path: at.clone(),
                by_group,
            };
            let Ok(meta) = std::fs::symlink_metadata(&at) else {
                open.push(closed(false));
                return open;
            };
            if owner.is_some_and(|owner| owner != meta.uid()) {
                open.push(closed(false));
            }
            if meta.is_symlink() {
                // The mode of a link says nothing; its folder was looked at.
                links += 1;
                let target = std::fs::read_link(&at);
                let (Ok(target), true) = (target, links <= MAX_LINKS && meta.uid() != self.uid)
                else {
                    open.push(closed(false));
                    return open;
                };
                at.pop();
                rest.extend(parts(&target));
                continue;
            }
            let part = Part {
                uid: meta.uid(),
                gid: meta.gid(),
                mode: meta.mode(),
                listed: meta.mode() & 0o020 != 0 && has_access_list(&at),
            };
            if self.can_change_alone(part) {
                open.push(closed(false));
            } else if self.can_change_by_group(part) {
                open.push(closed(true));
            }
            keeper = part.sticky_folder().then_some(part.uid);
        }
        open
    }
}

/// The parts of `path`, the first one last.
fn parts(path: &Path) -> Vec<OsString> {
    path.components()
        .filter(|part| *part != Component::CurDir)
        .map(|part| part.as_os_str().to_owned())
        .rev()
        .collect()
}

/// A program of this computer that the account of this process cannot change.
///
/// A type of its own, so that no path a search or a setting named is started
/// in its place by mistake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemTool {
    path: PathBuf,
    passed_over: Option<PassedOver>,
}

impl SystemTool {
    /// The program at `place`, when the rule of this module lets it start.
    #[must_use]
    pub fn at(place: &Path) -> Option<Self> {
        first_tool("", [place.to_path_buf()]).ok()
    }

    /// A program of the same name earlier in the search that does not count.
    /// Worth a word where this one is too old for something.
    #[must_use]
    pub const fn passed_over(&self) -> Option<&PassedOver> {
        self.passed_over.as_ref()
    }

    /// Where its name lies. The folder is given without links, the name as it
    /// was looked up: a program that holds several tools reads from it which
    /// one is meant.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A call of it, with nothing of this process in its environment.
    #[must_use]
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.path);
        command.env_clear();
        command
    }

    /// The program at `path` in place of a tool, for tests: whatever its
    /// folder. A build for release does not have this function.
    #[cfg(debug_assertions)]
    #[must_use]
    pub fn stand_in(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            passed_over: None,
        }
    }
}

/// `place` with its folder free of links, when a program lies there.
fn settled_name(place: &Path) -> Option<PathBuf> {
    if !place.is_absolute() || !is_executable_file(place) {
        return None;
    }
    let folder = std::fs::canonicalize(place.parent()?).ok()?;
    Some(folder.join(place.file_name()?))
}

/// A program the search passed over: the account of this process can change
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassedOver {
    /// Where it lies, as the search path names it.
    pub program: PathBuf,
    /// This process runs as root, which can change every program.
    pub as_root: bool,
    /// The folders and files on the way that only the permission of their
    /// group opens. Empty when closing them would not be enough.
    pub open_to_group: Vec<PathBuf>,
}

impl PassedOver {
    fn new(program: PathBuf, as_root: bool, open: Vec<Open>) -> Self {
        let by_group = !as_root && open.iter().all(|part| part.by_group);
        Self {
            program,
            as_root,
            open_to_group: open
                .into_iter()
                .filter(|_| by_group)
                .map(|part| part.path)
                .collect(),
        }
    }

    /// The words for a finding without any tool of that name.
    #[must_use]
    pub fn note(&self) -> String {
        self.words("; install the package of the system")
    }

    /// The words for a finding about a tool that is too old, while this one
    /// was passed over. Together with [`Self::closing_command`].
    #[must_use]
    pub fn note_beside_an_old_one(&self) -> String {
        self.group_step().map_or_else(
            || self.words("; a newer package of the system is needed"),
            |step| self.words(&step),
        )
    }

    /// The words beside a tool that is in use, where this one comes first in
    /// the search path: an information, no finding.
    #[must_use]
    pub fn note_beside_one_in_use(&self) -> String {
        self.words(&self.group_step().unwrap_or_default())
    }

    /// What has to change, when the permission of the group is all there is.
    fn group_step(&self) -> Option<String> {
        if self.open_to_group.is_empty() {
            return None;
        }
        let folders: Vec<_> = self
            .open_to_group
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        Some(format!(
            "; it counts once the group can no longer write to {}",
            folders.join(" and ")
        ))
    }

    /// What makes the program count, when the permission of the group is all
    /// that keeps it from it.
    #[must_use]
    pub fn closing_command(&self) -> Option<String> {
        let paths: Vec<_> = self
            .open_to_group
            .iter()
            .map(|path| humanitl_core::shell::shell_path(path))
            .collect();
        (!paths.is_empty()).then(|| format!("sudo chmod g-w {}", paths.join(" ")))
    }

    fn words(&self, step: &str) -> String {
        let program = self.program.display();
        if self.as_root {
            return format!(" ({program} was passed over: {AS_ROOT})");
        }
        format!(
            " ({program} was passed over: the account Humanitl runs as can change it or a folder \
             on the way to it{step})"
        )
    }
}

/// Said where Humanitl runs as root. `install.sh` says it with the same words
/// ("start it as your own user").
pub const AS_ROOT: &str = "Humanitl runs as root; start it as your own user";

/// Whether this process runs as root, the account [`AS_ROOT`] is about.
#[must_use]
pub fn runs_as_root() -> bool {
    rustix::process::geteuid().is_root()
}

/// The search found no tool of the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoTool {
    /// The name looked for.
    pub name: String,
    /// The first program of that name this account can change.
    pub passed_over: Option<PassedOver>,
}

impl NoTool {
    /// What to add to a finding: nothing, or which program was passed over
    /// and what helps instead.
    #[must_use]
    pub fn note(&self) -> String {
        self.passed_over
            .as_ref()
            .map_or_else(String::new, PassedOver::note)
    }

    /// Whether the program is there and only root keeps it from counting:
    /// then no package helps.
    #[must_use]
    pub fn because_of_root(&self) -> bool {
        self.passed_over.as_ref().is_some_and(|over| over.as_root)
    }
}

impl fmt::Display for NoTool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "there is no {} of the system{}", self.name, self.note())
    }
}

/// The tool `name` in the search path `search`. Relative and empty entries do
/// not count: they would lead into whatever folder this process stands in.
///
/// # Errors
///
/// [`NoTool`], when no program of that name follows the rule of this module.
pub fn find_tool(search: &str, name: &str) -> Result<SystemTool, NoTool> {
    first_tool(
        name,
        std::env::split_paths(search).map(|folder| folder.join(name)),
    )
}

/// As [`find_tool`], over whole paths in the order they are looked at.
///
/// # Errors
///
/// As [`find_tool`].
pub fn first_tool(
    name: &str,
    places: impl IntoIterator<Item = PathBuf>,
) -> Result<SystemTool, NoTool> {
    Account::of_this_process().first_tool(name, places)
}

impl Account {
    fn first_tool(
        &self,
        name: &str,
        places: impl IntoIterator<Item = PathBuf>,
    ) -> Result<SystemTool, NoTool> {
        let mut passed_over = None;
        for place in places {
            let Some(path) = settled_name(&place) else {
                continue;
            };
            let open = if is_stand_in(&path) {
                Vec::new()
            } else {
                self.open_parts(&path)
            };
            if open.is_empty() {
                return Ok(SystemTool { path, passed_over });
            }
            if passed_over.is_none() {
                passed_over = Some(PassedOver::new(place, self.uid == 0, open));
            }
        }
        Err(NoTool {
            name: name.to_owned(),
            passed_over,
        })
    }
}

/// The folders of the search path `search` this account cannot change, for
/// `xdg-open`, which asks several programs by name for the browser the person
/// chose. The programs in the folders are not looked at; a tool that starts
/// one known program gets that one by [`find_tool`] instead.
#[must_use]
pub fn system_folders(search: &str) -> OsString {
    let account = Account::of_this_process();
    let folders = std::env::split_paths(search)
        .filter(|folder| folder.is_absolute())
        .filter_map(|folder| std::fs::canonicalize(folder).ok())
        .filter(|folder| account.open_parts(folder).is_empty());
    // A folder of a search path holds no `:`, so joining cannot fail.
    std::env::join_paths(folders).unwrap_or_default()
}

/// Names folders whose programs a test puts in place of the system's, for a
/// process the test starts: a list like a search path. Only a build with
/// debug assertions reads it.
#[cfg(debug_assertions)]
pub const STAND_INS_ENV: &str = "HUMANITL_TEST_TOOLS";

/// Folders whose programs stand in for the system's in this process.
#[cfg(debug_assertions)]
static STAND_INS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Lets the programs below `folder` count as the system's, for tests in this
/// process. A build for release does not have this function.
#[cfg(debug_assertions)]
pub fn stand_ins_in(folder: &Path) {
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    STAND_INS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(folder);
}

/// Takes back [`stand_ins_in`] for `folder`: its programs count by the rule
/// again, as when a folder became writable for others after a search found
/// a program in it.
#[cfg(debug_assertions)]
pub fn stand_ins_out(folder: &Path) {
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    STAND_INS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|kept| *kept != folder);
}

#[cfg(debug_assertions)]
fn is_stand_in(place: &Path) -> bool {
    let named = std::env::var_os(STAND_INS_ENV).unwrap_or_default();
    let named = std::env::split_paths(&named)
        .filter(|folder| folder.is_absolute())
        .filter_map(|folder| std::fs::canonicalize(folder).ok());
    let here = STAND_INS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    here.into_iter()
        .chain(named)
        .any(|folder| place.starts_with(folder))
}

#[cfg(not(debug_assertions))]
const fn is_stand_in(_place: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests;
