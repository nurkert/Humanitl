//! Tests of the `Agents` RPC and of the lock on every way of writing the
//! source (HUM-518).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use humanitl_config::agents::{AgentSource, LockScope, SourceLock};

use super::*;

fn paths(dir: &Path) -> Paths {
    Paths::new(humanitl_config::Env::from_pairs([
        ("HOME", dir.display().to_string()),
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        ("XDG_DATA_HOME", dir.join("data").display().to_string()),
        ("XDG_RUNTIME_DIR", dir.join("run").display().to_string()),
    ]))
}

/// Keys without any keyring: the person's keyring is never asked.
fn no_keyring() -> CredentialKeys {
    CredentialKeys::new(
        humanitl_config::secret::KeyStore::for_paths(&paths(Path::new("/nonexistent")))
            .with_secret_tool(None),
    )
}

/// Keys behind a stand-in of `secret-tool` that keeps its entries in `dir`.
fn fake_keyring(paths: &Paths, dir: &Path) -> CredentialKeys {
    let store = dir.join("keyring");
    std::fs::create_dir_all(&store).unwrap();
    let script = dir.join("secret-tool");
    crate::test_support::write_executable(
        &script,
        &format!(
            "#!/bin/sh\nstore='{}'\nfor last; do :; done\n\
             case \"$1\" in\n  store) cat > \"$store/$last\" ;;\n  \
             lookup) [ -f \"$store/$last\" ] || exit 1; cat \"$store/$last\" ;;\nesac\n",
            store.display()
        ),
    );
    CredentialKeys::new(
        humanitl_config::secret::KeyStore::for_paths(paths).with_secret_tool(Some(
            humanitl_config::system_tool::SystemTool::stand_in(script),
        )),
    )
}

#[allow(clippy::unnecessary_wraps)]
fn set_encryption(enabled: bool) -> Option<v1::agents_request::Op> {
    Some(v1::agents_request::Op::SetEncryption(
        v1::agents_request::SetEncryption { enabled },
    ))
}

fn locked() -> SourceLock {
    SourceLock::none()
        .lock(
            LockScope::All,
            AgentSource::Depot,
            "/etc/humanitl/policy.toml",
        )
        .unwrap()
}

fn fill(paths: &Paths, agent: &str) {
    let depot = paths.agents_dir().join(agent);
    let version = depot.join("program/2.1.0");
    for dir in [
        paths.agents_dir(),
        depot.clone(),
        depot.join("program"),
        version.clone(),
        depot.join("credentials"),
    ] {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(
        version.join("manifest.json"),
        r#"{"version":"2.1.0","signature":"verified"}"#,
    )
    .unwrap();
    std::fs::set_permissions(
        version.join("manifest.json"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    std::os::unix::fs::symlink("program/2.1.0", depot.join("current")).unwrap();
}

#[allow(clippy::unnecessary_wraps)]
fn status_op() -> Option<v1::agents_request::Op> {
    Some(v1::agents_request::Op::Status(
        v1::agents_request::Status::default(),
    ))
}

#[allow(clippy::unnecessary_wraps)]
fn set(agent: &str, source: &str) -> Option<v1::agents_request::Op> {
    Some(v1::agents_request::Op::SetSource(
        v1::agents_request::SetSource {
            agent: agent.to_owned(),
            source: source.to_owned(),
        },
    ))
}

fn of<'a>(status: &'a v1::AgentsStatus, agent: &str) -> &'a v1::AgentDepot {
    status
        .agents
        .iter()
        .find(|entry| entry.agent == agent)
        .unwrap()
}

#[test]
fn the_status_lists_every_registered_agent_from_host_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let status = answer(
        &paths(dir.path()),
        &SourceLock::none(),
        None,
        &no_keyring(),
        status_op(),
    )
    .unwrap();
    let ids: Vec<&str> = status
        .agents
        .iter()
        .map(|entry| entry.agent.as_str())
        .collect();
    assert_eq!(ids, humanitl_config::agents::KNOWN_AGENTS);
    for entry in &status.agents {
        assert_eq!(entry.source, "host", "{entry:?}");
        assert_eq!(entry.origin, "default");
        assert!(entry.locked_by.is_empty());
    }
    assert!(of(&status, "claude").depot_supported);
}

#[test]
fn the_status_reads_version_and_signature_from_the_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let status = answer(
        &paths,
        &SourceLock::none(),
        Some("claude"),
        &no_keyring(),
        set("claude", "depot"),
    )
    .unwrap();
    let claude = of(&status, "claude");
    assert_eq!(claude.source, "depot");
    assert_eq!(claude.origin, "agents.<id>.source");
    assert_eq!(claude.version, "2.1.0");
    assert_eq!(claude.signature, "verified");
    assert!(!claude.logged_in);
    assert!(claude.in_use);
    assert!(claude.size_bytes > 0);
    assert!(
        claude
            .diagnostics
            .iter()
            .any(|found| found.code == "AGENT_009"),
        "{claude:?}"
    );
    let text = std::fs::read_to_string(paths.config_path()).unwrap();
    assert!(text.contains("source = \"depot\""), "{text}");
}

