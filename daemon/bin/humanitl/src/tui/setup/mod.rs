//! Der Bildschirm von `humanitl setup` (GitHub #240, O.5 in #86).
//!
//! Dieselben Schritte wie die erste Einrichtung der App (#234), nacheinander
//! auf einem Bildschirm:
//!
//! 1. **Willkommen** mit „Set up" und „Skip, use the strict defaults".
//! 2. **Stufe**: die Stufen der Antwort, die empfohlene vorgewählt, eine,
//!    die hier nicht startet, mit ihrem Grund in einer Zeile und nicht
//!    wählbar.
//! 3. **Agenten**: je bekanntem Agenten, ob er genommen wird und woher er
//!    kommt (dieser Rechner oder in Isolation installiert). Die Quellen gehen
//!    erst mit „weiter" an `Agents.set_source`, und nur, wo sie sich ändern.
//! 4. **Installieren und Anmelden**: `Agents.install` je gewähltem Agenten,
//!    der noch nicht in Isolation liegt, einer nach dem anderen, mit der
//!    Fortschrittszeile des Laufs. Danach die Anmeldung, die der Agent
//!    erklärt: ein Zugangsschlüssel verdeckt getippt und über `LlmKey` mit
//!    `agent` gespeichert; ein Code aus dem Browser oder ein Gerätecode im
//!    Terminal des Anmeldelaufs ([`Exit::Login`], `humanitl agents login`).
//!    „Later" stellt sie zurück. Eine gescheiterte Installation nennt den
//!    Satz ihres Grunds und bietet „Try again" und „Skip this agent".
//! 5. **Fertig**: [`Exit::Finish`] mit der gewählten Stufe; das `finish`
//!    schickt der Befehl. Lehnt der Daemon die Stufe ab ([`SetupScreen::refused`]),
//!    steht der Schritt der Stufe mit dem Grund wieder da.
//!
//! # Was der Bildschirm nicht tut
//!
//! Er entscheidet nichts, was der Daemon beantwortet (ADR-018): Stufen,
//! Empfehlung, gefundene Agenten und ob eine Installation in Isolation geht,
//! kommen aus `Onboarding.status`. Er fragt `status` nur, solange eine
//! Installation läuft, und höchstens einmal je Sekunde ([`POLL`]), in der
//! leichten Form, die keine Backends neu sucht (GitHub #237); endet der
//! Lauf, fragt er einmal die volle Form, damit keine Änderung hinter den
//! gemerkten Stufen verborgen bleibt. Er
//! schickt keine Anfrage, die den Daemon einen Anbieter fragen ließe, außer
//! `install` und, über den Befehl, `login`, beide erst nach der Wahl des
//! Menschen.
//!
//! # Geheimnisse
//!
//! Ein getippter Schlüssel steht nur in [`SetupScreen::secret`], wird nie
//! gezeichnet (nur ein Punkt je Zeichen) und nach dem Absenden, beim
//! Abbrechen und beim Fallenlassen überschrieben.

pub mod plan;
pub mod view;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind};
use humanitl_config::MinIsolation;
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, Severity};
use humanitl_ipc::v1;
use ratatui::Frame;
use zeroize::Zeroizing;

use super::frame::Theme;
use super::screen::{Flow, Screen};
use super::settings::link::{Answer, Call, Link, Reply, Request};
use super::size::Cells;
use plan::{AgentChoice, DEPOT, DONE, LevelChoice, RUNNING};

/// Die kleinste Größe, mit der der Bildschirm einen Schritt zeigen kann.
pub const MIN: Cells = Cells::new(60, 16);

/// Der Weg ohne Bildschirm, den `TERM_003` nennt.
pub const WITHOUT_TUI: &str = "humanitl setup --level <level> --agent <agent>";

/// So oft fragt der Bildschirm höchstens nach dem Stand eines Laufs.
pub const POLL: Duration = Duration::from_secs(1);

/// Die Zeilenkennungen der Anfragen.
const MEASURE: &str = "measure";
const LOWER: &str = "lower";
const POLLED: &str = "poll";
const REFRESHED: &str = "refresh";
const RECHECK: &str = "recheck:";
const SOURCE: &str = "source:";
const INSTALL: &str = "install:";
const KEY: &str = "key:";

/// Was nach dem Bildschirm zu tun ist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Überspringen: `finish` mit der Stufe von heute.
    Skip,
    /// Fertig: `finish` mit dieser Stufe.
    Finish(MinIsolation),
    /// Die Anmeldung dieses Agenten im Terminal ihres Laufs; danach steht
    /// der Bildschirm wieder da ([`SetupScreen::signed_in`]).
    Login(String),
    /// Abbrechen: nichts ist fertig.
    Cancel,
}

