//! Titel und Sätze des Hintergrunddienstes und der Kommandozeile sind
//! Englisch (GitHub #265, #271): der Titel jedes registrierten Codes, jede
//! Überschreibung mit `.title("…")` und jeder andere Satz im Quelltext. Die
//! App übersetzt anhand des Codes; ein deutscher Satz stünde in jeder
//! englischen Oberfläche und in `--json`.
//!
//! Die Tests lesen Dateien und stehen darum hier und nicht im Kern-Crate
//! (`check-deps`).

#![allow(clippy::panic)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use humanitl_core::diagnostics::codes::CODES;

/// Deutsche Funktionswörter und Wörter alter Titel, die in keinem englischen
/// Satz des Quelltexts vorkommen.
const GERMAN: &[&str] = &[
    "nicht",
    "kein",
    "keine",
    "ist",
    "der",
    "das",
    "und",
    "oder",
    "mit",
    "ohne",
    "für",
    "ungültig",
    "fehlt",
    "zu",
    "zur",
    "zum",
    "im",
    "ein",
    "eine",
    "bereits",
    "belegt",
    "abgebrochen",
    "fehlgeschlagen",
];

/// Wörter, die `app_de.arb` hat und `app_en.arb` nicht, die aber auch
/// englisch sind („Standard output closed"). Trifft ein Test einen
/// harmlosen englischen Text, kommt sein Wort klein geschrieben hierher.
const ENGLISH_TOO: &[&str] = &["links", "man", "parameter", "standard"];

/// Die Wörter eines Texts, klein geschrieben.
fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

