/// Screen 1 of the first-run flow (GitHub #190): the mark, the name, what
/// Humanitl does in one sentence and what follows in one line. "Set up" is
/// the primary action; skipping keeps the strict defaults, so the flow
/// never lowers a default.
library;

import 'package:flutter/widgets.dart';

import '../../../core/ui/app_mark.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'onboarding_frame.dart';

/// The welcome.
class WelcomeScreen extends StatelessWidget {
  /// Creates the screen.
  const WelcomeScreen({required this.callbacks, super.key});

  /// What the person does.
  final OnboardingCallbacks callbacks;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    return OnboardingFrame(
      step: OnboardingStep.welcome,
      onPrimary: callbacks.onSetUp,
      centered: true,
      maxWidth: 520,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          const AppMark(size: 56),
          SizedBox(height: tokens.spacing.x4),
          Semantics(
            header: true,
            child: Text(
              l10n.appTitle,
              key: const Key('onboarding-title'),
              style: tokens.typography.ui20.semibold.tinted(tokens.colors.fg0),
            ),
          ),
          SizedBox(height: tokens.spacing.x3),
          Text(
            l10n.onboardingWelcomeLead,
            key: const Key('onboarding-welcome-lead'),
            textAlign: TextAlign.center,
            style: tokens.typography.ui14.tinted(tokens.colors.fg0),
          ),
          SizedBox(height: tokens.spacing.x2),
          Text(
            l10n.onboardingWelcomeNext,
            key: const Key('onboarding-welcome-next'),
            textAlign: TextAlign.center,
            style: tokens.typography.ui13.tinted(tokens.colors.fg1),
          ),
          // Etwas Luft um die eine Hauptaktion (GitHub #232).
          SizedBox(height: tokens.spacing.x8),
          HButton(
            key: const Key('onboarding-primary'),
            variant: HButtonVariant.primary,
            size: HButtonSize.md,
            onPressed: callbacks.onSetUp,
            child: Text(l10n.onboardingSetUp),
          ),
          SizedBox(height: tokens.spacing.x4),
          HButton(
            key: const Key('onboarding-skip'),
            variant: HButtonVariant.ghost,
            onPressed: callbacks.onSkip,
            child: Text(l10n.onboardingSkip),
          ),
        ],
      ),
    );
  }
}