/// Under a lock every way of writing `host` is refused, and the file stays
/// as it was: `agents source`, `ChangeSetting` and the generic settings row
/// through `SetConfig` for one agent and for all. `humanitl config set` has
/// its own test in the CLI.
#[test]
fn under_the_lock_no_way_writes_host_and_the_file_stays() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    std::fs::create_dir_all(paths.config_dir()).unwrap();
    std::fs::write(paths.config_path(), "# mine\n").unwrap();
    let lock = locked();

    let refused = answer(&paths, &lock, None, &no_keyring(), set("claude", "host")).unwrap_err();
    assert_eq!(refused.code.as_str(), "AGENT_010");
    assert!(
        refused.why.contains("/etc/humanitl/policy.toml"),
        "{}",
        refused.why
    );
    assert!(refused.fix.is_none());
    for key in ["agents.claude.source", "agents.source"] {
        let refused = crate::config_rpc::set_locked(
            &paths,
            key,
            "host",
            "",
            &lock,
            &humanitl_config::PolicyLocks::none(),
        )
        .unwrap_err();
        assert_eq!(refused.code.as_str(), "AGENT_010", "{key}");
    }
    assert_eq!(
        std::fs::read_to_string(paths.config_path()).unwrap(),
        "# mine\n"
    );

    let status = answer(&paths, &lock, None, &no_keyring(), status_op()).unwrap();
    let claude = of(&status, "claude");
    assert_eq!(claude.source, "depot");
    assert_eq!(claude.origin, "policy");
    assert_eq!(claude.locked_by, "/etc/humanitl/policy.toml");
}

#[test]
fn set_config_writes_the_source_without_a_lock() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    crate::config_rpc::set_locked(
        &paths,
        "agents.source",
        "depot",
        "",
        &SourceLock::none(),
        &humanitl_config::PolicyLocks::none(),
    )
    .unwrap();
    assert!(crate::config_rpc::is_form_key(
        "agents.codex.credential_writeback"
    ));
    assert!(!crate::config_rpc::is_form_key("agents.unknown.source"));
    let status = answer(
        &paths,
        &SourceLock::none(),
        None,
        &no_keyring(),
        status_op(),
    )
    .unwrap();
    assert_eq!(of(&status, "codex").source, "depot");
    assert_eq!(of(&status, "codex").origin, "agents.source");
}

/// `remove` is refused while the running session uses the depot and keeps
/// the source; otherwise the depot is gone.
#[test]
fn remove_waits_for_the_session_and_keeps_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    answer(
        &paths,
        &SourceLock::none(),
        None,
        &no_keyring(),
        set("claude", "depot"),
    )
    .unwrap();
    let remove = || {
        Some(v1::agents_request::Op::Remove(v1::agents_request::Remove {
            agent: "claude".to_owned(),
        }))
    };
    let refused = answer(
        &paths,
        &SourceLock::none(),
        Some("claude"),
        &no_keyring(),
        remove(),
    )
    .unwrap_err();
    assert_eq!(refused.code.as_str(), "AGENT_018");
    assert!(paths.agents_dir().join("claude").exists());

    let status = answer(&paths, &SourceLock::none(), None, &no_keyring(), remove()).unwrap();
    assert!(!paths.agents_dir().join("claude").exists());
    let claude = of(&status, "claude");
    assert_eq!(claude.source, "depot", "remove does not change the source");
    assert!(
        claude
            .diagnostics
            .iter()
            .any(|found| found.code == "AGENT_008"),
        "a session with depot says not installed: {claude:?}"
    );
}

#[test]
fn an_unknown_agent_or_source_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    for op in [set("aider", "depot"), set("claude", "cloud"), None] {
        let refused = answer(&paths, &SourceLock::none(), None, &no_keyring(), op).unwrap_err();
        assert_eq!(refused.code.as_str(), "CONFIG_003");
    }
}

/// One doctor line per agent with the source `depot`, none for `host`.
#[test]
fn the_doctor_has_a_line_per_depot_agent() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let mut config = Config::default();
    config.agents.claude.source = Some(AgentSource::Depot);
    config.agents.codex.source = Some(AgentSource::Depot);
    let mut report = v1::DoctorReport::default();
    let chosen = chosen_in(&paths, &config);
    insert_doctor_lines(&mut report, &paths, &config, &SourceLock::none(), &chosen);
    let ids: Vec<&str> = report
        .checks
        .iter()
        .map(|check| check.id.as_str())
        .collect();
    assert_eq!(ids, ["agent-depot-claude", "agent-depot-codex"]);
    assert!(
        report.checks[0]
            .evidence
            .contains("2.1.0 installed in isolation, not logged in"),
        "{:?}",
        report.checks[0]
    );
    assert_eq!(report.checks[0].status, v1::CheckStatus::Warn as i32);
    assert_eq!(report.checks[1].status, v1::CheckStatus::Fail as i32);
}

/// The agents the doctor weighs for `config`, without layers.
fn chosen_in(paths: &Paths, config: &Config) -> DoctorAgents {
    let resolved = humanitl_config::Resolved {
        config: config.clone(),
        origins: std::collections::BTreeMap::new(),
        profiles: Vec::new(),
        diagnostics: Vec::new(),
        beneath: std::collections::BTreeMap::new(),
        removed_runtime: None,
        level_layers: Vec::new(),
    };
    DoctorAgents::of(
        paths,
        &resolved,
        &SourceLock::none(),
        crate::doctor_agents::LastUsed::Known(None),
    )
}

