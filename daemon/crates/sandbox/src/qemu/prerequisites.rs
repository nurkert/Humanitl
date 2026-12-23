//! Was die Kernel-Stufe auf dem Rechner braucht, bevor ein Start sie auch nur
//! versuchen darf (HUM-464): `/dev/kvm`, vier Programme mit den Fähigkeiten,
//! die der Adapter nutzt, ein lesbares Kernel-Abbild und das Verzeichnis
//! seiner Module.
//!
//! Die Fähigkeiten kommen aus der Hilfe des Programms, nicht aus einer
//! Versionsnummer: Debian, Fedora und Arch bauen dieselbe Fassung mit
//! verschiedenen Optionen, und eine Option, die in der Hilfe steht, gibt es.
//! Gefragt wird mit leerer Umgebung, ohne Eingabe und mit Frist; gestartet
//! wird nichts, was eine VM oder ein Gerät anlegt.
//!
//! Dazu kommt seit HUM-444 die Konfiguration des Kernels: Er muss virtiofs
//! eingebaut haben (`CONFIG_VIRTIO_FS=y`), sonst bootet er ohne initramfs
//! keine virtiofs-Wurzel (HUM-465, Ubuntus `linux-azure`). Gelesen wird die
//! Datei neben dem Abbild (`config-<release>` neben `vmlinuz-<release>`,
//! `config` neben `vmlinuz`); fehlt sie, ist das ein Befund mit Weg, kein
//! Bestehen.
//!
//! Der erste fehlende Punkt wird `SANDBOX_045` mit dem Fehlenden in `why`
//! und dem Paket, das es bringt, in `fix`. Die Befehle sind feste
//! Zeichenketten je Paketverwalter ([`Package::install`]); kein Text vom
//! Rechner wird Teil eines Befehls, außer einem Pfad, der zitiert wird.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use humanitl_config::system_tool::first_tool;
use humanitl_config::{Env, QemuConfig};
use humanitl_core::diagnostics::codes::SANDBOX_045;
use humanitl_core::{Diagnostic, FixAction, Severity};

use crate::agent::depot::own_kernel::DETAILS;
use crate::doctor::{Lacking, StaticLine};
use crate::os_release::{Distribution, Release};

/// Der Suchpfad, wenn die Umgebung keinen hat; derselbe wie bei bwrap.
const DEFAULT_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

/// So lange darf ein Programm für seine Hilfe brauchen.
const HELP_TIMEOUT: Duration = Duration::from_secs(5);

/// So viel einer Hilfe wird gelesen; die längste, die von QEMU zu allen
/// Geräten, hat rund 30 KiB.
const MAX_HELP_BYTES: u64 = 1024 * 1024;

/// Die Orte des Rechners, an denen die Prüfung nachsieht. Im Betrieb die
/// festen des Systems, in den Tests ein Ordner.
#[derive(Debug, Clone)]
struct Host {
    /// Das Gerät der Hardware-Virtualisierung.
    kvm: PathBuf,
    /// Wo die Kernel-Abbilder liegen (`vmlinuz-<release>`).
    boot: PathBuf,
    /// Wo die Module je Kernel liegen (`<release>/`).
    modules_root: PathBuf,
    /// Wo Debian Dienste ablegt, die nicht im `PATH` stehen.
    libexec: PathBuf,
    /// Die Fassung des laufenden Kernels, wie `uname -r` sie nennt.
    release: Option<String>,
    /// Der Weg zur heutigen Unit des Daemons, wenn eine ältere die Module
    /// verbirgt (HUM-529, [`crate::service_unit`]).
    service_fix: FixAction,
    /// Ob dieser Prozess in die Prozesse einer Sitzung sehen kann
    /// ([`sees_other_units`]).
    sees_other_units: bool,
}

/// Ob dieser Prozess im selben Nutzer-Namensraum läuft wie der, der ihn
/// gestartet hat (GitHub #309). Die Helfer einer Sitzung laufen in eigenen
/// Units neben dem Dienst; aus einem eigenen Namensraum (`PrivateUsers=yes`)
/// gibt der Kernel ihre Programme und Deskriptoren nicht preis, und die
/// Prüfung vor jeder Sitzung kann nichts belegen. Die Zuordnung der Nummern
/// darf jeder lesen; bleibt die des Starters verborgen, ist es auch er.
fn sees_other_units() -> bool {
    let map = |process: &str| std::fs::read_to_string(format!("/proc/{process}/uid_map"));
    let starter = rustix::process::getppid()
        .map(|pid| pid.as_raw_nonzero().to_string())
        .and_then(|pid| map(&pid).ok());
    map("self").map_or(true, |own| same_user_namespace(&own, starter.as_deref()))
}

/// Ob die eigene Zuordnung die des ersten Namensraums ist oder die des
/// Starters.
fn same_user_namespace(own: &str, starter: Option<&str>) -> bool {
    !crate::user_unit::outside_first_user_namespace(own) || starter == Some(own)
}

impl Host {
    /// Die Orte dieses Rechners.
    fn system() -> Self {
        Self {
            kvm: PathBuf::from("/dev/kvm"),
            boot: PathBuf::from("/boot"),
            modules_root: PathBuf::from("/usr/lib/modules"),
            libexec: PathBuf::from("/usr/libexec"),
            release: std::fs::read_to_string("/proc/sys/kernel/osrelease")
                .ok()
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty()),
            service_fix: crate::service_unit::InstallKind::probe(
                &humanitl_config::Paths::from_process(),
            )
            .fix(),
            sees_other_units: sees_other_units(),
        }
    }
}

/// Ein Paket, das ein Stück der Kernel-Stufe bringt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Package {
    /// Der Emulator der Maschine.
    Emulator,
    /// Der Dienst für die Dateisysteme des Gasts.
    FileDaemon,
    /// Das vsock-Gerät der Tür.
    VsockDevice,
    /// bubblewrap, das jeden Hilfsprozess einsperrt.
    Bubblewrap,
    /// Der Kernel samt Modulen.
    Kernel,
}

/// Ob eine Distribution ein Paket hat, mit dem die Stufe läuft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offer {
    /// Ja, unter diesem Namen.
    Yes(&'static str),
    /// Nein: Es gibt keines, oder es ist zu alt.
    No,
    /// Humanitl kennt die Pakete dieses Systems nicht.
    Unknown,
}

impl Package {
    /// Ob `distribution` dieses Paket hat (GitHub #321). Eine Auswahl fester
    /// Zeichenketten, wie in [`crate::os_release`]. Der Stand der Archive ist
    /// vom 2026-12-22: `vhost-device-vsock` gibt es in Debian ab 14, in Ubuntu
    /// ab 26.10 und in Fedora; virtiofsd kennt `--readonly` in Debian ab 13
    /// und in Ubuntu ab 25.10. bubblewrap kennt `--bind-fd` seit 0.10.0, das
    /// Debian ab 13 und Ubuntu ab 25.04 haben; ob eine ältere Fassung es als
    /// Sicherheitskorrektur bekam, ist hier nicht bekannt.
    fn offered(self, distribution: Distribution) -> Offer {
        let since = |has: bool, name| if has { Offer::Yes(name) } else { Offer::No };
        match (distribution.release, self) {
            (Release::Other, _) => Offer::Unknown,
            (Release::Debian(version), Self::VsockDevice) => {
                since(newer(version, 14), "vhost-device-vsock")
            }
            (Release::Debian(version), Self::FileDaemon) => since(newer(version, 13), "virtiofsd"),
            (Release::Ubuntu(year, month), Self::VsockDevice) => {
                since(year * 100 + month >= 2610, "vhost-device-vsock")
            }
            (Release::Ubuntu(year, month), Self::FileDaemon) => {
                since(year * 100 + month >= 2510, "virtiofsd")
            }
            (Release::Ubuntu(year, month), Self::Bubblewrap) => {
                if year * 100 + month >= 2504 {
                    Offer::Yes("bubblewrap")
                } else {
                    Offer::Unknown
                }
            }
            (Release::Debian(version), Self::Bubblewrap) if !newer(version, 13) => Offer::Unknown,
            (Release::Fedora, Self::VsockDevice) => Offer::Yes("vhost-device-vsock"),
            (Release::Arch | Release::OpenSuse, Self::VsockDevice) => Offer::No,
            (Release::Debian(_) | Release::Ubuntu(..) | Release::Arch, Self::Emulator) => {
                Offer::Yes("qemu-system-x86")
            }
            (Release::Fedora, Self::Emulator) => Offer::Yes("qemu-system-x86-core"),
            (Release::OpenSuse, Self::Emulator) => Offer::Yes("qemu-x86"),
            (Release::Fedora | Release::Arch | Release::OpenSuse, Self::FileDaemon) => {
                Offer::Yes("virtiofsd")
            }
            (_, Self::Bubblewrap) => Offer::Yes("bubblewrap"),
            (Release::Debian(_), Self::Kernel) => Offer::Yes("linux-image-amd64"),
            (Release::Ubuntu(..), Self::Kernel) => Offer::Yes("linux-image-generic"),
            (Release::Fedora, Self::Kernel) => Offer::Yes("kernel-core"),
            (Release::Arch, Self::Kernel) => Offer::Yes("linux"),
            (Release::OpenSuse, Self::Kernel) => Offer::Yes("kernel-default"),
        }
    }

    /// Wie das Paket heißt, wenn ein Satz es nennt statt eines Befehls.
    const fn plain_name(self) -> &'static str {
        match self {
            Self::Emulator => "qemu-system-x86",
            Self::FileDaemon => "virtiofsd",
            Self::VsockDevice => "vhost-device-vsock",
            Self::Bubblewrap => "bubblewrap",
            Self::Kernel => "the Linux kernel",
        }
    }
}

/// Ob Debian mindestens `least` ist; Testing und Unstable nennen keine
/// Fassung und sind neuer als jede.
const fn newer(version: Option<u32>, least: u32) -> bool {
    match version {
        Some(version) => version >= least,
        None => true,
    }
}

/// Eine Frage an ein Programm und die Wörter, die seine Antwort nennen muss.
#[derive(Debug)]
struct Question {
    /// Die Argumente, mit denen das Programm seine Hilfe schreibt.
    args: &'static [&'static str],
    /// Was in der Hilfe als eigenes Wort stehen muss.
    words: &'static [&'static str],
}

/// Ein Programm der Kernel-Stufe.
#[derive(Debug)]
struct Program {
    /// Der Name im `PATH`.
    name: &'static str,
    /// Der Schlüssel, der einen Pfad dafür setzt, falls es einen gibt.
    key: Option<&'static str>,
    /// Ob der Dienst auch unter `libexec` liegen darf, wie unter Debian.
    in_libexec: bool,
    /// Das Paket, das es bringt.
    package: Package,
    /// Was es können muss.
    questions: &'static [Question],
}

