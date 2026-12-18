//! Ein eigener Netz-Namensraum für den Dienst, in dem jedes Paket gezählt
//! wird, das nicht an Loopback geht (GitHub #206).
//!
//! Das Kind des Tests legt vor dem `exec` des Dienstes einen Benutzer- und
//! einen Netz-Namensraum an, beides ohne Privileg (`unshare`), und richtet
//! darin nur Loopback ein. Ohne mehr endete eine Verbindung zu einer Adresse
//! außerhalb sofort mit `ENETUNREACH`, und kein Paket wäre zu sehen. Deshalb
//! zeigt die Standardroute auf Loopback selbst, für IPv4 als gewöhnliche
//! Route, für IPv6 als lokale (eine gewöhnliche Route über Loopback machte
//! IPv6 zu einer verwerfenden, ohne Paket): Jede Verbindung und jedes
//! Datagramm nach außen wird ein Paket auf `lo`, das nirgends ankommt, aber
//! gesehen wird. Ein Paket-Socket auf `lo` (die
//! „Abhörstelle") zählt jedes ausgehende Paket, dessen Ziel nicht Loopback ist,
//! und jede Namensfrage, die als Paket an Port 53 geht, auch an Loopback (etwa
//! an den Stub-Resolver des Systems, den `getaddrinfo` fragte).
//!
//! Der Namensraum trennt nur das Netz, nicht das Dateisystem. Was über einen
//! lokalen Unix-Socket zu einem Dienst des Rechners geht (ein Cache für
//! Namen, D-Bus), ist kein Paket auf Loopback und für die Abhörstelle
//! unsichtbar.
//!
//! Abhörstelle und Namensdienst des Tests entstehen im Kind, also im neuen
//! Namensraum, und kommen über ein Socket-Paar (`SCM_RIGHTS`) zum Test
//! zurück; ein Socket bleibt in dem Namensraum, in dem er entstand. Vor der
//! Übergabe schickt das Kind zwei Probe-Datagramme nach außen
//! ([`CANARY_V4`], [`CANARY_V6`]); sieht die Abhörstelle sie nicht, sieht sie
//! auch sonst nichts, und der Test fällt.
//!
//! Alles im Kind läuft zwischen `fork` und `exec`. Dort ist nur erlaubt, was
//! ein Signal-Handler auch dürfte: rohe Systemaufrufe auf Puffern, die schon
//! vor dem `fork` bereitstanden, kein `malloc`.
#![allow(unsafe_code)]

use std::ffi::CString;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd, RawFd};
use std::os::unix::process::CommandExt as _;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Wo der Namensdienst des Tests im Namensraum des Dienstes lauscht. Der
/// Namensraum ist frisch, jeder Port ist frei; 53 ist es nicht, damit eine
/// Frage an den Port 53 immer eine Frage an einem Resolver von Humanitl
/// vorbei ist.
pub const NAMESERVER: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1053);

/// Das Probe-Datagramm nach außen über IPv4 (TEST-NET-1, RFC 5737).
pub const CANARY_V4: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 9);

/// Das Probe-Datagramm nach außen über IPv6 (Dokumentationspräfix, RFC 3849).
pub const CANARY_V6: SocketAddrV6 =
    SocketAddrV6::new(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1), 9, 0, 0);

/// `PACKET_OUTGOING` aus `<linux/if_packet.h>`: ein Paket, das dieser Rechner
/// sendet. Auf `lo` sieht die Abhörstelle jedes Paket zweimal, gesendet und
/// empfangen; gezählt wird nur das gesendete.
const PACKET_OUTGOING: u8 = 4;

/// `RTN_LOCAL` aus `<linux/rtnetlink.h>`: eine Route, deren Ziele dieser
/// Rechner selbst ist.
const RTN_LOCAL: u32 = 2;

/// `RTF_LOCAL` aus `<linux/ipv6_route.h>`.
const RTF_LOCAL_V6: u32 = 0x8000_0000;

