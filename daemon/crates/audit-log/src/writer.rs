//! Der Schreiber des Audit-Logs (HUM-050, aus `humanitl-audit` hierher
//! gezogen mit HUM-155).
//!
//! Genau ein Thread schreibt, und alle anderen schicken ihm Records über einen
//! Kanal: Es gibt keinen parallelen Zugriff auf die Datei, und `seq` und der
//! Hash des Endes leben nur dort. Die Spezifikation nennt dafür einen
//! `tokio::sync::mpsc`-Consumer; hier ist es ein `std::sync::mpsc`-Kanal vor
//! einem eigenen Thread, genau wie beim Schreiber der Aufzeichnung. Der Grund
//! ist die fsync-Politik: Sie braucht ein Warten mit Frist
//! (`recv_timeout`), und das Schreiben selbst blockiert ohnehin.
//!
//! **Beim Öffnen**, in dieser Reihenfolge:
//!
//! 1. Verzeichnis `0700`, Datei `0600`, `O_APPEND`, kein Symlink.
//! 2. Eine exklusive Sperre (`flock`) auf die Datei, ohne zu warten. Hält sie
//!    ein anderer Daemon, endet der Start mit [`AUDIT_004`].
//! 3. Endet die Datei nicht mit `\n`, ist der Rest hinter dem letzten
//!    Zeilenumbruch eine abgerissene Zeile: Er wird nach
//!    `audit.jsonl.corrupt-<ts>` verschoben, die Datei gekürzt, und
//!    [`AUDIT_002`] meldet es. Die Kette läuft am letzten vollständigen Record
//!    weiter, ohne Lücke.
//! 4. Der letzte vollständige Record muss kanonisch sein und zu Hash und
//!    Schlüssel passen, und ein Anker unter seiner Nummer muss seinen Hash
//!    nennen. Sonst [`AUDIT_001`], und der Daemon startet nicht: Eine Kette auf
//!    einem gebrochenen Ende fortzusetzen hieße, jeden neuen Record auf etwas
//!    zu bauen, das die Prüfung ohnehin verwirft. Der `fix` legt die Datei
//!    beiseite, und der nächste Start ist Schritt 5.
//! 5. Liegt ein Anker hinter dem Ende, wurde das Log gekürzt, ersetzt oder
//!    beiseitegelegt. Der Daemon startet trotzdem, mit [`AUDIT_007`]: Die
//!    Kette läuft hinter dem letzten Anker weiter, und ihr erster Record ist
//!    ein `audit.resumed`, dessen Nummer auf den Anker folgt und dessen `prev`
//!    der Hash des Ankers ist. So bekommt kein neuer Record die Nummer eines
//!    alten Ankers, die Anker bleiben als Beleg in `audit_anchors`, und
//!    `verify` meldet die Lücke weiter als Bruch. Ein Startverbot schützte hier
//!    keinen Beleg, der nicht schon gesichert ist, und sperrte den Nutzer aus
//!    der Sandbox aus, bis jemand die Tabelle von Hand leert.
//!
//! **Anker.** Ist die nächste Nummer ein Vielfaches von `anchor_every`, folgt
//! dem gerade geschriebenen Record sofort ein `audit.anchor` unter dieser
//! Nummer. Er nennt in `data` seinen Vorgänger, und seine eigene Nummer samt
//! Hash geht als [`Anchor`] in die zweite Ablage (`audit_anchors` in `SQLite`);
//! über `prev` deckt sein Hash die ganze Kette davor. Beim Beenden folgt
//! derselbe Anker hinter `daemon.stopped`, sofern nicht gerade einer
//! geschrieben wurde. So endet ein geordnet beendetes Log immer auf einem
//! verankerten Record, und bei `anchor_every = 3` stehen nach sieben Records
//! die Anker bei 3 und 6. Bevor ein Anker in die Datenbank geht, ist die Datei
//! auf der Platte: Ein Anker auf eine Zeile, die ein Absturz noch verlieren
//! kann, wäre ein falscher Befund „gekürzt".
//!
//! **fsync.** Nach `fsync_every` Records oder spätestens nach
//! `fsync_interval`, außerdem vor jedem Anker und beim Beenden.
//!
//! **Gegendruck (HUM-556).** Der Kanal fasst höchstens
//! [`WriterOptions::queue_capacity`] Aufträge. Ist er voll, wartet
//! [`AuditHandle::record`], bis der Schreiber Platz gemacht hat, statt den
//! Record fallen zu lassen oder den Kanal wachsen zu lassen: Ein Schwall von
//! Records bei langsamer Platte bindet so höchstens diese Zahl im Speicher,
//! und kein Record geht hier verloren, auch keine Meldung der Sandbox
//! (HUM-477). Wer wartet, ist der Absender; auf einem Arbeitsfaden der
//! mehrfädigen `tokio`-Laufzeit gibt er den Faden vorher frei
//! (`block_in_place`); ein Aufrufer darf deshalb nicht in einem
//! `tokio::task::LocalSet` laufen, dort bricht `block_in_place` ab (der Daemon
//! hat keines). Der Sink des Ereignisstroms bleibt dabei hinter dem
//! Rundfunk zurück und verliert Flow-Ereignisse mit `Lagged`, wie zuvor bei
//! einem Schwall von Flows (`docs/SECURITY.md`, Abschnitt 8); die Meldungen
//! der Sandbox kommen nicht über den Strom und sind davon nicht betroffen.
//!
//! **Beim Beenden geht nichts verloren, was angenommen wurde.** Ein Absender
//! legt seinen Auftrag nur unter einer Sperre in den Kanal, die auch sagt, ob
//! der Schreiber schließt. Bei `Stop` oder beim Schließen setzt der Schreiber
//! unter dieser Sperre das Zeichen und arbeitet danach alles ab, was schon im
//! Kanal liegt, bevor `daemon.stopped` folgt. Wer später kommt, bekommt keinen
//! Platz mehr, und `tracing` sagt, dass sein Record fehlt; still verworfen
//! wird keiner.
//!
//! **Aufbewahrung.** [`AuditHandle::prune`] löscht den Anfang der Kette im
//! selben Thread, der anhängt (HUM-157); wie und mit welchem Beleg, beschreibt
//! `humanitl_audit::retention`, die Schritte auf der Datei stehen in
//! [`crate::retention`].

