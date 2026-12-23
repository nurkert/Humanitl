//! `humanitl setup` (GitHub #240, O.5 in #86): die erste Einrichtung im
//! Terminal, dieselben Schritte wie in der App (#234), und das Angebot eines
//! nackten `humanitl` auf einem Rechner, der noch nicht eingerichtet ist.
//!
//! Alles kommt aus `Onboarding` (#231): Stufen, Empfehlung, Agenten, ob
//! die Strecke schon lief. Geschrieben wird über `Agents.set_source`,
//! `Agents.install`, `LlmKey` mit `agent` und zuletzt `Onboarding.finish`,
//! das nur hebt, nie senkt (ADR-018). Endet damit der erste Lauf, wird der
//! gewählte Agent die Vorgabe neuer Projekte ([`preset`], GitHub #344).
//!
//! Drei Wege:
//!
//! - **Der Bildschirm** ([`crate::tui::setup`]) an einem Terminal auf
//!   `stdin` und `stdout`, ohne `--json` und ohne einen Schalter, der die
//!   Wahl trägt. Die Anmeldung mit Code aus dem Browser oder Gerätecode läuft
//!   im Terminal ihres Laufs, wie `humanitl agents login` (dieselbe
//!   Begleitung, [`crate::cmd::agents::login_attended`]); danach steht der
//!   Bildschirm wieder da. `Esc`, `q`, `Ctrl+C` und ein Signal beenden ihn:
//!   Nichts ist fertig, eine laufende Installation läuft im Dienst weiter,
//!   und die letzte Zeile sagt das.
//! - **Ohne Frage** sonst: Die Schalter tragen die Wahl, die Installationen
//!   laufen nacheinander, und angemeldet wird nicht; das Ergebnis nennt je
//!   Agent den Befehl dafür. Mit `--json` ein Objekt.
//! - **Ein Rechner, der schon eingerichtet ist**: der Stand, und am Terminal
//!   die Frage, ob die Strecke noch einmal läuft; `--again` ohne Frage. Ein
//!   neuer Lauf ruft zuerst `reset`, das keine Einstellung ändert.
//!
//! Das Angebot des nackten `humanitl` ([`offer`]) erscheint nur an einem
//! Terminal und nur, wenn der Dienst antwortet und die Strecke nicht lief;
//! sonst bleibt alles wie vorher, Hilfe und Exit-Code eingeschlossen.

use std::collections::BTreeMap;
use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::time::Duration;

use humanitl_config::MinIsolation;
use humanitl_config::isolation_levels::level_words;
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_ipc::client::Client;
use humanitl_ipc::onboarding::level_of;
use humanitl_ipc::v1;
use serde_json::{Value, json};

use crate::cli::SetupArgs;
use crate::cmd::{Context, EXIT_OK, EXIT_USER, Failure, from_proto, status_diagnostic};
use crate::tui::setup::{self as screen, Exit, SetupScreen, plan};
use crate::tui::signals::Signal;
use crate::tui::{Options, Outcome, TerminalGuard, Theme, Unavailable};

mod preset;

/// Die erste Minor des Vertrags, die `Onboarding` kennt (GitHub #231).
pub const ONBOARDING_MINOR: u32 = 70;

/// Exit-Code eines Abbruchs, wie eine Shell ihn für `SIGINT` meldet.
const EXIT_CANCELLED: u8 = 130;

/// Der Exit-Code nach `SIGHUP`: Das Terminal ist weg.
const HANGUP_EXIT: u8 = 129;

/// So oft fragt der Weg ohne Bildschirm nach dem Ende einer Installation.
pub(crate) const POLL: Duration = screen::POLL;

/// So lange darf das Angebot des nackten `humanitl` den Dienst fragen,
/// bevor es die Hilfe zeigt wie vorher.
pub(crate) const OFFER_WAIT: Duration = Duration::from_secs(3);

/// Führt `humanitl setup` aus.
///
/// # Errors
///
/// `DAEMON_001`, wenn kein Dienst antwortet; `CLI_004` für einen Dienst vor
/// Vertrag 1.70; `CONFIG_003` für einen unbekannten Agenten oder eine
/// Quelle, die für ihn nicht geht; der Befund des Dienstes, wenn er eine
/// Quelle, `reset` oder `finish` ablehnt; `TERM_003`, wenn das Terminal
/// mitten im Bildschirm versagt.
pub async fn run(ctx: &Context, args: &SetupArgs) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    require_onboarding(&mut client).await?;
    let mut status = onboarding(&mut client, status_op(None)).await?;
    let walk = walk_wanted(ctx.render.is_json(), crate::tui::available(), args);
    let first = !plan::needs_reset(&status);
    if !first {
        if !args.again {
            show_state(ctx, &status);
            if !walk || !ask_again() {
                return Ok(EXIT_OK);
            }
        }
        if !walk {
            refuse_unchosen(&status, args)?;
        }
        status = onboarding(
            &mut client,
            v1::onboarding_request::Op::Reset(v1::onboarding_request::Reset {}),
        )
        .await?;
    }
    let current = current_sources(&mut client).await;
    if walk {
        return Box::pin(walk_screen(ctx, &client, status, current, first)).await;
    }
    unattended(ctx, &mut client, status, &current, args, first).await
}

/// Ob der Bildschirm erscheint: an einem Terminal, ohne `--json` und ohne
/// einen Schalter, der die Wahl trägt.
const fn walk_wanted(json: bool, terminal: bool, args: &SetupArgs) -> bool {
    !json
        && terminal
        && args.level.is_none()
        && args.agents.is_empty()
        && args.sources.is_empty()
        && !args.skip
}

