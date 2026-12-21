#!/usr/bin/env python3
"""Tests for tools/check_terms.py (run: python3 tools/tests/check_terms_test.py)."""

from __future__ import annotations

import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import check_terms  # noqa: E402  (the path above makes it importable)

# A replacement table in the shape of docs/GLOSSARY.md, with the rows the
# tests need: plain words, a phrase list, a parenthesis that only explains,
# quoted phrases instead of a bare word, identifiers that stay, German nouns
# that count only as written (#169).
GLOSSARY = """# Glossary

## Replacement table

Some prose.

<!-- lang: de -->
| # | Old (en) | Old (de) | New (en) | New (de) | Stays | CLI |
|---|---|---|---|---|---|---|
| 1 | held | angehalten | waits for a decision | wartet auf Entscheidung | `held`, `FlowState::Held`, `hold.*`; "Held to the Seatbelt profile" | 5 |
| 3 | Intercept (name of the view) | Anhalten (noun: „Anhalten", „Anhaltens") | Decisions | Entscheidungen | `humanitl intercept` | 6 |
| 4 | disposable, disposable sandbox | Wegwerf | working copy | Arbeitskopie | `sandbox.mode = "disposable"`, `--disposable` | 6 |
| 5 | run (as a noun for a session: "disposable run", "the last run", "the run", "this run") | Lauf (noun: „Lauf", „Laufs", „Läufe"), Wegwerf-Lauf | session | Session | the command `humanitl run` | 6 |
| 7 | detach | abhängen | keep running in the background | im Hintergrund weiterlaufen lassen | `terminal.on_close = "detach"` | 6 |
| 8 | attach | anhängen | open again | wieder öffnen | `humanitl sandbox attach` | 11 |
| 9 | daemon | Daemon | background service | Hintergrunddienst | `humanitld`, `humanitl daemon …`, the codes `DAEMON_*` | 98 |
| 17 | – | Sitzung | – | Session | – | – |
| | **Total** | | | | | **170** |
<!-- /lang -->

## Deviations

| not | a | table | we | read |
"""

SURFACES = """
[surfaces.cli]
status = "enforced"
language = "en"
kind = "rust"
include = ["src/**/*.rs"]
exclude = []

[surfaces.docs-de]
status = "pending"
language = "de"
kind = "markdown"
include = ["de/**/*.md"]
exclude = []
"""

# The commands the generated reference page names.
CLI_REFERENCE = """# CLI

- [`humanitl run`](#humanitl-run)
- [`humanitl daemon`](#humanitl-daemon)
- [`humanitl daemon status`](#humanitl-daemon-status)
- [`humanitl daemon install`](#humanitl-daemon-install)
- [`humanitl intercept`](#humanitl-intercept)
- [`humanitl intercept status`](#humanitl-intercept-status)
- [`humanitl sandbox attach`](#humanitl-sandbox-attach)
"""

FAILURES: list[str] = []


def expect(condition: bool, what: str) -> None:
    if not condition:
        FAILURES.append(what)


def tree(files: dict[str, str], surfaces: str = SURFACES) -> Path:
    """A throwaway repository with a glossary, the surfaces and [files]."""
    root = Path(tempfile.mkdtemp(prefix="terms-"))
    files = {
        "docs/GLOSSARY.md": GLOSSARY,
        "tools/terms-surfaces.toml": surfaces,
        "docs/reference/cli.md": CLI_REFERENCE,
        **files,
    }
    for name, text in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    return root


def run(root: Path, *extra: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(ROOT / "tools" / "check_terms.py"), "--root", str(root), *extra],
        capture_output=True, text=True, check=False,
    )


def found(root: Path) -> list[tuple[str, int, str]]:
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    return [(o.path, o.line, o.word.lower()) for o in result.occurrences["cli"]]


def test_the_table_is_read_from_the_glossary() -> None:
    root = tree({})
    rows = {row.number: row for row in check_terms.load_rows(root / "docs/GLOSSARY.md")}
    expect(sorted(rows) == ["1", "17", "3", "4", "5", "7", "8", "9"], f"rows: {sorted(rows)}")
    expect(rows["3"].old["en"] == ("Intercept",), f"row 3: {rows['3'].old}")
    expect(rows["5"].old["en"] == ("disposable run", "the last run", "the run", "this run"),
           f"a parenthesis with quotes names the phrases: {rows['5'].old}")
    expect(rows["4"].old["en"] == ("disposable", "disposable sandbox"), f"row 4: {rows['4'].old}")
    expect(rows["17"].old["en"] == (), f"a dash is no word: {rows['17'].old}")
    expect(rows["5"].old["de"] == ("Lauf", "Laufs", "Läufe", "Wegwerf-Lauf"),
           f"a noun note names the forms: {rows['5'].old}")
    expect(rows["5"].nouns["de"] == {"Lauf", "Laufs", "Läufe"}, f"row 5 nouns: {rows['5'].nouns}")
    expect(rows["3"].old["de"] == ("Anhalten", "Anhaltens"), f"row 3 de forms: {rows['3'].old}")
    expect(rows["3"].nouns["de"] == {"Anhalten", "Anhaltens"}, f"row 3 nouns: {rows['3'].nouns}")
    bare = check_terms.old_cell("Daemon (old name; noun)")
    expect(bare == (("Daemon",), frozenset({"Daemon"})), f"a bare noun note keeps the word: {bare}")
    expect(rows["5"].nouns["en"] == frozenset(), f"the English row 5 is no noun note: {rows['5'].nouns}")
    expect("humanitl daemon" in rows["9"].stays, f"the ellipsis goes: {rows['9'].stays}")
    expect("Held to the Seatbelt profile" in rows["1"].stays, f"quotes stay: {rows['1'].stays}")


