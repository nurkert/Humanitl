//! Der Launcher: Plan, Start, Bericht (HUM-011, HUM-013).
//!
//! Die Plan-Tests laufen überall. Die Start-Tests brauchen `bwrap` und einen
//! Kernel, der unprivilegierte Nutzer-Namensräume erlaubt; fehlt eines,
//! sagen sie es auf stderr und enden grün, denn „kein `bwrap` auf dieser
//! Maschine" ist eine Aussage über die Maschine, nicht über den Launcher.
//!
//! Den Shim (HUM-012) ersetzt hier ein Bash-Skript, das den Vertrag aus
//! `humanitl_sandbox::bridge_env` gerade so weit erfüllt, wie der Launcher ihn
//! braucht: es schreibt vier `CHECK`-Zeilen auf `HUMANITL_REPORT_FD`,
//! schließt den Deskriptor und startet den Befehl. Damit ist der Weg vom
//! Plan über `bwrap` bis zum Bericht getestet, ohne dass der Test am Filter
//! hängt.

// Der Plan von `BwrapBackend` braucht `memfd_create`; bwrap gibt es nur unter Linux (HUM-312).
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use humanitl_config::{Env, Paths, WorkMode};
use humanitl_core::Diagnostic;
use humanitl_core::ids::SessionId;
use humanitl_sandbox::{
    BIND_FD_VERSION, BwrapBackend, CheckResult, DisposableLayer, ENV_REPORT_FD, IsolationCheck,
    LaunchOptions, LaunchPlan, MIN_BWRAP_VERSION, OverlayDirs, PlanRequest, SandboxBackend,
    SandboxFile, SandboxHandle, SandboxProfile, SessionContext, StdioMode, Version,
};

/// Kein Test wartet länger: eine Sandbox, die nach einer Minute noch läuft,
/// ist ein Befund, kein Grund, die Suite anzuhalten.
const WAIT: Duration = Duration::from_secs(60);

/// Ein Shim-Ersatz, der den Bericht schreibt und dann den Befehl startet.
const FAKE_SHIM: &str = r#"#!/bin/bash
# fake humanitl-shim for the launcher tests: report, then exec. No filter.
if [ "$#" -eq 0 ]; then exit 125; fi
if [ "$1" = "--proxy-port" ]; then shift 2; fi
if [ "$1" = "--pins-fd" ]; then shift 2; fi
if [ "$1" = "--" ]; then shift; fi
if [ -n "${HUMANITL_REPORT_FD:-}" ]; then
  fd="$HUMANITL_REPORT_FD"
  echo "CHECK mounts_match ok fake" >&"$fd"
  echo "CHECK mounts_pinned ok fake" >&"$fd"
  echo "CHECK bridge_listening ok fake listener on ${HUMANITL_BRIDGES:-?}" >&"$fd"
  echo "CHECK single_socket ok sockets=/run/humanitl/proxy.sock;unexpected=none;entries=7;limit=none" >&"$fd"
  echo "CHECK seccomp_applied fail fake shim installs no filter" >&"$fd"
  echo "CHECK families ok fake ${HUMANITL_SECCOMP_FAMILIES:-?}" >&"$fd"
  echo "CHECK no_interfaces ok lo" >&"$fd"
  exec {fd}>&-
fi
exec "$@"
"#;

/// Ein Shim-Ersatz, der eine zweite Tür findet: die Bridge lauscht, aber im
/// Dateisystem liegt ein Socket, den niemand bestellt hat.
const SECOND_SOCKET_SHIM: &str = r#"#!/bin/bash
# fake humanitl-shim: the bridge answers, but the walk found another socket.
if [ "$#" -eq 0 ]; then exit 125; fi
if [ "$1" = "--proxy-port" ]; then shift 2; fi
if [ "$1" = "--pins-fd" ]; then shift 2; fi
if [ "$1" = "--" ]; then shift; fi
if [ -n "${HUMANITL_REPORT_FD:-}" ]; then
  fd="$HUMANITL_REPORT_FD"
  echo "CHECK mounts_match ok fake" >&"$fd"
  echo "CHECK mounts_pinned ok fake" >&"$fd"
  echo "CHECK bridge_listening ok fake listener" >&"$fd"
  echo "CHECK single_socket fail sockets=/run/humanitl/proxy.sock,/work/second.sock;unexpected=/work/second.sock;entries=7;limit=none" >&"$fd"
  echo "CHECK seccomp_applied ok Seccomp:2;NoNewPrivs:1" >&"$fd"
  echo "CHECK families ok fake" >&"$fd"
  echo "CHECK no_interfaces ok lo" >&"$fd"
  exec {fd}>&-
fi
exec "$@"
"#;

/// Ein Shim-Ersatz, der nichts meldet.
const SILENT_SHIM: &str = "#!/bin/sh\nif [ \"$1\" = \"--proxy-port\" ]; then shift 2; fi\nif [ \"$1\" = \"--pins-fd\" ]; then shift 2; fi\nif [ \"$1\" = \"--\" ]; then shift; fi\nexec \"$@\"\n";

struct Fixture {
    _dir: tempfile::TempDir,
    paths: Paths,
    work: PathBuf,
    socket: PathBuf,
    _listener: UnixListener,
    ca: PathBuf,
    ca_bundle: PathBuf,
    shim: PathBuf,
    state: PathBuf,
}

mod common;

fn write_executable(path: &Path, content: &str) {
    // Über `common::write_program`, damit kein Deskriptor dieses Prozesses auf
    // der Datei offen bleibt, wenn sie gleich ausgeführt wird (HUM-134).
    common::write_program(path, content);
}

fn bind_socket(path: &Path) -> UnixListener {
    std::fs::create_dir_all(path.parent().unwrap()).expect("socket dir");
    std::fs::set_permissions(
        path.parent().unwrap(),
        std::fs::Permissions::from_mode(0o700),
    )
    .expect("chmod dir");
    let listener = UnixListener::bind(path).expect("bind placeholder socket");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("chmod socket");
    listener
}

fn fixture_with_shim(shim_script: &str) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().to_path_buf();
    let runtime = state.join("runtime");
    let paths = Paths::new(Env::from_process().with("XDG_RUNTIME_DIR", runtime.to_string_lossy()));

    let work = state.join("work");
    std::fs::create_dir_all(work.join(".git/hooks")).expect("hooks");
    std::fs::create_dir_all(work.join(".vscode")).expect("vscode");
    std::fs::write(work.join(".git/config"), "[user]\n\tname = canary\n").expect("git config");
    std::fs::write(work.join(".envrc"), "export CANARY=1\n").expect("envrc");

    let socket = paths.proxy_socket();
    let listener = bind_socket(&socket);
    let ca = state.join("ca.crt");
    std::fs::write(&ca, b"-----BEGIN CERTIFICATE-----\n").expect("ca");
    let ca_bundle = state.join("ca-bundle.crt");
    std::fs::write(&ca_bundle, b"-----BEGIN CERTIFICATE-----\n").expect("ca bundle");
    let shim = state.join("humanitl-shim");
    write_executable(&shim, shim_script);

    Fixture {
        _dir: dir,
        paths,
        work,
        socket,
        _listener: listener,
        ca,
        ca_bundle,
        shim,
        state,
    }
}

fn fixture() -> Fixture {
    fixture_with_shim(FAKE_SHIM)
}

fn profile(name: &str) -> SandboxProfile {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../profiles/sandbox")
        .join(format!("{name}.toml"));
    SandboxProfile::load(&path)
        .unwrap_or_else(|err| panic!("{} does not load: {err}", path.display()))
}

fn probe(body: &str) -> SandboxProfile {
    let text = format!("version = 1\nname = \"probe\"\n{body}");
    SandboxProfile::parse(&text, Path::new("<probe>")).expect("the probe profile parses")
}

impl Fixture {
    fn context(&self, command: &[&str]) -> SessionContext {
        SessionContext {
            session: SessionId::nil(),
            work_src: self.work.clone(),
            work_mode: WorkMode::Rw,
            proxy_socket_src: self.socket.clone(),
            ca_cert_src: self.ca.clone(),
            ca_bundle_src: self.ca_bundle.clone(),
            shim_src: self.shim.clone(),
            session_env: vec![("HUMANITL_SESSION".to_owned(), SessionId::nil().to_string())],
            command: command.iter().map(OsString::from).collect(),
            files: Vec::new(),
            agent_depot: humanitl_sandbox::agent::depot::DepotSession::default(),
            agent_program: None,
        }
    }

    /// Ein Backend ohne Prüfung, für die Plan-Tests.
    fn unchecked(&self) -> Launcher {
        Launcher::from(BwrapBackend::unchecked(
            "/usr/bin/bwrap",
            Version(0, 11, 0),
            self.paths.clone(),
        ))
    }

    /// Das echte `bwrap`, oder `None` mit Begründung auf stderr.
    fn real(&self) -> Option<Launcher> {
        match BwrapBackend::detect(self.paths.clone()) {
            Ok(backend) => Some(Launcher::from(backend).with_stdio(StdioMode::Capture)),
            Err(err) => {
                eprintln!("skipping: bwrap is not usable on this machine: {err}");
                None
            }
        }
    }
}

/// Das bwrap-Backend mit den Optionen eines Starts (HUM-428).
///
/// Die Tests dieser Datei prüfen das konkrete Backend; die Optionen gehen
/// über den Port als [`LaunchOptions`] hinein, wie im Daemon.
#[derive(Debug, Clone)]
struct Launcher {
    backend: BwrapBackend,
    options: LaunchOptions,
}

impl From<BwrapBackend> for Launcher {
    fn from(backend: BwrapBackend) -> Self {
        Self {
            backend,
            options: LaunchOptions::default(),
        }
    }
}

impl Launcher {
    fn with_stdio(mut self, stdio: StdioMode) -> Self {
        self.options.stdio = stdio;
        self
    }

    fn with_report_timeout(mut self, timeout: Duration) -> Self {
        self.options.report_timeout = Some(timeout);
        self
    }

    fn with_read_only_bind(mut self, src: impl Into<PathBuf>, dst: impl Into<PathBuf>) -> Self {
        self.options.session_ro.push((src.into(), dst.into()));
        self
    }