/// Das Wort, an dem ein Satz deutsch liest, oder `None`. Eine Näherung:
/// Umlaute, ß und die Wörter aus [`GERMAN`].
fn german_in(text: &str) -> Option<String> {
    if let Some(letter) = text.chars().find(|c| "äöüßÄÖÜ".contains(*c)) {
        return Some(letter.to_string());
    }
    words(text).find(|word| GERMAN.contains(&word.as_str()))
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Jede Meldung einer ARB-Datei der App: Schlüssel und Text.
fn arb(language: &str) -> Vec<(String, String)> {
    let path = workspace().join(format!("../app/l10n/app_{language}.arb"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let messages: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    messages
        .into_iter()
        .filter(|(key, _)| !key.starts_with('@'))
        .filter_map(|(key, value)| Some((key, value.as_str()?.to_owned())))
        .collect()
}

/// Die Wörter, die nur die deutsche Oberfläche benutzt, ohne
/// [`ENGLISH_TOO`].
fn german_only() -> BTreeSet<String> {
    let of = |language| -> BTreeSet<String> {
        arb(language)
            .iter()
            .flat_map(|(_, text)| words(text).collect::<Vec<_>>())
            .collect()
    };
    let mut german: BTreeSet<String> = of("de").difference(&of("en")).cloned().collect();
    german.retain(|word| !ENGLISH_TOO.contains(&word.as_str()));
    german
}

/// GitHub #271: Kein Titel des Registers liest deutsch. Eine Liste von Hand
/// übersah „Mount verboten"; hier sind es alle Wörter, die `app_de.arb` hat
/// und `app_en.arb` nicht. Dass das reicht, zeigt die Gegenprobe: Jeder
/// deutsche Titel der App fiele auf.
///
/// Mutationsbeweis: „Mount verboten" als Titel von `SANDBOX_006` lässt
/// diesen Test fallen und den in `codes.rs` nicht.
#[test]
fn no_title_of_the_register_uses_a_german_word() {
    let german = german_only();
    let found = |title: &str| words(title).find(|word| german.contains(word));
    for info in CODES {
        assert_eq!(
            found(info.title),
            None,
            "{}: {} reads German; if the word is English, add it to ENGLISH_TOO in this file",
            info.code,
            info.title
        );
    }
    let titles: Vec<(String, String)> = arb("de")
        .into_iter()
        .filter(|(key, _)| key.starts_with("diag") && key.ends_with("Title"))
        .collect();
    assert!(titles.len() >= 200, "{} titles", titles.len());
    for (key, title) in titles {
        assert!(found(&title).is_some(), "{key}: {title} goes unnoticed");
    }
    for title in [
        "Standard output closed",
        "Parameter out of range",
        "Symbolic links not allowed",
        "Man page missing",
    ] {
        assert_eq!(found(title), None, "{title} is English");
    }
}

/// Jede Rust-Datei unter `bin` und `crates`, ohne `target`.
fn sources() -> Vec<PathBuf> {
    fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name == "target") {
                    continue;
                }
                walk(&path, files);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }
    let mut files = Vec::new();
    for top in ["bin", "crates"] {
        walk(&workspace().join(top), &mut files);
    }
    assert!(files.len() > 100, "the workspace was not found");
    files
}

/// Was in den Klammern eines `.title(…)` steht.
#[derive(Debug, PartialEq, Eq)]
enum Title<'a> {
    /// Der Text einer Zeichenkette, auch der eines `format!`.
    Text(&'a str),
    /// Etwas anderes, das sich hier nicht lesen lässt.
    Other(&'a str),
}

/// Jeder Titel, mit dem ein Quelltext einen Befund überschreibt. Ausgenommen
/// sind Kommentare, der Titel eines anderen Befunds, der nur weitergereicht
/// wird (`diagnostic.title`), und die Rahmen des Terminals (`Block`).
fn overrides(source: &str) -> Vec<Title<'_>> {
    let mut found = Vec::new();
    for (at, call) in source.match_indices(".title(") {
        let before = &source[..at];
        let line = before.rsplit('\n').next().unwrap_or_default();
        let statement = before.rsplit(';').next().unwrap_or_default();
        if line.trim_start().starts_with("//") || statement.contains("Block::") {
            continue;
        }
        let argument = source[at + call.len()..].trim_start();
        let text = argument
            .strip_prefix("format!(")
            .map_or(argument, str::trim_start);
        if let Some(text) = text.strip_prefix('"') {
            found.push(Title::Text(text.split('"').next().unwrap_or_default()));
            continue;
        }
        let argument = argument.split(')').next().unwrap_or_default().trim_end();
        let passed_on = argument
            .rsplit_once('.')
            .is_some_and(|(_, field)| field == "title");
        if !passed_on {
            found.push(Title::Other(argument));
        }
    }
    found
}

/// Dasselbe für Titel, die ein Befund mit `.title("…")` überschreibt
/// (GitHub #265): Jede Datei des Arbeitsbereichs wird nach solchen
/// Zeichenketten durchsucht, damit kein deutscher Titel über diesen Weg
/// zurückkommt. Ein Titel aus einer Konstante oder Variable fällt auf, denn
/// seine Sprache sieht dieser Test nicht.
///
/// Mutationsbeweis: der alte Titel „gRPC-Server abgebrochen" als
/// Überschreibung in `humanitld/src/systemd.rs` lässt diesen Test fallen,
/// ebenso derselbe Titel aus einer Konstante.
#[test]
fn no_override_brings_a_german_title_back() {
    let german = german_only();
    let mut found = Vec::new();
    let mut texts = 0;
    for file in sources() {
        if file.ends_with("tests/no_german_title_override.rs") {
            continue;
        }
        let source = std::fs::read_to_string(&file).unwrap_or_default();
        for title in overrides(&source) {
            let why = match title {
                Title::Text(text) => {
                    texts += 1;
                    german_in(text).or_else(|| words(text).find(|w| german.contains(w)))
                }
                Title::Other(_) => Some("write the title as a literal".to_owned()),
            };
            if let Some(why) = why {
                found.push(format!("{}: {title:?} ({why})", file.display()));
            }
        }
    }
    assert!(texts > 0, "no override found, the search is broken");
    assert!(
        found.is_empty(),
        "German titles (an English word goes into ENGLISH_TOO): {found:#?}"
    );
}

#[test]
fn the_title_overrides_of_a_source_are_found() {
    let source = r#"
        // .title(COMMENT)
        a.title("one");
        a.why("see https://example.com").title("after a URL");
        a.title(
            "two",
        );
        a.title(format!("three {x}"));
        a.title(TITLE);
        a.title(other.title);
        Block::bordered().title(name);
    "#;
    assert_eq!(
        overrides(source),
        [
            Title::Text("one"),
            Title::Text("after a URL"),
            Title::Text("two"),
            Title::Text("three {x}"),
            Title::Other("TITLE"),
        ]
    );
}

/// Die gewöhnlichen Zeichenketten eines Quelltexts, jede mit dem Code davor.
/// Kommentare, Zeichen wie `'"'` und rohe Zeichenketten (Skripte, Dateien)
/// bleiben draußen.
fn literals(source: &str) -> Vec<(&str, &str)> {
    let bytes = source.as_bytes();
    let from = |at: usize| source.get(at..).unwrap_or_default();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = from(at);
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("r\"") || rest.starts_with("r#") {
            let hashes = rest[1..].bytes().take_while(|b| *b == b'#').count();
            let open = 1 + hashes;
            if bytes.get(at + open) == Some(&b'"') {
                let close = format!("\"{}", "#".repeat(hashes));
                let body = from(at + open + 1);
                at += open + 1 + body.find(&close).unwrap_or(body.len()) + close.len();
            } else {
                at += open;
            }
        } else if rest.starts_with("'\\") {
            // `'\''` und `'\\'`: Das Zeichen nach dem Schrägstrich zählt nicht.
            at += 3 + from(at + 3).find('\'').unwrap_or_default() + 1;
        } else if rest.starts_with("'\"'") {
            at += 3;
        } else if bytes[at] == b'"' {
            let start = at + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            let end = end.min(bytes.len());
            found.push((&source[..at], source.get(start..end).unwrap_or_default()));
            at = end + 1;
        } else {
            at += 1;
        }
    }
    found
}

