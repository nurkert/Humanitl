//! Was der Status einer Sitzung von der Sandbox liest (GitHub #144).
//!
//! Gebaut wird der Schnappschuss in [`crate::status`]; hier wird nur
//! eingesammelt, was die Sandbox über die laufende Sitzung weiß. Isolation,
//! Ordner, Netz und Modellserver stammen aus derselben Momentaufnahme, die
//! `Sandbox{status}` beantwortet ([`Inner::consistent_plan_with`] mit dem
//! leeren Plan), damit beide nie verschieden antworten. Die Momentaufnahme
//! liest Profile von der Platte und wird deshalb nur neu gebaut, wenn sich
//! die Sitzung ändert ([`Inner::generation`]); was sich ohne das ändert
//! (Terminals, der Befund der Durchreiche), kommt bei jedem Aufruf frisch.

use std::sync::{Arc, PoisonError};

use humanitl_config::{AgentSource, SourceOrigin, effective_source};

use super::{Inner, SandboxService, lock};
use crate::status::snapshot::{AgentFacts, FolderFacts, LayerFacts, SessionFacts};
use crate::v1;

/// Was ein Start für den Status seiner Sitzung festhält.
#[derive(Debug, Clone)]
pub(super) struct StartMarks {
    /// Ob der Projektordner in einer Arbeitskopie liegt, wie der Start ihn
    /// eingehängt hat. `Status.sandbox_mode` nennt den Modus des nächsten
    /// Starts, nicht den dieser Sitzung.
    pub(super) working_copy: bool,
    /// Die obere Schicht der Arbeitskopie, deren Einträge der Status zählt;
    /// `None` ohne Arbeitskopie und unter macOS, wo die Schicht ein Klon des
    /// ganzen Projekts ist.
    layer_upper: Option<std::path::PathBuf>,
    /// Ob das Backend die Untergrenze der Isolation erfüllt.
    floor_met: bool,
    /// Warum der Ordner dieser Sitzung nicht im verlangten Modus liegt:
    /// `SANDBOX_033` für ein `auto`, das auf `direct` zurückfiel.
    notice: Option<humanitl_core::Diagnostic>,
}

impl StartMarks {
    /// Die Marken eines Starts mit dieser Schicht, oder ohne.
    pub(super) fn of(overlay: Option<&humanitl_sandbox::OverlayDirs>) -> Self {
        Self {
            working_copy: overlay.is_some(),
            layer_upper: overlay
                .filter(|_| cfg!(target_os = "linux"))
                .map(|dirs| dirs.upper.clone()),
            // Ein Backend unter der Untergrenze kommt nicht bis zum Start:
            // Die Wahl des Backends lehnt es mit `SANDBOX_035` ab.
            floor_met: true,
            notice: None,
        }
    }
}

impl Inner {
    /// Hält den Hinweis des Starts zum Ordner an der laufenden Sitzung fest
    /// (`SANDBOX_033`); `Status.sandbox_mode_notice` nennt den des nächsten
    /// Starts.
    pub(super) fn mark_folder_notice(&self, notice: &humanitl_core::Diagnostic) {
        if let Some(running) = lock(&self.running).as_mut() {
            running.marks.notice = Some(notice.clone());
        }
    }
}

/// Die Herkunft der Werte, die ein Start für seine Sitzung veröffentlicht
/// hat, und unter Umgebung und Kommandozeile die Herkunft darunter.
#[derive(Debug, Clone, Default)]
pub(super) struct SessionOrigins {
    pub(super) origins: std::collections::BTreeMap<String, humanitl_config::Origin>,
    pub(super) beneath: std::collections::BTreeMap<String, humanitl_config::Origin>,
    pub(super) level_layers: Vec<humanitl_config::LevelLayer>,
}

/// Die gemerkte Momentaufnahme einer Generation.
#[derive(Debug, Clone)]
pub(super) struct Cached {
    generation: u64,
    status: v1::sandbox_event::Status,
    agent_version: Option<String>,
}

impl SandboxService {
    /// Was der Status über die laufende Sitzung braucht; `None`, solange
    /// keine Sandbox gehalten wird. Blockiert: Ein neuer Plan liest Profile.
    #[must_use]
    pub fn status_facts(&self) -> Option<SessionFacts> {
        self.inner.status_facts()
    }
}

impl Inner {
    fn status_facts(&self) -> Option<SessionFacts> {
        let running = lock(&self.running);
        let held = running.as_ref().map(|running| {
            (
                running.work_dir.clone(),
                running.marks.working_copy,
                running.marks.layer_upper.clone(),
                running.marks.floor_met,
                running.marks.notice.clone(),
                running.terminal.detached_at(),
                running.depot_agent.is_some(),
                running.handle.id,
            )
        });
        drop(running);
        let (work_dir, working_copy, layer_upper, floor_met, notice, detached_at, depot, sandbox) =
            held?;
        let mut facts = self.facts_now(depot);
        facts.project_dir = work_dir.display().to_string();
        facts.folder.working_copy = working_copy;
        facts.folder.notice = notice.as_ref().map(crate::convert::diagnostic_to_proto);
        facts.floor_met = floor_met;
        facts.detached_at = detached_at;
        facts.layers = self.layers(&sandbox.to_string(), working_copy, layer_upper);
        Some(facts)
    }

