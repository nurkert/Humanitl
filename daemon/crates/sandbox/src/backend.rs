//! Das Backend, das Daemon und Kommandozeile halten (HUM-428), und wie es
//! gewählt wird (HUM-431).
//!
//! [`Backend`] ist ein Enum über die Backends dieses Builds und reicht jede
//! Methode des Ports [`SandboxBackend`] an das gewählte weiter. Gewählt wird
//! zur Laufzeit, über den Namen aus `sandbox.backend` ([`Backend::detect`]);
//! bis HUM-428 stand an seiner Stelle ein Typ-Alias, der je Build genau ein
//! Backend kannte.
//!
//! Ein Enum und keine `dyn SandboxBackend`-Box: Die Optionen eines Starts
//! tragen einen [`crate::OutputSink`], der Daemon hält das Backend der
//! laufenden Sandbox als Kopie, und ein neues Backend ist eine neue Variante
//! mit ihrem Zweig in jeder Weiterleitung, die der Compiler einfordert.
//!
//! # Die Wahl (HUM-431)
//!
//! [`choose_backend`] entscheidet vor jedem Start und jeder Vorschau, ohne das
//! System zu fragen, in dieser Reihenfolge:
//!
//! 1. Die entfallene Stufe mit Podman, gewählt oder vom Profil verlangt:
//!    `SANDBOX_057` ([`crate::removed_level`], GitHub #297).
//! 2. `auto` wird das Backend des Systems ([`crate::PLATFORM_BACKEND_NAME`]).
//! 3. Nennt das Sandbox-Profil ein anderes Backend: `SANDBOX_036`. Das Profil
//!    ist eine Anforderung, keine zweite Wahl (ADR-0011).
//! 4. Liegt die Stufe unter `sandbox.min_isolation`: `SANDBOX_035`.
//! 5. Steht die Stufe nicht in [`ADMITTED_BACKENDS`]: `SANDBOX_048`.
//!
//! Erst danach fragt [`Backend::detect`] das System; ein Backend, das dieser
//! Build nicht hat, ist `SANDBOX_034`. Keiner der Schritte fällt auf ein
//! anderes Backend zurück.

use std::path::Path;

use humanitl_config::{Paths, SandboxBackendName, SandboxRef};
use humanitl_core::diagnostics::codes::{
    CONFIG_003, SANDBOX_034, SANDBOX_035, SANDBOX_036, SANDBOX_048,
};
use humanitl_core::{Diagnostic, FixAction, Severity};

use crate::bwrap::BwrapBackend;
use crate::handle::SandboxHandle;
use crate::launcher::{
    CheckResult, IsolationLevel, LaunchPlan, PlanPreview, PlanRequest, SandboxBackend,
};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use crate::qemu::{self as vm, VmBackend};
use crate::removed_level::{self, REMOVED_BACKEND};

#[cfg(target_os = "macos")]
use crate::seatbelt::SeatbeltBackend;
/// Kernel und Module der Tests für die Kernel-Stufe (HUM-445).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[cfg(any(test, feature = "unadmitted-backends"))]
pub use vm::with_test_guest_kernel;

/// Der Name von bwrap in `sandbox.backend`.
pub const BWRAP_BACKEND: &str = "bwrap";

/// Der Name von Seatbelt in `sandbox.backend`, nur unter macOS ein Backend.
pub const SEATBELT_BACKEND: &str = "seatbelt";

/// Der Name des VM-Backends der Kernel-Stufe in `sandbox.backend` (HUM-464,
/// ADR-0021), nur unter Linux auf x86-64. Den Adapter gibt es seit HUM-444;
/// zugelassen ist er seit HUM-449.
pub const VM_BACKEND: &str = "qemu";

/// Die Stufen, die ein Mensch wählen kann (HUM-431).
///
/// Ein Backend kommt erst auf diese Liste, wenn seine Einhänge-Prüfung
/// gelandet und die Escape-Suite gegen es in der CI grün ist (Tor in
/// `backlog/sprint-7.md`): das VM-Backend der Kernel-Stufe ([`VM_BACKEND`])
/// mit HUM-449. Eines, das nicht hier steht, lehnt jeder Start mit
/// `SANDBOX_048` ab. `auto` löst nie auf das VM-Backend auf: Es startet nur,
/// wer es wählt.
pub const ADMITTED_BACKENDS: &[&str] = &[BWRAP_BACKEND, VM_BACKEND, SEATBELT_BACKEND];

/// Ruft `$call` auf dem gewählten Backend auf, ein Zweig je Variante.
macro_rules! dispatch {
    ($self:ident, $backend:ident => $call:expr) => {
        match $self {
            Backend::Bwrap($backend) => $call,
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            Backend::Vm($backend) => $call,
            #[cfg(target_os = "macos")]
            Backend::Seatbelt($backend) => $call,
        }
    };
}

/// Ein Sandbox-Backend dieses Builds, zur Laufzeit gewählt.
#[derive(Debug, Clone)]
pub enum Backend {
    /// bubblewrap, unter Linux.
    Bwrap(BwrapBackend),
    /// Das VM-Backend der Kernel-Stufe (HUM-444), nur unter Linux auf x86-64,
    /// zugelassen seit HUM-449. Bauen lässt es sich nur über
    /// [`Backend::detect`], das jede Voraussetzung prüft; einen Rückfall ohne
    /// diese Prüfung gibt es nicht, denn schon die Vorschau braucht die
    /// gefundenen Pfade (Module des Gastkernels).
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    Vm(Box<VmBackend>),
    /// Seatbelt mit `sandbox-exec`, unter macOS (HUM-323).
    #[cfg(target_os = "macos")]
    Seatbelt(SeatbeltBackend),
}

/// Was [`choose_backend`] entschieden hat: das Backend, seine Stufe und die
/// Isolation, die es bietet. Noch nichts davon ist auf dem System geprüft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendChoice {
    /// Der Name des Backends, `auto` schon aufgelöst.
    pub name: &'static str,
    /// Die Isolation, die es bietet.
    pub isolation: IsolationLevel,
}