/// Der Emulator: die Maschine `microvm` und das vsock-Gerät über vhost-user.
const EMULATOR: Program = Program {
    name: "qemu-system-x86_64",
    key: Some("sandbox.qemu.qemu"),
    in_libexec: false,
    package: Package::Emulator,
    questions: &[
        Question {
            args: &["-machine", "help"],
            words: &["microvm"],
        },
        Question {
            args: &["-device", "help"],
            words: &["vhost-user-vsock-pci"],
        },
    ],
};

/// Das Wort, an dem die Hilfe von virtiofsd zeigt, dass er die Ankündigung
/// von Einhängepunkten abschalten kann (ab 1.11, HUM-444).
const NO_ANNOUNCE_SUBMOUNTS: &str = "--no-announce-submounts";

/// Die Zeile der Kernel-Konfiguration, ohne die die Stufe nicht startet.
const VIRTIO_FS_BUILT_IN: &str = "CONFIG_VIRTIO_FS=y";

/// Der Befehl, der in einen installierten Kernel neu startet (HUM-529).
const REBOOT_COMMAND: &str = "systemctl reboot";

/// So viel einer Kernel-Konfiguration wird gelesen; Debians hat rund 300 KiB.
const MAX_CONFIG_BYTES: u64 = 8 * 1024 * 1024;

/// Der Dienst der Dateisysteme: nur lesbar ausliefern, Socket als Deskriptor,
/// dazu die Wahl des Cache (HUM-469, HUM-476,
/// [`super::lines::FILE_DAEMON_NOFILE`]). 1.13.2 (Debian trixie, CI) und
/// 1.14.0 kennen alle drei; gefragt wird, damit eine Fassung ohne eine davon
/// als fehlende Voraussetzung gemeldet wird und nicht erst beim Start der
/// Sitzung scheitert. `--allow-mmap` braucht die Stufe seit HUM-484 nicht
/// mehr (`lines.rs`, `file_daemon_tail`).
const FILE_DAEMON: Program = Program {
    name: "virtiofsd",
    key: Some("sandbox.qemu.virtiofsd"),
    in_libexec: true,
    package: Package::FileDaemon,
    questions: &[Question {
        args: &["--help"],
        words: &["--readonly", "--fd", "--cache"],
    }],
};

/// Das vsock-Gerät: Tür als Unix-Socket, eigene Gruppe je Sitzung.
const VSOCK_DEVICE: Program = Program {
    name: "vhost-device-vsock",
    key: Some("sandbox.qemu.vhost_device_vsock"),
    in_libexec: false,
    package: Package::VsockDevice,
    questions: &[Question {
        args: &["--help"],
        words: &["--uds-path", "--groups"],
    }],
};

/// bubblewrap: der geprüfte Projektordner kommt als Deskriptor (HUM-437),
/// jedes tmpfs eines Gefängnisses hat eine feste Größe (`--size`,
/// HUM-485), und jedes Gefängnis endet mit dem Abschluss aus HUM-557: kein
/// weiterer Nutzer-Namensraum (`--disable-userns`), Wurzel und `/dev` nur
/// lesbar (`--remount-ro`), der Filter (`--seccomp`). Fehlt eine davon,
/// scheiterte erst der Start der Sitzung.
const BUBBLEWRAP: Program = Program {
    name: "bwrap",
    key: None,
    in_libexec: false,
    package: Package::Bubblewrap,
    questions: &[Question {
        args: &["--help"],
        words: &[
            "--bind-fd",
            "--ro-bind-fd",
            "--size",
            "--disable-userns",
            "--remount-ro",
            "--seccomp",
        ],
    }],
};

/// Die Dateien, von denen die Prüfung abhängt (HUM-502): je Programm der
/// gesetzte Pfad oder jeder Ort im `PATH` (und unter `libexec`), an dem es
/// liegen könnte, dazu `/dev/kvm`, das Kernel-Abbild samt seiner
/// Konfiguration und das Verzeichnis der Module samt seinen Listen
/// ([`MODULE_LISTS`]). Ändert sich eine davon, gilt ein gemerktes Ergebnis
/// nicht mehr, und ebenso ein gespeicherter Probestart (HUM-506).
pub(crate) fn search_files(env: &Env, config: &QemuConfig) -> Vec<PathBuf> {
    let host = Host::system();
    let mut files = vec![host.kvm.clone()];
    for (program, configured) in [
        (&EMULATOR, config.qemu.as_deref()),
        (&FILE_DAEMON, config.virtiofsd.as_deref()),
        (&VSOCK_DEVICE, config.vhost_device_vsock.as_deref()),
        (&BUBBLEWRAP, None),
    ] {
        if let Some(path) = configured {
            files.push(path.to_path_buf());
            continue;
        }
        files.extend(crate::backend_search::path_candidates(env, program.name));
        if program.in_libexec {
            files.push(host.libexec.join(program.name));
        }
    }
    let image = config.kernel.clone().or_else(|| {
        host.release
            .as_ref()
            .map(|release| host.boot.join(format!("vmlinuz-{release}")))
    });
    if let Some(image) = image {
        files.extend(config_beside(&image));
        files.push(image);
    }
    let modules = config.modules.clone().or_else(|| {
        host.release
            .as_ref()
            .map(|release| host.modules_root.join(release))
    });
    if let Some(modules) = modules {
        files.extend(MODULE_LISTS.iter().map(|list| modules.join(list)));
        files.push(modules);
    }
    files
}

/// Die Listen im Verzeichnis der Module, die der Abdruck der Suche und des
/// Probestarts mitnimmt (HUM-506): `modules.builtin` liest der Shim im Gast
/// und die Prüfung des Overlays; `modules.dep` und `modules.order` schreibt
/// `depmod` bei jeder Installation eines Kernel-Pakets neu, auch wenn nur
/// Moduldateien sich ändern. Die einzelnen Moduldateien stehen nicht im
/// Abdruck: Sie zu finden hieße, bei jeder Antwort einen Baum von einigen
/// tausend Einträgen zu durchlaufen. Eine Moduldatei, die jemand von Hand
/// ersetzt, ohne `depmod` laufen zu lassen, fängt nur `--probe`, das nie
/// aus dem Zwischenspeicher antwortet.
pub(crate) const MODULE_LISTS: [&str; 3] = ["modules.builtin", "modules.dep", "modules.order"];

/// Was die Prüfung gefunden hat: je Voraussetzung der Pfad, den ein Start
/// benutzt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Resolved {
    /// Der Emulator.
    pub(crate) emulator: PathBuf,
    /// Der Dienst der Dateisysteme.
    pub(crate) file_daemon: PathBuf,
    /// Das vsock-Gerät.
    pub(crate) vsock_device: PathBuf,
    /// bubblewrap.
    pub(crate) bubblewrap: PathBuf,
    /// Das Kernel-Abbild.
    pub(crate) kernel: PathBuf,
    /// Das Verzeichnis seiner Module.
    pub(crate) modules: PathBuf,
    /// Ob virtiofsd `--no-announce-submounts` kennt (HUM-444). Ohne die
    /// Option kündigt eine Fassung vor 1.11 ohnehin nichts an.
    pub(crate) no_announce_submounts: bool,
}

/// Jede Voraussetzung mit ihrem Pfad, oder alle fehlenden in einem
/// `SANDBOX_045` (GitHub #321); `env` liefert den `PATH`.
pub(crate) fn resolve(env: &Env, config: &QemuConfig) -> Result<Resolved, Diagnostic> {
    missing_on(&Host::system(), env, config, Distribution::detect())
}

/// [`resolve`] auf diesen Orten, aus derselben Messung wie die Zeilen des
/// Doctors ([`measure`]).
fn missing_on(
    host: &Host,
    env: &Env,
    config: &QemuConfig,
    distribution: Distribution,
) -> Result<Resolved, Diagnostic> {
    let mut all = Vec::new();
    let mut paths = Vec::new();
    for (which, state) in measure(host, env, config) {
        match state {
            State::Ready { path, .. } => paths.push((which, path)),
            State::Missing(parts) => all.extend(parts),
            State::Waits => {}
        }
    }
    let path = |which: Prerequisite| {
        paths
            .iter()
            .find(|(found, _)| *found == which)
            .map(|(_, path)| path.clone())
    };
    let resolved = || {
        let file_daemon = path(Prerequisite::FileDaemon)?;
        Some(Resolved {
            no_announce_submounts: help_text(&file_daemon, &["--help"])
                .is_some_and(|help| names_word(&help, NO_ANNOUNCE_SUBMOUNTS)),
            emulator: path(Prerequisite::Emulator)?,
            file_daemon,
            vsock_device: path(Prerequisite::VsockDevice)?,
            bubblewrap: path(Prerequisite::Bubblewrap)?,
            kernel: path(Prerequisite::Kernel)?,
            modules: path(Prerequisite::Modules)?,
        })
    };
    if all.is_empty()
        && let Some(resolved) = resolved()
    {
        return Ok(resolved);
    }
    Err(finding_of_all(&all, distribution))
}

/// Das Programm, wenn es da ist und auf jede Frage antwortet.
fn usable(
    program: &Program,
    configured: Option<&Path>,
    env: &Env,
    host: &Host,
) -> Result<PathBuf, Missing> {
    let found = find(program, configured, env, host)?;
    for question in program.questions {
        ask(program, configured.is_some(), &found, question)?;
    }
    Ok(found)
}

/// Eine Voraussetzung der Kernel-Stufe als Zeile des Doctors (HUM-444).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Prerequisite {
    /// `/dev/kvm`.
    Kvm,
    /// Der Emulator mit `microvm` und dem vsock-Gerät.
    Emulator,
    /// Der Dienst der Dateisysteme.
    FileDaemon,
    /// Das vsock-Gerät.
    VsockDevice,
    /// bubblewrap mit `--bind-fd`, `--ro-bind-fd`, `--size`,
    /// `--disable-userns`, `--remount-ro` und `--seccomp`.
    Bubblewrap,
    /// Das Kernel-Abbild.
    Kernel,
    /// virtiofs im Kernel eingebaut.
    VirtioFs,
    /// Das Verzeichnis der Module.
    Modules,
}

/// Der Stand einer Voraussetzung.
#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    /// Da: der Pfad, den ein Start benutzt, und der Beleg für die Zeile.
    Ready {
        /// Der Pfad.
        path: PathBuf,
        /// Der Beleg.
        evidence: String,
    },
    /// Etwas fehlt, jedes Teil mit seinem Schritt; nie leer.
    Missing(Vec<Missing>),
    /// Nicht zu messen, solange das Kernel-Abbild fehlt.
    Waits,
}

impl State {
    /// Da, mit dem Pfad selbst als Beleg.
    fn at(found: Result<PathBuf, Missing>) -> Self {
        match found {
            Ok(path) => Self::Ready {
                evidence: path.display().to_string(),
                path,
            },
            Err(missing) => Self::Missing(vec![missing]),
        }
    }
}

