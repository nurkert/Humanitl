//! Hintergrunddienst: Proxy, Sandbox-Verwaltung, Aufzeichnung, gRPC-Server. Nur Verdrahtung, keine Fachlogik.
//!
//! Zwei Betriebsarten, eine Schnittstelle:
//!
//! - Ohne Argumente der echte Daemon (HUM-018): Konfiguration laden, CA
//!   öffnen, Registry und Halte-Warteschlange anlegen, eine Proxy-Sitzung auf
//!   `$XDG_RUNTIME_DIR/humanitl/proxy/proxy.sock` starten und den gRPC-Dienst
//!   auf `daemon.sock` bedienen, bis `SIGTERM` oder `SIGINT` kommt.
//! - Mit `--fake <session.jsonl>` derselbe Socket, dieselbe Token-Datei,
//!   dieselbe Schnittstelle, aber eine aufgezeichnete Sitzung statt eines
//!   Proxys — die Oberfläche merkt den Unterschied nicht (HUM-005,
//!   `fixtures/sessions/README.md`).
//!
//! Die Reihenfolge beim Start ist festgelegt und wichtig: Pfade, Konfiguration,
//! `tracing`, CA, Registry und Warteschlange, Proxy, gRPC-Dienst. Was danach
//! kommt, ist das Warten auf das Signal; danach wird die Sandbox beendet, die
//! Sitzungen werden gestoppt und Socket und Token entfernt.
//!
//! Der Abschied hat selbst eine Reihenfolge und eine Frist (HUM-142): **erst
//! das Kind, dann der eigene Abschied.** Die Sandbox wird über
//! [`SandboxService::shutdown`] beendet (`SIGTERM`, nach `KILL_GRACE`
//! `SIGKILL`), und was danach an Aufgaben übrig ist, bekommt [`TASK_GRACE`]
//! und wird dann fallen gelassen. Ohne beides wartete der Daemon ohne Frist
//! auf das Kind der Sandbox, das ihn nicht gehen lässt.
//!
//! Jeder Fehlerpfad hier ist ein [`Diagnostic`]: Code, Überschrift, Grund und,
//! wo es einen gibt, ein Vorschlag zur Behebung. `main` schreibt ihn als eine
//! Zeile (plus eine für den Vorschlag) und endet mit Status 1.
// `deny` statt `forbid`: Genau eine Stelle, die Übernahme des Sockets, den
// systemd als Deskriptor 3 übergibt, braucht `unsafe` und erlaubt es sich dort
// selbst (`systemd.rs`, HUM-053). Jede andere Stelle bleibt verboten.
#![deny(unsafe_code)]
#![deny(missing_docs)]

// Der Daemon baut nie mit der Umgehung der Zulassung (HUM-431): Hat Cargo das
// Feature `unadmitted-backends` in die Sandbox-Crate vereinigt, bricht der Bau
// hier ab, statt ein Programm zu liefern, das eine nicht zugelassene Stufe
// starten könnte.
const _: () = assert!(
    !humanitl_sandbox::UNADMITTED_BACKENDS_BUILT,
    "humanitld must not be built with the admission bypass of humanitl-sandbox (HUM-431)"
);

mod audit_retention;
mod audit_sink;
mod pace;
mod replaced;
mod systemd;

use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use clap::Parser;
use humanitl_audit::kinds::{DaemonStarted, RetentionApplied, SessionStarted};
use humanitl_audit::{Anchor, AuditKey, RecordKind, sha256_hex};
use humanitl_audit_log::{
    AnchorMirror, AuditHandle, AuditKeyFile as _, AuditWriter, WriterOptions,
};
use humanitl_catalog::Catalog;
use humanitl_config::private_dir::{ensure_private_dir, with_own_runtime_dir_fix};
use humanitl_config::secret::KeyStore;
use humanitl_config::{Config, Paths as XdgPaths, ResolverConfig, WorkMode};
use humanitl_core::diagnostics::codes;
use humanitl_core::shell::shell_path;
use humanitl_core::{
    Diagnostic, FixAction, FlowEvent, InterceptPause, ResumeReason, SandboxNoticeSink, SecretMasks,
    SessionId, Severity,
};
use humanitl_ipc::fake::{FakeDaemon, FakeOptions, Gates, Session};
use humanitl_ipc::sandbox::SandboxPorts;
use humanitl_ipc::session::{SessionResolver, bundled_rules};
use humanitl_ipc::{
    AuditService, DaemonService, DomainTable, HeldNotices, IpcServer, SandboxService, auth,
    bind_socket, v1,
};
use humanitl_proxy::ca::{CaStore, DEFAULT_LEAF_CAPACITY, LeafCache};
use humanitl_proxy::egress::Direct;
use humanitl_proxy::handler::ProxyLimits;
use humanitl_proxy::pipeline::FlowPipeline;
use humanitl_proxy::rules_store::RulesStore;
use humanitl_proxy::session::{SessionSettings, SessionState};
use humanitl_proxy::upstream::ClientTls;
use humanitl_proxy::{
    AskPipeline, CertificateDer, ConnectionContext, DomainSink, FlowHandler, FlowRegistry,
    HandlerPorts, HoldQueue, LlmProbe, MetaEndpoint, MetaStatus, ProxyCore, Resolver, ResolverPort,
    RulesPipeline, Scanner, Tier1Scanner, Upstream,
};
use humanitl_recorder::{
    AnchorStore, AuditAnchor, PurgeReport, Recorder, RecorderError, RecorderSettings, Retention,
    SessionMeta, read_anchors,
};
use tokio::net::UnixListener;
// tonic bringt `tokio-stream` mit dem Feature `net` bereits mit (über sein
// `server`-Feature); der Wrapper von dort erspart diesem Binary eine eigene
// Abhängigkeit außerhalb von `[workspace.dependencies]`.
use tonic::codegen::tokio_stream::wrappers::UnixListenerStream;
use tonic::transport::Server;

use crate::audit_retention::AuditRetention;
use crate::audit_sink::AuditSink;

/// Der Hintergrunddienst von Humanitl.
#[derive(Debug, Parser)]
#[command(name = "humanitld", version, about, long_about = None)]
struct Cli {
    /// Spielt eine aufgezeichnete Sitzung statt eines echten Proxys.
    #[arg(long, value_name = "SESSION.JSONL")]
    fake: Option<PathBuf>,

    /// Zeitraffer: teilt alle Zeitstempel der Sitzung durch diesen Wert.
    /// Eine endliche Zahl über null.
    #[arg(long, default_value_t = 1.0, value_name = "N", value_parser = parse_speed)]
    speed: f64,

    /// Startet die Sitzung nach dem Ende neu, mit neuen Flow-Ids.
    #[arg(long = "loop")]
    repeat: bool,

    /// Rafft auch die Wartezeiten der `hold`-Zeilen mit `--speed`.
    #[arg(long)]
    scale_timeouts: bool,

    /// Hält den Abspieler an dieser Stelle der Sitzung an (in `t_ms`, vor dem
    /// Zeitraffer), bis der Prozess ein `SIGUSR1` bekommt. Mehrfach möglich;
    /// jedes Signal gibt den nächsten Haltepunkt frei. Nur für Testläufe.
    #[arg(long = "pause-at", value_name = "T_MS")]
    pause_at: Vec<u64>,

    /// Wartezeit für `hold`-Zeilen ohne eigenen Wert, in Sekunden.
    #[arg(long, default_value_t = 300, value_name = "SECS")]
    hold_timeout_secs: u64,

    /// Kapazität des Ereignis-Rundfunks (`limits.event_buffer`), mindestens 1.
    #[arg(
        long,
        default_value_t = 1024,
        value_name = "N",
        value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..)
    )]
    event_buffer: usize,

    /// Abweichender Pfad des gRPC-Sockets; die Token-Datei liegt daneben.
    #[arg(long, value_name = "PATH")]
    socket: Option<PathBuf>,

    /// Nimmt die Wurzel aus `resolver.test_ca` als zusätzlichen
    /// Vertrauensanker für Verbindungen zum Ziel an. Nur für Testläufe.
    ///
    /// Ohne dieses Flag gilt die Datei nicht, gleich was in der Konfiguration
    /// steht: Eine fremde Wurzel darf nur gelten, wenn ein Mensch sie beim
    /// Start ausdrücklich zulässt (`docs/SECURITY.md` 5, HUM-087).
    #[arg(long)]
    allow_test_ca: bool,
}

/// `--speed` war keine endliche Zahl über null.
#[derive(Debug, thiserror::Error)]
#[error("speed must be a finite number greater than 0, got {0:?}")]
struct SpeedError(String);

/// Liest `--speed`. `nan`, `inf`, null und negative Werte enden hier mit
/// einer klaren Meldung statt später als Panik in `Duration::div_f64`.
fn parse_speed(text: &str) -> Result<f64, SpeedError> {
    match text.trim().parse::<f64>() {
        Ok(speed) if speed.is_finite() && speed > 0.0 => Ok(speed),
        _ => Err(SpeedError(text.to_owned())),
    }
}

/// Wie lange der Prozess nach dem Abschied noch auf seine eigenen Aufgaben
/// wartet, bevor er sie fallen lässt (HUM-142).
///
/// Die Laufzeit wartet beim Fallenlassen ohne Frist auf jede blockierende
/// Aufgabe, die gerade läuft — und eine davon ist das `wait` auf den Prozess
/// der Sandbox. Am 2026-09-07 stand der Daemon deshalb zweimal hinter seiner
/// letzten Zeile (`recording flushed`), während die Sandbox weiterlief: ein
/// Hänger ohne Meldung. Die Sandbox ist zu diesem Zeitpunkt beendet
/// ([`SandboxService::shutdown`]), diese Frist deckt also nur noch den Rest.
const TASK_GRACE: Duration = Duration::from_secs(5);

fn main() -> ExitCode {
    // Zuerst, was systemd übergeben hat (HUM-053): Die Variablen der Übergabe
    // müssen aus der Umgebung, bevor irgendein Thread entsteht, der sie lesen
    // könnte, und bevor ein Kind sie erbt.
    //
    // SAFETY: Hier läuft genau ein Thread. Die Tokio-Laufzeit wird erst in der
    // nächsten Anweisung gebaut, und nichts davor startet einen Thread; das
    // ist die Bedingung von `claim_from_process` (`std::env::remove_var`).
    #[allow(unsafe_code)]
    let passed = unsafe { systemd::claim_from_process() };
    // Eigene Laufzeit statt `#[tokio::main]`: Nur so lässt sich das Warten am
    // Ende befristen. `#[tokio::main]` lässt die Laufzeit fallen, und das
    // wartet ohne Frist.
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("humanitld: cannot start the async runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    let code = match runtime.block_on(run(passed)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(diagnostic) => {
            eprintln!("humanitld: {diagnostic}");
            if let Some(hint) = fix_hint(diagnostic.fix.as_ref()) {
                eprintln!("humanitld: fix: {hint}");
            }
            ExitCode::FAILURE
        }
    };
    if let Some(diagnostic) = shutdown_runtime(runtime, TASK_GRACE) {
        eprintln!("humanitld: {diagnostic}");
    }
    code
}

/// Wartet auf die Aufgaben der Laufzeit, höchstens `grace`, und sagt es, wenn
/// die Frist nicht gereicht hat.
///
/// Was nach `grace` noch läuft, wird fallen gelassen; der Prozess endet
/// trotzdem. Das ist die Frist aus HUM-142: Ein Abschied, der auf eine
/// blockierende Aufgabe ohne Ende wartet, ist kein Abschied.
fn shutdown_runtime(runtime: tokio::runtime::Runtime, grace: Duration) -> Option<Diagnostic> {
    let started = std::time::Instant::now();
    runtime.shutdown_timeout(grace);
    let took = started.elapsed();
    (took >= grace).then(|| {
        Diagnostic::builder(codes::DAEMON_009, Severity::Warning)
            .why(format!(
                "tasks of this background service were still running {} s after the farewell began, so they \
                 were dropped and the process ended anyway",
                grace.as_secs_f32()
            ))
            .build()
    })
}

/// Ein Behebungsvorschlag als eine Zeile für das Terminal.
fn fix_hint(fix: Option<&FixAction>) -> Option<String> {
    Some(match fix? {
        FixAction::SetEnv { key, value } => format!("export {key}={value}"),
        FixAction::ChangeSetting { key, value } => format!("{key} = {value}"),
        FixAction::EditSetting { key } => format!("set {key}"),
        FixAction::CopyCommand(command) | FixAction::OpenUrl(command) => command.clone(),
        FixAction::RemountReadOnly(path) => format!("remount read-only: {}", path.display()),
        other @ (FixAction::AddRule(_) | FixAction::InstallService) => other.as_str().to_owned(),
    })
}

/// Schaltet `tracing` auf JSON nach `stderr`.
///
/// Eine Zeile je Ereignis, damit `journald` und `humanitl doctor` sie ohne
/// Zwischenschritt lesen können. Die Stufe kommt aus `RUST_LOG`, sonst `info`.
fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .json()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .try_init();
}

/// Der Lauf selbst; jeder Fehler kommt als Befund zurück.
async fn run(passed: Result<Option<systemd::Passed>, Diagnostic>) -> Result<(), Diagnostic> {
    let cli = Cli::parse();
    init_tracing();
    // Vor der Wahl der Betriebsart: Eine unlesbare Übergabe beendet jeden
    // Start, auch den mit `--fake` (HUM-053).
    let passed = passed?;
    match cli.fake.clone() {
        Some(path) => {
            refuse_passed_for_fake(passed.as_ref())?;
            run_fake(&cli, &path).await
        }
        // Auf dem Heap: Der Zustand des Daemons trägt die aufgelöste
        // Konfiguration, und mit der Wahl des Servers je Sitzung (HUM-400)
        // wurde der Future größer als `clippy::large_futures` zulässt.
        None => Box::pin(run_daemon(&cli, passed)).await,
    }
}

/// Weist eine Socket-Übergabe im Modus `--fake` ab (`DAEMON_013`).
///
/// Der Fake bindet seinen Socket immer selbst. Eine Übergabe, die er nicht
/// prüft und nicht bedient, ließe Deskriptor 3 offen und ungeprüft neben einem
/// Dienst stehen, der lange läuft; deshalb startet er dann gar nicht.
fn refuse_passed_for_fake(passed: Option<&systemd::Passed>) -> Result<(), Diagnostic> {
    if passed.is_none() {
        return Ok(());
    }
    Err(Diagnostic::builder(codes::DAEMON_013, Severity::Blocking)
        .why(
            "systemd passed a socket (LISTEN_PID and LISTEN_FDS name this process), but \
             humanitld --fake does not support socket activation and binds its own socket; \
             start the fake without humanitld.socket"
                .to_owned(),
        )
        .fix(FixAction::CopyCommand(
            "humanitld --fake <session.jsonl>".to_owned(),
        ))
        .build())
}

/// Der echte Daemon (HUM-018).
///
/// Reihenfolge wie im Modul-Kommentar. Der Proxy startet vor dem gRPC-Dienst,
/// damit ein Client, der auf `GetInfo` antwortet bekommt, auch eine Sitzung
/// vorfindet; der gRPC-Dienst räumt am Ende das Token weg und den Socket,
/// wenn er ihn selbst gebunden hat (einen von systemd übergebenen lässt er
/// liegen, HUM-053), diese Funktion die Proxy-Sitzung.
async fn run_daemon(cli: &Cli, passed: Option<systemd::Passed>) -> Result<(), Diagnostic> {
    let xdg = XdgPaths::from_process();

    // Zuerst die Frage, ob hier schon ein Daemon läuft, und erst dann alles,
    // was Dateien anlegt. Ein zweiter Start darf dem ersten nichts wegnehmen:
    // der Proxy-Socket wird beim Binden ersetzt, und ein später abgebrochener
    // zweiter Lauf hätte dem ersten damit den Weg in die Sandbox abgeschnitten.
    let (paths, proxy_path) = Runtime::for_daemon(cli.socket.clone())?;
    let socket = daemon_socket(&paths, passed)?;
    free_socket(&proxy_path, ADVICE_PROXY_SOCKET)?;

    let base = load_config(&xdg)?;
    let config = base.config.clone();

    // Vor allem, was Dateien anlegt: Eine unbrauchbare Testwurzel beendet den
    // Start hier, und weder `daemon.sock` noch `proxy.sock` entstehen
    // (HUM-087).
    let test_ca = announce_test_ca(cli.allow_test_ca, &config)?;
    announce_overrides(&config.resolver);

    // Die Aufzeichnung zuerst: Ohne sie hat der Daemon kein Gedächtnis, und
    // eine Sitzung, die aufzeichnen soll und es nicht kann, startet nicht
    // (`RECORDER_001`). Alles danach hängt an ihr.
    let recorder = open_recorder(&xdg, &config)?;
    let catalog = Arc::new(load_catalog(&xdg));

    let ca = Arc::new(CaStore::open(&xdg)?);
    tracing::info!(
        dir = %ca.dir().display(),
        fingerprint = %ca.fingerprint_sha256(),
        created = ca.was_created(),
        "certificate authority ready"
    );

    let session = SessionId::new();
    let domains = Arc::new(DomainTable::new(
        Arc::clone(&catalog),
        Some(recorder.clone()),
    ));
    // Dieselben Masken wie die Aufzeichnung: Ein Schlüssel, den der Start
    // einer Sitzung dort einträgt, ist damit auch kein Fund (HUM-140).
    let scanner = build_scanner(&config, recorder.masks())?;
    let queue = build_queue(&config, &recorder, &domains, &scanner);

    // Die Sitzung steht in der Aufzeichnung, bevor der erste Flow kommt:
    // `flows.session_id` ist ein Fremdschlüssel.
    recorder.start_session(&session_meta(session, &config));

    // Das Audit-Log nach der Aufzeichnung und vor dem Proxy (HUM-050).
    let (audit, sink, audit_log) = start_audit(&xdg, &config, &queue, session)?;
    let watchers = Watchers::start(&recorder, &queue, &audit, &xdg, &config);

    let proxy = ProxyCore::new();
    let rules = load_rules(&xdg, &base, session);
    // Die Pause des Abfangens (HUM-407): eine für den ganzen Daemon, nur im
    // Speicher, ein Neustart beginnt ohne sie.
    let pause = {
        let queue = Arc::clone(&queue);
        Arc::new(InterceptPause::announcing(move |event| {
            queue.publish(event);
        }))
    };
    let settings = session_settings(&config, &pause);
    // Ein Port fuer den ganzen Lauf: Der Zaehler, den `daemon status` zeigt,
    // und der Zwischenspeicher gehoeren derselben Instanz (HUM-024).
    let resolver = Arc::new(ResolverPort::from_config(&config.resolver)?);
    let proxy_socket = proxy.start_session(
        session,
        &proxy_path,
        build_handler(
            &config,
            &HandlerWiring {
                queue: Arc::clone(&queue),
                ca: Arc::clone(&ca),
                rules: Arc::clone(&rules),
                scanner: Arc::clone(&scanner),
                recorder: recorder.clone(),
                resolver: Arc::clone(&resolver) as Arc<dyn Resolver>,
                settings: Arc::clone(&settings),
            },
            &test_ca.roots,
        )?,
        ConnectionContext::plain(session),
    )?;
    tracing::info!(
        socket = %proxy_socket.display(),
        session = %session,
        "proxy session started"
    );

    sweep_disposable_layers(&xdg, &config.sandbox);

    // Der Dienst bleibt hier greifbar: Der Abschied unten braucht ihn, um die
    // Sandbox zu beenden, bevor der Daemon selbst geht (HUM-142). Er ist
    // billig zu klonen; der Zustand liegt hinter einem `Arc`.
    let sandbox = SandboxService::new(
        SessionResolver::new(xdg.clone(), base),
        session,
        sandbox_ports(
            &queue,
            &rules,
            &settings,
            &recorder,
            &audit.handle(),
            session,
        ),
    );
    let server = IpcServer::new(Arc::clone(&queue), &config, Some(session))
        .with_rules(Arc::clone(&rules), Some(recorder.clone()))
        .with_recorder(recorder.clone())
        .with_domains(Arc::clone(&domains))
        // Regeländerungen und Netzsuchen gehen ins Audit-Log (HUM-050).
        .with_audit(audit.handle())
        // Und dieselbe Kette beantwortet `Audit`: mit dem Schlüssel des
        // Schreibers und den Ankern aus derselben Datenbank (HUM-156).
        .with_audit_log(audit_log)
        // Die Sandbox derselben Sitzung: dasselbe Profil, dasselbe
        // Projektverzeichnis und derselbe Proxy-Socket, den der Proxy oben
        // gerade geöffnet hat (HUM-040). Der Resolver statt einer
        // eingefrorenen Konfiguration: Jeder Start löst für seine Sitzung neu
        // auf und schreibt Regeln und Frist dorthin, wo Proxy und
        // Meta-Endpunkt sie lesen (HUM-067).
        .with_sandbox(sandbox.clone())
        // Nur hier lässt sich die Pause setzen: am Socket des Daemons
        // (HUM-407).
        .with_intercept(Arc::clone(&pause));
    // Dieselben Wurzeln für die Endpunkt-Probe wie für den Proxy: Zwei
    // verschiedene Vertrauensentscheidungen in einem Prozess wären die
    // Überraschung, die dieses Repository vermeidet, und die Probe spricht mit
    // demselben Netz (HUM-087). Ohne Flag bleibt es bei der Probe, die
    // `IpcServer::new` selbst gebaut hat.
    let server = match probe_with_roots(&config, &test_ca.roots)? {
        Some(probe) => server.with_llm_probe(probe),
        None => server,
    };
    let (signal, stop_reason) = shutdown_with_reason(Some(retirement(&socket, &sandbox)));
    let (signal, farewell) = signal_that_ends_the_sandbox(signal, sandbox.clone());
    let result = serve_beside_updates(socket, &paths.socket, &paths.token, server, signal).await;
    join_farewell(farewell, sandbox).await;
    // Mit dem Daemon endet die Pause; ihr Ende steht im Audit-Log, bevor der
    // Sink unten `session.ended` schreibt (HUM-407).
    pause.resume(ResumeReason::DaemonStopping);

    // Erst die Sitzungen, dann zurückkehren: der Accept-Loop endet, und mit
    // ihm verschwindet der Socket, den die Sandbox eingehängt hätte.
    proxy.stop_session(session);
    tracing::info!(session = %session, "proxy session stopped");

    // Der geordnete Abschied der Aufzeichnung: Ende der Sitzung eintragen,
    // dann warten, bis alles Geschickte in der Datenbank steht. Ohne das
    // `flush` verlöre der letzte Bündel-Zeitraum die jüngsten Flows.
    watchers.stop();
    recorder.end_session(session);
    recorder.flush().await;
    tracing::info!(session = %session, "recording flushed");

    // Zuletzt das Audit-Log: `session.ended`, `daemon.stopped`, der Anker.
    stop_audit(sink, audit, stop_reason_of(&result, &stop_reason)).await;
    result
}

