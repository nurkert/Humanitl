//! The one place that starts `node --version` on this computer (GitHub #307).
//!
//! A session's search path and a script's `#!` line are words an agent may
//! have written, and so may the file they lead to be. So the only thing
//! [`HostNode::version`] starts is a [`HostNode`], and one exists only for a
//! [`HostProgram`]: a file only root can change, or Homebrew's under macOS
//! outside every folder a sandbox writes to ([`humanitl_config::host_program`]).
//!
//! Everything else is unknown. It is never started, and it never stops an
//! install or a session.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use humanitl_config::host_program::{HostProgram, Writable, settled};

use super::super::{Reach, SandboxLookup, SandboxView};
use super::Release;

/// How long `node --version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// How much of its answer is read; a program that says more names no
/// version.
const ANSWER_CAP: u64 = 4 * 1024;

/// How long an answer counts, also the one that there is none: a `node`
/// that hangs costs its deadline once in this time, not on every look.
const ANSWER_FOR: Duration = Duration::from_secs(60);

/// A Node.js of this computer that may be asked for its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HostNode(Asked);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    /// A program only root can change.
    Program(HostProgram),
    /// The answer a test gave ([`tell_version`]); nothing is started.
    Told(Option<Release>),
}

impl HostNode {
    /// The program at `path`, when it is a [`HostProgram`].
    /// It has to be called like Node.js as well, whatever link led to it.
    fn at(path: &Path, writable: &[PathBuf]) -> Option<Self> {
        if let Some(told) = told(path) {
            return Some(Self(Asked::Told(told)));
        }
        let program = HostProgram::at(path, Writable::Only(writable))?;
        let is_node = program
            .path()
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"node"));
        is_node.then_some(Self(Asked::Program(program)))
    }

    /// The version it names, from memory while its file is unchanged and the
    /// answer is young.
    ///
    /// Blocking: may start `node --version`.
    pub(super) fn version(&self) -> Option<Release> {
        static ANSWERS: Mutex<Option<Answers>> = Mutex::new(None);
        let node = match &self.0 {
            Asked::Told(version) => return *version,
            Asked::Program(node) => node,
        };
        let file = node.path();
        let state = FileState::of(file)?;
        let known = ANSWERS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(Answers::default)
            .known(file, state, Instant::now());
        if let Some(answer) = known {
            return answer;
        }
        let answer = ask(node);
        ANSWERS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(Answers::default)
            .keep(file, state, answer, Instant::now());
        answer
    }
}

/// `node --version`, with nothing of this process in its environment. Only
/// [`HostNode::version`] calls it.
fn ask(node: &HostProgram) -> Option<Release> {
    let mut command = node.command();
    command.arg("--version");
    answer_of(command, VERSION_TIMEOUT)
}

/// The version `command` prints as its whole answer.
fn answer_of(command: std::process::Command, timeout: Duration) -> Option<Release> {
    let output = crate::user_unit::run_capped(command, timeout, ANSWER_CAP).ok()?;
    let whole = u64::try_from(output.stdout.len()).is_ok_and(|read| read < ANSWER_CAP);
    if !output.status.success() || !whole {
        return None;
    }
    Release::parse(std::str::from_utf8(&output.stdout).ok()?.trim())
}

/// What a program file was when it was asked: a changed file is asked again.
/// The time of the last change of its entry is part of it, which nobody can
/// set back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileState {
    file: (u64, u64, u64),
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileState {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Self {
            file: (meta.dev(), meta.ino(), meta.size()),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }
}

/// What each `node` answered, and when.
#[derive(Debug, Default)]
struct Answers(HashMap<PathBuf, (FileState, Option<Release>, Instant)>);

/// What is remembered of a program: nothing, or its answer, which may be
/// that it named no version.
type Remembered = Option<Option<Release>>;

impl Answers {
    fn known(&self, node: &Path, state: FileState, now: Instant) -> Remembered {
        self.0
            .get(node)
            .filter(|(then, _, at)| {
                *then == state && now.saturating_duration_since(*at) < ANSWER_FOR
            })
            .map(|(_, answer, _)| *answer)
    }

