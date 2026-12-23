//! Das `bwrap`-Backend (ADR-002, HUM-011, HUM-013).
//!
//! [`BwrapBackend`] findet `bwrap`, prüft Version und Nutzer-Namensräume,
//! baut aus Profil und Sitzung den [`LaunchPlan`] und startet ihn. Drei Dinge
//! sind hier anders als in einem gewöhnlichen `Command::spawn`, und jedes hat
//! einen Grund:
//!
//! - **Leere Umgebung.** `bwrap` bekommt keine einzige Variable des Hosts.
//!   `--clearenv` räumt nur die Umgebung des Befehls in der Sandbox auf.
//!   Ohne `--as-pid-1` blieb `bwrap` als PID 1 des Namensraums stehen, und
//!   `/proc/1/environ` zeigte Tokens, `DISPLAY` und
//!   `DBUS_SESSION_BUS_ADDRESS` des Nutzers (ESC-2-Befund, CONVENTIONS 4.11).
//!   Seit HUM-203 ist der Shim PID 1 und nicht dumpable; die leere Umgebung
//!   bleibt trotzdem, für die Proben des Doctors, die ohne `--as-pid-1`
//!   starten, und damit ein künftiger Fehler im Prozessmodell nichts preisgibt.
//! - **Geerbte Deskriptoren, keine Umnummerierung.** Die Masken und die drei
//!   Identitätsdateien kommen aus versiegelten memfds, einer je Datei
//!   (`bwrap` schließt jeden nach dem Lesen); der Bericht des Shims und der
//!   Status von `bwrap` über je eine Pipe; dazu die geöffneten Verzeichnisse
//!   (HUM-263). Sie werden unter ihrer eigenen Nummer vererbt, und
//!   `FD_CLOEXEC` fällt nur im Kind, zwischen `fork` und `exec`
//!   (`inherit.rs`). Im eigenen Prozess bleibt es die ganze Zeit
//!   stehen, sodass kein anderer Start im selben Augenblick sie miterbt.
//! - **Ein Thread je Sandbox.** `--die-with-parent` ist `PR_SET_PDEATHSIG`,
//!   und das Signal kommt, wenn der *Thread* endet, der `bwrap` gestartet
//!   hat. Ein Thread aus einem Pool, der nach zehn Sekunden Leerlauf stirbt,
//!   nähme die Sandbox mit. Deshalb startet [`BwrapBackend::launch`] einen
//!   eigenen Thread, der `bwrap` erzeugt und auf es wartet, und nichts sonst.
//!
//! Ob `bwrap` seinen Befehl überhaupt gestartet hat, sagt am Ende die Zeile
//! `{"exit-code": …}` auf `--json-status-fd`; die Zeile `{"child-pid": …}`
//! kommt schon vor den Mounts und beweist nichts (siehe [`crate::handle`]).
//! [`BwrapBackend::launch`] wartet deshalb [`EARLY_EXIT_WINDOW`] lang auf ein
//! frühes Ende oder die erste Zeile des Shim-Berichts, und
//! [`SandboxHandle::wait`] fällt den Befund für alles, was später scheitert.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader, PipeReader, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use humanitl_config::system_tool::{PassedOver, SystemTool, find_tool};
use humanitl_config::{Env, Paths, WorkMode};
use humanitl_core::diagnostics::codes::{
    SANDBOX_001, SANDBOX_002, SANDBOX_003, SANDBOX_005, SANDBOX_006, SANDBOX_011, SANDBOX_012,
    SANDBOX_013, SANDBOX_014, SANDBOX_015, SANDBOX_016, SANDBOX_030, SANDBOX_042, SANDBOX_049,
    TERM_002,
};
use humanitl_core::ids::SandboxId;
use humanitl_core::{Diagnostic, DiagnosticCode, FixAction, Severity};
use rustix::fs::{Access, access};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};

use crate::bridge_env::{
    CHECK_BRIDGE_LISTENING, CHECK_FAMILIES, CHECK_MOUNTS_MATCH, CHECK_MOUNTS_PINNED,
    CHECK_NO_INTERFACES, CHECK_SECCOMP_APPLIED, CHECK_SINGLE_SOCKET, parse_check_line,
    parse_exec_line,
};
use crate::bwrap_args::{IdentityFds, LaunchInputs, MaskFds, SourceFd};
use crate::handle::{ReportSnapshot, SandboxHandle, Shared};
use crate::inherit::{HOOK_ERRNO, above_stdio, inherit_in_child};
use crate::launcher::{
    CheckResult, DisposableLayer, Door, EnvDelivery, IsolationCheck, IsolationLevel, LaunchOnce,
    LaunchPlan, PlanPreview, PlanRequest, ResourceLimits, SandboxBackend, StdioMode, Teardown,
};
use crate::os_release::install_command;
use crate::pinned::{PinnedSource, SourceKind};
use crate::profile::{MountPolicy, SandboxProfile, SessionContext, WORK_DST, normalize};

/// Die kleinste `bwrap`-Fassung, mit der der Launcher arbeitet.
///
/// `--disable-userns` gibt es seit 0.6, `--json-status-fd` und
/// `--ro-bind-data` länger; 0.8 ist, was Debian 12 und Ubuntu 24.04
/// ausliefern, und was das Profil als Untergrenze nennt.
pub const MIN_BWRAP_VERSION: Version = Version(0, 8, 0);

/// Ab dieser `bwrap`-Fassung gibt es `--bind-fd` und `--ro-bind-fd`
/// (bubblewrap 0.10.0, eingeführt gegen CVE-2024-42472 in Flatpak).
///
/// Darunter bindet der Launcher einen geöffneten Ordner über
/// `/proc/self/fd/N` (HUM-263, [`SourceFd::ProcSelf`]). Beides hängt genau
/// das Verzeichnis ein, das geprüft wurde; der Unterschied ist, wer den
/// Deskriptor schließt: mit `--bind-fd` `bwrap` selbst, sonst der Shim.
pub const BIND_FD_VERSION: Version = Version(0, 10, 0);

/// Wie lange [`BwrapBackend::launch`] nach dem Start auf ein frühes Ende von
/// `bwrap` wartet, bevor es die Sandbox als laufend meldet (HUM-011: 500 ms).
/// Die erste Zeile des Shim-Berichts beendet das Warten früher: sie kommt
/// erst, wenn der Befehl läuft.
pub const EARLY_EXIT_WINDOW: Duration = Duration::from_millis(500);

/// Der Befehl, der die AppArmor-Sperre für Nutzer-Namensräume aufhebt (Ubuntu ≥ 24.04).
pub const USERNS_SYSCTL_COMMAND: &str =
    "sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0";

/// Wo die Sperre erklärt ist.
pub const USERNS_DOCS_URL: &str =
    "https://ubuntu.com/blog/ubuntu-23-10-restricted-unprivileged-user-namespaces";

/// Die Deskriptoren der Adapter-Dateien und ihre Ziele in der Sandbox.
///
/// Der erste Teil hält die memfds am Leben, bis `bwrap` sie geerbt hat; der
/// zweite ist das, was die Argumentliste braucht.
type AgentFileFds = (Vec<OwnedFd>, Vec<(RawFd, PathBuf)>);

/// Der Name des memfd einer Adapter-Datei, wie ihn `/proc/<pid>/fd` zeigt.
const AGENT_FILE_MEMFD_NAME: &str = "humanitl-agent-file";

/// Der Name des memfd einer Maske, wie ihn `/proc/<pid>/fd` zeigt.
const MASK_MEMFD_NAME: &str = "humanitl-mask";

/// Wenn `PATH` fehlt: wo `bwrap` üblicherweise liegt.
const DEFAULT_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

