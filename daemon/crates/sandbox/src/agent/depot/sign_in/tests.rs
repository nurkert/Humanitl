#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;
use std::time::{Duration, SystemTime};

use humanitl_config::Env;

use super::*;
use crate::agent::depot::recipe::CLAUDE_SETUP_TOKEN;

/// A token of the documented form; no real one.
const TOKEN: &str = "sk-ant-oat01-StandIn_0123456789-abcdefghijKLMNOP";
/// A second, different one.
const OTHER: &str = "sk-ant-oat01-Other_9876543210-zyxwvutsrqPONMLK";

fn catch(chunks: &[&[u8]]) -> (String, Caught) {
    let mut catcher = TokenCatcher::new(CLAUDE_SETUP_TOKEN);
    let mut out = Vec::new();
    for chunk in chunks {
        out.extend(catcher.push(chunk));
    }
    let (rest, caught) = catcher.finish();
    out.extend(rest);
    (String::from_utf8(out).unwrap(), caught)
}

fn body_len(token: &str) -> usize {
    token.len() - CLAUDE_SETUP_TOKEN.prefix.len()
}

/// The token is caught and masked from the first character after the
/// prefix; the text around it stays.
#[test]
fn one_token_is_caught_and_masked_after_its_prefix() {
    let (shown, caught) =
        catch(&[format!("Your token:\r\n{TOKEN}\r\n\r\nStore it safely.\r\n").as_bytes()]);
    assert!(!shown.contains(TOKEN), "{shown}");
    assert!(!shown.contains("StandIn"), "{shown}");
    assert!(
        shown.contains(&format!(
            "Your token:\r\nsk-ant-oat01-{}\r\n\r\nStore it safely.",
            MASK_CHAR.repeat(body_len(TOKEN))
        )),
        "{shown}"
    );
    assert_eq!(
        caught.token(&CLAUDE_SETUP_TOKEN).unwrap().expose(),
        TOKEN,
        "exactly this token"
    );
}

/// Split anywhere, prefix included, the token is still caught and never
/// shown; a held start of the prefix that turns out to be text goes out.
///
/// Mutation proof: a catcher that forwards the held bytes at the end of
/// each chunk (no holding back) shows the token split at the prefix, and
/// this test is red.
#[test]
fn a_token_split_across_chunks_is_still_masked() {
    let text = format!("sk is not it; {TOKEN} done");
    for cut in 1..text.len() {
        let (shown, caught) = catch(&[&text.as_bytes()[..cut], &text.as_bytes()[cut..]]);
        assert!(!shown.contains("StandIn"), "cut {cut}: {shown}");
        assert!(
            shown.starts_with("sk is not it; sk-ant-oat01-"),
            "cut {cut}: {shown}"
        );
        assert!(shown.ends_with(" done"), "cut {cut}: {shown}");
        assert_eq!(caught.count(), 1, "cut {cut}");
    }
    // A start of the prefix at the very end is shown once the run ends.
    let (shown, caught) = catch(&[b"ask-an"]);
    assert_eq!(shown, "ask-an");
    assert!(caught.token(&CLAUDE_SETUP_TOKEN).is_err());
}

