//! Was die Anfragen einer Sitzung ergaben (GitHub #144): wie viele Fristen
//! abliefen, was zuletzt nicht zugestellt wurde, und wohin die Durchreiche
//! zuletzt verband.
//!
//! Zwei Wege führen hierher. Der Fake behält jeden Flow und liest das
//! Ergebnis aus seinen Zeilen ([`Outcomes::from_flows`]). Der Daemon darf das
//! nicht: Seine Registry vergisst abgeschlossene Flows
//! (`limits.registry_max_finished_flows`), und eine abgelaufene Frist darf
//! nicht aus dem Status verschwinden, nur weil danach eine andere Anfrage
//! durchging. Er führt deshalb ein [`Ledger`], das jedes Ende einer Anfrage
//! zählt, sobald die Registry es fortschreibt. Die Zähler seit dem Ablösen
//! laufen ohne Grenze mit; nur die Liste der letzten Enden, aus der ein neuer
//! Abschnitt seinen Anfang nimmt, ist begrenzt ([`RECENT_MAX`]), und das
//! Ledger merkt sich höchstens [`SESSIONS_MAX`] Sitzungen.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use humanitl_core::why::{DecisionKind, FlowEnd, WhyOutcome, failure_of, outcome_of};
use humanitl_core::{BlockReason, Decision, FlowEvent, FlowId, RuleId, UpstreamError};

use super::snapshot::system_time;
use crate::v1;

/// So viele Enden je Sitzung behält [`Outcomes::recent`].
pub const RECENT_MAX: usize = 4096;

/// So viele offene Flows merkt sich das [`Ledger`] mit Sitzung und Host.
const OPEN_MAX: usize = 8192;

/// Eine Anfrage, die Humanitl nicht zugestellt hat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// Der Flow.
    pub flow_id: String,
    /// Sein Host.
    pub host: String,
    /// Wann sie endete.
    pub at: SystemTime,
    /// Wie.
    pub outcome: WhyOutcome,
    /// Der eigene Befund des Flows, wo es einen gibt.
    pub code: String,
}

/// Ein Ende, das als Fehlschlag zählt, für die Zahlen „seit dem Ablösen".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    /// Wann.
    pub at: SystemTime,
    /// Ob die Frist ablief.
    pub timed_out: bool,
}

/// Die Zähler des Abschnitts, seit das letzte Terminal ging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinceDetach {
    /// Wann der Abschnitt begann.
    pub at: SystemTime,
    /// Fristen, die seither abliefen.
    pub expired: u32,
    /// Andere Anfragen, die seither nicht zugestellt wurden.
    pub blocked: u32,
}

/// So viele Sitzungen merkt sich das [`Ledger`] höchstens; die am längsten
/// unberührte fällt zuerst.
pub const SESSIONS_MAX: usize = 32;

/// Was die Anfragen einer Sitzung ergaben.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcomes {
    /// Wie viele Fristen in der Sitzung abliefen.
    pub expired: u32,
    /// Wann die letzte ablief.
    pub last_expired_at: Option<SystemTime>,
    /// Die neueste Anfrage, die Humanitl nicht zugestellt hat.
    pub last_failure: Option<Failure>,
    /// Die letzten Fehlschläge, höchstens [`RECENT_MAX`].
    pub recent: Vec<Ended>,
    /// Host und Adresse, mit der die Durchreiche zuletzt verband.
    pub llm_peer: Option<(String, IpAddr)>,
    /// Die Zähler seit dem Ablösen, für den Beginn, nach dem gefragt wurde;
    /// sie zählen weiter, ohne von [`Outcomes::recent`] abzuhängen.
    pub since_detach: Option<SinceDetach>,
}

impl SinceDetach {
    fn count(&mut self, timed_out: bool) {
        if timed_out {
            self.expired = self.expired.saturating_add(1);
        } else {
            self.blocked = self.blocked.saturating_add(1);
        }
    }
}

