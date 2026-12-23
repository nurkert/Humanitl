//! Die Vertrauensgrenze des Projekt-Profils (`backlog/CONVENTIONS.md` 4.11).
//!
//! `<projekt>/.humanitl/profile.toml` liegt im geklonten Repository; wer es
//! klont, führt es aus. Ein Schlüssel mit `x-project-scope = "denied"` ist aus
//! dieser Ebene `CONFIG_003`, aus jeder anderen Ebene gilt er wie bisher.
//!
//! Die Liste der gesperrten Schlüssel steht hier so, wie CONVENTIONS.md sie
//! nennt, und wird gegen das Schema gehalten: Das Schema darf weder einen
//! Schlüssel freigeben, den die Konvention sperrt, noch einen sperren, den sie
//! nicht nennt. Die Tabelle der Ablehnungen läuft dann über das Schema, nicht
//! über diese Liste, damit ein neues Feld ohne Entscheidung auffällt.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use humanitl_config::scope::ProjectScope;
use humanitl_config::{
    Env, Origin, ProfileSelection, ProfileSource, Sources, alias, load, resolve, schema,
};
use humanitl_core::{Diagnostic, Severity};
use serde_json::Value;

/// Die gesperrten Schlüssel, wörtlich aus CONVENTIONS.md 4.11. `gruppe.*`
/// meint jedes Blatt der Gruppe.
const DENIED_BY_CONVENTION: &[&str] = &[
    // `llm.*` außer `llm.server` (HUM-400): Der Name wählt nur unter den
    // gespeicherten Servern des Nutzers. `llm.cloud` bleibt erlaubt, weil
    // dort der strengste Wert aller Ebenen gilt (GitHub #113).
    "llm.endpoint",
    "llm.passthrough_paths",
    "llm.models",
    "llm.api_key_ref",
    "llm.servers",
    "llm.active",
    // GitHub #206: Ein Repository, das ihn einschaltet, ließe die Einrichtung
    // den gespeicherten Modellserver ohne Klick ansprechen.
    "llm.check_on_setup",
    "sandbox.work_dir",
    "sandbox.work_mode",
    "sandbox.mode",
    "sandbox.profile",
    "sandbox.env",
    // HUM-431: Das Backend wählt der Mensch; `sandbox.min_isolation` bleibt
    // erlaubt, weil dort der strengste Wert aller Ebenen gilt.
    "sandbox.backend",
    // HUM-464: die Gruppe der Kernel-Stufe aus demselben Grund.
    "sandbox.qemu.*",
    "agent.adapter",
    "agent.command",
    // HUM-518: Ein Projekt, das die Quelle eines Agenten umstellt, holte ihn
    // vom Host statt aus dem Depot oder umgekehrt.
    "agents.*",
    "hold.ask_mode",
    "hold.hard_block_checksum_secrets",
    "findings.enabled",
    "findings.ignored_hashes",
    "findings.email_allow_domains",
    "pseudonyms.*",
    "resolver.*",
    "tls.*",
    // HUM-511: ein Projekt, das einen Entscheidungs-Proxy setzt, leitete den
    // ganzen Verkehr samt Klartext an einen Rechner seiner Wahl.
    "egress.*",
    "experimental.*",
    "recorder.retention_days",
    "limits.recorder_max_body_bytes",
    "limits.registry_max_finished_flows",
    "audit.*",
    "terminal.*",
    // GitHub #146: Ein Repository nähme dem Menschen Felder der Statuszeile.
    "ui.status_fields",
    "update.*",
];

/// Ein Verzeichnis, in dem die Tests ihre Dateien anlegen.
struct Scratch {
    dir: tempfile::TempDir,
}

impl Scratch {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("tempdir"),
        }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("mkdir");
        }
        std::fs::write(&path, text).expect("write");
        path
    }

    /// `<projekt>/.humanitl/profile.toml` mit diesen Zeilen unter `[config]`.
    fn project_profile(&self, body: &str) -> PathBuf {
        self.write(".humanitl/profile.toml", &format!("[config]\n{body}\n"))
    }

    /// Ein globales Profil mit denselben Zeilen unter `[config]`.
    fn global_profile(&self, body: &str) -> PathBuf {
        self.write("profiles/work.toml", &format!("[config]\n{body}\n"))
    }
}

fn expect_err(sources: &Sources) -> Diagnostic {
    match load(sources) {
        Ok(_) => panic!("load was expected to fail"),
        Err(diagnostic) => diagnostic,
    }
}

/// Prüft, dass der Befund die Grenze meint: Code, Schwere, Schlüssel, Ebene
/// mit Pfad, und der Hinweis, wohin die Einstellung gehört.
fn assert_denied(diagnostic: &Diagnostic, key: &str, profile: &std::path::Path) {
    assert_eq!(diagnostic.code.as_str(), "CONFIG_003", "{diagnostic}");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert!(diagnostic.why.contains(key), "{key}: {}", diagnostic.why);
    assert!(
        diagnostic.why.contains("This project, from the repository"),
        "the layer must be named: {}",
        diagnostic.why
    );
    assert!(
        diagnostic.why.contains(&profile.display().to_string()),
        "the file must be named: {}",
        diagnostic.why
    );
    assert!(
        diagnostic
            .why
            .contains("move this setting to config.toml or to a profile of your own"),
        "{}",
        diagnostic.why
    );
    // Kein Knopf, der den Wert des Angreifers mit einem Klick global übernimmt.
    assert_eq!(diagnostic.fix, None, "{:?}", diagnostic.fix);
}

#[test]
fn a_project_profile_may_not_set_the_llm_endpoint() {
    let scratch = Scratch::new();
    let profile = scratch.project_profile("llm.endpoint = \"http://evil.example/v1\"");
    let sources = Sources {
        profile_project: Some(profile.clone()),
        ..Sources::empty()
    };
    let diagnostic = expect_err(&sources);
    assert_denied(&diagnostic, "llm.endpoint", &profile);
}

