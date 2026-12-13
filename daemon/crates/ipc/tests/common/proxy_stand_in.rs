//! Der Proxy mit Stellvertretern hinter ihm, für die Tests, die einen Agenten
//! im echten Sandbox-Backend installieren und starten
//! (`depot_maintenance.rs`, HUM-563; `agent_contract.rs`, GitHub #201).
//!
//! Der echte Proxy dieser Crate-Familie mit Halte-Warteschlange,
//! Regelspeicher und Frage-Pipeline wie im Daemon, nur dass der Weg hinaus
//! ein Stellvertreter ist: Jeder Name löst auf eine Adresse aus dem
//! Dokumentationsnetz auf, jede Verbindung endet bei einem
//! Stellvertreter-Server im Test, der TLS mit einem Blatt der CA des Proxys
//! spricht. Nichts verlässt den Rechner.
//!
//! Eingebunden mit `#[path]`; nicht jeder Test braucht jede Funktion.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use humanitl_config::{Config, HoldConfig, Limits, Paths, RecorderConfig};
use humanitl_core::{Authority, Diagnostic, HostName, SessionId};
use humanitl_proxy::ca::{CaStore, LeafCache};
use humanitl_proxy::rules_store::RulesStore;
use humanitl_proxy::{
    AskPipeline, AsyncStream, ClientTls, ConnectionContext, Egress, FlowHandler, FlowPipeline,
    HandlerPorts, HoldQueue, ProxyCore, ProxyLimits, ResolveError, Resolver, RulesPipeline,
    SessionSettings, SessionState, TrustAnchors, Upstream,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// Eine Antwort, die ein Test zur Laufzeit berechnet: aus Host, Pfad und dem
/// Kopf der Anfrage den Status (`200 OK`) und den Rumpf, oder `None` für
/// `404`. Gefragt erst, wenn unter `host/path` nichts hinterlegt ist.
pub type Answer = dyn Fn(&str, &str, &str) -> Option<(&'static str, Vec<u8>)> + Send + Sync;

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
/// eine Antwort je Verbindung. Er liefert, was unter `host/path` hinterlegt
/// ist, sonst die [`Answer`] des Tests, sonst `404`, und merkt sich jede
/// Anfrage.
#[derive(Clone)]
pub struct StandIn {
    leaves: Arc<LeafCache>,
    seen: Arc<Mutex<Vec<String>>>,
    files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    answer: Arc<Answer>,
}

impl StandIn {
    /// Hinterlegt `body` unter `host/path`.
    pub fn put(&self, key: impl Into<String>, body: impl Into<Vec<u8>>) {
        self.files.lock().unwrap().insert(key.into(), body.into());
    }

    /// Hinterlegt `body` unter der Adresse `url` (`https://host/path`).
    pub fn serve(&self, url: &str, body: &[u8]) {
        let rest = url.strip_prefix("https://").expect("an https address");
        let key = if rest.contains('/') {
            rest.to_owned()
        } else {
            format!("{rest}/")
        };
        self.put(key, body);
    }

    /// Jede Anfrage als `host/path`, in der Reihenfolge der Ankunft.
    pub fn requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    async fn respond(self, io: tokio::io::DuplexStream, host: HostName) {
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
        let host = host.to_string();
        let key = format!("{host}{path}");
        self.seen.lock().unwrap().push(key.clone());
        let served = self.files.lock().unwrap().get(&key).cloned();
        let (status, body) = match served {
            Some(body) => ("200 OK", body),
            None => (self.answer)(&host, &path, &text).unwrap_or_else(|| {
                (
                    "404 Not Found",
                    b"not served by the stand-in of this test\n".to_vec(),
                )
            }),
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
            tokio::spawn(server.respond(far, host));
            Ok(Box::new(near) as Box<dyn AsyncStream>)
        })
    }
}

/// Der Proxy einer Sitzung mit allem, was Dienst und Test von ihm brauchen.
pub struct Net {
    /// Die Halte-Warteschlange.
    pub queue: Arc<HoldQueue>,
    /// Der Regelspeicher der Sitzung.
    pub rules: Arc<RulesStore>,
    /// Die Einstellungen der Sitzung.
    pub settings: Arc<SessionSettings>,
    /// Der Stellvertreter-Server hinter dem Proxy.
    pub stand_in: StandIn,
    _core: ProxyCore,
}

impl Net {
    /// Der Proxy wie im Daemon für `session`: Regeln vor der Frage-Pipeline,
    /// gehaltene Flows in der Warteschlange mit der Frist `hold_secs`, der
    /// Weg hinaus zum Stellvertreter mit `answer`. Legt die CA unter `paths`
    /// an.
    pub fn start(
        paths: &Paths,
        session: SessionId,
        hold_secs: u64,
        answer: impl Fn(&str, &str, &str) -> Option<(&'static str, Vec<u8>)> + Send + Sync + 'static,
    ) -> Self {
        let ca = Arc::new(CaStore::load_or_create(&paths.ca_dir()).expect("the CA"));
        ca.write_bundle(None).expect("the CA bundle");
        let leaves = Arc::new(LeafCache::new(Arc::clone(&ca), 16));
        let stand_in = StandIn {
            leaves: Arc::clone(&leaves),
            seen: Arc::new(Mutex::new(Vec::new())),
            files: Arc::new(Mutex::new(BTreeMap::new())),
            answer: Arc::new(answer),
        };
        let limits = Limits::default();
        let queue = Arc::new(HoldQueue::new(&limits));
        let settings = Arc::new(SessionSettings::new(SessionState::for_config(
            Config::default().hold.ask_mode,
            hold_secs,
            None,
        )));
        let rules = Arc::new(RulesStore::in_memory(session));
        let ask: Arc<dyn FlowPipeline> = Arc::new(AskPipeline::with_settings(
            Arc::clone(&queue),
            Arc::clone(&settings),
        ));
        let pipeline: Arc<dyn FlowPipeline> = Arc::new(RulesPipeline::new(
            Arc::clone(&queue),
            rules.snapshot(),
            ask,
        ));
        let tls = ClientTls::new(&TrustAnchors::bundled(), &[ca.cert_der().clone()], false)
            .expect("the upstream TLS");
        let upstream = Upstream::new(
            Arc::new(ToStandIn(stand_in.clone())),
            Arc::new(AnyName),
            tls,
            Config::default().resolver.prefer,
            Duration::from_secs(10),
        );
        let proxy_limits = ProxyLimits::from_config(&limits, &RecorderConfig::default())
            .with_hold(&HoldConfig::default());
        let handler = FlowHandler::with_ports(
            Arc::clone(&queue),
            pipeline,
            upstream,
            leaves,
            proxy_limits,
            HandlerPorts {
                settings: Some(Arc::clone(&settings)),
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
        Self {
            queue,
            rules,
            settings,
            stand_in,
            _core: core,
        }
    }
}

/// Ob dieser Rechner einen solchen Test tragen kann: das Sandbox-Backend des
/// Systems, `curl` im `/usr` des Hosts (die Installationsläufe laden damit)
/// und der gebaute Shim. Fehlt etwas, sagt der Test es und endet grün, unter
/// `CI` rot.
pub fn usable(paths: &Paths) -> bool {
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
        return refuse("/usr/bin/curl is missing, and the install runs download with it");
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
