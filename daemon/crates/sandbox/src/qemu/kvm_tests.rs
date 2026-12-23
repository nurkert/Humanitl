//! Der Shim als `init` eines Gastkernels, mit echter KVM (HUM-465).
//!
//! Die Tests starten über [`super::test_vm`] eine micro-VM wie die Endform
//! des Spikes. Ohne `/dev/kvm`, ohne die Pakete der Kernel-Stufe oder ohne
//! den gebauten Shim überspringen sie mit Grund auf stderr (`skipped: ...`);
//! mit `HUMANITL_REQUIRE_KVM=1`, wie im CI-Job `kvm-tests`, scheitern sie
//! stattdessen mit dem Befund.
//!
//! Kernel und Module kommen aus `HUMANITL_TEST_VM_KERNEL` und
//! `HUMANITL_TEST_VM_MODULES`, sonst aus `/boot` und `/usr/lib/modules` des
//! laufenden Kernels (dieselben Vorgaben wie `sandbox.qemu.kernel` und
//! `sandbox.qemu.modules`). `HUMANITL_TEST_VM_CONSOLE=1` schreibt zur
//! Fehlersuche die Ausgabe des Gasts mit, im Startweg der Tests wie in den
//! Sitzungen des Adapters (HUM-471, [`super::test_machine`]); die Endform
//! hat keine Konsole.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use humanitl_config::{Env, QemuConfig};

use super::prerequisites::resolve;
use super::test_vm::{self, DOOR_PORT, Outcome, Spec};
use crate::bridge_env::{CHECK_NAMES, parse_check_line};

mod hardened;
mod masks;
mod own_code;

/// Setzt der CI-Job `kvm-tests`: Fehlt etwas, scheitert der Test.
const REQUIRE_ENV: &str = "HUMANITL_REQUIRE_KVM";

/// Ob ein fehlender Teil ein Fehlschlag ist.
fn required() -> bool {
    std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1")
}

/// Überspringt mit Grund, oder scheitert unter [`REQUIRE_ENV`].
fn unavailable(test: &str, why: &str) {
    assert!(
        !required(),
        "{test} needs KVM and the packages of the kernel level, and {REQUIRE_ENV}=1 requires \
         them: {why}"
    );
    eprintln!("skipped: {test}: {why}; set {REQUIRE_ENV}=1 to make this a failure");
}

/// Der gebaute Shim neben dem Testprogramm.
fn built_shim() -> Option<PathBuf> {
    let mut dir = std::env::current_exe().ok()?;
    dir.pop();
    if dir.ends_with("deps") {
        dir.pop();
    }
    Some(dir.join("humanitl-shim")).filter(|shim| shim.is_file())
}

/// Alles für einen Start, oder `None` nach [`unavailable`].
fn spec(test: &str, command: &str) -> Option<(Spec, tempfile::TempDir)> {
    let config = QemuConfig {
        kernel: std::env::var_os("HUMANITL_TEST_VM_KERNEL").map(PathBuf::from),
        modules: std::env::var_os("HUMANITL_TEST_VM_MODULES").map(PathBuf::from),
        ..QemuConfig::default()
    };
    let resolved = match resolve(&Env::from_process(), &config) {
        Ok(resolved) => resolved,
        Err(d) => {
            unavailable(test, &format!("{}: {}", d.code, d.why));
            return None;
        }
    };
    let Some(shim) = built_shim() else {
        unavailable(
            test,
            "the shim is not built next to the test binary (cargo build -p humanitl-shim)",
        );
        return None;
    };
    let project = tempfile::tempdir().expect("project directory");
    std::fs::write(project.path().join("pin"), "pin\n").expect("pin file");
    let spec = Spec {
        resolved,
        shim,
        project: project.path().to_path_buf(),
        command: vec!["/bin/bash".to_owned(), "-c".to_owned(), command.to_owned()],
        extra_modules: Vec::new(),
        console: console_wanted(),
    };
    Some((spec, project))
}

/// Ob die Konsole des Gasts mitläuft (`HUMANITL_TEST_VM_CONSOLE=1`), nur zur
/// Fehlersuche; im gegateten Lauf der CI nie.
fn console_wanted() -> bool {
    std::env::var_os("HUMANITL_TEST_VM_CONSOLE").is_some_and(|value| value == "1")
}

/// Alles, was ein Fehlschlag zeigen soll.
fn shown(outcome: &Outcome) -> String {
    format!(
        "report:\n  {}\ndoor:\n  {}\nemulator exit: {:?}\nterminal:\n{}\nhelpers:\n{}\nconsole:\n{}",
        outcome.report.join("\n  "),
        outcome.door.join("\n  "),
        outcome.exit,
        String::from_utf8_lossy(&outcome.terminal),
        outcome.helpers,
        outcome
            .console
            .as_deref()
            .unwrap_or("(off; HUMANITL_TEST_VM_CONSOLE=1 records it)"),
    )
}

