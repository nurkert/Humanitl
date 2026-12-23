//! Tests of the list of changed files and keys. Every file is made up.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::agent::depot::recipe::{CLAUDE_RECIPE, CODEX_RECIPE, OPENCODE_RECIPE};

/// What the list says about the one file `path`, from `before` to `after`.
fn change(path: &str, before: Option<&str>, after: Option<&str>) -> ConfigChange {
    let dir = tempfile::tempdir().unwrap();
    for (side, text) in [("before", before), ("after", after)] {
        std::fs::create_dir(dir.path().join(side)).unwrap();
        if let Some(text) = text {
            std::fs::write(dir.path().join(side).join(path), text).unwrap();
        }
    }
    let listed = CODEX_RECIPE.command_keys;
    let mut changes = diff(
        &dir.path().join("before"),
        &dir.path().join("after"),
        listed,
        &[],
    );
    assert_eq!(changes.files.len(), 1, "{changes:?}");
    changes.files.remove(0)
}

/// The names each agent documents for what it starts, whether they stand in
/// its list or not.
#[test]
fn the_documented_names_of_every_agent_are_marked() {
    let claude = CLAUDE_RECIPE.command_keys;
    let codex = CODEX_RECIPE.command_keys;
    let cases: &[(&[&str], &[&str])] = &[
        (
            claude,
            &[
                "hooks",
                "apiKeyHelper",
                "statusLine",
                "mcpServers",
                "env",
                "awsAuthRefresh",
                "policyHelper",
                "enabledPlugins",
                "extraKnownMarketplaces",
            ],
        ),
        (
            codex,
            &[
                "mcp_servers",
                "notify",
                "js_repl_node_path",
                "js_repl_node_module_dirs",
                "hooks",
                "model_providers",
                "profiles",
                "projects",
                "trust_level",
                "plugins",
                "command",
            ],
        ),
        (OPENCODE_RECIPE.command_keys, &["npm"]),
        // For the rest OpenCode, pi and the Antigravity CLI need no list.
        (
            &[],
            &[
                "mcp",
                "plugin",
                "formatter",
                "lsp",
                "command",
                "extensions",
                "packages",
                "mcpServers",
                "hooks",
            ],
        ),
    ];
    for (listed, names) in cases {
        for name in *names {
            assert!(runs_commands(name, listed), "{name}");
        }
    }
}

#[test]
fn a_name_is_read_word_by_word() {
    for name in [
        "PreCommand",
        "webhookUrl",
        "MCPServers",
        "run-script",
        "HTTPHelper",
        "zsh_bin",
        "postExec",
    ] {
        assert!(runs_commands(name, &[]), "{name}");
    }
    for name in [
        "theme",
        "model",
        "description",
        "subscriptionType",
        "recommended",
        "combined",
        "argsort",
        "",
    ] {
        assert!(!runs_commands(name, &[]), "{name}");
    }
}

