//! Der Schreib-Thread.
//!
//! `rusqlite::Connection` ist `!Sync`, also gehört sie genau einem Thread. Alle
//! Schreibvorgänge kommen als [`WriterCmd`] über einen Kanal an; das Handle
//! [`Recorder`](crate::Recorder) ist deshalb `Clone + Send + Sync`, ohne dass
//! irgendwo eine Verbindung geteilt würde.
//!
//! # Bündeln
//!
//! Ein Flow schreibt sechs bis acht Zeilen. Jede einzeln zu committen hieße,
//! bei jedem Ereignis auf die Platte zu warten. Der Thread öffnet die
//! Transaktion deshalb beim ersten Kommando und schließt sie nach
//! [`BATCH_INTERVAL`] oder [`BATCH_COMMANDS`], je nachdem, was zuerst eintritt.
//! Ein Absturz kostet dann höchstens die letzten 50 ms; Bodies liegen zu dem
//! Zeitpunkt schon als Datei im Blob-Speicher, also fehlt danach eine Zeile,
//! nie ein halber Body.
//!
//! # Fehler
//!
//! Kein `unwrap` und kein `panic`: der Thread stirbt nicht, wenn eine Zeile
//! nicht schreibbar ist. Der Fehler wird zu einem
//! [`Diagnostic`](humanitl_core::Diagnostic) mit `RECORDER_003` und geht über
//! einen `broadcast`-Kanal an den Daemon, der ihn in den Ereignisstrom stellt
//! (`FlowEvent::Diagnostic`). So ist eine Lücke in der Aufzeichnung sichtbar,
//! statt still zu bleiben.
//!
//! Scheitert schon `BEGIN` oder `COMMIT`, weil die Datenbank gesperrt, nicht
//! mehr beschreibbar oder keine Datenbank mehr ist, heißt der Befund
//! `RECORDER_001`: Dann ist nicht eine Zeile verloren, sondern die
//! Aufzeichnung als Ganzes nicht verfügbar. Beide Codes gehen einmal je
//! Störung hinaus, und die erste fehlerfreie Transaktion danach meldet
//! `RECORDER_005` ([`Reporter`], HUM-250).
//!
//! Kein Fehlertext trägt je Inhalte einer Nachricht: nur Kennungen, Spalten,
//! Pfade und die Meldung von `SQLite`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use humanitl_core::block::sanitize_note;
use humanitl_core::ids::SandboxId;
use humanitl_core::{
    BlockReason, DecidedFindings, Decision, DecisionSource, Diagnostic, Finding, FixAction,
    FlowEvent, FlowId, HeaderMap, HttpRequest, MAX_FLOW_DIAGNOSTICS, ProjectId, Scheme, SessionId,
    Severity,
};
use rusqlite::Connection;
use tokio::sync::oneshot;

use crate::blob::BlobRemoval;
use crate::blob::BlobStore;
use crate::cleanup::{CleanupPlan, CleanupScope, Executed, LiveState};
use crate::credential_rows::{Next, Rework};
use crate::error::{RecorderError, storage_failed, unavailable_at};
use crate::health::Reporter;
use crate::hostkey::host_key;
use crate::projects::{ProjectRow, ProjectStart, Registered};
use crate::types::{Dir, PurgeReport, SessionMeta, millis};

/// So lange bleibt eine Transaktion höchstens offen.
pub const BATCH_INTERVAL: Duration = Duration::from_millis(50);

/// So viele Kommandos passen höchstens in eine Transaktion.
pub const BATCH_COMMANDS: usize = 100;

/// Der Kanal zum Schreib-Thread samt dem Thread selbst.
///
/// Alle Kopien des [`Recorder`](crate::Recorder) und jeder offene
/// [`ResponseSink`](crate::ResponseSink) halten denselben `Arc` darauf. Fällt
/// der letzte, schließt sich der Kanal, der Thread schreibt seine letzte
/// Transaktion und wird abgewartet: danach steht alles auf der Platte, ohne
/// dass jemand daran denken müsste, `flush` als letztes aufzurufen.
#[derive(Debug)]
pub struct WriterHandle {
    tx: Sender<WriterCmd>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl WriterHandle {
    /// Verbindet Kanal und Thread.
    pub fn new(tx: Sender<WriterCmd>, join: JoinHandle<()>) -> Self {
        Self {
            tx,
            join: Mutex::new(Some(join)),
        }
    }

    /// Schickt ein Kommando an den Schreib-Thread.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Storage`] mit `RECORDER_003`, wenn der Thread nicht
    /// mehr da ist. Dann wird nichts mehr aufgezeichnet, und das ist ein
    /// Befund, kein stilles Nichts.
    pub fn send(&self, cmd: WriterCmd) -> Result<(), RecorderError> {
        self.tx.send(cmd).map_err(|_gone| {
            storage_failed(
                "the recorder thread is gone; nothing is being recorded any more. Restart the \
                 daemon so that the guarantee \"everything is recorded\" holds again",
            )
            .with_fix(FixAction::CopyCommand(
                humanitl_core::diagnostics::RESTART_DAEMON_COMMAND.to_owned(),
            ))
        })
    }
}

impl Drop for WriterHandle {
    fn drop(&mut self) {
        // Erst den Kanal schließen, dann warten: der Thread verlässt seine
        // Schleife über `Disconnected` und committet dabei die offene
        // Transaktion.
        let (dead, rx) = std::sync::mpsc::channel();
        drop(rx);
        drop(core::mem::replace(&mut self.tx, dead));
        let handle = self
            .join
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            let _ignored = handle.join();
        }
    }
}