/// `CLI_004` für einen Dienst vor 1.70: Er kennt `Onboarding` nicht.
pub(crate) async fn require_onboarding(client: &mut Client) -> Result<(), Failure> {
    let info = client
        .get_info(())
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "GetInfo")))?
        .into_inner();
    crate::cmd::daemon::check_proto(&info)?;
    if info.proto_minor >= ONBOARDING_MINOR {
        return Ok(());
    }
    Err(Failure::new(
        Diagnostic::builder(codes::CLI_004, Severity::Error)
            .why(format!(
                "the background service speaks contract 1.{}, and the setup needs \
                 1.{ONBOARDING_MINOR}; nothing was changed. Restart the background service after \
                 the update",
                info.proto_minor
            ))
            .fix(FixAction::CopyCommand(
                humanitl_core::diagnostics::RESTART_DAEMON_COMMAND.to_owned(),
            ))
            .build(),
    ))
}

/// `status`, gemessen an `level`, in der vollen Form: Der Daemon misst die
/// Stufen neu.
pub(crate) fn status_op(level: Option<MinIsolation>) -> v1::onboarding_request::Op {
    v1::onboarding_request::Op::Status(v1::onboarding_request::Status {
        level: level.map_or(0, plan::wire),
        light: false,
    })
}

/// Eine Anfrage an `Onboarding`.
pub(crate) async fn onboarding(
    client: &mut Client,
    op: v1::onboarding_request::Op,
) -> Result<v1::OnboardingStatus, Failure> {
    client
        .onboarding(v1::OnboardingRequest { op: Some(op) })
        .await
        .map(tonic::Response::into_inner)
        .map_err(|status| Failure::new(status_diagnostic(&status, "Onboarding")))
}

/// Die wirksame Quelle je Agent aus `Agents.status`, ohne Frage nach
/// Versionen beim Anbieter. Ohne Antwort leer: Dann schreibt der Plan jede
/// gewählte Quelle, die nicht `host` ist.
pub(crate) async fn current_sources(client: &mut Client) -> BTreeMap<String, String> {
    let asked = client
        .agents(v1::AgentsRequest {
            op: Some(v1::agents_request::Op::Status(v1::agents_request::Status {
                check_versions: false,
                agent: String::new(),
            })),
        })
        .await;
    asked.map_or_else(
        |_| BTreeMap::new(),
        |answer| {
            answer
                .into_inner()
                .agents
                .into_iter()
                .map(|entry| (entry.agent, entry.source))
                .collect()
        },
    )
}

/// Der Name einer Stufe der Wire-Form.
pub(crate) fn level_name(raw: i32) -> String {
    level_of(raw).map_or_else(
        || "unknown".to_owned(),
        |level| level_words(level).name.to_owned(),
    )
}

/// Der Stand eines Rechners, der schon eingerichtet ist.
fn show_state(ctx: &Context, status: &v1::OnboardingStatus) {
    if ctx.render.is_json() {
        ctx.render.value(&json!({
            "finished": true,
            "at": status.finished.as_ref().map(|done| done.at.clone()),
            "level": status
                .finished
                .as_ref()
                .and_then(|done| level_of(done.level))
                .map(plan::level_word),
            "agents": status.agents.iter().map(|agent| json!({
                "agent": agent.agent,
                "presence": presence_word(agent),
                "signed_in": agent.signed_in,
                "uses_model_server": agent.uses_model_server,
                "uses_stored_key": agent.uses_stored_key,
            })).collect::<Vec<Value>>(),
        }));
        return;
    }
    let level = status
        .finished
        .as_ref()
        .map_or_else(|| "unknown".to_owned(), |done| level_name(done.level));
    ctx.render
        .line(&format!("Humanitl is set up: isolation level {level}."));
    for agent in &status.agents {
        let place = match presence_word(agent) {
            "depot" => "installed in isolation",
            "host" => "on this computer",
            _ => continue,
        };
        let signed = if agent.signed_in {
            ", signed in"
        } else if agent.uses_model_server {
            ", uses the model server"
        } else if agent.uses_stored_key {
            ", uses a stored access key"
        } else {
            ""
        };
        ctx.render.line(&format!(
            "  {}: {place}{signed}",
            crate::render::plain(&agent.display_name)
        ));
    }
    ctx.render
        .note("Walk through the setup again: humanitl setup --again");
}

/// Wo ein Agent liegt, als Wort.
fn presence_word(agent: &v1::OnboardingAgent) -> &'static str {
    if plan::in_depot(agent) {
        "depot" // terms: keep: the wire value of the source
    } else if plan::on_host(agent) {
        "host"
    } else {
        "none"
    }
}