def test_an_old_word_in_a_help_text_fails_with_file_line_and_replacement() -> None:
    root = tree({"src/cli.rs": (
        "#[derive(Debug, Subcommand)]\n"
        "pub enum Cmd {\n"
        "    /// List the held requests.\n"
        "    List,\n"
        "}\n"
        "fn note() -> &'static str {\n"
        "    \"the daemon is not reachable\"\n"
        "}\n"
    )})
    output = run(root)
    expect(output.returncode == 1, f"exit {output.returncode}: {output.stderr}")
    expect('src/cli.rs:3: old word "held"' in output.stderr, output.stderr)
    expect('use "waits for a decision"' in output.stderr, output.stderr)
    expect("replacement table row 1" in output.stderr, output.stderr)
    expect('src/cli.rs:7: old word "daemon"' in output.stderr, output.stderr)


def test_a_help_string_in_an_attribute_is_read() -> None:
    root = tree({"src/cli.rs": (
        "#[derive(Debug, Parser)]\n"
        "#[command(about = \"Decide the held requests\")]\n"
        "pub struct Cli {\n"
        "    #[arg(long, help = \"Ask the daemon [y/N]\", conflicts_with = \"daemon\")]\n"
        "    pub x: bool,\n"
        "}\n"
        "#[cfg(not(test))]\n"
        "fn shown() -> &'static str { \"the daemon\" }\n"
    )})
    expect(found(root) == [("src/cli.rs", 2, "held"), ("src/cli.rs", 4, "daemon"),
                           ("src/cli.rs", 8, "daemon")],
           f"attribute texts: {found(root)}")


def test_backticks_stays_and_placeholders_are_not_reported() -> None:
    root = tree({"src/cmd.rs": (
        "fn a() {\n"
        "    let _ = \"run `humanitl daemon install` and `held` first\";\n"
        "    let _ = \"start with --disposable or sandbox.mode = \\\"disposable\\\" now\";\n"
        "    let _ = format!(\"FlowState::Held is {daemon} and DAEMON_001 here\");\n"
        "    let _ = \"Held to the Seatbelt profile, see humanitl daemon status\";\n"
        "    let _ = \"see humanitl intercept status\";\n"
        "}\n"
    )})
    expect(found(root) == [], f"exempt uses were reported: {found(root)}")


def test_a_bare_identifier_in_the_stays_column_exempts_only_quoted_uses() -> None:
    root = tree({"src/cmd.rs": "fn a() {\n    let _ = \"2 held, 1 decided\";\n}\n"})
    expect(found(root) == [("src/cmd.rs", 2, "held")], f"bare held: {found(root)}")


def test_test_modules_and_their_files_are_not_reported() -> None:
    root = tree({
        "src/lib.rs": (
            "fn shown() {}\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    fn t() { assert_eq!(x, \"held request\"); let _ = '{'; }\n"
            "}\n"
            "#[cfg(test)]\n"
            "mod more;\n"
            "fn after() -> &'static str { \"the daemon answered\" }\n"
        ),
        "src/more.rs": "fn t() { let _ = \"the daemon\"; }\n",
        "src/more/deeper.rs": "fn t() { let _ = \"the daemon\"; }\n",
        "src/tests/fixture.rs": "fn t() { let _ = \"the daemon\"; }\n",
    })
    expect(found(root) == [("src/lib.rs", 8, "daemon")],
           f"only the literal after the test module counts: {found(root)}")


def test_a_german_word_on_an_english_surface_is_not_reported() -> None:
    root = tree({
        "src/cmd.rs": "fn a() { let _ = \"die Sitzung und die Wegwerf-Sandbox\"; }\n",
        "de/page.md": "Die Sitzung läuft in der Wegwerf-Sandbox.\n\n```\nSitzung im Code\n```\n",
    })
    expect(found(root) == [], f"German on the English surface: {found(root)}")
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    words = sorted(o.word for o in result.occurrences["docs-de"])
    expect(words == ["Sitzung", "Wegwerf"], f"the German surface counts German words: {words}")


EN_DOCS = SURFACES + """
[surfaces.docs-en]
status = "enforced"
language = "en"
kind = "markdown"
include = ["en/**/*.md"]
exclude = []
"""


def docs_found(root: Path) -> list[tuple[str, int, str]]:
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    return [(o.path, o.line, o.word.lower()) for o in result.occurrences["docs-en"]]