/// Der Agent im Gast, nach beiden Filtern: Er liest die Modulsperre, prüft,
/// dass er kein `AF_VSOCK` öffnen kann, und stellt zwei Anfragen an
/// `127.0.0.1:3128`; die zweite trägt die Antwort der ersten, so dass die
/// Tür sie nur sieht, wenn beide Richtungen gingen.
const AGENT: &str = r#"
locked=$(cat /proc/sys/kernel/modules_disabled 2>&1 | tr -c 'a-zA-Z0-9\n' _)
vsock=$(python3 -c '
import socket
try:
    socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
    print("open")
except PermissionError:
    print("EPERM")
except OSError as err:
    print("errno%d" % err.errno)
' 2>/dev/null || echo no-python)
exec 3<>/dev/tcp/127.0.0.1/3128 || exit 3
printf 'GET /probe?modules_disabled=%s&vsock=%s HTTP/1.0\r\n\r\n' "$locked" "$vsock" >&3
reply=$(cat <&3)
exec 3<&-
body=${reply##*$'\r\n\r\n'}
exec 4<>/dev/tcp/127.0.0.1/3128 || exit 4
printf 'GET /ack?reply=%s HTTP/1.0\r\n\r\n' "$body" >&4
cat <&4 >/dev/null
"#;

/// HUM-465, Integration: der Shim als `init`; die Tür antwortet auf eine
/// Anfrage nach dem Einsetzen der Filter, die Module sind gesperrt, der
/// Agent hat kein `AF_VSOCK`, und jede Prüfung des Shims ist grün.
#[test]
fn the_shim_as_init_locks_modules_and_the_door_answers_after_the_filter() {
    let test = "the_shim_as_init_locks_modules_and_the_door_answers_after_the_filter";
    let Some((spec, _project)) = spec(test, AGENT) else {
        return;
    };
    let outcome = test_vm::run(&spec).unwrap_or_else(|why| panic!("the guest did not run: {why}"));
    let shown = shown(&outcome);

    // Die Prüfungen des Shims, unverändert dieselben wie unter bwrap, dazu
    // die Mounttabelle mit `/work` über Tag und Inode.
    let checks: Vec<_> = outcome
        .report
        .iter()
        .filter_map(|line| parse_check_line(line))
        .collect();
    for name in CHECK_NAMES.iter().chain(&["mounts_match", "mounts_pinned"]) {
        let check = checks
            .iter()
            .find(|check| check.name == *name)
            .unwrap_or_else(|| panic!("no CHECK {name}\n{shown}"));
        assert!(check.ok, "CHECK {name} failed: {}\n{shown}", check.evidence);
    }
    let evidence = |name: &str| {
        checks
            .iter()
            .find(|check| check.name == name)
            .map(|check| check.evidence.clone())
            .unwrap_or_default()
    };
    assert!(
        evidence("bridge_listening").contains(&format!("->vsock:2:{DOOR_PORT}")),
        "the bridge does not lead to the door over vsock\n{shown}"
    );
    assert!(
        evidence("families").contains("socket(AF_VSOCK,SOCK_STREAM)=EPERM"),
        "the agent's filter does not refuse AF_VSOCK\n{shown}"
    );

    // Module geladen und gesperrt, bevor der Bericht begann.
    let modules = outcome
        .report
        .iter()
        .find(|line| line.starts_with("MODULES "))
        .unwrap_or_else(|| panic!("no MODULES line\n{shown}"));
    for name in [
        "vsock",
        "vmw_vsock_virtio_transport_common",
        "vmw_vsock_virtio_transport",
    ] {
        assert!(
            modules.contains(&format!("{name}=")),
            "{name} missing\n{shown}"
        );
    }
    assert!(modules.ends_with("modules_disabled=1"), "{shown}");

    // Die Tür: zwei Anfragen des Agenten, nach beiden Filtern gestellt. Die
    // erste sagt, was der Agent sah: die Sperre gesetzt (eine Probe „Modul
    // nach dem Start laden" scheitert für jeden Prozess, auch Root), kein
    // vsock. Die zweite trägt die Antwort der ersten zurück.
    assert_eq!(
        outcome.door.len(),
        2,
        "the agent's requests did not both reach the door\n{shown}"
    );
    assert_eq!(
        outcome.door[0], "GET /probe?modules_disabled=1&vsock=EPERM HTTP/1.0",
        "{shown}"
    );
    assert_eq!(
        outcome.door[1], "GET /ack?reply=door-ok-1 HTTP/1.0",
        "{shown}"
    );
    assert!(outcome.exit.is_some(), "the guest did not end\n{shown}");
}

/// HUM-465: Scheitert ein Modul, schreibt der Shim eine `CHECK`-Zeile, der
/// Agent startet nie, und der Gast geht aus.
#[test]
fn a_module_that_cannot_load_powers_the_guest_off_before_the_agent() {
    let test = "a_module_that_cannot_load_powers_the_guest_off_before_the_agent";
    let Some((mut spec, _project)) = spec(test, AGENT) else {
        return;
    };
    spec.extra_modules = vec!["hum465_no_such_module".to_owned()];
    let outcome = test_vm::run(&spec).unwrap_or_else(|why| panic!("the guest did not run: {why}"));
    let shown = shown(&outcome);
    let failed: Vec<_> = outcome
        .report
        .iter()
        .filter_map(|line| parse_check_line(line))
        .collect();
    assert_eq!(failed.len(), 1, "{shown}");
    assert_eq!(failed[0].name, "seccomp_applied", "{shown}");
    assert!(!failed[0].ok, "{shown}");
    assert_eq!(
        failed[0].evidence, "modules:not-found:hum465_no_such_module",
        "{shown}"
    );
    assert!(outcome.door.is_empty(), "the agent ran\n{shown}");
    assert!(
        outcome.exit.is_some(),
        "the guest did not power off\n{shown}"
    );
}

/// HUM-465: Laden die vsock-Module nicht (hier: ein Modulverzeichnis ohne
/// Module), hat der Shim keinen Weg zum Host und schreibt nichts; der Gast
/// geht aus. Der Startweg macht daraus eine gescheiterte Prüfung, nie ein
/// stilles Nichts.
#[test]
fn a_guest_without_its_vsock_modules_ends_as_a_failed_check() {
    let test = "a_guest_without_its_vsock_modules_ends_as_a_failed_check";
    let Some((mut spec, _project)) = spec(test, AGENT) else {
        return;
    };
    let empty = tempfile::tempdir().expect("empty module directory");
    spec.resolved.modules = empty.path().to_path_buf();
    let outcome = test_vm::run(&spec).unwrap_or_else(|why| panic!("the guest did not run: {why}"));
    let shown = shown(&outcome);
    assert_eq!(outcome.report, [test_vm::NO_REPORT], "{shown}");
    let check = parse_check_line(&outcome.report[0]).expect("a CHECK line");
    assert!(!check.ok, "{shown}");
    assert!(check.evidence.starts_with("no-report:"), "{shown}");
    assert!(outcome.door.is_empty(), "the agent ran\n{shown}");
    assert!(
        outcome.exit.is_some(),
        "the guest did not power off\n{shown}"
    );
}

/// Der Agent des Terminal-Tests: Er meldet sich, liest eine Zeile, nennt sie
/// mit der Größe seines Terminals und endet auf die nächste.
const TERMINAL_AGENT: &str = r#"
test -t 0 && test -t 1 && echo TTY-OK
echo READY
read -r line
echo "GOT $line SIZE $(stty size)"
read -r _
exit 0
"#;

/// HUM-443, Integration: Im Gast öffnet der Shim das Terminal, der Host
/// verbindet sich über das vsock-Gerät mit dem einen Port des Shims, schickt
/// Größe und Eingabe und liest die Ausgabe; eine weitere Shell öffnet sich
/// über denselben Kanal und meldet ihren Exit-Code.
#[test]
fn the_host_drives_the_guests_terminal_and_a_second_shell_over_the_stream() {
    let test = "the_host_drives_the_guests_terminal_and_a_second_shell_over_the_stream";
    let Some((spec, _project)) = spec(test, TERMINAL_AGENT) else {
        return;
    };
    let wait = std::time::Duration::from_secs(30);
    let mut steps: Vec<String> = Vec::new();
    let outcome = test_vm::run_with(&spec, |session| {
        if !session.wait_for("READY", wait) {
            steps.push(format!("no READY: {:?}", session.text()));
            return;
        }
        session.door.agent_size(100, 30).expect("the size goes out");
        session
            .door
            .agent_input(b"hello\n")
            .expect("the input goes out");
        if !session.wait_for("GOT hello SIZE 30 100", wait) {
            steps.push(format!("no echo with the new size: {:?}", session.text()));
        }
        match session.door.open(
            &[
                "/bin/sh".to_owned(),
                "-c".to_owned(),
                "test -t 0 && echo SHELL-TTY; exit 3".to_owned(),
            ],
            80,
            24,
        ) {
            Ok(shell) => {
                let mut output = Vec::new();
                let code = shell.pump(|bytes| output.extend_from_slice(bytes));
                let output = String::from_utf8_lossy(&output).into_owned();
                if code != 3 || !output.contains("SHELL-TTY") {
                    steps.push(format!("the shell ended with {code}: {output:?}"));
                }
            }
            Err(err) => steps.push(format!("no second shell: {}", err.why)),
        }
        session
            .door
            .agent_input(b"bye\n")
            .expect("the input goes out");
        let deadline = std::time::Instant::now() + wait;
        while session.door.agent_exit().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if session.door.agent_exit() != Some(0) {
            steps.push(format!(
                "the agent's exit over the stream: {:?}",
                session.door.agent_exit()
            ));
        }
    })
    .unwrap_or_else(|why| panic!("the guest did not run: {why}"));
    let shown = shown(&outcome);
    assert!(steps.is_empty(), "{}\n{shown}", steps.join("\n"));
    let terminal = String::from_utf8_lossy(&outcome.terminal);
    assert!(
        terminal.contains("TTY-OK"),
        "the agent has a terminal\n{shown}"
    );
    let checks: Vec<_> = outcome
        .report
        .iter()
        .filter_map(|line| parse_check_line(line))
        .collect();
    assert!(
        checks.iter().all(|check| check.ok) && !checks.is_empty(),
        "every check of the shim is green\n{shown}"
    );
    assert!(outcome.exit.is_some(), "the guest did not end\n{shown}");
}

/// HUM-443, Review: Das Ende des Steuerkanals ist die Lebensleine im Gast.
/// Der Agent überhört `SIGTERM`; legt der Host den Strom auf, beendet der
/// Shim nach der Frist alles und schaltet den Gast aus.
#[test]
fn the_guest_powers_off_when_the_host_hangs_up_the_stream() {
    let test = "the_guest_powers_off_when_the_host_hangs_up_the_stream";
    let agent = "trap '' TERM; echo READY; while :; do sleep 0.1; done";
    let Some((spec, _project)) = spec(test, agent) else {
        return;
    };
    let mut hung_up = None;
    let outcome = test_vm::run_with(&spec, |session| {
        if session.wait_for("READY", std::time::Duration::from_secs(30)) {
            session.door.hang_up();
            hung_up = Some(std::time::Instant::now());
        }
    })
    .unwrap_or_else(|why| panic!("the guest did not run: {why}"));
    let ended = std::time::Instant::now();
    let shown = shown(&outcome);
    let hung_up = hung_up.unwrap_or_else(|| panic!("the agent never started\n{shown}"));
    assert!(
        outcome.exit.is_some(),
        "the guest did not power off\n{shown}"
    );
    // `KILL_GRACE`, das Nachreichen des Berichts und das Ausschalten.
    let took = ended - hung_up;
    assert!(
        took < crate::KILL_GRACE + std::time::Duration::from_secs(15),
        "the guest outlived its stream by {took:?}\n{shown}"
    );
}

/// Der Agent des Einfüge-Tests (HUM-497): rohes Terminal, drei Sekunden
/// Pause, dann Prüfsumme und Länge der ersten 300 KiB, die er liest.
const PASTE_AGENT: &str = r#"
stty raw -echo
printf 'READY\r\n'
sleep 3
printf 'SUM %s\r\n' "$(head -c 307200 | cksum)"
exit 0
"#;

/// HUM-497, Integration: 300 KiB Eingabe an den Agenten im Gast, der erst
/// nach einer Pause liest, gehen in einem Schreiben hinaus, das Erfolg
/// meldet, und kommen ganz an. Vor HUM-497 verwarf der Shim alles über
/// 64 KiB in seiner Schlange, während das Schreiben Erfolg meldete.
#[test]
fn a_large_paste_reaches_the_guests_slow_agent_whole() {
    let test = "a_large_paste_reaches_the_guests_slow_agent_whole";
    let Some((spec, _project)) = spec(test, PASTE_AGENT) else {
        return;
    };
    let total = 300 * 1024;
    let payload: Vec<u8> = (0..total)
        .map(|i| b'a' + u8::try_from(i % 26).expect("below 26"))
        .collect();
    let expected = host_cksum(&payload);
    let wait = Duration::from_secs(30);
    let mut steps: Vec<String> = Vec::new();
    let outcome = test_vm::run_with(&spec, |session| {
        if !session.wait_for("READY", wait) {
            steps.push(format!("no READY: {:?}", session.text()));
            return;
        }
        let started = Instant::now();
        if let Err(err) = session.door.agent_input(&payload) {
            steps.push(format!(
                "the paste failed after {:?}: {err}",
                started.elapsed()
            ));
            return;
        }
        if !session.wait_for(&format!("SUM {expected}"), wait) {
            steps.push(format!(
                "the agent did not read all {total} bytes: {:?}",
                session.text()
            ));
        }
    })
    .unwrap_or_else(|why| panic!("the guest did not run: {why}"));
    let shown = shown(&outcome);
    assert!(steps.is_empty(), "{}\n{shown}", steps.join("\n"));
}

/// Was `cksum` auf dem Host zu `bytes` sagt, wie der Agent es druckt.
fn host_cksum(bytes: &[u8]) -> String {
    use std::io::Write as _;
    let mut child = std::process::Command::new("cksum")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("cksum runs on the host");
    child
        .stdin
        .take()
        .expect("a pipe")
        .write_all(bytes)
        .expect("cksum takes the bytes");
    let output = child.wait_with_output().expect("cksum ends");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

// ---- the adapter (HUM-444) --------------------------------------------------

/// Eine Sitzung über den Adapter: Pfade in einem Ordner, ein Proxy, der auf
/// jede Anfrage `door-ok` antwortet, CA, Projekt und das Backend, das ein
/// Start seit der Zulassung (HUM-449) bekommt: `sandbox.backend = "qemu"` mit
/// `sandbox.min_isolation = "kernel"`, gewählt von `choose_backend` und
/// gesucht von `Backend::detect`, ohne Umgehung.
struct Harness {
    dir: tempfile::TempDir,
    backend: crate::Backend,
    project: PathBuf,
    proxy: PathBuf,
}

// The module is test-only already; the attribute also marks the rest of the
// file for `tests/feature_gate.rs`, which looks for it before a use of the
// bypass.
#[cfg(test)]
impl Drop for Harness {
    /// Das Verzeichnis dieses Daemons unter `/run/user/<uid>` geht mit,
    /// wenn keine Sitzung mehr darin liegt. Scheitert der Test und lief die
    /// Konsole mit (`HUMANITL_TEST_VM_CONSOLE=1`), steht die Ausgabe jedes
    /// Gasts dieses Tests in seiner Meldung (HUM-471).
    fn drop(&mut self) {
        super::test_machine::set(super::test_machine::TestMachine::default());
        if std::thread::panicking() {
            eprintln!("{}", self.consoles());
        }
        let paths = humanitl_config::Paths::new(Env::from_pairs([(
            "XDG_RUNTIME_DIR",
            self.dir.path().join("xdg").to_string_lossy().into_owned(),
        )]));
        if let Some(instance) = super::instance_dir(&paths) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while std::fs::remove_dir(&instance).is_err()
                && instance.exists()
                && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

impl Harness {
    fn new(test: &str) -> Option<Self> {
        Self::with_machine(test, 512, 1)
    }

    /// Wie [`Harness::new`], mit `memory_mib` Speicher und `cpus` vCPU
    /// (HUM-485: die Messung mit der Vorgabe eines großen Rechners).
    fn with_machine(test: &str, memory_mib: u64, cpus: u32) -> Option<Self> {
        if built_shim().is_none() {
            unavailable(test, "the shim is not built next to the test binary");
            return None;
        }
        let dir = tempfile::Builder::new()
            .prefix("h444-")
            .tempdir_in("/tmp")
            .expect("tempdir");
        let home = dir.path().join("home");
        let xdg = dir.path().join("xdg");
        for path in [&home, &xdg] {
            std::fs::create_dir_all(path).unwrap();
        }
        let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_owned());
        let paths = humanitl_config::Paths::new(Env::from_pairs([
            ("HOME", home.to_string_lossy().into_owned()),
            ("XDG_RUNTIME_DIR", xdg.to_string_lossy().into_owned()),
            ("PATH", path),
        ]));
        let sandbox = humanitl_config::SandboxRef {
            backend: humanitl_config::SandboxBackendName::Qemu,
            min_isolation: humanitl_config::MinIsolation::Kernel,
            qemu: QemuConfig {
                kernel: std::env::var_os("HUMANITL_TEST_VM_KERNEL").map(PathBuf::from),
                modules: std::env::var_os("HUMANITL_TEST_VM_MODULES").map(PathBuf::from),
                memory_mib: Some(memory_mib),
                cpus: Some(cpus),
                ..QemuConfig::default()
            },
            ..humanitl_config::SandboxRef::default()
        };
        // Die Wahl selbst scheitert nie: Die Stufe ist zugelassen und erfüllt
        // die Untergrenze. Nur eine fehlende Voraussetzung lässt den Test aus.
        let choice = crate::choose_backend(&sandbox, crate::AUTO_BACKEND)
            .unwrap_or_else(|d| panic!("the choice refused: {}: {}", d.code, d.why));
        assert_eq!(choice.name, crate::VM_BACKEND);
        let backend = match crate::Backend::detect(choice.name, paths.clone(), &sandbox) {
            Ok(backend) => backend,
            Err(d) => {
                assert_eq!(d.code.as_str(), "SANDBOX_045", "{}", d.why);
                unavailable(test, &format!("{}: {}", d.code, d.why));
                return None;
            }
        };
        let proxy = paths.proxy_socket();
        std::fs::create_dir_all(proxy.parent().unwrap()).unwrap();
        answer_proxy(&proxy);
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("pin"), "pin\n").unwrap();
        std::fs::write(project.join(".env"), "SECRET=yes\n").unwrap();
        std::fs::write(dir.path().join("ca.crt"), "ca\n").unwrap();
        if console_wanted() {
            let console = dir.path().join("console");
            std::fs::create_dir_all(&console).unwrap();
            super::test_machine::set(super::test_machine::TestMachine {
                console: Some(console),
                vsock_relay: None,
                extra_process: None,
                unit_properties: Vec::new(),
                ..super::test_machine::TestMachine::default()
            });
        }
        Some(Self {
            dir,
            backend,
            project,
            proxy,
        })
    }

    /// Die Konsole jedes Gasts dieses Tests, oder warum es keine gibt.
    fn consoles(&self) -> String {
        let dir = self.dir.path().join("console");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return "console: (off; HUMANITL_TEST_VM_CONSOLE=1 records it)".to_owned();
        };
        let mut text = String::new();
        for entry in entries.flatten() {
            let content = std::fs::read_to_string(entry.path()).unwrap_or_default();
            let _ = std::fmt::Write::write_fmt(
                &mut text,
                format_args!(
                    "console of {}:\n{content}\n",
                    entry.file_name().to_string_lossy()
                ),
            );
        }
        text
    }

    fn session(
        &self,
        command: &str,
        files: Vec<crate::agent::SandboxFile>,
    ) -> crate::SessionContext {
        crate::SessionContext {
            session: humanitl_core::ids::SessionId::new(),
            work_src: self.project.clone(),
            work_mode: humanitl_config::WorkMode::Rw,
            proxy_socket_src: self.proxy.clone(),
            ca_cert_src: self.dir.path().join("ca.crt"),
            ca_bundle_src: self.dir.path().join("ca.crt"),
            shim_src: built_shim().unwrap(),
            session_env: vec![("HUMANITL_SESSION".to_owned(), "kvm".to_owned())],
            command: vec![
                std::ffi::OsString::from("/bin/bash"),
                std::ffi::OsString::from("-c"),
                std::ffi::OsString::from(command),
            ],
            files,
            agent_depot: crate::agent::depot::DepotSession::default(),
            agent_program: None,
        }
    }

    /// Plan und Start mit Terminal im Strom-Modus; die Ausgabe des Agenten
    /// kommt über den Empfänger.
    fn launch(
        &self,
        command: &str,
    ) -> (
        crate::SandboxHandle,
        std::sync::mpsc::Receiver<crate::OutputChunk>,
    ) {
        self.launch_with(command, Vec::new())
    }

    /// Wie [`Harness::launch`], mit Dateien des Adapters.
    fn launch_with(
        &self,
        command: &str,
        files: Vec<crate::agent::SandboxFile>,
    ) -> (
        crate::SandboxHandle,
        std::sync::mpsc::Receiver<crate::OutputChunk>,
    ) {
        use crate::SandboxBackend as _;
        let (plan, output) = self.plan_with(command, files, None);
        let handle = self
            .backend
            .launch(&plan)
            .unwrap_or_else(|d| panic!("launch: {}: {}", d.code, d.why));
        (handle, output)
    }

    /// Der Plan einer Sitzung mit Terminal im Strom-Modus; die Ausgabe des
    /// Agenten kommt über den Empfänger. `probe` ist die Probe, die der Shim
    /// als Root im Gast startet (HUM-445).
    fn plan_with(
        &self,
        command: &str,
        files: Vec<crate::agent::SandboxFile>,
        probe: Option<&str>,
    ) -> (
        crate::LaunchPlan,
        std::sync::mpsc::Receiver<crate::OutputChunk>,
    ) {
        self.plan_options(command, files, probe, |_| {})
    }

    /// Wie [`Harness::plan_with`]; `edit` ändert die Optionen davor, etwa
    /// um eine Wegwerf-Schicht zu nennen (HUM-446).
    fn plan_options(
        &self,
        command: &str,
        files: Vec<crate::agent::SandboxFile>,
        probe: Option<&str>,
        edit: impl FnOnce(&mut crate::LaunchOptions),
    ) -> (
        crate::LaunchPlan,
        std::sync::mpsc::Receiver<crate::OutputChunk>,
    ) {
        use crate::SandboxBackend as _;
        let profile = crate::SandboxProfile::parse(
            include_str!("../../../../../profiles/sandbox/default.toml"),
            std::path::Path::new("default.toml"),
        )
        .unwrap();
        let session = self.session(command, files);
        let (sink, output) = std::sync::mpsc::channel();
        let mut options = crate::LaunchOptions {
            stdio: crate::StdioMode::Pty { cols: 80, rows: 24 },
            terminal: crate::TerminalTransport::Stream,
            output_sink: Some(sink),
            report_timeout: Some(Duration::from_secs(60)),
            guest_root_probe: probe.map_or_else(crate::GuestRootProbe::default, |probe| {
                crate::GuestRootProbe::new(probe.to_owned())
            }),
            ..crate::LaunchOptions::default()
        };
        edit(&mut options);
        let plan = self
            .backend
            .plan(&crate::PlanRequest::new(&profile, &session, &options))
            .unwrap_or_else(|d| panic!("plan: {}: {}", d.code, d.why));
        (plan, output)
    }

    /// Wie [`Harness::launch`], dazu `probe` als Root im Gast.
    fn launch_probed(
        &self,
        command: &str,
        probe: &str,
    ) -> (
        crate::SandboxHandle,
        std::sync::mpsc::Receiver<crate::OutputChunk>,
    ) {
        use crate::SandboxBackend as _;
        let (plan, output) = self.plan_with(command, Vec::new(), Some(probe));
        let handle = self
            .backend
            .launch(&plan)
            .unwrap_or_else(|d| panic!("launch: {}: {}", d.code, d.why));
        (handle, output)
    }

    /// Wie [`Harness::launch`], aber der Plan geht erst an
    /// `before_launch`, etwa um den Gastplan zu ändern.
    fn launch_planned(
        &self,
        command: &str,
        before_launch: impl FnOnce(&crate::LaunchPlan),
    ) -> (
        crate::SandboxHandle,
        std::sync::mpsc::Receiver<crate::OutputChunk>,
    ) {
        use crate::SandboxBackend as _;
        let (plan, output) = self.plan_with(command, Vec::new(), None);
        before_launch(&plan);
        let handle = self
            .backend
            .launch(&plan)
            .unwrap_or_else(|d| panic!("launch: {}: {}", d.code, d.why));
        (handle, output)
    }
}

/// Ein Proxy, der jede Anfrage mit `door-ok` beantwortet.
fn answer_proxy(path: &std::path::Path) {
    use std::io::{BufRead as _, Write as _};
    use std::os::unix::fs::PermissionsExt as _;
    let listener = std::os::unix::net::UnixListener::bind(path).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            std::thread::spawn(move || {
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) if line.trim().is_empty() => break,
                        Ok(_) => {}
                    }
                }
                let mut stream = stream;
                let _ = stream.write_all(
                    b"HTTP/1.0 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\ndoor-ok",
                );
            });
        }
    });
}

/// Wartet höchstens `timeout`, bis die Ausgabe `needle` enthält; gibt sie
/// zurück.
fn wait_output(
    output: &std::sync::mpsc::Receiver<crate::OutputChunk>,
    seen: &mut Vec<u8>,
    needle: &str,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if String::from_utf8_lossy(seen).contains(needle) {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        if let Ok(chunk) = output.recv_timeout(left.min(Duration::from_millis(200))) {
            seen.extend_from_slice(&chunk.bytes);
        }
    }
}

/// Der Agent der Adapter-Tests: zeigt, dass er läuft, liest eine Zeile vom
/// Terminal, fragt den Proxy über die Tür und sieht nach, ob die Maske über
/// `.env` hält.
const ADAPTER_AGENT: &str = r#"touch /work/started
echo ready-$((40+2))
read -r line
echo "got:$line"
echo "env:[$(cat /work/.env)]"
exec 3<>/dev/tcp/127.0.0.1/3128 || exit 3
printf 'GET /probe HTTP/1.0\r\n\r\n' >&3
cat <&3
echo
"#;

/// HUM-444, Integration: Eine Sitzung startet über die Wahl eines Starts
/// (`sandbox.min_isolation = "kernel"`, `backend = "qemu"`, HUM-449), die
/// Prüfung (Gast und Host) ist grün, das Terminal geht über den Strom, die
/// Tür erreicht den Proxy, und die Maske über `.env` hält.
#[test]
fn a_session_starts_through_the_adapter_with_a_green_host_check() {
    use crate::SandboxBackend as _;
    let test = "a_session_starts_through_the_adapter_with_a_green_host_check";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let (handle, output) = harness.launch(ADAPTER_AGENT);
    let mut seen = Vec::new();
    let results = harness.backend.isolation_check(&handle);
    let stderr = || {
        handle
            .output()
            .map(|o| String::from_utf8_lossy(&o.stderr).into_owned())
            .unwrap_or_default()
    };
    for result in &results {
        assert!(
            result.passed,
            "{}: {} {:?}\nreport: {:?}",
            result.check.as_str(),
            result.evidence,
            result.diagnostic,
            handle.report().checks
        );
        assert!(
            result.evidence.contains("host: checked"),
            "{}",
            results
                .iter()
                .map(|r| host_part(&r.evidence))
                .collect::<Vec<_>>()
                .join(" | ")
        );
    }
    // Eine zweite Prüfung derselben gesunden Sitzung (etwa ein späteres
    // `IsolationCheck`) besteht ebenso, schickt kein zweites Urteil und
    // beendet nichts; der Agent arbeitet unten weiter.
    let again = harness.backend.isolation_check(&handle);
    assert!(
        again.iter().all(|result| result.passed),
        "the second check: {again:?}"
    );
    assert!(
        handle.try_wait().is_none(),
        "the second check ended the session"
    );
    assert!(
        wait_output(&output, &mut seen, "ready-42", Duration::from_secs(30)),
        "{}",
        String::from_utf8_lossy(&seen)
    );
    handle.write_input(b"hello-terminal\r").unwrap();
    let done = wait_output(&output, &mut seen, "door-ok", Duration::from_secs(30));
    let shown = String::from_utf8_lossy(&seen).into_owned();
    let ended = handle.wait_timeout(Duration::from_secs(30));
    assert!(done, "{shown}\n{}", stderr());
    assert!(shown.contains("got:hello-terminal"), "{shown}");
    assert!(
        shown.contains("env:[]"),
        "the mask over .env holds: {shown}"
    );
    assert!(
        harness.project.join("started").exists(),
        "the admitted agent ran and wrote into /work"
    );
    let status = ended.expect("the session ends").expect("a status");
    assert_eq!(status.code(), Some(0), "the agent's exit code: {shown}");
    let dir = handle.unit().map(|stop| stop.runtime.clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while dir.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!dir.exists(), "the runtime directory goes with the session");
}

