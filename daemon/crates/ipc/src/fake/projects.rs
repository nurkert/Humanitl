//! `Projects` im Fake (HUM-532).
//!
//! Der Fake hat kein Register. Er kennt genau ein Projekt: den Ordner seiner
//! aufgezeichneten Sitzung, mit der Kennung der Sitzung als Projekt-`id`,
//! einem Lauf und laufender Sitzung. `get` nennt die Schlüssel der
//! Projektwahl mit ihren Vorgabewerten; `save_choice` schreibt nirgends hin
//! und antwortet `IPC_006`, wie der Fake bei jeder anderen Änderung, die er
//! nicht halten kann. `proposal` (HUM-536) baut die Felder mit derselben
//! Funktion wie der Daemon, aus den Vorgaben der Konfiguration, mit jedem
//! Backend und jedem Agenten vom Host verfügbar und ohne Depot.

use humanitl_config::{ProjectChoice, Sources};
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, Severity};

use super::state::{FakeState, SessionMeta};
use crate::v1;

/// Beantwortet eine Anfrage an das Register des Fakes.
///
/// # Errors
///
/// `CONFIG_003` ohne Operation und für ein Projekt, das nicht das der
/// Sitzung ist, `IPC_006` für `save_choice`.
pub(super) fn answer(
    state: &FakeState,
    request: v1::ProjectsRequest,
) -> Result<v1::ProjectsResponse, Diagnostic> {
    let running = state.sandbox().1 == v1::SandboxState::Running;
    let project = entry(&state.session(), running, state.terminal_clients()).map(|mut project| {
        if running {
            project.sandbox_id = state.sandbox().0.to_string();
        }
        project
    });
    match request.op {
        Some(v1::projects_request::Op::List(_)) => Ok(v1::ProjectsResponse {
            projects: project.into_iter().collect(),
            ..v1::ProjectsResponse::default()
        }),
        Some(v1::projects_request::Op::Get(get)) => {
            let Some(project) = project.filter(|project| {
                get.project_id == project.project_id
                    || (get.project_id.is_empty() && get.path == project.path)
            }) else {
                return Err(refused(
                    "the fake background service knows only the project of its session",
                ));
            };
            let defaults = humanitl_config::load(&Sources::empty()).ok();
            Ok(v1::ProjectsResponse {
                project: Some(project),
                choice: crate::projects::choice_fields(&ProjectChoice::new(), defaults.as_ref()),
                ..v1::ProjectsResponse::default()
            })
        }
        Some(v1::projects_request::Op::SaveChoice(_)) => {
            Err(Diagnostic::builder(codes::IPC_006, Severity::Error)
                .why("the fake background service keeps no project register to write to".to_owned())
                .build())
        }
        // HUM-533: Das eine Projekt des Fakes läuft; ein Plan nennt deshalb
        // nichts zum Löschen, nur was bleibt, und ausführen kann der Fake
        // nichts.
        Some(v1::projects_request::Op::CleanupPlan(_)) => Ok(v1::ProjectsResponse {
            plan: Some(v1::CleanupPlanView {
                not_deleted: crate::projects::NOT_DELETED.to_owned(),
                kept: project
                    .iter()
                    .map(|project| {
                        format!(
                            "The running session in {} and its requests stay.",
                            project.path
                        )
                    })
                    .collect(),
                kinds: humanitl_recorder::CleanupKind::ALL
                    .iter()
                    .map(|kind| kind.as_str().to_owned())
                    .collect(),
                ..v1::CleanupPlanView::default()
            }),
            ..v1::ProjectsResponse::default()
        }),
        Some(v1::projects_request::Op::Cleanup(_)) => {
            Err(Diagnostic::builder(codes::IPC_006, Severity::Error)
                .why("the fake background service keeps no recording to clean up".to_owned())
                .build())
        }
        Some(v1::projects_request::Op::Proposal(asked)) => proposal(project, &asked),
        // Der Fake beantwortet die Bitte an die App vor dem Register, wie der
        // Daemon (HUM-539).
        Some(v1::projects_request::Op::OpenInApp(_)) => Err(refused(
            "open_in_app goes to the connected app, not to the register",
        )),
        None => Err(refused("the request names no operation")),
    }
}

/// Die Untergrenze aller Ebenen außer der Wahl, wie im Daemon (GitHub
/// #156): die Auflösung ohne `sandbox.min_isolation` der Wahl.
fn outer_floor(
    choice: &humanitl_config::ProjectChoice,
) -> Result<humanitl_sandbox::IsolationLevel, Diagnostic> {
    let without = humanitl_config::ProjectChoice::from_pairs(
        choice
            .iter()
            .filter(|(key, _)| *key != crate::projects::proposal::MIN_ISOLATION_KEY)
            .map(|(key, value)| (key.to_owned(), value.to_owned())),
    )?;
    let resolved = humanitl_config::load(&Sources::empty().with_project_choice(Some(without)))?;
    Ok(humanitl_sandbox::IsolationLevel::from(
        resolved.config.sandbox.min_isolation,
    ))
}

