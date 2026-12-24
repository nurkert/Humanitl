//! `Agents`: the agent depot (HUM-518, ADR-0023).
//!
//! The operations, every one answered with the state afterwards:
//!
//! - `status`: per registered agent the effective source with origin and
//!   lock, the installed version and signature from `manifest.json` and the
//!   anchor of the install (GitHub #202), whether
//!   a login lies there, the last write-back (HUM-520), the size, and whether
//!   the running session uses it. Nothing here starts a program from the
//!   depot (ADR-0023 point 2).
//! - `set_source`: writes `agents.<id>.source` through the same path as
//!   `SetConfig`, with the same refusal under a company lock (`AGENT_010`).
//! - `remove`: removes the depot of one agent, refused while the running
//!   session has it bound (`AGENT_018`); the source stays as it is.
//! - `logout` (GitHub #191): removes the stored sign-in of one agent, the
//!   token of a sign-in with a subscription from the keyring and the
//!   credential file of the depot ([`account::logout`]).
//! - `set_encryption` (HUM-523): seals or opens every credential file of the
//!   depot ([`humanitl_sandbox::agent::depot::seal::switch`]), all or
//!   nothing, and only then writes `agents.encrypt_credentials`; without a
//!   keyring that answers it refuses with `AGENT_020`. Every answer carries
//!   the state of the encryption ([`encryption`]).
//! - `cancel` (GitHub #236) ends the running maintenance run of one agent
//!   in the sandbox service; nothing is taken over, and without a running
//!   run it changes nothing.
//! - `install` and `update` (HUM-563) are a maintenance session of the
//!   sandbox service (`crate::sandbox`); the server hands them there and
//!   answers with the state once the run stands. Every answer carries the
//!   last run of each agent ([`with_maintenance`]).
//!
//! The doctor's lines per agent with the source `depot` come from
//! [`insert_doctor_lines`]. Every function iterates over the registered
//! recipes; none names an agent.

use humanitl_config::agents::{AgentSource, SourceLock, effective_source};
use humanitl_config::{Config, Paths};
use humanitl_core::diagnostics::codes::{
    AGENT_008, AGENT_009, AGENT_015, AGENT_018, AGENT_020, CONFIG_003, IPC_006,
};
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_sandbox::agent::depot::host_programs::HostSearch;
use humanitl_sandbox::agent::depot::node_gate;
use humanitl_sandbox::agent::depot::seal::{self, CredentialKeys};
use humanitl_sandbox::agent::depot::sign_in;
use humanitl_sandbox::agent::depot::{
    Depot, InstallAnchor, KnownAgent, LoginFlow, MaintenanceTask, account, known_agents,
};
use humanitl_sandbox::agent::inference::SignInNeed;
use humanitl_sandbox::{AdapterRegistry, AgentAdapter, AgentCapabilities};

use crate::doctor_agents::DoctorAgents;
use crate::{convert, v1};

/// Answers one request.
///
/// Blocking: reads and writes files. The service calls it in
/// [`tokio::task::spawn_blocking`].
///
/// # Errors
///
/// `CONFIG_003` without an operation, for an unknown agent or source;
/// `AGENT_010` for `host` under a lock; `AGENT_018` for a depot in use;
/// `AGENT_013` when removing fails; `AGENT_020` when the encryption cannot be
/// switched; the findings of writing `config.toml`.
pub fn answer(
    paths: &Paths,
    lock: &SourceLock,
    in_use: Option<&str>,
    keys: &CredentialKeys,
    op: Option<v1::agents_request::Op>,
) -> Result<v1::AgentsStatus, Diagnostic> {
    // Ein unterbrochenes Umschalten der Verschlüsselung wird zu Ende
    // geführt, bevor eine Antwort einen Stand nennt (HUM-523, Review).
    let keys = keys.clone().with_setting(setting(paths));
    let recovery = seal::recover(paths, &keys).err();
    let mut state = answer_op(paths, lock, in_use, &keys, op)?;
    if let (Some(found), Some(encryption)) = (recovery, state.encryption.as_mut()) {
        encryption
            .diagnostics
            .insert(0, convert::diagnostic_to_proto(&found));
    }
    Ok(state)
}

