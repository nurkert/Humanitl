//! Die `AppArmor`-Sperre für Nutzer-Namensräume und das Profil, das genau die
//! Programme von Humanitl davon ausnimmt (GitHub #343).
//!
//! Ubuntu ab 23.10 setzt `kernel.apparmor_restrict_unprivileged_userns=1`.
//! Ein Programm ohne Profil bekommt dann zwar noch einen Nutzer-Namensraum,
//! darin aber keine Rechte: Die Sandbox scheitert an ihrer
//! Loopback-Schnittstelle. Das Paket bringt ein Profil mit
//! (`packaging/apparmor/humanitl`); wer ohne root installiert hat, bekommt
//! hier den einen Befehl, der eines für genau seine Programme anlegt.
//!
//! **Der Befehl zeigt, was er schreibt:** Der ganze Text des Profils steht in
//! der Zeile, bevor `sudo` nach dem Passwort fragt. Und der Befund sagt, was
//! das Profil dort nicht kann: Programme in einem Verzeichnis des Nutzers
//! kann ein anderes Programm desselben Kontos ersetzen. Beim Paket gehören
//! sie root.
//!
//! **Kein Schutz vor dem eigenen Konto.** Das Profil hält die Sperre für
//! Programme aufrecht, die nicht über Humanitl gehen. Ein Programm, das schon
//! unter demselben Konto läuft, kommt über Humanitl an das Recht, auch beim
//! Paket; eine Prüfung des gestarteten `bwrap` verspräche mehr, als sie hält.
//! root gibt das Recht niemandem, und aus einer Sandbox hilft es nicht.

use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use humanitl_core::diagnostics::codes::SANDBOX_058;
use humanitl_core::shell::{shell_path, shell_word};
use humanitl_core::{Diagnostic, FixAction, Severity};

/// Der Schalter der Sperre.
pub const RESTRICTION_FILE: &str = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";

/// Wo das Paket seine Programme ablegt; das Profil des Pakets gilt für sie.
const PACKAGE_BIN: &str = "/usr/lib/humanitl/bin";

/// Wo das Paket sein Profil bereithält.
const PACKAGE_PROFILE: &str = "/usr/share/humanitl/apparmor/humanitl";

/// Wo `AppArmor` seine Profile liest.
const PROFILE_DIR: &str = "/etc/apparmor.d";

/// Der Name des Profils; das eines Nutzers hängt seine Nummer an.
const PROFILE: &str = "humanitl";

/// Wohin `daemon install` aus einem `AppImage` die Programme legt, unter dem
/// Heimatverzeichnis; darunter ein Verzeichnis je Fassung.
const COPIES: &str = ".local/lib/humanitl";

/// Der Abschnitt der Anleitung, der Sperre und Profil erklärt.
const GUIDE: &str =
    "https://github.com/nurkert/Humanitl/blob/main/docs/guides/install.md#user-namespaces";

/// Was nach dem Laden noch fehlt: Ein laufender Dienst bekommt das Profil
/// erst mit dem nächsten Start.
const RESTART: &str = "systemctl --user try-restart humanitld.service";

/// Ob der Inhalt des Schalters die Sperre meldet.
#[must_use]
pub fn is_restricted(value: &str) -> bool {
    value.trim() == "1"
}

/// Ob die Sperre auf diesem Rechner gilt.
#[must_use]
pub fn restriction_in_force() -> bool {
    restriction_in(Path::new(RESTRICTION_FILE))
}

/// Dasselbe für eine andere Datei als [`RESTRICTION_FILE`]. Fehlt sie, gibt es
/// die Sperre nicht.
#[must_use]
pub fn restriction_in(file: &Path) -> bool {
    std::fs::read_to_string(file).is_ok_and(|value| is_restricted(&value))
}