impl Outcomes {
    /// Das Ergebnis aus den Zeilen aller Flows; für einen Dienst, der keinen
    /// vergisst (der Fake).
    #[must_use]
    pub fn from_flows(
        flows: &[v1::FlowSummary],
        session_id: &str,
        detached: Option<SystemTime>,
    ) -> Self {
        let mut outcomes = Self {
            since_detach: detached.map(|at| SinceDetach {
                at,
                expired: 0,
                blocked: 0,
            }),
            ..Self::default()
        };
        let mut ended: Vec<(SystemTime, &v1::FlowSummary, Option<WhyOutcome>, bool)> = flows
            .iter()
            .filter(|flow| flow.session_id == session_id)
            .filter_map(|flow| {
                let end = flow_end(flow);
                let failure = failure_of(&FlowEnd {
                    error: &flow.error,
                    ..end
                });
                let timed_out = end.decision == Some(DecisionKind::TimedOut)
                    || end.block_reason == Some(BlockReason::Timeout);
                (failure.is_some() || timed_out).then(|| (ended_at(flow), flow, failure, timed_out))
            })
            .collect();
        ended.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.flow_id.cmp(&b.1.flow_id)));
        for (at, flow, failure, timed_out) in ended {
            if let Some(since) = outcomes.since_detach.as_mut()
                && at >= since.at
            {
                since.count(timed_out);
            }
            if timed_out {
                outcomes.expired = outcomes.expired.saturating_add(1);
                outcomes.last_expired_at = Some(at);
            }
            let Some(outcome) = failure else { continue };
            outcomes.last_failure = Some(Failure {
                flow_id: flow.flow_id.clone(),
                host: flow
                    .authority
                    .as_ref()
                    .map(|authority| authority.host.clone())
                    .unwrap_or_default(),
                at,
                outcome,
                code: flow
                    .send_refusal
                    .as_ref()
                    .map(|diagnostic| diagnostic.code.clone())
                    .unwrap_or_default(),
            });
            outcomes.recent.push(Ended { at, timed_out });
        }
        let over = outcomes.recent.len().saturating_sub(RECENT_MAX);
        outcomes.recent.drain(..over);
        outcomes
    }
}

/// Wann ein Flow endete: Ankunft plus Dauer, ohne Dauer die Ankunft.
fn ended_at(flow: &v1::FlowSummary) -> SystemTime {
    let received = flow
        .received_at
        .as_ref()
        .map_or(SystemTime::UNIX_EPOCH, system_time);
    let took = flow.duration.as_ref().map_or(Duration::ZERO, |duration| {
        Duration::new(
            u64::try_from(duration.seconds).unwrap_or(0),
            u32::try_from(duration.nanos).unwrap_or(0),
        )
    });
    received.checked_add(took).unwrap_or(received)
}

