//! Ein frischer Hintergrunddienst schickt von sich aus keine Anfrage hinaus
//! (GitHub #204).
//!
//! Der Test startet das gebaute Binary in einem eigenen XDG-Baum mit der
//! Vorgabe-Konfiguration. Geändert ist nur der Namensdienst: Er zeigt auf
//! einen Stellvertreter am Loopback, der jede Frage zählt
//! (`resolver.nameserver`). Jeder Weg hinaus, den der Dienst für sich selbst
//! baut (Update-Prüfung, Probe des Modellservers, Prüfung des
//! Entscheidungs-Proxys), löst einen Namen über diesen Port auf
//! (`humanitl_proxy::ResolverPort`), bevor er sich verbindet; ein Ziel als
//! IP-Literal kennt die Vorgabe nicht (`llm.endpoint` ist leer). Kein Test
//! braucht das echte Netz.
//!
//! Im Testfenster fragt der Test den Dienst so, wie es die App und
//! `humanitl settings` von sich aus tun: `GetInfo` und `Update(Check)` ohne
//! `force`, beim Start und danach in Abständen. Der Stellvertreter darf dabei
//! keine Frage sehen. Am Ende belegt eine ausdrückliche Prüfung (`force`),
//! dass der Stellvertreter den Weg der Update-Prüfung wirklich sieht; ohne
//! diese Gegenprobe bliebe der Test auch dann grün, wenn die Prüfung an ihm
//! vorbei ginge.
//!
//! **Grenzen.** Der Test sieht Namensauflösungen über den Resolver von
//! Humanitl in einem festen Fenster von wenigen Sekunden. Eine Verbindung zu
//! einer IP-Adresse ohne Namen sieht er nicht, ebenso wenig eine Anfrage, die
//! erst nach dem Fenster käme, oder ein Programm, das der Dienst startet und
//! das selbst auflöst. Ein Lauf in einem eigenen Netz-Namensraum, der jede
//! Verbindung zählt, wäre der stärkere Beweis und ist ein eigenes Issue.
//!
//! Der Socket-Pfad muss in `sun_path` passen (108 Bytes), deshalb liegt das
//! Wegwerf-Verzeichnis unter `/tmp`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use humanitl_ipc::{auth, client, v1};
use tokio_stream::StreamExt as _;

/// Wie lange der Dienst im Testfenster läuft.
const WINDOW: Duration = Duration::from_secs(3);

/// Wie oft der Test im Fenster nach Updates fragt, wie die App stündlich.
const POLLS: u32 = 3;

/// Ein Namensdienst am Loopback, der jede Frage zählt und mit `NXDOMAIN`
/// antwortet, über UDP und TCP auf demselben Port.
struct RecordingNameserver {
    port: u16,
    seen: Arc<AtomicUsize>,
}

impl RecordingNameserver {
    async fn start() -> Self {
        let (udp, tcp, port) = Self::bind().await;
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&seen);
        tokio::spawn(async move {
            let mut buf = [0_u8; 1500];
            while let Ok((n, from)) = udp.recv_from(&mut buf).await {
                counter.fetch_add(1, Ordering::SeqCst);
                if let Some(answer) = nxdomain(&buf[..n]) {
                    let _ = udp.send_to(&answer, from).await;
                }
            }
        });
        let counter = Arc::clone(&seen);
        tokio::spawn(async move {
            while let Ok((stream, _)) = tcp.accept().await {
                counter.fetch_add(1, Ordering::SeqCst);
                drop(stream);
            }
        });
        Self { port, seen }
    }

    /// UDP und TCP auf demselben freien Port. Ist der Port, den das System
    /// für UDP gewählt hat, für TCP schon vergeben, versucht es einen
    /// anderen, höchstens 20-mal.
    async fn bind() -> (tokio::net::UdpSocket, tokio::net::TcpListener, u16) {
        for _ in 0..20 {
            let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let port = udp.local_addr().unwrap().port();
            if let Ok(tcp) = tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
                return (udp, tcp, port);
            }
        }
        panic!("no port free for both UDP and TCP on 127.0.0.1 after 20 tries");
    }

    fn seen(&self) -> usize {
        self.seen.load(Ordering::SeqCst)
    }
}

