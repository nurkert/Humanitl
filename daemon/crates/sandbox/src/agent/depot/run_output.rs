//! The end of an install run's output, kept for its finding (GitHub #188).
//!
//! A run that fails ends within a second, and its terminal is gone by the
//! time anyone looks. The one place that named the cause could not be read.
//! For the tasks install and update the daemon therefore keeps the end of
//! what the run wrote ([`RunTail`]) and its exit status ([`RunEnd`]), and
//! `AGENT_011` at the step `run` carries both in one line:
//!
//! > the maintenance run ended with exit status 127; its last output: sh: 1:
//! > curl: not found
//!
//! **The output is untrusted text.** It comes out of a sandbox that talks to
//! a vendor's server, and it ends up in a finding that a terminal, the app
//! and the log show. So:
//!
//! - **Bounded while the run goes.** [`RunTail`] holds at most
//!   [`TAIL_BYTES`]; what is older falls out as new output arrives. A run
//!   that writes without end fills no memory.
//! - **No escape sequence, no control character.** The bytes pass
//!   [`humanitl_core::TerminalFilter`] with
//!   [`humanitl_core::TerminalPolicy::TextOnly`], the state machine that
//!   guards every terminal of the daemon, and each line then passes
//!   [`humanitl_core::sanitize_text`], which also takes out the invisible
//!   and the bidirectional characters. A tab, which that cleaning keeps,
//!   becomes a blank before. No second parser decides where a sequence
//!   ends.
//! - **Secrets masked.** Every secret the daemon knows
//!   ([`humanitl_core::SecretMasks`]) is replaced in the whole cleaned
//!   line: after the cleaning, which joins what a sequence or an invisible
//!   character had split, and before anything is cut, so the cut finds no
//!   secret it could halve.
//! - **Bounded in the finding.** At most the last [`MAX_LINES`] lines that
//!   are not empty, joined with [`LINE_SEPARATOR`], and at most
//!   [`MAX_CHARS`] characters, the end kept. Nothing is cut before that.
//!
//! A line whose beginning already fell out of the buffer is left out: its
//! start may be the rest of a secret the mask no longer recognises.
//!
//! **What the mask does not reach.** A line is masked on its own. A secret
//! that the output itself breaks across two lines is no longer one text;
//! it appears as two pieces, and neither is masked.
//!
//! **Login and configuration keep nothing.** Their output can carry a
//! login URL, a pasted code or what the agent shows of its configuration;
//! [`RunTail::for_task`] gives them no buffer, and their findings say
//! nothing about the output ([`RunOutput::NotKept`]).

use std::collections::VecDeque;

use humanitl_core::{SecretMasks, TerminalFilter, TerminalPolicy, sanitize_text};

use super::maintenance::MaintenanceTask;

/// How many bytes of a run's output are kept, at most, while it runs.
pub const TAIL_BYTES: usize = 16 * 1024;

/// How many lines of the output enter a finding, at most.
pub const MAX_LINES: usize = 3;

/// How many characters of the output enter a finding, at most.
pub const MAX_CHARS: usize = 400;

/// What stands between two lines of the output in a finding.
pub const LINE_SEPARATOR: &str = " | ";

/// What stands in the place of the output that was cut off at the front.
const CUT_MARK: char = '…';

/// The last bytes a run wrote, bounded while the run goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunTail {
    bytes: VecDeque<u8>,
    /// Whether older output fell out: the first line may lack its start.
    cut: bool,
}

impl RunTail {
    /// An empty buffer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The buffer of a run of `task`: one for install and update, none for
    /// login and configuration, whose output is never kept.
    #[must_use]
    pub fn for_task(task: MaintenanceTask) -> Option<Self> {
        match task {
            MaintenanceTask::Install | MaintenanceTask::Update => Some(Self::new()),
            MaintenanceTask::Login | MaintenanceTask::Config => None,
        }
    }