/// Two different tokens, one out of its form, or none: nothing to store,
/// and the cause names no token.
#[test]
fn two_tokens_a_malformed_one_or_none_give_no_token() {
    let (_, two) = catch(&[format!("{TOKEN}\n\n{OTHER}\n").as_bytes()]);
    let why = two.token(&CLAUDE_SETUP_TOKEN).unwrap_err().why;
    assert!(why.contains("two different tokens"), "{why}");

    let (_, short) = catch(&[b"sk-ant-oat01-short\n"]);
    let why = short.token(&CLAUDE_SETUP_TOKEN).unwrap_err().why;
    assert!(why.contains("not one"), "{why}");
    assert!(!why.contains("short\n"), "{why}");

    let long = format!(
        "sk-ant-oat01-{}\n",
        "a".repeat(CLAUDE_SETUP_TOKEN.max_body + 1)
    );
    let (shown, runaway) = catch(&[long.as_bytes()]);
    assert!(runaway.token(&CLAUDE_SETUP_TOKEN).is_err());
    assert!(
        !shown.contains("aaaa"),
        "masked even when too long: {shown}"
    );

    let (_, none) = catch(&[b"Open https://claude.ai/oauth?code=x and paste the code\n"]);
    let why = none.token(&CLAUDE_SETUP_TOKEN).unwrap_err().why;
    assert!(why.contains("no token"), "{why}");

    // A good token beside a malformed one is not taken either.
    let (_, mixed) = catch(&[format!("{TOKEN}\n\nsk-ant-oat01-x\n").as_bytes()]);
    assert!(mixed.token(&CLAUDE_SETUP_TOKEN).is_err());
}

/// A terminal that draws the same token twice printed one token.
#[test]
fn the_same_token_drawn_twice_is_one() {
    let (shown, caught) = catch(&[format!("{TOKEN}\r\n\r\n\x1b[2K{TOKEN}\r\n").as_bytes()]);
    assert_eq!(caught.token(&CLAUDE_SETUP_TOKEN).unwrap().expose(), TOKEN);
    assert!(!shown.contains("StandIn"), "{shown}");
}

/// A token of a realistic length, about 108 characters.
fn long_token() -> String {
    let mut body = String::new();
    while body.len() < 95 {
        body.push_str("Zq8_wX-3");
    }
    body.truncate(95);
    format!("{}{body}", CLAUDE_SETUP_TOKEN.prefix)
}

/// Whether `shown` carries any six characters in a row of the body of
/// `token`.
fn leaks(shown: &str, token: &str) -> bool {
    let body = &token[CLAUDE_SETUP_TOKEN.prefix.len()..];
    (0..=body.len() - 6).any(|at| shown.contains(&body[at..at + 6]))
}

/// Every split of `text` into two chunks.
fn every_cut(text: &str, check: impl Fn(usize, &str, &Caught)) {
    for cut in 0..=text.len() {
        let (shown, caught) = catch(&[&text.as_bytes()[..cut], &text.as_bytes()[cut..]]);
        check(cut, &shown, &caught);
    }
}

/// A token wrapped at 80 columns, as a terminal of that width or an agent
/// that wraps long words does it, with and without the blanks that indent
/// the next line: the rest after the break stays masked, at every chunk
/// boundary, and the token is never stored, since it may be cut.
///
/// Mutation proof: a catcher that ends the token at a line break (the
/// state `Within::Break` removed) shows the rest of the token and stores
/// its first 80 characters; this test is red.
#[test]
fn a_token_wrapped_at_80_columns_stays_masked_and_is_not_stored() {
    let token = long_token();
    for indent in ["", "  "] {
        let width = 80 - indent.len();
        let text = format!(
            "Your OAuth token:\r\n{indent}{}\r\n{indent}{}\r\n\r\nStore it safely.\r\n",
            &token[..width],
            &token[width..]
        );
        every_cut(&text, |cut, shown, caught| {
            assert!(
                !leaks(shown, &token),
                "indent {indent:?} cut {cut}: {shown}"
            );
            assert!(
                shown.ends_with("Store it safely.\r\n"),
                "cut {cut}: {shown}"
            );
            let why = caught.token(&CLAUDE_SETUP_TOKEN).unwrap_err().why;
            assert!(why.contains("interrupted"), "cut {cut}: {why}");
            assert!(!why.contains(&token[13..30]), "{why}");
        });
    }
}