/// Fragt am Terminal, ob die Strecke noch einmal läuft; nur `y` ist ja.
fn ask_again() -> bool {
    let mut stderr = std::io::stderr();
    let _ = write!(stderr, "Walk through the setup again? [y/N] ");
    let _ = stderr.flush();
    let mut answer = String::new();
    let _ = std::io::stdin().lock().read_line(&mut answer);
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

// ---------------------------------------------------------------------------
// Der Bildschirm
// ---------------------------------------------------------------------------

/// Zeigt den Bildschirm, bis die Strecke fertig ist oder endet; `first`, wenn
/// sie auf diesem Rechner noch nie lief.
async fn walk_screen(
    ctx: &Context,
    client: &Client,
    status: v1::OnboardingStatus,
    current: BTreeMap<String, String>,
    first: bool,
) -> Result<u8, Failure> {
    let (link, worker) = crate::cmd::settings::spawn_calls(client.clone());
    let mut screen = SetupScreen::new(link, status, current);
    let mut finisher = client.clone();
    let code = loop {
        let outcome = match tokio::task::block_in_place(|| present(&mut screen)) {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(error)) => return Err(Failure::new(terminal_failed(&error))),
            Err(unavailable) => {
                let found = match unavailable {
                    Unavailable::Unsuitable(found) => *found,
                    Unavailable::NoTerminal => {
                        terminal_failed(&std::io::Error::other("stdin or stdout is not a terminal"))
                    }
                    Unavailable::Failed(error) => terminal_failed(&error),
                };
                return Err(Failure::new(found));
            }
        };
        match outcome {
            Outcome::Done => {}
            Outcome::Interrupted => break ended(&screen, EXIT_CANCELLED),
            Outcome::Signal(signal) => {
                break ended(&screen, signal_code(signal));
            }
        }
        match screen.take_exit() {
            Exit::Cancel => break ended(&screen, EXIT_CANCELLED),
            Exit::Skip => {
                let level = plan::today(&screen_status(&screen));
                let done = match onboarding(&mut finisher, plan::finish_op(level, false)).await {
                    Ok(done) => done,
                    // Wie nach „Finish": Eine Stufe, die hier nicht startet,
                    // oder ein gesperrter Schlüssel bringt den Schritt der
                    // Stufe mit dem Grund zurück, statt den Befehl zu beenden.
                    Err(failure) if plan::back_to_level(failure.diagnostic.code.as_str()) => {
                        screen.refused(failure.diagnostic);
                        continue;
                    }
                    Err(failure) => return Err(failure),
                };
                ctx.render.line(&format!(
                    "Humanitl keeps the strict defaults: isolation level {}. Set it up later: \
                     humanitl setup",
                    done.finished
                        .as_ref()
                        .map_or_else(|| level_name(plan::wire(level)), |at| level_name(at.level))
                ));
                break EXIT_OK;
            }
            Exit::Finish(level) => {
                match onboarding(&mut finisher, plan::finish_op(level, true)).await {
                    Ok(done) => {
                        // Vor der Frage nach Updates, die auf den Menschen
                        // wartet: Die Vorgabe steht, auch wenn er sie abbricht.
                        let preset = if first {
                            preset::write(&mut finisher, &preset::of_screen(&screen)).await
                        } else {
                            Ok(None)
                        };
                        if let Err(found) = &preset {
                            crate::render::to_stderr(format_args!(
                                "{}",
                                crate::render::diagnostic_block(found)
                            ));
                        }
                        ask_agent_updates(&mut finisher, &done).await;
                        ready(ctx, &screen, &done, preset.ok().flatten());
                        break EXIT_OK;
                    }
                    Err(failure) if plan::back_to_level(failure.diagnostic.code.as_str()) => {
                        screen.refused(failure.diagnostic);
                    }
                    Err(failure) => screen.finish_failed(&failure.diagnostic),
                }
            }
            Exit::Login(agent) => {
                let attended = crate::cmd::agents::login_attended(ctx, &agent).await;
                let result = match attended {
                    Ok(EXIT_OK) => signed_in_now(&mut finisher, &agent).await,
                    Ok(code) if code > 128 => break ended(&screen, code),
                    Ok(_) => Err(not_signed_in(&agent)),
                    Err(failure) => Err(failure.diagnostic),
                };
                if let Some(found) = result.as_ref().err() {
                    crate::render::to_stderr(format_args!(
                        "{}",
                        crate::render::diagnostic_block(found)
                    ));
                }
                let failed = result.is_err();
                screen.signed_in(&agent, result);
                // GitHub #268: The line about a rejected code went out
                // between the screens and is gone with the terminal of the
                // run; the row of the agent says it again.
                if failed
                    && let Some(rejection) = crate::cmd::agents::ended_rejection(ctx, &agent).await
                {
                    screen.sign_in_rejected(&agent, rejection);
                }
            }
        }
    };
    drop(worker);
    Ok(code)
}

/// Die letzte Antwort, die der Bildschirm hält, für „Überspringen".
fn screen_status(screen: &SetupScreen) -> v1::OnboardingStatus {
    screen.status().clone()
}

/// Ob die Anmeldung, die eben im Terminal lief, gespeichert ist.
pub(crate) async fn signed_in_now(client: &mut Client, agent: &str) -> Result<(), Diagnostic> {
    let status = onboarding(client, status_op(None))
        .await
        .map_err(|failure| failure.diagnostic)?;
    if status
        .agents
        .iter()
        .any(|entry| entry.agent == agent && entry.signed_in)
    {
        Ok(())
    } else {
        Err(not_signed_in(agent))
    }
}

/// `AGENT_009`: Die Anmeldung kam nicht zustande.
pub(crate) fn not_signed_in(agent: &str) -> Diagnostic {
    Diagnostic::builder(codes::AGENT_009, Severity::Warning)
        .why(format!("{agent} is not signed in yet"))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents login {agent}"
        )))
        .build()
}

/// Die Zeile, wenn die Strecke endet, ohne fertig zu sein.
fn ended(screen: &SetupScreen, code: u8) -> u8 {
    // Nach `SIGHUP` ist das Terminal weg (GitHub #13).
    if code == HANGUP_EXIT {
        return code;
    }
    crate::render::to_stderr(format_args!(
        "[humanitl] setup ended; nothing was finished\n"
    ));
    if let Some(agent) = screen.running() {
        crate::render::to_stderr(format_args!(
            "[humanitl] the install of {agent} keeps running in the background service: \
             humanitl agents status {agent}\n"
        ));
    }
    code
}

/// Der Exit-Code eines Signals, `128 + n`.
fn signal_code(signal: Signal) -> u8 {
    crate::cmd::go::first_start::signalled(Some(signal)).unwrap_or(EXIT_CANCELLED)
}

/// Der Satz am Ende: die Stufe und der Befehl, mit dem der Agent startet;
/// `preset` ist der Agent, der eben die Vorgabe wurde.
fn ready(ctx: &Context, screen: &SetupScreen, done: &v1::OnboardingStatus, preset: Option<String>) {
    let level = done
        .finished
        .as_ref()
        .map_or_else(|| "unknown".to_owned(), |at| level_name(at.level));
    let chosen: Vec<String> = screen
        .chosen()
        .iter()
        .filter(|row| row.progress != screen::Progress::Skipped)
        .map(|row| row.agent.agent.clone())
        .collect();
    let agent = preset.unwrap_or_else(|| default_agent(ctx, &chosen));
    ctx.render.line(&format!(
        "Humanitl is set up with the isolation level {level}. Start an agent in a project \
         folder: humanitl go {agent}"
    ));
}

