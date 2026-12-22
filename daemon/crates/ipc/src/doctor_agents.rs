//! Which agents `humanitl doctor` weighs as the person's own (GitHub #265).
//!
//! The doctor used to check every known agent as if each were in use: a
//! missing isolated installation of an agent nobody picked was a `FAIL`, and
//! a program missing for installing it a warning. On a machine set up with
//! one agent that was a wall of findings around the one real problem. Here
//! the doctor learns which agents count:
//!
//! - **The default agent**: the one a start without an own choice takes,
//!   resolved like the start ([`default_agent::pick`], GitHub #200, #214):
//!   `agent.adapter` where a layer sets it, else the last used, else the
//!   first ready one, else the first of the registry. The agent line
//!   (`DOCTOR_007`), the model line (`DOCTOR_008`) and the line `inference`
//!   speak about this agent.
//! - **The agents the person picked**: every agent with its own
//!   `agents.<id>.source` in any layer. The first-run flow writes it for each
//!   agent it installs (`Agents(set_source)`), and so do `humanitl agents
//!   source` and the settings.
//!
//! - **The last used agent**: the agent of the last start, as the recorder
//!   keeps it ([`LastUsed`]).
//!
//! Where the last used agent cannot be read ([`LastUsed::Unknown`]), or the
//! configuration could not be resolved ([`DoctorAgents::default`]), every
//! agent counts as chosen: the doctor rather warns once too often than turn
//! a real problem of the agent in use into a notice.
//!
//! An agent outside all three counts as not chosen. Its line of the isolated
//! installation is at most a notice, and a program missing for installing
//! it is at most a notice ([`Stake`]). Every function iterates over the
//! adapter registry; none names an agent.

use humanitl_config::agents::{AgentSource, SourceLock, effective_source};
use humanitl_config::{Config, Paths, Resolved};
use humanitl_sandbox::agent::depot::KnownAgent;
use humanitl_sandbox::agent::depot::host_programs::Stake;

use crate::projects::proposal::{self, default_agent};

/// What the caller knows about the agent of the last start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastUsed<'a> {
    /// Read from the recorder: the agent, or `None` when no start with an
    /// agent was ever recorded.
    Known(Option<&'a str>),
    /// The recorder could not be read, so any agent may be the one in use.
    Unknown,
}

/// The agents the doctor weighs, and the configuration with the default
/// agent in place.
#[derive(Debug, Clone)]
pub struct DoctorAgents {
    /// The configuration with `agent.adapter` set to the default agent.
    config: Config,
    /// The default agent and every agent with its own `agents.<id>.source`.
    chosen: Vec<String>,
    /// Every agent whose isolated installation holds an installed version.
    installed: Vec<String>,
    /// Every chosen agent that is to come from the isolated installation and
    /// is not installed there.
    needed: Vec<String>,
    /// Whether the default agent comes from the isolated installation.
    default_isolated: bool,
    /// Whether every agent counts as chosen, because the doctor cannot tell
    /// which one is in use.
    everyone: bool,
}

/// Nothing known: every agent counts as chosen, so nothing is turned into a
/// notice. For a configuration that could not be resolved.
impl Default for DoctorAgents {
    fn default() -> Self {
        Self {
            config: Config::default(),
            chosen: Vec::new(),
            installed: Vec::new(),
            needed: Vec::new(),
            default_isolated: false,
            everyone: true,
        }
    }
}

impl DoctorAgents {
    /// The agents of `resolved` under `lock`. `last_used` is the agent of the
    /// last start with an agent on this computer, as far as the caller knows.
    ///
    /// Blocking: looks into the isolated installation and searches each
    /// agent's program on this computer, as the start proposal does.
    #[must_use]
    pub fn of(
        paths: &Paths,
        resolved: &Resolved,
        lock: &SourceLock,
        last_used: LastUsed<'_>,
    ) -> Self {
        let facts = proposal::agents(paths, &resolved.config, lock);
        let (last, everyone) = match last_used {
            LastUsed::Known(last) => (last, false),
            LastUsed::Unknown => (None, true),
        };
        let mut with_default = resolved.clone();
        default_agent::apply(
            &mut with_default,
            default_agent::pick(resolved, &facts, last).as_ref(),
        );
        let config = with_default.config;
        let default = config.agent.adapter.clone();
        let mut chosen = vec![default.clone()];
        for agent in &facts {
            let picked = everyone
                || last == Some(agent.id.as_str())
                || config
                    .agents
                    .settings(&agent.id)
                    .is_some_and(|settings| settings.source.is_some());
            if picked && !chosen.contains(&agent.id) {
                chosen.push(agent.id.clone());
            }
        }
        let installed: Vec<String> = facts
            .iter()
            .filter(|agent| agent.depot.is_ok())
            .map(|agent| agent.id.clone())
            .collect();
        let needed = facts
            .iter()
            .filter(|agent| {
                chosen.contains(&agent.id)
                    && agent.source == AgentSource::Depot
                    && !installed.contains(&agent.id)
            })
            .map(|agent| agent.id.clone())
            .collect();
        let default_isolated = effective_source(&default, &config, lock).is_depot();
        Self {
            config,
            chosen,
            installed,
            needed,
            default_isolated,
            everyone,
        }
    }

