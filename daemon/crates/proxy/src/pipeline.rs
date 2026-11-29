//! Die Entscheidungsstufe: aus einem analysierten Flow wird eine
//! [`Decision`].
//!
//! Der Handler treibt den Zustandsautomaten (`docs/ARCHITECTURE.md` 3); die
//! Pipeline ist nur die Strategie, die entscheidet, was mit einem Flow im
//! Zustand [`FlowState::Analyzed`]
//! geschieht: halten und auf einen Menschen warten, oder sofort automatisch
//! entscheiden.
//!
//! Es gibt drei Strategien:
//!
//! - [`RulesPipeline`] wertet den Regelsatz aus (ADR-007, HUM-022) und
//!   entscheidet, was eine Regel entscheidet: `allow` und `block` sofort, mit
//!   [`DecisionSource::Rule`]. Alles andere — `ask`, `redact` und der Fall
//!   ohne passende Regel — reicht sie an die innere Strategie weiter. Sie ist
//!   der Normalfall im Daemon.
//! - [`AskPipeline`] hält jeden Flow über die [`HoldQueue`], bis jemand
//!   entscheidet oder die Frist abläuft. Während einer Pause des Abfangens
//!   (HUM-407, [`humanitl_core::InterceptPause`]) hält sie nicht, sondern lässt mit
//!   [`DecisionSource::Paused`] durch; die harte Sperre bleibt. Mit
//!   `hold.ask_mode = "upstream"` (ADR-0022, HUM-512) hält sie ebenfalls
//!   nicht, sondern reicht den Flow mit [`DecisionSource::Upstream`] an den
//!   Entscheidungs-Proxy hinter Humanitl weiter, der dort entscheidet; die
//!   harte Sperre bleibt auch hier, und was eine Regel `redact` trifft, hält
//!   sie weiter ([`FlowPipeline::decide_here`]).
//! - [`PassthroughPipeline`] lässt jeden Flow sofort durch
//!   ([`DecisionSource::Passthrough`]). Sie ist der Test-Hook, mit dem sich der
//!   Weiterleitungs-Pfad ohne Oberfläche prüfen lässt. Die echte Durchreiche
//!   zum Sprachmodell ist etwas anderes: Sie ist eine Regel, sie trifft genau
//!   einen Host, Port und Pfad, und sie liegt deshalb in [`RulesPipeline`]
//!   (HUM-039).
//!
//! Der Scan der Detektoren liegt davor, im Handler: Er steht in
//! `FlowEvent::Analyzed`, bevor eine Regel greift (`backlog/sprint-2.md`
//! HUM-023, Schritt 4).
//!
//! Trägt der Flow den Befund der harten Sperre
//! ([`Flow::send_refusal`], `hold.hard_block_checksum_secrets`), gibt keine
//! Strategie ihn frei: [`RulesPipeline`] macht aus einer Freigabe durch Regel
//! oder Durchreiche eine Sperre des Systems, [`PassthroughPipeline`] ebenso,
//! und [`AskPipeline`] hält ihn, wo die Warteschlange ein `Allow` zurückweist
//! (HUM-159).
//!
//! Den Eintrag in die [`FlowRegistry`](crate::registry::FlowRegistry) macht
//! der Handler, bevor er hierher kommt: Er allein kennt den Bericht des Scans
//! und trägt `findings_truncated` ein. Danach schreibt sich der Datensatz von
//! allein fort, weil jedes Ereignis durch [`HoldQueue::publish`] läuft: `Held`
//! mit der Frist, `Decided` oder `TimedOut` mit der Entscheidung, `Forwarded`,
//! `ResponseHeaders` und `Recorded` aus dem Handler.

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};

use async_trait::async_trait;
use humanitl_core::diagnostics::codes::LLM_005;
use humanitl_core::rule::Action;
use humanitl_core::{
    BlockReason, Decision, DecisionSource, Diagnostic, Flow, FlowEvent, FlowState, RuleId, Severity,
};
use humanitl_rules::{RequestKey, RuleSet, Verdict};

use crate::connect::requested_upgrade;
use crate::findings::hard_block_decision;
use crate::hold::HoldQueue;
use crate::llm_warnings::LlmWarningMemory;
use crate::session::SessionSettings;

pub use crate::connect::{ConnMeta, ConnectionContext};