/// A colour inside the token (`ESC[31m` after the prefix) is passed on, and
/// the token goes on: masked whole and stored whole. Any other control
/// sequence inside it masks the rest as well but stores nothing.
///
/// Mutation proof: a catcher that ends the token at `ESC` (the state
/// `Within::Control` removed) shows the rest; this test is red.
#[test]
fn a_control_sequence_inside_the_token_does_not_end_the_mask() {
    let token = long_token();
    let coloured = format!(
        "{}\x1b[31m{}\x1b[39m\r\n\r\ndone\r\n",
        &token[..30],
        &token[30..]
    );
    every_cut(&coloured, |cut, shown, caught| {
        assert!(!leaks(shown, &token), "cut {cut}: {shown}");
        assert!(shown.contains("\x1b[31m"), "the colour passes: {shown}");
        assert_eq!(
            caught.token(&CLAUDE_SETUP_TOKEN).unwrap().expose(),
            token,
            "cut {cut}"
        );
    });
    for control in ["\x1b[2K", "\x1b[1G", "\x1b]0;title\x07", "\x1b7"] {
        let moved = format!("{}{control}{}\r\n\r\n", &token[..30], &token[30..]);
        every_cut(&moved, |cut, shown, caught| {
            assert!(!leaks(shown, &token), "{control:?} cut {cut}: {shown}");
            let why = caught.token(&CLAUDE_SETUP_TOKEN).unwrap_err().why;
            assert!(why.contains("interrupted"), "{control:?} cut {cut}: {why}");
        });
    }
}

/// A token whose next line begins with text right below it cannot be told
/// from a wrapped one: the text is masked too, and nothing is stored (fail
/// safe). An empty line between them ends the token whole.
#[test]
fn text_right_below_the_token_is_refused_and_an_empty_line_ends_it() {
    let (shown, caught) = catch(&[format!("{TOKEN}\r\nStore it.\r\n").as_bytes()]);
    assert!(!shown.contains("Store"), "{shown}");
    assert!(caught.token(&CLAUDE_SETUP_TOKEN).is_err());
    let (shown, caught) = catch(&[format!("{TOKEN}\r\n  \r\nStore it.\r\n").as_bytes()]);
    assert!(shown.contains("Store it."), "{shown}");
    assert_eq!(caught.token(&CLAUDE_SETUP_TOKEN).unwrap().expose(), TOKEN);
}

/// A held start of the prefix goes out after a quiet moment; inside a token
/// nothing is held.
#[test]
fn a_held_start_of_the_prefix_goes_out_when_asked() {
    let mut catcher = TokenCatcher::new(CLAUDE_SETUP_TOKEN);
    assert_eq!(
        catcher.push(b"Paste code here > sk-"),
        b"Paste code here > "
    );
    assert_eq!(catcher.flush_held(), b"sk-");
    assert!(catcher.flush_held().is_empty());
    let shown = catcher.push(TOKEN.as_bytes());
    assert!(!String::from_utf8_lossy(&shown).contains("StandIn"));
    assert!(catcher.flush_held().is_empty());
}

/// The catcher's `Debug` names counts only.
#[test]
fn debug_shows_no_token() {
    let mut catcher = TokenCatcher::new(CLAUDE_SETUP_TOKEN);
    let _ = catcher.push(format!("{TOKEN} ").as_bytes());
    let text = format!("{catcher:?}");
    assert!(!text.contains("StandIn"), "{text}");
    let (_, caught) = catcher.finish();
    assert!(!format!("{caught:?}").contains("StandIn"));
}

fn paths_in(dir: &std::path::Path) -> Paths {
    Paths::new(Env::from_pairs([
        ("HOME", dir.join("home").display().to_string()),
        ("PATH", dir.join("empty-bin").display().to_string()),
        ("XDG_RUNTIME_DIR", dir.join("run").display().to_string()),
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        ("XDG_DATA_HOME", dir.join("data").display().to_string()),
    ]))
}

/// A store that never reaches the keyring of the machine running the
/// tests: the `0600` file of the fallback.
fn store_of(paths: &Paths) -> KeyStore {
    KeyStore::for_paths(paths).with_secret_tool(None)
}

