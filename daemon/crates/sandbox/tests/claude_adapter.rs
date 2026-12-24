//! The Claude Code adapter (HUM-514).
//!
//! Checked is what the adapter hands the launcher: command, launcher,
//! environment, files, preflight and passthrough rule, all pure functions of
//! the [`AgentContext`]. One test at the end starts a real sandbox with a
//! stand-in for `claude` that checks its environment, without any network
//! and without the vendor's program, beside a fake host home that carries a
//! planted `~/.claude`.

// Die Tests mit echter Sandbox laufen nur unter Linux; ihre Helfer bleiben
// sonst unbenutzt (HUM-312).
#![cfg_attr(not(target_os = "linux"), allow(unused_imports, dead_code))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod passthrough;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use humanitl_config::secret::ApiKey;
use humanitl_config::{AgentBriefing, Language, LlmConfig};
use humanitl_core::rule::{Action, Rule};
use humanitl_core::{FixAction, Method, SessionId};
use humanitl_sandbox::agent::claude::{
    API_KEY_DST, DOCS_URL, ENV_API_KEY, ENV_AUTH_TOKEN, ENV_BASE_URL, ENV_CONFIG_DIR,
    ENV_DISABLE_UPDATES, ENV_MODEL, ENV_NONESSENTIAL_TRAFFIC, ENV_OAUTH_TOKEN, INSTALL_COMMAND,
    KEY_START_API_KEY, KEY_START_AUTH_TOKEN, KEY_START_NO_KEY, KEY_START_OAUTH_TOKEN,
    NO_KEY_PLACEHOLDER, OAUTH_TOKEN_DST, OUTER_BOUNDARY_DE, OUTER_BOUNDARY_EN, briefing_dst,
    file_targets, skill_dst,
};
use humanitl_sandbox::agent::{cloud, depot, files_on_reserved_targets, inference, shown_program};
use humanitl_sandbox::{
    AdapterRegistry, AgentAdapter, AgentContext, AgentKey, ClaudeCodeAdapter, SandboxBackend,
    SandboxProfile, SandboxView, files_inside_work,
};
use passthrough::passes;

/// A key long enough for `ApiKey::new`.
const KEY: &str = "sk-ant-test-0123456789abcdef";

/// The home of the agent in the sandbox, as the shipped profile sets it.
const HOME: &str = "/home/agent";

/// What the planted host login carries; it must appear nowhere in the
/// sandbox.
const HOST_MARKER: &str = "host-login-marker-5f1c9a";

fn context(endpoint: Option<&str>) -> AgentContext {
    let llm = LlmConfig {
        endpoint: endpoint.map(|text| url::Url::parse(text).unwrap()),
        ..LlmConfig::default()
    };
    AgentContext::new(SessionId::nil(), PathBuf::from("/home/u/proj"), llm)
}

fn keyed(endpoint: Option<&str>) -> AgentContext {
    context(endpoint).with_llm_key(AgentKey::Key(ApiKey::new(KEY).unwrap()))
}

fn env_map(ctx: &AgentContext) -> BTreeMap<String, String> {
    ClaudeCodeAdapter::new().env(ctx).into_iter().collect()
}

fn words(command: &[OsString]) -> Vec<String> {
    command
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect()
}

fn file_at(ctx: &AgentContext, dst: &Path) -> String {
    let files = ClaudeCodeAdapter::new().files(ctx).unwrap();
    let file = files
        .iter()
        .find(|file| file.dst == dst)
        .unwrap_or_else(|| panic!("{} is missing", dst.display()));
    String::from_utf8(file.content.clone()).unwrap()
}

#[test]
fn the_registry_knows_claude_code() {
    let registry = AdapterRegistry::builtin();
    let adapter = registry.get("claude").expect("claude is registered");
    assert_eq!(adapter.program(), "claude");
    assert_eq!(adapter.install_command(), INSTALL_COMMAND);
    assert_eq!(adapter.docs_url(), DOCS_URL);
    assert!(adapter.is_fullscreen_tui());
    assert!(adapter.is_native_program(), "one native executable");
    assert!(adapter.is_agent_command(&[OsString::from("/usr/local/bin/claude")]));
    assert!(!adapter.is_agent_command(&[OsString::from("bash")]));
}

#[test]
fn the_command_is_claude_or_agent_command() {
    let adapter = ClaudeCodeAdapter::new();
    assert_eq!(words(&adapter.command(&context(None))), ["claude"]);
    let own = context(None).with_command_override(Some(vec![
        OsString::from("claude"),
        OsString::from("--model"),
        OsString::from("opus"),
    ]));
    assert_eq!(words(&adapter.command(&own)), ["claude", "--model", "opus"]);
}