/// Entscheidet über einen analysierten Flow.
///
/// Der Flow ist beim Aufruf in [`FlowState::Analyzed`];
/// beim Rückkehren in [`FlowState::Decided`].
/// Die Implementierung veröffentlicht das entscheidende Ereignis (`Held` und
/// dann `Decided` beziehungsweise `TimedOut`) selbst über die
/// [`HoldQueue`].
#[async_trait]
pub trait FlowPipeline: Send + Sync {
    /// Entscheidet und lässt den Flow in `Decided` zurück.
    async fn decide(&self, flow: &mut Flow, meta: &ConnMeta) -> Decision;

    /// Entscheidet in Humanitl, nie beim Entscheidungs-Proxy dahinter.
    ///
    /// Für eine Regel `redact` (HUM-512): Sie bittet einen Menschen hier, die
    /// Anfrage zu bearbeiten, und das kann der Proxy dahinter nicht. Die
    /// Vorgabe ist [`FlowPipeline::decide`]; nur [`AskPipeline`] kennt einen
    /// Unterschied.
    async fn decide_here(&self, flow: &mut Flow, meta: &ConnMeta) -> Decision {
        self.decide(flow, meta).await
    }

    /// Die Erlaubnis zu streamen, falls eine Regel mit `stream: true` diesen
    /// Flow trifft (HUM-057).
    ///
    /// Gefragt wird nur für eine Anfrage über `limits.hold_body_cap_bytes`,
    /// bevor der Handler sie blockt. Ohne Regelsatz gibt es keine solche
    /// Regel, deshalb ist die Vorgabe `None`: Eine Pipeline, die keine Regeln
    /// kennt, streamt nie.
    fn stream_grant(&self, _flow: &Flow) -> Option<StreamGrant> {
        None
    }

    /// Entscheidet über einen Flow, dem [`FlowPipeline::stream_grant`] das
    /// Streamen erlaubt hat, und zwar aus genau dieser Erlaubnis.
    ///
    /// Der Regelsatz wird dabei nicht noch einmal ausgewertet. Lädt ein
    /// anderer Task dazwischen einen neuen, entschiede sonst eine andere Regel
    /// über einen Rumpf, den die erste zum Streamen freigegeben hat, und ein
    /// ungeprüfter Rumpf ginge unter einer Entscheidung ohne `stream`
    /// hinaus. Die Vorgabe fragt [`FlowPipeline::decide`]; sie wird nie
    /// erreicht, weil ohne eigenes `stream_grant` keine Erlaubnis entsteht.
    async fn decide_streamed(
        &self,
        flow: &mut Flow,
        meta: &ConnMeta,
        _grant: StreamGrant,
    ) -> Decision {
        self.decide(flow, meta).await
    }
}

/// Die Erlaubnis zu streamen, aus einem einzigen Schnappschuss des
/// Regelsatzes (HUM-057).
///
/// Sie trägt alles, was die Entscheidung danach braucht: die Regel, ob sie
/// `ask` oder `allow` sagt, ob sie private Ziele öffnet und ob sie die
/// Durchreiche zum Sprachmodell ist. Entstehen kann sie nur in einer Pipeline
/// ([`FlowPipeline::stream_grant`]); die Felder sind nicht öffentlich.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamGrant {
    rule: RuleId,
    ask: bool,
    allow_private: bool,
    passthrough: bool,
}

impl StreamGrant {
    /// Die Regel, die das Streamen erlaubt und über den Flow entscheidet.
    #[must_use]
    pub const fn rule(&self) -> RuleId {
        self.rule
    }
}

/// Hält jeden Flow, bis ein Mensch entscheidet oder die Frist abläuft.
#[derive(Debug)]
pub struct AskPipeline {
    queue: Arc<HoldQueue>,
    /// Woher die Frist kommt.
    ///
    /// Eine feste Zahl wäre die Frist des Daemon-Starts und nicht die der
    /// Sitzung: `humanitl run --ask none` und `--profile llm-only` ändern sie,
    /// und sie ändern sie, nachdem der Proxy steht (HUM-067).
    deadline: Deadline,
}

/// Woher [`AskPipeline`] ihre Frist nimmt.
#[derive(Debug)]
enum Deadline {
    /// Eine feste Frist, für Tests und für Aufrufer ohne Sitzungszustand.
    Fixed(Duration),
    /// Die Frist der Sitzung, so wie sie gerade gilt.
    Session(Arc<SessionSettings>),
}

