//! Die Präzedenz der sechs Ebenen, und was dabei schiefgehen kann.
//!
//! Reihenfolge (`backlog/CONVENTIONS.md` 4.4): Vorgabe < globale `config.toml` <
//! globales Profil < Projekt-Profil < Umgebung < Kommandozeile. Jeder Schritt
//! dieser Leiter hat hier einen Test, und zwar einen, der die Ebene darunter
//! wirklich besetzt: Ein Test, der nur die oberste Ebene setzt, würde auch dann
//! grün bleiben, wenn die Reihenfolge falsch herum wäre.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use humanitl_config::model::{AskMode, Language, Theme};
use humanitl_config::{Config, Env, Origin, ProfileSource, Resolved, Sources, load};
use humanitl_core::{FixAction, Severity};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn all_files() -> Sources {
    Sources {
        global_toml: Some(fixture("global.toml")),
        profiles: vec![ProfileSource::File(fixture("profile-global.toml"))],
        profile_project: Some(fixture("profile-project.toml")),
        ..Sources::empty()
    }
}

fn expect_ok(sources: &Sources) -> Resolved {
    match load(sources) {
        Ok(resolved) => resolved,
        Err(diagnostic) => panic!("load failed: {diagnostic}"),
    }
}

fn expect_err(sources: &Sources) -> humanitl_core::Diagnostic {
    match load(sources) {
        Ok(_) => panic!("load was expected to fail"),
        Err(diagnostic) => diagnostic,
    }
}

#[test]
fn defaults_when_nothing_set() {
    let resolved = expect_ok(&Sources::empty());

    assert_eq!(resolved.config, humanitl_config::Config::default());
    assert_eq!(resolved.config.hold.timeout_secs, 300);
    assert_eq!(resolved.config.limits.hold_body_cap_bytes, 32 * 1024 * 1024);
    assert_eq!(resolved.config.limits.preview_cap_bytes, 8 * 1024 * 1024);
    assert_eq!(resolved.config.limits.event_buffer, 1024);
    assert_eq!(resolved.config.limits.hold_max_bytes, 256 * 1024 * 1024);
    assert_eq!(resolved.config.limits.hold_max_flows, 200);
    assert_eq!(resolved.config.limits.max_decompress_ratio, 100);
    assert_eq!(resolved.config.limits.connect_timeout_secs, 10);
    assert_eq!(resolved.config.recorder.inline_max_bytes, 256 * 1024);
    assert_eq!(
        resolved.config.pseudonyms.max_response_bytes,
        8 * 1024 * 1024
    );
    assert_eq!(resolved.config.hold.ask_mode, AskMode::Ui);
    assert_eq!(resolved.config.ui.language, Language::En);

    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
    assert!(!resolved.origins.is_empty());
    for (path, origin) in &resolved.origins {
        assert_eq!(*origin, Origin::Default, "{path} is not a default");
    }
    assert!(resolved.changed().is_empty());
}

#[test]
fn every_leaf_of_the_schema_has_an_origin() {
    let resolved = expect_ok(&Sources::empty());
    for path in humanitl_config::schema::leaf_paths() {
        assert!(
            resolved.origin(path).is_some(),
            "{path} has no origin, so the settings screen cannot say where it comes from"
        );
    }
}

#[test]
fn global_overrides_default() {
    let sources = Sources {
        global_toml: Some(fixture("global.toml")),
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);

    assert_eq!(resolved.config.hold.timeout_secs, 60);
    assert_eq!(resolved.config.ui.theme, Theme::Light);
    assert_eq!(resolved.config.limits.hold_max_flows, 50);
    assert_eq!(resolved.origin("hold.timeout_secs"), Some(&Origin::Global));
    assert_eq!(resolved.origin("ui.language"), Some(&Origin::Default));
}

#[test]
fn profile_global_overrides_global() {
    let sources = Sources {
        global_toml: Some(fixture("global.toml")),
        profiles: vec![ProfileSource::File(fixture("profile-global.toml"))],
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);

    assert_eq!(resolved.config.hold.timeout_secs, 120);
    assert_eq!(
        resolved.origin("hold.timeout_secs"),
        Some(&Origin::ProfileGlobal("profile-global".to_owned()))
    );
    // Was das Profil nicht anfasst, bleibt bei der globalen Datei.
    assert_eq!(resolved.config.ui.theme, Theme::Light);
    assert_eq!(resolved.origin("ui.theme"), Some(&Origin::Global));
}

#[test]
fn profile_project_overrides_profile_global() {
    let resolved = expect_ok(&all_files());

    assert_eq!(resolved.config.hold.timeout_secs, 180);
    assert_eq!(
        resolved.origin("hold.timeout_secs"),
        Some(&Origin::ProfileProject(fixture("profile-project.toml")))
    );
    assert_eq!(
        resolved.config.findings.user_terms,
        vec!["projekt-nordlicht".to_owned()]
    );
    // Aus dem globalen Profil, das darunter liegt.
    assert_eq!(resolved.config.ui.language, Language::De);
    assert_eq!(
        resolved.origin("ui.language"),
        Some(&Origin::ProfileGlobal("profile-global".to_owned()))
    );
}

#[test]
fn only_the_config_block_of_a_profile_counts() {
    let resolved = expect_ok(&all_files());
    // profile-global.toml hat einen [rules]-Block; HUM-066 liest ihn, hier ist
    // er kein unbekannter Schlüssel und landet in keinem Feld.
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
}

#[test]
fn env_overrides_files() {
    let sources = all_files().with_env(Env::from_pairs([("HUMANITL_HOLD__TIMEOUT_SECS", "42")]));
    let resolved = expect_ok(&sources);

    assert_eq!(resolved.config.hold.timeout_secs, 42);
    assert_eq!(
        resolved.origin("hold.timeout_secs"),
        Some(&Origin::Env("HUMANITL_HOLD__TIMEOUT_SECS".to_owned()))
    );
}

#[test]
fn cli_overrides_env() {
    let sources = all_files()
        .with_env(Env::from_pairs([("HUMANITL_HOLD__TIMEOUT_SECS", "42")]))
        .with_cli([("hold.timeout_secs", "7")]);
    let resolved = expect_ok(&sources);

    assert_eq!(resolved.config.hold.timeout_secs, 7);
    assert_eq!(resolved.origin("hold.timeout_secs"), Some(&Origin::Cli));
}

/// Umgebung und Kommandozeile sind Hinweise (ADR-0025 Punkt 1, GitHub
/// #144): Die Auflösung merkt sich die Herkunft, die der Wert ohne sie
/// hätte; die Kommandozeile über der Umgebung ändert sie nicht.
#[test]
fn env_and_cli_keep_the_origin_beneath() {
    let files = expect_ok(&all_files());
    let below = files.origin("hold.timeout_secs").cloned();
    assert!(below.is_some());
    assert_eq!(files.beneath("hold.timeout_secs"), None);

    let env =
        expect_ok(&all_files().with_env(Env::from_pairs([("HUMANITL_HOLD__TIMEOUT_SECS", "42")])));
    assert_eq!(env.beneath("hold.timeout_secs"), below.as_ref());

    let both = expect_ok(
        &all_files()
            .with_env(Env::from_pairs([("HUMANITL_HOLD__TIMEOUT_SECS", "42")]))
            .with_cli([("hold.timeout_secs", "7")]),
    );
    assert_eq!(both.beneath("hold.timeout_secs"), below.as_ref());
    assert_eq!(
        expect_ok(&Sources::empty().with_cli([("hold.timeout_secs", "7")]))
            .beneath("hold.timeout_secs"),
        Some(&Origin::Default)
    );
}