/// Eine `bwrap`-Fassung als Zahlentripel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// Liest `0.11.2`, `bubblewrap 0.11.2` oder `0.8`; was nicht lesbar ist,
    /// zählt als 0. Das genügt: verglichen werden schlichte Zahlenfolgen.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut parts = text
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse::<u32>().unwrap_or(0));
        Self(
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// Das `bwrap`-Backend.
///
/// Es trägt nur, was zur Maschine gehört: das Programm, seine Fassung und die
/// Pfade, gegen die geplant wird. Was ein einzelner Start braucht, kommt mit
/// der Anfrage ([`crate::LaunchOptions`], HUM-428).
#[derive(Debug, Clone)]
pub struct BwrapBackend {
    program: PathBuf,
    /// `None`: der Rückfall, dessen `bwrap` niemand gefragt hat.
    version: Option<Version>,
    /// Warum [`Self::detect`] scheiterte, im Rückfall.
    not_found: Option<Box<Diagnostic>>,
    paths: Paths,
    /// Ein anderes `bwrap`, das im Suchpfad davor liegt und nicht zählt; der
    /// Befund „zu alt" nennt es.
    passed_over: Option<PassedOver>,
}

/// Der Zusatz und der eine Vorschlag für ein zu altes `bwrap`: Das
/// übergangene zählt nach dem Befehl, sonst hilft das Paket.
pub(crate) fn beside_an_old_bwrap(passed_over: Option<&PassedOver>) -> (String, FixAction) {
    let command = passed_over.and_then(PassedOver::closing_command);
    (
        passed_over.map_or_else(String::new, PassedOver::note_beside_an_old_one),
        FixAction::CopyCommand(command.unwrap_or_else(|| install_command().to_owned())),
    )
}

impl BwrapBackend {
    /// Sucht `bwrap` über `PATH` aus den übergebenen Pfaden, prüft Version und
    /// Nutzer-Namensräume.
    ///
    /// # Errors
    ///
    /// `SANDBOX_001` ohne `bwrap`, `SANDBOX_002` unter [`MIN_BWRAP_VERSION`],
    /// `SANDBOX_003`, wenn der Kernel keinen unprivilegierten
    /// Nutzer-Namensraum erlaubt.
    pub fn detect(paths: Paths) -> Result<Self, Diagnostic> {
        let program = Self::find_program(paths.env())?;
        Self::detect_program(paths, &program)
    }

    /// Wie [`BwrapBackend::detect`], mit einem gegebenen Programm statt der Suche.
    ///
    /// # Errors
    ///
    /// Wie [`BwrapBackend::detect`], ohne den Fall „nicht gefunden" der Suche.
    pub fn detect_program(paths: Paths, program: &SystemTool) -> Result<Self, Diagnostic> {
        let version = Self::query_version(program)?;
        if version < MIN_BWRAP_VERSION {
            let (note, fix) = beside_an_old_bwrap(program.passed_over());
            return Err(Diagnostic::builder(SANDBOX_002, Severity::Blocking)
                .why(format!(
                    "{} is bubblewrap {version}; the launcher needs at least \
                     {MIN_BWRAP_VERSION}{note}",
                    program.path().display()
                ))
                .fix(fix)
                .build());
        }
        Self::probe_user_namespaces(program)?;
        Ok(Self {
            passed_over: program.passed_over().cloned(),
            ..Self::unchecked(program.path(), version, paths)
        })
    }

    /// Ein Backend ohne jede Prüfung. Für Tests und für Aufrufer, die die
    /// Prüfungen selbst gemacht haben.
    #[must_use]
    pub fn unchecked(program: impl Into<PathBuf>, version: Version, paths: Paths) -> Self {
        Self {
            program: program.into(),
            version: Some(version),
            not_found: None,
            paths,
            passed_over: None,
        }
    }

    /// Ohne Prüfung, mit `bwrap` aus `PATH`: der Rückfall, wenn
    /// [`Self::detect`] scheitert und trotzdem ein Plan gezeigt werden soll
    /// (HUM-323, dieselbe Form wie [`crate::SeatbeltBackend::fallback`]). Eine
    /// Fassung hat er nicht. Was von ihr abhängt, sagt der Befund aus
    /// [`Self::because`].
    #[must_use]
    pub fn fallback(paths: Paths) -> Self {
        Self {
            program: PathBuf::from("bwrap"),
            version: None,
            not_found: None,
            paths,
            passed_over: None,
        }
    }

    /// Der Rückfall mit dem Befund, an dem [`Self::detect`] scheiterte.
    #[must_use]
    pub fn because(mut self, found: &Diagnostic) -> Self {
        self.not_found = Some(Box::new(found.clone()));
        self
    }

    /// Warum es keine Fassung gibt.
    fn why_no_version(&self) -> Diagnostic {
        self.not_found.as_deref().cloned().unwrap_or_else(|| {
            Diagnostic::builder(SANDBOX_001, Severity::Blocking)
                .why("no bwrap was looked for, so its version is not known")
                .build()
        })
    }

    /// Das Programm, das startet.
    #[must_use]
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Die gefundene Fassung; der Rückfall hat keine.
    #[must_use]
    pub const fn version(&self) -> Option<Version> {
        self.version
    }

    /// Die Fassung als Text, für den Zwischenspeicher des Probestarts
    /// (HUM-436).
    #[must_use]
    pub fn tool_version(&self) -> String {
        self.version
            .map(|version| version.to_string())
            .unwrap_or_default()
    }

    /// Die Pfade, gegen die geplant wird.
    #[must_use]
    pub const fn paths(&self) -> &Paths {
        &self.paths
    }

    /// Sucht `bwrap` in `PATH` der übergebenen Umgebung, nie in der des
    /// Prozesses; ohne `PATH` in `/usr/local/bin:/usr/bin:/bin`. Es
    /// zählt das erste, das dieses Konto nicht ändern kann ([`find_tool`]).
    ///
    /// # Errors
    ///
    /// `SANDBOX_001`, wenn kein solches `bwrap` dort liegt.
    pub fn find_program(env: &Env) -> Result<SystemTool, Diagnostic> {
        let path = env.non_empty("PATH").unwrap_or(DEFAULT_PATH);
        find_tool(path, "bwrap").map_err(|none| {
            let install = FixAction::CopyCommand(install_command().to_owned());
            let why = if none.passed_over.is_some() {
                format!("{none}; looked in PATH={path}")
            } else {
                format!("no executable bwrap in PATH={path}; bubblewrap is not installed")
            };
            Diagnostic::builder(SANDBOX_001, Severity::Blocking)
                .why(why)
                .maybe_fix((!none.because_of_root()).then_some(install))
                .docs("https://github.com/containers/bubblewrap")
                .build()
        })
    }

    /// Fragt `bwrap --version`.
    ///
    /// # Errors
    ///
    /// `SANDBOX_001`, wenn das Programm nicht läuft.
    pub fn query_version(program: &SystemTool) -> Result<Version, Diagnostic> {
        let output = program
            .command()
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .map_err(|err| {
                Diagnostic::builder(SANDBOX_001, Severity::Blocking)
                    .why(format!(
                        "cannot run {} --version: {err}",
                        program.path().display()
                    ))
                    .fix(FixAction::CopyCommand(install_command().to_owned()))
                    .build()
            })?;
        let text = String::from_utf8_lossy(&output.stdout);
        Ok(Version::parse(text.trim()))
    }

    /// Startet `bwrap --unshare-user … /bin/true` und liest, ob der Kernel
    /// unprivilegierte Nutzer-Namensräume erlaubt.
    ///
    /// Nur die bekannten Fehlerbilder von `bwrap` (`setting up uid map`,
    /// `Creating new namespace failed`, `No permissions to create a new
    /// namespace`, unter `AppArmor` `Failed RTM_NEWADDR`) sind ein Befund; scheitert die Probe aus einem anderen
    /// Grund, entscheidet der echte Start, nicht die Probe.
    ///
    /// # Errors
    ///
    /// `SANDBOX_058`, wenn `AppArmor` sie sperrt, sonst `SANDBOX_003`.
    pub fn probe_user_namespaces(program: &SystemTool) -> Result<(), Diagnostic> {
        let output = program
            .command()
            .args([
                "--unshare-user",
                "--unshare-pid",
                "--unshare-net",
                "--die-with-parent",
                "--ro-bind",
                "/usr",
                "/usr",
                "--ro-bind-try",
                "/bin",
                "/bin",
                "--ro-bind-try",
                "/lib",
                "/lib",
                "--ro-bind-try",
                "/lib64",
                "/lib64",
                "--ro-bind-try",
                "/etc/ld.so.cache",
                "/etc/ld.so.cache",
                "--",
                "/bin/true",
            ])
            .stdin(Stdio::null())
            .output();
        let Ok(output) = output else {
            // Ob es läuft, hat `query_version` schon beantwortet.
            return Ok(());
        };
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if is_userns_failure(&stderr) {
            return Err(userns_diagnostic(stderr.trim()));
        }
        Ok(())
    }

    /// Der Aufruf, mit dem eine Sandbox startet: `program` mit leerer
    /// Umgebung. `--version` und die Probe gehen über [`SystemTool::command`],
    /// das dieselbe leere Umgebung gibt.
    #[must_use]
    pub fn scrubbed_command(program: &Path) -> Command {
        let mut command = Command::new(program);
        command.env_clear();
        command
    }

    /// `sandbox.min_bwrap_version` des Profils gegen die gefundene Fassung.
    ///
    /// # Errors
    ///
    /// `SANDBOX_002`, wenn `bwrap` älter ist.
    fn check_profile_version(&self, profile: &SandboxProfile) -> Result<(), Diagnostic> {
        let required = Version::parse(&profile.sandbox.min_bwrap_version);
        // Der Rückfall zeigt den Plan; gestartet wird er nie.
        if let Some(version) = self.version
            && version < required
        {
            let (note, fix) = beside_an_old_bwrap(self.passed_over.as_ref());
            return Err(Diagnostic::builder(SANDBOX_002, Severity::Blocking)
                .why(format!(
                    "{} is bubblewrap {}; profile {:?} needs at least {}{note}",
                    self.program.display(),
                    version,
                    profile.name,
                    profile.sandbox.min_bwrap_version
                ))
                .fix(fix)
                .build());
        }
        Ok(())
    }

    /// Die Bedingungen einer Wegwerf-Sandbox (HUM-350): `bwrap` kennt
    /// `--overlay`, und die Sandbox sieht das Projekt schreibbar, sonst gäbe
    /// es nichts zu verwerfen.
    ///
    /// # Errors
    ///
    /// `SANDBOX_030`, wenn eine fehlt.
    fn check_overlay(&self, request: &PlanRequest<'_>) -> Result<(), Diagnostic> {
        match &request.options.disposable {
            None => Ok(()),
            Some(DisposableLayer::Overlay(_)) => {
                self.overlay_support(request.profile, request.session)
            }
            Some(DisposableLayer::Clone(clone)) => {
                Err(Diagnostic::builder(SANDBOX_030, Severity::Blocking)
                    .why(format!(
                        "a working copy under bubblewrap is an overlay over the project, \
                         not the clone {}; the caller chose the layer of another backend",
                        clone.display()
                    ))
                    .build())
            }
        }
    }

    /// Fassung von `bwrap` und Schreibbarkeit des Projekts; siehe
    /// [`SandboxBackend::disposable_support`].
    fn overlay_support(
        &self,
        profile: &SandboxProfile,
        session: &SessionContext,
    ) -> Result<(), Diagnostic> {
        if profile.effective_work_mode(session.work_mode) != WorkMode::Rw {
            return Err(read_only_work(profile, session));
        }
        let version = self.version.ok_or_else(|| self.why_no_version())?;
        if version < crate::disposable::MIN_OVERLAY_VERSION {
            let (note, fix) = beside_an_old_bwrap(self.passed_over.as_ref());
            return Err(Diagnostic::builder(SANDBOX_030, Severity::Blocking)
                .why(format!(
                    "{} is bubblewrap {}; a working copy needs --overlay, which came \
                     with bubblewrap {}{note}",
                    self.program.display(),
                    version,
                    crate::disposable::MIN_OVERLAY_VERSION
                ))
                .fix(fix)
                .build());
        }
        Ok(())
    }

    /// Was der Rechner für das Overlay können muss, über `bwrap` hinaus
    /// (HUM-357): ein Kernel, der overlayfs ohne Rechte einhängt, und ein
    /// `bwrap`, das nicht setuid installiert ist (bubblewrap lehnt
    /// `--overlay` im setuid-Betrieb ab). Liest nur; hält keinen Deskriptor.
    #[cfg(target_os = "linux")]
    fn overlay_host_support(&self) -> Result<(), Diagnostic> {
        let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        if !crate::disposable::kernel_allows_overlay(&release) {
            return Err(Diagnostic::builder(SANDBOX_030, Severity::Blocking)
                .why(format!(
                    "the kernel is {:?}; an unprivileged overlay needs Linux {}.{} or newer",
                    release.trim(),
                    crate::disposable::MIN_OVERLAY_KERNEL.0,
                    crate::disposable::MIN_OVERLAY_KERNEL.1
                ))
                .fix(FixAction::ChangeSetting {
                    key: "sandbox.mode".to_owned(),
                    value: "direct".to_owned(),
                })
                .build());
        }
        let setuid = std::fs::metadata(&self.program)
            .is_ok_and(|meta| meta.permissions().mode() & 0o4000 != 0);
        if setuid {
            return Err(Diagnostic::builder(SANDBOX_030, Severity::Blocking)
                .why(format!(
                    "{} is installed setuid root, and bubblewrap refuses --overlay in setuid \
                     mode",
                    self.program.display()
                ))
                .fix(FixAction::ChangeSetting {
                    key: "sandbox.mode".to_owned(),
                    value: "direct".to_owned(),
                })
                .build());
        }
        Ok(())
    }

    pub(crate) fn check_work_dir(
        profile: &SandboxProfile,
        session: &SessionContext,
    ) -> Result<(), Diagnostic> {
        let work = session.work_src.as_path();
        let shown = work.display();
        if !work.is_absolute() {
            return Err(work_dir_diagnostic(format!(
                "the project folder {shown} is not an absolute path"
            )));
        }
        let meta = std::fs::metadata(work).map_err(|err| {
            work_dir_diagnostic(format!("the project folder {shown} does not exist: {err}"))
        })?;
        if !meta.is_dir() {
            return Err(work_dir_diagnostic(format!(
                "the project folder {shown} is not a directory"
            )));
        }
        if profile.effective_work_mode(session.work_mode) == WorkMode::Rw
            && access(work, Access::WRITE_OK).is_err()
        {
            return Err(Diagnostic::builder(SANDBOX_005, Severity::Blocking)
                .why(format!(
                    "the project folder {shown} is not writable, but sandbox.work_mode is rw"
                ))
                .fix(FixAction::RemountReadOnly(work.to_path_buf()))
                .build());
        }
        Ok(())
    }

    /// Öffnet eine Mount-Quelle einmal und hält sie als Deskriptor (HUM-263).
    ///
    /// `whence` nennt die Quelle im `why`, zum Beispiel `sandbox.work_dir`.
    ///
    /// # Errors
    ///
    /// `SANDBOX_006`, wenn die Quelle fehlt, nicht von der verlangten Art ist
    /// oder zwischen Auflösen und Öffnen getauscht wurde.
    fn pin(source: &Path, kind: SourceKind, whence: &str) -> Result<PinnedSource, Diagnostic> {
        PinnedSource::open(source, kind).map_err(|why| {
            Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                .why(format!(
                    "{whence}: {why}; a mount source is opened once and mounted as opened, \
                     so a source that cannot be opened is not mounted"
                ))
                .build()
        })
    }

    /// Wie `bwrap` einen geöffneten Deskriptor bekommt, nach seiner Fassung.
    fn source_fd(&self, pinned: &PinnedSource) -> SourceFd {
        if self
            .version
            .is_some_and(|version| version >= BIND_FD_VERSION)
        {
            SourceFd::BindFd(pinned.raw_fd())
        } else {
            SourceFd::ProcSelf(pinned.raw_fd())
        }
    }

    fn check_proxy_socket(&self, session: &SessionContext) -> Result<(), Diagnostic> {
        Self::check_proxy_socket_in(&self.paths, session)
    }

    /// [`Self::check_proxy_socket`] for any backend: the socket of these
    /// paths, 0600, from the proxy directory and nowhere else (HUM-323).
    pub(crate) fn check_proxy_socket_in(
        paths: &Paths,
        session: &SessionContext,
    ) -> Result<(), Diagnostic> {
        let socket = session.proxy_socket_src.as_path();
        let shown = socket.display();
        let meta = std::fs::symlink_metadata(socket).map_err(|err| {
            placeholder_diagnostic(format!(
                "proxy socket {shown} is missing: {err}; the background service binds it before \
                 the sandbox starts"
            ))
        })?;
        if !meta.file_type().is_socket() {
            return Err(placeholder_diagnostic(format!(
                "proxy socket {shown} is not a Unix socket"
            )));
        }
        // Eine Tür für genau einen: der Daemon legt den Socket mit 0600 an
        // (`humanitl_config::FILE_MODE`); einer, den Gruppe oder Welt öffnen
        // dürfen, wird nicht eingehängt.
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                .why(format!(
                    "proxy socket {shown} has mode {mode:04o}; the one door into the sandbox must be 0600, owned by the background service's user"
                ))
                .build());
        }
        // Nur die Datei aus dem Proxy-Verzeichnis, nie eine andere: der
        // gRPC-Socket daneben ist die Steuer-API (HUM-013).
        let dir = normalize(&paths.proxy_socket_dir());
        let written = normalize(socket);
        if !socket.is_absolute() || !written.starts_with(&dir) || written == dir {
            return Err(Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                .why(format!(
                    "proxy socket {shown} is outside {}; only a socket file from the proxy directory is mounted into the sandbox",
                    dir.display()
                ))
                .build());
        }
        Ok(())
    }

    pub(crate) fn check_regular_file(path: &Path, what: &str) -> Result<(), Diagnostic> {
        let shown = path.display();
        let meta = std::fs::metadata(path)
            .map_err(|err| placeholder_diagnostic(format!("{what} {shown} is missing: {err}")))?;
        if !meta.is_file() {
            return Err(placeholder_diagnostic(format!(
                "{what} {shown} is not a regular file"
            )));
        }
        Ok(())
    }

    pub(crate) fn check_shim(session: &SessionContext) -> Result<(), Diagnostic> {
        let shim = session.shim_src.as_path();
        Self::check_regular_file(shim, "shim binary")?;
        if access(shim, Access::EXEC_OK).is_err() {
            return Err(placeholder_diagnostic(format!(
                "shim binary {} is not executable",
                shim.display()
            )));
        }
        Ok(())
    }

    /// Die `tmpfs`-Pfade unter `/work`, über denen **kein** `tmpfs` liegt
    /// (HUM-043).
    ///
    /// **Die Entscheidung, die HUM-043 offen ließ.** `bwrap` hängt nur über
    /// einen Mountpoint ein, den es gibt, und [`Self::present_under_work`]
    /// rendert ein `--tmpfs` unter `/work` deshalb nur für einen Pfad, den es
    /// auf dem Host als Verzeichnis gibt: Sonst legte `bwrap` ihn selbst an,
    /// auf `rw` als leeres Verzeichnis im Projekt des Nutzers, auf `ro` gar
    /// nicht — dort scheiterte der Start mit `EROFS`. Daraus folgt eine Lücke:
    /// Ohne `.git/hooks` auf dem Host liegt kein `tmpfs` darüber, und ein
    /// `pre-commit`, den der Agent schreibt, landet im Projekt.
    ///
    /// Von den beiden Wegen, die das Issue zur Wahl stellte, nimmt Humanitl den
    /// zweiten: **melden statt anlegen.** Drei Gründe:
    ///
    /// - Ein `.idea/` oder `.vscode/`, das Humanitl erfindet, lässt die
    ///   Werkzeugkette des Nutzers glauben, das Projekt sei dafür eingerichtet;
    ///   ein `.git/` in einem Verzeichnis ohne Repository bringt Git aus dem
    ///   Tritt, das dann ein kaputtes Repository sieht statt keines.
    /// - Die Invariante bleibt einfach: Der Daemon schreibt nicht in das
    ///   Projekt des Nutzers, und zwar auch kein leeres Verzeichnis. Seit
    ///   HUM-037 ist das geprüft (`opencode_adapter.rs`,
    ///   `the_briefing_leaves_the_project_directory_byte_identical`).
    /// - Ein Werkzeug, das erst ein `.git/` anlegt und dann behauptet, es habe
    ///   nichts angefasst, wäre keines.
    ///
    /// Die Lücke bleibt damit offen, aber sie bleibt auch sichtbar, und das ist
    /// genau die Bauweise dieses Kanals (BACKLOG.md 4.2): Was der Agent in ein
    /// Verzeichnis schreibt, das es vorher nicht gab, ist im Diff des Laufs
    /// eine **neue** Datei und steht als solche in der Zusammenfassung. Die
    /// Liste hier geht denselben Weg und nennt die Pfade, über denen die Maske
    /// diesmal nicht lag.
    ///
    /// Die Liste umfasst **beide** Arten von Überdeckung: die `tmpfs` aus
    /// `mounts.tmpfs` und die Masken aus [`SandboxProfile::effective_masked_files`].
    /// Für eine fehlende Maske gilt dasselbe wie für ein fehlendes Verzeichnis:
    /// Ohne die Datei auf dem Host rendert der Launcher kein `--ro-bind-data`,
    /// und ein `.pre-commit-config.yaml`, das der Agent neu anlegt, läuft beim
    /// nächsten Commit.
    ///
    /// Die Pfade kommen **relativ zum Projektverzeichnis** zurück, in demselben
    /// Raum wie die Einträge des Schnappschusses; nur so lässt sich eine
    /// Änderung einem ungeschützten Pfad zuordnen
    /// (`summary::SessionSummary::set_unprotected`).
    pub(crate) fn unprotected_under_work(
        profile: &SandboxProfile,
        present: &BTreeSet<PathBuf>,
    ) -> Vec<PathBuf> {
        let work_dst = profile.mounts.work.dst.as_path();
        profile
            .mounts
            .tmpfs
            .iter()
            .cloned()
            .chain(profile.effective_masked_files())
            .filter(|path| !present.contains(path))
            .filter_map(|path| {
                path.strip_prefix(work_dst)
                    .ok()
                    .filter(|rel| !rel.as_os_str().is_empty())
                    .map(Path::to_path_buf)
            })
            .collect()
    }

    /// Die Pfade unter `/work` (Sandbox-Sicht), die es im Projekt gibt: ein
    /// Verzeichnis je `mounts.tmpfs` darunter, eine Datei je Maske.
    pub(crate) fn present_under_work(
        profile: &SandboxProfile,
        work_src: &Path,
    ) -> BTreeSet<PathBuf> {
        let work_dst = profile.mounts.work.dst.as_path();
        let mut present = BTreeSet::new();
        for path in &profile.mounts.tmpfs {
            if let Ok(rel) = path.strip_prefix(work_dst)
                && !rel.as_os_str().is_empty()
                && work_src.join(rel).is_dir()
            {
                present.insert(path.clone());
            }
        }
        for path in profile.effective_masked_files() {
            if let Ok(rel) = path.strip_prefix(work_dst)
                && !rel.as_os_str().is_empty()
                && work_src.join(rel).is_file()
            {
                present.insert(path);
            }
        }
        present
    }

    /// Die Masken im Projekt, deren Pfad auf dem Host ein Verweis ist (GitHub
    /// #346): Ihr Name selbst ist ungeschützt, denn der Agent kann den Verweis
    /// ersetzen; die Maske liegt auf dem, was der Verweis zeigt, oder entfällt,
    /// wenn er aus dem Projekt hinaus zeigt, und dann sagt es eine Warnung.
    fn linked_in_work(
        profile: &SandboxProfile,
        moved: &crate::bwrap_mounts::Retargets,
        mut unprotected: Vec<PathBuf>,
        warnings: &mut Vec<Diagnostic>,
    ) -> Vec<PathBuf> {
        let work_dst = profile.mounts.work.dst.as_path();
        for (target, to) in moved {
            let Ok(rel) = target.strip_prefix(work_dst) else {
                continue;
            };
            if rel.as_os_str().is_empty() {
                continue;
            }
            if to.is_none() {
                warnings.push(crate::trust_store::dropped_mask(target));
            }
            if !unprotected.iter().any(|known| known == rel) {
                unprotected.push(rel.to_path_buf());
            }
        }
        unprotected
    }

    /// Ein memfd je Datei des Agent-Adapters, mit ihrem Ziel in der Sandbox.
    ///
    /// # Errors
    ///
    /// `SANDBOX_006`, wenn eine Datei unter `/work` liegen soll — Humanitl
    /// schreibt nicht in ein Repository, das ihm nicht gehört — oder wenn sie
    /// ein Ziel belegt, das die Sandbox selbst setzt (Proxy-Socket, CA, Shim,
    /// Identitätsdateien, `/proc`, `/sys`, `/dev`, `/run/humanitl`).
    /// `SANDBOX_011`, wenn ein memfd nicht anzulegen ist. `AGENT_013`, wenn in
    /// der Kopie aus dem Depot ein Verweis oder Verzeichnis im Weg liegt.
    fn agent_file_fds(session: &SessionContext) -> Result<AgentFileFds, Diagnostic> {
        Self::check_agent_files(session)?;
        session.agent_depot.clear_targets(&session.files)?;
        let fds = session
            .files
            .iter()
            .map(|file| Self::sealed_memfd(AGENT_FILE_MEMFD_NAME, &file.content))
            .collect::<Result<Vec<OwnedFd>, Diagnostic>>()?;
        let targets = fds
            .iter()
            .zip(&session.files)
            .map(|(fd, file)| (fd.as_raw_fd(), file.dst.clone()))
            .collect();
        Ok((fds, targets))
    }

    /// Das Home und das Konfigurationsverzeichnis des Agenten, mit der
    /// Wegwerf-Schicht des Starts ([`SandboxProfile::check_agent_dirs`]).
    ///
    /// # Errors
    ///
    /// `SANDBOX_006`, wenn eines an einem Ort liegt, den die Sandbox nur
    /// lesbar hält.
    fn check_agent_dirs(request: &PlanRequest<'_>) -> Result<(), Diagnostic> {
        let inputs = LaunchInputs::preview().with_overlay(request.options.overlay().cloned());
        request.profile.check_agent_dirs(request.session, &inputs)
    }

    /// Wohin die Dateien des Agent-Adapters wollen, für jedes Backend gleich
    /// (HUM-433): nie unter `/work` und nie auf ein Ziel, das die Sandbox
    /// selbst setzt. Erlaubt ist allein das Innere der Kopie der Konfiguration
    /// aus dem Depot, wenn diese Sitzung eine hat (GitHub #303).
    ///
    /// # Errors
    ///
    /// `SANDBOX_006` wie [`Self::agent_file_fds`].
    pub(crate) fn check_agent_files(session: &SessionContext) -> Result<(), Diagnostic> {
        let inside = crate::agent::files_inside_work(&session.files, Path::new(WORK_DST));
        if let Some(first) = inside.first() {
            return Err(Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                .why(format!(
                    "the agent adapter wants to write {} into the project folder {WORK_DST}; \
                     adapter files live outside it",
                    first.display()
                ))
                .build());
        }
        let reserved = crate::agent::files_on_reserved_targets(&session.files)
            .into_iter()
            .find(|dst| !session.agent_depot.in_copy(dst));
        if let Some(first) = reserved {
            return Err(Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                .why(format!(
                    "the agent adapter wants to put a file at {}, a target the sandbox sets \
                     itself; its file would come later in the argument list and cover it",
                    first.display()
                ))
                .build());
        }
        Ok(())
    }

    /// Ein versiegeltes memfd mit diesem Inhalt, Leseposition am Anfang
    /// ([`crate::platform::sealed_memfd`]); ein Fehler ist `SANDBOX_011`.
    fn sealed_memfd(name: &str, content: &[u8]) -> Result<OwnedFd, Diagnostic> {
        crate::platform::sealed_memfd(name, content).map_err(placeholder_diagnostic)
    }

    /// Was die Zeile vom Agent-Depot braucht (HUM-518): die geöffneten
    /// Quellen der Einhängung und die Masken über Host-Installationen,
    /// einmal bestimmt, mit einem eigenen leeren memfd je Datei.
    ///
    /// # Errors
    ///
    /// `SANDBOX_011`, wenn sich ein memfd nicht anlegen lässt.
    fn depot_inputs(
        &self,
        session: &SessionContext,
        pinned: &PinnedMounts,
    ) -> Result<(crate::bwrap_args::DepotInputs, Vec<OwnedFd>), Diagnostic> {
        let masks = session.agent_depot.masks();
        let fds = masks
            .iter()
            .filter(|mask| !mask.dir)
            .map(|_| Self::sealed_memfd(MASK_MEMFD_NAME, b""))
            .collect::<Result<Vec<OwnedFd>, Diagnostic>>()?;
        let inputs = crate::bwrap_args::DepotInputs {
            program: pinned.depot.as_ref().map(|(dir, _)| self.source_fd(dir)),
            scratch: pinned
                .depot
                .as_ref()
                .and_then(|(_, scratch)| scratch.as_ref())
                .map(|scratch| self.source_fd(scratch)),
            masks: Some(masks),
            mask_fds: fds.iter().map(AsRawFd::as_raw_fd).collect(),
        };
        Ok((inputs, fds))
    }

    /// Die drei Identitätsdateien als versiegelte memfds: `passwd`, `group`,
    /// `hosts`.
    fn identity_memfds(
        profile: &SandboxProfile,
    ) -> Result<(OwnedFd, OwnedFd, OwnedFd), Diagnostic> {
        let identity = profile.identity_files(
            rustix::process::getuid().as_raw(),
            rustix::process::getgid().as_raw(),
        );
        Ok((
            Self::sealed_memfd("humanitl-passwd", identity.passwd.as_bytes())?,
            Self::sealed_memfd("humanitl-group", identity.group.as_bytes())?,
            Self::sealed_memfd("humanitl-hosts", identity.hosts.as_bytes())?,
        ))
    }

    fn already_launched(plan: &LaunchPlan) -> Diagnostic {
        Diagnostic::builder(SANDBOX_012, Severity::Blocking)
            .why(format!(
                "the plan for session {} was already launched; a plan carries one report pipe and starts one sandbox",
                plan.session
            ))
            .build()
    }
}

