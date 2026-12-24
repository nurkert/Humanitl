//! Tests des Bildschirms von `humanitl setup` gegen eine Gegenseite, die die
//! Anfragen der Leitung aufzeichnet und beantwortet (GitHub #240). Ein
//! echtes Terminal und ein echter Daemon kommen nie vor.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use humanitl_config::MinIsolation;
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, Severity};
use humanitl_ipc::v1;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::plan::{self, DEPOT, HOST};
use super::{Exit, Progress, SetupScreen, Step};
use crate::tui::frame::Theme;
use crate::tui::screen::{Flow, Screen};
use crate::tui::settings::link::{self, Answer, Far, Reply, Request};

fn backend(level: MinIsolation, available: bool, selected: bool) -> v1::SandboxBackend {
    v1::SandboxBackend {
        name: level.as_str().to_owned(),
        isolation_level: plan::wire(level),
        available,
        selected,
        diagnostics: if available {
            Vec::new()
        } else {
            vec![v1::Diagnostic {
                code: "SANDBOX_045".to_owned(),
                why: "this computer has no KVM".to_owned(),
                ..v1::Diagnostic::default()
            }]
        },
    }
}

fn agent(
    id: &str,
    presence: v1::OnboardingPresence,
    flow: v1::AgentLoginFlow,
) -> v1::OnboardingAgent {
    v1::OnboardingAgent {
        agent: id.to_owned(),
        display_name: id.to_owned(),
        presence: presence as i32,
        login_flow: flow as i32,
        about: format!("{id} is a stand-in"),
        ..v1::OnboardingAgent::default()
    }
}

/// Zwei Stufen, die Kernel-Stufe startet nicht; drei Agenten: einer auf dem
/// Rechner, zwei nirgends.
fn status() -> v1::OnboardingStatus {
    v1::OnboardingStatus {
        backends: Some(v1::SandboxBackendList {
            backends: vec![
                backend(MinIsolation::Namespaces, true, true),
                backend(MinIsolation::Kernel, false, false),
            ],
            min_isolation: plan::wire(MinIsolation::Policy),
            auto_backend: "namespaces".to_owned(),
        }),
        recommended: plan::wire(MinIsolation::Namespaces),
        agents: vec![
            agent(
                "host-agent",
                v1::OnboardingPresence::Host,
                v1::AgentLoginFlow::TerminalPrompt,
            ),
            agent(
                "key-agent",
                v1::OnboardingPresence::None,
                v1::AgentLoginFlow::ApiKey,
            ),
            agent(
                "code-agent",
                v1::OnboardingPresence::None,
                v1::AgentLoginFlow::PastedCode,
            ),
        ],
        finished: None,
        agent_updates: None,
        removed_level: None,
    }
}

/// Die Gegenseite: zeichnet jede Anfrage auf; Installationen laufen, bis
/// `finish_runs` sie beendet.
struct Daemon {
    far: Far,
    calls: Vec<String>,
    status: v1::OnboardingStatus,
    runs: BTreeMap<String, String>,
    /// Der Zustand, mit dem ein Lauf in der Antwort auf `install` steht.
    install_state: String,
    /// Ob `install` abgelehnt wird.
    refuse_install: bool,
    /// Was die Antwort auf `LlmKey(Set)` dazu sagt.
    key_notes: Vec<v1::Diagnostic>,
}

impl Daemon {
    fn new(far: Far) -> Self {
        Self {
            far,
            calls: Vec::new(),
            status: status(),
            runs: BTreeMap::new(),
            install_state: plan::RUNNING.to_owned(),
            refuse_install: false,
            key_notes: Vec::new(),
        }
    }

    fn with_runs(&self) -> v1::OnboardingStatus {
        let mut status = self.status.clone();
        for entry in &mut status.agents {
            if let Some(state) = self.runs.get(&entry.agent) {
                entry.maintenance = Some(v1::AgentMaintenance {
                    sandbox_id: format!("m-{}", entry.agent),
                    task: "install".to_owned(),
                    state: state.clone(),
                    progress: "step 1".to_owned(),
                    ..v1::AgentMaintenance::default()
                });
                if state == plan::DONE {
                    entry.presence = v1::OnboardingPresence::Depot as i32;
                }
            }
        }
        status
    }