/// GitHub #265: an agent nobody chose is never `WARN` or `FAIL`, even where
/// `agents.source` sends every agent to the isolated installation. Its
/// finding stays on the line as a notice; the chosen agent keeps its
/// warning.
///
/// Mutation proof: without the arm `Some(found) if !picked` in
/// `insert_doctor_lines` the line of `OpenCode` is `FAIL` with `AGENT_008`
/// and this fails.
#[test]
fn an_agent_nobody_chose_is_at_most_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let mut config = Config::default();
    "claude".clone_into(&mut config.agent.adapter);
    config.agents.source = AgentSource::Depot;
    config.agents.claude.source = Some(AgentSource::Depot);
    let chosen = chosen_in(&paths, &config);
    assert!(chosen.is_chosen("claude"));
    assert!(!chosen.is_chosen("opencode"));
    let mut report = v1::DoctorReport::default();
    insert_doctor_lines(&mut report, &paths, &config, &SourceLock::none(), &chosen);
    let line = |id: &str| {
        report
            .checks
            .iter()
            .find(|check| check.id == format!("agent-depot-{id}"))
            .unwrap_or_else(|| panic!("a line for {id}: {:?}", report.checks))
    };
    let claude = line("claude");
    assert_eq!(claude.status, v1::CheckStatus::Warn as i32, "{claude:?}");
    assert_eq!(claude.diagnostic.as_ref().unwrap().code, "AGENT_009");
    for check in report
        .checks
        .iter()
        .filter(|check| check.id != "agent-depot-claude")
    {
        assert_eq!(check.status, v1::CheckStatus::Ok as i32, "{check:?}");
        if let Some(found) = &check.diagnostic {
            assert_eq!(found.severity, v1::Severity::Info as i32, "{check:?}");
        }
    }
    let opencode = line("opencode");
    assert_eq!(opencode.diagnostic.as_ref().unwrap().code, "AGENT_008");
    assert!(opencode.evidence.contains("not chosen"), "{opencode:?}");
}

#[test]
fn install_and_update_go_to_the_sandbox_service() {
    let wish = v1::agents_request::Maintain {
        agent: "claude".to_owned(),
        version: " 2.1.89 ".to_owned(),
    };
    let (task, got) = maintenance_of(Some(&v1::agents_request::Op::Install(wish.clone()))).unwrap();
    assert_eq!(task, MaintenanceTask::Install);
    assert_eq!(wanted_version(&got.version).as_deref(), Some("2.1.89"));
    let (task, _) = maintenance_of(Some(&v1::agents_request::Op::Update(wish.clone()))).unwrap();
    assert_eq!(task, MaintenanceTask::Update);
    assert_eq!(wanted_version("  "), None);
    assert!(
        maintenance_of(Some(&v1::agents_request::Op::Status(
            v1::agents_request::Status::default()
        )))
        .is_none()
    );
    // The answer of this module never runs one itself.
    let dir = tempfile::tempdir().unwrap();
    let found = answer(
        &paths(dir.path()),
        &SourceLock::none(),
        None,
        &no_keyring(),
        Some(v1::agents_request::Op::Install(wish)),
    )
    .unwrap_err();
    assert_eq!(found.code, CONFIG_003);
}

#[test]
fn every_answer_names_the_last_run_of_its_agent() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let mut status = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    let run = v1::AgentMaintenance {
        sandbox_id: "s1".to_owned(),
        task: "install".to_owned(),
        state: "running".to_owned(),
        ..v1::AgentMaintenance::default()
    };
    let runs = std::collections::BTreeMap::from([("claude".to_owned(), run.clone())]);
    with_maintenance(&mut status, &runs);
    for entry in &status.agents {
        let expected = (entry.agent == "claude").then(|| run.clone());
        assert_eq!(entry.maintenance, expected, "{}", entry.agent);
    }
}

/// HUM-521: the client switches its buttons by `actions` and decides
/// nothing itself; the daemon derives them from recipe, depot and lock.
#[test]
fn the_actions_follow_recipe_depot_and_lock() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let fresh = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    let claude = of(&fresh, "claude").actions.unwrap();
    assert!(claude.install && !claude.update && !claude.config && !claude.remove);
    assert!(claude.source_host && claude.source_depot);
    // Claude Code declares no login run yet (HUM-520), so no login.
    assert!(!claude.login);
    // pi installs through the vendor's npm package (GitHub #202).
    let pi = of(&fresh, "pi").actions.unwrap();
    assert!(pi.install && pi.source_depot && pi.source_host);
    assert!(!pi.remove, "no depot, nothing to remove");
    assert!(of(&fresh, "pi").credential_writeback);
    // OpenCode installs from the depot (#110); it takes a key, so no login.
    let opencode = of(&fresh, "opencode").actions.unwrap();
    assert!(opencode.install && !opencode.login && !opencode.remove);

    fill(&paths, "claude");
    let filled = status(&paths, &Config::default(), &locked(), None, &no_keyring());
    let entry = of(&filled, "claude");
    assert_eq!(entry.versions, vec!["2.1.0"]);
    let claude = entry.actions.unwrap();
    assert!(!claude.install && claude.update && claude.config && claude.config_show);
    assert!(claude.remove);
    assert!(!claude.source_host, "the lock takes host away");

    let used = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        Some("claude"),
        &no_keyring(),
    );
    assert!(!of(&used, "claude").actions.unwrap().remove);
}

