#!/usr/bin/env python3
"""Offline link check for the Markdown documentation (HUM-059).

Every relative link in README.md, README.de.md, SECURITY.md and every
Markdown file under docs/ must point at a file or directory that exists, and
a #fragment into a Markdown file must name a heading (GitHub slug rules) or an
explicit <a id=...>/<a name=...> anchor in it. External links (any scheme,
for example https: or mailto:) are not fetched: that would make CI depend on
other people's servers. They are checked by hand before a release.

This replaces `lychee --offline --include-fragments` from the spec: the same
two checks, without a binary that CI would have to download and pin.

Translations under docs/translations/<lang>/ (HUM-346) are checked the way the
website renders them (#171, website/src/lib/remark-docs.mjs and
rehype-docs.mjs): a relative Markdown link or image path resolves against
the original docs/<path>, not against the translation; raw HTML href/src is
not rewritten and resolves against the translation itself. A #fragment is
checked against the page the site shows in the translation's language: the
translation of the target when there is one, otherwise the original. A
translated page carries the ids of the original's headings and its own
explicit anchors; only when the heading structure differs does it keep its own
heading ids, with every heading id of the original added as an empty anchor.

Usage:
  scripts/ci/check-doc-links.py               check the repository
  scripts/ci/check-doc-links.py FILE...       check these files only
  scripts/ci/check-doc-links.py --self-test   prove every check fails on a broken case
"""

from __future__ import annotations

import os
import re
import sys
import tempfile
import unicodedata
from pathlib import Path
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[2]
TOP_LEVEL = ("README.md", "README.de.md", "SECURITY.md")

FENCE = re.compile(r"^\s{0,3}(```|~~~)")
INLINE_CODE = re.compile(r"(`+)(.+?)\1")
# [text](target) and ![alt](target); the target ends at whitespace or ")".
MD_LINK = re.compile(r"!?\[(?:[^\[\]]|\[[^\]]*\])*\]\(\s*<?([^)\s>]+)>?(?:\s+\"[^\"]*\")?\s*\)")
HTML_LINK = re.compile(r"""(?:href|src)\s*=\s*["']([^"']+)["']""")
# <source srcset="a.png 1x, b.png 2x">: a list of candidates, each a URL and an
# optional descriptor. Every URL is checked, not only the first (HUM-344).
HTML_SRCSET = re.compile(r"""srcset\s*=\s*["']([^"']+)["']""")
HEADING = re.compile(r"^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$")
EXPLICIT_ANCHOR = re.compile(r"""<a\s+[^>]*(?:id|name)\s*=\s*["']([^"']+)["']""")
SCHEME = re.compile(r"^[a-zA-Z][a-zA-Z0-9+.-]*:")


def strip_code(lines: list[str]) -> list[str]:
    """Blank out fenced code blocks and inline code spans, keep line numbers."""
    out = []
    fenced = None
    for line in lines:
        match = FENCE.match(line)
        if fenced is None and match:
            fenced = match.group(1)
            out.append("")
            continue
        if fenced is not None:
            if line.strip().startswith(fenced):
                fenced = None
            out.append("")
            continue
        out.append(INLINE_CODE.sub(" ", line))
    return out


def slug(text: str) -> str:
    """The anchor GitHub gives a heading."""
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)  # links keep their text
    text = re.sub(r"<[^>]+>", "", text)  # inline HTML
    text = text.replace("`", "")
    text = text.strip().lower()
    kept = []
    for char in text:
        category = unicodedata.category(char)
        if char in (" ", "-", "_") or category[0] in ("L", "N") or category == "Mn":
            kept.append(char)
    return "".join(kept).replace(" ", "-")


def headings_of(path: Path) -> list[tuple[int, str]]:
    """ATX headings outside code fences as (level, text), and explicit anchors as (0, id).

    Known limitation: setext headings (a line underlined with === or ---) are
    not counted. The documentation uses ATX headings only; a setext heading
    would shift the comparison of heading levels between a translation and its
    original.
    """
    found: list[tuple[int, str]] = []
    fenced = None
    for line in path.read_text(encoding="utf-8").splitlines():
        match = FENCE.match(line)
        if fenced is None and match:
            fenced = match.group(1)
            continue
        if fenced is not None:
            if line.strip().startswith(fenced):
                fenced = None
            continue
        heading = HEADING.match(line)
        if heading:
            found.append((len(heading.group(1)), heading.group(2)))
        for anchor in EXPLICIT_ANCHOR.findall(line):
            found.append((0, anchor))
    return found


