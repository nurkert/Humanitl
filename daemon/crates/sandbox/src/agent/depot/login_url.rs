//! The URLs of a login run (HUM-520 points 1 and 2).
//!
//! - **Shown, opened only on a click.** The daemon reads the URLs a login
//!   prints ([`login_urls`]); a client shows each, and opens one on the host
//!   only after a click or confirmation and only when its host is one of the
//!   adapter's login hosts ([`LoginUrl::openable`]). Every other URL is
//!   shown, never opened.
//! - **A pasted callback.** Where the agent waits for the browser's callback
//!   on its own loopback (Codex: `localhost:1455`), the browser on the host
//!   cannot reach the sandbox, and no port of the host is forwarded into it.
//!   The person pastes the URL from the browser's address bar; the daemon
//!   accepts exactly `http://localhost:<port><path>?<query>`
//!   ([`check_callback`]) and delivers it with one process inside the run
//!   ([`delivery_command`]). This needs a sandbox with a loopback of its own
//!   (every Linux backend); under Seatbelt the sandbox shares the host's
//!   loopback and the profile admits only the session's two ports, so only
//!   the device flow works there ([`callback_offered`]).
//! - **A device code** (GitHub #236). Where the adapter says where a device
//!   flow prints its one-time code ([`DeviceCodeForm`]), the daemon reads it
//!   from the same output ([`device_code`]) and names it in the run's state
//!   with the address printed before it, so a client shows both without the
//!   terminal. It stands in no finding and in no log line.
//! - **A rejected code** (GitHub #268). Where the adapter declares the lines
//!   with which the agent rejects a pasted code ([`SignInRejection`]), the
//!   daemon recognises them in the same output ([`RejectionScan`]) and names
//!   only the reason and the next step in the run's state. The line itself,
//!   and with it anything the agent echoed, stays in the terminal.

use humanitl_core::diagnostics::codes::AGENT_014;
use humanitl_core::{Diagnostic, Severity};

use super::recipe::{DeviceCodeForm, LoginCallback, LoginRecipe, SignInRejection};

/// The longest URL the daemon reads from the output or takes pasted.
pub const URL_CAP: usize = 4096;

/// A URL a login printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginUrl {
    /// The URL, as printed.
    pub url: String,
    /// Whether a client may open it on the host after a click: HTTPS to one
    /// of the adapter's login hosts, no user part, the default port.
    pub openable: bool,
}

