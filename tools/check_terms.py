#!/usr/bin/env python3
"""Keep the old words of the glossary out of the texts users read (#138).

`docs/GLOSSARY.md` fixes one word per concept, and its section "Replacement
table" lists the old words still in use: "held", "daemon", "disposable" and
seventeen more. The terminology sweep (#86, item 1.1) replaces them surface by
surface; this check keeps a swept surface clean afterwards.

The table is read from the glossary itself, columns "Old (en)", "Old (de)",
"New (en)", "New (de)" and "Stays", so a change of a term happens in one
place. The surfaces (where the texts are, in which language, how they are
read) stand in `tools/terms-surfaces.toml`.

On an `enforced` surface every whole-word, case-insensitive occurrence of an
old word of the surface's language fails, its inflected forms included
("detached", "daemons", for a phrase on its last word: "project profiles"),
except

* inside backticks (a quoted identifier: "background service (`humanitld`)"),
* inside an identifier the "Stays" column names, when that identifier is
  longer than the old word (`--disposable`, `FlowState::Held`). An entry as
  short as the old word, like the bare `held`, exempts nothing; such a use
  needs backticks.
* inside a command line: a `humanitl …` entry of the "Stays" column exempts
  only a real command, one that `docs/reference/cli.md` lists. A command with
  its subcommand counts wherever it stands ("humanitl daemon install
  writes"); a bare group only before the end of the text, punctuation, a
  flag or an argument, never before a plain word ("The humanitl daemon
  crashed" fails),
* inside a format placeholder (`{daemon}`),
* on a markdown surface, inside a link target: the destination of a link
  (`[guide](guides/agent-depot.md)`, `(#humanitl-daemon)`), a reference
  definition, a URL, and the `src`, `srcset` and `href` of an HTML tag. A
  file name or an anchor is a name; the link text is prose and is checked,
* on a source line that carries the marker `terms: keep` with a reason.

  JSON has no comments, so an ARB message is kept by its key instead: the
  surface's table `keep` names, per key, the one old word that stays in
  that message and the reason; every other old word in it still fails. `include_keys` and
  `exclude_keys` (globs) split one ARB file into surfaces, so the `diag…`
  keys can be swept apart from the rest.

An old word marked `(noun)` in its cell counts only as that noun (#169):
spelled as written, capital included, and without the inflections. A
`(noun: „Lauf", „Laufs", „Läufe")` lists the forms that count instead of the
word, so "Die Session läuft", "zum Laufen" and "Anfragen anhalten" pass while
"der letzte Lauf" and the old rail label "Anhalten" fail. German verbs share
their stems with such nouns; the inflections of a plain old word would report
them.

A Rust string literal that is one lower-case token is an identifier when it
contains more than letters (`"daemon.sock"`, `"state:held"`) or when the code
compares or matches it (`== "held"`, a match arm, a `json!` or map key, an
attribute such as `#[arg(value_parser = ["host", "depot"])]`). Any other
literal is text: `println!("daemon")` fails.

A Rust surface with `select = "why"` reads only the literals that become
the `why` or the `title` of a diagnostic (#141): the argument of `.why(…)` and
`.title(…)`, with a `format!` in it, the value bound by `let why = …;` or by
the variable a `.why(name)` of the same file passes on, the value assigned by
`x.why = …;`, the field `why: …` of a struct literal, and the value of each
`let what = …;` of the same function that such a sentence names inline
(`.why(format!("{what}, and …"))`). In the diagnostics register the area
of an entry (`DAEMON_001 => "daemon", …`) and the fields `area` and `prefix`
are names, not texts.

It also reads what diagnostic helpers build (#168): the whole body of each
helper, except its log lines (`tracing::warn!(…)`), and the arguments of
every call to a helper's name in any file of the surface, a helper of
another crate included (`work_dir_refused(dir, from, "it is not a
directory")`). A helper is a function whose signature returns `Diagnostic`,
a `DiagnosticBuilder`, `Box<Diagnostic>` or `Option<Diagnostic>`, found
without a marker; a function that returns the sentence itself (`-> String`)
is one when the comment line `// terms: diagnostic` stands among the comments
and attributes above it. The return type finds the constructors of
diagnostics, hundreds of them, so that a new one is read without anyone
remembering a marker; only the rarer sentence builders carry one. Detection
through `.why(helper(…))` was the alternative and is not used: it misses the
literals handed to a helper as arguments, the common case.

A markdown surface reads the lines outside fenced code blocks, on an English
surface also outside `<!-- lang: de -->` blocks. Its `blocks` (globs, minus
`blocks_exclude`) name pages of another language whose German blocks it reads,
and nothing else of them: the German table in an English page (#143).

A TOML surface (#284) reads the string values of a data file, such as the
texts of the settings catalog, and not its keys, which are names. Its
`include_keys` and `exclude_keys` choose the values by the dotted path of
their key (`entries.*.keywords`), as they choose the messages of an ARB file;
the marker `terms: keep` stands on the line of the key or a comment line
directly above it.

A surface may name old words of its own, in its table `words` (#195): a
word that is a term of its own elsewhere, and so has no row in the
replacement table, but is the old word on this one surface. The bare "host"
is the glossary term for the host of a decision target; as the label of the
source of an agent program in the start proposal it is "on this computer".
Such a word fails like a word of the table, and the message names the
surface instead of a row. `table = false` reads such a surface with its own
words alone, not with the rows of the replacement table, while its other
texts are not swept yet.

A `pending` surface is counted and printed and never fails.

Usage:
  python3 tools/check_terms.py            # check, print the pending counts
  python3 tools/check_terms.py --counts   # the table per row and surface
"""

from __future__ import annotations

import argparse
import bisect
import fnmatch
import json
import re
import sys
import tomllib
from collections import Counter
from collections.abc import Iterable
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

GLOSSARY = Path("docs/GLOSSARY.md")
SURFACES = Path("tools/terms-surfaces.toml")
TABLE_HEADING = "## Replacement table"