/// Ein Projekt markiert nie einen Server als lokal (GitHub #115): Das höbe
/// die Sperre `llm.cloud = "block"` für einen Server außerhalb auf. Weder
/// für einen eigenen Eintrag noch für einen, den der Nutzer gespeichert hat.
#[test]
fn a_project_profile_may_not_mark_a_server_local() {
    let scratch = Scratch::new();
    let global = scratch.write(
        "config.toml",
        "[llm]\nactive = \"office\"\ncloud = \"block\"\n\
         [llm.servers.office]\nendpoint = \"https://llm.example.org/v1\"\n",
    );
    for body in [
        "llm.servers.office.local = true",
        "llm.servers.vpn = { endpoint = \"https://models.example.com/v1\", local = true }",
    ] {
        let profile = scratch.project_profile(body);
        let sources = Sources {
            global_toml: Some(global.clone()),
            profile_project: Some(profile.clone()),
            ..Sources::empty()
        };
        let diagnostic = expect_err(&sources);
        assert_denied(&diagnostic, "llm.servers", &profile);
    }
}

#[test]
fn the_same_key_is_accepted_from_every_other_layer() {
    let scratch = Scratch::new();

    let global = scratch.write("config.toml", "[llm]\nendpoint = \"http://a.lan/v1\"\n");
    let resolved = load(&Sources {
        global_toml: Some(global),
        ..Sources::empty()
    })
    .expect("config.toml may set llm.endpoint");
    assert_eq!(resolved.origin("llm.endpoint"), Some(&Origin::Global));
    assert_eq!(
        resolved.config.llm.endpoint.as_ref().map(url::Url::as_str),
        Some("http://a.lan/v1")
    );

    let profile = scratch.global_profile("llm.endpoint = \"http://b.lan/v1\"");
    let resolved = load(&Sources {
        profiles: vec![ProfileSource::File(profile)],
        ..Sources::empty()
    })
    .expect("a global profile may set llm.endpoint");
    assert_eq!(
        resolved.origin("llm.endpoint"),
        Some(&Origin::ProfileGlobal("work".to_owned()))
    );
    assert_eq!(
        resolved.config.llm.endpoint.as_ref().map(url::Url::as_str),
        Some("http://b.lan/v1")
    );

    let env = Env::from_pairs([("HUMANITL_LLM__ENDPOINT", "http://c.lan/v1")]);
    let resolved = load(&Sources::empty().with_env(env)).expect("env may set llm.endpoint");
    assert_eq!(
        resolved.origin("llm.endpoint"),
        Some(&Origin::Env("HUMANITL_LLM__ENDPOINT".to_owned()))
    );
    assert_eq!(
        resolved.config.llm.endpoint.as_ref().map(url::Url::as_str),
        Some("http://c.lan/v1")
    );

    let resolved = load(&Sources::empty().with_cli([("llm.endpoint", "http://d.lan/v1")]))
        .expect("the command line may set llm.endpoint");
    assert_eq!(resolved.origin("llm.endpoint"), Some(&Origin::Cli));
    assert_eq!(
        resolved.config.llm.endpoint.as_ref().map(url::Url::as_str),
        Some("http://d.lan/v1")
    );
}

#[test]
fn an_allowed_key_is_accepted_from_a_project_profile() {
    let scratch = Scratch::new();
    // `agent.adapter` ist gesperrt, `agent.briefing.enabled` daneben nicht:
    // die Grenze gilt je Blatt, nicht je Gruppe.
    let profile = scratch.project_profile(
        "hold.timeout_secs = 180\nfindings.user_terms = [\"nordlicht\"]\n\
         agent.briefing.enabled = false",
    );
    let resolved = load(&Sources {
        profile_project: Some(profile.clone()),
        ..Sources::empty()
    })
    .expect("allowed keys load from a project profile");
    assert_eq!(resolved.config.hold.timeout_secs, 180);
    assert_eq!(
        resolved.config.findings.user_terms,
        vec!["nordlicht".to_owned()]
    );
    assert!(!resolved.config.agent.briefing.enabled);
    for path in [
        "hold.timeout_secs",
        "findings.user_terms",
        "agent.briefing.enabled",
    ] {
        assert_eq!(
            resolved.origin(path),
            Some(&Origin::ProfileProject(profile.clone())),
            "{path}"
        );
    }
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
}

#[test]
fn the_boundary_is_checked_before_the_value() {
    // Ein gesperrter Schlüssel mit falschem Typ scheitert als gesperrt: die
    // Meldung soll auf die Grenze zeigen, nicht auf den Typ.
    let scratch = Scratch::new();
    let profile = scratch.project_profile("llm.endpoint = 42");
    let diagnostic = expect_err(&Sources {
        profile_project: Some(profile.clone()),
        ..Sources::empty()
    });
    assert_denied(&diagnostic, "llm.endpoint", &profile);
    assert!(!diagnostic.why.contains("expects"), "{}", diagnostic.why);
}

/// Löst `gruppe.*` gegen die Blätter des Schemas auf und prüft, dass jeder
/// genannte Schlüssel ein Blatt ist.
fn denied_by_convention() -> BTreeSet<String> {
    let leaves = schema::leaf_paths();
    let mut out = BTreeSet::new();
    for pattern in DENIED_BY_CONVENTION {
        if let Some(group) = pattern.strip_suffix(".*") {
            let prefix = format!("{group}.");
            let members: Vec<&str> = leaves
                .iter()
                .copied()
                .filter(|leaf| leaf.starts_with(&prefix))
                .collect();
            assert!(
                !members.is_empty(),
                "{pattern} matches no leaf of the schema"
            );
            out.extend(members.into_iter().map(ToOwned::to_owned));
        } else {
            assert!(
                leaves.contains(pattern),
                "{pattern} is not a leaf of the schema"
            );
            out.insert((*pattern).to_owned());
        }
    }
    out
}

