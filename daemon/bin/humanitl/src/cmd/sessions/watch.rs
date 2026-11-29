//! `humanitl sessions watch [SESSION] [--plain]` (GitHub #146, ADR-0026
//! Punkt 2): die Statuszeile jeder Sitzung, solange der Hintergrunddienst
//! den Strom offen hält.
//!
//! Zwei Arten, sie zu zeigen:
//!
//! - **An Ort und Stelle** (ohne Schalter, an einem Terminal): eine Zeile je
//!   Sitzung in der Breite des Terminals, mit `\r` und Löschen der Zeile neu
//!   geschrieben, bei jedem Schnappschuss und einmal je Sekunde für die
//!   Restzeit der nächsten Frist.
//! - **Zeile für Zeile** (`--plain`, `terminal.status_line = "plain"`, oder
//!   wenn die Ausgabe kein Terminal ist): eine neue Zeile je Änderung in
//!   langer Form, ohne Farbe, ohne Bewegung des Cursors und ohne Takt der
//!   Restzeit. Für Bildschirmleser und Protokolle; eine verstrichene Frist
//!   steht sofort da, weil sie den Schnappschuss ändert.
//!
//! Mit mehr als einer Sitzung und ohne `SESSION` beginnt jede Zeile mit dem
//! Namen des Projektordners. Was die Zeile sagt, sagt der Hintergrunddienst
//! ([`crate::status_text`]); hier wird nur gezeichnet.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::{Duration, SystemTime};

use humanitl_config::{StatusField, StatusLine};
use humanitl_core::Diagnostic;
use humanitl_core::Severity;
use humanitl_core::block::sanitize_note;
use humanitl_core::diagnostics::codes;
use humanitl_ipc::v1;
use tokio_stream::StreamExt as _;

use crate::cmd::{Context, EXIT_OK, Failure, status_diagnostic};
use crate::render::{colour_allowed, to_stdout};
use crate::status_text::{self, Snapshot, Style};

/// Die Breite, wenn das Terminal keine meldet.
const FALLBACK_COLUMNS: usize = 80;

/// So viele Zellen belegt der Name eines Projektordners vor einer Zeile
/// höchstens.
const PREFIX_MAX: usize = 24;

/// Der Takt der Restzeit an Ort und Stelle.
const TICK: Duration = Duration::from_secs(1);

/// Wie gezeichnet wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// An Ort und Stelle, in der Breite des Terminals.
    InPlace,
    /// Eine Zeile je Änderung.
    Plain,
}

/// Der Weg ohne Bewegung des Cursors, wenn `--plain` dasteht, die
/// Einstellung `plain` sagt oder die Ausgabe kein Terminal ist.
pub(super) const fn mode(plain_flag: bool, setting: StatusLine, terminal: bool) -> Mode {
    if plain_flag || !terminal || matches!(setting, StatusLine::Plain) {
        Mode::Plain
    } else {
        Mode::InPlace
    }
}

/// Was `watch` von den Sitzungen weiß.
#[derive(Debug, Default)]
pub(super) struct Board {
    /// Die Sitzungen in der Reihenfolge ihres ersten Schnappschusses.
    sessions: Vec<Snapshot>,
    /// Der Hintergrunddienst, sobald er gemeldet ist.
    daemon: Option<v1::DaemonStatus>,
    /// `ui.status_fields`.
    chosen: Vec<StatusField>,
    /// Ob nach einer Sitzung gefragt wurde (`SESSION`).
    one: bool,
}

impl Board {
    pub(super) fn new(chosen: Vec<StatusField>, one: bool) -> Self {
        Self {
            chosen,
            one,
            ..Self::default()
        }
    }

    /// Ein Ereignis des Stroms. Gibt die Kennung einer beendeten Sitzung
    /// zurück.
    pub(super) fn apply(
        &mut self,
        event: v1::sessions_event::Event,
        received_at: SystemTime,
    ) -> Option<String> {
        match event {
            v1::sessions_event::Event::Snapshot(status) => {
                let snapshot = Snapshot {
                    status,
                    received_at,
                };
                match self
                    .sessions
                    .iter_mut()
                    .find(|known| known.status.session_id == snapshot.status.session_id)
                {
                    // Ein älterer Schnappschuss ersetzt keinen neueren.
                    Some(known) if known.status.revision > snapshot.status.revision => {}
                    Some(known) => *known = snapshot,
                    None => self.sessions.push(snapshot),
                }
                None
            }
            v1::sessions_event::Event::Daemon(daemon) => {
                self.daemon = Some(daemon);
                None
            }
            v1::sessions_event::Event::EndedSessionId(id) => {
                self.sessions.retain(|known| known.status.session_id != id);
                Some(id)
            }
        }
    }

