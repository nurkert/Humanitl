//! Die Statuszeile einer Sitzung (ADR-0026 Punkt 2, GitHub #146): neun
//! Felder in fester Reihenfolge, je mit langer und kurzer Form, und wie sie
//! in eine Breite passen.
//!
//! Reine Funktionen ohne Ein- und Ausgabe: [`fields`] fasst einen
//! Schnappschuss in Felder, [`fit`] macht daraus eine Zeile für eine Breite
//! und einen Zeitpunkt. Dieselbe Zeile steht in der freien Zeile des
//! Terminals einer Sitzung (1.3b), in `humanitl sessions watch` und, ohne
//! Farbe, in `--plain`. Entschieden wird hier nichts: Jeder Wert kommt aus
//! dem Schnappschuss; die Zeile ist Darstellung.
//!
//! Die Frist der wartenden Anfragen zählt nicht ab dem Empfang herunter,
//! sondern ab `nearest_deadline`, korrigiert um den Abstand zwischen
//! `server_time` und der eigenen Uhr beim Empfang ([`Snapshot`]). Eine Uhr,
//! die dem Hintergrunddienst vorausgeht, zeigt so dieselbe Restzeit wie eine,
//! die mit ihm geht.

use std::fmt::Write as _;
use std::time::{Duration, SystemTime};

use humanitl_config::StatusField;
use humanitl_ipc::v1;
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

use super::ORDER;
use crate::render::{Paint, paint};

/// In dieser Reihenfolge verlassen Felder eine Zeile, die auch in kurzer
/// Form zu breit ist. `holds` und `service` fehlen: Sie gehen nie.
pub const DROP_ORDER: [StatusField; 7] = [
    StatusField::Agent,
    StatusField::Changes,
    StatusField::Model,
    StatusField::Folder,
    StatusField::Network,
    StatusField::Isolation,
    StatusField::LastBlock,
];

/// Unter dieser Breite gibt es keine Zeile.
pub const MIN_COLUMNS: usize = 20;

/// So lange steht eine verstrichene Frist in langer Form und geht nicht
/// (ADR-0026 Punkt 4.2).
pub const PASSED_DEADLINE_SHOWN: Duration = Duration::from_secs(10);

/// Ab dieser Zahl wartender Anfragen steht in der engsten Form `holds`
/// „9999+": So passen `holds` und `service` bei 20 Spalten immer ganz.
const BARE_MAX: u32 = 9999;

/// So wenige Zellen bleiben einem gekürzten Host mindestens.
const HOST_MIN: usize = 5;

/// Unter dieser Restzeit bekommt die Frist Farbe.
pub const DEADLINE_SOON: Duration = Duration::from_secs(30);

/// Ein Schnappschuss und wann er ankam, nach der eigenen Uhr.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// Der Stand der Sitzung.
    pub status: v1::SessionStatus,
    /// Die eigene Uhr, als der Schnappschuss ankam.
    pub received_at: SystemTime,
}

impl Snapshot {
    /// Ein Zeitpunkt des Hintergrunddiensts auf der eigenen Uhr: um den
    /// Abstand zu `server_time` verschoben. Ohne `server_time` gilt er, wie
    /// er ist.
    fn local(&self, at: &prost_types::Timestamp) -> SystemTime {
        let Some(server) = self.status.server_time.as_ref() else {
            return timestamp(at);
        };
        let offset = nanos(at) - nanos(server);
        shift(self.received_at, offset)
    }
}

/// Zeichensatz und Farbe der Zeile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    /// Ein Gebietsschema mit UTF-8: Felder durch ` · ` getrennt. Sonst
    /// ` | ` und nur ASCII.
    pub utf8: bool,
    /// ANSI-Farbe, die wiederholt, was ein Wort sagt.
    pub colour: bool,
}

/// Wie ein Feld gefärbt wird; die Farbe sagt nie etwas, das kein Wort sagt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    /// Ohne Farbe.
    Plain,
    /// Ein Modellserver in der Cloud.
    Cloud,
    /// Ein Problem des Hintergrunddiensts.
    Problem,
}