use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{
    DirBuilderExt as _, FileExt as _, OpenOptionsExt as _, PermissionsExt as _,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use humanitl_core::diagnostics::codes::{
    AUDIT_001, AUDIT_002, AUDIT_003, AUDIT_004, AUDIT_006, AUDIT_007,
};
use humanitl_core::shell::shell_path;
use humanitl_core::{Diagnostic, FixAction, SessionId, Severity};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use zeroize::Zeroizing;

use humanitl_audit::Anchor;
use humanitl_audit::canonical::canonical_json;
use humanitl_audit::key::{AuditKey, KEY_LEN};
use humanitl_audit::kinds::{AnchorData, AuditResumed, DaemonStopped, RecordKind};
use humanitl_audit::record::{
    AuditRecord, GENESIS_PREV, NO_SESSION, RecordBody, format_ts, mac_matches,
};
use humanitl_audit::retention::{AuditPruned, PRUNED_KIND, PruneLimits, PruneOutcome, PruneReport};
use humanitl_audit::verify::{AuditVerifier, set_aside_fix};

use crate::retention::{self, Cut};
use crate::verify::VerifyFile as _;

/// Vorgabe für `audit.anchor_every`.
pub const DEFAULT_ANCHOR_EVERY: u32 = 100;
/// Vorgabe für `audit.fsync_every`.
pub const DEFAULT_FSYNC_EVERY: u32 = 50;
/// Spätestens nach dieser Zeit ist ein geschriebener Record auf der Platte.
pub const FSYNC_INTERVAL: Duration = Duration::from_secs(1);
/// Rechte von `audit.jsonl`.
pub const LOG_MODE: u32 = 0o600;
/// Rechte des Audit-Verzeichnisses.
pub const LOG_DIR_MODE: u32 = 0o700;
/// Vorgabe für [`WriterOptions::queue_capacity`].
///
/// Gemessen mit `tests/writer.rs`
/// (`a_burst_against_a_stalled_writer_is_bounded_and_loses_no_sandbox_record`):
/// Eine Art (`RecordKind`) belegt im Kanal 176 Bytes, dazu kommen ihre
/// Zeichenketten auf dem Heap. 4096 wartende Aufträge sind damit knapp 1 MiB
/// im Kanal selbst; vorher wuchs die Warteschlange ohne Grenze.
pub const DEFAULT_QUEUE_CAPACITY: usize = 4096;
pub use humanitl_audit::record::MAX_LINE_BYTES;

/// So viele Befunde warten höchstens im Strom.
const DIAGNOSTIC_BUFFER: usize = 64;
/// In diesen Stücken wird die Datei von hinten gelesen.
const TAIL_CHUNK: u64 = 64 * 1024;

/// Wann geankert und synchronisiert wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriterOptions {
    /// Jeder Record, dessen Nummer ein Vielfaches davon ist, ist ein Anker.
    /// `0` heißt: nur beim Beenden.
    pub anchor_every: u32,
    /// Nach so vielen Records wird synchronisiert; `0` gilt als `1`.
    pub fsync_every: u32,
    /// Spätestens nach dieser Zeit wird synchronisiert.
    pub fsync_interval: Duration,
    /// So viele Aufträge fasst der Kanal zum Schreiber höchstens; `0` gilt
    /// als `1`. Ist er voll, wartet der Absender (siehe Modulkommentar).
    pub queue_capacity: usize,
}

impl Default for WriterOptions {
    fn default() -> Self {
        Self {
            anchor_every: DEFAULT_ANCHOR_EVERY,
            fsync_every: DEFAULT_FSYNC_EVERY,
            fsync_interval: FSYNC_INTERVAL,
            queue_capacity: DEFAULT_QUEUE_CAPACITY,
        }
    }
}

/// Die zweite Ablage der Anker: im Daemon die Tabelle `audit_anchors`.
///
/// Ein Rückruf und kein Port: Diese Crate darf die Aufzeichnung nicht kennen
/// (`backlog/CONVENTIONS.md` 3.1), und der Daemon verdrahtet beide.
pub type AnchorMirror = Box<dyn FnMut(&Anchor) -> Result<(), Diagnostic> + Send>;

/// Das Ende der Kette: letzte Nummer und ihr Hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    /// Die letzte Nummer; `0` für eine leere Kette.
    pub seq: u64,
    /// Ihr Hash; für eine leere Kette [`GENESIS_PREV`].
    pub hash: String,
}

enum Command {
    Record {
        session: Option<SessionId>,
        kind: RecordKind,
    },
    Sync(mpsc::Sender<Head>),
    Stop {
        reason: String,
        reply: mpsc::Sender<Head>,
    },
    Prune {
        cutoff: Option<Timestamp>,
        max_bytes: u64,
        anchors: Vec<Anchor>,
        reply: mpsc::Sender<Result<PruneOutcome, Diagnostic>>,
    },
    Close,
}

/// Das Handle, über das jeder Teil des Daemons Records schickt.
///
/// Billig zu klonen. `record` wartet nur, solange der Kanal voll ist; ist der
/// Schreiber schon beendet, geht der Record verloren, und `tracing` sagt es.
#[derive(Clone)]
pub struct AuditHandle {
    tx: SyncSender<Command>,
    /// Wahr, sobald der Schreiber schließt; nur unter dieser Sperre kommt ein
    /// Auftrag in den Kanal (siehe Modulkommentar).
    closing: Arc<Mutex<bool>>,
    /// Wie viele Records verloren gingen, weil der Schreiber schon beendet
    /// war (GitHub #144); der Status des Hintergrunddiensts nennt es.
    dropped: Arc<std::sync::atomic::AtomicU64>,
    /// Wie viele Flow-Ereignisse der Sink des Ereignisstroms verlor und mit
    /// `audit.events_dropped` meldete (HUM-564, GitHub #144); der Status des
    /// Hintergrunddiensts nennt es.
    events_dropped: Arc<std::sync::atomic::AtomicU64>,
}

impl fmt::Debug for AuditHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuditHandle").finish_non_exhaustive()
    }
}

impl AuditHandle {
    /// Schickt einen Record. `None` als Sitzung steht im Log als `-`.
    ///
    /// Einen `audit.anchor` nimmt das Handle nicht an: Anker schreibt nur der
    /// Schreiber, weil nur er ihn auch in die zweite Ablage legt. Ebenso
    /// `audit.pruned`: Er gilt der Prüfung als Beleg eines Schnitts, und den
    /// schreibt nur der Lauf, der wirklich schneidet ([`AuditHandle::prune`]).
    pub fn record(&self, session: Option<SessionId>, kind: RecordKind) {
        if matches!(
            kind,
            RecordKind::AuditAnchor(_) | RecordKind::AuditPruned(_)
        ) {
            tracing::warn!(
                kind = kind.name(),
                "a record only the writer writes was refused from outside it"
            );
            return;
        }
        if let RecordKind::AuditEventsDropped(gap) = &kind {
            self.events_dropped
                .fetch_add(gap.dropped, std::sync::atomic::Ordering::Relaxed);
        }
        if !self.send(Command::Record { session, kind }) {
            self.dropped
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tracing::warn!("the audit writer has ended; a record was dropped");
        }
    }