# Quotation marks of both languages: "…", “…”, „…".
QUOTED = re.compile(r'["“„]([^"“”„]+)["”“]')
BACKTICKED = re.compile(r"`([^`]+)`")
# `{name}`, `{name:>8}`, `{0}`: names of values, not words.
PLACEHOLDER = re.compile(r"\{[A-Za-z_0-9][\w.]*(?::[^{}]*)?\}")
# Link targets in markdown (#142): the destination of an inline link, of a
# reference definition, a URL, and the address attributes of an HTML tag.
LINK_TARGET = re.compile(
    r"\]\((?P<inline>[^()\s]*(?:\([^()\s]*\)[^()\s]*)*)"
    r"|^\s*\[[^\]]+\]:\s*(?P<reference>\S+)"
    r"|(?P<url>https?://[^\s<>()\[\]\"'`]+)"
    r"|\b(?:src|srcset|href)=\"(?P<attribute>[^\"]*)\""
)
BACKTICK_SPAN = re.compile(r"(`+)(.+?)\1", re.DOTALL)
MARKER = re.compile(r"terms:\s*keep\b[\s:;,.\-–—]*(.*)")
# A string literal of one lower-case token. With more than letters in it
# (`daemon.sock`, `state:held`) it is a name; a plain word only where the code
# compares or matches it (see `identifier_context`).
IDENTIFIER_LITERAL = re.compile(r"[a-z0-9_.:/*<>=+@-]*")
PLAIN_WORD = re.compile(r"[a-z]+")
# What stands before an identifier literal: a comparison or a match
# alternative after another literal (`"a" | "b"`); a closure (`|| "a"`,
# `|x| "a"`) returns a text.
COMPARED_BEFORE = re.compile(r"(?:==|!=|\"\s*\|)\s*$")
# What stands after one: a match arm, an alternative, a comparison, a key.
COMPARED_AFTER = re.compile(r"\s*(?:=>|\||==|!=|:(?!:))")
# The area of the diagnostics register, in an entry (`DAEMON_001 =>
# "daemon", "Title", …`) and in the table of areas (`area: "daemon",
# prefix: "DAEMON"`): the name of the area and the prefix of its codes, not a
# text.
REGISTER_AREA = re.compile(r"(?:\b[A-Z][A-Z0-9]*_[0-9]{3}\s*=>|\b(?:area|prefix)\s*:)\s*$")
# The note in an "Old" cell that makes a word count only as a noun, with its
# forms in quotes or the word alone: `(noun)`, `(noun: „Lauf", „Läufe")`.
NOUN_NOTE = re.compile(r"noun\b(?::(.*))?$", re.DOTALL)
# Inflected forms of a single old word, per language: "detached", "daemons".
INFLECTIONS = {"en": "(?:s|es|ed|d|ing)?", "de": "(?:s|es|e|en|n)?"}
# The commands of `humanitl`, from the generated reference page.
CLI_REFERENCE = Path("docs/reference/cli.md")
COMMAND_LINE = re.compile(r"humanitl(?:[ \t]+[a-z][\w-]*){1,3}")
# What may follow a command in a text: the end, punctuation, a flag, an
# argument; not a plain lower-case word, which makes it prose.
AFTER_COMMAND = re.compile(r"\s*(?:$|[.,;:()\]'\"`!?]|--?\w|[A-Z{<\[/~\d.]|\S*[=/])")


@dataclass(frozen=True)
class Row:
    """One row of the replacement table."""

    number: str
    old: dict[str, tuple[str, ...]]
    new: dict[str, str]
    stays: tuple[str, ...]
    # The words of `old` that count only as written: the forms of a noun,
    # matched with their case and without inflections (see `NOUN_NOTE`).
    nouns: dict[str, frozenset[str]] = field(default_factory=dict)
    # Where the row stands, for a row that is not one of the replacement
    # table: the `words` of a surface (#195).
    where: str = ""

    def pattern(self, language: str) -> re.Pattern[str] | None:
        words = self.old.get(language, ())
        if not words:
            return None
        # Longest first, so "disposable sandbox" is one occurrence, not a
        # "disposable" with a word after it.
        alternatives = sorted(words, key=len, reverse=True)
        inflection = INFLECTIONS.get(language, "")
        nouns = self.nouns.get(language, frozenset())

        def alternative(word: str) -> str:
            phrase = r"\s+".join(map(re.escape, word.split()))
            if word in nouns:
                # A noun form counts as written: "Lauf", never "laufen".
                return f"(?-i:{phrase})"
            # A phrase is inflected on its last word ("project profiles"),
            # like a single word ("daemons").
            return phrase + inflection

        body = "|".join(alternative(w) for w in alternatives)
        return re.compile(rf"(?<!\w)(?:{body})(?!\w)", re.IGNORECASE)


@dataclass(frozen=True)
class Surface:
    name: str
    status: str
    language: str
    kind: str
    include: tuple[str, ...]
    exclude: tuple[str, ...]
    # ARB and TOML: the message keys read and left out, as globs (in a TOML
    # file the dotted path of a value, `entries.llm.cloud.keywords`). ARB
    # only: per key the one old word kept, with its reason, because a JSON
    # value cannot carry the marker: (key, word, reason).
    include_keys: tuple[str, ...] = ("*",)
    exclude_keys: tuple[str, ...] = ()
    keep: tuple[tuple[str, str, str], ...] = ()
    # Rust only: `"why"` reads just the literals that become the `why` of a
    # diagnostic (see `why_regions`); `"all"` reads every literal.
    select: str = "all"
    # Markdown only: pages of another language whose blocks in this surface's
    # language (`<!-- lang: de -->` … `<!-- /lang -->`) are read, and nothing
    # else of them: the German lines of an English page (#143).
    blocks: tuple[str, ...] = ()
    blocks_exclude: tuple[str, ...] = ()
    # Old words of this surface alone, with the word that replaces each and
    # why the word is old only here: (word, new, reason) (#195).
    words: tuple[tuple[str, str, str], ...] = ()
    # Whether the rows of the replacement table count on this surface; a
    # surface with `table = false` checks its own `words` alone.
    table: bool = True

    def rows(self, surfaces_file: Path) -> list[Row]:
        """The surface's own `words` as rows of their own."""
        return [
            Row(
                number=f"{self.name}:{word}",
                old={self.language: (word,)},
                new={self.language: new},
                stays=(),
                where=f"{surfaces_file.as_posix()}, surface {self.name}, words",
            )
            for word, new, _ in self.words
        ]


@dataclass
class Segment:
    """A piece of text users read, with the source line of each character."""

    path: str
    text: str
    lines: list[int]
    placeholders: bool = False
    # Markdown only: link targets are names, not prose (see `LINK_TARGET`).
    links: bool = False
    # Old words this segment may carry (an ARB `keep`), compared without case.
    kept_words: frozenset[str] = frozenset()
    # TOML only: the marker stands in a comment after `#`, never in a string.
    toml: bool = False


@dataclass
class Occurrence:
    path: str
    line: int
    word: str
    row: Row
    note: str = ""


@dataclass
class Result:
    occurrences: dict[str, list[Occurrence]] = field(default_factory=dict)


# --- The glossary -----------------------------------------------------------


def split_cell(cell: str) -> list[str]:
    """Split a cell at the commas that are not inside parentheses or quotes."""
    parts: list[str] = []
    depth = 0
    quoted = False
    current: list[str] = []
    for char in cell:
        if char in "\"“":
            quoted = not quoted
        elif char == "„":
            quoted = True
        elif char == "”":
            quoted = False
        elif char == "(" and not quoted:
            depth += 1
        elif char == ")" and not quoted:
            depth -= 1
        if char in ",;" and depth == 0 and not quoted:
            parts.append("".join(current))
            current = []
            continue
        current.append(char)
    parts.append("".join(current))
    return [part.strip() for part in parts if part.strip()]


def old_words(cell: str) -> tuple[str, ...]:
    """The searchable words of an "Old" cell.

    `held` is a word; `Intercept (name of the view)` is `Intercept`, the
    parenthesis only explains; `run (as a noun for a session: "disposable
    run", "the last run")` is the quoted phrases, because the bare word
    "run" also is a verb and a command that stay. A word with the note
    `noun` (`Anhalten (noun; rail label)`, `Lauf (noun: „Lauf", „Läufe")`)
    is its noun forms; `noun_words` names them.
    """
    return old_cell(cell)[0]


def noun_words(cell: str) -> frozenset[str]:
    """The words of an "Old" cell that count only as written nouns."""
    return old_cell(cell)[1]


