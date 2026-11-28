// Keine englischen Sätze der App außerhalb von ARB (#140).
//
// Die Neustart-Steuerung, der Update-Hinweis und das Regel-Banner schrieben
// ihre Fehlersätze früher selbst, Englisch, und eine deutsche Oberfläche
// zeigte sie unübersetzt. Seit #140 kommen sie aus ARB
// (`describeCommandFailure`, `DiagnosticL10n.resolve`). Dieser Test liest die
// Quellen dieser Stellen und schlägt an, sobald dort wieder ein String-Literal
// steht, das wie ein englischer Satz aussieht. Er ist strenger als nötig: Er
// fragt nicht, an welchen Parameter das Literal geht, denn in diesen Dateien
// hat ein Satz als Literal keinen Platz, auch nicht auf dem Umweg über ein
// Feld, das später angezeigt wird. Befehle bleiben erlaubt; sie sind
// Bezeichner, keine Sätze.
//
// Aufgerufen wird aus `app/` (`flutter test`), die Pfade sind relativ dazu.

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// The files #140 swept, relative to `app/`.
const List<String> _swept = <String>[
  'lib/features/shell/daemon_restart.dart',
  'lib/features/shell/command_failure.dart',
  'lib/features/shell/update.dart',
  'lib/features/shell/widgets/daemon_restart_control.dart',
  'lib/features/shell/widgets/update_notice.dart',
  'lib/features/rules/widgets/rules_banner.dart',
];

/// The subcommands those command lines use. A word outside this list makes
/// a literal that starts with a program name a sentence again
/// (`humanitl found no running daemon`).
const List<String> _subcommands = <String>[
  'daemon',
  'restart',
  'retire-if-idle',
  'daemon-reload',
  'apt-get',
  'install',
  'dnf',
  'upgrade',
  'humanitl',
];

/// Whether [text] is a command line: a program of [_programs], followed only
/// by flags, paths and subcommands of [_subcommands].
bool isCommandLine(String text) {
  final List<String> tokens = text.trim().split(RegExp(r'\s+'));
  return _programs.contains(tokens.first) &&
      tokens
          .skip(1)
          .every(
            (String token) =>
                token.startsWith('-') ||
                token.contains('/') ||
                RegExp(r'^[\w-]+\.[\w.]*\w$').hasMatch(token) ||
                _subcommands.contains(token),
          );
}

/// Programs whose command lines may stand as literals: identifiers, shown in
/// backticks by the ARB message that names them.
const List<String> _programs = <String>[
  'humanitl',
  'humanitld',
  'systemctl',
  'pkexec',
  'launchctl',
];

/// The string literals of [source], comments skipped and adjacent literals
/// joined, as Dart joins them. Interpolations become a single space.
List<String> stringLiterals(String source) {
  final List<String> found = <String>[];
  final StringBuffer joined = StringBuffer();
  bool open = false;
  int i = 0;

  void flush() {
    if (open) {
      found.add(joined.toString());
      joined.clear();
      open = false;
    }
  }

  while (i < source.length) {
    final String c = source[i];
    if (source.startsWith('//', i)) {
      final int end = source.indexOf('\n', i);
      i = end < 0 ? source.length : end;
      continue;
    }
    if (source.startsWith('/*', i)) {
      final int end = source.indexOf('*/', i + 2);
      i = end < 0 ? source.length : end + 2;
      continue;
    }
    final bool raw =
        c == 'r' &&
        i + 1 < source.length &&
        (source[i + 1] == "'" || source[i + 1] == '"') &&
        (i == 0 || !RegExp(r'[A-Za-z0-9_$]').hasMatch(source[i - 1]));
    final int q = raw ? i + 1 : i;
    if (source[q] == "'" || source[q] == '"') {
      final String quote = source.startsWith(source[q] * 3, q)
          ? source[q] * 3
          : source[q];
      int j = q + quote.length;
      final StringBuffer text = StringBuffer();
      while (j < source.length && !source.startsWith(quote, j)) {
        final String d = source[j];
        if (!raw && d == r'\' && j + 1 < source.length) {
          text.write(source[j + 1]);
          j += 2;
        } else if (!raw && d == r'$' && source.startsWith(r'${', j)) {
          int depth = 1;
          j += 2;
          while (j < source.length && depth > 0) {
            if (source[j] == '{') {
              depth++;
            } else if (source[j] == '}') {
              depth--;
            }
            j++;
          }
          text.write(' ');
        } else if (!raw && d == r'$') {
          j++;
          while (j < source.length &&
              RegExp(r'[A-Za-z0-9_]').hasMatch(source[j])) {
            j++;
          }
          text.write(' ');
        } else {
          text.write(d);
          j++;
        }
      }
      joined.write(text);
      open = true;
      i = j + quote.length;
      continue;
    }
    if (open && c.trim().isNotEmpty) {
      flush();
    }
    i++;
  }
  flush();
  return found;
}

