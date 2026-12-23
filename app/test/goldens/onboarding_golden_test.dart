// Goldens der Erstlauf-Strecke (GitHub #190): die fünf Bildschirme mit
// Beispieldaten, in jedem Zustand, den die Spezifikation nennt. Bildschirm 2
// unter Linux ohne und mit dem eigenen Kernel und auf einem Mac, Bildschirm 3
// ohne gefundenen Agenten, mit einem gefundenen (und einem angehakten, damit
// das Bild zeigt, was eine Installation sagt) und auf einem Mac, Bildschirm 4
// mitten in der Installation, mit einer gescheiterten Zeile (mit „Try
// again" und „Skip this agent", GitHub #229), mit offener
// Anmeldung in jeder ihrer drei Formen und mit allen bereit. Jeder Schritt
// bei 900×640, 1280×800 und 2560×1440, einmal je Anordnung der Bühne (GitHub
// #274); ein weiterer Zustand eines Schritts bei 900×640, wo es am engsten
// ist. In den vier Varianten aus `support/golden_variants.dart`.
// Die Werte stehen in `features/onboarding/onboarding_examples.dart`, die
// auch die Widget-Tests lesen.
//
// Erneuern mit `make goldens-update`.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/features/onboarding/onboarding_flow.dart';
import 'package:humanitl/features/onboarding/widgets/close_question.dart';

import '../features/onboarding/onboarding_examples.dart';
import 'support/golden_variants.dart';
import 'support/still_fist.dart';

/// A popup: one column.
const BoxConstraints _popup = BoxConstraints.tightFor(width: 900, height: 640);

/// A window: rail and pane.
const BoxConstraints _window = BoxConstraints.tightFor(
  width: 1280,
  height: 800,
);

/// A whole screen: the framed panel.
const BoxConstraints _full = BoxConstraints.tightFor(width: 2560, height: 1440);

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
  onContinueInstalling: _none,
  onChooseAgents: _none,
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
  // Reduzierte Bewegung hält die Faust auf ihrem festen Winkel an.
  child: Builder(
    builder: (BuildContext context) => MediaQuery(
      data: MediaQuery.of(context).copyWith(disableAnimations: true),
      child: withFistModel(
        OnboardingFlow(
          view: view,
          callbacks: _callbacks,
          fistRenderer: immediateFistRenderer,
        ),
      ),
    ),
  ),
);

/// The welcome screen of the first run.
Widget welcomeScreen(GoldenVariant variant) => _screen(variant, welcome);