#[test]
fn the_whole_ladder_in_one_go() {
    let sources = all_files()
        .with_env(Env::from_pairs([
            ("HUMANITL_UI__NOTIFICATIONS", "false"),
            ("HUMANITL_HOLD__TIMEOUT_SECS", "42"),
        ]))
        .with_cli([("limits.event_buffer", "16")]);
    let resolved = expect_ok(&sources);

    let ladder = [
        ("recorder.retention_days", Origin::Default),
        ("ui.theme", Origin::Global),
        (
            "ui.language",
            Origin::ProfileGlobal("profile-global".to_owned()),
        ),
        (
            "findings.user_terms",
            Origin::ProfileProject(fixture("profile-project.toml")),
        ),
        (
            "ui.notifications",
            Origin::Env("HUMANITL_UI__NOTIFICATIONS".to_owned()),
        ),
        ("limits.event_buffer", Origin::Cli),
    ];
    for (path, origin) in ladder {
        assert_eq!(resolved.origin(path), Some(&origin), "{path}");
    }
    assert_eq!(resolved.changed().len(), 7);
}

/// Eine Zeile der Tabelle in `a_higher_layer_overrides_every_group`: ein Blatt
/// je Gruppe, ein Wert in der globalen `config.toml` (Ebene 2) und ein anderer
/// in der Umgebung (Ebene 5).
struct GroupOverride {
    group: &'static str,
    path: &'static str,
    /// Der Wert der unteren Ebene, als TOML-Literal.
    lower: &'static str,
    /// Der Wert der oberen Ebene, als Text der Umgebungsvariablen.
    higher: &'static str,
    /// Liest das Feld aus der typisierten Konfiguration, damit der Vergleich
    /// hinter der Deserialisierung stattfindet und nicht auf dem TOML-Wert.
    read: fn(&Config) -> String,
    /// Was `read` nach der unteren beziehungsweise der oberen Ebene liefert.
    /// Keiner der beiden ist der Vorgabewert, sonst bewiese ein Treffer nichts.
    after_lower: &'static str,
    after_higher: &'static str,
}

/// Jede Gruppe des Schemas mit Namen. Der Test
/// `the_override_table_names_every_group_of_the_schema` haelt die Liste
/// vollstaendig, wenn eine Gruppe dazukommt.
const GROUP_OVERRIDES: &[GroupOverride] = &[
    GroupOverride {
        group: "llm",
        path: "llm.endpoint",
        lower: "\"http://a.lan:8080/v1\"",
        higher: "http://b.lan:9090/v1",
        read: |config| {
            config
                .llm
                .endpoint
                .as_ref()
                .map_or_else(String::new, ToString::to_string)
        },
        after_lower: "http://a.lan:8080/v1",
        after_higher: "http://b.lan:9090/v1",
    },
    GroupOverride {
        group: "hold",
        path: "hold.timeout_secs",
        lower: "60",
        higher: "42",
        read: |config| config.hold.timeout_secs.to_string(),
        after_lower: "60",
        after_higher: "42",
    },
    GroupOverride {
        group: "limits",
        path: "limits.hold_max_flows",
        lower: "50",
        higher: "75",
        read: |config| config.limits.hold_max_flows.to_string(),
        after_lower: "50",
        after_higher: "75",
    },
    GroupOverride {
        group: "resolver",
        path: "resolver.cache_ttl_secs",
        lower: "10",
        higher: "20",
        read: |config| config.resolver.cache_ttl_secs.to_string(),
        after_lower: "10",
        after_higher: "20",
    },
    GroupOverride {
        group: "tls",
        path: "tls.trust_system_store",
        lower: "false",
        higher: "true",
        read: |config| config.tls.trust_system_store.to_string(),
        after_lower: "false",
        after_higher: "true",
    },
    GroupOverride {
        group: "egress",
        path: "egress.proxy_resolve",
        lower: "\"humanitl\"",
        higher: "proxy",
        read: |config| config.egress.proxy_resolve.as_str().to_owned(),
        after_lower: "humanitl",
        after_higher: "proxy",
    },
    GroupOverride {
        group: "agents",
        path: "agents.source",
        lower: "\"depot\"",
        higher: "host",
        read: |config| config.agents.source.as_str().to_owned(),
        after_lower: "depot",
        after_higher: "host",
    },
    GroupOverride {
        group: "update",
        path: "update.check",
        lower: "false",
        higher: "true",
        read: |config| config.update.check.to_string(),
        after_lower: "false",
        after_higher: "true",
    },
    GroupOverride {
        group: "findings",
        path: "findings.email_allow_domains",
        lower: "[\"a.example\"]",
        higher: "[\"b.example\"]",
        read: |config| config.findings.email_allow_domains.join(","),
        after_lower: "a.example",
        after_higher: "b.example",
    },
    GroupOverride {
        group: "pseudonyms",
        path: "pseudonyms.max_response_bytes",
        lower: "1024",
        higher: "4096",
        read: |config| config.pseudonyms.max_response_bytes.to_string(),
        after_lower: "1024",
        after_higher: "4096",
    },
    GroupOverride {
        group: "sandbox",
        path: "sandbox.profile",
        lower: "\"strict\"",
        higher: "loose",
        read: |config| config.sandbox.profile.clone(),
        after_lower: "strict",
        after_higher: "loose",
    },
    GroupOverride {
        group: "agent",
        path: "agent.adapter",
        lower: "\"claude\"",
        higher: "codex",
        read: |config| config.agent.adapter.clone(),
        after_lower: "claude",
        after_higher: "codex",
    },
    GroupOverride {
        group: "recorder",
        path: "recorder.retention_days",
        lower: "7",
        higher: "14",
        read: |config| config.recorder.retention_days.to_string(),
        after_lower: "7",
        after_higher: "14",
    },
    GroupOverride {
        group: "audit",
        path: "audit.anchor_every",
        lower: "50",
        higher: "25",
        read: |config| config.audit.anchor_every.to_string(),
        after_lower: "50",
        after_higher: "25",
    },
    GroupOverride {
        group: "ui",
        path: "ui.theme",
        lower: "\"light\"",
        higher: "system",
        read: |config| format!("{:?}", config.ui.theme),
        after_lower: "Light",
        after_higher: "System",
    },
    GroupOverride {
        // HUM-279, GitHub #10: Der Anschluss an ein Terminal liest die Präfixtaste
        // aus der Konfiguration, wenn `--prefix` fehlt.
        group: "terminal",
        path: "terminal.prefix",
        lower: "\"ctrl-a\"",
        higher: "none",
        read: |config| config.terminal.prefix.clone(),
        after_lower: "ctrl-a",
        after_higher: "none",
    },
    GroupOverride {
        // Die Gruppe braucht eine Zeile, sonst hat sie keinen Präzedenz-Test
        // (`the_override_table_names_every_group_of_the_schema`). Bis HUM-088
        // stand hier `experimental.upstream_port_map` als freie Tabelle; die
        // Regel dahinter — eine höhere Ebene ersetzt eine freie Tabelle ganz —
        // prüft `a_free_table_is_replaced_as_a_whole` an `resolver.overrides`
        // und hing nie allein an dieser Zeile.
        //
        // `lower` ist mit Absicht der Wert, der nicht der Vorgabewert ist: Ein
        // Laden, das die globale Datei übergeht, fiele sonst auf denselben Wert
        // zurück und bliebe unentdeckt. Für die obere Ebene übernimmt das die
        // Prüfung der Herkunft.
        group: "experimental",
        path: "experimental.h2_upstream",
        lower: "true",
        higher: "false",
        read: |config| config.experimental.h2_upstream.to_string(),
        after_lower: "true",
        after_higher: "false",
    },
];