def test_link_targets_in_markdown_are_names() -> None:
    root = tree({"en/page.md": (
        "See [the guide](guides/agent-daemon.md) and [run](#humanitl-daemon).\n"
        "[ref]: ../SECURITY.md#the-daemon\n"
        "Docs at https://example.org/tools/intercept-messages and <https://x.org/held>.\n"
        '<img src="img/held.png" srcset="img/intercept-light.png" alt="A held request">\n'
        "The [daemon guide](daemon.md) is prose in its text.\n"
    )}, EN_DOCS)
    expect(docs_found(root) == [("en/page.md", 4, "held"), ("en/page.md", 5, "daemon")],
           f"targets are names, link text and alt are prose: {docs_found(root)}")


def test_the_marker_stands_in_an_html_comment_in_markdown() -> None:
    root = tree({"en/page.md": (
        "<!-- terms: keep: quotes the screenshot -->\n"
        "The card reads 'Held because no rule matches'.\n"
        "The daemon. <!-- terms: keep: the old name, quoted -->\n"
        "<!-- terms: keep -->\n"
        "The daemon.\n"
    )}, EN_DOCS)
    expect(docs_found(root) == [("en/page.md", 5, "daemon")], f"markdown marker: {docs_found(root)}")


def test_a_phrase_is_inflected_on_its_last_word() -> None:
    root = tree({"en/page.md": "Two disposable sandboxes ran; the last runs were green.\n"}, EN_DOCS)
    words = [w for _, _, w in docs_found(root)]
    expect(words == ["disposable sandboxes", "the last runs"],
           f"the plural of a phrase is the phrase: {words}")


def test_the_marker_needs_a_reason() -> None:
    root = tree({"src/cmd.rs": (
        "fn a() {\n"
        "    status(\"Intercept\"); // terms: keep: the name of the RPC\n"
        "    // terms: keep: the name of the RPC, on the line above\n"
        "    status(\"Intercept\");\n"
        "    status(\"Intercept\"); // terms: keep\n"
        "}\n"
    )})
    expect(found(root) == [("src/cmd.rs", 5, "intercept")], f"marker: {found(root)}")
    output = run(root)
    expect("needs a reason" in output.stderr, output.stderr)


def test_identifier_literals_and_comments_outside_clap_are_skipped() -> None:
    root = tree({"src/cmd.rs": (
        "/// The daemon, a doc comment of no clap item.\n"
        "fn a() {\n"
        "    // the daemon in a comment\n"
        "    match x { \"daemon\" => 1, \"held\" => 2, \"daemon.sock\" => 3 }\n"
        "    let _ = r#\"a raw \"held\" string\"#;\n"
        "}\n"
    )})
    expect(found(root) == [("src/cmd.rs", 5, "held")], f"skips: {found(root)}")


def test_a_backtick_quote_may_run_over_doc_lines() -> None:
    root = tree({"src/cli.rs": (
        "#[derive(Args)]\n"
        "pub struct A {\n"
        "    /// Remove the unit `humanitl daemon\n"
        "    /// install` wrote, after `held\n"
        "    /// requests` are gone.\n"
        "    pub x: bool,\n"
        "}\n"
    )})
    expect(found(root) == [], f"a quote over two lines: {found(root)}")


def test_a_pending_surface_counts_and_never_fails() -> None:
    root = tree({"de/page.md": "Die Sitzung.\n"})
    output = run(root)
    expect(output.returncode == 0, f"exit {output.returncode}: {output.stderr}")
    expect("docs-de 1" in output.stdout, output.stdout)
    counts = run(root, "--counts")
    expect("| 17 | Sitzung | 0 | 1 |" in counts.stdout, counts.stdout)


def test_run_as_a_noun_fails_and_the_verb_and_command_stay() -> None:
    root = tree({"src/cmd.rs": (
        "fn a() {\n"
        "    let _ = \"after the run the changes wait\";\n"
        "    let _ = \"the same as sandbox.mode = direct for this run\";\n"
        "    let _ = \"run the agent; the running session; commands that run\";\n"
        "    let _ = \"start it with humanitl run --direct\";\n"
        "    let _ = \"the configuration run of claude\";\n"
        "}\n"
    )})
    expect(found(root) == [("src/cmd.rs", 2, "the run"), ("src/cmd.rs", 3, "this run")],
           f"run as a noun: {found(root)}")


def test_a_plain_word_literal_is_text_unless_the_code_compares_it() -> None:
    root = tree({"src/cmd.rs": (
        "fn a(x: &str) {\n"
        "    println!(\"daemon\");\n"
        "    let label = || \"global\".to_owned();\n"
        "    if x == \"daemon\" {}\n"
        "    match x { \"held\" | \"depot\" => {}, _ => {} }\n"
        "    let _ = json!({ \"daemon\": 1 });\n"
        "    let _ = [\"daemon.sock\", \"state:held\"];\n"
        "}\n"
        "#[derive(Args)]\n"
        "pub struct A {\n"
        "    #[arg(value_parser = [\"host\", \"depot\"])]\n"
        "    pub source: String,\n"
        "}\n"
    ), "docs/GLOSSARY.md": GLOSSARY.replace(
        "| 17 | – | Sitzung |",
        "| 14 | global (a setting level) | global | Mine (all projects) | Meins | `Origin::Global` | 1 |\n"
        "| 6 | depot | Depot | installed in isolation | isoliert installiert | `agents.<id>.source` | 20 |\n"
        "| 17 | – | Sitzung |",
    )})
    expect(found(root) == [("src/cmd.rs", 2, "daemon"), ("src/cmd.rs", 3, "global")],
           f"plain word literals: {found(root)}")


