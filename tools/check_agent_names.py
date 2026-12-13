#!/usr/bin/env python3
"""No code outside an agent's adapter names the agent (GitHub #197).

Every agent is described once, by the `AgentDescriptor` next to its adapter
(`daemon/crates/sandbox/src/agent/<id>.rs`), and `AdapterRegistry::builtin`
is the only list of agents. Every other list (the depot's known agents, the
config's `agents.<id>` fields, the catalog's choices, the visible environment,
the user's program folders) is derived. This check keeps it that way: in
non-test Rust code under `daemon/`, outside the places below, no agent id may
appear as

* `ids`      -- a string literal that is exactly an id: `"opencode"`;
* `module`   -- a path into an agent's module: `opencode::`, `pi_config::`;
* `use`      -- an agent's module in a `use` list: `agent::{agy, claude}`;
* `adapter`  -- a built-in adapter type: `OpenCodeAdapter`;
* `setting`  -- a setting of one agent as a string: `"agents.claude.source"`;
* `folder`   -- an agent's own folder as a string: `".opencode/bin"`, `".codex"`;
* `path`     -- a path with the id as a segment: `"agents/opencode/models.json"`;
* `field`    -- a field of one agent in code: `config.agent.pi.web_access`.

`use` covers a single import too: `use crate::agent::claude;`,
`use crate::agent::claude as c;`.

Prose is not code: comments, documentation and a help example such as
`"humanitl go claude"` inside a longer text pass.

The ids come from the core table `daemon/crates/core-types/src/agents.rs`, so
a new agent is covered the moment it is registered.

Home of the names, never checked:
  daemon/crates/sandbox/src/agent/<id>.rs, <id>_*.rs, <id>/   the adapter
  daemon/crates/sandbox/src/agent/depot/recipe.rs              the recipes
  daemon/crates/core-types/src/agents.rs                       the id table

Test code is not checked: `#[cfg(test)]` items, `*_tests.rs`, `tests.rs`,
`tests/`, `test_support.rs`, and the fake daemon under `src/fake/`.

The few other places that still name an agent stand in `ALLOWED` below, each
with its reason. An entry that matches nothing is an error too, so the list
only shrinks.

The app learns every agent from the background service (GitHub #198): the
ids, the names and the capabilities. So in the Dart code under `app/lib`,
outside the fakes (`app/lib/core/ipc/fake_daemon_client.dart`,
`app/lib/core/ipc/fake/`) and generated code, no string literal may hold

* `dart-id`   -- an agent id as the whole literal (`'opencode'`), or as a
  key segment (`'agents.claude.source'`);
* `dart-name` -- a product name as a word: the display name of an adapter's
  descriptor (`display_name: "..."` in `agent/<id>.rs`) or its first word
  when that is a name of its own (`Claude` of `Claude Code`).

Comments pass, line and block comments alike; literals are read across
lines (triple quotes) and raw (`r'...'`) too. An interpolated key such as
`'agents.$agent.inference'` names no agent.

Usage:
  python3 tools/check_agent_names.py [--root DIR]
"""

from __future__ import annotations

import argparse
import os
import re
import sys
from dataclasses import dataclass
from pathlib import Path

ID_TABLE = "daemon/crates/core-types/src/agents.rs"
APP_LIB = "app/lib"
APP_FAKES = ("app/lib/core/ipc/fake_daemon_client.dart", "app/lib/core/ipc/fake/")
AGENT_DIR = "daemon/crates/sandbox/src/agent/"
HOMES = (ID_TABLE, AGENT_DIR + "depot/recipe.rs")
PRUNED = {".git", "target", "build", ".dart_tool", "generated", "node_modules", "fuzz"}


@dataclass(frozen=True)
class Allowed:
    """Places that may still name an agent, and why: one entry per concept."""

    paths: tuple[str, ...]
    pattern: re.Pattern[str]
    why: str