/// Der Schritt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Willkommen.
    Welcome,
    /// Die Stufe.
    Level,
    /// Die Agenten.
    Agents,
    /// Installieren und Anmelden.
    Install,
}

/// Wie weit ein gewählter Agent im Schritt „Installieren" ist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Seine Installation wartet auf die davor.
    Waiting,
    /// Seine Installation läuft.
    Installing,
    /// Seine Installation scheiterte; `r` versucht es neu, `s` lässt ihn aus.
    Failed,
    /// Ausgelassen.
    Skipped,
    /// Installiert; die Anmeldung wartet auf den Menschen.
    SignIn,
    /// Der Schlüssel wird getippt.
    Typing,
    /// Der Schlüssel ist unterwegs.
    Storing,
    /// Bereit: angemeldet, vom Rechner, oder er meldet sich beim ersten
    /// Start selbst an.
    Ready,
    /// Die Anmeldung kommt später.
    Later,
}

/// Ein Agent, wie der Bildschirm ihn führt.
#[derive(Clone, Debug)]
pub struct Row {
    /// Sein Eintrag der letzten Antwort.
    pub agent: v1::OnboardingAgent,
    /// Ob er genommen wird.
    pub used: bool,
    /// `host` oder `depot`; `None`, wenn keine Quelle in Frage kommt.
    pub source: Option<&'static str>,
    /// Wie weit er im Schritt „Installieren" ist.
    pub progress: Progress,
    /// Die Fortschrittszeile seines Laufs.
    pub line: String,
    /// Was der Daemon zu ihm abgelehnt hat.
    pub refusal: Option<Diagnostic>,
    /// Was der Daemon zu einem gespeicherten Schlüssel sagte, etwa dass er
    /// in einer Datei statt im Schlüsselbund liegt (GitHub #334).
    pub notes: Vec<Diagnostic>,
    /// Warum der Agent den eingefügten Code der letzten Anmeldung abwies
    /// (GitHub #268); steht statt der allgemeinen Ablehnung, bis eine neue
    /// Anmeldung beginnt.
    pub rejection: Option<v1::AgentSignInRejection>,
}

/// Warum der Dienst die gewählte Stufe ablehnte.
struct LevelRefusal {
    found: Diagnostic,
    /// Wahr vor den Agenten: Nach der nächsten Wahl geht die Strecke dort
    /// weiter und nicht gleich an `finish`.
    early: bool,
}

/// Der Bildschirm.
pub struct SetupScreen {
    /// Die Leitung zum Daemon.
    link: Link,
    /// Die letzte Antwort von `Onboarding`.
    status: v1::OnboardingStatus,
    /// Die wirksame Quelle je Agent, wie `Agents.status` sie nennt.
    current: BTreeMap<String, String>,
    /// Der Schritt.
    step: Step,
    /// Ob auf dem Willkommen der Fokus auf „Skip" steht.
    skip_focused: bool,
    /// Die Stufen.
    levels: Vec<LevelChoice>,
    /// Die markierte Stufe.
    level_cursor: usize,
    /// Die gewählte Stufe.
    level: Option<MinIsolation>,
    /// Warum der Daemon `finish` ablehnte.
    level_refusal: Option<LevelRefusal>,
    /// Die Agenten.
    rows: Vec<Row>,
    /// Die markierte Zeile; im Schritt „Installieren" ist die Zahl der
    /// gewählten Agenten der Knopf „Finish".
    cursor: usize,
    /// Wahr, solange `status` mit der gewählten Stufe unterwegs ist.
    measuring: bool,
    /// Wie viele `set_source` noch unterwegs sind.
    pending_sources: usize,
    /// Der Agent, dessen Installation gerade läuft.
    running: Option<String>,
    /// Wann zuletzt nach dem Lauf gefragt wurde.
    polled: Option<Instant>,
    /// Wahr, solange eine solche Frage unterwegs ist.
    polling: bool,
    /// Der getippte Schlüssel.
    secret: Zeroizing<String>,
    /// Ein Satz über dem Fuß, etwa warum eine Anmeldung wartet.
    notice: Option<String>,
    /// Was nach dem Bildschirm zu tun ist.
    exit: Option<Exit>,
}

