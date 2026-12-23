/// Die laufenden Sitzungen aus dem Strom `Sessions`, im Kern (GitHub #327).
///
/// Das Startfenster zeigt die Projekte aus `Projects(list)`, das es einmal
/// liest. Eine Sitzung, die danach in einem Terminal startet oder endet, und
/// eine Anfrage, die in ihr auf eine Entscheidung wartet, meldet nur der Strom
/// `Sessions`, den die Shell offen hält (`session_status.dart`, ADR-0026).
/// Kein Feature importiert ein anderes (ARCHITECTURE 5): Die Shell schreibt
/// jeden neuen Stand ihrer Tafel hier hinein, das Startfenster liest ihn. So
/// braucht es keinen zweiten Strom. Nur das Ende eines Agenten ohne Terminal
/// meldet der Strom nicht; dafür liest das Startfenster in einem ruhigen
/// Takt nach, solange es eine laufende Sitzung zeigt (`projectsRecheck`).
library;

import 'package:flutter/foundation.dart' show immutable, listEquals;
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/domain.dart';

/// One running session as the start window needs it.
@immutable
final class LiveSession {
  /// Creates the entry.
  const LiveSession({
    required this.sessionId,
    this.projectId = '',
    this.projectDir = '',
    this.state = SandboxState.running,
    this.terminalClients = 0,
    this.held = 0,
  });

  /// The id of the session.
  final String sessionId;

  /// The project of the session in the register, empty when unknown.
  final String projectId;

  /// The project folder on the host.
  final String projectDir;

  /// What the session does.
  final SandboxState state;

  /// How many terminals are attached to it.
  final int terminalClients;

  /// How many of its requests wait for a decision.
  final int held;

  /// Whether [entry] is the project of this session: by id, or by folder
  /// where the session names no id.
  bool belongsTo(ProjectEntry entry) => projectId.isNotEmpty
      ? projectId == entry.projectId
      : projectDir.isNotEmpty && projectDir == entry.path;

  @override
  bool operator ==(Object other) =>
      other is LiveSession &&
      other.sessionId == sessionId &&
      other.projectId == projectId &&
      other.projectDir == projectDir &&
      other.state == state &&
      other.terminalClients == terminalClients &&
      other.held == held;

  @override
  int get hashCode => Object.hash(
    sessionId,
    projectId,
    projectDir,
    state,
    terminalClients,
    held,
  );
}

/// The running sessions, as the newest snapshots of `Sessions` said.
@immutable
final class LiveSessions {
  /// Creates the state.
  const LiveSessions({
    this.sessions = const <LiveSession>[],
    this.current = false,
  });

  /// Nothing known: no stream, a background service without `Sessions`, or
  /// a stream that broke and did not report again yet.
  static const LiveSessions unknown = LiveSessions();

  /// The sessions, ordered by id.
  final List<LiveSession> sessions;

  /// Whether [sessions] come from the stream that is open now.
  final bool current;

  /// What makes the list of projects worth reading again: which sessions
  /// exist, in which project, in which state, with how many terminals. The
  /// project belongs to it because the service reports a session as running
  /// before it writes the register entry; the snapshot that names the
  /// project then reads the list again. A new waiting request is not part
  /// of it; the row reads [heldFor] itself.
  List<(String, String, String, SandboxState, int)> get shape =>
      <(String, String, String, SandboxState, int)>[
        for (final LiveSession session in sessions)
          (
            session.sessionId,
            session.projectId,
            session.projectDir,
            session.state,
            session.terminalClients,
          ),
      ];

  /// How many requests of [entry]'s session wait for a decision.
  int heldFor(ProjectEntry entry) {
    int held = 0;
    for (final LiveSession session in sessions) {
      if (session.belongsTo(entry)) {
        held += session.held;
      }
    }
    return held;
  }

  @override
  bool operator ==(Object other) =>
      other is LiveSessions &&
      other.current == current &&
      listEquals(other.sessions, sessions);

  @override
  int get hashCode => Object.hash(current, Object.hashAll(sessions));
}

/// The last state the shell passed on.
final NotifierProvider<LiveSessionsFeed, LiveSessions> liveSessionsProvider =
    NotifierProvider<LiveSessionsFeed, LiveSessions>(LiveSessionsFeed.new);

/// The notifier behind [liveSessionsProvider].
class LiveSessionsFeed extends Notifier<LiveSessions> {
  @override
  LiveSessions build() => LiveSessions.unknown;

  /// Takes a new state; an equal one changes nothing.
  void set(LiveSessions value) {
    if (value != state) {
      state = value;
    }
  }
}