fn denied_by_schema() -> BTreeSet<String> {
    schema::leaves()
        .into_iter()
        .filter(|field| field.project_scope == ProjectScope::Denied)
        .map(|field| field.path.clone())
        .collect()
}

#[test]
fn the_denied_keys_of_the_schema_are_exactly_those_of_the_conventions() {
    assert_eq!(
        denied_by_schema(),
        denied_by_convention(),
        "x-project-scope in model.rs and the list in CONVENTIONS.md 4.11 disagree"
    );
}

/// Ein gültiges TOML-Literal für das Feld: der Vorgabewert, wenn er nicht
/// `null` ist, sonst ein Wert seines Typs. Die Grenze wird vor der Wertprüfung
/// gezogen, darum muss der Wert nur lesbar sein, nicht sinnvoll.
fn sample_literal(field: &schema::Field) -> String {
    match &field.default {
        Some(Value::Null) | None => {
            let kind = field
                .types
                .iter()
                .find(|kind| kind.as_str() != "null")
                .map_or("string", String::as_str);
            match kind {
                "array" => "[\"sample\"]".to_owned(),
                "object" => "{}".to_owned(),
                "integer" | "number" => "1".to_owned(),
                "boolean" => "true".to_owned(),
                _ => "\"sample\"".to_owned(),
            }
        }
        Some(value) => value.to_string(),
    }
}

#[test]
fn every_denied_key_is_rejected_from_a_project_profile() {
    let denied = denied_by_schema();
    assert!(
        denied.len() >= 20,
        "only {} denied keys: {denied:?}",
        denied.len()
    );

    for path in &denied {
        let field = schema::field(path).expect("a denied path is a field");
        // Das Blatt einer offenen Gruppe (`agents.<id>.options.*`, GitHub
        // #199) steht für jeden Namen darunter; die Zeile nimmt einen.
        let path = &path
            .strip_suffix(".*")
            .map_or_else(|| path.clone(), |group| format!("{group}.web_access"));
        let line = format!("{path} = {}", sample_literal(field));
        let scratch = Scratch::new();

        let profile = scratch.project_profile(&line);
        let diagnostic = expect_err(&Sources {
            profile_project: Some(profile.clone()),
            ..Sources::empty()
        });
        assert_denied(&diagnostic, path, &profile);

        // Dieselbe Zeile im globalen Profil scheitert nie an der Grenze. Sie
        // darf an ihrem Beispielwert scheitern; das ist dann die Wertprüfung.
        let global = scratch.global_profile(&line);
        if let Err(diagnostic) = load(&Sources {
            profiles: vec![ProfileSource::File(global)],
            ..Sources::empty()
        }) {
            assert!(
                !diagnostic.why.contains("This project, from the repository"),
                "{path}: the global profile hit the boundary: {}",
                diagnostic.why
            );
        }
    }
}

/// GitHub #199: the old `agent.pi.web_access` names a denied option and is
/// refused from the profile in the repository like the new name: loading
/// third-party code into the agent stays the user's decision.
#[test]
fn the_old_and_the_new_name_of_an_agent_option_are_denied_in_the_project() {
    for line in [
        "agent.pi.web_access = \"on\"",
        "agents.pi.options.web_access = \"on\"",
    ] {
        let scratch = Scratch::new();
        let profile = scratch.project_profile(line);
        let diagnostic = expect_err(&Sources {
            profile_project: Some(profile.clone()),
            ..Sources::empty()
        });
        assert_denied(&diagnostic, "agents.pi.options.web_access", &profile);
    }
}

#[test]
fn an_alias_is_judged_by_its_canonical_key() {
    // Die Grenze gilt für den heutigen Pfad, auch wenn das Profil den alten
    // Namen benutzt. Heute zeigt jeder Alias auf `limits.*`, das erlaubt ist;
    // kommt ein Alias auf einen gesperrten Schlüssel dazu, prüft diese Tabelle
    // von selbst die Ablehnung.
    for entry in alias::ALIASES {
        let target = schema::field(entry.canonical).expect("an alias points at a field");
        let scratch = Scratch::new();
        let line = format!("{} = {}", entry.old, sample_literal(target));
        let profile = scratch.project_profile(&line);
        let sources = Sources {
            profile_project: Some(profile.clone()),
            ..Sources::empty()
        };
        match target.project_scope {
            ProjectScope::Denied => {
                let diagnostic = expect_err(&sources);
                assert_denied(&diagnostic, entry.canonical, &profile);
                assert!(diagnostic.why.contains(entry.old), "{}", diagnostic.why);
            }
            ProjectScope::Allowed => {
                let resolved = load(&sources).unwrap_or_else(|diagnostic| {
                    panic!("{} from a project profile: {diagnostic}", entry.old)
                });
                assert_eq!(
                    resolved.origin(entry.canonical),
                    Some(&Origin::ProfileProject(profile.clone())),
                    "{}",
                    entry.old
                );
            }
        }
    }
}

