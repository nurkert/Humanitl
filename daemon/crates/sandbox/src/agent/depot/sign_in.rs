//! A sign-in that ends in one token the background service keeps
//! (GitHub #191, ADR-0023 amendment).
//!
//! Some agents can sign in with a credential made for machines: Claude
//! Code's `claude setup-token` prints a token valid for a year and saves it
//! nowhere ([`super::recipe::CLAUDE_SETUP_TOKEN`]). Such a sign-in is no
//! file that goes back from a session, but one secret string, kept like
//! the API key Humanitl already keeps:
//!
//! - **Taken from the run's output.** The login run prints the token in its
//!   terminal. [`TokenCatcher`] sits between the run and every reader of
//!   its output: it recognises a token of the declared form
//!   ([`TokenSignIn`]), keeps it in memory that is wiped when dropped, and
//!   passes the output on with the token masked from the first character
//!   after the prefix. Whoever reads after it (the terminal, its ring, the
//!   reader of the login URLs) never sees the token.
//! - **Exactly one.** A run that printed no token, two different ones or one
//!   out of its form stores nothing ([`Caught::token`]); the login answers
//!   `AGENT_014` with the cause and never with the text.
//! - **Kept in the keyring.** [`keep`] stores it under a name of its own
//!   ([`key_name`]) in the system keyring, or the `0600` file where there is
//!   none, through the same [`KeyStore`] as every key. Beside the depots
//!   lies only a record with the reference and the time it was stored
//!   ([`SignInRecord`]); the token stands in no configuration file.
//! - **Handed to a session** by the background service as a sandbox file
//!   from a memfd, moved into the agent's variable by the adapter's launcher
//!   (`crate::agent::claude`). Which credential a session gets is one rule
//!   ([`crate::AgentAdapter::takes_sign_in`]).
//! - **Valid for a year.** [`SignInState`] counts the vendor's validity from
//!   the day the token was stored and names it [`WARN_DAYS`] days before it
//!   runs out. The token itself carries no date Humanitl reads.
//!
//! **Cut tokens.** The login run's terminal is wide enough for any token of
//! the form, and its size is fixed, so an agent that wraps at the width of
//! its terminal does not wrap a token. Should one still come split, the
//! catcher does not end it at the split: a colour sequence inside the token
//! passes and the token goes on; after a line break (with blanks to indent
//! the next line) or any other control sequence, the body bytes that follow
//! are masked as well, and the token counts as interrupted and is never
//! stored, because it may be cut or joined with other text (`AGENT_014`
//! says so and how to go on). Only an empty line or a byte that is no part
//! of a token ends it whole. So a token printed on its own line followed by
//! a line of text directly below is refused as well; the masking never
//! stops early.
//!
//! **What the mask does not reach.** A bit of output that could be the start
//! of the prefix is held back until the next bytes decide it, or until the
//! output was quiet for a moment ([`TokenCatcher::flush_held`]): a prefix
//! interrupted by such a pause is not recognised, and the rest of the token
//! after it is shown and not stored. A control sequence inside the prefix
//! itself is not looked through.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use humanitl_config::Paths;
use humanitl_config::secret::{ApiKey, KeyRef, KeyStore};
use humanitl_core::diagnostics::codes::{AGENT_014, CONFIG_030};
use humanitl_core::{Diagnostic, FixAction, Severity};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::recipe::TokenSignIn;

/// How many days before the end of its validity the status names it.
pub const WARN_DAYS: u64 = 30;

/// What stands in the terminal for each character of a token after its
/// prefix.
pub const MASK_CHAR: &str = "•";

/// The folder of the records beside the depots: `agents/.sign-in/`.
const RECORD_DIR: &str = ".sign-in";

/// Seconds of a day.
const DAY_SECS: u64 = 24 * 60 * 60;

/// The most different tokens the catcher keeps; one more is as good as
/// two.
const MAX_KEPT: usize = 2;

/// Recognises the token of a sign-in in a run's output and masks it on its
/// way to the terminal.
///
/// Feed every chunk through [`TokenCatcher::push`] and pass on what it
/// returns; after a quiet moment [`TokenCatcher::flush_held`] lets a held
/// start of the prefix go; at the end of the run [`TokenCatcher::finish`]
/// returns the bytes it still held and what it caught.
pub struct TokenCatcher {
    form: TokenSignIn,
    /// Bytes that are a proper start of the prefix, held back.
    held: Vec<u8>,
    /// The token being read, from its first byte after the prefix.
    reading: Option<Reading>,
    caught: Caught,
}