/// `struct rtentry` aus `<linux/route.h>`, für `SIOCADDRT` über IPv4. Die
/// libc-Crate führt sie für glibc nicht.
#[repr(C)]
#[allow(clippy::struct_field_names)]
struct RtEntry {
    rt_pad1: libc::c_ulong,
    rt_dst: libc::sockaddr,
    rt_gateway: libc::sockaddr,
    rt_genmask: libc::sockaddr,
    rt_flags: libc::c_ushort,
    rt_pad2: libc::c_short,
    rt_pad3: libc::c_ulong,
    rt_pad4: *mut libc::c_void,
    rt_metric: libc::c_short,
    rt_dev: *mut libc::c_char,
    rt_mtu: libc::c_ulong,
    rt_window: libc::c_ulong,
    rt_irtt: libc::c_ushort,
}

/// `struct in6_rtmsg` aus `<linux/ipv6_route.h>`, für `SIOCADDRT` über IPv6;
/// die Felder der libc-Crate sind nicht öffentlich.
#[repr(C)]
struct In6RtMsg {
    dst: libc::in6_addr,
    src: libc::in6_addr,
    gateway: libc::in6_addr,
    kind: u32,
    dst_len: u16,
    src_len: u16,
    metric: u32,
    info: libc::c_ulong,
    flags: u32,
    ifindex: libc::c_int,
}

/// Was das Kind vor dem `exec` braucht, fertig gebaut.
struct Prepared {
    uid_map: Vec<u8>,
    gid_map: Vec<u8>,
    setgroups: CString,
    uid_map_path: CString,
    gid_map_path: CString,
    lo: CString,
    child_end: RawFd,
}

/// Der Namensraum des Dienstes, aus Sicht des Tests: die Abhörstelle und der
/// Namensdienst darin.
pub struct Sealed {
    /// Der UDP-Socket des Namensdienstes, an [`NAMESERVER`].
    pub nameserver_udp: std::net::UdpSocket,
    /// Der TCP-Socket des Namensdienstes, an [`NAMESERVER`], schon lauschend.
    pub nameserver_tcp: std::net::TcpListener,
    tap: Tap,
}

impl Sealed {
    /// Was die Abhörstelle bisher sah: Pakete nach außen und Namensfragen an
    /// Port 53, ohne die beiden Probe-Datagramme.
    pub fn outside(&self) -> Vec<String> {
        self.tap.seen.lock().unwrap().outside.clone()
    }

    /// Ob die Abhörstelle beide Probe-Datagramme sah.
    pub fn canaries_seen(&self) -> (bool, bool) {
        let seen = self.tap.seen.lock().unwrap();
        (seen.canary_v4, seen.canary_v6)
    }
}