ALLOWED: tuple[Allowed, ...] = (
    Allowed(
        ("daemon/crates/sandbox/src/agent/mod.rs",),
        re.compile(r"^pub use crate::agent::\w+::\w+Adapter;$"),
        "the registry's module re-exports the adapter types",
    ),
    Allowed(
        ("daemon/crates/sandbox/src/agent/mod.rs",),
        re.compile(r"^Box::new\(\w+Adapter::new\(\)\),$"),
        "the one line per agent in AdapterRegistry::builtin",
    ),
    Allowed(
        ("daemon/crates/sandbox/src/lib.rs",),
        re.compile(r"^pub use crate::agent::\{"),
        "the crate root re-exports the adapter types",
    ),
    Allowed(
        ("daemon/crates/config/src/catalog.rs",),
        re.compile(r'^Def::key\("agents\.\w+\.inference", "agents", Control::Choice\)\.next\(\),$'),
        "the one settings row of an agent with its own providers (GitHub #112); "
        "the rows are a const table the config crate cannot derive",
    ),
    Allowed(
        (
            "daemon/crates/config/src/model.rs",
            "daemon/crates/ipc/src/sandbox.rs",
            "daemon/bin/humanitl/src/cmd/sandbox.rs",
        ),
        re.compile(
            r"^(?:pub )?\w+: \w+AgentConfig(?:::default\(\))?,$"
            r"|\(config\.agent\.\w+\.web_access\)$"
        ),
        "the settings only the pi adapter reads (`agent.pi.*`, HUM-309): the field "
        "in AgentRef and its two readers; the setting names must not change",
    ),
    Allowed(
        ("daemon/crates/sandbox/src/agent/briefing.rs",),
        re.compile(r'"(?:\.\./)*agents/\w+/briefing\.(?:en|de)\.md"'),
        "the shared briefing template still lives under agents/opencode/ in the "
        "repository; moving the files is out of scope for GitHub #197",
    ),
)


def agent_ids(root: Path) -> list[str]:
    """The ids of the core table, in its order."""
    text = (root / ID_TABLE).read_text(encoding="utf-8")
    body = text[text.index("macro_rules! with_agent_ids"):]
    body = body[: body.index("};")]
    ids = re.findall(r"^\s*([a-z][a-z0-9_]*)\s*=>\s*\"", body, re.MULTILINE)
    if not ids:
        sys.exit(f"check_agent_names: no agent ids found in {ID_TABLE}")
    return ids


def is_home(rel: str, ids: list[str]) -> bool:
    if rel in HOMES:
        return True
    if not rel.startswith(AGENT_DIR):
        return False
    rest = rel[len(AGENT_DIR):]
    first = rest.split("/", 1)[0]
    stem = first[:-3] if first.endswith(".rs") else first
    return any(stem == agent or stem.startswith(agent + "_") for agent in ids)


def is_test_file(rel: str) -> bool:
    name = rel.rsplit("/", 1)[-1]
    return (
        "/tests/" in rel
        or name == "tests.rs"
        or name.endswith("_tests.rs")
        or name == "test_support.rs"
        or "/src/fake/" in rel
    )


def rust_files(root: Path) -> list[str]:
    out = []
    for directory, subdirs, files in os.walk(root / "daemon"):
        subdirs[:] = sorted(d for d in subdirs if d not in PRUNED)
        for name in sorted(files):
            if name.endswith(".rs"):
                out.append(str(Path(directory, name).relative_to(root)))
    return out


def skip_item(lines: list[str], start: int) -> int:
    """The index after the item that begins at `start` (after its attribute):
    to the matching closing brace, or to the first `;` before any brace."""
    depth = 0
    seen_brace = False
    for index in range(start, len(lines)):
        code = strip_strings(lines[index])
        for char in code:
            if char == "{":
                depth += 1
                seen_brace = True
            elif char == "}":
                depth -= 1
            elif char == ";" and not seen_brace and depth == 0:
                return index + 1
        if seen_brace and depth <= 0:
            return index + 1
    return len(lines)


def strip_strings(line: str) -> str:
    """The line with string and char literals emptied, for brace counting."""
    line = re.sub(r'"(?:\\.|[^"\\])*"', '""', line)
    return re.sub(r"'(?:\\.|[^'\\])'", "''", line)


