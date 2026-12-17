//! „Ein sechster Agent" (GitHub #197): Ein Adapter, der nur in einem
//! Test-Register steht, erscheint in der Liste der Agenten, im
//! Startvorschlag, in der Auswahl von `agent.adapter`, auf der Erlaubnisliste
//! der Umgebung und in der Antwort von `Agents`, ohne dass irgendeine andere
//! Stelle ihn nennt. Jede dieser Listen leitet sich aus den Beschreibungen
//! der Adapter ab; eine, die wieder von Hand geführt wird, färbt den Test rot.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::path::Path;

use humanitl_config::agents::SourceLock;
use humanitl_config::paths::Paths;
use humanitl_config::{Config, Language, LlmConfig};
use humanitl_core::Diagnostic;
use humanitl_core::rule::Rule;
use humanitl_sandbox::agent::depot::seal::CredentialKeys;
use humanitl_sandbox::agent::depot::{KnownAgent, known_agents_of};
use humanitl_sandbox::{
    AdapterRegistry, AgentAdapter, AgentContext, AgentDescriptor, AntigravityAdapter,
    ClaudeCodeAdapter, CodexAdapter, OpenCodeAdapter, PiAdapter, SandboxFile,
};

/// Die Variable, die nur der sechste Agent sichtbar macht.
const SIXTH_ENV: &str = "SIXTH_AGENT_NO_UPDATE";

/// Die Beschreibung des Stellvertreters: nichts davon steht anderswo.
const SIXTH: AgentDescriptor = AgentDescriptor {
    known: KnownAgent {
        id: "sixth",
        display_name: "Sixth Agent",
        program: "sixth-agent",
        host_installs: &["/usr/bin/sixth-agent"],
        recipe: None,
    },
    install_command: "true",
    docs_url: "https://example.test/sixth",
    about: "",
    visible_env: &[SIXTH_ENV],
    user_bin_dirs: &[],
    fullscreen_tui: true,
    native_program: true,
    launch_scripts: &[],
    version_probe_env: &[],
    system_config_dirs: &[],
    options: &[],
};

/// Ein Adapter, der nur seine Beschreibung mitbringt.
struct Sixth;

impl AgentAdapter for Sixth {
    fn descriptor(&self) -> &'static AgentDescriptor {
        &SIXTH
    }
    fn command(&self, _ctx: &AgentContext) -> Vec<OsString> {
        vec![OsString::from(SIXTH.program())]
    }
    fn env(&self, _ctx: &AgentContext) -> Vec<(String, String)> {
        vec![(SIXTH_ENV.to_owned(), "1".to_owned())]
    }
    fn files(&self, _ctx: &AgentContext) -> Result<Vec<SandboxFile>, Diagnostic> {
        Ok(Vec::new())
    }
    fn default_rules(&self) -> &'static str {
        ""
    }
    fn llm_passthrough(&self, _llm: &LlmConfig) -> Vec<Rule> {
        Vec::new()
    }
    fn preflight(&self, _ctx: &AgentContext) -> Vec<Diagnostic> {
        Vec::new()
    }
}

/// Die eingebauten Adapter und dahinter der sechste.
fn registry() -> AdapterRegistry {
    AdapterRegistry::from_adapters(vec![
        Box::new(OpenCodeAdapter::new()),
        Box::new(PiAdapter::new()),
        Box::new(ClaudeCodeAdapter::new()),
        Box::new(CodexAdapter::new()),
        Box::new(AntigravityAdapter::new()),
        Box::new(Sixth),
    ])
}

fn paths(dir: &Path) -> Paths {
    Paths::new(humanitl_config::Env::from_pairs([
        ("HOME", dir.display().to_string()),
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        ("XDG_DATA_HOME", dir.join("data").display().to_string()),
        ("XDG_RUNTIME_DIR", dir.join("run").display().to_string()),
        ("PATH", "/nonexistent".to_owned()),
    ]))
}

#[test]
fn a_sixth_agent_appears_everywhere_without_another_change() {
    let registry = registry();
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let config = Config::default();
    let lock = SourceLock::none();

    // 1. Die Liste der Agenten.
    assert_eq!(registry.ids().last(), Some(&"sixth"));
    let known = known_agents_of(&registry);
    assert_eq!(known.last(), Some(&SIXTH.known));

    // 2. Der Startvorschlag.
    let facts = crate::projects::proposal::agents_in(&registry, &paths, &config, &lock);
    let sixth = facts
        .iter()
        .find(|facts| facts.id == "sixth")
        .expect("in the proposal");
    assert_eq!(sixth.display_name, "Sixth Agent");
    assert_eq!(
        sixth.host.as_ref().unwrap_err().code.as_str(),
        "AGENT_001",
        "{sixth:?}"
    );
    assert_eq!(sixth.depot.as_ref().unwrap_err().code.as_str(), "AGENT_015");

    // 3. Die Auswahl von `agent.adapter` im Katalog.
    for language in [Language::En, Language::De] {
        let catalog =
            crate::config_rpc::named_agents(humanitl_config::catalog::catalog(language), &registry);
        let entry = catalog
            .entries
            .iter()
            .find(|entry| entry.id == humanitl_config::catalog::AGENT_ADAPTER_ENTRY)
            .unwrap();
        let choices: Vec<(&str, &str)> = entry
            .choices
            .iter()
            .map(|choice| (choice.value.as_str(), choice.title.as_str()))
            .collect();
        assert_eq!(choices.len(), 6, "{choices:?}");
        assert_eq!(choices.last(), Some(&("sixth", "Sixth Agent")));
    }

    // 4. Die Erlaubnisliste der Umgebung.
    let visible = crate::sandbox::visible_env_of(&registry);
    assert!(visible.contains(&SIXTH_ENV), "{visible:?}");
    assert!(!crate::sandbox::is_visible_env_name(SIXTH_ENV));

    // 5. Die Antwort von `Agents`.
    let keys = CredentialKeys::new(
        humanitl_config::secret::KeyStore::for_paths(&paths).with_secret_tool(None),
    );
    let status = crate::agents::status_of(&registry, &paths, &config, &lock, None, &keys);
    let depot = status
        .agents
        .iter()
        .find(|entry| entry.agent == "sixth")
        .expect("in the Agents answer");
    assert_eq!(depot.display_name, "Sixth Agent");
    assert_eq!(depot.source, "host");
    assert!(!depot.depot_supported);

    // 6. Seine Fähigkeiten, aus der Beschreibung (GitHub #198).
    let capabilities = depot.capabilities.as_ref().expect("capabilities");
    assert_eq!(
        capabilities.login_flow(),
        crate::v1::AgentLoginFlow::Unspecified
    );
    assert!(!capabilities.isolated_install);
    assert_eq!(
        capabilities.isolated_install_refused,
        humanitl_sandbox::agent::descriptor::NO_RECIPE
    );
    assert!(capabilities.fullscreen_tui);
    assert!(!capabilities.own_inference);
    assert!(!capabilities.needs_model_server);
    assert_eq!(capabilities.docs_url, SIXTH.docs_url);
    assert_eq!(capabilities.install_hint, SIXTH.install_command);
}