def old_cell(cell: str) -> tuple[tuple[str, ...], frozenset[str]]:
    cell = cell.strip()
    if cell in ("", "–", "-"):
        return (), frozenset()
    words: list[str] = []
    nouns: set[str] = set()
    for item in split_cell(cell):
        paren = re.search(r"\((.*)\)", item)
        if paren:
            bare = (item[: paren.start()] + item[paren.end():]).strip()
            notes = [note.strip() for note in paren.group(1).split(";")]
            noun = next((m for m in map(NOUN_NOTE.match, notes) if m), None)
            if noun is not None:
                forms = [q.strip() for q in QUOTED.findall(noun.group(1) or "")] or [bare]
                words.extend(forms)
                nouns.update(forms)
                continue
            quoted = QUOTED.findall(paren.group(1))
            if quoted:
                words.extend(q.strip() for q in quoted)
                continue
            item = bare
        if item:
            words.append(item)
    return tuple(dict.fromkeys(words)), frozenset(nouns)


def stays_items(cell: str) -> tuple[str, ...]:
    """The identifiers and phrases of a "Stays" cell, in backticks or quotes."""
    items = BACKTICKED.findall(cell) + QUOTED.findall(cell)
    cleaned = []
    for item in items:
        item = item.replace("…", "").strip()
        if item:
            cleaned.append(item)
    return tuple(dict.fromkeys(cleaned))


def table_cells(line: str) -> list[str]:
    return [cell.strip() for cell in line.strip().strip("|").split("|")]


def load_rows(glossary: Path) -> list[Row]:
    lines = glossary.read_text(encoding="utf-8").splitlines()
    try:
        start = lines.index(TABLE_HEADING)
    except ValueError:
        raise SystemExit(f"check_terms: {glossary}: no heading '{TABLE_HEADING}'")
    header: list[str] | None = None
    rows: list[Row] = []
    for line in lines[start + 1:]:
        if line.startswith("## "):
            break
        if not line.startswith("|"):
            if header is not None and rows:
                break
            continue
        cells = table_cells(line)
        if header is None:
            header = cells
            missing = {"#", "Old (en)", "Old (de)", "New (en)", "New (de)", "Stays"} - set(header)
            if missing:
                raise SystemExit(f"check_terms: {glossary}: replacement table lacks {sorted(missing)}")
            continue
        if set(line.replace("|", "").strip()) <= set("-: "):
            continue
        cell = dict(zip(header, cells))
        if not cell.get("#"):
            continue
        rows.append(Row(
            number=cell["#"],
            old={"en": old_words(cell["Old (en)"]), "de": old_words(cell["Old (de)"])},
            new={"en": cell["New (en)"], "de": cell["New (de)"]},
            stays=stays_items(cell["Stays"]),
            nouns={"en": noun_words(cell["Old (en)"]), "de": noun_words(cell["Old (de)"])},
        ))
    if not rows:
        raise SystemExit(f"check_terms: {glossary}: the replacement table has no rows")
    return rows


def stays_pattern(rows: list[Row]) -> re.Pattern[str] | None:
    """One pattern for every identifier of the "Stays" column.

    `*` stands for the rest of a dotted or underscored name (`hold.*`,
    `DAEMON_*`), `<id>` for one name segment (`agents.<id>.source`).
    """
    alternatives = []
    for item in {i for row in rows for i in row.stays if not i.startswith("humanitl ")}:
        regex = re.escape(item)
        regex = regex.replace(r"\*", r"[\w.*-]*").replace("<id>", r"[\w-]+")
        regex = regex.replace(r"\ ", r"\s+")
        alternatives.append(regex)
    if not alternatives:
        return None
    alternatives.sort(key=len, reverse=True)
    return re.compile("|".join(f"(?:{a})" for a in alternatives), re.IGNORECASE)


def known_commands(root: Path) -> frozenset[str]:
    """Every `humanitl …` command the generated reference page names."""
    path = root / CLI_REFERENCE
    if not path.is_file():
        return frozenset()
    text = path.read_text(encoding="utf-8")
    return frozenset(re.findall(r"`(humanitl(?: [a-z][\w-]*)+)`", text))


def command_spans(text: str, commands: frozenset[str]) -> list[tuple[int, int, bool]]:
    """The command lines in [text] that name a real command, as spans."""
    spans = []
    for match in COMMAND_LINE.finditer(text):
        words = match.group(0).split()
        # The longest known command at the start of the line.
        for n in range(len(words), 1, -1):
            candidate = " ".join(words[:n])
            if candidate not in commands:
                continue
            end = match.start()
            for word in words[:n]:
                end = text.index(word, end) + len(word)
            # A command with its subcommand (`humanitl daemon install`) is a
            # command line whatever follows; a bare group (`humanitl daemon`)
            # only before the end, punctuation, a flag or an argument.
            if n >= 3 or AFTER_COMMAND.match(text, end):
                spans.append((match.start(), end, False))
            break
    return spans


# --- The surfaces -----------------------------------------------------------


def load_surfaces(path: Path) -> list[Surface]:
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    surfaces = []
    for name, entry in data.get("surfaces", {}).items():
        status = entry.get("status")
        if status not in ("enforced", "pending"):
            raise SystemExit(f"check_terms: {path}: surface {name}: status must be enforced or pending")
        kind = entry.get("kind")
        if kind not in EXTRACTORS:
            raise SystemExit(f"check_terms: {path}: surface {name}: unknown kind {kind!r}")
        keep = entry.get("keep", {})
        key_options = ("keep", "include_keys", "exclude_keys")
        if kind != "arb" and "keep" in entry:
            raise SystemExit(f"check_terms: {path}: surface {name}: keep is for ARB files")
        if kind not in ("arb", "toml") and any(option in entry for option in key_options):
            raise SystemExit(f"check_terms: {path}: surface {name}: include_keys and exclude_keys "
                             "are for ARB and TOML files")
        select = entry.get("select", "all")
        if select not in ("all", "why") or (select != "all" and kind != "rust"):
            raise SystemExit(f"check_terms: {path}: surface {name}: select must be all or, for Rust files, why")
        if kind != "markdown" and any(option in entry for option in ("blocks", "blocks_exclude")):
            raise SystemExit(f"check_terms: {path}: surface {name}: blocks and blocks_exclude are for markdown files")
        kept = []
        for key, entry_keep in keep.items():
            word = entry_keep.get("word") if isinstance(entry_keep, dict) else None
            reason = entry_keep.get("reason") if isinstance(entry_keep, dict) else None
            if not isinstance(word, str) or not word.strip():
                raise SystemExit(f"check_terms: {path}: surface {name}: keep {key!r} needs the word it keeps")
            if not isinstance(reason, str) or not reason.strip():
                raise SystemExit(f"check_terms: {path}: surface {name}: keep {key!r} needs a reason")
            kept.append((key, word.strip(), reason.strip()))
        words = []
        for word, entry_word in entry.get("words", {}).items():
            new = entry_word.get("new") if isinstance(entry_word, dict) else None
            reason = entry_word.get("reason") if isinstance(entry_word, dict) else None
            if not isinstance(new, str) or not new.strip():
                raise SystemExit(f"check_terms: {path}: surface {name}: words {word!r} needs the new word")
            if not isinstance(reason, str) or not reason.strip():
                raise SystemExit(f"check_terms: {path}: surface {name}: words {word!r} needs a reason")
            words.append((word.strip(), new.strip(), reason.strip()))
        table = entry.get("table", True)
        if not isinstance(table, bool) or (not table and not words):
            raise SystemExit(f"check_terms: {path}: surface {name}: table = false needs words of its own")
        surfaces.append(Surface(
            name=name,
            status=status,
            language=entry["language"],
            kind=kind,
            include=tuple(entry.get("include", ())),
            exclude=tuple(entry.get("exclude", ())),
            include_keys=tuple(entry.get("include_keys", ("*",))),
            exclude_keys=tuple(entry.get("exclude_keys", ())),
            keep=tuple(kept),
            select=select,
            blocks=tuple(entry.get("blocks", ())),
            blocks_exclude=tuple(entry.get("blocks_exclude", ())),
            words=tuple(words),
            table=table,
        ))
    return surfaces


