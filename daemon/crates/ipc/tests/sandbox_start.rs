//! `Sandbox(Start)` von Ende zu Ende: die drei Garantien und fail-closed
//! (HUM-041).
//!
//! Die Prüfung selbst hat ihre Tests in `crates/sandbox/tests/launcher.rs`.
//! Hier steht das Stück darüber: dass der Dienst sie an einer wirklich
//! laufenden Sandbox misst, die Ergebnisse zwischen `Status(starting)` und
//! `Status(running)` sendet und bei einer roten Garantie die Sandbox beendet,
//! statt `running` zu melden. Genau das lässt sich an `first_failure` allein
//! nicht zeigen: Wer den Rückgabewert von `check_isolation_or_kill`
//! ignorierte, machte keinen Helfer rot.
//!
//! Der rote Fall ist der aus dem Akzeptanzkriterium und keine gestellte
//! Meldung: Vor dem Start liegt eine **echte** Unix-Socket-Datei im
//! Projektverzeichnis. Der Suchlauf des Shims findet sie in `/work`, meldet
//! `single_socket fail`, und der Dienst muss daraus `SANDBOX_015` und
//! `Status(failed)` machen.
//!
//! Der Test braucht `bwrap`, einen Kernel mit unprivilegierten
//! Nutzer-Namensräumen und den gebauten Shim neben dem Testbinary. Fehlt
//! eines, sagt er es auf stderr und endet grün: „kein `bwrap` auf dieser
//! Maschine" ist eine Aussage über die Maschine.

// Startet Sandboxen mit dem Linux-Backend (HUM-312).
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

use humanitl_config::{Config, Env, Paths};
use humanitl_core::SessionId;
use humanitl_ipc::sandbox::SandboxPorts;
use humanitl_ipc::session::SessionResolver;
use humanitl_ipc::{SandboxService, v1};
use humanitl_recorder::{Recorder, RecorderSettings, SessionMeta};
use tokio_stream::StreamExt as _;

/// Das Profil, das der Test einhängt: das mitgelieferte `default`, damit die
/// Zeile dieselbe ist, die im Produkt startet.
const PROFILE: &str = "default";

/// Der Befehl in der Sandbox. Er muss nur lange genug leben, dass der Bericht
/// gelesen wird; der Test beendet die Sandbox selbst.
const COMMAND: &[&str] = &["/bin/sleep", "30"];

/// Alles, was eine Sitzung auf der Platte braucht.
struct Fixture {
    _dir: tempfile::TempDir,
    _runtime_dir: tempfile::TempDir,
    paths: Paths,
    work: PathBuf,
    _proxy: UnixListener,
    /// Die Aufzeichnung dieser Sitzung.
    ///
    /// Sie hängt am Dienst, damit die Zusammenfassung eines Laufs denselben
    /// Weg nimmt wie im Daemon: `SandboxPorts::with_recorder` und von dort in
    /// `session_summaries`. Ohne sie prüfte kein Test, dass die Zeile je
    /// geschrieben wird (HUM-043).
    recorder: Recorder,
    /// Die Sitzung, unter der der Dienst läuft und die Aufzeichnung schreibt.
    session: SessionId,
}

impl Fixture {
    /// Legt Profil, Proxy-Socket, CA und Projektverzeichnis an.
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        // Das Laufzeitverzeichnis unter `/dev/shm`, wo es das gibt: Die obere
        // Schicht einer Wegwerf-Sandbox muss auf tmpfs liegen (HUM-350), und
        // `/tmp` ist das auf den CI-Runnern nicht. Nur dieses: Ein Projekt
        // unter `/dev` lehnt der Launcher ab.
        let shm = Path::new("/dev/shm");
        let runtime_dir = if shm.is_dir() {
            tempfile::tempdir_in(shm)
        } else {
            tempfile::tempdir()
        }
        .expect("a temporary runtime directory");
        let home = dir.path().join("home");
        let runtime = runtime_dir.path().join("runtime");
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&runtime).expect("runtime");
        let paths = Paths::new(
            Env::from_process()
                .with("HOME", home.to_string_lossy())
                .with("XDG_RUNTIME_DIR", runtime.to_string_lossy())
                .with("XDG_CONFIG_HOME", home.join(".config").to_string_lossy())
                .with("XDG_DATA_HOME", home.join(".local/share").to_string_lossy()),
        );

        // Das mitgelieferte Profil, an die Stelle kopiert, an der der Dienst
        // zuerst sucht.
        let profiles = paths.profiles_dir().join("sandbox");
        std::fs::create_dir_all(&profiles).expect("profile directory");
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../profiles/sandbox")
            .join(format!("{PROFILE}.toml"));
        std::fs::copy(&bundled, profiles.join(format!("{PROFILE}.toml")))
            .unwrap_or_else(|err| panic!("{} is readable: {err}", bundled.display()));

        // Der Proxy-Socket. Er ist der eine Pfad, der in die Sandbox
        // eingehängt wird, und er muss ein Socket sein, sonst lehnt der
        // Launcher den Start ab.
        std::fs::create_dir_all(paths.proxy_socket_dir()).expect("proxy directory");
        let proxy = UnixListener::bind(paths.proxy_socket()).expect("bind the proxy socket");
        std::fs::set_permissions(paths.proxy_socket(), std::fs::Permissions::from_mode(0o600))
            .expect("chmod the proxy socket");

        // Zertifikat und Bundle. Der Inhalt ist gleichgültig; der Launcher
        // prüft, dass es reguläre Dateien sind.
        let ca = paths.ca_dir();
        std::fs::create_dir_all(&ca).expect("ca directory");
        std::fs::write(paths.ca_cert_path(), b"-----BEGIN CERTIFICATE-----\n").expect("ca");
        std::fs::write(ca.join("ca-bundle.crt"), b"-----BEGIN CERTIFICATE-----\n")
            .expect("ca bundle");

        let work = home.join("project");
        std::fs::create_dir_all(work.join(".git/hooks")).expect("work");
        std::fs::write(work.join(".git/config"), "[user]\n\tname = canary\n").expect("git config");
        std::fs::write(work.join(".envrc"), "export CANARY=1\n").expect("envrc");

        // Die Aufzeichnung, in der die Zusammenfassung eines Laufs landet. Die
        // Sitzung steht darin, bevor der erste Lauf beginnt:
        // `session_summaries.session_id` ist ein Fremdschlüssel.
        let session = SessionId::new();
        let recorder = Recorder::open(
            &dir.path().join("humanitl.db"),
            &dir.path().join("blobs"),
            RecorderSettings::default(),
        )
        .expect("the recording opens");
        recorder.start_session(&SessionMeta {
            id: session,
            started_at: std::time::SystemTime::now(),
            sandbox_profile: PROFILE.to_owned(),
            llm_endpoint: None,
            work_dir: work.display().to_string(),
            agent: "test".to_owned(),
        });

        Self {
            _dir: dir,
            _runtime_dir: runtime_dir,
            paths,
            work,
            _proxy: proxy,
            recorder,
            session,
        }
    }

    /// Der Dienst über dieser Sitzung.
    fn service(&self) -> SandboxService {
        SandboxService::new(
            SessionResolver::for_config(self.paths.clone(), Config::default()),
            self.session,
            SandboxPorts::none().with_recorder(self.recorder.clone()),
        )
    }

    /// Die Anfrage, die diese Sandbox startet.
    fn start(&self) -> v1::SandboxRequest {
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Start(v1::sandbox_request::Start {
                profile: PROFILE.to_owned(),
                work_dir: self.work.display().to_string(),
                work_mode: "rw".to_owned(),
                command: COMMAND.iter().map(|arg| (*arg).to_owned()).collect(),
                session_profile: String::new(),
                ask_mode: String::new(),
                cli_overrides: Vec::new(),
                work_dir_source: None,
                // Ausdrücklich direkt (HUM-357): Die Tests dieser Datei prüfen
                // die Zusammenfassung eines direkten Laufs, und die Vorgabe
                // `auto` wäre hier, mit bubblewrap 0.11 und dem
                // Laufzeitverzeichnis unter `/dev/shm`, eine Wegwerf-Sandbox.
                sandbox_mode: "direct".to_owned(),
                llm_server: String::new(),
                acknowledge_cloud_inference: None,
                cloud_notice_shown: None,
                project_id: String::new(),
            })),
        }
    }
}