/// Ein Stück eines Felds: Text oder die Restzeit bis zur nächsten Frist.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Clock,
}

/// Ein Feld der Zeile, mit langer und kurzer Form.
#[derive(Debug, Clone)]
pub struct Field {
    /// Welches der neun.
    pub name: StatusField,
    long: Vec<Part>,
    short: Vec<Part>,
    tone: Tone,
    /// `holds`: die nächste Frist auf der eigenen Uhr.
    deadline: Option<SystemTime>,
    /// `last_block` mit verstrichener Frist: wann, auf der eigenen Uhr.
    passed_at: Option<SystemTime>,
    /// `holds`: die Zahl, für die engsten Formen.
    count: Option<u32>,
    /// `last_block`: Host und Ausgang, damit eine verstrichene Frist den
    /// Host kürzen kann und „deadline passed" behält.
    block: Option<(String, String)>,
}

/// In welcher Form ein Feld steht. Nur `holds` kennt `Compact` und `Bare`,
/// nur eine verstrichene Frist `Host`; jedes andere Feld steht dort kurz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Long,
    Short,
    /// `holds` ohne inneren Trenner: „1000 4:59".
    Compact,
    /// `holds` nur mit der Zahl, ab 10 000 als „9999+"; eine verstrichene
    /// Frist nur als „deadline passed".
    Bare,
    /// Die verstrichene Frist mit einem Host von höchstens so vielen Zellen,
    /// in der Mitte gekürzt.
    Host(usize),
}

impl Field {
    fn new(name: StatusField, long: Vec<Part>, short: Vec<Part>) -> Self {
        Self {
            name,
            long,
            short,
            tone: Tone::Plain,
            deadline: None,
            passed_at: None,
            count: None,
            block: None,
        }
    }

    /// Eine verstrichene Frist, jünger als zehn Sekunden: lang, und sie
    /// geht nicht.
    fn pinned(&self, now: SystemTime) -> bool {
        self.passed_at.is_some_and(|at| {
            now.duration_since(at)
                .map_or(true, |age| age < PASSED_DEADLINE_SHOWN)
        })
    }

    /// Die Restzeit bis zur Frist; 0, wenn sie verstrichen ist.
    fn left(&self, now: SystemTime) -> Option<Duration> {
        self.deadline
            .map(|deadline| deadline.duration_since(now).unwrap_or_default())
    }

    /// Der Text einer Form, ohne Farbe.
    fn text(&self, form: Form, now: SystemTime, style: Style) -> String {
        let inner = if style.utf8 { " · " } else { " - " };
        let clock_now = || clock(self.left(now).unwrap_or_default());
        match (form, self.count, self.block.as_ref()) {
            (Form::Compact, Some(count), _) if self.deadline.is_some() => {
                return format!("{count} {}", clock_now());
            }
            (Form::Compact | Form::Bare, Some(count), _) => {
                return if count > BARE_MAX {
                    format!("{BARE_MAX}+")
                } else {
                    count.to_string()
                };
            }
            (Form::Bare, _, Some((_, outcome))) => return printable(outcome, style.utf8),
            (Form::Host(cells), _, Some((host, outcome))) => {
                let host = middle(&printable(host, style.utf8), cells, style.utf8);
                return printable(&format!("Blocked: {host}{inner}{outcome}"), style.utf8);
            }
            _ => {}
        }
        let parts = if form == Form::Long {
            &self.long
        } else {
            &self.short
        };
        let text = parts
            .iter()
            .map(|part| match part {
                Part::Text(text) => text.clone(),
                Part::Clock => clock_now(),
            })
            .collect::<Vec<_>>()
            .join(inner);
        printable(&text, style.utf8)
    }