impl AskPipeline {
    /// Eine Pipeline, die über `queue` hält und `timeout` als feste Frist setzt.
    ///
    /// `timeout` ist `hold.timeout_secs`; `0` (oder `ask_mode = none`) blockt
    /// alles, weil die Frist sofort abläuft.
    #[must_use]
    pub const fn new(queue: Arc<HoldQueue>, timeout: Duration) -> Self {
        Self {
            queue,
            deadline: Deadline::Fixed(timeout),
        }
    }

    /// Eine Pipeline, deren Frist bei jedem Fluss aus den Sitzungs-
    /// Einstellungen kommt.
    ///
    /// Das ist der Weg im Daemon: `humanitl run` löst das Profil der Sitzung
    /// auf und schreibt Frage-Modus und Frist dorthin, lange nachdem diese
    /// Pipeline gebaut wurde.
    #[must_use]
    pub const fn with_settings(queue: Arc<HoldQueue>, settings: Arc<SessionSettings>) -> Self {
        Self {
            queue,
            deadline: Deadline::Session(settings),
        }
    }

    /// Ob die Pause des Abfangens gilt (HUM-407).
    ///
    /// Nur mit den Einstellungen einer Sitzung: Eine feste Frist hat keine
    /// Pause, die jemand setzen könnte.
    fn paused(&self) -> bool {
        match &self.deadline {
            Deadline::Fixed(_) => false,
            Deadline::Session(settings) => settings.pause().is_paused(),
        }
    }

    /// Ob eine Anfrage, die sonst wartete, an den Entscheidungs-Proxy geht
    /// (`hold.ask_mode = "upstream"`, HUM-512).
    ///
    /// Nur mit den Einstellungen einer Sitzung: Eine feste Frist kennt keinen
    /// Frage-Modus.
    fn forwards_upstream(&self) -> bool {
        match &self.deadline {
            Deadline::Fixed(_) => false,
            Deadline::Session(settings) => settings.forwards_upstream(),
        }
    }

    /// Die Frist, die für den nächsten Fluss gilt.
    fn timeout(&self) -> Duration {
        match &self.deadline {
            Deadline::Fixed(timeout) => *timeout,
            Deadline::Session(settings) => settings.hold_timeout(),
        }
    }
}

#[async_trait]
impl FlowPipeline for AskPipeline {
    /// Die Schritte aus HUM-016: Frist setzen und halten, warten, den Ausgang
    /// verbuchen, zurückgeben.
    ///
    /// `Received`, `Analyzed` und der Eintrag in die Registry sind schon
    /// geschehen (der Handler, HUM-023); der Datensatz beginnt deshalb im
    /// Zustand des übergebenen Flows. `Held` und `Decided` gehen durch die
    /// Warteschlange und damit durch [`HoldQueue::publish`], das die Registry
    /// mitführt; `Recorded` hängt der Handler an, nachdem die Block-Antwort
    /// steht.
    ///
    /// Mit `hold.ask_mode = "upstream"` wartet hier nichts: Der Flow geht mit
    /// [`DecisionSource::Upstream`] an den Entscheidungs-Proxy (HUM-512), vor
    /// der Pause, denn auch während einer Pause entscheidet dort jemand.
    /// Die letzte Sperre vor dem Senden gilt auch für diesen Weg: Trägt der
    /// Flow den Befund der harten Sperre, sperrt das System, und der Proxy
    /// sieht kein Byte davon.
    async fn decide(&self, flow: &mut Flow, meta: &ConnMeta) -> Decision {
        if self.forwards_upstream() {
            let (decision, source) = if flow.send_refusal.is_some() {
                (hard_block_decision(), DecisionSource::System)
            } else {
                (Decision::Allow, DecisionSource::Upstream)
            };
            return decide_now(&self.queue, flow, decision, source);
        }
        self.decide_here(flow, meta).await
    }

