/// Was `GetInfo` gesagt hat, ob die Shell zeigen darf und ob die Verbindung
/// gerade lebt (`daemonInfoProvider`, `connectionStateProvider`,
/// `linkLiveProvider`; HUM-019 Spezifikation, HUM-044).
///
/// Die Datei steht in `core/ipc` und nicht mehr in der Shell, seit die
/// Warteschlange dieselbe Frage stellen muss wie der Rahmen um sie herum:
/// „Kommt das, was auf dem Schirm steht, noch vom Daemon?“ Die Antwort ist
/// [linkLiveProvider], und sie wird abgeleitet und nicht weitergereicht. Ein
/// Feature darf kein anderes importieren (ARCHITECTURE 5), also gäbe es
/// sonst zwei Wände: eine in der Shell und eine gespiegelte in der
/// Warteschlange, und die beiden könnten auseinanderlaufen. Der alte Pfad
/// `features/shell/providers/connection.dart` exportiert diese Datei weiter,
/// damit kein Aufrufer umziehen muss.
///
/// The version check lives here, not in the client: the fake reports whatever
/// it is told, and the app decides what it accepts.
library;

import 'dart:async';

import 'package:freezed_annotation/freezed_annotation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../domain/domain.dart';
import 'client_diagnostics.dart';
import 'client_providers.dart';
import 'daemon_client.dart';
import 'proto_version.dart';

part 'connection.freezed.dart';
part 'connection.g.dart';

/// How often the connection is confirmed with a `GetInfo` while connected,
/// or null for never. Two seconds keeps "daemon stopped" under the five
/// seconds HUM-019 asks for; tests override it.
@Riverpod(keepAlive: true)
Duration? connectionHeartbeat(Ref ref) => const Duration(seconds: 2);

/// How often a failed connection is tried again, or null for never.
///
/// **This reverses, for the red case only, the decision documented right
/// below.** Reconnecting stays explicit everywhere a person is working; but
/// the first screen of this product is a checklist whose first line is "does
/// the background service answer?", and the fix for that line is a command
/// somebody runs in a terminal. A line that stays red until the person comes
/// back and presses a button would teach them that the command did not work
/// (HUM-044). Two seconds is what keeps that line green within four.
///
/// It costs one `GetInfo` attempt against a socket nobody is listening on --
/// a `connect` that fails immediately, no traffic, nothing on the network. It
/// runs only while the connection is down, never while it stands; tests pass
/// null and drive the clock themselves.
@Riverpod(keepAlive: true)
Duration? connectionReconnect(Ref ref) => const Duration(seconds: 2);

/// How long a service somebody just started may take until it answers
/// (GitHub #317).
const Duration serviceAnswerWithin = Duration(seconds: 10);

/// How many failed attempts a connection that stood may take to come back
/// before the window says that it is gone (HUM-385).
///
/// `humanitl daemon restart` takes the socket away for a second or two. The
/// heartbeat notices that as `DAEMON_001`, and the window used to answer it at
/// once with the full failure: the banner over the queue, and on the setup
/// screen "The background service does not answer" with "Install and start"
/// as the one action, for a service that was installed and came back two
/// seconds later. Three attempts are the failure the heartbeat saw and the
/// first two of the two-second timer, so about four seconds in which the
/// window says, calmly, that it is reconnecting. After that the failure
/// stands as before, with its finding and its remedy.
///
/// The grace holds only for `DAEMON_001`, only for a connection that stood in
/// this run, and only while [connectionReconnectProvider] tries again on its
/// own: without the timer no further attempt would come, and the calm state
/// would hide a real failure for good. Every other finding -- a daemon of
/// another major (`DAEMON_002`), a token that does not match (`IPC_001`) --
/// is an answer and not an absence, and shows at once.
const int connectionSettleAttempts = 3;

/// Riverpod 3 retries a failed provider on its own (backoff from 200 ms, ten
/// attempts) and reports `AsyncLoading` with the error tucked inside while it
/// does, so the gate would never see the failure. Reconnecting is explicit
/// here: the button and the palette command call [DaemonConnection.retry];
/// the heartbeat only notices a daemon that went away.
///
/// The one exception is the red case, and it is deliberate: while there is no
/// usable daemon, [connectionReconnectProvider] tries again on its own, so the
/// first line of the setup screen turns green on its own once somebody starts
/// the service. See its comment for why that is not the same decision.
Duration? noConnectionRetry(int retryCount, Object error) => null;

