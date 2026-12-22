/// The short names of the five steps of the first-run flow (GitHub #274).
library;

import '../../l10n/l10n.dart';
import 'onboarding_view.dart';

/// The short name of [step].
String onboardingStepName(AppLocalizations l10n, OnboardingStep step) =>
    switch (step) {
      OnboardingStep.welcome => l10n.onboardingStepWelcome,
      OnboardingStep.isolation => l10n.onboardingStepIsolation,
      OnboardingStep.agents => l10n.onboardingStepAgents,
      OnboardingStep.install => l10n.onboardingInstallTitle,
      OnboardingStep.ready => l10n.onboardingStepReady,
    };