/// The URLs in `text`, each once, in order, at most 16. Escape sequences of
/// the terminal are skipped; a URL ends at a space, a quote, an angle
/// bracket or a control character.
#[must_use]
pub fn login_urls(text: &str, login: &LoginRecipe) -> Vec<LoginUrl> {
    let plain = strip_escapes(text);
    let mut found: Vec<LoginUrl> = Vec::new();
    let mut rest = plain.as_str();
    while let Some(at) = rest.find("http") {
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| {
                c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>' | '`')
            })
            .unwrap_or(tail.len());
        let candidate = tail[..end].trim_end_matches(['.', ',', ')', ']', ';']);
        if (candidate.starts_with("https://") || candidate.starts_with("http://"))
            && candidate.len() <= URL_CAP
            && !found.iter().any(|seen| seen.url == candidate)
        {
            found.push(LoginUrl {
                url: candidate.to_owned(),
                openable: openable(candidate, login),
            });
            if found.len() == 16 {
                break;
            }
        }
        rest = &tail[end.max(4)..];
    }
    found
}

/// The one-time code of a device flow, with the address to enter it at
/// (GitHub #236).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    /// The code, as printed.
    pub code: String,
    /// The last URL printed before the code; `None` when there was none.
    pub address: Option<LoginUrl>,
}

/// The one-time code a device flow printed in `text`, as the adapter's
/// [`LoginRecipe::device_code`] describes it: the first word on the first
/// line after the last line that holds [`DeviceCodeForm::after`]. `None`
/// for a login without such a form, before the code is printed, while its
/// line is still being written, and for a word that is no code.
#[must_use]
pub fn device_code(text: &str, login: &LoginRecipe) -> Option<DeviceCode> {
    let form = login.device_code?;
    let plain = strip_escapes(text);
    let wanted = form.after.to_lowercase();
    let lines: Vec<&str> = plain.split(['\n', '\r']).collect();
    // The last piece is a line still being written: a code there may be cut.
    let finished = lines.len().saturating_sub(1);
    let marker = lines[..finished]
        .iter()
        .rposition(|line| line.to_lowercase().contains(&wanted))?;
    let code = lines[marker + 1..finished]
        .iter()
        .find_map(|line| line.split_whitespace().next())?;
    if !code_like(code, &form) {
        return None;
    }
    let before: String = lines[..=marker].join("\n");
    let address = login_urls(&before, login).pop();
    Some(DeviceCode {
        code: code.to_owned(),
        address,
    })
}

/// Whether `word` is a code of `form`: letters, digits and `-`, at least
/// one letter or digit, of the length the form allows.
fn code_like(word: &str, form: &DeviceCodeForm) -> bool {
    let count = word.chars().count();
    (form.min_len..=form.max_len).contains(&count)
        && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && word.chars().any(|c| c.is_ascii_alphanumeric())
}

/// Whether `url` may be opened on the host: HTTPS, one of the login hosts
/// exactly, no user part, no other port.
#[must_use]
pub fn openable(url: &str, login: &LoginRecipe) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    parsed.scheme() == "https"
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.port().is_none()
        && parsed
            .host_str()
            .is_some_and(|host| login.hosts.iter().any(|known| known.host == host))
}

/// Whether the client offers the field to paste a callback URL: the adapter
/// has a callback, and the backend gives the sandbox a loopback of its own.
#[must_use]
pub fn callback_offered(login: Option<&LoginRecipe>, own_loopback: bool) -> bool {
    own_loopback && login.is_some_and(|login| login.callback.is_some())
}

/// Checks a pasted callback URL: exactly `http://localhost:<port><path>?`
/// followed by a query of URL characters, no fragment. Answers the URL to
/// call inside the sandbox, on `127.0.0.1`.
///
/// # Errors
///
/// `AGENT_014` naming why the URL is not the callback: another scheme, host,
/// port or path, no query, a fragment, a character outside a query, or
/// longer than [`URL_CAP`].
pub fn check_callback(pasted: &str, callback: &LoginCallback) -> Result<String, Diagnostic> {
    callback_inside(pasted, callback).map_err(|why| {
        Diagnostic::builder(AGENT_014, Severity::Error)
            .why(format!("the pasted URL was not delivered: {why}"))
            .build()
    })
}

fn callback_inside(pasted: &str, callback: &LoginCallback) -> Result<String, String> {
    let pasted = pasted.trim();
    if pasted.len() > URL_CAP {
        return Err(format!("the URL is longer than {URL_CAP} characters"));
    }
    let prefix = format!("http://localhost:{}{}?", callback.port, callback.path);
    let Some(query) = pasted.strip_prefix(&prefix) else {
        return Err(format!(
            "the URL is not the agent's callback; it must begin with {prefix}"
        ));
    };
    if query.is_empty() {
        return Err("the URL carries no query".to_owned());
    }
    if let Some(bad) = query.chars().find(|c| !query_char(*c)) {
        return Err(format!(
            "the query holds {bad:?}, which a callback URL does not carry"
        ));
    }
    Ok(format!(
        "http://127.0.0.1:{}{}?{query}",
        callback.port, callback.path
    ))
}

/// The characters of a query (RFC 3986), without `#`.
fn query_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '-' | '.'
                | '_'
                | '~'
                | '%'
                | '!'
                | '$'
                | '&'
                | '\''
                | '('
                | ')'
                | '*'
                | '+'
                | ','
                | ';'
                | '='
                | ':'
                | '@'
                | '/'
                | '?'
        )
}

/// The process that delivers a checked callback inside the run: `curl` from
/// the sandbox's `/usr`, past the proxy to the loopback, without globbing,
/// with a deadline. Argument words, never a shell.
#[must_use]
pub fn delivery_command(inside: &str) -> Vec<String> {
    [
        "curl",
        "--silent",
        "--show-error",
        "--globoff",
        "--noproxy",
        "*",
        "--max-time",
        "10",
        "--output",
        "/dev/null",
        "--",
        inside,
    ]
    .into_iter()
    .map(ToOwned::to_owned)
    .collect()
}

/// How much output [`RejectionScan`] keeps between two pieces: enough for
/// a line of a rejection that arrives in several pieces, with its escape
/// sequences.
pub const REJECTION_TAIL: usize = 4096;

/// Reads the rejections of a pasted code from a sign-in run's output while
/// it passes (GitHub #268), as the adapter declares them
/// ([`LoginRecipe::rejections`]).
///
/// Each piece of output is read once, together with the end of the pieces
/// before it, so that a line split across pieces is found. A rejection
/// found is used up: the text up to it is dropped, and the same line is
/// found again only when the agent prints it again. That is how a client
/// tells a new rejection from one it already showed (the run's count).
///
/// Words are compared without regard to case, without white space and
/// with a typographic apostrophe read as `'`: a terminal interface that
/// moves the cursor instead of printing a space, or that wraps the line,
/// still matches. Unknown output matches nothing.
#[derive(Debug, Default)]
pub struct RejectionScan {
    tail: String,
}

impl RejectionScan {
    /// A scan with nothing read yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads `piece`; answers the rejection whose line ended in it, the
    /// last one when several did, and `None` otherwise or when `login`
    /// declares none.
    pub fn feed(&mut self, piece: &str, login: &LoginRecipe) -> Option<&'static SignInRejection> {
        if login.rejections.is_empty() {
            return None;
        }
        // Erst lesen, dann kürzen: Der Rest davor und das ganze neue Stück
        // werden zusammen gelesen, sodass weder eine Zeile, die über zwei
        // Stücke reicht, noch ein Treffer vorn in einem langen Stück beim
        // Kürzen verloren geht.
        self.tail.push_str(piece);
        let plain = squeezed(&strip_escapes(&self.tail));
        let found = login
            .rejections
            .iter()
            .filter_map(|rejection| {
                plain
                    .rfind(&squeezed(rejection.words))
                    .map(|at| (at, rejection))
            })
            .max_by_key(|(at, _)| *at)
            .map(|(_, rejection)| rejection);
        if found.is_some() {
            self.tail.clear();
        } else if self.tail.len() > REJECTION_TAIL {
            let mut cut = self.tail.len() - REJECTION_TAIL;
            while !self.tail.is_char_boundary(cut) {
                cut += 1;
            }
            self.tail.drain(..cut);
        }
        found
    }
}