/// Die Frage als Antwort zurück: QR gesetzt, RCODE 3 (`NXDOMAIN`). Mehr
/// braucht der Resolver nicht, um aufzugeben, statt auf eine Frist zu warten.
fn nxdomain(query: &[u8]) -> Option<Vec<u8>> {
    if query.len() < 12 {
        return None;
    }
    let mut answer = query.to_vec();
    answer[2] |= 0x80;
    answer[3] = (answer[3] & 0xF0) | 0x80 | 0x03;
    Some(answer)
}

/// Der laufende Dienst in seinem Wegwerf-Baum; endet mit dem Test.
struct Daemon {
    dir: tempfile::TempDir,
    child: Child,
}

impl Daemon {
    fn start(nameserver_port: u16) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("hum")
            .tempdir_in("/tmp")
            .expect("a short temporary directory for sun_path");
        for name in ["run", "data", "config", "home"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        let config = dir.path().join("config").join("humanitl");
        std::fs::create_dir_all(&config).unwrap();
        // Nur der Namensdienst; `update.check` und alles andere bleibt bei
        // der Vorgabe.
        std::fs::write(
            config.join("config.toml"),
            format!("[resolver]\nnameserver = \"127.0.0.1:{nameserver_port}\"\n"),
        )
        .unwrap();
        let child = spawn(dir.path());
        Self { dir, child }
    }

    fn runtime(&self) -> std::path::PathBuf {
        self.dir.path().join("run").join("humanitl")
    }

    async fn connect(&self) -> client::Client {
        let token_path = self.runtime().join("token");
        let socket = self.runtime().join("daemon.sock");
        for path in [&token_path, &socket] {
            await_path(path).await;
        }
        let token = auth::read_token(&token_path).unwrap();
        client::connect_at(&socket, &token).await.unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Ok(pid) = i32::try_from(self.child.id()) {
            // SAFETY: `kill` mit einer eigenen, noch nicht abgeernteten Kind-PID.
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
        }
        for _ in 0..1000 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn(dir: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_humanitld"))
        .env("XDG_RUNTIME_DIR", dir.join("run"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("HOME", dir.join("home"))
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the daemon binary must start")
}

/// Wartet höchstens zehn Sekunden auf eine Datei.
async fn await_path(path: &Path) {
    for _ in 0..1000 {
        if path.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{} never appeared", path.display());
}

/// `Update(Check)` wie die App; das Ergebnis zählt hier nicht, nur ob der
/// Dienst dabei hinausgeht.
async fn check(grpc: &mut client::Client, force: bool) -> Result<(), tonic::Status> {
    let request = v1::UpdateRequest {
        op: Some(v1::update_request::Op::Check(v1::update_request::Check {
            force,
            appimage: String::new(),
        })),
    };
    let mut stream = tokio::time::timeout(Duration::from_secs(30), grpc.update(request))
        .await
        .expect("Update(Check) answers within 30 seconds")?
        .into_inner();
    while let Some(event) = tokio::time::timeout(Duration::from_secs(30), stream.next())
        .await
        .expect("the update stream ends within 30 seconds")
    {
        event?;
    }
    Ok(())
}

#[tokio::test]
async fn a_fresh_background_service_sends_no_request_on_its_own() {
    let nameserver = RecordingNameserver::start().await;
    let daemon = Daemon::start(nameserver.port);
    let mut grpc = daemon.connect().await;

    let info = grpc.get_info(()).await.unwrap().into_inner();
    assert!(
        info.capabilities.iter().any(|name| name == "update"),
        "without the update path this test would prove nothing: {:?}",
        info.capabilities
    );

    let pause = WINDOW / POLLS;
    for _ in 0..POLLS {
        check(&mut grpc, false)
            .await
            .expect("an unforced check answers with the remembered state");
        tokio::time::sleep(pause).await;
    }
    assert_eq!(
        nameserver.seen(),
        0,
        "the background service looked up a name on its own; with the default configuration \
         nothing may leave (GitHub #204)"
    );

    // Die Gegenprobe: Wer ausdrücklich prüft, geht hinaus, und der
    // Stellvertreter sieht es. Die Prüfung selbst scheitert an `NXDOMAIN`.
    let _ = check(&mut grpc, true).await;
    assert!(
        nameserver.seen() > 0,
        "an explicit check must reach the recording nameserver, or the window above proved nothing"
    );
}
