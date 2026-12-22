//! The pi adapter (HUM-274).
//!
//! Checked is what the adapter hands the launcher: command, environment,
//! files, preflight and passthrough rule, all pure functions of the
//! [`AgentContext`]. One test at the end starts a real sandbox with a fake
//! `pi` that does at start what pi 1.3.0 does, without any network.

// Die Tests mit echter Sandbox laufen nur unter Linux; ihre Helfer bleiben
// sonst unbenutzt (HUM-312).
#![cfg_attr(not(target_os = "linux"), allow(unused_imports, dead_code))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use humanitl_config::secret::ApiKey;
use humanitl_config::{AgentBriefing, AgentOptionValue, AskMode, HoldConfig, Language, LlmConfig};
use humanitl_core::{FixAction, SessionId, Severity};
use humanitl_sandbox::agent::opencode_models::{PLACEHOLDER_MODEL, PROVIDER_ID};
use humanitl_sandbox::agent::pi::{
    API_KEY_DST, DOCS_URL, INSTALL_COMMAND, NODE_DOWNLOAD_URL, PiWebAccess, VISIBLE_ENV,
    WEB_ACCESS_DOCS_URL, WEB_ACCESS_INSTALL_COMMAND, WebAccessLookup, briefing_dst, file_targets,
    find_web_access, models_dst, settings_dst, skill_dst, web_search_dst,
};
use humanitl_sandbox::agent::pi_config::{ENV_KEY_FILE, NO_KEY_PLACEHOLDER};
use humanitl_sandbox::agent::{files_on_reserved_targets, skill};
use humanitl_sandbox::{
    AdapterRegistry, AgentAdapter, AgentContext, AgentKey, Mount, OpenCodeAdapter, PiAdapter,
    SandboxBackend, SandboxProfile, SandboxView, files_inside_work,
};
use serde_json::Value;

/// A key long enough for `ApiKey::new`.
const KEY: &str = "sk-pi-test-0123456789abcdef";

/// The home of the agent in the sandbox, as the shipped profile sets it.
const HOME: &str = "/home/agent";

/// A context with an endpoint and one model.
fn context(endpoint: Option<&str>) -> AgentContext {
    let llm = LlmConfig {
        endpoint: endpoint.map(|text| url::Url::parse(text).unwrap()),
        ..LlmConfig::default()
    };
    AgentContext::new(SessionId::nil(), PathBuf::from("/home/u/proj"), llm)
        .with_models(vec!["qwen3".to_owned()])
}

fn env_map(ctx: &AgentContext) -> BTreeMap<String, String> {
    PiAdapter::new().env(ctx).into_iter().collect()
}

/// The content of the file at `dst`, as text.
fn file_at(ctx: &AgentContext, dst: &Path) -> String {
    let files = PiAdapter::new().files(ctx).unwrap();
    let file = files
        .iter()
        .find(|file| file.dst == dst)
        .unwrap_or_else(|| panic!("no file for {}", dst.display()));
    String::from_utf8(file.content.clone()).unwrap()
}

fn models_json(ctx: &AgentContext) -> Value {
    serde_json::from_str(&file_at(ctx, &models_dst(Path::new(HOME)))).unwrap()
}

fn provider(ctx: &AgentContext) -> Value {
    models_json(ctx)["providers"][PROVIDER_ID].clone()
}

#[test]
fn the_registry_knows_pi_next_to_opencode() {
    let registry = AdapterRegistry::builtin();
    assert_eq!(
        registry.ids(),
        vec!["opencode", "pi", "claude", "codex", "agy"]
    );
    let adapter = registry.get("pi").expect("the pi adapter");
    assert_eq!(adapter.id(), "pi");
    assert_eq!(adapter.program(), "pi");
    assert!(
        adapter.is_fullscreen_tui(),
        "pi draws the whole screen; `--ask terminal` refuses it (CLI_002)"
    );
    for named in ["pi", "/usr/local/bin/pi", "./pi"] {
        assert!(
            adapter.is_agent_command(&[OsString::from(named)]),
            "{named}"
        );
    }
    for other in ["pip", "pint", "opencode", "node"] {
        assert!(
            !adapter.is_agent_command(&[OsString::from(other)]),
            "{other}"
        );
    }
}

#[test]
fn pi_env_switches_off_everything_pi_does_on_its_own() {
    let env = env_map(&context(Some("http://192.168.1.50:11434")));
    assert_eq!(env["PI_OFFLINE"], "1");
    assert_eq!(env["PI_SKIP_VERSION_CHECK"], "1");
    assert_eq!(env["PI_TELEMETRY"], "0");
    assert_eq!(env["PI_CODING_AGENT_DIR"], "/home/agent/.pi/agent");
    assert_eq!(env["HOME"], HOME);
    assert_eq!(env["NODE_EXTRA_CA_CERTS"], "/etc/humanitl/ca.crt");
    assert_eq!(env["TERM"], "xterm-256color");
    for name in VISIBLE_ENV {
        assert!(
            env.contains_key(*name),
            "{name} is on the visible list but never set"
        );
    }
    for name in env.keys().filter(|name| name.starts_with("PI_")) {
        assert!(
            VISIBLE_ENV.contains(&name.as_str()),
            "{name} is set but the sandbox screen would hide it"
        );
    }
}

/// The agent directory follows the home of the profile, and the variable
/// points where the files are (HUM-274, pitfall 4).
#[test]
fn pi_files_follow_an_overridden_home() {
    let ctx = context(Some("http://192.168.1.50:11434")).with_home(PathBuf::from("/home/other"));
    assert_eq!(
        env_map(&ctx)["PI_CODING_AGENT_DIR"],
        "/home/other/.pi/agent"
    );
    let targets: Vec<PathBuf> = PiAdapter::new()
        .files(&ctx)
        .unwrap()
        .into_iter()
        .map(|file| file.dst.clone())
        .collect();
    assert_eq!(targets, file_targets(Path::new("/home/other"), true, false));
}