/// Whether [literal] reads like an English sentence: two or more words of
/// letters between blanks, and not a command line ([isCommandLine]).
bool looksLikeEnglishSentence(String literal) {
  final String text = literal.trim();
  if (isCommandLine(text)) {
    return false;
  }
  final Iterable<String> words = text
      .split(RegExp(r'\s+'))
      .map((String token) => token.replaceAll(RegExp(r'[,.;:!?]+$'), ''))
      .where((String token) => RegExp(r"^[A-Za-z][a-z']+$").hasMatch(token));
  return words.length >= 2;
}

void main() {
  test('the detector finds the sentences #140 moved to ARB', () {
    // Die alten Literale, wörtlich, wie sie vor #140 in den Dateien standen.
    const String before = '''
    return const DaemonRestartFailed(
      'no humanitl command line lies next to this app; run humanitl daemon '
      'retire-if-idle, then humanitl daemon restart', // a comment's quote
    );
    setState(() => _failure = 'the daemon still says a session holds it');
    return 'the daemon named an upgrade command this app does not run: '
        '\${status.upgradeCommand.join(' ')}';
    failure: '\$line exited with \${result.exitCode}: \$detail',
    return const DaemonRestartFailed(
      'humanitl daemon retire-if-idle found no running daemon, although '
      'this window is connected to one',
    );
''';
    final List<String> sentences = stringLiterals(before)
        .where(looksLikeEnglishSentence)
        .toList();
    expect(sentences, hasLength(5), reason: sentences.join('\n'));
    expect(
      sentences.first,
      'no humanitl command line lies next to this app; run humanitl daemon '
      'retire-if-idle, then humanitl daemon restart',
    );
  });

  test('a sentence that starts with a program name stays a sentence', () {
    expect(
      looksLikeEnglishSentence('humanitl found no running daemon'),
      isTrue,
    );
    expect(looksLikeEnglishSentence('systemctl failed to restart'), isTrue);
    expect(looksLikeEnglishSentence('humanitl daemon died.'), isTrue);
  });

  test('commands, keys and identifiers are no sentences', () {
    for (final String literal in <String>[
      'systemctl --user restart humanitld.service',
      'humanitl daemon retire-if-idle',
      'status-daemon-restart-failed',
      'retire-if-idle',
      '../../l10n/l10n.dart',
      'outcome',
    ]) {
      expect(looksLikeEnglishSentence(literal), isFalse, reason: literal);
    }
  });

  for (final String path in _swept) {
    test('$path writes no English sentence of its own', () {
      final List<String> sentences = stringLiterals(
        File(path).readAsStringSync(),
      ).where(looksLikeEnglishSentence).toList();
      expect(
        sentences,
        isEmpty,
        reason:
            'Sentences the person reads belong in app/l10n/app_en.arb and '
            'app_de.arb (#140).',
      );
    });
  }
}
