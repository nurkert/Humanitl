//! Der Hinweis auf Cloud-Inferenz über RPC (HUM-516).
//!
//! Ob ein Agent seine Inferenz an einen Anbieter außerhalb dieses Rechners
//! schickt, beantwortet [`humanitl_sandbox::agent::cloud::cloud_inference`];
//! ob der Mensch den Hinweis für diese Kombination aus Agent und Anbieter
//! bestätigt hat, steht im Datenverzeichnis des Daemons
//! ([`humanitl_config::inference`]). Hier wird beides zu den Nachrichten des
//! Vertrags: `SandboxEvent.Status.cloud_inference`, die Antwort auf
//! `SandboxRequest.acknowledge_cloud_inference` und die Zeile `inference` von
//! `humanitl doctor`. Oberfläche und Kommandozeile entscheiden nichts davon
//! selbst (ADR-018).

use humanitl_config::{AgentInference, Config, LlmCloud, Origin, Paths, Resolved};
use humanitl_core::diagnostics::codes::LLM_011;
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_sandbox::agent::cloud::{CloudInference, cloud_inference};

use crate::{convert, v1};

/// Die Kennung der Zeile in `humanitl doctor`.
pub const DOCTOR_ID: &str = "inference";

/// `Status.cloud_inference` für diese Konfiguration, mit dem Stand der
/// Bestätigung; `None`, wenn die Inferenz lokal bleibt.
#[must_use]
pub fn status(paths: &Paths, config: &Config) -> Option<v1::CloudInference> {
    cloud_inference(config).map(|found| to_proto(paths, &found))
}

/// Die Nachricht zu einem gefundenen Anbieter.
#[must_use]
pub fn to_proto(paths: &Paths, found: &CloudInference) -> v1::CloudInference {
    v1::CloudInference {
        agent: found.agent.clone(),
        provider: found.provider.clone(),
        acknowledged: humanitl_config::inference::is_acknowledged(
            paths,
            &found.agent,
            &found.provider,
        ),
        notice: Some(convert::diagnostic_to_proto(&found.notice())),
    }
}

/// Führt `SandboxRequest.acknowledge_cloud_inference` aus: genau ein
/// Ereignis, die gespeicherte Bestätigung oder der Befund, warum nicht.
///
/// Blockiert, weil es eine Datei schreibt.
#[must_use]
pub fn acknowledge(
    paths: &Paths,
    request: &v1::sandbox_request::AcknowledgeCloudInference,
) -> v1::SandboxEvent {
    let event =
        humanitl_config::inference::check_provider(&request.provider).and_then(|provider| {
            humanitl_config::inference::acknowledge(paths, &request.agent, &provider).map(|()| {
                v1::sandbox_event::Event::CloudInferenceAcknowledged(
                    v1::sandbox_event::CloudInferenceAcknowledged {
                        agent: request.agent.clone(),
                        provider,
                    },
                )
            })
        });
    v1::SandboxEvent {
        event: Some(event.unwrap_or_else(|diagnostic| {
            v1::sandbox_event::Event::Diagnostic(convert::diagnostic_to_proto(&diagnostic))
        })),
    }
}

