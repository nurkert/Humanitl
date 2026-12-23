//! Der gewählte Agent als Vorgabe neuer Projekte (GitHub #344).
//!
//! Endet der erste Lauf mit einer Wahl des Menschen, schreibt `humanitl
//! setup` `agent.adapter` einmal mit `SetConfig`, nach derselben Regel wie
//! die App (`OnboardingController._presetAgent`): den ersten gewählten Agenten,
//! der bereit ist; ist keiner bereit, den ersten gewählten, der installiert
//! ist. Ein gescheiterter oder ausgelassener Agent wird es nie.
//!
//! Geschrieben wird nur, solange keine Ebene `agent.adapter` oder
//! `agent.command` setzt: Was der Mensch, eine Datei oder die Firma gesetzt
//! hat, bleibt. Der Stand wird deshalb unmittelbar vor dem Schreiben gelesen,
//! nicht zu Beginn der Einrichtung.

use humanitl_core::Diagnostic;
use humanitl_ipc::client::Client;
use humanitl_ipc::v1;

use super::{Done, sign_in_command};
use crate::cmd::status_diagnostic;
use crate::tui::setup::{Progress, SetupScreen, plan};

/// Der Schlüssel der Vorgabe.
const ADAPTER_KEY: &str = "agent.adapter";
/// Ein eigener Befehl; mit ihm startete der Agent der Vorgabe nicht.
const COMMAND_KEY: &str = "agent.command";
/// Die Herkunft eines Werts, den keine Ebene setzt (`FieldOrigin.origin`).
const UNSET: &str = "default";

/// Ein gewählter Agent, der installiert ist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Candidate {
    /// Die Kennung, wie in `agents.<id>`.
    agent: String,
    /// Ob ihm auch keine Anmeldung fehlt.
    ready: bool,
}

/// Die gewählten Agenten des Bildschirms, die installiert sind, in seiner
/// Reihenfolge.
pub(super) fn of_screen(screen: &SetupScreen) -> Vec<Candidate> {
    screen
        .chosen()
        .iter()
        .filter_map(|row| {
            let ready = match row.progress {
                Progress::Ready => true,
                Progress::SignIn | Progress::Typing | Progress::Storing | Progress::Later => false,
                Progress::Waiting | Progress::Installing | Progress::Failed | Progress::Skipped => {
                    return None;
                }
            };
            Some(Candidate {
                agent: row.agent.agent.clone(),
                ready,
            })
        })
        .collect()
}

/// Die Agenten der Schalter, die nach `finish` installiert sind, in der
/// Reihenfolge der Kommandozeile. Ein Agent dieses Rechners meldet sich dort
/// an und ist bereit; eine Kopie in Isolation ist es, wenn ihr keine Anmeldung
/// fehlt oder sie beim ersten Start selbst danach fragt.
pub(super) fn of_flags(results: &[Done], after: &v1::OnboardingStatus) -> Vec<Candidate> {
    results
        .iter()
        .filter(|done| done.install != "failed")
        .filter_map(|done| {
            let agent = after
                .agents
                .iter()
                .find(|entry| entry.agent == done.choice.agent)?;
            let ready = if done.choice.source == plan::HOST {
                plan::on_host(agent).then_some(true)
            } else {
                (plan::in_depot(agent) && agent.cannot_start.is_none())
                    .then(|| sign_in_command(agent).is_none())
            }?;
            Some(Candidate {
                agent: done.choice.agent.clone(),
                ready,
            })
        })
        .collect()
}

/// Der erste bereite Agent, sonst der erste installierte.
fn pick(installed: &[Candidate]) -> Option<&str> {
    installed
        .iter()
        .find(|candidate| candidate.ready)
        .or_else(|| installed.first())
        .map(|candidate| candidate.agent.as_str())
}

/// Ob eine Ebene `key` setzt.
fn is_set(config: &v1::ConfigSnapshot, key: &str) -> bool {
    config
        .origins
        .iter()
        .any(|field| field.key == key && field.origin != UNSET)
}

