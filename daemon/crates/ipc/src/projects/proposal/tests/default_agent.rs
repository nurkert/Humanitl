//! The agent of the defaults: chosen, last used or the only one installed,
//! never a fixed one (GitHub #200).

use std::time::{Duration, SystemTime};

use humanitl_config::PolicyLocks;
use humanitl_recorder::ProjectStart;

use super::source::fill_depot;
use super::{AGENT, Fixture, ask, field, nothing_missing, propose};
use crate::projects::ProjectIdentity;
use crate::v1;

/// Puts an executable `program` into `~/.local/bin` of the fixture, where
/// the proposal looks for the programs of the user (HUM-278).
fn install_on_host(fixture: &Fixture, program: &str) {
    use std::os::unix::fs::PermissionsExt as _;

    let bin = fixture.home.path().join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let file = bin.join(program);
    std::fs::write(&file, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A start of `agent` in the folder `name`, as the daemon records it when
/// a session starts (`record_project_start`), `ago` before now.
async fn started(fixture: &Fixture, name: &str, agent: &str, ago: Duration) {
    let dir = fixture.folder(name);
    let identity = ProjectIdentity::of(&dir).unwrap();
    fixture
        .recorder
        .register_project_start(ProjectStart {
            session: fixture.session,
            path: identity.path_text(),
            dev: identity.dev,
            ino: identity.ino,
            agent: agent.to_owned(),
            at: SystemTime::now() - ago,
        })
        .await
        .unwrap();
}

/// The value of `key` in the choice of the defaults.
fn chosen<'a>(proposal: &'a v1::StartProposal, key: &str) -> Option<&'a str> {
    proposal
        .choice
        .iter()
        .find(|pair| pair.key == key)
        .map(|pair| pair.value.as_str())
}

async fn proposal_in(fixture: &Fixture, name: &str) -> v1::StartProposal {
    let dir = fixture.folder(name);
    propose(
        fixture.context(PolicyLocks::none(), nothing_missing),
        ask(&dir, &[]),
    )
    .await
}

/// Only Claude Code is installed and nothing is configured: the first
/// start proposes Claude Code, says it is the only one installed, and the
/// saved defaults start it.
///
/// Mutation proof: without the readiness rule in `default_agent::pick`
/// (returning `None` after the last start), the proposal names the first
/// agent of the registry with origin `default`, and the test is red.
#[tokio::test]
async fn only_claude_installed_proposes_claude_as_the_only_one_installed() {
    let fixture = Fixture::new("");
    install_on_host(&fixture, "claude");
    let proposal = proposal_in(&fixture, "repo").await;
    let agent = field(&proposal, AGENT);
    assert_eq!(agent.value, "claude", "{agent:?}");
    assert_eq!(agent.origin, "only_installed", "{agent:?}");
    assert_eq!(chosen(&proposal, "agent.adapter"), Some("claude"));
    assert!(
        proposal
            .defaults_line
            .contains("Claude Code on this computer"),
        "{}",
        proposal.defaults_line
    );
}

/// Several agents installed: the first in the order of the registry, and
/// the origin says it was one of several.
///
/// Mutation proof: with `OnlyInstalled` for every count, the origin is
/// `only_installed` and the test is red.
#[tokio::test]
async fn several_installed_propose_the_first_of_the_registry() {
    let fixture = Fixture::new("");
    install_on_host(&fixture, "codex");
    install_on_host(&fixture, "claude");
    let proposal = proposal_in(&fixture, "repo").await;
    let agent = field(&proposal, AGENT);
    let first = humanitl_core::agents::AGENT_IDS
        .iter()
        .find(|id| ["claude", "codex"].contains(id))
        .unwrap();
    assert_eq!(agent.value, *first, "{agent:?}");
    assert_eq!(agent.origin, "first_installed", "{agent:?}");
}

/// A fresh machine with no agent and no start: the first agent of the
/// registry, from the defaults, as on every machine before (GitHub #189
/// shows this as the normal state, not as an error).
#[tokio::test]
async fn nothing_installed_and_no_start_keeps_the_first_of_the_registry() {
    let fixture = Fixture::new("");
    let proposal = proposal_in(&fixture, "repo").await;
    let agent = field(&proposal, AGENT);
    assert_eq!(
        agent.value,
        humanitl_core::agents::AGENT_IDS[0],
        "{agent:?}"
    );
    assert_eq!(agent.origin, "default", "{agent:?}");
}