/// Jede Voraussetzung der Stufe mit ihrem Stand und dem Schritt gegen das,
/// was fehlt, in der Reihenfolge der Prüfung. Die einzige Messung: Der
/// Befund `SANDBOX_045`, die Zeilen des Doctors und die Pfade eines Starts
/// kommen alle aus ihr (GitHub #321), und eine geführte Einrichtung fragt
/// sie auch (GitHub #324).
///
/// Eine Prüfung, die eine fehlende Voraussetzung braucht, ist ohne Messung
/// (HUM-495): virtiofs liest die Konfiguration neben dem Kernel-Abbild, und
/// fehlt das Abbild, gibt es nichts zu lesen.
fn measure(host: &Host, env: &Env, config: &QemuConfig) -> Vec<(Prerequisite, State)> {
    let program = |program: &Program, configured: Option<&Path>| {
        State::at(usable(program, configured, env, host))
    };
    let kvm: Vec<Missing> = [service_can_check(host), kvm_usable(host)]
        .into_iter()
        .filter_map(Result::err)
        .collect();
    let kvm = if kvm.is_empty() {
        State::at(Ok(host.kvm.clone()))
    } else {
        State::Missing(kvm)
    };
    let kernel = kernel_readable(host, config);
    let virtio_fs = match &kernel {
        Ok(image) => match virtio_fs_built_in(image) {
            Ok(evidence) => State::Ready {
                path: image.clone(),
                evidence,
            },
            Err(missing) => State::Missing(vec![missing]),
        },
        Err(_) => State::Waits,
    };
    vec![
        (Prerequisite::Kvm, kvm),
        (
            Prerequisite::Emulator,
            program(&EMULATOR, config.qemu.as_deref()),
        ),
        (
            Prerequisite::FileDaemon,
            program(&FILE_DAEMON, config.virtiofsd.as_deref()),
        ),
        (
            Prerequisite::VsockDevice,
            program(&VSOCK_DEVICE, config.vhost_device_vsock.as_deref()),
        ),
        (Prerequisite::Bubblewrap, program(&BUBBLEWRAP, None)),
        (Prerequisite::Kernel, State::at(kernel)),
        (Prerequisite::VirtioFs, virtio_fs),
        (
            Prerequisite::Modules,
            State::at(modules_present(host, config)),
        ),
    ]
}

/// [`measure`] als Zeilen des Doctors, jede mit ihrem Beleg oder dem Befund.
/// `env` liefert den `PATH`.
pub(crate) fn each_prerequisite(
    env: &Env,
    config: &QemuConfig,
) -> Vec<(Prerequisite, StaticLine<Prerequisite>)> {
    each_on(&Host::system(), env, config, Distribution::detect())
}

/// [`each_prerequisite`], wie ein Dienst in einem eigenen Nutzer-Namensraum
/// sie auf diesem Rechner sieht (`PrivateUsers=yes` der Unit), für den
/// Vergleich mit dem, was er wirklich sieht.
#[cfg(test)]
pub(super) fn each_prerequisite_kept_apart(
    env: &Env,
    config: &QemuConfig,
) -> Vec<(Prerequisite, StaticLine<Prerequisite>)> {
    let host = Host {
        sees_other_units: false,
        ..Host::system()
    };
    each_on(&host, env, config, Distribution::detect())
}

/// [`each_prerequisite`] auf diesen Orten.
fn each_on(
    host: &Host,
    env: &Env,
    config: &QemuConfig,
    distribution: Distribution,
) -> Vec<(Prerequisite, StaticLine<Prerequisite>)> {
    let states = measure(host, env, config);
    let all: Vec<Missing> = states
        .iter()
        .filter_map(|(_, state)| match state {
            State::Missing(parts) => Some(parts.clone()),
            State::Ready { .. } | State::Waits => None,
        })
        .flatten()
        .collect();
    let finding = finding_of_all(&all, distribution);
    let curable = finding.fix.is_some();
    states
        .into_iter()
        .map(|(which, state)| {
            let line = match state {
                State::Ready { evidence, .. } => StaticLine::Checked(Ok(evidence)),
                State::Missing(parts) => StaticLine::Checked(Err(Lacking {
                    reason: parts
                        .iter()
                        .map(|part| reason(part, curable, distribution))
                        .collect::<Vec<_>>()
                        .join("; "),
                    finding: finding.clone(),
                })),
                State::Waits => StaticLine::Unchecked {
                    after: Prerequisite::Kernel,
                    needs: "the kernel image",
                },
            };
            (which, line)
        })
        .collect()
}

/// Was einer Zeile fehlt, mit ihrem Schritt. Einen Befehl nennt sie nur,
/// wenn die Stufe mit allen Schritten zusammen startet (`curable`).
fn reason(missing: &Missing, curable: bool, distribution: Distribution) -> String {
    let what = &missing.what;
    let step = step_for_all(std::slice::from_ref(missing), distribution);
    match (step, &missing.step) {
        (Some(FixAction::CopyCommand(line)), _) if curable => format!("{what}; run {line}"),
        (_, Some(Step::Install(package))) if package.offered(distribution) == Offer::No => {
            format!(
                "{what}; {} has no suitable package of it",
                distribution.release
            )
        }
        _ => what.clone(),
    }
}

/// Die Konfiguration neben dem Abbild: `config-<rest>` neben
/// `vmlinuz-<rest>`, `config` neben `vmlinuz`; sonst keine.
fn config_beside(image: &Path) -> Option<PathBuf> {
    let name = image.file_name()?.to_str()?;
    let config = if name == "vmlinuz" {
        "config".to_owned()
    } else {
        format!("config-{}", name.strip_prefix("vmlinuz-")?)
    };
    Some(image.with_file_name(config))
}

/// Die Fassung aus dem Kopf einer Kernel-Konfiguration
/// (`# Linux/x86 6.12.115 Kernel Configuration`), als Haupt- und
/// Nebennummer; keine, wenn der Kopf fehlt oder anders aussieht.
fn config_release(text: &str) -> Option<(u32, u32)> {
    let line = text.lines().take(16).find_map(|line| {
        line.strip_prefix("# Linux/")?
            .strip_suffix(" Kernel Configuration")
    })?;
    let version = line.split_once(' ')?.1;
    let mut parts = version.split(['.', '-', '+']);
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Der Kernel hat virtiofs eingebaut: Seine Konfiguration neben dem Abbild
/// trägt [`VIRTIO_FS_BUILT_IN`]. Ein Modul (`=m`), eine fehlende Zeile und
/// eine Konfiguration, die sich nicht lesen lässt, sind ein Befund.
///
/// Keine Untergrenze der Fassung (HUM-484). Die Untergrenze 6.6 aus HUM-469
/// galt `--cache never`: Dort öffnet virtiofsd jede Datei ohne Seitencache,
/// und erst Linux 6.6 (`FUSE_DIRECT_IO_ALLOW_MMAP`) bildet eine solche Datei
/// geteilt ab; ein älterer Gast verweigerte jedes `mmap(MAP_SHARED)` mit
/// `ENODEV`, kaputt, ohne es zu sagen. Seit HUM-476 laufen die Dienste mit
/// `--cache auto`, wo virtiofsd keine Datei so öffnet und geteilte
/// Abbildungen durch den Seitencache gehen, wie FUSE es seit jeher kann;
/// gemessen in `kvm_tests::shared_mappings_work_without_allow_mmap`. Was
/// ein Gast sonst braucht (virtiofs als Wurzel, `overlay` mit `userxattr`
/// für die Wegwerf-Sitzung, die Filter von PID 1), scheitert auf einem zu
/// alten Kernel laut: Der Gast bootet nicht oder meldet die Prüfung rot, und
/// die Sitzung wird abgelehnt. Getestet sind 6.12 (CI) und 7.x.
///
/// Der Beleg bei Erfolg: die Zeile der Konfiguration und die Fassung aus
/// ihrem Kopf, oder dass sie unbekannt ist.
fn virtio_fs_built_in(image: &Path) -> Result<String, Missing> {
    // Welcher Kernel der richtige ist, weiß nur der Mensch: Der Rat steht im
    // Satz, ein leerer Wert wäre keiner, den `config set` nimmt (HUM-507).
    let fix = || None::<Step>;
    let Some(config) = config_beside(image) else {
        return Err(missing(
            "a kernel with the file system virtiofs",
            &format!(
                "the configuration of the kernel {} to see that virtiofs is built in, and its \
                name is neither vmlinuz nor vmlinuz-<release>, so there is no config beside \
                it to read; name a kernel with its config-<release> beside it in \
                sandbox.qemu.kernel",
                image.display()
            ),
            fix(),
        ));
    };
    let text = std::fs::File::open(&config).and_then(|file| {
        let mut text = String::new();
        file.take(MAX_CONFIG_BYTES).read_to_string(&mut text)?;
        Ok(text)
    });
    let text = match text {
        Ok(text) => text,
        Err(err) => {
            return Err(missing(
                "a kernel with the file system virtiofs",
                &format!(
                    "the configuration of the kernel to see that virtiofs is built in, and {} \
                    cannot be read ({err}); without it nothing says the guest can boot from \
                    its root. Name a kernel with its configuration beside it in \
                    sandbox.qemu.kernel",
                    config.display()
                ),
                fix(),
            ));
        }
    };
    if text.lines().any(|line| line.trim() == VIRTIO_FS_BUILT_IN) {
        return Ok(match config_release(&text) {
            Some((major, minor)) => format!("{VIRTIO_FS_BUILT_IN}, kernel {major}.{minor}"),
            None => format!(
                "{VIRTIO_FS_BUILT_IN}, kernel version unknown ({} has no version header)",
                config.display()
            ),
        });
    }
    let found = text
        .lines()
        .find(|line| line.starts_with("CONFIG_VIRTIO_FS=") || line.contains("CONFIG_VIRTIO_FS "))
        .map_or_else(|| "no CONFIG_VIRTIO_FS line".to_owned(), str::to_owned);
    Err(missing(
        "a kernel with the file system virtiofs",
        &format!(
            "a kernel with virtiofs built in ({VIRTIO_FS_BUILT_IN}), and {} says {found:?}; such \
            a kernel boots no virtiofs root without an initramfs. Name another kernel in \
            sandbox.qemu.kernel",
            config.display()
        ),
        fix(),
    ))
}

/// Was einer Voraussetzung fehlt, und der Schritt dagegen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Missing {
    /// Was fehlt, in einem Wort für den ersten Satz.
    name: String,
    /// Dasselbe mit dem Grund, als Fortsetzung von „needs".
    what: String,
    /// Der Schritt; `None`, wenn nur der Mensch ihn kennt und er im Satz
    /// steht.
    step: Option<Step>,
}

/// Ein Schritt gegen etwas, das fehlt.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// Ein Paket installieren, wo die Distribution es hat.
    Install(Package),
    /// Alles andere.
    Fix(FixAction),
    /// Keiner: Diese Version von Humanitl kann es noch nicht.
    NotYet,
}

/// Ein Befehl für das Terminal.
fn command(line: &str) -> Step {
    Step::Fix(FixAction::CopyCommand(line.to_owned()))
}

fn missing(name: &str, what: &str, step: impl Into<Option<Step>>) -> Missing {
    Missing {
        name: name.to_owned(),
        what: what.to_owned(),
        step: step.into(),
    }
}

