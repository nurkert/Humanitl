//! Die Statuszeile im Terminal einer Sitzung (GitHub #147, ADR-0026 Punkt 2):
//! eine freie unterste Zeile, zwischen der Ausgabe des Agenten neu gezeichnet.
//!
//! Drei Arten, nach `terminal.status_line` ([`kind`]):
//!
//! - **`row`** (Vorgabe): Die Sitzung bekommt eine Zeile weniger, als das
//!   Terminal hat ([`session_size`], über `Open` und jede Größenänderung der
//!   `Terminal`-RPC, ADR-0024 Punkt 9). Ein Rollbereich über den Zeilen des
//!   Agenten (`CSI 1 ; Zeilen-1 r`) hält dessen Ausgabe aus der untersten
//!   Zeile, und [`StatusRow`] schreibt die Zeile aus `status_text::fit` mit
//!   gesichertem und zurückgeholtem Cursor (`ESC 7`, `ESC 8`) hinein.
//! - **`plain`**, und jeder lesende Anschluss (er darf die Größe nicht
//!   ändern): keine freie Zeile, keine Bewegung des Cursors, keine Farbe.
//!   Eine Zeile vor dem Anschluss und eine nach dem Abhängen, dazu die einer
//!   Frist, die währenddessen verstrich ([`Board::plain_lines`]).
//! - **`off`**: nichts außer der Glocke von `terminal.bell_on_hold`.
//!
//! # Wann gezeichnet wird
//!
//! Nur zwischen zwei ganzen Stücken der Ausgabe, in derselben Schleife und
//! über denselben Schreiber wie Stück und Glocke ([`AgentView::status`]),
//! und nur, wenn [`AgentView::row_free`] es erlaubt: keine Ansicht offen,
//! kein UTF-8-Zeichen halb geschrieben, keine Folge offen, und kein
//! gesicherter Cursor des Agenten offen (`ESC 7` oder `CSI s` ohne sein
//! `ESC 8`): Das Terminal hat nur einen Platz dafür. Solange wartet die
//! Zeile, ohne Frist; eine veraltete Zeile ist harmlos, ein verschobener
//! Cursor des Agenten nicht. Anlass ist ein
//! neuer Schnappschuss, der Takt der Restzeit ([`TICK`], nur wenn sich der
//! Text dadurch ändert) oder ein Stück, das die Zeile getroffen haben kann
//! ([`super::stream::Disturbance`]): ein eigener Rollbereich des Agenten,
//! `ESC c`, ein Wechsel des Schirms (`CSI ? 1049 h/l`) oder ein Löschen des
//! Schirms (`CSI J`). Danach gehen Rollbereich und Zeile zusammen hinaus;
//! einen Rollbereich, den der Agent innerhalb seiner Zeilen gesetzt hat,
//! stellt die Zeile genau so wieder her.
//!
//! Eine Größenänderung auf `Zeilen - 1` gibt dem Agenten ein `SIGWINCH`;
//! sie geht deshalb nur beim Anschluss und bei einer echten Änderung der
//! Größe hinaus, nie je Zeichnen.
//!
//! # Was nie geschieht
//!
//! Nichts davon geht an den Daemon, in die Aufzeichnung oder durch den
//! Filter: Die Zeile ist Ausgabe des Clients an sein eigenes Terminal. Jeder
//! Text darin kommt aus `status_text`, das alles bereinigt, was vom
//! Hintergrunddienst kommt. Die Zeile schaltet keinen Modus des Terminals,
//! den der Agent gesetzt hat (Klammern, kitty-Protokoll, Cursor).
//!
//! # Hinaus
//!
//! Beim Abhängen, am Ende des Stroms und bei einem Signal schreibt der
//! Anschluss [`LEAVE`]: Rollbereich zurück auf den ganzen Schirm, unterste
//! Zeile leer, Cursor wo er war. Bei einer Panik schreibt dieselbe Folge der
//! Hook des Wächters (`tui::guard::RowGuard`), gespannt, sobald die Zeile
//! zum ersten Mal steht. Nur wenn das Terminal weg ist, wird nichts
//! geschrieben.

