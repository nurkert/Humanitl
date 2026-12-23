/// The seam between the queue and the desktop (HUM-034).
///
/// It sits in the shell because the shell is the frame that knows both sides
/// (`docs/ARCHITECTURE.md` 5): it feeds the attention machine with the queue,
/// the connection and the timeouts, and it turns what comes back into a tray
/// face, a notification and a window title, in the language of the person.
///
/// It wraps the connection gate rather than the shell, so that a daemon that
/// stops answering does not take the tray with it. That is the moment the
/// tray has to say the number is unknown, and a widget inside the shell would
/// be gone by then.
library;

import 'dart:async';

// `Flow` here is the domain type, never the Flutter layout widget of the
// same name; this file never lays out a wrap.
import 'package:flutter/widgets.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/client_providers.dart';
import '../../../core/ipc/config_providers.dart';
import '../../../core/ipc/connection.dart';
import '../../../core/ipc/flow_events.dart';
import '../../../core/ipc/live_sessions_feed.dart';
import '../../../core/recorder/recorder_health.dart';
import '../../../core/ui/project_request.dart';
import '../../../core/ui/session_view.dart';
import '../../../l10n/l10n.dart';
import '../../intercept/providers/decision.dart';
import '../../intercept/providers/flows.dart';
import '../../../core/domain/websocket.dart';
import '../../tray/attention_text.dart';
import '../../tray/desktop_ports.dart';
import '../../tray/providers/attention.dart';
import '../../tray/providers/notice.dart';
import '../../tray/tray_diagnostics.dart';
import '../providers/navigation.dart';
import '../providers/notice_dismissal.dart';
import '../providers/session_status.dart';
import '../section.dart';

/// Wraps [child] and keeps the desktop in step with it.
class TrayHost extends ConsumerStatefulWidget {
  /// Creates the host.
  const TrayHost({required this.child, super.key});

  /// What the host wraps; the gate and everything under it.
  final Widget child;

  @override
  ConsumerState<TrayHost> createState() => _TrayHostState();
}

class _TrayHostState extends ConsumerState<TrayHost> {
  StreamSubscription<TrayCommand>? _commands;
  StreamSubscription<NotificationAnswer>? _actions;

  /// The face the tray was last asked to draw.
  TrayFace? _face;

  /// The title the window was last given.
  String? _title;

  /// The serial of the message that was last posted; zero for none.
  int _posted = 0;

  DesktopPorts get _ports => ref.read(desktopPortsProvider);

  Attention get _attention => ref.read(attentionProvider.notifier);

  @override
  void initState() {
    super.initState();
    _commands = _ports.tray.commands.listen(_command);
    _actions = _ports.notifications.actions.listen(_action);
    // Providers are not written to while the tree builds; the first feed and
    // the first push wait for the frame to be over.
    WidgetsBinding.instance.addPostFrameCallback((Duration _) => _seed());
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // The locale may have changed, and the tray keeps its old words until
    // somebody redraws it.
    WidgetsBinding.instance.addPostFrameCallback((Duration _) {
      if (mounted) {
        _face = null;
        _title = null;
        _push(ref.read(attentionProvider));
      }
    });
  }

  @override
  void dispose() {
    unawaited(_commands?.cancel());
    unawaited(_actions?.cancel());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(heldFlowsProvider, (List<Flow>? previous, List<Flow> next) {
      _attention.heldChanged(next);
    });
    ref.listen(linkLiveProvider, (bool? previous, bool live) {
      _attention.connectionChanged(connected: live);
    });
    ref.listen(flowEventsProvider, (
      AsyncValue<FlowEvent>? previous,
      AsyncValue<FlowEvent> next,
    ) {
      next.whenData((FlowEvent event) {
        switch (event) {
          case FlowEventTimedOut():
            _attention.holdTimedOut();
          case FlowEventLagged():
            // The stream reconnects on its own, independently of `GetInfo`
            // and its heartbeat, and marks every connection with a `Lagged`.
            // Everything the queue holds is from before that gap, so the
            // count is unknown until the resync answers.
            _attention.streamGapped();
          default:
            break;
        }
      });
    });
    // Die Summen des Hintergrunddiensts über alle Sitzungen (#149,
    // ADR-0026 Punkt 2): Antwortet er `Sessions`, zählt das Tray nichts
    // mehr selbst.
    ref.listen<SessionsBoard>(sessionStatusProvider, (
      SessionsBoard? previous,
      SessionsBoard next,
    ) {
      _attention.sessionsChanged(
        counted: next.capable,
        sums: next.current ? next.daemon : null,
      );
      // Das Startfenster liest die Sitzungen aus dem Kern (GitHub #327).
      ref.read(liveSessionsProvider.notifier).set(next.live);
    });
    ref.listen(attentionProvider, (
      AttentionState? previous,
      AttentionState next,
    ) {
      _push(next);
    });
    ref.listen<ProjectRequest?>(projectRequestProvider, (
      ProjectRequest? previous,
      ProjectRequest? next,
    ) {
      if (next != null) {
        unawaited(_bringForward(next));
      }
    });
    return widget.child;
  }

