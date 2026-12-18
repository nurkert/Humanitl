/// The one calm line a refused step of the first-run flow leaves on the
/// screen it brought back (GitHub #234): no card, no banner, no code.
///
/// Since #238 the line speaks the language of the interface: the title and
/// the generic cause of the finding from ARB, and the daemon's own sentence,
/// which is English, only behind the quiet "Details" of the isolation cards
/// (#232). The failed row of the install screen says its cause the same way.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/details_disclosure.dart';
import '../../../core/ui/diagnostic_reason_text.dart';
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
    return Padding(
      padding: EdgeInsets.only(bottom: tokens.spacing.x4),
      child: OnboardingReason(
        diagnostic: refusal,
        keyName: 'onboarding-refusal',
        style: tokens.typography.ui13,
      ),
    );
  }
}

/// Title and cause of [diagnostic] in the person's language, with the
/// daemon's own sentence folded behind "Details".
///
/// Keys: the cause is `<keyName>`, the title `<keyName>-title`, and the
/// toggle and the opened sentence follow [DetailsDisclosure] with
/// `<keyName>` as their prefix. What it shows decides
/// [DiagnosticReasonText], which the start window's failure card shares.
class OnboardingReason extends StatelessWidget {
  /// Creates the reason for [diagnostic].
  const OnboardingReason({
    required this.diagnostic,
    required this.keyName,
    required this.style,
    super.key,
  });

  /// What the background service said.
  final Diagnostic diagnostic;

  /// The key of the cause and the start of the other keys.
  final String keyName;

  /// The size of the text; the title takes it in medium weight.
  final TextStyle style;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final DiagnosticReasonText text = DiagnosticReasonText.of(
      diagnostic,
      context.l10n,
    );
    final String? sentence = text.sentence;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        Semantics(
          liveRegion: true,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              Text(
                text.title,
                key: ValueKey<String>('$keyName-title'),
                style: style.medium.tinted(tokens.colors.fg1),
              ),
              if (text.cause.isNotEmpty)
                Padding(
                  padding: EdgeInsets.only(top: tokens.spacing.x1),
                  child: Text(
                    text.cause,
                    key: ValueKey<String>(keyName),
                    style: style.tinted(tokens.colors.fg1),
                  ),
                ),
            ],
          ),
        ),
        if (sentence != null)
          DetailsDisclosure(keyPrefix: keyName, lines: <String>[sentence]),
      ],
    );
  }
}