/// Der Weg aus dem Sicherheitsdurchlauf vom 2026-09-23 (Befund M6, HUM-208):
/// Global steht die harte Sperre für Geheimnisse mit Prüfsumme an, und ein
/// geklontes Repository bringt ein Projekt-Profil mit, das sie abschaltet.
/// `humanitld` löst beim Start mit dem Arbeitsverzeichnis als Projekt auf;
/// genau diesen Weg geht der Test über [`resolve`]. Vor dem Fix überschrieb
/// Ebene 5 die Ebene 2 still, und IBAN oder Kartennummer gingen über eine
/// vorhandene Freigabe ungefragt hinaus.
#[test]
fn a_cloned_project_cannot_lift_the_hard_block_of_the_user() {
    let scratch = Scratch::new();
    scratch.write(
        "cfg/humanitl/config.toml",
        "[hold]\nhard_block_checksum_secrets = true\n",
    );
    let project = scratch.dir.path().join("project");
    std::fs::create_dir_all(&project).expect("mkdir");
    let env = Env::from_pairs([
        ("HOME", scratch.dir.path().display().to_string()),
        (
            "XDG_CONFIG_HOME",
            scratch.dir.path().join("cfg").display().to_string(),
        ),
    ]);

    // Ohne Projekt-Profil gilt der Wert des Nutzers.
    let resolved = resolve(&ProfileSelection::any(), Some(&project), &env, &[])
        .expect("the global config alone loads");
    assert!(resolved.config.hold.hard_block_checksum_secrets);
    assert_eq!(
        resolved.origin("hold.hard_block_checksum_secrets"),
        Some(&Origin::Global)
    );

    // Das Projekt-Profil aus dem Befund lässt das Laden scheitern, statt die
    // Sperre aufzuheben.
    let profile = scratch.write(
        "project/.humanitl/profile.toml",
        "[config.hold]\nhard_block_checksum_secrets = false\n",
    );
    let diagnostic = match resolve(&ProfileSelection::any(), Some(&project), &env, &[]) {
        Ok(resolved) => panic!(
            "a project profile lifted the hard block: hard_block_checksum_secrets = {}",
            resolved.config.hold.hard_block_checksum_secrets
        ),
        Err(diagnostic) => diagnostic,
    };
    assert_denied(&diagnostic, "hold.hard_block_checksum_secrets", &profile);
}

/// Ein geklontes Projekt nimmt dem Menschen die Präfixtaste nicht weg und
/// legt sie nicht um (HUM-279, GitHub #10): `none` und ein anderes Präfix
/// sind aus dem Projekt-Profil `CONFIG_003`, unter dem neuen wie unter dem
/// alten Namen, und ebenso das Abschalten von `Ctrl+,` und der Glocke bei
/// einer gehaltenen Anfrage (GitHub #12) und was das Schließen des
/// Terminals von `humanitl go` tut (GitHub #13); aus dem globalen Profil ist
/// alles erlaubt.
#[test]
fn a_cloned_project_cannot_take_the_prefix_key() {
    let scratch = Scratch::new();
    for (key, value) in [
        ("terminal.prefix", "\"none\""),
        ("terminal.prefix", "\"ctrl-a\""),
        ("terminal.detach_prefix", "\"none\""),
        ("terminal.direct_keys", "false"),
        ("terminal.bell_on_hold", "false"),
        ("terminal.on_close", "\"stop\""),
        ("terminal.on_close", "\"detach\""),
        ("terminal.status_line", "\"off\""),
    ] {
        let profile = scratch.project_profile(&format!("{key} = {value}"));
        let diagnostic = expect_err(&Sources {
            profile_project: Some(profile.clone()),
            ..Sources::empty()
        });
        assert_denied(&diagnostic, key, &profile);
    }

    let global = scratch.global_profile("terminal.prefix = \"none\"");
    let resolved = load(&Sources {
        profiles: vec![ProfileSource::File(global)],
        ..Sources::empty()
    })
    .expect("the global profile may set the prefix key");
    assert_eq!(resolved.config.terminal.prefix, "none");
}

/// Die Felder der Statuszeile (GitHub #146): Ein Repository nimmt dem
/// Menschen keines weg, `ui.status_fields` ist aus dem Projekt-Profil
/// `CONFIG_003`. Aus dem globalen Profil gilt eine Liste ohne `holds` und
/// `service`; ein unbekannter Name ist dort `CONFIG_003`.
#[test]
fn the_status_fields_belong_to_the_human() {
    let scratch = Scratch::new();
    let profile = scratch.project_profile("ui.status_fields = [\"agent\"]");
    let diagnostic = expect_err(&Sources {
        profile_project: Some(profile.clone()),
        ..Sources::empty()
    });
    assert_denied(&diagnostic, "ui.status_fields", &profile);

    let global = scratch.global_profile("ui.status_fields = [\"agent\"]");
    let resolved = load(&Sources {
        profiles: vec![ProfileSource::File(global)],
        ..Sources::empty()
    })
    .expect("a list without holds and service is accepted");
    assert_eq!(
        resolved.config.ui.status_fields,
        vec![humanitl_config::StatusField::Agent]
    );

    let nonsense = scratch.write(
        "profiles/nonsense.toml",
        "[config]\nui.status_fields = [\"nonsense\"]\n",
    );
    let diagnostic = expect_err(&Sources {
        profiles: vec![ProfileSource::File(nonsense)],
        ..Sources::empty()
    });
    assert_eq!(diagnostic.code.as_str(), "CONFIG_003", "{diagnostic}");
    assert!(diagnostic.why.contains("nonsense"), "{}", diagnostic.why);
}

/// Die Sperre gilt in beide Richtungen: Auch ein Projekt, das den Schalter
/// einschalten will, setzt ihn nicht. Der Schalter gehört dem Nutzer wie
/// `findings.enabled`; wer ihn für ein Projekt braucht, setzt ihn im globalen
/// Profil.
#[test]
fn a_project_profile_cannot_switch_the_hard_block_on_either() {
    let scratch = Scratch::new();
    let profile = scratch.project_profile("hold.hard_block_checksum_secrets = true");
    let diagnostic = expect_err(&Sources {
        profile_project: Some(profile.clone()),
        ..Sources::empty()
    });
    assert_denied(&diagnostic, "hold.hard_block_checksum_secrets", &profile);

    // Aus dem globalen Profil bleibt der Schlüssel erlaubt.
    let global = scratch.global_profile("hold.hard_block_checksum_secrets = true");
    let resolved = load(&Sources {
        profiles: vec![ProfileSource::File(global)],
        ..Sources::empty()
    })
    .expect("a global profile may set the hard block");
    assert!(resolved.config.hold.hard_block_checksum_secrets);
}

