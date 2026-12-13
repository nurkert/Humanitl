//! `humanitl sandbox backends` (HUM-432).
//!
//! Ein gRPC-Aufruf und sonst nichts (ADR-018): Welche Backends es gibt,
//! welche Stufe sie bieten, ob ein Start damit ginge und was fehlt, sagt der
//! Daemon (`SandboxBackends`). Die Kommandozeile prüft nichts selbst; sie
//! zeigt die Liste nach Isolationsstufen gruppiert (GitHub #156): je Stufe
//! ihr Name und ihr Satz aus dem Glossar, darunter ihre Backends als Tabelle
//! und deren Befunde, alles auf stdout und damit auch mit `-q`. Mit `--json`
//! steht die Liste als ein Wert da, mit den Stufen und ihren Sätzen dazu.

use humanitl_config::MinIsolation;
use humanitl_config::isolation_levels::{ISOLATION_LEVEL_WORDS, LevelWords};
use humanitl_ipc::v1;
use serde_json::{Value, json};

use crate::cmd::rules::{wire_block, wire_json};
use crate::cmd::{Context, EXIT_OK, Failure, status_diagnostic};
use crate::render::table;

/// Die Spalten der Tabelle einer Stufe.
const HEADERS: [&str; 3] = ["BACKEND", "AVAILABLE", "SELECTED"];

/// Die Zeile einer Stufe ohne ein Backend auf dieser Art System.
const NO_BACKEND: &str = "no backend of this level on this kind of system";

/// Die Überschrift der Gruppe für Backends mit einer Stufe, die dieser Build
/// nicht kennt.
const UNKNOWN_LEVEL: &str = "Unknown isolation level";

/// Führt `humanitl sandbox backends` aus.
///
/// # Errors
///
/// `DAEMON_001`, wenn kein Daemon antwortet; der Befund des Daemons, wenn er
/// die Liste nicht bilden kann.
pub async fn run(ctx: &Context) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    // Ohne Plan: die Liste der Konfiguration ohne Wunsch, wie vor Minor 38
    // (HUM-440).
    let list = client
        .sandbox_backends(v1::SandboxBackendsRequest::default())
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "SandboxBackends")))?
        .into_inner();
    if ctx.render.is_json() {
        ctx.render.value(&list_json(&list));
        return Ok(EXIT_OK);
    }
    // Warum ein Backend fehlt und was hilft, gehört zum Ergebnis und steht
    // deshalb auf stdout, auch mit `-q`; nur die Untergrenze ist ein Hinweis.
    ctx.render.line(grouped(&list).trim_end());
    ctx.render.note(&format!(
        "sandbox.min_isolation: {}",
        level_name(list.min_isolation)
    ));
    Ok(EXIT_OK)
}

/// Die Stufe eines Backends als Wert von `sandbox.min_isolation`, oder
/// `None` für eine, die dieser Build nicht kennt.
fn level_of(level: i32) -> Option<MinIsolation> {
    MinIsolation::parse(level_name(level))
}

/// Die Liste nach Stufen gruppiert, von schwach nach stark: je Stufe Name
/// und Satz, darunter die Tabelle ihrer Backends und deren Befunde, oder die
/// Zeile, dass es hier keines gibt. Backends mit einer unbekannten Stufe
/// stehen am Ende in einer eigenen Gruppe, nie verworfen.
fn grouped(list: &v1::SandboxBackendList) -> String {
    let mut out = String::new();
    for words in ISOLATION_LEVEL_WORDS {
        let members: Vec<&v1::SandboxBackend> = list
            .backends
            .iter()
            .filter(|backend| level_of(backend.isolation_level) == Some(words.level))
            .collect();
        group(&mut out, words.name, Some(words.sentence), &members);
    }
    let unknown: Vec<&v1::SandboxBackend> = list
        .backends
        .iter()
        .filter(|backend| level_of(backend.isolation_level).is_none())
        .collect();
    if !unknown.is_empty() {
        group(&mut out, UNKNOWN_LEVEL, None, &unknown);
    }
    out
}

/// Eine Zeile mit zwei Zellen Einzug.
fn indented(out: &mut String, line: &str) {
    out.push_str("  ");
    out.push_str(line);
    out.push('\n');
}

