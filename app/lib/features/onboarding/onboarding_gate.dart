/// Whether the window shows the first-run flow or the start window (GitHub
/// #234, O.4 in #86).
///
/// The background service answers (`onboardingStatusProvider`, #231):
///
/// - `finished` empty: the flow fills the window instead of the start
///   window;
/// - `finished` set: the start window;
/// - no onboarding state (an older background service, one without a
///   sandbox, `CONFIG_003`, `UNIMPLEMENTED`, `IPC_006`) or any other
///   refusal: the start window as before, without a banner.
///
/// An answer that did not come in time is asked for again once the
/// connection is back, and an empty window that lasts says that it waits
/// (GitHub #274).
///
/// "Continue without setup" (`onboardingDeferredProvider`) shows the start
/// window for this run of the app although `finished` is empty.
///
/// A walk that started stays until it ends ([OnboardingController.leave]),
/// also while the answer is read again after `finish`. While that answer is
/// read again the start window keeps standing; only the very first read
/// shows an empty window, so that a fresh machine never sees the start
/// window flash before the flow.
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/domain/domain.dart';
import '../../core/ipc/connection.dart';
import '../../core/ipc/daemon_client.dart';
import '../../core/ipc/onboarding_provider.dart';
import '../../core/ui/project_request.dart';
import '../../core/ui/stage/stage_waiting.dart';
import '../../core/ui/ui.dart';
import '../../core/ui/work_dir_picker.dart';
import 'cold_welcome.dart';
import 'onboarding_controller.dart';
import 'onboarding_flow.dart';
import 'onboarding_runs.dart';
import 'onboarding_session.dart';
import 'widgets/close_question.dart';

/// The flow or [child], the start window.
class OnboardingGate extends ConsumerWidget {
  /// Creates the gate in front of [child].
  const OnboardingGate({required this.child, this.onCloseWindow, super.key});

  /// The start window.
  final Widget child;

  /// Closes the window, once the person confirmed it.
  final VoidCallback? onCloseWindow;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final OnboardingSession? session = ref.watch(onboardingControllerProvider);
    final AsyncValue<OnboardingStatus?> status = ref.watch(
      onboardingStatusProvider,
    );
    if (session != null) {
      return OnboardingHost(session: session, onCloseWindow: onCloseWindow);
    }
    // „Ohne Einrichtung weiter": bis zum nächsten Start der Anwendung das
    // Startfenster.
    if (ref.watch(onboardingDeferredProvider)) {
      return child;
    }
    ref.listen<bool>(linkLiveProvider, (bool? before, bool now) {
      if (now && before == false && status.hasError) {
        ref.invalidate(onboardingStatusProvider);
      }
    });
    // „Einrichten" oder „Überspringen" ohne Dienst (GitHub #317): Die
    // Begrüßung bleibt, bis er antwortet, und kommt kein zweites Mal.
    final ColdChoice? choice = ref.watch(coldChoiceProvider);
    // Ein Fehler ist keine Antwort: Solange eine Wahl wartet, bleibt sie, und
    // die App fragt noch einmal.
    if (choice == null
        ? !status.hasValue && !status.hasError
        : status.isLoading || status.hasError) {
      return _FirstRead(
        chosen: choice != null,
        failed: status.isLoading ? null : status.error,
        onAgain: () => ref.invalidate(onboardingStatusProvider),
        onGiveUp: () => ref.read(coldChoiceProvider.notifier).take(),
      );
    }
    final OnboardingStatus? answer = status.isLoading ? null : status.value;
    if (answer != null) {
      rememberAnswer(ref, answer);
    }
    if (answer != null && answer.finished == null) {
      // Der Gang beginnt nach diesem Bild: ein Provider wird nicht während
      // eines Builds geschrieben.
      unawaited(
        Future<void>.microtask(() {
          if (context.mounted) {
            ref
                .read(onboardingControllerProvider.notifier)
                .begin(
                  answer,
                  choice: ref.read(coldChoiceProvider.notifier).take(),
                );
          }
        }),
      );
      if (choice == ColdChoice.skip) {
        return const ColdWelcome(connected: true);
      }
      return OnboardingHost(
        session: ref
            .read(onboardingControllerProvider.notifier)
            .first(answer, choice: choice),
        onCloseWindow: onCloseWindow,
      );
    }
    if (choice != null) {
      unawaited(
        Future<void>.microtask(() {
          if (context.mounted) {
            ref.read(coldChoiceProvider.notifier).take();
          }
        }),
      );
    }
    return child;
  }
}

/// How many refusals in a row the welcome waits out.
const int _refusalsBorne = 3;

/// The window before the first answer: empty, or the welcome somebody already
/// [chosen] on, and after a while the word that the app waits.
class _FirstRead extends StatefulWidget {
  const _FirstRead({
    required this.chosen,
    required this.onAgain,
    required this.onGiveUp,
    this.failed,
  });

  final bool chosen;

  /// What the last read failed with; null while one goes.
  final Object? failed;

  /// Reads again.
  final VoidCallback onAgain;

  /// Goes on without the flow: the service answers and keeps refusing.
  final VoidCallback onGiveUp;

  @override
  State<_FirstRead> createState() => _FirstReadState();
}