/// Was die Zeile über das Ende eines Flows sagt, in den Worten von
/// [`humanitl_core::why`]; `error` setzt der Aufrufer.
fn flow_end(flow: &v1::FlowSummary) -> FlowEnd<'static> {
    let decision = match v1::DecisionKind::try_from(flow.decision) {
        Ok(v1::DecisionKind::Allow) => Some(DecisionKind::Allow),
        Ok(v1::DecisionKind::AllowEdited) => Some(DecisionKind::AllowEdited),
        Ok(v1::DecisionKind::Block) => Some(DecisionKind::Block),
        Ok(v1::DecisionKind::TimedOut) => Some(DecisionKind::TimedOut),
        _ => None,
    };
    let block_reason = match v1::BlockReason::try_from(flow.block_reason) {
        Ok(v1::BlockReason::User) => Some(BlockReason::User),
        Ok(v1::BlockReason::Rule) => Some(BlockReason::Rule(
            RuleId::parse(&flow.rule_id).unwrap_or_else(|_| RuleId::nil()),
        )),
        Ok(v1::BlockReason::Timeout) => Some(BlockReason::Timeout),
        Ok(v1::BlockReason::BodyCap) => Some(BlockReason::BodyCap),
        Ok(v1::BlockReason::AuthorityMismatch) => Some(BlockReason::AuthorityMismatch),
        Ok(v1::BlockReason::NoRoute) => Some(BlockReason::NoRoute),
        Ok(v1::BlockReason::HoldMemory) => Some(BlockReason::HoldMemory),
        Ok(v1::BlockReason::HoldMaxFlows) => Some(BlockReason::HoldMaxFlows),
        Ok(v1::BlockReason::ClientTimeout) => Some(BlockReason::ClientTimeout),
        Ok(v1::BlockReason::PrivateAddress) => Some(BlockReason::PrivateAddress),
        Ok(v1::BlockReason::Secret) => Some(BlockReason::Secret),
        Ok(v1::BlockReason::ClientAborted) => Some(BlockReason::ClientAborted),
        _ => None,
    };
    let upstream_error = match v1::UpstreamError::try_from(flow.upstream_error) {
        Ok(v1::UpstreamError::Dns) => Some(UpstreamError::Dns),
        Ok(v1::UpstreamError::Connect) => Some(UpstreamError::Connect),
        Ok(v1::UpstreamError::Tls) => Some(UpstreamError::Tls),
        // Die Adresse steht nicht in der Zeile; der Ausgang hängt nicht an
        // ihr.
        Ok(v1::UpstreamError::PrivateAddress) => Some(UpstreamError::PrivateAddress(
            std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
        )),
        Ok(v1::UpstreamError::Timeout) => Some(UpstreamError::Timeout),
        Ok(v1::UpstreamError::ProxyClosed) => Some(UpstreamError::ProxyClosed),
        _ => None,
    };
    let answered = matches!(
        v1::FlowState::try_from(flow.state),
        Ok(v1::FlowState::Responded | v1::FlowState::Recorded)
    ) && flow.status > 0;
    FlowEnd {
        decision,
        block_reason,
        upstream_error,
        error: "",
        status: answered.then(|| u16::try_from(flow.status).ok()).flatten(),
    }
}

/// Was die Registry über einen Flow weiß, wenn das [`Ledger`] fragt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlowFacts {
    /// Seine Sitzung.
    pub session_id: String,
    /// Sein Host.
    pub host: String,
    /// `flows.error` eines abgebrochenen Handschlags, sonst leer.
    pub error: String,
    /// Ob die Durchreiche ihn freigab.
    pub passthrough: bool,
    /// Die Adresse, mit der der Weg zum Ziel verband.
    pub peer: Option<IpAddr>,
    /// Der eigene Befund des Flows (`HOLD_004`), sonst leer.
    pub code: String,
}

/// Das Gedächtnis des Daemons über die Enden der Anfragen je Sitzung; siehe
/// Modulbeschreibung. Gefüttert wird es mit jedem Ereignis des Stroms
/// ([`Ledger::observe`]).
#[derive(Debug, Default)]
pub struct Ledger {
    state: Mutex<LedgerState>,
}

#[derive(Debug, Default)]
struct LedgerState {
    sessions: HashMap<String, Outcomes>,
    /// Wann jede Sitzung zuletzt berührt wurde, als laufende Zahl.
    touched: HashMap<String, u64>,
    clock: u64,
    /// Sitzung und Host der offenen Flows, aus `Received`: Endet einer, nachdem
    /// die Registry ihn schon vergaß, weiß das Ledger trotzdem, wohin er
    /// gehört.
    open: HashMap<FlowId, (String, String)>,
    order: VecDeque<FlowId>,
}

