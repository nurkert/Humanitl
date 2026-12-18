//! Ein frischer Hintergrunddienst schickt von sich aus keine Anfrage hinaus
//! (GitHub #204, #206).
//!
//! Der Test startet das gebaute Binary in einem eigenen XDG-Baum mit der
//! Vorgabe-Konfiguration. Geändert ist nur der Namensdienst: Er zeigt auf
//! einen Stellvertreter am Loopback, der jede Frage zählt
//! (`resolver.nameserver`). Kein Test braucht das echte Netz.
//!
//! **Jede Verbindung, nicht nur jeder Name** (GitHub #206). Unter Linux läuft
//! der Dienst in einem eigenen Benutzer- und Netz-Namensraum, beides ohne
//! Privileg, in dem es nur Loopback gibt (`no_request_on_its_own/sealed.rs`).
//! Eine Abhörstelle auf Loopback zählt dort jedes Paket, das der Dienst oder
//! ein Programm, das er startet, an eine Adresse außerhalb schickt, ob mit
//! Namen oder als IP-Literal, und jede Namensfrage, die als Paket an Port 53
//! geht (`getaddrinfo` fragt so den Resolver des Systems). Zwei
//! Probe-Datagramme vor dem Start des Dienstes belegen, dass die Abhörstelle
//! sieht, was hinausgeht. Wo das System keinen Namensraum ohne Privileg
//! erlaubt, sagt der Test das und prüft nur die Namen; unter CI fällt er
//! dann, damit die Lücke nicht still grün wird. macOS hat keine
//! Namensräume; dort prüft er ebenfalls nur die Namen.
//!
//! Der Namensraum trennt nur das Netz. Was über einen lokalen Unix-Socket zu
//! einem Dienst des Rechners geht (ein Cache für Namen, D-Bus), ist kein
//! Paket auf Loopback und für die Abhörstelle unsichtbar; ein solcher Dienst
//! könnte dann selbst hinausgehen. Die Variablen des Session- und System-Bus
//! nimmt der Test dem Dienst deshalb aus der Umgebung.
//!
//! **Jeder eigene Zeitgeber, nicht nur drei Sekunden** (GitHub #206). Der Dienst
//! läuft im verkürzten Takt eines Testbaus (`HUMANITL_TEST_PACE`, `pace.rs`):
//! ein Tag wird eine Sekunde. Das Fenster endet nicht nach einer festen Zeit,
//! sondern erst, wenn jeder eigene Zeitgeber einen vollen Durchlauf gemacht
//! hat ([`TIMERS`]): die Runde der Agent-Updates ihre erste Runde und eine
//! weitere, der tägliche Aufräumlauf seinen Lauf beim Start und den nächsten,
//! der Wächter über ein ersetztes Programm zwei Blicke. Den Wächter gibt es
//! mit Socket-Aktivierung; der Test übergibt dem Dienst deshalb unter Linux
//! den Socket wie systemd (`LISTEN_FDS`, `LISTEN_PID`, Deskriptor 3). Jeder
//! Zeitgeber schreibt bei jedem Auslösen eine Zeile `own timer fired`, an der
//! der Test zählt; eine Zeile, die nicht kommt, lässt den Test fallen, statt
//! ein leeres Fenster als Beweis gelten zu lassen. Das Fenster dauert
//! außerdem mindestens [`MIN_WINDOW`], so lange wie das alte feste Fenster
//! und länger als die längste verkürzte Spanne.
//!
//! Im Fenster fragt der Test den Dienst so, wie es die App und
//! `humanitl settings` von sich aus tun: `GetInfo` und `Update(Check)` ohne
//! `force`. Am Ende belegt eine ausdrückliche Prüfung (`force`), dass der
//! Stellvertreter den Weg der Update-Prüfung wirklich sieht; ohne diese
//! Gegenprobe bliebe der Test auch dann grün, wenn die Prüfung an ihm vorbei
//! ginge.
//!
//! **Grenzen.** Ein Zeitgeber, der seine Spanne nicht aus dem Takt des
//! Dienstes nimmt, läuft im echten Takt und fiele erst nach dem Fenster. Wege
//! über lokale Unix-Sockets zu Diensten des Rechners sieht die Abhörstelle
//! nicht (oben). Was
//! erst auf eine Handlung hin geschieht, die der Test nicht nachstellt (etwa
//! eine Sitzung), deckt er nicht ab.
//!
//! Der Socket-Pfad muss in `sun_path` passen (108 Bytes), deshalb liegt das
//! Wegwerf-Verzeichnis unter `/tmp`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(target_os = "linux")]
#[path = "no_request_on_its_own/sealed.rs"]
mod sealed;

