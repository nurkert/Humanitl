//! Das Sandbox-Backend für macOS: Seatbelt (HUM-323, `backlog/sprint-6.md`).
//!
//! Seatbelt ist die Sandbox des macOS-Kerns. `sandbox-exec -f profil.sb`
//! setzt ein Profil in der Sprache SBPL, und der Kern hält den Prozess und
//! jedes seiner Kinder daran; Chrome, `Codex` von `OpenAI` und `Claude Code`
//! (`sandbox-runtime`) nutzen es so. Ein Kind kann das Profil nicht ablegen.
//!
//! **Was anders ist als unter Linux.** Es gibt keine Namensräume und keine
//! Mounts. Der Agent sieht echte Pfade, und das Profil sagt je Pfad, was er
//! darf. Deshalb legt der Plan je Sitzung ein privates Verzeichnis an
//! ([`SessionLayout`]) und bildet die Sandbox-Pfade des Profils darauf ab
//! ([`PathMap`]): `/work` ist der Projektordner selbst, `/home/agent`,
//! `/tmp`, `/etc/humanitl` und `/run/humanitl` liegen im
//! Sitzungsverzeichnis. Die Abbildung gilt für die Umgebung, das Kommando
//! und den Text der Adapter-Dateien, damit ein Verweis wie
//! `/etc/humanitl/pi/llm-api-key` dort ankommt, wo die Datei liegt.
//!
//! **Das Profil** ([`SeatbeltPolicy::render`]) verbietet alles und erlaubt
//! dann: Lesen überall außer unter `/Users`, `/Volumes` und den temporären
//! Verzeichnissen ([`PRIVATE_TREES`]); dort nur das Projekt, das Sitzungsverzeichnis, die
//! zusätzlichen Ordner des Profils und einzelne Dateien (Shim, Agent).
//! Schreiben nur im Projekt (bei `rw`), im Sitzungsverzeichnis und an den
//! Terminals. Netz nur zum Proxy-Socket und zum Loopback-Port der Sitzung.
//! Die Masken des Profils werden zu Verboten auf genau diesen Pfaden. In SBPL
//! gewinnt die letzte passende Regel, deshalb stehen die Verbote am Ende.
//!
//! **Die Tür.** Auch hier lauscht der Shim auf Loopback und reicht an den
//! Proxy-Socket weiter. Loopback ist unter macOS mit dem Host geteilt, also
//! bekommt jede Sitzung einen freien Port, und das Profil erlaubt nur ihn.
//!
//! **Die Garantien** misst der Shim von innen und meldet sie mit denselben
//! fünf `CHECK`-Zeilen wie unter Linux; die Zuordnung zu den drei Garantien
//! ist dieselbe ([`crate::bwrap`]). Was sie unter macOS bedeuten, steht in
//! `bin/humanitl-shim/src/macos.rs` und in `docs/SECURITY.md`.
//!
//! **Die Wegwerf-Sandbox (HUM-374).** Mit [`crate::DisposableLayer::Clone`] in
//! den Optionen des Starts ist `/work` ein Klon des Projekts statt des
//! Projekts selbst; die Masken gelten im Klon, das echte Projekt steht als
//! `sealed` ganz am Ende des Profils, und `mounts.extra_rw` ist wie unter
//! Linux nur lesbar, damit kein Schreiben an der Durchsicht vorbeigeht.

use humanitl_core::shell::shell_path;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use humanitl_config::Paths;
use humanitl_config::WorkMode;
use humanitl_core::diagnostics::codes::{SANDBOX_001, SANDBOX_011, SANDBOX_030};
use humanitl_core::{Diagnostic, Severity};

use crate::bridge_env::bridges_json;
use crate::bwrap::BwrapBackend;
use crate::handle::SandboxHandle;
use crate::launcher::{
    CheckResult, DisposableLayer, EnvDelivery, IsolationLevel, LaunchOnce, LaunchOptions,
    LaunchPlan, PlanPreview, PlanRequest, SandboxBackend, StdioMode, Teardown,
};
use crate::profile::{
    Bridge, BridgeDirection, CA_BUNDLE_DST, CA_CERT_DST, MountPolicy, PROXY_SOCKET_DST, SHIM_DST,
    SandboxProfile, SessionContext, WORK_DST,
};

/// Das Programm, das ein Profil setzt und dann das Kommando startet.
pub const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// Der Name des Profils im Sitzungsverzeichnis.
pub const PROFILE_FILE: &str = "sandbox.sb";

/// Die Datei im Sitzungsverzeichnis, die den Prozess der Sitzung nennt. Der
/// Agent liest sie und kann sie nicht ändern: Das Verzeichnis selbst ist für
/// ihn nicht beschreibbar.
pub const SESSION_PID_FILE: &str = "pid";

/// Wie alt ein Sitzungsverzeichnis werden darf, bevor ein neuer Plan es
/// wegräumt. Das Alter allein sagt nichts über eine laufende Sitzung: Die
/// Zeit am Verzeichnis ändert sich nicht, wenn darunter in `home` oder `tmp`
/// gearbeitet wird. Eine Sitzung, deren Prozess noch lebt
/// ([`SESSION_PID_FILE`]), behält ihr Verzeichnis deshalb in jedem Alter.
pub const STALE_SESSION: Duration = Duration::from_secs(7 * 24 * 3600);

/// Die Suchpfade unter macOS, nach dem Verzeichnis des Agenten.
pub const SEARCH_PATH: &str = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

/// Der Suchpfad des ausgelieferten Profils (`profiles/sandbox/default.toml`).
/// Er beschreibt die Einhängungen unter Linux und ist keine Wahl des Nutzers:
/// Unter macOS stellte er `/usr/bin` vor Homebrew.
const SHIPPED_PROFILE_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

/// Der Suchpfad einer Sitzung unter macOS: der eingestellte
/// (`sandbox.env.PATH`, `[env].PATH` des Profils) und dahinter
/// [`SEARCH_PATH`] ohne Doppelte. Vor- und Nachprüfung rechnen mit derselben
/// Funktion, sonst urteilte die Vorprüfung über einen anderen Pfad als den,
/// unter dem das `exec` läuft. Der unveränderte Pfad des ausgelieferten
/// Profils zählt als nicht eingestellt, damit Homebrew vorn bleibt.
#[must_use]
pub fn session_search_path(configured: Option<&str>) -> String {
    let mut entries: Vec<&str> = configured
        .filter(|path| !path.is_empty() && *path != SHIPPED_PROFILE_PATH)
        .map_or_else(Vec::new, |path| path.split(':').collect());
    for dir in SEARCH_PATH.split(':') {
        if !entries.contains(&dir) {
            entries.push(dir);
        }
    }
    entries.join(":")
}

/// Wo unter macOS niemand außer dem Profil lesen darf: Heimverzeichnisse,
/// Laufwerke und die temporären Verzeichnisse aller Programme.
pub const PRIVATE_TREES: &[&str] = &[
    "/Users",
    "/Volumes",
    "/private/var/folders",
    "/private/tmp",
    "/private/var/tmp",
];

/// Die Mach-Dienste, die gewöhnliche Werkzeuge brauchen und die nichts nach
/// außen tragen: Benutzerdaten (`getpwuid`), Benachrichtigungen, Protokoll,
/// Einstellungen. Nicht dabei: `mDNSResponder` (DNS), `trustd` (lädt
/// Zertifikate nach), der Pasteboard-Server, `launchd` selbst und jeder Dienst
/// des Schlüsselbunds (`securityd`): `/usr/bin/security` darf der Agent
/// starten, doch ohne diesen Dienst findet es nichts (HUM-349).
pub const MACH_SERVICES: &[&str] = &[
    "com.apple.system.opendirectoryd.libinfo",
    "com.apple.system.notification_center",
    "com.apple.system.logger",
    "com.apple.logd",
    "com.apple.cfprefsd.daemon",
    "com.apple.cfprefsd.agent",
];

mod preview;

pub use preview::{
    PREVIEW_AGENT_PORT, PREVIEW_REPORT_FD, PREVIEW_SESSION_PORT, PREVIEW_STATUS_FD, SeatbeltPreview,
};

/// Die Abbildung der Sandbox-Pfade des Profils auf echte Pfade.
///
/// Geordnet vom längsten Präfix zum kürzesten, damit
/// `/run/humanitl/proxy.sock` vor `/run/humanitl` greift.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathMap {
    entries: Vec<(String, PathBuf)>,
}

impl PathMap {
    /// Eine Abbildung aus Paaren `(Sandbox-Pfad, Host-Pfad)`.
    #[must_use]
    pub fn new(entries: impl IntoIterator<Item = (String, PathBuf)>) -> Self {
        let mut entries: Vec<(String, PathBuf)> = entries
            .into_iter()
            .map(|(from, to)| (from.trim_end_matches('/').to_owned(), to))
            .collect();
        entries.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        Self { entries }
    }

    /// Dieselbe Abbildung mit weiteren Einträgen.
    #[must_use]
    pub fn with_entries(self, extra: impl IntoIterator<Item = (String, PathBuf)>) -> Self {
        Self::new(self.entries.into_iter().chain(extra))
    }

    /// Der Host-Pfad für einen Sandbox-Pfad, oder `None`, wenn kein Eintrag
    /// passt. Ein Eintrag passt auf sich selbst und auf alles darunter.
    #[must_use]
    pub fn map_path(&self, path: &Path) -> Option<PathBuf> {
        let text = path.to_str()?;
        self.entries.iter().find_map(|(from, to)| {
            let rest = text.strip_prefix(from.as_str())?;
            if rest.is_empty() {
                return Some(to.clone());
            }
            // Nur Bestandteile unterhalb des Ziels: `//x` oder `..` führten
            // mit `join` hinaus (Review HUM-323).
            let rest = Path::new(rest.strip_prefix('/')?);
            rest.components()
                .all(|component| matches!(component, Component::Normal(_)))
                .then(|| to.join(rest))
        })
    }

    /// Ersetzt jeden Sandbox-Pfad in einem Text durch seinen Host-Pfad, aber
    /// nur an Pfadgrenzen: `/work` in `/workspace` oder in `a/work` bleibt.
    #[must_use]
    pub fn map_text(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        let bytes = text.as_bytes();
        'scan: while at < text.len() {
            let before_ok = at == 0 || !is_path_byte(bytes[at - 1]);
            if before_ok && bytes[at] == b'/' {
                for (from, to) in &self.entries {
                    let end = at + from.len();
                    if text[at..].starts_with(from.as_str())
                        && bytes
                            .get(end)
                            .is_none_or(|&next| next == b'/' || !is_path_byte(next))
                    {
                        out.push_str(&to.to_string_lossy());
                        at = end;
                        continue 'scan;
                    }
                }
            }
            let ch = text[at..].chars().next().unwrap_or('\0');
            out.push(ch);
            at += ch.len_utf8().max(1);
        }
        out
    }
}

