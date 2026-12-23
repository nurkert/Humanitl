// Läuft vor jeder Golden-Datei, statt `test/flutter_test_config.dart`, das sie
// aufruft.
//
// alchemist lädt vor jedem Golden alle Schriften aus dem `FontManifest.json`
// der Anwendung. Seit sie Inter und JetBrains Mono mitbringt (GitHub #318),
// hinge damit die Breite jedes Blocks an diesen Dateien. Die Goldens mit
// Blöcken prüfen aber Fläche und Farbe, nicht Schrift; sie bekommen das
// Verzeichnis deshalb ohne die beiden Familien und messen wie bisher.
// `type_golden_test.dart` lädt die Schriften selbst.

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

import '../flutter_test_config.dart' as app;
import '../harness/layout_fonts.dart';

const String _manifest = 'FontManifest.json';

Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  TestWidgetsFlutterBinding.ensureInitialized();
  final String assets = Platform.environment['UNIT_TEST_ASSETS']!;
  final List<dynamic> families =
      (jsonDecode(File('$assets/$_manifest').readAsStringSync())
              as List<dynamic>)
          .where(
            (dynamic entry) => !appFontFiles.containsKey(
              (entry as Map<String, dynamic>)['family'],
            ),
          )
          .toList();
  final ByteData manifest = ByteData.sublistView(
    utf8.encode(jsonEncode(families)),
  );
  TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
      .setMockMessageHandler('flutter/assets', (ByteData? message) {
        final String key = utf8.decode(Uint8List.sublistView(message!));
        final File asset = File('$assets/$key');
        return SynchronousFuture<ByteData?>(
          key == _manifest
              ? manifest
              : asset.existsSync()
              ? ByteData.sublistView(asset.readAsBytesSync())
              : null,
        );
      });
  await app.testExecutable(testMain);
}