    /// Takes the next piece of output; what no longer fits in
    /// [`TAIL_BYTES`] falls out at the front.
    pub fn push(&mut self, chunk: &[u8]) {
        // Of a piece larger than the buffer only its end can stay.
        let chunk = if chunk.len() > TAIL_BYTES {
            self.bytes.clear();
            self.cut = true;
            &chunk[chunk.len() - TAIL_BYTES..]
        } else {
            chunk
        };
        let over = (self.bytes.len() + chunk.len()).saturating_sub(TAIL_BYTES);
        if over > 0 {
            self.bytes.drain(..over);
            self.cut = true;
        }
        self.bytes.extend(chunk);
    }

    /// How many bytes the buffer holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether the run wrote nothing so far.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The end of the output for a finding: the last lines that are not
    /// empty, cleaned, masked with `masks` and bounded as the module says.
    /// `None` when no line is left.
    #[must_use]
    pub fn last_lines(&self, masks: &SecretMasks) -> Option<String> {
        self.last(masks, MAX_LINES, false)
    }

    /// The last finished line of the output that holds something to read,
    /// as the progress of a run that still goes (GitHub #231): cleaned,
    /// masked and bounded like [`RunTail::last_lines`], only one line.
    ///
    /// Only a line the run ended with `\n` or `\r` counts. The line it is
    /// still writing is left out: it may hold the first half of a secret,
    /// which the mask cannot know yet.
    #[must_use]
    pub fn last_line(&self, masks: &SecretMasks) -> Option<String> {
        self.last(masks, 1, true)
    }

    /// The last `count` lines that are not empty, joined and bounded;
    /// without the unfinished last line when `finished_only`.
    fn last(&self, masks: &SecretMasks, count: usize, finished_only: bool) -> Option<String> {
        let raw: Vec<u8> = self.bytes.iter().copied().collect();
        let mut filter = TerminalFilter::with_policy(TerminalPolicy::TextOnly);
        let mut plain = filter.push(&raw);
        plain.extend(filter.flush());
        let text = String::from_utf8_lossy(&plain);
        let mut pieces: Vec<&str> = text.split(['\n', '\r']).collect();
        if finished_only {
            // What follows the last line end is a line still being written.
            pieces.pop();
        }
        if self.cut && !pieces.is_empty() {
            // The start of this line fell out of the buffer.
            pieces.remove(0);
        }
        let mut lines: Vec<String> = pieces
            .into_iter()
            .rev()
            .filter_map(|line| clean_line(line, masks))
            .take(count)
            .collect();
        lines.reverse();
        if lines.is_empty() {
            return None;
        }
        Some(keep_end(&lines.join(LINE_SEPARATOR), MAX_CHARS))
    }
}

/// One line of the output as it may stand in a finding; `None` for a line
/// that holds nothing to read.
///
/// The order carries the guarantee: the whole line is cleaned, then masked,
/// and only [`RunTail::last_lines`] cuts. A cut before the mask could halve
/// a secret, and a mask before the cleaning would miss one that an invisible
/// character splits. The line is bounded by [`TAIL_BYTES`], so cleaning all
/// of it costs little.
fn clean_line(line: &str, masks: &SecretMasks) -> Option<String> {
    // The cleaning keeps a tab; a finding is one line without any control
    // character, so a tab is a blank here.
    let cleaned = sanitize_text(&line.replace('\t', " "));
    let masked = masks.apply(&cleaned).into_owned();
    (!masked.is_empty()).then_some(masked)
}

/// The last `max` characters of `text`.
fn last_chars(text: &str, max: usize) -> String {
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(max)).collect()
}

/// `text` when it has at most `max` characters; otherwise its end, with
/// [`CUT_MARK`] in front, `max` characters in all.
fn keep_end(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out = String::from(CUT_MARK);
    out.push_str(last_chars(text, max.saturating_sub(1)).trim_start());
    out
}

/// How a maintenance run ended, as the daemon saw it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunEnd {
    /// The exit status of the run's command, a signal as `128 + n`; `None`
    /// when the daemon saw none.
    pub code: Option<i32>,
    /// Whether the sandbox failed one of its isolation checks; the run was
    /// then ended by the daemon.
    pub check_failed: bool,
    /// What is known of the run's output.
    pub output: RunOutput,
}