/// Removes the stored sign-in of `agent` and says what stays.
fn logout(
    paths: &Paths,
    agent: &KnownAgent,
    lock: &SourceLock,
    in_use: Option<&str>,
    keys: &CredentialKeys,
) -> Result<v1::AgentsStatus, Diagnostic> {
    let removed = account::logout(paths, agent, keys.store())?;
    tracing::info!(
        agent = agent.id,
        token = removed.token,
        file = removed.file,
        "a stored sign-in of an agent was removed"
    );
    let mut state = status(paths, &configured(paths)?, lock, in_use, keys);
    // What stays in a locked keyring is said where the agent is
    // shown (GitHub #334).
    if let Some(entry) = state
        .agents
        .iter_mut()
        .find(|entry| entry.agent == agent.id)
    {
        entry.diagnostics.extend(
            removed
                .leftover
                .iter()
                .map(crate::convert::diagnostic_to_proto),
        );
    }
    Ok(state)
}

fn answer_op(
    paths: &Paths,
    lock: &SourceLock,
    in_use: Option<&str>,
    keys: &CredentialKeys,
    op: Option<v1::agents_request::Op>,
) -> Result<v1::AgentsStatus, Diagnostic> {
    match op {
        Some(v1::agents_request::Op::Status(_)) => {}
        Some(v1::agents_request::Op::SetSource(set)) => {
            let agent = known(&set.agent)?;
            let source = AgentSource::parse(&set.source).ok_or_else(|| {
                refused(&format!(
                    "{:?} is no agent source; it takes `host` (on this computer) or `depot` \
                     (installed in isolation)",
                    set.source
                ))
            })?;
            let key = format!("agents.{}.source", agent.id);
            crate::config_rpc::set_locked(
                paths,
                &key,
                source.as_str(),
                "",
                lock,
                &humanitl_config::PolicyLocks::of_policy(paths),
            )?;
        }
        Some(v1::agents_request::Op::Remove(remove)) => {
            let agent = known(&remove.agent)?;
            if in_use == Some(agent.id) {
                return Err(Diagnostic::builder(AGENT_018, Severity::Error)
                    .why(format!(
                        "the running session has the isolated installation of {} bound; it is not removed",
                        agent.display_name
                    ))
                    .fix(FixAction::CopyCommand("humanitl sandbox stop".to_owned()))
                    .build());
            }
            Depot::of(paths, agent.id).remove()?;
        }
        Some(v1::agents_request::Op::SetEncryption(set)) => {
            set_encryption(paths, keys, set.enabled)?;
        }
        // GitHub #191: the stored sign-in goes, the token from the keyring
        // and the credential file from the depot; the next session starts
        // without it.
        Some(v1::agents_request::Op::Logout(wish)) => {
            let agent = known(&wish.agent)?;
            return logout(paths, agent, lock, in_use, keys);
        }
        // The sandbox service runs them (HUM-563, HUM-520); the server
        // hands them there before it asks this function for the state
        // afterwards.
        Some(
            v1::agents_request::Op::Install(_)
            | v1::agents_request::Op::Update(_)
            | v1::agents_request::Op::Login(_)
            | v1::agents_request::Op::Config(_)
            | v1::agents_request::Op::DeliverCallback(_)
            | v1::agents_request::Op::Cancel(_),
        ) => {
            return Err(refused(
                "install, update, login, configuration, a callback and a cancel run in a \
                 maintenance run of the background service, not here",
            ));
        }
        // HUM-520: the confirmation of a configuration run, or its discard.
        Some(v1::agents_request::Op::ConfigAccept(wish)) => {
            let agent = known(&wish.agent)?;
            account::accept_config(paths, agent.id, &wish.config_proposal)?;
        }
        Some(v1::agents_request::Op::ConfigDiscard(wish)) => {
            let agent = known(&wish.agent)?;
            account::discard_config(paths, agent.id);
        }
        Some(v1::agents_request::Op::ConfigShow(wish)) => {
            let agent = known(&wish.agent)?;
            let mut state = status(paths, &configured(paths)?, lock, in_use, keys);
            if let Some(entry) = state
                .agents
                .iter_mut()
                .find(|entry| entry.agent == agent.id)
            {
                let shown = account::show_config(paths, agent);
                entry.config_files = shown
                    .files
                    .iter()
                    .map(crate::sandbox::config_change_to_proto)
                    .collect();
                entry.config_files_omitted = crate::sandbox::config_omitted_to_proto(shown.omitted);
            }
            return Ok(state);
        }
        None => return Err(refused("the request names no operation")),
    }
    Ok(status(paths, &configured(paths)?, lock, in_use, keys))
}

