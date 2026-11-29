//! Der Bau eines Schnappschusses (ADR-0026 Punkt 1, GitHub #144).
//!
//! Rein: Alles, was ein Schnappschuss braucht, kommt als Wert herein
//! ([`SessionFacts`], [`Holding`], die Flows der Sitzung, die Zählung der
//! Schichten), und heraus kommt ein vollständiger [`v1::SessionStatus`]. Woher
//! die Werte stammen, sagt [`super::StatusSource`]; hier wird nur gelesen,
//! sortiert und gezählt. So bauen der Daemon und der Fake ihren Status mit
//! demselben Code, und ein Test baut ihn ohne Sandbox.
//!
//! Isolation, Ordner, Netz und Modellserver kommen aus demselben
//! `SandboxEvent.Status`, das `Sandbox{status}` für dieselbe Sitzung
//! beantwortet; beide können sich deshalb nicht widersprechen.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use humanitl_config::{AgentSource, AskMode, MinIsolation, Origin, SettingLevel, visible_level};
use humanitl_core::block::sanitize_note;
use humanitl_core::net::{Reach, reach_of_endpoint};
use humanitl_core::why::WhyOutcome;

pub use super::outcomes::{Ended, Failure, Outcomes, SinceDetach};

use crate::convert::{diagnostic_to_proto, timestamp};
use crate::v1;

/// Was die Sandbox über eine laufende Sitzung weiß.
#[derive(Debug, Clone)]
pub struct SessionFacts {
    /// Dieselbe Momentaufnahme, die `Sandbox{status}` für diese Sitzung
    /// beantwortet.
    pub sandbox: v1::sandbox_event::Status,
    /// Das Projekt des Registers; leer, wenn keines bekannt ist.
    pub project_id: String,
    /// Der Projektordner der Sitzung.
    pub project_dir: String,
    /// Die Herkunft jedes Werts der Konfiguration der Sitzung.
    pub origins: BTreeMap<String, Origin>,
    /// Für Werte aus Umgebung oder Kommandozeile die Herkunft darunter.
    pub beneath: BTreeMap<String, Origin>,
    /// Die wirksame Untergrenze der Isolation.
    pub min_isolation: MinIsolation,
    /// Vom Start gesetzt: Das Backend erfüllt die Untergrenze.
    pub floor_met: bool,
    /// Der Agent der Sitzung.
    pub agent: AgentFacts,
    /// Wie der Projektordner in der Sitzung liegt.
    pub folder: FolderFacts,
    /// `hold.ask_mode` der Sitzung.
    pub ask_mode: AskMode,
    /// `hold.timeout_secs` der Sitzung.
    pub timeout_secs: u64,
    /// Wann das letzte Terminal ging; `None`, solange keines ging.
    pub detached_at: Option<SystemTime>,
    /// Die Schichten mit Änderungen: die der laufenden Sitzung und eine, die
    /// auf den Menschen wartet.
    pub layers: Vec<LayerFacts>,
    /// Der Host von `llm.endpoint`, wenn einer gilt.
    pub llm_host: Option<String>,
}

/// Der Agent einer Sitzung.
#[derive(Debug, Clone)]
pub struct AgentFacts {
    /// Die Kennung des Adapters.
    pub id: String,
    /// Woher sein Programm kommt.
    pub source: AgentSource,
    /// Der Schlüssel, der die Quelle gewählt hat (`agents.<id>.source` oder
    /// `agents.source`); leer für die Vorgabe.
    pub source_key: String,
    /// Die Firmenvorgabe, die die Quelle sperrt.
    pub locked_by: Option<String>,
    /// Die Version aus dem Manifest des Depots; `None`, wenn unbekannt.
    pub version: Option<String>,
}

/// Wie der Projektordner in einer Sitzung liegt.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderFacts {
    /// In einer Arbeitskopie (Wegwerf-Sandbox).
    pub working_copy: bool,
    /// Nur lesbar eingehängt.
    pub read_only: bool,
    /// Warum der Ordner nicht im verlangten Modus liegt (`SANDBOX_033`);
    /// für eine laufende Sitzung der Hinweis ihres Starts.
    pub notice: Option<v1::Diagnostic>,
}

