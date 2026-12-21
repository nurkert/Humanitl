// Goldens der Erstlauf-Strecke (GitHub #190): die fünf Bildschirme mit
// Beispieldaten, in jedem Zustand, den die Spezifikation nennt. Bildschirm 2
// unter Linux ohne und mit dem eigenen Kernel und auf einem Mac, Bildschirm 3
// ohne gefundenen Agenten, mit einem gefundenen (und einem angehakten, damit
// das Bild zeigt, was eine Installation sagt) und auf einem Mac, Bildschirm 4
// mitten in der Installation, mit einer gescheiterten Zeile (mit „Try
// again" und „Skip this agent", GitHub #229), mit offener
// Anmeldung in jeder ihrer drei Formen und mit allen bereit. Je bei 1000×700
// und 1440×900, in den vier Varianten aus `support/golden_variants.dart`.
// Die Werte stehen in `features/onboarding/onboarding_examples.dart`, die
// auch die Widget-Tests lesen.
//
// Erneuern mit `make goldens-update`.

import 'package:flutter/widgets.dart';
import 'package:humanitl/features/onboarding/onboarding_flow.dart';

import '../features/onboarding/onboarding_examples.dart';
import 'support/golden_variants.dart';

const BoxConstraints _small = BoxConstraints.tightFor(width: 1000, height: 700);

const BoxConstraints _large = BoxConstraints.tightFor(width: 1440, height: 900);

void _none() {}

void _one(Object? _) {}

void _two(Object? a, Object? b) {}

Future<bool> _submit(String agent, String value) async => true;

/// Every action wired to nothing, so that the buttons stand enabled.
const OnboardingCallbacks _callbacks = OnboardingCallbacks(
  onSetUp: _none,
  onSkip: _none,
  onBack: _none,
  onContinue: _none,
  onChooseLevel: _one,
  onUseAgent: _two,
  onAgentSource: _two,
  onRetry: _one,
  onSkipAgent: _one,
  onSignInLater: _one,
  onSubmitSignIn: _submit,
  onSignInAgain: _one,
  onOpenSignInPage: _one,
  onOpenFolder: _none,
  onCopyCommand: _one,
  onChooseUpdates: _one,
);

Widget _screen(GoldenVariant variant, OnboardingView view) => goldenFrame(
  variant: variant,
  background: variant.tokens.colors.bg0,
  child: OnboardingFlow(view: view, callbacks: _callbacks),
);

void main() {
  // Die Namen stehen ausgeschrieben: der Meta-Test liest sie aus dem
  // Quelltext (`golden_variants_complete_test.dart`).
  goldenVariants(
    'onboarding_welcome_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, welcome),
  );
  goldenVariants(
    'onboarding_welcome_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, welcome),
  );
  goldenVariants(
    'onboarding_isolation_linux_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnLinux),
  );
  goldenVariants(
    'onboarding_isolation_linux_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnLinux),
  );
  goldenVariants(
    'onboarding_isolation_linux_kernel_1000',
    constraints: _small,
    builder: (GoldenVariant variant) =>
        _screen(variant, isolationOnLinuxKernel),
  );
  goldenVariants(
    'onboarding_isolation_linux_kernel_1440',
    constraints: _large,
    builder: (GoldenVariant variant) =>
        _screen(variant, isolationOnLinuxKernel),
  );
  goldenVariants(
    'onboarding_isolation_macos_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnMacos),
  );
  goldenVariants(
    'onboarding_isolation_macos_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnMacos),
  );
  goldenVariants(
    'onboarding_agents_none_found_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, agentsNoneFound),
  );
  goldenVariants(
    'onboarding_agents_none_found_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, agentsNoneFound),
  );
  goldenVariants(
    'onboarding_agents_one_found_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, agentsOneFound),
  );
  goldenVariants(
    'onboarding_agents_one_found_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, agentsOneFound),
  );
  goldenVariants(
    'onboarding_agents_macos_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, agentsOnMacos),
  );
  goldenVariants(
    'onboarding_agents_macos_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, agentsOnMacos),
  );
  goldenVariants(
    'onboarding_install_running_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installRunning),
  );
  goldenVariants(
    'onboarding_install_running_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, installRunning),
  );
  goldenVariants(
    'onboarding_install_failed_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installFailedRow),
  );
  goldenVariants(
    'onboarding_install_failed_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, installFailedRow),
  );
  goldenVariants(
    'onboarding_install_sign_in_code_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installSignInCode),
  );
  goldenVariants(
    'onboarding_install_sign_in_code_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, installSignInCode),
  );
  goldenVariants(
    'onboarding_install_sign_in_device_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installSignInDevice),
  );
  goldenVariants(
    'onboarding_install_sign_in_device_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, installSignInDevice),
  );
  goldenVariants(
    'onboarding_install_sign_in_key_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installSignInKey),
  );
  goldenVariants(
    'onboarding_install_sign_in_key_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, installSignInKey),
  );
  goldenVariants(
    'onboarding_install_ready_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installAllReady),
  );
  goldenVariants(
    'onboarding_install_ready_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, installAllReady),
  );
  goldenVariants(
    'onboarding_ready_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, ready),
  );
  goldenVariants(
    'onboarding_ready_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, ready),
  );
  // GitHub #234: die neuen Zustände der Strecke in der App.
  goldenVariants(
    'onboarding_isolation_refused_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, isolationRefused),
  );
  goldenVariants(
    'onboarding_install_polling_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installPolling),
  );
  // GitHub #229: der Fertig-Bildschirm nennt einen ausgelassenen Agenten
  // als nicht eingerichtet.
  goldenVariants(
    'onboarding_ready_skipped_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, readySkipped),
  );
  // GitHub #223: die Frage nach Updates der Agenten auf dem
  // Fertig-Bildschirm, frei und unter einer Sperre der Firma.
  goldenVariants(
    'onboarding_ready_updates_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, readyUpdates),
  );
  goldenVariants(
    'onboarding_ready_updates_1440',
    constraints: _large,
    builder: (GoldenVariant variant) => _screen(variant, readyUpdates),
  );
  goldenVariants(
    'onboarding_ready_updates_locked_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, readyUpdatesLocked),
  );
  // GitHub #247: the step of a running install in the interface language.
  goldenVariants(
    'onboarding_install_step_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installCheckingFiles),
  );
  // GitHub #264: a code that is being checked, and sign-ins that ended
  // without a sign-in, with the way to a new one.
  goldenVariants(
    'onboarding_install_checking_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installChecking),
  );
  goldenVariants(
    'onboarding_install_sign_in_ended_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installSignInEnded),
  );
  // GitHub #268: a code the agent rejected, with the reason and the next
  // step: the field for a correction, or a new sign-in.
  goldenVariants(
    'onboarding_install_code_rejected_1000',
    constraints: _small,
    builder: (GoldenVariant variant) => _screen(variant, installCodeRejected),
  );
}
