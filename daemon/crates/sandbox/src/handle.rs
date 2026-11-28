//! Die laufende Sandbox: warten, beenden, den Bericht lesen.
//!
//! Ein [`SandboxHandle`] gehört zu einem `bwrap`-Prozess auf dem Host. Der
//! Prozess selbst liegt bei dem Thread, der ihn gestartet hat und auf ihn
//! wartet ([`SandboxBackend::launch`](crate::SandboxBackend::launch)); das Handle sieht nur den
//! geteilten Zustand: den Exit-Status, sobald es einen gibt, die Zeilen des
//! Shim-Berichts, die `bwrap`-Statusmeldungen und, wenn gesammelt, die
//! Ausgabe. Deshalb sind alle Methoden `&self`, und das Handle lässt sich
//! zwischen Threads teilen: `wait` in einem, `kill` in einem anderen.
//!
//! # Lief der Befehl, oder ist `bwrap` vorher gescheitert?
//!
//! `bwrap` meldet über `--json-status-fd` die PID seines Kindes, sobald es
//! den Namensraum betreten hat, also *vor* den Mounts; ein `--ro-bind` auf
//! eine Quelle, die es nicht gibt, scheitert danach. Erst wenn der Befehl
//! ausgeführt wurde, meldet `bwrap` am Ende `{"exit-code": N}`. Daraus folgt
//! der Befund von [`SandboxHandle::wait`]: endet `bwrap` mit einem Exit-Code,
//! aber ohne diese Zeile, hat der Befehl nie gestartet, und das ist ein
//! `SANDBOX_012` (oder `SANDBOX_003`, wenn die Fehlerausgabe von
//! Nutzer-Namensräumen spricht), nicht ein Befehl, der mit 1 endete. Ein
//! `bwrap`, das ein Signal beendet hat (etwa [`SandboxHandle::kill`]), ist kein
//! Startfehler.

use std::os::fd::{AsFd as _, OwnedFd};
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use humanitl_core::diagnostics::codes::{SANDBOX_012, TERM_002};
use humanitl_core::ids::SandboxId;
use humanitl_core::{Diagnostic, Severity};
use rustix::process::{Pid, Signal, kill_process, kill_process_group};
use rustix::termios::{Winsize, tcsetwinsize};

use crate::bridge_env::{CHECK_NAMES, ExecFailure, ShimCheck};
use crate::bwrap::{is_userns_failure, userns_diagnostic};
use crate::launcher::{ContainerStop, REPORT_TIMEOUT, Teardown};
use crate::refusals::{RefusalLine, Refusals};

/// Wie lange [`SandboxHandle::kill`] nach `SIGTERM` wartet, bevor `SIGKILL` folgt.
pub const KILL_GRACE: Duration = Duration::from_secs(5);

/// Wie lange [`SandboxHandle::interrupt`] nach `SIGINT` auf das Ende der
/// Sandbox wartet, bevor der Aufrufer eskaliert.
pub const INTERRUPT_GRACE: Duration = Duration::from_secs(5);

/// Wie lange ein Stopp oder das Ende der Sitzung höchstens darauf wartet, dass
/// das Entfernen eines Containers nach dem Ende seines Clients fertig ist
/// (HUM-452). Länger als die Befehle der Engine dafür zusammen; der Adapter
/// prüft das beim Übersetzen.
pub(crate) const REMOVAL_BOUND: Duration = Duration::from_secs(40);

/// Wer einen Container entfernt, wenn sein Client endet (HUM-452).
///
/// Genau einer tut es: ein Stopp ([`SandboxHandle::terminate`]) oder, wenn
/// keiner angefordert war, das Ende des Clients. Wer zuerst kommt, nimmt den
/// Zustand unter einem Schloss, und der andere entfernt nichts mehr.
#[derive(Debug, Default)]
enum Removal {
    /// Kein Container (Prozess-Backends), oder noch keiner bekannt.
    #[default]
    None,
    /// Der Container ist bekannt, und noch hat niemand das Entfernen
    /// übernommen.
    Armed(ContainerStop),
    /// Ein Stopp hat es übernommen; das Ende des Clients entfernt nichts.
    ByStop,
    /// Der Client endete ohne Stopp, und ein eigener Faden entfernt den
    /// Container über die Engine.
    AfterExit,
    /// Das Entfernen nach dem Ende ist gelungen.
    Done,
    /// Das Entfernen nach dem Ende scheiterte (`SANDBOX_041`); ein späterer
    /// Stopp darf es noch einmal versuchen, weil niemand mehr gleichzeitig
    /// entfernt.
    Failed,
}

/// Wie lange nach dem Ende von `bwrap` auf die letzte Zeile der Status-Pipe
/// gewartet wird, bevor der Befund gefällt wird. Die Pipe schließt mit
/// `bwrap`; die Frist deckt nur den Leser-Thread, der der Zeile hinterher
/// sein könnte.
pub const STATUS_DRAIN: Duration = Duration::from_secs(1);

/// Wie viel gesammelte Ausgabe je Strom behalten wird, wenn
/// [`crate::StdioMode::Capture`] gilt. Was darüber hinausgeht, wird gelesen
/// und verworfen, damit die Sandbox nicht an einer vollen Pipe hängt.
pub const CAPTURE_MAX_BYTES: usize = 1 << 20;

/// Wie viel Fehlerausgabe ein Befund höchstens zitiert.
pub const STDERR_EXCERPT_BYTES: usize = 2048;

/// Wie viel vom Anfang der Terminalausgabe als Fehlerausgabe zählt.
///
/// Ein Pseudoterminal hat keine getrennte Fehlerausgabe: Was `bwrap` beim
/// Scheitern schreibt, kommt aus derselben Leitung wie alles andere. Ohne
/// diese Spiegelung fände der Befund von [`SandboxHandle::wait`] den Grund
/// nicht mehr: [`is_userns_failure`] hätte keine Quelle, und der Auszug in
/// `SANDBOX_012` bliebe leer. Gespiegelt wird nur der Anfang: Wenn `bwrap` scheitert,
/// scheitert es, bevor der Agent ein Zeichen geschrieben hat.
pub const PTY_MIRROR_BYTES: usize = 2048;

/// Wie eine Sandbox geendet hat, als [`SandboxHandle::terminate`] sie beendete.
///
/// Der Rückgabewert macht die Eskalation messbar statt behauptet: Ein
/// Aufrufer, der nur `SIGTERM` schickte und danach wartete, könnte bis
/// HUM-142 nicht unterscheiden, ob der Agent gegangen ist oder ob die Frist
/// verstrichen ist. Wer den Wert liest, sieht beides — und [`Termination::Stuck`]
/// ist der Fall, für den es einen Befund geben muss (`SANDBOX_029`), weil
/// danach ein Prozess übrig bleibt, den niemand mehr einsammelt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Termination {
    /// Sie war schon beendet; es ging kein Signal hinaus.
    AlreadyEnded,
    /// `SIGTERM` hat gereicht, innerhalb der Frist.
    Term,
    /// Erst `SIGKILL` nach der Frist hat sie beendet.
    Kill,
    /// Auch nach `SIGKILL` und [`KILL_GRACE`] lag **kein Exit-Status** vor.
    ///
    /// Das ist weniger, als es klingt, und mehr als nichts. Der Status wird
    /// von dem Faden gesetzt, der die Sandbox gestartet hat, und zwar erst,
    /// nachdem er die Leser der Ausgabe eingesammelt hat. Ein Prozess kann
    /// deshalb längst eingesammelt sein, während ein Leser noch an einem
    /// Deskriptor hängt, der nicht schließt — dann steht hier `Stuck`, obwohl
    /// nichts mehr läuft. Wer daraus auf einen überlebenden Prozess schließen
    /// will, fragt [`SandboxHandle::process_alive`]; dieser Wert allein sagt
    /// es nicht.
    Stuck,
}

impl Termination {
    /// Ob ein Exit-Status vorliegt, die Sandbox also nachweislich beendet ist.
    #[must_use]
    pub const fn ended(self) -> bool {
        !matches!(self, Self::Stuck)
    }

    /// Ob es dazu mehr als `SIGTERM` gebraucht hat.
    #[must_use]
    pub const fn escalated(self) -> bool {
        matches!(self, Self::Kill | Self::Stuck)
    }

    /// Der Name für Protokoll und Befund.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AlreadyEnded => "already_ended",
            Self::Term => "sigterm",
            Self::Kill => "sigkill",
            Self::Stuck => "stuck",
        }
    }
}

impl std::fmt::Display for Termination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Welcher Strom der Sandbox ein Stück Ausgabe geschrieben hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    /// Die Standardausgabe des Befehls in der Sandbox.
    Stdout,
    /// Seine Fehlerausgabe.
    Stderr,
}

/// Ein Stück Ausgabe, so wie es aus der Pipe kam.
///
/// Die Stücke folgen den Lesevorgängen und nicht den Zeilen: Wer Zeilen will,
/// setzt sie selbst zusammen. Der Weg über einen Kanal steht neben dem
/// gesammelten Puffer und nicht an seiner Stelle, weil beide verschiedene
/// Fragen beantworten — der Puffer „was kam insgesamt", bis
/// [`CAPTURE_MAX_BYTES`], der Kanal „was kommt gerade", ohne Grenze.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputChunk {
    /// Woher das Stück kam.
    pub stream: OutputStream,
    /// Die Bytes, ungefiltert und ungekürzt.
    pub bytes: Vec<u8>,
}

/// Wohin die Ausgabe zusätzlich zum Puffer geschickt wird.
///
/// Ein Sender aus [`crate::LaunchOptions::output_sink`] bekommt
/// jedes Stück, sobald es gelesen wurde. Bricht der Empfänger weg, wird das
/// Ergebnis verworfen: Die Sandbox darf nicht daran hängen, dass jemand
/// zuhört.
pub type OutputSink = std::sync::mpsc::Sender<OutputChunk>;

/// Die gesammelte Ausgabe einer Sandbox mit [`crate::StdioMode::Capture`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CapturedOutput {
    /// Alles, was auf stdout kam, bis [`CAPTURE_MAX_BYTES`].
    pub stdout: Vec<u8>,
    /// Alles, was auf stderr kam, bis [`CAPTURE_MAX_BYTES`].
    pub stderr: Vec<u8>,
}

/// Was der Shim bis jetzt gemeldet hat.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReportSnapshot {
    /// Die gelesenen Zeilen, in Reihenfolge.
    pub checks: Vec<ShimCheck>,
    /// Zeilen, die weder eine `CHECK`-Zeile noch eine über Verweigerungen
    /// waren.
    pub other_lines: usize,
    /// Was der Filter dem Agenten verweigert hat, gezählt (HUM-138).
    pub refusals: Refusals,
    /// Die Pipe ist zu: alle Schreibseiten sind geschlossen.
    pub closed: bool,
    /// Der Shim meldet ein gescheitertes `exec`: Der Agent ist nie gelaufen
    /// (HUM-137, [`crate::bridge_env::parse_exec_line`]).
    pub exec_failed: Option<ExecFailure>,
}

impl ReportSnapshot {
    /// Ob jeder Name aus [`CHECK_NAMES`] gemeldet wurde.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        CHECK_NAMES
            .iter()
            .all(|name| self.checks.iter().any(|check| check.name == *name))
    }

    /// Die Zeile zu einem Namen, die letzte, wenn es mehrere gibt.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ShimCheck> {
        self.checks.iter().rev().find(|check| check.name == name)
    }
}

/// Was `bwrap` über `--json-status-fd` gemeldet hat.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusSnapshot {
    /// Die PID des Kindes von `bwrap` auf dem Host (das Init des
    /// PID-Namensraums); gesetzt, sobald `bwrap` den Namensraum betreten hat,
    /// noch vor den Mounts.
    pub child_pid: Option<u32>,
    /// Der Exit-Code, den `bwrap` gemeldet hat. Nur vorhanden, wenn der
    /// Befehl ausgeführt wurde.
    pub exit_code: Option<i32>,
    /// Die Pipe ist zu.
    pub closed: bool,
}

/// Work that runs once at the end of a sandbox, before its directories are
/// removed ([`SandboxHandle::before_cleanup`]).
/// Once `done`, the end has taken them, and a later hook runs at once.
#[derive(Default)]
pub(crate) struct CleanupHooks {
    hooks: Vec<Box<dyn FnOnce() + Send>>,
    done: bool,
}

impl std::fmt::Debug for CleanupHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CleanupHooks({}, done: {})", self.hooks.len(), self.done)
    }
}

