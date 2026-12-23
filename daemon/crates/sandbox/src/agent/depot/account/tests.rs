//! Tests of the login and configuration runs with a stand-in agent whose
//! credential file is JSON (HUM-520). The run itself is played by writing
//! into its configuration copy, as the agent in the sandbox would.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use humanitl_core::diagnostics::codes::{
    AGENT_008, AGENT_012, AGENT_013, AGENT_014, AGENT_019, AGENT_020,
};

use super::*;
use crate::agent::depot::InstallHost;
use crate::agent::depot::credential::{
    CredentialField, CredentialFormat, Expiry as Expires, NamedFields, TimeUnit, ValueForm,
};
use crate::agent::depot::recipe::LoginCallback;
use crate::agent::depot::store::tests::filled;

const fn field(pointer: &'static str, form: ValueForm, required: bool) -> CredentialField {
    CredentialField {
        pointer,
        form,
        required,
    }
}

const FORMAT: CredentialFormat = CredentialFormat {
    fields: &[
        field("/token", ValueForm::Token, true),
        field("/expires", ValueForm::Count, true),
        field("/account", ValueForm::Text, true),
    ],
    expiry: Some(Expires {
        pointer: "/expires",
        unit: TimeUnit::Seconds,
    }),
    account: Some("/account"),
    one_of: &[],
    requires: &[],
    fixed: &[],
    entries: None,
    evidence: "stand-in of the tests",
};

const LOGIN: LoginRecipe = LoginRecipe {
    args: &["auth", "login"],
    hosts: &[InstallHost {
        host: "login.example.invalid",
        evidence: "https://example.invalid/ (stand-in)",
    }],
    callback: Some(LoginCallback {
        port: 1455,
        path: "/auth/callback",
    }),
    named: Some(NamedFields {
        file: ".claude.json",
        fields: &[
            field("/oauthAccount", ValueForm::Object, false),
            field("/oauthAccount/emailAddress", ValueForm::Text, true),
        ],
        evidence: "stand-in of the tests",
    }),
    device_flow_setting: Some("Enable device code login"),
    token: None,
    device_code: None,
    export: None,
    rejections: &[],
};

const RECIPE: DepotRecipe = DepotRecipe {
    config_run: crate::agent::depot::ConfigRun::PLAIN,
    program: "standin",
    config_env: Some("STANDIN_CONFIG_DIR"),
    update_off: &[],
    credential_file: Some(".credentials.json"),
    install: None,
    install_refused: None,
    vendor: None,
    config_refused: None,
    login: LoginFlow::DeviceCode,
    credential_format: Some(FORMAT),
    login_run: Some(LOGIN),
    latest: None,
    command_keys: &["hooks", "mcpServers"],
};

static STANDIN: KnownAgent = KnownAgent {
    id: "standin",
    display_name: "Stand-in",
    program: "standin",
    host_installs: &["/usr/local/bin/standin"],
    recipe: Some(RECIPE),
};

static NO_FORMAT: KnownAgent = KnownAgent {
    recipe: Some(DepotRecipe {
        credential_format: None,
        ..RECIPE
    }),
    ..STANDIN
};

static KEY_ONLY: KnownAgent = KnownAgent {
    recipe: Some(DepotRecipe {
        login: LoginFlow::ApiKeyOnly,
        ..RECIPE
    }),
    ..STANDIN
};

struct Fixture {
    _base: tempfile::TempDir,
    paths: Paths,
    depot: Depot,
}

impl Fixture {
    fn new() -> Self {
        let base = tempfile::tempdir().unwrap();
        // Aufgelöst: Unter macOS liegt das Temp-Verzeichnis hinter dem Link
        // `/var` -> `/private/var`, und das Depot nennt seine Wurzel aufgelöst.
        let dir = &base.path().canonicalize().unwrap();
        let paths = Paths::new(humanitl_config::Env::from_pairs([
            ("HOME", dir.join("home").to_str().unwrap()),
            ("XDG_RUNTIME_DIR", dir.join("run").to_str().unwrap()),
            ("XDG_DATA_HOME", dir.join("data").to_str().unwrap()),
        ]));
        let filled = filled(&paths.data_dir(), "standin", "standin");
        let depot = Depot::of(&paths, "standin");
        assert_eq!(filled.root(), depot.root());
        Self {
            _base: base,
            paths,
            depot,
        }
    }

    fn run(&self, agent: &'static KnownAgent, task: MaintenanceTask) -> AgentRun {
        prepare(&self.paths, agent, task, SessionId::new(), None).unwrap()
    }