/// The env kit: configuration directory in the sandbox's own home, no
/// nonessential traffic, no update, the sandbox's CA; never a key.
///
/// Mutation proofs: `NODE_EXTRA_CA_CERTS` dropped from `env` turns the CA
/// assert red ("CA missing"); `ANTHROPIC_API_KEY` with the key in `env`
/// turns the last loop red ("key as argument": `bwrap` carries every
/// variable of the plan as `--setenv` in its `argv`).
#[test]
fn the_env_kit_points_at_the_sandbox_and_carries_no_key() {
    let ctx = keyed(None);
    let env = env_map(&ctx);
    assert_eq!(env[ENV_CONFIG_DIR], format!("{HOME}/.claude"));
    assert_eq!(env[ENV_NONESSENTIAL_TRAFFIC], "1");
    assert_eq!(env[ENV_DISABLE_UPDATES], "1");
    assert_eq!(env["HOME"], HOME);
    assert_eq!(
        env["NODE_EXTRA_CA_CERTS"],
        ctx.ca_path_sandbox.to_string_lossy(),
        "the sandbox's CA joins Claude Code's own roots"
    );
    assert_eq!(
        ctx.ca_path_sandbox,
        Path::new(humanitl_sandbox::profile::CA_CERT_DST)
    );
    assert!(!env.contains_key(ENV_BASE_URL), "no gateway: {env:?}");
    assert!(!env.contains_key(ENV_MODEL), "no gateway: {env:?}");
    for (name, value) in &env {
        assert!(!value.contains(KEY), "the key reached the plan as {name}");
        assert_ne!(name, ENV_API_KEY);
        assert_ne!(name, ENV_AUTH_TOKEN);
    }
}

/// `CLAUDE_CONFIG_DIR` follows the home the agent really sees, never the
/// host's home.
#[test]
fn the_configuration_directory_follows_the_sandbox_home_and_not_the_host() {
    let ctx = context(None)
        .with_home(PathBuf::from("/home/other"))
        .with_host_home(Some(PathBuf::from("/home/u")));
    let env = env_map(&ctx);
    assert_eq!(env[ENV_CONFIG_DIR], "/home/other/.claude");
    for (name, value) in &env {
        assert!(
            !value.contains("/home/u"),
            "{name}={value} names the host's home"
        );
    }
}

/// A gateway in `llm.endpoint` becomes `ANTHROPIC_BASE_URL` without user,
/// password, query and an `OpenAI` surface; one on the loopback under the
/// reserved name the proxy maps (HUM-387); the first model goes along.
#[test]
fn a_gateway_becomes_the_base_url() {
    let mut ctx = context(Some("https://user:pw@gw.example.com/anthropic/v1?x=1"));
    ctx.llm.models = vec!["claude-sonnet".to_owned(), "other".to_owned()];
    let env = env_map(&ctx);
    assert_eq!(env[ENV_BASE_URL], "https://gw.example.com/anthropic");
    assert_eq!(env[ENV_MODEL], "claude-sonnet");

    let local = env_map(&context(Some("http://127.0.0.1:4000")));
    assert_eq!(
        local[ENV_BASE_URL],
        format!("http://{}:4000", humanitl_core::LLM_ALIAS_HOST)
    );

    // The Anthropic API in `llm.endpoint` is no gateway.
    let direct = env_map(&context(Some("https://api.anthropic.com")));
    assert!(!direct.contains_key(ENV_BASE_URL), "{direct:?}");
}

/// Only the Anthropic API itself is direct: `https`, port 443, root or
/// `/v1`. The same host on another port or below a path is a gateway, and
/// every part of the adapter names that one target (HUM-514, review).
///
/// Mutation proof: `is_direct_api` that compares only the host turns the
/// second block red.
#[test]
fn only_the_anthropic_api_itself_is_direct() {
    use humanitl_sandbox::agent::claude::{
        inference_endpoint, is_direct_api, key_header, passthrough_authority, uses_gateway,
    };
    for direct in [
        "https://api.anthropic.com",
        "https://api.anthropic.com/",
        "https://api.anthropic.com/v1",
        "https://api.anthropic.com:443/v1/",
    ] {
        let url = url::Url::parse(direct).unwrap();
        assert!(is_direct_api(&url), "{direct}");
        let llm = context(Some(direct)).llm;
        assert!(!uses_gateway(&llm), "{direct}");
        assert_eq!(key_header(&llm), "x-api-key");
        assert_eq!(
            passthrough_authority(&llm).as_deref(),
            Some("api.anthropic.com:443")
        );
    }
    for gateway in [
        "https://api.anthropic.com:8443/tenant/v1",
        "https://api.anthropic.com/tenant",
        "http://api.anthropic.com",
        "https://api.anthropic.com/v1?x=1",
        "https://user:pw@api.anthropic.com",
    ] {
        let url = url::Url::parse(gateway).unwrap();
        assert!(!is_direct_api(&url), "{gateway}");
        let ctx = keyed(Some(gateway));
        assert!(uses_gateway(&ctx.llm), "{gateway}");
        assert_eq!(key_header(&ctx.llm), "authorization");
        assert_eq!(inference_endpoint(&ctx.llm).as_ref(), Some(&url));
        assert!(env_map(&ctx).contains_key(ENV_BASE_URL), "{gateway}");
        assert_eq!(
            words(&ClaudeCodeAdapter::new().launcher(&ctx))[2],
            KEY_START_AUTH_TOKEN
        );
    }
    let odd = context(Some("https://api.anthropic.com:8443/tenant/v1")).llm;
    let rules = ClaudeCodeAdapter::new().llm_passthrough(&odd);
    assert!(!rules.is_empty());
    assert!(rules.iter().all(|rule| rule.matcher.port == Some(8443)));
    assert_eq!(
        passthrough_authority(&odd).as_deref(),
        Some("api.anthropic.com:8443")
    );
}