    /// Hält wie ohne Entscheidungs-Proxy: Pause, Frist null, sonst die
    /// Warteschlange.
    async fn decide_here(&self, flow: &mut Flow, _meta: &ConnMeta) -> Decision {
        let timeout = self.timeout();
        // Die Pause des Abfangens (HUM-407) lässt nur durch, was sonst auf
        // einen Menschen gewartet hätte. Ohne Frist (`ask_mode = none`,
        // `hold.timeout_secs = 0`) wartet nichts, die Anfrage liefe sofort ab;
        // dann bleibt es genau dabei, und aus der Vorgabe „ablehnen" wird
        // keine Vorgabe „durchlassen". Ein Geheimnis unter der harten Sperre
        // bleibt gesperrt wie ohne Pause; was eine Regel entschieden hat, ist
        // vorher schon entschieden.
        //
        // Gelesen wird die Pause einmal, hier. Eine Anfrage, die sie kurz vor
        // dem Einschalten las, steht deshalb womöglich nach
        // `intercept.resumed` mit `paused` im Audit: höchstens die Anfragen,
        // die in diesem Augenblick unterwegs waren, und so gewollt.
        if !timeout.is_zero() && self.paused() {
            let (decision, source) = if flow.send_refusal.is_some() {
                (hard_block_decision(), DecisionSource::System)
            } else {
                (Decision::Allow, DecisionSource::Paused)
            };
            return decide_now(&self.queue, flow, decision, source);
        }
        // Ohne Frist (`ask_mode = none`, `hold.timeout_secs = 0`) fragt
        // niemand, und ein Flow unter der harten Sperre endete sonst als
        // Ablauf: Der Agent bekäme keinen Satz, der sagt, warum, und im Audit
        // stünde `timeout` statt `secret` (HUM-159).
        if timeout.is_zero() && flow.send_refusal.is_some() {
            return decide_now(
                &self.queue,
                flow,
                hard_block_decision(),
                DecisionSource::System,
            );
        }
        let deadline = Instant::now()
            .checked_add(timeout)
            .unwrap_or_else(Instant::now);
        // Das Future aus `hold` leiht `flow` bis zur Entscheidung; im
        // Fehlerfall endet die Leihe mit dem `match`, deshalb die Trennung.
        let err = match self.queue.hold(flow, deadline) {
            Ok(held) => return held.await,
            Err(err) => err,
        };
        // Der Flow ist analysiert und die Id ist frisch; ein Fehler hier ist
        // ein Programmierfehler, kein Laufzeitzustand. Fail closed: blocken
        // statt durchlassen.
        tracing::error!(flow = %flow.id, %err, "could not hold flow; blocking");
        system_block(&self.queue, flow)
    }
}

/// Lässt jeden Flow sofort durch (Test-Hook, LLM-Passthrough-Platzhalter).
#[derive(Debug)]
pub struct PassthroughPipeline {
    queue: Arc<HoldQueue>,
}

impl PassthroughPipeline {
    /// Eine Pipeline, die jeden Flow ohne Warten erlaubt und das
    /// `Decided`-Ereignis über `queue` veröffentlicht.
    #[must_use]
    pub const fn new(queue: Arc<HoldQueue>) -> Self {
        Self { queue }
    }
}

#[async_trait]
impl FlowPipeline for PassthroughPipeline {
    async fn decide(&self, flow: &mut Flow, _meta: &ConnMeta) -> Decision {
        // Auch der Test-Hook lässt kein Geheimnis unter der harten Sperre
        // durch (HUM-159).
        let (decision, source) = if flow.send_refusal.is_some() {
            (hard_block_decision(), DecisionSource::System)
        } else {
            (Decision::Allow, DecisionSource::Passthrough)
        };
        decide_now(&self.queue, flow, decision, source)
    }
}

/// Entscheidet einen analysierten Flow sofort und veröffentlicht `Decided`.
///
/// Lehnt der Automat den Übergang ab, blockt das System (fail-closed).
fn decide_now(
    queue: &HoldQueue,
    flow: &mut Flow,
    decision: Decision,
    source: DecisionSource,
) -> Decision {
    match flow.apply(
        humanitl_core::TransitionInput::Decide {
            decision: decision.clone(),
            source,
        },
        SystemTime::now(),
    ) {
        Ok(event) => {
            queue.publish(event);
            decision
        }
        Err(err) => {
            tracing::error!(flow = %flow.id, %err, "immediate decision refused; blocking");
            system_block(queue, flow)
        }
    }
}

