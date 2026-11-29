//! `humanitl sessions` mit dem Stand jeder Sitzung und
//! `humanitl sessions watch` (GitHub #144, ADR-0026 Punkt 6).
//!
//! Ein Aufruf von `Sessions` und sonst nichts (ADR-0018): Was eine Sitzung
//! tut, sagt der Hintergrunddienst; hier wird es in die Wörter von
//! [`crate::status_text`] oder in JSON gefasst. Ein Hintergrunddienst vor
//! 1.64 kennt den Aufruf nicht; `humanitl sessions` zeigt dann, was es vorher
//! zeigte.

use humanitl_ipc::client::Client;
use humanitl_ipc::v1;
use serde_json::{Value, json};
use tokio_stream::StreamExt as _;

use crate::cmd::{Context, EXIT_OK, Failure, from_proto, status_diagnostic};
use crate::status_text;

/// Ab dieser Minor beantwortet der Hintergrunddienst `Sessions`.
pub const SESSIONS_MINOR: u32 = 64;

/// Was `Sessions{follow: false}` beantwortet.
#[derive(Debug, Default)]
pub struct Answer {
    /// Je Sitzung ein Schnappschuss.
    pub sessions: Vec<v1::SessionStatus>,
    /// Der Hintergrunddienst.
    pub daemon: Option<v1::DaemonStatus>,
}

/// `Sessions{follow: false}`; `None` von einem Hintergrunddienst, der den
/// Aufruf nicht kennt (`UNIMPLEMENTED`).
///
/// # Errors
///
/// Der Befund des Aufrufs.
pub async fn once(client: &mut Client) -> Result<Option<Answer>, Failure> {
    let mut stream = match client
        .sessions(v1::SessionsRequest {
            session_ids: Vec::new(),
            follow: false,
        })
        .await
    {
        Ok(stream) => stream.into_inner(),
        Err(status) if status.code() == tonic::Code::Unimplemented => return Ok(None),
        Err(status) => return Err(Failure::new(status_diagnostic(&status, "Sessions"))),
    };
    let mut answer = Answer::default();
    while let Some(event) = stream.next().await {
        let event = event.map_err(|status| Failure::new(status_diagnostic(&status, "Sessions")))?;
        match event.event {
            Some(v1::sessions_event::Event::Snapshot(status)) => answer.sessions.push(status),
            Some(v1::sessions_event::Event::Daemon(daemon)) => answer.daemon = Some(daemon),
            Some(v1::sessions_event::Event::EndedSessionId(_)) | None => {}
        }
    }
    Ok(Some(answer))
}

/// Die Blöcke der Sitzungen und die Zeile des Hintergrunddiensts, dessen
/// Probleme als Befunde darunter.
pub fn print(ctx: &Context, answer: &Answer) {
    let all_holds = answer.daemon.as_ref().map_or(0, |daemon| daemon.holds);
    for status in &answer.sessions {
        let mine = status.holds.as_ref().map_or(0, |holds| holds.count);
        for line in status_text::long_block(status, all_holds.saturating_sub(mine)) {
            ctx.render.line(&line);
        }
    }
    if let Some(daemon) = answer.daemon.as_ref() {
        print_daemon(ctx, daemon);
    }
}

fn print_daemon(ctx: &Context, daemon: &v1::DaemonStatus) {
    ctx.render.line(&status_text::service(daemon));
    for problem in daemon.problems.iter().filter_map(from_proto) {
        ctx.render
            .note(crate::render::diagnostic_block(&problem).trim_end());
    }
}

/// `humanitl sessions watch [SESSION]`: mit `--json` je Ereignis ein
/// JSON-Objekt auf einer Zeile, sonst die langen Formen. Endet, wenn der
/// Hintergrunddienst den Strom schließt.
///
/// # Errors
///
/// `DAEMON_001` ohne Hintergrunddienst, der Befund des Aufrufs sonst.
pub async fn watch(ctx: &Context, session: Option<&str>) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    let mut stream = client
        .sessions(v1::SessionsRequest {
            session_ids: session.map(str::to_owned).into_iter().collect(),
            follow: true,
        })
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "Sessions")))?
        .into_inner();
    // Die Summe der wartenden Anfragen kommt mit dem Hintergrunddienst nach
    // den Schnappschüssen; bis zum ersten werden die Blöcke gehalten, damit
    // schon der erste „+N in other sessions" nennt.
    let mut all_holds: Option<u32> = None;
    let mut first: Vec<v1::SessionStatus> = Vec::new();
    while let Some(event) = stream.next().await {
        let event = event.map_err(|status| Failure::new(status_diagnostic(&status, "Sessions")))?;
        if ctx.render.is_json() {
            ctx.render.value(&event_json(&event));
            continue;
        }
        match event.event {
            Some(v1::sessions_event::Event::Snapshot(status)) => match all_holds {
                Some(all) => print_block(ctx, &status, all),
                None => first.push(status),
            },
            Some(v1::sessions_event::Event::Daemon(daemon)) => {
                all_holds = Some(daemon.holds);
                for status in first.drain(..) {
                    print_block(ctx, &status, daemon.holds);
                }
                print_daemon(ctx, &daemon);
            }
            Some(v1::sessions_event::Event::EndedSessionId(id)) => {
                ctx.render.line(&format!(
                    "Session {} ended",
                    humanitl_core::block::sanitize_note(&id)
                ));
            }
            None => {}
        }
    }
    Ok(EXIT_OK)
}

