/// The status of every session of the background service, mirror of
/// `SessionsEvent` and `SessionStatus` in `humanitl.proto` (ADR-0026 point 1,
/// GitHub #144, #148).
///
/// Each snapshot is complete and replaces every earlier one of the same
/// session. Every value that names a level, a mark, a reach or an outcome is
/// what the background service decided; the app draws it and infers nothing
/// (ADR-018). A chip that guessed "cloud" from a host name would be domain
/// logic in the interface.
library;

import 'package:freezed_annotation/freezed_annotation.dart';

import 'cloud_inference.dart';
import 'diagnostic.dart';
import 'sandbox.dart';
import 'sandbox_backends.dart';

part 'session_status.freezed.dart';

/// The capability of a background service that answers `Sessions`.
const String sessionsStatusCapability = 'sessions.status';

/// Whether the background service as a whole works fully, mirror of
/// `ServiceState`.
enum ServiceState {
  /// Everything works.
  running,

  /// Something works less than fully; `DaemonStatus.problems` says what.
  degraded,
}

/// Where the program of an agent comes from, mirror of `AgentSource` in
/// `humanitl.proto`; named apart from the string constants [AgentSource] of
/// `Agents`.
enum AgentOrigin {
  /// The program installed on this computer.
  host,

  /// The copy Humanitl installed in isolation.
  depot,
}

/// Where a model server lies, mirror of `Reach`; never guessed in the
/// friendly direction.
enum Reach {
  /// A loopback address.
  local,

  /// A private, link-local or unique-local address.
  lan,

  /// A public address or a known provider of cloud inference.
  cloud,

  /// No connection to the name yet: "not checked yet", never local.
  unknown,
}

/// Where the agent's changes go, mirror of `FolderMode`.
enum FolderMode {
  /// A working copy that is reviewed before anything reaches the folder.
  workingCopy,

  /// Directly into the project folder.
  direct,

  /// The project folder is only read.
  readOnly,
}

/// What happens to a request without a rule, mirror of `NetworkMode`.
enum NetworkMode {
  /// It waits for a decision.
  ask,

  /// It is blocked at once.
  block,

  /// The decision proxy decides.
  decisionProxy,
}

/// The level a value comes from, mirror of `SettingLevel` (ADR-0025 point 1).
enum SettingLevel {
  /// The value built into Humanitl.
  defaultLevel,

  /// Mine (all projects).
  mine,

  /// This project.
  thisProject,

  /// Only this session.
  thisSession,

  /// Company (locked).
  company,
}

/// How a request ended, mirror of `WhyOutcome` (ADR-0026 point 3).
enum WhyOutcome {
  /// It reached its destination.
  delivered,

  /// The destination answered with an error.
  destinationAnsweredError,

  /// A person blocked it.
  blockedByPerson,

  /// A rule blocked it.
  blockedByRule,

  /// The network mode Block blocked it.
  blockedByNetworkMode,

  /// Its decision deadline passed.
  deadlinePassed,

  /// A checksum-confirmed secret blocked it.
  secretBlocked,

  /// A limit was reached.
  limit,

  /// Host and TLS name differ.
  authorityMismatch,

  /// The agent refused the TLS handshake.
  clientTlsRefused,

  /// The agent's client gave up.
  clientGaveUp,

  /// The name resolved to a private address.
  privateAddress,

  /// The name did not resolve.
  dnsFailed,

  /// The connection was refused.
  connectFailed,

  /// No answer in time.
  upstreamTimeout,

  /// TLS with the destination failed.
  upstreamTlsFailed,

  /// The decision proxy closed without an answer.
  decisionProxyClosed,

  /// No route to the destination.
  noRoute;

  /// Whether Humanitl did not let the request out ("Blocked"), instead of it
  /// failing on its way ("Failed"); the same split as the status line
  /// (`daemon/bin/humanitl/src/status_text.rs`, `refused`).
  bool get refused => switch (this) {
    WhyOutcome.blockedByPerson ||
    WhyOutcome.blockedByRule ||
    WhyOutcome.blockedByNetworkMode ||
    WhyOutcome.deadlinePassed ||
    WhyOutcome.secretBlocked ||
    WhyOutcome.limit ||
    WhyOutcome.privateAddress ||
    WhyOutcome.authorityMismatch => true,
    _ => false,
  };
}

