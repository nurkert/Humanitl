//! Den Agenten auf dem Weg bereit machen (GitHub #242, O.6 in #86):
//! `humanitl claude` auf einem frischen Rechner installiert und meldet an,
//! wenn nötig, und landet dann im Agenten.
//!
//! Vor Ladeanimation und Start, nur an einem Terminal auf `stdin`, `stdout`
//! und `stderr` und ohne `--json`, fragt `go` den Dienst nach dem Stand
//! (`Onboarding.status`, `Agents.status` ohne Frage nach Versionen beim
//! Anbieter). Fehlt dem genannten Agenten die Installation oder die
//! Anmeldung, bietet eine Zeile beides an (`[Y/n]`). Ja schreibt die Quelle,
//! installiert (`Agents.install`), meldet an auf denselben Wegen wie
//! `humanitl setup` (#240): ein Zugangsschlüssel verdeckt gelesen und über
//! `LlmKey` mit `agent` gespeichert, oder der Anmeldelauf im Terminal
//! ([`crate::cmd::agents::login_attended`]). Auf einem Rechner, dessen
//! Einrichtung nie lief, folgt `Onboarding.finish` mit der Stufe von heute,
//! die der Dienst nur hält oder hebt. Danach startet `go` wie immer.
//!
//! Fehlt dem Agenten nichts, gibt es keine Frage, auch auf einem Rechner,
//! dessen Einrichtung nie lief: Der Agent startet, der Rechner bleibt
//! „nicht eingerichtet", und `humanitl setup` schließt die Einrichtung ab.
//! Ein `finish` ohne Frage änderte sonst still die Stufe von morgen.
//!
//! Nein lässt alles, wie es ist: Der Start läuft wie vorher, und der Dienst
//! nennt den Befund, wenn ihm etwas fehlt. Eine Installation oder Anmeldung,
//! die scheitert, beendet den Befehl mit ihrem Grund und dem Befehl für den
//! nächsten Versuch; nichts startet.
//!
//! Was fehlt, entscheidet der Dienst (ADR-018): Ob der Agent liegt, ob er
//! angemeldet ist und mit welcher Stufe ein Start heute läuft, steht in
//! seinen Antworten. Hier steht nur, welche davon zu einer Frage werden.
//! Keine Anfrage vor dem Ja lässt den Dienst einen Anbieter fragen.

use std::collections::BTreeMap;
use std::io::IsTerminal as _;

use humanitl_config::MinIsolation;
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_ipc::client::Client;
use humanitl_ipc::v1;
use zeroize::Zeroizing;

use crate::cmd::setup::{self, OFFER_WAIT};
use crate::cmd::{Context, EXIT_OK, EXIT_USER, Failure, from_proto, status_diagnostic};
use crate::tui::setup::plan::{self, AgentChoice, DEPOT, HOST};

/// Was dem Agenten fehlt und was ein Ja deshalb tut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    /// Die Kennung, wie in `agents.<id>`.
    pub agent: String,
    /// Der Name zur Anzeige, aus der Antwort des Dienstes.
    pub name: String,
    /// Die Quelle, die `Agents.set_source` vorher schreibt; nur, wenn sie
    /// von der heutigen abweicht.
    pub source: Option<String>,
    /// Ob `Agents.install` ihn in Isolation installiert.
    pub install: bool,
    /// Wie er sich anmeldet, wenn er es vor dem Start tun muss.
    pub sign_in: Option<v1::AgentLoginFlow>,
    /// Die Stufe für `Onboarding.finish`, wenn die Einrichtung nie lief.
    pub finish: Option<MinIsolation>,
    /// Der Befehl für den nächsten Versuch nach einem Fehlschlag: der
    /// Aufruf mit seinen Schaltern; ohne sie `humanitl <agent>`.
    pub again: String,
}

impl Offer {
    /// Die Zeile mit der Frage.
    pub fn question(&self) -> String {
        let lead = if self.finish.is_some() {
            "is not set up yet"
        } else if self.install && self.sign_in.is_some() {
            "is not installed and not signed in yet"
        } else if self.install {
            "is not installed yet"
        } else {
            "is not signed in yet"
        };
        let ask = match (self.install, self.sign_in.is_some()) {
            (true, true) => "Install and sign in now?",
            (true, false) => "Install it now?",
            _ => "Sign in now?",
        };
        format!("{} {lead}. {ask} [Y/n] ", self.name)
    }

