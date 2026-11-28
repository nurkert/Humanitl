/// "Update daemon" next to the version notice of the status bar (HUM-284).
library;

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/client_providers.dart';
import '../../../core/ipc/daemon_client.dart';
import '../../../core/shortcuts/shortcut_catalog.dart';
import '../../../core/ui/hover_label.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../../sandbox/providers/sandbox_status_provider.dart';
import '../daemon_restart.dart';

/// The button that restarts a daemon of another version, or the sentence
/// that says why it cannot right now.
///
/// A restart would end the agent's work, so while a session runs the button
/// first asks, right here in the bar (HUM-367): the destructive answer is
/// never the preselected one, and only that answer stops the session. It
/// rests while a start or stop is under way or nobody knows. The window's
/// snapshot only decides what is offered; whether the restart happens is
/// decided by the daemon itself (`humanitl daemon retire-if-idle`, see
/// `daemon_restart.dart`).
/// When the daemon says a session holds it, the bar asks about the fresh
/// snapshot, also if that shows none (HUM-381): the press must not end in
/// silence. A start or stop under way, or a refresh that brings no snapshot,
/// leaves the button resting, because nobody knows then.
class DaemonRestartControl extends ConsumerStatefulWidget {
  /// Creates the control for a daemon that speaks contract minor
  /// [daemonMinor].
  const DaemonRestartControl({
    required this.daemonMinor,
    this.size = HButtonSize.bar,
    this.label,
    super.key,
  });

  /// `Info.proto_minor` of the daemon; from [daemonRetireMinor] on it knows
  /// `retire_if_idle`.
  final int daemonMinor;

  /// The size of the buttons: [HButtonSize.bar] in the status bar,
  /// [HButtonSize.sm] in a row of the settings (HUM-404).
  final HButtonSize size;

  /// The label of the button; "Update daemon" of the status bar when null.
  /// The settings say "Restart daemon": there it is not about a version.
  final String? label;

  @override
  ConsumerState<DaemonRestartControl> createState() =>
      _DaemonRestartControlState();
}

/// The stop of the sandbox, taken while the widget still lives.
typedef SandboxStatusNotifierStop = Future<void> Function();

class _DaemonRestartControlState extends ConsumerState<DaemonRestartControl> {
  /// True from the click until the restart ended, however it ended.
  bool _busy = false;

  /// True after the daemon said a session holds it, until a fresh snapshot.
  bool _held = false;

  /// True while the bar asks whether the running session may end.
  bool _asking = false;

  /// True when the daemon said busy and the question stands for that.
  bool _daemonBusy = false;

  /// The state of the sandbox the busy answer was about.
  SandboxState? _askedState;

  /// Takes the focus when the question appears: the safe answer comes first.
  final FocusNode _cancelFocus = FocusNode(debugLabel: 'restart-cancel');

  /// Who had the focus before the question, and gets it back after a cancel.
  FocusNode? _focusBefore;

  /// The sandbox the question is about: an answer ends this one or none.
  SandboxId? _askedAbout;

  /// Why the restart failed, until the next click; put into words in
  /// [build], so a change of the interface language reaches it (#140).
  CommandFailure? _failure;

  /// `Sandbox(Status)` asked afresh through [client]: true or false from the
  /// first snapshot, null when none came. It takes the client as an argument
  /// because it may run after this widget is gone.
  static Future<bool?> _askSession(DaemonClient client) async {
    try {
      await for (final SandboxUpdate update in client.sandboxStatus()) {
        if (update is SandboxUpdateStatus) {
          return agentSessionHolds(AsyncData<SandboxStatus>(update.status));
        }
      }
    } on DaemonException {
      return null;
    }
    return null;
  }

  @override
  void dispose() {
    _cancelFocus.dispose();
    super.dispose();
  }