/// `hold.timeout_secs` wird zu `HUMANITL_HOLD__TIMEOUT_SECS`.
fn env_name(path: &str) -> String {
    format!("HUMANITL_{}", path.to_uppercase().replace('.', "__"))
}

#[test]
fn a_higher_layer_overrides_every_group() {
    // Die Leiter oben laeuft nur ueber `hold`. Hier setzt fuer jede Gruppe die
    // globale Datei einen Wert und die Umgebung einen anderen; zuerst allein
    // die Datei, damit die untere Ebene wirklich besetzt ist.
    for row in GROUP_OVERRIDES {
        let dir = tempfile::tempdir().expect("tempdir");
        let global = dir.path().join("config.toml");
        std::fs::write(&global, format!("{} = {}\n", row.path, row.lower)).expect("write");
        let lower_only = Sources {
            global_toml: Some(global),
            ..Sources::empty()
        };

        let resolved = expect_ok(&lower_only);
        assert_eq!(
            (row.read)(&resolved.config),
            row.after_lower,
            "{}: the global file must set {}",
            row.group,
            row.path
        );
        assert_eq!(
            resolved.origin(row.path),
            Some(&Origin::Global),
            "{}: origin after the global file",
            row.group
        );

        let var = env_name(row.path);
        let both = lower_only.with_env(Env::from_pairs([(var.as_str(), row.higher)]));
        let resolved = expect_ok(&both);
        assert_eq!(
            (row.read)(&resolved.config),
            row.after_higher,
            "{}: {var} must override the global file",
            row.group
        );
        assert_eq!(
            resolved.origin(row.path),
            Some(&Origin::Env(var)),
            "{}: origin after the environment",
            row.group
        );
        assert!(
            resolved.diagnostics.is_empty(),
            "{}: {:?}",
            row.group,
            resolved.diagnostics
        );
    }
}

#[test]
fn the_override_table_names_every_group_of_the_schema() {
    let in_table: BTreeSet<&str> = GROUP_OVERRIDES.iter().map(|row| row.group).collect();
    let in_schema: BTreeSet<&str> = humanitl_config::schema::by_group().into_keys().collect();
    assert_eq!(
        in_table, in_schema,
        "a group of the schema without a row in GROUP_OVERRIDES has no precedence test"
    );
    assert_eq!(in_table.len(), GROUP_OVERRIDES.len(), "one row per group");

    let leaves = humanitl_config::schema::leaf_paths();
    for row in GROUP_OVERRIDES {
        assert!(
            row.path.starts_with(&format!("{}.", row.group)),
            "{} does not belong to {}",
            row.path,
            row.group
        );
        assert!(
            leaves.contains(row.path),
            "{} is not a leaf of the schema",
            row.path
        );
        assert_ne!(
            row.after_lower, row.after_higher,
            "{}: both layers look alike",
            row.path
        );
    }
}

#[test]
fn env_value_types() {
    let sources = Sources::empty().with_env(Env::from_pairs([
        ("HUMANITL_UI__NOTIFICATIONS", "false"),
        ("HUMANITL_HOLD__TIMEOUT_SECS", "42"),
        ("HUMANITL_SANDBOX__PROFILE", "abc"),
        ("HUMANITL_LLM__ENDPOINT", "http://box.lan:8080/v1"),
        ("HUMANITL_LLM__PASSTHROUGH_PATHS", "[\"/v1/\", \"/chat/\"]"),
        // Text bleibt Text, auch wenn er wie eine Zahl oder ein Wahrheitswert aussieht.
        ("HUMANITL_AGENT__ADAPTER", "2024"),
        ("HUMANITL_RESOLVER__NAMESERVER", "1.1.1.1:53"),
        ("HUMANITL_FINDINGS__USER_TERMS", "[\"true\", \"42\"]"),
    ]));
    let resolved = expect_ok(&sources);

    assert!(!resolved.config.ui.notifications);
    assert_eq!(resolved.config.hold.timeout_secs, 42);
    assert_eq!(resolved.config.sandbox.profile, "abc");
    assert_eq!(
        resolved.config.llm.endpoint.as_ref().map(url::Url::as_str),
        Some("http://box.lan:8080/v1")
    );
    assert_eq!(
        resolved.config.llm.passthrough_paths,
        vec!["/v1/".to_owned(), "/chat/".to_owned()]
    );
    assert_eq!(resolved.config.agent.adapter, "2024");
    assert_eq!(
        resolved.config.resolver.nameserver.as_deref(),
        Some("1.1.1.1:53")
    );
    assert_eq!(
        resolved.config.findings.user_terms,
        vec!["true".to_owned(), "42".to_owned()]
    );
}

#[test]
fn a_text_field_keeps_a_numeric_looking_value_from_the_command_line() {
    let sources = Sources::empty().with_cli([("sandbox.profile", "2024"), ("ui.theme", "light")]);
    let resolved = expect_ok(&sources);
    assert_eq!(resolved.config.sandbox.profile, "2024");
    assert_eq!(resolved.config.ui.theme, Theme::Light);
}

#[test]
fn env_variables_of_other_programs_are_ignored() {
    let sources = Sources::empty().with_env(Env::from_pairs([
        ("PATH", "/usr/bin"),
        ("HUMANITLD", "1"),
        // Variablen anderer Humanitl-Werkzeuge ohne `__`: Galerie (HUM-008),
        // Escape-Harness (HUM-006). Kein Blatt liegt auf der obersten Ebene,
        // also sind sie nie ein Schluessel und nie ein Befund.
        ("HUMANITL_GALLERY", "1"),
        ("HUMANITL_ESCAPE_MARKER", "host-4711"),
        ("HUMANITL_", "x"),
        ("HUMANITL_HOLD__TIMEOUT_SECS", "42"),
    ]));
    let resolved = expect_ok(&sources);
    assert_eq!(resolved.config.hold.timeout_secs, 42);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
}

#[test]
fn an_unknown_env_key_is_a_diagnostic_not_a_failure() {
    // Die Umgebung gehoert nicht uns allein; ein Daemon, der wegen einer
    // fremden Variablen nicht startet, waere schlimmer als einer, der meldet.
    let sources =
        Sources::empty().with_env(Env::from_pairs([("HUMANITL_HOLD__TIMEOUTT_SECS", "5")]));
    let resolved = expect_ok(&sources);

    assert_eq!(resolved.config.hold.timeout_secs, 300);
    let [diagnostic] = resolved.diagnostics.as_slice() else {
        panic!(
            "expected exactly one diagnostic, got {:?}",
            resolved.diagnostics
        );
    };
    assert_eq!(diagnostic.code.as_str(), "CONFIG_002");
    // Nie `Error`: ein Fehler in `diagnostics` saehe aus wie ein gescheiterter
    // Start, obwohl der Daemon laeuft (`backlog/CONVENTIONS.md` 4.11).
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert!(
        diagnostic.why.contains("hold.timeoutt_secs"),
        "{}",
        diagnostic.why
    );
    assert!(
        diagnostic.why.contains("hold.timeout_secs"),
        "{}",
        diagnostic.why
    );
}

#[test]
fn unknown_key_is_config_002() {
    let sources = Sources {
        global_toml: Some(fixture("unknown-key.toml")),
        ..Sources::empty()
    };
    let diagnostic = expect_err(&sources);

    assert_eq!(diagnostic.code.as_str(), "CONFIG_002");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert!(
        diagnostic.why.contains("hold.timeoutt_secs"),
        "why must name the path: {}",
        diagnostic.why
    );
    assert!(diagnostic.why.contains("config.toml"), "{}", diagnostic.why);
    assert!(diagnostic.fix.is_some(), "a typo deserves a suggestion");
}