/// A token of the documented form of `claude setup-token`; no real one.
const SIGN_IN_TOKEN: &str = "sk-ant-oat01-StandIn_0123456789-abcdefghijKLMNOP";

/// GitHub #191: the subscription token goes as its own sandbox file, and its
/// launcher moves it into `CLAUDE_CODE_OAUTH_TOKEN`; with a key beside it
/// the key wins in files and launcher alike, so a session never holds both.
/// The rule says the token only without a gateway and without a key.
///
/// Mutation proof: `files` that lay the token beside a key (no `else`)
/// turns the "one secret" assert red.
#[test]
fn the_subscription_token_has_its_own_file_and_launcher_and_a_key_wins() {
    let adapter = ClaudeCodeAdapter::new();
    let token = || AgentKey::Key(ApiKey::new(SIGN_IN_TOKEN).unwrap());
    let signed = context(None).with_sign_in(token());
    assert_eq!(
        words(&adapter.launcher(&signed)),
        ["/bin/sh", "-c", KEY_START_OAUTH_TOKEN, "claude"]
    );
    assert!(KEY_START_OAUTH_TOKEN.contains(OAUTH_TOKEN_DST));
    assert!(KEY_START_OAUTH_TOKEN.contains(&format!("export {ENV_OAUTH_TOKEN}")));
    let files = adapter.files(&signed).unwrap();
    let secrets: Vec<_> = files.iter().filter(|file| file.secret).collect();
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].dst, Path::new(OAUTH_TOKEN_DST));
    assert_eq!(secrets[0].content, SIGN_IN_TOKEN.as_bytes());
    assert!(!env_map(&signed).contains_key(ENV_OAUTH_TOKEN));
    assert!(
        !env_map(&signed)
            .values()
            .any(|value| value.contains(SIGN_IN_TOKEN))
    );

    let both = keyed(None).with_sign_in(token());
    assert_eq!(
        words(&adapter.launcher(&both)),
        ["/bin/sh", "-c", KEY_START_API_KEY, "claude"]
    );
    let files = adapter.files(&both).unwrap();
    let secrets: Vec<_> = files.iter().filter(|file| file.secret).collect();
    assert_eq!(secrets.len(), 1, "one secret per session");
    assert_eq!(secrets[0].dst, Path::new(API_KEY_DST));

    let none = AgentKey::None;
    let key = AgentKey::Withheld;
    assert!(adapter.takes_sign_in(&context(None).llm, &none));
    assert!(!adapter.takes_sign_in(&context(None).llm, &key));
    assert!(!adapter.takes_sign_in(&context(Some("https://gw.example.com")).llm, &none));
    assert!(adapter.takes_sign_in(&context(Some("https://api.anthropic.com")).llm, &none));
    assert!(adapter.sign_in_form().is_some());
    for other in ["opencode", "codex", "pi", "agy"] {
        let registry = AdapterRegistry::builtin();
        let other = registry.get(other).unwrap();
        assert!(other.sign_in_form().is_none());
        assert!(!other.takes_sign_in(&context(None).llm, &none));
    }
}

/// Without a key no launcher; with one a shell in front of the agent that
/// reads the key file, `ANTHROPIC_API_KEY` towards the Anthropic API and
/// `ANTHROPIC_AUTH_TOKEN` towards a gateway. The key itself stands in none
/// of the words.
///
/// Mutation proof ("key as argument"): a launcher that writes the key into
/// its script turns the last assert red.
#[test]
fn the_launcher_moves_the_key_from_its_file_into_the_environment() {
    let adapter = ClaudeCodeAdapter::new();
    assert!(adapter.launcher(&context(None)).is_empty());

    let direct = words(&adapter.launcher(&keyed(None)));
    assert_eq!(direct, ["/bin/sh", "-c", KEY_START_API_KEY, "claude"]);
    assert!(KEY_START_API_KEY.contains(API_KEY_DST));
    assert!(KEY_START_API_KEY.contains("export ANTHROPIC_API_KEY"));

    let gateway = words(&adapter.launcher(&keyed(Some("https://gw.example.com"))));
    assert_eq!(gateway, ["/bin/sh", "-c", KEY_START_AUTH_TOKEN, "claude"]);
    assert!(KEY_START_AUTH_TOKEN.contains("export ANTHROPIC_AUTH_TOKEN"));

    // A plan announces the key without reading it: the same words.
    let withheld = context(None).with_llm_key(AgentKey::Withheld);
    assert_eq!(words(&adapter.launcher(&withheld)), direct);

    for word in direct.iter().chain(&gateway) {
        assert!(!word.contains(KEY), "the key reached argv: {word}");
    }
}

