//! Sandbox-Backends, Profile und Isolations-Prüfungen.
//!
//! Siehe `docs/ARCHITECTURE.md` für die Schichtung und `backlog/CONVENTIONS.md`
//! Abschnitt 3.1 für die erlaubten Abhängigkeiten dieser Crate.
//!
//! Die Politik der Sandbox ist eine Datei, die man lesen kann (ADR-002): ein
//! Profil wird gelesen, geprüft und in die vollständige `bwrap`-Kommandozeile
//! übersetzt; die Zeile darunter ist ihre einzige Übersetzung, und was die
//! Oberfläche unter „Sandbox" zeigt, ist Argument für Argument das, was
//! startet.
//!
//! Aufbau:
//!
//! - [`profile`] die Typen des Profils, das Laden und die Mount-Allowlist
//!   (HUM-010)
//! - [`agent`] der Port [`AgentAdapter`] mit [`AgentContext`],
//!   [`SandboxFile`] und [`AdapterRegistry`]; the adapters are
//!   [`OpenCodeAdapter`] (HUM-037), [`PiAdapter`] (HUM-274),
//!   [`ClaudeCodeAdapter`] (HUM-514), [`CodexAdapter`] (HUM-515) and
//!   [`AntigravityAdapter`] (HUM-517)
//! - [`agent_exit`] woran sich ein Agent erkennen lässt, der nie gelaufen ist:
//!   die Zeile `EXEC fail` im Bericht des Shims, sonst Exit-Code `126`/`127`
//!   ohne ein Byte Ausgabe; Befund `AGENT_005`
//!   (HUM-137)
//! - [`bwrap_args`] die Übersetzung in die Argumentliste
//! - [`bridge_env`] der Vertrag zwischen Launcher und Shim: Umgebung,
//!   Bericht, Exit-Codes (HUM-011, HUM-012, HUM-013)
//! - [`launcher`] der Port [`SandboxBackend`] mit [`PlanRequest`],
//!   [`LaunchOptions`], [`LaunchPlan`], [`CheckResult`], [`IsolationCheck`]
//!   und [`IsolationLevel`]
//! - [`backend`] das Enum [`Backend`] über die Backends dieses Builds, das
//!   Daemon und Kommandozeile halten (HUM-428)
//! - [`bwrap`] das Backend [`BwrapBackend`]: findet `bwrap`, prüft, plant,
//!   startet mit leerer Umgebung
//! - [`handle`] die laufende Sandbox: [`SandboxHandle`] mit `wait`, `kill`
//!   und dem Bericht des Shims
//! - [`worktree`] der Blick des Hosts in `/work`: Schnappschuss, Diff,
//!   Symlink-Erkennung und das sichere Öffnen mit `openat2` (HUM-043)
//! - [`refusals`] was der Filter dem Agenten verweigert hat, gezählt und aus
//!   dem Bericht des Shims gelesen (HUM-138)
//! - [`summary`] was ein Sandbox-Lauf im Projekt hinterlassen hat, in der Form,
//!   die ein Mensch zu sehen bekommt (HUM-043)
//! - [`disposable`] die Wegwerf-Sandbox: das Projekt als untere Schicht eines
//!   Overlays, die obere im Arbeitsspeicher, Diff, Übernahme und Verwerfen
//!   (HUM-350)
//! - [`doctor`] die Vorbedingungen dieser Maschine, eine Zeile je Prüfung mit
//!   `ok`, `warn` oder `fail` und einem Befund (HUM-075)
//! - [`os_release`] welcher Paketverwalter auf dieser Maschine installiert,
//!   gelesen aus `/etc/os-release`; die eine Quelle des Befehls, den
//!   `SANDBOX_001` und `SANDBOX_002` zum Kopieren anbieten (HUM-044)
//!
//! Wer ein Profil startet und nicht nur anzeigt, lädt es mit
//! [`SandboxProfile::load_validated`] gegen eine [`MountPolicy`] aus
//! [`MountPolicy::from_paths`] und `humanitl_config::Paths`; nur so sind
//! `$XDG_RUNTIME_DIR`, `$XDG_CONFIG_HOME/humanitl` und
//! `$XDG_DATA_HOME/humanitl` auch außerhalb von `/run` und `$HOME`
//! geschützt. Dieselben `Paths` bekommt das Backend
//! ([`Backend::detect`]); [`SandboxBackend::plan`] prüft damit auch das
//! Projektverzeichnis und den Proxy-Socket.
//!
//! ```
//! use std::path::Path;
//! use humanitl_sandbox::{LaunchInputs, MountPolicy, SandboxProfile, SessionContext};
//! use humanitl_config::{Env, WorkMode};
//! use humanitl_core::ids::SessionId;
//!
//! let profile = SandboxProfile::parse(
//!     "version = 1\nname = \"demo\"\n",
//!     Path::new("<doc>"),
//! )?;
//! let policy = MountPolicy::from_env(&Env::from_pairs([("HOME", "/home/u")]));
//! profile.validate_with(&policy)?;
//! let ctx = SessionContext {
//!     session: SessionId::nil(),
//!     work_src: "/home/u/proj".into(),
//!     work_mode: WorkMode::Rw,
//!     proxy_socket_src: "/run/user/1000/humanitl/proxy/proxy.sock".into(),
//!     ca_cert_src: "/home/u/.local/share/humanitl/ca/ca.crt".into(),
//!     ca_bundle_src: "/home/u/.local/share/humanitl/ca/ca-bundle.crt".into(),
//!     shim_src: "/usr/lib/humanitl/humanitl-shim".into(),
//!     // Aus `humanitl_proxy::ca::env_kit(session)`; das Profil kennt die
//!     // Sitzung nicht.
//!     session_env: vec![("HUMANITL_SESSION".to_owned(), SessionId::nil().to_string())],
//!     command: vec!["opencode".into()],
//!     files: Vec::new(),
//!     agent_program: None,
//!     agent_depot: humanitl_sandbox::agent::depot::DepotSession::default(),
//! };
//!
//! // Die Vorschau: feste Deskriptornummern, alles unter /work als vorhanden.
//! let argv = profile.to_bwrap_args(&ctx, &LaunchInputs::preview());
//! assert_eq!(argv[0], "--unshare-user");
//! assert!(profile.argv_line(&ctx, &LaunchInputs::preview()).contains("--unshare-net"));
//! # Ok::<(), humanitl_core::Diagnostic>(())
//! ```
// `unsafe` ist verboten, außer in `inherit.rs`: Dort nimmt der Hook zwischen
// `fork` und `exec` `FD_CLOEXEC` von den Deskriptoren, die `bwrap` erben soll
// (HUM-263). Die Standardbibliothek hat dafür keinen sicheren Weg. Dazu
// `disposable/clone.rs` unter macOS: der Aufruf von `fclonefileat(2)`
// (HUM-374), den auch rustix nicht kennt.
#![deny(unsafe_code)]
#![deny(missing_docs)]

