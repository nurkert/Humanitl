//! Der OpenCode-Adapter (HUM-037).
//!
//! Geprüft wird, was der Adapter dem Launcher übergibt: Kommando, Umgebung,
//! Dateien, Vorprüfung und die Passthrough-Regel. Alles davon ist eine reine
//! Funktion über den [`AgentContext`]; keine Sandbox startet dafür.

// Die Tests mit echter Sandbox laufen nur unter Linux; ihre Helfer bleiben
// sonst unbenutzt (HUM-312).
#![cfg_attr(not(target_os = "linux"), allow(unused_imports, dead_code))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use humanitl_config::{AgentBriefing, AgentInference, AskMode, HoldConfig, Language, LlmConfig};
use humanitl_core::rule::{Action, HostPattern};
use humanitl_core::{HostName, Method, Scheme, SessionId, Severity};
use humanitl_rules::{RequestKey, RuleSet, Verdict};
use humanitl_sandbox::agent::opencode::{
    CONFIG_DST, ENV_MANAGED_CONFIG_DIR, ENV_NO_PROJECT_CONFIG, InVersionTwo, LOGINS_DST,
    MANAGED_CONFIG_DST, MODELS_DST, OLLAMA_GET_PATHS, OLLAMA_INFERENCE_PATHS, OPENAI_GET_PATHS,
    OPENAI_INFERENCE_PATHS, OPENCODE_DIR, PLACEHOLDER_MODEL, VERSION_ONE_ONLY, briefing_dst,
    config_dst, keep_dst, passthrough_authority, skill_dst, tui_dst,
};
use humanitl_sandbox::agent::opencode_models::{PROVIDER_ID, managed_policies, permission_json};
use humanitl_sandbox::agent::{briefing, skill};
use humanitl_sandbox::{
    AdapterRegistry, AgentAdapter, AgentContext, OpenCodeAdapter, SandboxBackend, SandboxProfile,
    SandboxView, files_inside_work,
};
use serde_json::Value;

/// Ein Kontext mit einem Endpunkt und ohne Modelle.
fn context(endpoint: Option<&str>) -> AgentContext {
    let llm = LlmConfig {
        endpoint: endpoint.map(|text| url::Url::parse(text).unwrap()),
        ..LlmConfig::default()
    };
    AgentContext::new(SessionId::nil(), PathBuf::from("/home/u/proj"), llm)
}

/// Die Umgebung als Map, damit ein Test nach dem Schlüssel fragen kann.
fn env_map(adapter: OpenCodeAdapter, ctx: &AgentContext) -> BTreeMap<String, String> {
    adapter.env(ctx).into_iter().collect()
}

/// Die Datei zu einem Ziel.
fn file_at(adapter: OpenCodeAdapter, ctx: &AgentContext, dst: &str) -> Vec<u8> {
    adapter
        .files(ctx)
        .unwrap()
        .into_iter()
        .find(|file| file.dst == Path::new(dst))
        .unwrap_or_else(|| panic!("no file for {dst}"))
        .content
        .clone()
}

#[test]
fn opencode_env_contains_required_keys() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434"));
    let env = env_map(adapter, &ctx);

    for (key, value) in [
        ("OPENCODE_DISABLE_AUTOUPDATE", "true"),
        // Abweichung von der Spezifikation, begründet im Modul-Kommentar von
        // `agent/opencode.rs`: `OPENCODE_MODELS_URL` ist eine Basis-Adresse für
        // einen HTTP-Abruf und nimmt kein `file://`.
        ("OPENCODE_MODELS_PATH", "/etc/humanitl/opencode/models.json"),
        ("OPENCODE_DISABLE_MODELS_FETCH", "true"),
        ("OPENCODE_CONFIG", "/etc/humanitl/opencode/opencode.json"),
        ("OPENCODE_AUTO_SHARE", "false"),
        ("OPENCODE_DISABLE_SHARE", "true"),
        ("OPENCODE_ENABLE_EXA", "false"),
        ("OPENCODE_ENABLE_PARALLEL", "false"),
        ("OPENCODE_DISABLE_LSP_DOWNLOAD", "true"),
        ("OPENCODE_TEST_MANAGED_CONFIG_DIR", "/etc/humanitl/opencode"),
        ("HOME", "/home/agent"),
        ("XDG_CONFIG_HOME", "/home/agent/.config"),
        ("XDG_DATA_HOME", "/home/agent/.local/share"),
        ("XDG_CACHE_HOME", "/home/agent/.cache"),
        ("NODE_EXTRA_CA_CERTS", "/etc/humanitl/ca.crt"),
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("LANG", "C.UTF-8"),
    ] {
        assert_eq!(env.get(key).map(String::as_str), Some(value), "{key}");
    }
}

#[test]
fn opencode_env_never_points_the_catalog_at_the_network() {
    let adapter = OpenCodeAdapter::new();
    let env = env_map(adapter, &context(Some("http://192.168.1.50:11434")));
    assert!(
        !env.contains_key("OPENCODE_MODELS_URL"),
        "a base URL for the catalog would be fetched over the network"
    );
    for (key, value) in &env {
        for host in ["models.dev", "models.opencode.ai", "https://", "http://"] {
            assert!(
                !value.contains(host),
                "{key} carries an address ({value}); the adapter sets paths, not endpoints"
            );
        }
    }
}

#[test]
fn opencode_config_is_valid_json_and_points_to_llm() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434")).with_models(vec!["qwen3".to_owned()]);
    let text = file_at(adapter, &ctx, CONFIG_DST);
    let doc: Value = serde_json::from_slice(&text).unwrap();

    assert_eq!(
        doc["provider"][PROVIDER_ID]["options"]["baseURL"],
        Value::String("http://192.168.1.50:11434/v1".to_owned())
    );
    assert_eq!(
        doc["provider"][PROVIDER_ID]["npm"],
        Value::String("@ai-sdk/openai-compatible".to_owned())
    );
    // Der Name, den ein Mensch sieht. Die Modellauswahl von OpenCode zeigt ihn
    // und nicht die Kennung; das Kriterium von HUM-037 nennt genau diesen Satz,
    // und der Demolauf misst nur die Kennung (`opencode models` druckt
    // `humanitl-local/<modell>`). Ohne diese Zusicherung fiele der Anzeigename
    // weg, ohne dass irgendwo etwas rot würde.
    assert_eq!(
        doc["provider"][PROVIDER_ID]["name"],
        Value::String("Humanitl local LLM".to_owned())
    );
    assert_eq!(
        doc["model"],
        Value::String("humanitl-local/qwen3".to_owned())
    );
    assert_eq!(doc["autoupdate"], Value::Bool(false));
    assert_eq!(doc["share"], Value::String("disabled".to_owned()));
    assert_eq!(
        doc["permission"]["websearch"],
        Value::String("deny".to_owned())
    );
    // Seit HUM-308 fragt Humanitl, nicht `OpenCode`.
    assert_eq!(
        doc["permission"]["webfetch"],
        Value::String("allow".to_owned())
    );
    assert_eq!(
        doc["permission"]["external_directory"],
        Value::String("deny".to_owned())
    );
}

#[test]
fn opencode_config_appends_v1_only_once() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://x:1/v1")).with_models(vec!["m".to_owned()]);
    let doc: Value = serde_json::from_slice(&file_at(adapter, &ctx, CONFIG_DST)).unwrap();
    assert_eq!(
        doc["provider"][PROVIDER_ID]["options"]["baseURL"],
        Value::String("http://x:1/v1".to_owned())
    );
}

/// Ein Endpunkt auf dem Loopback bekommt in der `baseURL` den reservierten
/// Namen, mit Schema, Port und Pfad; jeder andere die echte Adresse
/// (HUM-387). `OpenCode` 2.2.5 schickte eine Loopback-Adresse am Proxy
/// vorbei, und die Sandbox verweigerte die Verbindung.
#[test]
fn opencode_writes_the_reserved_name_for_a_loopback_endpoint() {
    let adapter = OpenCodeAdapter::new();
    for (endpoint, base, briefed) in [
        (
            "http://127.0.0.1:8080/v1",
            "http://llm.humanitl.internal:8080/v1",
            "llm.humanitl.internal:8080",
        ),
        (
            "http://[::1]:11434",
            "http://llm.humanitl.internal:11434/v1",
            "llm.humanitl.internal:11434",
        ),
        (
            "http://localhost:8080/v1",
            "http://llm.humanitl.internal:8080/v1",
            "llm.humanitl.internal:8080",
        ),
        (
            "http://192.168.1.50:11434",
            "http://192.168.1.50:11434/v1",
            "192.168.1.50:11434",
        ),
        (
            "http://model.lan:8080/v1",
            "http://model.lan:8080/v1",
            "model.lan:8080",
        ),
    ] {
        let ctx = context(Some(endpoint)).with_models(vec!["m".to_owned()]);
        for dst in [CONFIG_DST, MANAGED_CONFIG_DST] {
            let doc: Value = serde_json::from_slice(&file_at(adapter, &ctx, dst)).unwrap();
            assert_eq!(
                doc["provider"][PROVIDER_ID]["options"]["baseURL"],
                Value::String(base.to_owned()),
                "{endpoint} in {dst}"
            );
        }
        let llm = LlmConfig {
            endpoint: Some(url::Url::parse(endpoint).unwrap()),
            ..LlmConfig::default()
        };
        assert_eq!(
            humanitl_sandbox::agent::opencode::agent_authority(&llm).as_deref(),
            Some(briefed),
            "{endpoint}"
        );
        // Das Briefing nennt den Host so, wie der Agent ihn anspricht.
        let text = String::from_utf8(file_at(
            adapter,
            &ctx,
            "/home/agent/.config/opencode/AGENTS.md",
        ))
        .unwrap();
        assert!(text.contains(briefed), "{endpoint}: {text}");
        // Die Durchreiche bleibt beim echten Ziel: Der Proxy setzt den Namen
        // um, bevor sie entscheidet.
        let rules = adapter.llm_passthrough(&llm);
        assert!(!rules.is_empty(), "{endpoint}");
        let (host, _, _) = humanitl_sandbox::agent::opencode::passthrough_target(&llm).unwrap();
        for rule in rules {
            assert_eq!(
                rule.matcher.host,
                HostPattern::Exact(host.clone()),
                "{endpoint}"
            );
        }
    }
}

#[test]
fn opencode_models_placeholder_when_empty() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434"));

    let config: Value = serde_json::from_slice(&file_at(adapter, &ctx, CONFIG_DST)).unwrap();
    assert_eq!(
        config["model"],
        Value::String(format!("{PROVIDER_ID}/{PLACEHOLDER_MODEL}"))
    );
    assert!(
        config["provider"][PROVIDER_ID]["models"][PLACEHOLDER_MODEL].is_object(),
        "the placeholder model has to exist in the provider"
    );

    let catalog: Value = serde_json::from_slice(&file_at(adapter, &ctx, MODELS_DST)).unwrap();
    assert_eq!(
        catalog[PROVIDER_ID]["models"][PLACEHOLDER_MODEL]["id"],
        Value::String(PLACEHOLDER_MODEL.to_owned())
    );

    let diagnostics = adapter.preflight(&ctx);
    let llm_004 = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "LLM_004")
        .expect("LLM_004 is missing");
    assert_eq!(llm_004.severity, Severity::Warning);
    assert!(llm_004.fix.is_some(), "LLM_004 offers a setting to change");
}

#[test]
fn opencode_preflight_missing_binary() {
    let adapter = OpenCodeAdapter::new();
    let empty = tempfile::tempdir().unwrap();
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(OsString::from(empty.path())))
        .with_sandbox_view(SandboxView::same_path(
            vec![PathBuf::from("/usr")],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from("/usr/local/bin:/usr/bin")));

    let diagnostics = adapter.preflight(&ctx);
    let agent_001 = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_001")
        .expect("AGENT_001 is missing");
    assert_eq!(agent_001.severity, Severity::Blocking);
    // Gesucht wurde in beiden Pfaden, und der Befund nennt beide: Wer ihn
    // liest, sieht, wo die Sandbox nachgesehen hat (HUM-139).
    assert!(
        agent_001.why.contains("/usr/local/bin:/usr/bin"),
        "AGENT_001 names the PATH of the sandbox: {}",
        agent_001.why
    );
    assert!(
        agent_001.docs.is_some() && agent_001.fix.is_some(),
        "a blocking finding names a way out"
    );
    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "LLM_004"),
        "with a model configured there is no LLM_004"
    );
}

/// A home with a `.local/bin` nobody else can write, for HUM-278.
fn home_with_local_bin() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    (home, bin)
}

/// A copy of a real native executable, so the ELF check sees ELF.
fn native_program(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::copy("/bin/true", &path)
        .or_else(|_| std::fs::copy("/usr/bin/true", &path))
        .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// This user's id, read from a directory this test just created.
fn uid() -> u32 {
    let probe = tempfile::tempdir().unwrap();
    std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(probe.path()).unwrap())
}

/// The daemon's PATH under systemd lacks `~/.local/bin`; the agent there is
/// still found, bound read-only, and the command points at it (HUM-278).
#[test]
fn an_agent_in_local_bin_is_bound_and_the_preflight_stays_quiet() {
    let adapter = OpenCodeAdapter::new();
    let (home, bin) = home_with_local_bin();
    let program = native_program(&bin, "opencode");
    let empty = tempfile::tempdir().unwrap();
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(OsString::from(empty.path())))
        .with_host_home(Some(home.path().to_path_buf()))
        .with_trust(humanitl_sandbox::agent::locate::Trust::new(uid(), None))
        .with_sandbox_view(SandboxView::same_path(
            vec![PathBuf::from("/usr")],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from("/usr/local/bin:/usr/bin")));

    let diagnostics = adapter.preflight(&ctx);
    assert!(
        diagnostics
            .iter()
            .all(|d| !d.code.as_str().starts_with("AGENT_")),
        "the start binds the agent, so nothing blocks: {diagnostics:?}"
    );

    let mut command = adapter.command(&ctx);
    let bound = humanitl_sandbox::agent::bind_agent_program(&ctx, &mut command)
        .expect("the agent in ~/.local/bin is bound");
    assert_eq!(bound.host, std::fs::canonicalize(&program).unwrap());
    assert_eq!(bound.dst, Path::new("/run/humanitl/agent/opencode"));
    assert_eq!(
        command,
        vec![OsString::from("/run/humanitl/agent/opencode")]
    );
}