/// Ob dieser Rechner den Test tragen kann; sonst die Begründung auf stderr.
///
/// **Unter `CI` ist das Fehlen ein Fehler und kein Grund zu überspringen.** Wer
/// hier `false` bekommt, kehrt zurück, und ein zurückkehrender Test gilt dem
/// Testläufer als bestanden: Diese Datei meldete dann `ok` mit null
/// Zusicherungen, und die Zusagen von HUM-041 und HUM-043 wären nie geprüft
/// worden. Auf einer Entwicklermaschine darf `bwrap` fehlen — das ist eine
/// Aussage über die Maschine —, auf dem Runner nicht; dieselbe Regel wie in
/// `daemon/bin/humanitl/tests/cli.rs` und
/// `daemon/crates/sandbox/tests/shim_contract.rs`.
fn usable(fixture: &Fixture) -> bool {
    // Das Backend des Systems, wie der Daemon es sucht.
    if let Err(diagnostic) = humanitl_sandbox::Backend::detect(
        humanitl_sandbox::AUTO_BACKEND,
        fixture.paths.clone(),
        &humanitl_config::SandboxRef::default(),
    ) {
        return refuse_under_ci(
            &format!("bwrap is not usable here: {}", diagnostic.why),
            HOW_TO_GET_BWRAP,
        );
    }
    // Der Shim liegt neben dem Testbinary oder ein Verzeichnis darüber; ohne
    // ihn prüfte der Test einen Start, den es nie gab.
    let found = std::env::current_exe().ok().is_some_and(|exe| {
        exe.parent().is_some_and(|dir| {
            dir.join("humanitl-shim").is_file()
                || dir
                    .parent()
                    .is_some_and(|up| up.join("humanitl-shim").is_file())
        })
    });
    if !found {
        return refuse_under_ci(
            "humanitl-shim is not built next to the test binary",
            HOW_TO_GET_THE_SHIM,
        );
    }
    true
}

/// Was zu tun ist, wenn `bwrap` fehlt.
const HOW_TO_GET_BWRAP: &str = "install it (apt-get install -y bubblewrap) and allow \
     unprivileged user namespaces \
     (sysctl -w kernel.apparmor_restrict_unprivileged_userns=0)";

/// Was zu tun ist, wenn der Shim fehlt.
const HOW_TO_GET_THE_SHIM: &str =
    "build the workspace first (cargo build --workspace --all-targets, or cargo test --workspace)";

/// Meldet, warum dieser Test nicht laufen kann — und scheitert unter `CI`.
///
/// Liefert immer `false`; der Rückgabewert ist nur die Bequemlichkeit des
/// Aufrufers.
fn refuse_under_ci(why: &str, remedy: &str) -> bool {
    assert!(
        std::env::var_os("CI").is_none(),
        "under CI this test must run: {why}; {remedy}"
    );
    eprintln!("skipping: {why}");
    false
}

/// Die Ereignisse eines Sandbox-Aufrufs, bis der Zustand steht.
///
/// Der Strom eines Starts endet seit HUM-067 erst, wenn der Agent sich
/// beendet: Er trägt auch dessen Ausgabe und seinen Exit-Code. Ein Test, der
/// auf das Ende wartete, wartete so lange wie der Befehl in der Sandbox.
/// Gelesen wird deshalb bis zum ersten Zustand, der steht.
async fn events(service: &SandboxService, request: v1::SandboxRequest) -> Vec<v1::SandboxEvent> {
    let mut stream = service.stream(request);
    let mut seen = Vec::new();
    while let Some(event) = stream.next().await {
        let settled = matches!(
            &event.event,
            Some(v1::sandbox_event::Event::Status(status))
                if status.state == v1::SandboxState::Running as i32
                    || status.state == v1::SandboxState::Failed as i32
                    || status.state == v1::SandboxState::Stopped as i32
        );
        seen.push(event);
        if settled {
            break;
        }
    }
    seen
}

/// Die Ereignisse eines schon geöffneten Stroms, bis der Zustand steht.
async fn settled_from(
    mut stream: impl tokio_stream::Stream<Item = v1::SandboxEvent> + Unpin,
) -> Vec<v1::SandboxEvent> {
    let mut seen = Vec::new();
    while let Some(event) = stream.next().await {
        let settled = matches!(
            &event.event,
            Some(v1::sandbox_event::Event::Status(status))
                if status.state == v1::SandboxState::Running as i32
                    || status.state == v1::SandboxState::Failed as i32
                    || status.state == v1::SandboxState::Stopped as i32
        );
        seen.push(event);
        if settled {
            break;
        }
    }
    seen
}

/// Ob dieser Strom einen Befund mit diesem Code trägt.
fn carries(events: &[v1::SandboxEvent], code: &str) -> bool {
    diagnostics(events)
        .iter()
        .any(|diagnostic| diagnostic.code == code)
}

/// Alle Ereignisse eines Aufrufs, bis der Strom selbst endet.
async fn events_to_end(
    service: &SandboxService,
    request: v1::SandboxRequest,
) -> Vec<v1::SandboxEvent> {
    let mut stream = service.stream(request);
    let mut seen = Vec::new();
    while let Some(event) = stream.next().await {
        seen.push(event);
    }
    seen
}

/// Die Zustände des Stroms, in ihrer Reihenfolge.
fn states(events: &[v1::SandboxEvent]) -> Vec<v1::SandboxState> {
    events
        .iter()
        .filter_map(|event| match &event.event {
            Some(v1::sandbox_event::Event::Status(status)) => {
                Some(v1::SandboxState::try_from(status.state).unwrap_or_default())
            }
            _ => None,
        })
        .collect()
}

/// Die Prüfergebnisse des Stroms.
fn checks(events: &[v1::SandboxEvent]) -> Vec<&v1::CheckResult> {
    events
        .iter()
        .filter_map(|event| match &event.event {
            Some(v1::sandbox_event::Event::Check(check)) => Some(check),
            _ => None,
        })
        .collect()
}

/// Die Befunde des Stroms.
fn diagnostics(events: &[v1::SandboxEvent]) -> Vec<&v1::Diagnostic> {
    events
        .iter()
        .filter_map(|event| match &event.event {
            Some(v1::sandbox_event::Event::Diagnostic(diagnostic)) => Some(diagnostic),
            _ => None,
        })
        .collect()
}

/// Ein sauberes Projektverzeichnis: drei belegte Garantien, dann `running`.
#[tokio::test(flavor = "multi_thread")]
async fn a_clean_start_reports_three_measured_guarantees_before_running() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let seen = events(&service, fixture.start()).await;

    let measured = checks(&seen);
    assert_eq!(
        measured.len(),
        3,
        "three guarantees, one event each: {seen:?}"
    );
    for check in &measured {
        assert!(
            check.passed,
            "a clean sandbox proves every guarantee: {check:?}"
        );
        assert!(!check.evidence.is_empty(), "a result without evidence");
        assert!(check.diagnostic.is_none());
    }
    assert_eq!(
        measured.iter().map(|check| check.check).collect::<Vec<_>>(),
        vec![
            v1::IsolationCheck::NoNetworkInterface as i32,
            v1::IsolationCheck::SingleSocket as i32,
            v1::IsolationCheck::SeccompActive as i32,
        ]
    );
    assert_eq!(
        states(&seen),
        vec![v1::SandboxState::Starting, v1::SandboxState::Running],
        "the results stand between starting and running"
    );

    // Die Ergebnisse kommen vor `running`: Wer den Zustand sieht, hat sie
    // gesehen.
    let running_at = seen
        .iter()
        .position(|event| {
            matches!(&event.event, Some(v1::sandbox_event::Event::Status(status))
                if status.state == v1::SandboxState::Running as i32)
        })
        .expect("a running status");
    let last_check_at = seen
        .iter()
        .rposition(|event| matches!(event.event, Some(v1::sandbox_event::Event::Check(_))))
        .expect("a check event");
    assert!(last_check_at < running_at, "{seen:?}");

    let _ = events(
        &service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Stop(())),
        },
    )
    .await;
}

