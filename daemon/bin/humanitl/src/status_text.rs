//! Die Wörter des Status einer Sitzung (ADR-0026 Punkt 2, GitHub #144).
//!
//! Jedes Feld von `SessionStatus` in seiner langen Form, wie
//! `humanitl sessions` sie zeigt; die Statuszeile mit langen und kurzen
//! Formen, ihrer Reihenfolge und wie sie in eine Breite passt, steht in
//! [`line`](mod@line) (GitHub #146). Die Wörter sind die des Glossars
//! (`docs/GLOSSARY.md`): Isolationsstufen, Ordnermodi, Netzmodi, Quellen
//! eines Agenten, Ebenen einer Einstellung. Entschieden wird hier nichts (ADR-0018): Was der Status
//! sagt, sagt der Hintergrunddienst; hier wird es nur in Worte gefasst.
//!
//! Jeder Text, der vom Hintergrunddienst kommt (Host, Name, Marke), geht
//! durch [`sanitize_note`], bevor er ein Terminal erreicht.

use std::fmt::Write as _;

use humanitl_core::block::sanitize_note;
use humanitl_ipc::v1;

mod line;

pub use line::{MIN_COLUMNS, Snapshot, Style, fields, fit, middle, width};

/// Die Felder der Statuszeile in ihrer festen Reihenfolge (ADR-0026 Punkt
/// 2), mit den Namen von `ui.status_fields`. Die Chipreihe der App (1.4a)
/// zeichnet dieselben Felder in derselben Reihenfolge und spiegelt diese
/// Tabelle; wer sie ändert, ändert die App mit. Eine Einstellung nimmt
/// Felder heraus, ordnet aber nie um.
pub const ORDER: [humanitl_config::StatusField; 9] = humanitl_config::StatusField::ALL;

/// Die lange Form jedes Felds einer Sitzung, in der Reihenfolge der
/// Statuszeile, und davor die Kopfzeile. `others` sind die wartenden
/// Anfragen aller anderen Sitzungen (`DaemonStatus.holds` minus diese).
#[must_use]
pub fn long_block(status: &v1::SessionStatus, others: u32) -> Vec<String> {
    let mut lines = vec![head(status)];
    // Der Ordner auf einer eigenen Zeile: Ein langer Pfad bricht sonst die
    // Kopfzeile über 80 Spalten.
    if !status.project_dir.is_empty() {
        lines.push(format!("  {}", clean(&status.project_dir)));
    }
    let fields = [
        Some(holds(status, others)),
        Some(last_block(status.last_block.as_ref())),
        status.isolation.as_ref().map(isolation),
        status.folder.as_ref().map(folder),
        status.network.as_ref().map(network),
        Some(model_server(status.model_server.as_ref())),
        status.agent.as_ref().map(agent),
        Some(changes(status)),
        Some(expiries(status.expiries.as_ref())),
    ];
    lines.extend(fields.into_iter().flatten().map(|line| format!("  {line}")));
    lines
}

/// „Session ID · running · open in 1 terminal".
fn head(status: &v1::SessionStatus) -> String {
    let state = match v1::SandboxState::try_from(status.state) {
        Ok(v1::SandboxState::Starting) => "starting",
        Ok(v1::SandboxState::Running) => "running",
        Ok(v1::SandboxState::Stopping) => "stopping",
        Ok(v1::SandboxState::Stopped) => "stopped",
        Ok(v1::SandboxState::Failed) => "failed",
        _ => "unknown",
    };
    let terminals = match status.terminal_clients {
        0 => "runs in the background".to_owned(),
        1 => "open in 1 terminal".to_owned(),
        clients => format!("open in {clients} terminals"),
    };
    format!(
        "Session {} · {state} · {terminals}",
        clean(&status.session_id)
    )
}

/// „2 wait for a decision · 0:42", dazu „+3 in other sessions".
#[must_use]
pub fn holds(status: &v1::SessionStatus, others: u32) -> String {
    let count = status.holds.as_ref().map_or(0, |holds| holds.count);
    let mut text = match count {
        0 => "No request waits for a decision".to_owned(),
        count => {
            let left = status
                .holds
                .as_ref()
                .and_then(|holds| holds.nearest_deadline.as_ref())
                .zip(status.server_time.as_ref())
                .map(|(deadline, now)| seconds_between(now, deadline));
            match left {
                Some(left) => format!("{count} wait for a decision · {}", clock(left)),
                None => format!("{count} wait for a decision"),
            }
        }
    };
    if others > 0 {
        let _ = write!(text, " · +{others} in other sessions");
    }
    text
}

