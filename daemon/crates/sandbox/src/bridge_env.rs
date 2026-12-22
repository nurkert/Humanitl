//! Der Vertrag zwischen Launcher und Shim (HUM-011, HUM-012, HUM-013).
//!
//! Der Launcher auf dem Host und der Shim in der Sandbox teilen sich keinen
//! Code: der Shim hat außer `libc` und `seccompiler` keine Abhängigkeit und
//! kennt diese Crate nicht. Was er wissen muss, bekommt er über die Umgebung,
//! die `bwrap` nach `--clearenv` mit `--setenv` aufbaut, und über einen
//! geerbten Deskriptor. Dieses Modul ist die eine Stelle, an der der Vertrag
//! steht; der Shim (`daemon/bin/humanitl-shim/src/main.rs`) zitiert ihn.
//!
//! # Die Argumentliste
//!
//! Die `bwrap`-Argumente kommen aus [`SandboxProfile::to_bwrap_args`] und enden
//! mit `-- <shim_dst> --proxy-port <port> -- <command...>`, wobei `shim_dst`
//! [`crate::profile::SHIM_DST`] ist (`/run/humanitl/humanitl-shim`). Der Launcher hängt drei
//! Dateien ein, jede nur lesbar: den Shim selbst nach `shim_dst`, die
//! Proxy-Socket-DATEI (nie ihr Verzeichnis) nach
//! `/run/humanitl/proxy.sock` und das CA-Zertifikat nach
//! `/etc/humanitl/ca.crt`.
//!
//! # Die Umgebung des Shims
//!
//! | Variable | Inhalt |
//! |---|---|
//! | [`ENV_BRIDGES`] | JSON-Liste aus `[network].bridges`: `[{"name":"proxy","dir":"in","listen":"127.0.0.1:3128","socket":"/run/humanitl/proxy.sock"}]` |
//! | [`ENV_SECCOMP_FAMILIES`] | `[seccomp].allow_families` als Kommaliste, Standard `AF_INET,AF_INET6` |
//! | [`ENV_SECCOMP_TYPES`] | `[seccomp].allow_types` als Kommaliste, Standard `SOCK_STREAM` |
//! | [`ENV_SECCOMP_DENY`] | `[seccomp].deny_syscalls` als Kommaliste |
//! | [`ENV_REPORT_FD`] | optional: die Nummer eines geerbten Deskriptors (Schreibende einer Pipe), auf den der Shim seinen Bericht schreibt; fehlt sie, gibt es keinen Bericht |
//!
//! Die Werte stammen ausschließlich aus dem Profil, nie aus der Umgebung des
//! Hosts; ein `[env]`-Eintrag des Profils mit demselben Namen wird vom
//! Launcher überschrieben ([`RESERVED_ENV`]).
//!
//! # Was der Shim tut, in dieser Reihenfolge
//!
//! ```text
//! humanitl-shim --proxy-port <n> -- <command> [args...]
//! ```
//!
//! 1. Argumente lesen.
//! 2. Für jede Bridge mit `dir = "in"`: im Shim-Prozess einen TCP-Listener auf
//!    `listen` binden und je angenommener Verbindung einen Thread starten, der
//!    sich mit dem Unix-Socket `socket` verbindet und Bytes in beide Richtungen
//!    kopiert. Kein tokio. `dir = "out"` beendet mit 126 und der Meldung
//!    `bridge direction out not supported yet`.
//! 3. Prüfen, dass der Listener eine Verbindung annimmt (Selbstverbindung),
//!    dass außer `lo` kein Interface existiert (`/sys/class/net` oder
//!    `/proc/net/dev`) und dass im Dateisystem der Sandbox kein Unix-Socket
//!    liegt außer denen der Brücken (begrenzter Suchlauf, siehe
//!    [`CHECK_SINGLE_SOCKET`]).
//! 4. `fork`. Das KIND setzt `PR_SET_NO_NEW_PRIVS`, baut den seccomp-Filter mit
//!    seccompiler (alles erlaubt; `socket()` nur, wenn `arg0` in den Familien
//!    UND `arg1 & 0xff` in den Typen liegt, sonst `EPERM`; `socketpair()`
//!    unberührt; jeder Name aus [`ENV_SECCOMP_DENY`] `EPERM`; falsche
//!    Architektur beendet den Prozess; ein handgeschriebenes BPF-Präludium vor
//!    dem seccompiler-Programm antwortet `EPERM` auf `nr & 0x40000000`, den
//!    x32-Aufrufen), lädt ihn mit TSYNC und ruft `execvp(command)`. Der ELTERN
//!    hält die Bridge-Threads am Leben, wartet auf das Kind und endet mit
//!    dessen Status (Signal: 128 + Nummer).
//! 5. Exit-Codes: 125 Gebrauchsfehler, 126 Bridge oder seccomp ließ sich nicht
//!    einrichten (die Meldung sagt, was), 127 `exec` gescheitert, sonst der
//!    Code des Kindes ([`EXIT_USAGE`], [`EXIT_SETUP`], [`EXIT_EXEC`]).
//!
//! # Der Bericht
//!
//! Vor `exec` schreibt der Shim je Prüfung eine Zeile auf [`ENV_REPORT_FD`]:
//!
//! ```text
//! CHECK <name> <ok|fail> <evidence>
//! ```
//!
//! mit den Namen aus [`CHECK_NAMES`]: `bridge_listening`, `single_socket`,
//! `seccomp_applied`, `families`, `no_interfaces`. [`parse_check_line`] liest
//! sie, der Isolation-Check des Backends
//! ([`crate::SandboxBackend::isolation_check`]) ordnet sie den drei Garantien
//! zu. Zwei Dinge muss der Shim einhalten, damit der Bericht etwas wert ist:
//! Er schreibt jede Zeile, bevor der Agent läuft, und er schließt den
//! Deskriptor vor `exec` (oder setzt `FD_CLOEXEC`), damit der Agent keine
//! eigenen Zeilen nachschieben kann. Der Launcher wartet nicht auf das Ende
//! der Pipe, sondern auf die fünf Namen; `bwrap` selbst erbt die Schreibseite
//! und hält sie, solange die Sandbox läuft.
//!
//! Eine Zeile gibt es nur, wenn `execvp` zurückkam (HUM-137):
//!
//! ```text
//! EXEC fail errno=<n>
//! ```
//!
//! Sie ist der Beleg, dass der Agent nie lief, und [`parse_exec_line`] liest
//! sie. Schreiben kann sie nur das Kind des Shims nach einem gescheiterten
//! `exec`: Ein gelungenes schließt den Deskriptor (`FD_CLOEXEC`), bevor der
//! Agent seinen ersten Befehl ausführt, und vor dem `exec` wartet das Kind an
//! einem Tor, bis der Eltern-Shim nicht mehr „dumpable" ist und seinen Filter
//! trägt. Was der Agent in sein Terminal schreibt, kann deshalb nie für diese
//! Zeile gehalten werden.
//!
//! Seit HUM-138 hält der Elternprozess des Shims seine Schreibseite, bis der
//! Agent gegangen ist, und schreibt darauf, was der Filter dem Agenten
//! verweigert hat: `REFUSALS on|off <grund>` und `REFUSED socket ...`
//! ([`crate::refusals`]). Der Agent erreicht diese Schreibseite nicht: Der
//! Elternprozess ist nicht „dumpable", also bleiben ihm `/proc/<pid>/fd` und
//! `pidfd_getfd(2)` verschlossen. Das ersetzt das frühere Argument von
//! HUM-137, der Eltern-Shim habe seine Kopie vor dem Start des Agenten
//! geschlossen.