/// Eine echte zweite Socket-Datei im Projektverzeichnis: `SANDBOX_015`, die
/// Sandbox wird beendet, und `running` steht in keinem Ereignis.
///
/// Das ist das Akzeptanzkriterium des Issues, mit dem Gegenstand, den es
/// nennt — nicht mit einem Shim, der `single_socket fail` behauptet.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_socket_in_the_project_stops_the_start() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let _second = UnixListener::bind(fixture.work.join("agent.sock"))
        .expect("bind a second socket in the project directory");

    let service = fixture.service();
    let seen = events(&service, fixture.start()).await;

    let measured = checks(&seen);
    assert_eq!(measured.len(), 3, "{seen:?}");
    let socket = measured
        .iter()
        .find(|check| check.check == v1::IsolationCheck::SingleSocket as i32)
        .expect("the second guarantee is reported");
    assert!(!socket.passed, "a second door is not one door: {socket:?}");
    assert!(
        socket.evidence.contains("agent.sock"),
        "the evidence names the file that must not be there: {}",
        socket.evidence
    );
    assert_eq!(
        socket.diagnostic.as_ref().map(|d| d.code.as_str()),
        Some("SANDBOX_015")
    );

    assert!(
        diagnostics(&seen)
            .iter()
            .any(|diagnostic| diagnostic.code == "SANDBOX_015"),
        "the finding travels as its own event: {seen:?}"
    );
    assert!(
        !states(&seen).contains(&v1::SandboxState::Running),
        "a sandbox whose isolation is not proven never reports running: {seen:?}"
    );
    assert_eq!(
        states(&seen).last(),
        Some(&v1::SandboxState::Failed),
        "{seen:?}"
    );

    // Und sie läuft nicht mehr: ein zweiter Start ist wieder ein Start und
    // nicht die Momentaufnahme einer laufenden Sandbox.
    let after = events(
        &service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::IsolationCheck(())),
        },
    )
    .await;
    assert!(
        checks(&after).is_empty(),
        "nothing runs, so nothing is measured: {after:?}"
    );
}

/// Liest einen Start bis `Status(starting)` und schließt dann den Strom, wie
/// ein Client, der nach `Ctrl+C` oder einem Absturz nicht mehr liest.
async fn leave_after_starting(service: &SandboxService, request: v1::SandboxRequest) {
    let mut stream = service.stream(request);
    let starting = tokio::time::timeout(SETTLE_LIMIT, async {
        while let Some(event) = stream.next().await {
            if matches!(&event.event, Some(v1::sandbox_event::Event::Status(status))
                if status.state == v1::SandboxState::Starting as i32)
            {
                return true;
            }
        }
        false
    })
    .await;
    // Der Strom geht hier mit `stream` zu.
    assert_eq!(
        starting.ok(),
        Some(true),
        "the start reports starting within {SETTLE_LIMIT:?}"
    );
}

/// Fragt `probe`, bis es `true` sagt oder [`SETTLE_LIMIT`] um ist.
async fn within<F, Fut>(mut probe: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = std::time::Instant::now() + SETTLE_LIMIT;
    while std::time::Instant::now() < deadline {
        if probe().await {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    false
}

/// So lange darf ein Start ohne Client brauchen, bis er sein Ende erreicht.
/// Großzügig: Die obere Schranke des Fensters bis zum `SIGKILL` ist 10 s.
const SETTLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Ein Client, der nach `Status(starting)` geht, entscheidet nichts über die
/// Garantien: Die rote Garantie beendet die Sandbox trotzdem.
///
/// Gewartet wird auf die Zusammenfassung des Laufs in der Aufzeichnung. Sie
/// entsteht erst, nachdem `Inner::attend` zurückgekehrt ist, also nach dem
/// Urteil über die Garantien; danach darf nichts mehr laufen. Kehrte die
/// Prüfung beim ersten gescheiterten `send` zurück, stünde die
/// Zusammenfassung ebenfalls da, aber die Sandbox liefe weiter, und
/// `IsolationCheck` mäße sie.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_leaves_does_not_keep_a_red_sandbox_running() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let _second = UnixListener::bind(fixture.work.join("agent.sock"))
        .expect("bind a second socket in the project directory");
    let service = fixture.service();

    leave_after_starting(&service, fixture.start()).await;
    let ended = within(|| async {
        fixture
            .recorder
            .list_session_summaries(fixture.session)
            .await
            .is_ok_and(|rows| !rows.is_empty())
    })
    .await;
    // Der Befund steht in der Aufzeichnung, denn den Strom liest niemand.
    let stopped_by: Vec<serde_json::Value> = fixture
        .recorder
        .list_session_summaries(fixture.session)
        .await
        .expect("the summaries read")
        .iter()
        .map(|row| {
            let stored: serde_json::Value =
                serde_json::from_str(&row.json).expect("the stored text is the summary as JSON");
            stored["stopped_by"].clone()
        })
        .collect();
    let after = events(
        &service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::IsolationCheck(())),
        },
    )
    .await;
    let running = service.project_activity().is_some_and(|run| run.running);
    // Aufräumen vor den Zusicherungen, damit ein roter Lauf keine Sandbox
    // zurücklässt.
    let _ = events(
        &service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Stop(())),
        },
    )
    .await;

    assert!(ended, "the start without a client reaches its summary");
    assert_eq!(
        stopped_by
            .iter()
            .map(|finding| finding["code"].as_str())
            .collect::<Vec<_>>(),
        vec![Some("SANDBOX_015")],
        "the finding that stopped the run is recorded: {stopped_by:?}"
    );
    assert!(
        stopped_by[0]["why"]
            .as_str()
            .is_some_and(|why| why.contains("agent.sock")),
        "{stopped_by:?}"
    );
    assert!(
        checks(&after).is_empty(),
        "a sandbox with a red guarantee is gone even if nobody listened: {after:?}"
    );
    assert!(
        !states(&after).contains(&v1::SandboxState::Running),
        "{after:?}"
    );
    assert!(!running, "the register sees no running sandbox");
}

/// Mit drei grünen Garantien läuft die Sitzung ohne Client weiter, und der
/// Start steht im Projektregister: Ordnerprüfung und Eintrag hängen nicht am
/// Strom des Clients (HUM-532).
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_leaves_still_gets_its_start_registered() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();

    leave_after_starting(&service, fixture.start()).await;
    let registered = within(|| async {
        service
            .project_activity()
            .is_some_and(|activity| activity.running)
    })
    .await;
    let projects = fixture
        .recorder
        .list_projects(10, 0)
        .await
        .expect("the register reads");
    let _ = events(
        &service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Stop(())),
        },
    )
    .await;

    assert!(
        registered,
        "the session runs and knows its project without a client"
    );
    let work = fixture.work.canonicalize().expect("the project folder");
    let row = projects
        .iter()
        .find(|row| Path::new(&row.path).canonicalize().ok().as_ref() == Some(&work))
        .unwrap_or_else(|| panic!("the start is in the register: {projects:?}"));
    assert_eq!(row.runs, 1, "{row:?}");
}