/// Switches the encryption of the credential files (HUM-523): one
/// transaction of [`seal::switch`] under one lock, the files, the state and
/// `agents.encrypt_credentials` in `config.toml` together; a session start
/// that reconciles waits for the same lock and reads the value written.
///
/// # Errors
///
/// `AGENT_020` without a keyring that answers or for a file that does not
/// open; `AGENT_012` while a write-back holds a depot; the findings of
/// writing `config.toml` (then the files are switched back).
pub fn set_encryption(
    paths: &Paths,
    keys: &CredentialKeys,
    enabled: bool,
) -> Result<(), Diagnostic> {
    let keys = keys.clone().with_setting(setting(paths));
    seal::switch(paths, &keys, enabled).map(|_switched| ())
}

/// `agents.encrypt_credentials` as the daemon reads and writes it
/// (HUM-523): read from `config.toml` without a project, written through
/// the same check as `SetConfig`; `false` removes the line.
#[must_use]
pub fn setting(paths: &Paths) -> seal::Setting {
    let read_paths = paths.clone();
    let write_paths = paths.clone();
    seal::Setting {
        read: std::sync::Arc::new(move || {
            configured(&read_paths).map(|config| config.agents.encrypt_credentials)
        }),
        write: std::sync::Arc::new(move |enabled| {
            let file = write_paths.config_path();
            let segments: Vec<String> = seal::SETTING.split('.').map(ToOwned::to_owned).collect();
            let value = enabled.then_some(toml::Value::Boolean(true));
            humanitl_config::edit::set_value(&file, &segments, value.as_ref(), |candidate| {
                crate::config_rpc::probe(&write_paths, &file, candidate, seal::SETTING)
            })?;
            // Durable before the switch goes on: switching off writes plain
            // files only after `false` is on disk (HUM-523, review).
            if let Some(dir) = file.parent() {
                std::fs::File::open(dir)
                    .and_then(|dir| dir.sync_all())
                    .map_err(|err| {
                        seal::unavailable(
                            &format!("{} cannot be synced ({err})", dir.display()),
                            None,
                        )
                    })?;
            }
            Ok(())
        }),
    }
}

/// The state of the encryption of the credential files (HUM-523): as the
/// depot says on disk, as `config.toml` says, and whether a keyring is
/// there to ask.
#[must_use]
pub fn encryption(
    paths: &Paths,
    config: &Config,
    keys: &CredentialKeys,
) -> v1::CredentialEncryption {
    let enabled = seal::enabled(paths);
    let configured = config.agents.encrypt_credentials;
    let keyring = keys.keyring_available();
    let mut findings = Vec::new();
    if !keyring {
        findings.push(seal::unavailable(
            "this system has no keyring the background service can ask (on Linux secret-tool of \
             libsecret-tools), and the key lies only there, never in a file next to the data",
            keys.store().keyring_tool_fix(),
        ));
    }
    if configured != enabled {
        findings.push(
            Diagnostic::builder(AGENT_020, Severity::Warning)
                .why(format!(
                    "config.toml says {} = {configured}, and the credential files of the isolated installation \
                     are {}; the next start of a session from the isolated installation follows config.toml, or \
                     switch it now",
                    seal::SETTING,
                    if enabled {
                        "encrypted"
                    } else {
                        "not encrypted"
                    }
                ))
                .fix(FixAction::CopyCommand(format!(
                    "humanitl config set {} {configured}",
                    seal::SETTING
                )))
                .build(),
        );
    }
    v1::CredentialEncryption {
        enabled,
        configured,
        keyring,
        diagnostics: findings.iter().map(convert::diagnostic_to_proto).collect(),
    }
}

/// The configuration without a project, as it lies on disk.
///
/// # Errors
///
/// The finding of loading, when `config.toml` cannot be read.
pub fn configured(paths: &Paths) -> Result<Config, Diagnostic> {
    resolved(paths).map(|resolved| resolved.config)
}

/// [`configured`] with the origin of every value.
///
/// # Errors
///
/// The findings of loading.
pub fn resolved(paths: &Paths) -> Result<humanitl_config::Resolved, Diagnostic> {
    humanitl_config::resolve(
        &humanitl_config::ProfileSelection::default(),
        None,
        paths.env(),
        &[],
    )
}

/// The state of every registered agent.
#[must_use]
pub fn status(
    paths: &Paths,
    config: &Config,
    lock: &SourceLock,
    in_use: Option<&str>,
    keys: &CredentialKeys,
) -> v1::AgentsStatus {
    status_of(
        &AdapterRegistry::builtin(),
        paths,
        config,
        lock,
        in_use,
        keys,
    )
}