/// `text` in the form [`RejectionScan`] compares: lower case, without white
/// space, a typographic apostrophe as `'`.
fn squeezed(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            other => other,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// `text` without the terminal's escape sequences (CSI, OSC and two-byte
/// ones).
fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
                // An OSC ends a word: a hyperlink's text follows.
                out.push(' ');
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::agent::depot::InstallHost;
    use crate::agent::depot::recipe::{CLAUDE_SIGN_IN, RejectionNext, RejectionReason};

    const DEVICE_CODE: DeviceCodeForm = DeviceCodeForm {
        after: "one-time code",
        min_len: 4,
        max_len: 32,
        evidence: "https://example.invalid/ (stand-in)",
    };

    /// The prompt of a device flow as Codex prints it
    /// (`device_code_prompt`), coloured, with a code of the stand-in.
    const DEVICE_PROMPT: &str = "\nWelcome to Codex [v\u{1b}[90m0.1.0\u{1b}[0m]\n\
        \nFollow these steps to sign in with ChatGPT using device code authorization:\n\
        \n1. Open this link in your browser and sign in to your account\n   \
        \u{1b}[94mhttps://login.example.invalid/codex/device\u{1b}[0m\n\
        \n2. Enter this one-time code \u{1b}[90m(expires in 15 minutes)\u{1b}[0m\n   \
        \u{1b}[94mWXYZ-1234\u{1b}[0m\n\
        \n\u{1b}[90mContinue only if you started this login.\u{1b}[0m\n";

    const LOGIN: LoginRecipe = LoginRecipe {
        args: &["login"],
        hosts: &[InstallHost {
            host: "login.example.invalid",
            evidence: "https://example.invalid/ (stand-in)",
        }],
        callback: Some(LoginCallback {
            port: 1455,
            path: "/auth/callback",
        }),
        named: None,
        device_flow_setting: Some("Device code login"),
        token: None,
        device_code: Some(DEVICE_CODE),
        export: None,
        rejections: &[],
    };

    #[test]
    fn urls_of_the_login_hosts_are_openable_and_others_only_shown() {
        let text = "Open \u{1b}[1mhttps://login.example.invalid/oauth?code=1&x=2\u{1b}[0m in a \
                    browser.\nOr https://evil.example.invalid/phish, or \
                    https://user@login.example.invalid/x and https://login.example.invalid:8443/x \
                    and http://login.example.invalid/plain.";
        let urls = login_urls(text, &LOGIN);
        let shown: Vec<(&str, bool)> = urls.iter().map(|u| (u.url.as_str(), u.openable)).collect();
        assert_eq!(
            shown,
            vec![
                ("https://login.example.invalid/oauth?code=1&x=2", true),
                ("https://evil.example.invalid/phish", false),
                ("https://user@login.example.invalid/x", false),
                ("https://login.example.invalid:8443/x", false),
                ("http://login.example.invalid/plain", false),
            ]
        );
    }

    #[test]
    fn exactly_the_callback_is_delivered() {
        let inside = check_callback(
            "http://localhost:1455/auth/callback?code=abc%2F1&state=xyz",
            &LOGIN.callback.unwrap(),
        )
        .unwrap();
        assert_eq!(
            inside,
            "http://127.0.0.1:1455/auth/callback?code=abc%2F1&state=xyz"
        );
        assert_eq!(delivery_command(&inside).last().unwrap(), &inside);
    }

    #[test]
    fn another_host_port_or_path_is_refused() {
        let callback = LOGIN.callback.unwrap();
        for url in [
            "http://127.0.0.1:1455/auth/callback?code=1",
            "http://localhost.evil.invalid:1455/auth/callback?code=1",
            "http://evil.invalid/?http://localhost:1455/auth/callback?code=1",
            "https://localhost:1455/auth/callback?code=1",
            "http://localhost:1456/auth/callback?code=1",
            "http://localhost:1455/auth/other?code=1",
            "http://localhost:1455/auth/callbackx?code=1",
            "http://localhost:1455/auth/callback",
            "http://localhost:1455/auth/callback?",
            "http://localhost:1455/auth/callback?code=1#frag",
            "http://localhost:1455/auth/callback?code=1 2",
            "http://user@localhost:1455/auth/callback?code=1",
        ] {
            assert!(check_callback(url, &callback).is_err(), "{url}");
        }
        let long = format!(
            "http://localhost:1455/auth/callback?code={}",
            "a".repeat(URL_CAP)
        );
        assert!(check_callback(&long, &callback).is_err());
    }

    /// GitHub #236: the code and the address before it come out of a
    /// prompt in the vendor's form, escapes and all.
    ///
    /// Mutation proof: taking the marker's own line instead of the next one
    /// yields `2.`, which is no code, and the test is red; taking the first
    /// URL of the whole text instead of the last one before the marker
    /// changes nothing here, but `the_address_is_the_last_url_before_the_code`
    /// is red.
    #[test]
    fn the_device_code_and_its_address_come_out_of_the_prompt() {
        let found = device_code(DEVICE_PROMPT, &LOGIN).expect("a code");
        assert_eq!(found.code, "WXYZ-1234");
        assert_eq!(
            found.address,
            Some(LoginUrl {
                url: "https://login.example.invalid/codex/device".to_owned(),
                openable: true,
            })
        );
    }

    #[test]
    fn the_address_is_the_last_url_before_the_code() {
        let text = "see https://evil.example.invalid/x\nopen https://login.example.invalid/d\n\
                    one-time code:\nABCD-EFGH\nthen https://other.example.invalid/\n";
        let found = device_code(text, &LOGIN).expect("a code");
        assert_eq!(found.code, "ABCD-EFGH");
        assert_eq!(
            found.address.map(|url| url.url).as_deref(),
            Some("https://login.example.invalid/d")
        );
    }

    /// No code before its line is finished, none without the form, none for
    /// a word that is no code.
    #[test]
    fn no_code_until_one_stands_there() {
        let cut = DEVICE_PROMPT.split("WXYZ").next().unwrap();
        assert_eq!(device_code(cut, &LOGIN), None);
        assert_eq!(device_code(&format!("{cut}WXYZ-12"), &LOGIN), None);
        let without = LoginRecipe {
            device_code: None,
            export: None,
            ..LOGIN
        };
        assert_eq!(device_code(DEVICE_PROMPT, &without), None);
        for word in ["abc", "---", "ab$cd", &"A".repeat(33)] {
            let text = format!("Enter this one-time code\n  {word}\n");
            assert_eq!(device_code(&text, &LOGIN), None, "{word}");
        }
        assert_eq!(
            device_code("Enter the One-Time Code\nQ7RT-55\n", &LOGIN)
                .map(|c| c.code)
                .as_deref(),
            Some("Q7RT-55")
        );
    }

    /// Under Seatbelt the sandbox shares the host's loopback: no field to
    /// paste, and a failed login names the device flow setting.
    #[test]
    fn without_an_own_loopback_there_is_no_field_to_paste() {
        assert!(callback_offered(Some(&LOGIN), true));
        assert!(!callback_offered(Some(&LOGIN), false));
        let without = LoginRecipe {
            callback: None,
            ..LOGIN
        };
        assert!(!callback_offered(Some(&without), true));
        assert!(!callback_offered(None, true));
    }

    /// The prompt of `claude setup-token` before any code, as measured in
    /// the VM (GitHub #268), with the colours of a terminal interface.
    const CLAUDE_PROMPT: &str = "\u{1b}[1mWelcome to Claude Code\u{1b}[22m v2.1.352\r\n\
        This will guide you through long-lived (1-year) auth token setup for your Claude \
        account.\r\n Browser didn't open? Use the URL below to sign in (c to copy)\r\n\
        https://claude.ai/oauth/authorize?code=true&state=abc\r\n Paste code here if \
        prompted\r\n > ";

    /// What a scan of `pieces`, one after another, answers for each.
    fn scanned(pieces: &[&str]) -> Vec<Option<(RejectionReason, RejectionNext)>> {
        let mut scan = RejectionScan::new();
        pieces
            .iter()
            .map(|piece| {
                scan.feed(piece, &CLAUDE_SIGN_IN)
                    .map(|found| (found.reason, found.next))
            })
            .collect()
    }

    /// GitHub #268: a code cut before its `#` stays at the prompt, which
    /// takes a corrected code.
    ///
    /// Mutation proof: without the words of this case in
    /// `CLAUDE_REJECTIONS` the scan answers `None`, and the test is red.
    #[test]
    fn claude_s_incomplete_code_is_recognised() {
        let line = "\r\n \u{1b}[31m\u{2718} That doesn't look like the full code.\u{1b}[39m\r\n   \
                    Copy all of it, including the # in the middle.\r\n";
        assert_eq!(
            scanned(&[CLAUDE_PROMPT, line]),
            vec![
                None,
                Some((RejectionReason::Incomplete, RejectionNext::PasteAgain))
            ]
        );
    }

    /// GitHub #268: a whole code the vendor refuses ends the prompt; a new
    /// sign-in brings a new page. The line wraps in the middle of a word and
    /// arrives in pieces.
    ///
    /// Mutation proof: without the words of this case in
    /// `CLAUDE_REJECTIONS`, or with the tail dropped after each piece, the
    /// scan answers `None`, and the test is red.
    #[test]
    fn claude_s_not_accepted_code_is_recognised() {
        let found = scanned(&[
            CLAUDE_PROMPT,
            "\r\n \u{1b}[31m\u{2718} OAuth error: That code was",
            "n't accepted. It may be incomplete, expired, already used, or from an earlier \
             sign-in attem\r\npt. Sign in again to get a new code.\u{1b}[39m\r\n",
            " Press Enter to retry\r\n",
        ]);
        assert_eq!(
            found,
            vec![
                None,
                None,
                Some((RejectionReason::NotAccepted, RejectionNext::NewSignIn)),
                None
            ]
        );
    }

    /// A terminal interface that moves the cursor instead of printing a
    /// space, upper case and a typographic apostrophe still match.
    ///
    /// Mutation proof: comparing with white space, or without folding the
    /// apostrophe, answers `None`, and the test is red.
    #[test]
    fn spacing_case_and_apostrophe_do_not_matter() {
        assert_eq!(
            scanned(&["THAT\u{1b}[1CCODE\u{1b}[1CWASN\u{2019}T\u{1b}[1CACCEPTED"]),
            vec![Some((
                RejectionReason::NotAccepted,
                RejectionNext::NewSignIn
            ))]
        );
    }

    /// A rejection is used up once found: the next piece without one
    /// answers `None`, and a second rejection is a second answer, which is
    /// how a client counts a new one.
    ///
    /// Mutation proof: keeping the tail after a rejection answers it again
    /// for the plain piece after it, and the test is red.
    #[test]
    fn a_rejection_is_used_up_once_found() {
        let line = "That doesn't look like the full code.\r\n";
        assert_eq!(
            scanned(&[line, " > ", line]),
            vec![
                Some((RejectionReason::Incomplete, RejectionNext::PasteAgain)),
                None,
                Some((RejectionReason::Incomplete, RejectionNext::PasteAgain)),
            ]
        );
        // Of two lines in one piece, the later one counts.
        assert_eq!(
            scanned(&["That doesn't look like the full code. That code wasn't accepted."]),
            vec![Some((
                RejectionReason::NotAccepted,
                RejectionNext::NewSignIn
            ))]
        );
    }

    /// A rejection split across two reads is found even when the second
    /// read carries more than [`REJECTION_TAIL`] bytes after it, and a
    /// single read over that size finds a rejection in its front half.
    /// Trimming before reading drops the front of the line in the first
    /// case and the match itself in the second, and the test is red.
    #[test]
    fn trimming_the_tail_loses_no_rejection() {
        let noise = "x".repeat(REJECTION_TAIL + 904);
        let second = format!("n't accepted. Please try again.\r\n{noise}");
        assert_eq!(
            scanned(&[
                CLAUDE_PROMPT,
                "\u{2718} OAuth error: That code was",
                &second
            ]),
            vec![
                None,
                None,
                Some((RejectionReason::NotAccepted, RejectionNext::NewSignIn))
            ]
        );
        let single = format!("That doesn't look like the full code.\r\n{noise}");
        assert_eq!(
            scanned(&[&single]),
            vec![Some((
                RejectionReason::Incomplete,
                RejectionNext::PasteAgain
            ))]
        );
        // Long output without a rejection still keeps only the tail.
        let mut scan = RejectionScan::new();
        assert!(scan.feed(&noise, &CLAUDE_SIGN_IN).is_none());
        assert_eq!(scan.tail.len(), REJECTION_TAIL);
    }

    /// Unknown output matches nothing: the prompt, the address, an echoed
    /// code, an error line of another kind, and any output of a login that
    /// declares no rejections.
    #[test]
    fn unknown_output_matches_nothing() {
        assert_eq!(
            scanned(&[
                CLAUDE_PROMPT,
                "****************************FgHjKl\r\n",
                "\u{2718} Network error: could not reach the server\r\n",
                "the code was accepted\r\n",
            ]),
            vec![None, None, None, None]
        );
        let mut scan = RejectionScan::new();
        assert_eq!(scan.feed("That code wasn't accepted.", &LOGIN), None);
    }
}