#[test]
fn a_running_run_takes_back_every_maintenance_action() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let mut status = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    let run = v1::AgentMaintenance {
        sandbox_id: "s1".to_owned(),
        task: "update".to_owned(),
        state: "running".to_owned(),
        ..v1::AgentMaintenance::default()
    };
    let runs = std::collections::BTreeMap::from([("claude".to_owned(), run)]);
    with_maintenance(&mut status, &runs);
    let actions = of(&status, "claude").actions.unwrap();
    assert!(!actions.update && !actions.config && !actions.remove && !actions.install);
    assert!(actions.config_show && actions.source_host);
}

/// HUM-521 (review): a depot can always be removed, as `agents remove`
/// does; since GitHub #202 every built-in agent has a recipe, and pi's (its
/// vendor's npm package) offers an update but no login and no configuration
/// run.
#[test]
fn a_depot_without_recipe_can_be_removed() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "pi");
    let state = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    let actions = of(&state, "pi").actions.unwrap();
    assert!(actions.remove && actions.config_show && actions.update);
    assert!(!actions.install && !actions.login && !actions.config);
}

/// HUM-521 (review): a depot that fails its checks takes no install; the
/// run would stop with `AGENT_013`.
#[test]
fn an_unusable_depot_offers_no_install() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let current = paths.agents_dir().join("claude/current");
    std::fs::remove_file(&current).unwrap();
    std::fs::write(&current, b"not a link").unwrap();
    let state = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    let entry = of(&state, "claude");
    assert!(entry.version.is_empty());
    let actions = entry.actions.unwrap();
    assert!(!actions.install && !actions.update, "{entry:?}");
    assert!(actions.remove);
}

/// HUM-521 (review): no run while the daemon could not start a session.
#[test]
fn without_a_start_no_run_is_offered() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let mut state = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    with_startable(&mut state, true);
    assert!(of(&state, "claude").actions.unwrap().update);
    with_startable(&mut state, false);
    let actions = of(&state, "claude").actions.unwrap();
    assert!(!actions.install && !actions.update && !actions.login && !actions.config);
    assert!(actions.remove && actions.config_show);
}

/// HUM-521 (review): after a restart of the daemon a configuration that
/// waits on disk still stands in the status, ahead of an ended run.
#[test]
fn a_configuration_waiting_on_disk_is_shown() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let pending = account::pending_dir(&paths, "claude");
    std::fs::create_dir_all(&pending).unwrap();
    std::fs::write(pending.join("settings.json"), br#"{"hooks":{}}"#).unwrap();
    std::fs::write(pending.join("notes.md"), "be nice").unwrap();
    let mut state = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    let run = of(&state, "claude").maintenance.clone().unwrap();
    assert_eq!(run.state, "confirm");
    assert_eq!(run.task, "config");
    let found = |path: &str| {
        let mut files = run.config_changes.iter();
        files.find(|change| change.path == path).unwrap()
    };
    assert_eq!(found("settings.json").unchecked, "");
    assert_eq!(found("notes.md").unchecked, "unknown_format");
    assert_eq!(run.config_proposal.len(), 64);
    assert_eq!(run.config_dir, pending.display().to_string());
    let ended = v1::AgentMaintenance {
        task: "install".to_owned(),
        state: "done".to_owned(),
        ..v1::AgentMaintenance::default()
    };
    let runs = std::collections::BTreeMap::from([("claude".to_owned(), ended)]);
    with_maintenance(&mut state, &runs);
    assert_eq!(
        of(&state, "claude").maintenance.clone().unwrap().state,
        "confirm"
    );
    // A run this daemon remembers keeps its sandbox, but the list and its
    // identifier are those of the disk: another list could not be accepted.
    let remembered = v1::AgentMaintenance {
        sandbox_id: "maint-claude".to_owned(),
        config_proposal: "older".to_owned(),
        ..run.clone()
    };
    let runs = std::collections::BTreeMap::from([("claude".to_owned(), remembered)]);
    with_maintenance(&mut state, &runs);
    let shown = of(&state, "claude").maintenance.clone().unwrap();
    assert_eq!(shown.sandbox_id, "maint-claude");
    assert_eq!(shown.config_proposal, run.config_proposal);
    // Nothing waits any more: there is no question left to show.
    std::fs::remove_dir_all(&pending).unwrap();
    let mut state = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    with_maintenance(&mut state, &runs);
    assert!(of(&state, "claude").maintenance.is_none());
}

