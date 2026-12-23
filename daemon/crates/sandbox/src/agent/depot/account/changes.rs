//! What a configuration run changed, file by file, with the keys that run
//! commands (HUM-520 point 5).
//!
//! JSON and TOML files are walked key by key. Every other file, and one that
//! cannot be read or parsed, is listed as [`Unchecked`]: The list never says
//! anything about keys nobody looked at.
//!
//! What runs a command is told by the name of the key ([`runs_commands`]), by
//! two rules together: the adapter's list
//! ([`DepotRecipe::command_keys`](super::super::DepotRecipe::command_keys))
//! for names that do not say it, such as `awsAuthRefresh` or
//! `model_providers`, and the words in the name for all others. A list alone
//! would miss every key a vendor adds later; the words alone would miss the
//! names that say nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::super::adopt::hex;
use super::super::scratch::SCRATCH_CAP_BYTES;
use crate::disposable::escape;

/// The most changed key paths listed per file, beside those that run commands.
const KEYS_LISTED: usize = 50;

/// The most key paths that run commands listed per file; how many more there
/// are is counted.
const COMMANDS_LISTED: usize = 200;

/// The most bytes of paths and keys in one list. Both the status and the
/// terminal carry the list as a whole, and nobody reads more of it.
const LIST_BYTES: usize = 128 * 1024;

/// What one entry of the list costs beyond its text.
const ENTRY_BYTES: usize = 32;

/// The most characters shown of one name in a path.
const NAME_SHOWN: usize = 200;

/// How many levels below a key that runs commands the list names, so that it
/// says `mcp_servers.a.command` and not only `mcp_servers`.
const BELOW_COMMAND: usize = 2;

/// How deep a TOML document may nest, as in `serde_json`.
const DEPTH: usize = 128;

/// Parts of a name that mark it wherever they stand in it.
const COMMAND_PARTS: &[&str] = &["command", "hook", "mcp", "plugin"];

/// Words of a name that mark it. Only as a whole word: `script` also stands
/// in `description`.
const COMMAND_WORDS: &[&str] = &[
    "args",
    "argv",
    "bin",
    "binary",
    "cmd",
    "cmds",
    "env",
    "environment",
    "exec",
    "executable",
    "extension",
    "extensions",
    "formatter",
    "formatters",
    "handler",
    "handlers",
    "helper",
    "helpers",
    "interpreter",
    "launcher",
    "lsp",
    "marketplace",
    "marketplaces",
    "notifier",
    "notify",
    "package",
    "packages",
    "program",
    "programs",
    "script",
    "scripts",
    "shell",
    "wrapper",
];

/// How one file of the configuration changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// New in the run.
    Added,
    /// Other content.
    Changed,
    /// Gone in the run.
    Removed,
}

impl Change {
    /// The word of the protocol.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Changed => "changed",
            Self::Removed => "removed",
        }
    }
}

/// One changed file of a configuration run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigChange {
    /// The path relative to the configuration directory.
    pub path: String,
    /// How it changed.
    pub change: Change,
    /// The changed key paths of a JSON or TOML file, dotted, a name with a
    /// dot in quotes (`projects."/work/a.b".mcpServers`): those that run
    /// commands first, then at most 50 others.
    pub keys: Vec<String>,
    /// Those of them that run commands, by their names: a path that passes
    /// such a key, up to two levels below it.
    pub command_keys: Vec<String>,
    /// How many other changed keys were left out of `keys`.
    pub omitted: usize,
    /// How many keys that run commands were left out of `command_keys`,
    /// because the list is too long. A client says so.
    pub commands_omitted: usize,
    /// Why nobody looked for keys that run commands in this file; `keys` is
    /// then empty and says nothing about it.
    pub unchecked: Option<Unchecked>,
}

/// The changes of a configuration run, as a person is shown them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigChanges {
    /// The changed files, those that need a look first.
    pub files: Vec<ConfigChange>,
    /// What the list leaves out, because it is too long.
    pub omitted: Omitted,
    /// Stands for exactly these changes: a hash over every file of both
    /// sides. A consent names it, so that it holds for nothing else.
    pub id: String,
}

impl ConfigChanges {
    /// Whether nothing changed.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.files.is_empty() && self.omitted.files == 0
    }

    /// How many keys that run commands the listed files leave out.
    #[must_use]
    pub fn commands_left_out(&self) -> usize {
        self.files.iter().map(|file| file.commands_omitted).sum()
    }

    /// Whether the list lacks a key that runs a command, with its file or in
    /// a listed one. [`accept_config`](super::accept_config) refuses such
    /// changes, since nobody was shown all of them.
    #[must_use]
    pub fn hides_commands(&self) -> bool {
        self.omitted.command_files > 0 || self.commands_left_out() > 0
    }
}

