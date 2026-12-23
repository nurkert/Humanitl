//! Der Agent der Vorgabe: gewählt, zuletzt benutzt oder der einzige
//! installierte, nie ein fester (GitHub #200).
//!
//! Steht `agent.adapter` in keiner Ebene (weder in `config.toml`, wohin die
//! Einrichtung die Wahl schreibt, noch in der Projektwahl, der Umgebung, der
//! Kommandozeile oder einer Firmenvorgabe), nehmen der Startvorschlag, der
//! Start selbst, die Vorschau eines `Plan` und die Frage nach der
//! Cloud-Inferenz (`Inner::pick_default_agent` im Sandbox-Dienst, GitHub
//! #214) dieselbe Regel:
//!
//! 1. den Agenten des letzten Starts mit Agent auf diesem Rechner, wenn er
//!    noch startet: installiert, höchstens ohne Anmeldung (GitHub #344);
//! 2. sonst den ersten bereiten Agenten in der Reihenfolge des Registers:
//!    auf diesem Rechner installiert, oder isoliert installiert und
//!    angemeldet, mit dem eingerichteten Modellserver oder mit einem
//!    hinterlegten Zugangsschlüssel (GitHub #320);
//! 3. sonst den ersten installierten Agenten, dem nur die Anmeldung fehlt: Er
//!    startet und fragt nach ihr, ein nicht installierter startet nicht
//!    (GitHub #344);
//! 4. sonst den ersten Agenten des Registers, die Vorgabe des Schemas
//!    (`AgentRef::default`).
//!
//! Die Herkunft des Felds `agent` nennt die Regel: `last_used`,
//! `only_installed` (genau ein Agent, auf den die Regel zutrifft) oder
//! `first_installed` (mehrere); die vierte Regel bleibt `default`. `humanitl go` und der
//! Erststart der App speichern die Wahl des Vorschlags mit `agent.adapter`,
//! danach gilt die Projektwahl. Wer ohne Vorschlag startet (`humanitl run`,
//! ein bekannter Ordner ohne gespeicherte Wahl, ein Start über die
//! Projekt-Kennung), bekommt beim Start denselben Agenten. Ein Start mit
//! eigenem Befehl (`humanitl run -- make test`) trägt keinen Agenten ins
//! Register ein und wird so nie zum zuletzt benutzten; er rückt auch nicht
//! den älteren Agenten seines Ordners wieder nach vorn, denn gezählt wird
//! der Zeitpunkt des letzten Starts mit Agent (`last_agent_started`,
//! GitHub #214).
//!
//! Ein gesetztes `agent.command` hält die Vorgabe fest: Es ersetzt die
//! Kommandozeile jedes Adapters, jeder Agent sähe also gleich installiert
//! aus, und ein Adapter aus der Projektwahl nähme dem Befehl seine Ebene
//! (`session::command_follows_the_agent`).

use humanitl_config::{Origin, Resolved};
use humanitl_sandbox::IsolationLevel;

use super::AgentFacts;

/// Der Schlüssel, den die Vorgabe füllt.
const ADAPTER_KEY: &str = "agent.adapter";

/// Welche Regel den Agenten der Vorgabe gewählt hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRule {
    /// Der Agent des letzten Starts auf diesem Rechner.
    LastUsed,
    /// Der einzige bereite Agent, ohne einen bereiten der einzige
    /// installierte.
    OnlyInstalled,
    /// Der erste von mehreren solchen Agenten.
    FirstInstalled,
}

impl AgentRule {
    /// Die Herkunft des Felds `agent` auf der Leitung
    /// (`ProposalField.origin`).
    #[must_use]
    pub const fn origin(self) -> &'static str {
        match self {
            Self::LastUsed => "last_used",
            Self::OnlyInstalled => "only_installed",
            Self::FirstInstalled => "first_installed",
        }
    }
}

/// Der gewählte Agent und die Regel, die ihn gewählt hat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPick {
    /// Die Kennung des Adapters.
    pub id: String,
    /// Die Regel.
    pub rule: AgentRule,
}

/// Ob ein Agent ohne weiteren Schritt startet, aus der Quelle, die ein Start
/// nimmt (`fields::preselected`): Eine andere, in der er auch
/// bereitläge, zählt nicht, denn ein Start fällt nie auf sie zurück. Ein
/// isoliert installierter Agent, dem eine Anmeldung fehlt
/// ([`crate::agents::misses_sign_in`], GitHub #320), trägt den Hinweis
/// `AGENT_009` und zählt nicht. Auf der Stufe „Eigener Kernel" (`own_kernel`) muss die
/// Stufe die Quelle tragen (GitHub #321). Auch der Erststart fragt genau
/// diese Regel, bevor er die Stufe empfiehlt.
#[must_use]
pub fn ready(agent: &AgentFacts, own_kernel: bool) -> bool {
    let source = super::fields::preselected(agent, own_kernel);
    super::fields::source_state(agent, source, own_kernel).is_ok_and(|notes| notes.is_empty())
}