/// Werkzeug, das nur die Unit-Tests dieser Crate benutzen (HUM-134).
#[cfg(test)]
pub(crate) mod test_support;

/// Der Weg einer Stufe, die noch nicht zugelassen ist (HUM-493).
#[cfg(test)]
mod admission_tests;

pub mod agent;
pub mod agent_exit;
pub mod backend;
pub mod backend_list;
pub mod backend_search;
pub mod bridge_env;
pub mod bwrap;
pub mod bwrap_args;
mod bwrap_mounts;
pub mod trust_store;
// Das Format des Steuerkanals als Strom (HUM-443): dieselbe Datei wie im
// Shim, damit beide Enden nie auseinanderlaufen.
#[path = "../../../bin/humanitl-shim/src/frame.rs"]
pub mod control_frame;
pub mod disposable;
pub mod doctor;
#[cfg_attr(
    not(all(target_os = "linux", target_arch = "x86_64")),
    allow(dead_code, reason = "only the kernel level, Linux on x86-64, uses it")
)]
mod fd_handover;
pub mod handle;
mod inherit;
pub mod launcher;
mod mount_table;
pub mod os_release;
mod pinned;
mod platform;
pub mod profile;
// Die Kernel-Stufe gibt es nur unter Linux auf x86-64 (HUM-464, ADR-0021).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod qemu;
pub mod refusals;
pub mod removed_level;
pub mod seatbelt;
mod service_unit;
pub mod shell;
pub mod shim_fds;
pub mod summary;
#[cfg_attr(
    not(all(target_os = "linux", target_arch = "x86_64")),
    allow(dead_code, reason = "only the kernel level, Linux on x86-64, uses it")
)]
mod user_unit;
pub mod userns;
pub mod work_dir;
pub mod worktree;

