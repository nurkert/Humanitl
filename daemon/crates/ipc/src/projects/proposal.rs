//! `Projects.proposal`: der Erststart-Bildschirm als Daten (HUM-536,
//! ADR-0024 Punkt 3).
//!
//! Ein Aufruf liefert alles, was der Bildschirm zeigt: je Feld (Agent mit
//! Quelle, Ordnermodus, Isolation, Nachfragemodus, Modellserver, Profil) die
//! Optionen, die Vorgabe, ob jede Option wählbar ist und sonst warum, die
//! Sperren der Firmenvorgabe, den Hinweis auf Cloud-Inferenz und die Zeile
//! „Defaults: …" für den Weg ohne Bildschirm.
//!
//! **Die Vorgaben sind der Start, der ohne Bildschirm geschähe.** Aufgelöst
//! wird wie beim Start ([`super::check_for`]): der Ordner als Projekt mit
//! seinem Projekt-Profil, darüber die gespeicherte Projektwahl, darüber die
//! Teilwahl der Anfrage, darüber die Sperren. Modus, Backend, Profil und
//! Schreibmodus kommen aus der Vorbereitung eines `Plan` im Sandbox-Dienst
//! ([`crate::SandboxService::proposal_plan`]); eine zweite Tabelle der
//! Vorgaben gibt es nicht.
//!
//! **Die Kernel-Stufe wird nicht gestartet.** Ob ein Backend da ist, sagt
//! die Liste der Backends über das Gedächtnis der Suche, das sich `Doctor`
//! und `SandboxBackends` teilen (HUM-502), bis zur Frist des Aufrufers.
//!
//! **Prüfen ohne Speichern.** Die Teilwahl der Anfrage liegt nur für diese
//! Antwort über der gespeicherten Wahl; gespeichert wird mit `save_choice`.
//!
//! **Die Werte der Sitzung wie beim Start** (HUM-567). `Proposal.cli_overrides`
//! sind die Werte, die ein Start dieses Aufrufs als `Start.cli_overrides`
//! schickte, mit derselben Erlaubnisliste. Sie liegen auf der Ebene der
//! Kommandozeile über Wahl und Teilwahl (`projects::resolve_at_with`); die
//! Untergrenze hebt also nur, und ein Backend unter ihr nennt der Vorschlag
//! mit `SANDBOX_035` wie der Start. Die Wahl selbst wird ohne sie geprüft
//! wie beim Speichern, denn gespeichert werden sie nie: Auch die Wahl der
//! Vorgaben (`StartProposal.choice`) kommt aus dem Vorschlag ohne sie; nur
//! Felder, Befunde und die Zeile der Vorgaben zeigen den Start mit ihnen.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use humanitl_config::agents::{AgentSource, SourceLock, SourceOrigin, effective_source};
use humanitl_config::{Config, Env, Origin, Paths, ProjectChoice, Resolved, SandboxMode};
use humanitl_core::block::sanitize_note;
use humanitl_core::diagnostics::codes::{AGENT_001, AGENT_009, AGENT_015};
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_recorder::{ProjectRow, Recorder};
use humanitl_sandbox::agent::depot::host_programs::HostSearch;
use humanitl_sandbox::agent::depot::node_gate;
use humanitl_sandbox::agent::depot::{Depot, KnownAgent};
use humanitl_sandbox::{
    AUTO_BACKEND, AdapterRegistry, AgentAdapter, BackendEntry, BackendSearches,
};

use super::{Context, ProjectIdentity, blocking, check_for, refused};
use crate::v1;

pub mod default_agent;
mod fields;

pub use fields::{
    AGENT, AGENT_SOURCE, ASK_MODE, AgentFacts, Built, DISPOSABLE, FOLDER_MODE, ISOLATION, Inputs,
    KERNEL, LLM_SERVER, MIN_ISOLATION_KEY, NAMESPACES, OwnKernelFacts, POLICY, PROFILE, PlanFacts,
    ProfileFacts, READ_ONLY, READ_WRITE, SYSTEM_LEVEL, ServerFacts, build,
};