/// Kept, looked up, counted from its day, and gone after `forget`; the
/// record holds the reference and the time, never the token.
#[test]
fn keep_lookup_state_and_forget() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    let store = store_of(&paths);
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_765_584_000); // 2025-12-13
    let token = ApiKey::new(TOKEN).unwrap();
    assert!(lookup(&paths, &store, "claude").unwrap().is_none());

    let note = keep(&paths, &store, "claude", &token, now).unwrap();
    assert!(note.is_some(), "without a keyring the file is said");
    let record = record(&paths, "claude").unwrap();
    assert_eq!(record.key_ref, "file:agent-claude-signin");
    assert_eq!(record.stored_at, "2025-12-13T00:00:00Z");
    let on_disk = std::fs::read_to_string(record_path(&paths, "claude")).unwrap();
    assert!(!on_disk.contains("StandIn"), "{on_disk}");
    let mode = std::fs::metadata(record_path(&paths, "claude"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(
        lookup(&paths, &store, "claude").unwrap().unwrap().expose(),
        TOKEN
    );

    let fresh = state(&record, &CLAUDE_SETUP_TOKEN, now).unwrap();
    assert_eq!(fresh.stored_on, "2025-12-13");
    assert_eq!(fresh.valid_until, "2026-12-13");
    assert!(!fresh.expiring);
    assert!(!fresh.expired);
    let day = Duration::from_secs(24 * 60 * 60);
    let late = state(&record, &CLAUDE_SETUP_TOKEN, now + day * 335).unwrap();
    assert!(late.expiring, "30 days before the end");
    assert!(!late.expired);
    let before = state(&record, &CLAUDE_SETUP_TOKEN, now + day * 334).unwrap();
    assert!(!before.expiring, "31 days before the end");
    assert!(
        state(&record, &CLAUDE_SETUP_TOKEN, now + day * 365)
            .unwrap()
            .expired
    );

    assert!(forget(&paths, &store, "claude").unwrap().removed);
    assert!(lookup(&paths, &store, "claude").unwrap().is_none());
    assert!(!store.file_path("agent-claude-signin").exists());
    assert_eq!(
        forget(&paths, &store, "claude").unwrap(),
        Forgotten::default(),
        "nothing left"
    );
}

/// A token that went to the file while the keyring was locked: removing the
/// sign-in names the earlier entry that stays there (GitHub #334).
///
/// Mutation proof: `forget` without `clear_leftover` names nothing.
#[test]
fn forget_names_an_entry_that_stays_in_a_locked_keyring() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    let script = dir.path().join("secret-tool");
    std::fs::write(
        &script,
        "#!/bin/sh\ncase \"$1\" in\n  search) printf '[/1]\\n'; \
         echo 'secret-tool: Cannot get secret of a locked object' >&2 ;;\n  \
         store) cat >/dev/null; \
         echo 'secret-tool: Cannot create an item in a locked collection' >&2; exit 1 ;;\n  \
         *) exit 1 ;;\nesac\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let store = KeyStore::for_paths(&paths).with_secret_tool(Some(
        humanitl_config::system_tool::SystemTool::stand_in(script),
    ));
    let token = ApiKey::new(TOKEN).unwrap();
    keep(&paths, &store, "claude", &token, SystemTime::now()).unwrap();
    assert!(store.file_path("agent-claude-signin").exists());
    let gone = forget(&paths, &store, "claude").unwrap();
    assert!(gone.removed);
    let left = gone.leftover.expect("the entry in the keyring is named");
    assert!(
        left.why.contains("humanitl/agent-claude-signin"),
        "{}",
        left.why
    );
    assert!(!store.file_path("agent-claude-signin").exists());
}