/// Bereitet `command` so vor, dass der Dienst in einem eigenen Namensraum
/// startet, startet ihn und holt Abhörstelle und Namensdienst zurück.
///
/// # Errors
///
/// Wenn das System keinen Benutzer-Namensraum ohne Privileg erlaubt, oder
/// wenn darin Loopback, Routen oder Sockets nicht entstehen; dann startet
/// kein Dienst.
pub fn spawn(command: &mut Command) -> io::Result<(std::process::Child, Sealed)> {
    let mut pair = [0 as RawFd; 2];
    // SAFETY: `pair` hat Platz für zwei Deskriptoren.
    if unsafe {
        libc::socketpair(
            libc::AF_UNIX,
            libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC,
            0,
            pair.as_mut_ptr(),
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Beide Deskriptoren sind frisch und gehören nur hierher.
    let (parent_end, child_end) =
        unsafe { (OwnedFd::from_raw_fd(pair[0]), OwnedFd::from_raw_fd(pair[1])) };
    // SAFETY: `getuid` und `getgid` können nicht scheitern.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let prepared = Prepared {
        uid_map: format!("{uid} {uid} 1").into_bytes(),
        gid_map: format!("{gid} {gid} 1").into_bytes(),
        setgroups: CString::new("/proc/self/setgroups").unwrap(),
        uid_map_path: CString::new("/proc/self/uid_map").unwrap(),
        gid_map_path: CString::new("/proc/self/gid_map").unwrap(),
        lo: CString::new("lo").unwrap(),
        child_end: child_end.as_raw_fd(),
    };
    // SAFETY: Der Abschluss läuft im Kind zwischen `fork` und `exec` und ruft
    // nur Systemaufrufe auf Puffern, die `prepared` schon hält.
    unsafe {
        command.pre_exec(move || seal_in_child(&prepared));
    }
    let mut child = command.spawn()?;
    drop(child_end);
    match take_over(&parent_end) {
        Ok(sealed) => Ok((child, sealed)),
        Err(error) => {
            // Ohne Abhörstelle bleibt kein Dienst zurück.
            let _ = child.kill();
            let _ = child.wait();
            Err(error)
        }
    }
}

/// Die drei Deskriptoren aus dem Kind, als Abhörstelle und Namensdienst.
fn take_over(parent_end: &OwnedFd) -> io::Result<Sealed> {
    let [tap, udp, tcp] = receive_fds(parent_end)?;
    // SAFETY: Die drei Deskriptoren kamen eben über `SCM_RIGHTS` und gehören
    // nur diesem Prozess.
    let (tap, udp, tcp) = unsafe {
        (
            OwnedFd::from_raw_fd(tap),
            std::net::UdpSocket::from_raw_fd(udp),
            std::net::TcpListener::from_raw_fd(tcp),
        )
    };
    Ok(Sealed {
        nameserver_udp: udp,
        nameserver_tcp: tcp,
        tap: Tap::start(tap)?,
    })
}

/// Gibt `-1` als Fehler des letzten Systemaufrufs zurück.
fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

/// Schreibt `content` in die Datei `path`, wie es `uid_map` verlangt: in
/// einem einzigen `write`.
///
/// # Safety
///
/// Nur zwischen `fork` und `exec`: kein `malloc`, nur Systemaufrufe.
unsafe fn write_file(path: &CString, content: &[u8]) -> io::Result<()> {
    // SAFETY: `path` ist ein gültiger C-String.
    let fd = check(unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC) })?;
    // SAFETY: `content` ist ein gültiger Puffer seiner Länge.
    let written = unsafe { libc::write(fd, content.as_ptr().cast(), content.len()) };
    // SAFETY: `fd` gehört nur hierher.
    unsafe { libc::close(fd) };
    if written < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Ein `sockaddr_in` für `addr`.
#[allow(clippy::cast_possible_truncation)]
fn sockaddr_v4(addr: SocketAddrV4) -> libc::sockaddr_in {
    // SAFETY: Eine Null-Struktur ist ein gültiges `sockaddr_in`.
    let mut raw: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    raw.sin_family = libc::AF_INET as libc::sa_family_t;
    raw.sin_port = addr.port().to_be();
    raw.sin_addr = libc::in_addr {
        s_addr: u32::from_ne_bytes(addr.ip().octets()),
    };
    raw
}

/// Ein `sockaddr_in6` für `addr`.
#[allow(clippy::cast_possible_truncation)]
fn sockaddr_v6(addr: SocketAddrV6) -> libc::sockaddr_in6 {
    // SAFETY: Eine Null-Struktur ist ein gültiges `sockaddr_in6`.
    let mut raw: libc::sockaddr_in6 = unsafe { std::mem::zeroed() };
    raw.sin6_family = libc::AF_INET6 as libc::sa_family_t;
    raw.sin6_port = addr.port().to_be();
    raw.sin6_addr = libc::in6_addr {
        s6_addr: addr.ip().octets(),
    };
    raw
}