/// Wählt das Backend einer Sitzung aus der Konfiguration und dem
/// Sandbox-Profil (HUM-431), ohne das System zu fragen.
///
/// `sandbox` ist die aufgelöste Gruppe `sandbox` (Backend und Untergrenze),
/// `profile_backend` das Feld `[sandbox] backend` des
/// Sandbox-Profils. Die Reihenfolge der Prüfungen steht in der
/// Modulbeschreibung.
///
/// # Errors
///
/// `SANDBOX_057`, wenn Konfiguration oder Profil die entfallene Stufe mit
/// Podman nennen, `SANDBOX_036`, wenn das Profil ein anderes Backend verlangt,
/// `SANDBOX_035`, wenn die Stufe unter `sandbox.min_isolation` liegt,
/// `SANDBOX_048`, wenn sie nicht zugelassen ist, `CONFIG_003` für einen Namen
/// im Profil, den dieser Build nicht kennt.
pub fn choose_backend(
    sandbox: &SandboxRef,
    profile_backend: &str,
) -> Result<BackendChoice, Diagnostic> {
    let name = configured(sandbox)?;
    let choice = BackendChoice {
        name,
        isolation: isolation_of(name),
    };
    if let Some(required) = required_by_profile(profile_backend)?
        && required != name
    {
        return Err(profile_requires_another(required, name));
    }
    let floor = IsolationLevel::from(sandbox.min_isolation);
    if choice.isolation < floor {
        return Err(below_floor(&choice, floor));
    }
    admitted(name)?;
    Ok(choice)
}

impl Backend {
    /// Whether the sandbox has a loopback of its own on which the agent may
    /// bind (HUM-520): every Linux backend gives it one; under Seatbelt it
    /// shares the host's, and the profile admits only the
    /// session's two ports. A login callback is delivered inside the sandbox
    /// only where this holds.
    #[must_use]
    pub fn own_loopback(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            !matches!(self, Self::Seatbelt(_))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = self;
            true
        }
    }

    /// Sucht das Backend mit diesem Namen und prüft, ob es auf dieser
    /// Maschine läuft. [`crate::AUTO_BACKEND`] ist das Backend des Systems
    /// ([`crate::PLATFORM_BACKEND_NAME`]). Ein Backend, das nicht in
    /// [`ADMITTED_BACKENDS`] steht, startet hier nie.
    ///
    /// `sandbox` ist die aufgelöste Gruppe `sandbox`; das Backend liest
    /// daraus, was es betrifft (die Kernel-Stufe ihre eigene Gruppe, HUM-464).
    ///
    /// # Errors
    ///
    /// `SANDBOX_057` für die entfallene Stufe mit Podman, `SANDBOX_048` für
    /// eine Stufe, die nicht zugelassen ist, `SANDBOX_034` für ein Backend, das
    /// dieser Build oder dieses System nicht hat, die Befunde des Backends
    /// (`SANDBOX_001` bis `SANDBOX_003`, beim VM-Backend `SANDBOX_045`), oder `CONFIG_003` für einen Namen, den das Schema nicht
    /// kennt.
    pub fn detect(name: &str, paths: Paths, sandbox: &SandboxRef) -> Result<Self, Diagnostic> {
        let name = resolve(name)?;
        admitted(name)?;
        detect_in_build(name, paths, sandbox)
    }

    /// Wie [`Backend::detect`], aber ohne die Zulassung: nur für die
    /// Escape-Suite (`escape-launch`) und die Tests, die eine Stufe prüfen
    /// müssen, bevor sie zugelassen ist (HUM-431).
    ///
    /// Steht hinter dem Feature `unadmitted-backends` dieser Crate, das nur
    /// `escape-launch` (über `required-features`) und die Tests einschalten.
    /// `humanitld` und `humanitl` schalten es nie ein; im ausgelieferten Code
    /// gibt es diese Funktion deshalb gar nicht, nicht nur keinen Aufruf.
    ///
    /// # Errors
    ///
    /// Wie [`Backend::detect`], ohne `SANDBOX_048`.
    #[cfg(any(test, feature = "unadmitted-backends"))]
    pub fn detect_unadmitted(
        name: &str,
        paths: Paths,
        sandbox: &SandboxRef,
    ) -> Result<Self, Diagnostic> {
        detect_in_build(resolve(name)?, paths, sandbox)
    }

    /// Das Backend mit diesem Namen ohne Prüfung des Systems: der Rückfall,
    /// wenn [`Backend::detect`] scheitert und trotzdem ein Plan gezeigt
    /// werden soll. Ob das Programm da ist und läuft, sagt dann erst der
    /// Start, mit dem Befund des Backends. Die Zulassung gilt auch hier. Das
    /// VM-Backend hat keinen solchen Rückfall und wird hier gesucht wie mit
    /// [`Backend::detect`].
    ///
    /// # Errors
    ///
    /// `SANDBOX_057`, `SANDBOX_048`, `SANDBOX_034` oder `CONFIG_003` wie
    /// [`Backend::detect`], unter dem VM-Backend dazu `SANDBOX_045`.
    pub fn fallback(name: &str, paths: Paths, sandbox: &SandboxRef) -> Result<Self, Diagnostic> {
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        let _ = sandbox;
        let name = resolve(name)?;
        admitted(name)?;
        match name {
            BWRAP_BACKEND => Ok(Self::Bwrap(BwrapBackend::fallback(paths))),
            #[cfg(target_os = "macos")]
            SEATBELT_BACKEND => Ok(Self::Seatbelt(SeatbeltBackend::fallback(paths))),
            // Das VM-Backend plant schon die Vorschau gegen die gefundenen
            // Voraussetzungen; ohne sie bleibt ihr Befund (`SANDBOX_045`)
            // stehen, nie ein `SANDBOX_034`, das dem Build die Stufe abspräche.
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            VM_BACKEND => detect_in_build(name, paths, sandbox),
            other => Err(not_in_build(other)),
        }
    }

    /// Der Rückfall mit dem Befund, an dem [`Backend::detect`] scheiterte. Er
    /// steht, wo eine Antwort von der Fassung des Programms abhinge.
    #[must_use]
    pub fn because(self, found: &Diagnostic) -> Self {
        match self {
            Self::Bwrap(backend) => Self::Bwrap(backend.because(found)),
            #[cfg(any(target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
            other => other,
        }
    }

    /// Das Programm, das startet: `bwrap`, `sandbox-exec` oder die Maschine.
    #[must_use]
    pub fn program(&self) -> &Path {
        dispatch!(self, backend => backend.program())
    }

    /// Die Fassung des Programms als Text, leer, wo das Backend keine eigene
    /// hat; der Schlüssel des Zwischenspeichers im Doctor (HUM-436).
    #[must_use]
    pub fn tool_version(&self) -> String {
        dispatch!(self, backend => backend.tool_version())
    }

    /// Die Pfade, gegen die das Backend plant.
    #[must_use]
    pub const fn paths(&self) -> &Paths {
        match self {
            Self::Bwrap(backend) => backend.paths(),
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            Self::Vm(backend) => backend.paths(),
            #[cfg(target_os = "macos")]
            Self::Seatbelt(backend) => backend.paths(),
        }
    }
}