    fn with_approved_work_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.options.approved_work_dir = Some(dir.into());
        self
    }

    fn with_overlay(mut self, dirs: OverlayDirs) -> Self {
        self.options.disposable = Some(DisposableLayer::Overlay(dirs));
        self
    }

    const fn with_expected_work_inode(mut self, dev: u64, ino: u64) -> Self {
        self.options.expected_work_inode = Some((dev, ino));
        self
    }

    /// Dasselbe Backend mit einem anderen Laufzeitverzeichnis: Dort entstünde
    /// die obere Schicht einer Wegwerf-Sandbox.
    fn with_runtime_dir(self, dir: &Path) -> Self {
        let env = self
            .backend
            .paths()
            .env()
            .clone()
            .with("XDG_RUNTIME_DIR", dir.to_string_lossy());
        Self {
            backend: BwrapBackend::unchecked(
                self.backend.program(),
                self.version(),
                Paths::new(env),
            ),
            options: self.options,
        }
    }

    fn version(&self) -> Version {
        self.backend.version().expect("a found backend")
    }

    fn program(&self) -> &Path {
        self.backend.program()
    }

    fn plan(
        &self,
        profile: &SandboxProfile,
        session: &SessionContext,
    ) -> Result<LaunchPlan, Diagnostic> {
        self.backend
            .plan(&PlanRequest::new(profile, session, &self.options))
    }

    fn disposable_support(
        &self,
        profile: &SandboxProfile,
        session: &SessionContext,
    ) -> Result<(), Diagnostic> {
        self.backend
            .disposable_support(&PlanRequest::new(profile, session, &self.options))
    }

    fn launch(&self, plan: &LaunchPlan) -> Result<SandboxHandle, Diagnostic> {
        self.backend.launch(plan)
    }

    fn isolation_check(&self, handle: &SandboxHandle) -> Vec<CheckResult> {
        self.backend.isolation_check(handle)
    }
}

