//! Aufzeichnung von Flows in `SQLite` samt Blob-Speicher.
//!
//! Siehe `docs/ARCHITECTURE.md` für die Schichtung und `backlog/CONVENTIONS.md`
//! Abschnitt 3.1 für die erlaubten Abhängigkeiten dieser Crate.
//!
//! Der Recorder setzt ADR-008 um: alles wird aufgezeichnet, und zwar dauerhaft.
//! Die Oberfläche hält nie mehr als eine Seite im Speicher; History, Export und
//! `ListFlows` lesen ausschließlich hier.
//!
//! # Aufbau
//!
//! ```text
//! FlowEvent ──apply──┐
//! Bodies ──store_message──┤   mpsc   ┌──────────────┐   SQLite (WAL)
//! Antwort ──ResponseSink──┼─────────>│ Writer-Thread│──> humanitl.db
//! Funde ──store_findings──┘          └──────────────┘    blobs/<xx>/<sha256>
//!
//! ListFlows / GetFlow ──spawn_blocking──> ReadPool (nur lesende Verbindungen)
//! ```
//!
//! Geschrieben wird in genau einem Thread, weil `rusqlite::Connection` `!Sync`
//! ist; gelesen wird nebenläufig auf eigenen Verbindungen. Im WAL-Modus stören
//! sich beide nicht (`https://www.sqlite.org/wal.html`).
//!
//! # Was hier nicht steht
//!
//! Bodies stehen nie in einem Logeintrag und nie in einem `Diagnostic`. Ein
//! Fehlertext nennt Flow-Id, Spalte und Pfad, nie Inhalt. Die Datenbankdateien
//! sind `0600`, die Verzeichnisse `0700`.
//!
//! # Beispiel
//!
//! ```no_run
//! use std::path::Path;
//! use humanitl_recorder::{Recorder, RecorderSettings};
//!
//! # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
//! let recorder = Recorder::open(
//!     Path::new("/tmp/humanitl.db"),
//!     Path::new("/tmp/blobs"),
//!     RecorderSettings::default(),
//! )?;
//! let page = recorder.list_flows(&"host:github.com".parse()?).await?;
//! println!("{} Zeilen", page.rows.len());
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod anchors;
mod blob;
mod cleanup;
mod credential_rows;
mod error;
mod filter;
mod health;
mod hostkey;
mod message;
mod pending_blobs;
mod projects;
mod query;
mod retention;
mod schema;
mod settings;
mod sink;
mod types;
mod writer;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use bytes::Bytes;
use humanitl_core::credential_header::ShownHeader;
use humanitl_core::diagnostics::codes;
use humanitl_core::ids::SandboxId;
use humanitl_core::{
    BodyRecording, BodyRef, Diagnostic, Finding, FindingLocation, FixAction, FlowEvent, FlowId,
    HeaderMap, Rule, RuleId, SecretMasks, SessionId, Severity,
};
use tokio::sync::{broadcast, oneshot};

pub use crate::anchors::{AnchorStore, AuditAnchor, read_anchors};
pub use crate::blob::{BlobRemoval, BlobReservation, BlobStore, ORPHAN_GRACE};
pub use crate::cleanup::{
    CleanupItem, CleanupKind, CleanupOutcome, CleanupPlan, CleanupScope, CleanupTarget, Executed,
    Kept, KeptReason, LiveState, WaitingLayer,
};
pub use crate::error::RecorderError;
pub use crate::filter::KEYS as FILTER_KEYS;
pub use crate::health::{OutageEntry, is_outage};
// Der reine Einstieg der Filtersprache, ohne Datenbank: `ListFlows` ruft ihn
// über `query::list_flows`, das Fuzz-Target `flow_filter` direkt (HUM-056).
pub use crate::filter::{Filter, Param as FilterParam, parse as parse_filter};
pub use crate::hostkey::{host_key, suffix_range};
pub use crate::projects::{
    ProjectFolder, ProjectRow, ProjectStart, Registered, last_started_agent_in, same_place,
};
pub use crate::query::ReadPool;
pub use crate::retention::{DAY_SECS, RETENTION_INTERVAL, Retention};
pub use crate::schema::{MIGRATIONS, Migration, latest_version};
pub use crate::settings::RecorderSettings;
pub use crate::sink::ResponseSink;
pub use crate::types::{
    COUNT_CEILING, Cursor, CursorKey, DEFAULT_LIMIT, DiagnosticRecord, Dir, FindingRecord,
    FlowDetail, FlowPage, FlowQuery, FlowSummary, MAX_LIMIT, MessageRecord, PurgeReport,
    SessionMeta, SessionSummaryRow, SortKey, millis,
};
pub use crate::writer::{BATCH_COMMANDS, BATCH_INTERVAL};

use crate::error::storage_failed;
use crate::health::Reporter;
use crate::writer::{DiagnosticWrite, MessageWrite, Writer, WriterCmd, WriterHandle};

/// Der Stand des Schemas, mit dem die Bodies der Wartung des Agent-Depots
/// herausgenommen werden (`V15__maintenance_bodies.sql`, GitHub #281).
const MAINTENANCE_BODIES_SCHEMA: u32 = 15;

/// Die Prüfsumme eines Bodys, der nicht aufgezeichnet wurde (GitHub #281):
/// nur Nullen, wie [`Recorder::get_flow`] sie für eine Zeile ohne
/// `body_inline` und ohne `blob_sha256` liest.
const NOT_RECORDED: [u8; 32] = [0; 32];

/// So viele Befunde warten höchstens im Strom, bevor der langsamste Zuhörer
/// Ereignisse verliert.
const DIAGNOSTIC_BUFFER: usize = 256;

