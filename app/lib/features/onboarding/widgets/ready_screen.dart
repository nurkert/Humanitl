/// Screen 5 of the first-run flow (GitHub #190): what was set, and the two
/// ways to start: "Open a folder", the primary action, and the command line
/// `humanitl <agent>` to copy.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/shell_command.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'onboarding_frame.dart';

/// The end of the flow.
class ReadyScreen extends StatelessWidget {
  /// Creates the screen.
  const ReadyScreen({required this.view, required this.callbacks, super.key});

  /// What to show.
  final OnboardingView view;

  /// What the person does.
  final OnboardingCallbacks callbacks;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final IsolationLevel? level = view.isolation.chosen;
    final List<OnboardingAgent> ready = view.ready;
    final String agents = ready.map((OnboardingAgent a) => a.name).join(', ');
    // Ohne gesetzte Stufe fällt ihr Satzteil weg, statt leer dazustehen.
    final String summary = switch ((level, ready.isEmpty)) {
      (null, true) => l10n.onboardingReadyNoAgentOnly,
      (null, false) => l10n.onboardingReadyAgentsOnly(agents),
      (final IsolationLevel set, true) => l10n.onboardingReadySummaryNoAgent(
        isolationLevelName(l10n, set),
      ),
      (final IsolationLevel set, false) => l10n.onboardingReadySummary(
        isolationLevelName(l10n, set),
        agents,
      ),
    };
    final String? command = ready.isEmpty
        ? null
        : '${commandLineProgram()} ${ready.first.id}';
    return OnboardingFrame(
      step: OnboardingStep.ready,
      onPrimary: callbacks.onOpenFolder,
      onBack: callbacks.onBack,
      footer: OnboardingActions(
        onBack: callbacks.onBack,
        primary: HButton(
          key: const Key('onboarding-primary'),
          variant: HButtonVariant.primary,
          size: HButtonSize.md,
          onPressed: callbacks.onOpenFolder,
          child: Text(l10n.onboardingOpenFolder),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          OnboardingHeading(title: l10n.onboardingReadyTitle, lead: summary),
          if (command != null) ...<Widget>[
            Text(
              l10n.onboardingReadyTerminal,
              style: tokens.typography.ui12.tinted(tokens.colors.fg1),
            ),
            SizedBox(height: tokens.spacing.x2),
            DecoratedBox(
              decoration: BoxDecoration(
                color: tokens.colors.bg1,
                borderRadius: BorderRadius.circular(tokens.radii.card),
                border: Border.all(color: tokens.colors.line),
              ),
              child: Padding(
                padding: EdgeInsets.fromLTRB(
                  tokens.spacing.x3,
                  tokens.spacing.x1,
                  tokens.spacing.x1,
                  tokens.spacing.x1,
                ),
                child: Row(
                  children: <Widget>[
                    Expanded(
                      child: Text(
                        command,
                        key: const Key('onboarding-ready-command'),
                        style: tokens.typography.mono13.tinted(
                          tokens.colors.fg0,
                        ),
                      ),
                    ),
                    HButton(
                      key: const Key('onboarding-ready-copy'),
                      variant: HButtonVariant.ghost,
                      onPressed: callbacks.onCopyCommand == null
                          ? null
                          : () => callbacks.onCopyCommand!(command),
                      child: Text(l10n.onboardingReadyCopy),
                    ),
                  ],
                ),
              ),
            ),
            SizedBox(height: tokens.spacing.x5),
          ],
          Text(
            l10n.onboardingReadySettings,
            key: const Key('onboarding-ready-settings'),
            style: tokens.typography.ui12.tinted(tokens.colors.fg2),
          ),
        ],
      ),
    );
  }
}
