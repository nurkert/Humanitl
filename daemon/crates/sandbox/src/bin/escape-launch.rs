//! Der Starter des Escape-Harness (HUM-006, auf HUM-011 umgestellt).
//!
//! Das Harness braucht etwas, das es aufrufen kann. Dieses Binary ist genau
//! das und nicht mehr: es liest ein Sandbox-Profil mit
//! [`SandboxProfile::load_validated`] gegen die [`MountPolicy`] aus
//! `humanitl_config::Paths`, plant und startet mit dem echten
//! [`BwrapBackend`] über den Port [`SandboxBackend`] als [`Backend`] mit
//! [`LaunchOptions`] (derselbe Weg, den der Daemon nimmt) und endet mit dem
//! Status der Sandbox. Es gibt hier keine zweite Übersetzung des Profils:
//! was die Oberfläche unter „Sandbox" anzeigt, ist Argument für Argument das,
//! was hier startet.
//!
//! ```text
//! escape-launch --profile profiles/sandbox/test.toml \
//!               --tests-dir tests/escape \
//!               --work target/escape/work \
//!               --state target/escape/state \
//!               -- /bin/sh /tests/escape/esc-1-sockets.sh
//! ```
//!
//! # Was das Harness bereitstellt, bevor Daemon und Proxy existieren
//!
//! - **Der Proxy-Socket.** Ohne `--proxy-socket` bindet der Starter einen
//!   Platzhalter, einen gebundenen, unbenutzten Unix-Socket, dort, wo
//!   `humanitl_config::Paths::proxy_socket` ihn erwartet, mit
//!   `XDG_RUNTIME_DIR` auf `<state>/runtime` umgebogen, damit kein laufender
//!   Daemon berührt wird. ESC-2 zählt damit genau einen Socket, den Proxy;
//!   ESC-3 sieht hinter ihm niemanden, bis HUM-015 den Proxy liefert.
//! - **Das CA-Zertifikat.** Ohne `--ca-cert` eine leere Datei unter `<state>`.
//! - **Der Shim.** `--shim FILE`, sonst `humanitl-shim` neben diesem Binary
//!   (derselbe `target/debug`). Ein Shim, der ohne Argumente nicht mit 125
//!   endet (der Gebrauchsfehler des Vertrags in `humanitl_sandbox::bridge_env`),
//!   ist ein Platzhalter aus Sprint 0 und zählt nicht.
//!
//! # Zwei Eingriffe in die Argumentliste, beide befristet
//!
//! 1. **Das Testverzeichnis.** `profiles/sandbox/test.toml` nennt in
//!    `mounts.extra_ro` den Pfad `/tests/escape`. Der ist ein Platzhalter: er
//!    steht für den Ort in der Sandbox, nicht für einen Ort auf dem Host. Mit
//!    `--tests-dir` wird dieser eine Bind auf das echte Verzeichnis des
//!    Arbeitsbaums gezogen. Das umgeht die Mount-Allowlist bewusst, genau
//!    wie das Projektverzeichnis: beides kommt aus der Sitzung, nicht aus dem
//!    Profil (siehe [`humanitl_sandbox::MountPolicy`]). Seit HUM-263 öffnet
//!    der Plan jede Quelle aus `mounts.extra_ro` und lehnt einen Platzhalter
//!    ab, den es auf dem Host nicht gibt; deshalb kommt der Platzhalter vor dem
//!    Planen aus dem Profil, und das Verzeichnis geht als nur lesbarer Bind der
//!    Sitzung an das Backend (`LaunchOptions::session_ro`): geöffnet,
//!    gegen die `MountPolicy` geprüft und per Deskriptor gebunden, an
//!    derselben Stelle der Zeile, vor dem Bind des Projektordners. Ohne
//!    brauchbaren Shim und mit `bwrap` vor 0.10 startet der Starter nicht,
//!    weil dann niemand den Deskriptor des Projektordners schließt.
//! 2. **Ohne Shim.** Fehlt ein brauchbarer Shim (nicht gebaut, oder ein
//!    Platzhalter), bekommt der Plan einen Platzhalter-Shim, und Bind und Präfix
//!    werden anschließend aus der Liste entfernt, sodass der Befehl direkt
//!    hinter dem ersten `--` steht. Findet sich die erwartete Form nicht,
//!    bricht der Starter mit [`LaunchError::Harness`] ab, statt eine halb
//!    zusammengestrichene Kommandozeile zu starten. Alles, was vom Filter
//!    abhängt, ist dann rot, und der Starter sagt es auf stderr.
//!
//! # Exit-Codes
//!
//! - `0` — `--print-argv` oder `--help`, es wurde nichts gestartet; sonst der
//!   Status der Sandbox (Signal: 128 + Nummer).
//! - `2` — die Kommandozeile des Starters selbst ist unbrauchbar
//!   (`SANDBOX_012`); die Gebrauchsanweisung steht auf stderr.
//! - `3` — die Sandbox ließ sich nicht starten, oder sie lief ohne belegte
//!   Isolation und wurde deshalb sofort beendet. Der Befund steht als
//!   [`Diagnostic`] auf stderr: `SANDBOX_001` (kein `bwrap`), `SANDBOX_002`
//!   (zu alt), `SANDBOX_003` (keine Nutzer-Namensräume),
//!   `CONFIG_001`/`CONFIG_003`/`SANDBOX_006`/`SANDBOX_007` (Profil),
//!   `SANDBOX_005`/`SANDBOX_011`/`SANDBOX_012` (Start),
//!   `SANDBOX_013`/`SANDBOX_014`/`SANDBOX_015`/`SANDBOX_016` (Isolation-Check
//!   ohne Bericht oder rot), und für die Vorbedingungen des Harness selbst
//!   `SANDBOX_010` (die Argumentliste hat nicht mehr die Form aus HUM-010)
//!   oder `SANDBOX_011` (ein Platzhalter ließ sich nicht anlegen).
//!
//! Der Starter beendet die Sandbox damit, sobald eine Garantie nicht belegt
//! ist — **er verhindert den Befehl nicht.** Der Shim erzwingt nichts: Er
//! schreibt seine Prüfzeilen und `exec`t den Befehl unmittelbar danach
//! (HUM-012, CONVENTIONS 4.12), und der Wirt liest den Bericht erst danach.
//! Zwischen dem `exec` und dem `SIGKILL` liegt ein Fenster, in dem der Befehl
//! läuft und die Brücke steht; die obere Schranke ist `REPORT_TIMEOUT` (5 s)
//! plus zweimal `KILL_GRACE` (je 5 s), weil dieser Starter mit `SIGTERM`
//! beginnt. Derselbe Bau steht im Daemon und in `humanitl sandbox run`
//! (`docs/THREAT-MODEL.md` K-15, `docs/SECURITY.md` Abschnitt 10, Punkt 6b).
//! Für die Escape-Tests genügt das: Sie messen von innen, in genau dieser
//! Sandbox. Als Beleg dafür, dass ein roter Check einen Befehl verhindert,
//! taugt der Starter nicht.
//!
//! `run.sh` unterscheidet daran „die Sandbox lief gar nicht" von „die Sandbox
//! lief und eine Probe ist durchgekommen".
//!
//! # Je Backend (HUM-435)
//!
//! Eine Stufe ist erst zulässig, wenn `tests/escape/` gegen sie grün ist
//! (BACKLOG.md 9.1). Vor ihrer Zulassung lehnt `humanitl sandbox run` sie mit
//! `SANDBOX_048` ab; die Suite startet sie deshalb hier, mit
//! `--backend <name>` über `Backend::detect_unadmitted`. Dieses Binary gibt es
//! nur mit dem Feature `unadmitted-backends` (`required-features` in
//! `Cargo.toml`), und weder `humanitld` noch `humanitl` bauen mit ihm; die
//! Umgehung ist also ein Argument im Code der Suite, nie ein Schlüssel.
//! `tests/escape/run.sh` wählt den Weg über `HUMANITL_ESCAPE_BACKEND`:
//! `bwrap` (die Vorgabe) über `humanitl sandbox run`, jede andere Stufe über
//! diesen Starter, mit dem Proxy-Socket, der CA und dem Bundle des Daemons
//! des Laufs.
//!
//! Für eine andere Stufe als bwrap gilt zweierlei anders: Ohne brauchbaren
//! Shim startet nichts (nur die Argumentliste von bwrap kennt das Harness
//! gut genug, um den Shim herauszunehmen, und ohne ihn ist keine Garantie
//! belegt), und jede Sitzung bekommt eine eigene Kennung, weil der Name des
//! Containers sie trägt. Nach dem Ende druckt der Starter wie
//! `humanitl sandbox run` die verweigerten Sockets
//! ([`humanitl_sandbox::Refusal::summary_line`]), damit
//! `tests/escape/refusals-proof.sh` unter jedem Backend dieselbe Zeile liest.