    /// Die Zeile nach einem Nein: womit es später geht.
    pub fn later(&self) -> String {
        let command = if self.finish.is_some() {
            "humanitl setup".to_owned()
        } else if self.install {
            format!("humanitl agents install {}", self.agent)
        } else if self.sign_in == Some(v1::AgentLoginFlow::ApiKey) {
            format!("humanitl agents key set {}", self.agent)
        } else {
            format!("humanitl agents login {}", self.agent)
        };
        format!("[humanitl] nothing was installed or changed; later: {command}")
    }
}

/// Was dem Agenten `agent` laut Dienst fehlt; `None`, wenn nichts fehlt
/// oder nichts davon von hier aus geht.
///
/// - **Installation**: Er liegt weder auf diesem Rechner noch in Isolation
///   und lässt sich hier in Isolation installieren (Quelle `depot`), oder
///   seine Quelle ist schon `depot` und er liegt dort noch nicht. Ein Agent,
///   der in Isolation liegt, behält seine Quelle: Ob er auch auf diesem
///   Rechner liegt, verdeckt die Antwort dann, und eine Quelle `host` bleibt
///   eine Wahl des Menschen.
/// - **Anmeldung**: Er startet aus der Isolation, ihm fehlt eine Anmeldung
///   ([`plan::needs_no_sign_in`], GitHub #320), und er erklärt eine, die vor
///   dem Start geht (Schlüssel, Code aus dem Browser, Gerätecode). Einer,
///   der beim ersten Start selbst fragt, und einer vom Rechner melden sich
///   selbst an, wie im Bildschirm von `setup`.
/// - **Einrichtung**: `finished` fehlt; dann kommt `finish` mit der Stufe
///   von heute dazu, aber nur zusammen mit etwas, das fehlt. Fehlt nichts,
///   bleibt der Rechner nicht eingerichtet, bis `humanitl setup` läuft.
///
/// Solange die Konfiguration die entfallene Isolationsstufe nennt (GitHub
/// #297), kein Angebot: Der Start lehnt gleich mit `SANDBOX_057` ab, und eine
/// Stufe wählt hier niemand.
pub(crate) fn offer_for(
    status: &v1::OnboardingStatus,
    current: &BTreeMap<String, String>,
    agent: &str,
) -> Option<Offer> {
    if status.removed_level.is_some() {
        return None;
    }
    let entry = status.agents.iter().find(|entry| entry.agent == agent)?;
    let today = current.get(agent).map_or(HOST, String::as_str);
    let source = if plan::in_depot(entry) {
        today
    } else if plan::on_host(entry) && today != DEPOT {
        HOST
    } else if entry.presence == v1::OnboardingPresence::Unspecified as i32 {
        return None;
    } else if plan::depot_possible(entry) {
        DEPOT
    } else {
        // Nicht installierbar: Der Start nennt den Befund wie bisher.
        return None;
    };
    let planned = plan::plan(
        status,
        current,
        &[AgentChoice {
            agent: agent.to_owned(),
            source: source.to_owned(),
        }],
    );
    let install = planned.installs.iter().any(|id| id == agent);
    let flow =
        v1::AgentLoginFlow::try_from(entry.login_flow).unwrap_or(v1::AgentLoginFlow::Unspecified);
    let sign_in = (source == DEPOT
        && !plan::needs_no_sign_in(entry)
        && matches!(
            flow,
            v1::AgentLoginFlow::ApiKey
                | v1::AgentLoginFlow::PastedCode
                | v1::AgentLoginFlow::DeviceCode
        ))
    .then_some(flow);
    if !install && sign_in.is_none() {
        return None;
    }
    Some(Offer {
        agent: agent.to_owned(),
        name: crate::render::plain(&entry.display_name),
        source: planned.sources.first().map(|choice| choice.source.clone()),
        install,
        sign_in,
        finish: status.finished.is_none().then(|| plan::today(status)),
        again: format!("humanitl {agent}"),
    })
}