// ---------------------------------------------------------------------------
// Die Frage nach Updates der Agenten (GitHub #223)
// ---------------------------------------------------------------------------

/// Die Agenten, die die Frage nach Updates betrifft: jeder mit einer Kopie
/// in Isolation nach `finish`, ob dieser Lauf ihn gewählt, ausgelassen oder
/// vom Rechner gestartet hat. Genau diese Kopien prüft der Dienst in seinen
/// Runden; das Programm auf dem Rechner hält Humanitl nie aktuell, und ein
/// gescheiterter Lauf ohne Kopie steht nicht in der Liste.
fn update_agents(done: &v1::OnboardingStatus) -> Vec<&v1::OnboardingAgent> {
    done.agents
        .iter()
        .filter(|agent| agent.presence == v1::OnboardingPresence::Depot as i32)
        .collect()
}

/// Die Frage mit allen Hosts, die die Prüfung jedes Agenten erreichen kann,
/// und denen, die ein Update zwischen Sessions erreichen kann.
fn updates_question(agents: &[&v1::OnboardingAgent]) -> String {
    let hosts: String = agents
        .iter()
        .map(|agent| {
            if agent.version_check_hosts.is_empty() {
                format!(
                    "  {}: never asked, its vendor names no version\n",
                    agent.display_name
                )
            } else if agent.update_hosts.is_empty() {
                format!(
                    "  {}: a check contacts {}\n",
                    agent.display_name,
                    agent.version_check_hosts.join(", ")
                )
            } else {
                format!(
                    "  {}: a check contacts {}; an install between sessions contacts {}\n",
                    agent.display_name,
                    agent.version_check_hosts.join(", "),
                    agent.update_hosts.join(", ")
                )
            }
        })
        .collect();
    format!(
        "Keep the agents installed in isolation up to date? Off sends no request on its own.\n\
         {hosts}off (the default), notify (asks at most once a day) or install (between \
         sessions) [o/n/i]: "
    )
}

/// Der Wert von `agents.auto_update` zu einer Antwort; `None` für eine leere
/// oder unbekannte Antwort, die den Wert lässt, wie er steht.
pub(crate) fn updates_answer(answer: &str) -> Option<&'static str> {
    match answer.trim().to_ascii_lowercase().as_str() {
        "o" | "off" => Some("off"),
        "n" | "notify" => Some("notify"),
        "i" | "install" => Some("install"),
        _ => None,
    }
}

/// Fragt nach dem Ende der Einrichtung einmal, ob der Dienst die Agenten in
/// Isolation aktuell hält (GitHub #223), wie der Fertig-Bildschirm der App.
/// Ohne Kopie in Isolation und bei einem Dienst vor 1.73 fragt sie nicht;
/// unter einer Sperre der Firma nennt sie den gesperrten Wert. Eine leere
/// Antwort lässt den Wert, wie er steht (`off` auf einem frischen Rechner);
/// eine andere schreibt `agents.auto_update` mit `SetConfig`. Keine Anfrage
/// an einen Anbieter geht dabei hinaus.
async fn ask_agent_updates(client: &mut Client, done: &v1::OnboardingStatus) {
    let Some(updates) = done.agent_updates.as_ref() else {
        return;
    };
    let agents = update_agents(done);
    if agents.is_empty() {
        return;
    }
    if let Some(lock) = &updates.lock {
        crate::render::to_stderr(format_args!(
            "Agent updates: {}. Locked by your company: {}.\n",
            updates.mode, lock.locked_by
        ));
        return;
    }
    let mut stderr = std::io::stderr();
    let _ = write!(stderr, "{}", updates_question(&agents));
    let _ = stderr.flush();
    let Some(chosen) = read_line().await.as_deref().and_then(updates_answer) else {
        return;
    };
    if chosen == updates.mode {
        return;
    }
    let request = v1::SetConfigRequest {
        key: humanitl_ipc::onboarding::AUTO_UPDATE_KEY.to_owned(),
        value: chosen.to_owned(),
        expected_server: String::new(),
    };
    match client.set_config(request).await {
        Ok(_) => crate::render::to_stderr(format_args!("Agent updates: {chosen}.\n")),
        Err(status) => crate::render::to_stderr(format_args!(
            "{}",
            crate::render::diagnostic_block(&status_diagnostic(&status, "SetConfig"))
        )),
    }
}

/// Der Agent des Satzes am Ende: der eingestellte, wenn er gewählt wurde,
/// sonst der erste gewählte, ohne Wahl der eingestellte.
fn default_agent(ctx: &Context, chosen: &[String]) -> String {
    let configured = ctx
        .config()
        .map(|resolved| resolved.config.agent.adapter)
        .unwrap_or_default();
    if chosen.contains(&configured) || chosen.is_empty() {
        return configured;
    }
    chosen[0].clone()
}

/// Ein Durchgang des Bildschirms: Wächter auf, Schleife, Wächter zu.
fn present(screen: &mut SetupScreen) -> Result<std::io::Result<Outcome>, Unavailable> {
    let options = Options {
        min: screen::MIN,
        mouse: false,
        without_tui: screen::WITHOUT_TUI,
    };
    let mut guard = TerminalGuard::enter(&options)?;
    let outcome = crate::tui::run(&mut guard, screen, Theme::from_env(), screen::MIN);
    // Nach `SIGHUP` gibt es das Terminal nicht mehr: Rohmodus zurück, aber
    // keine Folge zum Verlassen des Schirms (GitHub #13).
    if matches!(outcome, Ok(Outcome::Signal(Signal::HangUp))) {
        guard.abandon();
    }
    drop(guard);
    Ok(outcome)
}