def heading_ids(entries: list[tuple[int, str]]) -> set[str]:
    """The ids of the headings among `entries`, numbered on repeats like GitHub does."""
    names: set[str] = set()
    seen: dict[str, int] = {}
    for level, text in entries:
        if level == 0:
            continue
        base = slug(text)
        count = seen.get(base, 0)
        seen[base] = count + 1
        names.add(base if count == 0 else f"{base}-{count}")
    return names


def anchors_of(path: Path, cache: dict) -> set[str]:
    if path in cache:
        return cache[path]
    entries = headings_of(path)
    names = heading_ids(entries) | {text for level, text in entries if level == 0}
    cache[path] = names
    return names


def original_of(path: Path, root: Path) -> Path | None:
    """The original of a translation docs/translations/<lang>/<p>, that is docs/<p>; else None."""
    translations = (root / "docs" / "translations").resolve()
    try:
        parts = path.resolve().relative_to(translations).parts
    except ValueError:
        return None
    if len(parts) < 2:
        return None
    return (root / "docs").resolve().joinpath(*parts[1:])


def translation_anchors(path: Path, original: Path, cache: dict) -> set[str]:
    """The ids a translated page carries on the website (rehype-docs.mjs, applySourceIds).

    Same heading levels in the same order: every heading takes the id of the
    original's heading at its place. Otherwise the page keeps its own heading
    ids and gains every heading id of the original as an empty anchor
    (keepSourceAnchors). Explicit <a id> anchors of the translation stay; those
    of the original do not, the page renders the translation's text.
    """
    key = ("translation", path)
    if key in cache:
        return cache[key]
    own = headings_of(path)
    theirs = headings_of(original)
    names = heading_ids(theirs) | {text for level, text in own if level == 0}
    if [level for level, _ in own if level] != [level for level, _ in theirs if level]:
        names |= heading_ids(own)
    cache[key] = names
    return names


def rendered_anchors(page: Path, lang: str, cache: dict, root: Path) -> tuple[Path, set[str]]:
    """The page the website shows for the Markdown file `page` in `lang`, with its ids.

    The site sends a link to a page of the reader's language (docs.ts,
    resolveVersion): the translation docs/translations/<lang>/<p> when there is
    one, otherwise the original.
    """
    original = original_of(page, root)
    if original is not None:
        if not original.is_file():
            return page, anchors_of(page, cache)
        return page, translation_anchors(page, original, cache)
    try:
        relative = page.resolve().relative_to((root / "docs").resolve())
    except ValueError:
        return page, anchors_of(page, cache)
    translated = (root / "docs" / "translations" / lang / relative).resolve()
    if translated.is_file():
        return translated, translation_anchors(translated, page, cache)
    return page, anchors_of(page, cache)