/// The changed files a list leaves out, because it is too long.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Omitted {
    /// How many files.
    pub files: usize,
    /// How many of them hold keys that run commands. Nobody was told their
    /// names, so [`accept_config`](super::accept_config) refuses such changes.
    pub command_files: usize,
    /// How many keys that run commands those files hold.
    pub command_keys: usize,
    /// How many of the files nobody searched.
    pub unchecked: usize,
}

impl Omitted {
    fn count(&mut self, change: &ConfigChange) {
        let keys = change.command_keys.len() + change.commands_omitted;
        self.files += 1;
        self.command_files += usize::from(keys > 0);
        self.command_keys += keys;
        self.unchecked += usize::from(change.unchecked.is_some());
    }
}

/// Why a file was not searched for keys that run commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unchecked {
    /// Neither JSON nor TOML: Markdown, a script, another format.
    UnknownFormat,
    /// Named as JSON or TOML, but it cannot be parsed, for example because it
    /// is cut off.
    NotParsed,
    /// Its content could not be read, or it is above the cap of the copy.
    NotRead,
}

impl Unchecked {
    /// The word of the protocol.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownFormat => "unknown_format",
            Self::NotParsed => "not_parsed",
            Self::NotRead => "not_read",
        }
    }
}

/// Whether the key `name` runs a command or changes which one runs: it stands
/// in the adapter's `listed` keys, or a word in it says so. Marking one key
/// too many costs a look, missing one costs more, so a doubtful word marks.
fn runs_commands(name: &str, listed: &[&str]) -> bool {
    if listed.contains(&name) {
        return true;
    }
    let lower = name.to_lowercase();
    COMMAND_PARTS.iter().any(|part| lower.contains(part))
        || words(name).any(|word| COMMAND_WORDS.contains(&word.as_str()))
}

/// The words of a key name in lower case: `apiKeyHelper`, `api_key_helper`
/// and `API-KeyHelper` all give `api`, `key`, `helper`.
fn words(name: &str) -> impl Iterator<Item = String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words = vec![String::new()];
    for (at, ch) in chars.iter().enumerate() {
        let before = at.checked_sub(1).and_then(|at| chars.get(at));
        let after = chars.get(at + 1);
        let starts = ch.is_uppercase()
            && (before.is_some_and(|before| before.is_lowercase())
                || after.is_some_and(|after| after.is_lowercase()));
        if starts || !ch.is_alphabetic() {
            words.push(String::new());
        }
        if ch.is_alphabetic()
            && let Some(word) = words.last_mut()
        {
            word.extend(ch.to_lowercase());
        }
    }
    words.into_iter().filter(|word| !word.is_empty())
}

/// The text of a file or key name in the list. Control characters, invisible
/// ones and blanks other than the plain one are masked, and a backslash is
/// doubled, so that a name can neither write over the list nor look like
/// another one. A very long name is cut, with its length and a short hash.
fn shown(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars().take(NAME_SHOWN) {
        if ch == '\\' {
            out.push_str("\\\\");
        } else if is_hidden(ch) {
            let _ = write!(out, "\\u{{{:04x}}}", u32::from(ch));
        } else {
            out.push_str(&escape(ch.encode_utf8(&mut [0; 4])));
        }
    }
    let more = name.chars().count().saturating_sub(NAME_SHOWN);
    if more > 0 {
        let hash = hex(&Sha256::digest(name.as_bytes()));
        let hash = hash.get(..8).unwrap_or(&hash);
        let _ = write!(out, "\u{2026}[+{more} characters, #{hash}]");
    }
    out
}

