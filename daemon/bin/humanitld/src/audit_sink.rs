//! Vom Ereignisstrom ins Audit-Log (HUM-050). Nur Verdrahtung.
//!
//! Der Sink hört denselben Ereignisstrom wie Oberfläche und Aufzeichnung und
//! schickt für jeden Vorgang, der ins Log gehört, einen Record an den
//! Schreiber. Was in einem Record steht, entscheiden die Konstruktoren in
//! `humanitl_audit::kinds`: Der Sink reicht ihnen die Typen des Kerns, und sie
//! nehmen sich heraus, was ins Log darf. Bodies, Header, der Pfad im Klartext
//! und die Notiz einer Blockierung kommen dort nie an.
//!
//! | Ereignis | Record |
//! |---|---|
//! | Start des Sinks | `session.started` |
//! | `Received`, dann `Analyzed` | `flow.received`, sobald die Funde feststehen, spätestens mit der Entscheidung |
//! | `Decided`, `TimedOut` | `flow.decided` mit `unresolved_findings` und `acknowledged` (HUM-160); bei einem Block des Daemons zusätzlich `flow.blocked_reason` |
//! | `Forwarded`, `ResponseHeaders`, `ResponseChunk`, `Recorded` | `flow.responded`; nach `decided_by: upstream` (HUM-512) ist sein `status` alles, was Humanitl von der Entscheidung des Proxys dahinter weiß |
//! | `Failed` | `flow.failed` mit dem Grund `upstream_*`, etwa `upstream_proxy_closed` hinter einem Entscheidungs-Proxy (HUM-565); ein `flow.responded` folgt dann nicht |
//! | `Intercept` | `intercept.paused` oder `intercept.resumed` mit dem Grund (HUM-407) |
//! | Rückstand am Rundfunk (`RecvError::Lagged`) | `audit.events_dropped` mit der Zahl der verlorenen Ereignisse (HUM-564) |
//! | Ende des Sinks | `session.ended` mit den Zahlen der Sitzung, darunter `failed`: die geschriebenen `flow.failed` (GitHub #145) |
//!
//! `daemon.started` und `daemon.stopped` schreibt `main`, `rule.*` und
//! `llm.discover` der gRPC-Dienst. Meldungen des Sandbox-Backends
//! (`FlowEvent::Sandbox`, HUM-477) schreibt nicht dieser Sink, sondern der
//! Kanal `sandbox_notices` in `main` direkt, bevor sie in den Strom gehen; hier
//! fielen sie mit einem Rückstand weg, und der Vermerk der Tür kommt je Start
//! nur einmal. Ihre Records sind `sandbox.door_capped` mit der Grenze,
//! höchstens einmal je Start der Sandbox, und `isolation.check` mit jeder
//! Garantie und ihrem Ergebnis ([`sandbox_record`]). Heute meldet nur die
//! Kernel-Stufe, deren Prüfung auch auf dem Host läuft; die Prüfung der
//! anderen Backends geht weiter nur an den Client, der gefragt hat. Ohne
//! Quelle im heutigen Code bleiben
//! `flow.forwarded` (das Ereignis nennt die festgenagelte Zieladresse nicht),
//! `config.changed` (es gibt kein `SetConfig`,
//! HUM-069), `pseudonym.created` und `finding.allowlisted` (weder Editor noch
//! Ausnahmeliste melden etwas, HUM-045 ff.) und `audit.verified` (die Prüfung
//! über RPC baut HUM-070).
//!
//! Verpasst der Sink Ereignisse, weil er hinter dem Rundfunk zurückbleibt,
//! fehlen sie im Log. Ungefähr dort, wo sie fehlen, steht dann
//! `audit.events_dropped` mit ihrer Zahl (HUM-564), sodass die Lücke in der
//! Kette selbst sichtbar ist;
//! `tracing` sagt es zusätzlich. Damit seine Tabelle nicht mit jedem
//! verlorenen `Recorded` wächst (HUM-556), schließt er bei jedem Rückstand die
//! Flows ab, von denen seit dem vorigen Rückstand kein Ereignis mehr kam
//! ([`Tally::lagged`]). Was in der Lücke stand, bleibt die dokumentierte Grenze
//! „nie geschriebene Ereignisse" (`docs/SECURITY.md`, Abschnitt 8).

use std::collections::HashMap;
use std::time::SystemTime;

use humanitl_audit::RecordKind;
use humanitl_audit::kinds::{
    AgentCredentialWriteback, AuditEventsDropped, CheckOutcome, DecisionKind, FlowBlockedReason,
    FlowDecided, FlowFailed, FlowReceived, FlowResponded, InterceptResumed, IsolationCheck,
    SandboxDoorCapped, SessionEnded, SessionStarted,
};
use humanitl_audit_log::AuditHandle;
use humanitl_core::{
    DecidedFindings, Decision, DecisionSource, FlowEvent, FlowId, InterceptChange, SandboxNotice,
    SessionId,
};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::{broadcast, oneshot};

/// Der laufende Sink einer Sitzung.
pub(crate) struct AuditSink {
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<SessionEnded>,
}

impl AuditSink {
    /// Schreibt `session.started` und hört ab jetzt den Strom `events`.
    ///
    /// `events` muss abonniert sein, bevor der erste Flow kommt; was vorher
    /// geschah, sieht ein Rundfunk-Empfänger nicht.
    pub(crate) fn start(
        audit: AuditHandle,
        session: SessionId,
        started: SessionStarted,
        events: broadcast::Receiver<FlowEvent>,
    ) -> Self {
        audit.record(Some(session), RecordKind::SessionStarted(started));
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(run(Tally::new(audit, session), events, stopped));
        Self { stop, task }
    }

    /// Nimmt, was schon im Strom liegt, schreibt `session.ended` und endet.
    pub(crate) async fn finish(self) -> SessionEnded {
        let _ = self.stop.send(());
        self.task.await.unwrap_or_default()
    }
}

async fn run(
    mut tally: Tally,
    mut events: broadcast::Receiver<FlowEvent>,
    mut stopped: oneshot::Receiver<()>,
) -> SessionEnded {
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(event) => tally.apply(&event),
                Err(RecvError::Lagged(n)) => tally.lagged(n),
                Err(RecvError::Closed) => break,
            },
            _ = &mut stopped => {
                loop {
                    match events.try_recv() {
                        Ok(event) => tally.apply(&event),
                        Err(TryRecvError::Lagged(n)) => tally.lagged(n),
                        Err(_) => break,
                    }
                }
                break;
            }
        }
    }
    tally.finish()
}