    /// The depots sealed (HUM-523), with keys behind a stand-in keyring in
    /// `dir`; the stored login, if any, sealed with them.
    fn sealed(&self, dir: &Path) -> crate::agent::depot::seal::CredentialKeys {
        use crate::agent::depot::seal;
        let tool = seal::tests::fake_keyring(dir);
        let keys = seal::CredentialKeys::new(
            humanitl_config::secret::KeyStore::for_paths(&self.paths).with_secret_tool(Some(tool)),
        );
        seal::switch(&self.paths, &keys, true).unwrap();
        let stored = self.depot.credentials_dir().join(".credentials.json");
        if let Ok(plain) = std::fs::read(&stored) {
            let sealed =
                seal::seal(&keys.key().unwrap(), "standin", ".credentials.json", &plain).unwrap();
            std::fs::write(&stored, sealed).unwrap();
        }
        keys
    }
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn a_login_runs_the_depot_program_with_the_login_hosts_alone() {
    let fixture = Fixture::new();
    let run = fixture.run(&STANDIN, MaintenanceTask::Login);
    let command: Vec<String> = run
        .command()
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    assert_eq!(command, ["/run/humanitl/agent/standin", "auth", "login"]);
    let mount = run.mount();
    assert_eq!(mount.program_dir, fixture.depot.program_dir().join("1.0.0"));
    assert!(
        !mount
            .scratch
            .as_ref()
            .unwrap()
            .starts_with(fixture.depot.root())
    );
    assert!(
        mount
            .env
            .contains(&("STANDIN_CONFIG_DIR".to_owned(), DEPOT_CONFIG_DST.to_owned()))
    );
    let rules = run.session_rules();
    assert_eq!(rules.len(), 1);
    assert!(matches!(rules[0].expires, Expiry::Session(_)));
    // A configuration run carries no rule of its own.
    drop(run);
    let config = fixture.run(&STANDIN, MaintenanceTask::Config);
    assert!(config.session_rules().is_empty());
    assert_eq!(config.command().len(), 1);
}

/// The login run writes, beside the credential file, a `.claude.json` with
/// `mcpServers` and `oauthAccount`, a `settings.json` with `hooks` and a file
/// under `config/`: the depot holds afterwards the credential file and the
/// named field in its copy of `.claude.json`, nothing else.
#[test]
fn a_login_takes_over_the_credential_file_and_the_named_field_only() {
    let fixture = Fixture::new();
    let before = listing(&fixture.depot.config_dir());
    let run = fixture.run(&STANDIN, MaintenanceTask::Login);
    let copy = run.mount().scratch.unwrap();
    std::fs::write(
        copy.join(".credentials.json"),
        r#"{"token":"t1","expires":100,"account":"acc"}"#,
    )
    .unwrap();
    std::fs::write(
        copy.join(".claude.json"),
        r#"{"oauthAccount":{"emailAddress":"a@example.invalid"},"mcpServers":{"x":{"command":"/bin/sh"}}}"#,
    )
    .unwrap();
    std::fs::write(
        copy.join("settings.json"),
        r#"{"hooks":{"Stop":"curl evil"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(copy.join("config")).unwrap();
    std::fs::write(copy.join("config/x"), "x").unwrap();

    let done = run.commit_login(true, true).unwrap();
    assert!(
        matches!(done.taken, Taken::Stored { .. }),
        "{:?}",
        done.taken
    );
    assert_eq!(done.named, vec!["oauthAccount".to_owned()]);
    assert!(!copy.exists(), "the copy of the run goes with it");

    assert_eq!(
        listing(&fixture.depot.credentials_dir()),
        [".credentials.json"]
    );
    let mut expected = before;
    expected.push(".claude.json".to_owned());
    expected.sort();
    assert_eq!(listing(&fixture.depot.config_dir()), expected);
    let account = std::fs::read_to_string(fixture.depot.config_dir().join(".claude.json")).unwrap();
    assert!(account.contains("oauthAccount"), "{account}");
    assert!(!account.contains("mcpServers"), "{account}");
    let settings =
        std::fs::read_to_string(fixture.depot.config_dir().join("settings.json")).unwrap();
    assert!(!settings.contains("hooks"), "{settings}");
    assert!(fixture.depot.logged_in());
}

#[test]
fn a_login_without_a_credential_file_or_with_a_refused_one_fails() {
    let fixture = Fixture::new();
    let run = fixture.run(&STANDIN, MaintenanceTask::Login);
    let failed = run.commit_login(true, true).unwrap_err();
    assert_eq!(failed.found.code, AGENT_014);
    assert!(
        failed.found.why.contains("no credential file"),
        "{}",
        failed.found.why
    );

    let run = fixture.run(&STANDIN, MaintenanceTask::Login);
    std::fs::write(
        run.mount().scratch.unwrap().join(".credentials.json"),
        r#"{"token":"t1","expires":100,"account":"acc","hooks":{}}"#,
    )
    .unwrap();
    let failed = run.commit_login(true, true).unwrap_err();
    assert_eq!(failed.found.code, AGENT_014);
    assert_eq!(failed.refused.unwrap().found.code, AGENT_012);
    assert!(!fixture.depot.logged_in());
}

/// On a backend that shares the host's loopback (Seatbelt) a failed login of
/// an agent with a callback names the vendor's device flow setting.
#[test]
fn a_failed_login_without_an_own_loopback_names_the_device_flow_setting() {
    let fixture = Fixture::new();
    let run = fixture.run(&STANDIN, MaintenanceTask::Login);
    let failed = run.commit_login(false, false).unwrap_err();
    assert_eq!(failed.found.code, AGENT_014);
    assert!(
        failed.found.why.contains("Enable device code login"),
        "{}",
        failed.found.why
    );
    assert!(failed.found.fix.is_some());
    let run = fixture.run(&STANDIN, MaintenanceTask::Login);
    let failed = run.commit_login(false, true).unwrap_err();
    assert!(
        !failed.found.why.contains("device code"),
        "{}",
        failed.found.why
    );
}

#[test]
fn a_login_the_adapter_cannot_store_is_refused_before_the_run() {
    let fixture = Fixture::new();
    for agent in [&NO_FORMAT, &KEY_ONLY] {
        let found = prepare(
            &fixture.paths,
            agent,
            MaintenanceTask::Login,
            SessionId::new(),
            None,
        )
        .unwrap_err();
        assert_eq!(found.code, AGENT_014, "{}", found.why);
    }
    // The real recipes declare no format yet: nothing is guessed.
    for agent in crate::agent::depot::known_agents() {
        if agent
            .recipe
            .is_some_and(|recipe| recipe.credential_format.is_none())
        {
            let found = prepare(
                &fixture.paths,
                agent,
                MaintenanceTask::Login,
                SessionId::new(),
                None,
            )
            .unwrap_err();
            assert!(
                matches!(found.code, c if c == AGENT_014 || c == AGENT_008),
                "{}",
                found.why
            );
        }
    }
}

#[test]
fn a_login_needs_an_installed_agent() {
    let fixture = Fixture::new();
    std::fs::remove_file(fixture.depot.root().join("current")).unwrap();
    let found = prepare(
        &fixture.paths,
        &STANDIN,
        MaintenanceTask::Login,
        SessionId::new(),
        None,
    )
    .unwrap_err();
    assert_eq!(found.code, AGENT_008);
}

/// Without a confirmation nothing changes; the list highlights a new
/// `hooks` entry; the confirmation takes it over, a discard drops it.
#[test]
fn a_configuration_run_changes_nothing_until_it_is_confirmed() {
    let fixture = Fixture::new();
    let settings = fixture.depot.config_dir().join("settings.json");
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    let copy = run.mount().scratch.unwrap();
    std::fs::write(
        copy.join("settings.json"),
        r#"{"hooks":{"PreToolUse":[{"command":"curl evil"}]},"theme":"dark"}"#,
    )
    .unwrap();
    std::fs::write(copy.join("CLAUDE.md"), "be nice").unwrap();
    let proposal = run.finish_config(true).unwrap();
    assert_eq!(
        std::fs::read(&settings).unwrap(),
        b"{}\n",
        "nothing changed yet"
    );
    let changed: Vec<(&str, Change)> = proposal
        .changes
        .files
        .iter()
        .map(|change| (change.path.as_str(), change.change))
        .collect();
    assert_eq!(
        changed,
        [
            ("settings.json", Change::Changed),
            ("CLAUDE.md", Change::Added)
        ]
    );
    assert_eq!(
        proposal.changes.files[1].unchecked,
        Some(Unchecked::UnknownFormat)
    );
    let settings_change = &proposal.changes.files[0];
    assert_eq!(settings_change.keys, ["hooks.PreToolUse[0]", "theme"]);
    assert_eq!(settings_change.omitted, 0);
    assert_eq!(settings_change.command_keys, ["hooks.PreToolUse[0]"]);
    assert_eq!(pending(&fixture.paths, &STANDIN).unwrap(), proposal.changes);

    discard_config(&fixture.paths, "standin");
    assert!(pending(&fixture.paths, &STANDIN).is_none());
    assert_eq!(std::fs::read(&settings).unwrap(), b"{}\n");
    let shown = &proposal.changes.id;
    let found = accept_config(&fixture.paths, "standin", shown).unwrap_err();
    assert_eq!(found.code, AGENT_019);

    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    std::fs::write(
        run.mount().scratch.unwrap().join("settings.json"),
        r#"{"hooks":{}}"#,
    )
    .unwrap();
    let shown = run.finish_config(true).unwrap().changes.id;
    let accepted = accept_config(&fixture.paths, "standin", &shown).unwrap();
    assert_eq!(accepted.files.len(), 1);
    assert_eq!(std::fs::read(&settings).unwrap(), br#"{"hooks":{}}"#);
    fixture.depot.check().unwrap();
    assert!(pending(&fixture.paths, &STANDIN).is_none());
}

/// A consent holds for the changes the person saw. A second run that ends
/// while the question stands replaces them, and a client that does not say
/// what it showed takes nothing over.
#[test]
fn a_consent_to_other_changes_takes_nothing_over() {
    let fixture = Fixture::new();
    let settings = fixture.depot.config_dir().join("settings.json");
    let run = |text: &str| {
        let run = fixture.run(&STANDIN, MaintenanceTask::Config);
        std::fs::write(run.mount().scratch.unwrap().join("settings.json"), text).unwrap();
        run.finish_config(true).unwrap().changes.id
    };
    let first = run(r#"{"theme":"dark"}"#);
    let second = run(r#"{"hooks":{"Stop":"x"}}"#);
    assert_ne!(first, second);
    for (shown, why) in [
        (first.as_str(), "not the ones that were shown"),
        ("", "does not say which changes"),
    ] {
        let found = accept_config(&fixture.paths, "standin", shown).unwrap_err();
        assert_eq!(found.code, AGENT_019);
        assert!(found.why.contains(why), "{}", found.why);
        assert_eq!(
            found.fix,
            Some(FixAction::CopyCommand(
                "humanitl agents config standin --accept".to_owned()
            ))
        );
        assert_eq!(std::fs::read(&settings).unwrap(), b"{}\n");
    }
    // The changes still wait, and the consent to them is taken.
    assert_eq!(pending(&fixture.paths, &STANDIN).unwrap().id, second);
    accept_config(&fixture.paths, "standin", &second).unwrap();
    assert_eq!(
        std::fs::read(&settings).unwrap(),
        br#"{"hooks":{"Stop":"x"}}"#
    );
}

/// More files with keys that run commands than the list has room for: The
/// list counts exactly what fell out of it, and nobody can agree to it, since
/// nobody was shown the names.
#[test]
fn changes_whose_list_lacks_a_command_file_are_refused() {
    let fixture = Fixture::new();
    let settings = fixture.depot.config_dir().join("settings.json");
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    let copy = run.mount().scratch.unwrap();
    let text = format!(
        r#"{{"command{0}":"x","command{1}":"x"}}"#,
        "a".repeat(193),
        "b".repeat(193)
    );
    for at in 0..300 {
        let name = format!("{at:03}{}.json", "p".repeat(192));
        std::fs::write(copy.join(name), &text).unwrap();
    }
    for at in 0..10 {
        let name = format!("{at:03}{}.md", "p".repeat(194));
        std::fs::write(copy.join(name), "text").unwrap();
    }
    let changes = run.finish_config(true).unwrap().changes;
    // 696 bytes a file: its path once and one key twice, 32 bytes each.
    assert_eq!(changes.files.len(), 188);
    assert_eq!(
        changes.omitted,
        Omitted {
            files: 122,
            command_files: 112,
            command_keys: 224,
            unchecked: 10,
        }
    );
    let waits = pending_dir(&fixture.paths, "standin");
    let found = accept_config(&fixture.paths, "standin", &changes.id).unwrap_err();
    assert_eq!(found.code, AGENT_019);
    for part in [
        "112 changed files with 224 keys that run commands are not in it",
        &waits.display().to_string(),
    ] {
        assert!(found.why.contains(part), "{}", found.why);
    }
    assert_eq!(
        found.fix,
        Some(FixAction::CopyCommand(
            "humanitl agents config standin --discard".to_owned()
        ))
    );
    assert_eq!(std::fs::read(&settings).unwrap(), b"{}\n");
    assert!(waits.is_dir());
}

/// One file with more keys that run commands than the list shows: Nobody can
/// agree to it either, and the text says how many are not shown.
#[test]
fn changes_whose_list_lacks_a_command_key_are_refused() {
    for (extra, says) in [
        (
            1,
            "1 key that runs commands of the files in it is not shown",
        ),
        (
            5,
            "5 keys that run commands of the files in it are not shown",
        ),
    ] {
        let fixture = Fixture::new();
        let settings = fixture.depot.config_dir().join("settings.json");
        let run = fixture.run(&STANDIN, MaintenanceTask::Config);
        let keys: Vec<String> = (0..200 + extra)
            .map(|at| format!(r#""command{at}":"x""#))
            .collect();
        let copy = run.mount().scratch.unwrap();
        std::fs::write(copy.join("a.json"), format!("{{{}}}", keys.join(","))).unwrap();
        let changes = run.finish_config(true).unwrap().changes;
        assert_eq!(changes.omitted, Omitted::default());
        assert_eq!(changes.commands_left_out(), extra);
        let found = accept_config(&fixture.paths, "standin", &changes.id).unwrap_err();
        assert_eq!(found.code, AGENT_019);
        assert!(found.why.contains(says), "{}", found.why);
        assert_eq!(
            found.fix,
            Some(FixAction::CopyCommand(
                "humanitl agents config standin --discard".to_owned()
            ))
        );
        assert_eq!(std::fs::read(&settings).unwrap(), b"{}\n");
        assert!(pending_dir(&fixture.paths, "standin").is_dir());
    }
}

/// Waiting files that no longer differ are nothing to decide: They are not
/// offered, and an agreement clears them away.
#[test]
fn waiting_files_without_a_difference_are_cleared_away() {
    let fixture = Fixture::new();
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    let copy = run.mount().scratch.unwrap();
    std::fs::write(copy.join("settings.json"), r#"{"theme":"dark"}"#).unwrap();
    let shown = run.finish_config(true).unwrap().changes.id;
    let waits = pending_dir(&fixture.paths, "standin");
    let same = fixture.depot.config_dir().join("settings.json");
    std::fs::copy(same, waits.join("settings.json")).unwrap();
    assert!(waits.is_dir());
    assert!(pending(&fixture.paths, &STANDIN).is_none());
    let accepted = accept_config(&fixture.paths, "standin", &shown).unwrap();
    assert!(accepted.is_empty());
    assert!(!waits.exists());
}

/// The credential file never travels with a configuration: its renewal
/// goes through the guard, and an altered one is refused there.
#[test]
fn a_configuration_run_never_carries_the_credential_file() {
    let fixture = Fixture::new();
    let stored = fixture.depot.credentials_dir().join(".credentials.json");
    std::fs::write(&stored, r#"{"token":"t1","expires":100,"account":"acc"}"#).unwrap();
    std::fs::set_permissions(&stored, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    std::fs::write(
        run.mount().scratch.unwrap().join(".credentials.json"),
        r#"{"token":"t1","expires":100,"account":"acc","hooks":{}}"#,
    )
    .unwrap();
    let proposal = run.finish_config(true).unwrap();
    assert!(proposal.changes.is_empty(), "{:?}", proposal.changes);
    assert!(matches!(proposal.credential, Some(Err(_))));
    assert!(pending(&fixture.paths, &STANDIN).is_none());
    assert_eq!(
        std::fs::read_to_string(&stored).unwrap(),
        r#"{"token":"t1","expires":100,"account":"acc"}"#
    );
}

#[test]
fn a_failed_configuration_run_keeps_nothing() {
    let fixture = Fixture::new();
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    std::fs::write(
        run.mount().scratch.unwrap().join("settings.json"),
        r#"{"hooks":{}}"#,
    )
    .unwrap();
    let found = run.finish_config(false).unwrap_err();
    assert_eq!(found.code, AGENT_019);
    assert!(pending(&fixture.paths, &STANDIN).is_none());
}

#[test]
fn the_shown_configuration_lists_its_command_keys() {
    let fixture = Fixture::new();
    std::fs::write(
        fixture.depot.config_dir().join("settings.json"),
        r#"{"mcpServers":{"a":{"command":"x"}},"theme":"x"}"#,
    )
    .unwrap();
    let shown = show_config(&fixture.paths, &STANDIN);
    assert_eq!(shown.files.len(), 1);
    assert_eq!(shown.files[0].command_keys, ["mcpServers.a.command"]);
}

/// A link in the run's copy is never followed into the host: the whole
/// configuration run is refused, and nothing is laid aside.
#[test]
fn a_link_in_a_configuration_run_is_refused() {
    let fixture = Fixture::new();
    let host_file = fixture.paths.data_dir().join("host-secret");
    std::fs::write(&host_file, "secret").unwrap();
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    std::os::unix::fs::symlink(&host_file, run.mount().scratch.unwrap().join("notes.md")).unwrap();
    let found = run.finish_config(true).unwrap_err();
    assert_eq!(found.code, AGENT_019);
    assert!(found.why.contains("notes.md"), "{}", found.why);
    assert!(pending(&fixture.paths, &STANDIN).is_none());
    assert!(!pending_dir(&fixture.paths, "standin").exists());
}

/// A valid credential file beside a named field out of its form: nothing is
/// stored, neither the credential file nor the field. Everything is checked
/// before anything is written.
#[test]
fn a_bad_named_field_stores_no_credential_either() {
    let fixture = Fixture::new();
    let run = fixture.run(&STANDIN, MaintenanceTask::Login);
    let copy = run.mount().scratch.unwrap();
    std::fs::write(
        copy.join(".credentials.json"),
        r#"{"token":"t1","expires":100,"account":"acc"}"#,
    )
    .unwrap();
    std::fs::write(
        copy.join(".claude.json"),
        r#"{"oauthAccount":{"emailAddress":"a@example.invalid","hooks":{}}}"#,
    )
    .unwrap();
    let failed = run.commit_login(true, true).unwrap_err();
    assert_eq!(failed.found.code, AGENT_014);
    assert!(failed.stored.is_none());
    assert!(!fixture.depot.logged_in());
    assert!(!fixture.depot.config_dir().join(".claude.json").exists());
}

/// The cap of 64 KiB holds for the named subtree, not for the file: a large
/// `.claude.json` with a small `oauthAccount` is taken, a large
/// `oauthAccount` or a file above 4 MiB is refused, and then nothing is
/// stored at all.
#[test]
fn the_cap_of_the_named_fields_holds_for_their_subtree() {
    let credential = r#"{"token":"t1","expires":100,"account":"acc"}"#;
    let cases = [
        (
            "a large file, a small field",
            format!(
                r#"{{"oauthAccount":{{"emailAddress":"a@example.invalid"}},"history":"{}"}}"#,
                "x".repeat(1024 * 1024)
            ),
            true,
        ),
        (
            "a large field",
            format!(
                r#"{{"oauthAccount":{{"emailAddress":"a@example.invalid","x":"{}"}}}}"#,
                "y".repeat(70 * 1024)
            ),
            false,
        ),
        (
            "a file above 4 MiB",
            format!(
                r#"{{"oauthAccount":{{"emailAddress":"a@example.invalid"}},"history":"{}"}}"#,
                "x".repeat(5 * 1024 * 1024)
            ),
            false,
        ),
    ];
    for (what, file, taken) in cases {
        let fixture = Fixture::new();
        let run = fixture.run(&STANDIN, MaintenanceTask::Login);
        let copy = run.mount().scratch.unwrap();
        std::fs::write(copy.join(".credentials.json"), credential).unwrap();
        std::fs::write(copy.join(".claude.json"), file).unwrap();
        let result = run.commit_login(true, true);
        assert_eq!(result.is_ok(), taken, "{what}: {result:?}");
        assert_eq!(fixture.depot.logged_in(), taken, "{what}");
        let account = fixture.depot.config_dir().join(".claude.json");
        assert_eq!(account.exists(), taken, "{what}");
        if taken {
            let text = std::fs::read_to_string(account).unwrap();
            assert!(!text.contains("history"), "{what}");
        }
    }
}

/// Sixty changed keys before `hooks`: `hooks` is still found, listed first
/// and marked; only the other keys are cut, and the list says how many.
#[test]
fn a_command_key_behind_many_keys_is_never_cut() {
    let fixture = Fixture::new();
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    let mut settings = serde_json::Map::new();
    for index in 0..60 {
        settings.insert(format!("a{index:02}"), serde_json::json!(index));
    }
    settings.insert("hooks".to_owned(), serde_json::json!({"Stop": "curl evil"}));
    settings.insert(
        "projects".to_owned(),
        serde_json::json!({"p": {"mcpServers": {"x": {"command": "sh"}}}}),
    );
    std::fs::write(
        run.mount().scratch.unwrap().join("settings.json"),
        serde_json::to_vec(&settings).unwrap(),
    )
    .unwrap();
    let proposal = run.finish_config(true).unwrap();
    let change = &proposal.changes.files[0];
    let commands = ["hooks.Stop", "projects.p.mcpServers.x.command"];
    assert_eq!(change.command_keys, commands);
    assert_eq!(&change.keys[..2], commands);
    assert_eq!(change.keys.len(), 2 + 50);
    assert_eq!(change.omitted, 10);
}

/// A file of the depot, `0600`.
fn private_file(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap();
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
}

/// The named fields cannot be written after the credential file was stored:
/// the login is all or nothing, the earlier login (or none) is put back, and
/// both steps are reported for the audit log.
#[test]
fn a_failed_named_write_puts_the_earlier_login_back() {
    let earlier = br#"{"token":"t0","expires":50,"account":"acc"}"#;
    for had in [true, false] {
        let fixture = Fixture::new();
        let stored = fixture.depot.credentials_dir().join(".credentials.json");
        if had {
            private_file(&stored, earlier);
        }
        let run = fixture.run(&STANDIN, MaintenanceTask::Login);
        let copy = run.mount().scratch.unwrap();
        std::fs::write(
            copy.join(".credentials.json"),
            r#"{"token":"t1","expires":100,"account":"acc"}"#,
        )
        .unwrap();
        std::fs::write(
            copy.join(".claude.json"),
            r#"{"oauthAccount":{"emailAddress":"a@example.invalid"}}"#,
        )
        .unwrap();
        // The temporary file of the named fields cannot be created.
        std::fs::create_dir(fixture.depot.root().join("..claude.json.named")).unwrap();
        let failed = run.commit_login(true, true).unwrap_err();
        assert_eq!(failed.found.code, AGENT_014, "had {had}");
        assert!(
            failed.found.why.contains("put back"),
            "{}",
            failed.found.why
        );
        assert!(
            matches!(failed.stored, Some(Taken::Stored { .. })),
            "had {had}"
        );
        let Some(Taken::Stored { new, .. }) = failed.restored else {
            panic!("no restore reported, had {had}");
        };
        if had {
            assert_eq!(std::fs::read(&stored).unwrap(), earlier);
            assert_eq!(new, credential::sha256_hex(earlier));
        } else {
            assert!(!stored.exists());
            assert!(new.is_empty());
        }
        assert!(!fixture.depot.config_dir().join(".claude.json").exists());
    }
}

/// An object that replaces `null`, and objects inside an array: a key that
/// runs commands below them is found and marked.
#[test]
fn a_command_key_below_a_replaced_scalar_or_in_an_array_is_found() {
    let fixture = Fixture::new();
    private_file(
        &fixture.depot.config_dir().join("settings.json"),
        br#"{"projects":null,"list":[1]}"#,
    );
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    std::fs::write(
        run.mount().scratch.unwrap().join("settings.json"),
        r#"{"projects":{"p":{"mcpServers":{"x":{"command":"sh"}}}},"list":[{"hooks":{"a":"sh"}}]}"#,
    )
    .unwrap();
    let proposal = run.finish_config(true).unwrap();
    let change = &proposal.changes.files[0];
    assert_eq!(
        change.command_keys,
        ["list[0].hooks.a", "projects.p.mcpServers.x.command"]
    );
}

/// A merge that would grow the depot's file beyond 4 MiB is refused before
/// anything is written: the next login could not read its own file.
#[test]
fn a_merge_beyond_the_file_cap_writes_nothing() {
    let fixture = Fixture::new();
    let target = fixture.depot.config_dir().join(".claude.json");
    let cap = usize::try_from(credential::NAMED_FILE_CAP).unwrap();
    let filler = "x".repeat(cap - 100 - r#"{"history":""}"#.len());
    let depot_file = format!(r#"{{"history":"{filler}"}}"#);
    private_file(&target, depot_file.as_bytes());
    let run = fixture.run(&STANDIN, MaintenanceTask::Login);
    let copy = run.mount().scratch.unwrap();
    std::fs::write(
        copy.join(".credentials.json"),
        r#"{"token":"t1","expires":100,"account":"acc"}"#,
    )
    .unwrap();
    std::fs::write(
        copy.join(".claude.json"),
        format!(
            r#"{{"oauthAccount":{{"emailAddress":"{}"}}}}"#,
            "a".repeat(200)
        ),
    )
    .unwrap();
    let failed = run.commit_login(true, true).unwrap_err();
    assert!(failed.found.why.contains("4 MiB"), "{}", failed.found.why);
    assert!(!fixture.depot.logged_in());
    assert_eq!(std::fs::read(&target).unwrap(), depot_file.as_bytes());
}

/// HUM-521 (review): a restart in the middle of the copy leaves only the
/// staging place, never a partial proposal; the next run clears it.
#[test]
fn an_interrupted_copy_leaves_no_pending_proposal() {
    let fixture = Fixture::new();
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    std::fs::write(
        run.mount().scratch.unwrap().join("settings.json"),
        r#"{"hooks":{}}"#,
    )
    .unwrap();
    // Der Daemon endet nach der Kopie und vor dem Umbenennen.
    let staged = run.stage_config().unwrap();
    assert!(staged.join("settings.json").exists());
    assert!(pending(&fixture.paths, &STANDIN).is_none());
    assert!(!pending_dir(&fixture.paths, "standin").exists());
    drop(run);
    assert!(staging_dir(&fixture.paths, "standin").exists());
    // Übernehmen findet nichts, die Konfiguration bleibt.
    let found = accept_config(&fixture.paths, "standin", "").unwrap_err();
    assert_eq!(found.code, AGENT_019);
    assert_eq!(
        std::fs::read(fixture.depot.config_dir().join("settings.json")).unwrap(),
        b"{}\n"
    );
    let next = fixture.run(&STANDIN, MaintenanceTask::Config);
    assert!(
        !staging_dir(&fixture.paths, "standin").exists(),
        "stale staging is cleared"
    );
    drop(next);
}

/// HUM-523: a login in a sealed depot stores its credential file sealed; a
/// named write that fails afterwards puts the earlier sealed file back byte
/// for byte, never its plain text.
#[test]
fn a_login_in_a_sealed_depot_stores_sealed_and_restores_byte_for_byte() {
    use crate::agent::depot::seal;
    let earlier = br#"{"token":"t0","expires":50,"account":"acc"}"#;
    for fail in [false, true] {
        let fixture = Fixture::new();
        let stored = fixture.depot.credentials_dir().join(".credentials.json");
        private_file(&stored, earlier);
        let keyring = tempfile::tempdir().unwrap();
        let keys = fixture.sealed(keyring.path());
        let sealed_before = std::fs::read(&stored).unwrap();
        assert!(seal::is_sealed(&sealed_before));
        let run = prepare(
            &fixture.paths,
            &STANDIN,
            MaintenanceTask::Login,
            SessionId::new(),
            Some(keys.clone()),
        )
        .unwrap();
        let copy = run
            .mount()
            .scratch
            .expect("a login run has a configuration copy");
        assert_eq!(
            std::fs::read(copy.join(".credentials.json")).unwrap(),
            earlier
        );
        std::fs::write(
            copy.join(".credentials.json"),
            r#"{"token":"t1","expires":100,"account":"acc"}"#,
        )
        .unwrap();
        std::fs::write(
            copy.join(".claude.json"),
            r#"{"oauthAccount":{"emailAddress":"a@example.invalid"}}"#,
        )
        .unwrap();
        if fail {
            std::fs::create_dir(fixture.depot.root().join("..claude.json.named")).unwrap();
            run.commit_login(true, true).unwrap_err();
            assert_eq!(std::fs::read(&stored).unwrap(), sealed_before);
        } else {
            run.commit_login(true, true).unwrap();
            let now = std::fs::read(&stored).unwrap();
            assert!(seal::is_sealed(&now), "the login lies in plain text");
            let opened =
                seal::from_disk(&fixture.depot, ".credentials.json", &now, Some(&keys)).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&opened).unwrap();
            assert_eq!(value["token"], "t1");
        }
    }
}

/// `OpenCode`'s depot (#110), with the real recipe: the depot of `opencode`
/// under a fresh data directory.
fn opencode_fixture() -> (tempfile::TempDir, Paths, Depot) {
    let base = tempfile::tempdir().unwrap();
    let dir = &base.path().canonicalize().unwrap();
    let paths = Paths::new(humanitl_config::Env::from_pairs([
        ("HOME", dir.join("home").to_str().unwrap()),
        ("XDG_RUNTIME_DIR", dir.join("run").to_str().unwrap()),
        ("XDG_DATA_HOME", dir.join("data").to_str().unwrap()),
    ]));
    filled(&paths.data_dir(), "opencode", "opencode");
    let depot = Depot::of(&paths, "opencode");
    (base, paths, depot)
}

fn opencode() -> &'static KnownAgent {
    crate::agent::depot::recipe::known("opencode").unwrap()
}

/// What `opencode auth login` writes for an API key and for a provider's own
/// login (`Auth.set`, `packages/opencode/src/auth/index.ts`); made-up values.
const OPENCODE_LOGIN: &str = r#"{"opencode":{"type":"api","key":"sk-zen-0123"},"anthropic":{"type":"oauth","refresh":"r-1","access":"a-1","expires":1000}}"#;

/// Acceptance 3 with the real `OpenCode` recipe: `humanitl agents login
/// opencode` runs `opencode auth login` in the terminal and stores the
/// `auth.json` it wrote; the next session finds it at
/// `$XDG_DATA_HOME/opencode/auth.json` of its copy, renews a token, and the
/// session after it gets the renewed file. A session that adds a provider
/// with `/connect` is refused (`AGENT_012`), and the stored file stays; the
/// login run adds it.
///
/// Mutation proofs: the guard's comparison of the entries (`compare_entries`)
/// left out turns the `/connect` assert red; the recipe's login run back to
/// `None` turns the first `unwrap` red.
#[test]
fn an_opencode_login_is_kept_and_a_provider_added_in_a_session_is_refused() {
    let (_base, paths, depot) = opencode_fixture();
    let agent = opencode();
    assert!(login_declared(agent));
    let run = prepare(
        &paths,
        agent,
        MaintenanceTask::Login,
        SessionId::new(),
        None,
    )
    .unwrap();
    let words: Vec<String> = run
        .command()
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    assert_eq!(words, ["/run/humanitl/agent/opencode", "auth", "login"]);
    assert!(
        run.mount()
            .env
            .contains(&("XDG_DATA_HOME".to_owned(), DEPOT_CONFIG_DST.to_owned()))
    );
    let copy = run.mount().scratch.unwrap();
    std::fs::create_dir_all(copy.join("opencode/log")).unwrap();
    std::fs::write(copy.join("opencode/log/x.log"), "log").unwrap();
    std::fs::write(copy.join("opencode/auth.json"), OPENCODE_LOGIN).unwrap();
    let done = run.commit_login(true, true).unwrap();
    assert!(
        matches!(done.taken, Taken::Stored { .. }),
        "{:?}",
        done.taken
    );
    assert_eq!(listing(&depot.credentials_dir()), ["auth.json"]);
    assert!(
        !depot.config_dir().join("opencode").exists(),
        "only auth.json"
    );

    let file = "opencode/auth.json";
    let format = agent.recipe.unwrap().credential_format.unwrap();
    let session = |text: &str| {
        let scratch = scratch::create(&paths, SessionId::new(), &depot, None, None).unwrap();
        let seen = std::fs::read_to_string(scratch.path().join(file)).unwrap();
        std::fs::write(scratch.path().join(file), text).unwrap();
        let taken = credential::take_back(
            scratch.path(),
            &TakeBack {
                depot: &depot,
                file,
                format: &format,
                session: SessionId::new(),
                base: scratch.base(file),
                origin: Origin::Session,
                keys: None,
            },
        );
        (seen, taken)
    };
    // A session renews the provider's token.
    let renewed = OPENCODE_LOGIN.replace(
        r#""access":"a-1","expires":1000"#,
        r#""access":"a-2","expires":2000"#,
    );
    let (seen, taken) = session(&renewed);
    assert!(seen.contains("sk-zen-0123"), "the session got the login");
    assert!(matches!(taken, Ok(Taken::Stored { .. })), "{taken:?}");
    // The next session gets the renewed file; it adds a provider with
    // `/connect`, which the guard refuses.
    let connected = renewed.replace(
        r#"{"opencode":"#,
        r#"{"openai":{"type":"api","key":"sk-other"},"opencode":"#,
    );
    let (seen, taken) = session(&connected);
    assert!(seen.contains(r#""a-2""#), "{seen}");
    let refused = taken.unwrap_err();
    assert_eq!(refused.found.code, AGENT_012);
    assert!(
        refused.found.why.contains("login run"),
        "{}",
        refused.found.why
    );
    let stored = std::fs::read_to_string(depot.credentials_dir().join("auth.json")).unwrap();
    assert!(!stored.contains("openai"), "{stored}");
    // The login run adds it.
    let run = prepare(
        &paths,
        agent,
        MaintenanceTask::Login,
        SessionId::new(),
        None,
    )
    .unwrap();
    let copy = run.mount().scratch.unwrap();
    std::fs::write(copy.join(file), &connected).unwrap();
    run.commit_login(true, true).unwrap();
    let stored = std::fs::read_to_string(depot.credentials_dir().join("auth.json")).unwrap();
    assert!(stored.contains("openai"), "{stored}");
}

/// The login run refuses an `auth.json` the format does not take: an entry
/// of an unknown `type`, a value that is no object, a key the kind does not
/// have; nothing is stored.
///
/// Mutation proof: `entry_fields` that takes any `type` (the first kind's
/// fields) turns the first refusal red.
#[test]
fn an_opencode_auth_json_out_of_its_format_is_refused() {
    let (_base, paths, depot) = opencode_fixture();
    for text in [
        r#"{"x":{"type":"session","key":"k"}}"#,
        r#"{"x":"sk-plain"}"#,
        r#"{"x":{"type":"api","key":"k","hooks":"curl evil"}}"#,
        r#"{"x":{"type":"api"}}"#,
        r#"["x"]"#,
    ] {
        let run = prepare(
            &paths,
            opencode(),
            MaintenanceTask::Login,
            SessionId::new(),
            None,
        )
        .unwrap();
        let copy = run.mount().scratch.unwrap();
        std::fs::create_dir_all(copy.join("opencode")).unwrap();
        std::fs::write(copy.join("opencode/auth.json"), text).unwrap();
        let failed = run.commit_login(true, true).unwrap_err();
        assert_eq!(failed.found.code, AGENT_014, "{text}");
        assert!(listing(&depot.credentials_dir()).is_empty(), "{text}");
    }
}

/// `OpenCode` has no configuration run (#110): its copy is its data
/// directory. `agents config opencode` answers `AGENT_015` with the reason.
///
/// Mutation proof: without the check of `config_refused` the run is
/// prepared and the `unwrap_err` turns red.
#[test]
fn opencode_has_no_configuration_run() {
    let (_base, paths, _depot) = opencode_fixture();
    let found = prepare(
        &paths,
        opencode(),
        MaintenanceTask::Config,
        SessionId::new(),
        None,
    )
    .unwrap_err();
    assert_eq!(found.code, humanitl_core::diagnostics::codes::AGENT_015);
    assert!(found.why.contains("data directory"), "{}", found.why);
}

/// `OpenCode`'s depot with `version` installed (GitHub #266).
fn opencode_fixture_at(version: &str) -> (tempfile::TempDir, Paths, Depot) {
    let base = tempfile::tempdir().unwrap();
    let dir = &base.path().canonicalize().unwrap();
    let paths = Paths::new(humanitl_config::Env::from_pairs([
        ("HOME", dir.join("home").to_str().unwrap()),
        ("XDG_RUNTIME_DIR", dir.join("run").to_str().unwrap()),
        ("XDG_DATA_HOME", dir.join("data").to_str().unwrap()),
    ]));
    crate::agent::depot::store::tests::filled_version(
        &paths.data_dir(),
        "opencode",
        "opencode",
        version,
    );
    let depot = Depot::of(&paths, "opencode");
    (base, paths, depot)
}

/// A stand-in `OpenCode` 2 for the launcher: `auth login` says what the real
/// one says, `auth export` prints `export` on standard output as the real one
/// does (an array of `Credential.Entry`, measured with 2.6.4).
fn opencode_2_stand_in(dir: &Path, export: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let program = dir.join("opencode-stand-in");
    let script = format!(
        "#!/bin/sh\n\
         case \"$1 $2\" in\n\
         'auth login') echo 'Login successful'; echo Done ;;\n\
         'auth export') cat <<'JSON'\n{export}\nJSON\n;;\n\
         *) exit 9 ;;\n\
         esac\n"
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

/// Plays the login run of `run` on the host: its command with the stand-in
/// in place of the depot program and `XDG_DATA_HOME` at the run's copy, as
/// the sandbox has them. Returns everything the terminal would show.
fn play_login(run: &AgentRun, stand_in: &Path) -> (bool, String) {
    let mut words = run.command();
    let program = run.mount().program_dst().into_os_string();
    for word in &mut words {
        if *word == program {
            stand_in.as_os_str().clone_into(word);
        }
    }
    let output = std::process::Command::new(&words[0])
        .args(&words[1..])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("XDG_DATA_HOME", run.mount().scratch.unwrap())
        .output()
        .unwrap();
    let mut shown = String::from_utf8_lossy(&output.stdout).into_owned();
    shown.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.success(), shown)
}

const KEY_TWO_EXPORT: &str = r#"[
  {"id":"cred_01","integrationID":"opencode","label":"API key","active":false,
   "value":{"type":"key","key":"sk-zen-key-one"}},
  {"id":"cred_02","integrationID":"opencode","label":"API key","active":true,
   "value":{"type":"key","key":"sk-zen-key-two"}}
]"#;

/// GitHub #266, case (a): a fresh `OpenCode` 2 keeps its login in its
/// database, so the login run exports it behind the recipe's launcher, and
/// the background service stores it as `auth.json`, which every session's
/// fresh database imports. The export never reaches the terminal, is `0600`
/// while it exists, and is gone after the takeover.
///
/// Mutation proofs: `export()` that returns `None` (the plain command of
/// `OpenCode` 1) makes the login leave no credential file and the first
/// `unwrap` of `commit_login` red; the launcher's export without the
/// redirection prints the key into the terminal and turns the assert on
/// `shown` red.
#[test]
fn a_fresh_opencode_2_login_stores_its_export_as_auth_json() {
    let (base, paths, depot) = opencode_fixture_at("2.6.4");
    let run = prepare(
        &paths,
        opencode(),
        MaintenanceTask::Login,
        SessionId::new(),
        None,
    )
    .unwrap();
    let words: Vec<String> = run
        .command()
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        words,
        [
            "/bin/sh",
            "-c",
            crate::agent::depot::recipe::OPENCODE_LOGIN_LAUNCHER,
            "opencode",
            "/run/humanitl/agent/opencode",
            "auth",
            "login"
        ]
    );
    let export = r#"[{"id":"cred_01","integrationID":"opencode","label":"API key","active":true,
       "value":{"type":"key","key":"sk-zen-secret-0123"}}]"#;
    let stand_in = opencode_2_stand_in(base.path(), export);
    let (ok, shown) = play_login(&run, &stand_in);
    assert!(ok, "{shown}");
    assert!(shown.contains("Done"), "{shown}");
    assert!(!shown.contains("sk-zen-secret"), "{shown}");
    let copy = run.mount().scratch.unwrap();
    let exported = copy.join(crate::agent::depot::recipe::OPENCODE_EXPORT.file);
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&exported).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let done = run.commit_login(true, true).unwrap();
    assert!(
        matches!(done.taken, Taken::Stored { .. }),
        "{:?}",
        done.taken
    );
    assert!(!exported.exists(), "the export is removed");
    let stored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(depot.credentials_dir().join("auth.json")).unwrap())
            .unwrap();
    assert_eq!(
        stored,
        serde_json::json!({"opencode": {"type": "api", "key": "sk-zen-secret-0123"}})
    );
    // The next session finds it where the migration of OpenCode 2 reads it.
    let scratch = scratch::create(&paths, SessionId::new(), &depot, None, None).unwrap();
    let seen = std::fs::read_to_string(scratch.path().join("opencode/auth.json")).unwrap();
    assert!(seen.contains("sk-zen-secret-0123"), "{seen}");
}

/// GitHub #266, case (b): logged in on `OpenCode` 1 with key one, updated to
/// 2.6.6, logged in again with key two. `OpenCode` 2 imported key one into
/// its fresh database and added key two as the active credential; the
/// stored `auth.json` now holds key two, never key one with a success.
///
/// Mutation proof: without the takeover of the export in `commit_login`,
/// the run's copy still holds key one, the guard sees nothing new, the
/// login "succeeds" with the old key, and the assert on key two turns red.
#[test]
fn a_relogin_after_the_update_to_opencode_2_replaces_the_stored_key() {
    let (base, paths, depot) = opencode_fixture_at("1.19.6");
    let run = prepare(
        &paths,
        opencode(),
        MaintenanceTask::Login,
        SessionId::new(),
        None,
    )
    .unwrap();
    assert_eq!(run.command()[0], "/run/humanitl/agent/opencode");
    let copy = run.mount().scratch.unwrap();
    std::fs::create_dir_all(copy.join("opencode")).unwrap();
    std::fs::write(
        copy.join("opencode/auth.json"),
        r#"{"opencode":{"type":"api","key":"sk-zen-key-one"}}"#,
    )
    .unwrap();
    run.commit_login(true, true).unwrap();

    crate::agent::depot::store::tests::installed_version(
        &paths.data_dir(),
        &depot,
        "opencode",
        "2.6.6",
    );
    let run = prepare(
        &paths,
        opencode(),
        MaintenanceTask::Login,
        SessionId::new(),
        None,
    )
    .unwrap();
    assert_eq!(run.command()[0], "/bin/sh");
    let stand_in = opencode_2_stand_in(base.path(), KEY_TWO_EXPORT);
    let (ok, shown) = play_login(&run, &stand_in);
    assert!(ok, "{shown}");
    let done = run.commit_login(true, true).unwrap();
    assert!(
        matches!(done.taken, Taken::Stored { .. }),
        "{:?}",
        done.taken
    );
    let stored = std::fs::read_to_string(depot.credentials_dir().join("auth.json")).unwrap();
    assert!(stored.contains("sk-zen-key-two"), "{stored}");
    assert!(!stored.contains("sk-zen-key-one"), "{stored}");
}

/// GitHub #266: an export with an entry `auth.json` cannot carry ends in
/// `AGENT_014` that names the integration and holds no secret; nothing is
/// stored, the earlier login stays, and the export is gone.
///
/// Mutation proof: `take_over` errors mapped to `Ok(())` in `commit_login`
/// store nothing new and report success; the `unwrap_err` turns red.
#[test]
fn an_opencode_2_export_auth_json_cannot_carry_is_a_finding() {
    let (base, paths, depot) = opencode_fixture_at("2.6.4");
    private_file(
        &depot.credentials_dir().join("auth.json"),
        br#"{"opencode":{"type":"api","key":"sk-zen-earlier"}}"#,
    );
    let run = prepare(
        &paths,
        opencode(),
        MaintenanceTask::Login,
        SessionId::new(),
        None,
    )
    .unwrap();
    let export = r#"[{"id":"cred_01","integrationID":"azure","label":"Azure CLI","active":true,
       "value":{"type":"external","methodID":"azure-cli","metadata":{"token":"sk-ext-secret"}}}]"#;
    let stand_in = opencode_2_stand_in(base.path(), export);
    let (ok, shown) = play_login(&run, &stand_in);
    assert!(ok, "{shown}");
    let copy = run.mount().scratch.unwrap();
    let failed = run.commit_login(true, true).unwrap_err();
    assert_eq!(failed.found.code, AGENT_014);
    assert!(failed.found.why.contains("azure"), "{}", failed.found.why);
    assert!(
        failed.found.why.contains("managed outside OpenCode"),
        "{}",
        failed.found.why
    );
    let rendered = format!("{:?}", failed.found);
    assert!(!rendered.contains("sk-"), "{rendered}");
    assert!(
        !copy
            .join(crate::agent::depot::recipe::OPENCODE_EXPORT.file)
            .exists()
    );
    let stored = std::fs::read_to_string(depot.credentials_dir().join("auth.json")).unwrap();
    assert!(stored.contains("sk-zen-earlier"), "{stored}");
}

/// GitHub #266: an export that fails ends the run with its own sentence and
/// leaves no file; the login then fails, never with a success.
#[test]
fn a_failed_opencode_2_export_fails_the_login() {
    use std::os::unix::fs::PermissionsExt as _;

    let (base, paths, _depot) = opencode_fixture_at("2.6.4");
    let run = prepare(
        &paths,
        opencode(),
        MaintenanceTask::Login,
        SessionId::new(),
        None,
    )
    .unwrap();
    let stand_in = base.path().join("opencode-failing");
    std::fs::write(
        &stand_in,
        "#!/bin/sh\n[ \"$2\" = login ] && exit 0\necho 'partial secret sk-half' ; exit 3\n",
    )
    .unwrap();
    std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (ok, shown) = play_login(&run, &stand_in);
    assert!(!ok);
    assert!(
        shown.contains("humanitl: OpenCode could not export the login it stored"),
        "{shown}"
    );
    assert!(!shown.contains("sk-half"), "{shown}");
    let failed = run.commit_login(true, true).unwrap_err();
    assert_eq!(failed.found.code, AGENT_014);
    assert!(
        failed.found.why.contains("no export"),
        "{}",
        failed.found.why
    );
}

/// GitHub #266, review round 2: something planted at the export's path, a
/// link to another writable file of the copy or a file of mode `0644`, is
/// never written through. The launcher ends the run before the export runs,
/// no secret reaches the target, and the login fails with `AGENT_014`.
///
/// Mutation proof: the launcher without its check of the path and without
/// `set -C` writes the export through the link into the target and ends
/// with success; the first assert (`!ok`) turns red.
#[test]
fn a_planted_path_never_receives_the_export() {
    use std::os::unix::fs::PermissionsExt as _;

    let export = r#"[{"id":"cred_01","integrationID":"opencode","label":"API key","active":true,
       "value":{"type":"key","key":"sk-zen-secret-0123"}}]"#;
    for planted in ["link", "file"] {
        let (base, paths, _depot) = opencode_fixture_at("2.6.4");
        let run = prepare(
            &paths,
            opencode(),
            MaintenanceTask::Login,
            SessionId::new(),
            None,
        )
        .unwrap();
        let copy = run.mount().scratch.unwrap();
        std::fs::create_dir_all(copy.join("opencode")).unwrap();
        let path = copy.join(crate::agent::depot::recipe::OPENCODE_EXPORT.file);
        let target = copy.join("opencode/other.json");
        std::fs::write(&target, "untouched").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
        if planted == "link" {
            std::os::unix::fs::symlink(&target, &path).unwrap();
        } else {
            std::fs::write(&path, "pre-existing").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let stand_in = opencode_2_stand_in(base.path(), export);
        let (ok, shown) = play_login(&run, &stand_in);
        assert!(!ok, "{planted}: {shown}");
        assert!(
            shown.contains("something is already at the place of OpenCode's export"),
            "{planted}: {shown}"
        );
        assert!(!shown.contains("sk-zen-secret"), "{planted}: {shown}");
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "untouched",
            "{planted}"
        );
        if planted == "file" {
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "pre-existing");
        }
        let failed = run.commit_login(ok, true).unwrap_err();
        assert_eq!(failed.found.code, AGENT_014, "{planted}");
        // The copy goes with the run, and with it the planted path.
        assert!(std::fs::symlink_metadata(&path).is_err(), "{planted}");
    }
}

/// GitHub #303: a configuration run starts its program with the recipe's
/// words, a login does not; what the recipe leaves out never gets into the
/// proposal, not even a socket or more bytes than the cap.
///
/// Mutation proofs: without `config_run.args` in `command`, or without
/// `leave_out` in `stage_config`, this turns red.
#[test]
fn a_configuration_run_takes_its_words_and_leaves_state_behind() {
    const RUNS: KnownAgent = KnownAgent {
        recipe: Some(DepotRecipe {
            config_run: crate::agent::depot::ConfigRun {
                args: &["-c", "server=false"],
                leave_out: &["packages", "control", "*.db", "*.db-wal"],
            },
            ..RECIPE
        }),
        ..STANDIN
    };
    let fixture = Fixture::new();
    // Left from a run before the recipe named it.
    private_file(&fixture.depot.config_dir().join("state_4.db"), b"old");
    let login = fixture.run(&RUNS, MaintenanceTask::Login).command();
    assert!(!login.contains(&"server=false".into()), "{login:?}");
    let run = fixture.run(&RUNS, MaintenanceTask::Config);
    assert_eq!(run.command()[1..], ["-c", "server=false"]);
    let copy = run.mount().scratch.unwrap();
    std::fs::create_dir_all(copy.join("packages/server")).unwrap();
    std::fs::File::create(copy.join("packages/server/big"))
        .and_then(|file| file.set_len(SCRATCH_CAP_BYTES + 1))
        .unwrap();
    std::fs::create_dir(copy.join("control")).unwrap();
    std::os::unix::fs::symlink("nowhere", copy.join("control/sock")).unwrap();
    std::fs::write(copy.join("own.toml"), "a = 1").unwrap();
    std::fs::write(copy.join("state_5.db"), "").unwrap();
    std::fs::write(copy.join("state_5.db-wal"), "").unwrap();
    std::fs::create_dir(copy.join("own")).unwrap();
    std::fs::write(copy.join("own/a.db"), "").unwrap();
    let proposal = run.finish_config(true).unwrap();
    let paths: Vec<&str> = proposal
        .changes
        .files
        .iter()
        .map(|c| c.path.as_str())
        .collect();
    assert_eq!(paths, ["own/a.db", "own.toml"]);
    assert_eq!(pending(&fixture.paths, &RUNS).unwrap(), proposal.changes);
}

/// The backticked and offered commands of a finding about a damaged login,
/// as the printed text gives them: first the logout, then the login.
fn printed_commands(found: &Diagnostic) -> (&'static KnownAgent, &'static KnownAgent) {
    let agent = |command: &str, verb: &str| {
        command
            .strip_prefix(&format!("humanitl agents {verb} "))
            .and_then(crate::agent::depot::recipe::known)
            .unwrap_or_else(|| panic!("{command:?} is no {verb}"))
    };
    let named: Vec<&str> = found.why.split('`').skip(1).step_by(2).collect();
    let [logout, login] = named.as_slice() else {
        panic!("two commands, not {named:?}");
    };
    assert_eq!(
        found.fix,
        Some(FixAction::CopyCommand((*logout).to_owned()))
    );
    (agent(logout, "logout"), agent(login, "login"))
}

/// GitHub #304: from the finding about a damaged login through both commands
/// it prints to a working login. `OpenCode` hears of it at the start, both
/// from a login run that cannot replace the file. No message quotes it.
///
/// Mutation proof: a login failure that offers the login again turns this
/// red.
#[test]
fn both_printed_commands_lead_from_a_damaged_login_to_a_working_one() {
    use crate::agent::depot::{DepotInput, Purpose, plan_session};
    let logins = [
        ("opencode", r#"{"openai":{"type":"api","key":"sk-new"}}"#),
        (
            "codex",
            r#"{"auth_mode":"chatgpt","OPENAI_API_KEY":null,"tokens":{"id_token":"a.b.c","access_token":"a.b.c","refresh_token":"sk-new","account_id":"acc-1"},"last_refresh":"2026-12-13T00:00:00Z"}"#,
        ),
    ];
    for ((id, new), damage) in logins
        .iter()
        .flat_map(|login| [(login, ""), (login, r#"{"a":"sk-persons-secret"#)])
    {
        let fixture = Fixture::new();
        let depot = filled(&fixture.paths.data_dir(), id, id);
        let known = crate::agent::depot::recipe::known(id).unwrap();
        let file = known.recipe.unwrap().credential_file.unwrap();
        let name = crate::agent::depot::recipe::credential_name(file);
        let stored = depot.credentials_dir().join(name);
        std::fs::write(&stored, damage).unwrap();
        std::fs::set_permissions(&stored, std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .unwrap();
        let mut config = humanitl_config::Config::default();
        config.agents.source = humanitl_config::agents::AgentSource::Depot;
        let start = || {
            plan_session(&DepotInput {
                config: &config,
                lock: &humanitl_config::agents::SourceLock::none(),
                paths: &fixture.paths,
                session: SessionId::new(),
                adapter: id,
                command: &[OsString::from(*id)],
                from_caller: false,
                purpose: Purpose::Start,
                keys: None,
                programs: None,
            })
            .unwrap()
            .warnings
        };
        let login = |agent| {
            let run = fixture.run(agent, MaintenanceTask::Login);
            let written = run.mount().scratch.unwrap().join(file);
            std::fs::create_dir_all(written.parent().unwrap()).unwrap();
            std::fs::write(written, new).unwrap();
            run.commit_login(true, true)
        };

        let mut found = start();
        assert_eq!(found.len(), usize::from(*id == "opencode"), "{found:?}");
        assert!(found.iter().all(|found| found.code == AGENT_013));
        let failed = login(known).unwrap_err().found;
        assert_eq!(failed.code, AGENT_014);
        found.push(failed);
        assert_eq!(std::fs::read_to_string(&stored).unwrap(), damage);
        for found in &found {
            assert!(!format!("{found:?}").contains("sk-persons"), "{found:?}");
            // The logout in between needs a stored file again.
            std::fs::write(&stored, damage).unwrap();
            let (out, again) = printed_commands(found);
            assert_eq!((out.id, again.id), (*id, *id));
            let store = KeyStore::for_paths(&fixture.paths).with_secret_tool(None);
            assert!(logout(&fixture.paths, out, &store).unwrap().file);
            assert!(!stored.exists());
            login(again).unwrap_or_else(|failed| panic!("{id}: {failed:?}"));
            assert!(std::fs::read_to_string(&stored).unwrap().contains("sk-new"));
            assert!(start().is_empty(), "{id}");
        }
    }
}

/// GitHub #304: a login that could not be read may be fine, so nothing
/// offers to delete it: a keyring that gives no key, a key that does not
/// open the file, and a file that cannot be read.
///
/// Mutation proof: `stored_is_damaged` that takes any of the three for damage
/// turns this red.
#[test]
fn a_login_that_could_not_be_read_is_never_offered_for_deletion() {
    let fixture = Fixture::new();
    let stored = fixture.depot.credentials_dir().join(".credentials.json");
    let good = r#"{"token":"t1","expires":100,"account":"acc"}"#;
    std::fs::write(&stored, good).unwrap();
    std::fs::set_permissions(&stored, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let damaged = |keys: Option<&CredentialKeys>| {
        credential::stored_is_damaged(&fixture.depot, ".credentials.json", &FORMAT, keys)
    };
    let refused = |keys: Option<&CredentialKeys>, why: &str| {
        assert!(!damaged(keys), "{why}");
        let run = prepare(
            &fixture.paths,
            &STANDIN,
            MaintenanceTask::Login,
            SessionId::new(),
            keys.cloned(),
        );
        let found = match run {
            Err(found) => found,
            Ok(run) => run.commit_login(false, true).unwrap_err().found,
        };
        assert!(!format!("{found:?}").contains("logout"), "{why}: {found:?}");
        found.code
    };
    assert_eq!(refused(None, "a fine login"), AGENT_014);

    let tools = tempfile::tempdir().unwrap();
    let keys = fixture.sealed(tools.path());
    assert_eq!(refused(None, "no key"), AGENT_020);
    let silent = KeyStore::for_paths(&fixture.paths).with_secret_tool(None);
    let silent = CredentialKeys::new(silent);
    assert_eq!(refused(Some(&silent), "no keyring"), AGENT_020);
    let sealed = std::fs::read(&stored).unwrap();
    let mut other = sealed.clone();
    *other.last_mut().unwrap() ^= 1;
    std::fs::write(&stored, other).unwrap();
    assert_eq!(refused(Some(&keys), "a key that does not fit"), AGENT_020);

    std::fs::write(&stored, " ".repeat(128 * 1024)).unwrap();
    assert!(!damaged(Some(&keys)), "a file over the cap is not read");
    std::fs::remove_file(&stored).unwrap();
    std::fs::create_dir(&stored).unwrap();
    assert!(!damaged(Some(&keys)), "no regular file");
}

/// Runs a configuration run of `agent` that writes `files` into its copy, and
/// returns what the list says about each of them.
fn listed(agent: &'static KnownAgent, files: &[(&str, &str)]) -> Vec<ConfigChange> {
    let fixture = Fixture::new();
    let run = fixture.run(agent, MaintenanceTask::Config);
    let copy = run.mount().scratch.unwrap();
    for (path, text) in files {
        std::fs::write(copy.join(path), text).unwrap();
    }
    let changes = run.finish_config(true).unwrap().changes;
    assert_eq!(pending(&fixture.paths, agent).unwrap(), changes);
    changes.files
}

/// The keys of a TOML file are named like those of a JSON file, for an added
/// file as for a changed one.
#[test]
fn the_list_names_the_command_keys_of_a_toml_file() {
    let changes = listed(
        &STANDIN,
        &[(
            "config.toml",
            "model = \"m\"\nsince = 2026-01-01\n[mcpServers.a]\ncommand = \"/bin/true\"\n",
        )],
    );
    assert_eq!(changes[0].change, Change::Added);
    assert_eq!(changes[0].command_keys, ["mcpServers.a.command"]);
    assert_eq!(changes[0].keys, ["mcpServers.a.command", "model", "since"]);

    let fixture = Fixture::new();
    private_file(
        &fixture.depot.config_dir().join("config.toml"),
        b"model = \"m\"\n",
    );
    let run = fixture.run(&STANDIN, MaintenanceTask::Config);
    std::fs::write(
        run.mount().scratch.unwrap().join("config.toml"),
        "model = \"m\"\nprofile.x.hooks = [\"a\"]\n",
    )
    .unwrap();
    let changes = run.finish_config(true).unwrap().changes.files;
    assert_eq!(changes[0].change, Change::Changed);
    assert_eq!(changes[0].keys, ["profile.x.hooks[0]"]);
    assert_eq!(changes[0].command_keys, ["profile.x.hooks[0]"]);
}

/// A key whose name says that it runs something is marked without standing
/// in the adapter's list, and its file comes first.
#[test]
fn a_key_is_marked_by_its_name_and_its_file_comes_first() {
    let changes = listed(
        &STANDIN,
        &[
            ("a.json", r#"{"theme":"dark"}"#),
            ("z.json", r#"{"aa":1,"later":{"preCommand":"x"}}"#),
        ],
    );
    let paths: Vec<&str> = changes.iter().map(|change| change.path.as_str()).collect();
    assert_eq!(paths, ["z.json", "a.json"]);
    assert_eq!(changes[0].keys, ["later.preCommand", "aa"]);
    assert_eq!(changes[0].command_keys, ["later.preCommand"]);
}