    /// Wie viele Records über dieses Handle und seine Klone verloren gingen,
    /// weil der Schreiber schon beendet war; nie geschrieben, nie in der
    /// Kette.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Wie viele Flow-Ereignisse über dieses Handle und seine Klone als
    /// verloren gemeldet wurden (`audit.events_dropped`): Sie stehen nicht
    /// im Log, nur die Lücke.
    #[must_use]
    pub fn events_dropped(&self) -> u64 {
        self.events_dropped
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Legt `command` in den Kanal, solange der Schreiber nicht schließt.
    fn try_offer(&self, command: Command) -> Result<(), TrySendError<Command>> {
        let closing = self.closing.lock().unwrap_or_else(PoisonError::into_inner);
        if *closing {
            return Err(TrySendError::Disconnected(command));
        }
        self.tx.try_send(command)
    }

    /// Schickt `command` und wartet, solange der Kanal voll ist. Falsch, wenn
    /// der Schreiber schließt oder schon beendet ist; dann ist der Auftrag
    /// nicht angenommen.
    fn send(&self, command: Command) -> bool {
        match self.try_offer(command) {
            Ok(()) => true,
            Err(TrySendError::Disconnected(_)) => false,
            Err(TrySendError::Full(command)) => {
                tracing::debug!("the audit queue is full; the sender waits for the writer");
                self.wait_for_room(command)
            }
        }
    }

    /// Versucht es wieder, bis Platz ist oder der Schreiber schließt.
    ///
    /// Gewartet wird außerhalb der Sperre, in Pausen von 1 bis 20 ms, damit
    /// der Schreiber sie zum Schließen bekommt. Auf einem Arbeitsfaden der
    /// mehrfädigen `tokio`-Laufzeit über `block_in_place`, damit die anderen
    /// Aufgaben dieses Fadens weiterlaufen; sonst (eigener Faden, einfädige
    /// Laufzeit) wartet der Faden selbst. Der Schreiber braucht die Laufzeit
    /// nicht, also kommt er in beiden Fällen voran, und das Warten endet.
    fn wait_for_room(&self, command: Command) -> bool {
        let wait = move || {
            let mut command = command;
            let mut pause = Duration::from_millis(1);
            loop {
                std::thread::sleep(pause);
                match self.try_offer(command) {
                    Ok(()) => return true,
                    Err(TrySendError::Disconnected(_)) => return false,
                    Err(TrySendError::Full(again)) => command = again,
                }
                pause = (pause * 2).min(Duration::from_millis(20));
            }
        };
        let multi_thread = tokio::runtime::Handle::try_current().is_ok_and(|runtime| {
            runtime.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread
        });
        if multi_thread {
            tokio::task::block_in_place(wait)
        } else {
            wait()
        }
    }

    /// Wartet, bis alles bisher Geschickte auf der Platte ist, und nennt das
    /// Ende der Kette. Blockiert; `None`, wenn der Schreiber schon beendet ist.
    #[must_use]
    pub fn sync(&self) -> Option<Head> {
        let (reply, answer) = mpsc::channel();
        if !self.send(Command::Sync(reply)) {
            return None;
        }
        answer.recv().ok()
    }

    /// Löscht den Anfang der Kette: jeden Record, der vor `before`
    /// geschrieben wurde, und dokumentiert den Schnitt mit `audit.pruned`
    /// (HUM-157, `humanitl_audit::retention`). Blockiert, bis der Lauf durch ist.
    ///
    /// `anchors` sind die Anker aus `audit_anchors`; gegen sie und den
    /// Schlüssel wird die Kette vor dem Löschen geprüft. `None`, wenn kein
    /// Record alt genug war; dann steht auch kein Record im Log.
    ///
    /// # Errors
    ///
    /// [`AUDIT_001`], wenn die Kette nicht hält; dann wird nichts gelöscht.
    /// [`AUDIT_006`], wenn Lesen, Schreiben oder Umbenennen scheitert oder der
    /// Schreiber schon beendet ist.
    pub fn prune(
        &self,
        before: SystemTime,
        anchors: Vec<Anchor>,
    ) -> Result<Option<PruneReport>, Diagnostic> {
        self.prune_to(
            PruneLimits {
                before: Some(before),
                max_bytes: 0,
            },
            anchors,
        )
        .map(|outcome| outcome.cut)
    }

    /// Löscht den Anfang der Kette nach beiden Grenzen eines Laufs: was vor
    /// `limits.before` geschrieben wurde und so viel von vorn, dass die Datei
    /// danach höchstens `limits.max_bytes` groß ist (HUM-194). Es gilt der
    /// weitere der beiden Schnitte; dokumentiert wird er mit einem einzigen
    /// `audit.pruned`. Blockiert, bis der Lauf durch ist.
    ///
    /// [`PruneOutcome::cut`] ist `None`, wenn keine Grenze gesetzt ist oder
    /// keine etwas zu löschen fand; dann steht auch kein Record im Log.
    /// [`PruneOutcome::size`] nennt die Größe der Datei in beiden Fällen.
    /// Geprüft wird die Kette auch
    /// ohne Grenze; wer gar nicht prüfen will, ruft ohne Grenze nicht auf
    /// ([`PruneLimits::is_bounded`]).
    ///
    /// # Errors
    ///
    /// Wie [`AuditHandle::prune`]: [`AUDIT_001`], wenn die Kette nicht hält,
    /// auch wenn nur die Grenze in Bytes gesetzt ist; dann wird nichts
    /// gelöscht. [`AUDIT_006`] für Lesen, Schreiben und Umbenennen.
    pub fn prune_to(
        &self,
        limits: PruneLimits,
        anchors: Vec<Anchor>,
    ) -> Result<PruneOutcome, Diagnostic> {
        let (reply, answer) = mpsc::channel();
        let ended = || {
            Diagnostic::builder(AUDIT_006, Severity::Error)
                .why(
                    "the audit writer has ended, so the retention run could not reach the log; \
                     nothing was deleted"
                        .to_owned(),
                )
                .fix(FixAction::CopyCommand("humanitl daemon logs".to_owned()))
                .build()
        };
        if !self.send(Command::Prune {
            cutoff: limits.before.map(humanitl_core::time::from_system_time),
            max_bytes: limits.max_bytes,
            anchors,
            reply,
        }) {
            return Err(ended());
        }
        answer.recv().map_err(|_| ended())?
    }
}

/// Der Schreiber: öffnet die Datei, hält den Thread und beendet ihn.
pub struct AuditWriter {
    handle: AuditHandle,
    join: Option<JoinHandle<()>>,
    diagnostics: broadcast::Sender<Diagnostic>,
    path: PathBuf,
    resumed: Head,
}

impl fmt::Debug for AuditWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuditWriter")
            .field("path", &self.path)
            .field("resumed", &self.resumed)
            .finish_non_exhaustive()
    }
}