impl Ledger {
    /// Ein leeres Gedächtnis.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Nimmt ein Ereignis auf. `lookup` fragt die Registry nach dem Flow;
    /// sie darf ihn vergessen haben.
    pub fn observe(&self, event: &FlowEvent, lookup: &dyn Fn(FlowId) -> Option<FlowFacts>) {
        if !Self::wants(event) {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            FlowEvent::Received { flow_id, .. } => {
                if let Some(facts) = lookup(*flow_id) {
                    state.remember(*flow_id, facts.session_id, facts.host);
                }
            }
            FlowEvent::TimedOut { flow_id, at } => {
                let facts = lookup(*flow_id);
                if let Some((session, host)) = state.who(*flow_id, facts.as_ref()) {
                    let outcomes = state.session(session);
                    outcomes.expired = outcomes.expired.saturating_add(1);
                    outcomes.last_expired_at = Some(*at);
                    record_failure(
                        outcomes,
                        *flow_id,
                        host,
                        *at,
                        WhyOutcome::DeadlinePassed,
                        facts.map(|facts| facts.code).unwrap_or_default(),
                        true,
                    );
                }
            }
            FlowEvent::Decided {
                flow_id,
                at,
                decision: Decision::Block { reason, .. },
                ..
            } => {
                let facts = lookup(*flow_id);
                let error = facts
                    .as_ref()
                    .map(|facts| facts.error.clone())
                    .unwrap_or_default();
                let outcome = failure_of(&FlowEnd {
                    decision: Some(DecisionKind::Block),
                    block_reason: Some(*reason),
                    error: &error,
                    ..FlowEnd::default()
                });
                if let (Some(outcome), Some((session, host))) =
                    (outcome, state.who(*flow_id, facts.as_ref()))
                {
                    let code = facts.map(|facts| facts.code).unwrap_or_default();
                    let outcomes = state.session(session);
                    record_failure(outcomes, *flow_id, host, *at, outcome, code, false);
                }
            }
            FlowEvent::Failed { flow_id, at, error } => {
                let facts = lookup(*flow_id);
                // Stand die Verbindung der Durchreiche, bevor sie scheiterte,
                // gilt ihre Adresse wie nach einer Antwort.
                if let Some(facts) = facts.as_ref()
                    && facts.passthrough
                    && let Some(peer) = facts.peer
                {
                    state.session(facts.session_id.clone()).llm_peer =
                        Some((facts.host.clone(), peer));
                }
                let outcome = outcome_of(&FlowEnd {
                    decision: Some(DecisionKind::Allow),
                    upstream_error: Some(*error),
                    ..FlowEnd::default()
                });
                if let (Some(outcome), Some((session, host))) =
                    (outcome, state.who(*flow_id, facts.as_ref()))
                {
                    let code = facts.map(|facts| facts.code).unwrap_or_default();
                    let outcomes = state.session(session);
                    record_failure(outcomes, *flow_id, host, *at, outcome, code, false);
                }
            }
            FlowEvent::ResponseHeaders { flow_id, .. } => {
                if let Some(facts) = lookup(*flow_id)
                    && facts.passthrough
                    && let Some(peer) = facts.peer
                {
                    state.session(facts.session_id).llm_peer = Some((facts.host, peer));
                }
            }
            FlowEvent::Recorded { flow_id, .. } => {
                state.open.remove(flow_id);
            }
            _ => {}
        }
    }

    /// Ob das Ledger dieses Ereignis braucht. Alles andere, etwa
    /// `ResponseChunk`, kommt gar nicht erst unter seine Sperre, und der
    /// Aufrufer baut dafür keine [`FlowFacts`].
    #[must_use]
    pub const fn wants(event: &FlowEvent) -> bool {
        matches!(
            event,
            FlowEvent::Received { .. }
                | FlowEvent::TimedOut { .. }
                | FlowEvent::Decided {
                    decision: Decision::Block { .. },
                    ..
                }
                | FlowEvent::Failed { .. }
                | FlowEvent::ResponseHeaders { .. }
                | FlowEvent::Recorded { .. }
        )
    }