/// [`systemd::serve`], und neben dem Dienst die stündliche Runde der
/// automatischen Updates isoliert installierter Agenten (GitHub #203), die mit
/// ihm endet. Mit der Vorgabe `agents.auto_update = "off"` geht dabei keine
/// Anfrage hinaus. Erste Runde und Abstand kommen im Takt des Dienstes
/// ([`pace::current`], GitHub #206).
fn serve_beside_updates<'a>(
    socket: systemd::Socket,
    path: &'a Path,
    token_path: &'a Path,
    server: IpcServer,
    signal: impl Future<Output = ()> + Send + 'static,
) -> std::pin::Pin<Box<dyn Future<Output = Result<(), Diagnostic>> + Send + 'a>> {
    // Auf dem Heap: der Dienst ist groß (`clippy::large_futures`).
    Box::pin(async move {
        let pace = pace::current();
        let agent_updates = tokio::spawn(server.agent_update_loop(
            pace.of(humanitl_ipc::agent_updates::FIRST_ROUND),
            pace.of(humanitl_ipc::agent_updates::TICK),
        ));
        let result = systemd::serve(socket, path, token_path, server, signal).await;
        agent_updates.abort();
        result
    })
}

/// Dasselbe Signal, und der Abschied der Sandbox, der mit ihm beginnt.
///
/// **Erst das Kind, dann der eigene Abschied** (HUM-142). Das Sandbox-Backend
/// startet mit `--die-with-parent`: Wer den Daemon härter beendet, ohne das
/// Kind zu erschlagen, lässt es verwaist zurück; und wer ohne Frist auf ein
/// Kind wartet, das `SIGTERM` abfängt, steht für immer. Beides hat am
/// 2026-09-07 je einen M3-Lauf zum Stehen gebracht.
///
/// **Der Abschied beginnt mit dem Signal und nicht nach dem Ausklang.**
/// [`systemd::serve`] lässt offenen Aufrufen
/// `humanitl_ipc::SHUTDOWN_GRACE` (5 s), und ein Agent, der `SIGTERM`
/// abfängt, bekommt seine eigenen fünf. Nacheinander wartete ein Mensch auf
/// zwei Fristen, die nichts voneinander wollen: bis zu 5 + 11 + 5 = 21 s.
/// Nebeneinander laufen sie zusammen, und keine Zusage geht dabei verloren —
/// eine Sandbox, die noch lebt, während der Dienst seine letzten Clients
/// verabschiedet, hat nichts mehr zu tun; ihr Ende steht fest, sobald das
/// Signal da ist.
///
/// Zurück kommt das Signal für den Dienst und der Empfänger, über den
/// [`join_farewell`] die begonnene Aufgabe wieder einsammelt.
fn signal_that_ends_the_sandbox(
    signal: impl Future<Output = ()> + Send + 'static,
    sandbox: SandboxService,
) -> (
    impl Future<Output = ()> + Send + 'static,
    tokio::sync::oneshot::Receiver<tokio::task::JoinHandle<()>>,
) {
    let (started, waiting) = tokio::sync::oneshot::channel();
    let signal = async move {
        signal.await;
        // Der Riegel steht **hier** und nicht erst in der Aufgabe: Zwischen
        // diesem Punkt und ihrem ersten Griff läuft der Ausklang des Dienstes,
        // und eine Verbindung, die dort noch offen ist, könnte in genau der
        // Lücke eine Sandbox starten.
        sandbox.begin_leaving();
        let _ = started.send(tokio::spawn(farewell_sandbox(sandbox)));
    };
    (signal, waiting)
}

/// Sammelt den Abschied ein, der mit dem Signal begann, und sieht danach ein
/// zweites Mal nach.
///
/// Kam nie ein Signal — der Dienst endete an einem Fehler —, gibt es auch
/// keine Aufgabe. Der zweite Blick gilt einem `Start`, der beim Signal schon
/// unterwegs war und sein Handle erst während des Ausklangs ablegt: Ohne ihn
/// bekäme genau diese Sandbox keinen geordneten Abschied, sondern nur das
/// `SIGKILL`, das `--die-with-parent` an das Ende des Daemons hängt. Läuft
/// nichts mehr, kostet er nichts.
///
/// Zuletzt gibt es frei, was der Daemon für Sandboxen unter dem
/// Laufzeitverzeichnis des Nutzers belegt (HUM-492,
/// [`humanitl_sandbox::release_runtime_dirs`]).
async fn join_farewell(
    farewell: tokio::sync::oneshot::Receiver<tokio::task::JoinHandle<()>>,
    sandbox: SandboxService,
) {
    if let Ok(task) = farewell.await {
        let _ = task.await;
    }
    farewell_sandbox(sandbox).await;
    // Die Sandboxen sind beendet: Was der Daemon für sie unter dem
    // Laufzeitverzeichnis des Nutzers belegt, geht jetzt mit (HUM-492).
    humanitl_sandbox::release_runtime_dirs();
}

/// Wie lange der Abschied auf das Ende der Sandbox wartet, bevor der Daemon
/// ohne sie weitergeht (HUM-142).
///
/// [`SandboxService::shutdown`] ist selbst beschränkt — `SIGTERM`, nach
/// `KILL_GRACE` (5 s) `SIGKILL`, dann noch einmal `KILL_GRACE` auf das
/// Einsammeln, zusammen zehn Sekunden. Diese Frist liegt eine Sekunde darüber
/// und deckt nur den Fall, den es nicht geben sollte: ein Prozess, den auch
/// `SIGKILL` nicht aus dem Kernel holt. Der Daemon endet dann trotzdem, und
/// mit ihm stirbt wegen `--die-with-parent` alles, was noch an ihm hängt.
const SANDBOX_FAREWELL: Duration = Duration::from_secs(11);

/// Beendet die Sandbox dieser Sitzung, bevor der Daemon selbst geht.
///
/// Was es dazu gebraucht hat, steht im Protokoll: die Zeile des Dienstes mit
/// dem Weg (`sigterm`, `sigkill`) und, wenn `SIGTERM` nicht gereicht hat, ein
/// `SANDBOX_029` dazu. Ein Abschied, den niemand nennt, wäre wieder der Hänger
/// ohne Meldung, den dieses Issue behebt.
///
/// Wird zweimal gerufen: einmal mit dem Signal, parallel zum Ausklang des
/// Dienstes, und einmal danach für den Start, der beim Signal noch unterwegs
/// war. Der zweite Lauf findet im Normalfall nichts mehr und kostet nichts.
async fn farewell_sandbox(sandbox: SandboxService) {
    let ending = tokio::task::spawn_blocking(move || sandbox.shutdown());
    match tokio::time::timeout(SANDBOX_FAREWELL, ending).await {
        // Die Zeile zum Ende der Sandbox schreibt der Dienst selbst, und zwar
        // nur dann, wenn es eine gab.
        Ok(Ok(None)) => {}
        Ok(Ok(Some(diagnostic))) => {
            // Ob die Sandbox dabei geendet hat, steht in der Zeile des
            // Dienstes; diese hier behauptet es nicht, denn zu den Befunden
            // gehört auch der Prozess, den auch `SIGKILL` nicht beendet hat.
            tracing::warn!(
                code = diagnostic.code.as_str(),
                why = %diagnostic.why,
                "the farewell of the sandbox reports a finding"
            );
        }
        Ok(Err(error)) => tracing::warn!(%error, "the farewell of the sandbox did not finish"),
        Err(_) => {
            // Die obere Schranke von `shutdown` ist zehn Sekunden; wer hier
            // steht, hängt an einem Prozess, den auch `SIGKILL` nicht beendet
            // hat (D-Zustand). Der Daemon endet ohne ihn.
            tracing::warn!(
                deadline_secs = SANDBOX_FAREWELL.as_secs(),
                "the sandbox did not end within the deadline; the background service goes on without it"
            );
        }
    }
}

/// Öffnet das Audit-Log und startet den Sink der Sitzung (HUM-050).
///
/// Nach der Aufzeichnung: Die Anker liegen in derselben Datenbank, und deren
/// Schema bringt das Öffnen der Aufzeichnung auf den neuesten Stand. Vor dem
/// Proxy: Der Sink hört den Strom, bevor der erste Flow kommt. Ein Log, das
/// nicht geschrieben werden kann, beendet den Start wie eine Aufzeichnung, die
/// nicht aufzeichnen kann.
///
/// # Errors
///
/// Was [`open_audit`] meldet.
fn start_audit(
    xdg: &XdgPaths,
    config: &Config,
    queue: &HoldQueue,
    session: SessionId,
) -> Result<(AuditWriter, AuditSink, AuditService), Diagnostic> {
    let (audit, service) = open_audit(xdg, config, queue)?;
    let sink = AuditSink::start(
        audit.handle(),
        session,
        session_started(config),
        queue.subscribe(),
    );
    Ok((audit, sink, service))
}

/// Beendet das Audit-Log der Sitzung (HUM-050): `session.ended` mit den
/// Zahlen der Sitzung, dann `daemon.stopped` mit `reason` und der Anker
/// dahinter in Datei und Datenbank, alles auf der Platte.
///
/// Nach dem Proxy kommt kein Flow mehr; der Sink nimmt, was noch im Strom
/// liegt. Der Schreiber synchronisiert und schreibt in `SQLite`; das blockiert
/// und läuft deshalb neben der Laufzeit.
async fn stop_audit(sink: AuditSink, audit: AuditWriter, reason: &'static str) {
    let ended = sink.finish().await;
    tracing::info!(flows = ended.flows_total, "audit session ended");
    match tokio::task::spawn_blocking(move || audit.stop(reason)).await {
        Ok(Some(head)) => {
            tracing::info!(seq = head.seq, hash = %head.hash, reason, "audit log closed");
        }
        Ok(None) => {
            tracing::warn!(reason, "the audit writer had already ended");
        }
        Err(error) => {
            tracing::warn!(%error, "closing the audit log failed");
        }
    }
}

/// Das Ende ohne Signal (HUM-284): Es kommt, sobald sich der Dienst ohne
/// Sitzung verabschiedet hat ([`SandboxService::retired`]), auf
/// `SandboxRequest.retire_if_idle` von `postinst` oder der App, oder durch den
/// Wächter über ein ersetztes Programm (`replaced.rs`).
///
/// Den Wächter gibt es nur, wenn systemd den Socket übergeben hat: Ohne die
/// Socket-Unit startete nach dem Ende niemand das neue Programm. Die Zukunft
/// liegt auf dem Heap, weil sie in die des Dienstes eingeht und ihn sonst um
/// ihre ganze Größe wachsen ließe.
fn retirement(
    socket: &systemd::Socket,
    sandbox: &SandboxService,
) -> std::pin::Pin<Box<dyn Future<Output = &'static str> + Send>> {
    if matches!(socket, systemd::Socket::Activated(_)) {
        tokio::spawn(replaced::retire_when_replaced(
            sandbox.clone(),
            replaced::own_program_replaced,
            pace::current().of(replaced::POLL),
        ));
    }
    let sandbox = sandbox.clone();
    Box::pin(async move {
        sandbox.retired().await;
        tracing::info!(
            "no session holds this background service and it was asked to retire; ending"
        );
        replaced::REASON
    })
}

/// Das Warten auf das Signal, das den Dienst beendet, samt der Stelle, an der
/// danach sein Name steht; er wird der Grund in `daemon.stopped`.
///
/// `retire` ist der zweite Weg zum Ende ([`retirement`], HUM-284): Er endet
/// mit [`replaced::REASON`], wenn sich der Dienst ohne Sitzung verabschiedet
/// hat. Was zuerst kommt, beendet den Dienst; der Abschied danach ist
/// derselbe.
fn shutdown_with_reason(
    retire: Option<impl Future<Output = &'static str> + Send + 'static>,
) -> (
    impl Future<Output = ()> + Send + 'static,
    Arc<OnceLock<&'static str>>,
) {
    let reason = Arc::new(OnceLock::new());
    let signal = {
        let reason = Arc::clone(&reason);
        // Hier und nicht erst im `async`-Block: Die Handler stehen damit,
        // bevor der Daemon `READY=1` meldet (HUM-053).
        let waiting = shutdown_signal();
        async move {
            let ended = match retire {
                Some(retire) => tokio::select! {
                    signal = waiting => signal,
                    replaced = retire => replaced,
                },
                None => waiting.await,
            };
            let _ = reason.set(ended);
        }
    };
    (signal, reason)
}