    /// Beantwortet alles, was ansteht.
    fn serve(&mut self) {
        while let Ok(call) = self.far.calls.try_recv() {
            let result = match &call.request {
                Request::Onboarding(v1::OnboardingRequest {
                    op: Some(v1::onboarding_request::Op::Finish(asked)),
                }) => {
                    self.calls.push(format!("finish {}", asked.level_chosen));
                    Err(Diagnostic::builder(codes::SANDBOX_056, Severity::Error)
                        .why("the settings ask for more".to_owned())
                        .build())
                }
                Request::Onboarding(asked) => {
                    self.calls.push(match &asked.op {
                        Some(v1::onboarding_request::Op::Status(asked)) if asked.light => {
                            "onboarding.status light".to_owned()
                        }
                        Some(v1::onboarding_request::Op::Status(_)) => {
                            "onboarding.status".to_owned()
                        }
                        _ => "onboarding.other".to_owned(),
                    });
                    Ok(Answer::Onboarding(self.with_runs()))
                }
                Request::Agents(asked) => match &asked.op {
                    Some(v1::agents_request::Op::SetSource(set)) => {
                        self.calls
                            .push(format!("set_source {} {}", set.agent, set.source));
                        Ok(Answer::Agents(v1::AgentsStatus::default()))
                    }
                    Some(v1::agents_request::Op::Install(wish)) => {
                        self.calls.push(format!("install {}", wish.agent));
                        if self.refuse_install {
                            let _ = self.far.replies.send(Reply {
                                row: call.row,
                                result: Err(Diagnostic::builder(codes::AGENT_011, Severity::Error)
                                    .why("refused".to_owned())
                                    .build()),
                            });
                            continue;
                        }
                        self.runs
                            .insert(wish.agent.clone(), self.install_state.clone());
                        let mut answer = v1::AgentsStatus::default();
                        answer.agents.push(v1::AgentDepot {
                            agent: wish.agent.clone(),
                            maintenance: self
                                .with_runs()
                                .agents
                                .iter()
                                .find(|entry| entry.agent == wish.agent)
                                .and_then(|entry| entry.maintenance.clone()),
                            ..v1::AgentDepot::default()
                        });
                        Ok(Answer::Agents(answer))
                    }
                    _ => Ok(Answer::Agents(v1::AgentsStatus::default())),
                },
                Request::LlmKey(asked) => {
                    self.calls.push(format!("llm_key {}", asked.agent));
                    Ok(Answer::Key(v1::LlmKeyStatus {
                        set: true,
                        diagnostics: self.key_notes.clone(),
                        ..v1::LlmKeyStatus::default()
                    }))
                }
                _ => Ok(Answer::Written),
            };
            let _ = self.far.replies.send(Reply {
                row: call.row,
                result,
            });
        }
    }

    /// Beendet jeden laufenden Lauf mit `state`.
    fn finish_runs(&mut self, state: &str) {
        for run in self.runs.values_mut() {
            if run == plan::RUNNING {
                state.clone_into(run);
            }
        }
    }
}