/// Das Handle auf die Aufzeichnung.
///
/// `Clone + Send + Sync`; jede Kopie schreibt in denselben Thread und liest aus
/// demselben Vorrat an Verbindungen. Der Schreib-Thread endet, wenn die letzte
/// Kopie fällt.
#[derive(Clone)]
pub struct Recorder {
    writer: Arc<WriterHandle>,
    read: Arc<ReadPool>,
    blobs: Arc<BlobStore>,
    settings: RecorderSettings,
    diagnostics: Reporter,
    db: Arc<PathBuf>,
    /// Geheimnisse, die in Kopfzeilen nie im Klartext gespeichert werden
    /// (HUM-140).
    masks: SecretMasks,
    /// Warum alte Zugangsdaten noch in der Datei stehen können
    /// ([`Recorder::old_credentials`]).
    old_credentials: Arc<Mutex<Option<Diagnostic>>>,
    /// Ob [`Recorder::store_message`] und die Mitschnitte Bodies schreiben
    /// (GitHub #281); siehe [`Recorder::with_bodies`].
    bodies: BodyRecording,
}

impl core::fmt::Debug for Recorder {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Recorder")
            .field("db", &self.db)
            .field("blobs", &self.blobs.root())
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl Recorder {
    /// Öffnet die Aufzeichnung, migriert das Schema und startet den Schreiber.
    ///
    /// Legt Datenverzeichnis (`0700`), Datenbank (`0600`) und Blob-Speicher
    /// (`0700`) an, falls sie fehlen, räumt liegengebliebene Temp-Dateien weg
    /// und entfernt Blobs, auf die niemand mehr zeigt und die älter sind als
    /// [`ORPHAN_GRACE`]. Damit übersteht die Aufzeichnung einen Absturz
    /// zwischen dem Schreiben eines Blobs und dem seiner Zeile.
    ///
    /// Dazu entfernt es die Blob-Dateien, die eine Migration zum Löschen
    /// vorgemerkt hat und auf die keine Zeile mehr zeigt: die Bodies, die
    /// eine frühere Fassung für die Wartung des Agent-Depots aufgezeichnet
    /// hat (`V15__maintenance_bodies.sql`, GitHub #281). Die Zugangsdaten in
    /// alten Kopfzeilen entfernt danach der Schreib-Thread nebenher
    /// (`V16__credential_headers.sql`, GitHub #312); darauf wartet niemand.
    ///
    /// # Errors
    ///
    /// Ein [`Diagnostic`] mit `RECORDER_001`, wenn ein Verzeichnis, die
    /// Datenbank oder eine Migration nicht durchgeht, oder mit `RECORDER_004`,
    /// wenn der Blob-Speicher nicht benutzbar ist.
    pub fn open(db: &Path, blobs: &Path, settings: RecorderSettings) -> Result<Self, Diagnostic> {
        Self::open_inner(db, blobs, settings).map_err(RecorderError::into_diagnostic)
    }

    /// Der Rumpf von [`Recorder::open`], damit jeder Fehler denselben Weg geht.
    fn open_inner(
        db: &Path,
        blobs: &Path,
        settings: RecorderSettings,
    ) -> Result<Self, RecorderError> {
        let settings = settings.normalized();
        let conn = schema::open_write(db)?;
        let before = schema::user_version(&conn, db)?;
        schema::migrate(&conn, db)?;
        // Die Migration ist die erste Transaktion; erst dadurch entstehen
        // `-wal` und `-shm`, und zwar mit der Standardmaske des Prozesses. Sie
        // tragen den frischesten Teil der Aufzeichnung, also werden sie hier
        // auf `0600` gesetzt und nicht erst beim nächsten Start.
        schema::restrict(db)?;
        let backfilled = schema::backfill_host_rev(&conn)?;
        if backfilled > 0 {
            tracing::info!(rows = backfilled, "recorder backfilled host_rev");
        }

        let store = Arc::new(BlobStore::open(blobs)?);
        let removed_temp = store.sweep_temp();
        // Die Dateien der Bodies, die eine Migration herausgenommen hat
        // (`V15__maintenance_bodies.sql`, GitHub #281), fallen hier, vor dem
        // ersten Flow dieses Starts.
        match pending_blobs::remove_pending_blobs(&conn, &store) {
            Ok(done) if done.removed > 0 || done.kept > 0 => tracing::info!(
                removed = done.removed,
                kept = done.kept,
                "recorder removed the body files of maintenance sessions"
            ),
            Ok(_) => {}
            Err(err) => {
                let diagnostic = err.into_diagnostic();
                tracing::warn!(
                    code = diagnostic.code.as_str(),
                    why = %diagnostic.why,
                    "the body files of maintenance sessions stay until the next start"
                );
            }
        }
        // Hat dieser Start V15 angewandt, steht die alte Fassung der Seiten
        // noch im Write-Ahead-Log. Der Checkpoint schreibt die neue in die
        // Datei, wo `secure_delete` den alten Inhalt schon genullt hat, und
        // kürzt das Log auf null Bytes (GitHub #281). Ein `VACUUM` danach
        // entfernte nichts mehr, was `secure_delete` nicht schon genullt hat;
        // es verkleinerte nur die Datei und kostete dafür Zeit und Platz in
        // der Größe der ganzen Aufzeichnung (gemessen: gut eine Sekunde und
        // ein zweites Mal die Datei im Log für 290 MB), und das ohne
        // Gewinn für das, was gelöscht ist. Deshalb bleibt es weg.
        if before < MAINTENANCE_BODIES_SCHEMA
            && let Err(err) = schema::truncate_wal(&conn)
        {
            let diagnostic = err.into_diagnostic();
            tracing::warn!(
                code = diagnostic.code.as_str(),
                why = %diagnostic.why,
                "old bodies of maintenance sessions may stay in the recorder log until it is \
                 checkpointed"
            );
        }
        if before == 0 {
            credential_rows::nothing_old(&conn)?;
        }
        let rework = credential_rows::Rework::pending(&conn, db)?;
        let referenced = query::referenced_blobs(&conn)?;
        let removed_orphans = store.sweep_orphans(&referenced, SystemTime::now());
        if removed_temp > 0 || removed_orphans > 0 {
            tracing::info!(
                temp = removed_temp,
                orphans = removed_orphans,
                "recorder swept leftover blobs"
            );
        }

        let (diagnostics, _idle) = broadcast::channel(DIAGNOSTIC_BUFFER);
        let diagnostics = Reporter::new(diagnostics);
        let (tx, rx) = mpsc::channel::<WriterCmd>();
        let old_credentials = Arc::new(Mutex::new(None));
        let mut writer = Writer::new(conn, db, Arc::clone(&store), diagnostics.clone());
        if let Some(rework) = rework {
            writer = writer.with_rework(rework, Arc::clone(&old_credentials));
        }
        let join = std::thread::Builder::new()
            .name("humanitl-recorder".to_owned())
            .spawn(move || writer.run(&rx))
            .map_err(|err| {
                storage_failed(format!("could not start the recorder thread ({err})"))
            })?;

        Ok(Self {
            writer: Arc::new(WriterHandle::new(tx, join)),
            read: Arc::new(ReadPool::new(db)),
            blobs: store,
            settings,
            diagnostics,
            db: Arc::new(db.to_path_buf()),
            masks: SecretMasks::default(),
            old_credentials,
            bodies: BodyRecording::Kept,
        })
    }

    /// Dieselbe Aufzeichnung, die die Bodies nach `bodies` behandelt
    /// (GitHub #281).
    ///
    /// Mit [`BodyRecording::Dropped`] schreiben [`Recorder::store_message`],
    /// [`Recorder::begin_response`] und [`Recorder::begin_request`] die Zeile
    /// in `messages` mit Kopfzeilen, Inhaltstyp und voller Größe, aber ohne
    /// Body: `body_inline` und `blob_sha256` bleiben leer, und keine Datei
    /// entsteht im Blob-Speicher, auch keine Temp-Datei. Alles andere teilt
    /// die Kopie mit dem Original (Schreib-Thread, Masken, Lesevorrat).
    ///
    /// Die Entscheidung trifft der Aufrufer je Flow ([`humanitl_core::Flow::bodies`]);
    /// diese Crate kennt die Art einer Sitzung nicht.
    #[must_use]
    pub fn with_bodies(&self, bodies: BodyRecording) -> Self {
        Self {
            bodies,
            ..self.clone()
        }
    }

    /// Nimmt `secret` in die Masken auf: Ab jetzt steht es in keiner
    /// aufgezeichneten Kopfzeile und keinem aufgezeichneten Pfad mehr im
    /// Klartext, sondern als `••••` (HUM-140).
    ///
    /// Der Daemon ruft das mit dem Zugangsschlüssel des Modells auf, bevor er
    /// ihn einer Sandbox gibt, und nennt dabei das Ziel (`host:port`), dem er
    /// gehört; nur dort, in `Authorization`, ist er kein Fund
    /// ([`SecretMasks::expected_at`]). Die Liste gilt für alle Klone dieser
    /// Aufzeichnung und bis zum Ende des Prozesses.
    pub fn mask_secret(&self, secret: &str, authority: Option<&str>) {
        self.masks.add_for(secret, authority);
    }

    /// Wie [`Recorder::mask_secret`], mit der Kopfzeile, in der der
    /// Schlüssel an `authority` steht, etwa `x-api-key` für Claude Code
    /// (HUM-514, [`SecretMasks::expected_in`]).
    pub fn mask_secret_in(&self, secret: &str, authority: Option<&str>, header: &str) {
        self.masks.add_for_header(secret, authority, header);
    }

    /// Die Masken dieser Aufzeichnung, als geteilter Wert.
    ///
    /// Der Daemon gibt sie dem Scanner der Funde: Ein Schlüssel, den
    /// [`Recorder::mask_secret`] einträgt, ist in `Authorization` an seinem
    /// eigenen Ziel kein Fund mehr, überall sonst weiter einer (HUM-140).
    #[must_use]
    pub fn masks(&self) -> SecretMasks {
        self.masks.clone()
    }

    /// `headers` mit Name und Text, so wie diese Aufzeichnung sie
    /// schreiben würde: Originalreihenfolge, jedes Geheimnis der Masken als
    /// `••••` (HUM-140).
    ///
    /// Für `GetFlow` über einen gehaltenen Flow, dessen Kopfzeilen aus der
    /// Live-Registry kommen (HUM-250): Sie verlassen den Daemon in derselben
    /// Form, in der sie aus der Aufzeichnung kämen.
    #[must_use]
    pub fn masked_headers(&self, headers: &HeaderMap) -> Vec<ShownHeader> {
        crate::message::masked_pairs(headers, &self.masks)
    }

    /// Das `why` eines Befunds, so wie diese Aufzeichnung es schreibt: jedes
    /// Geheimnis der Masken als `••••` (HUM-140, HUM-256).
    ///
    /// Ein Befund nennt Host und Pfad der Anfrage. Ein Schlüssel als Label
    /// eines Hostnamens steht darin klein geschrieben, deshalb läuft der Text
    /// nach [`SecretMasks::apply`] noch durch [`SecretMasks::apply_host`], das
    /// ohne Rücksicht auf die Schreibung vergleicht. Für `GetFlow` über einen
    /// Fluss, dessen Befunde aus der Live-Registry kommen: Sie verlassen den
    /// Daemon in derselben Form, in der sie aus der Aufzeichnung kämen.
    #[must_use]
    pub fn masked_why(&self, why: &str) -> String {
        let masked = self.masks.apply(why);
        self.masks.apply_host(&masked).into_owned()
    }

    /// Die Grenzen, nach denen diese Aufzeichnung arbeitet.
    #[must_use]
    pub const fn settings(&self) -> RecorderSettings {
        self.settings
    }

    /// Der Pfad der Datenbank.
    #[must_use]
    pub fn database_path(&self) -> &Path {
        &self.db
    }

    /// Der Blob-Speicher, für Prüfungen und Werkzeuge.
    #[must_use]
    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// Der Strom der Befunde des Schreib-Threads.
    ///
    /// Der Daemon hängt ihn an den Ereignisstrom (`FlowEvent::Diagnostic`),
    /// damit eine Lücke in der Aufzeichnung an derselben Stelle sichtbar wird
    /// wie der Flow, um den es geht.
    ///
    /// Ein Befund, der die Aufzeichnung als gestört meldet ([`is_outage`]),
    /// kommt einmal je Ursache; schreibt der Thread wieder ohne Fehler, folgt
    /// `RECORDER_005` (HUM-250).
    #[must_use]
    pub fn diagnostics(&self) -> broadcast::Receiver<Diagnostic> {
        self.diagnostics.subscribe()
    }

    /// `RECORDER_006`, wenn sich die Zugangsdaten früherer Fassungen in diesem
    /// Lauf nicht ganz aus der Datei entfernen ließen; sonst `None`, auch
    /// solange die Bereinigung noch läuft. `humanitl doctor` zeigt es.
    #[must_use]
    pub fn old_credentials(&self) -> Option<Diagnostic> {
        self.old_credentials
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Die Befunde der laufenden Störung, ältester zuerst, je mit dem
    /// Zeitpunkt ihres ersten Auftretens; leer, solange die Aufzeichnung
    /// schreibt.
    ///
    /// Für einen Client, der sich während der Störung verbindet: Er hat den
    /// Befund im Strom verpasst, und der Dienst liefert ihn ihm nach
    /// (HUM-250).
    #[must_use]
    pub fn outage(&self) -> Vec<OutageEntry> {
        self.diagnostics.outage()
    }

    /// Trägt eine Sitzung ein und macht sie zur laufenden.
    ///
    /// Muss vor dem ersten [`Recorder::apply`] laufen: eine Flow-Zeile braucht
    /// ihre Sitzung, und `flows.session_id` ist ein Fremdschlüssel.
    pub fn start_session(&self, meta: &SessionMeta) {
        self.send(WriterCmd::StartSession(Box::new(meta.clone())));
    }

    /// Schreibt das Ende einer Sitzung.
    pub fn end_session(&self, id: SessionId) {
        self.send(WriterCmd::EndSession {
            id,
            at: millis(SystemTime::now()),
        });
    }

    /// Schreibt fort, was ein Ereignis über den Flow sagt.
    ///
    /// Aufzurufen für jedes Ereignis des Proxys, in der Reihenfolge, in der es
    /// veröffentlicht wird. `ResponseChunk`, `Lagged` und `Diagnostic` ändern
    /// nichts; die Größe der Antwort kommt aus dem [`ResponseSink`], ein
    /// Befund am Flow geht über [`Recorder::store_diagnostic`] (HUM-256).
    ///
    /// Der Pfad samt Query und der Host einer angekommenen Anfrage gehen durch
    /// dieselben Masken wie die Kopfzeilen: Ein Schlüssel als `?api_key=…`
    /// oder als Subdomain stünde sonst im Klartext in `flows` (HUM-140).
    pub fn apply(&self, event: &FlowEvent) {
        let mut event = event.clone();
        if let FlowEvent::Received { request, .. } = &mut event {
            let path = self.masks.apply(&request.path_and_query).into_owned();
            request.path_and_query = path;
            // Der Host geht in `flows.host` und `flows.host_display`; ein
            // Schlüssel als Label einer Subdomain stünde dort sonst im
            // Klartext. Die maskierte Form ist kein gültiger Name mehr und
            // wird deshalb ohne `HostName::parse` eingesetzt; sie dient nur
            // der Aufzeichnung (HUM-140, Review).
            if let humanitl_core::HostName::Dns(name) = &request.authority.host
                && let std::borrow::Cow::Owned(masked) = self.masks.apply_host(name)
            {
                request.authority.host = humanitl_core::HostName::Dns(masked);
            }
        }
        self.send(WriterCmd::Event(Box::new(event)));
    }

    /// Zeichnet eine vollständig gepufferte Nachricht auf.
    ///
    /// Bodies bis `recorder.inline_max_bytes` stehen in der Datenbank, größere
    /// als Datei im Blob-Speicher. Ein Body über
    /// `limits.recorder_max_body_bytes` wird gekürzt gespeichert und in
    /// `messages.truncated` vermerkt; `messages.size` trägt weiterhin die
    /// volle Länge.
    ///
    /// Der zurückgegebene [`BodyRef`] trägt die Prüfsumme über die
    /// gespeicherten Bytes: nur so findet [`Recorder::read_body`] wieder, was
    /// wirklich abgelegt wurde.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Blob`], wenn der Body nicht in den Blob-Speicher
    /// geschrieben werden konnte.
    pub async fn store_message(
        &self,
        flow: FlowId,
        dir: Dir,
        headers: &HeaderMap,
        body: Bytes,
    ) -> Result<BodyRef, RecorderError> {
        let size = u64::try_from(body.len()).unwrap_or(u64::MAX);
        if !self.bodies.keeps_bodies() {
            return Ok(self.store_without_body(flow, dir, headers, size));
        }
        let cap = usize::try_from(self.settings.max_body_bytes).unwrap_or(usize::MAX);
        let truncated = body.len() > cap;
        let stored = if truncated { body.slice(..cap) } else { body };
        let sha256 = humanitl_core::http::sha256(&stored);

        let inline =
            u64::try_from(stored.len()).unwrap_or(u64::MAX) <= self.settings.inline_max_bytes;
        // Fällt `reservation` vorzeitig (Fehler, Abbruch des Aufrufers),
        // ist der Blob wieder frei; sonst reist sie mit der Nachricht zum
        // Schreib-Thread.
        let reservation = if inline {
            None
        } else {
            // Angemeldet, bevor die Datei entsteht oder als schon da gilt:
            // Sonst könnte ein Aufräumlauf sie zwischen `put` und der Zeile
            // entfernen, weil noch keine Zeile sie nennt (HUM-533). Frei wird
            // sie, wenn der Schreib-Thread die Zeile geschrieben hat.
            let held = self.blobs.reserve(&sha256);
            let blobs = Arc::clone(&self.blobs);
            let data = stored.clone();
            tokio::task::spawn_blocking(move || blobs.put(&sha256, &data))
                .await
                .map_err(|err| {
                    storage_failed(format!("the blob writer did not finish ({err})"))
                })??;
            Some(Arc::new(held))
        };

        let content_type = message::content_type_of(headers, &self.masks);
        self.send(WriterCmd::Message(Box::new(MessageWrite {
            flow,
            dir,
            headers_json: message::encode_headers(headers, &self.masks),
            content_type: content_type.clone(),
            content_encoding: message::content_encoding_of(headers, &self.masks),
            inline: if inline { Some(stored.clone()) } else { None },
            blob: if inline { None } else { Some(sha256) },
            reservation,
            size,
            truncated,
            status: None,
        })));

        Ok(BodyRef {
            sha256,
            size,
            inline: if inline { Some(stored) } else { None },
            content_type,
            truncated,
        })
    }

    /// Die Zeile einer Nachricht ohne Body (GitHub #281): Kopfzeilen,
    /// Inhaltstyp und volle Größe, `body_inline` und `blob_sha256` leer.
    ///
    /// Der zurückgegebene [`BodyRef`] trägt keinen Inhalt und als Prüfsumme
    /// nur Nullen, wie ihn [`Recorder::get_flow`] für diese Zeile liest.
    fn store_without_body(
        &self,
        flow: FlowId,
        dir: Dir,
        headers: &HeaderMap,
        size: u64,
    ) -> BodyRef {
        let content_type = message::content_type_of(headers, &self.masks);
        self.send(WriterCmd::Message(Box::new(MessageWrite {
            flow,
            dir,
            headers_json: message::encode_headers(headers, &self.masks),
            content_type: content_type.clone(),
            content_encoding: message::content_encoding_of(headers, &self.masks),
            inline: None,
            blob: None,
            reservation: None,
            size,
            truncated: false,
            status: None,
        })));
        BodyRef {
            sha256: NOT_RECORDED,
            size,
            inline: None,
            content_type,
            truncated: false,
        }
    }

    /// Beginnt den Mitschnitt einer streamenden Antwort.
    ///
    /// Der Aufrufer schiebt jedes Stück durch [`ResponseSink::chunk`] und
    /// schließt mit [`ResponseSink::finish`] oder, wenn der Client aufgab, mit
    /// [`ResponseSink::abort`].
    #[must_use]
    pub fn begin_response(&self, flow: FlowId, headers: &HeaderMap) -> ResponseSink {
        self.begin(flow, Dir::Response, headers)
    }

    /// Beginnt den Mitschnitt eines gestreamten Anfrage-Rumpfs (HUM-057).
    ///
    /// Eine Anfrage über `limits.hold_body_cap_bytes`, die eine Regel mit
    /// `stream: true` hinauslässt, wird nie gepuffert und kann deshalb nicht
    /// über [`Recorder::store_message`] gehen. Sie läuft durch denselben
    /// Mitschnitt wie eine Antwort, mit denselben Grenzen
    /// (`limits.recorder_max_body_bytes`, Temp-Datei ab
    /// `recorder.inline_max_bytes`) und denselben drei Enden; abgeschlossen
    /// wird sie mit [`ResponseSink::finish_request`].
    #[must_use]
    pub fn begin_request(&self, flow: FlowId, headers: &HeaderMap) -> ResponseSink {
        self.begin(flow, Dir::Request, headers)
    }

    /// Der gemeinsame Anfang beider Mitschnitte.
    fn begin(&self, flow: FlowId, dir: Dir, headers: &HeaderMap) -> ResponseSink {
        ResponseSink::new(
            flow,
            dir,
            Arc::clone(&self.writer),
            Arc::clone(&self.blobs),
            self.diagnostics.clone(),
            self.settings,
            headers,
            &self.masks,
        )
        .with_bodies(self.bodies)
    }

    /// Zeichnet einen Befund an einem Flow auf (HUM-256).
    ///
    /// Aufzurufen für jedes [`FlowEvent::Diagnostic`] mit Flusskennung, in
    /// der Reihenfolge, in der es veröffentlicht wird, und erst nachdem
    /// [`FlowEvent::Received`] durch [`Recorder::apply`] gegangen ist; beide
    /// Wege gehen durch denselben Kanal. Der Daemon tut das im Trichter der
    /// Halte-Warteschlange (`HoldQueue::publish`). Höchstens
    /// [`humanitl_core::MAX_FLOW_DIAGNOSTICS`] je Flow wie in der Registry;
    /// ein Befund zu einem Flow ohne Zeile fällt still weg.
    ///
    /// `why` geht durch dieselben Masken wie Kopfzeilen, Pfad und Host
    /// (HUM-140): Ein Befund nennt Host und Pfad der Anfrage, und ein
    /// Schlüssel darin stünde sonst im Klartext in `diagnostics`.
    ///
    /// Ein Vorschlag mit einer Regel
    /// ([`humanitl_core::FixAction::AddRule`]) wird mit
    /// `encode_rule` geschrieben, beim Daemon `humanitl_rules::serialize_rules`
    /// und damit in der Form von `rules.yaml`: Diese Crate kennt den
    /// Serialisierer nicht, und ein eigenes Format liefe von dem der Datei
    /// weg. Gelesen wird er mit [`DiagnosticRecord::fix`].
    pub fn store_diagnostic(
        &self,
        flow: FlowId,
        diagnostic: &Diagnostic,
        encode_rule: impl FnOnce(&Rule) -> String,
    ) {
        let why = self.masked_why(&diagnostic.why);
        let (fix_kind, fix_key, fix_value) = match diagnostic
            .fix
            .as_ref()
            .map(|fix| crate::types::fix_columns(fix, encode_rule))
        {
            Some((kind, key, value)) => (Some(kind), key, value),
            None => (None, None, None),
        };
        self.send(WriterCmd::Diagnostic(Box::new(DiagnosticWrite {
            flow,
            code: diagnostic.code.as_str(),
            severity: diagnostic.severity.as_str(),
            title: diagnostic.title.clone(),
            why,
            docs: diagnostic.docs.clone(),
            fix_kind,
            fix_key,
            fix_value,
        })));
    }

    /// Zeichnet die Funde eines Flows auf und schreibt ihre Anzahl fort.
    ///
    /// Ohne Bodies ([`Recorder::with_bodies`], GitHub #281) steht ein Fund im
    /// Body ohne `display_prefix`: Der Anfang des gefundenen Werts ist ein
    /// Stück des Bodys. `value_hash` bleibt. Er ist eine Einwegprüfsumme und
    /// kein Byte des Bodys, und er ist der Schlüssel, unter dem ein Mensch
    /// einen Wert in `findings.ignored_hashes` stummschaltet. Ein Fund in Kopfzeile oder Query behält auch seinen
    /// Anfang: Kopfzeilen und Pfad bleiben in jeder Aufzeichnung, maskiert.
    pub fn store_findings(&self, flow: FlowId, findings: &[Finding]) {
        let mut findings = findings.to_vec();
        if !self.bodies.keeps_bodies() {
            for finding in &mut findings {
                if finding.location == FindingLocation::Body {
                    finding.display_prefix.clear();
                }
            }
        }
        self.send(WriterCmd::Findings { flow, findings });
    }

    /// Trägt nach, woran ein Flow gescheitert ist (`flows.error`).
    ///
    /// Für den einen Fall, den kein [`FlowEvent`] trägt: Der Client in der
    /// Sandbox bricht den TLS-Handschlag zum Proxy ab, es gibt keine Anfrage
    /// und niemanden, der entschieden hätte, und die History soll den Versuch
    /// trotzdem zeigen (HUM-045). Der Weg nach draußen schreibt die Spalte
    /// dagegen von selbst aus [`FlowEvent::Failed`].
    ///
    /// `error` ist ein kurzer, fester Bezeichner in `snake_case`, kein Satz:
    /// `tls_handshake_failed`, `upstream_tls`, `upstream_dns`. Der Satz für den
    /// Menschen steht im [`Diagnostic`] am selben Flow. Ein schon gesetzter
    /// Grund bleibt stehen.
    ///
    /// Aufzurufen erst, nachdem [`FlowEvent::Received`] durch
    /// [`Recorder::apply`] gegangen ist: vorher gibt es die Zeile nicht, die
    /// hier fortgeschrieben wird. Beide Wege gehen durch denselben Kanal, also
    /// genügt die Reihenfolge der Aufrufe.
    pub fn set_flow_error(&self, flow: FlowId, error: &str) {
        self.send(WriterCmd::FlowError {
            flow,
            error: error.to_owned(),
        });
    }

    /// Vermerkt einen Flow als Anfrage an den Meta-Endpunkt und hält den
    /// Status fest, mit dem der Proxy selbst geantwortet hat (HUM-103).
    ///
    /// Für den Fall, den kein Ereignis trägt: Eine Anfrage an
    /// `humanitl.internal` geht nirgendwo hin, und über sie entscheidet
    /// niemand. Ihr Flow erreicht seinen Endzustand über
    /// `TransitionInput::Answer`, dessen Ereignis [`FlowEvent::Recorded`] ist
    /// und keinen Status trägt; `flows.decision` bleibt `NULL`, weil eine
    /// erfundene Entscheidung eine Behauptung über einen Menschen wäre, der
    /// nichts getan hat (`backlog/CONVENTIONS.md` 4.13).
    ///
    /// Aufzurufen erst, nachdem [`FlowEvent::Received`] durch
    /// [`Recorder::apply`] gegangen ist: vorher gibt es die Zeile nicht, die
    /// hier fortgeschrieben wird. Beide Wege gehen durch denselben Kanal, also
    /// genügt die Reihenfolge der Aufrufe.
    pub fn set_meta_answer(&self, flow: FlowId, status: u16) {
        self.send(WriterCmd::Meta { flow, status });
    }

    /// Trägt Apex und Katalog-Kennung eines Flows nach.
    ///
    /// Beides kennt der Recorder nicht selbst: die Public Suffix List und der
    /// Domain-Katalog liegen in `humanitl-catalog`, und diese Crate hängt nur
    /// von `humanitl-core` ab.
    pub fn set_domain(&self, flow: FlowId, apex: Option<String>, catalog_id: Option<String>) {
        self.send(WriterCmd::Domain {
            flow,
            apex,
            catalog_id,
        });
    }

    /// Hält eine Regel fest, wie sie zum Zeitpunkt der Entscheidung aussah.
    ///
    /// `rules.yaml` bleibt die Quelle der Wahrheit; der Schnappschuss sorgt
    /// dafür, dass die History eine gelöschte Regel noch anzeigen kann. Die
    /// Regel kommt als `YAML`, weil ihr Serialisierer in `humanitl-rules`
    /// wohnt und diese Crate ihn nicht kennen darf.
    pub fn snapshot_rule(&self, id: RuleId, yaml: &str) {
        self.send(WriterCmd::Rule {
            id: id.to_string(),
            yaml: yaml.to_owned(),
            at: millis(SystemTime::now()),
        });
    }

    /// Hält die Zusammenfassung eines Sandbox-Laufs fest (HUM-043).
    ///
    /// Die Zusammenfassung gehört zum Lauf, nicht zur Sitzung: Ein Daemon-
    /// Prozess hat genau eine [`SessionId`], startet darin aber beliebig viele
    /// Sandboxen. Der Schlüssel ist deshalb das Paar aus Sitzung und
    /// [`SandboxId`], und ein zweiter Aufruf mit derselben Kennung
    /// überschreibt die Zeile.
    ///
    /// `json` ist die serialisierte `humanitl_sandbox::summary::SessionSummary`.
    /// Diese Crate kennt den Typ nicht (`tools/deps-allow.toml` erlaubt ihr nur
    /// `humanitl-core`) und speichert deshalb den Text, so wie sie eine Regel
    /// als `YAML` speichert.
    pub fn store_session_summary(&self, session: SessionId, sandbox: SandboxId, json: &str) {
        self.send(WriterCmd::SessionSummary {
            session,
            sandbox,
            at: millis(SystemTime::now()),
            json: json.to_owned(),
        });
    }

    /// Liest die Zusammenfassung eines Sandbox-Laufs zurück.
    ///
    /// Der Lauf allein genügt als Schlüssel: Eine [`SandboxId`] ist eine
    /// `UUIDv7` und damit für sich eindeutig, und der Weg des Nutzers führt über
    /// sie (`humanitl sessions summary <id>`). Die Sitzung steht in der
    /// Antwort; sie wird für die Suche nicht gebraucht.
    ///
    /// `None`, wenn es zu diesem Lauf keine gibt.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Storage`] bei einem Fehler der Datenbank.
    pub async fn get_session_summary(
        &self,
        sandbox: SandboxId,
    ) -> Result<Option<SessionSummaryRow>, RecorderError> {
        let read = Arc::clone(&self.read);
        tokio::task::spawn_blocking(move || query::get_session_summary(&read, sandbox))
            .await
            .map_err(|err| {
                storage_failed(format!("the session summary lookup did not finish ({err})"))
            })?
    }

    /// Alle Zusammenfassungen einer Sitzung, die jüngste zuerst.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Storage`] bei einem Fehler der Datenbank.
    pub async fn list_session_summaries(
        &self,
        session: SessionId,
    ) -> Result<Vec<SessionSummaryRow>, RecorderError> {
        let read = Arc::clone(&self.read);
        tokio::task::spawn_blocking(move || query::list_session_summaries(&read, session))
            .await
            .map_err(|err| {
                storage_failed(format!("the session summary list did not finish ({err})"))
            })?
    }

    /// Vermerkt, dass es eine Regel nicht mehr gibt.
    pub fn forget_rule(&self, id: RuleId) {
        self.send(WriterCmd::RuleDeleted {
            id: id.to_string(),
            at: millis(SystemTime::now()),
        });
    }

    /// Beantwortet eine Anfrage an die Flow-Liste.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Filter`] mit `RECORDER_002` bei einem unlesbaren
    /// Filter, [`RecorderError::Storage`] bei einem Fehler der Datenbank.
    pub async fn list_flows(&self, query: &FlowQuery) -> Result<FlowPage, RecorderError> {
        let read = Arc::clone(&self.read);
        let query = query.clone();
        let now = millis(SystemTime::now());
        tokio::task::spawn_blocking(move || query::list_flows(&read, &query, now))
            .await
            .map_err(|err| storage_failed(format!("the flow list did not finish ({err})")))?
    }

    /// Liefert einen Flow mit Nachrichten und Funden.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Storage`] bei einem Fehler der Datenbank.
    pub async fn get_flow(&self, id: FlowId) -> Result<Option<FlowDetail>, RecorderError> {
        let read = Arc::clone(&self.read);
        tokio::task::spawn_blocking(move || query::get_flow(&read, id))
            .await
            .map_err(|err| storage_failed(format!("the flow lookup did not finish ({err})")))?
    }

    /// Liest einen Body.
    ///
    /// Steht er inline im Verweis, kommt er von dort; sonst aus dem
    /// Blob-Speicher.
    ///
    /// Ein Body, der nicht aufgezeichnet wurde ([`BodyRecording::Dropped`],
    /// GitHub #281), hat weder Inhalt noch Prüfsumme (nur Nullen) und liest
    /// sich als leer, ohne Fehler: Es gibt keine Datei, die fehlen könnte.
    /// `messages.size` nennt weiter die Länge, die über die Leitung ging.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Blob`], wenn die Datei fehlt oder nicht lesbar ist.
    pub async fn read_body(&self, body: &BodyRef) -> Result<Bytes, RecorderError> {
        if let Some(inline) = &body.inline {
            return Ok(inline.clone());
        }
        if body.size == 0 || body.sha256 == NOT_RECORDED {
            return Ok(Bytes::new());
        }
        let blobs = Arc::clone(&self.blobs);
        let sha256 = body.sha256;
        tokio::task::spawn_blocking(move || blobs.read(&sha256))
            .await
            .map_err(|err| storage_failed(format!("the blob read did not finish ({err})")))?
    }

    /// Löscht alles, was älter ist als die Aufbewahrungsfrist.
    ///
    /// Gelöscht wird genau das: Flows mit `ts` vor der Grenze samt ihren
    /// Nachrichten und Funden, beendete Sitzungen ohne Flows und
    /// Regel-Schnappschüsse, die vorher gelöscht wurden. Ein Blob fällt erst,
    /// wenn keine Zeile mehr auf ihn zeigt. Die Audit-Kette bleibt unberührt:
    /// weder `audit.jsonl` noch `audit_anchors` stehen in einer der
    /// Anweisungen des Laufs (HUM-051).
    ///
    /// `recorder.retention_days == 0` heißt **nie löschen**
    /// ([`Retention::Forever`]); dann tut dieser Aufruf nichts und meldet
    /// einen leeren Bericht. Die Frist als Grenze zu lesen, ohne diesen Fall
    /// zu kennen, ergäbe `jetzt − 0 Tage` und löschte die ganze Aufzeichnung.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Storage`] bei einem Fehler der Datenbank.
    pub async fn purge_expired(&self, now: SystemTime) -> Result<PurgeReport, RecorderError> {
        let Some(horizon) = Retention::from_days(self.settings.retention_days).horizon(now) else {
            return Ok(PurgeReport::default());
        };
        self.purge_before(horizon).await
    }

    /// Löscht alles, was vor diesem Zeitpunkt liegt.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Storage`] bei einem Fehler der Datenbank.
    pub async fn purge_before(&self, horizon: SystemTime) -> Result<PurgeReport, RecorderError> {
        let (reply, answer) = oneshot::channel();
        self.send(WriterCmd::Purge {
            before: millis(horizon),
            reply,
        });
        answer
            .await
            .map_err(|_closed| storage_failed("the recorder thread ended before it could purge"))?
    }

    /// Der Journal-Modus der Datenbank, für den Selbsttest beim Start.
    ///
    /// Muss `wal` sein: ohne WAL blockiert jeder Schreibvorgang die Leser
    /// (`https://www.sqlite.org/wal.html`).
    ///
    /// # Errors
    ///
    /// [`RecorderError::Storage`], wenn sich das `PRAGMA` nicht lesen lässt.
    pub async fn journal_mode(&self) -> Result<String, RecorderError> {
        let read = Arc::clone(&self.read);
        tokio::task::spawn_blocking(move || read.with(schema::journal_mode))
            .await
            .map_err(|err| {
                storage_failed(format!("the journal mode read did not finish ({err})"))
            })?
    }

    /// Erhebt die Statistiken des Abfrageplaners neu (`ANALYZE`).
    ///
    /// Der Daemon braucht das nicht selbst aufzurufen: [`Recorder::purge_expired`]
    /// tut es am Ende jedes Aufräumlaufs. Die Methode steht für den ersten Start
    /// nach einer Migration und für Tests, die sofort messen wollen.
    ///
    /// # Errors
    ///
    /// [`RecorderError::Storage`], wenn `ANALYZE` scheitert.
    pub async fn analyze(&self) -> Result<(), RecorderError> {
        let (reply, answer) = oneshot::channel();
        self.send(WriterCmd::Analyze(reply));
        answer.await.map_err(|_closed| {
            storage_failed("the recorder thread ended before it could analyze")
        })?
    }

    /// Wartet, bis alles Geschickte in der Datenbank steht.
    ///
    /// Für den geordneten Abschied des Daemons und für Tests, die danach lesen.
    pub async fn flush(&self) {
        let (reply, answer) = oneshot::channel();
        self.send(WriterCmd::Flush(reply));
        let _ignored = answer.await;
    }

    /// Schickt ein Kommando; ein toter Schreiber ist ein Befund, kein Panic.
    fn send(&self, cmd: WriterCmd) {
        if let Err(err) = self.writer.send(cmd) {
            let diagnostic = err.into_diagnostic();
            tracing::error!(code = diagnostic.code.as_str(), why = %diagnostic.why, "recorder");
            // Ein toter Thread scheitert bei jedem Kommando; der Befund geht
            // einmal hinaus, nicht einmal je Anfrage (HUM-250).
            let _sent = self.diagnostics.report(diagnostic);
        }
    }
}

/// `RECORDER_006`: Die Zugangsdaten einer früheren Fassung ließen sich nicht
/// ganz aus der Datei `db` entfernen.
fn old_credentials_stay(db: &Path, err: RecorderError) -> Diagnostic {
    Diagnostic::builder(codes::RECORDER_006, Severity::Warning)
        .why(format!(
            "sign-in data that an earlier version recorded in clear text may still be in {}: {}; \
             Humanitl shows it nowhere and tries again at the next start of the background service",
            db.display(),
            err.into_diagnostic().why,
        ))
        .fix(FixAction::CopyCommand(
            humanitl_core::diagnostics::RESTART_DAEMON_COMMAND.to_owned(),
        ))
        .build()
}

impl core::str::FromStr for FlowQuery {
    type Err = core::convert::Infallible;

    /// Eine Anfrage aus einem Filterausdruck, sonst Vorgaben.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::new(s))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::Recorder;

    const fn assert_send_sync<T: Send + Sync + Clone>() {}

    #[test]
    fn the_handle_is_clone_send_and_sync() {
        assert_send_sync::<Recorder>();
    }
}