/// One field of the status line and of the chip row, with its name in
/// `ui.status_fields` (ADR-0026 point 2).
///
/// The order of the members is the fixed order of both; it mirrors `ORDER`
/// in `daemon/bin/humanitl/src/status_text.rs`, and whoever changes one
/// changes the other. A setting removes fields, it never reorders them.
enum StatusField {
  /// Requests of this session that wait for a decision.
  holds('holds'),

  /// A problem of the background service.
  service('service'),

  /// The newest request of the session Humanitl did not deliver.
  lastBlock('last_block'),

  /// Isolation level, sandbox backend and minimum.
  isolation('isolation'),

  /// Folder mode.
  folder('folder'),

  /// Network mode.
  network('network'),

  /// Model server.
  model('model'),

  /// Agent, version and source.
  agent('agent'),

  /// Changes waiting in a working copy.
  changes('changes');

  const StatusField(this.key);

  /// The name in `ui.status_fields`.
  final String key;

  /// Whether a setting can remove this field: `holds` and `service` stay.
  bool get alwaysShown =>
      this == StatusField.holds || this == StatusField.service;

  /// The order in which fields leave a row that is too narrow; `holds` and
  /// `service` never do. Mirror of `DROP_ORDER` in
  /// `daemon/bin/humanitl/src/status_text/line.rs`.
  static const List<StatusField> dropOrder = <StatusField>[
    StatusField.agent,
    StatusField.changes,
    StatusField.model,
    StatusField.folder,
    StatusField.network,
    StatusField.isolation,
    StatusField.lastBlock,
  ];

  /// The fields `ui.status_fields` chose, in the fixed order, `holds` and
  /// `service` always among them. Null (the key not set) means all nine;
  /// unknown names are ignored.
  static List<StatusField> chosen(List<String>? names) => <StatusField>[
    for (final StatusField field in StatusField.values)
      if (names == null || field.alwaysShown || names.contains(field.key))
        field,
  ];
}

/// Requests of one session that wait for a decision, mirror of `Holds`.
@freezed
abstract class Holds with _$Holds {
  /// Creates the holds.
  const factory Holds({
    @Default(0) int count,

    /// The nearest deadline on the background service's clock.
    DateTime? nearestDeadline,
    @Default('') String nearestFlowId,
    @Default(0) int queueBytes,
  }) = _Holds;
}

/// The agent of a session, mirror of `AgentStatus`.
@freezed
abstract class AgentStatus with _$AgentStatus {
  /// Creates the agent status.
  const factory AgentStatus({
    @Default('') String id,

    /// Empty when the background service does not know it; never guessed.
    @Default('') String version,
    AgentOrigin? source,
    SettingLevel? sourceLevel,
    @Default('') String sourceMark,
  }) = _AgentStatus;
}

/// The model server of a session, mirror of `ModelServerStatus`.
@freezed
abstract class ModelServerStatus with _$ModelServerStatus {
  /// Creates the model server status.
  const factory ModelServerStatus({
    @Default('') String name,
    SettingLevel? level,
    @Default('') String mark,

    /// Null for an unknown value, which reads as "not checked yet".
    Reach? reach,
    CloudInference? cloudInference,
    Diagnostic? problem,
  }) = _ModelServerStatus;
}

/// The isolation of a session, mirror of `IsolationStatus`.
@freezed
abstract class IsolationStatus with _$IsolationStatus {
  /// Creates the isolation status.
  const factory IsolationStatus({
    IsolationLevel? level,
    @Default('') String backend,
    IsolationLevel? minLevel,
    SettingLevel? minLevelSource,
    @Default('') String minLevelSourceMark,
    @Default(false) bool floorMet,
  }) = _IsolationStatus;
}