/// „Background service 0.8.0 · running" oder „… · 1 problem".
#[must_use]
pub fn service(daemon: &v1::DaemonStatus) -> String {
    let state = match daemon.problems.len() {
        0 => "running".to_owned(),
        1 => "1 problem".to_owned(),
        problems => format!("{problems} problems"),
    };
    format!("Background service {} · {state}", clean(&daemon.version))
}

/// „Blocked: registry.npmjs.org · deadline passed", für einen Ausgang, den
/// nicht Humanitl entschied, „Failed: host · name not resolved".
#[must_use]
pub fn last_block(block: Option<&v1::LastBlock>) -> String {
    let Some(block) = block else {
        return "Nothing blocked in this session".to_owned();
    };
    let kind = v1::WhyOutcome::try_from(block.outcome).unwrap_or_default();
    let host = if block.host.is_empty() {
        "a request".to_owned()
    } else {
        clean(&block.host)
    };
    let verb = if refused(kind) { "Blocked" } else { "Failed" };
    format!("{verb}: {host} · {}", outcome(kind))
}

/// Ob Humanitl die Anfrage nicht hinausließ („Blocked"), statt dass sie
/// unterwegs scheiterte („Failed"): eine Person, eine Regel, der Netzmodus
/// Block, die Entscheidungsfrist, ein Geheimnis, eine Grenze, eine private
/// Adresse oder ein Host, der nicht zum Namen des TLS passt.
#[must_use]
pub const fn refused(outcome: v1::WhyOutcome) -> bool {
    use v1::WhyOutcome as Outcome;
    matches!(
        outcome,
        Outcome::BlockedByPerson
            | Outcome::BlockedByRule
            | Outcome::BlockedByNetworkMode
            | Outcome::DeadlinePassed
            | Outcome::SecretBlocked
            | Outcome::Limit
            | Outcome::PrivateAddress
            | Outcome::AuthorityMismatch
    )
}

/// Der Ausgang einer Anfrage in wenigen Wörtern.
#[must_use]
pub const fn outcome(outcome: v1::WhyOutcome) -> &'static str {
    use v1::WhyOutcome as Outcome;
    match outcome {
        Outcome::Unspecified => "unknown",
        Outcome::Delivered => "delivered",
        Outcome::DestinationAnsweredError => "the destination answered with an error",
        Outcome::BlockedByPerson => "blocked by a person",
        Outcome::BlockedByRule => "blocked by a rule",
        Outcome::BlockedByNetworkMode => "network mode Block",
        Outcome::DeadlinePassed => "deadline passed",
        Outcome::SecretBlocked => "a checksum-confirmed secret",
        Outcome::Limit => "a limit was reached",
        Outcome::AuthorityMismatch => "host and TLS name differ",
        Outcome::ClientTlsRefused => "the agent refused the TLS handshake",
        Outcome::ClientGaveUp => "the agent's client gave up",
        Outcome::PrivateAddress => "the name resolved to a private address",
        Outcome::DnsFailed => "name not resolved",
        Outcome::ConnectFailed => "connection refused",
        Outcome::UpstreamTimeout => "no answer in time",
        Outcome::UpstreamTlsFailed => "TLS with the destination failed",
        Outcome::DecisionProxyClosed => "the decision proxy closed without an answer",
        Outcome::NoRoute => "no route to the destination",
    }
}

/// Der Name einer Isolationsstufe.
#[must_use]
pub const fn isolation_level(level: v1::IsolationLevel) -> &'static str {
    match level {
        v1::IsolationLevel::Policy => "Kernel policy",
        v1::IsolationLevel::Namespaces => "Namespaces (shared kernel)",
        v1::IsolationLevel::Kernel => "Own kernel",
        v1::IsolationLevel::Unspecified => "Isolation level unknown",
    }
}

/// „Namespaces (shared kernel) · BACKEND · minimum met".
#[must_use]
pub fn isolation(isolation: &v1::IsolationStatus) -> String {
    let level = v1::IsolationLevel::try_from(isolation.level)
        .map_or("Isolation level unknown", isolation_level);
    let floor = if isolation.floor_met {
        "minimum met"
    } else {
        "below the minimum"
    };
    format!("{level} · {} · {floor}", clean(&isolation.backend))
}