/// GitHub #320: a server of one's own without a key gets a fixed word as its
/// token, because the address alone does not replace a sign-in. The vendor's
/// own host gets none, on whatever port or path, and a key goes first. The
/// word stands neither in the environment of the plan nor in a file.
///
/// Mutation proof: without the check of the host in `takes_placeholder` the
/// addresses at the vendor get the word.
#[test]
fn only_a_server_of_ones_own_without_a_key_gets_the_placeholder() {
    let adapter = ClaudeCodeAdapter::new();
    for own in ["http://127.0.0.1:8080", "https://gw.example.com/anthropic"] {
        let ctx = context(Some(own));
        assert_eq!(
            words(&adapter.launcher(&ctx)),
            ["/bin/sh", "-c", KEY_START_NO_KEY, "claude"],
            "{own}"
        );
        assert!(!env_map(&ctx).contains_key(ENV_AUTH_TOKEN), "{own}");
        assert_eq!(
            words(&adapter.launcher(&keyed(Some(own))))[2],
            KEY_START_AUTH_TOKEN
        );
    }
    for vendor in [
        "https://api.anthropic.com",
        "https://api.anthropic.com/v1",
        "https://api.anthropic.com:8443",
        "https://api.anthropic.com/other",
    ] {
        assert!(
            adapter.launcher(&context(Some(vendor))).is_empty(),
            "{vendor}"
        );
    }
}