/// Blockt einen analysierten Flow durch das System (fail-closed).
fn system_block(queue: &HoldQueue, flow: &mut Flow) -> Decision {
    let decision = Decision::Block {
        reason: humanitl_core::BlockReason::NoRoute,
        note: None,
    };
    // Der Flow ist entweder noch `Analyzed` (Hold schlug fehl) — dann ist der
    // Übergang gültig — oder er ist es nicht; im zweiten Fall bleibt er, wie er
    // ist, und der Handler blockt trotzdem.
    if !matches!(flow.state, FlowState::Analyzed { .. }) {
        return decision;
    }
    if let Ok(event) = flow.apply(
        humanitl_core::TransitionInput::Decide {
            decision: decision.clone(),
            source: DecisionSource::System,
        },
        SystemTime::now(),
    ) {
        queue.publish(event);
    }
    decision
}

/// Wertet den Regelsatz aus und hält nur, was `ask` ergibt.
///
/// Die Reihenfolge des Proxy-Pfads steht in `backlog/sprint-2.md` HUM-023:
/// erst die Konsistenz von CONNECT-Ziel, SNI und Authority (im Handler, vor
/// jeder Regel), dann die Detektoren, dann diese Auswertung, dann der Hold.
/// Ausgewertet wird ausschließlich [`HttpRequest::authority`](humanitl_core::HttpRequest);
/// das CONNECT-Ziel allein sieht die Regel-Engine nie, sonst wäre ein Allow
/// für den Tunnel ein Allow für jeden Host darin.
///
/// Zuordnung von [`Verdict`] zu [`Decision`] (ADR-007):
///
/// | Verdict | Ergebnis |
/// | --- | --- |
/// | `Matched { Allow }` bei gesetztem [`Flow::send_refusal`] | `Decision::Block { BlockReason::Secret }`, Quelle [`DecisionSource::System`], `403` |
/// | `Matched { Allow }`, `passthrough_llm` | `Decision::Allow`, Quelle [`DecisionSource::Passthrough`], dazu `LLM_005` bei Funden |
/// | `Matched { Allow }` | `Decision::Allow`, Quelle [`DecisionSource::Rule`] |
/// | `Matched { Block }` | `Decision::Block { BlockReason::Rule }`, `403` |
/// | `Matched { Redact }` | der Hold in Humanitl ([`FlowPipeline::decide_here`]), auch mit `upstream`; der Pseudonymisierer kommt in HUM-079 |
/// | `Matched { Ask }`, `Default` | die innere Strategie, also der Hold, oder mit `hold.ask_mode = "upstream"` der Entscheidungs-Proxy ([`DecisionSource::Upstream`]) |
///
/// Trägt die treffende Regel `allow_private: true`, gilt das für **jede** der
/// vier Aktionen und nicht nur für `allow`: Das Recht öffnet das Ziel, es
/// entscheidet nichts. Erst dadurch lässt sich ein privates Ziel öffnen und
/// trotzdem jede Anfrage dorthin einem Menschen zeigen (`action: ask`), und
/// genau das schlägt
/// [`private_address_refused`](crate::handler::private_address_refused) vor
/// (HUM-102, `backlog/CONVENTIONS.md` 4.10). Für `block` bleibt es folgenlos:
/// Was geblockt wird, wird nicht verbunden.
pub struct RulesPipeline {
    queue: Arc<HoldQueue>,
    rules: Arc<RwLock<RuleSet>>,
    inner: Arc<dyn FlowPipeline>,
    /// Vor welchen Funden `LLM_005` in diesem Lauf schon gewarnt hat
    /// (HUM-354). Im Daemon das Gedächtnis aus
    /// [`SessionSettings::llm_warnings`], das jeder Start eines Laufs leert;
    /// ohne [`RulesPipeline::with_warnings`] ein eigenes.
    warned: Arc<LlmWarningMemory>,
}

impl std::fmt::Debug for RulesPipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RulesPipeline").finish_non_exhaustive()
    }
}

impl RulesPipeline {
    /// Eine Pipeline, die `rules` auswertet und alles Übrige an `inner`
    /// weitergibt (im Daemon die [`AskPipeline`]).
    #[must_use]
    pub fn new(
        queue: Arc<HoldQueue>,
        rules: Arc<RwLock<RuleSet>>,
        inner: Arc<dyn FlowPipeline>,
    ) -> Self {
        Self {
            queue,
            rules,
            inner,
            warned: Arc::new(LlmWarningMemory::new()),
        }
    }

    /// Dieselbe Pipeline mit dem Gedächtnis der Warnung `LLM_005`, das der
    /// Start eines Laufs leert ([`SessionSettings::llm_warnings`]).
    #[must_use]
    pub fn with_warnings(mut self, warned: Arc<LlmWarningMemory>) -> Self {
        self.warned = warned;
        self
    }