/// Without a usable agent, `AGENT_001` names the per-user directories it
/// searched and the setting that helps when it lies elsewhere (HUM-278).
#[test]
fn agent_001_names_the_per_user_dirs_it_searched() {
    let adapter = OpenCodeAdapter::new();
    let (home, bin) = home_with_local_bin();
    let empty = tempfile::tempdir().unwrap();
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(OsString::from(empty.path())))
        .with_host_home(Some(home.path().to_path_buf()))
        .with_trust(humanitl_sandbox::agent::locate::Trust::new(uid(), None))
        .with_sandbox_view(SandboxView::same_path(
            vec![PathBuf::from("/usr")],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from("/usr/local/bin:/usr/bin")));

    let diagnostics = adapter.preflight(&ctx);
    let agent_001 = diagnostics
        .iter()
        .find(|d| d.code.as_str() == "AGENT_001")
        .expect("AGENT_001 is missing");
    assert!(
        agent_001.why.contains(&bin.display().to_string()),
        "{}",
        agent_001.why
    );
    assert!(agent_001.why.contains("agent.command"), "{}", agent_001.why);
    assert!(
        agent_001.why.contains("opencode.ai/install"),
        "{}",
        agent_001.why
    );
    assert_eq!(
        agent_001.fix,
        Some(humanitl_core::FixAction::CopyCommand(
            "humanitl config set agent.command '[\"/absolute/path/to/opencode\"]'".to_owned()
        ))
    );
    let mut command = adapter.command(&ctx);
    assert_eq!(
        humanitl_sandbox::agent::bind_agent_program(&ctx, &mut command),
        None
    );
}

/// A wrapper script found in the host PATH and not bound is named with its
/// reason in `AGENT_004` (HUM-278).
#[test]
fn a_script_in_the_host_path_is_named_as_passed_over() {
    let adapter = OpenCodeAdapter::new();
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = dir.path().join("opencode");
    std::fs::write(
        &script,
        "#!/bin/sh\nexec \"$HOME/.opencode/bin/opencode\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(OsString::from(dir.path())))
        .with_trust(humanitl_sandbox::agent::locate::Trust::new(uid(), None))
        .with_sandbox_view(SandboxView::same_path(
            vec![PathBuf::from("/usr")],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from("/usr/local/bin:/usr/bin")));

    let diagnostics = adapter.preflight(&ctx);
    let agent_004 = diagnostics
        .iter()
        .find(|d| d.code.as_str() == "AGENT_004")
        .unwrap_or_else(|| panic!("AGENT_004 is missing: {diagnostics:?}"));
    assert!(
        agent_004.why.contains("passed over: a script"),
        "{}",
        agent_004.why
    );
}

#[test]
fn opencode_preflight_is_quiet_when_everything_is_there() {
    let adapter = OpenCodeAdapter::new();
    let (dir, keep) = bin_dir_with_opencode();
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(dir));
    assert_eq!(adapter.preflight(&ctx), Vec::new());
    drop(keep);
}

/// Ein Kommando, das nur über den PATH der Sandbox erreichbar ist, ist
/// erreichbar (HUM-139).
///
/// Die Lage der Vorführung am 2026-09-07: Auf dem Host liegt unter
/// `~/.local/bin` ein Wrapper, den keine Einhängung deckt; das Profil hängt
/// `~/.opencode/bin` nur lesbar ein und nennt es in `[env].PATH`. Ein `exec`
/// in der Sandbox fände die eingehängte Datei. Die Vorprüfung darf den Start
/// deshalb nicht verhindern.
#[test]
fn opencode_preflight_accepts_a_command_on_the_sandbox_path() {
    let adapter = OpenCodeAdapter::new();
    let (mounted, mounted_keep) = bin_dir_with_opencode();
    let (host_only, host_keep) = bin_dir_with_opencode();

    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        // Auf dem Host gewinnt der Wrapper, den keine Einhängung deckt.
        .with_host_path(Some(host_only.clone()))
        .with_sandbox_view(SandboxView::same_path(
            vec![PathBuf::from("/usr"), PathBuf::from(&mounted)],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from(format!(
            "/usr/local/bin:/usr/bin:{}",
            Path::new(&mounted).display()
        ))));

    assert_eq!(
        adapter.preflight(&ctx),
        Vec::new(),
        "the command is under a read-only mount that the sandbox PATH names"
    );
    drop((mounted_keep, host_keep));
}

/// Der PATH der Sandbox zählt nur, wo eine Einhängung ihn deckt, und
/// `AGENT_004` nennt ihn (HUM-139, HUM-135).
///
/// Der Fallstrick des Issues: Ein Eintrag im PATH der Sandbox, den keine
/// Einhängung deckt, ist drinnen nicht da. Zählte er als Treffer, verschwände
/// genau der Befund, für den es `AGENT_004` gibt.
#[test]
fn opencode_preflight_reports_a_sandbox_path_entry_without_a_mount() {
    let adapter = OpenCodeAdapter::new();
    let (home_bin, keep) = bin_dir_with_opencode();
    let sandbox_path = format!("/usr/local/bin:/usr/bin:{}", Path::new(&home_bin).display());

    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(home_bin.clone()))
        // Das Verzeichnis steht im PATH der Sandbox, aber keine Einhängung
        // deckt es.
        .with_sandbox_view(SandboxView::same_path(
            vec![PathBuf::from("/usr")],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from(&sandbox_path)));

    let agent_004 = adapter
        .preflight(&ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_004")
        .expect("AGENT_004 is missing");
    assert_eq!(agent_004.severity, Severity::Blocking);
    assert!(
        agent_004.why.contains(&sandbox_path),
        "AGENT_004 names the PATH of the sandbox: {}",
        agent_004.why
    );
    assert!(
        agent_004
            .why
            .contains(&Path::new(&home_bin).join("opencode").display().to_string()),
        "AGENT_004 names what is on the host: {}",
        agent_004.why
    );
    assert!(
        agent_004.fix.is_some() && agent_004.docs.is_some(),
        "a blocking finding names a way out"
    );
    drop(keep);
}

/// Ein Symlink, der aus der Einhängung herausführt, macht den Agenten nicht
/// erreichbar (HUM-139).
///
/// Auf dem Host ist die Datei da und ausführbar, in der Sandbox fehlt ihr
/// Ziel. Am 2026-09-13 an einer echten Sandbox gemessen: `exec` endet mit 127
/// („No such file or directory"). Die Vorprüfung darf dazu nicht schweigen.
#[test]
fn opencode_preflight_does_not_trust_a_symlink_that_leaves_the_mount() {
    let adapter = OpenCodeAdapter::new();
    let mounted = tempfile::tempdir().unwrap();
    let (outside, outside_keep) = bin_dir_with_opencode();
    std::os::unix::fs::symlink(
        Path::new(&outside).join("opencode"),
        mounted.path().join("opencode"),
    )
    .unwrap();

    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(OsString::from(mounted.path())))
        .with_sandbox_view(SandboxView::same_path(
            vec![mounted.path().to_path_buf()],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from(mounted.path())));

    let agent_004 = adapter
        .preflight(&ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_004")
        .expect("a symlink out of the mount is not reachable");
    assert_eq!(agent_004.severity, Severity::Blocking);
    drop(outside_keep);
}

/// Auch ein Kommando aus `agent.command` wird im PATH der Sandbox gesucht
/// (HUM-139).
#[test]
fn opencode_preflight_accepts_a_bare_override_on_the_sandbox_path() {
    let adapter = OpenCodeAdapter::new();
    let mounted = tempfile::tempdir().unwrap();
    let binary = mounted.path().join("mycode");
    std::fs::write(&binary, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    let empty = tempfile::tempdir().unwrap();

    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(OsString::from(empty.path())))
        .with_command_override(Some(vec![OsString::from("mycode")]))
        .with_sandbox_view(SandboxView::same_path(
            vec![mounted.path().to_path_buf()],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from(mounted.path())));

    assert_eq!(
        adapter.preflight(&ctx),
        Vec::new(),
        "the command of agent.command lies under a mount that the sandbox PATH names"
    );
}

/// Eine Datei, die da ist, aber nicht startet, ist ein Befund und kein
/// Schweigen (HUM-139).
#[test]
fn opencode_preflight_reports_a_default_command_that_cannot_be_executed() {
    let adapter = OpenCodeAdapter::new();
    let mounted = tempfile::tempdir().unwrap();
    let binary = mounted.path().join("opencode");
    std::fs::write(&binary, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o644)).unwrap();

    // Der `PATH` des Hosts ist leer: Der Befund muss über den Suchpfad der
    // Sandbox entstehen, sonst misst der Test den Weg über den Host.
    let empty = tempfile::tempdir().unwrap();
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(OsString::from(empty.path())))
        .with_sandbox_view(SandboxView::same_path(
            vec![mounted.path().to_path_buf()],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from(mounted.path())));

    let agent_002 = adapter
        .preflight(&ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_002")
        .expect("a file that cannot be executed is a finding");
    assert!(
        agent_002
            .why
            .contains(&mounted.path().display().to_string()),
        "the finding names the sandbox PATH it was found in: {}",
        agent_002.why
    );
    assert!(
        agent_002.why.contains(&binary.display().to_string()),
        "the finding names the file: {}",
        agent_002.why
    );
    assert!(agent_002.fix.is_some(), "a finding names a way out");
}

/// Ein relatives Kommando aus `agent.command` läuft und wird nicht verboten
/// (HUM-139).
///
/// `./bin/opencode` startet in der Sandbox `/work/bin/opencode`. Vor dem
/// 2026-09-13 suchte die Vorprüfung es im Arbeitsverzeichnis des Daemons und
/// meldete `AGENT_004`.
#[test]
fn opencode_preflight_accepts_a_relative_command_in_the_project() {
    let adapter = OpenCodeAdapter::new();
    let work = tempfile::tempdir().unwrap();
    std::fs::create_dir(work.path().join("bin")).unwrap();
    let binary = work.path().join("bin/opencode");
    std::fs::write(&binary, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    let empty = tempfile::tempdir().unwrap();

    let llm = LlmConfig {
        endpoint: Some(url::Url::parse("http://192.168.1.50:11434").unwrap()),
        models: vec!["qwen3".to_owned()],
        ..LlmConfig::default()
    };
    let ctx = AgentContext::new(SessionId::nil(), work.path().to_path_buf(), llm)
        .with_command_override(Some(vec![OsString::from("./bin/opencode")]))
        .with_host_path(Some(OsString::from(empty.path())))
        .with_sandbox_view(SandboxView::same_path(
            vec![PathBuf::from("/usr")],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from("/usr/local/bin:/usr/bin")));

    assert_eq!(
        adapter.preflight(&ctx),
        Vec::new(),
        "the command lies in the project, which the sandbox mounts as its work directory"
    );
}

/// Eingehängt heißt nicht: im Suchpfad (HUM-139).
///
/// Wer dem Vorschlag von `AGENT_004` folgt und nur `[mounts].extra_ro`
/// ergänzt, landet hier: Die Datei ist drinnen unter demselben Pfad da, und
/// `execvp` sucht sie nie, weil ihr Verzeichnis nicht im Suchpfad der Sandbox
/// steht. Das ist entscheidbar — Suchpfad bekannt, Einhängungen bekannt — und
/// deshalb kein Fall für das Schweigen.
#[test]
fn opencode_preflight_reports_a_mounted_directory_that_the_path_does_not_name() {
    let adapter = OpenCodeAdapter::new();
    let (mounted, keep) = bin_dir_with_opencode();

    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(mounted.clone()))
        // Eingehängt, aber der Suchpfad der Sandbox nennt nur `/usr/bin`.
        .with_sandbox_view(SandboxView::same_path(
            vec![PathBuf::from(&mounted)],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from("/usr/local/bin:/usr/bin")));

    let agent_004 = adapter
        .preflight(&ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_004")
        .expect("mounted but not on the search path is a finding");
    assert_eq!(agent_004.severity, Severity::Blocking);
    assert!(
        agent_004.why.contains("does not name"),
        "the finding says what is missing: {}",
        agent_004.why
    );
    // Der Ausweg ist der Suchpfad, nicht eine weitere Einhängung. Den
    // Eintrag `sandbox.env.PATH` schreibt `config set` nicht; der Rat steht
    // deshalb im Satz und nicht in einem `ChangeSetting` (HUM-507).
    assert!(
        agent_004.why.contains("under [sandbox.env] in config.toml"),
        "the way out is the search path, not another mount: {}",
        agent_004.why
    );
    assert_eq!(agent_004.fix, None);

    // Ohne `[env].PATH` gilt die Vorgabe der C-Bibliothek. Der Vorschlag wird
    // kopiert und eingetragen: Er trägt den nackten Pfad in Anführungszeichen,
    // nicht den Satz, mit dem der Befund ihn erklärt.
    let without_a_path = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_host_path(Some(mounted.clone()))
        .with_sandbox_view(SandboxView::same_path(
            vec![PathBuf::from(&mounted)],
            Vec::new(),
        ));
    let finding = adapter
        .preflight(&without_a_path)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_004")
        .expect("the default search path names the directory just as little");
    let line = format!(
        "PATH = \"{}:/bin:/usr/bin\" under [sandbox.env]",
        Path::new(&mounted).display()
    );
    assert!(
        finding.why.contains(&line),
        "the value is a PATH and nothing else: {}",
        finding.why
    );
    drop(keep);
}

#[test]
fn opencode_preflight_warns_about_an_unusable_override() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_command_override(Some(vec![OsString::from("/nonexistent/opencode")]));

    let diagnostics = adapter.preflight(&ctx);
    let agent_002 = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_002")
        .expect("AGENT_002 is missing");
    assert_eq!(agent_002.severity, Severity::Warning);
    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "AGENT_001"),
        "with an override the missing default command is not the problem"
    );
}

#[test]
fn opencode_command_is_the_override_when_there_is_one() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(None);
    assert_eq!(adapter.command(&ctx), vec![OsString::from("opencode")]);

    let ctx = ctx.with_command_override(Some(vec![
        OsString::from("/opt/opencode"),
        OsString::from("--flag"),
    ]));
    assert_eq!(
        adapter.command(&ctx),
        vec![OsString::from("/opt/opencode"), OsString::from("--flag")]
    );
}