impl From<BwrapBackend> for Backend {
    fn from(backend: BwrapBackend) -> Self {
        Self::Bwrap(backend)
    }
}

#[cfg(target_os = "macos")]
impl From<SeatbeltBackend> for Backend {
    fn from(backend: SeatbeltBackend) -> Self {
        Self::Seatbelt(backend)
    }
}

impl SandboxBackend for Backend {
    fn name(&self) -> &'static str {
        dispatch!(self, backend => backend.name())
    }

    fn isolation(&self) -> IsolationLevel {
        dispatch!(self, backend => backend.isolation())
    }

    fn disposable_support(&self, request: &PlanRequest<'_>) -> Result<(), Diagnostic> {
        dispatch!(self, backend => backend.disposable_support(request))
    }

    fn preview(&self, request: &PlanRequest<'_>) -> PlanPreview {
        dispatch!(self, backend => backend.preview(request))
    }

    fn plan(&self, request: &PlanRequest<'_>) -> Result<LaunchPlan, Diagnostic> {
        dispatch!(self, backend => backend.plan(request))
    }

    fn launch(&self, plan: &LaunchPlan) -> Result<SandboxHandle, Diagnostic> {
        dispatch!(self, backend => backend.launch(plan))
    }

    fn isolation_check(&self, handle: &SandboxHandle) -> Vec<CheckResult> {
        dispatch!(self, backend => backend.isolation_check(handle))
    }
}

/// Der Name eines Werts von `sandbox.backend`, wie ihn `config.toml`, das
/// Sandbox-Profil und die Leitung schreiben (HUM-431). Er steht hier und nicht
/// in der Konfigurations-Crate, damit der Name eines Adapters außerhalb des
/// Sandbox-Adapters nur im Schema vorkommt (HUM-145).
#[must_use]
pub const fn backend_name(name: SandboxBackendName) -> &'static str {
    match name {
        SandboxBackendName::Auto => crate::AUTO_BACKEND,
        SandboxBackendName::Bubblewrap => BWRAP_BACKEND,
        SandboxBackendName::Seatbelt => SEATBELT_BACKEND,
        SandboxBackendName::Qemu => VM_BACKEND,
        SandboxBackendName::Removed => REMOVED_BACKEND,
    }
}

/// Der Name des Backends, mit [`crate::AUTO_BACKEND`] aufgelöst. Jeder Name
/// des Schemas ist bekannt, auch einer, den dieser Build nicht starten kann;
/// das sagt erst [`detect_in_build`] mit `SANDBOX_034`. Die entfallene Stufe
/// mit Podman löst auf nichts auf (`SANDBOX_057`).
pub(crate) fn resolve(name: &str) -> Result<&'static str, Diagnostic> {
    match name {
        crate::AUTO_BACKEND => Ok(crate::PLATFORM_BACKEND_NAME),
        BWRAP_BACKEND => Ok(BWRAP_BACKEND),
        SEATBELT_BACKEND => Ok(SEATBELT_BACKEND),
        VM_BACKEND => Ok(VM_BACKEND),
        REMOVED_BACKEND => Err(removed_level::chosen(&SandboxRef::default())),
        other => Err(unknown(other)),
    }
}

/// Das Backend, das die Gruppe `sandbox` wählt, mit [`crate::AUTO_BACKEND`]
/// aufgelöst. Für die entfallene Stufe nennt der Befund einen Ersatz, der die
/// Untergrenze dieser Gruppe erfüllt.
fn configured(sandbox: &SandboxRef) -> Result<&'static str, Diagnostic> {
    if sandbox.backend == SandboxBackendName::Removed {
        return Err(removed_level::chosen(sandbox));
    }
    resolve(backend_name(sandbox.backend))
}

/// Sucht ein aufgelöstes Backend auf diesem System, ohne Zulassung.
pub(crate) fn detect_in_build(
    name: &'static str,
    paths: Paths,
    sandbox: &SandboxRef,
) -> Result<Backend, Diagnostic> {
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = sandbox;
    match name {
        BWRAP_BACKEND => BwrapBackend::detect(paths).map(Backend::Bwrap),
        // Fehlt eine Voraussetzung, startet nichts, und kein anderes Backend
        // springt ein (HUM-444).
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        VM_BACKEND => vm::detect(paths, sandbox).map(|vm| Backend::Vm(Box::new(vm))),
        #[cfg(target_os = "macos")]
        SEATBELT_BACKEND => SeatbeltBackend::detect(paths).map(Backend::Seatbelt),
        other => Err(not_in_build(other)),
    }
}