impl AuditWriter {
    /// Öffnet `path` und startet den Schreib-Thread.
    ///
    /// `anchors` sind die Anker aus der zweiten Ablage, gegen die das Ende der
    /// Datei geprüft wird; `mirror` bekommt jeden neuen Anker. Zurück kommen
    /// der Schreiber und die Befunde des Öffnens, die den Start nicht
    /// aufhalten ([`AUDIT_002`], [`AUDIT_007`]).
    ///
    /// # Errors
    ///
    /// [`AUDIT_006`], wenn Verzeichnis oder Datei nicht benutzbar sind,
    /// [`AUDIT_004`], wenn ein anderer Prozess die Sperre hält, [`AUDIT_001`],
    /// wenn der letzte Record nicht besteht oder ein Anker unter seiner Nummer
    /// einen anderen Hash nennt.
    pub fn open(
        path: &Path,
        key: &AuditKey,
        options: WriterOptions,
        anchors: &[Anchor],
        mirror: Option<AnchorMirror>,
    ) -> Result<(Self, Vec<Diagnostic>), Diagnostic> {
        let mut notes = Vec::new();
        ensure_log_dir(path)?;
        let file = open_log(path)?;
        lock(&file, path)?;
        let mut len = file
            .metadata()
            .map_err(|err| not_writable(path, &format!("cannot read its size: {err}")))?
            .len();
        if len > 0 && byte_at(&file, len - 1).map_err(|err| unreadable(path, &err))? != b'\n' {
            let (complete, note) = set_aside_torn_tail(&file, path, len)?;
            len = complete;
            notes.push(note);
        }
        let head = if len == 0 {
            Head {
                seq: 0,
                hash: GENESIS_PREV.to_owned(),
            }
        } else {
            last_record(&file, path, len, key.bytes())?
        };
        let gap = check_anchors(path, &head, anchors)?;
        let start = gap.as_ref().map_or_else(
            || head.clone(),
            |gap| Head {
                seq: gap.anchor_seq,
                hash: gap.anchor_hash.clone(),
            },
        );

        let (diagnostics, _idle) = broadcast::channel(DIAGNOSTIC_BUFFER);
        let (tx, rx) = mpsc::sync_channel(options.queue_capacity.max(1));
        let closing = Arc::new(Mutex::new(false));
        let mut chain = Chain {
            closing: Arc::clone(&closing),
            file,
            len,
            key: Zeroizing::new(*key.bytes()),
            last_seq: start.seq,
            last_hash: start.hash.clone(),
            options,
            mirror,
            unsynced: 0,
            last_sync: Instant::now(),
            diagnostics: diagnostics.clone(),
            path: path.to_owned(),
            broken: false,
            last_was_anchor: false,
            dir_unsynced: false,
        };
        if let Some(gap) = gap {
            // Der erste Record hinter der Lücke sagt, dass sie da ist, noch
            // bevor irgendein anderer Teil des Daemons schreibt.
            notes.push(resumed_note(path, &gap));
            chain.record(
                None,
                &RecordKind::AuditResumed(AuditResumed {
                    log_seq: gap.log_seq,
                    anchor_seq: gap.anchor_seq,
                }),
            );
        }
        let join = std::thread::Builder::new()
            .name("humanitl-audit".to_owned())
            .spawn(move || chain.run(&rx))
            .map_err(|err| not_writable(path, &format!("cannot start the writer thread: {err}")))?;
        Ok((
            Self {
                handle: AuditHandle {
                    tx,
                    closing,
                    dropped: Arc::default(),
                    events_dropped: Arc::default(),
                },
                join: Some(join),
                diagnostics,
                path: path.to_owned(),
                resumed: start,
            },
            notes,
        ))
    }

    /// Ein Handle zum Schicken.
    #[must_use]
    pub fn handle(&self) -> AuditHandle {
        self.handle.clone()
    }

    /// Der Strom der Befunde des Schreib-Threads.
    #[must_use]
    pub fn diagnostics(&self) -> broadcast::Receiver<Diagnostic> {
        self.diagnostics.subscribe()
    }

    /// Die Datei.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Das Ende der Kette, an das dieser Schreiber beim Öffnen anhängte.
    #[must_use]
    pub const fn resumed(&self) -> &Head {
        &self.resumed
    }

    /// Schreibt `daemon.stopped` mit `reason`, danach einen Anker, bringt alles
    /// auf die Platte und beendet den Thread. Blockiert.
    ///
    /// Zurück kommt das Ende der Kette; `None`, wenn der Thread schon vorher
    /// endete.
    #[must_use]
    pub fn stop(mut self, reason: &str) -> Option<Head> {
        let (reply, answer) = mpsc::channel();
        let sent = self.handle.send(Command::Stop {
            reason: reason.to_owned(),
            reply,
        });
        let head = if sent { answer.recv().ok() } else { None };
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        head
    }
}

impl Drop for AuditWriter {
    /// Ohne [`AuditWriter::stop`]: alles auf die Platte, kein `daemon.stopped`,
    /// kein Anker. Das ist der Weg eines Abbruchs, nicht der eines Endes.
    fn drop(&mut self) {
        if let Some(join) = self.join.take() {
            let _ = self.handle.send(Command::Close);
            let _ = join.join();
        }
    }
}

/// Die Daten einer Art, oder ein Platzhalter samt Befund, wenn sie sich nicht
/// kanonisch schreiben lassen.
///
/// Der Platzhalter hält die Kette lückenlos: Ein Record, der fehlt, wäre die
/// schlechtere Wahl als einer, der sagt, dass er kaputt ist.
#[must_use]
pub fn checked_data(kind: &str, data: Value) -> (Value, Option<Diagnostic>) {
    if canonical_json(&data).is_ok() {
        return (data, None);
    }
    let diagnostic = Diagnostic::builder(AUDIT_003, Severity::Error)
        .why(format!(
            "the data of a {kind} record holds a number that is not an integer; the record was \
             written with a placeholder instead"
        ))
        .build();
    (json!({ "error": "non_canonical" }), Some(diagnostic))
}