/// Ohne Netz-Namensräume gibt es keine Abhörstelle; `Option<Sealed>` ist
/// dort immer `None`.
#[cfg(not(target_os = "linux"))]
mod sealed {
    /// Ein Namensraum, den es auf diesem System nicht gibt.
    pub enum Sealed {}

    impl Sealed {
        pub fn outside(&self) -> Vec<String> {
            match *self {}
        }

        pub fn canaries_seen(&self) -> (bool, bool) {
            match *self {}
        }
    }
}

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use humanitl_ipc::{auth, client, v1};
use tokio_stream::StreamExt as _;

/// Der Teiler des Takts: Ein Tag des Dienstes dauert eine Sekunde.
const PACE: &str = "86400";

/// Die eigenen Zeitgeber des Dienstes, und wie oft jeder ausgelöst haben
/// muss, bis er einen vollen Durchlauf gemacht hat. Die Runde der
/// Agent-Updates: erste Runde, dann eine Runde im Abstand. Der Aufräumlauf:
/// beim Start, dann einen Tag später. Der Wächter über ein ersetztes
/// Programm: zwei Blicke.
///
/// Ein neuer eigener Zeitgeber gehört hierher, jeder mit einer Spanne über
/// einem Tag in jedem Fall: [`MIN_WINDOW`] deckt nur Spannen bis zu einem
/// Tag, und erst ein Eintrag hier hält das Fenster offen, bis er lief.
#[cfg(target_os = "linux")]
const TIMERS: &[(&str, usize)] = &[("agent_updates", 2), ("purge", 2), ("replaced", 2)];

/// Ohne systemd gibt es den Wächter über ein ersetztes Programm nicht.
#[cfg(not(target_os = "linux"))]
const TIMERS: &[(&str, usize)] = &[("agent_updates", 2), ("purge", 2)];

/// Wie lange das Fenster in Echtzeit mindestens dauert: so lange wie das alte
/// feste Fenster (3 s) und länger als die längste verkürzte Spanne (ein Tag
/// des Dienstes, [`PACE`]: 1 s).
const MIN_WINDOW: Duration = Duration::from_secs(3);

/// Wie lange der Test höchstens auf die Durchläufe wartet.
const CYCLE_LIMIT: Duration = Duration::from_secs(30);

/// Der Abstand der Fragen, die der Test wie die App stellt.
const POLL: Duration = Duration::from_millis(250);

/// Wie lange der Test nach dem letzten Durchlauf noch zuhört: Ein Paket einer
/// Verbindung, die ein Zeitgeber eben begann, braucht einen Augenblick.
const DRAIN: Duration = Duration::from_millis(500);

/// Ein Namensdienst am Loopback, der jede Frage zählt und mit `NXDOMAIN`
/// antwortet, über UDP und TCP auf demselben Port.
struct RecordingNameserver {
    addr: SocketAddr,
    seen: Arc<AtomicUsize>,
}

impl RecordingNameserver {
    /// Ein Namensdienst im Netz des Tests, auf einem freien Port.
    async fn start() -> Self {
        let (udp, tcp) = Self::bind().await;
        Self::serve(udp, tcp)
    }

    /// Ein Namensdienst auf zwei Sockets, die schon gebunden sind, etwa im
    /// Namensraum des Dienstes.
    #[cfg(target_os = "linux")]
    fn on(udp: std::net::UdpSocket, tcp: std::net::TcpListener) -> Self {
        Self::serve(
            tokio::net::UdpSocket::from_std(udp).unwrap(),
            tokio::net::TcpListener::from_std(tcp).unwrap(),
        )
    }

    fn serve(udp: tokio::net::UdpSocket, tcp: tokio::net::TcpListener) -> Self {
        let addr = udp.local_addr().unwrap();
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
        Self { addr, seen }
    }

