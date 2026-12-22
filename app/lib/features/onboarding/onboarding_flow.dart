/// The first-run flow as five screens (GitHub #190, item O.1 of #86).
///
/// [OnboardingFlow] draws the screen [OnboardingView.step] names and hands
/// every choice to [OnboardingCallbacks]. No provider, no request to the
/// background service and no route live here: `onboardingViewOf` (#231)
/// builds the view from the answer of the background service, and
/// `OnboardingGate` (#234) wires the callbacks to `OnboardingController`.
library;

import 'package:flutter/widgets.dart';

import 'onboarding_callbacks.dart';
import 'onboarding_view.dart';
import 'widgets/agents_screen.dart';
import 'widgets/install_screen.dart';
import 'widgets/isolation_screen.dart';
import 'widgets/ready_screen.dart';
import 'widgets/welcome_screen.dart';

export 'onboarding_callbacks.dart';
export 'onboarding_view.dart';

/// The screen of [view].
class OnboardingFlow extends StatelessWidget {
  /// Creates the flow.
  const OnboardingFlow({
    required this.view,
    this.callbacks = const OnboardingCallbacks(),
    super.key,
  });

  /// What to show.
  final OnboardingView view;

  /// What the person does.
  final OnboardingCallbacks callbacks;

  @override
  Widget build(BuildContext context) => switch (view.step) {
    OnboardingStep.welcome => WelcomeScreen(callbacks: callbacks),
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