/// The consent to a waiting configuration goes with the identifier the status
/// named. A client that sends none, such as an older one, takes nothing over.
#[test]
fn an_acceptance_needs_the_identifier_from_the_status() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let pending = account::pending_dir(&paths, "claude");
    std::fs::create_dir_all(&pending).unwrap();
    std::fs::write(pending.join("settings.json"), r#"{"theme":"dark"}"#).unwrap();
    let ask = |op| answer(&paths, &SourceLock::none(), None, &no_keyring(), Some(op));
    let state = ask(v1::agents_request::Op::Status(
        v1::agents_request::Status::default(),
    ))
    .unwrap();
    let shown = of(&state, "claude")
        .maintenance
        .clone()
        .unwrap()
        .config_proposal;
    let accept = |config_proposal: &str| {
        ask(v1::agents_request::Op::ConfigAccept(
            v1::agents_request::Agent {
                agent: "claude".to_owned(),
                config_proposal: config_proposal.to_owned(),
            },
        ))
    };
    for wrong in ["", "older"] {
        assert_eq!(accept(wrong).unwrap_err().code.as_str(), "AGENT_019");
        assert!(pending.exists());
    }
    let state = accept(&shown).unwrap();
    assert!(of(&state, "claude").maintenance.is_none());
    assert!(!pending.exists());
}

#[test]
fn accept_and_discard_are_told_apart() {
    let wish = || v1::agents_request::Agent {
        agent: "claude".to_owned(),
        ..v1::agents_request::Agent::default()
    };
    assert_eq!(
        config_decision_of(Some(&v1::agents_request::Op::ConfigAccept(wish()))),
        Some(("claude".to_owned(), true))
    );
    assert_eq!(
        config_decision_of(Some(&v1::agents_request::Op::ConfigDiscard(wish()))),
        Some(("claude".to_owned(), false))
    );
}

/// HUM-523: the switch over the RPC seals the stored credential file and
/// writes `agents.encrypt_credentials`; off opens it and removes the line.
/// The status follows both ways.
#[test]
fn set_encryption_seals_the_files_and_writes_the_setting() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let stored = paths
        .agents_dir()
        .join("claude/credentials/.credentials.json");
    std::fs::write(&stored, br#"{"token":"secret-token"}"#).unwrap();
    std::fs::set_permissions(&stored, std::fs::Permissions::from_mode(0o600)).unwrap();
    let keys = fake_keyring(&paths, dir.path());

    let status = answer(
        &paths,
        &SourceLock::none(),
        None,
        &keys,
        set_encryption(true),
    )
    .unwrap();
    let encryption = status.encryption.clone().unwrap();
    assert!(encryption.enabled && encryption.configured && encryption.keyring);
    assert!(
        encryption.diagnostics.is_empty(),
        "{:?}",
        encryption.diagnostics
    );
    assert!(of(&status, "claude").credentials_encrypted);
    let bytes = std::fs::read(&stored).unwrap();
    assert!(seal::is_sealed(&bytes));
    assert!(!bytes.windows(12).any(|window| window == b"secret-token"));
    let config = std::fs::read_to_string(paths.config_path()).unwrap();
    assert!(config.contains("encrypt_credentials = true"), "{config}");

    let status = answer(
        &paths,
        &SourceLock::none(),
        None,
        &keys,
        set_encryption(false),
    )
    .unwrap();
    let encryption = status.encryption.clone().unwrap();
    assert!(!encryption.enabled && !encryption.configured);
    assert!(!of(&status, "claude").credentials_encrypted);
    assert_eq!(
        std::fs::read(&stored).unwrap(),
        br#"{"token":"secret-token"}"#
    );
    let config = std::fs::read_to_string(paths.config_path()).unwrap_or_default();
    assert!(!config.contains("encrypt_credentials"), "{config}");
}

/// Without a keyring the setting is refused: no line in `config.toml`, the
/// file as it was, and the status says why the switch stays off.
#[test]
fn set_encryption_without_a_keyring_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let stored = paths
        .agents_dir()
        .join("claude/credentials/.credentials.json");
    std::fs::write(&stored, br#"{"token":"t"}"#).unwrap();
    std::fs::set_permissions(&stored, std::fs::Permissions::from_mode(0o600)).unwrap();
    let refused = answer(
        &paths,
        &SourceLock::none(),
        None,
        &no_keyring(),
        set_encryption(true),
    )
    .unwrap_err();
    assert_eq!(refused.code, AGENT_020, "{}", refused.why);
    assert!(!paths.config_path().exists());
    assert_eq!(std::fs::read(&stored).unwrap(), br#"{"token":"t"}"#);
    let status = answer(
        &paths,
        &SourceLock::none(),
        None,
        &no_keyring(),
        status_op(),
    )
    .unwrap();
    let encryption = status.encryption.unwrap();
    assert!(!encryption.enabled && !encryption.keyring);
    assert_eq!(encryption.diagnostics[0].code, "AGENT_020");
}

/// A hand edit of `config.toml` is named in the status until a start or the
/// switch follows it.
#[test]
fn a_hand_edited_setting_is_named_in_the_status() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    std::fs::create_dir_all(paths.config_path().parent().unwrap()).unwrap();
    std::fs::write(
        paths.config_path(),
        "[agents]\nencrypt_credentials = true\n",
    )
    .unwrap();
    let keys = fake_keyring(&paths, dir.path());
    let status = answer(&paths, &SourceLock::none(), None, &keys, status_op()).unwrap();
    let encryption = status.encryption.unwrap();
    assert!(encryption.configured && !encryption.enabled);
    assert!(
        encryption
            .diagnostics
            .iter()
            .any(|found| found.code == "AGENT_020" && found.why.contains("config.toml says")),
        "{:?}",
        encryption.diagnostics
    );
}