/// What [`shown`] masks beyond the characters a text diff does: every blank
/// but the plain one, and characters without a shape of their own.
fn is_hidden(ch: char) -> bool {
    (ch.is_whitespace() && ch != ' ')
        || matches!(
            ch,
            '\u{AD}'
                | '\u{34F}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{17B4}'
                | '\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{2060}'..='\u{206F}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FFA0}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// `text`, already masked, in quotes.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\\\""))
}

/// A key as one part of a dotted path. A name that holds a character of the
/// path itself or a blank stands in quotes: `"a.b"` is one key, `a.b` are two.
fn key_name(name: &str) -> String {
    if !name.is_empty() && !name.contains(['.', '[', ']', '"', ' ']) {
        return shown(name);
    }
    quoted(&shown(name))
}

/// The path of a file in the list, in quotes when it holds a blank or a quote.
fn file_name(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .map(|part| match part {
            Component::Normal(name) => shown(&name.to_string_lossy()),
            other => shown(&other.as_os_str().to_string_lossy()),
        })
        .collect();
    let path = parts.join("/");
    if path.contains([' ', '"']) {
        quoted(&path)
    } else {
        path
    }
}

/// Files by their path relative to a directory; `None` for the content of
/// one that cannot be read.
type Files = BTreeMap<PathBuf, Option<Vec<u8>>>;

/// The files under `dir` with their bytes; what cannot be read is there
/// without them, a directory included.
fn files_of(dir: &Path) -> Files {
    fn walk(root: &Path, dir: &Path, out: &mut Files) {
        let mut add = |path: &Path, bytes: Option<Vec<u8>>| {
            let rel = path.strip_prefix(root).unwrap_or(path);
            out.insert(rel.to_path_buf(), bytes);
        };
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => return add(dir, None),
        };
        let mut below = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else {
                add(dir, None);
                continue;
            };
            let path = entry.path();
            match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => below.push(path),
                Ok(meta) if meta.is_file() && meta.len() <= SCRATCH_CAP_BYTES => {
                    add(&path, std::fs::read(&path).ok());
                }
                _ => add(&path, None),
            }
        }
        for path in below {
            walk(root, &path, out);
        }
    }
    let mut out = Files::new();
    walk(dir, dir, &mut out);
    out
}

/// The hash that stands for the changes between two sides, over every name
/// and every byte of both. A file that cannot be read counts with its inode,
/// size and time, so that another one in its place is another change.
fn id_of(sides: [(&Path, &Files); 2]) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::MetadataExt as _;

    let mut hash = Sha256::new();
    let mut part = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    for (dir, files) in sides {
        part(b"side");
        part(&(files.len() as u64).to_le_bytes());
        for (path, bytes) in files {
            part(path.as_os_str().as_bytes());
            if let Some(bytes) = bytes {
                part(b"read");
                part(bytes);
            } else {
                part(b"unread");
                if let Ok(meta) = std::fs::symlink_metadata(dir.join(path)) {
                    part(&meta.ino().to_le_bytes());
                    part(&meta.size().to_le_bytes());
                    part(&meta.mtime().to_le_bytes());
                    part(&meta.mtime_nsec().to_le_bytes());
                }
            }
        }
    }
    hex(&hash.finalize())
}

/// What changed from `before` to `after`, file by file: first the files with
/// keys that run commands, then broken and unreadable ones, then those of a
/// format nobody searches, then the others.
///
/// What a configuration run leaves out (`left`) is missing in `after` by
/// itself, so such a file of `before` is no change.
pub(super) fn diff(before: &Path, after: &Path, listed: &[&str], left: &[&Path]) -> ConfigChanges {
    let mut old = files_of(before);
    old.retain(|path, _| {
        let mut above = path.ancestors();
        !above.any(|path| left.iter().any(|left| super::left_out(left, path)))
    });
    let new = files_of(after);
    let id = id_of([(before, &old), (after, &new)]);
    let paths: BTreeSet<&PathBuf> = old.keys().chain(new.keys()).collect();
    let mut files = Vec::new();
    for path in paths {
        let (before, after) = (old.get(path), new.get(path));
        let change = match (before, after) {
            (None, _) => Change::Added,
            (_, None) => Change::Removed,
            // Two files that cannot be read may differ.
            (Some(Some(a)), Some(Some(b))) if a == b => continue,
            _ => Change::Changed,
        };
        let (keys, unchecked) = match key_diff(path, before, after, listed) {
            Ok(keys) => (keys, None),
            Err(why) => (KeyDiff::default(), Some(why)),
        };
        files.push(ConfigChange {
            path: file_name(path),
            change,
            keys: keys.command.iter().chain(&keys.other).cloned().collect(),
            command_keys: keys.command,
            omitted: keys.omitted,
            commands_omitted: keys.commands_omitted,
            unchecked,
        });
    }
    files.sort_by_key(|change| match change {
        ConfigChange { command_keys, .. } if !command_keys.is_empty() => 0,
        ConfigChange {
            unchecked: Some(Unchecked::NotParsed | Unchecked::NotRead),
            ..
        } => 1,
        ConfigChange {
            unchecked: Some(Unchecked::UnknownFormat),
            ..
        } => 2,
        ConfigChange {
            unchecked: None, ..
        } => 3,
    });
    let omitted = shorten(&mut files, LIST_BYTES);
    ConfigChanges { files, omitted, id }
}

