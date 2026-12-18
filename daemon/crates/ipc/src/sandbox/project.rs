//! Der Start und das Projektregister (HUM-532, ADR-0024 Punkt 1).
//!
//! Drei Schritte gehören zu jedem Start, und alle drei stehen hier:
//!
//! 1. **Kein Start ohne Projekt.** Nennt weder die Anfrage einen Ordner noch
//!    `sandbox.work_dir`, lehnt der Start mit `SANDBOX_053` ab, bevor eine
//!    Sandbox entsteht und bevor das Register etwas einträgt. Das
//!    Arbeitsverzeichnis des Daemons ist nie die Vorgabe
//!    ([`Inner::work_dir`]).
//! 2. **Die Projektwahl des Ordners**, wenn das Register ihn kennt: aus der
//!    aktuellen Zeile an seinem Pfad, aber nur, wenn Gerät und Inode noch
//!    die des ersten Starts sind. Ein anderer Ordner am alten Ort ist ein
//!    neues Projekt und startet ohne die Wahl des alten. Eine Wahl, die
//!    nicht lädt, ist `CONFIG_024` und hält den Start auf.
//! 3. **Der Eintrag**, sobald die Sandbox läuft: anlegen, ersetzen oder
//!    hochzählen, und die Sitzung bekommt im selben Schritt die
//!    `project_id`.

use std::time::SystemTime;

use humanitl_config::{PolicyLocks, ProjectChoice};
use humanitl_core::diagnostics::codes::{
    CONFIG_003, IPC_006, RECORDER_003, SANDBOX_042, SANDBOX_053,
};
use humanitl_core::{Diagnostic, FixAction, ProjectId, Severity};
use humanitl_recorder::{ProjectStart, RecorderError};
use tokio::sync::mpsc;

use super::{Inner, SandboxService, diagnostic_event, lock, status_event};
use crate::projects::{ProjectActivity, ProjectIdentity};
use crate::v1;
use std::sync::Arc;

/// Was ein Start über sein Projekt weiß, bevor er auflöst.
#[derive(Debug, Clone, Default)]
pub(super) struct StartProject {
    /// Der Ordner, wie das Register ihn erkennt; `None`, wenn er sich nicht
    /// lesen lässt (dann scheitert der Start ohnehin am Ordner).
    pub(super) identity: Option<ProjectIdentity>,
    /// Die Projektwahl aus dem Register, falls der Ordner bekannt ist.
    pub(super) choice: Option<ProjectChoice>,
    /// Der Agent des letzten Starts auf diesem Rechner (GitHub #200): Ohne
    /// Ebene, die `agent.adapter` setzt, wählt der Start ihn wie der
    /// Startvorschlag ([`crate::projects::proposal::default_agent`]).
    pub(super) last_agent: Option<String>,
    /// Ob der Start einen eigenen Befehl ausführt (`Start.command`): Dann
    /// lief kein Agent, und der Start trägt keinen ins Register ein.
    pub(super) own_command: bool,
}

impl Inner {
    /// Der Ordner dieses Starts und seine Projektwahl.
    ///
    /// # Errors
    ///
    /// `SANDBOX_053` ohne Ordner; `CONFIG_024` für eine gespeicherte Wahl,
    /// die nicht mehr lädt; der Befund der Aufzeichnung, wenn das Register
    /// sich nicht lesen lässt. Ohne die Wahl zu starten, die ein Mensch
    /// getroffen hat, wäre ein stiller Verzicht auf sie; der Start hält
    /// deshalb an.
    pub(super) async fn start_project(
        &self,
        plan: &v1::sandbox_request::Plan,
    ) -> Result<StartProject, Diagnostic> {
        let config = self.config();
        let dir = self.work_dir(&config, &self.pending_choice(), plan);
        if dir.as_os_str().is_empty() {
            return Err(no_project_folder());
        }
        self.project_in(&dir).await
    }

    /// [`Inner::start_project`] for this folder: its identity and its saved
    /// choice, checked against the resolution of this folder.
    ///
    /// # Errors
    ///
    /// As [`Inner::start_project`], without `SANDBOX_053`.
    pub(super) async fn project_in(
        &self,
        dir: &std::path::Path,
    ) -> Result<StartProject, Diagnostic> {
        let identity = ProjectIdentity::of(dir).ok();
        let choice = match (self.recorder.as_ref(), identity.as_ref()) {
            (Some(recorder), Some(identity)) => {
                let row = recorder
                    .current_project_at(identity.path_text(), Some((identity.dev, identity.ino)))
                    .await
                    .map_err(RecorderError::into_diagnostic)?;
                // Ein anderer Ordner am alten Pfad: ein neues Projekt, ohne
                // die Wahl des alten (HUM-532, Wiedererkennen).
                let same_folder = row.as_ref().is_some_and(|row| {
                    row.dev
                        .zip(row.ino)
                        .is_none_or(|known| known == (identity.dev, identity.ino))
                });
                match row.and_then(|row| row.choice).filter(|_| same_folder) {
                    Some(text) => {
                        let choice = ProjectChoice::from_json(&text)?;
                        // Geprüft gegen die Auflösung dieses Ordners ohne
                        // Wahl, nicht gegen die Konfiguration der letzten
                        // Sitzung: Die trüge die Wahl eines anderen Projekts.
                        let paths = self.paths.clone();
                        let path = identity.path_text();
                        let checked = choice.clone();
                        let source_lock = self.source_lock.clone();
                        tokio::task::spawn_blocking(move || {
                            crate::projects::check_for(
                                &paths,
                                &PolicyLocks::of_policy(&paths),
                                &source_lock,
                                &path,
                                &checked,
                            )
                            .map(|_resolved| ())
                        })
                        .await
                        .map_err(|error| super::joined_failed(&error))??;
                        Some(choice)
                    }
                    None => None,
                }
            }
            _ => None,
        };
        let last_agent = self.last_used_agent().await?;
        Ok(StartProject {
            identity,
            choice,
            last_agent,
            own_command: false,
        })
    }

    /// Der Agent des letzten Starts mit Agent auf diesem Rechner (GitHub
    /// #200, #214); `None` ohne Aufzeichnung und vor dem ersten Start mit
    /// Agent.
    ///
    /// # Errors
    ///
    /// Der Befund der Aufzeichnung, wenn das Register sich nicht lesen lässt.
    pub(super) async fn last_used_agent(&self) -> Result<Option<String>, Diagnostic> {
        match self.recorder.as_ref() {
            Some(recorder) => recorder
                .last_started_agent()
                .await
                .map_err(RecorderError::into_diagnostic),
            None => Ok(None),
        }
    }