impl BwrapBackend {
    /// Eine Pipe, deren Schreibseite `bwrap` erbt: Sie liegt deshalb über den
    /// Standardströmen (`inherit.rs`). `name` steht im Befund.
    pub(crate) fn inherited_pipe(name: &str) -> Result<(PipeReader, OwnedFd), Diagnostic> {
        let (reader, writer) = std::io::pipe().map_err(|err| {
            placeholder_diagnostic(format!("cannot create the {name} pipe: {err}"))
        })?;
        let writer = above_stdio(OwnedFd::from(writer)).map_err(|err| {
            placeholder_diagnostic(format!("cannot place the {name} pipe: {err}"))
        })?;
        Ok((reader, writer))
    }

    /// The door for further shells (HUM-299) as `(daemon's end, shim's
    /// end)`, like the controlling terminal only at the daemon's own
    /// pseudo-terminal: a sandbox that runs without the daemon has nobody to
    /// ask for a shell. The shim's end lies above the standard streams
    /// (`inherit.rs`). In the stream mode (HUM-443) it is a stream pair that
    /// carries the agent's terminal as well, with the terminal's size as its
    /// first frame.
    pub(crate) fn shell_door(
        options: &crate::LaunchOptions,
    ) -> Result<(Option<crate::shell::DoorSeed>, Option<OwnedFd>), Diagnostic> {
        let Some((cols, rows)) = options.stdio.pty_size() else {
            return Ok((None, None));
        };
        let stream = options.terminal == crate::TerminalTransport::Stream;
        let pair = if stream {
            crate::shell::stream_pair(cols, rows)
        } else {
            crate::shell::pair()
        };
        let (daemon_end, shim_end) = pair.map_err(|err| {
            placeholder_diagnostic(format!("cannot create the door for further shells: {err}"))
        })?;
        let shim_end = above_stdio(shim_end).map_err(|err| {
            placeholder_diagnostic(format!("cannot place the door for further shells: {err}"))
        })?;
        let seed = if stream {
            crate::shell::DoorSeed::Stream(daemon_end)
        } else {
            crate::shell::DoorSeed::Socket(daemon_end)
        };
        Ok((Some(seed), Some(shim_end)))
    }
}

impl SandboxBackend for BwrapBackend {
    fn name(&self) -> &'static str {
        "bwrap"
    }

    fn isolation(&self) -> IsolationLevel {
        IsolationLevel::Namespaces
    }

    /// `bwrap` kennt `--overlay`, die Sandbox sieht das Projekt schreibbar,
    /// und das Laufzeitverzeichnis aus den Pfaden des Backends, unter dem die
    /// obere Schicht entstünde, liegt auf tmpfs.
    fn disposable_support(&self, request: &PlanRequest<'_>) -> Result<(), Diagnostic> {
        #[cfg(target_os = "linux")]
        {
            self.overlay_support(request.profile, request.session)?;
            self.overlay_host_support()?;
            crate::disposable::probe_layer_dir(
                &self
                    .paths
                    .runtime_dir()
                    .path
                    .join(crate::disposable::DISPOSABLE_DIR),
            )
        }
        // Das Overlay gibt es nur unter Linux (HUM-350).
        #[cfg(not(target_os = "linux"))]
        {
            let _ = request;
            Err(crate::disposable::unsupported())
        }
    }

    /// Die Zeile mit den festen Nummern der Vorschau
    /// ([`LaunchInputs::preview_with_agent_files`]), alles unter `/work` als
    /// vorhanden angenommen, die Quellen per Pfad. Die Tabelle entsteht beim
    /// Übersetzen mit ([`SandboxProfile::to_bwrap_line`]); die Umgebung ist
    /// die der `--setenv` in der Zeile.
    fn preview(&self, request: &PlanRequest<'_>) -> PlanPreview {
        let PlanRequest {
            profile,
            session,
            options,
        } = *request;
        let inputs = LaunchInputs::preview_with_agent_files(
            session.files.iter().map(|file| file.dst.clone()),
        )
        // Wie im Plan: Ein Terminal bekommt nur ein Start am eigenen
        // Pseudoterminal (HUM-280).
        .with_controlling_terminal(options.stdio.pty_size().is_some())
        .with_overlay(options.overlay().cloned());
        let line = profile.to_bwrap_line(session, &inputs);
        let mut argv = vec![self.program.clone().into_os_string()];
        argv.extend(line.args);
        PlanPreview {
            argv,
            policy: line.policy,
            env: profile.effective_env(session, inputs.report_fd),
            backend_env: Vec::new(),
            // Eins weiter: `argv[0]` ist das Programm.
            argv_env: after_program(line.env_values),
            policy_text: None,
            door: Door::SocketFile {
                host: session.proxy_socket_src.clone(),
                sandbox: profile.network.proxy_socket_dst.clone(),
            },
            limits: ResourceLimits::default(),
        }
    }

    /// Prüft und plant.
    ///
    /// # Errors
    ///
    /// - `SANDBOX_006`: eine Quelle des Profils, das Projektverzeichnis oder
    ///   der Proxy-Socket verletzt die [`MountPolicy`], oder das
    ///   Projektverzeichnis oder ein Eintrag aus `mounts.extra_ro` und
    ///   `mounts.extra_rw` lässt sich nicht als Deskriptor öffnen, fehlt oder
    ///   wurde beim Öffnen getauscht (HUM-263), oder `HOME` oder
    ///   `XDG_CONFIG_HOME` zeigt an einen Ort, den die Sandbox nur lesbar hält
    ///   ([`SandboxProfile::check_agent_dirs`]),
    /// - `SANDBOX_002`: `bwrap` ist älter als `sandbox.min_bwrap_version`,
    /// - `SANDBOX_005`: das Projektverzeichnis fehlt, ist keines oder ist bei
    ///   `rw` nicht beschreibbar,
    /// - `SANDBOX_011`: Proxy-Socket, CA-Zertifikat, CA-Bundle oder Shim
    ///   fehlen, oder memfds und Pipes ließen sich nicht anlegen.
    fn plan(&self, request: &PlanRequest<'_>) -> Result<LaunchPlan, Diagnostic> {
        let PlanRequest {
            profile,
            session,
            options,
        } = *request;
        // The one guard of the agent depot, before anything else (HUM-518).
        crate::agent::depot::guard::check(request)?;
        let policy = MountPolicy::from_paths(&self.paths);
        profile.validate_with(&policy)?;
        self.check_profile_version(profile)?;
        self.check_overlay(request)?;
        Self::check_work_dir(profile, session)?;
        crate::agent::depot::guard::work_place(&policy, session, &session.work_src)?;
        Self::check_agent_dirs(request)?;
        // Ab hier zählt der Deskriptor, nicht mehr der Pfad (HUM-263): Die
        // Politik prüft den Ort, an dem das Geöffnete liegt, und `bwrap`
        // bindet genau diesen Deskriptor. Ein Tausch des Pfades zwischen hier
        // und dem Einhängen erreicht die Sandbox nicht mehr. Die Prüfung oben
        // bleibt für den geschriebenen Pfad und für die genaueren Befunde.
        let pinned = PinnedMounts::open(&policy, request)?;
        self.check_proxy_socket(session)?;
        Self::check_regular_file(&session.ca_cert_src, "CA certificate")?;
        Self::check_regular_file(&session.ca_bundle_src, "CA bundle")?;
        Self::check_shim(session)?;

        // Die Deskriptoren, in der Reihenfolge, in der sie vererbt werden:
        // die zwei Pipes, die drei Identitätsdateien, dann eine Maske je
        // Eintrag von `masks_to_render`, jede mit ihrem eigenen memfd, die
        // Adapter-Dateien und zuletzt die geöffneten Verzeichnisse (HUM-263).
        let (report_reader, report_writer) = Self::inherited_pipe("report")?;
        let (status_reader, status_writer) = Self::inherited_pipe("status")?;
        let (passwd, group, hosts) = Self::identity_memfds(profile)?;
        let mut warnings = profile.unmask_diagnostics();
        // Über den Deskriptor, nicht über den Pfad: Gerendert werden Masken
        // für das Verzeichnis, das eingehängt wird.
        let present = Self::present_under_work(profile, &pinned.work.proc_path());
        let unprotected = Self::unprotected_under_work(profile, &present);
        if let Some(diagnostic) = crate::worktree::resolution_diagnostic() {
            warnings.push(diagnostic);
        }
        let masks = profile
            .masks_to_render(Some(&present))
            .iter()
            .map(|_| Self::sealed_memfd(MASK_MEMFD_NAME, b""))
            .collect::<Result<Vec<OwnedFd>, Diagnostic>>()?;

        let (agent_fds, agent_files) = Self::agent_file_fds(session)?;
        let (depot, host_mask_fds) = self.depot_inputs(session, &pinned)?;
        let (work_dir, read_only, writable) = pinned.sources(self);
        let door = ShimDoor::new(options.stdio, Self::shell_door(options)?);

        let inputs = LaunchInputs {
            masks: MaskFds::Each(masks.iter().map(AsRawFd::as_raw_fd).collect()),
            identity: Some(IdentityFds {
                passwd: passwd.as_raw_fd(),
                group: group.as_raw_fd(),
                hosts: hosts.as_raw_fd(),
            }),
            report_fd: Some(report_writer.as_raw_fd()),
            status_fd: Some(status_writer.as_raw_fd()),
            present_under_work: Some(present),
            agent_files,
            work_dir: Some(work_dir),
            extra_ro: read_only,
            extra_rw: writable,
            session_ro: pinned.session_sources(self),
            agent_program: pinned.agent.as_ref().map(|agent| self.source_fd(agent)),
            controlling_terminal: door.controlling_terminal,
            control_fd: door.control_fd,
            control_stream_fd: door.control_stream_fd,
            overlay: options.overlay().cloned(),
            pins_fd: None,
            depot,
            // Löst `line_with_pins` gegen den Host auf (GitHub #346).
            trust_targets: None,
            retargets: std::collections::BTreeMap::new(),
        };
        let env = profile.effective_env(session, inputs.report_fd);
        let (line, pins, moved) =
            crate::bwrap_mounts::line_with_pins(profile, session, &pinned, inputs)?;
        let mut argv = vec![self.program.clone().into_os_string()];
        argv.extend(line.args);

        let mut inherit = vec![report_writer, status_writer, passwd, group, hosts];
        inherit.extend(masks.into_iter().chain(agent_fds).chain(host_mask_fds));
        inherit.extend(pinned.into_fds());
        inherit.extend(door.shim_end.into_iter().chain([pins]));
        let fds = inherit
            .iter()
            .map(|fd| (fd.as_raw_fd(), fd.as_raw_fd()))
            .collect();
        Ok(LaunchPlan {
            session_dir: None,
            argv,
            // Eins weiter: `argv[0]` ist das Programm.
            argv_env: after_program(line.env_values),
            env,
            fds,
            files: session.files.clone(),
            session: session.session,
            profile: profile.name.clone(),
            // Vor `warnings`: Die Masken über Verweise ergänzen beide.
            unprotected: Self::linked_in_work(profile, &moved, unprotected, &mut warnings),
            warnings,
            env_delivery: EnvDelivery::Argv,
            program_env: Vec::new(),
            stdio: options.stdio,
            report_timeout: options.effective_report_timeout(),
            teardown: Teardown::Process,
            program: self.program.clone(),
            once: Mutex::new(Some(LaunchOnce {
                inherit,
                report: report_reader,
                status: Some(status_reader),
                output_sink: options.output_sink.clone(),
                shells: door.seed,
                detached: None,
            })),
        })
    }

    /// Startet den Plan in einem eigenen Thread und wartet höchstens
    /// [`EARLY_EXIT_WINDOW`] auf ein frühes Ende oder die erste Zeile des
    /// Shim-Berichts.
    ///
    /// # Errors
    ///
    /// - `SANDBOX_001`: `bwrap` ließ sich nicht ausführen,
    /// - `SANDBOX_003`: der Kernel erlaubt keinen Nutzer-Namensraum,
    /// - `SANDBOX_012`: `bwrap` endete innerhalb des Fensters, ohne den Befehl
    ///   gestartet zu haben (mit seiner Fehlerausgabe, wenn sie gesammelt
    ///   wurde), die Leser-Threads ließen sich nicht starten, die geerbten
    ///   Deskriptoren ließen sich nicht übergeben (HUM-263), oder der Plan
    ///   war schon gestartet.
    fn launch(&self, plan: &LaunchPlan) -> Result<SandboxHandle, Diagnostic> {
        // Der Plan des Rückfalls nennt nur den Namen und ist zum Zeigen da:
        // Gestartet wird allein ein gefundenes Programm.
        if !plan.program.is_absolute() {
            Self::detect(self.paths.clone())?;
            return Err(placeholder_diagnostic(
                "this plan names bwrap without its place and is for display only".to_owned(),
            ));
        }
        launch_plan(plan)
    }

    /// Ordnet den Bericht des Shims ([`crate::bridge_env`]) den drei Garantien zu.
    ///
    /// `no_interfaces` ist Garantie 1. Garantie 2 heißt „genau eine Tür", und
    /// das sind zwei Aussagen: `single_socket` zeigt, dass im Dateisystem der
    /// Sandbox kein Unix-Socket liegt außer dem der Bridge (der Shim läuft
    /// dafür vor dem `exec` einen begrenzten Suchlauf), `bridge_listening`
    /// zeigt, dass diese eine Tür offen ist und antwortet. Beide Zeilen
    /// stehen im Befund, und eine davon rot macht die Garantie rot; bis zum
    /// Review vom 2026-09-03 trug `bridge_listening` die Garantie allein und
    /// behauptete damit mehr, als sie belegte. Unter Linux gehören
    /// `mounts_match` und `mounts_pinned` dazu (HUM-437): Nichts ist
    /// außerhalb des Plans eingehängt, und jeder geprüfte Ordner ist der
    /// geprüfte. `seccomp_applied` und
    /// `families` zusammen sind Garantie 3. Ohne jede Zeile tragen alle drei
    /// `SANDBOX_013`.
    fn isolation_check(&self, handle: &SandboxHandle) -> Vec<CheckResult> {
        isolation_from_report(handle, handle.report_timeout())
    }
}