/// A token being read.
struct Reading {
    /// The part after the prefix, as far as read.
    body: Zeroizing<Vec<u8>>,
    /// Where the reader stands.
    at: Within,
    /// A line break or a control sequence that is not a colour lay between
    /// two pieces of the body: the token may be cut or joined with other
    /// text, so it is never stored.
    interrupted: bool,
    /// The last control sequence was not a colour; the next body byte makes
    /// the token [`Reading::interrupted`].
    after_control: bool,
}

/// Where the reader of a token stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Within {
    /// In the body: a body byte goes on, a control byte or a line break
    /// does not end it yet.
    Body,
    /// Inside a control sequence (`ESC …`), passed through as it is; with
    /// the line break it began after, if any.
    Control(Sequence, Option<Break>),
    /// After a line break, before the next byte that decides: blanks and
    /// control sequences pass, a body byte continues the token (and makes it
    /// interrupted), a second line break or anything else ends it.
    Break(Break),
}

/// The part of a control sequence read so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sequence {
    /// `ESC` alone.
    Escape,
    /// `ESC [` and its parameters, with their count.
    Csi(u16),
    /// `ESC ]` up to `BEL` or `ESC \`, with its length.
    Osc(u16),
    /// `ESC` inside an OSC: `\` ends it.
    OscEscape(u16),
}

/// The line breaks seen after the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Break {
    /// How many: `\r\n` counts as one, so does `\r` or `\n` alone.
    lines: u8,
    /// Whether the last byte was `\r`, whose `\n` belongs to the same break.
    after_cr: bool,
}

/// The longest control sequence read as one; a longer one is taken as ended.
const MAX_SEQUENCE: u16 = 256;

/// `ESC`.
const ESC: u8 = 0x1b;

/// `BEL`, which ends an OSC.
const BEL: u8 = 0x07;

impl std::fmt::Debug for TokenCatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenCatcher")
            .field("prefix", &self.form.prefix)
            .field("reading", &self.reading.is_some())
            .field("caught", &self.caught)
            .finish_non_exhaustive()
    }
}

/// What a run printed of tokens.
#[derive(Default)]
pub struct Caught {
    /// The different tokens of the declared form, at most [`MAX_KEPT`].
    tokens: Vec<Zeroizing<String>>,
    /// How many strings began with the prefix and were out of the form.
    malformed: usize,
    /// How many tokens came interrupted by a line break or a control
    /// sequence, so that they may be cut.
    interrupted: usize,
}

impl std::fmt::Debug for Caught {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Caught")
            .field("tokens", &self.tokens.len())
            .field("malformed", &self.malformed)
            .field("interrupted", &self.interrupted)
            .finish()
    }
}

impl Caught {
    /// The one token, or why there is none to store. The reason names
    /// counts and the form, never a token.
    ///
    /// # Errors
    ///
    /// `AGENT_014` whose `why` is the cause: a token that came interrupted,
    /// no token, two different tokens, or one out of its form.
    pub fn token(&self, form: &TokenSignIn) -> Result<ApiKey, Diagnostic> {
        let cause = |why: String| {
            Diagnostic::builder(AGENT_014, Severity::Error)
                .why(why)
                .build()
        };
        if self.interrupted > 0 {
            return Err(cause(
                "the token the sign-in printed came interrupted by a line break or a terminal \
                 control sequence, so it may be cut, and nothing was stored; sign in again, or \
                 store an access key instead (humanitl agents key set)"
                    .to_owned(),
            ));
        }
        if self.malformed > 0 {
            return Err(cause(format!(
                "the sign-in printed a string that starts like a token ({}) but is not one: it \
                 needs {} to {} letters, digits, - or _ after that prefix",
                form.prefix, form.min_body, form.max_body
            )));
        }
        match self.tokens.as_slice() {
            [] => Err(cause(format!(
                "the sign-in printed no token starting with {}",
                form.prefix
            ))),
            [token] => ApiKey::new(token).map_err(|_| {
                cause(format!(
                    "the token the sign-in printed is not one the keyring takes ({} to {} characters \
                     after {})",
                    form.min_body, form.max_body, form.prefix
                ))
            }),
            _ => Err(cause(
                "the sign-in printed two different tokens, and Humanitl does not guess which one is \
                 meant"
                    .to_owned(),
            )),
        }
    }