/// Wie das Profil für die laufenden Programme zustande kommt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileWay {
    /// Der laufende Prozess trägt schon ein Profil von Humanitl; die Sperre
    /// ist dann nicht der Grund.
    Covered,
    /// Das Paket hat sein Profil abgelegt, es ist nur nicht geladen.
    Load,
    /// Das Paket bringt eines mit, es liegt aber nicht bei `AppArmor`.
    CopyFromPackage,
    /// Die Programme liegen beim Nutzer; das Profil nennt ihren Pfad.
    Own {
        /// Der Pfad der Programme im Profil.
        programs: String,
        /// Der Name von Profil und Datei.
        name: String,
        /// Ob die Programme dem Nutzer selbst gehören; ein anderes Programm
        /// seines Kontos könnte sie dann ersetzen.
        replaceable: bool,
    },
    /// Das Profil ist da, aber `disable/` nimmt es heraus; `apparmor_parser`
    /// überspringt es dann, mit Exit 0.
    Disabled {
        /// Der Name von Profil und Datei.
        name: String,
    },
    /// Die Kommandozeile läuft aus einem eingehängten `AppImage`, und das
    /// Profil für die Kopien des Dienstes gibt es schon: Ihr eigener Pfad
    /// wechselt mit jedem Start, sie selbst bekommt keines.
    Image,
    /// Dieses `AppArmor` kennt die Regel `userns` nicht.
    TooOld,
    /// Der Pfad der Programme lässt sich in einem Profil nicht nennen.
    Unnameable,
}

impl ProfileWay {
    /// Liest die Lage des laufenden Prozesses.
    #[must_use]
    pub fn of_this_process() -> Self {
        let label = std::fs::read_to_string("/proc/self/attr/current").unwrap_or_default();
        let exe = std::env::current_exe().unwrap_or_default();
        let uid = std::fs::metadata("/proc/self").map_or(0, |meta| meta.uid());
        Self::of(
            Path::new("/"),
            &label,
            &exe,
            std::env::home_dir().as_deref(),
            uid,
        )
    }

    fn of(root: &Path, label: &str, exe: &Path, home: Option<&Path>, uid: u32) -> Self {
        if label.starts_with(PROFILE) {
            return Self::Covered;
        }
        let there = |path: &str| root.join(path.trim_start_matches('/')).exists();
        if !there(&format!("{PROFILE_DIR}/abi/4.0")) {
            return Self::TooOld;
        }
        let disabled = |name: &str| {
            let link = root.join(format!("etc/apparmor.d/disable/{name}"));
            there(&format!("{PROFILE_DIR}/{name}")) && link.symlink_metadata().is_ok()
        };
        let dir = exe.parent().unwrap_or(exe);
        if dir == Path::new(PACKAGE_BIN) {
            if disabled(PROFILE) {
                return Self::Disabled {
                    name: PROFILE.to_owned(),
                };
            }
            return if there(&format!("{PROFILE_DIR}/{PROFILE}")) {
                Self::Load
            } else {
                Self::CopyFromPackage
            };
        }
        let mounted = is_mounted(dir);
        let Some(programs) = own_programs(dir, mounted, home) else {
            return Self::Unnameable;
        };
        let name = format!("{PROFILE}-{uid}");
        if disabled(&name) {
            return Self::Disabled { name };
        }
        if mounted && there(&format!("{PROFILE_DIR}/{name}")) {
            return Self::Image;
        }
        // Die Kopien eines `AppImage`s legt der Nutzer an.
        let replaceable = mounted
            || [exe, dir]
                .iter()
                .any(|path| std::fs::metadata(path).is_ok_and(|meta| meta.uid() == uid));
        Self::Own {
            programs,
            name,
            replaceable,
        }
    }