/// Der Anfang des Befunds einer Zeile, die der Host für einen fehlenden
/// Bericht einsetzt (die Ersatzzeile der Kernel-Stufe).
pub(crate) const NO_REPORT_REASON: &str = "no-report:";

/// The three guarantees from the shim's report, for every backend whose shim
/// writes the same five `CHECK` lines (HUM-323); see
/// [`BwrapBackend::isolation_check`](SandboxBackend::isolation_check).
pub(crate) fn isolation_from_report(handle: &SandboxHandle, timeout: Duration) -> Vec<CheckResult> {
    let started = std::time::Instant::now();
    let report = handle.wait_for_report(timeout);
    let silent = if report.checks.is_empty() {
        let mut evidence =
            no_report_evidence(timeout, started.elapsed(), &report, handle.try_wait());
        // Was `bwrap` selbst sagte, etwa „Can't mount on symlink
        // destination", gehört in den Befund (GitHub #346).
        let stderr = handle.stderr_excerpt();
        if !stderr.is_empty() {
            evidence.push_str("; the sandbox backend said: ");
            evidence.push_str(&stderr);
        }
        evidence
    } else {
        String::new()
    };
    results_of_report(&report, &silent)
}

/// Die drei Garantien aus einem gelesenen Bericht; `silent` ist der Befund,
/// wenn er keine `CHECK`-Zeile hat ([`no_report_evidence`]).
pub(crate) fn results_of_report(report: &ReportSnapshot, silent: &str) -> Vec<CheckResult> {
    // Die Kernel-Stufe schreibt für einen Gast ohne Bericht selbst eine rote
    // Zeile ([`NO_REPORT_REASON`]); sie ist kein Bericht des Shims, sondern
    // sein Fehlen, und trägt deshalb dieselbe Diagnose wie gar keine Zeile
    // (HUM-470), mit ihrem Grund.
    let stand_ins: Vec<&str> = report
        .checks
        .iter()
        .filter(|check| !check.ok && check.evidence.starts_with(NO_REPORT_REASON))
        .map(|check| check.evidence.as_str())
        .collect();
    let only_stand_ins = !report.checks.is_empty() && stand_ins.len() == report.checks.len();
    if report.checks.is_empty() || only_stand_ins {
        let evidence = if only_stand_ins {
            format!("no CHECK line from the shim: {}", stand_ins.join("; "))
        } else {
            silent.to_owned()
        };
        return IsolationCheck::ALL
            .iter()
            .map(|&check| CheckResult {
                check,
                passed: false,
                evidence: evidence.clone(),
                diagnostic: Some(
                    Diagnostic::builder(SANDBOX_013, Severity::Blocking)
                        .why(format!("{}: {evidence}", check.as_str()))
                        .build(),
                ),
            })
            .collect();
    }
    let door = door_check(report);
    let mut interfaces = check_from(
        report,
        IsolationCheck::NoNetworkInterface,
        &[CHECK_NO_INTERFACES],
        SANDBOX_014,
    );
    let mut seccomp = check_from(
        report,
        IsolationCheck::SeccompActive,
        &[CHECK_SECCOMP_APPLIED, CHECK_FAMILIES],
        SANDBOX_016,
    );
    // Lehnt der Shim an der Mounttabelle ab (HUM-437), kommt er zu den
    // übrigen Prüfungen nicht mehr. Ihre fehlenden Zeilen haben dann dieselbe
    // Ursache, und jede Garantie nennt sie, statt einen zweiten Grund zu
    // erfinden.
    if let Some(cause) = door
        .diagnostic
        .as_ref()
        .filter(|diagnostic| diagnostic.code == SANDBOX_042 || diagnostic.code == SANDBOX_049)
    {
        for result in [&mut interfaces, &mut seccomp] {
            if !result.passed {
                result.evidence = format!(
                    "not reached, the shim stopped at the mount check; {}",
                    result.evidence
                );
                result.diagnostic = Some(cause.clone());
            }
        }
    }
    vec![interfaces, door, seccomp]
}

/// Der Befund, wenn der Bericht keine `CHECK`-Zeile hat: warum das Warten
/// endete. Das Warten endet auch, wenn die Sandbox endet oder die Pipe
/// zugeht, und dann wäre „within 60s" gelogen (HUM-470: In der CI stand es
/// da, während die Unit längst fort war). Genannt werden dann die Zeit bis
/// dahin und der Status des Endes.
pub(crate) fn no_report_evidence(
    timeout: Duration,
    waited: Duration,
    report: &ReportSnapshot,
    ended: Option<ExitStatus>,
) -> String {
    let mut evidence = match ended {
        Some(status) => format!(
            "no CHECK line from the shim; the sandbox ended after {:.1}s of {timeout:?} \
             ({status}) before its report",
            waited.as_secs_f64()
        ),
        None if report.closed => format!(
            "no CHECK line from the shim after {:.1}s of {timeout:?}",
            waited.as_secs_f64()
        ),
        None => format!("no CHECK line from the shim within {timeout:?}"),
    };
    if report.closed {
        evidence.push_str("; the report pipe is closed");
    }
    if report.other_lines > 0 {
        let _ = std::fmt::Write::write_fmt(
            &mut evidence,
            format_args!("; {} other line(s) ignored", report.other_lines),
        );
    }
    evidence
}

/// The door of a plan and the shim's terminal flags.
struct ShimDoor {
    /// The daemon's end, opened after the start.
    seed: Option<crate::shell::DoorSeed>,
    /// The shim's end, inherited.
    shim_end: Option<OwnedFd>,
    /// `--controlling-terminal`.
    controlling_terminal: bool,
    /// `--control-fd`.
    control_fd: Option<RawFd>,
    /// `--control-stream-fd`.
    control_stream_fd: Option<RawFd>,
}

impl ShimDoor {
    /// The controlling terminal only at the daemon's own pseudo-terminal
    /// (HUM-280): inherited descriptors may be the user's terminal, and that
    /// one must never become a controlling terminal inside the sandbox
    /// (`TIOCSTI`). In the stream mode (HUM-443) the shim opens the terminal
    /// and takes it as the controlling terminal itself, so only
    /// `--control-stream-fd` is set.
    fn new(
        stdio: StdioMode,
        (seed, shim_end): (Option<crate::shell::DoorSeed>, Option<OwnedFd>),
    ) -> Self {
        let fd = shim_end.as_ref().map(AsRawFd::as_raw_fd);
        let stream = seed.as_ref().is_some_and(crate::shell::DoorSeed::is_stream);
        Self {
            seed,
            shim_end,
            controlling_terminal: stdio.pty_size().is_some() && !stream,
            control_fd: fd.filter(|_| !stream),
            control_stream_fd: fd.filter(|_| stream),
        }
    }
}

/// Opens the door after the start. A door that cannot open costs the further
/// shells, never the session (HUM-299), except in the stream mode, where
/// the door is the terminal as well: without its reader nobody would see the
/// agent (HUM-443).
fn open_door(
    seed: crate::shell::DoorSeed,
    shared: &Arc<Shared>,
    handle: &SandboxHandle,
) -> Result<(), Diagnostic> {
    let stream = seed.is_stream();
    let target = Arc::clone(shared);
    match seed.open(Box::new(move |bytes| target.append_pty(bytes))) {
        Ok(door) => shared.set_shells(door),
        Err(err) if stream => {
            handle.kill();
            return Err(Diagnostic::builder(SANDBOX_012, Severity::Blocking)
                .why(format!(
                    "cannot start the reader of the control stream: {err}"
                ))
                .build());
        }
        Err(_) => {}
    }
    Ok(())
}

/// Starts a plan: the supervisor thread, the readers of report and status,
/// and the wait for the first line or an early end. The same for every
/// backend that starts one program with inherited descriptors (bwrap,
/// `sandbox-exec`, HUM-323); stdio, output sink, report timeout and teardown
/// come from the plan, which took them from the options of the start
/// (HUM-428).
///
/// # Errors
///
/// As [`SandboxBackend::launch`].
pub(crate) fn launch_plan(plan: &LaunchPlan) -> Result<SandboxHandle, Diagnostic> {
    let once = plan
        .take_once()
        .ok_or_else(|| BwrapBackend::already_launched(plan))?;
    let LaunchOnce {
        inherit,
        report,
        status,
        output_sink,
        shells,
        detached,
    } = once;
    let (lifeline, handover) = detached.map_or((None, None), |detached| {
        (Some(detached.lifeline), detached.handover)
    });
    // In the stream mode the shim holds the terminal (HUM-443): the program
    // itself runs with its output collected, so that a message of bwrap
    // still explains a failed start, and the terminal comes over the stream.
    let stdio = match &shells {
        Some(seed) if seed.is_stream() => StdioMode::Capture,
        _ => plan.stdio,
    };
    let report_timeout = plan.report_timeout;
    let id = SandboxId::new();
    let shared = Arc::new(Shared::default());
    if let Some(sink) = output_sink {
        shared.set_sink(sink);
    }
    // Das Schreibende der Lebensleine lebt mit dem Zustand der Sandbox: bis
    // zu ihrem Ende, oder bis der Daemon stirbt (HUM-430).
    if let Some(lifeline) = lifeline {
        shared.hold_lifeline(lifeline);
    }
    let program = plan.program.clone();
    let args: Vec<OsString> = plan.argv.iter().skip(1).cloned().collect();
    // bwrap carries the environment in `--setenv` and starts with an
    // empty one; `sandbox-exec` hands its own environment to the command
    // (HUM-323).
    let mut env = plan.env_delivery.program_env(&plan.env);
    env.extend(plan.program_env.iter().cloned());

    let (tx, rx) = mpsc::channel();
    let supervisor_shared = Arc::clone(&shared);
    thread::Builder::new()
        .name(format!("sandbox-{}", plan.profile))
        .spawn(move || {
            supervise(
                &program,
                &args,
                &env,
                Handover {
                    inherit,
                    door: handover.map(|listener| (listener, report_timeout)),
                },
                stdio,
                &supervisor_shared,
                &tx,
            );
        })
        .map_err(|err| {
            Diagnostic::builder(SANDBOX_012, Severity::Blocking)
                .why(format!("cannot start the supervisor thread: {err}"))
                .build()
        })?;
    let pid = rx.recv().map_err(|_| {
        Diagnostic::builder(SANDBOX_012, Severity::Blocking)
            .why("the supervisor thread ended without starting bwrap")
            .build()
    })??;
    let handle = SandboxHandle::new(id, pid, plan.argv_line(), Arc::clone(&shared))
        .with_launch(plan.teardown.clone(), plan.report_timeout);
    // The door opens after `bwrap` holds its end ([`open_door`]);
    // `SandboxHandle::open_shell` says it when there is none.
    if let Some(seed) = shells {
        open_door(seed, &shared, &handle)?;
    }

    // Ohne die Leser gäbe es weder Bericht noch Befund; dann lieber gar
    // keine Sandbox als eine, über die niemand etwas sagen kann.
    let readers = spawn_reader("sandbox-report", Arc::clone(&shared), report, read_report)
        .and_then(|()| {
            if let Some(status) = status {
                spawn_reader("sandbox-status", Arc::clone(&shared), status, read_status)
            } else {
                // Ohne Status-Pipe gibt es nichts zu lesen; der Status ist
                // dann von Anfang an zu Ende. Ob der Befehl startete, sagt
                // dann der Bericht des Shims (HUM-433).
                shared.close_status();
                shared.prove_start_by_report();
                Ok(())
            }
        });
    if let Err(err) = readers {
        handle.kill();
        return Err(Diagnostic::builder(SANDBOX_012, Severity::Blocking)
            .why(format!("cannot start the reader threads for bwrap: {err}"))
            .build());
    }

    // Ein frühes Ende, oder die erste Zeile des Shims: was zuerst kommt.
    let report = shared.wait_report(EARLY_EXIT_WINDOW, |report| !report.checks.is_empty());
    // Eine Pipe, die ohne `CHECK`-Zeile zuging, heißt fast immer, dass `bwrap`
    // vor dem Shim endete; sein Ende steht dann nur noch nicht fest. Ohne
    // dieses Warten nannte der Befund „no CHECK line from the shim" statt der
    // Zeile von `bwrap` (GitHub #346).
    let ended = if report.closed && report.checks.is_empty() {
        shared.wait_exit(Some(EARLY_EXIT_WINDOW))
    } else {
        handle.try_wait()
    };
    if let Some(exit) = ended {
        shared.verdict(exit)?;
    }
    Ok(handle)
}

