//! Das Sitzungs-Token: erzeugen, ablegen, prüfen.
//!
//! Der Socket des Daemons liegt in einem Verzeichnis, das nur der Nutzer
//! öffnen darf, und trägt selbst `0600`. Das Token ist die zweite Schranke: es
//! entsteht bei jedem Start neu, steht in
//! `$XDG_RUNTIME_DIR/humanitl/token` (`0600`) und muss in jedem Aufruf im
//! Metadaten-Kopf `x-humanitl-token` stehen — auch in `GetInfo`. Es gibt
//! keinen unauthentifizierten Endpunkt: schon die Auskunft, welcher Daemon
//! hier mit welchen Fähigkeiten läuft, gehört dem Nutzer.
//!
//! Verglichen wird in einer Zeit, die nicht vom Inhalt abhängt
//! ([`constant_time_eq`]). Das Token ist lokal und kurzlebig, aber es gibt
//! keinen Grund, an dieser Stelle einen Zeitkanal offenzulassen.
//!
//! Die Datei entsteht mit `0600` von der ersten Zeile an: das Token geht
//! zuerst in eine Zwischendatei mit zufälligem Namen im selben Verzeichnis,
//! angelegt mit `create_new` und dem Modus, und wird dann an seinen Platz
//! umbenannt. Ein „schreiben und danach `chmod`" ließe einen Augenblick, in
//! dem der Schlüssel für andere lesbar wäre, und ein untergeschobener Symlink
//! zeigte auf ein fremdes Ziel. Das Umbenennen sorgt dafür, dass ein Leser die
//! Datei vollständig oder gar nicht sieht, nie leer oder halb (#286).

use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use humanitl_config::{Env, Paths};
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, Severity};
use tonic::metadata::MetadataMap;
use tonic::service::Interceptor;
use tonic::{Request, Status};

use crate::TOKEN_METADATA_KEY;
use crate::server_stub::diagnostic_to_status;

/// So viele Zufallsbytes trägt ein Token, hex also doppelt so viele Zeichen.
pub const TOKEN_BYTES: usize = 32;

/// Die Rechte von Token-Datei und Socket: nur der Nutzer selbst.
pub const TOKEN_MODE: u32 = 0o600;

/// Ein frisches Token: [`TOKEN_BYTES`] Bytes aus `/dev/urandom`, hex.
///
/// Keine eigene Kryptographie und keine Zufallsbibliothek: der Kernel liefert
/// den Zufall, und hex hält das Ergebnis frei von Zeichen, die ein
/// Metadaten-Kopf nicht trägt.
///
/// # Errors
///
/// [`Diagnostic`] mit `DAEMON_004`, wenn `/dev/urandom` nicht lesbar ist.
pub fn new_token() -> Result<String, Diagnostic> {
    random_hex::<TOKEN_BYTES>()
}

/// `N` Bytes aus `/dev/urandom`, hex.
fn random_hex<const N: usize>() -> Result<String, Diagnostic> {
    let source = Path::new("/dev/urandom");
    let mut bytes = [0u8; N];
    fs::File::open(source)
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|error| io_diagnostic("read", source, &error))?;
    Ok(hex(&bytes))
}

/// So viele Zufallsbytes trägt der Name einer Zwischendatei von
/// [`write_token`].
const TEMP_SUFFIX_BYTES: usize = 8;

/// Die Endung der Zwischendateien von [`write_token`].
const TEMP_EXTENSION: &str = ".tmp";

/// Ab diesem Alter gilt eine Zwischendatei als Rest eines abgestürzten Laufs.
///
/// Ein Aufruf von [`write_token`] braucht Mikrosekunden; eine Minute lässt
/// jedem gerade laufenden Aufruf seine Datei, auch auf einem überlasteten
/// Rechner.
const STALE_TEMP_AGE: std::time::Duration = std::time::Duration::from_secs(60);

/// Kodiert Bytes als Kleinbuchstaben-Hex.
///
/// Der Kern hat dieselbe Funktion, aber nur für sich selbst
/// (`humanitl_core::hex` ist `pub(crate)`); vier Zeilen sind billiger als eine
/// weitere Fremd-Crate.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

