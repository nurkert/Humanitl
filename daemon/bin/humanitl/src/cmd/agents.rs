//! `humanitl agents status|source|remove|install|update|login|logout|cancel|callback|config`
//! (HUM-518, HUM-563, HUM-520, ADR-0023).
//!
//! Ein gRPC-Aufruf je Befehl und sonst nichts (ADR-018): welche Quelle gilt,
//! ob eine Firmenvorgabe sie sperrt, welche Version im Depot liegt und ob eine
//! Sitzung es nutzt, weiß der Daemon. Die Befehle nennen keinen Agenten
//! selbst; sie zeigen, was der Daemon je registriertem Agenten meldet.
//!
//! `install` und `update` starten im Daemon einen Wartungslauf (eine Sandbox
//! ohne Projekt), hängen dieses Terminal an dessen Terminal und fragen nach
//! dem Ende, was der Daemon übernommen hat. Auch das ist kein Fachwissen des
//! Clients: Version, Hosts und Prüfung kennt nur der Daemon.
//!
//! `login` und `config` (HUM-520) sind Wartungsläufe derselben Art. Welche
//! URL einer Anmeldung sich öffnen lässt, sagt der Daemon (`openable`); die
//! CLI öffnet nur mit `--open` und nur eine solche. Welche Schlüssel einer
//! Konfiguration Befehle ausführen, sagt ebenfalls der Daemon; die CLI hebt
//! sie hervor und fragt vor der Übernahme.

use std::io::{BufRead as _, IsTerminal as _};
use std::time::{Duration, Instant};

use humanitl_config::Env;
use humanitl_config::is_loader_key;
use humanitl_config::system_tool::{NoTool, find_tool, system_folders};
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_ipc::v1;
use serde_json::json;

use crate::cli::{AgentKeyCmd, AgentsCmd};
use crate::cmd::attach::{Ending, attach_sandbox, resolve_keys};
use crate::cmd::{Context, EXIT_OK, Failure, from_proto, status_diagnostic};
// `running`, solange der Lauf geht, und `done` nach der Übernahme
// (`AgentMaintenance.state`); dieselben Wörter liest `humanitl setup`.
use crate::tui::setup::plan::{DONE, RUNNING};

/// Wie oft nach dem Ende des Laufs nach seinem Ergebnis gefragt wird.
const OUTCOME_POLL: Duration = Duration::from_millis(250);

/// Wie lange höchstens auf das Ergebnis gewartet wird: Die Übernahme prüft
/// und kopiert bis zu 2 GiB.
const OUTCOME_WAIT: Duration = Duration::from_secs(600);

/// `confirm`: ein Konfigurationslauf wartet auf die Bestätigung (HUM-520).
const CONFIRM: &str = "confirm";

/// `cancelled`: ein Mensch hat den Lauf abgebrochen (GitHub #236).
const CANCELLED: &str = "cancelled";

/// Führt `humanitl agents <cmd>` aus.
///
/// # Errors
///
/// `DAEMON_001`, wenn kein Daemon antwortet; der Befund des Daemons, wenn er
/// ablehnt (`AGENT_010` unter einer Sperre, `AGENT_018` für ein Depot in
/// Gebrauch); `CLI_004`, wenn `remove` ohne Terminal und ohne `--yes` nicht
/// fragen kann oder die Antwort nicht ja war.
pub async fn run(ctx: &Context, cmd: &AgentsCmd) -> Result<u8, Failure> {
    let (op, only) = match cmd {
        AgentsCmd::Status { agent, check } => (
            v1::agents_request::Op::Status(v1::agents_request::Status {
                check_versions: *check,
                // Mit einem Agenten fragt `--check` nur dessen Anbieter.
                agent: agent.clone().unwrap_or_default(),
            }),
            agent.clone(),
        ),
        AgentsCmd::Source { agent, source } => (
            v1::agents_request::Op::SetSource(v1::agents_request::SetSource {
                agent: agent.clone(),
                source: source.clone(),
            }),
            Some(agent.clone()),
        ),
        AgentsCmd::Install {
            agent,
            version,
            yes,
        } => {
            return maintain(ctx, Task::Install, agent, version.as_deref(), *yes).await;
        }
        AgentsCmd::Update {
            agent,
            version,
            yes,
        } => {
            return maintain(ctx, Task::Update, agent, version.as_deref(), *yes).await;
        }
        AgentsCmd::Login { agent, open, yes } => {
            return maintain(ctx, Task::Login { open: *open }, agent, None, *yes).await;
        }
        AgentsCmd::Callback { agent, url } => return callback(ctx, agent, url).await,
        AgentsCmd::Logout { agent } => return logout(ctx, agent).await,
        AgentsCmd::Cancel { agent } => return cancel(ctx, agent).await,
        AgentsCmd::Key { cmd } => return key(ctx, cmd).await,
        AgentsCmd::Config {
            agent,
            show,
            accept,
            discard,
            yes,
        } => {
            if *show {
                return show_config(ctx, agent).await;
            }
            if *accept || *discard {
                return if *accept {
                    accept_waiting(ctx, agent, *yes).await
                } else {
                    decide_config(ctx, agent, None).await
                };
            }
            return maintain(ctx, Task::Config, agent, None, *yes).await;
        }
        AgentsCmd::Remove { agent, yes } => {
            if !yes {
                confirm(ctx, agent)?;
            }
            (
                v1::agents_request::Op::Remove(v1::agents_request::Remove {
                    agent: agent.clone(),
                }),
                Some(agent.clone()),
            )
        }
    };
    let mut client = ctx.connect().await?;
    let status = client
        .agents(v1::AgentsRequest { op: Some(op) })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?
        .into_inner();
    let shown: Vec<&v1::AgentDepot> = status
        .agents
        .iter()
        .filter(|entry| only.as_deref().is_none_or(|agent| entry.agent == agent))
        .collect();
    if let Some(agent) = only.as_deref()
        && shown.is_empty()
    {
        return Err(Failure::new(
            Diagnostic::builder(codes::CONFIG_003, Severity::Error)
                .why(format!(
                    "{agent:?} is no agent Humanitl can install in isolation"
                ))
                .fix(FixAction::CopyCommand("humanitl agents status".to_owned()))
                .build(),
        ));
    }
    print(ctx, &shown, status.encryption.as_ref());
    Ok(EXIT_OK)
}

/// Die erste Minor des Vertrags, die `AgentsRequest.logout` kennt
/// (GitHub #191).
pub const LOGOUT_MINOR: u32 = 69;

/// Die erste Minor des Vertrags, die der Liste eines Konfigurationslaufs ein
/// Kennzeichen gibt und sagt, welche Dateien niemand geprüft hat.
pub const CONFIG_LIST_MINOR: u32 = 80;

/// `humanitl agents logout <agent>` (GitHub #191): entfernt die
/// gespeicherte Anmeldung, das Token einer Anmeldung mit Abo und die
/// Zugangsdatei des Depots. Nur gegen einen Dienst ab 1.69; ein älterer
/// kennt die Operation nicht.
async fn logout(ctx: &Context, agent: &str) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    need_minor(
        &mut client,
        LOGOUT_MINOR,
        "removing a sign-in",
        "nothing was removed",
    )
    .await?;
    crate::cmd::llm::keyring_may_ask(ctx);
    let status = client
        .agents(v1::AgentsRequest {
            op: Some(v1::agents_request::Op::Logout(v1::agents_request::Agent {
                agent: agent.trim().to_owned(),
                ..v1::agents_request::Agent::default()
            })),
        })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?
        .into_inner();
    let shown: Vec<&v1::AgentDepot> = status
        .agents
        .iter()
        .filter(|entry| entry.agent == agent.trim())
        .collect();
    if !ctx.render.is_json() {
        ctx.render.line(&format!(
            "{agent}: no sign-in stored; the next session starts without one"
        ));
    }
    print(ctx, &shown, None);
    Ok(EXIT_OK)
}

/// Lehnt einen Dienst ab, dessen Vertrag älter ist als `minor`: Er kennt
/// die Operation nicht, die `doing` nennt. `nothing` sagt, was dann gilt.
async fn need_minor(
    client: &mut humanitl_ipc::client::Client,
    minor: u32,
    doing: &str,
    nothing: &str,
) -> Result<(), Failure> {
    let info = client
        .get_info(())
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "GetInfo")))?
        .into_inner();
    crate::cmd::daemon::check_proto(&info)?;
    if info.proto_minor >= minor {
        return Ok(());
    }
    Err(Failure::new(
        Diagnostic::builder(codes::CLI_004, Severity::Error)
            .why(format!(
                "the background service speaks contract 1.{}, and {doing} needs 1.{minor}; \
                 {nothing}. Restart the background service after the update",
                info.proto_minor
            ))
            .fix(FixAction::CopyCommand(
                humanitl_core::diagnostics::RESTART_DAEMON_COMMAND.to_owned(),
            ))
            .build(),
    ))
}

/// Die erste Minor des Vertrags, die `AgentsRequest.cancel` kennt
/// (GitHub #236).
pub const CANCEL_MINOR: u32 = 71;

/// `humanitl agents cancel <agent>` (GitHub #236): bricht den laufenden
/// Wartungslauf eines Agenten ab. Seine Sandbox endet, nichts wird
/// übernommen; ohne laufenden Lauf ändert sich nichts, und der Befehl endet
/// ohne Befund. Nur gegen einen Dienst ab 1.71.
async fn cancel(ctx: &Context, agent: &str) -> Result<u8, Failure> {
    let agent = agent.trim();
    let mut client = ctx.connect().await?;
    need_minor(
        &mut client,
        CANCEL_MINOR,
        "cancelling a run",
        "nothing was cancelled",
    )
    .await?;
    let status = client
        .agents(v1::AgentsRequest {
            op: Some(v1::agents_request::Op::Cancel(v1::agents_request::Agent {
                agent: agent.to_owned(),
                ..v1::agents_request::Agent::default()
            })),
        })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?
        .into_inner();
    let run = status
        .agents
        .iter()
        .find(|entry| entry.agent == agent)
        .and_then(|entry| entry.maintenance.as_ref());
    let state = run.map_or("", |run| run.state.as_str());
    if ctx.render.is_json() {
        ctx.render.value(&json!({
            "agent": agent,
            "task": run.map_or("", |run| run.task.as_str()),
            "state": state,
        }));
    } else {
        ctx.render.line(&cancel_line(agent, run));
    }
    Ok(EXIT_OK)
}

/// Die Zeile nach `humanitl agents cancel` (GitHub #236).
fn cancel_line(agent: &str, run: Option<&v1::AgentMaintenance>) -> String {
    match run {
        Some(run) if run.state == CANCELLED => format!(
            "{agent}: the {} run was cancelled; nothing was taken over, and its isolated \
             installation stays as it was",
            run.task
        ),
        Some(run) if run.state == RUNNING => format!(
            "{agent}: the {} run is still ending; humanitl agents status {agent} shows when it \
             has",
            run.task
        ),
        Some(run) if !run.state.is_empty() => format!(
            "{agent}: the {} run had ended already ({}); nothing was cancelled",
            run.task, run.state
        ),
        _ => format!("{agent}: no run goes; nothing was cancelled"),
    }
}

/// Die erste Minor des Vertrags, die `LlmKeyRequest.agent` kennt
/// (GitHub #199).
pub const AGENT_KEY_MINOR: u32 = 66;

/// `CLI_004` für einen Dienst, der den eigenen Schlüssel eines Agenten
/// nicht kennt: Er nähme den Auftrag als einen für den gemeinsamen
/// Schlüssel.
fn refuse_before_agent_keys(minor: u32) -> Result<(), Diagnostic> {
    if minor >= AGENT_KEY_MINOR {
        return Ok(());
    }
    Err(Diagnostic::builder(codes::CLI_004, Severity::Error)
        .why(format!(
            "the background service speaks contract 1.{minor}, and an agent's own key needs \
             1.{AGENT_KEY_MINOR}; an older service would take the request for the shared key \
             llm.api_key_ref, so nothing was sent. Restart the background service after the \
             update"
        ))
        .fix(FixAction::CopyCommand(
            humanitl_core::diagnostics::RESTART_DAEMON_COMMAND.to_owned(),
        ))
        .build())
}

/// Die Eingabe von `agents key set`.
pub(crate) const AGENT_KEY: crate::cmd::llm::SecretPrompt = crate::cmd::llm::SecretPrompt {
    what: "access key",
    fix: "printf '%s' \"$KEY\" | humanitl agents key set AGENT",
};