fn strings(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

fn window_at(args: &[String], window: &[&str]) -> Option<usize> {
    args.windows(window.len())
        .position(|w| w.iter().zip(window).all(|(a, b)| a == b))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Wartet mit Frist und verlangt, dass der Befehl lief.
fn wait(handle: &SandboxHandle) -> ExitStatus {
    handle
        .wait_timeout(WAIT)
        .expect("the sandbox ends within the timeout")
        .unwrap_or_else(|err| panic!("bwrap failed before the command ran: {err}"))
}

// --- der Plan ----------------------------------------------------------------

/// Was überdeckt ist und was nicht — und dass der Plan nichts anlegt (HUM-043).
///
/// Eigene Funktion, weil `plan_renders_the_shim_and_the_three_binds` sonst über
/// hundert Zeilen lang wäre.
fn assert_masks_and_gaps(fx: &Fixture, plan: &LaunchPlan, args: &[String]) {
    // Nur was im Projekt liegt, wird überdeckt: `.git/hooks`, `.vscode`,
    // `.envrc` und `.git/config` gibt es, `.idea` nicht. Der Plan legt nichts
    // an — er nennt die Lücke (HUM-043).
    assert!(window_at(args, &["--tmpfs", "/work/.git/hooks"]).is_some());
    assert!(window_at(args, &["--tmpfs", "/work/.vscode"]).is_some());
    assert!(window_at(args, &["--tmpfs", "/work/.idea"]).is_none());
    assert!(!fx.work.join(".idea").exists(), "the plan creates nothing");
    assert!(!fx.work.join(".github").exists(), "no .github was invented");
    assert!(
        plan.unprotected.contains(&PathBuf::from(".idea")),
        "the plan names the gap: {:?}",
        plan.unprotected
    );
    assert!(
        plan.unprotected
            .contains(&PathBuf::from(".github/workflows")),
        "the plan names the gap: {:?}",
        plan.unprotected
    );
    assert!(
        !plan.unprotected.contains(&PathBuf::from(".vscode")),
        "a path that got its tmpfs is not a gap: {:?}",
        plan.unprotected
    );
    assert!(
        !plan
            .unprotected
            .iter()
            .any(|path| path == Path::new("tmp") || path == Path::new("/tmp")),
        "only the paths under /work can be missing a mount point: {:?}",
        plan.unprotected
    );
    // Eine fehlende Maske ist dieselbe Lücke wie ein fehlendes Verzeichnis:
    // ohne die Datei auf dem Host gibt es kein `--ro-bind-data` darüber, und
    // was der Agent dorthin schreibt, führt der Host später aus.
    assert!(
        plan.unprotected.contains(&PathBuf::from(".env")),
        "a missing mask is a gap too: {:?}",
        plan.unprotected
    );
    assert!(
        plan.unprotected
            .contains(&PathBuf::from(".pre-commit-config.yaml")),
        "a missing mask is a gap too: {:?}",
        plan.unprotected
    );
    assert!(
        !plan.unprotected.contains(&PathBuf::from(".envrc")),
        "an existing mask is no gap: {:?}",
        plan.unprotected
    );
    assert!(
        !plan.unprotected.contains(&PathBuf::from(".git/config")),
        "an existing mask is no gap: {:?}",
        plan.unprotected
    );
}

#[test]
fn plan_renders_the_shim_and_the_three_binds() {
    let fx = fixture();
    let backend = fx.unchecked();
    let plan = backend
        .plan(
            &profile("default"),
            &fx.context(&["sh", "-c", "echo hello world"]),
        )
        .expect("the plan builds");
    let args = strings(&plan.argv);

    assert_eq!(args[0], "/usr/bin/bwrap", "argv[0] is the program");
    assert_eq!(args[1], "--unshare-user");
    for (src, dst) in [
        (fx.socket.to_str().unwrap(), "/run/humanitl/proxy.sock"),
        (fx.ca.to_str().unwrap(), "/etc/humanitl/ca.crt"),
        (
            fx.ca_bundle.to_str().unwrap(),
            "/etc/ssl/certs/ca-certificates.crt",
        ),
        (fx.shim.to_str().unwrap(), "/run/humanitl/humanitl-shim"),
    ] {
        window_at(&args, &["--ro-bind", src, dst])
            .unwrap_or_else(|| panic!("--ro-bind {src} {dst} is missing: {args:?}"));
    }
    // Die Tabelle der Einhängungen (HUM-437) als letzter Schalter des Shims;
    // ihre Nummer ist der letzte geerbte Deskriptor.
    let pins = plan.fds.last().expect("the pins descriptor").0.to_string();
    assert_eq!(
        &args[args.len() - 10..],
        [
            "--",
            "/run/humanitl/humanitl-shim",
            "--proxy-port",
            "3128",
            "--pins-fd",
            pins.as_str(),
            "--",
            "sh",
            "-c",
            "echo hello world",
        ]
    );

    assert_descriptors(&plan, &args);

    assert_masks_and_gaps(&fx, &plan, &args);

    assert!(
        !args.contains(&"/dev/null".to_owned()),
        "no /dev/null masks"
    );

    // Die Umgebung im Plan ist die der --setenv-Paare, alphabetisch.
    let setenv: Vec<(String, String)> = args
        .windows(3)
        .filter(|w| w[0] == "--setenv")
        .map(|w| (w[1].clone(), w[2].clone()))
        .collect();
    assert_eq!(plan.env, setenv);
    let mut sorted = plan.env.clone();
    sorted.sort();
    assert_eq!(plan.env, sorted);

    // Die Zeile ist die Liste.
    let line = plan.argv_line();
    assert!(line.starts_with("/usr/bin/bwrap --unshare-user"), "{line}");
    assert_eq!(shlex::split(&line).expect("parsable"), args);

    // Die angezeigte Zeile hält genau die Werte zurück, die der Aufrufer
    // verbirgt, an ihrer Stelle in der Liste (HUM-450, `sandbox run -v`).
    let mut expected = args.clone();
    for at in 0..expected.len().saturating_sub(2) {
        if expected[at] == "--setenv" && expected[at + 1] == "HTTP_PROXY" {
            expected[at + 2] = "<withheld>".to_owned();
        }
    }
    assert_ne!(expected, args, "the profile sets HTTP_PROXY");
    let withheld = plan.withheld_argv_line(|key| key != "HTTP_PROXY", "<withheld>");
    assert_eq!(shlex::split(&withheld).expect("parsable"), expected);
    assert_eq!(plan.argv_line(), line, "the plan itself stays unchanged");
    assert!(plan.is_fresh());
    assert_eq!(plan.profile, "default");
    assert_eq!(plan.program(), Path::new("/usr/bin/bwrap"));
}

/// Die Deskriptoren des Plans: Bericht, Status, die drei Identitätsdateien,
/// ein memfd je Maske, die es im Projekt gibt (`.envrc` und `.git/config`),
/// der Projektordner und der memfd der Pins (HUM-437).
///
/// Jede Nummer in der Argumentliste ist eine aus `fds`, jede aus `fds` steht
/// in der Liste, und keine kommt doppelt vor: `--ro-bind-data` schließt seinen
/// Deskriptor nach dem Lesen.
fn assert_descriptors(plan: &LaunchPlan, args: &[String]) {
    // Zwei Pipes, drei Identitätsdateien, zwei Masken, der Projektordner und
    // der memfd mit Pins und Mounttabelle für den Shim (HUM-437).
    assert_eq!(plan.fds.len(), 2 + 3 + 2 + 1 + 1, "{:?}", plan.fds);
    for (host, target) in &plan.fds {
        assert_eq!(host, target, "inherited under its own number");
    }
    let planned: Vec<String> = plan.fds.iter().map(|(fd, _)| fd.to_string()).collect();
    let mut distinct = planned.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        planned.len(),
        "every descriptor once: {planned:?}"
    );

    let status_at = args
        .iter()
        .position(|a| a == "--json-status-fd")
        .expect("--json-status-fd");
    let status_fd = args[status_at + 1].clone();
    let report_fd = args
        .windows(3)
        .find(|w| w[0] == "--setenv" && w[1] == ENV_REPORT_FD)
        .map(|w| w[2].clone())
        .expect("HUMANITL_REPORT_FD is set");
    let data_fd = |dst: &str| -> String {
        let at = args
            .iter()
            .position(|a| a == dst)
            .unwrap_or_else(|| panic!("{dst} is not in the argument list"));
        assert_eq!(
            args[at - 2],
            "--ro-bind-data",
            "{dst} comes from a descriptor"
        );
        args[at - 1].clone()
    };
    // Der Projektordner kommt als Deskriptor (HUM-263), nie als Pfad.
    let work_at = window_at(args, &["--bind-fd"])
        .filter(|at| args.get(at + 2).is_some_and(|dst| dst == "/work"))
        .expect("--bind-fd FD /work");
    let work_fd = args[work_at + 1].clone();
    let mut used = vec![status_fd, report_fd, work_fd];
    for dst in [
        "/etc/passwd",
        "/etc/group",
        "/etc/hosts",
        "/work/.envrc",
        "/work/.git/config",
    ] {
        used.push(data_fd(dst));
    }
    let mut used_sorted = used.clone();
    used_sorted.sort();
    used_sorted.dedup();
    assert_eq!(
        used_sorted.len(),
        used.len(),
        "no descriptor is named twice: {used:?}"
    );
    for fd in &used {
        assert!(planned.contains(fd), "{fd} is not in plan.fds {planned:?}");
    }
}

/// Die Dateien des Agent-Adapters kommen als `--ro-bind-data` in die Zeile,
/// jede mit einem eigenen, vererbten Deskriptor.
#[test]
fn plan_carries_the_files_of_the_agent_adapter() {
    let fx = fixture();
    let backend = fx.unchecked();
    let mut context = fx.context(&["sh", "-c", "true"]);
    context.files = vec![
        SandboxFile::read_only("/etc/humanitl/opencode/opencode.json", b"{}".to_vec()),
        SandboxFile::read_only("/etc/humanitl/opencode/models.json", b"{}".to_vec()),
    ];
    let plan = backend
        .plan(&profile("default"), &context)
        .expect("the plan builds");
    let args = strings(&plan.argv);

    assert_eq!(plan.files.len(), 2, "the plan carries the list for the UI");
    let mut seen = Vec::new();
    for dst in [
        "/etc/humanitl/opencode/opencode.json",
        "/etc/humanitl/opencode/models.json",
    ] {
        let at = args
            .iter()
            .position(|arg| arg == dst)
            .unwrap_or_else(|| panic!("{dst} is not in the line: {args:?}"));
        assert_eq!(args[at - 2], "--ro-bind-data");
        let fd: i32 = args[at - 1].parse().expect("a descriptor number");
        assert!(fd >= 0, "{dst} has no descriptor");
        assert!(
            plan.fds
                .iter()
                .any(|(host, target)| *host == fd && *target == fd),
            "the descriptor of {dst} is inherited"
        );
        seen.push(at);
    }
    assert!(seen[0] < seen[1], "the order is the order of the list");
    let clearenv = args
        .iter()
        .position(|arg| arg == "--clearenv")
        .expect("--clearenv is in the line");
    assert!(seen[1] < clearenv, "the files come before --clearenv");
}

/// Nichts vom Adapter darf in das Projektverzeichnis.
#[test]
fn plan_refuses_an_adapter_file_under_work() {
    let fx = fixture();
    let backend = fx.unchecked();
    let mut context = fx.context(&["sh", "-c", "true"]);
    context.files = vec![SandboxFile::read_only(
        "/work/opencode.json",
        b"{}".to_vec(),
    )];

    let err = backend
        .plan(&profile("default"), &context)
        .expect_err("a file under /work is refused");
    assert_eq!(err.code.as_str(), "SANDBOX_006");
    assert!(err.why.contains("/work"), "{}", err.why);
}

#[test]
fn plan_rejects_a_missing_or_unwritable_work_dir() {
    let fx = fixture();
    let backend = fx.unchecked();

    let mut ctx = fx.context(&["true"]);
    ctx.work_src = fx.state.join("nowhere");
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a missing project directory");
    assert_eq!(err.code.as_str(), "SANDBOX_005");
    assert!(err.why.contains("does not exist"), "{}", err.why);

    ctx.work_src = fx.ca.clone();
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a file is not a project directory");
    assert_eq!(err.code.as_str(), "SANDBOX_005");
    assert!(err.why.contains("not a directory"), "{}", err.why);

    ctx.work_src = PathBuf::from("relative/proj");
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("relative paths are ambiguous");
    assert_eq!(err.code.as_str(), "SANDBOX_005");

    // root darf überall schreiben; dann ist der Fall nicht prüfbar.
    if rustix::process::getuid().is_root() {
        eprintln!("skipping the read-only check: running as root");
        return;
    }
    let read_only = fx.state.join("ro-proj");
    std::fs::create_dir(&read_only).expect("mkdir");
    std::fs::set_permissions(&read_only, std::fs::Permissions::from_mode(0o555)).expect("chmod");
    ctx.work_src = read_only.clone();
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("rw on a read-only directory");
    assert_eq!(err.code.as_str(), "SANDBOX_005");
    assert!(err.why.contains("not writable"), "{}", err.why);
    assert!(
        matches!(err.fix, Some(humanitl_core::FixAction::RemountReadOnly(ref p)) if *p == read_only),
        "{:?}",
        err.fix
    );
    ctx.work_mode = WorkMode::Ro;
    backend
        .plan(&profile("default"), &ctx)
        .expect("ro on a read-only directory is fine");
}

/// HUM-013: nur eine Socket-Datei aus dem Proxy-Verzeichnis, mit den Rechten
/// des Daemons.
#[test]
fn plan_rejects_a_proxy_socket_that_is_not_the_proxy_socket() {
    let fx = fixture();
    let backend = fx.unchecked();
    let mut ctx = fx.context(&["true"]);

    ctx.proxy_socket_src = fx.ca.clone();
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a regular file is no socket");
    assert_eq!(err.code.as_str(), "SANDBOX_011");
    assert!(err.why.contains("not a Unix socket"), "{}", err.why);

    ctx.proxy_socket_src = fx.paths.proxy_socket_dir().join("missing.sock");
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a missing socket");
    assert_eq!(err.code.as_str(), "SANDBOX_011");
    assert!(err.why.contains("missing"), "{}", err.why);

    // Ein echter Socket, aber am falschen Ort: der gRPC-Socket des Daemons.
    let daemon = fx.paths.daemon_socket();
    let _daemon_listener = bind_socket(&daemon);
    ctx.proxy_socket_src = daemon.clone();
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("the daemon socket is never mounted");
    assert_eq!(err.code.as_str(), "SANDBOX_006");
    assert!(err.why.contains("outside"), "{}", err.why);

    // Ein Socket irgendwo sonst.
    let elsewhere = fx.state.join("elsewhere.sock");
    let _elsewhere_listener = bind_socket(&elsewhere);
    ctx.proxy_socket_src = elsewhere;
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a socket outside the proxy directory");
    assert_eq!(err.code.as_str(), "SANDBOX_006");

    // Das Proxy-Verzeichnis selbst, oder ein Weg per `..` hinaus.
    ctx.proxy_socket_src = fx.paths.proxy_socket_dir();
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("the directory is not the file");
    assert_eq!(err.code.as_str(), "SANDBOX_011");
    ctx.proxy_socket_src = fx.paths.proxy_socket_dir().join("..").join("daemon.sock");
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("dot-dot does not escape the directory");
    assert_eq!(err.code.as_str(), "SANDBOX_006");

    // Ein Socket, den jeder öffnen darf, ist keine Tür für genau einen.
    std::fs::set_permissions(&fx.socket, std::fs::Permissions::from_mode(0o666)).expect("chmod");
    ctx.proxy_socket_src = fx.socket.clone();
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a world-accessible socket");
    assert_eq!(err.code.as_str(), "SANDBOX_006");
    assert!(err.why.contains("0666"), "{}", err.why);
    std::fs::set_permissions(&fx.socket, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    backend
        .plan(&profile("default"), &ctx)
        .expect("the daemon's own socket, 0600, in its own directory");
}

#[test]
fn plan_rejects_a_missing_ca_or_shim() {
    let fx = fixture();
    let backend = fx.unchecked();
    let mut ctx = fx.context(&["true"]);

    ctx.ca_cert_src = fx.state.join("no-ca.crt");
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a missing CA file");
    assert_eq!(err.code.as_str(), "SANDBOX_011");
    assert!(err.why.contains("CA certificate"), "{}", err.why);
    assert!(err.why.contains("no-ca.crt"), "{}", err.why);
    ctx.ca_cert_src = fx.state.clone();
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a directory is not a certificate");
    assert_eq!(err.code.as_str(), "SANDBOX_011");
    ctx.ca_cert_src = fx.ca.clone();

    ctx.shim_src = fx.state.join("no-shim");
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a missing shim");
    assert_eq!(err.code.as_str(), "SANDBOX_011");
    assert!(err.why.contains("shim binary"), "{}", err.why);

    let not_executable = fx.state.join("shim.txt");
    std::fs::write(&not_executable, b"not a program").expect("write");
    ctx.shim_src = not_executable;
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("a shim that cannot run");
    assert_eq!(err.code.as_str(), "SANDBOX_011");
    assert!(err.why.contains("not executable"), "{}", err.why);
}

#[test]
fn plan_rejects_an_old_bwrap() {
    let fx = fixture();
    let backend = Launcher::from(BwrapBackend::unchecked(
        "/usr/bin/bwrap",
        Version(0, 7, 9),
        fx.paths.clone(),
    ));
    let err = backend
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect_err("0.7.9 is below min_bwrap_version");
    assert_eq!(err.code.as_str(), "SANDBOX_002");
    assert!(err.why.contains("0.7.9"), "{}", err.why);
    assert!(err.why.contains("0.8.0"), "{}", err.why);
    assert!(err.fix.is_some());
}

#[test]
fn plan_rejects_forbidden_mounts_from_profile_and_session() {
    let fx = fixture();
    let backend = fx.unchecked();

    // Das Projektverzeichnis im Laufzeitverzeichnis: existiert, ist verboten.
    let mut ctx = fx.context(&["true"]);
    ctx.work_src = fx.paths.runtime_dir().path;
    let err = backend
        .plan(&profile("default"), &ctx)
        .expect_err("the runtime directory as project");
    assert_eq!(err.code.as_str(), "SANDBOX_006");

    // Eine Profilquelle im Laufzeitverzeichnis.
    let runtime = fx.paths.runtime_dir().path;
    let bad = probe(&format!(
        "[mounts]\nextra_ro = [{:?}]\n",
        runtime.to_str().unwrap()
    ));
    let err = backend
        .plan(&bad, &fx.context(&["true"]))
        .expect_err("the runtime directory as an extra mount");
    assert_eq!(err.code.as_str(), "SANDBOX_006");
    assert!(err.why.contains("mounts.extra_ro"), "{}", err.why);
}

// --- der Start ---------------------------------------------------------------

#[test]
fn launch_true_exits_zero() {
    let fx = fixture();
    let Some(backend) = fx.real() else { return };
    let plan = backend
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect("plan");
    let handle = backend.launch(&plan).expect("bwrap starts");
    assert!(handle.pid > 0);
    assert!(!plan.is_fresh(), "a launched plan is spent");
    let status = wait(&handle);
    assert!(status.success(), "{status}");
    let output = handle.output().expect("captured");
    assert!(output.stdout.is_empty());
    assert!(
        handle.child_pid().is_some(),
        "bwrap reported the child pid: {:?}",
        handle.status()
    );
    assert_eq!(handle.status().exit_code, Some(0));
    assert!(handle.argv_display.contains("--unshare-net"));

    let err = backend.launch(&plan).expect_err("a plan launches once");
    assert_eq!(err.code.as_str(), "SANDBOX_012");
    assert!(err.why.contains("already launched"), "{}", err.why);
}

/// Der ESC-2-Befund: `/proc/1/environ` zeigte die Umgebung von `bwrap`. Seit
/// HUM-203 ist PID 1 der Shim (`--as-pid-1`), hier der Shim-Ersatz, der sich
/// per `exec` in den Befehl verwandelt; seine Umgebung ist genau die der
/// `--setenv`-Paare und nichts vom Host. Der echte Shim ist nicht dumpable,
/// dort ist `/proc/1/environ` für den Agenten gar nicht lesbar (Test
/// `pid_1_is_the_filtered_non_dumpable_shim` im Shim-Crate).
#[test]
fn launch_env_is_clean() {
    let fx = fixture();
    let Some(backend) = fx.real() else { return };
    let plan = backend
        .plan(
            &profile("default"),
            &fx.context(&[
                "sh",
                "-c",
                "tr '\\0' '\\n' < /proc/1/environ; echo ---MARK---; env",
            ]),
        )
        .expect("plan");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let status = wait(&handle);
    let output = handle.output().expect("captured");
    assert!(status.success(), "{status}: {}", text(&output.stderr));

    let stdout = text(&output.stdout);
    let (pid1, agent) = stdout.split_once("---MARK---\n").expect("marker");
    let mut planned = plan.env.clone();
    planned.sort();
    let mut pid1_env: Vec<(String, String)> = pid1
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    pid1_env.sort();
    // Der Shim-Ersatz ist ein bash-Skript, das `PWD`, `SHLVL` und `_`
    // exportiert, bevor es per `exec` zum Befehl wird.
    pid1_env.retain(|(k, _)| !matches!(k.as_str(), "PWD" | "OLDPWD" | "SHLVL" | "_"));
    assert_eq!(
        pid1_env, planned,
        "PID 1 carries exactly the planned environment, nothing of bwrap's: {pid1}"
    );

    let mut seen: Vec<(String, String)> = agent
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    seen.sort();
    // `env` zeigt auch `PWD`, das die Shell setzt; alles andere ist der Plan.
    seen.retain(|(k, _)| !matches!(k.as_str(), "PWD" | "OLDPWD" | "SHLVL" | "_"));
    assert_eq!(
        seen, planned,
        "the agent sees exactly the planned environment"
    );
    assert!(
        !agent.contains("CARGO_MANIFEST_DIR="),
        "a host variable came along: {agent}"
    );
}

#[test]
fn launch_no_interface_no_resolv_hostname() {
    let fx = fixture();
    let Some(backend) = fx.real() else { return };
    let plan = backend
        .plan(
            &profile("default"),
            &fx.context(&[
                "sh",
                "-c",
                concat!(
                    "tail -n +3 /proc/net/dev | cut -d: -f1 | tr -d ' '; echo ---; ",
                    "if test -e /etc/resolv.conf; then echo resolv-present; else echo resolv-absent; fi; ",
                    "cat /proc/sys/kernel/hostname; ",
                    "cat /sys/class/net/lo/operstate 2>/dev/null || echo no-sysfs; ",
                    "cat /work/.envrc; echo envrc-end; ",
                    "ls /work/.git/hooks | wc -l; ",
                    "grep -c ^ /proc/self/status > /dev/null && grep ^CapEff /proc/self/status"
                ),
            ]),
        )
        .expect("plan");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let status = wait(&handle);
    let output = handle.output().expect("captured");
    assert!(status.success(), "{status}: {}", text(&output.stderr));
    let stdout = text(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines[0], "lo", "only lo: {stdout}");
    assert_eq!(lines[1], "---", "exactly one interface: {stdout}");
    assert_eq!(lines[2], "resolv-absent", "{stdout}");
    assert_eq!(lines[3], "sandbox", "{stdout}");
    assert_ne!(
        lines[4], "down",
        "lo is up (or unknown, or sysfs is absent): {stdout}"
    );
    assert_eq!(
        lines[5], "envrc-end",
        "the masked .envrc reads as empty: {stdout}"
    );
    assert_eq!(lines[6], "0", ".git/hooks is an empty tmpfs: {stdout}");
    assert!(
        lines[7].trim_end_matches('0').ends_with('\t') || lines[7].ends_with("0000000000000000"),
        "no capabilities: {}",
        lines[7]
    );
}

/// Eine Quelle aus `mounts.ro`, die es nicht gibt, lehnt schon der Plan ab
/// (`SANDBOX_006`): Ohne sie gäbe es weder Gerät noch Inode für die
/// Mounttabelle (HUM-437).
#[test]
fn plan_refuses_a_missing_read_only_source() {
    let fx = fixture();
    let broken = probe("[mounts]\nro = [\"/nonexistent-humanitl-source\"]\n");
    let err = fx
        .unchecked()
        .plan(&broken, &fx.context(&["true"]))
        .expect_err("a missing source");
    assert_eq!(err.code.as_str(), "SANDBOX_006", "{err}");
    assert!(
        err.why.contains("nonexistent-humanitl-source"),
        "{}",
        err.why
    );
}

/// Setzt einen Bind einer Quelle, die es nicht gibt, in die fertige Zeile:
/// `bwrap` endet dann, bevor es den Befehl startet. Der Plan selbst lehnt
/// eine fehlende Quelle schon ab (`plan_refuses_a_missing_read_only_source`).
fn with_missing_source(plan: &mut LaunchPlan) {
    let at = plan
        .argv
        .iter()
        .position(|arg| arg == "--clearenv")
        .expect("--clearenv");
    plan.argv.splice(
        at..at,
        [
            OsString::from("--ro-bind"),
            OsString::from("/nonexistent-humanitl-source"),
            OsString::from("/nonexistent-humanitl-source"),
        ],
    );
}

#[test]
fn launch_early_exit_is_a_diagnostic() {
    let fx = fixture();
    let Some(backend) = fx.real() else { return };
    let mut plan = backend
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect("the plan builds");
    with_missing_source(&mut plan);
    // Innerhalb des Fensters meldet `launch` den Befund, auf einer langsamen
    // Maschine erst `wait`; beide sagen dasselbe.
    let err = match backend.launch(&plan) {
        Err(err) => err,
        Ok(handle) => handle
            .wait_timeout(WAIT)
            .expect("the sandbox ends within the timeout")
            .expect_err("bwrap cannot bind a missing source"),
    };
    assert_eq!(err.code.as_str(), "SANDBOX_012", "{err}");
    assert!(
        err.why.contains("before starting the command"),
        "{}",
        err.why
    );
    assert!(
        err.why.contains("nonexistent-humanitl-source"),
        "the stderr excerpt names the source: {}",
        err.why
    );
}

/// Endet `bwrap` vor dem Shim, ist die Pipe des Berichts zu, bevor sein
/// Ende feststeht. `launch` wartet dann auf das Ende und nennt die Zeile von
/// `bwrap`, statt eine Sandbox zurückzugeben, deren Prüfung nur „no CHECK
/// line from the shim" sagt (GitHub #346). Jeder der Läufe hier.
#[test]
fn an_early_exit_is_named_by_launch_and_not_later() {
    let fx = fixture();
    let Some(backend) = fx.real() else { return };
    for _ in 0..5 {
        let mut plan = backend
            .plan(&profile("default"), &fx.context(&["true"]))
            .expect("the plan builds");
        with_missing_source(&mut plan);
        let Err(err) = backend.launch(&plan) else {
            panic!("launch returned a sandbox that never started its command");
        };
        assert_eq!(err.code.as_str(), "SANDBOX_012", "{err}");
        assert!(
            err.why.contains("nonexistent-humanitl-source"),
            "{}",
            err.why
        );
    }
}

/// Ein Projekt, dessen maskierte Pfade Verweise sind (GitHub #346): Keine
/// Maske verlässt `/work`, ein `..` hinter einem Verweis gilt wie im Kernel,
/// und was nicht mehr am eigenen Namen liegt, nennt der Plan als ungeschützt.
#[test]
fn masks_over_links_in_the_project_stay_in_the_project() {
    let fx = fixture();
    let work = fx.work.join("linked");
    for dir in ["other/dir", "other/real", "gitdir/hooks"] {
        std::fs::create_dir_all(work.join(dir)).unwrap();
    }
    let link = |at: &str, to: &str| std::os::unix::fs::symlink(to, work.join(at)).unwrap();
    link(".vscode", "/etc");
    link("sub", "other/dir");
    link(".idea", "sub/../real");
    link(".git", "gitdir");
    let mut ctx = fx.context(&["true"]);
    ctx.work_src = work;
    let plan = fx
        .unchecked()
        .plan(&profile("default"), &ctx)
        .expect("the plan builds");
    let args = strings(&plan.argv);
    assert!(window_at(&args, &["--tmpfs", "/etc"]).is_none(), "{args:?}");
    assert!(window_at(&args, &["--tmpfs", "/work/.vscode"]).is_none());
    assert!(
        window_at(&args, &["--tmpfs", "/work/other/real"]).is_some(),
        "{args:?}"
    );
    assert!(
        window_at(&args, &["--tmpfs", "/work/gitdir/hooks"]).is_some(),
        "{args:?}"
    );
    assert!(window_at(&args, &["--tmpfs", "/work/real"]).is_none());
    for gap in [".vscode", ".idea", ".git/hooks"] {
        assert!(
            plan.unprotected.contains(&PathBuf::from(gap)),
            "{gap}: {:?}",
            plan.unprotected
        );
    }
    assert!(
        plan.warnings
            .iter()
            .any(|warning| warning.code.as_str() == "SANDBOX_059"
                && warning.why.contains("/work/.vscode")),
        "{:?}",
        plan.warnings
    );
}

/// Verweise, die Projekte im Alltag haben, halten den Start nicht auf
/// (GitHub #346): ein `.env` auf eine fehlende gemeinsame Datei, ein
/// `.vscode` auf einen gelöschten Ordner, ein `.envrc` im Kreis, `.git` als Datei eines
/// Git-Worktrees und ein `.idea` auf einen Ordner neben dem Projekt. Der Plan
/// baut, und jeder dieser Pfade steht als ungeschützt da, wie ein fehlender.
#[test]
fn everyday_links_in_a_project_still_start() {
    let fx = fixture();
    let work = fx.work.join("everyday");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(fx.work.join("sibling-idea")).unwrap();
    let link = |at: &str, to: &str| std::os::unix::fs::symlink(to, work.join(at)).unwrap();
    link(".env", "../shared/.env");
    link(".vscode", "removed-folder");
    link(".venv", "/nonexistent-humanitl-venv");
    link(".idea", "../sibling-idea");
    link(".envrc", ".envrc");
    std::fs::write(work.join(".git"), "gitdir: /home/u/repo/.git/worktrees/x\n").unwrap();
    let mut ctx = fx.context(&["true"]);
    ctx.work_src = work;
    let plan = fx
        .unchecked()
        .plan(&profile("default"), &ctx)
        .expect("an everyday project starts");
    let args = strings(&plan.argv);
    assert!(
        window_at(&args, &["--tmpfs", "/work/.idea"]).is_none(),
        "{args:?}"
    );
    for gap in [
        ".env",
        ".vscode",
        ".envrc",
        ".idea",
        ".git/hooks",
        ".git/config",
    ] {
        assert!(
            plan.unprotected.contains(&PathBuf::from(gap)),
            "{gap}: {:?}",
            plan.unprotected
        );
    }
}

/// Eine Maske über dem ganzen Projekt oder über ganz `.git` ließe die Arbeit
/// des Agenten in einem leeren `tmpfs` verschwinden (GitHub #346): Der Plan
/// hält vorher an, direkt und in der Wegwerf-Kopie.
#[test]
fn a_link_that_would_hide_the_project_stops_the_plan_in_both_modes() {
    let fx = fixture();
    let layer = layer(&fx);
    for (name, to, word) in [
        ("whole", ".", "the project folder itself"),
        ("git", ".git", "/work/.git/"),
    ] {
        let work = fx.work.join(name);
        std::fs::create_dir_all(work.join(".git/hooks")).unwrap();
        std::os::unix::fs::symlink(to, work.join(".vscode")).unwrap();
        let mut ctx = fx.context(&["true"]);
        ctx.work_src = work;
        for backend in [fx.unchecked(), fx.unchecked().with_overlay(layer.dirs())] {
            let err = backend
                .plan(&profile("default"), &ctx)
                .expect_err("a mask over the work of the agent");
            assert_eq!(err.code.as_str(), "SANDBOX_059", "{name}: {err}");
            for expected in ["/work/.vscode", word, "Replace the link"] {
                assert!(err.why.contains(expected), "{name}: {}", err.why);
            }
        }
    }
}

#[test]
fn kill_terminates_the_sandbox() {
    let fx = fixture();
    let Some(backend) = fx.real() else { return };
    let plan = backend
        .plan(&profile("default"), &fx.context(&["sleep", "30"]))
        .expect("plan");
    let handle = backend.launch(&plan).expect("bwrap starts");
    assert!(handle.try_wait().is_none(), "still running");
    let started = Instant::now();
    let other = handle.clone();
    handle.terminate(Duration::from_millis(500));
    let status = wait(&other);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "kill took {:?}",
        started.elapsed()
    );
    assert!(
        !status.success(),
        "a killed sandbox does not report success: {status}"
    );
    assert!(
        status.signal().is_some() || status.code().is_some_and(|c| c >= 128),
        "{status}"
    );
    // Ein zweites kill ist ein no-op.
    handle.kill();
}

/// Der Bericht des Shims kommt durch `bwrap` bis zum Handle, und der Agent
/// erbt den Deskriptor nicht.
#[test]
fn isolation_check_reads_the_report() {
    let fx = fixture();
    if !Path::new("/bin/bash").exists() {
        eprintln!("skipping: the fake shim needs /bin/bash");
        return;
    }
    let Some(backend) = fx.real() else { return };
    let plan = backend
        .plan(
            &profile("default"),
            &fx.context(&["sh", "-c", "ls /proc/self/fd"]),
        )
        .expect("plan");
    let report_fd = plan
        .env
        .iter()
        .find(|(k, _)| k == ENV_REPORT_FD)
        .map(|(_, v)| v.clone())
        .expect("report fd");
    let handle = backend.launch(&plan).expect("bwrap starts");

    let results = backend.isolation_check(&handle);
    let status = wait(&handle);
    let output = handle.output().expect("captured");
    assert!(status.success(), "{status}: {}", text(&output.stderr));

    assert_eq!(results.len(), 3);
    let by = |check: IsolationCheck| results.iter().find(|r| r.check == check).unwrap();
    let network = by(IsolationCheck::NoNetworkInterface);
    assert!(network.passed, "{network:?}");
    assert!(network.diagnostic.is_none());
    assert!(network.evidence.contains("no_interfaces ok"), "{network:?}");
    let socket = by(IsolationCheck::SingleSocket);
    assert!(socket.passed, "{socket:?}");
    assert!(
        socket.evidence.contains("proxy"),
        "the evidence carries what the shim saw: {socket:?}"
    );
    // Die zweite Garantie steht auf beiden Zeilen: der Suchlauf zeigt, dass es
    // keine zweite Tür gibt, `bridge_listening`, dass die eine offen ist.
    assert!(socket.evidence.contains("single_socket ok"), "{socket:?}");
    assert!(
        socket.evidence.contains("bridge_listening ok"),
        "{socket:?}"
    );
    let seccomp = by(IsolationCheck::SeccompActive);
    assert!(!seccomp.passed, "{seccomp:?}");
    let diagnostic = seccomp
        .diagnostic
        .as_ref()
        .expect("a failed check has a diagnostic");
    assert_eq!(diagnostic.code.as_str(), "SANDBOX_016");
    assert!(
        diagnostic.why.contains("installs no filter"),
        "{}",
        diagnostic.why
    );

    let report = handle.report();
    assert!(report.is_complete());
    // Die fünf Zeilen und die zwei der Mounttabelle (HUM-437).
    assert_eq!(report.checks.len(), 7);

    let listing = text(&output.stdout);
    let fds: Vec<&str> = listing.lines().collect();
    assert!(
        !fds.contains(&report_fd.as_str()),
        "the agent must not inherit the report descriptor {report_fd}: {fds:?}"
    );
}

#[test]
fn isolation_check_without_a_report_is_sandbox_013() {
    let fx = fixture_with_shim(SILENT_SHIM);
    let Some(backend) = fx.real() else { return };
    let backend = backend.with_report_timeout(Duration::from_millis(300));
    let plan = backend
        .plan(&profile("default"), &fx.context(&["sleep", "2"]))
        .expect("plan");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let results = backend.isolation_check(&handle);
    handle.kill();
    assert_eq!(results.len(), 3);
    for result in &results {
        assert!(!result.passed, "{result:?}");
        let diagnostic = result.diagnostic.as_ref().expect("diagnostic");
        assert_eq!(diagnostic.code.as_str(), "SANDBOX_013", "{result:?}");
        assert!(result.evidence.contains("no CHECK line"), "{result:?}");
    }
    assert_eq!(
        results.iter().map(|r| r.check).collect::<Vec<_>>(),
        IsolationCheck::ALL.to_vec()
    );
}

/// Ein lauschender Listener allein ist nicht die zweite Garantie: findet der
/// Suchlauf des Shims einen zweiten Socket, ist `SingleSocket` rot, obwohl die
/// Bridge antwortet (Review-Befund vom 2026-09-03).
#[test]
fn a_second_socket_turns_the_second_guarantee_red() {
    let fx = fixture_with_shim(SECOND_SOCKET_SHIM);
    if !Path::new("/bin/bash").exists() {
        eprintln!("skipping: the fake shim needs /bin/bash");
        return;
    }
    let Some(backend) = fx.real() else { return };
    let plan = backend
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect("plan");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let results = backend.isolation_check(&handle);
    let _ = wait(&handle);

    let by = |check: IsolationCheck| {
        results
            .iter()
            .find(|r| r.check == check)
            .unwrap_or_else(|| panic!("{check:?} missing"))
    };
    let socket = by(IsolationCheck::SingleSocket);
    assert!(!socket.passed, "{socket:?}");
    let diagnostic = socket.diagnostic.as_ref().expect("a failed check reports");
    assert_eq!(diagnostic.code.as_str(), "SANDBOX_015");
    assert!(diagnostic.why.contains("/work/second.sock"), "{diagnostic}");
    assert!(
        socket.evidence.contains("bridge_listening ok"),
        "the open door stays in the evidence: {socket:?}"
    );
    assert!(by(IsolationCheck::NoNetworkInterface).passed);
    assert!(by(IsolationCheck::SeccompActive).passed);
}

/// Der Start braucht keinen Tokio-Kontext und überlebt das Ende des Threads,
/// der `launch` gerufen hat: `--die-with-parent` hängt am Thread des
/// Backends, nicht am Aufrufer.
#[test]
fn the_sandbox_outlives_the_calling_thread() {
    let fx = fixture();
    let Some(backend) = fx.real() else { return };
    let plan = backend
        .plan(
            &profile("default"),
            &fx.context(&["sh", "-c", "sleep 1; echo alive"]),
        )
        .expect("plan");
    let handle = std::thread::spawn(move || backend.launch(&plan).expect("bwrap starts"))
        .join()
        .expect("the calling thread ends first");
    let status = wait(&handle);
    let output = handle.output().expect("captured");
    assert!(status.success(), "{status}: {}", text(&output.stderr));
    assert_eq!(text(&output.stdout).trim(), "alive");
}

// --- HUM-263: geprüft wird, was eingehängt wird --------------------------------

/// Der Projektordner der Fixture und ein geschütztes Verzeichnis daneben,
/// jedes mit einer eigenen Markierung.
fn swap_fixture() -> (Fixture, PathBuf) {
    let fx = fixture();
    std::fs::write(fx.work.join("marker"), "checked\n").expect("marker");
    // Das Laufzeitverzeichnis ist geschützt (`MountPolicy::from_paths`); als
    // Projektordner lehnt der Plan es ab.
    let protected = fx.paths.runtime_dir().path;
    std::fs::create_dir_all(&protected).expect("runtime dir");
    std::fs::write(protected.join("marker"), "protected\n").expect("protected marker");
    (fx, protected)
}

/// Plant, tauscht den Projektordner gegen einen Symlink auf das geschützte
/// Verzeichnis und startet dann; liefert, was `/work/marker` in der Sandbox
/// sagt.
fn swap_between_plan_and_launch(fx: &Fixture, protected: &Path, backend: &Launcher) -> String {
    let plan = backend
        .plan(
            &profile("default"),
            &fx.context(&["sh", "-c", "cat /work/marker"]),
        )
        .expect("the folder passes the check while it is still a folder");

    // Der Angriff: zwischen Prüfung und Einhängen wird aus dem Ordner ein
    // Symlink auf ein Verzeichnis, das die Politik verbietet.
    std::fs::rename(&fx.work, fx.state.join("work.checked")).expect("move the folder away");
    std::os::unix::fs::symlink(protected, &fx.work).expect("plant the symlink");

    let handle = backend.launch(&plan).expect("bwrap starts");
    let status = wait(&handle);
    let output = handle.output().expect("captured");
    assert!(status.success(), "{status}: {}", text(&output.stderr));
    text(&output.stdout)
}

/// Mit `--bind-fd` (bubblewrap ab 0.10) sieht die Sandbox den geprüften
/// Ordner, nicht das Ziel des Symlinks, der danach an seine Stelle trat.
#[test]
fn a_folder_swapped_after_the_check_stays_the_checked_folder() {
    let (fx, protected) = swap_fixture();
    let Some(backend) = fx.real() else { return };
    if backend.version() < BIND_FD_VERSION {
        eprintln!("skipping: bwrap {} has no --bind-fd", backend.version());
        return;
    }
    let seen = swap_between_plan_and_launch(&fx, &protected, &backend);
    assert_eq!(seen, "checked\n", "the sandbox mounts what was checked");
}

/// Dasselbe über `/proc/self/fd/N`, den Weg für bubblewrap vor 0.10.
#[test]
fn a_folder_swapped_after_the_check_stays_the_checked_folder_without_bind_fd() {
    let (fx, protected) = swap_fixture();
    let Some(real) = fx.real() else { return };
    let backend = Launcher::from(BwrapBackend::unchecked(
        real.program(),
        MIN_BWRAP_VERSION,
        fx.paths.clone(),
    ))
    .with_stdio(StdioMode::Capture);
    let plan_args = strings(
        &backend
            .plan(&profile("default"), &fx.context(&["true"]))
            .expect("plan")
            .argv,
    );
    assert!(
        !plan_args.iter().any(|arg| arg == "--bind-fd"),
        "bwrap 0.8 does not know --bind-fd: {plan_args:?}"
    );
    let seen = swap_between_plan_and_launch(&fx, &protected, &backend);
    assert_eq!(seen, "checked\n", "the sandbox mounts what was checked");
}

/// `--bind-fd` schließt den Deskriptor in `bwrap`: Der Befehl erbt keinen
/// Deskriptor auf einen Ordner des Hosts, über den er mit `..` hinausfände.
#[test]
fn the_folder_descriptor_does_not_reach_the_command() {
    let fx = fixture();
    let Some(backend) = fx.real() else { return };
    if backend.version() < BIND_FD_VERSION {
        eprintln!("skipping: bwrap {} has no --bind-fd", backend.version());
        return;
    }
    let plan = backend
        .plan(
            &profile("default"),
            &fx.context(&["sh", "-c", "ls -l /proc/self/fd/ 2>&1; exit 0"]),
        )
        .expect("plan");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let status = wait(&handle);
    let output = handle.output().expect("captured");
    assert!(status.success(), "{status}: {}", text(&output.stderr));
    let links = text(&output.stdout);
    let host_work = fx.work.to_string_lossy().into_owned();
    assert!(
        links.contains("-> /dev/null") || links.contains("-> pipe:"),
        "the listing shows the descriptors at all: {links}"
    );
    assert!(
        !links.contains(&host_work) && !links.lines().any(|line| line.ends_with("-> /work")),
        "an inherited descriptor names the project folder: {links}"
    );
}

/// Die Einträge aus `mounts.extra_ro` und `mounts.extra_rw` gehen denselben
/// Weg: geöffnet, geprüft, per Deskriptor gebunden. Was beim Planen fehlt,
/// wird nicht eingehängt.
#[test]
fn extra_mounts_are_bound_by_descriptor_and_must_exist() {
    let fx = fixture();
    let backend = fx.unchecked();
    let tools = fx.state.join("tools");
    std::fs::create_dir_all(&tools).expect("tools");
    let data = fx.state.join("data");
    std::fs::create_dir_all(&data).expect("data");
    let extras = probe(&format!(
        "[mounts]\nextra_ro = [{:?}]\nextra_rw = [{:?}]\n",
        tools.to_str().unwrap(),
        data.to_str().unwrap()
    ));
    let plan = backend.plan(&extras, &fx.context(&["true"])).expect("plan");
    let args = strings(&plan.argv);
    let planned: Vec<String> = plan.fds.iter().map(|(fd, _)| fd.to_string()).collect();
    for (flag, dst) in [
        ("--ro-bind-fd", tools.to_str().unwrap()),
        ("--bind-fd", data.to_str().unwrap()),
    ] {
        let at = args
            .windows(3)
            .position(|w| w[0] == flag && w[2] == dst)
            .unwrap_or_else(|| panic!("{flag} FD {dst} is missing: {args:?}"));
        assert!(
            planned.contains(&args[at + 1]),
            "{} is inherited",
            args[at + 1]
        );
        assert_eq!(
            args.iter().filter(|arg| *arg == dst).count(),
            1,
            "{dst} only as the destination: {args:?}"
        );
    }

    let missing = probe(&format!(
        "[mounts]\nextra_ro = [{:?}]\n",
        fx.state.join("missing").to_str().unwrap()
    ));
    let err = backend
        .plan(&missing, &fx.context(&["true"]))
        .expect_err("a source that is not there is not mounted");
    assert_eq!(err.code.as_str(), "SANDBOX_006");
    assert!(err.why.contains("mounts.extra_ro"), "{}", err.why);
}

/// Ein nur lesbarer Bind des Aufrufers (`--tests-dir`) geht denselben Weg
/// wie die Erweiterungen: geöffnet, am Ort des Deskriptors gegen die Politik
/// geprüft, per Deskriptor gebunden, direkt vor dem Projektordner.
#[test]
fn a_read_only_bind_of_the_caller_is_pinned_and_checked() {
    let fx = fixture();
    let tests = fx.state.join("tests-escape");
    std::fs::create_dir_all(&tests).expect("tests dir");
    let plan = fx
        .unchecked()
        .with_read_only_bind(&tests, "/tests/escape")
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect("plan");
    let args = strings(&plan.argv);
    let at = args
        .windows(3)
        .position(|w| w[0] == "--ro-bind-fd" && w[2] == "/tests/escape")
        .unwrap_or_else(|| panic!("--ro-bind-fd FD /tests/escape is missing: {args:?}"));
    assert_eq!(args[at + 3], "--bind-fd", "right before the project folder");
    assert_eq!(args[at + 5], "/work");
    let planned: Vec<String> = plan.fds.iter().map(|(fd, _)| fd.to_string()).collect();
    assert!(
        planned.contains(&args[at + 1]),
        "{} is inherited",
        args[at + 1]
    );
    assert!(
        !args.iter().any(|arg| Path::new(arg) == tests),
        "never by path: {args:?}"
    );

    let protected = fx.paths.runtime_dir().path;
    std::fs::create_dir_all(&protected).expect("runtime dir");
    let err = fx
        .unchecked()
        .with_read_only_bind(&protected, "/tests/escape")
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect_err("a protected directory is refused");
    assert_eq!(err.code.as_str(), "SANDBOX_006");
    assert!(err.why.contains("/tests/escape"), "{}", err.why);
}

/// Der Aufrufer hat den Projektordner an einem aufgelösten Ort geprüft und
/// freigegeben (HUM-294). Führt derselbe Pfad beim Öffnen woandershin, weil
/// zwischen Prüfung und Plan ein Verweis an seine Stelle trat, wird nichts
/// eingehängt, auch wenn die Denylist das neue Ziel erlaubte.
#[test]
fn a_folder_that_no_longer_lies_where_it_was_approved_is_not_mounted() {
    let fx = fixture();
    let approved = fx.work.canonicalize().expect("the checked folder");
    let backend = fx.unchecked().with_approved_work_dir(&approved);
    backend
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect("the folder lies where it was approved");

    let elsewhere = fx.state.join("elsewhere");
    std::fs::create_dir(&elsewhere).expect("another folder");
    std::fs::rename(&fx.work, fx.state.join("work.checked")).expect("move the folder away");
    std::os::unix::fs::symlink(&elsewhere, &fx.work).expect("plant the link");
    fx.unchecked()
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect("without an approval only the deny list decides, and it allows the target");
    let err = backend
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect_err("the link leads away from the approved folder");
    assert_eq!(err.code.as_str(), "SANDBOX_006");
    let target = elsewhere.canonicalize().expect("the link target");
    assert!(
        err.why.contains(&approved.display().to_string())
            && err.why.contains(&target.display().to_string()),
        "{}",
        err.why
    );
}

// --- die Wegwerf-Sandbox (HUM-350) --------------------------------------------

/// Die Schicht eines Tests: im Laufzeitverzeichnis der Fixture, auf jedem
/// Dateisystem (das temporäre Verzeichnis der CI liegt auf der Platte).
fn layer(fx: &Fixture) -> humanitl_sandbox::Layer {
    humanitl_sandbox::Layer::create_with(
        &fx.paths.runtime_dir().path,
        humanitl_sandbox::TmpfsCheck::Skip,
    )
    .expect("the layer")
}

#[test]
fn plan_of_a_disposable_sandbox_mounts_the_project_as_the_lower_layer() {
    let fx = fixture();
    let layer = layer(&fx);
    let data = fx.state.join("data");
    std::fs::create_dir_all(&data).expect("data");
    let extras = probe(&format!(
        "[mounts]\nextra_rw = [{:?}]\n",
        data.to_str().unwrap()
    ));
    let backend = fx.unchecked().with_overlay(layer.dirs());
    let plan = backend.plan(&extras, &fx.context(&["true"])).expect("plan");
    let args = strings(&plan.argv);
    let at = window_at(&args, &["--overlay-src"]).expect("an overlay");
    assert!(args[at + 1].starts_with("/proc/self/fd/"), "{args:?}");
    let fd = args[at + 1].trim_start_matches("/proc/self/fd/").to_owned();
    assert!(
        plan.fds
            .iter()
            .any(|(planned, _)| planned.to_string() == fd),
        "the opened project folder is inherited"
    );
    assert_eq!(args[at + 2], "--overlay");
    assert_eq!(args[at + 3], layer.upper().to_string_lossy());
    assert_eq!(args[at + 4], layer.work().to_string_lossy());
    assert_eq!(args[at + 5], "/work");
    assert!(
        args.windows(3)
            .any(|w| w[0] == "--ro-bind-fd" && w[2] == data.to_str().unwrap()),
        "extra_rw is read-only in a disposable sandbox: {args:?}"
    );
    assert!(!args.iter().any(|arg| arg == "--bind-fd" || arg == "--bind"));
}

/// Review Runde 2, Punkt 1: Hält der Aufrufer den Projektordner schon offen,
/// hängt das Backend nur denselben Inode ein. Ein Umbenennen und ein neuer
/// Ordner unter demselben Pfad bestehen den Vergleich der Orte, nicht den der
/// Inodes.
///
/// Mutationsbeweis: Ohne den Vergleich in `PinnedMounts::open` plant das
/// Backend den neuen Ordner.
#[test]
fn plan_of_a_disposable_sandbox_mounts_only_the_folder_the_caller_holds() {
    use std::os::unix::fs::MetadataExt as _;

    let fx = fixture();
    let layer = layer(&fx);
    let meta = std::fs::metadata(&fx.work).expect("the project");
    let backend = fx
        .unchecked()
        .with_overlay(layer.dirs())
        .with_expected_work_inode(meta.dev(), meta.ino());
    backend
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect("the same folder plans");

    let moved = fx.state.join("work-moved");
    std::fs::rename(&fx.work, &moved).expect("rename");
    std::fs::create_dir_all(fx.work.join(".git/hooks")).expect("a new folder at the path");
    let err = backend
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect_err("another folder under the same path");
    assert_eq!(err.code.as_str(), "SANDBOX_006");
    assert!(
        err.why.contains("another directory took its path"),
        "{}",
        err.why
    );
}

#[test]
fn plan_of_a_disposable_sandbox_needs_overlay_support_and_a_writable_view() {
    let fx = fixture();
    let layer = layer(&fx);
    let old = Launcher::from(BwrapBackend::unchecked(
        "/usr/bin/bwrap",
        Version(0, 10, 0),
        fx.paths.clone(),
    ))
    .with_overlay(layer.dirs());
    let err = old
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect_err("0.10 has no --overlay");
    assert_eq!(err.code.as_str(), "SANDBOX_030");
    assert!(err.why.contains("0.11.0"), "{}", err.why);
    assert!(err.fix.is_some());

    let mut ctx = fx.context(&["true"]);
    ctx.work_mode = WorkMode::Ro;
    let err = fx
        .unchecked()
        .with_overlay(layer.dirs())
        .plan(&profile("default"), &ctx)
        .expect_err("read-only and disposable");
    assert_eq!(err.code.as_str(), "SANDBOX_030");
    assert!(err.why.contains("read-only"), "{}", err.why);
}

/// Die Probe, gegen die `sandbox.mode = "auto"` auflöst (HUM-357): dieselben
/// Bedingungen wie der Plan einer Wegwerf-Sandbox, ohne Schicht und ohne
/// etwas anzulegen, und jede fehlende mit ihrem eigenen Satz.
#[test]
fn the_disposable_probe_names_each_missing_condition() {
    let fx = fixture();
    let ctx = fx.context(&["true"]);
    let shm = Path::new("/dev/shm");
    let on_tmpfs = rustix::fs::statfs(shm)
        .is_ok_and(|stat| u64::try_from(stat.f_type).ok() == Some(0x0102_1994));
    if on_tmpfs {
        fx.unchecked()
            .with_runtime_dir(shm)
            .disposable_support(&profile("default"), &ctx)
            .expect("bubblewrap 0.11, rw and a tmpfs runtime directory");
    } else {
        eprintln!("/dev/shm is not tmpfs here; the positive case is skipped");
    }

    let old = Launcher::from(BwrapBackend::unchecked(
        "/usr/bin/bwrap",
        Version(0, 9, 0),
        fx.paths.clone(),
    ))
    .with_runtime_dir(shm);
    let err = old
        .disposable_support(&profile("default"), &ctx)
        .expect_err("0.9 has no --overlay");
    assert_eq!(err.code.as_str(), "SANDBOX_030");
    assert!(err.why.contains("bubblewrap 0.9.0"), "{}", err.why);

    let mut ro = fx.context(&["true"]);
    ro.work_mode = WorkMode::Ro;
    let err = fx
        .unchecked()
        .with_runtime_dir(shm)
        .disposable_support(&profile("default"), &ro)
        .expect_err("read-only project");
    assert_eq!(err.code.as_str(), "SANDBOX_030");
    assert!(err.why.contains("read-only"), "{}", err.why);

    // Ein Laufzeitverzeichnis auf der Platte, das es noch nicht gibt: Die
    // Probe fragt das nächste vorhandene Verzeichnis darüber und legt nichts an.
    let disk = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("hum357-runtime-{}", std::process::id()));
    let disk_is_tmpfs = rustix::fs::statfs(Path::new(env!("CARGO_TARGET_TMPDIR")))
        .is_ok_and(|stat| u64::try_from(stat.f_type).ok() == Some(0x0102_1994));
    if disk_is_tmpfs {
        eprintln!("the target directory is on tmpfs here; the disk case is skipped");
        return;
    }
    let err = fx
        .unchecked()
        .with_runtime_dir(&disk)
        .disposable_support(&profile("default"), &ctx)
        .expect_err("a runtime directory on disk");
    assert_eq!(err.code.as_str(), "SANDBOX_030");
    assert!(err.why.contains("not on tmpfs"), "{}", err.why);
    assert!(!disk.exists(), "the probe created the runtime directory");
}