/// Was einem Backend auf dem System fehlt, oder nichts.
pub type MissingOnSystem = Arc<dyn Fn(&'static str) -> Option<Diagnostic> + Send + Sync>;

/// Woher der Vorschlag weiß, welche Backends es gibt.
#[derive(Clone)]
pub enum BackendFacts {
    /// Das Gedächtnis der Suche im Daemon, bis zur Frist des Aufrufers
    /// (`grpc-timeout`); eine Suche, die dann noch läuft, ist „wird geprüft"
    /// (`DOCTOR_012`) und die Stufe nicht wählbar.
    Searches {
        /// Das Gedächtnis, geteilt mit `Doctor` und `SandboxBackends`.
        searches: BackendSearches,
        /// Die Frist; `None` wartet auf jede Suche.
        deadline: Option<Instant>,
    },
    /// Eine gegebene Antwort je Backend: der Fake und Tests, die ein
    /// System ohne `/dev/kvm` spielen.
    Given(MissingOnSystem),
}

impl Default for BackendFacts {
    fn default() -> Self {
        Self::Searches {
            searches: BackendSearches::new(),
            deadline: None,
        }
    }
}

impl std::fmt::Debug for BackendFacts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Searches { deadline, .. } => f
                .debug_struct("Searches")
                .field("deadline", deadline)
                .finish_non_exhaustive(),
            Self::Given(_) => f.write_str("Given"),
        }
    }
}

impl BackendFacts {
    /// Die Backends, gemessen an der Gruppe `sandbox` und der Anforderung
    /// des Sandbox-Profils. Blockierend bis zur Frist.
    fn list(&self, config: &Config, profile_backend: &str, paths: &Paths) -> Vec<BackendEntry> {
        match self {
            Self::Searches { searches, deadline } => humanitl_sandbox::list_backends_within(
                &config.sandbox,
                profile_backend,
                paths,
                searches,
                *deadline,
            ),
            Self::Given(missing) => {
                humanitl_sandbox::list_backends_with(&config.sandbox, profile_backend, |name| {
                    missing(name)
                })
            }
        }
    }
}

/// Was der Vorschlag über `Context` hinaus braucht.
#[derive(Debug, Clone, Default)]
pub struct Ports {
    /// Woher die Liste der Backends kommt.
    pub backends: BackendFacts,
    /// Die Sperre der Quelle der Agenten (HUM-518).
    pub source_lock: SourceLock,
}

/// Beantwortet `proposal`.
///
/// # Errors
///
/// `CONFIG_003` ohne Ordner, für einen relativen, fehlenden oder ersetzten
/// und für ein unbekanntes Projekt; `CONFIG_024` für eine gespeicherte Wahl,
/// die nicht mehr lädt, und für eine Teilwahl, die nicht gälte (fremder
/// Schlüssel, gesperrter Wert, Untergrenze); die Befunde des Ladens.
pub(crate) async fn answer(
    ctx: &Context,
    recorder: &Recorder,
    asked: v1::projects_request::Proposal,
) -> Result<v1::ProjectsResponse, Diagnostic> {
    let overrides = session_values(&asked.cli_overrides)?;
    let (row, path) = target(recorder, &asked).await?;
    let choice = merged(row.as_ref(), &asked.values)?;
    // Der Agent des letzten Starts auf diesem Rechner (GitHub #200).
    let last_used = recorder
        .last_started_agent()
        .await
        .map_err(humanitl_recorder::RecorderError::into_diagnostic)?;
    let ctx = ctx.clone();
    let proposal = blocking("Projects", move || {
        let asked = Asked {
            row: row.as_ref(),
            path: &path,
            last_used: last_used.as_deref(),
        };
        propose(&ctx, &asked, &choice, &overrides)
    })
    .await??;
    Ok(v1::ProjectsResponse {
        proposal: Some(proposal),
        ..v1::ProjectsResponse::default()
    })
}