/// Der Block einer Sitzung; `all` sind die wartenden Anfragen aller.
fn print_block(ctx: &Context, status: &v1::SessionStatus, all: u32) {
    let mine = status.holds.as_ref().map_or(0, |holds| holds.count);
    for line in status_text::long_block(status, all.saturating_sub(mine)) {
        ctx.render.line(&line);
    }
}

/// Ein Ereignis von `Sessions` als JSON: `{"snapshot": …}`,
/// `{"ended_session_id": "…"}` oder `{"daemon": …}`.
#[must_use]
pub fn event_json(event: &v1::SessionsEvent) -> Value {
    match event.event.as_ref() {
        Some(v1::sessions_event::Event::Snapshot(status)) => {
            json!({ "snapshot": status_json(status) })
        }
        Some(v1::sessions_event::Event::EndedSessionId(id)) => json!({ "ended_session_id": id }),
        Some(v1::sessions_event::Event::Daemon(daemon)) => json!({ "daemon": daemon_json(daemon) }),
        None => json!({}),
    }
}

/// Ein Zeitpunkt der Leitung als RFC 3339; `null` ohne.
fn time(at: Option<&prost_types::Timestamp>) -> Value {
    at.and_then(|at| jiff::Timestamp::new(at.seconds, at.nanos).ok())
        .map_or(Value::Null, |at| Value::String(at.to_string()))
}

/// Der Name eines Enum-Werts ohne den Präfix seines Typs, klein:
/// `SETTING_LEVEL_THIS_PROJECT` wird `this_project`.
fn name(full: &str, prefix: &str) -> String {
    full.strip_prefix(prefix)
        .unwrap_or(full)
        .to_ascii_lowercase()
}

/// Ein Befund der Leitung als JSON, mit Überschrift und Abhilfe wie jeder
/// Befund der Kommandozeile; ein Code, den dieser Client nicht kennt, reist
/// mit dem, was die Leitung trägt.
fn diagnostic_json(diagnostic: &v1::Diagnostic) -> Value {
    from_proto(diagnostic).map_or_else(
        || {
            json!({
                "code": diagnostic.code,
                "severity": name(
                    v1::Severity::try_from(diagnostic.severity).unwrap_or_default().as_str_name(),
                    "SEVERITY_",
                ),
                "title": diagnostic.title,
                "why": diagnostic.why,
            })
        },
        |known| crate::render::diagnostic_json(&known),
    )
}

fn level(value: i32) -> String {
    name(
        v1::SettingLevel::try_from(value)
            .unwrap_or_default()
            .as_str_name(),
        "SETTING_LEVEL_",
    )
}