  /// `humanitl app` reached this app (HUM-539): the window comes forward.
  /// Where the desktop does not let a program do that by itself (Wayland),
  /// a notification says that the start window waits, instead of nothing;
  /// unless the person switched notifications off.
  Future<void> _bringForward(ProjectRequest request) async {
    final WindowPort window = _ports.window;
    await window.reveal();
    if (window.raisesItself ||
        !mounted ||
        !ref.read(notificationsEnabledProvider)) {
      return;
    }
    final AppLocalizations l10n = context.l10n;
    await _ports.notifications.announce(
      l10n.startAppRequestNotice,
      request.path.isEmpty
          ? l10n.startAppRequestNoticePlain
          : l10n.startAppRequestNoticeFolder(
              plainNotificationText(request.path),
            ),
    );
  }

  Future<void> _seed() async {
    if (!mounted) {
      return;
    }
    // Only the connection, deliberately not the queue: what the app holds at
    // this moment is nothing, and nothing is not the same as an empty queue.
    // `Subscribe` starts "from now on", so the daemon may well be holding
    // three requests the app has not heard of yet; the resync of the first
    // connection answers with the real queue, and that answer is what the
    // tray waits for (`backlog/CONVENTIONS.md` 4.19).
    _attention.connectionChanged(connected: ref.read(linkLiveProvider));
    final SessionsBoard board = ref.read(sessionStatusProvider);
    _attention.sessionsChanged(
      counted: board.capable,
      sums: board.current ? board.daemon : null,
    );
    ref.read(liveSessionsProvider.notifier).set(board.live);
    _push(ref.read(attentionProvider));
    final Diagnostic? missing = await _ports.tray.start();
    if (missing == null || !mounted) {
      return;
    }
    if (TrayDiagnostics.concernsNotifications(missing)) {
      // Wer `ui.notifications` abgeschaltet hat, vermisst nichts. Bis die
      // Konfiguration da ist, gilt der Schalter als an, das sagt also noch
      // nichts: Der Hinweis wartet auf eine Antwort des Daemons, und wird der
      // Schalter später eingeschaltet, kommt er dann (HUM-373).
      ref.listenManual(configProvider, (
        AsyncValue<ConfigValues>? previous,
        AsyncValue<ConfigValues> next,
      ) {
        if (next.hasValue && ref.read(notificationsEnabledProvider)) {
          _showMissing(missing);
        }
      }, fireImmediately: true);
      return;
    }
    _showMissing(missing);
  }

  /// Einmal geschlossen heißt für immer geschlossen, auch über einen Neustart
  /// hinweg (HUM-276). Erkannt wird das fehlende Tray trotzdem; nur das Banner
  /// bleibt weg.
  void _showMissing(Diagnostic missing) {
    if (!ref.read(dismissedNoticesProvider).contains(missing.code)) {
      ref.read(attentionNoticeProvider.notifier).showOnce(missing);
    }
  }

  void _push(AttentionState state) {
    if (!mounted) {
      return;
    }
    final AppLocalizations l10n = context.l10n;
    final TrayFace face = trayFace(l10n, state);
    if (face != _face) {
      _face = face;
      unawaited(_ports.tray.show(face));
    }
    final String title = windowTitle(l10n, state);
    if (title != _title) {
      _title = title;
      unawaited(_ports.window.setTitle(title));
    }
    final HeldNotice? notice = state.notice;
    if (notice == null) {
      if (_posted != 0) {
        _posted = 0;
        unawaited(_ports.notifications.withdraw());
      }
      return;
    }
    if (notice.serial != _posted) {
      _posted = notice.serial;
      unawaited(_ports.notifications.post(notificationFor(l10n, notice)));
    }
  }