/// Schreibt die Token-Datei mit `0600` und ersetzt eine vorhandene.
///
/// Atomar (#286): Das Token geht in eine Zwischendatei
/// `.<name>.<zufall>.tmp` im selben Verzeichnis und wird danach mit `rename`
/// an seinen Platz gesetzt. Ein Leser sieht so das alte Token, keines oder das
/// neue, aber nie eine leere oder halb geschriebene Datei; vorher lag zwischen
/// Anlegen und Schreiben ein Augenblick, in dem die Datei leer war und ein
/// Client mit `DAEMON_001` aufgab.
///
/// Was dabei sicher bleibt:
/// - Die Zwischendatei entsteht mit `create_new` und `0600`. `create_new`
///   (`O_CREAT|O_EXCL`) folgt keinem Symlink und scheitert an jedem
///   vorhandenen Eintrag, statt ihn zu öffnen. Der Name trägt acht
///   Zufallsbytes, ist also nicht vorab zu belegen, auch nicht in einem
///   Verzeichnis, das weniger dicht ist als das geprüfte Laufzeitverzeichnis
///   (`0700`). Läge dort doch etwas, scheiterte das Schreiben, statt fremden
///   Inhalt zu übernehmen.
/// - `rename` ersetzt den Eintrag am Ziel selbst und folgt keinem Symlink, der
///   dort liegt: Ein untergeschobener Link oder eine fremde Datei wird
///   ersetzt, nicht beschrieben.
/// - Zwischendateien, die ein abgestürzter Vorgänger liegen ließ, werden vor
///   dem Schreiben entfernt, sobald sie älter als eine Minute sind.
///   Jüngere bleiben liegen: Sie können einem zweiten Aufruf gehören, der
///   gerade schreibt. Leser sehen keine von ihnen, sie lesen nur den Namen
///   `path`.
///
/// # Errors
///
/// [`Diagnostic`] mit `DAEMON_004`, wenn die Datei nicht angelegt, nicht
/// beschrieben oder nicht an ihren Platz gesetzt werden kann.
pub fn write_token(path: &Path, token: &str) -> Result<(), Diagnostic> {
    let (dir, prefix) = temp_prefix(path)?;
    remove_leftover_temps(&dir, &prefix);
    let temp = dir.join(format!(
        "{prefix}{}{TEMP_EXTENSION}",
        random_hex::<TEMP_SUFFIX_BYTES>()?
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(TOKEN_MODE)
        .open(&temp)
        .map_err(|error| io_diagnostic("create the token file", &temp, &error))?;
    #[cfg(test)]
    tests::pause_after_create();
    let written = file
        .write_all(token.as_bytes())
        .map_err(|error| io_diagnostic("write the token file", &temp, &error))
        .and_then(|()| {
            fs::rename(&temp, path)
                .map_err(|error| io_diagnostic("replace the token file", path, &error))
        });
    if written.is_err() {
        // Eine halbe Zwischendatei bleibt nicht liegen. Entfernt wird nur,
        // was dieser Aufruf selbst angelegt hat.
        let _ = fs::remove_file(&temp);
    }
    written
}

/// Verzeichnis und Namensanfang der Zwischendateien zu `path`:
/// `.<name>.`, also versteckt und von `path` selbst verschieden.
fn temp_prefix(path: &Path) -> Result<(PathBuf, String), Diagnostic> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            Diagnostic::builder(codes::DAEMON_004, Severity::Blocking)
                .why(format!(
                    "cannot write the token file {}: the path has no file name",
                    path.display()
                ))
                .build()
        })?;
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    Ok((dir, format!(".{name}.")))
}

/// Entfernt Zwischendateien, die ein abgestürzter Lauf liegen ließ.
///
/// Nur Einträge mit genau diesem Namensanfang und [`TEMP_EXTENSION`], deren
/// eigene Änderungszeit (`symlink_metadata`, bei einem Symlink die des Links)
/// mindestens [`STALE_TEMP_AGE`] zurückliegt. Eine jüngere Datei oder eine mit
/// einer Zeit in der Zukunft bleibt: Sie kann einem anderen Aufruf gehören,
/// der gerade schreibt, und ihm die Datei zu nehmen ließe ihn scheitern.
/// `remove_file` entfernt einen Symlink selbst, nie sein Ziel. Fehler zählen
/// nicht: Ein Rest, der bleibt, stört weder Leser noch das nächste Schreiben,
/// dessen Name zufällig ist.
fn remove_leftover_temps(dir: &Path, prefix: &str) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with(prefix) || !name.ends_with(TEMP_EXTENSION) {
            continue;
        }
        let path = entry.path();
        let stale = fs::symlink_metadata(&path)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= STALE_TEMP_AGE);
        if stale {
            let _ = fs::remove_file(&path);
        }
    }
}