/// Der Startvorschlag des Fakes für einen absoluten Ordner oder das Projekt
/// der Sitzung, mit der Teilwahl der Anfrage.
fn proposal(
    project: Option<v1::ProjectEntry>,
    asked: &v1::projects_request::Proposal,
) -> Result<v1::ProjectsResponse, Diagnostic> {
    use crate::projects::proposal::{AgentFacts, Inputs, ServerFacts};

    let known = project.filter(|project| {
        asked.project_id == project.project_id
            || (asked.project_id.is_empty() && asked.path == project.path)
    });
    let path = match &known {
        Some(project) => project.path.clone(),
        None if asked.project_id.is_empty() && asked.path.starts_with('/') => asked.path.clone(),
        None => {
            return Err(refused(
                "the fake background service proposes for an absolute folder or the project of its \
                 session",
            ));
        }
    };
    let choice = crate::projects::proposal::merged(None, &asked.values)?;
    let outer_floor = outer_floor(&choice)?;
    let mut resolved = humanitl_config::load(&Sources::empty().with_project_choice(Some(choice)))?;
    let paths = humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
        "XDG_DATA_HOME",
        "/nonexistent-humanitl-fake",
    )]));
    let agents: Vec<AgentFacts> = humanitl_sandbox::AdapterRegistry::builtin()
        .ids()
        .into_iter()
        .map(|id| {
            let mut with_agent = resolved.config.clone();
            id.clone_into(&mut with_agent.agent.adapter);
            AgentFacts {
                id: id.to_owned(),
                display_name: humanitl_sandbox::agent::depot::recipe::known(id)
                    .map_or(id, |agent| agent.display_name)
                    .to_owned(),
                source: humanitl_config::agents::AgentSource::Host,
                fixed: false,
                locked_by: None,
                host: Ok(()),
                depot: Err(Diagnostic::builder(codes::AGENT_008, Severity::Error)
                    .why(
                        "the fake background service has no agents installed in isolation"
                            .to_owned(),
                    )
                    .build()),
                own_kernel: crate::projects::proposal::own_kernel_facts(
                    &with_agent,
                    &humanitl_config::agents::SourceLock::none(),
                    id,
                ),
                cloud: crate::cloud::status(&paths, &with_agent),
            }
        })
        .collect();
    // Der Agent der Vorgabe wie im Daemon (GitHub #200); der Fake kennt
    // keinen letzten Start.
    let pick = crate::projects::proposal::default_agent::pick(&resolved, &agents, None);
    crate::projects::proposal::default_agent::apply(&mut resolved, pick.as_ref());
    let resolved = resolved;
    let config = &resolved.config;
    let backends = humanitl_sandbox::list_backends_with(
        &config.sandbox,
        humanitl_sandbox::AUTO_BACKEND,
        |_| None,
    );
    let built = crate::projects::proposal::build(&Inputs {
        resolved: &resolved,
        removed: humanitl_sandbox::refuse_removed_level(&resolved).err(),
        locks: &humanitl_config::PolicyLocks::none(),
        plan: crate::projects::proposal::assumed_plan(config),
        backends: &backends,
        outer_floor,
        agents,
        agent_rule: pick.map(|pick| pick.rule),
        servers: config
            .llm
            .servers
            .keys()
            .map(|name| ServerFacts {
                name: name.clone(),
                cloud: None,
                refusal: None,
            })
            .collect(),
        profiles: vec![crate::projects::proposal::ProfileFacts {
            name: config.sandbox.profile.clone(),
            state: Ok(()),
        }],
        cloud: crate::cloud::status(&paths, config),
    });
    let mut proposal = crate::projects::proposal::proposal(None, &path, built);
    if let Some(project) = known {
        proposal.project_id = project.project_id;
        proposal.display_name = project.display_name;
    }
    Ok(v1::ProjectsResponse {
        proposal: Some(proposal),
        ..v1::ProjectsResponse::default()
    })
}

/// Das eine Projekt des Fakes; keines, wenn die Sitzung keinen Ordner nennt.
/// Es läuft, solange die gespielte Sandbox läuft, mit den Clients an ihrem
/// Terminal (#13).
fn entry(session: &SessionMeta, running: bool, clients: u32) -> Option<v1::ProjectEntry> {
    let path = session.work_dir.trim();
    if path.is_empty() {
        return None;
    }
    let name = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .to_owned();
    Some(v1::ProjectEntry {
        project_id: session.id.to_string(),
        path: path.to_owned(),
        display_name: name,
        last_agent: "opencode".to_owned(),
        runs: 1,
        running,
        session_id: if running {
            session.id.to_string()
        } else {
            String::new()
        },
        version: 1,
        terminal_clients: if running { clients } else { 0 },
        ..v1::ProjectEntry::default()
    })
}

fn refused(why: &str) -> Diagnostic {
    Diagnostic::builder(codes::CONFIG_003, Severity::Error)
        .why(why.to_owned())
        .build()
}