/// `SANDBOX_045` mit allem, was fehlt, und einem Befehl für alles, wofür es
/// einen gibt (GitHub #321). Zuerst in einfachen Worten, was fehlt und was zu
/// tun ist; Suchpfade und Antworten der Programme stehen danach unter
/// „Details" ([`DETAILS`]). Den Weg auf eine niedrigere Stufe kennt nur, wer
/// weiß, woher die Werte kommen; ihn setzt der Start davor
/// (`humanitl_ipc::own_kernel`). Braucht ein Teil ein Paket, das diese
/// Distribution nicht hat, oder eine spätere Version von Humanitl, geht die
/// Stufe hier nicht; ein Befehl für den Rest führte dann nirgendwohin.
fn finding_of_all(all: &[Missing], distribution: Distribution) -> Diagnostic {
    let names: Vec<&str> = all.iter().map(|missing| missing.name.as_str()).collect();
    let details = all
        .iter()
        .map(|missing| missing.what.as_str())
        .collect::<Vec<_>>()
        .join("; and it needs ");
    let (action, fix) = way_out(all, distribution);
    Diagnostic::builder(SANDBOX_045, Severity::Blocking)
        .why(format!(
            "the isolation level \"Own kernel\" cannot start here yet. Missing: {}. \
             {action}{DETAILS}the level needs {details}. Nothing was started",
            listed(&names),
        ))
        .maybe_fix(fix)
        .build()
}

/// Was zu tun ist, als Satz und als Schritt.
fn way_out(all: &[Missing], distribution: Distribution) -> (String, Option<FixAction>) {
    if all.iter().any(|missing| missing.step == Some(Step::NotYet)) {
        return (
            "This version of Humanitl cannot use the level on this computer.".to_owned(),
            None,
        );
    }
    let without_package = |offer: Offer| -> Vec<&'static str> {
        packages_of(all)
            .filter(|package| package.offered(distribution) == offer)
            .map(Package::plain_name)
            .collect()
    };
    let release = distribution.release;
    let absent = without_package(Offer::No);
    if !absent.is_empty() {
        return (
            format!(
                "{release} has no suitable package of {}, so this level cannot be used on this \
                 version of the system.",
                listed(&absent)
            ),
            None,
        );
    }
    let unknown = without_package(Offer::Unknown);
    if !unknown.is_empty() {
        return (
            format!(
                "Humanitl does not know whether {release} has a suitable package of {}.",
                listed(&unknown)
            ),
            None,
        );
    }
    let fix = step_for_all(all, distribution);
    let commands_only = all.iter().all(|missing| {
        matches!(
            missing.step,
            Some(Step::Install(_) | Step::Fix(FixAction::CopyCommand(_)))
        )
    });
    let restart = all.iter().any(asks_for_a_restart);
    let action = match &fix {
        Some(FixAction::CopyCommand(line)) if line == REBOOT_COMMAND => {
            if all.iter().all(asks_for_a_restart) {
                "Restart the computer."
            } else {
                "Restart the computer first; the details say what else to do."
            }
        }
        Some(FixAction::CopyCommand(_)) if commands_only && restart => {
            "Run the suggested command in a terminal, then restart the computer."
        }
        Some(FixAction::CopyCommand(_)) if commands_only => {
            "Run the suggested command in a terminal."
        }
        Some(_) if all.len() == 1 => "Take the suggested step.",
        Some(_) => "Take the suggested step first; the details say what else to do.",
        None => "The details say what to do.",
    };
    (action.to_owned(), fix)
}