/// Ob ein Byte zu einem Pfadnamen gehören kann, für die Grenzen in
/// [`PathMap::map_text`].
const fn is_path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/' | b'~')
}

/// Das private Verzeichnis einer Sitzung und seine Teile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLayout {
    /// Das Verzeichnis selbst, 0700.
    pub root: PathBuf,
}

impl SessionLayout {
    /// Das Heimverzeichnis des Agenten.
    #[must_use]
    pub fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    /// Das temporäre Verzeichnis (`/tmp`, `/var/tmp`, `TMPDIR`).
    #[must_use]
    pub fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }

    /// Das Gegenstück zu `/etc` für die Dateien von Humanitl.
    #[must_use]
    pub fn etc(&self) -> PathBuf {
        self.root.join("etc")
    }

    /// Das Git-Verzeichnis, das der Agent statt `.git/config` sieht (HUM-366).
    #[must_use]
    pub fn git(&self) -> PathBuf {
        self.root.join("git")
    }

    /// Wo das `git` der Sitzung liegt (HUM-366), außerhalb des Schreibbaren.
    #[must_use]
    pub fn git_bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    /// Das Gegenstück zu `/run/humanitl`.
    #[must_use]
    pub fn run(&self) -> PathBuf {
        self.root.join("run")
    }

    /// Das Profil.
    #[must_use]
    pub fn profile(&self) -> PathBuf {
        self.root.join(PROFILE_FILE)
    }

    /// Die Abbildung der Sandbox-Pfade für diese Sitzung.
    #[must_use]
    pub fn path_map(&self, work: &Path, door: &Path, shim: &Path) -> PathMap {
        let mut pairs = vec![
            (WORK_DST.to_owned(), work.to_path_buf()),
            (crate::DEFAULT_HOME.to_owned(), self.home()),
            ("/tmp".to_owned(), self.tmp()),
            ("/var/tmp".to_owned(), self.tmp()),
            (
                crate::agent::AGENT_CONFIG_DIR.to_owned(),
                self.etc().join("humanitl"),
            ),
        ];
        // Die systemweiten Konfigurationsordner der Agenten aus ihren
        // Beschreibungen (GitHub #197). Der eines Agenten mit eigenem
        // Schalter gegen die Projektkonfiguration bleibt unbenutzt (HUM-371).
        pairs.extend(
            crate::agent::AdapterRegistry::builtin()
                .descriptors()
                .flat_map(|descriptor| descriptor.system_config_dirs.iter())
                .map(|dir| {
                    let below = dir.strip_prefix("/etc/").unwrap_or(dir);
                    ((*dir).to_owned(), self.etc().join(below))
                }),
        );
        pairs.extend([
            (
                CA_BUNDLE_DST.to_owned(),
                self.etc().join("ssl/certs/ca-certificates.crt"),
            ),
            (PROXY_SOCKET_DST.to_owned(), door.to_path_buf()),
            (SHIM_DST.to_owned(), shim.to_path_buf()),
            ("/run/humanitl".to_owned(), self.run()),
        ]);
        PathMap::new(pairs)
    }
}

/// Was das Profil einer Sitzung erlaubt; [`SeatbeltPolicy::render`] macht
/// daraus SBPL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatbeltPolicy {
    /// Der Projektordner, aufgelöst.
    pub work: PathBuf,
    /// Ob der Agent im Projekt schreiben darf.
    pub work_writable: bool,
    /// Das Sitzungsverzeichnis, nur lesbar: Darin liegen das Profil selbst,
    /// die Dateien des Adapters und der Verweis auf den Agenten.
    pub session: PathBuf,
    /// Die beschreibbaren Teile der Sitzung, `home` und `tmp`. Nie das
    /// Sitzungsverzeichnis selbst: Wer dort schreiben dürfte, ersetzte das
    /// Profil, mit dem die nächste Shell startet (Review HUM-323).
    pub session_writable: Vec<PathBuf>,
    /// Weitere Ordner, nur lesbar.
    pub read_only: Vec<PathBuf>,
    /// Weitere Ordner, lesbar und beschreibbar.
    pub writable: Vec<PathBuf>,
    /// Einzelne Dateien, nur lesbar (Shim, Agent-Programm).
    pub files: Vec<PathBuf>,
    /// Pfade unter dem Projekt, die weder gelesen noch geschrieben werden
    /// (`masked_files` und die `tmpfs` unter `/work`).
    pub masked: Vec<PathBuf>,
    /// Ordner zwischen Projekt und einer Maske; sie dürfen weder umbenannt
    /// noch gelöscht werden.
    pub locked: Vec<PathBuf>,
    /// Bäume, die weder gelesen noch geschrieben werden: bei einer
    /// Wegwerf-Sandbox das echte Projekt. Es kann außerhalb von
    /// [`PRIVATE_TREES`] liegen und wäre sonst samt seiner Masken lesbar.
    pub sealed: Vec<PathBuf>,
    /// Der Proxy-Socket, die einzige Tür.
    pub door: PathBuf,
    /// Der Loopback-Port der Sitzung.
    pub port: u16,
    /// Host-Installationen eines Depot-Agenten (HUM-518), wie das Rezept sie
    /// nennt und aufgelöst: Seatbelt kennt keine Einhängungen, die Masken
    /// sind Verbote für `file-read*` und `process-exec` hinter der Regel, die
    /// das Lesen außerhalb der privaten Bäume erlaubt.
    pub agent_masks: Vec<PathBuf>,
    /// Der zweite Port der Sitzung: Hier darf ein Agent seinen eigenen lokalen
    /// Server betreiben (HUM-365). Unter Linux hat er dafür ein ganzes eigenes
    /// Loopback; hier ist Loopback geteilt, und das Profil nennt deshalb genau
    /// einen zufälligen Port statt eines festen, hinter dem ein Dienst des
    /// Hosts lauschen könnte.
    pub agent_port: u16,
}

impl SeatbeltPolicy {
    /// Hält [`files`](Self) unter dem schreibbaren [`home`](Self) unveränderlich
    /// (HUM-370): die Datei selbst und die Ordner bis `home` einschließlich, sonst legte der
    /// Agent per Umbenennen eine eigene an ihre Stelle. Unter Linux sind es
    /// schreibgeschützte Einhängungen.
    fn protect(&mut self, files: &[PathBuf], home: &Path) {
        for file in files {
            self.locked.push(file.clone());
            let parents = file.ancestors().skip(1);
            self.locked.extend(
                parents
                    .take_while(|dir| *dir != home)
                    .map(Path::to_path_buf),
            );
            self.locked.push(home.to_path_buf());
        }
        self.locked.sort();
        self.locked.dedup();
    }

    /// Der Netzwerkteil des Profils.
    fn render_network(&self, out: &mut String) {
        out.push_str(
            ";; Network: the proxy socket and the session's two loopback ports, nothing else.\n",
        );
        let _ = writeln!(
            out,
            "(allow network-outbound (remote unix-socket (path-literal {})))",
            quote_path(&self.door)
        );
        for port in [self.port, self.agent_port] {
            let local = quote(&format!("localhost:{port}"));
            let _ = writeln!(out, "(allow network-outbound (remote ip {local}))");
            let _ = writeln!(out, "(allow network-bind (local ip {local}))");
            let _ = writeln!(out, "(allow network-inbound (local ip {local}))");
        }
        out.push('\n');
    }

    /// Das Profil als SBPL-Text.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(
            ";; Humanitl Seatbelt profile (HUM-323). Generated per session; do not edit.\n\
             ;; In SBPL the last matching rule wins.\n\
             (version 1)\n(deny default)\n\n\
             ;; Processes: start programs, only signal or inspect the own sandbox.\n\
             (allow process-exec)\n(allow process-fork)\n\
             (allow signal (target same-sandbox))\n\
             (allow process-info* (target same-sandbox))\n\
             (allow sysctl-read)\n\
             (allow pseudo-tty)\n\
             (allow file-ioctl (literal \"/dev/tty\") (regex #\"^/dev/ttys[0-9]+$\"))\n\
             (allow ipc-posix-sem)\n(allow ipc-posix-shm)\n",
        );
        out.push_str("(allow mach-lookup");
        for service in MACH_SERVICES {
            let _ = write!(out, " (global-name {})", quote(service));
        }
        out.push_str(")\n\n");

        out.push_str(
            ";; Reading: everything but the private trees, then what the session needs.\n",
        );
        out.push_str("(allow file-read*)\n(deny file-read*");
        for tree in PRIVATE_TREES {
            let _ = write!(out, " (subpath {})", quote(tree));
        }
        out.push_str(")\n");
        let mut readable = vec![&self.work, &self.session];
        readable.extend(&self.read_only);
        readable.extend(&self.writable);
        out.push_str("(allow file-read*");
        for dir in &readable {
            let _ = write!(out, " (subpath {})", quote_path(dir));
        }
        for file in self.files.iter().chain(std::iter::once(&self.door)) {
            let _ = write!(out, " (literal {})", quote_path(file));
        }
        out.push_str(")\n");
        // Wer `/Users/name/projekt` öffnet, muss die Ordner darüber nennen
        // können (`realpath`, `getcwd`), aber nicht ihren Inhalt lesen.
        let mut ancestors: Vec<&Path> = readable
            .iter()
            .map(|dir| dir.as_path())
            .chain(self.files.iter().map(PathBuf::as_path))
            .chain(std::iter::once(self.door.as_path()))
            .flat_map(Path::ancestors)
            .collect();
        ancestors.sort();
        ancestors.dedup();
        out.push_str("(allow file-read-metadata");
        for dir in ancestors {
            let _ = write!(out, " (literal {})", quote_path(dir));
        }
        out.push_str(")\n\n");

        out.push_str(";; Writing: the session, the project when it is writable, the terminals.\n");
        out.push_str("(allow file-write*");
        for dir in &self.session_writable {
            let _ = write!(out, " (subpath {})", quote_path(dir));
        }
        if self.work_writable {
            let _ = write!(out, " (subpath {})", quote_path(&self.work));
        }
        for dir in &self.writable {
            let _ = write!(out, " (subpath {})", quote_path(dir));
        }
        // `/dev/stdout` und `/dev/fd/N` öffnen nur, was der Prozess schon hält.
        out.push_str(
            " (literal \"/dev/null\") (literal \"/dev/tty\") (literal \"/dev/stdout\") \
             (literal \"/dev/stderr\") (regex #\"^/dev/fd/[0-9]+$\"))\n",
        );
        // Fremde Terminals des Nutzers bleiben zu: Das eigene erbt der Agent
        // als Deskriptor und erreicht es als `/dev/tty`; `stat` bleibt
        // erlaubt, sonst fände `ttyname(3)` das eigene nicht. Ein neues legt er
        // über `/dev/ptmx` an; dessen Untertanenseite trägt dann die
        // Erweiterung `com.apple.sandbox.pty`, die nur er bekommt (Review
        // HUM-323).
        out.push_str(
            "(deny file-read-data file-write* (regex #\"^/dev/ttys[0-9]+$\"))\n\
             (allow file-read* file-write* file-ioctl (literal \"/dev/ptmx\"))\n\
             (allow file-read-data file-write* (require-all (regex #\"^/dev/ttys[0-9]+$\") \
             (extension \"com.apple.sandbox.pty\")))\n\n",
        );

        self.render_network(&mut out);

        self.render_denials(&mut out);
        out
    }

    /// Die Verbote am Ende des Profils; die letzte passende Regel gewinnt.
    fn render_denials(&self, out: &mut String) {
        // In SBPL the last matching rule wins: these come after
        // `(allow file-read*)` and `(allow process-exec)` above (HUM-518).
        if !self.agent_masks.is_empty() {
            out.push_str(";; Host installs of agents from the depot: neither read nor started.\n");
            out.push_str("(deny file-read* process-exec");
            for path in &self.agent_masks {
                let _ = write!(out, " (subpath {})", quote_path(path));
            }
            out.push_str(")\n");
        }
        if !self.masked.is_empty() {
            out.push_str(";; Masks of the profile: neither read nor written.\n");
            out.push_str("(deny file-read* file-write*");
            for path in &self.masked {
                let _ = write!(out, " (subpath {})", quote_path(path));
            }
            out.push_str(")\n");
        }
        if !self.locked.is_empty() {
            out.push_str("(deny file-write*");
            for path in &self.locked {
                let _ = write!(out, " (literal {})", quote_path(path));
            }
            out.push_str(")\n");
        }
        if !self.sealed.is_empty() {
            out.push_str(";; The real project of a disposable sandbox.\n");
            out.push_str("(deny file-read* file-write*");
            for path in &self.sealed {
                let _ = write!(out, " (subpath {})", quote_path(path));
            }
            out.push_str(")\n");
        }
    }
}