    /// Der Regelsatz, den diese Pipeline liest; HUM-027 tauscht ihn zur
    /// Laufzeit aus.
    #[must_use]
    pub fn rules(&self) -> &Arc<RwLock<RuleSet>> {
        &self.rules
    }

    /// Der Schlüssel, unter dem der Regelsatz diesen Flow auswertet.
    fn key(flow: &Flow) -> RequestKey<'_> {
        let request = &flow.request;
        let key = RequestKey::new(
            &request.authority.host,
            &request.method,
            &request.path_and_query,
            request.scheme,
            request.authority.port,
        );
        match requested_upgrade(&request.headers) {
            Some(upgrade) => key.with_upgrade(upgrade),
            None => key,
        }
    }

    /// Wertet den Regelsatz für diesen Flow aus.
    fn evaluate(&self, flow: &Flow) -> Verdict {
        let key = Self::key(flow);
        // Ein vergifteter Regelsatz (Lock durch eine Panik in einem anderen
        // Task zerbrochen) darf nicht zu einer stillen Freigabe führen, aber
        // auch nicht den Proxy anhalten: Die Regeln werden nur gelesen, und
        // wer sie nicht lesen kann, fragt.
        let Ok(rules) = self.rules.read() else {
            tracing::error!(flow = %flow.id, "the rule set is poisoned; asking instead of matching");
            return Verdict::Default;
        };
        rules.evaluate(&key, jiff::Timestamp::now(), flow.session)
    }

    /// Wendet eine Entscheidung an, die eine Regel getroffen hat.
    /// Ob die Regel mit dieser Kennung private Zieladressen erlaubt.
    ///
    /// Der Schnappschuss wird nur gelesen; ist die Regel im Augenblick der
    /// Entscheidung schon weg (Neuladen zwischen Auswertung und Abfrage),
    /// gilt `false`, also die sichere Seite.
    fn rule_allows_private(&self, rule: RuleId) -> bool {
        self.rules
            .read()
            .is_ok_and(|set| set.get(rule).is_some_and(|found| found.allow_private))
    }

    /// Ob die Regel mit dieser Kennung die erklärte Durchreiche zum
    /// Sprachmodell ist.
    ///
    /// Wie [`RulesPipeline::rule_allows_private`] gelesen aus dem Satz, der
    /// gerade gilt; ist die Regel weg, gilt `false`. Das ist die sichere Seite:
    /// Der Fluss wird dann als gewöhnliche Regel-Freigabe verbucht und bleibt
    /// in der voreingestellten Ansicht sichtbar.
    fn rule_is_passthrough(&self, rule: RuleId) -> bool {
        self.rules
            .read()
            .is_ok_and(|set| set.is_passthrough_llm(rule))
    }

    /// Die Warnung `LLM_005` für einen durchgereichten Fluss mit Funden.
    ///
    /// Der Befund hält nichts auf — dafür ist die Durchreiche da —, aber er
    /// muss ankommen: Er nennt den Host und die Zahl der Funde, neue und alle,
    /// damit die Details erreichbar sind. Was gefunden wurde, steht im Fluss
    /// selbst (`Analyzed`) und in der Aufzeichnung (`findings`); **der
    /// gefundene Wert steht in keinem von beiden**, nur sein Hash
    /// (`humanitl_core::Finding`). Deshalb steht er auch hier nicht.
    ///
    /// Gewarnt wird nur, wenn die Anfrage wenigstens einen Fund trägt, vor dem
    /// in diesem Lauf am selben Endpunkt noch nicht oder vor mehr als
    /// [`WARNING_TTL`](crate::llm_warnings::WARNING_TTL) gewarnt wurde
    /// (HUM-354, [`LlmWarningMemory`]). Agenten schicken mit jedem Zug das ganze
    /// Gespräch; ohne dieses Gedächtnis kam dieselbe Warnung mit jeder Anfrage
    /// wieder. Die Funde selbst bleiben davon unberührt am Fluss.
    ///
    /// Die Form des Satzes liest die Oberfläche, um Karten desselben Hosts
    /// zusammenzufassen (`app/lib/features/intercept/providers/diagnostics.dart`,
    /// `llmWarningOf`): `at <host> carries` und `: <neu> new, <alle> in total`.
    fn warn_about_findings(&self, flow: &Flow) {
        let FlowState::Analyzed { findings } = &flow.state else {
            return;
        };
        if findings.is_empty() {
            return;
        }
        let host = flow.request.authority.host.to_string();
        // Das Gedächtnis unterscheidet Endpunkte mit Port: Zwei Modellserver
        // auf einem Rechner sind zwei Gespräche.
        let endpoint = flow.request.authority.to_string();
        let novelty = self.warned.observe(flow.session, &endpoint, findings);
        if novelty.new == 0 {
            tracing::debug!(
                flow = %flow.id,
                findings = novelty.total,
                "every finding of this passthrough was already reported; LLM_005 not repeated"
            );
            return;
        }
        let diagnostic = Diagnostic::builder(LLM_005, Severity::Warning)
            .why(llm_warning_sentence(&host, novelty.new, novelty.total))
            .build();
        self.queue.publish(FlowEvent::Diagnostic {
            flow_id: Some(flow.id),
            at: SystemTime::now(),
            diagnostic: Box::new(diagnostic),
        });
    }

    fn decide_by_rule(
        &self,
        flow: &mut Flow,
        decision: Decision,
        source: DecisionSource,
    ) -> Decision {
        decide_now(&self.queue, flow, decision, source)
    }

    /// Wie eine Regel `allow` entscheidet, ohne die harte Sperre zu umgehen.
    ///
    /// Trägt der Flow einen [`Flow::send_refusal`], wird aus der Freigabe
    /// eine Sperre des Systems: Weder eine Regel noch die Durchreiche zum
    /// Sprachmodell lassen ein bestätigtes Geheimnis ungeändert hinaus. Vor
    /// HUM-159 schützte die sofortige Sperre im Handler auch diesen Weg; seit
    /// dort gehalten wird, schließt ihn diese Stelle. Der Befund `HOLD_004`
    /// steht schon seit dem Scan am Flow.
    fn allow_by_rule(&self, flow: &mut Flow, rule: RuleId) -> Decision {
        if flow.send_refusal.is_some() {
            return self.decide_by_rule(flow, hard_block_decision(), DecisionSource::System);
        }
        if self.rule_is_passthrough(rule) {
            // Erst warnen, dann entscheiden: Nach dem Uebergang steht
            // der Fluss in `Decided`, und die Funde des Scans sind
            // dort nicht mehr zu haben.
            self.warn_about_findings(flow);
            return self.decide_by_rule(flow, Decision::Allow, DecisionSource::Passthrough);
        }
        self.decide_by_rule(flow, Decision::Allow, DecisionSource::Rule(rule))
    }
}