/// Die Zeilen der zweiten Garantie. Unter Linux gehören die Mounttabelle und
/// die geprüften Ordner dazu (HUM-437): genau eine Tür heißt auch, dass
/// nichts außerhalb des Plans eingehängt ist. Ein Shim ohne `--pins-fd`
/// schreibt sie nicht, und die Garantie bleibt dann unbelegt. Unter macOS
/// gibt es keine Mounttabelle.
#[cfg(target_os = "linux")]
const DOOR_CHECKS: &[&str] = &[
    CHECK_SINGLE_SOCKET,
    CHECK_BRIDGE_LISTENING,
    CHECK_MOUNTS_MATCH,
    CHECK_MOUNTS_PINNED,
];
#[cfg(not(target_os = "linux"))]
const DOOR_CHECKS: &[&str] = &[CHECK_SINGLE_SOCKET, CHECK_BRIDGE_LISTENING];

/// Die zweite Garantie aus [`DOOR_CHECKS`], mit dem Code der Ursache: ein
/// Ordner, der nicht der geprüfte ist, `SANDBOX_042`; eine Mounttabelle, die
/// vom Plan abweicht, `SANDBOX_049`; sonst `SANDBOX_015`.
fn door_check(report: &ReportSnapshot) -> CheckResult {
    door_check_with(report, &unit_mask_fix)
}

/// [`door_check`] mit `unit_mask`, das zu einem Einhängepunkt außerhalb des
/// Plans den Weg zur heutigen Unit nennt, wenn die Einhängung von der Unit
/// des Daemons kommt ([`unit_mask_fix`]).
fn door_check_with(
    report: &ReportSnapshot,
    unit_mask: &dyn Fn(&str) -> Option<FixAction>,
) -> CheckResult {
    let mut result = check_from(
        report,
        IsolationCheck::SingleSocket,
        DOOR_CHECKS,
        SANDBOX_015,
    );
    let failed = |name: &str| report.get(name).is_some_and(|line| !line.ok);
    let cause = if failed(CHECK_MOUNTS_PINNED) {
        Some(SANDBOX_042)
    } else if failed(CHECK_MOUNTS_MATCH) {
        Some(SANDBOX_049)
    } else {
        None
    };
    if let (Some(code), Some(diagnostic)) = (cause, result.diagnostic.as_mut()) {
        let extra = report
            .get(CHECK_MOUNTS_MATCH)
            .filter(|line| !line.ok)
            .map(|line| extra_mount_points(&line.evidence))
            .unwrap_or_default();
        let mut why = diagnostic.why.clone();
        let from_unit = extra.iter().find_map(|point| unit_mask(point));
        if code == SANDBOX_049 && !extra.is_empty() {
            let _ = write!(
                why,
                ". Not in the plan: {}. The sandbox takes such a mount from the mount namespace \
                 it starts in, so another backend does not remove it",
                extra.join(", ")
            );
            if from_unit.is_some() {
                let _ = write!(
                    why,
                    ". It is the cover that ProtectKernelModules lays over the kernel modules in \
                     the daemon's unit of Humanitl 0.4.0; the current unit has no such line: {}",
                    crate::service_unit::BOTH_WAYS
                );
            } else {
                why.push_str(
                    "; find what mounts there (for example a property of the daemon's service unit)",
                );
            }
        }
        let mut builder = Diagnostic::builder(code, Severity::Blocking).why(why);
        if let Some(fix) = mount_check_fix(code, from_unit) {
            builder = builder.fix(fix);
        }
        *diagnostic = builder.build();
    }
    result
}

/// Die Einhängepunkte aus `extra=` im Beleg von `mounts_match`, in
/// Reihenfolge. Der Shim schreibt jede Einhängung als
/// `<punkt>:<typ>:<ro|rw>:<flags>[:…]` und trennt sie mit `,`, ohne `:` oder
/// `,` im Punkt zu maskieren (`humanitl-shim`, `mounts.rs`). Gelesen wird
/// deshalb nach der Form: Ein Eintrag beginnt mit `/`, ein `,` vor etwas
/// anderem gehört noch zum Punkt davor, und der Punkt endet vor dem ersten
/// `:<typ>:ro:` oder `:<typ>:rw:`.
fn extra_mount_points(evidence: &str) -> Vec<String> {
    let Some(start) = evidence.find("extra=") else {
        return Vec::new();
    };
    let extra = &evidence[start + "extra=".len()..];
    let mut entries: Vec<String> = Vec::new();
    for part in extra.split(',') {
        match entries.last_mut() {
            Some(last) if !part.starts_with('/') => {
                last.push(',');
                last.push_str(part);
            }
            _ => entries.push(part.to_owned()),
        }
    }
    entries
        .iter()
        .filter(|entry| entry.starts_with('/'))
        .map(|entry| mount_point(entry).to_owned())
        .collect()
}

/// Der Punkt eines Eintrags `<punkt>:<typ>:<ro|rw>:…`; ohne diese Form der
/// ganze Eintrag.
fn mount_point(entry: &str) -> &str {
    for (at, _) in entry.match_indices(':') {
        let mut rest = entry[at + 1..].splitn(3, ':');
        let (Some(fstype), Some(mode)) = (rest.next(), rest.next()) else {
            continue;
        };
        if !fstype.is_empty() && matches!(mode, "ro" | "rw") {
            return &entry[..at];
        }
    }
    entry
}

/// Wo `ProtectKernelModules` die Module verdeckt; die Unit von Humanitl
/// 0.4.0 trug die Zeile (HUM-529).
const MODULES_MASKS: [&str; 2] = ["/usr/lib/modules", "/lib/modules"];

/// Der Weg zur heutigen Unit, wenn die Einhängung an `point` die Decke ist,
/// die `ProtectKernelModules` in der Unit des Daemons über die Module legt:
/// Der Punkt liegt an oder unter [`MODULES_MASKS`], der Daemon läuft als
/// Dienst (`INVOCATION_ID`), und er sieht an der Stelle selbst ein
/// Verzeichnis mit Modus `000`, wie systemd es dafür einhängt. Sonst keiner;
/// dann sagt die Erklärung des Codes, woher eine solche Einhängung kommt.
fn unit_mask_fix(point: &str) -> Option<FixAction> {
    use std::os::unix::fs::PermissionsExt as _;
    let under_masks = MODULES_MASKS
        .iter()
        .any(|mask| Path::new(point).starts_with(mask));
    if !under_masks || std::env::var_os("INVOCATION_ID").is_none() {
        return None;
    }
    // Rechte und Sonderbits leer: `000`.
    let no_bits = |mode: u32| mode.trailing_zeros() >= 12;
    let covered = std::fs::metadata(point)
        .is_ok_and(|meta| meta.is_dir() && no_bits(meta.permissions().mode()));
    covered.then(|| {
        crate::service_unit::InstallKind::probe(&humanitl_config::Paths::from_process()).fix()
    })
}

/// Die Behebung aus dem Register zu `SANDBOX_042` und `SANDBOX_049`: beim
/// getauschten Ordner die Ordnerauswahl (den Ordner neu wählen, sobald er
/// wieder der gewählte ist). Bei einer Einhängung außerhalb des Plans hilft
/// kein anderes Backend (HUM-529): Kommt sie von der Unit des Daemons
/// (`from_unit`, [`unit_mask_fix`]), der Weg zur heutigen Unit; sonst die
/// Erklärung des Codes.
fn mount_check_fix(code: DiagnosticCode, from_unit: Option<FixAction>) -> Option<FixAction> {
    if code == SANDBOX_042 {
        Some(crate::work_dir::choose_folder_fix())
    } else if code == SANDBOX_049 {
        Some(from_unit.unwrap_or_else(|| {
            FixAction::OpenUrl(format!("{}#sandbox_049", crate::doctor::DIAGNOSTICS_URL))
        }))
    } else {
        None
    }
}

/// Ein Ergebnis aus den Zeilen zu `names`: alle müssen da und `ok` sein.
fn check_from(
    report: &ReportSnapshot,
    check: IsolationCheck,
    names: &[&str],
    code: DiagnosticCode,
) -> CheckResult {
    let mut passed = true;
    let mut evidence = Vec::new();
    for name in names {
        match report.get(name) {
            Some(line) if line.ok => evidence.push(format!("{name} ok: {}", line.evidence)),
            Some(line) => {
                passed = false;
                evidence.push(format!("{name} FAIL: {}", line.evidence));
            }
            None => {
                passed = false;
                evidence.push(format!("{name} not reported"));
            }
        }
    }
    let evidence = evidence.join("; ");
    let diagnostic = (!passed).then(|| {
        Diagnostic::builder(code, Severity::Blocking)
            .why(format!("{}: {evidence}", check.as_str()))
            .build()
    });
    CheckResult {
        check,
        passed,
        evidence,
        diagnostic,
    }
}

/// Die Quellen eines Plans, die als Deskriptor gebunden werden (HUM-263):
/// der Projektordner und die Einträge aus `mounts.extra_ro` und
/// `mounts.extra_rw`, jede geöffnet und am Ort ihres Deskriptors geprüft.
pub(crate) struct PinnedMounts {
    pub(crate) work: PinnedSource,
    pub(crate) read_only: Vec<PinnedSource>,
    pub(crate) writable: Vec<PinnedSource>,
    /// Die Binds aus [`crate::LaunchOptions::session_ro`], mit ihrem Ziel.
    pub(crate) session: Vec<(PinnedSource, PathBuf)>,
    /// The agent program, opened and checked once (HUM-278).
    pub(crate) agent: Option<PinnedSource>,
    /// The depot's version directory and the session's scratch (HUM-518),
    /// opened once; the version directory checked entry by entry. No
    /// scratch for an agent without a configuration copy (HUM-517).
    pub(crate) depot: Option<(PinnedSource, Option<PinnedSource>)>,
    /// Die Einträge aus `mounts.ro`, geöffnet und am Ort ihres Deskriptors
    /// geprüft (HUM-437). Eingehängt werden sie weiter über den Pfad; Gerät
    /// und Inode der Mounttabelle kommen aus diesen Deskriptoren, so dass ein
    /// Tausch danach `SANDBOX_042` ist. Vererbt werden sie nicht.
    pub(crate) profile_ro: Vec<PinnedSource>,
}

impl PinnedMounts {
    /// Öffnet und prüft alle Quellen.
    ///
    /// # Errors
    ///
    /// `SANDBOX_006` aus [`BwrapBackend::pin`], aus
    /// [`MountPolicy::check_work_dir`] oder aus [`MountPolicy::check`].
    pub(crate) fn open(
        policy: &MountPolicy,
        request: &PlanRequest<'_>,
    ) -> Result<Self, Diagnostic> {
        let PlanRequest {
            profile,
            session,
            options,
        } = *request;
        let work = BwrapBackend::pin(
            &session.work_src,
            SourceKind::Directory,
            "the project directory",
        )?;
        crate::agent::depot::guard::work_place(policy, session, work.resolved())?;
        if let Some(approved) = &options.approved_work_dir
            && work.resolved() != approved.as_path()
        {
            return Err(Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                .why(format!(
                    "the project folder {} was checked at {}, but once opened it lies at {}; \
                     a symbolic link in its path leads elsewhere now, so it is not mounted",
                    session.work_src.display(),
                    approved.display(),
                    work.resolved().display()
                ))
                .fix(crate::work_dir::choose_folder_fix())
                .build());
        }
        if let Some((dev, ino)) = options.expected_work_inode {
            let stat = rustix::fs::fstat(work.fd()).map_err(|err| {
                Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                    .why(format!(
                        "the opened project folder {} cannot be inspected ({err})",
                        session.work_src.display()
                    ))
                    .build()
            })?;
            // `st_dev` ist nicht auf jedem System `u64` (macOS: `i32`).
            #[allow(clippy::useless_conversion, clippy::unnecessary_fallible_conversions)]
            let found = (
                u64::try_from(stat.st_dev).ok(),
                u64::try_from(stat.st_ino).ok(),
            );
            if found != (Some(dev), Some(ino)) {
                return Err(Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                    .why(format!(
                        "the project folder {} is not the folder that was opened before the \
                         start (another directory took its path), so it is not mounted",
                        session.work_src.display()
                    ))
                    .fix(crate::work_dir::choose_folder_fix())
                    .build());
            }
        }
        let session_binds = options
            .session_ro
            .iter()
            .map(|(src, dst)| {
                let whence = format!("the read-only bind onto {}", dst.display());
                let pinned = BwrapBackend::pin(src, SourceKind::DirectoryOrFile, &whence)?;
                policy.check_session_dir(pinned.resolved(), &whence)?;
                Ok((pinned, dst.clone()))
            })
            .collect::<Result<Vec<_>, Diagnostic>>()?;
        // The agent program is checked by its owner, mode and ELF header on
        // the opened descriptor, not by the mount denylist: it is one file the
        // daemon resolved itself (HUM-278, docs/SECURITY.md).
        let agent = session
            .agent_program
            .as_ref()
            .map(|program| {
                crate::agent::locate::pin_program(
                    &program.host,
                    &crate::agent::locate::Trust::of_this_process(),
                )
                .map_err(|skip| {
                    Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                        .why(format!(
                            "the agent program {} is no longer bindable: {}; it was checked \
                             when the session was planned and is opened again at the start",
                            program.host.display(),
                            skip.describe()
                        ))
                        .build()
                })
            })
            .transpose()?;
        let depot = session
            .agent_depot
            .mount
            .as_ref()
            .map(Self::open_depot)
            .transpose()?;
        let pinned = Self {
            agent,
            depot,
            work,
            read_only: Self::open_list(policy, &profile.mounts.extra_ro, "mounts.extra_ro")?,
            writable: Self::open_list(policy, &profile.mounts.extra_rw, "mounts.extra_rw")?,
            session: session_binds,
            profile_ro: Self::open_list(policy, &profile.mounts.ro, "mounts.ro")?,
        };
        pinned.check_depot(request)?;
        Ok(pinned)
    }

    /// The depot's mount kind (HUM-518): the version directory, opened once
    /// and checked through its descriptor with the trust rules of
    /// `locate.rs`, every entry; the scratch, opened once. Neither passes the
    /// mount denylist, which protects the data and runtime directories they
    /// lie in: both are the daemon's own, like the agent program.
    fn open_depot(
        mount: &crate::agent::depot::DepotMount,
    ) -> Result<(PinnedSource, Option<PinnedSource>), Diagnostic> {
        let program = Self::pin_depot(&mount.agent, &mount.program_dir)?;
        crate::agent::depot::tree::check_version_dir(
            &mount.agent,
            &program.check_path(),
            &mount.program_dir,
            &crate::agent::locate::Trust::of_this_process(),
        )?;
        let scratch = mount
            .scratch
            .as_deref()
            .map(|scratch| Self::pin_depot(&mount.agent, scratch))
            .transpose()?;
        Ok((program, scratch))
    }

    fn pin_depot(agent: &str, dir: &Path) -> Result<PinnedSource, Diagnostic> {
        let pinned = PinnedSource::open(dir, SourceKind::Directory)
            .map_err(|why| crate::agent::depot::store::unusable(agent, dir, &why))?;
        Ok(pinned)
    }