/// `TERM_003`: Das Terminal ließ sich nicht setzen oder nicht mehr
/// beschreiben.
fn terminal_failed(error: &std::io::Error) -> Diagnostic {
    Diagnostic::builder(codes::TERM_003, Severity::Error)
        .why(format!(
            "the setup screen could not use this terminal: {error}"
        ))
        .fix(FixAction::CopyCommand(screen::WITHOUT_TUI.to_owned()))
        .build()
}

// ---------------------------------------------------------------------------
// Ohne Frage
// ---------------------------------------------------------------------------

/// Was aus einem Agenten ohne Frage wurde.
struct Done {
    choice: plan::AgentChoice,
    /// `done`, `failed` oder `not needed`.
    install: &'static str,
    version: String,
    found: Option<Diagnostic>,
}

/// Die Strecke ohne Bildschirm: Schalter statt Fragen, keine Anmeldung;
/// `first`, wenn sie auf diesem Rechner noch nie lief.
async fn unattended(
    ctx: &Context,
    client: &mut Client,
    status: v1::OnboardingStatus,
    current: &BTreeMap<String, String>,
    args: &SetupArgs,
    first: bool,
) -> Result<u8, Failure> {
    refuse_unchosen(&status, args)?;
    let level = chosen_level(&status, args)?;
    let measured = onboarding(client, status_op(Some(level))).await?;
    // Vor jedem Schreiben: Eine Stufe, die hier nicht startet, endet mit
    // ihrem Grund, ohne Quelle, Installation oder `finish`.
    if let Some(refused) = unstartable(&measured, level) {
        return Err(Failure::new(refused));
    }
    // Eine Stufe unter den Einstellungen lehnt `finish` ab, ohne etwas zu
    // schreiben; gefragt wird, bevor eine Quelle geschrieben oder ein Agent
    // installiert ist (GitHub #321).
    if by_hand(args) && plan::below_the_settings(&measured, level) {
        onboarding(client, plan::finish_op(level, true)).await?;
    }
    let chosen = plan::choices_from_flags(&measured, &args.paired, args.source_for_all.as_deref())
        .map_err(|why| {
            Failure::new(
                Diagnostic::builder(codes::CONFIG_003, Severity::Error)
                    .why(format!("{why}; nothing was changed"))
                    .fix(FixAction::CopyCommand("humanitl agents status".to_owned()))
                    .build(),
            )
        })?;
    let planned = plan::plan(&measured, current, &chosen);
    for choice in &planned.sources {
        client
            .agents(v1::AgentsRequest {
                op: Some(v1::agents_request::Op::SetSource(
                    v1::agents_request::SetSource {
                        agent: choice.agent.clone(),
                        source: choice.source.clone(),
                    },
                )),
            })
            .await
            .map_err(|status| Failure::new(status_diagnostic(&status, "Agents")))?;
    }
    let results = install_all(ctx, chosen, &planned.installs).await;
    let finished = onboarding(client, plan::finish_op(level, by_hand(args))).await;
    let after = match &finished {
        Ok(done) => done.clone(),
        Err(_) => onboarding(client, status_op(Some(level)))
            .await
            .unwrap_or(measured),
    };
    // Ohne `--agent` und mit `--skip` gibt es keine Wahl und nichts zu
    // schreiben.
    let preset = if first && finished.is_ok() {
        preset::write(client, &preset::of_flags(&results, &after)).await
    } else {
        Ok(None)
    };
    report(
        ctx,
        level,
        &results,
        &after,
        finished.as_ref().err(),
        &preset,
    );
    let failed = results.iter().any(|done| done.install == "failed");
    match finished {
        Err(failure) if !ctx.render.is_json() => Err(failure),
        Err(failure) => Ok(failure.exit.max(EXIT_USER)),
        Ok(_) if failed => Ok(EXIT_USER),
        Ok(_) => Ok(EXIT_OK),
    }
}

/// Ob der Aufruf die Stufe selbst nennt; `--skip` lässt alles, wie es ist.
const fn by_hand(args: &SetupArgs) -> bool {
    args.level.is_some() && !args.skip
}

/// Lehnt einen Aufruf ohne gewählte Stufe ab, solange die Konfiguration die
/// entfallene nennt (GitHub #297), vor jedem Schreiben: Ersetzen kann sie nur
/// eine Wahl, und hier fragt niemand danach. Steht sie an einer Stelle, die
/// `finish` nicht schreibt, etwa in der Umgebung des Dienstes, hilft auch
/// `--level` nicht ([`plan::level_blocked`]).
fn refuse_unchosen(status: &v1::OnboardingStatus, args: &SetupArgs) -> Result<(), Failure> {
    match status.removed_level.as_ref().and_then(from_proto) {
        Some(removed) if !by_hand(args) || plan::level_blocked(status) => {
            Err(Failure::new(removed))
        }
        _ => Ok(()),
    }
}

/// Die Stufe ohne Bildschirm: mit `--skip` die von heute, sonst `--level`,
/// sonst die empfohlene.
fn chosen_level(status: &v1::OnboardingStatus, args: &SetupArgs) -> Result<MinIsolation, Failure> {
    if args.skip {
        return Ok(plan::today(status));
    }
    if let Some(word) = &args.level {
        return MinIsolation::parse(word).ok_or_else(|| {
            Failure::new(
                Diagnostic::builder(codes::CONFIG_003, Severity::Error)
                    .why(format!("{word:?} is no isolation level"))
                    .build(),
            )
        });
    }
    plan::recommended(status).ok_or_else(|| Failure::new(no_level(status)))
}