/// Wo das Paket die Units der Nutzer-Ebene ablegt (HUM-053).
///
/// Das ist der Ort, den systemd für Nutzer-Units aus Paketen vorsieht
/// (`systemd.unit(5)`, „User Unit Search Path"). Die Kommandozeile
/// (`cmd::unit`) und der Vorschlag für „kein Daemon" lesen denselben Wert.
pub const SYSTEM_UNIT_DIR: &str = "/usr/lib/systemd/user";

/// Die Variable, die [`SYSTEM_UNIT_DIR`] ersetzt (HUM-077).
///
/// Für Tests; sie ändert nur, wo die Kommandozeile nach den Units des Pakets
/// sucht, nicht, was systemd lädt.
pub const SYSTEM_UNIT_DIR_ENV: &str = "HUMANITL_SYSTEM_UNIT_DIR";

/// Der Name der Dienst-Unit.
const SERVICE_UNIT: &str = "humanitld.service";

/// Der Name der Socket-Unit, die das Paket mitbringt.
const SOCKET_UNIT: &str = "humanitld.socket";

/// Wo die Units des Pakets gesucht werden.
#[must_use]
pub fn system_unit_dir(env: &Env) -> PathBuf {
    env.non_empty(SYSTEM_UNIT_DIR_ENV)
        .map_or_else(|| PathBuf::from(SYSTEM_UNIT_DIR), PathBuf::from)
}

/// Die Variable, die einen Lauf aus einem `AppImage` anzeigt.
///
/// `daemon install` übergeht die Units des Pakets, wenn sie gesetzt ist
/// (HUM-165): Ein `AppImage` nennt ausdrücklich einen anderen Daemon als den
/// des Pakets. Der Vorschlag für „kein Daemon" folgt derselben Regel, sonst
/// startete er neben einem älteren Paket dessen Daemon mit einem anderen
/// Vertrag.
pub const APPIMAGE_ENV: &str = "APPIMAGE";

/// Was auf dem Rechner an Units für den Daemon liegt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitsOnDisk {
    /// Das Paket hat `humanitld.service` **und** `humanitld.socket` unter
    /// [`SYSTEM_UNIT_DIR`] abgelegt, und dieser Lauf kommt nicht aus einem
    /// `AppImage`. Ein Socket allein startet keinen Daemon, und Pakete vor
    /// HUM-053 bringen keinen Socket mit.
    pub package_socket: bool,
    /// `daemon install` hat `humanitld.service` in das Verzeichnis des
    /// Nutzers geschrieben.
    pub user_service: bool,
}

impl UnitsOnDisk {
    /// Liest nach, was für diese Umgebung an Units liegt.
    #[must_use]
    pub fn probe(paths: &Paths) -> Self {
        // `config_dir()` endet immer auf `humanitl`; die Unit gehört systemd
        // und liegt daneben unter `systemd/user`.
        let user_dir = paths
            .config_dir()
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
            .join("systemd")
            .join("user");
        let system = system_unit_dir(paths.env());
        let from_appimage = paths.env().non_empty(APPIMAGE_ENV).is_some();
        Self {
            package_socket: !from_appimage
                && system.join(SERVICE_UNIT).is_file()
                && system.join(SOCKET_UNIT).is_file(),
            user_service: user_dir.join(SERVICE_UNIT).is_file(),
        }
    }
}

/// Der Vorschlag für „kein Daemon" (HUM-189): ein Befehl, der den Dienst auf
/// Dauer einrichtet oder startet, nicht `humanitld` im Vordergrund eines
/// Terminals, das offen bleiben müsste.
///
/// - Liegt nur das Paket da, startet `systemctl --user start humanitld.socket`
///   den Dienst bei der nächsten Verbindung.
/// - Liegt das Paket **und** eine Unit des Nutzers da, verdeckt diese das Paket;
///   dann richtet [`FixAction::InstallService`] die Lage her (HUM-167).
/// - Liegt nur die Unit aus `daemon install` da, startet
///   `systemctl --user start humanitld.service` sie.
/// - Liegt nichts da, richtet [`FixAction::InstallService`]
///   (`humanitl daemon install`) sie ein.
///
/// `humanitld` im Vordergrund bleibt ein Weg für die Fehlersuche und steht in
/// der Dokumentation, nicht im Vorschlag.
#[must_use]
pub fn no_daemon_fix(units: UnitsOnDisk) -> FixAction {
    // Paket und Nutzer-Unit zugleich: Die Unit des Nutzers verdeckt die des
    // Pakets (`systemd.unit(5)`), und ihr Binary kann fehlen. Ein Start des
    // Sockets startete dann keinen Daemon. `daemon install` legt die alte
    // Unit beiseite und aktiviert die des Pakets (HUM-167).
    if units.package_socket && units.user_service {
        FixAction::InstallService
    } else if units.package_socket {
        // Nur das Paket: Es braucht keine Unit des Nutzers, und der Socket
        // startet den Dienst bei der ersten Verbindung.
        FixAction::CopyCommand(format!("systemctl --user start {SOCKET_UNIT}"))
    } else if units.user_service {
        FixAction::CopyCommand(format!("systemctl --user start {SERVICE_UNIT}"))
    } else {
        FixAction::InstallService
    }
}