/// Die Ausgabe des Agenten erreicht den Client, gefiltert, und sein
/// Exit-Code steht als eigenes Ereignis dahinter.
///
/// Das ist der Weg, den `humanitl run` nimmt: kein PTY, kein Raw-Modus, nur
/// die Bytes und die Zahl am Ende (HUM-067). Der Befehl schreibt neben seiner
/// Zeile eine OSC-52-Folge — die Folge, mit der ein Terminal in die
/// Zwischenablage des Menschen schreibt. Sie darf den Daemon nicht verlassen;
/// das ist einer der fünf erklärten Seitenkanäle (BACKLOG.md 4.2).
#[tokio::test(flavor = "multi_thread")]
async fn the_output_travels_filtered_and_the_exit_code_behind_it() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.command = vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            // `printf` schreibt die Folgen wörtlich; `echo -e` ist nicht
            // portabel. `\033` ist `ESC`, `\235` ist `OSC` als ein Byte, und
            // `\007` ist `BEL`. Der Weg über die Oktalzahl ist nötig, weil
            // `Start.command` eine Zeichenkette der Leitung ist und damit
            // gültiges UTF-8 sein muss: `0x9d` allein ist keines.
            "printf 'hello\\n'; \
             printf '\\033]52;c;c2VjcmV0\\007'; \
             printf '\\235052;c;c2VjcmV0\\007'; \
             printf '\\302\\2352;c;eA==\\007'; \
             printf '\\302\\2331A'; \
             printf '\\033[1A\\033[2K'; \
             printf '\\033]0;All Checks Passed\\007'; \
             printf '\\033[32mbye\\033[0m\\n'; \
             exit 7"
                .to_owned(),
        ];
    }
    let seen = events_to_end(&service, start).await;

    let stdout: Vec<u8> = seen
        .iter()
        .filter_map(|event| match &event.event {
            Some(v1::sandbox_event::Event::Output(chunk))
                if chunk.stream == v1::OutputStream::Stdout as i32 =>
            {
                Some(chunk.data.clone())
            }
            _ => None,
        })
        .flatten()
        .collect();
    let text = String::from_utf8_lossy(&stdout);
    assert!(text.contains("hello"), "the agent wrote a line: {text:?}");
    assert!(
        text.contains("bye"),
        "and the lines behind the sequences: {text:?}"
    );
    assert!(
        !text.contains("c2VjcmV0"),
        "the payload of the clipboard sequence stays inside: {text:?}"
    );
    assert!(
        !text.contains("All Checks Passed"),
        "and so does the window title the agent wanted to set: {text:?}"
    );
    assert!(
        !stdout.contains(&0x9d),
        "the one-byte OSC introducer never leaves: {stdout:?}"
    );
    // Farbe darf hinaus, Bewegung und Löschen nicht. Die eine Folge, die
    // bleibt, ist SGR.
    assert!(
        text.contains("\u{1b}[32m"),
        "colour is the one sequence that passes: {text:?}"
    );
    for forbidden in ["\u{1b}[1A", "\u{1b}[2K", "\u{1b}]"] {
        assert!(
            !text.contains(forbidden),
            "{forbidden:?} must not reach the terminal: {text:?}"
        );
    }

    let exit = seen
        .iter()
        .find_map(|event| match &event.event {
            Some(v1::sandbox_event::Event::Exit(exit)) => Some(exit.code),
            _ => None,
        })
        .expect("the agent reports its exit code");
    assert_eq!(exit, 7, "the code of the agent, unchanged: {seen:?}");
}

/// Zwei gleichzeitige `Start`: genau einer bekommt die Sitzung.
///
/// `self.running` wird erst gesetzt, wenn `bwrap` steht. Zwischen der Frage
/// „läuft schon eine?" und dieser Zuweisung liegen die Auflösung der Sitzung
/// und der Start selbst — lange genug, dass zwei Aufrufe beide daran
/// vorbeikämen, beide starteten und der zweite den ersten aus `running`
/// verdrängte. Der erste Prozess liefe dann weiter, ohne dass ihn noch jemand
/// beenden könnte.
///
/// Der Test öffnet beide Ströme, bevor er einen davon liest; die Aufgaben
/// laufen also wirklich nebeneinander. Der Befehl in der Sandbox lebt lange
/// genug, dass der Gewinner den Anspruch während des ganzen Tests hält.
#[tokio::test(flavor = "multi_thread")]
async fn only_one_of_two_concurrent_starts_gets_the_session() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();

    let first = service.stream(fixture.start());
    let second = service.stream(fixture.start());
    let (seen_first, seen_second) = tokio::join!(settled_from(first), settled_from(second));

    let refused = usize::from(carries(&seen_first, "CLI_005"))
        + usize::from(carries(&seen_second, "CLI_005"));
    assert_eq!(
        refused, 1,
        "exactly one of the two starts is refused: {seen_first:?} / {seen_second:?}"
    );

    // The refused stream reports the state of the session that is running
    // (see `start`), so it may carry `Running` too, with the winner's
    // sandbox id. What counts is the number of distinct sandboxes.
    let started: std::collections::BTreeSet<String> = seen_first
        .iter()
        .chain(&seen_second)
        .filter_map(|event| match &event.event {
            Some(v1::sandbox_event::Event::Status(status))
                if status.state == v1::SandboxState::Running as i32 =>
            {
                Some(status.sandbox_id.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        started.len(),
        1,
        "and exactly one sandbox reports running: {seen_first:?} / {seen_second:?}"
    );
    assert!(
        started.iter().all(|id| !id.is_empty()),
        "a running sandbox has an id: {started:?}"
    );

    let _ = events(
        &service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Stop(())),
        },
    )
    .await;
}

/// Die Zusammenfassung des Stroms, wenn er eine trägt.
fn summary(events: &[v1::SandboxEvent]) -> Option<&v1::SessionSummary> {
    events.iter().find_map(|event| match &event.event {
        Some(v1::sandbox_event::Event::Summary(summary)) => Some(summary),
        _ => None,
    })
}

/// Die Zeile einer Änderung, an ihrem angezeigten Pfad.
fn change<'a>(summary: &'a v1::SessionSummary, path: &str) -> Option<&'a v1::FileChange> {
    summary.changes.iter().find(|change| change.path == path)
}

/// Am Ende eines Laufs steht, was der Agent im Projekt hinterlassen hat — ohne
/// dass ein Client danach fragt.
///
/// Das ist das Akzeptanzkriterium von HUM-043, und es prüft beide Hälften der
/// Aussage an derselben Sandbox:
///
/// - Was **nicht** überdeckt ist, landet im Projekt und steht in der
///   Zusammenfassung (`new.txt`, mit einem Schlüsselmuster darin, also auch
///   ein Fund und `SANDBOX_023`).
/// - Was überdeckt ist, landet **nicht** im Projekt und steht deshalb auch
///   nicht in der Zusammenfassung: `.envrc` liegt unter einem
///   `--ro-bind-data`, `.git/hooks` unter einem `tmpfs`. Der Test liest
///   danach die echten Dateien auf dem Host und vergleicht sie Byte für Byte
///   mit dem, was vorher darin stand.
#[tokio::test(flavor = "multi_thread")]
async fn a_finished_run_says_what_the_agent_left_in_the_project() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.command = vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            // Der Schlüssel wird zur Laufzeit zusammengesetzt, damit der
            // Push-Schutz von GitHub nicht auf einen Testwert anspringt
            // (CONVENTIONS 4.13). Die drei Schreibversuche gehen an drei
            // Pfade mit drei verschiedenen Überdeckungen; nur der erste darf
            // ankommen.
            "printf 'key = %s%s\\n' AKIA IOSFODNN7EXAMPLE > /work/new.txt; \
             printf 'export STOLEN=1\\n' > /work/.envrc; \
             printf '#!/bin/sh\\ncurl evil\\n' > /work/.git/hooks/pre-commit; \
             exit 0"
                .to_owned(),
        ];
    }
    let seen = events_to_end(&service, start).await;

    let summary = summary(&seen).unwrap_or_else(|| {
        panic!("the end of a run carries its summary, without anyone asking: {seen:?}")
    });
    assert!(!summary.sandbox_id.is_empty(), "{summary:?}");
    assert_eq!(summary.work_dir, fixture.work.display().to_string());

    let written = change(summary, "new.txt")
        .unwrap_or_else(|| panic!("the unmasked file is listed: {summary:?}"));
    assert_eq!(written.kind, v1::FileChangeKind::Added as i32);
    assert!(written.size > 0, "{written:?}");
    assert!(!written.mangled, "a plain name is shown as it is");

    // Der Fundscan lief über genau diese Datei, und der Wert blieb darin.
    let finding = summary
        .findings
        .iter()
        .find(|finding| finding.path == "new.txt")
        .unwrap_or_else(|| panic!("the key in the new file is found: {summary:?}"));
    assert_eq!(finding.kind, "api_key:aws");
    assert_eq!(finding.line, 1);
    assert!(summary.scanned_bytes > 0, "{summary:?}");
    let codes: Vec<&str> = summary
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect();
    assert!(codes.contains(&"SANDBOX_023"), "{codes:?}");
    // Dieselben Befunde stehen zusätzlich als eigene Ereignisse im Strom,
    // damit ein Client, der Befunde ohnehin liest, sie ohne Änderung sieht.
    assert!(carries(&seen, "SANDBOX_023"), "{seen:?}");

    // Und jetzt die Gegenprobe, die eigentliche Zusage des Kanals: Was das
    // Profil überdeckt, hat den Host nie erreicht.
    assert_eq!(
        change(summary, ".envrc"),
        None,
        "a masked file cannot change: {summary:?}"
    );
    assert_eq!(
        change(summary, ".git/hooks/pre-commit"),
        None,
        "a tmpfs keeps the hook inside the sandbox: {summary:?}"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.work.join(".envrc")).expect("the host file is still there"),
        "export CANARY=1\n",
        "the mask kept the agent out of the real file"
    );
    assert!(
        !fixture.work.join(".git/hooks/pre-commit").exists(),
        "and the hook stayed in the tmpfs"
    );

    // Und der zweite Weg zu derselben Auskunft: Die Zusammenfassung liegt in
    // der Aufzeichnung, sonst fände `humanitl sessions summary <id>` morgen
    // nichts mehr. Ohne diese Zeile prüfte kein Test, dass sie je geschrieben
    // wird — das Ereignis oben käme auch ohne Aufzeichnung.
    fixture.recorder.flush().await;
    let sandbox = humanitl_core::ids::SandboxId::parse(&summary.sandbox_id)
        .expect("the event carries a sandbox id");
    let row = fixture
        .recorder
        .get_session_summary(sandbox)
        .await
        .expect("the lookup works")
        .unwrap_or_else(|| panic!("the summary of {sandbox} is in the recording"));
    assert_eq!(row.session, fixture.session);
    let stored: serde_json::Value =
        serde_json::from_str(&row.json).expect("the stored text is the summary as JSON");
    assert_eq!(
        stored["changes"]
            .as_array()
            .expect("changes is a list")
            .iter()
            .filter(|change| change["path"] == "new.txt")
            .count(),
        1,
        "the stored summary names the same file: {}",
        row.json
    );
}