    fn keep(&mut self, node: &Path, state: FileState, answer: Option<Release>, now: Instant) {
        self.0.insert(node.to_path_buf(), (state, answer, now));
    }
}

/// What a session finds under a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Found {
    /// This program, at this path of this computer.
    Program(PathBuf, HostNode),
    /// No folder of the search path holds one.
    Nothing,
    /// Not known.
    Unknown,
}

/// The first `name` in `folders`, paths of the sandbox behind `view`, with
/// the project folder at `work`.
///
/// The answer is unknown as soon as a folder comes up in which a session may
/// find another file than this computer shows, or one an agent put there: an
/// empty or relative entry and one below `work` lead into the project, and a
/// folder that is not mounted or lies under a temporary one is the session's
/// own. Any other folder that holds a `name` has to pass the rule of a
/// [`HostProgram`] itself. One that can be read and holds none decides nothing,
/// whoever may write to it: older Debian systems search `/usr/local/bin`,
/// open to the group `staff`, before `/usr/bin`.
pub(super) fn first(
    view: &SandboxView,
    work: &Path,
    folders: impl IntoIterator<Item = PathBuf>,
    name: &OsStr,
) -> Found {
    for folder in folders {
        let plain = crate::profile::normalize(&folder);
        if !folder.is_absolute()
            || plain.starts_with(work)
            || plain.starts_with(crate::profile::WORK_DST)
        {
            return Found::Unknown;
        }
        match view.resolve(&folder) {
            Reach::Absent if view.shows_that_there_is_no(&folder) => continue,
            Reach::Host(host) if in_told_folder(&host) => {}
            Reach::Host(host) if settled(&host, Writable::Only(&view.writable)).is_some() => {}
            Reach::Host(host) if holds_no(&host, name) => continue,
            Reach::Host(_) | Reach::Absent | Reach::Unknown => return Found::Unknown,
        }
        match view.look_up(&folder.join(name)) {
            SandboxLookup::Startable(path) => {
                return HostNode::at(&path, &view.writable)
                    .map_or(Found::Unknown, |node| Found::Program(path, node));
            }
            SandboxLookup::Unknown => return Found::Unknown,
            SandboxLookup::NotExecutable(_) | SandboxLookup::Missing => {}
        }
    }
    Found::Nothing
}

/// Whether `folder` can be read and has no entry `name`, not even a link that
/// leads nowhere.
fn holds_no(folder: &Path, name: &OsStr) -> bool {
    std::fs::read_dir(folder).is_ok()
        && std::fs::symlink_metadata(folder.join(name))
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

/// The answers tests gave ([`tell_version`]).
#[cfg(debug_assertions)]
static TOLD: Mutex<Option<HashMap<PathBuf, Option<Release>>>> = Mutex::new(None);

/// For tests of this workspace only: the `node` at `path` counts as one of
/// the system's that answers `version` (`None`: no version), and its folder
/// as one of the system's. Nothing is started for it, so this opens no way
/// to run a file; a build for release does not have it, and
/// `tests/node_tell_version.rs` holds every caller to a test.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn tell_version(path: &Path, version: Option<&str>) {
    let folder = path.parent().unwrap_or(path);
    let real = std::fs::canonicalize(folder)
        .unwrap_or_else(|_| folder.to_path_buf())
        .join(path.file_name().unwrap_or_default());
    TOLD.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(HashMap::new)
        .insert(real, version.and_then(Release::parse));
}

#[cfg(debug_assertions)]
fn told(path: &Path) -> Remembered {
    let real = std::fs::canonicalize(path).ok()?;
    TOLD.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()?
        .get(&real)
        .copied()
}

#[cfg(not(debug_assertions))]
const fn told(_: &Path) -> Remembered {
    None
}

#[cfg(debug_assertions)]
fn in_told_folder(folder: &Path) -> bool {
    let Ok(real) = std::fs::canonicalize(folder) else {
        return false;
    };
    TOLD.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|told| told.keys().any(|node| node.parent() == Some(&real)))
}

#[cfg(not(debug_assertions))]
const fn in_told_folder(_: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests;