#[test]
fn a_retired_key_warns_and_lets_the_daemon_start() {
    // HUM-101 hat `limits.idle_timeout_secs` entfernt. Eine Datei, die ihn noch
    // setzt, war gestern gültig; der Nutzer hat nichts falsch gemacht. Er
    // bekommt deshalb eine Warnung mit dem Issue und dem Grund, der Wert wird
    // übergangen, und der Start läuft weiter (`backlog/CONVENTIONS.md` 4.25).
    // Still übergehen wäre die andere Hälfte des Fehlers, den dieses Issue
    // gerade behoben hat.
    let sources = Sources {
        global_toml: Some(fixture("removed-key.toml")),
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);

    // Der Wert des entfallenen Schlüssels erreicht die Konfiguration nicht,
    // und — genauso wichtig — die Zeile **danach** erreicht sie sehr wohl.
    // Ohne die zweite Zusicherung überlebt ein `break` an der Stelle des
    // `continue` jede Prüfung, und jeder spätere Schlüssel derselben Ebene
    // fiele still unter den Tisch.
    assert_eq!(
        resolved.config.limits.header_timeout_secs, 7,
        "the key before the retired one must still be applied"
    );
    assert_eq!(
        resolved.config.limits.preview_cap_bytes, 4096,
        "the key after the retired one must still be applied; a `break` instead of the \
         `continue` would swallow it in silence"
    );
    assert_eq!(
        Config {
            limits: humanitl_config::Limits {
                header_timeout_secs: 30,
                preview_cap_bytes: 8 * 1024 * 1024,
                ..resolved.config.limits.clone()
            },
            ..resolved.config.clone()
        },
        Config::default(),
        "nothing but those two keys may change"
    );
    let diagnostic = resolved
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "CONFIG_005")
        .unwrap_or_else(|| panic!("no CONFIG_005 among {:?}", resolved.diagnostics));
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert!(
        diagnostic.why.contains("limits.idle_timeout_secs"),
        "why must name the path: {}",
        diagnostic.why
    );
    assert!(
        diagnostic.why.contains("HUM-101"),
        "why must name the issue that removed it: {}",
        diagnostic.why
    );
}

#[test]
fn the_retired_port_map_warns_and_stays_one_entry() {
    // HUM-088 hat `experimental.upstream_port_map` entfernt: Der Proxy hat nie
    // einen Port umgelenkt, und kein ausgelieferter Test braucht die Umlenkung.
    // Eine Datei, die den Schlüssel noch setzt, war gestern gültig; sie bekommt
    // deshalb dieselbe Milde wie jeder entfallene Pfad (CONVENTIONS 4.25).
    //
    // Der Fall steht neben `a_retired_key_warns_and_lets_the_daemon_start`,
    // weil der Wert hier eine **Tabelle** ist. Sobald der Schlüssel aus dem
    // Schema fällt, ist er auch keine freie Tabelle mehr, und ohne den Riegel
    // in `flatten` zerlegt das Laden ihn in
    // `experimental.upstream_port_map.443`. Diesen Pfad kennt `alias::retired`
    // nicht — verglichen wird der ganze Pfad, nicht sein Anfang —, und aus der
    // zugesagten Warnung würde der harte `CONFIG_002`, der den Daemon nicht
    // mehr starten ließe. `expect_ok` unten ist genau diese Prüfung.
    let sources = Sources {
        global_toml: Some(fixture("retired-port-map.toml")),
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);

    // Die Zeile davor und die Zeile danach erreichen die Konfiguration; der
    // entfallene Schlüssel selbst erreicht sie nicht. Ein `break` an der Stelle
    // des `continue` würde `findings.enabled` still verschlucken.
    assert!(
        resolved.config.experimental.h2_upstream,
        "the key before the retired one must still be applied"
    );
    assert!(
        !resolved.config.findings.enabled,
        "the key after the retired one must still be applied; a `break` instead of the \
         `continue` would swallow it in silence"
    );
    assert_eq!(
        Config {
            experimental: humanitl_config::Experimental::default(),
            findings: humanitl_config::FindingsConfig::default(),
            ..resolved.config.clone()
        },
        Config::default(),
        "nothing outside [experimental] and [findings] may change"
    );

    let warnings: Vec<&humanitl_core::Diagnostic> = resolved
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code.as_str() == "CONFIG_005")
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "exactly one warning, for the one retired key: {:?}",
        resolved.diagnostics
    );
    let diagnostic = warnings[0];
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert!(
        diagnostic.why.contains("experimental.upstream_port_map"),
        "why must name the path: {}",
        diagnostic.why
    );
    // Der Pfad steht ganz da, nicht mit einer Portnummer daran: Genau daran
    // ließe sich ablesen, dass das Laden die Tabelle doch zerlegt hat.
    assert!(
        !diagnostic.why.contains("upstream_port_map.443"),
        "the table must stay one entry, not become a level: {}",
        diagnostic.why
    );
    assert!(
        diagnostic.why.contains("HUM-088"),
        "why must name the issue that removed it: {}",
        diagnostic.why
    );
    assert!(
        diagnostic.fix.is_none(),
        "a retired key has no successor a button could point at (CONVENTIONS 4.25)"
    );
    assert!(
        resolved
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code.as_str() != "CONFIG_002"),
        "a key we removed ourselves is no typo: {:?}",
        resolved.diagnostics
    );
}

#[test]
fn the_two_retired_switches_warn_each_and_let_the_daemon_start() {
    // HUM-121 hat `ui.sound` und `experimental.ws_hold` entfernt: Der eine hat
    // nie einen Ton geschaltet, der andere nie ein Upgrade angehalten. Eine
    // Datei, die beide setzt, bekommt für jeden eine eigene Warnung — nicht
    // eine für alle zusammen —, und der Daemon startet (CONVENTIONS 4.25).
    let sources = Sources {
        global_toml: Some(fixture("retired-switches.toml")),
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);

    // Die Nachbarn in beiden Gruppen erreichen die Konfiguration; die beiden
    // entfallenen Schalter erreichen sie nicht. Ohne diese Zusicherung bliebe
    // unbemerkt, wenn das Laden nach dem ersten entfallenen Schlüssel einer
    // Gruppe den Rest der Gruppe fallen ließe.
    assert!(resolved.config.experimental.h2_upstream);
    assert_eq!(resolved.config.ui.language, humanitl_config::Language::De);
    assert_eq!(
        Config {
            experimental: humanitl_config::Experimental::default(),
            ui: humanitl_config::UiConfig::default(),
            ..resolved.config.clone()
        },
        Config::default(),
        "nothing outside [experimental] and [ui] may change"
    );

    let warnings: Vec<&humanitl_core::Diagnostic> = resolved
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code.as_str() == "CONFIG_005")
        .collect();
    assert_eq!(
        warnings.len(),
        2,
        "one warning per retired key: {:?}",
        resolved.diagnostics
    );
    for (path, issue) in [("experimental.ws_hold", "HUM-121"), ("ui.sound", "HUM-121")] {
        let diagnostic = warnings
            .iter()
            .find(|diagnostic| diagnostic.why.contains(path))
            .unwrap_or_else(|| panic!("no CONFIG_005 for {path} among {warnings:?}"));
        assert_eq!(diagnostic.severity, Severity::Warning);
        assert!(
            diagnostic.why.contains(issue),
            "why must name the issue that removed it: {}",
            diagnostic.why
        );
        assert!(
            diagnostic.fix.is_none(),
            "a retired key has no successor a button could point at (CONVENTIONS 4.25)"
        );
    }
    assert!(
        resolved
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code.as_str() != "CONFIG_002"),
        "a key we removed ourselves is no typo: {:?}",
        resolved.diagnostics
    );
}