/// `agents key status|set|remove` (GitHub #199): der eigene Schlüssel eines
/// Agenten über `LlmKey` mit `agent`.
///
/// Der Schlüssel kommt nur über `stdin` herein, nie über die Kommandozeile:
/// `argv` steht in `/proc/<pid>/cmdline` für jeden Prozess desselben Nutzers
/// und in der Historie der Shell. Keine Antwort des Daemons trägt den
/// Schlüssel, also auch keine Ausgabe dieses Befehls.
async fn key(ctx: &Context, cmd: &AgentKeyCmd) -> Result<u8, Failure> {
    let (agent, op) = match cmd {
        AgentKeyCmd::Status { agent } => (
            agent,
            v1::llm_key_request::Op::Status(v1::llm_key_request::Status {}),
        ),
        AgentKeyCmd::Set { agent } => {
            let Some(key) = crate::cmd::llm::read_key_interruptible(&AGENT_KEY)
                .await
                .map_err(Failure::new)?
            else {
                return Ok(crate::cmd::llm::EXIT_INTERRUPTED);
            };
            crate::cmd::llm::keyring_may_ask(ctx);
            (
                agent,
                v1::llm_key_request::Op::Set(v1::llm_key_request::Set { key }),
            )
        }
        AgentKeyCmd::Remove { agent } => {
            crate::cmd::llm::keyring_may_ask(ctx);
            (
                agent,
                v1::llm_key_request::Op::Remove(v1::llm_key_request::Remove {}),
            )
        }
    };
    let mut client = ctx.connect().await?;
    // Ein Dienst vor 1.66 kennt `agent` nicht, überginge das Feld und nähme
    // den Auftrag als einen für `llm.api_key_ref`: `set` überschriebe den
    // gemeinsamen Schlüssel, `remove` löschte ihn. Darum nie ohne die Minor.
    let info = client
        .get_info(())
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "GetInfo")))?
        .into_inner();
    crate::cmd::daemon::check_proto(&info)?;
    refuse_before_agent_keys(info.proto_minor).map_err(Failure::new)?;
    let status = agent_key(&mut client, agent, op).await?;
    let store = crate::cmd::llm::store_name(status.store, &status.key_ref);
    if ctx.render.is_json() {
        ctx.render.value(&serde_json::json!({
            "agent": agent,
            "set": status.set,
            "store": store,
            "key_ref": status.key_ref,
            "diagnostics": status
                .diagnostics
                .iter()
                .filter_map(crate::cmd::from_proto)
                .map(|diagnostic| crate::render::diagnostic_json(&diagnostic))
                .collect::<Vec<serde_json::Value>>(),
        }));
        return Ok(EXIT_OK);
    }
    if crate::tui::keyring::keyring_locked(&status) {
        ctx.render.line(&format!(
            "own access key of {agent}: stored, keyring locked ({}, {store})",
            status.key_ref
        ));
    } else if status.set {
        ctx.render.line(&format!(
            "own access key of {agent}: set ({}, {store})",
            status.key_ref
        ));
    } else if crate::tui::keyring::keyring_silent(&status.key_ref, &status.diagnostics) {
        ctx.render.line(&format!(
            "own access key of {agent}: not known, the keyring did not answer in time"
        ));
    } else {
        ctx.render.line(&format!(
            "own access key of {agent}: not set; a session of {agent} takes llm.api_key_ref"
        ));
    }
    for wire in &status.diagnostics {
        if let Some(diagnostic) = crate::cmd::from_proto(wire) {
            ctx.render
                .note(crate::render::diagnostic_block(&diagnostic).trim_end());
        }
    }
    Ok(EXIT_OK)
}

/// `LlmKey` mit `agent`: der eigene Schlüssel eines Agenten. Die Minor des
/// Dienstes prüft der Aufrufer vorher ([`AGENT_KEY_MINOR`]).
///
/// # Errors
///
/// Der Befund des Dienstes.
pub(crate) async fn agent_key(
    client: &mut humanitl_ipc::client::Client,
    agent: &str,
    op: v1::llm_key_request::Op,
) -> Result<v1::LlmKeyStatus, Failure> {
    client
        .llm_key(v1::LlmKeyRequest {
            op: Some(op),
            agent: agent.trim().to_owned(),
            ..v1::LlmKeyRequest::default()
        })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "LlmKey")))
        .map(tonic::Response::into_inner)
}

/// Speichert `key` als eigenen Schlüssel von `agent`, wie `humanitl agents
/// key set` und das Angebot von `go` (GitHub #242). Der Schlüssel wandert
/// ohne Kopie in die Anfrage.
///
/// # Errors
///
/// Der Befund des Dienstes.
pub(crate) async fn store_agent_key(
    client: &mut humanitl_ipc::client::Client,
    agent: &str,
    key: String,
) -> Result<v1::LlmKeyStatus, Failure> {
    agent_key(
        client,
        agent,
        v1::llm_key_request::Op::Set(v1::llm_key_request::Set { key }),
    )
    .await
}

/// Installation, Update, Anmeldung oder Konfigurationslauf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Task {
    Install,
    Update,
    /// `open`: die erste URL zu einem Anmeldehost des Adapters öffnen.
    Login {
        open: bool,
    },
    Config,
}

impl Task {
    const fn word(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Update => "update",
            Self::Login { .. } => "login",
            Self::Config => "config",
        }
    }

    /// Die Frage vor dem Lauf.
    fn question(self, agent: &str) -> String {
        match self {
            Self::Install | Self::Update => format!(
                "{} {agent} in isolation? It runs in a sandbox without your project; only the \
                 vendor's hosts pass without a hold, and nothing downloaded runs on this machine. \
                 [y/N] ",
                if self == Self::Install {
                    "Install"
                } else {
                    "Update"
                }
            ),
            Self::Login { .. } => format!(
                "Log {agent} in? Its program installed in isolation runs in a sandbox without your \
                 project; only its login hosts pass without a hold, and only its checked \
                 credential file goes back into the isolated installation, or the token of a \
                 subscription sign-in into the keyring, masked in the terminal. [y/N] "
            ),
            Self::Config => format!(
                "Run {agent} on a copy of its configuration? It runs in a sandbox without your \
                 project; afterwards you see every changed file and decide whether it is taken \
                 over. [y/N] "
            ),
        }
    }
}

/// `humanitl agents install|update`: startet den Lauf, hängt sich an sein
/// Terminal und meldet, was übernommen wurde.
async fn maintain(
    ctx: &Context,
    task: Task,
    agent: &str,
    version: Option<&str>,
    yes: bool,
) -> Result<u8, Failure> {
    if !yes {
        ask(
            ctx,
            &task.question(agent),
            &format!("humanitl agents {} {agent} --yes", task.word()),
            &format!(
                "nothing was started; the answer was not yes, so the isolated installation of \
                 {agent} stays"
            ),
        )?;
    }
    // Vor der Verbindung: Ein unlesbares Präfix soll nicht erst nach dem
    // Start des Laufs auffallen.
    let keys = resolve_keys(ctx, None)?;
    // Ebenso vorher: Sobald der Lauf am Terminal hängt, gehört es ihm.
    let browser = match task {
        Task::Login { open: true } => opener(&ctx.env)
            .map_err(|none| {
                ctx.render.note(&format!(
                    "no browser opens: {none}. Open the address the login shows yourself"
                ));
            })
            .ok(),
        _ => None,
    };
    if matches!(task, Task::Login { .. }) {
        crate::cmd::llm::keyring_may_ask(ctx);
    }
    let started = start(ctx, task, agent, version).await?;
    if started.state == RUNNING && !started.sandbox_id.is_empty() {
        let opener = match browser {
            Some(browser) => Some(tokio::spawn(open_login_url(
                ctx.connect().await?,
                agent.to_owned(),
                started.sandbox_id.clone(),
                browser,
            ))),
            None => None,
        };
        let finished = attended(ctx, agent, &started, keys).await;
        if let Some(opener) = opener {
            opener.abort();
        }
        return match finished? {
            Attended::Ended(outcome) => finish(ctx, task, agent, &outcome, yes).await,
            Attended::Detached => Ok(EXIT_OK),
            Attended::Signal(number) => Ok(128_u8.saturating_add(number)),
        };
    }
    finish(ctx, task, agent, &started, yes).await
}

/// Startet den Lauf im Daemon und gibt seinen ersten Stand zurück.
async fn start(
    ctx: &Context,
    task: Task,
    agent: &str,
    version: Option<&str>,
) -> Result<v1::AgentMaintenance, Failure> {
    let wish = v1::agents_request::Maintain {
        agent: agent.to_owned(),
        version: version.unwrap_or_default().to_owned(),
    };
    let op = match task {
        Task::Install => v1::agents_request::Op::Install(wish),
        Task::Update => v1::agents_request::Op::Update(wish),
        Task::Login { .. } => v1::agents_request::Op::Login(wish),
        Task::Config => v1::agents_request::Op::Config(wish),
    };
    let mut client = ctx.connect().await?;
    let status = client
        .agents(v1::AgentsRequest { op: Some(op) })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?
        .into_inner();
    maintenance_of(&status, agent)
}

/// Die Anmeldung von `agent` für `humanitl setup` (GitHub #240): derselbe
/// Lauf wie `humanitl agents login <agent> --yes`, an diesem Terminal, ohne
/// Browser. Gefragt wurde schon im Bildschirm der Einrichtung.
///
/// # Errors
///
/// Wie `humanitl agents login`.
pub(crate) async fn login_attended(ctx: &Context, agent: &str) -> Result<u8, Failure> {
    maintain(ctx, Task::Login { open: false }, agent, None, true).await
}

/// Installiert `agent` in Isolation ohne Terminal für `humanitl setup
/// --json` und ohne Terminal (GitHub #240): startet den Lauf und fragt alle
/// `poll` nach seinem Ende, wie `humanitl agents install --json`.
///
/// # Errors
///
/// Der Befund des Daemons, wenn er den Lauf nicht startet oder kein
/// Ergebnis nennt.
pub(crate) async fn install_and_wait(
    ctx: &Context,
    agent: &str,
    poll: Duration,
) -> Result<v1::AgentMaintenance, Failure> {
    let started = start(ctx, Task::Install, agent, None).await?;
    if started.state == RUNNING && !started.sandbox_id.is_empty() {
        return wait_for_outcome_every(ctx, agent, &started.sandbox_id, poll).await;
    }
    Ok(started)
}

/// Wie ein Lauf am Terminal ausging.
enum Attended {
    /// Er ist vorbei, mit diesem Ergebnis.
    Ended(Box<v1::AgentMaintenance>),
    /// Der Mensch hat sich abgehängt; der Lauf geht weiter.
    Detached,
    /// Ein Signal beendete das Anhängen.
    Signal(u8),
}

/// Hängt sich an das Terminal des Laufs und wartet auf sein Ergebnis.
async fn attended(
    ctx: &Context,
    agent: &str,
    started: &v1::AgentMaintenance,
    keys: crate::prefix::Keys,
) -> Result<Attended, Failure> {
    if !ctx.render.is_json() {
        match attach_or_outcome(ctx, agent, &started.sandbox_id, keys).await? {
            Attached::Ended(outcome) => return Ok(Attended::Ended(outcome)),
            Attached::Terminal(Ending::Stream(_)) => {}
            Attached::Terminal(Ending::Detached) => {
                ctx.render.note(&format!(
                    "The maintenance run keeps going in the background. Its result: humanitl agents \
                     status {agent}"
                ));
                return Ok(Attended::Detached);
            }
            Attached::Terminal(Ending::Signal(number)) => {
                return Ok(Attended::Signal(number));
            }
        }
    }
    let outcome = wait_for_outcome(ctx, agent, &started.sandbox_id).await?;
    Ok(Attended::Ended(Box::new(outcome)))
}

/// Nach dem Lauf: das Ergebnis, und für einen Konfigurationslauf mit
/// Änderungen die Frage, ob sie übernommen werden.
async fn finish(
    ctx: &Context,
    task: Task,
    agent: &str,
    outcome: &v1::AgentMaintenance,
    yes: bool,
) -> Result<u8, Failure> {
    if task == Task::Config && outcome.state == CONFIRM {
        if !(ctx.render.is_json() && yes) {
            print_waiting(ctx, agent, outcome);
        }
        if ctx.render.is_json() && !yes {
            return Ok(EXIT_OK);
        }
        if of_earlier_service(outcome) {
            need_config_list(ctx, "nothing was taken over, and the changes still wait").await?;
        }
        let take = yes
            || hides_commands(outcome)
            || answered_yes(&format!(
                "Take these changes into the configuration of {agent}? Any other answer than yes \
                 discards them. [y/N] "
            ));
        return decide_config(ctx, agent, take.then_some(outcome)).await;
    }
    report(ctx, agent, outcome)
}