/// Eine Gruppe: Überschrift, Satz, eingerückt die Tabelle und die Befunde.
fn group(out: &mut String, name: &str, sentence: Option<&str>, members: &[&v1::SandboxBackend]) {
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(name);
    out.push('\n');
    if let Some(sentence) = sentence {
        indented(out, sentence);
    }
    if members.is_empty() {
        indented(out, NO_BACKEND);
        return;
    }
    for line in table(&HEADERS, &rows(members)).trim_end().lines() {
        indented(out, line.trim_end());
    }
    for (backend, diagnostics) in findings(members) {
        for diagnostic in diagnostics {
            for line in format!("{backend}: {}", wire_block(diagnostic).trim_end()).lines() {
                indented(out, line);
            }
        }
    }
}

/// Eine Zeile je Backend, darunter eingerückt seine Laufzeiten; eine
/// Laufzeit einer anderen Stufe als ihr Backend nennt ihre Stufe.
fn rows(backends: &[&v1::SandboxBackend]) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for backend in backends {
        rows.push(row(&backend.name, backend.available, backend.selected));
        for runtime in &backend.runtimes {
            let name = if runtime.isolation_level == backend.isolation_level {
                format!("  {}", runtime.name)
            } else {
                format!(
                    "  {} ({})",
                    runtime.name,
                    level_name(runtime.isolation_level)
                )
            };
            rows.push(row(&name, runtime.available, runtime.selected));
        }
    }
    rows
}

fn row(name: &str, available: bool, selected: bool) -> Vec<String> {
    vec![
        name.to_owned(),
        if available { "yes" } else { "no" }.to_owned(),
        if selected { "*" } else { "" }.to_owned(),
    ]
}

/// Die Befunde unter der Tabelle: die eines Backends unter seinem Namen,
/// die einer Laufzeit, die nicht gewählt ist, unter `backend/laufzeit`. Die
/// Befunde der gewählten Laufzeit sind die des Backends und stehen nur einmal
/// da.
fn findings<'a>(backends: &[&'a v1::SandboxBackend]) -> Vec<(String, &'a [v1::Diagnostic])> {
    let mut out = Vec::new();
    for backend in backends.iter().copied() {
        out.push((backend.name.clone(), backend.diagnostics.as_slice()));
        for runtime in backend.runtimes.iter().filter(|runtime| !runtime.selected) {
            out.push((
                format!("{}/{}", backend.name, runtime.name),
                runtime.diagnostics.as_slice(),
            ));
        }
    }
    out
}

/// Der Name einer Stufe, wie ihn `sandbox.min_isolation` schreibt.
fn level_name(level: i32) -> &'static str {
    match v1::IsolationLevel::try_from(level) {
        Ok(v1::IsolationLevel::Policy) => "policy",
        Ok(v1::IsolationLevel::Namespaces) => "namespaces",
        Ok(v1::IsolationLevel::Kernel) => "kernel",
        Ok(v1::IsolationLevel::Unspecified) | Err(_) => "unknown",
    }
}

