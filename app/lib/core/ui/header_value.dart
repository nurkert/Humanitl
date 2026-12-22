/// The value of a header, with the length of what the background service hides
/// in it (GitHub #312).
///
/// Behind the dots can be something else than a credential: whoever writes the
/// request chooses the value. So every place that shows the dots says how much
/// they stand for, and an unusual amount says so in words and colour.
library;

import 'package:flutter/widgets.dart';

import '../../l10n/l10n.dart';
import '../domain/domain.dart';
import 'ui.dart';

/// Shows the value of [header], followed by the length of its hidden part.
class HeaderValue extends StatelessWidget {
  /// Creates the value; [text] replaces [Header.text] while the caller covers
  /// it.
  const HeaderValue(this.header, {this.text, super.key});

  /// The header whose value is shown.
  final Header header;

  /// What stands in place of the value, or null for the value itself.
  final String? text;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final TextStyle style = tokens.typography.mono12.tinted(tokens.colors.fg0);
    final String value = text ?? header.text;
    if (header.hiddenLength == 0) {
      return Text(value, style: style);
    }
    final AppLocalizations l10n = context.l10n;
    return Text.rich(
      TextSpan(
        text: '$value ',
        children: <InlineSpan>[
          TextSpan(
            text: header.hiddenUnusual
                ? l10n.headerHiddenLengthUnusual(header.hiddenLength)
                : l10n.headerHiddenLength(header.hiddenLength),
            style: tokens.typography.ui12.tinted(
              header.hiddenUnusual
                  ? tokens.colors.warningText
                  : tokens.colors.fg1,
            ),
          ),
        ],
      ),
      style: style,
    );
  }
}