#![forbid(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use humanitl_config::{DIR_MODE, Env, FILE_MODE, Paths, SandboxRef, WorkMode};
use humanitl_core::diagnostics::codes::{SANDBOX_010, SANDBOX_011, SANDBOX_012, SANDBOX_013};
use humanitl_core::ids::SessionId;
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_sandbox::{
    BIND_FD_VERSION, BWRAP_BACKEND, Backend, BwrapBackend, EXIT_USAGE as SHIM_EXIT_USAGE,
    GuestRootProbe, IsolationLevel, LaunchOptions, LaunchPlan, MIN_BWRAP_VERSION, MountPolicy,
    OutputChunk, PlanRequest, SHIM_PINS_FD, SandboxBackend, SandboxHandle, SandboxProfile,
    SessionContext, StdioMode, TerminalTransport, Version, with_image_root,
};

/// Exit-Code, wenn die Kommandozeile des Starters selbst unbrauchbar ist.
const EXIT_USAGE: u8 = 2;
/// Exit-Code, wenn die Sandbox gar nicht erst startet.
const EXIT_CANNOT_START: u8 = 3;

/// Der Platzhalter, den `profiles/sandbox/test.toml` in `mounts.extra_ro` nennt.
const TESTS_DIR_DST: &str = "/tests/escape";

/// Der Name des Shim-Binaries neben diesem Starter.
const SHIM_BINARY: &str = "humanitl-shim";

/// Das Bundle des Hosts, das ohne `--ca-bundle` in die Sandbox kommt.
const HOST_CA_BUNDLE: &str = "/etc/ssl/certs/ca-certificates.crt";

/// Wie lange nach dem Ende auf die letzten Zeilen über verweigerte Versuche
/// gewartet wird; derselbe Wert wie in `humanitl sandbox run`.
const REFUSALS_DRAIN: std::time::Duration = std::time::Duration::from_secs(2);

const USAGE: &str = "\
escape-launch — start the escape-test sandbox (HUM-006, HUM-011)

usage:
  escape-launch --profile FILE [options] -- COMMAND [ARG...]

options:
  --profile FILE        sandbox profile, normally profiles/sandbox/test.toml
  --backend NAME        the sandbox backend (default: bwrap); a level that is not
                        admitted yet starts here and only here (HUM-435)
  --image REF           the root of the sandbox is this local image, NAME@sha256:...,
                        under the container engine backend (HUM-439); it is never
                        pulled here, a missing one is SANDBOX_043
  --tests-dir DIR       host directory bound read-only to /tests/escape
  --work DIR            host directory bound to /work (default: STATE/work)
  --state DIR           where placeholders are created (default: TMPDIR/humanitl-escape);
                        XDG_RUNTIME_DIR is pointed at STATE/runtime
  --proxy-socket PATH   the daemon's proxy socket; without it a bound, unused
                        placeholder socket is created where Paths::proxy_socket
                        expects it, so that ESC-2 counts exactly one socket
  --ca-cert FILE        the CA certificate (default: an empty placeholder)
  --ca-bundle FILE      the generated bundle bound over the system trust store
                        (default: the host's own bundle, else an empty placeholder)
  --shim FILE           the humanitl-shim binary (default: next to this binary);
                        without a usable one the shim is removed from the
                        argument list and every seccomp probe stays red
  --test-swap-work      after the plan, rename the work directory and put another
                        one in its place before the start; the start must refuse
                        (SANDBOX_042) or show the checked folder (HUM-437)
  --test-unplanned-mount
                        add a tmpfs on /etc to the plan's line but not to the
                        expected mount table; the start must refuse (SANDBOX_049).
                        Under the kernel level the guest's table loses /dev/pts
                        instead, which the guest mounts all the same
  --test-guest-root-probe CMD
                        kernel level only: the shim in the guest also runs
                        /bin/sh -c CMD as root without a seccomp filter, next to
                        the command (HUM-445)
  --print-argv          print the launch plan, one argument per line, and exit
  -h, --help            this text
";

/// Warum der Starter nicht bis zu `bwrap` gekommen ist.
///
/// Jede Variante trägt einen [`Diagnostic`] mit registriertem Code; die
/// Variante selbst bestimmt den Exit-Code und ob `main` die
/// Gebrauchsanweisung anhängt.
#[derive(Debug)]
enum LaunchError {
    /// Die Kommandozeile des Starters ist unbrauchbar (`SANDBOX_012`); `main`
    /// hängt `USAGE` an und endet mit [`EXIT_USAGE`].
    Usage(Diagnostic),
    /// Eine Vorbedingung des Harness ist nicht erfüllt: die Argumentliste hat
    /// nicht die Form aus HUM-010 (`SANDBOX_010`) oder ein Platzhalter ließ
    /// sich nicht anlegen (`SANDBOX_011`). Endet mit [`EXIT_CANNOT_START`].
    Harness(Diagnostic),
    /// Ein Befund über das Profil, die Maschine oder den Start. Endet mit
    /// [`EXIT_CANNOT_START`].
    Diagnostic(Diagnostic),
}

impl LaunchError {
    /// Der Befund hinter dem Fehler.
    const fn diagnostic(&self) -> &Diagnostic {
        match self {
            Self::Usage(diagnostic) | Self::Harness(diagnostic) | Self::Diagnostic(diagnostic) => {
                diagnostic
            }
        }
    }
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.diagnostic())
    }
}

impl std::error::Error for LaunchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.diagnostic())
    }
}

impl From<Diagnostic> for LaunchError {
    fn from(diagnostic: Diagnostic) -> Self {
        Self::Diagnostic(diagnostic)
    }
}

/// Ein Fehler der Kommandozeile des Starters (`SANDBOX_012`).
fn usage(why: impl Into<String>) -> LaunchError {
    LaunchError::Usage(
        Diagnostic::builder(SANDBOX_012, Severity::Blocking)
            .why(why)
            .build(),
    )
}

/// Die Argumentliste hat nicht die Form, die HUM-010 erzeugt (`SANDBOX_010`).
fn unexpected_argv(why: impl Into<String>) -> LaunchError {
    LaunchError::Harness(
        Diagnostic::builder(SANDBOX_010, Severity::Blocking)
            .why(why)
            .build(),
    )
}

/// Ein Platzhalter ließ sich nicht anlegen (`SANDBOX_011`).
fn placeholder_failed(path: &Path, err: &std::io::Error) -> LaunchError {
    LaunchError::Harness(
        Diagnostic::builder(SANDBOX_011, Severity::Blocking)
            .why(format!("cannot create {}: {err}", path.display()))
            .build(),
    )
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(LaunchError::Usage(diagnostic)) => {
            eprintln!("escape-launch: {diagnostic}\n{USAGE}");
            ExitCode::from(EXIT_USAGE)
        }
        Err(error) => {
            eprintln!("escape-launch: {error}");
            if let Some(FixAction::CopyCommand(command)) = error.diagnostic().fix.as_ref() {
                eprintln!("escape-launch: try: {command}");
            }
            ExitCode::from(EXIT_CANNOT_START)
        }
    }
}