/// Der Kern der Wegwerf-Sandbox mit echtem `bwrap`: Was der Agent schreibt,
/// ändert, löscht und als Symlink anlegt, erreicht das Projekt nicht; der
/// Diff nach dem Ende zeigt es, die Übernahme schreibt es (ohne den Symlink
/// nach draußen und ohne setuid), und das Verwerfen lässt nichts zurück.
///
/// Mutationsbeweis: Mit dem gewöhnlichen Bind statt des Overlays (in
/// `to_bwrap_args` den Zweig `inputs.overlay` übergehen) ist
/// `the project is untouched` rot.
#[test]
fn a_disposable_sandbox_never_writes_to_the_project() {
    use std::os::fd::AsFd as _;

    let fx = fixture();
    // `ESC5-SKIP` is the marker `tests/escape/esc-5-filesystem.sh` reads: a
    // machine without the backend or without `--overlay` (bubblewrap 0.11)
    // must never read as a sandbox that held.
    let Some(real) = fx
        .real()
        .filter(|real| real.version() >= humanitl_sandbox::MIN_OVERLAY_VERSION)
    else {
        eprintln!("ESC5-SKIP no sandbox backend with --overlay on this machine");
        return;
    };
    std::fs::write(fx.work.join("edit.txt"), "before\n").expect("edit");
    std::fs::write(fx.work.join("gone.txt"), "gone\n").expect("gone");
    std::fs::create_dir_all(fx.work.join("dir/sub")).expect("dir");
    std::fs::write(fx.work.join("dir/sub/f"), "f\n").expect("f");
    let data = fx.state.join("data");
    std::fs::create_dir_all(&data).expect("data");
    let mut extras = profile("default");
    extras.mounts.extra_rw = vec![data.clone()];
    let before = humanitl_sandbox::disposable::baseline(&fx.work).expect("baseline");
    let layer = layer(&fx);
    let backend = real.with_overlay(layer.dirs());
    let script = format!(
        "echo after > /work/edit.txt; echo new > /work/new.txt; rm /work/gone.txt; \
         rm -r /work/dir; mkdir -p /work/dir; echo again > /work/dir/x; \
         ln -s /etc/passwd /work/escape; chmod 4755 /work/new.txt 2>/dev/null; \
         if echo no > {}/written 2>/dev/null; then echo EXTRA-RW-WRITABLE; fi; \
         cat /work/edit.txt",
        data.display()
    );
    let plan = backend
        .plan(&extras, &fx.context(&["sh", "-c", &script]))
        .expect("plan");
    let handle = backend.launch(&plan).expect("bwrap starts");
    let status = wait(&handle);
    let output = handle.output().expect("captured");
    assert!(status.success(), "{status}: {}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "after\n",
        "the agent sees its own view"
    );

    let now = humanitl_sandbox::disposable::baseline(&fx.work).expect("after");
    assert_eq!(now.entries(), before.entries(), "the project is untouched");
    assert!(!data.join("written").exists(), "extra_rw stayed read-only");
    humanitl_sandbox::disposable::ensure_ended(&handle, None).expect("the sandbox has ended");

    let upper = humanitl_sandbox::worktree::open_root(&layer.upper()).expect("upper");
    let lower = humanitl_sandbox::worktree::open_root(&fx.work).expect("lower");
    let set = humanitl_sandbox::disposable::scan(upper.as_fd(), lower.as_fd(), &before);
    let listed: Vec<(String, humanitl_sandbox::ChangeKind)> = set
        .changes
        .iter()
        .map(|change| (change.rel.to_string_lossy().into_owned(), change.kind))
        .collect();
    for expected in [
        ("edit.txt", humanitl_sandbox::ChangeKind::Modified),
        ("new.txt", humanitl_sandbox::ChangeKind::Added),
        ("gone.txt", humanitl_sandbox::ChangeKind::Removed),
        ("dir/sub", humanitl_sandbox::ChangeKind::Removed),
        ("dir/x", humanitl_sandbox::ChangeKind::Added),
        ("escape", humanitl_sandbox::ChangeKind::SymlinkAdded),
    ] {
        assert!(
            listed.contains(&(expected.0.to_owned(), expected.1)),
            "{expected:?} is missing from {listed:?}"
        );
    }

    // Alles außer dem Symlink nach draußen.
    let ids: Vec<String> = set
        .changes
        .iter()
        .filter(|change| change.refused.is_none())
        .map(humanitl_sandbox::LayerChange::path_hash)
        .collect();
    let chosen = humanitl_sandbox::disposable::select(&set, &ids).expect("select");
    let report = humanitl_sandbox::disposable::apply(
        upper.as_fd(),
        lower.as_fd(),
        &before,
        &chosen,
        &humanitl_sandbox::ApplyOptions::default(),
    )
    .expect("apply");
    assert!(report.failed.is_none(), "{:?}", report.failed);
    assert_eq!(
        std::fs::read_to_string(fx.work.join("edit.txt")).unwrap(),
        "after\n"
    );
    assert!(!fx.work.join("gone.txt").exists());
    assert!(!fx.work.join("dir/sub").exists());
    assert_eq!(
        std::fs::read_to_string(fx.work.join("dir/x")).unwrap(),
        "again\n"
    );
    assert!(std::fs::symlink_metadata(fx.work.join("escape")).is_err());
    let mode = std::fs::metadata(fx.work.join("new.txt"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7000, 0, "no setuid bit reaches the host");

    let dir = layer.dir().to_path_buf();
    layer.discard().map_err(|(_, err)| err).expect("discard");
    assert!(!dir.exists(), "the upper layer is gone");
}

// --- die Kommandozeile vor und nach HUM-428 ------------------------------------

/// Die Kommandozeile eines Plans, ein Argument je Zeile, ohne das, was jeder
/// Lauf anders hat: Der Ordner des Fixtures wird `$STATE`, der einer
/// Wegwerf-Schicht `$LAYER`, und jeder geerbte Deskriptor `$FD<n>`, nach
/// seinem Platz in [`LaunchPlan::fds`].
fn normalized_argv(
    fx: &Fixture,
    plan: &LaunchPlan,
    layer: Option<&humanitl_sandbox::Layer>,
) -> String {
    let fds: Vec<String> = plan.fds.iter().map(|(fd, _)| fd.to_string()).collect();
    let state = fx.state.to_string_lossy().into_owned();
    let layer_dir = layer.map(|layer| layer.dir().to_string_lossy().into_owned());
    let mut lines = String::new();
    for arg in &plan.argv {
        let mut word = arg.to_string_lossy().into_owned();
        if let Some(dir) = &layer_dir {
            word = word.replace(dir.as_str(), "$LAYER");
        }
        word = word.replace(state.as_str(), "$STATE");
        if let Some(index) = fds.iter().position(|fd| *fd == word) {
            word = format!("$FD{index}");
        } else if let Some(index) = word
            .strip_prefix("/proc/self/fd/")
            .and_then(|rest| fds.iter().position(|fd| fd == rest))
        {
            word = format!("/proc/self/fd/$FD{index}");
        }
        lines.push_str(&word);
        lines.push('\n');
    }
    lines
}

/// Vergleicht mit `tests/snapshots/<name>`; mit `UPDATE_PLAN_SNAPSHOT=1`
/// schreibt es die Datei neu.
fn assert_plan_snapshot(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    if std::env::var_os("UPDATE_PLAN_SNAPSHOT").is_some() {
        std::fs::write(&path, actual).expect("write the snapshot");
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("{} is missing: {err}", path.display()));
    assert!(
        expected == actual,
        "{name} changed; the command line of this kind of session is no longer the old one\n\
         --- expected\n{expected}\n--- actual\n{actual}"
    );
}

/// HUM-428 hat die Optionen eines Starts aus den Builder-Methoden von
/// `BwrapBackend` in [`LaunchOptions`] gezogen, ohne dass sich eine Zeile
/// ändert: Die Dateien `plan-direct.argv.txt`, `plan-pty.argv.txt` und
/// `plan-disposable.argv.txt` stammen aus dem Stand vor dem Umbau, erzeugt mit
/// `BwrapBackend::unchecked(..)` ohne Builder, mit `with_stdio` und mit
/// `with_approved_work_dir`, `with_overlay` und `with_expected_work_inode`.
/// Jede Sitzungsart muss sie Byte für Byte treffen: direkt, gesammelt (dieselbe
/// Zeile wie direkt), am Pseudoterminal und als Wegwerf-Sandbox.
///
/// Wer die Zeile mit Absicht ändert, schreibt die Dateien neu:
///
/// ```text
/// UPDATE_PLAN_SNAPSHOT=1 cargo test -p humanitl-sandbox --test launcher the_command_line_of_every_kind_of_session_is_the_old_one
/// ```
#[test]
fn the_command_line_of_every_kind_of_session_is_the_old_one() {
    use std::os::unix::fs::MetadataExt as _;

    let fx = fixture();
    let ctx = fx.context(&["sh", "-c", "echo hi"]);
    let backend = BwrapBackend::unchecked("/usr/bin/bwrap", Version(0, 11, 0), fx.paths.clone());
    let pty = StdioMode::Pty { cols: 80, rows: 24 };
    let plan_with = |options: &LaunchOptions| {
        backend
            .plan(&PlanRequest::new(&profile("default"), &ctx, options))
            .expect("the plan builds")
    };

    let direct = plan_with(&LaunchOptions::default());
    assert_plan_snapshot("plan-direct.argv.txt", &normalized_argv(&fx, &direct, None));

    let capture = plan_with(&LaunchOptions {
        stdio: StdioMode::Capture,
        ..LaunchOptions::default()
    });
    assert_plan_snapshot(
        "plan-direct.argv.txt",
        &normalized_argv(&fx, &capture, None),
    );

    let terminal = plan_with(&LaunchOptions {
        stdio: pty,
        ..LaunchOptions::default()
    });
    assert_plan_snapshot("plan-pty.argv.txt", &normalized_argv(&fx, &terminal, None));

    let layer = layer(&fx);
    let meta = std::fs::metadata(&fx.work).expect("the project");
    let disposable = plan_with(&LaunchOptions {
        stdio: pty,
        approved_work_dir: Some(fx.work.canonicalize().expect("resolved")),
        expected_work_inode: Some((meta.dev(), meta.ino())),
        disposable: Some(DisposableLayer::Overlay(layer.dirs())),
        ..LaunchOptions::default()
    });
    assert_plan_snapshot(
        "plan-disposable.argv.txt",
        &normalized_argv(&fx, &disposable, Some(&layer)),
    );
}

/// Eine Wegwerf-Schicht in der Form eines anderen Backends wird abgelehnt und
/// nie still übergangen: bwrap nimmt ein Overlay, keinen Klon.
#[test]
fn a_clone_is_no_disposable_layer_for_bwrap() {
    let fx = fixture();
    let options = LaunchOptions {
        disposable: Some(DisposableLayer::Clone(fx.state.join("clone"))),
        ..LaunchOptions::default()
    };
    let err = BwrapBackend::unchecked("/usr/bin/bwrap", Version(0, 11, 0), fx.paths.clone())
        .plan(&PlanRequest::new(
            &profile("default"),
            &fx.context(&["true"]),
            &options,
        ))
        .expect_err("a clone under bwrap");
    assert_eq!(err.code.as_str(), "SANDBOX_030");
    assert!(err.why.contains("not the clone"), "{}", err.why);
}

/// The plan of the fallback names bwrap without its place. It is for display
/// only: a launch says what is missing and starts nothing.
#[test]
fn a_plan_without_a_found_bwrap_is_for_display_only() {
    let fx = fixture();
    let env = fx.paths.env().clone().with("PATH", "/nonexistent");
    let backend = BwrapBackend::fallback(humanitl_config::Paths::new(env));
    let plan = backend
        .plan(&PlanRequest::new(
            &profile("default"),
            &fx.context(&["true"]),
            &LaunchOptions::default(),
        ))
        .expect("the plan builds");
    let err = backend.launch(&plan).expect_err("nothing was found");
    assert_eq!(err.code.as_str(), "SANDBOX_001");
    assert!(err.why.contains("/nonexistent"), "{}", err.why);
}

/// Without any bwrap a working copy is refused for that reason, with the step
/// that brings one. No version is named, for none was measured.
#[test]
fn a_working_copy_without_any_bwrap_says_that_there_is_none() {
    let fx = fixture();
    let env = fx.paths.env().clone().with("PATH", "/nonexistent");
    let paths = humanitl_config::Paths::new(env);
    let missing = BwrapBackend::detect(paths.clone()).expect_err("no bwrap there");
    let fallback = BwrapBackend::fallback(paths);
    assert_eq!(fallback.version(), None);
    assert_eq!(fallback.tool_version(), "");
    let (profile, session, options) = (
        profile("default"),
        fx.context(&["true"]),
        LaunchOptions::default(),
    );
    let request = PlanRequest::new(&profile, &session, &options);
    let err = fallback
        .clone()
        .because(&missing)
        .disposable_support(&request)
        .expect_err("no bwrap there");
    assert_eq!(err.code.as_str(), "SANDBOX_001");
    assert_eq!(err.fix, missing.fix);
    assert!(err.fix.is_some());
    let bare = fallback.disposable_support(&request).expect_err("unasked");
    assert_eq!(bare.code.as_str(), "SANDBOX_001");
    for why in [&err.why, &bare.why] {
        assert!(!why.contains("0.8.0"), "{why}");
    }
}

/// Where the bwrap found is too old for a working copy, the finding names the
/// one the search passed over before it.
#[test]
fn an_old_bwrap_names_the_one_that_was_passed_over() {
    let fx = fixture();
    let dir = tempfile::tempdir().unwrap();
    let [first, second] = ["first", "second"].map(|name| {
        let folder = dir.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        write_executable(&folder.join("bwrap"), "#!/bin/sh\necho bubblewrap 0.10.0\n");
        folder
    });
    humanitl_config::system_tool::stand_ins_in(&second);
    let search = std::env::join_paths([&first, &second]).unwrap();
    let env = fx
        .paths
        .env()
        .clone()
        .with("PATH", search.to_str().unwrap());
    let backend = BwrapBackend::detect(humanitl_config::Paths::new(env)).expect("the second one");
    let layer = layer(&fx);
    let err = Launcher::from(backend)
        .with_overlay(layer.dirs())
        .plan(&profile("default"), &fx.context(&["true"]))
        .expect_err("0.10 has no --overlay");
    assert_eq!(err.code.as_str(), "SANDBOX_030");
    let place = first.join("bwrap").display().to_string();
    assert!(err.why.contains(&place), "{}", err.why);
    assert!(err.why.contains("passed over"), "{}", err.why);
}
