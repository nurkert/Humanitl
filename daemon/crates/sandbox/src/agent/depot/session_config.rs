//! What the person stored in an agent's isolated installation, and the
//! session's copy of it, beside the files Humanitl manages (GitHub #303).
//!
//! An agent reads some of its configuration from exactly one file, so the
//! adapter lays its settings over the person's. [`read_stored`] hands the
//! adapter that file's content; what the adapter makes of it is its own
//! business. [`clear_target`] prepares the place of a managed file in the
//! session's copy, never in the installation.

use std::ffi::OsStr;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::{Component, Path, PathBuf};

use humanitl_core::diagnostics::codes::AGENT_013;
use humanitl_core::shell::shell_path;
use humanitl_core::{Diagnostic, FixAction, Severity};
use rustix::fs::{AtFlags, FileType};
use rustix::io::Errno;

use super::adopt;
use crate::agent::StoredFile;

/// The cap of a stored configuration file that is read for the adapter.
const STORED_CAP_BYTES: u64 = 1024 * 1024;

/// `AGENT_013` for a stored configuration file or directory of the person
/// that stands in the way. It never quotes the content, which may hold
/// secrets. The fix sets the entry aside and keeps it.
pub(crate) fn unusable_config(agent: &str, path: &Path, what: &str) -> Diagnostic {
    let from = shell_path(path);
    let to = shell_path(&free_name(path));
    Diagnostic::builder(AGENT_013, Severity::Blocking)
        .why(format!(
            "the stored configuration of {agent} cannot be used: {} {what}; correct it there, \
             or set it aside to start without it",
            path.display()
        ))
        .fix(FixAction::CopyCommand(format!("mv {from} {to}")))
        .build()
}

/// The first of `<path>.aside`, `<path>.aside-2`, ... that is not taken, so
/// the offered command never writes over a file set aside earlier.
fn free_name(path: &Path) -> PathBuf {
    let mut number = 1_u32;
    loop {
        let mut name = path.as_os_str().to_owned();
        name.push(".aside");
        if number > 1 {
            name.push(format!("-{number}"));
        }
        let name = PathBuf::from(name);
        if number == u32::MAX || std::fs::symlink_metadata(&name).is_err() {
            return name;
        }
        number += 1;
    }
}

/// The file `name` in `config_dir` of the installation, `None` when there is
/// none. A link is followed as far as it stays in the directory, the rule of
/// [`super::Depot::check`]; the place it leads to is then opened without
/// following any link, at most [`STORED_CAP_BYTES`].
///
/// # Errors
///
/// `AGENT_013` for a link that leads out or nowhere, something else than a
/// regular file, a file over the cap or one that cannot be read.
pub(crate) fn read_stored(
    agent: &str,
    config_dir: &Path,
    name: &'static str,
) -> Result<Option<StoredFile>, Diagnostic> {
    let path = config_dir.join(name);
    let bad = |what: &str| unusable_config(agent, &path, what);
    let io = |err: std::io::Error| bad(&format!("cannot be read ({err})"));
    match std::fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io(err)),
    }
    let root = config_dir.canonicalize().map_err(io)?;
    let real = path.canonicalize().map_err(io)?;
    let Ok(inside) = real.strip_prefix(&root) else {
        return Err(bad("is a link out of the isolated installation"));
    };
    let dir = adopt::open_dir(&root).map_err(|err| io(err.into()))?;
    let content = adopt::read_small(dir.as_fd(), inside, STORED_CAP_BYTES)
        .map_err(|what| bad(&format!("cannot be read: {what}")))?
        .ok_or_else(|| bad("disappeared while it was read"))?;
    Ok(Some(StoredFile {
        agent: agent.to_owned(),
        name,
        path,
        content: content.into(),
    }))
}

/// Prepares the place of a managed file at `rel` in the session's `copy`: a
/// link there goes, so the file is laid beside what it led to and not
/// through it. Nothing is followed. `installed` is the directory the copy was
/// made from, for the finding.
///
/// # Errors
///
/// `AGENT_013` for a link or something else than a directory on the way, and
/// for a directory or special file at the place itself.
pub(crate) fn clear_target(
    agent: &str,
    copy: &Path,
    installed: &Path,
    rel: &Path,
) -> Result<(), Diagnostic> {
    let mut dir: OwnedFd = match adopt::open_dir(copy) {
        Ok(dir) => dir,
        // A plan that only shows the session has no copy.
        Err(Errno::NOENT) => return Ok(()),
        Err(err) => return Err(unusable_config(agent, installed, &unprepared(err))),
    };
    let mut at = installed.to_path_buf();
    let mut parts = rel.components().peekable();
    while let Some(Component::Normal(name)) = parts.next() {
        at.push(name);
        if parts.peek().is_none() {
            return clear_leaf(&dir, name).map_err(|what| unusable_config(agent, &at, &what));
        }
        dir = match adopt::open_dir_at(dir.as_fd(), name) {
            Ok(next) => next,
            Err(Errno::NOENT) => return Ok(()),
            Err(Errno::LOOP | Errno::NOTDIR) => {
                return Err(unusable_config(
                    agent,
                    &at,
                    "is a link or no directory, and Humanitl lays a file of its own below it",
                ));
            }
            Err(err) => return Err(unusable_config(agent, &at, &unprepared(err))),
        };
    }
    Err(unusable_config(agent, &at, "is no place for a file"))
}