/// Lässt einen Start nur durch, wenn seine Inferenz lokal bleibt, die
/// Kombination aus Agent und Anbieter bestätigt ist, der Start genau sie
/// jetzt bestätigt (`Start.acknowledge_cloud_inference`, wird gemerkt) oder
/// der Client den Hinweis für genau sie ohne Frage gezeigt hat
/// (`Start.cloud_notice_shown`, wird nicht gemerkt). Sonst `LLM_011` mit dem
/// Anbieter, den der Start wirklich hätte (HUM-516).
///
/// Die eine Stelle, an der ein Client, der den Hinweis vergisst, sichtbar
/// scheitert statt still zu starten (ADR-018).
///
/// # Errors
///
/// `LLM_011` für einen unbestätigten Start; die Befunde von
/// [`humanitl_config::inference::acknowledge`], wenn die Bestätigung nicht
/// geschrieben wurde.
///
/// Vor allem anderen die Sperre `llm.cloud = "block"` (GitHub #113): Mit ihr
/// ist jede Inferenz hinaus `LLM_014`, und weder eine gemerkte noch eine
/// mitgeschickte Bestätigung noch ein gezeigter Hinweis ändert das; eine
/// mitgeschickte Bestätigung wird nicht gemerkt, und der Befund sagt, dass
/// sie nicht galt.
pub fn gate(
    paths: &Paths,
    resolved: &Resolved,
    start: &v1::sandbox_request::Start,
) -> Result<(), Diagnostic> {
    let config = &resolved.config;
    let Some(found) = cloud_inference(config) else {
        return Ok(());
    };
    if let Some(by) = humanitl_config::inference::lock_of(resolved) {
        let answered =
            start.acknowledge_cloud_inference.is_some() || start.cloud_notice_shown.is_some();
        return Err(locked(config, &found, &by, answered));
    }
    if humanitl_config::inference::is_acknowledged(paths, &found.agent, &found.provider) {
        return Ok(());
    }
    if answers(start.acknowledge_cloud_inference.as_ref(), &found) {
        return humanitl_config::inference::acknowledge(paths, &found.agent, &found.provider);
    }
    if answers(start.cloud_notice_shown.as_ref(), &found) {
        return Ok(());
    }
    Err(unconfirmed(&found))
}

/// Ob die Antwort des Clients genau dem Agenten und Anbieter gilt, die die
/// Auflösung dieses Starts ergibt (HUM-516, Review). Eine Antwort auf einen
/// anderen Anbieter, etwa nach einem Wechsel von `llm.endpoint` zwischen
/// Frage und Start, bestätigt nichts.
fn answers(answer: Option<&v1::CloudNoticeFor>, found: &CloudInference) -> bool {
    answer.is_some_and(|answer| {
        answer.agent == found.agent
            && humanitl_config::inference::check_provider(&answer.provider)
                .is_ok_and(|provider| provider == found.provider)
    })
}

/// Die Sperre allein, ohne Bestätigung (GitHub #113): `LLM_014`, wenn
/// `llm.cloud = "block"` gilt und die Inferenz dieser Konfiguration hinaus
/// ginge. Für die Frage vor dem Start (`check_cloud_inference`), damit ein
/// Client gar nicht erst nach einer Bestätigung fragt, die nichts ändert,
/// und für `humanitl sandbox run`, das am Tor des Daemons vorbei startet.
///
/// # Errors
///
/// `LLM_014`.
pub fn lock(resolved: &Resolved) -> Result<(), Diagnostic> {
    let Some(by) = humanitl_config::inference::lock_of(resolved) else {
        return Ok(());
    };
    match cloud_inference(&resolved.config) {
        Some(found) => Err(locked(&resolved.config, &found, &by, false)),
        None => Ok(()),
    }
}

/// `LLM_014` für einen Start, dessen Agent seine Inferenz an `found`
/// schicken würde, mit der Ebene `by`, die gesperrt hat. `answered` sagt,
/// dass der Start eine Bestätigung oder den gezeigten Hinweis mitbrachte;
/// der Befund sagt dann, dass sie nicht galt.
#[must_use]
pub fn locked(config: &Config, found: &CloudInference, by: &Origin, answered: bool) -> Diagnostic {
    let own = config.agents.inference(&found.agent) == AgentInference::Own;
    let subject = if own {
        format!(
            "{} uses its own providers (agents.{}.inference = own) and would send its \
             inference to",
            found.agent, found.agent
        )
    } else {
        format!("{} would send its inference to", found.agent)
    };
    let mut diagnostic = humanitl_config::inference::locked(&subject, &found.provider, by);
    if answered {
        diagnostic
            .why
            .push_str(" The confirmation this start carried was ignored: the lock takes none.");
    }
    // Der Ausweg, der die Sperre lässt, wie sie ist: zurück auf den
    // Modellserver, oder einen lokalen wählen.
    diagnostic.fix = if own {
        humanitl_config::value::change_setting(
            &format!("agents.{}.inference", found.agent),
            AgentInference::ModelServer.as_str(),
        )
    } else {
        Some(FixAction::CopyCommand("humanitl llm server ls".to_owned()))
    };
    diagnostic
}