/// What the daemon knows of a run's output when the run has ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RunOutput {
    /// The output was not kept: a login or a configuration run, whose
    /// finding says nothing about it.
    #[default]
    NotKept,
    /// The output was to be kept, but the daemon could not read it along;
    /// the finding says so instead of claiming the run was silent.
    Unread,
    /// The run wrote no line that holds anything to read.
    Silent,
    /// The end of the output, as [`RunTail::last_lines`] gives it.
    Lines(String),
}

impl RunOutput {
    /// What `tail` holds at the end of a run; without a buffer the output
    /// was not kept.
    #[must_use]
    pub fn of(tail: Option<&RunTail>, masks: &SecretMasks) -> Self {
        match tail {
            None => Self::NotKept,
            Some(tail) => tail.last_lines(masks).map_or(Self::Silent, Self::Lines),
        }
    }
}

impl RunEnd {
    /// Whether the result may be taken over: the command ended with status
    /// 0 and every isolation check passed.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.code == Some(0) && !self.check_failed
    }

    /// A run that ended with `code` and wrote `tail`.
    #[must_use]
    pub fn new(
        code: Option<i32>,
        check_failed: bool,
        tail: Option<&RunTail>,
        masks: &SecretMasks,
    ) -> Self {
        Self {
            code,
            check_failed,
            output: RunOutput::of(tail, masks),
        }
    }

    /// A run that ended with `code` and whose output the daemon could not
    /// read along ([`RunOutput::Unread`]).
    #[must_use]
    pub const fn unread(code: Option<i32>, check_failed: bool) -> Self {
        Self {
            code,
            check_failed,
            output: RunOutput::Unread,
        }
    }

    /// Why the run counts as failed, for the `why` of `AGENT_011` at the
    /// step `run`: how it ended, and the end of its output.
    #[must_use]
    pub fn cause(&self) -> String {
        let ended = match (self.check_failed, self.code) {
            (true, _) => "the maintenance run was ended because its sandbox failed an isolation \
                          check"
                .to_owned(),
            (false, Some(code)) => format!("the maintenance run ended with exit status {code}"),
            (false, None) => "the maintenance run ended without an exit status".to_owned(),
        };
        match &self.output {
            RunOutput::Lines(output) => format!("{ended}; its last output: {output}"),
            RunOutput::Silent => format!("{ended}; it left no line of output"),
            RunOutput::Unread => format!("{ended}; its output could not be read"),
            RunOutput::NotKept => ended,
        }
    }
}