/// Der Lauf von `agent`, dessen Änderungen auf eine Entscheidung warten.
async fn waiting_run(ctx: &Context, agent: &str) -> Result<Option<v1::AgentMaintenance>, Failure> {
    let mut client = ctx.connect().await?;
    let status = client
        .agents(v1::AgentsRequest {
            op: Some(v1::agents_request::Op::Status(
                v1::agents_request::Status::default(),
            )),
        })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?
        .into_inner();
    Ok(waiting_of(&status, agent).cloned())
}

/// Der wartende Lauf von `agent` in einer Antwort.
fn waiting_of<'a>(status: &'a v1::AgentsStatus, agent: &str) -> Option<&'a v1::AgentMaintenance> {
    let entry = status.agents.iter().find(|entry| entry.agent == agent)?;
    entry
        .maintenance
        .as_ref()
        .filter(|run| run.state == CONFIRM)
}

/// `humanitl agents config <id> --accept`: zeigt, was wartet, und fragt; mit
/// `--yes` ohne Frage. Übernommen wird nie, was nicht dastand.
async fn accept_waiting(ctx: &Context, agent: &str, yes: bool) -> Result<u8, Failure> {
    let Some(waiting) = waiting_run(ctx, agent).await? else {
        // Nichts wartet: Der Dienst sagt es mit seinem Befund. Ein älterer
        // nähme auch an, was erst jetzt dazukam und niemand sah.
        need_config_list(ctx, "nothing was taken over").await?;
        let nothing = v1::AgentMaintenance::default();
        return decide_config(ctx, agent, Some(&nothing)).await;
    };
    if !(ctx.render.is_json() && yes) {
        print_waiting(ctx, agent, &waiting);
    }
    if of_earlier_service(&waiting) {
        need_config_list(ctx, "nothing was taken over, and the changes still wait").await?;
    }
    if !yes && !hides_commands(&waiting) {
        ask_or(
            ctx,
            &format!("Take these changes into the configuration of {agent}? [y/N] "),
            "the waiting changes are taken over only after a yes to this list, and there is no \
             terminal to ask on",
            &format!("humanitl agents config {agent} --accept --yes"),
            "nothing was taken over; the changes still wait",
        )?;
    }
    decide_config(ctx, agent, Some(&waiting)).await
}

/// Ob der Liste Schlüssel fehlen, die Befehle ausführen, mit ihrer Datei oder
/// in einer gezeigten. Der Dienst lehnt eine Zustimmung dazu ab; gefragt wird
/// deshalb nicht erst.
fn hides_commands(run: &v1::AgentMaintenance) -> bool {
    omitted_of(run.config_changes_omitted.as_ref()).command_files > 0
        || run
            .config_changes
            .iter()
            .any(|file| file.command_keys_omitted > 0)
}

/// Ob die wartenden Änderungen von einem Dienst vor [`CONFIG_LIST_MINOR`]
/// kommen: Er gibt der Liste kein Kennzeichen, an dem eine Zustimmung hängt.
fn of_earlier_service(run: &v1::AgentMaintenance) -> bool {
    run.config_proposal.is_empty()
}

/// Lehnt eine Übernahme gegen einen Dienst vor [`CONFIG_LIST_MINOR`] ab;
/// `nothing` sagt, was dann gilt.
async fn need_config_list(ctx: &Context, nothing: &str) -> Result<(), Failure> {
    let mut client = ctx.connect().await?;
    need_minor(
        &mut client,
        CONFIG_LIST_MINOR,
        "taking over a changed configuration",
        nothing,
    )
    .await
}

/// Die Zeile zu einer Liste, die ein Dienst vor [`CONFIG_LIST_MINOR`] schickt.
const EARLIER_LIST: &str = "The background service still runs an earlier version, so this list \
                            does not say which files were checked for keys that run commands.";

/// Wie es mit wartenden Änderungen eines solchen Dienstes weitergeht.
fn earlier_decide_line(agent: &str) -> String {
    format!(
        "They can be taken over after a restart of the background service: `{}`. Drop them with \
         `humanitl agents config {agent} --discard`.",
        humanitl_core::diagnostics::RESTART_DAEMON_COMMAND
    )
}

/// Was eine Liste auslässt; nichts ohne Angabe.
fn omitted_of(omitted: Option<&v1::AgentConfigOmitted>) -> v1::AgentConfigOmitted {
    omitted.copied().unwrap_or_default()
}

/// Entscheidet über einen wartenden Konfigurationslauf: `shown` ist der, der
/// übernommen wird, so wie der Mensch ihn sah; ohne ihn wird verworfen.
///
/// Die Zustimmung nennt die gezeigte Liste. Warten inzwischen andere
/// Änderungen, lehnt der Dienst ab, und die neue Liste steht hier. Mit
/// `--json` ist die Antwort ein Dokument: die Liste und was mit ihr geschah,
/// oder der Befund der Ablehnung.
async fn decide_config(
    ctx: &Context,
    agent: &str,
    shown: Option<&v1::AgentMaintenance>,
) -> Result<u8, Failure> {
    let wish = v1::agents_request::Agent {
        agent: agent.to_owned(),
        config_proposal: shown.map_or_else(String::new, |run| run.config_proposal.clone()),
    };
    let op = if shown.is_some() {
        v1::agents_request::Op::ConfigAccept(wish)
    } else {
        v1::agents_request::Op::ConfigDiscard(wish)
    };
    let mut client = ctx.connect().await?;
    if let Err(status) = client.agents(v1::AgentsRequest { op: Some(op) }).await {
        let failure = Failure::new(status_diagnostic(&status, "Agents"));
        if let Some(shown) = shown
            && !ctx.render.is_json()
            && let Ok(Some(now)) = waiting_run(ctx, agent).await
            && now.config_proposal != shown.config_proposal
        {
            print_waiting(ctx, agent, &now);
        }
        return Err(failure);
    }
    if ctx.render.is_json() {
        ctx.render
            .value(&decided_json(agent, shown.is_some(), shown));
    } else if shown.is_some() {
        ctx.render.line(&format!(
            "{agent}: the changed configuration is in its isolated installation now"
        ));
    } else {
        ctx.render.line(&format!(
            "{agent}: the changes were discarded; the configuration stays as it was"
        ));
    }
    Ok(EXIT_OK)
}

/// Eine getroffene Entscheidung als JSON, mit der Liste, um die es ging.
fn decided_json(
    agent: &str,
    accepted: bool,
    run: Option<&v1::AgentMaintenance>,
) -> serde_json::Value {
    let mut value = run.map_or_else(|| json!({}), waiting_json);
    value["agent"] = json!(agent);
    value["accepted"] = json!(accepted);
    value
}

/// `humanitl agents config <id> --show`.
async fn show_config(ctx: &Context, agent: &str) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    let info = client
        .get_info(())
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "GetInfo")))?
        .into_inner();
    crate::cmd::daemon::check_proto(&info)?;
    let earlier = info.proto_minor < CONFIG_LIST_MINOR;
    let status = client
        .agents(v1::AgentsRequest {
            op: Some(v1::agents_request::Op::ConfigShow(
                v1::agents_request::Agent {
                    agent: agent.to_owned(),
                    ..v1::agents_request::Agent::default()
                },
            )),
        })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?
        .into_inner();
    let entry = status.agents.iter().find(|entry| entry.agent == agent);
    let files = entry.map_or(&[][..], |entry| &entry.config_files[..]);
    let omitted = omitted_of(entry.and_then(|entry| entry.config_files_omitted.as_ref()));
    let waiting = waiting_of(&status, agent);
    if ctx.render.is_json() {
        ctx.render.value(&json!({
            "agent": agent,
            "files": files_json(files),
            "files_omitted": omitted_json(omitted),
            "earlier_service": earlier,
            "waiting": waiting.map(waiting_json),
        }));
        return Ok(EXIT_OK);
    }
    if files.is_empty() {
        ctx.render.line(&format!("{agent}: no configuration file"));
    }
    let view = View {
        shown: true,
        earlier,
    };
    for line in files.iter().flat_map(|file| change_lines(file, view)) {
        ctx.render.line(&line);
    }
    if earlier && !files.is_empty() {
        ctx.render.line(EARLIER_LIST);
        if waiting.is_none() {
            ctx.render.line(&format!(
                "Restart it to see that: `{}`",
                humanitl_core::diagnostics::RESTART_DAEMON_COMMAND
            ));
        }
    }
    if let Some(line) = too_many_line(files, omitted) {
        ctx.render.line(&line);
    }
    if let Some(run) = waiting {
        ctx.render.line("");
        ctx.render.line("Changes that wait for your decision:");
        print_waiting(ctx, agent, run);
        ctx.render.line(&if of_earlier_service(run) {
            earlier_decide_line(agent)
        } else {
            decide_line(agent)
        });
    }
    Ok(EXIT_OK)
}

/// Die Dateien einer Liste als JSON.
fn files_json(files: &[v1::AgentConfigChange]) -> Vec<serde_json::Value> {
    files
        .iter()
        .map(|change| {
            json!({
                "path": change.path,
                "change": change.change,
                "keys": change.keys,
                "command_keys": change.command_keys,
                "keys_omitted": change.keys_omitted,
                "command_keys_omitted": change.command_keys_omitted,
                "unchecked": change.unchecked,
            })
        })
        .collect()
}

/// Was eine Liste auslässt, als JSON.
fn omitted_json(omitted: v1::AgentConfigOmitted) -> serde_json::Value {
    json!({
        "files": omitted.files,
        "command_files": omitted.command_files,
        "command_keys": omitted.command_keys,
        "unchecked": omitted.unchecked,
    })
}

/// Was wartet, als JSON: die Liste, ihr Kennzeichen und der Ordner.
fn waiting_json(run: &v1::AgentMaintenance) -> serde_json::Value {
    json!({
        "files": files_json(&run.config_changes),
        "files_omitted": omitted_json(omitted_of(run.config_changes_omitted.as_ref())),
        "directory": run.config_dir,
        "proposal": run.config_proposal,
        "earlier_service": of_earlier_service(run),
    })
}

/// Druckt, was wartet: jede Datei mit ihren Schlüsseln, darunter, direkt
/// über der Frage, die Zusammenfassung.
fn print_waiting(ctx: &Context, agent: &str, run: &v1::AgentMaintenance) {
    if ctx.render.is_json() {
        let mut value = waiting_json(run);
        value["agent"] = json!(agent);
        ctx.render.value(&value);
        return;
    }
    for line in waiting_lines(run) {
        ctx.render.line(&line);
    }
}

/// Die Zeilen von [`print_waiting`].
fn waiting_lines(run: &v1::AgentMaintenance) -> Vec<String> {
    let files = &run.config_changes;
    let view = View {
        shown: false,
        earlier: of_earlier_service(run),
    };
    let mut lines: Vec<String> = files
        .iter()
        .flat_map(|change| change_lines(change, view))
        .collect();
    lines.push(String::new());
    let omitted = omitted_of(run.config_changes_omitted.as_ref());
    lines.push(if view.earlier {
        EARLIER_LIST.to_owned()
    } else {
        summary_line(files, omitted)
    });
    lines.extend(too_many_line(files, omitted));
    if !run.config_dir.is_empty() {
        lines.push(format!("The changed files wait in {}", run.config_dir));
    }
    lines
}