use std::os::fd::RawFd;

use crate::profile::{Bridge, SandboxProfile};

/// Die Bridges als JSON-Liste, siehe Modulbeschreibung.
pub const ENV_BRIDGES: &str = "HUMANITL_BRIDGES";

/// Erlaubte Socket-Familien für `socket(2)`, Kommaliste.
pub const ENV_SECCOMP_FAMILIES: &str = "HUMANITL_SECCOMP_FAMILIES";

/// Erlaubte Socket-Typen für `socket(2)` (`arg1 & 0xff`), Kommaliste.
pub const ENV_SECCOMP_TYPES: &str = "HUMANITL_SECCOMP_TYPES";

/// Syscalls, die `EPERM` liefern, Kommaliste.
pub const ENV_SECCOMP_DENY: &str = "HUMANITL_SECCOMP_DENY";

/// Der geerbte Deskriptor für den Bericht; fehlt er, gibt es keinen.
pub const ENV_REPORT_FD: &str = "HUMANITL_REPORT_FD";

/// The shim's switch for the controlling terminal (HUM-280).
///
/// With it, the shim's child makes itself the leader of a new session and
/// takes descriptor 0 as its controlling terminal (`setsid`, then
/// `TIOCSCTTY` without stealing) before the filter and the `exec`. The
/// launcher renders it only for a start at its own pseudo-terminal
/// ([`crate::StdioMode::Pty`]); a sandbox that inherits the caller's
/// descriptors never gets it, because they may be the user's terminal.
pub const SHIM_CONTROLLING_TERMINAL: &str = "--controlling-terminal";

