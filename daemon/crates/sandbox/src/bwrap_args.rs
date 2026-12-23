//! Vom Profil zur Kommandozeile.
//!
//! [`SandboxProfile::to_bwrap_args`] erzeugt aus Profil, [`SessionContext`] und
//! [`LaunchInputs`] genau die Argumente, mit denen `bwrap` startet — nichts
//! wird beim Start noch dazugetan. Deshalb ist die Zeile, die die Oberfläche
//! unter „Sandbox" zeigt (`humanitl sandbox argv`), die Wahrheit und nicht eine
//! Beschreibung davon.
//!
//! Die Reihenfolge steht fest (HUM-010, erweitert in HUM-011) und wird von
//! `tests/snapshots/default.argv.txt` festgehalten:
//!
//! 1. `--unshare-*` in der festen Reihenfolge von [`Namespace::ALL`], nicht
//!    der des Profils, damit ein Profil die Flags weder umordnen noch doppeln
//!    kann, danach immer `--as-pid-1`: der Shim ist PID 1 der Sandbox
//!    (HUM-203),
//! 2. `--die-with-parent`, `--new-session`, `--cap-drop ALL`,
//!    `--disable-userns`, `--hostname`; die ersten vier stehen immer da, das
//!    Profil kann sie nicht abwählen,
//! 3. `--json-status-fd`, wenn der Launcher eine Status-Pipe mitgibt,
//! 4. `--ro-bind` je `mounts.ro`, dann die `--symlink`,
//! 5. `--proc`, `--dev`, dann die `--tmpfs` außerhalb von `/work`,
//! 6. `mounts.extra_ro` und `mounts.extra_rw`, die Erweiterungen des Nutzers,
//! 7. der Bind des Projektverzeichnisses, dann die `--tmpfs` darunter,
//! 8. Proxy-Socket, CA, das CA-Bundle über [`CA_BUNDLE_DST`], Shim, dann die
//!    drei Identitätsdateien
//!    ([`PASSWD_DST`], [`GROUP_DST`], [`HOSTS_DST`]) und die Maskierungen,
//!    beides als `--ro-bind-data` aus dem Speicher des Launchers
//!    ([`SandboxProfile::masks_to_render`]: die Pflichteinträge zuerst),
//! 9. `--clearenv`, die `--setenv` alphabetisch: das `[env]` des Profils und
//!    die Variablen für den Shim ([`crate::bridge_env`]) in einer Liste,
//! 10. `--chdir`, `--`, der Shim mit `--proxy-port`, `--`, der Befehl.
//!
//! Der Grund für die Reihenfolge: `bwrap` arbeitet die Argumente der Reihe nach
//! ab, ein späterer Mount verdeckt einen früheren. Ein `--tmpfs
//! /work/.git/hooks` vor dem Bind von `/work` wäre danach wieder verdeckt. Und
//! die Erweiterungen des Nutzers stehen vor allem, was die Sitzung einhängt:
//! eine Erweiterung darf weder das Projekt noch die CA verdecken, sonst zeigt
//! die Zeile eine Sandbox, die so nicht läuft. Der Shim und der Proxy-Socket
//! liegen unter `/run/humanitl`, dem einen Verzeichnis, das nie vom Host
//! kommt (`/run` steht auf der Denylist): `bwrap` legt den Mountpoint einer
//! Datei erst beim Einhängen an, und in einem nur lesbaren Bind ginge das
//! nicht (`/usr/local/bin/humanitl-shim` unter dem `--ro-bind /usr` scheitert
//! mit `EROFS`, gemessen mit bubblewrap 0.11).
//!
//! # Was unter `/work` liegt, entscheidet der Host
//!
//! `bwrap` legt den Mountpoint eines `--tmpfs` oder `--ro-bind-data` an, wenn
//! er fehlt: auf einem beschreibbaren `/work` entstünde dann ein leeres
//! `.idea/` im Projekt des Nutzers, auf einem nur lesbaren scheitert der Start
//! mit `EROFS`. Deshalb rendert der Launcher ein `--tmpfs` unter `/work` nur,
//! wenn das Verzeichnis auf dem Host existiert, und eine Maske nur über eine
//! Datei, die es gibt ([`LaunchInputs::present_under_work`]). Was fehlt, muss
//! nicht überdeckt werden.
//!
//! # Ein Deskriptor je Datei
//!
//! `--ro-bind-data FD DST` liest `FD` bis zum Ende und schließt ihn danach;
//! ein zweites `--ro-bind-data` mit derselben Nummer scheitert mit `EBADF`
//! (gemessen mit bubblewrap 0.11). Deshalb trägt [`LaunchInputs`] je Maske
//! und je Identitätsdatei einen eigenen Deskriptor, und der Launcher legt
//! genauso viele memfds an, wie [`SandboxProfile::masks_to_render`] Masken
//! nennt.
//!
//! # Verzeichnisse per Deskriptor (HUM-263)
//!
//! Beim Start bindet `bwrap` den Projektordner und die Einträge aus
//! `mounts.extra_ro` und `mounts.extra_rw` nicht über ihren Pfad, sondern über
//! einen Deskriptor, den der Launcher geöffnet und geprüft hat
//! ([`LaunchInputs::work_dir`], [`SourceFd`]). So hängt `bwrap` genau das ein,
//! was geprüft wurde, auch wenn der Pfad inzwischen woanders hinzeigt. Die
//! Vorschau hat keine Deskriptoren und zeigt die Pfade.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

use humanitl_config::WorkMode;

use humanitl_core::diagnostics::codes::SANDBOX_006;
use humanitl_core::{Diagnostic, FixAction, Severity};

use crate::bridge_env::shim_env;
use crate::launcher::{PolicyMode, PolicyOrigin, PolicyRow};
use crate::profile::{CA_BUNDLE_DST, Namespace, SandboxProfile, SessionContext};

/// Die Nutzerdatenbank der Sandbox: eine Zeile, der Nutzer der Sitzung.
///
/// Ohne sie kennt `getpwuid(3)` die eigene Kennung nicht, und `id -un`,
/// `git commit` ohne `user.email` oder `os.userInfo()` in Node scheitern.
pub const PASSWD_DST: &str = "/etc/passwd";

/// Die Gruppendatenbank der Sandbox: eine Zeile, die Gruppe des Nutzers.
pub const GROUP_DST: &str = "/etc/group";

/// Die Hosts-Datei der Sandbox: `127.0.0.1 localhost <hostname>`, sonst nichts.
///
/// Es gibt keine `/etc/resolv.conf`; `getaddrinfo(3)` scheitert für jeden
/// anderen Namen sofort, statt zu hängen.
pub const HOSTS_DST: &str = "/etc/hosts";

/// Der Nutzername in der Sandbox, wenn das `[env]` des Profils keinen
/// brauchbaren `USER` nennt.
pub const DEFAULT_USER: &str = "agent";

/// Das Heimatverzeichnis in der Sandbox, wenn das `[env]` des Profils keinen
/// absoluten `HOME` nennt.
pub const DEFAULT_HOME: &str = "/home/agent";

/// Die Login-Shell in `/etc/passwd`.
pub const SANDBOX_SHELL: &str = "/bin/sh";

/// Ab dieser Nummer zählt die Vorschau die Deskriptoren der Masken, eine je
/// Maske, aufsteigend. Die Vorschau belegt 10 bis 14 für Bericht, Status und
/// die drei Identitätsdateien.
pub const PREVIEW_MASK_FD_FIRST: RawFd = 15;

/// Ab dieser Nummer zählt die Vorschau die Deskriptoren der Adapter-Dateien.
///
/// Weit genug hinter den Masken, damit die Zahlen der Vorschau stabil bleiben,
/// wenn ein Profil eine Maske mehr oder weniger trägt. Beim Start vergibt der
/// Launcher die echten Nummern; die Vorschau ist Anzeige, nicht Ausführung.
pub const PREVIEW_AGENT_FD_FIRST: RawFd = 40;

/// Ab dieser Nummer zählt die Vorschau die Deskriptoren der Masken über
/// Host-Installationen eines Depot-Agenten (HUM-518).
pub const PREVIEW_HOST_MASK_FD_FIRST: RawFd = 70;

/// Was der Launcher zum Agent-Depot einer Sitzung beiträgt (HUM-518): die
/// geöffneten Quellen der Einhängung und die Masken über Host-Installationen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DepotInputs {
    /// Der geöffnete Versionsordner; `None` bindet per Pfad (die Vorschau).
    pub program: Option<SourceFd>,
    /// Der geöffnete Arbeitsordner; `None` bindet per Pfad (die Vorschau).
    pub scratch: Option<SourceFd>,
    /// Die Masken, wie der Plan sie einmal bestimmt hat; `None` bestimmt sie
    /// beim Übersetzen ([`crate::agent::depot::DepotSession::masks`]).
    pub masks: Option<Vec<crate::agent::depot::HostMask>>,
    /// Je Maske über eine Datei ein memfd, in der Reihenfolge der Masken;
    /// fehlt einer, zählt die Vorschau ab [`PREVIEW_HOST_MASK_FD_FIRST`].
    pub mask_fds: Vec<RawFd>,
}

/// Zeichen, die eine Shell unverändert liest und die deshalb ohne
/// Anführungszeichen auskommen.
fn is_safe(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '_' | '@' | '%' | '+' | '=' | ':' | ',' | '.' | '/' | '-')
}

/// Woher die Deskriptoren der Masken kommen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaskFds {
    /// Die Vorschau: fortlaufende Nummern ab [`PREVIEW_MASK_FD_FIRST`], eine
    /// je Maske. Für Anzeige, Schnappschuss und Tests; nicht startbar.
    Preview,
    /// Ein Start: genau ein Deskriptor je gerenderter Maske, in der
    /// Reihenfolge von [`SandboxProfile::masks_to_render`]. Fehlt einer,
    /// steht `-1` in der Zeile, und `bwrap` startet nicht: lieber kein Start
    /// als eine Maske, die einen fremden Deskriptor liest, oder eine, die
    /// fehlt.
    Each(Vec<RawFd>),
}

impl MaskFds {
    fn get(&self, index: usize) -> RawFd {
        match self {
            Self::Preview => RawFd::try_from(index)
                .ok()
                .and_then(|offset| PREVIEW_MASK_FD_FIRST.checked_add(offset))
                .unwrap_or(-1),
            Self::Each(fds) => fds.get(index).copied().unwrap_or(-1),
        }
    }
}

/// Wie `bwrap` eine Verzeichnisquelle bekommt, die der Launcher schon
/// geöffnet hat (HUM-263).
///
/// Der Deskriptor ist ein `O_PATH`-Deskriptor auf genau das Objekt, das die
/// [`crate::MountPolicy`] geprüft hat. Er darf den Agenten nie erreichen:
/// `openat(fd, "..")` liefe von dort im Dateibaum des Hosts nach oben.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFd {
    /// `--bind-fd FD DST` oder `--ro-bind-fd FD DST`, ab bubblewrap 0.10.
    /// `bwrap` schließt den Deskriptor nach dem Einhängen selbst.
    BindFd(RawFd),
    /// `--bind /proc/self/fd/FD DST` oder `--ro-bind …` für ältere
    /// Fassungen. `bwrap` löst den Pfad in seinem eigenen `/proc` auf, also
    /// über den geerbten Deskriptor, und lässt ihn offen; der Shim schließt
    /// ihn, bevor der Agent startet.
    ProcSelf(RawFd),
}

impl SourceFd {
    /// Die Nummer des Deskriptors.
    #[must_use]
    pub const fn raw(self) -> RawFd {
        match self {
            Self::BindFd(fd) | Self::ProcSelf(fd) => fd,
        }
    }
}