/// Der Satz der Warnung `LLM_005` (HUM-354).
///
/// `new` zählt die Funde, vor denen in diesem Lauf noch nicht oder vor mehr
/// als fünfzehn Minuten gewarnt wurde, `total` alle Funde der Anfrage. Der zweite Satz sagt, warum die
/// übrigen fehlen, und dass keiner verloren ist.
#[must_use]
// terms: diagnostic: the sentence becomes the `why` of a diagnostic
fn llm_warning_sentence(host: &str, new: usize, total: usize) -> String {
    format!(
        "this request to your language model at {host} carries potential secret(s) or personal \
         data: {new} new, {total} in total. Findings already warned about in this session repeat only \
         after 15 minutes; every finding stays recorded with its request. It was sent because \
         the LLM endpoint is a declared trust boundary: traffic to it is logged, it never waits for a decision."
    )
}

#[async_trait]
impl FlowPipeline for RulesPipeline {
    /// Nur `allow` und `ask` streamen. Eine `block`-Regel blockt ohnehin, und
    /// `redact` braucht den Rumpf, den es hier nicht gibt; beide bleiben beim
    /// Block am Cap, auch mit `stream: true`.
    ///
    /// Auswertung und alle Eigenschaften der Regel kommen aus **einem**
    /// Lesezugriff, also aus demselben Regelsatz.
    fn stream_grant(&self, flow: &Flow) -> Option<StreamGrant> {
        let key = Self::key(flow);
        let rules = self.rules.read().ok()?;
        let Verdict::Matched { rule, action } =
            rules.evaluate(&key, jiff::Timestamp::now(), flow.session)
        else {
            return None;
        };
        let ask = match action {
            Action::Allow => false,
            Action::Ask => true,
            Action::Block | Action::Redact => return None,
        };
        let found = rules.get(rule).filter(|found| found.stream)?;
        Some(StreamGrant {
            rule,
            ask,
            allow_private: found.allow_private,
            passthrough: rules.is_passthrough_llm(rule),
        })
    }