class _FirstReadState extends State<_FirstRead> {
  bool _late = false;
  late final Timer _timer = Timer(onboardingLateAfter, () {
    setState(() => _late = true);
  });

  Timer? _again;

  /// How often the service refused in a row.
  int _refusals = 0;

  @override
  void initState() {
    super.initState();
    _timer;
    _askAgain();
  }

  @override
  void didUpdateWidget(_FirstRead old) {
    super.didUpdateWidget(old);
    // Nach Ablauf der Uhr ist jeder Fehler ein neuer, auch derselbe.
    if (!(_again?.isActive ?? false)) {
      _askAgain();
    }
  }

  /// Without an answer the app asks until there is one. A refusal may pass
  /// as well while the service starts; one that stays leads to the start
  /// window, which works without the flow.
  void _askAgain() {
    final Object? failed = widget.failed;
    if (!widget.chosen || failed == null) {
      return;
    }
    final bool lost =
        failed is DaemonException && connectionLost(failed.diagnostic);
    _refusals = lost ? 0 : _refusals + 1;
    _again = Timer(
      lost ? onboardingPollInterval : onboardingRefusedInterval,
      _refusals > _refusalsBorne ? widget.onGiveUp : widget.onAgain,
    );
  }

  @override
  void dispose() {
    _timer.cancel();
    _again?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.chosen
      ? ColdWelcome(connected: true, waiting: _late || _again != null)
      : ColoredBox(
          color: HTheme.of(context).colors.bg0,
          child: _late ? const Center(child: StageWaitingLine()) : null,
        );
}

/// The flow of [session], every choice wired to [OnboardingController].
class OnboardingHost extends ConsumerStatefulWidget {
  /// Creates the host.
  const OnboardingHost({required this.session, this.onCloseWindow, super.key});

  /// The walk to show.
  final OnboardingSession session;

  /// See [OnboardingGate.onCloseWindow].
  final VoidCallback? onCloseWindow;

  @override
  ConsumerState<OnboardingHost> createState() => _OnboardingHostState();
}

class _OnboardingHostState extends ConsumerState<OnboardingHost> {
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(
      onResume: () => ref.read(onboardingControllerProvider.notifier).look(),
    );
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final OnboardingSession session = widget.session;
    final OnboardingController flow = ref.read(
      onboardingControllerProvider.notifier,
    );
    // Steht die Verbindung wieder, nimmt der vierte Bildschirm den laufenden
    // Lauf aus der Antwort auf.
    ref.listen<bool>(linkLiveProvider, (bool? before, bool now) {
      if (now && before == false) {
        flow.resume();
      }
    });
    final bool afterFinish = session.finished;
    // Steht die Verbindung nicht, sagt es das Banner darüber.
    final OnboardingView view = ref.watch(linkLiveProvider)
        ? session.view
        : session.copyWith(waiting: false).view;
    final Widget screen = ColoredBox(
      isAntiAlias: false,
      color: HTheme.of(context).colors.bg0,
      child: OnboardingFlow(
        view: view,
        callbacks: OnboardingCallbacks(
          onSetUp: flow.setUp,
          onSkip: () => unawaited(flow.skip()),
          onBack: afterFinish && session.step == OnboardingStep.ready
              ? null
              : flow.back,
          onContinue: () => unawaited(flow.next()),
          onChooseLevel: flow.chooseLevel,
          onUseAgent: flow.useAgent,
          onAgentSource: flow.agentSource,
          onContinueInstalling: flow.continueInstalling,
          onChooseAgents: flow.chooseAgents,
          onRetry: flow.retry,
          onSkipAgent: flow.skipAgent,
          onSignInLater: flow.later,
          onSubmitSignIn: flow.submitSignIn,
          onSignInAgain: flow.signInAgain,
          onOpenSignInPage: (String agent) =>
              unawaited(flow.openSignInPage(agent)),
          onOpenFolder: () => unawaited(_openFolder(ref, flow)),
          onCopyCommand: (String command) =>
              unawaited(Clipboard.setData(ClipboardData(text: command))),
          onContinueWithout: flow.continueWithout,
          onChooseUpdates: (AgentUpdatesMode mode) =>
              unawaited(flow.chooseUpdates(mode)),
        ),
      ),
    );
    return Stack(
      fit: StackFit.expand,
      children: <Widget>[
        screen,
        if (session.closing)
          CloseQuestion(
            running: view.installing,
            waiting: view.installsFollow,
            last: view.step == OnboardingStep.ready,
            onStay: flow.stayOpen,
            onClose: () => widget.onCloseWindow?.call(),
          ),
      ],
    );
  }

  /// "Open a folder": the folder dialog of the start window; the chosen
  /// folder goes to the start window as a request, which opens it there
  /// (HUM-539). A cancelled dialog leads to the start window too.
  static Future<void> _openFolder(
    WidgetRef ref,
    OnboardingController flow,
  ) async {
    final ProjectRequestNotifier requests = ref.read(
      projectRequestProvider.notifier,
    );
    final bool asked = await chooseWorkDir(ref, requests.open);
    if (asked && ref.context.mounted) {
      flow.leave();
    }
  }
}