    /// Like [`DoctorAgents::of`], with the last used agent read from the
    /// recorder's database at `paths`, read-only: for `humanitl doctor`
    /// without a background service. No database means no start yet; a
    /// database that cannot be read is [`LastUsed::Unknown`].
    ///
    /// Blocking, like [`DoctorAgents::of`].
    #[must_use]
    pub fn of_recorded(paths: &Paths, resolved: &Resolved, lock: &SourceLock) -> Self {
        let last = humanitl_recorder::last_started_agent_in(&paths.db_path()).ok();
        let last_used = last
            .as_ref()
            .map_or(LastUsed::Unknown, |last| LastUsed::Known(last.as_deref()));
        Self::of(paths, resolved, lock, last_used)
    }

    /// The configuration with the default agent as `agent.adapter`.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.config
    }

    /// The default agent, as `agent.adapter` names it.
    #[must_use]
    pub fn default_agent(&self) -> &str {
        &self.config.agent.adapter
    }

    /// Whether the default agent comes from the isolated installation, so
    /// that the PATH of this computer says nothing about it (`DOCTOR_007`).
    #[must_use]
    pub const fn default_isolated(&self) -> bool {
        self.default_isolated
    }

    /// Whether `agent` is the default agent, the last used one or one the
    /// person picked; every agent, where the doctor cannot tell.
    #[must_use]
    pub fn is_chosen(&self, agent: &str) -> bool {
        self.everyone || self.chosen.iter().any(|id| id == agent)
    }

    /// What a missing install program means for `agent`: needed for a
    /// chosen agent that is to come from the isolated installation and is
    /// not installed there yet, nothing to do for one that is installed, and
    /// optional for every other.
    #[must_use]
    pub fn stake(&self, agent: &KnownAgent) -> Stake {
        if self.installed.iter().any(|id| id == agent.id) {
            Stake::Installed
        } else if self.everyone || self.needed.iter().any(|id| id == agent.id) {
            Stake::Needed
        } else {
            Stake::Optional
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use humanitl_sandbox::agent::SandboxView;
    use humanitl_sandbox::agent::depot::host_programs::HostSearch;
    use humanitl_sandbox::doctor::{DaemonFacts, LlmFacts, PROBE_LLM_COMMAND, Probe};

    use super::*;
    use crate::v1;

    fn paths(dir: &Path) -> Paths {
        Paths::new(humanitl_config::Env::from_pairs([
            ("HOME", dir.display().to_string()),
            ("PATH", dir.join("nowhere").display().to_string()),
            ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
            ("XDG_DATA_HOME", dir.join("data").display().to_string()),
            ("XDG_RUNTIME_DIR", dir.join("run").display().to_string()),
        ]))
    }

    /// An installed version of `agent` in the isolated installation,
    /// without a login.
    fn installed(paths: &Paths, agent: &str) {
        let depot = paths.agents_dir().join(agent);
        let version = depot.join("program/2.1.0");
        for dir in [
            paths.agents_dir(),
            depot.clone(),
            depot.join("program"),
            version.clone(),
            depot.join("credentials"),
        ] {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let manifest = version.join("manifest.json");
        std::fs::write(&manifest, r#"{"version":"2.1.0","signature":"verified"}"#).unwrap();
        std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink("program/2.1.0", depot.join("current")).unwrap();
    }

    fn resolved(paths: &Paths, toml: &str) -> Resolved {
        let file = paths.config_path();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, toml).unwrap();
        humanitl_config::resolve(
            &humanitl_config::ProfileSelection::default(),
            None,
            paths.env(),
            &[],
        )
        .unwrap()
    }

    /// The default agent and every agent with its own `agents.<id>.source`
    /// are chosen; `agents.source` for all of them chooses none.
    ///
    /// Mutation proof: without the loop over `agents.<id>.source` in
    /// [`DoctorAgents::of`] `codex` is not chosen and this fails.
    #[test]
    fn the_default_agent_and_the_picked_ones_are_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let resolved = resolved(
            &paths,
            "[agent]\nadapter = \"claude\"\n\n[agents]\nsource = \"depot\"\n\n\
             [agents.codex]\nsource = \"host\"\n",
        );
        let agents = DoctorAgents::of(
            &paths,
            &resolved,
            &SourceLock::none(),
            LastUsed::Known(None),
        );
        assert_eq!(agents.default_agent(), "claude");
        assert!(agents.default_isolated());
        assert!(agents.is_chosen("claude"));
        assert!(agents.is_chosen("codex"));
        assert!(!agents.is_chosen("opencode"));
        assert!(!agents.is_chosen("pi"));
        let known = |id: &str| {
            *humanitl_sandbox::agent::depot::known_agents()
                .iter()
                .find(|agent| agent.id == id)
                .unwrap()
        };
        // Chosen from the isolated installation and not installed: needed.
        assert_eq!(agents.stake(&known("claude")), Stake::Needed);
        // Chosen, but from this computer: no install of it is waiting.
        assert_eq!(agents.stake(&known("codex")), Stake::Optional);
        assert_eq!(agents.stake(&known("opencode")), Stake::Optional);

        installed(&paths, "claude");
        let agents = DoctorAgents::of(
            &paths,
            &resolved,
            &SourceLock::none(),
            LastUsed::Known(None),
        );
        assert_eq!(agents.stake(&known("claude")), Stake::Installed);
    }

    /// The agent of the last start counts as chosen, as the start would
    /// propose it; where the last start cannot be read, every agent counts
    /// as chosen, so that no real problem of the agent in use becomes a
    /// notice.
    ///
    /// Mutation proofs: without `last == Some(…)` in [`DoctorAgents::of`]
    /// `opencode` is not chosen; without `everyone` in
    /// [`DoctorAgents::is_chosen`] or [`DoctorAgents::stake`] the unknown
    /// case names `pi` as not chosen or optional. Each fails this test.
    #[test]
    fn the_last_used_agent_is_chosen_and_an_unknown_one_chooses_all() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let resolved = resolved(
            &paths,
            "[agent]\nadapter = \"claude\"\n\n[agents]\nsource = \"depot\"\n",
        );
        let known = |id: &str| {
            *humanitl_sandbox::agent::depot::known_agents()
                .iter()
                .find(|agent| agent.id == id)
                .unwrap()
        };
        let lock = SourceLock::none();

        let agents = DoctorAgents::of(&paths, &resolved, &lock, LastUsed::Known(Some("opencode")));
        assert_eq!(agents.default_agent(), "claude", "agent.adapter wins");
        assert!(agents.is_chosen("opencode"));
        assert_eq!(agents.stake(&known("opencode")), Stake::Needed);
        assert!(!agents.is_chosen("pi"));
        assert_eq!(agents.stake(&known("pi")), Stake::Optional);

        let agents = DoctorAgents::of(&paths, &resolved, &lock, LastUsed::Unknown);
        assert!(agents.is_chosen("pi"));
        assert_eq!(agents.stake(&known("pi")), Stake::Needed);

        let nothing = DoctorAgents::default();
        assert!(nothing.is_chosen("pi"));
        assert_eq!(nothing.stake(&known("pi")), Stake::Needed);
    }

    /// `humanitl doctor` without a background service reads the last used
    /// agent from the recorder's database: no database means no start yet,
    /// and a database that cannot be read makes every agent chosen.
    ///
    /// Mutation proof: [`DoctorAgents::of_recorded`] treating an unreadable
    /// database as `LastUsed::Known(None)` fails this test.
    #[test]
    fn an_unreadable_record_of_the_last_start_chooses_all() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let resolved = resolved(
            &paths,
            "[agent]\nadapter = \"claude\"\n\n[agents]\nsource = \"depot\"\n",
        );
        let lock = SourceLock::none();
        assert!(!paths.db_path().exists());
        let agents = DoctorAgents::of_recorded(&paths, &resolved, &lock);
        assert!(!agents.is_chosen("pi"), "no database, no start yet");

        std::fs::create_dir_all(paths.db_path().parent().unwrap()).unwrap();
        std::fs::write(paths.db_path(), b"this is not a database").unwrap();
        let agents = DoctorAgents::of_recorded(&paths, &resolved, &lock);
        assert!(agents.is_chosen("pi"));
    }

    /// The acceptance criterion of GitHub #265: Claude Code installed in
    /// isolation and not logged in, nothing else chosen, no npm on this
    /// computer and no `llm.endpoint`. The lines that depend on the agents,
    /// assembled as the background service does in `Doctor`, carry exactly
    /// one warning, `AGENT_009`, and no failure. `agents.source = "depot"`
    /// puts every other agent into the isolated installation as well, so
    /// their lines are there and must stay notices.
    ///
    /// The lines of the machine itself (sandbox backend, `tray`, …) depend
    /// on the computer the test runs on and are left out.
    ///
    /// Mutation proofs, each fails this test: the agent searched on this
    /// computer although it is isolated (`DOCTOR_007`), `LlmFacts::for_agent`
    /// returning `self` (`DOCTOR_008`), a not chosen agent keeping its
    /// `FAIL` (`AGENT_008`), `AGENT_021` a warning for every stake, the own
    /// provider a warning (`LLM_010`).
    #[test]
    fn claude_code_isolated_and_not_logged_in_is_the_one_warning() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        installed(&paths, "claude");
        let resolved = resolved(
            &paths,
            "[agent]\nadapter = \"claude\"\n\n[agents]\nsource = \"depot\"\n\n\
             [agents.claude]\nsource = \"depot\"\n",
        );
        assert!(resolved.config.llm.endpoint.is_none());
        let lock = SourceLock::none();
        let chosen = DoctorAgents::of(&paths, &resolved, &lock, LastUsed::Known(None));

        // This computer: the programs of an install script except npm and
        // node.
        let host = dir.path().join("host-bin");
        std::fs::create_dir_all(&host).unwrap();
        for program in [
            "curl",
            "tar",
            "gzip",
            "unzip",
            "sha256sum",
            "sha512sum",
            "bash",
        ] {
            crate::test_support::write_executable(&host.join(program), "#!/bin/sh\n");
        }
        let search = HostSearch::new(
            SandboxView::same_path(vec![host.clone()], Vec::new()),
            host.display().to_string(),
        );

        // The lines `agent` and `llm` of the machine.
        let llm = LlmFacts::from_config(None, &resolved.diagnostics, PROBE_LLM_COMMAND)
            .for_agent(chosen.config());
        let facts = Probe::new(paths.env())
            .with_root(dir.path())
            .with_agent(chosen.default_agent(), None)
            .with_isolated_agent(chosen.default_isolated())
            .collect(
                DaemonFacts::NotTried {
                    socket: dir.path().join("daemon.sock"),
                    why: "this is a test".to_owned(),
                },
                llm,
            );
        let mut report =
            crate::convert::doctor_report_to_proto(&humanitl_sandbox::doctor::run(&facts));
        report
            .checks
            .retain(|check| check.id == "agent" || check.id == "llm");
        assert_eq!(report.checks.len(), 2, "{:?}", report.checks);

        // The lines of the configuration, as in `Doctor`.
        crate::agents::insert_doctor_lines(&mut report, &paths, &resolved.config, &lock, &chosen);
        crate::cloud::insert_doctor_line(
            &mut report,
            chosen.config(),
            resolved.origin(humanitl_config::LlmCloud::KEY),
        );
        crate::agent_install::insert_doctor_line(&mut report, Some(&search), &chosen);

        let ids: Vec<&str> = report
            .checks
            .iter()
            .map(|check| check.id.as_str())
            .collect();
        for id in [
            "agent-depot-claude",
            "agent-depot-opencode",
            "inference",
            "agent_install",
        ] {
            assert!(ids.contains(&id), "{id} in {ids:?}");
        }
        let loud: Vec<&v1::DoctorCheck> = report
            .checks
            .iter()
            .filter(|check| check.status != v1::CheckStatus::Ok as i32)
            .collect();
        assert_eq!(loud.len(), 1, "{loud:#?}");
        assert_eq!(loud[0].id, "agent-depot-claude");
        assert_eq!(loud[0].status, v1::CheckStatus::Warn as i32);
        assert_eq!(loud[0].diagnostic.as_ref().unwrap().code, "AGENT_009");
        // Every other finding is a notice.
        for check in report
            .checks
            .iter()
            .filter(|check| check.id != "agent-depot-claude")
        {
            if let Some(found) = &check.diagnostic {
                assert_eq!(found.severity, v1::Severity::Info as i32, "{check:?}");
            }
        }
        let install = report
            .checks
            .iter()
            .find(|check| check.id == "agent_install")
            .unwrap();
        assert!(!install.evidence.contains("Claude Code"), "{install:?}");
    }
}