#[test]
fn opencode_writes_nothing_into_work() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434"));
    let files = adapter.files(&ctx).unwrap();

    assert!(
        files_inside_work(&files, Path::new("/work")).is_empty(),
        "an adapter never writes into the project directory"
    );
    let targets: Vec<&Path> = files.iter().map(|file| file.dst.as_path()).collect();
    assert_eq!(
        targets,
        vec![
            Path::new(CONFIG_DST),
            Path::new(MODELS_DST),
            // Fallstrick 4: dieselbe Konfiguration auch dort, wo OpenCode sie
            // ohne `OPENCODE_CONFIG` sucht.
            config_dst(&ctx.config_home()).as_path(),
            keep_dst(&ctx.config_home()).as_path(),
            // Das verwaltete Verzeichnis: die einzige Quelle, die nach der
            // Konfiguration eines geklonten Projekts gemergt wird.
            Path::new(MANAGED_CONFIG_DST),
            // Die Tastenbelegung der Oberfläche (HUM-353), nur im
            // Konfigurationsverzeichnis, damit ein Projekt sie übersteuern kann.
            tui_dst(&ctx.config_home()).as_path(),
            // Die Einweisung (HUM-071), unter dem Konfigurationsverzeichnis
            // des Agenten und nicht im Projekt.
            briefing_dst(&ctx.config_home()).as_path(),
            // Der Skill `humanitl` (HUM-364), dort, wo OpenCode globale
            // Skills sucht.
            skill_dst(&ctx.config_home()).as_path(),
        ]
    );
    for file in &files {
        assert_eq!(file.mode, 0o444, "{:?} is writable", file.dst);
    }
}

// --- die Tastenbelegung (HUM-353) --------------------------------------------

/// `Ctrl+C` beendet `OpenCode` nicht mehr; Beenden bleibt mit `Ctrl+D` und
/// `Ctrl+X q`, und sonst ist keine Taste umbelegt.
///
/// `ctrl+c` ist die Vorgabe von `input_clear` (die Eingabe leeren); diese
/// Belegung darf die Datei nicht berühren, und deshalb steht darin nur
/// `app_exit`.
#[test]
fn opencode_tui_config_takes_ctrl_c_out_of_app_exit() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434"));
    let dst = tui_dst(&ctx.config_home());
    assert_eq!(
        dst,
        Path::new("/home/agent/.config/opencode/tui.json"),
        "the directory OpenCode reads its interface configuration from"
    );

    let tui: Value =
        serde_json::from_slice(&file_at(adapter, &ctx, dst.to_str().unwrap())).unwrap();
    assert_eq!(tui["$schema"], "https://opencode.ai/tui.json");
    let keybinds = tui["keybinds"].as_object().expect("a keybinds block");
    assert_eq!(
        keybinds.keys().collect::<Vec<_>>(),
        vec!["app_exit"],
        "only the exit binding is changed; input_clear keeps ctrl+c"
    );
    let keys: Vec<&str> = keybinds["app_exit"]
        .as_str()
        .expect("a key list")
        .split(',')
        .map(str::trim)
        .collect();
    assert!(!keys.contains(&"ctrl+c"), "ctrl+c still quits: {keys:?}");
    assert_eq!(keys, vec!["ctrl+d", "<leader>q"]);

    // Nicht in `opencode.json`: Dort wirft `OpenCode` 1.18.31 `keybinds` weg,
    // und im verwalteten Verzeichnis überstimmte der Block die Belegung eines
    // Projekts.
    for path in [CONFIG_DST, MANAGED_CONFIG_DST] {
        let config: Value = serde_json::from_slice(&file_at(adapter, &ctx, path)).unwrap();
        assert!(config.get("keybinds").is_none(), "{path} carries keybinds");
    }
    let managed_dir_files: Vec<_> = adapter
        .files(&ctx)
        .unwrap()
        .iter()
        .filter(|file| file.dst.starts_with("/etc/opencode"))
        .map(|file| file.dst.clone())
        .collect();
    assert_eq!(
        managed_dir_files,
        vec![PathBuf::from(MANAGED_CONFIG_DST)],
        "no tui.json in the managed directory, a project may rebind app_exit"
    );
}

// --- die Einweisung (HUM-071) ------------------------------------------------

/// Ein langer Endpunkt, damit die Zeichengrenze für den ungünstigsten Fall
/// gilt und nicht für den bequemsten. Derselbe Wert wie in
/// `tools/briefing-tokens.py`.
const WORST_ENDPOINT: &str = "http://ollama.services.example.internal:11434";

/// So viele Zeichen darf die gerenderte Einweisung höchstens haben.
///
/// Die Grenze des Issues ist eine Token-Grenze
/// ([`briefing::TOKEN_BUDGET`](humanitl_sandbox::agent::briefing::TOKEN_BUDGET)),
/// und in dieser Crate liegt kein Tokenisierer. Diese Zahl ist der billige
/// Stolperdraht daneben: gemessen am 2026-09-04 mit `tools/briefing-tokens.py`
/// braucht der längste Fall (Deutsch, `ask_mode = ui`, langer Endpunkt,
/// vierstellige Frist) 731 Zeichen und 184 Token in `o200k_base`. Wer den Text
/// über diese Grenze wachsen lässt, zählt vorher nach; die Zahl hier wird
/// nicht heraufgesetzt, ohne dass das Skript grün ist.
///
/// Nachgezählt am 2026-10-31 nach HUM-364 (Sätze über lange Wartezeiten und
/// der Verweis auf den Skill, ohne Wort über einen Menschen): derselbe Fall hat
/// 1056 Zeichen (englisch, `ui`) und höchstens 266 Token,
/// die Grenze der Token ist 270.
const BRIEFING_MAX_CHARS: usize = 1080;

/// Die Einweisung liegt im Heimatverzeichnis des Agenten, nie unter `/work`.
///
/// `OpenCode` liest die `AGENTS.md` des Projekts zusätzlich; eine Datei, die
/// Humanitl dort ablegte, stünde im Diff des Nutzers und irgendwann in einem
/// fremden Repository (ADR-0014).
#[test]
fn briefing_written_outside_work() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some(WORST_ENDPOINT));
    let files = adapter.files(&ctx).unwrap();

    let briefing_file = files
        .iter()
        .find(|file| file.dst == briefing_dst(&ctx.config_home()))
        .expect("the briefing is among the files of the adapter");
    assert_eq!(
        briefing_file.dst,
        Path::new("/home/agent/.config/opencode/AGENTS.md"),
        "the path OpenCode reads first"
    );
    assert_eq!(briefing_file.mode, 0o444, "the agent may not rewrite it");
    assert!(
        files_inside_work(&files, Path::new("/work")).is_empty(),
        "nothing of the adapter is in the project directory"
    );
    for file in &files {
        assert!(
            !file.dst.starts_with("/work"),
            "{:?} would land in the project",
            file.dst
        );
    }
}

/// Kein Platzhalter bleibt stehen, und die Werte im Text sind die der
/// Konfiguration.
#[test]
fn briefing_placeholders_replaced() {
    let adapter = OpenCodeAdapter::new();
    for language in [Language::En, Language::De] {
        let ctx = context(Some(WORST_ENDPOINT))
            .with_language(language)
            .with_hold(HoldConfig {
                timeout_secs: 90,
                ..HoldConfig::default()
            });
        let text = String::from_utf8(file_at(
            adapter,
            &ctx,
            "/home/agent/.config/opencode/AGENTS.md",
        ))
        .expect("the briefing is UTF-8");

        assert!(
            !text.contains('{'),
            "{language:?}: a placeholder is left: {text}"
        );
        assert!(
            !text.contains("<!--"),
            "{language:?}: a comment leaked: {text}"
        );
        assert!(
            !text.contains("-->"),
            "{language:?}: a comment leaked: {text}"
        );
        assert!(
            text.contains("ollama.services.example.internal:11434"),
            "{language:?}: the endpoint of the configuration is in the text: {text}"
        );
        assert!(
            text.contains("90"),
            "{language:?}: the deadline of the configuration is in the text: {text}"
        );
        assert!(
            !text.contains("300"),
            "{language:?}: no deadline that is not configured: {text}"
        );
        assert!(
            text.contains("Blocked by Humanitl."),
            "{language:?}: the banner is quoted verbatim: {text}"
        );
        assert!(text.ends_with('\n'), "{language:?}: one newline at the end");
    }
}

/// Der Text nennt den Meta-Endpunkt und im selben Atemzug seine Grenze.
///
/// `POST /ask` erzeugt eine Karte in der Oberfläche und **nie** eine Regel
/// (ADR-0014, HUM-073 „Nicht-Ziel"). Ein Briefing, das das offenließe, legte
/// dem Agenten nahe, er könne sich selbst Zugang verschaffen.
#[test]
fn briefing_names_the_meta_endpoint_and_its_limit() {
    let adapter = OpenCodeAdapter::new();
    for (language, only_the_user) in [
        (Language::En, "It grants nothing by itself."),
        (Language::De, "Er gewährt von sich aus nichts."),
    ] {
        let ctx = context(Some(WORST_ENDPOINT)).with_language(language);
        let text = String::from_utf8(file_at(
            adapter,
            &ctx,
            "/home/agent/.config/opencode/AGENTS.md",
        ))
        .expect("the briefing is UTF-8");
        assert!(
            text.contains("http://humanitl.internal/"),
            "{language:?}: the status path is in the text: {text}"
        );
        assert!(
            text.contains("`POST /ask`"),
            "{language:?}: the way to the user is in the text: {text}"
        );
        assert!(
            text.contains("202"),
            "{language:?}: the answer of /ask is 202, and the text says so: {text}"
        );
        assert!(
            text.contains(only_the_user),
            "{language:?}: the limit of /ask is in the text: {text}"
        );
    }
}

/// Der Host im Text kommt aus derselben Quelle wie die Durchreichregel.
///
/// Codex-Befund vom 2026-09-04: `http://good.test`#x`:11434` übersteht
/// `Url::parse`, aber nicht `HostName::parse`. `llm_passthrough` baut dafür
/// keine Regel — und dann darf das Briefing den Host auch nicht nennen, sonst
/// verspricht es eine Durchreiche, die es nicht gibt.
#[test]
fn briefing_names_a_host_only_when_a_passthrough_rule_exists() {
    let adapter = OpenCodeAdapter::new();
    // Ohne diesen Zähler wäre der Test still leer, wenn `Url::parse` alle drei
    // Werte selbst ablehnte: er prüfte dann nichts und meldete grün.
    let mut without_a_rule = 0_usize;
    for endpoint in [
        "http://good.test`#x`:11434",
        "http://[::1]x:11434",
        "file:///etc/passwd",
    ] {
        let Ok(url) = url::Url::parse(endpoint) else {
            continue;
        };
        let llm = LlmConfig {
            endpoint: Some(url),
            ..LlmConfig::default()
        };
        let ctx = AgentContext::new(SessionId::nil(), PathBuf::from("/home/u/proj"), llm.clone());
        let text = String::from_utf8(file_at(
            adapter,
            &ctx,
            "/home/agent/.config/opencode/AGENTS.md",
        ))
        .expect("the briefing is UTF-8");

        let rules = adapter.llm_passthrough(&llm);
        assert_eq!(
            !rules.is_empty(),
            passthrough_authority(&llm).is_some(),
            "{endpoint}: rule and briefing disagree about the passthrough"
        );
        if rules.is_empty() {
            without_a_rule += 1;
            assert!(
                !text.contains("11434"),
                "{endpoint}: no rule, so the briefing names no host: {text}"
            );
            assert!(
                !text.contains("good.test"),
                "{endpoint}: no rule, so the briefing names no host: {text}"
            );
        }
    }
    assert!(
        without_a_rule > 0,
        "at least one of the endpoints must survive Url::parse and still yield no rule, \
         otherwise this test proves nothing"
    );

    // Die Gegenprobe: ein brauchbarer Endpunkt steht im Text, mit dem Port,
    // auf den die Regel passt.
    let llm = LlmConfig {
        endpoint: Some(url::Url::parse("http://ollama.lan").unwrap()),
        ..LlmConfig::default()
    };
    assert_eq!(
        passthrough_authority(&llm).as_deref(),
        Some("ollama.lan:80"),
        "the default port of the scheme is the port of the rule"
    );
    let ctx = AgentContext::new(SessionId::nil(), PathBuf::from("/home/u/proj"), llm);
    let text = String::from_utf8(file_at(
        adapter,
        &ctx,
        "/home/agent/.config/opencode/AGENTS.md",
    ))
    .expect("the briefing is UTF-8");
    assert!(text.contains("ollama.lan:80"), "{text}");
}

/// `sandbox.env` kann `XDG_CONFIG_HOME` überschreiben; die Dateien folgen.
///
/// `sandbox.env` wird nach dem Beitrag des Adapters in die Umgebung gelegt und
/// gewinnt. Ohne diesen Weg hängte die Sandbox die Einweisung nach
/// `/home/agent/.config`, während `OpenCode` in `/etc/xdg` läse: die Datei
/// wäre da und würde nie gelesen (Codex-Befund vom 2026-09-04).
#[test]
fn briefing_follows_an_overridden_config_home() {
    let adapter = OpenCodeAdapter::new();
    let ctx =
        context(Some(WORST_ENDPOINT)).with_config_home(Some(PathBuf::from("/etc/xdg-of-the-user")));

    let files = adapter.files(&ctx).unwrap();
    let targets: Vec<&Path> = files.iter().map(|file| file.dst.as_path()).collect();
    assert!(
        targets.contains(&Path::new("/etc/xdg-of-the-user/opencode/AGENTS.md")),
        "the briefing follows the configuration directory: {targets:?}"
    );
    assert!(
        targets.contains(&Path::new("/etc/xdg-of-the-user/opencode/opencode.json")),
        "and so does the configuration: {targets:?}"
    );
    assert!(
        !targets.contains(&Path::new("/home/agent/.config/opencode/AGENTS.md")),
        "nothing stays behind in the derived directory: {targets:?}"
    );

    // Und die Umgebung zeigt auf denselben Ort, sonst läge die Datei wieder
    // dort, wo niemand sie liest.
    let env = env_map(adapter, &ctx);
    assert_eq!(
        env.get("XDG_CONFIG_HOME").map(String::as_str),
        Some("/etc/xdg-of-the-user")
    );

    // Ein relativer Pfad ist kein Ort: der abgeleitete bleibt.
    let relative = context(None).with_config_home(Some(PathBuf::from("config")));
    assert_eq!(relative.config_home(), Path::new("/home/agent/.config"));
}