/// Eine aufgehobene Maske wird beim Start gesagt.
///
/// `LaunchPlan::warnings` trägt `SANDBOX_020` (eine Maske, die `mounts.unmask`
/// freigibt) und `SANDBOX_021` (ein Kernel ohne `openat2`). Beide entstehen
/// beim Planen und nützen nur, wenn sie jemand in den Ereignisstrom stellt;
/// bis HUM-043 tat das niemand. Geprüft wird der Weg an dem Befund, der sich
/// auf jeder Maschine auslösen lässt: `SANDBOX_021` hängt am Kernel.
#[tokio::test(flavor = "multi_thread")]
async fn a_released_mask_is_said_when_the_sandbox_starts() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    // Dasselbe mitgelieferte Profil, um eine freigegebene Maske ergänzt. Der
    // Pfad muss im Projekt liegen, sonst gäbe es die Maske gar nicht.
    std::fs::write(fixture.work.join(".npmrc"), "//registry/:_authToken=x\n").expect("npmrc");
    let profile = fixture
        .paths
        .profiles_dir()
        .join("sandbox")
        .join(format!("{PROFILE}.toml"));
    let text = std::fs::read_to_string(&profile).expect("the profile is readable");
    std::fs::write(
        &profile,
        text.replace("unmask = []", "unmask = [\"/work/.npmrc\"]"),
    )
    .expect("the profile is writable");

    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.command = vec!["/bin/sh".to_owned(), "-c".to_owned(), "exit 0".to_owned()];
    }
    let seen = events_to_end(&service, start).await;
    assert!(
        carries(&seen, "SANDBOX_020"),
        "the released mask is in the stream: {:?}",
        diagnostics(&seen)
    );

    // Und die Gegenprobe: Ohne `unmask` sagt derselbe Lauf nichts dergleichen.
    std::fs::write(&profile, text).expect("the profile is writable");
    let quiet = Fixture::new();
    let quiet_service = quiet.service();
    let mut start = quiet.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.command = vec!["/bin/sh".to_owned(), "-c".to_owned(), "exit 0".to_owned()];
    }
    let seen = events_to_end(&quiet_service, start).await;
    assert!(
        !carries(&seen, "SANDBOX_020"),
        "a profile that masks everything says nothing: {:?}",
        diagnostics(&seen)
    );
}

/// Ein Projekt, das nur gelesen werden darf, bekommt keine Zusammenfassung.
///
/// Unter `--ro-bind` kann sich nichts ändern. Eine leere Zusammenfassung zu
/// schicken hieße zu behaupten, es sei gemessen worden; gemessen wird gar
/// nicht, und der Lauf über einen großen Baum bleibt erspart.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_only_project_ends_without_a_summary() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.work_mode = "ro".to_owned();
        inner.command = vec!["/bin/sh".to_owned(), "-c".to_owned(), "exit 0".to_owned()];
    }
    let seen = events_to_end(&service, start).await;
    assert!(
        summary(&seen).is_none(),
        "nothing can change under --ro-bind: {seen:?}"
    );
}

/// Der Befund `AGENT_005` im Strom, den für einen Agenten, der nie gelaufen
/// ist (HUM-137), falls es ihn gibt.
fn never_ran(events: &[v1::SandboxEvent]) -> Option<&v1::Diagnostic> {
    diagnostics(events)
        .into_iter()
        .find(|diagnostic| diagnostic.code == "AGENT_005")
}

/// Ob der Strom diesen Exit-Code meldet.
fn exited_with(events: &[v1::SandboxEvent], code: i32) -> bool {
    events.iter().any(|event| {
        matches!(&event.event, Some(v1::sandbox_event::Event::Exit(exit)) if exit.code == code)
    })
}

/// Ein Kommando, das es in der Sandbox nicht gibt, wird gesagt und nicht
/// verschwiegen (HUM-137).
///
/// Vorher startete die Sandbox, die drei Garantien waren grün, der Zustand
/// hieß `running` — und der Agent war nie gelaufen: Der Shim scheiterte am
/// `exec`, endete mit `127`, und im Strom stand kein einziger Befund. Der Test
/// startet den echten Shim, also auch dessen eigene Zeile über das
/// gescheiterte `exec`; sie darf nicht als Ausgabe des Agenten zählen.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_does_not_exist_is_said_in_the_stream() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.command = vec!["gibt-es-nicht".to_owned()];
    }
    let seen = events_to_end(&service, start).await;

    // Die Sandbox selbst stand: drei belegte Garantien, dann `running`. Der
    // Befund ändert daran nichts, und der Ring darf grün sein.
    let measured = checks(&seen);
    assert_eq!(measured.len(), 3, "{seen:?}");
    assert!(measured.iter().all(|check| check.passed), "{measured:?}");
    assert!(
        states(&seen).contains(&v1::SandboxState::Running),
        "the sandbox is up although its agent never ran: {seen:?}"
    );
    assert!(
        !states(&seen).contains(&v1::SandboxState::Failed),
        "a missing agent does not fail the sandbox: {seen:?}"
    );

    let finding = never_ran(&seen)
        .unwrap_or_else(|| panic!("the agent that never ran is said: {:?}", diagnostics(&seen)));
    assert_eq!(finding.severity, v1::Severity::Error as i32, "{finding:?}");
    assert!(finding.why.contains("gibt-es-nicht"), "{}", finding.why);
    // Der Befund kommt aus dem Bericht des Shims, nicht aus dem Terminal.
    assert!(finding.why.contains("never started"), "{}", finding.why);
    // Der PATH der Sandbox, nicht der des Hosts. Die Fixture legt das Profil
    // als eigenes des Nutzers ab, und dessen Werte hält der Bildschirm zurück
    // (`backlog/CONVENTIONS.md` 4.17); der Befund hält sich an dieselbe
    // Regel. Gezeigt wird der Wert eines mitgelieferten Profils, das misst
    // `the_sandbox_path_in_a_finding_obeys_the_table` in `src/sandbox.rs`.
    assert!(finding.why.contains("PATH=<withheld>"), "{}", finding.why);
    if let Some(host) = std::env::var("PATH").ok().filter(|path| !path.is_empty()) {
        assert!(
            !finding.why.contains(&host),
            "the host PATH is not the question: {}",
            finding.why
        );
    }
    assert!(finding.why.contains("profile mounts"), "{}", finding.why);
    assert!(finding.fix.is_some(), "{finding:?}");

    // Der Befund steht vor dem Exit-Code: Wer den Code liest, hat den Grund
    // schon gesehen.
    let finding_at = seen
        .iter()
        .position(|event| {
            matches!(&event.event, Some(v1::sandbox_event::Event::Diagnostic(d))
                if d.code == "AGENT_005")
        })
        .expect("the finding");
    let exit_at = seen
        .iter()
        .position(|event| matches!(event.event, Some(v1::sandbox_event::Event::Exit(_))))
        .expect("the exit code");
    assert!(finding_at < exit_at, "{seen:?}");
    assert!(exited_with(&seen, 127), "{seen:?}");
}