def test_a_command_exempts_only_a_command_line() -> None:
    root = tree({"src/cmd.rs": (
        "fn a() {\n"
        "    let _ = \"The humanitl daemon crashed\";\n"
        "    let _ = \"humanitl daemon install writes the unit\";\n"
        "    let _ = \"Open it again: humanitl sandbox attach\";\n"
        "    let _ = \"ask humanitl daemon --json or humanitl daemon status\";\n"
        "    let _ = \"humanitl daemon\";\n"
        "    let _ = \"see humanitl daemon helper for it\";\n"
        "}\n"
    )})
    expect(found(root) == [("src/cmd.rs", 2, "daemon"), ("src/cmd.rs", 7, "daemon")],
           f"command lines: {found(root)}")


def test_inflected_forms_fail_too() -> None:
    root = tree({"src/cmd.rs": (
        "fn a() {\n"
        "    let _ = \"Detached; two daemons\";\n"
        "    let _ = \"one terminal attached, it attaches\";\n"
        "    let _ = \"a detachment of the daemonic\";\n"
        "}\n"
    )})
    expect(sorted(found(root)) == [("src/cmd.rs", 2, "daemons"), ("src/cmd.rs", 2, "detached"),
                                   ("src/cmd.rs", 3, "attached"), ("src/cmd.rs", 3, "attaches")],
           f"inflections: {found(root)}")


DE_DOCS = SURFACES.replace('status = "pending"', 'status = "enforced"')


def de_found(text: str) -> list[tuple[int, str]]:
    root = tree({"de/page.md": text}, DE_DOCS)
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    return [(o.line, o.word) for o in result.occurrences["docs-de"]]


def test_german_verbs_pass_and_the_old_nouns_fail() -> None:
    # #169: the verbs "laufen" and "anhalten" share their stems with the old
    # nouns "Lauf" and "Anhalten"; only the nouns are old words.
    verbs = (
        "Die Session läuft weiter.\n\n"
        "Anfragen anhalten.\n\n"
        "Die Sessions laufen, und der Agent braucht es zum Laufen.\n\n"
        "Im Laufe der Zeit laufe ich los.\n"
    )
    expect(de_found(verbs) == [], f"German verbs were reported: {de_found(verbs)}")
    nouns = (
        "Das war der letzte Lauf.\n\n"
        "Das ist ein Wegwerf-Lauf.\n\n"
        "Die Läufe des Tages und die Ansicht Anhalten.\n\n"
        "Die Mitte des Anhaltens.\n"
    )
    expect(sorted(de_found(nouns)) == [(1, "Lauf"), (3, "Wegwerf"), (3, "Wegwerf-Lauf"),
                                       (5, "Anhalten"), (5, "Läufe"), (7, "Anhaltens")],
           f"the old nouns: {de_found(nouns)}")


ARB_SURFACES = """
[surfaces.arb-de]
status = "enforced"
language = "de"
kind = "arb"
include = ["l10n/app_de.arb"]
exclude = []
exclude_keys = ["diag[A-Z]*[0-9][0-9][0-9]*"]

[surfaces.arb-de.keep]
commonHold = { word = "Anhalten", reason = "the verb stays" }

[surfaces.arb-diag-de]
status = "pending"
language = "de"
kind = "arb"
include = ["l10n/app_de.arb"]
exclude = []
include_keys = ["diag[A-Z]*[0-9][0-9][0-9]*"]
"""

ARB_DE = """{
  "@@locale": "de",
  "commonHold": "Anhalten, nicht beim Daemon",
  "shellNavIntercept": "Anhalten",
  "setupConnecting": "Verbinde mit dem {daemon}",
  "diagDAEMON001Title": "Daemon nicht erreichbar",
  "trayTooltipOffline": "Der Daemon antwortet nicht",
  "diagSeverityError": "Daemon-Fehler",
  "diagnosticUntranslated": "Wortlaut des Daemon"
}
"""


def test_arb_keys_are_split_by_the_code_glob_and_keep_spares_one_word() -> None:
    root = tree({"l10n/app_de.arb": ARB_DE}, ARB_SURFACES)
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    app = sorted((o.line, o.word) for o in result.occurrences["arb-de"])
    # Line 3: the kept "Anhalten" is spared, the "Daemon" beside it is not.
    # Lines 8 and 9: diagSeverity… and diagnostic… carry no code and stay.
    expect(app == [(3, "Daemon"), (4, "Anhalten"), (7, "Daemon"), (8, "Daemon"), (9, "Daemon")],
           f"app keys: {app}")
    diag = [(o.line, o.word) for o in result.occurrences["arb-diag-de"]]
    expect(diag == [(6, "Daemon")], f"only the code keys are their own surface: {diag}")
    output = run(root)
    expect(output.returncode == 1, f"exit {output.returncode}")
    expect("l10n/app_de.arb:4:" in output.stderr and "l10n/app_de.arb:3:" in output.stderr, output.stderr)