/// Wie viele Schlüssel mit Befehlen in welchen Dateien stehen und wie viele
/// Dateien niemand geprüft hat. Bei einer langen Liste steht der Anfang, der
/// zählt, sonst über dem Bildschirm. Was die Liste auslässt (`omitted`), ist
/// mitgezählt.
fn summary_line(files: &[v1::AgentConfigChange], omitted: v1::AgentConfigOmitted) -> String {
    /// So viele Dateien nennt die Zeile mit Namen.
    const NAMED: usize = 5;
    let marked: Vec<&v1::AgentConfigChange> = files
        .iter()
        .filter(|file| !file.command_keys.is_empty() || file.command_keys_omitted > 0)
        .collect();
    let shown: usize = marked
        .iter()
        .map(|file| file.command_keys.len() + file.command_keys_omitted as usize)
        .sum();
    let keys = shown + omitted.command_keys as usize;
    let found = if keys == 0 {
        "No changed key was recognised as running commands".to_owned()
    } else {
        let mut names: Vec<&str> = marked.iter().map(|file| file.path.as_str()).collect();
        let more = names.len().saturating_sub(NAMED) + omitted.command_files as usize;
        names.truncate(NAMED);
        let more = match (more, names.is_empty()) {
            (0, _) => String::new(),
            (more, true) => counted(more, "file"),
            (more, false) => format!(" and {}", counted(more, "more file")),
        };
        format!(
            "{keys} changed key{} that run{} commands, in {}{more}",
            if keys == 1 { "" } else { "s" },
            if keys == 1 { "s" } else { "" },
            names.join(", ")
        )
    };
    let unchecked = files.iter().filter(|file| !file.unchecked.is_empty());
    match unchecked.count() + omitted.unchecked as usize {
        0 => format!("{found}."),
        count => format!("{found}; {} not checked.", counted(count, "file")),
    }
}

/// `1 file`, `2 files`.
fn counted(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// `1 more key that runs commands`, `2 more keys that run commands`.
fn more_command_keys(count: u32) -> String {
    let runs = if count == 1 { "runs" } else { "run" };
    let keys = counted(count as usize, "more key");
    format!("{keys} that {runs} commands")
}

/// Dass eine Liste zu lang war, und was ihr fehlt.
fn too_many_line(
    files: &[v1::AgentConfigChange],
    omitted: v1::AgentConfigOmitted,
) -> Option<String> {
    let keys: u32 = files.iter().map(|file| file.command_keys_omitted).sum();
    let mut missing = Vec::new();
    if omitted.files > 0 {
        let mut kinds = Vec::new();
        if omitted.command_files > 0 {
            kinds.push(format!(
                "{} with keys that run commands",
                omitted.command_files
            ));
        }
        if omitted.unchecked > 0 {
            kinds.push(format!("{} not checked", omitted.unchecked));
        }
        let kinds = if kinds.is_empty() {
            String::new()
        } else {
            format!(" ({})", kinds.join(", "))
        };
        let files = counted(omitted.files as usize, "more file");
        missing.push(format!("{files}{kinds}"));
    }
    if keys > 0 {
        missing.push(more_command_keys(keys));
    }
    (!missing.is_empty()).then(|| format!("Too many, not all shown: {}.", missing.join(" and ")))
}

/// Wie ein Mensch über das entscheidet, was wartet.
fn decide_line(agent: &str) -> String {
    format!(
        "Take them over with `humanitl agents config {agent} --accept`, or drop them with \
         --discard."
    )
}

/// Woher die Dateien einer Liste kommen.
#[derive(Clone, Copy)]
struct View {
    /// Nur gezeigt, nicht geändert.
    shown: bool,
    /// Von einem Dienst vor [`CONFIG_LIST_MINOR`]: Was er nicht nennt, ist
    /// keine Aussage.
    earlier: bool,
}

/// Die Zeilen einer Datei.
///
/// Der Satz über ausgelassene Schlüssel sagt, woran sie geprüft sind, und
/// eine ungeprüfte Datei sagt es selbst: Sie nennt keine Schlüssel, und das
/// allein sähe aus wie „nichts gefunden".
fn change_lines(change: &v1::AgentConfigChange, view: View) -> Vec<String> {
    let label = if view.shown {
        String::new()
    } else {
        format!(" ({})", change.change)
    };
    let mut lines = vec![format!("{}{label}", change.path)];
    if !change.unchecked.is_empty() {
        let why = match change.unchecked.as_str() {
            "unknown_format" => "it is neither JSON nor TOML",
            "not_parsed" => "it cannot be parsed",
            "not_read" => "it is too large or cannot be read",
            _ => "it could not be checked",
        };
        lines.push(format!("  ? not checked for keys that run commands: {why}"));
    }
    for key in &change.keys {
        lines.push(if change.command_keys.contains(key) {
            let read = if view.shown || view.earlier {
                ""
            } else {
                ", read it before you agree"
            };
            format!("  ! {key}    runs commands{read}")
        } else {
            format!("    {key}")
        });
    }
    if change.command_keys_omitted > 0 {
        lines.push(format!(
            "  ! ... and {}, not shown",
            more_command_keys(change.command_keys_omitted)
        ));
    }
    if change.keys_omitted > 0 {
        let more = counted(change.keys_omitted as usize, "more changed key");
        lines.push(if view.earlier {
            format!("    ... and {more}")
        } else {
            format!("    ... and {more}; none of them was recognised as running commands")
        });
    }
    if lines.len() == 1 && change.change == "changed" && !view.earlier {
        lines.push("    the content changed, no key differs".to_owned());
    }
    lines
}

/// `humanitl agents callback <id> <url>`.
async fn callback(ctx: &Context, agent: &str, url: &str) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    client
        .agents(v1::AgentsRequest {
            op: Some(v1::agents_request::Op::DeliverCallback(
                v1::agents_request::Callback {
                    agent: agent.to_owned(),
                    url: url.to_owned(),
                },
            )),
        })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?;
    if ctx.render.is_json() {
        ctx.render
            .value(&json!({ "agent": agent, "delivered": true }));
    } else {
        ctx.render.line(&format!(
            "{agent}: the callback was delivered inside the login run"
        ));
    }
    Ok(EXIT_OK)
}

/// Öffnet mit `--open` die erste URL eines Anmeldelaufs, die der Daemon als
/// öffenbar meldet (ein Anmeldehost des Adapters), genau einmal im Browser
/// dieses Rechners. Jede andere URL bleibt ungeöffnet.
async fn open_login_url(
    mut client: humanitl_ipc::client::Client,
    agent: String,
    sandbox: String,
    opener: std::process::Command,
) {
    loop {
        tokio::time::sleep(OUTCOME_POLL).await;
        let Ok(status) = client
            .agents(v1::AgentsRequest {
                op: Some(v1::agents_request::Op::Status(
                    v1::agents_request::Status::default(),
                )),
            })
            .await
        else {
            return;
        };
        let Ok(run) = maintenance_of(&status.into_inner(), &agent) else {
            return;
        };
        if run.sandbox_id != sandbox || run.state != RUNNING {
            return;
        }
        if let Some(url) = run.login_urls.iter().find(|url| url.openable) {
            open_on_host(opener, &url.url);
            return;
        }
    }
}

/// Der Aufruf, der eine URL im Browser des Rechners öffnet; sie fehlt noch.
/// macOS hat `open` an einem festen Ort, `xdg-open` ist ein Werkzeug des
/// Systems ([`humanitl_config::system_tool`]). Es fragt weitere Programme
/// nach dem Standardbrowser und bekommt dafür den Suchpfad ohne die Ordner,
/// die dieses Konto ändern kann. Seine übrige Umgebung ist die des Menschen,
/// denn dort steht, welchen Browser er will (`BROWSER`) und wie der ins Netz
/// und auf den Bildschirm kommt; nur was den Linker lenkt, fehlt.
fn opener(env: &Env) -> Result<std::process::Command, NoTool> {
    if cfg!(target_os = "macos") {
        return Ok(std::process::Command::new("/usr/bin/open"));
    }
    let search = env.non_empty("PATH").unwrap_or_default();
    let mut command = find_tool(search, "xdg-open")?.command();
    command
        .envs(env.iter().filter(|(key, _)| !is_loader_key(key)))
        .env("PATH", system_folders(search));
    Ok(command)
}

/// Öffnet eine geprüfte URL: ein Argument, keine Shell. Gewartet wird
/// nebenbei, denn der Aufruf kann so lange laufen wie der Browser. Scheitert
/// er, sagt ein Satz, was der Mensch tun kann; das Terminal gehört gerade dem
/// Lauf, deshalb steht der Zeilenanfang dabei.
fn open_on_host(opener: std::process::Command, url: &str) {
    let url = url.to_owned();
    std::thread::spawn(move || {
        if !opened(opener, &url) {
            crate::render::to_stderr(format_args!("\r\n{NOT_OPENED}\r\n"));
        }
    });
}

/// Was ein Mensch liest, wenn der Browser nicht aufging.
const NOT_OPENED: &str =
    "[humanitl] the browser did not open; open the address the login shows yourself";