/// Der Zustand des Schreib-Threads.
struct Chain {
    /// Geteilt mit jedem [`AuditHandle`]; siehe Modulkommentar.
    closing: Arc<Mutex<bool>>,
    file: File,
    len: u64,
    key: Zeroizing<[u8; KEY_LEN]>,
    last_seq: u64,
    last_hash: String,
    options: WriterOptions,
    mirror: Option<AnchorMirror>,
    unsynced: u32,
    last_sync: Instant,
    diagnostics: broadcast::Sender<Diagnostic>,
    path: PathBuf,
    /// Eine Zeile ließ sich weder schreiben noch zurücknehmen. Danach wird
    /// nichts mehr angehängt: Jede weitere Zeile hinge hinter einem Rest.
    broken: bool,
    /// Nach einem Lauf der Aufbewahrung ließ sich das Verzeichnis nicht
    /// synchronisieren: Nach einem Absturz könnte das alte, längere Log
    /// zurückkommen, ohne die Records seitdem. Solange das gilt, geht kein
    /// Anker in die zweite Ablage; er wäre dann ein falscher Befund „gekürzt".
    dir_unsynced: bool,
    /// Der letzte Record ist ein Anker; beim Beenden braucht es keinen zweiten.
    last_was_anchor: bool,
}

impl Chain {
    fn run(mut self, rx: &mpsc::Receiver<Command>) {
        loop {
            let command = if self.unsynced == 0 {
                match rx.recv() {
                    Ok(command) => command,
                    Err(_) => break,
                }
            } else {
                let wait = self
                    .options
                    .fsync_interval
                    .saturating_sub(self.last_sync.elapsed());
                match rx.recv_timeout(wait) {
                    Ok(command) => command,
                    Err(RecvTimeoutError::Timeout) => {
                        self.sync();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            };
            match command {
                Command::Record { session, kind } => self.record(session, &kind),
                Command::Sync(reply) => {
                    self.sync();
                    let _ = reply.send(self.head());
                }
                Command::Stop { reason, reply } => {
                    // Erst was schon angenommen ist, dann das Ende.
                    let more = self.close(rx);
                    self.record(None, &RecordKind::DaemonStopped(DaemonStopped { reason }));
                    if !self.last_was_anchor {
                        self.anchor_or_report();
                    }
                    self.sync();
                    let _ = reply.send(self.head());
                    for reply in more {
                        let _ = reply.send(self.head());
                    }
                    return;
                }
                Command::Prune {
                    cutoff,
                    max_bytes,
                    anchors,
                    reply,
                } => self.prune_and_answer(cutoff, max_bytes, &anchors, &reply),
                Command::Close => {
                    for reply in self.close(rx) {
                        let _ = reply.send(self.head());
                    }
                    break;
                }
            }
        }
        self.sync();
    }

    /// Ein Lauf der Aufbewahrung samt Antwort an den, der ihn bestellt hat.
    fn prune_and_answer(
        &mut self,
        cutoff: Option<Timestamp>,
        max_bytes: u64,
        anchors: &[Anchor],
        reply: &mpsc::Sender<Result<PruneOutcome, Diagnostic>>,
    ) {
        let outcome = self.prune(cutoff, max_bytes, anchors);
        if let Err(diagnostic) = &outcome {
            self.report(diagnostic.clone());
        }
        let _ = reply.send(outcome);
    }

    /// Nimmt keine Aufträge mehr an und arbeitet ab, was schon im Kanal liegt.
    ///
    /// Unter der Sperre, unter der jeder Absender anbietet, steht danach
    /// fest, dass nichts mehr dazukommt; was bis dahin angenommen wurde, liegt
    /// im Kanal und wird hier geschrieben. Zurück kommen die Antworten weiterer
    /// `Stop`, die erst das Ende der Kette bekommen.
    fn close(&mut self, rx: &mpsc::Receiver<Command>) -> Vec<mpsc::Sender<Head>> {
        *self.closing.lock().unwrap_or_else(PoisonError::into_inner) = true;
        let mut stops = Vec::new();
        loop {
            match rx.try_recv() {
                Ok(Command::Record { session, kind }) => self.record(session, &kind),
                Ok(Command::Sync(reply)) => {
                    self.sync();
                    let _ = reply.send(self.head());
                }
                Ok(Command::Prune {
                    cutoff,
                    max_bytes,
                    anchors,
                    reply,
                }) => self.prune_and_answer(cutoff, max_bytes, &anchors, &reply),
                Ok(Command::Stop { reply, .. }) => stops.push(reply),
                Ok(Command::Close) => {}
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return stops,
            }
        }
    }

    fn head(&self) -> Head {
        Head {
            seq: self.last_seq,
            hash: self.last_hash.clone(),
        }
    }

    fn anchor_due(&self) -> bool {
        let every = u64::from(self.options.anchor_every);
        every > 0 && (self.last_seq + 1).is_multiple_of(every)
    }

    fn record(&mut self, session: Option<SessionId>, kind: &RecordKind) {
        let session = session.map_or_else(|| NO_SESSION.to_owned(), |id| id.to_string());
        let (data, problem) = checked_data(kind.name(), kind.data());
        // Jede Art trägt nur Ganzzahlen; ein Float ist ein Programmfehler, und
        // der soll im Test auffallen, nicht im Feld.
        debug_assert!(
            problem.is_none(),
            "audit data must be canonical: {problem:?}"
        );
        if let Some(problem) = problem {
            self.report(problem);
        }
        if self.append(session, kind.name(), data).is_some() && self.anchor_due() {
            // Sofort und nicht erst vor dem nächsten Record: Ein Anker, der
            // auf den nächsten Vorgang wartet, fehlt genau dann, wenn danach
            // nichts mehr kommt.
            self.anchor_or_report();
        }
    }

    /// Ein Anker nach bestem Bemühen: Ein Fehler geht in den Strom der
    /// Befunde, und das Schreiben geht weiter.
    fn anchor_or_report(&mut self) {
        if let Err(Some(diagnostic)) = self.anchor() {
            self.report(diagnostic);
        }
    }

    /// Schreibt den Anker: einen `audit.anchor`, der seinen Vorgänger nennt,
    /// und seine eigene Nummer samt Hash in die zweite Ablage.
    ///
    /// `Err(None)`: Die Zeile ließ sich nicht anhängen, und `append` hat den
    /// Befund schon gemeldet. `Err(Some(_))`: Die Zeile steht, aber die zweite
    /// Ablage hat den Anker nicht genommen. Wer auf den Anker baut, etwa die
    /// Aufbewahrung, prüft beides (HUM-157).
    fn anchor(&mut self) -> Result<(), Option<Diagnostic>> {
        let data = RecordKind::AuditAnchor(AnchorData {
            anchored_seq: self.last_seq,
            anchored_hash: self.last_hash.clone(),
        })
        .data();
        let Some(record) = self.append(NO_SESSION.to_owned(), "audit.anchor", data) else {
            return Err(None);
        };
        // Erst auf die Platte, dann in die Datenbank: Ein Anker auf eine Zeile,
        // die ein Absturz noch verlieren kann, wäre ein falscher Befund.
        self.sync_now().map_err(Some)?;
        let anchor = Anchor {
            seq: record.body.seq,
            hash: record.hash,
            ts: record.body.ts,
        };
        if self.dir_unsynced {
            retention::sync_dir(&self.path).map_err(|err| {
                Some(not_writable(
                    &self.path,
                    &format!(
                        "the directory of the log is still not synced after a retention run \
                         ({err}); the anchor at seq {} stays out of audit_anchors until it is",
                        anchor.seq
                    ),
                ))
            })?;
            self.dir_unsynced = false;
        }
        if let Some(mirror) = self.mirror.as_mut() {
            mirror(&anchor).map_err(Some)?;
        }
        Ok(())
    }

    fn append(&mut self, session: String, kind: &str, data: Value) -> Option<AuditRecord> {
        if self.broken {
            return None;
        }
        let body = RecordBody {
            seq: self.last_seq + 1,
            ts: format_ts(Timestamp::now()),
            session,
            kind: kind.to_owned(),
            data,
            prev: self.last_hash.clone(),
        };
        let sealed = body.seal(&self.key).and_then(|record| {
            let line = record.to_line()?;
            Ok((record, line))
        });
        let Ok((record, mut line)) = sealed else {
            // `checked_data` hat die Daten schon geprüft; das hier ist nur der
            // Riegel dahinter.
            let (_, problem) = checked_data(kind, Value::Null);
            if let Some(problem) = problem {
                self.report(problem);
            }
            return None;
        };
        line.push(b'\n');
        if let Err(err) = self.file.write_all(&line) {
            // Eine halbe Zeile wieder abschneiden; gelingt das nicht, wird
            // nichts mehr angehängt.
            if self.file.set_len(self.len).is_err() {
                self.broken = true;
            }
            self.report(not_writable(
                &self.path,
                &format!("cannot append record {}: {err}", record.body.seq),
            ));
            return None;
        }
        self.len += u64::try_from(line.len()).unwrap_or(u64::MAX);
        self.last_seq = record.body.seq;
        self.last_hash.clone_from(&record.hash);
        self.last_was_anchor = kind == "audit.anchor";
        self.unsynced += 1;
        if self.unsynced >= self.options.fsync_every.max(1) {
            self.sync();
        }
        Some(record)
    }

    /// Ein Lauf der Aufbewahrung; beschrieben in `humanitl_audit::retention`,
    /// die Schritte auf der Datei in [`crate::retention`].
    fn prune(
        &mut self,
        cutoff: Option<Timestamp>,
        max_bytes: u64,
        anchors: &[Anchor],
    ) -> Result<PruneOutcome, Diagnostic> {
        self.sync();
        if self.broken {
            return Err(not_writable(
                &self.path,
                "an earlier record could neither be written nor taken back; nothing was deleted",
            ));
        }
        let report = AuditVerifier::verify_until(
            &self.path,
            Some(&*self.key),
            anchors,
            Some(self.last_seq),
        )?;
        if let Some(broken) = report.diagnostic(&self.path) {
            return Err(Diagnostic::builder(AUDIT_001, Severity::Error)
                .why(format!(
                    "{}; the retention run (audit.retention_days, audit.max_bytes) deletes \
                     nothing from a chain that does not hold, because the deletion would remove \
                     the evidence of the break",
                    broken.why
                ))
                .fix(set_aside_fix(&self.path))
                .build());
        }
        let Some(cut) = self.find_prune_cut(cutoff, max_bytes)? else {
            return Ok(PruneOutcome {
                cut: None,
                size: self.len,
            });
        };
        // Über `append` und nicht `record`: Der Anker dahinter kommt immer und
        // hier, damit sein Ergebnis zählt.
        let data = RecordKind::AuditPruned(cut.record(cutoff, max_bytes)).data();
        if self
            .append(NO_SESSION.to_owned(), PRUNED_KIND, data)
            .is_none()
        {
            return Err(not_writable(
                &self.path,
                "cannot append the audit.pruned record; nothing was deleted",
            ));
        }
        // Geschnitten wird erst, wenn der Beleg in Datei **und** Tabelle
        // verankert ist; sonst läge er im unverankerten Ende, das jemand
        // unbemerkt abschneiden könnte (`docs/SECURITY.md` Abschnitt 8).
        if let Err(problem) = self.anchor() {
            let detail = problem.map_or_else(
                || "the anchor could not be appended".to_owned(),
                |diagnostic| {
                    format!(
                        "the anchor is not secured on disk and in audit_anchors ({})",
                        diagnostic.why
                    )
                },
            );
            return Err(not_writable(
                &self.path,
                &format!(
                    "{detail}, so the audit.pruned record is not anchored; the audit.pruned \
                     record stays, and nothing was deleted"
                ),
            ));
        }
        self.sync();
        let rewritten =
            retention::rewrite(&self.file, &self.path, cut.offset, self.len).map_err(|err| {
                not_writable(
                    &self.path,
                    &format!(
                        "cannot write the shortened log next to it: {err}; the audit.pruned \
                         record stays, and nothing was deleted"
                    ),
                )
            })?;
        // Ab dem Umbenennen gilt die neue Datei, auch wenn das Verzeichnis
        // danach nicht synchronisiert werden konnte.
        self.file = rewritten.file;
        self.len -= cut.offset;
        if let Some(err) = rewritten.dir_sync {
            self.dir_unsynced = true;
            self.report(not_writable(
                &self.path,
                &format!(
                    "the shortened log is in place, but its directory could not be synced \
                     ({err}); after a crash the old, longer log may come back under the name, \
                     without the records written since. Until a later anchor manages to sync \
                     the directory, no anchor goes to audit_anchors"
                ),
            ));
        }
        Ok(PruneOutcome {
            cut: Some(PruneReport {
                through_seq: cut.through_seq,
                records: cut.records,
                bytes: cut.offset,
            }),
            size: self.len,
        })
    }

    /// Der Schnitt eines Laufs: der weitere aus dem nach Alter und dem nach
    /// Größe ([`crate::retention`]). `None`, wenn keine Grenze etwas fand.
    fn find_prune_cut(
        &self,
        cutoff: Option<Timestamp>,
        max_bytes: u64,
    ) -> Result<Option<Cut>, Diagnostic> {
        let by_age = match cutoff {
            Some(cutoff) => retention::find_cut(&self.file, self.len, cutoff)
                .map_err(|err| unreadable(&self.path, &err))?,
            None => None,
        };
        // Die Grenze in Bytes greift, wenn die Datei darüber liegt, und auch,
        // wenn der Schnitt nach Alter ohnehin einen Record anhängt, der sie
        // darüber brächte.
        let by_size = if max_bytes > 0 && (self.len > max_bytes || by_age.is_some()) {
            let reserve = self.prune_reserve(cutoff, max_bytes);
            retention::find_byte_cut(&self.file, self.len, max_bytes, reserve)
                .map_err(|err| unreadable(&self.path, &err))?
        } else {
            None
        };
        Ok(Cut::further(by_age, by_size))
    }

    /// Wie viele Bytes der Record eines Laufs und sein Anker höchstens
    /// belegen: beide mit den längsten Zahlen, die sie tragen können. Der
    /// Schnitt nach Bytes hält diesen Platz frei, damit die Datei nach dem
    /// Lauf samt beiden unter `audit.max_bytes` liegt (HUM-194).
    fn prune_reserve(&self, cutoff: Option<Timestamp>, max_bytes: u64) -> u64 {
        let widest_hash = "f".repeat(GENESIS_PREV.len());
        let pruned = RecordKind::AuditPruned(AuditPruned {
            through_seq: u64::MAX,
            through_hash: widest_hash.clone(),
            records: u64::MAX,
            cutoff: cutoff.map(format_ts),
            max_bytes: Some(max_bytes),
        });
        let anchor = RecordKind::AuditAnchor(AnchorData {
            anchored_seq: u64::MAX,
            anchored_hash: widest_hash.clone(),
        });
        [pruned, anchor]
            .iter()
            .map(|kind| {
                let body = RecordBody {
                    seq: u64::MAX,
                    ts: format_ts(Timestamp::now()),
                    session: NO_SESSION.to_owned(),
                    kind: kind.name().to_owned(),
                    data: kind.data(),
                    prev: widest_hash.clone(),
                };
                body.seal(&self.key)
                    .and_then(|record| record.to_line())
                    // Eine Zeile samt Zeilenende; scheitert das Versiegeln,
                    // die größte Zeile, die es gibt.
                    .map_or(MAX_LINE_BYTES, |line| {
                        u64::try_from(line.len()).unwrap_or(MAX_LINE_BYTES) + 1
                    })
            })
            .sum()
    }

    fn sync(&mut self) {
        if self.unsynced == 0 {
            return;
        }
        if let Err(diagnostic) = self.sync_now() {
            self.report(diagnostic);
        }
    }

    /// Synchronisiert immer, auch wenn nichts als offen gezählt ist, und gibt
    /// den Fehler zurück statt in den Strom: für den Anker, auf den die
    /// Aufbewahrung baut (HUM-157). Ein vorher gescheitertes `fsync` nach
    /// bestem Bemühen hat den Zähler schon auf null gesetzt; hier zählt nur,
    /// ob die Datei jetzt auf der Platte ist.
    fn sync_now(&mut self) -> Result<(), Diagnostic> {
        let result = self
            .file
            .sync_data()
            .map_err(|err| not_writable(&self.path, &format!("fsync failed: {err}")));
        self.unsynced = 0;
        self.last_sync = Instant::now();
        result
    }

    fn report(&self, diagnostic: Diagnostic) {
        tracing::warn!(code = %diagnostic.code, why = %diagnostic.why, "audit");
        let _ = self.diagnostics.send(diagnostic);
    }
}

/// Legt das Verzeichnis an und zieht es auf `0700`.
fn ensure_log_dir(path: &Path) -> Result<(), Diagnostic> {
    let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) else {
        return Ok(());
    };
    let result = (|| -> io::Result<()> {
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        match DirBuilder::new().mode(LOG_DIR_MODE).create(dir) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        let meta = fs::metadata(dir)?;
        if !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "exists but is not a directory",
            ));
        }
        if meta.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(dir, fs::Permissions::from_mode(LOG_DIR_MODE))?;
        }
        Ok(())
    })();
    result.map_err(|err| not_writable(dir, &err.to_string()))
}