pub use crate::agent::{
    AdapterRegistry, AgentAdapter, AgentCapabilities, AgentContext, AgentDescriptor, AgentKey,
    AntigravityAdapter, ClaudeCodeAdapter, CodexAdapter, Mount, OpenCodeAdapter, PiAdapter, Reach,
    SandboxFile, SandboxLookup, SandboxView, files_inside_work, find_in_path,
};
pub use crate::agent_exit::{FirstOutput, did_not_start};
/// Kernel und Module der Tests für die Kernel-Stufe (HUM-445).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[cfg(any(test, feature = "unadmitted-backends"))]
pub use crate::backend::with_test_guest_kernel;
pub use crate::backend::{
    ADMITTED_BACKENDS, BWRAP_BACKEND, Backend, BackendChoice, LeftSandboxes, SEATBELT_BACKEND,
    VM_BACKEND, backend_name, choose_backend, isolation_of, release_runtime_dirs,
};
pub use crate::backend_list::{
    BackendEntry, LISTED_BACKENDS, list_backends, list_backends_with, list_backends_within,
};
pub use crate::backend_search::{BackendSearches, SEARCH_TTL};
pub use crate::bridge_env::{
    CHECK_BRIDGE_LISTENING, CHECK_FAMILIES, CHECK_MOUNTS_MATCH, CHECK_MOUNTS_PINNED, CHECK_NAMES,
    CHECK_NO_INTERFACES, CHECK_PREFIX, CHECK_SECCOMP_APPLIED, CHECK_SINGLE_SOCKET, ENV_BRIDGES,
    ENV_REPORT_FD, ENV_SECCOMP_DENY, ENV_SECCOMP_FAMILIES, ENV_SECCOMP_TYPES, EXEC_PREFIX,
    EXIT_EXEC, EXIT_SETUP, EXIT_USAGE, ExecFailure, RESERVED_ENV, SHIM_CONTROL_FD,
    SHIM_CONTROLLING_TERMINAL, SHIM_ENV_FD, SHIM_LIFELINE_FD, SHIM_PINS_FD, SHIM_STDIO_FD,
    ShimCheck, bridges_json, parse_check_line, parse_exec_line, shim_env,
};
pub use crate::bwrap::{
    BIND_FD_VERSION, BwrapBackend, EARLY_EXIT_WINDOW, MIN_BWRAP_VERSION, USERNS_DOCS_URL,
    USERNS_SYSCTL_COMMAND, Version, is_userns_failure,
};
pub use crate::bwrap_args::{
    BwrapLine, DEFAULT_HOME, DEFAULT_USER, DepotInputs, GROUP_DST, HOSTS_DST, IdentityFds,
    IdentityFiles, LaunchInputs, MaskFds, PASSWD_DST, PREVIEW_AGENT_FD_FIRST,
    PREVIEW_MASK_FD_FIRST, SANDBOX_SHELL, SourceFd, shell_line, shell_quote,
};
pub use crate::disposable::{ApplyOptions, ApplyReport, ChangeSet, Layer, LayerChange, SizeGuard};
pub use crate::disposable::{
    Budget, DisposableRecord, MIN_OVERLAY_VERSION, ModeChoice, OverlayDirs, TmpfsCheck,
    resolve_mode,
};
pub use crate::handle::{
    CAPTURE_MAX_BYTES, CapturedOutput, INTERRUPT_GRACE, KILL_GRACE, OutputChunk, OutputSink,
    OutputStream, PTY_MIRROR_BYTES, ReportSnapshot, STATUS_DRAIN, STDERR_EXCERPT_BYTES,
    SandboxHandle, StatusSnapshot, Termination,
};
pub use crate::launcher::{
    CheckResult, DisposableLayer, Door, GuestRootProbe, IsolationCheck, IsolationLevel,
    LaunchOptions, LaunchPlan, PlanPreview, PlanRequest, PolicyMode, PolicyOrigin, PolicyRow,
    REPORT_TIMEOUT, ResourceLimits, SandboxBackend, StdioMode, TerminalTransport,
};
pub use crate::removed_level::{REMOVED_BACKEND, refuse_removed_level};
pub use crate::seatbelt::{
    PREVIEW_AGENT_PORT, PREVIEW_REPORT_FD, PREVIEW_SESSION_PORT, PREVIEW_STATUS_FD,
    SeatbeltBackend, SeatbeltPreview, clone_masks,
};
pub use crate::shim_fds::{Lifeline, env_memfd, split_env};