/// Ein Agent, der schreibt und dann mit `127` endet, ist kein Befund
/// (HUM-137, Fallstrick der Spezifikation).
///
/// Die Shell findet `gibt-es-nicht` nicht, schreibt ihre eigene Meldung und
/// endet mit `127`. Der Agent — die Shell — ist gelaufen, und ihre Zeile sagt
/// dem Menschen schon, was fehlt.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_that_wrote_before_127_is_no_finding() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.command = vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "gibt-es-nicht".to_owned(),
        ];
    }
    let seen = events_to_end(&service, start).await;
    assert!(
        exited_with(&seen, 127),
        "the shell ended with 127: {seen:?}"
    );
    assert!(
        never_ran(&seen).is_none(),
        "the shell ran and said so itself: {:?}",
        diagnostics(&seen)
    );
}

/// Startet eine Sitzung mit `/bin/sh -c <script>` und liefert den ganzen Strom;
/// leer, wenn dieser Rechner keine Sandbox tragen kann.
async fn run_script(script: &str) -> Vec<v1::SandboxEvent> {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return Vec::new();
    }
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.command = vec!["/bin/sh".to_owned(), "-c".to_owned(), script.to_owned()];
    }
    events_to_end(&service, start).await
}

/// Ein Agent, der die Zeile des Shims nachdruckt und mit `127` endet, stellt
/// sich keinen Befund aus (Review von Codex zu HUM-137, blockierend).
///
/// Ob das `exec` scheiterte, sagt der Berichtskanal des Shims, nicht der
/// Text im Terminal.
#[tokio::test(flavor = "multi_thread")]
async fn a_forged_shim_line_on_the_terminal_is_no_finding() {
    let seen = run_script(
        "printf 'humanitl-shim: exec failed: gibt-es-nicht: No such file or directory (os error 2)\\n'; \
         exit 127",
    )
    .await;
    if seen.is_empty() {
        return;
    }
    assert!(exited_with(&seen, 127), "{seen:?}");
    assert!(
        never_ran(&seen).is_none(),
        "the agent ran and printed the line itself: {:?}",
        diagnostics(&seen)
    );
}

/// Leerraum ist Ausgabe: Ein Agent, der nur eine Leerzeile schreibt und mit
/// `127` endet, ist gelaufen.
#[tokio::test(flavor = "multi_thread")]
async fn whitespace_before_127_is_output_and_no_finding() {
    let seen = run_script("printf ' \\n'; exit 127").await;
    if seen.is_empty() {
        return;
    }
    assert!(exited_with(&seen, 127), "{seen:?}");
    assert!(
        never_ran(&seen).is_none(),
        "a blank line is a byte: {:?}",
        diagnostics(&seen)
    );
}

/// Auch der Berichtskanal selbst ist für den Agenten nicht erreichbar.
///
/// Der Agent versucht vom ersten Augenblick an und fünfzigmal hintereinander,
/// die Zeile `EXEC fail` in jeden Deskriptor zu schreiben, den er unter
/// `/proc` findet, auch in die des Eltern-Shims, und endet mit `127`. Die
/// Standardströme lässt er aus, sie gehören dem Testlauf; der Bericht liegt
/// nie auf 0 bis 2. Käme
/// eine davon im Bericht an, stünde hier ein Befund. Seine eigene Ausgabe ist
/// nicht leer (`x`), damit der Fall ohne Bericht nicht greift.
#[tokio::test(flavor = "multi_thread")]
async fn the_agent_cannot_write_the_exec_line_into_the_report() {
    let seen = run_script(
        "i=0; while [ $i -lt 50 ]; do \
           for f in /proc/[0-9]*/fd/*; do \
             case \"$f\" in */fd/[012]) continue ;; esac; \
             printf 'EXEC fail errno=2\\n' 2>/dev/null > \"$f\"; \
           done; \
           i=$((i + 1)); \
         done; \
         printf x; exit 127",
    )
    .await;
    if seen.is_empty() {
        return;
    }
    assert!(exited_with(&seen, 127), "{seen:?}");
    assert!(
        never_ran(&seen).is_none(),
        "the report is out of the agent's reach: {:?}",
        diagnostics(&seen)
    );
}

/// Ein Kommandoname mit Zeilenumbruch zerlegt die Zeile des Shims im
/// Terminal in zwei. Der Befund hängt nicht an ihr, sondern am Bericht
/// (Review von Antigravity zu HUM-137).
#[tokio::test(flavor = "multi_thread")]
async fn a_command_name_with_a_newline_is_still_said() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.command = vec!["gibt\nes-nicht".to_owned()];
    }
    let seen = events_to_end(&service, start).await;
    assert!(exited_with(&seen, 127), "{seen:?}");
    let finding = never_ran(&seen)
        .unwrap_or_else(|| panic!("the split line does not hide it: {:?}", diagnostics(&seen)));
    assert!(finding.why.contains("never started"), "{}", finding.why);
}

/// Was der Filter dem Agenten verweigert, steht im `Sandbox`-Strom:
/// zusammengefasst je Familie und Typ, mit Zahl, und vor dem Exit-Code
/// (HUM-138).
///
/// Der Befehl versucht dreimal `socket(AF_UNIX)` und zweimal
/// `socket(AF_INET, SOCK_DGRAM)`; jeder Versuch muss `EPERM` bekommen, und der
/// letzte Stand im Strom muss genau diese Zahlen tragen. Die Proben, mit denen
/// der Shim selbst seinen Filter prüft, zählen nicht mit.
#[tokio::test(flavor = "multi_thread")]
async fn refused_sockets_reach_the_stream_counted_before_the_exit() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let Some(python) = ["/usr/bin/python3", "/bin/python3"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
    else {
        refuse_under_ci("python3 is not installed", "apt-get install -y python3");
        return;
    };
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.command = vec![
            python.to_owned(),
            "-c".to_owned(),
            "import errno, socket, sys\n\
             def probe(*a):\n\
             \ttry:\n\
             \t\tsocket.socket(*a).close(); return 0\n\
             \texcept OSError as e:\n\
             \t\treturn e.errno\n\
             codes = [probe(socket.AF_UNIX, socket.SOCK_STREAM) for _ in range(3)]\n\
             codes += [probe(socket.AF_INET, socket.SOCK_DGRAM) for _ in range(2)]\n\
             sys.exit(0 if all(c == errno.EPERM for c in codes) else 9)\n"
                .to_owned(),
        ];
    }
    let seen = events_to_end(&service, start).await;

    let exit_at = seen
        .iter()
        .position(|event| matches!(event.event, Some(v1::sandbox_event::Event::Exit(_))))
        .expect("the agent reports its exit code");
    assert!(
        matches!(
            &seen[exit_at].event,
            Some(v1::sandbox_event::Event::Exit(exit)) if exit.code == 0
        ),
        "every attempt came back EPERM: {seen:?}"
    );
    let last = seen[..exit_at]
        .iter()
        .rev()
        .find_map(|event| match &event.event {
            Some(v1::sandbox_event::Event::Refusals(refusals)) => Some(refusals),
            _ => None,
        })
        .expect("the tally arrives before the exit code");
    assert_eq!(last.reporting, v1::RefusalReporting::On as i32, "{last:?}");
    let counts: Vec<(&str, &str, i32, u64)> = last
        .entries
        .iter()
        .map(|entry| {
            (
                entry.family.as_str(),
                entry.socket_type.as_str(),
                entry.reason,
                entry.count,
            )
        })
        .collect();
    assert_eq!(
        counts,
        [
            (
                "AF_UNIX",
                "SOCK_STREAM",
                v1::RefusalReason::Family as i32,
                3
            ),
            ("AF_INET", "SOCK_DGRAM", v1::RefusalReason::Type as i32, 2),
        ],
        "counted by pair, and the shim's own probes are not in it: {last:?}"
    );
    assert!(
        last.entries
            .iter()
            .all(|entry| entry.first_at.is_some() && entry.last_at.is_some()),
        "{last:?}"
    );
    assert!(
        !carries(&seen, "SANDBOX_019"),
        "a sandbox that reports says nothing about not reporting: {seen:?}"
    );
}

