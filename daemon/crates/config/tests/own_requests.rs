//! Keine Anfrage geht von sich aus hinaus (GitHub #204).
//!
//! `docs/SECURITY.md` und seine deutsche Fassung führen eine Tabelle der
//! Anfragen, die Humanitl stellt, ohne dass ein Mensch in diesem Augenblick
//! darum bittet, je mit ihrem Schalter. Dieser Test hält Tabelle und Vorgaben
//! zusammen: Jede Zeile nennt einen Schalter aus [`INVENTORY`], jeder Eintrag
//! dort hat seine Zeile in beiden Fassungen, und jeder Schalter ist in der
//! Vorgabe aus. Dass ein ausdrückliches `update.check = true` bleibt, prüft
//! derselbe Test über die globale `config.toml`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use humanitl_config::{Config, Origin, Sources, load};

/// Die Frage, ob ein Schalter in einer Konfiguration aus ist.
type IsOff = fn(&Config) -> bool;

/// Die Schalter der Tabelle und je die Frage, ob er in `config` aus ist.
const INVENTORY: &[(&str, IsOff)] = &[
    // Die Update-Prüfung bei GitHub.
    ("update.check", |config| !config.update.check),
    // Die Versionsprüfung isoliert installierter Agenten und, mit
    // `install`, ihr Update (GitHub #203); die Überschreibung je Agent ist
    // in der Vorgabe ungesetzt.
    ("agents.auto_update", |config| {
        config.agents.auto_update == humanitl_config::AutoUpdate::Off
            && humanitl_config::agents::KNOWN_AGENTS.iter().all(|agent| {
                config.agents.auto_update_of(agent) == humanitl_config::AutoUpdate::Off
            })
    }),
    // Der Kontakt zum gespeicherten Modellserver, wenn die Einrichtung
    // öffnet: nur mit diesem Schalter, sonst erst auf einen Klick (GitHub
    // #206).
    ("llm.check_on_setup", |config| !config.llm.check_on_setup),
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Die Schalter der Tabelle unter `heading`: je Zeile der erste Wert in
/// Backticks in der Spalte `switch_column`.
fn table_switches(doc: &str, heading: &str, switch_column: &str) -> Vec<String> {
    let text = std::fs::read_to_string(repo_root().join(doc)).unwrap();
    let start = text
        .lines()
        .position(|line| line == heading)
        .unwrap_or_else(|| panic!("{doc} has no heading {heading:?}"));
    let mut rows = text
        .lines()
        .skip(start + 1)
        .skip_while(|line| !line.starts_with('|'))
        .take_while(|line| line.starts_with('|'));
    let header: Vec<&str> = rows
        .next()
        .unwrap_or_else(|| panic!("{doc}: no table under {heading:?}"))
        .split('|')
        .map(str::trim)
        .collect();
    let column = header
        .iter()
        .position(|cell| *cell == switch_column)
        .unwrap_or_else(|| panic!("{doc}: no column {switch_column:?} in {header:?}"));
    rows.skip(1)
        .map(|row| {
            let cells: Vec<&str> = row.split('|').map(str::trim).collect();
            let cell = cells
                .get(column)
                .unwrap_or_else(|| panic!("{doc}: short row {row:?}"));
            cell.split('`')
                .nth(1)
                .unwrap_or_else(|| panic!("{doc}: the switch cell {cell:?} names no key"))
                .to_owned()
        })
        .collect()
}

fn inventory_keys() -> BTreeSet<String> {
    INVENTORY.iter().map(|(key, _)| (*key).to_owned()).collect()
}

#[test]
fn the_security_table_names_every_request_of_its_own_in_both_languages() {
    for (doc, heading, column) in [
        (
            "docs/SECURITY.md",
            "### Requests Humanitl makes on its own",
            "Switch",
        ),
        (
            "docs/translations/de/SECURITY.md",
            "### Anfragen, die Humanitl von sich aus stellt",
            "Schalter",
        ),
    ] {
        let switches = table_switches(doc, heading, column);
        let named: BTreeSet<String> = switches.iter().cloned().collect();
        assert_eq!(
            named.len(),
            switches.len(),
            "{doc}: a switch stands twice: {switches:?}"
        );
        assert_eq!(
            named,
            inventory_keys(),
            "{doc}: the table and INVENTORY must name the same switches"
        );
    }
}

#[test]
fn every_switch_of_the_inventory_is_off_by_default() {
    let resolved = load(&Sources::empty()).unwrap();
    for (key, off) in INVENTORY {
        assert!(
            off(&Config::default()),
            "{key} is on in Config::default(); a request of its own must be opt-in (GitHub #204)"
        );
        assert!(off(&resolved.config), "{key} is on after loading nothing");
        assert_eq!(
            resolved.origin(key),
            Some(&Origin::Default),
            "{key} must come from the default when nothing is set"
        );
    }
}

#[test]
fn update_check_is_off_by_default() {
    assert!(!Config::default().update.check);
    assert!(!humanitl_config::model::UpdateConfig::default().check);
}

#[test]
fn an_explicit_update_check_in_config_toml_keeps_checking() {
    let resolved = load(&Sources {
        global_toml: Some(fixture("update-check-on.toml")),
        ..Sources::empty()
    })
    .unwrap();
    assert!(
        resolved.config.update.check,
        "an explicit `check = true` must survive the new default"
    );
    assert_eq!(resolved.origin("update.check"), Some(&Origin::Global));
}

/// GitHub #203, review: a company lock on `agents.auto_update` also fixes
/// every `agents.<id>.auto_update`; the override of one agent neither lifts
/// a locked `off` nor may it be written. Mutation proof: without the
/// expansion in the policy layer, Claude Code would install on its own.
#[test]
fn a_lock_on_auto_update_also_fixes_the_override_of_each_agent() {
    use humanitl_config::policy::refuse_locked_write;
    use humanitl_config::{AutoUpdate, PolicyLocks};
    let dir = tempfile::tempdir().unwrap();
    let global = dir.path().join("config.toml");
    std::fs::write(
        &global,
        "[agents]\nauto_update = \"install\"\n\n[agents.claude]\nauto_update = \"install\"\n",
    )
    .unwrap();
    let locks = PolicyLocks::none().with("agents.auto_update", "off", "/etc/humanitl/policy.toml");
    let resolved = load(
        &Sources {
            global_toml: Some(global),
            ..Sources::empty()
        }
        .with_policy(locks.clone()),
    )
    .unwrap();
    assert_eq!(resolved.config.agents.auto_update, AutoUpdate::Off);
    for agent in humanitl_config::agents::KNOWN_AGENTS {
        assert_eq!(
            resolved.config.agents.auto_update_of(agent),
            AutoUpdate::Off,
            "{agent}"
        );
    }
    assert_eq!(
        resolved
            .origin("agents.claude.auto_update")
            .map(Origin::kind),
        Some("policy")
    );
    assert!(refuse_locked_write("agents.claude.auto_update", &locks).is_err());
    assert!(refuse_locked_write("agents.auto_update", &locks).is_err());
    assert!(refuse_locked_write("agents.claude.install", &locks).is_ok());
}