/// Die Werte der Sitzung einer Anfrage (HUM-567): derselbe getrimmte Pfad
/// und derselbe ungetrimmte Wert wie beim Start, jeder Pfad gegen dieselbe
/// Erlaubnisliste ([`crate::session::check_override_key`]).
///
/// # Errors
///
/// `CONFIG_003` für einen Pfad, den eine Sitzung nicht setzt.
pub fn session_values(
    overrides: &[v1::sandbox_request::CliOverride],
) -> Result<Vec<(String, String)>, Diagnostic> {
    overrides
        .iter()
        .map(|entry| {
            let path = entry.path.trim();
            crate::session::check_override_key(path)?;
            Ok((path.to_owned(), entry.value.clone()))
        })
        .collect()
}

/// Die Auflösung eines Starts in `path` mit dieser Wahl und diesen Werten
/// der Sitzung (HUM-567): die Wahl geprüft wie beim Speichern
/// ([`check_for`], ohne die Werte), darüber die Werte auf der Ebene der
/// Kommandozeile.
///
/// # Errors
///
/// Die Befunde von [`check_for`] und des Ladens mit den Werten.
fn resolve_with_session(
    ctx: &Context,
    path: &str,
    choice: &ProjectChoice,
    overrides: &[(String, String)],
    left_open: bool,
) -> Result<Resolved, Diagnostic> {
    // Fehlt das Backend, weil es die entfallene Stufe war, gälte die
    // Untergrenze der Wahl gegen eines, das niemand gewählt hat.
    let check = if left_open {
        super::check_layers
    } else {
        check_for
    };
    let checked = check(
        &ctx.paths,
        &ctx.locks,
        &ctx.proposal.source_lock,
        path,
        choice,
    )?;
    if overrides.is_empty() {
        return Ok(checked);
    }
    super::resolve_at_with(&ctx.paths, &ctx.locks, path, Some(choice), overrides)
}

/// Die Wahl ohne die entfallene Isolationsstufe, mit dem Befund dazu (GitHub
/// #297): Der Vorschlag soll die Felder zeigen, in denen neu gewählt wird,
/// statt an der alten Wahl zu scheitern. Gespeichert und gestartet wird sie
/// weiter nicht ([`check_for`]).
///
/// # Errors
///
/// Die Befunde des Ladens.
fn without_removed_level(
    ctx: &Context,
    path: &str,
    choice: &ProjectChoice,
) -> Result<(ProjectChoice, Option<Diagnostic>), Diagnostic> {
    if !super::names_removed_level(choice) {
        return Ok((choice.clone(), None));
    }
    let with = super::resolve_at(&ctx.paths, &ctx.locks, path, Some(choice))?;
    let found = humanitl_sandbox::refuse_removed_level(&with).err();
    let rest = ProjectChoice::from_pairs(
        choice
            .iter()
            .filter(|(key, _)| *key != super::BACKEND_KEY)
            .map(|(key, value)| (key.to_owned(), value.to_owned())),
    )?;
    Ok((rest, found))
}

/// Der Ordner und, wenn das Register ihn kennt, seine Zeile.
async fn target(
    recorder: &Recorder,
    asked: &v1::projects_request::Proposal,
) -> Result<(Option<ProjectRow>, String), Diagnostic> {
    if !asked.project_id.trim().is_empty() {
        let row = super::lookup(recorder, &asked.project_id).await?;
        if row.replaced_at.is_some() {
            return Err(refused(format!(
                "the project {} was replaced by another folder at the same path; ask for the \
                 folder instead",
                row.id
            )));
        }
        let path = row.path.clone();
        return Ok((Some(row), path));
    }
    // Der Pfad, wie er kam: `repo ` und `repo` sind zwei Ordner (HUM-538).
    let given = asked.path.as_str();
    if given.is_empty() || !Path::new(given).is_absolute() {
        return Err(refused(
            "a proposal is for a project id or an absolute folder".to_owned(),
        ));
    }
    let identity = ProjectIdentity::of(Path::new(given)).map_err(|err| {
        refused(format!(
            "{} is no folder a project can start in ({err})",
            sanitize_note(given)
        ))
    })?;
    let row = recorder
        .current_project_at(identity.path_text(), Some((identity.dev, identity.ino)))
        .await
        .map_err(humanitl_recorder::RecorderError::into_diagnostic)?
        // Ein anderer Ordner am alten Pfad ist ein neues Projekt (HUM-532).
        .filter(|row| {
            row.dev
                .zip(row.ino)
                .is_none_or(|known| known == (identity.dev, identity.ino))
        });
    Ok((row, identity.path_text()))
}