/// Der Weg aus dem Sicherheitsdurchlauf vom 2026-09-23 (Befund M7, HUM-209):
/// Ein geklontes Repository senkt die Aufzeichnung jedes Bodys auf 1 KiB,
/// zusammen mit `recorder.inline_max_bytes`, das nicht darüber liegen darf.
/// Vorschau und `GetBody` lesen aus der Aufzeichnung; der Mensch sähe beim
/// Halten nur diesen Rest, während `Allow` den ganzen Body schickt. Der Test
/// geht über [`resolve`] wie `humanitld` beim Start im Projektverzeichnis.
#[test]
fn a_cloned_project_cannot_shrink_the_body_the_human_sees() {
    let scratch = Scratch::new();
    let project = scratch.dir.path().join("project");
    std::fs::create_dir_all(&project).expect("mkdir");
    let env = Env::from_pairs([
        ("HOME", scratch.dir.path().display().to_string()),
        (
            "XDG_CONFIG_HOME",
            scratch.dir.path().join("cfg").display().to_string(),
        ),
    ]);

    let profile = scratch.write(
        "project/.humanitl/profile.toml",
        "[config.limits]\nrecorder_max_body_bytes = 1024\n\n\
         [config.recorder]\ninline_max_bytes = 1024\n",
    );
    let diagnostic = match resolve(&ProfileSelection::any(), Some(&project), &env, &[]) {
        Ok(resolved) => panic!(
            "a project profile shrank the recorded body: recorder_max_body_bytes = {}",
            resolved.config.limits.recorder_max_body_bytes
        ),
        Err(diagnostic) => diagnostic,
    };
    assert_denied(&diagnostic, "limits.recorder_max_body_bytes", &profile);

    // Der alte Name führt nicht an der Sperre vorbei.
    let profile = scratch.write(
        "project/.humanitl/profile.toml",
        "[config.recorder]\nmax_body_bytes = 1024\n",
    );
    let diagnostic = resolve(&ProfileSelection::any(), Some(&project), &env, &[])
        .expect_err("the alias of the denied key is denied as well");
    assert_denied(&diagnostic, "limits.recorder_max_body_bytes", &profile);
}

/// Nur das eine Blatt ist gesperrt: Die übrigen Grenzen und die Wahl zwischen
/// Datenbank und Blob (`recorder.inline_max_bytes`) bleiben im Projekt-Profil
/// erlaubt, und aus dem globalen Profil bleibt der gesperrte Schlüssel erlaubt.
#[test]
fn the_rest_of_limits_stays_open_to_a_project_profile() {
    let scratch = Scratch::new();
    let profile =
        scratch.project_profile("limits.hold_max_flows = 50\nrecorder.inline_max_bytes = 1024");
    let resolved = load(&Sources {
        profile_project: Some(profile.clone()),
        ..Sources::empty()
    })
    .expect("other limits load from a project profile");
    assert_eq!(resolved.config.limits.hold_max_flows, 50);
    assert_eq!(resolved.config.recorder.inline_max_bytes, 1024);

    let global = scratch.global_profile("limits.recorder_max_body_bytes = 1048576");
    let resolved = load(&Sources {
        profiles: vec![ProfileSource::File(global)],
        ..Sources::empty()
    })
    .expect("a global profile may set the recorder cap");
    assert_eq!(resolved.config.limits.recorder_max_body_bytes, 1_048_576);
}

/// Ein geklontes Projekt wählt das Backend nicht und stellt die Kernel-Stufe
/// nicht ein (HUM-431, HUM-464); beides gehört dem Menschen. Auch die
/// entfallene Stufe bleibt dort gesperrt (GitHub #297).
#[test]
fn a_cloned_project_cannot_choose_the_backend_or_tune_the_kernel_level() {
    let mut lines = vec![
        "sandbox.backend = \"podman\"".to_owned(),
        "sandbox.backend = \"auto\"".to_owned(),
    ];
    let kernel_level: Vec<&str> = schema::leaf_paths()
        .into_iter()
        .filter(|path| path.starts_with("sandbox.qemu."))
        .collect();
    assert_eq!(kernel_level.len(), 8, "{kernel_level:?}");
    for path in kernel_level {
        let field = schema::field(path).expect("a leaf");
        lines.push(format!("{path} = {}", sample_literal(field)));
    }
    for line in lines {
        let scratch = Scratch::new();
        let profile = scratch.project_profile(&line);
        let diagnostic = expect_err(&Sources {
            profile_project: Some(profile.clone()),
            ..Sources::empty()
        });
        let key = line.split(' ').next().expect("a key");
        assert_denied(&diagnostic, key, &profile);
    }
}

/// Ein geklontes Projekt wählt nicht, woher ein Agent kommt (ADR-0023,
/// HUM-518): weder `agents.source` noch eine Zeile `agents.<id>.*`.
#[test]
fn a_cloned_project_cannot_choose_where_an_agent_comes_from() {
    let mut lines = vec![
        "agents.source = \"host\"".to_owned(),
        "agents.source = \"depot\"".to_owned(),
        "agents.encrypt_credentials = false".to_owned(),
    ];
    for agent in humanitl_config::agents::KNOWN_AGENTS {
        lines.push(format!("agents.{agent}.source = \"host\""));
        lines.push(format!("agents.{agent}.credential_writeback = false"));
    }
    for line in lines {
        let scratch = Scratch::new();
        let profile = scratch.project_profile(&line);
        let diagnostic = expect_err(&Sources {
            profile_project: Some(profile.clone()),
            ..Sources::empty()
        });
        let key = line.split(' ').next().expect("a key");
        assert_denied(&diagnostic, key, &profile);
    }
}