    /// How many different tokens of the form were seen; for tests.
    #[must_use]
    pub fn count(&self) -> usize {
        self.tokens.len()
    }
}

impl TokenCatcher {
    /// A catcher for tokens of `form`.
    #[must_use]
    pub fn new(form: TokenSignIn) -> Self {
        Self {
            form,
            held: Vec::new(),
            reading: None,
            caught: Caught::default(),
        }
    }

    /// Takes the next bytes of the output and returns what may go on: the
    /// same bytes with every token masked after its prefix, without a
    /// possible start of the prefix at the end, which waits for the next
    /// bytes.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(chunk.len());
        for &byte in chunk {
            self.step(byte, &mut out);
        }
        out
    }

    /// The held start of the prefix, after the output was quiet for a
    /// moment: a prompt that ends in `s` or `sk-` is shown, not kept back.
    /// A start of the prefix without a body is no secret. Inside a token
    /// nothing is held, so nothing comes back.
    pub fn flush_held(&mut self) -> Vec<u8> {
        if self.reading.is_some() {
            return Vec::new();
        }
        std::mem::take(&mut self.held)
    }

    /// The end of the output: the bytes still held back, and what the run
    /// printed of tokens.
    #[must_use]
    pub fn finish(mut self) -> (Vec<u8>, Caught) {
        self.close_token();
        let rest = std::mem::take(&mut self.held);
        (rest, self.caught)
    }

    fn step(&mut self, byte: u8, out: &mut Vec<u8>) {
        if self.reading.is_some() {
            if self.within_token(byte, out) {
                return;
            }
            self.close_token();
        }
        let prefix = self.form.prefix.as_bytes();
        self.held.push(byte);
        // The longest end of what is held that can still become the prefix
        // stays; everything before it goes out as it came.
        while !self.held.is_empty() && !prefix.starts_with(&self.held) {
            out.push(self.held.remove(0));
        }
        if self.held.as_slice() == prefix {
            out.extend_from_slice(prefix);
            self.held.clear();
            self.reading = Some(Reading {
                body: Zeroizing::new(Vec::new()),
                at: Within::Body,
                interrupted: false,
                after_control: false,
            });
        }
    }

    /// One byte while a token is read; `false` when it ends the token and
    /// is to be read as ordinary output.
    fn within_token(&mut self, byte: u8, out: &mut Vec<u8>) -> bool {
        let Some(reading) = self.reading.as_mut() else {
            return false;
        };
        match reading.at {
            Within::Body => {
                if TokenSignIn::body_byte(byte) {
                    reading.take_body(byte, out);
                } else if byte == ESC {
                    out.push(byte);
                    reading.at = Within::Control(Sequence::Escape, None);
                } else if byte == b'\r' || byte == b'\n' {
                    out.push(byte);
                    reading.at = Within::Break(Break {
                        lines: 1,
                        after_cr: byte == b'\r',
                    });
                } else {
                    return false;
                }
            }
            Within::Control(sequence, after) => {
                out.push(byte);
                reading.control(sequence, after, byte);
            }
            Within::Break(seen) => {
                if TokenSignIn::body_byte(byte) {
                    // What follows a line break may be the rest of a wrapped
                    // token or the next line's text: masked either way, and
                    // the token is never stored.
                    reading.interrupted = true;
                    reading.at = Within::Body;
                    reading.take_body(byte, out);
                } else if byte == b' ' || byte == b'\t' {
                    out.push(byte);
                    reading.at = Within::Break(Break {
                        after_cr: false,
                        ..seen
                    });
                } else if byte == ESC {
                    out.push(byte);
                    reading.at = Within::Control(Sequence::Escape, Some(seen));
                } else if byte == b'\r' || byte == b'\n' {
                    out.push(byte);
                    let same = byte == b'\n' && seen.after_cr;
                    let lines = if same {
                        seen.lines
                    } else {
                        seen.lines.saturating_add(1)
                    };
                    if lines >= 2 {
                        // An empty line: the token ended at the first break.
                        self.close_token();
                        return true;
                    }
                    reading.at = Within::Break(Break {
                        lines,
                        after_cr: byte == b'\r',
                    });
                } else {
                    return false;
                }
            }
        }
        true
    }

    /// Ends the token being read: one of the form is kept once, any other
    /// counts as malformed, an interrupted one as interrupted.
    fn close_token(&mut self) {
        let Some(reading) = self.reading.take() else {
            return;
        };
        if reading.interrupted {
            self.caught.interrupted += 1;
            return;
        }
        let body = reading.body;
        if body.len() < self.form.min_body || body.len() > self.form.max_body {
            self.caught.malformed += 1;
            return;
        }
        // Only bytes of the body alphabet, so ASCII.
        let mut token = Zeroizing::new(String::with_capacity(self.form.prefix.len() + body.len()));
        token.push_str(self.form.prefix);
        token.extend(body.iter().map(|byte| char::from(*byte)));
        // A terminal that draws the same token twice printed one token.
        if self
            .caught
            .tokens
            .iter()
            .any(|seen| seen.as_str() == token.as_str())
        {
            return;
        }
        if self.caught.tokens.len() < MAX_KEPT {
            self.caught.tokens.push(token);
        }
    }
}