/// Die gespeicherte Wahl mit der Teilwahl darüber: Schlüssel für Schlüssel,
/// ein leerer Wert nimmt den Schlüssel heraus.
///
/// # Errors
///
/// `CONFIG_024` für eine gespeicherte Wahl, die nicht lädt, und für einen
/// Schlüssel außerhalb der Liste.
pub fn merged(
    row: Option<&ProjectRow>,
    values: &[v1::ChoiceValue],
) -> Result<ProjectChoice, Diagnostic> {
    let stored = row
        .and_then(|row| row.choice.as_deref())
        .map(ProjectChoice::from_json)
        .transpose()?
        .unwrap_or_default();
    let mut pairs: BTreeMap<String, String> = stored
        .iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    for value in values {
        let key = value.key.trim().to_owned();
        let text = value.value.trim();
        if text.is_empty() {
            pairs.remove(&key);
        } else {
            pairs.insert(key, text.to_owned());
        }
    }
    ProjectChoice::from_pairs(pairs)
}

/// Wofür ein Vorschlag gilt: der Ordner, seine Zeile im Register, und der
/// Agent des letzten Starts auf diesem Rechner (GitHub #200).
#[derive(Debug, Clone, Copy)]
struct Asked<'a> {
    /// Die Zeile des Ordners, wenn das Register ihn kennt.
    row: Option<&'a ProjectRow>,
    /// Der Ordner.
    path: &'a str,
    /// Der Adapter des letzten Starts auf diesem Rechner.
    last_used: Option<&'a str>,
}