/// After a start with Codex, the next new folder proposes Codex as last
/// used, before pi, the first of the registry that is ready; the latest
/// start counts, not the first.
///
/// Mutation proof: without the rule of the last start in
/// `default_agent::pick`, the proposal names pi with origin
/// `first_installed`, and the test is red. Without the lookup in `answer`
/// (`last_used` always `None`) the same.
#[tokio::test]
async fn after_a_start_with_codex_the_next_new_folder_proposes_codex_as_last_used() {
    let fixture = Fixture::new("");
    install_on_host(&fixture, "pi");
    install_on_host(&fixture, "claude");
    install_on_host(&fixture, "codex");
    started(&fixture, "earlier", "claude", Duration::from_secs(60)).await;
    started(&fixture, "before", "codex", Duration::from_secs(1)).await;
    let proposal = proposal_in(&fixture, "next").await;
    let agent = field(&proposal, AGENT);
    assert_eq!(agent.value, "codex", "{agent:?}");
    assert_eq!(agent.origin, "last_used", "{agent:?}");
    assert_eq!(chosen(&proposal, "agent.adapter"), Some("codex"));
}

/// GitHub #344: the agent of the last start is installed no more. It would
/// not start, so the proposal goes on to the one that does. Installed in
/// isolation without a sign-in it starts, asks for it, and is proposed.
///
/// Mutation proof: without `starts` in the rule of the last start the first
/// proposal names Codex, `last_used`; with `ready` in its place the second
/// one names Claude Code.
#[tokio::test]
async fn a_last_used_agent_that_no_longer_starts_is_not_proposed() {
    let fixture = Fixture::new("");
    install_on_host(&fixture, "claude");
    started(&fixture, "before", "codex", Duration::from_secs(1)).await;
    let agent = field(&proposal_in(&fixture, "next").await, AGENT).clone();
    assert_eq!(agent.value, "claude", "{agent:?}");
    assert_eq!(agent.origin, "only_installed", "{agent:?}");

    fill_depot(&fixture, "codex");
    let agent = field(&proposal_in(&fixture, "later").await, AGENT).clone();
    assert_eq!(agent.value, "codex", "{agent:?}");
    assert_eq!(agent.origin, "last_used", "{agent:?}");
}

/// A last start whose adapter the registry no longer knows is skipped.
#[tokio::test]
async fn a_last_start_with_an_unknown_adapter_is_skipped() {
    let fixture = Fixture::new("");
    install_on_host(&fixture, "claude");
    started(&fixture, "before", "gone", Duration::from_secs(1)).await;
    let proposal = proposal_in(&fixture, "next").await;
    let agent = field(&proposal, AGENT);
    assert_eq!(agent.value, "claude", "{agent:?}");
    assert_eq!(agent.origin, "only_installed", "{agent:?}");
}