    /// Die Tatsachen aus Momentaufnahme und Konfiguration, gleich ob eine
    /// Sandbox läuft; was nur eine laufende hat, setzt
    /// [`Inner::status_facts`].
    fn facts_now(&self, depot: bool) -> SessionFacts {
        let config = self.config();
        let (status, agent_version) = self.cached_status(&config.agent.adapter, depot);
        let origins = Arc::clone(&self.origins.read().unwrap_or_else(PoisonError::into_inner));
        let agent_id = config.agent.adapter.clone();
        let effective = effective_source(&agent_id, &config, &self.source_lock);
        let source_key = match effective.origin {
            SourceOrigin::Agent => format!("agents.{agent_id}.source"),
            SourceOrigin::AllAgents => "agents.source".to_owned(),
            _ => String::new(),
        };
        SessionFacts {
            project_id: lock(&self.project)
                .map(|project| project.to_string())
                .unwrap_or_default(),
            project_dir: status.work_dir.clone(),
            origins: origins.origins.clone(),
            beneath: origins.beneath.clone(),
            min_isolation: config.sandbox.min_isolation,
            floor_met: false,
            agent: AgentFacts {
                id: agent_id,
                source: if depot {
                    AgentSource::Depot
                } else {
                    effective.source
                },
                source_key,
                locked_by: effective.locked.map(|locked| locked.by),
                version: agent_version,
            },
            folder: FolderFacts {
                working_copy: status.sandbox_mode
                    == humanitl_config::SandboxMode::Disposable.as_str(),
                read_only: status.work_mode == "ro",
                notice: status.sandbox_mode_notice.clone(),
            },
            ask_mode: config.hold.ask_mode,
            timeout_secs: config.hold.timeout_secs,
            detached_at: None,
            layers: Vec::new(),
            llm_host: config
                .llm
                .endpoint
                .as_ref()
                .and_then(|endpoint| endpoint.host_str().map(str::to_owned)),
            sandbox: status,
        }
    }

    /// Die Momentaufnahme von `Sandbox{status}`, gemerkt je Generation, mit
    /// den Feldern, die sich ohne neue Generation ändern, frisch.
    fn cached_status(
        &self,
        agent: &str,
        depot: bool,
    ) -> (v1::sandbox_event::Status, Option<String>) {
        let generation = self.generation();
        let cached = lock(&self.status_cache)
            .as_ref()
            .filter(|cached| cached.generation == generation)
            .cloned();
        let cached = cached.unwrap_or_else(|| {
            let status = self.plan_status();
            // Die Version nur aus dem Manifest des Depots; ein Programm auf
            // dem Rechner wird dafür nie gestartet.
            let agent_version = depot
                .then(|| {
                    humanitl_sandbox::agent::depot::Depot::of(&self.paths, agent)
                        .installed()
                        .ok()
                        .map(|installed| installed.version)
                })
                .flatten();
            let fresh = Cached {
                generation,
                status,
                agent_version,
            };
            *lock(&self.status_cache) = Some(fresh.clone());
            fresh
        });
        let mut status = cached.status;
        let facts = self.running_facts();
        status.terminal_clients = facts.terminal_clients;
        status.agent_running = facts.agent_running;
        status.llm = self
            .llm_reach
            .current()
            .as_ref()
            .map(crate::convert::diagnostic_to_proto);
        (status, cached.agent_version)
    }

    /// Die Momentaufnahme, wie `Sandbox{status}` sie beantwortet.
    fn plan_status(&self) -> v1::sandbox_event::Status {
        // Ohne Projekt und ohne zuletzt benutzten Agenten (`NO_PROJECT`):
        // Ohne Ebene `agent.adapter` nennt die Momentaufnahme den ersten
        // bereiten Agenten, anders als ein `Plan` mit Ordner (GitHub #214).
        // Die Angleichung, samt gespeicherter Ordnerwahl in der Frage nach
        // der Cloud-Inferenz, ist ein eigenes Issue.
        self.consistent_plan_with(
            &v1::sandbox_request::Plan::default(),
            Ok(&super::NO_PROJECT),
            || {},
        )
        .into_iter()
        .find_map(|event| match event.event {
            Some(v1::sandbox_event::Event::Status(status)) => Some(status),
            _ => None,
        })
        .unwrap_or_default()
    }