/// [`no_daemon_fix`] für die Umgebung dieses Prozesses.
#[must_use]
pub fn no_daemon_fix_here() -> FixAction {
    no_daemon_fix(UnitsOnDisk::probe(&Paths::from_process()))
}

/// Liest die Token-Datei, für Clients (CLI, Oberfläche, Tests).
///
/// # Errors
///
/// [`Diagnostic`] mit `DAEMON_001`, wenn die Datei fehlt oder leer ist: dann
/// läuft kein Daemon, dem dieses Token gehört.
pub fn read_token(path: &Path) -> Result<String, Diagnostic> {
    read_token_with(path, &no_daemon_fix_here())
}

/// Wie [`read_token`], mit einem Vorschlag, den der Aufrufer aus seinen
/// eigenen [`Paths`] kennt statt aus der Umgebung dieses Prozesses.
///
/// # Errors
///
/// Wie bei [`read_token`].
pub fn read_token_with(path: &Path, fix: &FixAction) -> Result<String, Diagnostic> {
    // Erst der Blick auf den Eintrag selbst, ohne einem Symlink zu folgen:
    // Ein untergeschobener Link an dieser Stelle zeigte sonst auf eine fremde
    // Datei, deren Inhalt als Token gelesen wuerde.
    let meta = fs::symlink_metadata(path).map_err(|error| {
        Diagnostic::builder(codes::DAEMON_001, Severity::Blocking)
            .why(format!(
                "cannot stat the session token {}: {error}",
                path.display()
            ))
            .fix(fix.clone())
            .build()
    })?;
    if !meta.is_file() {
        return Err(Diagnostic::builder(codes::DAEMON_001, Severity::Blocking)
            .why(format!(
                "the session token {} is not a regular file (a symlink here is refused, not followed)",
                path.display()
            ))
            .fix(fix.clone())
            .build());
    }
    let token = fs::read_to_string(path).map_err(|error| {
        Diagnostic::builder(codes::DAEMON_001, Severity::Blocking)
            .why(format!(
                "cannot read the session token {}: {error}",
                path.display()
            ))
            .fix(fix.clone())
            .build()
    })?;
    let token = token.trim().to_owned();
    if token.is_empty() {
        return Err(Diagnostic::builder(codes::DAEMON_001, Severity::Blocking)
            .why(format!("the session token {} is empty", path.display()))
            .fix(fix.clone())
            .build());
    }
    Ok(token)
}

/// Prüft den Metadaten-Kopf einer Anfrage gegen das erwartete Token.
///
/// # Errors
///
/// [`Status`] mit `Code::Unauthenticated` und `IPC_001` in den Details, wenn
/// der Kopf fehlt oder nicht passt. Beide Fälle liefern denselben Code; nur
/// der Grund im Befund unterscheidet sie, und der geht an den lokalen Nutzer,
/// nicht an einen fremden Aufrufer.
pub fn check_token(metadata: &MetadataMap, expected: &str) -> Result<(), Status> {
    let presented = metadata
        .get(TOKEN_METADATA_KEY)
        .map(tonic::metadata::MetadataValue::as_encoded_bytes);

    if presented.is_some_and(|value| constant_time_eq(value, expected.as_bytes())) {
        return Ok(());
    }

    let why = if presented.is_none() {
        format!("metadata key {TOKEN_METADATA_KEY} is missing")
    } else {
        format!("metadata key {TOKEN_METADATA_KEY} does not match the session token")
    };
    Err(diagnostic_to_status(
        &Diagnostic::builder(codes::IPC_001, Severity::Error)
            .why(why)
            .build(),
    ))
}

