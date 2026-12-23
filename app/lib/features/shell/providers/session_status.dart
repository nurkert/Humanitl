/// The newest status snapshot of every session, from `Sessions` (ADR-0026
/// point 1, #148).
///
/// The background service sends complete snapshots; this provider keeps the
/// newest one per session, ignores one whose `revision` lies below the shown
/// one and drops a session on `ended_session_id`. It decides nothing about
/// the values (ADR-018): the chip row draws them as they come.
///
/// Only a background service whose `Info.capabilities` names
/// `sessions.status` is asked. Against any other one the board stays empty,
/// no chip row stands, and the status bar and the header keep what they
/// showed before.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/client_providers.dart';
import '../../../core/ipc/connection.dart';
import '../../../core/ipc/daemon_client.dart';
import '../../../core/ipc/flow_events.dart';
import '../../../core/ipc/live_sessions_feed.dart';
import '../../../core/time/now.dart';
import '../../../core/ui/session_view.dart';

/// One snapshot and when it arrived, on the app's clock.
@immutable
final class ShownSession {
  /// Creates the pair.
  const ShownSession({required this.status, required this.receivedAt});

  /// The snapshot as the background service sent it.
  final SessionStatus status;

  /// The app's clock ([nowProvider]) when it arrived.
  final DateTime receivedAt;

  /// [at] of the background service's clock on the app's clock: shifted by
  /// the distance between `server_time` and the arrival. Without
  /// `server_time` it stands as it is. So a clock that runs ahead of the
  /// background service shows the same time left as one that does not
  /// (`daemon/bin/humanitl/src/status_text/line.rs`, `Snapshot::local`).
  DateTime local(DateTime at) {
    final DateTime? server = status.serverTime;
    return server == null ? at : receivedAt.add(at.difference(server));
  }

  /// The nearest deadline of the waiting requests on the app's clock.
  DateTime? get nearestDeadline {
    final DateTime? deadline = status.holds.nearestDeadline;
    return deadline == null ? null : local(deadline);
  }

  @override
  bool operator ==(Object other) =>
      other is ShownSession &&
      other.status == status &&
      other.receivedAt == receivedAt;

  @override
  int get hashCode => Object.hash(status, receivedAt);
}

/// Every session of the background service and the background service
/// itself, as the newest snapshots said.
@immutable
final class SessionsBoard {
  /// Creates the board.
  const SessionsBoard({
    this.sessions = const <String, ShownSession>{},
    this.daemon,
    this.capable = false,
    this.current = false,
  });

  /// A board without a session, of a background service that does not
  /// answer `Sessions`.
  static const SessionsBoard none = SessionsBoard();

  /// The sessions by id.
  final Map<String, ShownSession> sessions;

  /// The background service, once it reported; null before.
  final DaemonStatus? daemon;

  /// Whether the background service answers `Sessions` at all; only then
  /// does a chip row stand.
  final bool capable;

  /// Whether [daemon] came on the stream that is open now (#149): false from
  /// a break of the connection or of the stream until the new stream sent
  /// its status of the background service. The chip row keeps showing the
  /// last status; the tray counts only a current one.
  final bool current;

  /// The board as the start window reads it (`live_sessions_feed.dart`,
  /// GitHub #327): every session with its project, state, terminals and
  /// waiting requests, ordered by id.
  LiveSessions get live => LiveSessions(
    current: current,
    sessions: <LiveSession>[
      for (final String id in sessions.keys.toList()..sort())
        LiveSession(
          sessionId: id,
          projectId: sessions[id]!.status.projectId,
          projectDir: sessions[id]!.status.projectDir,
          state: sessions[id]!.status.state,
          terminalClients: sessions[id]!.status.terminalClients,
          held: sessions[id]!.status.holds.count,
        ),
    ],
  );

  /// The session of [view]: the one in its project, by id or by folder.
  ShownSession? of(SessionView view) {
    for (final ShownSession shown in sessions.values) {
      final SessionStatus status = shown.status;
      if ((view.projectId.isNotEmpty && status.projectId == view.projectId) ||
          status.projectDir == view.projectPath) {
        return shown;
      }
    }
    return null;
  }

  @override
  bool operator ==(Object other) =>
      other is SessionsBoard &&
      other.capable == capable &&
      other.current == current &&
      other.daemon == daemon &&
      mapEquals(other.sessions, sessions);

  @override
  int get hashCode => Object.hash(
    capable,
    current,
    daemon,
    Object.hashAllUnordered(sessions.entries.map((e) => (e.key, e.value))),
  );
}

/// The board of `Sessions`.
final NotifierProvider<SessionStatusNotifier, SessionsBoard>
sessionStatusProvider = NotifierProvider<SessionStatusNotifier, SessionsBoard>(
  SessionStatusNotifier.new,
);

/// Whether the connected background service answers `Sessions`.
final Provider<bool> sessionsCapableProvider = Provider<bool>(
  (Ref ref) =>
      ref
          .watch(connectionStateProvider)
          .info
          ?.capabilities
          .contains(sessionsStatusCapability) ??
      false,
);

/// The session of the session view the window shows, or null: no session
/// view, a background service without `Sessions`, or no session in the
/// view's project yet.
final Provider<ShownSession?> shownSessionProvider = Provider<ShownSession?>((
  Ref ref,
) {
  final SessionView? view = ref.watch(sessionViewProvider);
  if (view == null) {
    return null;
  }
  return ref.watch(sessionStatusProvider).of(view);
});