/// `agent.adapter` in `config.toml` (where the onboarding writes it) wins
/// over the last start and over the agents installed; the choice of a
/// project wins over all of them.
///
/// Mutation proof: with `pick` ignoring the origin of `agent.adapter`, the
/// proposal names Codex as last used in both cases, and the test is red.
#[tokio::test]
async fn an_explicit_adapter_and_the_project_choice_always_win() {
    let fixture = Fixture::new("[agent]\nadapter = \"pi\"\n");
    install_on_host(&fixture, "claude");
    install_on_host(&fixture, "codex");
    started(&fixture, "before", "codex", Duration::from_secs(1)).await;

    let proposal = proposal_in(&fixture, "next").await;
    let agent = field(&proposal, AGENT);
    assert_eq!(agent.value, "pi", "{agent:?}");
    assert_eq!(agent.origin, "global", "{agent:?}");

    let row = fixture
        .known("chosen", Some(r#"{"agent.adapter":"agy"}"#))
        .await;
    let proposal = propose(
        fixture.context(PolicyLocks::none(), nothing_missing),
        v1::ProjectsRequest {
            op: Some(v1::projects_request::Op::Proposal(
                v1::projects_request::Proposal {
                    project_id: row.id.to_string(),
                    ..v1::projects_request::Proposal::default()
                },
            )),
        },
    )
    .await;
    let agent = field(&proposal, AGENT);
    assert_eq!(agent.value, "agy", "{agent:?}");
    assert_eq!(agent.origin, "project-choice", "{agent:?}");

    // Ohne `config.toml`: die Projektwahl gegen den letzten Start.
    let bare = Fixture::new("");
    install_on_host(&bare, "claude");
    install_on_host(&bare, "codex");
    started(&bare, "before", "codex", Duration::from_secs(1)).await;
    let row = bare
        .known("chosen", Some(r#"{"agent.adapter":"agy"}"#))
        .await;
    let proposal = propose(
        bare.context(PolicyLocks::none(), nothing_missing),
        v1::ProjectsRequest {
            op: Some(v1::projects_request::Op::Proposal(
                v1::projects_request::Proposal {
                    project_id: row.id.to_string(),
                    ..v1::projects_request::Proposal::default()
                },
            )),
        },
    )
    .await;
    let agent = field(&proposal, AGENT);
    assert_eq!(agent.value, "agy", "{agent:?}");
    assert_eq!(agent.origin, "project-choice", "{agent:?}");
}

/// An own `agent.command` keeps the defaults as they are: it replaces the
/// command line of every adapter, so every agent would look installed.
#[tokio::test]
async fn an_own_agent_command_keeps_the_default() {
    let fixture = Fixture::new("[agent]\ncommand = [\"/bin/sh\"]\n");
    started(&fixture, "before", "codex", Duration::from_secs(1)).await;
    let proposal = proposal_in(&fixture, "next").await;
    let agent = field(&proposal, AGENT);
    assert_eq!(
        agent.value,
        humanitl_core::agents::AGENT_IDS[0],
        "{agent:?}"
    );
    assert_eq!(agent.origin, "default", "{agent:?}");
}

/// GitHub #320: an agent installed in isolation without a login is ready
/// where the configured model server serves it, and only there.
///
/// Codex on this computer is ready in both cases and comes after pi in the
/// registry, so it is proposed only where pi is not ready.
///
/// Mutation proof: without the model server in `depot_state` the first
/// proposal names Codex.
#[tokio::test]
async fn an_agent_on_the_model_server_is_ready_without_a_login() {
    let served = Fixture::new("[llm]\nendpoint = \"http://127.0.0.1:9/v1\"\n");
    fill_depot(&served, "pi");
    install_on_host(&served, "codex");
    let agent = field(&proposal_in(&served, "repo").await, AGENT).clone();
    assert_eq!(agent.value, "pi", "{agent:?}");
    assert_eq!(agent.origin, "first_installed", "{agent:?}");

    let bare = Fixture::new("");
    fill_depot(&bare, "pi");
    install_on_host(&bare, "codex");
    let agent = field(&proposal_in(&bare, "repo").await, AGENT).clone();
    assert_eq!(agent.value, "codex", "{agent:?}");
    assert_eq!(agent.origin, "only_installed", "{agent:?}");
}

/// GitHub #320: whether a login is missing has one answer for the proposal
/// and the status. Claude Code with a stored subscription, whose token lies
/// in the keyring and not in the isolated installation, is ready.
///
/// Mutation proof: asking only `Depot::logged_in` in `misses_sign_in` leaves
/// the proposal with Codex, the only agent that is ready.
#[tokio::test]
async fn a_stored_subscription_makes_claude_ready() {
    let fixture = Fixture::new("");
    fill_depot(&fixture, "claude");
    install_on_host(&fixture, "codex");
    let agent = field(&proposal_in(&fixture, "before").await, AGENT).clone();
    assert_eq!(agent.value, "codex", "{agent:?}");

    let record = humanitl_sandbox::agent::depot::sign_in::record_path(&fixture.paths(), "claude");
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    std::fs::write(
        &record,
        r#"{"key_ref":"secret-service:humanitl/agent-claude-signin","stored_at":"2026-12-22T10:00:00Z"}"#,
    )
    .unwrap();
    let agent = field(&proposal_in(&fixture, "after").await, AGENT).clone();
    assert_eq!(agent.value, "claude", "{agent:?}");
    assert_eq!(agent.origin, "first_installed", "{agent:?}");
}

/// GitHub #344: no agent is ready, and one is installed and only its sign-in
/// is missing. It starts and asks for the sign-in, so it is proposed, and not
/// the first agent of the registry, which is not installed and does not start.
///
/// Mutation proof: without the second `first_of` in `default_agent::pick` the
/// proposal names the first agent of the registry, `default`.
#[tokio::test]
async fn an_installed_agent_without_a_sign_in_goes_before_one_not_installed() {
    let fixture = Fixture::new("");
    fill_depot(&fixture, "claude");
    let proposal = proposal_in(&fixture, "repo").await;
    let agent = field(&proposal, AGENT);
    assert_eq!(agent.value, "claude", "{agent:?}");
    assert_eq!(agent.origin, "only_installed", "{agent:?}");
    assert_eq!(chosen(&proposal, "agent.adapter"), Some("claude"));

    fill_depot(&fixture, "pi");
    let proposal = proposal_in(&fixture, "next").await;
    let agent = field(&proposal, AGENT);
    assert_eq!(agent.value, "pi", "{agent:?}");
    assert_eq!(agent.origin, "first_installed", "{agent:?}");
}

/// GitHub #321: an agent whose settings take it from the isolated
/// installation, where it is not installed, is not the one that starts; a copy
/// on this computer does not change that, and the next agent is proposed.
///
/// Mutation proof: count a copy on this computer in `default_agent::ready`
/// although the source is set to the isolated installation.
#[tokio::test]
async fn a_fixed_source_without_the_agent_leaves_the_next_one() {
    let fixture = Fixture::new("[agents.claude]\nsource = \"depot\"\n");
    install_on_host(&fixture, "claude");
    install_on_host(&fixture, "codex");
    let proposal = proposal_in(&fixture, "repo").await;
    let agent = field(&proposal, AGENT);
    assert_eq!(agent.value, "codex", "{agent:?}");
}