/// Eine Aufzählung in einem Satz, jeder Eintrag einmal.
fn listed(names: &[&str]) -> String {
    let mut distinct: Vec<&str> = Vec::new();
    for name in names {
        if !distinct.contains(name) {
            distinct.push(name);
        }
    }
    match distinct.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Die Pakete unter den Schritten, jedes einmal.
fn packages_of(all: &[Missing]) -> impl Iterator<Item = Package> {
    let mut packages: Vec<Package> = Vec::new();
    for missing in all {
        if let Some(Step::Install(package)) = missing.step
            && !packages.contains(&package)
        {
            packages.push(package);
        }
    }
    packages.into_iter()
}

/// Ob der Schritt ein Neustart ist.
fn asks_for_a_restart(missing: &Missing) -> bool {
    matches!(&missing.step, Some(Step::Fix(FixAction::CopyCommand(line))) if line == REBOOT_COMMAND)
}

/// Der eine Schritt für alles: die Pakete in einem Befehl, danach die anderen
/// Befehle. Ein Neustart steht nie in einem gemeinsamen Befehl, weil er ohne
/// Rückfrage alles Offene schlösse; der Satz nennt ihn als Nächstes
/// ([`way_out`]). Ein Schritt, der kein Befehl ist, steht nur
/// allein da; sonst nennt ihn sein Satz.
fn step_for_all(all: &[Missing], distribution: Distribution) -> Option<FixAction> {
    let names: Vec<&'static str> = packages_of(all)
        .filter_map(|package| match package.offered(distribution) {
            Offer::Yes(name) => Some(name),
            Offer::No | Offer::Unknown => None,
        })
        .collect();
    let mut commands: Vec<String> = Vec::new();
    if !names.is_empty() {
        commands.push(distribution.manager.install_packages(&names));
    }
    let mut other = None;
    for missing in all {
        match &missing.step {
            Some(Step::Fix(FixAction::CopyCommand(command))) if !commands.contains(command) => {
                commands.push(command.clone());
            }
            Some(Step::Fix(fix)) => other = other.or_else(|| Some(fix.clone())),
            Some(Step::Install(_) | Step::NotYet) | None => {}
        }
    }
    if commands.len() > 1 || other.is_some() {
        commands.retain(|command| command != REBOOT_COMMAND);
    }
    match commands.as_slice() {
        [] => other,
        [one] => Some(FixAction::CopyCommand(one.clone())),
        several => Some(FixAction::CopyCommand(
            several
                .iter()
                .map(|command| {
                    if command.contains("||") {
                        format!("({command})")
                    } else {
                        command.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" && "),
        )),
    }
}

/// Der Dienst kann vor einer Sitzung prüfen, was auf dem Rechner läuft
/// ([`Host::sees_other_units`]). Dagegen gibt es keinen Schritt.
fn service_can_check(host: &Host) -> Result<(), Missing> {
    if host.sees_other_units {
        return Ok(());
    }
    Err(missing(
        "a background service that can check such a session",
        "a background service that can inspect the processes of a session before it starts, and \
         this one runs in a user namespace of its own, as under the installed service unit",
        Step::NotYet,
    ))
}

/// `/dev/kvm` gibt es, und dieser Nutzer darf es lesen und schreiben.
fn kvm_usable(host: &Host) -> Result<(), Missing> {
    let device = host.kvm.display();
    if !host.kvm.exists() {
        return Err(missing(
            "hardware virtualization (/dev/kvm)",
            &format!(
                "{device} for hardware virtualization, and there is none: virtualization is off \
                 in the firmware, or the module of the processor is not loaded"
            ),
            command("sudo modprobe kvm_intel || sudo modprobe kvm_amd"),
        ));
    }
    let access = rustix::fs::Access::READ_OK | rustix::fs::Access::WRITE_OK;
    if let Err(err) = rustix::fs::access(&host.kvm, access) {
        return Err(missing(
            "access to /dev/kvm for your user (log in again afterwards)",
            &format!(
                "{device} readable and writable for this user, and it is not ({err}); after \
                 joining the group kvm, log in again"
            ),
            command("sudo usermod -aG kvm \"$USER\""),
        ));
    }
    Ok(())
}

/// Das Programm: aus seinem Schlüssel, sonst aus dem `PATH`, beim
/// Dienst der Dateisysteme danach unter `libexec`, nach der Regel von
/// [`humanitl_config::system_tool`].
fn find(
    program: &Program,
    configured: Option<&Path>,
    env: &Env,
    host: &Host,
) -> Result<PathBuf, Missing> {
    let install = || Step::Install(program.package);
    if let Some(path) = configured {
        if crate::agent::is_executable_file(path) {
            return Ok(path.to_path_buf());
        }
        let key = program.key.unwrap_or(program.name);
        // Ein Paket hülfe nicht, solange der Schlüssel woandershin zeigt.
        return Err(missing(
            &format!("the program {}", program.name),
            &format!(
                "the program {}, and {key} = {:?} is not an executable file; name one there, or \
                 remove the setting to search the PATH",
                program.name,
                path.display().to_string()
            ),
            find(program, None, env, host)
                .ok()
                .and_then(|_| humanitl_config::value::reset_fix(key))
                .map(Step::Fix),
        ));
    }
    let path = env.non_empty("PATH").unwrap_or(DEFAULT_PATH);
    let libexec = program.in_libexec.then(|| host.libexec.join(program.name));
    let places = std::env::split_paths(path)
        .map(|dir| dir.join(program.name))
        .chain(libexec);
    let tool = first_tool(program.name, places).map_err(|none| {
        let looked = if program.in_libexec {
            format!("PATH={path} or {}", host.libexec.display())
        } else {
            format!("PATH={path}")
        };
        missing(
            &format!("the program {}", program.name),
            &format!(
                "the program {}, and there is no executable one in {looked}{}",
                program.name,
                none.note()
            ),
            (!none.because_of_root()).then(install),
        )
    })?;
    Ok(tool.path().to_path_buf())
}

/// Stellt dem Programm eine Frage und prüft, dass die Antwort jedes Wort nennt.
fn ask(
    program: &Program,
    configured: bool,
    found: &Path,
    question: &Question,
) -> Result<(), Missing> {
    let asked = question.args.join(" ");
    let Some(answer) = help_text(found, question.args) else {
        return Err(missing(
            &format!("an answer from the program {}", program.name),
            &format!(
                "{} to answer `{asked}`, and it did not within {} s",
                found.display(),
                HELP_TIMEOUT.as_secs()
            ),
            None,
        ));
    };
    if let Some(word) = question
        .words
        .iter()
        .find(|word| !names_word(&answer, word))
    {
        return Err(missing(
            &format!("a newer version of the program {}", program.name),
            &format!(
                "{word} from {}, and its answer to `{asked}` does not name it; the installed \
                 version is too old or built without it",
                found.display()
            ),
            // Wer das Programm selbst nennt, dem hilft kein Paket.
            (!configured).then_some(Step::Install(program.package)),
        ));
    }
    Ok(())
}

/// Ob `word` in `text` als eigenes Wort steht: `--fd` nicht als Teil von
/// `--bind-fd`, `microvm` nicht als Teil von `microvm-legacy`.
fn names_word(text: &str, word: &str) -> bool {
    text.split(|c: char| {
        c.is_whitespace() || matches!(c, ',' | '=' | '[' | ']' | '<' | '>' | '(' | ')' | '|' | '"')
    })
    .any(|token| token == word)
}

/// Die Ausgabe von `program args` auf beiden Kanälen, oder nichts, wenn es
/// sich nicht starten ließ oder die Frist überschritt. Leere Umgebung, keine
/// Eingabe.
///
/// Das Programm startet als Anführer einer eigenen Prozessgruppe, und nach
/// der Frist bekommt die ganze Gruppe `SIGKILL`, bevor der Anführer
/// eingesammelt wird: Ein Helfer, der sich forkt, ließe sonst Kinder zurück,
/// die die Kanäle offen und die Fäden der Leser am Leben hielten. Mit der
/// Gruppe enden auch die Kanäle, und die Leser kommen zum Ende.
fn help_text(program: &Path, args: &[&str]) -> Option<String> {
    use std::os::unix::process::CommandExt as _;
    let mut child = Command::new(program)
        .args(args)
        .process_group(0)
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let stdout = read_in_background(child.stdout.take());
    let stderr = read_in_background(child.stderr.take());
    let group = i32::try_from(child.id())
        .ok()
        .and_then(rustix::process::Pid::from_raw);
    let deadline = Instant::now() + HELP_TIMEOUT;
    // Das Ende des Anführers wird erkannt, ohne ihn einzusammeln (`WNOWAIT`):
    // Solange er nicht eingesammelt ist, gehört die Kennung der Gruppe noch
    // ihm, und ein Kind, das er hinterlassen hat, lässt sich mit der Gruppe
    // beenden, ob er von selbst endete oder die Frist ablief.
    let ended = loop {
        let exited = group.is_some_and(|pid| {
            rustix::process::waitid(
                rustix::process::WaitId::Pid(pid),
                rustix::process::WaitIdOptions::EXITED
                    | rustix::process::WaitIdOptions::NOHANG
                    | rustix::process::WaitIdOptions::NOWAIT,
            )
            .is_ok_and(|status| status.is_some())
        });
        if exited {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    if let Some(group) = group {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    if !ended {
        let _ = child.kill();
    }
    let _ = child.wait();
    if !ended {
        return None;
    }
    let grace = Duration::from_secs(1);
    let mut text = stdout.recv_timeout(grace).ok()?;
    text.push('\n');
    text.push_str(&stderr.recv_timeout(grace).ok()?);
    Some(text)
}

/// Liest einen Kanal in einem eigenen Faden bis zu seinem Ende, höchstens
/// [`MAX_HELP_BYTES`].
fn read_in_background<R: Read + Send + 'static>(pipe: Option<R>) -> mpsc::Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(MAX_HELP_BYTES).read_to_end(&mut bytes);
        }
        let _ = sender.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    receiver
}

/// Das Kernel-Abbild: aus `sandbox.qemu.kernel`, sonst das des laufenden
/// Kernels unter `/boot`; es muss eine Datei sein, die dieser Nutzer lesen
/// kann. Ubuntu legt sie mit `0600` ab.
fn kernel_readable(host: &Host, config: &QemuConfig) -> Result<PathBuf, Missing> {
    let image = match (&config.kernel, &host.release) {
        (Some(image), _) => image.clone(),
        (None, Some(release)) => host.boot.join(format!("vmlinuz-{release}")),
        (None, None) => return Err(release_unknown("sandbox.qemu.kernel")),
    };
    if image.is_file() && std::fs::File::open(&image).is_ok() {
        return Ok(image);
    }
    let shown = image.display();
    if image.is_file() {
        return Err(missing(
            "a kernel image this user can read",
            &format!(
                "a kernel image this user can read, and {shown} is not readable; make it \
                 readable, or name a readable copy in sandbox.qemu.kernel"
            ),
            command(&format!(
                "sudo chmod 0644 {}",
                humanitl_core::shell::shell_path(&image)
            )),
        ));
    }
    if config.kernel.is_some() {
        return Err(missing(
            "a kernel image this user can read",
            &format!(
                "a kernel image, and sandbox.qemu.kernel names {shown}, where there is no file; \
                 name an existing image there, or leave it empty for the running kernel's"
            ),
            // Leer heißt: der Kernel, der läuft; `-` entfernt den Schlüssel
            // (HUM-507).
            humanitl_config::value::reset_fix("sandbox.qemu.kernel").map(Step::Fix),
        ));
    }
    let others = other_kernels(&host.boot, host.release.as_deref());
    Err(not_installed(
        "the image of the running kernel",
        &format!("a kernel image, and there is no file at {shown}"),
        "images",
        &others,
    ))
}

/// Die Fassungen der anderen Kernel-Abbilder unter `boot`
/// (`vmlinuz-<release>`), sortiert, ohne `running`.
fn other_kernels(boot: &Path, running: Option<&str>) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(boot) else {
        return Vec::new();
    };
    let mut releases: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| name.strip_prefix("vmlinuz-").map(str::to_owned))
        .filter(|release| {
            !release.is_empty()
                && Some(release.as_str()) != running
                && !release.contains(char::is_control)
        })
        .collect();
    releases.sort();
    releases
}

/// `SANDBOX_045` für ein Stück des laufenden Kernels, das fehlt
/// (HUM-529). Liegen `what` anderer Kernel daneben (`others`), hat meist ein
/// Upgrade das Paket des laufenden entfernt: Dann hilft ein Neustart in einen
/// installierten Kernel, und der Befehl, der das Paket installiert, täte
/// nichts. Sonst fehlt der Kernel und das Paket bringt ihn.
fn not_installed(name: &str, what_missing: &str, what: &str, others: &[String]) -> Missing {
    if others.is_empty() {
        return missing(name, what_missing, Step::Install(Package::Kernel));
    }
    missing(
        name,
        &format!(
            "{what_missing}. The {what} of {} are installed, so an upgrade most likely removed the \
             package of the running kernel; installing the kernel package again changes nothing \
             while this kernel is running. Restart the computer into an installed kernel",
            others.join(", ")
        ),
        command(REBOOT_COMMAND),
    )
}

/// Das Verzeichnis der Module des Kernels: aus `sandbox.qemu.modules`, sonst
/// das des laufenden Kernels unter `/usr/lib/modules`.
///
/// Der Befund unterscheidet, was ein Mensch dagegen tun kann (HUM-529):
/// Verborgen ist das Verzeichnis, wenn der Blick mit einem anderen Fehler als
/// „gibt es nicht" endet, etwa `EACCES` unter einer Unit mit
/// `ProtectKernelModules` (Humanitl 0.4.0); fehlt es, aber Module anderer
/// Kernel liegen daneben, hat meist ein Upgrade das Paket des laufenden
/// entfernt ([`not_installed`]).
fn modules_present(host: &Host, config: &QemuConfig) -> Result<PathBuf, Missing> {
    let dir = match (&config.modules, &host.release) {
        (Some(dir), _) => dir.clone(),
        (None, Some(release)) => host.modules_root.join(release),
        (None, None) => return Err(release_unknown("sandbox.qemu.modules")),
    };
    let shown = dir.display();
    // Das richtige Verzeichnis kennt nur der Mensch; der Rat steht im Satz
    // (HUM-507).
    let setting = || None::<Step>;
    match std::fs::metadata(&dir) {
        Ok(meta) if meta.is_dir() => Ok(dir),
        Ok(_) if config.modules.is_some() => Err(missing(
            "the modules of the kernel",
            &format!(
                "the module directory of the kernel, and sandbox.qemu.modules names {shown}, \
                 which is not a directory"
            ),
            setting(),
        )),
        Ok(_) => Err(missing(
            "the modules of the kernel",
            &format!("the module directory of the running kernel, and {shown} is not a directory"),
            Step::Install(Package::Kernel),
        )),
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(missing(
            "the modules of the kernel",
            &format!(
                "the module directory of the kernel, and {shown} is hidden from the background \
                 service ({err}). A service unit with ProtectKernelModules hides it, as the unit \
                 of Humanitl 0.4.0 did; the current unit leaves it visible: {}",
                crate::service_unit::BOTH_WAYS
            ),
            Step::Fix(host.service_fix.clone()),
        )),
        Err(_) if config.modules.is_some() => Err(missing(
            "the modules of the kernel",
            &format!(
                "the module directory of the kernel, and sandbox.qemu.modules names {shown}, \
                 where there is nothing; name the module directory of the kernel in \
                 sandbox.qemu.modules, or leave sandbox.qemu.kernel and sandbox.qemu.modules \
                 empty for the running kernel's"
            ),
            setting(),
        )),
        Err(_) => {
            let others = other_module_dirs(&host.modules_root, host.release.as_deref());
            Err(not_installed(
                "the modules of the running kernel",
                &format!(
                    "the module directory of the running kernel, and there is no directory at \
                     {shown}"
                ),
                "modules",
                &others,
            ))
        }
    }
}

/// Die anderen Verzeichnisse unter `root` ohne `running`: die Module
/// anderer Kernel, sortiert, ohne Verweise und versteckte Namen.
fn other_module_dirs(root: &Path, running: Option<&str>) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            !name.starts_with('.')
                && Some(name.as_str()) != running
                && !name.contains(char::is_control)
        })
        .collect();
    names.sort();
    names
}