use std::io::{self, Write};
use std::time::{Duration, SystemTime};

use humanitl_config::{StatusField, StatusLine};
use humanitl_ipc::v1;

use super::view::AgentView;
use crate::tui::guard::RowGuard;

mod feed;

use crate::status_text::{self, MIN_COLUMNS, Snapshot, Style};
pub use feed::{Setup, next, style};

/// Unter so vielen Zeilen gibt es keine freie Zeile.
pub const MIN_ROWS: u32 = 5;

/// Der Hinweis beim Anschluss an ein Terminal, das für die Zeile zu klein
/// ist; einmal je Anschluss.
pub const TOO_SMALL: &str =
    "The terminal is too small for the status line; humanitl sessions watch shows it elsewhere.";

/// Der Takt der Restzeit: Gezeichnet wird dabei nur, wenn sich der Text
/// ändert, also höchstens einmal je Sekunde.
pub const TICK: Duration = Duration::from_secs(1);

/// So lange wartet `plain` vor dem Anschluss auf den ersten Stand.
pub const READY_WAIT: Duration = Duration::from_secs(1);

/// Die Folge hinaus: Cursor sichern, Ursprungsmodus aus und Zeichensatz
/// ASCII ([`NEUTRAL`]), Rollbereich auf den ganzen Schirm, in die unterste
/// Zeile (`CSI 999 ; 1 H` endet dort, wie groß der Schirm auch ist), Stile
/// zurück, Zeile leeren, Cursor zurück. Unabhängig von der Größe, damit der
/// Panik-Hook sie vorher kennt.
pub const LEAVE: &[u8] = b"\x1b7\x1b[?6l\x1b(B\x0f\x1b[r\x1b[999;1H\x1b[0m\x1b[2K\x1b8";

/// Was nach dem eigenen `ESC 7` gilt, damit die Zeile wirklich in der
/// untersten Zeile und in lesbaren Zeichen steht: Ursprungsmodus aus
/// (`CSI ? 6 l`, sonst zählt `CSI Zeile H` ab dem Rollbereich), `G0` als
/// ASCII (`ESC ( B`) und `G0` gewählt (`SI`). `ESC 8` holt alle drei zurück,
/// wie der Agent sie gesetzt hatte.
const NEUTRAL: &str = "\x1b[?6l\x1b(B\x0f";

/// Was ein Anschluss mit dem Status tut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Die freie unterste Zeile.
    Row,
    /// Eine Zeile vor dem Anschluss und eine nach dem Abhängen.
    Plain,
    /// Nichts.
    Off,
}

/// Die Art eines Anschlusses: `terminal.status_line`, ein lesender
/// Anschluss wie `plain` (er darf die Größe nicht ändern, ADR-0024 Punkt 9),
/// und ohne Terminal an der Ausgabe nichts: Dort wäre jede Zeile ein fremdes
/// Byte im Mitschnitt.
#[must_use]
pub const fn kind(setting: StatusLine, read_only: bool, terminal: bool) -> Kind {
    match setting {
        _ if !terminal => Kind::Off,
        StatusLine::Off => Kind::Off,
        StatusLine::Plain => Kind::Plain,
        StatusLine::Row if read_only => Kind::Plain,
        StatusLine::Row => Kind::Row,
    }
}

/// Die gewählten Felder (`ui.status_fields`) als Maske, damit
/// [`super::Keys`] kopierbar bleibt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chosen(u16);

impl Chosen {
    /// Die Maske der genannten Felder.
    #[must_use]
    pub fn new(fields: &[StatusField]) -> Self {
        Self(
            StatusField::ALL
                .iter()
                .enumerate()
                .filter(|(_, field)| fields.contains(field))
                .fold(0, |mask, (index, _)| mask | (1 << index)),
        )
    }