/// Der Teil im Kind: Namensräume, Loopback, Routen, Sockets, Übergabe.
///
/// Kein `malloc`, keine Sperre: Nur Systemaufrufe auf Werten, die schon auf
/// dem Stapel oder in `prepared` liegen.
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
fn seal_in_child(prepared: &Prepared) -> io::Result<()> {
    // SAFETY: Jeder Aufruf unten ist ein Systemaufruf mit Zeigern auf
    // gültige, richtig große Strukturen; nichts davon teilt Zustand mit dem
    // Elternprozess.
    unsafe {
        check(libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET))?;
        write_file(&prepared.setgroups, b"deny")?;
        write_file(&prepared.uid_map_path, &prepared.uid_map)?;
        write_file(&prepared.gid_map_path, &prepared.gid_map)?;

        let v4 = check(libc::socket(
            libc::AF_INET,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            0,
        ))?;
        let v6 = check(libc::socket(
            libc::AF_INET6,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            0,
        ))?;

        // Loopback hoch.
        let mut ifr: libc::ifreq = std::mem::zeroed();
        for (slot, byte) in ifr.ifr_name.iter_mut().zip(prepared.lo.as_bytes()) {
            *slot = *byte as libc::c_char;
        }
        check(libc::ioctl(v4, libc::SIOCGIFFLAGS, &mut ifr))?;
        ifr.ifr_ifru.ifru_flags |= libc::IFF_UP as libc::c_short;
        check(libc::ioctl(v4, libc::SIOCSIFFLAGS, &mut ifr))?;
        check(libc::ioctl(v4, libc::SIOCGIFINDEX, &mut ifr))?;
        let lo_index = ifr.ifr_ifru.ifru_ifindex;

        // Die Standardroute über Loopback, IPv4 und IPv6.
        let mut route: RtEntry = std::mem::zeroed();
        route.rt_dst.sa_family = libc::AF_INET as libc::sa_family_t;
        route.rt_genmask.sa_family = libc::AF_INET as libc::sa_family_t;
        route.rt_flags = libc::RTF_UP;
        route.rt_dev = prepared.lo.as_ptr().cast_mut();
        check(libc::ioctl(v4, libc::SIOCADDRT, &mut route))?;
        let mut route6: In6RtMsg = std::mem::zeroed();
        // IPv6 macht aus einer gewöhnlichen Route über Loopback eine
        // verwerfende, ohne Paket; eine lokale Route lässt jede Verbindung
        // als Paket auf `lo` erscheinen, das gleich abgewiesen wird.
        route6.kind = RTN_LOCAL;
        route6.flags = u32::from(libc::RTF_UP) | RTF_LOCAL_V6;
        route6.metric = 1;
        route6.ifindex = lo_index;
        check(libc::ioctl(v6, libc::SIOCADDRT, &mut route6))?;

        // Die Abhörstelle zuerst, damit sie die Proben sieht.
        let tap = check(libc::socket(
            libc::AF_PACKET,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            i32::from((libc::ETH_P_ALL as u16).to_be()),
        ))?;

        // Der Namensdienst des Tests.
        let udp = check(libc::socket(
            libc::AF_INET,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        ))?;
        let tcp = check(libc::socket(
            libc::AF_INET,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        ))?;
        let at = sockaddr_v4(NAMESERVER);
        let at_len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
        check(libc::bind(udp, (&raw const at).cast(), at_len))?;
        check(libc::bind(tcp, (&raw const at).cast(), at_len))?;
        check(libc::listen(tcp, 16))?;

        // Die beiden Proben nach außen.
        let canary = sockaddr_v4(CANARY_V4);
        check(libc::sendto(
            v4,
            b"canary".as_ptr().cast(),
            6,
            0,
            (&raw const canary).cast(),
            at_len,
        ) as libc::c_int)?;
        let canary6 = sockaddr_v6(CANARY_V6);
        check(libc::sendto(
            v6,
            b"canary".as_ptr().cast(),
            6,
            0,
            (&raw const canary6).cast(),
            std::mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t,
        ) as libc::c_int)?;
        libc::close(v4);
        libc::close(v6);

        // Die Übergabe: drei Deskriptoren in einer Nachricht.
        let fds: [RawFd; 3] = [tap, udp, tcp];
        let mut control = [0_u64; 8];
        let mut byte = [0_u8; 1];
        let mut iov = libc::iovec {
            iov_base: byte.as_mut_ptr().cast(),
            iov_len: 1,
        };
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = &raw mut iov;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = libc::CMSG_SPACE(std::mem::size_of_val(&fds) as u32) as _;
        let header = libc::CMSG_FIRSTHDR(&raw const message);
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(std::mem::size_of_val(&fds) as u32) as _;
        std::ptr::copy_nonoverlapping(
            fds.as_ptr().cast::<u8>(),
            libc::CMSG_DATA(header),
            std::mem::size_of_val(&fds),
        );
        check(libc::sendmsg(prepared.child_end, &raw const message, 0) as libc::c_int)?;
    }
    Ok(())
}