/// Der Schnappschuss einer Sitzung als JSON, mit den Namen der Leitung.
#[must_use]
pub fn status_json(status: &v1::SessionStatus) -> Value {
    json!({
        "session_id": status.session_id,
        "sandbox_id": status.sandbox_id,
        "project_id": status.project_id,
        "project_dir": status.project_dir,
        "state": name(v1::SandboxState::try_from(status.state).unwrap_or_default().as_str_name(), "SANDBOX_STATE_"),
        "started_at": time(status.started_at.as_ref()),
        "terminal_clients": status.terminal_clients,
        "revision": status.revision,
        "server_time": time(status.server_time.as_ref()),
        "holds": status.holds.as_ref().map(|holds| json!({
            "count": holds.count,
            "nearest_deadline": time(holds.nearest_deadline.as_ref()),
            "nearest_flow_id": holds.nearest_flow_id,
            "queue_bytes": holds.queue_bytes,
        })),
        "agent": status.agent.as_ref().map(|agent| json!({
            "id": agent.id,
            "version": agent.version,
            "source": name(v1::AgentSource::try_from(agent.source).unwrap_or_default().as_str_name(), "AGENT_SOURCE_"),
            "source_level": level(agent.source_level),
            "source_mark": agent.source_mark,
        })),
        "model_server": status.model_server.as_ref().map(|model| json!({
            "name": model.name,
            "level": level(model.level),
            "mark": model.mark,
            "reach": name(v1::Reach::try_from(model.reach).unwrap_or_default().as_str_name(), "REACH_"),
            "cloud_inference": model.cloud_inference.as_ref().map(|cloud| json!({
                "agent": cloud.agent,
                "provider": cloud.provider,
                "acknowledged": cloud.acknowledged,
                "notice": cloud.notice.as_ref().map(diagnostic_json),
            })),
            "problem": model.problem.as_ref().map(diagnostic_json),
        })),
        "isolation": status.isolation.as_ref().map(|isolation| json!({
            "level": name(v1::IsolationLevel::try_from(isolation.level).unwrap_or_default().as_str_name(), "ISOLATION_LEVEL_"),
            "backend": isolation.backend,
            "min_level": name(v1::IsolationLevel::try_from(isolation.min_level).unwrap_or_default().as_str_name(), "ISOLATION_LEVEL_"),
            "min_level_source": level(isolation.min_level_source),
            "min_level_source_mark": isolation.min_level_source_mark,
            "floor_met": isolation.floor_met,
        })),
        "folder": status.folder.as_ref().map(|folder| json!({
            "mode": name(v1::FolderMode::try_from(folder.mode).unwrap_or_default().as_str_name(), "FOLDER_MODE_"),
            "level": level(folder.level),
            "mark": folder.mark,
            "notice": folder.notice.as_ref().map(diagnostic_json),
        })),
        "network": status.network.as_ref().map(|network| json!({
            "mode": name(v1::NetworkMode::try_from(network.mode).unwrap_or_default().as_str_name(), "NETWORK_MODE_"),
            "level": level(network.level),
            "mark": network.mark,
            "ask_where": network.ask_where,
            "paused": network.paused,
            "decision_deadline_secs": network.decision_deadline.as_ref().map(|deadline| deadline.seconds),
        })),
        "changes": status.changes.iter().map(|layer| json!({
            "count": layer.count,
            "since": time(layer.since.as_ref()),
            "truncated": layer.truncated,
            "reviewable": layer.reviewable,
            "from_session_id": layer.from_session_id,
            "not_counted": layer.not_counted,
        })).collect::<Vec<_>>(),
        "last_block": status.last_block.as_ref().map(|block| json!({
            "flow_id": block.flow_id,
            "host": block.host,
            "at": time(block.at.as_ref()),
            "outcome": name(v1::WhyOutcome::try_from(block.outcome).unwrap_or_default().as_str_name(), "WHY_OUTCOME_"),
            "code": block.code,
        })),
        "expiries": status.expiries.as_ref().map(|expiries| json!({
            "count": expiries.count,
            "last_at": time(expiries.last_at.as_ref()),
            "since_detach": expiries.since_detach.as_ref().map(|since| json!({
                "at": time(since.at.as_ref()),
                "expired": since.expired,
                "blocked": since.blocked,
                "waiting_now": since.waiting_now,
            })),
        })),
    })
}

/// Der Hintergrunddienst als JSON.
#[must_use]
pub fn daemon_json(daemon: &v1::DaemonStatus) -> Value {
    json!({
        "version": daemon.version,
        "state": name(v1::ServiceState::try_from(daemon.state).unwrap_or_default().as_str_name(), "SERVICE_STATE_"),
        "problems": daemon.problems.iter().map(diagnostic_json).collect::<Vec<_>>(),
        "sessions": daemon.sessions,
        "holds": daemon.holds,
        "expired_since_detach": daemon.expired_since_detach,
        "pending_changes": daemon.pending_changes,
    })
}

#[cfg(test)]
mod tests {
    use humanitl_ipc::v1;

    use super::{event_json, name};

    #[test]
    fn enum_names_lose_their_prefix() {
        assert_eq!(
            name("SETTING_LEVEL_THIS_PROJECT", "SETTING_LEVEL_"),
            "this_project"
        );
    }

    #[test]
    fn every_event_is_one_object_with_one_key() {
        let snapshot = event_json(&v1::SessionsEvent {
            event: Some(v1::sessions_event::Event::Snapshot(v1::SessionStatus {
                session_id: "s".to_owned(),
                state: v1::SandboxState::Running as i32,
                ..v1::SessionStatus::default()
            })),
        });
        assert_eq!(snapshot["snapshot"]["state"], "running");
        assert_eq!(snapshot["snapshot"]["session_id"], "s");
        let ended = event_json(&v1::SessionsEvent {
            event: Some(v1::sessions_event::Event::EndedSessionId("s".to_owned())),
        });
        assert_eq!(ended["ended_session_id"], "s");
    }
}