    /// Der Satz nach dem Fehler und der Vorschlag; `None`, wenn die Sperre
    /// nicht der Grund ist.
    fn answer(&self) -> Option<(String, FixAction)> {
        let package = "The package ships an AppArmor profile for Humanitl and what it starts";
        Some(match self {
            Self::Covered => return None,
            Self::Load => (
                format!("{package}, but it is not loaded"),
                FixAction::CopyCommand(format!(
                    "sudo apparmor_parser -r {PROFILE_DIR}/{PROFILE} && {RESTART}"
                )),
            ),
            Self::CopyFromPackage => (
                format!("{package}, but it is not in {PROFILE_DIR}"),
                FixAction::CopyCommand(format!(
                    "sudo cp {PACKAGE_PROFILE} {PROFILE_DIR}/{PROFILE} && \
                     sudo apparmor_parser -r {PROFILE_DIR}/{PROFILE} && {RESTART}"
                )),
            ),
            Self::Disabled { name } => (
                format!(
                    "The AppArmor profile {name} is there, but a link in {PROFILE_DIR}/disable \
                     turns it off"
                ),
                FixAction::CopyCommand(format!(
                    "sudo rm {PROFILE_DIR}/disable/{name} && \
                     sudo apparmor_parser -r {PROFILE_DIR}/{name} && {RESTART}"
                )),
            ),
            Self::Own {
                programs,
                name,
                replaceable,
            } => {
                let file = shell_path(&PathBuf::from(PROFILE_DIR).join(name));
                let abi = shell_word("abi <abi/4.0>,");
                let profile = shell_word(&format!(
                    "profile {name} \"{programs}\" flags=(unconfined) {{ userns, }}"
                ));
                let risk = if *replaceable {
                    ". They lie in a folder of yours, so another program of your account could \
                     replace them and get the same right; with the .deb package they belong to \
                     root"
                } else {
                    ""
                };
                (
                    format!(
                        "The command writes the profile it shows, for these programs and what \
                         they start{risk}"
                    ),
                    FixAction::CopyCommand(format!(
                        "printf '%s\\n' {abi} {profile} | sudo tee {file} && \
                         sudo apparmor_parser -r {file} && {RESTART}"
                    )),
                )
            }
            Self::Image => (
                "The profile for the installed background service is there, and sessions run \
                 through it; this command line lies in the mounted AppImage, whose path changes \
                 with every start, so no profile covers what it starts itself"
                    .to_owned(),
                FixAction::OpenUrl(GUIDE.to_owned()),
            ),
            Self::TooOld => (
                "The AppArmor of this system does not know the rule that allows them to single \
                 programs; what is left turns the restriction off for every program until \
                 the next boot"
                    .to_owned(),
                FixAction::CopyCommand(crate::bwrap::USERNS_SYSCTL_COMMAND.to_owned()),
            ),
            Self::Unnameable => (
                "The path of the programs holds a character that has a meaning in an AppArmor \
                 profile; install Humanitl in a folder without it, or use the .deb package"
                    .to_owned(),
                FixAction::OpenUrl(GUIDE.to_owned()),
            ),
        })
    }
}

/// Ob `dir` in einem eingehängten `AppImage` liegt.
fn is_mounted(dir: &Path) -> bool {
    dir.components()
        .any(|part| part.as_os_str().to_string_lossy().starts_with(".mount_"))
}

/// Der Pfad der Programme, wie er im Profil steht.
///
/// Aus einem `AppImage` läuft der Dienst aus einer Kopie je Fassung
/// (`daemon install`); damit das Profil ein Update übersteht, steht an der
/// Stelle der Fassung ein `*`. Dasselbe gilt für die Kommandozeile im
/// eingehängten Bild: Ihr eigener Pfad verschwindet mit dem Prozess, gemeint
/// ist die Kopie.
fn own_programs(dir: &Path, mounted: bool, home: Option<&Path>) -> Option<String> {
    let copies = home.map(|home| {
        std::fs::canonicalize(home)
            .unwrap_or_else(|_| home.to_path_buf())
            .join(COPIES)
    });
    let in_copy = dir.file_name().is_some_and(|name| name == "bin")
        && dir.parent().and_then(Path::parent) == copies.as_deref();
    let (base, version) = if mounted || in_copy {
        (copies?, "/*/bin")
    } else {
        (dir.to_path_buf(), "")
    };
    let base = base.to_str()?;
    let plain = |c: char| c.is_alphanumeric() || "/._-+ ".contains(c);
    (base.starts_with('/') && base.chars().all(plain))
        .then(|| format!("{base}{version}/{{humanitl,humanitld}}"))
}

