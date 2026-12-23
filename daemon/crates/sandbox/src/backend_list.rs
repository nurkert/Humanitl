//! Die Backends dieses Systems als Liste (HUM-432), für `SandboxBackends`.
//!
//! Oberfläche und Kommandozeile prüfen nichts selbst (ADR-018): Welche
//! Backends es gibt, welche Stufe sie bieten, ob ein Start damit ginge und was
//! fehlt, steht hier, an derselben Stelle wie die Wahl ([`crate::backend`]).
//! Jeder Eintrag geht dieselben Prüfungen wie [`crate::choose_backend`] und
//! [`crate::Backend::detect`] durch, nur ohne beim ersten Befund aufzuhören:
//! Die Liste nennt alles, was einem Start im Weg steht.
//!
//! Die Liste startet keine Sandbox. Sie fragt jedes Backend wie die Suche vor
//! jedem Start ([`crate::Backend::detect`], ohne die Zulassung): unter bwrap
//! `bwrap --version` und den Nutzer-Namensraum, unter dem VM-Backend der
//! Kernel-Stufe nur seine Voraussetzungen (HUM-464): Gerät, Programme und ihre Hilfe,
//! Kernel und Module. Den Probestart macht `doctor` (HUM-436).
//!
//! `available` heißt nie, dass ein anderes Backend einspringt: Ein nicht
//! verfügbares gewähltes Backend lässt den Start scheitern.

use std::time::Instant;

use humanitl_config::{HostResources, Paths, SandboxRef};
use humanitl_core::Diagnostic;

use crate::backend::{
    BWRAP_BACKEND, Backend, BackendChoice, SEATBELT_BACKEND, VM_BACKEND, admitted, backend_name,
    below_floor, beyond_host, isolation_of, profile_requires_another, required_by_profile, resolve,
};
use crate::backend_search::{BackendSearches, Ticket, Waited, still_searching};
use crate::launcher::IsolationLevel;

/// Die Backends, die es auf dieser Art System geben kann, in der Reihenfolge
/// der Liste: unter macOS Seatbelt, sonst bwrap, unter Linux auf x86-64 dazu
/// das VM-Backend der Kernel-Stufe (HUM-464).
pub const LISTED_BACKENDS: &[&str] = if cfg!(target_os = "macos") {
    &[SEATBELT_BACKEND]
} else if cfg!(target_arch = "x86_64") {
    &[BWRAP_BACKEND, VM_BACKEND]
} else {
    &[BWRAP_BACKEND]
};

/// Ein Backend der Liste und was ihm fehlt.
#[derive(Debug, Clone, PartialEq)]
pub struct BackendEntry {
    /// Der Name in `sandbox.backend`.
    pub name: &'static str,
    /// Die Stufe.
    pub isolation: IsolationLevel,
    /// Ob `sandbox.backend` dieses Backend wählt (`auto` aufgelöst).
    pub selected: bool,
    /// Was einem Start im Weg steht; leer, wenn er ginge.
    pub diagnostics: Vec<Diagnostic>,
}

impl BackendEntry {
    /// Ob ein Start mit diesem Backend durchginge.
    #[must_use]
    pub const fn available(&self) -> bool {
        self.diagnostics.is_empty()
    }
}

/// Die Backends dieses Systems mit ihrer Stufe, ihrer Verfügbarkeit und
/// dem, was fehlt (HUM-432).
///
/// `sandbox` ist die aufgelöste Gruppe `sandbox` ohne Projekt: Ihr Backend
/// ist das gewählte (keines, solange sie noch die entfallene Stufe mit Podman
/// nennt, GitHub #297), ihre Untergrenze die, an der jeder Eintrag gemessen
/// wird. `profile_backend` ist das Feld `[sandbox] backend` des
/// Sandbox-Profils aus `sandbox.profile`. Die Befunde je Eintrag, in dieser
/// Reihenfolge: was dem System fehlt (`SANDBOX_034`, unter bwrap
/// `SANDBOX_001` bis `SANDBOX_003`), die Anforderung des Profils
/// (`SANDBOX_036`), Ressourcen über diesem Rechner (`CONFIG_003`, HUM-502),
/// die Untergrenze (`SANDBOX_035`) und die Zulassung (`SANDBOX_048`). Das
/// System eines nicht zugelassenen Backends wird trotzdem gefragt, damit die
/// Liste sagt, was nach der Zulassung noch fehlte. Ein Eintrag ohne Befund
/// sagt voraus, dass ein Start ohne Projekt-Profil mit diesem Backend die
/// Wahl besteht.
///
/// Wartet auf jede Suche; die Backends suchen nebeneinander
/// ([`list_backends_within`]).
#[must_use]
pub fn list_backends(
    sandbox: &SandboxRef,
    profile_backend: &str,
    paths: &Paths,
) -> Vec<BackendEntry> {
    list_backends_within(
        sandbox,
        profile_backend,
        paths,
        &BackendSearches::new(),
        None,
    )
}