/// Öffnet die Datei zum Anhängen, ohne einem Symlink zu folgen.
fn open_log(path: &Path) -> Result<File, Diagnostic> {
    let file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(LOG_MODE)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|err| not_writable(path, &format!("cannot open it: {err}")))?;
    let meta = file
        .metadata()
        .map_err(|err| not_writable(path, &format!("cannot inspect it: {err}")))?;
    if !meta.is_file() {
        return Err(not_writable(path, "it is not a regular file"));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        file.set_permissions(fs::Permissions::from_mode(LOG_MODE))
            .map_err(|err| not_writable(path, &format!("cannot set 0600: {err}")))?;
    }
    Ok(file)
}

/// Nimmt die exklusive Sperre, ohne zu warten.
fn lock(file: &File, path: &Path) -> Result<(), Diagnostic> {
    match rustix::fs::flock(file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(()),
        Err(errno) if errno == rustix::io::Errno::WOULDBLOCK => Err(Diagnostic::builder(
            AUDIT_004,
            Severity::Blocking,
        )
        .why(format!(
            "another process holds the lock on {}; two background services never write one chain",
            path.display()
        ))
        .fix(FixAction::CopyCommand("humanitl daemon status".to_owned()))
        .build()),
        Err(errno) => Err(not_writable(path, &format!("cannot lock it: {errno}"))),
    }
}