/// Der Interceptor, der jeden Aufruf des echten Dienstes prüft.
///
/// tonic ruft ihn vor der Methode, für jede RPC des Vertrags. Damit kann kein
/// Endpunkt vergessen werden — auch `GetInfo` nicht, das sonst der einzige
/// offene Weg in den Daemon wäre.
#[derive(Debug, Clone)]
pub struct TokenAuth {
    token: String,
}

impl TokenAuth {
    /// Der Interceptor zu einem Token.
    #[must_use]
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
        }
    }
}

impl Interceptor for TokenAuth {
    fn call(&mut self, request: Request<()>) -> Result<Request<()>, Status> {
        check_token(request.metadata(), &self.token)?;
        Ok(request)
    }
}

/// Vergleicht zwei Byte-Folgen in Zeit, die nicht vom Inhalt abhängt.
#[must_use]
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// Die Rechte einer Datei, als Oktalzahl ohne Typbits.
///
/// Gedacht für Tests und für den Selbsttest (`humanitl doctor`, HUM-075).
///
/// # Errors
///
/// [`Diagnostic`] mit `DAEMON_004`, wenn die Datei nicht lesbar ist.
pub fn file_mode(path: &Path) -> Result<u32, Diagnostic> {
    // Der Eintrag selbst, nicht sein Ziel: Rechte eines Symlinks sagen nichts
    // ueber die Datei, auf die er zeigt, und die Pruefung soll den Link sehen.
    let metadata =
        fs::symlink_metadata(path).map_err(|error| io_diagnostic("stat", path, &error))?;
    Ok(metadata.permissions().mode() & 0o777)
}