/// Der Grund in `daemon.stopped`: das Signal, sonst was den Dienst beendet hat.
fn stop_reason_of<E>(result: &Result<(), E>, signal: &OnceLock<&'static str>) -> &'static str {
    match (result, signal.get()) {
        (Err(_), _) => "serve_failed",
        (Ok(()), Some(signal)) => signal,
        (Ok(()), None) => "shutdown",
    }
}

/// Öffnet das Audit-Log dieses Daemons und schreibt `daemon.started` (HUM-050).
///
/// Zurück kommen der Schreiber und der Dienst, der `Audit` beantwortet
/// (HUM-156): derselbe Schlüssel, dieselbe Datei, dieselbe Anker-Tabelle, und
/// vor jeder Antwort ist alles auf der Platte, was der Schreiber bekam.
///
/// Der Schlüssel ist bis HUM-048 eine Datei neben den Daten
/// (`AuditKey::load_or_create_file`), die Anker liegen in der Tabelle
/// `audit_anchors` der Aufzeichnung. Was das Öffnen zu melden hat, ohne den
/// Start aufzuhalten (eine abgerissene letzte Zeile, `AUDIT_002`, oder ein
/// Log, das vor einem Anker endet, `AUDIT_007`), steht im Protokoll und im
/// Ereignisstrom.
///
/// # Errors
///
/// `AUDIT_005` für einen unbrauchbaren Schlüssel, `AUDIT_004`, wenn ein
/// anderer Daemon das Log hält, `AUDIT_001`, wenn sein Ende nicht zu Schlüssel
/// oder Ankern passt, `AUDIT_006` und `RECORDER_00x`, wenn Datei oder Tabelle
/// nicht benutzbar sind.
fn open_audit(
    xdg: &XdgPaths,
    config: &Config,
    queue: &HoldQueue,
) -> Result<(AuditWriter, AuditService), Diagnostic> {
    let key = Arc::new(AuditKey::load_or_create_file(&xdg.audit_key_path())?);
    let db = xdg.db_path();
    let anchors: Vec<Anchor> = read_anchors(&db)?
        .into_iter()
        .map(|anchor| Anchor {
            seq: anchor.seq,
            hash: anchor.hash,
            ts: anchor.ts,
        })
        .collect();
    let store = AnchorStore::open(&db)?;
    let mirror: AnchorMirror = Box::new(move |anchor: &Anchor| {
        store.put(&AuditAnchor {
            seq: anchor.seq,
            hash: anchor.hash.clone(),
            ts: anchor.ts.clone(),
        })
    });
    let path = xdg.audit_path();
    let (writer, notes) = AuditWriter::open(
        &path,
        &key,
        WriterOptions {
            anchor_every: config.audit.anchor_every,
            fsync_every: config.audit.fsync_every,
            ..WriterOptions::default()
        },
        &anchors,
        Some(mirror),
    )?;
    for note in notes {
        tracing::warn!(code = %note.code, why = %note.why, "audit log");
        queue.publish(FlowEvent::Diagnostic {
            flow_id: None,
            at: SystemTime::now(),
            diagnostic: Box::new(note),
        });
    }
    writer.handle().record(
        None,
        RecordKind::DaemonStarted(DaemonStarted {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            proto_version: format!(
                "{}.{}",
                humanitl_ipc::PROTO_MAJOR,
                humanitl_ipc::PROTO_MINOR
            ),
            key_origin: key.origin(),
        }),
    );
    tracing::info!(
        path = %path.display(),
        key = %xdg.audit_key_path().display(),
        key_created = key.was_created(),
        resumed_at = writer.resumed().seq,
        anchor_every = config.audit.anchor_every,
        "audit log open"
    );
    let service = AuditService::new(path, db, key).with_writer(writer.handle());
    Ok((writer, service))
}

/// Das Projektverzeichnis dieser Sitzung: `sandbox.work_dir` oder das
/// Arbeitsverzeichnis des Starts.
fn work_dir_of(config: &Config) -> PathBuf {
    config
        .sandbox
        .work_dir
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// `session.started`: was beim Start der Sitzung feststeht (HUM-050).
///
/// Das Arbeitsverzeichnis nur als Prüfsumme seines kanonischen Pfads: Der Pfad
/// nennt Nutzer- und Projektnamen. Backend und Kommandozeile der Sandbox
/// stehen beim Start der Sitzung noch nicht fest — eine Sandbox startet
/// später in derselben Sitzung, mit dem Plan, den der `Start`-Aufruf mitbringt
/// (HUM-040, HUM-067) — und bleiben deshalb leer, statt einen Plan zu nennen,
/// der vielleicht nie läuft.
fn session_started(config: &Config) -> SessionStarted {
    let work_dir = work_dir_of(config);
    let canonical = fs::canonicalize(&work_dir).unwrap_or(work_dir);
    SessionStarted {
        profile: config.sandbox.profile.clone(),
        agent: config.agent.adapter.clone(),
        work_dir_hash: sha256_hex(canonical.as_os_str().as_bytes()),
        work_mode: match config.sandbox.work_mode {
            WorkMode::Ro => "ro",
            WorkMode::Rw => "rw",
        }
        .to_owned(),
        llm_endpoint_host: config
            .llm
            .endpoint
            .as_ref()
            .and_then(|endpoint| endpoint.host_str())
            .map(str::to_owned),
        sandbox_backend: None,
        argv_hash: None,
    }
}

/// Die laufenden Nebenaufgaben von Aufzeichnung und Audit-Log.
///
/// Drei, und alle enden mit dem Daemon: die Ströme der Befunde der beiden
/// Schreib-Threads und der tägliche Aufräumlauf von Aufzeichnung und
/// Audit-Kette.
struct Watchers {
    diagnostics: tokio::task::JoinHandle<()>,
    audit: tokio::task::JoinHandle<()>,
    purge: tokio::task::JoinHandle<()>,
}

impl Watchers {
    /// Startet alle drei Aufgaben. `audit.retention_days` und die
    /// Anker-Tabelle der Aufzeichnung gehen an den täglichen Lauf (HUM-157),
    /// der im Takt des Dienstes läuft ([`pace::current`], GitHub #206).
    fn start(
        recorder: &Recorder,
        queue: &Arc<HoldQueue>,
        audit: &AuditWriter,
        xdg: &XdgPaths,
        config: &Config,
    ) -> Self {
        Self {
            diagnostics: tokio::spawn({
                let replay = recorder.clone();
                report_diagnostics(
                    "recorder",
                    recorder.diagnostics(),
                    Arc::clone(queue),
                    move || replay.outage(),
                )
            }),
            audit: tokio::spawn(report_diagnostics(
                "audit",
                audit.diagnostics(),
                Arc::clone(queue),
                Vec::new,
            )),
            purge: tokio::spawn(purge_daily(
                recorder.clone(),
                audit.handle(),
                AuditRetention::new(
                    config.audit.retention_days,
                    config.audit.max_bytes,
                    xdg.db_path(),
                ),
                pace::current().of(humanitl_recorder::RETENTION_INTERVAL),
            )),
        }
    }

    /// Beendet alle drei Aufgaben.
    fn stop(self) {
        self.diagnostics.abort();
        self.audit.abort();
        self.purge.abort();
    }
}

/// Hängt die Befunde eines Schreib-Threads in den Ereignisstrom: der
/// Aufzeichnung oder des Audit-Logs, genannt in `source`.
///
/// Ein Schreibfehler ist keine Zeile im Protokoll, die niemand liest: Er
/// gehört dorthin, wo der Mensch die Flows sieht, denn er heißt, dass die
/// History oder das Audit-Log eine Lücke hat (`backlog/sprint-2.md` HUM-026,
/// `backlog/CONVENTIONS.md` 4.13). Er gehört zu keinem Flow — der Schreiber
/// meldet den Zustand seines Threads, nicht den einer Anfrage —, also trägt
/// das Ereignis `flow_id: None`.
///
/// `replay` nennt die Befunde, die noch gelten (bei der Aufzeichnung die
/// laufende Störung, `Recorder::outage`). Liest die Brücke zu langsam und
/// verliert Befunde, stellt sie diese danach erneut in den Strom: Der Befund,
/// mit dem eine Störung beginnt, kommt nur einmal, und ginge er verloren,
/// bliebe jeder Client grün, während nichts aufgezeichnet wird (HUM-250,
/// Review).
async fn report_diagnostics(
    source: &'static str,
    mut diagnostics: tokio::sync::broadcast::Receiver<Diagnostic>,
    queue: Arc<HoldQueue>,
    replay: impl Fn() -> Vec<(SystemTime, Diagnostic)> + Send + 'static,
) {
    loop {
        match diagnostics.recv().await {
            Ok(diagnostic) => {
                log_diagnostic(source, &diagnostic);
                queue.publish(FlowEvent::Diagnostic {
                    flow_id: None,
                    at: SystemTime::now(),
                    diagnostic: Box::new(diagnostic),
                });
            }
            // Zu langsam mitgelesen: Die verlorenen Befunde stehen im
            // Protokoll, und der Strom läuft weiter, mit dem, was noch gilt.
            Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                tracing::warn!(dropped = n, "{source} diagnostics were dropped");
                for (at, diagnostic) in replay() {
                    queue.publish(FlowEvent::Diagnostic {
                        flow_id: None,
                        at,
                        diagnostic: Box::new(diagnostic),
                    });
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        }
    }
}

/// Die Anschlüsse des Sandbox-Dienstes eines Daemons mit Proxy.
fn sandbox_ports(
    queue: &Arc<HoldQueue>,
    rules: &Arc<RulesStore>,
    settings: &Arc<SessionSettings>,
    recorder: &Recorder,
    audit: &AuditHandle,
    session: SessionId,
) -> SandboxPorts {
    SandboxPorts::none()
        .with_rules(Arc::clone(rules))
        .with_settings(Arc::clone(settings))
        // Der Hinweis im Terminal kommt aus dem Ereignisstrom, den ohnehin
        // alle lesen, und nicht aus einem Kanal vom Proxy zum Terminal
        // (HUM-042, ARCHITECTURE 1.2).
        .with_notices(HeldNotices::new(
            Arc::clone(queue),
            Arc::clone(queue.registry()),
        ))
        // Was ein Lauf im Projektverzeichnis hinterlässt, bleibt in derselben
        // Aufzeichnung liegen wie die Flows; ohne sie gäbe es die
        // Zusammenfassung nur als Ereignis, und `humanitl sessions summary`
        // fände nichts (HUM-043).
        .with_recorder(recorder.clone())
        // Was das Sandbox-Backend während der Sitzung meldet, geht ins
        // Audit-Log und in denselben Strom (HUM-477).
        .with_sandbox_notices(sandbox_notices(queue, audit.clone(), session))
}

/// Der Kanal vom Sandbox-Backend ins Audit-Log und in den Ereignisstrom
/// (HUM-477).
///
/// **Ins Audit-Log direkt, nicht über den Strom.** Der Rundfunk des Stroms
/// ist begrenzt: Bleibt der Sink des Audit-Logs hinter einem Schwall von
/// Flows zurück, verliert er Ereignisse (`Lagged`). Für einen Flow ist das
/// die dokumentierte Grenze; der Vermerk der Tür aber kommt je Start nur
/// einmal, und verloren wäre er für immer. Jede Meldung geht deshalb zuerst
/// über die Warteschlange des Schreibers ([`AuditHandle::record`]) ins Log
/// und erst danach als `FlowEvent::Sandbox` in den Strom, für jeden anderen
/// Zuhörer; der Sink des Audit-Logs liest sie dort nicht ein zweites Mal. Die
/// Warteschlange ist begrenzt (HUM-556): Ist sie voll, wartet die Meldung auf
/// Platz, statt verloren zu gehen. Das Backend ruft den Kanal auch von seinen
/// eigenen Fäden; gewartet wird nur, solange die Platte hinter einem Schwall
/// zurückliegt.
fn sandbox_notices(
    queue: &Arc<HoldQueue>,
    audit: AuditHandle,
    session: SessionId,
) -> SandboxNoticeSink {
    let queue = Arc::clone(queue);
    SandboxNoticeSink::announcing(move |event| {
        if let FlowEvent::Sandbox { notice, .. } = &event {
            audit.record(Some(session), audit_sink::sandbox_record(notice));
        }
        queue.publish(event);
    })
}

/// Schreibt einen Befund eines Schreib-Threads ins Protokoll, auf der Stufe
/// seiner Schwere: `RECORDER_005` ist eine gute Nachricht und kein Fehler.
fn log_diagnostic(source: &'static str, diagnostic: &Diagnostic) {
    let code = diagnostic.code.as_str();
    match diagnostic.severity {
        Severity::Info => tracing::info!(code, why = %diagnostic.why, "{source}"),
        Severity::Warning => tracing::warn!(code, why = %diagnostic.why, "{source}"),
        Severity::Error | Severity::Blocking => {
            tracing::error!(code, why = %diagnostic.why, "{source}");
        }
    }
}

/// Der Weg einer Meldung des Sandbox-Backends ins Audit-Log (HUM-477): über
/// den Kanal, den `sandbox_ports` dem Sandbox-Dienst gibt, an der
/// Halte-Warteschlange vorbei direkt zum Schreiber.
///
/// Das Backend ist eine Attrappe, die sich an der Tür verhält wie die
/// Kernel-Stufe: Jede Verbindung über der Grenze geht zu, gemeldet wird nur
/// die erste. Dass die Kernel-Stufe selbst so meldet, prüft
/// `the_connection_above_the_cap_is_closed_and_the_others_keep_working` im
/// Sandbox-Crate.
#[cfg(test)]
mod sandbox_notice_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::sync::{Arc, OnceLock};

    use humanitl_audit::kinds::SessionStarted;
    use humanitl_audit::{AuditKey, AuditRecord, KeyOrigin};
    use humanitl_audit_log::{AuditWriter, WriterOptions};
    use humanitl_config::{Config, Limits};
    use humanitl_core::{
        CheckedGuarantee, FlowEvent, InterceptPause, SandboxNotice, SandboxNoticeSink, SessionId,
    };
    use humanitl_recorder::{Recorder, RecorderSettings};

    use super::{AuditSink, FlowRegistry, HoldQueue, RulesStore, sandbox_ports, session_settings};

    /// Die Tür einer Sitzung, so wie das Backend sie hält.
    struct FakeDoor {
        cap: u32,
        open: u32,
        noted: OnceLock<()>,
        notices: SandboxNoticeSink,
    }

    impl FakeDoor {
        fn connect(&mut self) {
            if self.open < self.cap {
                self.open += 1;
            } else if self.noted.set(()).is_ok() {
                self.notices
                    .report(SandboxNotice::DoorCapped { cap: self.cap });
            }
        }
    }

    fn open_log(dir: &std::path::Path) -> AuditWriter {
        let key = AuditKey::from_bytes([7; 32], KeyOrigin::File);
        let (writer, _) = AuditWriter::open(
            &dir.join("audit.jsonl"),
            &key,
            WriterOptions::default(),
            &[],
            None,
        )
        .unwrap();
        writer
    }

    fn started() -> SessionStarted {
        SessionStarted {
            profile: "default".to_owned(),
            agent: "opencode".to_owned(),
            work_dir_hash: "0".repeat(64),
            work_mode: "rw".to_owned(),
            llm_endpoint_host: None,
            sandbox_backend: None,
            argv_hash: None,
        }
    }

    /// Alles, was im Log steht, als Text und als Records.
    fn records_of(writer: AuditWriter) -> (String, Vec<AuditRecord>) {
        writer.handle().sync().unwrap();
        let text = std::fs::read_to_string(writer.path()).unwrap();
        drop(writer);
        let records = text
            .lines()
            .map(|line| AuditRecord::from_line(line.as_bytes()).unwrap())
            .collect();
        (text, records)
    }

    /// Der Sink des Audit-Logs hängt hinter dem Strom zurück: Nach dem
    /// Vermerk der Tür kommen mehr Ereignisse, als der Rundfunk hält, bevor
    /// er das erste liest. Der Vermerk steht trotzdem genau einmal im Log.
    #[tokio::test]
    async fn a_session_whose_guest_exceeds_the_cap_has_exactly_one_audit_entry() {
        let dir = tempfile::tempdir().unwrap();
        let writer = open_log(dir.path());
        let limits = Limits {
            event_buffer: 8,
            ..Limits::default()
        };
        let queue = Arc::new(HoldQueue::with_registry(
            &limits,
            Arc::new(FlowRegistry::new(&limits)),
        ));
        let session = SessionId::new();
        let sink = AuditSink::start(writer.handle(), session, started(), queue.subscribe());
        let mut stream = queue.subscribe();
        // Dieselben Anschlüsse, die `run` dem Sandbox-Dienst gibt.
        let recorder = Recorder::open(
            &dir.path().join("humanitl.db"),
            &dir.path().join("blobs"),
            RecorderSettings::default(),
        )
        .unwrap();
        let ports = sandbox_ports(
            &queue,
            &Arc::new(RulesStore::in_memory(session)),
            &session_settings(&Config::default(), &Arc::new(InterceptPause::new())),
            &recorder,
            &writer.handle(),
            session,
        );
        let notices = ports.sandbox_notices.expect("the daemon wires the channel");

        let mut door = FakeDoor {
            cap: 64,
            open: 0,
            noted: OnceLock::new(),
            notices: notices.clone(),
        };
        // Der Gast öffnet 64 Verbindungen und dann drei weitere.
        for _ in 0..67 {
            door.connect();
        }
        // Ein Schwall danach, länger als der Rundfunk: Der Sink, der noch
        // nichts gelesen hat, verliert den Vermerk im Strom.
        for n in 0..32 {
            queue.publish(FlowEvent::Lagged { n });
        }
        notices.report(SandboxNotice::IsolationChecked {
            results: vec![
                CheckedGuarantee {
                    check: "no_network_interface".to_owned(),
                    passed: true,
                },
                CheckedGuarantee {
                    check: "single_socket".to_owned(),
                    passed: true,
                },
            ],
        });
        // Im Strom steht die Meldung auch, für jeden anderen Zuhörer.
        // Dieser Zuhörer ist ebenso zurückgefallen; er sieht den Vermerk der
        // Tür nicht mehr, nur die Meldung nach dem Schwall.
        let mut in_stream = 0;
        loop {
            match stream.try_recv() {
                Ok(FlowEvent::Sandbox { .. }) => in_stream += 1,
                Ok(_) | Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {}
                Err(_) => break,
            }
        }
        assert_eq!(in_stream, 1, "the isolation notice after the burst");

        let _ = sink.finish().await;
        let (text, records) = records_of(writer);

        let capped: Vec<&AuditRecord> = records
            .iter()
            .filter(|record| record.body.kind == "sandbox.door_capped")
            .collect();
        assert_eq!(capped.len(), 1, "{text}");
        assert_eq!(capped[0].body.session, session.to_string());
        assert_eq!(capped[0].body.data["cap"], 64);

        let checked: Vec<&AuditRecord> = records
            .iter()
            .filter(|record| record.body.kind == "isolation.check")
            .collect();
        assert_eq!(checked.len(), 1, "{text}");
        assert_eq!(checked[0].body.session, session.to_string());
        assert_eq!(checked[0].body.data["results"][1]["check"], "single_socket");
        assert_eq!(checked[0].body.data["results"][1]["passed"], true);
    }
}

/// Die Prüfung von [`report_diagnostics`] mit einer Aufzeichnung, deren
/// Schreiber scheitert (HUM-250).
///
/// Ein eigenes Modul neben der Funktion, aus demselben Grund wie
/// `retention_record_tests`.
#[cfg(test)]
mod recorder_outage_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    use humanitl_config::Limits;
    use humanitl_core::{
        Authority, FlowEvent, FlowId, HostName, HttpRequest, Method, Scheme, SessionId,
    };
    use humanitl_recorder::{Recorder, RecorderSettings, SessionMeta};

    use super::{FlowRegistry, HoldQueue, report_diagnostics};

    fn received(host: &str) -> FlowEvent {
        FlowEvent::Received {
            flow_id: FlowId::new(),
            at: SystemTime::now(),
            request: Box::new(HttpRequest::new(
                Method::GET,
                Scheme::Https,
                Authority::with_scheme(HostName::Dns(host.to_owned()), Scheme::Https),
                "/x",
            )),
        }
    }

    /// Die Codes der Befunde, die bis jetzt im Strom stehen. Wartet kurz,
    /// damit die Brücke alles weitergereicht hat, was der Schreiber meldete.
    async fn diagnostics_on(
        stream: &mut tokio::sync::broadcast::Receiver<FlowEvent>,
    ) -> Vec<String> {
        let mut codes = Vec::new();
        while let Ok(Ok(event)) =
            tokio::time::timeout(Duration::from_millis(300), stream.recv()).await
        {
            if let FlowEvent::Diagnostic {
                flow_id: None,
                diagnostic,
                ..
            } = event
            {
                codes.push(diagnostic.code.as_str().to_owned());
            }
        }
        codes
    }

    /// Dreimal scheitert der Schreiber, in drei Transaktionen: Auf dem Strom
    /// steht genau ein `RECORDER_003`. Danach schreibt er wieder, und genau
    /// ein `RECORDER_005` sagt das.
    #[tokio::test]
    async fn a_failing_writer_shows_once_on_the_stream_and_its_recovery_too() {
        let dir = tempfile::tempdir().unwrap();
        let recorder = Recorder::open(
            &dir.path().join("humanitl.db"),
            &dir.path().join("blobs"),
            RecorderSettings::default(),
        )
        .unwrap();
        let limits = Limits::default();
        let queue = Arc::new(HoldQueue::with_registry(
            &limits,
            Arc::new(FlowRegistry::new(&limits)),
        ));
        let mut stream = queue.subscribe();
        let bridge = tokio::spawn({
            let replay = recorder.clone();
            report_diagnostics(
                "recorder",
                recorder.diagnostics(),
                Arc::clone(&queue),
                move || replay.outage(),
            )
        });

        // Ohne Sitzung scheitert jede Zeile in `flows`.
        for host in ["a.example", "b.example", "c.example"] {
            recorder.apply(&received(host));
            recorder.flush().await;
        }
        assert_eq!(diagnostics_on(&mut stream).await, ["RECORDER_003"]);

        recorder.start_session(&SessionMeta {
            id: SessionId::new(),
            started_at: SystemTime::now(),
            sandbox_profile: "default".to_owned(),
            llm_endpoint: None,
            work_dir: "/work".to_owned(),
            agent: "opencode".to_owned(),
        });
        recorder.apply(&received("d.example"));
        recorder.flush().await;
        recorder.apply(&received("e.example"));
        recorder.flush().await;
        assert_eq!(diagnostics_on(&mut stream).await, ["RECORDER_005"]);

        bridge.abort();
    }

    /// Verliert die Brücke Befunde, weil sie zu langsam liest, stellt sie
    /// danach die laufende Störung erneut in den Strom (HUM-250, Review).
    #[tokio::test]
    async fn a_lagging_bridge_repeats_the_running_outage() {
        use humanitl_core::diagnostics::codes::{RECORDER_003, RECORDER_004};
        use humanitl_core::{Diagnostic, Severity};

        let limits = Limits::default();
        let queue = Arc::new(HoldQueue::with_registry(
            &limits,
            Arc::new(FlowRegistry::new(&limits)),
        ));
        let mut stream = queue.subscribe();
        let (tx, rx) = tokio::sync::broadcast::channel(2);
        // Fünf Befunde in einen Kanal für zwei, bevor die Brücke liest: Sie
        // beginnt mit einem Überlauf, und der Befund der Störung ist darunter.
        tx.send(
            Diagnostic::builder(RECORDER_003, Severity::Error)
                .why("disk full".to_owned())
                .build(),
        )
        .unwrap();
        for _ in 0..4 {
            tx.send(
                Diagnostic::builder(RECORDER_004, Severity::Error)
                    .why("blob".to_owned())
                    .build(),
            )
            .unwrap();
        }
        let outage = Diagnostic::builder(RECORDER_003, Severity::Error)
            .why("disk full".to_owned())
            .build();
        let bridge = tokio::spawn(report_diagnostics(
            "recorder",
            rx,
            Arc::clone(&queue),
            move || vec![(SystemTime::now(), outage.clone())],
        ));
        let codes = diagnostics_on(&mut stream).await;
        assert!(codes.contains(&"RECORDER_003".to_owned()), "{codes:?}");
        drop(tx);
        bridge.abort();
    }
}

/// Räumt die Aufzeichnung auf: einmal beim Start, danach täglich.
///
/// Jeder Lauf erhebt zugleich die Statistiken des Abfrageplaners neu
/// (`backlog/CONVENTIONS.md` 4.14). Ein Fehler beendet die Aufgabe nicht: Am
/// nächsten Tag wird es wieder versucht, und der Befund steht schon im Strom.
///
/// Danach kommt die Audit-Kette an die Reihe (`audit.retention_days`,
/// HUM-157, und `audit.max_bytes`, HUM-194): nach der Aufzeichnung, damit
/// deren `recorder.retention_applied` schon in der Kette steht, wenn sie
/// geprüft und gekürzt wird. Befunde des
/// Schreib-Threads (eine Kette, die nicht hält, `AUDIT_001`; Lesen und
/// Schreiben, `AUDIT_006`) legt er selbst in den Strom; ein Fehler beim Lesen
/// der Anker steht nur im Protokoll, und am nächsten Tag wird es wieder
/// versucht.
///
/// `every` ist der Tag, im Betrieb [`humanitl_recorder::RETENTION_INTERVAL`];
/// ein Testbau verkürzt ihn (`pace.rs`, GitHub #206).
async fn purge_daily(
    recorder: Recorder,
    audit: AuditHandle,
    audit_retention: AuditRetention,
    every: Duration,
) {
    let mut every_day = tokio::time::interval(every);
    loop {
        // Der erste Tick kommt sofort; das ist der Lauf beim Start.
        every_day.tick().await;
        pace::fired("purge");
        match purge_once(&recorder, &audit, SystemTime::now()).await {
            Ok(None) => tracing::debug!("retention is off, nothing is purged"),
            Ok(Some(report)) => tracing::info!(
                flows = report.flows,
                messages = report.messages,
                findings = report.findings,
                sessions = report.sessions,
                blobs = report.blobs,
                "recording purged"
            ),
            Err(error) => tracing::warn!(why = %error, "the recording could not be purged"),
        }
        let (handle, retention) = (audit.clone(), audit_retention.clone());
        let now = SystemTime::now();
        match tokio::task::spawn_blocking(move || retention.run_once(&handle, now)).await {
            Ok(Ok(None)) => tracing::debug!("the tamper-evident log keeps every record"),
            Ok(Ok(Some(outcome))) => {
                if let Some(report) = &outcome.cut {
                    tracing::info!(
                        through_seq = report.through_seq,
                        records = report.records,
                        bytes = report.bytes,
                        size = outcome.size,
                        "tamper-evident log pruned"
                    );
                } else {
                    tracing::debug!(size = outcome.size, "nothing to prune");
                }
                // Der neueste Record geht nie (HUM-194); passt er samt Beleg
                // nicht unter die Grenze, bleibt das Log darüber, mit Schnitt
                // oder ohne.
                let max_bytes = audit_retention.max_bytes();
                if outcome.over(max_bytes) {
                    tracing::warn!(
                        size = outcome.size,
                        max_bytes,
                        "the audit log stays above audit.max_bytes: its newest record does not \
                         fit below the cap together with the record of the cut"
                    );
                }
            }
            Ok(Err(diagnostic)) => tracing::warn!(
                code = diagnostic.code.as_str(),
                why = %diagnostic.why,
                "the tamper-evident log was not pruned"
            ),
            Err(error) => tracing::warn!(%error, "the audit retention run failed"),
        }
    }
}

/// Ein Aufräumlauf der Aufzeichnung und sein Record im Audit-Log (HUM-051).
///
/// Jeder Lauf, der eine Grenze hat, hinterlässt `recorder.retention_applied`
/// mit der Zahl der gelöschten Flows und Blobs und der Grenze selbst, auch
/// wenn nichts zu löschen war: Die dokumentierte Löschung ist auch der Beleg,
/// dass gelöscht **worden wäre** — ein Lauf ohne Record sähe von außen aus wie
/// ein Lauf, der gar nicht stattfand. Bei `recorder.retention_days = 0` gibt
/// es keine Grenze und keinen Lauf, also auch keinen Record.
///
/// Die Aufzeichnung kennt die Audit-Crate nicht (`backlog/CONVENTIONS.md`
/// 3.1); deshalb schreibt der Daemon den Record, der beide kennt.
///
/// # Errors
///
/// Der Fehler der Aufzeichnung. Dann steht kein Record im Log, denn es wurde
/// nichts gelöscht.
async fn purge_once(
    recorder: &Recorder,
    audit: &AuditHandle,
    now: SystemTime,
) -> Result<Option<PurgeReport>, RecorderError> {
    let Some(horizon) = Retention::from_days(recorder.settings().retention_days).horizon(now)
    else {
        return Ok(None);
    };
    let report = recorder.purge_before(horizon).await?;
    audit.record(
        None,
        RecordKind::RetentionApplied(RetentionApplied::new(report.flows, report.blobs, horizon)),
    );
    Ok(Some(report))
}

/// Die Prüfung von [`purge_once`]: Neben dem Aufräumlauf steht sein Record.
///
/// Ein eigenes Modul neben der Funktion und nicht am Ende von `tests`: Das
/// Ende jener Datei ist die Stelle, an die jedes Issue anhängt.
#[cfg(test)]
mod retention_record_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::time::{Duration, SystemTime};

    use humanitl_audit::{AuditKey, AuditRecord, KeyOrigin};
    use humanitl_audit_log::{AuditWriter, VerifyFile as _, WriterOptions};
    use humanitl_core::{
        Authority, FlowEvent, FlowId, HostName, HttpRequest, Method, Scheme, SessionId,
    };
    use humanitl_recorder::{Recorder, RecorderSettings, SessionMeta};

    use super::purge_once;

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    /// Eine Aufzeichnung mit einem Flow von vor [`age`], und ein Audit-Log.
    fn setup(
        retention_days: u32,
        age: Duration,
        now: SystemTime,
    ) -> (tempfile::TempDir, Recorder, AuditWriter) {
        let dir = tempfile::tempdir().unwrap();
        let recorder = Recorder::open(
            &dir.path().join("humanitl.db"),
            &dir.path().join("blobs"),
            RecorderSettings::new(64, 4_096, retention_days),
        )
        .unwrap();
        let session = SessionId::new();
        recorder.start_session(&SessionMeta {
            id: session,
            started_at: now,
            sandbox_profile: "default".to_owned(),
            llm_endpoint: None,
            work_dir: "/work".to_owned(),
            agent: "opencode".to_owned(),
        });
        recorder.apply(&FlowEvent::Received {
            flow_id: FlowId::new(),
            at: now - age,
            request: Box::new(HttpRequest::new(
                Method::GET,
                Scheme::Https,
                Authority::with_scheme(HostName::Dns("old.example".to_owned()), Scheme::Https),
                "/x",
            )),
        });
        let key = AuditKey::from_bytes([7; 32], KeyOrigin::File);
        let (writer, _) = AuditWriter::open(
            &dir.path().join("audit.jsonl"),
            &key,
            WriterOptions::default(),
            &[],
            None,
        )
        .unwrap();
        (dir, recorder, writer)
    }

    /// Die Records der Art `recorder.retention_applied`.
    fn retention_records(writer: AuditWriter) -> Vec<AuditRecord> {
        writer.handle().sync().unwrap();
        let text = std::fs::read_to_string(writer.path()).unwrap();
        drop(writer);
        text.lines()
            .map(|line| AuditRecord::from_line(line.as_bytes()).unwrap())
            .filter(|record| record.body.kind == "recorder.retention_applied")
            .collect()
    }

    #[tokio::test]
    async fn a_retention_run_writes_retention_applied() {
        let now = SystemTime::now();
        let (_dir, recorder, writer) = setup(180, 200 * DAY, now);
        recorder.flush().await;

        let report = purge_once(&recorder, &writer.handle(), now)
            .await
            .unwrap()
            .expect("180 days is a horizon");
        assert_eq!(report.flows, 1, "the flow from 200 days ago went");

        let records = retention_records(writer);
        assert_eq!(records.len(), 1, "one run, one record");
        let data = &records[0].body.data;
        assert_eq!(data["deleted_flows"], 1);
        assert_eq!(data["deleted_blobs"], 0);
        let cutoff =
            humanitl_audit::format_ts(humanitl_core::time::from_system_time(now - 180 * DAY));
        assert_eq!(data["cutoff"], cutoff.as_str(), "the horizon of the run");
        assert_eq!(records[0].body.session, humanitl_audit::NO_SESSION);
    }

    #[tokio::test]
    async fn a_retention_run_keeps_the_audit_log_and_its_chain() {
        // Das Kriterium „Audit-Records bleiben" am Log selbst gemessen, nicht
        // nur an `audit_anchors`: Was vor dem Lauf im Log stand, steht danach
        // Byte für Byte noch da, der Record des Laufs hängt dahinter, und die
        // Kette prüft sich mit Schlüssel grün.
        let now = SystemTime::now();
        let (_dir, recorder, writer) = setup(180, 200 * DAY, now);
        recorder.flush().await;
        writer.handle().record(
            None,
            humanitl_audit::RecordKind::DaemonStopped(humanitl_audit::kinds::DaemonStopped {
                reason: "earlier record".to_owned(),
            }),
        );
        writer.handle().sync().unwrap();
        let path = writer.path().to_path_buf();
        let before = std::fs::read(&path).unwrap();
        assert!(!before.is_empty(), "the log holds the earlier record");

        let report = purge_once(&recorder, &writer.handle(), now)
            .await
            .unwrap()
            .expect("180 days is a horizon");
        assert_eq!(report.flows, 1, "the old flow did go");
        writer.handle().sync().unwrap();
        let after = std::fs::read(&path).unwrap();
        drop(writer);

        assert!(
            after.starts_with(&before),
            "the retention pass leaves every earlier byte of the audit log as it was"
        );
        let appended = std::str::from_utf8(&after[before.len()..]).unwrap();
        let lines: Vec<&str> = appended.lines().collect();
        assert_eq!(lines.len(), 1, "exactly the record of the run is appended");
        let record = AuditRecord::from_line(lines[0].as_bytes()).unwrap();
        assert_eq!(record.body.kind, "recorder.retention_applied");

        let report = humanitl_audit::AuditVerifier::verify(&path, Some(&[7; 32]), &[]).unwrap();
        assert!(report.is_ok(), "the chain still holds: {report:?}");
        assert_eq!(report.records, 2);
    }

    #[tokio::test]
    async fn no_horizon_no_run_no_record() {
        let now = SystemTime::now();
        let (_dir, recorder, writer) = setup(0, 3_650 * DAY, now);
        recorder.flush().await;

        assert!(
            purge_once(&recorder, &writer.handle(), now)
                .await
                .unwrap()
                .is_none(),
            "0 days means never"
        );
        assert!(
            retention_records(writer).is_empty(),
            "a run that did not happen leaves no record"
        );
    }
}