/// „Working copy", „Direct", „Read only".
#[must_use]
pub fn folder(folder: &v1::FolderStatus) -> String {
    match v1::FolderMode::try_from(folder.mode) {
        Ok(v1::FolderMode::WorkingCopy) => "Working copy",
        Ok(v1::FolderMode::Direct) => "Direct",
        Ok(v1::FolderMode::ReadOnly) => "Read only",
        _ => "Folder mode unknown",
    }
    .to_owned()
}

/// „Ask", „Ask · nobody is asked", „Block", „Decision proxy", dahinter
/// „paused".
#[must_use]
pub fn network(network: &v1::NetworkStatus) -> String {
    let mut text = match v1::NetworkMode::try_from(network.mode) {
        Ok(v1::NetworkMode::Ask) if network.ask_where.is_empty() => {
            "Ask · nobody is asked".to_owned()
        }
        Ok(v1::NetworkMode::Ask) => "Ask".to_owned(),
        Ok(v1::NetworkMode::Block) => "Block".to_owned(),
        Ok(v1::NetworkMode::DecisionProxy) => "Decision proxy".to_owned(),
        _ => "Network mode unknown".to_owned(),
    };
    // Unter Block wird nicht gefragt; eine Pause des Fragens ändert dort nichts.
    if network.paused && network.mode != v1::NetworkMode::Block as i32 {
        text.push_str(" · paused");
    }
    text
}

/// Der Name einer Ebene; leer, wenn sie nicht bekannt ist.
#[must_use]
pub const fn setting_level(level: v1::SettingLevel) -> &'static str {
    match level {
        v1::SettingLevel::Default => "Default",
        v1::SettingLevel::Mine => "Mine (all projects)",
        v1::SettingLevel::ThisProject => "This project",
        v1::SettingLevel::ThisSession => "Only this session",
        v1::SettingLevel::Company => "Company (locked)",
        v1::SettingLevel::Unspecified => "",
    }
}

/// Ebene und Marke, wie sie neben einem Wert stehen: „This project, from
/// the repository".
fn level_and_mark(level: i32, mark: &str) -> String {
    let level = v1::SettingLevel::try_from(level).map_or("", setting_level);
    match (level.is_empty(), mark.is_empty()) {
        (false, false) => format!("{level}, {}", clean(mark)),
        (false, true) => level.to_owned(),
        (true, false) => clean(mark),
        (true, true) => String::new(),
    }
}

/// Wo ein Modellserver liegt: immer ein Wort, nie geraten.
#[must_use]
pub const fn reach(reach: v1::Reach) -> &'static str {
    match reach {
        v1::Reach::Local => "local",
        v1::Reach::Lan => "LAN",
        v1::Reach::Cloud => "CLOUD",
        v1::Reach::Unknown | v1::Reach::Unspecified => "not checked yet",
    }
}

/// „llama-lan · This project · LAN".
#[must_use]
pub fn model_server(model: Option<&v1::ModelServerStatus>) -> String {
    let Some(model) = model else {
        return "No model server".to_owned();
    };
    let mut parts = vec![clean(&model.name)];
    let level = level_and_mark(model.level, &model.mark);
    if !level.is_empty() {
        parts.push(level);
    }
    parts.push(
        v1::Reach::try_from(model.reach)
            .map_or("not checked yet", reach)
            .to_owned(),
    );
    if let Some(problem) = model.problem.as_ref() {
        parts.push(format!("problem {}", clean(&problem.code)));
    }
    parts.join(" · ")
}

/// „claude 2.1.3 · installed in isolation".
#[must_use]
pub fn agent(agent: &v1::AgentStatus) -> String {
    let name = if agent.version.is_empty() {
        clean(&agent.id)
    } else {
        format!("{} {}", clean(&agent.id), clean(&agent.version))
    };
    let source = match v1::AgentSource::try_from(agent.source) {
        Ok(v1::AgentSource::Depot) => "installed in isolation",
        Ok(v1::AgentSource::Host) => "on this computer",
        _ => "source unknown",
    };
    format!("{name} · {source}")
}