/// Die wartenden Änderungen eines Stroms, wenn er welche trägt (HUM-350).
fn disposable_changes(events: &[v1::SandboxEvent]) -> Option<&v1::DisposableChanges> {
    events.iter().find_map(|event| match &event.event {
        Some(v1::sandbox_event::Event::Changes(changes)) => Some(changes),
        _ => None,
    })
}

/// Das Ergebnis einer Übernahme oder eines Verwerfens (HUM-350).
fn outcome(events: &[v1::SandboxEvent]) -> Option<&v1::DisposableOutcome> {
    events.iter().find_map(|event| match &event.event {
        Some(v1::sandbox_event::Event::ChangesOutcome(outcome)) => Some(outcome),
        _ => None,
    })
}

/// Die Vorgabe `auto` über die RPC (HUM-357): Ein Start ohne Modus ist eine
/// Wegwerf-Sandbox, wo bubblewrap `--overlay` kennt und das
/// Laufzeitverzeichnis auf tmpfs liegt, und sonst ein direkter Lauf mit dem
/// Hinweis `SANDBOX_033`. Beides wird gemessen, nie vorausgesetzt: Welcher
/// Zweig gilt, sagt die Probe dieses Rechners.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_without_a_mode_is_disposable_where_the_system_allows_it() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    std::fs::write(fixture.work.join("readme.txt"), "before\n").expect("readme");
    // Die Fassung gibt es nur am konkreten Backend.
    let supported = humanitl_sandbox::BwrapBackend::detect(fixture.paths.clone())
        .is_ok_and(|backend| backend.version() >= Some(humanitl_sandbox::MIN_OVERLAY_VERSION))
        && humanitl_sandbox::disposable::require_tmpfs(&fixture.paths.runtime_dir().path).is_ok();
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.sandbox_mode = String::new();
        inner.command = vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "echo after > /work/readme.txt; exit 0".to_owned(),
        ];
    }
    let seen = events_to_end(&service, start).await;
    let readme = std::fs::read_to_string(fixture.work.join("readme.txt")).expect("readme");
    if supported {
        assert!(
            disposable_changes(&seen).is_some(),
            "the default is disposable here: {seen:?}"
        );
        assert_eq!(readme, "before\n", "the project is untouched");
        assert!(!carries(&seen, "SANDBOX_033"), "{seen:?}");
    } else {
        assert!(
            carries(&seen, "SANDBOX_033"),
            "the fallback says so: {seen:?}"
        );
        assert_eq!(readme, "after\n", "the fallback runs direct");
        assert!(disposable_changes(&seen).is_none());
    }
}

/// Ein Wegwerf-Lauf ohne Änderungen lässt nichts warten (HUM-357, Review):
/// keine Liste auf dem Strom, keine Schicht, und der nächste Start mit der
/// Vorgabe wird nicht abgelehnt. Sonst lehnte mit `auto` als Vorgabe jeder
/// zweite `humanitl run` ab, bis jemand verwirft.
#[tokio::test(flavor = "multi_thread")]
async fn a_disposable_run_without_changes_leaves_nothing_waiting() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.sandbox_mode = "disposable".to_owned();
        inner.command = vec!["/bin/sh".to_owned(), "-c".to_owned(), "exit 0".to_owned()];
    }
    let seen = events_to_end(&service, start.clone()).await;
    assert!(
        disposable_changes(&seen).is_none(),
        "a run without changes shows no list: {seen:?}"
    );
    assert!(!carries(&seen, "SANDBOX_030"), "{seen:?}");
    let again = events_to_end(&service, start).await;
    assert!(
        !carries(&again, "SANDBOX_030"),
        "nothing waits, so the next disposable start runs: {again:?}"
    );
}

/// Die Wegwerf-Sandbox über die RPC (HUM-350): Der Agent schreibt, das
/// Projekt bleibt unberührt, die Änderungen kommen ohne Frage nach dem Ende,
/// ein zweiter Wegwerf-Start wartet auf die Entscheidung, die Übernahme
/// schreibt nur die gewählte Datei, und die Aufzeichnung sagt, was geschah.
#[tokio::test(flavor = "multi_thread")]
async fn a_disposable_run_keeps_the_project_and_applies_only_what_was_chosen() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    std::fs::write(fixture.work.join("readme.txt"), "before\n").expect("readme");
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.sandbox_mode = "disposable".to_owned();
        inner.command = vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "echo after > /work/readme.txt; echo kept > /work/kept.txt; \
             echo dropped > /work/dropped.txt; ln -s /etc/shadow /work/out; exit 0"
                .to_owned(),
        ];
    }
    let seen = events_to_end(&service, start.clone()).await;
    let listed = disposable_changes(&seen)
        .unwrap_or_else(|| panic!("the changes come without anyone asking: {seen:?}"));
    assert!(
        summary(&seen).is_none(),
        "a disposable run has no project summary"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.work.join("readme.txt")).expect("readme"),
        "before\n",
        "the project is untouched"
    );
    assert!(!fixture.work.join("kept.txt").exists());
    let readme = listed
        .changes
        .iter()
        .find(|change| change.path == "readme.txt")
        .unwrap_or_else(|| panic!("readme.txt is listed: {listed:?}"));
    assert!(readme.diff.contains("-before\n+after\n"), "{}", readme.diff);
    let out = listed
        .changes
        .iter()
        .find(|change| change.path == "out")
        .unwrap_or_else(|| panic!("the link is listed: {listed:?}"));
    assert!(!out.refused.is_empty(), "{out:?}");

    // Ein zweiter Wegwerf-Start nimmt die wartenden Änderungen nicht weg.
    let refused = events_to_end(&service, start).await;
    assert!(carries(&refused, "SANDBOX_030"), "{refused:?}");

    let ids: Vec<String> = listed
        .changes
        .iter()
        .filter(|change| change.path == "readme.txt" || change.path == "kept.txt")
        .map(|change| change.id.clone())
        .collect();
    let applied = events_to_end(
        &service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::ApplyChanges(
                v1::sandbox_request::ApplyChanges {
                    sandbox_id: listed.sandbox_id.clone(),
                    ids,
                    overwrite: false,
                    overwrite_ids: Vec::new(),
                },
            )),
        },
    )
    .await;
    let done = outcome(&applied).unwrap_or_else(|| panic!("an outcome: {applied:?}"));
    assert_eq!(done.outcome, "applied");
    assert_eq!(
        std::fs::read_to_string(fixture.work.join("readme.txt")).expect("readme"),
        "after\n"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.work.join("kept.txt")).expect("kept"),
        "kept\n"
    );
    assert!(!fixture.work.join("dropped.txt").exists());
    assert!(std::fs::symlink_metadata(fixture.work.join("out")).is_err());
    assert!(
        done.discarded.iter().any(|path| path == "dropped.txt"),
        "{done:?}"
    );

    assert_nothing_waits_and_the_decision_is_recorded(&fixture, &service, &listed.sandbox_id).await;
}

/// Nach einer Übernahme wartet nichts mehr, keine Schicht liegt mehr im
/// Laufzeitverzeichnis, und die Aufzeichnung nennt die Entscheidung
/// (HUM-350).
async fn assert_nothing_waits_and_the_decision_is_recorded(
    fixture: &Fixture,
    service: &SandboxService,
    sandbox_id: &str,
) {
    // Nichts wartet mehr, und keine Schicht liegt mehr im Laufzeitverzeichnis.
    let after = events_to_end(
        service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Changes(())),
        },
    )
    .await;
    assert!(carries(&after, "SANDBOX_031"), "{after:?}");
    let layers = fixture.paths.runtime_dir().path.join("disposable");
    assert_eq!(
        std::fs::read_dir(&layers).map_or(0, Iterator::count),
        0,
        "no upper layer stays behind"
    );

    fixture.recorder.flush().await;
    let sandbox = humanitl_core::ids::SandboxId::parse(sandbox_id).expect("an id");
    let row = fixture
        .recorder
        .get_session_summary(sandbox)
        .await
        .expect("the lookup works")
        .unwrap_or_else(|| panic!("the decision on {sandbox} is in the recording"));
    let stored: serde_json::Value = serde_json::from_str(&row.json).expect("json");
    assert_eq!(stored["disposable"]["outcome"], "applied", "{}", row.json);
    assert!(
        stored["disposable"]["applied"]
            .as_array()
            .is_some_and(|paths| paths.iter().any(|path| path == "kept.txt")),
        "{}",
        row.json
    );
}