/// Die Deskriptoren der drei Identitätsdateien, jeder mit dem Inhalt aus
/// [`SandboxProfile::identity_files`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentityFds {
    /// Für [`PASSWD_DST`].
    pub passwd: RawFd,
    /// Für [`GROUP_DST`].
    pub group: RawFd,
    /// Für [`HOSTS_DST`].
    pub hosts: RawFd,
}

/// Der Inhalt der drei Identitätsdateien, siehe [`SandboxProfile::identity_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityFiles {
    /// `<user>:x:<uid>:<gid>:<user>:<home>:/bin/sh`.
    pub passwd: String,
    /// `<user>:x:<gid>:`.
    pub group: String,
    /// `127.0.0.1 localhost <hostname>`.
    pub hosts: String,
}

/// Was nur der Launcher weiß: seine Deskriptoren und der Blick auf den Host.
///
/// Das Profil sagt, was in der Sandbox liegt; der [`SessionContext`] sagt,
/// woher es kommt; hier steht, mit welchen Deskriptoren `bwrap` es bekommt.
/// Die Nummern sind die, unter denen `bwrap` die Deskriptoren erbt: der
/// Launcher schreibt ihre Nummer in die Zeile und nimmt `FD_CLOEXEC` erst im
/// Kind weg (`inherit.rs`); es gibt keine Umnummerierung im Kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchInputs {
    /// Die Deskriptoren der Masken (`--ro-bind-data`), einer je Maske.
    pub masks: MaskFds,
    /// Die Deskriptoren der Identitätsdateien; `None` rendert keine.
    pub identity: Option<IdentityFds>,
    /// Die Schreibseite der Berichts-Pipe des Shims, wenn es eine gibt;
    /// wird als [`crate::bridge_env::ENV_REPORT_FD`] gesetzt.
    pub report_fd: Option<RawFd>,
    /// Die Schreibseite der Status-Pipe von `bwrap` (`--json-status-fd`),
    /// wenn es eine gibt.
    pub status_fd: Option<RawFd>,
    /// Die Pfade unter `/work` (Sandbox-Sicht), die auf dem Host existieren.
    /// `None` rendert jeden Eintrag; das ist die Vorschau, nicht der Start.
    pub present_under_work: Option<BTreeSet<PathBuf>>,
    /// Die Dateien des Agent-Adapters, je Eintrag ein Deskriptor und sein Ziel
    /// in der Sandbox, in der Reihenfolge von
    /// [`crate::profile::SessionContext::files`].
    ///
    /// Gerendert wird `--ro-bind-data FD DST`, nach den Masken und vor
    /// `--clearenv`. Leer heißt: kein Argument, und die Zeile sieht aus wie
    /// vorher. `-1` steht für einen Deskriptor, der fehlt; `bwrap` startet dann
    /// nicht, und das ist die richtige Antwort — eine Konfiguration, die der
    /// Agent nicht vorfindet, wäre schlimmer als kein Start.
    pub agent_files: Vec<(RawFd, PathBuf)>,
    /// Der geöffnete Projektordner (HUM-263). `None` bindet
    /// [`SessionContext::work_src`] per Pfad; das ist die Vorschau, nicht der
    /// Start.
    pub work_dir: Option<SourceFd>,
    /// Die geöffneten Quellen aus `mounts.extra_ro`, eine je Eintrag in
    /// dessen Reihenfolge. Fehlt ein Eintrag, wird per Pfad gebunden; das ist
    /// die Vorschau, nicht der Start.
    pub extra_ro: Vec<SourceFd>,
    /// Dasselbe für `mounts.extra_rw`.
    pub extra_rw: Vec<SourceFd>,
    /// Nur lesbare Binds, die der Aufrufer zur Sitzung beiträgt
    /// (`crate::LaunchOptions::session_ro`), je Deskriptor und Ziel.
    /// Gerendert hinter den Erweiterungen des Profils und vor dem
    /// Projektordner; leer heißt: kein Argument.
    pub session_ro: Vec<(SourceFd, PathBuf)>,
    /// The opened agent program (HUM-278), bound by descriptor onto
    /// [`crate::agent::AgentProgram::dst`]. `None` binds by path; that is the
    /// preview, not the start.
    pub agent_program: Option<SourceFd>,
    /// Whether the shim gives the session's first process the sandbox's
    /// pseudo-terminal as its controlling terminal (HUM-280), rendered as
    /// [`crate::bridge_env::SHIM_CONTROLLING_TERMINAL`] after `--proxy-port`.
    ///
    /// Only for a start at the daemon's own pseudo-terminal
    /// ([`crate::StdioMode::Pty`]); never when the sandbox inherits the
    /// caller's descriptors, because those may be the user's terminal
    /// (`docs/SECURITY.md`, section on `TIOCSTI`). The preview leaves it off.
    pub controlling_terminal: bool,
    /// The shim's end of the daemon's door for further shells (HUM-299),
    /// rendered as [`crate::bridge_env::SHIM_CONTROL_FD`] with its number
    /// after `--proxy-port`.
    ///
    /// Only for a start at the daemon's own pseudo-terminal, like
    /// [`LaunchInputs::controlling_terminal`]. `None` renders nothing; that
    /// is the preview and every start without the daemon.
    pub control_fd: Option<RawFd>,
    /// The shim's end of the daemon's control stream (HUM-443), rendered as
    /// [`crate::bridge_env::SHIM_CONTROL_STREAM_FD`] with its number after
    /// `--proxy-port`. Only for a start in the stream mode; then
    /// [`LaunchInputs::control_fd`] and
    /// [`LaunchInputs::controlling_terminal`] stay off. `None` renders
    /// nothing.
    pub control_stream_fd: Option<RawFd>,
    /// The upper layer and the overlay's work directory of a disposable
    /// sandbox (HUM-350). With them the project folder is the read-only lower
    /// layer of an overlay at `/work` (`--overlay-src LOWER --overlay UPPER
    /// WORK /work`), and every entry of `mounts.extra_rw` is mounted
    /// read-only, so nothing writable from the host reaches the sandbox.
    /// `None` mounts the project as before.
    pub overlay: Option<crate::disposable::OverlayDirs>,
    /// The sealed memfd with the expected mount table and the checked
    /// folders (HUM-437), rendered as [`crate::bridge_env::SHIM_PINS_FD`]
    /// with its number after `--proxy-port`. `None` renders nothing; that is
    /// the preview, whose table the start computes from this very line.
    pub pins_fd: Option<RawFd>,
    /// Das Agent-Depot der Sitzung (HUM-518); leer ohne Depot.
    pub depot: DepotInputs,
    /// Wohin das Bundle der Sitzung kommt (GitHub #346): die Ziele, die
    /// [`crate::trust_store::trust_targets`] vor dem Start auf dem Host
    /// auflöst. `None` hängt es auf [`CA_BUNDLE_DST`]; das ist die Vorschau,
    /// nicht der Start.
    pub trust_targets: Option<Vec<PathBuf>>,
    /// Ziele, die in der Sandbox durch einen Verweis vom Host führen, und
    /// wohin ihre Einhängung stattdessen geht; `None` lässt sie aus
    /// ([`crate::trust_store::retargets`], GitHub #346). Leer in der
    /// Vorschau.
    pub retargets: BTreeMap<PathBuf, Option<PathBuf>>,
}

/// The shim's flags between `--proxy-port` and the command, in their fixed
/// order.
fn shim_flags(args: &mut Args, inputs: &LaunchInputs) {
    if inputs.controlling_terminal {
        args.flag(crate::bridge_env::SHIM_CONTROLLING_TERMINAL);
    }
    if let Some(fd) = inputs.control_fd {
        args.pair(crate::bridge_env::SHIM_CONTROL_FD, fd.to_string());
    }
    if let Some(fd) = inputs.control_stream_fd {
        args.pair(crate::bridge_env::SHIM_CONTROL_STREAM_FD, fd.to_string());
    }
    if let Some(fd) = inputs.pins_fd {
        args.pair(crate::bridge_env::SHIM_PINS_FD, fd.to_string());
    }
}

impl LaunchInputs {
    /// Die Vorschau: feste Nummern (Bericht 10, Status 11, Identität 12 bis
    /// 14, Masken ab [`PREVIEW_MASK_FD_FIRST`]) und alles unter `/work` als
    /// vorhanden angenommen. Für Anzeige, Schnappschuss und Tests.
    #[must_use]
    pub const fn preview() -> Self {
        Self {
            masks: MaskFds::Preview,
            identity: Some(IdentityFds {
                passwd: 12,
                group: 13,
                hosts: 14,
            }),
            report_fd: Some(10),
            status_fd: Some(11),
            present_under_work: None,
            agent_files: Vec::new(),
            work_dir: None,
            extra_ro: Vec::new(),
            extra_rw: Vec::new(),
            session_ro: Vec::new(),
            agent_program: None,
            controlling_terminal: false,
            control_fd: None,
            control_stream_fd: None,
            overlay: None,
            pins_fd: None,
            depot: DepotInputs {
                program: None,
                scratch: None,
                masks: None,
                mask_fds: Vec::new(),
            },
            trust_targets: None,
            retargets: BTreeMap::new(),
        }
    }

    /// The same inputs with the controlling terminal switched on or off.
    ///
    /// For the preview of a session the daemon starts: it always starts at
    /// its own pseudo-terminal, and the line on the screen must be the one
    /// that starts.
    #[must_use]
    pub fn with_controlling_terminal(mut self, on: bool) -> Self {
        self.controlling_terminal = on;
        self
    }

    /// The same inputs with the layer of a disposable sandbox (HUM-350).
    #[must_use]
    pub fn with_overlay(mut self, overlay: Option<crate::disposable::OverlayDirs>) -> Self {
        self.overlay = overlay;
        self
    }

    /// Dieselbe Vorschau, aber mit den Dateien eines Agent-Adapters.
    ///
    /// Die Deskriptoren zählen ab [`PREVIEW_AGENT_FD_FIRST`], einer je Datei,
    /// in der Reihenfolge der Liste. Für `humanitl sandbox argv`: die Zeile
    /// soll zeigen, was startet, und dazu gehören die Dateien des Adapters.
    #[must_use]
    pub fn preview_with_agent_files(dsts: impl IntoIterator<Item = PathBuf>) -> Self {
        let agent_files = dsts
            .into_iter()
            .enumerate()
            .map(|(index, dst)| {
                let fd = RawFd::try_from(index)
                    .ok()
                    .and_then(|offset| PREVIEW_AGENT_FD_FIRST.checked_add(offset))
                    .unwrap_or(-1);
                (fd, dst)
            })
            .collect();
        Self {
            agent_files,
            ..Self::preview()
        }
    }

    fn renders(&self, under_work: &Path) -> bool {
        self.present_under_work
            .as_ref()
            .is_none_or(|present| present.contains(under_work))
    }
}

/// Die Argumente für `bwrap` samt der Tabelle, die dieselben Aufrufe
/// erzeugen (HUM-429).
///
/// Jede Einhängung schreibt ihre Flags und ihre [`PolicyRow`] an derselben
/// Stelle aus denselben Daten; die Tabelle wird nicht aus den Argumenten
/// zurückgelesen. Ob beide übereinstimmen, prüft ein Vergleich in beide
/// Richtungen (`every_bind_flag_has_a_row_and_every_row_a_bind_flag`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BwrapLine {
    /// Was [`SandboxProfile::to_bwrap_args`] liefert.
    pub args: Vec<OsString>,
    /// Eine Zeile je Einhängung, in der Reihenfolge der Argumente.
    pub policy: Vec<PolicyRow>,
    /// Wo in [`BwrapLine::args`] der Wert jedes `--setenv` steht, als
    /// `(Schlüssel, Index)`.
    pub env_values: Vec<(String, usize)>,
}