    /// Die Felder in der Reihenfolge der Zeile.
    #[must_use]
    pub fn fields(self) -> Vec<StatusField> {
        StatusField::ALL
            .iter()
            .enumerate()
            .filter(|(index, _)| self.0 & (1 << index) != 0)
            .map(|(_, field)| *field)
            .collect()
    }
}

/// Ob ein Terminal dieser Größe (Spalten, Zeilen) eine freie Zeile bekommt:
/// mindestens 20 Spalten und 5 Zeilen. Eine unbekannte Größe (0) nie.
#[must_use]
pub fn fits((cols, rows): (u32, u32)) -> bool {
    usize::try_from(cols).is_ok_and(|cols| cols >= MIN_COLUMNS) && rows >= MIN_ROWS
}

/// Die Größe des eigenen Terminals, wie es sie meldet; (0, 0), wenn es keine
/// meldet.
#[must_use]
pub fn outer_size() -> (u32, u32) {
    rustix::termios::tcgetwinsize(rustix::stdio::stdin()).map_or((0, 0), |size| {
        (u32::from(size.ws_col), u32::from(size.ws_row))
    })
}

/// Die Größe, die die Sitzung bekommt: eine Zeile weniger, wenn die Zeile
/// frei gehalten wird und passt; sonst die des Terminals, eine unbekannte
/// durch [`crate::tty::FALLBACK_SIZE`] ersetzt, wie bisher.
#[must_use]
pub fn session_size(reserve: bool, outer: (u32, u32)) -> (u32, u32) {
    if reserve && fits(outer) {
        return (outer.0, outer.1 - 1);
    }
    let (cols, rows) = crate::tty::FALLBACK_SIZE;
    (
        if outer.0 == 0 { cols } else { outer.0 },
        if outer.1 == 0 { rows } else { outer.1 },
    )
}

/// Was ein Anschluss vom Status weiß: der Schnappschuss der eigenen Sitzung
/// und der Hintergrunddienst.
#[derive(Debug, Default)]
pub struct Board {
    /// Die angeschlossene Sandbox; leer heißt „die laufende Sitzung".
    sandbox: String,
    /// Die Kennung der eigenen Sitzung, sobald ihr erster Schnappschuss kam.
    own: Option<String>,
    /// Ihr neuester Schnappschuss; `None`, bevor einer kam und nachdem sie
    /// endete.
    snapshot: Option<Snapshot>,
    /// Der Hintergrunddienst, sobald er gemeldet ist.
    daemon: Option<v1::DaemonStatus>,
    /// `ui.status_fields`.
    chosen: Vec<StatusField>,
    /// Der Flow der letzten verstrichenen Frist, die schon gesagt ist.
    passed_flow: Option<String>,
    /// Eine Frist, die verstrich, seit der Anschluss den Schirm übergab
    /// (`plain`), in langer Form.
    missed: Option<String>,
}

impl Board {
    /// Ein leerer Stand für die Sandbox `sandbox` (leer: die laufende).
    #[must_use]
    pub fn new(sandbox: &str, chosen: Chosen) -> Self {
        Self {
            sandbox: sandbox.to_owned(),
            chosen: chosen.fields(),
            ..Self::default()
        }
    }

    /// Ein Ereignis des Abonnements, empfangen zu `at` nach der eigenen Uhr.
    pub fn apply(&mut self, event: v1::sessions_event::Event, at: SystemTime) {
        match event {
            v1::sessions_event::Event::Snapshot(status) => {
                let ours = match &self.own {
                    Some(own) => *own == status.session_id,
                    None => self.sandbox.is_empty() || self.sandbox == status.sandbox_id,
                };
                let older = self
                    .snapshot
                    .as_ref()
                    .is_some_and(|known| known.status.revision > status.revision);
                if !ours || older {
                    return;
                }
                self.own = Some(status.session_id.clone());
                self.note_passed(&status);
                self.snapshot = Some(Snapshot {
                    status,
                    received_at: at,
                });
            }
            v1::sessions_event::Event::Daemon(daemon) => self.daemon = Some(daemon),
            v1::sessions_event::Event::EndedSessionId(id) => {
                if self.own.as_deref() == Some(id.as_str()) {
                    self.snapshot = None;
                }
            }
        }
    }