/// Bietet an, was dem Agenten fehlt, und tut es nach einem Ja.
///
/// `Ok(None)`: Der Start geht weiter, ob etwas fehlte, angeboten oder
/// abgelehnt wurde. `Ok(Some(code))`: Ein Signal oder `Ctrl+C` an einer
/// Frage hat den Befehl beendet; nichts startet.
///
/// Ohne Terminal, mit `--json`, ohne Dienst, mit einem Dienst vor 1.70 oder
/// ohne Antwort binnen [`OFFER_WAIT`]: keine Frage, keine Anfrage, die etwas
/// schreibt, und der Start läuft wie vorher. Nur die überschrittene Frist
/// sagt das in einer Zeile (nicht mit `-q`).
///
/// # Errors
///
/// Der Befund einer Installation, Anmeldung, Quelle oder von `finish`, die
/// scheiterte, mit `again` (dem Aufruf mit seinen Schaltern) als nächstem
/// Versuch.
pub(crate) async fn prepare(
    ctx: &Context,
    agent: &str,
    again: &str,
) -> Result<Option<u8>, Failure> {
    if ctx.render.is_json() || !crate::tui::available() || !std::io::stderr().is_terminal() {
        return Ok(None);
    }
    let asked = tokio::time::timeout(OFFER_WAIT, async {
        let mut client = ctx.connect().await.ok()?;
        setup::require_onboarding(&mut client).await.ok()?;
        let mut status = setup::onboarding(&mut client, setup::status_op(None))
            .await
            .ok()?;
        // Vor der ersten Einrichtung misst der Dienst die Agenten an der
        // empfohlenen Stufe; `finish` kommt hier aber mit der von heute, und
        // an ihr muss die Installation in Isolation gehen.
        if status.finished.is_none() {
            let today = Some(plan::today(&status));
            status = setup::onboarding(&mut client, setup::status_op(today))
                .await
                .ok()?;
        }
        let current = setup::current_sources(&mut client).await;
        Some((client, offer_for(&status, &current, agent)))
    })
    .await;
    let asked = match asked {
        Ok(asked) => asked,
        Err(_elapsed) => {
            // Der Start geht weiter wie vorher; nur die Prüfung fehlt.
            ctx.render.note(&format!(
                "[humanitl] the check whether {agent} is installed and signed in took too long; \
                 humanitl setup does it"
            ));
            None
        }
    };
    let Some((mut client, Some(mut offer))) = asked else {
        return Ok(None);
    };
    again.clone_into(&mut offer.again);
    let answer = setup::ask_yes_no(&offer.question()).await;
    // Was bis zur Antwort getippt wurde, geht nicht an den Agenten, bei
    // Ja wie bei Nein.
    crate::cmd::go::first_start::flush_input();
    let Some(yes) = answer else {
        // Kein Terminal mehr hinter `stdin`: wie ein Nein.
        return Ok(None);
    };
    if !yes {
        crate::render::to_stderr(format_args!("{}\n", offer.later()));
        return Ok(None);
    }
    if let Some(code) = Box::pin(carry_out(ctx, &mut client, &offer)).await? {
        return Ok(Some(code));
    }
    // Was während Anmeldung und Installation getippt wurde, ebenso.
    crate::cmd::go::first_start::flush_input();
    Ok(None)
}

/// Quelle, Installation, Anmeldung und `finish`, der Reihe nach.
async fn carry_out(
    ctx: &Context,
    client: &mut Client,
    offer: &Offer,
) -> Result<Option<u8>, Failure> {
    let failed = |found: Diagnostic| retry(found, &offer.again);
    if let Some(source) = &offer.source {
        client
            .agents(v1::AgentsRequest {
                op: Some(v1::agents_request::Op::SetSource(
                    v1::agents_request::SetSource {
                        agent: offer.agent.clone(),
                        source: source.clone(),
                    },
                )),
            })
            .await
            .map_err(|status| failed(status_diagnostic(&status, "Agents")))?;
    }
    if offer.install {
        install(ctx, offer).await.map_err(failed)?;
    }
    if let Some(flow) = offer.sign_in {
        match sign_in(ctx, client, &offer.agent, flow).await {
            Ok(None) => {}
            Ok(Some(code)) => return Ok(Some(code)),
            Err(found) => return Err(failed(found)),
        }
    }
    if let Some(level) = offer.finish {
        let done = setup::onboarding(client, crate::tui::setup::plan::finish_op(level, false))
            .await
            .map_err(|failure| failed(failure.diagnostic))?;
        let level = done.finished.as_ref().map_or_else(
            || setup::level_name(plan::wire(level)),
            |at| setup::level_name(at.level),
        );
        ctx.render.note(&format!(
            "[humanitl] Humanitl is set up with the isolation level {level}; more agents and \
             levels: humanitl setup"
        ));
    }
    Ok(None)
}