/// Eine Schicht mit Änderungen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerFacts {
    /// Ein Schlüssel, unter dem die Zählung gemerkt wird: die Kennung des
    /// Laufs.
    pub key: String,
    /// Das Verzeichnis, dessen Einträge gezählt werden; `None`, wo es keines
    /// zu zählen gibt (der Klon unter macOS).
    pub dir: Option<std::path::PathBuf>,
    /// Ob die Änderungen jetzt durchgesehen werden können.
    pub reviewable: bool,
    /// Die Sitzung, deren Schicht hier wartet, wenn es nicht diese ist.
    pub from_session_id: String,
}

/// Die Zählung einer Schicht.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LayerCount {
    /// Einträge, höchstens [`super::changes::MAX_ENTRIES`].
    pub count: u32,
    /// Die Zählung hielt an der Grenze an.
    pub truncated: bool,
    /// Wann der Daemon zum ersten Mal eine Änderung zählte.
    pub since: Option<SystemTime>,
}

/// Eine Anfrage, die auf eine Entscheidung wartet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    /// Der Flow.
    pub flow_id: String,
    /// Seine Sitzung.
    pub session_id: String,
    /// Seine Frist.
    pub deadline: SystemTime,
}

/// Die Warteschlange, wie sie jetzt steht.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Holding {
    /// Jede gehaltene Anfrage aller Sitzungen.
    pub holds: Vec<Hold>,
    /// Die Belegung des Byte-Budgets.
    pub queue_bytes: u64,
}

/// Alles, woraus ein Schnappschuss entsteht.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    /// Die Sitzung.
    pub facts: &'a SessionFacts,
    /// Die Warteschlange.
    pub holding: &'a Holding,
    /// Was die Anfragen dieser Sitzung ergaben, unabhängig davon, wie
    /// lange die Registry sie behält.
    pub outcomes: &'a Outcomes,
    /// Ob das Abfangen pausiert ist.
    pub paused: bool,
    /// Die Zählungen von `facts.layers`, in derselben Reihenfolge.
    pub layers: &'a [LayerCount],
    /// Die Uhr des Daemons.
    pub now: SystemTime,
}

/// Baut den Schnappschuss einer Sitzung; `revision` bleibt 0, die vergibt
/// der Dienst.
#[must_use]
pub fn build(inputs: &Inputs<'_>) -> v1::SessionStatus {
    let facts = inputs.facts;
    let sandbox = &facts.sandbox;
    let session_id = sandbox.session_id.clone();
    let holds = holds_of(inputs.holding, &session_id);
    v1::SessionStatus {
        session_id,
        sandbox_id: sandbox.sandbox_id.clone(),
        project_id: facts.project_id.clone(),
        project_dir: sanitize_note(&facts.project_dir),
        state: sandbox.state,
        started_at: sandbox.started_at,
        terminal_clients: sandbox.terminal_clients,
        revision: 0,
        server_time: Some(timestamp(inputs.now)),
        expiries: Some(expiries(facts, inputs.outcomes, holds.count)),
        holds: Some(holds),
        agent: Some(agent(facts)),
        model_server: model_server(facts, inputs.outcomes),
        isolation: Some(isolation(facts)),
        folder: Some(folder(facts)),
        network: Some(network(facts, inputs.paused)),
        changes: changes(facts, inputs.layers),
        last_block: last_block(inputs.outcomes),
    }
}

/// Die Sitzung ohne das, was sich mit jedem Bau ändert (`revision`,
/// `server_time`): der Vergleich, ob sich ein Feld geändert hat. Ein
/// Countdown ist keine Änderung; die Frist steht fest.
#[must_use]
pub fn content_of(status: &v1::SessionStatus) -> v1::SessionStatus {
    v1::SessionStatus {
        revision: 0,
        server_time: None,
        ..status.clone()
    }
}

/// Die sichtbare Ebene in der Wire-Form.
#[must_use]
pub const fn level_to_proto(level: SettingLevel) -> v1::SettingLevel {
    match level {
        SettingLevel::Unknown => v1::SettingLevel::Unspecified,
        SettingLevel::Default => v1::SettingLevel::Default,
        SettingLevel::Mine => v1::SettingLevel::Mine,
        SettingLevel::ThisProject => v1::SettingLevel::ThisProject,
        SettingLevel::ThisSession => v1::SettingLevel::ThisSession,
        SettingLevel::Company => v1::SettingLevel::Company,
    }
}

/// Die Ebene und Marke eines Schlüssels der Sitzung; ein Schlüssel ohne
/// Herkunft steht auf der Vorgabe.
fn level_of(facts: &SessionFacts, key: &str) -> (i32, String) {
    let origin = facts.origins.get(key).unwrap_or(&Origin::Default);
    let (level, mark) = visible_level(origin, key, facts.beneath.get(key));
    (level_to_proto(level) as i32, mark.unwrap_or_default())
}