def glob_all(root: Path, patterns: tuple[str, ...]) -> set[Path]:
    found: set[Path] = set()
    for pattern in patterns:
        # Vor Python 3.13 trifft ein `**` am Ende nur Ordner, keine Dateien;
        # `**/*` trifft die Dateien darunter auf jeder Version gleich.
        if pattern == "**" or pattern.endswith("/**"):
            pattern += "/*"
        found.update(p for p in root.glob(pattern) if p.is_file())
    return found


def surface_files(root: Path, surface: Surface) -> list[Path]:
    return sorted(glob_all(root, surface.include) - glob_all(root, surface.exclude))


def block_files(root: Path, surface: Surface) -> list[Path]:
    """The pages of a markdown surface read only for their blocks in its
    language; a page the surface reads whole is not read twice."""
    whole = glob_all(root, surface.include) - glob_all(root, surface.exclude)
    return sorted(glob_all(root, surface.blocks) - glob_all(root, surface.blocks_exclude) - whole)


# --- Rust -------------------------------------------------------------------

ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}


def decode_string(source: str, start: int, end: int) -> tuple[str, list[int]]:
    """The text of a normal string literal between [start] and [end], with
    the source offset of each decoded character."""
    text: list[str] = []
    offsets: list[int] = []
    i = start
    while i < end:
        char = source[i]
        if char != "\\":
            text.append(char)
            offsets.append(i)
            i += 1
            continue
        nxt = source[i + 1] if i + 1 < end else ""
        if nxt == "\n":
            # Line continuation: the newline and the indentation vanish.
            i += 2
            while i < end and source[i] in " \t\n\r":
                i += 1
            continue
        if nxt == "u" and i + 2 < end and source[i + 2] == "{":
            close = source.index("}", i)
            try:
                text.append(chr(int(source[i + 3:close], 16)))
            except ValueError:
                text.append(" ")
            offsets.append(i)
            i = close + 1
            continue
        if nxt == "x":
            text.append(" ")
            offsets.append(i)
            i += 4
            continue
        text.append(ESCAPES.get(nxt, " "))
        offsets.append(i)
        i += 2
    return "".join(text), offsets


@dataclass
class RustScan:
    """What one pass over a Rust file found."""

    strings: list[tuple[str, list[int], bool]]  # text, offsets, is_doc
    test_modules: list[str]
    # Source ranges of the items clap derives from: their `///` comments are
    # the help texts.
    clap_items: list[tuple[int, int]]
    # The indexes in `strings` of literals the code compares or matches, or
    # that stand in an attribute: identifiers, not texts.
    compared: set[int]
    # The indexes in `strings` of the areas and prefixes of the diagnostics
    # register: names whatever their case.
    names: set[int]
    # Per entry of `strings`, the source offset where the literal (or the
    # doc comment) begins.
    starts: list[int] = field(default_factory=list)
    # The source with every literal, char literal and comment blanked out,
    # so that brackets and keywords can be found in the code alone.
    code: str = ""
    # The diagnostic helpers defined in the file: name and the source range
    # of the body, braces included (see `diagnostic_helpers`).
    helpers: list[tuple[str, int, int]] = field(default_factory=list)

    def is_identifier(self, index: int) -> bool:
        """Whether the literal at [index] is an identifier, not a text."""
        text, _, is_doc = self.strings[index]
        if index in self.names:
            return True
        if is_doc or not IDENTIFIER_LITERAL.fullmatch(text):
            return False
        return not PLAIN_WORD.fullmatch(text) or index in self.compared

    def help_texts(self) -> list[tuple[str, list[int], bool]]:
        """The string literals, and the doc comments that clap shows."""
        return [
            entry for index, entry in enumerate(self.strings)
            if not self.is_identifier(index)
            and (not entry[2] or any(s <= entry[1][0] < e for s, e in self.clap_items if entry[1]))
        ]

    def why_texts(self, helpers: frozenset[str] = frozenset()) -> list[tuple[str, list[int], bool]]:
        """The string literals that become the `why` of a diagnostic: in
        the regions of `why_regions` with the locals their sentences name
        inline (see `interpolated`), and outside log lines in the bodies of
        this file's diagnostic helpers and in the arguments of every call to
        one of [helpers] (see `helper_regions`)."""
        why = why_regions(self.code)
        calls = helper_regions(self.code, self.helpers, helpers)
        regions = Spans(why + self.interpolated(Spans(why + calls)))
        built = Spans(calls)
        logs = Spans((m.end(), bracket_end(self.code, m.end(), 1)) for m in LOG_CALL.finditer(self.code))

        def read(start: int) -> bool:
            # A log line in a helper is read by people who run the service,
            # not shown with the diagnostic.
            return start in regions or (start in built and start not in logs)

        return [
            entry for index, entry in enumerate(self.strings)
            if not entry[2] and not self.is_identifier(index) and read(self.starts[index])
        ]

    def interpolated(self, spans: Spans) -> list[tuple[int, int]]:
        """The values of the locals a sentence in [spans] names inline
        (`{what}` in `.why(format!("{what}, and …"))`): each `let what = …;`
        of the same function before that sentence, up to its semicolon."""
        bodies = function_bodies(self.code)
        regions = []
        for index, (text, _, is_doc) in enumerate(self.strings):
            start = self.starts[index]
            if is_doc or start not in spans:
                continue
            names = set(INLINE_NAME.findall(text))
            enclosing = [(s, e) for s, e in bodies if s <= start < e]
            if not names or not enclosing:
                continue
            body = max(enclosing)  # the innermost function: the latest start
            binding = re.compile(rf"\blet\s+(?:mut\s+)?(?:{'|'.join(sorted(names))})\b[^=;{{}}]*=(?!=)")
            for match in binding.finditer(self.code, body[0], start):
                regions.append((match.end(), bracket_end(self.code, match.end(), 0)))
        return regions


# A value named inline in a format string: `{what}`, `{what:?}`, not `{{`.
INLINE_NAME = re.compile(r"(?<!\{)\{([a-z_][a-z0-9_]*)(?::[^{}]*)?\}")


def function_bodies(code: str) -> list[tuple[int, int]]:
    """The bodies of the functions in [code], braces included."""
    bodies = []
    for match in FN_ITEM.finditer(code):
        body = bracket_end(code, match.end(), 1) + 1
        while body < len(code) and code[body] not in "{;":
            body += 1
        if body < len(code) and code[body] == "{":
            bodies.append((body, bracket_end(code, body + 1, 1) + 1))
    return bodies


class Spans:
    """Source ranges, merged, for a quick `offset in spans`."""

    def __init__(self, ranges: Iterable[tuple[int, int]]) -> None:
        merged: list[list[int]] = []
        for start, end in sorted(ranges):
            if merged and start <= merged[-1][1]:
                merged[-1][1] = max(merged[-1][1], end)
            else:
                merged.append([start, end])
        self.starts = [start for start, _ in merged]
        self.ends = [end for _, end in merged]

    def __contains__(self, offset: int) -> bool:
        index = bisect.bisect_right(self.starts, offset) - 1
        return index >= 0 and offset < self.ends[index]