/// HUM-523, review: a switch that a crash interrupted is finished before the
/// status answers; afterwards the file is sealed and `config.toml` says so.
#[test]
fn the_status_finishes_an_interrupted_switch_first() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let stored = paths
        .agents_dir()
        .join("claude/credentials/.credentials.json");
    std::fs::write(&stored, br#"{"token":"secret-token"}"#).unwrap();
    std::fs::set_permissions(&stored, std::fs::Permissions::from_mode(0o600)).unwrap();
    let keys = fake_keyring(&paths, dir.path());
    // On and off once: the key lies in the keyring, as before any journal.
    answer(
        &paths,
        &SourceLock::none(),
        None,
        &keys,
        set_encryption(true),
    )
    .unwrap();
    answer(
        &paths,
        &SourceLock::none(),
        None,
        &keys,
        set_encryption(false),
    )
    .unwrap();
    // What a crash right after writing the journal leaves.
    std::fs::write(
        paths.agents_dir().join("credential-seal.journal"),
        br#"{"version":1,"target":true,"files":[["claude",".credentials.json"]]}"#,
    )
    .unwrap();
    let status = answer(&paths, &SourceLock::none(), None, &keys, status_op()).unwrap();
    let encryption = status.encryption.clone().unwrap();
    assert!(
        encryption.enabled && encryption.configured,
        "{encryption:?}"
    );
    assert!(of(&status, "claude").credentials_encrypted);
    assert!(seal::is_sealed(&std::fs::read(&stored).unwrap()));
    assert!(!paths.agents_dir().join("credential-seal.journal").exists());
}

/// GitHub #198: every entry carries its adapter's capabilities, the four
/// login forms included, and the install hint and docs of the adapter.
#[test]
fn every_entry_carries_the_capabilities_of_its_adapter() {
    let dir = tempfile::tempdir().unwrap();
    let status = answer(
        &paths(dir.path()),
        &SourceLock::none(),
        None,
        &no_keyring(),
        status_op(),
    )
    .unwrap();
    let caps = |agent: &str| of(&status, agent).capabilities.clone().unwrap();
    assert_eq!(caps("claude").login_flow(), v1::AgentLoginFlow::PastedCode);
    assert_eq!(caps("codex").login_flow(), v1::AgentLoginFlow::DeviceCode);
    assert_eq!(caps("agy").login_flow(), v1::AgentLoginFlow::ApiKey);
    assert_eq!(
        caps("opencode").login_flow(),
        v1::AgentLoginFlow::TerminalPrompt
    );
    assert_eq!(caps("pi").login_flow(), v1::AgentLoginFlow::ApiKey);
    assert!(caps("claude").isolated_install);
    assert!(caps("claude").isolated_install_refused.is_empty());
    // GitHub #202: the Antigravity CLI and pi install through their
    // vendor's installer.
    for agent in ["agy", "pi"] {
        assert!(caps(agent).isolated_install, "{agent}");
        assert!(caps(agent).isolated_install_refused.is_empty(), "{agent}");
    }
    assert!(caps("opencode").own_inference);
    assert!(caps("opencode").needs_model_server);
    assert!(!caps("codex").own_inference);
    let registry = AdapterRegistry::builtin();
    for entry in &status.agents {
        let adapter = registry.get(&entry.agent).unwrap();
        let shown = entry.capabilities.as_ref().unwrap();
        assert_eq!(shown.install_hint, adapter.install_command());
        assert_eq!(shown.docs_url, adapter.docs_url());
        assert_eq!(shown.fullscreen_tui, adapter.is_fullscreen_tui());
    }
}

/// GitHub #202: every entry names the anchor of its install: of the
/// installed version as its manifest says, otherwise of the path an install
/// would take now, with the effective `agents.<id>.install`.
///
/// Mutation proof: reading the anchor only from the path in effect (not the
/// manifest) turns the assert on the installed `vendor-script` red; without
/// `agents.<id>.install` in the choice the assert on Claude Code's
/// `vendor-script` turns red.
#[test]
fn every_entry_names_the_anchor_of_its_install() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let anchor = |state: &v1::AgentsStatus, agent: &str| of(state, agent).install_anchor();
    let fresh = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    assert_eq!(anchor(&fresh, "claude"), v1::AgentInstallAnchor::Signature);
    assert_eq!(anchor(&fresh, "codex"), v1::AgentInstallAnchor::Checksums);
    assert_eq!(
        anchor(&fresh, "opencode"),
        v1::AgentInstallAnchor::ReleaseDigest
    );
    for agent in ["pi", "agy"] {
        assert_eq!(
            anchor(&fresh, agent),
            v1::AgentInstallAnchor::VendorScript,
            "{agent}"
        );
    }
    assert_eq!(of(&fresh, "claude").install_path, "verified");

    let mut chosen = Config::default();
    chosen.agents.claude.install = humanitl_config::AgentInstall::VendorScript;
    let vendor = status(&paths, &chosen, &SourceLock::none(), None, &no_keyring());
    assert_eq!(
        anchor(&vendor, "claude"),
        v1::AgentInstallAnchor::VendorScript
    );
    assert_eq!(of(&vendor, "claude").install_path, "vendor-script");

    // An installed version keeps the anchor it was installed with.
    fill(&paths, "codex");
    let manifest = paths.agents_dir().join("codex/program/2.1.0/manifest.json");
    std::fs::write(
        &manifest,
        r#"{"version":"2.1.0","signature":"unsigned","anchor":"vendor-script"}"#,
    )
    .unwrap();
    let installed = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    assert_eq!(
        anchor(&installed, "codex"),
        v1::AgentInstallAnchor::VendorScript
    );
    // A version from before #202 with a verified signature says so.
    fill(&paths, "claude");
    let installed = status(&paths, &chosen, &SourceLock::none(), None, &no_keyring());
    assert_eq!(
        anchor(&installed, "claude"),
        v1::AgentInstallAnchor::Signature
    );
}

