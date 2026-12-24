//! The connection checks an agent does before its sign-in, as rules
//! (GitHub #360).
//!
//! Some agents ask one or two fixed addresses of their vendor whether they
//! answer before they show anything, and end when no answer comes within a
//! few seconds. Held like any request, such a check waits for a person who
//! does not know yet that there is something to decide.
//!
//! A connection check is no inference, so its rule is **not** the passthrough
//! of [`super::passthrough`]: It carries no `passthrough_llm`. It is a plain
//! bundled `allow` in the last tier, and that decides three things:
//!
//! - Every rule of the person and every rule of a profile goes first, a block
//!   included; the passthrough would overtake them (`backlog/CONVENTIONS.md`
//!   4.5).
//! - A secret that `hold.hard_block_checksum_secrets` stops stays stopped, and
//!   the history shows the request as decided by this rule, not as model
//!   traffic.
//! - Cloud notice, key mask and briefing, which follow the inference endpoint
//!   of the adapter, do not see it.
//!
//! The condition is as narrow as a rule can say it: `GET`, `https`, port 443,
//! one host, one exact path without a query. A rule sees neither the headers
//! nor the body of a request; a `GET` with a body passes as well and stands in
//! the history with it.

use humanitl_core::rule::{Action, HostPattern, Matcher, Rule};
use humanitl_core::{HostName, Method, RuleId, Scheme};
use uuid::Uuid;

/// One address an agent checks before its sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionCheck {
    /// The fixed id of the rule, so that `disabled_bundled` of the person's
    /// `rules.yaml` keeps pointing at it.
    pub id: u128,
    /// The one host.
    pub host: &'static str,
    /// The one path, exact and without a query.
    pub path: &'static str,
    /// Why the rule is there, for the rules page.
    pub note: &'static str,
}

/// The rules of these checks, in their order. A check whose host does not
/// parse becomes no rule, and its request is held.
#[must_use]
pub fn rules(checks: &[ConnectionCheck]) -> Vec<Rule> {
    checks
        .iter()
        .filter_map(|check| {
            let host = HostName::parse(check.host).ok()?;
            let matcher = Matcher::host(HostPattern::Exact(host))
                .with_methods(vec![Method::GET])
                .with_path_prefixes(vec![humanitl_core::exact_path_entry_without_query(
                    check.path,
                )])
                .with_scheme(Scheme::Https)
                .with_port(443);
            Some(
                Rule::new(
                    RuleId::from_uuid(Uuid::from_u128(check.id)),
                    Action::Allow,
                    matcher,
                )
                .bundled(true)
                .with_note(check.note),
            )
        })
        .collect()
}
