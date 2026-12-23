//! Which programs of this computer Humanitl starts itself.
//!
//! Humanitl reads what it can from files and starts little outside a sandbox.
//! What it starts there is named by a search path, a setting or a `#!` line,
//! and such words lead to files of very different owners. This module says
//! what counts, in one place for the background service and the command line:
//!
//! - [`HostProgram`] is a program only root can change: **the file and every
//!   folder above it, all links resolved, belong to root, and neither group
//!   nor others may write to them.** Between that look and the start only
//!   root could put another file there, so no descriptor has to be held. An
//!   agent and a Node.js are started as nothing else, in no session, just to
//!   learn their version; for any other file the version is read from files or
//!   stays unknown.
//! - A tool of the system the background service works with follows the rule
//!   of [`crate::system_tool`].
//!
//! Two systems need a word more:
//!
//! - **The hardened service under Linux.** The unit of the background
//!   service has `PrivateUsers=yes`; in it root is not mapped, and its files
//!   appear as the kernel's overflow account, like those of every other
//!   foreign account. Whether root owns them cannot be told there. That the
//!   person's own account does not is certain, and that is the account an
//!   agent writes with. There the rule holds only below `/usr`, which
//!   belongs to the system's packages and to its administrator.
//! - **Homebrew under macOS** installs as the person. Below its two prefixes
//!   (`/opt/homebrew` and `/usr/local`) the person's own files count too, unless they lie in the
//!   project folder or in a folder the sandbox may write to. A caller that
//!   does not know these folders gets root's files only ([`Writable`]).

use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rustix::fs::{Access, access};

/// The prefixes of Homebrew.
const HOMEBREW: &[&str] = if cfg!(target_os = "macos") {
    &["/opt/homebrew", "/usr/local"]
} else {
    &[]
};

/// The group `admin` of macOS, which Homebrew lets write to its folders. Its
/// members are the administrators of the computer.
const ADMIN_GROUP: u32 = 80;

/// Where files of an account without a name count as the system's
/// (`PrivateUsers=yes`).
const SYSTEM_TREE: &str = "/usr";

/// Who owns a file and who may write to it.
#[derive(Debug, Clone, Copy)]
struct Rights {
    uid: u32,
    gid: u32,
    mode: u32,
}

impl Rights {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        Some(Self {
            uid: meta.uid(),
            gid: meta.gid(),
            mode: meta.mode(),
        })
    }
}

/// The accounts whose files may be started.
#[derive(Debug, Clone, Copy)]
struct Owners {
    /// The number root's files carry for this process.
    root: u32,
    /// The only tree in which that number counts; `None`: everywhere.
    only_below: Option<&'static str>,
    /// This process, whose files count below `homebrew`.
    me: u32,
    homebrew: &'static [&'static str],
}

impl Owners {
    /// `None` when root cannot be told from the account an agent writes
    /// with: nothing is started then.
    fn of_this_process() -> Option<Self> {
        static OWNERS: OnceLock<Option<Owners>> = OnceLock::new();
        *OWNERS.get_or_init(|| {
            let me = rustix::process::geteuid().as_raw();
            if cfg!(target_os = "linux") {
                Self::on_linux(
                    me,
                    &std::fs::read_to_string("/proc/self/uid_map").ok()?,
                    std::fs::read_to_string("/proc/sys/kernel/overflowuid")
                        .ok()?
                        .trim()
                        .parse()
                        .ok()?,
                )
            } else {
                (me != 0).then_some(Self {
                    root: 0,
                    only_below: None,
                    me,
                    homebrew: HOMEBREW,
                })
            }
        })
    }

    /// From the account map of this process. As root itself, or as the
    /// overflow account, it cannot tell its own files from root's.
    fn on_linux(me: u32, uid_map: &str, overflow: u32) -> Option<Self> {
        if uid_map.trim().is_empty() {
            return None;
        }
        let root_is_mapped = uid_map
            .lines()
            .any(|line| line.split_whitespace().next() == Some("0"));
        let (root, only_below) = if root_is_mapped {
            (0, None)
        } else {
            (overflow, Some(SYSTEM_TREE))
        };
        (me != root).then_some(Self {
            root,
            only_below,
            me,
            homebrew: &[],
        })
    }

    /// Homebrew's files count only for a caller that knows where a sandbox
    /// writes.
    const fn knowing(self, writable: Writable<'_>) -> Self {
        match writable {
            Writable::Only(_) => self,
            Writable::Unknown => Self {
                homebrew: &[],
                ..self
            },
        }
    }

    /// Whether only root (and below Homebrew's prefixes the person) can
    /// change what lies at `real`, a path without links. `writable` are the
    /// folders a sandbox may write to.
    fn alone_write(
        &self,
        real: &Path,
        writable: &[PathBuf],
        rights: impl Fn(&Path) -> Option<Rights>,
    ) -> bool {
        if self.only_below.is_some_and(|tree| !real.starts_with(tree)) {
            return false;
        }
        let homebrew = self
            .homebrew
            .iter()
            .find(|prefix| real.starts_with(prefix))
            .filter(|_| !writable.iter().any(|tree| real.starts_with(tree)));
        real.ancestors().all(|part| {
            rights(part).is_some_and(|rights| {
                let roots = rights.uid == self.root && rights.mode & 0o022 == 0;
                let homebrews = homebrew.is_some_and(|prefix| {
                    part.starts_with(prefix)
                        && (rights.uid == self.root || rights.uid == self.me)
                        && rights.mode & 0o002 == 0
                        && (rights.mode & 0o020 == 0 || rights.gid == ADMIN_GROUP)
                });
                roots || homebrews
            })
        })
    }
}

/// Which folders a sandbox may write to, as far as the caller knows.
#[derive(Debug, Clone, Copy)]
pub enum Writable<'a> {
    /// These, and no others.
    Only(&'a [PathBuf]),
    /// Any folder of the person may be one.
    Unknown,
}

/// `path` without links, when only root can change what lies there.
#[must_use]
pub fn settled(path: &Path, writable: Writable<'_>) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    let trees: Vec<PathBuf> = match writable {
        Writable::Only(trees) => trees
            .iter()
            .map(|tree| std::fs::canonicalize(tree).unwrap_or_else(|_| tree.clone()))
            .collect(),
        Writable::Unknown => Vec::new(),
    };
    Owners::of_this_process()?
        .knowing(writable)
        .alone_write(&real, &trees, Rights::of)
        .then_some(real)
}

/// A program of this computer that only root can change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostProgram(PathBuf);

impl HostProgram {
    /// The program at `path`, when the rule of this module lets it start.
    #[must_use]
    pub fn at(path: &Path, writable: Writable<'_>) -> Option<Self> {
        settled(path, writable)
            .filter(|real| is_executable_file(real))
            .map(Self)
    }

    /// The checked file, its links resolved.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// A call of it, with nothing of this process in its environment and in
    /// the root folder, so that it finds no file of a project by accident.
    #[must_use]
    pub fn command(&self) -> std::process::Command {
        let mut command = std::process::Command::new(&self.0);
        command.env_clear().current_dir("/");
        command
    }
}

/// Whether a regular file lies at `path` that this process may execute.
pub(crate) fn is_executable_file(path: &Path) -> bool {
    path.is_file() && access(path, Access::EXEC_OK).is_ok()
}

#[cfg(test)]
mod tests;