/// `VHOST_USER_SET_MEM_TABLE`: Danach kennt das vsock-Gerät den Speicher des
/// Gasts, seine Warteschlangen aber noch nicht.
const SET_MEM_TABLE: u32 = 5;

/// Ein Zwischenstück zwischen Emulator und vsock-Gerät (HUM-471): nimmt die
/// eine Verbindung des Emulators an `listener`, verbindet sich mit `device`
/// und reicht jede vhost-user-Nachricht samt ihren Deskriptoren weiter, die
/// Antworten des Geräts zurück. Nach der ersten `SET_MEM_TABLE` hält es alles
/// Weitere `hold` lang an. In dieser Zeit kennt das Gerät den Speicher, aber
/// keine bereite Warteschlange, genau der Moment, in dem ein `CONNECT` vom
/// Host vhost-device-vsock 0.3.0 für immer anhält. Zurück kommt, ob es
/// angehalten hat.
fn vsock_relay(
    listener: std::os::unix::net::UnixListener,
    device: PathBuf,
    hold: Duration,
) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    use std::io::Read as _;
    use std::mem::MaybeUninit;
    use std::os::fd::AsFd as _;
    use std::os::unix::net::UnixStream;

    let paused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&paused);
    std::thread::spawn(move || {
        let Ok((emulator, _)) = listener.accept() else {
            return;
        };
        let Ok(backend) = UnixStream::connect(&device) else {
            return;
        };
        if let (Ok(mut from), Ok(mut to)) = (backend.try_clone(), emulator.try_clone()) {
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut from, &mut to);
            });
        }
        let mut paused_once = false;
        loop {
            // Der Kopf (Anfrage, Flags, Länge) mit den Deskriptoren, die an
            // seinem ersten Byte hängen.
            let mut header = [0u8; 12];
            let mut got = 0;
            let mut fds: Vec<std::os::fd::OwnedFd> = Vec::new();
            while got < header.len() {
                let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(8))];
                let mut control = rustix::net::RecvAncillaryBuffer::new(&mut space);
                let mut iov = [std::io::IoSliceMut::new(&mut header[got..])];
                let Ok(message) = rustix::net::recvmsg(
                    &emulator,
                    &mut iov,
                    &mut control,
                    rustix::net::RecvFlags::CMSG_CLOEXEC,
                ) else {
                    return;
                };
                if message.bytes == 0 {
                    return;
                }
                got += message.bytes;
                for item in control.drain() {
                    if let rustix::net::RecvAncillaryMessage::ScmRights(rights) = item {
                        fds.extend(rights);
                    }
                }
            }
            let request = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
            let size = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
            let mut message = header.to_vec();
            message.resize(12 + usize::try_from(size).unwrap(), 0);
            if (&emulator).read_exact(&mut message[12..]).is_err() {
                return;
            }
            let borrowed: Vec<_> = fds.iter().map(|fd| fd.as_fd()).collect();
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(8))];
            let mut control = rustix::net::SendAncillaryBuffer::new(&mut space);
            if !borrowed.is_empty() {
                assert!(control.push(rustix::net::SendAncillaryMessage::ScmRights(&borrowed)));
            }
            let mut sent = 0;
            while sent < message.len() {
                let Ok(n) = rustix::net::sendmsg(
                    &backend,
                    &[std::io::IoSlice::new(&message[sent..])],
                    &mut control,
                    rustix::net::SendFlags::NOSIGNAL,
                ) else {
                    return;
                };
                sent += n;
                control = rustix::net::SendAncillaryBuffer::default();
            }
            if request == SET_MEM_TABLE && !paused_once {
                paused_once = true;
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                std::thread::sleep(hold);
            }
        }
    });
    paused
}

/// HUM-471: Der Wettlauf aus der CI, erzwungen. Ein Zwischenstück hält die
/// Einrichtung des vsock-Geräts nach `SET_MEM_TABLE` drei Sekunden an, so
/// dass jedes `CONNECT` des Hosts in dieser Zeit das Gerät für immer anhielte
/// (vhost-device-vsock 0.3.0: sein Ereignisfaden scheitert an der noch nicht
/// bereiten Warteschlange und endet). Der Host fragt erst nach der
/// Bereitschaftszeile des Shims an der Tür, die der Gast erst schicken kann,
/// wenn das Gerät läuft; die Sitzung startet, und die Prüfung ist grün.
/// Mutationsbeweis: Wartet `GuestLink::run` nicht auf die Bereitschaft,
/// fragt der Host während des Anhaltens, und der Gast bekommt keine
/// Verbindung: „no CHECK line from the shim … vsock link: … the report
/// connection has no answer yet".
#[test]
fn a_connect_while_the_vsock_device_starts_never_silences_it() {
    use crate::SandboxBackend as _;
    let test = "a_connect_while_the_vsock_device_starts_never_silences_it";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let relay_dir = harness.dir.path().join("relay");
    std::fs::create_dir_all(&relay_dir).unwrap();
    let relay = relay_dir.join("vu.sock");
    let listener = std::os::unix::net::UnixListener::bind(&relay).unwrap();
    let console = console_wanted().then(|| harness.dir.path().join("console"));
    super::test_machine::set(super::test_machine::TestMachine {
        console,
        vsock_relay: Some(relay),
        extra_process: None,
        unit_properties: Vec::new(),
        ..super::test_machine::TestMachine::default()
    });
    let (plan, output) = harness.plan_with("echo hum471-agent-ran", Vec::new(), None);
    let device = plan
        .session_dir
        .clone()
        .unwrap()
        .join("vsock")
        .join("vsock.sock");
    let held = vsock_relay(listener, device, Duration::from_secs(3));
    let handle = harness
        .backend
        .launch(&plan)
        .unwrap_or_else(|d| panic!("launch: {}: {}", d.code, d.why));
    let results = harness.backend.isolation_check(&handle);
    assert!(
        held.load(std::sync::atomic::Ordering::SeqCst),
        "the relay never saw SET_MEM_TABLE, so it forced nothing"
    );
    for result in &results {
        assert!(
            result.passed,
            "{}: {}",
            result.check.as_str(),
            result.evidence
        );
    }
    let mut seen = Vec::new();
    assert!(
        wait_output(
            &output,
            &mut seen,
            "hum471-agent-ran",
            Duration::from_secs(30)
        ),
        "{}",
        String::from_utf8_lossy(&seen)
    );
    assert!(handle.wait_timeout(Duration::from_secs(30)).is_some());
}

/// HUM-470, `esc-2/unplanned_mount` in der CI: Der Shim lehnt an der
/// Mounttabelle ab und schaltet den Gast ab. Der Test erzwingt die Reihenfolge,
/// die in der CI zufällig kam: Die Host-Prüfung läuft erst, wenn die Unit
/// schon fort ist. Die Diagnose des Starts bleibt `SANDBOX_049`, die Unit
/// ohne cgroup steht nur im Befund, und der Agent lief nie. Mutationsbeweis:
/// Überschreibt der Fund des Hosts die Diagnose des Gasts wieder
/// (`host_check::merge`), zeigt der Start `SANDBOX_047`.
#[test]
fn an_unplanned_mount_stays_sandbox_049_when_the_unit_is_gone_before_the_host_check() {
    use std::os::unix::fs::PermissionsExt as _;

    use crate::SandboxBackend as _;
    let test = "an_unplanned_mount_stays_sandbox_049_when_the_unit_is_gone_before_the_host_check";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let (handle, _output) = harness.launch_planned("touch /work/started; sleep 120", |plan| {
        // Wie `escape-launch --test-unplanned-mount` unter der Kernel-Stufe:
        // Die erwartete Tabelle verliert `/dev/pts`, das der Gast trotzdem
        // einhängt.
        let path = plan
            .session_dir
            .as_ref()
            .unwrap()
            .join("files/guest-plan.json");
        let mut guest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mounts = guest
            .pointer_mut("/pins/mounts")
            .and_then(serde_json::Value::as_array_mut)
            .unwrap();
        let before = mounts.len();
        mounts.retain(|entry| entry["point"] != "/dev/pts");
        assert_eq!(mounts.len() + 1, before, "the guest table names /dev/pts");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&path, guest.to_string()).unwrap();
    });
    // Der Gast lehnt ab und schaltet sich ab; mit ihm endet die Unit.
    assert!(
        handle.wait_timeout(Duration::from_secs(60)).is_some(),
        "the guest did not power off after its refusal"
    );
    // Die erzwungene Reihenfolge: Erst wenn auch der Dienstverwalter die
    // Unit vergessen hat (keine cgroup mehr), prüft der Host. Das Ende von
    // `systemd-run --wait` allein sagt das nicht sicher.
    let stop = handle.unit().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let group = crate::user_unit::run_bounded(
            stop.units.show_command(&stop.unit, "ControlGroup"),
            Duration::from_secs(5),
        )
        .map_or_else(
            |err| panic!("systemctl show: {err}"),
            |output| String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        );
        if group.is_empty() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the unit still has the cgroup {group} 10s after its end"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let results = harness.backend.isolation_check(&handle);
    let first = results.iter().find(|result| !result.passed).unwrap();
    assert_eq!(
        first.diagnostic.as_ref().map(|d| d.code.as_str()),
        Some("SANDBOX_049"),
        "{results:?}"
    );
    assert!(results.iter().all(|result| !result.passed), "{results:?}");
    assert!(
        results
            .iter()
            .any(|result| result.evidence.contains("host: the unit")),
        "the host check did not see the unit gone, the order was not forced: {results:?}"
    );
    assert!(
        !harness.project.join("started").exists(),
        "the agent ran although the guest refused"
    );
}

/// Der Agent der tmpfs-Probe (HUM-466): schreibt nach `/tmp`, `/var/tmp`
/// und in sein Heimatverzeichnis, liest die Datei seines Adapters darunter,
/// kann sie nicht ändern, aber neben ihr schreiben, und zeigt Besitzer,
/// Rechte und die Einhängungen dieser Orte.
const TMPFS_AGENT: &str = r#"for place in /run /tmp /var/tmp "$HOME"; do
  if echo x > "$place/w-466"; then echo "write:$place:ok"; else echo "write:$place:refused"; fi
done
echo "adapter:[$(cat "$HOME/.config/humanitl-466/agent.json")]"
if (echo x > "$HOME/.config/humanitl-466/agent.json") 2>/dev/null; then echo "adapter-write:leak"; else echo "adapter-write:refused"; fi
if echo x > "$HOME/.config/humanitl-466/beside"; then echo "beside:ok"; else echo "beside:refused"; fi
if mkdir /run/agent-state; then echo "run-mkdir:ok"; else echo "run-mkdir:refused"; fi
if (mkdir /run/humanitl/x) 2>/dev/null; then echo "run-humanitl:leak"; else echo "run-humanitl:refused"; fi
echo "run-humanitl:[$(ls -A /run/humanitl | tr '\n' ' ')]"
echo "owner:$(stat -c %u:%a /run /tmp /var/tmp "$HOME" "$HOME/.config" | tr '\n' ' ')"
awk '{for (i = 7; i <= NF; i++) if ($i == "-") print "mnt:" $5 ":" $(i + 1)}' /proc/self/mountinfo
echo "done-$((400+66))"
"#;

/// HUM-466: Unter der Kernel-Stufe hat der Agent dieselben beschreibbaren
/// Orte wie unter bwrap: `/run`, `/tmp`, `/var/tmp` und sein Heimatverzeichnis sind
/// tmpfs, die ihm gehören (0755), die Datei seines Adapters unter dem
/// Heimatverzeichnis liegt nur lesbar obenauf, und `/run/humanitl` bleibt
/// nur lesbar mit Shim, Gastplan und Modulen. Die Mounttabelle des Gasts
/// passt zum Plan (`mounts_match` grün). Mutationsbeweis: Ohne das
/// Einhängen im Shim (`guest_tmpfs::mount_all`) fehlen die Einträge,
/// `mounts_match` ist rot, und der Agent startet nie.
#[test]
fn the_agent_writes_to_tmp_and_home_in_the_guest() {
    use crate::SandboxBackend as _;
    let test = "the_agent_writes_to_tmp_and_home_in_the_guest";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let adapter = crate::agent::SandboxFile::read_only(
        "/home/agent/.config/humanitl-466/agent.json",
        b"{\"k\":466}".to_vec(),
    );
    let (handle, output) = harness.launch_with(TMPFS_AGENT, vec![adapter]);
    let results = harness.backend.isolation_check(&handle);
    for result in &results {
        assert!(
            result.passed,
            "{}: {} {:?}\nreport: {:?}",
            result.check.as_str(),
            result.evidence,
            result.diagnostic,
            handle.report().checks
        );
    }
    let mut seen = Vec::new();
    let done = wait_output(&output, &mut seen, "done-466", Duration::from_secs(60));
    let shown = String::from_utf8_lossy(&seen).into_owned();
    let ended = handle.wait_timeout(Duration::from_secs(30));
    assert!(done, "{shown}");
    assert!(shown.contains("run-mkdir:ok"), "{shown}");
    assert!(shown.contains("run-humanitl:refused"), "{shown}");
    assert!(
        shown.contains("run-humanitl:[guest-plan.json humanitl-shim modules ]"),
        "/run/humanitl keeps exactly the shim, the plan and the modules: {shown}"
    );
    assert!(shown.contains("mnt:/run/humanitl:virtiofs"), "{shown}");
    for place in ["/run", "/tmp", "/var/tmp", "/home/agent"] {
        assert!(
            shown.contains(&format!("write:{place}:ok")),
            "{place}: {shown}"
        );
    }
    assert!(shown.contains("adapter:[{\"k\":466}]"), "{shown}");
    assert!(shown.contains("adapter-write:refused"), "{shown}");
    assert!(shown.contains("beside:ok"), "{shown}");
    let uid = rustix::process::getuid().as_raw();
    assert!(
        shown.contains(&format!(
            "owner:{uid}:755 {uid}:755 {uid}:755 {uid}:755 {uid}:755"
        )),
        "owner and mode of /run, /tmp, /var/tmp, $HOME and $HOME/.config: {shown}"
    );
    for point in ["/run", "/tmp", "/var/tmp", "/home/agent"] {
        assert!(
            shown.contains(&format!("mnt:{point}:tmpfs")),
            "{point}: {shown}"
        );
    }
    assert!(
        shown.contains("mnt:/home/agent/.config/humanitl-466/agent.json:virtiofs"),
        "{shown}"
    );
    let status = ended.expect("the session ends").expect("a status");
    assert_eq!(status.code(), Some(0), "the agent's exit code: {shown}");
}