/// Liest die Argumente, plant, startet und wartet.
///
/// Liefert den Exit-Code der Sandbox, oder `0` ohne Start (`--help`,
/// `--print-argv`).
fn run() -> Result<ExitCode, LaunchError> {
    let Some(args) = Args::parse(std::env::args_os().skip(1))? else {
        print!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    };

    let state = absolute(&args.state);
    make_dir(&state)?;

    // Die Politik kommt aus `humanitl_config::Paths`, nie aus `HOME` und
    // `XDG_RUNTIME_DIR` allein: nur so sind `$XDG_CONFIG_HOME/humanitl`,
    // `$XDG_DATA_HOME/humanitl` und der Ersatz des Laufzeitverzeichnisses
    // geschützt (CONVENTIONS.md 4.11). Die Umgebung des Prozesses wird hier
    // genau einmal gelesen; das Laufzeitverzeichnis zeigt auf den
    // Zustand des Harness, damit der Platzhalter-Socket nie den eines
    // laufenden Daemons ersetzt.
    let runtime = state.join("runtime");
    let paths = Paths::new(Env::from_process().with("XDG_RUNTIME_DIR", runtime.to_string_lossy()));
    let policy = MountPolicy::from_paths(&paths);
    let mut profile = SandboxProfile::load_validated(&args.profile, &policy)?;

    let work = args
        .work
        .as_deref()
        .map_or_else(|| state.join("work"), absolute);
    make_dir(&work)?;

    // Der Platzhalter lebt so lange wie dieser Prozess; die Sandbox sieht die
    // gebundene Datei, und dahinter antwortet niemand.
    let (proxy_socket, _placeholder) = if let Some(path) = args.proxy_socket.as_deref() {
        (absolute(path), None)
    } else {
        let path = paths.proxy_socket();
        let listener = bind_placeholder_socket(&path)?;
        (path, Some(listener))
    };
    let (ca_cert, ca_bundle) = ca_sources(&args, &state)?;
    let shim = if let Some(path) = find_shim(args.shim.as_deref()) {
        Shim::Real(path)
    } else {
        let placeholder = state.join("humanitl-shim.placeholder");
        make_file(&placeholder, b"#!/bin/sh\nexit 126\n")?;
        make_executable(&placeholder)?;
        Shim::Placeholder(placeholder)
    };

    // Unter bwrap bleibt die Kennung fest, damit `--print-argv` stabil ist;
    // eine Container-Engine benennt den Container nach ihr, und zwei Läufe
    // hintereinander dürfen sich dort nicht begegnen.
    let session = if args.backend == BWRAP_BACKEND {
        SessionId::nil()
    } else {
        SessionId::new()
    };
    let context = SessionContext {
        session,
        work_src: work,
        work_mode: WorkMode::Rw,
        proxy_socket_src: proxy_socket,
        ca_cert_src: ca_cert,
        ca_bundle_src: ca_bundle,
        // Ohne Daemon gibt es kein Env-Kit; das Profil bringt dieselben Paare
        // unter `[env]` mit (`humanitl_proxy::ca::ENV_KIT`).
        session_env: Vec::new(),
        shim_src: shim.path().to_path_buf(),
        command: args.command.clone(),
        files: Vec::new(),
        agent_depot: humanitl_sandbox::agent::depot::DepotSession::default(),
        agent_program: None,
    };

    let (backend, bwrap_version) = chosen_backend(&args, paths)?;
    refuse_placeholder_off_bwrap(&shim, bwrap_version.is_some())?;
    let mut options = LaunchOptions {
        stdio: StdioMode::Inherit,
        ..LaunchOptions::default()
    };
    let output = kernel_level_options(&args, &backend, &mut options)?;
    bind_tests_dir(&args, &mut profile, &mut options)?;
    if let (false, Some(version)) = (args.print_argv, bwrap_version) {
        refuse_unclosed_descriptors(matches!(shim, Shim::Placeholder(_)), version)?;
    }

    let mut plan = backend.plan(&PlanRequest::new(&profile, &context, &options))?;
    drop(options);

    if let Shim::Placeholder(path) = &shim {
        eprintln!(
            "escape-launch: no usable {SHIM_BINARY} (pass --shim FILE or build HUM-012); running without the shim, every seccomp probe stays red"
        );
        strip_shim(
            &mut plan.argv,
            path,
            &profile.network.shim_dst,
            profile.network.proxy_port,
        )?;
    }

    if args.print_argv {
        for argument in &plan.argv {
            println!("{}", argument.to_string_lossy());
        }
        return Ok(ExitCode::SUCCESS);
    }

    if args.test_unplanned_mount {
        add_unplanned_mount(&backend, &mut plan)?;
    }
    let swapped = if args.test_swap_work {
        Some(SwappedWork::swap(&context.work_src)?)
    } else {
        None
    };
    let result = launch_and_wait(&backend, &plan, &shim, output);
    if let Some(swapped) = swapped {
        swapped.restore()?;
    }
    result
}

/// `--tests-dir`: das Verzeichnis des Arbeitsbaums statt des Platzhalters
/// aus `mounts.extra_ro`, als nur lesbarer Bind der Sitzung.
///
/// # Errors
///
/// Ein Profil, das den Platzhalter nicht nennt.
fn bind_tests_dir(
    args: &Args,
    profile: &mut SandboxProfile,
    options: &mut LaunchOptions,
) -> Result<(), LaunchError> {
    let Some(tests_dir) = args.tests_dir.as_deref().map(absolute) else {
        return Ok(());
    };
    if !take_tests_placeholder(profile) {
        return Err(unexpected_argv(format!(
            "{}: mounts.extra_ro does not name {TESTS_DIR_DST}, so --tests-dir has nothing to point at",
            args.profile.display()
        )));
    }
    options
        .session_ro
        .push((tests_dir, PathBuf::from(TESTS_DIR_DST)));
    Ok(())
}

/// Was die Kernel-Stufe anders braucht (HUM-443, HUM-445): die Probe als
/// Root ohne Filter, nur unter ihr, und die Ausgabe über einen Empfänger.
///
/// Die Kernel-Stufe trägt das Terminal nur als Strom: Kein Deskriptor
/// überquert die Grenze der VM, und ohne Strom bliebe die Ausgabe des
/// Befehls im Gast. Sie kommt über den Empfänger und geht auf die eigene
/// Standardausgabe, damit das Protokoll des Laufs sie zeigt wie unter jedem
/// anderen Backend. Der Plan hält seine eigene Kopie des Senders; der
/// Aufrufer lässt die Optionen nach dem Plan fallen, damit der Faden der
/// Ausgabe mit der Sandbox endet.
///
/// # Errors
///
/// `--test-guest-root-probe` unter einem Backend ohne Gast.
fn kernel_level_options(
    args: &Args,
    backend: &Backend,
    options: &mut LaunchOptions,
) -> Result<Option<std::sync::mpsc::Receiver<OutputChunk>>, LaunchError> {
    let kernel = backend.isolation() == IsolationLevel::Kernel;
    if let Some(probe) = &args.test_guest_root_probe {
        if !kernel {
            return Err(usage(format!(
                "--test-guest-root-probe needs the kernel level; {} has no guest",
                backend.name()
            )));
        }
        options.guest_root_probe = GuestRootProbe::new(probe.clone());
    }
    if !kernel {
        return Ok(None);
    }
    let (sink, output) = std::sync::mpsc::channel();
    options.stdio = StdioMode::Pty {
        cols: 120,
        rows: 40,
    };
    options.terminal = TerminalTransport::Stream;
    options.output_sink = Some(sink);
    Ok(Some(output))
}

/// Startet, prüft die Garantien und wartet.
fn launch_and_wait(
    backend: &Backend,
    plan: &LaunchPlan,
    shim: &Shim,
    output: Option<std::sync::mpsc::Receiver<OutputChunk>>,
) -> Result<ExitCode, LaunchError> {
    let handle = backend.launch(plan)?;
    if backend.name() != BWRAP_BACKEND {
        // Die Kennung der Sitzung, damit das Harness die Prozesse ihrer Unit
        // auf dem Host findet (HUM-445); unter bwrap ist sie fest.
        eprintln!("escape-launch: session {}", plan.session.as_uuid().simple());
    }
    let relay = output.map(|output| {
        std::thread::spawn(move || {
            use std::io::Write as _;
            let mut stdout = std::io::stdout();
            for chunk in output {
                let _ = stdout.write_all(&chunk.bytes);
                let _ = stdout.flush();
            }
        })
    });
    if matches!(shim, Shim::Real(_)) {
        enforce_isolation(backend, &handle)?;
    }
    let status = handle.wait()?;
    // Der Sender gehört den Optionen des Plans; der Faden endet, wenn die
    // Sandbox ihn fallen lässt. Gewartet wird nur kurz, damit eine hängende
    // Ausgabe den Status nicht aufhält.
    if let Some(relay) = relay {
        let deadline = std::time::Instant::now() + REFUSALS_DRAIN;
        while !relay.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    if matches!(shim, Shim::Real(_)) {
        report_refusals(&handle);
    }
    Ok(exit_code_of(status))
}

/// Die Datei im untergeschobenen Ordner von `--test-swap-work`; sieht der
/// Befehl sie, hat die Sandbox den falschen Ordner.
const SWAP_MARKER: &str = "HUMANITL_SWAPPED_FOLDER";

/// `--test-swap-work` (HUM-437): Der geprüfte Projektordner liegt nach dem
/// Plan unter einem anderen Namen, und an seinem Ort steht ein anderer mit
/// der Datei [`SWAP_MARKER`]. Danach kommt alles zurück.
struct SwappedWork {
    work: PathBuf,
    moved: PathBuf,
}

impl SwappedWork {
    fn swap(work: &Path) -> Result<Self, LaunchError> {
        let moved = work.with_extension("humanitl-checked");
        std::fs::rename(work, &moved).map_err(|err| placeholder_failed(&moved, &err))?;
        let swapped = Self {
            work: work.to_path_buf(),
            moved,
        };
        make_dir(work)?;
        mirror(&swapped.moved, work, 3)?;
        make_file(&work.join(SWAP_MARKER), b"swapped\n")?;
        Ok(swapped)
    }

    fn restore(self) -> Result<(), LaunchError> {
        std::fs::remove_dir_all(&self.work).map_err(|err| placeholder_failed(&self.work, &err))?;
        std::fs::rename(&self.moved, &self.work).map_err(|err| placeholder_failed(&self.work, &err))
    }
}

/// Wohin `--test-unplanned-mount` unter einer Engine ein tmpfs legt: ein
/// Verzeichnis, das die leere Wurzel einer Engine schon hat (dort legte sonst
/// die Engine einen Mountpunkt an, der der Sitzung nicht gehört) und das kein
/// Backend selbst einhängt. Ein zweites Ziel auf einem geplanten Punkt lehnt
/// eine Engine schon selbst als doppelt ab.
const UNPLANNED_MOUNT_DST: &str = "/etc";

/// Dasselbe unter bwrap: Dort käme das tmpfs nach allen geplanten
/// Einhängungen und verdeckte unter `/etc` die geprüften Dateien, und der Shim
/// meldete zuerst deren fehlende Pins (`SANDBOX_042`). Ein eigener Punkt in
/// der leeren Wurzel verdeckt nichts; bwrap legt ihn selbst an.
const UNPLANNED_MOUNT_DST_BWRAP: &str = "/humanitl-unplanned";

/// Legt unter `to` dieselben Verzeichnisse und leere Dateien an wie unter
/// `from`, bis `depth` Ebenen tief: Jede Maske des Plans findet ihr Ziel auch
/// im untergeschobenen Ordner, und keine Engine legt dort einen Mountpunkt an.
fn mirror(from: &Path, to: &Path, depth: u32) -> Result<(), LaunchError> {
    let Ok(entries) = std::fs::read_dir(from) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let target = to.join(entry.file_name());
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            make_dir(&target)?;
            if depth > 1 {
                mirror(&entry.path(), &target, depth - 1)?;
            }
        } else if kind.is_file() {
            make_file(&target, b"")?;
        }
    }
    Ok(())
}

