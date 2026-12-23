//! Which agents the isolation level "Own kernel" carries (GitHub #321).
//!
//! One rule, asked by the start proposal, the default agent, the first run
//! and the refusal of a start, so none of them offers what another refuses.
//! The guest root is read-only and the project is its one writable share. The
//! level therefore carries neither an agent installed in isolation, whose
//! session needs a writable copy of its configuration, nor a mask over the
//! copy of such an agent on this computer, nor a maintenance run.

use std::path::PathBuf;

use humanitl_config::Config;
use humanitl_config::agents::{AgentSource, SourceLock};
use humanitl_core::diagnostics::codes::AGENT_015;
use humanitl_core::{Diagnostic, FixAction, Severity};

use super::{DepotSession, ReservedAgent, recipe, reserved_agents};

/// Where the reasons begin in the finding of a computer that lacks something
/// for the level (`SANDBOX_045`): what a person needs first stands before it.
pub const DETAILS: &str = " Details: ";

/// Why a session does not run at the level "Own kernel".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Obstacle {
    /// It is a maintenance run of the isolated installation.
    Maintenance,
    /// It takes this agent from the isolated installation.
    FromDepot {
        /// The agent.
        agent: String,
        /// The policy that fixes its source, if one does.
        locked_by: Option<String>,
    },
    /// An agent installed in isolation also has a copy on this computer,
    /// which the session must not see.
    HiddenCopy {
        /// The agent.
        agent: String,
        /// Its copy, as its recipe lists it.
        listed: PathBuf,
        /// The policy that fixes its source, if one does.
        locked_by: Option<String>,
    },
}

impl Obstacle {
    /// What keeps `session` from the level, or nothing.
    #[must_use]
    pub fn of_session(session: &DepotSession) -> Option<Self> {
        if session.maintenance_home.is_some() {
            return Some(Self::Maintenance);
        }
        let taken = session.mount.as_ref().map(|mount| mount.agent.as_str());
        Self::of(&session.reserved, taken)
    }

    /// What would keep a session with `agent` from `source` from the level,
    /// or nothing. Every other agent keeps the source the configuration and
    /// the company lock give it.
    #[must_use]
    pub fn of_choice(
        config: &Config,
        lock: &SourceLock,
        agent: &str,
        source: AgentSource,
    ) -> Option<Self> {
        let mut reserved = reserved_agents(config, lock);
        if source == AgentSource::Depot {
            let locked = lock.for_agent(agent).map(|locked| locked.by.clone());
            return Some(Self::FromDepot {
                agent: agent.to_owned(),
                locked_by: locked,
            });
        }
        reserved.retain(|other| other.agent != agent);
        Self::of(&reserved, None)
    }

    /// The rule itself: the agent `taken` from the isolated installation, or
    /// the first of `reserved` with a copy on this computer.
    fn of(reserved: &[ReservedAgent], taken: Option<&str>) -> Option<Self> {
        if let Some(taken) = taken {
            return Some(Self::FromDepot {
                agent: taken.to_owned(),
                locked_by: reserved
                    .iter()
                    .find(|agent| agent.agent == taken)
                    .and_then(|agent| agent.locked_by.clone()),
            });
        }
        reserved.iter().find_map(|agent| {
            let mask = agent.masks().into_iter().next()?;
            Some(Self::HiddenCopy {
                agent: agent.agent.clone(),
                listed: mask.listed,
                locked_by: agent.locked_by.clone(),
            })
        })
    }

    /// The agent whose source is in the way and the company lock that fixes
    /// it, if one does; `None` for a maintenance run.
    #[must_use]
    pub fn source(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::FromDepot { agent, locked_by }
            | Self::HiddenCopy {
                agent, locked_by, ..
            } => Some((agent, locked_by.as_deref())),
            Self::Maintenance => None,
        }
    }

    /// `AGENT_015` with this reason and the way out of it, which only a
    /// caller that knows where the values come from can name.
    #[must_use]
    pub fn finding(&self, way: Option<WayOut>) -> Diagnostic {
        let shown = |agent: &str| {
            recipe::known(agent).map_or_else(|| agent.to_owned(), |a| a.display_name.to_owned())
        };
        let reason = match self {
            Self::Maintenance => "the session is a maintenance run of the isolated installation, \
                                  and the isolation level \"Own kernel\" cannot carry one yet"
                .to_owned(),
            Self::FromDepot { agent, .. } => format!(
                "the session takes {} from the isolated installation, and the isolation level \
                 \"Own kernel\" cannot carry an agent installed in isolation yet",
                shown(agent)
            ),
            Self::HiddenCopy { agent, listed, .. } => format!(
                "{} is installed in isolation, and its copy on this computer at {} must stay \
                 hidden from the session, which the isolation level \"Own kernel\" cannot do yet",
                shown(agent),
                listed.display()
            ),
        };
        let (sentence, fix) = way.map_or((None, None), |way| (Some(way.sentence), way.fix));
        Diagnostic::builder(AGENT_015, Severity::Blocking)
            .why(match sentence {
                Some(sentence) => format!("{reason}. {sentence}"),
                None => reason,
            })
            .maybe_fix(fix)
            .build()
    }
}

/// What a person can do instead: the sentence, which is always there, and a
/// step where one command or setting leads to a start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WayOut {
    /// What to change and where, as whole sentences without the last period.
    pub sentence: String,
    /// The step.
    pub fix: Option<FixAction>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn reserved(agent: &str, copy: Option<&std::path::Path>) -> ReservedAgent {
        ReservedAgent {
            agent: agent.to_owned(),
            program: agent.to_owned(),
            host_installs: copy.map(PathBuf::from).into_iter().collect(),
            locked_by: None,
        }
    }

    /// The level refuses an agent taken from the isolated installation, a
    /// copy that must stay hidden and a maintenance run, and nothing else: an
    /// agent that is only reserved, without a copy here, is no obstacle.
    ///
    /// Mutation proof: drop the search for copies in [`Obstacle::of`].
    #[test]
    fn an_isolated_agent_a_hidden_copy_and_a_maintenance_run_are_in_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("other");
        std::fs::write(&copy, "x").unwrap();
        let absent = dir.path().join("absent");

        let mut session = DepotSession::default();
        assert_eq!(Obstacle::of_session(&session), None);
        session.reserved = vec![reserved("one", None), reserved("two", Some(&absent))];
        assert_eq!(Obstacle::of_session(&session), None);
        session.reserved.push(reserved("three", Some(&copy)));
        let hidden = Obstacle::of_session(&session).unwrap();
        assert_eq!(hidden.source(), Some(("three", None)));
        let why = hidden.finding(None).why;
        assert!(why.contains(&copy.display().to_string()), "{why}");

        session.maintenance_home = Some(dir.path().to_path_buf());
        assert_eq!(Obstacle::of_session(&session), Some(Obstacle::Maintenance));
    }

    /// A choice is judged like the session it leads to, with the chosen
    /// source in the place of the configured one.
    #[test]
    fn a_choice_is_judged_with_its_source() {
        let mut config = Config::default();
        config.agents.source = AgentSource::Depot;
        let id = recipe::known_agents()[0].id;
        let lock = SourceLock::none();
        let isolated =
            Obstacle::of_choice(&config, &lock, id, AgentSource::Depot).expect("in the way");
        assert_eq!(isolated.source(), Some((id, None)));

        config.agents.source = AgentSource::Host;
        assert_eq!(
            Obstacle::of_choice(&config, &lock, id, AgentSource::Host),
            None
        );
    }
}