/// The launcher sets the word only where the session has no credential yet.
#[test]
fn the_placeholder_replaces_no_credential_of_the_session() {
    let token = |set: Option<(&str, &str)>| {
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", KEY_START_NO_KEY, "claude", "/bin/sh", "-c"])
            .arg(r#"printf %s "${ANTHROPIC_AUTH_TOKEN-unset}""#)
            .env_clear()
            .envs(set)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(token(None), NO_KEY_PLACEHOLDER);
    assert_eq!(token(Some((ENV_AUTH_TOKEN, "own"))), "own");
    assert_eq!(token(Some((ENV_API_KEY, "own"))), "unset");
}

/// The program behind the launcher is what the sessions list shows.
#[test]
fn the_sessions_list_sees_through_the_launcher() {
    let adapter = ClaudeCodeAdapter::new();
    let mut command = adapter.launcher(&keyed(None));
    command.push(OsString::from("/run/humanitl/agent/claude"));
    command.push(OsString::from("--resume"));
    assert_eq!(
        shown_program(&command).map(|program| program.to_string_lossy().into_owned()),
        Some("/run/humanitl/agent/claude".to_owned())
    );
}

/// The key file, the briefing at the managed place with the sentence about
/// the outer boundary, and the skill; nothing in `/work`, nothing on a
/// reserved target.
#[test]
fn the_files_are_key_briefing_and_skill() {
    let ctx = keyed(None);
    let files = ClaudeCodeAdapter::new().files(&ctx).unwrap();
    let key = files.iter().find(|file| file.secret).expect("the key file");
    assert_eq!(key.dst, Path::new(API_KEY_DST));
    assert_eq!(key.content, KEY.as_bytes());
    assert_eq!(files.iter().filter(|file| file.secret).count(), 1);

    let home = Path::new(HOME);
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(briefing_dst(home), Path::new("/etc/claude-code/CLAUDE.md"));
        assert_eq!(
            skill_dst(home),
            Path::new("/etc/claude-code/.claude/skills/humanitl/SKILL.md")
        );
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(
            briefing_dst(home),
            Path::new("/home/agent/.claude/CLAUDE.md")
        );
        assert_eq!(
            skill_dst(home),
            Path::new("/home/agent/.claude/skills/humanitl/SKILL.md")
        );
    }
    let mut targets: Vec<PathBuf> = files
        .iter()
        .filter(|file| !file.secret)
        .map(|file| file.dst.clone())
        .collect();
    targets.sort();
    let mut expected = file_targets(home, true);
    expected.sort();
    assert_eq!(targets, expected);

    let briefing = file_at(&ctx, &briefing_dst(home));
    assert!(briefing.contains("Blocked by Humanitl."), "{briefing}");
    assert!(briefing.contains(OUTER_BOUNDARY_EN), "{briefing}");
    assert!(
        briefing.contains("api.anthropic.com:443"),
        "the briefing names the passthrough: {briefing}"
    );
    let skill = file_at(&ctx, &skill_dst(home));
    assert!(skill.starts_with("---\nname: humanitl\n"), "{skill}");

    let german = keyed(None).with_language(Language::De);
    assert!(file_at(&german, &briefing_dst(home)).contains(OUTER_BOUNDARY_DE));

    assert!(files_inside_work(&files, Path::new("/work")).is_empty());
    assert!(files_on_reserved_targets(&files).is_empty());
    for file in &files {
        assert!(
            !file.dst.starts_with("/home/u"),
            "{} lies in the host's home",
            file.dst.display()
        );
    }
}

#[test]
fn without_key_and_briefing_there_are_no_files() {
    let ctx = context(None).with_briefing(AgentBriefing { enabled: false });
    assert!(ClaudeCodeAdapter::new().files(&ctx).unwrap().is_empty());
    assert!(file_targets(Path::new(HOME), false).is_empty());
}

/// The passthrough: only the Messages endpoints of `api.anthropic.com`, or
/// of the gateway below its path prefix; `POST` only.
#[test]
fn the_passthrough_covers_the_messages_endpoints_only() {
    let adapter = ClaudeCodeAdapter::new();
    let rules = adapter.llm_passthrough(&context(None).llm);
    let [direct] = rules.as_slice() else {
        panic!("one rule: {rules:?}");
    };
    assert!(direct.passthrough_llm);
    assert!(
        !direct.allow_private,
        "the Anthropic API is no private address"
    );
    assert_eq!(
        direct.matcher.host,
        humanitl_core::rule::HostPattern::Exact(
            humanitl_core::HostName::parse("api.anthropic.com").unwrap()
        )
    );
    assert_eq!(
        direct.matcher.path_prefixes,
        ["/v1/messages?", "/v1/messages/count_tokens?"]
    );
    assert_eq!(direct.matcher.methods, Some(vec![Method::POST]));
    assert_eq!(direct.matcher.port, Some(443));

    let rules = adapter.llm_passthrough(&context(Some("http://10.0.0.5:4000/anthropic")).llm);
    let [gateway] = rules.as_slice() else {
        panic!("one rule: {rules:?}");
    };
    assert!(gateway.allow_private);
    assert_eq!(
        gateway.matcher.path_prefixes,
        [
            "/anthropic/v1/messages?",
            "/anthropic/v1/messages/count_tokens?"
        ]
    );
    assert_eq!(gateway.matcher.port, Some(4000));
}

/// The method-path pairs Claude Code needs and no others (HUM-568,
/// acceptance criterion 1): `POST` on the two Messages endpoints, and no
/// `GET` there, no model list, no subpath.
#[test]
fn the_passthrough_pairs_are_the_ones_claude_code_needs() {
    for (ctx, base) in [
        (context(None), "https://api.anthropic.com"),
        (
            context(Some("http://10.0.0.5:4000/anthropic")),
            "http://10.0.0.5:4000/anthropic",
        ),
    ] {
        let rules = ClaudeCodeAdapter::new().llm_passthrough(&ctx.llm);
        let at = |path: &str| format!("{base}{path}");
        assert!(passes(&rules, &Method::POST, &at("/v1/messages"), None));
        assert!(passes(
            &rules,
            &Method::POST,
            &at("/v1/messages?beta=true"),
            None
        ));
        assert!(passes(
            &rules,
            &Method::POST,
            &at("/v1/messages/count_tokens"),
            None
        ));
        for (method, path) in [
            (Method::GET, "/v1/messages"),
            (Method::GET, "/v1/messages/count_tokens"),
            (Method::GET, "/v1/models"),
            (Method::POST, "/v1/messages/batches"),
            (Method::POST, "/v1/files"),
        ] {
            assert!(
                !passes(&rules, &method, &at(path), None),
                "{method} {base}{path} must be held"
            );
        }
    }
}

/// The two connection checks Claude Code does before its sign-in, measured
/// (GitHub #360).
const HELLO: [&str; 2] = [
    "https://api.anthropic.com/api/hello",
    "https://platform.claude.com/v1/oauth/hello",
];

/// The connection checks of a session with this `llm.endpoint` and cloud
/// setting, from the same function the background service asks.
fn session_checks(endpoint: Option<&str>, cloud: humanitl_config::LlmCloud) -> Vec<Rule> {
    let mut config = humanitl_config::Config::default();
    "claude".clone_into(&mut config.agent.adapter);
    config.llm.endpoint = endpoint.map(|text| url::Url::parse(text).unwrap());
    config.llm.cloud = cloud;
    inference::session_connection_checks(&ClaudeCodeAdapter::new(), &config)
}

/// Exactly the two measured requests pass (GitHub #360, acceptance
/// criterion 2); every neighbour is held: another method, a longer, shorter
/// or differently spelled path, a query, even an empty one, another port,
/// `http`, another host and an upgrade.
///
/// Mutation proofs: `Method::POST` beside `GET`, a prefix instead of the
/// exact path, and `exact_path_entry` instead of
/// `exact_path_entry_without_query` in `connection_check::rules` each turn
/// this test red.
#[test]
fn only_the_two_connection_checks_pass_unheld() {
    let rules = session_checks(None, humanitl_config::LlmCloud::Allow);
    assert_eq!(rules.len(), HELLO.len(), "{rules:?}");
    for url in HELLO {
        assert!(passes(&rules, &Method::GET, url, None), "{url}");
        for method in [
            Method::POST,
            Method::HEAD,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ] {
            assert!(!passes(&rules, &method, url, None), "{method} {url}");
        }
        assert!(
            !passes(
                &rules,
                &Method::GET,
                url,
                Some(humanitl_core::Upgrade::WebSocket)
            ),
            "an upgrade at {url}"
        );
        for tail in ["/", "/x", "x", "?", "?x=1", "/../v1/files", "%2Fx", ";x"] {
            let other = format!("{url}{tail}");
            assert!(!passes(&rules, &Method::GET, &other, None), "{other}");
        }
    }
    for other in [
        "http://api.anthropic.com/api/hello",
        "http://api.anthropic.com:443/api/hello",
        "https://api.anthropic.com:8443/api/hello",
        "https://api.anthropic.com/api",
        "https://api.anthropic.com/v1/oauth/hello",
        "https://api.anthropic.com/v1/files",
        "http://platform.claude.com/v1/oauth/hello",
        "https://platform.claude.com:8443/v1/oauth/hello",
        "https://platform.claude.com/api/hello",
        "https://platform.claude.com/v1/oauth/token",
        "https://claude.ai/api/hello",
        "https://x.api.anthropic.com/api/hello",
    ] {
        assert!(!passes(&rules, &Method::GET, other, None), "{other}");
    }
}

/// With a gateway, a server of one's own or `llm.cloud = "block"` there is no
/// such rule (GitHub #360, acceptance criterion 3); the address of the
/// Anthropic API itself in `llm.endpoint` is no gateway.
///
/// Mutation proofs: without the `uses_gateway` test in
/// `claude::connection_checks`, and without the `is_block` test in
/// `inference::session_connection_checks`, this test is red.
#[test]
fn a_gateway_and_the_cloud_lock_leave_no_connection_check() {
    use humanitl_config::LlmCloud;
    for gateway in [
        "http://127.0.0.1:4000",
        "http://10.0.0.5:4000/anthropic",
        "https://gateway.example.com",
        "https://api.anthropic.com:8443",
        "https://api.anthropic.com/tenant/v1",
    ] {
        let rules = session_checks(Some(gateway), LlmCloud::Allow);
        assert!(rules.is_empty(), "{gateway}: {rules:?}");
    }
    assert!(session_checks(None, LlmCloud::Block).is_empty());
    let direct = "https://api.anthropic.com/v1";
    assert!(session_checks(Some(direct), LlmCloud::Block).is_empty());
    assert_eq!(session_checks(Some(direct), LlmCloud::Allow).len(), 2);
}

/// A connection check is a plain bundled rule with a note and a fixed id of
/// its own, not the passthrough (GitHub #360), so every rule of the person
/// decides first: a block over the host, and one over everything, stops the
/// check.
///
/// Mutation proof: `.passthrough_llm(true)` in `connection_check::rules`.
#[test]
fn a_connection_check_is_no_passthrough_and_a_block_of_the_person_wins() {
    let rules = session_checks(None, humanitl_config::LlmCloud::Allow);
    let mut ids: Vec<u128> = rules
        .iter()
        .map(|rule| rule.id.as_uuid().as_u128())
        .collect();
    ids.extend(humanitl_sandbox::agent::passthrough::PASSTHROUGH_RULE_IDS);
    let shipped = humanitl_rules::parse_rules(ClaudeCodeAdapter::new().default_rules())
        .expect("the bundled rules parse")
        .0;
    ids.extend(shipped.iter().map(|rule| rule.id.as_uuid().as_u128()));
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all, "an id stands twice");

    for rule in &rules {
        assert!(rule.bundled && !rule.passthrough_llm, "{rule:?}");
        assert!(!rule.allow_private && !rule.stream, "{rule:?}");
        let note = rule.note.as_deref().unwrap_or_default();
        assert!(note.contains("before its sign-in shows"), "{note}");
    }

    for pattern in ["\"**\"", "api.anthropic.com", "platform.claude.com"] {
        let mut set = humanitl_rules::parse_rules(&format!(
            "version: 1\nrules:\n  - action: block\n    match: {{ host: {pattern} }}\n"
        ))
        .expect("the person's rule parses")
        .0;
        set.add_bundled(rules.iter().cloned());
        for url in HELLO {
            let url = url::Url::parse(url).unwrap();
            let host = humanitl_core::HostName::parse(url.host_str().unwrap()).unwrap();
            let verdict = set.evaluate(
                &humanitl_rules::RequestKey::new(
                    &host,
                    &Method::GET,
                    url.path(),
                    humanitl_core::Scheme::Https,
                    443,
                ),
                jiff::Timestamp::now(),
                SessionId::nil(),
            );
            let blocked = pattern.contains('*') || url.host_str() == Some(pattern);
            let expected = if blocked {
                Action::Block
            } else {
                Action::Allow
            };
            assert_eq!(verdict.action(), expected, "{pattern} {url}");
        }
    }
}