/// `--test-unplanned-mount` (HUM-437): ein tmpfs auf `dst` in der Zeile, das
/// die erwartete Tabelle nicht kennt, wie es eine Konfigurationsquelle der
/// Engine hinzufügen könnte.
fn add_unplanned_mount(backend: &Backend, plan: &mut LaunchPlan) -> Result<(), LaunchError> {
    if backend.isolation() == IsolationLevel::Kernel {
        return drop_from_guest_table(plan);
    }
    let (anchor, inserted): (&str, Vec<OsString>) = if backend.name() == BWRAP_BACKEND {
        (
            "--clearenv",
            vec![
                OsString::from("--tmpfs"),
                OsString::from(UNPLANNED_MOUNT_DST_BWRAP),
            ],
        )
    } else {
        // Vor ein festes Flag von `run`, das in jeder Zeile steht, mit leerer
        // Wurzel wie mit einem Abbild (HUM-439); `--rootfs` gibt es nur bei
        // der leeren.
        (
            "--pull=never",
            vec![OsString::from(format!(
                "--mount=type=tmpfs,destination={UNPLANNED_MOUNT_DST}"
            ))],
        )
    };
    let mut at = plan
        .argv
        .iter()
        .position(|arg| arg == anchor)
        .ok_or_else(|| shape_changed(anchor))?;
    // Unter bwrap wird die Wurzel unmittelbar vor `--clearenv` nur lesbar;
    // danach legte bwrap den Punkt nicht mehr an, und die Sitzung endete vor
    // dem Shim. Das tmpfs kommt deshalb davor.
    if at >= 2 && plan.argv[at - 2] == "--remount-ro" && plan.argv[at - 1] == "/" {
        at -= 2;
    }
    plan.argv.splice(at..at, inserted);
    Ok(())
}

/// Was der Gast ohne den Plan einhängt: `/dev/pts`, das der Shim im Gast
/// immer einhängt.
const GUEST_UNPLANNED_POINT: &str = "/dev/pts";

/// `--test-unplanned-mount` unter der Kernel-Stufe (HUM-445): Eine
/// Einhängung in den Gast zu bringen, die der Shim nicht selbst macht, geht
/// nur über ihn. Gleichwertig ist die umgekehrte Richtung: Die erwartete
/// Tabelle im Gastplan verliert einen Eintrag, den der Gast trotzdem hat, und
/// der Vergleich als Multimenge muss ihn als zu viel finden (`SANDBOX_049`).
fn drop_from_guest_table(plan: &LaunchPlan) -> Result<(), LaunchError> {
    let path = plan
        .session_dir
        .as_ref()
        .map(|dir| dir.join("files").join("guest-plan.json"))
        .ok_or_else(|| shape_changed("the session directory of the guest plan"))?;
    let text = std::fs::read_to_string(&path).map_err(|err| placeholder_failed(&path, &err))?;
    let mut guest: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| shape_changed("guest-plan.json"))?;
    let mounts = guest
        .pointer_mut("/pins/mounts")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or_else(|| shape_changed("pins.mounts in guest-plan.json"))?;
    let before = mounts.len();
    mounts.retain(|entry| entry["point"] != GUEST_UNPLANNED_POINT);
    if mounts.len() + 1 != before {
        return Err(shape_changed(GUEST_UNPLANNED_POINT));
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(FILE_MODE))
        .and_then(|()| std::fs::write(&path, guest.to_string()))
        .map_err(|err| placeholder_failed(&path, &err))
}

/// Das Backend aus `--backend`, ohne die Zulassung (HUM-435), und unter bwrap
/// dessen Fassung, die der Starter selbst braucht
/// (`refuse_unclosed_descriptors`). Geplant und gestartet wird danach über
/// den Port (HUM-428).
///
/// # Errors
///
/// Der Befund der Suche; nur die Vorschau unter bwrap kommt ohne `bwrap` aus.
fn chosen_backend(args: &Args, paths: Paths) -> Result<(Backend, Option<Version>), LaunchError> {
    let sandbox = args
        .image
        .as_deref()
        .map_or_else(SandboxRef::default, |reference| {
            with_image_root(&SandboxRef::default(), reference)
        });
    // Der Gastkernel der CI statt des nicht lesbaren des Runners (HUM-445).
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    let sandbox = humanitl_sandbox::with_test_guest_kernel(&sandbox);
    let backend = match Backend::detect_unadmitted(&args.backend, paths, &sandbox) {
        Ok(backend) => backend,
        // Die Vorschau braucht kein `bwrap`; der Start schon.
        Err(_) if args.print_argv && args.backend == BWRAP_BACKEND => Backend::from(
            BwrapBackend::unchecked("bwrap", MIN_BWRAP_VERSION, Paths::new(Env::from_process())),
        ),
        Err(diagnostic) => return Err(diagnostic.into()),
    };
    let version = if let Backend::Bwrap(bwrap) = &backend {
        Some(bwrap.version())
    } else {
        None
    };
    Ok((backend, version))
}

/// Sagt nach dem Lauf, was die Sandbox dem Befehl an Sockets verweigert hat
/// (HUM-138), in denselben Zeilen wie `humanitl sandbox run`.
///
/// Meldet die Sandbox nicht, steht dort `SANDBOX_019`; hat sie nichts
/// verweigert, steht nichts dort.
fn report_refusals(handle: &SandboxHandle) {
    let (refusals, _) = handle.wait_refusals(u64::MAX, REFUSALS_DRAIN);
    if let Some(diagnostic) = refusals.unreported() {
        eprintln!("escape-launch: {diagnostic}");
        return;
    }
    if refusals.entries.is_empty() {
        return;
    }
    eprintln!(
        "escape-launch: the sandbox refused {} attempt(s) to open a socket outside the proxy:",
        refusals.total()
    );
    for entry in &refusals.entries {
        eprintln!("{}", entry.summary_line());
    }
}

/// Die CA und das Bundle der Sitzung, beide als Host-Pfad.
///
/// Ohne `--ca-cert` eine leere Datei unter `<state>`: das Harness braucht
/// etwas, das `bwrap` einhängen kann, und der Inhalt zählt erst, wenn der
/// Proxy TLS spricht (HUM-015).
///
/// Das Bundle überdeckt in der Sandbox den System-Vertrauensspeicher
/// ([`humanitl_sandbox::CA_BUNDLE_DST`], HUM-014). Ohne den Proxy gibt es noch
/// keines, das die eigene CA enthielte; dann nimmt das Harness das Bundle des
/// Hosts, damit die Sandbox dieselben Wurzeln sieht wie ohne die Überdeckung,
/// und sonst eine leere Datei, damit `bwrap` überhaupt einen Mountpoint
/// bekommt.
fn ca_sources(args: &Args, state: &Path) -> Result<(PathBuf, PathBuf), LaunchError> {
    let ca_cert = if let Some(path) = args.ca_cert.as_deref() {
        absolute(path)
    } else {
        let placeholder = state.join("ca.crt");
        make_file(&placeholder, b"")?;
        placeholder
    };
    let ca_bundle = if let Some(path) = args.ca_bundle.as_deref() {
        absolute(path)
    } else if Path::new(HOST_CA_BUNDLE).is_file() {
        PathBuf::from(HOST_CA_BUNDLE)
    } else {
        let placeholder = state.join("ca-bundle.crt");
        make_file(&placeholder, b"")?;
        placeholder
    };
    Ok((ca_cert, ca_bundle))
}