impl SandboxProfile {
    /// Die vollständige Argumentliste für `bwrap`, ohne `bwrap` selbst.
    ///
    /// Endet mit `--`, dem Shim in der Sandbox, seinem `--proxy-port`, einem
    /// weiteren `--` und dem Befehl aus dem [`SessionContext`].
    #[must_use]
    pub fn to_bwrap_args(&self, ctx: &SessionContext, inputs: &LaunchInputs) -> Vec<OsString> {
        self.to_bwrap_line(ctx, inputs).args
    }

    /// Dieselbe Liste wie [`SandboxProfile::to_bwrap_args`] mit der Tabelle
    /// der Einhängungen und den Stellen der Umgebungswerte (HUM-429).
    #[must_use]
    pub fn to_bwrap_line(&self, ctx: &SessionContext, inputs: &LaunchInputs) -> BwrapLine {
        let mut args = Args::new(Origins::of(self, ctx), inputs.retargets.clone());

        // Die feste Reihenfolge, nicht die des Profils: `parse` verlangt, dass
        // alle sechs genannt sind, also ist die Liste hier vollständig.
        for namespace in Namespace::ALL {
            args.flag(namespace.flag());
        }
        // Der Shim wird PID 1 der Sandbox, nicht das Init von bwrap (HUM-203).
        // Jenes Init trug keinen seccomp-Filter, war dumpable und lief unter
        // derselben UID wie der Agent; bei `ptrace_scope=0` öffnete der Agent
        // `/proc/1/mem` zum Schreiben und führte Code ohne Filter aus. Der
        // Shim-Elternprozess dagegen trägt den Filter der Brücke und macht sich
        // nicht-dumpable, bevor der Agent startet. Nicht abschaltbar; das Flag
        // verlangt `--unshare-pid`, das jedes Profil setzen muss, und verträgt
        // sich nicht mit `--lock-file`, das hier nie vorkommt.
        args.flag("--as-pid-1");
        // Nicht abschaltbar, auch nicht über die Felder des Profils: eine
        // Sandbox, die den Daemon überlebt oder ins Terminal des Nutzers
        // schreibt, ist keine, und eine mit Capabilities auch nicht
        // (`backlog/CONVENTIONS.md` 4.10, 4.11). `--disable-userns` nimmt dem
        // Agenten den zweiten Nutzer-Namensraum, in dem er sich selbst wieder
        // Capabilities geben könnte; ab bwrap 0.6, das Profil verlangt 0.8.
        args.flag("--die-with-parent");
        args.flag("--new-session");
        args.pair("--cap-drop", "ALL");
        args.flag("--disable-userns");
        args.pair("--hostname", &self.sandbox.hostname);
        if let Some(fd) = inputs.status_fd {
            args.pair("--json-status-fd", fd.to_string());
        }

        for path in &self.mounts.ro {
            args.ro_bind(path, path);
        }
        for link in &self.mounts.symlinks {
            args.symlink(Path::new(&link.target), &link.link);
        }
        if let Some(proc) = self.mounts.proc.as_deref() {
            args.mount_point("--proc", PolicyMode::Proc, proc);
        }
        if let Some(dev) = self.mounts.dev.as_deref() {
            args.mount_point("--dev", PolicyMode::Dev, dev);
        }

        let work_dst = self.mounts.work.dst.as_path();
        let (under_work, elsewhere): (Vec<_>, Vec<_>) = self
            .mounts
            .tmpfs
            .iter()
            .partition(|path| path.starts_with(work_dst) && path.as_path() != work_dst);
        for path in elsewhere {
            args.mount_point("--tmpfs", PolicyMode::Tmpfs, path);
        }

        // Die Erweiterungen des Nutzers kommen vor dem, was die Sitzung
        // einhängt: was danach kommt, liegt obenauf und kann nicht verdeckt
        // werden.
        // Beim Start kommen sie aus den Deskriptoren, die der Launcher
        // geöffnet und geprüft hat (HUM-263); ein Pfad würde erst beim
        // Einhängen wieder aufgelöst.
        for (index, path) in self.mounts.extra_ro.iter().enumerate() {
            args.bind_source(false, path, inputs.extra_ro.get(index).copied(), path);
        }
        // In a disposable sandbox the user's writable extensions are mounted
        // read-only (HUM-350): a write there would reach the host past the
        // overlay, and a second overlay per entry would be a second upper
        // layer nobody reviews.
        let extra_writable = inputs.overlay.is_none();
        for (index, path) in self.mounts.extra_rw.iter().enumerate() {
            args.bind_source(
                extra_writable,
                path,
                inputs.extra_rw.get(index).copied(),
                path,
            );
        }

        for (fd, dst) in &inputs.session_ro {
            args.bind_source(false, dst, Some(*fd), dst);
        }

        self.mount_work(&mut args, ctx, inputs, work_dst);
        for path in under_work {
            if inputs.renders(path) {
                args.mount_point("--tmpfs", PolicyMode::Tmpfs, path);
            }
        }

        // Nur lesbar eingehängt, auch der Socket: `connect(2)` bleibt
        // erlaubt, weil der Kernel `EROFS` nur beim Öffnen und Ändern von
        // Dateien liefert, `chmod(2)` auf die Socket-Datei des Hosts dagegen
        // nicht (mit `--bind` könnte der Agent sie auf 0666 stellen; gemessen
        // mit bubblewrap 0.11). Die Datei, nie ihr Verzeichnis: neben dem
        // Proxy-Socket läge sonst, was der Daemon noch so hat (HUM-013).
        args.ro_bind(&ctx.proxy_socket_src, &self.network.proxy_socket_dst);
        args.ro_bind(&ctx.ca_cert_src, &self.network.ca_cert_dst);
        bind_bundle(&mut args, ctx, inputs);
        args.ro_bind(&ctx.shim_src, &self.network.shim_dst);
        // The agent program from outside the mounts, one file and read-only
        // (HUM-278). It stands after the profile's mounts, so no profile entry
        // can cover it, and under `/run/humanitl`, which never comes from the
        // host.
        if let Some(program) = &ctx.agent_program {
            args.bind_source(false, &program.host, inputs.agent_program, &program.dst);
        }
        // The agent depot (HUM-518): the resolved version directory read-only
        // where a single bound program would lie, the session's copy of the
        // configuration writable, and an empty read-only mount over every host
        // install of a depot agent that exists on the host. After the
        // profile's mounts, so no profile entry covers them.
        render_depot(&mut args, ctx, inputs);
        // Das Home und das Konfigurationsverzeichnis des Agenten, wenn sie
        // unter keiner beschreibbaren Einhängung liegen: je ein eigenes tmpfs,
        // vor den Dateien des Adapters, die dort liegen können. Ohne es lägen
        // sie in der Wurzel, die unten nur lesbar wird. Ein Ort, den die
        // Sandbox schützt, bekommt keines; den Start verweigert dann
        // [`SandboxProfile::check_agent_dirs`].
        let work_writable = self.work_writable(ctx, inputs);
        for (_, dir) in self.agent_dirs(ctx) {
            if dir_place(&dir, &args.rows, work_dst, work_writable) == DirPlace::Own {
                args.mount_point("--tmpfs", PolicyMode::Tmpfs, &dir);
            }
        }

        // Wer der Nutzer ist, sagt der Launcher, nicht der Host: kein
        // Host-`/etc/passwd`, nur die eine Zeile für diese Kennung.
        if let Some(identity) = &inputs.identity {
            args.data(identity.passwd, Path::new(PASSWD_DST));
            args.data(identity.group, Path::new(GROUP_DST));
            args.data(identity.hosts, Path::new(HOSTS_DST));
        }

        // Eine leere, nur lesbare Datei über der Quelle, Inhalt aus dem memfd
        // des Launchers. Nicht `/dev/null`: der Bind eines Gerätes auf einem
        // `nodev`-Mount antwortet `EACCES`, und `git` in der Sandbox soll
        // `.git/config` lesen können, nur eben leer. Die Pflichteinträge
        // kommen immer, auch bei `masked_files = []`.
        for (index, path) in self
            .masks_to_render(inputs.present_under_work.as_ref())
            .iter()
            .enumerate()
        {
            args.data(inputs.masks.get(index), path);
        }

        // Die Dateien des Agent-Adapters, jede aus ihrem eigenen memfd. Sie
        // stehen nach den Masken, damit ein Profil, das denselben Ort
        // maskiert, nicht die Konfiguration verdeckt, und vor `--clearenv`,
        // weil `bwrap` seine Argumente der Reihe nach abarbeitet.
        for (fd, dst) in &inputs.agent_files {
            args.data(*fd, dst);
        }

        // Die Wurzel nur lesbar, nachdem alles eingehängt ist: `/etc` und die
        // verwalteten Konfigurationsverzeichnisse darin lassen sich dann weder
        // beschreiben noch umbenennen. `--remount-ro` wirkt nur auf die
        // Einhängung der Wurzel selbst, nicht auf die darunter; `/work`, die
        // tmpfs des Profils (`/tmp`, das Home des Agenten), `/dev` und die
        // beschreibbaren Binds bleiben, wie die Tabelle sie nennt.
        args.path("--remount-ro", Path::new("/"));

        args.flag("--clearenv");
        for (key, value) in self.effective_env(ctx, inputs.report_fd) {
            args.setenv(&key, &value);
        }

        args.path("--chdir", work_dst);
        args.flag("--");
        args.push(&self.network.shim_dst);
        args.pair("--proxy-port", self.network.proxy_port.to_string());
        shim_flags(&mut args, inputs);
        args.flag("--");
        for part in &ctx.command {
            args.push(part);
        }

        args.into_line()
    }

    /// Ob der Agent unter `/work` schreiben kann: bei `rw` oder in der oberen
    /// Schicht einer Wegwerf-Sandbox.
    fn work_writable(&self, ctx: &SessionContext, inputs: &LaunchInputs) -> bool {
        inputs.overlay.is_some() || self.effective_work_mode(ctx.work_mode) == WorkMode::Rw
    }

    /// `HOME` und `XDG_CONFIG_HOME`, wie der Agent sie sieht: die Umgebung
    /// der Zeile ([`SandboxProfile::effective_env`]), `HOME` sonst
    /// [`DEFAULT_HOME`].
    fn agent_dirs(&self, ctx: &SessionContext) -> Vec<(&'static str, PathBuf)> {
        let env: BTreeMap<String, String> = self.effective_env(ctx, None).into_iter().collect();
        let home = env.get("HOME").map_or(DEFAULT_HOME, String::as_str);
        let mut dirs = vec![("HOME", PathBuf::from(home))];
        if let Some(config) = env.get("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
            dirs.push(("XDG_CONFIG_HOME", PathBuf::from(config)));
        }
        dirs
    }