/// The shim flag that names the daemon's door for further shells (HUM-299),
/// followed by a descriptor number.
///
/// The descriptor is one end of a `SOCK_SEQPACKET` pair whose other end only
/// the daemon holds ([`crate::shell::ShellDoor`]). The launcher renders it
/// only for a start at its own pseudo-terminal ([`crate::StdioMode::Pty`]),
/// like [`SHIM_CONTROLLING_TERMINAL`]; in the shim only PID 1 keeps it.
pub const SHIM_CONTROL_FD: &str = "--control-fd";

/// The shim flag that names the daemon's control stream (HUM-443), followed
/// by a descriptor number.
///
/// The descriptor is one end of a `SOCK_STREAM` pair whose other end only the
/// daemon holds ([`crate::shell::ShellDoor`]). With it the shim opens the
/// pseudo-terminals itself and carries terminal bytes, sizes, further
/// shells, exits, interrupts and heartbeats as frames
/// ([`crate::control_frame`]); its end is a lifeline. It replaces
/// [`SHIM_CONTROL_FD`] and [`SHIM_CONTROLLING_TERMINAL`] for a start in the
/// stream mode ([`crate::TerminalTransport::Stream`]).
pub const SHIM_CONTROL_STREAM_FD: &str = "--control-stream-fd";

/// The shim flag that names the daemon's lifeline (HUM-430), followed by a
/// descriptor number.
///
/// The descriptor is the read end of a pipe whose only write end the daemon
/// holds, with `CLOEXEC` ([`crate::shim_fds::Lifeline`]). When the daemon
/// ends, also through `SIGKILL`, the read end reports `POLLHUP`, and the
/// shim, PID 1 of the sandbox, ends it as on `SIGTERM`: `SIGTERM` to the
/// agent, after [`crate::KILL_GRACE`] `SIGKILL` to everything. For a backend
/// that starts the sandbox detached from the daemon, where bwrap's
/// `--die-with-parent` has no counterpart (the kernel level, HUM-444).
pub const SHIM_LIFELINE_FD: &str = "--lifeline-fd";

/// The shim flag that names the agent's environment as a sealed memfd
/// (HUM-430), followed by a descriptor number.
///
/// The memfd holds one JSON object, `String` to `String`
/// ([`crate::shim_fds::env_memfd`]); the shim reads it before anything else,
/// makes it the agent's environment and closes it. The names of
/// [`RESERVED_ENV`] and the loader variables are refused there, as in
/// `--setenv`.
pub const SHIM_ENV_FD: &str = "--env-fd";