impl Reading {
    /// A byte of the body: kept, and masked on its way out.
    fn take_body(&mut self, byte: u8, out: &mut Vec<u8>) {
        if self.after_control {
            self.interrupted = true;
            self.after_control = false;
        }
        self.body.push(byte);
        out.extend_from_slice(MASK_CHAR.as_bytes());
    }

    /// One byte of a control sequence, already passed on. A colour (`CSI …
    /// m`) leaves the token whole; any other sequence makes the body bytes
    /// after it an interruption.
    fn control(&mut self, sequence: Sequence, after: Option<Break>, byte: u8) {
        let back = after.map_or(Within::Body, Within::Break);
        let next = match sequence {
            Sequence::Escape => match byte {
                b'[' => Some(Sequence::Csi(0)),
                b']' => Some(Sequence::Osc(0)),
                _ => None,
            },
            Sequence::Csi(length) if (0x40..=0x7e).contains(&byte) => {
                if byte == b'm' && length < MAX_SEQUENCE {
                    self.at = back;
                    return;
                }
                None
            }
            Sequence::Csi(length) => (length < MAX_SEQUENCE).then_some(Sequence::Csi(length + 1)),
            Sequence::Osc(_) if byte == BEL => None,
            Sequence::Osc(length) if byte == ESC => Some(Sequence::OscEscape(length)),
            Sequence::Osc(length) | Sequence::OscEscape(length) if length >= MAX_SEQUENCE => None,
            Sequence::OscEscape(_) if byte == b'\\' => None,
            Sequence::Osc(length) | Sequence::OscEscape(length) => Some(Sequence::Osc(length + 1)),
        };
        if let Some(sequence) = next {
            self.at = Within::Control(sequence, after);
        } else {
            self.after_control = true;
            self.at = back;
        }
    }
}

/// The name of an agent's token in the keyring: `humanitl/agent-<id>-signin`
/// (or the file `agent-<id>-signin.key`). Beside the agent's own API key
/// (`agent-<id>`, GitHub #199), never the same entry.
#[must_use]
pub fn key_name(agent: &str) -> String {
    format!("agent-{agent}-signin")
}

/// What lies beside the depots about a stored sign-in: the reference into
/// the keyring and when it was stored. Never the token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInRecord {
    /// Where the token lies: `secret-service:humanitl/agent-claude-signin`,
    /// `keychain:…` or `file:…`.
    pub key_ref: String,
    /// When it was stored, RFC 3339 in UTC.
    pub stored_at: String,
}

/// Where the record of `agent` lies: `agents/.sign-in/<id>.json`.
#[must_use]
pub fn record_path(paths: &Paths, agent: &str) -> PathBuf {
    paths
        .agents_dir()
        .join(RECORD_DIR)
        .join(format!("{agent}.json"))
}

/// The record of `agent`, if one is stored and readable.
#[must_use]
pub fn record(paths: &Paths, agent: &str) -> Option<SignInRecord> {
    let text = std::fs::read(record_path(paths, agent)).ok()?;
    serde_json::from_slice(&text).ok()
}

/// What the status says about a stored sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInState {
    /// The day it was stored, `YYYY-MM-DD` in UTC.
    pub stored_on: String,
    /// The last day of its validity, `YYYY-MM-DD` in UTC.
    pub valid_until: String,
    /// Whether that day is at most [`WARN_DAYS`] days away.
    pub expiring: bool,
    /// Whether it has passed.
    pub expired: bool,
}