    /// Prüft, dass das Home und das Konfigurationsverzeichnis des Agenten in
    /// der Sandbox beschreibbar sind, ohne einen geschützten Ort beschreibbar
    /// zu machen.
    ///
    /// Liegt ein Verzeichnis unter keiner beschreibbaren Einhängung, plant
    /// [`SandboxProfile::to_bwrap_line`] ein eigenes tmpfs dafür. Liegt es an
    /// einem Ort, den die Sandbox nur lesbar hält (`/etc`, `/usr`, `/run`,
    /// `/proc`, `/sys`, `/dev`, die Systemverzeichnisse, unter einem nur
    /// lesbaren Bind), über einer anderen Einhängung oder unter einem nur
    /// lesbaren `/work`, gibt es keines, und diese Prüfung verweigert den
    /// Start.
    ///
    /// # Errors
    ///
    /// `SANDBOX_006` mit der Variable, dem Pfad und dem Grund.
    pub fn check_agent_dirs(
        &self,
        ctx: &SessionContext,
        inputs: &LaunchInputs,
    ) -> Result<(), Diagnostic> {
        let line = self.to_bwrap_line(ctx, inputs);
        let work_dst = self.mounts.work.dst.as_path();
        let work_writable = self.work_writable(ctx, inputs);
        for (var, dir) in self.agent_dirs(ctx) {
            if let DirPlace::Refused(reason) =
                dir_place(&dir, &line.policy, work_dst, work_writable)
            {
                return Err(Diagnostic::builder(SANDBOX_006, Severity::Blocking)
                    .why(format!(
                        "{var} in the sandbox is {}, and {reason}; the sandbox never makes \
                         such a place writable. Set {var} in sandbox.env or in the profile's \
                         [env] to a directory under /home, such as {DEFAULT_HOME}, or remove it",
                        dir.display()
                    ))
                    .fix(FixAction::EditSetting {
                        key: "sandbox.env".to_owned(),
                    })
                    .build());
            }
        }
        Ok(())
    }

    /// Der Projektordner an `/work`: als Bind, oder bei einer
    /// Wegwerf-Sandbox als untere Schicht eines Overlays (HUM-350).
    fn mount_work(
        &self,
        args: &mut Args,
        ctx: &SessionContext,
        inputs: &LaunchInputs,
        work_dst: &Path,
    ) {
        let Some(overlay) = &inputs.overlay else {
            let writable = self.effective_work_mode(ctx.work_mode) == WorkMode::Rw;
            args.bind_source(writable, &ctx.work_src, inputs.work_dir, work_dst);
            return;
        };
        // `bwrap` takes the lower layer as a path; the opened folder is named
        // through `/proc/self/fd/N`, so the folder that was checked is the
        // one mounted (HUM-263). The shim closes the inherited descriptor
        // before the agent starts, as for `SourceFd::ProcSelf`.
        let lower = match inputs.work_dir {
            None => ctx.work_src.clone(),
            Some(SourceFd::BindFd(fd) | SourceFd::ProcSelf(fd)) => {
                PathBuf::from(format!("/proc/self/fd/{fd}"))
            }
        };
        args.path("--overlay-src", &lower);
        args.push("--overlay");
        args.push(&overlay.upper);
        args.push(&overlay.work);
        args.push(work_dst);
        // Auf diesem Rechner ist das Projekt nur lesbar eingehängt; was der
        // Agent schreibt, landet in der oberen Schicht.
        args.row(PolicyRow::new(
            PolicyMode::ReadOnly,
            Some(lower),
            work_dst.to_path_buf(),
            PolicyOrigin::Session,
        ));
    }

    /// Dieselbe Liste als eine Zeile, wie eine Shell sie lesen würde.
    ///
    /// Für die Anzeige und für `humanitl sandbox argv`. Zitiert wird nach POSIX
    /// mit einfachen Anführungszeichen; `shlex::split` der Ausgabe ergibt wieder
    /// genau [`SandboxProfile::to_bwrap_args`].
    ///
    /// Das Programm selbst steht nicht in der Zeile, so wie es auch nicht in der
    /// Liste steht: welche `bwrap`-Datei gestartet wird, entscheidet der
    /// Launcher beim Auflösen über `PATH`; [`crate::LaunchPlan::argv_line`]
    /// zeigt die Zeile mit Programm.
    ///
    /// Ein Argument, das kein gültiges UTF-8 ist, erscheint in der Zeile ersetzt
    /// (`to_string_lossy`). Die Zeile ist Anzeige, nicht Ausführung: gestartet
    /// wird immer die Liste.
    #[must_use]
    pub fn argv_line(&self, ctx: &SessionContext, inputs: &LaunchInputs) -> String {
        shell_line(&self.to_bwrap_args(ctx, inputs))
    }

    /// Die Masken, die [`SandboxProfile::to_bwrap_args`] mit diesem Blick auf
    /// den Host rendert, in dieser Reihenfolge: die Pflichteinträge zuerst,
    /// dann `mounts.masked_files`, jeweils nur, was unter `/work` vorhanden
    /// ist (`None`: alles). Der Launcher legt je Eintrag einen Deskriptor an.
    #[must_use]
    pub fn masks_to_render(&self, present_under_work: Option<&BTreeSet<PathBuf>>) -> Vec<PathBuf> {
        self.effective_masked_files()
            .into_iter()
            .filter(|path| present_under_work.is_none_or(|present| present.contains(path)))
            .collect()
    }

    /// Der Nutzername in der Sandbox: `USER` aus dem `[env]` des Profils,
    /// wenn er ein schlichter Name ist (Buchstaben, Ziffern, `_`, `-`, `.`),
    /// sonst [`DEFAULT_USER`].
    #[must_use]
    pub fn user_name(&self) -> &str {
        self.env
            .get("USER")
            .map(String::as_str)
            .filter(|name| {
                !name.is_empty()
                    && name.len() <= 32
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            })
            .unwrap_or(DEFAULT_USER)
    }

    /// Das Heimatverzeichnis in der Sandbox: `HOME` aus dem `[env]` des
    /// Profils, wenn es absolut ist, sonst [`DEFAULT_HOME`].
    #[must_use]
    pub fn home_dir(&self) -> &str {
        self.env
            .get("HOME")
            .map(String::as_str)
            .filter(|home| Path::new(home).is_absolute() && !home.contains(':'))
            .unwrap_or(DEFAULT_HOME)
    }

    /// Der Inhalt von `/etc/passwd`, `/etc/group` und `/etc/hosts` für den
    /// Nutzer mit dieser Kennung.
    ///
    /// `bwrap` bildet ohne `--uid` die Kennung des Aufrufers auf dieselbe
    /// Nummer ab; deshalb sind `uid` und `gid` die des Launchers, der Name
    /// aber der aus dem Profil ([`SandboxProfile::user_name`]). Der Host
    /// und seine Nutzerliste bleiben draußen.
    #[must_use]
    pub fn identity_files(&self, uid: u32, gid: u32) -> IdentityFiles {
        let user = self.user_name();
        let home = self.home_dir();
        IdentityFiles {
            passwd: format!("{user}:x:{uid}:{gid}:{user}:{home}:{SANDBOX_SHELL}\n"),
            group: format!("{user}:x:{gid}:\n"),
            hosts: format!("127.0.0.1 localhost {}\n", self.sandbox.hostname),
        }
    }

    /// Die Umgebung, die das Profil in der Sandbox setzt.
    ///
    /// Nur das `[env]` des Profils; die Variablen für den Shim kommen mit
    /// [`SandboxProfile::effective_env`] dazu.
    #[must_use]
    pub fn env_pairs(&self) -> &BTreeMap<String, String> {
        &self.env
    }

    /// Die vollständige Umgebung, die `--setenv` aufbaut, alphabetisch: das
    /// `[env]` des Profils, darüber die Variablen der Sitzung
    /// ([`SessionContext::session_env`], üblicherweise
    /// `humanitl_proxy::ca::env_kit` mit `HUMANITL_SESSION`), darüber die
    /// Variablen für den Shim aus [`crate::bridge_env`].
    ///
    /// Die Rangfolge ist damit: Profil < Sitzung < Shim. Das Profil beschreibt
    /// den Normalfall, die Sitzung weiß, welche Sitzung läuft und wo ihre CA
    /// liegt, und die fünf Variablen des Shims sind eine
    /// Sicherheitsentscheidung, die weder Profil noch Sitzung überschreiben
    /// können ([`crate::bridge_env::RESERVED_ENV`]). Der Shim nimmt seine fünf
    /// Variablen vor `exec` wieder heraus; der Agent sieht den Rest. Für
    /// `--setenv` und für [`crate::LaunchPlan::env`].
    #[must_use]
    pub fn effective_env(
        &self,
        session: &SessionContext,
        report_fd: Option<RawFd>,
    ) -> Vec<(String, String)> {
        let mut merged = self.env.clone();
        for (key, value) in &session.session_env {
            merged.insert(key.clone(), value.clone());
        }
        // The bound agent program is on the search path, first (HUM-280): a
        // shell started by the caller finds `opencode` or `pi` by name, with
        // the same file a daemon-started agent runs. The directory holds that
        // one bind and nothing else; without a bind it is not named.
        for (key, value) in session.agent_depot.env() {
            merged.insert(key.clone(), value.clone());
        }
        if session.agent_program.is_some() || session.agent_depot.mount.is_some() {
            let path = merged
                .get("PATH")
                .map_or(crate::agent::DEFAULT_SANDBOX_PATH, String::as_str);
            let entry = crate::agent::AGENT_PROGRAM_DIR;
            // Once and first: an entry further back would let a same-named
            // program in an earlier directory, `/work/bin` say, win over the
            // bind.
            let joined = std::iter::once(entry)
                .chain(
                    path.split(':')
                        .filter(|dir| !dir.is_empty() && *dir != entry),
                )
                .collect::<Vec<_>>()
                .join(":");
            merged.insert("PATH".to_owned(), joined);
        }
        for (key, value) in shim_env(self, report_fd) {
            merged.insert(key, value);
        }
        merged.into_iter().collect()
    }
}

/// The depot's binds and masks (HUM-518), see [`SandboxProfile::to_bwrap_args`].
fn render_depot(args: &mut Args, ctx: &SessionContext, inputs: &LaunchInputs) {
    if let Some(mount) = &ctx.agent_depot.mount {
        args.bind_source(
            false,
            &mount.program_dir,
            inputs.depot.program,
            Path::new(crate::agent::AGENT_PROGRAM_DIR),
        );
        // No copy, no mount, for an agent whose configuration no variable
        // moves (HUM-517).
        if let Some(scratch) = &mount.scratch {
            args.bind_source(
                true,
                scratch,
                inputs.depot.scratch,
                Path::new(crate::agent::depot::DEPOT_CONFIG_DST),
            );
        }
    }
    let masks = inputs
        .depot
        .masks
        .clone()
        .unwrap_or_else(|| ctx.agent_depot.masks());
    let mut files = 0_usize;
    for mask in &masks {
        if mask.dir {
            // An empty tmpfs, then read-only: `--remount-ro` applies to the
            // mount just made.
            if let Some(target) = args.dest(&mask.target) {
                args.path("--tmpfs", &target);
                args.path("--remount-ro", &target);
                args.row_at(PolicyMode::Masked, None, &target);
            }
        } else {
            let fd = inputs
                .depot
                .mask_fds
                .get(files)
                .copied()
                .unwrap_or_else(|| {
                    RawFd::try_from(files)
                        .ok()
                        .and_then(|offset| PREVIEW_HOST_MASK_FD_FIRST.checked_add(offset))
                        .unwrap_or(-1)
                });
            files += 1;
            args.data(fd, &mask.target);
        }
    }
}

