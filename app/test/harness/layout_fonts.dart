// Die Schriften der App für Layouttests (HUM-307, GitHub #318).
//
// Im Test zeichnet Flutter jede Glyphe als Quadrat von einem Geviert. Das ist
// rund doppelt so breit wie Inter: „Blockieren" misst 130 px statt etwa 65. Ein
// Test, der prüfen will, was in einem 480 px schmalen Pane nebeneinander passt,
// misst mit den Quadraten eine Leiste, die es auf keinem Bildschirm gibt.
//
// Geladen werden deshalb die Dateien, die die App mitbringt, nur in der
// Testdatei, die das hier aufruft. Sie sind überall dieselben, also messen CI
// und Entwicklerrechner dasselbe.

import 'dart:io';

import 'package:flutter/services.dart';
import 'package:humanitl_ui/humanitl_ui.dart';

/// The files of the two families, from the root of the application.
const Map<String, String> appFontFiles = <String, String>{
  HType.uiFamily: 'assets/fonts/InterVariable.ttf',
  HType.monoFamily: 'assets/fonts/JetBrainsMono-Variable.ttf',
};

/// Loads the typefaces of the application, Inter and JetBrains Mono.
///
/// Call it once per test file, in `setUpAll`.
Future<void> loadLayoutFonts() async {
  for (final MapEntry<String, String> font in appFontFiles.entries) {
    final Uint8List bytes = File(font.value).readAsBytesSync();
    final FontLoader loader = FontLoader(font.key)
      ..addFont(Future<ByteData>.value(ByteData.sublistView(bytes)));
    await loader.load();
  }
}
