/// The welcome before the background service runs (GitHub #317): the first
/// screen of the flow, whose two actions start the service first.
///
/// What the person chose is kept until the service answers: "Set up" then
/// goes straight to the isolation question, "Skip" straight to the start
/// window. Whether this computer was set up before only the service knows;
/// the app remembers its last answer, to know which screen to show while
/// nothing answers.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/domain/domain.dart';
import '../../core/ui/service_start.dart';
import '../../core/ui/ui_scale.dart';
import '../../core/ui_state/ui_state_file.dart';
import 'onboarding_flow.dart';

/// The key in `ui-state.json`: whether the flow was finished, as the service
/// last answered.
const String onboardingFinishedKey = 'onboarding.finished';

/// Whether this computer was set up before, as far as the app remembers.
///
/// The last answer of the service decides. Without one, any other entry says
/// that somebody worked with an app from before it kept the answer. The size
/// of the interface does not count: it can be changed on the welcome.
final Provider<bool> knownComputerProvider = Provider<bool>((Ref ref) {
  final Map<String, Object?> kept = ref.watch(uiStateFileProvider).read();
  return switch (kept[onboardingFinishedKey]) {
    final bool finished => finished,
    _ => kept.keys.any(
      (String key) => key != onboardingFinishedKey && key != uiScaleKey,
    ),
  };
});

/// Keeps what the service answered.
void rememberAnswer(WidgetRef ref, OnboardingStatus answer) {
  final UiStateFile store = ref.read(uiStateFileProvider);
  final bool finished = answer.finished != null;
  if (store.read()[onboardingFinishedKey] != finished) {
    store.setValue(onboardingFinishedKey, finished);
  }
}

/// What the person chose on the welcome.
enum ColdChoice {
  /// "Set up".
  setUp,

  /// "Skip".
  skip,
}

/// The choice that waits for the service; null without one.
final NotifierProvider<ColdChoiceNotifier, ColdChoice?> coldChoiceProvider =
    NotifierProvider<ColdChoiceNotifier, ColdChoice?>(ColdChoiceNotifier.new);

/// The notifier behind [coldChoiceProvider].
class ColdChoiceNotifier extends Notifier<ColdChoice?> {
  @override
  ColdChoice? build() => null;

  /// Keeps [choice] and starts the service.
  void choose(ColdChoice choice) {
    state = choice;
    unawaited(ref.read(serviceStartProvider.notifier).start());
  }

  /// The choice, which counts once.
  ColdChoice? take() {
    final ColdChoice? choice = state;
    state = null;
    return choice;
  }
}

/// The welcome screen without a service behind it.
class ColdWelcome extends ConsumerWidget {
  /// Creates the screen.
  const ColdWelcome({this.connected = false, this.waiting = false, super.key});

  /// True once the service answered and its first word is on the way.
  final bool connected;

  /// True when that word takes long.
  final bool waiting;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ServiceStart start = connected
        ? const ServiceStart(running: true)
        : ref.watch(serviceStartProvider);
    final ColdChoiceNotifier choice = ref.read(coldChoiceProvider.notifier);
    return OnboardingFlow(
      view: OnboardingView(
        step: OnboardingStep.welcome,
        isolation: const OnboardingIsolation(backends: SandboxBackendList()),
        serviceStart: start,
        busy: start.running,
        waiting: waiting,
      ),
      callbacks: OnboardingCallbacks(
        onSetUp: () => choice.choose(ColdChoice.setUp),
        onSkip: () => choice.choose(ColdChoice.skip),
      ),
    );
  }
}