/// Die Dateien, von denen die Suche eines Backends abhängt (HUM-502): Ändert
/// sich eine davon, gilt ein gemerktes Ergebnis nicht mehr
/// ([`crate::backend_search`]). Welche das sind, weiß der Adapter; für ein
/// Backend, das dieser Build nicht hat, keine.
pub(crate) fn search_files(
    name: &'static str,
    sandbox: &SandboxRef,
    paths: &Paths,
) -> Vec<std::path::PathBuf> {
    if name == BWRAP_BACKEND {
        return crate::backend_search::path_candidates(paths.env(), BWRAP_BACKEND);
    }
    #[cfg(target_os = "macos")]
    if name == SEATBELT_BACKEND {
        return vec![std::path::PathBuf::from(crate::seatbelt::SANDBOX_EXEC)];
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if let Some(files) = vm::search_files(name, paths, sandbox) {
        return files;
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = sandbox;
    Vec::new()
}

/// `CONFIG_003`, wenn die gesetzten Ressourcen der Gruppe dieses Backends
/// über `host` liegen (HUM-501, HUM-502): dieselbe Ablehnung, mit der der
/// Plan eines Starts sie ablehnte, für die Liste der Backends. Für ein
/// Backend ohne solche Werte keine.
pub(crate) fn beyond_host(
    name: &'static str,
    sandbox: &SandboxRef,
    host: humanitl_config::HostResources,
) -> Option<Diagnostic> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return vm::beyond_host(name, sandbox, host);
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    {
        let _ = (name, sandbox, host);
        None
    }
}

/// Was eine frühere Sitzung dieses Daemons außerhalb seiner Prozesse liegen
/// ließ: unter Linux auf x86-64 die Laufzeitverzeichnisse und Units der
/// Kernel-Stufe (HUM-444). Container der entfallenen Stufe mit Podman sucht
/// niemand mehr (GitHub #297); den Befehl dafür nennen die Hinweise zum
/// Upgrade in `CHANGELOG.md`.
///
/// Zwei Schritte, damit nichts weggeräumt wird, was nach dem Start des
/// Daemons entstand: [`LeftSandboxes::find`] nimmt die Bestandsaufnahme
/// synchron und begrenzt, bevor der Daemon einen Start annimmt;
/// [`LeftSandboxes::remove`] entfernt danach genau diese, gern nebenher.
#[derive(Debug, Default)]
pub struct LeftSandboxes {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    vm: vm::Leftovers,
}

impl LeftSandboxes {
    /// Die Bestandsaufnahme; leer, wo es die Kernel-Stufe nicht gibt.
    #[must_use]
    pub fn find(paths: &Paths) -> Self {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            Self {
                vm: vm::find_leftovers(paths),
            }
        }
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        {
            let _ = paths;
            Self::default()
        }
    }

    /// Entfernt, was [`LeftSandboxes::find`] fand. Je Fund ein `SANDBOX_041`
    /// als Warnung, entfernt oder nicht entfernbar, und eines, wenn die
    /// Bestandsaufnahme selbst scheiterte.
    #[must_use]
    pub fn remove(self) -> Vec<Diagnostic> {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            self.vm.remove()
        }
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        {
            Vec::new()
        }
    }
}

/// Nach dem Entfernen des Laufzeitverzeichnisses einer Sitzung (HUM-492):
/// Unter der Kernel-Stufe geht mit der letzten Sitzung dieses Prozesses das
/// Verzeichnis seiner Instanz unter dem Laufzeitverzeichnis des Nutzers.
/// Für jedes andere Verzeichnis ändert es nichts.
pub(crate) fn session_dir_removed(dir: &std::path::Path) {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    vm::session_dir_removed(dir);
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let _ = dir;
}

/// Gibt am Ende des Daemons frei, was er für Sitzungen der Kernel-Stufe
/// unter dem Laufzeitverzeichnis des Nutzers belegt, und entfernt das
/// Verzeichnis seiner Instanz, wenn keine Sitzung mehr darin liegt (HUM-492).
/// Was dann noch liegt, räumt der nächste Start ([`LeftSandboxes`]). Unter
/// macOS und ohne Kernel-Stufe tut es nichts.
pub fn release_runtime_dirs() {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    vm::release_instances();
}

/// Die Voraussetzungen eines Backends, die sich ohne einen Start seines
/// Programms prüfen lassen, als Zeilen des Doctors (HUM-436); leer für ein
/// Backend, dessen Suche nichts davon kennt. Je Zeile die Kennung und was
/// der Adapter darüber weiß ([`crate::doctor::StaticLine`]).
pub(crate) fn static_checks(
    name: &str,
    paths: &Paths,
    sandbox: &SandboxRef,
) -> Vec<(crate::doctor::BackendCheckId, crate::doctor::StaticLine)> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if name == VM_BACKEND {
        return vm::static_lines(paths, sandbox);
    }
    let _ = (name, paths, sandbox);
    Vec::new()
}

/// Die Isolation einer Stufe, ohne sie zu bauen. Muss mit
/// [`SandboxBackend::isolation`] des gebauten Backends übereinstimmen; der
/// Test `the_isolation_of_a_name_is_that_of_its_backend` hält beides gleich.
#[must_use]
pub fn isolation_of(name: &str) -> IsolationLevel {
    match name {
        SEATBELT_BACKEND => IsolationLevel::Policy,
        VM_BACKEND => IsolationLevel::Kernel,
        _ => IsolationLevel::Namespaces,
    }
}

/// Das Backend, das ein Sandbox-Profil verlangt, oder keins.
///
/// `auto` verlangt keins. `bwrap` ist dort, wo das System ein anderes
/// Backend hat (macOS), der Wert älterer Profile von vor HUM-376 und bleibt
/// gültig, ohne etwas zu verlangen; dort, wo es bwrap gibt, ist es eine
/// Anforderung wie jede andere.
pub(crate) fn required_by_profile(
    profile_backend: &str,
) -> Result<Option<&'static str>, Diagnostic> {
    if profile_backend == crate::AUTO_BACKEND {
        return Ok(None);
    }
    if profile_backend == REMOVED_BACKEND {
        return Err(removed_level::required_by_the_profile());
    }
    let required = resolve(profile_backend)?;
    if required == BWRAP_BACKEND && crate::PLATFORM_BACKEND_NAME != BWRAP_BACKEND {
        return Ok(None);
    }
    Ok(Some(required))
}