def test_an_arb_keep_needs_word_reason_and_a_message_that_carries_it() -> None:
    keep = 'commonHold = { word = "Anhalten", reason = "the verb stays" }'
    for broken, says in (
        ('commonHold = { word = "Anhalten", reason = " " }', "needs a reason"),
        ('commonHold = { reason = "the verb stays" }', "needs the word it keeps"),
        ('commonHold = "the verb stays"', "needs the word it keeps"),
        ('commonGone = { word = "Anhalten", reason = "x" }', "keep names no message 'commonGone'"),
        ('commonHold = { word = "Wegwerf", reason = "x" }', "no longer carries 'Wegwerf'"),
    ):
        output = run(tree({"l10n/app_de.arb": ARB_DE}, ARB_SURFACES.replace(keep, broken)))
        expect(output.returncode != 0 and says in output.stderr, f"{broken}: {output.stderr}")
    surfaces = SURFACES.replace('exclude = []\n\n[surfaces.docs-de]',
                                'exclude = []\nexclude_keys = ["diag*"]\n\n[surfaces.docs-de]')
    output = run(tree({}, surfaces))
    expect(output.returncode != 0 and "are for ARB and TOML files" in output.stderr, output.stderr)

TOML_SURFACES = """
[surfaces.catalog-en]
status = "enforced"
language = "en"
kind = "toml"
include = ["catalog/en.toml"]
exclude = []
exclude_keys = ["entries.*.keywords"]
"""

CATALOG_EN = """# A comment about the daemon is no text.
[categories]
daemon = "Daemon"

[entries."daemon.version"]
title = "Version"
help = "The background service of {daemon}, held by `humanitld`."
keywords = ["daemon", "version"]

[entries."hold.timeout_secs"]
title = "Hold timeout"
# terms: keep: the name of an old release, quoted as it was
details = "Called the daemon until 0.5."

[choices."sandbox.mode"]
disposable = ["Working copy", "disposable"]
"""


def test_a_toml_surface_reads_values_not_keys_and_skips_excluded_keys() -> None:
    root = tree({"catalog/en.toml": CATALOG_EN}, TOML_SURFACES)
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    occurrences = sorted((o.line, o.word) for o in result.occurrences["catalog-en"])
    # Line 3: a category label. Line 7: "held" in prose, while the placeholder
    # and the backticks stay. Line 8: the keywords are excluded. Line 13: the
    # marker above spares it. Line 16: every string of an array is read. The
    # keys (`daemon`, `daemon.version`, `disposable`) and the comment are
    # names.
    expect(occurrences == [(3, "Daemon"), (7, "held"), (16, "disposable")], f"toml: {occurrences}")
    output = run(root)
    expect(output.returncode == 1 and "catalog/en.toml:3:" in output.stderr, output.stderr)
    root = tree({"catalog/en.toml": CATALOG_EN}, TOML_SURFACES.replace('exclude_keys = ["entries.*.keywords"]\n', ""))
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    lines = [o.line for o in result.occurrences["catalog-en"]]
    expect(lines.count(8) == 1, f"without the exclusion the keywords are read: {lines}")


def test_keep_is_for_arb_and_broken_toml_is_refused() -> None:
    surfaces = TOML_SURFACES + '\n[surfaces.catalog-en.keep]\ntitle = { word = "Daemon", reason = "x" }\n'
    output = run(tree({"catalog/en.toml": CATALOG_EN}, surfaces))
    expect(output.returncode != 0 and "keep is for ARB files" in output.stderr, output.stderr)
    output = run(tree({"catalog/en.toml": "title = \"unclosed\n"}, TOML_SURFACES))
    expect(output.returncode != 0 and "catalog/en.toml" in output.stderr, output.stderr)


# An inline table, an array of tables with a subtable, and a multi-line
# string whose lines look like a header and a key (#284).
CATALOG_SHAPES = '''[entries]
inline = { title = "Version", help = "The daemon answers." }
notes = """
[choices]
help = "not a key"
"""
after = "held after the block"

[[servers]]
name = "first daemon"

[[servers]]
name = "second"
[servers.extra]
help = "a held one"

[strings]
literal = \'\'\'
title = "daemon"
\'\'\'
'''


def test_a_toml_surface_finds_the_line_of_inline_tables_arrays_and_after_blocks() -> None:
    root = tree({"catalog/en.toml": CATALOG_SHAPES}, TOML_SURFACES)
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    occurrences = sorted((o.line, o.word) for o in result.occurrences["catalog-en"])
    # Line 2: the inline table at its key. Line 7: the key after a multi-line
    # string, whose lines `[choices]` and `help = …` are content. Line 10:
    # the first table of an array; line 15: the subtable of the second. The
    # literal block (lines 18 to 20) is read as one value at its key.
    expect(occurrences == [(2, "daemon"), (7, "held"), (10, "daemon"), (15, "held"), (18, "daemon")],
           f"toml lines: {occurrences}")
    index = check_terms.toml_index(CATALOG_SHAPES)
    expect(("choices", "help") not in index and ("help",) not in index and ("strings", "title") not in index,
           f"content of a multi-line string is no key: {sorted(map(str, index))}")


def test_a_toml_value_without_a_line_is_refused() -> None:
    root = tree({"catalog/en.toml": CATALOG_EN}, TOML_SURFACES)
    original = check_terms.toml_index
    check_terms.toml_index = lambda source: {}
    try:
        check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    except SystemExit as stop:
        expect("no line found for the value of 'categories.daemon'" in str(stop), f"the refusal: {stop}")
    else:
        FAILURES.append("a value without a line must be refused, not put on line 1")
    finally:
        check_terms.toml_index = original