def check_file(path: Path, cache: dict, root: Path = ROOT) -> list[str]:
    errors = []
    original = original_of(path, root)
    if original is not None and not original.is_file():
        return [f"{os.path.relpath(path, root)}:1: translation without an original: "
                f"{os.path.relpath(original, root)} does not exist"]
    lang = path.resolve().relative_to((root / "docs" / "translations").resolve()).parts[0] \
        if original is not None else None
    lines = strip_code(path.read_text(encoding="utf-8").splitlines())
    for number, line in enumerate(lines, start=1):
        # Die Website liest Markdown-Links und -Bilder einer Übersetzung relativ
        # zum Original (remark-docs.mjs); rohes HTML schreibt sie nicht um, es
        # gilt relativ zur übersetzten Seite selbst.
        targets = [(t, original or path) for t in MD_LINK.findall(line)]
        targets += [(t, path) for t in HTML_LINK.findall(line)]
        for srcset in HTML_SRCSET.findall(line):
            targets += [(c.split()[0], path) for c in srcset.split(",") if c.strip()]
        for target, link_base in targets:
            if SCHEME.match(target) or target.startswith("//"):
                continue
            file_part, _, fragment = target.partition("#")
            # `../UX.md?x=1#a` zeigt auf UX.md (remark-docs.mjs).
            file_part = unquote(file_part.partition("?")[0])
            where = f"{os.path.relpath(path, root)}:{number}"
            if file_part:
                resolved = (link_base.parent / file_part).resolve()
            else:
                resolved = path.resolve()
            if not resolved.exists():
                via = (f" (relative to {os.path.relpath(link_base, root)})"
                       if link_base != path else "")
                errors.append(f"{where}: link target does not exist: {target}{via}")
                continue
            if fragment and resolved.is_file() and resolved.suffix == ".md":
                # Nur eine Übersetzung wird hier nach der Website geprüft; README.md
                # und die Originale liest man auch auf GitHub, mit den Ankern der Datei.
                if lang is None:
                    shown, names = resolved, anchors_of(resolved, cache)
                else:
                    shown, names = rendered_anchors(resolved, lang, cache, root)
                if unquote(fragment) not in names:
                    errors.append(f"{where}: no heading or anchor #{fragment} in "
                                  f"{os.path.relpath(shown, root)}")
    return errors


def default_files(root: Path) -> list[Path]:
    files = [root / name for name in TOP_LEVEL if (root / name).is_file()]
    # Übersetzungen (HUM-346) gehören dazu (#171): Ihre relativen Ziele gelten
    # relativ zum Original, check_file liest sie so, wie die Website es tut.
    files += sorted((root / "docs").rglob("*.md"))
    return files


def collect(files: list[Path], root: Path = ROOT) -> list[str]:
    cache: dict = {}
    errors = []
    for path in files:
        errors += check_file(path, cache, root)
    return errors


def run(files: list[Path]) -> int:
    errors = collect(files)
    for error in errors:
        print(f"check-doc-links: {error}", file=sys.stderr)
    if errors:
        print(f"check-doc-links: {len(errors)} broken link(s)", file=sys.stderr)
        return 1
    print(f"check-doc-links: ok ({len(files)} files)")
    return 0


def self_test() -> int:
    """Each case writes one broken link next to a valid page and expects it found."""
    cases = {
        "valid": ("[a](other.md#second-heading) [b](other.md) [c](#local) "
                  "[d](sub/) [e](https://example.com/x) ![i](img.png) "
                  "`[skip](missing.md)` [f](other.md#explicit) [g](other.md#second-heading-1) "
                  "[h](other.md?plain=1#second-heading)",
                  None),
        "missing-file": ("[a](nothere.md)", "link target does not exist: nothere.md"),
        "missing-fragment": ("[a](other.md#nope)", "no heading or anchor #nope"),
        "missing-local-fragment": ("[a](#nope)", "no heading or anchor #nope"),
        "html-src": ('<img src="gone.png">', "link target does not exist: gone.png"),
        "html-srcset": ('<source srcset="img.png 1x, gone.png 2x">',
                        "link target does not exist: gone.png"),
    }
    failures = 0
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        (base / "sub").mkdir()
        (base / "img.png").write_bytes(b"")
        (base / "other.md").write_text(
            "# Other\n\n## Second `heading`\n\n## Second heading\n\n<a id=\"explicit\"></a>\n\n"
            "```\n## not a heading\n```\n", encoding="utf-8")
        for name, (body, want) in cases.items():
            page = base / f"{name}.md"
            page.write_text(f"# Page\n\n## Local\n\n{body}\n", encoding="utf-8")
            errors = check_file(page, {})
            if want is None and errors:
                print(f"self-test: {name}: expected no error, got {errors}", file=sys.stderr)
                failures += 1
            elif want is not None and not any(want in e for e in errors):
                print(f"self-test: {name}: expected '{want}', got {errors}", file=sys.stderr)
                failures += 1
    failures += translation_self_test()
    if failures == 0:
        print(f"check-doc-links: self-test ok ({len(cases) + len(TRANSLATION_CASES)} cases)")
    return 1 if failures else 0


