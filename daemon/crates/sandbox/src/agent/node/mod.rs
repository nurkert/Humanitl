//! Which Node.js a session starts an agent with, and which one the agent's
//! npm package asks for (GitHub #307).
//!
//! An agent that comes as an npm package runs on the Node.js of this
//! computer, and the package names the versions it runs on in its own
//! `engines.node`. Where the two do not go together, the agent ends in a
//! syntax error of its own that nobody can read. So Humanitl compares them:
//! before an install or update is taken over
//! ([`super::depot::node_gate`]), in the status and before a start of an
//! installed agent, and before a start of an agent installed on this
//! computer ([`host_finding`]).
//!
//! - **The rule is the package's own.** No table of versions stands here.
//!   What a package says is read as a range of version numbers and as
//!   nothing else ([`Range`]); a package that says nothing, or something
//!   this module does not read, holds nothing up.
//! - **The Node.js is measured, not guessed.** The `node` a session finds is
//!   looked up in the session's own search path, over the folders its
//!   sandbox sees ([`super::depot::host_programs::HostSearch`]), and asked
//!   for its version ([`SessionNode::measure`]): `node --version`, with an
//!   empty environment, a deadline and a bound on its answer.
//! - **Only a Node.js of the system is asked** (`node/host.rs`). A path an agent
//!   could have written to is never started on this computer
//!   ([`humanitl_config::host_program`]); what a session finds is then unknown
//!   and holds nothing up. Nothing of an isolated installation runs on this
//!   computer either.

use std::ffi::{OsStr, OsString};
use std::io::Read as _;
use std::os::fd::AsFd as _;
use std::path::{Component, Path, PathBuf};

use humanitl_core::diagnostics::codes::{AGENT_006, AGENT_024};
use humanitl_core::{Diagnostic, FixAction, Severity};

mod host;
pub mod range;

#[cfg(debug_assertions)]
#[doc(hidden)]
pub use self::host::tell_version;
use self::host::{Found, HostNode};
pub use self::range::{Range, Release};
use super::depot::adopt::{open_dir, read_small};
use super::depot::host_programs::HostSearch;
use super::{AgentContext, DEFAULT_SANDBOX_PATH, SandboxLookup, is_executable_file};

/// The program.
pub const NODE: &str = "node";

/// Where Node.js comes from; stands in the fix of `AGENT_006` and
/// `AGENT_024`.
pub const DOWNLOAD_URL: &str = "https://nodejs.org/en/download";

/// The largest `package.json` read; a larger one names no range.
pub(crate) const PACKAGE_JSON_CAP: u64 = 1024 * 1024;

/// The Node.js a session would start an agent with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionNode {
    /// Found, and it named its version.
    Found {
        /// The program on this computer.
        path: PathBuf,
        /// Its version.
        version: Release,
    },
    /// A session finds none.
    Missing {
        /// The search path of the session.
        searched: String,
    },
    /// Nothing is claimed: an agent could have written to the place, it could
    /// not be read, or the program named no version.
    Unknown,
}

impl SessionNode {
    /// Looks `node` up as a session finds it and asks it for its version.
    ///
    /// Blocking: may start a program of the system (`node/host.rs`).
    #[must_use]
    pub fn measure(search: &HostSearch) -> Self {
        let folders = std::env::split_paths(search.path());
        let work = Path::new(crate::profile::WORK_DST);
        match host::first(search.view(), work, folders, OsStr::new(NODE)) {
            Found::Program(path, node) => Self::of(path, &node),
            Found::Nothing => Self::Missing {
                searched: search.path().to_owned(),
            },
            Found::Unknown => Self::Unknown,
        }
    }

    fn of(path: PathBuf, node: &HostNode) -> Self {
        node.version()
            .map_or(Self::Unknown, |version| Self::Found { path, version })
    }
}

/// The range in `engines.node` of a `package.json`; `None` when it names
/// none this module reads.
#[must_use]
pub fn range_in(package_json: &[u8]) -> Option<Range> {
    let package: serde_json::Value = serde_json::from_slice(package_json).ok()?;
    Range::parse(package.pointer("/engines/node")?.as_str()?)
}

/// What a finding says about an agent.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Needs<'a> {
    /// The agent's name.
    pub(crate) name: &'a str,
    /// Its version, already checked for its form; `None` when unknown.
    pub(crate) version: Option<&'a str>,
    /// The Node.js its package asks for.
    pub(crate) range: &'a Range,
}