/// Cuts the list to `room` bytes of text and counts what it lost.
///
/// Every file with keys that run commands gets its place with the first of
/// them before any file gets more: Many keys in one file must not push another
/// such file out of the list unnamed.
fn shorten(files: &mut Vec<ConfigChange>, mut room: usize) -> Omitted {
    let mut take = |bytes: usize| {
        let left = room.checked_sub(bytes);
        room = left.unwrap_or(room);
        left.is_some()
    };
    let cost = |text: &str| text.len() + ENTRY_BYTES;
    let mut omitted = Omitted::default();
    files.retain(|change| {
        // A key that runs commands stands in both lists.
        let fits = (change.command_keys.first())
            .is_none_or(|first| take(cost(&change.path) + 2 * cost(first)));
        if !fits {
            omitted.count(change);
        }
        fits
    });
    files.retain_mut(|change| {
        let commands = change.command_keys.len();
        if commands == 0 && !take(cost(&change.path)) {
            omitted.count(change);
            return false;
        }
        let more = (change.command_keys.iter().skip(1))
            .take_while(|key| take(2 * cost(key)))
            .count();
        let kept = commands.min(1) + more;
        let others = (change.keys.iter().skip(commands))
            .take_while(|key| take(cost(key)))
            .count();
        change.commands_omitted += commands - kept;
        change.omitted += change.keys.len() - commands - others;
        change.command_keys.truncate(kept);
        change.keys.truncate(commands + others);
        change.keys.drain(kept..commands);
        true
    });
    omitted
}

/// The changed keys of one file.
#[derive(Debug, Default)]
struct KeyDiff {
    /// Paths at or below a key that runs commands, at most
    /// [`COMMANDS_LISTED`].
    command: Vec<String>,
    /// Paths of that kind beyond them.
    commands_omitted: usize,
    /// The other changed paths, at most [`KEYS_LISTED`].
    other: Vec<String>,
    /// Other changed paths beyond them.
    omitted: usize,
}

/// The key paths that differ between two versions of the file `path`; `None`
/// stands for a side that is missing. The keys that run commands are found
/// over the whole document before anything is cut.
///
/// Only the new version has to be readable: Without the old one every key of
/// it counts as changed, so none is missed.
///
/// A file whose own name says that it runs commands, such as `hooks.json`,
/// counts like the value of such a key.
fn key_diff(
    path: &Path,
    before: Option<&Option<Vec<u8>>>,
    after: Option<&Option<Vec<u8>>>,
    listed: &[&str],
) -> Result<KeyDiff, Unchecked> {
    let nothing = || Value::Object(serde_json::Map::new());
    let side = |file: Option<&Option<Vec<u8>>>| match file {
        None => Ok(nothing()),
        Some(None) => Err(Unchecked::NotRead),
        Some(Some(bytes)) => document(path, bytes),
    };
    let (before, after) = match (side(before), after) {
        (before, Some(_)) => (before.unwrap_or_else(|_| nothing()), side(after)?),
        (before, None) => (before?, nothing()),
    };
    let mut keys = KeyDiff::default();
    let runs = path
        .file_stem()
        .is_some_and(|name| runs_commands(&name.to_string_lossy(), listed));
    if runs {
        name_commands(Some(&before), Some(&after), "", BELOW_COMMAND, &mut keys);
    } else {
        walk_keys(Some(&before), Some(&after), "", listed, &mut keys);
    }
    Ok(keys)
}

/// The document in the file `path`: TOML by its name, otherwise JSON, which
/// some agents also keep in files without that name.
fn document(path: &Path, bytes: &[u8]) -> Result<Value, Unchecked> {
    if bytes.trim_ascii().is_empty() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    let named = |wanted: &str| {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
    };
    if named("toml") {
        return std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| text.parse::<toml::Table>().ok())
            .and_then(|table| from_toml(toml::Value::Table(table), DEPTH))
            .ok_or(Unchecked::NotParsed);
    }
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .filter(|value| value.is_object() || value.is_array())
        .ok_or(if named("json") || named("jsonc") {
            Unchecked::NotParsed
        } else {
            Unchecked::UnknownFormat
        })
}