def code_lines(text: str) -> list[tuple[int, str]]:
    """The non-test, non-comment lines, with their numbers."""
    lines = text.split("\n")
    out: list[tuple[int, str]] = []
    index = 0
    while index < len(lines):
        stripped = lines[index].strip()
        if stripped.startswith("#[cfg(test)]") or stripped.startswith("#[cfg(all(test"):
            index = skip_item(lines, index + 1)
            continue
        if stripped.startswith("//") or not stripped:
            index += 1
            continue
        out.append((index + 1, stripped))
        index += 1
    return out


def statements(lines: list[tuple[int, str]]) -> list[tuple[int, str]]:
    """`use` statements joined to one line each; other lines as they are."""
    out: list[tuple[int, str]] = []
    pending: tuple[int, str] | None = None
    for number, line in lines:
        if pending is not None:
            pending = (pending[0], pending[1] + " " + line)
            if line.endswith(";"):
                out.append(pending)
                pending = None
            continue
        if re.match(r"(pub(\(\w+\))? )?use ", line) and not line.endswith(";"):
            pending = (number, line)
            continue
        out.append((number, line))
    if pending is not None:
        out.append(pending)
    return out


def rules(ids: list[str]) -> dict[str, re.Pattern[str]]:
    alt = "|".join(re.escape(agent) for agent in ids)
    return {
        "ids": re.compile(rf'"(?:{alt})"'),
        "module": re.compile(rf"\b(?:{alt})(?:_\w+)?::"),
        "use": re.compile(
            rf"^(?:pub(?:\(\w+\))? )?use .*(?:[{{,]\s*|::)(?:{alt})(?:_\w+)?(?:\s+as\s+\w+)?\s*[,}};]"
        ),
        "adapter": re.compile(r"\b(?!Agent)[A-Z]\w*Adapter\b"),
        # A key or a path, not prose: no whitespace inside the literal.
        "setting": re.compile(rf'"[^"\s]*\bagents\.(?:{alt})\.[^"\s]*"'),
        "folder": re.compile(rf'"[^"\s]*\.(?:{alt})(?:/[^"\s]*)?"'),
        # A path with the id as one of its segments: `"agents/opencode/x"`.
        "path": re.compile(rf'"(?:[^"\s]*/)?(?:{alt})(?:/[^"\s]*)?"'),
    }


def field_rule(ids: list[str]) -> re.Pattern[str]:
    """A field of one agent in code: `config.agent.pi.web_access`,
    `.agents.claude.source`, or a struct field named after it: `pub pi: X`.
    Matched with the string literals emptied, so a
    key in a help text stays prose."""
    alt = "|".join(re.escape(agent) for agent in ids)
    return re.compile(rf"\bagents?\.(?:{alt})\b|^(?:pub(?:\(\w+\))? )?(?:{alt})\s*:(?!:)")


def findings(root: Path) -> list[tuple[str, int, str, str]]:
    ids = agent_ids(root)
    checks = rules(ids)
    field = field_rule(ids)
    found = []
    for rel in rust_files(root):
        if is_home(rel, ids) or is_test_file(rel):
            continue
        text = (root / rel).read_text(encoding="utf-8")
        for number, line in statements(code_lines(text)):
            for name, pattern in checks.items():
                if pattern.search(line):
                    found.append((rel, number, name, line))
                    break
            else:
                if field.search(strip_strings(line)):
                    found.append((rel, number, "field", line))
    return found


def product_names(root: Path, ids: list[str]) -> list[str]:
    """The display names of the adapters' descriptors, and the first word of
    each name of several words, longest first."""
    names: set[str] = set()
    agent_dir = root / AGENT_DIR
    if agent_dir.is_dir():
        for path in sorted(agent_dir.iterdir()):
            rel = str(path.relative_to(root))
            if path.suffix != ".rs" or not is_home(rel, ids):
                continue
            text = path.read_text(encoding="utf-8")
            for name in re.findall(r'display_name:\s*"([^"]+)"', text):
                names.add(name)
                first = name.split()[0]
                if first != name and len(first) >= 4:
                    names.add(first)
    return sorted(names, key=lambda name: (-len(name), name))