/// The folder mode of a session, mirror of `FolderStatus`.
@freezed
abstract class FolderStatus with _$FolderStatus {
  /// Creates the folder status.
  const factory FolderStatus({
    FolderMode? mode,
    SettingLevel? level,
    @Default('') String mark,
    Diagnostic? notice,
  }) = _FolderStatus;
}

/// The network mode of a session, mirror of `NetworkStatus`.
@freezed
abstract class NetworkStatus with _$NetworkStatus {
  /// Creates the network status.
  const factory NetworkStatus({
    NetworkMode? mode,
    SettingLevel? level,
    @Default('') String mark,

    /// `ui` or `terminal`; empty when nobody is asked.
    @Default('') String askWhere,
    @Default(false) bool paused,
    Duration? decisionDeadline,
  }) = _NetworkStatus;
}

/// The changes of one layer, mirror of `PendingChanges`.
@freezed
abstract class PendingChanges with _$PendingChanges {
  /// Creates the changes of a layer.
  const factory PendingChanges({
    @Default(0) int count,
    DateTime? since,
    @Default(false) bool truncated,
    @Default(false) bool reviewable,
    @Default('') String fromSessionId,

    /// The system cannot count the layer's entries.
    @Default(false) bool notCounted,
  }) = _PendingChanges;
}

/// The newest request of a session that Humanitl did not deliver, mirror of
/// `LastBlock`.
@freezed
abstract class LastBlock with _$LastBlock {
  /// Creates the last block.
  const factory LastBlock({
    @Default('') String flowId,
    @Default('') String host,
    DateTime? at,
    WhyOutcome? outcome,
    @Default('') String code,
  }) = _LastBlock;
}

/// Deadlines that passed in a session, mirror of `Expiries`.
@freezed
abstract class Expiries with _$Expiries {
  /// Creates the expiries.
  const factory Expiries({@Default(0) int count, DateTime? lastAt}) = _Expiries;
}

/// The complete status of one session, mirror of `SessionStatus`.
@freezed
abstract class SessionStatus with _$SessionStatus {
  /// Creates a snapshot.
  const factory SessionStatus({
    required String sessionId,
    @Default('') String sandboxId,
    @Default('') String projectId,
    @Default('') String projectDir,
    @Default(SandboxState.stopped) SandboxState state,
    DateTime? startedAt,
    @Default(0) int terminalClients,

    /// Monotonic per session; a snapshot below the shown one is ignored.
    @Default(0) int revision,

    /// The background service's clock when it wrote the snapshot.
    DateTime? serverTime,
    @Default(Holds()) Holds holds,
    AgentStatus? agent,
    ModelServerStatus? modelServer,
    IsolationStatus? isolation,
    FolderStatus? folder,
    NetworkStatus? network,
    @Default(<PendingChanges>[]) List<PendingChanges> changes,
    LastBlock? lastBlock,
    @Default(Expiries()) Expiries expiries,
  }) = _SessionStatus;
}

/// The background service itself and the sums over all sessions, mirror of
/// `DaemonStatus`.
@freezed
abstract class DaemonStatus with _$DaemonStatus {
  /// Creates the status of the background service.
  const factory DaemonStatus({
    @Default('') String version,
    ServiceState? state,

    /// Most severe first.
    @Default(<Diagnostic>[]) List<Diagnostic> problems,
    @Default(0) int sessions,
    @Default(0) int holds,
    @Default(0) int expiredSinceDetach,
    @Default(0) int pendingChanges,
  }) = _DaemonStatus;
}

/// One event of `Sessions`.
@freezed
sealed class SessionsEvent with _$SessionsEvent {
  /// A complete snapshot of one session; it replaces every earlier one.
  const factory SessionsEvent.snapshot(SessionStatus status) =
      SessionsEventSnapshot;

  /// The session ended; clients drop it.
  const factory SessionsEvent.ended(String sessionId) = SessionsEventEnded;

  /// The background service and the sums over all sessions.
  const factory SessionsEvent.daemon(DaemonStatus status) = SessionsEventDaemon;
}
