//! GitHub #265: Kein `.title("…")` im Arbeitsbereich bringt einen deutschen
//! Titel zurück. Die Liste und die Näherung spiegeln den Test
//! `every_title_is_english_like_its_why` in `diagnostics/codes.rs`; der Test
//! liest Dateien und steht darum hier und nicht im Kern-Crate (`check-deps`).

const GERMAN: &[&str] = &[
    "nicht",
    "kein",
    "keine",
    "ist",
    "der",
    "die",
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

/// Das Wort, an dem ein Titel deutsch liest, oder `None`. Eine Näherung:
/// Umlaute, ß und die Wörter aus `GERMAN`.
fn german_in(title: &str) -> Option<String> {
    if let Some(letter) = title.chars().find(|c| "äöüßÄÖÜ".contains(*c)) {
        return Some(letter.to_string());
    }
    title
        .split(|c: char| !c.is_alphanumeric())
        .find(|word| GERMAN.contains(&word.to_lowercase().as_str()))
        .map(ToOwned::to_owned)
}

/// Dasselbe für Titel, die ein Befund mit `.title("…")` überschreibt
/// (GitHub #265): Jede Datei des Arbeitsbereichs wird nach solchen
/// Zeichenketten durchsucht, damit kein deutscher Titel über diesen Weg
/// zurückkommt.
///
/// Mutationsbeweis: der alte Titel „gRPC-Server abgebrochen" als
/// Überschreibung in `humanitld/src/systemd.rs` lässt diesen Test fallen.
#[test]
fn no_override_brings_a_german_title_back() {
    fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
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
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for top in ["bin", "crates"] {
        walk(&workspace.join(top), &mut files);
    }
    assert!(
        files.len() > 100,
        "the workspace was not found: {workspace:?}"
    );
    let mut found = Vec::new();
    let mut overrides = 0;
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        for (at, _) in text.match_indices(".title(\"") {
            let rest = &text[at + ".title(\"".len()..];
            let title = rest.split('"').next().unwrap_or_default();
            overrides += 1;
            if let Some(word) = german_in(title) {
                found.push(format!("{}: {title} ({word})", file.display()));
            }
        }
    }
    assert!(overrides > 0, "no override found, the search is broken");
    assert!(found.is_empty(), "German titles: {found:#?}");
}