/// What follows from a Node.js that does not do, and what to do next.
#[derive(Debug, Clone)]
pub(crate) struct Outcome {
    /// What happened: `nothing was installed`.
    pub(crate) so: String,
    /// What to do once a fitting Node.js is there: `install pi again`.
    pub(crate) then: String,
    /// A release that runs with the Node.js that is there, and the command
    /// that brings it.
    pub(crate) older: Option<(String, String)>,
    /// Without one: the command that asks the registry for such a release.
    pub(crate) ask: Option<String>,
    /// How loud.
    pub(crate) severity: Severity,
}

/// `AGENT_024` when `node` is too old for `needs`, `AGENT_006` when there is
/// none; `None` when it does or nothing is known of it. `outcome` is asked
/// only for a finding.
pub(crate) fn finding(
    needs: &Needs<'_>,
    node: &SessionNode,
    outcome: impl FnOnce() -> Outcome,
) -> Option<Diagnostic> {
    let (code, there) = match node {
        SessionNode::Found { path, version } if needs.range.too_old(*version) => (
            AGENT_024,
            format!("this computer has {version} ({})", path.display()),
        ),
        SessionNode::Missing { searched } => (
            AGENT_006,
            format!("a session finds no Node.js on this computer (it looks in {searched})"),
        ),
        SessionNode::Found { .. } | SessionNode::Unknown => return None,
    };
    let outcome = outcome();
    let name = needs.name;
    let of_version = needs
        .version
        .map_or_else(String::new, |version| format!(" {version}"));
    let wanted = needs.range.words();
    let install_node = format!("install Node.js {wanted} {WHERE}, then {}", outcome.then);
    let (next, fix) = match outcome.older {
        Some((older, command)) => (
            format!(
                "take version {older}, the newest release of {name} that runs with this Node.js; \
                 to use{of_version}, {install_node}"
            ),
            FixAction::CopyCommand(command),
        ),
        None => (
            match outcome.ask.filter(|_| code == AGENT_024) {
                Some(command) => format!(
                    "{install_node}. Or run `{command}`: it looks for an older release that runs \
                     with this Node.js"
                ),
                None => install_node,
            },
            FixAction::OpenUrl(DOWNLOAD_URL.to_owned()),
        ),
    };
    Some(
        Diagnostic::builder(code, outcome.severity)
            .why(format!(
                "{name}{of_version} needs Node.js {wanted}, and {there}. {name} cannot start \
                 like this, so {}. Next step: {next}.",
                outcome.so
            ))
            .fix(fix)
            .build(),
    )
}

/// Where a Node.js has to lie for a session to see it.
const WHERE: &str = if cfg!(target_os = "macos") {
    "outside your home folder, for example with Homebrew"
} else {
    "for the whole computer, under /usr or /usr/local (the sandbox does not see one in your home \
     folder, where nvm puts it)"
};

/// `AGENT_024` for an agent installed on this computer: `command` starts a
/// script of an npm package on a Node.js that is too old for the package
/// (GitHub #307). Decided from the files a session would start; `None` for a
/// program that is no such script, and wherever something is unknown.
///
/// A missing Node.js is not said here: the adapter's own check names it with
/// more (`AGENT_006`).
///
/// Blocking: may start `node --version`.
#[must_use]
pub fn host_finding(ctx: &AgentContext, name: &str, command: &OsStr) -> Option<Diagnostic> {
    let script = started_script(ctx, command)?;
    let (path, node) = started_node(ctx, &interpreter(&script)?)?;
    let package = package_json_of(&script)?;
    let range = range_in(&package)?;
    let version = version_in(&package);
    finding(
        &Needs {
            name,
            version: version.as_deref(),
            range: &range,
        },
        &SessionNode::of(path, &node),
        || Outcome {
            so: "no session was started".to_owned(),
            then: "start the session again".to_owned(),
            older: None,
            ask: None,
            severity: Severity::Blocking,
        },
    )
}

/// The Node.js a session of `ctx` starts for the `#!` word `interpreter`,
/// when it is one of the system's.
fn started_node(ctx: &AgentContext, interpreter: &OsStr) -> Option<(PathBuf, HostNode)> {
    let named = Path::new(interpreter);
    let folders = if named.is_absolute() {
        vec![named.parent()?.to_path_buf()]
    } else {
        let path = ctx.sandbox_path.as_deref();
        std::env::split_paths(path.unwrap_or(OsStr::new(DEFAULT_SANDBOX_PATH))).collect()
    };
    let view = ctx.search_view();
    match host::first(&view, &ctx.work_dir_sandbox, folders, named.file_name()?) {
        Found::Program(path, node) => Some((path, node)),
        Found::Nothing | Found::Unknown => None,
    }
}

/// The Node.js the npm package of `script` asks for, if it says so.
pub(crate) fn range_of_script(script: &Path) -> Option<Range> {
    range_in(&package_json_of(script)?)
}