/// The shim flag that names the standard streams of the agent (HUM-433),
/// followed by a descriptor number.
///
/// For a backend whose program does not hand its own standard streams to the
/// sandbox: the daemon's pseudo-terminal then travels as an inherited
/// descriptor, and the shim makes it 0, 1 and 2 before anything else of the
/// start. Rendered only together with [`SHIM_CONTROLLING_TERMINAL`], at the
/// daemon's own pseudo-terminal.
pub const SHIM_STDIO_FD: &str = "--stdio-fd";

/// Der Schalter des Shims für die erwartete Mounttabelle und die geprüften
/// Ordner (HUM-437): ein geerbter, versiegelter memfd mit JSON
/// (Modul `mount_table`). Der Shim vergleicht `/proc/self/mountinfo` und
/// Gerät und Inode jedes geprüften Ziels damit, bevor er irgendetwas anderes
/// tut, und schreibt [`CHECK_MOUNTS_MATCH`] und [`CHECK_MOUNTS_PINNED`].
/// Jedes Linux-Backend gibt ihn mit.
pub const SHIM_PINS_FD: &str = "--pins-fd";

/// Der Schalter des Shims für den Socket der Übergabe (HUM-434), gefolgt
/// vom Pfad in der Sandbox.
///
/// Ein Backend, dessen Client nicht Kind des Daemons ist, kann dem Shim
/// nichts vererben. Der Shim verbindet sich dann als Erstes mit diesem
/// Socket, nennt das Zeichen aus [`SHIM_HANDOVER_TOKEN`] und legt die
/// Deskriptoren, die er in einer Nachricht bekommt, der Reihe nach auf 3,
/// 4, 5, ...; erst danach liest er Bericht, Umgebung, Lebensleine und
/// Mounttabelle wie geerbt (Modul `fd_handover`). Ohne Antwort startet
/// er nichts.
pub const SHIM_HANDOVER: &str = "--handover";

/// Der Schalter des Shims für das Einmal-Zeichen der Übergabe (HUM-434),
/// gefolgt von 32 Hex-Ziffern.
pub const SHIM_HANDOVER_TOKEN: &str = "--handover-token";

/// Die Namen, die der Launcher setzt und die kein Profil belegen kann.
pub const RESERVED_ENV: &[&str] = &[
    ENV_BRIDGES,
    ENV_SECCOMP_FAMILIES,
    ENV_SECCOMP_TYPES,
    ENV_SECCOMP_DENY,
    ENV_REPORT_FD,
];

/// Die Prüfungen, die der Shim meldet, in der Reihenfolge seiner Schritte.
pub const CHECK_NAMES: [&str; 5] = [
    CHECK_BRIDGE_LISTENING,
    CHECK_SINGLE_SOCKET,
    CHECK_SECCOMP_APPLIED,
    CHECK_FAMILIES,
    CHECK_NO_INTERFACES,
];

/// Der Listener der Bridge nimmt eine Verbindung an.
pub const CHECK_BRIDGE_LISTENING: &str = "bridge_listening";

/// Im Dateisystem der Sandbox liegt kein Unix-Socket außer dem der Bridge.
///
/// Der Shim läuft dafür vor dem `exec` einen begrenzten Suchlauf über das
/// Dateisystem, ohne `/proc`, `/sys` und `/dev`, ohne Symlinks zu folgen, mit
/// denselben Schranken wie die Profil-Prüfung auf dem Host
/// ([`crate::SOCKET_WALK_MAX_DEPTH`], [`crate::SOCKET_WALK_MAX_ENTRIES`]). Die
/// Evidenz nennt jeden gefundenen Socket und sagt, ob eine Schranke griff.
///
/// Das ist der Beweis für die zweite Garantie: `bridge_listening` zeigt nur,
/// dass die eine Tür offen ist und antwortet, nicht, dass es keine zweite gibt
/// (Review-Befund vom 2026-09-03).
pub const CHECK_SINGLE_SOCKET: &str = "single_socket";