/// Der geteilte Zustand hinter dem Handle.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    exit: Mutex<Option<ExitStatus>>,
    /// Ob der gestartete Prozess eingesammelt ist ([`Shared::reap`]).
    ///
    /// Signale an seine Nummer gehen nur unter diesem Schloss und nur,
    /// solange hier `false` steht ([`SandboxHandle::kill_now`]): Bis zum
    /// Einsammeln hält der Prozess seine Nummer, auch als Zombie, und danach
    /// könnte sie einem fremden Prozess gehören.
    reaped: Mutex<bool>,
    /// Was mit dem Ende der Sandbox verschwindet (HUM-368): das Verzeichnis
    /// der Sitzung und seit HUM-518 der Arbeitsordner des Agent-Depots.
    session_dir: Mutex<Vec<PathBuf>>,
    /// Descriptors that live as long as the sandbox: the reservation of an
    /// agent depot (HUM-518).
    held: Mutex<Vec<std::os::fd::OwnedFd>>,
    /// What runs at the end of the sandbox before its directories go
    /// (HUM-520: the last look at the credential file of the depot copy).
    before_cleanup: Mutex<CleanupHooks>,
    exited: Condvar,
    report: Mutex<ReportSnapshot>,
    report_changed: Condvar,
    status: Mutex<StatusSnapshot>,
    status_changed: Condvar,
    stdout: Mutex<Vec<u8>>,
    stderr: Mutex<Vec<u8>>,
    /// Die Leser der gesammelten Ausgabe; werden vor [`SandboxHandle::output`]
    /// eingesammelt, damit die Ausgabe vollständig ist.
    readers: Mutex<Vec<JoinHandle<()>>>,
    capturing: Mutex<bool>,
    /// Wohin jedes gelesene Stück zusätzlich geht, solange jemand zuhört.
    sink: Mutex<Option<OutputSink>>,
    /// Die Herrscherseite des Pseudoterminals, wenn die Sandbox an einem
    /// läuft ([`crate::StdioMode::Pty`]).
    ///
    /// Ein [`OnceLock`], weil es genau einen Start je Handle gibt und der
    /// Deskriptor vor der PID gesetzt wird: Wer das Handle hat, hat auch das
    /// Terminal. Gelesen wird er von genau einem Faden (dem Leser in
    /// `supervise`), geschrieben von dem Client, der schreiben darf.
    pty: OnceLock<OwnedFd>,
    /// Wie viele Bytes der Terminalausgabe schon als Fehlerausgabe zählen.
    mirrored: Mutex<usize>,
    /// Die Tür zu weiteren Shells (HUM-299), nur am eigenen
    /// Pseudoterminal des Daemons.
    shells: OnceLock<Arc<crate::shell::ShellDoor>>,
    /// Das Schreibende der Lebensleine (HUM-430), solange die Sandbox läuft.
    /// Es wird nie beschrieben; es zu halten ist sein ganzer Zweck.
    lifeline: Mutex<Option<crate::shim_fds::Lifeline>>,
    /// Was beim Beenden über die Engine schiefging (HUM-433): ein Container,
    /// den es danach womöglich noch gibt.
    teardown_warnings: Mutex<Vec<Diagnostic>>,
    /// Wer den Container nach dem Ende seines Clients entfernt (HUM-452).
    removal: Mutex<Removal>,
    removal_changed: Condvar,
    /// Ob der Bericht des Shims beweist, dass der Befehl startete, weil das
    /// Programm keine Status-Pipe hat (HUM-433): Eine Engine meldet kein
    /// `{"exit-code": N}`. Eine `CHECK`-Zeile kommt erst aus dem Shim in der
    /// Sandbox; ohne sie hat die Engine den Container nie gestartet.
    start_by_report: Mutex<bool>,
    /// Warum der Shim seine Deskriptoren nicht über den Socket der Übergabe
    /// bekam (HUM-434); ohne sie gibt es keinen Bericht, und der Befund
    /// nennt diesen Grund statt eines leeren Berichts.
    handover_failure: Mutex<Option<Diagnostic>>,
}

/// Das Feld `starttime` aus `/proc/<pid>/stat`, Feld 22 (Ticks seit dem
/// Systemstart); `None`, wenn sich die Zeile nicht lesen oder nicht deuten
/// lässt.
#[cfg(target_os = "linux")]
fn read_start_ticks(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    start_ticks_of(&stat)
}

/// Unter macOS gibt es kein `/proc`; Zustand und Startzeit kommen aus
/// `ps(1)`, die Startzeit als Prüfsumme ihres Texts (HUM-312). Sie ist nur
/// ein Ausweis, keine Zeit, und wird nur mit sich selbst verglichen.
#[cfg(not(target_os = "linux"))]
fn read_start_ticks(pid: u32) -> Option<u64> {
    ps_state(pid).ok()?.map(|(_, start)| start)
}

/// Zustand und Ausweis eines Prozesses nach `ps -o stat=,lstart=`; `None`,
/// wenn es ihn nicht gibt.
///
/// # Errors
///
/// Wenn `ps` nicht startet oder etwas antwortet, das keine Zeile ist.
#[cfg(not(target_os = "linux"))]
fn ps_state(pid: u32) -> std::io::Result<Option<(String, u64)>> {
    use std::hash::{Hash as _, Hasher as _};

    let output = std::process::Command::new("/bin/ps")
        .args(["-o", "stat=,lstart=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.trim();
    if line.is_empty() {
        // `ps` endet mit 1 und schreibt nichts, wenn es die PID nicht gibt.
        // Jedes andere Ende ohne Ausgabe ist keine Auskunft.
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        return Err(std::io::Error::other(format!(
            "ps ended with {}",
            output.status
        )));
    }
    let (state, start) = line.split_once(char::is_whitespace).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, format!("ps said {line:?}"))
    })?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    start.trim().hash(&mut hasher);
    Ok(Some((state.to_owned(), hasher.finish())))
}

/// Wie [`read_start_ticks`], aber über eine schon gelesene Zeile.
///
/// Gezählt wird hinter der **letzten** schließenden Klammer: Der Name des
/// Programms steht in Klammern und darf selbst Klammern und Leerzeichen
/// tragen. Danach ist Feld 3 der Zustand, und `starttime` ist Feld 22, also
/// das zwanzigste danach.
// Liest `/proc/<pid>/stat`; außerhalb von Linux nur von den Tests benutzt.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn start_ticks_of(stat: &str) -> Option<u64> {
    fields_after_comm(stat)?.nth(19)?.parse().ok()
}

/// Die Felder hinter dem Namen des Programms, oder `None`, wenn die Zeile
/// keine `stat`-Zeile ist.
///
/// Gezählt wird hinter der **letzten** schließenden Klammer: Der Name steht in
/// Klammern und darf selbst Klammern und Leerzeichen tragen, und wer von vorn
/// zählt, zählt bei `(od d) ler)` falsch. Ohne Klammer wird nichts geraten.
// Liest `/proc/<pid>/stat`; außerhalb von Linux nur von den Tests benutzt.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn fields_after_comm(stat: &str) -> Option<std::str::SplitWhitespace<'_>> {
    Some(stat.get(stat.rfind(')')? + 1..)?.split_whitespace())
}

/// Ob diese `stat`-Zeile einen laufenden Prozess beschreibt — und ob sie
/// überhaupt zu dem Prozess gehört, den wir meinen.
///
/// Zwei Fragen, eine Zeile:
///
/// - **Ist es noch derselbe Prozess?** Eine PID wird nach einem vollen Umlauf
///   des Zählers neu vergeben. Genau dieses Fenster steht offen, wenn
///   [`Termination::Stuck`] entsteht: Der Wirt hat das Kind da längst
///   eingesammelt, und nur der Status fehlt noch. Stimmt die Startzeit nicht
///   mit der überein, die beim Start gelesen wurde, gehört die Zeile einem
///   Fremden — unser Prozess ist weg.
/// - **Läuft er?** Ein Zombie (`Z`) zählt als beendet: kein Programm mehr, nur
///   noch ein Eintrag, den sein Elternprozess abholt.
// Liest `/proc/<pid>/stat`; außerhalb von Linux nur von den Tests benutzt.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn alive_from_stat(stat: &str, started_at_ticks: Option<u64>) -> Option<bool> {
    let state = fields_after_comm(stat)?.next()?;
    // Wer einen Ausweis hat, muss ihn auch lesen können. Eine Zeile, die
    // abbricht, bevor Feld 22 kommt, beantwortet die Frage nach der Identität
    // nicht — und „keine Antwort" ist `None` und nicht „er lebt". Sonst stünde
    // hinter derselben Tür wieder der fremde Prozess, gegen den der Ausweis
    // eingeführt wurde.
    if let Some(expected) = started_at_ticks
        && start_ticks_of(stat)? != expected
    {
        return Some(false);
    }
    Some(state != "Z")
}

/// Wie lange weitere Shells nach dem Ende der Sandbox noch laufen dürfen; ihr
/// Shim tötet sie nach drei Sekunden.
const SESSION_DIR_GRACE: Duration = Duration::from_secs(4);