/// Beide Sprachen bleiben in der Grenze, in jedem Ask-Modus.
#[test]
fn briefing_stays_within_the_budget() {
    for language in [Language::En, Language::De] {
        for ask_mode in [AskMode::Ui, AskMode::Terminal, AskMode::None] {
            let llm = LlmConfig {
                endpoint: Some(url::Url::parse(WORST_ENDPOINT).unwrap()),
                ..LlmConfig::default()
            };
            let text = briefing::render(
                language,
                ask_mode,
                3600,
                passthrough_authority(&llm).as_deref(),
            )
            .expect("the bundled template renders");
            assert!(
                text.chars().count() <= BRIEFING_MAX_CHARS,
                "{language:?}/{ask_mode:?} is {} characters, the limit is {BRIEFING_MAX_CHARS}; \
                 count the tokens with tools/briefing-tokens.py before raising it",
                text.chars().count()
            );
        }
    }
}

/// `agent.briefing.enabled = false` unterdrückt die Datei, und sonst nichts.
#[test]
fn briefing_can_be_switched_off() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some(WORST_ENDPOINT)).with_briefing(AgentBriefing { enabled: false });
    let files = adapter.files(&ctx).unwrap();

    assert!(
        !files
            .iter()
            .any(|file| file.dst == briefing_dst(&ctx.config_home())),
        "the briefing is gone"
    );
    assert!(
        !files
            .iter()
            .any(|file| file.dst == skill_dst(&ctx.config_home())),
        "the skill goes with the briefing (HUM-364)"
    );
    assert_eq!(
        files.len(),
        6,
        "the configuration of the agent stays: {:?}",
        files.iter().map(|file| &file.dst).collect::<Vec<_>>()
    );
}

// --- der Skill `humanitl` (HUM-364) -----------------------------------------

/// Der Skill liegt nur lesbar dort, wo `OpenCode` 1.18.31 globale Skills sucht
/// (`<config>/opencode/skills/<name>/SKILL.md`), folgt einem eigenen
/// `XDG_CONFIG_HOME`, und sein Kopf trägt Name und Beschreibung.
#[test]
fn opencode_skill_is_written_read_only_where_opencode_finds_it() {
    let adapter = OpenCodeAdapter::new();
    for (config_home, expected) in [
        (
            None,
            "/home/agent/.config/opencode/skills/humanitl/SKILL.md",
        ),
        (
            Some(PathBuf::from("/etc/xdg-of-the-user")),
            "/etc/xdg-of-the-user/opencode/skills/humanitl/SKILL.md",
        ),
    ] {
        let ctx = context(Some(WORST_ENDPOINT)).with_config_home(config_home);
        let files = adapter.files(&ctx).unwrap();
        let file = files
            .iter()
            .find(|file| file.dst == Path::new(expected))
            .unwrap_or_else(|| panic!("no skill at {expected}"));
        assert_eq!(file.dst, skill_dst(&ctx.config_home()));
        assert_eq!(file.mode, 0o444, "the agent may not rewrite the skill");
        assert!(!file.secret);

        let text = String::from_utf8(file.content.clone()).expect("the skill is UTF-8");
        let head = skill::front_matter(&text).expect("the front matter parses");
        assert_eq!(head.name, "humanitl");
        assert!(
            head.description.contains("slow") && head.description.contains("refused"),
            "{}",
            head.description
        );
        assert!(
            text.contains("ollama.services.example.internal:11434"),
            "{text}"
        );
    }
}

/// Die Frist der Sitzung steht im Skill, keine Klammer bleibt stehen, und der
/// Skill spricht in der Sprache des Briefings.
#[test]
fn opencode_skill_renders_the_timeout_in_both_languages() {
    let adapter = OpenCodeAdapter::new();
    for (language, up_to) in [(Language::En, "up to 90s"), (Language::De, "bis zu 90s")] {
        let ctx = context(Some(WORST_ENDPOINT))
            .with_language(language)
            .with_hold(HoldConfig {
                timeout_secs: 90,
                ..HoldConfig::default()
            });
        let text = String::from_utf8(file_at(
            adapter,
            &ctx,
            "/home/agent/.config/opencode/skills/humanitl/SKILL.md",
        ))
        .unwrap();
        assert!(!text.contains('{'), "{language:?}: {text}");
        assert!(text.contains(up_to), "{language:?}: {text}");
        assert!(text.contains("curl --max-time 150"), "{language:?}: {text}");
        assert!(!text.contains("300"), "{language:?}: {text}");
    }
}

/// Das Briefing erklärt lange Wartezeiten in beiden Ask-Modi und verweist auf
/// den Skill (HUM-364), so wie es in der Sandbox liegt.
#[test]
fn opencode_briefing_explains_latency_in_both_ask_modes() {
    let adapter = OpenCodeAdapter::new();
    for (ask_mode, needle) in [
        (AskMode::Ui, "Requests here have high, variable latency"),
        (AskMode::Terminal, "no retry loops or parallel duplicates"),
        (AskMode::None, "`504`: not permitted, not an outage"),
    ] {
        let ctx = context(Some(WORST_ENDPOINT)).with_hold(HoldConfig {
            ask_mode,
            ..HoldConfig::default()
        });
        let text = String::from_utf8(file_at(
            adapter,
            &ctx,
            "/home/agent/.config/opencode/AGENTS.md",
        ))
        .unwrap();
        assert!(text.contains(needle), "{ask_mode:?}: {text}");
        assert!(
            text.contains("they never wait here, so delays come from the model server."),
            "{ask_mode:?}: {text}"
        );
        assert!(
            text.contains("Details: skill `humanitl`."),
            "{ask_mode:?}: {text}"
        );
    }
}

#[test]
fn opencode_outranks_a_config_from_the_cloned_project() {
    // `OpenCode` 1.18.25 mergt die Konfiguration des Projekts NACH der Datei
    // aus `OPENCODE_CONFIG`. Nur zwei Quellen stehen danach: das verwaltete
    // Verzeichnis und `OPENCODE_PERMISSION`. Gemessen mit
    // `opencode debug config`; ohne beides gewinnt das geklonte Repository.
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434")).with_models(vec!["qwen3".to_owned()]);

    let mut managed: Value = serde_json::from_slice(&file_at(adapter, &ctx, MANAGED_CONFIG_DST))
        .expect("the managed config is JSON");
    let explicit: Value =
        serde_json::from_slice(&file_at(adapter, &ctx, CONFIG_DST)).expect("the config is JSON");
    // Die Datei von `OpenCode` 2 trägt dazu seine Richtlinien (Modulkommentar,
    // „Berechtigungen für jeden Agenten"); sonst ist sie dieselbe.
    managed
        .as_object_mut()
        .unwrap()
        .remove("policies")
        .expect("the managed file carries the policies");
    assert_eq!(managed, explicit, "both places carry the same document");

    let env = env_map(adapter, &ctx);
    let permission: Value = serde_json::from_str(
        env.get("OPENCODE_PERMISSION")
            .expect("OPENCODE_PERMISSION is set"),
    )
    .expect("OPENCODE_PERMISSION is JSON");
    assert_eq!(
        permission, explicit["permission"],
        "the environment carries the same permissions as the file"
    );
    assert_eq!(
        permission["websearch"],
        Value::String("deny".to_owned()),
        "the hosted web search stays off, whatever a project config says"
    );
}

// --- OpenCode 2 (GitHub #277) -------------------------------------------------

/// Die Variablen, die der Adapter setzt und die der Quelltext von `OpenCode`
/// 2.6.4 noch liest (`OPENCODE_2_SOURCE`): `packages/cli/src/server-process.ts`
/// (Katalog, `OPENCODE_CONFIG`, beide Namen gegen die Konfiguration des
/// Projekts) und `packages/cli/src/services/updater.ts` (Selbst-Update).
const READ_BY_VERSION_TWO: &[&str] = &[
    "OPENCODE_DISABLE_AUTOUPDATE",
    "OPENCODE_MODELS_PATH",
    "OPENCODE_DISABLE_MODELS_FETCH",
    "OPENCODE_CONFIG",
    "OPENCODE_DISABLE_PROJECT_CONFIG",
    "OPENCODE_CONFIG_PROJECT_DISABLE",
];

/// Die Kontexte, deren Konfiguration Fassung 2 liest: mit Modellserver und
/// ohne, also mit und ohne `provider` in der Vorlage.
fn version_two_contexts() -> [AgentContext; 2] {
    [
        context(Some("http://192.168.1.50:11434")).with_models(vec!["qwen3".to_owned()]),
        context(None).with_inference(AgentInference::Own),
    ]
}

/// Was `OpenCode` 2 aus einer Konfiguration des Adapters liest, soweit sie
/// eine Schranke ist (GitHub #277). Die Vorlage hat die Form von Fassung 1;
/// Fassung 2 übersetzt `permission` in Regeln (`bash` heißt dann `shell`)
/// und `autoupdate: false` in `update: "disable"`.
fn assert_version_two_reads(doc: &Value, place: &str) {
    let mut doc = doc.clone();
    // Die Richtlinien stehen nur in der Datei, die allein Fassung 2 liest;
    // [`assert_managed_policies`] prüft sie.
    if place == MANAGED_CONFIG_DST {
        assert_managed_policies(&doc);
        doc.as_object_mut().unwrap().remove("policies");
    }
    let doc = &doc;
    assert_eq!(doc["share"], "disabled", "{place}: {doc}");
    assert_eq!(doc["autoupdate"], false, "{place}: {doc}");
    let permission = &doc["permission"];
    for (tool, effect) in [
        ("websearch", "deny"),
        ("external_directory", "deny"),
        ("webfetch", "allow"),
        ("bash", "allow"),
    ] {
        assert_eq!(permission[tool], effect, "{place}: {tool} in {permission}");
    }
    // Schlüssel, die nur Fassung 2 kennt, könnten Fassung 1 die Datei
    // verwerfen lassen; die Vorlage bleibt in der gemeinsamen Form.
    for key in [
        "permissions",
        "policies",
        "websearch",
        "update",
        "providers",
    ] {
        assert!(doc.get(key).is_none(), "{place} carries {key}: {doc}");
    }
}

/// Jede Variable des Adapters liest Fassung 2 entweder selbst, oder
/// [`VERSION_ONE_ONLY`] nennt, was an ihre Stelle tritt, und die
/// Konfiguration trägt es an jedem ihrer drei Orte.
///
/// Mutationsbeweis: eine neue Variable in `env()` ohne Eintrag, ein
/// gestrichener Eintrag oder `"websearch": "allow"` in der Vorlage machen
/// diesen Test rot.
#[test]
fn opencode_2_reads_every_setting_another_way() {
    let adapter = OpenCodeAdapter::new();
    let names: Vec<&str> = VERSION_ONE_ONLY.iter().map(|entry| entry.name).collect();
    // Die gehostete Websuche bleibt in Fassung 2 aus, über die Konfiguration,
    // nicht bloß mit einer Begründung.
    for name in ["OPENCODE_ENABLE_EXA", "OPENCODE_ENABLE_PARALLEL"] {
        let entry = VERSION_ONE_ONLY
            .iter()
            .find(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("{name} has no entry"));
        assert_eq!(
            entry.in_version_two,
            InVersionTwo::Config {
                pointer: "/permission/websearch",
                value: Some("\"deny\""),
            },
            "{name}"
        );
    }
    for name in &names {
        assert!(
            !READ_BY_VERSION_TWO.contains(name),
            "{name} is read by OpenCode 2 and needs no replacement"
        );
    }

    for ctx in version_two_contexts() {
        let env = env_map(adapter, &ctx);
        for key in env.keys().filter(|key| key.starts_with("OPENCODE_")) {
            assert!(
                READ_BY_VERSION_TWO.contains(&key.as_str()) || names.contains(&key.as_str()),
                "{key} is set, OpenCode 2 does not read it, and VERSION_ONE_ONLY does not say \
                 what takes its place"
            );
        }
        for name in &names {
            assert!(
                env.contains_key(*name),
                "{name} is gone, but OpenCode 1 still reads it"
            );
        }

        let config_home = ctx.config_home();
        let agent_dir = config_dst(&config_home);
        for place in [CONFIG_DST, agent_dir.to_str().unwrap(), MANAGED_CONFIG_DST] {
            let doc: Value = serde_json::from_slice(&file_at(adapter, &ctx, place)).unwrap();
            assert_version_two_reads(&doc, place);
            for entry in VERSION_ONE_ONLY {
                assert!(!entry.why.is_empty(), "{}", entry.name);
                if let InVersionTwo::Managed { pointer } = entry.in_version_two {
                    let found = doc.pointer(pointer);
                    if place == MANAGED_CONFIG_DST {
                        assert_eq!(
                            found,
                            Some(&Value::Array(managed_policies().unwrap())),
                            "{place}{pointer} for {}",
                            entry.name
                        );
                    } else {
                        assert!(
                            found.is_none(),
                            "{place} carries {pointer}, which OpenCode 1 reads too"
                        );
                    }
                    continue;
                }
                let InVersionTwo::Config { pointer, value } = entry.in_version_two else {
                    continue;
                };
                let found = doc
                    .pointer(pointer)
                    .unwrap_or_else(|| panic!("{place} lacks {pointer} for {}", entry.name));
                let expected: Value = match value {
                    Some(text) => serde_json::from_str(text).unwrap(),
                    None => serde_json::from_str(&permission_json().unwrap()).unwrap(),
                };
                assert_eq!(found, &expected, "{place}{pointer} for {}", entry.name);
            }
        }
    }
}

/// Die Richtlinien im verwalteten Verzeichnis von `OpenCode` 2: je Verbot der
/// Vorlage `tool.use` mit `deny`, für die Websuche dazu `websearch.use`, und
/// keine Freigabe. Ein Verbot dort gewinnt gegen jede Berechtigung, die ein
/// Agent hat.
fn assert_managed_policies(doc: &Value) {
    let policies = doc["policies"]
        .as_array()
        .unwrap_or_else(|| panic!("no policies in {doc}"));
    let has = |action: &str, resource: &str| {
        policies.iter().any(|policy| {
            policy["action"] == action
                && policy["resource"] == resource
                && policy["effect"] == "deny"
        })
    };
    for (tool, effect) in doc["permission"].as_object().unwrap() {
        if effect == "deny" {
            assert!(
                has("tool.use", &format!("{tool}:*")),
                "{tool} is denied, but no policy holds it for every agent: {policies:?}"
            );
        }
    }
    assert!(has("tool.use", "websearch:*"), "{policies:?}");
    assert!(has("tool.use", "external_directory:*"), "{policies:?}");
    assert!(has("websearch.use", "*"), "{policies:?}");
    assert!(
        policies.iter().all(|policy| policy["effect"] == "deny"),
        "{policies:?}"
    );
}

