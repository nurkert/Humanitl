/// The one calm line a refused step of the first-run flow leaves on the
/// screen it brought back (GitHub #234): no card, no banner, no code.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';

/// Why the background service refused, as one line.
class OnboardingRefusalLine extends StatelessWidget {
  /// Creates the line for [refusal].
  const OnboardingRefusalLine({required this.refusal, super.key});

  /// What the background service said.
  final Diagnostic refusal;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    // Der Satz des Hintergrunddienstes nennt, was genau scheiterte; der
    // übersetzte allgemeine Grund steht nur, wo er fehlt (wie die
    // gescheiterte Zeile der Installation).
    final String cause = refusal.why.isNotEmpty
        ? refusal.why
        : DiagnosticL10n.resolve(refusal, context.l10n).why;
    return Padding(
      padding: EdgeInsets.only(bottom: tokens.spacing.x4),
      child: Semantics(
        liveRegion: true,
        child: Text(
          cause,
          key: const Key('onboarding-refusal'),
          style: tokens.typography.ui13.tinted(tokens.colors.fg1),
        ),
      ),
    );
  }
}