/// The state of the agents of `registry` (GitHub #197, #198): [`status`]
/// for [`AdapterRegistry::builtin`], or for a test registry, without a list
/// of its own. Each entry carries its adapter's capabilities.
#[must_use]
pub fn status_of(
    registry: &AdapterRegistry,
    paths: &Paths,
    config: &Config,
    lock: &SourceLock,
    in_use: Option<&str>,
    keys: &CredentialKeys,
) -> v1::AgentsStatus {
    let programs = crate::agent_install::configured_session_search(paths, config);
    v1::AgentsStatus {
        agents: registry
            .ids()
            .into_iter()
            .filter_map(|id| registry.get(id))
            .map(|adapter| adapter_status(paths, config, lock, in_use, adapter, programs.as_ref()))
            .collect(),
        encryption: Some(encryption(paths, config, keys)),
    }
}

/// The entry of one adapter: its depot state and its capabilities.
fn adapter_status(
    paths: &Paths,
    config: &Config,
    lock: &SourceLock,
    in_use: Option<&str>,
    adapter: &dyn AgentAdapter,
    programs: Option<&HostSearch>,
) -> v1::AgentDepot {
    let mut entry = agent_status(paths, config, lock, in_use, adapter, programs);
    let capabilities = AgentCapabilities::of(adapter);
    entry.capabilities = Some(capabilities_to_proto(&capabilities));
    // Woher der Schlüssel einer Sitzung dieses Agenten käme (GitHub #199):
    // nur die Einstellung und ihr Verweis, nie der Schlüssel.
    let origin = humanitl_config::key_origin(config, adapter.id(), capabilities.own_key());
    origin.as_str().clone_into(&mut entry.key_origin);
    entry.key_ref = match origin {
        humanitl_config::KeyOrigin::Agent => {
            humanitl_config::own_key_ref(config, adapter.id()).map(ToOwned::to_owned)
        }
        humanitl_config::KeyOrigin::Shared => config.llm.api_key_ref.clone(),
        humanitl_config::KeyOrigin::None => None,
    }
    .unwrap_or_default();
    if let Some(sign_in) = sign_in_of(paths, config, adapter, origin) {
        entry.logged_in = true;
        if let Some(actions) = entry.actions.as_mut() {
            actions.logout = true;
        }
        entry.sign_in = Some(sign_in);
    }
    entry
}

/// The configuration of a session of `adapter`, as a start resolves it: the
/// adapter chosen and its own key applied.
fn session_config(config: &Config, adapter: &dyn AgentAdapter) -> Config {
    let mut own = config.clone();
    adapter.id().clone_into(&mut own.agent.adapter);
    crate::sandbox::with_own_key(&mut own);
    own
}

/// Whether a session of `adapter` needs a sign-in of its own (GitHub #320):
/// the rule of [`humanitl_sandbox::agent::inference::sign_in_need`] over the
/// configuration a start resolves and the key it hands the session, for the
/// status, the first-run flow, the doctor and the start proposal alike.
#[must_use]
pub fn sign_in_need(config: &Config, adapter: &dyn AgentAdapter) -> SignInNeed {
    let own = session_config(config, adapter);
    let key = crate::sandbox::announced_key(&own);
    humanitl_sandbox::agent::inference::sign_in_need(adapter, &own, &key)
}

/// Whether a sign-in is missing for `adapter` installed in isolation: its
/// sessions need one, and neither a login nor the token of one (GitHub #191)
/// is stored.
#[must_use]
pub fn misses_sign_in(paths: &Paths, config: &Config, adapter: &dyn AgentAdapter) -> bool {
    sign_in_need(config, adapter) == SignInNeed::Needed
        && !Depot::of(paths, adapter.id()).logged_in()
        && sign_in::record(paths, adapter.id()).is_none()
}

/// The stored sign-in of `adapter` with a token (GitHub #191): its days and
/// whether a session would get it now, by the one rule of the adapter
/// ([`AgentAdapter::takes_sign_in`]) over the configuration with the agent's
/// own key applied. Never the token; nothing is read from the keyring.
fn sign_in_of(
    paths: &Paths,
    config: &Config,
    adapter: &dyn AgentAdapter,
    origin: humanitl_config::KeyOrigin,
) -> Option<v1::AgentSignIn> {
    let form = adapter.sign_in_form()?;
    let (_, state) = sign_in::stored(paths, adapter.id(), &form, std::time::SystemTime::now())?;
    // Then the same rule of which key it would get.
    let own = session_config(config, adapter);
    let key = crate::sandbox::announced_key(&own);
    let used = adapter.takes_sign_in(&own.llm, &key);
    let used_instead = if used {
        String::new()
    } else if origin == humanitl_config::KeyOrigin::Agent {
        format!("agents.{}.api_key_ref", adapter.id())
    } else if key.is_some() {
        "llm.api_key_ref".to_owned()
    } else {
        "llm.endpoint".to_owned()
    };
    Some(v1::AgentSignIn {
        kind: SIGN_IN_SUBSCRIPTION.to_owned(),
        stored_on: state.stored_on,
        valid_until: state.valid_until,
        expiring: state.expiring,
        expired: state.expired,
        used,
        used_instead,
    })
}