  void _ask(SandboxId? sandbox) {
    _focusBefore = FocusManager.instance.primaryFocus;
    setState(() {
      _asking = true;
      _askedAbout = sandbox;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && (_asking || _daemonBusy)) {
        _cancelFocus.requestFocus();
      }
    });
  }

  void _cancel() {
    setState(() {
      _held = _held && !_daemonBusy;
      _asking = false;
      _daemonBusy = false;
    });
    _focusBefore?.requestFocus();
    _focusBefore = null;
  }

  Future<void> _restart() {
    final DaemonClient client = ref.read(daemonClientProvider);
    return _run(
      () => restartUserDaemon(
        ref.read(daemonRestartRunnerProvider),
        cli: ref.read(daemonCliProvider),
        daemonMinor: widget.daemonMinor,
        askSession: () => _askSession(client),
      ),
    );
  }

  Future<void> _stopAndRestart() {
    final DaemonClient client = ref.read(daemonClientProvider);
    final SandboxStatusNotifierStop stop = ref
        .read(sandboxStatusProvider.notifier)
        .stop;
    return _run(
      () => restartAfterStop(
        ref.read(daemonRestartRunnerProvider),
        stop: stop,
        cli: ref.read(daemonCliProvider),
        daemonMinor: widget.daemonMinor,
        askSession: () => _askSession(client),
      ),
      stopped: true,
    );
  }

  Future<void> _run(
    Future<DaemonRestart> Function() restart, {
    bool stopped = false,
  }) async {
    setState(() {
      _asking = false;
      _daemonBusy = false;
      _busy = true;
      _failure = null;
    });
    try {
      final DaemonRestart outcome = await restart();
      if (!mounted) {
        return;
      }
      switch (outcome) {
        case DaemonRestarted():
          break;
        case DaemonSessionHolds():
          // Der Daemon sagt besetzt, auch wenn dieses Fenster keine Sitzung
          // sieht: Ohne Antwort stünde der Knopf hier stumm (HUM-381). Beim
          // ersten Mal fragt die Leiste, ob die Sitzung enden darf.
          final SandboxStatus? before = ref.read(sandboxStatusProvider).value;
          setState(() => _held = true);
          await ref.read(sandboxStatusProvider.notifier).refresh();
          if (!mounted) {
            return;
          }
          final SandboxStatus? now = ref.read(sandboxStatusProvider).value;
          if (stopped) {
            setState(() => _failure = const SessionStillHolds());
          } else if (now != null &&
              !identical(now, before) &&
              (now.state == SandboxState.stopped ||
                  now.state == SandboxState.running)) {
            // Gefragt wird nur nach einem frischen, klaren Stand. Ein Start
            // oder Stopp läuft zu Ende, und ohne Antwort weiß niemand etwas.
            _daemonBusy = true;
            _askedState = now.state;
            _ask(now.sandboxId);
          }
        case DaemonRestartFailed(:final CommandFailure failure):
          setState(() => _failure = failure);
      }
    } finally {
      if (mounted) {
        setState(() => _busy = false);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    ref.listen<AsyncValue<SandboxStatus>>(sandboxStatusProvider, (
      AsyncValue<SandboxStatus>? previous,
      AsyncValue<SandboxStatus> next,
    ) {
      // A fresh snapshot replaces the daemon's "a session holds me".
      if (_held && next.hasValue && !identical(previous?.value, next.value)) {
        setState(() => _held = false);
      }
      // Ein anderer Stand ist eine andere Frage, auch nach `busy`.
      if (_daemonBusy &&
          next.hasValue &&
          (next.value?.sandboxId != _askedAbout ||
              next.value?.state != _askedState)) {
        setState(() => _daemonBusy = false);
      }
      // Another sandbox is another question: the answer never carries over.
      if (_asking &&
          (!agentSessionStoppable(next) ||
              next.value?.sandboxId != _askedAbout)) {
        setState(() => _asking = false);
      }
    });
    final AsyncValue<SandboxStatus> status = ref.watch(sandboxStatusProvider);
    // Without a command line the restart could not follow the stop.
    final bool stoppable =
        !_held &&
        agentSessionStoppable(status) &&
        ref.watch(daemonCliProvider) != null;
    final bool holds = !stoppable && (_held || agentSessionHolds(status));
    final bool asking =
        (_daemonBusy && ref.watch(daemonCliProvider) != null) ||
        (_asking && stoppable && status.value?.sandboxId == _askedAbout);
    final TextStyle style = tokens.typography.ui11.tinted(tokens.colors.fg1);
    final CommandFailure? failure = _failure;
    final String? line = failure == null
        ? null
        : l10n.shellStatusRestartFailed(describeCommandFailure(l10n, failure));
    // The bar is narrow, so the answer that names what is lost stands alone.
    if (asking) {
      return CallbackShortcuts(
        bindings: AppShortcut.bind<VoidCallback>(<AppShortcut, VoidCallback>{
          AppShortcut.closeLayer: _cancel,
        }),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            // Beide Antworten in der Größe der Leiste: gleich hoch, auf der
            // Grundlinie des Texts daneben, und ohne Überstand nach unten
            // (HUM-406).
            HButton(
              key: const Key('status-daemon-restart-cancel'),
              focusNode: _cancelFocus,
              variant: HButtonVariant.ghost,
              size: widget.size,
              onPressed: _cancel,
              child: Text(l10n.sandboxStopCancel),
            ),
            SizedBox(width: tokens.spacing.x1),
            Flexible(
              child: HButton(
                key: const Key('status-daemon-restart-confirm'),
                variant: HButtonVariant.ghost,
                size: widget.size,
                onPressed: _stopAndRestart,
                child: Text(
                  l10n.shellStatusRestartStopAndRestart,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(color: tokens.colors.warningText),
                ),
              ),
            ),
          ],
        ),
      );
    }
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        HButton(
          key: const Key('status-daemon-restart'),
          // Mit Rahmen: Die Leiste ist sonst Text, und das ist der eine Griff
          // in ihr (HUM-381).
          variant: HButtonVariant.secondary,
          size: widget.size,
          onPressed: holds || _busy
              ? null
              : stoppable
              ? () => _ask(status.value?.sandboxId)
              : _restart,
          child: Text(widget.label ?? l10n.shellStatusRestartDaemon),
        ),
        if (holds) ...<Widget>[
          SizedBox(width: tokens.spacing.x2),
          Flexible(
            child: Text(
              l10n.shellStatusRestartAfterSession,
              key: const Key('status-daemon-restart-blocked'),
              overflow: TextOverflow.ellipsis,
              style: style,
            ),
          ),
        ],
        if (line != null) ...<Widget>[
          SizedBox(width: tokens.spacing.x2),
          Flexible(
            // Die Zeile wird in der schmalen Leiste gekürzt, gerade auf
            // Deutsch; ganz steht sie im Hover-Label darüber (#140).
            child: HoverLabel(
              side: HoverLabelSide.above,
              label: line,
              child: Text(
                line,
                key: const Key('status-daemon-restart-failed'),
                overflow: TextOverflow.ellipsis,
                style: tokens.typography.ui11.tinted(tokens.colors.warningText),
              ),
            ),
          ),
        ],
      ],
    );
  }
}