/// For the tests of the takeover: a run that ended with status 0, or with
/// status 1, and wrote nothing.
#[cfg(test)]
impl From<bool> for RunEnd {
    fn from(succeeded: bool) -> Self {
        Self {
            code: Some(i32::from(!succeeded)),
            check_failed: false,
            output: RunOutput::NotKept,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn tail_of(chunks: &[&[u8]]) -> RunTail {
        let mut tail = RunTail::new();
        for chunk in chunks {
            tail.push(chunk);
        }
        tail
    }

    fn lines_of(output: &[u8]) -> Option<String> {
        tail_of(&[output]).last_lines(&SecretMasks::default())
    }

    #[test]
    fn the_last_three_lines_that_are_not_empty_are_joined() {
        assert_eq!(
            lines_of(b"one\ntwo\n\n  \nthree\r\nfour\n\n").as_deref(),
            Some("two | three | four")
        );
        assert_eq!(
            lines_of(b"sh: 1: curl: not found\n").as_deref(),
            Some("sh: 1: curl: not found")
        );
        // A progress line rewritten with `\r` is a line of its own.
        assert_eq!(
            lines_of(b"10%\r50%\r100%").as_deref(),
            Some("10% | 50% | 100%")
        );
        assert_eq!(lines_of(b""), None);
        assert_eq!(lines_of(b"\n\r\n \t \n"), None);
    }

    /// GitHub #231: the progress of a running install is its last line
    /// that holds something to read, cleaned and masked like a finding.
    #[test]
    fn the_progress_is_the_last_line_that_is_not_empty() {
        const SECRET: &str = "sk-standin-0123456789abcdef";
        let masks = SecretMasks::default();
        masks.add(SECRET);
        let tail = tail_of(&[b"Downloading\r10%\r", b"50% \x1b[1mof 42 MB\x1b[0m\n\n"]);
        assert_eq!(tail.last_line(&masks).as_deref(), Some("50% of 42 MB"));
        let secret = tail_of(&[format!("token {SECRET}\n").as_bytes()]);
        assert_eq!(secret.last_line(&masks).as_deref(), Some("token ••••"));
        assert_eq!(tail_of(&[b"\n \n"]).last_line(&masks), None);
    }

    /// GitHub #231: the line the run is still writing is never the
    /// progress, so half a secret never shows; the line before it does.
    ///
    /// Mutation proof: without dropping the unfinished piece in `last` the
    /// half line is the progress and this fails.
    #[test]
    fn the_progress_leaves_out_the_line_still_being_written() {
        let masks = SecretMasks::default();
        masks.add("sk-standin-0123456789abcdef");
        let tail = tail_of(&[b"Downloading 42 MB\n", b"token sk-standin-0123"]);
        assert_eq!(tail.last_line(&masks).as_deref(), Some("Downloading 42 MB"));
        assert_eq!(tail_of(&[b"nothing finished yet"]).last_line(&masks), None);
        // A finding after the end of the run keeps the last line as it is.
        assert_eq!(
            tail.last_lines(&masks).as_deref(),
            Some("Downloading 42 MB | token sk-standin-0123")
        );
    }

    /// Acceptance criterion: escape sequences and control characters never
    /// reach the finding. Colour, cursor movement, a window title, a
    /// clipboard write, the one-byte C1 forms, a bell, a backspace, a NUL,
    /// a tab inside the line, a zero-width and a bidirectional character:
    /// none is left, and the text between them is.
    ///
    /// Mutation proof: without the replacement of the tab in `clean_line`
    /// the tab reaches the finding and this fails.
    #[test]
    fn no_escape_sequence_and_no_control_character_reaches_the_finding() {
        let output =
            "\x1b[31merror\x1b[0m:\t\x1b]0;evil title\x07no\x1b[2J \x1b]52;c;c2VjcmV0\x07such \
                      \u{9b}31mfile\u{7}\u{8}\u{0} \u{200b}or\u{202e}\t \tdirectory\x1b[1"
                .as_bytes();
        let line = lines_of(output).unwrap();
        assert!(!line.chars().any(char::is_control), "{line:?}");
        assert_eq!(line, "error: no such file or directory");
        // What a shell writes when a program is missing.
        let shell = lines_of(b"sh:\tcurl: not found\n").unwrap();
        assert!(!shell.chars().any(char::is_control), "{shell:?}");
        assert_eq!(shell, "sh: curl: not found");
        // Raw C1 bytes, which are no UTF-8, go the same way.
        let raw = lines_of(b"a\x9b31mb\x9d52;c;x\x07c\x90q\x1b\\d\n").unwrap();
        assert_eq!(raw, "abcd");
        // An unfinished sequence at the end leaves nothing behind.
        assert_eq!(lines_of(b"done\n\x1b]52;c;c2Vj").as_deref(), Some("done"));
        assert_eq!(lines_of(b"done\x1b[").as_deref(), Some("done"));
    }

    /// Acceptance criterion: a secret the daemon knows is masked, also when
    /// an escape sequence or an invisible character splits it, and also at
    /// the place where the line is cut.
    #[test]
    fn a_known_secret_in_the_output_is_masked() {
        const SECRET: &str = "sk-standin-0123456789abcdef";
        let masks = SecretMasks::default();
        masks.add(SECRET);
        let masked = |output: &str| tail_of(&[output.as_bytes()]).last_lines(&masks).unwrap();

        let plain = masked(&format!("curl: (22) denied for key {SECRET} at host\n"));
        assert_eq!(plain, "curl: (22) denied for key •••• at host");

        let (head, rest) = SECRET.split_at(9);
        for split in ["\x1b[1m", "\u{200b}", "\x1b]0;t\x07"] {
            let line = masked(&format!("key={head}{split}{rest}\n"));
            assert!(!line.contains(head) && !line.contains(rest), "{line}");
            assert!(line.contains(humanitl_core::secret_mask::MASK), "{line}");
        }

        // A cut to MAX_CHARS would fall into the secret: it is masked
        // before anything is cut, so nothing of it is left. Mutation proof:
        // cutting the line before the mask leaves the secret's end here.
        let long = format!("{SECRET}{}\n", "x".repeat(MAX_CHARS - 20));
        let line = masked(&long);
        assert!(
            line.chars().count() <= MAX_CHARS,
            "{}",
            line.chars().count()
        );
        assert!(!line.contains(&SECRET[SECRET.len() - 8..]), "{line}");
        assert!(line.starts_with(humanitl_core::secret_mask::MASK), "{line}");
    }

    /// Review of GitHub #188: a secret that an invisible character splits,
    /// followed by more than [`MAX_CHARS`] characters. The line is cleaned
    /// whole, masked, and cut last; a cut or a cap before the mask leaves
    /// one half of the secret in the finding, whichever end it keeps.
    ///
    /// Mutation proof: cutting the line to its last `MAX_CHARS` characters
    /// before the cleaning turns the first case red, masking before the
    /// cleaning both.
    #[test]
    fn a_secret_split_by_an_invisible_character_does_not_survive_the_cut() {
        const SECRET: &str = "sk-standin-0123456789abcdef";
        let masks = SecretMasks::default();
        masks.add(SECRET);
        let masked = |output: &str| tail_of(&[output.as_bytes()]).last_lines(&masks).unwrap();
        let (head, rest) = SECRET.split_at(1);
        let split = format!("{head}\u{200b}{rest}");

        // The cut falls into the secret: its end would be the front of the
        // 400 characters.
        let cut_inside = masked(&format!("{split}{}\n", "x".repeat(MAX_CHARS - 10)));
        assert!(cut_inside.chars().count() <= MAX_CHARS);
        assert!(
            !cut_inside.contains(&SECRET[SECRET.len() - 8..]),
            "{cut_inside}"
        );
        assert!(!cut_inside.contains("abcdef"), "{cut_inside}");

        // The secret stands within the last 400 characters of a line far
        // longer than any cap of the cleaning.
        let far = masked(&format!("{}{split} tail\n", "y".repeat(3 * MAX_CHARS)));
        assert_eq!(far.chars().count(), MAX_CHARS);
        assert!(!far.contains(rest), "{far}");
        assert!(
            far.ends_with(&format!("{} tail", humanitl_core::secret_mask::MASK)),
            "{far}"
        );

        // The limit the module names: broken across two lines by the output
        // itself, the secret is two texts, and neither is masked.
        let broken = masked(&format!("{}\n{}\n", &SECRET[..14], &SECRET[14..]));
        assert_eq!(broken, format!("{} | {}", &SECRET[..14], &SECRET[14..]));
    }

    /// Acceptance criterion: the length bound holds, for long lines, many
    /// lines and characters of several bytes, and the end is what is kept.
    #[test]
    fn the_part_in_the_finding_is_bounded() {
        let long = format!(
            "{}\n{}\n{}\n{}END\n",
            "a".repeat(900),
            "ä".repeat(900),
            "c".repeat(900),
            "€".repeat(900)
        );
        let line = lines_of(long.as_bytes()).unwrap();
        assert_eq!(line.chars().count(), MAX_CHARS);
        assert!(line.starts_with(CUT_MARK), "{line}");
        assert!(line.ends_with("€END"), "{line}");
        // At most three lines: two separators.
        let many = lines_of(b"1\n2\n3\n4\n5\n6\n").unwrap();
        assert_eq!(many, "4 | 5 | 6");
        // A text at the bound is not marked as cut.
        let exact = lines_of("b".repeat(MAX_CHARS).as_bytes()).unwrap();
        assert_eq!(exact, "b".repeat(MAX_CHARS));
    }

    /// Pitfall of the issue: the buffer is bounded while the run goes, not
    /// only when the finding is cut. Mutation proof: without the `drain` in
    /// `push` the buffer grows with the output and this fails.
    #[test]
    fn the_buffer_is_bounded_while_the_run_goes() {
        let mut tail = RunTail::new();
        for round in 0..2_000 {
            tail.push(format!("line {round} of a run that writes without end\n").as_bytes());
            assert!(
                tail.len() <= TAIL_BYTES,
                "{} bytes after {round}",
                tail.len()
            );
        }
        assert_eq!(tail.len(), TAIL_BYTES);
        // One piece larger than the buffer: its end stays.
        tail.push(&vec![b'x'; 3 * TAIL_BYTES]);
        assert_eq!(tail.len(), TAIL_BYTES);
        tail.push(b"\nthe end\n");
        assert_eq!(
            tail.last_lines(&SecretMasks::default()).as_deref(),
            Some("the end")
        );
    }

    /// A line whose start fell out of the buffer is not shown: what is left
    /// of it could be the rest of a secret.
    #[test]
    fn a_line_cut_by_the_buffer_is_left_out() {
        const SECRET: &str = "sk-standin-0123456789abcdef";
        let masks = SecretMasks::default();
        masks.add(SECRET);
        let mut tail = RunTail::new();
        tail.push(SECRET.as_bytes());
        // Blanks up to the bound, so the secret's last ten characters are
        // the front of the buffer and only one more line follows them.
        tail.push(b"\n");
        tail.push(&vec![b' '; TAIL_BYTES - 22]);
        tail.push(b"\nlast line\n");
        assert_eq!(tail.len(), TAIL_BYTES);
        let raw: Vec<u8> = tail.bytes.iter().copied().collect();
        assert!(raw.starts_with(&SECRET.as_bytes()[SECRET.len() - 10..]));
        let line = tail.last_lines(&masks).unwrap();
        assert_eq!(line, "last line");

        // One endless line and nothing else: no line is left.
        let mut endless = RunTail::new();
        endless.push(&vec![b'z'; 2 * TAIL_BYTES]);
        assert_eq!(endless.last_lines(&masks), None);
    }

    /// Acceptance criterion: a login run and a config run keep no output.
    #[test]
    fn only_install_and_update_keep_output() {
        assert!(RunTail::for_task(MaintenanceTask::Install).is_some());
        assert!(RunTail::for_task(MaintenanceTask::Update).is_some());
        assert!(RunTail::for_task(MaintenanceTask::Login).is_none());
        assert!(RunTail::for_task(MaintenanceTask::Config).is_none());
        let end = RunEnd::new(Some(1), false, None, &SecretMasks::default());
        assert_eq!(end.output, RunOutput::NotKept);
        // And the finding of such a run says nothing about its output.
        assert_eq!(end.cause(), "the maintenance run ended with exit status 1");
    }

    #[test]
    fn the_cause_names_the_exit_status_and_the_last_output() {
        let tail = tail_of(&[b"downloading\n", b"sh: 1: curl: not found\n"]);
        let end = RunEnd::new(Some(127), false, Some(&tail), &SecretMasks::default());
        assert!(!end.succeeded());
        assert_eq!(
            end.cause(),
            "the maintenance run ended with exit status 127; its last output: downloading | sh: \
             1: curl: not found"
        );
        let silent = RunEnd::new(
            Some(1),
            false,
            Some(&RunTail::new()),
            &SecretMasks::default(),
        );
        assert_eq!(
            silent.cause(),
            "the maintenance run ended with exit status 1; it left no line of output"
        );
        // The daemon could not read the output along: the cause says that,
        // not that the run was silent.
        let unread = RunEnd::unread(Some(1), false);
        assert!(!unread.succeeded());
        assert_eq!(
            unread.cause(),
            "the maintenance run ended with exit status 1; its output could not be read"
        );
        let killed = RunEnd::new(None, false, None, &SecretMasks::default());
        assert!(
            killed
                .cause()
                .starts_with("the maintenance run ended without an exit status")
        );
        let unsafe_run = RunEnd::new(Some(0), true, Some(&tail), &SecretMasks::default());
        assert!(!unsafe_run.succeeded());
        assert!(
            unsafe_run.cause().contains("failed an isolation check"),
            "{}",
            unsafe_run.cause()
        );
        assert!(RunEnd::new(Some(0), false, None, &SecretMasks::default()).succeeded());
    }
}