    /// Merkt sich eine neu verstrichene Frist. Die erste, die beim
    /// Anschluss schon dastand, steht in der Zeile davor und gilt als
    /// gesagt.
    fn note_passed(&mut self, status: &v1::SessionStatus) {
        let Some(block) = status.last_block.as_ref() else {
            return;
        };
        if block.outcome != v1::WhyOutcome::DeadlinePassed as i32
            || self.passed_flow.as_deref() == Some(block.flow_id.as_str())
        {
            return;
        }
        let first = self.snapshot.is_none() && self.passed_flow.is_none();
        self.passed_flow = Some(block.flow_id.clone());
        if !first {
            self.missed = Some(status_text::last_block(Some(block)));
        }
    }

    /// Ob der Hintergrunddienst sich schon gemeldet hat. Er kommt nach den
    /// Schnappschüssen aller Sitzungen.
    #[must_use]
    pub const fn knows_daemon(&self) -> bool {
        self.daemon.is_some()
    }

    /// Ob es etwas zu zeigen gibt: der Schnappschuss der eigenen Sitzung und
    /// der Hintergrunddienst (erst mit ihm stimmt „+N in other sessions").
    #[must_use]
    pub const fn ready(&self) -> bool {
        self.snapshot.is_some() && self.daemon.is_some()
    }

    /// Die Zeile in höchstens `columns` Zellen; leer ohne Stand.
    #[must_use]
    pub fn line(&self, columns: usize, now: SystemTime, style: Style) -> String {
        match (&self.snapshot, &self.daemon) {
            (Some(snapshot), Some(daemon)) => {
                let fields = status_text::fields(snapshot, Some(daemon), &self.chosen);
                status_text::fit(&fields, columns, now, style)
            }
            _ => String::new(),
        }
    }

    /// Die Zeilen von `plain` in `columns` Zellen, ohne Farbe: der Stand und,
    /// einmal, eine Frist, die verstrich, seit der Schirm übergeben war und
    /// die der Stand nicht schon nennt. Leer ohne Stand.
    pub fn plain_lines(&mut self, columns: usize, now: SystemTime, utf8: bool) -> Vec<String> {
        if !self.ready() {
            return Vec::new();
        }
        let style = Style {
            utf8,
            colour: false,
        };
        let line = self.line(columns, now, style);
        let mut lines = vec![line];
        if let Some(missed) = self.missed.take()
            && !lines[0].contains(&missed)
        {
            lines.push(missed);
        }
        lines.retain(|line| !line.is_empty());
        lines
    }
}

/// Was vor dem nächsten Zeichnen der Zeile fällig ist.
#[derive(Debug, Default)]
struct Due {
    /// Der Rollbereich muss wieder hinaus.
    region: bool,
    /// Der Rollbereich des Agenten ist nach einer Größenänderung zu
    /// vergessen.
    resized: bool,
    /// Die Zeile, in der die Statuszeile vor einer Vergrößerung stand und
    /// die jetzt dem Agenten gehört: wird beim nächsten Zeichnen geleert.
    stale: Option<u32>,
}