#[test]
fn pi_models_point_at_the_endpoint_of_the_user() {
    for (endpoint, base) in [
        ("http://192.168.1.50:11434", "http://192.168.1.50:11434/v1"),
        (
            "http://192.168.1.50:11434/v1",
            "http://192.168.1.50:11434/v1",
        ),
        (
            "http://192.168.1.50:11434/v1/",
            "http://192.168.1.50:11434/v1",
        ),
        // A path prefix stays (HUM-261), and `/v1` is not added twice.
        (
            "https://llm.example.net/api/v1/",
            "https://llm.example.net/api/v1",
        ),
        // pi tunnels a loopback address through the proxy (undici), so it
        // keeps the real address and never the reserved name (HUM-387).
        ("http://127.0.0.1:8080/v1", "http://127.0.0.1:8080/v1"),
        ("http://localhost:8080", "http://localhost:8080/v1"),
    ] {
        let provider = provider(&context(Some(endpoint)));
        assert_eq!(
            provider["baseUrl"],
            Value::String(base.to_owned()),
            "{endpoint}"
        );
        assert_eq!(provider["api"], "openai-completions", "{endpoint}");
        assert_eq!(provider["models"][0]["id"], "qwen3", "{endpoint}");
    }
}

#[test]
fn pi_reads_the_key_through_a_file_and_nowhere_else() {
    let adapter = PiAdapter::new();
    let ctx = context(Some("https://api.example.com/v1"))
        .with_llm_key(AgentKey::Key(ApiKey::new(KEY).unwrap()));

    assert_eq!(
        provider(&ctx)["apiKey"],
        Value::String(format!("!cat \"${ENV_KEY_FILE}\"")),
        "models.json names the command that reads the key file"
    );
    assert!(
        adapter
            .env(&ctx)
            .contains(&(ENV_KEY_FILE.to_owned(), API_KEY_DST.to_owned())),
        "the command finds the path in the variable"
    );
    let files = adapter.files(&ctx).unwrap();
    let secret: Vec<_> = files.iter().filter(|file| file.secret).collect();
    assert_eq!(secret.len(), 1, "exactly one file carries the key");
    assert_eq!(secret[0].dst, Path::new(API_KEY_DST));
    assert_eq!(secret[0].content, KEY.as_bytes());
    for file in files.iter().filter(|file| !file.secret) {
        assert!(
            !String::from_utf8_lossy(&file.content).contains(KEY),
            "the key stands in {}",
            file.dst.display()
        );
    }
    for (name, value) in adapter.env(&ctx) {
        assert!(
            !value.contains(KEY),
            "the key reached the environment as {name}"
        );
    }
    for word in adapter.command(&ctx) {
        assert!(
            !word.to_string_lossy().contains(KEY),
            "the key reached argv"
        );
    }
}

/// A plan names the same files as a start, the key file empty; without a key
/// pi still needs a non-empty `apiKey`, or it offers no model at all.
#[test]
fn pi_without_a_key_gets_the_placeholder_and_a_plan_an_empty_file() {
    let none = context(Some("http://192.168.1.50:11434"));
    assert_eq!(provider(&none)["apiKey"], NO_KEY_PLACEHOLDER);
    assert!(
        !PiAdapter::new()
            .files(&none)
            .unwrap()
            .iter()
            .any(|file| file.secret || file.dst == Path::new(API_KEY_DST)),
        "no key, no key file"
    );

    let plan = context(Some("http://192.168.1.50:11434")).with_llm_key(AgentKey::Withheld);
    assert_eq!(
        provider(&plan)["apiKey"],
        Value::String(format!("!cat \"${ENV_KEY_FILE}\""))
    );
    let files = PiAdapter::new().files(&plan).unwrap();
    let secret = files
        .iter()
        .find(|file| file.dst == Path::new(API_KEY_DST))
        .expect("the plan names the key file");
    assert!(secret.secret && secret.content.is_empty());
}

#[test]
fn pi_settings_select_the_first_model_and_the_placeholder_warns() {
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_models(vec!["first".to_owned(), "second".to_owned()]);
    let settings: Value =
        serde_json::from_str(&file_at(&ctx, &settings_dst(Path::new(HOME)))).unwrap();
    assert_eq!(settings["defaultProvider"], PROVIDER_ID);
    assert_eq!(settings["defaultModel"], "first");
    assert_eq!(settings["enableInstallTelemetry"], false);

    let empty = context(Some("http://192.168.1.50:11434")).with_models(Vec::new());
    assert_eq!(provider(&empty)["models"][0]["id"], PLACEHOLDER_MODEL);
    let warning = PiAdapter::new()
        .preflight(&empty)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "LLM_004")
        .expect("an empty model list is LLM_004");
    assert_eq!(warning.severity, Severity::Warning);
}

#[test]
fn pi_briefing_lies_in_the_agent_directory_and_can_be_switched_off() {
    let ctx = context(Some("http://192.168.1.50:11434"));
    let text = file_at(&ctx, &briefing_dst(Path::new(HOME)));
    assert!(text.contains("Blocked by Humanitl."), "{text}");
    assert!(text.contains("192.168.1.50:11434"), "{text}");

    let off =
        context(Some("http://192.168.1.50:11434")).with_briefing(AgentBriefing { enabled: false });
    assert!(
        !PiAdapter::new()
            .files(&off)
            .unwrap()
            .iter()
            .any(|file| file.dst.ends_with("AGENTS.md")),
        "a switched-off briefing is no file at all"
    );
    assert!(
        !PiAdapter::new()
            .files(&off)
            .unwrap()
            .iter()
            .any(|file| file.dst.ends_with("SKILL.md")),
        "the skill goes with the briefing (HUM-364)"
    );
}