/// The kind of a sign-in with a token: a subscription (GitHub #191).
pub const SIGN_IN_SUBSCRIPTION: &str = "subscription";

/// The capabilities on the wire (GitHub #198).
#[must_use]
pub fn capabilities_to_proto(capabilities: &AgentCapabilities) -> v1::AgentCapabilities {
    let login_flow = match capabilities.login_flow {
        None => v1::AgentLoginFlow::Unspecified,
        Some(LoginFlow::ApiKeyOnly) => v1::AgentLoginFlow::ApiKey,
        Some(LoginFlow::PastedCode) => v1::AgentLoginFlow::PastedCode,
        Some(LoginFlow::DeviceCode) => v1::AgentLoginFlow::DeviceCode,
        Some(LoginFlow::TerminalPrompt) => v1::AgentLoginFlow::TerminalPrompt,
    };
    v1::AgentCapabilities {
        login_flow: login_flow.into(),
        isolated_install: capabilities.isolated_install.is_ok(),
        isolated_install_refused: capabilities
            .isolated_install
            .err()
            .unwrap_or_default()
            .to_owned(),
        own_inference: capabilities.own_inference,
        needs_model_server: capabilities.needs_model_server,
        fullscreen_tui: capabilities.fullscreen_tui,
        docs_url: capabilities.docs_url.to_owned(),
        install_hint: capabilities.install_hint.to_owned(),
        own_key: capabilities.own_key(),
        token_sign_in: capabilities.token_sign_in.is_some(),
    }
}

/// `programs` is where a session finds the programs of this computer
/// ([`crate::agent_install::configured_session_search`]).
fn agent_status(
    paths: &Paths,
    config: &Config,
    lock: &SourceLock,
    in_use: Option<&str>,
    adapter: &dyn AgentAdapter,
    programs: Option<&HostSearch>,
) -> v1::AgentDepot {
    let agent = &adapter.descriptor().known;
    let source = effective_source(agent.id, config, lock);
    let depot = Depot::of(paths, agent.id);
    let need = sign_in_need(config, adapter);
    let mut out = v1::AgentDepot {
        agent: agent.id.to_owned(),
        display_name: agent.display_name.to_owned(),
        source: source.source.as_str().to_owned(),
        origin: source.origin.as_str().to_owned(),
        locked_by: source.locked.map(|locked| locked.by).unwrap_or_default(),
        depot_supported: agent.recipe.is_some(),
        // The running session of this daemon, or any start that holds the
        // depot's reservation, a local `humanitl sandbox run` included.
        in_use: in_use == Some(agent.id) || depot.in_use(),
        uses_model_server: need == SignInNeed::ModelServer,
        uses_stored_key: need == SignInNeed::Key,
        ..v1::AgentDepot::default()
    };
    let mut findings = Vec::new();
    if source.source == AgentSource::Depot && agent.recipe.is_none() {
        findings.push(no_recipe(agent));
    }
    let mut unusable = false;
    let mut installed_anchor = None;
    if depot.exists() || source.source == AgentSource::Depot {
        match depot.installed() {
            Ok(installed) => {
                // Whether it starts at all comes first (GitHub #307).
                findings.extend(programs.and_then(|programs| {
                    node_gate::installed_finding(agent, &depot, &installed.version, programs)
                }));
                out.version = installed.version;
                installed_anchor = Some(installed_anchor_of(agent, &installed.manifest));
                out.signature = installed.manifest.signature;
                out.logged_in = depot.logged_in();
                out.credentials_encrypted = seal::files_sealed(&depot);
                out.last_writeback = depot
                    .last_writeback()
                    .map(|last| format!("{} session {}", last.at, last.session))
                    .unwrap_or_default();
                if agent.recipe.is_some() && misses_sign_in(paths, config, adapter) {
                    findings.push(not_logged_in(agent));
                }
            }
            Err(found) => {
                // Dieselbe Prüfung wie Installation und Update: Ein Depot,
                // das sie nicht besteht, nimmt keinen Lauf an (AGENT_013).
                unusable = found.code != AGENT_008;
                findings.push(found);
            }
        }
        out.size_bytes = depot.size();
        out.versions = depot.versions();
    }
    // Woran die Installation hängt (GitHub #202): die installierte Version,
    // wie ihr Manifest es sagt (auch unbekannt); nur ohne Installation der
    // Weg, den eine Installation jetzt nähme.
    let wanted = config.agents.install(agent.id);
    wanted.as_str().clone_into(&mut out.install_path);
    let anchor = installed_anchor.unwrap_or_else(|| {
        agent
            .recipe
            .and_then(|recipe| recipe.install_path(wanted).ok())
            .and_then(|path| path.anchor())
    });
    out.install_anchor = anchor_to_proto(anchor).into();
    out.credential_writeback = config
        .agents
        .settings(agent.id)
        .is_none_or(|settings| settings.credential_writeback);
    // Nach einem Neustart weiß der Daemon von keinem Lauf mehr; eine
    // Konfiguration, die noch auf der Platte wartet, steht trotzdem da
    // (HUM-521). Ein Lauf aus dem Speicher geht in `with_maintenance` vor.
    out.maintenance = account::pending(paths, agent).map(|changes| {
        let mut run = v1::AgentMaintenance {
            task: MaintenanceTask::Config.as_str().to_owned(),
            state: CONFIRM.to_owned(),
            ..v1::AgentMaintenance::default()
        };
        crate::sandbox::put_config_changes(&mut run, paths, agent.id, &changes);
        run
    });
    out.diagnostics = findings.iter().map(convert::diagnostic_to_proto).collect();
    out.actions = Some(actions_of(&out, agent, depot.exists(), unusable));
    out
}