# Übersetzungen (#171): Jeder Fall legt docs/translations/de/page.md neben ein
# Original docs/page.md und erwartet den Fehler mit Datei und Zeile. Er läuft über
# default_files, damit eine abgeschaltete Suche nach Übersetzungen auffällt.
TRANSLATION_CASES = {
    # Relativ zum Original: other.md und img.png liegen nur unter docs/. Rohes
    # HTML gilt relativ zur Übersetzung: local.png liegt nur neben ihr.
    "translation-valid": ("[a](other.md#second-heading) [b](#local) [c](img.png) "
                          "[d](#eigener-anker) [e](guide/) [f](linked.md#shared) "
                          "[g](linked.md#nur-deutsch) [h](other.md?plain=1#second-heading) "
                          '<img src="local.png">', None, {}),
    "translation-missing-anchor": ("[a](other.md#nope)",
                                   "docs/translations/de/page.md:5: no heading or anchor #nope "
                                   "in docs/other.md", {}),
    # Eine übersetzte Überschrift trägt auf der Website die ID des Originals.
    "translation-own-heading-id": ("[a](#lokal)", "docs/translations/de/page.md:5: "
                                   "no heading or anchor #lokal", {}),
    "translation-missing-file": ("[a](missing.md)", "docs/translations/de/page.md:5: "
                                 "link target does not exist: missing.md", {}),
    # Ein Link auf eine übersetzte Seite landet auf der Übersetzung: Der
    # explizite Anker des englischen Originals steht dort nicht.
    "translation-target-english-anchor": ("[a](linked.md#only-english)",
                                          "docs/translations/de/page.md:5: no heading or anchor "
                                          "#only-english in docs/translations/de/linked.md", {}),
    "translation-target-own-heading-id": ("[a](linked.md#geteilt)",
                                          "docs/translations/de/page.md:5: no heading or anchor "
                                          "#geteilt in docs/translations/de/linked.md", {}),
    "translation-html-relative-to-page": ('<img src="img.png">',
                                          "docs/translations/de/page.md:5: link target does not "
                                          "exist: img.png", {}),
    "translation-without-original": ("", "docs/translations/de/orphan.md:1: translation without "
                                     "an original: docs/orphan.md does not exist",
                                     {"translations/de/orphan.md": "# Waise\n"}),
    # Abweichende Gliederung: Die Seite behält ihre eigenen IDs (keepSourceAnchors).
    "translation-structure-fallback": ("## Zusatz\n\n[a](#lokal) [b](#local) [c](#zusatz)",
                                       None, {}),
}


def translation_self_test() -> int:
    failures = 0
    for name, (body, want, extra) in TRANSLATION_CASES.items():
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            docs = base / "docs"
            german = docs / "translations" / "de"
            german.mkdir(parents=True)
            (docs / "guide").mkdir()
            (docs / "img.png").write_bytes(b"")
            (german / "local.png").write_bytes(b"")
            (docs / "other.md").write_text("# Other\n\n## Second heading\n", encoding="utf-8")
            (docs / "linked.md").write_text(
                "# Linked\n\n## Shared\n\n<a id=\"only-english\"></a>\n", encoding="utf-8")
            (german / "linked.md").write_text(
                "# Verlinkt\n\n## Geteilt\n\n<a id=\"nur-deutsch\"></a>\n", encoding="utf-8")
            (docs / "page.md").write_text("# Page\n\n## Local\n", encoding="utf-8")
            (german / "page.md").write_text(
                f"# Seite\n\n## Lokal\n\n{body}\n\n<a id=\"eigener-anker\"></a>\n",
                encoding="utf-8")
            for relative, content in extra.items():
                (docs / relative).write_text(content, encoding="utf-8")
            errors = collect(default_files(base), base)
        if want is None and errors:
            print(f"self-test: {name}: expected no error, got {errors}", file=sys.stderr)
            failures += 1
        elif want is not None and not any(want in e for e in errors):
            print(f"self-test: {name}: expected '{want}', got {errors}", file=sys.stderr)
            failures += 1
    return failures


def main(argv: list[str]) -> int:
    if argv[1:] == ["--self-test"]:
        return self_test()
    if len(argv) > 1:
        return run([Path(arg).resolve() for arg in argv[1:]])
    return run(default_files(ROOT))


if __name__ == "__main__":
    sys.exit(main(sys.argv))