/// Der Filter ist geladen (`Seccomp: 2` im Kind).
pub const CHECK_SECCOMP_APPLIED: &str = "seccomp_applied";

/// Eine Familie außerhalb der Liste antwortet `EPERM`.
pub const CHECK_FAMILIES: &str = "families";

/// Außer `lo` gibt es kein Interface.
pub const CHECK_NO_INTERFACES: &str = "no_interfaces";

/// Die Mounttabelle in der Sandbox ist als Multimenge gleich der erwarteten
/// (HUM-437): kein Eintrag fehlt, keiner ist zu viel, keiner weicht in Typ,
/// Quelle oder Optionen ab. Teil der zweiten Garantie; eine rote Zeile ist
/// `SANDBOX_049`. Der Shim schreibt sie unter Linux vor den fünf Zeilen aus
/// [`CHECK_NAMES`].
pub const CHECK_MOUNTS_MATCH: &str = "mounts_match";

/// Jedes geprüfte Ziel (`/work`, `mounts.ro`, `extra_ro`, `extra_rw`, das
/// Agentenprogramm) hat in der Sandbox das Gerät und den Inode, die der
/// Launcher beim Öffnen sah (HUM-437). Teil der zweiten Garantie; eine rote
/// Zeile ist `SANDBOX_042`.
pub const CHECK_MOUNTS_PINNED: &str = "mounts_pinned";

/// Das Präfix jeder Berichtszeile.
pub const CHECK_PREFIX: &str = "CHECK";

/// Exit-Code des Shims bei einem Gebrauchsfehler.
pub const EXIT_USAGE: i32 = 125;

/// Exit-Code des Shims, wenn Bridge oder seccomp nicht eingerichtet werden konnten.
pub const EXIT_SETUP: i32 = 126;

/// Exit-Code des Shims, wenn `execvp` scheiterte.
pub const EXIT_EXEC: i32 = 127;

/// Das Präfix der Zeile, mit der der Shim ein gescheitertes `exec` meldet.
pub const EXEC_PREFIX: &str = "EXEC";

/// Der Shim meldet: `execvp` kam zurück, der Agent ist nie gelaufen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecFailure {
    /// Die Fehlernummer von `execvp`, wenn der Shim eine hatte.
    pub errno: Option<i32>,
}

/// Liest eine Zeile `EXEC fail errno=<n>`.
///
/// Alles andere ergibt `None`, auch eine Zeile mit dem Präfix, deren zweites
/// Wort nicht `fail` ist. Eine Nummer, die sich nicht lesen lässt, bleibt
/// `None` in [`ExecFailure::errno`]; die Zeile zählt trotzdem.
#[must_use]
pub fn parse_exec_line(line: &str) -> Option<ExecFailure> {
    let line = line.trim_end_matches(['\r', '\n']);
    let mut words = line.splitn(3, ' ');
    if words.next()? != EXEC_PREFIX || words.next()? != "fail" {
        return None;
    }
    let errno = words
        .next()
        .and_then(|rest| rest.strip_prefix("errno="))
        .and_then(|number| number.parse().ok());
    Some(ExecFailure { errno })
}

/// Eine Zeile des Berichts, gelesen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShimCheck {
    /// Der Name aus [`CHECK_NAMES`]; ein fremder Name wird mitgeführt, nicht
    /// verworfen, damit ein neuerer Shim nichts verliert.
    pub name: String,
    /// `ok` oder nicht.
    pub ok: bool,
    /// Was der Shim gesehen hat, Freitext bis zum Zeilenende.
    pub evidence: String,
}

/// Liest eine Zeile `CHECK <name> <ok|fail> <evidence>`.
///
/// Alles andere ergibt `None`: eine leere Zeile, eine Zeile ohne das Präfix,
/// ein drittes Wort, das weder `ok` noch `fail` ist. Die Evidenz darf fehlen.
#[must_use]
pub fn parse_check_line(line: &str) -> Option<ShimCheck> {
    let line = line.trim_end_matches(['\r', '\n']);
    let mut words = line.splitn(4, ' ');
    if words.next()? != CHECK_PREFIX {
        return None;
    }
    let name = words.next().filter(|name| !name.is_empty())?;
    let ok = match words.next()? {
        "ok" => true,
        "fail" => false,
        _ => return None,
    };
    let evidence = words.next().unwrap_or_default().trim().to_owned();
    Some(ShimCheck {
        name: name.to_owned(),
        ok,
        evidence,
    })
}