/// Was der Sink je Flow wissen muss, bis der Flow aufgezeichnet ist.
#[derive(Default)]
struct Pending {
    /// Der Record des Eintreffens, solange die Funde noch fehlen.
    received: Option<FlowReceived>,
    /// Wie zuletzt entschieden wurde, sobald entschieden ist.
    decided: Option<DecisionKind>,
    forwarded_at: Option<SystemTime>,
    status: Option<u16>,
    response_bytes: u64,
    /// Seit dem letzten Rückstand kam kein Ereignis dieses Flows. Ist das beim
    /// nächsten Rückstand noch so, schließt der Sink den Flow ab
    /// ([`Tally::lagged`]).
    stale: bool,
}

/// Übersetzt Ereignisse in Records und zählt die Sitzung mit.
pub(crate) struct Tally {
    audit: AuditHandle,
    session: SessionId,
    flows: HashMap<FlowId, Pending>,
    counts: SessionEnded,
}

impl Tally {
    pub(crate) fn new(audit: AuditHandle, session: SessionId) -> Self {
        Self {
            audit,
            session,
            flows: HashMap::new(),
            counts: SessionEnded::default(),
        }
    }

    fn record(&self, kind: RecordKind) {
        self.audit.record(Some(self.session), kind);
    }

    /// Schreibt den Record des Eintreffens, falls er noch aussteht.
    fn flush_received(&mut self, flow: FlowId) {
        let received = self
            .flows
            .get_mut(&flow)
            .and_then(|pending| pending.received.take());
        if let Some(received) = received {
            self.record(RecordKind::FlowReceived(received));
        }
    }

    pub(crate) fn apply(&mut self, event: &FlowEvent) {
        // Jedes Ereignis eines offenen Flows zeigt, dass sein Ende noch nicht
        // in einer Lücke verloren ist.
        if let Some(pending) = event.flow_id().and_then(|flow| self.flows.get_mut(&flow)) {
            pending.stale = false;
        }
        match event {
            FlowEvent::Received {
                flow_id, request, ..
            } => {
                self.counts.flows_total += 1;
                self.flows.insert(
                    *flow_id,
                    Pending {
                        received: Some(FlowReceived::new(*flow_id, request, &[])),
                        ..Pending::default()
                    },
                );
            }
            FlowEvent::Analyzed {
                flow_id, findings, ..
            } => {
                let received = self
                    .flows
                    .get_mut(flow_id)
                    .and_then(|pending| pending.received.take());
                if let Some(received) = received {
                    self.record(RecordKind::FlowReceived(received.with_findings(findings)));
                }
            }
            FlowEvent::Held { flow_id, .. } => {
                self.counts.held += 1;
                self.flush_received(*flow_id);
            }
            FlowEvent::Decided {
                flow_id,
                decision,
                source,
                findings,
                ..
            } => self.decided(*flow_id, decision, *source, findings),
            // Der Ablauf der Frist kommt als eigenes Ereignis, nicht als
            // `Decided` (`FlowState::on`, Übergang `Timeout`).
            FlowEvent::TimedOut { flow_id, .. } => {
                self.decided(
                    *flow_id,
                    &Decision::TimedOut,
                    DecisionSource::Timeout,
                    &DecidedFindings::default(),
                );
            }
            FlowEvent::Forwarded { flow_id, at } => {
                self.flows.entry(*flow_id).or_default().forwarded_at = Some(*at);
            }
            FlowEvent::ResponseHeaders {
                flow_id, status, ..
            } => {
                self.flows.entry(*flow_id).or_default().status = Some(*status);
            }
            FlowEvent::ResponseChunk { flow_id, len, .. } => {
                let pending = self.flows.entry(*flow_id).or_default();
                pending.response_bytes = pending.response_bytes.saturating_add(*len);
            }
            // Der Weg zum Ziel ist gescheitert (HUM-565). Der Record steht
            // sofort, nicht erst mit `Recorded`: Ging das `Recorded` in einer
            // Lücke verloren, bliebe der Flow sonst ohne Ergebnis. Auch ein
            // Flow, den die Tabelle nicht mehr kennt, bekommt ihn; die Id
            // reicht. Geht dagegen `Failed` selbst in einer Lücke verloren,
            // fehlt der Record: `Recorded` nennt nur den Flow, nicht, wie er
            // endete (`docs/THREAT-MODEL.md`, K-38).
            //
            // `session.ended` zählt genau diese Records (GitHub #145), also
            // was der Sink geschrieben hat, nicht was der Proxy gesehen hat:
            // Ein `Failed` in einer Lücke fehlt im Log und in der Zahl.
            FlowEvent::Failed { flow_id, error, .. } => {
                self.flush_received(*flow_id);
                self.record(RecordKind::FlowFailed(FlowFailed::of(*flow_id, *error)));
                self.counts.failed += 1;
            }
            FlowEvent::Recorded { flow_id, at } => self.recorded(*flow_id, *at),
            // Beginn und Ende der Pause des Abfangens (HUM-407).
            FlowEvent::Intercept { change, .. } => self.record(match change {
                InterceptChange::Paused => RecordKind::InterceptPaused,
                InterceptChange::Resumed(reason) => {
                    RecordKind::InterceptResumed(InterceptResumed { reason: *reason })
                }
            }),
            // Was das Sandbox-Backend meldet, schreibt der Kanal aus
            // `sandbox_notices` in `main` schon selbst ins Log, bevor es in
            // den Strom geht (HUM-477): Hier fiele es mit dem Rückstand weg.
            FlowEvent::Sandbox { .. }
            | FlowEvent::Lagged { .. }
            | FlowEvent::Diagnostic { .. }
            | FlowEvent::AgentAsk { .. } => {}
        }
    }