/// Die Argumente als eine Zeile, jedes nach POSIX zitiert.
#[must_use]
pub fn shell_line(args: &[OsString]) -> String {
    args.iter()
        .map(|arg| shell_quote(&arg.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Setzt ein Argument so in einfache Anführungszeichen, dass `sh` es wieder
/// als genau ein Wort liest.
#[must_use]
pub fn shell_quote(arg: &str) -> String {
    if !arg.is_empty() && arg.chars().all(is_safe) {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('\'');
    for c in arg.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// Wo ein Verzeichnis des Agenten liegt ([`dir_place`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirPlace {
    /// Unter einer beschreibbaren Einhängung.
    Writable,
    /// Unter keiner Einhängung und an keinem geschützten Ort: es bekommt
    /// ein eigenes tmpfs.
    Own,
    /// An einem Ort, den die Sandbox nicht beschreibbar macht, mit dem Grund.
    Refused(&'static str),
}

/// Orte, an denen ein Verzeichnis des Agenten nie ein eigenes tmpfs bekommt.
/// Eine beschreibbare Einhängung, die der Plan dort schon hat, bleibt gültig.
const PROTECTED_DIRS: &[&str] = &[
    "/etc", "/usr", "/run", "/proc", "/sys", "/dev", "/bin", "/sbin", "/lib", "/lib32", "/lib64",
    "/libx32", "/boot",
];

/// Ordnet ein Verzeichnis des Agenten den Einhängungen `rows` zu, die bis
/// hier geplant sind.
///
/// Es zählt die tiefste Einhängung, die das Verzeichnis enthält, bei
/// gleichem Ziel die spätere. `/work` zählt als beschreibbar, wenn der Agent
/// dort schreiben kann (`work_writable`), sonst als geschützt.
fn dir_place(dir: &Path, rows: &[PolicyRow], work_dst: &Path, work_writable: bool) -> DirPlace {
    use std::path::Component;

    let plain = dir.is_absolute()
        && dir
            .components()
            .all(|part| matches!(part, Component::RootDir | Component::Normal(_)));
    if !plain || dir.to_str().is_none_or(|text| text.contains(':')) {
        return DirPlace::Refused("that is not a plain absolute path");
    }
    if dir.starts_with(work_dst) {
        return if work_writable {
            DirPlace::Writable
        } else {
            DirPlace::Refused("the project folder is read-only in this session")
        };
    }
    let covering = rows
        .iter()
        .filter(|row| dir.starts_with(&row.target))
        .max_by_key(|row| row.target.components().count());
    // `max_by_key` gibt bei Gleichstand das letzte Element, also die spätere
    // Einhängung am selben Ziel.
    if let Some(row) = covering {
        return match row.mode {
            PolicyMode::Tmpfs | PolicyMode::ReadWrite => DirPlace::Writable,
            _ => DirPlace::Refused("it lies under a read-only mount of the sandbox"),
        };
    }
    // Erst nach den Einhängungen: Das Wartungs-Home `/run/humanitl/agent-home`
    // und die Konfiguration des Depots liegen als eigene, beschreibbare Binds
    // unter `/run`.
    if dir == Path::new("/")
        || PROTECTED_DIRS
            .iter()
            .any(|protected| dir.starts_with(protected))
    {
        return DirPlace::Refused("that place stays read-only in every sandbox");
    }
    if rows.iter().any(|row| row.target.starts_with(dir)) {
        return DirPlace::Refused("a mount of its own would cover another mount of the sandbox");
    }
    DirPlace::Own
}

/// Woher eine Einhängung stammt, nach ihrem Ziel in der Sandbox.
///
/// Dieselbe Rangfolge, mit der die Tabelle bis HUM-429 die Zeile las: eine
/// Datei des Adapters vor dem, was die Sitzung einhängt, das vor den
/// Erweiterungen des Nutzers, alles andere aus dem Profil.
#[derive(Debug, Default)]
struct Origins {
    adapter: BTreeSet<PathBuf>,
    session: BTreeSet<PathBuf>,
    user: BTreeSet<PathBuf>,
}

impl Origins {
    fn of(profile: &SandboxProfile, ctx: &SessionContext) -> Self {
        Self {
            adapter: ctx.files.iter().map(|file| file.dst.clone()).collect(),
            session: [
                profile.mounts.work.dst.clone(),
                profile.network.proxy_socket_dst.clone(),
                profile.network.ca_cert_dst.clone(),
                profile.network.shim_dst.clone(),
                PathBuf::from(CA_BUNDLE_DST),
            ]
            .into_iter()
            .chain(ctx.agent_depot.mount.iter().flat_map(|_| {
                [
                    PathBuf::from(crate::agent::AGENT_PROGRAM_DIR),
                    PathBuf::from(crate::agent::depot::DEPOT_CONFIG_DST),
                ]
            }))
            .collect(),
            user: profile
                .mounts
                .extra_ro
                .iter()
                .chain(&profile.mounts.extra_rw)
                .cloned()
                .collect(),
        }
    }

    fn of_target(&self, target: &Path) -> PolicyOrigin {
        if self.adapter.contains(target) {
            PolicyOrigin::Adapter
        } else if self.session.contains(target) {
            PolicyOrigin::Session
        } else if self.user.contains(target) {
            PolicyOrigin::User
        } else {
            PolicyOrigin::Profile
        }
    }
}

/// Die Überdeckung des System-Bundles: dieselben Wurzeln, die der Host hat,
/// plus die eigene CA (HUM-014). Sie steht hinter den Einhängungen des
/// Profils und nicht bei `mounts.ro`, weil `bwrap` die Argumente der Reihe
/// nach abarbeitet und der `--ro-bind /etc/ssl` des Profils sie sonst wieder
/// verdeckte. Ohne sie lehnt jeder TLS-Client in der Sandbox das Leaf des
/// Proxys ab, und `SSL_CERT_FILE` allein erreicht nicht jedes Werkzeug
/// ([`CA_BUNDLE_DST`]). Beim Start auf jeden der üblichen Pfade, den der Host
/// hat, und wo einer in der Sandbox ein Verweis ist, auf sein Ziel (GitHub
/// #346): Auf einen Verweis hängt `bwrap` 0.13 nicht ein.
fn bind_bundle(args: &mut Args, ctx: &SessionContext, inputs: &LaunchInputs) {
    let fallback = [PathBuf::from(CA_BUNDLE_DST)];
    for target in inputs.trust_targets.as_deref().unwrap_or(&fallback) {
        args.ro_bind(&ctx.ca_bundle_src, target);
    }
}

/// Sammelt die Argumente und die Tabelle und hält die Schreibweise an einer
/// Stelle: Jede Methode, die einhängt, schreibt auch ihre Zeile.
#[derive(Debug)]
struct Args {
    words: Vec<OsString>,
    rows: Vec<PolicyRow>,
    env_values: Vec<(String, usize)>,
    origins: Origins,
    /// [`LaunchInputs::retargets`].
    retargets: BTreeMap<PathBuf, Option<PathBuf>>,
}

impl Args {
    const fn new(origins: Origins, retargets: BTreeMap<PathBuf, Option<PathBuf>>) -> Self {
        Self {
            words: Vec::new(),
            rows: Vec::new(),
            env_values: Vec::new(),
            origins,
            retargets,
        }
    }

    /// Wohin eine Einhängung auf `dst` geht: dorthin, wohin ein Verweis vom
    /// Host in der Sandbox zeigt, oder nirgends, wenn er ins Leere zeigt
    /// (GitHub #346); sonst auf `dst`.
    fn dest(&self, dst: &Path) -> Option<PathBuf> {
        self.retargets
            .get(dst)
            .cloned()
            .unwrap_or_else(|| Some(dst.to_path_buf()))
    }

    fn into_line(self) -> BwrapLine {
        BwrapLine {
            args: self.words,
            policy: self.rows,
            env_values: self.env_values,
        }
    }

    fn push(&mut self, value: impl AsRef<OsStr>) {
        self.words.push(value.as_ref().to_os_string());
    }

    fn row(&mut self, row: PolicyRow) {
        self.rows.push(row);
    }

    /// Eine Zeile mit der Herkunft nach ihrem Ziel.
    fn row_at(&mut self, mode: PolicyMode, source: Option<&Path>, target: &Path) {
        let origin = self.origins.of_target(target);
        self.row(PolicyRow::new(
            mode,
            source.map(Path::to_path_buf),
            target.to_path_buf(),
            origin,
        ));
    }

    fn flag(&mut self, flag: &str) {
        self.push(flag);
    }

    fn pair(&mut self, flag: &str, value: impl AsRef<OsStr>) {
        self.push(flag);
        self.push(value);
    }

    fn path(&mut self, flag: &str, path: &Path) {
        self.push(flag);
        self.push(path);
    }

    fn bind(&mut self, flag: &str, src: &Path, dst: &Path) {
        self.push(flag);
        self.push(src);
        self.push(dst);
    }

    /// `--ro-bind SRC DST` mit seiner Zeile.
    fn ro_bind(&mut self, src: &Path, dst: &Path) {
        let Some(dst) = self.dest(dst) else { return };
        self.bind("--ro-bind", src, &dst);
        self.row_at(PolicyMode::ReadOnly, Some(src), &dst);
    }

    /// `--symlink TARGET LINK` mit seiner Zeile: Das Ziel liegt in der
    /// Sandbox und ist keine Quelle auf dem Host.
    fn symlink(&mut self, target: &Path, link: &Path) {
        self.bind("--symlink", target, link);
        let origin = self.origins.of_target(link);
        let mut row = PolicyRow::new(PolicyMode::Symlink, None, link.to_path_buf(), origin);
        row.link = Some(target.to_path_buf());
        self.row(row);
    }

    /// Ein Flag mit einem Ziel und ohne Quelle (`--proc`, `--dev`,
    /// `--tmpfs`) mit seiner Zeile.
    fn mount_point(&mut self, flag: &str, mode: PolicyMode, path: &Path) {
        let Some(path) = self.dest(path) else { return };
        self.path(flag, &path);
        self.row_at(mode, None, &path);
    }

    /// Ein Bind einer Host-Quelle: per Deskriptor, wenn der Launcher sie
    /// geöffnet hat, sonst per Pfad (die Vorschau). Die Zeile nennt die
    /// Quelle beim Pfad, nicht beim Deskriptor.
    fn bind_source(&mut self, writable: bool, src: &Path, opened: Option<SourceFd>, dst: &Path) {
        let Some(dst) = self.dest(dst) else { return };
        let dst = dst.as_path();
        let (path_flag, fd_flag, mode) = if writable {
            ("--bind", "--bind-fd", PolicyMode::ReadWrite)
        } else {
            ("--ro-bind", "--ro-bind-fd", PolicyMode::ReadOnly)
        };
        self.row_at(mode, Some(src), dst);
        match opened {
            None => self.bind(path_flag, src, dst),
            Some(SourceFd::BindFd(fd)) => {
                self.push(fd_flag);
                self.push(fd.to_string());
                self.push(dst);
            }
            Some(SourceFd::ProcSelf(fd)) => {
                self.bind(path_flag, Path::new(&format!("/proc/self/fd/{fd}")), dst);
            }
        }
    }

    /// `--ro-bind-data FD DST`: eine Datei aus einem Deskriptor des
    /// Launchers, mit ihrer Zeile. Der Deskriptor ist kein Pfad auf dem Host.
    fn data(&mut self, fd: RawFd, dst: &Path) {
        let Some(dst) = self.dest(dst) else { return };
        self.push("--ro-bind-data");
        self.push(fd.to_string());
        self.push(&dst);
        self.row_at(PolicyMode::Masked, None, &dst);
    }

    fn setenv(&mut self, key: &str, value: &str) {
        self.push("--setenv");
        self.push(key);
        self.env_values.push((key.to_owned(), self.words.len()));
        self.push(value);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use humanitl_config::WorkMode;
    use humanitl_core::ids::SessionId;

    use super::{
        DepotInputs, IdentityFds, LaunchInputs, MaskFds, PREVIEW_MASK_FD_FIRST, SourceFd,
        shell_quote,
    };
    use crate::profile::{SandboxProfile, SessionContext};

    #[test]
    fn quoting_leaves_ordinary_words_alone() {
        assert_eq!(shell_quote("--ro-bind"), "--ro-bind");
        assert_eq!(shell_quote("/etc/ssl"), "/etc/ssl");
        assert_eq!(
            shell_quote("http://127.0.0.1:3128"),
            "http://127.0.0.1:3128"
        );
    }

    #[test]
    fn quoting_wraps_what_a_shell_would_read_differently() {
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("echo hello"), "'echo hello'");
        assert_eq!(shell_quote("a*b"), "'a*b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    fn context() -> SessionContext {
        SessionContext {
            session: SessionId::nil(),
            work_src: PathBuf::from("/home/u/proj"),
            work_mode: WorkMode::Rw,
            proxy_socket_src: PathBuf::from("/run/user/1000/humanitl/proxy/proxy.sock"),
            ca_cert_src: PathBuf::from("/home/u/.local/share/humanitl/ca/ca.crt"),
            ca_bundle_src: PathBuf::from("/home/u/.local/share/humanitl/ca/ca-bundle.crt"),
            shim_src: PathBuf::from("/usr/lib/humanitl/humanitl-shim"),
            session_env: Vec::new(),
            command: vec!["true".into()],
            files: Vec::new(),
            agent_depot: crate::agent::depot::DepotSession::default(),
            agent_program: None,
        }
    }

    fn strings(profile: &SandboxProfile, inputs: &LaunchInputs) -> Vec<String> {
        profile
            .to_bwrap_args(&context(), inputs)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn window_at(args: &[String], window: &[&str]) -> Option<usize> {
        args.windows(window.len())
            .position(|w| w.iter().zip(window).all(|(a, b)| a == b))
    }

    /// Der Shim ist PID 1 der Sandbox, in jedem Profil und ohne Schalter
    /// (HUM-203): genau ein `--as-pid-1`, nach `--unshare-pid`, vor dem
    /// ersten Mount und nie zusammen mit `--lock-file`.
    #[test]
    fn as_pid_1_is_always_set() {
        let profile =
            SandboxProfile::parse("version = 1\nname = \"x\"\n", Path::new("<t>")).expect("parses");
        let args = strings(&profile, &LaunchInputs::preview());
        let at: Vec<usize> = args
            .iter()
            .enumerate()
            .filter(|(_, arg)| *arg == "--as-pid-1")
            .map(|(i, _)| i)
            .collect();
        assert_eq!(at.len(), 1, "{args:?}");
        let unshare_pid = args.iter().position(|a| a == "--unshare-pid");
        assert!(unshare_pid.is_some_and(|pid| pid < at[0]), "{args:?}");
        let first_mount = args.iter().position(|a| a == "--ro-bind");
        assert!(first_mount.is_none_or(|mount| at[0] < mount), "{args:?}");
        assert!(!args.iter().any(|a| a == "--lock-file"), "{args:?}");
    }

    /// Nur was auf dem Host existiert, wird unter `/work` überdeckt.
    #[test]
    fn masks_and_tmpfs_under_work_follow_the_host() {
        let profile = SandboxProfile::parse(
            "version = 1\nname = \"x\"\n[mounts]\ntmpfs = [\"/tmp\", \"/dev/shm\", \"/work/.git/hooks\", \"/work/.idea\"]\n",
            Path::new("<t>"),
        )
        .expect("parses");

        let everything = strings(&profile, &LaunchInputs::preview());
        for expected in [
            "/work/.git/hooks",
            "/work/.idea",
            "/work/.envrc",
            "/work/.git/config",
        ] {
            assert!(everything.contains(&expected.to_owned()), "{expected}");
        }

        let present: BTreeSet<PathBuf> = ["/work/.git/hooks", "/work/.git/config"]
            .map(PathBuf::from)
            .into_iter()
            .collect();
        assert_eq!(
            profile.masks_to_render(Some(&present)),
            [PathBuf::from("/work/.git/config")]
        );
        assert_eq!(
            profile.masks_to_render(None),
            ["/work/.envrc", "/work/.git/config"].map(PathBuf::from)
        );
        let some = strings(
            &profile,
            &LaunchInputs {
                present_under_work: Some(present),
                ..LaunchInputs::preview()
            },
        );
        assert!(some.contains(&"/work/.git/hooks".to_owned()));
        assert!(some.contains(&"/work/.git/config".to_owned()));
        assert!(!some.contains(&"/work/.idea".to_owned()));
        assert!(!some.contains(&"/work/.envrc".to_owned()));
        // Die tmpfs außerhalb von /work werden nie gefiltert.
        assert!(some.contains(&"/tmp".to_owned()));
        assert!(some.contains(&"/dev/shm".to_owned()));
    }

    /// Ohne Pipes fehlen `--json-status-fd` und `HUMANITL_REPORT_FD`, ohne
    /// Identität die drei `/etc`-Dateien, sonst nichts.
    #[test]
    fn pipes_and_identity_are_optional_and_leave_no_trace_when_absent() {
        let profile =
            SandboxProfile::parse("version = 1\nname = \"x\"\n", Path::new("<t>")).expect("parses");
        let with = strings(&profile, &LaunchInputs::preview());
        let without = strings(
            &profile,
            &LaunchInputs {
                masks: MaskFds::Preview,
                identity: None,
                report_fd: None,
                status_fd: None,
                present_under_work: None,
                agent_files: Vec::new(),
                work_dir: None,
                extra_ro: Vec::new(),
                extra_rw: Vec::new(),
                session_ro: Vec::new(),
                agent_program: None,
                controlling_terminal: false,
                control_fd: None,
                control_stream_fd: None,
                overlay: None,
                pins_fd: None,
                depot: DepotInputs::default(),
                trust_targets: None,
                retargets: std::collections::BTreeMap::new(),
            },
        );
        assert!(with.windows(2).any(|w| w == ["--json-status-fd", "11"]));
        assert!(
            with.windows(3)
                .any(|w| w == ["--setenv", "HUMANITL_REPORT_FD", "10"])
        );
        assert!(window_at(&with, &["--ro-bind-data", "12", "/etc/passwd"]).is_some());
        assert!(window_at(&with, &["--ro-bind-data", "13", "/etc/group"]).is_some());
        assert!(window_at(&with, &["--ro-bind-data", "14", "/etc/hosts"]).is_some());
        assert!(!without.contains(&"--json-status-fd".to_owned()));
        assert!(!without.contains(&"HUMANITL_REPORT_FD".to_owned()));
        assert!(!without.contains(&"/etc/passwd".to_owned()));
        assert_eq!(with.len(), without.len() + 5 + 9);

        // Eine Maske, ein Deskriptor: die Vorschau zählt ab PREVIEW_MASK_FD_FIRST.
        let first = PREVIEW_MASK_FD_FIRST.to_string();
        let second = (PREVIEW_MASK_FD_FIRST + 1).to_string();
        assert!(window_at(&with, &["--ro-bind-data", &first, "/work/.envrc"]).is_some());
        assert!(window_at(&with, &["--ro-bind-data", &second, "/work/.git/config"]).is_some());
    }

    /// Die Dateien des Adapters stehen als `--ro-bind-data` in der Zeile, nach
    /// den Masken und vor `--clearenv`. Ohne Dateien ändert sich nichts.
    #[test]
    fn agent_files_are_rendered_after_the_masks_and_before_clearenv() {
        let profile =
            SandboxProfile::parse("version = 1\nname = \"x\"\n", Path::new("<t>")).expect("parses");
        let plain = strings(&profile, &LaunchInputs::preview());
        let inputs = LaunchInputs {
            agent_files: vec![
                (40, PathBuf::from("/etc/humanitl/opencode/opencode.json")),
                (41, PathBuf::from("/etc/humanitl/opencode/models.json")),
            ],
            ..LaunchInputs::preview()
        };
        let with = strings(&profile, &inputs);

        assert_eq!(with.len(), plain.len() + 6, "two files, three words each");
        let config = window_at(
            &with,
            &[
                "--ro-bind-data",
                "40",
                "/etc/humanitl/opencode/opencode.json",
            ],
        )
        .expect("the config is in the line");
        let models = window_at(
            &with,
            &["--ro-bind-data", "41", "/etc/humanitl/opencode/models.json"],
        )
        .expect("the catalog is in the line");
        let last_mask = window_at(
            &with,
            &[
                "--ro-bind-data",
                &(PREVIEW_MASK_FD_FIRST + 1).to_string(),
                "/work/.git/config",
            ],
        )
        .expect("the masks are in the line");
        let clearenv = with
            .iter()
            .position(|arg| arg == "--clearenv")
            .expect("--clearenv is in the line");
        assert!(last_mask < config, "adapter files come after the masks");
        assert!(config < models, "the order is the order of the list");
        assert!(models < clearenv, "adapter files come before --clearenv");
    }

    /// Die Wurzel wird genau einmal nur lesbar, nach der letzten Einhängung
    /// und vor `--clearenv`; danach hängt nichts mehr etwas ein.
    #[test]
    fn the_root_is_remounted_read_only_after_every_mount() {
        let profile =
            SandboxProfile::parse("version = 1\nname = \"x\"\n", Path::new("<t>")).expect("parses");
        let inputs = LaunchInputs {
            agent_files: vec![(40, PathBuf::from("/etc/opencode/opencode.json"))],
            ..LaunchInputs::preview()
        };
        let args = strings(&profile, &inputs);
        let root = window_at(&args, &["--remount-ro", "/"]).expect("the root is remounted");
        assert_eq!(
            args.windows(2)
                .filter(|pair| pair[0] == "--remount-ro" && pair[1] == "/")
                .count(),
            1
        );
        let file = window_at(
            &args,
            &["--ro-bind-data", "40", "/etc/opencode/opencode.json"],
        )
        .expect("the agent file is in the line");
        let clearenv = args.iter().position(|arg| arg == "--clearenv").unwrap();
        assert!(file < root && root < clearenv, "{args:?}");
        let mounting = [
            "--bind",
            "--ro-bind",
            "--bind-fd",
            "--ro-bind-fd",
            "--ro-bind-data",
            "--tmpfs",
            "--dir",
            "--overlay",
            "--symlink",
        ];
        assert!(
            args[root + 2..clearenv]
                .iter()
                .all(|arg| !mounting.contains(&arg.as_str())),
            "nothing is mounted after the root turned read-only: {args:?}"
        );
    }

    /// Beim Start trägt jede Maske ihren eigenen Deskriptor; fehlt einer,
    /// steht `-1` da, und `bwrap` verweigert den Start, statt einen fremden
    /// Deskriptor zu lesen.
    #[test]
    fn each_mask_takes_its_own_descriptor_and_a_missing_one_is_minus_one() {
        let profile =
            SandboxProfile::parse("version = 1\nname = \"x\"\n", Path::new("<t>")).expect("parses");
        let args = strings(
            &profile,
            &LaunchInputs {
                masks: MaskFds::Each(vec![40]),
                identity: Some(IdentityFds {
                    passwd: 30,
                    group: 31,
                    hosts: 32,
                }),
                report_fd: None,
                status_fd: None,
                present_under_work: None,
                agent_files: Vec::new(),
                work_dir: None,
                extra_ro: Vec::new(),
                extra_rw: Vec::new(),
                session_ro: Vec::new(),
                agent_program: None,
                controlling_terminal: false,
                control_fd: None,
                control_stream_fd: None,
                overlay: None,
                pins_fd: None,
                depot: DepotInputs::default(),
                trust_targets: None,
                retargets: std::collections::BTreeMap::new(),
            },
        );
        assert!(window_at(&args, &["--ro-bind-data", "40", "/work/.envrc"]).is_some());
        assert!(window_at(&args, &["--ro-bind-data", "-1", "/work/.git/config"]).is_some());
        assert!(window_at(&args, &["--ro-bind-data", "30", "/etc/passwd"]).is_some());
        assert!(window_at(&args, &["--ro-bind-data", "32", "/etc/hosts"]).is_some());
    }

    /// Weder Profil noch Sitzung können die Variablen des Shims
    /// überschreiben, und die Sitzung gewinnt über das Profil.
    #[test]
    fn the_shim_variables_win_over_the_profile_and_the_session() {
        let profile = SandboxProfile::parse(
            "version = 1\nname = \"x\"\n[env]\nHUMANITL_SECCOMP_FAMILIES = \"AF_UNIX,AF_PACKET\"\nHTTP_PROXY = \"http://profile\"\nZZZ = \"1\"\n",
            Path::new("<t>"),
        )
        .expect("parses");
        let mut ctx = context();
        ctx.session_env = vec![
            ("HUMANITL_SESSION".to_owned(), "0198-abc".to_owned()),
            ("HTTP_PROXY".to_owned(), "http://127.0.0.1:3128".to_owned()),
            (
                "HUMANITL_SECCOMP_FAMILIES".to_owned(),
                "AF_PACKET".to_owned(),
            ),
        ];
        let env = profile.effective_env(&ctx, None);
        let get = |key: &str| {
            env.iter()
                .find(|(k, _)| k == key)
                .map_or_else(|| panic!("{key} missing"), |(_, v)| v.as_str())
        };
        // Der Shim gewinnt über beide.
        assert_eq!(get("HUMANITL_SECCOMP_FAMILIES"), "AF_INET,AF_INET6");
        // Die Sitzung gewinnt über das Profil.
        assert_eq!(get("HTTP_PROXY"), "http://127.0.0.1:3128");
        // Und was nur die Sitzung kennt, kommt an.
        assert_eq!(get("HUMANITL_SESSION"), "0198-abc");
        let keys: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        assert_eq!(keys, sorted, "alphabetical, shim variables included");
        assert_eq!(keys.last(), Some(&"ZZZ"));
    }

    /// Die Identität kommt aus dem Profil und der Kennung des Launchers, nie
    /// vom Host: ein `USER`, der kein Name ist, fällt auf `agent` zurück.
    #[test]
    fn identity_files_name_the_profile_user_with_the_launchers_ids() {
        let profile =
            SandboxProfile::parse("version = 1\nname = \"x\"\n", Path::new("<t>")).expect("parses");
        let files = profile.identity_files(1000, 1000);
        assert_eq!(
            files.passwd,
            "agent:x:1000:1000:agent:/home/agent:/bin/sh\n"
        );
        assert_eq!(files.group, "agent:x:1000:\n");
        assert_eq!(files.hosts, "127.0.0.1 localhost sandbox\n");

        let profile = SandboxProfile::parse(
            "version = 1\nname = \"x\"\n[env]\nUSER = \"dev.1\"\nHOME = \"/srv/dev\"\n",
            Path::new("<t>"),
        )
        .expect("parses");
        let files = profile.identity_files(1001, 100);
        assert_eq!(files.passwd, "dev.1:x:1001:100:dev.1:/srv/dev:/bin/sh\n");
        assert_eq!(files.group, "dev.1:x:100:\n");

        let profile = SandboxProfile::parse(
            "version = 1\nname = \"x\"\n[env]\nUSER = \"root:x:0\"\nHOME = \"relative\"\n",
            Path::new("<t>"),
        )
        .expect("parses");
        assert_eq!(profile.user_name(), "agent");
        assert_eq!(profile.home_dir(), "/home/agent");
        assert!(!profile.identity_files(1, 1).passwd.contains("root"));
    }

    /// Beim Start bindet `bwrap` die geöffneten Deskriptoren, nie den Pfad
    /// (HUM-263); ohne Deskriptor, in der Vorschau, steht der Pfad da.
    #[test]
    fn opened_sources_are_bound_by_descriptor_and_the_preview_by_path() {
        let profile = SandboxProfile::parse(
            "version = 1\nname = \"x\"\n[mounts]\nextra_ro = [\"/opt/tools\"]\nextra_rw = [\"/srv/data\"]\n",
            Path::new("<t>"),
        )
        .expect("parses");
        let preview = strings(&profile, &LaunchInputs::preview());
        assert!(window_at(&preview, &["--bind", "/home/u/proj", "/work"]).is_some());
        assert!(window_at(&preview, &["--ro-bind", "/opt/tools", "/opt/tools"]).is_some());
        assert!(window_at(&preview, &["--bind", "/srv/data", "/srv/data"]).is_some());

        let by_fd = strings(
            &profile,
            &LaunchInputs {
                work_dir: Some(SourceFd::BindFd(50)),
                extra_ro: vec![SourceFd::BindFd(51)],
                extra_rw: vec![SourceFd::BindFd(52)],
                ..LaunchInputs::preview()
            },
        );
        assert!(
            window_at(&by_fd, &["--bind-fd", "50", "/work"]).is_some(),
            "{by_fd:?}"
        );
        assert!(window_at(&by_fd, &["--ro-bind-fd", "51", "/opt/tools"]).is_some());
        assert!(window_at(&by_fd, &["--bind-fd", "52", "/srv/data"]).is_some());
        for path in ["/home/u/proj", "/opt/tools", "/srv/data"] {
            assert_eq!(
                by_fd.iter().filter(|arg| *arg == path).count(),
                usize::from(path != "/home/u/proj"),
                "{path} appears only as a destination: {by_fd:?}"
            );
        }

        let mut ctx = context();
        ctx.work_mode = WorkMode::Ro;
        let proc_self: Vec<String> = profile
            .to_bwrap_args(
                &ctx,
                &LaunchInputs {
                    work_dir: Some(SourceFd::ProcSelf(50)),
                    extra_ro: vec![SourceFd::ProcSelf(51)],
                    ..LaunchInputs::preview()
                },
            )
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(
            window_at(&proc_self, &["--ro-bind", "/proc/self/fd/50", "/work"]).is_some(),
            "{proc_self:?}"
        );
        assert!(window_at(&proc_self, &["--ro-bind", "/proc/self/fd/51", "/opt/tools"]).is_some());
        assert!(
            window_at(&proc_self, &["--bind", "/srv/data", "/srv/data"]).is_some(),
            "a missing descriptor falls back to the path, as in the preview"
        );
    }

    /// A disposable sandbox (HUM-350): the opened project folder is the
    /// lower layer of an overlay at `/work`, the masks and the tmpfs under
    /// `/work` come after it, and `mounts.extra_rw` is mounted read-only.
    #[test]
    fn a_disposable_sandbox_mounts_the_project_as_the_lower_layer() {
        let profile = SandboxProfile::parse(
            "version = 1\nname = \"x\"\n[mounts]\nextra_rw = [\"/srv/data\"]\ntmpfs = [\"/tmp\", \"/dev/shm\", \"/work/.git/hooks\"]\n",
            Path::new("<t>"),
        )
        .expect("parses");
        let overlay = crate::disposable::OverlayDirs {
            upper: PathBuf::from("/run/user/1000/humanitl/disposable/l/upper"),
            work: PathBuf::from("/run/user/1000/humanitl/disposable/l/work"),
        };
        let args = strings(
            &profile,
            &LaunchInputs {
                work_dir: Some(SourceFd::BindFd(50)),
                extra_rw: vec![SourceFd::BindFd(52)],
                ..LaunchInputs::preview()
            }
            .with_overlay(Some(overlay.clone())),
        );
        let at = window_at(
            &args,
            &[
                "--overlay-src",
                "/proc/self/fd/50",
                "--overlay",
                "/run/user/1000/humanitl/disposable/l/upper",
                "/run/user/1000/humanitl/disposable/l/work",
                "/work",
            ],
        )
        .unwrap_or_else(|| panic!("no overlay at /work: {args:?}"));
        assert!(
            !args.iter().any(|arg| arg == "--bind-fd" || arg == "--bind"),
            "nothing writable from the host: {args:?}"
        );
        assert!(window_at(&args, &["--ro-bind-fd", "52", "/srv/data"]).is_some());
        let hooks = window_at(&args, &["--tmpfs", "/work/.git/hooks"]).expect("hooks tmpfs");
        assert!(hooks > at, "the tmpfs under /work lies on the overlay");
        let mask = window_at(&args, &["--ro-bind-data", "16", "/work/.git/config"])
            .or_else(|| window_at(&args, &["--ro-bind-data", "15", "/work/.git/config"]));
        assert!(
            mask.is_some_and(|mask| mask > at),
            "the masks lie on the overlay: {args:?}"
        );

        // The preview names the folder by its path.
        let preview = strings(
            &profile,
            &LaunchInputs::preview().with_overlay(Some(overlay)),
        );
        assert!(window_at(&preview, &["--overlay-src", "/home/u/proj"]).is_some());
    }

    /// Die Einhängungen der Zeile als `(Art, Ziel)`, gelesen aus den Flags bis
    /// zum ersten `--`. Nur dieser Test liest die Flags; die Tabelle selbst
    /// entsteht beim Übersetzen (HUM-429).
    fn bind_flags(args: &[std::ffi::OsString]) -> Vec<(super::PolicyMode, PathBuf)> {
        use super::PolicyMode;
        let args: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let mut found = Vec::new();
        let mut index = 0;
        while index < args.len() && args[index] != "--" {
            let (mode, dst_at, width) = match args[index].as_str() {
                "--ro-bind" | "--ro-bind-fd" => (PolicyMode::ReadOnly, 2, 3),
                "--bind" | "--bind-fd" => (PolicyMode::ReadWrite, 2, 3),
                "--ro-bind-data" => (PolicyMode::Masked, 2, 3),
                "--symlink" => (PolicyMode::Symlink, 2, 3),
                "--tmpfs" => (PolicyMode::Tmpfs, 1, 2),
                "--proc" => (PolicyMode::Proc, 1, 2),
                "--dev" => (PolicyMode::Dev, 1, 2),
                // `--overlay UPPER WORK DST`: das Projekt, nur lesbar vom
                // Rechner aus.
                "--overlay" => (PolicyMode::ReadOnly, 3, 4),
                _ => {
                    index += 1;
                    continue;
                }
            };
            found.push((mode, PathBuf::from(&args[index + dst_at])));
            index += width;
        }
        found
    }

    /// Die Fälle, in denen jede Art von Einhängung vorkommt: Vorschau mit
    /// Dateien des Adapters, gebundenem Programm und Erweiterungen, ein
    /// Start mit Deskriptoren und fehlenden Pfaden unter `/work`, eine
    /// Wegwerf-Sandbox, ein nur lesbares Projekt.
    fn every_kind_of_line() -> Vec<(SessionContext, LaunchInputs)> {
        let mut ctx = context();
        ctx.files = vec![crate::agent::SandboxFile {
            dst: PathBuf::from("/etc/humanitl/opencode/models.json"),
            content: Vec::new(),
            mode: 0o444,
            secret: false,
            text: true,
        }];
        ctx.agent_program = Some(crate::agent::AgentProgram::new(
            PathBuf::from("/home/u/.local/bin/opencode"),
            std::ffi::OsStr::new("opencode"),
        ));
        let preview =
            LaunchInputs::preview_with_agent_files(ctx.files.iter().map(|file| file.dst.clone()));
        let started = LaunchInputs {
            masks: MaskFds::Each(vec![30, 31]),
            present_under_work: Some(BTreeSet::from([PathBuf::from("/work/.envrc")])),
            work_dir: Some(SourceFd::BindFd(50)),
            extra_ro: vec![SourceFd::ProcSelf(51)],
            extra_rw: vec![SourceFd::BindFd(52)],
            session_ro: vec![(SourceFd::BindFd(53), PathBuf::from("/tests/escape"))],
            agent_program: Some(SourceFd::BindFd(54)),
            ..preview.clone()
        };
        let overlay = crate::disposable::OverlayDirs {
            upper: PathBuf::from("/run/user/1000/humanitl/disposable/l/upper"),
            work: PathBuf::from("/run/user/1000/humanitl/disposable/l/work"),
        };
        let mut read_only = ctx.clone();
        read_only.work_mode = WorkMode::Ro;
        vec![
            (ctx.clone(), preview.clone()),
            (ctx.clone(), started.clone()),
            (ctx.clone(), started.with_overlay(Some(overlay.clone()))),
            (ctx, preview.clone().with_overlay(Some(overlay))),
            (read_only, preview),
        ]
    }

    fn profiles() -> Vec<SandboxProfile> {
        let mut default = SandboxProfile::parse(
            include_str!("../../../../profiles/sandbox/default.toml"),
            Path::new("default.toml"),
        )
        .expect("the bundled profile parses");
        default.mounts.extra_ro.push(PathBuf::from("/opt/tools"));
        default.mounts.extra_rw.push(PathBuf::from("/srv/data"));
        let test = SandboxProfile::parse(
            include_str!("../../../../profiles/sandbox/test.toml"),
            Path::new("test.toml"),
        )
        .expect("the test profile parses");
        vec![default, test]
    }

    /// Jede Zeile der Tabelle hat ihr Bind-Flag in der Zeile, mit Ziel und
    /// Art, und jedes Bind-Flag hat seine Zeile, in derselben Reihenfolge
    /// (HUM-429). Das ersetzt den Parser, mit dem der Daemon die Tabelle bis
    /// dahin aus der Zeile las, durch einen Vergleich in beide Richtungen:
    /// Eine Einhängung, die ihre Zeile vergisst, oder eine Zeile ohne
    /// Einhängung färbt ihn rot.
    #[test]
    fn every_bind_flag_has_a_row_and_every_row_a_bind_flag() {
        for profile in profiles() {
            for (ctx, inputs) in every_kind_of_line() {
                let line = profile.to_bwrap_line(&ctx, &inputs);
                assert_eq!(line.args, profile.to_bwrap_args(&ctx, &inputs));
                let rows: Vec<(super::PolicyMode, PathBuf)> = line
                    .policy
                    .iter()
                    .map(|row| (row.mode, row.target.clone()))
                    .collect();
                assert_eq!(
                    rows,
                    bind_flags(&line.args),
                    "profile {}, inputs {inputs:?}",
                    profile.name
                );
            }
        }
    }

    /// Die Quelle einer Zeile ist ein Pfad auf dem Rechner, nie ein
    /// Deskriptor; Masken, tmpfs und Verweise haben keine, und das Ziel eines
    /// Verweises steht im eigenen Feld.
    #[test]
    fn a_row_names_the_host_path_and_never_a_descriptor() {
        use super::{PolicyMode, PolicyOrigin};
        let profile = profiles().remove(0);
        let (ctx, inputs) = every_kind_of_line().remove(1);
        let line = profile.to_bwrap_line(&ctx, &inputs);
        let row = |target: &str| {
            line.policy
                .iter()
                .find(|row| row.target == Path::new(target))
                .unwrap_or_else(|| panic!("no row for {target}"))
        };
        assert_eq!(
            row("/work").source.as_deref(),
            Some(Path::new("/home/u/proj"))
        );
        assert_eq!(row("/work").origin, PolicyOrigin::Session);
        assert_eq!(
            row("/opt/tools").source.as_deref(),
            Some(Path::new("/opt/tools"))
        );
        assert_eq!(row("/opt/tools").origin, PolicyOrigin::User);
        assert_eq!(
            row("/etc/humanitl/opencode/models.json").origin,
            PolicyOrigin::Adapter
        );
        assert_eq!(row("/work/.envrc").mode, PolicyMode::Masked);
        assert_eq!(row("/work/.envrc").source, None);
        let bin = row("/bin");
        assert_eq!(bin.mode, PolicyMode::Symlink);
        assert_eq!(bin.source, None);
        assert_eq!(bin.link.as_deref(), Some(Path::new("usr/bin")));
        for row in &line.policy {
            let source = row.source.as_deref().map(Path::to_string_lossy);
            assert!(
                source
                    .as_deref()
                    .is_none_or(|text| !text.contains("/proc/self/fd")),
                "{row:?}"
            );
        }
    }

    /// Die Stellen der Umgebungswerte zeigen auf den Wert hinter
    /// `--setenv KEY`, für jede Variable der Zeile.
    #[test]
    fn the_env_positions_point_at_the_values() {
        let profile = profiles().remove(0);
        let ctx = context();
        let line = profile.to_bwrap_line(&ctx, &LaunchInputs::preview());
        let env = profile.effective_env(&ctx, Some(10));
        assert_eq!(line.env_values.len(), env.len());
        for ((key, index), (env_key, value)) in line.env_values.iter().zip(&env) {
            assert_eq!(key, env_key);
            assert_eq!(line.args[index - 2], "--setenv");
            assert_eq!(line.args[index - 1].to_string_lossy(), key.as_str());
            assert_eq!(line.args[*index].to_string_lossy(), value.as_str());
        }
    }

    fn bundled() -> SandboxProfile {
        SandboxProfile::parse(
            include_str!("../../../../profiles/sandbox/default.toml"),
            Path::new("default.toml"),
        )
        .expect("the bundled profile parses")
    }

    fn with_env(pairs: &[(&str, &str)]) -> SessionContext {
        let mut ctx = context();
        ctx.session_env = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        ctx
    }

    fn tmpfs_rows(line: &super::BwrapLine) -> Vec<PathBuf> {
        line.policy
            .iter()
            .filter(|row| row.mode == crate::launcher::PolicyMode::Tmpfs)
            .map(|row| row.target.clone())
            .collect()
    }

    /// Ein `HOME` unter keiner Einhängung bekommt ein eigenes tmpfs, mit
    /// Zeile in der Tabelle, vor den Dateien des Adapters und vor der nur
    /// lesbaren Wurzel; ein `XDG_CONFIG_HOME` darunter kein zweites, eines
    /// außerhalb ein eigenes. Das Home des Profils bekommt keines dazu.
    ///
    /// Mutationsbeweis: ohne das tmpfs in `to_bwrap_line` oder mit
    /// `DirPlace::Own` als `Writable` wird dieser Test rot.
    #[test]
    fn a_home_outside_every_mount_gets_its_own_tmpfs_before_the_adapter_files() {
        let profile = bundled();
        let plain = profile.to_bwrap_line(&context(), &LaunchInputs::preview());
        let inputs = LaunchInputs {
            agent_files: vec![(
                40,
                PathBuf::from("/home/other/.config/opencode/opencode.json"),
            )],
            ..LaunchInputs::preview()
        };
        let ctx = with_env(&[
            ("HOME", "/home/other"),
            ("XDG_CONFIG_HOME", "/home/other/.config"),
        ]);
        let line = profile.to_bwrap_line(&ctx, &inputs);
        let args: Vec<String> = line
            .args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let home = window_at(&args, &["--tmpfs", "/home/other"]).expect("the home is mounted");
        let file = window_at(&args, &["--ro-bind-data", "40"]).expect("the file is mounted");
        let root = window_at(&args, &["--remount-ro", "/"]).expect("the root is remounted");
        assert!(home < file && file < root, "{args:?}");
        let mut expected = tmpfs_rows(&plain);
        expected.push(PathBuf::from("/home/other"));
        assert_eq!(tmpfs_rows(&line), expected, "one tmpfs more, the home's");
        profile
            .check_agent_dirs(&ctx, &inputs)
            .expect("a home under /home is fine");

        let apart = with_env(&[("HOME", "/home/other"), ("XDG_CONFIG_HOME", "/opt/config")]);
        let line = profile.to_bwrap_line(&apart, &LaunchInputs::preview());
        let tmpfs = tmpfs_rows(&line);
        assert!(tmpfs.contains(&PathBuf::from("/home/other")), "{tmpfs:?}");
        assert!(tmpfs.contains(&PathBuf::from("/opt/config")), "{tmpfs:?}");

        let inside = with_env(&[("HOME", "/tmp/home")]);
        assert_eq!(
            tmpfs_rows(&profile.to_bwrap_line(&inside, &LaunchInputs::preview())),
            tmpfs_rows(&plain),
            "a home under /tmp needs no mount of its own"
        );
    }

    /// Eine beschreibbare Einhängung, die der Plan schon hat, gilt auch unter
    /// `/run`: so liegt das Wartungs-Home des Depots. Ohne sie bleibt der Ort
    /// verweigert.
    ///
    /// Mutationsbeweis: prüft `dir_place` die geschützten Orte vor den
    /// Einhängungen, wird dieser Test rot.
    #[test]
    fn a_home_on_a_planned_writable_mount_is_accepted_below_a_protected_place() {
        let home = crate::agent::depot::maintenance::MAINTENANCE_HOME_DST;
        let ctx = with_env(&[("HOME", home)]);
        let inputs = LaunchInputs::preview();
        bundled()
            .check_agent_dirs(&ctx, &inputs)
            .expect_err("no mount there yet");

        let mut profile = bundled();
        profile.mounts.extra_rw.push(PathBuf::from(home));
        profile
            .check_agent_dirs(&ctx, &inputs)
            .expect("the planned mount is writable");
        assert_eq!(
            tmpfs_rows(&profile.to_bwrap_line(&ctx, &inputs)),
            tmpfs_rows(&profile.to_bwrap_line(&context(), &inputs)),
            "no tmpfs covers the planned mount"
        );
    }

    /// Ein `HOME` oder `XDG_CONFIG_HOME` an einem Ort, den die Sandbox nur
    /// lesbar hält, bekommt nie ein tmpfs, und der Start wird mit
    /// `SANDBOX_006` verweigert, der Grund steht im Befund.
    ///
    /// Mutationsbeweis: ohne `PROTECTED_DIRS` oder ohne die Prüfung auf eine
    /// darunterliegende Einhängung wird dieser Test rot.
    #[test]
    fn a_home_in_a_protected_place_is_refused_and_never_mounted() {
        let profile = bundled();
        let plain = tmpfs_rows(&profile.to_bwrap_line(&context(), &LaunchInputs::preview()));
        for (var, dir) in [
            ("HOME", "/etc/agent"),
            ("HOME", "/usr/local/agent"),
            ("HOME", "/run/humanitl/agent"),
            ("HOME", "/proc/agent"),
            ("HOME", "/"),
            ("HOME", "/home"),
            ("HOME", "relative/home"),
            ("HOME", "/home/../etc"),
            ("XDG_CONFIG_HOME", "/etc/xdg"),
        ] {
            let ctx = with_env(&[(var, dir)]);
            let line = profile.to_bwrap_line(&ctx, &LaunchInputs::preview());
            assert_eq!(tmpfs_rows(&line), plain, "{var}={dir} gets no mount");
            let refused = profile
                .check_agent_dirs(&ctx, &LaunchInputs::preview())
                .expect_err(dir);
            assert_eq!(refused.code, super::SANDBOX_006, "{var}={dir}");
            assert!(
                refused.why.contains(var) && refused.why.contains(dir),
                "{}",
                refused.why
            );
        }

        let mut read_only = with_env(&[("HOME", "/work/.home")]);
        read_only.work_mode = WorkMode::Ro;
        profile
            .check_agent_dirs(&read_only, &LaunchInputs::preview())
            .expect_err("a home in a read-only project folder");
        profile
            .check_agent_dirs(
                &with_env(&[("HOME", "/work/.home")]),
                &LaunchInputs::preview(),
            )
            .expect("a home in a writable project folder");
    }
}