impl SetupScreen {
    /// Ein Bildschirm mit der ersten Antwort von `Onboarding` und den
    /// wirksamen Quellen aus `Agents.status`.
    #[must_use]
    pub fn new(
        link: Link,
        status: v1::OnboardingStatus,
        current: BTreeMap<String, String>,
    ) -> Self {
        let levels = plan::levels(&status);
        let recommended = plan::recommended(&status);
        let level_cursor = levels
            .iter()
            .position(|choice| Some(choice.level) == recommended && choice.available)
            .or_else(|| levels.iter().position(|choice| choice.available))
            .unwrap_or(0);
        let mut screen = Self {
            link,
            status,
            current,
            step: Step::Welcome,
            skip_focused: false,
            levels,
            level_cursor,
            level: None,
            level_refusal: None,
            rows: Vec::new(),
            cursor: 0,
            measuring: false,
            pending_sources: 0,
            running: None,
            polled: None,
            polling: false,
            secret: empty_secret(),
            notice: None,
            exit: None,
        };
        screen.refresh_rows();
        screen
    }

    /// Was nach dem Bildschirm zu tun ist; `Cancel`, wenn nichts gesagt
    /// wurde.
    pub fn take_exit(&mut self) -> Exit {
        self.exit.take().unwrap_or(Exit::Cancel)
    }

    /// Die letzte Antwort von `Onboarding`.
    #[must_use]
    pub const fn status(&self) -> &v1::OnboardingStatus {
        &self.status
    }

    /// Der Schritt.
    #[must_use]
    pub const fn step(&self) -> Step {
        self.step
    }

    /// Die gewählte Stufe.
    #[must_use]
    pub const fn level(&self) -> Option<MinIsolation> {
        self.level
    }

    /// Der Agent, dessen Installation gerade läuft.
    #[must_use]
    pub fn running(&self) -> Option<&str> {
        self.running.as_deref()
    }

    /// Die Agenten.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Die gewählten Agenten, in der Reihenfolge der Antwort.
    #[must_use]
    pub fn chosen(&self) -> Vec<&Row> {
        self.rows
            .iter()
            .filter(|row| row.used && row.source.is_some())
            .collect()
    }

    /// Der Daemon hat `finish` abgelehnt: Der Schritt der Stufe steht mit
    /// dem Grund wieder da, und `Enter` dort schickt die neue Stufe gleich
    /// an `finish`; installiert und angemeldet ist schon.
    pub fn refused(&mut self, diagnostic: Diagnostic) {
        self.level_refusal = Some(LevelRefusal {
            found: diagnostic,
            early: false,
        });
        self.step = Step::Level;
    }

    /// Ein Befund gegen `finish`, der nicht die Stufe betrifft: Er steht im
    /// Schritt „Installieren", und „Finish" geht erneut.
    pub fn finish_failed(&mut self, diagnostic: &Diagnostic) {
        self.notice = Some(diagnostic.why.clone());
    }

