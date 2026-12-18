// Die Codes des Registers, für jeden Test, der über alle Codes laufen muss
// (seit GitHub #238 auch die Erstlauf-Strecke).
library;

import 'dart:io';

/// The codes of the register, read where the daemon keeps them.
List<String> registerCodes() =>
    RegExp(r'^\s+([A-Z]+_\d{3}) =>', multiLine: true)
        .allMatches(
          File('../daemon/crates/core-types/src/diagnostics/codes.rs')
              .readAsStringSync(),
        )
        .map((RegExpMatch m) => m.group(1)!)
        .toList();