/// No other agent gets a connection check from here (GitHub #360).
#[test]
fn only_claude_code_declares_connection_checks() {
    let registry = AdapterRegistry::builtin();
    for id in registry.ids() {
        let adapter = registry.get(id).unwrap();
        let checks = adapter.connection_checks(&LlmConfig::default());
        assert_eq!(!checks.is_empty(), id == "claude", "{id}: {checks:?}");
    }
}

/// Without `llm.endpoint` the inference goes to `api.anthropic.com`, so the
/// notice of HUM-516 appears; a local gateway keeps it here.
#[test]
fn the_inference_goes_to_anthropic_without_a_gateway() {
    let mut config = humanitl_config::Config::default();
    config.agent.adapter = "claude".to_owned();
    let found = cloud::cloud_inference(&config).expect("a cloud provider");
    assert_eq!(found.provider, "api.anthropic.com");
    config.llm.endpoint = Some(url::Url::parse("http://127.0.0.1:4000").unwrap());
    assert_eq!(cloud::cloud_inference(&config), None);
}

/// The preflight names `claude` and the native installer when it is missing.
#[test]
fn the_preflight_names_the_installer_when_claude_is_missing() {
    let empty = tempfile::tempdir().unwrap();
    let dir = empty.path().display().to_string();
    let ctx = context(None)
        .with_host_path(Some(OsString::from(&dir)))
        .with_sandbox_view(SandboxView::same_path(
            vec![empty.path().to_path_buf()],
            Vec::new(),
        ))
        .with_sandbox_path(Some(OsString::from(&dir)));
    let found = ClaudeCodeAdapter::new().preflight(&ctx);
    let missing = found
        .iter()
        .find(|diagnostic| diagnostic.code.as_str() == "AGENT_001")
        .unwrap_or_else(|| panic!("AGENT_001 in {found:?}"));
    // A native program: the fix points `agent.command` at it, and the
    // finding names the installer beside it (HUM-278).
    assert!(
        matches!(&missing.fix, Some(FixAction::CopyCommand(command)) if command.contains("claude")),
        "{:?}",
        missing.fix
    );
    assert!(
        format!("{missing:?}").contains(INSTALL_COMMAND),
        "the installer is named: {missing:?}"
    );
    assert_eq!(missing.docs.as_deref(), Some(DOCS_URL));
}