    fn decided(
        &mut self,
        flow: FlowId,
        decision: &Decision,
        source: DecisionSource,
        findings: &DecidedFindings,
    ) {
        self.flush_received(flow);
        let kind = DecisionKind::of(decision, source);
        let pending = self.flows.entry(flow).or_default();
        match pending.decided {
            None => {}
            // Das System nimmt eine Freigabe zurück, bevor etwas hinausging
            // (abgelehnter Edit, bestätigtes Geheimnis in der bearbeiteten
            // Fassung). Das ist eine zweite Entscheidung und kein Echo: Sie
            // steht als eigener `flow.decided` im Log, und die Sitzung zählt
            // den Flow danach als Block statt als Freigabe (HUM-160).
            Some(before) if is_retraction(before, decision, source) => {
                *counter(&mut self.counts, before) =
                    counter(&mut self.counts, before).saturating_sub(1);
            }
            // Jedes andere zweite Wort über denselben Flow zählt nicht noch
            // einmal, etwa `Decided(TimedOut)` nach `TimedOut`.
            Some(_) => return,
        }
        pending.decided = Some(kind);
        *counter(&mut self.counts, kind) += 1;
        // Mit der Spur der Funde (HUM-160): wie viele offen hinausgingen und
        // wie viele davon der Mensch bestätigt hat.
        self.record(RecordKind::FlowDecided(
            FlowDecided::new(flow, decision, source).with_findings(findings),
        ));
        if let Some(reason) = FlowBlockedReason::of(flow, decision, source) {
            self.record(RecordKind::FlowBlockedReason(reason));
        }
    }

    fn recorded(&mut self, flow: FlowId, at: SystemTime) {
        self.flush_received(flow);
        let Some(pending) = self.flows.remove(&flow) else {
            return;
        };
        let Some(status) = pending.status else {
            return;
        };
        let duration_ms = pending
            .forwarded_at
            .and_then(|forwarded| at.duration_since(forwarded).ok())
            .map_or(0, |took| {
                u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
            });
        self.record(RecordKind::FlowResponded(FlowResponded {
            flow: flow.to_string(),
            status,
            size: pending.response_bytes,
            duration_ms,
            // Der Proxy streamt jede Antwort durch, er hält keine an
            // (`docs/SECURITY.md` 10, Punkt 4). Ein gepufferter Weg entsteht
            // erst mit dem Rücktausch von Pseudonymen (HUM-079).
            streamed: true,
        }));
    }

    /// Der Sink ist hinter dem Rundfunk zurückgefallen und hat `n` Ereignisse
    /// verloren.
    ///
    /// Zuerst steht die Lücke im Log: `audit.events_dropped` mit `n` und der
    /// Zahl der offenen Flows (HUM-564), sobald der Sink den Rückstand
    /// bemerkt, also ungefähr dort, wo die verlorenen Ereignisse gestanden
    /// hätten. Ein `flow.received` eines schon vorher offenen Flows kann ihm
    /// folgen. Kein Flow, kein Host, kein Pfad: Welche Flows betroffen sind,
    /// sagt der Rundfunk nicht.
    ///
    /// Dann die Tabelle. Ein Flow, dessen `Recorded` verloren ging, bliebe
    /// sonst für immer in [`Tally::flows`], und seit der Warteschlange des
    /// Schreibers mit Gegendruck (HUM-556) fällt der Sink gerade bei langsamer
    /// Platte zurück. Statt alle offenen Flows abzuschließen, wie bis HUM-564,
    /// schließt der Sink nur die, von denen seit dem vorigen Rückstand kein
    /// Ereignis mehr kam; alle übrigen merkt er sich für den nächsten. Ein Flow,
    /// dessen Ende in der Lücke lag, hört nie wieder etwas und fällt deshalb
    /// spätestens beim nächsten Rückstand (oder mit dem Ende des Sinks). Ein
    /// Flow, der weiterläuft, behält Entscheidung, Status, Dauer und Bytes.
    ///
    /// Die Grenze der Tabelle: Zwischen zwei Rückständen kommen nur Flows
    /// dazu, deren `Received` der Sink las. Ein solcher Flow ist entweder in
    /// der Lage des Stroms noch nicht zu Ende (begrenzt durch die Grenzen des
    /// Proxys für Gleichzeitiges) oder sein Ende ging in der nächsten Lücke
    /// verloren; dann fällt er eine Lücke später. Mehr als die offenen Flows
    /// zweier Abschnitte hält die Tabelle also nie. Was sie dafür hergibt:
    /// Ein Flow ohne ein einziges Ereignis über zwei Rückstände hinweg gilt als
    /// verloren. Endet er danach doch, fehlt sein `flow.responded`
    /// (`docs/THREAT-MODEL.md`, K-38).
    fn lagged(&mut self, n: u64) {
        let open_flows = u64::try_from(self.flows.len()).unwrap_or(u64::MAX);
        tracing::warn!(
            dropped = n,
            open_flows,
            "the audit sink fell behind the event stream; the audit log records the gap as audit.events_dropped"
        );
        self.record(RecordKind::AuditEventsDropped(AuditEventsDropped {
            dropped: n,
            open_flows,
        }));
        let silent: Vec<FlowId> = self
            .flows
            .iter()
            .filter(|(_, pending)| pending.stale)
            .map(|(flow, _)| *flow)
            .collect();
        for flow in silent {
            // Ein ausstehendes `flow.received` wird noch geschrieben.
            self.flush_received(flow);
            self.flows.remove(&flow);
        }
        for pending in self.flows.values_mut() {
            pending.stale = true;
        }
    }

    /// Schreibt, was noch aussteht, und `session.ended`.
    pub(crate) fn finish(mut self) -> SessionEnded {
        let open: Vec<FlowId> = self.flows.keys().copied().collect();
        for flow in open {
            self.flush_received(flow);
        }
        self.record(RecordKind::SessionEnded(self.counts));
        self.counts
    }
}

/// Der Record zu einer Meldung des Sandbox-Backends (HUM-477).
pub(crate) fn sandbox_record(notice: &SandboxNotice) -> RecordKind {
    match notice {
        SandboxNotice::DoorCapped { cap } => {
            RecordKind::SandboxDoorCapped(SandboxDoorCapped { cap: *cap })
        }
        SandboxNotice::CredentialWriteback {
            agent,
            accepted,
            code,
            sha256_old,
            sha256_new,
        } => RecordKind::AgentCredentialWriteback(AgentCredentialWriteback {
            agent: agent.clone(),
            accepted: *accepted,
            code: code.clone(),
            sha256_old: sha256_old.clone(),
            sha256_new: sha256_new.clone(),
        }),
        SandboxNotice::IsolationChecked { results } => RecordKind::IsolationCheck(IsolationCheck {
            results: results
                .iter()
                .map(|result| CheckOutcome {
                    check: result.check.clone(),
                    passed: result.passed,
                })
                .collect(),
        }),
    }
}