/// Ob der Aufruf mit 0 endete.
fn opened(mut opener: std::process::Command, url: &str) -> bool {
    opener
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Wie das Anhängen ausging: am Terminal, oder der Lauf war schon vorbei.
enum Attached {
    Terminal(Ending),
    Ended(Box<v1::AgentMaintenance>),
}

/// Hängt sich an das Terminal des Laufs. Scheitert das, fragt die CLI genau
/// einmal nach dem Lauf: Ist genau dieser Lauf (dieselbe Sandbox) schon
/// vorbei, zählt sein Ergebnis, denn dann gab es kein Terminal mehr. In jedem
/// anderen Fall, auch wenn der Lauf noch läuft und nur die Verbindung zum
/// Terminal brach, bleibt der Befund des Anhängens.
async fn attach_or_outcome(
    ctx: &Context,
    agent: &str,
    sandbox: &str,
    keys: crate::prefix::Keys,
) -> Result<Attached, Failure> {
    let read_only = !std::io::stdin().is_terminal();
    match attach_sandbox(ctx, read_only, keys, sandbox).await {
        Ok(ending) => Ok(Attached::Terminal(ending)),
        Err(failure) => match last_run(ctx, agent).await {
            Ok(run) if run.sandbox_id == sandbox && run.state != RUNNING => {
                Ok(Attached::Ended(Box::new(run)))
            }
            _ => Err(failure),
        },
    }
}

/// Der letzte Lauf von `agent`, wie der Daemon ihn gerade nennt.
async fn last_run(ctx: &Context, agent: &str) -> Result<v1::AgentMaintenance, Failure> {
    let mut client = ctx.connect().await?;
    let status = client
        .agents(v1::AgentsRequest {
            op: Some(v1::agents_request::Op::Status(
                v1::agents_request::Status::default(),
            )),
        })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?
        .into_inner();
    maintenance_of(&status, agent)
}

/// Warum der eingefügte Code der letzten Anmeldung von `agent` abgewiesen
/// wurde, wenn diese Anmeldung vorbei ist (GitHub #268); `None` ohne
/// Antwort des Dienstes, für einen laufenden Lauf und für einen Lauf ohne
/// Ablehnung.
pub(crate) async fn ended_rejection(
    ctx: &Context,
    agent: &str,
) -> Option<v1::AgentSignInRejection> {
    let run = last_run(ctx, agent).await.ok()?;
    if run.task != "login" || run.state == RUNNING {
        return None;
    }
    run.sign_in_rejection
}

/// Der Lauf von `agent` aus einer Antwort.
fn maintenance_of(status: &v1::AgentsStatus, agent: &str) -> Result<v1::AgentMaintenance, Failure> {
    status
        .agents
        .iter()
        .find(|entry| entry.agent == agent)
        .and_then(|entry| entry.maintenance.clone())
        .ok_or_else(|| {
            Failure::new(
                Diagnostic::builder(codes::IPC_006, Severity::Error)
                    .why(format!(
                        "the background service answered without a maintenance run of {agent}; it may be \
                         older than this command (protocol 1.52)"
                    ))
                    .build(),
            )
        })
}

/// Fragt nach dem Ende des Laufs, bis der Daemon sein Ergebnis nennt.
async fn wait_for_outcome(
    ctx: &Context,
    agent: &str,
    sandbox: &str,
) -> Result<v1::AgentMaintenance, Failure> {
    wait_for_outcome_every(ctx, agent, sandbox, OUTCOME_POLL).await
}

/// [`wait_for_outcome`], alle `poll` eine Frage.
async fn wait_for_outcome_every(
    ctx: &Context,
    agent: &str,
    sandbox: &str,
    poll: Duration,
) -> Result<v1::AgentMaintenance, Failure> {
    let mut client = ctx.connect().await?;
    let deadline = Instant::now() + OUTCOME_WAIT;
    loop {
        let status = client
            .agents(v1::AgentsRequest {
                op: Some(v1::agents_request::Op::Status(
                    v1::agents_request::Status::default(),
                )),
            })
            .await
            .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?
            .into_inner();
        let outcome = maintenance_of(&status, agent)?;
        if outcome.sandbox_id != sandbox {
            // Ein anderer Lauf hat diesen abgelöst; sein Ergebnis ist nicht
            // das dieses Befehls.
            return Err(Failure::new(
                Diagnostic::builder(codes::IPC_006, Severity::Error)
                    .why(format!(
                        "the maintenance run of {agent} in sandbox {sandbox} was followed by \
                         another run ({}) before its result could be read",
                        outcome.sandbox_id
                    ))
                    .fix(FixAction::CopyCommand(format!(
                        "humanitl agents status {agent}"
                    )))
                    .build(),
            ));
        }
        if outcome.state != RUNNING {
            return Ok(outcome);
        }
        if Instant::now() >= deadline {
            return Err(Failure::new(
                Diagnostic::builder(codes::IPC_006, Severity::Error)
                    .why(format!(
                        "the maintenance run of {agent} ended, and the background service named no result \
                         within {} s",
                        OUTCOME_WAIT.as_secs()
                    ))
                    .fix(FixAction::CopyCommand(format!(
                        "humanitl agents status {agent}"
                    )))
                    .build(),
            ));
        }
        tokio::time::sleep(poll).await;
    }
}

/// Sagt, was der Lauf übernommen hat, oder warum nichts.
fn report(ctx: &Context, agent: &str, outcome: &v1::AgentMaintenance) -> Result<u8, Failure> {
    if ctx.render.is_json() {
        ctx.render.value(&json!({
            "agent": agent,
            "sandbox_id": outcome.sandbox_id,
            "task": outcome.task,
            "state": outcome.state,
            "version": outcome.version,
            "previous": outcome.previous,
            "sign_in_rejection": outcome.sign_in_rejection.as_ref().map(rejection_json),
            "diagnostics": outcome.diagnostics.iter().map(|found| json!({
                "code": found.code,
                "why": found.why,
            })).collect::<Vec<_>>(),
        }));
    }
    // A person cancelled the run (GitHub #236): no failure, nothing taken
    // over.
    if outcome.state == CANCELLED {
        if !ctx.render.is_json() {
            for line in cancelled_lines(agent, outcome) {
                ctx.render.line(&line);
            }
        }
        return Ok(EXIT_OK);
    }
    let mut found: Vec<Diagnostic> = outcome.diagnostics.iter().filter_map(from_proto).collect();
    if outcome.state == DONE {
        if !ctx.render.is_json() {
            ctx.render.line(&outcome_line(agent, outcome));
            for diagnostic in &found {
                ctx.render.diagnostic(diagnostic);
            }
        }
        return Ok(EXIT_OK);
    }
    let first = if found.is_empty() {
        Diagnostic::builder(codes::AGENT_011, Severity::Error)
            .why(format!(
                "the maintenance run of {agent} ended without a result; nothing was taken over"
            ))
            .build()
    } else {
        found.remove(0)
    };
    if !ctx.render.is_json() {
        // GitHub #268: the sign-in ended after the agent rejected a pasted
        // code; the way on is a new sign-in.
        if let Some(rejection) = &outcome.sign_in_rejection {
            ctx.render.line(&rejection_end_line(agent, rejection));
        }
        for diagnostic in &found {
            ctx.render.diagnostic(diagnostic);
        }
    }
    Err(Failure::new(first))
}

/// Die Zeilen eines Terminals, dessen Lauf abgebrochen wurde (GitHub #236),
/// und für eine Anmeldung, in der der Agent den eingefügten Code abwies,
/// dazu warum und der Befehl für eine neue (GitHub #268).
fn cancelled_lines(agent: &str, outcome: &v1::AgentMaintenance) -> Vec<String> {
    let mut lines = vec![cancel_line(agent, Some(outcome))];
    if let Some(rejection) = &outcome.sign_in_rejection {
        lines.push(rejection_end_line(agent, rejection));
    }
    lines
}

/// Die Zeile nach einer Anmeldung, die nach einer Ablehnung des Codes
/// endete (GitHub #268), mit dem Befehl für eine neue.
fn rejection_end_line(agent: &str, rejection: &v1::AgentSignInRejection) -> String {
    let why = match rejection.reason.as_str() {
        "incomplete" => "the agent said the code was incomplete",
        "not_accepted" => "the agent did not accept the code",
        _ => "the agent did not take the code",
    };
    format!(
        "{agent}: {why}, and the sign-in ended; start a new one and copy the whole new code: \
         humanitl agents login {agent}"
    )
}

/// Die Zeile nach einem geglückten Lauf.
pub(crate) fn outcome_line(agent: &str, outcome: &v1::AgentMaintenance) -> String {
    if outcome.task == "login" {
        return format!(
            "{agent}: logged in; Humanitl keeps the checked credential file or the token of the \
             sign-in, and every session starts with it (humanitl agents status {agent})"
        );
    }
    if outcome.task == "config" {
        return format!("{agent}: nothing changed in the configuration");
    }
    if outcome.previous.is_empty() {
        format!(
            "{agent}: version {} installed in isolation",
            outcome.version
        )
    } else if outcome.previous == outcome.version {
        format!(
            "{agent}: version {} is the current one; nothing changed",
            outcome.version
        )
    } else {
        format!(
            "{agent}: version {} is current now, before {}; running sessions keep theirs",
            outcome.version, outcome.previous
        )
    }
}

/// Fragt vor `remove` auf dem Terminal nach; ohne Terminal ist `--yes` nötig.
fn confirm(ctx: &Context, agent: &str) -> Result<(), Failure> {
    use std::io::Write as _;

    let stdin = std::io::stdin();
    if ctx.render.is_json() || !stdin.is_terminal() {
        return Err(Failure::new(
            Diagnostic::builder(codes::CLI_004, Severity::Error)
                .why(format!(
                    "removing the isolated installation of {agent} deletes its program, configuration and login \
                     and cannot be undone, so it asks first, and there is no terminal to ask on"
                ))
                .fix(FixAction::CopyCommand(format!(
                    "humanitl agents remove {agent} --yes"
                )))
                .build(),
        ));
    }
    let mut stderr = std::io::stderr();
    let _ = write!(
        stderr,
        "Remove the isolated installation of {agent} with its program, configuration and login? \
         [y/N] "
    );
    let _ = stderr.flush();
    let mut answer = String::new();
    let _ = stdin.lock().read_line(&mut answer);
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        return Ok(());
    }
    Err(Failure::new(
        Diagnostic::builder(codes::CLI_004, Severity::Info)
            .why(format!(
                "nothing was removed; the answer was not yes, so the isolated installation of {agent} \
                 stays"
            ))
            .build(),
    ))
}

/// Fragt vor `install` und `update` auf dem Terminal nach; ohne Terminal ist
/// `--yes` nötig.
fn ask(ctx: &Context, question: &str, with_yes: &str, declined: &str) -> Result<(), Failure> {
    ask_or(
        ctx,
        question,
        "a maintenance run starts a sandbox that installs an agent in isolation, \
         so it asks first, and there is no terminal to ask on",
        with_yes,
        declined,
    )
}

/// Fragt auf dem Terminal nach; `no_terminal` sagt, warum es ohne eines
/// nicht weitergeht, `with_yes` nennt den Befehl ohne Frage.
fn ask_or(
    ctx: &Context,
    question: &str,
    no_terminal: &str,
    with_yes: &str,
    declined: &str,
) -> Result<(), Failure> {
    if ctx.render.is_json() || !std::io::stdin().is_terminal() {
        return Err(Failure::new(
            Diagnostic::builder(codes::CLI_004, Severity::Error)
                .why(no_terminal.to_owned())
                .fix(FixAction::CopyCommand(with_yes.to_owned()))
                .build(),
        ));
    }
    if answered_yes(question) {
        return Ok(());
    }
    Err(Failure::new(
        Diagnostic::builder(codes::CLI_004, Severity::Info)
            .why(declined.to_owned())
            .build(),
    ))
}