/// Review of GitHub #202: a version installed before #202 carries no anchor
/// in its manifest; its anchor is the verified recipe's, the only path there
/// was, never the path `agents.<id>.install` would take now.
///
/// Mutation proof: the anchor of an installed version falling back to the
/// wanted path turns the `vendor-script` assert red.
#[test]
fn a_legacy_install_keeps_its_verified_anchor() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "codex");
    std::fs::write(
        paths.agents_dir().join("codex/program/2.1.0/manifest.json"),
        r#"{"version":"2.1.0","signature":"unsigned"}"#,
    )
    .unwrap();
    let mut chosen = Config::default();
    chosen.agents.codex.install = humanitl_config::AgentInstall::VendorScript;
    let state = status(&paths, &chosen, &SourceLock::none(), None, &no_keyring());
    let entry = of(&state, "codex");
    assert_eq!(entry.install_anchor(), v1::AgentInstallAnchor::Checksums);
    assert_eq!(entry.install_path, "vendor-script");
    // A legacy version of an agent without a verified recipe names none.
    fill(&paths, "pi");
    std::fs::write(
        paths.agents_dir().join("pi/program/2.1.0/manifest.json"),
        r#"{"version":"2.1.0","signature":"unsigned"}"#,
    )
    .unwrap();
    let state = status(
        &paths,
        &Config::default(),
        &SourceLock::none(),
        None,
        &no_keyring(),
    );
    assert_eq!(
        of(&state, "pi").install_anchor(),
        v1::AgentInstallAnchor::Unspecified
    );
}

/// GitHub #191: a stored subscription sign-in of Claude Code stands in the
/// status with the day it runs out, counts as logged in, offers `login`
/// and `logout`, and says whether a session would get it; `logout` removes
/// token and record, and the status no longer names it. The token is in no
/// answer.
///
/// Mutation proof: a `logout` op that only answers with the status leaves
/// `sign_in` in the answer and turns the last asserts red.
#[test]
fn a_subscription_sign_in_stands_in_the_status_until_logout() {
    const TOKEN: &str = "sk-ant-oat01-StandIn_0123456789-abcdefghijKLMNOP";
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let keys = CredentialKeys::new(
        humanitl_config::secret::KeyStore::for_paths(&paths).with_secret_tool(None),
    );
    sign_in::keep(
        &paths,
        keys.store(),
        "claude",
        &humanitl_config::secret::ApiKey::new(TOKEN).unwrap(),
        std::time::SystemTime::now(),
    )
    .unwrap();

    let state = status(&paths, &Config::default(), &SourceLock::none(), None, &keys);
    let entry = of(&state, "claude");
    let signed = entry.sign_in.clone().expect("the sign-in is shown");
    assert_eq!(signed.kind, "subscription");
    assert_eq!(signed.valid_until.len(), "2027-12-13".len());
    assert!(!signed.expiring && !signed.expired);
    assert!(signed.used, "{signed:?}");
    assert!(entry.logged_in);
    assert!(
        !entry
            .diagnostics
            .iter()
            .any(|found| found.code == "AGENT_009"),
        "{:?}",
        entry.diagnostics
    );
    let actions = entry.actions.unwrap();
    assert!(actions.login && actions.logout);
    assert!(
        entry
            .capabilities
            .as_ref()
            .is_some_and(|capabilities| capabilities.token_sign_in)
    );
    assert!(!format!("{state:?}").contains("StandIn"));

    // An own key goes first; the status says so.
    let mut own = Config::default();
    own.agents.claude.api_key_ref = Some("file:agent-claude".to_owned());
    let state = status(&paths, &own, &SourceLock::none(), None, &keys);
    let signed = of(&state, "claude").sign_in.clone().unwrap();
    assert!(!signed.used);
    assert_eq!(signed.used_instead, "agents.claude.api_key_ref");

    let after = answer(
        &paths,
        &SourceLock::none(),
        None,
        &keys,
        Some(v1::agents_request::Op::Logout(v1::agents_request::Agent {
            agent: "claude".to_owned(),
            ..v1::agents_request::Agent::default()
        })),
    )
    .unwrap();
    let entry = of(&after, "claude");
    assert!(entry.sign_in.is_none());
    assert!(!entry.logged_in);
    assert!(!entry.actions.unwrap().logout);
    assert!(
        sign_in::lookup(&paths, keys.store(), "claude")
            .unwrap()
            .is_none()
    );
}