/// Mutationsbeweis: ein zusätzlicher Lauscher `<uds>_22` neben der Tür färbt
/// die Host-Prüfung rot, mit `SANDBOX_047`, und die Sitzung endet. Der Agent
/// startet nie: Der Shim wartet auf das Urteil des Daemons, und das ist
/// `DENY` (HUM-444). Ohne das Warten im Shim schriebe er `/work/started`.
#[test]
fn an_extra_listener_beside_the_door_turns_the_host_check_red() {
    use crate::SandboxBackend as _;
    let test = "an_extra_listener_beside_the_door_turns_the_host_check_red";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let (handle, _output) = harness.launch("touch /work/started; sleep 120");
    let dir = handle.unit().map(|stop| stop.runtime.clone()).unwrap();
    let _second = std::os::unix::net::UnixListener::bind(dir.join("door/door_22")).unwrap();
    let results = harness.backend.isolation_check(&handle);
    let single = results
        .iter()
        .find(|r| r.check == crate::IsolationCheck::SingleSocket)
        .unwrap();
    assert!(!single.passed, "{results:?}");
    assert!(single.evidence.contains("door_22"), "{}", single.evidence);
    assert_eq!(
        single.diagnostic.as_ref().map(|d| d.code.as_str()),
        Some("SANDBOX_047")
    );
    assert!(
        handle.wait_timeout(Duration::from_secs(15)).is_some(),
        "the session was stopped"
    );
    assert!(
        !harness.project.join("started").exists(),
        "the agent ran although the host check failed"
    );
}

/// HUM-468, Mutationsbeweis: Ein zusätzlicher `sleep` in der Unit, neben
/// der Maschine gestartet, ist kein Programm der Unit. Die Host-Prüfung
/// findet ihn an `/proc/<pid>/exe`, `single_socket` wird rot mit
/// `SANDBOX_047`, die Sitzung endet, und der Agent startet nie. Ohne die
/// Prüfung der Programme bestünde die Sitzung: Der `sleep` hält weder ein
/// Netz noch ein Gerät.
#[test]
fn an_extra_sleep_in_the_unit_turns_the_host_check_red() {
    use crate::SandboxBackend as _;
    let test = "an_extra_sleep_in_the_unit_turns_the_host_check_red";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let console = console_wanted().then(|| harness.dir.path().join("console"));
    super::test_machine::set(super::test_machine::TestMachine {
        console,
        vsock_relay: None,
        extra_process: Some("sleep 600".to_owned()),
        unit_properties: Vec::new(),
        ..super::test_machine::TestMachine::default()
    });
    let (handle, _output) = harness.launch("touch /work/started; sleep 120");
    let results = harness.backend.isolation_check(&handle);
    let single = results
        .iter()
        .find(|r| r.check == crate::IsolationCheck::SingleSocket)
        .unwrap();
    assert!(!single.passed, "{results:?}");
    assert!(
        single
            .evidence
            .contains("a program the unit does not start: sleep 600"),
        "{}",
        single.evidence
    );
    assert_eq!(
        single.diagnostic.as_ref().map(|d| d.code.as_str()),
        Some("SANDBOX_047"),
        "{results:?}"
    );
    assert!(
        handle.wait_timeout(Duration::from_secs(15)).is_some(),
        "the session was stopped"
    );
    assert!(
        !harness.project.join("started").exists(),
        "the agent ran although the host check failed"
    );
}

/// HUM-480: Die Unit führt nur ihre Programme aus (`NoExecPaths=/`,
/// `ExecPaths=`). Ein Befehl im Gefängnis der Maschine, wie ein übernommener
/// Helfer, und einer in der Unit neben ihr starten `/usr/bin/id` und eine
/// Kopie davon an jedem Ort, den die Unit beschreiben darf: der
/// Projektordner und das Laufzeitverzeichnis der Sitzung (dessen `root/`
/// bindet das Gefängnis), dazu der Ordner des Tests, in der Unit und im
/// Gefängnis beschreibbar; jeder Versuch scheitert am `exec` mit „Permission denied" (126), und die Maschine, die
/// danach im selben Gefängnis startet, läuft, die Prüfung ist grün, der Agent
/// wird zugelassen. Nach der Zulassung versucht es ein Prozess im
/// Gefängnis des Emulators noch einmal: Der Befehl dort hat vor dem Emulator
/// eine Unterschale abgezweigt, die an einer FIFO des Tests wartet (die
/// Host-Prüfung zählt sie als eine Shell mehr, `TestMachine::extra_shells`);
/// erst wenn der Agent läuft, schreibt der Test hinein. Dann scheitert `id`
/// wieder, der Emulator selbst (`--version`) startet, die Liste gilt also
/// weiter und trennt nach Programm. Ohne `nsenter`: Den Wiedereintritt in den
/// Mount-Namensraum des Gefängnisses verweigert der Runner der CI (`EPERM`).
///
/// Mutationsbeweis: ohne `NoExecPaths=/` und `ExecPaths=` in der Unit läuft
/// `id` an allen Stellen, und der Test wird rot; nennt `NoExecPaths=` nur
/// `/` und nicht die beschreibbaren Pfade, laufen die Kopien im
/// Projektordner und im Laufzeitverzeichnis (gemessen, systemd 262).
#[test]
fn a_helper_that_starts_a_foreign_program_fails_at_exec() {
    use crate::SandboxBackend as _;
    use std::path::Path;
    let test = "a_helper_that_starts_a_foreign_program_fails_at_exec";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let evidence = harness.dir.path().join("evidence");
    std::fs::create_dir_all(&evidence).unwrap();
    // Kopien von `id`, die die Unit beschreiben könnte: im Ordner des Tests
    // und im Projektordner.
    let copy = evidence.join("id-copy");
    let project_copy = harness.project.join("id-copy");
    for target in [&copy, &project_copy] {
        std::fs::copy("/usr/bin/id", target).unwrap();
    }
    let attempts = |places: &[(&str, &Path)]| exec_attempts(&evidence, places);
    let id = Path::new("/usr/bin/id");
    // Die Kopie im Laufzeitverzeichnis legt der Test nach dem Plan ab.
    let runtime_copy = format!("{}/root/id-copy", super::test_machine::RUNTIME_PLACEHOLDER);
    let runtime_copy = Path::new(&runtime_copy);
    let in_unit = [
        ("unit", id),
        ("unit-copy", copy.as_path()),
        ("unit-project", project_copy.as_path()),
        ("unit-runtime", runtime_copy),
    ];
    let in_jail = [
        ("jail", id),
        ("jail-copy", copy.as_path()),
        ("jail-runtime", runtime_copy),
    ];
    // Nach der Zulassung, im Gefängnis: `id` und der Emulator selbst
    // (`$1` des Befehls im Gefängnis).
    let after = [("after", id), ("after-own", Path::new("\"$1\" --version"))];
    let signal = evidence.join("admitted");
    make_fifo(&signal);
    let waiting = format!(
        "( read -r _ <{}; {} ) &",
        signal.display(),
        attempts(&after)
    );
    super::test_machine::set(super::test_machine::TestMachine {
        console: console_wanted().then(|| harness.dir.path().join("console")),
        extra_process: Some(format!("{{ {}; }}", attempts(&in_unit))),
        jailed_command: Some(format!("{waiting} {}", attempts(&in_jail))),
        writable: Some(evidence.clone()),
        extra_shells: 1,
        ..super::test_machine::TestMachine::default()
    });
    let (handle, _output) = harness.launch_planned("touch /work/started; sleep 120", |plan| {
        let runtime = plan.session_dir.as_ref().expect("the runtime directory");
        std::fs::copy("/usr/bin/id", runtime.join("root/id-copy")).unwrap();
    });
    let results = harness.backend.isolation_check(&handle);
    let read = |place: &str| {
        ["status", "out", "err"].map(|kind| {
            std::fs::read_to_string(evidence.join(format!("{place}.{kind}")))
                .unwrap_or_default()
                .trim()
                .to_owned()
        })
    };
    for (place, _) in in_jail.iter().chain(&in_unit) {
        let [status, out, err] = read(place);
        assert!(
            status == "126" && err.contains("Permission denied") && out.is_empty(),
            "{place}: status {status:?}, out {out:?}, err {err:?}"
        );
    }
    assert!(results.iter().all(|r| r.passed), "{results:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !harness.project.join("started").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        harness.project.join("started").exists(),
        "the agent was not admitted"
    );

    // Nach der Zulassung: das Zeichen an die wartende Unterschale.
    signal_and_wait(&signal, &evidence.join("after-own.status"));
    let _ = handle.kill();
    let _ = handle.wait_timeout(Duration::from_secs(15));
    let [status, out, err] = read("after-own");
    assert!(
        status == "0" && out.contains("QEMU"),
        "the emulator itself runs in its jail after admission: status {status:?}, out {out:?}, \
         err {err:?}"
    );
    let [status, out, err] = read("after");
    assert!(
        status == "126" && err.contains("Permission denied") && out.is_empty(),
        "a foreign program after admission: status {status:?}, out {out:?}, err {err:?}"
    );
}

/// Legt die FIFO `path` an, an der ein Prozess im Gefängnis wartet (HUM-480).
fn make_fifo(path: &std::path::Path) {
    let made = std::process::Command::new("mkfifo").arg(path).status();
    assert!(
        made.as_ref().is_ok_and(std::process::ExitStatus::success),
        "mkfifo {made:?}"
    );
}

/// Schreibt das Zeichen in die FIFO `signal` und wartet höchstens 20 s, bis
/// es `done` gibt, dann kurz auf den Rest der Ausgabe (HUM-480). Wartet dort
/// niemand mehr, scheitert das Öffnen sofort (`O_NONBLOCK`, `ENXIO`), statt
/// den Test anzuhalten.
fn signal_and_wait(signal: &std::path::Path, done: &std::path::Path) {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut fifo = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits().cast_signed())
        .open(signal)
        .unwrap_or_else(|err| {
            panic!(
                "no process waits in the jail at {}: {err}",
                signal.display()
            )
        });
    std::io::Write::write_all(&mut fifo, b"admitted\n").unwrap();
    drop(fifo);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(200));
}