    /// Die Farbe jetzt, falls eine.
    fn paint(&self, now: SystemTime) -> Option<Paint> {
        match self.tone {
            Tone::Problem => Some(Paint::Alert),
            Tone::Cloud => Some(Paint::Warn),
            Tone::Plain => self
                .left(now)
                .filter(|left| *left < DEADLINE_SOON)
                .map(|_| Paint::Warn),
        }
    }
}

/// Die Felder einer Sitzung in der Reihenfolge von [`super::ORDER`]: die gewählten
/// (`ui.status_fields`), `holds` und `service` immer, und jedes nur, wenn
/// seine Bedingung gilt. `daemon` ist `None`, wenn der Hintergrunddienst
/// nicht erreichbar ist.
#[must_use]
pub fn fields(
    snapshot: &Snapshot,
    daemon: Option<&v1::DaemonStatus>,
    chosen: &[StatusField],
) -> Vec<Field> {
    ORDER
        .iter()
        .filter(|name| name.always_shown() || chosen.contains(name))
        .filter_map(|name| field(*name, snapshot, daemon))
        .collect()
}

fn field(
    name: StatusField,
    snapshot: &Snapshot,
    daemon: Option<&v1::DaemonStatus>,
) -> Option<Field> {
    let status = &snapshot.status;
    match name {
        StatusField::Holds => holds(snapshot, daemon),
        StatusField::Service => service(daemon),
        StatusField::LastBlock => last_block(snapshot),
        StatusField::Isolation => status.isolation.as_ref().map(isolation),
        StatusField::Folder => status.folder.as_ref().map(folder),
        StatusField::Network => status.network.as_ref().map(network),
        StatusField::Model => status.model_server.as_ref().and_then(model),
        StatusField::Agent => status.agent.as_ref().map(agent),
        StatusField::Changes => changes(status),
    }
}

fn text(text: impl Into<String>) -> Part {
    Part::Text(text.into())
}

/// „2 wait for a decision · 0:42 · +3 in other sessions", kurz „2 · 0:42".
fn holds(snapshot: &Snapshot, daemon: Option<&v1::DaemonStatus>) -> Option<Field> {
    let holds = snapshot.status.holds.as_ref()?;
    if holds.count == 0 {
        return None;
    }
    let count = holds.count;
    let deadline = holds
        .nearest_deadline
        .as_ref()
        .map(|deadline| snapshot.local(deadline));
    let words = if count == 1 {
        "1 waits for a decision".to_owned()
    } else {
        format!("{count} wait for a decision")
    };
    let mut long = vec![text(words)];
    let mut short = vec![text(count.to_string())];
    if deadline.is_some() {
        long.push(Part::Clock);
        short.push(Part::Clock);
    }
    let others = daemon.map_or(0, |daemon| daemon.holds.saturating_sub(count));
    if others > 0 {
        long.push(text(format!("+{others} in other sessions")));
    }
    let mut field = Field::new(StatusField::Holds, long, short);
    field.deadline = deadline;
    field.count = Some(count);
    Some(field)
}

/// „Background service: 1 problem", kurz „service !"; nur mit einem
/// Problem oder ohne Hintergrunddienst.
fn service(daemon: Option<&v1::DaemonStatus>) -> Option<Field> {
    let long = match daemon {
        None => "Background service: not reachable".to_owned(),
        Some(daemon) => match daemon.problems.len() {
            0 if daemon.state == v1::ServiceState::Degraded as i32 => {
                "Background service: degraded".to_owned()
            }
            0 => return None,
            1 => "Background service: 1 problem".to_owned(),
            problems => format!("Background service: {problems} problems"),
        },
    };
    let mut field = Field::new(
        StatusField::Service,
        vec![text(long)],
        vec![text("service !")],
    );
    field.tone = Tone::Problem;
    Some(field)
}