/// Der Vorschlag für diesen Ordner mit dieser Wahl und diesen Werten der
/// Sitzung. Blockierend.
fn propose(
    ctx: &Context,
    asked: &Asked<'_>,
    choice: &ProjectChoice,
    overrides: &[(String, String)],
) -> Result<v1::StartProposal, Diagnostic> {
    let (row, path) = (asked.row, asked.path);
    let given = choice;
    let (choice, removed) = without_removed_level(ctx, path, given)?;
    let choice = &choice;
    let mut resolved = resolve_with_session(ctx, path, choice, overrides, removed.is_some())?;
    let removed = removed.or_else(|| humanitl_sandbox::refuse_removed_level(&resolved).err());
    // Die Tatsachen der Agenten hängen nicht am gewählten Adapter (jeder
    // wird mit seiner eigenen Kennung gemessen); aus ihnen und dem letzten
    // Start wählt die Vorgabe den Agenten, wenn keine Ebene ihn setzt
    // (GitHub #200). Alles danach, Plan, Quelle und Cloud-Hinweis, sieht
    // diesen Agenten.
    let agent_facts = agents(&ctx.paths, &resolved.config, &ctx.proposal.source_lock);
    let pick = default_agent::pick(&resolved, &agent_facts, asked.last_used);
    default_agent::apply(&mut resolved, pick.as_ref());
    let resolved = resolved;
    let config = &resolved.config;
    let stored = row.is_some_and(|row| row.choice.is_some());
    let all_set = resolved
        .origin("agents.source")
        .is_some_and(|origin| *origin != Origin::Default);
    let searched = match &ctx.proposal.backends {
        BackendFacts::Searches { searches, deadline } => Some((searches, *deadline)),
        BackendFacts::Given(_) => None,
    };
    // Der Ordner-Test eines Starts gegen den wirklich erklärten
    // `sandbox.work_dir`: Die Auflösung oben trägt den gefragten Ordner
    // selbst als `sandbox.work_dir`, und gegen sie gälte jeder Ordner als
    // erklärt (HUM-538).
    let plan =
        super::check_project_folder(&ctx.paths, &ctx.locks, Path::new(path)).and_then(|()| {
            ctx.sandbox.as_ref().map_or_else(
                || assumed_plan(config),
                |sandbox| sandbox.proposal_plan(config, Path::new(path), searched),
            )
        });
    let profile_backend = match (&ctx.sandbox, &plan) {
        (Some(sandbox), Ok(plan)) => sandbox
            .profile_backend(&plan.profile)
            .unwrap_or_else(|_| AUTO_BACKEND.to_owned()),
        _ => AUTO_BACKEND.to_owned(),
    };
    let backends = ctx
        .proposal
        .backends
        .list(config, &profile_backend, &ctx.paths);
    let profiles = ctx.sandbox.as_ref().map_or_else(
        || {
            vec![ProfileFacts {
                name: config.sandbox.profile.clone(),
                state: Ok(()),
            }]
        },
        crate::SandboxService::sandbox_profiles,
    );
    let outer_floor = outer_floor(ctx, path, choice, overrides, &resolved);
    let inputs = Inputs {
        resolved: &resolved,
        removed: removed.clone(),
        locks: &ctx.locks,
        plan,
        backends: &backends,
        outer_floor,
        agents: agent_facts
            .into_iter()
            .map(|mut facts| {
                // Eine gespeicherte Wahl ohne Quelle (vor #15) startet mit der
                // wirksamen Quelle; der Vorschlag zeigt genau diesen Start.
                // Ob `agents.source` gesetzt ist, sagt seine Herkunft, nicht
                // sein Wert: Auch ein ausdrückliches `host` steht fest.
                facts.fixed |= stored || all_set;
                facts
            })
            .collect(),
        agent_rule: pick.as_ref().map(|pick| pick.rule),
        servers: servers(ctx, path, choice, overrides, &resolved, pick.as_ref()),
        profiles,
        cloud: crate::cloud::status(&ctx.paths, config),
    };
    let mut built = build(&inputs);
    keep_unedited(&mut built, choice, removed.is_some());
    // Die Wahl zum Speichern kommt ohne die Werte der Sitzung (HUM-567):
    // Sie gelten für einen Lauf, nicht für das Projekt. Ein Client, der die
    // Vorgaben speichert, schriebe sonst etwa das Backend dieses Aufrufs in
    // die Projektwahl. Die Felder zeigen den Start mit ihnen.
    if !overrides.is_empty() {
        let shown = source_pair_of(&built, &config.agent.adapter);
        built.choice = propose(ctx, asked, given, &[])?.choice;
        // Der Agent eines Aufrufs (`humanitl go claude`) gilt nur für diesen
        // Start, seine Quelle aber für das Projekt (#15): Ohne ihr Paar
        // startete die gespeicherte Wahl ihn aus der wirksamen Quelle, nicht
        // aus der gezeigten.
        if let Some(pair) = shown {
            match built.choice.iter_mut().find(|known| known.key == pair.key) {
                Some(known) => known.value = pair.value,
                None => built.choice.push(pair),
            }
        }
    }
    Ok(proposal(row, path, built))
}

/// Die Untergrenze aller Ebenen außer der Projektwahl (GitHub #156): die
/// Auflösung ohne `sandbox.min_isolation` der Wahl, mit den Werten der
/// Sitzung. Lässt sie sich nicht bilden, gilt die Untergrenze mit der Wahl;
/// die ist nie niedriger, und so wird keine Stufe still wählbar.
fn outer_floor(
    ctx: &Context,
    path: &str,
    choice: &ProjectChoice,
    overrides: &[(String, String)],
    resolved: &Resolved,
) -> humanitl_sandbox::IsolationLevel {
    let with_choice = humanitl_sandbox::IsolationLevel::from(resolved.config.sandbox.min_isolation);
    if choice.get(MIN_ISOLATION_KEY).is_none() {
        return with_choice;
    }
    let Ok(without) = ProjectChoice::from_pairs(
        choice
            .iter()
            .filter(|(key, _)| *key != MIN_ISOLATION_KEY)
            .map(|(key, value)| (key.to_owned(), value.to_owned())),
    ) else {
        return with_choice;
    };
    super::resolve_at_with(&ctx.paths, &ctx.locks, path, Some(&without), overrides)
        .map_or(with_choice, |outer| {
            humanitl_sandbox::IsolationLevel::from(outer.config.sandbox.min_isolation)
        })
}