/// Holt die drei Deskriptoren aus dem Kind, höchstens zehn Sekunden.
fn receive_fds(parent_end: &OwnedFd) -> io::Result<[RawFd; 3]> {
    let wait = libc::timeval {
        tv_sec: 10,
        tv_usec: 0,
    };
    // SAFETY: Ein `timeval` für `SO_RCVTIMEO` auf einem eigenen Socket.
    check(unsafe {
        libc::setsockopt(
            parent_end.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&raw const wait).cast(),
            u32::try_from(std::mem::size_of::<libc::timeval>()).unwrap(),
        )
    })?;
    let mut control = [0_u64; 8];
    let mut byte = [0_u8; 1];
    let mut iov = libc::iovec {
        iov_base: byte.as_mut_ptr().cast(),
        iov_len: 1,
    };
    // SAFETY: Ein Null-`msghdr` ist gültig; die Zeiger unten zeigen auf
    // lebende Puffer dieser Funktion.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &raw mut iov;
    message.msg_iovlen = 1;
    message.msg_control = control.as_mut_ptr().cast();
    message.msg_controllen = std::mem::size_of_val(&control) as _;
    // SAFETY: wie oben.
    let got = unsafe { libc::recvmsg(parent_end.as_raw_fd(), &raw mut message, 0) };
    if got < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `recvmsg` hat `message` gefüllt; der Kopf liegt in `control`.
    unsafe {
        let header = libc::CMSG_FIRSTHDR(&raw const message);
        if header.is_null()
            || (*header).cmsg_level != libc::SOL_SOCKET
            || (*header).cmsg_type != libc::SCM_RIGHTS
        {
            return Err(io::Error::other("the child passed no descriptors"));
        }
        let mut fds = [0 as RawFd; 3];
        std::ptr::copy_nonoverlapping(
            libc::CMSG_DATA(header).cast_const(),
            fds.as_mut_ptr().cast::<u8>(),
            std::mem::size_of_val(&fds),
        );
        Ok(fds)
    }
}

/// Was die Abhörstelle sah.
#[derive(Default)]
struct Seen {
    outside: Vec<String>,
    canary_v4: bool,
    canary_v6: bool,
}

/// Die Abhörstelle: ein Faden, der den Paket-Socket liest, bis der Test
/// endet.
struct Tap {
    seen: Arc<Mutex<Seen>>,
    stop: Arc<AtomicBool>,
}