/// Öffnet die Aufzeichnung dieses Daemons.
///
/// Die Grenzen kommen aus der Konfiguration; `humanitl-recorder` kennt
/// `humanitl-config` nicht und bekommt sie deshalb als Werte
/// (`backlog/CONVENTIONS.md` 4.14).
///
/// # Errors
///
/// `RECORDER_001` oder `RECORDER_004`, wenn Datenbank oder Blob-Speicher nicht
/// benutzbar sind. Das beendet den Start: Ein Daemon, der nicht aufzeichnen
/// kann, ließe den Menschen entscheiden, ohne dass die Entscheidung irgendwo
/// nachlesbar wäre (ADR-008).
fn open_recorder(xdg: &XdgPaths, config: &Config) -> Result<Recorder, Diagnostic> {
    let db = xdg.db_path();
    let blobs = xdg.blobs_dir();
    let recorder = Recorder::open(
        &db,
        &blobs,
        RecorderSettings::new(
            config.recorder.inline_max_bytes,
            config.limits.recorder_max_body_bytes,
            config.recorder.retention_days,
        ),
    )?;
    tracing::info!(
        db = %db.display(),
        blobs = %blobs.display(),
        inline_max_bytes = config.recorder.inline_max_bytes,
        max_body_bytes = config.limits.recorder_max_body_bytes,
        retention_days = config.recorder.retention_days,
        "recording open"
    );
    Ok(recorder)
}

/// Die Kopfdaten dieser Sitzung, wie sie in der Aufzeichnung stehen.
fn session_meta(session: SessionId, config: &Config) -> SessionMeta {
    SessionMeta {
        id: session,
        started_at: SystemTime::now(),
        sandbox_profile: config.sandbox.profile.clone(),
        llm_endpoint: config.llm.endpoint.as_ref().map(ToString::to_string),
        // Kein Ordner, bevor ein Start ihn nennt (HUM-532): Das
        // Arbeitsverzeichnis des Daemons ist nie ein Projekt. Der erste
        // Start trägt Ordner, Agent und Projekt der Sitzung ein.
        work_dir: String::new(),
        agent: config.agent.adapter.clone(),
    }
}

/// Wo der gebündelte Domain-Katalog zur Laufzeit liegt.
///
/// Gesucht wird in dieser Reihenfolge, und genommen wird das erste
/// Verzeichnis, in dem `domains.yaml` steht:
///
/// 1. `$XDG_DATA_HOME/humanitl/catalog` — die Kopie des Nutzers. Sie steht
///    vorn, damit ein Nutzer den Katalog ergänzen kann, ohne das Paket
///    anzufassen (eigene Einträge sind M7).
/// 2. `/usr/share/humanitl/catalog` — die Naht für das `.deb`. Der Pfad steht
///    hier fest und nicht in der Konfiguration: Er gehört zum Paket, nicht zur
///    Einstellung.
/// 3. `<Verzeichnis des Binaries>/../share/humanitl/catalog` — dieselbe
///    Installation, an einen anderen Ort entpackt.
/// 4. Der Katalog im Arbeitsbaum, über [`REPO_CATALOG`] zur Bauzeit bekannt.
///    Nur so finden Entwicklerlauf und `tests/e2e` ihn ohne Installation.
///
/// Findet sich keiner, gilt der Paketpfad, und [`Catalog::load_or_empty`]
/// meldet ihn im Befund. Der Daemon läuft dann mit leerem Katalog weiter: Jede
/// Domain ist unbekannt, und das steht auch so in der Oberfläche.
fn catalog_dir(xdg: &XdgPaths) -> PathBuf {
    let exe = std::env::current_exe().ok();
    catalog_candidates(xdg, exe.as_deref())
        .iter()
        .find(|dir| dir.join(humanitl_catalog::DOMAINS_FILE).is_file())
        .cloned()
        .unwrap_or_else(|| PathBuf::from(PACKAGED_CATALOG))
}

/// Die Kandidaten für den Katalog in der Reihenfolge aus [`catalog_dir`];
/// `exe` ist der eigene Pfad des Daemons, wenn er sich lesen ließ.
fn catalog_candidates(xdg: &XdgPaths, exe: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = vec![
        xdg.data_dir().join("catalog"),
        PathBuf::from(PACKAGED_CATALOG),
    ];
    candidates.extend(exe.and_then(tree_catalog));
    candidates.push(PathBuf::from(REPO_CATALOG));
    candidates
}

/// Der Katalog im Baum über dem Binary: `<exe>/../../share/humanitl/catalog`.
///
/// Dieselbe Lage im Archiv, im `AppImage` und in der Kopie, die
/// `humanitl daemon install` daraus unter `~/.local/lib/humanitl/` anlegt
/// (`bin/humanitld` neben `share/`, HUM-165). Ändert sich eine Seite, muss die
/// andere mit.
fn tree_catalog(exe: &Path) -> Option<PathBuf> {
    exe.parent()
        .and_then(Path::parent)
        .map(|dir| dir.join("share/humanitl/catalog"))
}

/// Wohin das `.deb` den Katalog legt.
const PACKAGED_CATALOG: &str = "/usr/share/humanitl/catalog";

/// Der Katalog im Arbeitsbaum, für den Lauf ohne Installation.
const REPO_CATALOG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../catalog");

/// Lädt den Domain-Katalog und meldet, was fehlte.
///
/// Ein fehlender Katalog ist kein Grund, die Sitzung nicht zu starten
/// (`CATALOG_001`, `CATALOG_002` sind Warnungen). Er ist ein Grund, jede
/// Domain als unbekannt zu zeigen.
fn load_catalog(xdg: &XdgPaths) -> Catalog {
    let dir = catalog_dir(xdg);
    let (catalog, diagnostics) = Catalog::load_or_empty(&dir);
    for diagnostic in &diagnostics {
        tracing::warn!(
            code = %diagnostic.code,
            why = %diagnostic.why,
            dir = %dir.display(),
            "domain catalog"
        );
    }
    tracing::info!(
        dir = %dir.display(),
        entries = catalog.entries().len(),
        ranked_domains = catalog.ranked_domains(),
        "domain catalog loaded"
    );
    catalog
}

/// Lädt die Konfiguration und meldet, was das Laden überlebt hat.
///
/// Zurück kommt die ganze Auflösung und nicht nur die Konfiguration: Der
/// Sandbox-Dienst braucht die Profile, die gewirkt haben, um daraus die
/// mitgelieferte Gruppe des Regelspeichers zu bauen (`Profile::rules_document`,
/// Rang 4 nach `backlog/CONVENTIONS.md` 4.5), und den Grundstand, gegen den
/// jede Sitzung neu auflöst (HUM-067).
fn load_config(xdg: &XdgPaths) -> Result<humanitl_config::Resolved, Diagnostic> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let sources = humanitl_config::discover_with(xdg.env(), &cwd, None)?;
    let resolved = humanitl_config::load(&sources)?;
    for diagnostic in &resolved.diagnostics {
        tracing::warn!(
            code = %diagnostic.code,
            why = %diagnostic.why,
            "configuration"
        );
    }
    if let Some(diagnostic) = xdg.runtime_dir().diagnostic {
        tracing::info!(code = %diagnostic.code, why = %diagnostic.why, "runtime directory");
    }
    Ok(resolved)
}

/// Die Zeile, mit der der Start zu `resolver.overrides` Stellung nimmt.
///
/// Eine nicht leere Tabelle beantwortet Namen aus der Konfiguration, statt zu
/// fragen, und schickt den Verkehr an die Adresse, die dort steht. Das ist ein
/// Testhebel wie `resolver.test_ca`, und er bekommt dieselbe Stufe: `warn`,
/// damit wer sucht, warum ein Ziel erreicht oder nicht erreicht wird, die
/// Zeile neben dem Fehler findet, den sie erklärt (`backlog/CONVENTIONS.md`
/// 4.22, HUM-024).
///
/// Zurück kommt der Befund, damit der Test ihn ohne Protokoll lesen kann;
/// `None` heißt: die Tabelle ist leer, und es gibt nichts zu sagen.
fn announce_overrides(resolver: &ResolverConfig) -> Option<Diagnostic> {
    if resolver.overrides.is_empty() {
        return None;
    }
    // Die Namen selbst und nicht nur ihre Zahl: Wer die Zeile liest, sucht
    // meist einen bestimmten Namen und will wissen, ob dieser darunter ist.
    let hosts: Vec<&str> = resolver
        .overrides
        .keys()
        .map(std::string::String::as_str)
        .collect();
    let note = Diagnostic::builder(codes::CONFIG_016, Severity::Warning)
        .why(format!(
            "resolver.overrides answers {} name(s) from the configuration instead of asking the \
             name service: {}",
            hosts.len(),
            hosts.join(", ")
        ))
        // Der Wert, der alle festen Antworten entfernt, so, wie `config set`
        // eine Tabelle liest; ob sie gemeint sind, sagt der Satz (HUM-507).
        .maybe_fix(humanitl_config::value::change_setting(
            "resolver.overrides",
            "{}",
        ))
        .build();
    tracing::warn!(code = %note.code, why = %note.why, "name overrides");
    Some(note)
}

/// [`test_ca_roots`] und die Zeilen, mit denen der Start dazu Stellung nimmt.
///
/// Beides auf Stufe `warn` und nicht `info`: Wer im Journal sucht, warum ein
/// Ziel angenommen oder abgelehnt wird, soll die Zeile auf derselben Stufe
/// finden wie den Fehler, den sie erklärt. Die Zeile mit `roots` und dem Pfad
/// ist zusammen mit dem Flag in `/proc/<pid>/cmdline` das, woran ein Mensch
/// von außen sieht, dass dieser Daemon einer fremden Wurzel vertraut
/// (`docs/SECURITY.md` 5).
///
/// # Errors
///
/// Was [`test_ca_roots`] meldet.
fn announce_test_ca(allow: bool, config: &Config) -> Result<TestCa, Diagnostic> {
    let test_ca = test_ca_roots(allow, &config.resolver)?;
    if let Some(note) = test_ca.note.as_ref() {
        tracing::warn!(code = %note.code, why = %note.why, "test certificate authority");
    }
    if let Some(path) = config.resolver.test_ca.as_ref().filter(|_| allow) {
        tracing::warn!(
            roots = test_ca.roots.len(),
            path = %path.display(),
            "trusting an extra certificate authority for upstream connections (--allow-test-ca)"
        );
    }
    Ok(test_ca)
}

/// Was `--allow-test-ca` und `resolver.test_ca` zusammen ergeben.
///
/// Zwei Felder statt eines Ergebnisses mit zwei Bedeutungen: Die Wurzeln
/// gehen in den Verbindungsstapel, der Befund ins Protokoll. Ein Lauf ohne
/// beides hat eine leere Liste und keinen Befund — das ist der Normalfall und
/// darf nichts kosten.
#[derive(Debug, Default)]
struct TestCa {
    /// Die zusätzlichen Wurzeln für Verbindungen zum Ziel. Leer, außer Flag
    /// und Schlüssel stehen beide.
    roots: Vec<CertificateDer<'static>>,
    /// Was der Start dazu zu sagen hat, wenn nur eine Hälfte da ist.
    note: Option<Diagnostic>,
}