    /// Die Schicht der laufenden Arbeitskopie und eine, die auf den Menschen
    /// wartet.
    ///
    /// Unter macOS ist die Schicht ein Klon des ganzen Projekts; ihre
    /// Einträge wären keine Änderungen. Sie steht deshalb ohne Verzeichnis
    /// da und heißt im Status „nicht gezählt", nie „keine Änderungen".
    fn layers(
        &self,
        running: &str,
        working_copy: bool,
        upper: Option<std::path::PathBuf>,
    ) -> Vec<LayerFacts> {
        let mut layers = Vec::new();
        if working_copy {
            layers.push(LayerFacts {
                key: running.to_owned(),
                dir: upper,
                reviewable: false,
                from_session_id: String::new(),
            });
        }
        let waiting = lock(&self.disposable).as_ref().map(|waiting| {
            (
                waiting.sandbox.to_string(),
                cfg!(target_os = "linux").then(|| waiting.layer.upper()),
            )
        });
        if let Some((key, dir)) = waiting
            && key != running
        {
            layers.push(LayerFacts {
                key,
                dir,
                reviewable: true,
                // Von welcher Sitzung die Schicht stammt, hält sie nicht
                // fest; geraten wird es nicht.
                from_session_id: String::new(),
            });
        }
        layers
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::PathBuf;

    use humanitl_config::{AskMode, Config, Env, Paths};
    use humanitl_core::SessionId;
    use tokio_stream::StreamExt as _;

    use super::super::{SandboxPorts, SandboxService};
    use crate::session::SessionResolver;
    use crate::status::snapshot::{Holding, Inputs, build};
    use crate::v1;

    fn service(home: &tempfile::TempDir, ask_mode: AskMode) -> SandboxService {
        let project: PathBuf = home.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let env = Env::from_pairs([
            ("HOME", home.path().display().to_string()),
            (
                "XDG_CONFIG_HOME",
                home.path().join("config").display().to_string(),
            ),
            (
                "XDG_DATA_HOME",
                home.path().join("data").display().to_string(),
            ),
            (
                "XDG_RUNTIME_DIR",
                home.path().join("run").display().to_string(),
            ),
        ]);
        let mut config = Config::default();
        config.sandbox.work_dir = Some(project);
        config.sandbox.mode = humanitl_config::SandboxMode::Direct;
        config.hold.ask_mode = ask_mode;
        config.llm.endpoint = Some("http://127.0.0.1:11434".parse().unwrap());
        SandboxService::new(
            SessionResolver::for_config(Paths::new(env), config),
            SessionId::new(),
            SandboxPorts::none(),
        )
    }

    async fn sandbox_status(service: &SandboxService) -> v1::sandbox_event::Status {
        let mut stream = service.stream(v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Status(())),
        });
        let mut last = None;
        while let Some(event) = stream.next().await {
            if let Some(v1::sandbox_event::Event::Status(status)) = event.event {
                last = Some(status);
            }
        }
        last.expect("a status")
    }

    /// Schnappschuss und `SandboxEvent.Status` derselben Sitzung sagen
    /// dasselbe über Stufe, Backend, Ordner, Netz und Modellserver.
    #[tokio::test]
    async fn the_snapshot_agrees_with_the_sandbox_status() {
        for ask_mode in [AskMode::Ui, AskMode::Terminal, AskMode::None] {
            let home = tempfile::tempdir().unwrap();
            let service = service(&home, ask_mode);
            let status = sandbox_status(&service).await;
            let inner = std::sync::Arc::clone(&service.inner);
            let facts = tokio::task::spawn_blocking(move || inner.facts_now(false))
                .await
                .unwrap();
            let snapshot = build(&Inputs {
                facts: &facts,
                holding: &Holding::default(),
                outcomes: &crate::status::snapshot::Outcomes::default(),
                paused: false,
                layers: &[],
                now: std::time::SystemTime::now(),
            });

            let isolation = snapshot.isolation.unwrap();
            assert_eq!(isolation.level, status.isolation_level);
            assert_ne!(isolation.level, v1::IsolationLevel::Unspecified as i32);
            assert_eq!(isolation.backend, status.backend);
            let folder = snapshot.folder.unwrap();
            assert_eq!(status.sandbox_mode, "direct");
            assert_eq!(folder.mode, v1::FolderMode::Direct as i32);
            let network = snapshot.network.unwrap();
            assert_eq!(network.mode, v1::NetworkMode::Ask as i32);
            assert_eq!(
                network.ask_where,
                match status.ask_mode.as_str() {
                    "none" => "",
                    other => other,
                },
                "{ask_mode:?}"
            );
            let model = snapshot.model_server.unwrap();
            assert_eq!(model.name, "127.0.0.1");
            assert!(status.llm_endpoint.contains(&model.name));
            assert_eq!(model.reach, v1::Reach::Local as i32);
            assert_eq!(model.cloud_inference, status.cloud_inference);
        }
    }
}