fn holds_of(holding: &Holding, session_id: &str) -> v1::Holds {
    let mine: Vec<&Hold> = holding
        .holds
        .iter()
        .filter(|hold| hold.session_id == session_id)
        .collect();
    let nearest = mine
        .iter()
        .min_by(|a, b| a.deadline.cmp(&b.deadline).then(a.flow_id.cmp(&b.flow_id)));
    v1::Holds {
        count: u32::try_from(mine.len()).unwrap_or(u32::MAX),
        nearest_deadline: nearest.map(|hold| timestamp(hold.deadline)),
        nearest_flow_id: nearest.map(|hold| hold.flow_id.clone()).unwrap_or_default(),
        queue_bytes: holding.queue_bytes,
    }
}

fn agent(facts: &SessionFacts) -> v1::AgentStatus {
    let agent = &facts.agent;
    let (source_level, source_mark) = match &agent.locked_by {
        Some(by) => (v1::SettingLevel::Company as i32, by.clone()),
        None if agent.source_key.is_empty() => (v1::SettingLevel::Default as i32, String::new()),
        None => level_of(facts, &agent.source_key),
    };
    v1::AgentStatus {
        id: agent.id.clone(),
        version: agent.version.clone().unwrap_or_default(),
        source: match agent.source {
            AgentSource::Host => v1::AgentSource::Host,
            AgentSource::Depot => v1::AgentSource::Depot,
        } as i32,
        source_level,
        source_mark,
    }
}

/// Der Modellserver: der gespeicherte der Sitzung, sonst der Endpunkt, der
/// an seiner Stelle steht; ohne beides keiner.
fn model_server(facts: &SessionFacts, outcomes: &Outcomes) -> Option<v1::ModelServerStatus> {
    let sandbox = &facts.sandbox;
    let (name, key) = match sandbox.llm_server.as_ref() {
        Some(choice) if !choice.name.is_empty() => {
            let key = if facts
                .origins
                .get(humanitl_config::servers::SERVER)
                .is_some_and(|origin| *origin != Origin::Default)
            {
                humanitl_config::servers::SERVER
            } else {
                humanitl_config::servers::ACTIVE
            };
            (choice.name.clone(), key)
        }
        _ if !sandbox.llm_endpoint.is_empty() => (
            facts
                .llm_host
                .clone()
                .unwrap_or_else(|| sandbox.llm_endpoint.clone()),
            "llm.endpoint",
        ),
        _ => return None,
    };
    let (level, mark) = level_of(facts, key);
    // Ein bekannter Anbieter der Cloud-Inferenz ist die Cloud; sonst die
    // Adresse, mit der die Durchreiche zuletzt zu diesem Host verband, oder
    // sein Literal. Ein Name vor seiner ersten Verbindung bleibt unbekannt.
    let reach = if sandbox.cloud_inference.is_some() {
        Reach::Cloud
    } else {
        facts.llm_host.as_deref().map_or(Reach::Unknown, |host| {
            let connected = outcomes
                .llm_peer
                .as_ref()
                .filter(|(peer_host, _)| peer_host.eq_ignore_ascii_case(host))
                .map(|(_, ip)| *ip);
            reach_of_endpoint(host, connected)
        })
    };
    Some(v1::ModelServerStatus {
        name,
        level,
        mark,
        reach: reach_to_proto(reach) as i32,
        cloud_inference: sandbox.cloud_inference.clone(),
        problem: sandbox.llm.clone(),
    })
}

/// Die Lage in der Wire-Form.
#[must_use]
pub const fn reach_to_proto(reach: Reach) -> v1::Reach {
    match reach {
        Reach::Local => v1::Reach::Local,
        Reach::Lan => v1::Reach::Lan,
        Reach::Cloud => v1::Reach::Cloud,
        Reach::Unknown => v1::Reach::Unknown,
    }
}

fn isolation(facts: &SessionFacts) -> v1::IsolationStatus {
    let (min_level_source, min_level_source_mark) = level_of(facts, "sandbox.min_isolation");
    v1::IsolationStatus {
        level: facts.sandbox.isolation_level,
        backend: facts.sandbox.backend.clone(),
        min_level: match facts.min_isolation {
            MinIsolation::Policy => v1::IsolationLevel::Policy,
            MinIsolation::Namespaces => v1::IsolationLevel::Namespaces,
            MinIsolation::Kernel => v1::IsolationLevel::Kernel,
        } as i32,
        min_level_source,
        min_level_source_mark,
        floor_met: facts.floor_met,
    }
}