/// `OpenCode` 1 liest sein verwaltetes Verzeichnis unter `OPENCODE_DIR`,
/// dessen `opencode.json` die Form von Fassung 1 hat und keine `policies`;
/// die Datei unter `/etc/opencode`, die sie trägt, liest nur Fassung 2. So
/// startet auch eine Fassung 1, die eine Datei mit unbekanntem Schlüssel
/// verwirft (bis 1.18.15), und die Berechtigungen der obersten Ebene stehen
/// für sie weiter im verwalteten Verzeichnis und in `OPENCODE_PERMISSION`.
///
/// Mutationsbeweis: ohne `ENV_MANAGED_CONFIG_DIR` in `env()`, mit einem
/// anderen Verzeichnis dort oder mit `policies` in jeder Datei statt nur in
/// `/etc/opencode` wird dieser Test rot.
#[test]
fn opencode_1_reads_its_managed_file_without_the_policies_of_version_two() {
    let adapter = OpenCodeAdapter::new();
    for ctx in version_two_contexts() {
        let env = env_map(adapter, &ctx);
        assert_eq!(ENV_MANAGED_CONFIG_DIR, "OPENCODE_TEST_MANAGED_CONFIG_DIR");
        assert_eq!(
            env.get(ENV_MANAGED_CONFIG_DIR).map(String::as_str),
            Some(OPENCODE_DIR)
        );
        assert_eq!(
            Path::new(CONFIG_DST).parent(),
            Some(Path::new(OPENCODE_DIR)),
            "OpenCode 1 reads opencode.json from its managed directory"
        );
        let version_one: Value =
            serde_json::from_slice(&file_at(adapter, &ctx, CONFIG_DST)).unwrap();
        let agent_dir = config_dst(&ctx.config_home());
        let user: Value =
            serde_json::from_slice(&file_at(adapter, &ctx, agent_dir.to_str().unwrap())).unwrap();
        for (place, doc) in [
            (CONFIG_DST, &version_one),
            (agent_dir.to_str().unwrap(), &user),
        ] {
            assert!(doc.get("policies").is_none(), "{place} carries policies");
            assert_eq!(
                doc["permission"],
                serde_json::from_str::<Value>(&permission_json().unwrap()).unwrap(),
                "{place}"
            );
        }
        assert!(env.contains_key("OPENCODE_PERMISSION"));
        // Keine Datei der Sitzung außer der von Fassung 2 trägt `policies`.
        for file in adapter.files(&ctx).unwrap() {
            let carries = String::from_utf8_lossy(&file.content).contains("\"policies\"");
            assert_eq!(
                carries,
                file.dst == Path::new(MANAGED_CONFIG_DST),
                "{}",
                file.dst.display()
            );
        }
    }
}

/// Die Sitzung von `OpenCode` 2 unter Linux (GitHub #277): das verwaltete
/// Verzeichnis `/etc/opencode`, das Fassung 2 unter Linux liest
/// (`ConfigDiscovery.systemDirectory`) und nach dem Projekt lädt, trägt die
/// Schranken; die Konfiguration des Projekts bleibt an, damit seine
/// `AGENTS.md` gilt.
///
/// Die Datei dort trägt die Richtlinien, die jedes Verbot für jeden Agenten
/// durchsetzen.
///
/// Mutationsbeweis: [`ENV_NO_PROJECT_CONFIG`] auch unter Linux, eine
/// fehlende Datei im verwalteten Verzeichnis, eine fehlende Richtlinie oder
/// eine `cli.json` unter den Dateien machen diesen Test rot.
#[cfg(target_os = "linux")]
#[test]
fn opencode_2_session_plan_on_linux() {
    let adapter = OpenCodeAdapter::new();
    for ctx in version_two_contexts() {
        let env = env_map(adapter, &ctx);
        assert_version_two_session(adapter, &ctx, &env);
        assert_eq!(MANAGED_CONFIG_DST, "/etc/opencode/opencode.json");
        let managed: Value =
            serde_json::from_slice(&file_at(adapter, &ctx, MANAGED_CONFIG_DST)).unwrap();
        assert_version_two_reads(&managed, MANAGED_CONFIG_DST);
        assert_managed_policies(&managed);
        for key in ENV_NO_PROJECT_CONFIG {
            assert!(
                !env.contains_key(key),
                "{key} would switch off the project's AGENTS.md under Linux"
            );
        }
    }
}

/// Die Sitzung von `OpenCode` 2 unter macOS (GitHub #277): Das verwaltete
/// Verzeichnis von Fassung 2 liegt dort unter `/Library/Application
/// Support/opencode`, das keine Sitzung beschreibt; beide Namen gegen die
/// Konfiguration des Projekts stehen auf `1`, das Fassung 2 als wahr liest
/// (`packages/cli/src/server-process.ts`, `truthy`).
///
/// Mutationsbeweis: ohne [`ENV_NO_PROJECT_CONFIG`] unter macOS wird dieser
/// Test rot.
#[cfg(target_os = "macos")]
#[test]
fn opencode_2_session_plan_on_macos() {
    let adapter = OpenCodeAdapter::new();
    for ctx in version_two_contexts() {
        let env = env_map(adapter, &ctx);
        assert_version_two_session(adapter, &ctx, &env);
        for key in ENV_NO_PROJECT_CONFIG {
            assert_eq!(
                env.get(key).map(String::as_str),
                Some("1"),
                "{key}: without it a cloned project outranks OPENCODE_CONFIG"
            );
        }
    }
}

/// Was die Sitzung von `OpenCode` 2 auf beiden Systemen gleich hat: die
/// Variablen, die Fassung 2 noch liest, die Datei hinter `OPENCODE_CONFIG`
/// und die Belegung der Oberfläche, die Fassung 2 aus `tui.json` in ihre
/// `cli.json` übernimmt.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn assert_version_two_session(
    adapter: OpenCodeAdapter,
    ctx: &AgentContext,
    env: &BTreeMap<String, String>,
) {
    // `OpenCode` 2 liest beide Schalter als `1` oder `true`.
    assert_eq!(
        env.get("OPENCODE_DISABLE_AUTOUPDATE").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        env.get("OPENCODE_DISABLE_MODELS_FETCH").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        env.get("OPENCODE_CONFIG").map(String::as_str),
        Some(CONFIG_DST)
    );
    let explicit: Value = serde_json::from_slice(&file_at(adapter, ctx, CONFIG_DST)).unwrap();
    assert_version_two_reads(&explicit, CONFIG_DST);
    if ctx.model_server().is_some() {
        assert_eq!(
            env.get("OPENCODE_MODELS_PATH").map(String::as_str),
            Some(MODELS_DST)
        );
        file_at(adapter, ctx, MODELS_DST);
    }

    let tui: Value = serde_json::from_slice(&file_at(
        adapter,
        ctx,
        tui_dst(&ctx.config_home()).to_str().unwrap(),
    ))
    .unwrap();
    assert_eq!(tui["keybinds"]["app_exit"], "ctrl+d,<leader>q");
    // Eine nur lesbare `cli.json` ließe jede Einstellung scheitern, die der
    // Mensch in der Oberfläche von Fassung 2 ändert; sie entsteht beim Start
    // aus `tui.json`.
    let files = adapter.files(ctx).unwrap();
    assert!(
        files
            .iter()
            .all(|file| file.dst.file_name() != Some(std::ffi::OsStr::new("cli.json"))),
        "the adapter writes a read-only cli.json"
    );
}

/// In der Sandbox fragt Humanitl, nicht `OpenCode` (HUM-308). Ein `ask` in
/// der Vorlage ließe den Menschen dieselbe Anfrage zweimal freigeben: erst
/// im Terminal des Agenten, dann in Intercept.
#[test]
fn opencode_does_not_ask_before_fetching_or_running_a_command() {
    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434")).with_models(vec!["qwen3".to_owned()]);
    let config: Value =
        serde_json::from_slice(&file_at(adapter, &ctx, CONFIG_DST)).expect("the config is JSON");
    let env = env_map(adapter, &ctx);
    let from_env: Value = serde_json::from_str(env.get("OPENCODE_PERMISSION").unwrap()).unwrap();

    for permission in [&config["permission"], &from_env] {
        for tool in ["webfetch", "bash"] {
            assert_eq!(
                permission[tool],
                Value::String("allow".to_owned()),
                "{tool} runs without a prompt of the agent: {permission}"
            );
        }
        // `edit` bleibt bei der Vorgabe von `OpenCode` (`"*": "allow"`). Ein
        // ausdrückliches `allow` stünde über dem `edit: deny` des Plan-Agenten.
        assert!(
            permission.get("edit").is_none(),
            "an explicit edit permission would make the plan agent write: {permission}"
        );
        // Kein Werkzeug fragt mehr; was gesperrt bleibt, bleibt gesperrt.
        let entries = permission.as_object().unwrap();
        assert!(
            entries.values().all(|value| value != "ask"),
            "no tool asks in the agent's own interface: {permission}"
        );
        assert_eq!(permission["websearch"], Value::String("deny".to_owned()));
        assert_eq!(
            permission["external_directory"],
            Value::String("deny".to_owned())
        );
    }
}

/// Die Vorgabefrist von `bash` wartet eine gehaltene Anfrage ab (HUM-308).
///
/// Mit den 120 Sekunden von `OpenCode` bräche ein `curl` nach zwei Minuten ab,
/// während die Karte bis zu `hold.timeout_secs` auf den Menschen wartet.
#[test]
fn opencode_bash_waits_at_least_as_long_as_the_hold() {
    const KEY: &str = "OPENCODE_EXPERIMENTAL_BASH_DEFAULT_TIMEOUT_MS";
    let adapter = OpenCodeAdapter::new();
    let with_hold = |timeout_secs: u64, ask_mode: AskMode| {
        let ctx = context(Some("http://192.168.1.50:11434")).with_hold(HoldConfig {
            timeout_secs,
            ask_mode,
            ..HoldConfig::default()
        });
        env_map(adapter, &ctx).get(KEY).cloned()
    };

    // Die Vorgabe des Produkts, 300 Sekunden: Frist plus 60 Sekunden Reserve.
    let default = with_hold(HoldConfig::default().timeout_secs, AskMode::Ui);
    assert_eq!(default.as_deref(), Some("360000"));
    let ms: u64 = default.unwrap().parse().unwrap();
    assert!(ms >= HoldConfig::default().timeout_secs * 1000);

    // `terminal` fragt ebenso einen Menschen; eine längere Frist zieht mit.
    assert_eq!(
        with_hold(1800, AskMode::Terminal).as_deref(),
        Some("1860000")
    );
    // Nie unter der Vorgabe von `OpenCode`, auch bei einer kurzen Frist.
    assert_eq!(with_hold(10, AskMode::Ui).as_deref(), Some("120000"));
    // Nie über dem, was ein JavaScript-Zeitgeber fasst.
    let huge: u64 = with_hold(u64::MAX, AskMode::Ui).unwrap().parse().unwrap();
    assert!(huge < 2_147_483_647, "{huge}");
    // Ohne Frage gibt es nichts abzuwarten: die Vorgabe von `OpenCode` bleibt.
    assert_eq!(with_hold(300, AskMode::None), None);
}

#[test]
fn opencode_default_rules_are_bundled() {
    let adapter = OpenCodeAdapter::new();
    let (rules, warnings) =
        humanitl_rules::parse_rules(adapter.default_rules()).expect("the bundled rules parse");
    assert!(
        warnings.is_empty(),
        "the bundled rules are free of warnings: {warnings:?}"
    );
    assert!(!rules.is_empty());
    // Den Vermerk setzt der Lader, nicht die Datei: `RuleSet::add_bundled`
    // erzwingt ihn beim Einhaengen, und nur so kann sich keine `rules.yaml` und
    // kein Profil den ersten Rang der Durchreiche selbst ausstellen (HUM-104,
    // `backlog/CONVENTIONS.md` 4.5).
    for rule in rules.iter() {
        assert!(!rule.bundled, "rule {} marks itself bundled", rule.id);
    }
    let mut loaded = humanitl_rules::RuleSet::new();
    loaded.add_bundled(rules.iter().cloned());
    for rule in loaded.iter() {
        assert!(rule.bundled, "rule {} is not marked bundled", rule.id);
    }
}

/// Jeder erzeugte Endpunkt bekommt genau seine Methode, in einer Regel je
/// Methode mit fester Id (HUM-568).
#[test]
fn opencode_passthrough_gives_each_endpoint_its_method() {
    let llm = LlmConfig {
        endpoint: Some(url::Url::parse("http://192.168.1.50:11434").unwrap()),
        ..LlmConfig::default()
    };
    let rules = OpenCodeAdapter::new().llm_passthrough(&llm);
    let [post, get] = rules.as_slice() else {
        panic!("one rule for POST, one for GET: {rules:?}");
    };
    assert_eq!(
        post.id.to_string(),
        "01920000-0000-7000-8000-0000000000ff",
        "the id is fixed so that every part of the system means the same rule"
    );
    assert_eq!(get.id.to_string(), "01920000-0000-7000-8000-0000000000fe");
    let exact = |paths: &[&str]| {
        paths
            .iter()
            .map(|path| humanitl_core::exact_path_entry(path))
            .collect::<Vec<_>>()
    };
    let gets: Vec<&str> = OPENAI_GET_PATHS
        .iter()
        .chain(OLLAMA_GET_PATHS)
        .copied()
        .collect();
    let posts: Vec<&str> = OPENAI_INFERENCE_PATHS
        .iter()
        .chain(OLLAMA_INFERENCE_PATHS)
        .copied()
        .filter(|path| !gets.contains(path))
        .collect();
    assert_eq!(post.matcher.methods, Some(vec![Method::POST]));
    assert_eq!(
        post.matcher.path_prefixes,
        exact(&posts),
        "both surface prefixes of llm.passthrough_paths are narrowed to exact inference endpoints"
    );
    assert_eq!(get.matcher.methods, Some(vec![Method::GET]));
    assert_eq!(get.matcher.path_prefixes, exact(&gets));
}