/// The paths of host installs of depot agents that exist on this machine,
/// as listed and resolved (HUM-518).
fn depot_masks(session: &SessionContext) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = session
        .agent_depot
        .masks()
        .into_iter()
        .flat_map(|mask| [mask.listed, mask.target])
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

/// Ein SBPL-Zeichenkettenliteral.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        if matches!(ch, '"' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

fn quote_path(path: &Path) -> String {
    quote(&path.to_string_lossy())
}

/// Das Seatbelt-Backend.
#[derive(Debug, Clone)]
pub struct SeatbeltBackend {
    program: PathBuf,
    paths: Paths,
}

impl SeatbeltBackend {
    /// Findet `sandbox-exec`.
    ///
    /// # Errors
    ///
    /// `SANDBOX_001`, wenn es fehlt; es gehört zu jedem macOS.
    pub fn detect(paths: Paths) -> Result<Self, Diagnostic> {
        let program = PathBuf::from(SANDBOX_EXEC);
        if !program.is_file() {
            return Err(Diagnostic::builder(SANDBOX_001, Severity::Blocking)
                .why(format!(
                    "{SANDBOX_EXEC} is missing; it is part of macOS and the sandbox needs it"
                ))
                .build());
        }
        Ok(Self::unchecked(program, paths))
    }

    /// Die Fassung als Text, für den Zwischenspeicher des Probestarts
    /// (HUM-436): die Build-Nummer von macOS (`kern.osversion`).
    /// `sandbox-exec` hat keine eigene Fassung; es kommt mit dem System, und
    /// ein Update des Systems kann es ändern. Leer, wenn sie nicht lesbar ist.
    #[must_use]
    pub fn tool_version(&self) -> String {
        std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "kern.osversion"])
            .env_clear()
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap_or_default()
    }

    /// Ohne Prüfung, für Tests und den Rückfall, wenn `detect` scheitert.
    #[must_use]
    pub fn unchecked(program: impl Into<PathBuf>, paths: Paths) -> Self {
        Self {
            program: program.into(),
            paths,
        }
    }

    /// Ohne Prüfung, mit [`SANDBOX_EXEC`]: der Rückfall, wenn [`Self::detect`]
    /// scheitert (dieselbe Form wie [`BwrapBackend::fallback`]).
    #[must_use]
    pub fn fallback(paths: Paths) -> Self {
        Self::unchecked(SANDBOX_EXEC, paths)
    }

    /// `sandbox-exec`.
    #[must_use]
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Die Pfade, gegen die geplant wird.
    #[must_use]
    pub const fn paths(&self) -> &Paths {
        &self.paths
    }

    /// Das Projekt der Sandbox: der Klon einer Wegwerf-Sandbox oder das
    /// geprüfte Projekt selbst.
    ///
    /// # Errors
    ///
    /// `SANDBOX_030`, wenn die Optionen ein Overlay nennen; unter Seatbelt
    /// ist die Wegwerf-Schicht ein Klon (HUM-374). `SANDBOX_006`, wenn der
    /// Klon sich nicht auflösen lässt.
    fn work_of(options: &LaunchOptions, project: &Path) -> Result<PathBuf, Diagnostic> {
        match &options.disposable {
            None => Ok(project.to_path_buf()),
            Some(DisposableLayer::Clone(clone)) => canonical(clone),
            Some(DisposableLayer::Overlay(dirs)) => {
                Err(Diagnostic::builder(SANDBOX_030, Severity::Blocking)
                    .why(format!(
                        "a working copy under Seatbelt is a clone of the project, not \
                         the overlay {}; the caller chose the layer of another backend",
                        dirs.upper.display()
                    ))
                    .build())
            }
        }
    }

    /// Wo die Sitzungsverzeichnisse liegen.
    fn sessions_dir(&self) -> PathBuf {
        self.paths.runtime_dir().path.join("sessions")
    }

    /// Weitere Shells: derselbe Shim ohne Bridge unter demselben Profil, nur am
    /// eigenen Terminal des Daemons (wie unter Linux, HUM-299). Den Bericht und
    /// die Bridge der Sitzung bekommen sie nicht.
    fn shell_seed(
        &self,
        stdio: StdioMode,
        layout: &SessionLayout,
        shim: &Path,
        work: &Path,
        env: &[(String, String)],
    ) -> Option<crate::shell::DoorSeed> {
        stdio.pty_size().map(|_| {
            crate::shell::DoorSeed::Spawn(crate::shell::SpawnSpec {
                program: self.program.clone(),
                args: vec![
                    "-f".into(),
                    layout.profile().into_os_string(),
                    shim.as_os_str().to_owned(),
                    "--no-bridge".into(),
                    "--chdir".into(),
                    work.as_os_str().to_owned(),
                    "--controlling-terminal".into(),
                ],
                env: env
                    .iter()
                    .filter(|(key, _)| {
                        key != crate::bridge_env::ENV_REPORT_FD
                            && key != crate::bridge_env::ENV_BRIDGES
                    })
                    .cloned()
                    .collect(),
            })
        })
    }

    /// Die Abbildung der Sitzung samt den nur lesbaren Orten.
    fn session_map(
        request: &PlanRequest<'_>,
        layout: &SessionLayout,
        work: &Path,
        door: &Path,
        shim: &Path,
    ) -> PathMap {
        layout
            .path_map(work, door, shim)
            .with_entries(Self::bind_entries(request.options))
            .with_entries(Self::depot_entries(request.session))
    }

    /// The depot's two places as entries of the map (HUM-518): the program
    /// directory at its resolved version, the configuration at the scratch.
    fn depot_entries(session: &SessionContext) -> Vec<(String, PathBuf)> {
        session
            .agent_depot
            .mount
            .iter()
            .flat_map(|mount| {
                [
                    (
                        crate::agent::AGENT_PROGRAM_DIR.to_owned(),
                        mount.program_dir.canonicalize().ok(),
                    ),
                    (
                        crate::agent::depot::DEPOT_CONFIG_DST.to_owned(),
                        mount
                            .scratch
                            .as_ref()
                            .and_then(|scratch| scratch.canonicalize().ok()),
                    ),
                ]
            })
            .filter_map(|(dst, src)| Some((dst, src?)))
            .collect()
    }

    /// Die nur lesbaren Orte als Einträge der Abbildung, ihr Ziel auf den
    /// aufgelösten Pfad: `--tests-dir` nennt `/tests/escape`, und das Kommando
    /// muss dort ankommen, wo das Profil das Lesen erlaubt.
    fn bind_entries(options: &LaunchOptions) -> Vec<(String, PathBuf)> {
        options
            .session_ro
            .iter()
            .filter_map(|(src, dst)| Some((dst.to_str()?.to_owned(), src.canonicalize().ok()?)))
            .collect()
    }

    /// Legt das Verzeichnis der Sitzung frisch an und räumt alte weg.
    fn create_layout(&self, session: &SessionContext) -> Result<SessionLayout, Diagnostic> {
        let parent = self.sessions_dir();
        std::fs::create_dir_all(&parent)
            .and_then(|()| {
                std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700))
            })
            .map_err(|err| layout_failed(&parent, &err))?;
        sweep_stale(&parent);
        let root = parent.join(session.session.to_string());
        if root.exists() {
            std::fs::remove_dir_all(&root).map_err(|err| layout_failed(&root, &err))?;
        }
        let layout = SessionLayout { root };
        for dir in [
            layout.root.clone(),
            layout.home(),
            layout.tmp(),
            layout.etc().join("humanitl"),
            layout.etc().join("ssl/certs"),
            layout.run().join("agent"),
        ] {
            std::fs::create_dir_all(&dir)
                .and_then(|()| {
                    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                })
                .map_err(|err| layout_failed(&dir, &err))?;
        }
        // Kanonisch: Das Profil vergleicht aufgelöste Pfade, und unter macOS
        // liegt das temporäre Verzeichnis hinter dem Verweis `/var`.
        let root = layout
            .root
            .canonicalize()
            .map_err(|err| layout_failed(&layout.root, &err))?;
        Ok(SessionLayout { root })
    }

    /// Was sich vor dem Start prüfen lässt; der aufgelöste Projektordner.
    fn check(&self, request: &PlanRequest<'_>) -> Result<PathBuf, Diagnostic> {
        let PlanRequest {
            profile,
            session,
            options,
        } = *request;
        // Seatbelt has no mounts: a maintenance run's work directory under
        // the daemon's data directory cannot stand in the place of a project
        // here (HUM-563).
        if session.agent_depot.maintenance_home.is_some() {
            let refusal = Diagnostic::builder(
                humanitl_core::diagnostics::codes::AGENT_015,
                Severity::Blocking,
            );
            // A sign-in or configuration run starts the agent (GitHub #191):
            // what works here instead is the agent's own access key.
            let Some(agent) = session.agent_depot.maintenance_program.as_deref() else {
                return Err(refusal
                    .why(
                        "the session is a maintenance run of the isolated installation, and Seatbelt cannot \
                         give it its own working folder in the place of a project yet"
                            .to_owned(),
                    )
                    .build());
            };
            return Err(refusal
                .why(format!(
                    "the session is a sign-in or configuration run of the isolated installation, and \
                     Seatbelt cannot give it its own working folder in the place of a project yet; \
                     on macOS {agent} takes an access key of its own from the keyring instead"
                ))
                .fix(humanitl_core::FixAction::CopyCommand(format!(
                    "humanitl agents key set {agent}"
                )))
                .build());
        }
        let policy = MountPolicy::from_paths(&self.paths);
        profile.validate_with(&policy)?;
        BwrapBackend::check_work_dir(profile, session)?;
        policy.check_work_dir(&session.work_src)?;
        let work = session.work_src.canonicalize().map_err(|err| {
            Diagnostic::builder(
                humanitl_core::diagnostics::codes::SANDBOX_006,
                Severity::Blocking,
            )
            .why(format!(
                "the project folder {} cannot be resolved: {err}",
                session.work_src.display()
            ))
            .build()
        })?;
        policy.check_work_dir(&work)?;
        if let Some(approved) = &options.approved_work_dir
            && work != *approved
        {
            return Err(Diagnostic::builder(
                humanitl_core::diagnostics::codes::SANDBOX_006,
                Severity::Blocking,
            )
            .why(format!(
                "the project folder {} was checked at {}, but it lies at {} now; \
                 a symbolic link in its path leads elsewhere, so it is not used",
                session.work_src.display(),
                approved.display(),
                work.display()
            ))
            .fix(crate::work_dir::choose_folder_fix())
            .build());
        }
        BwrapBackend::check_proxy_socket_in(&self.paths, session)?;
        BwrapBackend::check_regular_file(&session.ca_cert_src, "CA certificate")?;
        BwrapBackend::check_regular_file(&session.ca_bundle_src, "CA bundle")?;
        BwrapBackend::check_shim(session)?;
        Ok(work)
    }

    /// Das Profil der Sitzung.
    #[allow(clippy::too_many_arguments)]
    fn policy(
        request: &PlanRequest<'_>,
        project: &Path,
        work: &Path,
        layout: &SessionLayout,
        files: Vec<PathBuf>,
        door: &Path,
        ports: (u16, u16),
    ) -> SeatbeltPolicy {
        // Direkt wie unter Linux nur über das, was es im Projekt gibt; was
        // fehlt, nennt der Plan als ungeschützt (HUM-043). Ein Klon trägt jede
        // eingestellte Maske, denn was der Agent dort anlegt, käme sonst mit
        // der Übernahme ins Projekt. Gefragt wird das echte Projekt: Im Klon
        // fehlen sie schon.
        let PlanRequest {
            profile,
            session,
            options,
        } = *request;
        let disposable = work != project;
        let present = present_masks(profile, project);
        let resolved = resolved_masks(project, &present);
        let relative = if disposable {
            clone_masks(profile, project)
        } else {
            present
        };
        let mut masked: Vec<PathBuf> = relative.iter().map(|rest| work.join(rest)).collect();
        // Seatbelt prüft den aufgelösten Pfad: Eine Maske, die über einen
        // Symlink führt, hielte nur auf ihrem Ziel.
        masked.extend(resolved.iter().map(|path| {
            path.strip_prefix(project)
                .map_or_else(|_| path.clone(), |rest| work.join(rest))
        }));
        masked.sort();
        masked.dedup();

        let mut read_only: Vec<PathBuf> = profile
            .mounts
            .extra_ro
            .iter()
            .filter_map(|path| path.canonicalize().ok())
            .collect();
        read_only.extend(
            options
                .session_ro
                .iter()
                .filter_map(|(src, _)| src.canonicalize().ok()),
        );
        let mut writable: Vec<PathBuf> = profile
            .mounts
            .extra_rw
            .iter()
            .filter_map(|path| path.canonicalize().ok())
            .collect();
        // Was der Agent dort schriebe, ginge an der Durchsicht vorbei; unter
        // Linux hängt dieselbe Regel `extra_rw` nur lesbar ein (HUM-350).
        if disposable {
            read_only.append(&mut writable);
        }
        // Das Agent-Depot (HUM-518): der Versionsordner nur `file-read*`,
        // der Arbeitsordner der Sitzung lesbar und beschreibbar.
        if let Some(mount) = &session.agent_depot.mount {
            read_only.extend(mount.program_dir.canonicalize().ok());
            writable.extend(
                mount
                    .scratch
                    .as_ref()
                    .and_then(|scratch| scratch.canonicalize().ok()),
            );
        }
        // Die Ordner zwischen Projekt und Maske dürfen weder umbenannt noch
        // gelöscht werden: Sonst zöge `mv .git .gitx` die Maske von
        // `.git/hooks` ab, und `mv .gitx .git` brächte den Inhalt zurück
        // (Review HUM-323).
        // Ein Ziel außerhalb des Projekts zählt überall, wo das Profil Ordner
        // ändern lässt: Sonst zöge `mv` dort die Maske ebenso ab (HUM-374).
        let mutable: Vec<PathBuf> = writable
            .iter()
            .cloned()
            .chain([layout.home(), layout.tmp()])
            .collect();
        let mut locked = locked_above(work, &mutable, &masked);
        // Die Wurzel eines Klons bleibt, wo sie ist: Wer sie löscht und dort
        // einen Symlink hinterlegt, lenkte alles Lesen danach um (HUM-374).
        if disposable {
            locked.push(work.to_path_buf());
        }
        SeatbeltPolicy {
            work: work.to_path_buf(),
            work_writable: profile.effective_work_mode(session.work_mode) == WorkMode::Rw,
            session: layout.root.clone(),
            session_writable: vec![layout.home(), layout.tmp(), layout.git()],
            read_only,
            writable,
            files,
            masked,
            locked,
            // Dazu der Name, unter dem der Klon nach dem Ende liegt: Liegt das
            // Laufzeitverzeichnis außerhalb von `PRIVATE_TREES`, wäre er sonst
            // lesbar (HUM-374).
            sealed: if disposable {
                vec![
                    project.to_path_buf(),
                    work.with_file_name(crate::disposable::SEALED),
                ]
            } else {
                Vec::new()
            },
            door: door.to_path_buf(),
            port: ports.0,
            agent_port: ports.1,
            agent_masks: depot_masks(session),
        }
    }
}