/// Der Ordner: nur lesbar vor Arbeitskopie vor direkt. Die Ebene ist die des
/// Schlüssels, der den Modus bestimmt hat.
fn folder(facts: &SessionFacts) -> v1::FolderStatus {
    let (mode, key) = if facts.folder.read_only {
        (v1::FolderMode::ReadOnly, "sandbox.work_mode")
    } else if facts.folder.working_copy {
        (v1::FolderMode::WorkingCopy, "sandbox.mode")
    } else {
        (v1::FolderMode::Direct, "sandbox.mode")
    };
    let (level, mark) = level_of(facts, key);
    v1::FolderStatus {
        mode: mode as i32,
        level,
        mark,
        notice: facts.folder.notice.clone(),
    }
}

/// Das Netz. `hold.ask_mode = "none"` hat bis zum Netzmodus Block keinen
/// eigenen Modus (ADR-0025 Punkt 3): Es ist „Ask" ohne `ask_where`, „Ask ·
/// nobody is asked", und nie Block, denn ein sofortiges `403` gibt es dafür
/// noch nicht.
fn network(facts: &SessionFacts, paused: bool) -> v1::NetworkStatus {
    let (mode, ask_where) = match facts.ask_mode {
        AskMode::Ui => (v1::NetworkMode::Ask, "ui"),
        AskMode::Terminal => (v1::NetworkMode::Ask, "terminal"),
        AskMode::None => (v1::NetworkMode::Ask, ""),
        AskMode::Upstream => (v1::NetworkMode::DecisionProxy, ""),
    };
    let (level, mark) = level_of(facts, "hold.ask_mode");
    v1::NetworkStatus {
        mode: mode as i32,
        level,
        mark,
        ask_where: ask_where.to_owned(),
        paused,
        decision_deadline: Some(prost_types::Duration {
            seconds: i64::try_from(facts.timeout_secs).unwrap_or(i64::MAX),
            nanos: 0,
        }),
    }
}

fn changes(facts: &SessionFacts, counts: &[LayerCount]) -> Vec<v1::PendingChanges> {
    facts
        .layers
        .iter()
        .zip(counts)
        .filter(|(layer, count)| count.count > 0 || layer.reviewable || layer.dir.is_none())
        .map(|(layer, count)| v1::PendingChanges {
            count: count.count,
            since: count.since.map(timestamp),
            truncated: count.truncated,
            reviewable: layer.reviewable,
            from_session_id: layer.from_session_id.clone(),
            not_counted: layer.dir.is_none(),
        })
        .collect()
}