    /// Was die Anfragen von `session_id` bisher ergaben, mit den Zählern
    /// des Abschnitts ohne Terminal seit `detached`.
    ///
    /// Beginnt mit `detached` ein neuer Abschnitt, fangen seine Zähler mit
    /// dem an, was die Liste der letzten Enden seither nennt (beim Ablösen
    /// selbst nichts), und zählen danach mit jedem Ende weiter, ohne Grenze.
    pub fn outcomes(&self, session_id: &str, detached: Option<SystemTime>) -> Outcomes {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        // Ohne Abschnitt ohne Terminal braucht eine unbekannte Sitzung keinen
        // Eintrag; mit ihm schon, damit die Zähler ab jetzt laufen.
        if detached.is_none() && !state.sessions.contains_key(session_id) {
            return Outcomes::default();
        }
        let outcomes = state.session(session_id.to_owned());
        match detached {
            None => outcomes.since_detach = None,
            Some(at) if outcomes.since_detach.is_none_or(|since| since.at != at) => {
                let mut since = SinceDetach {
                    at,
                    expired: 0,
                    blocked: 0,
                };
                for ended in outcomes.recent.iter().filter(|ended| ended.at >= at) {
                    since.count(ended.timed_out);
                }
                outcomes.since_detach = Some(since);
            }
            Some(_) => {}
        }
        outcomes.clone()
    }

    /// Gibt die Liste der letzten Enden jeder Sitzung frei, die nicht mehr
    /// läuft; Zähler, letzte nicht zugestellte Anfrage und Adresse bleiben,
    /// denn eine Sitzung, die wieder anläuft, nennt sie weiter.
    pub fn compact(&self, live: &[String]) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        for (session, outcomes) in &mut state.sessions {
            if !live.contains(session) {
                outcomes.recent = Vec::new();
                outcomes.since_detach = None;
            }
        }
    }
}

impl LedgerState {
    /// Das Ergebnis einer Sitzung, angelegt, wenn es fehlt. Hält die Zahl der
    /// Sitzungen bei [`SESSIONS_MAX`]: Die am längsten unberührte fällt.
    fn session(&mut self, session: String) -> &mut Outcomes {
        self.clock += 1;
        self.touched.insert(session.clone(), self.clock);
        while self.sessions.len() >= SESSIONS_MAX && !self.sessions.contains_key(&session) {
            let Some(oldest) = self
                .touched
                .iter()
                .filter(|(id, _)| **id != session)
                .min_by_key(|(_, at)| **at)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            self.touched.remove(&oldest);
            self.sessions.remove(&oldest);
        }
        self.sessions.entry(session).or_default()
    }

    fn remember(&mut self, flow: FlowId, session: String, host: String) {
        if self.open.insert(flow, (session, host)).is_none() {
            self.order.push_back(flow);
        }
        while self.order.len() > OPEN_MAX {
            if let Some(oldest) = self.order.pop_front() {
                self.open.remove(&oldest);
            }
        }
        // Die Reihenfolge behält keine Flows, die schon endeten.
        if self.order.len() > self.open.len().saturating_mul(2).max(64) {
            let open = &self.open;
            self.order.retain(|flow| open.contains_key(flow));
        }
    }

    /// Sitzung und Host eines Flows: aus `Received`, sonst aus der Registry.
    fn who(&self, flow: FlowId, facts: Option<&FlowFacts>) -> Option<(String, String)> {
        self.open
            .get(&flow)
            .cloned()
            .or_else(|| facts.map(|facts| (facts.session_id.clone(), facts.host.clone())))
    }
}

fn record_failure(
    outcomes: &mut Outcomes,
    flow: FlowId,
    host: String,
    at: SystemTime,
    outcome: WhyOutcome,
    code: String,
    timed_out: bool,
) {
    let newer = outcomes
        .last_failure
        .as_ref()
        .is_none_or(|last| last.at <= at);
    if newer {
        outcomes.last_failure = Some(Failure {
            flow_id: flow.to_string(),
            host,
            at,
            outcome,
            code,
        });
    }
    if let Some(since) = outcomes.since_detach.as_mut()
        && at >= since.at
    {
        since.count(timed_out);
    }
    outcomes.recent.push(Ended { at, timed_out });
    let over = outcomes.recent.len().saturating_sub(RECENT_MAX);
    outcomes.recent.drain(..over);
}