/// `GetInfo` plus the version check.
///
/// Retry with `ref.invalidate(daemonInfoProvider)` -- what
/// [DaemonConnection.retry] does. Riverpod never retries this provider on its
/// own ([noConnectionRetry]); while there is no usable daemon, the timer of
/// [connectionReconnectProvider] invalidates it the same way every two
/// seconds, so the invalidation is the only way back either way. The one
/// difference is that the timer does not announce itself on the daemon row,
/// because nobody asked for it. See the comment on that provider for why the
/// red case is the one exception.
@Riverpod(retry: noConnectionRetry)
Future<DaemonInfo> daemonInfo(Ref ref) async {
  final DaemonInfo info = await ref.watch(daemonClientProvider).getInfo();
  if (!ProtoVersion.isCompatible(info.protoMajor)) {
    throw DaemonException(ClientDiagnostics.protoIncompatible(info));
  }
  return info;
}

/// The four states of the connection gate.
///
/// Two of them are failures, and the difference between them is the whole
/// point: a cold start without a daemon has no shell to keep, while a
/// connection that stood and broke has twelve requests on screen that nobody
/// may take away (`docs/UX.md` 4.2, cases 2 and 4).
@freezed
sealed class ConnectionStatus with _$ConnectionStatus {
  /// `GetInfo` is in flight, and no connection has stood yet.
  const factory ConnectionStatus.connecting() = ConnectionConnecting;

  /// The daemon answered and is compatible.
  const factory ConnectionStatus.connected({required DaemonInfo info}) =
      ConnectionConnected;

  /// No daemon has answered yet in this run; the setup screen shows
  /// [diagnostic] instead of the shell.
  ///
  /// [retrying] is true while an attempt somebody asked for is in flight. It
  /// is a field of the failure and not a state of its own, and the reason is
  /// the whole of `_breakOrElse`: the screen keeps standing with its finding
  /// on it while the attempt runs.
  ///
  /// [attempts] counts the attempts that failed since this run started, the
  /// two-second ones included. The first row of the setup screen shows it, so
  /// that somebody who starts the service in a terminal sees the window keep
  /// trying instead of a red line that might have given up (HUM-058, row 1).
  const factory ConnectionStatus.failed({
    required Diagnostic diagnostic,
    @Default(false) bool retrying,
    @Default(1) int attempts,
  }) = ConnectionFailed;

  /// A connection that stood and broke: the shell stays, and the queue in it
  /// is a snapshot.
  ///
  /// [info] is the last thing `GetInfo` said, so the shell still has a status
  /// bar; [diagnostic] is why the connection went away, and the banner above
  /// the sections says it.
  ///
  /// [retrying] means the same as it does on [ConnectionFailed]: an attempt
  /// somebody asked for is in flight, and the banner keeps standing while it
  /// runs. [attempts] counts the failed attempts since the connection broke.
  ///
  /// [settling] is true while the break may still be a short one: the daemon
  /// did not answer (`DAEMON_001`) and fewer than [connectionSettleAttempts]
  /// attempts failed since the connection stood (HUM-385). The shell stays
  /// frozen all the same -- nothing on screen comes from the daemon -- but the
  /// banner and the setup screen say that the window is reconnecting instead
  /// of offering to install a service that is installed. [diagnostic] travels
  /// with it unchanged and is shown as soon as the grace is over.
  const factory ConnectionStatus.frozen({
    required Diagnostic diagnostic,
    required DaemonInfo info,
    @Default(false) bool retrying,
    @Default(1) int attempts,
    @Default(false) bool settling,
  }) = ConnectionFrozen;

  const ConnectionStatus._();

  /// The daemon description while it is known, otherwise null.
  ///
  /// A frozen connection keeps it: it is the last measurement, not a current
  /// one, and everything drawn from it stands still while the banner says so.
  DaemonInfo? get info => switch (this) {
    ConnectionConnected(:final info) || ConnectionFrozen(:final info) => info,
    _ => null,
  };
}

/// `connectionStateProvider`: derives [ConnectionStatus] from
/// [daemonInfoProvider] and, while connected, keeps confirming the daemon
/// with a heartbeat so that a stopped daemon shows up as a failure.
///
/// It is also what decides which of the two failures a failure is, and that
/// decision needs one thing the providers do not carry: whether a connection
/// has ever stood in this run. [_known] is that memory. Once `GetInfo` has
/// answered, every later failure is a break in the middle of the work, the
/// shell stays up, and the last [DaemonInfo] travels through the failure so
/// there is something to render (`docs/UX.md` 4.2, case 4).
@Riverpod(keepAlive: true, name: 'connectionStateProvider')
class DaemonConnection extends _$DaemonConnection {
  Timer? _heartbeat;
  Timer? _reconnect;