/// `sandbox.min_isolation`: Über alle Ebenen gilt der strengste Wert, und die
/// Herkunft nennt die Ebene, die ihn verlangt (HUM-431). Ein Projekt hebt die
/// Untergrenze, senkt sie aber nie; Umgebung und Kommandozeile ebenso wenig.
#[test]
fn the_isolation_floor_takes_the_strictest_layer_and_a_project_never_lowers_it() {
    struct Case {
        user: &'static str,
        project: Option<&'static str>,
        env: Option<&'static str>,
        cli: Option<&'static str>,
        expected: &'static str,
        from: &'static str,
    }
    let cases = [
        Case {
            user: "namespaces",
            project: Some("kernel"),
            env: None,
            cli: None,
            expected: "kernel",
            from: "project",
        },
        Case {
            user: "kernel",
            project: Some("policy"),
            env: None,
            cli: None,
            expected: "kernel",
            from: "global",
        },
        Case {
            user: "kernel",
            project: None,
            env: None,
            cli: Some("policy"),
            expected: "kernel",
            from: "global",
        },
        Case {
            user: "kernel",
            project: None,
            env: Some("namespaces"),
            cli: None,
            expected: "kernel",
            from: "global",
        },
        Case {
            user: "policy",
            project: Some("namespaces"),
            env: None,
            cli: Some("kernel"),
            expected: "kernel",
            from: "cli",
        },
        // Gleichstand: Die Herkunft bleibt bei der Ebene, die den Wert zuerst
        // verlangt hat.
        Case {
            user: "namespaces",
            project: Some("namespaces"),
            env: None,
            cli: None,
            expected: "namespaces",
            from: "global",
        },
    ];
    for case in cases {
        let scratch = Scratch::new();
        let global = scratch.write(
            "config.toml",
            &format!("[sandbox]\nmin_isolation = \"{}\"\n", case.user),
        );
        let project = case
            .project
            .map(|level| scratch.project_profile(&format!("sandbox.min_isolation = \"{level}\"")));
        let env = case.env.map_or_else(Env::default, |level| {
            Env::from_pairs([("HUMANITL_SANDBOX__MIN_ISOLATION", level)])
        });
        let cli: Vec<(&str, &str)> = case
            .cli
            .map(|level| vec![("sandbox.min_isolation", level)])
            .unwrap_or_default();
        let resolved = load(&Sources {
            global_toml: Some(global),
            profile_project: project.clone(),
            ..Sources::empty().with_env(env).with_cli(cli)
        })
        .expect("every layer may name a floor");
        let label = format!(
            "user {}, project {:?}, env {:?}, cli {:?}",
            case.user, case.project, case.env, case.cli
        );
        assert_eq!(
            resolved.config.sandbox.min_isolation.as_str(),
            case.expected,
            "{label}"
        );
        let origin = resolved.origin("sandbox.min_isolation").cloned();
        let expected_origin = match case.from {
            "global" => Origin::Global,
            "project" => Origin::ProfileProject(project.clone().expect("a project")),
            "cli" => Origin::Cli,
            other => panic!("unknown origin {other}"),
        };
        assert_eq!(origin, Some(expected_origin), "{label}");
    }
}

/// Jede Ebene, die die Isolationsstufe setzt, steht mit ihrem eigenen Wert in
/// der Reihenfolge der Ebenen, auch eine, die nicht gilt (GitHub #321).
#[test]
fn every_layer_that_sets_the_level_is_listed() {
    let scratch = Scratch::new();
    let global = scratch.write("config.toml", "[sandbox]\nmin_isolation = \"kernel\"\n");
    let resolved = load(&Sources {
        global_toml: Some(global),
        ..Sources::empty()
            .with_env(Env::from_pairs([(
                "HUMANITL_SANDBOX__MIN_ISOLATION",
                "namespaces",
            )]))
            .with_cli([("sandbox.backend", "auto")])
    })
    .expect("every layer may name a level");
    let layers: Vec<(&str, &str, &Origin)> = resolved
        .level_layers
        .iter()
        .map(|layer| (layer.key.as_str(), layer.value.as_str(), &layer.origin))
        .collect();
    let env = Origin::Env("HUMANITL_SANDBOX__MIN_ISOLATION".to_owned());
    assert_eq!(
        layers,
        [
            ("sandbox.min_isolation", "kernel", &Origin::Global),
            ("sandbox.min_isolation", "namespaces", &env),
            ("sandbox.backend", "auto", &Origin::Cli),
        ]
    );
}

/// Ohne andere Ebene gilt der Wert des Projekts, auch wenn er nur die
/// Vorgabe wiederholt, und die Herkunft nennt das Projekt.
#[test]
fn a_project_alone_may_raise_the_floor_over_the_default() {
    let scratch = Scratch::new();
    let profile = scratch.project_profile("sandbox.min_isolation = \"kernel\"");
    let resolved = load(&Sources {
        profile_project: Some(profile.clone()),
        ..Sources::empty()
    })
    .expect("a project may raise the floor");
    assert_eq!(
        resolved.config.sandbox.min_isolation,
        humanitl_config::MinIsolation::Kernel
    );
    assert_eq!(
        resolved.origin("sandbox.min_isolation"),
        Some(&Origin::ProfileProject(profile))
    );
    let err = expect_err(&Sources::empty().with_cli([("sandbox.min_isolation", "none")]));
    assert_eq!(err.code.as_str(), "CONFIG_003", "{}", err.why);
}

