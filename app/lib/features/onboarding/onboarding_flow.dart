/// The first-run flow as five screens (GitHub #190, item O.1 of #86).
///
/// [OnboardingFlow] draws the screen [OnboardingView.step] names and hands
/// every choice to [OnboardingCallbacks]. No provider, no request to the
/// background service and no route live here: `onboardingViewOf` (#231)
/// builds the view from the answer of the background service, and
/// `OnboardingGate` (#234) wires the callbacks to `OnboardingController`.
library;

import 'package:flutter/widgets.dart';

import '../../core/ui/ascii_fist/ascii_fist.dart';
import '../../core/ui/stage/stage.dart';
import '../../core/ui/stage/stage_steps.dart';
import '../../core/ui/stage/stage_waiting.dart';
import '../../l10n/l10n.dart';
import 'onboarding_step_name.dart';
import 'onboarding_callbacks.dart';
import 'onboarding_view.dart';
import 'widgets/agents_screen.dart';
import 'widgets/install_screen.dart';
import 'widgets/isolation_screen.dart';
import 'widgets/ready_screen.dart';
import 'widgets/welcome_screen.dart';

export 'onboarding_callbacks.dart';
export 'onboarding_view.dart';

/// The screen of [view] on its stage.
class OnboardingFlow extends StatelessWidget {
  /// Creates the flow.
  const OnboardingFlow({
    required this.view,
    this.callbacks = const OnboardingCallbacks(),
    this.fistRenderer = isolateFistRenderer,
    super.key,
  });

  /// What to show.
  final OnboardingView view;

  /// What the person does.
  final OnboardingCallbacks callbacks;

  /// Computes the pictures of the fist behind the stage; a test passes its
  /// own, because an isolate needs real time.
  final FistRenderer fistRenderer;

  @override
  Widget build(BuildContext context) => GuidedStage(
    steps: StageSteps(
      steps: <({String id, String name})>[
        for (final OnboardingStep step in OnboardingStep.values)
          (id: step.name, name: onboardingStepName(context.l10n, step)),
      ],
      current: view.step.index,
    ),
    fistInColumn: view.step == OnboardingStep.welcome,
    fistRenderer: fistRenderer,
    child: StageWaiting(waiting: view.waiting, child: _screen()),
  );

  Widget _screen() => switch (view.step) {
    OnboardingStep.welcome => WelcomeScreen(
      callbacks: callbacks,
      busy: view.busy,
      serviceStart: view.serviceStart,
      waiting: view.waiting,
    ),
    OnboardingStep.isolation => IsolationScreen(
      isolation: view.isolation,
      callbacks: callbacks,
      refusal: view.refusal,
      blocked: view.levelBlocked,
      busy: view.busy,
    ),
    OnboardingStep.agents => AgentsScreen(view: view, callbacks: callbacks),
    OnboardingStep.install => InstallScreen(view: view, callbacks: callbacks),
    OnboardingStep.ready => ReadyScreen(view: view, callbacks: callbacks),
  };
}
