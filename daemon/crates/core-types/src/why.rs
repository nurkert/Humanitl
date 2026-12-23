//! Wie eine Anfrage endete, in den Worten der Warum-Kette (ADR-0026 Punkt 3).
//!
//! Der Status einer Sitzung nennt die letzte Anfrage, die Humanitl nicht
//! zugestellt hat, mit ihrem Ausgang (`LastBlock.outcome`, GitHub #144); die
//! Kette von `Why` (1.5b) nennt denselben Ausgang. Beide lesen ihn hier, aus
//! dem, was die Aufzeichnung über einen Flow festhält: Entscheidung,
//! Blockgrund, Fehler des Upstreams, `flows.error` und Status der Antwort.
//!
//! **Was als Fehlschlag zählt** ([`failure_of`]): ein Block jeden Grundes,
//! eine abgelaufene Frist, ein gescheiterter Upstream. Ein abgebrochener
//! Tunnel (`BlockReason::ClientAborted`) nur dann, wenn `flows.error` einen
//! abgelehnten oder abgerissenen Handschlag des Agenten nennt (`alert_*`,
//! `eof_before_finished`, `reset_before_finished`), nicht für einen Tunnel,
//! den der Client nach dem Handschlag leer schloss
//! (`closed_after_handshake`). Auch eine Frage, die der Agent selbst
//! zurückzog, während sie auf eine Entscheidung wartete
//! (`BlockReason::ClientTimeout`), ist kein Fehlschlag der Sitzung: Niemand
//! hat sie abgelehnt, und es gibt nichts mehr zu entscheiden (GitHub #320).
//! Verlauf und Kette nennen sie weiter. Ein Fehlerstatus des Ziels ist kein
//! Fehlschlag von Humanitl.

use crate::flow::{BlockReason, UpstreamError};

/// Die Art einer Entscheidung, wie sie `flows.decision` festhält.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionKind {
    /// Freigegeben.
    Allow,
    /// Bearbeitet freigegeben.
    AllowEdited,
    /// Geblockt.
    Block,
    /// Die Frist ist abgelaufen.
    TimedOut,
}

/// Der Ausgang einer Anfrage (`WhyOutcome` auf der Leitung).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhyOutcome {
    /// Zugestellt; das Ziel antwortete unter 400.
    Delivered,
    /// Zugestellt; das Ziel antwortete mit 400 oder mehr.
    DestinationAnsweredError,
    /// Ein Mensch hat geblockt.
    BlockedByPerson,
    /// Eine Regel hat geblockt.
    BlockedByRule,
    /// Der Netzmodus Block hat geblockt (ADR-0025 Punkt 3).
    BlockedByNetworkMode,
    /// Die Frist der Entscheidung ist abgelaufen.
    DeadlinePassed,
    /// Die harte Sperre eines geprüften Geheimnisses (`HOLD_004`).
    SecretBlocked,
    /// Eine Grenze: Rumpf zu groß, Warteschlange voll.
    Limit,
    /// `Host` und TLS-Ziel passten nicht zusammen.
    AuthorityMismatch,
    /// Der Agent hat den TLS-Handschlag mit dem Proxy abgelehnt oder
    /// abgerissen.
    ClientTlsRefused,
    /// Der Client des Agenten ist gegangen.
    ClientGaveUp,
    /// Der Name löste in eine private Adresse auf.
    PrivateAddress,
    /// Der Name ließ sich nicht auflösen.
    DnsFailed,
    /// Die Verbindung zum Ziel kam nicht zustande.
    ConnectFailed,
    /// Das Ziel antwortete nicht in der Zeit.
    UpstreamTimeout,
    /// Der TLS-Handschlag mit dem Ziel scheiterte.
    UpstreamTlsFailed,
    /// Der Entscheidungs-Proxy schloss ohne Antwort.
    DecisionProxyClosed,
    /// Kein Weg zu diesem Ziel.
    NoRoute,
}

/// Was über das Ende eines Flows bekannt ist.
#[derive(Debug, Clone, Copy, Default)]
pub struct FlowEnd<'a> {
    /// Die Entscheidung, falls eine fiel.
    pub decision: Option<DecisionKind>,
    /// Der Blockgrund, falls geblockt wurde.
    pub block_reason: Option<BlockReason>,
    /// Woran die Verbindung zum Ziel scheiterte, falls sie scheiterte.
    pub upstream_error: Option<UpstreamError>,
    /// `flows.error`, etwa `tls_handshake_failed:alert_unknown_ca`.
    pub error: &'a str,
    /// Der Status der Antwort des Ziels, falls eine kam.
    pub status: Option<u16>,
}

/// Der Präfix von `flows.error` für einen gescheiterten Handschlag mit dem
/// Proxy (HUM-316).
const HANDSHAKE_FAILED: &str = "tls_handshake_failed:";