/// Alle eingestellten Masken unter dem Projekt, relativ zu ihm, ob es sie
/// beim Start gibt oder nicht, dazu die Ziele vorhandener Symlink-Masken
/// im Projekt (HUM-374). Was es davon gibt, kommt nicht mit in den Klon;
/// was es nicht gibt, darf der Agent dort nicht anlegen.
#[must_use]
pub fn clone_masks(profile: &SandboxProfile, project: &Path) -> Vec<PathBuf> {
    let present = present_masks(profile, project);
    let mut masks: Vec<PathBuf> = profile
        .mounts
        .tmpfs
        .iter()
        .cloned()
        .chain(profile.effective_masked_files())
        .filter_map(|path| under_work(&path))
        .filter(|rest| !rest.as_os_str().is_empty())
        .chain(
            resolved_masks(project, &present)
                .iter()
                .filter_map(|path| path.strip_prefix(project).ok())
                .map(Path::to_path_buf),
        )
        .collect();
    masks.sort();
    masks.dedup();
    masks
}

/// Ob der Prozess, den dieses Sitzungsverzeichnis nennt, noch lebt.
///
/// Ein fremder Prozess unter einer wiederverwendeten Nummer zählt als lebend;
/// das kostet nur Aufschub bis zum nächsten Plan.
fn session_is_live(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(SESSION_PID_FILE))
        .ok()
        .and_then(|text| text.trim().parse::<i32>().ok())
        .and_then(rustix::process::Pid::from_raw)
        .is_some_and(|pid| {
            !matches!(
                rustix::process::test_kill_process(pid),
                Err(rustix::io::Errno::SRCH)
            )
        })
}

/// Entfernt Sitzungsverzeichnisse, die älter sind als [`STALE_SESSION`] und
/// deren Prozess nicht mehr lebt.
fn sweep_stale(parent: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age > STALE_SESSION);
        if old && !session_is_live(&entry.path()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn layout_failed(path: &Path, err: &std::io::Error) -> Diagnostic {
    Diagnostic::builder(SANDBOX_011, Severity::Blocking)
        .why(format!(
            "cannot prepare the session directory {}: {err}",
            path.display()
        ))
        .build()
}

/// Der aufgelöste Pfad einer Datei, die es geben muss.
fn canonical(path: &Path) -> Result<PathBuf, Diagnostic> {
    path.canonicalize().map_err(|err| layout_failed(path, &err))
}

/// Ein freier Loopback-Port für die Tür dieser Sitzung.
/// Die Ports, die `OpenCode` für seinen Hintergrunddienst fest wählt (HUM-365).
/// Hinter ihnen kann ein Dienst des Hosts lauschen, also sind sie nie der Port
/// einer Sitzung.
const AGENT_SERVICE_PORTS: [u16; 2] = [49_374, 49_375];

/// Ein Port für diese Sitzung: frei auf beiden Loopback-Adressen, denn das
/// Profil kennt nur `localhost` und erlaubt damit IPv4 und IPv6 zugleich. Wer
/// auf `[::1]` lauscht, stünde sonst dem Agenten offen (HUM-365).
fn session_port(taken: Option<u16>) -> Result<u16, Diagnostic> {
    loop {
        let port = free_port()?;
        if Some(port) == taken || AGENT_SERVICE_PORTS.contains(&port) {
            continue;
        }
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, port));
        if v6.is_ok() || v6.is_err_and(|err| err.kind() == std::io::ErrorKind::AddrNotAvailable) {
            return Ok(port);
        }
    }
}

fn free_port() -> Result<u16, Diagnostic> {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .and_then(|listener| listener.local_addr())
        .map(|addr| addr.port())
        .map_err(|err| {
            Diagnostic::builder(SANDBOX_011, Severity::Blocking)
                .why(format!("no free loopback port for the proxy bridge: {err}"))
                .build()
        })
}

/// Schreibt eine Datei neu, mit genau diesem Modus.
fn write_file(path: &Path, content: &[u8], mode: u32) -> Result<(), Diagnostic> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| layout_failed(parent, &err))?;
    }
    let _ = std::fs::remove_file(path);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(content))
        .and_then(|()| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)))
        .map_err(|err| layout_failed(path, &err))
}