/// „Blocked: registry.npmjs.org · deadline passed", kurz
/// „blocked: deadline".
fn last_block(snapshot: &Snapshot) -> Option<Field> {
    let block = snapshot.status.last_block.as_ref()?;
    let outcome = v1::WhyOutcome::try_from(block.outcome).unwrap_or_default();
    let host = if block.host.is_empty() {
        "a request".to_owned()
    } else {
        super::clean(&block.host)
    };
    let verb = if super::refused(outcome) {
        "Blocked"
    } else {
        "Failed"
    };
    let mut field = Field::new(
        StatusField::LastBlock,
        vec![
            text(format!("{verb}: {host}")),
            text(super::outcome(outcome)),
        ],
        vec![text(short_outcome(outcome))],
    );
    field.block = Some((host, super::outcome(outcome).to_owned()));
    if outcome == v1::WhyOutcome::DeadlinePassed {
        field.passed_at = Some(
            block
                .at
                .as_ref()
                .map_or(snapshot.received_at, |at| snapshot.local(at)),
        );
    }
    Some(field)
}

/// Der Ausgang in wenigen Wörtern, für die kurze Form: „blocked:" nur, wo
/// Humanitl die Anfrage nicht hinausließ, „failed:", wo sie unterwegs
/// scheiterte.
const fn short_outcome(outcome: v1::WhyOutcome) -> &'static str {
    use v1::WhyOutcome as Outcome;
    match outcome {
        Outcome::Unspecified => "failed: unknown",
        Outcome::Delivered => "delivered",
        Outcome::BlockedByPerson => "blocked: by a person",
        Outcome::BlockedByRule => "blocked: rule",
        Outcome::BlockedByNetworkMode => "blocked: network mode",
        Outcome::DeadlinePassed => "blocked: deadline",
        Outcome::SecretBlocked => "blocked: secret",
        Outcome::Limit => "blocked: limit",
        Outcome::PrivateAddress => "blocked: private address",
        Outcome::AuthorityMismatch => "blocked: host and TLS name differ",
        Outcome::DestinationAnsweredError => "failed: destination error",
        Outcome::ClientTlsRefused => "failed: agent refused TLS",
        Outcome::UpstreamTlsFailed => "failed: TLS with the destination",
        Outcome::ClientGaveUp => "failed: agent gave up",
        Outcome::DnsFailed => "failed: name not resolved",
        Outcome::ConnectFailed => "failed: connection refused",
        Outcome::UpstreamTimeout => "failed: no answer",
        Outcome::DecisionProxyClosed => "failed: decision proxy closed",
        Outcome::NoRoute => "failed: no route",
    }
}

/// „Namespaces (shared kernel) · bubblewrap · minimum met", kurz
/// „namespaces".
fn isolation(isolation: &v1::IsolationStatus) -> Field {
    let level = v1::IsolationLevel::try_from(isolation.level).unwrap_or_default();
    let floor = if isolation.floor_met {
        "minimum met"
    } else {
        "below the minimum"
    };
    let mut long = vec![text(super::isolation_level(level))];
    if !isolation.backend.is_empty() {
        long.push(text(super::clean(&isolation.backend)));
    }
    long.push(text(floor));
    let short = match level {
        v1::IsolationLevel::Policy => "kernel policy",
        v1::IsolationLevel::Namespaces => "namespaces",
        v1::IsolationLevel::Kernel => "own kernel",
        v1::IsolationLevel::Unspecified => "isolation unknown",
    };
    Field::new(StatusField::Isolation, long, vec![text(short)])
}

/// „Working copy", kurz „copy".
fn folder(folder: &v1::FolderStatus) -> Field {
    let short = match v1::FolderMode::try_from(folder.mode) {
        Ok(v1::FolderMode::WorkingCopy) => "copy",
        Ok(v1::FolderMode::Direct) => "direct",
        Ok(v1::FolderMode::ReadOnly) => "read only",
        _ => "folder mode unknown",
    };
    Field::new(
        StatusField::Folder,
        vec![text(super::folder(folder))],
        vec![text(short)],
    )
}