/// Der Ausgang eines Flows; `None`, solange er nicht zu Ende ist.
#[must_use]
pub fn outcome_of(end: &FlowEnd<'_>) -> Option<WhyOutcome> {
    if let Some(error) = end.upstream_error {
        return Some(upstream_outcome(error));
    }
    if let Some(reason) = end.block_reason {
        return Some(block_outcome(reason, end.error));
    }
    match end.decision {
        Some(DecisionKind::TimedOut) => Some(WhyOutcome::DeadlinePassed),
        // Ein Block ohne Grund steht in keiner Aufzeichnung; geraten wird
        // nicht, wer ihn traf.
        Some(DecisionKind::Block) | None => None,
        Some(DecisionKind::Allow | DecisionKind::AllowEdited) => end.status.map(|status| {
            if status >= 400 {
                WhyOutcome::DestinationAnsweredError
            } else {
                WhyOutcome::Delivered
            }
        }),
    }
}

/// Der Ausgang eines Flows, wenn er als Fehlschlag von Humanitl zählt; siehe
/// Modulbeschreibung.
#[must_use]
pub fn failure_of(end: &FlowEnd<'_>) -> Option<WhyOutcome> {
    let outcome = outcome_of(end)?;
    match outcome {
        // `ClientGaveUp`: Der Client ging von selbst, vor der Anfrage (leerer
        // Tunnel) oder während sie wartete; eine abgelaufene Frist und jeder
        // Block zählen weiter.
        WhyOutcome::Delivered | WhyOutcome::DestinationAnsweredError | WhyOutcome::ClientGaveUp => {
            None
        }
        other => Some(other),
    }
}

/// Der Ausgang eines gescheiterten Upstreams.
const fn upstream_outcome(error: UpstreamError) -> WhyOutcome {
    match error {
        UpstreamError::Dns => WhyOutcome::DnsFailed,
        UpstreamError::Connect => WhyOutcome::ConnectFailed,
        UpstreamError::Tls => WhyOutcome::UpstreamTlsFailed,
        UpstreamError::PrivateAddress(_) => WhyOutcome::PrivateAddress,
        UpstreamError::Timeout => WhyOutcome::UpstreamTimeout,
        UpstreamError::ProxyClosed => WhyOutcome::DecisionProxyClosed,
    }
}

/// Der Ausgang eines Blocks.
fn block_outcome(reason: BlockReason, error: &str) -> WhyOutcome {
    match reason {
        BlockReason::User => WhyOutcome::BlockedByPerson,
        BlockReason::Rule(_) => WhyOutcome::BlockedByRule,
        BlockReason::Timeout => WhyOutcome::DeadlinePassed,
        BlockReason::BodyCap | BlockReason::HoldMemory | BlockReason::HoldMaxFlows => {
            WhyOutcome::Limit
        }
        BlockReason::AuthorityMismatch => WhyOutcome::AuthorityMismatch,
        BlockReason::NoRoute => WhyOutcome::NoRoute,
        BlockReason::ClientTimeout => WhyOutcome::ClientGaveUp,
        BlockReason::PrivateAddress => WhyOutcome::PrivateAddress,
        BlockReason::Secret => WhyOutcome::SecretBlocked,
        BlockReason::ClientAborted => {
            if handshake_refused(error) {
                WhyOutcome::ClientTlsRefused
            } else {
                WhyOutcome::ClientGaveUp
            }
        }
    }
}