    /// UDP und TCP auf demselben freien Port. Ist der Port, den das System
    /// für UDP gewählt hat, für TCP schon vergeben, versucht es einen
    /// anderen, höchstens 20-mal.
    async fn bind() -> (tokio::net::UdpSocket, tokio::net::TcpListener) {
        for _ in 0..20 {
            let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let port = udp.local_addr().unwrap().port();
            if let Ok(tcp) = tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
                return (udp, tcp);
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

/// Was der Dienst neben sich hat: den Namensdienst und, wo es einen
/// Namensraum gibt, die Abhörstelle.
struct Surroundings {
    nameserver: RecordingNameserver,
    sealed: Option<sealed::Sealed>,
}

impl Daemon {
    /// Startet den Dienst, unter Linux in einem eigenen Netz-Namensraum.
    async fn start() -> (Self, Surroundings) {
        let dir = tempfile::Builder::new()
            .prefix("hum")
            .tempdir_in("/tmp")
            .expect("a short temporary directory for sun_path");
        for name in ["run", "data", "config", "home"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }

        #[cfg(target_os = "linux")]
        {
            write_config(dir.path(), sealed::NAMESERVER.into());
            match sealed::spawn(&mut command(dir.path())) {
                Ok((child, sealed)) => {
                    let (udp, tcp) = (
                        sealed.nameserver_udp.try_clone().unwrap(),
                        sealed.nameserver_tcp.try_clone().unwrap(),
                    );
                    let surroundings = Surroundings {
                        nameserver: RecordingNameserver::on(udp, tcp),
                        sealed: Some(sealed),
                    };
                    return (Self { dir, child }, surroundings);
                }
                Err(error) => {
                    assert!(
                        std::env::var_os("CI").is_none(),
                        "no unprivileged user and network namespace on this CI runner ({error}); \
                         without it the test sees only name lookups, not connections (GitHub #206)"
                    );
                    eprintln!(
                        "no_request_on_its_own: no unprivileged user and network namespace here \
                         ({error}); checking name lookups only, connections to literal addresses \
                         are not observed"
                    );
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        eprintln!(
            "no_request_on_its_own: this system has no network namespaces; checking name \
             lookups only, connections to literal addresses are not observed"
        );

        let nameserver = RecordingNameserver::start().await;
        write_config(dir.path(), nameserver.addr);
        let child = command(dir.path())
            .spawn()
            .expect("the daemon binary must start");
        (
            Self { dir, child },
            Surroundings {
                nameserver,
                sealed: None,
            },
        )
    }

    fn runtime(&self) -> PathBuf {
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

    /// Wie oft der Zeitgeber `timer` bisher auslöste, nach dem Protokoll des
    /// Dienstes.
    fn fired(&self, timer: &str) -> usize {
        let log = std::fs::read_to_string(log_path(self.dir.path())).unwrap_or_default();
        let name = format!("\"timer\":\"{timer}\"");
        log.lines()
            .filter(|line| line.contains("own timer fired") && line.contains(&name))
            .count()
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

/// Nur der Namensdienst; `update.check` und alles andere bleibt bei der
/// Vorgabe.
fn write_config(dir: &Path, nameserver: SocketAddr) {
    let config = dir.join("config").join("humanitl");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        format!("[resolver]\nnameserver = \"{nameserver}\"\n"),
    )
    .unwrap();
}

fn log_path(dir: &Path) -> PathBuf {
    dir.join("humanitld.log")
}

/// Der Aufruf des Dienstes: eigener Baum, verkürzter Takt, die Zeilen der
/// Zeitgeber in einer Datei, die der Test liest, und unter Linux der Socket
/// des Dienstes übergeben wie von systemd ([`hand_over_socket`]).
fn command(dir: &Path) -> Command {
    let log = std::fs::File::create(log_path(dir)).unwrap();
    #[cfg(target_os = "linux")]
    let mut command = hand_over_socket(dir);
    #[cfg(not(target_os = "linux"))]
    let mut command = Command::new(env!("CARGO_BIN_EXE_humanitld"));
    command
        // Kein Weg zu den Bussen des Rechners: Was dort hinausginge, sähe die
        // Abhörstelle nicht.
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("DBUS_SYSTEM_BUS_ADDRESS")
        .env("XDG_RUNTIME_DIR", dir.join("run"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("HOME", dir.join("home"))
        .env("HUMANITL_TEST_PACE", PACE)
        .env("RUST_LOG", "warn,humanitl::timer=debug")
        .stderr(log);
    command
}

/// Startet den Dienst mit `daemon.sock` als Deskriptor 3, `LISTEN_FDS=1` und
/// `LISTEN_PID`, wie systemd es täte, damit auch der Wächter über ein
/// ersetztes Programm läuft.
///
/// Der Test bindet den Socket selbst. `LISTEN_PID` muss die Nummer des
/// Dienstes sein, die erst nach dem `fork` feststeht; `sh` setzt sie mit `$$`
/// und behält sie beim `exec`, wie im Test `socket_activation`. Die Prüfung
/// des Dienstes bleibt dieselbe wie unter systemd. Nur unter Linux: Dort
/// gibt es systemd und den Wächter, der `/proc/self/exe` liest.
#[cfg(target_os = "linux")]
fn hand_over_socket(dir: &Path) -> Command {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::process::CommandExt as _;

    let runtime = dir.join("run").join("humanitl");
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let socket = runtime.join("daemon.sock");
    // Ein zweiter Aufruf nach einem gescheiterten Namensraum bindet neu.
    let _ = std::fs::remove_file(&socket);
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg("LISTEN_PID=$$ LISTEN_FDS=1 exec \"$0\"")
        .arg(env!("CARGO_BIN_EXE_humanitld"));
    // SAFETY: Im Kind zwischen `fork` und `exec` nur `dup2` und `fcntl` auf
    // dem Deskriptor des Sockets, den der Abschluss besitzt.
    unsafe {
        command.pre_exec(move || {
            let fd = listener.as_raw_fd();
            if fd == 3 {
                let flags = libc::fcntl(fd, libc::F_GETFD);
                if flags < 0 || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            } else if libc::dup2(fd, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command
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

/// Fragt wie die App, bis jeder eigene Zeitgeber einen vollen Durchlauf
/// gemacht hat und mindestens [`MIN_WINDOW`] vergangen ist, höchstens
/// [`CYCLE_LIMIT`].
async fn run_every_timer_once(daemon: &Daemon, grpc: &mut client::Client) {
    let started = Instant::now();
    loop {
        check(grpc, false)
            .await
            .expect("an unforced check answers with the remembered state");
        let pending: Vec<(&str, usize)> = TIMERS
            .iter()
            .filter_map(|&(timer, needed)| {
                let fired = daemon.fired(timer);
                (fired < needed).then_some((timer, fired))
            })
            .collect();
        if pending.is_empty() && started.elapsed() >= MIN_WINDOW {
            return;
        }
        assert!(
            started.elapsed() < CYCLE_LIMIT,
            "these own timers did not complete a cycle within {CYCLE_LIMIT:?} (fired so far): \
             {pending:?}; without it the window proves nothing about them (GitHub #206)"
        );
        tokio::time::sleep(POLL).await;
    }
}

#[tokio::test]
async fn a_fresh_background_service_sends_no_request_on_its_own() {
    let (daemon, around) = Daemon::start().await;
    if let Some(sealed) = &around.sealed {
        // Die Abhörstelle sieht, was hinausgeht: Beide Proben, die das Kind
        // vor dem Start des Dienstes schickte, sind angekommen.
        let deadline = Instant::now() + Duration::from_secs(5);
        while sealed.canaries_seen() != (true, true) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            sealed.canaries_seen(),
            (true, true),
            "the tap missed a probe datagram sent to an outside address; it would miss the \
             service's traffic as well"
        );
    }
    let mut grpc = daemon.connect().await;

    let info = grpc.get_info(()).await.unwrap().into_inner();
    assert!(
        info.capabilities.iter().any(|name| name == "update"),
        "without the update path this test would prove nothing: {:?}",
        info.capabilities
    );

    run_every_timer_once(&daemon, &mut grpc).await;
    tokio::time::sleep(DRAIN).await;

    assert_eq!(
        around.nameserver.seen(),
        0,
        "the background service looked up a name on its own; with the default configuration \
         nothing may leave (GitHub #204)"
    );
    if let Some(outside) = around.sealed.as_ref().map(sealed::Sealed::outside) {
        assert!(
            outside.is_empty(),
            "the background service sent packets to addresses outside loopback, or asked a \
             nameserver past Humanitl's resolver, on its own; with the default configuration \
             nothing may leave (GitHub #206): {outside:?}"
        );
    }

    // Die Gegenprobe: Wer ausdrücklich prüft, geht hinaus, und der
    // Stellvertreter sieht es. Die Prüfung selbst scheitert an `NXDOMAIN`.
    let _ = check(&mut grpc, true).await;
    assert!(
        around.nameserver.seen() > 0,
        "an explicit check must reach the recording nameserver, or the window above proved nothing"
    );
}