    /// Ein Start an der Kennung eines Projekts (`Start.project_id`,
    /// HUM-537): Der Ordner kommt aus der Zeile des Registers, so wie er dort
    /// steht, und wird zu `work_dir` des Starts. Der Pfad, den `Projects`
    /// zeigt, ist für die Anzeige gesäubert (`sanitize_note`); ein Client,
    /// der ihn zurückschickte, startete bei zwei Leerzeichen oder einem
    /// Steuerzeichen im Namen einen anderen Ordner.
    ///
    /// Ohne Kennung bleibt der Start, wie er ist.
    ///
    /// # Errors
    ///
    /// `CONFIG_003`, wenn der Start zugleich einen Ordner nennt, für eine
    /// unbekannte Kennung und für eine Zeile, die ein anderer Ordner am
    /// selben Pfad ersetzt hat; `IPC_006` ohne Aufzeichnung. Ein Ordner, der
    /// fehlt, scheitert danach an der Prüfung des Ordners wie jeder andere
    /// (`SANDBOX_006`).
    pub(super) async fn resolve_project_id(
        &self,
        start: &mut v1::sandbox_request::Start,
    ) -> Result<(), Diagnostic> {
        let id = start.project_id.trim().to_owned();
        if id.is_empty() {
            return Ok(());
        }
        if !start.work_dir.trim().is_empty() {
            return Err(project_refused(
                "the start names both a project id and a work_dir; send one of them".to_owned(),
            ));
        }
        let Some(recorder) = self.recorder.as_ref() else {
            return Err(Diagnostic::builder(IPC_006, Severity::Error)
                .why(
                    "this background service runs without a recording, so it keeps no project register to \
                     start a project id from"
                        .to_owned(),
                )
                .build());
        };
        // Eine unbekannte Kennung bekommt den Ausweg; ein Fehler der
        // Aufzeichnung bleibt, was er ist.
        let row = crate::projects::lookup(recorder, &id)
            .await
            .map_err(|found| {
                if found.code == CONFIG_003 {
                    project_refused(found.why)
                } else {
                    found
                }
            })?;
        // Ersetzt ist die Zeile auch, wenn das Register es noch nicht weiß:
        // Liegt am Pfad ein anderer Ordner als beim ersten Start (Gerät und
        // Inode), startete die Kennung sonst diesen fremden Ordner und trüge
        // ihn unter dem alten Projekt ein. Ein Ordner, der fehlt, scheitert
        // danach an der Prüfung des Ordners (`SANDBOX_006`).
        let swapped = match (row.dev, row.ino) {
            (Some(dev), Some(ino)) => ProjectIdentity::of(std::path::Path::new(&row.path))
                .is_ok_and(|now| now.dev != dev || now.ino != ino),
            _ => false,
        };
        if row.replaced_at.is_some() || swapped {
            return Err(project_refused(format!(
                "the project {id:?} was replaced by another folder at the same path; start the \
                 current project there"
            )));
        }
        start.work_dir = row.path;
        start.work_dir_source = None;
        Ok(())
    }

    /// [`Inner::start_project`], und bei einem Befund: Befund und
    /// `Status(failed)` in den Strom, `None` zurück.
    pub(super) async fn project_or_refuse(
        &self,
        plan: &v1::sandbox_request::Plan,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) -> Option<StartProject> {
        match self.start_project(plan).await {
            Ok(project) => Some(project),
            Err(diagnostic) => {
                let _ = tx.send(diagnostic_event(&diagnostic)).await;
                let _ = tx
                    .send(status_event(self.failed_status(plan, &diagnostic)))
                    .await;
                None
            }
        }
    }

    /// Der Schritt des Projekts, sobald die Sandbox den Ordner eingehängt
    /// hat: Der Ordner am Pfad ist noch der, für den die Wahl geladen wurde,
    /// und der Start steht im Register. Gilt eines davon nicht, endet die
    /// Sandbox mit dem Befund, und `false` kommt zurück (fail closed): Ein
    /// Lauf, der nicht im Register steht, wäre für Zuletzt, Aufräumen und
    /// die nächste Projektwahl unsichtbar, und ein Ordner, der zwischen dem
    /// Laden der Wahl und dem Einhängen getauscht wurde, liefe mit der Wahl
    /// eines anderen.
    pub(super) async fn settle_project(
        self: &Arc<Self>,
        plan: &v1::sandbox_request::Plan,
        project: &StartProject,
        tx: &mpsc::Sender<v1::SandboxEvent>,
    ) -> bool {
        let Some(recorder) = self.recorder.as_ref() else {
            return true;
        };
        let refused = match self.record_project_start(recorder, project).await {
            Ok(id) => {
                *lock(&self.project) = Some(id);
                return true;
            }
            Err(refused) => refused,
        };
        self.stop_after_failed_check(plan, &refused, tx).await;
        false
    }

    /// Der Agent, den der Start ins Register schreibt: der Adapter der
    /// Sitzung, oder leer, wenn ein eigener Befehl lief (`Start.command`
    /// oder `agent.command`). Leer lässt der Recorder den zuletzt benutzten
    /// Agenten des Projekts stehen; ein Lauf wie `humanitl run -- make test`
    /// wird so nie zum zuletzt benutzten Agenten (GitHub #200).
    fn agent_of_start(&self, project: &StartProject) -> String {
        let config = self.config();
        if project.own_command || config.agent.command.is_some() {
            return String::new();
        }
        config.agent.adapter.clone()
    }

    /// Prüft den Ordner noch einmal und trägt den Start ein.
    async fn record_project_start(
        &self,
        recorder: &humanitl_recorder::Recorder,
        project: &StartProject,
    ) -> Result<ProjectId, Diagnostic> {
        let Some(identity) = project.identity.as_ref() else {
            return Err(unregistered(
                "the project folder could not be read before the start",
            ));
        };
        let now = ProjectIdentity::of(&identity.path).ok();
        if now.as_ref() != Some(identity) {
            return Err(folder_swapped(identity, now.as_ref()));
        }
        let start = ProjectStart {
            session: self.session,
            path: identity.path_text(),
            dev: identity.dev,
            ino: identity.ino,
            agent: self.agent_of_start(project),
            at: SystemTime::now(),
        };
        recorder
            .register_project_start(start)
            .await
            .map(|registered| registered.project.id)
            .map_err(|err| unregistered(&err.into_diagnostic().why))
    }

    /// Das Projekt des letzten Starts samt Lauf und wartenden Änderungen.
    fn project_activity(&self) -> Option<ProjectActivity> {
        let project: ProjectId = (*lock(&self.project))?;
        let facts = self.running_facts();
        Some(ProjectActivity {
            project,
            running: self.is_running(),
            changes_waiting: lock(&self.disposable).is_some(),
            session: self.session,
            terminal_clients: facts.terminal_clients,
            sandbox: facts.id.unwrap_or_default(),
        })
    }
}

impl SandboxService {
    /// Das Projekt des letzten Starts dieses Dienstes: ob seine Sandbox
    /// läuft und ob Änderungen warten (HUM-532, `Projects.list`). `None`,
    /// solange nichts gestartet ist.
    #[must_use]
    pub fn project_activity(&self) -> Option<ProjectActivity> {
        self.inner.project_activity()
    }
}

/// `SANDBOX_042`: Am Pfad liegt nach dem Einhängen ein anderer Ordner als
/// der, für den die Projektwahl geladen wurde.
fn folder_swapped(was: &ProjectIdentity, now: Option<&ProjectIdentity>) -> Diagnostic {
    Diagnostic::builder(SANDBOX_042, Severity::Blocking)
        .why(format!(
            "the project folder {} changed while the session started: its device and inode were \
             {}:{} when the settings for this project were loaded and are {} now; the session was stopped",
            was.path.display(),
            was.dev,
            was.ino,
            now.map_or_else(
                || "unreadable".to_owned(),
                |now| format!("{}:{}", now.dev, now.ino)
            )
        ))
        .build()
}

/// Der Start ließ sich nicht ins Projektregister eintragen; die Sitzung
/// endet (`RECORDER_003`).
fn unregistered(why: &str) -> Diagnostic {
    Diagnostic::builder(RECORDER_003, Severity::Blocking)
        .why(format!(
            "the session was stopped because the project register could not record its start: \
             {why}"
        ))
        .build()
}

/// `CONFIG_003` für einen Start an einer Projektkennung, die nicht gilt.
fn project_refused(why: String) -> Diagnostic {
    Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(why)
        .fix(FixAction::CopyCommand("humanitl projects ls".to_owned()))
        .build()
}