/// Liest `resolver.test_ca`, aber nur wenn `--allow-test-ca` gesetzt ist.
///
/// Diese Funktion ist die eine Stelle, an der Humanitl einer Wurzel vertraut,
/// die es sonst nicht kennt. Sie ist deshalb absichtlich stumpf: Der Schlüssel
/// allein bewirkt nichts, das Flag allein bewirkt nichts, und nur beide
/// zusammen liefern Wurzeln. Ein Projekt kann sich das Vertrauen damit nicht
/// selbst geben — die Kommandozeile gehört dem Menschen, der den Daemon
/// startet, die Konfiguration nicht (`docs/SECURITY.md` 5).
///
/// Die vier Fälle:
///
/// | Flag | `resolver.test_ca` | Ergebnis |
/// |---|---|---|
/// | aus | nicht gesetzt | leer, kein Befund |
/// | aus | gesetzt | leer, `CONFIG_011`: die Wurzel gilt nicht, Fix ist das Flag |
/// | an | nicht gesetzt | leer, `CONFIG_011`: das Flag bewirkt nichts, Fix ist der Schlüssel |
/// | an | gesetzt, absoluter Pfad, lesbares PEM | jede gelesene Wurzel, kein Befund |
/// | an | gesetzt, Pfad nicht absolut | `Err(CONFIG_012)`, ohne die Datei anzufassen |
///
/// # Errors
///
/// [`CONFIG_012`](humanitl_core::diagnostics::codes::CONFIG_012), wenn der Pfad
/// nicht absolut ist — dann entschiede das Arbeitsverzeichnis des Starts mit,
/// welche Datei gilt.
///
/// [`CONFIG_010`](humanitl_core::diagnostics::codes::CONFIG_010), wenn die
/// Datei mit Flag fehlt, unlesbar ist oder kein Zertifikat enthält. Das ist
/// ein Abbruch und keine Warnung: Ein Daemon, der eine Testwurzel zugesagt
/// bekommt und dann stillschweigend keine hat, misst später einen
/// TLS-Fehler, den niemand mehr dieser Datei zuordnet.
fn test_ca_roots(allow: bool, resolver: &ResolverConfig) -> Result<TestCa, Diagnostic> {
    // Der Fix kommt als Argument und steht nicht im Helfer: Die beiden Hälften
    // stehen in verschiedene Richtungen schief, und ein Vorschlag, der die
    // Richtung nicht trifft, ist keine Hilfe. Wer das Flag schon getippt hat,
    // soll nicht lesen, er möge es tippen — ihm fehlt der Schlüssel.
    let half = |why: &str, fix: Option<FixAction>| TestCa {
        roots: Vec::new(),
        note: Some(
            Diagnostic::builder(codes::CONFIG_011, Severity::Warning)
                .why(why.to_owned())
                .maybe_fix(fix)
                .build(),
        ),
    };
    let Some(path) = resolver.test_ca.as_ref() else {
        return Ok(if allow {
            // Den Pfad kennt nur der Mensch: Der Rat steht im Satz und nicht
            // in einem `ChangeSetting`, dessen Wert eine Anleitung wäre
            // (HUM-507).
            half(
                "--allow-test-ca was given but resolver.test_ca is not set; no extra root is \
                 trusted. Set resolver.test_ca to the absolute path of the test root, for example \
                 /etc/humanitl/test-ca.crt",
                None,
            )
        } else {
            TestCa::default()
        });
    };
    if !allow {
        return Ok(half(
            "resolver.test_ca is set but the background service was started without --allow-test-ca; the root is ignored",
            Some(FixAction::CopyCommand(
                "humanitld --allow-test-ca".to_owned(),
            )),
        ));
    }
    // Vor dem Lesen, nicht danach: Ein relativer Pfad wird gegen das
    // Arbeitsverzeichnis des Starts aufgelöst, und das ist im Alltag das
    // Projektverzeichnis. Dann entschiede das Verzeichnis mit, welcher Wurzel
    // der Daemon vertraut — das Flag bliebe nötig, aber die Datei, die es
    // freischaltet, käme aus dem Projekt. Bei der einen Funktion, deren Zweck
    // es ist, ein Loch in die eigene Sicherheitsaussage zu schlagen, ist das
    // der falsche Freiheitsgrad (`docs/SECURITY.md` 5).
    //
    // Die Regel steht in der Prüfung der Konfiguration (HUM-562), damit
    // schon `config set` einen solchen Wert ablehnt; hier läuft sie noch
    // einmal, weil diese Funktion auch ohne Ladung gerufen werden kann.
    humanitl_config::test_ca_is_absolute(path)?;
    let pem = fs::read(path).map_err(|err| unusable(path, &err.to_string()))?;
    let roots = humanitl_proxy::roots_from_pem(&pem);
    if roots.is_empty() {
        return Err(unusable(path, "no certificate in this file"));
    }
    Ok(TestCa { roots, note: None })
}

/// Der Befund für eine Testwurzel, die sich nicht lesen lässt.
fn unusable(path: &Path, why: &str) -> Diagnostic {
    Diagnostic::builder(codes::CONFIG_010, Severity::Error)
        .why(format!(
            "resolver.test_ca points at {}, and that is no usable root: {why}",
            path.display()
        ))
        .fix(FixAction::CopyCommand(format!(
            "openssl x509 -in {} -noout -subject",
            shell_path(path)
        )))
        .build()
}

/// Baut den Handler, der jede Verbindung der Sitzung bedient.
///
/// Die Ports kommen aus der Konfiguration: `Direct` als Egress (ADR-017),
/// der System-Resolver, die eigene CA für die Leaf-Zertifikate und die
/// Halte-Warteschlange als Pipeline. Ohne Frage (`hold.ask_mode = none`) ist
/// die Frist null, und die Warteschlange blockt jede Anfrage sofort — sie
/// lässt nie etwas ungefragt durch.
/// Die Teile, aus denen der Handler einer Sitzung entsteht.
///
/// Sie stehen in einem Typ und nicht als acht Argumente: Wer eines vergisst,
/// soll es an einem Namen merken und nicht an einer Reihenfolge.
struct HandlerWiring {
    /// Die Halte-Warteschlange, an der jeder gehaltene Fluss hängt.
    queue: Arc<HoldQueue>,
    /// Die eigene CA für die Blatt-Zertifikate.
    ca: Arc<CaStore>,
    /// Der Regelspeicher; der Handler liest seinen Schnappschuss.
    rules: Arc<RulesStore>,
    /// Die Detektoren.
    scanner: Arc<dyn Scanner>,
    /// Die Aufzeichnung.
    recorder: Recorder,
    /// Der Namensauflöser samt Zähler und Zwischenspeicher.
    resolver: Arc<dyn Resolver>,
    /// Frage-Modus, Haltefrist und Sprachmodell der laufenden Sitzung.
    settings: Arc<SessionSettings>,
}

fn build_handler(
    config: &Config,
    wiring: &HandlerWiring,
    extra_roots: &[CertificateDer<'static>],
) -> Result<FlowHandler, Diagnostic> {
    let HandlerWiring {
        queue,
        ca,
        rules,
        scanner,
        recorder,
        resolver,
        settings,
    } = wiring;
    // `extra_roots` ist leer, außer der Start trug `--allow-test-ca` und
    // `resolver.test_ca` (HUM-087). Der Normalfall sind damit genau die Anker
    // aus `tls.trust_system_store`: die Zertifikatsablage des Systems, oder
    // nur `webpki-roots`, wenn der Schlüssel aus ist (HUM-257).
    //
    // Mit `egress.proxy` geht der Verkehr des Agenten über den
    // Entscheidungs-Proxy des Nutzers (ADR-0022, HUM-511); dessen CA steht
    // nur in der TLS-Konfiguration dieses Wegs, `client_tls` bleibt die der
    // direkten Verbindungen. Die Zugangsdaten liest der Start einmal aus dem
    // Schlüsselbund.
    let keys = config
        .egress
        .proxy_auth_ref
        .as_ref()
        .map(|_reference| KeyStore::for_paths(&XdgPaths::from_process()));
    // Der Resolver-Port kappt, zwischenspeichert und zaehlt (HUM-024). Mit
    // `SystemResolver` direkt gaebe es keinen Zaehler, keinen Cache und keine
    // Ueberpruefung der Adressen, die eine Antwort mitbringt.
    let upstream = Upstream::from_config(config, Arc::clone(resolver), extra_roots, keys.as_ref())?;
    // Reihenfolge des Pfads (HUM-023): Der Handler prüft Authority und lässt
    // die Detektoren laufen, dann entscheidet die Regel-Engine, und gehalten
    // wird nur, was `ask` ergibt. Ohne Regel fragt die Warteschlange. Die
    // Frist kommt je Fluss aus den Einstellungen der Sitzung und nicht aus
    // einer Zahl von hier: Der Proxy steht, bevor die erste Sitzung startet.
    let ask: Arc<dyn FlowPipeline> = Arc::new(AskPipeline::with_settings(
        Arc::clone(queue),
        Arc::clone(settings),
    ));
    // `snapshot()` ist die Naht zum Regelspeicher: dasselbe Handle bleibt über
    // jede Änderung gültig, der Inhalt wird ersetzt. Der Proxy liest damit
    // immer den geltenden Satz, ohne den Speicher zu kennen (HUM-027).
    // Das Gedächtnis der Warnung `LLM_005` haengt an den Einstellungen der
    // Sitzung: Jeder Start eines Laufs leert es (HUM-354).
    let pipeline: Arc<dyn FlowPipeline> = Arc::new(
        RulesPipeline::new(Arc::clone(queue), rules.snapshot(), ask)
            .with_warnings(settings.llm_warnings()),
    );
    // Der Meta-Endpunkt liest denselben Regel-Schnappschuss wie die Pipeline
    // (HUM-073): Was `http://humanitl.internal/` zeigt, ist der Satz, nach dem
    // entschieden wird, und keine zweite Kopie.
    let meta = MetaEndpoint::new(
        MetaStatus {
            ask_mode: config.hold.ask_mode,
            hold_timeout: settings.hold_timeout(),
            llm: llm_authority(config),
        },
        rules.snapshot(),
    )
    .with_settings(Arc::clone(settings));
    Ok(FlowHandler::with_ports(
        Arc::clone(queue),
        pipeline,
        upstream,
        Arc::new(LeafCache::new(Arc::clone(ca), DEFAULT_LEAF_CAPACITY)),
        ProxyLimits::from_config(&config.limits, &config.recorder).with_hold(&config.hold),
        HandlerPorts {
            scanner: Arc::clone(scanner),
            recorder: Some(recorder.clone()),
            meta: Some(Arc::new(meta)),
            // Das Ziel von `llm.humanitl.internal` folgt der Sitzung, die
            // gerade läuft, nicht der Konfiguration beim Start (HUM-387).
            settings: Some(Arc::clone(settings)),
        },
    ))
}

/// Die Endpunkt-Probe noch einmal, mit den zusätzlichen Wurzeln.
///
/// `None`, solange keine Wurzel dazukommt: Dann bleibt die Probe stehen, die
/// [`IpcServer::new`] aus derselben Konfiguration gebaut hat, und der
/// Normalfall läuft an dieser Funktion vorbei. Nur mit `--allow-test-ca` und
/// einer gelesenen Wurzel entsteht hier eine zweite, die dieselben Anker hat
/// wie der Weiterleitungspfad (HUM-087).
///
/// Der Stapel ist absichtlich derselbe wie in `build_llm_probe`
/// (`humanitl-ipc`), bis auf die Wurzeln — auch der **eigene** Resolver-Port:
/// Der Zähler des Proxy-Resolvers belegt, dass vor einer Freigabe kein Name
/// aufgelöst wird (ADR-006, Escape-Test 3), und eine Auflösung, die ein Mensch
/// im Setup angestoßen hat, gehört nicht in diesen Beweis.
///
/// # Errors
///
/// Was der Verbindungsstapel meldet: `CONFIG_003` aus dem Resolver-Port,
/// `PROXY_003`, wenn rustls eine der Wurzeln nicht als Vertrauensanker nimmt.
fn probe_with_roots(
    config: &Config,
    extra_roots: &[CertificateDer<'static>],
) -> Result<Option<LlmProbe>, Diagnostic> {
    if extra_roots.is_empty() {
        return Ok(None);
    }
    let resolver = Arc::new(ResolverPort::from_config(&config.resolver)?);
    let upstream = Upstream::new(
        Arc::new(Direct::new(Duration::from_secs(
            config.limits.connect_timeout_secs,
        ))),
        resolver as Arc<dyn Resolver>,
        ClientTls::configured(config.tls.trust_system_store, extra_roots, false)?,
        config.resolver.prefer,
        Duration::from_secs(config.limits.header_timeout_secs),
    );
    Ok(Some(LlmProbe::new(upstream)))
}

/// Frage-Modus, Frist und Endpunkt an der einen Stelle, die eine Sitzung
/// beschreiben darf. Ohne sie wären `humanitl run --ask none` und `--llm`
/// Dekoration: Der Proxy läuft schon, wenn die Sitzung startet (HUM-067).
///
/// Dazu die Pause des Abfangens (HUM-407), die Halte-Pipeline und gRPC-Dienst
/// teilen; jeder Wechsel geht in den Ereignisstrom und damit ins Audit-Log.
fn session_settings(config: &Config, pause: &Arc<InterceptPause>) -> Arc<SessionSettings> {
    Arc::new(
        SessionSettings::new(
            SessionState::for_config(
                config.hold.ask_mode,
                config.hold.timeout_secs,
                llm_authority(config),
            )
            .with_llm_alias(&config.llm),
        )
        .with_pause(Arc::clone(pause)),
    )
}

/// Der Sprachmodell-Endpunkt als `host:port` für die Statusausgabe des
/// Meta-Endpunkts.
///
/// Ohne `llm.endpoint` und bei einer Adresse ohne Host gibt es nichts zu
/// zeigen; `/` schreibt dann `llm=none`, statt einen Endpunkt zu erfinden.
///
/// Dieselbe Quelle wie das Ziel des Zugangsschlüssels
/// ([`humanitl_config::LlmConfig::endpoint_authority`]), damit beide Stellen
/// den Endpunkt gleich schreiben.
fn llm_authority(config: &Config) -> Option<String> {
    config
        .llm
        .endpoint_authority()
        .map(|authority| authority.to_string())
}

/// Die Halte-Warteschlange der Sitzung, mit Aufzeichnung, Domain-Katalog und
/// dem zweiten Scan einer bearbeiteten Freigabe.
///
/// Die Detektoren stehen deshalb vor der Warteschlange: Sie zählt mit ihnen
/// die Funde einer bearbeiteten Fassung, bevor `Decided` hinausgeht, mit
/// derselben Grenze wie der Handler (HUM-160).
fn build_queue(
    config: &Config,
    recorder: &Recorder,
    domains: &Arc<DomainTable>,
    scanner: &Arc<dyn Scanner>,
) -> Arc<HoldQueue> {
    let registry = Arc::new(FlowRegistry::new(&config.limits));
    Arc::new(
        HoldQueue::with_registry(&config.limits, registry)
            .recording(recorder.clone())
            .with_domains(Arc::clone(domains) as Arc<dyn DomainSink>)
            .scanning_edits(Arc::clone(scanner), config.limits.hold_body_cap_bytes),
    )
}

/// Baut die Detektoren aus der Konfiguration, einmal beim Start.
///
/// Die Einstellungen ändern sich innerhalb einer Sitzung nicht, und die
/// Übersetzung der Muster ist die teure Hälfte; sie geschieht deshalb genau
/// einmal. Ein unbrauchbares Regel-Set (`FINDINGS_001`) beendet den Start:
/// Eine Suche nach Geheimnissen, die stillschweigend ausfällt, wäre schlimmer
/// als gar keine, weil ein leeres Ergebnis wie ein sauberes aussähe.
///
/// # Errors
///
/// `FINDINGS_001` aus [`Tier1Scanner::new`], und `CONFIG_003` aus
/// [`humanitl_ipc::summary::findings_settings`], wenn in
/// `findings.ignored_hashes` etwas steht, das kein SHA-256 in Hex ist.
fn build_scanner(config: &Config, masks: SecretMasks) -> Result<Arc<dyn Scanner>, Diagnostic> {
    // Die Ableitung aus der Konfiguration steht in `humanitl_ipc::summary` und
    // nicht hier: Die Zusammenfassung eines Sandbox-Laufs baut daraus dieselben
    // Detektoren (HUM-043), und zwei Ableitungen aus denselben vier Schlüsseln
    // wären zwei Wahrheiten darüber, was als Fund gilt.
    let settings = humanitl_ipc::summary::findings_settings(config)?;
    let scanner = Tier1Scanner::new(&settings)?.with_masks(masks);
    tracing::info!(
        enabled = config.findings.enabled,
        detectors = ?scanner.detector_ids(),
        cap_bytes = settings.cap_bytes,
        "detectors ready"
    );
    Ok(Arc::new(scanner))
}

/// Öffnet den Regelspeicher dieser Sitzung.
///
/// Ausgewertet wird in vier Rängen (`backlog/CONVENTIONS.md` 4.5): die
/// erklärte Durchreiche zum Sprachmodell, die Sitzungsregeln, die dauerhaften
/// Regeln des Nutzers aus `rules.yaml`, zuletzt die mitgelieferten. Der
/// Speicher ist zugleich die Quelle des `Rules`-RPC und die des Proxys: Der
/// eine ändert, der andere liest, und beide halten dasselbe Handle (HUM-027).
///
/// Die mitgelieferte Gruppe baut [`humanitl_ipc::session::bundled_rules`] —
/// dieselbe Funktion, die der Sandbox-Dienst beim Start einer Sitzung ruft.
/// Zwei Stellen, die dieselbe Gruppe zusammensetzen, liefen auseinander, und
/// die Reihenfolge darin ist genau das, woran HUM-104 gearbeitet hat. Hier
/// kommen die Profile aus der Auflösung des Daemon-Starts; dort aus der der
/// Sitzung.
///
/// Fehlt `rules.yaml`, ist das kein Fehler. Eine Regel, die sich nicht lesen
/// lässt, kostet nur sich selbst: Die übrigen gelten, an ihrem Platz steht ein
/// Ersatz, der nie mehr erlaubt als sie, und ihr Befund (Zeile und Grund) steht
/// hier im Log, in jeder Regel-Liste und in der Doctor-Zeile `rules`
/// (HUM-561). Ist die Datei als Ganzes nicht lesbar, startet der Speicher ohne
/// die Regeln des Nutzers, meldet die Befunde und schreibt die Datei nicht,
/// bis sie wieder lesbar ist. Ohne Regel wird gefragt, nie erlaubt.
fn load_rules(
    xdg: &XdgPaths,
    resolved: &humanitl_config::Resolved,
    session: SessionId,
) -> Arc<RulesStore> {
    let path = xdg.rules_path();
    let (bundled, found) = bundled_rules(&resolved.config, &resolved.profiles, session);
    for diagnostic in &found {
        tracing::warn!(
            code = %diagnostic.code,
            why = %diagnostic.why,
            "bundled rules"
        );
    }
    let (store, diagnostics) = RulesStore::load(&path, &bundled.all(), session);
    for diagnostic in &diagnostics {
        tracing::warn!(
            code = %diagnostic.code,
            why = %diagnostic.why,
            path = %path.display(),
            "rules"
        );
    }
    let rules = store.list();
    tracing::info!(
        path = %path.display(),
        rules = rules.len(),
        bundled = bundled.len(),
        "rule store loaded"
    );
    Arc::new(store)
}

/// Der Abspieler einer aufgezeichneten Sitzung (HUM-005).
async fn run_fake(cli: &Cli, path: &Path) -> Result<(), Diagnostic> {
    let session = Session::load(path).map_err(|error| error.diagnostic())?;
    tracing::info!(
        file = %path.display(),
        lines = session.lines().len(),
        span_ms = session.span_ms(),
        "session loaded"
    );

    // Erst die Pfade, dann der Abspieler: scheitert der Start am Socket, hat
    // noch nichts angefangen zu laufen.
    let paths = Runtime::resolve(cli.socket.clone())?;

    let daemon = FakeDaemon::new(
        session,
        FakeOptions {
            speed: cli.speed,
            repeat: cli.repeat,
            scale_timeouts: cli.scale_timeouts,
            hold_timeout: Duration::from_secs(cli.hold_timeout_secs),
            event_buffer: cli.event_buffer,
        },
    );
    let gates = release_gates_on_sigusr1(Gates::new(cli.pause_at.clone()));
    daemon.start_with(gates);
    serve(daemon, &paths).await
}

/// Was dieser Lauf bedient: der echte Daemon mit Proxy-Socket unter dem
/// Laufzeitverzeichnis, oder der Abspieler ohne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Serve {
    /// Der echte Daemon; der Proxy-Socket liegt unter dem Laufzeitverzeichnis.
    Daemon,
    /// `--fake`: nur gRPC-Socket und Token.
    Fake,
}

/// Gibt bei jedem `SIGUSR1` den nächsten Haltepunkt frei (`--pause-at`) und
/// liefert die Haltepunkte, mit denen der Abspieler starten soll.
///
/// Der Hörer steht, bevor der Socket entsteht: Wer auf den Socket wartet und
/// dann das Signal schickt, darf den Prozess nicht treffen, solange noch die
/// Vorgabe für `SIGUSR1` gilt, und die beendet ihn.
///
/// Lässt sich der Hörer nicht einrichten, spielt der Abspieler ohne
/// Haltepunkte, wie `shutdown_signal` ohne den Hörer weiterläuft, der fehlt:
/// Haltepunkte, die niemand freigeben kann, hielten die Sitzung für immer an.
/// Ein Test, der auf sie baut, sieht die zu frühen Anfragen und sagt es.
fn release_gates_on_sigusr1(gates: Gates) -> Gates {
    use tokio::signal::unix::{SignalKind, signal};
    if gates.is_empty() {
        return gates;
    }
    match signal(SignalKind::user_defined1()) {
        Ok(mut signals) => {
            tracing::info!(at_ms = ?gates.at_ms(), "fake player gates, released by SIGUSR1");
            let releaser = gates.clone();
            tokio::spawn(async move {
                while signals.recv().await.is_some() {
                    releaser.release();
                }
            });
            gates
        }
        Err(error) => {
            tracing::error!(%error, "cannot listen for SIGUSR1; playing without the --pause-at gates");
            Gates::default()
        }
    }
}

/// Wem das Verzeichnis gehört, in dem der Socket liegt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirOwner {
    /// Das Laufzeitverzeichnis des Daemons aus `humanitl-config`: anlegen,
    /// `0700` setzen, auch wenn es schon da ist.
    Daemon,
    /// Ein Verzeichnis, das der Nutzer über `--socket` gewählt hat: nur
    /// anlegen (dann `0700`), wenn es fehlt; ein vorhandenes behält seine
    /// Rechte, muss aber dem Nutzer gehören und `0700` sein.
    User,
}