/// The state of `record` at `now`, counting `form.valid_days` from the day
/// it was stored; `None` for a record whose time is unreadable.
#[must_use]
pub fn state(record: &SignInRecord, form: &TokenSignIn, now: SystemTime) -> Option<SignInState> {
    use humanitl_core::time;
    let stored = time::parse_rfc3339(&record.stored_at).ok()?;
    let (stored_secs, _) = time::unix_parts(stored);
    let valid = i64::try_from(u64::from(form.valid_days) * DAY_SECS).ok()?;
    let until_secs = stored_secs.checked_add(valid)?;
    let (now_secs, _) = time::unix_parts(time::from_system_time(now));
    let warn = i64::try_from(WARN_DAYS * DAY_SECS).ok()?;
    Some(SignInState {
        stored_on: day_of(stored_secs)?,
        valid_until: day_of(until_secs)?,
        expiring: now_secs >= until_secs.saturating_sub(warn),
        expired: now_secs >= until_secs,
    })
}

/// The stored sign-in of `agent` with its state at `now`, or `None` without
/// a record or with one whose time cannot be read. Status and session ask
/// this one function, so both see the same sign-in.
#[must_use]
pub fn stored(
    paths: &Paths,
    agent: &str,
    form: &TokenSignIn,
    now: SystemTime,
) -> Option<(SignInRecord, SignInState)> {
    let record = record(paths, agent)?;
    let state = state(&record, form, now)?;
    Some((record, state))
}

/// `YYYY-MM-DD` in UTC of a time in seconds since 1970.
fn day_of(secs: i64) -> Option<String> {
    let at = humanitl_core::time::from_unix_parts(secs, 0)?;
    Some(
        humanitl_core::time::rfc3339_secs(at)
            .chars()
            .take(10)
            .collect(),
    )
}

/// What [`keep`] did beyond storing: why the token lies in the `0600` file
/// and not in the keyring (`CONFIG_019`), or `None`.
pub type KeptNote = Option<Diagnostic>;

/// Stores `token` of `agent` under [`key_name`] in `store` and writes the
/// record with `now`. A token stored before is replaced.
///
/// # Errors
///
/// `AGENT_014` when neither the keyring nor the file takes the token, or
/// the record cannot be written; then no record names a token that is not
/// there, and the token just stored is removed again.
pub fn keep(
    paths: &Paths,
    store: &KeyStore,
    agent: &str,
    token: &ApiKey,
    now: SystemTime,
) -> Result<KeptNote, Diagnostic> {
    // A sign-in that worked before stays usable when this one cannot be
    // recorded: its token goes back into the entry the new one took.
    // Reading it opens no window: storing asks for the password of a locked
    // keyring, and the person answers once (GitHub #334).
    let previous = lookup(paths, &store.without_window(), agent).ok().flatten();
    let stored = store
        .store_named(&key_name(agent), token)
        .map_err(|found| {
            sign_in_failed(
                agent,
                &format!("the keyring did not take it: {}", found.why),
            )
        })?;
    let record = SignInRecord {
        key_ref: stored.key_ref.to_string(),
        stored_at: humanitl_core::time::rfc3339_secs(humanitl_core::time::from_system_time(now)),
    };
    if let Err(err) = write_record(&record_path(paths, agent), &record) {
        // The record is written beside and renamed, so the old one is
        // still there; the entry gets its old token back.
        let undone = match &previous {
            Some(previous) => store
                .store_named(&key_name(agent), previous)
                .map(|_| "the sign-in stored before stays"),
            None => store
                .clear(&stored.key_ref)
                .map(|()| "the token was removed again"),
        }
        .unwrap_or("putting the earlier state back failed as well");
        return Err(sign_in_failed(
            agent,
            &format!(
                "the record beside the isolated installation could not be written ({err}); \
                 {undone}"
            ),
        ));
    }
    Ok(stored.note)
}