/// Ob der Code vor einer Zeichenkette sagt, dass sie deutsch sein darf: die
/// deutsche Hälfte eines Textpaars, oder die Begründung einer Lint-Ausnahme.
fn german_on_purpose(before: &str) -> bool {
    let before = before.trim_end();
    // Ganze Namen: `code:` und `mode:` enden auch auf `de:`.
    let named = |mark: &str| {
        before
            .strip_suffix(mark)
            .is_some_and(|rest| !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_'))
    };
    named("de:") || named("reason =") || before.ends_with("_DE: &str =")
}

/// Der Quelltext ohne seine Testmodule (`#[cfg(test)] mod name { … }`). Jedes
/// endet an der schließenden Klammer auf seiner Einrückung. Ein `mod tests;`,
/// ein `use` oder eine Hilfsfunktion unter `#[cfg(test)]` verbirgt den Rest
/// der Datei nicht.
fn without_test_modules(source: &str) -> String {
    let mut kept = String::new();
    let mut rest = source;
    while let Some(at) = rest.find("#[cfg(test)]") {
        let (before, module) = rest.split_at(at);
        let mut item = module["#[cfg(test)]".len()..].trim_start();
        while let Some(attribute) = item.strip_prefix("#[") {
            let end = attribute.find("]\n").map_or(attribute.len(), |end| end + 1);
            item = attribute[end..].trim_start();
        }
        let head = item.lines().next().unwrap_or_default();
        let is_module = head.starts_with("mod ") && head.ends_with('{');
        kept.push_str(before);
        if is_module {
            let indent = before.rsplit('\n').next().unwrap_or_default();
            let close = format!("\n{indent}}}\n");
            let end = item
                .find(&close)
                .map_or(item.len(), |end| end + close.len());
            rest = &item[end..];
        } else {
            rest = item;
        }
    }
    kept.push_str(rest);
    kept
}

/// Ob eine Datei nur Tests dient. Gefragt wird der Pfad im Arbeitsbereich;
/// wo er ausgecheckt ist (`~/latest/`), zählt nicht.
fn for_tests(root: &Path, file: &Path) -> bool {
    file.strip_prefix(root)
        .unwrap_or(file)
        .components()
        .any(|part| {
            let part = part.as_os_str().to_string_lossy();
            part.contains("test") || part == "fake" || part == "examples" || part == "benches"
        })
}

/// Woran ein Satz deutsch liest: ein Wort aus [`german_in`] oder zwei
/// verschiedene, die nur die deutsche Oberfläche benutzt. Eines allein wäre
/// zu streng, denn ein englischer Satz darf ein Wort benutzen, das in
/// `app_en.arb` nur zufällig fehlt.
fn german_sentence(text: &str, german: &BTreeSet<String>) -> Option<String> {
    german_in(text).or_else(|| {
        let known: BTreeSet<String> = words(text).filter(|word| german.contains(word)).collect();
        (known.len() >= 2).then(|| known.into_iter().collect::<Vec<_>>().join(", "))
    })
}

/// GitHub #271: Kein Satz des Dienstes oder der Kommandozeile ist deutsch.
/// Die Gründe der Suche nach Funden waren es, unter englischen Titeln.
///
/// Mutationsbeweis: ein Grund in `findings/src/decode.rs` wieder auf Deutsch
/// lässt diesen Test fallen.
#[test]
fn no_sentence_of_the_service_is_german() {
    // Auslöser und Hilfe des Registers und die Beschreibung der Präfixtaste
    // sind Text für `docs/DIAGNOSTICS.md` und `docs/CONFIG.md`.
    const FOR_DOCS: &[&str] = &["diagnostics/codes.rs", "config/src/prefix.rs"];
    let german = german_only();
    let mut found = Vec::new();
    let mut sentences = 0;
    for file in sources() {
        if for_tests(&workspace(), &file) || FOR_DOCS.iter().any(|name| file.ends_with(name)) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        for (before, literal) in literals(&without_test_modules(&text)) {
            if !literal.contains(' ') || german_on_purpose(before) {
                continue;
            }
            sentences += 1;
            if let Some(word) = german_sentence(literal, &german) {
                found.push(format!("{}: {literal} ({word})", file.display()));
            }
        }
    }
    assert!(sentences > 2000, "{sentences} sentences: the search broke");
    assert!(
        found.is_empty(),
        "German sentences (an English word goes into ENGLISH_TOO): {found:#?}"
    );
}

#[test]
fn a_german_sentence_without_a_listed_word_is_found() {
    let german = german_only();
    let found = |text| german_sentence(text, &german);
    assert!(found("Mount in diesem Ordner verboten").is_some());
    assert_eq!(found("the standard output of the man page is closed"), None);
}

#[test]
fn the_place_of_the_checkout_does_not_matter() {
    let root = Path::new("/home/user/latest/daemon");
    assert!(!for_tests(root, &root.join("crates/ipc/src/lib.rs")));
    assert!(for_tests(root, &root.join("crates/ipc/tests/a.rs")));
    assert!(for_tests(root, &root.join("crates/ipc/src/fake/a.rs")));
}

#[test]
fn the_literals_of_a_source_are_found() {
    let source = "// \"a comment\"\nlet a = '\"'; let b = '\\''; f(\"one \\\" two\", r#\"raw \"x\" \"#, \"three\");";
    let found: Vec<&str> = literals(source).into_iter().map(|(_, text)| text).collect();
    assert_eq!(found, ["one \\\" two", "three"]);
}

#[test]
fn only_a_test_module_is_left_out() {
    let source = "#[cfg(test)]\nmod tests;\n#[cfg(test)]\nuse a;\nfn one() {}\n#[cfg(test)]\n#[allow(x)]\nmod t {\n    fn two() {\n    }\n}\nfn three() {}\n";
    let kept = without_test_modules(source);
    assert!(kept.contains("one") && kept.contains("three"), "{kept}");
    assert!(!kept.contains("two"), "{kept}");
}

#[test]
fn only_the_german_half_may_be_german() {
    for before in ["x { de: ", "const A_DE: &str = ", "expect(reason = "] {
        assert!(german_on_purpose(before), "{before}");
    }
    for before in ["x { code: ", "mode: ", "st_mode: ", "no_reason = "] {
        assert!(!german_on_purpose(before), "{before}");
    }
}
