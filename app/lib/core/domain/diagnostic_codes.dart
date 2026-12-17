/// The diagnostic codes the app itself raises or matches on. Every constant
/// is a registered code from `daemon/crates/core-types/src/diagnostics/
/// codes.rs`; the app never invents one (CONVENTIONS 4.6).
library;

/// Registered codes used on the client side.
abstract final class DiagnosticCodes {
  /// The daemon is not running or its socket does not answer.
  static const String daemonUnreachable = 'DAEMON_001';

  /// Client and daemon speak different majors of the contract.
  static const String protoIncompatible = 'DAEMON_002';

  /// The token from the runtime directory is missing or does not match.
  static const String tokenInvalid = 'IPC_001';

  /// `AllowEdited` for more than one flow.
  static const String allowEditedSingle = 'IPC_002';

  /// The flow is no longer held; the decision came too late.
  static const String flowNotHeld = 'IPC_003';

  /// A `Rules` request cannot be carried out: no operation, an unreadable
  /// rule, or an id no rule carries.
  static const String rulesRequestInvalid = 'IPC_005';

  /// A bundled rule was to be changed or deleted. Bundled rules do not belong
  /// to the person; a rule of their own goes in front of one.
  static const String ruleBundled = 'RULES_010';

  /// `rules.yaml` could not be read. The `why` names the field and, where the
  /// parser found one, the line.
  static const String rulesFileInvalid = 'RULES_001';

  /// A host pattern is not a host, not a glob and not an address.
  static const String hostPatternInvalid = 'RULES_003';

  /// Two rules carry the same id. Every rule needs its own.
  static const String ruleIdDuplicate = 'RULES_007';

  /// A path pattern is neither a glob the engine can build nor a regular
  /// expression it accepts.
  static const String pathPatternInvalid = 'RULES_005';

  /// The rule set was read again. Carries what changed, and is information,
  /// not a failure.
  static const String rulesReloaded = 'RULES_011';

  /// A `Decide` request cannot be carried out as it stands. Raised by the
  /// client where it can see that itself, so that nothing is sent that would
  /// be refused or, worse, carried out unasked.
  static const String decideRequestInvalid = 'IPC_004';

  /// This desktop has no tray to register with. Information, not a failure:
  /// the count still stands in the window title.
  static const String noTray = 'UI_002';

  /// The shim reported no isolation check at all. Every guarantee stands
  /// unproven, and the daemon stops the sandbox rather than let it run
  /// (HUM-041).
  static const String isolationNoReport = 'SANDBOX_013';

  /// Guarantee 1 does not hold: an interface other than `lo` exists.
  static const String isolationNoNetworkInterface = 'SANDBOX_014';

  /// Guarantee 2 does not hold: more than one door out of the sandbox.
  static const String isolationSingleSocket = 'SANDBOX_015';

  /// Guarantee 3 does not hold: seccomp is not in force, or a family the
  /// filter must refuse was allowed.
  static const String isolationSeccompActive = 'SANDBOX_016';

  /// Somebody else already writes in the terminal of this session. Watching
  /// stays open to everyone; only the keyboard belongs to one client
  /// (HUM-042, CONVENTIONS 4.10).
  static const String terminalSecondWriter = 'TERM_001';

  /// The terminal of the sandbox cannot be reached, and for a further shell
  /// (`Exec`, HUM-299): four further shells live already, the sandbox ended,
  /// or it has no door for them. The terminal pane shows it as a notice over
  /// its tabs (HUM-314).
  static const String terminalUnavailable = 'TERM_002';

  /// The project directory cannot be used: it is missing, not a directory,
  /// not writable, or it lies outside the home directory. Raised by the
  /// daemon while planning a start (`sandbox.rs`, `work_dir_refused`).
  static const String workDirRefused = 'SANDBOX_006';

  /// A check of the doctor could not be performed on this machine. It is a
  /// warning on the wire because the contract has three states, and it is
  /// never a passed check: nobody looked (HUM-075).
  static const String doctorNotPerformed = 'DOCTOR_012';

  /// The language model endpoint was not contacted, because nobody asked.
  /// The daemon opens no connection as a side effect of a screen being
  /// opened; the fix names the command that measures it (HUM-075, HUM-076).
  static const String doctorNotContacted = 'DOCTOR_013';

  /// Nobody has chosen a project folder yet. The agent works in exactly one
  /// folder, so until it is named there is nothing to start. Raised by the
  /// client, like [daemonUnreachable]: the daemon reports an empty
  /// `work_dir_host` on `Sandbox(Status)` without raising a finding of its
  /// own, because an open step of the setup is not a fault of the daemon
  /// (HUM-044).
  static const String noProjectFolder = 'CONFIG_013';