    /// Entscheidet aus der Erlaubnis, ohne den Regelsatz noch einmal zu
    /// lesen: `ask` hält den Kopf über die innere Pipeline, `allow`
    /// entscheidet sofort im Namen der Regel aus der Erlaubnis.
    async fn decide_streamed(
        &self,
        flow: &mut Flow,
        meta: &ConnectionContext,
        grant: StreamGrant,
    ) -> Decision {
        flow.allow_private |= grant.allow_private;
        if grant.ask {
            return self.inner.decide(flow, meta).await;
        }
        if flow.send_refusal.is_some() {
            return self.decide_by_rule(flow, hard_block_decision(), DecisionSource::System);
        }
        if grant.passthrough {
            self.warn_about_findings(flow);
            return self.decide_by_rule(flow, Decision::Allow, DecisionSource::Passthrough);
        }
        self.decide_by_rule(flow, Decision::Allow, DecisionSource::Rule(grant.rule))
    }

    async fn decide(&self, flow: &mut Flow, meta: &ConnectionContext) -> Decision {
        let verdict = self.evaluate(flow);
        let Verdict::Matched { rule, action } = verdict else {
            return self.inner.decide(flow, meta).await;
        };
        // Die Erlaubnis fuer private Ziele haengt an der Regel, nicht an der
        // Verbindung: Ohne diese Zeile faellt sie zwischen Entscheidung und
        // Verbindung heraus, und die Durchreichregel zum lokalen Sprachmodell
        // auf der Schleife greift nie (ADR-006). Sie steht am `Flow`, also an
        // dieser einen Anfrage; die naechste Anfrage derselben Verbindung
        // faengt wieder ohne sie an.
        //
        // Sie steht vor dem `match`, nicht im Zweig `Allow`: Sonst waere eine
        // Regel mit `action: ask` und `allow_private: true` wirkungslos, und
        // damit gaebe es keinen Weg, ein privates Ziel zu oeffnen, ohne
        // zugleich die Aufsicht darueber aufzugeben (HUM-102). Fuer `block`
        // aendert das nichts: Was geblockt wird, wird nicht verbunden.
        flow.allow_private |= self.rule_allows_private(rule);
        match action {
            Action::Allow => self.allow_by_rule(flow, rule),
            Action::Block => self.decide_by_rule(
                flow,
                Decision::Block {
                    reason: BlockReason::Rule(rule),
                    note: None,
                },
                DecisionSource::Rule(rule),
            ),
            // `redact` heißt in M1: fragen. Der Pseudonymisierer, der die
            // Funde vor dem Weiterleiten ersetzt, kommt in HUM-079
            // (`backlog/CONVENTIONS.md` 4.10); bis dahin wäre ein stilles
            // Durchlassen eine Freigabe, die niemand gegeben hat.
            Action::Redact => {
                tracing::debug!(
                    flow = %flow.id,
                    %rule,
                    "rule action redact is treated as ask until HUM-079"
                );
                // In Humanitl, auch mit `hold.ask_mode = "upstream"`: Das
                // Bearbeiten kann der Proxy dahinter nicht (HUM-512).
                self.inner.decide_here(flow, meta).await
            }
            Action::Ask => self.inner.decide(flow, meta).await,
        }
    }
}

#[cfg(test)]
mod tests {
    /// Der Satz ist ein Vertrag: Die Oberfläche liest Host und Zahlen daraus
    /// (`llmWarningOf` in `app/lib/features/intercept/providers/diagnostics.dart`),
    /// und ihre Testvorlage `llm005Why` in
    /// `app/test/features/intercept/diagnostics_test.dart` gibt ihn Zeichen
    /// für Zeichen wieder. Wer ihn hier ändert, ändert beide mit.
    #[test]
    fn the_llm_warning_sentence_is_pinned() {
        assert_eq!(
            super::llm_warning_sentence("192.168.1.50", 2, 6),
            "this request to your language model at 192.168.1.50 carries potential secret(s) \
             or personal data: 2 new, 6 in total. Findings already warned about in this session \
             repeat only after 15 minutes; every finding stays recorded with its request. It \
             was sent because the LLM endpoint is a declared trust boundary: traffic to it is \
             logged, it never waits for a decision."
        );
    }
}
