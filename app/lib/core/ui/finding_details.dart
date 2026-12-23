/// The technical part of a finding behind "Details" (GitHub #317): what a
/// surface with plain words keeps out of sight until somebody asks.
///
/// Lives in `core/ui` because the setup, the welcome of the first-run flow and
/// the start of the background service all show findings this way, and no
/// feature imports another one (ARCHITECTURE 5).
library;

import 'package:flutter/widgets.dart';

import '../../l10n/l10n.dart';
import '../body/body_span.dart';
import '../domain/domain.dart';
import 'details_disclosure.dart';
import 'diagnostic_reason_text.dart';
import 'diagnostic_severity.dart';

/// Code, severity, the measured sentence with its path, and the
/// documentation of [diagnostic], behind "Details".
class FindingDetails extends StatelessWidget {
  /// Creates the details of [diagnostic] about [subject].
  const FindingDetails({
    required this.diagnostic,
    required this.subject,
    this.keyPrefix,
    this.also = const <String>[],
    this.action,
    super.key,
  });

  /// The finding.
  final Diagnostic diagnostic;

  /// What "Details" is about, for its name.
  final String subject;

  /// The start of the keys; null names them after the code.
  final String? keyPrefix;

  /// More lines at the end.
  final List<String> also;

  /// What stands under the lines, such as a command to copy.
  final Widget? action;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = context.l10n;
    final String? sentence = DiagnosticReasonText.of(diagnostic, l10n).sentence;
    final String? docs = diagnostic.docsUrl;
    return DetailsDisclosure(
      keyPrefix: keyPrefix ?? 'setup-finding-${diagnostic.code}',
      subject: subject,
      // Sätze und Ausgaben anderer Programme: Steuerzeichen werden sichtbar
      // ersetzt.
      lines: <String>[
        '${diagnostic.code} · ${severityLabel(l10n, diagnostic.severity)}',
        if (sentence != null) sanitizeBodyText(sentence),
        if (docs != null && docs.isNotEmpty) sanitizeBodyText(docs),
        for (final String line in also) sanitizeBodyText(line),
      ],
      more: action,
    );
  }
}