/// Der Name des Backends dieses Systems: Seatbelt unter macOS, sonst bwrap
/// (HUM-323, HUM-376). Er ist das, wofür [`AUTO_BACKEND`] steht
/// ([`Backend::detect`]), und der Name im Schnappschuss eines Befunds, wo gar
/// kein Backend gebaut wurde (HUM-428).
pub const PLATFORM_BACKEND_NAME: &str = if cfg!(target_os = "macos") {
    "seatbelt"
} else {
    "bwrap"
};

/// Der Wert von `sandbox.backend`, der das Backend dem System überlässt
/// (HUM-376).
pub const AUTO_BACKEND: &str = "auto";

/// Ob diese Crate mit dem Feature `unadmitted-backends` gebaut ist, also mit
/// `Backend::detect_unadmitted` (HUM-431).
///
/// `humanitld` und `humanitl` prüfen den Wert zur Übersetzungszeit und brechen
/// ihren Bau ab, wenn er wahr ist: Cargo vereinigt Features über alle Ziele
/// eines Aufrufs, und ein Dev- oder Test-Ziel, das die Umgehung einschaltet,
/// schaltete sie sonst still auch im ausgelieferten Programm ein.
pub const UNADMITTED_BACKENDS_BUILT: bool = cfg!(feature = "unadmitted-backends");
pub use crate::os_release::{
    OS_RELEASE_FALLBACK_PATH, OS_RELEASE_PATH, PackageManager, install_command,
};
pub use crate::profile::{
    Bridge, BridgeDirection, CA_BUNDLE_DST, CA_CERT_DST, DEFAULT_DENY_SYSCALLS, FORBIDDEN_IN_HOME,
    FORBIDDEN_MOUNTS, HOSTNAME, MANDATORY_MASKED_FILES, MountPolicy, MountRule, MountSection,
    Namespace, NetworkSection, PROFILE_VERSION, PROXY_BRIDGE, PROXY_PORT, PROXY_SOCKET_DST,
    REQUIRED_SOCKET_FAMILIES, REQUIRED_SOCKET_TYPES, REQUIRED_TMPFS, SHIM_DST,
    SOCKET_WALK_MAX_DEPTH, SOCKET_WALK_MAX_ENTRIES, SandboxProfile, SandboxSection, SeccompSection,
    SessionContext, SocketFamily, SocketFloor, SocketType, Symlink, WORK_DST, WorkMount,
    is_mandatory_mask,
};
pub use crate::refusals::{
    MAX_REFUSAL_ENTRIES, REFUSALS_PREFIX, REFUSED_PREFIX, Refusal, RefusalLine, RefusalReason,
    RefusalReporting, Refusals, parse_refusal_line, refusals_unreported,
};
pub use crate::shell::{ENDED_WITH_SANDBOX, MAX_SHELLS, Shell, ShellDoor};
pub use crate::summary::{
    ChangeKind, FileChangeRecord, SCAN_MAX_BYTES, SessionSummary, StopFinding, SummaryFinding,
    SymlinkEscape, executable_on_host, looks_like_text,
};
pub use crate::work_dir::{
    CHOOSE_PROJECT_FOLDER, WORK_DIR_KEY, WorkDirSource, check_project_dir, choose_folder_fix,
    work_dir_refused,
};
pub use crate::worktree::{
    Entry, FileChange, Kind, Resolution, SnapshotLimits, TreeSnapshot, diff, escapes, open_beneath,
    open_root, read_beneath, snapshot,
};