def dart_files(root: Path) -> list[str]:
    out = []
    base = root / APP_LIB
    if not base.is_dir():
        return out
    for directory, subdirs, files in os.walk(base):
        subdirs[:] = sorted(d for d in subdirs if d not in PRUNED)
        for name in sorted(files):
            if name.endswith(".dart") and not name.endswith((".g.dart", ".freezed.dart")):
                rel = str(Path(directory, name).relative_to(root))
                if not rel.startswith(APP_FAKES):
                    out.append(rel)
    return out


def dart_literals(text: str) -> list[tuple[int, str]]:
    """The string literals of a Dart file with the line each starts on:
    single, double and triple quotes, raw (`r'...'`) or not, across lines.
    Line comments and block comments (nested, as in Dart) are skipped. An
    interpolation `${...}` stays part of its literal."""
    out: list[tuple[int, str]] = []
    index = 0
    line = 1
    size = len(text)
    while index < size:
        if text.startswith("//", index):
            end = text.find("\n", index)
            index = size if end < 0 else end
            continue
        if text.startswith("/*", index):
            depth = 0
            while index < size:
                if text.startswith("/*", index):
                    depth += 1
                    index += 2
                elif text.startswith("*/", index):
                    depth -= 1
                    index += 2
                    if depth == 0:
                        break
                else:
                    line += text[index] == "\n"
                    index += 1
            continue
        char = text[index]
        if char in "'\"":
            raw = index > 0 and text[index - 1] in "rR" and (
                index < 2 or not (text[index - 2].isalnum() or text[index - 2] == "_")
            )
            quote = text[index] * 3 if text.startswith(char * 3, index) else char
            index += len(quote)
            start, first = index, line
            while index < size and not text.startswith(quote, index):
                if len(quote) == 1 and text[index] == "\n":
                    break
                if text[index] == "\\" and not raw:
                    index += 1
                line += index < size and text[index] == "\n"
                index += 1
            out.append((first, text[start:index]))
            index += len(quote)
            continue
        line += char == "\n"
        index += 1
    return out


def dart_findings(root: Path, ids: list[str]) -> list[tuple[str, int, str, str]]:
    alt = "|".join(re.escape(agent) for agent in ids)
    id_rule = re.compile(rf"^(?:{alt})$|\bagents?\.(?:{alt})\b")
    names = product_names(root, ids)
    name_rule = (
        re.compile("|".join(rf"(?<![\w-]){re.escape(name)}(?![\w-])" for name in names))
        if names
        else None
    )
    found = []
    for rel in dart_files(root):
        text = (root / rel).read_text(encoding="utf-8")
        lines = text.split("\n")
        for number, literal in dart_literals(text):
            shown = lines[number - 1].strip()
            if id_rule.search(literal.strip()) or any(
                id_rule.search(part.strip()) for part in literal.split("\n")
            ):
                found.append((rel, number, "dart-id", shown))
            elif name_rule is not None and name_rule.search(literal):
                found.append((rel, number, "dart-name", shown))
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    args = parser.parse_args()
    root: Path = args.root

    used = [False] * len(ALLOWED)
    errors = []
    for rel, number, rule, line in findings(root) + dart_findings(root, agent_ids(root)):
        hit = next(
            (
                index
                for index, allowed in enumerate(ALLOWED)
                if rel in allowed.paths and allowed.pattern.search(line)
            ),
            None,
        )
        if hit is None:
            errors.append(f"{rel}:{number}: [{rule}] names an agent outside its adapter: {line}")
        else:
            used[hit] = True
    for index, allowed in enumerate(ALLOWED):
        if not used[index] and any((root / path).exists() for path in allowed.paths):
            errors.append(
                f"{', '.join(allowed.paths)}: allow-list entry {allowed.pattern.pattern!r} matches nothing; "
                "remove it from tools/check_agent_names.py"
            )
    if errors:
        print("\n".join(errors), file=sys.stderr)
        print(
            "\nAn agent is described by the AgentDescriptor next to its adapter "
            "(daemon/crates/sandbox/src/agent/<id>.rs); derive the list from "
            "AdapterRegistry::builtin instead of naming the agent (GitHub #197). "
            "The app takes ids, names and capabilities from the background "
            "service (GitHub #198).",
            file=sys.stderr,
        )
        return 1
    print("check_agent_names: no agent named outside its adapter")
    return 0


if __name__ == "__main__":
    sys.exit(main())