/// Installiert den Agenten in Isolation und wartet auf das Ergebnis.
async fn install(ctx: &Context, offer: &Offer) -> Result<(), Diagnostic> {
    ctx.render.note(&format!(
        "[humanitl] installing {} in isolation…",
        offer.name
    ));
    let run = crate::cmd::agents::install_and_wait(ctx, &offer.agent, setup::POLL)
        .await
        .map_err(|failure| failure.diagnostic)?;
    if run.state == plan::DONE {
        ctx.render.note(&format!(
            "[humanitl] {} is installed in isolation, version {}",
            offer.name, run.version
        ));
        return Ok(());
    }
    Err(run
        .diagnostics
        .iter()
        .find_map(from_proto)
        .unwrap_or_else(|| {
            Diagnostic::builder(codes::AGENT_011, Severity::Error)
                .why(format!(
                    "the install of {} ended without a result; nothing was taken over",
                    offer.agent
                ))
                .build()
        }))
}

/// Die Anmeldung auf dem Weg, den der Agent erklärt. `Ok(Some(code))`,
/// wenn ein Signal oder `Ctrl+C` sie beendete.
async fn sign_in(
    ctx: &Context,
    client: &mut Client,
    agent: &str,
    flow: v1::AgentLoginFlow,
) -> Result<Option<u8>, Diagnostic> {
    if flow == v1::AgentLoginFlow::ApiKey {
        return store_key(ctx, client, agent).await;
    }
    match crate::cmd::agents::login_attended(ctx, agent).await {
        Ok(EXIT_OK) => setup::signed_in_now(client, agent).await.map(|()| None),
        Ok(code) if code > 128 => Ok(Some(code)),
        Ok(_) => Err(setup::not_signed_in(agent)),
        Err(failure) => Err(failure.diagnostic),
    }
}

/// Liest den Zugangsschlüssel verdeckt und speichert ihn über `LlmKey` mit
/// `agent`, wie `humanitl agents key set`. Der Schlüssel erscheint nie im
/// Terminal und steht nur in einem Puffer, der beim Verwerfen genullt wird.
///
/// Was der Dienst dazu sagt, etwa dass der Schlüssel in einer Datei statt im
/// Schlüsselbund liegt, steht danach im Terminal (GitHub #334).
async fn store_key(
    ctx: &Context,
    client: &mut Client,
    agent: &str,
) -> Result<Option<u8>, Diagnostic> {
    let Some(typed) =
        crate::cmd::llm::read_key_interruptible(&crate::cmd::agents::AGENT_KEY).await?
    else {
        return Ok(Some(crate::cmd::llm::EXIT_INTERRUPTED));
    };
    let mut typed = Zeroizing::new(typed);
    let end = typed.trim_end().len();
    typed.truncate(end);
    let start = typed.len() - typed.trim_start().len();
    typed.drain(..start);
    if typed.is_empty() {
        return Err(Diagnostic::builder(codes::CONFIG_020, Severity::Error)
            .why(format!(
                "no access key was entered, so {agent} is not signed in and nothing started"
            ))
            .build());
    }
    crate::cmd::llm::keyring_may_ask(ctx);
    let stored = crate::cmd::agents::store_agent_key(client, agent, std::mem::take(&mut *typed))
        .await
        .map_err(|failure| failure.diagnostic)?;
    for found in answered(&stored)? {
        ctx.render
            .note(crate::render::diagnostic_block(&found).trim_end());
    }
    Ok(None)
}

/// Was die Antwort auf das Ablegen dazu sagt, oder der Grund, aus dem kein
/// Schlüssel liegt.
fn answered(stored: &v1::LlmKeyStatus) -> Result<Vec<Diagnostic>, Diagnostic> {
    if crate::tui::keyring::stored_now(stored) {
        return Ok(stored.diagnostics.iter().filter_map(from_proto).collect());
    }
    Err(stored
        .diagnostics
        .iter()
        .find_map(from_proto)
        .unwrap_or_else(|| {
            Diagnostic::builder(codes::CONFIG_020, Severity::Error)
                .why("the background service did not store the key".to_owned())
                .build()
        }))
}