/// `SANDBOX_053`: der Start nennt keinen Projektordner.
fn no_project_folder() -> Diagnostic {
    Diagnostic::builder(SANDBOX_053, Severity::Blocking)
        .why(
            "the start names no project folder: the request has no work_dir and sandbox.work_dir \
             is not set; the background service does not take its own working directory or your home \
             directory instead. Choose a folder in the start window of the app, run humanitl go \
             or humanitl run inside the project, or pass --work DIR"
                .to_owned(),
        )
        .fix(FixAction::CopyCommand(
            "humanitl run --work <dir>".to_owned(),
        ))
        .build()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::time::SystemTime;

    use humanitl_config::{AskMode, Config, Env, Paths};
    use humanitl_core::{ProjectId, SessionId};
    use humanitl_recorder::{ProjectStart, Recorder, RecorderSettings, SessionMeta};
    use tokio_stream::StreamExt as _;

    use crate::projects::ProjectIdentity;
    use crate::sandbox::{SandboxPorts, SandboxService};
    use crate::session::SessionResolver;
    use crate::v1;

    struct Fixture {
        home: tempfile::TempDir,
        recorder: Recorder,
        session: SessionId,
    }

    impl Fixture {
        fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let recorder = Recorder::open(
                &home.path().join("data/humanitl.db"),
                &home.path().join("data/blobs"),
                RecorderSettings::default(),
            )
            .unwrap();
            let session = SessionId::new();
            recorder.start_session(&SessionMeta {
                id: session,
                started_at: SystemTime::now(),
                sandbox_profile: "default".to_owned(),
                llm_endpoint: None,
                work_dir: "/daemon/cwd".to_owned(),
                agent: "opencode".to_owned(),
            });
            Self {
                home,
                recorder,
                session,
            }
        }

        fn paths(&self) -> Paths {
            let home = self.home.path();
            Paths::new(Env::from_pairs([
                ("HOME", home.display().to_string()),
                ("XDG_CONFIG_HOME", home.join("config").display().to_string()),
                ("XDG_DATA_HOME", home.join("data").display().to_string()),
                ("XDG_RUNTIME_DIR", home.join("run").display().to_string()),
            ]))
        }

        /// Ein Dienst ohne `sandbox.work_dir`, mit dieser Aufzeichnung.
        fn service(&self) -> SandboxService {
            let mut config = Config::default();
            config.sandbox.work_dir = None;
            SandboxService::new(
                SessionResolver::for_config(self.paths(), config),
                self.session,
                SandboxPorts::none().with_recorder(self.recorder.clone()),
            )
        }

        /// Wie [`Fixture::service`], aber mit einem Resolver, der wie der
        /// Daemon von der Platte liest; nur so löst ein `Plan` frisch auf.
        fn live_service(&self) -> SandboxService {
            let paths = self.paths();
            let base = humanitl_config::resolve(
                &humanitl_config::ProfileSelection::default(),
                None,
                paths.env(),
                &[],
            )
            .unwrap();
            SandboxService::new(
                SessionResolver::new(paths, base),
                self.session,
                SandboxPorts::none().with_recorder(self.recorder.clone()),
            )
        }

        fn folder(&self, name: &str) -> std::path::PathBuf {
            let dir = self.home.path().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }
    }

    /// Der Fall des Eigentümers (`SANDBOX_049` aus einem Starter, HUM-532):
    /// Die App, aus einem Starter des Desktops geöffnet, schickt einen Start
    /// ohne Ordner, und `sandbox.work_dir` ist leer. Bis HUM-532 nahm der
    /// Daemon dann sein eigenes Arbeitsverzeichnis (hier: das der Tests, ein
    /// echter Ordner), und die Sitzung lief in einem Ordner, den niemand
    /// gewählt hatte. Jetzt: `SANDBOX_053` mit `why` und `fix`, keine
    /// Sandbox, kein Eintrag im Register.
    ///
    /// Mutationsbeweis: Der Rückfall auf das Arbeitsverzeichnis des Daemons in
    /// [`super::Inner::work_dir`] wiederhergestellt färbt den Test rot.
    #[tokio::test]
    async fn a_start_without_a_project_folder_is_sandbox_053_and_registers_nothing() {
        let fixture = Fixture::new();
        let service = fixture.service();
        let start = v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Start(v1::sandbox_request::Start {
                profile: "default".to_owned(),
                command: vec!["/bin/true".to_owned()],
                sandbox_mode: "direct".to_owned(),
                ..v1::sandbox_request::Start::default()
            })),
        };
        let events: Vec<v1::SandboxEvent> = service.stream(start).collect().await;

        let refused = events
            .iter()
            .find_map(|event| match &event.event {
                Some(v1::sandbox_event::Event::Diagnostic(found)) => Some(found.clone()),
                _ => None,
            })
            .expect("the start says why it stopped");
        assert_eq!(refused.code, "SANDBOX_053", "{events:?}");
        assert!(!refused.why.is_empty());
        assert!(refused.fix.is_some(), "the finding names a way to a folder");
        assert!(
            !events.iter().any(|event| matches!(
                &event.event,
                Some(v1::sandbox_event::Event::Status(status))
                    if status.state == v1::SandboxState::Running as i32
                        || status.state == v1::SandboxState::Starting as i32
            )),
            "no sandbox: {events:?}"
        );
        assert!(service.project_activity().is_none());
        assert!(
            fixture
                .recorder
                .list_projects(10, 0)
                .await
                .unwrap()
                .is_empty()
        );
    }

    /// Ein bekannter Ordner `name` mit dieser gespeicherten Wahl.
    async fn known(fixture: &Fixture, name: &str, choice: &str) -> std::path::PathBuf {
        let dir = fixture.folder(name);
        let identity = ProjectIdentity::of(&dir).unwrap();
        let row = fixture
            .recorder
            .register_project_start(ProjectStart {
                session: fixture.session,
                path: identity.path_text(),
                dev: identity.dev,
                ino: identity.ino,
                agent: "opencode".to_owned(),
                at: SystemTime::now(),
            })
            .await
            .unwrap()
            .project;
        fixture
            .recorder
            .save_project_choice(row.id, Some(choice.to_owned()))
            .await
            .unwrap();
        dir
    }

    fn plan_for(dir: &std::path::Path) -> v1::sandbox_request::Plan {
        v1::sandbox_request::Plan {
            work_dir: dir.display().to_string(),
            ..v1::sandbox_request::Plan::default()
        }
    }

    /// Die Projektwahl eines bekannten Ordners erreicht die Auflösung des
    /// Starts, auch für Schlüssel, die ein Start ohne Schalter leer lässt
    /// (`work_mode`, `ask_mode`); ein anderer Ordner am alten Pfad (neuer
    /// Inode, sicher verschieden) startet ohne sie.
    #[tokio::test]
    async fn the_choice_of_a_known_folder_reaches_the_start_and_a_replaced_one_does_not() {
        let fixture = Fixture::new();
        let service = fixture.service();
        let dir = known(
            &fixture,
            "project",
            r#"{"hold.ask_mode":"none","sandbox.work_mode":"ro"}"#,
        )
        .await;
        let plan = plan_for(&dir);
        let inner = &service.inner;
        let work_dir = inner.remember(&plan).unwrap();
        let project = inner.start_project(&plan).await.unwrap();
        let choice = project.choice.clone().expect("the stored choice applies");
        assert_eq!(choice.get("hold.ask_mode"), Some("none"));
        // Ein Start ohne Schalter, wie `humanitl run` ihn seit HUM-532
        // schickt: leere Felder.
        inner
            .apply_session_with_choice(
                &v1::sandbox_request::Start::default(),
                work_dir,
                Some(choice),
                None,
            )
            .unwrap();
        assert_eq!(inner.config().hold.ask_mode, AskMode::None);
        assert_eq!(
            inner.config().sandbox.work_mode,
            humanitl_config::WorkMode::Ro
        );

        // Ein anderer Ordner am selben Pfad: Er entsteht, solange der alte
        // noch da ist, und wird dann darübergeschoben; sein Inode ist ein
        // anderer.
        let other = fixture.folder("elsewhere");
        std::fs::rename(&other, &dir).unwrap();
        let replaced = inner.start_project(&plan).await.unwrap();
        assert!(replaced.choice.is_none(), "a replaced folder has no choice");
    }

    /// Die Wahl von B wird gegen die Auflösung von B geprüft, nicht gegen die
    /// Konfiguration der letzten Sitzung, die die strengere Wahl von A trägt.
    ///
    /// Mutationsbeweis: Prüfte `start_project` wieder gegen
    /// `self.config()`, lehnte es B mit `CONFIG_024` ab, und der Test wird rot.
    #[tokio::test]
    async fn the_choice_of_b_is_not_judged_by_the_session_of_a() {
        let fixture = Fixture::new();
        let service = fixture.service();
        let inner = &service.inner;
        let a = fixture.folder("a");
        let strict =
            humanitl_config::ProjectChoice::from_pairs([("sandbox.min_isolation", "namespaces")])
                .unwrap();
        inner.remember(&plan_for(&a)).unwrap();
        inner
            .apply_session_with_choice(
                &v1::sandbox_request::Start::default(),
                Some(a.clone()),
                Some(strict),
                None,
            )
            .unwrap();
        assert_eq!(
            inner.config().sandbox.min_isolation,
            humanitl_config::MinIsolation::Namespaces
        );

        let b = known(&fixture, "b", r#"{"sandbox.min_isolation":"policy"}"#).await;
        let plan = plan_for(&b);
        inner.remember(&plan).unwrap();
        let project = inner.start_project(&plan).await.expect("B starts");
        assert!(project.choice.is_some());
    }

    /// Die Vorschau löst mit der gespeicherten Projektwahl auf wie der Start
    /// (HUM-559): Die Wahl hebt die Untergrenze auf `kernel` (mit dem VM-Backend, so
    /// dass sie lädt), die Kommandozeile schickt `policy` und `auto`. Der
    /// Start behält `kernel` und lehnt `auto` mit `SANDBOX_035` ab; der Plan
    /// muss dasselbe zeigen, nicht `policy`.
    ///
    /// Mutationsbeweis: Ohne die Wahl in `resolve_plan` (oder ohne
    /// `plan_project_choice` im Arm von `Op::Plan`) zeigt der Plan `auto`
    /// ohne `SANDBOX_035`, und der Test wird rot.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_preview_resolves_with_the_saved_choice_like_the_start() {
        let fixture = Fixture::new();
        let service = fixture.live_service();
        let dir = known(
            &fixture,
            "project",
            &format!(
                r#"{{"sandbox.min_isolation":"kernel","sandbox.backend":"{}"}}"#,
                humanitl_sandbox::VM_BACKEND
            ),
        )
        .await;
        let overrides = vec![
            v1::sandbox_request::CliOverride {
                path: "sandbox.min_isolation".to_owned(),
                value: "policy".to_owned(),
            },
            v1::sandbox_request::CliOverride {
                path: "sandbox.backend".to_owned(),
                value: humanitl_sandbox::AUTO_BACKEND.to_owned(),
            },
        ];
        let codes = |events: &[v1::SandboxEvent]| -> Vec<String> {
            events
                .iter()
                .filter_map(|event| match &event.event {
                    Some(v1::sandbox_event::Event::Diagnostic(found)) => Some(found.code.clone()),
                    _ => None,
                })
                .collect()
        };
        let plan: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest {
                op: Some(v1::sandbox_request::Op::Plan(v1::sandbox_request::Plan {
                    cli_overrides: overrides.clone(),
                    ..plan_for(&dir)
                })),
            })
            .collect()
            .await;
        assert!(
            codes(&plan).contains(&"SANDBOX_035".to_owned()),
            "{:?}",
            codes(&plan)
        );

        let start: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest {
                op: Some(v1::sandbox_request::Op::Start(v1::sandbox_request::Start {
                    work_dir: dir.display().to_string(),
                    command: vec!["/bin/true".to_owned()],
                    sandbox_mode: "direct".to_owned(),
                    cli_overrides: overrides,
                    ..v1::sandbox_request::Start::default()
                })),
            })
            .collect()
            .await;
        assert!(
            codes(&start).contains(&"SANDBOX_035".to_owned()),
            "{:?}",
            codes(&start)
        );
    }

    /// Die Ereignisse eines `Plan`, und der Status darin.
    async fn plan_answer(
        service: &SandboxService,
        plan: v1::sandbox_request::Plan,
    ) -> (Vec<String>, Option<v1::sandbox_event::Status>) {
        let events: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest {
                op: Some(v1::sandbox_request::Op::Plan(plan)),
            })
            .collect()
            .await;
        let mut codes = Vec::new();
        let mut status = None;
        for event in events {
            match event.event {
                Some(v1::sandbox_event::Event::Diagnostic(found)) => codes.push(found.code),
                Some(v1::sandbox_event::Event::Status(found)) => status = Some(found),
                _ => {}
            }
        }
        (codes, status)
    }

    /// Eine gespeicherte Wahl, die nicht mehr lädt, hält den Plan auf wie den
    /// Start (HUM-559): `CONFIG_024`, statt ohne die Wahl eine schwächere
    /// Untergrenze zu zeigen.
    ///
    /// Mutationsbeweis: `plan_project_choice` mit `.ok()` statt `?` (der
    /// Befund verworfen) zeigt den Plan ohne `CONFIG_024`, und der Test wird
    /// rot.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_choice_that_no_longer_loads_stops_the_preview_like_the_start() {
        let fixture = Fixture::new();
        let service = fixture.live_service();
        let dir = known(&fixture, "floor", r#"{"sandbox.min_isolation":"kernel"}"#).await;
        let (codes, status) = plan_answer(&service, plan_for(&dir)).await;
        assert!(codes.contains(&"CONFIG_024".to_owned()), "{codes:?}");
        assert_eq!(
            status.expect("a status follows").state,
            v1::SandboxState::Failed as i32
        );
    }

    /// Ohne Ordner in der Anfrage lädt der Plan die Wahl des Ordners, den die
    /// Konfiguration jetzt nennt, nicht den aus dem Zwischenstand des Daemons
    /// (HUM-559): `sandbox.work_dir` wechselt von A (mit Wahl `ask_mode =
    /// none`) zu B (ohne Wahl), und der Plan für B zeigt die Wahl von A nicht.
    ///
    /// Mutationsbeweis: `plan_project_choice` mit dem Ordner aus
    /// `self.config()` statt `stored_work_dir` lädt die Wahl von A, und der
    /// Plan zeigt `none`.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_preview_loads_the_choice_of_the_folder_configured_now() {
        let fixture = Fixture::new();
        let a = known(&fixture, "a", r#"{"hold.ask_mode":"none"}"#).await;
        let b = fixture.folder("b");
        let config = fixture.paths().config_path();
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        let point_at = |dir: &std::path::Path| {
            std::fs::write(
                &config,
                format!("[sandbox]\nwork_dir = {:?}\n", dir.display().to_string()),
            )
            .unwrap();
        };
        point_at(&a);
        let service = fixture.live_service();
        let (_, at_a) = plan_answer(&service, v1::sandbox_request::Plan::default()).await;
        assert_eq!(at_a.expect("a status").ask_mode, "none");

        point_at(&b);
        let (codes, at_b) = plan_answer(&service, v1::sandbox_request::Plan::default()).await;
        let at_b = at_b.expect("a status");
        assert_eq!(at_b.work_dir, b.display().to_string(), "{codes:?}");
        assert_ne!(at_b.ask_mode, "none", "{codes:?}");
    }

    /// Eine gespeicherte Wahl, die nicht mehr lädt, hält den Start auf
    /// (`CONFIG_024`), statt still ohne sie zu starten: ein fremder
    /// Schlüssel, und eine Untergrenze, die kein gewähltes Backend erreicht.
    ///
    /// Mutationsbeweis: Ohne den Schritt mit `choose_backend` in
    /// `crate::projects::check_for` startete die Wahl `kernel` mit dem
    /// Vorgabe-Backend, und der Test wird rot.
    #[tokio::test]
    async fn a_stored_choice_that_no_longer_loads_stops_the_start() {
        let fixture = Fixture::new();
        let service = fixture.service();
        for (name, stored) in [
            ("foreign", r#"{"agent.command":"sh"}"#),
            ("floor", r#"{"sandbox.min_isolation":"kernel"}"#),
        ] {
            let dir = known(&fixture, name, stored).await;
            let plan = plan_for(&dir);
            service.inner.remember(&plan).unwrap();
            let refused = service.inner.start_project(&plan).await.unwrap_err();
            assert_eq!(
                refused.code.as_str(),
                "CONFIG_024",
                "{name}: {}",
                refused.why
            );
        }
    }

    /// Ändert sich der Ordner zwischen dem Laden der Wahl und dem Eintrag,
    /// endet der Start (`SANDBOX_042`), und nichts steht im Register.
    ///
    /// Mutationsbeweis: Ohne den zweiten Blick auf den Ordner in
    /// `record_project_start` stünde der Start im Register, und der Test wird
    /// rot.
    #[tokio::test]
    async fn a_folder_swapped_after_the_lookup_is_not_registered() {
        let fixture = Fixture::new();
        let service = fixture.service();
        let dir = fixture.folder("swapped");
        let plan = plan_for(&dir);
        service.inner.remember(&plan).unwrap();
        let project = service.inner.start_project(&plan).await.unwrap();
        let other = fixture.folder("intruder");
        std::fs::rename(&other, &dir).unwrap();

        let refused = service
            .inner
            .record_project_start(&fixture.recorder, &project)
            .await
            .unwrap_err();
        assert_eq!(refused.code.as_str(), "SANDBOX_042");
        assert!(
            fixture
                .recorder
                .list_projects(10, 0)
                .await
                .unwrap()
                .is_empty()
        );

        // Derselbe Ordner: eingetragen.
        let same = service.inner.start_project(&plan).await.unwrap();
        service
            .inner
            .record_project_start(&fixture.recorder, &same)
            .await
            .unwrap();
        assert_eq!(
            fixture.recorder.list_projects(10, 0).await.unwrap().len(),
            1
        );
    }

    /// Die Szene aus HUM-559 für Kommandozeile und Ziehen (HUM-567): Die
    /// gespeicherte Wahl hebt die Untergrenze auf `kernel` (mit dem
    /// VM-Backend, so dass sie lädt), die Werte der Sitzung schicken
    /// `policy` und `auto`. Der Start lehnt `auto` mit `SANDBOX_035` ab.
    async fn kernel_choice_and_auto(
        fixture: &Fixture,
    ) -> (std::path::PathBuf, Vec<v1::sandbox_request::CliOverride>) {
        let dir = known(
            fixture,
            "project",
            &format!(
                r#"{{"sandbox.min_isolation":"kernel","sandbox.backend":"{}"}}"#,
                humanitl_sandbox::VM_BACKEND
            ),
        )
        .await;
        let overrides = vec![
            v1::sandbox_request::CliOverride {
                path: "sandbox.min_isolation".to_owned(),
                value: "policy".to_owned(),
            },
            v1::sandbox_request::CliOverride {
                path: "sandbox.backend".to_owned(),
                value: humanitl_sandbox::AUTO_BACKEND.to_owned(),
            },
        ];
        (dir, overrides)
    }

    /// Die Befunde und die Zahl der Zeilen der Kommandozeile einer Antwort.
    async fn answer_of(
        service: &SandboxService,
        op: v1::sandbox_request::Op,
    ) -> (Vec<String>, usize) {
        let events: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest { op: Some(op) })
            .collect()
            .await;
        let mut codes = Vec::new();
        let mut lines = 0;
        for event in events {
            match event.event {
                Some(v1::sandbox_event::Event::Diagnostic(found)) => codes.push(found.code),
                Some(v1::sandbox_event::Event::ArgvLine(_)) => lines += 1,
                _ => {}
            }
        }
        (codes, lines)
    }

    /// `argv_plan` löst mit der gespeicherten Projektwahl und den Werten der
    /// Sitzung auf wie Vorschau und Start (HUM-567): `SANDBOX_035` statt
    /// einer Kommandozeile mit `auto` unter der Untergrenze der Wahl.
    ///
    /// Mutationsbeweis: `spawn_argv` ohne die geladene Wahl (`Ok(None)`)
    /// baut die Zeile ohne `SANDBOX_035`, und der Test wird rot; ebenso
    /// `argv` mit `consistent` statt `consistent_with`.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_command_line_of_a_plan_resolves_like_the_start() {
        let fixture = Fixture::new();
        let service = fixture.live_service();
        let (dir, overrides) = kernel_choice_and_auto(&fixture).await;
        let (codes, lines) = answer_of(
            &service,
            v1::sandbox_request::Op::ArgvPlan(v1::sandbox_request::Plan {
                cli_overrides: overrides,
                ..plan_for(&dir)
            }),
        )
        .await;
        assert!(codes.contains(&"SANDBOX_035".to_owned()), "{codes:?}");
        assert_eq!(lines, 0, "no command line below the floor");
    }

    /// `argv` ohne Plan lädt die Wahl des eingestellten Ordners wie ein
    /// `Plan` ohne Ordner (HUM-567): Eine Wahl, die nicht mehr lädt, ist
    /// `CONFIG_024` wie beim Start, statt einer Zeile ohne sie.
    ///
    /// Mutationsbeweis: Der Arm von `Op::Argv` ohne `plan_project_choice`
    /// liefert keinen `CONFIG_024`, und der Test wird rot.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_command_line_without_a_plan_loads_the_choice_of_the_configured_folder() {
        let fixture = Fixture::new();
        let dir = known(&fixture, "floor", r#"{"sandbox.min_isolation":"kernel"}"#).await;
        let config = fixture.paths().config_path();
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(
            &config,
            format!("[sandbox]\nwork_dir = {:?}\n", dir.display().to_string()),
        )
        .unwrap();
        let service = fixture.live_service();
        let (codes, lines) = answer_of(&service, v1::sandbox_request::Op::Argv(())).await;
        assert!(codes.contains(&"CONFIG_024".to_owned()), "{codes:?}");
        assert_eq!(lines, 0);
    }

    /// Das Ziehen nimmt das Backend, das der Start mit derselben Wahl und
    /// denselben Werten nähme (HUM-567): `SANDBOX_035`, bevor ein Backend
    /// gesucht oder etwas gezogen wird. Eine Wahl, die nicht mehr lädt,
    /// hält das Ziehen auf wie den Start (`CONFIG_024`).
    ///
    /// Mutationsbeweis: Der Arm von `Op::ImagePull` ohne
    /// `plan_project_choice` (oder `pull_backend` mit `Ok(None)`) zieht für
    /// `auto` und endet ohne `SANDBOX_035` und ohne `CONFIG_024`; der Test
    /// wird rot. Ohne Netz: Ohne Wahl endet das Ziehen am Backend ohne
    /// Abbilder oder ohne eingestelltes Abbild, nicht an einer Registry.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_pull_takes_the_backend_of_the_start_with_choice_and_values() {
        let fixture = Fixture::new();
        let service = fixture.live_service();
        let (dir, overrides) = kernel_choice_and_auto(&fixture).await;
        let pull = |plan: v1::sandbox_request::Plan| {
            v1::sandbox_request::Op::ImagePull(v1::sandbox_request::ImagePull {
                plan: Some(plan),
                ..v1::sandbox_request::ImagePull::default()
            })
        };
        let (codes, _) = answer_of(
            &service,
            pull(v1::sandbox_request::Plan {
                cli_overrides: overrides,
                ..plan_for(&dir)
            }),
        )
        .await;
        assert_eq!(codes, ["SANDBOX_035"], "{codes:?}");

        let broken = known(&fixture, "broken", r#"{"sandbox.min_isolation":"kernel"}"#).await;
        let (codes, _) = answer_of(&service, pull(plan_for(&broken))).await;
        assert_eq!(codes, ["CONFIG_024"], "{codes:?}");
    }

    /// Ein Plan des Ziehens für `dir` mit dieser Herkunft des Ordners.
    fn pull_for(
        dir: &std::path::Path,
        from: &humanitl_sandbox::WorkDirSource,
    ) -> v1::sandbox_request::Plan {
        v1::sandbox_request::Plan {
            work_dir_source: Some(crate::work_dir::source_to_proto(from)),
            ..plan_for(dir)
        }
    }

    /// Nur ein Ordner, der bloß das aktuelle Verzeichnis ist, wählt beim
    /// Ziehen kein Projekt, wenn der Start ihn ablehnt (HUM-567): Das
    /// Heimatverzeichnis als aktuelles Verzeichnis fällt aus dem Plan, ein
    /// Projektordner bleibt. Ein genannter Ordner, den der Start ablehnt
    /// (das Heimatverzeichnis selbst, ein Ordner außerhalb davon, ein
    /// fehlender, ein relativer), ist `SANDBOX_006` wie beim Start.
    ///
    /// Mutationsbeweis: `pull_plan` ohne die Prüfung behält das
    /// Heimatverzeichnis, und die erste Zusicherung wird rot; der Rückfall
    /// für jede Herkunft (ohne `CurrentDir` im Muster) lässt die genannten
    /// Ordner durch; `pull_plan`, das jeden Ordner leert, färbt die zweite
    /// Zusicherung rot.
    #[tokio::test]
    async fn only_a_current_directory_no_start_may_use_chooses_no_project_for_the_pull() {
        use humanitl_sandbox::WorkDirSource;

        let fixture = Fixture::new();
        let service = fixture.live_service();
        let cwd = WorkDirSource::CurrentDir;
        let home = service
            .inner
            .pull_plan(pull_for(fixture.home.path(), &cwd))
            .unwrap();
        assert_eq!(home.work_dir, "", "{home:?}");
        let project = fixture.folder("project");
        let kept = service.inner.pull_plan(pull_for(&project, &cwd)).unwrap();
        assert_eq!(kept.work_dir, project.display().to_string());

        let outside = tempfile::tempdir().unwrap();
        let missing = fixture.home.path().join("missing");
        for (dir, from) in [
            (fixture.home.path().to_path_buf(), WorkDirSource::Flag),
            (outside.path().to_path_buf(), WorkDirSource::Flag),
            (
                missing,
                WorkDirSource::Env("HUMANITL_SANDBOX__WORK_DIR".to_owned()),
            ),
            (
                std::path::PathBuf::from("relative/project"),
                WorkDirSource::Flag,
            ),
            (fixture.home.path().to_path_buf(), WorkDirSource::Request),
        ] {
            let refused = service
                .inner
                .pull_plan(pull_for(&dir, &from))
                .expect_err("a named folder the start refuses");
            assert_eq!(refused.code.as_str(), "SANDBOX_006", "{dir:?} {from:?}");
        }
    }

    /// Ein genannter Ordner, den der Start ablehnt, hält das Ziehen auf
    /// (HUM-567): genau `SANDBOX_006`, kein Backend wird gesucht, nichts
    /// gezogen.
    ///
    /// Mutationsbeweis: Der Arm von `Op::ImagePull`, der den Befund von
    /// `pull_plan` verwirft und ohne Ordner weiterzieht, endet ohne
    /// `SANDBOX_006`; der Test wird rot.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_named_folder_the_start_refuses_stops_the_pull() {
        let fixture = Fixture::new();
        let service = fixture.live_service();
        let (codes, _) = answer_of(
            &service,
            v1::sandbox_request::Op::ImagePull(v1::sandbox_request::ImagePull {
                plan: Some(pull_for(
                    fixture.home.path(),
                    &humanitl_sandbox::WorkDirSource::Flag,
                )),
                ..v1::sandbox_request::ImagePull::default()
            }),
        )
        .await;
        assert_eq!(codes, ["SANDBOX_006"], "{codes:?}");
    }

    /// Ein Start an der Kennung eines Projekts nimmt den Ordner aus der
    /// Zeile des Registers, nicht den Pfad der Anzeige (HUM-537). Der Ordner
    /// trägt zwei Leerzeichen im Namen; `Projects` zeigt ihn gesäubert mit
    /// einem, und ein Start mit diesem Pfad träfe einen anderen Ordner.
    ///
    /// Mutationsbeweis: `start.work_dir = sanitize_note(&row.path)` in
    /// [`super::Inner::resolve_project_id`] färbt den Test rot.
    #[tokio::test]
    async fn a_start_by_project_id_takes_the_stored_folder_not_the_display_path() {
        let fixture = Fixture::new();
        let service = fixture.service();
        let dir = known(&fixture, "two  spaces", "{}").await;
        let row = fixture
            .recorder
            .list_projects(10, 0)
            .await
            .unwrap()
            .into_iter()
            .next()
            .expect("the folder is registered");
        // Das Register hält den kanonischen Pfad; unter macOS ist das
        // Temp-Verzeichnis ein Link (`/var` nach `/private/var`).
        let dir = dir.canonicalize().expect("the folder exists");
        let shown = humanitl_core::block::sanitize_note(&row.path);
        assert_ne!(shown, dir.display().to_string(), "the display path differs");

        let mut start = v1::sandbox_request::Start {
            project_id: row.id.to_string(),
            ..v1::sandbox_request::Start::default()
        };
        service.inner.resolve_project_id(&mut start).await.unwrap();
        assert_eq!(start.work_dir, dir.display().to_string());
        assert!(start.work_dir_source.is_none());

        // Beides zugleich, eine unbekannte Kennung: `CONFIG_003` mit Ausweg.
        let mut both = v1::sandbox_request::Start {
            project_id: row.id.to_string(),
            work_dir: shown.clone(),
            ..v1::sandbox_request::Start::default()
        };
        let refused = service
            .inner
            .resolve_project_id(&mut both)
            .await
            .unwrap_err();
        assert_eq!(refused.code.as_str(), "CONFIG_003");
        assert!(refused.fix.is_some());
        assert_eq!(both.work_dir, shown, "nothing taken from the register");
        let mut unknown = v1::sandbox_request::Start {
            project_id: ProjectId::new().to_string(),
            ..v1::sandbox_request::Start::default()
        };
        let refused = service
            .inner
            .resolve_project_id(&mut unknown)
            .await
            .unwrap_err();
        assert_eq!(refused.code.as_str(), "CONFIG_003");
        assert!(unknown.work_dir.is_empty());

        // Eine ersetzte Zeile: ein anderer Ordner am selben Pfad, gestartet.
        let other = fixture.folder("elsewhere");
        std::fs::rename(&other, &dir).unwrap();
        let identity = ProjectIdentity::of(&dir).unwrap();
        fixture
            .recorder
            .register_project_start(ProjectStart {
                session: fixture.session,
                path: identity.path_text(),
                dev: identity.dev,
                ino: identity.ino,
                agent: "opencode".to_owned(),
                at: SystemTime::now(),
            })
            .await
            .unwrap();
        let mut replaced = v1::sandbox_request::Start {
            project_id: row.id.to_string(),
            ..v1::sandbox_request::Start::default()
        };
        let refused = service
            .inner
            .resolve_project_id(&mut replaced)
            .await
            .unwrap_err();
        assert_eq!(refused.code.as_str(), "CONFIG_003", "{refused:?}");
        assert!(replaced.work_dir.is_empty());
    }

    /// Ein Projekt, dessen Ordner weggezogen und durch einen anderen am
    /// selben Pfad ersetzt wurde, ohne dass das Register es schon weiß: Der
    /// Start an der alten Kennung lehnt durch den Strom des Dienstes mit
    /// `CONFIG_003` und `Status(failed)` ab, statt den fremden Ordner zu
    /// starten und unter dem alten Projekt einzutragen (HUM-537).
    ///
    /// Mutationsbeweise: Der Vergleich von Gerät und Inode in
    /// [`super::Inner::resolve_project_id`] entfernt, oder der Aufruf in
    /// `Inner::start` entfernt, färbt den Test rot.
    #[tokio::test]
    async fn a_start_by_id_of_a_swapped_folder_is_refused_through_the_stream() {
        let fixture = Fixture::new();
        let service = fixture.service();
        let dir = known(&fixture, "moved", "{}").await;
        let row = fixture
            .recorder
            .list_projects(10, 0)
            .await
            .unwrap()
            .into_iter()
            .next()
            .expect("the folder is registered");
        // A zieht weg, B entsteht am selben Pfad; das Register sieht B nie.
        std::fs::rename(&dir, fixture.home.path().join("moved-away")).unwrap();
        std::fs::create_dir_all(&dir).unwrap();

        let start = v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Start(v1::sandbox_request::Start {
                profile: "default".to_owned(),
                command: vec!["/bin/true".to_owned()],
                sandbox_mode: "direct".to_owned(),
                project_id: row.id.to_string(),
                ..v1::sandbox_request::Start::default()
            })),
        };
        let events: Vec<v1::SandboxEvent> = service.stream(start).collect().await;

        let codes: Vec<String> = events
            .iter()
            .filter_map(|event| match &event.event {
                Some(v1::sandbox_event::Event::Diagnostic(found)) => Some(found.code.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(codes, ["CONFIG_003"], "{events:?}");
        assert!(
            events.iter().any(|event| matches!(
                &event.event,
                Some(v1::sandbox_event::Event::Status(status))
                    if status.state == v1::SandboxState::Failed as i32
            )),
            "the start reports failed: {events:?}"
        );
        assert!(
            !events.iter().any(|event| matches!(
                &event.event,
                Some(v1::sandbox_event::Event::Status(status))
                    if status.state == v1::SandboxState::Starting as i32
                        || status.state == v1::SandboxState::Running as i32
            )),
            "no sandbox: {events:?}"
        );
        assert_eq!(
            fixture.recorder.list_projects(10, 0).await.unwrap().len(),
            1,
            "B is not registered"
        );
    }

    /// The proposal of a new folder after `start` in `fixture`: the field
    /// `agent` (GitHub #200).
    async fn agent_proposed(fixture: &Fixture, name: &str) -> v1::ProposalField {
        let dir = fixture.folder(name);
        let ctx = crate::projects::Context {
            recorder: Some(fixture.recorder.clone()),
            paths: fixture.paths(),
            locks: humanitl_config::PolicyLocks::none(),
            activity: None,
            sandbox: None,
            audit: None,
            proposal: crate::projects::proposal::Ports {
                backends: crate::projects::proposal::BackendFacts::Given(std::sync::Arc::new(
                    |_| None,
                )),
                source_lock: humanitl_config::agents::SourceLock::none(),
            },
        };
        let request = v1::ProjectsRequest {
            op: Some(v1::projects_request::Op::Proposal(
                v1::projects_request::Proposal {
                    path: dir.display().to_string(),
                    ..v1::projects_request::Proposal::default()
                },
            )),
        };
        crate::projects::answer(ctx, request)
            .await
            .unwrap()
            .proposal
            .unwrap()
            .fields
            .into_iter()
            .find(|field| field.id == crate::projects::proposal::AGENT)
            .unwrap()
    }

    /// Only Claude Code is installed and nothing is configured (GitHub #200).
    /// `humanitl run -- make test` in one folder starts without a proposal:
    /// its start resolves the agent as the proposal does (Claude Code, not
    /// the first agent of the registry), and since its own command ran and
    /// no agent, it records none. The proposal of the next new folder still
    /// says Claude Code as the only one installed. A start of the agent
    /// itself, without a proposal (a known folder without a saved choice,
    /// a start by project id), records Claude Code, and the next proposal
    /// says it was last used.
    ///
    /// Mutation proof: without the pick in `Inner::resolve_start` the start
    /// resolves `opencode`, and the first assertion is red. With
    /// `agent_of_start` ignoring `own_command`, the run records Claude Code
    /// and the proposal says `last_used` instead of `only_installed`, red as
    /// well.
    #[tokio::test]
    async fn a_run_with_its_own_command_resolves_like_the_proposal_and_records_no_agent() {
        use std::os::unix::fs::PermissionsExt as _;

        let fixture = Fixture::new();
        let bin = fixture.home.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("claude"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        // Die Cloud-Inferenz von Claude Code ist bestätigt; der Test prüft
        // den Agenten, nicht die Frage danach (HUM-516).
        humanitl_config::inference::acknowledge(&fixture.paths(), "claude", "api.anthropic.com")
            .unwrap();
        let service = fixture.live_service();
        let inner = &service.inner;

        // `humanitl run -- make test` in `a`.
        let a = fixture.folder("a");
        let plan = plan_for(&a);
        let work_dir = inner.remember(&plan).unwrap();
        let mut project = inner.start_project(&plan).await.unwrap();
        project.own_command = true;
        inner
            .apply_session_with_choice(
                &v1::sandbox_request::Start {
                    command: vec!["make".to_owned(), "test".to_owned()],
                    ..v1::sandbox_request::Start::default()
                },
                work_dir,
                project.choice.clone(),
                project.last_agent.as_deref(),
            )
            .unwrap();
        assert_eq!(inner.config().agent.adapter, "claude");
        inner
            .record_project_start(&fixture.recorder, &project)
            .await
            .unwrap();
        assert_eq!(fixture.recorder.last_started_agent().await.unwrap(), None);
        let agent = agent_proposed(&fixture, "b").await;
        assert_eq!(
            (agent.value.as_str(), agent.origin.as_str()),
            ("claude", "only_installed")
        );

        // A start of the agent in `c`, again without a proposal.
        let c = fixture.folder("c");
        let plan = plan_for(&c);
        let work_dir = inner.remember(&plan).unwrap();
        let project = inner.start_project(&plan).await.unwrap();
        inner
            .apply_session_with_choice(
                &v1::sandbox_request::Start::default(),
                work_dir,
                project.choice.clone(),
                project.last_agent.as_deref(),
            )
            .unwrap();
        inner
            .record_project_start(&fixture.recorder, &project)
            .await
            .unwrap();
        let agent = agent_proposed(&fixture, "d").await;
        assert_eq!(
            (agent.value.as_str(), agent.origin.as_str()),
            ("claude", "last_used")
        );
    }

    /// Only Claude Code is installed, as in
    /// `a_run_with_its_own_command_resolves_like_the_proposal_and_records_no_agent`.
    fn only_claude_installed(fixture: &Fixture) {
        use std::os::unix::fs::PermissionsExt as _;

        let bin = fixture.home.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("claude"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }

    /// Registers a start in `dir` at `at` without going through a sandbox;
    /// an empty `agent` is a start with its own command.
    async fn started(fixture: &Fixture, dir: &std::path::Path, agent: &str, at: SystemTime) {
        let identity = ProjectIdentity::of(dir).unwrap();
        fixture
            .recorder
            .register_project_start(ProjectStart {
                session: fixture.session,
                path: identity.path_text(),
                dev: identity.dev,
                ino: identity.ino,
                agent: agent.to_owned(),
                at,
            })
            .await
            .unwrap();
    }

    /// The agent the plan preview of `dir` names, through the stream as a
    /// client asks for it: the agent of its cloud note.
    async fn agent_of_plan(service: &SandboxService, dir: &std::path::Path) -> String {
        let events: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest {
                op: Some(v1::sandbox_request::Op::Plan(plan_for(dir))),
            })
            .collect()
            .await;
        events
            .iter()
            .find_map(|event| match &event.event {
                Some(v1::sandbox_event::Event::Status(status)) => status
                    .cloud_inference
                    .as_ref()
                    .map(|cloud| cloud.agent.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the plan names a cloud agent: {events:?}"))
    }

    /// The cloud note of the standalone check for `dir`, through the stream.
    async fn cloud_check(service: &SandboxService, dir: &std::path::Path) -> v1::CloudInference {
        let events: Vec<v1::SandboxEvent> = service
            .stream(v1::SandboxRequest {
                op: Some(v1::sandbox_request::Op::CheckCloudInference(
                    v1::sandbox_request::Start {
                        work_dir: dir.display().to_string(),
                        ..v1::sandbox_request::Start::default()
                    },
                )),
            })
            .collect()
            .await;
        events
            .iter()
            .find_map(|event| match &event.event {
                Some(v1::sandbox_event::Event::CloudInferenceCheck(check)) => {
                    check.cloud_inference.clone()
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the check names a cloud agent: {events:?}"))
    }

    /// The agent the start in `dir` resolves, without a proposal.
    async fn agent_of_start(service: &SandboxService, dir: &std::path::Path) -> String {
        let inner = &service.inner;
        let plan = plan_for(dir);
        let work_dir = inner.remember(&plan).unwrap();
        let project = inner.start_project(&plan).await.unwrap();
        inner
            .apply_session_with_choice(
                &v1::sandbox_request::Start::default(),
                work_dir,
                project.choice.clone(),
                project.last_agent.as_deref(),
            )
            .unwrap();
        inner.config().agent.adapter.clone()
    }

    /// GitHub #214: a known folder without a saved choice (it ran its own
    /// command once), only Claude Code installed, nothing configured. The
    /// plan preview, the standalone cloud check and the start all name
    /// Claude Code, not the first agent of the registry. After Codex
    /// started in another folder, all three name Codex as last used, as the
    /// start proposal does.
    ///
    /// Mutation proof: without `pick_default_agent` in
    /// `Inner::plan_config_with` the plan names the first agent of the
    /// registry, red at the first assertion. With `last_used: None` in
    /// `Inner::plan_project_choice`, or with `None` instead of the last
    /// used agent in the arm of `Op::CheckCloudInference`, plan or check
    /// name Claude Code after the start of Codex, red as well.
    #[tokio::test(flavor = "multi_thread")]
    async fn plan_preview_cloud_check_and_start_name_the_same_default_agent() {
        let fixture = Fixture::new();
        only_claude_installed(&fixture);
        humanitl_config::inference::acknowledge(&fixture.paths(), "claude", "api.anthropic.com")
            .unwrap();
        let service = fixture.live_service();
        let now = SystemTime::now();
        let dir = fixture.folder("known");
        started(&fixture, &dir, "", now - std::time::Duration::from_secs(30)).await;
        assert_eq!(fixture.recorder.last_started_agent().await.unwrap(), None);

        assert_eq!(agent_of_plan(&service, &dir).await, "claude");
        assert_eq!(cloud_check(&service, &dir).await.agent, "claude");
        assert_eq!(agent_of_start(&service, &dir).await, "claude");

        // Codex ran in another folder; the next start here takes it.
        let other = fixture.folder("other");
        started(
            &fixture,
            &other,
            "codex",
            now - std::time::Duration::from_secs(20),
        )
        .await;
        let checked = cloud_check(&service, &dir).await;
        assert_eq!(checked.agent, "codex");
        humanitl_config::inference::acknowledge(&fixture.paths(), "codex", &checked.provider)
            .unwrap();
        assert_eq!(agent_of_plan(&service, &dir).await, "codex");
        assert_eq!(agent_of_start(&service, &dir).await, "codex");
    }

    /// GitHub #214: Codex started in folder `a`, then a start with its own
    /// command in folder `b`, whose project last ran pi. The next proposal
    /// names Codex as last used, not pi: the own command moved the last
    /// start of `b`, not its last agent start.
    ///
    /// Mutation proof: with `last_started_agent` ordered by `last_started`
    /// again (in `humanitl_recorder::projects`), the proposal names pi, and
    /// the test is red.
    #[tokio::test]
    async fn an_own_command_in_a_folder_of_pi_keeps_codex_as_last_used() {
        let fixture = Fixture::new();
        only_claude_installed(&fixture);
        humanitl_config::inference::acknowledge(&fixture.paths(), "codex", "chatgpt.com").unwrap();
        let service = fixture.live_service();
        let inner = &service.inner;
        let now = SystemTime::now();
        let a = fixture.folder("a");
        let b = fixture.folder("b");
        started(&fixture, &b, "pi", now - std::time::Duration::from_secs(20)).await;
        started(
            &fixture,
            &a,
            "codex",
            now - std::time::Duration::from_secs(10),
        )
        .await;

        // `humanitl run -- make test` in `b`.
        let plan = plan_for(&b);
        let work_dir = inner.remember(&plan).unwrap();
        let mut project = inner.start_project(&plan).await.unwrap();
        project.own_command = true;
        inner
            .apply_session_with_choice(
                &v1::sandbox_request::Start {
                    command: vec!["make".to_owned(), "test".to_owned()],
                    ..v1::sandbox_request::Start::default()
                },
                work_dir,
                project.choice.clone(),
                project.last_agent.as_deref(),
            )
            .unwrap();
        inner
            .record_project_start(&fixture.recorder, &project)
            .await
            .unwrap();

        let agent = agent_proposed(&fixture, "c").await;
        assert_eq!(
            (agent.value.as_str(), agent.origin.as_str()),
            ("codex", "last_used")
        );
    }
}