/// Ob ein Agent überhaupt startet: bereit, oder ihm fehlt nur die Anmeldung,
/// nach der er im Terminal fragt (GitHub #344).
fn starts(agent: &AgentFacts, own_kernel: bool) -> bool {
    let source = super::fields::preselected(agent, own_kernel);
    super::fields::source_state(agent, source, own_kernel).is_ok()
}

/// Der Agent der Vorgabe, wenn keine Ebene `agent.adapter` setzt; `None`
/// lässt die Auflösung, wie sie ist: gesetzt, mit eigenem Befehl, oder
/// ohne installierten Agenten (dann gilt der erste des Registers).
#[must_use]
pub fn pick(
    resolved: &Resolved,
    agents: &[AgentFacts],
    last_used: Option<&str>,
) -> Option<AgentPick> {
    let set = resolved
        .origin(ADAPTER_KEY)
        .is_some_and(|origin| *origin != Origin::Default);
    if set || resolved.config.agent.command.is_some() {
        return None;
    }
    let own_kernel =
        super::fields::configured_level(&resolved.config.sandbox) >= IsolationLevel::Kernel;
    let last = agents
        .iter()
        .find(|agent| last_used == Some(agent.id.as_str()) && starts(agent, own_kernel));
    if let Some(last) = last {
        return Some(AgentPick {
            id: last.id.clone(),
            rule: AgentRule::LastUsed,
        });
    }
    first_of(agents, |agent| ready(agent, own_kernel))
        .or_else(|| first_of(agents, |agent| starts(agent, own_kernel)))
}

/// Der erste Agent, auf den `rule` zutrifft, und ob er der einzige ist.
fn first_of(agents: &[AgentFacts], rule: impl Fn(&AgentFacts) -> bool) -> Option<AgentPick> {
    let mut found = agents.iter().filter(|agent| rule(agent));
    let first = found.next()?;
    Some(AgentPick {
        id: first.id.clone(),
        rule: if found.next().is_none() {
            AgentRule::OnlyInstalled
        } else {
            AgentRule::FirstInstalled
        },
    })
}

/// Setzt den gewählten Agenten in die Auflösung; die Herkunft bleibt die
/// Vorgabe, die Regel trägt der Vorschlag.
pub fn apply(resolved: &mut Resolved, pick: Option<&AgentPick>) {
    if let Some(pick) = pick {
        pick.id.clone_into(&mut resolved.config.agent.adapter);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_config::agents::AgentSource;
    use humanitl_core::diagnostics::codes::{AGENT_001, AGENT_009, AGENT_013};
    use humanitl_core::{Diagnostic, Severity};

    use super::{AgentFacts, ready};

    fn note(code: humanitl_core::DiagnosticCode, severity: Severity) -> Diagnostic {
        Diagnostic::builder(code, severity)
            .why("x".to_owned())
            .build()
    }

    fn facts(host: bool, depot: Result<Vec<Diagnostic>, Diagnostic>) -> AgentFacts {
        AgentFacts {
            id: "x".to_owned(),
            display_name: "X".to_owned(),
            source: AgentSource::Host,
            fixed: false,
            locked_by: None,
            host: if host {
                Ok(())
            } else {
                Err(note(AGENT_001, Severity::Blocking))
            },
            depot,
            own_kernel: crate::projects::proposal::OwnKernelFacts::default(),
            cloud: None,
        }
    }

    /// Ready is installed on this computer, or installed in isolation and
    /// signed in; installed in isolation without a login is not ready, and
    /// a company lock on the depot takes the program on this computer away.
    ///
    /// Mutation proof: counting every installation in isolation (`is_ok()`
    /// instead of `is_ok_and(Vec::is_empty)`) makes the third case ready.
    #[test]
    fn ready_is_on_this_computer_or_installed_in_isolation_and_signed_in() {
        let missing = || Err(note(AGENT_013, Severity::Blocking));
        assert!(ready(&facts(true, missing()), false));
        assert!(ready(&facts(false, Ok(Vec::new())), false));
        assert!(!ready(
            &facts(false, Ok(vec![note(AGENT_009, Severity::Warning)])),
            false
        ));
        assert!(!ready(&facts(false, missing()), false));
        let mut locked = facts(true, missing());
        locked.locked_by = Some("/etc/humanitl/policy.toml".to_owned());
        assert!(!ready(&locked, false));
    }

    /// At the isolation level "Own kernel" an agent is ready only from a
    /// source the level carries (GitHub #321).
    ///
    /// Mutation proof: ignore `own_kernel` in [`ready`].
    #[test]
    fn at_own_kernel_only_a_source_the_level_carries_is_ready() {
        let blocked = || Some(note(AGENT_013, Severity::Blocking));
        let mut isolated = facts(false, Ok(Vec::new()));
        isolated.own_kernel.depot = blocked();
        assert!(ready(&isolated, false));
        assert!(!ready(&isolated, true));
        let mut here = facts(true, Ok(Vec::new()));
        here.own_kernel.depot = blocked();
        assert!(ready(&here, true));
        here.own_kernel.host = blocked();
        assert!(!ready(&here, true));
    }
}