fn press(screen: &mut SetupScreen, code: KeyCode) -> Flow {
    screen.on_event(&Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
}

/// Lässt Bildschirm und Gegenseite reden, bis nichts mehr kommt.
fn settle(screen: &mut SetupScreen, daemon: &mut Daemon) {
    for _ in 0..8 {
        daemon.serve();
        screen.changed();
    }
}

fn screen() -> (SetupScreen, Daemon) {
    let (link, far) = link::pair();
    let current = BTreeMap::from([
        ("host-agent".to_owned(), HOST.to_owned()),
        ("key-agent".to_owned(), HOST.to_owned()),
        ("code-agent".to_owned(), HOST.to_owned()),
    ]);
    (SetupScreen::new(link, status(), current), Daemon::new(far))
}

/// Zeichnet einmal, damit kein Schritt beim Zeichnen scheitert.
fn draw(screen: &mut SetupScreen) -> String {
    let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
    terminal
        .draw(|frame| screen.draw(frame, Theme::from_no_color(Some("1".as_ref()))))
        .unwrap();
    let buffer = terminal.backend().buffer().clone();
    buffer
        .content()
        .chunks(80)
        .map(|row| {
            row.iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
        })
        .collect::<Vec<String>>()
        .join("\n")
}

/// Bis zum Schritt „Installieren" mit dem Agenten vom Rechner und den
/// beiden anderen, die Stufe die empfohlene.
fn to_install(screen: &mut SetupScreen, daemon: &mut Daemon) {
    press(screen, KeyCode::Enter);
    assert_eq!(screen.step(), Step::Level);
    assert!(draw(screen).contains("(recommended)"));
    press(screen, KeyCode::Enter);
    settle(screen, daemon);
    assert_eq!(screen.step(), Step::Agents);
    press(screen, KeyCode::Down);
    press(screen, KeyCode::Char(' '));
    press(screen, KeyCode::Down);
    press(screen, KeyCode::Char(' '));
    assert!(
        daemon
            .calls
            .iter()
            .all(|call| !call.starts_with("set_source")),
        "nothing is written before Enter: {:?}",
        daemon.calls
    );
    press(screen, KeyCode::Enter);
    settle(screen, daemon);
    assert_eq!(screen.step(), Step::Install);
}

/// Die ganze Strecke: Die Quelle wird nur für die zwei Agenten geschrieben,
/// deren Quelle sich ändert; installiert wird einer nach dem anderen, der
/// vom Rechner nicht; der Schlüssel geht an `LlmKey` mit dem Agenten; „Later"
/// stellt die Anmeldung zurück; „Finish" nennt die gewählte Stufe.
///
/// Mutation proof: entering the install step without the `set_source`
/// writes (or writing them before Enter) fails the first assertions on the
/// call log.
#[test]
fn the_walk_writes_installs_and_finishes_with_the_chosen_level() {
    let (mut screen, mut daemon) = screen();
    daemon.key_notes.push(v1::Diagnostic {
        code: "CONFIG_028".to_owned(),
        why: "the system keyring is locked; it is stored in /home/u/keys/agent-key.key".to_owned(),
        ..v1::Diagnostic::default()
    });
    to_install(&mut screen, &mut daemon);
    assert_eq!(
        daemon
            .calls
            .iter()
            .filter(|call| call.starts_with("set_source"))
            .collect::<Vec<_>>(),
        ["set_source key-agent depot", "set_source code-agent depot"]
    );
    assert_eq!(
        daemon
            .calls
            .iter()
            .filter(|call| call.starts_with("install"))
            .collect::<Vec<_>>(),
        ["install key-agent"],
        "one install at a time"
    );
    assert!(!screen.can_finish(), "an install runs");
    assert_eq!(press(&mut screen, KeyCode::Char('f')), Flow::Continue);

    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert!(
        daemon.calls.contains(&"install code-agent".to_owned()),
        "{:?}",
        daemon.calls
    );
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert_eq!(screen.running(), None);
    let progress: Vec<(&str, &Progress)> = screen
        .chosen()
        .iter()
        .map(|row| (row.agent.agent.as_str(), &row.progress))
        .collect();
    assert_eq!(
        progress,
        [
            ("host-agent", &Progress::Ready),
            ("key-agent", &Progress::SignIn),
            ("code-agent", &Progress::SignIn),
        ]
    );

    // Der Schlüssel: Enter, tippen, Enter.
    press(&mut screen, KeyCode::Down);
    press(&mut screen, KeyCode::Enter);
    for character in "sk-1".chars() {
        press(&mut screen, KeyCode::Char(character));
    }
    assert!(
        !draw(&mut screen).contains("sk-1"),
        "the key is never drawn"
    );
    press(&mut screen, KeyCode::Enter);
    settle(&mut screen, &mut daemon);
    assert!(daemon.calls.contains(&"llm_key key-agent".to_owned()));
    // Liegt der Schlüssel in der Datei, steht das unter dem Agenten (GitHub
    // #334). Mutationsbeweis: ein `key_stored`, das `diagnostics` nicht
    // nimmt, zeigt nur „ready".
    let drawn = draw(&mut screen)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(drawn.contains("it is stored in /home/u/keys"), "{drawn}");
    // Der Code: „Later".
    press(&mut screen, KeyCode::Down);
    press(&mut screen, KeyCode::Char('l'));
    assert!(screen.can_finish());
    assert_eq!(press(&mut screen, KeyCode::Char('f')), Flow::Done);
    assert_eq!(screen.take_exit(), Exit::Finish(MinIsolation::Namespaces));
}

/// Schwieg der Schlüsselbund erst beim Nachlesen, ist der Schlüssel abgelegt:
/// Die Zeile ist bereit und trägt den Befund (GitHub #334).
///
/// Mutationsbeweis: `stored_now` nur mit `set` stellt die Anmeldung zurück.
#[test]
fn a_keyring_silent_after_the_store_leaves_the_agent_ready() {
    let (mut screen, mut daemon) = screen();
    to_install(&mut screen, &mut daemon);
    screen.key_stored(
        "key-agent",
        Ok(Answer::Key(v1::LlmKeyStatus {
            key_ref: "secret-service:humanitl/llm".to_owned(),
            diagnostics: vec![v1::Diagnostic {
                code: "CONFIG_030".to_owned(),
                why: "secret-tool did not answer".to_owned(),
                ..v1::Diagnostic::default()
            }],
            ..v1::LlmKeyStatus::default()
        })),
    );
    let row = screen
        .rows()
        .iter()
        .find(|row| row.agent.agent == "key-agent")
        .unwrap();
    assert_eq!(row.progress, Progress::Ready);
    assert_eq!(row.refusal, None);
    assert_eq!(row.notes.len(), 1);
}

/// Eine gescheiterte Installation: „Try again" installiert neu, „Skip this
/// agent" lässt ihn aus, und „Finish" geht erst danach.
#[test]
fn a_failed_install_is_tried_again_or_skipped() {
    let (mut screen, mut daemon) = screen();
    to_install(&mut screen, &mut daemon);
    let installs = |daemon: &Daemon, agent: &str| {
        daemon
            .calls
            .iter()
            .filter(|call| **call == format!("install {agent}"))
            .count()
    };
    // Beide scheitern, einer nach dem anderen.
    for _ in 0..2 {
        daemon.finish_runs("failed");
        screen.polled = None;
        settle(&mut screen, &mut daemon);
    }
    let failed = |screen: &SetupScreen, agent: &str| {
        screen
            .rows()
            .iter()
            .find(|row| row.agent.agent == agent)
            .unwrap()
            .progress
            .clone()
    };
    assert_eq!(failed(&screen, "key-agent"), Progress::Failed);
    assert_eq!(failed(&screen, "code-agent"), Progress::Failed);
    assert!(draw(&mut screen).contains("again"));
    assert!(!screen.can_finish());
    press(&mut screen, KeyCode::Down);
    press(&mut screen, KeyCode::Char('r'));
    settle(&mut screen, &mut daemon);
    assert_eq!(installs(&daemon, "key-agent"), 2, "{:?}", daemon.calls);
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert_eq!(failed(&screen, "key-agent"), Progress::SignIn);
    press(&mut screen, KeyCode::Down);
    press(&mut screen, KeyCode::Char('s'));
    assert_eq!(failed(&screen, "code-agent"), Progress::Skipped);
    assert_eq!(
        installs(&daemon, "code-agent"),
        1,
        "skipped, not installed again"
    );
    assert!(!screen.can_finish(), "the sign-in of key-agent is open");
    press(&mut screen, KeyCode::Up);
    press(&mut screen, KeyCode::Char('l'));
    assert!(screen.can_finish(), "{:?}", screen.chosen());
}

/// GitHub #307: Eine schon in Isolation installierte Fassung, die auf dem
/// Node.js dieses Rechners nicht startet, steht als gescheitert mit dem
/// Befund da, auch mit gespeicherter Anmeldung, und nicht als bereit.
///
/// „r" fragt den vollen Stand und installiert nichts: Unverändert bleibt die
/// Zeile, mit einem neuen Node.js ist der Agent bereit.
///
/// Mutationsbeweise: Ohne den Blick auf `cannot_start` in `installed` ist die
/// Zeile bereit, ohne den in „r" geht eine Installation hinaus, ohne den Fix
/// in der Ansicht fehlt die Adresse; jedes davon macht den Test rot.
#[test]
fn an_installed_agent_that_does_not_start_is_not_ready() {
    let mut stand = status();
    let entry = &mut stand.agents[1];
    entry.presence = v1::OnboardingPresence::Depot as i32;
    entry.signed_in = true;
    entry.cannot_start = Some(v1::Diagnostic {
        code: "AGENT_024".to_owned(),
        severity: v1::Severity::Blocking as i32,
        why: "needs Node.js 22.19 or newer, and this computer has 20.19.2".to_owned(),
        fix: Some(v1::FixAction {
            action: Some(v1::fix_action::Action::OpenUrl(
                "https://nodejs.example/download".to_owned(),
            )),
        }),
        ..v1::Diagnostic::default()
    });
    let (link, far) = link::pair();
    let current = BTreeMap::from([("key-agent".to_owned(), DEPOT.to_owned())]);
    let mut screen = SetupScreen::new(link, stand.clone(), current);
    let mut daemon = Daemon::new(far);
    daemon.status = stand;
    // Welcome, level, agents: what is there already is chosen already.
    for _ in 0..3 {
        press(&mut screen, KeyCode::Enter);
        settle(&mut screen, &mut daemon);
    }
    assert_eq!(screen.step(), Step::Install);
    let row = screen
        .rows()
        .iter()
        .find(|row| row.agent.agent == "key-agent")
        .unwrap();
    assert_eq!(row.progress, Progress::Failed);
    assert_eq!(row.refusal.as_ref().unwrap().code, codes::AGENT_024);
    let drawn = draw(&mut screen);
    assert!(drawn.contains("key-agent  does not start"), "{drawn}");
    assert!(drawn.contains("this computer has 20.19.2"), "{drawn}");
    assert!(drawn.contains("https://nodejs.example/download"), "{drawn}");
    assert!(!screen.can_finish());

    let progress = |screen: &SetupScreen| {
        let row = screen
            .rows()
            .iter()
            .find(|row| row.agent.agent == "key-agent");
        row.unwrap().progress.clone()
    };
    press(&mut screen, KeyCode::Down);
    daemon.calls.clear();
    press(&mut screen, KeyCode::Char('r'));
    settle(&mut screen, &mut daemon);
    assert_eq!(daemon.calls, ["onboarding.status"]);
    assert_eq!(progress(&screen), Progress::Failed);

    daemon.status.agents[1].cannot_start = None;
    press(&mut screen, KeyCode::Char('r'));
    settle(&mut screen, &mut daemon);
    assert_eq!(daemon.calls, ["onboarding.status", "onboarding.status"]);
    assert_eq!(progress(&screen), Progress::Ready);
}

/// „Überspringen" auf dem Willkommen: kein Schritt, keine Anfrage, nur
/// [`Exit::Skip`]; der Befehl schickt `finish` mit der Stufe von heute.
#[test]
fn skip_asks_nothing() {
    let (mut screen, mut daemon) = screen();
    press(&mut screen, KeyCode::Right);
    assert_eq!(press(&mut screen, KeyCode::Enter), Flow::Done);
    assert_eq!(screen.take_exit(), Exit::Skip);
    daemon.serve();
    assert!(daemon.calls.is_empty(), "{:?}", daemon.calls);
    assert_eq!(plan::today(screen.status()), MinIsolation::Namespaces);
}

/// Ein abgelehntes `finish` (`SANDBOX_056`): Der Schritt der Stufe steht mit
/// dem Grund wieder da, und `Enter` dort schickt nur die neue Stufe, ohne
/// eine Quelle oder Installation zu wiederholen.
///
/// Mutation proof: without `level_refusal.take()` in `choose_level` the
/// screen measures again instead of finishing, and the exit assertion fails.
#[test]
fn a_refused_finish_shows_the_level_again() {
    let (mut screen, mut daemon) = screen();
    to_install(&mut screen, &mut daemon);
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    for row in ["key-agent", "code-agent"] {
        let index = screen
            .chosen()
            .iter()
            .position(|chosen| chosen.agent.agent == row)
            .unwrap();
        screen.cursor = index;
        press(&mut screen, KeyCode::Char('l'));
    }
    assert_eq!(press(&mut screen, KeyCode::Char('f')), Flow::Done);
    assert_eq!(screen.take_exit(), Exit::Finish(MinIsolation::Namespaces));
    let before = daemon.calls.len();
    screen.refused(
        Diagnostic::builder(codes::SANDBOX_056, Severity::Error)
            .why("the isolation level does not start here; nothing was written".to_owned())
            .build(),
    );
    assert_eq!(screen.step(), Step::Level);
    let shown = draw(&mut screen);
    assert!(shown.contains("SANDBOX_056"), "{shown}");
    assert!(
        shown.contains("No isolation setting was changed"),
        "{shown}"
    );
    assert_eq!(press(&mut screen, KeyCode::Enter), Flow::Done);
    assert_eq!(screen.take_exit(), Exit::Finish(MinIsolation::Namespaces));
    daemon.serve();
    assert_eq!(daemon.calls.len(), before, "{:?}", daemon.calls);
}

/// Eine Stufe unter den Einstellungen wird gleich nach der Wahl abgelehnt
/// (GitHub #321), mit dem Satz des Dienstes und vor jeder Quelle und
/// Installation; die nächste Wahl geht zu den Agenten und nicht an `finish`.
///
/// Mutation proof: without `below_the_settings` in `choose_level` the agents
/// come up at once, with `early: false` the last choice leaves the screen.
#[test]
fn a_level_below_the_settings_is_refused_before_the_agents() {
    let (link, far) = link::pair();
    let mut strict = status();
    strict.backends = Some(v1::SandboxBackendList {
        backends: vec![
            backend(MinIsolation::Namespaces, true, false),
            backend(MinIsolation::Kernel, true, true),
        ],
        min_isolation: plan::wire(MinIsolation::Kernel),
        auto_backend: "namespaces".to_owned(),
    });
    strict.recommended = plan::wire(MinIsolation::Kernel);
    let mut daemon = Daemon::new(far);
    daemon.status = strict.clone();
    let mut screen = SetupScreen::new(link, strict, BTreeMap::new());
    press(&mut screen, KeyCode::Enter);
    press(&mut screen, KeyCode::Down);
    press(&mut screen, KeyCode::Enter);
    settle(&mut screen, &mut daemon);
    assert_eq!(screen.step(), Step::Level);
    assert_eq!(daemon.calls, ["finish true"]);
    let shown = draw(&mut screen);
    assert!(shown.contains("the settings ask for more"), "{shown}");
    assert!(shown.contains("Enter goes on"), "{shown}");
    press(&mut screen, KeyCode::Up);
    assert_eq!(press(&mut screen, KeyCode::Enter), Flow::Continue);
    settle(&mut screen, &mut daemon);
    assert_eq!(screen.step(), Step::Agents);
    assert_eq!(daemon.calls, ["finish true", "onboarding.status"]);
}

/// Eine Stufe, die nicht startet, steht mit ihrem Grund da und lässt sich
/// nicht wählen.
#[test]
fn an_unavailable_level_is_not_chosen() {
    let (mut screen, mut daemon) = screen();
    press(&mut screen, KeyCode::Enter);
    press(&mut screen, KeyCode::Up);
    let shown = draw(&mut screen);
    assert!(shown.contains("this computer has no KVM"), "{shown}");
    assert_eq!(press(&mut screen, KeyCode::Enter), Flow::Continue);
    settle(&mut screen, &mut daemon);
    assert_eq!(screen.step(), Step::Level);
    assert!(daemon.calls.is_empty(), "{:?}", daemon.calls);
}

/// Ein Code aus dem Browser verlässt den Bildschirm zur Anmeldung im
/// Terminal ihres Laufs, aber erst, wenn keine Installation läuft.
#[test]
fn a_pasted_code_signs_in_after_the_installs() {
    let (mut screen, mut daemon) = screen();
    to_install(&mut screen, &mut daemon);
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert_eq!(screen.running(), Some("code-agent"));
    let index = screen
        .chosen()
        .iter()
        .position(|row| row.agent.agent == "code-agent")
        .unwrap();
    screen.cursor = index;
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert_eq!(press(&mut screen, KeyCode::Enter), Flow::Done);
    assert_eq!(screen.take_exit(), Exit::Login("code-agent".to_owned()));
    screen.signed_in("code-agent", Ok(()));
    let row = screen
        .rows()
        .iter()
        .find(|row| row.agent.agent == "code-agent")
        .unwrap();
    assert_eq!(row.progress, Progress::Ready);
    assert_eq!(row.source, Some(DEPOT));
}

/// GitHub #320: Ein Agent, der den eingerichteten Modellserver nutzt, ist
/// nach der Installation bereit; er fragt weder nach Schlüssel noch Code.
///
/// Mutationsbeweis: Fragt `installed` nur `signed_in`, steht die Zeile auf
/// der Anmeldung.
#[test]
fn an_agent_on_the_model_server_is_ready_after_its_install() {
    let mut stand = status();
    for entry in &mut stand.agents[1..] {
        entry.presence = v1::OnboardingPresence::Depot as i32;
        entry.uses_model_server = true;
    }
    let (link, far) = link::pair();
    let current = BTreeMap::from([
        ("key-agent".to_owned(), DEPOT.to_owned()),
        ("code-agent".to_owned(), DEPOT.to_owned()),
    ]);
    let mut screen = SetupScreen::new(link, stand.clone(), current);
    let mut daemon = Daemon::new(far);
    daemon.status = stand;
    for _ in 0..3 {
        press(&mut screen, KeyCode::Enter);
        settle(&mut screen, &mut daemon);
    }
    assert_eq!(screen.step(), Step::Install);
    for id in ["key-agent", "code-agent"] {
        let row = screen
            .rows()
            .iter()
            .find(|row| row.agent.agent == id)
            .unwrap();
        assert_eq!(row.progress, Progress::Ready, "{id}");
    }
}

/// GitHub #268: Lehnte der Agent den eingefügten Code ab, nennt die Zeile
/// nach der Rückkehr den Grund und den Weg weiter statt der allgemeinen
/// Ablehnung; eine neue Anmeldung nimmt die Zeile wieder weg.
///
/// Mutation proof: without the line in the view, or without
/// `sign_in_rejected` storing it, the drawn screen lacks the reason and the
/// test is red; without clearing it in `sign_in` it is still there after
/// Enter.
#[test]
fn a_rejected_code_is_said_in_the_row_after_the_sign_in() {
    let (mut screen, mut daemon) = screen();
    to_install(&mut screen, &mut daemon);
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    screen.cursor = screen
        .chosen()
        .iter()
        .position(|row| row.agent.agent == "code-agent")
        .unwrap();
    assert_eq!(press(&mut screen, KeyCode::Enter), Flow::Done);
    assert_eq!(screen.take_exit(), Exit::Login("code-agent".to_owned()));
    screen.signed_in(
        "code-agent",
        Err(Diagnostic::builder(codes::AGENT_009, Severity::Warning)
            .why("code-agent is not signed in yet")
            .build()),
    );
    screen.sign_in_rejected(
        "code-agent",
        v1::AgentSignInRejection {
            reason: "not_accepted".to_owned(),
            next: "new_sign_in".to_owned(),
            count: 1,
        },
    );
    let shown = draw(&mut screen);
    assert!(
        shown.contains("The agent did not accept the pasted code"),
        "{shown}"
    );
    assert!(shown.contains("copy the whole new code"), "{shown}");
    assert!(!shown.contains("not signed in yet"), "{shown}");
    // A new sign-in starts without the old line.
    assert_eq!(press(&mut screen, KeyCode::Enter), Flow::Done);
    assert_eq!(screen.take_exit(), Exit::Login("code-agent".to_owned()));
    let row = screen
        .rows()
        .iter()
        .find(|row| row.agent.agent == "code-agent")
        .unwrap();
    assert_eq!(row.rejection, None);
    // A row that is not waiting for its sign-in takes none.
    screen.signed_in("code-agent", Ok(()));
    screen.sign_in_rejected(
        "code-agent",
        v1::AgentSignInRejection {
            reason: "incomplete".to_owned(),
            next: "paste_again".to_owned(),
            count: 2,
        },
    );
    let shown = draw(&mut screen);
    assert!(!shown.contains("pasted code"), "{shown}");
}

/// „Try again", während eine andere Installation läuft: Der Agent wartet,
/// bis sie fertig ist; zwei Installationen laufen nie zugleich.
///
/// Mutation proof: without the `running` check in `next_install` the retry
/// starts at once, and the count of installs of key-agent is 2 too early.
#[test]
fn a_retry_waits_for_the_running_install() {
    let (mut screen, mut daemon) = screen();
    to_install(&mut screen, &mut daemon);
    daemon.finish_runs("failed");
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert_eq!(screen.running(), Some("code-agent"));
    let installs = |daemon: &Daemon| {
        daemon
            .calls
            .iter()
            .filter(|call| *call == "install key-agent")
            .count()
    };
    screen.cursor = screen
        .chosen()
        .iter()
        .position(|row| row.agent.agent == "key-agent")
        .unwrap();
    press(&mut screen, KeyCode::Char('r'));
    settle(&mut screen, &mut daemon);
    assert_eq!(installs(&daemon), 1, "{:?}", daemon.calls);
    assert_eq!(screen.running(), Some("code-agent"));
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert_eq!(installs(&daemon), 2, "{:?}", daemon.calls);
    assert_eq!(screen.running(), Some("key-agent"));
}

/// Während eine Installation läuft, fragt der Bildschirm in der leichten
/// Form, die keine Backends sucht; die volle Form nur beim Messen an der
/// Stufe und genau einmal, nachdem ein Lauf endete (GitHub #237).
///
/// Mutation proof: asking the polls with `light: false` fails the first
/// assertion on the polls; dropping the full read after the end of a run
/// fails the count of full reads.
#[test]
fn the_polls_are_light_and_a_full_read_follows_the_end_of_a_run() {
    let (mut screen, mut daemon) = screen();
    to_install(&mut screen, &mut daemon);
    let full = |daemon: &Daemon| {
        daemon
            .calls
            .iter()
            .filter(|call| *call == "onboarding.status")
            .count()
    };
    let light = |daemon: &Daemon| {
        daemon
            .calls
            .iter()
            .filter(|call| *call == "onboarding.status light")
            .count()
    };
    let entered = full(&daemon);
    assert_eq!(entered, 1, "the measure at the level: {:?}", daemon.calls);
    for _ in 0..3 {
        screen.polled = None;
        settle(&mut screen, &mut daemon);
    }
    assert_eq!(light(&daemon), 3, "{:?}", daemon.calls);
    assert_eq!(full(&daemon), entered, "no full read while the run goes");

    // Der erste Lauf endet, der zweite beginnt: eine volle Lesung.
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert!(daemon.calls.contains(&"install code-agent".to_owned()));
    assert_eq!(full(&daemon), entered + 1, "{:?}", daemon.calls);
    // Der zweite endet: noch eine, danach fragt niemand mehr.
    daemon.finish_runs(plan::DONE);
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert_eq!(screen.running(), None);
    assert_eq!(full(&daemon), entered + 2, "{:?}", daemon.calls);
    let asked = daemon.calls.len();
    screen.polled = None;
    settle(&mut screen, &mut daemon);
    assert_eq!(daemon.calls.len(), asked, "no read without a run");
}

/// Endet ein Lauf schon in der Antwort auf `install`, fertig oder
/// abgelehnt, folgt ebenso einmal die volle Form (GitHub #237), und sie
/// erneuert auch die Stufen des Bildschirms.
///
/// Mutation proof: detecting the end of a run only in the answer to a poll
/// (as before review round 1) counts one full read and fails; dropping the
/// new `levels` in the `refresh` answer keeps the kernel level unavailable
/// and fails the last assertion.
#[test]
fn a_run_that_ends_in_the_answer_to_install_gets_a_full_read_too() {
    let full = |daemon: &Daemon| {
        daemon
            .calls
            .iter()
            .filter(|call| *call == "onboarding.status")
            .count()
    };
    for refuse in [false, true] {
        let (mut screen, mut daemon) = screen();
        daemon.install_state = plan::DONE.to_owned();
        daemon.refuse_install = refuse;
        // Die volle Form nach dem Ende misst neu: Jetzt startet auch die
        // Kernel-Stufe.
        if let Some(list) = daemon.status.backends.as_mut() {
            list.backends[1].available = true;
        }
        to_install(&mut screen, &mut daemon);
        settle(&mut screen, &mut daemon);
        assert_eq!(screen.running(), None, "refuse={refuse}");
        assert_eq!(
            daemon
                .calls
                .iter()
                .filter(|call| call.starts_with("install"))
                .count(),
            2,
            "refuse={refuse}: {:?}",
            daemon.calls
        );
        // Das Messen an der Stufe, dann je beendetem Lauf eine.
        assert_eq!(full(&daemon), 3, "refuse={refuse}: {:?}", daemon.calls);
        assert!(
            screen.levels.iter().all(|choice| choice.available),
            "refuse={refuse}: the levels of the full read"
        );
    }
}

/// Die entfallene Stufe in der Konfiguration (GitHub #297). Ist der Schritt
/// des Befunds eine Einstellung, ist die Wahl hier die Antwort. Steht sie in
/// der Umgebung des Dienstes, zeigt der Schritt die Variable, und `Enter`
/// führt nicht weiter, auch nicht nach einer Ablehnung von `finish`.
///
/// Mutation proof: without `plan::level_blocked` in `choose_level` the screen
/// goes on to the agents.
#[test]
fn a_removed_level_no_choice_can_replace_shows_its_step_and_holds_enter() {
    use v1::fix_action::{Action, ChangeSetting, SetEnv};

    let with = |action: Action| {
        let (mut screen, daemon) = screen();
        screen.status.removed_level = Some(v1::Diagnostic {
            code: "SANDBOX_057".to_owned(),
            why: "the saved level is gone".to_owned(),
            fix: Some(v1::FixAction {
                action: Some(action),
            }),
            ..v1::Diagnostic::default()
        });
        press(&mut screen, KeyCode::Enter);
        (screen, daemon)
    };

    let (mut screen, mut daemon) = with(Action::SetEnv(SetEnv {
        key: "HUMANITL_SANDBOX__BACKEND".to_owned(),
        value: "auto".to_owned(),
    }));
    for refused in [false, true] {
        if refused {
            screen.refused(
                Diagnostic::builder(codes::SANDBOX_057, Severity::Blocking)
                    .why("refused".to_owned())
                    .build(),
            );
        }
        press(&mut screen, KeyCode::Down);
        assert!(matches!(press(&mut screen, KeyCode::Enter), Flow::Continue));
        settle(&mut screen, &mut daemon);
        assert_eq!(screen.step(), Step::Level);
        assert!(daemon.calls.is_empty(), "{:?}", daemon.calls);
        let drawn = draw(&mut screen);
        assert!(drawn.contains("the saved level is gone"), "{drawn}");
        assert!(
            drawn.contains("fix: export HUMANITL_SANDBOX__BACKEND=auto"),
            "{drawn}"
        );
        assert!(!drawn.contains("Enter finishes"), "{drawn}");
    }

    let (mut screen, mut daemon) = with(Action::ChangeSetting(ChangeSetting {
        key: "sandbox.backend".to_owned(),
        value: "auto".to_owned(),
    }));
    assert!(draw(&mut screen).contains("the saved level is gone"));
    press(&mut screen, KeyCode::Enter);
    settle(&mut screen, &mut daemon);
    assert_eq!(screen.step(), Step::Agents);
}