/// Why the setup recommends no level. Where one starts here, the minimum
/// asks for "Own kernel" and only the agent it could start is missing
/// (GitHub #321).
fn no_level(status: &v1::OnboardingStatus) -> Diagnostic {
    let starts = plan::levels(status)
        .iter()
        .any(|choice| choice.level == MinIsolation::Kernel && choice.available);
    let found = Diagnostic::builder(codes::SANDBOX_056, Severity::Error);
    if starts {
        return found
            .why(
                "the settings ask for the isolation level \"Own kernel\", and no agent on this \
                 computer starts there; an agent installed in isolation cannot yet. Install an \
                 agent on this computer first, then run the setup again; nothing was written"
                    .to_owned(),
            )
            .build();
    }
    found
        .why(
            "no isolation level that the settings allow starts on this computer; nothing was \
             written"
                .to_owned(),
        )
        .fix(FixAction::CopyCommand("humanitl doctor".to_owned()))
        .build()
}

/// `SANDBOX_056`, wenn kein Backend dieser oder einer stärkeren Stufe hier
/// startet; der Grund ist der der Stufe selbst, wenn die Liste sie kennt.
/// Der Daemon prüft in `finish` dasselbe; hier geschieht es, bevor eine
/// Quelle geschrieben oder ein Agent installiert ist.
fn unstartable(measured: &v1::OnboardingStatus, level: MinIsolation) -> Option<Diagnostic> {
    let levels = plan::levels(measured);
    if levels
        .iter()
        .any(|choice| choice.level >= level && choice.available)
    {
        return None;
    }
    let reason = levels
        .iter()
        .find(|choice| choice.level == level)
        .map_or_else(
            || "no sandbox backend of this level is known on this computer".to_owned(),
            |choice| choice.reason.clone(),
        );
    Some(
        Diagnostic::builder(codes::SANDBOX_056, Severity::Error)
            .why(format!(
                "the isolation level {} does not start here: {reason}; nothing was written",
                level.as_str()
            ))
            .fix(FixAction::CopyCommand("humanitl doctor".to_owned()))
            .build(),
    )
}

/// Installiert die geplanten Agenten nacheinander, ohne Terminal.
async fn install_all(
    ctx: &Context,
    chosen: Vec<plan::AgentChoice>,
    installs: &[String],
) -> Vec<Done> {
    let mut results = Vec::new();
    for choice in chosen {
        if !installs.contains(&choice.agent) {
            results.push(Done {
                choice,
                install: "not needed",
                version: String::new(),
                found: None,
            });
            continue;
        }
        if !ctx.render.is_json() {
            ctx.render
                .note(&format!("Installing {} in isolation…", choice.agent));
        }
        let outcome = crate::cmd::agents::install_and_wait(ctx, &choice.agent, POLL).await;
        results.push(match outcome {
            Ok(run) if run.state == plan::DONE => Done {
                choice,
                install: "done",
                version: run.version,
                found: None,
            },
            Ok(run) => Done {
                found: Some(
                    run.diagnostics
                        .iter()
                        .find_map(from_proto)
                        .unwrap_or_else(|| no_result(&choice.agent)),
                ),
                choice,
                install: "failed",
                version: String::new(),
            },
            Err(failure) => Done {
                choice,
                install: "failed",
                version: String::new(),
                found: Some(failure.diagnostic),
            },
        });
    }
    results
}

/// `AGENT_011`: Der Lauf endete ohne Ergebnis.
fn no_result(agent: &str) -> Diagnostic {
    Diagnostic::builder(codes::AGENT_011, Severity::Error)
        .why(format!(
            "the install of {agent} ended without a result; nothing was taken over"
        ))
        .build()
}

/// Der Befehl, mit dem sich ein Agent danach anmeldet; `None`, wenn er sich
/// beim ersten Start selbst anmeldet oder ihm keine Anmeldung fehlt
/// ([`plan::needs_no_sign_in`]).
fn sign_in_command(agent: &v1::OnboardingAgent) -> Option<String> {
    if plan::needs_no_sign_in(agent) {
        return None;
    }
    match v1::AgentLoginFlow::try_from(agent.login_flow).unwrap_or(v1::AgentLoginFlow::Unspecified)
    {
        v1::AgentLoginFlow::ApiKey => Some(format!("humanitl agents key set {}", agent.agent)),
        v1::AgentLoginFlow::PastedCode | v1::AgentLoginFlow::DeviceCode => {
            Some(format!("humanitl agents login {}", agent.agent))
        }
        v1::AgentLoginFlow::TerminalPrompt | v1::AgentLoginFlow::Unspecified => None,
    }
}