/// Ein Auftrag an den Schreib-Thread.
#[derive(Debug)]
pub enum WriterCmd {
    /// Eine Sitzung beginnt; sie wird ab jetzt für neue Flows eingetragen.
    StartSession(Box<SessionMeta>),
    /// Eine Sitzung endet.
    EndSession {
        /// Die Sitzung.
        id: SessionId,
        /// Wann, in Unix-Millisekunden.
        at: i64,
    },
    /// Ein Ereignis des Flows.
    Event(Box<FlowEvent>),
    /// Eine Nachricht samt Kopfzeilen und Body-Verweis.
    Message(Box<MessageWrite>),
    /// Die Funde eines Flows.
    Findings {
        /// Der Flow.
        flow: FlowId,
        /// Die Funde in der Reihenfolge der Detektoren.
        findings: Vec<Finding>,
    },
    /// Ein Befund an einem Flow (HUM-256).
    Diagnostic(Box<DiagnosticWrite>),
    /// Apex und Katalog-Kennung eines Flows.
    Domain {
        /// Der Flow.
        flow: FlowId,
        /// Der Apex nach der Public Suffix List.
        apex: Option<String>,
        /// Die Kennung im Domain-Katalog.
        catalog_id: Option<String>,
    },
    /// Woran ein Flow gescheitert ist (`flows.error`).
    ///
    /// Für den Fall, den kein Ereignis trägt: der Client in der Sandbox bricht
    /// den TLS-Handschlag zum Proxy ab (HUM-045). Der Weg nach draußen schreibt
    /// die Spalte dagegen aus [`FlowEvent::Failed`].
    FlowError {
        /// Der Flow.
        flow: FlowId,
        /// Der feste Bezeichner des Grundes, zum Beispiel `tls_handshake_failed`.
        error: String,
    },
    /// Der Vermerk an einer Anfrage, die der Proxy selbst beantwortet hat
    /// (`flows.meta`, `flows.status`).
    ///
    /// Für den Fall, den kein Ereignis trägt: Eine Anfrage an
    /// `humanitl.internal` wird von niemandem entschieden und erreicht ihren
    /// Endzustand über `TransitionInput::Answer`. Das Ereignis daraus ist
    /// [`FlowEvent::Recorded`] und sagt nichts über den Status, den der Proxy
    /// selbst geschrieben hat; genau das trägt dieses Kommando nach (HUM-103).
    Meta {
        /// Der Flow.
        flow: FlowId,
        /// Der HTTP-Status, mit dem der Proxy geantwortet hat.
        status: u16,
    },
    /// Eine Regel, wie sie zum Zeitpunkt der Entscheidung aussah.
    Rule {
        /// Die Id der Regel.
        id: String,
        /// Die Regel als `YAML`.
        yaml: String,
        /// Wann sie zuerst gesehen wurde, in Unix-Millisekunden.
        at: i64,
    },
    /// Die Zusammenfassung eines Sandbox-Laufs (HUM-043).
    SessionSummary {
        /// Die Sitzung des Daemons.
        session: SessionId,
        /// Der Sandbox-Lauf innerhalb dieser Sitzung.
        sandbox: SandboxId,
        /// Wann, in Unix-Millisekunden.
        at: i64,
        /// Die Zusammenfassung als `JSON`. Die Struktur gehört
        /// `humanitl-sandbox`; diese Crate speichert den Text.
        json: String,
    },
    /// Eine Regel gibt es nicht mehr.
    RuleDeleted {
        /// Die Id der Regel.
        id: String,
        /// Wann, in Unix-Millisekunden.
        at: i64,
    },
    /// Alles löschen, was älter ist als dieser Zeitpunkt.
    Purge {
        /// Unix-Millisekunden; alles davor fällt weg.
        before: i64,
        /// Wohin der Bericht geht.
        reply: oneshot::Sender<Result<PurgeReport, RecorderError>>,
    },
    /// Ein Start im Projektregister, in einer eigenen Transaktion (HUM-532).
    RegisterProject {
        /// Was der Start über sein Projekt weiß.
        start: Box<ProjectStart>,
        /// Wohin die Zeile danach geht.
        reply: oneshot::Sender<Result<Registered, RecorderError>>,
    },
    /// Die Projektwahl einer aktuellen Zeile (HUM-532).
    SaveProjectChoice {
        /// Das Projekt.
        id: ProjectId,
        /// Die Wahl als JSON-Text; `None` leert sie.
        choice: Option<String>,
        /// Wann.
        at: SystemTime,
        /// Wohin die Zeile danach geht; `None`, wenn es keine aktuelle gibt.
        reply: oneshot::Sender<Result<Option<ProjectRow>, RecorderError>>,
    },
    /// Die Projektwahl eines Ordners, den das Register vielleicht noch
    /// nicht kennt (HUM-538).
    SaveFolderChoice {
        /// Der Ordner.
        folder: Box<crate::projects::ProjectFolder>,
        /// Die Wahl als JSON-Text; `None` leert sie.
        choice: Option<String>,
        /// Wann.
        at: SystemTime,
        /// Wohin die Zeile danach geht.
        reply: oneshot::Sender<Result<ProjectRow, RecorderError>>,
    },
    /// Einen Aufräumplan berechnen (HUM-533), nach dem offenen Bündel.
    CleanupPlan {
        /// Die Auswahl.
        scope: Box<CleanupScope>,
        /// Was läuft und wartet.
        live: Box<LiveState>,
        /// Wohin der Plan geht.
        reply: oneshot::Sender<Result<CleanupPlan, RecorderError>>,
    },
    /// Einen Aufräumplan ausführen, wenn sein Digest noch gilt (HUM-533).
    Cleanup {
        /// Die Auswahl des Plans.
        scope: Box<CleanupScope>,
        /// Was läuft und wartet.
        live: Box<LiveState>,
        /// Der Digest des bestätigten Plans.
        digest: String,
        /// Wohin das Ergebnis geht.
        reply: oneshot::Sender<Result<Executed, RecorderError>>,
    },
    /// Statistiken für den Abfrageplaner neu erheben.
    Analyze(oneshot::Sender<Result<(), RecorderError>>),
    /// Offene Transaktion schließen und Bescheid geben.
    Flush(oneshot::Sender<()>),
}

/// Eine Nachricht, fertig zum Schreiben.
///
/// Der Body ist zu diesem Zeitpunkt entweder klein genug für die Datenbank
/// (`inline`) oder liegt schon als Datei im Blob-Speicher (`blob`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageWrite {
    /// Der Flow.
    pub flow: FlowId,
    /// Richtung.
    pub dir: Dir,
    /// Die Kopfzeilen als `[["name","value"],…]`.
    pub headers_json: String,
    /// Der Wert aus `Content-Type`.
    pub content_type: Option<String>,
    /// Der Wert aus `Content-Encoding`.
    pub content_encoding: Option<String>,
    /// Der Body, falls er in der Datenbank steht.
    pub inline: Option<Bytes>,
    /// Der Verweis in den Blob-Speicher, falls er dort steht.
    pub blob: Option<[u8; 32]>,
    /// Die Anmeldung des Blobs ([`crate::BlobStore::reserve`]). Sie lebt mit
    /// diesem Auftrag und fällt, wenn der Schreib-Thread ihn nach dem
    /// Schreiben der Zeile fallen lässt, oder wenn der Auftrag nie ankommt.
    pub reservation: Option<Arc<crate::blob::BlobReservation>>,
    /// Länge des Bodys, wie er gesendet wurde.
    pub size: u64,
    /// Wahr, wenn nur ein Anfang gespeichert wurde.
    pub truncated: bool,
    /// Der Status der Antwort; nur bei [`Dir::Response`] gesetzt.
    pub status: Option<u16>,
}

/// Ein Befund an einem Flow, fertig zum Schreiben (HUM-256).
///
/// `why` ist schon durch die Masken gegangen, der Vorschlag steht in den
/// Spalten von `diagnostics` (`crate::types::fix_columns`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticWrite {
    /// Der Flow.
    pub flow: FlowId,
    /// Der Code, zum Beispiel `LIMIT_001`.
    pub code: &'static str,
    /// Die Schwere als Text.
    pub severity: &'static str,
    /// Der feste Teil der Meldung.
    pub title: String,
    /// Der veränderliche Teil, maskiert.
    pub why: String,
    /// Adresse mit mehr Text dazu.
    pub docs: Option<String>,
    /// Die Art des Vorschlags.
    pub fix_kind: Option<String>,
    /// Der Schlüssel des Vorschlags.
    pub fix_key: Option<String>,
    /// Der Wert des Vorschlags.
    pub fix_value: Option<String>,
}

/// Der Zustand des Schreib-Threads.
pub struct Writer {
    conn: Connection,
    db: PathBuf,
    blobs: Arc<BlobStore>,
    diagnostics: Reporter,
    open: bool,
    /// Wahr, sobald in der laufenden Transaktion etwas scheiterte; dann ist
    /// ihr Commit kein Zeichen, dass die Aufzeichnung wieder schreibt.
    batch_failed: bool,
    opened_at: Instant,
    pending: usize,
    restricted: bool,
    held: HashMap<FlowId, i64>,
    session: Option<SessionId>,
    /// Die Nacharbeit einer Aktualisierung (GitHub #312), solange sie läuft.
    rework: Option<Rework>,
    /// Wann das nächste Stück davon frühestens dran ist.
    rework_at: Instant,
    /// Wohin ihr Fehlschlag geht ([`crate::Recorder::old_credentials`]).
    old_credentials: Arc<Mutex<Option<Diagnostic>>>,
}

impl Writer {
    /// Ein Schreiber auf dieser Verbindung.
    pub fn new(conn: Connection, db: &Path, blobs: Arc<BlobStore>, diagnostics: Reporter) -> Self {
        Self {
            conn,
            db: db.to_path_buf(),
            blobs,
            diagnostics,
            open: false,
            batch_failed: false,
            opened_at: Instant::now(),
            pending: 0,
            restricted: false,
            held: HashMap::new(),
            session: None,
            rework: None,
            rework_at: Instant::now(),
            old_credentials: Arc::default(),
        }
    }

    /// Derselbe Schreiber, der nebenher `rework` erledigt und einen
    /// Fehlschlag in `failed` ablegt.
    pub fn with_rework(self, rework: Rework, failed: Arc<Mutex<Option<Diagnostic>>>) -> Self {
        Self {
            rework: Some(rework),
            old_credentials: failed,
            ..self
        }
    }