/// „14 changes · 2 h", je Schicht, durch Semikolon getrennt.
#[must_use]
pub fn changes(status: &v1::SessionStatus) -> String {
    if status.changes.is_empty() {
        return "No changes waiting".to_owned();
    }
    status
        .changes
        .iter()
        .map(|layer| {
            let count = if layer.not_counted {
                "Changes not counted on this system".to_owned()
            } else if layer.truncated {
                format!("{}+ changes", layer.count)
            } else if layer.count == 1 {
                "1 change".to_owned()
            } else {
                format!("{} changes", layer.count)
            };
            let mut text = count;
            if let Some((since, now)) = layer.since.as_ref().zip(status.server_time.as_ref()) {
                let _ = write!(text, " · {}", age(seconds_between(since, now)));
            }
            if layer.reviewable {
                text.push_str(" · ready to review");
            }
            if !layer.from_session_id.is_empty() && layer.from_session_id != status.session_id {
                let _ = write!(text, " · left by session {}", clean(&layer.from_session_id));
            }
            text
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// „1 decision deadline passed in this session".
#[must_use]
pub fn expiries(expiries: Option<&v1::Expiries>) -> String {
    match expiries.map_or(0, |expiries| expiries.count) {
        0 => "No decision deadline passed".to_owned(),
        1 => "1 decision deadline passed in this session".to_owned(),
        count => format!("{count} decision deadlines passed in this session"),
    }
}

/// Sekunden von `from` bis `to`; negativ wird 0.
fn seconds_between(from: &prost_types::Timestamp, to: &prost_types::Timestamp) -> u64 {
    u64::try_from(to.seconds.saturating_sub(from.seconds)).unwrap_or(0)
}

/// `m:ss`.
fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// „12 s", „5 min", „2 h".
fn age(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{} h", seconds / 3600),
    }
}

fn clean(text: &str) -> String {
    sanitize_note(text)
}

#[cfg(test)]
mod tests {
    use humanitl_ipc::v1;

    use super::{holds, isolation, last_block, long_block, model_server, network, service};

    #[allow(clippy::unnecessary_wraps)] // the fields are options
    fn at(seconds: i64) -> Option<prost_types::Timestamp> {
        Some(prost_types::Timestamp { seconds, nanos: 0 })
    }

    #[test]
    fn holds_name_the_count_the_nearest_deadline_and_the_other_sessions() {
        let status = v1::SessionStatus {
            server_time: at(1000),
            holds: Some(v1::Holds {
                count: 2,
                nearest_deadline: at(1042),
                ..v1::Holds::default()
            }),
            ..v1::SessionStatus::default()
        };
        assert_eq!(holds(&status, 0), "2 wait for a decision · 0:42");
        assert_eq!(
            holds(&status, 3),
            "2 wait for a decision · 0:42 · +3 in other sessions"
        );
    }

    #[test]
    fn the_long_forms_speak_the_glossary() {
        assert_eq!(
            last_block(Some(&v1::LastBlock {
                host: "registry.npmjs.org".to_owned(),
                outcome: v1::WhyOutcome::DeadlinePassed as i32,
                ..v1::LastBlock::default()
            })),
            "Blocked: registry.npmjs.org · deadline passed"
        );
        assert_eq!(
            isolation(&v1::IsolationStatus {
                level: v1::IsolationLevel::Namespaces as i32,
                backend: "platform".to_owned(),
                floor_met: true,
                ..v1::IsolationStatus::default()
            }),
            "Namespaces (shared kernel) · platform · minimum met"
        );
        assert_eq!(
            model_server(Some(&v1::ModelServerStatus {
                name: "llama-lan".to_owned(),
                level: v1::SettingLevel::ThisProject as i32,
                reach: v1::Reach::Lan as i32,
                ..v1::ModelServerStatus::default()
            })),
            "llama-lan · This project · LAN"
        );
        // Ein Name vor der ersten Verbindung ist nie „local".
        assert_eq!(
            model_server(Some(&v1::ModelServerStatus {
                name: "llama.lan".to_owned(),
                reach: v1::Reach::Unknown as i32,
                ..v1::ModelServerStatus::default()
            })),
            "llama.lan · not checked yet"
        );
        assert_eq!(
            network(&v1::NetworkStatus {
                mode: v1::NetworkMode::Ask as i32,
                ask_where: String::new(),
                paused: true,
                ..v1::NetworkStatus::default()
            }),
            "Ask · nobody is asked · paused"
        );
        assert_eq!(
            service(&v1::DaemonStatus {
                version: "0.8.0".to_owned(),
                ..v1::DaemonStatus::default()
            }),
            "Background service 0.8.0 · running"
        );
    }

    #[test]
    fn a_hostile_host_reaches_the_terminal_without_control_characters() {
        let status = v1::SessionStatus {
            session_id: "s\u{1b}[2J".to_owned(),
            last_block: Some(v1::LastBlock {
                host: "evil\u{1b}]0;owned\u{7}.example".to_owned(),
                ..v1::LastBlock::default()
            }),
            ..v1::SessionStatus::default()
        };
        for line in long_block(&status, 0) {
            assert!(!line.chars().any(char::is_control), "{line:?}");
        }
    }
}