/// Whether the chip row stands above the session view (#148). While it
/// does, the header leaves out what it repeats: the count of waiting
/// requests next to the pill "Decisions ON".
final Provider<bool> statusChipsShownProvider = Provider<bool>(
  (Ref ref) => ref.watch(shownSessionProvider) != null,
);

/// Holds `Sessions` open and folds its events into the board.
///
/// The stream follows the connection like `Subscribe` does
/// (`flow_events.dart`): it starts once `GetInfo` was accepted, and a broken
/// stream is opened again after 1 s, 2 s, 4 s up to [maxReconnectBackoff],
/// or at once when the connection is back. While it is down the board keeps
/// the last snapshots: the shell freezes and says so. A new stream starts
/// with a complete snapshot of every session and then the background
/// service; a session that the new stream does not name by then ended
/// meanwhile and is dropped.
class SessionStatusNotifier extends Notifier<SessionsBoard> {
  StreamSubscription<SessionsEvent>? _source;
  Timer? _retry;
  Duration _wait = Duration.zero;
  bool _disposed = false;

  /// The sessions the current stream named before its first status of the
  /// background service; null once that arrived.
  Set<String>? _resync;

  @override
  SessionsBoard build() {
    final bool capable = ref.watch(sessionsCapableProvider);
    _disposed = false;
    ref.onDispose(_dispose);
    if (!capable) {
      return SessionsBoard.none;
    }
    _wait = ref.read(reconnectBackoffProvider);
    ref.listen<bool>(linkLiveProvider, (bool? previous, bool live) {
      if (!live) {
        // Ein Bruch der Verbindung schließt auch den Strom (#149): Was er
        // danach noch brächte, käme von einem Dienst, der nicht antwortet,
        // und die Rückkehr soll mit einem frischen Stand beginnen statt mit
        // einem Strom, der nichts Neues meldet.
        _close();
        return;
      }
      if (_source == null) {
        _retry?.cancel();
        _retry = null;
        _wait = ref.read(reconnectBackoffProvider);
        _connect();
      }
    });
    if (ref.read(linkLiveProvider)) {
      // Nach dem Bau: Ein Ereignis, das sofort ankäme, schriebe sonst den
      // Zustand eines Providers, der noch baut.
      scheduleMicrotask(_connect);
    }
    return const SessionsBoard(capable: true);
  }

  void _dispose() {
    _disposed = true;
    _retry?.cancel();
    _retry = null;
    unawaited(_source?.cancel());
    _source = null;
  }

  DaemonClient get _client => ref.read(daemonClientProvider);

  /// Closes the stream and marks the status of the background service as
  /// not current; the board keeps the snapshots.
  void _close() {
    _retry?.cancel();
    _retry = null;
    final StreamSubscription<SessionsEvent>? source = _source;
    _source = null;
    unawaited(source?.cancel());
    _stale();
  }

  void _stale() {
    if (state.current) {
      state = SessionsBoard(
        capable: state.capable,
        daemon: state.daemon,
        sessions: state.sessions,
      );
    }
  }

  void _connect() {
    if (_disposed || _source != null || !ref.read(linkLiveProvider)) {
      return;
    }
    _resync = <String>{};
    try {
      _source = _client.sessions().listen(
        _take,
        onError: (Object error, StackTrace stack) => _broken(),
        onDone: _broken,
        cancelOnError: true,
      );
    } on Object {
      _broken();
    }
  }

  void _broken() {
    _source = null;
    if (_disposed) {
      return;
    }
    // Bis der neue Strom seinen Status schickt, sind die Summen unbekannt
    // (#149), auch wenn der Herzschlag weiter antwortet.
    _stale();
    _retry?.cancel();
    _retry = Timer(_wait, () {
      _retry = null;
      final Duration doubled = _wait * 2;
      _wait = doubled > maxReconnectBackoff ? maxReconnectBackoff : doubled;
      _connect();
    });
  }

  void _take(SessionsEvent event) {
    if (_disposed) {
      return;
    }
    _wait = ref.read(reconnectBackoffProvider);
    switch (event) {
      case SessionsEventSnapshot(:final SessionStatus status):
        _resync?.add(status.sessionId);
        final ShownSession? shown = state.sessions[status.sessionId];
        if (shown != null && status.revision < shown.status.revision) {
          return;
        }
        state = SessionsBoard(
          capable: true,
          current: state.current,
          daemon: state.daemon,
          sessions: <String, ShownSession>{
            ...state.sessions,
            status.sessionId: ShownSession(
              status: status,
              receivedAt: ref.read(nowProvider),
            ),
          },
        );
      case SessionsEventEnded(:final String sessionId):
        state = SessionsBoard(
          capable: true,
          current: state.current,
          daemon: state.daemon,
          sessions: <String, ShownSession>{
            for (final MapEntry<String, ShownSession> entry
                in state.sessions.entries)
              if (entry.key != sessionId) entry.key: entry.value,
          },
        );
      case SessionsEventDaemon(:final DaemonStatus status):
        final Set<String>? named = _resync;
        _resync = null;
        state = SessionsBoard(
          capable: true,
          current: true,
          daemon: status,
          sessions: named == null
              ? state.sessions
              : <String, ShownSession>{
                  for (final MapEntry<String, ShownSession> entry
                      in state.sessions.entries)
                    if (named.contains(entry.key)) entry.key: entry.value,
                },
        );
    }
  }
}