# Where a `why` begins: the argument of `.why(…)`; the value bound to a
# variable named `why` (`let why = format!(…);`, `let mut why = match …;`) or
# to the variable a `.why(…)` of the same file passes on (`.why(reason)`,
# `.why(detail.to_owned())`); the value assigned to a field `why`
# (`diagnostic.why = format!(…);`); and the field `why` in a struct literal
# (`Diagnostic { why: format!(…), … }`).
WHY_CALL = re.compile(r"\.\s*(?:why|title)\s*\(")
WHY_ARGUMENT = re.compile(r"\.\s*why\s*\(\s*&?([a-z_][a-z0-9_]*)\s*(?:\.\s*(?:to_owned|to_string|into|clone)\s*\(\s*\)\s*)?\)")
WHY_ASSIGNMENT = re.compile(r"\.\s*why\s*(?:\+=|=(?![=>]))")
# `why:` as a field, not `why::` (a path) and not inside `{why:?}` (blanked).
WHY_FIELD = re.compile(r"(?<![\w.])why\s*:(?!:)")
OPENING = "([{"
CLOSING = ")]}"


def why_regions(code: str) -> list[tuple[int, int]]:
    """The source ranges whose literals become a `why`, in [code] with the
    literals and comments blanked out: the argument of each `.why(…)` up to
    its closing parenthesis; the value of each `let why = …;` (or of the
    variable a `.why(name)` passes) and of each `x.why = …;` up to the
    semicolon outside any bracket; the value of a field `why: …` up to the
    comma or the bracket that ends it. A field `why: String` of a type
    declaration holds no literal and costs nothing."""
    regions = []
    for match in WHY_CALL.finditer(code):
        regions.append((match.end(), bracket_end(code, match.end(), 1)))
    names = {"why"} | {m.group(1) for m in WHY_ARGUMENT.finditer(code)}
    binding = re.compile(rf"\blet\s+(?:mut\s+)?(?:{'|'.join(sorted(names))})\b[^=;{{}}]*=(?!=)")
    for match in binding.finditer(code):
        regions.append((match.end(), bracket_end(code, match.end(), 0)))
    for match in WHY_ASSIGNMENT.finditer(code):
        regions.append((match.end(), bracket_end(code, match.end(), 0)))
    for match in WHY_FIELD.finditer(code):
        regions.append((match.end(), bracket_end(code, match.end(), 0, comma=True)))
    return regions


def bracket_end(code: str, start: int, depth: int, comma: bool = False) -> int:
    """Where the expression from [start] ends: at the bracket that closes
    the [depth] already open; with none open, at a `;` (with [comma] also a
    `,`) outside brackets or at a bracket that closes one opened before."""
    floor = depth
    for i in range(start, len(code)):
        char = code[i]
        if char in OPENING:
            depth += 1
        elif char in CLOSING:
            depth -= 1
            if depth < floor or (floor and depth == 0):
                return i
        elif depth == floor == 0 and (char == ";" or (comma and char == ",")):
            return i
    return len(code)