/// Das Ergebnis ohne Bildschirm: ein Objekt mit `--json`, sonst Zeilen.
/// `preset` ist der Agent, der eben die Vorgabe wurde, oder warum der Dienst
/// sie ablehnte; der Befund ändert nichts daran, dass die Einrichtung fertig
/// ist.
fn report(
    ctx: &Context,
    level: MinIsolation,
    results: &[Done],
    after: &v1::OnboardingStatus,
    refused: Option<&Failure>,
    preset: &Result<Option<String>, Diagnostic>,
) {
    let entry = |id: &str| after.agents.iter().find(|agent| agent.agent == id);
    if ctx.render.is_json() {
        let finished_level = after
            .finished
            .as_ref()
            .and_then(|done| level_of(done.level))
            .unwrap_or(level);
        ctx.render.value(&json!({
            "level": plan::level_word(finished_level),
            "finished": refused.is_none() && after.finished.is_some(),
            "agents": results.iter().map(|done| {
                let agent = entry(&done.choice.agent);
                // Ein gescheitertes Install meldet sich nicht an.
                let sign_in = agent
                    .filter(|_| done.install != "failed")
                    .and_then(sign_in_command);
                json!({
                    "agent": done.choice.agent,
                    "source": done.choice.source,
                    "install": done.install,
                    "version": done.version,
                    "signed_in": agent.is_some_and(|agent| agent.signed_in),
                    "uses_model_server": agent.is_some_and(|agent| agent.uses_model_server),
                    "uses_stored_key": agent.is_some_and(|agent| agent.uses_stored_key),
                    "sign_in": sign_in,
                    "diagnostics": done
                        .found
                        .iter()
                        .map(crate::render::diagnostic_json)
                        .collect::<Vec<Value>>(),
                })
            }).collect::<Vec<Value>>(),
            "diagnostics": refused
                .map(|failure| &failure.diagnostic)
                .into_iter()
                .chain(preset.as_ref().err())
                .map(crate::render::diagnostic_json)
                .collect::<Vec<Value>>(),
        }));
        return;
    }
    for done in results {
        let agent = entry(&done.choice.agent);
        let name = agent.map_or_else(
            || done.choice.agent.clone(),
            |agent| crate::render::plain(&agent.display_name),
        );
        let place = crate::tui::setup::view::source_words(&done.choice.source);
        let line = match done.install {
            "done" => format!("{name}: installed in isolation, version {}", done.version),
            "failed" => format!("{name}: the install failed"),
            _ => format!("{name}: {place}"),
        };
        ctx.render.line(&line);
        if let Some(found) = &done.found {
            ctx.render.diagnostic(found);
        }
        if done.install != "failed"
            && let Some(command) = agent.and_then(sign_in_command)
        {
            ctx.render.line(&format!("  sign in: {command}"));
        }
    }
    if let Err(found) = preset {
        ctx.render.diagnostic(found);
    }
    if refused.is_none() {
        let finished = after.finished.as_ref().map_or_else(
            || level_name(plan::wire(level)),
            |done| level_name(done.level),
        );
        let chosen: Vec<String> = results
            .iter()
            .filter(|done| done.install != "failed")
            .map(|done| done.choice.agent.clone())
            .collect();
        ctx.render.line(&format!(
            "Humanitl is set up with the isolation level {finished}. Start an agent in a project \
             folder: humanitl go {}",
            preset
                .as_ref()
                .ok()
                .and_then(Clone::clone)
                .unwrap_or_else(|| default_agent(ctx, &chosen))
        ));
    }
}

// ---------------------------------------------------------------------------
// Das Angebot des nackten `humanitl`
// ---------------------------------------------------------------------------

/// Stellt am Terminal eine Frage mit Vorgabe ja (`[Y/n]`) auf `stderr` und
/// liest die Antwort von `stdin`, ohne einen Faden der Laufzeit zu
/// blockieren: leer, `y` und `yes` sind ja. `None`, wenn keine Zeile kam.
/// Geteilt vom Angebot des nackten `humanitl` und dem von `go` (GitHub #242).
pub(crate) async fn ask_yes_no(question: &str) -> Option<bool> {
    let mut stderr = std::io::stderr();
    let _ = write!(stderr, "{question}");
    let _ = stderr.flush();
    let answer = read_line().await?;
    Some(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "" | "y" | "yes"
    ))
}

/// Liest eine Zeile von `stdin`, ohne einen Faden der Laufzeit zu
/// blockieren. `None`, wenn keine Zeile kam.
async fn read_line() -> Option<String> {
    tokio::task::spawn_blocking(|| {
        let mut answer = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut answer)
            .ok()
            .filter(|read| *read > 0)
            .map(|_| answer)
    })
    .await
    .ok()
    .flatten()
}