/// Legt CA, Bündel und die Dateien des Adapters ins Sitzungsverzeichnis,
/// ihren Text auf die echten Pfade abgebildet.
fn place_files(
    session: &SessionContext,
    map: &PathMap,
    warnings: &mut Vec<Diagnostic>,
) -> Result<(), Diagnostic> {
    // Die Dateien der Sitzung: CA, Bündel, Adapter-Dateien.
    let ca = std::fs::read(&session.ca_cert_src)
        .map_err(|err| layout_failed(&session.ca_cert_src, &err))?;
    let bundle = std::fs::read(&session.ca_bundle_src)
        .map_err(|err| layout_failed(&session.ca_bundle_src, &err))?;
    let mapped = |dst: &str| map.map_path(Path::new(dst)).unwrap_or_default();
    write_file(&mapped(CA_CERT_DST), &ca, 0o444)?;
    write_file(&mapped(CA_BUNDLE_DST), &bundle, 0o444)?;
    session.agent_depot.clear_targets(&session.files)?;
    for file in &session.files {
        let Some(target) = adapter_target(map, &file.dst) else {
            warnings.push(
                Diagnostic::builder(SANDBOX_011, Severity::Warning)
                    .why(format!(
                        "{} has no place in the macOS sandbox and is left out",
                        file.dst.display()
                    ))
                    .build(),
            );
            continue;
        };
        let content = zeroize::Zeroizing::new(match std::str::from_utf8(&file.content) {
            Ok(text) if file.text => map.map_text(text).into_bytes(),
            _ => file.content.clone(),
        });
        write_file(&target, &content, file.mode)?;
    }
    Ok(())
}

/// Wo eine Datei des Adapters unter macOS wirklich liegt. `None` für ein Ziel
/// ohne Platz und für eines unter `/work`.
fn adapter_target(map: &PathMap, dst: &Path) -> Option<PathBuf> {
    map.map_path(dst).filter(|_| under_work(dst).is_none())
}

/// Hält die Dateien des Adapters in den beiden Ordnern unveränderlich, in
/// denen der Agent schreibt: `home` und die Kopie der Konfiguration aus dem
/// Depot (GitHub #303).
///
/// In der Kopie liegt, was der Mensch gespeichert hat, auch ein Ordner in
/// anderer Schreibweise (`Skills`), den ein Dateisystem ohne Unterscheidung
/// von Groß und Klein für denselben hält. Seatbelt vergleicht aufgelöste
/// Pfade; gesperrt wird deshalb der Ort, an dem die Datei wirklich liegt.
///
/// # Errors
///
/// `SANDBOX_011`, wenn eine geschriebene Datei außerhalb der Kopie liegt.
fn protect_files(
    policy: &mut SeatbeltPolicy,
    session: &SessionContext,
    map: &PathMap,
    home: &Path,
) -> Result<(), Diagnostic> {
    let copy = map.map_path(Path::new(crate::agent::depot::DEPOT_CONFIG_DST));
    for file in &session.files {
        let Some(target) = adapter_target(map, &file.dst) else {
            continue;
        };
        if target.starts_with(home) {
            policy.protect(std::slice::from_ref(&target), home);
        } else if let Some(copy) = copy.as_deref().filter(|copy| target.starts_with(copy)) {
            // Eine Vorschau hat noch nichts geschrieben; dann gilt der Name.
            let real = target.canonicalize().unwrap_or_else(|_| target.clone());
            if !real.starts_with(copy) {
                let outside = std::io::Error::other("a file of Humanitl lies outside the copy");
                return Err(layout_failed(&real, &outside));
            }
            policy.protect(&[real], copy);
        }
    }
    Ok(())
}

/// Was aus der echten `.git/config` in die der Sitzung wandert (HUM-366):
/// Schlüssel und erlaubte Werte. Ohne das Format läse Git ein sha256- oder
/// reftable-Repository falsch und beschädigte dessen Index; mehr braucht es
/// nicht, und Zugangsdaten oder `core.sshCommand` kommen so nie durch.
fn allowed_git_value(section: &str, key: &str, value: &str) -> bool {
    let boolean = matches!(value, "true" | "false");
    match (section, key) {
        ("core", "repositoryformatversion") => matches!(value, "0" | "1"),
        ("core", "ignorecase" | "precomposeunicode") => boolean,
        ("extensions", "objectformat") => matches!(value, "sha1" | "sha256"),
        ("extensions", "refstorage") => matches!(value, "files" | "reftable"),
        _ => false,
    }
}

/// Die `config` der Sitzung aus der echten: nur, was
/// [`allowed_git_value`] durchlässt.
fn git_format_config(real: &str) -> String {
    let mut sections: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    let mut section = String::new();
    for line in real.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            name.trim().to_ascii_lowercase().clone_into(&mut section);
        } else if let Some((key, value)) = line.split_once('=') {
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
            if allowed_git_value(&section, &key, value) {
                sections
                    .entry(section.clone())
                    .or_default()
                    .push(format!("\t{key} = {value}\n"));
            }
        }
    }
    let mut out = String::new();
    for (name, lines) in sections {
        let _ = writeln!(out, "[{name}]");
        out.extend(lines);
    }
    out
}

/// Das `git`, das der Agent zuerst auf dem Suchpfad findet. Es setzt die
/// Variablen nur, wenn das Repository an diesem Ort das Projekt ist; in jedem
/// anderen Repository, bei `clone` und `init` ist es das echte Git.
fn git_wrapper(real: &Path, work: &Path, shadow: &Path) -> String {
    let real = shell_path(real);
    let git_dir = shell_path(&work.join(".git"));
    let tree = shell_path(work);
    let common = shell_path(shadow);
    format!(
        r#"#!/bin/sh
dir=$(pwd -P)
skip=
for arg in "$@"; do
  if [ -n "$skip" ]; then
    [ "$skip" = C ] && dir=$(cd "$dir" 2>/dev/null && cd "$arg" 2>/dev/null && pwd -P)
    skip=
    continue
  fi
  case "$arg" in
    -C) skip=C ;;
    -c) skip=c ;;
    clone|init) exec {real} "$@" ;;
    -*) ;;
    *) break ;;
  esac