/// Der Bericht des Shims als Beleg ins Protokoll des Laufs, und der Abbruch,
/// wenn er eine Garantie nicht belegt.
///
/// Fehlt eine Garantie oder ist sie rot, wird die Sandbox beendet. Eine
/// Sandbox, deren Isolation nicht belegt ist, ist keine Sandbox, und ein
/// Escape-Test in ihr misst nichts: er meldete grün, weil die Probe nicht
/// durchkam, obwohl niemand weiß, ob sie es gekonnt hätte. Deshalb beendet der
/// Starter hier die Sandbox und gibt den Befund zurück, statt nur eine Zeile
/// zu schreiben (Review-Befund vom 2026-09-03). Die Proben selbst messen
/// dasselbe noch einmal von innen.
///
/// **Der Befehl ist zu diesem Zeitpunkt schon gestartet.** Der Shim `exec`t
/// ihn unmittelbar nach seiner letzten Prüfzeile; geprüft wird danach. Das
/// Fenster dazwischen ist in `docs/THREAT-MODEL.md` K-15 beschrieben und gilt
/// hier wie im Daemon.
fn enforce_isolation(backend: &Backend, handle: &SandboxHandle) -> Result<(), LaunchError> {
    let results = backend.isolation_check(handle);
    for result in &results {
        eprintln!(
            "escape-launch: check {} {}: {}",
            result.check.as_str(),
            if result.passed { "pass" } else { "FAIL" },
            result.evidence
        );
    }
    let Some(failed) = results.iter().find(|result| !result.passed) else {
        return Ok(());
    };
    handle.kill();
    let _ = handle.wait();
    Err(LaunchError::Diagnostic(
        failed.diagnostic.clone().unwrap_or_else(|| {
            Diagnostic::builder(SANDBOX_013, Severity::Blocking)
                .why(format!(
                    "isolation check {} failed without a diagnostic: {}",
                    failed.check.as_str(),
                    failed.evidence
                ))
                .build()
        }),
    ))
}

/// Der Shim, mit dem der Plan gebaut wird.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Shim {
    /// Ein Shim, der den Vertrag erfüllt.
    Real(PathBuf),
    /// Eine ausführbare Datei, damit `plan` sie einhängen kann; wird danach
    /// aus der Liste entfernt.
    Placeholder(PathBuf),
}

impl Shim {
    fn path(&self) -> &Path {
        match self {
            Self::Real(path) | Self::Placeholder(path) => path,
        }
    }
}

/// Der Exit-Code der Sandbox als eigener: der Code, oder 128 + Signal.
fn exit_code_of(status: std::process::ExitStatus) -> ExitCode {
    if let Some(code) = status.code() {
        return ExitCode::from(u8::try_from(code.rem_euclid(256)).unwrap_or(1));
    }
    if let Some(signal) = status.signal() {
        return ExitCode::from(u8::try_from(128 + signal.rem_euclid(128)).unwrap_or(1));
    }
    ExitCode::from(1)
}

/// Sucht den Shim: `--shim`, sonst neben diesem Binary; und prüft, dass er
/// den Vertrag kennt (ohne Argumente Exit [`SHIM_EXIT_USAGE`]).
fn find_shim(explicit: Option<&Path>) -> Option<PathBuf> {
    let candidate = match explicit {
        Some(path) => absolute(path),
        None => std::env::current_exe().ok()?.parent()?.join(SHIM_BINARY),
    };
    if !candidate.is_file() {
        return None;
    }
    shim_speaks_the_contract(&candidate).then_some(candidate)
}

/// Ein Shim aus HUM-012 endet ohne Argumente mit 125 (Gebrauchsfehler); der
/// Platzhalter aus Sprint 0 druckt seine Version und endet mit 0.
fn shim_speaks_the_contract(shim: &Path) -> bool {
    Command::new(shim)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.code() == Some(SHIM_EXIT_USAGE))
}

/// Macht aus einem relativen Pfad einen absoluten, ohne Symlinks aufzulösen.
///
/// `bwrap` verlangt absolute Quellen. `std::path::absolute` reicht, weil der
/// Pfad nicht existieren muss und nichts kanonisiert werden soll.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Legt ein Verzeichnis an, falls es fehlt (`SANDBOX_011`, wenn nicht).
fn make_dir(path: &Path) -> Result<(), LaunchError> {
    std::fs::create_dir_all(path).map_err(|err| placeholder_failed(path, &err))
}

/// Legt eine Datei mit Inhalt an, falls sie fehlt (`SANDBOX_011`, wenn nicht).
fn make_file(path: &Path, content: &[u8]) -> Result<(), LaunchError> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        make_dir(parent)?;
    }
    std::fs::write(path, content).map_err(|err| placeholder_failed(path, &err))
}

fn make_executable(path: &Path) -> Result<(), LaunchError> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .map_err(|err| placeholder_failed(path, &err))
}

/// Ein gebundener, unbenutzter Unix-Socket: Verzeichnis `0700`, Datei `0600`,
/// eine alte Datei gleichen Namens wird ersetzt.
fn bind_placeholder_socket(path: &Path) -> Result<UnixListener, LaunchError> {
    let Some(dir) = path.parent() else {
        return Err(placeholder_failed(
            path,
            &std::io::Error::other("the socket path has no parent directory"),
        ));
    };
    make_dir(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(DIR_MODE))
        .map_err(|err| placeholder_failed(dir, &err))?;
    if path.exists() {
        std::fs::remove_file(path).map_err(|err| placeholder_failed(path, &err))?;
    }
    let listener = UnixListener::bind(path).map_err(|err| placeholder_failed(path, &err))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(FILE_MODE))
        .map_err(|err| placeholder_failed(path, &err))?;
    Ok(listener)
}

/// Nimmt [`TESTS_DIR_DST`] aus `mounts.extra_ro`; `false`, wenn das Profil
/// ihn nicht nennt.
fn take_tests_placeholder(profile: &mut SandboxProfile) -> bool {
    let before = profile.mounts.extra_ro.len();
    profile
        .mounts
        .extra_ro
        .retain(|path| path.as_path() != Path::new(TESTS_DIR_DST));
    profile.mounts.extra_ro.len() != before
}

/// Ohne brauchbaren Shim startet nur bwrap (HUM-435).
///
/// Den Shim aus der Argumentliste nehmen kann der Starter nur bei der Form,
/// die HUM-010 für bwrap festlegt ([`strip_shim`]). Unter einem anderen
/// Backend bliebe sonst ein Platzhalter als PID 1 stehen, und keine der drei
/// Garantien wäre belegt.
///
/// # Errors
///
/// [`LaunchError::Harness`] mit `SANDBOX_010`.
fn refuse_placeholder_off_bwrap(shim: &Shim, bwrap: bool) -> Result<(), LaunchError> {
    if matches!(shim, Shim::Placeholder(_)) && !bwrap {
        return Err(unexpected_argv(format!(
            "no usable {SHIM_BINARY}, and only the bwrap argument list has a shape the harness can \
             take the shim out of; build {SHIM_BINARY} (or pass --shim FILE) to test another \
             backend"
        )));
    }
    Ok(())
}

/// Ohne Shim und mit `bwrap` vor [`BIND_FD_VERSION`] startet der Starter
/// nicht (HUM-263).
///
/// Der Projektordner kommt dann als `/proc/self/fd/N` in die Sandbox, und
/// `bwrap` lässt den Deskriptor offen. Geschlossen hätte ihn der Shim; ohne
/// ihn erbte der Testbefehl einen Verzeichnis-Deskriptor des Hosts, von dem
/// aus `openat(fd, "..")` aus der Sandbox hinausführt.
///
/// # Errors
///
/// [`LaunchError::Harness`] mit `SANDBOX_010` in genau diesem Fall.
fn refuse_unclosed_descriptors(without_shim: bool, version: Version) -> Result<(), LaunchError> {
    if without_shim && version < BIND_FD_VERSION {
        return Err(unexpected_argv(format!(
            "bubblewrap {version} has no --bind-fd, so the project folder reaches the sandbox as an \
             open descriptor that only {SHIM_BINARY} closes; without a usable shim the test command \
             would inherit it. Build {SHIM_BINARY} (or pass --shim FILE), or use bubblewrap \
             {BIND_FD_VERSION} or newer"
        )));
    }
    Ok(())
}