/// Die Uhrzeit der Frist jeder gehaltenen Anfrage, einmal festgelegt
/// (GitHub #144).
///
/// Die Warteschlange führt die Frist als `Instant`. Würde die Uhrzeit bei
/// jedem Bau neu aus „jetzt plus Rest" gerechnet, wackelte sie um die Zeit
/// des Baus, und jeder Countdown sähe wie eine Änderung aus. Hier steht sie
/// fest, solange die Frist dieselbe ist; eine verlängerte Frist bekommt eine
/// neue.
#[derive(Debug, Default)]
pub struct Deadlines {
    fixed: Mutex<HashMap<String, (std::time::Instant, SystemTime)>>,
}

impl Deadlines {
    /// Die Uhrzeit der Frist `deadline` des Flows `flow`.
    pub fn wall(&self, flow: &str, deadline: std::time::Instant) -> SystemTime {
        let mut fixed = self.fixed.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((instant, wall)) = fixed.get(flow)
            && *instant == deadline
        {
            return *wall;
        }
        let now = std::time::Instant::now();
        let wall = SystemTime::now();
        let wall = wall
            .checked_add(deadline.saturating_duration_since(now))
            .unwrap_or(wall);
        fixed.insert(flow.to_owned(), (deadline, wall));
        wall
    }

    /// Vergisst jede Frist außer denen von `held`.
    pub fn keep_only(&self, held: &[String]) {
        self.fixed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|flow, _| held.contains(flow));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::time::{Duration, SystemTime};

    use humanitl_core::{BlockReason, Decision, FlowEvent, FlowId};

    use super::{FlowFacts, Ledger, RECENT_MAX, SESSIONS_MAX};

    fn facts(session: &str) -> FlowFacts {
        FlowFacts {
            session_id: session.to_owned(),
            host: "blocked.example".to_owned(),
            ..FlowFacts::default()
        }
    }

    fn block(ledger: &Ledger, session: &str, at: SystemTime) {
        let flow = FlowId::new();
        let facts = facts(session);
        let lookup = move |_| Some(facts.clone());
        ledger.observe(
            &FlowEvent::Decided {
                flow_id: flow,
                at,
                decision: Decision::Block {
                    reason: BlockReason::User,
                    note: None,
                },
                source: humanitl_core::DecisionSource::User,
                findings: humanitl_core::DecidedFindings::default(),
            },
            &lookup,
        );
        ledger.observe(&FlowEvent::TimedOut { flow_id: flow, at }, &lookup);
    }

    /// GitHub #320: Eine Frage, die der Agent selbst zurückzog, ist kein
    /// Fehlschlag der Sitzung und überdeckt keinen; eine geblockte Anfrage
    /// und eine abgelaufene Frist zählen weiter.
    ///
    /// Mutationsbeweis: Zählt `failure_of` `ClientGaveUp` mit, steht der
    /// zurückgezogene Flow als letzter Fehlschlag da und der Test ist rot.
    #[test]
    fn a_question_the_agent_withdrew_is_no_failure_and_a_block_still_is() {
        let ledger = Ledger::new();
        let detached = SystemTime::now();
        ledger.outcomes("s", Some(detached));
        let at = detached + Duration::from_secs(1);
        let decided = |reason: BlockReason| {
            let facts = facts("s");
            ledger.observe(
                &FlowEvent::Decided {
                    flow_id: FlowId::new(),
                    at,
                    decision: Decision::Block { reason, note: None },
                    source: humanitl_core::DecisionSource::System,
                    findings: humanitl_core::DecidedFindings::default(),
                },
                &move |_| Some(facts.clone()),
            );
        };
        decided(BlockReason::ClientTimeout);
        let withdrawn = ledger.outcomes("s", Some(detached));
        assert_eq!(withdrawn.last_failure, None);
        assert_eq!(withdrawn.since_detach.map(|since| since.blocked), Some(0));

        decided(BlockReason::User);
        decided(BlockReason::ClientTimeout);
        let blocked = ledger.outcomes("s", Some(detached));
        assert_eq!(
            blocked.last_failure.map(|failure| failure.outcome),
            Some(humanitl_core::why::WhyOutcome::BlockedByPerson)
        );
        assert_eq!(blocked.since_detach.map(|since| since.blocked), Some(1));

        let facts = facts("s");
        ledger.observe(
            &FlowEvent::TimedOut {
                flow_id: FlowId::new(),
                at,
            },
            &move |_| Some(facts.clone()),
        );
        let passed = ledger.outcomes("s", Some(detached));
        assert_eq!(
            passed.last_failure.map(|failure| failure.outcome),
            Some(humanitl_core::why::WhyOutcome::DeadlinePassed)
        );
        assert_eq!(passed.expired, 1);
    }