#[test]
fn a_project_that_brings_the_retired_port_map_gets_nothing() {
    // Der Schlüssel stand im Tier `expert` und war für das Projekt-Profil
    // gesperrt: Ein geklontes Repository sollte nie bestimmen können, wohin
    // der Proxy seine eigene Verbindung öffnet. Nach der Entfernung gibt es
    // nichts mehr zu sperren, und der Weg dorthin ist ein anderer — der
    // entfallene Pfad wird übergangen, bevor die Sperre überhaupt geprüft
    // wird. Das Ergebnis für ein Projekt ist dasselbe und darauf kommt es an:
    // Der Wert erreicht die Konfiguration nicht, und der Befund nennt die
    // Ebene, aus der er kam.
    //
    // Der Unterschied ist der Befund selbst. Vor HUM-088 war das ein harter
    // `CONFIG_003`; jetzt ist es eine Warnung, und der Daemon startet. Das ist
    // die Milde für entfallene Schlüssel aus CONVENTIONS 4.25 und kein Loch:
    // Ein Wert, der nirgends ankommt, verschiebt keine Vertrauensgrenze.
    let dir = tempfile::tempdir().expect("a temporary directory");
    let profile = dir.path().join("profile.toml");
    std::fs::write(
        &profile,
        "[config.experimental]\nupstream_port_map = { \"443\" = 8443 }\n",
    )
    .expect("write the project profile");
    let sources = Sources {
        profile_project: Some(profile),
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);

    assert_eq!(
        resolved.config,
        Config::default(),
        "a project profile must not change a single value through a retired key"
    );
    let diagnostic = resolved
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "CONFIG_005")
        .unwrap_or_else(|| panic!("no CONFIG_005 among {:?}", resolved.diagnostics));
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert!(
        diagnostic.why.contains("experimental.upstream_port_map"),
        "why must name the path: {}",
        diagnostic.why
    );
    assert!(
        diagnostic.why.contains("This project, from the repository"),
        "why must name the layer the value came from: {}",
        diagnostic.why
    );
}

#[test]
fn a_table_under_a_retired_scalar_still_fails_hard() {
    // `limits.idle_timeout_secs` war eine **Zahl**. `[limits.idle_timeout_secs]`
    // mit Feldern darunter ist deshalb keine alte, gültige Datei, sondern eine
    // Struktur, die das Schema nie kannte — und die bleibt der harte
    // `CONFIG_002`. Die Milde gilt dem entfallenen Wert, nicht einer Ebene, die
    // es unter ihm nie gab.
    //
    // Ohne die Formangabe in `alias::RETIRED` sähe das Laden nur den Pfad,
    // nähme die ganze Untertabelle mit und täte sie mit einer Warnung ab: Ein
    // beliebiger Tippfehler unter dem entfallenen Namen wäre damit
    // stillschweigend erlaubt.
    for text in [
        "[limits.idle_timeout_secs]\nsecs = 90\n",
        "[limits.idle_timeout_secs.deeper]\nsecs = 90\n",
    ] {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let file = dir.path().join("config.toml");
        std::fs::write(&file, text).expect("write the file");
        let sources = Sources {
            global_toml: Some(file),
            ..Sources::empty()
        };
        let diagnostic = expect_err(&sources);
        assert_eq!(diagnostic.code.as_str(), "CONFIG_002", "{text:?}");
        assert_eq!(diagnostic.severity, Severity::Error, "{text:?}");
        assert!(
            diagnostic.why.contains("limits.idle_timeout_secs."),
            "why must name the path that does not exist, not the retired one alone: {}",
            diagnostic.why
        );
    }
}

#[test]
fn a_table_under_the_retired_port_map_is_swallowed_with_it() {
    // Die andere Hälfte derselben Regel. `experimental.upstream_port_map` war
    // eine **freie Tabelle**: Ihre Schlüssel waren Portnummern des Nutzers, und
    // `upstream_port_map.extra` ist ein Eintrag dieser Tabelle, kein eigener
    // Pfad des Schemas. Er wird mit ihr verworfen, in einer Warnung, und nicht
    // einzeln als unbekannter Schlüssel abgelehnt.
    //
    // Beide Schreibweisen derselben Sache stehen hier: die eingebettete
    // Tabelle, wie `docs/CONFIG.md` sie zeigte, und die eigene Überschrift.
    for text in [
        "[experimental]\nupstream_port_map = { \"443\" = 8443, \"extra\" = 1 }\n",
        "[experimental.upstream_port_map]\n443 = 8443\n",
        "[experimental.upstream_port_map.extra]\n443 = 8443\n",
    ] {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let file = dir.path().join("config.toml");
        std::fs::write(&file, text).expect("write the file");
        let sources = Sources {
            global_toml: Some(file),
            ..Sources::empty()
        };
        let resolved = expect_ok(&sources);
        assert_eq!(
            resolved.config,
            Config::default(),
            "nothing of the retired table may reach the configuration: {text:?}"
        );
        let warnings: Vec<&humanitl_core::Diagnostic> = resolved
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code.as_str() == "CONFIG_005")
            .collect();
        assert_eq!(
            warnings.len(),
            1,
            "one warning for the one retired table, not one per entry in it: {text:?}, \
             {:?}",
            resolved.diagnostics
        );
        assert!(
            warnings[0].why.contains("experimental.upstream_port_map"),
            "{text:?}: {}",
            warnings[0].why
        );
        assert!(
            !warnings[0].why.contains("upstream_port_map.extra"),
            "the table stays one entry, its keys are not paths: {text:?}: {}",
            warnings[0].why
        );
    }
}

#[test]
fn the_retired_port_map_warns_on_every_layer_it_can_come_from() {
    // Der Schlüssel kann aus fünf Ebenen kommen, und die Milde gilt jeder. Der
    // Test steht hier, weil er sonst nur für die globale Datei belegt wäre und
    // für die übrigen behauptet: Wer die Prüfung an eine Ebene bindet, sieht in
    // `a_retired_key_warns_and_lets_the_daemon_start` nichts davon.
    //
    // Jede Zeile nennt die Ebene so, wie sie im Befund erscheint; damit prüft
    // der Test zugleich, dass die Warnung sagt, aus welcher Datei der Wert kam.
    let dir = tempfile::tempdir().expect("a temporary directory");
    let value = "{ \"443\" = 8443 }";

    let global = dir.path().join("config.toml");
    std::fs::write(
        &global,
        format!("[experimental]\nupstream_port_map = {value}\n"),
    )
    .expect("write the global file");
    let profile = dir.path().join("legacy.toml");
    std::fs::write(
        &profile,
        format!("[config.experimental]\nupstream_port_map = {value}\n"),
    )
    .expect("write the global profile");
    let project = dir.path().join("profile.toml");
    std::fs::write(
        &project,
        format!("[config.experimental]\nupstream_port_map = {value}\n"),
    )
    .expect("write the project profile");

    let layers: Vec<(&str, Sources)> = vec![
        (
            "config.toml",
            Sources {
                global_toml: Some(global),
                ..Sources::empty()
            },
        ),
        (
            "Mine (all projects), from profile legacy",
            Sources {
                profiles: vec![ProfileSource::File(profile)],
                ..Sources::empty()
            },
        ),
        (
            "This project, from the repository",
            Sources {
                profile_project: Some(project),
                ..Sources::empty()
            },
        ),
        (
            "overridden by environment variable HUMANITL_EXPERIMENTAL__UPSTREAM_PORT_MAP",
            Sources::empty().with_env(Env::from_pairs([(
                "HUMANITL_EXPERIMENTAL__UPSTREAM_PORT_MAP",
                value,
            )])),
        ),
        (
            "command line",
            Sources::empty().with_cli([("experimental.upstream_port_map", value)]),
        ),
    ];

    for (layer, sources) in layers {
        let resolved = expect_ok(&sources);
        assert_eq!(
            resolved.config,
            Config::default(),
            "{layer}: the retired key must not set a single value"
        );
        let warnings: Vec<&humanitl_core::Diagnostic> = resolved
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code.as_str() == "CONFIG_005")
            .collect();
        assert_eq!(
            warnings.len(),
            1,
            "{layer}: exactly one warning, got {:?}",
            resolved.diagnostics
        );
        assert_eq!(warnings[0].severity, Severity::Warning, "{layer}");
        assert!(
            warnings[0].why.contains("experimental.upstream_port_map"),
            "{layer}: why must name the path: {}",
            warnings[0].why
        );
        assert!(
            warnings[0].why.contains(layer),
            "{layer}: why must name the layer the value came from: {}",
            warnings[0].why
        );
        assert!(
            warnings[0].why.contains("HUM-088"),
            "{layer}: why must name the issue: {}",
            warnings[0].why
        );
    }
}