/// The anchor of an installed version (GitHub #202): the one its manifest
/// records; for a version installed before #202, which has none, what the
/// legacy fields say (a verified signature) or else the anchor of the
/// agent's verified recipe, since before #202 only verified recipes
/// installed. Never the path `agents.<id>.install` would take now; `None`
/// when nothing says.
fn installed_anchor_of(
    agent: &KnownAgent,
    manifest: &humanitl_sandbox::agent::depot::Manifest,
) -> Option<InstallAnchor> {
    if !manifest.anchor.is_empty() {
        return InstallAnchor::parse(&manifest.anchor);
    }
    if manifest.signature == "verified" {
        return Some(InstallAnchor::Signature);
    }
    agent
        .recipe
        .and_then(|recipe| recipe.install)
        .and_then(|install| InstallAnchor::of(&install))
}

/// The anchor of an install on the wire (GitHub #202).
#[must_use]
pub fn anchor_to_proto(anchor: Option<InstallAnchor>) -> v1::AgentInstallAnchor {
    match anchor {
        None => v1::AgentInstallAnchor::Unspecified,
        Some(InstallAnchor::Signature) => v1::AgentInstallAnchor::Signature,
        Some(InstallAnchor::Checksums) => v1::AgentInstallAnchor::Checksums,
        Some(InstallAnchor::ReleaseDigest) => v1::AgentInstallAnchor::ReleaseDigest,
        Some(InstallAnchor::VendorScript) => v1::AgentInstallAnchor::VendorScript,
    }
}

/// The state of a configuration run that waits for its confirmation.
const CONFIRM: &str = "confirm";

/// The state of a configuration run the person discarded (HUM-521).
pub const DISCARDED: &str = "discarded";

/// What a client may offer for one agent (HUM-521), before a running
/// maintenance run is known ([`with_maintenance`] takes back what it
/// blocks). The client decides nothing of it itself.
///
/// Whether a session could start now is not known here either;
/// [`with_startable`] takes the runs back when it could not.
fn actions_of(
    entry: &v1::AgentDepot,
    agent: &KnownAgent,
    exists: bool,
    unusable: bool,
) -> v1::AgentActions {
    // Either path installs (GitHub #202); which one the person chose
    // decides `prepare`, with `AGENT_015` when the chosen one is missing.
    let installs = agent
        .recipe
        .as_ref()
        .is_some_and(|recipe| recipe.install.is_some() || recipe.vendor.is_some());
    let installed = !entry.version.is_empty();
    v1::AgentActions {
        install: installs && !installed && !unusable,
        update: installs && installed,
        login: installed && account::login_declared(agent),
        // A configuration run only where a variable points the agent at
        // the depot's copy (`agy` keeps its configuration in the session,
        // HUM-517).
        config: installed
            && agent.recipe.is_some_and(|recipe| {
                recipe.config_env.is_some() && recipe.config_refused.is_none()
            }),
        config_show: installed,
        remove: exists && !entry.in_use,
        source_host: entry.locked_by.is_empty(),
        // `set_source` nimmt `depot` immer an; ohne Rezept mit AGENT_015.
        source_depot: true,
        // A token of a sign-in adds to it in `adapter_status` (GitHub #191).
        logout: entry.logged_in,
    }
}