/// The depot recipe: the keys that run a command, as the settings reference
/// lists them, and no credential format until the owner walkthrough has
/// measured it (HUM-553); the login is the subscription sign-in of
/// GitHub #191.
#[test]
fn the_depot_recipe_lists_the_command_keys_and_declares_no_format() {
    let recipe = ClaudeCodeAdapter::new()
        .depot_recipe()
        .expect("a depot recipe");
    for key in [
        "hooks",
        "apiKeyHelper",
        "statusLine",
        "mcpServers",
        "env",
        "awsAuthRefresh",
        "awsCredentialExport",
        "gcpAuthRefresh",
        "otelHeadersHelper",
        "fileSuggestion",
        "processWrapper",
    ] {
        assert!(recipe.command_keys.contains(&key), "{key} is missing");
    }
    assert_eq!(recipe.config_env, Some(ENV_CONFIG_DIR));
    assert_eq!(recipe.update_off, &[(ENV_DISABLE_UPDATES, "1")]);
    assert_eq!(recipe.credential_file, Some(".credentials.json"));
    assert_eq!(
        recipe.credential_format, None,
        "the format is not published"
    );
    // GitHub #191: the login is `claude setup-token`, whose token the
    // background service keeps; no credential file is taken back.
    let login = recipe.login_run.expect("the subscription sign-in");
    assert_eq!(login.args, ["setup-token"]);
    assert_eq!(login.callback, None);
    let token = login.token.expect("a token sign-in");
    assert_eq!(token.prefix, "sk-ant-oat01-");
    assert_eq!(token.env, ENV_OAUTH_TOKEN);
    assert_eq!(token.valid_days, 365);
    let hosts: Vec<&str> = login.hosts.iter().map(|host| host.host).collect();
    assert_eq!(
        hosts,
        [
            "claude.ai",
            "claude.com",
            "platform.claude.com",
            "sso.claude.com"
        ]
    );
    assert_eq!(recipe.login, depot::LoginFlow::PastedCode);
}

// --- Integration: a real sandbox with a stand-in for claude ----------------

/// What the stand-in checks, as far as Humanitl is concerned: the key in its
/// environment, the configuration directory on the sandbox's home and empty,
/// the CA readable, the briefing and skill, nothing of the host's login.
/// The fake host home comes as `$1`. The script names only the key's prefix:
/// the whole key in it would stand in `argv`.
const STAND_IN: &str = r#"
host_home=$1
case $ANTHROPIC_API_KEY in sk-ant-test-*) [ "$ANTHROPIC_API_KEY" = "$(cat /etc/humanitl/claude/llm-api-key)" ] && echo key=env ;; *) echo key=missing ;; esac
[ -z "$ANTHROPIC_AUTH_TOKEN" ] && echo token=unset
[ -z "$ANTHROPIC_BASE_URL" ] && echo base=unset
echo "config=$CLAUDE_CONFIG_DIR"
echo "nonessential=$CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC updates=$DISABLE_UPDATES"
grep -q 'BEGIN CERTIFICATE' "$NODE_EXTRA_CA_CERTS" && echo ca=readable
grep -q 'Blocked by Humanitl.' /etc/claude-code/CLAUDE.md && echo briefing=ok
grep -q 'outer boundary' /etc/claude-code/CLAUDE.md && echo boundary=ok
head -n 2 /etc/claude-code/.claude/skills/humanitl/SKILL.md | grep -q '^name: humanitl$' && echo skill=ok
if [ -z "$(ls -A "$CLAUDE_CONFIG_DIR" 2>/dev/null)" ]; then echo config_dir=empty; else echo "config_dir=$(ls -A "$CLAUDE_CONFIG_DIR")"; fi
[ ! -e "$HOME/.claude.json" ] && [ ! -e "$HOME/.claude/.credentials.json" ] && echo host_login=absent
[ ! -e "$host_home" ] && echo host_home=absent
if grep -rqs -D skip host-login-marker-5f1c9a /home /etc /tmp /work /run 2>/dev/null; then echo marker=found; else echo marker=absent; fi
mkdir -p "$CLAUDE_CONFIG_DIR" && echo '{}' > "$CLAUDE_CONFIG_DIR/.claude.json" && echo config_dir=writable
if echo x > /etc/humanitl/claude/llm-api-key 2>/dev/null; then echo key_file=writable; else echo key_file=read_only; fi
"#;