  /// The last thing `GetInfo` answered, or null while nothing has.
  DaemonInfo? _known;

  /// Why the connection that stood went away, or null while it stands.
  Diagnostic? _broke;

  /// True while an attempt somebody asked for has not answered yet.
  ///
  /// Set by [retry] -- the button on the daemon row, the action in the banner,
  /// the palette command -- and cleared as soon as the attempt ends, in
  /// [_connected] or [_failed]. The two-second timer of
  /// [connectionReconnectProvider] never sets it: nobody asked for it, and a
  /// screen that redrew its first row every two seconds would flicker for a
  /// probe that is meant to be invisible (see the comment on that provider).
  bool _requested = false;

  /// How many attempts failed since the connection last stood, or since the
  /// start of this run while none ever did. Reset by [_connected].
  int _attempts = 0;

  /// True while a break of a connection that stood is still within its grace
  /// ([connectionSettleAttempts], HUM-385).
  ///
  /// Set only by the first failure after a connection stood, cleared by the
  /// first failure that ends the grace and by [_connected]. Once cleared it
  /// does not come back before the connection stands again: a failure that was
  /// shown is never folded back into "reconnecting".
  bool _settling = false;

  @override
  ConnectionStatus build() {
    ref.onDispose(_stopTimers);
    final AsyncValue<DaemonInfo> info = ref.watch(daemonInfoProvider);
    // `isLoading` first: after `retry` Riverpod reports the new attempt with
    // the previous result still attached, and the gate shows the splash,
    // not the stale outcome.
    return switch (info) {
      AsyncValue(isLoading: true) => _connecting(),
      AsyncData(:final value) => _connected(value),
      AsyncError(:final error) => _failed(diagnosticOf(error)),
      // `AsyncLoading` is caught above; the analyzer cannot see that.
      _ => _connecting(),
    };
  }

  /// Tries again, because somebody asked: the attempt is announced on the
  /// failure it is trying to end, and whatever `GetInfo` says replaces it.
  void retry() {
    _requested = true;
    _attempt();
  }

  /// One `GetInfo`, without saying that anybody asked for it. The two-second
  /// timer takes this door.
  void _attempt() => ref.invalidate(daemonInfoProvider);

  ConnectionStatus _connecting() {
    // Während ein Versuch läuft, läuft kein zweiter: Ein Timer, der in eine
    // offene Anfrage hineinruft, häuft Versuche an, statt zu wiederholen.
    _stopTimers();
    // Ein Versuch, wieder hereinzukommen, ist kein Kaltstart. Der Splash
    // gehört dem ersten Versuch dieses Laufs; wer schon einen Grund vor sich
    // hat, bekommt ihn nicht alle zwei Sekunden neu, während der
    // Zwei-Sekunden-Takt es wieder versucht (`docs/UX.md` 4.2, Fälle 2 und 4).
    return _breakOrElse(const ConnectionStatus.connecting());
  }

  ConnectionStatus _connected(DaemonInfo info) {
    _stopReconnect();
    _startHeartbeat();
    _known = info;
    _broke = null;
    _requested = false;
    _attempts = 0;
    _settling = false;
    return ConnectionStatus.connected(info: info);
  }

  ConnectionStatus _failed(Diagnostic diagnostic) {
    _stopHeartbeat();
    _startReconnect();
    // Der erste Fehlschlag nach einer stehenden Verbindung darf eine kurze
    // Lücke sein, jeder weitere nur, solange die Frist noch läuft (HUM-385).
    final bool stood = _broke == null && _known != null;
    _broke = diagnostic;
    _requested = false;
    _attempts++;
    _settling =
        (stood || _settling) &&
        diagnostic.code == DiagnosticCodes.daemonUnreachable &&
        _attempts < connectionSettleAttempts &&
        ref.read(connectionReconnectProvider) != null;
    final DaemonInfo? known = _known;
    if (known == null) {
      // Kaltstart: Es gibt keine Shell, die stehen bleiben könnte, und der
      // Setup-Bildschirm ist der ganze Bildschirm (`docs/UX.md` 4.2, Fall 2).
      return ConnectionStatus.failed(
        diagnostic: diagnostic,
        attempts: _attempts,
      );
    }
    return ConnectionStatus.frozen(
      diagnostic: diagnostic,
      info: known,
      attempts: _attempts,
      settling: _settling,
    );
  }