/// Die freie unterste Zeile eines Anschlusses.
#[derive(Debug)]
pub struct StatusRow {
    /// Ob dieser Anschluss die Zeile frei hält (`row`, ein Abonnement, ein
    /// schreibender Anschluss an einem Terminal). Fest für den Anschluss.
    reserve: bool,
    /// Die Größe des eigenen Terminals; (0, 0) unbekannt.
    size: (u32, u32),
    /// Der Stand.
    board: Board,
    /// Zeichensatz und Farbe.
    style: Style,
    /// Der Text, der zuletzt in der Zeile stand; `None` heißt neu zeichnen.
    drawn: Option<String>,
    /// Was vor dem nächsten Zeichnen fällig ist.
    due: Due,
    /// Ob die Zeile gerade frei gehalten auf dem Schirm steht.
    shown: bool,
    /// Ob die Zeile den Panik-Hook des Wächters bekommt (im Anschluss ja, in
    /// den Tests nicht: Der Hook ist global).
    guards: bool,
    /// Der Wächter, sobald die Zeile steht.
    guard: Option<RowGuard>,
}

impl StatusRow {
    /// Eine Zeile für ein Terminal der Größe `size`.
    #[must_use]
    pub const fn new(reserve: bool, size: (u32, u32), board: Board, style: Style) -> Self {
        Self {
            reserve,
            size,
            board,
            style,
            drawn: None,
            due: Due {
                region: true,
                resized: false,
                stale: None,
            },
            shown: false,
            guards: false,
            guard: None,
        }
    }

    /// Mit dem Panik-Hook des Wächters: Er wird gespannt, sobald die Zeile
    /// zum ersten Mal steht, und gelöst, wenn sie geht.
    #[must_use]
    pub const fn with_guard(mut self) -> Self {
        self.guards = true;
        self
    }

    /// Ob dieser Anschluss überhaupt eine Zeile kennt; für den Takt.
    #[must_use]
    pub const fn ticks(&self) -> bool {
        self.reserve
    }

    /// Die Größe für die Sitzung, nach der zuletzt gemeldeten des Terminals.
    #[must_use]
    pub fn session_size(&self) -> (u32, u32) {
        session_size(self.reserve, self.size)
    }

    /// Der Stand.
    pub const fn board(&mut self) -> &mut Board {
        &mut self.board
    }

    /// Ein Ereignis des Abonnements.
    pub fn apply(&mut self, event: v1::sessions_event::Event, at: SystemTime) {
        self.board.apply(event, at);
    }

    /// Das Terminal hat eine neue Größe: Viele Terminals setzen dabei den
    /// Rollbereich zurück, also gehen Rollbereich und Zeile neu hinaus.
    ///
    /// Stand die Zeile in einer Zeile, die jetzt dem Agenten gehört (das
    /// Terminal wurde höher), wird sie dort geleert; den Rollbereich des
    /// Agenten vergisst die Zeile, denn das Terminal hat ihn zurückgesetzt.
    pub fn resize(&mut self, size: (u32, u32)) {
        if self.shown && self.size.1 < size.1 {
            self.due.stale = Some(self.size.1);
        }
        self.size = size;
        self.due.resized = true;
        self.invalidate();
    }

    /// Nach einer Ansicht über dem Agenten: Rollbereich und Zeile neu, mit
    /// dem Neuzeichnen des Agenten (`prefix::redraw`).
    pub fn invalidate(&mut self) {
        self.due.region = true;
        self.drawn = None;
    }