#[test]
fn opencode_passthrough_rule_matches_only_the_endpoint() {
    let adapter = OpenCodeAdapter::new();
    let llm = LlmConfig {
        endpoint: Some(url::Url::parse("http://192.168.1.50:11434").unwrap()),
        ..LlmConfig::default()
    };
    let rules = adapter.llm_passthrough(&llm);
    let [post, get] = rules.as_slice() else {
        panic!("one rule for POST, one for GET: {rules:?}");
    };

    for rule in [post, get] {
        assert_eq!(rule.action, Action::Allow);
        assert!(rule.bundled);
        assert!(
            rule.allow_private,
            "the model usually lives on a private address; without this the proxy refuses it"
        );
        assert!(!rule.stream, "the request body is buffered, never streamed");
        assert_eq!(
            rule.matcher.host,
            HostPattern::Exact(HostName::parse("192.168.1.50").unwrap())
        );
        assert_eq!(rule.matcher.port, Some(11434));
        assert_eq!(rule.matcher.scheme, Some(Scheme::Http));
        assert!(
            rule.passthrough_llm,
            "the proxy recognises the declared exception by this flag, not by the id"
        );
        assert_eq!(
            rule.matcher.path, None,
            "the boundary is the prefix list, not a regex"
        );
    }
    let set = RuleSet::from_rules(rules.clone());
    let now = jiff::Timestamp::now();
    let session = SessionId::nil();
    let endpoint = HostName::parse("192.168.1.50").unwrap();
    let other_host = HostName::parse("192.168.1.51").unwrap();

    for (host, method, path, port, expected_allow) in [
        (&endpoint, Method::POST, "/v1/chat/completions", 11434, true),
        (&endpoint, Method::GET, "/v1/models", 11434, true),
        (&endpoint, Method::POST, "/api/chat", 11434, true),
        (&endpoint, Method::POST, "/api/show", 11434, true),
        (&endpoint, Method::GET, "/api/tags", 11434, true),
        (&endpoint, Method::GET, "/api/ps", 11434, true),
        (&endpoint, Method::GET, "/api/version", 11434, true),
        // Jeder Endpunkt nur mit seiner Methode (HUM-568).
        (&endpoint, Method::GET, "/v1/chat/completions", 11434, false),
        (&endpoint, Method::GET, "/v1/responses", 11434, false),
        (&endpoint, Method::POST, "/v1/models", 11434, false),
        (&endpoint, Method::GET, "/api/chat", 11434, false),
        (&endpoint, Method::GET, "/api/show", 11434, false),
        (&endpoint, Method::POST, "/api/tags", 11434, false),
        (&endpoint, Method::POST, "/api/version", 11434, false),
        (&endpoint, Method::POST, "/admin", 11434, false),
        // Modelle nachladen, anlegen und löschen ändern den Server. Sie
        // gehören nicht in die eine Regel, die nicht gehalten wird.
        (&endpoint, Method::POST, "/api/pull", 11434, false),
        (&endpoint, Method::POST, "/api/create", 11434, false),
        (&endpoint, Method::DELETE, "/api/delete", 11434, false),
        (
            &endpoint,
            Method::POST,
            "/api/blobs/sha256:aa",
            11434,
            false,
        ),
        // Dasselbe unter `/v1/`: Dateien ablegen, Vektorspeicher anlegen,
        // feinabstimmen und LoRA-Adapter laden sind keine Inferenz.
        (&endpoint, Method::POST, "/v1/files", 11434, false),
        (&endpoint, Method::POST, "/v1/vector_stores", 11434, false),
        (
            &endpoint,
            Method::POST,
            "/v1/fine_tuning/jobs",
            11434,
            false,
        ),
        (
            &endpoint,
            Method::POST,
            "/v1/load_lora_adapter",
            11434,
            false,
        ),
        (&endpoint, Method::POST, "/v1/models/../files", 11434, false),
        // Und auch nicht über einen Umweg, den erst der Server auflöst.
        (&endpoint, Method::POST, "/api/chat/../pull", 11434, false),
        (&endpoint, Method::POST, "/v1/x", 8080, false),
        (&other_host, Method::POST, "/v1/x", 11434, false),
        (&endpoint, Method::DELETE, "/v1/x", 11434, false),
    ] {
        let key = RequestKey::new(host, &method, path, Scheme::Http, port);
        let verdict = set.evaluate(&key, now, session);
        let allowed = matches!(
            verdict,
            Verdict::Matched {
                action: Action::Allow,
                ..
            }
        );
        assert_eq!(
            allowed, expected_allow,
            "{method} http://{host}:{port}{path} came out as {verdict:?}"
        );
    }
}

/// HUM-261: Der `curl` von `LLM_004` und die Notiz der Durchreiche tragen
/// weder Benutzer noch Passwort aus `llm.endpoint`, und der `curl` nennt die
/// Adresse als ein Wort der Shell: `;` und `$(…)` im Pfad führen beim
/// Einfügen keinen zweiten Befehl aus.
#[test]
fn opencode_fixes_carry_no_credentials_and_quote_the_address() {
    let adapter = OpenCodeAdapter::new();
    let endpoint = "http://user:pw-geheim@llm.example.net:8080/a;id;$(id)/v1?token=geheim";
    let fix = adapter
        .preflight(&context(Some(endpoint)))
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "LLM_004")
        .and_then(|diagnostic| diagnostic.fix);
    assert_eq!(
        fix,
        Some(humanitl_core::FixAction::CopyCommand(
            "curl -sS 'http://llm.example.net:8080/a;id;$(id)/v1/models'".to_owned()
        ))
    );

    let llm = LlmConfig {
        endpoint: Some(url::Url::parse(endpoint).unwrap()),
        ..LlmConfig::default()
    };
    let rules = adapter.llm_passthrough(&llm);
    assert!(!rules.is_empty(), "a rule for an endpoint");
    for rule in rules {
        let note = rule.note.unwrap_or_default();
        assert!(note.contains("llm.example.net"), "{note}");
        assert!(!note.contains("geheim") && !note.contains("user"), "{note}");
    }
}

/// HUM-261: Die erzeugten Inferenz-Endpunkte gelten genau. Eine Query
/// ändert daran nichts; ein Pfad darunter, ein `/` am Ende oder eine kodierte
/// Schreibweise ist ein anderer Pfad und wird gehalten.
#[test]
fn opencode_passthrough_endpoints_match_exactly() {
    let llm = LlmConfig {
        endpoint: Some(url::Url::parse("http://192.168.1.50:11434").unwrap()),
        ..LlmConfig::default()
    };
    let set = RuleSet::from_rules(OpenCodeAdapter::new().llm_passthrough(&llm));
    let host = HostName::parse("192.168.1.50").unwrap();
    for (method, path, expected_allow) in [
        (Method::POST, "/v1/chat/completions?x=1", true),
        (Method::GET, "/api/tags?x=1", true),
        (Method::POST, "/v1/models/delete", false),
        (Method::POST, "/v1/models%2Fdelete", false),
        (Method::POST, "/v1/chat/completions/", false),
        (Method::POST, "/api/chat/x", false),
    ] {
        let key = RequestKey::new(&host, &method, path, Scheme::Http, 11434);
        let allowed = matches!(
            set.evaluate(&key, jiff::Timestamp::now(), SessionId::nil()),
            Verdict::Matched {
                action: Action::Allow,
                ..
            }
        );
        assert_eq!(allowed, expected_allow, "{method} {path}");
    }
}

/// HUM-261: Ein Endpunkt hinter einem Pfad-Präfix ist die Basis der
/// OpenAI-kompatiblen API, wie `OpenCode` seine `baseURL` liest. Der Agent
/// bekommt genau diese Basis, und der Vorschlag zu `LLM_004` fragt die
/// Modellliste darunter, nie eine zusammengesetzte Adresse wie `/api/api/…`.
#[test]
fn opencode_keeps_the_path_prefix_of_the_endpoint() {
    let adapter = OpenCodeAdapter::new();
    for (endpoint, base) in [
        (
            "https://llm.example.net/api/v1/",
            "https://llm.example.net/api/v1",
        ),
        (
            "https://llm.example.net/api/v1",
            "https://llm.example.net/api/v1",
        ),
        (
            "https://llm.example.net/api",
            "https://llm.example.net/api/v1",
        ),
    ] {
        let ctx = context(Some(endpoint)).with_models(vec!["m".to_owned()]);
        let doc: Value = serde_json::from_slice(&file_at(adapter, &ctx, CONFIG_DST)).unwrap();
        assert_eq!(
            doc["provider"][PROVIDER_ID]["options"]["baseURL"],
            Value::String(base.to_owned()),
            "for {endpoint}"
        );

        let placeholder = context(Some(endpoint));
        let fix = adapter
            .preflight(&placeholder)
            .into_iter()
            .find(|diagnostic| diagnostic.code.as_str() == "LLM_004")
            .and_then(|diagnostic| diagnostic.fix);
        assert_eq!(
            fix,
            Some(humanitl_core::FixAction::CopyCommand(format!(
                "curl -sS {base}/models"
            ))),
            "for {endpoint}"
        );
    }
}

/// HUM-261: Hinter einem Pfad-Präfix gilt die Durchreiche für die
/// Inferenz-Endpunkte unter der Basis, denn dorthin schickt der Agent. Die
/// Wurzel-Formen `/v1/…` und die Ollama-Endpunkte `/api/chat` und so fort
/// gelten dort nicht; was den Server verändert, bleibt gehalten.
#[test]
fn opencode_passthrough_follows_the_path_prefix() {
    let adapter = OpenCodeAdapter::new();
    let llm = LlmConfig {
        endpoint: Some(url::Url::parse("https://llm.example.net/api/v1/").unwrap()),
        ..LlmConfig::default()
    };
    let rules = adapter.llm_passthrough(&llm);
    assert!(!rules.is_empty(), "a rule for an endpoint");
    for rule in &rules {
        assert_eq!(rule.matcher.port, Some(443));
        assert_eq!(rule.matcher.scheme, Some(Scheme::Https));
    }

    let set = RuleSet::from_rules(rules);
    let now = jiff::Timestamp::now();
    let host = HostName::parse("llm.example.net").unwrap();
    for (method, path, expected_allow) in [
        (Method::POST, "/api/v1/chat/completions", true),
        (Method::POST, "/api/v1/chat/completions?x=1", true),
        (Method::POST, "/api/v1/completions", true),
        (Method::POST, "/api/v1/responses", true),
        (Method::POST, "/api/v1/embeddings", true),
        (Method::GET, "/api/v1/models", true),
        // Genau der Endpunkt, kein Pfad darunter (HUM-261).
        (Method::GET, "/api/v1/models/m", false),
        (Method::POST, "/api/v1/models/delete", false),
        (Method::POST, "/api/v1/models%2Fdelete", false),
        (Method::POST, "/api/v1/models/./delete", false),
        // Was den Server verändert, bleibt gehalten, auch unter dem Präfix.
        (Method::POST, "/api/v1/files", false),
        (Method::POST, "/api/v1/fine_tuning/jobs", false),
        (Method::POST, "/api/v1/models/../files", false),
        // Die Wurzel-Formen fragt der Agent bei diesem Endpunkt nie.
        (Method::POST, "/v1/chat/completions", false),
        (Method::POST, "/api/chat", false),
        (Method::GET, "/api/tags", false),
        (Method::GET, "/api/api/tags", false),
    ] {
        let key = RequestKey::new(&host, &method, path, Scheme::Https, 443);
        let allowed = matches!(
            set.evaluate(&key, now, SessionId::nil()),
            Verdict::Matched {
                action: Action::Allow,
                ..
            }
        );
        assert_eq!(allowed, expected_allow, "{method} {path}");
    }
}

/// Ein Pfad, den der Mensch selbst in `llm.passthrough_paths` schreibt,
/// bleibt ein Präfix mit `POST` und `GET` in einer eigenen dritten Regel:
/// Welche Methode er dort braucht, weiß nur er (HUM-568). Die erzeugten
/// Endpunkte behalten ihre eine Methode.
#[test]
fn opencode_passthrough_keeps_both_methods_on_own_paths_only() {
    let llm = LlmConfig {
        endpoint: Some(url::Url::parse("http://192.168.1.50:11434").unwrap()),
        passthrough_paths: vec!["/v1/".to_owned(), "/api/pull".to_owned()],
        ..LlmConfig::default()
    };
    let rules = OpenCodeAdapter::new().llm_passthrough(&llm);
    let [post, get, own] = rules.as_slice() else {
        panic!("three rules: {rules:?}");
    };
    assert_eq!(post.matcher.methods, Some(vec![Method::POST]));
    assert_eq!(get.matcher.methods, Some(vec![Method::GET]));
    assert_eq!(get.matcher.path_prefixes, ["/v1/models?"]);
    assert_eq!(own.id.to_string(), "01920000-0000-7000-8000-0000000000fd");
    assert_eq!(own.matcher.methods, Some(vec![Method::POST, Method::GET]));
    assert_eq!(own.matcher.path_prefixes, ["/api/pull"]);
    let set = RuleSet::from_rules(rules.clone());
    let host = HostName::parse("192.168.1.50").unwrap();
    for (method, path, expected_allow) in [
        (Method::POST, "/api/pull", true),
        (Method::GET, "/api/pull", true),
        (Method::POST, "/v1/chat/completions", true),
        (Method::GET, "/v1/chat/completions", false),
        (Method::POST, "/v1/models", false),
        // `/api/` steht nicht in der Liste: kein Ollama-Endpunkt.
        (Method::POST, "/api/chat", false),
    ] {
        let key = RequestKey::new(&host, &method, path, Scheme::Http, 11434);
        let allowed = matches!(
            set.evaluate(&key, jiff::Timestamp::now(), SessionId::nil()),
            Verdict::Matched {
                action: Action::Allow,
                ..
            }
        );
        assert_eq!(allowed, expected_allow, "{method} {path}");
    }

    // Nur eigene Pfade: keine leere Regel für die erzeugten Endpunkte.
    let only_own = LlmConfig {
        passthrough_paths: vec!["/custom/infer".to_owned()],
        ..llm
    };
    let rules = OpenCodeAdapter::new().llm_passthrough(&only_own);
    let [own] = rules.as_slice() else {
        panic!("one rule: {rules:?}");
    };
    assert_eq!(own.matcher.path_prefixes, ["/custom/infer"]);
}

#[test]
fn opencode_passthrough_needs_an_endpoint() {
    let adapter = OpenCodeAdapter::new();
    assert!(
        adapter.llm_passthrough(&LlmConfig::default()).is_empty(),
        "without llm.endpoint there is nothing to let through"
    );
}

#[test]
fn the_registry_knows_opencode() {
    let registry = AdapterRegistry::builtin();
    assert_eq!(
        registry.ids(),
        vec!["opencode", "pi", "claude", "codex", "agy"]
    );
    let adapter = registry.get("opencode").expect("the builtin adapter");
    assert_eq!(adapter.id(), "opencode");
    assert!(
        adapter.is_fullscreen_tui(),
        "OpenCode is a full-screen TUI; `--ask terminal` refuses it (CLI_002)"
    );
    assert!(registry.get("aider").is_none());
}