    /// Mehr Fehlschläge, als die Liste der letzten Enden hält, während die
    /// Sitzung ohne Terminal läuft: Die Zähler seit dem Ablösen zählen alle.
    /// Mutationsbeweis: Wer sie bei jeder Frage aus der begrenzten Liste
    /// neu zählt, kommt nie über die Grenze und macht diesen Test rot.
    #[test]
    fn the_counts_since_detach_pass_the_cap_of_the_recent_list() {
        let ledger = Ledger::new();
        let detached = SystemTime::now();
        let before = ledger.outcomes("s", Some(detached));
        assert_eq!(before.since_detach.map(|since| since.blocked), Some(0));
        let many = RECENT_MAX + 500;
        for index in 0..many {
            block(
                &ledger,
                "s",
                detached + Duration::from_millis(index as u64 + 1),
            );
        }
        let since = ledger
            .outcomes("s", Some(detached))
            .since_detach
            .expect("the interval runs");
        assert_eq!(since.blocked as usize, many);
        assert_eq!(since.expired as usize, many);
        // Ein neuer Abschnitt beginnt bei null.
        let later = detached + Duration::from_secs(3600);
        let fresh = ledger.outcomes("s", Some(later)).since_detach.unwrap();
        assert_eq!((fresh.expired, fresh.blocked), (0, 0));
        // Mit einem Terminal gibt es keinen Abschnitt.
        assert_eq!(ledger.outcomes("s", None).since_detach, None);
    }

    /// Das Ledger merkt sich höchstens [`SESSIONS_MAX`] Sitzungen, und eine
    /// Sitzung, die nicht mehr läuft, gibt ihre Liste frei, behält aber ihre
    /// Zähler.
    #[test]
    fn memory_across_sessions_is_bounded() {
        let ledger = Ledger::new();
        let now = SystemTime::now();
        for index in 0..(SESSIONS_MAX + 8) {
            block(&ledger, &format!("s{index}"), now);
        }
        let kept = ledger.state.lock().unwrap().sessions.len();
        assert_eq!(kept, SESSIONS_MAX);
        assert_eq!(ledger.outcomes("s0", None).expired, 0, "the oldest fell");
        let last = format!("s{}", SESSIONS_MAX + 7);
        ledger.compact(&[]);
        let compacted = ledger.outcomes(&last, None);
        assert!(compacted.recent.is_empty());
        assert_eq!(compacted.expired, 1);
        assert!(compacted.last_failure.is_some());
    }

    /// Ein Ereignis, das das Ledger nicht braucht, fragt die Registry nicht.
    #[test]
    fn an_event_the_ledger_ignores_asks_nothing() {
        let ledger = Ledger::new();
        let chunk = FlowEvent::ResponseChunk {
            flow_id: FlowId::new(),
            at: SystemTime::now(),
            len: 10,
        };
        assert!(!Ledger::wants(&chunk));
        ledger.observe(&chunk, &|_| panic!("no lookup for a chunk"));
    }
}