/// Ob `flows.error` einen abgelehnten oder abgerissenen Handschlag des
/// Agenten nennt.
fn handshake_refused(error: &str) -> bool {
    error.strip_prefix(HANDSHAKE_FAILED).is_some_and(|class| {
        class.starts_with("alert_")
            || class == "eof_before_finished"
            || class == "reset_before_finished"
    })
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use super::{DecisionKind, FlowEnd, WhyOutcome, failure_of, outcome_of};
    use crate::flow::{BlockReason, UpstreamError};
    use crate::ids::RuleId;

    fn blocked(reason: BlockReason) -> Option<WhyOutcome> {
        outcome_of(&FlowEnd {
            decision: Some(DecisionKind::Block),
            block_reason: Some(reason),
            ..FlowEnd::default()
        })
    }

    fn failed(error: UpstreamError) -> Option<WhyOutcome> {
        outcome_of(&FlowEnd {
            decision: Some(DecisionKind::Allow),
            upstream_error: Some(error),
            ..FlowEnd::default()
        })
    }

    #[test]
    fn block_user_is_blocked_by_person() {
        assert_eq!(
            blocked(BlockReason::User),
            Some(WhyOutcome::BlockedByPerson)
        );
    }

    #[test]
    fn block_rule_is_blocked_by_rule() {
        assert_eq!(
            blocked(BlockReason::Rule(RuleId::nil())),
            Some(WhyOutcome::BlockedByRule)
        );
    }

    #[test]
    fn block_timeout_is_deadline_passed() {
        assert_eq!(
            blocked(BlockReason::Timeout),
            Some(WhyOutcome::DeadlinePassed)
        );
        assert_eq!(
            outcome_of(&FlowEnd {
                decision: Some(DecisionKind::TimedOut),
                ..FlowEnd::default()
            }),
            Some(WhyOutcome::DeadlinePassed)
        );
    }

    #[test]
    fn block_body_cap_is_a_limit() {
        assert_eq!(blocked(BlockReason::BodyCap), Some(WhyOutcome::Limit));
    }

    #[test]
    fn block_hold_memory_is_a_limit() {
        assert_eq!(blocked(BlockReason::HoldMemory), Some(WhyOutcome::Limit));
    }

    #[test]
    fn block_hold_max_flows_is_a_limit() {
        assert_eq!(blocked(BlockReason::HoldMaxFlows), Some(WhyOutcome::Limit));
    }

    #[test]
    fn block_authority_mismatch() {
        assert_eq!(
            blocked(BlockReason::AuthorityMismatch),
            Some(WhyOutcome::AuthorityMismatch)
        );
    }

    #[test]
    fn block_no_route() {
        assert_eq!(blocked(BlockReason::NoRoute), Some(WhyOutcome::NoRoute));
    }

    #[test]
    fn block_client_timeout_is_a_client_that_gave_up_and_no_failure() {
        assert_eq!(
            blocked(BlockReason::ClientTimeout),
            Some(WhyOutcome::ClientGaveUp)
        );
        let end = FlowEnd {
            decision: Some(DecisionKind::Block),
            block_reason: Some(BlockReason::ClientTimeout),
            ..FlowEnd::default()
        };
        assert_eq!(failure_of(&end), None);
    }

    #[test]
    fn block_private_address() {
        assert_eq!(
            blocked(BlockReason::PrivateAddress),
            Some(WhyOutcome::PrivateAddress)
        );
    }

    #[test]
    fn block_secret() {
        assert_eq!(
            blocked(BlockReason::Secret),
            Some(WhyOutcome::SecretBlocked)
        );
    }

    fn aborted(error: &str) -> FlowEnd<'_> {
        FlowEnd {
            decision: Some(DecisionKind::Block),
            block_reason: Some(BlockReason::ClientAborted),
            error,
            ..FlowEnd::default()
        }
    }

    /// `client_aborted` zählt nur für einen abgelehnten oder abgerissenen
    /// Handschlag des Agenten.
    #[test]
    fn block_client_aborted_counts_only_for_a_refused_or_broken_handshake() {
        for error in [
            "tls_handshake_failed:alert_unknown_ca",
            "tls_handshake_failed:alert_bad_certificate",
            "tls_handshake_failed:alert_other",
            "tls_handshake_failed:eof_before_finished",
            "tls_handshake_failed:reset_before_finished",
        ] {
            assert_eq!(
                failure_of(&aborted(error)),
                Some(WhyOutcome::ClientTlsRefused),
                "{error}"
            );
        }
        for error in ["tls_handshake_failed:closed_after_handshake", "", "other"] {
            assert_eq!(
                outcome_of(&aborted(error)),
                Some(WhyOutcome::ClientGaveUp),
                "{error}"
            );
            assert_eq!(failure_of(&aborted(error)), None, "{error}");
        }
    }

    #[test]
    fn upstream_dns() {
        assert_eq!(failed(UpstreamError::Dns), Some(WhyOutcome::DnsFailed));
    }

    #[test]
    fn upstream_connect() {
        assert_eq!(
            failed(UpstreamError::Connect),
            Some(WhyOutcome::ConnectFailed)
        );
    }

    #[test]
    fn upstream_tls() {
        assert_eq!(
            failed(UpstreamError::Tls),
            Some(WhyOutcome::UpstreamTlsFailed)
        );
    }

    #[test]
    fn upstream_private_address() {
        assert_eq!(
            failed(UpstreamError::PrivateAddress(IpAddr::V4(
                Ipv4Addr::LOCALHOST
            ))),
            Some(WhyOutcome::PrivateAddress)
        );
    }

    #[test]
    fn upstream_timeout() {
        assert_eq!(
            failed(UpstreamError::Timeout),
            Some(WhyOutcome::UpstreamTimeout)
        );
    }

    #[test]
    fn upstream_proxy_closed() {
        assert_eq!(
            failed(UpstreamError::ProxyClosed),
            Some(WhyOutcome::DecisionProxyClosed)
        );
    }

    #[test]
    fn a_delivered_request_is_no_failure_whatever_its_status() {
        for (status, outcome) in [
            (200, WhyOutcome::Delivered),
            (304, WhyOutcome::Delivered),
            (404, WhyOutcome::DestinationAnsweredError),
            (503, WhyOutcome::DestinationAnsweredError),
        ] {
            let end = FlowEnd {
                decision: Some(DecisionKind::Allow),
                status: Some(status),
                ..FlowEnd::default()
            };
            assert_eq!(outcome_of(&end), Some(outcome));
            assert_eq!(failure_of(&end), None);
        }
    }

    #[test]
    fn an_open_flow_has_no_outcome() {
        assert_eq!(outcome_of(&FlowEnd::default()), None);
        assert_eq!(
            outcome_of(&FlowEnd {
                decision: Some(DecisionKind::Allow),
                ..FlowEnd::default()
            }),
            None
        );
    }
}