/// `humanitl` ohne Argumente an einem Terminal eines Rechners, der noch
/// nicht eingerichtet ist: eine Zeile bietet die Einrichtung an. `Some` mit
/// dem Exit-Code, wenn sie lief; `None` überall sonst, und der Aufrufer
/// zeigt die Hilfe wie vorher.
///
/// Kein Terminal auf `stdin`, `stdout` und `stderr`, kein Dienst, ein Dienst
/// vor 1.70, eine Antwort ohne Stand (`UNIMPLEMENTED`, `IPC_006`) oder eine
/// Strecke, die schon lief: keine Zeile, keine Frage. Ein Skript sieht so
/// nie etwas anderes als vorher.
///
/// Die Frage nach dem Stand geht über [`Context::connect`] und weckt damit
/// einen per Socket aktivierten Dienst, der noch schläft. Das ist gewollt:
/// Gerade ein frisch installierter Rechner, auf dem der Dienst noch nie lief,
/// soll das Angebot bekommen. Geweckt wird nur am Terminal, nie in einem
/// Skript ohne Terminal, und die Frist von 3 s gilt für Wecken und Antwort
/// zusammen.
pub async fn offer(ctx: &Context) -> Option<u8> {
    if !crate::tui::available() || !std::io::stderr().is_terminal() {
        return None;
    }
    let unfinished = tokio::time::timeout(OFFER_WAIT, async {
        let mut client = ctx.connect().await.ok()?;
        require_onboarding(&mut client).await.ok()?;
        let status = onboarding(&mut client, status_op(None)).await.ok()?;
        status.finished.is_none().then_some(())
    })
    .await
    .ok()
    .flatten();
    unfinished?;
    if !ask_yes_no("Humanitl is not set up yet. Set it up now? [Y/n] ").await? {
        return None;
    }
    Some(match Box::pin(run(ctx, &SetupArgs::default())).await {
        Ok(code) => code,
        Err(failure) => {
            ctx.render.diagnostic(&failure.diagnostic);
            failure.exit
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// Der Bildschirm nur an einem Terminal, ohne `--json` und ohne einen
    /// Schalter, der die Wahl trägt.
    #[test]
    fn the_walk_needs_a_terminal_and_no_choice_on_the_command_line() {
        let none = SetupArgs::default();
        assert!(walk_wanted(false, true, &none));
        assert!(!walk_wanted(true, true, &none), "--json");
        assert!(!walk_wanted(false, false, &none), "no terminal");
        let level = SetupArgs {
            level: Some("namespaces".to_owned()),
            ..SetupArgs::default()
        };
        assert!(!walk_wanted(false, true, &level), "--level");
        let skip = SetupArgs {
            skip: true,
            ..SetupArgs::default()
        };
        assert!(!walk_wanted(false, true, &skip), "--skip");
        let again = SetupArgs {
            again: true,
            ..SetupArgs::default()
        };
        assert!(walk_wanted(false, true, &again), "--again walks");
    }

    /// Without a recommendation the sentence names what is missing (GitHub
    /// #321): the agent, where "Own kernel" starts, and the computer, where
    /// it does not.
    #[test]
    fn a_minimum_no_agent_reaches_asks_for_an_agent() {
        let status = |kernel: bool| v1::OnboardingStatus {
            backends: Some(v1::SandboxBackendList {
                backends: vec![v1::SandboxBackend {
                    isolation_level: v1::IsolationLevel::Kernel as i32,
                    available: kernel,
                    ..v1::SandboxBackend::default()
                }],
                ..v1::SandboxBackendList::default()
            }),
            ..v1::OnboardingStatus::default()
        };
        let args = SetupArgs::default();
        let agent = chosen_level(&status(true), &args).unwrap_err().diagnostic;
        assert_eq!(agent.code, codes::SANDBOX_056);
        assert!(
            agent
                .why
                .contains("Install an agent on this computer first"),
            "{}",
            agent.why
        );
        let computer = chosen_level(&status(false), &args).unwrap_err().diagnostic;
        assert!(
            computer.why.contains("starts on this computer"),
            "{}",
            computer.why
        );
    }

    /// Der Befehl der Anmeldung je Form; keiner für einen angemeldeten
    /// Agenten und einen, der beim ersten Start selbst fragt.
    #[test]
    fn the_sign_in_command_follows_the_flow() {
        let agent = |flow: v1::AgentLoginFlow, signed_in: bool| v1::OnboardingAgent {
            agent: "x".to_owned(),
            login_flow: flow as i32,
            signed_in,
            ..v1::OnboardingAgent::default()
        };
        assert_eq!(
            sign_in_command(&agent(v1::AgentLoginFlow::PastedCode, false)).as_deref(),
            Some("humanitl agents login x")
        );
        assert_eq!(
            sign_in_command(&agent(v1::AgentLoginFlow::DeviceCode, false)).as_deref(),
            Some("humanitl agents login x")
        );
        assert_eq!(
            sign_in_command(&agent(v1::AgentLoginFlow::ApiKey, false)).as_deref(),
            Some("humanitl agents key set x")
        );
        assert_eq!(
            sign_in_command(&agent(v1::AgentLoginFlow::TerminalPrompt, false)),
            None
        );
        assert_eq!(
            sign_in_command(&agent(v1::AgentLoginFlow::PastedCode, true)),
            None
        );
        // The configured model server needs no sign-in (GitHub #320).
        let served = v1::OnboardingAgent {
            uses_model_server: true,
            ..agent(v1::AgentLoginFlow::ApiKey, false)
        };
        assert_eq!(sign_in_command(&served), None);
        // Nor does a stored access key.
        let keyed = v1::OnboardingAgent {
            uses_model_server: false,
            uses_stored_key: true,
            ..served
        };
        assert_eq!(sign_in_command(&keyed), None);
    }

    /// The answer to the question about agent updates (GitHub #223): an
    /// empty or unknown answer keeps the value that stands.
    #[test]
    fn the_updates_answer_keeps_the_value_unless_one_is_named() {
        assert_eq!(updates_answer(""), None);
        assert_eq!(updates_answer("\n"), None);
        assert_eq!(updates_answer("yes"), None);
        assert_eq!(updates_answer("o"), Some("off"));
        assert_eq!(updates_answer(" Notify\n"), Some("notify"));
        assert_eq!(updates_answer("i"), Some("install"));
        assert_eq!(updates_answer("install"), Some("install"));
    }

    /// The question names every host each agent's check may contact, the
    /// hosts an install between sessions may contact, and an agent without
    /// a check as never asked.
    #[test]
    fn the_updates_question_names_each_host() {
        let with = v1::OnboardingAgent {
            display_name: "Alpha".to_owned(),
            version_check_hosts: vec![
                "versions.example.org".to_owned(),
                "downloads.example.org".to_owned(),
            ],
            update_hosts: vec!["downloads.example.org".to_owned()],
            ..v1::OnboardingAgent::default()
        };
        let without = v1::OnboardingAgent {
            display_name: "Beta".to_owned(),
            ..v1::OnboardingAgent::default()
        };
        let text = updates_question(&[&with, &without]);
        assert!(
            text.contains(
                "Alpha: a check contacts versions.example.org, downloads.example.org; \
                 an install between sessions contacts downloads.example.org"
            ),
            "{text}"
        );
        assert!(text.contains("Beta: never asked"), "{text}");
        assert!(text.contains("[o/n/i]"), "{text}");
    }

    /// Every agent with a copy in isolation after `finish` is asked about
    /// (GitHub #223), also one an earlier run installed and this run did not
    /// choose; the program on this computer and a failed install without a
    /// copy are not.
    #[test]
    fn every_copy_in_isolation_is_asked_about() {
        let agent = |id: &str, presence: v1::OnboardingPresence| v1::OnboardingAgent {
            agent: id.to_owned(),
            presence: presence as i32,
            ..v1::OnboardingAgent::default()
        };
        let done = v1::OnboardingStatus {
            agents: vec![
                agent("earlier", v1::OnboardingPresence::Depot),
                agent("host", v1::OnboardingPresence::Host),
                agent("failed", v1::OnboardingPresence::None),
                agent("now", v1::OnboardingPresence::Depot),
            ],
            ..v1::OnboardingStatus::default()
        };
        let asked: Vec<&str> = update_agents(&done)
            .iter()
            .map(|agent| agent.agent.as_str())
            .collect();
        assert_eq!(asked, ["earlier", "now"]);
    }
}