/// The version of an agent's program as its files name it: in the
/// `package.json` of its npm package, or as the name of the file itself, as
/// installers with one file per version leave it (`…/versions/2.1.90`).
/// Nothing is started.
pub(crate) fn version_in_files(program: &Path) -> Option<String> {
    package_json_of(program)
        .and_then(|package| version_in(&package))
        .or_else(|| {
            let real = std::fs::canonicalize(program).ok()?;
            Release::parse(real.file_name()?.to_str()?).map(|version| version.to_string())
        })
}

/// The version of a `package.json`, when it is a plain release.
fn version_in(package_json: &[u8]) -> Option<String> {
    let package: serde_json::Value = serde_json::from_slice(package_json).ok()?;
    Release::parse(package.get("version")?.as_str()?).map(|version| version.to_string())
}

/// The `package.json` of the npm package that holds `script`, its links
/// followed: `<…>/node_modules/<name>/` or `<…>/node_modules/@scope/<name>/`.
fn package_json_of(script: &Path) -> Option<Vec<u8>> {
    let real = std::fs::canonicalize(script).ok()?;
    let parts: Vec<Component<'_>> = real.components().collect();
    let modules = parts
        .iter()
        .rposition(|part| part.as_os_str() == "node_modules")?;
    let scoped = parts
        .get(modules + 1)?
        .as_os_str()
        .as_encoded_bytes()
        .starts_with(b"@");
    let end = modules + if scoped { 3 } else { 2 };
    let dir: PathBuf = parts.get(..end)?.iter().collect();
    let dir = open_dir(&dir).ok()?;
    read_small(dir.as_fd(), Path::new("package.json"), PACKAGE_JSON_CAP)
        .ok()
        .flatten()
}

/// How many bytes of a script are read to find its `#!` line.
const SHEBANG_LIMIT: u64 = 256;

/// The interpreter a script asks for in its `#!` line, if it is Node.js.
///
/// `#!/usr/bin/env node` gives `node` (looked up on the sandbox path),
/// `#!/usr/bin/env -S node --flag` the same, `#!/opt/node/bin/node` the
/// absolute path. Anything else, including a binary without `#!`, gives
/// `None`: this check is about Node, and the exec of other interpreters is
/// HUM-137's business.
pub(crate) fn interpreter(script: &Path) -> Option<OsString> {
    let mut head = Vec::new();
    std::fs::File::open(script)
        .ok()?
        .take(SHEBANG_LIMIT)
        .read_to_end(&mut head)
        .ok()?;
    let line = head.strip_prefix(b"#!")?;
    let line = line.split(|&b| b == b'\n').next()?;
    let line = std::str::from_utf8(line).ok()?;
    let mut words = line.split_whitespace();
    let interpreter = words.next()?;
    let is_node = |word: &str| {
        Path::new(word)
            .file_name()
            .is_some_and(|name| name == "node" || name == "nodejs")
    };
    if Path::new(interpreter).file_name() == Some(OsStr::new("env")) {
        // Skip the options of `env`, the value of `-u`/`-C`, and `NAME=value`
        // assignments; the first remaining word is the program.
        let mut program = None;
        while let Some(word) = words.next() {
            match word {
                "-u" | "--unset" | "-C" | "--chdir" => {
                    words.next();
                }
                // A cleared environment or an own `PATH` changes where `env`
                // looks for node; the sandbox PATH no longer answers that, so
                // the lookup stays undecided (`backlog/CONVENTIONS.md` 4.13).
                "-" | "--ignore-environment" => return None,
                _ if word.starts_with("PATH=") => return None,
                _ if word.starts_with('-')
                    && !word.starts_with("--")
                    && word[1..].contains('i') =>
                {
                    return None;
                }
                _ if word.starts_with('-') || word.contains('=') => {}
                _ => {
                    program = Some(word);
                    break;
                }
            }
        }
        let program = program?;
        return is_node(program).then(|| OsString::from(program));
    }
    is_node(interpreter).then(|| OsString::from(interpreter))
}

/// The file that starts in the sandbox for this command, on the host.
///
/// `None` when the command preflight has something to say about it, or when
/// the answer is unknown: then there is nothing to read a `#!` line from.
pub(crate) fn started_script(ctx: &AgentContext, command: &OsStr) -> Option<PathBuf> {
    let named = Path::new(command);
    if named.is_absolute() {
        return (ctx.reaches_program(named) && is_executable_file(named))
            .then(|| named.to_path_buf());
    }
    match ctx.look_up_in_sandbox_path(command) {
        SandboxLookup::Startable(host) => Some(host),
        SandboxLookup::NotExecutable(_) | SandboxLookup::Missing | SandboxLookup::Unknown => None,
    }
}