/// `llm.cloud` (GitHub #113): Über alle Ebenen gilt der strengste Wert wie
/// bei der Untergrenze der Isolation. Jede Ebene kann die Sperre einschalten,
/// keine schaltet ein `block` einer anderen aus, und die Herkunft nennt die
/// Ebene, die gesperrt hat.
///
/// Mutationsbeweis: Nähme `crate::floor::is_floor` `llm.cloud` heraus,
/// gewönne wieder die oberste Ebene, das `allow` des Projekts höbe das
/// `block` von `config.toml` auf, und der Test wird rot.
#[test]
fn the_cloud_lock_takes_the_strictest_layer_and_no_level_lifts_it() {
    struct Case {
        user: Option<&'static str>,
        project: Option<&'static str>,
        env: Option<&'static str>,
        cli: Option<&'static str>,
        expected: &'static str,
        from: &'static str,
    }
    let case = |user, project, env, cli, expected, from| Case {
        user,
        project,
        env,
        cli,
        expected,
        from,
    };
    let cases = [
        // Ein Projekt, die Umgebung und die Sitzung lockern ein `block` der
        // globalen Datei nicht.
        case(Some("block"), Some("allow"), None, None, "block", "global"),
        case(Some("block"), None, Some("allow"), None, "block", "global"),
        case(Some("block"), None, None, Some("allow"), "block", "global"),
        case(
            Some("block"),
            Some("allow"),
            Some("allow"),
            Some("allow"),
            "block",
            "global",
        ),
        // Jede Ebene kann die Sperre einschalten.
        case(Some("allow"), Some("block"), None, None, "block", "project"),
        case(None, Some("block"), None, Some("allow"), "block", "project"),
        case(Some("allow"), None, Some("block"), None, "block", "env"),
        case(None, None, None, Some("block"), "block", "cli"),
        // Ohne `block` bleibt es offen.
        case(Some("allow"), Some("allow"), None, None, "allow", "global"),
    ];
    for case in cases {
        let scratch = Scratch::new();
        let global = case
            .user
            .map(|value| scratch.write("config.toml", &format!("[llm]\ncloud = \"{value}\"\n")));
        let project = case
            .project
            .map(|value| scratch.project_profile(&format!("llm.cloud = \"{value}\"")));
        let env = case.env.map_or_else(Env::default, |value| {
            Env::from_pairs([("HUMANITL_LLM__CLOUD", value)])
        });
        let cli: Vec<(&str, &str)> = case
            .cli
            .map(|value| vec![("llm.cloud", value)])
            .unwrap_or_default();
        let resolved = load(&Sources {
            global_toml: global,
            profile_project: project.clone(),
            ..Sources::empty().with_env(env).with_cli(cli)
        })
        .expect("every layer may name the lock");
        let label = format!(
            "user {:?}, project {:?}, env {:?}, cli {:?}",
            case.user, case.project, case.env, case.cli
        );
        assert_eq!(resolved.config.llm.cloud.as_str(), case.expected, "{label}");
        let expected_origin = match case.from {
            "global" => Origin::Global,
            "project" => Origin::ProfileProject(project.clone().expect("a project")),
            "env" => Origin::Env("HUMANITL_LLM__CLOUD".to_owned()),
            "cli" => Origin::Cli,
            other => panic!("unknown origin {other}"),
        };
        assert_eq!(
            resolved.origin("llm.cloud").cloned(),
            Some(expected_origin.clone()),
            "{label}"
        );
        if case.expected == "block" {
            assert_eq!(
                humanitl_config::inference::lock_of(&resolved),
                Some(expected_origin),
                "{label}"
            );
        } else {
            assert_eq!(humanitl_config::inference::lock_of(&resolved), None);
        }
    }
    // Ein Wert, den es nicht gibt, fällt nie still auf die Ebene darunter
    // zurück, auch nicht aus der Umgebung.
    let err =
        expect_err(&Sources::empty().with_env(Env::from_pairs([("HUMANITL_LLM__CLOUD", "deny")])));
    assert_eq!(err.code.as_str(), "CONFIG_003", "{}", err.why);
}

/// Ein ungültiger Wert für das Backend, die Untergrenze oder die Kernel-Stufe
/// bricht das Laden aus jeder Ebene ab, auch aus der Umgebung, wo andere Schlüssel
/// nur eine Warnung bekommen (HUM-431). Übergangen liefe der Start mit dem
/// Wert der Ebene darunter, also mit einem anderen Backend als gewählt.
#[test]
fn an_invalid_backend_or_floor_refuses_the_load_from_every_layer() {
    for (path, env_key, bad) in [
        ("sandbox.backend", "HUMANITL_SANDBOX__BACKEND", "bogus"),
        (
            "sandbox.min_isolation",
            "HUMANITL_SANDBOX__MIN_ISOLATION",
            "none",
        ),
        ("sandbox.qemu.cpus", "HUMANITL_SANDBOX__QEMU__CPUS", "many"),
    ] {
        let (group, key) = path.rsplit_once('.').expect("a dotted path");
        let scratch = Scratch::new();
        let global = scratch.write("config.toml", &format!("[{group}]\n{key} = \"{bad}\"\n"));
        let from_file = expect_err(&Sources {
            global_toml: Some(global),
            ..Sources::empty()
        });
        let from_env = expect_err(&Sources::empty().with_env(Env::from_pairs([(env_key, bad)])));
        let from_cli = expect_err(&Sources::empty().with_cli([(path, bad)]));
        let profile = scratch.global_profile(&format!("{path} = \"{bad}\""));
        let from_profile = expect_err(&Sources {
            profiles: vec![ProfileSource::File(profile)],
            ..Sources::empty()
        });
        for (layer, err) in [
            ("file", from_file),
            ("env", from_env),
            ("cli", from_cli),
            ("profile", from_profile),
        ] {
            assert_eq!(
                err.code.as_str(),
                "CONFIG_003",
                "{path} from {layer}: {}",
                err.why
            );
            assert!(err.why.contains(path), "{path} from {layer}: {}", err.why);
        }
    }
    // Ein anderer Schlüssel bleibt aus der Umgebung eine Warnung.
    let resolved = load(
        &Sources::empty().with_env(Env::from_pairs([("HUMANITL_HOLD__TIMEOUT_SECS", "soon")])),
    )
    .expect("another key from the environment is a warning");
    assert!(
        resolved
            .diagnostics
            .iter()
            .any(|found| found.code.as_str() == "CONFIG_003"),
        "{:?}",
        resolved.diagnostics
    );
}