/// Der Befund eines Starts, dessen Cloud-Inferenz niemand bestätigt hat.
#[must_use]
pub fn unconfirmed(found: &CloudInference) -> Diagnostic {
    Diagnostic::builder(LLM_011, Severity::Error)
        .why(format!(
            "{} would send its inference to {}, outside this machine, and this combination \
             of agent and provider was never confirmed; nothing started. {}",
            found.agent,
            found.provider,
            found.notice().why
        ))
        .fix(FixAction::CopyCommand("humanitl run --yes".to_owned()))
        .build()
}

/// Die Zeile `inference` von `humanitl doctor` (HUM-516).
///
/// `OK` mit „local", solange die Inferenz auf diesem Rechner oder im eigenen
/// Netz bleibt oder es keinen Endpunkt gibt; `WARN` mit `LLM_010`, wenn sie
/// an einen Anbieter außerhalb geht. Eine Warnung hält keinen Start auf.
///
/// Dazu der wirksame Wert von `llm.cloud` und die Ebene, von der er kommt
/// (`cloud_from`, GitHub #113). Gilt `block` und ginge die Inferenz hinaus,
/// ist die Zeile `FAIL` mit `LLM_014`: Der nächste Start scheitert daran.
///
/// Ohne `llm.endpoint` geht die Inferenz an den eigenen Anbieter des
/// Agenten, etwa bei Claude Code an seinen Hersteller: Das hat der Mensch
/// mit dem Agenten gewählt, und kein Modellserver ist falsch eingestellt.
/// Die Zeile ist dann `OK` und trägt `LLM_010` als Hinweis (GitHub #265);
/// Schild, Startzeile und Bestätigung beim ersten Start bleiben, wie sie
/// sind. `config` trägt den Agenten der Vorgabe
/// ([`crate::doctor_agents::DoctorAgents::config`]).
#[must_use]
pub fn doctor_line(config: &Config, cloud_from: Option<&Origin>) -> v1::DoctorCheck {
    let lock = format!(
        "llm.cloud = {} [{}]",
        config.llm.cloud.as_str(),
        cloud_from.unwrap_or(&Origin::Default).label()
    );
    match cloud_inference(config) {
        None => v1::DoctorCheck {
            id: DOCTOR_ID.to_owned(),
            status: v1::CheckStatus::Ok.into(),
            evidence: format!(
                "{}: inference stays on this machine or in your network, or no endpoint is \
                 set; {lock}",
                config.agent.adapter
            ),
            diagnostic: None,
        },
        Some(found) if config.llm.cloud == LlmCloud::Block => v1::DoctorCheck {
            id: DOCTOR_ID.to_owned(),
            status: v1::CheckStatus::Fail.into(),
            evidence: format!(
                "{}: inference would go to {}, and {lock} refuses the start",
                found.agent, found.provider
            ),
            diagnostic: Some(convert::diagnostic_to_proto(&locked(
                config,
                &found,
                cloud_from.unwrap_or(&Origin::Default),
                false,
            ))),
        },
        Some(found) if config.llm.endpoint.is_none() => {
            let mut notice = found.notice();
            notice.severity = Severity::Info;
            v1::DoctorCheck {
                id: DOCTOR_ID.to_owned(),
                status: v1::CheckStatus::Ok.into(),
                evidence: format!(
                    "{}: {}, its own provider; {lock}",
                    found.agent,
                    found.short_line()
                ),
                diagnostic: Some(convert::diagnostic_to_proto(&notice)),
            }
        }
        Some(found) => v1::DoctorCheck {
            id: DOCTOR_ID.to_owned(),
            status: v1::CheckStatus::Warn.into(),
            evidence: format!("{}: {}; {lock}", found.agent, found.short_line()),
            diagnostic: Some(convert::diagnostic_to_proto(&found.notice())),
        },
    }
}