    /// Ob gezeichnet werden kann: Der Hintergrunddienst kommt nach den
    /// Schnappschüssen, und erst mit ihm stimmt „+N in other sessions".
    pub(super) const fn ready(&self) -> bool {
        self.daemon.is_some()
    }

    /// Je Sitzung ihre Kennung und eine Zeile in `columns` Zellen; `None`
    /// für die lange Form ohne Grenze. `now` ist die eigene Uhr; `None`
    /// heißt: die Uhr beim Empfang des jeweiligen Schnappschusses, damit eine
    /// Zeile ohne Änderung gleich bleibt. Der Name des Projektordners davor
    /// wird in der Mitte gekürzt, damit der Zeile selbst mindestens
    /// [`status_text::MIN_COLUMNS`] Zellen bleiben.
    pub(super) fn lines(
        &self,
        columns: Option<usize>,
        now: Option<SystemTime>,
        style: Style,
    ) -> Vec<(String, String)> {
        if self.sessions.is_empty() {
            return vec![(String::new(), "No session is running".to_owned())];
        }
        let prefixed = self.sessions.len() > 1 && !self.one;
        self.sessions
            .iter()
            .map(|snapshot| {
                let fields = status_text::fields(snapshot, self.daemon.as_ref(), &self.chosen);
                let name = folder_name(&snapshot.status, style.utf8);
                let name = match columns {
                    None => Some(name),
                    Some(columns) => {
                        let room = columns
                            .saturating_sub(status_text::MIN_COLUMNS + 2)
                            .min(PREFIX_MAX);
                        (room > 0).then(|| status_text::middle(&name, room, style.utf8))
                    }
                };
                let prefix = match name {
                    Some(name) if prefixed => format!("{name}: "),
                    _ => String::new(),
                };
                let columns = columns.map_or(usize::MAX, |columns| {
                    columns.saturating_sub(status_text::width(&prefix))
                });
                let now = now.unwrap_or(snapshot.received_at);
                let line = format!("{prefix}{}", status_text::fit(&fields, columns, now, style));
                (snapshot.status.session_id.clone(), line)
            })
            .collect()
    }
}

/// Der Name des Projektordners, sonst die Kennung der Sitzung.
fn folder_name(status: &v1::SessionStatus, utf8: bool) -> String {
    let name = std::path::Path::new(&status.project_dir)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| status.session_id.clone());
    let name = sanitize_note(&name).replace('\t', " ");
    if utf8 {
        name
    } else {
        name.chars()
            .map(|ch| if ch.is_ascii() { ch } else { '?' })
            .collect()
    }
}

/// Zeichnet die Zeilen an Ort und Stelle neu.
#[derive(Debug, Default)]
pub(super) struct Painter {
    /// Wie viele Zeilen zuletzt standen; der Cursor steht in der letzten.
    drawn: usize,
}

impl Painter {
    /// Die Bytes, die `lines` an die Stelle der letzten Zeilen setzen.
    pub(super) fn frame(&mut self, lines: &[String]) -> String {
        let mut out = String::new();
        if self.drawn > 1 {
            let _ = write!(out, "\x1b[{}A", self.drawn - 1);
        }
        let rows = self.drawn.max(lines.len());
        for row in 0..rows {
            if row > 0 {
                out.push('\n');
            }
            out.push_str("\r\x1b[2K");
            if let Some(line) = lines.get(row) {
                out.push_str(line);
            }
        }
        let extra = rows - lines.len();
        if extra > 0 && !lines.is_empty() {
            let _ = write!(out, "\x1b[{extra}A");
        }
        self.drawn = lines.len().max(1);
        out
    }
}

/// Ob die Umgebung UTF-8 verspricht: die erste gesetzte von `LC_ALL`,
/// `LC_CTYPE` und `LANG`.
pub(crate) fn utf8_locale(
    lc_all: Option<&str>,
    lc_ctype: Option<&str>,
    lang: Option<&str>,
) -> bool {
    [lc_all, lc_ctype, lang]
        .into_iter()
        .flatten()
        .find(|value| !value.is_empty())
        .is_some_and(|value| {
            let value = value.to_ascii_lowercase();
            value.contains("utf-8") || value.contains("utf8")
        })
}

/// Die Breite des Terminals an `stdout`.
fn columns() -> usize {
    rustix::termios::tcgetwinsize(rustix::stdio::stdout())
        .ok()
        .map(|size| usize::from(size.ws_col))
        .filter(|cols| *cols > 0)
        .unwrap_or(FALLBACK_COLUMNS)
}