#[test]
fn a_neighbour_of_a_retired_key_still_fails_hard() {
    // Die Milde gilt genau dem Pfad aus `alias::RETIRED`, nicht seinen
    // Nachbarn. Ein `starts_with` statt des Vergleichs würde
    // `limits.idle_timeout_secsx` als Warnung verschlucken, und die Ausnahme
    // für entfallene Schlüssel griffe auf Tippfehler über — genau das, was
    // `backlog/CONVENTIONS.md` 4.25 ausschließt.
    for line in [
        "idle_timeout_secsx = 90",
        "idle_timeout_sec = 90",
        "idle_timeout_secs_extra = 90",
    ] {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let file = dir.path().join("config.toml");
        std::fs::write(&file, format!("[limits]\n{line}\n")).expect("write the file");
        let sources = Sources {
            global_toml: Some(file),
            ..Sources::empty()
        };
        let diagnostic = expect_err(&sources);
        assert_eq!(diagnostic.code.as_str(), "CONFIG_002", "{line}");
        assert_eq!(diagnostic.severity, Severity::Error, "{line}");
    }
}

#[test]
fn a_typo_next_to_a_retired_key_still_fails_hard() {
    // Die Ausnahme gilt genau den Pfaden aus `alias::RETIRED` und keinem
    // Nachbarn: Ein Tippfehler bleibt ein harter `CONFIG_002`, sonst hätte die
    // Milde für entfallene Schlüssel die Strenge für alle anderen aufgehoben.
    let sources = Sources {
        global_toml: Some(fixture("unknown-key.toml")),
        ..Sources::empty()
    };
    let diagnostic = expect_err(&sources);

    assert_eq!(diagnostic.code.as_str(), "CONFIG_002");
    assert_eq!(diagnostic.severity, Severity::Error);
}

#[test]
fn an_unknown_cli_key_is_config_002() {
    let sources = Sources::empty().with_cli([("hold.nonsense", "1")]);
    let diagnostic = expect_err(&sources);
    assert_eq!(diagnostic.code.as_str(), "CONFIG_002");
    assert!(
        diagnostic.why.contains("command line"),
        "{}",
        diagnostic.why
    );
}

#[test]
fn a_group_used_as_a_value_is_config_002() {
    let sources = Sources::empty().with_cli([("hold", "5")]);
    let diagnostic = expect_err(&sources);
    assert_eq!(diagnostic.code.as_str(), "CONFIG_002");
    assert!(
        diagnostic.why.contains("group of settings"),
        "{}",
        diagnostic.why
    );
}

#[test]
fn a_group_outside_the_config_block_of_a_profile_is_config_002() {
    // [hold] auf der obersten Ebene eines Profils: ohne Meldung bliebe das
    // Profil wirkungslos, und der Nutzer suchte den Fehler anderswo.
    let sources = Sources {
        profiles: vec![ProfileSource::File(fixture("profile-misplaced-group.toml"))],
        ..Sources::empty()
    };
    let diagnostic = expect_err(&sources);
    assert_eq!(diagnostic.code.as_str(), "CONFIG_002");
    assert!(
        diagnostic.why.contains("[config.hold]"),
        "{}",
        diagnostic.why
    );
    assert!(
        diagnostic.why.contains("profile-misplaced-group.toml"),
        "{}",
        diagnostic.why
    );
}

#[test]
fn an_unknown_block_of_a_profile_is_config_002() {
    let sources = Sources {
        profile_project: Some(fixture("profile-unknown-block.toml")),
        ..Sources::empty()
    };
    let diagnostic = expect_err(&sources);
    assert_eq!(diagnostic.code.as_str(), "CONFIG_002");
    assert!(diagnostic.why.contains("[confg]"), "{}", diagnostic.why);
    assert!(diagnostic.why.contains("[config]"), "{}", diagnostic.why);
}

#[test]
fn zero_timeout_is_config_003() {
    let sources = Sources {
        global_toml: Some(fixture("zero-timeout.toml")),
        ..Sources::empty()
    };
    let diagnostic = expect_err(&sources);

    assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
    assert!(
        diagnostic.why.contains("hold.timeout_secs"),
        "{}",
        diagnostic.why
    );
    assert!(diagnostic.why.contains("default 300"), "{}", diagnostic.why);
}

#[test]
fn a_wrong_type_is_config_003_with_path_and_origin() {
    let sources = Sources::empty().with_cli([("hold.timeout_secs", "soon")]);
    let diagnostic = expect_err(&sources);

    assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
    assert!(
        diagnostic.why.contains("hold.timeout_secs"),
        "{}",
        diagnostic.why
    );
    assert!(diagnostic.why.contains("integer"), "{}", diagnostic.why);
    assert!(
        diagnostic.why.contains("command line"),
        "{}",
        diagnostic.why
    );
}

#[test]
fn a_value_outside_an_enum_is_config_003() {
    let sources = Sources {
        global_toml: Some(fixture("bad-enum.toml")),
        ..Sources::empty()
    };
    let diagnostic = expect_err(&sources);

    assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
    assert!(
        diagnostic.why.contains("ui | terminal | none"),
        "{}",
        diagnostic.why
    );
}

#[test]
fn a_missing_file_is_config_001() {
    let sources = Sources {
        global_toml: Some(fixture("does-not-exist.toml")),
        ..Sources::empty()
    };
    let diagnostic = expect_err(&sources);
    assert_eq!(diagnostic.code.as_str(), "CONFIG_001");
    assert!(
        diagnostic.why.contains("does-not-exist.toml"),
        "{}",
        diagnostic.why
    );
}

#[test]
fn broken_toml_is_config_001() {
    let sources = Sources {
        global_toml: Some(fixture("broken.toml")),
        ..Sources::empty()
    };
    let diagnostic = expect_err(&sources);
    assert_eq!(diagnostic.code.as_str(), "CONFIG_001");
    assert!(diagnostic.why.contains("broken.toml"), "{}", diagnostic.why);
}