/// Schlüssel der Wahl, die kein Feld des Bildschirms schreibt (heute
/// `sandbox.min_isolation`), bleiben in der Wahl der Vorgaben: Wer die
/// Vorgaben unverändert speichert, verliert sie sonst still. Dasselbe gilt für
/// die Untergrenze, solange das Feld der Isolation wegen der entfallenen Stufe
/// keine Vorgabe hat (`left_open`).
fn keep_unedited(built: &mut Built, choice: &ProjectChoice, left_open: bool) {
    let edited: Vec<String> = built
        .fields
        .iter()
        .flat_map(|field| field.keys.iter().cloned())
        .filter(|key| !(left_open && key == MIN_ISOLATION_KEY))
        .collect();
    built.choice.extend(
        choice
            .iter()
            .filter(|(key, _)| !edited.iter().any(|edited| edited == key))
            .map(|(key, value)| v1::ChoiceValue {
                key: key.to_owned(),
                value: value.to_owned(),
            }),
    );
}

/// Der Vorschlag mit Ordner, Name und Kennung.
#[must_use]
pub fn proposal(row: Option<&ProjectRow>, path: &str, built: Built) -> v1::StartProposal {
    let name = row.map_or_else(
        || {
            Path::new(path).file_name().map_or_else(
                || path.to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
        },
        |row| row.display_name.clone(),
    );
    v1::StartProposal {
        path: sanitize_note(path),
        display_name: sanitize_note(&name),
        project_id: row.map(|row| row.id.to_string()).unwrap_or_default(),
        has_choice: row.is_some_and(|row| row.choice.is_some()),
        fields: built.fields,
        choice: built.choice,
        defaults_line: sanitize_note(&built.defaults_line),
        diagnostics: built.diagnostics,
        cloud_inference: built.cloud,
    }
}

/// Was ein Daemon ohne Sandbox-Dienst (der Fake, Tests) als Plan annimmt:
/// das Backend aus der Wahl ohne Suche, der Modus der Konfiguration, eine
/// Wegwerf-Schicht, wo sie gewünscht ist.
///
/// # Errors
///
/// Die Befunde der Wahl des Backends (`SANDBOX_035`, `SANDBOX_036`,
/// `SANDBOX_048`).
pub fn assumed_plan(config: &Config) -> Result<PlanFacts, Diagnostic> {
    let chosen = humanitl_sandbox::choose_backend(&config.sandbox, AUTO_BACKEND)?;
    Ok(PlanFacts {
        isolation: chosen.isolation,
        mode: if config.sandbox.mode == SandboxMode::Direct {
            SandboxMode::Direct
        } else {
            SandboxMode::Disposable
        },
        mode_notice: None,
        work_mode: config.sandbox.work_mode,
        profile: config.sandbox.profile.clone(),
        disposable: Ok(()),
    })
}

/// Je Adapter, woher sein Programm käme: die wirksame Quelle, ob es auf dem
/// Host liegt, ob das Depot es hält, und der Hinweis auf Cloud-Inferenz.
/// Ob die Quelle fest steht ([`AgentFacts::fixed`]), trägt der Aufrufer aus
/// der Auflösung nach. Blockierend: sieht in Verzeichnisse.
#[must_use]
pub fn agents(paths: &Paths, config: &Config, lock: &SourceLock) -> Vec<AgentFacts> {
    agents_in(&AdapterRegistry::builtin(), paths, config, lock)
}

/// Wie [`agents`], für die Adapter eines Registers (GitHub #197): Ein Agent
/// steht im Vorschlag, weil sein Adapter im Register steht, mit dem Namen
/// aus seiner Beschreibung, ohne eine zweite Liste.
#[must_use]
pub fn agents_in(
    registry: &AdapterRegistry,
    paths: &Paths,
    config: &Config,
    lock: &SourceLock,
) -> Vec<AgentFacts> {
    let programs = crate::agent_install::configured_session_search(paths, config);
    registry
        .ids()
        .into_iter()
        .filter_map(|id| registry.get(id))
        .map(|adapter| agent_facts_of(paths, config, lock, adapter, programs.as_ref()))
        .collect()
}

/// Das Paar `agents.<adapter>.source` der Wahl der gezeigten Vorgaben, wenn
/// sie eines trägt.
fn source_pair_of(built: &Built, adapter: &str) -> Option<v1::ChoiceValue> {
    let key = format!("agents.{adapter}.source");
    built.choice.iter().find(|pair| pair.key == key).cloned()
}

/// Die Tatsachen eines Agenten aus der Beschreibung seines Adapters.
fn agent_facts_of(
    paths: &Paths,
    config: &Config,
    lock: &SourceLock,
    adapter: &dyn AgentAdapter,
    programs: Option<&HostSearch>,
) -> AgentFacts {
    let known = &adapter.descriptor().known;
    let id = known.id;
    let program = known.program;
    let mut with_agent = config.clone();
    id.clone_into(&mut with_agent.agent.adapter);
    let effective = effective_source(id, config, lock);
    AgentFacts {
        id: id.to_owned(),
        display_name: known.display_name.to_owned(),
        source: effective.source,
        // Jede gesetzte Quelle steht fest, aus welcher Ebene auch immer
        // (`config.toml`, Umgebung, Wahl, Sperre); vorgewählt wird nur eine
        // ungesetzte (#15).
        fixed: effective.origin != SourceOrigin::Default,
        locked_by: effective.locked.map(|locked| locked.by),
        host: host_program(paths.env(), config, program),
        depot: depot_state(
            paths,
            known,
            crate::agents::misses_sign_in(paths, config, adapter),
            programs,
        ),
        own_kernel: own_kernel_facts(config, lock, id),
        cloud: crate::cloud::status(paths, &with_agent),
    }
}

/// Was dem Agenten `id` je Quelle auf der Stufe „Eigener Kernel" im Weg
/// steht, nach derselben Regel wie die Ablehnung des Starts (GitHub #321).
/// Ohne Schritt: Quelle und Stufe stehen auf demselben Bildschirm zur Wahl.
#[must_use]
pub fn own_kernel_facts(config: &Config, lock: &SourceLock, id: &str) -> OwnKernelFacts {
    let of = |source| {
        humanitl_sandbox::agent::depot::own_kernel::Obstacle::of_choice(config, lock, id, source)
            .map(|obstacle| obstacle.finding(None))
    };
    OwnKernelFacts {
        host: of(AgentSource::Host),
        depot: of(AgentSource::Depot),
    }
}

/// Ob das Programm eines Agenten auf dem Host liegt: `agent.command`, wenn
/// gesetzt, sonst der Programmname im `PATH` des Daemons und in den
/// Programmordnern des Nutzers (HUM-278). `agent.command` ersetzt die
/// Kommandozeile jedes Adapters (der Start setzt es ohne Blick auf den
/// Adapter, `with_command_override`); ein anderer Adapter startet also
/// dasselbe Kommando, und so wird er auch geprüft.
pub(crate) fn host_program(env: &Env, config: &Config, program: &str) -> Result<(), Diagnostic> {
    let command = config
        .agent
        .command
        .as_ref()
        .and_then(|command| command.first())
        .map_or(program, String::as_str);
    let dirs = humanitl_sandbox::agent::locate::search_dirs(
        env.non_empty("PATH").map(OsStr::new),
        env.non_empty("HOME").map(Path::new),
    );
    let found = if Path::new(command).is_absolute() {
        humanitl_sandbox::agent::is_executable_file(Path::new(command))
    } else {
        dirs.iter()
            .filter(|dir| dir.is_absolute())
            .any(|dir| humanitl_sandbox::agent::is_executable_file(&dir.join(command)))
    };
    if found {
        return Ok(());
    }
    Err(Diagnostic::builder(AGENT_001, Severity::Blocking)
        .why(format!(
            "{} is not on this computer: neither in the PATH of the background service nor in the program \
             folders of the user",
            sanitize_note(command)
        ))
        .fix(FixAction::CopyCommand(
            humanitl_sandbox::agent::locate::agent_command_fix(program),
        ))
        .build())
}

/// Ob das Depot den Agenten hält: ein Rezept, eine installierte Version, die
/// auf dem Node.js dieses Rechners läuft, wo sie eines braucht (GitHub #307,
/// gesucht mit `programs`), und als Hinweis, ob ihm eine Anmeldung fehlt.
/// Das (`misses_sign_in`) entscheidet dieselbe Regel wie im Status der
/// Agenten ([`crate::agents::misses_sign_in`], GitHub #320).
fn depot_state(
    paths: &Paths,
    agent: &KnownAgent,
    misses_sign_in: bool,
    programs: Option<&HostSearch>,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    let id = agent.id;
    if agent.recipe.is_none() {
        return Err(Diagnostic::builder(AGENT_015, Severity::Blocking)
            .why(format!(
                "the adapter of {} brings no recipe for the isolated installation yet",
                agent.display_name
            ))
            .build());
    }
    let depot = Depot::of(paths, id);
    let installed = depot.installed()?;
    if let Some(found) = programs.and_then(|programs| {
        node_gate::installed_finding(agent, &depot, &installed.version, programs)
    }) {
        return Err(found);
    }
    if !misses_sign_in {
        return Ok(Vec::new());
    }
    Ok(vec![
        Diagnostic::builder(AGENT_009, Severity::Warning)
            .why(format!(
                "the isolated installation holds {} and no login for it; the agent asks for one in the session",
                agent.display_name
            ))
            .fix(FixAction::CopyCommand(format!(
                "humanitl agents login {id}"
            )))
            .build(),
    ])
}

/// Die gespeicherten Server, je mit dem Hinweis auf Cloud-Inferenz einer
/// Sitzung, die ihn wählt: aufgelöst wie beim Start mit `llm.server` in der
/// Wahl, weil erst das Laden den Eintrag an die flachen Schlüssel setzt.
fn servers(
    ctx: &Context,
    path: &str,
    choice: &ProjectChoice,
    overrides: &[(String, String)],
    resolved: &Resolved,
    pick: Option<&default_agent::AgentPick>,
) -> Vec<ServerFacts> {
    let mut names: Vec<String> = resolved.config.llm.servers.keys().cloned().collect();
    if let Some(chosen) = resolved
        .config
        .llm
        .choice
        .as_ref()
        .filter(|chosen| chosen.known)
        && !names.contains(&chosen.name)
    {
        names.push(chosen.name.clone());
    }
    let default = resolved
        .config
        .llm
        .choice
        .as_ref()
        .map(|chosen| chosen.name.clone());
    names
        .into_iter()
        .map(|name| {
            let pairs = choice
                .iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .filter(|(key, _)| key != humanitl_config::servers::SERVER)
                .chain([(humanitl_config::servers::SERVER.to_owned(), name.clone())]);
            // Mit dem Agenten der Vorgabe wie die Felder (GitHub #200): Ob
            // die Inferenz hinausgeht, hängt auch am Agenten.
            let with = ProjectChoice::from_pairs(pairs)
                // Geprüft ist die Wahl schon; hier zählt nur der Server.
                .and_then(|with| resolve_with_session(ctx, path, &with, overrides, true))
                .ok()
                .map(|mut with| {
                    default_agent::apply(&mut with, pick);
                    with
                });
            let cloud = with
                .as_ref()
                .and_then(|with| crate::cloud::status(&ctx.paths, &with.config));
            // Wie der Start (`SessionResolver::resolve`): eine Wahl des
            // Projekt-Profils, die für diesen Ordner nicht bestätigt ist, hält
            // ihn auf (`CONFIG_022`). Für die Vorgabe gilt die Auflösung ohne
            // Bildschirm, für jede andere Option die mit ihr in der Wahl.
            let refusal = if default.as_deref() == Some(name.as_str()) {
                humanitl_config::assign::unconfirmed(&ctx.paths, &resolved.config.llm)
            } else {
                with.and_then(|with| {
                    humanitl_config::assign::unconfirmed(&ctx.paths, &with.config.llm)
                })
            };
            ServerFacts {
                name,
                cloud,
                refusal,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