/// The stored token of `agent`, or `None` without a record.
///
/// # Errors
///
/// `AGENT_014` for a record whose reference is unreadable; the finding of
/// the store (`LLM_009`) when it gives no token out.
pub fn lookup(paths: &Paths, store: &KeyStore, agent: &str) -> Result<Option<ApiKey>, Diagnostic> {
    let Some(record) = record(paths, agent) else {
        return Ok(None);
    };
    let key_ref = KeyRef::parse(&record.key_ref).ok_or_else(|| {
        sign_in_failed(
            agent,
            &format!(
                "the record {} names no keyring entry",
                record_path(paths, agent).display()
            ),
        )
    })?;
    store.lookup(&key_ref).map(Some)
}

/// What [`forget`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Forgotten {
    /// A sign-in was stored and is gone.
    pub removed: bool,
    /// An earlier entry of the same name that stays in a locked keyring, or
    /// may stay in one that did not answer in time, and is no longer used
    /// ([`KeyStore::clear_leftover`], GitHub #334).
    pub leftover: Option<Diagnostic>,
}

/// Removes the stored token of `agent` and its record, and an earlier entry
/// of the same name a fallback to the file left in the keyring.
///
/// # Errors
///
/// `AGENT_014` when the keyring entry or the record stays; the command that
/// removes the entry by hand stands in `fix`.
pub fn forget(paths: &Paths, store: &KeyStore, agent: &str) -> Result<Forgotten, Diagnostic> {
    let path = record_path(paths, agent);
    let Some(record) = record(paths, agent) else {
        // Without a readable record the entry is cleared under its name in
        // every store it may lie in, as far as each answers; a record that
        // cannot be read goes as well. A store that is not there holds
        // nothing; one that did not answer in time may hold the entry, and
        // that is said (GitHub #334).
        let name = key_name(agent);
        let mut unanswered = None;
        for key_ref in [
            KeyRef::secret_service(&name),
            KeyRef::keychain(&name),
            KeyRef::file(&name),
        ]
        .into_iter()
        .flatten()
        {
            if let Err(mut found) = store.clear(&key_ref)
                && found.code == CONFIG_030
            {
                found.severity = Severity::Warning;
                found.fix = store.manual_clear(&key_ref);
                unanswered = Some(found);
            }
        }
        let removed = match std::fs::remove_file(&path) {
            Ok(()) => true,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
            Err(err) => {
                return Err(not_removed(
                    agent,
                    &format!("{} could not be removed ({err})", path.display()),
                ));
            }
        };
        let leftover = unanswered
            .or_else(|| KeyRef::file(&name).and_then(|key_ref| store.clear_leftover(&key_ref)));
        return Ok(Forgotten { removed, leftover });
    };
    let mut leftover = None;
    if let Some(key_ref) = KeyRef::parse(&record.key_ref) {
        store.clear(&key_ref).map_err(|found| {
            let builder = Diagnostic::builder(AGENT_014, Severity::Error).why(format!(
                "the sign-in of {agent} was not removed: {}",
                found.why
            ));
            match store.manual_clear(&key_ref) {
                Some(fix) => builder.fix(fix).build(),
                None => builder.build(),
            }
        })?;
        leftover = store.clear_leftover(&key_ref);
    }
    std::fs::remove_file(&path).map_err(|err| {
        not_removed(
            agent,
            &format!(
                "the token is gone, and its record {} could not be removed ({err})",
                path.display()
            ),
        )
    })?;
    Ok(Forgotten {
        removed: true,
        leftover,
    })
}

/// `AGENT_014` for a sign-in that is not stored or not removed, never with
/// the token.
#[must_use]
pub fn sign_in_failed(agent: &str, why: &str) -> Diagnostic {
    Diagnostic::builder(AGENT_014, Severity::Error)
        .why(format!("the sign-in of {agent} was not stored: {why}"))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents login {agent}"
        )))
        .build()
}

/// `AGENT_014` for a sign-in that stays after `logout`.
fn not_removed(agent: &str, why: &str) -> Diagnostic {
    Diagnostic::builder(AGENT_014, Severity::Error)
        .why(format!("the sign-in of {agent} was not removed: {why}"))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents logout {agent}"
        )))
        .build()
}

fn write_record(path: &Path, record: &SignInRecord) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("the record has no folder"))?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let text = serde_json::to_vec_pretty(record).map_err(std::io::Error::other)?;
    let beside = path.with_extension("json.new");
    let _ = std::fs::remove_file(&beside);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&beside)?;
    file.write_all(&text)?;
    file.sync_all()?;
    std::fs::rename(&beside, path)
}

#[cfg(test)]
mod tests;