def test_the_toml_marker_counts_only_in_a_comment() -> None:
    catalog = (
        '[entries.a]\n'
        'title = "terms: keep: in the string, the daemon"\n'
        'help = "The daemon # terms: keep: still the string"\n'
        'details = "The daemon." # terms: keep: an old release name\n'
    )
    root = tree({"catalog/en.toml": catalog}, TOML_SURFACES)
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    lines = sorted(o.line for o in result.occurrences["catalog-en"])
    expect(lines == [2, 3], f"a marker inside a string keeps nothing: {lines}")
    expect(check_terms.toml_comment('k = "a # b" # c') == " c", check_terms.toml_comment('k = "a # b" # c'))


WHY_SURFACES = """
[surfaces.cli]
status = "enforced"
language = "en"
kind = "rust"
select = "why"
include = ["src/**/*.rs"]
exclude = []
"""


def test_a_why_surface_reads_only_the_sentences_of_a_diagnostic() -> None:
    root = tree({"src/lib.rs": (
        "fn a() -> Result<(), Diagnostic> {\n"
        "    println!(\"the daemon is up\");\n"
        "    Diagnostic::builder(X, S)\n"
        "        .why(format!(\"the daemon {} is gone\", name))\n"
        "        .fix(FixAction::CopyCommand(\"restart the daemon\".into()))\n"
        "        .build()\n"
        "}\n"
        "fn b() {\n"
        "    let why = match x { A => \"the last run\", B => \"plain\" };\n"
        "    let reason = format!(\"the daemon is locked\");\n"
        "    let note = \"a held request\";\n"
        "    builder.why(why).why(reason.to_owned());\n"
        "    builder.why(\"(\"); let other = \"the daemon after a paren\";\n"
        "}\n"
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    fn t() { b.why(\"the daemon in a test\"); }\n"
        "}\n"
    )}, WHY_SURFACES)
    expect(found(root) == [("src/lib.rs", 4, "daemon"), ("src/lib.rs", 9, "the last run"),
                           ("src/lib.rs", 10, "daemon")],
           f"only the why sentences count: {found(root)}")


def test_a_why_assigned_or_set_as_a_field_is_read_too() -> None:
    root = tree({"src/lib.rs": (
        "struct Refusal { why: String, note: String }\n"
        "fn a(mut diag: Diagnostic) {\n"
        "    diag.why = format!(\"{} (from {}): the daemon ignores it\", x, y);\n"
        "    diag.why += \"; the last run too\";\n"
        "    let r = Refusal { why: \"the daemon refused\".into(), note: \"the daemon\".into() };\n"
        "    let same = diag.why == \"the daemon\";\n"
        "    let note = \"a held request\";\n"
        "}\n"
    )}, WHY_SURFACES)
    expect(found(root) == [("src/lib.rs", 3, "daemon"), ("src/lib.rs", 4, "the last run"),
                           ("src/lib.rs", 5, "daemon")],
           f"assignments and fields count, the next field and a comparison do not: {found(root)}")


def test_what_a_diagnostic_helper_builds_is_read() -> None:
    root = tree({
        "src/sandbox/work_dir.rs": (
            "pub fn work_dir_refused(dir: &Path, why: &str) -> Diagnostic {\n"
            "    tracing::warn!(\"the daemon refused a folder\");\n"
            "    let shown = format!(\"{} (a disposable folder)\", dir.display());\n"
            "    Diagnostic::builder(X, S).why(format!(\"{shown}: {why}\")).build()\n"
            "}\n"
            "fn boxed(x: u8)\n"
            "    -> Box<humanitl_core_types::Diagnostic>\n"
            "{\n"
            "    Box::new(refused(\"the last run\"))\n"
            "}\n"
            "fn builder() -> DiagnosticBuilder<HasWhy> { b(\"a held request\") }\n"
            "fn maybe() -> Option<Diagnostic> { None.or(Some(\"the daemon\")) }\n"
            "fn wrapped() -> Result<(), Diagnostic> { let note = \"the daemon\"; Ok(()) }\n"
            "fn text() -> String { \"the daemon\".to_owned() }\n"
        ),
        "src/ipc/work_dir.rs": (
            "fn check(dir: &Path) -> Result<(), Diagnostic> {\n"
            "    println!(\"the daemon checks\");\n"
            "    Err(work_dir_refused(dir, \"a disposable folder is absolute\"))\n"
            "        .or_else(|_| Self::work_dir_refused(dir, &format!(\"the daemon {x}\")))\n"
            "        .or_else(|_| other_refused(dir, \"the daemon\"))\n"
            "}\n"
        ),
    }, WHY_SURFACES)
    expect(found(root) == [("src/ipc/work_dir.rs", 3, "disposable"),
                           ("src/ipc/work_dir.rs", 4, "daemon"),
                           ("src/sandbox/work_dir.rs", 3, "disposable"),
                           ("src/sandbox/work_dir.rs", 9, "the last run"),
                           ("src/sandbox/work_dir.rs", 11, "held"),
                           ("src/sandbox/work_dir.rs", 12, "daemon")],
           f"the bodies of the helpers without their log lines and the arguments of their calls "
           f"count, a Result, a String and another function do not: {found(root)}")


def test_a_marked_sentence_helper_and_a_title_are_read() -> None:
    root = tree({"src/lib.rs": (
        "/// Says why.\n"
        "// terms: diagnostic: the sentence becomes the why\n"
        "#[must_use]\n"
        "fn reason(x: u8) -> String { format!(\"the daemon has {x}\") }\n"
        "fn plain(x: u8) -> String { format!(\"the daemon has {x}\") }\n"
        "fn a() -> Result<(), Diagnostic> {\n"
        "    let shown = reason(\"the last run\");\n"
        "    Err(Diagnostic::builder(X, S).title(\"Daemon gone\").why(shown).build())\n"
        "}\n"
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    fn plain() -> Diagnostic { d(\"the daemon in a test\") }\n"
        "}\n"
    )}, WHY_SURFACES)
    expect(found(root) == [("src/lib.rs", 4, "daemon"), ("src/lib.rs", 7, "the last run"),
                           ("src/lib.rs", 8, "daemon")],
           f"a marked helper, its call and a title count; a helper in a test module "
           f"does not make another function one: {found(root)}")


def test_a_local_named_inline_in_a_why_is_read() -> None:
    root = tree({"src/lib.rs": (
        "fn refuse(x: bool) -> Result<(), Diagnostic> {\n"
        "    let what = if x {\n"
        "        \"the daemon session\".to_owned()\n"
        "    } else {\n"
        "        format!(\"the last run of {}\", y)\n"
        "    };\n"
        "    let other = \"the daemon elsewhere\";\n"
        "    Err(Diagnostic::builder(X, S).why(format!(\"{what}, and {other:?} too\")).build())\n"
        "}\n"
        "fn later() {\n"
        "    let what = \"the daemon of another function\";\n"
        "    let unused = \"the daemon unnamed\";\n"
        "    println!(\"{what}\");\n"
        "}\n"
    )}, WHY_SURFACES)
    expect(found(root) == [("src/lib.rs", 3, "daemon"), ("src/lib.rs", 5, "the last run"),
                           ("src/lib.rs", 7, "daemon")],
           f"the locals the why names inline count, those of another function do not: {found(root)}")


def test_the_areas_of_the_register_are_names() -> None:
    root = tree({"src/codes.rs": (
        "static AREAS: &[AreaInfo] = &[AreaInfo { area: \"daemon\", prefix: \"DAEMON\" }];\n"
        "registry! {\n"
        "    DAEMON_001 => \"daemon\", \"Daemon not reachable\", \"#daemon_001\",\n"
        "        \"The client finds no socket.\",\n"
        "        \"Start it.\";\n"
        "}\n"
    )})
    expect(found(root) == [("src/codes.rs", 3, "daemon")], f"only the title counts: {found(root)}")


def test_select_is_for_rust_surfaces_only() -> None:
    surfaces = SURFACES.replace('kind = "markdown"\n', 'kind = "markdown"\nselect = "why"\n')
    output = run(tree({}, surfaces))
    expect(output.returncode != 0 and "select must be" in output.stderr, output.stderr)
    output = run(tree({}, WHY_SURFACES.replace('select = "why"', 'select = "fix"')))
    expect(output.returncode != 0 and "select must be" in output.stderr, output.stderr)


DE_BLOCKS = SURFACES.replace(
    'include = ["de/**/*.md"]\nexclude = []\n',
    'include = ["de/**/*.md"]\nexclude = []\nblocks = ["en/**/*.md"]\nblocks_exclude = ["en/glossary.md"]\n',
)


def german_found(root: Path) -> list[tuple[str, int, str]]:
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    return [(o.path, o.line, o.word.lower()) for o in result.occurrences["docs-de"]]


def test_the_german_surface_reads_the_german_blocks_of_english_pages() -> None:
    page = (
        "The daemon is English prose here.\n"
        "<!-- lang: de -->\n"
        '| held | „Angehalten: keine Regel" |\n'
        "<!-- /lang -->\n"
        "Die Sitzung outside a block is not read.\n"
    )
    root = tree({
        "en/page.md": page,
        "en/glossary.md": page,
        "de/page.md": "Die Sitzung läuft.\n",
    }, DE_BLOCKS)
    expect(german_found(root) == [("de/page.md", 1, "sitzung"), ("en/page.md", 3, "angehalten")],
           f"only the German blocks of an English page, and not of an excluded one: {german_found(root)}")


def test_blocks_are_for_markdown_surfaces_only() -> None:
    surfaces = SURFACES.replace('include = ["src/**/*.rs"]\n', 'include = ["src/**/*.rs"]\nblocks = ["en/*.md"]\n')
    root = tree({}, surfaces)
    try:
        check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    except SystemExit as stop:
        expect("blocks" in str(stop), f"the refusal names the option: {stop}")
    else:
        FAILURES.append("blocks on a Rust surface must be refused")


def test_the_front_matter_of_a_translation_is_not_prose() -> None:
    root = tree({"de/guides/page.md": (
        "---\n"
        "source: guides/daemon.md\n"
        "lang: de\n"
        "---\n"
        "# Der Hintergrunddienst\n"
    )})
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    lines = [(o.line, o.word) for o in result.occurrences["docs-de"]]
    expect(lines == [], f"front matter names files: {lines}")


def test_another_key_of_the_front_matter_is_prose() -> None:
    root = tree({"de/page.md": (
        "---\n"
        "source: daemon.md\n"
        "description: Die Sitzung\n"
        "---\n"
        "Text.\n"
    )})
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    lines = [(o.line, o.word) for o in result.occurrences["docs-de"]]
    expect(lines == [(3, "Sitzung")], f"only source, source-sha256 and lang are names: {lines}")


def test_the_glossary_counts_the_old_view_and_the_held_adjective() -> None:
    glossary = (ROOT / "docs" / "GLOSSARY.md").read_text(encoding="utf-8")
    root = tree({
        "docs/GLOSSARY.md": glossary,
        "de/page.md": (
            "Der Interceptor listet die gehaltenen Anfragen.\n"
            "Gehaltene Flows bleiben.\n"
            "Die Taste wird gedrückt gehalten, und die Sandbox bleibt gehalten.\n"
        ),
    })
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    found_words = [(o.line, o.word) for o in result.occurrences["docs-de"]]
    expect(sorted(found_words) == [(1, "Interceptor"), (1, "gehaltenen"), (2, "Gehaltene")],
           f"the view and the held adjective count, the participle stays free: {found_words}")


def test_a_trailing_double_star_excludes_the_files_below() -> None:
    root = Path(tempfile.mkdtemp())
    (root / "docs" / "translations" / "en").mkdir(parents=True)
    (root / "docs" / "translations" / "en" / "a.md").write_text("x\n", encoding="utf-8")
    (root / "docs" / "b.md").write_text("x\n", encoding="utf-8")
    files = check_terms.glob_all(root, ("docs/translations/**",))
    expect([p.name for p in files] == ["a.md"], str(files))


WORD_SURFACES = """
[surfaces.proposal]
status = "enforced"
language = "en"
kind = "rust"
include = ["src/**/*.rs"]
exclude = []
table = false

[surfaces.proposal.words]
host = { new = "on this computer", reason = "the source of an agent program" }
"from the {}" = { new = "on this computer", reason = "the old defaults line" }
"""


def proposal_found(root: Path) -> list[tuple[int, str, str]]:
    _, _, result = check_terms.check(root, check_terms.GLOSSARY, check_terms.SURFACES)
    return [(o.line, o.word.lower(), o.row.new["en"]) for o in result.occurrences["proposal"]]


def test_a_surface_word_fails_as_a_label_and_the_compared_identifier_stays() -> None:
    """A bare "host" as the label of an option fails on the surface that
    names it (#195); the identifier the code matches, and an old word of the
    table on a surface with `table = false`, do not."""
    root = tree({"src/fields.rs": (
        "fn labels() -> [(Source, &'static str); 2] {\n"
        "    [(Source::Host, \"host\"), (Source::Depot, \"installed in isolation\")]\n"
        "}\n"
        "fn parse(value: &str) -> Source {\n"
        "    match value { \"host\" => Source::Host, _ => Source::Depot }\n"
        "}\n"
        "fn lock() -> &'static str { \"the daemon fixes the source\" }\n"
    )}, WORD_SURFACES)
    expect(proposal_found(root) == [(2, "host", "on this computer")],
           f"only the label counts: {proposal_found(root)}")
    output = run(root)
    expect(output.returncode == 1 and "tools/terms-surfaces.toml, surface proposal, words" in output.stderr,
           f"the message names the surface: {output.stderr}")
    root = tree({"src/fields.rs": "fn label() -> &'static str { \"on this computer\" }\n"}, WORD_SURFACES)
    expect(proposal_found(root) == [], f"the glossary term passes: {proposal_found(root)}")
    root = tree({"src/fields.rs": (
        "fn line(a: &str, s: &str) -> String { format!(\"{} from the {}\", a, s) }\n"
        "fn named(a: &str) -> String { format!(\"{a} from the {source}\") }\n"
    )}, WORD_SURFACES)
    expect(proposal_found(root) == [(1, "from the {}", "on this computer")],
           f"the bare placeholder after the phrase counts, a named one does not: {proposal_found(root)}")


def test_surface_words_need_new_word_and_reason_and_table_false_needs_words() -> None:
    output = run(tree({}, WORD_SURFACES.replace(', reason = "the source of an agent program"', "")))
    expect(output.returncode != 0 and "needs a reason" in output.stderr, output.stderr)
    output = run(tree({}, WORD_SURFACES.replace('new = "on this computer", ', "")))
    expect(output.returncode != 0 and "needs the new word" in output.stderr, output.stderr)
    output = run(tree({}, WORD_SURFACES.split("[surfaces.proposal.words]")[0]))
    expect(output.returncode != 0 and "table = false needs words" in output.stderr, output.stderr)


def main() -> int:
    tests = [value for name, value in sorted(globals().items()) if name.startswith("test_")]
    for test in tests:
        test()
    if FAILURES:
        for failure in FAILURES:
            print(f"FAIL: {failure}", file=sys.stderr)
        return 1
    print(f"check_terms_test: ok ({len(tests)} tests)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