/// `SANDBOX_048`, wenn die Stufe nicht in [`ADMITTED_BACKENDS`] steht.
pub(crate) fn admitted(name: &'static str) -> Result<(), Diagnostic> {
    let admitted = admitted_backends();
    if admitted.contains(&name) {
        return Ok(());
    }
    Err(Diagnostic::builder(SANDBOX_048, Severity::Blocking)
        .why(format!(
            "sandbox.backend = {name:?} is not admitted yet: a backend becomes selectable only \
             after its mount check and the escape suite against it are green in CI. Admitted \
             are: {}",
            admitted.join(", ")
        ))
        .fix(FixAction::ChangeSetting {
            key: "sandbox.backend".to_owned(),
            value: crate::AUTO_BACKEND.to_owned(),
        })
        .build())
}

/// [`ADMITTED_BACKENDS`]. Die Unit-Tests dieser Crate setzen je Faden eine
/// kürzere Liste ein (`test_support::with_admitted`, HUM-493): Seit HUM-449 ist
/// jede Stufe dieses Builds zugelassen, und der Weg der Ablehnung bliebe sonst
/// bis zum nächsten Backend ungeprüft.
fn admitted_backends() -> &'static [&'static str] {
    #[cfg(test)]
    {
        if let Some(admitted) = crate::test_support::admitted_override() {
            return admitted;
        }
    }
    ADMITTED_BACKENDS
}

/// `SANDBOX_034`: ein Name des Schemas, den dieser Build oder dieses System
/// nicht starten kann. Nie ein stiller Rückfall auf ein anderes Backend.
fn not_in_build(name: &str) -> Diagnostic {
    Diagnostic::builder(SANDBOX_034, Severity::Blocking)
        .why(format!(
            "sandbox.backend = {name:?} is not available in this build on this system; the \
             backend of this system is \"{}\", and the start does not switch to it on its own",
            crate::PLATFORM_BACKEND_NAME
        ))
        .fix(FixAction::ChangeSetting {
            key: "sandbox.backend".to_owned(),
            value: crate::AUTO_BACKEND.to_owned(),
        })
        .build()
}

/// `SANDBOX_035`: Die Stufe liegt unter der Untergrenze. Ohne Knopf: Die
/// Untergrenze zu senken entscheidet der Mensch in der Ebene, die sie gesetzt
/// hat, und die Antwort darf ihm diese Entscheidung nicht abnehmen.
pub(crate) fn below_floor(choice: &BackendChoice, floor: IsolationLevel) -> Diagnostic {
    Diagnostic::builder(SANDBOX_035, Severity::Blocking)
        .why(format!(
            "sandbox.backend chose {} with the isolation level {}, and sandbox.min_isolation \
             asks for at least {}; the floor is the strictest value of all layers, and the start \
             does not pick another backend on its own",
            choice.name,
            choice.isolation.as_str(),
            floor.as_str()
        ))
        .fix(FixAction::CopyCommand(
            "humanitl config get --origin sandbox.min_isolation".to_owned(),
        ))
        .build()
}

/// `SANDBOX_036`: Das Sandbox-Profil verlangt ein anderes Backend.
pub(crate) fn profile_requires_another(required: &'static str, chosen: &'static str) -> Diagnostic {
    let builder = Diagnostic::builder(SANDBOX_036, Severity::Blocking).why(format!(
        "the sandbox profile requires the backend {required:?}, and sandbox.backend chose \
         {chosen:?}; the profile states a requirement, not a second choice, so neither \
         overrides the other"
    ));
    // Ein Knopf nur zu einem Backend, das zugelassen ist: Sonst führte er
    // geradewegs in `SANDBOX_048`.
    let builder = if admitted(required).is_ok() {
        builder.fix(FixAction::ChangeSetting {
            key: "sandbox.backend".to_owned(),
            value: required.to_owned(),
        })
    } else {
        builder
    };
    builder.build()
}

