/// Title, cause and the daemon's own sentence of a finding in the language
/// of the interface (GitHub #238, shared since #248).
///
/// Die ruhigen Zeilen der Erstlauf-Strecke und die Fehlkarte der geführten
/// Einrichtung im Startfenster zeigen den übersetzten Titel und Grund und
/// legen den Satz des Hintergrunddienstes, der Englisch ist, hinter
/// „Details" (`DetailsDisclosure`). Eine Entscheidung für beide, damit ein
/// unbekannter Code überall gleich spricht.
///
/// Lebt in `core/ui`, weil mehrere Features sie brauchen und kein Feature
/// ein anderes importiert (ARCHITECTURE 5).
library;

import '../../l10n/l10n.dart';
import '../domain/domain.dart';

/// What a reason of [Diagnostic] shows, decided apart from any widget so a
/// test can check every code without building one.
class DiagnosticReasonText {
  /// Creates the texts.
  const DiagnosticReasonText({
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
  factory DiagnosticReasonText.of(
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
      return DiagnosticReasonText(
        title: l10n.onboardingReasonUnknownTitle,
        cause: l10n.onboardingReasonUnknownWhy,
        sentence: words.isEmpty ? null : untranslatedSentence(l10n, words),
      );
    }
    final String own = diagnostic.why;
    return DiagnosticReasonText(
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