/// Die Fassung des laufenden Kernels ist unbekannt, und `key` ist leer.
fn release_unknown(key: &str) -> Missing {
    missing(
        "the release of the running kernel",
        &format!(
            "the release of the running kernel to find its files, and \
             /proc/sys/kernel/osrelease is unreadable; name the path in {key}"
        ),
        // Den Pfad kennt nur der Mensch; der Rat steht im Satz (HUM-507).
        None::<Step>,
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::os_release::PackageManager;

    /// Ein Rechner in einem Ordner: Gerät, Kernel und Module da, die vier
    /// Programme als Attrappen im `PATH`, deren Hilfe alles nennt.
    struct Fixture {
        dir: tempfile::TempDir,
        host: Host,
        env: Env,
    }

    const RELEASE: &str = "7.3.4+deb14-amd64";

    /// A distribution that has every package.
    const FORKY: Distribution = Distribution {
        manager: PackageManager::Apt,
        release: Release::Debian(Some(14)),
    };

    impl Fixture {
        fn complete() -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let bin = dir.path().join("bin");
            std::fs::create_dir_all(&bin).expect("bin");
            let host = Host {
                kvm: dir.path().join("kvm"),
                boot: dir.path().join("boot"),
                modules_root: dir.path().join("modules"),
                libexec: dir.path().join("libexec"),
                release: Some(RELEASE.to_owned()),
                service_fix: FixAction::InstallService,
                sees_other_units: true,
            };
            std::fs::write(&host.kvm, "").expect("kvm");
            std::fs::create_dir_all(&host.boot).expect("boot");
            std::fs::write(host.boot.join(format!("vmlinuz-{RELEASE}")), "k").expect("kernel");
            std::fs::write(
                host.boot.join(format!("config-{RELEASE}")),
                "CONFIG_VIRTIOFS=x\nCONFIG_VIRTIO_FS=y\n",
            )
            .expect("config");
            std::fs::create_dir_all(host.modules_root.join(RELEASE)).expect("modules");
            std::fs::create_dir_all(&host.libexec).expect("libexec");
            let fixture = Self {
                env: Env::from_pairs([("PATH", bin.to_string_lossy().into_owned())]),
                dir,
                host,
            };
            fixture.program(
                "qemu-system-x86_64",
                "case \"$1\" in\n\
                 -machine) printf 'Supported machines are:\\nmicrovm              microvm (i386)\\npc    Standard PC\\n' ;;\n\
                 -device) printf 'name \"vhost-user-vsock-pci\", bus PCI\\n' ;;\n\
                 esac\n",
            );
            fixture.program(
                "virtiofsd",
                "printf '      --readonly   Mark the file system read-only\\n      --fd <FD>    File descriptor\\n      --cache <CACHE>\\n'\n",
            );
            fixture.program(
                "vhost-device-vsock",
                "printf '  --uds-path <UDS_PATH>\\n  --groups <GROUPS>\\n'\n",
            );
            fixture.program(
                "bwrap",
                "printf '    --bind-fd FD DEST\\n    --ro-bind-fd FD DEST\\n    --size BYTES\\n    \
                 --disable-userns\\n    --remount-ro DEST\\n    --seccomp FD\\n'\n",
            );
            fixture
        }

        fn bin(&self) -> PathBuf {
            self.dir.path().join("bin")
        }

        fn program(&self, name: &str, body: &str) {
            humanitl_config::system_tool::stand_ins_in(&self.bin());
            crate::test_support::write_program(
                &self.bin().join(name),
                &format!("#!/bin/sh\n{body}"),
            );
        }

        fn check(&self, config: &QemuConfig) -> Result<(), Diagnostic> {
            missing_on(&self.host, &self.env, config, FORKY).map(drop)
        }

        fn finding(&self, config: &QemuConfig) -> Diagnostic {
            let err = self.check(config).expect_err("a prerequisite is missing");
            assert_eq!(err.code.as_str(), "SANDBOX_045", "{}", err.why);
            assert!(err.why.ends_with("Nothing was started"), "{}", err.why);
            err
        }
    }

    fn copied(err: &Diagnostic) -> String {
        match &err.fix {
            Some(FixAction::CopyCommand(command)) => command.clone(),
            other => panic!("expected a command, got {other:?}"),
        }
    }

    /// Die Fassung des Gastkernels aus dem Kopf seiner Konfiguration steht
    /// im Beleg, und keine Fassung wird abgelehnt (HUM-484): 6.1 (Debian
    /// bookworm), 6.12 (der Kernel der CI) und 7.3 gehen, und ohne Kopf
    /// nennt der Beleg die unbekannte Fassung.
    ///
    /// Mutationsbeweis: die Untergrenze 6.6 aus HUM-469 zurück, 6.1 wird
    /// abgelehnt, und der Test wird rot.
    #[test]
    fn the_guest_kernel_version_is_shown_and_never_refused() {
        let header = |version: &str| {
            format!(
                "#\n# Automatically generated file; DO NOT EDIT.\n\
                 # Linux/x86 {version} Kernel Configuration\n#\nCONFIG_VIRTIO_FS=y\n"
            )
        };
        assert_eq!(config_release(&header("6.12.115")), Some((6, 12)));
        assert_eq!(config_release(&header("6.1.0-28-amd64")), Some((6, 1)));
        assert_eq!(config_release(&header("6.6")), Some((6, 6)));
        assert_eq!(config_release("CONFIG_VIRTIO_FS=y\n"), None);
        assert_eq!(config_release(&header("six.12")), None);

        let fixture = Fixture::complete();
        let config = fixture.host.boot.join(format!("config-{RELEASE}"));
        let virtio = |fixture: &Fixture| {
            each_on(&fixture.host, &fixture.env, &QemuConfig::default(), FORKY)
                .into_iter()
                .find(|(which, _)| *which == Prerequisite::VirtioFs)
                .map(|(_, line)| checked(line))
                .unwrap()
        };

        for (version, shown) in [
            ("6.1.0-28-amd64", "kernel 6.1"),
            ("6.12.115", "kernel 6.12"),
            ("7.3.4", "kernel 7.3"),
        ] {
            std::fs::write(&config, header(version)).unwrap();
            fixture.check(&QemuConfig::default()).expect(version);
            let line = virtio(&fixture).expect(version);
            assert!(line.contains(shown), "{line}");
        }

        std::fs::write(&config, "CONFIG_VIRTIO_FS=y\n").unwrap();
        fixture.check(&QemuConfig::default()).expect("no header");
        let line = virtio(&fixture).unwrap();
        assert!(line.contains("kernel version unknown"), "{line}");
    }

    #[test]
    fn a_complete_host_misses_nothing() {
        let fixture = Fixture::complete();
        fixture
            .check(&QemuConfig::default())
            .expect("everything is there");
        let lines = each_on(&fixture.host, &fixture.env, &QemuConfig::default(), FORKY);
        assert_eq!(lines.len(), 8);
        assert!(
            lines
                .iter()
                .all(|(_, line)| matches!(line, StaticLine::Checked(Ok(_)))),
            "{lines:?}"
        );
    }

    /// HUM-444: virtiofs must be built in; a module, a missing line and a
    /// configuration that cannot be read are each a finding with the key that
    /// names another kernel, never a pass. Each doctor line stands alone.
    #[test]
    fn a_kernel_without_virtiofs_built_in_is_a_finding() {
        let fixture = Fixture::complete();
        let config = fixture.host.boot.join(format!("config-{RELEASE}"));
        for (text, needle) in [
            (Some("CONFIG_VIRTIO_FS=m\n"), "CONFIG_VIRTIO_FS=m"),
            (Some("# CONFIG_VIRTIO_FS is not set\n"), "is not set"),
            (Some("CONFIG_OTHER=y\n"), "no CONFIG_VIRTIO_FS line"),
            (None, "cannot be read"),
        ] {
            match text {
                Some(text) => std::fs::write(&config, text).unwrap(),
                None => std::fs::remove_file(&config).unwrap(),
            }
            let err = fixture.finding(&QemuConfig::default());
            assert!(err.why.contains(needle), "{needle}: {}", err.why);
            // Welcher Kernel der richtige ist, weiß nur der Mensch: Der Rat
            // steht im Satz, kein leerer Wert als `ChangeSetting` (HUM-507).
            assert!(err.why.contains("sandbox.qemu.kernel"), "{}", err.why);
            assert_eq!(err.fix, None);
            let lines = each_on(&fixture.host, &fixture.env, &QemuConfig::default(), FORKY);
            let failed: Vec<_> = lines
                .iter()
                .filter(|(_, line)| matches!(line, StaticLine::Checked(Err(_))))
                .map(|(id, _)| *id)
                .collect();
            assert_eq!(failed, [Prerequisite::VirtioFs]);
        }
        // The configured image takes its configuration from beside itself.
        let other = fixture.dir.path().join("vmlinuz");
        std::fs::write(&other, "k").unwrap();
        std::fs::write(fixture.dir.path().join("config"), "CONFIG_VIRTIO_FS=y\n").unwrap();
        fixture
            .check(&QemuConfig {
                kernel: Some(other),
                ..QemuConfig::default()
            })
            .expect("the configured kernel has virtiofs built in");
        assert_eq!(config_beside(Path::new("/k/bzImage")), None);
    }

    /// Das Ergebnis einer Zeile, die geprüft hat; eine ohne Messung ist hier
    /// ein Fehler des Tests.
    fn checked(line: StaticLine<Prerequisite>) -> Result<String, Diagnostic> {
        match line {
            StaticLine::Checked(result) => result.map_err(|lacking| lacking.finding),
            StaticLine::Unchecked { after, .. } => panic!("unchecked after {after:?}"),
        }
    }

    fn modules_line(fixture: &Fixture, config: &QemuConfig) -> Result<String, Diagnostic> {
        each_on(&fixture.host, &fixture.env, config, FORKY)
            .into_iter()
            .find(|(which, _)| *which == Prerequisite::Modules)
            .map(|(_, line)| checked(line))
            .expect("a line for the modules")
    }

    /// HUM-495: Fehlt das Kernel-Abbild, ist `virtio_fs` ohne Messung und
    /// verweist auf die Zeile `kernel`, statt deren Befund zu wiederholen;
    /// nur die Zeile `kernel` ist ein Befund. Mutationsbeweis: die Zeile
    /// `virtio_fs` erbt wieder den Befund des Abbilds (`Err(missing.clone())`),
    /// und der Test wird rot.
    #[test]
    fn without_a_kernel_image_virtio_fs_is_unchecked_and_names_the_kernel_line() {
        let fixture = Fixture::complete();
        std::fs::remove_file(fixture.host.boot.join(format!("vmlinuz-{RELEASE}"))).unwrap();
        let lines = each_on(&fixture.host, &fixture.env, &QemuConfig::default(), FORKY);
        let line = |which: Prerequisite| {
            lines
                .iter()
                .find(|(id, _)| *id == which)
                .map(|(_, line)| line.clone())
                .expect("a line")
        };
        assert!(
            matches!(line(Prerequisite::Kernel), StaticLine::Checked(Err(_))),
            "{lines:?}"
        );
        assert_eq!(
            line(Prerequisite::VirtioFs),
            StaticLine::Unchecked {
                after: Prerequisite::Kernel,
                needs: "the kernel image",
            }
        );
        let failed: Vec<_> = lines
            .iter()
            .filter(|(_, line)| matches!(line, StaticLine::Checked(Err(_))))
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(failed, [Prerequisite::Kernel]);
    }

    /// HUM-529: Ein Verzeichnis, das der Blick nicht erreicht (hier: ein
    /// Elternverzeichnis ohne Suchrecht, wie `ProtectKernelModules` es unter
    /// der Unit von 0.4.0 machte), heißt verborgen, nie „gibt es nicht", und
    /// der Weg ist die Unit, die Humanitl schreibt, kein Paket. Als Root gilt
    /// kein Suchrecht, dort sagt der Test nichts.
    #[test]
    fn a_hidden_module_directory_is_named_hidden_and_not_missing() {
        use std::os::unix::fs::PermissionsExt as _;
        if rustix::process::geteuid().is_root() {
            eprintln!("skipped: root searches every directory");
            return;
        }
        let mut fixture = Fixture::complete();
        let root = fixture.host.modules_root.clone();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o000)).unwrap();
        let line = modules_line(&fixture, &QemuConfig::default());
        // Mit dem Paket ist der Weg dessen Update und ein Neustart des
        // Dienstes (`crate::service_unit`).
        fixture.host.service_fix =
            FixAction::CopyCommand(crate::service_unit::RESTART_COMMAND.to_owned());
        let packaged = modules_line(&fixture, &QemuConfig::default());
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            copied(&packaged.expect_err("hidden as well")),
            crate::service_unit::RESTART_COMMAND
        );
        let hidden = line.expect_err("the daemon cannot see it");
        for way in ["humanitl daemon install", "systemctl --user daemon-reload"] {
            assert!(hidden.why.contains(way), "{way}: {}", hidden.why);
        }
        assert!(
            hidden.why.contains("hidden from the background service"),
            "{}",
            hidden.why
        );
        assert!(
            !hidden.why.contains("there is no directory"),
            "{}",
            hidden.why
        );
        assert_eq!(hidden.fix, Some(FixAction::InstallService));
    }

    /// HUM-529: Fehlen die Module des laufenden Kernels, aber andere sind
    /// installiert, hat ein Upgrade das Paket entfernt; der Weg ist ein
    /// Neustart, nie `apt install`, das nichts täte. Dasselbe für das
    /// Abbild unter `/boot`. Ein gesetzter Pfad zeigt auf seinen Schlüssel. Mutationsbeweis:
    /// `not_installed` ohne den Zweig für andere Kernel wird hier rot.
    #[test]
    fn a_running_kernel_removed_by_an_upgrade_asks_for_a_reboot() {
        let fixture = Fixture::complete();
        let modules = fixture.host.modules_root.join(RELEASE);
        std::fs::remove_dir_all(&modules).unwrap();
        // Nur Module eines anderen Kernels, noch kein anderes Abbild.
        std::fs::create_dir_all(fixture.host.modules_root.join("7.3.5+deb14-amd64")).unwrap();
        std::fs::create_dir_all(fixture.host.modules_root.join(".hidden")).unwrap();
        let err = modules_line(&fixture, &QemuConfig::default()).expect_err("removed");
        assert_eq!(copied(&err), REBOOT_COMMAND, "{}", err.why);
        assert!(
            err.why.contains("modules of 7.3.5+deb14-amd64 are"),
            "{}",
            err.why
        );
        assert!(
            err.why.contains(&modules.display().to_string()),
            "{}",
            err.why
        );

        // Hat nur eine der beiden Hälften einen anderen Kernel, bringt das
        // Paket die fehlende, und danach kommt der Neustart (GitHub #321).
        let both = "sudo apt install linux-image-amd64";
        std::fs::remove_file(fixture.host.boot.join(format!("vmlinuz-{RELEASE}"))).unwrap();
        let err = fixture.finding(&QemuConfig::default());
        assert!(err.why.contains("kernel image"), "{}", err.why);
        assert_eq!(copied(&err), both, "{}", err.why);
        assert!(
            err.why.contains("then restart the computer. Details:"),
            "{}",
            err.why
        );
        std::fs::write(fixture.host.boot.join("vmlinuz-7.3.5+deb14-amd64"), "k").unwrap();
        let err = fixture.finding(&QemuConfig::default());
        assert_eq!(copied(&err), REBOOT_COMMAND, "{}", err.why);
        assert!(err.why.contains("7.3.5+deb14-amd64"), "{}", err.why);

        std::fs::remove_dir_all(fixture.host.modules_root.join("7.3.5+deb14-amd64")).unwrap();
        let err = modules_line(&fixture, &QemuConfig::default()).expect_err("no modules at all");
        assert_eq!(copied(&err), both, "{}", err.why);

        std::fs::write(fixture.host.boot.join(format!("vmlinuz-{RELEASE}")), "k").unwrap();
        let configured = QemuConfig {
            modules: Some(fixture.dir.path().join("own-modules")),
            ..QemuConfig::default()
        };
        let err = modules_line(&fixture, &configured).expect_err("unset");
        // Das richtige Verzeichnis kennt nur der Mensch; der Rat steht im
        // Satz (HUM-507).
        assert!(err.why.contains("sandbox.qemu.modules"), "{}", err.why);
        assert_eq!(err.fix, None);
    }

    /// GitHub #321: everything that is missing stands in one finding, and one
    /// command brings all of it.
    ///
    /// Mutation proof: stop after the first missing part, and the others are
    /// absent from the text and the command.
    #[test]
    fn every_missing_piece_is_named_with_one_command() {
        let fixture = Fixture::complete();
        let steps = [
            ("bwrap", "bubblewrap"),
            ("vhost-device-vsock", "vhost-device-vsock"),
            ("virtiofsd", "virtiofsd"),
            ("qemu-system-x86_64", "qemu-system-x86"),
        ];
        let mut packages: Vec<&str> = Vec::new();
        for (name, package) in steps {
            std::fs::remove_file(fixture.bin().join(name)).expect("rm program");
            packages.insert(0, package);
            let err = fixture.finding(&QemuConfig::default());
            for (gone, _) in steps.iter().take(packages.len()) {
                assert!(
                    err.why.contains(&format!("the program {gone},")),
                    "{gone}: {}",
                    err.why
                );
            }
            assert_eq!(
                copied(&err),
                format!("sudo apt install {}", packages.join(" "))
            );
        }

        std::fs::remove_dir_all(fixture.host.modules_root.join(RELEASE)).expect("rm modules");
        std::fs::remove_file(fixture.host.boot.join(format!("vmlinuz-{RELEASE}"))).expect("rm");
        std::fs::remove_file(&fixture.host.kvm).expect("rm kvm");
        let err = fixture.finding(&QemuConfig::default());
        for part in [
            "hardware virtualization",
            "kernel image",
            "module directory",
        ] {
            assert!(err.why.contains(part), "{part}: {}", err.why);
        }
        assert_eq!(
            copied(&err),
            "sudo apt install qemu-system-x86 virtiofsd vhost-device-vsock bubblewrap \
             linux-image-amd64 && (sudo modprobe kvm_intel || sudo modprobe kvm_amd)"
        );
    }

    /// GitHub #321: where the distribution has no such package, one sentence
    /// says so and there is no command; the parts it does have are named, but
    /// a command for them alone would lead to the next refusal.
    ///
    /// Mutation proof: answer `Offer::Yes` for `vhost-device-vsock` on every
    /// Debian, and Debian 13 shows a command that cannot work.
    #[test]
    fn a_package_the_distribution_does_not_have_gets_no_command() {
        let on = |text: &str| Distribution::from_os_release(text);
        let fixture = Fixture::complete();
        for name in ["vhost-device-vsock", "qemu-system-x86_64"] {
            std::fs::remove_file(fixture.bin().join(name)).expect("rm program");
        }
        let finding = |distribution| {
            missing_on(
                &fixture.host,
                &fixture.env,
                &QemuConfig::default(),
                distribution,
            )
            .expect_err("two programs are missing")
        };
        for (text, shown) in [
            ("ID=debian\nVERSION_ID=\"13\"\n", "Debian 13"),
            ("ID=ubuntu\nVERSION_ID=\"26.04\"\n", "Ubuntu 26.04"),
            ("ID=arch\n", "Arch Linux"),
        ] {
            let err = finding(on(text));
            assert_eq!(err.fix, None, "{shown}");
            assert!(
                err.why.contains(&format!(
                    "{shown} has no suitable package of vhost-device-vsock, so this level cannot \
                     be used on this version of the system"
                )),
                "{}",
                err.why
            );
            assert!(err.why.contains("qemu-system-x86_64"), "{}", err.why);
        }
        let err = finding(on(
            "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\nVERSION_ID=22\n",
        ));
        assert_eq!(err.fix, None);
        assert!(
            err.why
                .contains("Humanitl does not know whether this system"),
            "{}",
            err.why
        );
        for (text, step) in [
            (
                "ID=debian\nVERSION_ID=\"14\"\n",
                "sudo apt install qemu-system-x86 vhost-device-vsock",
            ),
            (
                "ID=debian\n",
                "sudo apt install qemu-system-x86 vhost-device-vsock",
            ),
            (
                "ID=ubuntu\nVERSION_ID=\"26.10\"\n",
                "sudo apt install qemu-system-x86 vhost-device-vsock",
            ),
            (
                "ID=fedora\nVERSION_ID=44\n",
                "sudo dnf install qemu-system-x86-core vhost-device-vsock",
            ),
        ] {
            assert_eq!(copied(&finding(on(text))), step);
        }
    }

    /// GitHub #321: the finding begins with what is missing and what to do, in
    /// plain words; paths, answers and the other way to start come after
    /// "Details". A step is named as the way out only where it is all of it.
    ///
    /// Mutation proof: put the reasons into the first sentence.
    #[test]
    fn the_finding_begins_with_plain_words() {
        let plain = |fixture: &Fixture| {
            let err = fixture.finding(&QemuConfig::default());
            let (plain, details) = err.why.split_once(" Details: ").expect("details");
            for word in ["PATH", "--", "backend", "/usr"] {
                assert!(!plain.contains(word), "{word}: {plain}");
            }
            assert!(details.ends_with("Nothing was started"), "{details}");
            plain.to_owned()
        };
        let fixture = Fixture::complete();
        for name in ["vhost-device-vsock", "qemu-system-x86_64"] {
            std::fs::remove_file(fixture.bin().join(name)).expect("rm program");
        }
        std::fs::remove_file(&fixture.host.kvm).expect("rm kvm");
        assert_eq!(
            plain(&fixture),
            "the isolation level \"Own kernel\" cannot start here yet. Missing: hardware \
             virtualization (/dev/kvm), the program qemu-system-x86_64 and the program \
             vhost-device-vsock. Run the suggested command in a terminal."
        );
        let config = fixture.host.boot.join(format!("config-{RELEASE}"));
        std::fs::write(config, "CONFIG_VIRTIO_FS=m\n").expect("config");
        assert!(
            plain(&fixture)
                .ends_with("Take the suggested step first; the details say what else to do."),
            "{}",
            plain(&fixture)
        );
    }

    /// GitHub #321: each line of the doctor carries its own reason, and its
    /// step only where every step together makes the level start; all of them
    /// carry the one finding, so it stands once below the table.
    ///
    /// Mutation proof: name the command although a package does not exist.
    #[test]
    fn a_line_of_the_doctor_names_its_reason_and_a_step_that_helps() {
        let fixture = Fixture::complete();
        for name in ["vhost-device-vsock", "qemu-system-x86_64"] {
            std::fs::remove_file(fixture.bin().join(name)).expect("rm program");
        }
        let lines = |distribution| -> Vec<Lacking> {
            each_on(
                &fixture.host,
                &fixture.env,
                &QemuConfig::default(),
                distribution,
            )
            .into_iter()
            .filter_map(|(_, line)| match line {
                StaticLine::Checked(Err(lacking)) => Some(lacking),
                _ => None,
            })
            .collect()
        };
        let forky = lines(FORKY);
        assert_eq!(forky.len(), 2, "{forky:?}");
        assert!(
            forky[0].reason.contains("the program qemu-system-x86_64")
                && forky[0]
                    .reason
                    .ends_with("run sudo apt install qemu-system-x86"),
            "{}",
            forky[0].reason
        );
        assert_eq!(forky[0].finding, forky[1].finding);

        let trixie = lines(Distribution::from_os_release("ID=debian\nVERSION_ID=13\n"));
        assert!(!trixie[0].reason.contains("sudo"), "{}", trixie[0].reason);
        assert!(
            trixie[1]
                .reason
                .ends_with("Debian 13 has no suitable package of it"),
            "{}",
            trixie[1].reason
        );
    }

    /// GitHub #321: a program that is too old is not cured by the package of
    /// the same age, and one the settings name by no package at all.
    #[test]
    fn an_old_program_gets_only_a_step_that_helps() {
        let fixture = Fixture::complete();
        fixture.program("virtiofsd", "printf '  --fd <FD>\\n  --cache <C>\\n'\n");
        let on = |text: &str, config: &QemuConfig| {
            missing_on(
                &fixture.host,
                &fixture.env,
                config,
                Distribution::from_os_release(text),
            )
            .expect_err("too old")
        };
        let plain = QemuConfig::default();
        let noble = on("ID=ubuntu\nVERSION_ID=\"24.04\"\n", &plain);
        assert_eq!(noble.fix, None);
        assert!(noble.why.contains("Ubuntu 24.04"), "{}", noble.why);
        let forky = on("ID=debian\nVERSION_ID=\"14\"\n", &plain);
        assert_eq!(copied(&forky), "sudo apt install virtiofsd");
        let own = QemuConfig {
            virtiofsd: Some(fixture.bin().join("virtiofsd")),
            ..QemuConfig::default()
        };
        assert_eq!(on("ID=debian\nVERSION_ID=\"14\"\n", &own).fix, None);
    }

    /// A service in a user namespace of its own cannot inspect a session, so
    /// the level is not usable and no step claims otherwise; a service in the
    /// namespace of whoever started it can.
    ///
    /// Mutation proof: let `service_can_check` pass always.
    #[test]
    fn a_service_kept_apart_from_its_sessions_does_not_offer_the_level() {
        let mut fixture = Fixture::complete();
        fixture.host.sees_other_units = false;
        let err = fixture.finding(&QemuConfig::default());
        assert!(err.why.contains("inspect the processes"), "{}", err.why);
        assert_eq!(err.fix, None);
        // Nothing else that is missing gets a command either, and all of it is
        // named.
        std::fs::remove_file(&fixture.host.kvm).expect("rm kvm");
        let err = fixture.finding(&QemuConfig::default());
        assert!(err.why.contains("hardware virtualization"), "{}", err.why);
        assert_eq!(err.fix, None);
        // The line of a part that has a step names it only where the service
        // can check a session, because only there it leads to a start.
        for (sees, named) in [(true, true), (false, false)] {
            fixture.host.sees_other_units = sees;
            let lines = each_on(&fixture.host, &fixture.env, &QemuConfig::default(), FORKY);
            let StaticLine::Checked(Err(kvm)) = &lines[0].1 else {
                panic!("{lines:?}");
            };
            assert_eq!(kvm.reason.contains("; run "), named, "{}", kvm.reason);
        }

        let first = "         0          0 4294967295\n";
        let own = "      1000       1000          1\n";
        assert!(same_user_namespace(first, Some(first)));
        assert!(same_user_namespace(first, None));
        assert!(same_user_namespace(own, Some(own)));
        assert!(!same_user_namespace(own, Some(first)));
        assert!(!same_user_namespace(own, None));
    }

    /// Eine Fähigkeit, die in der Hilfe fehlt, ist eine fehlende
    /// Voraussetzung, und `--fd` zählt nicht als Teil von `--bind-fd`.
    #[test]
    fn a_capability_missing_from_the_help_is_named() {
        for (name, body, word) in [
            (
                "vhost-device-vsock",
                "printf '  --uds-path <P>\\n'\n",
                "--groups",
            ),
            (
                "virtiofsd",
                "printf '  --readonly\\n  --bind-fd\\n'\n",
                "--fd",
            ),
            (
                "virtiofsd",
                "printf '  --readonly\\n  --fd <FD>\\n'\n",
                "--cache",
            ),
            ("bwrap", "printf '  --ro-bind-fd FD DEST\\n'\n", "--bind-fd"),
            (
                "bwrap",
                "printf '  --bind-fd FD DEST\\n  --ro-bind-fd FD DEST\\n'\n",
                "--size",
            ),
            // HUM-557: der Abschluss jedes Gefängnisses. `--add-seccomp-fd`
            // nennt `--seccomp` nicht.
            (
                "bwrap",
                "printf '  --bind-fd FD\\n  --ro-bind-fd FD\\n  --size B\\n  --remount-ro D\\n  \
                 --seccomp FD\\n'\n",
                "--disable-userns",
            ),
            (
                "bwrap",
                "printf '  --bind-fd FD\\n  --ro-bind-fd FD\\n  --size B\\n  --disable-userns\\n  \
                 --seccomp FD\\n'\n",
                "--remount-ro",
            ),
            (
                "bwrap",
                "printf '  --bind-fd FD\\n  --ro-bind-fd FD\\n  --size B\\n  --disable-userns\\n  \
                 --remount-ro D\\n  --add-seccomp-fd FD\\n'\n",
                "--seccomp",
            ),
            (
                "qemu-system-x86_64",
                "printf 'microvm-legacy\\nname \"vhost-user-vsock-pci\"\\n'\n",
                "microvm",
            ),
        ] {
            let fixture = Fixture::complete();
            fixture.program(name, body);
            let err = fixture.finding(&QemuConfig::default());
            assert!(err.why.contains(word), "{name}: {}", err.why);
            assert!(err.why.contains("does not name it"), "{name}: {}", err.why);
        }
    }

    /// Der Dienst der Dateisysteme liegt unter Debian nicht im `PATH`; ein
    /// gesetzter Pfad ersetzt die Suche, und einer, der nicht ausführbar ist,
    /// wird mit seinem Schlüssel genannt.
    #[test]
    fn libexec_and_configured_paths_replace_the_search() {
        let fixture = Fixture::complete();
        let daemon = fixture.bin().join("virtiofsd");
        humanitl_config::system_tool::stand_ins_in(&fixture.host.libexec);
        std::fs::rename(&daemon, fixture.host.libexec.join("virtiofsd")).expect("move");
        fixture
            .check(&QemuConfig::default())
            .expect("found under libexec");

        let config = QemuConfig {
            vhost_device_vsock: Some(fixture.dir.path().join("nope")),
            ..QemuConfig::default()
        };
        let err = fixture.finding(&config);
        assert!(
            err.why.contains("sandbox.qemu.vhost_device_vsock"),
            "{}",
            err.why
        );

        let kernel = fixture.dir.path().join("vmlinuz-own");
        std::fs::write(&kernel, "k").expect("kernel");
        std::fs::write(
            fixture.dir.path().join("config-own"),
            "CONFIG_VIRTIO_FS=y\n",
        )
        .expect("config");
        let modules = fixture.dir.path().join("own-modules");
        std::fs::create_dir_all(&modules).expect("modules");
        let unknown_release = Fixture {
            host: Host {
                release: None,
                ..fixture.host.clone()
            },
            ..fixture
        };
        let err = unknown_release.finding(&QemuConfig::default());
        assert!(err.why.contains("sandbox.qemu.kernel"), "{}", err.why);
        unknown_release
            .check(&QemuConfig {
                kernel: Some(kernel),
                modules: Some(modules),
                ..QemuConfig::default()
            })
            .expect("named paths need no release");
    }

    /// Ein Kernel-Abbild, das es gibt und das dieser Nutzer nicht lesen
    /// kann, bekommt einen Befehl mit seinem zitierten Pfad. Als Root liest
    /// jeder alles; dort gibt es den Fall nicht.
    #[test]
    fn an_unreadable_kernel_image_is_named_with_a_quoted_path() {
        use std::os::unix::fs::PermissionsExt as _;
        if rustix::process::geteuid().is_root() {
            return;
        }
        let fixture = Fixture::complete();
        let image = fixture.dir.path().join("a kernel");
        std::fs::write(&image, "k").expect("kernel");
        std::fs::set_permissions(&image, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        let err = fixture.finding(&QemuConfig {
            kernel: Some(image.clone()),
            ..QemuConfig::default()
        });
        assert!(err.why.contains("not readable"), "{}", err.why);
        assert_eq!(
            copied(&err),
            format!(
                "sudo chmod 0644 {}",
                humanitl_core::shell::shell_path(&image)
            )
        );
    }

    /// Ein Programm, das nicht antwortet, hält die Prüfung nicht auf: Nach
    /// der Frist wird es beendet, und der Befund nennt es.
    #[test]
    fn a_program_that_does_not_answer_is_cut_off() {
        let fixture = Fixture::complete();
        fixture.program("bwrap", "exec /bin/sleep 60\n");
        let started = Instant::now();
        let err = fixture.finding(&QemuConfig::default());
        assert!(
            started.elapsed() < HELP_TIMEOUT * 3,
            "{:?}",
            started.elapsed()
        );
        assert!(err.why.contains("did not within"), "{}", err.why);
    }

    /// Ein Programm, das ein schlafendes Kind forkt und selbst nie endet:
    /// Nach der Frist ist kein Prozess seiner Gruppe mehr am Leben, und die
    /// Prüfung kommt trotzdem innerhalb der Frist zurück.
    #[test]
    fn a_forking_program_that_does_not_answer_leaves_no_process_behind() {
        let fixture = Fixture::complete();
        let pid_file = fixture.dir.path().join("forked.pid");
        fixture.program(
            "bwrap",
            &format!(
                "/bin/sleep 61 &\necho $! > '{}'\nexec /bin/sleep 60\n",
                pid_file.display()
            ),
        );
        let started = Instant::now();
        let err = fixture.finding(&QemuConfig::default());
        assert!(
            started.elapsed() < HELP_TIMEOUT + Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        assert!(err.why.contains("did not within"), "{}", err.why);
        let forked: u32 = std::fs::read_to_string(&pid_file)
            .expect("the program wrote the pid of its child")
            .trim()
            .parse()
            .expect("a pid");
        let gone = Instant::now() + Duration::from_secs(2);
        while crate::test_support::process_alive(forked) && Instant::now() < gone {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !crate::test_support::process_alive(forked),
            "the forked child {forked} survived"
        );
    }

    /// Ein Programm, das ein Kind mit seiner Ausgabe hinterlässt und selbst
    /// sofort endet: Die Prüfung beendet das Kind mit der Gruppe, bevor sie
    /// den Anführer einsammelt, und wartet nicht auf dessen Pipes.
    #[test]
    fn a_program_that_exits_and_leaves_a_child_leaves_no_process_behind() {
        let fixture = Fixture::complete();
        let pid_file = fixture.dir.path().join("forked.pid");
        fixture.program(
            "bwrap",
            &format!(
                "/bin/sleep 61 &\necho $! > '{}'\nexit 0\n",
                pid_file.display()
            ),
        );
        let started = Instant::now();
        let _ = fixture.finding(&QemuConfig::default());
        assert!(started.elapsed() < HELP_TIMEOUT, "{:?}", started.elapsed());
        let forked: u32 = std::fs::read_to_string(&pid_file)
            .expect("the program wrote the pid of its child")
            .trim()
            .parse()
            .expect("a pid");
        let gone = Instant::now() + Duration::from_secs(2);
        while crate::test_support::process_alive(forked) && Instant::now() < gone {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !crate::test_support::process_alive(forked),
            "the forked child {forked} survived"
        );
    }
}