/// Schreibt die Vorgabe und nennt den geschriebenen Agenten; `None`, wenn
/// keiner in Frage kommt oder eine Ebene schon einen setzt.
///
/// # Errors
///
/// Der Befund des Dienstes, wenn er das Lesen oder das Schreiben ablehnt. Die
/// Einrichtung ist dann trotzdem fertig; der Aufrufer zeigt den Befund nur.
pub(super) async fn write(
    client: &mut Client,
    installed: &[Candidate],
) -> Result<Option<String>, Diagnostic> {
    let Some(agent) = pick(installed) else {
        return Ok(None);
    };
    let config = client
        .get_config(v1::GetConfigRequest::default())
        .await
        .map_err(|status| status_diagnostic(&status, "GetConfig"))?
        .into_inner();
    if is_set(&config, ADAPTER_KEY) || is_set(&config, COMMAND_KEY) {
        return Ok(None);
    }
    client
        .set_config(v1::SetConfigRequest {
            key: ADAPTER_KEY.to_owned(),
            value: agent.to_owned(),
            expected_server: String::new(),
        })
        .await
        .map_err(|status| status_diagnostic(&status, "SetConfig"))?;
    Ok(Some(agent.to_owned()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn candidate(agent: &str, ready: bool) -> Candidate {
        Candidate {
            agent: agent.to_owned(),
            ready,
        }
    }

    /// The first ready agent wins over an earlier one that needs its sign-in;
    /// with none ready the first installed one is taken, and without any
    /// nothing is.
    #[test]
    fn the_first_ready_agent_wins_then_the_first_installed_one() {
        let later = candidate("later", false);
        assert_eq!(
            pick(&[
                later.clone(),
                candidate("ready", true),
                candidate("other", true)
            ]),
            Some("ready")
        );
        assert_eq!(pick(&[later, candidate("second", false)]), Some("later"));
        assert_eq!(pick(&[]), None);
    }

    /// From the switches: a failed install, a copy that does not start here
    /// and an agent that is not where it was chosen are no candidates; one of
    /// this computer and one that asks at its first start are ready.
    #[test]
    fn only_installed_agents_of_the_switches_are_candidates() {
        let agent = |id: &str, presence: v1::OnboardingPresence, flow: v1::AgentLoginFlow| {
            v1::OnboardingAgent {
                agent: id.to_owned(),
                presence: presence as i32,
                login_flow: flow as i32,
                ..v1::OnboardingAgent::default()
            }
        };
        let done = |id: &str, source: &str, install: &'static str| Done {
            choice: plan::AgentChoice {
                agent: id.to_owned(),
                source: source.to_owned(),
            },
            install,
            version: String::new(),
            found: None,
        };
        let (host, depot, none) = (
            v1::OnboardingPresence::Host,
            v1::OnboardingPresence::Depot,
            v1::OnboardingPresence::None,
        );
        let (code, asks) = (
            v1::AgentLoginFlow::PastedCode,
            v1::AgentLoginFlow::TerminalPrompt,
        );
        let mut broken = agent("broken", depot, asks);
        broken.cannot_start = Some(v1::Diagnostic::default());
        let after = v1::OnboardingStatus {
            agents: vec![
                agent("failed", none, code),
                broken,
                agent("absent", none, asks),
                agent("sign-in", depot, code),
                agent("asks", depot, asks),
                agent("here", host, code),
            ],
            ..v1::OnboardingStatus::default()
        };
        let results = [
            done("failed", plan::DEPOT, "failed"),
            done("broken", plan::DEPOT, "done"),
            done("absent", plan::DEPOT, "done"),
            done("sign-in", plan::DEPOT, "done"),
            done("asks", plan::DEPOT, "not needed"),
            done("here", plan::HOST, "not needed"),
        ];
        assert_eq!(
            of_flags(&results, &after),
            [
                candidate("sign-in", false),
                candidate("asks", true),
                candidate("here", true)
            ]
        );
    }

    /// Only a level other than the built-in default sets a value.
    #[test]
    fn a_value_is_set_by_any_level_but_the_default() {
        let config = |origin: &str| v1::ConfigSnapshot {
            origins: vec![v1::FieldOrigin {
                key: ADAPTER_KEY.to_owned(),
                origin: origin.to_owned(),
                ..v1::FieldOrigin::default()
            }],
            ..v1::ConfigSnapshot::default()
        };
        assert!(!is_set(&config("default"), ADAPTER_KEY));
        assert!(!is_set(&config("global"), COMMAND_KEY));
        for origin in ["global", "profile_global", "env", "policy"] {
            assert!(is_set(&config(origin), ADAPTER_KEY), "{origin}");
        }
    }
}
