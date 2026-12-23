/// The state of the first-run flow as `Onboarding` answers it (GitHub #231),
/// mirror of `OnboardingStatus`.
///
/// The app and `humanitl setup` read the same answer and decide nothing
/// themselves (ADR-018): which level is recommended, where an agent is,
/// why it cannot be installed in isolation and whether the flow ran all come
/// from the background service.
library;

import 'package:flutter/foundation.dart';

import 'agents.dart';
import 'diagnostic.dart';
import 'sandbox_backends.dart';
import 'settings_catalog.dart';

/// Where the program of an agent is before the flow changes anything,
/// mirror of `OnboardingPresence`.
enum AgentPresence {
  /// Neither on this computer nor installed in isolation.
  none,

  /// Found on this computer, the way a start looks for it.
  host,

  /// Installed in isolation; wins when the computer has it too.
  depot,
}

/// Why an agent cannot be installed in isolation here, mirror of
/// `OnboardingIsolationUnavailable`.
enum IsolatedInstallObstacle {
  /// Its adapter brings no recipe for an install in isolation.
  noRecipe,

  /// Installs in isolation do not exist on macOS yet.
  macos,

  /// The level "Own kernel" cannot bind a copy installed in isolation yet.
  ownKernel,
}

/// One known agent as the flow sees it, mirror of `OnboardingAgent`.
@immutable
final class OnboardingAgentState {
  /// Creates an entry.
  const OnboardingAgentState({
    required this.agent,
    required this.displayName,
    this.presence = AgentPresence.none,
    this.about = '',
    this.isolationUnavailable,
    this.obstacle,
    this.loginFlow = AgentLoginFlow.unknown,
    this.signedIn = false,
    this.maintenance,
    this.versionCheckHosts = const <String>[],
    this.updateHosts = const <String>[],
    this.cannotStart,
    this.usesModelServer = false,
    this.usesStoredKey = false,
  });

  /// The id as in `agents.<id>`.
  final String agent;

  /// The name to show, from the adapter.
  final String displayName;

  /// Where the program is.
  final AgentPresence presence;

  /// One English sentence about the agent, from its adapter; empty when it
  /// has none. The app has its own sentence for the agents it knows
  /// (`agentAbout`) and shows this one for any other.
  final String about;

  /// Why it cannot be installed in isolation here; null when it can.
  final Diagnostic? isolationUnavailable;

  /// Which case [isolationUnavailable] is; null when it can be installed or
  /// the case is one this build does not know.
  final IsolatedInstallObstacle? obstacle;

  /// How it signs in.
  final AgentLoginFlow loginFlow;

  /// Whether a sign-in is stored.
  final bool signedIn;

  /// Its last maintenance run in this background service, with the progress
  /// line while it goes.
  final AgentMaintenance? maintenance;

  /// The hosts a version check of it may contact (GitHub #223): first the
  /// host of the address asked, then every host a redirect may lead to.
  /// Empty when its vendor names no version the background service can
  /// read, and then it is never asked.
  final List<String> versionCheckHosts;

  /// The hosts an update of it may contact in its maintenance run
  /// (GitHub #223).
  final List<String> updateHosts;

  /// Why the copy installed in isolation does not start on this computer,
  /// such as a Node.js that is too old for it (GitHub #307); null when
  /// nothing speaks against it.
  final Diagnostic? cannotStart;

  /// Whether it uses the configured model server (GitHub #320). Then it
  /// needs no sign-in of its own; false from a daemon before contract 1.79.
  final bool usesModelServer;

  /// Whether it uses a stored access key at its own vendor (GitHub #320), so
  /// that it needs no sign-in either; false from a daemon before contract
  /// 1.79.
  final bool usesStoredKey;

  /// Whether no sign-in is missing: one is stored, the configured model
  /// server serves the agent, or it uses a stored access key. The background
  /// service decides all three.
  bool get needsNoSignIn => signedIn || usesModelServer || usesStoredKey;
}

/// The values of `agents.auto_update` (GitHub #203), in the order the
/// first-run flow offers them.
enum AgentUpdatesMode {
  /// No request leaves on its own; the default.
  off('off'),

  /// Asks each vendor at most once a day and shows a newer version.
  notify('notify'),

  /// Asks the same way and installs a newer version between sessions.
  install('install');

  const AgentUpdatesMode(this.wire);

  /// The value as `config.toml` and `SetConfig` take it.
  final String wire;

  /// The value of [wire]; null for one this build does not know.
  static AgentUpdatesMode? parse(String wire) {
    for (final AgentUpdatesMode mode in values) {
      if (mode.wire == wire) {
        return mode;
      }
    }
    return null;
  }
}

/// Whether the background service keeps agents installed in isolation up
/// to date (GitHub #223), mirror of `OnboardingAgentUpdates`.
@immutable
final class OnboardingAgentUpdates {
  /// Creates the state.
  const OnboardingAgentUpdates({required this.mode, this.lock});