/// „Ask", „Block", „Decision proxy", dahinter „paused"; kurz „ask".
fn network(network: &v1::NetworkStatus) -> Field {
    // Die Pause hält das Fragen an; unter Block wird ohnehin nicht gefragt.
    let short = match (v1::NetworkMode::try_from(network.mode), network.paused) {
        (Ok(v1::NetworkMode::Ask), false) => "ask",
        (Ok(v1::NetworkMode::Ask), true) => "decisions paused",
        (Ok(v1::NetworkMode::Block), _) => "block",
        (Ok(v1::NetworkMode::DecisionProxy), false) => "decision proxy",
        (Ok(v1::NetworkMode::DecisionProxy), true) => "decision proxy paused",
        _ => "network mode unknown",
    };
    Field::new(
        StatusField::Network,
        vec![text(super::network(network))],
        vec![text(short)],
    )
}

/// „llama-lan · This project · LAN", kurz „llama-lan LAN"; nur mit einem
/// Modellserver. Das Wort für den Ort steht immer da.
fn model(model: &v1::ModelServerStatus) -> Option<Field> {
    if model.name.is_empty() {
        return None;
    }
    let reach = v1::Reach::try_from(model.reach).unwrap_or_default();
    let name = super::clean(&model.name);
    let mut field = Field::new(
        StatusField::Model,
        vec![text(super::model_server(Some(model)))],
        vec![text(format!("{name} {}", super::reach(reach)))],
    );
    if reach == v1::Reach::Cloud {
        field.tone = Tone::Cloud;
    }
    Some(field)
}

/// „claude 2.1.3 · installed in isolation", kurz „claude".
fn agent(agent: &v1::AgentStatus) -> Field {
    Field::new(
        StatusField::Agent,
        vec![text(super::agent(agent))],
        vec![text(super::clean(&agent.id))],
    )
}

/// „14 changes · 2 h", kurz „14 changes"; nur mit einer Arbeitskopie, die
/// Änderungen hat. Mehrere Schichten zählen zusammen; das Alter ist das der
/// ältesten.
fn changes(status: &v1::SessionStatus) -> Option<Field> {
    let counted: Vec<_> = status
        .changes
        .iter()
        .filter(|layer| !layer.not_counted && (layer.count > 0 || layer.truncated))
        .collect();
    if counted.is_empty() {
        return None;
    }
    let count: u64 = counted.iter().map(|layer| u64::from(layer.count)).sum();
    let more = if counted.iter().any(|layer| layer.truncated) {
        "+"
    } else {
        ""
    };
    let words = if count == 1 && more.is_empty() {
        "1 change".to_owned()
    } else {
        format!("{count}{more} changes")
    };
    let mut long = vec![text(words.clone())];
    let oldest = counted
        .iter()
        .filter_map(|layer| layer.since.as_ref())
        .min_by_key(|since| (since.seconds, since.nanos));
    if let Some((since, now)) = oldest.zip(status.server_time.as_ref()) {
        long.push(text(super::age(super::seconds_between(since, now))));
    }
    Some(Field::new(StatusField::Changes, long, vec![text(words)]))
}

/// Die Zeile für `columns` Zellen zum Zeitpunkt `now`, nach der eigenen Uhr.
///
/// Zuerst stehen alle Felder lang. Ist die Zeile zu breit, werden alle kurz,
/// dann gehen Felder in der Reihenfolge von [`DROP_ORDER`]. `holds` und
/// `service` gehen nie, ebenso wenig eine verstrichene Frist, jünger als
/// zehn Sekunden. Reicht das nicht, wird zuerst der Host der verstrichenen
/// Frist in der Mitte gekürzt („· deadline passed" bleibt), dann steht
/// `holds` ohne inneren Trenner, dann die Frist als „blocked: deadline",
/// zuletzt `holds` nur mit der Zahl. Erst danach wird das Ende gekürzt, und
/// das trifft nie `holds` oder `service`: Deren engste Formen belegen
/// höchstens 17 Zellen. Die Breite zählt Zellen des Terminals, nicht
/// Zeichen. Unter [`MIN_COLUMNS`] ist die Zeile leer.
#[must_use]
pub fn fit(fields: &[Field], columns: usize, now: SystemTime, style: Style) -> String {
    let Some(shown) = layout(fields, columns, now, style.utf8) else {
        return String::new();
    };
    join(&shown, columns, now, style)
}