/// Without a readable record nobody knows what a keyring that does not
/// answer in time still holds: that is said, with the command. A keyring
/// that is not there holds nothing (GitHub #334).
///
/// Mutation proof: `forget` that drops the answer of `clear`, or
/// `clear_leftover` that says nothing for a limit that ran out, names
/// nothing.
#[test]
fn forget_names_a_keyring_that_did_not_answer() {
    use std::os::unix::fs::PermissionsExt as _;

    let no_service = "echo 'secret-tool: The name org.freedesktop.secrets was not provided by \
                      any .service files' >&2; exit 1";
    for (state, body, named) in [
        ("clear", "[ \"$1\" = clear ] && exec sleep 30; exit 0", true),
        (
            "search",
            "[ \"$1\" = search ] && exec sleep 30; exit 0",
            true,
        ),
        ("absent", no_service, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let script = dir.path().join("secret-tool");
        std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let store = KeyStore::for_paths(&paths)
            .with_secret_tool(Some(humanitl_config::system_tool::SystemTool::stand_in(
                script,
            )))
            .with_timeout(std::time::Duration::from_millis(500));
        let gone = forget(&paths, &store, "claude").unwrap();
        assert!(!gone.removed);
        assert_eq!(gone.leftover.is_some(), named, "{state}");
        if let Some(left) = gone.leftover {
            assert_eq!(left.code, CONFIG_030, "{}", left.why);
            assert_eq!(left.severity, Severity::Warning);
            assert_eq!(
                left.fix,
                Some(FixAction::CopyCommand(
                    "secret-tool clear service humanitl account agent-claude-signin".to_owned()
                ))
            );
        }
    }
}

/// Signing in again with a locked keyring asks for its password once, when
/// it stores: the earlier token is read without a window (GitHub #334).
///
/// Mutation proof: `keep` that reads the earlier token with the store as it
/// is calls `lookup` first.
#[test]
fn a_new_sign_in_asks_a_locked_keyring_once() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    let script = dir.path().join("secret-tool");
    let log = dir.path().join("asked.log");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$1\" >> '{}'\ncase \"$1\" in\n  search) printf '[/1]\\n'; \
             echo 'secret-tool: Cannot get secret of a locked object' >&2 ;;\n  \
             store) cat >/dev/null ;;\n  *) exit 1 ;;\nesac\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let store = KeyStore::for_paths(&paths).with_secret_tool(Some(
        humanitl_config::system_tool::SystemTool::stand_in(script),
    ));
    let token = ApiKey::new(TOKEN).unwrap();
    keep(&paths, &store, "claude", &token, SystemTime::now()).unwrap();
    std::fs::write(&log, "").unwrap();
    keep(&paths, &store, "claude", &token, SystemTime::now()).unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "search\nstore\n");
}

/// Review of GitHub #191: `forget` with a record that cannot be read still
/// removes the token under its name; `keep` that cannot write its record
/// leaves the sign-in stored before as it was.
///
/// Mutation proofs: dropping the clear by name leaves the token file; a
/// `keep` that clears instead of putting the previous token back loses the
/// earlier sign-in. Both red here.
#[test]
fn forget_without_a_record_and_keep_without_a_record_written() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    let store = store_of(&paths);
    let now = SystemTime::now();
    keep(&paths, &store, "claude", &ApiKey::new(TOKEN).unwrap(), now).unwrap();
    std::fs::write(record_path(&paths, "claude"), b"not json").unwrap();
    assert!(forget(&paths, &store, "claude").unwrap().removed);
    assert!(!store.file_path("agent-claude-signin").exists());
    assert!(!record_path(&paths, "claude").exists());

    keep(&paths, &store, "claude", &ApiKey::new(TOKEN).unwrap(), now).unwrap();
    // The record cannot be renamed into place: a directory stands at its
    // side file's name.
    std::fs::create_dir(record_path(&paths, "claude").with_extension("json.new")).unwrap();
    std::fs::write(
        record_path(&paths, "claude")
            .with_extension("json.new")
            .join("x"),
        b"",
    )
    .unwrap();
    let refused = keep(&paths, &store, "claude", &ApiKey::new(OTHER).unwrap(), now).unwrap_err();
    assert!(
        refused.why.contains("stored before stays"),
        "{}",
        refused.why
    );
    assert_eq!(
        lookup(&paths, &store, "claude").unwrap().unwrap().expose(),
        TOKEN
    );
}