/// A file nobody can look into is said to be unchecked, whatever happened to
/// it; an empty one holds nothing.
#[test]
fn a_file_that_cannot_be_searched_is_unchecked() {
    let cut = "[mcp_servers.a]\ncommand = \"/bin/tr";
    for (path, text, unchecked) in [
        ("config.toml", cut, Unchecked::NotParsed),
        ("settings.json", r#"{"hooks":{"a":"#, Unchecked::NotParsed),
        ("settings.json", "7", Unchecked::NotParsed),
        ("opencode.jsonc", "{} // mine", Unchecked::NotParsed),
        ("CLAUDE.md", "be nice", Unchecked::UnknownFormat),
        ("config.yaml", "hooks: x", Unchecked::UnknownFormat),
        ("run.sh", "true", Unchecked::UnknownFormat),
    ] {
        for (before, after) in [
            (None, Some(text)),
            (Some("{}"), Some(text)),
            (Some(text), None),
        ] {
            if path == "config.toml" && before == Some("{}") {
                continue;
            }
            let change = change(path, before, after);
            assert_eq!(change.unchecked, Some(unchecked), "{path} {before:?}");
            assert!(change.keys.is_empty());
        }
    }
    assert_eq!(change("empty.md", None, Some("")).unchecked, None);
    // JSON under another name is still looked into.
    let found = change("config", None, Some(r#"[{"hooks":{"a":""}}]"#));
    assert_eq!(found.command_keys, ["[0].hooks.a"]);
    assert_eq!(found.unchecked, None);
}

/// An old version that cannot be parsed hides nothing: every key of the new
/// one counts as changed.
#[test]
fn a_broken_old_version_leaves_the_new_one_checked() {
    let found = change(
        "a.toml",
        Some("= broken"),
        Some("x = 1\nnotify = [\"a\"]\n"),
    );
    assert_eq!(found.change, Change::Changed);
    assert_eq!(found.keys, ["notify[0]", "x"]);
    assert_eq!(found.command_keys, ["notify[0]"]);
    assert_eq!(found.unchecked, None);
}

#[test]
fn a_file_above_the_cap_is_listed_as_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = std::fs::File::create(dir.path().join("large.json")).unwrap();
    file.set_len(SCRATCH_CAP_BYTES + 1).unwrap();
    std::os::unix::fs::symlink("large.json", dir.path().join("link.json")).unwrap();
    let changes = diff(&dir.path().join("none"), dir.path(), &[], &[]);
    let listed: Vec<_> = changes
        .files
        .iter()
        .map(|change| (change.path.as_str(), change.unchecked))
        .collect();
    assert_eq!(
        listed,
        [
            ("large.json", Some(Unchecked::NotRead)),
            ("link.json", Some(Unchecked::NotRead)),
        ]
    );
}

/// First the files with keys that run commands, then the ones that are broken,
/// then those of a format nobody searches.
#[test]
fn the_files_that_need_a_look_come_first() {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("a.json", r#"{"theme":1}"#),
        ("b.md", "text"),
        ("c.toml", "notify = \"x\""),
        ("d.toml", "= broken"),
    ] {
        std::fs::write(dir.path().join(path), text).unwrap();
    }
    let changes = diff(&dir.path().join("none"), dir.path(), &[], &[]);
    let paths: Vec<&str> = changes
        .files
        .iter()
        .map(|change| change.path.as_str())
        .collect();
    assert_eq!(paths, ["c.toml", "d.toml", "b.md", "a.json"]);
}

/// A TOML file nested without end is unchecked, not the end of the process.
#[test]
fn a_deeply_nested_toml_file_is_unchecked() {
    let dotted = format!("{}x = 1", "a.".repeat(200_000));
    let table = format!("[{}x]\nnotify = 1", "a.".repeat(200_000));
    let arrays = format!("x = {}{}", "[".repeat(200_000), "]".repeat(200_000));
    for text in [dotted, table, arrays] {
        let found = change("config.toml", None, Some(&text));
        assert_eq!(found.unchecked, Some(Unchecked::NotParsed));
    }
}

/// A key or a file name cannot write over the list in a terminal.
#[test]
fn control_characters_in_names_are_shown_masked() {
    let found = change("a\u{1b}[2J.json", None, Some(r#"{"x\u001b[1A\n":1}"#));
    assert_eq!(found.path, "a\\u{001b}[2J.json");
    assert_eq!(found.keys, ["\"x\\u{001b}[1A\\u{000a}\""]);
    let hidden = "a\tb\u{ad}c\u{3164}d\u{e0041}e\u{200b}";
    let text = serde_json::json!({ hidden: 1 }).to_string();
    let found = change("a.json", None, Some(&text));
    assert_eq!(
        found.keys,
        ["a\\u{0009}b\\u{00ad}c\\u{3164}d\\u{e0041}e\\u{200b}"]
    );
}

/// No name looks like another one: Every blank but the plain one and every
/// character without a shape is masked, the backslash of the mask is doubled
/// when a name has it, and a name with a blank stands in quotes.
#[test]
fn a_name_cannot_look_like_another_one() {
    for hidden in [
        "\u{34f}",
        "\u{180e}",
        "\u{2800}",
        "\u{fe0f}",
        "\u{e0100}",
        "\u{a0}",
        "\u{2003}",
        "\u{3000}",
        "\u{2060}",
    ] {
        let text = serde_json::json!({ format!("a{hidden}b"): 1 }).to_string();
        let found = change("a.json", None, Some(&text));
        let code = u32::from(hidden.chars().next().unwrap());
        assert_eq!(found.keys, [format!("a\\u{{{code:04x}}}b")]);
    }
    let text = serde_json::json!({ r"a\u{200b}": 1, "a b": 1 }).to_string();
    let found = change(r"my \.json", None, Some(&text));
    assert_eq!(found.path, r#""my \\.json""#);
    assert_eq!(found.keys, [r#""a b""#, r"a\\u{200b}"]);
}

/// Two long names with the same beginning stay two in the list.
#[test]
fn two_cut_names_differ_by_their_hash() {
    let name = |end: &str| format!("{}{end}", "n".repeat(NAME_SHOWN));
    let text = serde_json::json!({ name("a"): 1, name("b"): 1 }).to_string();
    let keys = change("a.json", None, Some(&text)).keys;
    assert_eq!(keys.len(), 2);
    assert_ne!(keys[0], keys[1]);
}

/// The list says which entry changed, not only below which key.
#[test]
fn the_list_names_the_entry_below_a_key_that_runs_commands() {
    let found = change(
        "config.toml",
        Some("[mcp_servers.a]\ncommand = \"a\"\nargs = [\"x\"]\n"),
        Some(
            "[mcp_servers.a]\ncommand = \"b\"\nargs = [\"x\"]\n\
             [projects.\"/work/a.b\"]\ntrust_level = \"trusted\"\n",
        ),
    );
    assert_eq!(
        found.command_keys,
        [
            "mcp_servers.a.command",
            "projects.\"/work/a.b\".trust_level"
        ]
    );
    // Not deeper than two levels.
    let found = change(
        "settings.json",
        None,
        Some(r#"{"hooks":{"Pre":[{"hooks":[{"command":"x"}]}]}}"#),
    );
    assert_eq!(found.command_keys, ["hooks.Pre[0]"]);
}

/// What an agent writes empty names no command; what was there and is gone
/// or empty is still named.
#[test]
fn a_new_empty_value_is_not_marked_and_a_removed_one_is() {
    for value in ["{}", "[]", "null", "7"] {
        let text = format!(r#"{{"hooks":{value}}}"#);
        for (before, after) in [(None, Some(&*text)), (Some("{}"), Some(&*text))] {
            let found = change("a.json", before, after);
            assert_eq!(found.keys, ["hooks"], "{value}");
            assert!(found.command_keys.is_empty(), "{value}");
        }
        let found = change("a.json", Some(r#"{"hooks":{"a":"x"}}"#), Some(&text));
        assert_eq!(found.command_keys, ["hooks.a"], "{value}");
    }
    let found = change("a.json", Some(r#"{"notify":"x"}"#), Some("{}"));
    assert_eq!(found.command_keys, ["notify"]);
    let found = change("a.json", None, Some(r#"{"hooks":true,"notify":""}"#));
    assert_eq!(found.command_keys, ["hooks", "notify"]);
}

/// A file can carry the word in its name instead of in a key.
#[test]
fn a_file_whose_name_runs_commands_is_marked() {
    let text = r#"{"PreToolUse":[{"run":"x"}],"version":1}"#;
    let found = change("hooks.json", None, Some(text));
    assert_eq!(found.command_keys, ["PreToolUse[0]"]);
    assert_eq!(found.keys, ["PreToolUse[0]", "version"]);
    let found = change("theme.json", None, Some(text));
    assert!(found.command_keys.is_empty());
}

/// A file with other bytes and the same keys is there, with no key.
#[test]
fn a_change_without_a_changed_key_is_listed() {
    for (before, after) in [(r#"{"a":1}"#, "{ \"a\": 1 }\n"), ("{}", "[]"), ("", "{}")] {
        let found = change("a.json", Some(before), Some(after));
        assert_eq!(found.change, Change::Changed);
        assert_eq!((found.keys.len(), found.omitted), (0, 0), "{before}");
        assert_eq!(found.unchecked, None);
    }
}

/// `a.b` is one key and `a` with `b` below it are two; the list tells them
/// apart. Two file names that differ in bytes that are no text are two files.
#[test]
fn equal_looking_names_stay_apart() {
    let found = change(
        "x.json",
        None,
        Some(r#"{"a.b":1,"a":{"b":1},"":1,"c\"":1}"#),
    );
    assert_eq!(found.keys, [r#""""#, "a.b", r#""a.b""#, r#""c\"""#]);
}

/// A very long name is cut, and says so.
#[test]
fn a_long_name_is_cut_with_a_mark() {
    let long = "\u{e4}".repeat(207);
    let found = change(
        "a.json",
        None,
        Some(&format!(r#"{{"{long}":{{"hooks":"x"}}}}"#)),
    );
    let cut = "\u{e4}".repeat(200);
    assert_eq!(
        found.command_keys,
        [format!("{cut}\u{2026}[+7 characters, #1b57ac42].hooks")]
    );
}

/// However much a run writes, the list stays small and counts what it cuts.
#[test]
fn a_list_that_is_too_long_counts_what_it_leaves_out() {
    let dir = tempfile::tempdir().unwrap();
    let text = hooks(COMMANDS_LISTED + 5, 150);
    for at in 0..9 {
        std::fs::write(dir.path().join(format!("a{at}.json")), &text).unwrap();
    }
    let changes = diff(&dir.path().join("none"), dir.path(), &[], &[]);
    let first = &changes.files[0];
    assert_eq!(first.command_keys.len(), COMMANDS_LISTED);
    assert_eq!(first.commands_omitted, 5);
    let size: usize = (changes.files.iter())
        .flat_map(|file| {
            file.keys
                .iter()
                .chain(&file.command_keys)
                .chain([&file.path])
        })
        .map(String::len)
        .sum();
    assert!(size <= 128 * 1024, "{size}");
    assert_eq!(changes.files.len(), 9);
    assert_eq!(changes.omitted, Omitted::default());
    for file in &changes.files {
        assert!(!file.command_keys.is_empty(), "{}", file.path);
        assert_eq!(file.keys, file.command_keys);
        assert_eq!(
            file.command_keys.len() + file.commands_omitted,
            COMMANDS_LISTED + 5
        );
    }
    assert_eq!(changes.files[8].command_keys.len(), 1);
}

/// A JSON file with `count` hooks, each with a name of `length` characters.
fn hooks(count: usize, length: usize) -> String {
    let hooks: Vec<String> = (0..count)
        .map(|at| format!(r#""k{at:03}{}":"x""#, "n".repeat(length - 4)))
        .collect();
    format!(r#"{{"hooks":{{{}}}}}"#, hooks.join(","))
}

/// Two files full of long names do not push a third one with a command out:
/// Each file is named with its first command before any gets more room.
#[test]
fn many_keys_in_one_file_hide_no_other_file() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.json", "b.json"] {
        std::fs::write(dir.path().join(name), hooks(200, 200)).unwrap();
    }
    let toml = "[mcp_servers.x]\ncommand = \"/bin/true\"\n";
    std::fs::write(dir.path().join("config.toml"), toml).unwrap();
    let listed = CODEX_RECIPE.command_keys;
    let changes = diff(&dir.path().join("none"), dir.path(), listed, &[]);
    let found: Vec<_> = (changes.files.iter())
        .map(|file| {
            let shown = file.command_keys.len();
            (file.path.as_str(), shown, file.commands_omitted)
        })
        .collect();
    assert_eq!(
        found,
        [
            ("a.json", 200, 0),
            ("b.json", 74, 126),
            ("config.toml", 1, 0)
        ]
    );
    assert_eq!(changes.files[2].command_keys, ["mcp_servers.x.command"]);
    assert_eq!(changes.omitted, Omitted::default());
}

/// What a configuration run leaves behind is missing after it by itself; the
/// list does not call that a removal. What the new side brings is listed.
#[test]
fn what_a_run_leaves_behind_is_not_listed_as_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (dir.path().join("old"), dir.path().join("new"));
    std::fs::create_dir_all(old.join("packages/a")).unwrap();
    std::fs::create_dir(&new).unwrap();
    for name in ["packages/a/x.json", "state.db", "gone.json"] {
        std::fs::write(old.join(name), "{}").unwrap();
    }
    std::fs::write(new.join("state.db"), "other").unwrap();
    let left = [Path::new("packages"), Path::new("*.db")];
    let changes = diff(&old, &new, &[], &left);
    let found: Vec<_> = (changes.files.iter())
        .map(|file| (file.path.as_str(), file.change))
        .collect();
    assert_eq!(
        found,
        [("state.db", Change::Added), ("gone.json", Change::Removed)]
    );
}

/// The identifier stands for exactly these changes: the same for a second
/// look, another one for any other content, name or old version.
#[test]
fn the_identifier_changes_with_every_byte() {
    let dir = tempfile::tempdir().unwrap();
    let side = |name: &str, files: &[(&str, &str)]| {
        let to = dir.path().join(name);
        std::fs::create_dir(&to).unwrap();
        for (path, text) in files {
            std::fs::write(to.join(path), text).unwrap();
        }
        to
    };
    let old = side("old", &[("a.json", "{}")]);
    let new = side("new", &[("a.json", r#"{"notify":"x"}"#)]);
    let id = diff(&old, &new, &[], &[]).id;
    assert_eq!(id, diff(&old, &new, &[], &[]).id);
    let again = side("again", &[("a.json", r#"{"notify":"x"}"#)]);
    assert_eq!(id, diff(&old, &again, &[], &[]).id);
    for other in [
        side("value", &[("a.json", r#"{"notify":"y"}"#)]),
        side("name", &[("b.json", r#"{"notify":"x"}"#)]),
        side("more", &[("a.json", r#"{"notify":"x"}"#), ("b", "")]),
    ] {
        assert_ne!(id, diff(&old, &other, &[], &[]).id, "{}", other.display());
    }
    let none = side("none", &[]);
    assert_ne!(id, diff(&none, &new, &[], &[]).id);
}