/// Ein Verzeichnis mit einer ausführbaren Datei `opencode` darin.
///
/// Gibt den Pfad und das `TempDir` zurück; das Verzeichnis verschwindet, sobald
/// der zweite Wert fällt.
fn bin_dir_with_opencode() -> (OsString, tempfile::TempDir) {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("opencode");
    std::fs::write(&binary, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    (OsString::from(dir.path()), dir)
}

// --- Integration: eine echte Sandbox mit den Dateien des Adapters ------------

/// Startet die Sandbox mit dem Beitrag des Adapters und sieht nach, was drin
/// ankommt (HUM-037, Abschnitt Tests).
///
/// Kein `#[ignore]`: `bwrap` ist auf dem Entwicklerrechner und im
/// Escape-Job da, und ohne diesen Test prüft nichts im Repository, dass eine
/// Sandbox **mit** Adapter-Dateien die drei Garantien hält. Fehlt `bwrap`,
/// sagt der Test das auf `stderr` und endet grün — genauso wie die übrigen
/// Launcher-Tests.
// Braucht das Linux-Sandbox-Backend; unter CI wäre sein Fehlen ein Fehler (HUM-312).
#[cfg(target_os = "linux")]
#[test]
fn the_adapter_files_arrive_in_a_real_sandbox_and_the_guarantees_hold() {
    let Some((fx, backend)) =
        sandbox_or_skip("the_adapter_files_arrive_in_a_real_sandbox_and_the_guarantees_hold")
    else {
        return;
    };

    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434")).with_models(vec!["qwen3".to_owned()]);
    let mut session = fx.context(&[
        "sh",
        "-c",
        "cat /etc/humanitl/opencode/opencode.json; echo ---MARK---; env | grep OPENCODE_ | sort; \
         echo ---BRIEFING---; cat /home/agent/.config/opencode/AGENTS.md",
    ]);
    session.files = adapter.files(&ctx).expect("the adapter renders its files");
    session.session_env.extend(adapter.env(&ctx));

    let plan = backend
        .plan(&humanitl_sandbox::PlanRequest::new(
            &fx.profile,
            &session,
            &captured(),
        ))
        .expect("the plan builds");
    let handle = backend.launch(&plan).expect("bwrap starts");

    let checks = backend.isolation_check(&handle);
    let status = handle
        .wait_timeout(std::time::Duration::from_secs(30))
        .expect("the sandbox ends in time")
        .expect("bwrap ran the command");
    let output = handle.output().expect("captured");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        status.success(),
        "{status}: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let (config, rest) = stdout.split_once("---MARK---\n").expect("the marker");
    let (env, briefing_text) = rest
        .split_once("---BRIEFING---\n")
        .expect("the second marker");
    let parsed: Value = serde_json::from_str(config.trim()).expect("the config arrived as JSON");
    assert_eq!(
        parsed["provider"][PROVIDER_ID]["options"]["baseURL"],
        Value::String("http://192.168.1.50:11434/v1".to_owned()),
        "the endpoint of the user is in the file the agent reads"
    );
    assert!(
        env.contains("OPENCODE_DISABLE_AUTOUPDATE=true"),
        "the environment of the adapter arrived: {env}"
    );
    assert!(
        env.contains("OPENCODE_MODELS_PATH=/etc/humanitl/opencode/models.json"),
        "the catalog points at the bundled file: {env}"
    );
    assert!(
        !env.contains("OPENCODE_MODELS_URL"),
        "nothing points the catalog at the network: {env}"
    );

    // Die Einweisung liegt dort, wo `OpenCode` seine globale Instruktionsdatei
    // sucht, und trägt die Werte dieser Sitzung (HUM-071).
    assert!(
        briefing_text.contains("Blocked by Humanitl."),
        "the briefing arrived in the sandbox: {briefing_text:?}"
    );
    assert!(
        briefing_text.contains("192.168.1.50:11434"),
        "the briefing names the endpoint of this session: {briefing_text:?}"
    );
    assert!(
        !briefing_text.contains('{'),
        "no placeholder survives into the sandbox: {briefing_text:?}"
    );

    // Der eigentliche Punkt: die drei Garantien halten auch mit den sechs
    // zusätzlichen Bindungen des Adapters.
    assert_eq!(checks.len(), 3, "{checks:?}");
    for check in &checks {
        assert!(
            check.passed,
            "guarantee {:?} failed with adapter files: {check:?}",
            check.check
        );
    }
}

/// Die Adapter-Dateien sind in der Sandbox nicht beschreibbar, und `/work`
/// bleibt frei von ihnen.
// Braucht das Linux-Sandbox-Backend; unter CI wäre sein Fehlen ein Fehler (HUM-312).
#[cfg(target_os = "linux")]
#[test]
fn the_adapter_files_are_read_only_and_work_stays_clean() {
    let Some((fx, backend)) =
        sandbox_or_skip("the_adapter_files_are_read_only_and_work_stays_clean")
    else {
        return;
    };

    // Ohne eine Datei im Projekt bewiese ein leeres `ls -A /work` nichts: die
    // Zusicherungen unten wären auch dann wahr, wenn die Sandbox gar nicht
    // gelaufen wäre.
    std::fs::write(fx.work.join("canary.txt"), b"canary\n").expect("canary");

    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434")).with_models(vec!["qwen3".to_owned()]);
    let mut session = fx.context(&[
        "sh",
        "-c",
        "echo x > /etc/humanitl/opencode/opencode.json 2>&1; echo \"config_rc=$?\"; \
         echo y > /home/agent/.config/opencode/AGENTS.md 2>&1; echo \"briefing_rc=$?\"; \
         ls -A /work",
    ]);
    session.files = adapter.files(&ctx).expect("the adapter renders its files");

    let plan = backend
        .plan(&humanitl_sandbox::PlanRequest::new(
            &fx.profile,
            &session,
            &captured(),
        ))
        .expect("the plan builds");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let _ = handle
        .wait_timeout(std::time::Duration::from_secs(30))
        .expect("the sandbox ends in time");
    let output = handle.output().expect("captured");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();

    assert!(
        stdout.contains("canary.txt"),
        "the sandbox really ran and really saw the project: {stdout:?}"
    );
    assert!(
        !stdout.contains("config_rc=0"),
        "the agent must not be able to rewrite its own configuration: {stdout}"
    );
    // Dasselbe für die Einweisung: sie ist der Text, an dem der Agent sein
    // Bild der Umgebung ausrichtet, und ein Agent, der ihn umschreiben kann,
    // kann sich selbst etwas anderes erzählen (HUM-071).
    assert!(
        !stdout.contains("briefing_rc=0"),
        "the agent must not be able to rewrite its own briefing: {stdout}"
    );
    assert!(
        !stdout.contains("opencode.json"),
        "nothing of the adapter lands in the project directory: {stdout}"
    );
    assert!(
        !stdout.contains("AGENTS.md"),
        "the briefing never lands in the project directory: {stdout}"
    );
}

/// `/etc` und die verwalteten Konfigurationsverzeichnisse darin lassen sich
/// in der Sandbox weder beschreiben noch umbenennen: Die Wurzel der Sandbox
/// ist nach allen Einhängungen nur lesbar. Das Home des Agenten, `/tmp` und
/// `/work` bleiben beschreibbar.
///
/// Mutationsbeweis: ohne `--remount-ro /` in `to_bwrap_line` wird dieser
/// Test rot.
// Braucht das Linux-Sandbox-Backend; unter CI wäre sein Fehlen ein Fehler (HUM-312).
#[cfg(target_os = "linux")]
#[test]
fn the_managed_directories_stay_as_planned_and_home_tmp_and_work_stay_writable() {
    let Some((fx, backend)) = sandbox_or_skip(
        "the_managed_directories_stay_as_planned_and_home_tmp_and_work_stay_writable",
    ) else {
        return;
    };

    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434")).with_models(vec!["qwen3".to_owned()]);
    let mut session = fx.context(&[
        "sh",
        "-c",
        "try() { name=$1; shift; \"$@\" 2>/dev/null; echo \"$name=$?\"; }; \
         try new_managed touch /etc/opencode/new.json; \
         try new_humanitl touch /etc/humanitl/opencode/new.json; \
         try new_etc touch /etc/new; \
         try mv_managed mv /etc/opencode /etc/opencode.moved; \
         try mv_humanitl mv /etc/humanitl /etc/humanitl.moved; \
         try mv_etc mv /etc /etc.moved; \
         try tmp touch /tmp/written; \
         try home touch /home/agent/written; \
         try work touch /work/written; \
         test -f /etc/opencode/opencode.json; echo \"managed_file=$?\"",
    ]);
    session.files = adapter.files(&ctx).expect("the adapter renders its files");

    let plan = backend
        .plan(&humanitl_sandbox::PlanRequest::new(
            &fx.profile,
            &session,
            &captured(),
        ))
        .expect("the plan builds");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let _ = handle
        .wait_timeout(std::time::Duration::from_secs(30))
        .expect("the sandbox ends in time");
    let output = handle.output().expect("captured");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let result = |name: &str| {
        stdout
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}=")))
            .unwrap_or_else(|| panic!("no {name} in {stdout:?}"))
            .to_owned()
    };

    for name in [
        "new_managed",
        "new_humanitl",
        "new_etc",
        "mv_managed",
        "mv_humanitl",
        "mv_etc",
    ] {
        assert_ne!(result(name), "0", "{name} succeeded: {stdout}");
    }
    for name in ["tmp", "home", "work", "managed_file"] {
        assert_eq!(result(name), "0", "{name} failed: {stdout}");
    }
    assert!(
        fx.work.join("written").exists(),
        "a write to /work reaches the project"
    );
}

/// Ein eigenes `HOME` außerhalb jeder Einhängung (`sandbox.env` oder das
/// `[env]` eines Profils) bekommt ein eigenes tmpfs: Der Agent schreibt dort,
/// seine Dateien liegen darin, und `/etc` bleibt nur lesbar. Ein `HOME` an
/// einem geschützten Ort verweigert den Start mit `SANDBOX_006`.
///
/// Mutationsbeweis: ohne das tmpfs für das Home in `to_bwrap_line` scheitert
/// das Schreiben ins Home; ohne `check_agent_dirs` in `plan` startet die
/// Sitzung mit `HOME` unter `/etc`.
// Braucht das Linux-Sandbox-Backend; unter CI wäre sein Fehlen ein Fehler (HUM-312).
#[cfg(target_os = "linux")]
#[test]
fn a_foreign_home_gets_its_own_writable_mount_and_a_protected_one_is_refused() {
    let Some((fx, backend)) = sandbox_or_skip(
        "a_foreign_home_gets_its_own_writable_mount_and_a_protected_one_is_refused",
    ) else {
        return;
    };

    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["qwen3".to_owned()])
        .with_home(PathBuf::from("/home/other"));
    let mut session = fx.context(&[
        "sh",
        "-c",
        "try() { name=$1; shift; \"$@\" 2>/dev/null; echo \"$name=$?\"; }; \
         try home touch \"$HOME/written\"; \
         try config test -f /home/other/.config/opencode/opencode.json; \
         try new_etc touch /etc/new; \
         try mv_etc mv /etc /etc.moved; \
         echo \"home_is=$HOME\"",
    ]);
    session.files = adapter.files(&ctx).expect("the adapter renders its files");
    session
        .session_env
        .push(("HOME".to_owned(), "/home/other".to_owned()));

    let plan = backend
        .plan(&humanitl_sandbox::PlanRequest::new(
            &fx.profile,
            &session,
            &captured(),
        ))
        .expect("the plan builds");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let _ = handle
        .wait_timeout(std::time::Duration::from_secs(30))
        .expect("the sandbox ends in time");
    let output = handle.output().expect("captured");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let result = |name: &str| {
        stdout
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}=")))
            .unwrap_or_else(|| panic!("no {name} in {stdout:?}"))
            .to_owned()
    };
    assert_eq!(result("home_is"), "/home/other", "{stdout}");
    assert_eq!(
        result("home"),
        "0",
        "the foreign home is writable: {stdout}"
    );
    assert_eq!(
        result("config"),
        "0",
        "the adapter file lies in it: {stdout}"
    );
    assert_ne!(result("new_etc"), "0", "/etc stays read-only: {stdout}");
    assert_ne!(result("mv_etc"), "0", "/etc stays in place: {stdout}");

    for protected in [
        "/etc/agent",
        "/usr/agent",
        "/run/humanitl/agent",
        "/",
        "/home",
    ] {
        let mut refused = fx.context(&["true"]);
        refused
            .session_env
            .push(("HOME".to_owned(), protected.to_owned()));
        let err = backend
            .plan(&humanitl_sandbox::PlanRequest::new(
                &fx.profile,
                &refused,
                &captured(),
            ))
            .expect_err("a protected home is refused");
        assert_eq!(err.code.as_str(), "SANDBOX_006", "{protected}: {}", err.why);
        assert!(err.why.contains("HOME"), "{protected}: {}", err.why);
    }
}

/// Nach dem Start ist das Projektverzeichnis byte-identisch.
///
/// Das ist das Akzeptanzkriterium des Issues und zugleich der Grund, warum die
/// Einweisung im Heimatverzeichnis liegt: `OpenCode` liest die `AGENTS.md` des
/// Projekts zusätzlich, und was Humanitl dort ablegte, käme in den nächsten
/// Commit des Nutzers (ADR-0014).
// Braucht das Linux-Sandbox-Backend; unter CI wäre sein Fehlen ein Fehler (HUM-312).
#[cfg(target_os = "linux")]
#[test]
fn the_briefing_leaves_the_project_directory_byte_identical() {
    let Some((fx, backend)) =
        sandbox_or_skip("the_briefing_leaves_the_project_directory_byte_identical")
    else {
        return;
    };

    std::fs::create_dir_all(fx.work.join("src")).expect("src");
    std::fs::write(fx.work.join("README.md"), b"# project\n").expect("readme");
    std::fs::write(fx.work.join("src/main.rs"), b"fn main() {}\n").expect("source");
    let before = tree_snapshot(&fx.work);

    let adapter = OpenCodeAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434"));
    let mut session = fx.context(&[
        "sh",
        "-c",
        "cat /home/agent/.config/opencode/AGENTS.md >/dev/null; ls -A /work",
    ]);
    session.files = adapter.files(&ctx).expect("the adapter renders its files");

    let plan = backend
        .plan(&humanitl_sandbox::PlanRequest::new(
            &fx.profile,
            &session,
            &captured(),
        ))
        .expect("the plan builds");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let status = handle
        .wait_timeout(std::time::Duration::from_secs(30))
        .expect("the sandbox ends in time")
        .expect("bwrap ran the command");
    let output = handle.output().expect("captured");
    assert!(
        status.success(),
        "{status}: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        stdout.contains("README.md") && stdout.contains("src"),
        "the sandbox really ran and really saw the project: {stdout:?}"
    );
    assert_eq!(
        tree_snapshot(&fx.work),
        before,
        "the project directory changed while the sandbox ran"
    );
}