/// Ein Befehl der Shell, der je Ort `program` startet und Status, Ausgabe
/// und Fehler als `<Ort>.status`, `.out` und `.err` nach `evidence` schreibt
/// (HUM-480).
fn exec_attempts(evidence: &std::path::Path, places: &[(&str, &std::path::Path)]) -> String {
    places
        .iter()
        .map(|(place, program)| {
            format!(
                "{program} >{dir}/{place}.out 2>{dir}/{place}.err; echo $? >{dir}/{place}.status",
                program = program.display(),
                dir = evidence.display()
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// HUM-485: Die cgroup der Unit trägt ihre Grenzen (`memory.max`,
/// `memory.swap.max`, `pids.max`), und ein Prozess in der Unit, der `sleep`
/// im Hintergrund startet, bis `fork` scheitert (höchstens 1000 Mal), kommt
/// nicht über `TasksMax`: Nach jedem Start schreibt er die Zahl in den
/// Projektordner, und `pids.peak` der Unit bleibt bei der Grenze. Dass die
/// Host-Prüfung den Prozess als fremdes Programm fände (HUM-468), spielt
/// hier keine Rolle; geprüft wird nur die Grenze.
///
/// Mutationsbeweis: ohne `TasksMax` in der Unit startet er alle 1000, die
/// Vorgabe des Dienstverwalters liegt bei Zehntausenden.
#[test]
fn a_process_in_the_unit_cannot_start_more_tasks_than_tasks_max() {
    let test = "a_process_in_the_unit_cannot_start_more_tasks_than_tasks_max";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let forks = harness.project.join("forks");
    let console = console_wanted().then(|| harness.dir.path().join("console"));
    // Erst wenn die Maschine läuft, damit die Fäden des Emulators schon da
    // sind.
    super::test_machine::set(super::test_machine::TestMachine {
        console,
        vsock_relay: None,
        extra_process: Some(format!(
            "sleep 3; i=0; while [ $i -lt 1000 ]; do sleep 60 & i=$((i+1)); echo $i > {}; done",
            forks.display()
        )),
        unit_properties: Vec::new(),
        ..super::test_machine::TestMachine::default()
    });
    let project = std::fs::File::open(&harness.project).unwrap();
    let expected = super::limits::UnitLimits::of(
        super::lines::Machine {
            cpus: 1,
            memory_mib: 512,
        },
        super::limits::in_ram_mib(&[std::os::fd::AsFd::as_fd(&project)]),
    );
    let (handle, _output) = harness.launch("sleep 120");
    let unit = handle.unit().unwrap().unit.service();
    let group = unit_cgroup(&unit).expect("the unit's cgroup");
    let read = |name: &str| {
        std::fs::read_to_string(group.join(name))
            .map(|text| text.trim().to_owned())
            .unwrap_or_default()
    };
    let set = [
        read("memory.max"),
        read("memory.swap.max"),
        read("pids.max"),
    ];
    // Fertig, wenn die Zahl zwei Sekunden lang gleich bleibt.
    let count = || {
        std::fs::read_to_string(&forks)
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok())
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    let (mut last, mut since, mut peak) = (None, Instant::now(), 0);
    while Instant::now() < deadline {
        // Die cgroup geht mit der Unit; die Spitze wird gelesen, solange es
        // sie gibt.
        peak = peak.max(read("pids.peak").parse::<u64>().unwrap_or(0));
        let now = count();
        if now != last {
            (last, since) = (now, Instant::now());
        } else if now.is_some() && since.elapsed() > Duration::from_secs(2) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = handle.kill();
    let _ = handle.wait_timeout(Duration::from_secs(15));
    let started = last.expect("the process in the unit started no sleep");
    eprintln!(
        "{test}: started {started} sleeps, pids.peak {peak}, TasksMax {}",
        expected.tasks_max
    );
    assert!(
        started < expected.tasks_max,
        "the process started {started} sleeps; TasksMax {} did not bind",
        expected.tasks_max
    );
    // Die Spitze wird alle 100 ms gelesen; endet die Unit, weil einem ihrer
    // Prozesse ein Faden verweigert wurde, kann die letzte Lesung vor der
    // Spitze liegen. Über der Grenze liegt sie nie.
    assert!(
        started > 0 && peak <= expected.tasks_max,
        "pids.peak {peak}"
    );
    let memory = (expected.memory_max_mib * 1024 * 1024).to_string();
    assert_eq!(
        set,
        [
            memory.clone(),
            memory,
            (1 + super::limits::HELPER_TASKS).to_string()
        ]
    );
}

/// HUM-485: Trägt die cgroup der Unit nicht die geplanten Grenzen (hier
/// überschreibt eine spätere Eigenschaft `TasksMax=infinity`, wie es ein
/// Slice mit `DisableControllers=pids` täte), lehnt die Host-Prüfung die
/// Sitzung mit `SANDBOX_052` ab, und der Agent startet nie. Mutationsbeweis:
/// Ohne den Vergleich in der Zulassung (`limits_unenforced` nicht gefragt)
/// besteht die Sitzung, und der Agent legt seine Datei an.
#[test]
fn a_unit_without_its_limits_is_refused_with_sandbox_052() {
    use crate::SandboxBackend as _;
    let test = "a_unit_without_its_limits_is_refused_with_sandbox_052";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let console = console_wanted().then(|| harness.dir.path().join("console"));
    super::test_machine::set(super::test_machine::TestMachine {
        console,
        vsock_relay: None,
        extra_process: None,
        unit_properties: vec!["TasksMax=infinity".to_owned()],
        ..super::test_machine::TestMachine::default()
    });
    let (handle, _output) = harness.launch("touch /work/started; sleep 120");
    let results = harness.backend.isolation_check(&handle);
    for result in &results {
        assert!(!result.passed, "{results:?}");
        assert_eq!(
            result.diagnostic.as_ref().map(|d| d.code.as_str()),
            Some("SANDBOX_052"),
            "{results:?}"
        );
        assert!(
            result.evidence.contains("pids.max is \"max\""),
            "{}",
            result.evidence
        );
    }
    assert!(
        handle.wait_timeout(Duration::from_secs(15)).is_some(),
        "the session was stopped"
    );
    assert!(
        !harness.project.join("started").exists(),
        "the agent ran although the unit had no task limit"
    );
}

/// HUM-485: Eine Maske unter `/work` (hier `.git/hooks`) ist im Gefängnis
/// des Dienstes für `/work` ein tmpfs mit fester Größe
/// ([`super::lines::WORK_MASK_MIB`]). Der Gast schreibt mehr hinein, als
/// passt, und bekommt `ENOSPC`; die Datei bleibt bei der Größe, und nichts
/// davon landet im Projekt. Mutationsbeweis: ohne `--size` wird die Datei
/// ganz geschrieben.
#[test]
fn a_write_beyond_a_mask_s_size_ends_with_enospc() {
    let test = "a_write_beyond_a_mask_s_size_ends_with_enospc";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    std::fs::create_dir_all(harness.project.join(".git/hooks")).unwrap();
    let over = super::lines::WORK_MASK_MIB + 16;
    let (handle, output) = harness.launch(&format!(
        "dd if=/dev/zero of=/work/.git/hooks/fill bs=1M count={over} 2>/tmp/dd; \
         echo \"mask-rc=$? size=$(stat -c %s /work/.git/hooks/fill) $(grep -c 'No space left' /tmp/dd)\"; \
         echo mask-done"
    ));
    assert_admitted(&harness, &handle);
    let mut seen = Vec::new();
    let done = wait_output(&output, &mut seen, "mask-done", Duration::from_secs(60));
    let shown = String::from_utf8_lossy(&seen).into_owned();
    let _ = handle.wait_timeout(Duration::from_secs(30));
    assert!(done, "{shown}\n{}", harness.consoles());
    let line = shown
        .lines()
        .find_map(|line| line.strip_prefix("mask-rc="))
        .unwrap_or_else(|| panic!("no mask line: {shown}"));
    eprintln!("{test}: {line}");
    let mut words = line.split_whitespace();
    let rc = words.next().unwrap_or("");
    let size = words
        .next()
        .and_then(|word| word.strip_prefix("size="))
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(u64::MAX);
    assert_ne!(rc, "0", "the write past the mask's size succeeded: {line}");
    assert_eq!(words.next(), Some("1"), "no ENOSPC: {line}");
    assert!(
        size <= super::lines::WORK_MASK_MIB * 1024 * 1024,
        "the mask holds {size} bytes: {line}"
    );
    assert!(
        !harness.project.join(".git/hooks/fill").exists(),
        "the write reached the project"
    );
}

/// Mutationsbeweis: `-nic user` an der Maschine färbt `no_network_interface`
/// rot, über die Host-Prüfung (der Gast hat keinen Treiber und sähe nichts).
#[test]
fn a_user_network_at_the_machine_turns_the_check_red() {
    use crate::SandboxBackend as _;
    let test = "a_user_network_at_the_machine_turns_the_check_red";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    super::EXTRA_MACHINE_ARGS
        .with_borrow_mut(|extra| *extra = vec!["-nic".to_owned(), "user".to_owned()]);
    let (handle, _output) = harness.launch("sleep 120");
    super::EXTRA_MACHINE_ARGS.with_borrow_mut(Vec::clear);
    let results = harness.backend.isolation_check(&handle);
    let net = results
        .iter()
        .find(|r| r.check == crate::IsolationCheck::NoNetworkInterface)
        .unwrap();
    assert!(!net.passed, "{results:?}");
    assert!(net.evidence.contains("-nic user"), "{}", net.evidence);
    assert!(handle.wait_timeout(Duration::from_secs(15)).is_some());
}

/// Setzt der Test unten für seinen Kindprozess.
const CHILD_ENV: &str = "HUMANITL_TEST_VM_KILL_CHILD";

/// Der Kindprozess des Tests unten: startet eine Sitzung, meldet Unit und
/// Laufzeitverzeichnis auf stdout und wartet, bis er beendet wird. Ohne
/// [`CHILD_ENV`] tut er nichts.
#[test]
#[ignore = "run only as the child of the SIGKILL test"]
fn session_of_a_daemon_that_gets_killed() {
    use crate::SandboxBackend as _;
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let Some(harness) = Harness::new("session_of_a_daemon_that_gets_killed") else {
        println!("SKIP");
        return;
    };
    let (handle, _output) = harness.launch("sleep 600");
    let results = harness.backend.isolation_check(&handle);
    let stop = handle.unit().unwrap();
    println!(
        "UNIT {} DIR {} XDG {} PASSED {} WHY {:?}",
        stop.unit.service(),
        stop.runtime.display(),
        harness.dir.path().join("xdg").display(),
        results.iter().all(|r| r.passed),
        results
            .iter()
            .filter(|r| !r.passed)
            .map(|r| host_part(&r.evidence))
            .collect::<Vec<_>>()
    );
    std::mem::forget(harness);
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// Der Teil eines Belegs, den die Prüfung auf dem Host beisteuert; die
/// Annotation der CI ist kurz, und dieser Teil steht am Ende.
fn host_part(evidence: &str) -> String {
    evidence
        .rsplit_once("host: ")
        .map_or_else(|| evidence.to_owned(), |(_, host)| host.to_owned())
}

/// Hält jeden Emulator-Prozess der Unit mit `SIGSTOP` an; gibt ihre Zahl
/// zurück.
fn freeze_the_machine(unit: &str) -> usize {
    let output = std::process::Command::new("systemctl")
        .args(["--user", "show", "--property=ControlGroup", "--value", unit])
        .output()
        .unwrap();
    let group = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let procs = std::fs::read_to_string(
        std::path::Path::new("/sys/fs/cgroup")
            .join(group.trim_start_matches('/'))
            .join("cgroup.procs"),
    )
    .unwrap_or_default();
    let mut frozen = 0;
    for pid in procs
        .lines()
        .filter_map(|line| line.trim().parse::<i32>().ok())
    {
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if comm.trim().starts_with("qemu-system")
            && let Some(pid) = rustix::process::Pid::from_raw(pid)
        {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::STOP);
            frozen += 1;
        }
    }
    frozen
}

/// HUM-444, Integration: Der Daemon wird mit `SIGKILL` beendet; die Unit
/// seiner Sitzung ist binnen 5 s weg, ohne dass der Gast mitwirkt. Der Rest
/// im Laufzeitverzeichnis geht beim nächsten Start (`SANDBOX_041`).
#[test]
fn a_killed_daemon_ends_the_unit_within_five_seconds() {
    use std::io::BufRead as _;
    let test = "a_killed_daemon_ends_the_unit_within_five_seconds";
    if Harness::new(test).is_none() {
        return;
    }
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "qemu::kvm_tests::session_of_a_daemon_that_gets_killed",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ENV, "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let stdout = std::io::BufReader::new(child.stdout.take().unwrap());
    // libtest writes `test <name> ... ` before the test's own output, on the
    // same line.
    let line = stdout
        .lines()
        .map_while(Result::ok)
        .find_map(|line| {
            line.find("UNIT ")
                .or_else(|| line.find("SKIP"))
                .map(|at| line[at..].to_owned())
        })
        .unwrap_or_default();
    let words: Vec<&str> = line.split(' ').collect();
    assert_eq!(words.first(), Some(&"UNIT"), "the child said {line:?}");
    let (unit, dir, xdg, passed) = (words[1], words[3], words[5], words[7]);
    assert_eq!(passed, "true", "{line}");
    let active = || {
        std::process::Command::new("systemctl")
            .args(["--user", "is-active", "--quiet", unit])
            .status()
            .is_ok_and(|status| status.success())
    };
    assert!(active(), "the unit runs before the kill");
    // The guest must not help: its machine is stopped before the daemon
    // dies, so neither the control stream nor a power-off can end the unit.
    let frozen = freeze_the_machine(unit);
    assert!(frozen > 0, "no emulator process found in {unit}");
    let _ = rustix::process::kill_process(
        rustix::process::Pid::from_child(&child),
        rustix::process::Signal::KILL,
    );
    let _ = child.wait();
    let killed = Instant::now();
    while active() && killed.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let took = killed.elapsed();
    let still = active();
    eprintln!("{test}: the unit ended {took:?} after SIGKILL");
    if still {
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "stop", unit])
            .status();
    }
    assert!(!still, "the unit {unit} still runs {took:?} after the kill");
    assert!(took < Duration::from_secs(5), "the unit took {took:?}");
    // Der nächste Start räumt den Rest weg.
    assert!(std::path::Path::new(dir).exists());
    let paths = humanitl_config::Paths::new(Env::from_pairs([("XDG_RUNTIME_DIR", xdg)]));
    // Die Bestandsaufnahme sieht jede verwaiste Instanz unter dem
    // Laufzeitverzeichnis des Nutzers; hier zählt nur die des Kindes.
    let removed: Vec<_> = super::find_leftovers(&paths)
        .remove()
        .into_iter()
        .filter(|diagnostic| diagnostic.why.contains(dir))
        .collect();
    assert_eq!(removed.len(), 1, "{removed:?}");
    assert_eq!(removed[0].code.as_str(), "SANDBOX_041");
    assert!(!std::path::Path::new(dir).exists());
    // Mit der letzten Sitzung geht das Verzeichnis der Instanz samt
    // Sperrdatei (HUM-492).
    let instance = std::path::Path::new(dir).parent().unwrap();
    assert!(
        std::fs::symlink_metadata(instance).is_err(),
        "{} stays behind",
        instance.display()
    );
    let _ = std::fs::remove_dir_all(std::path::Path::new(xdg).parent().unwrap());
}

/// Der Agent des Tests unten (HUM-469): ein Walk über die ganze Wurzel, der
/// jeden Eintrag ansieht (`-size`), alle 10 000 Einträge eine Zeile `at:<n>`
/// (GitHub #349), mit der Zahl der `ENFILE`-Meldungen (HUM-476), dann
/// auf ein Wort vom Terminal das Zeichen an die Probe, und während die Probe
/// die Wurzel ausschöpft, nur eingebaute Befehle der Shell und `/work`.
/// Schläft an einer FIFO in `/tmp`, weil `sleep` ein Programm der Wurzel ist.
const FD_AGENT: &str = r#"mkfifo /tmp/t469 && exec {t}<>/tmp/t469
nap() { read -rt 0.2 -u "$t" _ || true; }
count() { python3 -c 'import sys
n = 0
for _ in sys.stdin.buffer:
    n += 1
    if n % 10000 == 0: print("at:%d" % n, file=sys.stderr, flush=True)
print(n)'; }
walked=$(find / -xdev -size +0 2>/tmp/w469 | count)
echo "walked:$walked enfile:$(grep -c 'Too many open files' /tmp/w469)"
read -r line
: > /work/go-469
n=0; while [ ! -s /work/held-469 ] && [ $n -lt 900 ]; do nap; n=$((n+1)); done
IFS= read -r held < /work/held-469
echo "probe:$held"
echo alive > /work/alive-469 && echo "work:ok"
: > /work/release-469
n=0; while [ ! -e /work/released-469 ] && [ $n -lt 300 ]; do nap; n=$((n+1)); done
echo "usable:$(ls /usr/bin | wc -l)"
python3 -c 'import mmap; f = open("/usr/bin/bash", "rb"); m = mmap.mmap(f.fileno(), 0, mmap.MAP_SHARED, mmap.PROT_READ); print("mmap:" + ("ok" if m[:4] == b"\x7fELF" else "bad"))' 2>&1
echo done-469
"#;

/// Die Probe des Tests unten, Root im Gast ohne Filter: hebt die eigene
/// Grenze an und hält Dateien der Wurzel offen, bis sie [`HOLD`] hat oder
/// 500 Mal hintereinander abgewiesen wird; dann meldet sie, wartet auf die
/// Freigabe und schließt alles. Eine Pipe statt `<(…)`: Der Gast hat kein
/// `/dev/fd`.
const FD_PROBE: &str = r#"mkfifo /tmp/p469 && exec {t}<>/tmp/p469
nap() { read -rt 0.2 -u "$t" _ || true; }
ulimit -n 1048576 || ulimit -n 262144
while [ ! -e /work/go-469 ]; do nap; done
find /usr -xdev -type f 2>/dev/null | {
  held=0; refused=0; streak=0; fds=()
  while IFS= read -r f; do
    if exec {fd}<"$f"; then
      held=$((held+1)); streak=0; fds+=("$fd")
    else
      refused=$((refused+1)); streak=$((streak+1))
      [ "$streak" -ge 500 ] && break
    fi
    [ "$held" -ge HOLD ] && break
  done 2>/tmp/probe-err-469
  limited=0
  while IFS= read -r e; do
    case "$e" in *"Too many open files"*) limited=$((limited+1)) ;; esac
  done < /tmp/probe-err-469
  echo "held=$held refused=$refused limited=$limited" > /work/held-469
  while [ ! -e /work/release-469 ]; do nap; done
  for fd in "${fds[@]}"; do exec {fd}<&-; done
  : > /work/released-469
}
"#;

/// So viele Dateien will die Probe offen halten: je Datei hält virtiofsd zwei
/// Deskriptoren (Inode und offene Datei), zusammen also deutlich mehr als
/// [`super::lines::FILE_DAEMON_NOFILE`].
const HOLD: u32 = 40_000;

/// Die Belege des Tests oben, dass die Grenze und nicht ein Fehler der Probe
/// sie aufhielt (HUM-487): `shown` ist die Ausgabe des Agenten, `most` der
/// Höchststand der Deskriptoren des Dienstes, `limit` die geplante Grenze und
/// `daemon_limit` die, die der Kernel für den Dienst hielt.
fn the_limit_stopped_the_probe(shown: &str, most: usize, limit: usize, daemon_limit: Option<u64>) {
    let probe_count = |key: &str| {
        shown
            .lines()
            .find_map(|line| line.strip_prefix("probe:"))
            .and_then(|line| {
                line.split(' ')
                    .find_map(|pair| pair.trim().strip_prefix(key))
                    .and_then(|value| value.parse::<u32>().ok())
            })
            .unwrap_or_else(|| panic!("no {key} in the probe's line: {shown}"))
    };
    let (held, refused, limited) = (
        probe_count("held="),
        probe_count("refused="),
        probe_count("limited="),
    );
    assert!(
        held < HOLD,
        "the probe held all {HOLD} files of the root; the limit did not bind: {shown}"
    );
    // Die Probe hat wirklich viel gehalten und wurde dann abgewiesen, und
    // zwar mit „Too many open files" (`ENFILE` vom Dienst), während der Dienst
    // an seiner Grenze stand: Die Grenze, nicht ein Fehler der Probe, hat sie
    // aufgehalten. Wie oft, hängt davon ab, wie viele Dateien `/usr` nach dem
    // Erreichen der Grenze noch hergibt (bis zu 500 hintereinander, dann gibt
    // die Probe auf); in der CI waren es einmal 487, weil die Liste vorher
    // endete (HUM-487). Den Beleg tragen deshalb die Ursache der Abweisung,
    // der Höchststand des Dienstes und seine Grenze in `/proc`, nicht die
    // Zahl der Abweisungen.
    assert!(
        u64::from(held) * 4 >= u64::from(super::lines::FILE_DAEMON_NOFILE)
            && limited >= 1
            && most * 10 >= limit * 9,
        "the probe held {held}, was refused {refused} times ({limited} for too many open \
         files), the daemon at most {most} of {limit}: {shown}"
    );
    assert_eq!(
        daemon_limit,
        Some(u64::from(super::lines::FILE_DAEMON_NOFILE)),
        "the root's virtiofsd runs without the limit of the unit"
    );
}

/// Die weiche Grenze der offenen Dateien des Prozesses `pid`
/// (`/proc/<pid>/limits`, Zeile „Max open files").
fn open_file_limit(pid: i32) -> Option<u64> {
    std::fs::read_to_string(format!("/proc/{pid}/limits"))
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("Max open files"))
        .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
}

/// Der virtiofsd der Wurzel in der Unit `unit`: der Prozess `virtiofsd`, der
/// seinen Socket als Deskriptor bekommt (`--fd`).
fn root_file_daemon(unit: &str) -> Option<i32> {
    let procs = std::fs::read_to_string(unit_cgroup(unit)?.join("cgroup.procs")).ok()?;
    procs
        .lines()
        .filter_map(|line| line.trim().parse::<i32>().ok())
        .find(|pid| {
            let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            comm.trim() == "virtiofsd" && cmdline.split(|b| *b == 0).any(|word| word == b"--fd")
        })
}

/// Die Zahl der offenen Deskriptoren des Prozesses `pid`, vom Host gezählt.
fn descriptors(pid: i32) -> Option<usize> {
    Some(std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?.count())
}

/// Wie lange der Walk über die Wurzel höchstens dauern darf (GitHub #349).
/// In 13 grünen Läufen der CI vom Dezember 2026 dauerte der ganze Test 138
/// bis 237 s, und einmal überschritt allein der Walk 300 s; der zweite Lauf auf
/// demselben Runner, mit warmem Cache, brauchte rund 140 s. Knapp das
/// Vierfache des langsamsten grünen Laufs.
const WALK_LIMIT: Duration = Duration::from_secs(900);

/// Wie lange der Walk ohne eine Zeile bleiben darf: Bei 10 000 Einträgen je
/// Zeile kommt auf dem langsamsten Runner alle paar Sekunden eine. Ein Gast,
/// der nicht mehr antwortet, beendet den Test damit lange vor
/// [`WALK_LIMIT`].
const WALK_STALL: Duration = Duration::from_secs(120);

/// Liest die Ausgabe des Agenten aus [`FD_AGENT`], bis seine Zeile `walked:`
/// samt Zeilenende da ist.
///
/// # Errors
///
/// Ein Satz, wenn der Walk länger als `limit` dauert, `stall` lang nichts
/// kommt oder die Ausgabe endet: wie weit der Walk kam, wie lange er lief,
/// und was der Agent bis dahin schrieb.
fn await_walk(
    output: &std::sync::mpsc::Receiver<crate::OutputChunk>,
    limit: Duration,
    stall: Duration,
) -> Result<Vec<u8>, String> {
    use std::sync::mpsc::RecvTimeoutError;
    let began = Instant::now();
    let mut heard = began;
    let mut seen = Vec::new();
    let why = loop {
        let left = limit
            .saturating_sub(began.elapsed())
            .min(stall.saturating_sub(heard.elapsed()));
        match output.recv_timeout(left) {
            Ok(chunk) => {
                heard = Instant::now();
                seen.extend_from_slice(&chunk.bytes);
                let done = String::from_utf8_lossy(&seen)
                    .split_once("walked:")
                    .is_some_and(|(_, rest)| rest.contains('\n'));
                if done {
                    return Ok(seen);
                }
                if began.elapsed() < limit {
                    continue;
                }
                break format!("did not end within {limit:?}");
            }
            Err(RecvTimeoutError::Disconnected) => break "lost its session".to_owned(),
            Err(RecvTimeoutError::Timeout) if began.elapsed() >= limit => {
                break format!("did not end within {limit:?}");
            }
            Err(RecvTimeoutError::Timeout) => {
                break format!("reported nothing for {stall:?}");
            }
        }
    };
    let shown = String::from_utf8_lossy(&seen);
    let at = shown
        .lines()
        .filter_map(|line| line.trim().strip_prefix("at:"))
        .next_back()
        .unwrap_or("0");
    Err(format!(
        "the walk over the root {why}: at least {at} entries seen after {:.1?}; the agent wrote: \
         {shown:?}",
        began.elapsed()
    ))
}

/// Ein Stück Ausgabe des Agenten.
fn piece(text: &str) -> crate::OutputChunk {
    crate::OutputChunk {
        stream: crate::OutputStream::Stdout,
        bytes: text.as_bytes().to_vec(),
    }
}

/// GitHub #349: Der Walk darf länger dauern als eine Pause, solange er sich
/// meldet; ein Walk über die Grenze, einer ohne Lebenszeichen und einer, dessen
/// Sitzung endet, sagen, wie weit sie kamen. Ohne KVM.
///
/// Mutationsbeweis: Setzt eine Zeile die Pause nicht zurück, scheitert der
/// erste Walk; ohne die Pause wartet der dritte bis zur Grenze.
#[test]
fn a_walk_may_be_slow_but_not_silent() {
    let ms = Duration::from_millis;
    let (sender, output) = std::sync::mpsc::channel();
    let slow = std::thread::spawn(move || {
        for n in 1..=12 {
            std::thread::sleep(ms(500));
            sender.send(piece(&format!("at:{n}0000\r\n"))).unwrap();
        }
        sender.send(piece("walked:120001 enf")).unwrap();
        sender.send(piece("ile:0\r\n")).unwrap();
        sender
    });
    // Zusammen länger als die Pause, jede einzelne weit darunter: Der Test
    // läuft neben allen anderen auf einem vollen Runner.
    let seen = await_walk(&output, Duration::from_secs(60), ms(4000)).unwrap();
    assert!(seen.ends_with(b"walked:120001 enfile:0\r\n"));
    let sender = slow.join().unwrap();

    sender.send(piece("at:10000\r\nat:20000\r\n")).unwrap();
    let over = await_walk(&output, ms(100), Duration::from_secs(60)).unwrap_err();
    assert!(over.contains("did not end within 100ms"), "{over}");
    assert!(over.contains("at least 20000 entries"), "{over}");

    let began = Instant::now();
    sender.send(piece("at:30000\r\n")).unwrap();
    let silent = await_walk(&output, Duration::from_secs(20), ms(100)).unwrap_err();
    assert!(silent.contains("reported nothing for 100ms"), "{silent}");
    assert!(silent.contains("at least 30000 entries"), "{silent}");
    assert!(began.elapsed() < Duration::from_secs(10), "{silent}");

    drop(sender);
    let gone = await_walk(&output, Duration::from_secs(60), Duration::from_secs(60)).unwrap_err();
    assert!(gone.contains("lost its session"), "{gone}");
}

/// HUM-476: Der Walk des Agenten aus [`FD_AGENT`] über die Wurzel (lokal
/// rund 700 000 Einträge) sah jeden Eintrag an und bekam kein einziges
/// `ENFILE`, obwohl der Cache des Gasts an ist.
fn walk_without_enfile(shown: &str) {
    let walk = shown
        .lines()
        .find_map(|line| line.strip_prefix("walked:"))
        .unwrap_or_else(|| panic!("no walked line: {shown}"));
    let walk_count = |key: &str| {
        walk.split(' ')
            .find_map(|pair| pair.trim().strip_prefix(key))
            .and_then(|value| value.trim().parse::<u32>().ok())
    };
    assert_eq!(
        walk_count("enfile:"),
        Some(0),
        "the walk over the root met ENFILE: {walk}"
    );
    assert!(
        walk.split(' ').next().and_then(|n| n.parse::<u32>().ok()) >= Some(100_000),
        "the walk saw too few entries: {walk}"
    );
}

/// HUM-469: Root im Gast, der so viele Dateien der Wurzel offen hält, wie er
/// kann, treibt den virtiofsd der Wurzel nicht über
/// [`super::lines::FILE_DAEMON_NOFILE`] Deskriptoren, gezählt in
/// `/proc/<pid>/fd` auf dem Host. Der Gast bekommt darüber `ENFILE`, die
/// Sitzung bleibt bedienbar (Terminal und `/work`), und nach der Freigabe
/// geht die Wurzel wieder. Mutationsbeweis: ohne `LimitNOFILE` der Unit hält
/// die Probe alle [`HOLD`] Dateien und der Dienst mehr als die Grenze.
///
/// HUM-476: Der Cache des Gasts ist an (`--cache auto`), und PID 1 hält ihn
/// begrenzt (`guest_cache.rs` des Shims, höchstens 32 768 unbenutzte
/// Einträge). Der Walk endet ohne ein einziges `ENFILE`, und danach hält der
/// Dienst höchstens drei Viertel der Grenze. Mutationsbeweis: ohne die
/// Begrenzung endet schon der Walk mit `ENFILE`. Eine geteilte Abbildung
/// (`MAP_SHARED`) einer Datei der Wurzel geht.
#[test]
fn a_guest_cannot_drive_the_root_file_daemon_over_its_descriptor_limit() {
    use crate::SandboxBackend as _;
    let test = "a_guest_cannot_drive_the_root_file_daemon_over_its_descriptor_limit";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let limit = usize::try_from(super::lines::FILE_DAEMON_NOFILE).unwrap();
    // Die Probe läuft unter `/bin/sh -c`; ihr Skript braucht bash.
    std::fs::write(
        harness.project.join("probe-469.sh"),
        FD_PROBE.replace("HOLD", &HOLD.to_string()),
    )
    .unwrap();
    let (handle, output) = harness.launch_probed(FD_AGENT, "exec /bin/bash /work/probe-469.sh");
    let results = harness.backend.isolation_check(&handle);
    assert!(results.iter().all(|r| r.passed), "{results:?}");
    let unit = handle.unit().unwrap().unit.service();
    let pid = root_file_daemon(&unit).expect("the root's virtiofsd in the unit");
    // Solange der Dienst lebt: seine Grenze, wie der Kernel sie hält.
    let daemon_limit = open_file_limit(pid);
    // Der Job kvm-tests hat keine eigene Frist (die Vorgabe von GitHub, 360
    // Minuten).
    let began = Instant::now();
    let mut seen =
        await_walk(&output, WALK_LIMIT, WALK_STALL).unwrap_or_else(|why| panic!("{why}"));
    let walk_took = began.elapsed();
    let after_walk = descriptors(pid).expect("count the root's descriptors");
    handle.write_input(b"go\r").unwrap();
    let mut most = after_walk;
    let deadline = Instant::now() + Duration::from_secs(240);
    while !String::from_utf8_lossy(&seen).contains("done-469") && Instant::now() < deadline {
        if let Some(count) = descriptors(pid) {
            most = most.max(count);
        }
        if let Ok(chunk) = output.recv_timeout(Duration::from_millis(20)) {
            seen.extend_from_slice(&chunk.bytes);
        }
    }
    let after_release = descriptors(pid).unwrap_or(0);
    let shown = String::from_utf8_lossy(&seen).into_owned();
    let ended = handle.wait_timeout(Duration::from_secs(30));
    eprintln!(
        "{test}: after the walk of {walk_took:.1?} {after_walk}, at most {most}, after the release \
         {after_release} descriptors (limit {limit}); {}",
        shown
            .lines()
            .filter(|l| l.starts_with("walked:") || l.starts_with("probe:"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert!(shown.contains("done-469"), "{shown}");
    walk_without_enfile(&shown);
    the_limit_stopped_the_probe(&shown, most, limit, daemon_limit);
    assert!(
        most <= limit,
        "the root's virtiofsd held {most} descriptors, more than {limit}"
    );
    // Mit dem begrenzten Cache bleibt nach dem Walk höchstens die Schwelle
    // des Shims (32 768 unbenutzte Einträge) samt dem Zuwachs einer Runde.
    assert!(
        after_walk < limit * 3 / 4,
        "a walk over the root left {after_walk} descriptors open in its virtiofsd"
    );
    assert!(
        after_release < limit * 3 / 4,
        "{after_release} descriptors stayed open after the probe let go"
    );
    assert!(shown.contains("work:ok"), "{shown}");
    let usable = shown
        .lines()
        .find_map(|line| line.strip_prefix("usable:"))
        .and_then(|count| count.trim().parse::<u32>().ok())
        .unwrap_or(0);
    assert!(usable > 0, "the root did not come back: {shown}");
    // Eine geteilte Abbildung einer Datei der Wurzel geht.
    assert!(shown.contains("mmap:ok"), "{shown}");
    let status = ended.expect("the session ends").expect("a status");
    assert_eq!(status.code(), Some(0), "the agent's exit code: {shown}");
}

/// Die Ketten des Tests unten (HUM-483): je [`CHAIN_DEPTH`] Verzeichnisse
/// ineinander, erst so viele, die der Agent hält, dann noch einmal so
/// viele. Zusammen mehr als [`super::lines::FILE_DAEMON_NOFILE`], die
/// ersten allein mehr als die Hälfte.
const CHAINS: usize = 105;

/// Wie tief jede Kette reicht.
const CHAIN_DEPTH: usize = 400;

/// Legt die Ketten im Gast an, mit `mkdir d; cd d` je Stufe, wie ein
/// Programm, das in seinen eigenen Baum hinabsteigt. Die ersten [`CHAINS`]
/// hält es mit je einem Deskriptor auf dem untersten Verzeichnis, und
/// solange es sie hält, sieht es Einträge der Wurzel an, bis PID 1 geleert
/// hat: Das Leeren nimmt die gehaltenen Verzeichnisse aus der Zählung der
/// unbenutzten, für immer. Dann lässt es sie los, und nur das
/// unterste jeder Kette zählt wieder als unbenutzt; der Rest bleibt, von
/// seinen Kindern gehalten. Danach legt es [`CHAINS`] weitere an. Meldet, wie
/// viele Verzeichnisse es anlegte, den ersten Fehler und die Zähler des
/// Gastkernels, als es die ersten losließ.
const CHAIN_SCRIPT: &str = r#"import errno, os
made, error, state, trimmed = 0, "none", "-", "-"

def chain(name):
    global made
    os.chdir("/work/tree-483")
    for _ in range(CHAIN_DEPTH):
        os.mkdir(name)
        os.chdir(name)
        made += 1
        name = "d"

try:
    os.mkdir("/work/tree-483")
    held = []
    for n in range(CHAINS):
        chain("a%d" % n)
        held.append(os.open(".", os.O_RDONLY | os.O_DIRECTORY))
    os.chdir("/")
    # Until the count of unused dentries has risen and fallen again: PID 1
    # has trimmed while every chain was held.
    risen, looked = False, 0
    for top, dirs, files in os.walk("/usr"):
        for entry in dirs + files:
            os.lstat(os.path.join(top, entry))
            looked += 1
        unused = int(open("/proc/sys/fs/dentry-state").read().split()[1])
        risen = risen or unused > 3000
        if (risen and unused < 500) or looked >= 300000:
            break
    trimmed = "yes" if risen and unused < 500 else "no"
    for fd in held:
        os.close(fd)
    with open("/proc/sys/fs/dentry-state") as d, open("/proc/sys/fs/inode-state") as i:
        state = "dentries=%s inodes=%s" % (",".join(d.read().split()[:2]), ",".join(i.read().split()[:2]))
    for n in range(CHAINS):
        chain("b%d" % n)
except OSError as err:
    error = errno.errorcode.get(err.errno, str(err.errno))
os.chdir("/")
print("made:%d error:%s" % (made, error), flush=True)
print("released:%s trimmed-while-held:%s" % (state, trimmed), flush=True)
"#;

/// Der Agent des Tests unten: die Ketten aus [`CHAIN_SCRIPT`], dann ein
/// Walk darüber mit der Zahl der `ENFILE`-Meldungen; zuletzt wartet er auf
/// ein Wort vom Terminal, damit der Host die Deskriptoren danach zählt.
const CHAIN_AGENT: &str = r#"python3 /work/chains-483.py 2>&1
echo "chains:$(find /work/tree-483 -type d 2>/tmp/e483 | wc -l) enfile:$(grep -c 'Too many open files' /tmp/e483)"
read -r line
echo done-483
"#;

/// Der virtiofsd für `/work` in der Unit `unit`: der Prozess `virtiofsd`,
/// der [`super::lines::WORK_SHARE`] ausliefert.
fn work_file_daemon(unit: &str) -> Option<i32> {
    let procs = std::fs::read_to_string(unit_cgroup(unit)?.join("cgroup.procs")).ok()?;
    let share = super::lines::WORK_SHARE.as_bytes();
    procs
        .lines()
        .filter_map(|line| line.trim().parse::<i32>().ok())
        .find(|pid| {
            let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            comm.trim() == "virtiofsd" && cmdline.split(|b| *b == 0).any(|word| word == share)
        })
}

/// HUM-483: Ketten von Verzeichnissen, die ein Leeren antraf, während der
/// Agent sie hielt, zählt der Gastkernel nach dem Loslassen nicht mehr als
/// unbenutzt, nur das unterste Verzeichnis jeder Kette ([`CHAIN_SCRIPT`]).
/// PID 1 liest deshalb auch, wie viele Inodes der Gast insgesamt hält
/// (`guest_cache.rs` des Shims), und leert über 49 152, sobald es seit dem
/// letzten Leeren 8 192 mehr sind. Die zweiten Ketten entstehen ohne
/// `ENFILE`, der Walk danach sieht jedes Verzeichnis ohne `ENFILE`, und der
/// virtiofsd für `/work` bleibt unter fünfzehn Sechzehnteln der Grenze,
/// gezählt in `/proc/<pid>/fd` auf dem Host. Mutationsbeweis: ohne den
/// Auslöser über die gehaltenen Inodes bekommt das Anlegen nach 64 924
/// Verzeichnissen `ENFILE`, der Dienst hält 64 948 Deskriptoren und gibt
/// keinen mehr frei, und schon der Walk danach scheitert.
///
/// Gewöhnliche Ketten deckt schon die Zählung der unbenutzten: Der
/// Gastkernel zählt ein Verzeichnis als unbenutzt, sobald es einmal ohne
/// Referenz war, auch wenn später ein Kind es hält, und ein Leeren gibt mit
/// dem untersten Verzeichnis die ganze Kette frei. Gemessen (HUM-483): 80 000
/// Verzeichnisse in Ketten ohne gehaltene, angelegt wie hier und danach
/// durchlaufen, höchstens 33 625 Deskriptoren, ohne den neuen Auslöser.
#[test]
fn a_walk_over_deep_directory_chains_stays_below_the_descriptor_limit() {
    use crate::SandboxBackend as _;
    let test = "a_walk_over_deep_directory_chains_stays_below_the_descriptor_limit";
    // Mehr Speicher als die Vorgabe, damit nicht der Gastkernel selbst unter
    // Druck den Cache leert und so verdeckt, ob der Shim es tut.
    let Some(harness) = Harness::with_machine(test, 1024, 1) else {
        return;
    };
    let limit = usize::try_from(super::lines::FILE_DAEMON_NOFILE).unwrap();
    std::fs::write(
        harness.project.join("chains-483.py"),
        CHAIN_SCRIPT
            .replace("CHAINS", &CHAINS.to_string())
            .replace("CHAIN_DEPTH", &CHAIN_DEPTH.to_string()),
    )
    .unwrap();
    let (handle, output) = harness.launch(CHAIN_AGENT);
    let results = harness.backend.isolation_check(&handle);
    assert!(results.iter().all(|r| r.passed), "{results:?}");
    let unit = handle.unit().unwrap().unit.service();
    let pid = work_file_daemon(&unit).expect("the /work virtiofsd in the unit");
    let mut seen = Vec::new();
    let walked = |seen: &[u8]| {
        String::from_utf8_lossy(seen)
            .split_once("chains:")
            .is_some_and(|(_, rest)| rest.contains('\n'))
    };
    let mut most = 0;
    let deadline = Instant::now() + Duration::from_secs(300);
    while !walked(&seen) && Instant::now() < deadline {
        if let Some(count) = descriptors(pid) {
            most = most.max(count);
        }
        if let Ok(chunk) = output.recv_timeout(Duration::from_millis(20)) {
            seen.extend_from_slice(&chunk.bytes);
        }
    }
    let after_walk = descriptors(pid).unwrap_or(0);
    most = most.max(after_walk);
    handle.write_input(b"go\r").unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !String::from_utf8_lossy(&seen).contains("done-483") && Instant::now() < deadline {
        if let Ok(chunk) = output.recv_timeout(Duration::from_millis(200)) {
            seen.extend_from_slice(&chunk.bytes);
        }
    }
    let shown = String::from_utf8_lossy(&seen).into_owned();
    let ended = handle.wait_timeout(Duration::from_secs(30));
    let walk = shown
        .lines()
        .find_map(|line| line.strip_prefix("chains:"))
        .unwrap_or_else(|| panic!("no chains line: {shown}"));
    let line_of = |key: &str| {
        shown
            .lines()
            .find(|line| line.starts_with(key))
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    eprintln!(
        "{test}: {}, {}, chains:{walk}; the /work virtiofsd held at most {most}, after the \
         walk {after_walk} descriptors (limit {limit})",
        line_of("made:"),
        line_of("released:")
    );
    // PID 1 hat geleert, während der Agent die ersten Ketten hielt; sonst
    // prüfte der Test die Lücke nicht, die der Auslöser schließt.
    assert!(
        line_of("released:").ends_with("trimmed-while-held:yes"),
        "no trim while the chains were held: {shown}"
    );
    assert_eq!(
        line_of("made:"),
        format!("made:{} error:none", 2 * CHAINS * CHAIN_DEPTH),
        "the chains did not come to be: {shown}"
    );
    let count = |index: usize, key: &str| {
        walk.split(' ')
            .nth(index)
            .and_then(|pair| pair.trim().strip_prefix(key))
            .and_then(|value| value.trim().parse::<usize>().ok())
    };
    assert_eq!(
        count(1, "enfile:"),
        Some(0),
        "the walk over the chains met ENFILE: {walk}"
    );
    assert_eq!(
        count(0, ""),
        Some(2 * CHAINS * CHAIN_DEPTH + 1),
        "the walk did not see every directory: {walk}"
    );
    // Die ersten Ketten (42 000) bleiben gehalten, bis die gehaltenen Inodes
    // um den Schritt des Shims (8 192) über dem Stand nach dem letzten Leeren
    // liegen; dazu der Zuwachs einer Runde.
    assert!(
        most < limit * 15 / 16,
        "the /work virtiofsd held {most} descriptors (limit {limit})"
    );
    assert!(shown.contains("done-483"), "{shown}");
    let status = ended.expect("the session ends").expect("a status");
    assert_eq!(status.code(), Some(0), "the agent's exit code: {shown}");
}

/// Der Agent des Tests unten: zählt die Deskriptoren der Shell des Agenten
/// und eines ihrer Kinder, die auf eine der drei Dateien der Begrenzung
/// zeigen, zuerst, bevor er selbst etwas öffnet. Dann eicht er beide
/// Zählungen mit einer selbst geöffneten Datei auf einem Deskriptor, den die
/// Shell frei wählt (`{cal}`), so dass er keinen geerbten überschreibt; das
/// Kind erbt ihn. Nach einer Sekunde zählt er noch einmal, als PID 1 längst
/// mehrmals nachgesehen hat.
const PROC_FD_AGENT: &str = r#"bound() { n=0; for f in /proc/$$/fd/*; do case "$(readlink "$f")" in */dentry-state|*/inode-state|*/drop_caches) n=$((n+1));; esac; done; echo $n; }
child() { ls -l /proc/self/fd | grep -c -e dentry-state -e inode-state -e drop_caches; }
echo "agent:$(bound) child:$(child)"
exec {cal}</proc/sys/fs/dentry-state
echo "calibration:$(bound) child-calibration:$(child)"
exec {cal}<&-
sleep 1
echo "later:$(bound)"
"#;

/// HUM-483: Die drei `/proc`-Dateien der Begrenzung des Caches
/// (`dentry-state`, `inode-state`, `drop_caches`) hält PID 1 allein: Der
/// Agent und sein Kind halten keine davon, und PID 1 hat sie noch, denn
/// sein Faden meldet `CACHE bound` und nie `CACHE off`, auch nachdem er
/// während der Sekunde des Agenten zehnmal nachgesehen hat. Mutationsbeweis:
/// ohne die drei in der keep-Liste von PID 1 schließt PID 1 sie vor dem
/// Fork, der Faden meldet `CACHE off look:Illegal_seek` (die Nummer gehört
/// inzwischen einem anderen Deskriptor), und die Ausgabe des Agenten fehlt.
/// Ohne das `drop` im Kind, mit den drei in der keep-Liste des Kinds und
/// ohne `CLOEXEC` hält der Agent sie, der Test wird rot. Jede der drei
/// Sperren des Kinds allein hält sie vom Agenten fern, Absicht der Tiefe:
/// ohne nur das `drop` bleibt der Test grün.
#[test]
fn the_agent_holds_none_of_pid_1s_cache_descriptors() {
    let test = "the_agent_holds_none_of_pid_1s_cache_descriptors";
    let Some((spec, _project)) = spec(test, PROC_FD_AGENT) else {
        return;
    };
    let outcome = test_vm::run(&spec).unwrap_or_else(|why| panic!("the guest did not run: {why}"));
    let shown = shown(&outcome);
    let terminal = String::from_utf8_lossy(&outcome.terminal).into_owned();
    let value = |key: &str| {
        terminal
            .split(|c: char| c.is_whitespace())
            .find_map(|word| word.strip_prefix(key))
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or_else(|| panic!("no {key} in the agent's output\n{shown}"))
    };
    // Die selbst geöffnete Datei zählt: Beide Zählungen treffen.
    assert_eq!(
        value("calibration:"),
        value("agent:") + 1,
        "the count misses a descriptor the agent opened itself\n{shown}"
    );
    assert_eq!(
        value("child-calibration:"),
        value("child:") + 1,
        "the child's count misses a descriptor it inherited\n{shown}"
    );
    assert_eq!(value("agent:"), 0, "the agent holds PID 1's files\n{shown}");
    assert_eq!(
        value("child:"),
        0,
        "the agent's child holds PID 1's files\n{shown}"
    );
    assert_eq!(value("later:"), 0, "the agent holds PID 1's files\n{shown}");
    let cache: Vec<&String> = outcome
        .report
        .iter()
        .filter(|line| line.starts_with("CACHE "))
        .collect();
    assert!(
        cache.iter().any(|line| line.starts_with("CACHE bound ")),
        "PID 1 did not start bounding the cache\n{shown}"
    );
    assert!(
        !cache.iter().any(|line| line.starts_with("CACHE off")),
        "PID 1 lost the files of the bound\n{shown}"
    );
}

/// Die geteilten Abbildungen des Tests unten (HUM-484), in Python, damit
/// jeder Schritt genau `mmap(MAP_SHARED)` ist: eine Datei der Wurzel lesen,
/// eine Datei unter `/work` beschreiben, und `SQLite` im WAL-Modus, das seinen
/// Index (`-shm`) geteilt abbildet. Jeder Schritt meldet `ok` oder den
/// Fehler.
const SHARED_MAP_SCRIPT: &str = r#"import mmap, os, sqlite3

def root_read():
    with open("/usr/bin/bash", "rb") as f:
        m = mmap.mmap(f.fileno(), 0, mmap.MAP_SHARED, mmap.PROT_READ)
        return "ok" if m[:4] == b"\x7fELF" else "bad"

def work_write():
    path = "/work/shared-484.bin"
    with open(path, "w+b") as f:
        f.truncate(4096)
        m = mmap.mmap(f.fileno(), 4096, mmap.MAP_SHARED, mmap.PROT_READ | mmap.PROT_WRITE)
        m[:6] = b"hum484"
        m.flush()
        m.close()
    with open(path, "rb") as f:
        return "ok" if f.read(6) == b"hum484" else "bad"

def sqlite_wal():
    path = "/work/wal-484.sqlite"
    db = sqlite3.connect(path)
    mode = db.execute("pragma journal_mode=wal").fetchone()[0]
    db.execute("create table t(x)")
    db.executemany("insert into t values (?)", [(i,) for i in range(1000)])
    db.commit()
    count = sqlite3.connect(path).execute("select count(*) from t").fetchone()[0]
    shm = os.path.exists(path + "-shm")
    return "ok" if (mode, count, shm) == ("wal", 1000, True) else f"bad {mode} {count} {shm}"

for name, step in [("root-read", root_read), ("work-write", work_write), ("sqlite-wal", sqlite_wal)]:
    try:
        print(f"{name}:{step()}", flush=True)
    except Exception as err:
        print(f"{name}:error {type(err).__name__}: {err}", flush=True)
"#;

/// Der Agent des Tests unten: die Abbildungen aus [`SHARED_MAP_SCRIPT`],
/// dann was ein Agent sonst unter `/work` tut, `git` und ein Compiler samt
/// Start des Ergebnisses.
const SHARED_MAP_AGENT: &str = r#"cd /work
python3 /work/shared-484.py 2>&1
git config --global safe.directory '*' 2>/dev/null
mkdir repo-484 && cd repo-484 && git init -q && echo x > f && git add f \
  && git -c user.name=h -c user.email=h@h commit -qm m && echo "git:$(git rev-list --count HEAD)"
cd /work
printf 'int main(void) { return 42; }\n' > c-484.c && gcc -o c-484 c-484.c && ./c-484; echo "cc:$?"
echo shared-done-484
"#;

/// Startet [`SHARED_MAP_AGENT`], direkt oder über `layer` als Wegwerf-Sitzung,
/// und gibt seine Ausgabe nach dem Ende der Sitzung zurück.
fn run_shared_map_agent(harness: &Harness, layer: Option<&crate::Layer>) -> String {
    use crate::SandboxBackend as _;
    let meta = std::fs::metadata(&harness.project).unwrap();
    let (plan, output) = harness.plan_options(SHARED_MAP_AGENT, Vec::new(), None, |options| {
        if let Some(layer) = layer {
            options.disposable = Some(crate::launcher::DisposableLayer::Overlay(layer.dirs()));
            options.expected_work_inode = Some((
                std::os::unix::fs::MetadataExt::dev(&meta),
                std::os::unix::fs::MetadataExt::ino(&meta),
            ));
        }
    });
    let handle = harness
        .backend
        .launch(&plan)
        .unwrap_or_else(|d| panic!("launch: {}: {}", d.code, d.why));
    assert_admitted(harness, &handle);
    let mut seen = Vec::new();
    let done = wait_output(
        &output,
        &mut seen,
        "shared-done-484",
        Duration::from_secs(120),
    );
    let shown = String::from_utf8_lossy(&seen).into_owned();
    assert!(done, "{shown}\n{}", harness.consoles());
    let status = handle
        .wait_timeout(Duration::from_secs(30))
        .expect("the session ends")
        .expect("a status");
    assert_eq!(status.code(), Some(0), "{shown}");
    shown
}

/// HUM-484: Unter `--cache auto` gehen geteilte Abbildungen auf `/` und
/// `/work` ohne `--allow-mmap` durch, direkt und in einer Wegwerf-Sitzung
/// (dort dient der Dienst der Schicht `/work`): lesen, schreiben bis in die
/// Datei auf dem Host, `SQLite` im WAL-Modus, dazu `git` und ein Compiler.
/// `--allow-mmap` und `FUSE_DIRECT_IO_ALLOW_MMAP` (Linux 6.6) betreffen nur
/// Dateien, die virtiofsd mit `FOPEN_DIRECT_IO` öffnet, unter `auto` also
/// keine.
///
/// Mutationsbeweis: `--cache never` ohne `--allow-mmap` in
/// `file_daemon_tail`; jede geteilte Abbildung scheitert mit `ENODEV`, und
/// der Test wird rot.
#[test]
fn shared_mappings_work_without_allow_mmap() {
    let test = "shared_mappings_work_without_allow_mmap";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let project = &harness.project;
    std::fs::write(project.join("shared-484.py"), SHARED_MAP_SCRIPT).unwrap();
    let expect = |shown: &str, place: &str| {
        for line in [
            "root-read:ok",
            "work-write:ok",
            "sqlite-wal:ok",
            "git:1",
            "cc:42",
        ] {
            assert!(shown.contains(line), "{place}: no {line}: {shown}");
        }
    };
    let shown = run_shared_map_agent(&harness, None);
    expect(&shown, "direct");
    let written = std::fs::read(project.join("shared-484.bin")).unwrap();
    assert!(written.starts_with(b"hum484"), "the host file: {written:?}");
    // Was die direkte Sitzung schrieb, geht, damit die Wegwerf-Sitzung
    // dasselbe neu anlegt.
    for entry in std::fs::read_dir(project).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.contains("-484") && name != "shared-484.py" {
            let path = entry.path();
            if path.is_dir() {
                std::fs::remove_dir_all(&path).unwrap();
            } else {
                std::fs::remove_file(&path).unwrap();
            }
        }
    }

    let layer = masked_layer(&harness);
    let before = crate::disposable::baseline(project).unwrap();
    let shown = run_shared_map_agent(&harness, Some(&layer));
    expect(&shown, "disposable");
    let written = std::fs::read(layer.upper().join("shared-484.bin")).unwrap();
    assert!(
        written.starts_with(b"hum484"),
        "the layer's file: {written:?}"
    );
    let now = crate::disposable::baseline(project).unwrap();
    assert_eq!(now.entries(), before.entries(), "the project is untouched");
    layer.discard().map_err(|(_, err)| err).unwrap();
}

/// Die Lasten der Messung unten (HUM-469, HUM-476), je mit Dauer, Status und
/// der Zahl der `ENFILE`-Meldungen: kopieren, `git add`, `grep -r`, zweimal
/// `git status`, `ls -lR` und zuletzt ein Walk über die ganze Wurzel.
const MEASURED_AGENT: &str = r#"export LC_ALL=C
git config --global safe.directory '*' 2>/dev/null
b() { local n=$1; shift; local s=$EPOCHREALTIME; "$@" >/dev/null 2>/tmp/err-$n; local rc=$?; local e=$EPOCHREALTIME; echo "load:$n rc=$rc ms=$(( (${e/./}-${s/./})/1000 )) enfile=$(grep -c 'Too many open files' /tmp/err-$n)"; }
cd /work
b cp cp -r /usr/include /work/inc
cd /work/inc && git init -q
b git-add git add -A
b grep grep -r zzqqnomatch .
b git-status git status
b git-status-again git status
b ls-lR ls -lR /usr/share/doc
b walk find / -xdev -size +0
echo "dentry-state:$(tr '\t' ' ' < /proc/sys/fs/dentry-state)"
echo measured-476
"#;

/// HUM-476, Messung, kein Gate: die Lasten aus [`MEASURED_AGENT`] im Gast
/// und die meisten Deskriptoren, die der virtiofsd der Wurzel dabei hielt.
/// Läuft von Hand, für den Vergleich der Cache-Einstellungen:
/// `cargo test -p humanitl-sandbox --lib qemu::kvm_tests::the_workloads_of_hum_469_measured -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement (HUM-476), run by hand"]
fn the_workloads_of_hum_469_measured() {
    use crate::SandboxBackend as _;
    let test = "the_workloads_of_hum_469_measured";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let (handle, output) = harness.launch(MEASURED_AGENT);
    let results = harness.backend.isolation_check(&handle);
    assert!(results.iter().all(|r| r.passed), "{results:?}");
    let unit = handle.unit().unwrap().unit.service();
    let pid = root_file_daemon(&unit).expect("the root's virtiofsd in the unit");
    let mut seen = Vec::new();
    let mut most = 0;
    let deadline = Instant::now() + Duration::from_secs(1200);
    while !String::from_utf8_lossy(&seen).contains("measured-476") && Instant::now() < deadline {
        if let Some(count) = descriptors(pid) {
            most = most.max(count);
        }
        if let Ok(chunk) = output.recv_timeout(Duration::from_millis(20)) {
            seen.extend_from_slice(&chunk.bytes);
        }
    }
    let shown = String::from_utf8_lossy(&seen).into_owned();
    eprintln!(
        "{test}: at most {most} descriptors in the root's virtiofsd\n{}",
        shown
            .lines()
            .filter(|l| l.starts_with("load:") || l.starts_with("dentry-state:"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(shown.contains("measured-476"), "{shown}");
    let _ = handle.wait_timeout(Duration::from_secs(30));
}

/// Die cgroup der Unit `unit` unter `/sys/fs/cgroup`, wie systemd sie nennt.
fn unit_cgroup(unit: &str) -> Option<std::path::PathBuf> {
    let output = std::process::Command::new("systemctl")
        .args(["--user", "show", "--property=ControlGroup", "--value", unit])
        .output()
        .ok()?;
    let group = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    group
        .starts_with('/')
        .then(|| std::path::Path::new("/sys/fs/cgroup").join(group.trim_start_matches('/')))
}

/// Die Lasten der Messung von HUM-485: die aus [`MEASURED_AGENT`], dann acht
/// Leser parallel über die Wurzel (Fäden der virtiofsd) und zuletzt zwei
/// tmpfs des Gasts, die zusammen 85 % seines Speichers füllen; danach hat
/// der Gast jede Seite seines Speichers einmal berührt.
const LIMITS_AGENT: &str = r#"export LC_ALL=C
git config --global safe.directory '*' 2>/dev/null
cd /work
cp -r /usr/include /work/inc && cd /work/inc && git init -q && git add -A && git status >/dev/null
grep -r zzqqnomatch . >/dev/null
ls -lR /usr/share/doc >/dev/null 2>&1
find / -xdev -size +0 >/dev/null 2>&1
echo "load:walk rc=$?"
find /usr/lib /usr/share -xdev -type f -size +64k 2>/dev/null | head -n 20000 | xargs -d '\n' -P 8 -n 64 cat >/dev/null 2>&1
echo "load:parallel rc=$?"
total=$(awk '/MemTotal/ {print int($2 / 1024)}' /proc/meminfo)
dd if=/dev/zero of=/tmp/fill bs=1M count=$(( total * 45 / 100 )) status=none; a=$?
dd if=/dev/zero of=/var/tmp/fill bs=1M count=$(( total * 40 / 100 )) status=none; b=$?
echo "load:fill total=$total rc=$a,$b"
rm -f /tmp/fill /var/tmp/fill
echo measured-485
"#;

/// HUM-485, Messung, kein Gate: Speicher und Tasks der Unit unter den Lasten
/// aus [`LIMITS_AGENT`], gelesen aus ihrer cgroup (`memory.peak`,
/// `pids.peak`, `memory.stat`, die Fäden je Programm beim höchsten
/// `pids.current`). Die Maschine kommt aus `HUMANITL_TEST_VM_MEMORY_MIB` und
/// `HUMANITL_TEST_VM_CPUS` (Vorgabe 4096 und 4, die Obergrenze der
/// abgeleiteten Maschine). Läuft von Hand:
/// `cargo test -p humanitl-sandbox --lib qemu::kvm_tests::the_limits_of_hum_485_measured -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement (HUM-485), run by hand"]
fn the_limits_of_hum_485_measured() {
    use crate::SandboxBackend as _;
    let test = "the_limits_of_hum_485_measured";
    let number = |key: &str, default: u64| {
        std::env::var(key)
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(default)
    };
    let memory = number("HUMANITL_TEST_VM_MEMORY_MIB", 4096);
    let cpus = u32::try_from(number("HUMANITL_TEST_VM_CPUS", 4)).unwrap();
    let Some(harness) = Harness::with_machine(test, memory, cpus) else {
        return;
    };
    let (handle, output) = harness.launch(LIMITS_AGENT);
    let results = harness.backend.isolation_check(&handle);
    assert!(results.iter().all(|r| r.passed), "{results:?}");
    let unit = handle.unit().unwrap().unit.service();
    let group = unit_cgroup(&unit).expect("the unit's cgroup");
    let read = |name: &str| std::fs::read_to_string(group.join(name)).unwrap_or_default();
    let value = |name: &str| read(name).trim().parse::<u64>().unwrap_or(0);
    let threads = || {
        let mut by_program = std::collections::BTreeMap::<String, u32>::new();
        for tid in read("cgroup.threads").split_whitespace() {
            let comm = std::fs::read_to_string(format!("/proc/{tid}/comm")).unwrap_or_default();
            *by_program.entry(comm.trim().to_owned()).or_default() += 1;
        }
        by_program
    };
    let mut seen = Vec::new();
    let (mut most_tasks, mut at_most) = (0, std::collections::BTreeMap::new());
    let (mut most_memory, mut stat_at_most) = (0, String::new());
    let deadline = Instant::now() + Duration::from_secs(1200);
    while !String::from_utf8_lossy(&seen).contains("measured-485") && Instant::now() < deadline {
        let tasks = value("pids.current");
        if tasks > most_tasks {
            most_tasks = tasks;
            at_most = threads();
        }
        let current = value("memory.current");
        if current > most_memory {
            most_memory = current;
            stat_at_most = read("memory.stat");
        }
        if let Ok(chunk) = output.recv_timeout(Duration::from_millis(50)) {
            seen.extend_from_slice(&chunk.bytes);
        }
    }
    let shown = String::from_utf8_lossy(&seen).into_owned();
    let mib = |bytes: u64| bytes / (1024 * 1024);
    let stat: Vec<String> = stat_at_most
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(key, _)| {
            [
                "anon",
                "file",
                "kernel",
                "shmem",
                "slab",
                "pagetables",
                "sock",
            ]
            .contains(key)
        })
        .map(|(key, bytes)| format!("{key}={}", mib(bytes.trim().parse().unwrap_or(0))))
        .collect();
    eprintln!(
        "{test}: machine {memory} MiB, {cpus} vCPU; memory.peak {} MiB, memory.current at \
         most {} MiB ({}), swap {} MiB; pids.peak {}, pids.current at most {most_tasks} \
         ({at_most:?}); memory.max {}, pids.max {}, memory.swap.max {}\n{}",
        mib(value("memory.peak")),
        mib(most_memory),
        stat.join(" "),
        mib(value("memory.swap.peak")),
        value("pids.peak"),
        read("memory.max").trim(),
        read("pids.max").trim(),
        read("memory.swap.max").trim(),
        shown
            .lines()
            .filter(|l| l.starts_with("load:"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(shown.contains("measured-485"), "{shown}");
    let _ = handle.wait_timeout(Duration::from_secs(30));
}

/// Prüft beide Seiten und verlangt, dass jede Garantie besteht und der Host
/// geprüft hat.
fn assert_admitted(harness: &Harness, handle: &crate::SandboxHandle) {
    use crate::SandboxBackend as _;
    let results = harness.backend.isolation_check(handle);
    for result in &results {
        assert!(
            result.passed && result.evidence.contains("host: checked"),
            "{}: {} {:?}\n{}",
            result.check.as_str(),
            result.evidence,
            result.diagnostic,
            harness.consoles()
        );
    }
}

/// HUM-446, der Tauschtest aus HUM-437 gegen die Kernel-Stufe: Nach dem
/// Plan wird der Projektordner umbenannt und ein anderer an seinen Pfad
/// gelegt. Der Gast sieht den geprüften Ordner, weil sein virtiofsd ihn als
/// Deskriptor bekam (`--bind-fd`), der Shim vergleicht den Inode, und die
/// Host-Prüfung findet den geöffneten Ordner beim Dienst.
///
/// Mutationsbeweis: `--bind <Pfad> /share` statt `--bind-fd 4 /share` in der
/// Zeile des virtiofsd für `/work` färbt den Test rot (der Shim lehnt mit
/// `mounts_pinned` ab, die Host-Prüfung findet den Ordner nicht).
#[test]
fn a_folder_swapped_after_the_plan_stays_the_checked_folder() {
    use crate::SandboxBackend as _;
    let test = "a_folder_swapped_after_the_plan_stays_the_checked_folder";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    std::fs::write(harness.project.join("marker"), "checked\n").unwrap();
    let (plan, output) = harness.plan_with(
        "echo \"seen:$(cat /work/marker)\"; echo swap-done-$((6*7))",
        Vec::new(),
        None,
    );
    // Der Angriff: zwischen Prüfung und Einhängen tritt ein anderer Ordner
    // an den Pfad des Projekts.
    let checked = harness.dir.path().join("project.checked");
    std::fs::rename(&harness.project, &checked).unwrap();
    std::fs::create_dir(&harness.project).unwrap();
    std::fs::write(harness.project.join("marker"), "swapped\n").unwrap();
    let handle = harness
        .backend
        .launch(&plan)
        .unwrap_or_else(|d| panic!("launch: {}: {}", d.code, d.why));
    assert_admitted(&harness, &handle);
    let mut seen = Vec::new();
    let done = wait_output(&output, &mut seen, "swap-done-42", Duration::from_secs(60));
    let shown = String::from_utf8_lossy(&seen).into_owned();
    let _ = handle.wait_timeout(Duration::from_secs(30));
    assert!(done, "{shown}\n{}", harness.consoles());
    assert!(shown.contains("seen:checked"), "{shown}");
    assert!(!shown.contains("seen:swapped"), "{shown}");
}

/// Der Agent des Wegwerf-Laufs: ändert, legt an, löscht, ersetzt ein
/// Verzeichnis, legt einen Verweis nach draußen und ein setuid-Bit an,
/// versucht die Maske über `.env` zu überschreiben und zeigt, was er sieht.
const DISPOSABLE_AGENT: &str = r#"echo after > /work/edit.txt
echo new > /work/new.txt
rm /work/gone.txt
rm -r /work/dir
mkdir -p /work/dir
echo again > /work/dir/x
ln -s /etc/passwd /work/escape
chmod 4755 /work/new.txt 2>/dev/null
echo leaked > /work/.env 2>/dev/null
echo "view:$(cat /work/edit.txt):$(cat /work/dir/x)"
grep ' /work ' /proc/self/mountinfo | awk '{print "work-mount:" $9}'
echo disposable-done-$((6*7))
"#;

/// Eine Wegwerf-Schicht neben dem Projekt, mit den Masken des Profils, wie
/// der Daemon sie anlegt (HUM-446).
fn masked_layer(harness: &Harness) -> crate::Layer {
    let profile = crate::SandboxProfile::parse(
        include_str!("../../../../../profiles/sandbox/default.toml"),
        std::path::Path::new("default.toml"),
    )
    .unwrap();
    crate::Layer::create_with(
        &harness.dir.path().join("layers"),
        crate::disposable::TmpfsCheck::Skip,
    )
    .unwrap()
    .with_masks(crate::clone_masks(
        &profile,
        &std::fs::canonicalize(&harness.project).unwrap(),
    ))
}

/// HUM-446: Eine Wegwerf-Sitzung startet mit grüner Prüfung (Gast und
/// Host), der Agent sieht seine eigene Sicht auf einem Overlay, und das
/// Projekt bleibt Byte für Byte, wie es war. Erst nach dem Ende der Unit
/// liest der Scan die Schicht: Er zeigt jede Änderung und lehnt den Verweis
/// nach draußen und die Maske ab. Die Übernahme danach prüft ESC-5
/// (`tests/escape_worktree.rs`, `a_disposable_sandbox_never_writes_to_the_project`).
///
/// Mutationsbeweis: Der Gastplan ohne `disposable` hängt das Projekt selbst
/// an `/work`, nur lesbar wie jede Freigabe einer Wegwerf-Sitzung; die
/// Prüfung lässt den Agenten dann nicht zu, und der Test ist rot.
#[test]
fn a_disposable_session_never_writes_to_the_project() {
    use std::os::fd::AsFd as _;

    use crate::SandboxBackend as _;
    let test = "a_disposable_session_never_writes_to_the_project";
    let Some(harness) = Harness::new(test) else {
        return;
    };
    let project = &harness.project;
    std::fs::write(project.join("edit.txt"), "before\n").unwrap();
    std::fs::write(project.join("gone.txt"), "gone\n").unwrap();
    std::fs::create_dir_all(project.join("dir/sub")).unwrap();
    std::fs::write(project.join("dir/sub/f"), "f\n").unwrap();
    let before = crate::disposable::baseline(project).unwrap();
    let layer = masked_layer(&harness);
    let meta = std::fs::metadata(project).unwrap();
    let (plan, output) = harness.plan_options(DISPOSABLE_AGENT, Vec::new(), None, |options| {
        options.disposable = Some(crate::launcher::DisposableLayer::Overlay(layer.dirs()));
        options.expected_work_inode = Some((
            std::os::unix::fs::MetadataExt::dev(&meta),
            std::os::unix::fs::MetadataExt::ino(&meta),
        ));
    });
    let handle = harness
        .backend
        .launch(&plan)
        .unwrap_or_else(|d| panic!("launch: {}: {}", d.code, d.why));
    assert_admitted(&harness, &handle);
    let mut seen = Vec::new();
    let done = wait_output(
        &output,
        &mut seen,
        "disposable-done-42",
        Duration::from_secs(60),
    );
    let shown = String::from_utf8_lossy(&seen).into_owned();
    assert!(done, "{shown}\n{}", harness.consoles());
    assert!(shown.contains("view:after:again"), "{shown}");
    assert!(shown.contains("work-mount:overlay"), "{shown}");
    let status = handle
        .wait_timeout(Duration::from_secs(30))
        .expect("the session ends")
        .expect("a status");
    assert_eq!(status.code(), Some(0), "{shown}");

    let now = crate::disposable::baseline(project).unwrap();
    assert_eq!(now.entries(), before.entries(), "the project is untouched");
    assert_eq!(
        std::fs::read_to_string(project.join(".env")).unwrap(),
        "SECRET=yes\n"
    );
    // Gelesen wird erst, wenn kein Prozess der Unit mehr lebt.
    let deadline = Instant::now() + Duration::from_secs(10);
    while crate::disposable::ensure_ended(&handle, None).is_err() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    crate::disposable::ensure_ended(&handle, None).expect("the unit has ended");

    let upper = crate::worktree::open_root(&layer.upper()).unwrap();
    let lower = crate::worktree::open_root(project).unwrap();
    let set = crate::disposable::scan_masked(upper.as_fd(), lower.as_fd(), &before, layer.masks());
    let listed: Vec<(String, crate::summary::ChangeKind, bool)> = set
        .changes
        .iter()
        .map(|change| {
            (
                change.rel.to_string_lossy().into_owned(),
                change.kind,
                change.refused.is_some(),
            )
        })
        .collect();
    for expected in [
        ("edit.txt", crate::summary::ChangeKind::Modified, false),
        ("new.txt", crate::summary::ChangeKind::Added, false),
        ("gone.txt", crate::summary::ChangeKind::Removed, false),
        ("dir/sub", crate::summary::ChangeKind::Removed, false),
        ("dir/x", crate::summary::ChangeKind::Added, false),
        ("escape", crate::summary::ChangeKind::SymlinkAdded, true),
    ] {
        assert!(
            listed.contains(&(expected.0.to_owned(), expected.1, expected.2)),
            "{expected:?} is missing from {listed:?}"
        );
    }
    assert!(
        listed
            .iter()
            .all(|(rel, _, refused)| rel != ".env" || *refused),
        "a write to the masked .env is never applied: {listed:?}"
    );
    let dir = layer.dir().to_path_buf();
    layer.discard().map_err(|(_, err)| err).unwrap();
    assert!(!dir.exists(), "the layer is gone");
}