done
while [ -n "$dir" ]; do
  if [ -e "$dir/.git" ]; then
    if [ "$dir" = {tree} ]; then
      GIT_DIR={git_dir} GIT_COMMON_DIR={common} GIT_WORK_TREE={tree}
      export GIT_DIR GIT_COMMON_DIR GIT_WORK_TREE
    fi
    break
  fi
  dir=${{dir%/*}}
done
exec {real} "$@"
"#
    )
}

/// Das echte Git auf dem Suchpfad.
fn git_program() -> Option<PathBuf> {
    SEARCH_PATH
        .split(':')
        .map(|dir| Path::new(dir).join("git"))
        .find(|path| path.is_file())
}

/// Ob die Sitzung ihr eigenes `git` bekommt ([`place_git`]).
fn git_applies(work: &Path, masked: &[PathBuf]) -> bool {
    let real = work.join(".git");
    real.is_dir() && masked.contains(&real.join("config")) && git_program().is_some()
}

/// Setzt `bin` vor den Suchpfad der Umgebung.
fn prepend_to_path(env: &mut [(String, String)], bin: &Path) {
    for (key, value) in env {
        if key == "PATH" {
            *value = format!("{}:{value}", bin.display());
        }
    }
}

/// Macht Git im Projekt benutzbar, obwohl `.git/config` maskiert ist (HUM-366).
///
/// Unter Linux liegt über der Datei eine leere; Seatbelt kann nur verbieten,
/// und Git bricht ab, wenn es sie nicht lesen kann. `GIT_COMMON_DIR` zeigt
/// deshalb auf ein Verzeichnis der Sitzung mit gefilterter `config` und leeren
/// Hooks, dessen Objekte und Refs die echten sind. `HEAD` und `index` bleiben
/// über `GIT_DIR` die des Projekts. Die Maske selbst ändert das nicht. Gesetzt
/// werden die Variablen von [`git_wrapper`], nicht in der Umgebung: Dort
/// kaperten sie jedes andere Repository. Gibt das Verzeichnis des Wrappers
/// zurück; ohne `.git`-Verzeichnis, ohne Maske oder ohne Git gibt es nichts zu tun.
fn place_git(
    layout: &SessionLayout,
    work: &Path,
    project: &Path,
    masked: &[PathBuf],
) -> Result<Option<PathBuf>, Diagnostic> {
    let real = work.join(".git");
    if !git_applies(work, masked) {
        return Ok(None);
    }
    let Some(program) = git_program() else {
        return Ok(None);
    };
    let shadow = layout.git();
    std::fs::create_dir_all(shadow.join("hooks")).map_err(|err| layout_failed(&shadow, &err))?;
    // Aus dem Projekt: In einem Klon ist die Maske schon entfernt (HUM-374).
    let config = std::fs::read_to_string(project.join(".git/config")).unwrap_or_default();
    write_file(
        &shadow.join("config"),
        git_format_config(&config).as_bytes(),
        0o600,
    )?;
    for entry in [
        "objects",
        "refs",
        "packed-refs",
        "logs",
        "info",
        "shallow",
        "reftable",
        "worktrees",
        "modules",
    ] {
        std::os::unix::fs::symlink(real.join(entry), shadow.join(entry))
            .map_err(|err| layout_failed(&shadow, &err))?;
    }
    let bin = layout.git_bin();
    write_file(
        &bin.join("git"),
        git_wrapper(&program, work, &shadow).as_bytes(),
        0o555,
    )?;
    Ok(Some(bin))
}

/// Das Agent-Programm: ein Verweis im Sitzungsverzeichnis auf die Datei, die
/// die Suche geprüft hat; lesbar wird nur sie. Gibt die einzeln lesbaren
/// Dateien zurück.
fn place_agent(
    session: &SessionContext,
    map: &PathMap,
    shim: &Path,
) -> Result<Vec<PathBuf>, Diagnostic> {
    let mut files = vec![shim.to_path_buf()];
    if let Some(agent) = &session.agent_program {
        if let Some(link) = map.map_path(&agent.dst) {
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(&agent.host, &link)
                .map_err(|err| layout_failed(&link, &err))?;
        }
        files.push(canonical(&agent.host)?);
    }
    Ok(files)
}

/// Die Masken des Profils als echte Pfade im Projekt: nur was es dort gibt,
/// wie im Plan. Die Sicht der Vorprüfung nimmt dieselbe Auswahl (HUM-377).
pub(crate) fn masks_in_project(profile: &SandboxProfile, work: &Path) -> Vec<PathBuf> {
    BwrapBackend::present_under_work(profile, work)
        .iter()
        .filter_map(|path| under_work(path))
        .filter(|rest| !rest.as_os_str().is_empty())
        .map(|rest| work.join(rest))
        .collect()
}

/// Die vorhandenen Masken, relativ zum Projekt.
fn present_masks(profile: &SandboxProfile, project: &Path) -> Vec<PathBuf> {
    BwrapBackend::present_under_work(profile, project)
        .iter()
        .filter_map(|path| under_work(path))
        .filter(|rest| !rest.as_os_str().is_empty())
        .collect()
}

/// Wohin vorhandene Masken wirklich führen, wo das nicht ihr eigener Pfad ist:
/// ein Symlink auf dem Weg oder am Ende (HUM-374).
fn resolved_masks(project: &Path, present: &[PathBuf]) -> Vec<PathBuf> {
    present
        .iter()
        .filter_map(|rest| {
            let path = project.join(rest);
            path.canonicalize().ok().filter(|real| *real != path)
        })
        .collect()
}

/// Die vorhandenen Ordner über den Masken, die sich ändern ließen: unter
/// `work` ohne `work` selbst, unter `mutable` samt dessen Wurzel, denn die
/// lässt sich dort ebenso umbenennen.
fn locked_above(work: &Path, mutable: &[PathBuf], masked: &[PathBuf]) -> Vec<PathBuf> {
    let mut locked: Vec<PathBuf> = masked
        .iter()
        .flat_map(|path| path.ancestors().skip(1))
        .filter(|dir| {
            (dir.starts_with(work) && *dir != work)
                || mutable.iter().any(|root| dir.starts_with(root))
        })
        .filter(|dir| dir.symlink_metadata().is_ok())
        .map(Path::to_path_buf)
        .collect();
    locked.sort();
    locked.dedup();
    locked
}

/// Ob ein Pfad unter dem Projekt liegt, als Pfad relativ zu ihm.
fn under_work(path: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(WORK_DST).ok()?;
    rest.components()
        .all(|component| matches!(component, Component::Normal(_)))
        .then(|| rest.to_path_buf())
}

impl SandboxBackend for SeatbeltBackend {
    fn name(&self) -> &'static str {
        "seatbelt"
    }

    fn isolation(&self) -> IsolationLevel {
        IsolationLevel::Policy
    }

    /// Was dieses Backend für eine Wegwerf-Sandbox braucht, soweit es sich
    /// ohne Klon sagen lässt: ein schreibbares Projekt. Ob der Klon gelingt,
    /// zeigt erst der Start (HUM-374).
    fn disposable_support(&self, request: &PlanRequest<'_>) -> Result<(), Diagnostic> {
        if request
            .profile
            .effective_work_mode(request.session.work_mode)
            == WorkMode::Rw
        {
            Ok(())
        } else {
            Err(crate::bwrap::read_only_work(
                request.profile,
                request.session,
            ))
        }
    }

    /// [`SeatbeltBackend::seatbelt_preview`] in der Form des Ports: das
    /// Profil als Regelwerk, die Tür ein Port auf `127.0.0.1`. Ein Terminal
    /// bekommt die Sitzung wie beim Start nur am eigenen Pseudoterminal.
    fn preview(&self, request: &PlanRequest<'_>) -> PlanPreview {
        let controlling_terminal = request.options.stdio.pty_size().is_some();
        self.seatbelt_preview(request, controlling_terminal)
            .into_plan_preview(&request.session.proxy_socket_src)
    }

    fn plan(&self, request: &PlanRequest<'_>) -> Result<LaunchPlan, Diagnostic> {
        let PlanRequest {
            profile,
            session,
            options,
        } = *request;
        // The one guard of the agent depot, before anything else (HUM-518).
        crate::agent::depot::guard::check(request)?;
        crate::launcher::refuse_stream("sandbox-exec", options)?;
        let project = self.check(request)?;
        let work = Self::work_of(options, &project)?;
        let layout = self.create_layout(session)?;
        // Kanonisch: Seatbelt vergleicht aufgelöste Pfade, und unter macOS
        // liegt das Laufzeitverzeichnis hinter dem Verweis `/var`.
        let door = canonical(&session.proxy_socket_src)?;
        let shim = canonical(&session.shim_src)?;
        let map = Self::session_map(request, &layout, &work, &door, &shim);
        let mut warnings = profile.unmask_diagnostics();
        place_files(session, &map, &mut warnings)?;
        let files = place_agent(session, &map, &shim)?;
        let port = session_port(None)?;
        let agent_port = session_port(Some(port))?;
        let unprotected = BwrapBackend::unprotected_under_work(
            profile,
            &BwrapBackend::present_under_work(profile, &project),
        );
        let mut policy = Self::policy(
            request,
            &project,
            &work,
            &layout,
            files,
            &door,
            (port, agent_port),
        );
        protect_files(&mut policy, session, &map, &layout.home())?;
        let git_bin = place_git(&layout, &work, &project, &policy.masked)?;
        let policy_text = policy.render();
        write_file(&layout.profile(), policy_text.as_bytes(), 0o444)?;

        let (report_reader, report_writer) = BwrapBackend::inherited_pipe("report")?;
        let (status_reader, status_writer) = BwrapBackend::inherited_pipe("status")?;
        let mut env = session_env(profile, session, &map, &layout, &door, port, &report_writer);
        env.push((
            crate::agent::ENV_AGENT_PORT.to_owned(),
            agent_port.to_string(),
        ));
        if let Some(bin) = git_bin {
            prepend_to_path(&mut env, &bin);
        }
        let shells = self.shell_seed(options.stdio, &layout, &shim, &work, &env);

        let mut argv: Vec<OsString> = vec![
            self.program.clone().into_os_string(),
            "-f".into(),
            layout.profile().into_os_string(),
            shim.into_os_string(),
            "--proxy-port".into(),
            port.to_string().into(),
            "--status-fd".into(),
            status_writer.as_raw_fd().to_string().into(),
            "--chdir".into(),
            work.as_os_str().to_owned(),
        ];
        if options.stdio.pty_size().is_some() {
            argv.push("--controlling-terminal".into());
        }
        argv.push("--".into());
        argv.extend(
            session
                .command
                .iter()
                .map(|arg| OsString::from(map.map_text(&arg.to_string_lossy()))),
        );

        let inherit: Vec<OwnedFd> = vec![report_writer, status_writer];
        let fds = inherit
            .iter()
            .map(|fd| (fd.as_raw_fd(), fd.as_raw_fd()))
            .collect();
        Ok(LaunchPlan {
            session_dir: Some(layout.root.clone()),
            argv,
            // Die Umgebung ist die des Programms, nicht Teil der Zeile.
            argv_env: Vec::new(),
            env,
            fds,
            files: session.files.clone(),
            session: session.session,
            profile: profile.name.clone(),
            warnings,
            unprotected,
            env_delivery: EnvDelivery::Program,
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
                shells,
                detached: None,
            })),
        })
    }

    fn launch(&self, plan: &LaunchPlan) -> Result<SandboxHandle, Diagnostic> {
        let handle = crate::bwrap::launch_plan(plan)?;
        if let Some(dir) = &plan.session_dir {
            handle.remove_at_exit(dir.clone());
        }
        // Für `sweep_stale`. Scheitert das Schreiben, läuft die Sitzung
        // trotzdem; sie verliert nur den Schutz vor dem Wegräumen nach sieben
        // Tagen.
        let dir = self.sessions_dir().join(plan.session.to_string());
        let _ = write_file(
            &dir.join(SESSION_PID_FILE),
            handle.pid.to_string().as_bytes(),
            0o444,
        );
        Ok(handle)
    }

    fn isolation_check(&self, handle: &SandboxHandle) -> Vec<CheckResult> {
        crate::bwrap::isolation_from_report(handle, handle.report_timeout())
    }
}

/// Die Umgebung des Agenten unter macOS: die des Profils, abgebildet, mit
/// eigenem Port, dem Suchpfad aus [`session_search_path`] und der Tür als
/// echtem Pfad.
fn session_env(
    profile: &SandboxProfile,
    session: &SessionContext,
    map: &PathMap,
    layout: &SessionLayout,
    door: &Path,
    port: u16,
    report: &impl AsRawFd,
) -> Vec<(String, String)> {
    let linux_door = format!("127.0.0.1:{}", profile.network.proxy_port);
    let own_door = format!("127.0.0.1:{port}");
    let mut env: std::collections::BTreeMap<String, String> = profile
        .effective_env(session, Some(report.as_raw_fd()))
        .into_iter()
        .map(|(key, value)| {
            let value = map.map_text(&value).replace(&linux_door, &own_door);
            (key, value)
        })
        .collect();
    let agent_dir = map
        .map_path(Path::new(crate::agent::AGENT_PROGRAM_DIR))
        .unwrap_or_else(|| layout.run().join("agent"));
    // Das Verzeichnis des Agenten steht in `effective_env` schon vorn; es
    // zählt nicht zum eingestellten Pfad und bleibt das erste.
    let agent_dir = agent_dir.display().to_string();
    let configured = env.get("PATH").map(|path| {
        path.split(':')
            .filter(|dir| *dir != agent_dir)
            .collect::<Vec<_>>()
            .join(":")
    });
    let path = session_search_path(configured.as_deref());
    let path = if session.agent_program.is_some() || session.agent_depot.mount.is_some() {
        format!("{agent_dir}:{path}")
    } else {
        path
    };
    env.insert("PATH".to_owned(), path);
    env.insert("TMPDIR".to_owned(), format!("{}/", layout.tmp().display()));
    env.insert(
        crate::bridge_env::ENV_BRIDGES.to_owned(),
        bridges_json(&[Bridge {
            name: crate::profile::PROXY_BRIDGE.to_owned(),
            dir: BridgeDirection::In,
            listen: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            socket: door.to_path_buf(),
        }]),
    );
    env.into_iter().collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn layout() -> SessionLayout {
        SessionLayout {
            root: PathBuf::from("/private/var/folders/x/T/humanitl-501/sessions/s1"),
        }
    }

    fn map() -> PathMap {
        layout().path_map(
            Path::new("/Users/me/project"),
            Path::new("/private/var/folders/x/T/humanitl-501/proxy/proxy.sock"),
            Path::new("/Applications/Humanitl.app/Contents/MacOS/bin/humanitl-shim"),
        )
    }

    #[test]
    fn sandbox_paths_land_in_the_session_or_the_project() {
        let map = map();
        assert_eq!(
            map.map_path(Path::new("/work/src/main.rs")).unwrap(),
            Path::new("/Users/me/project/src/main.rs")
        );
        assert_eq!(
            map.map_path(Path::new("/run/humanitl/proxy.sock")).unwrap(),
            Path::new("/private/var/folders/x/T/humanitl-501/proxy/proxy.sock"),
            "the door is the real socket, not a file in the session"
        );
        assert_eq!(
            map.map_path(Path::new("/etc/humanitl/pi/llm-api-key"))
                .unwrap(),
            layout().root.join("etc/humanitl/pi/llm-api-key")
        );
        assert_eq!(
            map.map_path(Path::new("/etc/opencode/opencode.json"))
                .unwrap(),
            layout().root.join("etc/opencode/opencode.json")
        );
        assert_eq!(map.map_path(Path::new("/etc/passwd")), None);
        assert_eq!(map.map_path(Path::new("/workspace")), None);
        assert_eq!(map.map_path(Path::new("/tmp//etc")), None);
        assert_eq!(map.map_path(Path::new("/tmp/../etc")), None);
    }

    #[test]
    fn a_key_path_with_a_space_and_an_apostrophe_is_mapped_whole() {
        let root = "/Users/o'brien/Library/Application Support/Humanitl/s1/etc/humanitl";
        let map = PathMap::new([("/etc/humanitl".to_owned(), PathBuf::from(root))]);
        assert_eq!(
            map.map_text(crate::agent::pi::API_KEY_DST),
            format!("{root}/pi/llm-api-key")
        );
    }

    #[test]
    fn text_is_mapped_only_at_path_boundaries() {
        let map = map();
        assert_eq!(
            map.map_text("!cat /etc/humanitl/pi/llm-api-key"),
            format!(
                "!cat {}/etc/humanitl/pi/llm-api-key",
                layout().root.display()
            )
        );
        assert_eq!(
            map.map_text("cd /work && ls /workspace a/work"),
            "cd /Users/me/project && ls /workspace a/work"
        );
        assert_eq!(
            map.map_text("HOME=/home/agent:/tmp"),
            format!(
                "HOME={}:{}",
                layout().home().display(),
                layout().tmp().display()
            )
        );
        assert_eq!(
            map.map_text("ünïcode /work/ä"),
            "ünïcode /Users/me/project/ä"
        );
    }

    fn policy() -> SeatbeltPolicy {
        SeatbeltPolicy {
            work: PathBuf::from("/Users/me/project"),
            work_writable: true,
            session: layout().root,
            session_writable: vec![layout().home(), layout().tmp()],
            read_only: vec![],
            writable: vec![],
            files: vec![PathBuf::from("/Users/me/.opencode/bin/opencode")],
            masked: vec![PathBuf::from("/Users/me/project/.git/hooks")],
            locked: vec![PathBuf::from("/Users/me/project/.git")],
            sealed: vec![],
            door: PathBuf::from("/private/var/folders/x/T/humanitl-501/proxy/proxy.sock"),
            port: 41_234,
            agent_port: 41_235,
            agent_masks: vec![],
        }
    }

    #[test]
    fn adapter_files_and_their_folders_stay_put() {
        let mut policy = policy();
        let home = layout().home();
        let file = home.join(".pi/agent/models.json");
        policy.protect(std::slice::from_ref(&file), &home);
        let text = policy.render();
        for path in [file, home.join(".pi/agent"), home.join(".pi"), home.clone()] {
            let rule = format!("(literal {})", quote_path(&path));
            assert!(text.contains(&rule), "{rule}\n{text}");
        }
    }

    /// GitHub #303: a managed file inside the copy of an isolated agent can
    /// neither be changed nor replaced by the agent; the sign-in beside it
    /// stays writable. Mutation proof: `protect_files` with `home` alone
    /// turns this red.
    #[test]
    fn a_managed_file_in_the_copy_is_protected_and_the_sign_in_is_not() {
        use crate::agent::SandboxFile;
        use crate::agent::depot::{DEPOT_CONFIG_DST, DepotMount, DepotSession};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let copy = root.join("copy");
        std::fs::create_dir(&copy).unwrap();
        std::fs::write(copy.join("auth.json"), b"{}").unwrap();
        let ca = root.join("ca.crt");
        std::fs::write(&ca, b"ca").unwrap();
        let session = SessionContext {
            session: humanitl_core::ids::SessionId::nil(),
            work_src: root.join("work"),
            work_mode: WorkMode::Rw,
            proxy_socket_src: root.join("proxy.sock"),
            ca_cert_src: ca.clone(),
            ca_bundle_src: ca,
            shim_src: root.join("shim"),
            session_env: Vec::new(),
            command: Vec::new(),
            files: vec![
                SandboxFile::read_only(format!("{DEPOT_CONFIG_DST}/config.toml"), b"x".to_vec()),
                SandboxFile::read_only("/home/agent/.other/skill.md", b"y".to_vec()),
            ],
            agent_program: None,
            agent_depot: DepotSession {
                mount: Some(DepotMount {
                    agent: "agent".to_owned(),
                    version: "1.0.0".to_owned(),
                    program_dir: root.join("program"),
                    program: "agent".to_owned(),
                    scratch: Some(copy.clone()),
                    env: Vec::new(),
                }),
                ..DepotSession::default()
            },
        };
        let layout = SessionLayout {
            root: root.join("session"),
        };
        let map = layout
            .path_map(
                &session.work_src,
                &session.proxy_socket_src,
                &session.shim_src,
            )
            .with_entries(SeatbeltBackend::depot_entries(&session));
        place_files(&session, &map, &mut Vec::new()).unwrap();
        let config = copy.join("config.toml");
        assert_eq!(std::fs::read(&config).unwrap(), b"x");
        assert!(layout.home().join(".other/skill.md").exists());

        let mut policy = policy();
        policy.locked.clear();
        protect_files(&mut policy, &session, &map, &layout.home()).unwrap();
        assert!(policy.locked.contains(&config), "{:?}", policy.locked);
        assert!(policy.locked.contains(&copy), "{:?}", policy.locked);
        assert!(
            policy.locked.contains(&layout.home()),
            "{:?}",
            policy.locked
        );
        assert!(!policy.locked.contains(&copy.join("auth.json")));
        assert!(!policy.locked.contains(&root), "{:?}", policy.locked);

        // The rule names the place the file really has: a stand-in for a
        // directory in another spelling on a file system that ignores case.
        let skill = format!("{DEPOT_CONFIG_DST}/skills/SKILL.md");
        let mut session = session;
        session.files = vec![SandboxFile::read_only(skill, b"z".to_vec())];
        std::fs::create_dir(copy.join("Skills")).unwrap();
        std::fs::write(copy.join("Skills/SKILL.md"), b"z").unwrap();
        // Where the file system ignores case, the directory is there already.
        let _ = std::os::unix::fs::symlink("Skills", copy.join("skills"));
        policy.locked.clear();
        protect_files(&mut policy, &session, &map, &layout.home()).unwrap();
        let real = copy.join("Skills/SKILL.md");
        assert!(policy.locked.contains(&real), "{:?}", policy.locked);

        // A link that leads out never gets a rule for a file elsewhere.
        std::fs::remove_dir_all(copy.join("Skills")).unwrap();
        let _ = std::fs::remove_file(copy.join("skills"));
        std::fs::create_dir(root.join("elsewhere")).unwrap();
        std::fs::write(root.join("elsewhere/SKILL.md"), b"z").unwrap();
        std::os::unix::fs::symlink("../elsewhere", copy.join("skills")).unwrap();
        assert!(protect_files(&mut policy, &session, &map, &layout.home()).is_err());
        assert!(place_files(&session, &map, &mut Vec::new()).is_err());
        assert_eq!(
            std::fs::read(root.join("elsewhere/SKILL.md")).unwrap(),
            b"z"
        );
    }

    #[test]
    fn the_session_config_keeps_the_format_and_nothing_else() {
        let real = "[core]\n\trepositoryformatversion = 1\n\tsshCommand = x\n\
                    \tfsmonitor = y\n\tignorecase = true\n\
                    [extensions]\n\tobjectformat = sha256\n\tpartialclone = origin\n\
                    [remote \"origin\"]\n\turl = https://token@example.com/x\n";
        let config = git_format_config(real);
        assert_eq!(
            config,
            "[core]\n\trepositoryformatversion = 1\n\tignorecase = true\n\
             [extensions]\n\tobjectformat = sha256\n"
        );
        assert_eq!(git_format_config("[core]\n\tignorecase = $(x)\n"), "");
    }

    #[test]
    fn git_gets_the_filtered_config_beside_the_real_objects() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let work = root.join("project");
        std::fs::create_dir_all(work.join(".git")).unwrap();
        std::fs::write(work.join(".git/config"), "[core]\n\tsshCommand = x\n").unwrap();
        let session = SessionLayout {
            root: root.join("session"),
        };
        let config = work.join(".git/config");

        assert!(place_git(&session, &work, &work, &[]).unwrap().is_none());
        assert_eq!(
            place_git(&session, &work, &work, &[config]).unwrap(),
            Some(session.git_bin())
        );
        assert_eq!(std::fs::read(session.git().join("config")).unwrap(), b"");
        assert_eq!(
            std::fs::read_link(session.git().join("objects")).unwrap(),
            work.join(".git/objects")
        );
    }

    #[test]
    fn the_wrapper_quotes_its_paths_and_leaves_clone_alone() {
        let script = git_wrapper(
            Path::new("/usr/bin/git"),
            Path::new("/Users/me/my project"),
            Path::new("/s/git"),
        );
        assert!(script.contains("'/Users/me/my project'"), "{script}");
        assert!(script.contains("clone|init) exec /usr/bin/git"), "{script}");
    }

    #[test]
    fn a_session_port_avoids_the_taken_and_a_v6_listener() {
        let first = session_port(None).unwrap();
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        let busy = v6.local_addr().unwrap().port();
        let second = session_port(Some(first)).unwrap();
        assert_ne!(first, second);
        assert_ne!(second, busy);
        assert!(!AGENT_SERVICE_PORTS.contains(&second));
    }

    #[test]
    fn the_profile_denies_by_default_and_names_one_door() {
        let text = policy().render();
        assert!(text.contains("(deny default)"));
        // Der Zugangsschlüssel liegt unter macOS im Keychain (HUM-349); nur
        // diese Lücke in der Mach-Liste hält `security` von ihm fern.
        for service in MACH_SERVICES {
            let lower = service.to_lowercase();
            assert!(
                !lower.contains("secur") && !lower.contains("secd") && !lower.contains("keychain"),
                "{service} opens the Keychain to the agent"
            );
        }
        assert!(text.contains(
            "(allow network-outbound (remote unix-socket (path-literal \"/private/var/folders/x/T/humanitl-501/proxy/proxy.sock\")))"
        ));
        assert!(text.contains("(allow network-outbound (remote ip \"localhost:41234\"))"));
        assert!(text.contains("(allow network-bind (local ip \"localhost:41235\"))"));
        assert_eq!(text.matches("network-outbound").count(), 3, "{text}");
        assert_eq!(text.matches("network-bind").count(), 2, "{text}");
        assert!(!text.contains("(allow network*)"));
        assert!(text.contains("(literal \"/dev/stdout\")"));
        assert!(text.contains("(deny file-write* (literal \"/Users/me/project/.git\"))"));
        assert!(text.contains("(deny file-read-data file-write* (regex #\"^/dev/ttys[0-9]+$\"))"));
        // Die Masken stehen nach allen Erlaubnissen, denn die letzte passende
        // Regel gewinnt.
        let mask =
            text.find("(deny file-read* file-write* (subpath \"/Users/me/project/.git/hooks\"))");
        let last_allow = text.rfind("(allow file-write*");
        assert!(mask.unwrap() > last_allow.unwrap());
    }

    #[test]
    fn the_profile_and_the_adapter_files_are_not_writable() {
        let text = policy().render();
        let writes = text
            .lines()
            .find(|line| line.starts_with("(allow file-write*"))
            .unwrap();
        let root = layout().root.display().to_string();
        assert!(
            !writes.contains(&format!("(subpath \"{root}\")")),
            "{writes}"
        );
        assert!(
            writes.contains(&format!("(subpath \"{root}/home\")")),
            "{writes}"
        );
        assert!(
            writes.contains(&format!("(subpath \"{root}/tmp\")")),
            "{writes}"
        );
    }

    #[test]
    fn a_read_only_project_is_not_writable() {
        let mut policy = policy();
        policy.work_writable = false;
        let text = policy.render();
        let writes = text
            .lines()
            .find(|line| line.starts_with("(allow file-write*"))
            .unwrap();
        assert!(!writes.contains("/Users/me/project\""), "{writes}");
    }

    /// Mutationsbeweis: `sealed` weggelassen oder vor den Erlaubnissen, rot.
    /// Ein Projekt unter `/opt` läge außerhalb von [`PRIVATE_TREES`], und die
    /// Masken gelten nur im Klon (HUM-374).
    #[test]
    fn a_disposable_profile_ends_with_the_real_project_sealed() {
        let clone = PathBuf::from("/private/var/folders/x/T/humanitl-501/disposable/1/upper");
        let mut policy = policy();
        policy.work.clone_from(&clone);
        policy.masked = vec![clone.join(".git/hooks")];
        policy.locked = vec![clone.join(".git")];
        policy.sealed = vec![PathBuf::from("/opt/project")];
        let text = policy.render();
        let sealed = text
            .find("(deny file-read* file-write* (subpath \"/opt/project\"))")
            .expect(&text);
        assert!(sealed > text.rfind("(allow file-write*").unwrap());
        assert!(sealed > text.rfind("(allow file-read*").unwrap());
        assert!(text.contains(&format!(
            "(deny file-read* file-write* (subpath \"{}/.git/hooks\"))",
            clone.display()
        )));
        assert!(!text.contains("/Users/me/project"), "{text}");
    }

    /// Mutationsbeweis: ohne `resolved_masks` bliebe `metadata/config` lesbar,
    /// ohne die Sperre ließe sich `metadata` wegbenennen.
    #[test]
    fn a_mask_behind_a_symlink_covers_its_target_and_locks_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().canonicalize().unwrap();
        std::fs::create_dir(project.join("metadata")).unwrap();
        std::fs::write(project.join("metadata/config"), "x").unwrap();
        std::fs::write(project.join("secret"), "x").unwrap();
        std::os::unix::fs::symlink("metadata", project.join(".git")).unwrap();
        std::os::unix::fs::symlink("secret", project.join(".env")).unwrap();
        let present = [PathBuf::from(".git/config"), PathBuf::from(".env")];

        let resolved = resolved_masks(&project, &present);
        assert_eq!(
            resolved,
            vec![project.join("metadata/config"), project.join("secret")]
        );
        let locked = locked_above(&project, &[], &resolved);
        assert_eq!(locked, vec![project.join("metadata")]);
    }

    /// `.git` führt nach `/opt/data/metadata`, und `/opt/data` steht in
    /// `mounts.extra_rw`. Mutationsbeweis: nur unter `work` gesperrt, und `mv`
    /// zöge die Maske ab.
    #[test]
    fn an_external_target_locks_its_folders_where_they_can_change() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (project, data) = (root.join("project"), root.join("data"));
        std::fs::create_dir_all(data.join("metadata")).unwrap();
        std::fs::create_dir(&project).unwrap();
        std::fs::write(data.join("metadata/config"), "x").unwrap();
        std::os::unix::fs::symlink(data.join("metadata"), project.join(".git")).unwrap();

        let resolved = resolved_masks(&project, &[PathBuf::from(".git/config")]);
        assert_eq!(resolved, vec![data.join("metadata/config")]);
        let locked = locked_above(&project, std::slice::from_ref(&data), &resolved);
        assert_eq!(locked, vec![data.clone(), data.join("metadata")]);
        assert!(
            locked_above(&project, &[], &resolved).is_empty(),
            "not writable, nothing to lock"
        );
        let policy = SeatbeltPolicy { locked, ..policy() };
        assert!(
            policy
                .render()
                .contains(&format!("(literal {})", quote_path(&data.join("metadata"))))
        );
    }

    #[test]
    fn locks_stop_at_what_exists() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().canonicalize().unwrap();
        assert!(locked_above(&work, &[], &[work.join(".git/hooks")]).is_empty());
    }

    #[test]
    fn the_configured_path_comes_first_and_the_system_search_path_follows() {
        assert_eq!(session_search_path(None), SEARCH_PATH);
        assert_eq!(session_search_path(Some("")), SEARCH_PATH);
        assert_eq!(
            session_search_path(Some("/nix/bin:/usr/bin")),
            "/nix/bin:/usr/bin:/opt/homebrew/bin:/usr/local/bin:/bin:/usr/sbin:/sbin"
        );
    }

    #[test]
    fn the_path_of_the_shipped_profile_does_not_put_usr_bin_before_homebrew() {
        let shipped = include_str!("../../../../profiles/sandbox/default.toml");
        assert!(shipped.contains(&format!("PATH = \"{SHIPPED_PROFILE_PATH}\"")));
        assert_eq!(session_search_path(Some(SHIPPED_PROFILE_PATH)), SEARCH_PATH);
    }

    /// Die Sitzung und nicht nur die Rechnung: `session_env` überschrieb
    /// `sandbox.env.PATH`, obwohl `AGENT_006` genau diese Einstellung vorschlägt.
    fn env_path(session_env: Vec<(String, String)>, agent: bool) -> String {
        let profile =
            SandboxProfile::parse("version = 1\nname = \"x\"\n", Path::new("<t>")).unwrap();
        let session = SessionContext {
            session: humanitl_core::SessionId::nil(),
            work_src: PathBuf::from("/Users/me/project"),
            work_mode: WorkMode::Rw,
            proxy_socket_src: PathBuf::from("/d/proxy.sock"),
            ca_cert_src: PathBuf::from("/d/ca.crt"),
            ca_bundle_src: PathBuf::from("/d/ca-bundle.crt"),
            shim_src: PathBuf::from("/d/humanitl-shim"),
            session_env,
            command: vec!["true".into()],
            files: Vec::new(),
            agent_depot: crate::agent::depot::DepotSession::default(),
            agent_program: agent.then(|| {
                crate::agent::AgentProgram::new(
                    PathBuf::from("/Users/me/.opencode/bin/opencode"),
                    std::ffi::OsStr::new("opencode"),
                )
            }),
        };
        let report: OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
        session_env_of(&profile, &session, &report)
            .into_iter()
            .find(|(key, _)| key == "PATH")
            .unwrap()
            .1
    }

    fn session_env_of(
        profile: &SandboxProfile,
        session: &SessionContext,
        report: &OwnedFd,
    ) -> Vec<(String, String)> {
        let door = Path::new("/d/proxy.sock");
        session_env(profile, session, &map(), &layout(), door, 41_234, report)
    }

    #[test]
    fn sandbox_env_path_reaches_the_agent() {
        let configured = vec![("PATH".to_owned(), "/work/tools:/nix/bin".to_owned())];
        assert_eq!(
            env_path(configured.clone(), false),
            format!("/Users/me/project/tools:/nix/bin:{SEARCH_PATH}")
        );
        let run = layout().run();
        assert_eq!(
            env_path(configured, true),
            format!(
                "{}/agent:/Users/me/project/tools:/nix/bin:{SEARCH_PATH}",
                run.display()
            ),
            "the bound agent stays first"
        );
    }

    #[test]
    fn without_a_configured_path_the_system_search_path_stands_alone() {
        assert_eq!(env_path(Vec::new(), false), SEARCH_PATH);
    }

    #[test]
    fn the_system_temp_dirs_are_private_and_the_profile_says_so() {
        let text = policy().render();
        assert!(text.contains("(subpath \"/private/var/tmp\")"), "{text}");
        assert!(text.contains("(subpath \"/private/tmp\")"), "{text}");
        assert!(
            !text.contains("(allow file-read* (subpath \"/private/tmp\")"),
            "the real temp dir stays closed"
        );
    }

    #[test]
    fn the_briefing_note_keeps_the_name_tmp_through_the_mapping() {
        for note in [
            crate::agent::briefing::SEATBELT_NOTE_EN,
            crate::agent::briefing::SEATBELT_NOTE_DE,
        ] {
            let mapped = map().map_text(note);
            assert!(mapped.contains("/tmp"), "{mapped}");
            assert!(!mapped.contains("sessions/s1"), "{mapped}");
        }
    }

    #[test]
    fn a_read_only_bind_is_mapped_for_the_command() {
        let tests = tempfile::tempdir().unwrap();
        let options = LaunchOptions {
            session_ro: vec![(tests.path().to_path_buf(), PathBuf::from("/tests/escape"))],
            ..LaunchOptions::default()
        };
        let map = map().with_entries(SeatbeltBackend::bind_entries(&options));
        let real = tests.path().canonicalize().unwrap();
        assert_eq!(
            map.map_text("/bin/sh /tests/escape/esc-1-sockets.sh"),
            format!("/bin/sh {}/esc-1-sockets.sh", real.display())
        );
    }

    /// Ein Sitzungsverzeichnis, älter als [`STALE_SESSION`].
    fn aged_session(parent: &Path, name: &str, pid: Option<u32>) -> PathBuf {
        let dir = parent.join(name);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        if let Some(pid) = pid {
            std::fs::write(dir.join(SESSION_PID_FILE), pid.to_string()).unwrap();
        }
        let aged = SystemTime::now() - STALE_SESSION - Duration::from_secs(60);
        std::fs::File::open(&dir)
            .unwrap()
            .set_modified(aged)
            .unwrap();
        dir
    }

    #[test]
    fn an_old_directory_of_a_running_session_survives_the_sweep() {
        let parent = tempfile::tempdir().unwrap();
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let gone_pid = gone.id();
        gone.wait().unwrap();

        let running = aged_session(parent.path(), "running", Some(std::process::id()));
        let ended = aged_session(parent.path(), "ended", Some(gone_pid));
        let unknown = aged_session(parent.path(), "unknown", None);
        let young = parent.path().join("young");
        std::fs::create_dir(&young).unwrap();

        sweep_stale(parent.path());

        assert!(running.exists(), "the session still runs");
        assert!(!ended.exists(), "its process is gone");
        assert!(!unknown.exists(), "a directory without a process is stale");
        assert!(young.exists());
    }

    #[test]
    fn quotes_and_backslashes_cannot_end_a_literal() {
        assert_eq!(quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    }
}