    /// Rule 5 of the depot's guard on what was opened (HUM-518): the place
    /// of every opened source that goes to another path, read from its
    /// descriptor, never is, holds or lies inside a host install of a depot
    /// agent. The guard checked the paths before; a link swapped since then
    /// stops here, before anything is mounted.
    ///
    /// # Errors
    ///
    /// `AGENT_017` from [`crate::agent::depot::guard::check_pinned`].
    fn check_depot(&self, request: &PlanRequest<'_>) -> Result<(), Diagnostic> {
        let PlanRequest {
            profile, session, ..
        } = *request;
        let depot = &session.agent_depot;
        if depot.reserved.is_empty() {
            return Ok(());
        }
        let check = crate::agent::depot::guard::check_pinned;
        check(
            depot,
            self.work.resolved(),
            &profile.mounts.work.dst,
            &session.work_src,
        )?;
        for (pinned, dst) in &self.session {
            check(depot, pinned.resolved(), dst, dst)?;
        }
        let same_path = self
            .read_only
            .iter()
            .zip(&profile.mounts.extra_ro)
            .chain(self.writable.iter().zip(&profile.mounts.extra_rw))
            .chain(self.profile_ro.iter().zip(&profile.mounts.ro));
        for (pinned, path) in same_path {
            check(depot, pinned.resolved(), path, path)?;
        }
        Ok(())
    }

    fn open_list(
        policy: &MountPolicy,
        sources: &[PathBuf],
        whence: &str,
    ) -> Result<Vec<PinnedSource>, Diagnostic> {
        sources
            .iter()
            .map(|source| {
                let pinned = BwrapBackend::pin(source, SourceKind::DirectoryOrFile, whence)?;
                policy.check(pinned.resolved(), whence)?;
                Ok(pinned)
            })
            .collect()
    }

    /// Wie `bwrap` die Deskriptoren bekommt: Projektordner, `extra_ro`,
    /// `extra_rw`.
    fn sources(&self, backend: &BwrapBackend) -> (SourceFd, Vec<SourceFd>, Vec<SourceFd>) {
        let each = |list: &[PinnedSource]| list.iter().map(|p| backend.source_fd(p)).collect();
        (
            backend.source_fd(&self.work),
            each(&self.read_only),
            each(&self.writable),
        )
    }

    /// Die Binds des Aufrufers, mit ihrem Ziel.
    fn session_sources(&self, backend: &BwrapBackend) -> Vec<(SourceFd, PathBuf)> {
        self.session
            .iter()
            .map(|(pinned, dst)| (backend.source_fd(pinned), dst.clone()))
            .collect()
    }

    /// Die Deskriptoren zum Vererben, in derselben Reihenfolge.
    fn into_fds(self) -> impl Iterator<Item = OwnedFd> {
        std::iter::once(self.work)
            .chain(self.read_only)
            .chain(self.writable)
            .chain(self.session.into_iter().map(|(pinned, _)| pinned))
            .chain(self.agent)
            .chain(
                self.depot
                    .into_iter()
                    .flat_map(|(program, scratch)| std::iter::once(program).chain(scratch)),
            )
            .map(PinnedSource::into_fd)
    }
}

/// Die Stellen der Umgebungswerte, eins weiter: `argv[0]` ist das Programm.
fn after_program(env_values: Vec<(String, usize)>) -> Vec<(String, usize)> {
    env_values
        .into_iter()
        .map(|(key, index)| (key, index + 1))
        .collect()
}

/// Die Deskriptoren, die das Programm erbt, und wie.
struct Handover {
    /// In der Reihenfolge des Plans.
    inherit: Vec<OwnedFd>,
    /// Der Socket, über den der Shim die Deskriptoren bekommt, und wie lange
    /// er darauf wartet (HUM-434, [`crate::launcher::Detached::handover`]). Dann erbt das
    /// Programm keinen von ihnen.
    door: Option<(crate::fd_handover::HandoverListener, Duration)>,
}

impl Handover {
    /// Setzt den Hook, der die Deskriptoren im Kind übergibt. `FD_CLOEXEC`
    /// fällt nur im Kind, zwischen `fork` und `exec`; im eigenen Prozess
    /// bleibt es stehen, damit kein anderer Start im selben Augenblick die
    /// Deskriptoren miterbt (HUM-263).
    fn install(&self, command: &mut Command) -> Result<(), Diagnostic> {
        // Über die Übergabe erbt das Programm nichts: Es läuft womöglich gar
        // nicht als Kind des Daemons (HUM-434).
        if self.door.is_some() {
            return Ok(());
        }
        let borrowed: Vec<BorrowedFd<'_>> = self.inherit.iter().map(AsFd::as_fd).collect();
        inherit_in_child(command, &borrowed).map_err(|err| handover_failed(&err))
    }

    /// Gibt die Deskriptoren auf einem eigenen Faden über den Socket an den
    /// Shim, wenn es einen gibt (HUM-434). Die eigenen Kopien gehen danach
    /// zu, wie sonst nach `spawn`; ein Fehlschlag steht im Zustand der
    /// Sandbox und wird ihr Befund, wenn sie ohne Bericht endet.
    fn hand_over(&mut self, shared: &Arc<Shared>) {
        let Some((door, wait)) = self.door.take() else {
            return;
        };
        let fds = std::mem::take(&mut self.inherit);
        let target = Arc::clone(shared);
        let served = thread::Builder::new()
            .name("sandbox-handover".to_owned())
            .spawn(move || {
                let borrowed: Vec<BorrowedFd<'_>> = fds.iter().map(AsFd::as_fd).collect();
                let uid = rustix::process::getuid().as_raw();
                if let Err(why) = door.serve(&borrowed, wait, uid) {
                    target.fail_handover(handover_refused(&why));
                }
            });
        if let Err(err) = served {
            shared.fail_handover(handover_refused(&format!(
                "cannot start the handover thread: {err}"
            )));
        }
    }
}

/// `SANDBOX_012`: Der Shim hat seine Deskriptoren nicht bekommen (HUM-434).
fn handover_refused(why: &str) -> Diagnostic {
    Diagnostic::builder(SANDBOX_012, Severity::Blocking)
        .why(format!(
            "the shim in the sandbox did not get its descriptors, so the command never \
             started: {why}"
        ))
        .build()
}

/// Der Thread, der `bwrap` startet und auf es wartet; siehe Modulbeschreibung.
fn supervise(
    program: &Path,
    args: &[OsString],
    env: &[(String, String)],
    mut handover: Handover,
    stdio: StdioMode,
    shared: &Arc<Shared>,
    tx: &Sender<Result<u32, Diagnostic>>,
) {
    // Das Pseudoterminal zuerst: Ein Fehler dabei endet, bevor ein Kommando
    // gebaut ist.
    let pty = match stdio.pty_size() {
        None => None,
        Some((cols, rows)) => match open_pty(cols, rows) {
            Ok(pair) => Some(pair),
            Err(diagnostic) => {
                let _ = tx.send(Err(diagnostic));
                return;
            }
        },
    };
    let spawned = {
        let mut command = BwrapBackend::scrubbed_command(program);
        command
            .args(args)
            .envs(env.iter().map(|(key, value)| (key, value)));
        if stdio == StdioMode::Capture {
            command
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            shared.set_capturing();
        }
        if let Some(pty) = pty.as_ref() {
            // Die Untertanenseite wird für jeden der drei Deskriptoren
            // verdoppelt; `Stdio::from` verbraucht sie. Ein `dup2` im Kind
            // bräuchte einen weiteren `pre_exec`-Hook, und `unsafe` steht in
            // dieser Crate nur in `inherit.rs`.
            match pty.stdio() {
                Ok((input, output, errors)) => {
                    command.stdin(input).stdout(output).stderr(errors);
                    // Die Meldungen von `bwrap` gehen damit nicht an das
                    // geerbte stderr, sondern in dieselbe Leitung; der Befund
                    // findet sie über die Spiegelung.
                    shared.set_capturing();
                }
                Err(diagnostic) => {
                    let _ = tx.send(Err(diagnostic));
                    return;
                }
            }
        }
        if let Err(diagnostic) = handover.install(&mut command) {
            let _ = tx.send(Err(diagnostic));
            return;
        }
        let spawned = command.spawn();
        if spawned.is_ok() {
            handover.hand_over(shared);
        }
        // Die Kopien des Kindes bleiben; die eigenen gehen zu, damit die
        // Pipes enden, wenn die Sandbox endet.
        drop(handover);
        spawned
    };
    let mut child = match spawned {
        Ok(child) => child,
        // Der Hook zwischen `fork` und `exec` ist gescheitert, nicht das
        // Programm: kein Installationshinweis (siehe `HOOK_ERRNO`).
        Err(err) if err.raw_os_error() == Some(HOOK_ERRNO) => {
            let _ = tx.send(Err(handover_failed(&err)));
            return;
        }
        Err(err) => {
            let _ = tx.send(Err(Diagnostic::builder(SANDBOX_001, Severity::Blocking)
                .why(format!("cannot execute {}: {err}", program.display()))
                .fix(FixAction::CopyCommand(install_command().to_owned()))
                .build()));
            return;
        }
    };
    read_captured(&mut child, shared);
    if let Some(pty) = pty {
        // Die eigene Kopie der Untertanenseite geht jetzt zu; das Kind hat
        // seine. Solange sie offen bliebe, sähe die Herrscherseite nie das
        // Ende des Stroms, und wer darauf wartet, wartete für immer.
        //
        // Hier kann nichts mehr fehlschlagen, und das ist Absicht: Zwischen
        // `spawn` und der Warteschleife darf es keinen Rückweg geben, denn
        // `bwrap` läuft schon, und wer hier zurückkehrt, sammelt es nie ein.
        // Der Leser-Deskriptor ist deshalb vor dem Start verdoppelt worden
        // ([`open_pty`]).
        let Pty {
            master,
            reader,
            slave,
        } = pty;
        drop(slave);
        // Der Deskriptor steht vor der PID: Wer das Handle bekommt, hat auch
        // das Terminal, und niemand sieht ein Handle ohne eines.
        shared.set_pty(master);
        let target = Arc::clone(shared);
        shared.add_reader(thread::spawn(move || {
            drain(File::from(reader), |chunk| target.append_pty(chunk));
        }));
    }
    let _ = tx.send(Ok(child.id()));

    // Erst das Ende abwarten, ohne einzusammeln, dann unter dem Schloss
    // einsammeln, gegen das jedes Signal an die Nummer prüft: Nach dem
    // Einsammeln könnte sie einem fremden Prozess gehören.
    let exited = crate::handle::wait_until_exited(child.id());
    let status = shared.reap(exited, || {
        loop {
            match child.wait() {
                Ok(status) => break status,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                // Ein anderer Fehler beim Warten auf das eigene Kind gibt es
                // nicht; sollte er kommen, gilt die Sandbox als beendet.
                Err(_) => break ExitStatus::default(),
            }
        }
    });
    // Im Strom-Modus meldet der Shim den Exit-Code des Agenten über den
    // Strom (HUM-443). Unter der Kernel-Stufe ist das gestartete Programm
    // `systemd-run`, dessen Status nur sagt, wie die Unit endete; der Code
    // des Agenten kommt dann von dort (HUM-444). Unter bwrap sind beide
    // gleich.
    let status = shared.streamed_agent_exit().map_or(status, |code| {
        use std::os::unix::process::ExitStatusExt as _;
        ExitStatus::from_raw((code & 0xff) << 8)
    });
    // Vor dem Einsammeln: Der Shim im Container hält sonst die Leser auf
    // (HUM-433, [`Shared::close_lifeline`]); weitere Shells enden mit.
    shared.close_lifeline();
    shared.close_shells();
    // Erst die Leser einsammeln, dann den Zuhörer der Ausgabe loslassen, dann
    // den Status setzen. Ein Zuhörer, der bliebe, hielte seinen Kanal offen,
    // und wer auf dessen Ende wartet, wartete für immer — die Ausgabe ist zu
    // Ende, wenn die Pipes zu sind und nicht, wenn jemand das Handle fallen
    // lässt.
    shared.join_readers();
    shared.clear_sink();
    shared.set_exit(status);
}

/// Liest gesammelte Ausgabe und Fehlerausgabe des Kindes in den Zustand der
/// Sandbox, je auf einem eigenen Faden ([`StdioMode::Capture`]).
fn read_captured(child: &mut std::process::Child, shared: &Arc<Shared>) {
    if let Some(stdout) = child.stdout.take() {
        let target = Arc::clone(shared);
        shared.add_reader(thread::spawn(move || {
            drain(stdout, |chunk| target.append_stdout(chunk));
        }));
    }
    if let Some(stderr) = child.stderr.take() {
        let target = Arc::clone(shared);
        shared.add_reader(thread::spawn(move || {
            drain(stderr, |chunk| target.append_stderr(chunk));
        }));
    }
}

/// Ein Pseudoterminal: die Herrscherseite bleibt beim Daemon, die
/// Untertanenseite bekommt die Sandbox als ihre drei Deskriptoren.
#[derive(Debug)]
pub(crate) struct Pty {
    pub(crate) master: OwnedFd,
    /// Dieselbe Herrscherseite ein zweites Mal, für den Leser-Faden.
    ///
    /// Sie wird **vor** dem Start verdoppelt. Danach läuft `bwrap`, und ein
    /// Fehler, der zu einem `return` führte, ließe den Prozess als Zombie
    /// stehen: Niemand riefe mehr `wait`. Ein Fehlerpfad, den es nicht gibt,
    /// ist besser als einer, den man behandelt.
    pub(crate) reader: OwnedFd,
    pub(crate) slave: File,
}

impl Pty {
    /// Dreimal dieselbe Untertanenseite: stdin, stdout, stderr.
    ///
    /// `Stdio::from` verbraucht seinen Deskriptor, also braucht jeder der drei
    /// einen eigenen. Sie zeigen auf dieselbe Beschreibung; das ist genau, was
    /// ein Terminal ist.
    pub(crate) fn stdio(&self) -> Result<(Stdio, Stdio, Stdio), Diagnostic> {
        let mut copies = Vec::with_capacity(3);
        for _ in 0..3 {
            copies.push(self.slave.try_clone().map_err(|err| {
                pty_failed(&format!(
                    "cannot hand the terminal to the sandbox as a descriptor: {err}"
                ))
            })?);
        }
        let mut copies = copies.into_iter().map(Stdio::from);
        match (copies.next(), copies.next(), copies.next()) {
            (Some(stdin), Some(stdout), Some(stderr)) => Ok((stdin, stdout, stderr)),
            // Drei wurden gebaut, drei kommen heraus; der Zweig steht nur, weil
            // `next` einen `Option` liefert und diese Crate kein `expect` außer
            // in Tests kennt.
            _ => Err(pty_failed("cannot hand the terminal to the sandbox")),
        }
    }
}

/// `O_CLOEXEC` nimmt `posix_openpt` unter macOS nicht an; dort setzt
/// [`open_pty`] das Flag danach (HUM-312).
#[cfg(target_os = "linux")]
const OPENPT_FLAGS: OpenptFlags = OpenptFlags::RDWR
    .union(OpenptFlags::NOCTTY)
    .union(OpenptFlags::CLOEXEC);
#[cfg(not(target_os = "linux"))]
const OPENPT_FLAGS: OpenptFlags = OpenptFlags::RDWR.union(OpenptFlags::NOCTTY);