/// Die Liste als ein JSON-Wert.
fn list_json(list: &v1::SandboxBackendList) -> Value {
    json!({
        "min_isolation": level_name(list.min_isolation),
        // Die Stufen mit Name und Satz (GitHub #156), von schwach nach stark.
        "levels": ISOLATION_LEVEL_WORDS.iter().map(level_json).collect::<Vec<_>>(),
        "backends": list.backends.iter().map(|backend| json!({
            "name": backend.name,
            "isolation_level": level_name(backend.isolation_level),
            "available": backend.available,
            "selected": backend.selected,
            "diagnostics": backend.diagnostics.iter().map(wire_json).collect::<Vec<_>>(),
            "runtimes": backend.runtimes.iter().map(|runtime| json!({
                "name": runtime.name,
                "isolation_level": level_name(runtime.isolation_level),
                "available": runtime.available,
                "selected": runtime.selected,
                "diagnostics": runtime.diagnostics.iter().map(wire_json).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// Eine Stufe als JSON-Wert.
fn level_json(words: &LevelWords) -> Value {
    json!({
        "level": words.level.as_str(),
        "name": words.name,
        "level_sentence": words.sentence,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_ipc::v1;

    use humanitl_config::isolation_levels::ISOLATION_LEVEL_WORDS;

    use super::{findings, grouped, level_name, list_json, rows};

    fn diagnostic(code: &str) -> v1::Diagnostic {
        v1::Diagnostic {
            code: code.to_owned(),
            severity: v1::Severity::Blocking as i32,
            why: "because".to_owned(),
            ..v1::Diagnostic::default()
        }
    }

    fn list() -> v1::SandboxBackendList {
        v1::SandboxBackendList {
            min_isolation: v1::IsolationLevel::Policy as i32,
            auto_backend: "native".to_owned(),
            backends: vec![
                v1::SandboxBackend {
                    name: "native".to_owned(),
                    isolation_level: v1::IsolationLevel::Namespaces as i32,
                    available: true,
                    selected: true,
                    ..v1::SandboxBackend::default()
                },
                v1::SandboxBackend {
                    name: "podman".to_owned(),
                    isolation_level: v1::IsolationLevel::Namespaces as i32,
                    diagnostics: vec![diagnostic("SANDBOX_048")],
                    runtimes: vec![
                        v1::SandboxRuntime {
                            name: "crun".to_owned(),
                            isolation_level: v1::IsolationLevel::Namespaces as i32,
                            selected: true,
                            diagnostics: vec![diagnostic("SANDBOX_048")],
                            ..v1::SandboxRuntime::default()
                        },
                        v1::SandboxRuntime {
                            name: "other".to_owned(),
                            isolation_level: v1::IsolationLevel::Kernel as i32,
                            diagnostics: vec![diagnostic("SANDBOX_048")],
                            ..v1::SandboxRuntime::default()
                        },
                    ],
                    ..v1::SandboxBackend::default()
                },
            ],
        }
    }

    #[test]
    fn the_table_shows_each_backend_with_its_runtimes_below() {
        let list = list();
        let all: Vec<&v1::SandboxBackend> = list.backends.iter().collect();
        let rows = rows(&all);
        assert_eq!(
            rows,
            [
                ["native", "yes", "*"],
                ["podman", "no", ""],
                ["  crun", "no", "*"],
                ["  other (kernel)", "no", ""],
            ]
        );
    }

    /// GitHub #156: three groups from weak to strong, each headed by the
    /// name and sentence of its level; a level without a backend says so.
    #[test]
    fn the_list_is_grouped_by_level_with_its_sentence() {
        let text = grouped(&list());
        let mut at = 0;
        for words in ISOLATION_LEVEL_WORDS {
            let name = text[at..]
                .find(&format!("{}\n  {}\n", words.name, words.sentence))
                .unwrap_or_else(|| panic!("{} missing after {at}:\n{text}", words.name));
            at += name + words.name.len();
        }
        let policy = text.split("Namespaces (shared kernel)").next().unwrap();
        assert!(policy.contains(super::NO_BACKEND), "{text}");
        let namespaces = text
            .split("Namespaces (shared kernel)")
            .nth(1)
            .and_then(|rest| rest.split("\nOwn kernel\n").next())
            .unwrap();
        assert!(namespaces.contains("  native "), "{text}");
        assert!(
            namespaces.contains(&format!(
                "  {}: blocking[SANDBOX_048]",
                list().backends[1].name
            )),
            "{text}"
        );
    }

    /// Die Befunde der gewählten Laufzeit sind die des Backends und stehen
    /// nur einmal unter der Tabelle.
    #[test]
    fn the_findings_of_the_chosen_runtime_are_not_repeated() {
        let list = list();
        let all: Vec<&v1::SandboxBackend> = list.backends.iter().collect();
        let names: Vec<String> = findings(&all)
            .into_iter()
            .filter(|(_, diagnostics)| !diagnostics.is_empty())
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, ["podman", "podman/other"]);
    }

    #[test]
    fn the_json_carries_levels_by_name_and_every_diagnostic() {
        let value = list_json(&list());
        assert_eq!(value["min_isolation"], "policy");
        assert_eq!(value["backends"][0]["name"], "native");
        assert_eq!(value["backends"][0]["available"], true);
        assert_eq!(
            value["backends"][1]["diagnostics"][0]["code"],
            "SANDBOX_048"
        );
        assert_eq!(
            value["backends"][1]["runtimes"][1]["isolation_level"],
            "kernel"
        );
        assert_eq!(level_name(0), "unknown");
        // GitHub #156: the levels with their sentences, every other key kept.
        assert_eq!(value["levels"][2]["level"], "kernel");
        assert_eq!(
            value["levels"][1]["level_sentence"],
            ISOLATION_LEVEL_WORDS[1].sentence
        );
    }
}