/// Setzt die Zeile `inference` hinter die Zeile `egress`, sonst hinter
/// `llm`, sonst ans Ende. `cloud_from` ist die Ebene von `llm.cloud`
/// ([`doctor_line`]).
pub fn insert_doctor_line(
    report: &mut v1::DoctorReport,
    config: &Config,
    cloud_from: Option<&Origin>,
) {
    let line = doctor_line(config, cloud_from);
    let after = |id: &str| report.checks.iter().position(|check| check.id == id);
    let at = after("egress")
        .or_else(|| after("llm"))
        .map_or(report.checks.len(), |index| index + 1);
    report.checks.insert(at, line);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::Path;

    use humanitl_config::Env;

    use super::*;

    fn paths_in(dir: &Path) -> Paths {
        Paths::new(Env::from_pairs([
            ("HOME", dir.display().to_string()),
            ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
            ("XDG_DATA_HOME", dir.join("data").display().to_string()),
        ]))
    }

    fn config(endpoint: &str) -> Config {
        let mut config = Config::default();
        config.llm.endpoint = Some(url::Url::parse(endpoint).unwrap());
        config
    }

    /// Eine Auflösung ohne Ebenen um `config`, mit `llm.cloud` aus `from`.
    fn resolved_from(config: &Config, from: Origin) -> Resolved {
        Resolved {
            config: config.clone(),
            origins: [(LlmCloud::KEY.to_owned(), from)].into_iter().collect(),
            profiles: Vec::new(),
            diagnostics: Vec::new(),
            beneath: std::collections::BTreeMap::new(),
            removed_runtime: None,
            level_layers: Vec::new(),
        }
    }

    /// [`super::gate`] an einer Konfiguration ohne Herkunft.
    fn gate(
        paths: &Paths,
        config: &Config,
        start: &v1::sandbox_request::Start,
    ) -> Result<(), Diagnostic> {
        super::gate(paths, &resolved_from(config, Origin::Default), start)
    }

    /// Die Sperre der Cloud-Inferenz am Tor (GitHub #113): Mit
    /// `llm.cloud = "block"` ist ein Start mit einem Modellserver außerhalb
    /// `LLM_014`, auch mit Bestätigung im Start, mit gezeigtem Hinweis und mit
    /// einer gemerkten Bestätigung; die Bestätigung des Starts wird nicht
    /// gemerkt, und der Befund nennt die Ebene der Sperre. Ein lokaler
    /// Modellserver startet unverändert.
    ///
    /// Mutationsbeweis: Ohne die Prüfung von `lock_of` in [`super::gate`]
    /// ginge der bestätigte Start durch, und der Test wird rot.
    #[test]
    fn the_cloud_lock_refuses_even_a_confirmed_start() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let mut cloud = config("https://api.openai.com/v1");
        cloud.llm.cloud = LlmCloud::Block;
        let locked = resolved_from(&cloud, Origin::Global);

        for start in [
            start_with(false, false),
            start_with(true, false),
            start_with(false, true),
            start_with(true, true),
        ] {
            let refused = super::gate(&paths, &locked, &start).unwrap_err();
            assert_eq!(refused.code.as_str(), "LLM_014");
            assert!(refused.why.contains("api.openai.com"), "{}", refused.why);
            assert!(refused.why.contains("config.toml"), "{}", refused.why);
            let answered =
                start.acknowledge_cloud_inference.is_some() || start.cloud_notice_shown.is_some();
            assert_eq!(
                refused.why.contains("was ignored"),
                answered,
                "{}",
                refused.why
            );
        }
        assert!(
            !humanitl_config::inference::is_acknowledged(&paths, "opencode", "api.openai.com"),
            "a confirmation under the lock is not stored"
        );
        // Auch eine früher gemerkte Bestätigung hebt die Sperre nicht auf.
        humanitl_config::inference::acknowledge(&paths, "opencode", "api.openai.com").unwrap();
        assert_eq!(
            super::gate(&paths, &locked, &start_with(false, false))
                .unwrap_err()
                .code
                .as_str(),
            "LLM_014"
        );
        assert_eq!(lock(&locked).unwrap_err().code.as_str(), "LLM_014");

        // Die Ebene, die gesperrt hat, steht im Befund: Projekt und Sitzung.
        for (from, named) in [
            (
                Origin::ProfileProject("/p/.humanitl/profile.toml".into()),
                "[This project, from the repository /p/.humanitl/profile.toml]",
            ),
            (Origin::ProjectChoice, "[This project]"),
            (Origin::Cli, "[Only this session, from the command line]"),
        ] {
            let refused = super::gate(
                &paths,
                &resolved_from(&cloud, from),
                &start_with(true, false),
            )
            .unwrap_err();
            assert_eq!(refused.code.as_str(), "LLM_014");
            assert!(refused.why.contains(named), "{}", refused.why);
        }

        // Ein lokaler Modellserver startet mit der Sperre wie ohne sie.
        let mut local = config("http://192.168.1.20:11434");
        local.llm.cloud = LlmCloud::Block;
        super::gate(
            &paths,
            &resolved_from(&local, Origin::Global),
            &start_with(false, false),
        )
        .expect("a local model server is not locked");
        lock(&resolved_from(&local, Origin::Global)).expect("local");
    }

    /// `agents.opencode.inference = "own"` unter der Sperre (GitHub #113):
    /// `LLM_014`, und der Ausweg ist der Modellserver.
    #[test]
    fn the_cloud_lock_refuses_own_providers() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let mut own = config("http://192.168.1.20:11434");
        own.agents.opencode.inference = AgentInference::Own;
        own.llm.cloud = LlmCloud::Block;
        let confirmed = v1::sandbox_request::Start {
            acknowledge_cloud_inference: Some(v1::CloudNoticeFor {
                agent: "opencode".to_owned(),
                provider: "opencode.ai".to_owned(),
            }),
            ..v1::sandbox_request::Start::default()
        };
        let refused =
            super::gate(&paths, &resolved_from(&own, Origin::Global), &confirmed).unwrap_err();
        assert_eq!(refused.code.as_str(), "LLM_014");
        assert!(refused.why.contains("opencode.ai"), "{}", refused.why);
        assert!(
            refused.why.contains("agents.opencode.inference"),
            "{}",
            refused.why
        );
        assert_eq!(
            refused.fix,
            humanitl_config::value::change_setting("agents.opencode.inference", "model-server")
        );
        assert!(!humanitl_config::inference::is_acknowledged(
            &paths,
            "opencode",
            "opencode.ai"
        ));
    }

    /// Erst unbestätigt, nach der Bestätigung bestätigt; ein anderer
    /// Anbieter fragt erneut, ein lokaler Endpunkt nie (HUM-516, Tests).
    #[test]
    fn the_notice_asks_once_per_provider_and_never_for_a_local_endpoint() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let cloud = config("https://api.openai.com/v1");
        let first = status(&paths, &cloud).expect("a cloud endpoint has a notice");
        assert_eq!(first.provider, "api.openai.com");
        assert!(!first.acknowledged);
        assert_eq!(
            first.notice.as_ref().map(|notice| notice.code.as_str()),
            Some("LLM_010")
        );

        let answer = acknowledge(
            &paths,
            &v1::sandbox_request::AcknowledgeCloudInference {
                agent: first.agent.clone(),
                provider: first.provider.clone(),
            },
        );
        assert!(
            matches!(
                answer.event,
                Some(v1::sandbox_event::Event::CloudInferenceAcknowledged(ref stored))
                    if stored.provider == "api.openai.com" && stored.agent == "opencode"
            ),
            "{answer:?}"
        );
        assert!(status(&paths, &cloud).unwrap().acknowledged);

        let other = status(&paths, &config("https://api.mistral.ai/v1")).unwrap();
        assert!(!other.acknowledged, "another provider asks again");

        assert_eq!(status(&paths, &config("http://192.168.1.20:11434")), None);
        assert_eq!(status(&paths, &config("http://localhost:11434/v1")), None);
    }

    fn notice(provider: &str) -> v1::CloudNoticeFor {
        v1::CloudNoticeFor {
            agent: "opencode".to_owned(),
            provider: provider.to_owned(),
        }
    }

    fn start_with(acknowledge: bool, shown: bool) -> v1::sandbox_request::Start {
        v1::sandbox_request::Start {
            acknowledge_cloud_inference: acknowledge.then(|| notice("api.openai.com")),
            cloud_notice_shown: shown.then(|| notice("api.openai.com")),
            ..v1::sandbox_request::Start::default()
        }
    }

    /// Die Antwort gilt nur dem Gezeigten (HUM-516, Review): Die Frage nannte
    /// A, die Konfiguration wechselt zu B, und der Start mit der Bestätigung
    /// für A wird mit B abgelehnt; B ist danach nicht gemerkt.
    #[test]
    fn an_answer_for_another_provider_confirms_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let shown_a = config("https://api.openai.com/v1");
        let check = status(&paths, &shown_a).expect("A is cloud");
        let answer_for_a = v1::sandbox_request::Start {
            acknowledge_cloud_inference: Some(v1::CloudNoticeFor {
                agent: check.agent.clone(),
                provider: check.provider.clone(),
            }),
            cloud_notice_shown: Some(v1::CloudNoticeFor {
                agent: check.agent,
                provider: check.provider,
            }),
            ..v1::sandbox_request::Start::default()
        };
        let switched_to_b = config("https://api.anthropic.com");
        let refused = gate(&paths, &switched_to_b, &answer_for_a).unwrap_err();
        assert_eq!(refused.code, LLM_011);
        assert!(refused.why.contains("api.anthropic.com"), "{}", refused.why);
        assert!(!humanitl_config::inference::is_acknowledged(
            &paths,
            "opencode",
            "api.anthropic.com"
        ));
        assert!(!humanitl_config::inference::is_acknowledged(
            &paths,
            "opencode",
            "api.openai.com"
        ));
        // Ein anderer Agent mit demselben Anbieter ebenso nicht.
        let other_agent = v1::sandbox_request::Start {
            acknowledge_cloud_inference: Some(v1::CloudNoticeFor {
                agent: "pi".to_owned(),
                provider: "api.openai.com".to_owned(),
            }),
            ..v1::sandbox_request::Start::default()
        };
        assert_eq!(
            gate(&paths, &shown_a, &other_agent).unwrap_err().code,
            LLM_011
        );
    }

    /// Das Tor des Starts (HUM-516): Ein unbestätigter Cloud-Start ohne
    /// Antwort des Clients ist `LLM_011`; die Zeile ohne Terminal lässt ihn
    /// durch, ohne etwas zu merken; die Bestätigung merkt ihn; ein lokaler
    /// Endpunkt geht nie durch das Tor.
    #[test]
    fn the_gate_refuses_a_start_that_skipped_the_notice() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let cloud = config("https://api.openai.com/v1");

        let refused = gate(&paths, &cloud, &start_with(false, false)).unwrap_err();
        assert_eq!(refused.code, LLM_011);
        assert!(refused.why.contains("api.openai.com"), "{}", refused.why);
        assert!(refused.fix.is_some());

        gate(&paths, &cloud, &start_with(false, true)).expect("the notice was shown");
        assert!(
            !humanitl_config::inference::is_acknowledged(&paths, "opencode", "api.openai.com"),
            "shown is no confirmation"
        );
        assert_eq!(
            gate(&paths, &cloud, &start_with(false, false))
                .unwrap_err()
                .code,
            LLM_011,
            "the next start asks again"
        );

        gate(&paths, &cloud, &start_with(true, false)).expect("confirmed");
        assert!(humanitl_config::inference::is_acknowledged(
            &paths,
            "opencode",
            "api.openai.com"
        ));
        gate(&paths, &cloud, &start_with(false, false)).expect("confirmed once, silent after");

        gate(
            &paths,
            &config("http://192.168.1.20:11434"),
            &start_with(false, false),
        )
        .expect("a local endpoint never waits");
    }

    /// `agents.opencode.inference = "own"` names `opencode.ai`, and a start
    /// without confirmation fails like for any cloud provider; a local
    /// model server in `llm.endpoint` does not hide it (GitHub #112).
    #[test]
    fn the_own_providers_of_opencode_go_through_the_gate() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let mut own = config("http://192.168.1.20:11434");
        own.agents.opencode.inference = humanitl_config::AgentInference::Own;

        let found = cloud_inference(&own).expect("the notice");
        assert_eq!(found.provider, "opencode.ai");
        let refused = gate(&paths, &own, &start_with(false, false)).unwrap_err();
        assert_eq!(refused.code, LLM_011);
        assert!(refused.why.contains("opencode.ai"), "{}", refused.why);
        assert!(
            !humanitl_config::inference::is_acknowledged(&paths, "opencode", "opencode.ai"),
            "never confirmed on the person's behalf"
        );
        let confirmed = v1::sandbox_request::Start {
            acknowledge_cloud_inference: Some(v1::CloudNoticeFor {
                agent: "opencode".to_owned(),
                provider: "opencode.ai".to_owned(),
            }),
            ..v1::sandbox_request::Start::default()
        };
        gate(&paths, &own, &confirmed).expect("confirmed by the person");
        assert!(humanitl_config::inference::is_acknowledged(
            &paths,
            "opencode",
            "opencode.ai"
        ));
    }

    #[test]
    fn junk_is_a_diagnostic_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let answer = acknowledge(
            &paths,
            &v1::sandbox_request::AcknowledgeCloudInference {
                agent: "../../etc".to_owned(),
                provider: "api.openai.com".to_owned(),
            },
        );
        assert!(
            matches!(answer.event, Some(v1::sandbox_event::Event::Diagnostic(ref found)) if found.code == "CONFIG_003"),
            "{answer:?}"
        );
        assert!(!paths.cloud_inference_path().exists());
    }

    /// GitHub #265: Ohne `llm.endpoint` geht die Inferenz eines Agenten mit
    /// eigenem Anbieter dorthin, weil der Mensch diesen Agenten gewählt hat.
    /// Die Zeile ist `OK` und trägt `LLM_010` als Hinweis; ein Modellserver
    /// außerhalb warnt weiter, die Sperre scheitert weiter.
    ///
    /// Mutationsbeweis: Ohne den Arm `Some(found) if
    /// config.llm.endpoint.is_none()` warnt die erste Zeile und dieser Test
    /// fällt.
    #[test]
    fn the_own_provider_of_the_chosen_agent_is_a_notice() {
        let mut own = Config::default();
        "claude".clone_into(&mut own.agent.adapter);
        let line = doctor_line(&own, None);
        assert_eq!(line.status, v1::CheckStatus::Ok as i32, "{line:?}");
        let notice = line.diagnostic.expect("the notice stays on the line");
        assert_eq!(notice.code, "LLM_010");
        assert_eq!(notice.severity, v1::Severity::Info as i32);
        assert!(line.evidence.starts_with("claude: "), "{}", line.evidence);

        own.llm.cloud = LlmCloud::Block;
        let line = doctor_line(&own, None);
        assert_eq!(line.status, v1::CheckStatus::Fail as i32, "{line:?}");
    }

    #[test]
    fn the_doctor_line_warns_for_cloud_and_stands_after_egress() {
        let line = doctor_line(&config("https://api.anthropic.com"), None);
        assert_eq!(line.status, v1::CheckStatus::Warn as i32);
        assert!(
            line.evidence.contains("api.anthropic.com"),
            "{}",
            line.evidence
        );
        assert!(
            line.evidence.contains("llm.cloud = allow [Default]"),
            "{}",
            line.evidence
        );
        let local = doctor_line(&config("http://127.0.0.1:11434"), None);
        assert_eq!(local.status, v1::CheckStatus::Ok as i32);
        assert!(local.diagnostic.is_none());

        // Die Sperre mit ihrer Ebene (GitHub #113): lokal `OK`, hinaus
        // `FAIL` mit `LLM_014`.
        let mut locked_local = config("http://127.0.0.1:11434");
        locked_local.llm.cloud = LlmCloud::Block;
        let line = doctor_line(&locked_local, Some(&Origin::ProjectChoice));
        assert_eq!(line.status, v1::CheckStatus::Ok as i32);
        assert!(
            line.evidence.contains("llm.cloud = block [This project]"),
            "{}",
            line.evidence
        );
        let mut locked_cloud = config("https://api.anthropic.com");
        locked_cloud.llm.cloud = LlmCloud::Block;
        let line = doctor_line(&locked_cloud, Some(&Origin::Global));
        assert_eq!(line.status, v1::CheckStatus::Fail as i32);
        assert!(
            line.evidence
                .contains("llm.cloud = block [Mine (all projects), from config.toml]"),
            "{}",
            line.evidence
        );
        assert_eq!(
            line.diagnostic.as_ref().map(|found| found.code.as_str()),
            Some("LLM_014")
        );

        let mut report = v1::DoctorReport {
            checks: ["llm", "egress", "tray"]
                .into_iter()
                .map(|id| v1::DoctorCheck {
                    id: id.to_owned(),
                    ..v1::DoctorCheck::default()
                })
                .collect(),
            backends: Vec::new(),
        };
        insert_doctor_line(&mut report, &Config::default(), None);
        let ids: Vec<&str> = report
            .checks
            .iter()
            .map(|check| check.id.as_str())
            .collect();
        assert_eq!(ids, ["llm", "egress", "inference", "tray"]);
    }
}