  /// The effective `agents.auto_update` as the background service sends
  /// it; under a lock the locked value, which may be one this build does
  /// not know ([AgentUpdatesMode.parse] then answers null).
  final String mode;

  /// The lock of a company policy; null when the person may choose.
  final SettingsLock? lock;

  /// Whether a company policy fixes the value: the flow does not ask.
  bool get locked => lock != null;

  @override
  bool operator ==(Object other) =>
      other is OnboardingAgentUpdates &&
      other.mode == mode &&
      other.lock?.lockedBy == lock?.lockedBy &&
      other.lock?.reason == lock?.reason;

  @override
  int get hashCode => Object.hash(mode, lock?.lockedBy, lock?.reason);
}

/// That the flow ran, mirror of `OnboardingFinished`.
@immutable
final class OnboardingFinished {
  /// Creates the note.
  const OnboardingFinished({required this.at, this.level});

  /// When, RFC 3339.
  final String at;

  /// The lowest isolation level that applied afterwards.
  final IsolationLevel? level;

  @override
  bool operator ==(Object other) =>
      other is OnboardingFinished && other.at == at && other.level == level;

  @override
  int get hashCode => Object.hash(at, level);
}

/// The whole answer of `Onboarding`, mirror of `OnboardingStatus`.
@immutable
final class OnboardingStatus {
  /// Creates the state. [agents] is copied.
  OnboardingStatus({
    required this.backends,
    this.recommended,
    List<OnboardingAgentState> agents = const <OnboardingAgentState>[],
    this.finished,
    this.agentUpdates,
    this.removedLevel,
  }) : agents = List<OnboardingAgentState>.unmodifiable(agents);

  /// The isolation levels of this computer, as `SandboxBackends` answers.
  final SandboxBackendList backends;

  /// The strongest level that starts here and lies below no minimum; null
  /// when none does.
  final IsolationLevel? recommended;

  /// Every known agent, in the order of the background service.
  final List<OnboardingAgentState> agents;

  /// Null before the first run and after a reset.
  final OnboardingFinished? finished;

  /// Whether the background service keeps agents up to date (GitHub #223);
  /// null from a background service before contract 1.73, and then the
  /// flow does not ask.
  final OnboardingAgentUpdates? agentUpdates;

  /// `SANDBOX_057` while the configuration still names the isolation level
  /// that was removed (GitHub #297); `finish` then needs a level the person
  /// chose. Null otherwise, and from a background service before contract
  /// 1.76.
  final Diagnostic? removedLevel;
}

/// What `Onboarding` is asked to do.
enum OnboardingOpKind {
  /// Read the state.
  status,

  /// Record that the flow ran, with a level.
  finish,

  /// Forget that it ran.
  reset,
}

/// One request to `Onboarding`.
@immutable
final class OnboardingOp {
  const OnboardingOp._(
    this.kind, [
    this.level,
    this.light = false,
    this.levelChosen = false,
  ]);

  /// Reads the state; with [level], the agents are measured against that
  /// level, the one the person looks at. The background service measures
  /// the isolation levels again.
  const OnboardingOp.status([IsolationLevel? level])
    : this._(OnboardingOpKind.status, level);

  /// Reads the state in the light form for polling while a run goes
  /// (GitHub #237): the agents and their runs as fresh as with
  /// [OnboardingOp.status], the levels and the recommended one from the
  /// last measurement of the background service, so no sandbox backend is
  /// searched again. A background service before contract 1.72 answers
  /// the full form.
  const OnboardingOp.poll([IsolationLevel? level])
    : this._(OnboardingOpKind.status, level, true);

  /// Records that the flow ran with [level]. Raises the lowest isolation
  /// level when [level] is stronger, never lowers it; a level that does not
  /// start here is refused (`SANDBOX_056`).
  ///
  /// [chosen] says that the person chose [level] in this walk, instead of
  /// the app taking the one of today. While the configuration names the
  /// removed isolation level, the background service refuses a `finish`
  /// without it (`SANDBOX_057`, GitHub #297).
  const OnboardingOp.finish(IsolationLevel level, {bool chosen = false})
    : this._(OnboardingOpKind.finish, level, false, chosen);

  /// Forgets that the flow ran. Changes no setting.
  const OnboardingOp.reset() : this._(OnboardingOpKind.reset);

  /// The operation.
  final OnboardingOpKind kind;

  /// The level of [OnboardingOpKind.status] or [OnboardingOpKind.finish].
  final IsolationLevel? level;

  /// Whether [OnboardingOpKind.status] asks for the light form
  /// ([OnboardingOp.poll]).
  final bool light;

  /// Whether the person chose the level of [OnboardingOpKind.finish].
  final bool levelChosen;
}