fn byte_at(file: &File, at: u64) -> io::Result<u8> {
    let mut byte = [0_u8; 1];
    file.read_exact_at(&mut byte, at)?;
    Ok(byte[0])
}

/// Der Anfang der Zeile, die vor `end` endet: die Stelle hinter dem letzten
/// `\n` vor `end`, oder `0`.
fn line_start(file: &File, end: u64) -> io::Result<u64> {
    let mut chunk_end = end;
    let mut buffer = vec![0_u8; usize::try_from(TAIL_CHUNK).unwrap_or(65_536)];
    while chunk_end > 0 {
        let chunk_start = chunk_end.saturating_sub(TAIL_CHUNK);
        let size = usize::try_from(chunk_end - chunk_start).unwrap_or(0);
        let slice = &mut buffer[..size];
        file.read_exact_at(slice, chunk_start)?;
        if let Some(at) = slice.iter().rposition(|&byte| byte == b'\n') {
            return Ok(chunk_start + u64::try_from(at).unwrap_or(0) + 1);
        }
        chunk_end = chunk_start;
    }
    Ok(0)
}

/// Verschiebt den Rest hinter dem letzten `\n` in eine eigene Datei und kürzt
/// das Log auf den letzten vollständigen Record.
fn set_aside_torn_tail(
    file: &File,
    path: &Path,
    len: u64,
) -> Result<(u64, Diagnostic), Diagnostic> {
    let start = line_start(file, len).map_err(|err| unreadable(path, &err))?;
    let mut aside = path.as_os_str().to_os_string();
    aside.push(format!(
        ".corrupt-{}",
        humanitl_core::time::compact_micros(Timestamp::now())
    ));
    let aside = PathBuf::from(aside);
    let moved = (|| -> io::Result<()> {
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(LOG_MODE)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&aside)?;
        let mut at = start;
        let mut buffer = vec![0_u8; usize::try_from(TAIL_CHUNK).unwrap_or(65_536)];
        while at < len {
            let size = usize::try_from((len - at).min(TAIL_CHUNK)).unwrap_or(0);
            file.read_exact_at(&mut buffer[..size], at)?;
            out.write_all(&buffer[..size])?;
            at += u64::try_from(size).unwrap_or(u64::MAX);
        }
        out.sync_all()?;
        file.set_len(start)?;
        file.sync_all()
    })();
    moved.map_err(|err| {
        not_writable(
            path,
            &format!(
                "cannot move the torn last line to {}: {err}",
                aside.display()
            ),
        )
    })?;
    let note = Diagnostic::builder(AUDIT_002, Severity::Warning)
        .why(format!(
            "{} ended in the middle of a line; the {} bytes after the last complete record were \
             moved to {}, and the chain continues after that record without a gap",
            path.display(),
            len - start,
            aside.display()
        ))
        .build();
    Ok((start, note))
}