impl Tap {
    fn start(socket: OwnedFd) -> io::Result<Self> {
        let wait = libc::timeval {
            tv_sec: 0,
            tv_usec: 100_000,
        };
        // SAFETY: Ein `timeval` für `SO_RCVTIMEO` auf einem eigenen Socket.
        check(unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVTIMEO,
                (&raw const wait).cast(),
                u32::try_from(std::mem::size_of::<libc::timeval>()).unwrap(),
            )
        })?;
        let seen = Arc::new(Mutex::new(Seen::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (record, done) = (Arc::clone(&seen), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut buf = [0_u8; 2048];
            while !done.load(Ordering::SeqCst) {
                let Some((len, outgoing)) = receive(&socket, &mut buf) else {
                    continue;
                };
                if !outgoing {
                    continue;
                }
                let Some(packet) = Packet::parse(&buf[..len]) else {
                    continue;
                };
                let mut seen = record.lock().unwrap();
                match packet.destination {
                    SocketAddr::V4(at) if at == CANARY_V4 => seen.canary_v4 = true,
                    SocketAddr::V6(at)
                        if at.ip() == CANARY_V6.ip() && at.port() == CANARY_V6.port() =>
                    {
                        seen.canary_v6 = true;
                    }
                    _ if packet.counts() => seen.outside.push(packet.describe()),
                    _ => {}
                }
            }
        });
        Ok(Self { seen, stop })
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Ein Paket der Abhörstelle; zurück kommen Länge und ob es ein gesendetes
/// war. Nach der Frist von `SO_RCVTIMEO` nichts.
fn receive(socket: &OwnedFd, buf: &mut [u8]) -> Option<(usize, bool)> {
    // SAFETY: Eine Null-Struktur ist ein gültiges `sockaddr_ll`.
    let mut from: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
    let mut from_len = u32::try_from(std::mem::size_of::<libc::sockaddr_ll>()).unwrap();
    // SAFETY: `buf` und `from` sind lebende Puffer ihrer Länge.
    let got = unsafe {
        libc::recvfrom(
            socket.as_raw_fd(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            0,
            (&raw mut from).cast(),
            &raw mut from_len,
        )
    };
    let len = usize::try_from(got).ok()?;
    Some((len, from.sll_pkttype == PACKET_OUTGOING))
}

/// Das Ziel eines IP-Pakets und sein Protokoll.
struct Packet {
    destination: SocketAddr,
    protocol: u8,
}

impl Packet {
    /// Liest IPv4 und IPv6 ohne Erweiterungs-Köpfe; der Port ist 0, wo das
    /// Protokoll keinen hat.
    fn parse(packet: &[u8]) -> Option<Self> {
        let version = packet.first()? >> 4;
        let (ip, protocol, payload) = match version {
            4 => {
                let header = usize::from(packet.first()? & 0x0f) * 4;
                let dst: [u8; 4] = packet.get(16..20)?.try_into().ok()?;
                (IpAddr::from(dst), *packet.get(9)?, packet.get(header..)?)
            }
            6 => {
                let dst: [u8; 16] = packet.get(24..40)?.try_into().ok()?;
                (IpAddr::from(dst), *packet.get(6)?, packet.get(40..)?)
            }
            _ => return None,
        };
        let port = match protocol {
            6 | 17 => payload
                .get(2..4)
                .map_or(0, |bytes| u16::from_be_bytes([bytes[0], bytes[1]])),
            _ => 0,
        };
        Some(Self {
            destination: SocketAddr::new(ip, port),
            protocol,
        })
    }

    /// Zählt: ein Ziel außerhalb von Loopback, oder eine Namensfrage an Port
    /// 53, wohin auch immer.
    fn counts(&self) -> bool {
        let loopback = match self.destination.ip() {
            IpAddr::V4(ip) => ip.is_loopback(),
            IpAddr::V6(ip) => {
                ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        };
        !loopback || (matches!(self.protocol, 6 | 17) && self.destination.port() == 53)
    }

    fn describe(&self) -> String {
        let protocol = match self.protocol {
            6 => "tcp",
            17 => "udp",
            1 | 58 => "icmp",
            _ => "ip",
        };
        format!("{protocol} to {}", self.destination)
    }
}