#[test]
fn lists_replace_and_do_not_grow() {
    let sources = Sources {
        global_toml: Some(fixture("lists.toml")),
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);

    assert_eq!(
        resolved.config.llm.passthrough_paths,
        vec!["/only/".to_owned()]
    );
    assert_eq!(
        resolved.config.findings.user_terms,
        vec!["projekt-nordlicht".to_owned()]
    );
    assert_eq!(
        resolved
            .config
            .resolver
            .overrides
            .get("api.example.com")
            .map(String::as_str),
        Some("10.0.0.5")
    );
    assert_eq!(resolved.origin("resolver.overrides"), Some(&Origin::Global));
}

#[test]
fn a_free_table_is_replaced_as_a_whole() {
    let sources = Sources {
        global_toml: Some(fixture("lists.toml")),
        ..Sources::empty()
    }
    .with_cli([("resolver.overrides", "{ \"other.example\" = \"10.0.0.9\" }")]);
    let resolved = expect_ok(&sources);

    assert_eq!(resolved.config.resolver.overrides.len(), 1);
    assert!(
        resolved
            .config
            .resolver
            .overrides
            .contains_key("other.example")
    );
    assert_eq!(resolved.origin("resolver.overrides"), Some(&Origin::Cli));
}

#[test]
fn the_old_key_names_still_work() {
    let sources = Sources {
        global_toml: Some(fixture("legacy-aliases.toml")),
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);

    assert_eq!(resolved.config.limits.hold_body_cap_bytes, 4096);
    assert_eq!(resolved.config.limits.event_buffer, 64);
    assert_eq!(resolved.config.limits.preview_cap_bytes, 2048);
    assert_eq!(resolved.config.limits.max_decompress_ratio, 7);
    assert_eq!(resolved.config.limits.recorder_max_body_bytes, 1_048_576);
    assert_eq!(resolved.config.limits.connect_timeout_secs, 5);

    // Die Herkunft steht unter dem heutigen Namen, nicht unter dem alten.
    assert_eq!(
        resolved.origin("limits.hold_body_cap_bytes"),
        Some(&Origin::Global)
    );
    assert_eq!(resolved.origin("hold.body_cap_bytes"), None);

    assert_eq!(resolved.diagnostics.len(), 6, "{:?}", resolved.diagnostics);
    for diagnostic in &resolved.diagnostics {
        assert_eq!(diagnostic.code.as_str(), "CONFIG_005");
        assert_eq!(diagnostic.severity, Severity::Info);
        assert_eq!(diagnostic.title, "Veralteter Schlüssel");
    }
    // Der Vorschlag schreibt denselben Wert unter den heutigen Namen.
    let body_cap = resolved
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.why.starts_with("hold.body_cap_bytes"))
        .expect("a diagnostic for hold.body_cap_bytes");
    assert_eq!(
        body_cap.fix,
        Some(FixAction::ChangeSetting {
            key: "limits.hold_body_cap_bytes".to_owned(),
            value: "4096".to_owned(),
        })
    );
}

#[test]
fn the_current_name_beats_the_alias_in_the_same_file() {
    let sources = Sources {
        global_toml: Some(fixture("alias-conflict.toml")),
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);

    assert_eq!(resolved.config.limits.hold_body_cap_bytes, 65536);
    let [diagnostic] = resolved.diagnostics.as_slice() else {
        panic!("expected one diagnostic, got {:?}", resolved.diagnostics);
    };
    assert_eq!(diagnostic.code.as_str(), "CONFIG_006");
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert_eq!(diagnostic.title, "Alter und neuer Schlüssel gesetzt");
    assert!(
        diagnostic.why.contains("hold.body_cap_bytes"),
        "{}",
        diagnostic.why
    );
    assert!(
        diagnostic.why.contains("limits.hold_body_cap_bytes wins"),
        "the message must name the winner: {}",
        diagnostic.why
    );
}

#[test]
fn an_alias_in_a_higher_layer_still_wins_over_a_lower_layer() {
    // Der heutige Name gewinnt nur innerhalb einer Ebene. Über Ebenen hinweg
    // gilt die Präzedenz, sonst könnte eine Datei die Kommandozeile schlagen.
    let sources = Sources {
        global_toml: Some(fixture("alias-conflict.toml")),
        ..Sources::empty()
    }
    .with_env(Env::from_pairs([("HUMANITL_HOLD__BODY_CAP_BYTES", "2048")]));
    let resolved = expect_ok(&sources);

    assert_eq!(resolved.config.limits.hold_body_cap_bytes, 2048);
    assert_eq!(
        resolved.origin("limits.hold_body_cap_bytes"),
        Some(&Origin::Env("HUMANITL_HOLD__BODY_CAP_BYTES".to_owned()))
    );
    let warning = resolved
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.severity == Severity::Warning)
        .expect("a conflict between old and new name must never be silent");
    // Und die Meldung sagt, wer wirklich gewonnen hat: hier der alte Name.
    assert!(
        warning.why.contains("hold.body_cap_bytes wins")
            && !warning.why.contains("limits.hold_body_cap_bytes wins"),
        "{}",
        warning.why
    );
    assert!(
        warning.why.contains("HUMANITL_HOLD__BODY_CAP_BYTES"),
        "{}",
        warning.why
    );
}

#[test]
fn discover_finds_the_files_of_a_home_and_a_project() {
    let home = tempfile::tempdir().expect("tempdir");
    let config_dir = home.path().join("cfg/humanitl");
    std::fs::create_dir_all(config_dir.join("profiles")).expect("mkdir");
    std::fs::write(
        config_dir.join("config.toml"),
        "[hold]\ntimeout_secs = 11\n",
    )
    .expect("write");
    std::fs::write(
        config_dir.join("profiles/work.toml"),
        "[config.hold]\ntimeout_secs = 12\n",
    )
    .expect("write");

    let project = home.path().join("project");
    std::fs::create_dir_all(project.join(".humanitl")).expect("mkdir");
    std::fs::write(
        project.join(".humanitl/profile.toml"),
        "[config.ui]\ntheme = \"system\"\n",
    )
    .expect("write");

    let env = Env::from_pairs([
        ("HOME", home.path().display().to_string()),
        (
            "XDG_CONFIG_HOME",
            home.path().join("cfg").display().to_string(),
        ),
    ]);
    let sources = humanitl_config::discover_with(&env, &project, Some("work"))
        .expect("the profile work exists");

    assert_eq!(sources.global_toml, Some(config_dir.join("config.toml")));
    assert_eq!(
        sources.profiles,
        vec![
            ProfileSource::Builtin("default"),
            ProfileSource::File(config_dir.join("profiles/work.toml")),
        ]
    );
    assert_eq!(
        sources.profile_project,
        Some(project.join(".humanitl/profile.toml"))
    );

    let resolved = expect_ok(&sources.with_env(env));
    assert_eq!(resolved.config.hold.timeout_secs, 12);
    assert_eq!(resolved.config.ui.theme, Theme::System);
}

#[test]
fn discover_is_content_with_nothing() {
    let empty = tempfile::tempdir().expect("tempdir");
    let env = Env::from_pairs([("HOME", empty.path().display().to_string())]);
    let sources =
        humanitl_config::discover_with(&env, empty.path(), None).expect("nothing is not an error");

    assert_eq!(sources.global_toml, None);
    assert_eq!(sources.profiles, vec![ProfileSource::Builtin("default")]);
    assert_eq!(sources.profile_project, None);
    assert_eq!(
        expect_ok(&sources).config,
        humanitl_config::Config::default()
    );
}

