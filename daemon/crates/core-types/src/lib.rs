//! Werttypen des Kerns: typisierte IDs, Flow-Zustandsautomat, Regeln, Findings,
//! Diagnostics. Kein IO, kein async, kein Protobuf.
//!
//! Siehe `docs/ARCHITECTURE.md` für die Schichtung und `backlog/CONVENTIONS.md`
//! Abschnitt 3.1 für die erlaubten Abhängigkeiten dieser Crate.
//!
//! Aufbau:
//!
//! - [`ids`] typisierte Identifikatoren (UUID v7)
//! - [`agents`] die Kennungen der eingebauten Agenten (GitHub #197)
//! - [`host`] Normalisierung von Hostnamen
//! - [`http`] Anfrage, Authority, Body-Verweis
//! - [`finding`] Funde der Detektoren
//! - [`rule`] Regeln als reine Werttypen
//! - [`flow`] Zustandsautomat und Entscheidungen
//! - [`event`] der Ereignisstrom
//! - [`block`] die Antwort an einen geblockten Client
//! - [`diagnostics`] Befunde mit Code, Grund und Behebung
//! - [`shell`] Werte als Wörter der Shell für Behebungsvorschläge
//! - [`sandbox_notice`] was ein Sandbox-Backend während einer Sitzung meldet
//!   (HUM-477)
//! - [`net`] wo eine Adresse liegt, für den Stand einer Sitzung (GitHub #144)
//! - [`why`] wie eine Anfrage endete (ADR-0026 Punkt 3)
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod hex;

pub mod agents;
pub mod block;
pub mod credential_header;
pub mod diagnostics;
pub mod event;
pub mod finding;
pub mod flow;
pub mod host;
pub mod http;
pub mod ids;
pub mod intercept;
pub mod net;
pub mod rule;
pub mod sandbox_notice;
pub mod secret_mask;
pub mod shell;
pub mod terminal;
pub mod time;
pub mod why;

/// Zweiter Name für [`diagnostics`], wie ihn HUM-063 verwendet.
pub use crate::diagnostics as diag;

pub use crate::block::{
    BlockResponse, block_response, failed_response, note_header_value, sanitize_note,
    sanitize_reason, sanitize_text,
};
pub use crate::diagnostics::{
    Diagnostic, DiagnosticBuilder, DiagnosticCode, FixAction, Severity, lookup,
};
pub use crate::event::{DecidedFindings, FlowEvent, MAX_FLOW_DIAGNOSTICS};
pub use crate::finding::{Finding, FindingKind, FindingLocation, Tier};
pub use crate::flow::{
    AnswerRefused, BlockReason, BodyRecording, Decision, DecisionSource, Flow, FlowState,
    InvalidTransition, MetaAnswer, Transition, TransitionInput, UpstreamError,
};
pub use crate::host::{HostName, HostParseError, LLM_ALIAS_HOST, META_HOST, ip_is_private};
pub use crate::http::{
    Authority, BodyRef, HeaderMap, HeaderName, HttpRequest, Method, Scheme, Upgrade, Version,
};
pub use crate::ids::{AskId, FlowId, IdParseError, ProjectId, RuleId, SandboxId, SessionId};
pub use crate::intercept::{InterceptChange, InterceptPause, InterceptStatus, ResumeReason};
pub use crate::rule::{
    Action, EXACT_PATH_MARK, Expiry, HostPattern, Matcher, PathPattern, Rule, exact_path_entry,
    exact_path_entry_without_query, exact_path_of, excludes_query, path_prefix_is_valid,
};
pub use crate::sandbox_notice::{CheckedGuarantee, SandboxNotice, SandboxNoticeSink};
pub use crate::secret_mask::SecretMasks;
pub use crate::terminal::{TerminalFilter, TerminalPolicy};