/// Takes back every maintenance run when the daemon could not start a
/// session now (HUM-521): another session runs, a start is being claimed,
/// or the daemon has no sandbox service. The run would be refused
/// (`CLI_005`, `IPC_006`).
pub fn with_startable(status: &mut v1::AgentsStatus, startable: bool) {
    if startable {
        return;
    }
    for actions in status
        .agents
        .iter_mut()
        .filter_map(|entry| entry.actions.as_mut())
    {
        actions.install = false;
        actions.update = false;
        actions.login = false;
        actions.config = false;
    }
}

/// One doctor line per agent with the source `depot`: version and login, or
/// what is missing. Behind the line `egress`, or at the end.
///
/// Only an agent of `chosen` (the default agent and those the person picked,
/// GitHub #265) gets `WARN` or `FAIL`. Every other line is `OK`, and its
/// worst finding stays on it as a notice (`Severity::Info`): an agent nobody
/// picked is not a problem of this computer, even where `agents.source`
/// sends every agent to the isolated installation.
pub fn insert_doctor_lines(
    report: &mut v1::DoctorReport,
    paths: &Paths,
    config: &Config,
    lock: &SourceLock,
    chosen: &DoctorAgents,
) {
    let programs = crate::agent_install::configured_session_search(paths, config);
    let registry = AdapterRegistry::builtin();
    let lines: Vec<v1::DoctorCheck> = registry
        .ids()
        .into_iter()
        .filter_map(|id| registry.get(id))
        .filter(|adapter| effective_source(adapter.id(), config, lock).is_depot())
        .map(|adapter| {
            let agent = &adapter.descriptor().known;
            let state = agent_status(paths, config, lock, None, adapter, programs.as_ref());
            let picked = chosen.is_chosen(agent.id);
            let evidence = if state.version.is_empty() {
                format!("{}: not installed in isolation", agent.display_name)
            } else {
                format!(
                    "{} {} installed in isolation, {}",
                    agent.display_name,
                    state.version,
                    if state.logged_in {
                        "logged in"
                    } else if state.uses_model_server {
                        "uses the model server"
                    } else if state.uses_stored_key {
                        "uses a stored access key"
                    } else {
                        "not logged in"
                    }
                )
            };
            let mut worst = state
                .diagnostics
                .iter()
                .max_by_key(|found| found.severity)
                .cloned();
            let status = match &mut worst {
                None => v1::CheckStatus::Ok,
                Some(found) if !picked => {
                    found.severity = v1::Severity::Info.into();
                    v1::CheckStatus::Ok
                }
                Some(found) if found.severity == v1::Severity::Warning as i32 => {
                    v1::CheckStatus::Warn
                }
                Some(_) => v1::CheckStatus::Fail,
            };
            let evidence = if picked || worst.is_none() {
                evidence
            } else {
                format!("{evidence}; not chosen, so nothing to do")
            };
            v1::DoctorCheck {
                id: format!("agent-depot-{}", agent.id),
                status: status.into(),
                evidence,
                diagnostic: worst,
            }
        })
        .collect();
    let at = report
        .checks
        .iter()
        .position(|check| check.id == "egress")
        .map_or(report.checks.len(), |index| index + 1);
    for (offset, line) in lines.into_iter().enumerate() {
        report.checks.insert(at + offset, line);
    }
}