  Future<void> _command(TrayCommand command) async {
    switch (command) {
      case TrayCommand.show:
        // A click on the icon points at no request in particular, so the
        // selection stays where the person left it.
        await _reveal();
      case TrayCommand.startWindow:
        // Die Sitzung läuft weiter und steht im Startfenster unter „Läuft";
        // nur die Ansicht wechselt (#149, ADR-0024 Punkt 5).
        ref.read(sessionViewProvider.notifier).detach();
        await _ports.window.reveal();
      case TrayCommand.quit:
        // The cleanup comes first, because what follows it does not return:
        // `quit` destroys the window, and the two D-Bus connections and the
        // bus name would stay open behind it. The `dbus` package says of its
        // own client that a process which leaves one open may not end at all.
        await _ports.dispose();
        await _ports.window.quit();
    }
  }

  /// Answers a press, for the request the message named and no other.
  ///
  /// The request comes out of the action key, so a press on a popup the
  /// server never replaced is answered for the request that popup was about.
  /// An answer for a request the queue no longer holds is not swallowed: it
  /// gets the registered `IPC_003` and the window, because a button that does
  /// nothing and says nothing is worse than one that refuses out loud.
  Future<void> _action(NotificationAnswer answer) async {
    switch (answer.kind) {
      case NotificationActionKind.show:
        _attention.notificationAnswered();
        if (!ref.read(flowsProvider).containsKey(answer.flowId)) {
          ref
              .read(attentionNoticeProvider.notifier)
              .show(TrayDiagnostics.decidedAlready(answer.flowId));
        }
        await _reveal(answer.flowId);
      case NotificationActionKind.allow:
        await _decide(answer.flowId, const Decision.allow());
      case NotificationActionKind.block:
        await _decide(answer.flowId, const Decision.block());
    }
  }