/// `CONFIG_003`: ein Name, den das Schema nicht kennt. Nie ein stiller
/// Rückfall auf ein anderes Backend.
fn unknown(name: &str) -> Diagnostic {
    Diagnostic::builder(CONFIG_003, Severity::Blocking)
        .why(format!(
            "sandbox.backend = {name:?}, the known names are \"{}\", \"{BWRAP_BACKEND}\", \
             \"{SEATBELT_BACKEND}\" and \"{VM_BACKEND}\"",
            crate::AUTO_BACKEND
        ))
        .build()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_config::Env;

    use super::*;

    /// Die Wahl der Kernel-Stufe in `sandbox.backend`.
    const KERNEL: SandboxBackendName = SandboxBackendName::Qemu;

    /// Pfade, deren `PATH` auf einen leeren Ordner zeigt: Dort gibt es kein
    /// `bwrap`.
    fn without_bwrap(dir: &Path) -> Paths {
        Paths::new(Env::from_pairs([
            ("HOME", dir.to_string_lossy().into_owned()),
            ("PATH", dir.join("empty-bin").to_string_lossy().into_owned()),
        ]))
    }

    #[test]
    fn bwrap_by_name_on_a_system_without_bwrap_is_sandbox_001() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("empty-bin")).expect("empty bin");
        let err = Backend::detect(
            BWRAP_BACKEND,
            without_bwrap(dir.path()),
            &SandboxRef::default(),
        )
        .expect_err("no bwrap in PATH");
        assert_eq!(err.code.as_str(), "SANDBOX_001", "{}", err.why);
    }

    #[test]
    fn an_unknown_name_is_refused_and_never_falls_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        for name in ["docker", "", "BWRAP"] {
            let err = Backend::detect(name, without_bwrap(dir.path()), &SandboxRef::default())
                .expect_err("unknown");
            assert_eq!(err.code.as_str(), "CONFIG_003", "{name:?}: {}", err.why);
            let err = Backend::fallback(name, without_bwrap(dir.path()), &SandboxRef::default())
                .expect_err("unknown");
            assert_eq!(err.code.as_str(), "CONFIG_003", "{name:?}: {}", err.why);
        }
    }

    /// Die Vorschau von bwrap ist die Zeile der festen Vorschau-Nummern mit
    /// Programm, die Tabelle aus derselben Übersetzung, die Umgebung die der
    /// `--setenv`, und die Tür der Proxy-Socket als Datei (HUM-429). Ein
    /// Terminal und die Schicht einer Wegwerf-Sandbox kommen aus den
    /// Optionen, wie beim Start.
    #[test]
    fn the_bwrap_preview_is_the_translated_line_with_its_table() {
        use crate::bwrap_args::LaunchInputs;
        use crate::launcher::{DisposableLayer, Door, LaunchOptions, StdioMode};
        let dir = tempfile::tempdir().expect("tempdir");
        let backend = Backend::fallback(
            BWRAP_BACKEND,
            without_bwrap(dir.path()),
            &SandboxRef::default(),
        )
        .expect("bwrap");
        let profile = crate::SandboxProfile::parse(
            include_str!("../../../../profiles/sandbox/default.toml"),
            Path::new("default.toml"),
        )
        .expect("the bundled profile");
        let session = crate::SessionContext {
            session: humanitl_core::ids::SessionId::nil(),
            work_src: "/home/u/proj".into(),
            work_mode: humanitl_config::WorkMode::Rw,
            proxy_socket_src: "/run/user/1000/humanitl/proxy/proxy.sock".into(),
            ca_cert_src: "/home/u/.local/share/humanitl/ca/ca.crt".into(),
            ca_bundle_src: "/home/u/.local/share/humanitl/ca/ca-bundle.crt".into(),
            shim_src: "/usr/lib/humanitl/humanitl-shim".into(),
            session_env: Vec::new(),
            command: vec!["true".into()],
            files: Vec::new(),
            agent_depot: crate::agent::depot::DepotSession::default(),
            agent_program: None,
        };
        let overlay = crate::OverlayDirs {
            upper: "/run/user/1000/humanitl/disposable/LAYER/upper".into(),
            work: "/run/user/1000/humanitl/disposable/LAYER/work".into(),
        };
        for (stdio, disposable) in [
            (StdioMode::Inherit, None),
            (
                StdioMode::Pty { cols: 80, rows: 24 },
                Some(DisposableLayer::Overlay(overlay.clone())),
            ),
        ] {
            let terminal = stdio.pty_size().is_some();
            let options = LaunchOptions {
                stdio,
                disposable: disposable.clone(),
                ..LaunchOptions::default()
            };
            let preview = backend.preview(&PlanRequest::new(&profile, &session, &options));
            let inputs = LaunchInputs::preview_with_agent_files(
                session.files.iter().map(|file| file.dst.clone()),
            )
            .with_controlling_terminal(terminal)
            .with_overlay(disposable.map(|_| overlay.clone()));
            let line = profile.to_bwrap_line(&session, &inputs);
            assert_eq!(preview.argv[0], backend.program().as_os_str());
            assert_eq!(preview.argv[1..], line.args[..]);
            assert_eq!(preview.policy, line.policy);
            assert_eq!(preview.env, profile.effective_env(&session, Some(10)));
            assert!(preview.backend_env.is_empty() && preview.policy_text.is_none());
            for (key, index) in &preview.argv_env {
                assert_eq!(preview.argv[index - 1].to_string_lossy(), key.as_str());
            }
            assert_eq!(
                preview.door,
                Door::SocketFile {
                    host: session.proxy_socket_src.clone(),
                    sandbox: profile.network.proxy_socket_dst.clone(),
                }
            );
            assert_eq!(
                preview.door.describe(),
                "socket_file /run/humanitl/proxy.sock"
            );
            assert!(preview.limits.is_empty());
        }
    }

    /// Zurückgehalten wird nur, wo das Backend einen Wert in der Zeile
    /// nennt, und nur, was der Aufrufer nicht zeigen darf.
    #[test]
    fn withholding_replaces_exactly_the_values_the_caller_hides() {
        use crate::launcher::{Door, PlanPreview, ResourceLimits};
        let mut preview = PlanPreview {
            argv: [
                "bwrap", "--setenv", "A", "1", "--setenv", "B", "2", "--", "B",
            ]
            .into_iter()
            .map(std::ffi::OsString::from)
            .collect(),
            policy: Vec::new(),
            env: vec![("A".into(), "1".into()), ("B".into(), "2".into())],
            backend_env: Vec::new(),
            argv_env: vec![("A".into(), 3), ("B".into(), 6)],
            policy_text: None,
            door: Door::VsockPort {
                host: "/run/x.sock".into(),
                port: 1024,
            },
            limits: ResourceLimits::default(),
        };
        preview.withhold(|key| key == "A", "<withheld>");
        let argv: Vec<String> = preview
            .argv
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            argv,
            [
                "bwrap",
                "--setenv",
                "A",
                "1",
                "--setenv",
                "B",
                "<withheld>",
                "--",
                "B"
            ]
        );
        assert_eq!(preview.door.describe(), "vsock_port vsock:1024");
        assert_eq!(preview.door.kind(), "vsock_port");
    }

    #[test]
    fn auto_is_the_backend_of_this_system() {
        let dir = tempfile::tempdir().expect("tempdir");
        let auto = Backend::fallback(
            crate::AUTO_BACKEND,
            without_bwrap(dir.path()),
            &SandboxRef::default(),
        )
        .expect("auto is known");
        assert_eq!(auto.name(), crate::PLATFORM_BACKEND_NAME);
        let bwrap = Backend::fallback(
            BWRAP_BACKEND,
            without_bwrap(dir.path()),
            &SandboxRef::default(),
        )
        .expect("bwrap");
        assert_eq!(bwrap.name(), BWRAP_BACKEND);
        assert_eq!(bwrap.isolation(), IsolationLevel::Namespaces);
        assert_eq!(bwrap.program(), Path::new("bwrap"));
    }

    /// Die Gruppe `sandbox` mit Backend und Untergrenze.
    fn sandbox(
        backend: humanitl_config::SandboxBackendName,
        floor: humanitl_config::MinIsolation,
    ) -> SandboxRef {
        SandboxRef {
            backend,
            min_isolation: floor,
            ..SandboxRef::default()
        }
    }

    fn code_of(result: Result<BackendChoice, Diagnostic>) -> String {
        match result {
            Ok(choice) => panic!("{} was expected to be refused", choice.name),
            Err(diagnostic) => diagnostic.code.as_str().to_owned(),
        }
    }

    /// Die Zulassung seit HUM-449: bwrap, Seatbelt und das VM-Backend der Kernel-Stufe. Mit
    /// `sandbox.min_isolation = "kernel"` und dem VM-Backend besteht die
    /// Wahl, ohne Untergrenze ebenso; `auto` löst trotzdem nie auf das
    /// VM-Backend auf, auch nicht unter der Untergrenze `kernel`.
    #[test]
    fn the_platform_backends_and_the_kernel_level_are_admitted() {
        use humanitl_config::MinIsolation::{Kernel, Namespaces, Policy};
        use humanitl_config::SandboxBackendName::Auto;
        assert_eq!(
            ADMITTED_BACKENDS,
            [BWRAP_BACKEND, VM_BACKEND, SEATBELT_BACKEND]
        );
        for floor in [Policy, Namespaces, Kernel] {
            let chosen = choose_backend(&sandbox(KERNEL, floor), "auto")
                .unwrap_or_else(|err| panic!("{floor:?}: {}: {}", err.code, err.why));
            assert_eq!(chosen.name, VM_BACKEND);
            assert_eq!(chosen.isolation, IsolationLevel::Kernel);
            // Ein Profil, das das VM-Backend verlangt, verlangt nichts anderes.
            choose_backend(&sandbox(KERNEL, floor), VM_BACKEND).expect("the profile agrees");
        }
        // `auto` bleibt das Backend des Systems, nie die Kernel-Stufe; unter
        // macOS liegt Seatbelt schon unter `namespaces`.
        let floors: &[_] = if cfg!(target_os = "macos") {
            &[Policy]
        } else {
            &[Policy, Namespaces]
        };
        for &floor in floors {
            let auto = choose_backend(&sandbox(Auto, floor), "auto").expect("auto");
            assert_eq!(auto.name, crate::PLATFORM_BACKEND_NAME, "{floor:?}");
            assert_ne!(auto.name, VM_BACKEND);
        }
        let err = choose_backend(&sandbox(Auto, Kernel), "auto").expect_err("auto is below");
        assert_eq!(err.code.as_str(), "SANDBOX_035", "{}", err.why);
    }

    /// Das VM-Backend der Kernel-Stufe kommt seit HUM-449 auf jedem Weg in den
    /// Start an der Zulassung vorbei, auch unter der Untergrenze `kernel`.
    /// Fehlt eine Voraussetzung, scheitert es an ihr (`SANDBOX_045`), nie an
    /// der Zulassung (`SANDBOX_048`) und nie mit einem anderen Backend; hier
    /// steht kein Programm im leeren `PATH`, und gestartet wird nichts. Ohne Linux auf x86-64 hat der Build die Stufe
    /// nicht (`SANDBOX_034`).
    #[test]
    fn the_kernel_level_passes_admission_and_fails_only_at_its_prerequisites() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = without_bwrap(dir.path());
        let kernel = SandboxRef {
            backend: KERNEL,
            min_isolation: humanitl_config::MinIsolation::Kernel,
            ..SandboxRef::default()
        };
        let expected = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            "SANDBOX_045"
        } else {
            "SANDBOX_034"
        };
        for refused in [
            Backend::detect(VM_BACKEND, paths.clone(), &kernel).map(drop),
            Backend::fallback(VM_BACKEND, paths, &kernel).map(drop),
        ] {
            let err = refused.expect_err("a prerequisite is missing");
            assert_eq!(err.code.as_str(), expected, "{}", err.why);
            // Ob es gegen eine fehlende Voraussetzung einen Befehl gibt, hängt
            // an der Distribution (GitHub #321).
            assert!(err.fix.is_some() || expected == "SANDBOX_045", "{err:?}");
        }
    }

    /// Die entfallene Stufe startet auf keinem Weg (GitHub #297): weder über
    /// die Wahl, mit jeder Untergrenze, noch über den Namen, noch über ein
    /// Sandbox-Profil. Nie steht am Ende ein anderes Backend.
    ///
    /// Mutationsbeweis: Löst `resolve` den Namen auf bwrap auf und entfällt
    /// der Zweig in `configured`, besteht die Wahl.
    #[test]
    fn the_removed_level_is_refused_on_every_path_and_never_replaced() {
        use humanitl_config::MinIsolation;
        use humanitl_config::SandboxBackendName::{Auto, Removed};
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = without_bwrap(dir.path());
        let mut refusals = Vec::new();
        for floor in MinIsolation::ALL {
            // Vor Profil und Untergrenze: Der Text nennt den Grund, nicht
            // eine Folge davon.
            for profile in ["auto", "bwrap", VM_BACKEND] {
                refusals.push(choose_backend(&sandbox(Removed, floor), profile).expect_err("gone"));
            }
        }
        for other in [Auto, KERNEL] {
            refusals.push(
                choose_backend(&sandbox(other, MinIsolation::Policy), REMOVED_BACKEND)
                    .expect_err("the profile requires it"),
            );
        }
        let none = SandboxRef::default();
        refusals.push(Backend::detect(REMOVED_BACKEND, paths.clone(), &none).expect_err("gone"));
        refusals.push(Backend::fallback(REMOVED_BACKEND, paths, &none).expect_err("gone"));
        for err in refusals {
            assert_eq!(err.code.as_str(), "SANDBOX_057", "{}", err.why);
            // Wo es keinen eigenen Kern gibt, hat die Untergrenze `kernel`
            // keinen Ersatz zum Schreiben, nur einen Befehl zum Nachsehen.
            if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
                assert!(
                    matches!(err.fix, Some(FixAction::ChangeSetting { .. })),
                    "{err:?}"
                );
            } else {
                assert!(err.fix.is_some(), "{err:?}");
            }
        }
    }

    /// Podman zählte als `namespaces` (GitHub #297). Die Untergrenze behält
    /// ihre Strenge: `namespaces` erfüllt keine schwächere Stufe, `kernel`
    /// weiter nur das VM-Backend, und beides gilt auch, nachdem jemand den
    /// Vorschlag des Befunds übernommen hat.
    ///
    /// Mutationsbeweis: Mit `choice.isolation <= floor` oder ohne den
    /// Vergleich bestehen die abgelehnten Fälle.
    #[test]
    fn a_saved_floor_keeps_its_strictness_after_the_removal() {
        use humanitl_config::MinIsolation::{Kernel, Namespaces, Policy};
        use humanitl_config::SandboxBackendName::{Bubblewrap, Removed, Seatbelt};
        let met = |backend, floor| choose_backend(&sandbox(backend, floor), "auto").is_ok();
        assert!(met(Seatbelt, Policy) && !met(Seatbelt, Namespaces) && !met(Seatbelt, Kernel));
        assert!(met(Bubblewrap, Namespaces) && !met(Bubblewrap, Kernel));
        assert!(met(KERNEL, Namespaces) && met(KERNEL, Kernel));
        for floor in [Policy, Namespaces, Kernel] {
            assert!(!met(Removed, floor), "{floor:?}");
        }
        if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            for (floor, expected) in [
                (Policy, BWRAP_BACKEND),
                (Namespaces, BWRAP_BACKEND),
                (Kernel, VM_BACKEND),
            ] {
                let err = choose_backend(&sandbox(Removed, floor), "auto").expect_err("gone");
                assert_eq!(
                    err.fix,
                    Some(FixAction::ChangeSetting {
                        key: "sandbox.backend".to_owned(),
                        value: expected.to_owned(),
                    }),
                    "{floor:?}"
                );
            }
        }
    }

    /// `auto` löst auf das Backend des Systems auf und nie auf ein anderes:
    /// Liegt es unter der Untergrenze, lehnt die Wahl ab, statt zur
    /// Kernel-Stufe zu greifen. Die Untergrenze `kernel` erfüllt nur
    /// das VM-Backend (HUM-464).
    #[test]
    fn a_floor_above_the_backend_refuses_instead_of_choosing_another() {
        use humanitl_config::MinIsolation::{Kernel, Namespaces, Policy};
        use humanitl_config::SandboxBackendName::{Auto, Bubblewrap as Bwrap};
        assert_eq!(
            code_of(choose_backend(&sandbox(Bwrap, Kernel), "auto")),
            "SANDBOX_035"
        );
        assert_eq!(
            code_of(choose_backend(&sandbox(Auto, Kernel), "auto")),
            "SANDBOX_035"
        );
        // Das VM-Backend liegt nicht darunter und ist zugelassen (HUM-449).
        let kernel = choose_backend(&sandbox(KERNEL, Kernel), "auto").expect("met");
        assert_eq!(kernel.isolation, IsolationLevel::Kernel);
        // Die Untergrenze selbst und alles darunter geht.
        let platform = choose_backend(&sandbox(Auto, Policy), "auto").expect("default");
        assert_eq!(platform.name, crate::PLATFORM_BACKEND_NAME);
        if cfg!(not(target_os = "macos")) {
            let bwrap = choose_backend(&sandbox(Bwrap, Namespaces), "auto").expect("met");
            assert_eq!(bwrap.isolation, IsolationLevel::Namespaces);
            assert_eq!(bwrap.name, "bwrap");
        }
    }

    /// Das Sandbox-Profil verlangt, die Konfiguration wählt; widersprechen
    /// sie sich, startet nichts (`SANDBOX_036`).
    #[test]
    fn a_profile_that_requires_another_backend_refuses_the_start() {
        use humanitl_config::MinIsolation::Policy;
        use humanitl_config::SandboxBackendName::Auto;
        // Ein Profil, das bwrap verlangt, bei der Wahl des VM-Backends.
        if cfg!(not(target_os = "macos")) {
            let err = choose_backend(&sandbox(KERNEL, Policy), "bwrap").expect_err("requires");
            assert_eq!(err.code.as_str(), "SANDBOX_036", "{}", err.why);
            assert_eq!(
                err.fix,
                Some(FixAction::ChangeSetting {
                    key: "sandbox.backend".to_owned(),
                    value: "bwrap".to_owned(),
                })
            );
            choose_backend(&sandbox(Auto, Policy), "bwrap").expect("bwrap is auto here");
        }
        // Ein Profil, das das VM-Backend verlangt: mit Knopf zu ihm, denn es
        // ist seit HUM-449 zugelassen.
        let err = choose_backend(&sandbox(Auto, Policy), VM_BACKEND).expect_err("requires");
        assert_eq!(err.code.as_str(), "SANDBOX_036", "{}", err.why);
        assert_eq!(
            err.fix,
            Some(FixAction::ChangeSetting {
                key: "sandbox.backend".to_owned(),
                value: VM_BACKEND.to_owned(),
            })
        );
        let err = choose_backend(&sandbox(Auto, Policy), "docker").expect_err("unknown");
        assert_eq!(err.code.as_str(), "CONFIG_003", "{}", err.why);
    }

    /// Ein Name des Schemas, den dieser Build nicht hat, ist `SANDBOX_034`
    /// und nie das Backend des Systems.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn seatbelt_outside_macos_is_not_available_and_does_not_fall_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        for refused in [
            Backend::detect(
                SEATBELT_BACKEND,
                without_bwrap(dir.path()),
                &SandboxRef::default(),
            ),
            Backend::fallback(
                SEATBELT_BACKEND,
                without_bwrap(dir.path()),
                &SandboxRef::default(),
            ),
        ] {
            let err = refused.expect_err("no seatbelt here");
            assert_eq!(err.code.as_str(), "SANDBOX_034", "{}", err.why);
            assert!(err.fix.is_some());
        }
    }

    /// Die Stufe eines Namens ist die des gebauten Backends, und die
    /// Untergrenze der Konfiguration hat dieselben drei Namen.
    #[test]
    fn the_isolation_of_a_name_is_that_of_its_backend() {
        let dir = tempfile::tempdir().expect("tempdir");
        let built = Backend::fallback(
            crate::AUTO_BACKEND,
            without_bwrap(dir.path()),
            &SandboxRef::default(),
        )
        .expect("auto");
        assert_eq!(isolation_of(built.name()), built.isolation());
        assert_eq!(isolation_of(VM_BACKEND), IsolationLevel::Kernel);
        for floor in humanitl_config::MinIsolation::ALL {
            assert_eq!(IsolationLevel::from(floor).as_str(), floor.as_str());
        }
    }
}