fn known(agent: &str) -> Result<&'static KnownAgent, Diagnostic> {
    humanitl_sandbox::agent::depot::recipe::known(agent).ok_or_else(|| {
        refused(&format!(
            "{agent:?} is no agent of the isolated installation; known: {}",
            known_agents()
                .iter()
                .map(|agent| agent.id)
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })
}

/// The maintenance task an operation asks for, with its wish (HUM-563);
/// `None` for every other operation.
#[must_use]
pub fn maintenance_of(
    op: Option<&v1::agents_request::Op>,
) -> Option<(MaintenanceTask, v1::agents_request::Maintain)> {
    match op {
        Some(v1::agents_request::Op::Install(wish)) => {
            Some((MaintenanceTask::Install, wish.clone()))
        }
        Some(v1::agents_request::Op::Update(wish)) => Some((MaintenanceTask::Update, wish.clone())),
        Some(v1::agents_request::Op::Login(wish)) => Some((MaintenanceTask::Login, wish.clone())),
        Some(v1::agents_request::Op::Config(wish)) => Some((MaintenanceTask::Config, wish.clone())),
        _ => None,
    }
}

/// The version a wish names; `None` for the vendor's current one.
#[must_use]
pub fn wanted_version(version: &str) -> Option<String> {
    let version = version.trim();
    (!version.is_empty()).then(|| version.to_owned())
}

/// `AGENT_015`: `agent` is no agent of the isolated installation; the
/// answer of a cancel for an unknown agent (GitHub #236).
#[must_use]
pub fn not_an_isolated_agent(agent: &str) -> Diagnostic {
    Diagnostic::builder(AGENT_015, Severity::Error)
        .why(format!(
            "{:?} is no agent of the isolated installation",
            agent.trim()
        ))
        .build()
}

/// `IPC_006`: a daemon without a sandbox service runs no maintenance.
#[must_use]
pub fn no_sandbox_service() -> Diagnostic {
    Diagnostic::builder(IPC_006, Severity::Error)
        .why(
            "this background service runs no sandboxes, so it cannot install or update an agent in the isolated installation"
                .to_owned(),
        )
        .build()
}

/// Puts the last refused write-back of each agent into its findings
/// (HUM-520), until the next one is taken over.
pub fn with_writeback_refusals(
    status: &mut v1::AgentsStatus,
    refusals: &std::collections::BTreeMap<String, Diagnostic>,
) {
    for entry in &mut status.agents {
        if let Some(found) = refusals.get(&entry.agent) {
            entry.diagnostics.push(convert::diagnostic_to_proto(found));
        }
    }
}

/// The agent of a decision on a waiting configuration (HUM-520), and
/// whether it was accepted (HUM-521).
#[must_use]
pub fn config_decision_of(op: Option<&v1::agents_request::Op>) -> Option<(String, bool)> {
    match op {
        Some(v1::agents_request::Op::ConfigAccept(wish)) => {
            Some((wish.agent.trim().to_owned(), true))
        }
        Some(v1::agents_request::Op::ConfigDiscard(wish)) => {
            Some((wish.agent.trim().to_owned(), false))
        }
        _ => None,
    }
}

/// Puts the last maintenance run of each agent into its entry (HUM-563).
pub fn with_maintenance(
    status: &mut v1::AgentsStatus,
    runs: &std::collections::BTreeMap<String, v1::AgentMaintenance>,
) {
    for entry in &mut status.agents {
        // A configuration waiting on disk stays visible beside an older run
        // of this daemon that has ended (HUM-521).
        let waiting = entry.maintenance.take_if(|run| run.state == CONFIRM);
        entry.maintenance = match (runs.get(&entry.agent), waiting) {
            // What waits is what the disk holds now, not what this daemon
            // remembers of its run: a consent names exactly this list.
            (Some(run), Some(waiting)) if run.state == CONFIRM => Some(v1::AgentMaintenance {
                config_changes: waiting.config_changes,
                config_proposal: waiting.config_proposal,
                config_dir: waiting.config_dir,
                config_changes_omitted: waiting.config_changes_omitted,
                ..run.clone()
            }),
            // Decided elsewhere, or no longer another configuration.
            (Some(run), None) if run.state == CONFIRM => None,
            (Some(run), None) => Some(run.clone()),
            (Some(run), Some(_)) if run.state == "running" => Some(run.clone()),
            (_, Some(waiting)) => Some(waiting),
            (None, None) => entry.maintenance.take(),
        };
        // One run per agent at a time, and none under a removal (HUM-521).
        let running = entry
            .maintenance
            .as_ref()
            .is_some_and(|run| run.state == "running");
        if let (true, Some(actions)) = (running, entry.actions.as_mut()) {
            actions.install = false;
            actions.update = false;
            actions.login = false;
            actions.config = false;
            actions.remove = false;
        }
    }
}

fn refused(why: &str) -> Diagnostic {
    Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(why.to_owned())
        .build()
}

fn no_recipe(agent: &KnownAgent) -> Diagnostic {
    Diagnostic::builder(AGENT_015, Severity::Warning)
        .why(format!(
            "the source of {} is the copy installed in isolation, and its adapter brings no recipe for the isolated installation yet",
            agent.display_name
        ))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents source {} host",
            agent.id
        )))
        .build()
}

fn not_logged_in(agent: &KnownAgent) -> Diagnostic {
    Diagnostic::builder(AGENT_009, Severity::Warning)
        .why(format!(
            "the isolated installation holds {} and no login for it; the agent asks for one in the session",
            agent.display_name
        ))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents login {}",
            agent.id
        )))
        .build()
}

#[cfg(test)]
mod tests;