/// Der Befund `SANDBOX_058` zu `message`, dem gescheiterten Versuch; `None`,
/// wenn die Programme schon ein Profil haben.
#[must_use]
pub fn blocked(way: &ProfileWay, message: &str) -> Option<Diagnostic> {
    let (next, fix) = way.answer()?;
    Some(
        Diagnostic::builder(SANDBOX_058, Severity::Blocking)
            .why(format!(
                "{message}. AppArmor allows user namespaces only to programs with a profile \
                 here. {next}"
            ))
            .fix(fix)
            .docs(GUIDE)
            .build(),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_core::block::NOTE_MAX_CHARS;

    use super::*;

    const MESSAGE: &str = "/usr/bin/bwrap --unshare-user ended with exit 1: bwrap: loopback: Failed RTM_NEWADDR: \
         Operation not permitted";

    fn root(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        dir
    }

    fn way(files: &[&str], exe: &str) -> ProfileWay {
        ProfileWay::of(
            root(files).path(),
            "unconfined\n",
            Path::new(exe),
            Some(Path::new("/home/tester")),
            1000,
        )
    }

    fn command(way: &ProfileWay) -> String {
        match blocked(way, MESSAGE).expect("a finding").fix {
            Some(FixAction::CopyCommand(command)) => command,
            other => panic!("{other:?}"),
        }
    }

    const ABI: &str = "etc/apparmor.d/abi/4.0";

    #[test]
    fn the_switch_is_on_only_with_a_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("switch");
        assert!(!restriction_in(&file), "no file, no restriction");
        for (value, on) in [("1\n", true), ("0\n", false), ("", false)] {
            std::fs::write(&file, value).unwrap();
            assert_eq!(restriction_in(&file), on, "{value:?}");
        }
    }

    #[test]
    fn a_program_under_our_profile_is_not_blocked_by_the_restriction() {
        for label in ["humanitl (unconfined)", "humanitl-1000 (unconfined)"] {
            let way = ProfileWay::of(root(&[ABI]).path(), label, Path::new("/x/y"), None, 1);
            assert_eq!(way, ProfileWay::Covered);
            assert_eq!(blocked(&way, MESSAGE), None);
        }
    }

    #[test]
    fn the_package_loads_or_copies_its_own_profile() {
        let exe = "/usr/lib/humanitl/bin/humanitld";
        let load = command(&way(&[ABI, "etc/apparmor.d/humanitl"], exe));
        assert_eq!(
            load,
            "sudo apparmor_parser -r /etc/apparmor.d/humanitl && \
             systemctl --user try-restart humanitld.service"
        );
        let copy = command(&way(&[ABI], exe));
        assert!(
            copy.starts_with(
                "sudo cp /usr/share/humanitl/apparmor/humanitl /etc/apparmor.d/humanitl && "
            ),
            "{copy}"
        );
    }

    /// Der Befehl zeigt das ganze Profil und nennt genau die Programme
    /// dieser Installation; der Satz sagt, wer sie ersetzen kann.
    #[test]
    fn an_installation_without_root_gets_a_profile_for_exactly_its_programs() {
        let ProfileWay::Own { programs, name, .. } =
            way(&[ABI], "/home/tester/.local/lib/humanitl/bin/humanitl")
        else {
            panic!("not a profile of its own")
        };
        let own = |replaceable| ProfileWay::Own {
            programs: programs.clone(),
            name: name.clone(),
            replaceable,
        };
        assert_eq!(
            command(&own(true)),
            "printf '%s\\n' 'abi <abi/4.0>,' 'profile humanitl-1000 \
             \"/home/tester/.local/lib/humanitl/bin/{humanitl,humanitld}\" flags=(unconfined) \
             { userns, }' | sudo tee /etc/apparmor.d/humanitl-1000 && \
             sudo apparmor_parser -r /etc/apparmor.d/humanitl-1000 && \
             systemctl --user try-restart humanitld.service"
        );
        for replaceable in [true, false] {
            let why = blocked(&own(replaceable), MESSAGE).unwrap().why;
            assert_eq!(
                why.contains("another program of your account could replace them"),
                replaceable,
                "{why}"
            );
        }
    }

    /// Ob der Satz stimmt, sagt der Eigentümer der Programme.
    #[test]
    fn only_programs_of_the_person_can_be_replaced() {
        let root = root(&[ABI, "bin/humanitl"]);
        let exe = root.path().join("bin/humanitl");
        let me = std::fs::metadata(&exe).unwrap().uid();
        for (uid, expected) in [(me, true), (me + 1, false)] {
            // Der Pfad des Testverzeichnisses taugt für ein Profil.
            let way = ProfileWay::of(root.path(), "", &exe, None, uid);
            let ProfileWay::Own { replaceable, .. } = way else {
                panic!("{way:?}")
            };
            assert_eq!(replaceable, expected, "{uid} of {me}");
        }
    }

    /// `apparmor_parser -r` überspringt ein abgeschaltetes Profil mit Exit 0;
    /// ohne diesen Fall käme derselbe Befehl immer wieder.
    #[test]
    fn a_disabled_profile_is_named_with_the_link_that_disables_it() {
        for (exe, name) in [
            ("/usr/lib/humanitl/bin/humanitld", "humanitl"),
            ("/home/tester/h/humanitld", "humanitl-1000"),
        ] {
            let profile = format!("etc/apparmor.d/{name}");
            let link = format!("etc/apparmor.d/disable/{name}");
            let found = way(&[ABI, &profile, &link], exe);
            assert_eq!(
                found,
                ProfileWay::Disabled {
                    name: name.to_owned()
                }
            );
            let command = command(&found);
            assert!(
                command.starts_with(&format!("sudo rm /{link} && sudo apparmor_parser -r ")),
                "{command}"
            );
        }
    }

    /// Ein Update des `AppImage`s legt eine neue Kopie an; das Profil gilt
    /// auch für sie.
    #[test]
    fn an_appimage_gets_a_profile_for_its_copies() {
        for exe in [
            "/tmp/.mount_HumaniAbCdEf/usr/lib/humanitl/bin/humanitl",
            "/home/tester/.local/lib/humanitl/0.11.0.17-42/bin/humanitld",
        ] {
            let command = command(&way(&[ABI], exe));
            assert!(
                command.contains("\"/home/tester/.local/lib/humanitl/*/bin/{humanitl,humanitld}\""),
                "{command}"
            );
        }
    }

    /// Steht das Profil schon da, hilft dessen Befehl der Kommandozeile im
    /// Bild nicht; er kommt nicht noch einmal.
    #[test]
    fn the_command_line_in_an_appimage_is_told_its_limit() {
        let way = way(
            &[ABI, "etc/apparmor.d/humanitl-1000"],
            "/tmp/.mount_HumaniAbCdEf/usr/lib/humanitl/bin/humanitl",
        );
        assert_eq!(way, ProfileWay::Image);
        let fix = blocked(&way, MESSAGE).unwrap().fix;
        assert!(matches!(fix, Some(FixAction::OpenUrl(_))), "{fix:?}");
    }

    #[test]
    fn a_path_that_would_widen_the_profile_gets_no_command() {
        for exe in [
            "/home/te*er/bin/humanitl",
            "/home/a\"b/bin/humanitl",
            "/srv/{a,b}/humanitl",
        ] {
            let way = way(&[ABI], exe);
            assert_eq!(way, ProfileWay::Unnameable, "{exe}");
            let fix = blocked(&way, MESSAGE).unwrap().fix;
            assert!(matches!(fix, Some(FixAction::OpenUrl(_))), "{fix:?}");
        }
    }

    #[test]
    fn turning_the_restriction_off_is_named_only_where_no_profile_can_be_loaded() {
        let old = way(&[], "/usr/lib/humanitl/bin/humanitld");
        assert_eq!(old, ProfileWay::TooOld);
        assert!(command(&old).contains("sysctl"));
        for exe in ["/usr/lib/humanitl/bin/humanitld", "/opt/h/humanitld"] {
            assert!(!command(&way(&[ABI], exe)).contains("sysctl"), "{exe}");
        }
    }

    /// Ein längerer Satz käme abgeschnitten in der Oberfläche an.
    #[test]
    fn every_reason_reaches_the_window_whole() {
        for way in [
            ProfileWay::Load,
            ProfileWay::CopyFromPackage,
            ProfileWay::Image,
            ProfileWay::TooOld,
            ProfileWay::Unnameable,
            ProfileWay::Own {
                programs: "/x/{humanitl,humanitld}".to_owned(),
                name: "humanitl-1000".to_owned(),
                replaceable: true,
            },
            ProfileWay::Disabled {
                name: "humanitl-1000".to_owned(),
            },
        ] {
            let why = blocked(&way, MESSAGE).unwrap().why;
            assert!(
                why.chars().count() <= NOTE_MAX_CHARS,
                "{}: {why}",
                why.len()
            );
        }
    }
}