/// Ein Zeitpunkt der Leitung als Uhrzeit; vor 1970 ist 1970.
#[must_use]
pub fn system_time(at: &prost_types::Timestamp) -> SystemTime {
    let seconds = u64::try_from(at.seconds).unwrap_or(0);
    let nanos = u32::try_from(at.nanos).unwrap_or(0);
    SystemTime::UNIX_EPOCH
        .checked_add(Duration::new(seconds, nanos))
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Der Ausgang in der Wire-Form.
#[must_use]
pub const fn outcome_to_proto(outcome: WhyOutcome) -> v1::WhyOutcome {
    match outcome {
        WhyOutcome::Delivered => v1::WhyOutcome::Delivered,
        WhyOutcome::DestinationAnsweredError => v1::WhyOutcome::DestinationAnsweredError,
        WhyOutcome::BlockedByPerson => v1::WhyOutcome::BlockedByPerson,
        WhyOutcome::BlockedByRule => v1::WhyOutcome::BlockedByRule,
        WhyOutcome::BlockedByNetworkMode => v1::WhyOutcome::BlockedByNetworkMode,
        WhyOutcome::DeadlinePassed => v1::WhyOutcome::DeadlinePassed,
        WhyOutcome::SecretBlocked => v1::WhyOutcome::SecretBlocked,
        WhyOutcome::Limit => v1::WhyOutcome::Limit,
        WhyOutcome::AuthorityMismatch => v1::WhyOutcome::AuthorityMismatch,
        WhyOutcome::ClientTlsRefused => v1::WhyOutcome::ClientTlsRefused,
        WhyOutcome::ClientGaveUp => v1::WhyOutcome::ClientGaveUp,
        WhyOutcome::PrivateAddress => v1::WhyOutcome::PrivateAddress,
        WhyOutcome::DnsFailed => v1::WhyOutcome::DnsFailed,
        WhyOutcome::ConnectFailed => v1::WhyOutcome::ConnectFailed,
        WhyOutcome::UpstreamTimeout => v1::WhyOutcome::UpstreamTimeout,
        WhyOutcome::UpstreamTlsFailed => v1::WhyOutcome::UpstreamTlsFailed,
        WhyOutcome::DecisionProxyClosed => v1::WhyOutcome::DecisionProxyClosed,
        WhyOutcome::NoRoute => v1::WhyOutcome::NoRoute,
    }
}

/// Die neueste Anfrage der Sitzung, die Humanitl nicht zugestellt hat.
fn last_block(outcomes: &Outcomes) -> Option<v1::LastBlock> {
    let failure = outcomes.last_failure.as_ref()?;
    Some(v1::LastBlock {
        flow_id: failure.flow_id.clone(),
        host: sanitize_note(&failure.host),
        at: Some(timestamp(failure.at)),
        outcome: outcome_to_proto(failure.outcome) as i32,
        // Der eigene Befund des Flows, wo es einen gibt; die übrigen Codes
        // registriert 1.5b.
        code: failure.code.clone(),
    })
}

fn expiries(facts: &SessionFacts, outcomes: &Outcomes, waiting: u32) -> v1::Expiries {
    // Seit das letzte Terminal ging; eine Sitzung, an der nie eines hing,
    // läuft seit ihrem Start im Hintergrund.
    let since_detach = detached_since(facts).map(|at| {
        // Die Zähler des Abschnitts seit `at`; ohne sie (eine Quelle, die
        // ihn noch nicht kannte) null.
        let (expired, blocked) = outcomes
            .since_detach
            .filter(|since| since.at == at)
            .map_or((0, 0), |since| (since.expired, since.blocked));
        v1::expiries::SinceDetach {
            at: Some(timestamp(at)),
            expired,
            blocked,
            waiting_now: waiting,
        }
    });
    v1::Expiries {
        count: outcomes.expired,
        last_at: outcomes.last_expired_at.map(timestamp),
        since_detach,
    }
}

/// Seit wann die Sitzung ohne Terminal läuft: seit das letzte ging, oder,
/// wenn nie eines hing, seit ihrem Start; `None`, solange eines hängt.
#[must_use]
pub fn detached_since(facts: &SessionFacts) -> Option<SystemTime> {
    (facts.sandbox.terminal_clients == 0)
        .then(|| {
            facts
                .detached_at
                .or_else(|| facts.sandbox.started_at.as_ref().map(system_time))
        })
        .flatten()
}

fn count<T>(items: impl Iterator<Item = T>) -> u32 {
    u32::try_from(items.count()).unwrap_or(u32::MAX)
}

/// Der Stand des Hintergrunddiensts aus den Schnappschüssen aller Sitzungen.
#[must_use]
pub fn daemon_status(
    version: &str,
    mut problems: Vec<humanitl_core::Diagnostic>,
    sessions: &[v1::SessionStatus],
) -> v1::DaemonStatus {
    // Das Schwerste zuerst; bei gleichem Gewicht nach Code, damit die Folge
    // fest steht und keine Änderung meldet, wo keine ist.
    problems.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.code.as_str().cmp(b.code.as_str()))
    });
    let state = if problems.is_empty() {
        v1::ServiceState::Running
    } else {
        v1::ServiceState::Degraded
    };
    let sum = |of: fn(&v1::SessionStatus) -> u32| {
        sessions.iter().map(of).fold(0_u32, u32::saturating_add)
    };
    v1::DaemonStatus {
        version: version.to_owned(),
        state: state as i32,
        problems: problems.iter().map(diagnostic_to_proto).collect(),
        sessions: count(sessions.iter()),
        holds: sum(|status| status.holds.as_ref().map_or(0, |holds| holds.count)),
        expired_since_detach: sum(|status| {
            status
                .expiries
                .as_ref()
                .and_then(|expiries| expiries.since_detach.as_ref())
                .map_or(0, |since| since.expired)
        }),
        pending_changes: sum(|status| {
            status
                .changes
                .iter()
                .fold(0_u32, |total, layer| total.saturating_add(layer.count))
        }),
    }
}