/// Welche Felder in welcher Form stehen; `None` unter [`MIN_COLUMNS`].
fn layout(
    fields: &[Field],
    columns: usize,
    now: SystemTime,
    utf8: bool,
) -> Option<Vec<(&Field, Form)>> {
    if columns < MIN_COLUMNS {
        return None;
    }
    let style = Style {
        utf8,
        colour: false,
    };
    let fits = |shown: &[(&Field, Form)]| plain_width(shown, now, style) <= columns;
    let mut shown: Vec<(&Field, Form)> = fields.iter().map(|field| (field, Form::Long)).collect();
    if fits(&shown) {
        return Some(shown);
    }
    for (field, form) in &mut shown {
        *form = if field.pinned(now) {
            Form::Long
        } else {
            Form::Short
        };
    }
    if fits(&shown) {
        return Some(shown);
    }
    for name in DROP_ORDER {
        shown.retain(|(field, _)| field.name != name || field.pinned(now));
        if fits(&shown) {
            return Some(shown);
        }
    }
    // Übrig sind `holds`, `service` und vielleicht eine verstrichene Frist.
    // Erst wird `holds` enger, dann der Host der Frist in der Mitte gekürzt,
    // dann steht sie kurz, dann `holds` nur mit der Zahl, zuletzt die Frist
    // nur als „deadline passed".
    let pinned = shown.iter().any(|(field, _)| field.pinned(now));
    let mut last = shown.clone();
    for (holds, block) in [
        (Form::Compact, Form::Long),
        (Form::Short, Form::Host(0)),
        (Form::Compact, Form::Host(0)),
        (Form::Short, Form::Short),
        (Form::Compact, Form::Short),
        (Form::Bare, Form::Short),
        (Form::Bare, Form::Bare),
    ] {
        if !pinned && matches!(block, Form::Host(_)) {
            continue;
        }
        let mut trial = shown.clone();
        for (field, form) in &mut trial {
            match field.name {
                StatusField::Holds => *form = holds,
                StatusField::LastBlock => *form = block,
                _ => {}
            }
        }
        if block == Form::Host(0) {
            // `Host(0)` ist nur das Auslassungszeichen; der Rest gehört dem
            // Host.
            let ellipsis = if utf8 { 1 } else { 3 };
            let Some(room) = (columns + ellipsis).checked_sub(plain_width(&trial, now, style))
            else {
                continue;
            };
            if room < HOST_MIN {
                continue;
            }
            for (field, form) in &mut trial {
                if field.name == StatusField::LastBlock {
                    *form = Form::Host(room);
                }
            }
        }
        if fits(&trial) {
            return Some(trial);
        }
        last = trial;
    }
    Some(last)
}

/// Die Breite der Zeile in Zellen, ohne Farbe.
fn plain_width(shown: &[(&Field, Form)], now: SystemTime, style: Style) -> usize {
    let between = if style.utf8 { " · " } else { " | " };
    shown
        .iter()
        .map(|(field, form)| field.text(*form, now, style).width())
        .sum::<usize>()
        + between.width() * shown.len().saturating_sub(1)
}