    /// Zeichnet, was fällig ist, zwischen zwei ganzen Stücken: nach einem
    /// Stück, einem Schnappschuss, dem Takt, einer Größenänderung oder einer
    /// Ansicht. Was nicht gehen darf ([`AgentView::row_free`]), bleibt
    /// fällig bis zum nächsten Mal.
    ///
    /// # Errors
    ///
    /// Wenn das Terminal nicht mehr schreibt.
    pub fn settle<W: Write>(&mut self, view: &mut AgentView<W>, now: SystemTime) -> io::Result<()> {
        let disturbance = view.take_disturbance();
        if disturbance.region {
            self.due.region = true;
        }
        if disturbance.row {
            self.drawn = None;
        }
        if !self.reserve {
            return Ok(());
        }
        if std::mem::take(&mut self.due.resized) {
            view.forget_agent_region();
        }
        if !fits(self.size) {
            view.set_agent_rows(0);
            // Zu klein geworden: Rollbereich zurück und Zeile leer, einmal.
            if self.shown && view.row_free() {
                view.status(LEAVE)?;
                self.shown = false;
                self.due.stale = None;
                self.guard = None;
            }
            return Ok(());
        }
        view.set_agent_rows(self.size.1 - 1);
        let columns = usize::try_from(self.size.0)
            .unwrap_or(MIN_COLUMNS)
            .saturating_sub(1);
        let text = self.board.line(columns, now, self.style);
        if self.shown && !self.due.region && self.drawn.as_deref() == Some(text.as_str()) {
            return Ok(());
        }
        if !view.row_free() {
            return Ok(());
        }
        let bytes = self.frame(view.agent_region(), &text);
        view.status(&bytes)?;
        self.shown = true;
        self.due.region = false;
        self.due.stale = None;
        self.drawn = Some(text);
        if self.guards && self.guard.is_none() {
            self.guard = RowGuard::arm(LEAVE.to_vec());
        }
        Ok(())
    }

    /// Die Bytes eines Zeichnens: beim ersten Mal Platz schaffen, dann, wenn
    /// fällig, den Rollbereich, dann die Zeile.
    fn frame(&self, agent_region: (u32, u32), text: &str) -> Vec<u8> {
        let rows = self.size.1;
        let mut bytes = Vec::new();
        if !self.shown {
            // Steht der Cursor in der untersten Zeile, liefe die Ausgabe des
            // Agenten sonst dort weiter: eine Zeile hinab (am Ende rollt der
            // Schirm) und wieder hinauf. Im Rohmodus ist `\n` nur der
            // Zeilenvorschub, die Spalte bleibt.
            bytes.extend_from_slice(b"\n\x1b[A");
        }
        if self.due.region || !self.shown {
            bytes.extend(region(agent_region, rows - 1));
        }
        if let Some(old) = self.due.stale.filter(|old| *old < rows) {
            bytes.extend(draw(old, ""));
        }
        bytes.extend(draw(rows, text));
        bytes
    }

    /// Gibt die Zeile zurück, wenn sie steht: Rollbereich auf den ganzen
    /// Schirm, Zeile leer ([`LEAVE`]). Für jeden Weg hinaus, auf dem das
    /// Terminal noch da ist.
    /// Danach ist der Wächter gelöst.
    pub fn leave<W: Write>(&mut self, view: &mut AgentView<W>) {
        if self.shown {
            let _ = view.status(LEAVE);
            self.shown = false;
        }
        self.guard = None;
    }
}

/// Der Rollbereich über den `rows` Zeilen des Agenten, mit gesichertem
/// Cursor (`CSI r` setzt ihn nach oben links). Einen Bereich, den der Agent
/// innerhalb seiner Zeilen gesetzt hat (`agent`: oben, unten, 0 bis zum
/// Ende), behält er; einer, der bis in die freie Zeile reicht, endet davor.
fn region((top, bottom): (u32, u32), rows: u32) -> Vec<u8> {
    let bottom = if bottom == 0 || bottom > rows {
        rows
    } else {
        bottom
    };
    let top = if top >= bottom { 1 } else { top };
    format!("\x1b7\x1b[{top};{bottom}r\x1b8").into_bytes()
}

/// Die Zeile `row` mit `text`: Cursor sichern (mit ihm Stile, Zeichensatz
/// und Ursprungsmodus des Agenten), [`NEUTRAL`], hinunter, Stile zurück,
/// Zeile leeren, Text, Cursor zurück.
fn draw(row: u32, text: &str) -> Vec<u8> {
    format!("\x1b7{NEUTRAL}\x1b[{row};1H\x1b[0m\x1b[2K{text}\x1b8").into_bytes()
}

#[cfg(test)]
#[path = "status_row_tests.rs"]
mod tests;