/// Öffnet ein Pseudoterminal und setzt seine Geometrie.
///
/// Der Weg ist der von POSIX: `posix_openpt`, `grantpt`, `unlockpt`, den Namen
/// der Untertanenseite holen und sie öffnen. `rustix` kapselt jeden Schritt,
/// deshalb braucht keiner davon `unsafe` — das steht in dieser Crate nur in
/// `inherit.rs` (`#![deny(unsafe_code)]`).
///
/// Die Herrscherseite bekommt `CLOEXEC`: Sie darf nicht in die Sandbox
/// vererbt werden. Ein Agent mit ihr in der Hand läse mit, was ein Mensch
/// tippt, und könnte seine eigene Ausgabe fälschen.
///
/// `bwrap` ruft `setsid` selbst (`--new-session`, unbedingt in jeder
/// Kommandozeile): Der Shim beginnt ohne steuerndes Terminal. Erst sein Kind,
/// der erste Prozess der Sitzung, macht eine eigene Sitzung auf und nimmt
/// diese Untertanenseite als steuerndes Terminal (`--controlling-terminal`,
/// HUM-280); `TIOCSCTTY` ohne Übernahme gelingt nur, weil niemand sie
/// sonst als steuerndes Terminal hat, und dafür steht hier `O_NOCTTY`.
/// Damit schickt der Kernel `SIGINT` für `Ctrl+C` und `SIGWINCH` bei einer
/// Größenänderung an die Vordergrundgruppe; [`SandboxHandle::resize`] und
/// [`SandboxHandle::interrupt`] signalisieren zusätzlich selbst.
pub(crate) fn open_pty(cols: u16, rows: u16) -> Result<Pty, Diagnostic> {
    let master = openpt(OPENPT_FLAGS)
        .map_err(|err| pty_failed(&format!("cannot open a pseudo terminal: {err}")))?;
    crate::platform::set_cloexec(&master).map_err(|err| {
        pty_failed(&format!(
            "cannot mark the pseudo terminal close-on-exec: {err}"
        ))
    })?;
    grantpt(&master).map_err(|err| {
        pty_failed(&format!(
            "cannot grant the follower side of the pseudo terminal: {err}"
        ))
    })?;
    unlockpt(&master).map_err(|err| {
        pty_failed(&format!(
            "cannot unlock the follower side of the pseudo terminal: {err}"
        ))
    })?;
    let name = ptsname(&master, Vec::new()).map_err(|err| {
        pty_failed(&format!(
            "cannot name the follower side of the pseudo terminal: {err}"
        ))
    })?;
    let path = PathBuf::from(OsString::from_vec(name.into_bytes()));
    // `O_NOCTTY`: The follower side must never become the daemon's own
    // controlling terminal. A daemon under systemd is a session leader
    // without one, and an `open(2)` without the flag would make it so; the
    // session's first process could then not take it (HUM-280), and a hang-up
    // of the agent's terminal would reach the daemon.
    let slave = rustix::fs::open(
        &path,
        rustix::fs::OFlags::RDWR | rustix::fs::OFlags::NOCTTY | rustix::fs::OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .map(File::from)
    .map_err(|err| pty_failed(&format!("cannot open {}: {err}", path.display())))?;
    tcsetwinsize(
        &master,
        Winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        },
    )
    .map_err(|err| pty_failed(&format!("cannot size the pseudo terminal: {err}")))?;
    let reader = master.try_clone().map_err(|err| {
        pty_failed(&format!(
            "cannot duplicate the terminal of the sandbox: {err}"
        ))
    })?;
    Ok(Pty {
        master,
        reader,
        slave,
    })
}

/// Der Befund, wenn sich kein Pseudoterminal aufbauen lässt.
fn pty_failed(why: &str) -> Diagnostic {
    Diagnostic::builder(TERM_002, Severity::Blocking)
        .why(why.to_owned())
        .build()
}

