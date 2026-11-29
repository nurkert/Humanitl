//! Der Stand der gespielten Sitzung (GitHub #144): `humanitld --fake`
//! beantwortet `Sessions` aus dem Zustand seines Szenarios, damit die
//! Oberfläche (1.4a) und die Tests der Kommandozeile eine Quelle haben.
//!
//! Gebaut wird mit demselben Code wie im Daemon ([`crate::status`]); nur die
//! Quelle ist eine andere. Die Momentaufnahme der Sandbox ist dieselbe, die
//! `Sandbox{status}` des Fakes beantwortet. Der Fake kennt keine Herkunft
//! der Werte (alle stehen auf der Vorgabe), keine Arbeitskopie und kein
//! Depot.

use std::sync::Arc;

use humanitl_config::{AgentSource, Config};
use humanitl_core::Diagnostic;

use super::FakeState;
use crate::status::snapshot::{
    AgentFacts, FolderFacts, Hold, Holding, Outcomes, SessionFacts, system_time,
};
use crate::status::{StatusSource, Wakes};
use crate::v1;

/// Die Quelle des Fakes.
#[derive(Debug)]
pub(crate) struct FakeStatusSource {
    pub(crate) state: Arc<FakeState>,
}

impl StatusSource for FakeStatusSource {
    fn sessions(&self) -> Vec<SessionFacts> {
        let (_, state) = self.state.sandbox();
        if !matches!(
            state,
            v1::SandboxState::Running | v1::SandboxState::Starting
        ) {
            return Vec::new();
        }
        let Some(v1::sandbox_event::Event::Status(sandbox)) =
            super::sandbox_status_of(&self.state, state, None, None).event
        else {
            return Vec::new();
        };
        let defaults = Config::default();
        let llm_host = url::Url::parse(&sandbox.llm_endpoint)
            .ok()
            .and_then(|endpoint| endpoint.host_str().map(str::to_owned));
        vec![SessionFacts {
            project_id: String::new(),
            project_dir: sandbox.work_dir.clone(),
            origins: std::collections::BTreeMap::new(),
            beneath: std::collections::BTreeMap::new(),
            min_isolation: defaults.sandbox.min_isolation,
            // Der Fake startet nichts unter einer Untergrenze; sein Backend
            // steht auf Namensräumen über der Vorgabe.
            floor_met: true,
            agent: AgentFacts {
                id: defaults.agent.adapter.clone(),
                source: AgentSource::Host,
                source_key: String::new(),
                locked_by: None,
                version: None,
            },
            folder: FolderFacts {
                working_copy: false,
                read_only: sandbox.work_mode == "ro",
                notice: None,
            },
            ask_mode: defaults.hold.ask_mode,
            timeout_secs: defaults.hold.timeout_secs,
            detached_at: None,
            layers: Vec::new(),
            llm_host,
            sandbox,
        }]
    }

    fn holding(&self) -> Holding {
        let holds = self
            .state
            .summaries()
            .into_iter()
            .filter(|flow| flow.state == v1::FlowState::Held as i32)
            .filter_map(|flow| {
                Some(Hold {
                    deadline: system_time(flow.deadline.as_ref()?),
                    flow_id: flow.flow_id,
                    session_id: flow.session_id,
                })
            })
            .collect();
        Holding {
            holds,
            queue_bytes: self.state.hold_bytes(),
        }
    }

    fn outcomes(&self, session_id: &str, detached: Option<std::time::SystemTime>) -> Outcomes {
        // Der Fake vergisst keinen Flow; sein Ergebnis steht in den Zeilen.
        Outcomes::from_flows(&self.state.summaries(), session_id, detached)
    }

    fn paused(&self) -> bool {
        self.state.intercept_status().paused_since.is_some()
    }

    fn problems(&self) -> Vec<Diagnostic> {
        Vec::new()
    }

    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    fn wakes(&self) -> Wakes {
        Wakes::Wire(self.state.subscribe())
    }
}