/// Stellt `question` auf dem Terminal; alles außer einem Ja ist ein Nein.
fn answered_yes(question: &str) -> bool {
    use std::io::Write as _;

    let mut stderr = std::io::stderr();
    let _ = write!(stderr, "{question}");
    let _ = stderr.flush();
    let mut answer = String::new();
    let _ = std::io::stdin().lock().read_line(&mut answer);
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

fn print(ctx: &Context, shown: &[&v1::AgentDepot], encryption: Option<&v1::CredentialEncryption>) {
    if ctx.render.is_json() {
        ctx.render.value(&json!({
            "encryption": encryption.map(|state| json!({
                "enabled": state.enabled,
                "configured": state.configured,
                "keyring": state.keyring,
                "diagnostics": state.diagnostics.iter().map(|found| json!({
                    "code": found.code,
                    "why": found.why,
                })).collect::<Vec<_>>(),
            })),
            "agents": shown.iter().map(|entry| json!({
                "agent": entry.agent,
                "name": entry.display_name,
                "source": entry.source,
                "origin": entry.origin,
                "locked_by": entry.locked_by,
                "depot_supported": entry.depot_supported,
                "version": entry.version,
                "signature": entry.signature,
                "logged_in": entry.logged_in,
                "uses_model_server": entry.uses_model_server,
                "uses_stored_key": entry.uses_stored_key,
                "credentials_encrypted": entry.credentials_encrypted,
                "last_writeback": entry.last_writeback,
                "size_bytes": entry.size_bytes,
                "in_use": entry.in_use,
                "diagnostics": entry.diagnostics.iter().map(|found| json!({
                    "code": found.code,
                    "why": found.why,
                })).collect::<Vec<_>>(),
                "maintenance": entry.maintenance.as_ref().map(maintenance_json),
                "capabilities": entry.capabilities.as_ref().map(capabilities_json),
                "key_origin": entry.key_origin,
                "key_ref": entry.key_ref,
                "install_anchor": anchor_word(entry.install_anchor()),
                "install_path": entry.install_path,
                "version_check": entry.version_check.as_ref().map(version_check_json),
                "auto_update": entry.auto_update.as_ref().map(auto_update_json),
                "sign_in": entry.sign_in.as_ref().map(|sign_in| json!({
                    "kind": sign_in.kind,
                    "stored_on": sign_in.stored_on,
                    "valid_until": sign_in.valid_until,
                    "expiring": sign_in.expiring,
                    "expired": sign_in.expired,
                    "used": sign_in.used,
                    "used_instead": sign_in.used_instead,
                })),
            })).collect::<Vec<_>>(),
        }));
        return;
    }
    // Ein Daemon vor 1.56 schickt keinen Stand der Verschlüsselung (HUM-523).
    if let Some(state) = encryption {
        ctx.render.line(&encryption_line(state));
        for diagnostic in state.diagnostics.iter().filter_map(from_proto) {
            ctx.render.diagnostic(&diagnostic);
        }
    }
    for entry in shown {
        ctx.render.line(&line(entry));
        if let Some(anchor) = anchor_line(entry) {
            ctx.render.line(&anchor);
        }
        if let Some(key) = key_line(entry) {
            ctx.render.line(&key);
        }
        if let Some(sign_in) = &entry.sign_in {
            ctx.render.line(&sign_in_line(entry, sign_in));
        }
        if let Some(check) = &entry.version_check {
            if let Some(version) = version_line(entry, check) {
                ctx.render.line(&version);
            }
            for diagnostic in check.diagnostics.iter().filter_map(from_proto) {
                ctx.render.diagnostic(&diagnostic);
            }
        }
        if let Some(last) = &entry.auto_update {
            ctx.render.line(&auto_update_line(entry, last));
            for diagnostic in last.diagnostics.iter().filter_map(from_proto) {
                ctx.render.diagnostic(&diagnostic);
            }
        }
        for diagnostic in entry.diagnostics.iter().filter_map(from_proto) {
            ctx.render.diagnostic(&diagnostic);
        }
        if let Some(run) = &entry.maintenance {
            print_maintenance(ctx, &entry.agent, run);
        }
    }
}

/// Der letzte Wartungslauf eines Agenten in `status`: seine Zeile, was wartet
/// und seine Befunde.
fn print_maintenance(ctx: &Context, agent: &str, run: &v1::AgentMaintenance) {
    ctx.render.line(&maintenance_line(run));
    if run.state == CONFIRM {
        ctx.render.line(&format!(
            "  changes to its configuration wait; see them with `humanitl agents config {agent} \
             --show`"
        ));
        if of_earlier_service(run) {
            ctx.render
                .line(&format!("  {}", earlier_decide_line(agent)));
        }
    }
    for diagnostic in run.diagnostics.iter().filter_map(from_proto) {
        ctx.render.diagnostic(&diagnostic);
    }
}

/// Die Fähigkeiten eines Agenten als JSON (GitHub #198), Feld für Feld wie
/// `AgentCapabilities`; die Anmeldeform als Wort ohne Präfix
/// (`pasted_code`). Ein Daemon vor 1.65 schickt sie nicht: dann `null`.
fn capabilities_json(capabilities: &v1::AgentCapabilities) -> serde_json::Value {
    json!({
        "login_flow": login_flow_word(capabilities.login_flow()),
        "isolated_install": capabilities.isolated_install,
        "isolated_install_refused": capabilities.isolated_install_refused,
        "own_inference": capabilities.own_inference,
        "needs_model_server": capabilities.needs_model_server,
        "fullscreen_tui": capabilities.fullscreen_tui,
        "docs_url": capabilities.docs_url,
        "install_hint": capabilities.install_hint,
        "own_key": capabilities.own_key,
        "token_sign_in": capabilities.token_sign_in,
    })
}

/// Die Zeile zu einer gespeicherten Anmeldung mit Token (GitHub #191): bis
/// wann sie gilt, 30 Tage vorher mit dem Befehl, der sie erneuert, und ob
/// eine Sitzung sie bekäme. Nie das Token.
fn sign_in_line(entry: &v1::AgentDepot, sign_in: &v1::AgentSignIn) -> String {
    let what = if sign_in.kind == "subscription" {
        "signed in with a subscription"
    } else {
        "signed in"
    };
    let mut line = if sign_in.expired {
        format!(
            "  sign-in: {what}, ran out on {}; sign in again: humanitl agents login {}",
            sign_in.valid_until, entry.agent
        )
    } else if sign_in.expiring {
        format!(
            "  sign-in: {what}, until {}; sign in again before then: humanitl agents login {}",
            sign_in.valid_until, entry.agent
        )
    } else {
        format!("  sign-in: {what}, until {}", sign_in.valid_until)
    };
    if !sign_in.used {
        line.push_str("; not used while ");
        line.push_str(&sign_in.used_instead);
        line.push_str(" is set, which goes first");
    }
    line
}

/// Die Zeile zum Schlüssel einer Sitzung des Agenten (GitHub #199): woher
/// er käme, mit Verweis, nie der Schlüssel. `None` ohne Schlüssel und bei
/// einem Daemon vor 1.66, der das Feld nicht schickt.
fn key_line(entry: &v1::AgentDepot) -> Option<String> {
    let own = entry
        .capabilities
        .as_ref()
        .is_some_and(|capabilities| capabilities.own_key);
    match entry.key_origin.as_str() {
        "" => None,
        "shared" if own => Some(format!(
            "  key: the shared one, llm.api_key_ref ({}); an own key comes with humanitl agents \
             key set {}",
            entry.key_ref, entry.agent
        )),
        "shared" => Some(format!(
            "  key: the model server's, llm.api_key_ref ({})",
            entry.key_ref
        )),
        _ => Some(format!(
            "  key: its own, agents.{}.api_key_ref ({}), before llm.api_key_ref",
            entry.agent, entry.key_ref
        )),
    }
}

/// Die Zeile zum Anker der Installation (GitHub #202): woran die
/// installierte Version hängt, ohne eine der Weg, den `agents.<id>.install`
/// jetzt nähme, mit den Worten des Glossars. `None` ohne Anker und bei einem
/// Daemon vor 1.67, der das Feld nicht schickt.
fn anchor_line(entry: &v1::AgentDepot) -> Option<String> {
    let words = match entry.install_anchor() {
        v1::AgentInstallAnchor::Unspecified => return None,
        v1::AgentInstallAnchor::Signature => "signature checked",
        v1::AgentInstallAnchor::Checksums => "checksums checked",
        v1::AgentInstallAnchor::ReleaseDigest => "release digest checked",
        v1::AgentInstallAnchor::VendorScript => {
            "vendor's install script, trusted over TLS like the vendor's own instructions"
        }
    };
    let path = if entry.install_path.is_empty() {
        String::new()
    } else {
        format!(
            " (agents.{}.install = \"{}\")",
            entry.agent, entry.install_path
        )
    };
    Some(format!("  install: {words}{path}"))
}

/// Die Zeile zur Version des Anbieters (GitHub #203, #125): installiert,
/// neuer, wann gefragt, und der Schalter. `None` ohne installierte Version
/// und für einen Agenten, dessen Anbieter keine Version nennt.
fn version_line(entry: &v1::AgentDepot, check: &v1::AgentVersionCheck) -> Option<String> {
    if entry.version.is_empty() || !check.available {
        return None;
    }
    let switch = format!("agents.auto_update = \"{}\"", check.mode);
    Some(if check.checked_at.is_empty() {
        format!(
            "  version: {}; never checked, humanitl agents status --check asks now ({switch})",
            entry.version
        )
    } else if check.newer {
        format!(
            "  version: {}, newer: {} (checked {}; {switch})",
            entry.version, check.latest, check.checked_at
        )
    } else if check.latest.is_empty() {
        format!(
            "  version: {}; the last check found no version (checked {}; {switch})",
            entry.version, check.checked_at
        )
    } else {
        format!(
            "  version: {}, up to date (checked {}; {switch})",
            entry.version, check.checked_at
        )
    })
}

/// Die ruhige Zeile zum letzten automatischen Update (GitHub #203): fertig
/// mit der behaltenen Version, oder gescheitert mit dem Weg, es noch einmal
/// zu versuchen; die vorige Version läuft weiter.
fn auto_update_line(entry: &v1::AgentDepot, last: &v1::AgentAutoUpdate) -> String {
    if last.state == DONE {
        format!(
            "  {} was updated to {}; previous version {} kept ({})",
            entry.display_name, last.version, last.previous, last.at
        )
    } else {
        format!(
            "  the automatic update to {} failed ({}); {} keeps working. Try again: humanitl \
             agents update {} --version {}",
            last.version, last.at, last.previous, entry.agent, last.version
        )
    }
}

/// Die Frage nach der Version als JSON (GitHub #203).
fn version_check_json(check: &v1::AgentVersionCheck) -> serde_json::Value {
    json!({
        "mode": check.mode,
        "available": check.available,
        "latest": check.latest,
        "newer": check.newer,
        "checked_at": check.checked_at,
        "diagnostics": check.diagnostics.iter().map(|found| json!({
            "code": found.code,
            "why": found.why,
        })).collect::<Vec<_>>(),
    })
}

/// Das letzte automatische Update als JSON (GitHub #203).
fn auto_update_json(last: &v1::AgentAutoUpdate) -> serde_json::Value {
    json!({
        "state": last.state,
        "version": last.version,
        "previous": last.previous,
        "at": last.at,
        "diagnostics": last.diagnostics.iter().map(|found| json!({
            "code": found.code,
            "why": found.why,
        })).collect::<Vec<_>>(),
    })
}

/// Der Anker als Wort für `--json`: der Name des Enum-Werts ohne
/// `AGENT_INSTALL_ANCHOR_`, klein und mit Bindestrich wie im Manifest
/// (`vendor-script`); `unspecified` ohne Anker.
fn anchor_word(anchor: v1::AgentInstallAnchor) -> String {
    anchor
        .as_str_name()
        .trim_start_matches("AGENT_INSTALL_ANCHOR_")
        .to_ascii_lowercase()
        .replace('_', "-")
}

/// Die Anmeldeform als Wort: der Name des Enum-Werts ohne
/// `AGENT_LOGIN_FLOW_`, klein geschrieben; `unspecified` ohne Rezept.
fn login_flow_word(flow: v1::AgentLoginFlow) -> String {
    flow.as_str_name()
        .trim_start_matches("AGENT_LOGIN_FLOW_")
        .to_ascii_lowercase()
}

/// Der letzte Wartungslauf als JSON (HUM-563).
fn maintenance_json(run: &v1::AgentMaintenance) -> serde_json::Value {
    json!({
        "sandbox_id": run.sandbox_id,
        "task": run.task,
        "state": run.state,
        "version": run.version,
        "previous": run.previous,
        "login_urls": run.login_urls.iter().map(|url| json!({
            "url": url.url,
            "openable": url.openable,
        })).collect::<Vec<_>>(),
        "callback_paste": run.callback_paste,
        "config_changes": (run.state == CONFIRM).then(|| waiting_json(run)),
        // GitHub #268: the last rejection of a pasted code, never the line.
        "sign_in_rejection": run.sign_in_rejection.as_ref().map(rejection_json),
        // GitHub #236: the one-time code of a running sign-in.
        "device_code": run.device_code.as_ref().map(|code| json!({
            "code": code.code,
            "address": code.address.as_ref().map(|url| json!({
                "url": url.url,
                "openable": url.openable,
            })),
        })),
        "diagnostics": run.diagnostics.iter().map(|found| json!({
            "code": found.code,
            "why": found.why,
        })).collect::<Vec<_>>(),
    })
}

/// Die Ablehnung eines eingefügten Codes als JSON (GitHub #268).
fn rejection_json(rejection: &v1::AgentSignInRejection) -> serde_json::Value {
    json!({
        "reason": rejection.reason,
        "next": rejection.next,
        "count": rejection.count,
    })
}

/// Die Zeile zum letzten Wartungslauf eines Agenten (HUM-563).
fn maintenance_line(run: &v1::AgentMaintenance) -> String {
    let sandbox = if run.sandbox_id.is_empty() {
        "no sandbox".to_owned()
    } else {
        format!("sandbox {}", run.sandbox_id)
    };
    let what = match run.state.as_str() {
        // GitHub #236: a sign-in by device code names its code while it runs.
        RUNNING => match &run.device_code {
            Some(code) => match &code.address {
                Some(address) => format!(
                    "running, one-time code {} to enter at {}",
                    crate::render::plain(&code.code),
                    crate::render::plain(&address.url)
                ),
                None => format!(
                    "running, one-time code {}",
                    crate::render::plain(&code.code)
                ),
            },
            // GitHub #268: the agent rejected a pasted code.
            None => match &run.sign_in_rejection {
                Some(rejection) => format!("running, {}", rejection_words(rejection)),
                None => "running".to_owned(),
            },
        },
        DONE if run.version.is_empty() => "done".to_owned(),
        DONE => format!("done, version {}", run.version),
        CONFIRM => "waiting for your confirmation".to_owned(),
        other => match &run.sign_in_rejection {
            Some(rejection) => format!("{other}, {}", rejection_words(rejection)),
            None => other.to_owned(),
        },
    };
    format!("  last {}: {what} ({sandbox})", run.task)
}

/// Die Ablehnung eines eingefügten Codes in Worten (GitHub #268): Grund und
/// nächster Schritt aus dem Stand des Laufs, nie die Zeile des Agenten und
/// nie der Code. Ein Grund oder Schritt, den diese CLI nicht kennt, heißt
/// allgemein.
fn rejection_words(rejection: &v1::AgentSignInRejection) -> String {
    let why = match rejection.reason.as_str() {
        "incomplete" => "the agent says the code is incomplete",
        "not_accepted" => "the agent did not accept the code",
        _ => "the agent did not take the code",
    };
    let next = match rejection.next.as_str() {
        "paste_again" => "copy the whole code and paste it again",
        _ => "start a new sign-in and copy the whole new code",
    };
    format!("{why}; {next}")
}

/// Die Zeile zur Verschlüsselung der Zugangsdateien (HUM-523), so wie das
/// Depot sie auf der Platte sagt.
fn encryption_line(state: &v1::CredentialEncryption) -> String {
    if state.enabled {
        "Credential files: encrypted, the key in the system keyring \
         (agents.encrypt_credentials = true)"
            .to_owned()
    } else {
        "Credential files: not encrypted (agents.encrypt_credentials = false)".to_owned()
    }
}

/// Die Quelle eines Agenten in den Wörtern des Glossars; der Wert
/// (`host`, `depot`) bleibt `agents.<id>.source` und `--json` vorbehalten.
fn source_label(source: &str) -> &str {
    match source {
        "host" => "on this computer",
        "depot" => "installed in isolation",
        other => other,
    }
}

/// Eine Zeile je Agent: Quelle mit Herkunft oder Sperre, dann das Depot.
fn line(entry: &v1::AgentDepot) -> String {
    let origin = if entry.locked_by.is_empty() {
        entry.origin.clone()
    } else {
        format!("fixed by your company: {}", entry.locked_by)
    };
    let depot = if entry.version.is_empty() {
        "not installed".to_owned()
    } else {
        format!(
            "{} ({}), {}{}",
            entry.version,
            if entry.signature.is_empty() {
                "signature unknown"
            } else {
                entry.signature.as_str()
            },
            match (entry.logged_in, entry.credentials_encrypted) {
                (true, true) => "logged in, encrypted",
                (true, false) => "logged in",
                (false, _) if entry.uses_model_server => {
                    "uses the model server, no login needed"
                }
                (false, _) if entry.uses_stored_key => {
                    "uses a stored access key, no login needed"
                }
                (false, _) => "not logged in",
            },
            if entry.in_use { ", in use" } else { "" }
        )
    };
    format!(
        "{} ({}): source {} ({origin}); isolated installation: {depot}; {} bytes",
        entry.display_name,
        entry.agent,
        source_label(&entry.source),
        entry.size_bytes
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// Eine durchsuchte Datei nennt Schlüssel mit Befehlen zuerst und sagt
    /// über die ausgelassenen, woran sie geprüft sind; eine ungeprüfte sagt
    /// nur, dass sie ungeprüft ist.
    #[test]
    fn the_list_of_changes_claims_nothing_about_an_unchecked_file() {
        let searched = v1::AgentConfigChange {
            path: "config.toml".to_owned(),
            change: "added".to_owned(),
            keys: vec!["mcp_servers".to_owned(), "model".to_owned()],
            command_keys: vec!["mcp_servers".to_owned()],
            keys_omitted: 92,
            ..v1::AgentConfigChange::default()
        };
        assert_eq!(
            change_lines(&searched, CHANGED),
            [
                "config.toml (added)",
                "  ! mcp_servers    runs commands, read it before you agree",
                "    model",
                "    ... and 92 more changed keys; none of them was recognised as running commands",
            ]
        );
        // The configuration in force is not up for a decision.
        let one = v1::AgentConfigChange {
            keys_omitted: 1,
            command_keys_omitted: 1,
            ..searched
        };
        assert_eq!(
            change_lines(&one, STORED),
            [
                "config.toml",
                "  ! mcp_servers    runs commands",
                "    model",
                "  ! ... and 1 more key that runs commands, not shown",
                "    ... and 1 more changed key; none of them was recognised as running commands",
            ]
        );
        for (word, why) in [
            ("unknown_format", "it is neither JSON nor TOML"),
            ("not_parsed", "it cannot be parsed"),
            ("not_read", "it is too large or cannot be read"),
            ("later", "it could not be checked"),
        ] {
            let file = v1::AgentConfigChange {
                path: "notes.md".to_owned(),
                unchecked: word.to_owned(),
                ..v1::AgentConfigChange::default()
            };
            assert_eq!(
                change_lines(&file, STORED),
                [
                    "notes.md".to_owned(),
                    format!("  ? not checked for keys that run commands: {why}"),
                ]
            );
        }
    }

    const CHANGED: View = View {
        shown: false,
        earlier: false,
    };
    const STORED: View = View {
        shown: true,
        earlier: false,
    };

    /// The list of a service of an earlier version states nothing it cannot
    /// know: no count, no "nothing recognised", no "no key differs".
    #[test]
    fn the_list_of_an_earlier_service_says_what_it_does_not_know() {
        let file = |path: &str, keys_omitted: u32| v1::AgentConfigChange {
            path: path.to_owned(),
            change: "changed".to_owned(),
            keys_omitted,
            ..v1::AgentConfigChange::default()
        };
        let run = v1::AgentMaintenance {
            config_changes: vec![file("a.toml", 0), file("b.json", 2)],
            ..v1::AgentMaintenance::default()
        };
        assert_eq!(
            waiting_lines(&run),
            [
                "a.toml (changed)",
                "b.json (changed)",
                "    ... and 2 more changed keys",
                "",
                EARLIER_LIST,
            ]
        );
    }

    /// Über der Frage steht, wie viele Schlüssel Befehle ausführen, in
    /// welchen Dateien, was niemand geprüft hat, was fehlt und wo es liegt.
    #[test]
    fn the_lines_above_the_question_sum_the_list_up() {
        let file = |path: &str, commands: &[&str], unchecked: &str| v1::AgentConfigChange {
            path: path.to_owned(),
            change: "changed".to_owned(),
            keys: commands.iter().map(|key| (*key).to_owned()).collect(),
            command_keys: commands.iter().map(|key| (*key).to_owned()).collect(),
            unchecked: unchecked.to_owned(),
            ..v1::AgentConfigChange::default()
        };
        let mut long = file("hooks.json", &["a", "b"], "");
        long.command_keys_omitted = 3;
        let run = v1::AgentMaintenance {
            config_changes: vec![
                file("config.toml", &["notify"], ""),
                long,
                file("cut.json", &[], "not_parsed"),
                file("notes.md", &[], "unknown_format"),
                file("theme.json", &[], ""),
            ],
            config_changes_omitted: Some(v1::AgentConfigOmitted {
                files: 4,
                command_files: 2,
                command_keys: 7,
                unchecked: 1,
            }),
            config_dir: "/data/wait".to_owned(),
            config_proposal: "p1".to_owned(),
            ..v1::AgentMaintenance::default()
        };
        let complete = v1::AgentConfigOmitted::default();
        let lines = waiting_lines(&run);
        assert_eq!(
            lines[lines.len() - 6..],
            [
                "theme.json (changed)",
                "    the content changed, no key differs",
                "",
                "13 changed keys that run commands, in config.toml, hooks.json and 2 more files; \
                 3 files not checked.",
                "Too many, not all shown: 4 more files (2 with keys that run commands, 1 not \
                 checked) and 3 more keys that run commands.",
                "The changed files wait in /data/wait",
            ][..]
        );
        assert!(lines.contains(&"  ! ... and 3 more keys that run commands, not shown".to_owned()));
        assert_eq!(
            summary_line(&[file("a.json", &["notify"], "")], complete),
            "1 changed key that runs commands, in a.json."
        );
        assert_eq!(
            summary_line(&[file("a.md", &[], "unknown_format")], complete),
            "No changed key was recognised as running commands; 1 file not checked."
        );
        let many: Vec<_> = (0..7)
            .map(|at| file(&format!("{at}.json"), &["hooks"], ""))
            .collect();
        assert_eq!(
            summary_line(&many, complete),
            "7 changed keys that run commands, in 0.json, 1.json, 2.json, 3.json, 4.json and 2 \
             more files."
        );
    }

    /// The browser is opened by a tool of the system, with the environment of
    /// the person but for the search path and the loader. The call is built here and not started.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_browser_is_opened_by_a_tool_of_the_system() {
        let dir = tempfile::tempdir().unwrap();
        crate::cmd::test_program(&dir.path().join("xdg-open"));
        let search = format!("{}:/usr/bin", dir.path().display());
        let pairs = |path: &str| {
            Env::from_pairs([
                ("PATH", path.to_owned()),
                ("DISPLAY", ":7".to_owned()),
                ("BROWSER", "my-browser".to_owned()),
                ("LD_PRELOAD", "x".to_owned()),
            ])
        };
        let none = opener(&pairs(dir.path().to_str().unwrap())).unwrap_err();
        assert!(none.passed_over.is_some(), "{none}");

        humanitl_config::system_tool::stand_ins_in(dir.path());
        let command = opener(&pairs(&search)).unwrap();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        assert_eq!(command.get_program(), folder.join("xdg-open"));
        let env: Vec<_> = command.get_envs().collect();
        let keys: Vec<_> = env.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, ["BROWSER", "DISPLAY", "PATH"]);
        let path = env[2].1.unwrap().to_str().unwrap();
        assert!(!path.contains(folder.to_str().unwrap()), "{path}");
    }

    /// A call that does not end with 0 opened nothing. The program is a script
    /// of this test.
    #[test]
    fn a_failed_call_counts_as_not_opened() {
        for (code, expected) in [(0, true), (3, false)] {
            let mut call = std::process::Command::new("/bin/sh");
            call.args(["-c", &format!("exit {code}")]);
            assert_eq!(opened(call, "https://example.com/"), expected);
        }
        let missing = std::process::Command::new("/nonexistent/opener");
        assert!(!opened(missing, "https://example.com/"));
    }

    #[test]
    fn a_locked_source_names_the_policy() {
        let entry = v1::AgentDepot {
            agent: "claude".to_owned(),
            display_name: "Claude Code".to_owned(),
            source: "depot".to_owned(),
            origin: "policy".to_owned(),
            locked_by: "/etc/humanitl/policy.toml".to_owned(),
            version: "2.1.0".to_owned(),
            signature: "verified".to_owned(),
            ..v1::AgentDepot::default()
        };
        assert_eq!(
            line(&entry),
            "Claude Code (claude): source installed in isolation (fixed by your company: \
             /etc/humanitl/policy.toml); isolated installation: 2.1.0 (verified), not logged \
             in; 0 bytes"
        );
    }

    /// GitHub #320: an agent on the configured model server reads as such,
    /// not as one that misses a login; a stored login stays named.
    #[test]
    fn the_status_names_the_model_server_instead_of_a_missing_login() {
        let mut entry = v1::AgentDepot {
            agent: "x".to_owned(),
            display_name: "X Agent".to_owned(),
            source: "depot".to_owned(),
            origin: "agents.<id>.source".to_owned(),
            version: "2.1.0".to_owned(),
            uses_model_server: true,
            ..v1::AgentDepot::default()
        };
        let shown = line(&entry);
        assert!(
            shown.contains("uses the model server, no login needed"),
            "{shown}"
        );
        assert!(!shown.contains("not logged in"), "{shown}");
        entry.uses_model_server = false;
        entry.uses_stored_key = true;
        let shown = line(&entry);
        assert!(
            shown.contains("uses a stored access key, no login needed"),
            "{shown}"
        );
        entry.logged_in = true;
        assert!(line(&entry).contains(", logged in;"), "{}", line(&entry));
    }

    /// HUM-523: the status says "encrypted" for the depot and per agent.
    #[test]
    fn the_status_says_encrypted() {
        let entry = v1::AgentDepot {
            agent: "claude".to_owned(),
            display_name: "Claude Code".to_owned(),
            source: "depot".to_owned(),
            origin: "agent".to_owned(),
            version: "2.1.0".to_owned(),
            signature: "verified".to_owned(),
            logged_in: true,
            credentials_encrypted: true,
            ..v1::AgentDepot::default()
        };
        assert_eq!(
            line(&entry),
            "Claude Code (claude): source installed in isolation (agent); isolated installation: \
             2.1.0 (verified), logged in, encrypted; 0 bytes"
        );
        let on = v1::CredentialEncryption {
            enabled: true,
            ..v1::CredentialEncryption::default()
        };
        assert!(encryption_line(&on).starts_with("Credential files: encrypted"));
        let off = v1::CredentialEncryption::default();
        assert!(encryption_line(&off).starts_with("Credential files: not encrypted"));
    }

    /// GitHub #199: a service before 1.66 would take `agents key` for the
    /// shared key; the command refuses before it sends anything. Mutation
    /// proof: without the check, `refuse_before_agent_keys(65)` passes and
    /// this turns red.
    #[test]
    fn an_old_service_gets_no_agent_key_request() {
        let refused = refuse_before_agent_keys(65).unwrap_err();
        assert_eq!(refused.code, codes::CLI_004);
        assert!(refused.why.contains("1.65"), "{}", refused.why);
        assert!(refused.fix.is_some());
        assert!(refuse_before_agent_keys(AGENT_KEY_MINOR).is_ok());
    }

    /// GitHub #199: the status names where the key of a session comes from,
    /// with the reference and never the key.
    #[test]
    fn the_key_line_names_the_origin() {
        let entry = |origin: &str, key_ref: &str, own_key: bool| v1::AgentDepot {
            agent: "claude".to_owned(),
            key_origin: origin.to_owned(),
            key_ref: key_ref.to_owned(),
            capabilities: Some(v1::AgentCapabilities {
                own_key,
                ..v1::AgentCapabilities::default()
            }),
            ..v1::AgentDepot::default()
        };
        assert_eq!(key_line(&entry("", "", true)), None);
        assert_eq!(
            key_line(&entry("own", "secret-service:humanitl/agent-claude", true)).unwrap(),
            "  key: its own, agents.claude.api_key_ref (secret-service:humanitl/agent-claude), \
             before llm.api_key_ref"
        );
        assert!(
            key_line(&entry("shared", "file:llm", true))
                .unwrap()
                .contains("humanitl agents key set claude")
        );
        assert!(
            !key_line(&entry("shared", "file:llm", false))
                .unwrap()
                .contains("agents key set")
        );
    }

    /// GitHub #202: the status names the anchor of each install with the
    /// glossary's words, and `--json` with the manifest's word.
    #[test]
    fn the_status_names_the_anchor_of_the_install() {
        let entry = |anchor: v1::AgentInstallAnchor, path: &str| v1::AgentDepot {
            agent: "pi".to_owned(),
            install_anchor: anchor.into(),
            install_path: path.to_owned(),
            ..v1::AgentDepot::default()
        };
        assert_eq!(
            anchor_line(&entry(v1::AgentInstallAnchor::VendorScript, "verified")).unwrap(),
            "  install: vendor's install script, trusted over TLS like the vendor's own \
             instructions (agents.pi.install = \"verified\")"
        );
        for (anchor, words, word) in [
            (
                v1::AgentInstallAnchor::Signature,
                "signature checked",
                "signature",
            ),
            (
                v1::AgentInstallAnchor::Checksums,
                "checksums checked",
                "checksums",
            ),
            (
                v1::AgentInstallAnchor::ReleaseDigest,
                "release digest checked",
                "release-digest",
            ),
            (
                v1::AgentInstallAnchor::VendorScript,
                "vendor's install script",
                "vendor-script",
            ),
        ] {
            assert!(
                anchor_line(&entry(anchor, "")).unwrap().contains(words),
                "{anchor:?}"
            );
            assert_eq!(anchor_word(anchor), word);
        }
        // An old service sends none.
        assert_eq!(
            anchor_line(&entry(v1::AgentInstallAnchor::Unspecified, "")),
            None
        );
        assert_eq!(
            anchor_word(v1::AgentInstallAnchor::Unspecified),
            "unspecified"
        );
    }

    /// GitHub #236: the line after a cancel says what happened, and a cancel
    /// without a run is no failure.
    #[test]
    fn the_cancel_line_follows_the_state() {
        let run = |state: &str| v1::AgentMaintenance {
            task: "login".to_owned(),
            state: state.to_owned(),
            ..v1::AgentMaintenance::default()
        };
        assert_eq!(
            cancel_line("x", Some(&run(CANCELLED))),
            "x: the login run was cancelled; nothing was taken over, and its isolated \
             installation stays as it was"
        );
        assert!(cancel_line("x", Some(&run(RUNNING))).contains("still ending"));
        assert_eq!(
            cancel_line("x", Some(&run(DONE))),
            "x: the login run had ended already (done); nothing was cancelled"
        );
        assert_eq!(
            cancel_line("x", None),
            "x: no run goes; nothing was cancelled"
        );
    }

    #[test]
    fn the_outcome_line_says_what_changed() {
        let run = |version: &str, previous: &str| v1::AgentMaintenance {
            state: DONE.to_owned(),
            version: version.to_owned(),
            previous: previous.to_owned(),
            ..v1::AgentMaintenance::default()
        };
        assert_eq!(
            outcome_line("claude", &run("2.1.89", "")),
            "claude: version 2.1.89 installed in isolation"
        );
        assert_eq!(
            outcome_line("claude", &run("2.1.90", "2.1.89")),
            "claude: version 2.1.90 is current now, before 2.1.89; running sessions keep theirs"
        );
        assert_eq!(
            outcome_line("claude", &run("2.1.89", "2.1.89")),
            "claude: version 2.1.89 is the current one; nothing changed"
        );
    }

    #[test]
    fn status_names_the_last_run() {
        let mut run = v1::AgentMaintenance {
            sandbox_id: "s1".to_owned(),
            task: "install".to_owned(),
            state: RUNNING.to_owned(),
            ..v1::AgentMaintenance::default()
        };
        assert_eq!(
            maintenance_line(&run),
            "  last install: running (sandbox s1)"
        );
        run.device_code = Some(v1::AgentDeviceCode {
            code: "QRST-7890".to_owned(),
            address: Some(v1::AgentLoginUrl {
                url: "https://login.example.invalid/device".to_owned(),
                openable: true,
            }),
        });
        assert_eq!(
            maintenance_line(&run),
            "  last install: running, one-time code QRST-7890 to enter at \
             https://login.example.invalid/device (sandbox s1)"
        );
        assert_eq!(maintenance_json(&run)["device_code"]["code"], "QRST-7890");
        run.device_code = None;
        // GitHub #268: a rejected code in words, the next step with it.
        run.sign_in_rejection = Some(v1::AgentSignInRejection {
            reason: "incomplete".to_owned(),
            next: "paste_again".to_owned(),
            count: 1,
        });
        assert_eq!(
            maintenance_line(&run),
            "  last install: running, the agent says the code is incomplete; copy the whole \
             code and paste it again (sandbox s1)"
        );
        assert_eq!(
            maintenance_json(&run)["sign_in_rejection"]["reason"],
            "incomplete"
        );
        let rejection = run.sign_in_rejection.take().unwrap();
        assert_eq!(
            rejection_end_line("claude", &rejection),
            "claude: the agent said the code was incomplete, and the sign-in ended; start a \
             new one and copy the whole new code: humanitl agents login claude"
        );
        // A cancelled sign-in after a rejection says both (GitHub #268).
        let mut cancelled = v1::AgentMaintenance {
            task: "login".to_owned(),
            state: CANCELLED.to_owned(),
            ..v1::AgentMaintenance::default()
        };
        assert_eq!(cancelled_lines("claude", &cancelled).len(), 1);
        cancelled.sign_in_rejection = Some(rejection.clone());
        assert_eq!(
            cancelled_lines("claude", &cancelled),
            vec![
                "claude: the login run was cancelled; nothing was taken over, and its isolated \
                 installation stays as it was"
                    .to_owned(),
                rejection_end_line("claude", &rejection),
            ]
        );
        run.state = DONE.to_owned();
        run.version = "2.1.89".to_owned();
        assert_eq!(
            maintenance_line(&run),
            "  last install: done, version 2.1.89 (sandbox s1)"
        );
        run.state = "failed".to_owned();
        run.diagnostics.push(v1::Diagnostic {
            code: "AGENT_011".to_owned(),
            why: "the run ended with an error".to_owned(),
            ..v1::Diagnostic::default()
        });
        assert_eq!(
            maintenance_line(&run),
            "  last install: failed (sandbox s1)"
        );
        let shown = maintenance_json(&run);
        assert_eq!(shown["state"], "failed");
        assert_eq!(shown["sandbox_id"], "s1");
        assert_eq!(shown["diagnostics"][0]["code"], "AGENT_011");
    }

    /// GitHub #191: the status names a subscription sign-in with its last
    /// day, says 30 days before with the command that renews it, and names
    /// what goes first when a session would not get it.
    #[test]
    fn the_sign_in_line_names_its_day_and_what_goes_first() {
        let entry = v1::AgentDepot {
            agent: "claude".to_owned(),
            ..v1::AgentDepot::default()
        };
        let mut sign_in = v1::AgentSignIn {
            kind: "subscription".to_owned(),
            stored_on: "2026-12-13".to_owned(),
            valid_until: "2027-12-13".to_owned(),
            used: true,
            ..v1::AgentSignIn::default()
        };
        assert_eq!(
            sign_in_line(&entry, &sign_in),
            "  sign-in: signed in with a subscription, until 2027-12-13"
        );
        sign_in.expiring = true;
        assert_eq!(
            sign_in_line(&entry, &sign_in),
            "  sign-in: signed in with a subscription, until 2027-12-13; sign in again before \
             then: humanitl agents login claude"
        );
        sign_in.expiring = false;
        sign_in.used = false;
        "llm.endpoint".clone_into(&mut sign_in.used_instead);
        assert_eq!(
            sign_in_line(&entry, &sign_in),
            "  sign-in: signed in with a subscription, until 2027-12-13; not used while \
             llm.endpoint is set, which goes first"
        );
        sign_in.expired = true;
        assert!(sign_in_line(&entry, &sign_in).contains("ran out on 2027-12-13"));
    }

    /// GitHub #198: `--json` carries every field of the capabilities the
    /// RPC carries, with the login form as a word.
    #[test]
    fn the_json_carries_the_capabilities() {
        let capabilities = v1::AgentCapabilities {
            login_flow: v1::AgentLoginFlow::DeviceCode.into(),
            isolated_install: false,
            isolated_install_refused: "no pin".to_owned(),
            own_inference: true,
            needs_model_server: true,
            fullscreen_tui: true,
            docs_url: "https://example.test/docs".to_owned(),
            install_hint: "true".to_owned(),
            own_key: true,
            token_sign_in: true,
        };
        let shown = capabilities_json(&capabilities);
        assert_eq!(shown["token_sign_in"], true);
        assert_eq!(shown["login_flow"], "device_code");
        assert_eq!(shown["isolated_install"], false);
        assert_eq!(shown["isolated_install_refused"], "no pin");
        assert_eq!(shown["own_inference"], true);
        assert_eq!(shown["needs_model_server"], true);
        assert_eq!(shown["fullscreen_tui"], true);
        assert_eq!(shown["docs_url"], "https://example.test/docs");
        assert_eq!(shown["install_hint"], "true");
        assert_eq!(shown["own_key"], true);
        assert_eq!(
            shown.as_object().unwrap().len(),
            10,
            "one key per field of AgentCapabilities"
        );
        for (flow, word) in [
            (v1::AgentLoginFlow::Unspecified, "unspecified"),
            (v1::AgentLoginFlow::ApiKey, "api_key"),
            (v1::AgentLoginFlow::PastedCode, "pasted_code"),
            (v1::AgentLoginFlow::DeviceCode, "device_code"),
            (v1::AgentLoginFlow::TerminalPrompt, "terminal_prompt"),
        ] {
            assert_eq!(login_flow_word(flow), word);
        }
    }

    #[test]
    fn an_answer_without_a_run_is_an_old_daemon() {
        let status = v1::AgentsStatus {
            agents: vec![v1::AgentDepot {
                agent: "claude".to_owned(),
                ..v1::AgentDepot::default()
            }],
            ..v1::AgentsStatus::default()
        };
        let failure = maintenance_of(&status, "claude").unwrap_err();
        assert_eq!(failure.diagnostic.code, codes::IPC_006);
        assert!(
            failure.diagnostic.why.contains("1.52"),
            "{}",
            failure.diagnostic.why
        );
    }

    /// GitHub #203, #125: the version line says installed, newer and the
    /// switch; the line of an automatic update is quiet when it went
    /// through and names the way back in when it failed.
    #[test]
    fn the_status_names_a_newer_version_and_the_last_automatic_update() {
        let entry = v1::AgentDepot {
            agent: "claude".to_owned(),
            display_name: "Claude Code".to_owned(),
            version: "2.1.0".to_owned(),
            ..v1::AgentDepot::default()
        };
        let mut check = v1::AgentVersionCheck {
            mode: "off".to_owned(),
            available: true,
            ..v1::AgentVersionCheck::default()
        };
        assert_eq!(
            version_line(&entry, &check).unwrap(),
            "  version: 2.1.0; never checked, humanitl agents status --check asks now \
             (agents.auto_update = \"off\")"
        );
        check.latest = "2.2.0".to_owned();
        check.newer = true;
        check.checked_at = "2026-12-13T08:00:00Z".to_owned();
        assert_eq!(
            version_line(&entry, &check).unwrap(),
            "  version: 2.1.0, newer: 2.2.0 (checked 2026-12-13T08:00:00Z; \
             agents.auto_update = \"off\")"
        );
        check.available = false;
        assert!(version_line(&entry, &check).is_none());
        let done = v1::AgentAutoUpdate {
            state: "done".to_owned(),
            version: "2.2.0".to_owned(),
            previous: "2.1.0".to_owned(),
            at: "2026-12-13T08:01:12Z".to_owned(),
            ..v1::AgentAutoUpdate::default()
        };
        assert_eq!(
            auto_update_line(&entry, &done),
            "  Claude Code was updated to 2.2.0; previous version 2.1.0 kept \
             (2026-12-13T08:01:12Z)"
        );
        let failed = v1::AgentAutoUpdate {
            state: "failed".to_owned(),
            ..done
        };
        assert!(
            auto_update_line(&entry, &failed).contains(
                "2.1.0 keeps working. Try again: humanitl agents update claude --version 2.2.0"
            ),
            "{}",
            auto_update_line(&entry, &failed)
        );
    }
}