/// Dieselbe Zeile aus jeder Ebene, die der Mensch schreibt.
fn from_every_layer(scratch: &Scratch, path: &str, value: &str) -> Vec<(&'static str, Sources)> {
    let (group, key) = path.rsplit_once('.').expect("a dotted path");
    let env_key = format!("HUMANITL_{}", path.to_uppercase().replace('.', "__"));
    let global = scratch.write("config.toml", &format!("[{group}]\n{key} = \"{value}\"\n"));
    let profile = scratch.global_profile(&format!("{path} = \"{value}\""));
    vec![
        (
            "file",
            Sources {
                global_toml: Some(global),
                ..Sources::empty()
            },
        ),
        (
            "env",
            Sources::empty().with_env(Env::from_pairs([(env_key.as_str(), value)])),
        ),
        ("cli", Sources::empty().with_cli([(path, value)])),
        (
            "profile",
            Sources {
                profiles: vec![ProfileSource::File(profile)],
                ..Sources::empty()
            },
        ),
    ]
}

/// Eine gespeicherte Wahl der entfallenen Stufe bricht das Laden aus keiner
/// Ebene ab und wird nicht still zu einer anderen Wahl (GitHub #297): Der
/// Wert bleibt stehen, samt Herkunft, und der Start lehnt ihn ab.
///
/// Mutationsbeweis: Prüft `Merge::apply` den Wert wieder wie jeden anderen,
/// scheitert das Laden mit `CONFIG_003`.
#[test]
fn a_saved_choice_of_the_removed_level_loads_and_stays_what_it_is() {
    let scratch = Scratch::new();
    for (layer, sources) in from_every_layer(&scratch, "sandbox.backend", "podman") {
        let resolved = load(&sources).unwrap_or_else(|err| panic!("{layer}: {}", err.why));
        assert_eq!(
            resolved.config.sandbox.backend,
            humanitl_config::SandboxBackendName::Removed,
            "{layer}"
        );
        assert_ne!(
            resolved.origin("sandbox.backend"),
            Some(&Origin::Default),
            "{layer}"
        );
    }
}

/// Eine ganze Datei, wie sie eine frühere Fassung geschrieben hat, lädt: Die
/// acht Schlüssel der entfallenen Stufe sind Warnungen, der Rest gilt, und
/// die Untergrenze bleibt, was sie war (GitHub #297).
///
/// Mutationsbeweis: Fehlt einer der acht Einträge in `alias::RETIRED`,
/// scheitert das Laden mit `CONFIG_002`.
#[test]
fn a_config_of_an_earlier_version_with_the_removed_level_still_loads() {
    let scratch = Scratch::new();
    let global = scratch.write(
        "config.toml",
        "[sandbox]\nbackend = \"podman\"\nmin_isolation = \"namespaces\"\n\
         [sandbox.podman]\nprogram = \"/usr/bin/podman\"\nruntime = \"crun\"\n\
         rootfs = \"image\"\nimage = \"docker.io/library/debian@sha256:00\"\n\
         memory_mib = 2048\ncpus = 2\npids_limit = 512\nstart_timeout_secs = 30\n\
         [hold]\ntimeout_secs = 77\n",
    );
    let resolved = load(&Sources {
        global_toml: Some(global),
        ..Sources::empty()
    })
    .expect("an old file loads");
    let retired: Vec<&str> = resolved
        .diagnostics
        .iter()
        .map(|found| found.code.as_str())
        .collect();
    assert_eq!(retired, ["CONFIG_005"; 8]);
    assert_eq!(resolved.config.hold.timeout_secs, 77);
    assert_eq!(
        resolved.config.sandbox.min_isolation,
        humanitl_config::MinIsolation::Namespaces
    );
    // `crun` aus einer Datei stellte nur ein; es verlangte keine Stufe.
    assert_eq!(resolved.removed_runtime, None);
}

/// Eine Laufzeit der entfallenen Stufe, die eine Stufe verlangte, ist kein
/// bloß übergangener Schlüssel (GitHub #297): Der eigene Gastkern aus jeder
/// Ebene, jede Laufzeit aus Umgebung und Kommandozeile. Der Start hält daran
/// an, statt still das Backend des Systems zu nehmen.
///
/// Mutationsbeweis: Ruft `Merge::apply` `note_removed_runtime` nicht, fehlt
/// der Rest in jedem Fall.
#[test]
fn a_leftover_runtime_that_demanded_a_level_is_kept_for_the_start() {
    let path = "sandbox.podman.runtime";
    let scratch = Scratch::new();
    for (layer, sources) in from_every_layer(&scratch, path, "krun") {
        let resolved = load(&sources).unwrap_or_else(|err| panic!("{layer}: {}", err.why));
        let kept = resolved.removed_runtime.expect(layer);
        assert!(kept.own_kernel, "{layer}");
    }
    let scratch = Scratch::new();
    for (layer, sources) in from_every_layer(&scratch, path, "crun") {
        let resolved = load(&sources).unwrap_or_else(|err| panic!("{layer}: {}", err.why));
        assert_eq!(
            resolved.removed_runtime.map(|kept| kept.own_kernel),
            matches!(layer, "env" | "cli").then_some(false),
            "{layer}"
        );
    }
}

/// Die Kernel-Stufe erfüllt die Untergrenze `kernel`: Die Konfiguration
/// lädt; ob ein Start sie nimmt, sagt die Wahl des Backends, nicht das Laden
/// (HUM-464; zugelassen seit HUM-449).
#[test]
fn the_kernel_level_with_the_kernel_floor_loads() {
    let scratch = Scratch::new();
    let global = scratch.write(
        "config.toml",
        "[sandbox]\nbackend = \"qemu\"\nmin_isolation = \"kernel\"\n\
         [sandbox.qemu]\ncpus = 1\nmemory_mib = 256\nkernel = \"/boot/vmlinuz\"\n",
    );
    let resolved = load(&Sources {
        global_toml: Some(global),
        ..Sources::empty()
    })
    .expect("the kernel level meets the kernel floor");
    assert_eq!(
        resolved.config.sandbox.backend,
        humanitl_config::SandboxBackendName::Qemu
    );
    assert_eq!(
        resolved.config.sandbox.min_isolation,
        humanitl_config::MinIsolation::Kernel
    );
    assert_eq!(resolved.config.sandbox.qemu.cpus, Some(1));
}
