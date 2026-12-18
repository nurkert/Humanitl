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
/// `<keyName>` as their prefix.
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
    final OnboardingReasonText text = OnboardingReasonText.of(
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

/// What [OnboardingReason] shows, decided apart from the widget so a test
/// can check every code without building it.
class OnboardingReasonText {
  /// Creates the texts.
  const OnboardingReasonText({
    required this.title,
    required this.cause,
    this.sentence,
  });

  /// The texts of [diagnostic] in the language of [l10n].
  ///
  /// A code this build knows shows its ARB title and generic cause in every
  /// language; the daemon's sentence, where it says more, waits behind
  /// "Details", in another language than the daemon's behind the hint that
  /// it is untranslated. A code this build does not know, from a newer
  /// background service, gets a generic title and cause in the person's
  /// language, and the daemon's title and sentence wait behind "Details"
  /// the same way.
  factory OnboardingReasonText.of(
    Diagnostic diagnostic,
    AppLocalizations l10n,
  ) {
    final DiagnosticText text = DiagnosticL10n.resolve(diagnostic, l10n);
    // Gleiche Plattform wie `resolve`: beide fallen auf
    // `defaultTargetPlatform` zurück.
    final bool known = diagnosticTexts(l10n, diagnostic.code) != null;
    if (!known) {
      // Der Titel des Daemons ist nicht übersetzt und der Satz Englisch;
      // beide stehen erst hinter „Details", nie vor ihnen.
      final String words = <String>[
        diagnostic.title,
        diagnostic.why,
      ].where((String part) => part.isNotEmpty).join(': ');
      return OnboardingReasonText(
        title: l10n.onboardingReasonUnknownTitle,
        cause: l10n.onboardingReasonUnknownWhy,
        sentence: words.isEmpty ? null : untranslatedSentence(l10n, words),
      );
    }
    final String own = diagnostic.why;
    return OnboardingReasonText(
      title: text.title,
      cause: text.why,
      sentence: own.isEmpty || own == text.why
          ? null
          : untranslatedSentence(l10n, own),
    );
  }

  /// The fixed part: the ARB title of the code, else a generic one.
  final String title;

  /// The generic cause in the person's language.
  final String cause;

  /// The daemon's own sentence for "Details", or `null` when it adds
  /// nothing.
  final String? sentence;
}
