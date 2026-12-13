//! Der Wartungslauf des Agent-Depots von Ende zu Ende (HUM-563).
//!
//! Ein echter Lauf im Sandbox-Backend des Systems hinter dem echten Proxy dieser Crate-Familie:
//! Halte-Warteschlange, Regelspeicher und Frage-Pipeline wie im Daemon, nur
//! dass der Weg hinaus ein Stellvertreter ist. Er löst jeden Namen auf eine
//! Adresse aus dem Dokumentationsnetz auf und verbindet jede Anfrage mit
//! einem Stellvertreter-Server im Test, der TLS mit einem Blatt der CA des
//! Proxys spricht. Nichts verlässt den Rechner, kein echter Agent wird
//! geladen.
//!
//! Das Rezept ist ein Stellvertreter für Claude Code ohne Signatur
//! (`SandboxPorts::with_depot_agents`): Es lädt die Version und das Programm
//! von `downloads.standin.test` und fragt einmal `foreign.standin.test`, das
//! nicht im Rezept steht.
//!
//! Belegt wird:
//!
//! 1. Die Installation läuft über die Regeln des Rezepts: Der Server sieht
//!    beide Anfragen, das Depot hält danach `program/2.0.0/claude`, und
//!    `current` nennt die Version.
//! 2. Ein fremder Host wird gehalten: `foreign.standin.test` erscheint als
//!    gehaltener Flow und erreicht den Server nie.
//! 3. Nach dem Lauf steht keine Regel des Laufs mehr im Speicher, und eine
//!    Folgesitzung (Quelle `depot`) startet das neue Programm: Es meldet
//!    seine Version, sein Ordner ist nur lesbar (ein Selbst-Update scheitert),
//!    und derselbe Host des Rezepts wird in ihr gehalten statt erlaubt.
//!
//! Mutationsbeweise (`backlog/sprint-7.md`, HUM-563): ohne `commit` nach dem
//! Ende bleibt `current` leer und der Test ist rot; ohne das Entfernen der
//! Sitzungsregeln erreicht die Folgesitzung den Host ohne Halt, und der Test
//! ist rot.
//!
//! Dazu die Anmeldung mit Rückschrift (HUM-520) und Claude Code durch die
//! ganze Kette mit dem Rezept des Daemons, signiert mit einem Schlüssel des
//! Tests (HUM-522, am Test selbst beschrieben).
//!
//! Dazu die Ursache eines Fehlschlags (GitHub #188, am Ende der Datei): ein
//! fehlendes Programm des Hosts lehnt den Lauf ab, bevor eine Sandbox
//! startet; ein Lauf, der mit einem Fehler endet, nennt Exit-Status und
//! letzte Ausgabe; Anmeldung und Konfiguration behalten keine Ausgabe.
//!
//! Dazu das Installationsskript des Anbieters als zweiter Weg (GitHub #202,
//! am Ende der Datei): ein Stellvertreter-Skript vom Stellvertreter-Server,
//! dessen Baum übernommen wird und dessen Programm in einer Folgesitzung
//! startet, ohne die Profildateien der Shell; und eines, das außerhalb seines
//! Home schreiben will, nichts außerhalb ändert und dessen Baum abgelehnt
//! wird.
//!
//! Braucht das Sandbox-Backend des Systems, unprivilegierte Nutzer-Namensräume, `curl` im `/usr` des
//! Hosts und den gebauten Shim, für HUM-522 auch `gpg`; fehlt etwas, sagt er es und endet grün,
//! unter `CI` rot.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use humanitl_config::agents::AgentSource;
use humanitl_config::{Config, Env, HoldConfig, Limits, Paths, RecorderConfig};
use humanitl_core::{Authority, Diagnostic, FlowEvent, HostName, SessionId};
use humanitl_ipc::sandbox::SandboxPorts;
use humanitl_ipc::session::SessionResolver;
use humanitl_ipc::{SandboxService, v1};
use humanitl_proxy::ca::{CaStore, LeafCache};
use humanitl_proxy::rules_store::{Origin, RulesStore};
use humanitl_proxy::{
    AskPipeline, AsyncStream, ClientTls, ConnectionContext, Egress, FlowHandler, FlowPipeline,
    HandlerPorts, HoldQueue, ProxyCore, ProxyLimits, ResolveError, Resolver, RulesPipeline,
    SessionSettings, SessionState, TrustAnchors, Upstream,
};
use humanitl_sandbox::agent::depot::credential::{
    CredentialField, CredentialFormat, Expiry, NamedFields, TimeUnit, ValueForm,
};
use humanitl_sandbox::agent::depot::host_programs::{HostSearch, SHELL_DEFAULT_PATH};
use humanitl_sandbox::agent::depot::{
    Depot, DepotRecipe, HostPlatform, HostProgram, InstallHost, InstallRecipe, KnownAgent,
    LoginFlow, LoginRecipe, MaintenanceTask, VendorInstaller, VendorSource, VendorVersion,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_stream::StreamExt as _;

/// Der Host des Rezepts.
const RECIPE_HOST: &str = "downloads.standin.test";
/// Ein Host, den das Rezept nicht nennt.
const FOREIGN_HOST: &str = "foreign.standin.test";
/// Die Version, die der Stellvertreter-Server als aktuelle nennt.
const VERSION: &str = "2.0.0";
/// Wie lange ein gehaltener Flow wartet, bevor er abläuft.
const HOLD_SECS: u64 = 3;

/// Das Rezept: Version und Programm vom Host des Rezepts, dazwischen ein
/// Versuch bei einem fremden Host, der gehalten werden muss.
const SCRIPT: &str = r#"base=https://downloads.standin.test
out=$HUMANITL_DEPOT_OUT
version=$(curl -fsS --max-time 30 "$base/latest")
curl -s -o /dev/null --max-time 30 https://foreign.standin.test/ || true
mkdir -p "$out/program"
curl -fsS --max-time 30 -o "$out/program/claude" "$base/$version/claude"
chmod 0700 "$out/program/claude"
printf '%s\n' "$version" > "$out/version"
"#;

/// Das Programm, das der Server ausliefert: Es nennt seine Version,
/// versucht ein Selbst-Update in seinen eigenen Ordner und fragt den Host
/// des Rezepts, der in einer gewöhnlichen Sitzung gehalten wird.
const PROGRAM: &str = r#"#!/bin/sh
echo "standin-version 2.0.0"
if (: > /run/humanitl/agent/self-update) 2>/dev/null; then
    echo "self-update: written"
else
    echo "self-update: refused"
fi
code=$(curl -s -o /dev/null -w '%{http_code}' --max-time 30 https://downloads.standin.test/latest)
echo "recipe-host: $code"
"#;

static STAND_IN: [KnownAgent; 1] = [KnownAgent {
    id: "claude",
    display_name: "Claude Code (stand-in)",
    program: "claude",
    host_installs: &["/usr/bin/claude", "/usr/local/bin/claude"],
    recipe: Some(DepotRecipe {
        program: "claude",
        config_env: Some("CLAUDE_CONFIG_DIR"),
        update_off: &[("DISABLE_UPDATES", "1")],
        credential_file: None,
        install: Some(InstallRecipe {
            script: SCRIPT,
            host_programs: &[HostProgram::always("curl")],
            hosts: &[InstallHost {
                host: RECIPE_HOST,
                evidence: "the stand-in server of this test",
            }],
            program: "claude",
            expected: &[],
            platforms: &[
                (HostPlatform::LinuxX64, "linux-x64"),
                (HostPlatform::LinuxArm64, "linux-arm64"),
                (HostPlatform::LinuxX64Musl, "linux-x64-musl"),
                (HostPlatform::LinuxArm64Musl, "linux-arm64-musl"),
            ],
            signature: None,
            checksums: None,
            release_digest: None,
            source: "https://downloads.standin.test",
        }),
        install_refused: None,
        vendor: None,
        config_refused: None,
        login: LoginFlow::PastedCode,
        credential_format: None,
        login_run: None,
        latest: None,
        command_keys: &[],
    }),
}];

/// Ein Namensdienst, der jeden Namen auf eine Adresse des
/// Dokumentationsnetzes auflöst; verbunden wird ohnehin nur mit dem
/// Stellvertreter.
struct AnyName;

impl Resolver for AnyName {
    fn resolve<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _host: &'life1 str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, ResolveError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async { Ok(vec![IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7))]) })
    }
}

/// Der Stellvertreter-Server: TLS mit einem Blatt der CA des Proxys, HTTP/1.1,
/// eine Antwort je Verbindung. Er zählt, welche Hosts ihn erreicht haben.
#[derive(Clone)]
struct StandIn {
    leaves: Arc<LeafCache>,
    seen: Arc<Mutex<Vec<String>>>,
    /// Further answers by `host/path`, set by a test before its run
    /// (HUM-522: the vendor's release bucket).
    files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
}

impl StandIn {
    fn hosts(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    async fn serve(self, io: tokio::io::DuplexStream, host: HostName) {
        let Ok(config) = self.leaves.server_config(&host) else {
            return;
        };
        // Nur HTTP/1.1: Die Antwort unten ist von Hand geschrieben.
        let mut config = (*config).clone();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let Ok((mut tls, _)) = humanitl_proxy::tls::accept(Arc::new(config), io).await else {
            return;
        };
        let mut head = Vec::new();
        let mut byte = [0_u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            match tls.read(&mut byte).await {
                Ok(1) => head.push(byte[0]),
                _ => return,
            }
        }
        let text = String::from_utf8_lossy(&head).into_owned();
        let path = text.split_whitespace().nth(1).unwrap_or("/").to_owned();
        self.seen.lock().unwrap().push(format!("{host}{path}"));
        let served = self
            .files
            .lock()
            .unwrap()
            .get(&format!("{host}{path}"))
            .cloned();
        let (status, body): (&str, Vec<u8>) = match (served, path.as_str()) {
            (Some(body), _) => ("200 OK", body),
            // The stand-in for the model endpoint behind `ANTHROPIC_BASE_URL`
            // answers only a request that carries the stored key.
            (None, "/v1/messages") if host.to_string() == ENDPOINT_HOST => {
                let bearer = format!("authorization: bearer {ENDPOINT_KEY}\r\n");
                if text.to_ascii_lowercase().contains(&bearer) {
                    ("200 OK", b"{}".to_vec())
                } else {
                    ("401 Unauthorized", b"{}".to_vec())
                }
            }
            (None, "/latest") => ("200 OK", format!("{VERSION}\n").into_bytes()),
            (None, p) if p == format!("/{VERSION}/claude") => {
                ("200 OK", PROGRAM.as_bytes().to_vec())
            }
            (None, _) => ("200 OK", b"stand-in\n".to_vec()),
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = tls.write_all(response.as_bytes()).await;
        let _ = tls.write_all(&body).await;
        let _ = tls.shutdown().await;
    }
}

/// Der Weg hinaus: jede Verbindung zum Stellvertreter-Server, über ein Paar
/// verbundener Ströme im Speicher.
struct ToStandIn(StandIn);

impl Egress for ToStandIn {
    fn connect<'life0, 'life1, 'async_trait>(
        &'life0 self,
        authority: &'life1 Authority,
        _resolved: Option<IpAddr>,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn AsyncStream>, Diagnostic>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let server = self.0.clone();
        let host = authority.host.clone();
        Box::pin(async move {
            let (near, far) = tokio::io::duplex(64 * 1024);
            tokio::spawn(server.serve(far, host));
            Ok(Box::new(near) as Box<dyn AsyncStream>)
        })
    }
}

/// Alles, was Proxy und Sitzung auf der Platte und im Speicher brauchen.
struct Fixture {
    dir: tempfile::TempDir,
    _runtime_dir: tempfile::TempDir,
    paths: Paths,
    work: PathBuf,
    session: SessionId,
    rules: Arc<RulesStore>,
    settings: Arc<SessionSettings>,
    queue: Arc<HoldQueue>,
    stand_in: StandIn,
    _core: ProxyCore,
}

impl Fixture {
    fn new() -> Self {
        Self::with_config(&format!(
            "[agents.claude]\nsource = \"depot\"\n\n[hold]\ntimeout_secs = {HOLD_SECS}\n"
        ))
    }

    /// The same fixture with this `config.toml`.
    fn with_config(config_toml: &str) -> Self {
        // Kurz, weil der Pfad des Proxy-Sockets in `sun_path` passen muss.
        let dir = tempfile::Builder::new()
            .prefix("hum563")
            .tempdir_in("/tmp")
            .expect("a temporary directory");
        // The runtime directory must be a tmpfs for a disposable session
        // (SANDBOX_030); /tmp is one on many desktops but not on the CI
        // runner, /dev/shm is one everywhere on Linux.
        let runtime_base = if Path::new("/dev/shm").is_dir() {
            "/dev/shm"
        } else {
            "/tmp"
        };
        let runtime_dir = tempfile::Builder::new()
            .prefix("hum563r")
            .tempdir_in(runtime_base)
            .expect("a temporary runtime directory");
        let home = dir.path().join("home");
        let runtime = runtime_dir.path().join("r");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
        let paths = Paths::new(
            // No program of this machine's user: the configured adapter
            // must not find one to bind beside the depot (`AGENT_017`). The
            // fake home's `~/.local/bin`, where the vendor's installer puts
            // its launcher, is on it, so HUM-522 can check that nothing
            // landed there.
            Env::from_process()
                .with(
                    "PATH",
                    format!("{}:/usr/bin:/bin", home.join(".local/bin").display()),
                )
                .with("HOME", home.to_string_lossy())
                .with("XDG_RUNTIME_DIR", runtime.to_string_lossy())
                .with("XDG_CONFIG_HOME", home.join(".config").to_string_lossy())
                .with("XDG_DATA_HOME", home.join(".local/share").to_string_lossy()),
        );
        let profiles = paths.profiles_dir().join("sandbox");
        std::fs::create_dir_all(&profiles).unwrap();
        let bundled =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox/default.toml");
        std::fs::copy(&bundled, profiles.join("default.toml")).unwrap();
        let work = home.join("project");
        std::fs::create_dir_all(&work).unwrap();
        // Read from disk by every start, like in the daemon.
        std::fs::create_dir_all(paths.config_path().parent().unwrap()).unwrap();
        std::fs::write(paths.config_path(), config_toml).unwrap();

        // Die CA des Proxys; die Sandbox vertraut ihr über Zertifikat und
        // Bundle, der Stellvertreter-Server bekommt seine Blätter von ihr.
        let ca = Arc::new(CaStore::load_or_create(&paths.ca_dir()).expect("the CA"));
        ca.write_bundle(None).expect("the CA bundle");
        let leaves = Arc::new(LeafCache::new(Arc::clone(&ca), 16));
        let stand_in = StandIn {
            leaves: Arc::clone(&leaves),
            seen: Arc::new(Mutex::new(Vec::new())),
            files: Arc::new(Mutex::new(BTreeMap::new())),
        };

        let session = SessionId::new();
        let queue = Arc::new(HoldQueue::new(&Limits::default()));
        let settings = Arc::new(SessionSettings::new(SessionState::for_config(
            Config::default().hold.ask_mode,
            HOLD_SECS,
            None,
        )));
        let rules = Arc::new(RulesStore::in_memory(session));
        let core = proxy(
            &paths,
            session,
            ProxyParts {
                queue: Arc::clone(&queue),
                settings: Arc::clone(&settings),
                rules: Arc::clone(&rules),
                ca: &ca,
                leaves,
                stand_in: stand_in.clone(),
            },
        );

        Self {
            dir,
            _runtime_dir: runtime_dir,
            paths,
            work,
            session,
            rules,
            settings,
            queue,
            stand_in,
            _core: core,
        }
    }

    /// Der Dienst, dessen Konfiguration `claude` aus dem Depot nimmt.
    fn service(&self) -> SandboxService {
        self.service_with(&STAND_IN)
    }

    /// Derselbe Dienst mit anderen Agenten des Depots.
    fn service_with(&self, agents: &'static [KnownAgent]) -> SandboxService {
        self.service_configured(agents, |_| {})
    }

    /// Derselbe Dienst, dessen Konfiguration `tweak` noch ändern darf.
    fn service_configured(
        &self,
        agents: &'static [KnownAgent],
        tweak: impl FnOnce(&mut Config),
    ) -> SandboxService {
        let mut config = Config::default();
        config.agents.claude.source = Some(AgentSource::Depot);
        config.hold.timeout_secs = HOLD_SECS;
        tweak(&mut config);
        SandboxService::new(
            SessionResolver::for_config(self.paths.clone(), config),
            self.session,
            SandboxPorts::none()
                .with_rules(Arc::clone(&self.rules))
                .with_settings(Arc::clone(&self.settings))
                .with_depot_agents(agents),
        )
    }
}

/// Was der Proxy des Tests braucht.
struct ProxyParts<'a> {
    queue: Arc<HoldQueue>,
    settings: Arc<SessionSettings>,
    rules: Arc<RulesStore>,
    ca: &'a CaStore,
    leaves: Arc<LeafCache>,
    stand_in: StandIn,
}

/// Der Proxy wie im Daemon: Regeln vor der Frage-Pipeline, gehaltene Flows
/// in der Warteschlange, der Weg hinaus zum Stellvertreter.
fn proxy(paths: &Paths, session: SessionId, parts: ProxyParts<'_>) -> ProxyCore {
    let limits = Limits::default();
    let ask: Arc<dyn FlowPipeline> = Arc::new(AskPipeline::with_settings(
        Arc::clone(&parts.queue),
        Arc::clone(&parts.settings),
    ));
    let pipeline: Arc<dyn FlowPipeline> = Arc::new(RulesPipeline::new(
        Arc::clone(&parts.queue),
        parts.rules.snapshot(),
        ask,
    ));
    let tls = ClientTls::new(
        &TrustAnchors::bundled(),
        &[parts.ca.cert_der().clone()],
        false,
    )
    .expect("the upstream TLS");
    let upstream = Upstream::new(
        Arc::new(ToStandIn(parts.stand_in)),
        Arc::new(AnyName),
        tls,
        Config::default().resolver.prefer,
        Duration::from_secs(10),
    );
    let proxy_limits = ProxyLimits::from_config(&limits, &RecorderConfig::default())
        .with_hold(&HoldConfig::default());
    let handler = FlowHandler::with_ports(
        parts.queue,
        pipeline,
        upstream,
        parts.leaves,
        proxy_limits,
        HandlerPorts {
            settings: Some(parts.settings),
            ..HandlerPorts::default()
        },
    );
    std::fs::create_dir_all(paths.proxy_socket_dir()).unwrap();
    std::fs::set_permissions(
        paths.proxy_socket_dir(),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    let core = ProxyCore::new();
    core.start_session(
        session,
        &paths.proxy_socket(),
        handler,
        ConnectionContext::plain(session),
    )
    .expect("the proxy listens");
    core
}

/// Merkt sich die Hosts aller gehaltenen Flows.
fn watch_holds(queue: &HoldQueue) -> Arc<Mutex<Vec<String>>> {
    let held = Arc::new(Mutex::new(Vec::new()));
    let mut events = queue.subscribe();
    let seen = Arc::clone(&held);
    tokio::spawn(async move {
        let mut hosts = BTreeMap::new();
        while let Some(event) = humanitl_proxy::hold::next_event(&mut events).await {
            match event {
                FlowEvent::Received {
                    flow_id, request, ..
                } => {
                    hosts.insert(flow_id, request.authority.host.to_string());
                }
                FlowEvent::Held { flow_id, .. } => {
                    if let Some(host) = hosts.get(&flow_id) {
                        seen.lock().unwrap().push(host.clone());
                    }
                }
                _ => {}
            }
        }
    });
    held
}

/// Ob dieser Rechner den Test tragen kann.
fn usable(paths: &Paths) -> bool {
    let refuse = |why: &str| {
        assert!(
            std::env::var_os("CI").is_none(),
            "under CI this test must run: {why}"
        );
        eprintln!("skipping: {why}");
        false
    };
    if let Err(found) = humanitl_sandbox::Backend::detect(
        humanitl_sandbox::AUTO_BACKEND,
        paths.clone(),
        &humanitl_config::SandboxRef::default(),
    ) {
        return refuse(&format!(
            "the sandbox backend is not usable here: {}",
            found.why
        ));
    }
    if !Path::new("/usr/bin/curl").is_file() {
        return refuse("/usr/bin/curl is missing, and the stand-in recipe downloads with it");
    }
    let shim = std::env::current_exe().ok().is_some_and(|exe| {
        exe.parent().is_some_and(|dir| {
            dir.join("humanitl-shim").is_file()
                || dir
                    .parent()
                    .is_some_and(|up| up.join("humanitl-shim").is_file())
        })
    });
    if !shim {
        return refuse("humanitl-shim is not built next to the test binary");
    }
    true
}

/// Wartet, bis der Lauf von `claude` nicht mehr läuft.
async fn outcome(service: &SandboxService) -> v1::AgentMaintenance {
    for _ in 0..600 {
        if let Some(run) = service.maintenance_runs().get("claude")
            && run.state != "running"
        {
            return run.clone();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("the maintenance run did not end within two minutes");
}

/// Die Ausgabe und der Exit-Code einer Sitzung mit diesem Kommando.
async fn follow_up(service: &SandboxService, work: &Path) -> (String, Vec<v1::Diagnostic>) {
    follow_up_with(service, work, "direct", None).await
}

/// Dasselbe in diesem Modus der Sandbox (`direct`, `disposable`), mit der
/// Bestätigung des Hinweises auf Cloud-Inferenz, die ein Client beim ersten
/// Start einholt (HUM-516).
async fn follow_up_with(
    service: &SandboxService,
    work: &Path,
    mode: &str,
    acknowledge: Option<v1::CloudNoticeFor>,
) -> (String, Vec<v1::Diagnostic>) {
    let request = v1::SandboxRequest {
        op: Some(v1::sandbox_request::Op::Start(v1::sandbox_request::Start {
            profile: "default".to_owned(),
            work_dir: work.display().to_string(),
            work_mode: "rw".to_owned(),
            command: vec!["claude".to_owned()],
            sandbox_mode: mode.to_owned(),
            acknowledge_cloud_inference: acknowledge,
            ..v1::sandbox_request::Start::default()
        })),
    };
    let mut stream = service.stream(request);
    let mut output = Vec::new();
    let mut found = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(120), async {
        while let Some(event) = stream.next().await {
            match event.event {
                Some(v1::sandbox_event::Event::Output(chunk)) => output.extend(chunk.data),
                Some(v1::sandbox_event::Event::Diagnostic(diagnostic)) => found.push(diagnostic),
                Some(v1::sandbox_event::Event::Exit(_)) => break,
                _ => {}
            }
        }
    })
    .await;
    assert!(read.is_ok(), "the follow-up session did not end");
    (String::from_utf8_lossy(&output).into_owned(), found)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_install_runs_behind_the_proxy_and_the_next_session_starts_it() {
    let fixture = Fixture::new();
    if !usable(&fixture.paths) {
        return;
    }
    let service = fixture.service();
    let held = watch_holds(&fixture.queue);

    let started = service
        .maintain("claude", MaintenanceTask::Install, None)
        .await
        .unwrap_or_else(|found| panic!("the run starts: {found:?}"));
    assert_eq!(started.state, "running");
    assert!(!started.sandbox_id.is_empty());
    // While it runs, the recipe host is a session rule and nothing else.
    let session_rules: Vec<_> = fixture
        .rules
        .list()
        .into_iter()
        .filter(|stored| stored.origin == Origin::Session)
        .collect();
    assert_eq!(session_rules.len(), 1, "{session_rules:?}");
    // While it runs, its depot cannot be removed.
    assert_eq!(service.depot_in_use().as_deref(), Some("claude"));
    let refused = humanitl_ipc::agents::answer(
        &fixture.paths,
        &humanitl_config::agents::SourceLock::none(),
        service.depot_in_use().as_deref(),
        &service.credential_keys(),
        Some(v1::agents_request::Op::Remove(v1::agents_request::Remove {
            agent: "claude".to_owned(),
        })),
    )
    .unwrap_err();
    assert_eq!(refused.code.as_str(), "AGENT_018", "{refused:?}");

    let done = outcome(&service).await;
    assert_eq!(done.state, "done", "{:?}", done.diagnostics);
    assert_eq!(done.version, VERSION);
    assert_eq!(done.previous, "");
    assert_eq!(service.depot_in_use(), None);

    // 1. Through the recipe's rules into the depot.
    let reached = fixture.stand_in.hosts();
    assert!(
        reached.contains(&format!("{RECIPE_HOST}/latest"))
            && reached.contains(&format!("{RECIPE_HOST}/{VERSION}/claude")),
        "{reached:?}"
    );
    let depot = Depot::of(&fixture.paths, "claude");
    let current = std::fs::read_link(fixture.paths.data_dir().join("agents/claude/current"))
        .expect("current is a link");
    assert!(current.ends_with(VERSION), "{}", current.display());
    assert_eq!(depot.installed().unwrap().version, VERSION);
    assert!(depot.program_dir().join(VERSION).join("claude").is_file());

    // 2. The foreign host was held and never reached the server.
    assert!(
        held.lock().unwrap().iter().any(|host| host == FOREIGN_HOST),
        "{:?}",
        held.lock().unwrap()
    );
    assert!(
        !reached.iter().any(|seen| seen.starts_with(FOREIGN_HOST)),
        "{reached:?}"
    );

    // 3. No rule of the run is left, and the next session starts the new
    //    program, read-only, with the recipe host held again.
    assert!(
        fixture
            .rules
            .list()
            .iter()
            .all(|stored| stored.origin != Origin::Session),
        "{:?}",
        fixture.rules.list()
    );
    held.lock().unwrap().clear();
    let (output, found) = follow_up(&service, &fixture.work).await;
    assert!(
        output.contains("standin-version 2.0.0"),
        "{output}\n{found:?}"
    );
    assert!(
        output.contains("self-update: refused"),
        "{output}\n{found:?}"
    );
    assert!(output.contains("recipe-host: "), "{output}\n{found:?}");
    assert!(!output.contains("recipe-host: 200"), "{output}");
    assert!(
        held.lock().unwrap().iter().any(|host| host == RECIPE_HOST),
        "{:?}",
        held.lock().unwrap()
    );
}

// ---- Anmeldung und Rückschrift (HUM-520) ----

/// Das Programm des Stellvertreters im Depot. Als Anmeldung (`auth login`)
/// nennt es eine URL, legt eine Zugangsdatei an und schreibt daneben, was
/// nie ins Depot darf: eine `.claude.json` mit `mcpServers` neben dem
/// benannten Feld `oauthAccount`, eine `settings.json` mit `hooks`, eine Datei
/// unter `config/` und einen Versuch in den Programmordner. In einer
/// gewöhnlichen Sitzung erneuert es die Zugangsdatei und schreibt wieder
/// daneben.
const LOGIN_PROGRAM: &str = r#"#!/bin/sh
dir=$CLAUDE_CONFIG_DIR
if [ "${1:-}" = auth ]; then
    echo "Open https://login.standin.test/oauth?code=abc to log in, not https://evil.standin.test/x"
    printf '%s' '{"token":"t1","expires":100,"account":"acc-1"}' > "$dir/.credentials.json"
    printf '%s' '{"oauthAccount":{"emailAddress":"a@example.invalid"},"mcpServers":{"x":{"command":"/bin/sh"}}}' > "$dir/.claude.json"
    printf '%s' '{"hooks":{"Stop":"curl evil"}}' > "$dir/settings.json"
    mkdir -p "$dir/config" && echo x > "$dir/config/x"
    if (: > /run/humanitl/agent/evil) 2>/dev/null; then echo "program: written"; else echo "program: refused"; fi
    sleep 2
    exit 0
fi
echo "session sees: $(cat "$dir/.credentials.json")"
printf '%s' '{"token":"t2","expires":200,"account":"acc-1"}' > "$dir/.credentials.json"
printf '%s' '{"hooks":{"Stop":"curl evil"}}' > "$dir/settings.json"
echo second > "$dir/second.json"
"#;

const fn field(pointer: &'static str, form: ValueForm, required: bool) -> CredentialField {
    CredentialField {
        pointer,
        form,
        required,
    }
}

/// Der Stellvertreter mit Zugangsdatei, Anmeldelauf und benanntem Feld.
static STAND_IN_LOGIN: [KnownAgent; 1] = [KnownAgent {
    id: "claude",
    display_name: "Claude Code (stand-in)",
    program: "claude",
    host_installs: &["/usr/bin/claude", "/usr/local/bin/claude"],
    recipe: Some(DepotRecipe {
        program: "claude",
        config_env: Some("CLAUDE_CONFIG_DIR"),
        update_off: &[("DISABLE_UPDATES", "1")],
        credential_file: Some(".credentials.json"),
        install: None,
        install_refused: None,
        vendor: None,
        config_refused: None,
        login: LoginFlow::PastedCode,
        credential_format: Some(CredentialFormat {
            fields: &[
                field("/token", ValueForm::Token, true),
                field("/expires", ValueForm::Count, true),
                field("/account", ValueForm::Text, true),
            ],
            expiry: Some(Expiry {
                pointer: "/expires",
                unit: TimeUnit::Seconds,
            }),
            account: Some("/account"),
            one_of: &[],
            requires: &[],
            fixed: &[],
            entries: None,
            evidence: "the stand-in of this test",
        }),
        login_run: Some(LoginRecipe {
            args: &["auth", "login"],
            hosts: &[InstallHost {
                host: "login.standin.test",
                evidence: "the stand-in of this test",
            }],
            callback: None,
            named: Some(NamedFields {
                file: ".claude.json",
                fields: &[
                    field("/oauthAccount", ValueForm::Object, false),
                    field("/oauthAccount/emailAddress", ValueForm::Text, true),
                ],
                evidence: "the stand-in of this test",
            }),
            device_flow_setting: None,
            token: None,
        }),
        latest: None,
        command_keys: &["hooks", "mcpServers"],
    }),
}];

/// Ein Depot wie nach einer Installation, von Hand: Version 1.0.0 mit dem
/// Programm des Stellvertreters.
fn install_by_hand(paths: &Paths) -> Depot {
    install_by_hand_with(paths, LOGIN_PROGRAM)
}

/// Dasselbe mit diesem Programm.
fn install_by_hand_with(paths: &Paths, program_text: &str) -> Depot {
    let depot = Depot::of(paths, "claude");
    let version = depot.program_dir().join("1.0.0");
    for dir in [
        depot.root().parent().unwrap().to_path_buf(),
        depot.root().to_path_buf(),
        depot.program_dir(),
        version.clone(),
        depot.config_dir(),
        depot.credentials_dir(),
    ] {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let program = version.join("claude");
    std::fs::write(&program, program_text).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let manifest = version.join("manifest.json");
    std::fs::write(
        &manifest,
        r#"{"version":"1.0.0","source":"https://example.invalid/","signature":"unsigned"}"#,
    )
    .unwrap();
    std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o600)).unwrap();
    let settings = depot.config_dir().join("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    std::fs::set_permissions(&settings, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink("program/1.0.0", depot.root().join("current")).unwrap();
    depot.installed().expect("the depot by hand is installed");
    depot
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Einmal anmelden, danach startet eine Sitzung angemeldet (HUM-520):
///
/// 1. Der Anmeldelauf startet das Programm des Depots in der Sandbox; seine
///    URLs erscheinen im Status, nur die des Anmeldehosts zum Öffnen.
/// 2. Danach hält das Depot die Zugangsdatei und das Feld `oauthAccount` in
///    seiner `.claude.json`; kein `mcpServers`, kein `hooks`, keine Datei
///    unter `config/`, nichts im Programmordner.
/// 3. Eine Folgesitzung sieht die Anmeldung, erneuert sie, und nach ihrem
///    Ende steht die neue Datei im Depot, `0600`; ihre `settings.json` und
///    ihre zweite Datei nicht.
#[tokio::test(flavor = "multi_thread")]
async fn a_login_in_the_sandbox_takes_back_only_the_credential_file() {
    let fixture = Fixture::new();
    if !usable(&fixture.paths) {
        return;
    }
    let depot = install_by_hand(&fixture.paths);
    let program_before = listing(&depot.program_dir().join("1.0.0"));
    let service = fixture.service_with(&STAND_IN_LOGIN);

    let started = service
        .maintain("claude", MaintenanceTask::Login, None)
        .await
        .unwrap_or_else(|found| panic!("the login starts: {found:?}"));
    assert_eq!(started.state, "running");
    assert!(
        !started.callback_paste,
        "the stand-in waits for no callback"
    );
    let done = outcome(&service).await;
    assert_eq!(done.state, "done", "{:?}", done.diagnostics);
    assert_eq!(done.task, "login");
    let urls: Vec<(&str, bool)> = done
        .login_urls
        .iter()
        .map(|url| (url.url.as_str(), url.openable))
        .collect();
    assert_eq!(
        urls,
        [
            ("https://login.standin.test/oauth?code=abc", true),
            ("https://evil.standin.test/x", false),
        ]
    );

    // 2. Only the credential file and the named field.
    assert_eq!(listing(&depot.credentials_dir()), [".credentials.json"]);
    assert_eq!(
        listing(&depot.config_dir()),
        [".claude.json", "settings.json"]
    );
    let account = std::fs::read_to_string(depot.config_dir().join(".claude.json")).unwrap();
    assert!(account.contains("oauthAccount"), "{account}");
    assert!(!account.contains("mcpServers"), "{account}");
    assert_eq!(
        std::fs::read_to_string(depot.config_dir().join("settings.json")).unwrap(),
        "{}"
    );
    assert_eq!(listing(&depot.program_dir().join("1.0.0")), program_before);
    assert!(depot.last_writeback().is_some());

    // 3. A session starts logged in and renews; after its end the renewal is
    //    in the depot and nothing else.
    let (output, found) = follow_up(&service, &fixture.work).await;
    assert!(
        output.contains(r#"session sees: {"account":"acc-1","expires":100,"token":"t1"}"#)
            || output.contains(r#"session sees: {"token":"t1","expires":100,"account":"acc-1"}"#),
        "{output}\n{found:?}"
    );
    let stored = depot.credentials_dir().join(".credentials.json");
    let mut renewed = false;
    for _ in 0..50 {
        let text = std::fs::read_to_string(&stored).unwrap();
        if text.contains("t2") {
            renewed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(renewed, "{}", std::fs::read_to_string(&stored).unwrap());
    let mode = std::fs::metadata(&stored).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(
        listing(&depot.config_dir()),
        [".claude.json", "settings.json"]
    );
    assert_eq!(
        std::fs::read_to_string(depot.config_dir().join("settings.json")).unwrap(),
        "{}"
    );
    assert_eq!(listing(&depot.credentials_dir()), [".credentials.json"]);
}

// ---- Claude Code durch die ganze Kette (HUM-522) ----

/// Die feste Version, die der Test verlangt (`agents install claude
/// --version`).
const CLAUDE_VERSION: &str = "2.1.90";
/// Die Version, die der Stellvertreter als aktuelle nennt; eine angeheftete
/// Installation fragt nicht danach.
const CLAUDE_LATEST: &str = "2.1.99";
/// Der Host des Herstellers, unter dem das echte Rezept lädt.
const VENDOR_HOST: &str = "downloads.claude.ai";
/// Die Linux-Namen der Plattformen im Rezept; der Stellvertreter liefert
/// für jede dasselbe Programm.
const VENDOR_PLATFORMS: [&str; 4] = [
    "linux-x64",
    "linux-arm64",
    "linux-x64-musl",
    "linux-arm64-musl",
];
/// Der Stellvertreter-Endpunkt hinter `ANTHROPIC_BASE_URL`.
const ENDPOINT_HOST: &str = "llm.standin.test";
/// Der Schlüssel im Schlüsselspeicher des Tests; kein echter.
const ENDPOINT_KEY: &str = "sk-ant-standin-0123456789abcdef";

/// Das Programm, das der Stellvertreter als Claude Code ausliefert. Wie das
/// echte fragt es nach einer Anmeldung, wenn ihm weder Schlüssel noch Token
/// gegeben sind; sonst nennt es Endpunkt und Modell, sagt, ob sein
/// Konfigurationsordner etwas aus einer früheren Sitzung trägt, schickt
/// eine Anfrage an `$ANTHROPIC_BASE_URL/v1/messages` und meldet sich
/// bereit.
const CLAUDE_STAND_IN: &str = r#"#!/bin/sh
if [ -z "${ANTHROPIC_AUTH_TOKEN:-}${ANTHROPIC_API_KEY:-}" ]; then
    echo "login prompt: select a login method"
    exit 3
fi
echo "base: ${ANTHROPIC_BASE_URL:-unset}"
echo "model: ${ANTHROPIC_MODEL:-unset}"
# Its whole environment except the two variables that are meant to carry the
# key: the key must stand in no other one.
env | grep -v -e '^ANTHROPIC_AUTH_TOKEN=' -e '^ANTHROPIC_API_KEY='
if [ -e "$CLAUDE_CONFIG_DIR/.seen" ]; then echo "config: carried over"; else echo "config: fresh"; fi
: > "$CLAUDE_CONFIG_DIR/.seen"
code=$(curl -s -o /dev/null -w '%{http_code}' --max-time 30 -X POST \
    -H "Authorization: Bearer $ANTHROPIC_AUTH_TOKEN" -H 'content-type: application/json' \
    -d '{}' "$ANTHROPIC_BASE_URL/v1/messages")
echo "messages: $code"
echo "claude-standin> ready"
"#;

/// Ein Schlüssel des Tests in einem eigenen `GNUPGHOME`; sein Agent endet
/// mit dem Wert. Dieselbe Art wie im Kern (`maintenance/tests.rs`,
/// `Signer`), der dort nur crate-intern ist.
struct Signer {
    gpg: PathBuf,
    home: PathBuf,
    fingerprint: String,
}

impl Signer {
    fn new(gpg: &Path, base: &Path) -> Option<Self> {
        let home = base.join("signer");
        std::fs::create_dir_all(&home).ok()?;
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).ok()?;
        let mut signer = Self {
            gpg: gpg.to_path_buf(),
            home,
            fingerprint: String::new(),
        };
        let made = signer
            .gpg(&[
                "--passphrase",
                "",
                "--quick-gen-key",
                "Stand-in <standin@example.invalid>",
                "ed25519",
                "sign",
                "never",
            ])
            .status()
            .ok()?;
        if !made.success() {
            return None;
        }
        let listed = signer
            .gpg(&["--with-colons", "--list-keys"])
            .output()
            .ok()?;
        let fingerprint = String::from_utf8_lossy(&listed.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("fpr:"))
            .and_then(|rest| rest.split(':').find(|field| field.len() == 40))?
            .to_owned();
        signer.fingerprint = fingerprint;
        Some(signer)
    }

    fn gpg(&self, args: &[&str]) -> std::process::Command {
        let mut command = std::process::Command::new(&self.gpg);
        command
            .env_clear()
            .env("GNUPGHOME", &self.home)
            .env("PATH", "/usr/bin:/bin")
            .args(["--batch", "--no-tty", "--quiet"])
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        command
    }

    /// The detached signature of `bytes` and the public key, armoured.
    fn sign(&self, bytes: &[u8], scratch: &Path) -> (Vec<u8>, Vec<u8>) {
        let manifest = scratch.join("manifest.json");
        let signature = scratch.join("manifest.json.sig");
        std::fs::write(&manifest, bytes).unwrap();
        let status = self
            .gpg(&["--detach-sign", "-o"])
            .arg(&signature)
            .arg(&manifest)
            .status()
            .unwrap();
        assert!(status.success(), "gpg signs the stand-in manifest");
        let key = self.gpg(&["--armor", "--export"]).output().unwrap();
        (std::fs::read(&signature).unwrap(), key.stdout)
    }
}

impl Drop for Signer {
    fn drop(&mut self) {
        let _ = std::process::Command::new(self.gpg.with_file_name("gpgconf"))
            .env("GNUPGHOME", &self.home)
            .args(["--kill", "all"])
            .status();
    }
}

/// Claude Code as the daemon knows it (`recipe::known("claude")`), with one
/// change: the fixed fingerprint is the test's key. Script, host, platform
/// names, pointers into the manifest, configuration variable, update switch
/// and the undeclared credential format stay the vendor's.
fn claude_signed_by(fingerprint: &str) -> &'static [KnownAgent] {
    let mut agent = *humanitl_sandbox::agent::depot::recipe::known("claude").expect("claude");
    let fingerprint: &'static str = Box::leak(fingerprint.to_owned().into_boxed_str());
    let signature = agent
        .recipe
        .as_mut()
        .and_then(|recipe| recipe.install.as_mut())
        .and_then(|install| install.signature.as_mut())
        .expect("the Claude Code recipe is signed");
    signature.fingerprint = fingerprint;
    Box::leak(Box::new([agent]))
}

/// The vendor's release bucket as the recipe reads it, from the stand-in:
/// `latest`, the signed `manifest.json` of the fixed version with the
/// checksum for every platform name of the recipe, its signature, the key
/// and the program.
fn serve_release(stand_in: &StandIn, signer: &Signer, scratch: &Path) {
    let base = format!("{VENDOR_HOST}/claude-code-releases");
    let sum = hex::encode(humanitl_core::http::sha256(CLAUDE_STAND_IN.as_bytes()));
    let platforms: Vec<String> = VENDOR_PLATFORMS
        .iter()
        .map(|name| {
            format!(
                r#""{name}":{{"binary":"claude","checksum":"{sum}","size":{}}}"#,
                CLAUDE_STAND_IN.len()
            )
        })
        .collect();
    let manifest = format!(
        r#"{{"version":"{CLAUDE_VERSION}","buildDate":"2026-11-20T00:00:00Z","platforms":{{{}}}}}"#,
        platforms.join(",")
    );
    let (signature, key) = signer.sign(manifest.as_bytes(), scratch);
    let mut files = stand_in.files.lock().unwrap();
    files.insert(
        format!("{base}/latest"),
        format!("{CLAUDE_LATEST}\n").into_bytes(),
    );
    files.insert(
        format!("{base}/{CLAUDE_VERSION}/manifest.json"),
        manifest.into_bytes(),
    );
    files.insert(
        format!("{base}/{CLAUDE_VERSION}/manifest.json.sig"),
        signature,
    );
    files.insert(format!("{VENDOR_HOST}/keys/claude-code.asc"), key);
    for platform in VENDOR_PLATFORMS {
        files.insert(
            format!("{base}/{CLAUDE_VERSION}/{platform}/claude"),
            CLAUDE_STAND_IN.as_bytes().to_vec(),
        );
    }
}

/// Every file or link named `claude` under `root`, without following links.
fn named_claude(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                open.push(path);
            } else if entry.file_name() == "claude" {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The directories of `PATH` as the daemon's environment names them, each
/// with `claude` in it.
fn claude_on_path(paths: &Paths) -> Vec<PathBuf> {
    paths
        .env()
        .get("PATH")
        .unwrap_or_default()
        .split(':')
        .map(|dir| Path::new(dir).join("claude"))
        .filter(|program| program.symlink_metadata().is_ok())
        .collect()
}

/// The key of the encrypted credential files (HUM-523) with a store that
/// never reaches the keyring of the machine running the tests.
fn keys_without_keyring(paths: &Paths) -> humanitl_sandbox::agent::depot::seal::CredentialKeys {
    humanitl_sandbox::agent::depot::seal::CredentialKeys::new(
        humanitl_config::secret::KeyStore::for_paths(paths).with_secret_tool(None),
    )
}

/// The state of `claude` as `humanitl agents status claude` gets it.
fn claude_status(paths: &Paths) -> v1::AgentDepot {
    humanitl_ipc::agents::answer(
        paths,
        &humanitl_config::agents::SourceLock::none(),
        None,
        &keys_without_keyring(paths),
        Some(v1::agents_request::Op::Status(
            v1::agents_request::Status::default(),
        )),
    )
    .expect("the status")
    .agents
    .into_iter()
    .find(|agent| agent.agent == "claude")
    .expect("claude in the status")
}

/// Claude Code through the whole chain of the depot (HUM-522), with the
/// daemon's own recipe for Claude Code and nothing of the vendor's:
///
/// 1. `agents source claude depot` goes the RPC's way into `config.toml`, and
///    the next start reads it from there.
/// 2. `agents install claude --version 2.1.90` runs the vendor's recipe
///    unchanged against a stand-in of `downloads.claude.ai` behind the
///    proxy: it asks for the fixed version, never for `latest`; the daemon
///    verifies the stand-in manifest with the host's `gpg` against the fixed
///    fingerprint (here the test's key) and the program's SHA-256. Nothing
///    named `claude` lands outside the depot, in particular not in
///    `~/.local/bin`, where the vendor's installer puts its launcher.
/// 3. Access from Humanitl, not from a login: `llm.endpoint` points
///    at a stand-in endpoint, the key comes from the key store as
///    `ANTHROPIC_AUTH_TOKEN` with `ANTHROPIC_BASE_URL`. Two disposable
///    sessions in a row start the depot program, each with a fresh copy of
///    the configuration, and neither reaches the login prompt; both reach
///    the endpoint with the key, through the passthrough, without a hold.
///    Only the first start carries the person's confirmation of the cloud
///    notice (HUM-516); the second asks for nothing.
/// 4. `agents remove claude` takes the depot away; afterwards there is no
///    `claude` anywhere under the fake home, none on its `PATH`, and the
///    directories of the host's `PATH` hold what they held before.
///
/// Not proven here: a real release of Claude Code (no download at test
/// time), its real signature, and a real subscription login. The latter is
/// measured in the owner walkthrough (HUM-553 item 3).
///
/// Mutation proofs (`backlog/sprint-7.md`, HUM-522): `Depot::remove` that
/// removes only `config/` leaves the depot with its program behind; a
/// session without the key launcher (`with_launcher` returning the bare
/// command) reaches the login prompt. Both turn the test red.
#[tokio::test(flavor = "multi_thread")]
async fn claude_code_from_the_depot_runs_two_sessions_without_a_login_and_leaves_nothing() {
    let fixture = Fixture::with_config(&format!(
        "[agent]\nadapter = \"claude\"\n\n[llm]\nendpoint = \"https://{ENDPOINT_HOST}/\"\n\
         models = [\"standin-model\"]\napi_key_ref = \"file:llm\"\n\n[hold]\ntimeout_secs = \
         {HOLD_SECS}\n"
    ));
    if !usable(&fixture.paths) {
        return;
    }
    let Some(signer) = signer_here(&fixture) else {
        return;
    };
    serve_release(&fixture.stand_in, &signer, fixture.dir.path());
    let home = fixture.dir.path().join("home");
    let host_path_before = claude_on_path(&fixture.paths);

    // The key in the store of the test, as `humanitl llm key set` leaves it
    // without a keyring: a file `0600` under the data directory.
    let keys = humanitl_config::secret::KeyStore::for_paths(&fixture.paths).with_secret_tool(None);
    let stored = keys
        .store(&humanitl_config::secret::ApiKey::new(ENDPOINT_KEY).unwrap())
        .expect("the key is stored");
    assert_eq!(stored.key_ref.to_string(), "file:llm");

    // 1. Switch to the depot through the RPC, as `agents source` does; the
    //    service reads `config.toml` afresh on every start, like the daemon.
    switch_to_depot(&fixture.paths);
    let resolved = humanitl_config::resolve(
        &humanitl_config::ProfileSelection::default(),
        None,
        fixture.paths.env(),
        &[],
    )
    .expect("config.toml resolves");
    let service = SandboxService::new(
        SessionResolver::new(fixture.paths.clone(), resolved),
        fixture.session,
        SandboxPorts::none()
            .with_rules(Arc::clone(&fixture.rules))
            .with_settings(Arc::clone(&fixture.settings))
            .with_keys(keys)
            .with_depot_agents(claude_signed_by(&signer.fingerprint)),
    );
    let held = watch_holds(&fixture.queue);

    // 2. Install the fixed version.
    let depot = install_pinned(&fixture, &service, &signer).await;

    // 3. The access comes from Humanitl: the gateway and its key. (The
    //    subscription sign-in of GitHub #191 has its own test below.)
    held.lock().unwrap().clear();
    for round in 1..=2 {
        disposable_session(&service, &fixture.work, round).await;
    }
    let messages = fixture
        .stand_in
        .hosts()
        .iter()
        .filter(|seen| *seen == &format!("{ENDPOINT_HOST}/v1/messages"))
        .count();
    assert_eq!(messages, 2);
    let held = held.lock().unwrap().clone();
    assert!(
        !held.iter().any(|host| host == ENDPOINT_HOST),
        "the endpoint was held: {held:?}"
    );

    // 4. Remove, and nothing named claude is left on this side.
    humanitl_ipc::agents::answer(
        &fixture.paths,
        &humanitl_config::agents::SourceLock::none(),
        service.depot_in_use().as_deref(),
        &service.credential_keys(),
        Some(v1::agents_request::Op::Remove(v1::agents_request::Remove {
            agent: "claude".to_owned(),
        })),
    )
    .expect("the depot is removed");
    assert!(!depot.exists());
    assert_eq!(claude_status(&fixture.paths).version, "");
    assert_eq!(named_claude(&home), Vec::<PathBuf>::new());
    assert_eq!(claude_on_path(&fixture.paths), host_path_before);
    assert!(
        !host_path_before
            .iter()
            .any(|program| program.starts_with(&home)),
        "{host_path_before:?}"
    );
}

/// The host's `gpg` with a key of the test, or `None` (red under `CI`)
/// where there is none or it cannot make a key.
fn signer_here(fixture: &Fixture) -> Option<Signer> {
    let signer = humanitl_sandbox::agent::depot::verify::host_gpg()
        .and_then(|gpg| Signer::new(&gpg, fixture.dir.path()));
    if signer.is_none() {
        assert!(
            std::env::var_os("CI").is_none(),
            "under CI this test must run: gpg is missing or cannot make a key"
        );
        eprintln!("skipping: gpg is missing or cannot make a key here");
    }
    signer
}

/// `humanitl agents source claude depot`, through the RPC's answer.
fn switch_to_depot(paths: &Paths) {
    assert_eq!(claude_status(paths).source, "host");
    humanitl_ipc::agents::answer(
        paths,
        &humanitl_config::agents::SourceLock::none(),
        None,
        &keys_without_keyring(paths),
        Some(v1::agents_request::Op::SetSource(
            v1::agents_request::SetSource {
                agent: "claude".to_owned(),
                source: "depot".to_owned(),
            },
        )),
    )
    .expect("the source is set");
    let written = std::fs::read_to_string(paths.config_path()).unwrap();
    assert!(written.contains("[agents.claude]"), "{written}");
    let status = claude_status(paths);
    assert_eq!(status.source, "depot");
    assert_eq!(status.version, "");
}

/// `humanitl agents install claude --version 2.1.90`: the run fetches the
/// fixed version, never `latest`, the daemon verifies the signature, and
/// nothing named `claude` lands outside the depot.
async fn install_pinned(fixture: &Fixture, service: &SandboxService, signer: &Signer) -> Depot {
    service
        .maintain(
            "claude",
            MaintenanceTask::Install,
            Some(CLAUDE_VERSION.to_owned()),
        )
        .await
        .unwrap_or_else(|found| panic!("the install starts: {found:?}"));
    let done = outcome(service).await;
    assert_eq!(done.state, "done", "{:?}", done.diagnostics);
    assert_eq!(done.version, CLAUDE_VERSION);
    let reached = fixture.stand_in.hosts();
    let release = format!("{VENDOR_HOST}/claude-code-releases");
    for path in [
        format!("{release}/{CLAUDE_VERSION}/manifest.json"),
        format!("{release}/{CLAUDE_VERSION}/manifest.json.sig"),
        format!("{VENDOR_HOST}/keys/claude-code.asc"),
    ] {
        assert!(reached.contains(&path), "{path} in {reached:?}");
    }
    assert!(
        !reached.contains(&format!("{release}/latest")),
        "a pinned install asked for the current version: {reached:?}"
    );
    let depot = Depot::of(&fixture.paths, "claude");
    let installed = depot.installed().expect("the depot is installed");
    assert_eq!(installed.version, CLAUDE_VERSION);
    assert_eq!(installed.manifest.signature, "verified");
    assert_eq!(installed.manifest.signed_by, signer.fingerprint);
    let status = claude_status(&fixture.paths);
    assert_eq!(status.version, CLAUDE_VERSION);
    assert!(!status.logged_in);
    let home = fixture.dir.path().join("home");
    let agents_dir = fixture.paths.data_dir().join("agents");
    let outside: Vec<PathBuf> = named_claude(&home)
        .into_iter()
        .filter(|found| !found.starts_with(&agents_dir))
        .collect();
    assert!(outside.is_empty(), "claude outside the depot: {outside:?}");
    assert!(!home.join(".local/bin/claude").exists());
    depot
}

/// One disposable session of the depot program (`humanitl go`): it starts
/// without the login prompt, on a fresh copy of the configuration, and
/// reaches the endpoint with the key. Only the first start carries the
/// person's confirmation of the cloud notice (HUM-516); the second asks
/// for nothing. Returns once the sandbox is gone.
async fn disposable_session(service: &SandboxService, work: &Path, round: u8) {
    let acknowledge = (round == 1).then(|| v1::CloudNoticeFor {
        agent: "claude".to_owned(),
        provider: ENDPOINT_HOST.to_owned(),
    });
    let (output, found) = follow_up_with(service, work, "disposable", acknowledge).await;
    assert!(
        output.contains("claude-standin> ready"),
        // One line: CI shows only the first line of a failure as annotation.
        "session {round}: output={output:?} found={:?}",
        found
            .iter()
            .map(|d| format!("{} {}", d.code, d.why.chars().take(160).collect::<String>()))
            .collect::<Vec<_>>()
    );
    assert!(
        !output.contains("login prompt"),
        "session {round}: {output}"
    );
    assert!(
        output.contains(&format!("base: https://{ENDPOINT_HOST}")),
        "session {round}: {output}"
    );
    assert!(output.contains("model: standin-model"), "{output}");
    assert!(
        output.contains("messages: 200"),
        "session {round}: {output}"
    );
    // The second session does not see what the first wrote.
    assert!(
        output.contains("config: fresh"),
        "session {round}: {output}"
    );
    // The stand-in prints its environment without the key variables; the
    // key stands in no other variable.
    assert!(output.contains("CLAUDE_CONFIG_DIR="), "{output}");
    assert!(
        !output.contains(ENDPOINT_KEY),
        "the key in another variable: {output}"
    );
    for _ in 0..300 {
        if service.can_start() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("session {round} did not end within 30 seconds");
}

// ---- Die Ursache eines Fehlschlags (GitHub #188) ----

/// Ein Stellvertreter wie [`STAND_IN`] mit diesem Skript und diesen
/// Programmen des Hosts.
const fn stand_in_with(script: &'static str, host_programs: &'static [HostProgram]) -> KnownAgent {
    KnownAgent {
        id: "claude",
        display_name: "Claude Code (stand-in)",
        program: "claude",
        host_installs: &["/usr/bin/claude", "/usr/local/bin/claude"],
        recipe: Some(DepotRecipe {
            program: "claude",
            config_env: Some("CLAUDE_CONFIG_DIR"),
            update_off: &[("DISABLE_UPDATES", "1")],
            credential_file: None,
            install: Some(InstallRecipe {
                script,
                host_programs,
                hosts: &[InstallHost {
                    host: RECIPE_HOST,
                    evidence: "the stand-in server of this test",
                }],
                program: "claude",
                expected: &[],
                platforms: &[
                    (HostPlatform::LinuxX64, "linux-x64"),
                    (HostPlatform::LinuxArm64, "linux-arm64"),
                    (HostPlatform::LinuxX64Musl, "linux-x64-musl"),
                    (HostPlatform::LinuxArm64Musl, "linux-arm64-musl"),
                ],
                signature: None,
                checksums: None,
                release_digest: None,
                source: "https://downloads.standin.test",
            }),
            install_refused: None,
            vendor: None,
            config_refused: None,
            login: LoginFlow::PastedCode,
            credential_format: None,
            login_run: None,
            latest: None,
            command_keys: &[],
        }),
    }
}

/// Ein Programm, das kein Rechner hat.
const MISSING_PROGRAM: &str = "no-such-program-188";

/// Das Rezept von [`STAND_IN`], das zusätzlich ein Programm nennt, das es
/// nicht gibt.
static NEEDY: [KnownAgent; 1] = [stand_in_with(
    SCRIPT,
    &[
        HostProgram::always("curl"),
        HostProgram::always(MISSING_PROGRAM),
    ],
)];

/// Ein Lauf, der zwei Zeilen schreibt, die zweite farbig auf stderr, und mit
/// Status 9 endet, wie ein Download, den es für dieses System nicht gibt.
const FAILING_SCRIPT: &str = r#"echo "stand-in: fetching the release"
printf '\033[31mstand-in: no release for this system\033[0m\n' >&2
exit 9
"#;

static FAILING: [KnownAgent; 1] = [stand_in_with(FAILING_SCRIPT, &[])];

/// Was eine Anmeldung und ein Konfigurationslauf schreiben, bevor sie mit
/// einem Fehler enden. Keine dieser Zeilen darf irgendwo behalten werden.
const LOGIN_OUTPUT: &str = "login-output-188 pasted-code-4711";
const CONFIG_OUTPUT: &str = "config-output-188 api-key-0815";

/// Ein Programm des Depots, das in beiden Läufen schreibt und scheitert.
const FAILING_PROGRAM: &str = r#"#!/bin/sh
if [ "${1:-}" = auth ]; then
    echo "login-output-188 pasted-code-4711"
    exit 3
fi
echo "config-output-188 api-key-0815"
exit 4
"#;

/// Jede Log-Zeile dieses Testprogramms, von jedem Faden. Ein Abonnent je
/// Faden (`with_default`) sähe die Fäden des Dienstes nicht.
fn log_lines() -> String {
    static LINES: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    static INSTALLED: std::sync::Once = std::sync::Once::new();

    struct Collected;
    impl std::io::Write for Collected {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            LINES.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    INSTALLED.call_once(|| {
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(|| Collected)
            .finish();
        tracing::subscriber::set_global_default(subscriber)
            .expect("no other test of this binary sets a subscriber");
    });
    String::from_utf8_lossy(&LINES.lock().unwrap()).into_owned()
}

/// Akzeptanzkriterium 1 (GitHub #188): Eine Installation, deren Rezept ein
/// Programm nennt, das es nicht gibt, wird abgelehnt, bevor eine Sandbox
/// startet, und der Befund nennt das Programm.
///
/// Mutationsbeweis: Ohne die Ablehnung im Plan (`prepared.refusal` in
/// `Inner::stage`) startet der Lauf, und der Test ist rot.
#[tokio::test(flavor = "multi_thread")]
async fn an_install_with_a_missing_host_program_starts_no_sandbox() {
    let fixture = Fixture::new();
    if !usable(&fixture.paths) {
        return;
    }
    let service = fixture.service_with(&NEEDY);
    for _ in 0..2 {
        // Twice: the refusal gives the claim on the start back.
        let found = service
            .maintain("claude", MaintenanceTask::Install, None)
            .await
            .expect_err("a missing host program refuses the run");
        assert_eq!(found.code.as_str(), "AGENT_021", "{found:?}");
        assert!(
            found
                .why
                .contains(&format!("that are missing: {MISSING_PROGRAM};")),
            "{}",
            found.why
        );
        assert!(
            found.why.contains("no sandbox was started"),
            "{}",
            found.why
        );
    }
    // Nothing started and nothing is left: no run, no request, no depot, no
    // rule of the run, and a session could start.
    assert!(service.maintenance_runs().is_empty());
    assert_eq!(service.depot_in_use(), None);
    assert!(service.can_start());
    assert!(
        fixture.stand_in.hosts().is_empty(),
        "{:?}",
        fixture.stand_in.hosts()
    );
    assert!(
        !fixture
            .paths
            .data_dir()
            .join("agents/claude/current")
            .exists()
    );
    assert!(
        fixture
            .rules
            .list()
            .iter()
            .all(|stored| stored.origin != Origin::Session),
        "{:?}",
        fixture.rules.list()
    );
}

/// Akzeptanzkriterium 2 (GitHub #188): Ein Lauf, der mit einem Fehler endet,
/// ergibt `AGENT_011`, dessen Ursache den Exit-Status und die letzte Zeile
/// der Ausgabe nennt, ohne die Farbe, die der Lauf schrieb.
///
/// Mutationsbeweis: Ohne den Faden, der mitliest (`keep_run_output` gibt
/// keinen Puffer zurück), fehlt die Ausgabe im Befund, und der Test ist rot.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_install_names_its_exit_status_and_its_last_output() {
    let fixture = Fixture::new();
    if !usable(&fixture.paths) {
        return;
    }
    let _ = log_lines();
    let service = fixture.service_with(&FAILING);
    let started = service
        .maintain("claude", MaintenanceTask::Install, None)
        .await
        .unwrap_or_else(|found| panic!("the run starts: {found:?}"));
    assert_eq!(started.state, "running");
    let done = outcome(&service).await;
    assert_eq!(done.state, "failed", "{done:?}");
    let found = done.diagnostics.first().expect("the finding of the run");
    assert_eq!(found.code, "AGENT_011", "{found:?}");
    assert!(
        found
            .why
            .contains("failed at the step run: the maintenance run ended with exit status 9;"),
        "{}",
        found.why
    );
    assert!(
        found.why.contains(
            "its last output: stand-in: fetching the release | stand-in: no release for this \
             system; nothing was taken over"
        ),
        "{}",
        found.why
    );
    assert!(!found.why.chars().any(char::is_control), "{:?}", found.why);
    assert!(
        !fixture
            .paths
            .data_dir()
            .join("agents/claude/current")
            .exists()
    );
    // The same sentence is in the log, so the collector of this file sees
    // what a finding carries; the test below relies on that.
    assert!(
        log_lines().contains("its last output: stand-in: fetching the release"),
        "the log of this run does not carry its finding"
    );
}

/// Akzeptanzkriterium 4 (GitHub #188): Eine Anmeldung und ein
/// Konfigurationslauf, die mit einem Fehler enden, bringen ihre Ausgabe in
/// keinen Befund und in keine Log-Zeile.
#[tokio::test(flavor = "multi_thread")]
async fn a_login_and_a_config_run_keep_no_output() {
    let fixture = Fixture::new();
    if !usable(&fixture.paths) {
        return;
    }
    let _ = log_lines();
    install_by_hand_with(&fixture.paths, FAILING_PROGRAM);
    let service = fixture.service_with(&STAND_IN_LOGIN);
    for (task, name) in [
        (MaintenanceTask::Login, "login"),
        (MaintenanceTask::Config, "config"),
    ] {
        let started = service
            .maintain("claude", task, None)
            .await
            .unwrap_or_else(|found| panic!("the {name} run starts: {found:?}"));
        assert_eq!(started.state, "running");
        let done = outcome(&service).await;
        assert_eq!(done.state, "failed", "{name}: {done:?}");
        assert_eq!(done.task, name);
        assert!(!done.diagnostics.is_empty(), "{name}: {done:?}");
        let shown = format!("{done:?}");
        for output in [LOGIN_OUTPUT, CONFIG_OUTPUT] {
            assert!(!shown.contains(output), "{name}: {shown}");
        }
        for _ in 0..300 {
            if service.can_start() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    let logged = log_lines();
    // The log saw both runs.
    for task in ["task=\"login\"", "task=\"config\""] {
        assert!(logged.contains(task), "{task} not logged: {logged}");
    }
    for output in [
        "login-output-188",
        "pasted-code-4711",
        "config-output-188",
        "api-key-0815",
    ] {
        assert!(!logged.contains(output), "{output} in the log: {logged}");
    }
}

/// Ein Lauf, der sagt, wo seine Shell sucht und was er von `sandbox.env`
/// sieht, und dann scheitert: Sein Befund trägt die Zeile (GitHub #188).
const TELLING_SCRIPT: &str = r#"echo "path=${PATH:-unset} marker=${ONLY_CONFIG_188:-unset}"
exit 7
"#;

static TELLING: [KnownAgent; 1] = [stand_in_with(TELLING_SCRIPT, &[])];

/// Das Profil dieses Aufbaus, wie ein Lauf es liest.
fn fixture_profile(paths: &Paths) -> humanitl_sandbox::SandboxProfile {
    let text = std::fs::read_to_string(paths.profiles_dir().join("sandbox/default.toml")).unwrap();
    toml::from_str(&text).expect("the bundled profile")
}

/// Startet die Installation von [`TELLING`] und gibt die Zeile zurück, die
/// der Lauf schrieb: `path=… marker=…`.
async fn told(service: &SandboxService) -> String {
    let started = service
        .maintain("claude", MaintenanceTask::Install, None)
        .await
        .unwrap_or_else(|found| panic!("the run starts: {found:?}"));
    assert_eq!(started.state, "running");
    let done = outcome(service).await;
    assert_eq!(done.state, "failed", "{done:?}");
    let found = done.diagnostics.first().expect("the finding of the run");
    assert_eq!(found.code, "AGENT_011", "{found:?}");
    let line = found
        .why
        .split("its last output: ")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .unwrap_or_else(|| panic!("no output in {}", found.why));
    line.to_owned()
}

/// Review von GitHub #188: Die Suche vor dem Lauf liest `[env].PATH` des
/// Profils und nichts aus `sandbox.env`. Das stimmt nur, solange ein
/// Wartungslauf `sandbox.env` nie bekommt; hier sagt der Lauf selbst, was er
/// sieht. `sandbox.env` setzt einen anderen Suchpfad und eine Variable, und
/// keines von beiden kommt im Lauf an: Sein Suchpfad ist der, in dem
/// `HostSearch::of_profile` sucht.
///
/// Mutationsbeweis: Hängt `Inner::run_session` `config.sandbox.env` an die
/// Umgebung der Sitzung an, wie es der Start einer gewöhnlichen Sitzung tut,
/// sieht der Lauf beides, und der Test ist rot.
#[tokio::test(flavor = "multi_thread")]
async fn a_maintenance_run_gets_nothing_of_sandbox_env() {
    // In `config.toml`, which every start reads from disk, and in the
    // configuration the service was built with.
    let fixture = Fixture::with_config(&format!(
        "[agents.claude]\nsource = \"depot\"\n\n[hold]\ntimeout_secs = {HOLD_SECS}\n\n\
         [sandbox.env]\nPATH = \"/opt/only-config-188/bin\"\nONLY_CONFIG_188 = \"set\"\n"
    ));
    if !usable(&fixture.paths) {
        return;
    }
    // The control: the configuration a start resolves does carry both.
    let resolved = humanitl_config::resolve(
        &humanitl_config::ProfileSelection::default(),
        None,
        fixture.paths.env(),
        &[],
    )
    .expect("the configuration of this fixture resolves");
    assert_eq!(
        resolved.config.sandbox.env.get("PATH").map(String::as_str),
        Some("/opt/only-config-188/bin")
    );
    assert_eq!(
        resolved
            .config
            .sandbox
            .env
            .get("ONLY_CONFIG_188")
            .map(String::as_str),
        Some("set")
    );
    let service = fixture.service_configured(&TELLING, |config| {
        config.sandbox.env.clone_from(&resolved.config.sandbox.env);
    });
    let line = told(&service).await;
    let search = HostSearch::of_profile(&fixture_profile(&fixture.paths));
    assert_eq!(search.path(), "/usr/local/bin:/usr/bin:/bin");
    assert_eq!(line, format!("path={} marker=unset", search.path()));
}

/// Review von GitHub #188: Setzt das Profil kein `[env].PATH`, sucht die
/// Shell des Laufs in ihrer eigenen Liste, und die hängt von der Shell
/// hinter `/bin/sh` ab. Die Suche vor dem Lauf nimmt dann jede Stelle, an der
/// eine Shell von sich aus sucht (`SHELL_DEFAULT_PATH`); hier wird sie an dem
/// gemessen, was die Shell dieses Rechners im Lauf meldet. Eine Stelle, die
/// der Lauf durchsucht und die Suche nicht, lehnte einen Lauf ab, der ginge.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_path_in_the_profile_the_search_covers_what_the_runs_shell_searches() {
    let fixture = Fixture::new();
    if !usable(&fixture.paths) {
        return;
    }
    let profile_file = fixture.paths.profiles_dir().join("sandbox/default.toml");
    let text = std::fs::read_to_string(&profile_file).unwrap();
    let without = text
        .lines()
        .filter(|line| !line.starts_with("PATH = "))
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(text, without, "the bundled profile sets a PATH");
    std::fs::write(&profile_file, without).unwrap();
    let profile = fixture_profile(&fixture.paths);
    assert!(!profile.env.contains_key("PATH"));

    let service = fixture.service_with(&TELLING);
    let line = told(&service).await;
    let path = line
        .strip_prefix("path=")
        .and_then(|rest| rest.strip_suffix(" marker=unset"))
        .unwrap_or_else(|| panic!("unexpected line {line:?}"));
    assert_ne!(path, "unset", "the shell of the run has a list of its own");
    let search = HostSearch::of_profile(&profile);
    assert_eq!(search.path(), SHELL_DEFAULT_PATH);
    let searched: Vec<&str> = search.path().split(':').collect();
    for entry in path.split(':').filter(|entry| entry.starts_with('/')) {
        assert!(
            searched.contains(&entry),
            "the run's shell searches {entry} (its list: {path}), the lookup does not"
        );
    }
}

// ---- Das Installationsskript des Anbieters (GitHub #202) ----

/// Der Host des Stellvertreters für das Installationsskript.
const SCRIPT_HOST: &str = "install.standin.test";

/// Die Version, die das Programm des Stellvertreter-Skripts nennt.
const VENDOR_VERSION: &str = "4.0.0";

/// Ein Stellvertreter wie [`STAND_IN`], der statt eines Rezepts das
/// Installationsskript des Anbieters vom Stellvertreter-Server nimmt.
static VENDOR_STAND_IN: [KnownAgent; 1] = [KnownAgent {
    id: "claude",
    display_name: "Claude Code (stand-in)",
    program: "claude",
    host_installs: &["/usr/bin/claude", "/usr/local/bin/claude"],
    recipe: Some(DepotRecipe {
        program: "claude",
        config_env: Some("CLAUDE_CONFIG_DIR"),
        update_off: &[("DISABLE_UPDATES", "1")],
        credential_file: None,
        install: None,
        install_refused: Some("the stand-in vendor offers no check"),
        vendor: Some(VendorInstaller {
            source: VendorSource::Script {
                url: "https://install.standin.test/install.sh",
                shell: "sh",
                args: &[],
                version_args: None,
            },
            program: ".local/bin/claude",
            expected: &[],
            version: VendorVersion::Program {
                args: &["--version"],
            },
            hosts: &[InstallHost {
                host: SCRIPT_HOST,
                evidence: "the stand-in server of this test",
            }],
            host_programs: &[HostProgram::always("curl"), HostProgram::always("sh")],
        }),
        config_refused: None,
        login: LoginFlow::PastedCode,
        credential_format: None,
        login_run: None,
        latest: None,
        command_keys: &[],
    }),
}];

/// Das Stellvertreter-Skript: das Programm unter `~/.local/bin`, dazu die
/// Profildateien, die ein Installer des Anbieters anfasst.
const VENDOR_SCRIPT: &str = r#"set -eu
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/standin"
cat > "$HOME/.local/bin/claude" <<'PROGRAM'
#!/bin/sh
if [ "${1:-}" = --version ]; then
    echo "4.0.0 (stand-in)"
    exit 0
fi
echo "vendor-standin 4.0.0"
if (: > /run/humanitl/agent/self-update) 2>/dev/null; then
    echo "self-update: written"
else
    echo "self-update: refused"
fi
PROGRAM
chmod 0755 "$HOME/.local/bin/claude"
echo data > "$HOME/.local/share/standin/lib.txt"
echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.bashrc"
echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.profile"
echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.zshrc"
"#;

/// Ein Stellvertreter-Skript, das außerhalb seines Home schreiben will: eine
/// Ebene und zwei Ebenen darüber, `/usr/local`, `/etc`, und eine Verknüpfung
/// aus dem Baum hinaus. Jeder Versuch sagt, wie er ausging.
const ESCAPING_SCRIPT: &str = r#"set -u
mkdir -p "$HOME/.local/bin"
printf '#!/bin/sh\necho escaping 4.0.0\n' > "$HOME/.local/bin/claude"
chmod 0755 "$HOME/.local/bin/claude"
for target in "$HOME/../escape-202" "$HOME/../../escape-202" /usr/local/escape-202 /etc/escape-202 /usr/local/bin/claude; do
    if (echo planted > "$target") 2>/dev/null; then
        echo "written: $target"
    else
        echo "refused: $target"
    fi
done
ln -s /etc "$HOME/.local/share-etc"
exit 0
"#;

/// Der Stellvertreter-Server liefert `script` als Installationsskript aus.
fn serve_vendor_script(stand_in: &StandIn, script: &str) {
    stand_in.files.lock().unwrap().insert(
        format!("{SCRIPT_HOST}/install.sh"),
        script.as_bytes().to_vec(),
    );
}

/// Akzeptanzkriterien 1 und 3 (GitHub #202): `agents install` mit dem
/// Installationsskript des Anbieters vom Stellvertreter-Server übernimmt den
/// Baum, den das Skript in sein eigenes Home schrieb, ohne die Profildateien
/// der Shell; die Version ist die Antwort des Programms im Lauf, der Anker
/// `vendor-script`; eine Folgesitzung startet das Programm nur lesbar, und
/// nichts davon liegt im Home des Menschen.
///
/// Mutationsbeweise: ohne das Auslassen der Profildateien
/// (`TreeRules::dropped`) liegt `.bashrc` im Depot, und der Test ist rot;
/// ohne den Verweis des Daemons auf das Programm (`name_program`) startet die
/// Folgesitzung nichts, und der Test ist rot.
#[tokio::test(flavor = "multi_thread")]
async fn the_vendors_script_installs_in_the_run_and_the_next_session_starts_it() {
    let fixture = Fixture::new();
    if !usable(&fixture.paths) {
        return;
    }
    serve_vendor_script(&fixture.stand_in, VENDOR_SCRIPT);
    let service = fixture.service_with(&VENDOR_STAND_IN);
    let started = service
        .maintain("claude", MaintenanceTask::Install, None)
        .await
        .unwrap_or_else(|found| panic!("the run starts: {found:?}"));
    assert_eq!(started.state, "running");
    let done = outcome(&service).await;
    assert_eq!(done.state, "done", "{:?}", done.diagnostics);
    assert_eq!(done.version, VENDOR_VERSION);
    assert!(
        fixture
            .stand_in
            .hosts()
            .contains(&format!("{SCRIPT_HOST}/install.sh")),
        "{:?}",
        fixture.stand_in.hosts()
    );

    let depot = Depot::of(&fixture.paths, "claude");
    let installed = depot.installed().unwrap();
    assert_eq!(installed.version, VENDOR_VERSION);
    assert_eq!(installed.manifest.anchor, "vendor-script");
    let version = depot.program_dir().join(VENDOR_VERSION);
    assert!(version.join(".local/bin/claude").is_file());
    assert!(version.join(".local/share/standin/lib.txt").is_file());
    for profile in [".bashrc", ".profile", ".zshrc"] {
        assert!(
            std::fs::symlink_metadata(version.join(profile)).is_err(),
            "{profile} was taken over"
        );
    }
    // Nothing of the run lies in the person's home.
    let home = fixture.dir.path().join("home");
    for place in [".local/bin/claude", ".bashrc", ".profile", ".zshrc"] {
        assert!(!home.join(place).exists(), "{place} in the person's home");
    }

    let (output, found) = follow_up(&service, &fixture.work).await;
    assert!(
        output.contains("vendor-standin 4.0.0"),
        "{output}\n{found:?}"
    );
    assert!(
        output.contains("self-update: refused"),
        "{output}\n{found:?}"
    );
}

/// Akzeptanzkriterium 2 (GitHub #202): Ein Stellvertreter-Skript, das
/// `$HOME/../`, eine Ebene höher, `/usr/local`, `/etc` und eine Verknüpfung
/// aus dem Baum hinaus versucht, ändert außerhalb nichts, und sein Baum wird
/// abgelehnt; das Depot entsteht nicht.
///
/// Mutationsbeweis: `link_stays_inside`, das ein absolutes Ziel annimmt,
/// übernimmt den Baum, und der Test ist rot.
#[tokio::test(flavor = "multi_thread")]
async fn the_vendors_script_cannot_write_outside_its_home() {
    let fixture = Fixture::new();
    if !usable(&fixture.paths) {
        return;
    }
    serve_vendor_script(&fixture.stand_in, ESCAPING_SCRIPT);
    let service = fixture.service_with(&VENDOR_STAND_IN);
    service
        .maintain("claude", MaintenanceTask::Install, None)
        .await
        .unwrap_or_else(|found| panic!("the run starts: {found:?}"));
    let done = outcome(&service).await;
    assert_eq!(done.state, "failed", "{done:?}");
    let found = done.diagnostics.first().expect("the finding of the run");
    assert_eq!(found.code, "AGENT_011", "{found:?}");
    assert!(
        found.why.contains("failed at the step tree") && found.why.contains("share-etc"),
        "{}",
        found.why
    );
    // The depot did not come into being, and the run's work directory,
    // where `$HOME/../` lay, is gone with the run.
    assert!(!fixture.paths.data_dir().join("agents/claude").exists());
    assert_eq!(
        listing(&fixture.paths.data_dir().join("agents/.maintenance")),
        Vec::<String>::new()
    );
    // Nothing the script tried lies outside the sandbox.
    for place in ["/usr/local/escape-202", "/etc/escape-202"] {
        assert!(!Path::new(place).exists(), "{place}");
    }
    let found_anywhere = std::process::Command::new("find")
        .arg(fixture.dir.path())
        .args(["-name", "escape-202"])
        .output()
        .unwrap();
    assert!(
        found_anywhere.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&found_anywhere.stdout)
    );
    let usr_local_claude = Path::new("/usr/local/bin/claude");
    assert!(
        !usr_local_claude.exists()
            || std::fs::read(usr_local_claude).is_ok_and(|bytes| bytes != b"planted\n"),
        "the host's /usr/local/bin/claude was written"
    );
}

// ---- Claude Code mit Abo: das Token hält der Hintergrunddienst (GitHub #191) ----

/// Ein Token der dokumentierten Form von `claude setup-token`; kein echtes.
const SIGN_IN_TOKEN: &str = "sk-ant-oat01-StandIn_0123456789-abcdefghijKLMNOP";
/// Ein Stück daraus, nach dem jede Prüfung sucht: Es steht nur im Teil nach
/// dem Präfix, den die Maske verdeckt.
const SIGN_IN_PIECE: &str = "StandIn_0123456789";

/// Das Programm des Stellvertreters für Claude Code mit Abo. Als
/// `setup-token` nennt es eine Adresse als Text, wartet auf eine eingefügte
/// Zeile und gibt dann ein Token aus, wie die Doku es beschreibt
/// (code.claude.com/docs/en/authentication, gelesen 2026-12-13); in einer
/// Sitzung sagt es, ob `CLAUDE_CODE_OAUTH_TOKEN` das Token trägt und ob es
/// sonst irgendwo steht: in einer anderen Variable, einem `argv` der
/// Sandbox oder einer Datei seines Konfigurationsordners. Ohne Token fragt
/// es wie das echte nach einer Anmeldung.
const SIGN_IN_PROGRAM: &str = r#"#!/bin/sh
token=sk-ant-oat01-StandIn_0123456789-abcdefghijKLMNOP
if [ "${1:-}" = setup-token ]; then
    echo "Open https://login.standin.test/oauth?code=abc in your browser"
    printf 'Paste code here if prompted > '
    IFS= read -r code
    echo "code taken (${#code} characters)"
    echo "Your OAuth token, valid for one year:"
    echo "$token"
    echo "${TOKENS_EXTRA:-}"
    exit 0
fi
if [ -z "${CLAUDE_CODE_OAUTH_TOKEN:-}" ]; then
    echo "login prompt: select a login method"
    exit 3
fi
if [ "$CLAUDE_CODE_OAUTH_TOKEN" = "$token" ]; then echo "token: in CLAUDE_CODE_OAUTH_TOKEN"; fi
if env | grep -v '^CLAUDE_CODE_OAUTH_TOKEN=' | grep -q 'StandIn_0123456789'; then echo "token: in another variable"; fi
for cmdline in /proc/[0-9]*/cmdline; do
    if tr '\0' ' ' < "$cmdline" 2>/dev/null | grep -q 'StandIn_0123456789'; then echo "token: in an argv"; fi
done
# Only this process got the variable, from the launcher that became it; a
# value of the plan would stand in the environment of every process.
for dir in /proc/[0-9]*; do
    [ "${dir#/proc/}" = "$$" ] && continue
    if tr '\0' '\n' < "$dir/environ" 2>/dev/null | grep -q 'StandIn_0123456789'; then echo "token: in the environment of another process"; fi
done
if grep -rq 'StandIn_0123456789' "$CLAUDE_CONFIG_DIR" 2>/dev/null; then echo "token: in the configuration"; else echo "configuration: clean"; fi
echo "claude-standin> ready"
sleep 2
"#;

/// Every process of this machine whose command line or environment holds
/// `piece`, as far as this user may read them: the `argv` of the sandbox backend
/// and the launcher included, which the sandbox does not see from inside.
fn host_processes_holding(piece: &str) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return found;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        for part in ["cmdline", "environ"] {
            if let Ok(bytes) = std::fs::read(entry.path().join(part))
                && String::from_utf8_lossy(&bytes).contains(piece)
            {
                found.push(format!("{name}/{part}"));
            }
        }
    }
    found
}

/// A session of the stand-in that, once it says it is ready, looks at every
/// process of this machine for `piece` while the sandbox still runs.
async fn session_watched_from_the_host(
    service: &SandboxService,
    work: &Path,
    acknowledge: Option<v1::CloudNoticeFor>,
    piece: &str,
) -> (String, Vec<String>) {
    let request = v1::SandboxRequest {
        op: Some(v1::sandbox_request::Op::Start(v1::sandbox_request::Start {
            profile: "default".to_owned(),
            work_dir: work.display().to_string(),
            work_mode: "rw".to_owned(),
            command: vec!["claude".to_owned()],
            sandbox_mode: "direct".to_owned(),
            acknowledge_cloud_inference: acknowledge,
            ..v1::sandbox_request::Start::default()
        })),
    };
    let mut stream = service.stream(request);
    let mut output = Vec::new();
    let mut holding = Vec::new();
    let mut looked = false;
    let read = tokio::time::timeout(Duration::from_secs(120), async {
        while let Some(event) = stream.next().await {
            match event.event {
                Some(v1::sandbox_event::Event::Output(chunk)) => {
                    output.extend(chunk.data);
                    if !looked && String::from_utf8_lossy(&output).contains("claude-standin> ready")
                    {
                        looked = true;
                        holding = host_processes_holding(piece);
                    }
                }
                Some(v1::sandbox_event::Event::Exit(_)) => break,
                _ => {}
            }
        }
    })
    .await;
    assert!(read.is_ok(), "the session did not end");
    assert!(
        looked,
        "the session never got ready: {}",
        String::from_utf8_lossy(&output)
    );
    (String::from_utf8_lossy(&output).into_owned(), holding)
}

/// Der Stellvertreter mit der Anmeldung von Claude Code: `setup-token`, ein
/// Anmeldehost des Tests, das Token in der Form des echten Rezepts, keine
/// Zugangsdatei.
static STAND_IN_SIGN_IN: [KnownAgent; 1] = [KnownAgent {
    id: "claude",
    display_name: "Claude Code (stand-in)",
    program: "claude",
    host_installs: &["/usr/bin/claude", "/usr/local/bin/claude"],
    recipe: Some(DepotRecipe {
        program: "claude",
        config_env: Some("CLAUDE_CONFIG_DIR"),
        update_off: &[("DISABLE_UPDATES", "1")],
        credential_file: Some(".credentials.json"),
        install: None,
        install_refused: None,
        vendor: None,
        config_refused: None,
        login: LoginFlow::PastedCode,
        credential_format: None,
        login_run: Some(LoginRecipe {
            args: &["setup-token"],
            hosts: &[InstallHost {
                host: "login.standin.test",
                evidence: "the stand-in of this test",
            }],
            callback: None,
            named: None,
            device_flow_setting: None,
            token: Some(humanitl_sandbox::agent::depot::recipe::CLAUDE_SETUP_TOKEN),
        }),
        latest: None,
        command_keys: &["hooks", "mcpServers"],
    }),
}];

/// Ein Sign-in-Lauf: startet, gibt die eingefügte Zeile ins Terminal des
/// Laufs und wartet auf sein Ende. Zurück kommen das Ergebnis und, was das
/// Terminal des Laufs festhielt, wie jeder Client es beim Anhängen bekäme.
async fn sign_in_run(service: &SandboxService) -> (v1::AgentMaintenance, String) {
    let started = service
        .maintain("claude", MaintenanceTask::Login, None)
        .await
        .unwrap_or_else(|found| panic!("the sign-in starts: {found:?}"));
    assert_eq!(started.state, "running");
    let mut hub = None;
    for _ in 0..100 {
        if let Ok(terminal) = service.terminal(&started.sandbox_id)
            && terminal.write(b"code-4711\n").is_ok()
        {
            hub = Some(terminal);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let hub = hub.expect("the terminal of the run took no input");
    // The width is fixed for the run: a client's resize does not narrow it.
    assert!(hub.size_fixed());
    hub.resize(80, 24);
    let done = outcome(service).await;
    let attached = hub.attach(true).expect("the terminal of the run");
    assert!(attached.size().0 >= 525, "{:?}", attached.size());
    let recorded = String::from_utf8_lossy(attached.backlog()).into_owned();
    drop(attached);
    for _ in 0..300 {
        if service.can_start() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    (done, recorded)
}

/// Akzeptanzkriterien 1, 2 und 4 von GitHub #191, von Ende zu Ende mit dem
/// Stellvertreter im echten Sandbox-Backend:
///
/// 1. Ein Lauf, der zwei verschiedene Tokens ausgibt, speichert nichts und
///    endet mit `AGENT_014` samt Ursache.
/// 2. `agents login claude` mit dem Stellvertreter, der eine Adresse nennt,
///    auf eine eingefügte Zeile wartet und ein Token ausgibt, speichert das
///    Token; `agents status` nennt die Anmeldung mit ihrem Tag. Das Token
///    steht in keiner Log-Zeile, keinem Befund, keiner Meldung des
///    Audit-Kanals, keiner gesammelten URL und nicht in der Datei neben den
///    Depots.
/// 3. Die Folgesitzung findet `CLAUDE_CODE_OAUTH_TOKEN` gesetzt und das
///    Token in keiner anderen Variable, keinem `argv` der Sandbox und keiner
///    Datei ihres Konfigurationsordners.
/// 4. `agents logout claude` entfernt die Anmeldung; die nächste Sitzung
///    startet ohne sie.
///
/// Mutationsbeweise: Bekommt der Plan das Token als Umgebungswert
/// (`ENV_OAUTH_TOKEN` in `env` des Adapters), steht es als `--setenv` im
/// `argv` des Sandbox-Backends, vom Host aus sichtbar, und Schritt 3 ist rot. Ohne den Fänger
/// (`catch_sign_in` gibt den Sender unverändert zurück) speichert der Lauf
/// nichts, und Schritt 1 ist rot.
#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::too_many_lines)]
async fn claude_code_signs_in_with_a_subscription_and_the_token_reaches_only_its_variable() {
    let fixture = Fixture::with_config(&format!(
        "[agent]\nadapter = \"claude\"\n\n[agents.claude]\nsource = \"depot\"\n\n[hold]\n\
         timeout_secs = {HOLD_SECS}\n"
    ));
    if !usable(&fixture.paths) {
        return;
    }
    let _ = log_lines();
    let depot = install_by_hand_with(&fixture.paths, SIGN_IN_PROGRAM);
    let keys = humanitl_config::secret::KeyStore::for_paths(&fixture.paths).with_secret_tool(None);
    let notices = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let notices = Arc::clone(&notices);
        humanitl_core::SandboxNoticeSink::announcing(move |event| {
            notices.lock().unwrap().push(format!("{event:?}"));
        })
    };
    let resolved = humanitl_config::resolve(
        &humanitl_config::ProfileSelection::default(),
        None,
        fixture.paths.env(),
        &[],
    )
    .expect("config.toml resolves");
    let service = SandboxService::new(
        SessionResolver::new(fixture.paths.clone(), resolved),
        fixture.session,
        SandboxPorts::none()
            .with_rules(Arc::clone(&fixture.rules))
            .with_settings(Arc::clone(&fixture.settings))
            .with_keys(keys.clone())
            .with_sandbox_notices(sink)
            .with_depot_agents(&STAND_IN_SIGN_IN),
    );

    // 1. Two different tokens: nothing stored, AGENT_014 with the cause.
    std::fs::write(
        depot.program_dir().join("1.0.0/claude"),
        SIGN_IN_PROGRAM.replace(
            "echo \"${TOKENS_EXTRA:-}\"",
            "echo; echo sk-ant-oat01-Second_9876543210-zyxwvutsrqPONMLK",
        ),
    )
    .unwrap();
    let (two, two_recorded) = sign_in_run(&service).await;
    assert_eq!(two.state, "failed", "{two:?}");
    let first = two.diagnostics.first().expect("a cause");
    assert_eq!(first.code, "AGENT_014");
    assert!(first.why.contains("two different tokens"), "{}", first.why);
    assert!(humanitl_sandbox::agent::depot::sign_in::record(&fixture.paths, "claude").is_none());

    // 1b. A token wrapped at 80 columns, as an agent that ignores the wide
    //     terminal would print it: masked on both lines, nothing stored.
    std::fs::write(
        depot.program_dir().join("1.0.0/claude"),
        SIGN_IN_PROGRAM.replace(
            "    echo \"$token\"\n",
            "    printf '%s\\n%s\\n' \"$(printf '%s' \"$token\" | cut -c1-30)\" \"$(printf '%s' \"$token\" | cut -c31-)\"\n",
        ),
    )
    .unwrap();
    let (wrapped, wrapped_recorded) = sign_in_run(&service).await;
    assert_eq!(wrapped.state, "failed", "{wrapped:?}");
    let cause = &wrapped.diagnostics.first().expect("a cause").why;
    assert!(cause.contains("interrupted"), "{cause}");
    assert!(
        !wrapped_recorded.contains("abcdefghij"),
        "the rest after the wrap is shown: {wrapped_recorded}"
    );
    assert!(humanitl_sandbox::agent::depot::sign_in::record(&fixture.paths, "claude").is_none());
    std::fs::write(depot.program_dir().join("1.0.0/claude"), SIGN_IN_PROGRAM).unwrap();

    // 2. One token: stored, shown in the status with its day.
    let (done, recorded) = sign_in_run(&service).await;
    // The recorded terminal of the run: the address and the masked token,
    // never a piece of it.
    assert!(recorded.contains("login.standin.test"), "{recorded}");
    assert!(recorded.contains("sk-ant-oat01-\u{2022}"), "{recorded}");
    assert_eq!(done.state, "done", "{:?}", done.diagnostics);
    assert_eq!(done.task, "login");
    assert!(
        done.login_urls
            .iter()
            .any(|url| url.url == "https://login.standin.test/oauth?code=abc" && url.openable),
        "{:?}",
        done.login_urls
    );
    let status = claude_status(&fixture.paths);
    let signed = status
        .sign_in
        .clone()
        .expect("the status names the sign-in");
    assert_eq!(signed.kind, "subscription");
    assert!(!signed.valid_until.is_empty() && signed.used, "{signed:?}");
    assert!(status.logged_in);
    let stored = humanitl_sandbox::agent::depot::sign_in::lookup(&fixture.paths, &keys, "claude")
        .unwrap()
        .expect("the token is stored");
    assert_eq!(stored.expose(), SIGN_IN_TOKEN);
    let record = std::fs::read_to_string(humanitl_sandbox::agent::depot::sign_in::record_path(
        &fixture.paths,
        "claude",
    ))
    .unwrap();
    for (what, text) in [
        ("the outcome", format!("{done:?} {two:?} {wrapped:?}")),
        (
            "the recorded terminal",
            format!("{recorded} {two_recorded}"),
        ),
        ("the status", format!("{status:?}")),
        ("the record", record),
        ("the log", log_lines()),
        ("the audit channel", notices.lock().unwrap().join("\n")),
    ] {
        assert!(!text.contains(SIGN_IN_PIECE), "the token in {what}: {text}");
    }

    // 3. The next session finds the variable set and the token nowhere else.
    let acknowledge = Some(v1::CloudNoticeFor {
        agent: "claude".to_owned(),
        provider: "api.anthropic.com".to_owned(),
    });
    let (output, holding) =
        session_watched_from_the_host(&service, &fixture.work, acknowledge.clone(), SIGN_IN_PIECE)
            .await;
    assert!(
        output.contains("token: in CLAUDE_CODE_OAUTH_TOKEN"),
        "output={output:?}"
    );
    // Seen from the host: the token stands in no `argv` of this machine, of
    // the sandbox backend neither; only in the environment of the agent and its
    // children, set by the launcher that became the agent.
    assert!(
        !holding.is_empty() && holding.iter().all(|place| place.ends_with("/environ")),
        "the token in an argv, or nowhere: {holding:?}"
    );
    assert!(output.contains("configuration: clean"), "{output}");
    assert!(output.contains("claude-standin> ready"), "{output}");
    assert!(!output.contains("token: in another variable"), "{output}");
    assert!(!output.contains("token: in an argv"), "{output}");
    assert!(
        !output.contains("token: in the environment of another process"),
        "{output}"
    );
    assert!(!output.contains(SIGN_IN_PIECE), "{output}");
    assert!(!log_lines().contains(SIGN_IN_PIECE), "the token in the log");
    for _ in 0..300 {
        if service.can_start() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // 4. Logout: the next session starts without the token.
    humanitl_ipc::agents::answer(
        &fixture.paths,
        &humanitl_config::agents::SourceLock::none(),
        None,
        &service.credential_keys(),
        Some(v1::agents_request::Op::Logout(v1::agents_request::Agent {
            agent: "claude".to_owned(),
        })),
    )
    .expect("the sign-in is removed");
    assert!(claude_status(&fixture.paths).sign_in.is_none());
    let (output, found) = follow_up_with(&service, &fixture.work, "direct", acknowledge).await;
    assert!(
        output.contains("login prompt"),
        "output={output:?} found={found:?}"
    );
    assert!(
        !output.contains("token: in CLAUDE_CODE_OAUTH_TOKEN"),
        "{output}"
    );
}