/// Nimmt den Shim aus der Argumentliste: den Bind und das Präfix vor dem Befehl.
///
/// Solange kein Shim da ist, bräche `bwrap` sonst am `--ro-bind` ab oder
/// der Platzhalter bekäme den Befehl. Danach entfällt dieser Eingriff ersatzlos.
fn strip_shim(
    args: &mut Vec<OsString>,
    shim_src: &Path,
    shim_dst: &Path,
    proxy_port: u16,
) -> Result<(), LaunchError> {
    let port = proxy_port.to_string();
    let head = [
        OsStr::new("--"),
        shim_dst.as_os_str(),
        OsStr::new("--proxy-port"),
        OsStr::new(port.as_str()),
    ];
    let at = find_window(args, &head).ok_or_else(|| shape_changed("the shim prefix"))?;
    // Die Tabelle der Einhängungen (HUM-437) steht zwischen dem Port und dem
    // zweiten `--`; ohne Shim liest sie niemand, und sie geht mit.
    let mut end = at + head.len();
    if args.get(end).is_some_and(|arg| arg == SHIM_PINS_FD) {
        end += 2;
    }
    if args.get(end).is_none_or(|arg| arg != "--") {
        return Err(shape_changed("the shim prefix"));
    }
    args.drain(at + 1..=end);

    let bind = [
        OsStr::new("--ro-bind"),
        shim_src.as_os_str(),
        shim_dst.as_os_str(),
    ];
    let at = find_window(args, &bind).ok_or_else(|| shape_changed("the shim bind"))?;
    args.drain(at..at + bind.len());
    Ok(())
}

/// Der Fehler, wenn die Argumentliste nicht mehr die erwartete Form hat.
fn shape_changed(what: &str) -> LaunchError {
    unexpected_argv(format!(
        "{what} is not where HUM-010 puts it; escape-launch will not start a half-edited command line"
    ))
}

/// Die Position der ersten Fundstelle von `needle` in `args`.
fn find_window(args: &[OsString], needle: &[&OsStr]) -> Option<usize> {
    if needle.is_empty() || args.len() < needle.len() {
        return None;
    }
    (0..=args.len() - needle.len()).find(|&start| {
        args[start..start + needle.len()]
            .iter()
            .zip(needle)
            .all(|(have, want)| have.as_os_str() == *want)
    })
}

/// Die Kommandozeile des Starters.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Args {
    /// Das Sandbox-Profil, normalerweise `profiles/sandbox/test.toml`.
    profile: PathBuf,
    /// Das Backend, Vorgabe [`BWRAP_BACKEND`] (HUM-435).
    backend: String,
    /// Ein Abbild als Wurzel, `name@sha256:...` (HUM-439).
    image: Option<String>,
    /// Host-Verzeichnis, das nur lesbar nach `/tests/escape` kommt.
    tests_dir: Option<PathBuf>,
    /// Host-Verzeichnis, das nach `/work` kommt.
    work: Option<PathBuf>,
    /// Wo die Platzhalter für Socket, CA und Arbeitsverzeichnis entstehen.
    state: PathBuf,
    /// Der Proxy-Socket des Daemons, wenn es schon einen gibt.
    proxy_socket: Option<PathBuf>,
    /// Das CA-Zertifikat, wenn es schon eines gibt.
    ca_cert: Option<PathBuf>,
    /// Das erzeugte CA-Bundle, wenn es schon eines gibt.
    ca_bundle: Option<PathBuf>,
    /// Der Shim (HUM-012); ohne ihn wird er aus der Argumentliste entfernt.
    shim: Option<PathBuf>,
    /// Nur die Kommandozeile ausgeben, nichts starten.
    print_argv: bool,
    /// Den Projektordner nach dem Plan tauschen (HUM-437, ESC-2).
    test_swap_work: bool,
    /// Eine Einhängung in die Zeile setzen, die nicht im Plan steht
    /// (HUM-437, ESC-2).
    test_unplanned_mount: bool,
    /// Eine Probe als Root ohne Filter im Gast (HUM-445).
    test_guest_root_probe: Option<String>,
    /// Der Befehl hinter `--`.
    command: Vec<OsString>,
}

impl Args {
    /// Liest die Argumente. `Ok(None)` heißt: `--help`, nichts zu tun.
    fn parse(input: impl IntoIterator<Item = OsString>) -> Result<Option<Self>, LaunchError> {
        let mut profile: Option<PathBuf> = None;
        let mut backend = BWRAP_BACKEND.to_owned();
        let mut image = None;
        let mut tests_dir = None;
        let mut work = None;
        let mut state = None;
        let mut proxy_socket = None;
        let mut ca_cert = None;
        let mut ca_bundle = None;
        let mut shim = None;
        let mut print_argv = false;
        let mut test_swap_work = false;
        let mut test_unplanned_mount = false;
        let mut test_guest_root_probe = None;
        let mut command = Vec::new();

        let mut rest = input.into_iter();
        while let Some(argument) = rest.next() {
            match argument.to_str() {
                Some("-h" | "--help") => return Ok(None),
                Some("--print-argv") => print_argv = true,
                Some("--test-swap-work") => test_swap_work = true,
                Some("--test-unplanned-mount") => test_unplanned_mount = true,
                Some("--") => {
                    command.extend(rest);
                    break;
                }
                Some("--profile") => profile = Some(value(&mut rest, "--profile")?),
                Some("--backend") => {
                    let name = value(&mut rest, "--backend")?;
                    name.to_str()
                        .filter(|name| !name.is_empty())
                        .ok_or_else(|| usage("--backend needs a backend name"))?
                        .clone_into(&mut backend);
                }
                Some("--image") => {
                    image = Some(text_value(&mut rest, "--image", "NAME@sha256:...")?);
                }
                Some("--tests-dir") => tests_dir = Some(value(&mut rest, "--tests-dir")?),
                Some("--work") => work = Some(value(&mut rest, "--work")?),
                Some("--state") => state = Some(value(&mut rest, "--state")?),
                Some("--proxy-socket") => {
                    proxy_socket = Some(value(&mut rest, "--proxy-socket")?);
                }
                Some("--ca-cert") => ca_cert = Some(value(&mut rest, "--ca-cert")?),
                Some("--ca-bundle") => ca_bundle = Some(value(&mut rest, "--ca-bundle")?),
                Some("--shim") => shim = Some(value(&mut rest, "--shim")?),
                Some("--test-guest-root-probe") => {
                    test_guest_root_probe = Some(text_value(
                        &mut rest,
                        "--test-guest-root-probe",
                        "a command line",
                    )?);
                }
                _ => {
                    return Err(usage(format!(
                        "unknown argument {:?}",
                        argument.to_string_lossy()
                    )));
                }
            }
        }

        let Some(profile) = profile else {
            return Err(usage("--profile is required"));
        };
        if command.is_empty() && !print_argv {
            return Err(usage(
                "no command after --; there would be nothing to run in the sandbox",
            ));
        }

        if image.is_some() && backend == BWRAP_BACKEND {
            return Err(usage(
                "--image needs a backend with images (--backend), bwrap has none",
            ));
        }

        Ok(Some(Self {
            profile,
            backend,
            image,
            tests_dir,
            work,
            state: state.unwrap_or_else(|| std::env::temp_dir().join("humanitl-escape")),
            proxy_socket,
            ca_cert,
            ca_bundle,
            shim,
            print_argv,
            test_swap_work,
            test_unplanned_mount,
            test_guest_root_probe,
            command,
        }))
    }
}

/// Der Wert hinter einem Flag als Text, nicht leer.
fn text_value(
    rest: &mut impl Iterator<Item = OsString>,
    flag: &str,
    what: &str,
) -> Result<String, LaunchError> {
    value(rest, flag)?
        .to_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| usage(format!("{flag} needs {what}")))
}

/// Der Wert hinter einem Flag.
fn value(rest: &mut impl Iterator<Item = OsString>, flag: &str) -> Result<PathBuf, LaunchError> {
    rest.next()
        .map(PathBuf::from)
        .ok_or_else(|| usage(format!("{flag} needs a value")))
}