/// Wo Socket und Token dieses Laufs liegen.
///
/// Die Pfade selbst kommen aus `humanitl-config`; hier wird nur angelegt und
/// aufgeräumt. Das eigene Verzeichnis bekommt `0700`, Socket und Token `0600`:
/// ein Socket, den die halbe Maschine öffnen darf, wäre der bequemste Weg an
/// jeder Entscheidung vorbei.
#[derive(Debug)]
struct Runtime {
    dir: PathBuf,
    socket: PathBuf,
    token: PathBuf,
}

impl Runtime {
    /// Bestimmt die Pfade und bereitet das Verzeichnis vor.
    ///
    /// Ohne `--socket` gilt `$XDG_RUNTIME_DIR/humanitl/daemon.sock` samt der
    /// Rückfallwege aus `humanitl-config`; mit `--socket` liegt die
    /// Token-Datei neben dem Socket, damit ein Client beides an einer Stelle
    /// findet.
    ///
    /// Für den Abspieler (`--fake`), der keinen Proxy-Socket bindet; der echte
    /// Daemon nimmt [`Runtime::for_daemon`].
    fn resolve(socket: Option<PathBuf>) -> Result<Self, Diagnostic> {
        Self::resolve_in(&XdgPaths::from_process(), socket, Serve::Fake)
    }

    /// Die Pfade des echten Daemons samt Proxy-Socket.
    ///
    /// Den Pfad des Proxy-Sockets gibt es nur hier, nachdem das
    /// Laufzeitverzeichnis als eigenes vorbereitet ist, auch mit `--socket`:
    /// ein fremdes Verzeichnis dort könnte sein Unterverzeichnis `proxy`
    /// austauschen (HUM-212). Wer den Daemon versehentlich über
    /// [`Runtime::resolve`] startet, hat keinen Proxy-Pfad und kompiliert
    /// nicht.
    fn for_daemon(socket: Option<PathBuf>) -> Result<(Self, PathBuf), Diagnostic> {
        Self::for_daemon_in(&XdgPaths::from_process(), socket)
    }

    /// Wie [`Runtime::for_daemon`], mit den XDG-Pfaden als Wert.
    fn for_daemon_in(
        xdg: &XdgPaths,
        socket: Option<PathBuf>,
    ) -> Result<(Self, PathBuf), Diagnostic> {
        let runtime = Self::resolve_in(xdg, socket, Serve::Daemon)?;
        Ok((runtime, xdg.proxy_socket()))
    }

    /// Wie [`Runtime::resolve`], mit den XDG-Pfaden als Wert.
    fn resolve_in(
        xdg: &XdgPaths,
        socket: Option<PathBuf>,
        serve: Serve,
    ) -> Result<Self, Diagnostic> {
        let runtime = xdg.runtime_dir();
        // Nur im `/tmp`-Rückfall hilft ein eigenes Laufzeitverzeichnis unter
        // dem Heimatverzeichnis; sonst bliebe der Befund ohne diesen Vorschlag.
        let own_runtime = || {
            ensure_private_dir(&runtime.path, xdg.env().uid()).map_err(|diagnostic| {
                if runtime.diagnostic.is_some() {
                    with_own_runtime_dir_fix(diagnostic)
                } else {
                    diagnostic
                }
            })
        };
        if let Some(path) = socket {
            if serve == Serve::Daemon {
                own_runtime()?;
            }
            return Self::at(path, DirOwner::User);
        }
        if let Some(diagnostic) = &runtime.diagnostic {
            tracing::info!(
                code = %diagnostic.code,
                why = %diagnostic.why,
                "runtime directory"
            );
        }
        check_sun_path(&xdg.daemon_socket(), DirOwner::Daemon)?;
        own_runtime()?;
        Self::at(xdg.daemon_socket(), DirOwner::Daemon)
    }

    /// Prüft den Pfad, bevor irgendetwas geschrieben wird, und legt dann an,
    /// was dem Daemon gehört.
    fn at(socket: PathBuf, owner: DirOwner) -> Result<Self, Diagnostic> {
        check_sun_path(&socket, owner)?;
        let runtime = Self::beside(socket);
        prepare_dir(&runtime.dir, owner)?;
        Ok(runtime)
    }

    /// Die Pfade neben einem Socket, ohne das Dateisystem anzufassen.
    ///
    /// Ein nackter Dateiname liegt im Arbeitsverzeichnis.
    fn beside(socket: PathBuf) -> Self {
        let dir = match socket.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
        Self {
            token: dir.join("token"),
            socket,
            dir,
        }
    }
}

/// Legt das Verzeichnis an, wenn es dem Daemon gehört oder fehlt.
///
/// Ein vorhandenes Verzeichnis des Nutzers wird nie umgestellt: `--socket
/// ~/x.sock` darf das Heimatverzeichnis nicht auf `0700` setzen. Es wird aber
/// auch nicht hingenommen, wenn es offen ist: Socket und Token gehören in ein
/// Verzeichnis, das nur der Nutzer öffnen kann ([`check_private_dir`]).
///
/// Das eigene Verzeichnis übernimmt der Daemon nur, wenn es kein Symlink ist
/// und ihm gehört ([`ensure_private_dir`], HUM-212): im Rückfall nach
/// `$TMPDIR/humanitl-<uid>` ist der Name vorhersagbar, und ein anderes Konto
/// könnte das Verzeichnis vorab angelegt haben.
fn prepare_dir(dir: &Path, owner: DirOwner) -> Result<(), Diagnostic> {
    let uid = XdgPaths::from_process().env().uid();
    if owner == DirOwner::Daemon || !dir.exists() {
        return ensure_private_dir(dir, uid);
    }
    check_private_dir(dir, uid)
}

/// Weist ein vorhandenes Socket-Verzeichnis ab, das nicht `uid` gehört oder
/// nicht `0700` ist (`DAEMON_004`).
///
/// Ein Verzeichnis, das andere öffnen dürfen, verrät Socket und Token: die
/// Dateien selbst sind `0600`, doch ein Nachbar könnte sie unter dem Namen
/// ersetzen, bevor der Daemon sie anlegt. Der Vorschlag ist `chmod 700`, oder
/// ohne `--socket` das eigene Laufzeitverzeichnis zu nehmen.
fn check_private_dir(dir: &Path, uid: u32) -> Result<(), Diagnostic> {
    use std::os::unix::fs::MetadataExt as _;

    let metadata = fs::metadata(dir)
        .map_err(|error| io_diagnostic("read the socket directory", dir, &error))?;
    let refuse = |why: String| {
        Diagnostic::builder(codes::DAEMON_004, Severity::Blocking)
            .title("Socket-Verzeichnis nicht privat")
            .why(why)
    };
    if !metadata.is_dir() {
        return Err(refuse(format!("{} is not a directory", dir.display())).build());
    }
    if metadata.uid() != uid {
        let own = XdgPaths::from_process().daemon_socket();
        return Err(refuse(format!(
            "the socket directory {} belongs to uid {}, not to you (uid {uid}); \
             leave out --socket to use your own runtime directory",
            dir.display(),
            metadata.uid()
        ))
        .fix(FixAction::CopyCommand(format!(
            "humanitld --fake <session.jsonl> --socket {}",
            shell_path(&own)
        )))
        .build());
    }
    let mode = metadata.mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(refuse(format!(
            "the socket directory {} is mode {mode:04o}; socket and token need a directory \
             only you can open (0700)",
            dir.display()
        ))
        .fix(FixAction::CopyCommand(format!(
            "chmod 700 {}",
            shell_path(dir)
        )))
        .build());
    }
    Ok(())
}

/// Die Grenze für den Pfad eines Unix-Sockets (`sun_path`), inklusive der Null.
///
/// Aus `sockaddr_un` gemessen: 108 unter Linux, 104 unter macOS (HUM-312).
const SUN_PATH_MAX: usize =
    std::mem::size_of::<libc::sockaddr_un>() - std::mem::offset_of!(libc::sockaddr_un, sun_path);

/// Weist einen Socket-Pfad ab, der nicht in `sun_path` passt.
fn check_sun_path(socket: &Path, owner: DirOwner) -> Result<(), Diagnostic> {
    let len = socket.as_os_str().len();
    if len < SUN_PATH_MAX {
        return Ok(());
    }
    let diagnostic = Diagnostic::builder(codes::CONFIG_003, Severity::Blocking)
        .title("Socket-Pfad zu lang")
        .why(format!(
            "the socket path is {len} bytes, a unix socket allows {}: {}",
            SUN_PATH_MAX - 1,
            socket.display()
        ));
    let diagnostic = match owner {
        // Unter macOS gibt es kein `/run/user` (HUM-372).
        DirOwner::Daemon if cfg!(target_os = "macos") => diagnostic,
        DirOwner::Daemon => diagnostic.fix(FixAction::SetEnv {
            key: "XDG_RUNTIME_DIR".to_owned(),
            value: format!("/run/user/{}", XdgPaths::from_process().env().uid()),
        }),
        DirOwner::User => diagnostic,
    };
    Err(diagnostic.build())
}

/// Ein Fehler des Dateisystems beim Start, als Befund (`DAEMON_004`).
///
/// Laufzeitverzeichnis, Socket oder Token ließen sich nicht anlegen; `what`
/// nennt den Schritt, `path` den Ort.
fn io_diagnostic(what: &str, path: &Path, error: &io::Error) -> Diagnostic {
    Diagnostic::builder(codes::DAEMON_004, Severity::Blocking)
        .why(format!("cannot {what} {}: {error}", path.display()))
        .build()
}

/// Was ein belegter gRPC-Socket dem Nutzer rät.
const ADVICE_DAEMON_SOCKET: &str = "stop it or pass --socket with another path";

/// Was ein belegter Proxy-Socket dem Nutzer rät.
///
/// Für ihn gibt es keinen zweiten Pfad: er ist der eine Socket, den der
/// Launcher in die Sandbox einhängt (HUM-011).
const ADVICE_PROXY_SOCKET: &str = "stop the running background service before starting another one";

/// Woher der gRPC-Socket dieses Laufs kommt (HUM-053).
///
/// Hält systemd ihn (`humanitld.socket`), übernimmt der Daemon ihn, statt
/// selbst zu binden. Die Frage nach einer zweiten Instanz entfällt dann für
/// diesen Socket: Auf ihm lauscht systemd, und der Verbindungsversuch in
/// [`free_socket`] hielte das für einen laufenden Daemon.
fn daemon_socket(
    paths: &Runtime,
    passed: Option<systemd::Passed>,
) -> Result<systemd::Socket, Diagnostic> {
    if let Some(passed) = passed {
        let listener = systemd::adopt(passed, &paths.socket)?;
        tracing::info!(socket = %paths.socket.display(), "socket passed by systemd");
        return Ok(systemd::Socket::Activated(listener));
    }
    free_socket(&paths.socket, ADVICE_DAEMON_SOCKET)?;
    Ok(systemd::Socket::Bind)
}

/// Räumt einen verwaisten Socket weg, weigert sich aber bei einem lebenden
/// (`DAEMON_003`).
///
/// Der Verbindungsversuch ist die einzige verlässliche Prüfung: eine
/// Socket-Datei bleibt liegen, wenn ein Daemon abstürzt, und eine PID-Datei
/// wäre eine zweite Wahrheit. `advice` sagt, was für diesen Socket zu tun ist.
fn free_socket(path: &Path, advice: &str) -> Result<(), Diagnostic> {
    // `symlink_metadata`, nicht `exists`: `exists` folgt einem Symlink und
    // meldet fuer einen haengenden Link "nicht da", der Eintrag bliebe liegen
    // und der Bind darauf schluege fehl.
    if fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    if std::os::unix::net::UnixStream::connect(path).is_ok() {
        return Err(Diagnostic::builder(codes::DAEMON_003, Severity::Blocking)
            .why(format!(
                "a background service is already listening on {}; {advice}",
                path.display()
            ))
            .build());
    }
    fs::remove_file(path).map_err(|error| io_diagnostic("remove the stale socket", path, &error))
}

/// Bedient die Schnittstelle, bis `SIGTERM` oder `SIGINT` kommt.
///
/// Aufgeräumt wird nur, was dieser Lauf selbst angelegt hat: die Token-Datei,
/// sobald sie geschrieben ist, der Socket, sobald er gebunden ist. Ein Lauf,
/// der am belegten Socket eines anderen Daemons scheitert, lässt dessen Socket
/// und Token stehen. Eine liegen gebliebene eigene Token-Datei wäre dagegen
/// ein Schlüssel zu einem Dienst, den es nicht gibt; darum verschwindet sie
/// auch, wenn der Start nach ihr scheitert.
async fn serve(daemon: FakeDaemon, paths: &Runtime) -> Result<(), Diagnostic> {
    free_socket(&paths.socket, ADVICE_DAEMON_SOCKET)?;
    let token = auth::new_token()?;
    auth::write_token(&paths.token, &token)?;
    let result = serve_bound(daemon, paths, token).await;
    let _ = fs::remove_file(&paths.token);
    tracing::info!("fake background service stopped, socket and token removed");
    result
}

/// Bindet den Socket und entfernt ihn wieder, sobald der Dienst endet.
async fn serve_bound(daemon: FakeDaemon, paths: &Runtime, token: String) -> Result<(), Diagnostic> {
    let listener = bind_socket(&paths.socket)?;
    tracing::info!(
        socket = %paths.socket.display(),
        token = %paths.token.display(),
        dir = %paths.dir.display(),
        "fake background service listening"
    );
    let result = serve_listener(daemon, paths, listener, token).await;
    let _ = fs::remove_file(&paths.socket);
    result
}

/// Der Dienst selbst auf einem gebundenen Socket.
async fn serve_listener(
    daemon: FakeDaemon,
    paths: &Runtime,
    listener: UnixListener,
    token: String,
) -> Result<(), Diagnostic> {
    let service =
        v1::humanitl_server::HumanitlServer::new(DaemonService::new(Arc::new(daemon), token));
    Server::builder()
        .add_service(service)
        .serve_with_incoming_shutdown(UnixListenerStream::new(listener), shutdown())
        .await
        .map_err(|error| {
            Diagnostic::builder(codes::DAEMON_001, Severity::Blocking)
                .title("gRPC-Server abgebrochen")
                .why(format!(
                    "serving {} failed: {error}",
                    paths.socket.display()
                ))
                .build()
        })
}

/// Wartet auf das Signal, das den Dienst beendet.
async fn shutdown() {
    let _ = shutdown_signal().await;
}

/// Wartet auf das Signal, das den Dienst beendet, und nennt es: `sigterm`
/// oder `sigint`, so wie es in `daemon.stopped` steht.
///
/// **Die Handler stehen, wenn diese Funktion zurückkehrt**, nicht erst beim
/// ersten Warten. Ein `async fn` richtete sie erst ein, wenn der Dienst die
/// Zukunft zum ersten Mal abfragt; ein `SIGTERM` direkt nach `READY=1` träfe
/// dann noch die Vorgabe des Kerns und beendete den Daemon ohne Abschied
/// (HUM-053, gemessen in `the_daemon_reports_ready_once_it_listens`).
fn shutdown_signal() -> impl Future<Output = &'static str> + Send + 'static {
    use tokio::signal::unix::{SignalKind, signal};

    let terminate = signal(SignalKind::terminate());
    let interrupt = signal(SignalKind::interrupt());
    async move {
        match (terminate, interrupt) {
            (Ok(mut terminate), Ok(mut interrupt)) => tokio::select! {
                _ = terminate.recv() => {
                    tracing::info!("SIGTERM received");
                    "sigterm"
                }
                _ = interrupt.recv() => {
                    tracing::info!("SIGINT received");
                    "sigint"
                }
            },
            (Ok(mut terminate), Err(error)) => {
                tracing::warn!(%error, "cannot listen for SIGINT, waiting for SIGTERM only");
                let _ = terminate.recv().await;
                tracing::info!("SIGTERM received");
                "sigterm"
            }
            (Err(error), Ok(mut interrupt)) => {
                tracing::warn!(%error, "cannot listen for SIGTERM, waiting for SIGINT only");
                let _ = interrupt.recv().await;
                tracing::info!("SIGINT received");
                "sigint"
            }
            (Err(error), Err(_)) => {
                tracing::warn!(%error, "cannot listen for SIGTERM or SIGINT");
                "signal_error"
            }
        }
    }
}

/// Schichten einer Wegwerf-Sandbox, die ein früherer Daemon liegen ließ
/// (Absturz, `SIGKILL`), belegen Arbeitsspeicher; ohne die Grundlage vom
/// Start ist ihre Übernahme nicht sicher, sie werden verworfen (HUM-350).
///
/// Davor die Sandboxen einer früheren Sitzung, die außerhalb der Prozesse des
/// Daemons lebten ([`sweep_left_sandboxes`]).
fn sweep_disposable_layers(paths: &XdgPaths, sandbox: &humanitl_config::SandboxRef) {
    sweep_left_sandboxes(paths, sandbox);
    let swept = humanitl_sandbox::disposable::sweep(&paths.runtime_dir().path);
    if swept.removed > 0 {
        tracing::warn!(
            layers = swept.removed,
            "discarded the working copies an earlier background service left behind"
        );
    }
    for failed in &swept.failed {
        tracing::error!(
            why = %failed.why,
            "a working copy of an earlier background service stays on disk"
        );
    }
}