/// Wie [`list_backends`], mit dem Gedächtnis `searches` und bis `deadline`
/// (HUM-502).
///
/// Jedes Backend sucht in einem eigenen Thread, oder die Antwort nimmt eine
/// Suche aus `searches`, die läuft oder noch gilt
/// ([`crate::backend_search`]). Läuft die Suche eines Backends bei
/// `deadline` noch, steht es mit `DOCTOR_012` als Warnung da („wird
/// geprüft", nicht verfügbar), und alle anderen Einträge sind vollständig;
/// ohne `deadline` wartet die Antwort auf jede Suche.
#[must_use]
pub fn list_backends_within(
    sandbox: &SandboxRef,
    profile_backend: &str,
    paths: &Paths,
    searches: &BackendSearches,
    deadline: Option<Instant>,
) -> Vec<BackendEntry> {
    // Erst jede Suche starten, dann warten: So laufen sie nebeneinander, und
    // die Frist gilt für alle zusammen.
    let started: Vec<(&'static str, Search)> = LISTED_BACKENDS
        .iter()
        .map(|&name| (name, searches.detect(name, sandbox, paths)))
        .collect();
    list_backends_with(sandbox, profile_backend, |name| {
        started
            .iter()
            .find(|(listed, _)| *listed == name)
            .and_then(|(_, search)| missing_until(search, name, deadline))
    })
}

/// Wie [`list_backends`], mit einer anderen Frage an das System: `missing`
/// nennt je Backend, was ihm auf dem System fehlt, oder nichts. Der Fake des
/// Daemons spielt damit ein System, auf dem alles installiert ist, und
/// bekommt Untergrenze und Zulassung aus derselben Liste wie der
/// echte Daemon (HUM-432). Die Obergrenzen kommen von diesem Rechner.
#[must_use]
pub fn list_backends_with(
    sandbox: &SandboxRef,
    profile_backend: &str,
    missing: impl Fn(&'static str) -> Option<Diagnostic>,
) -> Vec<BackendEntry> {
    entries(sandbox, profile_backend, HostResources::probe(), missing)
}

/// Die Einträge gegen die Obergrenzen `host`.
pub(crate) fn entries(
    sandbox: &SandboxRef,
    profile_backend: &str,
    host: HostResources,
    missing: impl Fn(&'static str) -> Option<Diagnostic>,
) -> Vec<BackendEntry> {
    let chosen = resolve(backend_name(sandbox.backend)).ok();
    let floor = IsolationLevel::from(sandbox.min_isolation);
    let required = required_by_profile(profile_backend);
    LISTED_BACKENDS
        .iter()
        .map(|&name| {
            let selected = chosen == Some(name);
            let diagnostics = missing(name)
                .into_iter()
                .chain(profile_refusal(&required, name))
                .chain(beyond_host(name, sandbox, host))
                .chain(stage_refusals(name, floor))
                .collect();
            BackendEntry {
                name,
                isolation: isolation_of(name),
                selected,
                diagnostics,
            }
        })
        .collect()
}

/// Eine Suche der Liste: dieselbe, die jeder Start macht
/// (`crate::backend::detect_in_build`), über das Gedächtnis der Suchen.
type Search = Ticket<Result<Backend, Diagnostic>>;

/// Was dem System für dieses Backend fehlt, bis `deadline`; eine Suche, die
/// dann noch läuft, ist `DOCTOR_012` mit dem Befehl, der ohne Frist wartet.
fn missing_until(
    search: &Search,
    name: &'static str,
    deadline: Option<Instant>,
) -> Option<Diagnostic> {
    match search.wait(deadline) {
        Waited::Done(found) => found.err(),
        Waited::Pending(running) => Some(still_searching(
            name,
            running,
            &["humanitl", "sandbox", "backends"],
        )),
    }
}

/// `SANDBOX_036`, wenn das Sandbox-Profil ein anderes Backend verlangt, oder
/// der Befund eines Namens im Profil, den dieses Schema nicht kennt.
fn profile_refusal(
    required: &Result<Option<&'static str>, Diagnostic>,
    name: &'static str,
) -> Option<Diagnostic> {
    match required {
        Ok(Some(required)) if *required != name => Some(profile_requires_another(required, name)),
        Ok(_) => None,
        Err(unknown) => Some(unknown.clone()),
    }
}

/// Untergrenze und Zulassung einer Stufe, wie [`crate::choose_backend`] sie
/// prüft, aber beide statt nur der ersten.
fn stage_refusals(name: &'static str, floor: IsolationLevel) -> Vec<Diagnostic> {
    let choice = BackendChoice {
        name,
        isolation: isolation_of(name),
    };
    let mut refusals = Vec::new();
    if choice.isolation < floor {
        refusals.push(below_floor(&choice, floor));
    }
    if let Err(refused) = admitted(name) {
        refusals.push(refused);
    }
    refusals
}

// Jeder Fall unten fragt Linux-Backends ab; unter macOS bliebe das Modul
// leer und seine Helfer toter Code.
#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::Path;

    use humanitl_config::{Env, MinIsolation, SandboxBackendName};

    use super::*;

    /// Pfade mit `PATH` auf genau diesen Ordner und dem Laufzeitverzeichnis
    /// in `dir`, nie dem des Menschen am Rechner.
    fn paths_with(dir: &Path, bin: &Path) -> Paths {
        Paths::new(Env::from_pairs([
            ("HOME", dir.to_string_lossy().into_owned()),
            ("PATH", bin.to_string_lossy().into_owned()),
            (
                "XDG_RUNTIME_DIR",
                dir.join("run").to_string_lossy().into_owned(),
            ),
        ]))
    }

    fn codes(diagnostics: &[Diagnostic]) -> Vec<&str> {
        diagnostics.iter().map(|d| d.code.as_str()).collect()
    }

    fn entry<'a>(list: &'a [BackendEntry], name: &str) -> &'a BackendEntry {
        list.iter()
            .find(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("{name} is not listed: {list:?}"))
    }

    /// bwrap steht da wie vor HUM-432: gewählt unter `auto`, mit dem Befund
    /// seiner Suche, wenn es fehlt, und sonst nichts.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn bwrap_is_selected_by_auto_and_names_what_its_search_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("empty-bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let list = list_backends(
            &SandboxRef::default(),
            "auto",
            &paths_with(dir.path(), &bin),
        );
        assert_eq!(
            list.iter().map(|e| e.name).collect::<Vec<_>>(),
            LISTED_BACKENDS
        );
        assert_eq!(LISTED_BACKENDS[0], "bwrap");
        let bwrap = entry(&list, "bwrap");
        assert!(bwrap.selected);
        assert_eq!(bwrap.isolation, IsolationLevel::Namespaces);
        assert_eq!(codes(&bwrap.diagnostics), ["SANDBOX_001"]);
        assert_eq!(list.iter().filter(|e| e.selected).count(), 1);
    }

    /// Die Untergrenze `kernel` macht bwrap unverfügbar (`SANDBOX_035`); das
    /// VM-Backend liegt nicht darunter.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_floor_above_a_backend_is_named_in_its_entry() {
        let sandbox = SandboxRef {
            backend: SandboxBackendName::Bubblewrap,
            min_isolation: MinIsolation::Kernel,
            ..SandboxRef::default()
        };
        let list = list_backends_with(&sandbox, "auto", |_| None);
        let bwrap = entry(&list, "bwrap");
        assert!(bwrap.selected);
        assert_eq!(codes(&bwrap.diagnostics), ["SANDBOX_035"]);
        if cfg!(target_arch = "x86_64") {
            let kernel = entry(&list, VM_BACKEND);
            assert!(
                kernel.available(),
                "the VM backend is not below kernel and admitted: {kernel:?}"
            );
        }
    }

    /// Das VM-Backend der Kernel-Stufe steht in der Liste (HUM-464): Stufe
    /// `kernel`, und seit HUM-449 verfügbar, wenn dem Rechner
    /// nichts fehlt, auch unter der Untergrenze `kernel`. Fehlt etwas, steht
    /// allein `SANDBOX_045` mit dem ersten Fehlenden da, kein `SANDBOX_048`;
    /// hier fehlt jedes Programm im leeren `PATH`.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn the_kernel_level_is_listed_available_when_nothing_is_missing() {
        let sandbox = SandboxRef {
            backend: SandboxBackendName::Qemu,
            min_isolation: MinIsolation::Kernel,
            ..SandboxRef::default()
        };
        let installed = list_backends_with(&sandbox, "auto", |_| None);
        let kernel = entry(&installed, VM_BACKEND);
        assert!(kernel.selected && kernel.available(), "{kernel:?}");
        assert_eq!(kernel.isolation, IsolationLevel::Kernel);

        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("empty-bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let list = list_backends(&sandbox, "auto", &paths_with(dir.path(), &bin));
        let kernel = entry(&list, VM_BACKEND);
        assert_eq!(codes(&kernel.diagnostics), ["SANDBOX_045"], "{kernel:?}");
        let missing = &kernel.diagnostics[0];
        // Ob es dagegen einen Befehl gibt, hängt an der Distribution
        // (`prerequisites`).
        assert!(
            missing.why.contains("Nothing was started"),
            "{}",
            missing.why
        );
    }

    /// Die Liste merkt sich eine Suche (HUM-502): Eine zweite Liste mit
    /// demselben Gedächtnis startet kein Programm, und ändert sich das
    /// Programm, sucht die nächste neu. Jedes Programm im `PATH` schreibt
    /// seinen Aufruf in eine Datei. Mutationsbeweis: ohne Gedächtnis (eine
    /// neue Suche je Liste) wächst die Datei schon bei der zweiten Liste;
    /// ohne den Abdruck der Dateien bleibt sie bei der dritten gleich.
    #[test]
    fn the_list_keeps_a_search_until_its_program_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let calls = dir.path().join("calls");
        humanitl_config::system_tool::stand_ins_in(&bin);
        let counting = |exit: u8| {
            crate::test_support::write_program(
                &bin.join(BWRAP_BACKEND),
                &format!(
                    "#!/bin/sh\necho \"$0 $@\" >> '{}'\nexit {exit}\n",
                    calls.display()
                ),
            );
        };
        counting(1);
        let paths = paths_with(dir.path(), &bin);
        let searches = BackendSearches::new();
        let count = || {
            std::fs::read_to_string(&calls)
                .unwrap_or_default()
                .lines()
                .count()
        };
        let list = || list_backends_within(&SandboxRef::default(), "auto", &paths, &searches, None);

        let first = list();
        let asked = count();
        assert!(asked > 0, "the search asked the program");
        assert_eq!(list(), first);
        assert_eq!(count(), asked, "the second list started a program");

        counting(2);
        let third = list();
        assert!(count() > asked, "a changed program is searched again");
        assert!(!entry(&third, BWRAP_BACKEND).available());
    }

    /// Ein Sandbox-Profil, das die Kernel-Stufe verlangt, macht das gewählte
    /// Backend des Systems unverfügbar (`SANDBOX_036`), wie der Start es
    /// ablehnte; das verlangte trägt den Befund nicht.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn a_profile_requiring_another_backend_is_named_in_the_entry() {
        let list = list_backends_with(&SandboxRef::default(), VM_BACKEND, |_| None);
        let system = entry(&list, crate::PLATFORM_BACKEND_NAME);
        assert!(system.selected && !system.available(), "{system:?}");
        assert_eq!(codes(&system.diagnostics), ["SANDBOX_036"]);
        assert!(entry(&list, VM_BACKEND).available());
        let auto = list_backends_with(&SandboxRef::default(), "auto", |_| None);
        assert!(entry(&auto, crate::PLATFORM_BACKEND_NAME).available());
    }

    /// Solange die entfallene Stufe gespeichert ist, ist kein Eintrag
    /// gewählt, und keiner springt für sie ein; die Liste selbst bleibt
    /// lesbar, damit jemand neu wählen kann (GitHub #297). Verlangt das
    /// Sandbox-Profil sie, startet nichts, und jeder Eintrag sagt es.
    #[test]
    fn a_saved_removed_level_selects_no_entry() {
        let saved = SandboxRef {
            backend: SandboxBackendName::Removed,
            ..SandboxRef::default()
        };
        let list = list_backends_with(&saved, "auto", |_| None);
        assert!(list.iter().all(|entry| !entry.selected), "{list:?}");
        assert!(entry(&list, crate::PLATFORM_BACKEND_NAME).available());
        assert!(
            !list
                .iter()
                .any(|entry| entry.name == crate::REMOVED_BACKEND)
        );

        let required = list_backends_with(&SandboxRef::default(), crate::REMOVED_BACKEND, |_| None);
        for entry in &required {
            assert_eq!(codes(&entry.diagnostics), ["SANDBOX_057"], "{entry:?}");
        }
    }
}