/// A TOML value as JSON, so that both formats are compared the same way;
/// `None` when it nests deeper than `depth`.
fn from_toml(value: toml::Value, depth: usize) -> Option<Value> {
    let below = depth.checked_sub(1)?;
    Some(match value {
        toml::Value::Table(table) => Value::Object(
            table
                .into_iter()
                .map(|(key, value)| Some((key, from_toml(value, below)?)))
                .collect::<Option<_>>()?,
        ),
        toml::Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| from_toml(item, below))
                .collect::<Option<_>>()?,
        ),
        toml::Value::String(text) => Value::String(text),
        toml::Value::Integer(number) => Value::from(number),
        toml::Value::Boolean(on) => Value::Bool(on),
        // A float may be `nan` or `inf`, which JSON has not.
        other @ (toml::Value::Float(_) | toml::Value::Datetime(_)) => {
            Value::String(other.to_string())
        }
    })
}

/// Whether a value holds something below it.
fn nested(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        _ => false,
    }
}

/// Whether a value can name no command: none at all, an empty one or a plain
/// number.
fn names_nothing(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Number(_)) => true,
        Some(Value::Object(_) | Value::Array(_)) => !nested(value),
        Some(Value::Bool(_) | Value::String(_)) => false,
    }
}

/// One entry directly below a value, on both sides.
struct Below<'a> {
    /// The name of the key; `None` for an entry of an array.
    key: Option<&'a str>,
    /// Its path.
    path: String,
    before: Option<&'a Value>,
    after: Option<&'a Value>,
}

/// The entries directly below `at` that differ. Both the keys and the array
/// entries of either side: where one side is missing or a scalar, the other
/// one stands against nothing.
fn below<'a>(before: Option<&'a Value>, after: Option<&'a Value>, at: &str) -> Vec<Below<'a>> {
    let mut out = Vec::new();
    let (a, b) = (
        before.and_then(Value::as_object),
        after.and_then(Value::as_object),
    );
    let keys: BTreeSet<&String> = (a.into_iter().chain(b))
        .flat_map(serde_json::Map::keys)
        .collect();
    for key in keys {
        let name = key_name(key);
        out.push(Below {
            key: Some(key),
            path: if at.is_empty() {
                name
            } else {
                format!("{at}.{name}")
            },
            before: a.and_then(|a| a.get(key)),
            after: b.and_then(|b| b.get(key)),
        });
    }
    let (a, b) = (
        before.and_then(Value::as_array),
        after.and_then(Value::as_array),
    );
    let len = a.map_or(0, Vec::len).max(b.map_or(0, Vec::len));
    for index in 0..len {
        out.push(Below {
            key: None,
            path: format!("{at}[{index}]"),
            before: a.and_then(|a| a.get(index)),
            after: b.and_then(|b| b.get(index)),
        });
    }
    out.retain(|entry| entry.before != entry.after);
    out
}

/// The changes from `before` to `after` below `at`. Wherever either side
/// holds something, the walk goes on into it: a key that runs commands is
/// found wherever it appears, also where an object replaced `null`.
fn walk_keys(
    before: Option<&Value>,
    after: Option<&Value>,
    at: &str,
    listed: &[&str],
    out: &mut KeyDiff,
) {
    if before == after {
        return;
    }
    if !nested(before) && !nested(after) {
        out.push_other(at);
        return;
    }
    for entry in below(before, after, at) {
        if entry.key.is_some_and(|key| runs_commands(key, listed)) {
            name_commands(entry.before, entry.after, &entry.path, BELOW_COMMAND, out);
        } else {
            walk_keys(entry.before, entry.after, &entry.path, listed, out);
        }
    }
}

/// The changes at `at`, which is a key that runs commands or lies below one,
/// named up to `depth` levels deeper. A value that names nothing, before and
/// after, is a change like any other: an agent that writes `"hooks": {}`
/// must not hide the one entry that matters.
fn name_commands(
    before: Option<&Value>,
    after: Option<&Value>,
    at: &str,
    depth: usize,
    out: &mut KeyDiff,
) {
    if before == after {
        return;
    }
    if names_nothing(before) && names_nothing(after) {
        out.push_other(at);
    } else if depth > 0 && (nested(before) || nested(after)) {
        for entry in below(before, after, at) {
            name_commands(entry.before, entry.after, &entry.path, depth - 1, out);
        }
    } else {
        out.push_command(at);
    }
}

impl KeyDiff {
    /// The document as a whole has no path: a change of its shape alone, such
    /// as `{}` to `[]`, names no key.
    fn push_other(&mut self, path: &str) {
        if path.is_empty() {
            return;
        }
        if self.other.len() < KEYS_LISTED {
            self.other.push(path.to_owned());
        } else {
            self.omitted += 1;
        }
    }

    fn push_command(&mut self, path: &str) {
        if self.command.len() < COMMANDS_LISTED {
            self.command.push(path.to_owned());
        } else {
            self.commands_omitted += 1;
        }
    }
}

#[cfg(test)]
mod tests;
