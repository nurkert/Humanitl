// The typefaces the application brings along (GitHub #318).

import 'dart:io';
import 'dart:ui' as ui;

import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/features/about/licences.dart';

import '../../harness/layout_fonts.dart';

double _width(TextStyle style, String text) {
  final TextPainter painter = TextPainter(
    textDirection: TextDirection.ltr,
    text: TextSpan(text: text, style: style.copyWith(fontSize: 100)),
  )..layout();
  addTearDown(painter.dispose);
  return painter.width;
}

/// The pixels of [parts], drawn at 40 px one after the other.
Future<List<int>> _pixels(TextStyle style, List<String> parts) async {
  final ui.PictureRecorder recorder = ui.PictureRecorder();
  final Canvas canvas = Canvas(recorder);
  double left = 0;
  for (final String part in parts) {
    final TextPainter painter = TextPainter(
      textDirection: TextDirection.ltr,
      text: TextSpan(
        text: part,
        style: style.copyWith(fontSize: 40, color: const Color(0xFF000000)),
      ),
    )..layout();
    painter.paint(canvas, Offset(left, 0));
    left += painter.width;
    painter.dispose();
  }
  final ui.Picture picture = recorder.endRecording();
  final ui.Image image = await picture.toImage(200, 60);
  final ByteData? data = await image.toByteData();
  image.dispose();
  picture.dispose();
  return data!.buffer.asUint8List();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(loadLayoutFonts);

  test('the files are those THIRD_PARTY.md names', () {
    final String notices = File('../THIRD_PARTY.md').readAsStringSync();
    final List<File> files = Directory('assets/fonts')
        .listSync()
        .whereType<File>()
        .toList();
    expect(files, hasLength(4));
    for (final File file in files) {
      final String name = file.uri.pathSegments.last;
      final RegExp entry = RegExp(
        '- `${RegExp.escape(name)}` from [^\n]*\n +`([0-9a-f]{64})`',
      );
      expect(
        entry.firstMatch(notices)?.group(1),
        sha256.convert(file.readAsBytesSync()).toString(),
        reason: name,
      );
    }
  });

  test(
    'the application declares both families under the names it uses',
    () async {
      final String manifest = await rootBundle.loadString('FontManifest.json');
      for (final MapEntry<String, String> font in appFontFiles.entries) {
        expect(
          manifest,
          contains(
            '{"family":"${font.key}","fonts":[{"asset":"${font.value}"}]}',
          ),
        );
      }
    },
  );

  test('the licence page carries both licences', () async {
    LicenseRegistry.reset();
    addTearDown(LicenseRegistry.reset);
    registerBundledLicences();
    final List<LicenseEntry> entries = await LicenseRegistry.licenses.toList();
    for (final String family in <String>[HType.uiFamily, HType.monoFamily]) {
      final String shown = entries
          .singleWhere((LicenseEntry entry) => entry.packages.contains(family))
          .paragraphs
          .map((LicenseParagraph paragraph) => paragraph.text)
          .join(' ');
      expect(shown, contains('SIL OPEN FONT LICENSE'));
      expect(shown, contains('Project Authors'));
    }
  });

  test('every weight of the scale is a weight of its own', () {
    const String text = 'Hamburgefonstiv';
    final double regular = _width(HType.ui13, text);
    final double medium = _width(HType.ui13.medium, text);
    final double semibold = _width(HType.ui13.semibold, text);
    expect(medium, greaterThan(regular));
    expect(semibold, greaterThan(medium));
  });

  test('figures stand in columns where a style asks for it', () {
    final double zeros = _width(HType.ui13.figures, '0000');
    for (int digit = 1; digit < 10; digit++) {
      expect(_width(HType.ui13.figures, '$digit' * 4), zeros, reason: '$digit');
    }
    // Without the feature a 1 is narrower, so this is no accident.
    expect(_width(HType.ui13, '1111'), lessThan(zeros));
    // In Inter it also widens the characters of running text; that is why the
    // scale does not carry it.
    expect(
      _width(HType.ui13, 'Coding-Agenten.'),
      lessThan(_width(HType.ui13.figures, 'Coding-Agenten.')),
    );
    expect(_width(HType.mono13, 'iiii'), _width(HType.mono13, 'MMMM'));
  });

  // Mutation proof: without `calt` off in `HType.monoFeatures` a `!=` in a
  // request is drawn as one sign, and without it in `HType.uiFeatures` a `->`
  // in the interface is an arrow.
  test('neither family joins characters to another sign', () async {
    for (final (TextStyle style, List<String> texts)
        in <(TextStyle, List<String>)>[
          (HType.mono13, <String>['!=', '->', '=>', '//', '<=']),
          (HType.ui13, <String>['->', '=>', '<-']),
        ]) {
      final TextStyle joined = style.copyWith(
        fontFeatures: const <FontFeature>[],
      );
      for (final String text in texts) {
        final List<int> apart = await _pixels(style, text.split(''));
        expect(await _pixels(style, <String>[text]), apart, reason: text);
        expect(
          await _pixels(joined, <String>[text]),
          isNot(apart),
          reason: text,
        );
      }
    }
  });

  test('the monospace weights are drawn differently', () async {
    expect(
      await _pixels(HType.mono13.semibold, <String>['GET']),
      isNot(await _pixels(HType.mono13, <String>['GET'])),
    );
  });
}