/// The status entry of `agent`, installed in isolation without a login,
/// with `config`.
fn installed_with(agent: &str, config: &Config) -> v1::AgentDepot {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, agent);
    let state = status(&paths, config, &SourceLock::none(), None, &no_keyring());
    of(&state, agent).clone()
}

/// A model server with a stored key, at an address where nothing listens:
/// the status asks the setting, never the network.
fn model_server() -> Config {
    let mut config = Config::default();
    config.llm.endpoint = Some("http://127.0.0.1:9/v1".parse().unwrap());
    config.llm.api_key_ref = Some("secret-service:humanitl/llm".to_owned());
    config
}

fn misses_a_login(entry: &v1::AgentDepot) -> bool {
    entry
        .diagnostics
        .iter()
        .any(|found| found.code == "AGENT_009")
}

/// GitHub #320: every built-in agent on the configured model server misses
/// no login, and misses one without the server. The stored sign-in stays
/// what it is, and signing in stays on offer.
///
/// Mutation proof: without `uses_model_server` in the condition of
/// `AGENT_009` every agent misses its login with the server too.
#[test]
fn an_agent_on_the_configured_model_server_misses_no_login() {
    for agent in humanitl_config::agents::KNOWN_AGENTS {
        let with = installed_with(agent, &model_server());
        assert!(with.uses_model_server, "{agent}");
        assert!(!misses_a_login(&with), "{agent}: {:?}", with.diagnostics);
        assert!(!with.logged_in, "{agent}: nothing is stored");

        let without = installed_with(agent, &Config::default());
        assert!(!without.uses_model_server, "{agent}");
        assert!(misses_a_login(&without), "{agent}");
        assert_eq!(
            with.actions.unwrap().login,
            without.actions.unwrap().login,
            "{agent}: a sign-in is offered as before"
        );
    }
}

/// GitHub #320: an own key takes the model server out of the session, which
/// then needs no sign-in either; `inference = own` sends the agent to its own
/// providers and their login.
///
/// Mutation proof: asking the configuration without the agent's own key
/// applied makes the first assert red; without the answer `Key` in
/// `sign_in_need` the agent with a key misses a login.
#[test]
fn an_own_key_and_own_inference_go_before_the_model_server() {
    let mut keyed = model_server();
    keyed.agents.claude.api_key_ref = Some("secret-service:humanitl/agent-claude".to_owned());
    let entry = installed_with("claude", &keyed);
    assert!(!entry.uses_model_server);
    assert!(entry.uses_stored_key);
    assert!(!entry.logged_in, "no sign-in is stored");
    assert!(!misses_a_login(&entry), "{:?}", entry.diagnostics);
    let other = installed_with("codex", &keyed);
    assert!(other.uses_model_server && !other.uses_stored_key);

    let mut own = model_server();
    own.agents.opencode.inference = humanitl_config::AgentInference::Own;
    let entry = installed_with("opencode", &own);
    assert!(!entry.uses_model_server && !entry.uses_stored_key);
    assert!(misses_a_login(&entry));
}

/// GitHub #320: the vendor's own address in `llm.endpoint` is no model server
/// of one's own. Without a key it needs the login, with one it does not; a
/// reference nobody can read is no key.
///
/// Mutation proof: a rule that only compares targets has the first two the
/// wrong way round.
#[test]
fn the_vendors_address_needs_a_login_only_without_a_key() {
    let mut config = Config::default();
    config.llm.endpoint = Some("https://api.openai.com/v1".parse().unwrap());
    let bare = installed_with("codex", &config);
    assert!(!bare.uses_model_server && !bare.uses_stored_key);
    assert!(misses_a_login(&bare));

    config.llm.api_key_ref = Some("secret-service:humanitl/llm".to_owned());
    let keyed = installed_with("codex", &config);
    assert!(keyed.uses_stored_key && !keyed.uses_model_server);
    assert!(!misses_a_login(&keyed));

    config.llm.api_key_ref = Some("no reference".to_owned());
    assert!(misses_a_login(&installed_with("codex", &config)));
}

/// GitHub #320: the doctor has no warning for a chosen agent on the model
/// server and says what it uses.
#[test]
fn the_doctor_does_not_ask_for_a_login_beside_a_model_server() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    fill(&paths, "claude");
    let mut config = model_server();
    "claude".clone_into(&mut config.agent.adapter);
    config.agents.claude.source = Some(AgentSource::Depot);
    let chosen = chosen_in(&paths, &config);
    let mut report = v1::DoctorReport::default();
    insert_doctor_lines(&mut report, &paths, &config, &SourceLock::none(), &chosen);
    let line = &report.checks[0];
    assert_eq!(line.id, "agent-depot-claude");
    assert_eq!(line.status, v1::CheckStatus::Ok as i32, "{line:?}");
    assert!(line.evidence.ends_with("uses the model server"), "{line:?}");

    config.agents.claude.api_key_ref = Some("secret-service:humanitl/agent-claude".to_owned());
    let mut report = v1::DoctorReport::default();
    insert_doctor_lines(&mut report, &paths, &config, &SourceLock::none(), &chosen);
    let line = &report.checks[0];
    assert_eq!(line.status, v1::CheckStatus::Ok as i32, "{line:?}");
    assert!(
        line.evidence.ends_with("uses a stored access key"),
        "{line:?}"
    );
}