/// Ein Fehlschlag auf dem Weg: der Grund des Befunds, `again` als nächster
/// Versuch, und nichts startet.
fn retry(mut found: Diagnostic, again: &str) -> Failure {
    found.fix = Some(FixAction::CopyCommand(again.to_owned()));
    if found.severity < Severity::Error {
        found.severity = Severity::Error;
    }
    Failure::with_exit(found, EXIT_USER)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn agent(
        presence: v1::OnboardingPresence,
        flow: v1::AgentLoginFlow,
        signed_in: bool,
    ) -> v1::OnboardingAgent {
        v1::OnboardingAgent {
            agent: "x".to_owned(),
            display_name: "X Agent".to_owned(),
            presence: presence as i32,
            login_flow: flow as i32,
            signed_in,
            ..v1::OnboardingAgent::default()
        }
    }

    fn status(entry: v1::OnboardingAgent, finished: bool) -> v1::OnboardingStatus {
        v1::OnboardingStatus {
            agents: vec![entry],
            finished: finished.then(|| v1::OnboardingFinished {
                at: "2026-12-18T00:00:00Z".to_owned(),
                level: v1::IsolationLevel::Namespaces as i32,
            }),
            ..v1::OnboardingStatus::default()
        }
    }

    /// Schwieg der Schlüsselbund erst beim Nachlesen, ist der Schlüssel
    /// abgelegt, und der Befund steht als Hinweis da (GitHub #334).
    ///
    /// Mutationsbeweis: `stored_now` nur mit `set` macht daraus einen Fehler.
    #[test]
    fn a_keyring_silent_after_the_store_is_no_failure() {
        let answer = |code: &str| v1::LlmKeyStatus {
            key_ref: "secret-service:humanitl/llm".to_owned(),
            diagnostics: vec![v1::Diagnostic {
                code: code.to_owned(),
                severity: v1::Severity::Error as i32,
                why: "said".to_owned(),
                ..v1::Diagnostic::default()
            }],
            ..v1::LlmKeyStatus::default()
        };
        let notes = answered(&answer("CONFIG_030")).expect("stored");
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].code, codes::CONFIG_030);
        let refused = answered(&answer("CONFIG_020")).unwrap_err();
        assert_eq!(refused.code, codes::CONFIG_020);
    }

    fn sources(source: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("x".to_owned(), source.to_owned())])
    }

    /// Ein Agent, der nirgends liegt, auf einem Rechner, dessen Einrichtung
    /// nie lief: Quelle `depot`, Installation, Anmeldung mit Schlüssel und
    /// `finish` mit der Stufe von heute.
    #[test]
    fn a_missing_agent_on_a_fresh_machine_gets_everything() {
        use v1::{AgentLoginFlow as F, OnboardingPresence as P};
        let fresh = status(agent(P::None, F::ApiKey, false), false);
        let offer = offer_for(&fresh, &sources(HOST), "x").expect("an offer");
        assert_eq!(offer.source.as_deref(), Some(DEPOT));
        assert!(offer.install);
        assert_eq!(offer.sign_in, Some(F::ApiKey));
        assert_eq!(offer.finish, Some(plan::today(&fresh)));
        assert_eq!(
            offer.question(),
            "X Agent is not set up yet. Install and sign in now? [Y/n] "
        );
        assert!(
            offer.later().ends_with("humanitl setup"),
            "{}",
            offer.later()
        );
    }

    /// GitHub #320: Nutzt der Agent den eingerichteten Modellserver oder
    /// einen hinterlegten Schlüssel, fehlt ihm vor dem Start keine Anmeldung;
    /// ohne beides schon.
    ///
    /// Mutationsbeweis: Fragt `offer_for` nur `signed_in`, kommt die Frage
    /// nach dem Schlüssel.
    #[test]
    fn an_agent_on_the_model_server_is_not_asked_for_a_sign_in() {
        use v1::{AgentLoginFlow as F, OnboardingPresence as P};
        for flow in [F::ApiKey, F::PastedCode, F::DeviceCode] {
            let mut entry = agent(P::Depot, flow, false);
            assert!(
                offer_for(&status(entry.clone(), true), &sources(DEPOT), "x").is_some(),
                "{flow:?}"
            );
            let mut keyed = entry.clone();
            entry.uses_model_server = true;
            keyed.uses_stored_key = true;
            for entry in [entry, keyed] {
                assert_eq!(
                    offer_for(&status(entry, true), &sources(DEPOT), "x"),
                    None,
                    "{flow:?}"
                );
            }
        }
    }

    /// Mit der entfallenen Isolationsstufe in der Konfiguration kein Angebot:
    /// `finish` nähme sonst eine andere, ohne dass jemand sie gewählt hat.
    ///
    /// Mutationsbeweis: ohne die Prüfung auf `removed_level` bietet derselbe
    /// Stand Installation und `finish` an.
    #[test]
    fn the_removed_isolation_level_stops_the_offer() {
        use v1::{AgentLoginFlow as F, OnboardingPresence as P};
        let mut fresh = status(agent(P::None, F::ApiKey, false), false);
        assert!(offer_for(&fresh, &sources(HOST), "x").is_some());
        fresh.removed_level = Some(v1::Diagnostic {
            code: "SANDBOX_057".to_owned(),
            ..v1::Diagnostic::default()
        });
        assert_eq!(offer_for(&fresh, &sources(HOST), "x"), None);
    }

    /// Auf einem eingerichteten Rechner kein `finish`; ein Agent, der beim
    /// ersten Start selbst fragt, braucht keine Anmeldung vorher.
    #[test]
    fn a_set_up_machine_gets_no_finish() {
        use v1::{AgentLoginFlow as F, OnboardingPresence as P};
        let set_up = status(agent(P::None, F::TerminalPrompt, false), true);
        let offer = offer_for(&set_up, &sources(DEPOT), "x").expect("an offer");
        assert_eq!(offer.source, None, "the source is depot already");
        assert!(offer.install);
        assert_eq!(offer.sign_in, None);
        assert_eq!(offer.finish, None);
        assert_eq!(
            offer.question(),
            "X Agent is not installed yet. Install it now? [Y/n] "
        );
        assert!(offer.later().ends_with("humanitl agents install x"));
    }

    /// Nichts fehlt, oder nichts geht von hier: keine Frage, auch nicht auf
    /// einem Rechner, dessen Einrichtung nie lief.
    #[test]
    fn nothing_missing_means_no_offer() {
        use v1::{AgentLoginFlow as F, OnboardingPresence as P};
        // Auf dem Rechner, Quelle `host`: Er meldet sich selbst an.
        assert_eq!(
            offer_for(
                &status(agent(P::Host, F::ApiKey, false), false),
                &sources(HOST),
                "x"
            ),
            None
        );
        // In Isolation und angemeldet.
        assert_eq!(
            offer_for(
                &status(agent(P::Depot, F::ApiKey, true), false),
                &sources(DEPOT),
                "x"
            ),
            None
        );
        // In Isolation, Quelle `host`: die Wahl des Menschen bleibt.
        assert_eq!(
            offer_for(
                &status(agent(P::Depot, F::ApiKey, false), true),
                &sources(HOST),
                "x"
            ),
            None
        );
        // Nirgends, und in Isolation geht es hier nicht.
        let mut blocked = agent(P::None, F::ApiKey, false);
        blocked.isolation_unavailable = Some(v1::Diagnostic {
            code: "AGENT_023".to_owned(),
            ..v1::Diagnostic::default()
        });
        assert_eq!(
            offer_for(&status(blocked, false), &sources(HOST), "x"),
            None
        );
        // Ein Agent, den die Antwort nicht kennt.
        assert_eq!(
            offer_for(
                &status(agent(P::None, F::ApiKey, false), false),
                &sources(HOST),
                "y"
            ),
            None
        );
    }

    /// In Isolation, nicht angemeldet: nur die Anmeldung, je nach Weg.
    #[test]
    fn an_installed_agent_without_sign_in_gets_the_sign_in() {
        use v1::{AgentLoginFlow as F, OnboardingPresence as P};
        let offer = offer_for(
            &status(agent(P::Depot, F::PastedCode, false), true),
            &sources(DEPOT),
            "x",
        )
        .expect("an offer");
        assert!(!offer.install);
        assert_eq!(offer.sign_in, Some(F::PastedCode));
        assert_eq!(
            offer.question(),
            "X Agent is not signed in yet. Sign in now? [Y/n] "
        );
        assert!(offer.later().ends_with("humanitl agents login x"));
        // Quelle `depot`, aber auf dem Rechner gefunden: installieren.
        let offer = offer_for(
            &status(agent(P::Host, F::TerminalPrompt, false), true),
            &sources(DEPOT),
            "x",
        )
        .expect("an offer");
        assert!(offer.install);
        assert_eq!(offer.source, None);
    }

    /// Ein Fehlschlag behält seinen Grund und nennt den nächsten Versuch.
    #[test]
    fn a_failure_keeps_its_cause_and_names_the_retry() {
        let found = setup::not_signed_in("x");
        let failure = retry(found, "humanitl x");
        assert_eq!(failure.exit, EXIT_USER);
        assert_eq!(failure.diagnostic.severity, Severity::Error);
        assert_eq!(failure.diagnostic.why, "x is not signed in yet");
        assert_eq!(
            failure.diagnostic.fix,
            Some(FixAction::CopyCommand("humanitl x".to_owned()))
        );
    }
}
