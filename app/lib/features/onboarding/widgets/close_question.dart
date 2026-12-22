/// The one question before the window closes while the first-run flow still
/// installs agents (GitHub #274): what goes on without the app and what does
/// not.
library;

import 'package:flutter/widgets.dart';

import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';

/// Asks whether to close the app.
class CloseQuestion extends StatelessWidget {
  /// Creates the question for the installs that are open.
  const CloseQuestion({
    required this.waiting,
    required this.last,
    this.running,
    required this.onStay,
    required this.onClose,
    super.key,
  });

  /// The agent whose install runs, by name.
  final String? running;

  /// Whether further installs follow while the app is open.
  final bool waiting;

  /// Whether the flow does not show again: its last screen, and after it.
  final bool last;

  /// "Keep open", also `Esc` and a click beside the question.
  final VoidCallback onStay;

  /// "Close".
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final List<String> lines = <String>[
      if (running case final String agent) l10n.onboardingCloseRunning(agent),
      if (waiting)
        last ? l10n.onboardingCloseWaitingReady : l10n.onboardingCloseWaiting,
    ];
    return HModal(
      key: const Key('onboarding-close'),
      title: Text(l10n.onboardingCloseTitle),
      onDismiss: onStay,
      scrimSemanticsLabel: l10n.onboardingCloseStay,
      width: 480,
      actions: <Widget>[
        HButton(
          key: const Key('onboarding-close-yes'),
          variant: HButtonVariant.secondary,
          onPressed: onClose,
          child: Text(l10n.onboardingCloseYes),
        ),
        SizedBox(width: tokens.spacing.x2),
        HButton(
          key: const Key('onboarding-close-stay'),
          variant: HButtonVariant.primary,
          autofocus: true,
          onPressed: onStay,
          child: Text(l10n.onboardingCloseStay),
        ),
      ],
      child: Column(
        key: const Key('onboarding-close-body'),
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          for (final String line in lines)
            Padding(
              padding: EdgeInsets.only(
                top: identical(line, lines.first) ? 0 : tokens.spacing.x2,
              ),
              child: Text(
                line,
                style: tokens.typography.ui13.tinted(tokens.colors.fg1),
              ),
            ),
        ],
      ),
    );
  }
}