/// Liest den letzten vollständigen Record und prüft ihn gegen den Schlüssel.
fn last_record(
    file: &File,
    path: &Path,
    len: u64,
    key: &[u8; KEY_LEN],
) -> Result<Head, Diagnostic> {
    // `len - 1` ist das `\n` der letzten Zeile.
    let end = len - 1;
    let start = line_start(file, end).map_err(|err| unreadable(path, &err))?;
    if end - start > MAX_LINE_BYTES {
        return Err(broken_end(
            path,
            &format!(
                "the last line is {} bytes long, more than any record",
                end - start
            ),
        ));
    }
    let mut line = vec![0_u8; usize::try_from(end - start).unwrap_or(0)];
    file.read_exact_at(&mut line, start)
        .map_err(|err| unreadable(path, &err))?;
    let record = AuditRecord::from_line(&line)
        .map_err(|err| broken_end(path, &format!("the last line is no record: {err}")))?;
    let canonical = record.to_line().ok();
    if canonical.as_deref() != Some(line.as_slice()) {
        return Err(broken_end(path, "the last record is not in canonical form"));
    }
    let Ok(hash) = record.body.hash() else {
        return Err(broken_end(
            path,
            "the last record holds data that is not canonical",
        ));
    };
    if hex::encode(hash) != record.hash {
        return Err(broken_end(
            path,
            &format!(
                "the hash of the last record (seq {}) does not match its fields",
                record.body.seq
            ),
        ));
    }
    if !mac_matches(key, &hash, &record.mac) {
        return Err(broken_end(
            path,
            &format!(
                "the MAC of the last record (seq {}) does not match the audit key; the key was \
                 replaced or the chain was rebuilt without it",
                record.body.seq
            ),
        ));
    }
    Ok(Head {
        seq: record.body.seq,
        hash: record.hash,
    })
}

/// Die Lücke zwischen dem Ende des Logs und dem letzten Anker dahinter.
struct Gap {
    /// Wo das Log beim Öffnen endete.
    log_seq: u64,
    /// Der letzte Anker der zweiten Ablage.
    anchor_seq: u64,
    /// Sein Hash: der `prev` des ersten Records hinter der Lücke.
    anchor_hash: String,
}

/// Ein Anker unter der Nummer des Endes muss passen. Liegen Anker dahinter,
/// kommt die Lücke zurück, hinter deren letztem Anker die Kette weiterläuft.
fn check_anchors(path: &Path, head: &Head, anchors: &[Anchor]) -> Result<Option<Gap>, Diagnostic> {
    if let Some(mismatch) = anchors
        .iter()
        .find(|anchor| anchor.seq == head.seq && anchor.hash != head.hash)
    {
        return Err(broken_end(
            path,
            &format!(
                "the anchor at seq {} names another hash than the last record",
                mismatch.seq
            ),
        ));
    }
    Ok(anchors
        .iter()
        .filter(|anchor| anchor.seq > head.seq)
        .max_by_key(|anchor| anchor.seq)
        .map(|last| Gap {
            log_seq: head.seq,
            anchor_seq: last.seq,
            anchor_hash: last.hash.clone(),
        }))
}

fn resumed_note(path: &Path, gap: &Gap) -> Diagnostic {
    Diagnostic::builder(AUDIT_007, Severity::Warning)
        .why(format!(
            "{} ends at seq {}, but the anchor table names seq {}: the log was cut, replaced or \
             set aside after that anchor was taken. The chain continues after that anchor with \
             an audit.resumed record; verify keeps reporting the gap as a break, and the anchors \
             stay in the table audit_anchors of the recording database as evidence",
            path.display(),
            gap.log_seq,
            gap.anchor_seq
        ))
        .build()
}

fn broken_end(path: &Path, why: &str) -> Diagnostic {
    Diagnostic::builder(AUDIT_001, Severity::Error)
        .why(format!(
            "{}: {why}; the writer does not append to a chain whose end does not hold",
            path.display()
        ))
        .fix(set_aside_fix(path))
        .build()
}

fn not_writable(path: &Path, why: &str) -> Diagnostic {
    let quoted = shell_path(path);
    Diagnostic::builder(AUDIT_006, Severity::Error)
        .why(format!("the audit log {}: {why}", path.display()))
        .fix(FixAction::CopyCommand(format!(
            "ls -ld {quoted} && df -h {quoted}"
        )))
        .build()
}

fn unreadable(path: &Path, err: &io::Error) -> Diagnostic {
    not_writable(path, &format!("cannot read it: {err}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use serde_json::json;

    use super::checked_data;

    #[test]
    fn a_float_becomes_a_placeholder_and_a_finding() {
        let (data, problem) = checked_data("flow.responded", json!({"duration_ms": 1.5}));
        assert_eq!(data, json!({"error": "non_canonical"}));
        let problem = problem.expect("a finding");
        assert_eq!(problem.code.as_str(), "AUDIT_003");
        assert!(problem.why.contains("flow.responded"), "{}", problem.why);

        let (data, problem) = checked_data("flow.responded", json!({"duration_ms": 15}));
        assert_eq!(data, json!({"duration_ms": 15}));
        assert!(problem.is_none());
    }
}