/// The skill `humanitl` lies read-only in pi's user skills directory
/// (`<agent-dir>/skills/<name>/SKILL.md`, pi 1.4.0), follows the home of the
/// profile, and its front matter carries name and description (HUM-364).
#[test]
fn pi_skill_is_written_read_only_where_pi_finds_it() {
    for (home, expected) in [
        (None, "/home/agent/.pi/agent/skills/humanitl/SKILL.md"),
        (
            Some("/home/other"),
            "/home/other/.pi/agent/skills/humanitl/SKILL.md",
        ),
    ] {
        let mut ctx = context(Some("http://192.168.1.50:11434"));
        if let Some(home) = home {
            ctx = ctx.with_home(PathBuf::from(home));
        }
        let files = PiAdapter::new().files(&ctx).unwrap();
        let file = files
            .iter()
            .find(|file| file.dst == Path::new(expected))
            .unwrap_or_else(|| panic!("no skill at {expected}"));
        assert_eq!(file.dst, skill_dst(&ctx.home));
        assert_eq!(file.mode, 0o444, "the agent may not rewrite the skill");
        assert!(!file.secret);

        let text = String::from_utf8(file.content.clone()).unwrap();
        let head = skill::front_matter(&text).expect("the front matter parses");
        assert_eq!(head.name, "humanitl");
        assert!(head.description.contains("slow"), "{}", head.description);
        assert!(text.contains("192.168.1.50:11434"), "{text}");
    }
}

/// The timeout of the session is rendered into the skill in both languages,
/// and the briefing of pi explains latency in both ask modes (HUM-364).
#[test]
fn pi_skill_and_briefing_render_the_hold_of_the_session() {
    for (language, up_to, waiting, unasked) in [
        (
            Language::En,
            "up to 90s",
            "Requests here have high, variable latency",
            "`504`: not permitted, not an outage",
        ),
        (
            Language::De,
            "bis zu 90s",
            "Anfragen haben hier hohe, schwankende Latenz",
            "`504`: nicht erlaubt, kein Ausfall",
        ),
    ] {
        let hold = HoldConfig {
            timeout_secs: 90,
            ..HoldConfig::default()
        };
        let ctx = context(Some("http://192.168.1.50:11434"))
            .with_language(language)
            .with_hold(hold.clone());
        let skill = file_at(&ctx, &skill_dst(Path::new(HOME)));
        assert!(!skill.contains('{'), "{language:?}: {skill}");
        assert!(skill.contains(up_to), "{language:?}: {skill}");
        assert!(
            skill.contains("curl --max-time 150"),
            "{language:?}: {skill}"
        );
        let briefing = file_at(&ctx, &briefing_dst(Path::new(HOME)));
        assert!(briefing.contains(waiting), "{language:?}: {briefing}");

        let none = ctx.with_hold(HoldConfig {
            ask_mode: AskMode::None,
            ..hold
        });
        let briefing = file_at(&none, &briefing_dst(Path::new(HOME)));
        assert!(briefing.contains(unasked), "{language:?}: {briefing}");
        assert!(!briefing.contains(waiting), "{language:?}: {briefing}");
    }
}

#[test]
fn pi_writes_nothing_into_work_and_covers_no_sandbox_path() {
    for key in [AgentKey::None, AgentKey::Withheld] {
        let files = PiAdapter::new()
            .files(&context(Some("http://192.168.1.50:11434")).with_llm_key(key))
            .unwrap();
        assert!(files_inside_work(&files, Path::new("/work")).is_empty());
        assert!(files_on_reserved_targets(&files).is_empty());
    }
}

/// The passthrough is the one of `OpenCode`: same id, same paths, same flags.
#[test]
fn pi_passthrough_is_the_shared_rule() {
    for endpoint in [
        "http://192.168.1.50:11434",
        "https://llm.example.net/api/v1/",
    ] {
        let llm = context(Some(endpoint)).llm;
        let pi = PiAdapter::new().llm_passthrough(&llm);
        let opencode = OpenCodeAdapter::new().llm_passthrough(&llm);
        assert!(!pi.is_empty(), "{endpoint}");
        assert_eq!(pi, opencode, "{endpoint}");
        assert!(
            pi.iter().all(|rule| rule.passthrough_llm && rule.bundled),
            "{endpoint}"
        );
    }
    assert!(
        PiAdapter::new()
            .llm_passthrough(&context(None).llm)
            .is_empty()
    );
}

/// An executable file with this text.
fn write_executable(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The script pi ships as `dist/bundle/cli.js`, as far as the preflight reads it.
const PI_SCRIPT: &str = "#!/usr/bin/env node\nimport \"./cli-runtime.js\";\n";

/// A context whose sandbox mounts exactly `mounted` and searches `sandbox_path`.
fn sandboxed(mounted: &[&Path], sandbox_path: &str, host_path: &str) -> AgentContext {
    context(Some("http://192.168.1.50:11434"))
        .with_host_path(Some(OsString::from(host_path)))
        .with_sandbox_view(SandboxView::same_path(
            mounted.iter().map(|dir| dir.to_path_buf()).collect(),
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from(sandbox_path)))
}

#[test]
fn pi_preflight_names_pi_and_its_installer_when_pi_is_missing() {
    // An empty, mounted directory as the whole world: a `pi` of the machine
    // (Debian has a package of that name) must not decide this test.
    let empty = tempfile::tempdir().unwrap();
    let dir = empty.path().display().to_string();
    let ctx = sandboxed(&[empty.path()], &dir, &dir);
    let diagnostics = PiAdapter::new().preflight(&ctx);
    let missing = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_001")
        .expect("AGENT_001");
    assert_eq!(missing.severity, Severity::Blocking);
    assert!(missing.why.starts_with("pi is not in "), "{}", missing.why);
    assert!(missing.why.contains(INSTALL_COMMAND), "{}", missing.why);
    assert_eq!(
        missing.fix,
        Some(FixAction::CopyCommand(INSTALL_COMMAND.to_owned()))
    );
    assert_eq!(missing.docs.as_deref(), Some(DOCS_URL));
    assert!(
        !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "AGENT_006"),
        "no second finding about Node for a pi that is not there"
    );
}