fn drain(mut source: impl Read, mut sink: impl FnMut(&[u8])) {
    let mut buffer = [0u8; 8192];
    loop {
        match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => sink(&buffer[..n]),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

fn spawn_reader(
    name: &str,
    shared: Arc<Shared>,
    reader: PipeReader,
    read: fn(PipeReader, &Shared),
) -> std::io::Result<()> {
    let handle = thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || read(reader, &shared))?;
    // Nicht eingesammelt: der Leser endet mit der Pipe, und die endet mit
    // der Sandbox.
    drop(handle);
    Ok(())
}

fn read_report(reader: PipeReader, shared: &Shared) {
    for line in BufReader::new(reader).lines() {
        let Ok(line) = line else {
            break;
        };
        if let Some(check) = parse_check_line(&line) {
            shared.push_check(check);
        } else if let Some(failure) = parse_exec_line(&line) {
            shared.set_exec_failed(failure);
        } else if let Some(refusal) = crate::refusals::parse_refusal_line(&line) {
            shared.push_refusal(refusal);
        } else {
            shared.push_other_line();
        }
    }
    shared.close_report();
}

fn read_status(reader: PipeReader, shared: &Shared) {
    for line in BufReader::new(reader).lines() {
        let Ok(line) = line else {
            break;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(pid) = value
            .get("child-pid")
            .and_then(serde_json::Value::as_u64)
            .and_then(|pid| u32::try_from(pid).ok())
        {
            shared.set_child_pid(pid);
        }
        if let Some(code) = value
            .get("exit-code")
            .and_then(serde_json::Value::as_i64)
            .and_then(|code| i32::try_from(code).ok())
        {
            shared.set_exit_code(code);
        }
    }
    shared.close_status();
}

/// Ob eine `bwrap`-Fehlerausgabe „keine Nutzer-Namensräume" bedeutet.
#[must_use]
pub fn is_userns_failure(stderr: &str) -> bool {
    [
        "uid map",
        "gid map",
        "new namespace",
        "user namespace",
        "unprivileged_userns",
        "No permissions to creat",
        // Unter der Sperre von AppArmor (GitHub #343) gibt es den
        // Namensraum, aber ohne Rechte darin; `bwrap` scheitert erst, wenn es
        // `lo` hochbringt.
        "loopback: Failed RTM_NEWADDR: Operation not permitted",
    ]
    .iter()
    .any(|needle| stderr.contains(needle))
}

/// Der Befund zu einem Start ohne Nutzer-Namensraum: `SANDBOX_058`, wenn
/// `AppArmor` sie sperrt und Humanitl kein Profil hat (GitHub #343), sonst
/// `SANDBOX_003`.
pub(crate) fn userns_diagnostic(stderr: &str) -> Diagnostic {
    if crate::userns::restriction_in_force()
        && let Some(blocked) =
            crate::userns::blocked(&crate::userns::ProfileWay::of_this_process(), stderr.trim())
    {
        return blocked;
    }
    Diagnostic::builder(SANDBOX_003, Severity::Blocking)
        .why(format!(
            "unprivileged user namespaces are disabled (Ubuntu: AppArmor userns restriction, elsewhere kernel.unprivileged_userns_clone); bwrap said: {stderr}"
        ))
        .fix(FixAction::CopyCommand(
            userns_fix(
                std::fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone")
                    .ok()
                    .as_deref(),
            )
            .to_owned(),
        ))
        .docs(USERNS_DOCS_URL)
        .build()
}

/// Der Befehl zu `SANDBOX_003`. Die Sperre von `AppArmor` ist hier nicht der
/// Grund, sonst hieße der Befund `SANDBOX_058`; sie aufzuheben hülfe nicht und
/// öffnete Nutzer-Namensräume für jedes Programm (GitHub #343). Steht der
/// Schalter `kernel.unprivileged_userns_clone` auf 0, ist er es; sonst misst
/// der Doctor, welche Grenze gilt.
fn userns_fix(userns_clone: Option<&str>) -> &'static str {
    if userns_clone.map(str::trim) == Some("0") {
        "sudo sysctl -w kernel.unprivileged_userns_clone=1"
    } else {
        "humanitl doctor"
    }
}

/// Die Deskriptoren ließen sich `bwrap` nicht übergeben (HUM-263).
fn handover_failed(err: &std::io::Error) -> Diagnostic {
    Diagnostic::builder(SANDBOX_012, Severity::Blocking)
        .why(format!(
            "cannot hand the inherited descriptors to bwrap: {err}; the sandbox was not started"
        ))
        .build()
}

fn work_dir_diagnostic(why: String) -> Diagnostic {
    Diagnostic::builder(SANDBOX_005, Severity::Blocking)
        .why(why)
        .build()
}

fn placeholder_diagnostic(why: String) -> Diagnostic {
    Diagnostic::builder(SANDBOX_011, Severity::Blocking)
        .why(why)
        .build()
}

/// Der Befund eines nur lesbar eingehängten Projekts vor einer
/// Wegwerf-Sandbox (HUM-350). Der Fix zeigt auf die Ursache (HUM-357): auf
/// `sandbox.work_mode`, wenn die Sitzung `ro` verlangt, sonst auf das
/// Profil, dessen `mounts.work.mode = "ro"` es erzwingt.
pub(crate) fn read_only_work(profile: &SandboxProfile, session: &SessionContext) -> Diagnostic {
    let builder = Diagnostic::builder(SANDBOX_030, Severity::Blocking);
    if session.work_mode == WorkMode::Ro {
        return builder
            .why(
                "a working copy shows the agent a writable project folder and keeps \
                 its changes apart, but the project folder is mounted read-only here \
                 (sandbox.work_mode = \"ro\")",
            )
            .fix(FixAction::ChangeSetting {
                key: "sandbox.work_mode".to_owned(),
                value: "rw".to_owned(),
            })
            .build();
    }
    let builder = builder.why(format!(
        "a working copy shows the agent a writable project folder and keeps its changes \
         apart, but the sandbox profile {:?} mounts the project folder read-only \
         (mounts.work.mode = \"ro\" in profiles/sandbox/{}.toml)",
        profile.name, profile.name
    ));
    if profile.name == "default" {
        builder
            .fix(FixAction::ChangeSetting {
                key: "sandbox.mode".to_owned(),
                value: "direct".to_owned(),
            })
            .build()
    } else {
        builder
            .fix(FixAction::ChangeSetting {
                key: "sandbox.profile".to_owned(),
                value: "default".to_owned(),
            })
            .build()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    #[cfg(target_os = "linux")]
    use std::io::Read;
    use std::path::Path;

    use humanitl_config::Env;

    use super::{BwrapBackend, MIN_BWRAP_VERSION, Version, is_userns_failure};

    /// HUM-529: Eine Einhängung außerhalb des Plans nennt der Befund mit
    /// ihrem Punkt, und er schlägt kein anderes Backend vor. Den Weg zur
    /// heutigen Unit nennt er nur, wenn die Einhängung von der Unit des
    /// Daemons kommt (unter 0.4.0 die Decke aus `ProtectKernelModules` über
    /// den Modulen); sonst zeigt er auf die Erklärung des Codes, auch für
    /// einen Punkt unter `/usr/lib/modules`, der nicht von der Unit kommt.
    /// Mutationsbeweis: die alte Behebung `sandbox.backend = auto` wird hier
    /// rot.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_extra_mount_is_named_and_never_answered_with_another_backend() {
        use humanitl_core::FixAction;

        use crate::bridge_env::{
            CHECK_BRIDGE_LISTENING, CHECK_MOUNTS_MATCH, CHECK_MOUNTS_PINNED, CHECK_SINGLE_SOCKET,
            ShimCheck,
        };

        let report = |extra: &str| super::ReportSnapshot {
            checks: [
                (CHECK_SINGLE_SOCKET, true, "sockets=1".to_owned()),
                (CHECK_BRIDGE_LISTENING, true, "listening".to_owned()),
                (
                    CHECK_MOUNTS_MATCH,
                    false,
                    format!("missing=none;extra={extra}"),
                ),
                (CHECK_MOUNTS_PINNED, true, "pins=2".to_owned()),
            ]
            .into_iter()
            .map(|(name, ok, evidence)| ShimCheck {
                name: name.to_owned(),
                ok,
                evidence,
            })
            .collect(),
            ..super::ReportSnapshot::default()
        };
        let restart = FixAction::CopyCommand(crate::service_unit::RESTART_COMMAND.to_owned());
        let from_unit = |point: &str| {
            point
                .starts_with("/usr/lib/modules")
                .then(|| restart.clone())
        };
        let finding = |extra: &str, unit: &dyn Fn(&str) -> Option<FixAction>| {
            let result = super::door_check_with(&report(extra), unit);
            assert!(!result.passed);
            result.diagnostic.expect("a finding")
        };
        let never = |_: &str| None;

        let modules = finding("/usr/lib/modules:tmpfs:ro:nosuid+nodev+noexec", &from_unit);
        assert_eq!(modules.code.as_str(), "SANDBOX_049");
        assert!(
            modules.why.contains("Not in the plan: /usr/lib/modules."),
            "{}",
            modules.why
        );
        for way in ["humanitl daemon install", "daemon-reload"] {
            assert!(modules.why.contains(way), "{way}: {}", modules.why);
        }
        assert_eq!(modules.fix, Some(restart.clone()));

        let not_ours = finding("/usr/lib/modules/x:tmpfs:ro:-", &never);
        assert!(
            matches!(&not_ours.fix, Some(FixAction::OpenUrl(url)) if url.ends_with("#sandbox_049")),
            "{:?}",
            not_ours.fix
        );
        assert!(
            !not_ours.why.contains("ProtectKernelModules"),
            "{}",
            not_ours.why
        );

        let other = finding("/srv/x:tmpfs:rw:-,/opt/y:ext4:ro:-:covered", &from_unit);
        assert!(
            other.why.contains("Not in the plan: /srv/x, /opt/y."),
            "{}",
            other.why
        );
        assert!(
            matches!(&other.fix, Some(FixAction::OpenUrl(url)) if url.ends_with("#sandbox_049")),
            "{:?}",
            other.fix
        );
        for diagnostic in [&modules, &not_ours, &other] {
            assert!(
                !matches!(&diagnostic.fix, Some(FixAction::ChangeSetting { key, .. }) if key == "sandbox.backend"),
                "{:?}",
                diagnostic.fix
            );
        }
    }

    /// Der Shim maskiert `:` und `,` in Punkten nicht; gelesen wird nach der
    /// Form, und ein Punkt mit beiden Zeichen kommt ganz zurück.
    #[test]
    fn extra_mount_points_survive_colons_and_commas_in_a_path() {
        assert_eq!(
            super::extra_mount_points(
                "missing=none;extra=/a:b/c,d:tmpfs:ro:nosuid,/usr/lib/modules:tmpfs:ro:-:covered"
            ),
            ["/a:b/c,d", "/usr/lib/modules"]
        );
        assert_eq!(
            super::extra_mount_points("missing=/x:tmpfs:ro:-;extra=none"),
            Vec::<String>::new()
        );
        assert_eq!(
            super::extra_mount_points("entries=12"),
            Vec::<String>::new()
        );
    }

    /// HUM-470: Endete das Warten auf den Bericht, weil die Sandbox endete,
    /// sagt der Befund das, mit Zeit und Status, statt eine Frist zu nennen,
    /// die nie ablief. Nur ein echtes Ablaufen nennt die Frist.
    #[test]
    fn a_missing_report_says_why_the_wait_ended() {
        use std::os::unix::process::ExitStatusExt as _;
        use std::time::Duration;

        use super::{ReportSnapshot, no_report_evidence};

        let timeout = Duration::from_secs(60);
        let open = ReportSnapshot::default();
        let ended = no_report_evidence(
            timeout,
            Duration::from_millis(3200),
            &open,
            Some(std::process::ExitStatus::from_raw(256)),
        );
        assert!(ended.starts_with("no CHECK line from the shim"), "{ended}");
        assert!(
            ended.contains("the sandbox ended after 3.2s of 60s (exit status: 1)"),
            "{ended}"
        );
        assert!(!ended.contains("within"), "{ended}");

        let closed = ReportSnapshot {
            closed: true,
            other_lines: 2,
            ..ReportSnapshot::default()
        };
        let early = no_report_evidence(timeout, Duration::from_millis(500), &closed, None);
        assert_eq!(
            early,
            "no CHECK line from the shim after 0.5s of 60s; the report pipe is closed; 2 other \
             line(s) ignored"
        );

        let expired = no_report_evidence(timeout, timeout, &open, None);
        assert_eq!(expired, "no CHECK line from the shim within 60s");
    }

    /// HUM-433: Die Lebensleine geht zu, sobald der gestartete Prozess endet,
    /// auch wenn ein anderer Prozess die Ausgabe noch offen hält und die Leser
    /// deshalb noch warten. Unter der Kernel-Stufe ist das der Shim im Gast,
    /// der den Client überlebt; hier hält ein `sleep` im Hintergrund die
    /// Pipes drei Sekunden lang.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_lifeline_closes_when_the_program_ends_not_when_its_output_does() {
        use std::ffi::OsString;
        use std::path::PathBuf;
        use std::sync::Mutex;
        use std::time::{Duration, Instant};

        use humanitl_core::ids::SessionId;

        use crate::launcher::{EnvDelivery, LaunchOnce, LaunchPlan, StdioMode, Teardown};

        let (report, report_writer) = BwrapBackend::inherited_pipe("report").unwrap();
        let (lifeline, read) = crate::shim_fds::Lifeline::new().unwrap();
        let plan = LaunchPlan {
            session_dir: None,
            argv: ["/bin/sh", "-c", "sleep 3 & exit 0"]
                .into_iter()
                .map(OsString::from)
                .collect(),
            argv_env: Vec::new(),
            env: Vec::new(),
            fds: Vec::new(),
            files: Vec::new(),
            session: SessionId::new(),
            profile: "probe".into(),
            warnings: Vec::new(),
            unprotected: Vec::new(),
            env_delivery: EnvDelivery::Argv,
            program_env: Vec::new(),
            stdio: StdioMode::Capture,
            report_timeout: Duration::from_secs(1),
            teardown: Teardown::Process,
            program: PathBuf::from("/bin/sh"),
            once: Mutex::new(Some(LaunchOnce {
                inherit: vec![report_writer],
                report,
                status: None,
                output_sink: None,
                shells: None,
                detached: Some(crate::launcher::Detached {
                    lifeline,
                    handover: None,
                    backend_state: None,
                }),
            })),
        };
        let started = Instant::now();
        let _ = super::launch_plan(&plan);
        rustix::fs::fcntl_setfl(&read, rustix::fs::OFlags::NONBLOCK).unwrap();
        let mut buffer = [0u8; 8];
        let closed = loop {
            match rustix::io::read(&read, &mut buffer[..]) {
                Ok(0) => break true,
                _ if started.elapsed() > Duration::from_millis(2500) => break false,
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        assert!(
            closed,
            "the lifeline stayed open while a background process held the output"
        );
    }

    /// Unter der Sperre von `AppArmor` scheitert `bwrap` erst an `lo`, und die
    /// Pipe des Berichts ist zu, bevor sein Ende feststeht (GitHub #343). Der
    /// Start nennt trotzdem die Ursache und nicht `SANDBOX_013`. Eine Shell
    /// spielt `bwrap`: Pipe zu, Meldung, Ende nach 200 ms.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_start_blocked_by_apparmor_names_the_cause() {
        use std::os::fd::AsRawFd as _;
        use std::sync::Mutex;
        use std::time::Duration;

        use humanitl_core::ids::SessionId;

        use crate::launcher::{EnvDelivery, LaunchOnce, LaunchPlan, StdioMode, Teardown};

        let (report, report_writer) = BwrapBackend::inherited_pipe("report").unwrap();
        let script = format!(
            "n={}; exec {{n}}>&-; \
             echo 'bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted' >&2; \
             sleep 0.2; exit 1",
            report_writer.as_raw_fd()
        );
        let plan = LaunchPlan {
            session_dir: None,
            argv: ["/bin/bash", "-c", &script].map(Into::into).to_vec(),
            argv_env: Vec::new(),
            env: Vec::new(),
            fds: Vec::new(),
            files: Vec::new(),
            session: SessionId::new(),
            profile: "probe".into(),
            warnings: Vec::new(),
            unprotected: Vec::new(),
            env_delivery: EnvDelivery::Argv,
            program_env: Vec::new(),
            stdio: StdioMode::Capture,
            report_timeout: Duration::from_secs(1),
            teardown: Teardown::Process,
            program: "/bin/bash".into(),
            once: Mutex::new(Some(LaunchOnce {
                inherit: vec![report_writer],
                report,
                status: None,
                output_sink: None,
                shells: None,
                detached: None,
            })),
        };
        let err = super::launch_plan(&plan).expect_err("the start names its cause");
        // Welcher der beiden, hängt am Rechner, auf dem der Test läuft.
        assert!(
            ["SANDBOX_003", "SANDBOX_058"].contains(&err.code.as_str()),
            "{err}"
        );
        assert!(err.why.contains("RTM_NEWADDR"), "{}", err.why);
    }

    /// Ohne die Sperre von `AppArmor` als Grund rät kein Befund dazu, sie
    /// abzuschalten (GitHub #343).
    #[test]
    fn the_general_finding_never_turns_apparmor_off() {
        assert_eq!(
            super::userns_fix(Some("0\n")),
            "sudo sysctl -w kernel.unprivileged_userns_clone=1"
        );
        for other in [None, Some("1\n"), Some("")] {
            assert_eq!(super::userns_fix(other), "humanitl doctor");
        }
    }

    /// Die Frist des Berichts kommt aus den Optionen des Starts und reist mit
    /// dem Handle (HUM-428): Die Prüfung wartet so lange, wie der Start sagte,
    /// nicht so lange, wie die Vorgabe sagt, auch wenn eine andere Instanz des
    /// Backends prüft.
    #[test]
    fn the_check_waits_as_long_as_the_start_said() {
        use std::sync::Arc;
        use std::time::Duration;

        use crate::handle::{SandboxHandle, Shared};
        use crate::launcher::{SandboxBackend as _, Teardown};

        let shared = Arc::new(Shared::default());
        // Ohne eine Zeile und mit geschlossener Pipe endet das Warten sofort;
        // der Befund nennt die Frist, mit der gewartet wurde, und dass sie
        // nicht ablief (HUM-470).
        shared.close_report();
        let handle = SandboxHandle::new(
            humanitl_core::ids::SandboxId::nil(),
            0,
            String::new(),
            shared,
        )
        .with_launch(Teardown::Process, Duration::from_millis(300));
        let backend = BwrapBackend::fallback(humanitl_config::Paths::new(Env::from_pairs([(
            "HOME", "/home/u",
        )])));
        let results = backend.isolation_check(&handle);
        assert_eq!(results.len(), 3);
        for result in &results {
            assert!(!result.passed);
            assert!(result.evidence.contains("of 300ms"), "{result:?}");
            assert!(!result.evidence.contains("within"), "{result:?}");
        }
    }

    #[test]
    fn versions_compare_by_number_not_by_text() {
        assert_eq!(Version::parse("0.11.2"), Version(0, 11, 2));
        assert_eq!(Version::parse("bubblewrap 0.8"), Version(0, 8, 0));
        assert!(Version::parse("0.11.2") > MIN_BWRAP_VERSION);
        assert!(Version::parse("0.9") < Version::parse("0.10"));
        assert_eq!(Version::parse("nonsense"), Version(0, 0, 0));
        assert_eq!(Version(0, 8, 0).to_string(), "0.8.0");
    }

    #[test]
    fn the_userns_patterns_match_bwraps_messages_only() {
        for message in [
            "bwrap: setting up uid map: Permission denied",
            "bwrap: Creating new namespace failed, likely because the kernel does not support user namespaces.",
            "bwrap: No permissions to creating new namespace, likely because the kernel does not allow non-privileged user namespaces.",
            "bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted",
        ] {
            assert!(is_userns_failure(message), "{message}");
        }
        for message in [
            "bwrap: Can't find source path /nonexistent: No such file or directory",
            "bwrap: execvp /nonexistent: No such file or directory",
            "",
        ] {
            assert!(!is_userns_failure(message), "{message}");
        }
    }

    #[test]
    fn find_program_reads_path_from_the_given_env_only() {
        let err = BwrapBackend::find_program(&Env::from_pairs([("PATH", "/nonexistent")]))
            .expect_err("nothing there");
        assert_eq!(err.code.as_str(), "SANDBOX_001");
        assert!(err.why.contains("/nonexistent"), "{}", err.why);
        assert!(err.fix.is_some());

        let (_temp, dir) = crate::test_support::real_tempdir();
        let fake = dir.join("bwrap");
        crate::test_support::write_program(&fake, "#!/bin/sh\necho bubblewrap 0.0.1\n");
        let env = Env::from_pairs([("PATH", dir.display().to_string())]);
        let err = BwrapBackend::find_program(&env).expect_err("this account can change it");
        assert_eq!(err.code.as_str(), "SANDBOX_001");
        assert!(err.why.contains("passed over"), "{}", err.why);
        assert!(err.why.contains(&fake.display().to_string()), "{}", err.why);

        humanitl_config::system_tool::stand_ins_in(&dir);
        let found = BwrapBackend::find_program(&Env::from_pairs([(
            "PATH",
            format!("/nonexistent:{}", dir.display()),
        )]))
        .expect("found in the second entry");
        assert_eq!(found.path(), fake);
        assert_eq!(
            BwrapBackend::query_version(&found).expect("runs"),
            Version(0, 0, 1)
        );
        let err = BwrapBackend::detect_program(
            humanitl_config::Paths::new(Env::from_pairs([("HOME", "/home/u")])),
            &found,
        )
        .expect_err("0.0.1 is too old");
        assert_eq!(err.code.as_str(), "SANDBOX_002");
        assert!(err.why.contains("0.0.1"), "{}", err.why);
    }

    #[test]
    fn a_scrubbed_command_carries_no_environment() {
        let command = BwrapBackend::scrubbed_command(Path::new("/usr/bin/env"));
        assert_eq!(command.get_envs().count(), 0);
        let output = BwrapBackend::scrubbed_command(Path::new("/usr/bin/env"))
            .output()
            .expect("env runs");
        assert!(
            output.stdout.is_empty(),
            "the child saw: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }

    /// Ein memfd mit Inhalt liest sich von vorn, und danach lässt es sich
    /// weder beschreiben noch vergrößern.
    // `memfd_create` gibt es nur unter Linux (HUM-312).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_sealed_memfd_reads_its_content_from_the_start_and_refuses_writes() {
        let fd = BwrapBackend::sealed_memfd("humanitl-test", b"agent:x:1:1::/home/agent:/bin/sh\n")
            .expect("memfd");
        let mut file = std::fs::File::from(fd);
        let mut text = String::new();
        file.read_to_string(&mut text).expect("read");
        assert_eq!(text, "agent:x:1:1::/home/agent:/bin/sh\n");
        let err = std::io::Write::write_all(&mut file, b"more").expect_err("sealed");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(file.metadata().expect("meta").len(), 33);

        let empty = BwrapBackend::sealed_memfd("humanitl-mask", b"").expect("memfd");
        assert_eq!(
            std::fs::File::from(empty).metadata().expect("meta").len(),
            0
        );
    }

    /// Ein Profil mit `mounts.work.mode` und eine Sitzung mit `work_mode`.
    #[cfg(target_os = "linux")]
    fn work_setup(
        profile_mode: &str,
        session: humanitl_config::WorkMode,
    ) -> (
        crate::profile::SandboxProfile,
        crate::profile::SessionContext,
    ) {
        let profile = crate::profile::SandboxProfile::parse(
            &format!(
                "version = 1\nname = \"strict\"\n[mounts]\nwork = {{ dst = \"/work\", mode = \"{profile_mode}\" }}\n"
            ),
            Path::new("<test>"),
        )
        .expect("the profile parses");
        let context = crate::profile::SessionContext {
            session: humanitl_core::ids::SessionId::nil(),
            work_src: std::path::PathBuf::from("/home/u/proj"),
            work_mode: session,
            proxy_socket_src: std::path::PathBuf::from("/run/user/1000/humanitl/proxy/proxy.sock"),
            ca_cert_src: std::path::PathBuf::from("/home/u/ca.crt"),
            ca_bundle_src: std::path::PathBuf::from("/home/u/ca-bundle.crt"),
            shim_src: std::path::PathBuf::from("/usr/lib/humanitl/humanitl-shim"),
            session_env: Vec::new(),
            command: vec!["true".into()],
            files: Vec::new(),
            agent_depot: crate::agent::depot::DepotSession::default(),
            agent_program: None,
        };
        (profile, context)
    }

    /// Ein tmpfs-Verzeichnis für das Laufzeitverzeichnis, oder `None`.
    #[cfg(target_os = "linux")]
    fn tmpfs_dir() -> Option<tempfile::TempDir> {
        let dir = tempfile::tempdir_in("/dev/shm").ok()?;
        crate::disposable::require_tmpfs(dir.path()).ok()?;
        Some(dir)
    }

    /// Die Probe kennt, was `Layer::create` und das Einhängen verlangen,
    /// ohne etwas anzulegen (HUM-357, Review): ein Verzeichnis der Schichten,
    /// das nicht privat ist, und ein setuid installiertes `bwrap` sagen
    /// nein, statt dass der Start erst beim Anlegen scheitert.
    ///
    /// Mutationsbeweis: `probe_layer_dir` ohne `check_private` oder
    /// `overlay_host_support` ohne setuid-Prüfung, jeweils rot.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_probe_refuses_what_the_start_would_refuse() {
        use std::os::unix::fs::PermissionsExt as _;

        use crate::launcher::SandboxBackend as _;

        let Some(runtime) = tmpfs_dir() else {
            eprintln!("no tmpfs under /dev/shm; skipped");
            return;
        };
        // Die obere Schicht entstünde unter dem Laufzeitverzeichnis der Pfade
        // des Backends (HUM-428).
        let env = Env::from_pairs([
            ("HOME", "/home/u".to_owned()),
            (
                "XDG_RUNTIME_DIR",
                runtime.path().to_string_lossy().into_owned(),
            ),
        ]);
        let paths = humanitl_config::Paths::new(env);
        let runtime_dir = paths.runtime_dir().path;
        std::fs::create_dir_all(&runtime_dir).unwrap();
        let (profile, ctx) = work_setup("rw", humanitl_config::WorkMode::Rw);
        let options = crate::LaunchOptions::default();
        let request = crate::PlanRequest::new(&profile, &ctx, &options);
        let plain = runtime.path().join("bwrap");
        std::fs::write(&plain, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o755)).unwrap();
        let backend = BwrapBackend::unchecked(&plain, Version(0, 11, 0), paths.clone());
        backend
            .disposable_support(&request)
            .expect("everything is there");
        assert!(
            !runtime_dir.join("disposable").exists(),
            "the probe creates nothing"
        );

        let layers = runtime_dir.join("disposable");
        std::fs::create_dir(&layers).unwrap();
        std::fs::set_permissions(&layers, std::fs::Permissions::from_mode(0o755)).unwrap();
        let err = backend
            .disposable_support(&request)
            .expect_err("a layer directory others can read");
        assert_eq!(err.code.as_str(), "SANDBOX_030");
        assert!(err.why.contains("private directory"), "{}", err.why);
        std::fs::set_permissions(&layers, std::fs::Permissions::from_mode(0o700)).unwrap();
        backend
            .disposable_support(&request)
            .expect("a private layer directory");

        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o4755)).unwrap();
        if std::fs::metadata(&plain).unwrap().permissions().mode() & 0o4000 == 0 {
            eprintln!("the setuid bit does not stick here; the setuid case is skipped");
            return;
        }
        let err = backend
            .disposable_support(&request)
            .expect_err("setuid bubblewrap refuses --overlay");
        assert_eq!(err.code.as_str(), "SANDBOX_030");
        assert!(err.why.contains("setuid"), "{}", err.why);
    }

    /// Ein Profil, das `/work` nur lesbar einhängt, zeigt mit seinem Fix auf
    /// das Profil, nicht auf `sandbox.work_mode` (HUM-357, Review).
    ///
    /// Mutationsbeweis: wieder immer `sandbox.work_mode` als Fix, rot.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_read_only_profile_is_named_as_the_cause() {
        let env = Env::from_pairs([("HOME", "/home/u")]);
        let backend = BwrapBackend::unchecked(
            "/usr/bin/bwrap",
            Version(0, 11, 0),
            humanitl_config::Paths::new(env),
        );
        let (profile, ctx) = work_setup("ro", humanitl_config::WorkMode::Rw);
        let err = backend
            .overlay_support(&profile, &ctx)
            .expect_err("the profile mounts /work read-only");
        assert!(
            err.why.contains("profiles/sandbox/strict.toml"),
            "{}",
            err.why
        );
        assert_eq!(
            err.fix,
            Some(humanitl_core::FixAction::ChangeSetting {
                key: "sandbox.profile".to_owned(),
                value: "default".to_owned(),
            })
        );
        let (profile, ctx) = work_setup("rw", humanitl_config::WorkMode::Ro);
        let err = backend
            .overlay_support(&profile, &ctx)
            .expect_err("the session asks for read-only");
        assert_eq!(
            err.fix,
            Some(humanitl_core::FixAction::ChangeSetting {
                key: "sandbox.work_mode".to_owned(),
                value: "rw".to_owned(),
            })
        );
    }
}