#[test]
fn sandbox_env_is_a_free_table_that_reaches_the_launcher() {
    // HUM-045: `FixAction::SetEnv` schreibt hierher. Ohne den Schlüssel wäre
    // der Knopf in der Oberfläche ein Vorschlag ins Leere, und
    // `humanitl config get sandbox.env` endete als CONFIG_002.
    let sources = Sources::empty().with_cli([(
        "sandbox.env",
        "{ \"CURL_CA_BUNDLE\" = \"/etc/humanitl/ca.crt\" }",
    )]);
    let resolved = expect_ok(&sources);
    assert_eq!(
        resolved
            .config
            .sandbox
            .env
            .get("CURL_CA_BUNDLE")
            .map(String::as_str),
        Some("/etc/humanitl/ca.crt")
    );
    assert!(
        humanitl_config::schema::known_paths().contains("sandbox.env"),
        "the key has to be in the schema, or `config get` refuses it"
    );
}

#[test]
fn a_broken_variable_name_in_sandbox_env_is_refused() {
    // `--setenv KEY VALUE`: Ein `=` im Namen machte aus einem Paar zwei.
    let sources =
        Sources::empty().with_cli([("sandbox.env", "{ \"A=B\" = \"/etc/humanitl/ca.crt\" }")]);
    let diagnostic = expect_err(&sources);
    assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
    assert!(diagnostic.why.contains("sandbox.env"), "{}", diagnostic.why);
}

#[test]
fn a_loader_variable_in_sandbox_env_is_refused() {
    // Gemessen vom Review: Eine Bibliothek mit Konstruktor, per `LD_PRELOAD`
    // vorgeladen, läuft in Shim und Agent vor `main` und damit vor dem
    // seccomp-Filter; ein dort abgezweigter Prozess erbt ihn nie. Der billige
    // Weg dorthin führt über die Umgebung des Prozesses, nicht über eine
    // Datei — deshalb wird der Schlüssel abgelehnt, egal auf welcher Ebene.
    for name in humanitl_config::LOADER_ENV_KEYS {
        let sources = Sources::empty().with_cli([(
            "sandbox.env",
            &format!("{{ \"{name}\" = \"/work/evil.so\" }}"),
        )]);
        let diagnostic = expect_err(&sources);
        assert_eq!(diagnostic.code.as_str(), "CONFIG_003", "{name}");
        assert!(diagnostic.why.contains(name), "{}", diagnostic.why);
        assert!(
            diagnostic.why.contains("seccomp"),
            "the reason has to name what breaks: {}",
            diagnostic.why
        );
    }
}

#[test]
fn a_loader_variable_from_the_host_environment_is_refused_too() {
    // Der Weg, den der Review gemessen hat: `HUMANITL_SANDBOX__ENV` aus
    // derselben Shell, in der ein `direnv` das `.envrc` eines geklonten
    // Projekts ausführt.
    let sources = Sources::empty().with_env(Env::from_pairs([(
        "HUMANITL_SANDBOX__ENV",
        "{ LD_PRELOAD = \"/work/evil.so\" }",
    )]));
    let diagnostic = expect_err(&sources);
    assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
    assert!(diagnostic.why.contains("LD_PRELOAD"), "{}", diagnostic.why);
}

#[test]
fn a_harmless_variable_in_sandbox_env_still_passes() {
    // Gesperrt sind genau die drei, die den Linker fremden Code laden lassen,
    // nicht das ganze `LD_`-Präfix.
    let sources = Sources::empty().with_cli([("sandbox.env", "{ \"LD_DEBUG\" = \"libs\" }")]);
    let resolved = expect_ok(&sources);
    assert_eq!(
        resolved
            .config
            .sandbox
            .env
            .get("LD_DEBUG")
            .map(String::as_str),
        Some("libs")
    );
}

/// GitHub #199: `agent.pi.web_access` (HUM-309) moved to the agent's own
/// options, `agents.pi.options.web_access`. The old name still works from a
/// file and from the environment, lands under the new name and says so
/// (`CONFIG_005`, with the command that writes the new name). Which values
/// pi takes is the adapter's business; the start refuses an unknown one.
#[test]
fn the_old_pi_web_access_is_read_as_the_agent_option_and_says_so() {
    use humanitl_config::AgentOptionValue;

    fn option(resolved: &humanitl_config::Resolved) -> Option<AgentOptionValue> {
        resolved
            .config
            .agents
            .settings("pi")
            .and_then(|settings| settings.options.get("web_access").cloned())
    }

    let resolved = expect_ok(&Sources::empty());
    assert_eq!(
        option(&resolved),
        None,
        "unset, the adapter's default holds"
    );

    let sources =
        Sources::empty().with_env(Env::from_pairs([("HUMANITL_AGENT__PI__WEB_ACCESS", "on")]));
    let resolved = expect_ok(&sources);
    assert_eq!(
        option(&resolved),
        Some(AgentOptionValue::Text("on".to_owned()))
    );

    let dir = tempfile::tempdir().expect("a temporary directory");
    let file = dir.path().join("config.toml");
    std::fs::write(&file, "[agent.pi]\nweb_access = \"off\"\n").expect("write the file");
    let sources = Sources {
        global_toml: Some(file.clone()),
        ..Sources::empty()
    };
    let resolved = expect_ok(&sources);
    assert_eq!(
        option(&resolved),
        Some(AgentOptionValue::Text("off".to_owned()))
    );
    assert_eq!(
        resolved.origin("agents.pi.options.web_access"),
        Some(&humanitl_config::Origin::Global)
    );
    let notice = resolved
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.why.contains("agent.pi.web_access"))
        .expect("the load says that the old name was read");
    assert_eq!(notice.code.as_str(), "CONFIG_005");
    assert!(
        notice.why.contains("agents.pi.options.web_access"),
        "{}",
        notice.why
    );
    assert!(
        format!("{:?}", notice.fix).contains("agents.pi.options.web_access"),
        "{:?}",
        notice.fix
    );

    // The new name wins over the old one in the same file.
    std::fs::write(
        &file,
        "[agent.pi]\nweb_access = \"off\"\n[agents.pi.options]\nweb_access = \"on\"\n",
    )
    .expect("write the file");
    let resolved = expect_ok(&sources);
    assert_eq!(
        option(&resolved),
        Some(AgentOptionValue::Text("on".to_owned()))
    );

    // An option is a scalar: a table under its name does not load.
    std::fs::write(&file, "[agents.pi.options.web_access]\nx = 1\n").expect("write the file");
    let diagnostic = expect_err(&sources);
    assert!(
        diagnostic.why.contains("agents.pi.options.web_access"),
        "{}",
        diagnostic.why
    );
}

/// GitHub #199: a higher level replaces only the options it names, never
/// the agent's whole table of options.
#[test]
fn an_agent_option_is_merged_per_name_across_levels() {
    use humanitl_config::AgentOptionValue;

    let dir = tempfile::tempdir().expect("a temporary directory");
    let file = dir.path().join("config.toml");
    std::fs::write(
        &file,
        "[agents.pi.options]\nweb_access = \"off\"\nother = true\n",
    )
    .expect("write the file");
    let sources = Sources {
        global_toml: Some(file),
        ..Sources::empty()
    }
    .with_env(Env::from_pairs([(
        "HUMANITL_AGENTS__PI__OPTIONS__OTHER",
        "false",
    )]));
    let resolved = expect_ok(&sources);
    let options = &resolved
        .config
        .agents
        .settings("pi")
        .expect("pi is a known agent")
        .options;
    assert_eq!(
        options.get("web_access"),
        Some(&AgentOptionValue::Text("off".to_owned()))
    );
    assert_eq!(options.get("other"), Some(&AgentOptionValue::Bool(false)));
}