/// A stand-in for `claude` behind the adapter's launcher in a real sandbox:
/// the key arrives in its environment and in no `argv`, the CA and the
/// briefing are there, and nothing of a planted host `~/.claude` is visible
/// (HUM-514, acceptance criterion 2).
///
/// Mutation proofs: an adapter whose `files` copies
/// `<host_home>/.claude/.credentials.json` into the configuration directory
/// ("host login mounted") turns `marker=absent` and `config_dir=empty` red;
/// a launcher that exports a literal key, or `env` with `ANTHROPIC_API_KEY`
/// ("key as argument"), turns the `argv` assert red.
#[cfg(target_os = "linux")]
#[test]
fn a_stand_in_finds_its_key_and_nothing_of_the_host_login_in_a_real_sandbox() {
    let Some((fx, backend)) =
        sandbox_or_skip("a_stand_in_finds_its_key_and_nothing_of_the_host_login_in_a_real_sandbox")
    else {
        return;
    };
    // The fake host home with a planted login; never the developer's own.
    let host_home = fx.root.join("host-home");
    std::fs::create_dir_all(host_home.join(".claude")).unwrap();
    std::fs::write(
        host_home.join(".claude/.credentials.json"),
        format!("{{\"token\": \"{HOST_MARKER}\"}}"),
    )
    .unwrap();
    std::fs::write(
        host_home.join(".claude.json"),
        format!("{{\"oauthAccount\": \"{HOST_MARKER}\"}}"),
    )
    .unwrap();

    let adapter = ClaudeCodeAdapter::new();
    let ctx = keyed(None).with_host_home(Some(host_home.clone()));
    let mut command = adapter.launcher(&ctx);
    assert!(!command.is_empty(), "a key brings the launcher");
    command.extend(
        ["sh", "-c", STAND_IN, "claude"]
            .iter()
            .map(OsString::from)
            .chain(std::iter::once(host_home.clone().into_os_string())),
    );
    let mut session = fx.context(&[]);
    session.command = command;
    session.files = adapter.files(&ctx).expect("the adapter renders its files");
    session.session_env.extend(adapter.env(&ctx));

    let plan = backend
        .plan(&humanitl_sandbox::PlanRequest::new(
            &fx.profile,
            &session,
            &captured(),
        ))
        .expect("the plan builds");
    for word in &plan.argv {
        assert!(
            !word.to_string_lossy().contains(KEY),
            "the key reached argv: {}",
            word.to_string_lossy()
        );
    }
    for (name, value) in &plan.env {
        assert!(!value.contains(KEY), "the key reached the plan as {name}");
    }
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
        "key=env",
        "token=unset",
        "base=unset",
        "config=/home/agent/.claude",
        "nonessential=1 updates=1",
        "ca=readable",
        "briefing=ok",
        "boundary=ok",
        "skill=ok",
        "config_dir=empty",
        "host_login=absent",
        "host_home=absent",
        "marker=absent",
        "config_dir=writable",
        "key_file=read_only",
    ] {
        assert!(stdout.contains(line), "{line} is missing in:\n{stdout}");
    }
    assert_eq!(checks.len(), 3, "{checks:?}");
    for check in &checks {
        assert!(
            check.passed,
            "guarantee {:?} failed with Claude Code's files: {check:?}",
            check.check
        );
    }
}

/// Skips without a usable `bwrap` or shim, and refuses to skip under CI;
/// the same pattern as in `pi_adapter.rs`.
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
    root: PathBuf,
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
                .with("XDG_RUNTIME_DIR", root.join("run").to_string_lossy())
                .with("HOME", root.join("host-home").to_string_lossy()),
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
        std::fs::write(
            &ca,
            b"-----BEGIN CERTIFICATE-----\nMIIBplaceholder\n-----END CERTIFICATE-----\n",
        )
        .map_err(|err| why("no placeholder CA", &err))?;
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
            root,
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

fn captured() -> humanitl_sandbox::LaunchOptions {
    humanitl_sandbox::LaunchOptions {
        stdio: humanitl_sandbox::StdioMode::Capture,
        ..humanitl_sandbox::LaunchOptions::default()
    }
}