# A diagnostic helper (#168): a function whose return value is a diagnostic,
# or whose text ends up in one. Its signature returns `Diagnostic`, a
# `DiagnosticBuilder`, `Box<Diagnostic>` or `Option<Diagnostic>` (a
# `Result<_, Diagnostic>` does not count: the error is built in its body,
# where `.why(…)` finds it), or the comment line `// terms: diagnostic` stands
# among the comments and attributes above it (a helper that returns the
# sentence, `fn reason(…) -> &'static str`).
FN_ITEM = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?:<[^(){};]*>)?\s*\(")
DIAGNOSTIC_RETURN = re.compile(
    r"\s*->\s*(?:(?:Box|Option)\s*<\s*)?(?:\w+::)*Diagnostic(?:Builder\s*<[^<>]*>)?\s*>?\s*(?:where\b.*)?",
    re.DOTALL,
)
# A log line (`tracing::warn!(…)`, `debug!(…)`): its text goes to the journal.
LOG_CALL = re.compile(r"(?<![\w])(?:tracing\s*::\s*)?(?:trace|debug|info|warn|error|event)\s*!\s*[(\[{]")
HELPER_MARKER = re.compile(r"//\s*terms:\s*diagnostic\b")


def diagnostic_helpers(source: str, code: str) -> list[tuple[str, int, int]]:
    """The diagnostic helpers defined in [source] ([code] is the source with
    literals and comments blanked): name and the range of the body."""
    helpers = []
    for match in FN_ITEM.finditer(code):
        params_end = bracket_end(code, match.end(), 1)
        body = params_end + 1
        while body < len(code) and code[body] not in "{;":
            body += 1
        if body >= len(code) or code[body] == ";":
            continue  # a declaration in a trait, without a body
        # The comments and attributes above the item: back to the end of the
        # item or statement before it.
        before = max(code.rfind(c, 0, match.start()) for c in "{};")
        marked = HELPER_MARKER.search(source, before + 1, match.start()) is not None
        if marked or DIAGNOSTIC_RETURN.fullmatch(code, params_end + 1, body):
            helpers.append((match.group(1), body, bracket_end(code, body + 1, 1) + 1))
    return helpers


# A call: a name, maybe with a turbofish, and its opening parenthesis; not the
# definition `fn name(`.
CALL = re.compile(r"(?<![\w])(?<!fn )(?<!fn\t)([A-Za-z_][A-Za-z0-9_]*)\s*(?:::\s*<[^(){};]*>\s*)?\(")


def helper_regions(
    code: str, local: list[tuple[str, int, int]], helpers: frozenset[str]
) -> list[tuple[int, int]]:
    """The bodies of the [local] diagnostic helpers, and the arguments of
    each call to one of [helpers], the helpers of all files of the surface:
    `work_dir_refused(dir, from, "it is not a directory")`,
    `Self::refused(…)`, `self.refused(…)`. A helper shares its name with a
    function of another crate at most by chance; that function's calls are
    then read too, which costs a marker at worst."""
    regions = [(start, end) for _, start, end in local]
    for match in CALL.finditer(code):
        if match.group(1) in helpers:
            regions.append((match.end(), bracket_end(code, match.end(), 1)))
    return regions


CLAP_DERIVE = re.compile(r"#\[derive\([^\]]*\b(?:Parser|Args|Subcommand|ValueEnum)\b")


# `#[cfg(test)]` and `#[cfg(all(test, …))]`; `#[cfg(not(test))]` is code.
TEST_CFG = re.compile(r"#\[\s*cfg\s*\(\s*(?:test\s*\)\s*\]|all\s*\(\s*test\s*,)")


def scan_rust(source: str) -> RustScan:
    """Lex a Rust file just far enough to find its string literals.

    Comments, char literals and lifetimes are told apart from strings; items
    under `#[cfg(test)]` are skipped with their braces. `///` comments are
    returned as well, with the ranges of the items clap derives from, because
    clap makes help texts of the comments there.
    """
    strings: list[tuple[str, list[int], bool]] = []
    test_modules: list[str] = []
    n = len(source)
    i = 0
    depth = 0
    pending_test = False  # a `#[cfg(test)]` waits for its item
    pending_from = 0
    skip_until: int | None = None  # depth at which a skipped item ends
    last_doc_end = -1
    boundary = 0  # the last `{`, `}` or `;`: where the next item begins
    clap_start: int | None = None  # a clap derive waits for its item's body
    clap_open: list[tuple[int, int]] = []  # (start, depth) of open clap items
    clap_items: list[tuple[int, int]] = []
    compared: set[int] = set()
    names: set[int] = set()
    starts: list[int] = []
    blanked: list[tuple[int, int]] = []  # literals and comments, for `code`
    attribute = 0  # bracket depth inside `#[…]`, 0 outside

    def literal(text: str, offsets: list[int], start: int, end: int) -> None:
        """Record a string literal from [start] to [end] (quotes included)."""
        before = source[max(0, start - 40):start]
        if REGISTER_AREA.search(before):
            names.add(len(strings))
        if attribute or COMPARED_BEFORE.search(before[-12:]) or COMPARED_AFTER.match(source, end):
            compared.add(len(strings))
        strings.append((text, offsets, False))
        starts.append(start)

    def ident_before(pos: int) -> bool:
        return pos > 0 and (source[pos - 1].isalnum() or source[pos - 1] == "_")

    while i < n:
        char = source[i]
        two = source[i:i + 2]
        if two == "//":
            end = source.find("\n", i)
            end = n if end < 0 else end
            if skip_until is None and source.startswith("///", i) and not source.startswith("////", i):
                # Consecutive `///` lines are one help text: a quote in
                # backticks may run over a line break.
                if strings and strings[-1][2] and not source[last_doc_end:i].strip():
                    text, offsets, _ = strings[-1]
                    strings[-1] = (text + "\n" + source[i + 3:end], offsets + [i] + list(range(i + 3, end)), True)
                else:
                    strings.append((source[i + 3:end], list(range(i + 3, end)), True))
                    starts.append(i)
                last_doc_end = end
            blanked.append((i, end))
            i = end
            continue
        if two == "/*":
            nest = 1
            begin = i
            i += 2
            while i < n and nest:
                if source.startswith("/*", i):
                    nest += 1
                    i += 2
                elif source.startswith("*/", i):
                    nest -= 1
                    i += 2
                else:
                    i += 1
            blanked.append((begin, i))
            continue
        raw = re.match(r'(?:b|c)?r(#*)"', source[i:i + 260]) if char in "bcr" and not ident_before(i) else None
        if raw:
            hashes = raw.group(1)
            begin = i + raw.end()
            close = source.find('"' + hashes, begin)
            close = n if close < 0 else close
            if skip_until is None:
                literal(source[begin:close], list(range(begin, close)), i, close + 1 + len(hashes))
            blanked.append((i, close + 1 + len(hashes)))
            i = close + 1 + len(hashes)
            continue
        if char == '"' or (char in "bc" and source[i + 1:i + 2] == '"' and not ident_before(i)):
            begin = i + (1 if char == '"' else 2)
            j = begin
            while j < n and source[j] != '"':
                j += 2 if source[j] == "\\" else 1
            if skip_until is None:
                text, offsets = decode_string(source, begin, j)
                literal(text, offsets, i, j + 1)
            blanked.append((i, j + 1))
            i = j + 1
            continue
        if char == "'":
            if source.startswith("\\", i + 1):
                close = source.find("'", i + 3)
                end = (close + 1) if close > 0 else i + 1
                blanked.append((i, end))
                i = end
                continue
            if i + 2 < n and source[i + 2] == "'":
                blanked.append((i, i + 3))
                i += 3
                continue
            i += 1  # a lifetime
            continue
        if two == "#[":
            # The attribute is lexed like code, because clap's `help = "…"`
            # and `about = "…"` are texts users read; only its start decides
            # whether a test item or a clap item follows.
            test_cfg = TEST_CFG.match(source, i)
            if skip_until is None and test_cfg:
                pending_test = True
                pending_from = test_cfg.end()
            if CLAP_DERIVE.match(source, i):
                clap_start = boundary
            attribute = 1
            i += 2
            continue
        if attribute and char == "[":
            attribute += 1
        elif attribute and char == "]":
            attribute -= 1
        if char == "{":
            if pending_test and skip_until is None:
                skip_until = depth
                pending_test = False
            if clap_start is not None:
                clap_open.append((clap_start, depth))
                clap_start = None
            depth += 1
            boundary = i + 1
        elif char == "}":
            depth -= 1
            if skip_until is not None and depth == skip_until:
                skip_until = None
            if clap_open and clap_open[-1][1] == depth:
                clap_items.append((clap_open.pop()[0], i + 1))
            boundary = i + 1
        elif char == ";":
            if pending_test and skip_until is None:
                declared = re.search(r"\bmod\s+(\w+)\s*$", source[pending_from:i])
                if declared:
                    test_modules.append(declared.group(1))
                pending_test = False
            if clap_start is not None:
                clap_items.append((clap_start, i + 1))
                clap_start = None
            boundary = i + 1
        i += 1
    code = list(source)
    for start, end in blanked:
        code[start:end] = " " * (min(end, n) - start)
    blanked_code = "".join(code)
    return RustScan(
        strings, test_modules, clap_items, compared, names, starts, blanked_code,
        diagnostic_helpers(source, blanked_code),
    )


def module_dir(path: Path) -> Path:
    if path.name in ("mod.rs", "main.rs", "lib.rs"):
        return path.parent
    return path.parent / path.stem


def rust_segments(root: Path, surface: Surface, files: list[Path]) -> list[Segment]:
    scans: dict[Path, tuple[str, RustScan]] = {}
    test_paths: set[Path] = set()
    for path in files:
        source = path.read_text(encoding="utf-8")
        scan = scan_rust(source)
        scans[path] = (source, scan)
        for name in scan.test_modules:
            base = module_dir(path)
            test_paths.add(base / f"{name}.rs")
            test_paths.add(base / name)

    def is_test(path: Path) -> bool:
        return "tests" in path.relative_to(root).parts[:-1] or any(
            path == t or t in path.parents for t in test_paths
        )

    code_files = {path: entry for path, entry in scans.items() if not is_test(path)}
    # The diagnostic helpers of all files outside test code: a helper of one
    # crate is called in another (`work_dir_refused`).
    helpers = frozenset(name for _, scan in code_files.values() for name, _, _ in scan.helpers)
    segments = []
    for path, (source, scan) in code_files.items():
        relative = path.relative_to(root)
        starts = line_starts(source)
        texts = scan.why_texts(helpers) if surface.select == "why" else scan.help_texts()
        for text, offsets, is_doc in texts:
            lines = [bisect.bisect_right(starts, o) for o in offsets]
            segments.append(Segment(relative.as_posix(), text, lines, placeholders=not is_doc))
    return segments


# --- ARB and Markdown ------------------------------------------------------


def line_starts(source: str) -> list[int]:
    starts = [0]
    starts.extend(m.end() for m in re.finditer("\n", source))
    return starts


def arb_segments(root: Path, surface: Surface, files: list[Path]) -> list[Segment]:
    segments = []
    for path in files:
        source = path.read_text(encoding="utf-8")
        relative = path.relative_to(root).as_posix()
        lines = source.splitlines()
        index = {}
        for number, line in enumerate(lines, start=1):
            key = re.match(r'\s*"([^"@][^"]*)"\s*:', line)
            if key:
                index.setdefault(key.group(1), number)
        messages = json.loads(source)
        kept: dict[str, set[str]] = {}
        for key, word, _ in surface.keep:
            value = messages.get(key)
            if not isinstance(value, str):
                raise SystemExit(f"check_terms: {relative}: surface {surface.name}: keep names no message {key!r}")
            if not re.search(rf"(?<!\w){re.escape(word)}(?!\w)", value, re.IGNORECASE):
                raise SystemExit(
                    f"check_terms: {relative}: surface {surface.name}: keep {key!r}: "
                    f"the message no longer carries {word!r}"
                )
            kept.setdefault(key, set()).add(word.lower())
        for key, value in messages.items():
            if key.startswith("@") or not isinstance(value, str):
                continue
            if not any(fnmatch.fnmatchcase(key, glob) for glob in surface.include_keys):
                continue
            if any(fnmatch.fnmatchcase(key, glob) for glob in surface.exclude_keys):
                continue
            line = index.get(key, 1)
            segments.append(Segment(relative, value, [line] * len(value), placeholders=True,
                                    kept_words=frozenset(kept.get(key, ()))))
    return segments


# --- TOML -------------------------------------------------------------------

# A table header (`[entries."llm.cloud"]`, `[[servers]]`) and a key line
# (`title = "…"`).
TOML_HEADER = re.compile(r"\s*(\[\[?)\s*([^\[\]]+?)\s*\]\]?\s*(?:#.*)?$")
TOML_KEY_LINE = re.compile(r"\s*((?:\"[^\"]*\"|'[^']*'|[A-Za-z0-9_-]+)"
                           r"(?:\s*\.\s*(?:\"[^\"]*\"|'[^']*'|[A-Za-z0-9_-]+))*)\s*=")
TOML_KEY_PART = re.compile(r"\"([^\"]*)\"|'([^']*)'|([A-Za-z0-9_-]+)")
TOML_MULTILINE = ('"' * 3, "'" * 3)

# The path of a value: the keys from the top, and the position of an element
# in an array of tables (`[[servers]]`) as a number.
TomlPath = tuple[str | int, ...]


def toml_key(text: str) -> tuple[str, ...]:
    """The parts of a dotted TOML key: `entries."llm.cloud"` is two."""
    return tuple(next(g for g in m.groups() if g is not None) for m in TOML_KEY_PART.finditer(text))


def toml_scan(line: str, block: str | None, depth: int) -> tuple[str | None, int, str | None]:
    """Read one line as TOML and return what is open after it: the delimiter
    of a multi-line string, or None; the depth of open arrays and inline
    tables; and the text of a comment after `#` outside any string, or None.
    A `#` inside a string is no comment."""
    i, n = 0, len(line)
    while i < n:
        if block is not None:
            j = line.find(block, i)
            # In a basic string an escaped quote does not close it.
            while block == TOML_MULTILINE[0] and j > 0 and (j - len(line[:j].rstrip("\\"))) % 2:
                j = line.find(block, j + 1)
            if j < 0:
                return block, depth, None
            i = j + 3
            # A closing delimiter may carry up to two quotes of the content.
            while i < n and line[i] == block[0]:
                i += 1
            block = None
            continue
        c = line[i]
        if c == "#":
            return None, depth, line[i + 1:]
        if line.startswith(TOML_MULTILINE, i):
            block, i = line[i:i + 3], i + 3
            continue
        if c == '"':
            i += 1
            while i < n and line[i] != '"':
                i += 2 if line[i] == "\\" else 1
            i += 1
            continue
        if c == "'":
            j = line.find("'", i + 1)
            i = n if j < 0 else j + 1
            continue
        if c in "[{":
            depth += 1
        elif c in "]}":
            depth -= 1
        i += 1
    return block, depth, None


def toml_comment(line: str) -> str:
    """The comment of a TOML line, after a `#` outside every string."""
    return toml_scan(line, None, 0)[2] or ""


def toml_index(source: str) -> dict[TomlPath, int]:
    """The line of every key, by the path of its value. Lines inside a
    multi-line string or a multi-line array are content, not keys."""
    index: dict[TomlPath, int] = {}
    arrays: dict[TomlPath, int] = {}

    def resolve(parts: tuple[str, ...]) -> TomlPath:
        # A subtable of an array of tables belongs to its last element.
        path: TomlPath = ()
        for part in parts:
            path += (part,)
            if path in arrays:
                path += (arrays[path],)
        return path

    table: TomlPath = ()
    block: str | None = None
    depth = 0
    for number, line in enumerate(source.splitlines(), start=1):
        if block is None and depth == 0:
            header = TOML_HEADER.match(line)
            if header:
                parts = toml_key(header.group(2))
                if header.group(1) == "[[":
                    base = resolve(parts[:-1]) + (parts[-1],)
                    arrays[base] = arrays.get(base, -1) + 1
                    table = base + (arrays[base],)
                else:
                    table = resolve(parts)
            else:
                key = TOML_KEY_LINE.match(line)
                if key:
                    index.setdefault(table + toml_key(key.group(1)), number)
        block, depth, _ = toml_scan(line, block, depth)
    return index


def toml_strings(value: object, path: TomlPath) -> Iterable[tuple[TomlPath, str]]:
    """Every string of a parsed TOML value, with the path of its key; the
    strings of an array share the key of the array, the tables of an array
    carry their position."""
    if isinstance(value, str):
        yield path, value
    elif isinstance(value, dict):
        for key, inner in value.items():
            yield from toml_strings(inner, path + (key,))
    elif isinstance(value, list):
        for position, inner in enumerate(value):
            yield from toml_strings(inner, path + (position,) if isinstance(inner, dict) else path)


def toml_line(index: dict[TomlPath, int], path: TomlPath) -> int | None:
    """The line of a value: its own key, or for a value in an inline table
    or an array the key that holds it."""
    for end in range(len(path), 0, -1):
        if path[:end] in index:
            return index[path[:end]]
    return None


def toml_segments(root: Path, surface: Surface, files: list[Path]) -> list[Segment]:
    """The string values of TOML data files (#284), such as the texts of the
    settings catalog. Keys are names, not prose, and are not read; the globs
    `include_keys` and `exclude_keys` choose the values by the dotted path of
    their key (`entries.llm.cloud.keywords`). The source line of a value is
    the line of its key, or of the key that holds its inline table or array;
    there the marker `terms: keep` may stand, in a comment."""
    segments = []
    for path in files:
        source = path.read_text(encoding="utf-8")
        relative = path.relative_to(root).as_posix()
        try:
            data = tomllib.loads(source)
        except tomllib.TOMLDecodeError as error:
            raise SystemExit(f"check_terms: {relative}: surface {surface.name}: {error}") from None
        index = toml_index(source)
        for key_path, value in toml_strings(data, ()):
            dotted = ".".join(part for part in key_path if isinstance(part, str))
            if not any(fnmatch.fnmatchcase(dotted, glob) for glob in surface.include_keys):
                continue
            if any(fnmatch.fnmatchcase(dotted, glob) for glob in surface.exclude_keys):
                continue
            line = toml_line(index, key_path)
            if line is None:
                raise SystemExit(
                    f"check_terms: {relative}: surface {surface.name}: no line found for the value of "
                    f"{dotted!r}; write its key as a `key = value` line"
                )
            segments.append(Segment(relative, value, [line] * len(value), placeholders=True, toml=True))
    return segments


# The keys of a translation's front matter whose values are names.
FRONT_MATTER_NAME = re.compile(r"(?:source|source-sha256|lang):")


def front_matter_end(lines: list[str]) -> int:
    """The number of the line that closes the front matter, or 0."""
    if not lines or lines[0].strip() != "---":
        return 0
    for number, line in enumerate(lines[1:], start=2):
        if line.strip() == "---":
            return number
    return 0


def markdown_segments(root: Path, surface: Surface, files: list[Path]) -> list[Segment]:
    """The lines of [files], and of the surface's `blocks` pages only the
    lines inside a block of the surface's language."""
    pages = [(path, False) for path in files] + [(path, True) for path in block_files(root, surface)]
    segments = []
    for path, blocks_only in pages:
        relative = path.relative_to(root).as_posix()
        fenced = False
        german = False
        lines = path.read_text(encoding="utf-8").splitlines()
        # The front matter of a translation names its original, the hash and
        # the language (`source: guides/agent-depot.md`): names, no prose. A
        # line with any other key is read like the text.
        skip = front_matter_end(lines)
        for number, line in enumerate(lines, start=1):
            if number <= skip and (number in (1, skip) or FRONT_MATTER_NAME.match(line)):
                continue
            stripped = line.strip()
            if stripped.startswith(("```", "~~~")):
                fenced = not fenced
                continue
            if stripped == "<!-- lang: de -->":
                german = True
                continue
            if stripped == "<!-- /lang -->":
                german = False
                continue
            if fenced or (german and surface.language != "de"):
                continue
            if blocks_only and not (german and surface.language == "de"):
                continue
            segments.append(Segment(relative, line, [number] * len(line), links=True))
    return segments


EXTRACTORS = {"rust": rust_segments, "arb": arb_segments, "markdown": markdown_segments, "toml": toml_segments}


# --- The check --------------------------------------------------------------


def exempt_spans(
    segment: Segment, stays: re.Pattern[str] | None, commands: frozenset[str]
) -> list[tuple[int, int, bool]]:
    """(start, end, strict) spans of the segment no old word may be reported
    in; a strict span (a "Stays" identifier) exempts only a shorter match."""
    spans = [(m.start(), m.end(), False) for m in BACKTICK_SPAN.finditer(segment.text)]
    if segment.placeholders:
        spans += [(m.start(), m.end(), False) for m in PLACEHOLDER.finditer(segment.text)]
    if segment.links:
        for m in LINK_TARGET.finditer(segment.text):
            group = m.lastgroup or ""
            spans.append((m.start(group), m.end(group), False))
    if stays is not None:
        spans += [(m.start(), m.end(), True) for m in stays.finditer(segment.text)]
    spans += command_spans(segment.text, commands)
    return spans


def is_exempt(start: int, end: int, spans: list[tuple[int, int, bool]]) -> bool:
    for s, e, strict in spans:
        if s <= start and end <= e and (not strict or e - s > end - start):
            return True
    return False


COMMENT_LINE = re.compile(r"\s*(?://|#|<!--)")


def marker(source_lines: list[str], line: int, toml: bool = False) -> tuple[bool, str]:
    """Whether the line carries `terms: keep`, and its reason.

    The marker may also stand in a comment line of its own directly above,
    where a formatter keeps it: `// terms: keep: the name of the RPC`. In
    markdown it is an HTML comment: `<!-- terms: keep: the reason -->`. In
    TOML it counts only in a comment after `#`, not inside a string value.
    """
    if not 0 < line <= len(source_lines):
        return False, ""
    text = toml_comment if toml else comment_text
    found = MARKER.search(text(source_lines[line - 1]))
    if not found and line > 1 and COMMENT_LINE.match(source_lines[line - 2]):
        found = MARKER.search(text(source_lines[line - 2]))
    if not found:
        return False, ""
    return True, found.group(1).strip()


def comment_text(line: str) -> str:
    """The line without the end of an HTML comment, which is no reason."""
    return re.sub(r"-->.*$", "", line)


def check(root: Path, glossary: Path, surfaces_file: Path) -> tuple[list[Row], list[Surface], Result]:
    rows = load_rows(root / glossary)
    surfaces = load_surfaces(root / surfaces_file)
    stays = stays_pattern(rows)
    commands = known_commands(root)
    result = Result()
    sources: dict[str, list[str]] = {}
    for surface in surfaces:
        files = surface_files(root, surface)
        segments = EXTRACTORS[surface.kind](root, surface, files)
        read = (rows if surface.table else []) + surface.rows(surfaces_file)
        patterns = [(row, row.pattern(surface.language)) for row in read]
        found: list[Occurrence] = []
        for segment in segments:
            spans = exempt_spans(segment, stays, commands)
            for row, pattern in patterns:
                if pattern is None:
                    continue
                for match in pattern.finditer(segment.text):
                    if is_exempt(match.start(), match.end(), spans):
                        continue
                    if match.group(0).lower() in segment.kept_words:
                        continue
                    line = segment.lines[match.start()]
                    if segment.path not in sources:
                        sources[segment.path] = (root / segment.path).read_text(encoding="utf-8").splitlines()
                    marked, reason = marker(sources[segment.path], line, segment.toml)
                    if marked and reason:
                        continue
                    note = "the marker `terms: keep` needs a reason" if marked else ""
                    found.append(Occurrence(segment.path, line, " ".join(match.group(0).split()), row, note))
        result.occurrences[surface.name] = found
    return rows, surfaces, result


def print_counts(rows: list[Row], surfaces: list[Surface], result: Result) -> None:
    names = [s.name for s in surfaces]
    counts = {name: Counter(o.row.number for o in result.occurrences[name]) for name in names}
    print("| # | Old (en) | " + " | ".join(names) + " |")
    print("|---|---|" + "---|" * len(names))
    for row in rows:
        old = ", ".join(row.old["en"]) or ", ".join(row.old["de"])
        cells = [str(counts[name][row.number]) for name in names]
        print(f"| {row.number} | {old} | " + " | ".join(cells) + " |")
    totals = [str(sum(counts[name].values())) for name in names]
    print("| | **Total** | " + " | ".join(f"**{t}**" for t in totals) + " |")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--glossary", type=Path, default=GLOSSARY)
    parser.add_argument("--surfaces", type=Path, default=SURFACES)
    parser.add_argument("--counts", action="store_true",
                        help="print the occurrences per row and surface")
    args = parser.parse_args(argv)

    rows, surfaces, result = check(args.root, args.glossary, args.surfaces)
    if args.counts:
        print_counts(rows, surfaces, result)
        return 0

    failed = 0
    for surface in surfaces:
        found = result.occurrences[surface.name]
        if surface.status != "enforced":
            continue
        for o in found:
            language = surface.language
            hint = f"; {o.note}" if o.note else ""
            where = o.row.where or f"docs/GLOSSARY.md, replacement table row {o.row.number}"
            print(
                f"{o.path}:{o.line}: old word \"{o.word}\" ({surface.name}); "
                f"use \"{o.row.new[language]}\" ({where}){hint}",
                file=sys.stderr,
            )
        failed += len(found)
    summary = ", ".join(
        f"{s.name} {len(result.occurrences[s.name])}" for s in surfaces if s.status == "pending"
    )
    enforced = ", ".join(s.name for s in surfaces if s.status == "enforced") or "none"
    if failed:
        print(f"check_terms: {failed} old words on enforced surfaces ({enforced}); "
              "replace them, quote an identifier in backticks, or mark the line "
              "with `terms: keep` and a reason", file=sys.stderr)
    else:
        print(f"check_terms: ok (enforced: {enforced})")
    if summary:
        print(f"check_terms: pending surfaces, old words left: {summary}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