  /// Der Zustand, den ein bereits gemeldeter Fehlschlag festhält, sonst
  /// [otherwise].
  ///
  /// Er gilt für beide Fehlschläge, und das ist der Unterschied zwischen einem
  /// Splash beim ersten Start und einem Splash alle zwei Sekunden. Solange
  /// noch nie etwas gescheitert ist, gibt es nichts festzuhalten, und der
  /// nächste Versuch ist der erste: der Splash gehört ihm. Sobald ein Grund
  /// auf dem Schirm steht -- der Setup-Bildschirm beim Kaltstart, das Banner
  /// mitten in der Arbeit --, bleibt dieser Bildschirm über jedem weiteren
  /// Versuch stehen. Sonst nähme der Zwei-Sekunden-Takt genau den Bildschirm
  /// weg, auf dem der Befund und seine Abhilfe stehen, samt dem Knopf, der
  /// `humanitl daemon install` gerade fährt (`docs/UX.md` 4.2, Fälle 2 und 4,
  /// HUM-044 Akzeptanzkriterium 1).
  ///
  /// # Welcher Bildschirm, und was darauf steht, sind zwei Fragen
  ///
  /// Das Festhalten beantwortet die erste und darf die zweite nicht
  /// mitbeantworten. **Welcher Bildschirm** gezeigt wird, entscheidet die Art
  /// des Zustands, und die bleibt über jeden weiteren Versuch dieselbe: der
  /// Setup-Bildschirm beim Kaltstart, die Shell mit ihrem Banner mitten in der
  /// Arbeit. **Was auf dem Bildschirm steht**, ist davon unabhängig: Solange
  /// ein Versuch läuft, den jemand ausgelöst hat, sagt die Zeile des Dienstes
  /// „asking" und ihr Knopf ruht, damit niemand einen zweiten Versuch auf
  /// einen laufenden setzt ([_requested], `daemonLinkOf`). Der Befund und
  /// seine Abhilfe bleiben dabei stehen, denn genau das ist der Bildschirm,
  /// von dem aus jemand den Dienst repariert.
  ///
  /// Beides zusammen geht nur, weil der laufende Versuch ein Feld des
  /// Fehlschlags ist und kein eigener Zustand. Ein zurückgegebenes
  /// [ConnectionConnecting] beantwortete beide Fragen auf einmal falsch: das
  /// Gate zeigte den Splash, und das Banner der eingefrorenen Shell wäre für
  /// die Dauer des Versuchs verschwunden.
  ConnectionStatus _breakOrElse(ConnectionStatus otherwise) {
    final Diagnostic? broke = _broke;
    if (broke == null) {
      return otherwise;
    }
    final DaemonInfo? known = _known;
    return known == null
        ? ConnectionStatus.failed(
            diagnostic: broke,
            retrying: _requested,
            attempts: _attempts,
          )
        : ConnectionStatus.frozen(
            diagnostic: broke,
            info: known,
            retrying: _requested,
            attempts: _attempts,
            settling: _settling,
          );
  }

  void _startReconnect() {
    _stopReconnect();
    final Duration? interval = ref.read(connectionReconnectProvider);
    if (interval != null) {
      // `_attempt` und nicht `retry`: Der Takt läuft von selbst, also kündigt
      // er sich auf der Zeile des Dienstes auch nicht an.
      _reconnect = Timer.periodic(interval, (_) => _attempt());
    }
  }

  void _stopReconnect() {
    _reconnect?.cancel();
    _reconnect = null;
  }

  void _stopTimers() {
    _stopHeartbeat();
    _stopReconnect();
  }

  void _startHeartbeat() {
    _stopHeartbeat();
    final Duration? interval = ref.read(connectionHeartbeatProvider);
    if (interval != null) {
      _heartbeat = Timer.periodic(interval, (_) => _beat());
    }
  }

  void _stopHeartbeat() {
    _heartbeat?.cancel();
    _heartbeat = null;
  }

  /// Ob gerade ein Herzschlag auf `GetInfo` wartet.
  bool _beating = false;

