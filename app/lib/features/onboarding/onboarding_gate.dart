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
import '../../core/ipc/onboarding_provider.dart';
import '../../core/ui/project_request.dart';
import '../../core/ui/ui.dart';
import '../../core/ui/work_dir_picker.dart';
import 'onboarding_controller.dart';
import 'onboarding_flow.dart';
import 'onboarding_session.dart';

/// The flow or [child], the start window.
class OnboardingGate extends ConsumerWidget {
  /// Creates the gate in front of [child].
  const OnboardingGate({required this.child, super.key});

  /// The start window.
  final Widget child;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final OnboardingSession? session = ref.watch(onboardingControllerProvider);
    final AsyncValue<OnboardingStatus?> status = ref.watch(
      onboardingStatusProvider,
    );
    if (session != null) {
      return OnboardingHost(session: session);
    }
    // „Ohne Einrichtung weiter": bis zum nächsten Start der Anwendung das
    // Startfenster.
    if (ref.watch(onboardingDeferredProvider)) {
      return child;
    }
    if (!status.hasValue && !status.hasError) {
      return ColoredBox(color: HTheme.of(context).colors.bg0);
    }
    final OnboardingStatus? answer = status.isLoading ? null : status.value;
    if (answer != null && answer.finished == null) {
      // Der Gang beginnt nach diesem Bild: ein Provider wird nicht während
      // eines Builds geschrieben.
      unawaited(
        Future<void>.microtask(() {
          if (context.mounted) {
            ref.read(onboardingControllerProvider.notifier).begin(answer);
          }
        }),
      );
      return OnboardingHost(session: OnboardingSession(status: answer));
    }
    return child;
  }
}

/// The flow of [session], every choice wired to [OnboardingController].
class OnboardingHost extends ConsumerWidget {
  /// Creates the host.
  const OnboardingHost({required this.session, super.key});

  /// The walk to show.
  final OnboardingSession session;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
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
    return ColoredBox(
      color: HTheme.of(context).colors.bg0,
      child: OnboardingFlow(
        view: session.view,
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
          onRetry: flow.retry,
          onSkipAgent: flow.skipAgent,
          onSignInLater: flow.later,
          onSubmitSignIn: (String agent, String value) =>
              unawaited(flow.submitSignIn(agent, value)),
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
    await chooseWorkDir(ref, requests.open);
    if (ref.context.mounted) {
      flow.leave();
    }
  }
}