    /// Läuft, bis alle Handles fallen gelassen wurden.
    pub fn run(mut self, rx: &Receiver<WriterCmd>) {
        loop {
            let cmd = if self.open {
                let left = BATCH_INTERVAL.saturating_sub(self.opened_at.elapsed());
                match rx.recv_timeout(left) {
                    Ok(cmd) => cmd,
                    Err(RecvTimeoutError::Timeout) => {
                        self.commit();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else if self.rework.is_some() {
                // Aufträge gehen vor; ein Stück der Nacharbeit läuft nur,
                // wenn gerade keiner wartet.
                let left = self.rework_at.saturating_duration_since(Instant::now());
                match rx.recv_timeout(left) {
                    Ok(cmd) => cmd,
                    Err(RecvTimeoutError::Timeout) => {
                        self.advance_rework();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match rx.recv() {
                    Ok(cmd) => cmd,
                    Err(_disconnected) => break,
                }
            };

            match cmd {
                WriterCmd::Flush(reply) => {
                    self.commit();
                    let _ignored = reply.send(());
                }
                WriterCmd::Purge { before, reply } => {
                    self.commit();
                    let report = self.purge(before);
                    let _ignored = self.analyze();
                    let _ignored = reply.send(report);
                }
                WriterCmd::CleanupPlan { scope, live, reply } => {
                    self.commit();
                    let _ignored =
                        reply.send(crate::cleanup::plan(&self.conn, &self.blobs, &scope, &live));
                }
                WriterCmd::Cleanup {
                    scope,
                    live,
                    digest,
                    reply,
                } => {
                    self.commit();
                    let _ignored = reply.send(self.cleanup(&scope, &live, &digest));
                }
                WriterCmd::Analyze(reply) => {
                    self.commit();
                    let _ignored = reply.send(self.analyze());
                }
                // Das Register schreibt in einer eigenen Transaktion und
                // braucht die Zeile der Sitzung, die vielleicht noch im
                // offenen Bündel steht: erst das Bündel, dann der Eintrag.
                WriterCmd::RegisterProject { start, reply } => {
                    self.commit();
                    let _ignored = reply.send(crate::projects::register_start(&self.conn, &start));
                }
                WriterCmd::SaveFolderChoice {
                    folder,
                    choice,
                    at,
                    reply,
                } => {
                    self.commit();
                    let _ignored = reply.send(crate::projects::save_folder_choice(
                        &self.conn,
                        &folder,
                        choice.as_deref(),
                        at,
                    ));
                }
                WriterCmd::SaveProjectChoice {
                    id,
                    choice,
                    at,
                    reply,
                } => {
                    self.commit();
                    let _ignored = reply.send(crate::projects::save_choice(
                        &self.conn,
                        id,
                        choice.as_deref(),
                        at,
                    ));
                }
                other => {
                    self.begin();
                    self.dispatch(other);
                    self.pending += 1;
                    if self.pending >= BATCH_COMMANDS {
                        self.commit();
                    }
                }
            }
        }
        self.commit();
    }

    /// Macht das nächste Stück der Nacharbeit.
    fn advance_rework(&mut self) {
        let Some(mut rework) = self.rework.take() else {
            return;
        };
        match rework.advance(&self.conn) {
            Next::After(pause) => {
                self.rework_at = Instant::now() + pause;
                self.rework = Some(rework);
            }
            Next::Over(None) => {}
            Next::Over(Some(err)) => {
                let found = crate::old_credentials_stay(&self.db, err);
                tracing::warn!(code = found.code.as_str(), why = %found.why, "recorder");
                *self
                    .old_credentials
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(found);
            }
        }
        self.restrict_once();
    }

    /// Öffnet die Transaktion, falls noch keine offen ist.
    fn begin(&mut self) {
        if self.open {
            return;
        }
        self.batch_failed = false;
        match self.conn.execute_batch("BEGIN;") {
            Ok(()) => {
                self.open = true;
                self.opened_at = Instant::now();
                self.pending = 0;
            }
            Err(err) => {
                let failed = self.transaction_failed(&err, "begin");
                self.report(failed);
            }
        }
    }

    /// Schließt die offene Transaktion.
    fn commit(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        self.pending = 0;
        match self.conn.execute_batch("COMMIT;") {
            Err(err) => {
                let _ignored = self.conn.execute_batch("ROLLBACK;");
                let failed = self.transaction_failed(&err, "commit");
                self.report(failed);
            }
            // Eine Transaktion, in der nichts scheiterte, beendet eine
            // gemeldete Störung (HUM-250).
            Ok(()) if !self.batch_failed => self.diagnostics.recovered(),
            Ok(()) => {}
        }
        self.restrict_once();
    }

    /// Setzt die Rechte von `-wal` und `-shm` nach der ersten Transaktion.
    ///
    /// Die beiden Dateien entstehen erst mit einer Transaktion, und zwar mit
    /// der Standardmaske des Prozesses. Sie tragen den frischesten Teil der
    /// Aufzeichnung; nach dem ersten Commit dieses Threads werden sie deshalb
    /// auf `0600` gesetzt. Ein Fehler dabei ist ein Befund, kein Abbruch: die
    /// Aufzeichnung läuft weiter, aber der Nutzer erfährt, dass die Datei
    /// offener liegt als zugesagt.
    fn restrict_once(&mut self) {
        if self.restricted {
            return;
        }
        self.restricted = true;
        if let Err(err) = crate::schema::restrict(&self.db) {
            // Eine Warnung, keine Störung: Die Aufzeichnung schreibt weiter,
            // nur liegt die Datei offener als zugesagt. Als Fehler mit
            // `RECORDER_001` hieße sie in der Oberfläche „Aufzeichnung
            // gestört" (HUM-250).
            let mut diagnostic = err.into_diagnostic();
            diagnostic.severity = Severity::Warning;
            tracing::warn!(code = diagnostic.code.as_str(), why = %diagnostic.why, "recorder");
            let _sent = self.diagnostics.report(diagnostic);
        }
    }

    /// Führt ein Kommando aus und meldet, was dabei schiefging.
    fn dispatch(&mut self, cmd: WriterCmd) {
        let result = match cmd {
            WriterCmd::StartSession(meta) => self.start_session(&meta),
            WriterCmd::EndSession { id, at } => self.end_session(id, at),
            WriterCmd::Event(event) => self.on_event(&event),
            WriterCmd::Message(message) => self.write_message(&message),
            WriterCmd::Findings { flow, findings } => self.write_findings(flow, &findings),
            WriterCmd::Diagnostic(diagnostic) => self.write_diagnostic(&diagnostic),
            WriterCmd::Domain {
                flow,
                apex,
                catalog_id,
            } => self.write_domain(flow, apex.as_deref(), catalog_id.as_deref()),
            WriterCmd::FlowError { flow, error } => self.write_flow_error(flow, &error),
            WriterCmd::Meta { flow, status } => self.write_meta(flow, status),
            WriterCmd::Rule { id, yaml, at } => self.write_rule(&id, &yaml, at),
            WriterCmd::SessionSummary {
                session,
                sandbox,
                at,
                json,
            } => self.write_session_summary(session, sandbox, at, &json),
            WriterCmd::RuleDeleted { id, at } => self.write_rule_deleted(&id, at),
            WriterCmd::Flush(_)
            | WriterCmd::Purge { .. }
            | WriterCmd::Analyze(_)
            | WriterCmd::RegisterProject { .. }
            | WriterCmd::SaveProjectChoice { .. }
            | WriterCmd::SaveFolderChoice { .. }
            | WriterCmd::CleanupPlan { .. }
            | WriterCmd::Cleanup { .. } => Ok(()),
        };
        if let Err(err) = result {
            self.report(err);
        }
    }

    /// Schickt einen Befund an den Daemon.
    ///
    /// Jeder Fehler steht im Protokoll; in den Strom geht er nur beim ersten
    /// Mal seiner Ursache in dieser Störung ([`Reporter::report`]). Die
    /// laufende Transaktion zählt danach nicht mehr als fehlerfrei.
    fn report(&mut self, err: RecorderError) {
        self.batch_failed = true;
        let diagnostic = err.into_diagnostic();
        tracing::warn!(code = diagnostic.code.as_str(), why = %diagnostic.why, "recorder");
        let _sent = self.diagnostics.report(diagnostic);
    }

    /// Der Befund zu einem gescheiterten `BEGIN` oder `COMMIT`.
    ///
    /// Sagt `SQLite`, dass die Datenbank gesperrt, nicht zu öffnen, nur lesbar
    /// oder keine Datenbank ist, ist die Aufzeichnung als Ganzes nicht
    /// verfügbar (`RECORDER_001`, mit dem Pfad zum Nachsehen). Alles andere,
    /// etwa eine volle Platte, ist ein Schreibfehler (`RECORDER_003`).
    fn transaction_failed(&self, err: &rusqlite::Error, step: &str) -> RecorderError {
        let lost = if step == "commit" {
            "; the rows of this batch are lost"
        } else {
            ""
        };
        if database_unavailable(err) {
            unavailable_at(
                &self.db,
                format!(
                    "could not {step} a recorder transaction, the database is not available \
                     ({err}){lost}"
                ),
            )
        } else {
            storage_failed(format!(
                "could not {step} a recorder transaction ({err}){lost}"
            ))
        }
    }

    /// Trägt eine Sitzung ein und macht sie zur laufenden.
    fn start_session(&mut self, meta: &SessionMeta) -> Result<(), RecorderError> {
        let id = meta.id.to_string();
        self.conn
            .execute(
                "INSERT INTO sessions (id, started_at, ended_at, sandbox_profile, llm_endpoint, \
                 work_dir, agent) VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(id) DO UPDATE SET started_at = excluded.started_at, \
                 sandbox_profile = excluded.sandbox_profile, llm_endpoint = excluded.llm_endpoint, \
                 work_dir = excluded.work_dir, agent = excluded.agent",
                rusqlite::params![
                    id,
                    millis(meta.started_at),
                    meta.sandbox_profile,
                    meta.llm_endpoint,
                    meta.work_dir,
                    meta.agent,
                ],
            )
            .map_err(|err| storage_failed(format!("could not record the session {id} ({err})")))?;
        self.session = Some(meta.id);
        Ok(())
    }

    /// Schreibt das Ende einer Sitzung.
    fn end_session(&mut self, id: SessionId, at: i64) -> Result<(), RecorderError> {
        let key = id.to_string();
        self.conn
            .execute(
                "UPDATE sessions SET ended_at = ?2 WHERE id = ?1",
                rusqlite::params![key, at],
            )
            .map_err(|err| storage_failed(format!("could not end the session {key} ({err})")))?;
        if self.session == Some(id) {
            self.session = None;
        }
        Ok(())
    }

    /// Legt die Zeile eines angekommenen Flows an.
    ///
    /// `seq` wird in derselben Anweisung berechnet, in der die Zeile entsteht:
    /// ein getrenntes `SELECT MAX(seq)` wäre ein Wettlauf, sobald zwei Flows
    /// gleichzeitig ankommen.
    fn on_received(
        &self,
        flow_id: &FlowId,
        at: SystemTime,
        request: &HttpRequest,
    ) -> Result<(), RecorderError> {
        let Some(session) = self.session else {
            return Err(storage_failed(format!(
                "the flow {flow_id} arrived before any session was started; call \
                 Recorder::start_session once per sandbox session"
            )));
        };
        let upgrade = upgrade_of(&request.headers, request.scheme);
        let host = request.authority.host.to_string();
        let host_display = request.authority.host.display();
        let host_rev = host_key(&host);
        self.conn
            .execute(
                "INSERT INTO flows (id, session_id, seq, ts, method, scheme, host, host_display, \
                 host_rev, port, path, upgrade, state, request_size) VALUES (?1, ?2, \
                 (SELECT COALESCE(MAX(seq), 0) + 1 FROM flows WHERE session_id = ?2), ?3, ?4, ?5, \
                 ?6, ?7, ?8, ?9, ?10, ?11, 'received', ?12)",
                rusqlite::params![
                    flow_id.to_string(),
                    session.to_string(),
                    millis(at),
                    request.method.as_str(),
                    request.scheme.as_str(),
                    host,
                    host_display,
                    host_rev,
                    i64::from(request.authority.port),
                    request.path_and_query,
                    upgrade,
                    i64::try_from(request.body.size).unwrap_or(i64::MAX),
                ],
            )
            .map(|_rows| ())
            .map_err(|err| storage_failed(format!("could not record the flow {flow_id} ({err})")))
    }

    /// Schreibt die Entscheidung samt ihrer Herkunft fort.
    ///
    /// Dazu die Spur der Funde (HUM-160): `unresolved_findings` in der Zeile,
    /// und jeder bestätigte Fund bekommt `resolved = 'acknowledged'`. Die
    /// Indizes sind die aus `Analyzed`, also dieselben wie `findings.idx`; die
    /// Zeilen dort stehen schon, weil der Handler die Funde vor `Analyzed`
    /// durch denselben Kanal schickt. Ein Fund, den es nicht gibt, trifft
    /// keine Zeile; die Warteschlange hat ihn vorher abgewiesen.
    fn on_decided(
        &mut self,
        flow_id: &FlowId,
        at: SystemTime,
        decision: &Decision,
        source: DecisionSource,
        findings: &DecidedFindings,
    ) -> Result<(), RecorderError> {
        let held_ms = self.held.remove(flow_id).map(|held| millis(at) - held);
        let reason = decision.block_reason();
        let rule = rule_of(source, reason);
        self.update(
            flow_id,
            "UPDATE flows SET state = 'decided', decision = ?2, block_reason = ?3, \
             rule_id = COALESCE(?4, rule_id), held_ms = COALESCE(?5, held_ms), edited = ?6, \
             passthrough = MAX(passthrough, ?7), decision_note = ?8, unresolved_findings = ?9, \
             paused = MAX(paused, ?10), upstream = MAX(upstream, ?11) WHERE id = ?1",
            rusqlite::params![
                flow_id.to_string(),
                decision.as_str(),
                reason.map(BlockReason::as_str),
                rule,
                held_ms,
                i64::from(matches!(decision, Decision::AllowEdited { .. })),
                i64::from(source == DecisionSource::Passthrough),
                decision_note(decision, source),
                findings.unresolved.map(i64::from),
                i64::from(source == DecisionSource::Paused),
                i64::from(source == DecisionSource::Upstream),
            ],
        )?;
        for index in &findings.acknowledged {
            self.update(
                flow_id,
                "UPDATE findings SET resolved = 'acknowledged' WHERE flow_id = ?1 AND idx = ?2",
                rusqlite::params![flow_id.to_string(), i64::from(*index)],
            )?;
        }
        Ok(())
    }

    /// Schreibt fort, was ein Ereignis über den Flow sagt.
    fn on_event(&mut self, event: &FlowEvent) -> Result<(), RecorderError> {
        match event {
            FlowEvent::Received {
                flow_id,
                at,
                request,
            } => self.on_received(flow_id, *at, request),
            FlowEvent::Analyzed {
                flow_id, findings, ..
            } => self.update(
                flow_id,
                "UPDATE flows SET state = 'analyzed', findings_count = ?2 WHERE id = ?1",
                rusqlite::params![
                    flow_id.to_string(),
                    i64::try_from(findings.len()).unwrap_or(i64::MAX)
                ],
            ),
            FlowEvent::Held { flow_id, at, .. } => {
                self.held.insert(*flow_id, millis(*at));
                self.update(
                    flow_id,
                    "UPDATE flows SET state = 'held' WHERE id = ?1",
                    rusqlite::params![flow_id.to_string()],
                )
            }
            FlowEvent::Decided {
                flow_id,
                at,
                decision,
                source,
                findings,
            } => self.on_decided(flow_id, *at, decision, *source, findings),
            FlowEvent::Forwarded { flow_id, .. } => self.update(
                flow_id,
                "UPDATE flows SET state = 'forwarded' WHERE id = ?1",
                rusqlite::params![flow_id.to_string()],
            ),
            FlowEvent::ResponseHeaders {
                flow_id, status, ..
            } => self.update(
                flow_id,
                "UPDATE flows SET state = 'responded', status = ?2 WHERE id = ?1",
                rusqlite::params![flow_id.to_string(), i64::from(*status)],
            ),
            // `error` sagt, woran der Weg nach draußen gescheitert ist. Ein
            // schon gesetzter Grund bleibt stehen: Der erste ist der, der den
            // Flow beendet hat, jeder weitere wäre nur seine Folge.
            FlowEvent::Failed { flow_id, error, .. } => self.update(
                flow_id,
                "UPDATE flows SET state = 'failed', error = COALESCE(error, ?2) WHERE id = ?1",
                rusqlite::params![flow_id.to_string(), error.to_string()],
            ),
            FlowEvent::TimedOut { flow_id, at } => {
                let held_ms = self.held.remove(flow_id).map(|held| millis(*at) - held);
                self.update(
                    flow_id,
                    "UPDATE flows SET state = 'decided', decision = 'timed_out', \
                     block_reason = 'timeout', held_ms = COALESCE(?2, held_ms) WHERE id = ?1",
                    rusqlite::params![flow_id.to_string(), held_ms],
                )
            }
            FlowEvent::Recorded { flow_id, at } => {
                self.held.remove(flow_id);
                self.update(
                    flow_id,
                    "UPDATE flows SET state = 'recorded', duration_ms = ?2 - ts WHERE id = ?1",
                    rusqlite::params![flow_id.to_string(), millis(*at)],
                )
            }
            // Nichts davon gehört zu einer Zeile in `flows`: Der Zähler
            // eines Antwortstücks steht dort schon, ein Rückstand ist kein
            // Zustand, ein Befund hat seine eigene Tabelle und seinen
            // eigenen Weg dorthin (`Recorder::store_diagnostic`, HUM-256),
            // und die Bitte des
            // Agenten aus `humanitl.internal/ask` ist gar kein Flow
            // (HUM-073). Ein Wechsel der Pause des Abfangens gehört
            // keinem Flow; was sie bewirkt, steht an jedem Flow, den sie
            // durchließ (`paused`), und ihr Beginn und Ende im Audit-Log
            // (HUM-407). Eine Meldung des Sandbox-Backends gehört keinem
            // Flow; sie steht im Audit-Log (HUM-477).
            FlowEvent::ResponseChunk { .. }
            | FlowEvent::Lagged { .. }
            | FlowEvent::Diagnostic { .. }
            | FlowEvent::AgentAsk { .. }
            | FlowEvent::Intercept { .. }
            | FlowEvent::Sandbox { .. } => Ok(()),
        }
    }

    /// Führt ein `UPDATE` auf einer Flow-Zeile aus.
    fn update(
        &self,
        flow: &FlowId,
        sql: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> Result<(), RecorderError> {
        self.conn
            .execute(sql, params)
            .map(|_rows| ())
            .map_err(|err| storage_failed(format!("could not update the flow {flow} ({err})")))
    }

    /// Schreibt eine Nachricht und, bei einer Antwort, ihre Kennzahlen.
    fn write_message(&mut self, message: &MessageWrite) -> Result<(), RecorderError> {
        let flow = message.flow.to_string();
        let inserted = self.conn.execute(
            "INSERT INTO messages (flow_id, dir, headers_json, content_type, \
                 content_encoding, body_inline, blob_sha256, size, truncated) VALUES (?1, ?2, ?3, \
                 ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(flow_id, dir) DO UPDATE SET \
                 headers_json = excluded.headers_json, content_type = excluded.content_type, \
                 content_encoding = excluded.content_encoding, body_inline = excluded.body_inline, \
                 blob_sha256 = excluded.blob_sha256, size = excluded.size, \
                 truncated = excluded.truncated",
            rusqlite::params![
                flow,
                message.dir.as_str(),
                message.headers_json,
                message.content_type,
                message.content_encoding,
                message.inline.as_ref().map(AsRef::as_ref),
                message.blob.as_ref().map(<[u8; 32]>::as_slice),
                i64::try_from(message.size).unwrap_or(i64::MAX),
                i64::from(message.truncated),
            ],
        );
        // Die Anmeldung des Blobs fällt mit dem Auftrag, gleich nach diesem
        // Schritt; eine Datei ohne Zeile räumt `sweep_orphans` weg.
        inserted.map_err(|err| {
            storage_failed(format!(
                "could not record the {} of the flow {flow} ({err})",
                message.dir
            ))
        })?;

        if matches!(message.dir, Dir::Request | Dir::RequestEdited) {
            // `FlowEvent::Received` entsteht, bevor der Body gelesen ist; seine
            // Größe steht dort noch auf null. Erst hier ist sie bekannt, und
            // erst hier stimmen `FlowSummary::request_size` und die Sortierung
            // nach Größe. Die bearbeitete Anfrage überschreibt die ursprüngliche,
            // weil sie die ist, die hinausgeht.
            self.conn
                .execute(
                    "UPDATE flows SET request_size = ?2 WHERE id = ?1",
                    rusqlite::params![flow, i64::try_from(message.size).unwrap_or(i64::MAX)],
                )
                .map_err(|err| {
                    storage_failed(format!(
                        "could not record the request size of the flow {flow} ({err})"
                    ))
                })?;
        }

        if message.dir == Dir::Response {
            self.conn
                .execute(
                    "UPDATE flows SET response_size = ?2, status = COALESCE(?3, status) \
                     WHERE id = ?1",
                    rusqlite::params![
                        flow,
                        i64::try_from(message.size).unwrap_or(i64::MAX),
                        message.status.map(i64::from),
                    ],
                )
                .map_err(|err| {
                    storage_failed(format!(
                        "could not record the response size of the flow {flow} ({err})"
                    ))
                })?;
        }
        Ok(())
    }

    /// Schreibt die Funde eines Flows und ihre Anzahl.
    fn write_findings(&self, flow: FlowId, findings: &[Finding]) -> Result<(), RecorderError> {
        let key = flow.to_string();
        for (index, finding) in findings.iter().enumerate() {
            self.conn
                .execute(
                    "INSERT INTO findings (flow_id, idx, kind, location, span_start, span_end, \
                     tier, value_hash, display_prefix, resolved) VALUES (?1, ?2, ?3, ?4, ?5, ?6, \
                     ?7, ?8, ?9, NULL) ON CONFLICT(flow_id, idx) DO UPDATE SET \
                     kind = excluded.kind, location = excluded.location, \
                     span_start = excluded.span_start, span_end = excluded.span_end, \
                     tier = excluded.tier, value_hash = excluded.value_hash, \
                     display_prefix = excluded.display_prefix",
                    rusqlite::params![
                        key,
                        i64::try_from(index).unwrap_or(i64::MAX),
                        finding.kind.to_string(),
                        finding.location.to_string(),
                        i64::try_from(finding.span.start).unwrap_or(i64::MAX),
                        i64::try_from(finding.span.end).unwrap_or(i64::MAX),
                        finding.tier.as_str(),
                        finding.value_hash.as_slice(),
                        finding.display_prefix,
                    ],
                )
                .map_err(|err| {
                    storage_failed(format!(
                        "could not record finding {index} of the flow {key} ({err})"
                    ))
                })?;
        }
        self.conn
            .execute(
                "UPDATE flows SET findings_count = ?2 WHERE id = ?1",
                rusqlite::params![key, i64::try_from(findings.len()).unwrap_or(i64::MAX)],
            )
            .map_err(|err| {
                storage_failed(format!(
                    "could not record the finding count of the flow {key} ({err})"
                ))
            })?;
        Ok(())
    }

    /// Schreibt einen Befund an seinen Flow (HUM-256).
    ///
    /// `idx` ist die Zahl der Befunde, die schon dastehen; der Schreib-Thread
    /// ist der einzige Schreiber, also ergibt das die Reihenfolge des
    /// Eintreffens ohne Lücke. Stehen schon [`MAX_FLOW_DIAGNOSTICS`] da, fällt
    /// der Befund weg wie in der Registry, und zwar in derselben Anweisung,
    /// ohne getrenntes `SELECT`.
    ///
    /// Gibt es den Flow nicht, fällt der Befund ebenfalls still weg. Seine
    /// Zeile kann fehlen, weil ihr Schreiben scheiterte (dann ist die Störung
    /// schon gemeldet) oder weil ein Befund an einem Flow hängt, der nie eine
    /// Zeile bekam; ein Verstoß gegen den Fremdschlüssel wäre sonst ein
    /// zweiter Schreibfehler und hieße in der Oberfläche „Aufzeichnung
    /// gestört", obwohl nichts verloren ging, was die Historie zeigen könnte.
    fn write_diagnostic(&self, diagnostic: &DiagnosticWrite) -> Result<(), RecorderError> {
        let key = diagnostic.flow.to_string();
        self.conn
            .execute(
                "INSERT INTO diagnostics (flow_id, idx, code, severity, title, why, docs, \
                 fix_kind, fix_key, fix_value) SELECT ?1, COUNT(*), ?2, ?3, ?4, ?5, ?6, ?7, ?8, \
                 ?9 FROM diagnostics WHERE flow_id = ?1 HAVING COUNT(*) < ?10 \
                 AND EXISTS (SELECT 1 FROM flows WHERE id = ?1)",
                rusqlite::params![
                    key,
                    diagnostic.code,
                    diagnostic.severity,
                    diagnostic.title,
                    diagnostic.why,
                    diagnostic.docs,
                    diagnostic.fix_kind,
                    diagnostic.fix_key,
                    diagnostic.fix_value,
                    i64::try_from(MAX_FLOW_DIAGNOSTICS).unwrap_or(i64::MAX),
                ],
            )
            .map(|_rows| ())
            .map_err(|err| {
                storage_failed(format!(
                    "could not record the diagnostic {} of the flow {key} ({err})",
                    diagnostic.code
                ))
            })
    }

    /// Trägt Apex und Katalog-Kennung nach.
    fn write_domain(
        &self,
        flow: FlowId,
        apex: Option<&str>,
        catalog_id: Option<&str>,
    ) -> Result<(), RecorderError> {
        let key = flow.to_string();
        self.conn
            .execute(
                "UPDATE flows SET apex = COALESCE(?2, apex), catalog_id = COALESCE(?3, catalog_id) \
                 WHERE id = ?1",
                rusqlite::params![key, apex, catalog_id],
            )
            .map(|_rows| ())
            .map_err(|err| {
                storage_failed(format!(
                    "could not record the domain of the flow {key} ({err})"
                ))
            })
    }

    /// Trägt nach, woran ein Flow gescheitert ist.
    ///
    /// Wie bei [`FlowEvent::Failed`] bleibt ein schon gesetzter Grund stehen;
    /// der erste ist der, der den Flow beendet hat.
    fn write_flow_error(&self, flow: FlowId, error: &str) -> Result<(), RecorderError> {
        let key = flow.to_string();
        self.conn
            .execute(
                "UPDATE flows SET error = COALESCE(error, ?2) WHERE id = ?1",
                rusqlite::params![key, error],
            )
            .map(|_rows| ())
            .map_err(|err| {
                storage_failed(format!(
                    "could not record the error of the flow {key} ({err})"
                ))
            })
    }

    /// Hält eine Regel fest, wie sie zum Zeitpunkt der Entscheidung aussah.
    /// Schreibt den Vermerk und den selbst geschriebenen Status eines
    /// Meta-Flusses.
    ///
    /// `decision` bleibt dabei `NULL`. Das ist der Punkt: Über eine
    /// Meta-Anfrage entscheidet niemand, und jede Auswertung über
    /// Entscheidungen lässt sie damit von selbst aus (HUM-103).
    fn write_meta(&self, flow: FlowId, status: u16) -> Result<(), RecorderError> {
        self.update(
            &flow,
            "UPDATE flows SET meta = 1, status = ?2 WHERE id = ?1",
            rusqlite::params![flow.to_string(), i64::from(status)],
        )
    }

    fn write_rule(&self, id: &str, yaml: &str, at: i64) -> Result<(), RecorderError> {
        self.conn
            .execute(
                "INSERT INTO rules_snapshot (id, yaml, first_seen, deleted_at) \
                 VALUES (?1, ?2, ?3, NULL) ON CONFLICT(id) DO UPDATE SET yaml = excluded.yaml, \
                 deleted_at = NULL",
                rusqlite::params![id, yaml, at],
            )
            .map(|_rows| ())
            .map_err(|err| storage_failed(format!("could not snapshot the rule {id} ({err})")))
    }

    /// Schreibt die Zusammenfassung eines Sandbox-Laufs.
    ///
    /// Ein zweiter Lauf derselben Sandbox-Kennung überschreibt die Zeile: Es
    /// gibt genau eine Zusammenfassung je Lauf, und die letzte ist die
    /// vollständige.
    fn write_session_summary(
        &self,
        session: SessionId,
        sandbox: SandboxId,
        at: i64,
        json: &str,
    ) -> Result<(), RecorderError> {
        self.conn
            .execute(
                "INSERT INTO session_summaries (sandbox_id, session_id, created, json) \
                 VALUES (?1, ?2, ?3, ?4) ON CONFLICT(sandbox_id) DO UPDATE SET \
                 session_id = excluded.session_id, created = excluded.created, \
                 json = excluded.json",
                rusqlite::params![
                    sandbox.to_string(),
                    session.to_string(),
                    at,
                    json.as_bytes()
                ],
            )
            .map(|_rows| ())
            .map_err(|err| {
                storage_failed(format!(
                    "could not store the session summary of sandbox {sandbox} ({err})"
                ))
            })
    }

    /// Vermerkt, dass es eine Regel nicht mehr gibt.
    fn write_rule_deleted(&self, id: &str, at: i64) -> Result<(), RecorderError> {
        self.conn
            .execute(
                "UPDATE rules_snapshot SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
                rusqlite::params![id, at],
            )
            .map(|_rows| ())
            .map_err(|err| {
                storage_failed(format!("could not mark the rule {id} as deleted ({err})"))
            })
    }

    /// Erhebt die Statistiken, aus denen der Abfrageplaner seine Wege wählt.
    ///
    /// Das gebündelte `SQLite` ist mit `SQLITE_ENABLE_STAT4` übersetzt, also
    /// hält `ANALYZE` nicht nur die Zeilenzahl je Index fest, sondern Stichproben
    /// über die Werte. Erst damit unterscheidet der Planer beim Filter `host:`
    /// den häufigen Host (dann lohnt der Lauf über `flows_ts` mit frühem
    /// Abbruch am `LIMIT`) vom seltenen (dann lohnt der Bereich über
    /// `flows_host_rev`). Ohne Statistiken rät er, und einer der beiden Fälle
    /// wird um ein Vielfaches langsamer.
    ///
    /// Läuft nach jedem Aufräumlauf, also üblicherweise einmal am Tag.
    fn analyze(&mut self) -> Result<(), RecorderError> {
        self.conn
            .execute_batch("ANALYZE;")
            .map_err(|err| storage_failed(format!("could not analyze the recorder ({err})")))
    }

    /// Löscht alles, was vor `before` liegt, und die Blobs, auf die danach
    /// niemand mehr zeigt.
    ///
    /// Gelöscht wird genau das: Flows mit `ts < before` samt ihren Nachrichten,
    /// Funden und Befunden, Sitzungen, die danach leer und beendet sind, und
    /// Regel-Schnappschüsse, die vor `before` gelöscht wurden. Ein Blob wird
    /// erst entfernt, nachdem die Transaktion committet ist und eine erneute
    /// Abfrage zeigt, dass keine Zeile mehr auf ihn zeigt.
    fn purge(&mut self, before: i64) -> Result<PurgeReport, RecorderError> {
        let mut report = PurgeReport::default();

        self.conn
            .execute_batch(
                "BEGIN;\nCREATE TEMP TABLE IF NOT EXISTS purge_ids (id TEXT PRIMARY KEY);\n\
                 DELETE FROM purge_ids;",
            )
            .map_err(|err| storage_failed(format!("could not start the retention pass ({err})")))?;

        let result = self.purge_inside(before, &mut report);
        match result {
            Ok(candidates) => {
                self.conn.execute_batch("COMMIT;").map_err(|err| {
                    storage_failed(format!("could not commit the retention pass ({err})"))
                })?;
                report.blobs = self.drop_unreferenced(&candidates);
                Ok(report)
            }
            Err(err) => {
                let _ignored = self.conn.execute_batch("ROLLBACK;");
                Err(err)
            }
        }
    }

    /// Der Teil des Aufräumens, der in der Transaktion läuft.
    fn purge_inside(
        &self,
        before: i64,
        report: &mut PurgeReport,
    ) -> Result<Vec<[u8; 32]>, RecorderError> {
        self.conn
            .execute(
                "INSERT INTO purge_ids (id) SELECT id FROM flows WHERE ts < ?1",
                rusqlite::params![before],
            )
            .map_err(|err| storage_failed(format!("could not select the old flows ({err})")))?;

        let candidates = {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT DISTINCT blob_sha256 FROM messages WHERE blob_sha256 IS NOT NULL \
                     AND flow_id IN (SELECT id FROM purge_ids)",
                )
                .map_err(|err| {
                    storage_failed(format!("could not list the blobs of old flows ({err})"))
                })?;
            let rows = statement
                .query_map([], |row| row.get::<_, Vec<u8>>(0))
                .map_err(|err| {
                    storage_failed(format!("could not read the blobs of old flows ({err})"))
                })?;
            let mut out = Vec::new();
            for row in rows {
                let bytes = row.map_err(|err| {
                    storage_failed(format!("could not read a blob reference ({err})"))
                })?;
                if let Ok(sha256) = <[u8; 32]>::try_from(bytes.as_slice()) {
                    out.push(sha256);
                }
            }
            out
        };

        report.findings = self.delete(
            "DELETE FROM findings WHERE flow_id IN (SELECT id FROM purge_ids)",
            rusqlite::params![],
        )?;
        // Die Befunde fallen mit ihrem Flow (HUM-256). Ohne diese Zeile
        // verweigerte der Fremdschlüssel das Löschen des Flows, und der ganze
        // Lauf ginge zurück.
        report.diagnostics = self.delete(
            "DELETE FROM diagnostics WHERE flow_id IN (SELECT id FROM purge_ids)",
            rusqlite::params![],
        )?;
        report.messages = self.delete(
            "DELETE FROM messages WHERE flow_id IN (SELECT id FROM purge_ids)",
            rusqlite::params![],
        )?;
        report.flows = self.delete(
            "DELETE FROM flows WHERE id IN (SELECT id FROM purge_ids)",
            rusqlite::params![],
        )?;
        report.sessions = self.delete(
            "DELETE FROM sessions WHERE ended_at IS NOT NULL AND ended_at < ?1 \
             AND id NOT IN (SELECT session_id FROM flows)",
            rusqlite::params![before],
        )?;
        self.delete(
            "DELETE FROM rules_snapshot WHERE deleted_at IS NOT NULL AND deleted_at < ?1",
            rusqlite::params![before],
        )?;
        self.conn
            .execute_batch("DELETE FROM purge_ids;")
            .map_err(|err| storage_failed(format!("could not clear the retention list ({err})")))?;
        Ok(candidates)
    }

    /// Führt ein `DELETE` aus und zählt die Zeilen.
    fn delete(&self, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Result<u64, RecorderError> {
        self.conn
            .execute(sql, params)
            .map(|rows| u64::try_from(rows).unwrap_or(0))
            .map_err(|err| storage_failed(format!("could not delete old rows ({err}): {sql}")))
    }

    /// Führt einen Aufräumplan aus ([`crate::cleanup::execute`]) und
    /// entfernt danach die Blob-Dateien, die der Plan nennt und auf die
    /// keine Zeile mehr zeigt. Ein Blob, dessen Zeile gerade unterwegs ist
    /// (angemeldet), bleibt; der Eintrag sagt es.
    fn cleanup(
        &mut self,
        scope: &CleanupScope,
        live: &LiveState,
        digest: &str,
    ) -> Result<Executed, RecorderError> {
        let executed = crate::cleanup::execute(&self.conn, &self.blobs, scope, live, digest)?;
        let Executed::Done { plan, mut outcomes } = executed else {
            return Ok(executed);
        };
        for (item, outcome) in plan.items.iter().zip(outcomes.iter_mut()) {
            for (sha256, len) in item.blobs() {
                match self.drop_one(sha256) {
                    Ok(true) => outcome.bytes = outcome.bytes.saturating_add(*len),
                    Ok(false) => {}
                    Err(why) => outcome.reason = Some(why),
                }
            }
        }
        let _ignored = self.analyze();
        Ok(Executed::Done { plan, outcomes })
    }

    /// Entfernt eine Blob-Datei, wenn keine Zeile mehr auf sie zeigt und sie
    /// nicht angemeldet ist; `Ok(false)`, wenn sie bleibt oder schon fehlte.
    fn drop_one(&self, sha256: &[u8; 32]) -> Result<bool, String> {
        match self
            .blobs
            .remove_if_unused(sha256, || self.unreferenced(sha256))
        {
            Ok(BlobRemoval::Removed) => Ok(true),
            Ok(BlobRemoval::Used | BlobRemoval::Absent) => Ok(false),
            Ok(BlobRemoval::Reserved) => Err(
                "a body file stays because a request with the same content is being recorded"
                    .to_owned(),
            ),
            Err(err) => Err(format!(
                "a body file could not be removed: {}",
                err.into_diagnostic().why
            )),
        }
    }

    /// Wahr, wenn keine Zeile in `messages` den Blob nennt.
    fn unreferenced(&self, sha256: &[u8; 32]) -> Result<bool, RecorderError> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE blob_sha256 = ?1",
                rusqlite::params![sha256.as_slice()],
                |row| row.get::<_, i64>(0),
            )
            .map(|used| used == 0)
            .map_err(|err| {
                storage_failed(format!(
                    "could not check whether a blob is still referenced ({err})"
                ))
            })
    }

    /// Entfernt die Blobs, auf die nach dem Aufräumen niemand mehr zeigt.
    ///
    /// Ein angemeldeter Blob bleibt liegen, auch wenn gerade keine Zeile auf
    /// ihn zeigt: seine Zeile ist unterwegs. Ohne diese Ausnahme gäbe es ein
    /// schmales Fenster, in dem ein Aufräumlauf den Body einer Anfrage löschte,
    /// die denselben Inhalt noch einmal schickt.
    fn drop_unreferenced(&mut self, candidates: &[[u8; 32]]) -> u64 {
        let mut removed = 0;
        for sha256 in candidates {
            match self
                .blobs
                .remove_if_unused(sha256, || self.unreferenced(sha256))
            {
                Ok(BlobRemoval::Removed) => removed += 1,
                Ok(_) => {}
                Err(err) => self.report(err),
            }
        }
        removed
    }
}

/// Wahr, wenn `SQLite` mit `err` sagt, dass die Datenbank als Ganzes nicht
/// verfügbar ist: gesperrt, nicht zu öffnen, nur lesbar oder keine Datenbank.
fn database_unavailable(err: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode;
    matches!(
        err.sqlite_error_code(),
        Some(
            ErrorCode::CannotOpen
                | ErrorCode::DatabaseBusy
                | ErrorCode::DatabaseLocked
                | ErrorCode::NotADatabase
                | ErrorCode::ReadOnly
        )
    )
}

/// Der Wert für `flows.upgrade`.
fn upgrade_of(headers: &HeaderMap, scheme: Scheme) -> Option<String> {
    if matches!(scheme, Scheme::Ws | Scheme::Wss) {
        return Some("websocket".to_owned());
    }
    let value = headers.get("upgrade")?.to_str().ok()?;
    if value.eq_ignore_ascii_case("websocket") {
        Some("websocket".to_owned())
    } else {
        None
    }
}

/// Die Regel hinter einer Entscheidung, als Text.
fn rule_of(source: DecisionSource, reason: Option<BlockReason>) -> Option<String> {
    if let DecisionSource::Rule(id) = source {
        return Some(id.to_string());
    }
    match reason {
        Some(BlockReason::Rule(id)) => Some(id.to_string()),
        _ => None,
    }
}

/// Der Satz, den ein **Mensch** beim Blocken an den Agenten gerichtet hat.
///
/// Genau eine Entscheidung trägt einen: `Decision::Block` mit
/// [`BlockReason::User`] aus der Quelle [`DecisionSource::User`]. Das ist der
/// Weg über `Decide` (`humanitl_ipc::validate::decision_of` setzt den Grund
/// fest auf `User`, und `HoldQueue::decide` die Quelle auf `User`), also die
/// Oberfläche und das Terminal. Die Spalte heißt „was der Mensch geschrieben
/// hat", und nur dieser Weg belegt das.
///
/// Alles andere ergibt `NULL`, auch wenn es eine Sperre mit Text ist:
///
/// - eine Freigabe, eine bearbeitete Freigabe und ein Ablauf haben keine Notiz;
/// - eine Sperre des Systems hat einen Text, aber keinen Verfasser. Der harte
///   Block auf ein prüfsummen-sicheres Geheimnis
///   (`hold.hard_block_checksum_secrets`, `BlockReason::Secret`,
///   `DecisionSource::System`) schreibt seinen Satz selbst; er steht in der
///   403-Antwort, damit der Agent ihn liest, und er gehört nicht in eine
///   Spalte, die als Wort des Menschen gelesen, angezeigt und exportiert wird
///   (HUM-117);
/// - eine Sperre durch eine Regel führt ohnehin keine Notiz
///   (`humanitl_proxy::pipeline`), und die Notiz **einer Regel** ist eine
///   andere Sache, die den Agenten nie erreicht (HUM-073).
///
/// Gesäubert wird hier, beim Schreiben, und mit derselben Funktion, die auch
/// die 403-Antwort baut ([`sanitize_note`]): Die Aufzeichnung trägt damit
/// genau den Text, den der Agent im Rumpf und in `X-Humanitl-Note` gesehen
/// hat, und der Leser muss später nichts raten.
fn decision_note(decision: &Decision, source: DecisionSource) -> Option<String> {
    match (decision, source) {
        (
            Decision::Block {
                reason: BlockReason::User,
                note,
            },
            DecisionSource::User,
        ) => note.as_deref().map(sanitize_note),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_core::http::HeaderValue;
    use humanitl_core::{BlockReason, Decision, DecisionSource, HeaderMap, RuleId, Scheme};

    use super::{decision_note, rule_of, upgrade_of};

    #[test]
    fn a_websocket_upgrade_is_recognised_from_header_and_scheme() {
        let mut headers = HeaderMap::new();
        assert_eq!(upgrade_of(&headers, Scheme::Https), None);
        headers.insert("upgrade", HeaderValue::from_static("WebSocket"));
        assert_eq!(
            upgrade_of(&headers, Scheme::Https),
            Some("websocket".to_owned())
        );
        assert_eq!(
            upgrade_of(&HeaderMap::new(), Scheme::Wss),
            Some("websocket".to_owned())
        );
    }

    #[test]
    fn the_rule_comes_from_the_source_or_from_the_block_reason() {
        let id = RuleId::new();
        assert_eq!(
            rule_of(DecisionSource::Rule(id), None),
            Some(id.to_string())
        );
        assert_eq!(
            rule_of(DecisionSource::User, Some(BlockReason::Rule(id))),
            Some(id.to_string())
        );
        assert_eq!(rule_of(DecisionSource::User, Some(BlockReason::User)), None);
    }

    #[test]
    fn only_a_block_carries_a_note_and_it_is_sanitised_before_it_is_stored() {
        let plain = Decision::Block {
            reason: BlockReason::User,
            note: Some("use PyPI".to_owned()),
        };
        assert_eq!(
            decision_note(&plain, DecisionSource::User),
            Some("use PyPI".to_owned())
        );

        // Genau die Säuberung der 403-Antwort: Ein Zeilenumbruch wird zum
        // Leerzeichen, damit die Aufzeichnung trägt, was der Agent gelesen hat.
        let two_lines = Decision::Block {
            reason: BlockReason::User,
            note: Some("nein\r\ndecision=allow".to_owned()),
        };
        assert_eq!(
            decision_note(&two_lines, DecisionSource::User),
            Some("nein decision=allow".to_owned())
        );

        assert_eq!(decision_note(&Decision::Allow, DecisionSource::User), None);
        assert_eq!(
            decision_note(&Decision::TimedOut, DecisionSource::Timeout),
            None
        );
        assert_eq!(
            decision_note(
                &Decision::Block {
                    reason: BlockReason::Timeout,
                    note: None,
                },
                DecisionSource::Timeout
            ),
            None
        );
    }

    /// Ein Text, den die Maschine geschrieben hat, ist keine Notiz.
    ///
    /// Der harte Block auf ein prüfsummen-sicheres Geheimnis schickt seinen
    /// eigenen Satz an den Agenten (`hold.hard_block_checksum_secrets`). Er
    /// steht in der 403-Antwort und gehört nicht in eine Spalte, die als Wort
    /// des Menschen angezeigt und exportiert wird (HUM-117).
    #[test]
    fn a_block_the_system_decided_leaves_the_column_empty() {
        let hard = Decision::Block {
            reason: BlockReason::Secret,
            note: Some(
                "a checksum-confirmed secret was found in this request and \
                 hold.hard_block_checksum_secrets is on"
                    .to_owned(),
            ),
        };
        assert_eq!(decision_note(&hard, DecisionSource::System), None);

        // Auch nicht, wenn ein Weg denselben Grund einmal mit einer anderen
        // Quelle meldet: beide Hälften müssen stimmen.
        assert_eq!(decision_note(&hard, DecisionSource::User), None);
        let by_rule = Decision::Block {
            reason: BlockReason::Rule(RuleId::new()),
            note: Some("intern: Kunde Meier".to_owned()),
        };
        assert_eq!(decision_note(&by_rule, DecisionSource::User), None);
        assert_eq!(
            decision_note(
                &Decision::Block {
                    reason: BlockReason::User,
                    note: Some("use PyPI".to_owned()),
                },
                DecisionSource::System
            ),
            None
        );
    }

    /// Eine gesperrte, nur lesbare oder fremde Datei ist nicht verfügbar
    /// (`RECORDER_001`); eine volle Platte ist ein Schreibfehler
    /// (`RECORDER_003`, HUM-250).
    #[test]
    fn a_locked_database_is_unavailable_a_full_disk_is_a_write_failure() {
        use rusqlite::ffi;

        let failure = |code: i32| rusqlite::Error::SqliteFailure(ffi::Error::new(code), None);
        for code in [
            ffi::SQLITE_BUSY,
            ffi::SQLITE_LOCKED,
            ffi::SQLITE_CANTOPEN,
            ffi::SQLITE_NOTADB,
            ffi::SQLITE_READONLY,
        ] {
            assert!(super::database_unavailable(&failure(code)), "{code}");
        }
        for code in [ffi::SQLITE_FULL, ffi::SQLITE_IOERR, ffi::SQLITE_CONSTRAINT] {
            assert!(!super::database_unavailable(&failure(code)), "{code}");
        }
    }
}