  /// Decides the request the message named, and only that one.
  ///
  /// A message can outlive what it names, and what it names can change under
  /// it. Three things are therefore checked against the world as it is now,
  /// not against the world the message was worded from:
  ///
  /// * The connection is gone. A message outlives it: the notice is
  ///   withdrawn when the queue empties, but `withdraw` is one unawaited call
  ///   over a bus that may itself have gone away, and a press in the same
  ///   instant arrives anyway. Nothing is sent, because the send would end in
  ///   the error card of the action bar -- inside the frozen sections, behind
  ///   an [AbsorbPointer], possibly on a section nobody is looking at. The
  ///   refusal is stated the way [TrayDiagnostics.decidedAlready] states its
  ///   own, in the notice slot above the snapshot, and the window comes
  ///   forward so it can be read.
  /// * The request has left the queue. Nothing is decided in its place -- the
  ///   window comes forward with the registered `IPC_003` instead, because
  ///   deciding whatever moved to the top meanwhile would be a decision
  ///   nobody took.
  /// * The request has acquired a finding since the message went out.
  ///   Analysis and hold are two events and the second can follow the first,
  ///   so a message that offered `Allow` can still be standing when the
  ///   finding arrives. The button does not send it; sending a request that
  ///   carries a secret asks for the held confirmation and a sentence naming
  ///   what goes where (`docs/UX.md` 4.7), and neither fits in a message.
  /// * The request opens a WebSocket connection, or its request could not be
  ///   read (HUM-058, row 11, review). The card warns that an allow lets the
  ///   connection run on, recorded but no longer held, and a message cannot
  ///   say that. The detail is asked for at the press, and only a request
  ///   that demonstrably asks for no upgrade is allowed from here; anything
  ///   else brings the window forward on the request, the same way a finding
  ///   does. The same rule holds in the window: no allow before the detail
  ///   (`InterceptDecision.allow`).
  Future<void> _decide(FlowId id, Decision decision) async {
    if (!ref.read(linkLiveProvider)) {
      _attention.notificationAnswered();
      ref
          .read(attentionNoticeProvider.notifier)
          .show(TrayDiagnostics.linkDown(id));
      await _reveal(id);
      return;
    }
    final Flow? flow = ref.read(flowsProvider)[id];
    if (flow == null || !flow.isHeld) {
      ref
          .read(attentionNoticeProvider.notifier)
          .show(TrayDiagnostics.decidedAlready(id));
      await _reveal();
      return;
    }
    if (decision is DecisionAllow && flow.findingCount > 0) {
      _attention.notificationAnswered();
      ref
          .read(attentionNoticeProvider.notifier)
          .show(TrayDiagnostics.findingsNeedTheWindow(id, flow.findingCount));
      await _reveal(id);
      return;
    }
    // Während einer Störung der Aufzeichnung hält die erste Freigabe der
    // Sitzung an der Pause, die sagt, dass nichts davon in der History landet
    // (HUM-250). Eine Meldung kann sie nicht zeigen: Das Fenster kommt auf
    // der Anfrage nach vorn, mit der Pause schon offen.
    if (decision is DecisionAllow && await _pausedForRecorder(id)) {
      return;
    }
    final AllowHold? hold = decision is DecisionAllow
        ? await _holdOf(id)
        : null;
    if (hold != null) {
      if (!mounted) {
        return;
      }
      _attention.notificationAnswered();
      // Der Grund wählt den Satz: Ein Detail, das nicht kam oder ohne
      // Kopfzeilen kam, ist kein WebSocket (Review).
      ref
          .read(attentionNoticeProvider.notifier)
          .show(
            hold == AllowHold.upgrade
                ? TrayDiagnostics.connectionNeedsTheWindow(id)
                : TrayDiagnostics.detailNeedsTheWindow(id),
          );
      await _reveal(id);
      return;
    }
    if (!mounted) {
      return;
    }
    // Während das Detail unterwegs war, kann die Anfrage entschieden oder die
    // Verbindung gerissen sein; dann gilt, was oben für diese Fälle steht.
    if (!ref.read(linkLiveProvider) ||
        !(ref.read(flowsProvider)[id]?.isHeld ?? false)) {
      ref
          .read(attentionNoticeProvider.notifier)
          .show(TrayDiagnostics.decidedAlready(id));
      await _reveal();
      return;
    }
    // Die Störung kann begonnen haben, während das Detail unterwegs war;
    // dann gilt, was oben für sie steht (HUM-250, Review).
    if (decision is DecisionAllow && await _pausedForRecorder(id)) {
      return;
    }
    _attention.notificationAnswered();
    // No `reveal`: answering from the message is the whole point, and the
    // window stays where it is (HUM-034 acceptance).
    await ref
        .read(interceptDecisionProvider.notifier)
        .send(id, decision, flow: flow);
  }

  /// True, after bringing the window forward on [id] with the recorder pause
  /// open, while the recording is disrupted and this session has not
  /// confirmed that yet (HUM-250). A message cannot show the pause.
  Future<bool> _pausedForRecorder(FlowId id) async {
    if (!ref.read(recorderPauseProvider.notifier).owed) {
      return false;
    }
    _attention.notificationAnswered();
    await _reveal(id);
    if (mounted) {
      ref
          .read(recorderPauseProvider.notifier)
          .open(
            // Der Freibrief geht mit, damit genau diese Freigabe nach der
            // Bestätigung nicht ein zweites Mal anhält (HUM-269, Review).
            (RecorderBypass bypass) => ref
                .read(interceptDecisionProvider.notifier)
                .allow(bypass: bypass),
          );
    }
    return true;
  }

  /// Why the request [id] may not be allowed from here, or null when it may.
  ///
  /// Null when the detail of [id] suffices for an allow from here
  /// ([detailSufficesForAllow] without a card): readable, with its headers,
  /// and asking for no protocol upgrade. False for a WebSocket, for a detail
  /// without headers and for one that did not arrive within
  /// [batchDetailTimeout].
  Future<AllowHold?> _holdOf(FlowId id) async {
    FlowDetail? detail;
    try {
      detail = await ref
          .read(daemonClientProvider)
          .getFlow(id)
          .timeout(batchDetailTimeout);
    } on Object {
      detail = null;
    }
    return allowHoldOf(detail, cardSeen: false);
  }

  /// Brings the window forward, on [id] when one is named.
  Future<void> _reveal([FlowId? id]) async {
    await _ports.window.reveal();
    if (!mounted) {
      return;
    }
    ref.read(navigationProvider.notifier).go(Section.intercept);
    if (id != null && ref.read(flowsProvider).containsKey(id)) {
      ref.read(selectedFlowIdProvider.notifier).select(id);
    }
  }
}