/// Jeder Pfad unter `root` mit seinem Inhalt, sortiert.
///
/// Der Vergleich ist byteweise und nicht über eine Prüfsumme: die Bäume hier
/// sind winzig, und ein Unterschied soll in der Meldung des Tests stehen und
/// nicht als zwei ungleiche Zahlen.
fn tree_snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).expect("the work directory is readable");
        for entry in entries {
            let entry = entry.expect("a directory entry");
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .expect("below the root")
                .to_path_buf();
            if entry.file_type().expect("a file type").is_dir() {
                out.push((relative, Vec::new()));
                stack.push(path);
            } else {
                out.push((relative, std::fs::read(&path).expect("a readable file")));
            }
        }
    }
    out.sort();
    out
}

/// Fixture und `bwrap`, oder ein ausdrücklicher Übersprung.
///
/// Ein Test, der still nichts prüft, ist schlimmer als keiner: Er meldet
/// grün und belegt nichts, und niemand sieht den Unterschied. Fehlt hier
/// etwas, steht der Grund als `SKIP <test>: <grund>` auf `stderr`, und unter
/// CI ist es ein Fehlschlag — dort sind `bwrap` und der Shim zugesagt
/// (`.github/workflows/ci.yml`, Job `rust-check` installiert `bubblewrap`).
/// Dasselbe Muster wie `sandbox_required` in `bin/humanitl/tests/cli.rs`
/// (Codex-Befund vom 2026-09-04).
fn sandbox_or_skip(test: &str) -> Option<(Fixture, humanitl_sandbox::Backend)> {
    let fixture = match Fixture::new() {
        Ok(fixture) => fixture,
        Err(why) => return skip(test, &why),
    };
    match fixture.backend() {
        Ok(backend) => Some((fixture, backend)),
        Err(why) => skip(test, &why),
    }
}

/// Meldet den Übersprung und verlangt ihn unter CI nicht zu geben.
fn skip<T>(test: &str, why: &str) -> Option<T> {
    assert!(
        std::env::var_os("CI").is_none(),
        "under CI this test must run, it is the only place that proves the adapter files \
         reach a real sandbox: {test} would skip because {why}. Install bubblewrap \
         (apt-get install -y bubblewrap), allow unprivileged user namespaces \
         (sysctl -w kernel.apparmor_restrict_unprivileged_userns=0) and build the \
         workspace (cargo build --workspace) so humanitl-shim sits next to the test binary."
    );
    eprintln!("SKIP {test}: {why}");
    None
}

/// Die Umgebung für einen echten Lauf: Platzhalter für Socket, CA und Shim.
struct Fixture {
    _dir: tempfile::TempDir,
    profile: SandboxProfile,
    work: PathBuf,
    socket: PathBuf,
    ca: PathBuf,
    ca_bundle: PathBuf,
    shim: PathBuf,
    paths: humanitl_config::Paths,
}

impl Fixture {
    /// Die Umgebung, oder der Grund, warum es sie hier nicht gibt.
    fn new() -> Result<Self, String> {
        let why = |what: &str, err: &dyn std::fmt::Display| format!("{what}: {err}");
        let dir = tempfile::tempdir().map_err(|err| why("no temporary directory", &err))?;
        let root = dir.path().to_path_buf();
        let work = root.join("work");
        std::fs::create_dir_all(&work).map_err(|err| why("no work directory", &err))?;
        // Die eine Tür liegt im Proxy-Verzeichnis der Laufzeit und trägt
        // 0600; alles andere lehnt der Planer mit `SANDBOX_006` ab.
        let paths = humanitl_config::Paths::new(
            humanitl_config::Env::from_process()
                .with("XDG_RUNTIME_DIR", root.join("run").to_string_lossy()),
        );
        let socket = paths.proxy_socket();
        let socket_dir = socket
            .parent()
            .ok_or_else(|| "the proxy socket has no directory".to_owned())?;
        std::fs::create_dir_all(socket_dir).map_err(|err| why("no runtime directory", &err))?;
        drop(
            std::os::unix::net::UnixListener::bind(&socket)
                .map_err(|err| why("no placeholder socket", &err))?,
        );
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))
            .map_err(|err| why("the placeholder socket keeps its mode", &err))?;
        let ca = root.join("ca.crt");
        std::fs::write(&ca, b"# ca\n").map_err(|err| why("no placeholder CA", &err))?;
        let ca_bundle = root.join("ca-bundle.crt");
        std::fs::write(&ca_bundle, b"# bundle\n")
            .map_err(|err| why("no placeholder CA bundle", &err))?;

        let shim = shim_binary()?;
        let profile_path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox/default.toml");
        let profile = SandboxProfile::load(&profile_path)
            .map_err(|err| format!("the default profile does not load: {err}"))?;
        Ok(Self {
            _dir: dir,
            profile,
            work,
            socket,
            ca,
            ca_bundle,
            shim,
            paths,
        })
    }

    fn context(&self, command: &[&str]) -> humanitl_sandbox::SessionContext {
        humanitl_sandbox::SessionContext {
            session: SessionId::nil(),
            work_src: self.work.clone(),
            work_mode: humanitl_config::WorkMode::Rw,
            proxy_socket_src: self.socket.clone(),
            ca_cert_src: self.ca.clone(),
            ca_bundle_src: self.ca_bundle.clone(),
            shim_src: self.shim.clone(),
            session_env: vec![("HUMANITL_SESSION".to_owned(), SessionId::nil().to_string())],
            command: command.iter().map(OsString::from).collect(),
            files: Vec::new(),
            agent_depot: humanitl_sandbox::agent::depot::DepotSession::default(),
            agent_program: None,
        }
    }

    /// Das echte `bwrap`, oder der Grund, warum es hier keines gibt.
    fn backend(&self) -> Result<humanitl_sandbox::Backend, String> {
        humanitl_sandbox::Backend::detect(
            humanitl_sandbox::BWRAP_BACKEND,
            self.paths.clone(),
            &humanitl_config::SandboxRef::default(),
        )
        .map_err(|err| format!("no usable bwrap: {err}"))
    }
}

/// Der gebaute Shim neben dem Testbinary.
fn shim_binary() -> Result<PathBuf, String> {
    let mut dir =
        std::env::current_exe().map_err(|err| format!("the test binary has no path: {err}"))?;
    dir.pop();
    if dir.ends_with("deps") {
        dir.pop();
    }
    let shim = dir.join("humanitl-shim");
    if shim.is_file() {
        Ok(shim)
    } else {
        Err(format!(
            "{} is not built; run cargo build --workspace",
            shim.display()
        ))
    }
}

/// Der Adapter erkennt seinen Agenten am Dateinamen, nicht daran, ob jemand
/// ihn genannt hat (HUM-135).
///
/// Bis zum 2026-09-07 trug er nur zu einem leeren Kommando bei, und
/// `humanitl run -- opencode` startete den Agenten ohne seine Konfiguration.
#[test]
fn the_adapter_knows_its_own_command_however_it_is_written() {
    let adapter = OpenCodeAdapter::new();
    for named in ["opencode", "/usr/local/bin/opencode", "./opencode"] {
        let command = vec![std::ffi::OsString::from(named)];
        assert!(
            adapter.is_agent_command(&command),
            "{named} is the agent of this adapter"
        );
        // Mit Argumenten bleibt es derselbe Agent: Ein Aufruf ohne Argumente
        // ist die Ausnahme und nicht die Regel.
        let with_args = vec![
            std::ffi::OsString::from(named),
            std::ffi::OsString::from("run"),
            std::ffi::OsString::from("say hello"),
        ];
        assert!(
            adapter.is_agent_command(&with_args),
            "{named} with arguments is still the agent"
        );
    }
    assert!(
        adapter.is_agent_command(&[]),
        "an empty command is the agent: the adapter sets it itself"
    );
    for other in ["bash", "/bin/sh", "python3", "opencoded", "myopencode"] {
        let command = vec![std::ffi::OsString::from(other)];
        assert!(
            !adapter.is_agent_command(&command),
            "{other} is a command of its own"
        );
    }
    // Das Argument entscheidet nicht mit: Wer `sh -c "opencode"` schreibt,
    // startet eine Shell, und die bekommt die Umgebung des Agenten nicht.
    let shell = vec![
        std::ffi::OsString::from("sh"),
        std::ffi::OsString::from("-c"),
        std::ffi::OsString::from("opencode"),
    ];
    assert!(!adapter.is_agent_command(&shell));
}

/// Ein Kommando von der Kommandozeile ist keine Einstellung: Der Befund sagt
/// das, und er schlägt nicht vor, `agent.command` zu ändern (HUM-135).
#[test]
fn a_command_from_the_caller_is_not_blamed_on_a_setting() {
    let adapter = OpenCodeAdapter::new();
    let missing = std::env::temp_dir().join("humanitl-there-is-no-such-agent");
    let _ = std::fs::remove_file(&missing);

    let from_setting = context(None)
        .with_host_path(Some(OsString::from("/nonexistent")))
        .with_command_override(Some(vec![OsString::from(missing.clone())]));
    let finding = adapter
        .preflight(&from_setting)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_002")
        .expect("a command that is not there is a finding");
    assert!(finding.why.contains("agent.command"), "{}", finding.why);
    assert!(
        matches!(
            finding.fix,
            Some(humanitl_core::FixAction::ChangeSetting { .. })
        ),
        "the setting is the way out when the setting named it"
    );

    let from_caller = context(None)
        .with_host_path(Some(OsString::from("/nonexistent")))
        .with_command_from_caller(vec![OsString::from(missing)]);
    let finding = adapter
        .preflight(&from_caller)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_002")
        .expect("a command that is not there is a finding");
    assert!(
        !finding.why.contains("agent.command"),
        "the caller wrote the command, not the setting: {}",
        finding.why
    );
    assert!(
        finding.fix.is_none(),
        "changing a setting nobody set would not help"
    );
}

/// Die Optionen eines Starts, dessen Ausgabe der Test liest.
#[cfg(target_os = "linux")]
fn captured() -> humanitl_sandbox::LaunchOptions {
    humanitl_sandbox::LaunchOptions {
        stdio: humanitl_sandbox::StdioMode::Capture,
        ..humanitl_sandbox::LaunchOptions::default()
    }
}

/// Was `OpenCode` 1.18 beim Start mit einer gespeicherten Anmeldung tut
/// (`packages/opencode/src/provider/provider.ts`, `v1.18.35`), verkürzt auf
/// die Frage, ob es den Provider kennt: aus dem Katalog oder aus der
/// Konfiguration, die `opencode.jsonc` des verwalteten Verzeichnisses
/// eingeschlossen. `None` ist der Absturz aus GitHub #304.
fn version_one_provider(files: &BTreeMap<PathBuf, Vec<u8>>, id: &str) -> Option<Value> {
    let read = |dst: &str| -> Value {
        files.get(Path::new(dst)).map_or(Value::Null, |content| {
            serde_json::from_slice(content).unwrap()
        })
    };
    read(MODELS_DST).get(id).cloned().or_else(|| {
        [CONFIG_DST, LOGINS_DST]
            .iter()
            .find_map(|dst| read(dst)["provider"].get(id).cloned())
    })
}

/// GitHub #304: eine gespeicherte Anmeldung bei einem Provider, den der
/// mitgelieferte Katalog nicht kennt, hat in der Konfiguration von Fassung 1
/// einen Eintrag, jeder Name gilt außer einem mit Platzhalter (`{file:...}`),
/// den Fassung 1 im Text ersetzte, und keine Datei, die Fassung 2 liest,
/// ändert sich. Ohne Anmeldung und ohne Modellserver gibt es die Datei nicht.
///
/// Mutationsbeweis: ohne `render_logins` in `files` ist der Provider
/// unbekannt; steht er im Katalog oder in `opencode.json`, fällt der
/// Vergleich der übrigen Dateien.
#[test]
fn a_stored_login_outside_the_catalog_has_a_provider_entry_for_version_one() {
    let adapter = OpenCodeAdapter::new();
    let files = |ctx: &AgentContext| -> BTreeMap<PathBuf, Vec<u8>> {
        let files = adapter.files(ctx).unwrap();
        files
            .iter()
            .map(|file| (file.dst.clone(), file.content.clone()))
            .collect()
    };
    let server = context(Some("http://192.168.1.50:11434"));
    let names = [
        "openai",
        "my \"own\" provider",
        "humanitl-local",
        "{file:/nonexistent}",
        "{env:HOME}",
    ];
    let logins: Vec<String> = names.map(str::to_owned).to_vec();
    let before = files(&server);
    assert_eq!(version_one_provider(&before, "openai"), None);

    let mut after = files(&server.clone().with_stored_logins(logins.clone()));
    for name in &names[..2] {
        assert_eq!(
            version_one_provider(&after, name),
            Some(serde_json::json!({})),
            "{name}"
        );
    }
    let written: Value = serde_json::from_slice(&after[Path::new(LOGINS_DST)]).unwrap();
    assert_eq!(written["provider"].as_object().unwrap().len(), 2);
    // Sonst schriebe Fassung 1 es in die nur lesbare Datei.
    let template: Value = serde_json::from_slice(&after[Path::new(CONFIG_DST)]).unwrap();
    assert!(template["$schema"].is_string());
    assert_eq!(written["$schema"], template["$schema"]);
    // Fassung 1 liest `opencode.jsonc` in ihrem verwalteten Verzeichnis.
    let env = env_map(adapter, &server);
    assert_eq!(
        Path::new(LOGINS_DST).parent(),
        Some(Path::new(&env[ENV_MANAGED_CONFIG_DIR]))
    );
    after.remove(Path::new(LOGINS_DST));
    assert_eq!(after, before, "nothing version two reads changes");

    for ctx in [
        context(None).with_stored_logins(logins),
        server.with_stored_logins(vec!["humanitl-local".to_owned()]),
    ] {
        assert!(!files(&ctx).contains_key(Path::new(LOGINS_DST)));
    }
}