// Plant mit `BwrapBackend`; bwrap gibt es nur unter Linux (HUM-312).
#[cfg(all(test, target_os = "linux"))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::os::unix::process::ExitStatusExt;

    use humanitl_sandbox::{LaunchInputs, LaunchPlan, Version};

    use super::*;

    /// Ein Plan ist eine Argumentliste; die Eingriffe arbeiten auf `plan.argv`.
    fn argv_of(plan: &LaunchPlan) -> Vec<String> {
        plan.argv
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    fn words(input: &[&str]) -> Vec<OsString> {
        input.iter().map(OsString::from).collect()
    }

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|arg| arg.to_str().expect("every argument is UTF-8").to_owned())
            .collect()
    }

    fn test_profile() -> SandboxProfile {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox/test.toml");
        SandboxProfile::load(&path)
            .unwrap_or_else(|err| panic!("{} does not load: {err}", path.display()))
    }

    fn context() -> SessionContext {
        SessionContext {
            session: SessionId::nil(),
            work_src: PathBuf::from("/tmp/escape/work"),
            work_mode: WorkMode::Rw,
            proxy_socket_src: PathBuf::from("/tmp/escape/runtime/humanitl/proxy/proxy.sock"),
            ca_cert_src: PathBuf::from("/tmp/escape/ca.crt"),
            ca_bundle_src: PathBuf::from("/tmp/escape/ca-bundle.crt"),
            shim_src: PathBuf::from("/tmp/escape/humanitl-shim.placeholder"),
            session_env: Vec::new(),
            command: words(&["/bin/sh", "/tests/escape/esc-1-sockets.sh"]),
            files: Vec::new(),
            agent_depot: humanitl_sandbox::agent::depot::DepotSession::default(),
            agent_program: None,
        }
    }

    fn argv() -> Vec<OsString> {
        test_profile().to_bwrap_args(&context(), &LaunchInputs::preview())
    }

    /// Ohne Shim und ohne `--bind-fd` startet nichts; mit einem der beiden
    /// schon (HUM-263).
    #[test]
    fn without_a_shim_an_old_bwrap_is_refused() {
        let old = Version(0, 9, 0);
        let err = refuse_unclosed_descriptors(true, old).expect_err("no shim, no --bind-fd");
        assert!(err.to_string().contains("--bind-fd"), "{err}");
        refuse_unclosed_descriptors(false, old).expect("the shim closes the descriptor");
        refuse_unclosed_descriptors(true, BIND_FD_VERSION).expect("bwrap closes it");
    }

    #[test]
    fn tests_dir_reports_a_profile_that_does_not_declare_it() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox/default.toml");
        let mut profile = SandboxProfile::load(&path).expect("the default profile loads");
        assert!(
            !take_tests_placeholder(&mut profile),
            "the default profile has no /tests/escape and must say so"
        );
    }

    #[test]
    fn without_a_shim_the_command_follows_the_first_dashes() {
        let profile = test_profile();
        let context = context();
        let mut argv = argv();
        strip_shim(
            &mut argv,
            &context.shim_src,
            &profile.network.shim_dst,
            profile.network.proxy_port,
        )
        .expect("the argument list has the shape HUM-010 documents");

        let argv = strings(&argv);
        assert_eq!(
            &argv[argv.len() - 3..],
            ["--", "/bin/sh", "/tests/escape/esc-1-sockets.sh"],
        );
        assert!(
            !argv.iter().any(|arg| arg.contains("humanitl-shim")),
            "neither the bind nor the prefix may survive: {argv:?}"
        );
        assert!(
            !argv.iter().any(|arg| arg == "--proxy-port"),
            "the shim's own flag has to go with it: {argv:?}"
        );
        assert_eq!(
            argv.iter().filter(|arg| *arg == "--").count(),
            1,
            "one separator is left, not two: {argv:?}"
        );
    }

    /// The table of the mounts (HUM-437) sits between the port and the
    /// second separator; without a shim it goes with the prefix.
    #[test]
    fn without_a_shim_the_pins_descriptor_goes_with_the_prefix() {
        let profile = test_profile();
        let context = context();
        let mut argv = argv();
        let port = argv
            .iter()
            .position(|arg| arg == "--proxy-port")
            .expect("the port");
        argv.splice(
            port + 2..port + 2,
            [OsString::from(SHIM_PINS_FD), OsString::from("9")],
        );
        strip_shim(
            &mut argv,
            &context.shim_src,
            &profile.network.shim_dst,
            profile.network.proxy_port,
        )
        .expect("the prefix with the pins descriptor");
        let argv = strings(&argv);
        assert!(!argv.iter().any(|arg| arg == SHIM_PINS_FD), "{argv:?}");
        assert_eq!(
            &argv[argv.len() - 3..],
            ["--", "/bin/sh", "/tests/escape/esc-1-sockets.sh"],
        );
    }

    #[test]
    fn stripping_the_shim_twice_is_an_error_not_a_mangled_command_line() {
        let profile = test_profile();
        let context = context();
        let mut argv = argv();
        strip_shim(
            &mut argv,
            &context.shim_src,
            &profile.network.shim_dst,
            profile.network.proxy_port,
        )
        .expect("the first pass finds the shim");
        let once = argv.clone();

        let err = strip_shim(
            &mut argv,
            &context.shim_src,
            &profile.network.shim_dst,
            profile.network.proxy_port,
        )
        .expect_err("the second pass has nothing left to remove");
        assert!(
            matches!(
                &err,
                LaunchError::Harness(diagnostic)
                    if diagnostic.code == SANDBOX_010 && diagnostic.why.contains("HUM-010")
            ),
            "a harness precondition with its own code: {err}"
        );
        assert_eq!(argv, once, "a failed pass leaves the list untouched");
    }

    #[test]
    fn with_a_shim_the_argument_list_is_the_one_from_hum_010() {
        let argv = strings(&argv());
        assert_eq!(
            &argv[argv.len() - 7..],
            [
                "--",
                "/run/humanitl/humanitl-shim",
                "--proxy-port",
                "3128",
                "--",
                "/bin/sh",
                "/tests/escape/esc-1-sockets.sh",
            ],
            "HUM-010 keeps the shim in front of the command"
        );
    }

    /// Ein Plan des Backends hat das Programm vorn; die Eingriffe des Harness
    /// arbeiten auf `plan.argv` dahinter.
    #[test]
    fn the_harness_edits_apply_to_a_real_plan() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let runtime = state.join("runtime");
        let paths = Paths::new(
            Env::from_pairs([("HOME", "/home/nobody")])
                .with("XDG_RUNTIME_DIR", runtime.to_string_lossy()),
        );
        let work = dir.path().join("work");
        make_dir(&work).expect("work");
        let socket = paths.proxy_socket();
        let _listener = bind_placeholder_socket(&socket).expect("placeholder socket");
        assert_eq!(
            std::fs::metadata(socket.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            DIR_MODE
        );
        assert_eq!(
            std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777,
            FILE_MODE
        );
        let ca = state.join("ca.crt");
        make_file(&ca, b"").expect("ca");
        let shim = state.join("humanitl-shim.placeholder");
        make_file(&shim, b"#!/bin/sh\nexit 126\n").expect("shim");
        make_executable(&shim).expect("chmod");
        assert!(
            !shim_speaks_the_contract(&shim),
            "exit 126 is not the usage code"
        );

        let profile = test_profile();
        let context = SessionContext {
            session: SessionId::nil(),
            work_src: work,
            work_mode: WorkMode::Rw,
            proxy_socket_src: socket,
            ca_cert_src: ca.clone(),
            ca_bundle_src: ca,
            shim_src: shim.clone(),
            session_env: Vec::new(),
            command: words(&["/bin/sh", "-c", "true"]),
            files: Vec::new(),
            agent_depot: humanitl_sandbox::agent::depot::DepotSession::default(),
            agent_program: None,
        };
        let tests_dir = state.join("tests-escape");
        make_dir(&tests_dir).expect("tests dir");
        let backend = BwrapBackend::unchecked("/usr/bin/bwrap", Version(0, 11, 0), paths);
        let options = LaunchOptions {
            session_ro: vec![(tests_dir.clone(), PathBuf::from(TESTS_DIR_DST))],
            ..LaunchOptions::default()
        };
        let mut profile = profile;
        assert!(take_tests_placeholder(&mut profile));
        let mut plan = backend
            .plan(&PlanRequest::new(&profile, &context, &options))
            .expect("plan");
        assert_eq!(argv_of(&plan)[0], "/usr/bin/bwrap");

        // Das Testverzeichnis kommt wie die Erweiterungen als Deskriptor,
        // direkt vor dem Projektordner, und nie als Pfad.
        let edited = argv_of(&plan);
        assert!(
            edited.windows(6).any(|w| w[0] == "--ro-bind-fd"
                && w[2] == TESTS_DIR_DST
                && w[3] == "--bind-fd"
                && w[5] == "/work"),
            "the tests bind sits right before the project folder: {edited:?}"
        );
        assert!(
            !edited.iter().any(|arg| Path::new(arg) == tests_dir),
            "the tests dir is not bound by path: {edited:?}"
        );
        strip_shim(
            &mut plan.argv,
            &shim,
            &profile.network.shim_dst,
            profile.network.proxy_port,
        )
        .expect("strip");
        let argv = argv_of(&plan);
        assert_eq!(&argv[argv.len() - 4..], ["--", "/bin/sh", "-c", "true"]);
        assert!(!argv.iter().any(|arg| arg.contains("humanitl-shim")));
    }

    /// `--image` gibt der Container-Engine ein Abbild als Wurzel (HUM-439);
    /// bwrap kennt keine Abbilder und lehnt ab, statt es still zu übergehen.
    #[test]
    fn an_image_needs_a_backend_with_images() {
        let image = "localhost/tools@sha256:00";
        let args = Args::parse(words(&[
            "--profile",
            "p.toml",
            "--backend",
            "engine",
            "--image",
            image,
            "--",
            "true",
        ]))
        .expect("parsed")
        .expect("not --help");
        assert_eq!(args.image.as_deref(), Some(image));
        let err = Args::parse(words(&[
            "--profile",
            "p.toml",
            "--image",
            image,
            "--",
            "true",
        ]))
        .expect_err("bwrap has no images");
        assert!(
            matches!(&err, LaunchError::Usage(d) if d.why.contains("--image")),
            "{err}"
        );
    }

    #[test]
    fn a_command_line_without_profile_or_command_is_refused() {
        let err = Args::parse(words(&["--", "/bin/sh"])).expect_err("--profile is required");
        assert!(
            matches!(&err, LaunchError::Usage(d) if d.why.contains("--profile")),
            "{err}"
        );

        let err = Args::parse(words(&["--profile", "p.toml"]))
            .expect_err("a sandbox without a command has nothing to do");
        assert!(
            matches!(&err, LaunchError::Usage(d) if d.why.contains("no command")),
            "{err}"
        );

        let err = Args::parse(words(&["--profile"])).expect_err("--profile needs a value");
        assert!(
            matches!(&err, LaunchError::Usage(d) if d.why.contains("needs a value")),
            "{err}"
        );

        let err = Args::parse(words(&["--nonsense"])).expect_err("unknown flags are refused");
        assert!(
            matches!(&err, LaunchError::Usage(d) if d.why.contains("unknown argument")),
            "{err}"
        );
        assert_eq!(err.diagnostic().code, SANDBOX_012);
        assert!(
            err.to_string()
                .starts_with("SANDBOX_012: Invalid launcher command line: "),
            "{err}"
        );
    }

    /// Die eigenen Fehler des Starters tragen die Codes aus CONVENTIONS.md
    /// 4.6: `SANDBOX_012` für die Kommandozeile, `SANDBOX_010` für eine
    /// Argumentliste ohne die Form aus HUM-010, `SANDBOX_011` für einen
    /// Platzhalter, der sich nicht anlegen lässt.
    #[test]
    fn harness_errors_carry_their_own_codes() {
        let err = usage("unknown argument");
        assert!(
            matches!(&err, LaunchError::Usage(d) if d.code == SANDBOX_012),
            "{err}"
        );
        assert!(err.to_string().starts_with("SANDBOX_012: "), "{err}");

        let err = shape_changed("the shim bind");
        assert!(
            matches!(&err, LaunchError::Harness(d) if d.code == SANDBOX_010),
            "{err}"
        );
        assert!(
            err.to_string()
                .starts_with("SANDBOX_010: Unexpected launcher arguments: the shim bind"),
            "{err}"
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("a-file");
        std::fs::write(&file, b"").expect("write");
        let err = make_dir(&file.join("sub")).expect_err("a directory under a file cannot exist");
        assert!(
            matches!(&err, LaunchError::Harness(d) if d.code == SANDBOX_011),
            "{err}"
        );
        assert!(
            err.to_string()
                .starts_with("SANDBOX_011: Placeholder cannot be created: cannot create "),
            "{err}"
        );
        let err = make_file(&file.join("sub").join("ca.crt"), b"")
            .expect_err("a file under a file cannot exist either");
        assert!(
            matches!(&err, LaunchError::Harness(d) if d.code == SANDBOX_011),
            "{err}"
        );
        let err = bind_placeholder_socket(&file.join("sub").join("proxy.sock"))
            .expect_err("a socket under a file cannot exist either");
        assert!(
            matches!(&err, LaunchError::Harness(d) if d.code == SANDBOX_011),
            "{err}"
        );

        let wrapped = LaunchError::from(
            Diagnostic::builder(
                humanitl_core::diagnostics::codes::SANDBOX_001,
                Severity::Blocking,
            )
            .why("no bwrap")
            .build(),
        );
        assert!(
            wrapped.to_string().starts_with("SANDBOX_001"),
            "a real diagnostic keeps its code: {wrapped}"
        );
        assert!(std::error::Error::source(&wrapped).is_some());
    }

    #[test]
    fn everything_after_the_separator_belongs_to_the_command() {
        let parsed = Args::parse(words(&[
            "--profile",
            "profiles/sandbox/test.toml",
            "--tests-dir",
            "tests/escape",
            "--",
            "/bin/sh",
            "-c",
            "echo --profile is not a flag here",
        ]))
        .expect("the line parses")
        .expect("it is not --help");

        assert_eq!(parsed.profile, PathBuf::from("profiles/sandbox/test.toml"));
        assert_eq!(parsed.tests_dir, Some(PathBuf::from("tests/escape")));
        assert_eq!(
            parsed.command,
            words(&["/bin/sh", "-c", "echo --profile is not a flag here"])
        );
    }

    /// Ohne `--backend` prüft die Suite bwrap, wie bisher; mit ihm die
    /// genannte Stufe, deren Name erst die Suche prüft (HUM-435).
    #[test]
    fn the_backend_is_bwrap_unless_one_is_named() {
        let parsed = Args::parse(words(&["--profile", "p.toml", "--", "true"]))
            .expect("the line parses")
            .expect("it is not --help");
        assert_eq!(parsed.backend, BWRAP_BACKEND);

        let parsed = Args::parse(words(&[
            "--profile",
            "p.toml",
            "--backend",
            "engine",
            "--",
            "true",
        ]))
        .expect("the line parses")
        .expect("it is not --help");
        assert_eq!(parsed.backend, "engine");

        let missing = ["--profile", "p.toml", "--backend"];
        let empty = ["--profile", "p.toml", "--backend", "", "--", "true"];
        for line in [&missing[..], &empty[..]] {
            let err = Args::parse(words(line)).expect_err("a backend needs a name");
            assert!(
                matches!(&err, LaunchError::Usage(d) if d.code == SANDBOX_012),
                "{err}"
            );
        }
    }

    /// Ohne Shim startet nur bwrap: Unter einem anderen Backend bliebe ein
    /// Platzhalter als PID 1, und keine Garantie wäre belegt (HUM-435).
    #[test]
    fn a_placeholder_shim_starts_nothing_but_bwrap() {
        let placeholder = Shim::Placeholder(PathBuf::from("/tmp/escape/humanitl-shim.placeholder"));
        let real = Shim::Real(PathBuf::from("/usr/lib/humanitl/humanitl-shim"));
        let err = refuse_placeholder_off_bwrap(&placeholder, false)
            .expect_err("another backend without the shim");
        assert!(
            matches!(&err, LaunchError::Harness(d) if d.code == SANDBOX_010),
            "{err}"
        );
        refuse_placeholder_off_bwrap(&placeholder, true).expect("bwrap strips the shim");
        refuse_placeholder_off_bwrap(&real, false).expect("a real shim starts anywhere");
        refuse_placeholder_off_bwrap(&real, true).expect("a real shim starts anywhere");
    }

    #[test]
    fn help_asks_for_nothing_else() {
        assert!(
            Args::parse(words(&["--help"]))
                .expect("--help is not an error")
                .is_none()
        );
        assert!(
            Args::parse(words(&["-h"]))
                .expect("-h is not an error")
                .is_none()
        );
    }

    #[test]
    fn print_argv_needs_no_command() {
        let parsed = Args::parse(words(&["--profile", "p.toml", "--print-argv"]))
            .expect("the line parses")
            .expect("it is not --help");
        assert!(parsed.print_argv);
        assert!(parsed.command.is_empty());
    }

    #[test]
    fn exit_codes_follow_the_shell_convention() {
        assert_eq!(
            exit_code_of(std::process::ExitStatus::from_raw(0)),
            ExitCode::SUCCESS
        );
        assert_eq!(
            exit_code_of(std::process::ExitStatus::from_raw(3 << 8)),
            ExitCode::from(3)
        );
        // Signal 9 (SIGKILL) => 137.
        assert_eq!(
            exit_code_of(std::process::ExitStatus::from_raw(9)),
            ExitCode::from(137)
        );
    }
}