#[test]
fn pi_preflight_is_quiet_when_pi_and_node_are_in_the_sandbox() {
    let bin = tempfile::tempdir().unwrap();
    write_executable(&bin.path().join("pi"), PI_SCRIPT);
    write_executable(&bin.path().join("node"), "#!/bin/sh\nexit 0\n");
    let dir = bin.path().display().to_string();
    let ctx = sandboxed(&[bin.path()], &dir, &dir);
    assert_eq!(PiAdapter::new().preflight(&ctx), Vec::new());
}

#[test]
fn pi_preflight_reports_node_missing_in_the_sandbox() {
    let bin = tempfile::tempdir().unwrap();
    write_executable(&bin.path().join("pi"), PI_SCRIPT);
    let dir = bin.path().display().to_string();

    // No Node anywhere: the download page.
    let ctx = sandboxed(&[bin.path()], &dir, &dir);
    let finding = PiAdapter::new()
        .preflight(&ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_006")
        .expect("AGENT_006");
    assert_eq!(finding.severity, Severity::Blocking);
    assert!(finding.why.contains("asks for node"), "{}", finding.why);
    assert!(
        finding.why.contains(&dir),
        "names the sandbox PATH: {}",
        finding.why
    );
    assert_eq!(
        finding.fix,
        Some(FixAction::OpenUrl(NODE_DOWNLOAD_URL.to_owned()))
    );

    // Node on the host under a directory the sandbox does not mount: copy it.
    let host_only = tempfile::tempdir().unwrap();
    write_executable(&host_only.path().join("node"), "#!/bin/sh\nexit 0\n");
    let ctx = sandboxed(
        &[bin.path()],
        &dir,
        &format!("{dir}:{}", host_only.path().display()),
    );
    let finding = PiAdapter::new()
        .preflight(&ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_006")
        .expect("AGENT_006");
    let Some(FixAction::CopyCommand(command)) = &finding.fix else {
        panic!("an unmounted node is copied: {:?}", finding.fix);
    };
    assert!(command.starts_with("sudo install -m 0755 "), "{command}");
    assert!(command.ends_with("/usr/local/bin/node"), "{command}");

    // Node mounted, but not on the sandbox path: change the path.
    let mounted = tempfile::tempdir().unwrap();
    write_executable(&mounted.path().join("node"), "#!/bin/sh\nexit 0\n");
    let other = mounted.path().display().to_string();
    let ctx = sandboxed(
        &[bin.path(), mounted.path()],
        &dir,
        &format!("{dir}:{other}"),
    );
    let finding = PiAdapter::new()
        .preflight(&ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_006")
        .expect("AGENT_006");
    // `config set` schreibt den Eintrag `sandbox.env.PATH` nicht; die Zeile
    // steht im Satz und nicht in einem `ChangeSetting` (HUM-507).
    assert_eq!(finding.fix, None);
    assert!(
        finding
            .why
            .contains(&format!("set PATH = \"{other}:{dir}\" under [sandbox.env]")),
        "{}",
        finding.why
    );
}

/// The Node check is about Node: a command that is no Node script, and a
/// lookup the host cannot answer, give nothing.
#[test]
fn pi_preflight_says_nothing_about_node_for_other_commands() {
    let bin = tempfile::tempdir().unwrap();
    write_executable(&bin.path().join("pi"), "#!/bin/sh\nexec true\n");
    let dir = bin.path().display().to_string();
    assert_eq!(
        PiAdapter::new().preflight(&sandboxed(&[bin.path()], &dir, &dir)),
        Vec::new()
    );
    // No mounts known: the preflight cannot decide and stays silent
    // (`backlog/CONVENTIONS.md` 4.13).
    write_executable(&bin.path().join("pi"), PI_SCRIPT);
    let unknown =
        context(Some("http://192.168.1.50:11434")).with_host_path(Some(OsString::from(&dir)));
    assert_eq!(PiAdapter::new().preflight(&unknown), Vec::new());
}

// --- Integration: a real sandbox with a fake pi ----------------------------

/// What pi 1.3.0 does at start, as far as Humanitl is concerned: read its
/// agent directory, resolve `apiKey` through `/bin/sh -c` when it starts with
/// `!`, write into the agent directory, fail on the read-only settings.
const FAKE_PI: &str = r#"
A="$PI_CODING_AGENT_DIR"
echo "offline=$PI_OFFLINE skip=$PI_SKIP_VERSION_CHECK telemetry=$PI_TELEMETRY"
command=$(sed -n 's/^ *"apiKey": "!\(.*\)",*$/\1/p' "$A/models.json" | sed 's/\\"/"/g')
key=$(/bin/sh -c "$command")
if [ "$key" = "sk-pi-test-0123456789abcdef" ]; then echo key=arrived; else echo "key=missing [$command]"; fi
grep -q '"baseUrl": "http://192.168.1.50:11434/v1"' "$A/models.json" && echo base=ok
grep -q '"defaultModel": "qwen3"' "$A/settings.json" && echo settings=ok
grep -q 'Blocked by Humanitl.' "$A/AGENTS.md" && echo briefing=ok
head -n 2 "$A/skills/humanitl/SKILL.md" | grep -q '^name: humanitl$' && echo skill=ok
if echo x > "$A/skills/humanitl/SKILL.md" 2>/dev/null; then echo skill_rc=0; else echo skill_rc=1; fi
if echo '{}' > "$A/settings.json" 2>/dev/null; then echo settings_rc=0; else echo settings_rc=1; fi
mkdir -p "$A/sessions" && echo '{}' > "$A/auth.json" && echo agent_dir=writable
if env | grep -q sk-pi-test; then echo env_key=1; else echo env_key=0; fi
ls -A /work
"#;

// Braucht das Linux-Sandbox-Backend; unter CI wäre sein Fehlen ein Fehler (HUM-312).
#[cfg(target_os = "linux")]
#[test]
fn a_fake_pi_finds_its_configuration_and_key_in_a_real_sandbox() {
    let Some((fx, backend)) =
        sandbox_or_skip("a_fake_pi_finds_its_configuration_and_key_in_a_real_sandbox")
    else {
        return;
    };
    std::fs::write(fx.work.join("canary.txt"), b"canary\n").unwrap();

    let adapter = PiAdapter::new();
    let ctx = context(Some("http://192.168.1.50:11434"))
        .with_llm_key(AgentKey::Key(ApiKey::new(KEY).unwrap()));
    let mut session = fx.context(&["sh", "-c", FAKE_PI]);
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
        "{status}: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    for line in [
        "offline=1 skip=1 telemetry=0",
        "key=arrived",
        "base=ok",
        "settings=ok",
        "briefing=ok",
        "skill=ok",
        "skill_rc=1",
        "settings_rc=1",
        "agent_dir=writable",
        "env_key=0",
        "canary.txt",
    ] {
        assert!(stdout.contains(line), "{line} is missing in:\n{stdout}");
    }
    assert!(
        !stdout.contains("models.json") && !stdout.contains("AGENTS.md"),
        "nothing of the adapter lands in the project directory: {stdout}"
    );
    assert_eq!(checks.len(), 3, "{checks:?}");
    for check in &checks {
        assert!(
            check.passed,
            "guarantee {:?} failed with pi's files: {check:?}",
            check.check
        );
    }
}

/// Skips without a usable `bwrap` or shim, and refuses to skip under CI;
/// the same pattern as in `opencode_adapter.rs`.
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

fn skip<T>(test: &str, why: &str) -> Option<T> {
    assert!(
        std::env::var_os("CI").is_none(),
        "under CI this test must run: {test} would skip because {why}"
    );
    eprintln!("SKIP {test}: {why}");
    None
}

/// Placeholders for socket, CA and shim, and the shipped profile.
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
    fn new() -> Result<Self, String> {
        let why = |what: &str, err: &dyn std::fmt::Display| format!("{what}: {err}");
        let dir = tempfile::tempdir().map_err(|err| why("no temporary directory", &err))?;
        let root = dir.path().to_path_buf();
        let work = root.join("work");
        std::fs::create_dir_all(&work).map_err(|err| why("no work directory", &err))?;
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

    fn backend(&self) -> Result<humanitl_sandbox::Backend, String> {
        humanitl_sandbox::Backend::detect(
            humanitl_sandbox::BWRAP_BACKEND,
            self.paths.clone(),
            &humanitl_config::SandboxRef::default(),
        )
        .map_err(|err| format!("no usable bwrap: {err}"))
    }
}

/// The built shim next to the test binary.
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

/// A pi on the host where the sandbox does not look is reinstalled, not
/// copied: the entry script needs its package files beside it, and a copy in
/// `/usr/local/bin` would end in `ERR_MODULE_NOT_FOUND` (HUM-274).
#[test]
fn pi_outside_the_mounts_is_reinstalled_not_copied() {
    let mounted = tempfile::tempdir().unwrap();
    let host_only = tempfile::tempdir().unwrap();
    write_executable(&host_only.path().join("pi"), PI_SCRIPT);
    let inside = mounted.path().display().to_string();
    let ctx = sandboxed(
        &[mounted.path()],
        &inside,
        &format!("{inside}:{}", host_only.path().display()),
    );
    let diagnostics = PiAdapter::new().preflight(&ctx);
    let finding = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_004")
        .unwrap_or_else(|| panic!("AGENT_004 in {diagnostics:?}"));
    assert_eq!(
        finding.fix,
        Some(FixAction::CopyCommand(INSTALL_COMMAND.to_owned()))
    );
    assert_eq!(finding.docs.as_deref(), Some(DOCS_URL));
    assert!(finding.why.contains("is a script"), "{}", finding.why);
    assert!(
        !finding.why.contains("native binary"),
        "no advice that leads nowhere for pi: {}",
        finding.why
    );
}

/// An absolute `#!` line names the one node the kernel starts. A node copied
/// elsewhere does not change it, so the fix is reinstalling pi (HUM-274).
#[test]
fn pi_with_an_absolute_node_outside_the_mounts_is_reinstalled() {
    let bin = tempfile::tempdir().unwrap();
    let node_dir = tempfile::tempdir().unwrap();
    let node = node_dir.path().join("node");
    write_executable(&node, "#!/bin/sh\nexit 0\n");
    write_executable(
        &bin.path().join("pi"),
        &format!("#!{}\nimport \"./cli-runtime.js\";\n", node.display()),
    );
    let dir = bin.path().display().to_string();
    let ctx = sandboxed(&[bin.path()], &dir, &dir);
    let finding = PiAdapter::new()
        .preflight(&ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_006")
        .expect("AGENT_006");
    assert_eq!(
        finding.fix,
        Some(FixAction::CopyCommand(INSTALL_COMMAND.to_owned()))
    );
    assert!(
        finding.why.contains(&node.display().to_string()),
        "{}",
        finding.why
    );
}

/// Another command under the pi adapter keeps the generic findings: pi's
/// installer is no fix for a program that is not pi (HUM-274).
#[test]
fn another_command_under_pi_does_not_get_pis_installer() {
    let mounted = tempfile::tempdir().unwrap();
    let host_only = tempfile::tempdir().unwrap();
    write_executable(&host_only.path().join("mytool"), PI_SCRIPT);
    let inside = mounted.path().display().to_string();
    let ctx = sandboxed(
        &[mounted.path()],
        &inside,
        &format!("{inside}:{}", host_only.path().display()),
    )
    .with_command_override(Some(vec![OsString::from("mytool")]));
    let diagnostics = PiAdapter::new().preflight(&ctx);
    let finding = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_004")
        .unwrap_or_else(|| panic!("AGENT_004 in {diagnostics:?}"));
    assert_ne!(
        finding.fix,
        Some(FixAction::CopyCommand(INSTALL_COMMAND.to_owned()))
    );
    assert!(!finding.why.contains(INSTALL_COMMAND), "{}", finding.why);

    // The same for AGENT_006 with an absolute node outside the mounts.
    let bin = tempfile::tempdir().unwrap();
    let node_dir = tempfile::tempdir().unwrap();
    let node = node_dir.path().join("node");
    write_executable(&node, "#!/bin/sh\nexit 0\n");
    write_executable(
        &bin.path().join("mytool"),
        &format!("#!{}\n", node.display()),
    );
    let dir = bin.path().display().to_string();
    let ctx = sandboxed(&[bin.path()], &dir, &dir)
        .with_command_override(Some(vec![OsString::from("mytool")]));
    let finding = PiAdapter::new()
        .preflight(&ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_006")
        .expect("AGENT_006");
    assert_eq!(
        finding.fix,
        Some(FixAction::OpenUrl(NODE_DOWNLOAD_URL.to_owned()))
    );
    assert!(!finding.why.contains(INSTALL_COMMAND), "{}", finding.why);
}

// ---------------------------------------------------------------------------
// HUM-309: the web extension `pi-web-access`
// ---------------------------------------------------------------------------

/// Where the extension lies in the sandbox after a global install under
/// `/usr/local`.
const USR_LOCAL_PACKAGE: &str = "/usr/local/lib/node_modules/pi-web-access";

/// A global npm install below `prefix`: `lib/node_modules/pi-web-access`
/// with a `package.json` that carries `name`.
fn fake_global_install(prefix: &Path, name: &str) {
    let package = prefix.join("lib/node_modules/pi-web-access");
    std::fs::create_dir_all(package.join("dist")).unwrap();
    std::fs::write(
        package.join("package.json"),
        format!("{{\"name\": \"{name}\", \"version\": \"0.46.0\", \"pi\": {{\"extensions\": [\"./dist\"]}}}}\n"),
    )
    .unwrap();
    std::fs::write(package.join("dist/index.js"), b"export default () => {};\n").unwrap();
}

/// A context whose sandbox sees `usr_local` as `/usr/local` and nothing else.
fn with_usr_local(usr_local: &Path, mode: PiWebAccess) -> AgentContext {
    context(Some("http://192.168.1.50:11434"))
        .with_sandbox_view(SandboxView::new(
            vec![Mount::new(usr_local, "/usr/local")],
            Vec::new(),
        ))
        .with_options(std::collections::BTreeMap::from([(
            "web_access".to_owned(),
            AgentOptionValue::Text(mode.as_str().to_owned()),
        )]))
}

/// GitHub #199: without the option the adapter's default `auto` holds, and
/// the option is read from `agents.pi.options.web_access` and nowhere else.
#[test]
fn web_access_defaults_to_auto_and_is_read_from_the_option() {
    let ctx = context(None);
    assert_eq!(PiWebAccess::of(&ctx), PiWebAccess::Auto);
    for mode in [PiWebAccess::Auto, PiWebAccess::On, PiWebAccess::Off] {
        let usr_local = tempfile::tempdir().unwrap();
        assert_eq!(
            PiWebAccess::of(&with_usr_local(usr_local.path(), mode)),
            mode
        );
    }
}

fn settings_json(ctx: &AgentContext) -> Value {
    serde_json::from_str(&file_at(ctx, &settings_dst(Path::new(HOME)))).unwrap()
}

fn has_web_search_file(ctx: &AgentContext) -> bool {
    PiAdapter::new()
        .files(ctx)
        .unwrap()
        .iter()
        .any(|file| file.dst == web_search_dst(Path::new(HOME)))
}

fn agent_007(ctx: &AgentContext) -> Option<humanitl_core::Diagnostic> {
    PiAdapter::new()
        .preflight(ctx)
        .into_iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_007")
}

#[test]
fn a_global_install_under_usr_local_lands_in_the_settings() {
    let usr_local = tempfile::tempdir().unwrap();
    fake_global_install(usr_local.path(), "pi-web-access");
    for mode in [PiWebAccess::Auto, PiWebAccess::On] {
        let ctx = with_usr_local(usr_local.path(), mode);
        assert_eq!(
            find_web_access(&ctx),
            WebAccessLookup::Found(PathBuf::from(USR_LOCAL_PACKAGE))
        );
        let settings = settings_json(&ctx);
        assert_eq!(
            settings["packages"],
            serde_json::json!([USR_LOCAL_PACKAGE]),
            "{mode:?}: {settings}"
        );
        assert_eq!(settings["defaultProvider"], PROVIDER_ID);

        let web_search: Value =
            serde_json::from_str(&file_at(&ctx, &web_search_dst(Path::new(HOME)))).unwrap();
        assert_eq!(web_search["ssrf"]["trustEnvProxy"], true, "{web_search}");
        let file = PiAdapter::new()
            .files(&ctx)
            .unwrap()
            .into_iter()
            .find(|file| file.dst == web_search_dst(Path::new(HOME)))
            .unwrap();
        assert!(!file.secret);

        let targets: Vec<PathBuf> = PiAdapter::new()
            .files(&ctx)
            .unwrap()
            .into_iter()
            .map(|file| file.dst.clone())
            .collect();
        assert_eq!(targets, file_targets(Path::new(HOME), true, true));
        assert!(agent_007(&ctx).is_none(), "{mode:?}");
    }
}

/// The directory next to pi wins: a global install of pi under any prefix
/// the sandbox mounts brings the extension from the same `node_modules`.
#[test]
fn the_extension_is_found_next_to_pi_itself() {
    let dir = tempfile::tempdir().unwrap();
    // Canonical, so that the mount and the resolved script agree.
    let prefix = std::fs::canonicalize(dir.path()).unwrap();
    let cli = prefix.join("lib/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js");
    write_executable(&cli, PI_SCRIPT);
    std::fs::create_dir_all(prefix.join("bin")).unwrap();
    std::os::unix::fs::symlink(
        "../lib/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js",
        prefix.join("bin/pi"),
    )
    .unwrap();
    write_executable(&prefix.join("bin/node"), "#!/bin/sh\nexit 0\n");
    fake_global_install(&prefix, "pi-web-access");

    let bin = prefix.join("bin").display().to_string();
    let ctx = sandboxed(&[&prefix], &bin, &bin);
    let expected = prefix.join("lib/node_modules/pi-web-access");
    assert_eq!(
        settings_json(&ctx)["packages"],
        serde_json::json!([expected.display().to_string()])
    );
    assert!(has_web_search_file(&ctx));
    assert_eq!(PiAdapter::new().preflight(&ctx), Vec::new());
}

#[test]
fn web_access_off_loads_nothing_even_when_installed() {
    let usr_local = tempfile::tempdir().unwrap();
    fake_global_install(usr_local.path(), "pi-web-access");
    let ctx = with_usr_local(usr_local.path(), PiWebAccess::Off);
    let settings = settings_json(&ctx);
    assert!(settings.get("packages").is_none(), "{settings}");
    assert!(!has_web_search_file(&ctx));
    assert!(agent_007(&ctx).is_none());
}

#[test]
fn web_access_auto_without_the_package_changes_nothing() {
    let usr_local = tempfile::tempdir().unwrap();
    let ctx = with_usr_local(usr_local.path(), PiWebAccess::Auto);
    assert_eq!(find_web_access(&ctx), WebAccessLookup::Missing);
    let settings = settings_json(&ctx);
    assert!(settings.get("packages").is_none(), "{settings}");
    assert!(!has_web_search_file(&ctx));
    assert!(agent_007(&ctx).is_none(), "auto says nothing");
    assert_eq!(
        PiAdapter::new().files(&ctx).unwrap(),
        PiAdapter::new()
            .files(&with_usr_local(usr_local.path(), PiWebAccess::Off))
            .unwrap(),
        "auto without the package is exactly off"
    );
}

#[test]
fn web_access_on_without_the_package_warns_with_the_npm_command() {
    let usr_local = tempfile::tempdir().unwrap();
    let ctx = with_usr_local(usr_local.path(), PiWebAccess::On);
    let finding = agent_007(&ctx).expect("AGENT_007");
    assert_eq!(finding.severity, Severity::Warning);
    assert_eq!(
        finding.fix,
        Some(FixAction::CopyCommand(
            WEB_ACCESS_INSTALL_COMMAND.to_owned()
        ))
    );
    assert!(
        finding.why.contains(WEB_ACCESS_INSTALL_COMMAND),
        "{}",
        finding.why
    );
    assert!(finding.why.contains("~/.pi/agent"), "{}", finding.why);
    assert_eq!(finding.docs.as_deref(), Some(WEB_ACCESS_DOCS_URL));
    // A warning: pi still gets its files and starts, without the extension.
    assert!(settings_json(&ctx).get("packages").is_none());
}

/// A directory named `pi-web-access` with another package in it is not the
/// extension, and an unreadable `package.json` is undecidable: nothing loads,
/// and only the first one is a finding.
#[test]
fn only_a_package_json_that_names_the_extension_counts() {
    let usr_local = tempfile::tempdir().unwrap();
    fake_global_install(usr_local.path(), "pi-web-access-fork");
    let ctx = with_usr_local(usr_local.path(), PiWebAccess::On);
    assert_eq!(find_web_access(&ctx), WebAccessLookup::Missing);
    assert!(settings_json(&ctx).get("packages").is_none());
    assert!(agent_007(&ctx).is_some());

    let broken = tempfile::tempdir().unwrap();
    fake_global_install(broken.path(), "pi-web-access");
    std::fs::write(
        broken
            .path()
            .join("lib/node_modules/pi-web-access/package.json"),
        b"{ not json",
    )
    .unwrap();
    let ctx = with_usr_local(broken.path(), PiWebAccess::On);
    assert_eq!(find_web_access(&ctx), WebAccessLookup::Unknown);
    assert!(settings_json(&ctx).get("packages").is_none());
    assert!(agent_007(&ctx).is_none(), "undecidable is silent");
}

/// A FIFO named `package.json` must not hang the preflight: an `open` of a
/// FIFO blocks until a writer appears. It is no package, so `on` reports it
/// missing (review of HUM-309).
#[test]
fn a_fifo_as_package_json_does_not_hang_the_lookup() {
    let usr_local = tempfile::tempdir().unwrap();
    let package = usr_local.path().join("lib/node_modules/pi-web-access");
    std::fs::create_dir_all(&package).unwrap();
    let status = std::process::Command::new("mkfifo")
        .arg(package.join("package.json"))
        .status()
        .expect("mkfifo runs");
    assert!(status.success());

    let root = usr_local.path().to_path_buf();
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let ctx = with_usr_local(&root, PiWebAccess::On);
        done.send((find_web_access(&ctx), agent_007(&ctx).is_some()))
            .unwrap();
    });
    let (lookup, finding) = wait
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the lookup ends instead of blocking on the FIFO");
    assert_eq!(lookup, WebAccessLookup::Missing);
    assert!(finding, "on with no real package is AGENT_007");
}

/// Die Optionen eines Starts, dessen Ausgabe der Test liest.
#[cfg(target_os = "linux")]
fn captured() -> humanitl_sandbox::LaunchOptions {
    humanitl_sandbox::LaunchOptions {
        stdio: humanitl_sandbox::StdioMode::Capture,
        ..humanitl_sandbox::LaunchOptions::default()
    }
}

/// GitHub #307 for a pi installed on this computer: the package that holds
/// the started script asks for a newer Node.js than the sandbox finds. The
/// range is read above the script behind the link of `bin/`, and the version
/// of the `node` in the sandbox's search path counts.
///
/// Mutation proofs: `package_json_of` that takes a scoped name for a plain
/// one finds no package, `host_finding` that looks `node` up on the host's path takes the
/// newer one; each turns this red.
#[test]
fn pi_on_a_node_that_is_too_old_is_a_finding_before_the_start() {
    use humanitl_sandbox::agent::node::{host_finding, tell_version};

    let base = tempfile::tempdir().unwrap();
    let prefix = base.path().canonicalize().unwrap().join("prefix");
    let package = prefix.join("lib/node_modules/@earendil-works/pi-coding-agent");
    std::fs::create_dir_all(package.join("dist")).unwrap();
    std::fs::create_dir_all(prefix.join("bin")).unwrap();
    write_executable(&package.join("dist/cli.js"), PI_SCRIPT);
    std::os::unix::fs::symlink(
        "../lib/node_modules/@earendil-works/pi-coding-agent/dist/cli.js",
        prefix.join("bin/pi"),
    )
    .unwrap();
    let newer = base.path().join("home-bin");
    std::fs::create_dir_all(&newer).unwrap();
    write_executable(&newer.join("node"), "#!/bin/sh\necho v24.0.0\n");

    let bin = prefix.join("bin");
    write_executable(&bin.join("node"), "a stand-in");
    tell_version(&newer.join("node"), Some("v24.0.0"));
    let search = bin.display().to_string();
    let host = format!("{}:{search}", newer.display());
    let ctx = sandboxed(&[&prefix], &search, &host);
    let check = |node: &str, engines: &str| {
        tell_version(&bin.join("node"), Some(node));
        std::fs::write(
            package.join("package.json"),
            format!(r#"{{"name":"x","version":"1.11.0"{engines}}}"#),
        )
        .unwrap();
        host_finding(&ctx, "pi", std::ffi::OsStr::new("pi"))
    };
    let asks = r#","engines":{"node":">=22.19.0"}"#;

    let found = check("v20.19.2", asks).expect("a finding");
    assert_eq!(found.code.as_str(), "AGENT_024");
    assert_eq!(found.severity, Severity::Blocking);
    assert!(
        found.why.starts_with(&format!(
            "pi 1.11.0 needs Node.js 22.19 or newer, and this computer has 20.19.2 ({}). pi \
             cannot start like this, so no session was started. Next step: install Node.js",
            bin.join("node").display()
        )),
        "{}",
        found.why
    );
    assert_eq!(check("v22.19.0", asks), None);
    assert_eq!(check("", asks), None, "a node that names no version");
    assert_eq!(check("v18.0.0", ""), None, "a package that says nothing");
    assert_eq!(check("v18.0.0", r#","engines":{"node":"new"}"#), None);
}

/// GitHub #307: the service asks a `node` for its version on this computer,
/// so nothing an agent could have written may be that `node`. Three ways to
/// plant one: a search path that leads into the project, a `#!` line of the
/// project's own `agent.command` that names a file of the project, and a
/// folder the sandbox may write to in the search path. Each time a program
/// in its place would leave a mark; the mark never appears and nothing is
/// claimed.
///
/// Mutation proof: with `HostNode::at` without its check, and `first` that
/// goes on where it returns `Unknown`, the planted program runs and this
/// turns red; `node/host/tests.rs` holds each of the two alone.
#[test]
fn a_node_an_agent_could_have_written_never_runs_on_this_computer() {
    use humanitl_sandbox::agent::node::host_finding;

    let base = tempfile::tempdir().unwrap();
    let base = base.path().canonicalize().unwrap();
    let mark = base.join("ran");
    let project = base.join("project");
    let shared = base.join("shared");
    let planted = format!("#!/bin/sh\n: > '{}'\necho v18.0.0\n", mark.display());
    for dir in [&project, &project.join("bin"), &shared] {
        std::fs::create_dir_all(dir).unwrap();
        write_executable(&dir.join("node"), &planted);
    }
    let package = project.join("node_modules/@earendil-works/pi-coding-agent");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::create_dir_all(project.join("node_modules/.bin")).unwrap();
    std::fs::write(
        package.join("package.json"),
        r#"{"version":"1.11.0","engines":{"node":">=22.19.0"}}"#,
    )
    .unwrap();
    std::os::unix::fs::symlink(
        "../@earendil-works/pi-coding-agent/cli.js",
        project.join("node_modules/.bin/pi"),
    )
    .unwrap();
    let command = "./node_modules/.bin/pi";
    let shared_path = shared.display().to_string();
    for (shebang, path) in [
        ("#!/usr/bin/env node", "/work/bin:/usr/bin"),
        ("#!/usr/bin/env node", "bin:/usr/bin"),
        ("#!/usr/bin/env node", ":/usr/bin"),
        ("#!/work/node", "/usr/bin"),
        ("#!/usr/bin/env node", shared_path.as_str()),
        (&format!("#!{shared_path}/node"), "/usr/bin"),
    ] {
        write_executable(&package.join("cli.js"), &format!("{shebang}\nimport x;\n"));
        let mut view =
            SandboxView::same_path(vec![PathBuf::from("/usr"), shared.clone()], Vec::new());
        view.writable.push(shared.clone());
        let ctx = AgentContext::new(
            humanitl_core::ids::SessionId::nil(),
            project.clone(),
            humanitl_config::LlmConfig::default(),
        )
        .with_sandbox_view(view)
        .with_sandbox_path(Some(OsString::from(path)))
        .with_command_override(Some(vec![OsString::from(command)]));
        let found = host_finding(&ctx, "pi", std::ffi::OsStr::new(command));
        assert_eq!(found, None, "{shebang} with {path}");
        assert!(!mark.exists(), "{shebang} with {path} ran the planted node");
    }
}