/// `humanitl sessions watch` ohne `--json`.
///
/// # Errors
///
/// `DAEMON_001`, wenn der Hintergrunddienst fehlt oder während des Stroms
/// geht, die Befunde des Ladens der Konfiguration und des Aufrufs sonst.
pub(super) async fn run(ctx: &Context, session: Option<&str>, plain: bool) -> Result<u8, Failure> {
    use std::io::IsTerminal as _;

    let resolved = ctx.config()?;
    let config = &resolved.config;
    let terminal = std::io::stdout().is_terminal();
    let mode = mode(plain, config.terminal.status_line, terminal);
    let env = &ctx.env;
    let utf8 = utf8_locale(env.get("LC_ALL"), env.get("LC_CTYPE"), env.get("LANG"));
    let style = Style {
        utf8,
        colour: mode == Mode::InPlace
            && colour_allowed(env.get("NO_COLOR"), env.get("TERM"), terminal),
    };

    let mut client = ctx.connect().await?;
    let mut stream = client
        .sessions(v1::SessionsRequest {
            session_ids: session.map(str::to_owned).into_iter().collect(),
            follow: true,
        })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Sessions")))?
        .into_inner();

    let mut board = Board::new(config.ui.status_fields.clone(), session.is_some());
    let mut painter = Painter::default();
    let mut printed: HashMap<String, String> = HashMap::new();
    let mut drawn_once = false;
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let event = tokio::select! {
            event = stream.next() => event,
            _ = tick.tick(), if mode == Mode::InPlace => {
                if board.ready() {
                    let lines = in_place(&board, style);
                    to_stdout(format_args!("{}", painter.frame(&lines)));
                    drawn_once = true;
                }
                continue;
            }
        };
        let Some(event) = event else { break };
        let event = match event {
            Ok(event) => event,
            Err(status) => {
                // Die Eingabeaufforderung beginnt auf einer eigenen Zeile,
                // nicht hinter der Statuszeile.
                if drawn_once {
                    to_stdout(format_args!("\n"));
                }
                return Err(Failure::new(stream_ended(&status)));
            }
        };
        let Some(event) = event.event else { continue };
        let ended = board.apply(event, SystemTime::now());
        if !board.ready() {
            continue;
        }
        match mode {
            Mode::InPlace => {
                let lines = in_place(&board, style);
                to_stdout(format_args!("{}", painter.frame(&lines)));
                drawn_once = true;
            }
            Mode::Plain => {
                if let Some(id) = ended {
                    printed.remove(&id);
                    ctx.render
                        .line(&format!("Session {} ended", sanitize_note(&id)));
                }
                for line in changed(&mut printed, board.lines(None, None, style)) {
                    ctx.render.line(&line);
                }
            }
        }
    }
    if drawn_once {
        to_stdout(format_args!("\n"));
    }
    Ok(EXIT_OK)
}

/// Die Zeilen an Ort und Stelle: eine Zelle schmaler als das Terminal, damit
/// die letzte Zelle keinen Zeilenumbruch auslöst.
fn in_place(board: &Board, style: Style) -> Vec<String> {
    board
        .lines(
            Some(columns().saturating_sub(1)),
            Some(SystemTime::now()),
            style,
        )
        .into_iter()
        .map(|(_, line)| line)
        .collect()
}

/// Die Zeilen, deren Sitzung zuletzt eine andere Zeile geschrieben hat;
/// `printed` merkt sich je Sitzung die zuletzt geschriebene.
pub(super) fn changed(
    printed: &mut HashMap<String, String>,
    lines: Vec<(String, String)>,
) -> Vec<String> {
    lines
        .into_iter()
        .filter_map(|(id, line)| {
            (printed.get(&id) != Some(&line)).then(|| {
                printed.insert(id, line.clone());
                line
            })
        })
        .collect()
}

/// Der Befund, wenn der Strom mit einem Fehler endet: Ohne eigenen Befund
/// des Hintergrunddiensts heißt ein abgerissener Strom, dass er gegangen
/// ist (`DAEMON_001`).
pub(super) fn stream_ended(status: &tonic::Status) -> Diagnostic {
    let diagnostic = status_diagnostic(status, "Sessions");
    let gone = matches!(
        status.code(),
        tonic::Code::Unknown | tonic::Code::Cancelled | tonic::Code::Internal
    ) && humanitl_ipc::diagnostic_from_status(status).is_none();
    if !gone {
        return diagnostic;
    }
    Diagnostic::builder(codes::DAEMON_001, Severity::Blocking)
        .why(format!(
            "the background service closed the status stream: {}",
            status.message()
        ))
        .fix(humanitl_ipc::auth::no_daemon_fix_here())
        .build()
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