/// Sandboxen, die ein früherer Daemon außerhalb seiner Prozesse liegen ließ
/// (HUM-433): Container mit den Labels dieser Instanz und einer Sitzung.
/// Die Bestandsaufnahme läuft hier, begrenzt, bevor der Daemon einen Start
/// annimmt; das Entfernen genau dieser läuft in einem eigenen Faden, und
/// jeder Fund ist eine Warnung mit `SANDBOX_041`.
fn sweep_left_sandboxes(paths: &XdgPaths, sandbox: &humanitl_config::SandboxRef) {
    // Die Bestandsaufnahme jetzt, bevor der Daemon einen Start annimmt; das
    // Entfernen nimmt nur, was sie fand, und darf deshalb nebenher laufen.
    let left = humanitl_sandbox::LeftSandboxes::find(paths, sandbox);
    let spawned = std::thread::Builder::new()
        .name("sandbox-sweep".to_owned())
        .spawn(move || {
            for diagnostic in left.remove() {
                tracing::warn!(
                    code = %diagnostic.code,
                    why = %diagnostic.why,
                    "a sandbox of an earlier session of this background service was left behind"
                );
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(
            %error,
            "cannot look for sandboxes an earlier background service left behind"
        );
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::fs::{self, Permissions};
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    use std::path::Path;
    use std::time::Duration;

    use humanitl_config::Env;
    use humanitl_core::diagnostics::codes;
    use humanitl_core::rule::Action;
    use humanitl_core::{FixAction, HostName, Method, Scheme, SessionId, Severity};
    use humanitl_proxy::rules_store::Origin;
    use humanitl_rules::{RequestKey, Verdict};
    use jiff::Timestamp;

    use super::{
        ADVICE_DAEMON_SOCKET, Config, DirOwner, ResolverConfig, Runtime, SUN_PATH_MAX, Serve,
        XdgPaths, announce_overrides, check_private_dir, fix_hint, free_socket, load_rules,
        parse_speed, probe_with_roots, shutdown_runtime, test_ca_roots,
    };

    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn speed_must_be_finite_and_positive() {
        assert!((parse_speed("10").unwrap() - 10.0).abs() < f64::EPSILON);
        assert!((parse_speed(" 0.5 ").unwrap() - 0.5).abs() < f64::EPSILON);
        for bad in ["nan", "inf", "-inf", "0", "-1", "fast", ""] {
            assert!(parse_speed(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn a_private_user_directory_is_accepted_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), Permissions::from_mode(0o700)).unwrap();

        let runtime = Runtime::at(dir.path().join("d.sock"), DirOwner::User).unwrap();

        assert_eq!(mode_of(dir.path()), 0o700);
        assert_eq!(runtime.socket, dir.path().join("d.sock"));
        assert_eq!(runtime.token, dir.path().join("token"));
        assert_eq!(runtime.dir, dir.path());
    }

    #[test]
    fn a_user_directory_open_to_others_is_refused_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), Permissions::from_mode(0o755)).unwrap();

        let error = Runtime::at(dir.path().join("d.sock"), DirOwner::User).unwrap_err();

        assert_eq!(error.code.as_str(), "DAEMON_004");
        assert_eq!(error.title, "Socket-Verzeichnis nicht privat");
        assert!(error.why.contains("0755"), "{}", error.why);
        assert!(error.why.contains("0700"), "{}", error.why);
        assert_eq!(
            fix_hint(error.fix.as_ref()),
            Some(format!("chmod 700 {}", dir.path().display()))
        );
        assert_eq!(
            mode_of(dir.path()),
            0o755,
            "a refused directory is not changed"
        );
        assert!(
            !dir.path().join("token").exists(),
            "nothing is written into it"
        );
    }

    #[test]
    fn a_user_directory_of_someone_else_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), Permissions::from_mode(0o700)).unwrap();
        let own = fs::metadata(dir.path()).unwrap().uid();

        check_private_dir(dir.path(), own).unwrap();

        let error = check_private_dir(dir.path(), own.wrapping_add(1)).unwrap_err();
        assert_eq!(error.code.as_str(), "DAEMON_004");
        assert!(
            error.why.contains(&format!("belongs to uid {own}")),
            "{}",
            error.why
        );
        assert!(error.why.contains("--socket"), "{}", error.why);
        let hint = fix_hint(error.fix.as_ref()).unwrap();
        assert!(hint.starts_with("humanitld --fake"), "{hint}");
    }

    #[test]
    fn a_file_in_place_of_the_socket_directory_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("plain");
        fs::write(&file, b"").unwrap();

        let error = Runtime::at(file.join("d.sock"), DirOwner::User).unwrap_err();

        assert_eq!(error.code.as_str(), "DAEMON_004");
        assert!(error.why.contains("not a directory"), "{}", error.why);
    }

    #[test]
    fn a_user_directory_that_is_missing_is_created_as_0700() {
        let dir = tempfile::tempdir().unwrap();
        let fresh = dir.path().join("fresh");

        Runtime::at(fresh.join("d.sock"), DirOwner::User).unwrap();

        assert_eq!(mode_of(&fresh), 0o700);
    }

    #[test]
    fn the_daemons_own_directory_is_always_0700() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("humanitl");
        fs::create_dir(&own).unwrap();
        fs::set_permissions(&own, Permissions::from_mode(0o755)).unwrap();

        Runtime::at(own.join("daemon.sock"), DirOwner::Daemon).unwrap();

        assert_eq!(mode_of(&own), 0o700);
    }

    /// Mit `--socket` liegt der Proxy-Socket trotzdem unter dem
    /// Laufzeitverzeichnis. Ein fremdes dort wird abgewiesen, bevor der Proxy
    /// darunter bindet (HUM-212); hier steht ein Symlink für das fremde
    /// Verzeichnis, weil ein Test kein fremdes Konto hat.
    #[test]
    fn with_socket_the_runtime_directory_of_the_proxy_is_still_checked() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = dir.path().join("run");
        fs::create_dir(&runtime).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, runtime.join("humanitl")).unwrap();
        let xdg = XdgPaths::new(humanitl_config::Env::from_pairs([(
            "XDG_RUNTIME_DIR",
            runtime.to_str().unwrap(),
        )]));
        let socket = dir.path().join("own").join("d.sock");

        // Der Weg, den `run_daemon` nimmt: nur `for_daemon` liefert den
        // Proxy-Pfad, und es prüft das Laufzeitverzeichnis.
        let error = Runtime::for_daemon_in(&xdg, Some(socket.clone())).unwrap_err();
        assert_eq!(error.code.as_str(), "DAEMON_004");
        assert!(error.why.contains("symlink"), "{}", error.why);

        // Ohne Proxy (`--fake`) bleibt das Laufzeitverzeichnis unberührt.
        Runtime::resolve_in(&xdg, Some(socket), Serve::Fake).unwrap();
    }

    /// Im `/tmp`-Rückfall schlägt ein fremdes Laufzeitverzeichnis das eigene
    /// unter dem Heimatverzeichnis vor, in einer Sitzung mit
    /// `XDG_RUNTIME_DIR` nicht: dort zerlegte der Befehl die grafische Sitzung.
    // Der Rückfall nach /run/user und $TMPDIR gilt nicht unter macOS (HUM-324).
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn only_the_fallback_proposes_an_own_runtime_directory() {
        let dir = tempfile::tempdir().unwrap();
        // Eine UID ohne `/run/user/<uid>`; das Verzeichnis gehört dem echten
        // Konto und ist für diese UID fremd.
        let uid = 3_999_999_999;
        let fallback = dir.path().join(format!("humanitl-{uid}"));
        fs::create_dir(&fallback).unwrap();
        let xdg = XdgPaths::new(
            humanitl_config::Env::from_pairs([("TMPDIR", dir.path().to_str().unwrap())])
                .with_uid(uid),
        );
        assert!(
            xdg.runtime_dir().diagnostic.is_some(),
            "the fallback is taken"
        );
        let error = Runtime::resolve_in(&xdg, None, Serve::Fake).unwrap_err();
        assert_eq!(error.code.as_str(), "DAEMON_004");
        assert_eq!(
            error.fix,
            Some(humanitl_config::private_dir::own_runtime_dir_fix())
        );

        let runtime = dir.path().join("run");
        fs::create_dir(&runtime).unwrap();
        std::os::unix::fs::symlink(&fallback, runtime.join("humanitl")).unwrap();
        let xdg = XdgPaths::new(humanitl_config::Env::from_pairs([(
            "XDG_RUNTIME_DIR",
            runtime.to_str().unwrap(),
        )]));
        let error = Runtime::resolve_in(&xdg, None, Serve::Fake).unwrap_err();
        assert_eq!(error.code.as_str(), "DAEMON_004");
        assert_eq!(error.fix, None);
    }

    /// Ein Symlink an der Stelle des eigenen Laufzeitverzeichnisses, etwa im
    /// Rückfall unter `/tmp` von einem anderen Konto gelegt, wird abgewiesen
    /// und nicht verfolgt (HUM-212).
    #[test]
    fn a_symlink_in_place_of_the_daemons_own_directory_is_daemon_004() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("elsewhere");
        fs::create_dir(&target).unwrap();
        fs::set_permissions(&target, Permissions::from_mode(0o755)).unwrap();
        let own = dir.path().join("humanitl");
        std::os::unix::fs::symlink(&target, &own).unwrap();

        let error = Runtime::at(own.join("daemon.sock"), DirOwner::Daemon).unwrap_err();

        assert_eq!(error.code.as_str(), "DAEMON_004");
        assert!(error.why.contains("symlink"), "{}", error.why);
        assert_eq!(mode_of(&target), 0o755, "the link target is not touched");
    }

    #[test]
    fn a_socket_path_too_long_for_sun_path_is_refused_before_anything_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("x".repeat(120));

        let error = Runtime::at(deep.join("d.sock"), DirOwner::User).unwrap_err();

        assert_eq!(error.code.as_str(), "CONFIG_003");
        // 107 unter Linux, 103 unter macOS: die Grenze ohne die Null (HUM-312).
        assert!(
            error.why.contains(&(SUN_PATH_MAX - 1).to_string()),
            "{}",
            error.why
        );
        assert!(!deep.exists(), "nothing may be created for a refused path");

        let error = Runtime::at(deep.join("daemon.sock"), DirOwner::Daemon).unwrap_err();
        if cfg!(target_os = "macos") {
            // Dort gibt es kein `/run/user`, das der Vorschlag nennen könnte
            // (HUM-372).
            assert_eq!(error.fix, None);
        } else {
            assert!(
                matches!(error.fix, Some(FixAction::SetEnv { ref key, .. }) if key == "XDG_RUNTIME_DIR")
            );
        }
        assert!(!deep.exists());
    }

    #[test]
    fn a_live_socket_is_daemon_003_and_a_stale_one_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("d.sock");

        assert!(
            free_socket(&socket, ADVICE_DAEMON_SOCKET).is_ok(),
            "nothing there, nothing to do"
        );

        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let error = free_socket(&socket, ADVICE_DAEMON_SOCKET).unwrap_err();
        assert_eq!(error.code.as_str(), "DAEMON_003");
        assert_eq!(error.title, "Socket bereits belegt");
        assert!(error.why.contains("--socket"), "{}", error.why);
        assert!(socket.exists(), "a living socket is left alone");

        drop(listener);
        // Die Datei bleibt nach dem Schließen liegen; niemand hört mehr zu.
        assert!(socket.exists());
        assert!(free_socket(&socket, ADVICE_DAEMON_SOCKET).is_ok());
        assert!(!socket.exists(), "a stale socket is removed");
    }

    #[test]
    fn a_directory_that_cannot_be_created_is_daemon_004() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("not-a-directory");
        fs::write(&file, b"").unwrap();

        let error = Runtime::at(file.join("sub").join("d.sock"), DirOwner::User).unwrap_err();

        assert_eq!(error.code.as_str(), "DAEMON_004");
        assert_eq!(
            error.title,
            "Laufzeitverzeichnis oder Socket nicht anlegbar"
        );
        assert!(
            error.why.contains("create the runtime directory"),
            "{}",
            error.why
        );
    }

    #[test]
    fn a_bare_file_name_lives_in_the_working_directory() {
        let runtime = Runtime::beside("d.sock".into());
        assert_eq!(runtime.dir, Path::new("."));
        assert_eq!(runtime.token, Path::new("./token"));
        assert_eq!(runtime.socket, Path::new("d.sock"));
    }

    /// Eine Sitzung, wie `load_rules` sie sieht: eigenes Konfigurations-
    /// verzeichnis, eine `rules.yaml` des Nutzers, ein Sprachmodell im LAN.
    fn session_with(
        user_rules: &str,
    ) -> (
        tempfile::TempDir,
        XdgPaths,
        humanitl_config::Resolved,
        SessionId,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let config_home = dir.path().join("config");
        let xdg = XdgPaths::new(Env::default().with(
            "XDG_CONFIG_HOME",
            config_home.to_str().expect("a utf-8 path"),
        ));
        fs::create_dir_all(xdg.config_dir()).unwrap();
        fs::write(xdg.rules_path(), user_rules).unwrap();

        let mut config = Config::default();
        config.llm.endpoint = Some("http://ollama.lan:11434".parse().unwrap());
        let resolved = humanitl_config::Resolved {
            config,
            origins: std::collections::BTreeMap::new(),
            beneath: std::collections::BTreeMap::new(),
            profiles: Vec::new(),
            diagnostics: Vec::new(),
        };
        (dir, xdg, resolved, SessionId::new())
    }

    /// Der Schlüssel einer Inferenz-Anfrage an das Sprachmodell der Sitzung.
    fn llm_key<'a>(host: &'a HostName, method: &'a Method) -> RequestKey<'a> {
        RequestKey::new(host, method, "/v1/chat/completions", Scheme::Http, 11434)
    }

    /// Der echte Ladeweg: Auch eine Regel des Nutzers über jeden Host trifft
    /// nicht vor der Durchreiche zum Sprachmodell.
    ///
    /// Das ist der Fehler aus HUM-104, gemessen an der Funktion, die der Daemon
    /// beim Start wirklich ruft — nicht an einem Regelsatz, den der Test selbst
    /// zusammenstellt. `block host "**"` ist die Regel, die das Profil
    /// `llm-only` mitbringt.
    #[test]
    fn load_rules_evaluates_the_passthrough_before_every_rule_of_the_user() {
        for action in ["block", "allow"] {
            let user = format!(
                "version: 1\nrules:\n  - action: {action}\n    match: {{ host: \"**\" }}\n"
            );
            let (_dir, xdg, resolved, session) = session_with(&user);

            let store = load_rules(&xdg, &resolved, session);
            let snapshot = store.snapshot();
            let set = snapshot.read().expect("the snapshot");

            let host = HostName::parse("ollama.lan").expect("a host");
            let verdict = set.evaluate(&llm_key(&host, &Method::POST), Timestamp::now(), session);
            let Verdict::Matched { rule, .. } = verdict else {
                panic!("`{action} host \"**\"` swallowed the passthrough: {verdict:?}");
            };
            assert!(
                set.is_passthrough_llm(rule),
                "the flow has to carry DecisionSource::Passthrough and the LLM_005 warning"
            );

            // Und die Durchreiche steht dabei nicht vor der Regel des Nutzers,
            // sondern in der Gruppe der mitgelieferten Regeln dahinter: Ihren
            // Vorrang trägt sie an sich selbst.
            let listed = store.list();
            let user_at = listed
                .iter()
                .position(|stored| stored.origin == Origin::User)
                .expect("the rule of the user is in the list");
            let passthrough_at = listed
                .iter()
                .position(|stored| stored.rule.passthrough_llm)
                .expect("the passthrough is in the list");
            assert!(user_at < passthrough_at);
        }
    }

    /// HUM-027 bleibt: Eine eigene Regel überstimmt eine mitgelieferte.
    ///
    /// `models.dev` steht in `rules/default.yaml` als `block`; die Regel des
    /// Nutzers erlaubt denselben Host und muss gewinnen. Löschen kann er die
    /// mitgelieferte nicht (`RULES_010`), also ist das der einzige Weg.
    #[test]
    fn load_rules_lets_a_user_rule_override_a_bundled_one() {
        let user = "version: 1\nrules:\n  - action: allow\n    match: { host: \"models.dev\" }\n";
        let (_dir, xdg, resolved, session) = session_with(user);

        let store = load_rules(&xdg, &resolved, session);
        let snapshot = store.snapshot();
        let set = snapshot.read().expect("the snapshot");

        let bundled = store
            .list()
            .into_iter()
            .find(|stored| stored.origin == Origin::Bundled && stored.rule.action == Action::Block)
            .expect("the bundled set blocks something");
        assert!(bundled.rule.bundled);

        let host = HostName::parse("models.dev").expect("a host");
        let key = RequestKey::new(&host, &Method::GET, "/api.json", Scheme::Https, 443);
        assert_eq!(
            set.evaluate(&key, Timestamp::now(), session).action(),
            Action::Allow,
            "the rule of the user decides, the bundled one below it does not"
        );
    }

    #[test]
    fn fix_hints_are_one_line() {
        assert_eq!(fix_hint(None), None);
        assert_eq!(
            fix_hint(Some(&FixAction::SetEnv {
                key: "XDG_RUNTIME_DIR".to_owned(),
                value: "/run/user/1000".to_owned(),
            })),
            Some("export XDG_RUNTIME_DIR=/run/user/1000".to_owned())
        );
        assert_eq!(
            fix_hint(Some(&FixAction::CopyCommand(
                "humanitl daemon status".to_owned()
            ))),
            Some("humanitl daemon status".to_owned())
        );
        assert_eq!(
            fix_hint(Some(&FixAction::InstallService)),
            Some("install_service".to_owned())
        );
    }

    // -----------------------------------------------------------------------
    // `--allow-test-ca` und `resolver.test_ca` (HUM-087)
    // -----------------------------------------------------------------------

    /// Eine echte CA in einem Wegwerf-Verzeichnis; ihr `ca.crt` ist das PEM,
    /// auf das `resolver.test_ca` in diesen Tests zeigt.
    fn a_root() -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let store = humanitl_proxy::ca::CaStore::load_or_create(&tmp.path().join("ca")).unwrap();
        let path = store.cert_path();
        (tmp, path)
    }

    fn resolver_with(test_ca: Option<std::path::PathBuf>) -> ResolverConfig {
        ResolverConfig {
            test_ca,
            ..ResolverConfig::default()
        }
    }

    #[test]
    fn a_daemon_without_the_key_and_without_the_flag_says_nothing() {
        // Der Normalfall. Keine Wurzel, kein Befund: Wer nie eine Testwurzel
        // gesetzt hat, soll darüber auch nichts lesen müssen.
        let result = test_ca_roots(false, &resolver_with(None)).unwrap();
        assert!(result.roots.is_empty());
        assert!(result.note.is_none(), "{:?}", result.note);
    }

    #[test]
    fn test_ca_without_the_flag_is_ignored() {
        // Die Hälfte, die zählt: Ein Projekt kann sich das Vertrauen nicht
        // selbst geben. Der Schlüssel steht, die Datei ist gültig, und ohne
        // das Flag bleibt die Wurzelliste trotzdem leer.
        let (_tmp, path) = a_root();
        let result = test_ca_roots(false, &resolver_with(Some(path))).unwrap();
        assert!(
            result.roots.is_empty(),
            "resolver.test_ca alone must not trust anything"
        );
        let note = result
            .note
            .expect("the daemon has to say that the key is idle");
        assert_eq!(note.code, codes::CONFIG_011);
        assert_eq!(note.severity, Severity::Warning);
        assert!(note.why.contains("--allow-test-ca"), "{}", note.why);
        assert_eq!(
            note.fix,
            Some(FixAction::CopyCommand(
                "humanitld --allow-test-ca".to_owned()
            ))
        );
    }

    #[test]
    fn the_flag_without_the_key_says_so() {
        // Die andere Hälfte, damit ein Testlauf nicht schweigend ohne die
        // Wurzel fährt, die sein Autor gemeint hat.
        let result = test_ca_roots(true, &resolver_with(None)).unwrap();
        assert!(result.roots.is_empty());
        let note = result.note.expect("a flag without a key is worth a word");
        assert_eq!(note.code, codes::CONFIG_011);
        assert_eq!(note.severity, Severity::Warning);
        assert!(note.why.contains("resolver.test_ca"), "{}", note.why);

        // Und der Rat zeigt in die Richtung, in der es schiefsteht: Wer das
        // Flag schon getippt hat, dem fehlt der Schlüssel, nicht der Befehl.
        // Ein `CopyCommand("humanitld --allow-test-ca")` wäre hier die
        // Aufforderung, genau das noch einmal zu tun, was gerade getan wurde.
        // Den Pfad kennt nur der Mensch; der Rat steht deshalb im Satz und
        // nicht als `ChangeSetting`, dessen Wert eine Anleitung wäre (HUM-507).
        assert_eq!(note.fix, None);
        assert!(
            note.why
                .contains("Set resolver.test_ca to the absolute path"),
            "{}",
            note.why
        );
    }

    #[test]
    fn a_table_of_fixed_names_is_announced_with_its_names() {
        let mut resolver = ResolverConfig::default();
        resolver
            .overrides
            .insert("registry.npmjs.test".to_owned(), "127.0.0.1".to_owned());
        resolver
            .overrides
            .insert("pypi.test".to_owned(), "127.0.0.2".to_owned());

        let note = announce_overrides(&resolver).expect("a non-empty table says so");

        assert_eq!(note.code, codes::CONFIG_016);
        assert_eq!(note.severity, Severity::Warning);
        assert!(note.why.contains("registry.npmjs.test"), "{}", note.why);
        assert!(note.why.contains("pypi.test"), "{}", note.why);
        assert!(
            note.why.contains('2'),
            "the count belongs in it: {}",
            note.why
        );
        // Der Wert, der die Tabelle leert, so, wie `config set` ihn nimmt
        // (HUM-507).
        let Some(FixAction::ChangeSetting { key, value }) = note.fix else {
            panic!("the way out is the setting itself: {:?}", note.fix);
        };
        assert_eq!((key.as_str(), value.as_str()), ("resolver.overrides", "{}"));
        humanitl_config::value::check_setting(&key, &value).expect("config set takes it");
    }

    #[test]
    fn an_empty_table_of_fixed_names_says_nothing() {
        assert!(announce_overrides(&ResolverConfig::default()).is_none());
    }

    #[test]
    fn the_two_halves_get_two_different_fixes() {
        // Die beiden Fälle von `CONFIG_011` nebeneinander, damit ein Vertauschen
        // der Zweige auffällt und nicht nur der geteilte Code geprüft wird.
        let (_tmp, path) = a_root();
        let key_without_flag = test_ca_roots(false, &resolver_with(Some(path)))
            .unwrap()
            .note
            .expect("a key without the flag says so");
        let flag_without_key = test_ca_roots(true, &resolver_with(None))
            .unwrap()
            .note
            .expect("a flag without the key says so");

        assert_eq!(key_without_flag.code, flag_without_key.code);
        assert_ne!(
            key_without_flag.fix, flag_without_key.fix,
            "two directions, two ways out"
        );
        assert!(
            matches!(key_without_flag.fix, Some(FixAction::CopyCommand(_))),
            "what is missing is the flag on the command line: {:?}",
            key_without_flag.fix
        );
        assert!(
            flag_without_key.fix.is_none() && flag_without_key.why.contains("Set resolver.test_ca"),
            "what is missing is the key in the configuration, named in the text: \
             {flag_without_key:?}"
        );
    }

    #[test]
    fn a_readable_test_ca_becomes_one_root() {
        let (_tmp, path) = a_root();
        let result = test_ca_roots(true, &resolver_with(Some(path.clone()))).unwrap();
        assert_eq!(
            result.roots.len(),
            1,
            "the file holds exactly one certificate"
        );
        assert!(result.note.is_none(), "{:?}", result.note);

        // Und es ist genau dieses Zertifikat und nicht irgendeines: Der
        // Vergleich ist die DER-Form der Datei.
        let expected = humanitl_proxy::roots_from_pem(&fs::read(&path).unwrap());
        assert_eq!(result.roots, expected);
    }

    #[test]
    fn two_certificates_in_one_file_become_two_roots() {
        // Eine Kette ist eine gewöhnliche Form für eine Testwurzel. Wer nur
        // den ersten Block läse, vertraute der Hälfte der Datei.
        let (_first, a) = a_root();
        let (_second, b) = a_root();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("chain.pem");
        let mut pem = fs::read_to_string(&a).unwrap();
        pem.push_str(&fs::read_to_string(&b).unwrap());
        fs::write(&path, pem).unwrap();

        let result = test_ca_roots(true, &resolver_with(Some(path))).unwrap();
        assert_eq!(result.roots.len(), 2);
    }

    #[test]
    fn an_unusable_test_ca_refuses_the_start() {
        // Drei Wege, unbrauchbar zu sein, und alle drei enden im selben Abbruch:
        // Ein Daemon, der eine Testwurzel zugesagt bekommt und keine hat, ist
        // schlimmer als einer, der gar nicht erst startet.
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("nowhere.pem");
        let empty = tmp.path().join("empty.pem");
        fs::write(&empty, b"").unwrap();
        let garbage = tmp.path().join("garbage.pem");
        fs::write(&garbage, b"this is not a certificate\n").unwrap();
        let directory = tmp.path().join("a-directory");
        fs::create_dir(&directory).unwrap();

        for path in [missing, empty, garbage, directory] {
            let error = test_ca_roots(true, &resolver_with(Some(path.clone())))
                .expect_err("an unusable root must stop the start");
            assert_eq!(error.code, codes::CONFIG_010, "for {}", path.display());
            assert_eq!(error.severity, Severity::Error);
            assert!(
                error.why.contains(&path.display().to_string()),
                "the why has to name the path: {}",
                error.why
            );
            let Some(FixAction::CopyCommand(command)) = error.fix else {
                panic!(
                    "the fix has to be a command a person can paste: {:?}",
                    error.fix
                );
            };
            assert!(command.starts_with("openssl x509 -in "), "{command}");
        }
    }

    #[test]
    fn a_relative_test_ca_is_refused_before_it_is_read() {
        // Der Pfad entscheidet, welcher Wurzel vertraut wird. Ein relativer
        // ließe das Arbeitsverzeichnis des Starts mitentscheiden, und das ist
        // im Alltag das Projektverzeichnis. Abgelehnt wird deshalb, bevor
        // irgendetwas gelesen wird.
        for relative in ["ca.pem", "./ca.pem", "../ca.pem", "certs/ca.pem"] {
            let error = test_ca_roots(true, &resolver_with(Some(relative.into())))
                .expect_err("a relative path must stop the start");
            assert_eq!(error.code, codes::CONFIG_012, "for {relative}");
            assert_eq!(error.severity, Severity::Error);
            assert!(error.why.contains(relative), "{}", error.why);
            assert!(
                error.why.contains("absolute"),
                "the why has to say what is wrong with the path: {}",
                error.why
            );
            // Der Rat steht im Satz; ein `ChangeSetting` mit einer Anleitung
            // als Wert nähme `config set` nicht (HUM-507).
            assert!(
                error.why.contains("/etc/humanitl/test-ca.crt"),
                "{}",
                error.why
            );
            assert_eq!(error.fix, None);
        }
    }

    #[test]
    fn a_relative_path_is_refused_even_when_that_file_is_a_valid_root() {
        // Der Unterschied zu `an_unusable_test_ca_refuses_the_start`: Hier ist
        // die Datei tadellos. Abgelehnt wird nicht ihr Inhalt, sondern dass
        // erst das Arbeitsverzeichnis bestimmen würde, welche Datei gemeint
        // ist. `CONFIG_012` und nicht `CONFIG_010` sagt genau das.
        let (tmp, absolute) = a_root();
        let name = absolute
            .file_name()
            .expect("the certificate has a file name");
        let relative = std::path::Path::new(".").join(name);

        let error = test_ca_roots(true, &resolver_with(Some(relative)))
            .expect_err("a relative path must stop the start");
        assert_eq!(error.code, codes::CONFIG_012);

        // Und derselbe Inhalt unter seinem absoluten Pfad wird angenommen: Der
        // Test misst die Regel und nicht ein kaputtes Zertifikat.
        let ok = test_ca_roots(true, &resolver_with(Some(absolute))).expect("the same file");
        assert_eq!(ok.roots.len(), 1);
        drop(tmp);
    }

    #[test]
    fn the_endpoint_probe_is_rebuilt_only_for_a_test_root() {
        // Ohne zusätzliche Wurzel bleibt die Probe stehen, die `IpcServer::new`
        // gebaut hat: Der Normalfall läuft an dieser Funktion vorbei, und der
        // Daemon hat weiterhin genau eine Probe.
        let config = Config::default();
        assert!(probe_with_roots(&config, &[]).unwrap().is_none());

        // Mit einer Wurzel entsteht die zweite, damit Probe und
        // Weiterleitungspfad dieselben Anker haben.
        let (_tmp, path) = a_root();
        let roots = test_ca_roots(true, &resolver_with(Some(path)))
            .unwrap()
            .roots;
        assert!(probe_with_roots(&config, &roots).unwrap().is_some());
    }

    #[test]
    fn no_connection_stack_of_this_binary_starts_with_an_empty_root_list() {
        // Das Akzeptanzkriterium als Test und nicht als Zeile in einem
        // Dokument: Beide Stapel dieses Binaries — der des Proxys und der der
        // Endpunkt-Probe — nehmen ihre Wurzeln aus einer Variablen. Wer einen
        // davon auf eine fest leere Liste zurückdreht, hätte sonst weiter eine
        // Startzeile mit `roots=1` und einen Proxy, der der Datei nicht
        // vertraut; kein Laufzeittest dieses Binaries träfe das.
        //
        // Gelesen wird nur der Teil vor dem Testmodul, sonst zählte dieser
        // Kommentar mit.
        let source = include_str!("main.rs");
        let production = source
            .split_once("\n#[cfg(test)]\nmod tests {")
            .map_or(source, |(head, _)| head);

        // Ohne Leerraum verglichen, damit es egal ist, wie `rustfmt` einen
        // Aufruf umbricht.
        let compact: String = production.split_whitespace().collect();

        assert!(
            !compact.contains("trust_system_store,&[]"),
            "a stack with a hard-coded empty root list ignores --allow-test-ca"
        );
        assert_eq!(
            compact
                .matches("ClientTls::configured(config.tls.trust_system_store,")
                .count(),
            1,
            "the endpoint probe takes its anchors from tls.trust_system_store (HUM-257)"
        );
        // Der Stapel des Proxys entsteht seit HUM-511 in
        // `Upstream::from_config`, das die Anker ebenso aus
        // `tls.trust_system_store` nimmt, samt `extra_roots`.
        assert_eq!(
            compact
                .matches("Upstream::from_config(config,Arc::clone(resolver),extra_roots,")
                .count(),
            1,
            "the proxy handler builds its stack from the configuration with the extra roots"
        );
        assert_eq!(
            production.matches("ClientTls::new(").count(),
            0,
            "a stack with fixed anchors would ignore the opt-out or the system store (HUM-257)"
        );
        assert_eq!(
            production.matches("with_llm_probe(").count(),
            1,
            "the probe rebuilt with the test root has to reach the server; a probe nobody \
             attaches is the defect this issue fixes"
        );
    }

    /// Ein Dienst, der sich ohne Sitzung verabschiedet, endet wie nach
    /// einem Signal, und sein Grund steht danach in `daemon.stopped`
    /// (HUM-284). Ohne Abschied endet nichts.
    #[tokio::test]
    async fn a_retired_service_ends_with_its_reason() {
        let paths =
            humanitl_config::Paths::new(humanitl_config::Env::from_pairs([("HOME", "/home/u")]));
        let sandbox = humanitl_ipc::SandboxService::new(
            humanitl_ipc::session::SessionResolver::for_config(paths, Config::default()),
            SessionId::nil(),
            humanitl_ipc::sandbox::SandboxPorts::none(),
        );
        let (signal, reason) = super::shutdown_with_reason(Some(super::retirement(
            &super::systemd::Socket::Bind,
            &sandbox,
        )));
        let mut signal = Box::pin(signal);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), &mut signal)
                .await
                .is_err(),
            "nothing retired, nothing ends"
        );
        assert!(sandbox.retire_if_idle(), "no session holds it");
        tokio::time::timeout(std::time::Duration::from_secs(5), signal)
            .await
            .expect("the retirement ends the wait without a signal");
        assert_eq!(super::stop_reason_of::<()>(&Ok(()), &reason), "retired");
    }

    /// Das Signal schiebt den Riegel vor, und zwar bevor die Aufgabe läuft
    /// (HUM-142).
    ///
    /// Die Reihenfolge ist die Aussage: Zwischen dem Signal und dem ersten
    /// Griff des Abschieds klingt der gRPC-Dienst aus, und eine Verbindung,
    /// die dort noch offen ist, könnte in genau dieser Lücke eine Sandbox
    /// starten. Der Test läuft auf einem Faden; die abgesetzte Aufgabe ist
    /// deshalb nachweislich noch nicht gelaufen, wenn die Zusicherung greift.
    #[tokio::test]
    async fn the_signal_bars_a_new_sandbox_before_the_farewell_task_runs() {
        let paths =
            humanitl_config::Paths::new(humanitl_config::Env::from_pairs([("HOME", "/home/u")]));
        let sandbox = humanitl_ipc::SandboxService::new(
            humanitl_ipc::session::SessionResolver::for_config(paths, Config::default()),
            SessionId::nil(),
            humanitl_ipc::sandbox::SandboxPorts::none(),
        );
        assert!(!sandbox.is_leaving(), "nothing has happened yet");

        let (signal, farewell) = super::signal_that_ends_the_sandbox(async {}, sandbox.clone());
        signal.await;

        assert!(
            sandbox.is_leaving(),
            "the signal itself bars the next start; waiting for the task would leave a window"
        );
        // Und die Aufgabe gibt es wirklich; sie wird hier nur nicht gebraucht.
        let task = farewell.await.expect("the signal handed over its task");
        task.await.expect("the farewell ends");
    }

    /// Eine blockierende Aufgabe ohne Ende hält den Daemon nicht mehr auf
    /// (HUM-142).
    ///
    /// Das ist der gemessene Hänger vom 2026-09-07 im Kleinen: `wait` auf ein
    /// Kind der Sandbox ist eine blockierende Aufgabe, und die Laufzeit wartet
    /// beim Fallenlassen ohne Frist auf sie. Der Test stellt sicher, dass die
    /// Aufgabe wirklich läuft (sonst prüfte er nur eine leere Laufzeit), misst
    /// dann die Frist und verlangt den Befund dazu: Eine Frist, die niemand
    /// nennt, ist wieder ein Ende ohne Meldung.
    #[test]
    fn a_blocking_task_without_an_end_does_not_hold_the_daemon() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (never_tx, never_rx) = std::sync::mpsc::channel::<()>();
        runtime.spawn_blocking(move || {
            let _ = started_tx.send(());
            // Wartet auf ein Ereignis, das nie kommt — wie `wait` auf ein Kind,
            // das niemand erschlagen hat. Die Frist oben deckelt es; die zehn
            // Sekunden hier sind nur die Notbremse, damit kein Faden bleibt.
            let _ = never_rx.recv_timeout(Duration::from_secs(10));
            drop(never_tx);
        });
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the blocking task really runs");

        let grace = Duration::from_millis(200);
        let started = std::time::Instant::now();
        let overdue = shutdown_runtime(runtime, grace);
        let took = started.elapsed();

        assert!(
            took < Duration::from_secs(2),
            "the deadline ends the waiting; it took {took:?}"
        );
        assert!(took >= grace, "the deadline belongs to the tasks: {took:?}");
        let diagnostic = overdue.expect("a deadline that was reached has to be said");
        assert_eq!(diagnostic.code.as_str(), "DAEMON_009");
        assert!(
            diagnostic.why.contains("0.2 s"),
            "the finding names the deadline: {}",
            diagnostic.why
        );
        assert!(
            diagnostic.why.contains("dropped"),
            "the finding says what happened to the tasks: {}",
            diagnostic.why
        );
    }

    /// Ohne eine Aufgabe, die hängt, endet das Warten vor der Frist und es
    /// gibt nichts zu melden.
    #[test]
    fn a_runtime_whose_tasks_are_done_says_nothing() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.spawn_blocking(|| ());
        let started = std::time::Instant::now();
        let overdue = shutdown_runtime(runtime, Duration::from_secs(5));
        assert!(overdue.is_none(), "nothing was overdue");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "it did not wait out the deadline"
        );
    }

    /// Der Vorschlag für ein unbrauchbares CA-Zertifikat nennt den Pfad aus
    /// seinen Bytes (HUM-215).
    #[test]
    fn an_unusable_certificate_is_named_from_its_bytes() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt as _;

        assert_eq!(
            super::unusable(Path::new("/etc/My CA/ca.pem"), "broken").fix,
            Some(FixAction::CopyCommand(
                "openssl x509 -in '/etc/My CA/ca.pem' -noout -subject".to_owned()
            ))
        );
        assert_eq!(
            super::unusable(Path::new(OsStr::from_bytes(b"/etc/c\xff.pem")), "broken").fix,
            Some(FixAction::CopyCommand(
                r"openssl x509 -in $'/etc/c\xff.pem' -noout -subject".to_owned()
            ))
        );
    }

    /// Der Aufbau, den `humanitl daemon install` aus einem `AppImage`
    /// kopiert: `bin/humanitld` und daneben `share/humanitl/catalog/`
    /// (HUM-165). Von dort aus findet der Daemon seinen Katalog.
    #[test]
    fn the_catalog_next_to_bin_is_found_from_the_daemon() {
        let copy = tempfile::tempdir().expect("a temporary directory");
        let bin = copy.path().join("bin");
        let catalog = copy.path().join("share/humanitl/catalog");
        std::fs::create_dir_all(&bin).expect("bin/");
        std::fs::create_dir_all(&catalog).expect("the catalog directory");
        std::fs::write(bin.join("humanitld"), b"").expect("the daemon");
        std::fs::write(catalog.join(humanitl_catalog::DOMAINS_FILE), b"").expect("the catalog");

        let found = super::tree_catalog(&bin.join("humanitld")).expect("a candidate");
        assert_eq!(found, catalog);
        assert!(found.join(humanitl_catalog::DOMAINS_FILE).is_file());

        // Und `catalog_dir` fragt genau diesen Kandidaten, nach dem eigenen
        // Datenordner und dem Paketpfad, vor dem Arbeitsbaum.
        let xdg = XdgPaths::new(humanitl_config::Env::from_pairs([(
            "XDG_DATA_HOME",
            copy.path().join("data").display().to_string(),
        )]));
        let candidates = super::catalog_candidates(&xdg, Some(&bin.join("humanitld")));
        assert_eq!(candidates.get(2), Some(&catalog), "{candidates:?}");
    }
}

