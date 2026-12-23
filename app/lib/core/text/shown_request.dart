/// How a list names a waiting request on one line: method, host and path.
///
/// The three come from the agent. A method may be any token of any length,
/// and a path may carry characters that turn the direction of the line; the
/// host is what the decision is about and has to stay readable beside them.
/// The queue and the row above the terminal (GitHub #344) name a request
/// through here. The request itself, an export and the editor keep the
/// values as they came.
library;

import '../body/body_span.dart';
import '../domain/domain.dart';
import '../ui/middle_ellipsis.dart' show ellipsisChar;

/// The most characters of a method a line shows; `PROPPATCH`, the longest
/// one in common use, fits.
const int shownMethodChars = 16;

final RegExp _lineBreaks = RegExp('[\t\n\r]');

/// [text] on one line, with every character that is not visible, or that
/// turns the direction, replaced by one that is.
String shownOnOneLine(String text) =>
    sanitizeBodyText(text).replaceAll(_lineBreaks, bodyReplacementChar);

/// Method, host and path of a flow as a list shows them.
extension ShownRequest on Flow {
  /// The method, cut to [shownMethodChars].
  String get shownMethod {
    final String whole = shownOnOneLine(methodLabel);
    final List<int> runes = whole.runes.toList(growable: false);
    return runes.length <= shownMethodChars
        ? whole
        : String.fromCharCodes(runes.take(shownMethodChars - 1)) + ellipsisChar;
  }

  /// The host, still the A-label; `Authority.shownHost` may be Unicode.
  String get hostOnOneLine => shownOnOneLine(host);

  /// The path.
  String get shownPath => shownOnOneLine(path);
}