/// Löscht `dir` nach [`SESSION_DIR_GRACE`], wenn es dann noch dasselbe ist:
/// Ein neuer Start derselben Sitzung legt es neu an.
fn remove_session_dir_later(dir: PathBuf) {
    use std::os::unix::fs::MetadataExt as _;

    let Ok(before) = std::fs::metadata(&dir).map(|meta| meta.ino()) else {
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(SESSION_DIR_GRACE);
        if std::fs::metadata(&dir).is_ok_and(|meta| meta.ino() == before) {
            let _ = std::fs::remove_dir_all(&dir);
            crate::backend::session_dir_removed(&dir);
        }
    });
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// Das Verzeichnis der Sitzung verschwindet mit der Sandbox. Unter Linux
    /// liegen ihre Dateien in memfds und vergehen mit ihr; unter macOS liegen
    /// sie hier, der Zugangsschlüssel des Modells eingeschlossen.
    pub(crate) fn remove_at_exit(&self, dir: PathBuf) {
        let ended = lock(&self.exit).is_some();
        if ended {
            self.remove_session_dir(dir);
        } else {
            lock(&self.session_dir).push(dir);
            // Das Ende kann zwischen beiden Blicken gekommen sein.
            if lock(&self.exit).is_some() {
                let dirs = std::mem::take(&mut *lock(&self.session_dir));
                for dir in dirs {
                    self.remove_session_dir(dir);
                }
            }
        }
    }

    /// Ohne offene weitere Shell gibt es nichts abzuwarten, und in einem
    /// kurzlebigen Prozess wie `humanitl sandbox run` überlebte kein Faden.
    fn remove_session_dir(&self, dir: PathBuf) {
        if self.shells.get().is_some_and(|door| door.live() > 0) {
            remove_session_dir_later(dir);
        } else {
            let _ = std::fs::remove_dir_all(&dir);
            crate::backend::session_dir_removed(&dir);
        }
    }

    pub(crate) fn set_exit(self: &Arc<Self>, status: ExitStatus) {
        // Der gestartete Prozess ist zu Ende. Unter einer Container-Engine ist
        // das nur der Client; der Container kann ihn überleben (HUM-292 P7).
        // Die Lebensleine geht deshalb jetzt zu, und der Shim beendet den
        // Container binnen `KILL_GRACE`, auch wenn niemand mehr `kill` ruft.
        self.close_lifeline();
        // Before the directories go: a hook still reads what the session left
        // in them (HUM-520).
        let hooks = {
            let mut cleanup = lock(&self.before_cleanup);
            cleanup.done = true;
            std::mem::take(&mut cleanup.hooks)
        };
        for hook in hooks {
            hook();
        }
        // Vor dem Status: Wer auf ihn wartet, beendet womöglich gleich den Prozess.
        let dirs = std::mem::take(&mut *lock(&self.session_dir));
        for dir in dirs {
            self.remove_session_dir(dir);
        }
        *lock(&self.exit) = Some(status);
        self.exited.notify_all();
        // Ohne angeforderten Stopp gehört der beendete Container niemandem
        // mehr: `--rm` lag beim Client. Er wird jetzt entfernt (HUM-452).
        self.remove_after_exit();
        self.release_held_if_settled();
    }

    /// Gibt die gehaltenen Deskriptoren frei (HUM-518: die Reservierung des
    /// Agent-Depots), sobald die Sandbox wirklich weg ist: der Prozess zu
    /// Ende und, unter einer Container-Engine, der Container entfernt. Endet
    /// nur der Client, während der Container noch entfernt wird, bleibt die
    /// Reservierung; ein gescheitertes Entfernen hält sie, bis ein Stopp es
    /// schafft oder das Handle verschwindet.
    fn release_held_if_settled(&self) {
        // One lock at a time: `wait_removal` takes `removal` before `exit`.
        let removed = matches!(*lock(&self.removal), Removal::None | Removal::Done);
        let ended = lock(&self.exit).is_some();
        if removed && ended {
            drop(std::mem::take(&mut *lock(&self.held)));
        }
    }

    /// Merkt den Container vor, der nach dem Ende seines Clients entfernt
    /// wird, wenn bis dahin kein Stopp das übernommen hat (HUM-452).
    pub(crate) fn arm_removal(self: &Arc<Self>, stop: ContainerStop) {
        {
            let mut removal = lock(&self.removal);
            if !matches!(*removal, Removal::None) {
                return;
            }
            *removal = Removal::Armed(stop);
        }
        // Der Client kann schon vor diesem Aufruf geendet haben.
        if lock(&self.exit).is_some() {
            self.remove_after_exit();
        }
    }

    /// Entfernt den vorgemerkten Container auf einem eigenen Faden, wenn
    /// noch niemand das Entfernen übernommen hat; sonst nichts.
    fn remove_after_exit(self: &Arc<Self>) {
        let stop = {
            let mut removal = lock(&self.removal);
            match std::mem::take(&mut *removal) {
                Removal::Armed(stop) => {
                    *removal = Removal::AfterExit;
                    stop
                }
                other => {
                    *removal = other;
                    return;
                }
            }
        };
        self.removal_changed.notify_all();
        let shared = Arc::clone(self);
        let fallback = stop.clone();
        let spawned = std::thread::Builder::new()
            .name("container-removal".to_owned())
            .spawn(move || shared.finish_removal(stop.remove_after_exit()));
        // Ohne Faden wird hier entfernt: lieber ein später gesetzter Status
        // als ein Container, der liegen bleibt.
        if spawned.is_err() {
            self.finish_removal(fallback.remove_after_exit());
        }
    }

    fn finish_removal(&self, warning: Option<Diagnostic>) {
        let state = if warning.is_some() {
            Removal::Failed
        } else {
            Removal::Done
        };
        if let Some(warning) = warning {
            lock(&self.teardown_warnings).push(warning);
        }
        *lock(&self.removal) = state;
        self.removal_changed.notify_all();
        self.release_held_if_settled();
    }

    /// Ein Stopp hat den Container über die Engine beendet und entfernt.
    fn finish_stop(&self) {
        {
            let mut removal = lock(&self.removal);
            if matches!(*removal, Removal::ByStop) {
                *removal = Removal::Done;
            }
        }
        self.removal_changed.notify_all();
        self.release_held_if_settled();
    }

    /// Übernimmt das Entfernen für einen Stopp. `true`: Der Stopp beendet und
    /// entfernt selbst. `false`: Das Ende des Clients hat es schon
    /// übernommen; dann ist hier nichts mehr zu tun, und gewartet wird
    /// höchstens [`REMOVAL_BOUND`], bis es fertig ist.
    fn claim_removal_for_stop(&self) -> bool {
        {
            let mut removal = lock(&self.removal);
            match &*removal {
                Removal::None | Removal::ByStop => return true,
                Removal::Armed(_) | Removal::Failed => {
                    *removal = Removal::ByStop;
                    drop(removal);
                    self.removal_changed.notify_all();
                    return true;
                }
                Removal::AfterExit | Removal::Done => {}
            }
        }
        let _ = self.wait_removal(REMOVAL_BOUND);
        false
    }

    /// Wartet höchstens `timeout`, bis kein Entfernen nach dem Ende mehr
    /// läuft; `false`, wenn es danach noch läuft.
    fn wait_removal(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut removal = lock(&self.removal);
        loop {
            // Vorgemerkt bei schon gesetztem Status heißt: `set_exit` hat den
            // Status gesetzt und die Wartenden geweckt, aber das Entfernen
            // noch nicht übernommen. Es kommt gleich und wird abgewartet,
            // damit sein Befund nicht am Ereignis `Exit` vorbeigeht.
            let pending = match &*removal {
                Removal::AfterExit => true,
                Removal::Armed(_) => lock(&self.exit).is_some(),
                _ => false,
            };
            if !pending {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            removal = self
                .removal_changed
                .wait_timeout(removal, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub(crate) fn push_check(&self, check: ShimCheck) {
        lock(&self.report).checks.push(check);
        self.report_changed.notify_all();
    }

    /// Nimmt eine Zeile über Verweigerungen auf (HUM-138); weckt Wartende nur,
    /// wenn sich etwas geändert hat.
    pub(crate) fn push_refusal(&self, line: RefusalLine) {
        if lock(&self.report).refusals.apply(line) {
            self.report_changed.notify_all();
        }
    }

    pub(crate) fn wait_refusals(&self, after: u64, timeout: Duration) -> (Refusals, bool) {
        let deadline = Instant::now() + timeout;
        let mut report = lock(&self.report);
        loop {
            if report.refusals.generation > after || report.closed {
                return (report.refusals.clone(), report.closed);
            }
            let now = Instant::now();
            if now >= deadline {
                return (report.refusals.clone(), report.closed);
            }
            report = self
                .report_changed
                .wait_timeout(report, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub(crate) fn push_other_line(&self) {
        lock(&self.report).other_lines += 1;
        self.report_changed.notify_all();
    }

    pub(crate) fn set_exec_failed(&self, failure: ExecFailure) {
        lock(&self.report).exec_failed = Some(failure);
        self.report_changed.notify_all();
    }

    /// Wartet, bis die Berichts-Pipe zu ist, höchstens `timeout`. Anders als
    /// [`Shared::wait_report`] beendet das Ende der Sandbox das Warten nicht:
    /// Genau dann liest der Leser noch die letzten Zeilen.
    pub(crate) fn wait_report_closed(&self, timeout: Duration) -> ReportSnapshot {
        let deadline = Instant::now() + timeout;
        let mut report = lock(&self.report);
        loop {
            if report.closed {
                return report.clone();
            }
            let now = Instant::now();
            if now >= deadline {
                return report.clone();
            }
            report = self
                .report_changed
                .wait_timeout(report, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub(crate) fn close_report(&self) {
        lock(&self.report).closed = true;
        self.report_changed.notify_all();
    }

    /// Hält das Schreibende der Lebensleine, bis die Sandbox endet.
    pub(crate) fn hold_lifeline(&self, lifeline: crate::shim_fds::Lifeline) {
        *lock(&self.lifeline) = Some(lifeline);
    }

    /// Schließt das Schreibende der Lebensleine, wenn es eines gibt: Der
    /// gestartete Prozess ist zu Ende, und der Shim soll den Container nicht
    /// überleben lassen (HUM-433). Der wartende Faden ruft es gleich nach
    /// dem Ende des Prozesses, noch vor dem Einsammeln der Leser: Der Client
    /// einer Engine kann enden, während der Container lebt (HUM-292 P7), und
    /// der Shim hält dann noch Terminal oder Pipes, auf die die Leser warten.
    /// Unter bwrap und `sandbox-exec` gibt es keine Lebensleine.
    pub(crate) fn close_lifeline(&self) {
        drop(lock(&self.lifeline).take());
    }

    /// Ohne Status-Pipe beweist der Bericht des Shims den Start
    /// ([`Shared::start_by_report`]).
    pub(crate) fn prove_start_by_report(&self) {
        *lock(&self.start_by_report) = true;
    }

    /// Merkt sich, warum die Übergabe der Deskriptoren scheiterte (HUM-434).
    pub(crate) fn fail_handover(&self, diagnostic: Diagnostic) {
        *lock(&self.handover_failure) = Some(diagnostic);
    }

    /// Warum die Übergabe scheiterte, wenn sie scheiterte.
    pub(crate) fn handover_failure(&self) -> Option<Diagnostic> {
        lock(&self.handover_failure).clone()
    }

    pub(crate) fn set_child_pid(&self, pid: u32) {
        lock(&self.status).child_pid = Some(pid);
        self.status_changed.notify_all();
    }

    pub(crate) fn set_exit_code(&self, code: i32) {
        lock(&self.status).exit_code = Some(code);
        self.status_changed.notify_all();
    }

    pub(crate) fn close_status(&self) {
        lock(&self.status).closed = true;
        self.status_changed.notify_all();
    }

    pub(crate) fn append_stdout(&self, chunk: &[u8]) {
        append_capped(&mut lock(&self.stdout), chunk);
        self.tee(OutputStream::Stdout, chunk);
    }

    pub(crate) fn append_stderr(&self, chunk: &[u8]) {
        append_capped(&mut lock(&self.stderr), chunk);
        self.tee(OutputStream::Stderr, chunk);
    }

    /// Ein Stück aus dem Pseudoterminal: ein Strom, und sein Anfang zählt
    /// zusätzlich als Fehlerausgabe.
    ///
    /// Die Spiegelung geht **nicht** über [`Shared::append_stderr`]: Sie füllt
    /// nur den Puffer, aus dem der Startbefund zitiert, und schickt kein
    /// zweites Stück an den Zuhörer. Wer mitliest, bekäme sonst jedes Byte des
    /// Anfangs doppelt, einmal als Ausgabe und einmal als Fehlerausgabe.
    pub(crate) fn append_pty(&self, chunk: &[u8]) {
        {
            let mut mirrored = lock(&self.mirrored);
            if *mirrored < PTY_MIRROR_BYTES {
                let room = PTY_MIRROR_BYTES - *mirrored;
                let cut = chunk.len().min(room);
                append_capped(&mut lock(&self.stderr), &chunk[..cut]);
                *mirrored += cut;
            }
        }
        append_capped(&mut lock(&self.stdout), chunk);
        self.tee(OutputStream::Stdout, chunk);
    }

    /// Legt die Herrscherseite des Pseudoterminals ab; einmal je Start.
    pub(crate) fn set_pty(&self, master: OwnedFd) {
        let _ = self.pty.set(master);
    }

    /// Schließt die Tür zu weiteren Shells, wenn es eine gibt (HUM-323).
    pub(crate) fn close_shells(&self) {
        if let Some(door) = self.shells.get() {
            door.close();
        }
    }

    /// Legt die Tür zu weiteren Shells ab; einmal je Start (HUM-299).
    pub(crate) fn set_shells(&self, door: Arc<crate::shell::ShellDoor>) {
        let _ = self.shells.set(door);
    }

    /// Der Exit-Code des Agenten, wenn der Strom ihn meldete (HUM-443).
    pub(crate) fn streamed_agent_exit(&self) -> Option<i32> {
        self.stream().and_then(|door| door.agent_exit())
    }

    /// Die Tür, wenn sie der Strom ist, der auch das Terminal des Agenten
    /// trägt (HUM-443).
    fn stream(&self) -> Option<&Arc<crate::shell::ShellDoor>> {
        self.shells.get().filter(|door| door.is_stream())
    }

    /// Schickt ein Stück an den Zuhörer, falls einer da ist.
    ///
    /// Ungekürzt, anders als der Puffer: Wer mitliest, schreibt weiter, und
    /// [`CAPTURE_MAX_BYTES`] begrenzt nur, was der Daemon aufhebt. Ein
    /// abgebrochener Kanal wird stillschweigend fallen gelassen — der Leser
    /// dieses Threads darf nie an einem Empfänger hängen bleiben.
    fn tee(&self, stream: OutputStream, chunk: &[u8]) {
        let sink = lock(&self.sink);
        if let Some(sink) = sink.as_ref() {
            let _ = sink.send(OutputChunk {
                stream,
                bytes: chunk.to_vec(),
            });
        }
    }

    pub(crate) fn set_sink(&self, sink: OutputSink) {
        *lock(&self.sink) = Some(sink);
    }

    /// Lässt den Zuhörer los, damit sein Kanal endet.
    ///
    /// Wird gerufen, wenn die Leser eingesammelt sind: Ab dann kommt nichts
    /// mehr, und wer auf das Ende des Kanals wartet, soll es sehen.
    pub(crate) fn clear_sink(&self) {
        *lock(&self.sink) = None;
    }

    pub(crate) fn add_reader(&self, reader: JoinHandle<()>) {
        lock(&self.readers).push(reader);
    }

    pub(crate) fn set_capturing(&self) {
        *lock(&self.capturing) = true;
    }

    /// Sammelt den gestarteten Prozess mit `wait` ein und vermerkt es.
    ///
    /// `exited` sagt, ob schon feststeht, dass der Prozess beendet ist
    /// ([`wait_until_exited`]): Dann kehrt `wait` sofort zurück, und das
    /// Schloss liegt darüber, sodass kein Signal zwischen dem Einsammeln und
    /// dem Vermerk an die Nummer geht. Steht es nicht fest, wartet `wait`
    /// ohne das Schloss, damit ein Signal nicht auf das Ende warten muss;
    /// das Fenster bis zum Vermerk ist dann das alte.
    pub(crate) fn reap<T>(&self, exited: bool, wait: impl FnOnce() -> T) -> T {
        if exited {
            let mut reaped = lock(&self.reaped);
            let out = wait();
            *reaped = true;
            out
        } else {
            let out = wait();
            *lock(&self.reaped) = true;
            out
        }
    }

    /// Schickt `signal` an `pid`, solange der Prozess nicht eingesammelt ist;
    /// `false`, wenn er es schon ist und nichts hinausging.
    fn signal_unreaped(&self, pid: u32, signal: Signal) -> bool {
        let reaped = lock(&self.reaped);
        if *reaped {
            return false;
        }
        // ESRCH heißt: schon weg, und ein anderer Fehler ist bei einem eigenen
        // Kind nicht möglich (EPERM bräuchte eine fremde UID).
        if let Some(pid) = Pid::from_raw(i32::try_from(pid).unwrap_or(0)) {
            let _ = kill_process(pid, signal);
        }
        drop(reaped);
        true
    }

    /// Wartet, bis der Exit-Status da ist, höchstens `timeout`.
    pub(crate) fn wait_exit(&self, timeout: Option<Duration>) -> Option<ExitStatus> {
        let deadline = timeout.map(|t| Instant::now() + t);
        let mut exit = lock(&self.exit);
        loop {
            if let Some(status) = *exit {
                return Some(status);
            }
            match deadline {
                None => {
                    exit = self
                        .exited
                        .wait(exit)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                Some(deadline) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return None;
                    }
                    exit = self
                        .exited
                        .wait_timeout(exit, deadline - now)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            }
        }
    }

    /// Wartet, bis `done` auf dem Bericht wahr ist, die Pipe zu ist, die
    /// Sandbox beendet ist oder `timeout` um ist; liefert den Stand.
    pub(crate) fn wait_report(
        &self,
        timeout: Duration,
        done: impl Fn(&ReportSnapshot) -> bool,
    ) -> ReportSnapshot {
        let deadline = Instant::now() + timeout;
        let mut report = lock(&self.report);
        loop {
            if done(&report) || report.closed || lock(&self.exit).is_some() {
                return report.clone();
            }
            let now = Instant::now();
            if now >= deadline {
                return report.clone();
            }
            // Ein kurzes Intervall, damit auch das Ende der Sandbox das Warten
            // beendet, obwohl es über eine andere Bedingungsvariable kommt.
            let slice = (deadline - now).min(Duration::from_millis(50));
            report = self
                .report_changed
                .wait_timeout(report, slice)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Wartet, bis die Status-Pipe zu ist oder der Exit-Code gemeldet wurde,
    /// höchstens `timeout`. Das Ende der Sandbox beendet das Warten nicht:
    /// genau dann liest der Status-Leser noch die letzte Zeile.
    pub(crate) fn wait_status_settled(&self, timeout: Duration) -> StatusSnapshot {
        let deadline = Instant::now() + timeout;
        let mut status = lock(&self.status);
        loop {
            if status.closed || status.exit_code.is_some() {
                return status.clone();
            }
            let now = Instant::now();
            if now >= deadline {
                return status.clone();
            }
            status = self
                .status_changed
                .wait_timeout(status, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub(crate) fn join_readers(&self) {
        let readers: Vec<JoinHandle<()>> = std::mem::take(&mut *lock(&self.readers));
        for reader in readers {
            let _ = reader.join();
        }
    }

    pub(crate) fn stderr_excerpt(&self) -> String {
        let stderr = lock(&self.stderr);
        let cut = stderr.len().min(STDERR_EXCERPT_BYTES);
        String::from_utf8_lossy(&stderr[..cut]).trim().to_owned()
    }

    /// Der Befund zu einem beendeten `bwrap`, siehe Modulbeschreibung.
    ///
    /// Wartet zuvor bis [`STATUS_DRAIN`] auf die letzte Zeile der Status-Pipe
    /// und sammelt die Leser der Ausgabe ein, damit die Fehlerausgabe im
    /// Befund vollständig ist.
    pub(crate) fn verdict(&self, status: ExitStatus) -> Result<ExitStatus, Diagnostic> {
        let Some(code) = status.code() else {
            // Ein Signal: `kill`, oder der Daemon hat aufgeräumt. Kein
            // Startfehler.
            return Ok(status);
        };
        let reported = self.wait_status_settled(STATUS_DRAIN);
        if reported.exit_code.is_some() {
            return Ok(status);
        }
        let by_report = *lock(&self.start_by_report);
        if by_report && !lock(&self.report).checks.is_empty() {
            return Ok(status);
        }
        // Ohne Deskriptoren schrieb der Shim keinen Bericht; der Grund steht
        // dann hier, nicht in der Ausgabe der Engine (HUM-434).
        if let Some(diagnostic) = self.handover_failure() {
            return Err(diagnostic);
        }
        self.join_readers();
        let stderr = self.stderr_excerpt();
        if is_userns_failure(&stderr) {
            return Err(userns_diagnostic(&stderr));
        }
        let mut why = if by_report {
            format!(
                "the container engine exited with code {code} before the shim in the sandbox \
                 reported a single check, so the command never started"
            )
        } else {
            format!("bwrap exited with code {code} before starting the command in the sandbox")
        };
        if stderr.is_empty() {
            if !*lock(&self.capturing) {
                why.push_str("; its message went to the inherited stderr");
            }
        } else {
            why.push_str(": ");
            why.push_str(&stderr);
        }
        Err(Diagnostic::builder(SANDBOX_012, Severity::Blocking)
            .why(why)
            .build())
    }
}

/// Der Befund, wenn das Terminal einer Sandbox nicht mehr antwortet.
fn terminal_gone(why: &str) -> Diagnostic {
    Diagnostic::builder(TERM_002, Severity::Error)
        .why(why.to_owned())
        .build()
}

fn append_capped(buffer: &mut Vec<u8>, chunk: &[u8]) {
    let room = CAPTURE_MAX_BYTES.saturating_sub(buffer.len());
    buffer.extend_from_slice(&chunk[..chunk.len().min(room)]);
}

/// Eine gestartete Sandbox.
#[derive(Debug, Clone)]
pub struct SandboxHandle {
    /// Die Id dieser Sandbox.
    pub id: SandboxId,
    /// Die PID des Prozesses, den Humanitl gestartet hat, auf dem Host
    /// (unter Linux `bwrap`, unter macOS `sandbox-exec`).
    pub pid: u32,
    /// Die Kommandozeile, nach POSIX zitiert, mit Programm, **roh**: Sie
    /// trägt verborgene Umgebungswerte im Klartext und wird nie ausgegeben.
    /// Wer die Zeile zeigt, nimmt `LaunchPlan::withheld_argv_line` (HUM-450).
    pub argv_display: String,
    /// Die Startzeit des Prozesses, wie `/proc/<pid>/stat` sie beim Start
    /// gemeldet hat (Feld 22, in Ticks seit dem Systemstart).
    ///
    /// Sie ist der Ausweis der PID: Eine Nummer wird nach einem vollen Umlauf
    /// des Zählers neu vergeben, und dann trägt sie einen fremden Prozess mit
    /// einer anderen Startzeit. `None`, wenn sie sich nicht lesen ließ; dann
    /// gilt die Auskunft ohne diesen Ausweis.
    started_at_ticks: Option<u64>,
    /// Wie diese Sandbox beendet wird; aus dem Plan.
    teardown: Teardown,
    /// Wie lange die Isolationsprüfung auf den Bericht des Shims wartet; aus
    /// den Optionen des Starts (HUM-428). Sie hängt am Handle und nicht am
    /// Backend, damit jede Prüfung dieser Sandbox unter den Bedingungen ihres
    /// Starts läuft.
    report_timeout: Duration,
    shared: Arc<Shared>,
}

impl SandboxHandle {
    /// Merkt `dir` vor: Es verschwindet mit der Sandbox, auch wenn niemand mehr
    /// ein Handle hält.
    pub fn remove_at_exit(&self, dir: PathBuf) {
        self.shared.remove_at_exit(dir);
    }

    /// Runs `hook` once when the sandbox ends, before the directories of
    /// [`SandboxHandle::remove_at_exit`] go (HUM-520: the last look at the
    /// credential file in the depot copy). After the end it runs at once.
    pub fn before_cleanup(&self, hook: Box<dyn FnOnce() + Send>) {
        let mut cleanup = lock(&self.shared.before_cleanup);
        if cleanup.done {
            drop(cleanup);
            hook();
        } else {
            cleanup.hooks.push(hook);
        }
    }

    /// Keeps `fd` open until the sandbox ends (HUM-518: the reservation of
    /// an agent depot); after the end it is closed at once.
    pub fn hold_until_exit(&self, fd: std::os::fd::OwnedFd) {
        lock(&self.shared.held).push(fd);
        self.shared.release_held_if_settled();
    }

    pub(crate) fn new(id: SandboxId, pid: u32, argv_display: String, shared: Arc<Shared>) -> Self {
        Self {
            id,
            pid,
            argv_display,
            // Jetzt gelesen und nicht später: Der Prozess läuft gerade, und
            // später ist die Nummer vielleicht nicht mehr seine.
            started_at_ticks: read_start_ticks(pid),
            teardown: Teardown::Process,
            report_timeout: REPORT_TIMEOUT,
            shared,
        }
    }

    /// Setzt, was der Plan über das Beenden und die Frist des Berichts sagt.
    pub(crate) fn with_launch(mut self, teardown: Teardown, report_timeout: Duration) -> Self {
        if let Teardown::Container(stop) = &teardown {
            self.shared.arm_removal(stop.clone());
        }
        self.teardown = teardown;
        self.report_timeout = report_timeout;
        self
    }

    /// Wie lange [`crate::SandboxBackend::isolation_check`] für diese Sandbox
    /// auf den Bericht des Shims wartet
    /// ([`crate::LaunchOptions::report_timeout`]).
    #[must_use]
    pub const fn report_timeout(&self) -> Duration {
        self.report_timeout
    }

    /// Wartet auf das Ende der Sandbox und liefert den Status von `bwrap`,
    /// der der des Befehls in der Sandbox ist (Signal: 128 + Nummer).
    ///
    /// # Errors
    ///
    /// `SANDBOX_012`, wenn `bwrap` endete, ohne den Befehl je gestartet zu
    /// haben (mit seiner Fehlerausgabe, wenn sie gesammelt wurde), oder
    /// `SANDBOX_003`, wenn diese Fehlerausgabe von Nutzer-Namensräumen
    /// spricht. Siehe Modulbeschreibung.
    pub fn wait(&self) -> Result<ExitStatus, Diagnostic> {
        // `wait_exit(None)` kehrt erst mit einem Status zurück.
        let status = self.shared.wait_exit(None).unwrap_or_default();
        let verdict = self.shared.verdict(status);
        self.shared.join_readers();
        verdict
    }

    /// Wie [`SandboxHandle::wait`], aber höchstens `timeout` lang; `None`,
    /// wenn die Sandbox danach noch läuft.
    #[must_use]
    pub fn wait_timeout(&self, timeout: Duration) -> Option<Result<ExitStatus, Diagnostic>> {
        let status = self.shared.wait_exit(Some(timeout))?;
        let verdict = self.shared.verdict(status);
        self.shared.join_readers();
        Some(verdict)
    }

    /// Der Status, wenn die Sandbox schon beendet ist, ohne Befund.
    #[must_use]
    pub fn try_wait(&self) -> Option<ExitStatus> {
        self.shared.wait_exit(Some(Duration::ZERO))
    }

    /// Beendet die Sandbox: `SIGTERM`, nach [`KILL_GRACE`] `SIGKILL`.
    ///
    /// Kehrt zurück, wenn der Prozess weg ist, und sagt, was es dazu gebraucht
    /// hat. `bwrap` reicht `SIGTERM` nicht an das Kind durch, aber mit
    /// `--die-with-parent` endet mit `bwrap` der ganze PID-Namensraum;
    /// `SIGKILL` an `bwrap` beendet deshalb auch den Agenten.
    ///
    /// Der Rückgabewert darf ignoriert werden: Wer nur beenden will, ruft
    /// weiter `handle.kill();`. Ein `#[must_use]` zwänge jede dieser Stellen
    /// zu einem `let _`, ohne dass dort jemand die Auskunft braucht.
    #[allow(clippy::must_use_candidate)]
    pub fn kill(&self) -> Termination {
        self.terminate(KILL_GRACE)
    }

    /// Bittet den Agenten mit `SIGINT`, selbst aufzuhören, und wartet
    /// höchstens `grace` auf das Ende der Sandbox.
    ///
    /// Gibt `true` zurück, wenn die Sandbox in der Frist beendet ist; sonst
    /// `false`, und der Aufrufer eskaliert mit [`SandboxHandle::kill`].
    ///
    /// Das Signal geht an die Prozessgruppe des Sandbox-Init, nicht an
    /// `bwrap`. Das hat zwei Gründe, und beide sind gemessen:
    ///
    /// - `bwrap` selbst hat für `SIGINT` keinen Handler. Ein `SIGINT` an den
    ///   `bwrap`-Prozess beendet ihn sofort, und mit `--die-with-parent`
    ///   bekommt der Namensraum darunter ein `SIGKILL`. Der Agent käme nie
    ///   dazu, aufzuräumen.
    /// - Das Init des PID-Namensraums ist der Shim (`--as-pid-1`, HUM-203;
    ///   [`SandboxHandle::child_pid`]). Er ignoriert `SIGINT`, und ein Signal
    ///   ohne Handler an ein Namensraum-Init verwirft der Kernel ohnehin. Das
    ///   Init trägt aber wegen `--new-session` die Sitzung und die
    ///   Prozessgruppe der Sandbox, und der Agent hängt darin.
    ///   `kill(-child_pid, SIGINT)` erreicht deshalb genau den Agenten, ohne
    ///   dass der Shim es weiterreichen muss.
    ///
    /// An einem Pseudoterminal des Daemons kommt seit HUM-280 ein dritter
    /// Grund dazu: Der erste Prozess der Sitzung hat dort eine eigene Sitzung
    /// mit dem Terminal als steuerndem Terminal (`--controlling-terminal`) und
    /// liegt nicht mehr in der Gruppe des Init. Das Signal geht deshalb auch an
    /// die Vordergrundgruppe dieses Terminals (`tcgetpgrp` auf der
    /// Herrscherseite), also an das, was dort gerade läuft: den Agenten, oder
    /// das Programm, das eine Shell im Vordergrund hat. Diese Gruppe liegt
    /// immer in der Sitzung des Terminals und damit in der Sandbox.
    ///
    /// Die eigene Prozessgruppe ist nie betroffen: das Sandbox-Init hat mit
    /// `setsid` eine eigene aufgemacht. Kennt das Handle die PID des Init noch
    /// nicht, ist nichts zu unterbrechen, und der Aufrufer eskaliert.
    #[must_use]
    pub fn interrupt(&self, grace: Duration) -> bool {
        if self.try_wait().is_some() {
            return true;
        }
        // Im Strom-Modus unterbricht der Shim selbst (HUM-443): In einer VM
        // erreicht kein Signal des Hosts einen Prozess des Gasts.
        if let Some(door) = self.shared.stream() {
            if door.agent_interrupt().is_err() {
                return false;
            }
            return self.shared.wait_exit(Some(grace)).is_some();
        }
        let Some(child) = self.child_pid() else {
            return false;
        };
        let Some(pid) = Pid::from_raw(i32::try_from(child).unwrap_or(0)) else {
            return false;
        };
        // ESRCH heißt: die Gruppe ist schon weg, und dann ist auch die Sandbox
        // gleich weg; jeder andere Fehler wäre ein Recht, das wir bei einer
        // selbst gestarteten Sandbox haben. In beiden Fällen entscheidet
        // allein, ob der Prozess in der Frist endet.
        // `child_pid` wird von bwrap gereapt, nicht von uns: Zwischen dem Ende
        // des Init und dem Ende von bwrap koennte die Nummer theoretisch neu
        // vergeben sein. Das Fenster ist Millisekunden gross und braucht einen
        // vollen Umlauf des PID-Zaehlers; ein Signal an eine fremde Gruppe waere
        // dann SIGINT an einen Prozess desselben Nutzers, keine Eskalation.
        let to_init = kill_process_group(pid, Signal::INT);
        let to_foreground = self
            .foreground_group()
            .map(|group| kill_process_group(group, Signal::INT));
        if to_init.is_err() && !matches!(to_foreground, Some(Ok(()))) {
            return false;
        }
        self.shared.wait_exit(Some(grace)).is_some()
    }

    /// `SIGKILL` an den gestarteten Prozess, sofort, ohne zu warten und ohne
    /// Befehl an einen Dienstverwalter oder eine Engine.
    ///
    /// Der erste Griff eines Notfalls, der die Ereignisschleife nicht
    /// blockieren darf. Unter bwrap endet mit dem Prozess der ganze
    /// PID-Namensraum (`--die-with-parent`); bei einer Unit oder einem
    /// Container trifft das Signal nur den Client, und das Beenden über das
    /// Backend bleibt [`SandboxHandle::terminate`].
    ///
    /// Nach dem Einsammeln des Prozesses geht kein Signal mehr hinaus: Seine
    /// Nummer könnte dann einem fremden Prozess gehören. Das gilt, solange
    /// `waitid` mit `NOWAIT` das Ende meldet und der Startfaden unter der
    /// Sperre einsammelt. Scheitert `waitid`, sammelt der Rückfall ohne die
    /// Sperre ein, und zwischen dem Einsammeln und dem Merker bleibt das
    /// alte, schmale Fenster.
    pub fn kill_now(&self) {
        self.signal(Signal::KILL);
    }

    /// Wie [`SandboxHandle::kill`], mit eigener Frist zwischen den Signalen.
    ///
    /// Die Frist ist der Punkt: Ein Agent, der `SIGTERM` selbst abfängt — ein
    /// Vollbild-TUI tut das —, hält den Abschied sonst für immer auf. Nach
    /// `grace` folgt deshalb `SIGKILL`, und der Rückgabewert sagt, welcher der
    /// beiden Wege es war (HUM-142). Die obere Schranke ist
    /// `grace` + [`KILL_GRACE`].
    ///
    /// Der Rückgabewert darf ignoriert werden, wie bei [`SandboxHandle::kill`];
    /// er ist die Messung für den, der sie nennen muss.
    #[allow(clippy::must_use_candidate)]
    pub fn terminate(&self, grace: Duration) -> Termination {
        // Zuerst der Anspruch, dann die Signale (HUM-452): Endet der Client
        // durch diesen Stopp, entfernt sein Ende den Container nicht noch
        // einmal. Hat ein ungeplantes Ende ihn schon übernommen, ist der
        // Client weg, und hier bleibt nichts zu tun.
        if !self.shared.claim_removal_for_stop() {
            return self.terminate_process(grace);
        }
        let termination = self.terminate_process(grace);
        // Das Ende des Clients sagt nichts über den Container (HUM-292 P7):
        // Er wird über die Engine beendet und entfernt, gleich wie der Client
        // endete. Einen, den es nicht mehr gibt, nimmt die Engine stumm hin.
        if let Teardown::Container(stop) = &self.teardown {
            match stop.send(Signal::KILL) {
                Some(warning) => lock(&self.shared.teardown_warnings).push(warning),
                None => self.shared.finish_stop(),
            }
        }
        termination
    }

    /// Wartet, bis ein Container, dessen Client ohne Stopp endete, über die
    /// Engine entfernt ist (HUM-452), höchstens 40 Sekunden; `false`, wenn
    /// das Entfernen danach noch läuft. Ein Scheitern steht danach in
    /// [`SandboxHandle::take_teardown_warnings`]. Ohne Container kehrt es
    /// sofort zurück.
    #[allow(clippy::must_use_candidate)]
    pub fn wait_teardown(&self) -> bool {
        self.shared.wait_removal(REMOVAL_BOUND)
    }

    /// Was beim Beenden über die Engine schiefging (HUM-433): je Fall ein
    /// `SANDBOX_041` als Warnung, wenn der Container danach womöglich noch
    /// da ist. Leer unter bwrap und Seatbelt. Jede Warnung kommt genau einmal
    /// heraus; wer sie nimmt, meldet sie.
    #[must_use]
    pub fn take_teardown_warnings(&self) -> Vec<Diagnostic> {
        std::mem::take(&mut *lock(&self.shared.teardown_warnings))
    }

    /// [`SandboxHandle::terminate`] für den gestarteten Prozess.
    fn terminate_process(&self, grace: Duration) -> Termination {
        if self.try_wait().is_some() {
            return Termination::AlreadyEnded;
        }
        self.tear_down(Signal::TERM);
        if self.shared.wait_exit(Some(grace)).is_some() {
            return Termination::Term;
        }
        self.tear_down(Signal::KILL);
        // Nach SIGKILL bleibt nur das Einsammeln durch den wartenden Thread.
        if self.shared.wait_exit(Some(KILL_GRACE)).is_some() {
            Termination::Kill
        } else {
            Termination::Stuck
        }
    }

    /// Ein Schritt des Beendens, nach [`Teardown`].
    ///
    /// Ein Container lebt abgekoppelt vom gestarteten Client der Engine
    /// (HUM-292 P7): Das Signal geht deshalb über die Engine an den
    /// Container, und mit `SIGKILL` wird er außerdem entfernt und der Client
    /// selbst beendet, damit der wartende Faden seinen Status bekommt. Dass
    /// der Container auch ohne den Daemon endet, trägt die Lebensleine.
    fn tear_down(&self, signal: Signal) {
        match &self.teardown {
            Teardown::Process => self.signal(signal),
            Teardown::Container(stop) => {
                // Ein gescheitertes Entfernen meldet `terminate`, das danach
                // ohnehin noch einmal fragt.
                let _ = stop.send(signal);
                if signal == Signal::KILL {
                    self.signal(signal);
                }
            }
            // Die Unit endet über den Dienstverwalter; mit ihr endet
            // `systemd-run`. Mit `SIGKILL` geht es auch an `systemd-run`,
            // damit der wartende Faden seinen Status bekommt (HUM-444).
            Teardown::Unit(stop) => {
                stop.send(signal);
                if signal == Signal::KILL {
                    self.signal(signal);
                }
            }
        }
    }

    /// Die Unit der Sitzung, wenn sie als Unit des Dienstverwalters läuft
    /// (Kernel-Stufe, HUM-444).
    #[cfg_attr(
        not(all(target_os = "linux", target_arch = "x86_64")),
        allow(dead_code, reason = "only the kernel level, Linux on x86-64, uses it")
    )]
    pub(crate) const fn unit(&self) -> Option<&crate::launcher::UnitStop> {
        match &self.teardown {
            Teardown::Unit(stop) => Some(stop),
            Teardown::Process | Teardown::Container(_) => None,
        }
    }

    /// Setzt die PID des Init-Prozesses der Sandbox auf dem Host, wenn das
    /// Backend sie nicht über eine Status-Pipe meldet, sondern nach dem
    /// Start erfragt (HUM-433).
    pub(crate) fn set_sandbox_pid(&self, pid: u32) {
        self.shared.set_child_pid(pid);
    }

    fn signal(&self, signal: Signal) {
        // **Nie nach dem Einsammeln.** Der wartende Faden sammelt das Kind
        // ein und setzt den Exit-Status erst danach; dazwischen steht
        // `try_wait` noch auf `None`, während die Nummer schon frei ist. Das
        // Signal geht deshalb nur unter dem Schloss, unter dem der Faden
        // einsammelt ([`Shared::reap`]), und nur, solange er es nicht getan
        // hat. Kann der Faden das Ende nicht vorher ohne Einsammeln abwarten
        // ([`wait_until_exited`] scheitert), bleibt das alte Fenster bis zum
        // Vermerk; dann müsste ein anderer die Nummer nach einem vollen Umlauf
        // des PID-Zählers bekommen haben.
        let _ = self.shared.signal_unreaped(self.pid, signal);
    }

    /// Was der Shim bis jetzt gemeldet hat, ohne zu warten.
    #[must_use]
    pub fn report(&self) -> ReportSnapshot {
        lock(&self.shared.report).clone()
    }

    /// Der ganze Bericht einer beendeten Sandbox: wartet höchstens `timeout`,
    /// bis die Pipe zu ist, damit auch die letzte Zeile gelesen ist.
    ///
    /// Für die Frage, ob der Shim ein gescheitertes `exec` gemeldet hat
    /// ([`ReportSnapshot::exec_failed`]); die Zeile kommt nach allen `CHECK`,
    /// und wer nur bis zu den fünf Namen wartet, sieht sie nicht.
    #[must_use]
    pub fn report_after_exit(&self, timeout: Duration) -> ReportSnapshot {
        self.shared.wait_report_closed(timeout)
    }

    /// Wartet, bis der Bericht vollständig ist ([`ReportSnapshot::is_complete`]),
    /// die Pipe zu ist, die Sandbox beendet ist oder `timeout` um ist.
    #[must_use]
    pub fn wait_for_report(&self, timeout: Duration) -> ReportSnapshot {
        self.shared
            .wait_report(timeout, ReportSnapshot::is_complete)
    }

    /// Wartet auf einen neueren Stand der Verweigerungen als `after`
    /// ([`Refusals::generation`]), höchstens `timeout` (HUM-138).
    ///
    /// Endet auch, wenn die Pipe des Berichts zu ist: Dann kommt nichts mehr,
    /// und der Stand ist der letzte. Das Ende der Sandbox allein beendet das
    /// Warten nicht — die letzten Zeilen schreibt der Shim erst, wenn der Agent
    /// gegangen ist, und der Leser ist ihnen dann womöglich noch hinterher.
    /// Zurück kommt der Stand und ob die Pipe zu ist.
    #[must_use]
    pub fn wait_refusals(&self, after: u64, timeout: Duration) -> (Refusals, bool) {
        self.shared.wait_refusals(after, timeout)
    }

    /// Was `bwrap` über seine Status-Pipe gemeldet hat.
    #[must_use]
    pub fn status(&self) -> StatusSnapshot {
        lock(&self.shared.status).clone()
    }

    /// Ob der Prozess der Sandbox auf dem Wirt noch läuft.
    ///
    /// `None`, wenn sich das nicht sagen lässt (kein `/proc`). Ein Zombie
    /// zählt als beendet: Er hat kein Programm mehr, nur noch einen Eintrag,
    /// den sein Elternprozess abholt.
    ///
    /// Gefragt wird das nach [`Termination::Stuck`], und nur dort: Ein
    /// fehlender Exit-Status heißt nicht, dass der Prozess lebt (siehe
    /// [`Termination::Stuck`]), und eine Meldung darüber, dass ein Prozess
    /// stehen geblieben sei, darf nicht auf einer Vermutung stehen.
    #[must_use]
    pub fn process_alive(&self) -> Option<bool> {
        #[cfg(target_os = "linux")]
        {
            match std::fs::read_to_string(format!("/proc/{}/stat", self.pid)) {
                Ok(stat) => alive_from_stat(&stat, self.started_at_ticks),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
                Err(_) => None,
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            // Dieselben zwei Fragen wie in `alive_from_stat`: derselbe
            // Prozess, und läuft er (HUM-312).
            match ps_state(self.pid) {
                Ok(None) => Some(false),
                Ok(Some((_, start)))
                    if self
                        .started_at_ticks
                        .is_some_and(|expected| expected != start) =>
                {
                    Some(false)
                }
                Ok(Some((state, _))) => Some(!state.starts_with('Z')),
                Err(_) => None,
            }
        }
    }

    /// Die PID des Init-Prozesses der Sandbox auf dem Host, sobald `bwrap`
    /// sie gemeldet hat.
    #[must_use]
    pub fn child_pid(&self) -> Option<u32> {
        lock(&self.shared.status).child_pid
    }

    /// Die Herrscherseite des Pseudoterminals, wenn die Sandbox an einem läuft.
    ///
    /// `None` in jedem anderen [`crate::StdioMode`]. Der Deskriptor gehört dem
    /// Handle; wer ihn braucht, leiht ihn sich oder verdoppelt ihn. Gelesen
    /// wird er bereits vom Leser dieser Crate — ein zweiter Leser bekäme
    /// zufällige Hälften des Stroms —, geschrieben wird über
    /// [`SandboxHandle::write_input`].
    #[must_use]
    pub fn pty_master(&self) -> Option<&OwnedFd> {
        self.shared.pty.get()
    }

    /// Ob das Terminal dieser Sandbox über den Steuerkanal als Strom reist
    /// (HUM-443); dann gibt es keine Herrscherseite beim Daemon, und
    /// [`SandboxHandle::write_input`], [`SandboxHandle::resize`] und
    /// [`SandboxHandle::interrupt`] gehen als Rahmen an den Shim.
    #[must_use]
    pub fn terminal_streamed(&self) -> bool {
        self.shared.stream().is_some()
    }

    /// Wann der Shim zuletzt über den Strom ein Lebenszeichen gab (HUM-443);
    /// `None` ohne Strom oder vor dem ersten.
    #[must_use]
    pub fn last_heartbeat(&self) -> Option<Instant> {
        self.shared.stream().and_then(|door| door.last_heartbeat())
    }

    /// Öffnet eine weitere Shell in dieser Sandbox (HUM-299), neben dem
    /// Agenten und mit einem eigenen Pseudoterminal der Größe `cols` mal
    /// `rows`. Der Shim startet sie von innen; sie trägt dieselben Grenzen
    /// wie der Agent (`docs/SECURITY.md`).
    ///
    /// Blockiert, bis die Sandbox antwortet, höchstens wenige Sekunden.
    ///
    /// # Errors
    ///
    /// `TERM_002`, wenn diese Sandbox keine Tür hat (sie lief
    /// nicht am Pseudoterminal des Daemons), wenn sie beendet ist, wenn schon
    /// [`crate::MAX_SHELLS`] Shells offen sind oder wenn der Shim ablehnt.
    pub fn open_shell(
        &self,
        command: &[String],
        cols: u16,
        rows: u16,
    ) -> Result<crate::shell::Shell, Diagnostic> {
        let Some(door) = self.shared.shells.get() else {
            return Err(Diagnostic::builder(TERM_002, Severity::Error)
                .why(format!(
                    "cannot open another shell in sandbox {}: it was not started at the \
                     background service's terminal, so it has no door for further shells",
                    self.id
                ))
                .build());
        };
        if self.try_wait().is_some() {
            return Err(Diagnostic::builder(TERM_002, Severity::Error)
                .why(format!(
                    "cannot open another shell in sandbox {}: it has ended",
                    self.id
                ))
                .build());
        }
        door.open(command, cols, rows)
    }

    /// Wie viele weitere Shells dieser Sandbox gegen die Grenze zählen.
    #[must_use]
    pub fn open_shells(&self) -> usize {
        self.shared.shells.get().map_or(0, |door| door.live())
    }

    /// Schreibt Bytes in die Eingabe des Agenten.
    ///
    /// Das ist die Tastatur des Menschen, nicht mehr: Der Agent liest sie als
    /// Terminaleingabe. `Ctrl+C` geht als Byte `0x03` in das Terminal; die
    /// Zeilendisziplin macht daraus `SIGINT` an die Vordergrundgruppe, weil der
    /// erste Prozess der Sitzung dieses Terminal seit HUM-280 als steuerndes
    /// Terminal trägt. Ein Programm im Rohmodus liest es als Byte. Das
    /// Terminal des Nutzers ist es nie (`docs/THREAT-MODEL.md`, Absatz zu
    /// `TIOCSTI`).
    ///
    /// Der Aufruf blockiert, wenn der Agent nicht liest und der Puffer des
    /// Terminals voll ist. Er gehört deshalb auf einen Faden, der blockieren
    /// darf.
    ///
    /// # Errors
    ///
    /// `TERM_002`, wenn diese Sandbox kein Pseudoterminal hat oder das
    /// Schreiben fehlschlägt — beendet der Agent sich, während der Mensch
    /// tippt, ist das `EIO`.
    pub fn write_input(&self, bytes: &[u8]) -> Result<(), Diagnostic> {
        if let Some(door) = self.shared.stream() {
            return door.agent_input(bytes).map_err(|err| {
                terminal_gone(&format!(
                    "cannot write to the terminal of the sandbox: {err}"
                ))
            });
        }
        let master = self.pty_or_refuse("write to the terminal of")?;
        let mut rest = bytes;
        while !rest.is_empty() {
            match rustix::io::write(master.as_fd(), rest) {
                Ok(0) => {
                    return Err(terminal_gone("the terminal accepted no more input"));
                }
                Ok(written) => rest = &rest[written.min(rest.len())..],
                Err(rustix::io::Errno::INTR) => {}
                Err(err) => {
                    return Err(terminal_gone(&format!(
                        "cannot write to the terminal of the sandbox: {err}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Setzt die Geometrie des Terminals und sagt dem Agenten Bescheid.
    ///
    /// Zwei Schritte, und der zweite ist nicht selbstverständlich:
    /// `tcsetwinsize` trägt die neue Größe ein, aber der Kernel schickt das
    /// `SIGWINCH` nur an die Vordergrund-Prozessgruppe des *steuernden*
    /// Terminals. Seit HUM-280 hat die Sitzung eines an einem Pseudoterminal
    /// des Daemons; ohne `--controlling-terminal` hätte sie keines, und ohne
    /// das Signal fragt kein Vollbild-TUI die neue Größe ab. Das Signal geht
    /// deshalb zusätzlich an die Prozessgruppe des Sandbox-Init, genau wie bei
    /// [`SandboxHandle::interrupt`] und aus demselben Grund: Ein Signal an die
    /// `bwrap`-PID allein wäre eines an das Init des PID-Namensraums, und das
    /// verwirft der Kernel.
    ///
    /// # Errors
    ///
    /// `TERM_002`, wenn diese Sandbox kein Pseudoterminal hat oder der Kernel
    /// die Größe nicht annimmt. Ein Signal, das niemanden mehr erreicht, ist
    /// kein Fehler: Die Größe steht dann trotzdem, und der nächste Prozess
    /// liest sie.
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), Diagnostic> {
        // Im Strom-Modus setzt der Shim die Größe; sein Kernel schickt das
        // `SIGWINCH` an die Vordergrundgruppe (HUM-443). Der Aufruf legt sie
        // nur ab und wartet nie auf den Strom: Er kommt aus asynchronem Code
        // des Daemons (HUM-499).
        if let Some(door) = self.shared.stream() {
            return door.agent_size(cols, rows).map_err(|err| {
                terminal_gone(&format!(
                    "cannot set the terminal of the sandbox to {cols}x{rows}: {err}"
                ))
            });
        }
        let master = self.pty_or_refuse("resize the terminal of")?;
        let size = Winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        tcsetwinsize(master.as_fd(), size).map_err(|err| {
            terminal_gone(&format!(
                "cannot set the terminal of the sandbox to {cols}x{rows}: {err}"
            ))
        })?;
        if let Some(pid) = self
            .child_pid()
            .and_then(|child| i32::try_from(child).ok())
            .and_then(Pid::from_raw)
        {
            let _ = kill_process_group(pid, Signal::WINCH);
        }
        Ok(())
    }

    /// Die Vordergrundgruppe des Pseudoterminals, wenn die Sandbox eines hat
    /// und ein Prozess darin es als steuerndes Terminal trägt (HUM-280).
    ///
    /// Die Nummer kommt aus dem PID-Namensraum des Daemons; der Kernel
    /// übersetzt sie. Ohne steuerndes Terminal gibt es keine Gruppe.
    fn foreground_group(&self) -> Option<Pid> {
        rustix::termios::tcgetpgrp(self.pty_master()?).ok()
    }

    /// Das Terminal dieser Sandbox, oder der Befund, dass sie keines hat.
    fn pty_or_refuse(&self, what: &str) -> Result<&OwnedFd, Diagnostic> {
        self.pty_master().ok_or_else(|| {
            Diagnostic::builder(TERM_002, Severity::Error)
                .why(format!(
                    "cannot {what} sandbox {}: it runs without a terminal",
                    self.id
                ))
                .build()
        })
    }

    /// Die gesammelte Ausgabe, wenn die Sandbox mit
    /// [`crate::StdioMode::Capture`] lief und beendet ist; sonst `None`.
    #[must_use]
    pub fn output(&self) -> Option<CapturedOutput> {
        if !*lock(&self.shared.capturing) {
            return None;
        }
        self.try_wait()?;
        self.shared.join_readers();
        Some(CapturedOutput {
            stdout: lock(&self.shared.stdout).clone(),
            stderr: lock(&self.shared.stderr).clone(),
        })
    }
}

/// Wartet, bis das Kind `pid` beendet ist, ohne es einzusammeln
/// (`waitid` mit `WNOWAIT`); `true`, wenn das feststeht.
///
/// Danach hält der Zombie seine Nummer, bis [`Shared::reap`] ihn unter dem
/// Schloss einsammelt, gegen das jedes Signal prüft. `false` nach einem
/// anderen Fehler als `EINTR`; der Aufrufer sammelt dann ohne diese Zusage ein.
pub(crate) fn wait_until_exited(pid: u32) -> bool {
    use rustix::process::{WaitId, WaitIdOptions, waitid};

    let Some(pid) = Pid::from_raw(i32::try_from(pid).unwrap_or(0)) else {
        return false;
    };
    loop {
        match waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
        ) {
            Ok(_) => return true,
            Err(rustix::io::Errno::INTR) => {}
            Err(_) => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;
    use std::sync::Arc;
    use std::time::Duration;

    use humanitl_core::ids::SandboxId;

    use super::{
        CAPTURE_MAX_BYTES, PTY_MIRROR_BYTES, ReportSnapshot, SandboxHandle, Shared, Termination,
        alive_from_stat, start_ticks_of,
    };
    use crate::bridge_env::ShimCheck;

    fn check(name: &str, ok: bool) -> ShimCheck {
        ShimCheck {
            name: name.to_owned(),
            ok,
            evidence: String::new(),
        }
    }

    #[test]
    fn a_report_is_complete_when_every_name_arrived() {
        let mut report = ReportSnapshot::default();
        assert!(!report.is_complete());
        for name in [
            "bridge_listening",
            "single_socket",
            "seccomp_applied",
            "families",
        ] {
            report.checks.push(check(name, true));
        }
        assert!(!report.is_complete());
        report.checks.push(check("no_interfaces", false));
        assert!(report.is_complete());
        assert_eq!(report.get("no_interfaces").map(|c| c.ok), Some(false));
        assert!(report.get("nothing").is_none());
    }

    #[test]
    fn waiting_for_the_report_ends_on_completion_or_timeout() {
        let shared = Arc::new(Shared::default());
        let handle = SandboxHandle::new(SandboxId::nil(), 0, String::new(), Arc::clone(&shared));
        let early = handle.wait_for_report(Duration::from_millis(60));
        assert!(early.checks.is_empty() && !early.closed);

        for name in [
            "bridge_listening",
            "single_socket",
            "seccomp_applied",
            "families",
            "no_interfaces",
        ] {
            shared.push_check(check(name, true));
        }
        shared.push_other_line();
        let full = handle.wait_for_report(Duration::from_secs(5));
        assert!(full.is_complete());
        assert_eq!(full.other_lines, 1);

        shared.close_report();
        assert!(handle.report().closed);
    }

    /// Ohne die PID des Sandbox-Init gibt es keine Prozessgruppe, an die die
    /// Bitte gehen könnte; dann eskaliert der Aufrufer.
    #[test]
    fn an_interrupt_without_a_known_init_pid_leaves_the_escalation_to_the_caller() {
        let shared = Arc::new(Shared::default());
        let handle = SandboxHandle::new(SandboxId::nil(), 0, String::new(), Arc::clone(&shared));
        assert!(handle.child_pid().is_none());
        assert!(!handle.interrupt(Duration::from_millis(50)));
    }

    /// Eine Sandbox, die schon beendet ist, ist nichts mehr zu unterbrechen.
    #[test]
    fn an_interrupt_after_the_end_is_nothing_to_do() {
        let shared = Arc::new(Shared::default());
        let handle = SandboxHandle::new(SandboxId::nil(), 0, String::new(), Arc::clone(&shared));
        shared.set_exit(ExitStatus::from_raw(0));
        assert!(handle.interrupt(Duration::from_millis(50)));
    }

    #[test]
    fn the_capture_is_capped() {
        let shared = Shared::default();
        shared.append_stdout(&vec![b'x'; CAPTURE_MAX_BYTES - 1]);
        shared.append_stdout(b"abc");
        assert_eq!(super::lock(&shared.stdout).len(), CAPTURE_MAX_BYTES);
        shared.append_stderr(b"bwrap: nope");
        assert_eq!(shared.stderr_excerpt(), "bwrap: nope");
    }

    /// Die Startdiagnostik überlebt das Pseudoterminal.
    ///
    /// Am PTY gibt es keine getrennte Fehlerausgabe: Was `bwrap` beim
    /// Scheitern schreibt, kommt aus derselben Leitung wie die Ausgabe des
    /// Agenten. Ohne die Spiegelung der ersten [`PTY_MIRROR_BYTES`] fände
    /// [`Shared::verdict`] nichts, `is_userns_failure` verlöre seine Quelle,
    /// und aus `SANDBOX_003` mit Behebungsvorschlag würde ein `SANDBOX_012`
    /// ohne Grund.
    #[test]
    fn the_start_diagnostic_survives_the_pty() {
        let exit_1 = ExitStatus::from_raw(1 << 8);

        let shared = Shared::default();
        shared.set_capturing();
        shared.append_pty(b"bwrap: setting up uid map: Permission denied\r\n");
        shared.close_status();
        let err = shared.verdict(exit_1).expect_err("userns");
        assert_eq!(err.code.as_str(), "SANDBOX_003");
        assert!(err.fix.is_some(), "and it still says how to fix it");

        // Ein anderer Startfehler zitiert die Meldung.
        let shared = Shared::default();
        shared.set_capturing();
        shared.append_pty(b"bwrap: Can't find source path /nope: No such file or directory\r\n");
        shared.close_status();
        let err = shared.verdict(exit_1).expect_err("no exit-code line");
        assert_eq!(err.code.as_str(), "SANDBOX_012");
        assert!(err.why.contains("/nope"), "{}", err.why);
        assert!(
            !err.why.contains("inherited stderr"),
            "a terminal is not the inherited stderr: {}",
            err.why
        );
    }

    /// Gespiegelt wird der Anfang, nicht der Strom.
    ///
    /// Sonst zitierte ein Befund irgendwann den Agenten statt `bwrap`, und der
    /// Puffer der Fehlerausgabe trüge dieselben Bytes ein zweites Mal.
    #[test]
    fn the_mirror_stops_after_the_first_bytes() {
        let shared = Shared::default();
        shared.set_capturing();
        shared.append_pty(&vec![b'x'; PTY_MIRROR_BYTES]);
        shared.append_pty(b"the agent writes on");
        assert_eq!(super::lock(&shared.stderr).len(), PTY_MIRROR_BYTES);
        assert_eq!(
            super::lock(&shared.stdout).len(),
            PTY_MIRROR_BYTES + "the agent writes on".len(),
            "the output itself is not cut"
        );
    }

    /// Ein Terminal hat einen Strom, und der Zuhörer bekommt jedes Stück
    /// genau einmal.
    #[test]
    fn the_terminal_has_one_stream_and_no_echo() {
        let shared = Shared::default();
        let (tx, rx) = std::sync::mpsc::channel();
        shared.set_sink(tx);
        shared.append_pty(b"hello");
        shared.clear_sink();
        let chunks: Vec<super::OutputChunk> = rx.iter().collect();
        assert_eq!(chunks.len(), 1, "one chunk, not one per buffer: {chunks:?}");
        assert_eq!(chunks[0].stream, super::OutputStream::Stdout);
        assert_eq!(chunks[0].bytes, b"hello");
    }

    #[test]
    fn output_is_none_without_capture_or_before_the_end() {
        let shared = Arc::new(Shared::default());
        let handle = SandboxHandle::new(SandboxId::nil(), 0, String::new(), Arc::clone(&shared));
        assert!(handle.output().is_none());
        shared.set_capturing();
        assert!(handle.output().is_none(), "not finished yet");
        assert!(handle.try_wait().is_none());
    }

    /// Der Befund hängt an der `exit-code`-Zeile: mit ihr lief der Befehl,
    /// ohne sie ist `bwrap` vorher gescheitert; ein Signal ist nie ein
    /// Startfehler.
    #[test]
    fn the_verdict_reads_the_exit_code_line() {
        let exit_1 = ExitStatus::from_raw(1 << 8);

        // Kein Exit-Code gemeldet, Pipe zu, bwrap endete mit 1: Startfehler
        // mit der gesammelten Fehlerausgabe.
        let shared = Shared::default();
        shared.set_capturing();
        shared.append_stderr(b"bwrap: Can't find source path /nope: No such file or directory\n");
        shared.close_status();
        let err = shared.verdict(exit_1).expect_err("no exit-code line");
        assert_eq!(err.code.as_str(), "SANDBOX_012");
        assert!(
            err.why.contains("before starting the command"),
            "{}",
            err.why
        );
        assert!(err.why.contains("/nope"), "{}", err.why);

        // Dieselbe Lage, aber die Fehlerausgabe ging ans geerbte stderr.
        let shared = Shared::default();
        shared.close_status();
        let err = shared.verdict(exit_1).expect_err("no exit-code line");
        assert!(err.why.contains("inherited stderr"), "{}", err.why);

        // Nutzer-Namensräume: der eigene Code mit dem Befehl zum Beheben.
        let shared = Shared::default();
        shared.set_capturing();
        shared.append_stderr(b"bwrap: setting up uid map: Permission denied\n");
        shared.close_status();
        let err = shared.verdict(exit_1).expect_err("userns");
        assert_eq!(err.code.as_str(), "SANDBOX_003");
        assert!(err.fix.is_some());

        // Exit-Code gemeldet: der Befehl lief und endete mit 1.
        let shared = Shared::default();
        shared.set_exit_code(1);
        shared.close_status();
        assert_eq!(shared.verdict(exit_1).expect("the command ran"), exit_1);

        // Ein Signal, ohne Zeile: kein Startfehler.
        let shared = Shared::default();
        shared.close_status();
        let killed = ExitStatus::from_raw(9);
        assert_eq!(shared.verdict(killed).expect("killed, not failed"), killed);
    }

    /// Ein Kind für diese Tests, der Faden, der es einsammelt, und das
    /// Aufräumen, das auch eine gescheiterte Zusicherung überlebt.
    ///
    /// Dasselbe Gespann wie im Launcher: Ein Faden wartet auf das Kind und
    /// legt den Status in den geteilten Zustand; das Handle sieht nur diesen
    /// Zustand. Ohne den Faden bliebe [`Shared::wait_exit`] für immer stehen,
    /// und der Test prüfte nur seine eigene Frist.
    ///
    /// **Aufgeräumt wird in `Drop` und nicht in der letzten Zeile des Tests.**
    /// Am 2026-09-13 hat eine Mutationsprobe genau hier ein Kind stehen
    /// lassen: Die Zusicherung schlug an, der Test brach vor seiner eigenen
    /// Aufräumzeile ab, und das Kind lief weiter. Es hatte den Deskriptor der
    /// Sperre geerbt, unter der der Testlauf lief, und hielt sie damit für
    /// jeden anderen Lauf auf dieser Maschine.
    struct Deaf {
        pid: u32,
        shared: Arc<Shared>,
        waiter: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for Deaf {
        fn drop(&mut self) {
            if let Some(pid) = rustix::process::Pid::from_raw(i32::try_from(self.pid).unwrap_or(0))
            {
                let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
            }
            if let Some(waiter) = self.waiter.take() {
                let _ = waiter.join();
            }
        }
    }

    /// Ein Kind, das `SIGTERM` abfängt.
    fn stubborn_child() -> Deaf {
        deaf_child("trap '' TERM; while :; do sleep 0.05; done")
    }

    /// Wie [`stubborn_child`], aber mit dem Skript als Argument.
    fn deaf_child(script: &str) -> Deaf {
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("/bin/sh starts");
        let pid = child.id();
        let shared = Arc::new(Shared::default());
        let waiter = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                let status = child.wait().unwrap_or_default();
                shared.set_exit(status);
            })
        };
        Deaf {
            pid,
            shared,
            waiter: Some(waiter),
        }
    }

    /// Wartet, bis das Kind wirklich läuft: `sh` hat den Trap gesetzt, sobald
    /// die Marke da ist.
    fn settle() {
        std::thread::sleep(Duration::from_millis(150));
    }

    /// Ein Agent, der `SIGTERM` abfängt, ist nach der Frist trotzdem beendet
    /// (HUM-142).
    ///
    /// Gemessen an drei Dingen, damit kein Zufall als Erfolg durchgeht: der
    /// gemeldete Weg ist `SIGKILL`, der Status trägt Signal 9, und die Zeit
    /// liegt zwischen der Frist (ohne die Eskalation wäre sie nie zu Ende) und
    /// der Frist plus einer Sekunde.
    #[test]
    fn a_child_that_ignores_sigterm_is_killed_after_the_grace() {
        let child = stubborn_child();
        settle();
        let handle = SandboxHandle::new(
            SandboxId::nil(),
            child.pid,
            String::new(),
            Arc::clone(&child.shared),
        );
        let grace = Duration::from_millis(300);

        let started = std::time::Instant::now();
        let ended = handle.terminate(grace);
        let elapsed = started.elapsed();
        let status = handle.try_wait();

        assert_eq!(
            ended,
            Termination::Kill,
            "SIGTERM is ignored, so only SIGKILL can end it (took {elapsed:?})"
        );
        assert!(ended.escalated(), "{ended} counts as an escalation");
        assert!(ended.ended(), "{ended} means the process is gone");
        assert_eq!(
            status.and_then(|status| status.signal()),
            Some(9),
            "the child is reaped and carries SIGKILL"
        );
        assert!(
            elapsed >= grace,
            "the grace belongs to the agent; it was cut short after {elapsed:?}"
        );
        assert!(
            elapsed < grace + Duration::from_secs(1),
            "after the grace the kill follows at once, not after {elapsed:?}"
        );
    }

    /// Eine Zeile aus `/proc/<pid>/stat`, wie der Kern sie schreibt.
    ///
    /// Der Name in Klammern trägt hier selbst eine Klammer und ein
    /// Leerzeichen: Genau daran scheitert jeder Leser, der von vorn zählt.
    fn stat_line(state: &str, start_ticks: u64) -> String {
        let mut fields = vec!["1".to_owned(); 50];
        fields[0] = "4711".to_owned();
        fields[1] = "(od d) ler)".to_owned();
        fields[2] = state.to_owned();
        fields[21] = start_ticks.to_string();
        format!("{}\n", fields.join(" "))
    }

    /// Die Startzeit ist der Ausweis der PID: Ohne sie hielte der Abschied
    /// einen fremden Prozess für den eigenen (HUM-142).
    ///
    /// Das Fenster ist echt, wenn auch schmal: `Stuck` entsteht genau dann,
    /// wenn der Wirt das Kind schon eingesammelt hat und nur der Status fehlt
    /// — die Nummer ist da bereits frei. Wer sie nach einem vollen Umlauf des
    /// Zählers bekommt, bekäme sonst ein blockierendes `SANDBOX_029` und den
    /// Rat, sich seinen Zustand anzusehen.
    #[test]
    fn a_reused_pid_is_not_our_process() {
        let ours = stat_line("S", 8_800);

        assert_eq!(
            alive_from_stat(&ours, Some(8_800)),
            Some(true),
            "same start time, running: that is our process"
        );
        assert_eq!(
            alive_from_stat(&ours, Some(9_999)),
            Some(false),
            "another start time under the same number is a stranger, so ours is gone"
        );
        assert_eq!(
            alive_from_stat(&ours, None),
            Some(true),
            "without a recorded start time the state alone decides"
        );
        assert_eq!(
            alive_from_stat(&stat_line("Z", 8_800), Some(8_800)),
            Some(false),
            "a zombie has no program any more"
        );
        assert_eq!(
            start_ticks_of(&ours),
            Some(8_800),
            "the start time is read behind the last closing bracket, not from the front"
        );
        assert_eq!(
            alive_from_stat("nonsense", None),
            None,
            "no field, no answer"
        );

        // Eine Zeile, die vor Feld 22 abbricht, sagt nichts über die
        // Identität — und dann sagt auch diese Funktion nichts. Ohne diesen
        // Zweig stünde hier `Some(true)`, also genau die Behauptung, gegen die
        // der Ausweis eingeführt wurde.
        let truncated = "4711 (od d) ler) S 1 1 1 1 1 1 1\n";
        assert_eq!(
            alive_from_stat(truncated, Some(8_800)),
            None,
            "a line that stops before field 22 cannot confirm the identity"
        );
        assert_eq!(
            alive_from_stat(truncated, None),
            Some(true),
            "without a recorded start time there is nothing to confirm"
        );
    }

    /// Die Frage nach dem Prozess beantwortet drei Lagen, und ein Zombie zählt
    /// als beendet (HUM-142).
    ///
    /// Daran hängt die Stufe von `SANDBOX_029`: Ohne diese Frage müsste ein
    /// ausbleibender Exit-Status als überlebender Prozess gelten, und das wäre
    /// eine Behauptung ohne Beleg.
    #[test]
    fn a_zombie_counts_as_ended_and_a_running_child_does_not() {
        let child = stubborn_child();
        settle();
        let handle = SandboxHandle::new(
            SandboxId::nil(),
            child.pid,
            String::new(),
            Arc::clone(&child.shared),
        );
        assert_eq!(handle.process_alive(), Some(true), "the child runs");

        // Ein Kind, das endet und nicht eingesammelt wird, ist ein Zombie: Es
        // steht in `/proc`, aber es läuft nichts mehr.
        let mut short = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("exit 0")
            .spawn()
            .expect("/bin/sh starts");
        let zombie = SandboxHandle::new(
            SandboxId::nil(),
            short.id(),
            String::new(),
            Arc::new(Shared::default()),
        );
        settle();
        assert_eq!(
            zombie.process_alive(),
            Some(false),
            "a zombie has no program any more"
        );
        short.wait().expect("the zombie is reaped");

        // Und eine PID, die es nicht gibt, ist ebenso wenig da. Sie kann in
        // der Zwischenzeit neu vergeben werden; deshalb erst nach dem
        // Einsammeln, und deshalb mit einer Nummer, die der Kern nicht
        // vergibt.
        let gone = SandboxHandle::new(
            SandboxId::nil(),
            0,
            String::new(),
            Arc::new(Shared::default()),
        );
        assert_eq!(gone.process_alive(), Some(false), "pid 0 is no process");
    }

    /// Ein Agent, der auf `SIGTERM` selbst geht, bekommt kein `SIGKILL` — die
    /// Frist gehört ihm, und der Rückgabewert sagt es.
    #[test]
    fn a_child_that_obeys_sigterm_keeps_its_grace() {
        let child = deaf_child("while :; do sleep 0.05; done");
        settle();
        let handle = SandboxHandle::new(
            SandboxId::nil(),
            child.pid,
            String::new(),
            Arc::clone(&child.shared),
        );
        let grace = Duration::from_secs(5);

        let started = std::time::Instant::now();
        let ended = handle.terminate(grace);
        let elapsed = started.elapsed();
        let status = handle.try_wait();

        assert_eq!(ended, Termination::Term, "SIGTERM was enough");
        assert!(!ended.escalated(), "{ended} is no escalation");
        assert_eq!(
            status.and_then(|status| status.signal()),
            Some(15),
            "the child carries SIGTERM, not SIGKILL"
        );
        assert!(
            elapsed < grace,
            "an agent that goes does not spend the grace: {elapsed:?}"
        );

        // Ein zweites Mal ist nichts mehr zu tun, und das ist kein Signal.
        assert_eq!(handle.terminate(grace), Termination::AlreadyEnded);
    }

    /// Eine Attrappe der Engine: Sie schreibt jeden Aufruf nach `calls`, und
    /// `container exists` sagt „da", solange `still-there` liegt. Mit
    /// `client` beendet `kill` diesen Prozess, wie die echte Engine mit dem
    /// Container auch seinen Client beendet.
    #[cfg(target_os = "linux")]
    fn fake_engine(dir: &std::path::Path, client: Option<u32>) -> crate::launcher::ContainerStop {
        let program = dir.join("engine");
        let on_kill = client.map_or_else(String::new, |pid| {
            format!("if [ \"$1\" = kill ]; then kill -9 {pid}; fi\n")
        });
        crate::test_support::write_program(
            &program,
            &format!(
                "#!/bin/sh\necho \"$*\" >> {}\n{on_kill}\
                 if [ \"$1\" = container ]; then test -e {}; exit $?; fi\n",
                dir.join("calls").display(),
                dir.join("still-there").display()
            ),
        );
        crate::launcher::ContainerStop {
            program,
            name: "humanitl-probe".to_owned(),
            env: Vec::new(),
            start: crate::user_unit::ClientStart::Direct,
            unit: None,
        }
    }

    #[cfg(target_os = "linux")]
    fn calls(dir: &std::path::Path) -> String {
        std::fs::read_to_string(dir.join("calls")).unwrap_or_default()
    }

    /// HUM-452: Endet der Client der Engine, ohne dass ein Stopp angefordert
    /// war, geht die Lebensleine zu, und der Daemon entfernt den beendeten
    /// Container selbst: `wait`, dann `rm`, genau einmal. Ein späteres `kill`
    /// entfernt nichts zum zweiten Mal.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_client_ending_without_a_stop_removes_its_container_once() {
        use crate::launcher::Teardown;

        let dir = tempfile::tempdir().unwrap();
        let shared = Arc::new(Shared::default());
        let (lifeline, read) = crate::shim_fds::Lifeline::new().unwrap();
        shared.hold_lifeline(lifeline);
        let handle = SandboxHandle::new(
            SandboxId::new(),
            u32::MAX,
            String::new(),
            Arc::clone(&shared),
        )
        .with_launch(
            Teardown::Container(fake_engine(dir.path(), None)),
            Duration::from_secs(1),
        );
        assert!(calls(dir.path()).is_empty(), "nothing before the end");

        // Der Client endet von selbst; niemand hat einen Stopp verlangt.
        shared.set_exit(ExitStatus::from_raw(9));
        // Nicht blockierend: Ein offenes Schreibende hieße `EAGAIN`, ein
        // geschlossenes `EOF`. Kurz wiederholt: Ein Kind, das ein anderer
        // Test gerade startet, hält das Schreibende zwischen `fork` und
        // `exec` womöglich noch einen Augenblick (`CLOEXEC` greift erst dort).
        rustix::fs::fcntl_setfl(&read, rustix::fs::OFlags::NONBLOCK).unwrap();
        let mut buffer = [0u8; 8];
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let closed = loop {
            let read = rustix::io::read(&read, &mut buffer[..]);
            if read == Ok(0) || std::time::Instant::now() > deadline {
                break read;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(closed, Ok(0), "the lifeline is closed once the client ends");
        assert!(handle.wait_teardown(), "the removal finished");
        let after_exit = calls(dir.path());
        assert_eq!(
            after_exit.lines().collect::<Vec<_>>(),
            [
                "wait humanitl-probe",
                "rm --force --time 0 --ignore humanitl-probe",
                "container exists humanitl-probe",
            ],
            "{after_exit}"
        );
        assert!(
            handle.take_teardown_warnings().is_empty(),
            "the container is gone"
        );

        // Ein Stopp danach findet nichts mehr zu tun und fragt die Engine
        // nicht noch einmal.
        assert_eq!(handle.kill(), Termination::AlreadyEnded);
        assert_eq!(calls(dir.path()), after_exit, "no second removal");
    }

    /// Bleibt der Container nach dem ungeplanten Ende liegen, sagt das genau
    /// eine Warnung `SANDBOX_041` mit dem Befehl, der ihn von Hand entfernt.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_container_left_after_an_unplanned_end_is_sandbox_041() {
        use crate::launcher::Teardown;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("still-there"), b"").unwrap();
        let shared = Arc::new(Shared::default());
        let handle = SandboxHandle::new(
            SandboxId::new(),
            u32::MAX,
            String::new(),
            Arc::clone(&shared),
        )
        .with_launch(
            Teardown::Container(fake_engine(dir.path(), None)),
            Duration::from_secs(1),
        );
        shared.set_exit(ExitStatus::from_raw(9));
        assert!(handle.wait_teardown());
        let warnings = handle.take_teardown_warnings();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].code.as_str(), "SANDBOX_041");
        assert_eq!(warnings[0].severity, humanitl_core::Severity::Warning);
        assert!(
            warnings[0].why.contains("without a stop"),
            "{}",
            warnings[0].why
        );
        assert!(warnings[0].fix.is_some());
        // Nach dem gescheiterten Entfernen versucht ein ausdrücklicher Stopp
        // es noch einmal über die Engine; gleichzeitig entfernt niemand mehr.
        let before = calls(dir.path());
        let _ = handle.kill();
        let retried = calls(dir.path());
        assert!(
            retried.len() > before.len() && retried[before.len()..].contains("rm "),
            "a kill after a failed removal retries it: {retried}"
        );
    }

    /// Endete der Client schon, bevor das Handle den Container kannte, wird
    /// er trotzdem entfernt.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_client_that_ended_before_the_handle_knew_its_container_is_removed() {
        use crate::launcher::Teardown;

        let dir = tempfile::tempdir().unwrap();
        let shared = Arc::new(Shared::default());
        shared.set_exit(ExitStatus::from_raw(9));
        let handle = SandboxHandle::new(
            SandboxId::new(),
            u32::MAX,
            String::new(),
            Arc::clone(&shared),
        )
        .with_launch(
            Teardown::Container(fake_engine(dir.path(), None)),
            Duration::from_secs(1),
        );
        assert!(handle.wait_teardown());
        let seen = calls(dir.path());
        assert!(
            seen.contains("rm --force --time 0 --ignore humanitl-probe"),
            "{seen}"
        );
    }

    /// Ein Stopp, der den Client beendet, entfernt den Container selbst; das
    /// Ende des Clients, das er auslöst, entfernt nichts zum zweiten Mal
    /// (HUM-452, Fallstrick).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_stop_and_the_end_it_causes_remove_only_once() {
        use crate::launcher::Teardown;

        let child = deaf_child("while :; do sleep 0.05; done");
        settle();
        let dir = tempfile::tempdir().unwrap();
        let handle = SandboxHandle::new(
            SandboxId::new(),
            child.pid,
            String::new(),
            Arc::clone(&child.shared),
        )
        .with_launch(
            Teardown::Container(fake_engine(dir.path(), Some(child.pid))),
            Duration::from_secs(1),
        );

        assert_eq!(handle.terminate(Duration::from_secs(5)), Termination::Term);
        // Läge das Entfernen nach dem Ende doch noch an, wäre es hier fertig.
        assert!(handle.wait_teardown());
        let seen = calls(dir.path());
        assert!(
            !seen.lines().any(|line| line.starts_with("wait ")),
            "the end caused by the stop removes nothing: {seen}"
        );
        let removals = seen.lines().filter(|line| line.starts_with("rm ")).count();
        assert_eq!(removals, 1, "{seen}");
        assert!(handle.take_teardown_warnings().is_empty());
    }

    /// HUM-518: the depot's reservation stays while a container is still
    /// being removed after its client ended, and goes when the removal is
    /// done. Mutation proof: releasing at the client's end turns this red.
    #[test]
    fn the_depot_reservation_outlives_the_client_until_the_container_is_gone() {
        use std::os::unix::process::ExitStatusExt as _;

        use super::{Arc, ExitStatus, Removal, Shared, lock};
        let dir = tempfile::tempdir().unwrap();
        let depot = crate::agent::depot::Depot::at(
            dir.path().join("agents/claude"),
            "claude",
            rustix::process::getuid().as_raw(),
        );
        std::fs::create_dir_all(depot.root()).unwrap();
        let shared = Arc::new(Shared::default());
        *lock(&shared.removal) = Removal::AfterExit;
        lock(&shared.held).push(depot.reserve_for_session().unwrap().into_fd().unwrap());
        shared.set_exit(ExitStatus::from_raw(0));
        assert!(depot.in_use(), "the container is still being removed");
        assert_eq!(depot.remove().unwrap_err().code.as_str(), "AGENT_018");
        shared.finish_removal(None);
        assert!(!depot.in_use());
        depot.remove().unwrap();
    }

    /// Nach dem Einsammeln geht kein Signal mehr an die Nummer des Kindes,
    /// davor schon: Bis dahin hält es sie als Zombie, danach könnte sie einem
    /// fremden Prozess gehören.
    #[test]
    fn no_signal_reaches_a_number_after_its_child_was_reaped() {
        // Davor: ein Kind, das lebt, bekommt das Signal und endet daran.
        let shared = Shared::default();
        let mut alive = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .expect("sleep starts");
        assert!(
            shared.signal_unreaped(alive.id(), rustix::process::Signal::KILL),
            "an unreaped child gets the signal"
        );
        assert!(super::wait_until_exited(alive.id()));
        let status = shared.reap(true, || alive.wait().expect("the child is reaped"));
        assert_eq!(status.signal(), Some(9), "{status:?}");

        // Danach: dieselbe Nummer bekommt nichts mehr.
        assert!(
            !shared.signal_unreaped(alive.id(), rustix::process::Signal::KILL),
            "a reaped child gets no signal"
        );

        // Auch ein Kind, das von selbst endete, ohne Fehler.
        let shared = Shared::default();
        let mut done = std::process::Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .expect("sh starts");
        assert!(
            super::wait_until_exited(done.id()),
            "the end is seen without reaping"
        );
        let status = shared.reap(true, || done.wait().expect("the zombie is reaped"));
        assert!(status.success());
        assert!(!shared.signal_unreaped(done.id(), rustix::process::Signal::KILL));
    }
}