    /// Wie die Anmeldung im Terminal ihres Laufs ausging.
    pub fn signed_in(&mut self, agent: &str, result: Result<(), Diagnostic>) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.agent.agent == agent) {
            match result {
                Ok(()) => {
                    row.progress = Progress::Ready;
                    row.refusal = None;
                    row.rejection = None;
                }
                Err(found) => {
                    row.progress = Progress::SignIn;
                    row.refusal = Some(found);
                }
            }
        }
    }

    /// Die Anmeldung im Terminal endete, nachdem der Agent den eingefügten
    /// Code abwies (GitHub #268): Die Zeile nennt den Grund und den Weg
    /// weiter, auch wenn die Zeile des Laufs im Terminal mit dessen
    /// Bildschirm verschwand. Gilt nur für eine Zeile, die noch auf die
    /// Anmeldung wartet.
    pub fn sign_in_rejected(&mut self, agent: &str, rejection: v1::AgentSignInRejection) {
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|row| row.agent.agent == agent && row.progress == Progress::SignIn)
        {
            row.rejection = Some(rejection);
        }
    }

    /// Ob „Finish" jetzt geht: keine Installation läuft, und jeder gewählte
    /// Agent ist bereit, später dran oder ausgelassen.
    #[must_use]
    pub fn can_finish(&self) -> bool {
        self.running.is_none()
            && self.chosen().iter().all(|row| {
                matches!(
                    row.progress,
                    Progress::Ready | Progress::Later | Progress::Skipped
                )
            })
    }

    /// Baut die Zeilen aus der letzten Antwort neu; die Wahl des Menschen
    /// und der Stand im Schritt „Installieren" bleiben.
    fn refresh_rows(&mut self) {
        let earlier = std::mem::take(&mut self.rows);
        self.rows = self
            .status
            .agents
            .iter()
            .map(|agent| {
                let sources = plan::sources(agent);
                if let Some(before) = earlier.iter().find(|row| row.agent.agent == agent.agent) {
                    let source = before
                        .source
                        .filter(|source| sources.contains(source))
                        .or_else(|| plan::default_source(agent));
                    return Row {
                        agent: agent.clone(),
                        used: before.used && source.is_some(),
                        source,
                        progress: before.progress.clone(),
                        line: before.line.clone(),
                        refusal: before.refusal.clone(),
                        notes: before.notes.clone(),
                        rejection: before.rejection.clone(),
                    };
                }
                let source = plan::default_source(agent);
                Row {
                    agent: agent.clone(),
                    used: source.is_some() && (plan::on_host(agent) || plan::in_depot(agent)),
                    source,
                    progress: Progress::Waiting,
                    line: String::new(),
                    refusal: None,
                    notes: Vec::new(),
                    rejection: None,
                }
            })
            .collect();
    }

    /// Schickt eine Anfrage; ist die Gegenseite weg, kommt keine Antwort.
    fn send(&self, row: String, request: Request) {
        let _ = self.link.send(Call {
            row: Some(row),
            request,
        });
    }

    /// `Onboarding.status`, gemessen an der gewählten Stufe; `light` ist die
    /// leichte Form des Nachfragens während eines Laufs (GitHub #237).
    fn ask_status(&self, row: &str, light: bool) {
        self.send(
            row.to_owned(),
            Request::Onboarding(v1::OnboardingRequest {
                op: Some(v1::onboarding_request::Op::Status(
                    v1::onboarding_request::Status {
                        level: self.level.map_or(0, plan::wire),
                        light,
                    },
                )),
            }),
        );
    }

    /// Wählt die markierte Stufe; keine, solange `finish` jede ablehnen
    /// müsste ([`plan::level_blocked`]).
    fn choose_level(&mut self) -> Flow {
        if plan::level_blocked(&self.status) {
            return Flow::Continue;
        }
        let Some(choice) = self.levels.get(self.level_cursor) else {
            return Flow::Continue;
        };
        if !choice.available {
            return Flow::Continue;
        }
        self.level = Some(choice.level);
        if self
            .level_refusal
            .take()
            .is_some_and(|refusal| !refusal.early)
        {
            // Nach einer Ablehnung ist alles andere schon getan.
            self.exit = Some(Exit::Finish(choice.level));
            return Flow::Done;
        }
        self.measuring = true;
        if plan::below_the_settings(&self.status, choice.level) {
            // Der Dienst lehnt sie ab und sagt, wo die Einstellung steht;
            // gefragt wird vor jeder Installation.
            self.send(
                LOWER.to_owned(),
                Request::Onboarding(v1::OnboardingRequest {
                    op: Some(plan::finish_op(choice.level, true)),
                }),
            );
        } else {
            self.ask_status(MEASURE, false);
        }
        Flow::Continue
    }

    /// „Weiter" auf dem Schritt der Agenten: die geänderten Quellen
    /// schreiben, dann installieren.
    fn leave_agents(&mut self) {
        if self.pending_sources > 0 {
            return;
        }
        for row in &mut self.rows {
            row.refusal = None;
        }
        let chosen = self.choices();
        let planned = plan::plan(&self.status, &self.current, &chosen);
        self.pending_sources = planned.sources.len();
        for choice in planned.sources {
            self.send(
                format!("{SOURCE}{}", choice.agent),
                Request::Agents(v1::AgentsRequest {
                    op: Some(v1::agents_request::Op::SetSource(
                        v1::agents_request::SetSource {
                            agent: choice.agent,
                            source: choice.source,
                        },
                    )),
                }),
            );
        }
        if self.pending_sources == 0 {
            self.enter_install();
        }
    }

    /// Die Wahl als Liste.
    fn choices(&self) -> Vec<AgentChoice> {
        self.chosen()
            .iter()
            .filter_map(|row| {
                row.source.map(|source| AgentChoice {
                    agent: row.agent.agent.clone(),
                    source: source.to_owned(),
                })
            })
            .collect()
    }

    /// Der Schritt „Installieren": jede Installation wartet, ein Agent vom
    /// Rechner ist bereit, einer schon in Isolation geht zur Anmeldung.
    fn enter_install(&mut self) {
        let planned = plan::plan(&self.status, &self.current, &self.choices());
        for index in 0..self.rows.len() {
            let row = &self.rows[index];
            if !row.used || row.source.is_none() {
                continue;
            }
            if planned.installs.contains(&row.agent.agent) {
                self.rows[index].progress = Progress::Waiting;
            } else if row.source == Some(DEPOT) {
                self.installed(index);
            } else {
                self.rows[index].progress = Progress::Ready;
            }
        }
        self.step = Step::Install;
        self.cursor = 0;
        self.next_install();
    }

    /// Nach einer Installation: die Anmeldung, die der Agent erklärt.
    fn installed(&mut self, index: usize) {
        let row = &mut self.rows[index];
        row.line.clear();
        // Eine Fassung, die hier nicht startet, ist nicht bereit, auch nicht
        // mit gespeicherter Anmeldung (GitHub #307).
        row.refusal = row.agent.cannot_start.as_ref().and_then(plan::diagnostic);
        if row.refusal.is_some() {
            row.progress = Progress::Failed;
            return;
        }
        let flow = v1::AgentLoginFlow::try_from(row.agent.login_flow)
            .unwrap_or(v1::AgentLoginFlow::Unspecified);
        row.progress = if plan::needs_no_sign_in(&row.agent) {
            Progress::Ready
        } else {
            match flow {
                v1::AgentLoginFlow::ApiKey
                | v1::AgentLoginFlow::PastedCode
                | v1::AgentLoginFlow::DeviceCode => Progress::SignIn,
                // Er fragt beim ersten Start selbst nach Anbieter und
                // Schlüssel, oder er erklärt keine Anmeldung.
                v1::AgentLoginFlow::TerminalPrompt | v1::AgentLoginFlow::Unspecified => {
                    Progress::Ready
                }
            }
        };
    }

    /// Startet die nächste wartende Installation, wenn keine läuft.
    fn next_install(&mut self) {
        if self.running.is_some() {
            return;
        }
        let Some(row) = self
            .rows
            .iter_mut()
            .find(|row| row.used && row.progress == Progress::Waiting)
        else {
            return;
        };
        row.progress = Progress::Installing;
        row.line.clear();
        row.refusal = None;
        let agent = row.agent.agent.clone();
        self.running = Some(agent.clone());
        self.polled = Some(Instant::now());
        self.send(
            format!("{INSTALL}{agent}"),
            Request::Agents(v1::AgentsRequest {
                op: Some(v1::agents_request::Op::Install(
                    v1::agents_request::Maintain {
                        agent,
                        version: String::new(),
                    },
                )),
            }),
        );
    }

    /// Der Lauf des laufenden Agenten ist an diesem Stand.
    fn take_run(&mut self, run: Option<&v1::AgentMaintenance>) {
        let Some(agent) = self.running.clone() else {
            return;
        };
        let Some(index) = self.rows.iter().position(|row| row.agent.agent == agent) else {
            self.running = None;
            return;
        };
        let state = run.map(|run| run.state.as_str());
        match state {
            Some(RUNNING) => {
                if let Some(run) = run {
                    self.rows[index].line.clone_from(&run.progress);
                }
                return;
            }
            Some(DONE) => self.installed(index),
            _ => {
                let row = &mut self.rows[index];
                row.progress = Progress::Failed;
                row.line.clear();
                row.refusal = Some(
                    run.and_then(|run| run.diagnostics.first().and_then(plan::diagnostic))
                        .unwrap_or_else(|| {
                            Diagnostic::builder(codes::AGENT_011, Severity::Error)
                                .why(format!(
                                    "the install of {} ended without a result; nothing was \
                                     taken over",
                                    row.agent.display_name
                                ))
                                .build()
                        }),
                );
            }
        }
        self.running = None;
        self.next_install();
    }

    /// Fragt nach dem laufenden Lauf, höchstens einmal je [`POLL`].
    fn poll(&mut self, now: Instant) {
        if self.running.is_none() || self.polling {
            return;
        }
        if self.polled.is_some_and(|at| now.duration_since(at) < POLL) {
            return;
        }
        self.polled = Some(now);
        self.polling = true;
        self.ask_status(POLLED, true);
    }

    /// Nimmt eine Antwort. Endet dabei ein Lauf, gleich ob die Antwort auf
    /// eine Frage nach dem Stand oder schon die auf `install` es zeigt,
    /// fragt der Bildschirm einmal die volle Form (GitHub #237).
    fn take_reply(&mut self, reply: Reply) {
        let before = self.running.clone();
        self.take_one(reply);
        if before.is_some() && self.running != before {
            self.ask_status(REFRESHED, false);
        }
    }

    /// Nimmt eine Antwort, ohne auf das Ende eines Laufs zu achten.
    fn take_one(&mut self, reply: Reply) {
        let row = reply.row.unwrap_or_default();
        match (row.as_str(), reply.result) {
            // Inzwischen erlauben die Einstellungen die Stufe.
            (LOWER, Ok(_)) => self.ask_status(MEASURE, false),
            (LOWER, Err(found)) => {
                self.measuring = false;
                self.level_refusal = Some(LevelRefusal { found, early: true });
            }
            (MEASURE, Ok(Answer::Onboarding(status))) => {
                self.measuring = false;
                self.status = status;
                self.refresh_rows();
                self.step = Step::Agents;
                self.cursor = 0;
            }
            (MEASURE, Err(found)) => {
                self.measuring = false;
                self.level_refusal = None;
                self.notice = Some(found.why);
            }
            (POLLED, Ok(Answer::Onboarding(status))) => {
                self.polling = false;
                self.status = status;
                self.refresh_rows();
                let run = self.running.as_ref().and_then(|agent| {
                    self.status
                        .agents
                        .iter()
                        .find(|entry| &entry.agent == agent)
                        .and_then(|entry| entry.maintenance.clone())
                });
                self.take_run(run.as_ref());
            }
            (POLLED, _) => self.polling = false,
            (REFRESHED, Ok(Answer::Onboarding(status))) => {
                self.status = status;
                self.refresh_rows();
                // Die volle Form hat die Stufen neu gemessen; der Schritt der
                // Stufe zeigt sie nach einer Ablehnung von `finish` wieder.
                self.levels = plan::levels(&self.status);
                self.level_cursor = self.level_cursor.min(self.levels.len().saturating_sub(1));
            }
            (REFRESHED, _) => {}
            (row, result) => {
                if let Some(agent) = row.strip_prefix(SOURCE) {
                    self.source_written(agent, result);
                } else if let Some(agent) = row.strip_prefix(INSTALL) {
                    self.install_started(agent, result);
                } else if let Some(agent) = row.strip_prefix(RECHECK) {
                    self.rechecked(agent, result);
                } else if let Some(agent) = row.strip_prefix(KEY) {
                    self.key_stored(agent, result);
                }
            }
        }
    }

    /// Die volle Antwort nach „r" auf der Zeile einer installierten Fassung,
    /// die nicht startete (GitHub #307): neu beurteilt, nicht installiert.
    /// Ist sie inzwischen entfernt, wartet der Agent auf eine Installation.
    fn rechecked(&mut self, agent: &str, result: Result<Answer, Diagnostic>) {
        if let Ok(Answer::Onboarding(status)) = &result {
            self.status = status.clone();
            self.refresh_rows();
        }
        let Some(index) = self
            .rows
            .iter()
            .position(|row| row.agent.agent == agent && row.progress == Progress::Failed)
        else {
            return;
        };
        match result {
            Err(found) => self.rows[index].refusal = Some(found),
            Ok(_) if plan::in_depot(&self.rows[index].agent) => self.installed(index),
            Ok(_) => {
                self.rows[index].progress = Progress::Waiting;
                self.rows[index].refusal = None;
                self.next_install();
            }
        }
    }

    /// Die Antwort auf ein `set_source`.
    fn source_written(&mut self, agent: &str, result: Result<Answer, Diagnostic>) {
        self.pending_sources = self.pending_sources.saturating_sub(1);
        let index = self.rows.iter().position(|row| row.agent.agent == agent);
        match (result, index) {
            (Ok(_), Some(index)) => {
                if let Some(source) = self.rows[index].source {
                    self.current.insert(agent.to_owned(), source.to_owned());
                }
            }
            (Err(found), Some(index)) => self.rows[index].refusal = Some(found),
            _ => {}
        }
        if self.pending_sources == 0 && self.rows.iter().all(|row| row.refusal.is_none()) {
            self.enter_install();
        }
    }

    /// Die Antwort auf ein `install`.
    fn install_started(&mut self, agent: &str, result: Result<Answer, Diagnostic>) {
        if self.running.as_deref() != Some(agent) {
            return;
        }
        match result {
            Ok(Answer::Agents(status)) => {
                let run = status
                    .agents
                    .iter()
                    .find(|entry| entry.agent == agent)
                    .and_then(|entry| entry.maintenance.clone());
                self.take_run(run.as_ref());
            }
            Ok(_) => self.take_run(None),
            Err(found) => {
                if let Some(row) = self.rows.iter_mut().find(|row| row.agent.agent == agent) {
                    row.progress = Progress::Failed;
                    row.refusal = Some(found);
                }
                self.running = None;
                self.next_install();
            }
        }
    }

    /// Die Antwort auf `LlmKey(Set)`.
    fn key_stored(&mut self, agent: &str, result: Result<Answer, Diagnostic>) {
        let Some(row) = self.rows.iter_mut().find(|row| row.agent.agent == agent) else {
            return;
        };
        match result {
            Ok(Answer::Key(status)) if crate::tui::keyring::stored_now(&status) => {
                row.progress = Progress::Ready;
                row.refusal = None;
                row.notes = status
                    .diagnostics
                    .iter()
                    .filter_map(plan::diagnostic)
                    .collect();
            }
            Ok(_) => {
                row.progress = Progress::SignIn;
                row.refusal = Some(
                    Diagnostic::builder(codes::CONFIG_020, Severity::Error)
                        .why("the background service did not store the key".to_owned())
                        .build(),
                );
            }
            Err(found) => {
                row.progress = Progress::SignIn;
                row.refusal = Some(found);
            }
        }
    }

    /// Die gewählten Zeilen nach ihrer Stelle in `rows`.
    fn chosen_indices(&self) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.used && row.source.is_some())
            .map(|(index, _)| index)
            .collect()
    }

    /// Die Zeile unter dem Cursor im Schritt „Installieren"; `None` auf
    /// „Finish".
    fn install_row(&self) -> Option<usize> {
        self.chosen_indices().get(self.cursor).copied()
    }

    /// Nimmt eine Taste, während ein Schlüssel getippt wird.
    fn typing(&mut self, index: usize, key: &KeyEvent) -> Flow {
        match key.code {
            KeyCode::Enter => {
                let agent = self.rows[index].agent.agent.clone();
                let mut typed = std::mem::replace(&mut self.secret, empty_secret());
                // Ohne Kopie gekürzt: Der Puffer bleibt derselbe, und der
                // Rest geht beim Verwerfen von `typed` genullt.
                let end = typed.trim_end().len();
                typed.truncate(end);
                let start = typed.len() - typed.trim_start().len();
                typed.drain(..start);
                if typed.is_empty() {
                    return Flow::Continue;
                }
                // Der Puffer selbst wandert in die Anfrage, ohne Kopie; was
                // der Transport daraus macht, liegt außerhalb dieses Feldes.
                let key = std::mem::take(&mut *typed);
                self.rows[index].progress = Progress::Storing;
                self.send(
                    format!("{KEY}{agent}"),
                    Request::LlmKey(v1::LlmKeyRequest {
                        op: Some(v1::llm_key_request::Op::Set(v1::llm_key_request::Set {
                            key,
                        })),
                        agent,
                        ..v1::LlmKeyRequest::default()
                    }),
                );
            }
            KeyCode::Esc => {
                self.secret = empty_secret();
                self.rows[index].progress = Progress::SignIn;
            }
            KeyCode::Backspace => {
                self.secret.pop();
            }
            KeyCode::Char(character) => self.secret.push(character),
            _ => {}
        }
        Flow::Continue
    }

    /// Nimmt eine Taste.
    fn key(&mut self, key: &KeyEvent) -> Flow {
        if self.step == Step::Install
            && let Some(index) = self.install_row()
            && self.rows[index].progress == Progress::Typing
        {
            return self.typing(index, key);
        }
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
            self.exit = Some(Exit::Cancel);
            return Flow::Done;
        }
        self.notice = None;
        match self.step {
            Step::Welcome => self.welcome_key(key),
            Step::Level => self.level_key(key),
            Step::Agents => self.agents_key(key),
            Step::Install => self.install_key(key),
        }
    }

    fn welcome_key(&mut self, key: &KeyEvent) -> Flow {
        match key.code {
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                self.skip_focused = !self.skip_focused;
            }
            KeyCode::Char('s') => {
                self.exit = Some(Exit::Skip);
                return Flow::Done;
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if self.skip_focused {
                    self.exit = Some(Exit::Skip);
                    return Flow::Done;
                }
                self.step = Step::Level;
                // Warum hier neu gewählt wird (GitHub #297); ist jede Wahl
                // gesperrt, sagt es der Schritt selbst, und bleibend.
                self.notice = self
                    .status
                    .removed_level
                    .as_ref()
                    .filter(|_| !plan::level_blocked(&self.status))
                    .map(|found| found.why.clone());
            }
            _ => {}
        }
        Flow::Continue
    }

    fn level_key(&mut self, key: &KeyEvent) -> Flow {
        if self.measuring {
            return Flow::Continue;
        }
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.level_cursor = self.level_cursor.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.level_cursor =
                    (self.level_cursor + 1).min(self.levels.len().saturating_sub(1));
            }
            KeyCode::Enter | KeyCode::Char(' ') => return self.choose_level(),
            KeyCode::Backspace | KeyCode::Char('b')
                if self
                    .level_refusal
                    .as_ref()
                    .is_none_or(|refusal| refusal.early) =>
            {
                self.step = Step::Welcome;
            }
            _ => {}
        }
        Flow::Continue
    }

    fn agents_key(&mut self, key: &KeyEvent) -> Flow {
        if self.pending_sources > 0 {
            return Flow::Continue;
        }
        let last = self.rows.len().saturating_sub(1);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.cursor = (self.cursor + 1).min(last),
            KeyCode::Char(' ') => {
                if let Some(row) = self.rows.get_mut(self.cursor)
                    && row.source.is_some()
                {
                    row.used = !row.used;
                }
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | 'l') => {
                if let Some(row) = self.rows.get_mut(self.cursor) {
                    let sources = plan::sources(&row.agent);
                    if let Some(at) = row
                        .source
                        .and_then(|source| sources.iter().position(|given| *given == source))
                        && sources.len() > 1
                    {
                        row.source = Some(sources[(at + 1) % sources.len()]);
                    }
                }
            }
            KeyCode::Enter => self.leave_agents(),
            KeyCode::Backspace | KeyCode::Char('b') => self.step = Step::Level,
            _ => {}
        }
        Flow::Continue
    }

    fn install_key(&mut self, key: &KeyEvent) -> Flow {
        let last = self.chosen_indices().len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                self.cursor = (self.cursor + 1).min(last);
            }
            KeyCode::Char('f') => return self.finish(),
            KeyCode::Enter => match self.install_row() {
                None => return self.finish(),
                Some(index) => return self.sign_in(index),
            },
            KeyCode::Char('r') => {
                if let Some(index) = self.install_row()
                    && self.rows[index].progress == Progress::Failed
                {
                    let agent = &self.rows[index].agent;
                    if agent.cannot_start.is_some() {
                        // Installiert ist er; anders kann nur der Rechner
                        // geworden sein (GitHub #307).
                        self.ask_status(&format!("{RECHECK}{}", agent.agent), false);
                    } else {
                        self.rows[index].progress = Progress::Waiting;
                        self.rows[index].refusal = None;
                        self.next_install();
                    }
                }
            }
            KeyCode::Char('s') => {
                if let Some(index) = self.install_row()
                    && self.rows[index].progress == Progress::Failed
                {
                    self.rows[index].progress = Progress::Skipped;
                }
            }
            KeyCode::Char('l') => {
                if let Some(index) = self.install_row()
                    && self.rows[index].progress == Progress::SignIn
                {
                    self.rows[index].progress = Progress::Later;
                    self.rows[index].refusal = None;
                }
            }
            _ => {}
        }
        Flow::Continue
    }

    /// `Enter` auf einer Zeile, deren Anmeldung wartet.
    fn sign_in(&mut self, index: usize) -> Flow {
        if self.rows[index].progress != Progress::SignIn {
            return Flow::Continue;
        }
        let flow = v1::AgentLoginFlow::try_from(self.rows[index].agent.login_flow)
            .unwrap_or(v1::AgentLoginFlow::Unspecified);
        if flow == v1::AgentLoginFlow::ApiKey {
            self.secret = empty_secret();
            self.rows[index].progress = Progress::Typing;
            self.rows[index].refusal = None;
            return Flow::Continue;
        }
        if let Some(running) = &self.running {
            // Ein Lauf je Agent und Dienst zur Zeit: Die Anmeldung wartet,
            // bis die Installation davor durch ist.
            self.notice = Some(format!(
                "The sign-in waits until the install of {running} is through."
            ));
            return Flow::Continue;
        }
        self.rows[index].rejection = None;
        self.exit = Some(Exit::Login(self.rows[index].agent.agent.clone()));
        Flow::Done
    }

    /// „Finish".
    fn finish(&mut self) -> Flow {
        let Some(level) = self.level else {
            return Flow::Continue;
        };
        if !self.can_finish() {
            self.notice = Some(
                "Finish waits until every agent is ready, put off with l or skipped with s."
                    .to_owned(),
            );
            return Flow::Continue;
        }
        self.exit = Some(Exit::Finish(level));
        Flow::Done
    }

    /// Ein Einfügen: nur in das Feld des Schlüssels.
    fn paste(&mut self, text: &str) {
        if self.step == Step::Install
            && let Some(index) = self.install_row()
            && self.rows[index].progress == Progress::Typing
        {
            self.secret.push_str(text.trim());
        }
    }
}

impl Screen for SetupScreen {
    fn draw(&mut self, frame: &mut Frame<'_>, theme: Theme) {
        view::draw(self, frame, theme);
    }

    fn on_event(&mut self, event: &Event) -> Flow {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.key(key),
            Event::Paste(text) => {
                self.paste(text);
                Flow::Continue
            }
            _ => Flow::Continue,
        }
    }

    fn changed(&mut self) -> bool {
        let mut changed = false;
        while let Some(reply) = self.link.try_reply() {
            self.take_reply(reply);
            changed = true;
        }
        self.poll(Instant::now());
        changed
    }
}

/// Ein leeres Feld für einen Schlüssel, gleich mit Platz für 256 Bytes:
/// So wächst der Puffer beim Tippen nicht um und hinterlässt keine alten,
/// nicht genullten Kopien im Speicher.
fn empty_secret() -> Zeroizing<String> {
    Zeroizing::new(String::with_capacity(256))
}