void main() {
  // Die Namen stehen ausgeschrieben: der Meta-Test liest sie aus dem
  // Quelltext (`golden_variants_complete_test.dart`).
  goldenVariants(
    'onboarding_welcome_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, welcome),
  );
  goldenVariants(
    'onboarding_welcome_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, welcome),
  );
  goldenVariants(
    'onboarding_welcome_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, welcome),
  );
  goldenVariants(
    'onboarding_isolation_linux_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnLinux),
  );
  goldenVariants(
    'onboarding_isolation_linux_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnLinux),
  );
  goldenVariants(
    'onboarding_isolation_linux_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnLinux),
  );
  goldenVariants(
    'onboarding_isolation_linux_kernel_900',
    constraints: _popup,
    builder: (GoldenVariant variant) =>
        _screen(variant, isolationOnLinuxKernel),
  );
  goldenVariants(
    'onboarding_isolation_linux_kernel_1280',
    constraints: _window,
    builder: (GoldenVariant variant) =>
        _screen(variant, isolationOnLinuxKernel),
  );
  goldenVariants(
    'onboarding_isolation_linux_kernel_2560',
    constraints: _full,
    builder: (GoldenVariant variant) =>
        _screen(variant, isolationOnLinuxKernel),
  );
  goldenVariants(
    'onboarding_isolation_macos_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnMacos),
  );
  goldenVariants(
    'onboarding_isolation_macos_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnMacos),
  );
  goldenVariants(
    'onboarding_isolation_macos_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnMacos),
  );
  goldenVariants(
    'onboarding_agents_none_found_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, agentsNoneFound),
  );
  goldenVariants(
    'onboarding_agents_none_found_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, agentsNoneFound),
  );
  goldenVariants(
    'onboarding_agents_none_found_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, agentsNoneFound),
  );
  goldenVariants(
    'onboarding_agents_one_found_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, agentsOneFound),
  );
  goldenVariants(
    'onboarding_agents_one_found_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, agentsOneFound),
  );
  goldenVariants(
    'onboarding_agents_one_found_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, agentsOneFound),
  );
  goldenVariants(
    'onboarding_agents_macos_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, agentsOnMacos),
  );
  goldenVariants(
    'onboarding_agents_macos_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, agentsOnMacos),
  );
  goldenVariants(
    'onboarding_agents_macos_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, agentsOnMacos),
  );
  goldenVariants(
    'onboarding_install_running_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installRunning),
  );
  goldenVariants(
    'onboarding_install_running_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, installRunning),
  );
  goldenVariants(
    'onboarding_install_running_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, installRunning),
  );
  goldenVariants(
    'onboarding_install_failed_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installFailedRow),
  );
  goldenVariants(
    'onboarding_install_failed_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, installFailedRow),
  );
  goldenVariants(
    'onboarding_install_failed_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, installFailedRow),
  );
  goldenVariants(
    'onboarding_install_sign_in_code_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installSignInCode),
  );
  goldenVariants(
    'onboarding_install_sign_in_code_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, installSignInCode),
  );
  goldenVariants(
    'onboarding_install_sign_in_code_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, installSignInCode),
  );
  goldenVariants(
    'onboarding_install_sign_in_device_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installSignInDevice),
  );
  goldenVariants(
    'onboarding_install_sign_in_device_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, installSignInDevice),
  );
  goldenVariants(
    'onboarding_install_sign_in_device_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, installSignInDevice),
  );
  goldenVariants(
    'onboarding_install_sign_in_key_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installSignInKey),
  );
  goldenVariants(
    'onboarding_install_sign_in_key_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, installSignInKey),
  );
  goldenVariants(
    'onboarding_install_sign_in_key_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, installSignInKey),
  );
  // Ein Lauf ohne Ergebnis, und was nach dem Öffnen der App wartet (#274).
  goldenVariants(
    'onboarding_install_interrupted_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installInterrupted),
  );
  goldenVariants(
    'onboarding_install_held_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, installHeld),
  );
  // GitHub #307: das Node.js dieses Rechners ist zu alt.
  goldenVariants(
    'onboarding_install_node_900',
    constraints: _popup,
    builder: (GoldenVariant variant) =>
        _screen(variant, installNode(nodeTooOld(nodePage))),
  );
  goldenVariants(
    'onboarding_install_node_1280',
    constraints: _window,
    builder: (GoldenVariant variant) =>
        _screen(variant, installNode(nodeTooOld(nodePage))),
  );
  goldenVariants(
    'onboarding_install_node_2560',
    constraints: _full,
    builder: (GoldenVariant variant) =>
        _screen(variant, installNode(nodeTooOld(nodePage))),
  );
  goldenVariants(
    'onboarding_install_ready_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installAllReady),
  );
  goldenVariants(
    'onboarding_install_ready_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, installAllReady),
  );
  goldenVariants(
    'onboarding_install_ready_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, installAllReady),
  );
  goldenVariants(
    'onboarding_ready_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, ready),
  );
  goldenVariants(
    'onboarding_ready_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, ready),
  );
  goldenVariants(
    'onboarding_ready_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, ready),
  );
  // GitHub #234: die neuen Zustände der Strecke in der App.
  goldenVariants(
    'onboarding_isolation_refused_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, isolationRefused),
  );
  goldenVariants(
    'onboarding_install_polling_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installPolling),
  );
  // GitHub #229: der Fertig-Bildschirm nennt einen ausgelassenen Agenten
  // als nicht eingerichtet.
  goldenVariants(
    'onboarding_ready_skipped_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, readySkipped),
  );
  // GitHub #223: die Frage nach Updates der Agenten auf dem
  // Fertig-Bildschirm, frei und unter einer Sperre der Firma.
  goldenVariants(
    'onboarding_ready_updates_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, readyUpdatesPicture),
  );
  goldenVariants(
    'onboarding_ready_updates_1280',
    constraints: _window,
    builder: (GoldenVariant variant) => _screen(variant, readyUpdatesPicture),
  );
  goldenVariants(
    'onboarding_ready_updates_2560',
    constraints: _full,
    builder: (GoldenVariant variant) => _screen(variant, readyUpdatesPicture),
  );
  goldenVariants(
    'onboarding_ready_updates_locked_900',
    constraints: _popup,
    builder: (GoldenVariant variant) =>
        _screen(variant, readyUpdatesLockedPicture),
  );
  // GitHub #247: the step of a running install in the interface language.
  goldenVariants(
    'onboarding_install_step_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installCheckingFiles),
  );
  // GitHub #264: a code that is being checked, and sign-ins that ended
  // without a sign-in, with the way to a new one.
  goldenVariants(
    'onboarding_install_checking_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installChecking),
  );
  goldenVariants(
    'onboarding_install_sign_in_ended_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installSignInEnded),
  );
  // GitHub #268: a code the agent rejected, with the reason and the next
  // step: the field for a correction, or a new sign-in.
  goldenVariants(
    'onboarding_install_code_rejected_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installCodeRejected),
  );
  // GitHub #274: the technical part of a level that cannot start, below the
  // cards over their full width.
  goldenVariants(
    'onboarding_isolation_details_900',
    constraints: _popup,
    pumpBeforeTest: _openDetails,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnLinux),
  );
  goldenVariants(
    'onboarding_isolation_details_1280',
    constraints: _window,
    pumpBeforeTest: _openDetails,
    builder: (GoldenVariant variant) => _screen(variant, isolationOnLinux),
  );
  // GitHub #269: the last screen without an agent, and with one put off.
  goldenVariants(
    'onboarding_ready_no_agent_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, readyNoAgent),
  );
  goldenVariants(
    'onboarding_ready_put_off_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, readyPutOff),
  );
  // GitHub #325: after a cancel in a terminal the rest waits for a click.
  goldenVariants(
    'onboarding_ready_held_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, readyHeld),
  );
  // GitHub #325: who still has to sign in, and who needs not.
  goldenVariants(
    'onboarding_ready_sign_ins_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, readySignIns),
  );
  goldenVariants(
    'onboarding_install_service_waiting_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => _screen(variant, installServiceWaiting),
  );
  goldenVariants(
    'onboarding_close_question_900',
    constraints: _popup,
    builder: (GoldenVariant variant) => goldenFrame(
      variant: variant,
      background: variant.tokens.colors.bg0,
      child: CloseQuestion(
        running: 'Codex',
        waiting: true,
        last: false,
        onStay: _none,
        onClose: _none,
      ),
    ),
  );
}

Future<void> _openDetails(WidgetTester tester) async {
  await tester.pumpAndSettle();
  await tester.tap(
    find.byKey(
      const ValueKey<String>('onboarding-isolation-kernel-details-toggle'),
    ),
  );
  await tester.pumpAndSettle();
}