/// Die Zeile, je Feld gefärbt. Passt sie nicht, wird das Ende gekürzt: Die
/// Felder davor behalten Text und Farbe, auch die Frist von `holds`.
fn join(shown: &[(&Field, Form)], columns: usize, now: SystemTime, style: Style) -> String {
    let between = if style.utf8 { " · " } else { " | " };
    let ellipsis = if style.utf8 { "…" } else { "..." };
    let mut line = String::new();
    let mut used = 0;
    for (index, (field, form)) in shown.iter().enumerate() {
        let sep = if index > 0 { between } else { "" };
        let mut text = field.text(*form, now, style);
        let room = columns.saturating_sub(used + sep.width());
        if text.width() > room {
            if room <= ellipsis.width() {
                break;
            }
            text = cut(&text, room, style.utf8);
        }
        line.push_str(sep);
        used += sep.width() + text.width();
        match field.paint(now).filter(|_| style.colour) {
            Some(colour) => line.push_str(&paint(&text, colour)),
            None => line.push_str(&text),
        }
        if used >= columns {
            break;
        }
    }
    line
}

/// Die Breite eines Texts in Zellen des Terminals.
#[must_use]
pub fn width(text: &str) -> usize {
    text.width()
}

/// Kürzt auf höchstens `cells` Zellen, mit Auslassungszeichen am Ende.
fn cut(text: &str, cells: usize, utf8: bool) -> String {
    if text.width() <= cells {
        return text.to_owned();
    }
    let ellipsis = if utf8 { "…" } else { "..." };
    let mut out = take(text.chars(), cells.saturating_sub(ellipsis.width()));
    out.push_str(ellipsis);
    out
}

/// Kürzt auf höchstens `cells` Zellen, mit Auslassungszeichen in der Mitte:
/// Anfang und Ende eines Hosts bleiben lesbar.
#[must_use]
pub fn middle(text: &str, cells: usize, utf8: bool) -> String {
    if text.width() <= cells {
        return text.to_owned();
    }
    let ellipsis = if utf8 { "…" } else { "..." };
    let keep = cells.saturating_sub(ellipsis.width());
    let head = take(text.chars(), keep.div_ceil(2));
    let tail: String = take(text.chars().rev(), keep - head.width())
        .chars()
        .rev()
        .collect();
    format!("{head}{ellipsis}{tail}")
}

/// So viele Zeichen von vorn, wie in `cells` Zellen passen.
fn take(chars: impl Iterator<Item = char>, cells: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for ch in chars {
        let cell = ch.width().unwrap_or(0);
        if used + cell > cells {
            break;
        }
        used += cell;
        out.push(ch);
    }
    out
}

/// Ein Text für eine Zeile: Tabulator als Leerzeichen und, ohne UTF-8, der
/// Mittelpunkt der langen Formen als `-` und jedes andere Zeichen außerhalb
/// von ASCII als `?`.
fn printable(text: &str, utf8: bool) -> String {
    text.chars()
        .map(|ch| match ch {
            '\t' => ' ',
            '·' if !utf8 => '-',
            ch if !utf8 && !ch.is_ascii() => '?',
            ch => ch,
        })
        .collect()
}

/// `m:ss`, aufgerundet auf die volle Sekunde: Eine Frist in 0,4 s zeigt
/// noch `0:01`, erst die verstrichene `0:00`.
fn clock(left: Duration) -> String {
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    let mut out = String::new();
    let _ = write!(out, "{}:{:02}", seconds / 60, seconds % 60);
    out
}

/// Nanosekunden seit der Epoche, mit Vorzeichen.
fn nanos(at: &prost_types::Timestamp) -> i128 {
    i128::from(at.seconds) * 1_000_000_000 + i128::from(at.nanos)
}

fn timestamp(at: &prost_types::Timestamp) -> SystemTime {
    shift(SystemTime::UNIX_EPOCH, nanos(at))
}

/// `base` um `offset` Nanosekunden verschoben; was die Uhr nicht fasst,
/// bleibt bei `base`.
fn shift(base: SystemTime, offset: i128) -> SystemTime {
    let magnitude = Duration::from_nanos(u64::try_from(offset.unsigned_abs()).unwrap_or(u64::MAX));
    let moved = if offset >= 0 {
        base.checked_add(magnitude)
    } else {
        base.checked_sub(magnitude)
    };
    moved.unwrap_or(base)
}

#[cfg(test)]
#[path = "line_tests.rs"]
mod tests;