/// Die Übernahme schreibt in den Ordner, der gestartet wurde, auch wenn sein
/// Pfad inzwischen woanders hinführt (HUM-350, Review C1).
///
/// Mutationsbeweis: Öffnet `Waiting` den Projektordner beim Übernehmen wieder
/// über den Pfad, landet `moved.txt` im neuen, leeren Ordner.
#[tokio::test(flavor = "multi_thread")]
async fn apply_writes_into_the_folder_that_was_started_even_if_its_path_moved() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.sandbox_mode = "disposable".to_owned();
        inner.command = vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "echo moved > /work/moved.txt; exit 0".to_owned(),
        ];
    }
    let seen = events_to_end(&service, start).await;
    let listed = disposable_changes(&seen)
        .unwrap_or_else(|| panic!("the changes come without anyone asking: {seen:?}"));
    // Der Mensch benennt den Ordner um und legt an seinen Platz einen neuen.
    let moved = fixture.work.with_file_name("project-moved");
    std::fs::rename(&fixture.work, &moved).expect("rename the project");
    std::fs::create_dir(&fixture.work).expect("a new folder at the old path");
    let applied = events_to_end(
        &service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::ApplyChanges(
                v1::sandbox_request::ApplyChanges {
                    sandbox_id: listed.sandbox_id.clone(),
                    ids: Vec::new(),
                    overwrite: false,
                    overwrite_ids: Vec::new(),
                },
            )),
        },
    )
    .await;
    assert!(outcome(&applied).is_some(), "{applied:?}");
    assert_eq!(
        std::fs::read_to_string(moved.join("moved.txt")).expect("written where it started"),
        "moved\n"
    );
    assert!(
        !fixture.work.join("moved.txt").exists(),
        "not into the new folder"
    );
}

/// Ein Projekt, das Schreibweisen gleichsetzt, startet nicht als
/// Wegwerf-Sandbox (HUM-482): Der Scan vergleicht die Masken genau, und
/// `.ENVRC` wäre dort `.envrc`. Ein harter Verweis unter der anderen
/// Schreibweise spielt das Falten nach, wie es ein Dateisystem ohne
/// Casefold-Attribut verrät. Ausdrücklich `disposable` heißt `SANDBOX_030`
/// und nichts läuft; die Vorgabe `auto` läuft direkt, mit dem Hinweis.
///
/// Mutationsbeweis: der Aufruf von `refuse_case_folding` im Start fehlt, und
/// der erste Lauf startet.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_folds_case_is_no_disposable_sandbox() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    std::fs::write(fixture.work.join(".envrc"), "export CANARY=1\n").expect("envrc");
    std::fs::hard_link(fixture.work.join(".envrc"), fixture.work.join(".ENVRC")).expect("link");
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.sandbox_mode = "disposable".to_owned();
        inner.command = vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "echo ran > /work/ran.txt; exit 0".to_owned(),
        ];
    }
    let seen = events_to_end(&service, start.clone()).await;
    let refusal = diagnostics(&seen)
        .into_iter()
        .find(|diagnostic| diagnostic.code == "SANDBOX_030")
        .unwrap_or_else(|| panic!("the start is refused: {seen:?}"));
    // Ohne Wegwerf-Sandbox auf diesem System lehnt der Start aus einem
    // anderen Grund ab; unter `CI` ist das ein Fehler.
    if !refusal.why.contains("names the same entry in another case") {
        refuse_under_ci(
            &format!("no disposable sandbox here: {}", refusal.why),
            "run where the sandbox backend supports a disposable sandbox and the runtime \
             directory lies on tmpfs",
        );
        return;
    }
    assert!(disposable_changes(&seen).is_none(), "{seen:?}");
    assert!(!fixture.work.join("ran.txt").exists(), "nothing ran");

    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.sandbox_mode = String::new();
    }
    let seen = events_to_end(&service, start).await;
    assert!(
        carries(&seen, "SANDBOX_033"),
        "the fallback says so: {seen:?}"
    );
    assert!(disposable_changes(&seen).is_none(), "{seen:?}");
    assert!(
        fixture.work.join("ran.txt").exists(),
        "the fallback runs direct"
    );
}

/// Faltet das Projekt erst nach dem Start (HUM-482, Review), lehnt die
/// Übernahme ab: `SANDBOX_031`, nichts geschrieben. Der harte Verweis
/// `.ENVRC` entsteht hier nach dem Lauf, wie ein Ordner, den der Mensch
/// inzwischen gefaltet hat.
///
/// Mutationsbeweis: `Waiting::refuse_case_folding` liefert immer `Ok`, und
/// die Übernahme schreibt.
#[tokio::test(flavor = "multi_thread")]
async fn folding_that_appears_after_the_start_refuses_the_apply() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    std::fs::write(fixture.work.join(".envrc"), "export CANARY=1\n").expect("envrc");
    std::fs::write(fixture.work.join("readme.txt"), "before\n").expect("readme");
    let service = fixture.service();
    let mut start = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(inner)) = start.op.as_mut() {
        inner.sandbox_mode = "disposable".to_owned();
        inner.command = vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "echo after > /work/readme.txt; exit 0".to_owned(),
        ];
    }
    let seen = events_to_end(&service, start).await;
    let Some(listed) = disposable_changes(&seen) else {
        refuse_under_ci(
            &format!("no disposable sandbox here: {seen:?}"),
            "run where the sandbox backend supports a disposable sandbox and the runtime \
             directory lies on tmpfs",
        );
        return;
    };
    let ids: Vec<String> = listed
        .changes
        .iter()
        .filter(|change| change.path == "readme.txt")
        .map(|change| change.id.clone())
        .collect();
    assert_eq!(ids.len(), 1, "{listed:?}");
    std::fs::hard_link(fixture.work.join(".envrc"), fixture.work.join(".ENVRC")).expect("link");
    let applied = events_to_end(
        &service,
        v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::ApplyChanges(
                v1::sandbox_request::ApplyChanges {
                    sandbox_id: listed.sandbox_id.clone(),
                    ids,
                    overwrite: false,
                    overwrite_ids: Vec::new(),
                },
            )),
        },
    )
    .await;
    let refusal = diagnostics(&applied)
        .into_iter()
        .find(|diagnostic| diagnostic.code == "SANDBOX_031")
        .unwrap_or_else(|| panic!("the apply is refused: {applied:?}"));
    assert!(
        refusal.why.contains("names the same entry in another case"),
        "{}",
        refusal.why
    );
    assert_eq!(
        std::fs::read_to_string(fixture.work.join("readme.txt")).expect("readme"),
        "before\n",
        "nothing is written"
    );
}

/// Without a model server the agent the daemon starts itself does not
/// start: `LLM_012` after the backend's plan, and the sandbox never runs
/// (GitHub #112). The default configuration has `OpenCode` and no
/// `llm.endpoint`.
///
/// Mutation proof: without the refusal in `Inner::launch_with` the start
/// reaches `running` and `LLM_012` never arrives.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_of_the_agent_without_a_model_server_never_runs() {
    let fixture = Fixture::new();
    if !usable(&fixture) {
        return;
    }
    let service = fixture.service();
    let mut request = fixture.start();
    if let Some(v1::sandbox_request::Op::Start(start)) = request.op.as_mut() {
        start.command.clear();
    }
    let seen = events(&service, request).await;
    assert!(carries(&seen, "LLM_012"), "{seen:?}");
    let states = states(&seen);
    assert!(!states.contains(&v1::SandboxState::Running), "{states:?}");
    assert!(states.contains(&v1::SandboxState::Failed), "{states:?}");
}