/// Die Bridges als JSON, wie [`ENV_BRIDGES`] sie trägt.
///
/// Feldreihenfolge `name`, `dir`, `listen`, `socket`, ohne Leerraum; die
/// Zeile ist Teil der Kommandozeile, die die Oberfläche zeigt, und soll dort
/// stabil aussehen.
#[must_use]
pub fn bridges_json(bridges: &[Bridge]) -> String {
    // Die Typen sind `String`, ein Enum, `SocketAddr` und `PathBuf`: nichts
    // davon kann beim Serialisieren scheitern, außer ein Pfad wäre kein UTF-8,
    // und der käme aus einer TOML-Datei, die es dann nicht wäre.
    serde_json::to_string(bridges).unwrap_or_else(|_| "[]".to_owned())
}

/// Die Paare, die der Launcher zusätzlich zum `[env]` des Profils setzt.
///
/// `report_fd` ist die Nummer der geerbten Schreibseite; ohne sie fehlt
/// [`ENV_REPORT_FD`], und der Shim schreibt keinen Bericht.
///
/// Was hier an den Shim geht, ist die Politik des Profils, und die ist beim
/// Lesen auf ihren Boden festgelegt worden: `allow_families` und
/// `allow_types` sind nach [`crate::SandboxProfile::parse`] genau
/// [`crate::REQUIRED_SOCKET_FAMILIES`] und [`crate::REQUIRED_SOCKET_TYPES`]
/// (plus `AF_UNIX` unter [`crate::SocketFloor::BrowserUnixIpc`]), und
/// `network.bridges` ist genau die Proxy-Bridge. Ein Profil kann die Listen
/// hier also nicht mehr aufweiten; diese Funktion gibt weiter, was geprüft
/// wurde, sie prüft nicht selbst.
#[must_use]
pub fn shim_env(profile: &SandboxProfile, report_fd: Option<RawFd>) -> Vec<(String, String)> {
    let families = profile
        .seccomp
        .allow_families
        .iter()
        .map(|family| family.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let types = profile
        .seccomp
        .allow_types
        .iter()
        .map(|kind| kind.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let deny = profile.seccomp.deny_syscalls.join(",");

    let mut out = vec![
        (
            ENV_BRIDGES.to_owned(),
            bridges_json(&profile.network.bridges),
        ),
        (ENV_SECCOMP_FAMILIES.to_owned(), families),
        (ENV_SECCOMP_TYPES.to_owned(), types),
        (ENV_SECCOMP_DENY.to_owned(), deny),
    ];
    if let Some(fd) = report_fd {
        out.push((ENV_REPORT_FD.to_owned(), fd.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::Path;

    use super::{
        CHECK_NAMES, ENV_BRIDGES, ENV_REPORT_FD, ENV_SECCOMP_DENY, ENV_SECCOMP_FAMILIES,
        ENV_SECCOMP_TYPES, ExecFailure, RESERVED_ENV, ShimCheck, bridges_json, parse_check_line,
        parse_exec_line, shim_env,
    };
    use crate::profile::{Bridge, SandboxProfile};

    #[test]
    fn the_exec_line_parses_and_nothing_else_does() {
        assert_eq!(
            parse_exec_line("EXEC fail errno=2\n"),
            Some(ExecFailure { errno: Some(2) })
        );
        assert_eq!(
            parse_exec_line("EXEC fail -"),
            Some(ExecFailure { errno: None })
        );
        for bad in [
            "",
            "EXEC",
            "EXEC ok errno=2",
            "CHECK families ok x",
            "humanitl-shim: exec failed: x: No such file or directory (os error 2)",
            " EXEC fail errno=2",
        ] {
            assert_eq!(parse_exec_line(bad), None, "{bad:?} must not parse");
        }
        // Und umgekehrt: die Zeile ist keine Prüfung.
        assert_eq!(parse_check_line("EXEC fail errno=2"), None);
    }

    #[test]
    fn the_proxy_bridge_serializes_in_the_documented_shape() {
        assert_eq!(
            bridges_json(&[Bridge::proxy()]),
            r#"[{"name":"proxy","dir":"in","listen":"127.0.0.1:3128","socket":"/run/humanitl/proxy.sock"}]"#
        );
        assert_eq!(bridges_json(&[]), "[]");
    }

    #[test]
    fn the_shim_env_carries_the_profile_and_only_the_profile() {
        let profile = SandboxProfile::parse("version = 1\nname = \"x\"\n", Path::new("<t>"))
            .expect("minimal profile");
        let env = shim_env(&profile, Some(11));
        let get = |key: &str| {
            env.iter()
                .find(|(k, _)| k == key)
                .map_or_else(|| panic!("{key} missing"), |(_, v)| v.as_str())
        };
        assert!(get(ENV_BRIDGES).starts_with("[{\"name\":\"proxy\""));
        assert_eq!(get(ENV_SECCOMP_FAMILIES), "AF_INET,AF_INET6");
        assert_eq!(get(ENV_SECCOMP_TYPES), "SOCK_STREAM");
        assert!(get(ENV_SECCOMP_DENY).starts_with("ptrace,io_uring_setup,"));
        assert!(get(ENV_SECCOMP_DENY).contains(",request_key,"));
        assert!(get(ENV_SECCOMP_DENY).ends_with(",userfaultfd"));
        assert_eq!(get(ENV_REPORT_FD), "11");
        for (key, _) in &env {
            assert!(
                RESERVED_ENV.contains(&key.as_str()),
                "{key} is not reserved"
            );
        }

        let without = shim_env(&profile, None);
        assert!(
            !without.iter().any(|(k, _)| k == ENV_REPORT_FD),
            "without a pipe there is no report variable"
        );
        assert_eq!(without.len(), 4);
    }

    #[test]
    fn check_lines_parse_and_everything_else_does_not() {
        assert_eq!(
            parse_check_line("CHECK bridge_listening ok 127.0.0.1:3128 accepted\n"),
            Some(ShimCheck {
                name: "bridge_listening".to_owned(),
                ok: true,
                evidence: "127.0.0.1:3128 accepted".to_owned(),
            })
        );
        assert_eq!(
            parse_check_line("CHECK families fail AF_UNIX: created"),
            Some(ShimCheck {
                name: "families".to_owned(),
                ok: false,
                evidence: "AF_UNIX: created".to_owned(),
            })
        );
        assert_eq!(
            parse_check_line("CHECK no_interfaces ok"),
            Some(ShimCheck {
                name: "no_interfaces".to_owned(),
                ok: true,
                evidence: String::new(),
            })
        );
        for bad in [
            "",
            "check families ok",
            "CHECK",
            "CHECK families",
            "CHECK families maybe x",
            "CHECK  ok x",
            "humanitl-shim 0.0.0",
        ] {
            assert_eq!(parse_check_line(bad), None, "{bad:?} must not parse");
        }
        assert_eq!(CHECK_NAMES.len(), 5);
        assert_eq!(
            parse_check_line(
                "CHECK single_socket fail sockets=/run/humanitl/proxy.sock,/tmp/x.sock;unexpected=/tmp/x.sock;entries=2000;limit=entries"
            ),
            Some(ShimCheck {
                name: "single_socket".to_owned(),
                ok: false,
                evidence: "sockets=/run/humanitl/proxy.sock,/tmp/x.sock;unexpected=/tmp/x.sock;entries=2000;limit=entries"
                    .to_owned(),
            })
        );
    }
}