/// Der Zähler der Sitzung, unter dem eine Entscheidung steht.
fn counter(counts: &mut SessionEnded, kind: DecisionKind) -> &mut u64 {
    match kind {
        DecisionKind::Allow => &mut counts.allowed,
        DecisionKind::AllowEdited => &mut counts.allowed_edited,
        DecisionKind::Block => &mut counts.blocked,
        DecisionKind::TimedOut => &mut counts.timed_out,
        DecisionKind::AutoAllow | DecisionKind::AutoBlock => &mut counts.auto_rule,
        DecisionKind::Passthrough => &mut counts.passthrough,
        DecisionKind::Paused => &mut counts.paused,
        DecisionKind::Forward => &mut counts.upstream,
    }
}

/// Wahr, wenn das System eine Freigabe zurücknimmt: auf eine Entscheidung,
/// die hinausließe, folgt ein Block durch `System`. Der Automat erlaubt genau
/// diesen zweiten Übergang (`FlowState::on`, `Decided(Allow|AllowEdited)` nach
/// `Decided(Block)`), und nur ihn.
fn is_retraction(before: DecisionKind, decision: &Decision, source: DecisionSource) -> bool {
    let let_out = matches!(
        before,
        DecisionKind::Allow
            | DecisionKind::AllowEdited
            | DecisionKind::AutoAllow
            | DecisionKind::Passthrough
            | DecisionKind::Paused
            | DecisionKind::Forward
    );
    let_out && matches!(decision, Decision::Block { .. }) && source == DecisionSource::System
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::time::{Duration, SystemTime};

    use humanitl_audit::{AuditKey, AuditRecord, KeyOrigin};
    use humanitl_audit_log::{AuditWriter, WriterOptions};
    use humanitl_core::{
        Authority, BlockReason, BodyRef, Decision, DecisionSource, Finding, FindingKind,
        FindingLocation, FlowEvent, FlowId, HostName, HttpRequest, Method, RuleId, Scheme,
        SessionId, Tier, UpstreamError,
    };

    use humanitl_audit::kinds::SessionStarted;

    use super::{AuditSink, Tally};

    fn started() -> SessionStarted {
        SessionStarted {
            profile: "default".to_owned(),
            agent: "opencode".to_owned(),
            work_dir_hash: "0".repeat(64),
            work_mode: "rw".to_owned(),
            llm_endpoint_host: None,
            sandbox_backend: None,
            argv_hash: None,
        }
    }

    fn log() -> (tempfile::TempDir, AuditWriter) {
        let dir = tempfile::tempdir().unwrap();
        let key = AuditKey::from_bytes([5; 32], KeyOrigin::File);
        let (writer, _) = AuditWriter::open(
            &dir.path().join("audit.jsonl"),
            &key,
            WriterOptions::default(),
            &[],
            None,
        )
        .unwrap();
        (dir, writer)
    }

    fn records(writer: AuditWriter) -> (String, Vec<AuditRecord>) {
        writer.handle().sync().unwrap();
        let text = std::fs::read_to_string(writer.path()).unwrap();
        drop(writer);
        let records = text
            .lines()
            .map(|line| AuditRecord::from_line(line.as_bytes()).unwrap())
            .collect();
        (text, records)
    }

    fn received(flow: FlowId, path: &str, body: &'static [u8]) -> FlowEvent {
        let mut request = HttpRequest::new(
            Method::POST,
            Scheme::Https,
            Authority::with_scheme(HostName::Dns("api.example.com".to_owned()), Scheme::Https),
            path.to_owned(),
        );
        request.body = BodyRef::from_bytes(bytes::Bytes::from_static(body));
        FlowEvent::Received {
            flow_id: flow,
            at: SystemTime::now(),
            request: Box::new(request),
        }
    }

    fn email() -> Finding {
        Finding {
            kind: FindingKind::Email,
            span: 9..26,
            location: FindingLocation::Body,
            tier: Tier::Regex,
            value_hash: [0; 32],
            display_prefix: "alice…".to_owned(),
        }
    }

    #[test]
    fn a_held_and_blocked_flow_becomes_received_and_decided_without_payload() {
        let (_dir, writer) = log();
        let mut tally = Tally::new(writer.handle(), SessionId::new());
        let flow = FlowId::new();
        tally.apply(&received(
            flow,
            "/submit?token=quux-geheim",
            b"{\"mail\":\"alice@example.org\"}",
        ));
        tally.apply(&FlowEvent::Analyzed {
            flow_id: flow,
            at: SystemTime::now(),
            findings: vec![email()],
        });
        tally.apply(&FlowEvent::Held {
            flow_id: flow,
            at: SystemTime::now(),
            deadline: std::time::Instant::now(),
            queue_bytes: 0,
            queue_count: 1,
        });
        tally.apply(&FlowEvent::Decided {
            flow_id: flow,
            at: SystemTime::now(),
            decision: Decision::Block {
                reason: BlockReason::User,
                note: Some("nicht ohne mich".to_owned()),
            },
            source: DecisionSource::User,
            findings: humanitl_core::DecidedFindings::default(),
        });
        tally.apply(&FlowEvent::Recorded {
            flow_id: flow,
            at: SystemTime::now(),
        });
        let counts = tally.finish();
        assert_eq!((counts.flows_total, counts.held, counts.blocked), (1, 1, 1));

        let (text, records) = records(writer);
        let kinds: Vec<&str> = records.iter().map(|r| r.body.kind.as_str()).collect();
        assert_eq!(kinds, ["flow.received", "flow.decided", "session.ended"]);
        assert_eq!(records[0].body.data["findings"], 1);
        assert_eq!(records[0].body.data["findings_kinds"][0], "email");
        assert_eq!(records[1].body.data["decision"], "block");
        for secret in [
            "alice@example.org",
            "quux-geheim",
            "/submit",
            "nicht ohne mich",
        ] {
            assert!(
                !text.contains(secret),
                "{secret} leaked into the log: {text}"
            );
        }
    }

    /// Eine Anfrage, die der Entscheidungs-Proxy entschied (HUM-512): im Log
    /// `decision: forward` und `decided_by: upstream`, dahinter der Status
    /// seiner Antwort, auch eine Ablehnung (`403`). Eine Freigabe eines
    /// Menschen oder einer Regel steht nirgends.
    #[test]
    fn a_flow_decided_upstream_is_audited_as_forward_with_the_status_of_the_proxy() {
        let (_dir, writer) = log();
        let mut tally = Tally::new(writer.handle(), SessionId::new());
        let flow = FlowId::new();
        tally.apply(&received(flow, "/x", b""));
        tally.apply(&FlowEvent::Analyzed {
            flow_id: flow,
            at: SystemTime::now(),
            findings: Vec::new(),
        });
        tally.apply(&FlowEvent::Decided {
            flow_id: flow,
            at: SystemTime::now(),
            decision: Decision::Allow,
            source: DecisionSource::Upstream,
            findings: humanitl_core::DecidedFindings::unresolved(0),
        });
        tally.apply(&FlowEvent::Forwarded {
            flow_id: flow,
            at: SystemTime::now(),
        });
        tally.apply(&FlowEvent::ResponseHeaders {
            flow_id: flow,
            at: SystemTime::now(),
            status: 403,
        });
        tally.apply(&FlowEvent::Recorded {
            flow_id: flow,
            at: SystemTime::now(),
        });
        let counts = tally.finish();
        assert_eq!(
            (
                counts.upstream,
                counts.allowed,
                counts.auto_rule,
                counts.held
            ),
            (1, 0, 0, 0)
        );

        let (_, records) = records(writer);
        let kinds: Vec<&str> = records.iter().map(|r| r.body.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "flow.received",
                "flow.decided",
                "flow.responded",
                "session.ended"
            ]
        );
        assert_eq!(records[1].body.data["decision"], "forward");
        assert_eq!(records[1].body.data["decided_by"], "upstream");
        assert_eq!(records[2].body.data["status"], 403);
        assert_eq!(records[3].body.data["upstream"], 1);
    }

    /// HUM-565: Ein Flow, den der Entscheidungs-Proxy dahinter ohne Antwort
    /// schließt, endet im Log nicht ohne Ergebnis. Die Folge der Ereignisse
    /// ist die, die der Proxy veröffentlicht
    /// (`crates/proxy/tests/decision_proxy_end_to_end.rs`): Weiterleitung an
    /// den Proxy, dann `Failed(ProxyClosed)`, dann `Recorded`. Über den
    /// echten Sink am Rundfunk, damit auch die Sitzung des Records geprüft
    /// ist: `flow.failed` steht unter ihr, mit Flow und
    /// `upstream_proxy_closed` und sonst nichts, und kein `flow.responded`
    /// erfindet eine Antwort.
    #[tokio::test]
    async fn a_flow_the_proxy_behind_closes_leaves_flow_failed_with_its_reason() {
        let (_dir, writer) = log();
        let session = SessionId::new();
        let (events, receiver) = tokio::sync::broadcast::channel(64);
        let sink = AuditSink::start(writer.handle(), session, started(), receiver);
        let flow = FlowId::new();
        let at = SystemTime::now();
        for event in [
            received(flow, "/v1/secret-path?token=geheim", b"{\"secret\":1}"),
            FlowEvent::Analyzed {
                flow_id: flow,
                at,
                findings: Vec::new(),
            },
            FlowEvent::Decided {
                flow_id: flow,
                at,
                decision: Decision::Allow,
                source: DecisionSource::Upstream,
                findings: humanitl_core::DecidedFindings::unresolved(0),
            },
            FlowEvent::Forwarded { flow_id: flow, at },
            FlowEvent::Failed {
                flow_id: flow,
                at,
                error: UpstreamError::ProxyClosed,
            },
            FlowEvent::Recorded { flow_id: flow, at },
        ] {
            events.send(event).unwrap();
        }
        let ended = sink.finish().await;
        assert_eq!((ended.flows_total, ended.upstream, ended.failed), (1, 1, 1));

        let (text, records) = records(writer);
        let kinds: Vec<&str> = records.iter().map(|r| r.body.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "session.started",
                "flow.received",
                "flow.decided",
                "flow.failed",
                "session.ended"
            ],
            "{text}"
        );
        let failed = &records[3].body;
        assert_eq!(failed.session, session.to_string());
        assert_eq!(failed.data["flow"], flow.to_string());
        assert_eq!(failed.data["reason"], "upstream_proxy_closed");
        assert_eq!(
            failed.data.as_object().unwrap().len(),
            2,
            "only flow and reason: {}",
            failed.data
        );
        assert!(!text.contains("secret"), "{text}");
        assert_eq!(records[4].body.data["failed"], 1);
    }

    /// GitHub #145: `session.ended` zählt die `flow.failed`, die der Sink
    /// geschrieben hat, nicht die Flows, die gescheitert sind. Zwei Flows
    /// scheitern; das `Failed` des ersten fällt in eine Lücke am Rundfunk.
    /// Im Log stehen danach `audit.events_dropped`, genau ein `flow.failed`
    /// (der zweite Flow) und `session.ended` mit `failed: 1`, und dass beide
    /// Flows ohne Antwort endeten (`Recorded` ohne Status), ändert daran
    /// nichts.
    ///
    /// Der Test braucht die Laufzeit `current_thread`, die Vorgabe von
    /// `#[tokio::test]`: Nur dort liest der Sink erst, wenn der Test wartet,
    /// und die Lücke fällt genau auf das erste `Failed`. Mit mehreren Fäden
    /// läse der Sink mit, und die Lücke läge irgendwo oder nirgends.
    #[tokio::test]
    async fn a_failure_lost_in_a_gap_is_not_counted_in_session_ended() {
        const CAPACITY: usize = 4;
        let (_dir, writer) = log();
        let (events, receiver) = tokio::sync::broadcast::channel(CAPACITY);
        let sink = AuditSink::start(writer.handle(), SessionId::new(), started(), receiver);
        let (lost, kept) = (FlowId::new(), FlowId::new());
        let at = SystemTime::now();
        for flow in [lost, kept] {
            events.send(received(flow, "/v1/x", b"")).unwrap();
            events
                .send(FlowEvent::Forwarded { flow_id: flow, at })
                .unwrap();
        }
        // Die Laufzeit dieses Tests hat einen Faden: Hier liest der Sink die
        // vier Ereignisse und kennt danach beide Flows.
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Sieben Ereignisse in einen Rundfunk für vier, bevor der Sink wieder
        // liest: Die drei ältesten gehen verloren, darunter das `Failed` des
        // ersten Flows.
        let burst = [
            FlowEvent::Failed {
                flow_id: lost,
                at,
                error: UpstreamError::Connect,
            },
            FlowEvent::Lagged { n: 1 },
            FlowEvent::Lagged { n: 2 },
            FlowEvent::Lagged { n: 3 },
            FlowEvent::Failed {
                flow_id: kept,
                at,
                error: UpstreamError::Dns,
            },
            FlowEvent::Recorded { flow_id: lost, at },
            FlowEvent::Recorded { flow_id: kept, at },
        ];
        for event in burst {
            events.send(event).unwrap();
        }
        let ended = sink.finish().await;
        assert_eq!((ended.flows_total, ended.failed), (2, 1));

        let (text, records) = records(writer);
        let of_kind = |kind: &str| -> Vec<&AuditRecord> {
            records.iter().filter(|r| r.body.kind == kind).collect()
        };
        let dropped = of_kind("audit.events_dropped");
        assert_eq!(dropped.len(), 1, "{text}");
        assert_eq!(dropped[0].body.data["dropped"], 3, "{text}");
        let failed = of_kind("flow.failed");
        assert_eq!(failed.len(), 1, "{text}");
        assert_eq!(failed[0].body.data["flow"], kept.to_string());
        let session_ended = of_kind("session.ended");
        assert_eq!(session_ended.len(), 1, "{text}");
        assert_eq!(session_ended[0].body.data["failed"], failed.len(), "{text}");
    }

    /// HUM-565: Scheitert ein Flow, bevor seine Funde feststehen, geht sein
    /// ausstehendes `flow.received` dem `flow.failed` voraus. Und ein `Failed`
    /// eines Flows, den die Tabelle nach einer Lücke nicht mehr kennt, steht
    /// trotzdem im Log, mit seinem Grund.
    #[test]
    fn a_failure_flushes_the_pending_arrival_and_needs_no_known_flow() {
        let (_dir, writer) = log();
        let mut tally = Tally::new(writer.handle(), SessionId::new());
        let flow = FlowId::new();
        tally.apply(&received(flow, "/x", b""));
        tally.apply(&FlowEvent::Failed {
            flow_id: flow,
            at: SystemTime::now(),
            error: UpstreamError::Connect,
        });
        tally.lagged(3);
        let unknown = FlowId::new();
        tally.apply(&FlowEvent::Failed {
            flow_id: unknown,
            at: SystemTime::now(),
            error: UpstreamError::Dns,
        });
        // Beide `flow.failed` stehen im Log, also zählt die Sitzung beide,
        // auch den Flow, den die Tabelle nicht mehr kannte (GitHub #145).
        assert_eq!(tally.finish().failed, 2);

        let (text, records) = records(writer);
        let kinds: Vec<&str> = records.iter().map(|r| r.body.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "flow.received",
                "flow.failed",
                "audit.events_dropped",
                "flow.failed",
                "session.ended"
            ],
            "{text}"
        );
        assert_eq!(records[0].body.data["flow"], flow.to_string());
        assert_eq!(records[1].body.data["flow"], flow.to_string());
        assert_eq!(records[1].body.data["reason"], "upstream_connect");
        assert_eq!(records[3].body.data["flow"], unknown.to_string());
        assert_eq!(records[3].body.data["reason"], "upstream_dns");
    }

    /// Beginn und Ende der Pause stehen im Log, dazwischen jede Anfrage, die
    /// sie durchließ, mit `decision: paused` und `decided_by: paused`
    /// (HUM-407).
    #[test]
    fn a_pause_is_audited_with_its_start_its_end_and_what_it_let_through() {
        let (_dir, writer) = log();
        let mut tally = Tally::new(writer.handle(), SessionId::new());
        let flow = FlowId::new();
        tally.apply(&FlowEvent::Intercept {
            at: SystemTime::now(),
            change: humanitl_core::InterceptChange::Paused,
            revision: 1,
        });
        tally.apply(&received(flow, "/x", b""));
        tally.apply(&FlowEvent::Analyzed {
            flow_id: flow,
            at: SystemTime::now(),
            findings: Vec::new(),
        });
        tally.apply(&FlowEvent::Decided {
            flow_id: flow,
            at: SystemTime::now(),
            decision: Decision::Allow,
            source: DecisionSource::Paused,
            findings: humanitl_core::DecidedFindings::unresolved(0),
        });
        tally.apply(&FlowEvent::Intercept {
            at: SystemTime::now(),
            change: humanitl_core::InterceptChange::Resumed(
                humanitl_core::ResumeReason::SessionStarted,
            ),
            revision: 2,
        });
        let counts = tally.finish();
        assert_eq!((counts.paused, counts.allowed), (1, 0));

        let (_, records) = records(writer);
        let kinds: Vec<&str> = records.iter().map(|r| r.body.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "intercept.paused",
                "flow.received",
                "flow.decided",
                "intercept.resumed",
                "session.ended"
            ]
        );
        assert_eq!(records[2].body.data["decision"], "paused");
        assert_eq!(records[2].body.data["decided_by"], "paused");
        assert_eq!(records[3].body.data["reason"], "session_started");
        assert_eq!(records[4].body.data["paused"], 1);
    }

    /// HUM-564: Ein Sink, der hinter den Rundfunk zurückfällt, hinterlässt
    /// die Lücke im Log. Zwanzig Ereignisse in einen Rundfunk für acht, bevor
    /// der Sink das erste liest: Zwölf gehen verloren, und genau ein
    /// `audit.events_dropped` nennt die Zwölf, zwischen `session.started` und
    /// den Records der acht, die ankamen, ohne einen Flow, Host oder Pfad.
    #[tokio::test]
    async fn a_forced_lag_leaves_exactly_one_record_with_the_number_of_lost_events() {
        const CAPACITY: usize = 8;
        const SENT: usize = 20;
        let (_dir, writer) = log();
        let (events, receiver) = tokio::sync::broadcast::channel(CAPACITY);
        let sink = AuditSink::start(writer.handle(), SessionId::new(), started(), receiver);
        // Die Laufzeit dieses Tests hat einen Faden: Der Sink liest erst, wenn
        // der Test wartet, also erst nach dem ganzen Schwall.
        for _ in 0..SENT {
            events
                .send(received(FlowId::new(), "/v1/secret-path", b""))
                .unwrap();
        }
        let ended = sink.finish().await;
        assert_eq!(ended.flows_total, u64::try_from(CAPACITY).unwrap());

        let (text, records) = records(writer);
        let dropped: Vec<&AuditRecord> = records
            .iter()
            .filter(|r| r.body.kind == "audit.events_dropped")
            .collect();
        assert_eq!(dropped.len(), 1, "{text}");
        let data = &dropped[0].body.data;
        assert_eq!(data["dropped"], u64::try_from(SENT - CAPACITY).unwrap());
        assert_eq!(data["open_flows"], 0);
        assert_eq!(
            data.as_object().unwrap().len(),
            2,
            "only the numbers: {data}"
        );
        let kinds: Vec<&str> = records.iter().map(|r| r.body.kind.as_str()).collect();
        assert_eq!(kinds[..2], ["session.started", "audit.events_dropped"]);
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| **kind == "flow.received")
                .count(),
            CAPACITY
        );
        assert!(!text.contains("secret-path"), "{text}");
    }

    /// HUM-556 und HUM-564: Ein Sink, der immer wieder hinter den Rundfunk
    /// zurückfällt und dabei das `Recorded` vieler Flows verliert, hält nie
    /// mehr als die offenen Flows zweier Abschnitte: Wer seit dem vorigen
    /// Rückstand nichts mehr hören ließ, fällt mit dem nächsten, nach dem noch
    /// ausstehenden `flow.received`. Ein Flow, der über alle Lücken hinweg
    /// weiterläuft, fällt dagegen nie und endet mit Status, Bytes und Dauer
    /// von vor der ersten Lücke. Jede Lücke steht als `audit.events_dropped`
    /// im Log.
    #[test]
    fn a_lagging_sink_closes_only_flows_it_no_longer_hears_from() {
        const ROUNDS: usize = 20;
        const FLOWS: usize = 50;
        let (_dir, writer) = log();
        let mut tally = Tally::new(writer.handle(), SessionId::new());
        let start = SystemTime::now();
        let live = FlowId::new();
        tally.apply(&received(live, "/v1/stream", b""));
        tally.apply(&FlowEvent::Forwarded {
            flow_id: live,
            at: start,
        });
        tally.apply(&FlowEvent::ResponseHeaders {
            flow_id: live,
            at: start,
            status: 200,
        });
        let mut largest = 0;
        for _ in 0..ROUNDS {
            for _ in 0..FLOWS {
                let flow = FlowId::new();
                tally.apply(&received(flow, "/v1/items", b""));
                tally.apply(&FlowEvent::Forwarded {
                    flow_id: flow,
                    at: start,
                });
            }
            // Der laufende Flow lässt in jedem Abschnitt von sich hören.
            tally.apply(&FlowEvent::ResponseChunk {
                flow_id: live,
                at: start,
                len: 3,
            });
            // Das `Recorded` der Flows dieses Abschnitts ging verloren.
            tally.lagged(u64::try_from(FLOWS).unwrap());
            largest = largest.max(tally.flows.len());
            assert!(tally.flows.contains_key(&live), "the running flow stays");
        }
        assert_eq!(
            largest,
            FLOWS + 1,
            "one section of silent flows and the running one"
        );
        tally.apply(&FlowEvent::Recorded {
            flow_id: live,
            at: start + Duration::from_millis(1_250),
        });
        tally.finish();

        let (_, records) = records(writer);
        let received = records
            .iter()
            .filter(|r| r.body.kind == "flow.received")
            .count();
        assert_eq!(received, ROUNDS * FLOWS + 1);
        let dropped: Vec<_> = records
            .iter()
            .filter(|r| r.body.kind == "audit.events_dropped")
            .collect();
        assert_eq!(dropped.len(), ROUNDS);
        assert_eq!(dropped[0].body.data["open_flows"], FLOWS + 1);
        assert_eq!(dropped[1].body.data["open_flows"], 2 * FLOWS + 1);
        let responded: Vec<_> = records
            .iter()
            .filter(|r| r.body.kind == "flow.responded")
            .collect();
        assert_eq!(responded.len(), 1);
        assert_eq!(responded[0].body.data["status"], 200);
        assert_eq!(responded[0].body.data["size"], 3 * ROUNDS);
        assert_eq!(responded[0].body.data["duration_ms"], 1_250);
    }

    #[test]
    fn a_forwarded_flow_gets_a_response_record_and_a_rule_is_counted() {
        let (_dir, writer) = log();
        let mut tally = Tally::new(writer.handle(), SessionId::new());
        let flow = FlowId::new();
        let start = SystemTime::now();
        tally.apply(&received(flow, "/v1/models", b""));
        tally.apply(&FlowEvent::Analyzed {
            flow_id: flow,
            at: start,
            findings: Vec::new(),
        });
        tally.apply(&FlowEvent::Decided {
            flow_id: flow,
            at: start,
            decision: Decision::Allow,
            source: DecisionSource::Rule(RuleId::new()),
            findings: humanitl_core::DecidedFindings::default(),
        });
        tally.apply(&FlowEvent::Forwarded {
            flow_id: flow,
            at: start,
        });
        tally.apply(&FlowEvent::ResponseHeaders {
            flow_id: flow,
            at: start,
            status: 200,
        });
        for len in [10, 5] {
            tally.apply(&FlowEvent::ResponseChunk {
                flow_id: flow,
                at: start,
                len,
            });
        }
        tally.apply(&FlowEvent::Recorded {
            flow_id: flow,
            at: start + Duration::from_millis(1_250),
        });
        let counts = tally.finish();
        assert_eq!(counts.auto_rule, 1);

        let (_, records) = records(writer);
        let responded = records
            .iter()
            .find(|r| r.body.kind == "flow.responded")
            .expect("a response record");
        assert_eq!(responded.body.data["status"], 200);
        assert_eq!(responded.body.data["size"], 15);
        assert_eq!(responded.body.data["duration_ms"], 1_250);
        let decided = records
            .iter()
            .find(|r| r.body.kind == "flow.decided")
            .unwrap();
        assert_eq!(decided.body.data["decision"], "auto_allow");
    }

    #[test]
    fn a_timeout_is_one_decision_and_a_block_of_the_daemon_names_its_reason() {
        let (_dir, writer) = log();
        let mut tally = Tally::new(writer.handle(), SessionId::new());
        let slow = FlowId::new();
        tally.apply(&received(slow, "/", b""));
        tally.apply(&FlowEvent::TimedOut {
            flow_id: slow,
            at: SystemTime::now(),
        });
        // Ein zweites Wort über denselben Flow zählt nicht noch einmal.
        tally.apply(&FlowEvent::Decided {
            flow_id: slow,
            at: SystemTime::now(),
            decision: Decision::TimedOut,
            source: DecisionSource::Timeout,
            findings: humanitl_core::DecidedFindings::default(),
        });
        let big = FlowId::new();
        tally.apply(&received(big, "/upload", b""));
        tally.apply(&FlowEvent::Decided {
            flow_id: big,
            at: SystemTime::now(),
            decision: Decision::Block {
                reason: BlockReason::BodyCap,
                note: None,
            },
            source: DecisionSource::System,
            findings: humanitl_core::DecidedFindings::default(),
        });
        // Der gewöhnliche Weg einer Frist: nur `TimedOut`, kein `Decided`.
        let lone = FlowId::new();
        tally.apply(&received(lone, "/wait", b""));
        tally.apply(&FlowEvent::TimedOut {
            flow_id: lone,
            at: SystemTime::now(),
        });
        let counts = tally.finish();
        assert_eq!(
            (counts.timed_out, counts.blocked, counts.flows_total),
            (2, 1, 3)
        );

        let (_, records) = records(writer);
        let kinds: Vec<&str> = records.iter().map(|r| r.body.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "flow.received",
                "flow.decided",
                "flow.received",
                "flow.decided",
                "flow.blocked_reason",
                "flow.received",
                "flow.decided",
                "session.ended"
            ]
        );
        assert_eq!(records[1].body.data["decided_by"], "timeout");
        assert_eq!(records[4].body.data["reason"], "body_cap");
        assert_eq!(records[6].body.data["decision"], "timed_out");
        assert_eq!(records[7].body.data["timed_out"], 2);
    }

    /// `flow.decided` trägt beide Zahlen (HUM-160): wie viele Funde offen
    /// hinausgingen und wie viele davon der Mensch bestätigt hat. Ein Block
    /// trägt keine, denn nichts ging hinaus; und welcher Fund es war, steht
    /// nie im Log.
    #[test]
    fn flow_decided_carries_unresolved_and_acknowledged() {
        let (_dir, writer) = log();
        let mut tally = Tally::new(writer.handle(), SessionId::new());
        let decisions = [
            (
                Decision::Allow,
                humanitl_core::DecidedFindings {
                    unresolved: Some(0),
                    acknowledged: vec![0],
                },
            ),
            (
                Decision::Allow,
                humanitl_core::DecidedFindings::unresolved(1),
            ),
            (block_by_user(), humanitl_core::DecidedFindings::default()),
        ];
        for (decision, findings) in decisions {
            let flow = FlowId::new();
            tally.apply(&received(flow, "/", b"alice@example.org"));
            tally.apply(&FlowEvent::Decided {
                flow_id: flow,
                at: SystemTime::now(),
                decision,
                source: DecisionSource::User,
                findings,
            });
        }
        let _ended = tally.finish();

        let (_, records) = records(writer);
        let decided: Vec<(Option<u64>, Option<u64>)> = records
            .iter()
            .filter(|r| r.body.kind == "flow.decided")
            .map(|r| {
                (
                    r.body.data["unresolved_findings"].as_u64(),
                    r.body.data["acknowledged"].as_u64(),
                )
            })
            .collect();
        assert_eq!(
            decided,
            vec![(Some(0), Some(1)), (Some(1), Some(0)), (None, None)],
            "sent anyway, sent over the hold, blocked"
        );
    }

    /// Nimmt das System eine bearbeitete Freigabe zurück, steht das im Log:
    /// ein zweiter `flow.decided` als Block durch `system` ohne Zahl der Funde,
    /// der Grund, und die Sitzung zählt den Flow als Block (HUM-160).
    #[test]
    fn a_revised_allow_is_audited_as_a_block() {
        let (_dir, writer) = log();
        let mut tally = Tally::new(writer.handle(), SessionId::new());
        let flow = FlowId::new();
        tally.apply(&received(flow, "/", b"alice@example.org"));
        let edited = HttpRequest::new(
            Method::POST,
            Scheme::Https,
            Authority::with_scheme(HostName::Dns("api.example.com".to_owned()), Scheme::Https),
            "/",
        );
        tally.apply(&FlowEvent::Decided {
            flow_id: flow,
            at: SystemTime::now(),
            decision: Decision::AllowEdited {
                request: Box::new(edited),
            },
            source: DecisionSource::User,
            findings: humanitl_core::DecidedFindings::unresolved(1),
        });
        tally.apply(&FlowEvent::Decided {
            flow_id: flow,
            at: SystemTime::now(),
            decision: Decision::Block {
                reason: BlockReason::Secret,
                note: None,
            },
            source: DecisionSource::System,
            findings: humanitl_core::DecidedFindings::default(),
        });
        let counts = tally.finish();
        assert_eq!(
            (counts.allowed_edited, counts.blocked),
            (0, 1),
            "nothing went out, so the session counts a block"
        );

        let (_, records) = records(writer);
        let decided: Vec<&AuditRecord> = records
            .iter()
            .filter(|r| r.body.kind == "flow.decided")
            .collect();
        assert_eq!(decided.len(), 2, "the retraction has its own record");
        assert_eq!(decided[1].body.data["decision"], "block");
        assert_eq!(decided[1].body.data["decided_by"], "system");
        assert!(decided[1].body.data["unresolved_findings"].is_null());
        let reason = records
            .iter()
            .find(|r| r.body.kind == "flow.blocked_reason")
            .expect("the reason of the retraction");
        assert_eq!(reason.body.data["reason"], "secret");
    }

    fn block_by_user() -> Decision {
        Decision::Block {
            reason: BlockReason::User,
            note: None,
        }
    }
}