  /// The hash chain of the audit log is broken: a record was changed, removed
  /// or reordered after it was written. Raised by the daemon while checking
  /// (`humanitl_audit::VerifyReport::diagnostic`); the audit screen shows that
  /// finding and writes none of its own (HUM-050, HUM-051).
  static const String auditChainBroken = 'AUDIT_001';

  /// The daemon has the RPC but not what it needs for it: no audit log in the
  /// fake daemon, no sandbox in a daemon started without one. The client also
  /// raises it for an `Audit` answer that says `ok: false` without a finding,
  /// because a refusal without a reason is still a refusal (HUM-051).
  static const String capabilityUnavailable = 'IPC_006';

  /// The audit export could not be written. The daemon raises it for a target
  /// that exists or a write that fails (HUM-070, HUM-156); the client raises
  /// it when no free file name is left in the chosen folder, before the
  /// daemon is asked (HUM-158).
  static const String auditExportUnwritable = 'AUDIT_008';

  /// The request carries a checksum-confirmed secret and
  /// `hold.hard_block_checksum_secrets` is on: it may leave only edited. The
  /// daemon announces it on the held flow and answers an allow with it
  /// (HUM-159); the client never works it out from the configuration.
  static const String sendRefused = 'HOLD_004';

  /// The hold queue is full: `limits.hold_max_flows` requests or
  /// `limits.hold_max_bytes` bytes are held, and the daemon blocks every new
  /// one with 503. The status bar shows it at 100 % of either limit, from the
  /// held flows it already has (HUM-057).
  static const String queueFull = 'LIMIT_002';

  /// The recording is not available: the database is locked, cannot be
  /// opened or is no longer writable. As a session finding of at least
  /// `error` it means that nothing is recorded until [recorderRecovered]
  /// arrives (HUM-250).
  static const String recorderUnavailable = 'RECORDER_001';

  /// The recording could not write. As a session finding of at least `error`
  /// it means the same as [recorderUnavailable] (HUM-250).
  static const String recorderWriteFailed = 'RECORDER_003';

  /// The recording writes again after one of the two codes above; the hints
  /// "not being recorded" go away (HUM-250).
  static const String recorderRecovered = 'RECORDER_005';

  /// The desktop's folder dialog did not open, on Linux mostly a missing or
  /// broken XDG desktop portal. Raised by the client, because only the client
  /// asks for the dialog; a cancelled dialog is no finding (HUM-282).
  static const String folderDialogFailed = 'UI_003';

  /// A disposable sandbox cannot start: the system cannot keep the changes
  /// apart, or the changes of an earlier disposable run still wait for apply
  /// or discard. Raised by the daemon (the disposable runs and the sandbox
  /// backends); only the waiting changes carry the fix
  /// `humanitl sandbox changes` (HUM-357, HUM-419).
  static const String disposableRefused = 'SANDBOX_030';

  /// The image the sandbox starts from is missing, holds another digest
  /// than the one it was chosen by, or cannot be the root. Raised by the
  /// daemon before a start, which never pulls; the fix
  /// `humanitl sandbox image pull <reference>` is the step that does
  /// (HUM-439).
  static const String sandboxImage = 'SANDBOX_043';

  /// A sandbox backend or runtime is valid in the schema but not admitted
  /// yet: a start with it fails, and no surface offers it as a choice.
  /// Raised by the daemon (`SandboxBackends`, every start; HUM-431,
  /// HUM-440).
  static const String backendNotAdmitted = 'SANDBOX_048';

  /// A sandbox backend isolates less than `sandbox.min_isolation` asks for.
  /// Raised by the daemon (`SandboxBackends`, every start; HUM-431); the
  /// isolation level cards name the level below the minimum by it
  /// (GitHub #156).
  static const String belowIsolationFloor = 'SANDBOX_035';

  /// A request names no operation or a value its RPC does not take. From
  /// `Onboarding(status)` it comes from a background service that knows the
  /// call but not the operation, and the app reads it as "no first-run
  /// state" (GitHub #231).
  static const String requestInvalid = 'CONFIG_003';

  /// The first-run flow was to be finished with an isolation level that
  /// does not start on this computer; nothing was written. Raised by the
  /// daemon (`Onboarding(finish)`, GitHub #231).
  static const String isolationLevelDoesNotStart = 'SANDBOX_056';
}