  /// Ein Herzschlag, aber nie zwei zugleich (HUM-164, Review).
  ///
  /// Seit dem Weckruf kann ein `GetInfo` bis zu zehn Sekunden auf das Token
  /// warten (`GrpcDaemonClient.defaultWakeTimeout`). Der Takt von zwei
  /// Sekunden legte sonst bis zu fünf Weckversuche übereinander; ein Schlag,
  /// der fällig wird, während der vorige noch wartet, fällt deshalb aus.
  Future<void> _beat() async {
    if (_beating) {
      return;
    }
    _beating = true;
    try {
      await _beatOnce();
    } finally {
      _beating = false;
    }
  }

  Future<void> _beatOnce() async {
    try {
      final DaemonInfo info = await ref.read(daemonClientProvider).getInfo();
      if (!ref.mounted) {
        return;
      }
      if (!ProtoVersion.isCompatible(info.protoMajor)) {
        _fail(ClientDiagnostics.protoIncompatible(info));
      } else if (state case ConnectionConnected(info: final known)
          when known != info) {
        state = ConnectionStatus.connected(info: info);
      }
    } on Object catch (error) {
      if (ref.mounted) {
        _fail(diagnosticOf(error));
      }
    }
  }

  void _fail(Diagnostic diagnostic) {
    // Derselbe Weg wie im Aufbau: Der Herzschlag hört auf, und der Versuch,
    // wieder hereinzukommen, fängt an.
    state = _failed(diagnostic);
  }

  /// The diagnostic behind [error]: the one a [DaemonException] carries, or
  /// a `DAEMON_001` describing anything else that reached the gate.
  static Diagnostic diagnosticOf(Object error) => switch (error) {
    DaemonException(:final diagnostic) => diagnostic,
    _ => ClientDiagnostics.daemonUnreachable(
      socketPath: '?',
      detail: error.toString(),
    ),
  };
}

/// Die eine Frage, die das ganze Programm über die Verbindung stellt: lebt
/// sie?
///
/// Genau ein Zustand heißt ja, [ConnectionConnected]. Der erste Versuch, der
/// Kaltstart ohne Daemon und der Bruch mitten in der Arbeit heißen alle drei
/// nein, und sie heissen dasselbe: Was auf dem Schirm steht, kommt nicht mehr
/// vom Daemon, und nichts, was jemand jetzt tut, käme dort an.
///
/// Es gibt diesen Provider, damit die Frage einmal gestellt wird und nicht
/// fünfmal verschieden. Vor HUM-044 fragte die Statuszeile gar nicht, der
/// Kopf fragte den Sandbox-Status, die Tray-Brücke schrieb
/// `is ConnectionConnected` selbst hin und die Shell fragte nach
/// `is ConnectionFrozen`; jede Stelle hatte ihre eigene Antwort, und
/// drei davon waren falsch.
///
/// **Er antwortet für `GetInfo`, und das ist Absicht.** Über denselben Socket
/// läuft ein zweiter Aufruf, `Subscribe`, mit einer eigenen Rückfallzeit. Ihn
/// in diese Frage hineinzunehmen hieße, die Shell wegen eines Stolperers im
/// Ereignisstrom einzufrieren, obwohl der Daemon antwortet. Statt dessen folgt
/// der Strom dieser Antwort: `flowEventsProvider` horcht auf diesen Provider
/// und verbindet sich sofort neu, sobald er ja sagt, damit „lebendig" nicht
/// bis zu zehn Sekunden lang „lebendig und taub" bedeutet.
@Riverpod(keepAlive: true)
bool linkLive(Ref ref) =>
    ref.watch(connectionStateProvider) is ConnectionConnected;

/// Der zentrale Riegel für jede Handlung, die im Auftrag eines Menschen den
/// Hintergrunddienst ruft (#149): Steht die Verbindung nicht, geht der Aufruf
/// nicht hinaus, und an seiner Stelle steht `DAEMON_001` als
/// [DaemonException], so wie ein Aufruf scheiterte, der hinausging. Wer ihn
/// ruft, zeigt den Befund dort, wo er sonst die Ablehnung des Daemons zeigt.
///
/// Die Knöpfe sind in diesem Zustand ohnehin aus; der Riegel fängt, was an
/// ihnen vorbei kommt: eine Taste, ein Dialog, der vor dem Bruch aufging,
/// ein Ablauf, der über mehrere Aufrufe geht.
void requireLive(Ref ref) {
  if (!ref.read(linkLiveProvider)) {
    throw DaemonException(ClientDiagnostics.notSentWhileFrozen());
  }
}