/// Ein Fehler des Dateisystems als Befund (`DAEMON_004`).
fn io_diagnostic(what: &str, path: &Path, error: &std::io::Error) -> Diagnostic {
    Diagnostic::builder(codes::DAEMON_004, Severity::Blocking)
        .why(format!("cannot {what} {}: {error}", path.display()))
        .build()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::fs;

    use humanitl_config::{Env, Paths};
    use humanitl_core::FixAction;
    use tonic::metadata::{MetadataMap, MetadataValue};
    use tonic::{Code, Request};

    use super::{
        TOKEN_BYTES, TokenAuth, UnitsOnDisk, check_token, constant_time_eq, file_mode, new_token,
        no_daemon_fix, read_token, write_token,
    };
    use crate::TOKEN_METADATA_KEY;

    std::thread_local! {
        /// Was [`pause_after_create`] in diesem Thread tut; nur dieser
        /// Thread, damit parallel laufende Tests nichts davon merken.
        static PAUSE_AFTER_CREATE: std::cell::RefCell<Option<Box<dyn Fn()>>> =
            const { std::cell::RefCell::new(None) };
    }

    /// Der Haltepunkt in `write_token` zwischen Anlegen und Beschreiben der
    /// Datei: Genau hier sah ein Leser früher die leere Datei (#286).
    pub(super) fn pause_after_create() {
        PAUSE_AFTER_CREATE.with(|hook| {
            if let Some(hook) = hook.borrow().as_ref() {
                hook();
            }
        });
    }

    fn metadata(token: &str) -> MetadataMap {
        let mut map = MetadataMap::new();
        map.insert(
            TOKEN_METADATA_KEY,
            MetadataValue::try_from(token).expect("a hex token is valid ascii"),
        );
        map
    }

    #[test]
    fn constant_time_eq_compares_content_and_length() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn a_token_is_hex_and_never_the_same_twice() {
        let first = new_token().unwrap();
        let second = new_token().unwrap();
        assert_eq!(first.len(), TOKEN_BYTES * 2);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, second, "every start gets its own token");
    }

    #[test]
    fn the_token_file_is_0600_and_is_rewritten_on_every_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");

        let first = new_token().unwrap();
        write_token(&path, &first).unwrap();
        assert_eq!(file_mode(&path).unwrap(), 0o600);
        assert_eq!(read_token(&path).unwrap(), first);

        let second = new_token().unwrap();
        write_token(&path, &second).unwrap();
        assert_eq!(file_mode(&path).unwrap(), 0o600);
        assert_eq!(read_token(&path).unwrap(), second);
        assert_ne!(first, second);
    }

    #[test]
    fn a_world_readable_predecessor_is_replaced_not_reused() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        fs::write(&path, b"old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

        write_token(&path, "new").unwrap();

        assert_eq!(file_mode(&path).unwrap(), 0o600);
        assert_eq!(read_token(&path).unwrap(), "new");
    }

    /// Ein Leser, der die Datei abfragt, während sie immer wieder neu
    /// geschrieben wird, sieht stets ein vollständiges Token, nie eine leere,
    /// halbe oder fehlende Datei (#286).
    ///
    /// Deterministisch: Jedes Schreiben hält nach dem Anlegen der Datei an
    /// ([`pause_after_create`]), bis der Leser zwei weitere Abfragen beendet
    /// hat, also mindestens eine, die ganz in die Pause fiel. Mit dem alten
    /// Ablauf (Vorgänger entfernen, mit `create_new` anlegen, dann schreiben)
    /// liegt in dieser Pause eine leere Datei an `path`, und der Leser sieht
    /// sie bei jedem Lauf.
    #[test]
    fn a_polling_reader_never_sees_an_empty_or_partial_token() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        const WRITES: usize = 200;
        let deadline = Instant::now() + Duration::from_secs(20);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        let tokens: Vec<String> = (0..WRITES).map(|_| new_token().unwrap()).collect();
        write_token(&path, &tokens[0]).unwrap();

        let reads = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let reader = {
            let path = path.clone();
            let (reads, done) = (Arc::clone(&reads), Arc::clone(&done));
            std::thread::spawn(move || {
                let mut bad = Vec::new();
                while !done.load(Ordering::Acquire) && Instant::now() < deadline {
                    // Ohne Blick auf die Units: Die Schleife soll so dicht
                    // wie möglich abfragen.
                    match super::read_token_with(&path, &FixAction::InstallService) {
                        Ok(token) if token.len() == TOKEN_BYTES * 2 => {}
                        Ok(token) => bad.push(format!("partial token {token:?}")),
                        Err(error) => bad.push(error.why),
                    }
                    reads.fetch_add(1, Ordering::AcqRel);
                    if !bad.is_empty() {
                        break;
                    }
                }
                // Hört der Leser auf, endet auch jede Pause des Schreibers
                // sofort, statt bis zur Frist zu warten.
                done.store(true, Ordering::Release);
                bad
            })
        };

        // Die Pause: bis der Leser zwei Abfragen mehr beendet hat, oder bis
        // er aufgehört hat. Nie länger als die Frist.
        let wait_for_reader = {
            let reads = Arc::clone(&reads);
            let done = Arc::clone(&done);
            move |extra: usize| {
                let target = reads.load(Ordering::Acquire) + extra;
                while reads.load(Ordering::Acquire) < target && !done.load(Ordering::Acquire) {
                    assert!(Instant::now() < deadline, "the reader stalled");
                    std::thread::yield_now();
                }
            }
        };
        // Der Start: Der Leser hat eine Abfrage beendet, bevor geschrieben
        // wird.
        wait_for_reader(1);
        let hook = wait_for_reader.clone();
        PAUSE_AFTER_CREATE.with(|slot| *slot.borrow_mut() = Some(Box::new(move || hook(2))));
        let before = reads.load(Ordering::Acquire);
        let mut writes = 0usize;
        for token in &tokens[1..] {
            if done.load(Ordering::Acquire) {
                break;
            }
            write_token(&path, token).unwrap();
            writes += 1;
        }
        PAUSE_AFTER_CREATE.with(|slot| *slot.borrow_mut() = None);
        let overlapping = reads.load(Ordering::Acquire) - before;
        done.store(true, Ordering::Release);
        let bad = reader.join().unwrap();

        assert!(
            bad.is_empty(),
            "after {overlapping} reads during {writes} writes the reader saw {bad:?}"
        );
        assert_eq!(writes, WRITES - 1, "the reader stopped early");
        assert!(
            overlapping >= 2 * writes,
            "only {overlapping} reads overlapped {writes} writes"
        );
        assert_eq!(read_token(&path).unwrap(), tokens[WRITES - 1]);
        assert_eq!(file_mode(&path).unwrap(), 0o600);
    }

    /// Zwischendateien eines abgestürzten Laufs verschwinden beim nächsten
    /// Schreiben, sobald sie älter als `STALE_TEMP_AGE` sind. Junge bleiben,
    /// denn sie können einem Aufruf gehören, der gerade schreibt; ein junger
    /// Symlink bleibt samt Ziel unberührt. Fremde Einträge bleiben, und das
    /// Schreiben selbst lässt keine Zwischendatei zurück.
    #[test]
    fn only_stale_leftover_temporary_files_are_removed() {
        use std::time::{Duration, SystemTime};

        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("victim");
        fs::write(&victim, "keep").unwrap();
        let path = dir.path().join("token");

        let stale = dir.path().join(".token.0123456789abcdef.tmp");
        fs::write(&stale, "dead").unwrap();
        fs::File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(SystemTime::now() - super::STALE_TEMP_AGE - Duration::from_secs(5))
            .unwrap();
        fs::write(dir.path().join(".token.fedcba9876543210.tmp"), "busy").unwrap();
        std::os::unix::fs::symlink(&victim, dir.path().join(".token.feed.tmp")).unwrap();
        fs::write(dir.path().join("daemon.log"), "other").unwrap();
        fs::write(dir.path().join(".other.1.tmp"), "other").unwrap();

        write_token(&path, "cafe").unwrap();

        let mut names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                ".other.1.tmp",
                ".token.fedcba9876543210.tmp",
                ".token.feed.tmp",
                "daemon.log",
                "token"
            ]
        );
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
        assert_eq!(read_token(&path).unwrap(), "cafe");
        assert_eq!(file_mode(&path).unwrap(), 0o600);
    }

    /// Ein Symlink an der Stelle des Tokens wird ersetzt, nicht verfolgt: Sein
    /// Ziel behält seinen Inhalt, an der Stelle liegt danach eine eigene Datei
    /// mit `0600`.
    #[test]
    fn a_symlink_at_the_token_path_is_replaced_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("victim");
        fs::write(&victim, "keep").unwrap();
        let path = dir.path().join("token");
        std::os::unix::fs::symlink(&victim, &path).unwrap();

        write_token(&path, "cafe").unwrap();

        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
        assert!(fs::symlink_metadata(&path).unwrap().is_file());
        assert_eq!(file_mode(&path).unwrap(), 0o600);
        assert_eq!(read_token(&path).unwrap(), "cafe");
    }

    /// Der Vorschlag für „kein Daemon" folgt den Units auf der Platte
    /// (HUM-189): Paket vor Nutzer-Unit vor Einrichten, nie `humanitld`.
    #[test]
    fn the_no_daemon_fix_follows_the_units_on_disk() {
        let none = UnitsOnDisk {
            package_socket: false,
            user_service: false,
        };
        assert_eq!(no_daemon_fix(none), FixAction::InstallService);
        assert_eq!(
            no_daemon_fix(UnitsOnDisk {
                user_service: true,
                ..none
            }),
            FixAction::CopyCommand("systemctl --user start humanitld.service".to_owned())
        );
        assert_eq!(
            no_daemon_fix(UnitsOnDisk {
                package_socket: true,
                user_service: false,
            }),
            FixAction::CopyCommand("systemctl --user start humanitld.socket".to_owned())
        );
        // Die Unit des Nutzers verdeckt das Paket: Der Socket allein startete
        // womöglich keinen Daemon, also richtet `daemon install` es her.
        assert_eq!(
            no_daemon_fix(UnitsOnDisk {
                package_socket: true,
                user_service: true,
            }),
            FixAction::InstallService
        );
    }

    /// `probe` sieht die Dateien dort, wo `daemon install` und das Paket sie
    /// ablegen, und nirgends sonst. Das Paket zählt nur als Paar aus Dienst und
    /// Socket und nicht aus einem `AppImage` (HUM-165, HUM-189).
    #[test]
    fn probe_reads_the_unit_files_of_this_environment() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let system = dir.path().join("system");
        fs::create_dir_all(config.join("systemd/user")).unwrap();
        fs::create_dir_all(&system).unwrap();
        let env = |appimage: bool| {
            let mut pairs = vec![
                ("XDG_CONFIG_HOME", config.to_str().unwrap().to_owned()),
                (
                    "HUMANITL_SYSTEM_UNIT_DIR",
                    system.to_str().unwrap().to_owned(),
                ),
            ];
            if appimage {
                pairs.push(("APPIMAGE", "/tmp/Humanitl.AppImage".to_owned()));
            }
            Paths::new(Env::from_pairs(pairs))
        };
        let none = UnitsOnDisk {
            package_socket: false,
            user_service: false,
        };
        assert_eq!(UnitsOnDisk::probe(&env(false)), none);

        // Ein Socket allein ist kein brauchbares Paket.
        fs::write(system.join("humanitld.socket"), "x").unwrap();
        assert_eq!(UnitsOnDisk::probe(&env(false)), none, "socket alone");
        fs::remove_file(system.join("humanitld.socket")).unwrap();
        // Ein Dienst allein auch nicht: Der Vorschlag ist der Socket.
        fs::write(system.join("humanitld.service"), "x").unwrap();
        assert_eq!(UnitsOnDisk::probe(&env(false)), none, "service alone");

        fs::write(system.join("humanitld.socket"), "x").unwrap();
        fs::write(config.join("systemd/user/humanitld.service"), "x").unwrap();
        assert_eq!(
            UnitsOnDisk::probe(&env(false)),
            UnitsOnDisk {
                package_socket: true,
                user_service: true
            },
            "complete pair"
        );
        // Aus einem AppImage zählt das Paket nicht, die eigene Unit schon.
        assert_eq!(
            UnitsOnDisk::probe(&env(true)),
            UnitsOnDisk {
                package_socket: false,
                user_service: true
            },
            "appimage next to a package"
        );
    }

    /// Jeder Fehlerpfad von `read_token_with` trägt den übergebenen Vorschlag:
    /// Datei fehlt, Datei leer, Symlink an der Stelle (HUM-189).
    #[test]
    fn read_token_with_carries_the_given_fix_on_every_error_path() {
        let dir = tempfile::tempdir().unwrap();
        let fix = FixAction::CopyCommand("a marker".to_owned());

        let missing = super::read_token_with(&dir.path().join("token"), &fix).unwrap_err();
        assert_eq!(missing.fix, Some(fix.clone()), "missing file");

        let empty = dir.path().join("empty");
        write_token(&empty, "   ").unwrap();
        let blank = super::read_token_with(&empty, &fix).unwrap_err();
        assert_eq!(blank.fix, Some(fix.clone()), "empty file");

        let real = dir.path().join("elsewhere");
        write_token(&real, "cafe").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let linked = super::read_token_with(&link, &fix).unwrap_err();
        assert_eq!(linked.fix, Some(fix.clone()), "symlink");

        // Eine Datei, die sich nicht als Text lesen lässt (`read_to_string`).
        let binary = dir.path().join("binary");
        fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
        let unreadable = super::read_token_with(&binary, &fix).unwrap_err();
        assert_eq!(unreadable.code.as_str(), "DAEMON_001");
        assert!(unreadable.why.contains("cannot read"), "{}", unreadable.why);
        assert_eq!(unreadable.fix, Some(fix), "invalid UTF-8");
    }

    #[test]
    fn a_missing_or_empty_token_file_is_daemon_001() {
        let dir = tempfile::tempdir().unwrap();
        let missing = read_token(&dir.path().join("token")).unwrap_err();
        assert_eq!(missing.code.as_str(), "DAEMON_001");

        let empty = dir.path().join("empty");
        write_token(&empty, "   ").unwrap();
        let error = read_token(&empty).unwrap_err();
        assert_eq!(error.code.as_str(), "DAEMON_001");
        assert!(error.why.contains("empty"), "{}", error.why);
    }

    /// Ein Symlink an der Stelle des Tokens wird abgelehnt, nicht verfolgt:
    /// sonst laese der Client eine fremde Datei als Token.
    #[test]
    fn a_symlinked_token_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("elsewhere");
        write_token(&real, "cafe").unwrap();
        let link = dir.path().join("token");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let error = read_token(&link).unwrap_err();
        assert_eq!(error.code.as_str(), "DAEMON_001");
        assert!(error.why.contains("not a regular file"), "{}", error.why);
    }

    #[test]
    fn the_check_refuses_a_missing_and_a_wrong_token() {
        let expected = "cafe";
        assert!(check_token(&metadata(expected), expected).is_ok());

        let missing = check_token(&MetadataMap::new(), expected).unwrap_err();
        assert_eq!(missing.code(), Code::Unauthenticated);
        assert!(missing.message().contains("IPC_001"), "{missing}");

        let wrong = check_token(&metadata("beef"), expected).unwrap_err();
        assert_eq!(wrong.code(), Code::Unauthenticated);
    }

    #[test]
    fn the_interceptor_guards_every_call() {
        use tonic::service::Interceptor as _;

        let mut auth = TokenAuth::new("cafe");
        let mut good = Request::new(());
        *good.metadata_mut() = metadata("cafe");
        assert!(auth.call(good).is_ok());

        let error = auth.call(Request::new(())).unwrap_err();
        assert_eq!(error.code(), Code::Unauthenticated);
    }
}