/// Removes a link at `name` in `dir`; a regular file may stay.
fn clear_leaf(dir: &OwnedFd, name: &OsStr) -> Result<(), String> {
    let stat = match rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => stat,
        Err(Errno::NOENT) => return Ok(()),
        Err(err) => return Err(unprepared(err)),
    };
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::RegularFile => Ok(()),
        FileType::Symlink => rustix::fs::unlinkat(dir, name, AtFlags::empty()).map_err(unprepared),
        _ => Err("is no regular file, and Humanitl lays a file of its own there".to_owned()),
    }
}

fn unprepared(err: Errno) -> String {
    format!("cannot be prepared for the session ({err})")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::os::unix::fs::symlink;

    use super::*;

    /// A relative link inside the directory is read through; one that leads
    /// out or nowhere, a directory, and a file over the cap are findings with
    /// the path and a fix, and no finding quotes the content.
    ///
    /// Mutation proof: without the look at the resolved place the link out
    /// is read and this turns red.
    #[test]
    fn a_stored_file_is_read_only_inside_the_installation() {
        let base = tempfile::tempdir().unwrap();
        let config = base.path().join("config");
        std::fs::create_dir_all(config.join("real")).unwrap();
        std::fs::write(config.join("real/a.toml"), "key = \"own\"").unwrap();
        std::fs::write(base.path().join("outside"), "host-secret").unwrap();
        let read = |name| read_stored("agent", &config, name);

        assert_eq!(read("a.toml").unwrap(), None);
        symlink("real/a.toml", config.join("a.toml")).unwrap();
        let stored = read("a.toml").unwrap().unwrap();
        assert_eq!(stored.content.as_slice(), b"key = \"own\"");
        assert!(!format!("{stored:?}").contains("own"), "{stored:?}");

        symlink("../outside", config.join("out")).unwrap();
        symlink("nowhere", config.join("dangling")).unwrap();
        let big = usize::try_from(STORED_CAP_BYTES).unwrap() + 1;
        std::fs::write(config.join("big"), vec![b'#'; big]).unwrap();
        for name in ["out", "dangling", "real", "big"] {
            let found = read(name).expect_err(name);
            assert_eq!(found.code, AGENT_013, "{name}");
            let path = config.join(name).display().to_string();
            assert!(found.why.contains(&path), "{}", found.why);
            assert!(!found.why.contains("host-secret"), "{}", found.why);
            assert!(
                matches!(&found.fix, Some(FixAction::CopyCommand(fix)) if fix.starts_with("mv ")),
                "{found:?}"
            );
        }
    }

    /// The fix never names a file that is there already, a dangling link
    /// included.
    #[test]
    fn a_file_set_aside_earlier_is_never_written_over() {
        let base = tempfile::tempdir().unwrap();
        let path = base.path().join("a.toml");
        let named = |name: &str| base.path().join(name);
        assert_eq!(free_name(&path), named("a.toml.aside"));
        std::fs::write(named("a.toml.aside"), "earlier").unwrap();
        symlink("nowhere", named("a.toml.aside-2")).unwrap();
        assert_eq!(free_name(&path), named("a.toml.aside-3"));
        let found = unusable_config("agent", &path, "is broken");
        assert!(
            matches!(&found.fix, Some(FixAction::CopyCommand(fix)) if fix.contains("a.toml.aside-3")),
            "{found:?}"
        );
    }

    /// The link at the place goes and its target stays; a link on the way
    /// and a directory at the place are refused with the path of the
    /// installation, and nothing outside the copy changes.
    ///
    /// Mutation proof: a `clear_leaf` that keeps the link, or a walk that
    /// follows one, turns this red.
    #[test]
    fn a_link_at_a_managed_place_goes_and_one_on_the_way_is_refused() {
        let base = tempfile::tempdir().unwrap();
        let copy = base.path().join("copy");
        std::fs::create_dir_all(copy.join("real/x")).unwrap();
        std::fs::write(copy.join("own.toml"), "own").unwrap();
        symlink("own.toml", copy.join("config.toml")).unwrap();
        symlink("real", copy.join("skills")).unwrap();
        let installed = Path::new("/installed/config");
        let clear = |rel: &str| clear_target("agent", &copy, installed, Path::new(rel));

        clear("config.toml").unwrap();
        assert!(std::fs::symlink_metadata(copy.join("config.toml")).is_err());
        assert_eq!(std::fs::read(copy.join("own.toml")).unwrap(), b"own");
        clear("own.toml").unwrap();
        clear("missing/x").unwrap();
        for (rel, named) in [
            ("skills/x/SKILL.md", "/installed/config/skills"),
            ("own.toml/x", "/installed/config/own.toml"),
            ("real/x", "/installed/config/real/x"),
        ] {
            let found = clear(rel).expect_err(rel);
            assert_eq!(found.code, AGENT_013);
            assert!(found.why.contains(&format!("{named} ")), "{}", found.why);
        }
        assert!(copy.join("skills").is_symlink());
        clear_target(
            "agent",
            &base.path().join("none"),
            installed,
            Path::new("x"),
        )
        .unwrap();
    }
}