#[cfg(test)]
mod scanner_wiring_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_core::http::HeaderValue;
    use humanitl_core::{Authority, HeaderName, HostName, HttpRequest, Method, Scheme};
    use humanitl_recorder::{Recorder, RecorderSettings};

    use super::{Config, build_scanner};

    /// Der Daemon baut den Scanner mit den Masken der Aufzeichnung. Ein
    /// Schlüssel, den der Start erst danach mit `mask_secret` einträgt, ist
    /// damit im selben Scanner ein Fund, sobald er an einen fremden Host geht,
    /// und an seinem eigenen Ziel in `Authorization` keiner (HUM-140, Review).
    #[test]
    fn the_scanner_sees_a_key_the_recorder_masks_after_it_was_built() {
        const KEY: &str = "local-key-0123456789abcdef";
        let dir = tempfile::tempdir().unwrap();
        let recorder = Recorder::open(
            &dir.path().join("humanitl.db"),
            &dir.path().join("blobs"),
            RecorderSettings::default(),
        )
        .unwrap();
        let scanner = build_scanner(&Config::default(), recorder.masks()).unwrap();
        recorder.mask_secret(KEY, Some("192.168.1.20:11434"));

        let to = |host: &str, port: u16| {
            let mut request = HttpRequest::new(
                Method::POST,
                Scheme::Http,
                Authority::new(HostName::parse(host).unwrap(), port),
                "/v1/chat/completions",
            );
            request.headers.insert(
                HeaderName::from_static("authorization"),
                HeaderValue::from_str(&format!("Bearer {KEY}")).unwrap(),
            );
            request
        };
        let foreign = scanner.scan(&to("evil.example", 80), &[]).findings;
        assert!(
            foreign.iter().any(|f| f.kind.as_str() == "api_key"),
            "{foreign:?}"
        );
        assert!(
            scanner
                .scan(&to("192.168.1.20", 11434), &[])
                .findings
                .is_empty()
        );
    }
}
