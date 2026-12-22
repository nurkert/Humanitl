// Die ASCII-Faust (GitHub #275): Der Renderer der Anwendung zeichnet genau
// die Bilder, die auch der Splash von `humanitl go` zeichnet, und das Widget
// rechnet und bewegt nichts, was niemand sieht.

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/ascii_fist/ascii_fist.dart';
import 'package:humanitl/core/ui/ascii_fist/fist_model.dart';

/// FNV-1a über die Bits jedes Bildpunkts, wie `pixel_hash` in `fist.rs`:
/// 64 Bit mit Überlauf, als 16 Hexziffern.
String _pixelHash(List<double> pixels) {
  // 0xcbf29ce484222325 als vorzeichenbehaftete 64-Bit-Zahl.
  int hash = -0x340d631b7bdddcdb;
  final ByteData bits = ByteData(8);
  for (final double level in pixels) {
    bits.setFloat64(0, level);
    hash ^= bits.getInt64(0);
    hash *= 0x100000001b3;
  }
  String half(int value) =>
      (value & 0xffffffff).toRadixString(16).padLeft(8, '0');
  return half(hash >> 32) + half(hash);
}

/// Die Quelle und die geteilten Bilder; `flutter test` läuft in `app/`.
final String source = File('../assets/brand/ascii_fist.json')
    .readAsStringSync();
final Map<String, dynamic> shared = jsonDecode(
  File('../assets/brand/ascii_fist.frames.json').readAsStringSync(),
) as Map<String, dynamic>;

/// Ein Bündel, das die Quelle ausliefert. Ohne Zwischenspeicher: Ein Future aus
/// der gestellten Uhr eines Tests käme im nächsten nie an.
class _Bundle extends AssetBundle {
  @override
  Future<ByteData> load(String key) async {
    expect(key, fistAsset);
    return ByteData.sublistView(utf8.encode(source));
  }

  @override
  Future<T> loadStructuredData<T>(
    String key,
    Future<T> Function(String value) parser,
  ) => throw UnimplementedError(key);
}

/// Rechnet sofort, ohne Isolate, und merkt sich die Winkel.
class _Renderer {
  final List<double> turns = <double>[];

  Future<FistCells> call(
    FistModel model,
    double turn,
    int cols,
    int rows,
  ) async {
    turns.add(turn);
    return model.cells(turn, cols, rows);
  }
}

const Duration _turn = Duration(seconds: 1);

Widget _host(
  _Renderer renderer, {
  FistRenderer? render,
  int rows = 8,
  AssetBundle? bundle,
  bool bounded = true,
  bool reduced = false,
  bool ticking = true,
  Duration? turnDuration = _turn,
  double turn = 0,
  double opacity = 1,
  Duration? restAfter,
}) => Directionality(
  textDirection: TextDirection.ltr,
  child: MediaQuery(
    data: MediaQueryData(disableAnimations: reduced),
    child: DefaultAssetBundle(
      bundle: bundle ?? _bundle,
      child: TickerMode(
        enabled: ticking,
        child: Center(
          child: bounded
              ? SizedBox(
                  width: 200,
                  height: 160,
                  child: AsciiFist(
                    rows: rows,
                    turn: turn,
                    turnDuration: turnDuration,
                    opacity: opacity,
                    renderer: render ?? renderer.call,
                    restAfter: restAfter,
                  ),
                )
              : SingleChildScrollView(
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: <Widget>[
                      AsciiFist(
                        rows: rows,
                        turn: turn,
                        turnDuration: turnDuration,
                        opacity: opacity,
                        renderer: render ?? renderer.call,
                      ),
                    ],
                  ),
                ),
        ),
      ),
    ),
  ),
);

final AssetBundle _bundle = _Bundle();

/// Ein Bündel, dessen Modell nie ankommt.
class _BrokenBundle extends _Bundle {
  @override
  Future<ByteData> load(String key) async =>
      ByteData.sublistView(utf8.encode('{"format": "humanitl.ascii_fist/1"}'));
}

/// Ein Rechner, der jedes Bild erst auf Zuruf liefert.
class _Held {
  final List<(double, Completer<FistCells>)> asked =
      <(double, Completer<FistCells>)>[];

  Future<FistCells> call(FistModel model, double turn, int cols, int rows) {
    final Completer<FistCells> done = Completer<FistCells>();
    asked.add((turn, done));
    return done.future;
  }
}

AsciiFistState _state(WidgetTester tester) =>
    tester.state<AsciiFistState>(find.byType(AsciiFist));

/// Lädt das Modell und lässt [frames] Bilder laufen.
Future<void> _run(WidgetTester tester, {int frames = 0}) async {
  for (int i = 0; i < 4; i++) {
    await tester.pump();
  }
  for (int i = 0; i < frames; i++) {
    await tester.pump(_turn ~/ 30);
  }
}

void main() {
  group('the model', () {
    test('the_frames_are_the_shared_ones', () {
      final FistModel model = FistModel.parse(source);
      expect(<String>[
        for (final int colour in model.colours)
          '#${colour.toRadixString(16).toUpperCase().padLeft(6, '0')}',
      ], shared['colours']);
      final List<dynamic> frames = shared['frames'] as List<dynamic>;
      expect(frames, isNotEmpty);
      for (final dynamic entry in frames) {
        final Map<String, dynamic> kept = entry as Map<String, dynamic>;
        final double turn = (kept['turn'] as num).toDouble();
        final int cols = kept['cols'] as int;
        final int rows = kept['rows'] as int;
        final String at = 'turn $turn at ${cols}x$rows';
        final FistFrame frame = model.frame(turn, cols, rows);
        expect(
          <String>[
            for (int row = 0; row < rows; row++)
              <String>[
                for (int col = 0; col < cols; col++)
                  model.ramp[model.glyph(frame.cell(col, row))],
              ].join(),
          ],
          kept['glyphs'],
          reason: 'glyphs, $at',
        );
        expect(
          <String>[
            for (int row = 0; row < 2 * rows; row++)
              <String>[
                for (int col = 0; col < cols; col++)
                  if (frame.pixel(col, row) < 0)
                    '.'
                  else
                    String.fromCharCode(
                      0x61 + model.tone(frame.pixel(col, row)),
                    ),
              ].join(),
          ],
          kept['tones'],
          reason: 'tones, $at',
        );
        // Das letzte Bit jedes Bildpunkts: Eine Abweichung, die heute noch
        // kein Zeichen kippt, fällt hier auf und nicht erst bei einem
        // anderen Winkel.
        expect(
          _pixelHash(frame.pixels),
          kept['pixel_bits'],
          reason: 'bits of every pixel, $at',
        );
      }
    });

    test('the_own_sine_is_the_sine', () {
      for (int step = -40; step < 80; step++) {
        final double turn = step / 37;
        final (double sin, double cos) = fistSinCos(turn);
        expect(sin, closeTo(math.sin(turn * 2 * math.pi), 1e-14));
        expect(cos, closeTo(math.cos(turn * 2 * math.pi), 1e-14));
      }
    });

    test('the_bundled_copy_is_the_source', () {
      expect(File(fistAsset).readAsStringSync(), source);
    });

    test('another_format_is_refused', () {
      expect(
        () => FistModel.parse(source.replaceFirst('ascii_fist/1', 'x/2')),
        throwsFormatException,
      );
    });

    // Dieselben Dateien, die `Model::parse` in `fist.rs` ablehnt.
    test('a_broken_value_is_refused_like_the_splash_does', () {
      for (final (String from, String to) in <(String, String)>[
        ('"#E8B84B"', '"#+8B84B"'),
        ('"#E8B84B"', '"#E8B84"'),
        ('"#2B1F08"', '"#2B1F0G"'),
        ('" .:-=+*#%@"', '" "'),
        ('" .:-=+*#%@"', '""'),
        ('"colour_steps": 24', '"colour_steps": 0'),
        ('"colour_steps": 24', '"colour_steps": 24.5'),
        ('"relax"', '"lax"'),
        ('"fade_y": [-4.8, -3.2]', '"fade_y": [-4.8]'),
      ]) {
        expect(source, contains(from));
        expect(
          () => FistModel.parse(source.replaceFirst(from, to)),
          throwsFormatException,
          reason: '$from to $to',
        );
      }
    });

    test('the_ramp_counts_characters_not_code_units', () {
      // Zwei Zeichen, eines davon außerhalb der Basisebene: drei UTF-16-Einheiten.
      final FistModel model = FistModel.parse(
        source.replaceFirst('" .:-=+*#%@"', '" \u{1F44A}"'),
      );
      expect(model.ramp, <String>[' ', '\u{1F44A}']);
      expect(model.ramp[model.glyph(1)], '\u{1F44A}');
    });

    test('the_isolate_draws_the_same_cells', () async {
      final FistModel model = FistModel.parse(source);
      final FistCells here = model.cells(0.1, 12, 8);
      final FistCells there = await isolateFistRenderer(model, 0.1, 12, 8);
      expect(there.glyphs, here.glyphs);
      expect(there.tones, here.tones);
    });
  });

  group('the widget', () {
    testWidgets('it_turns_and_computes_each_picture_once', (
      WidgetTester tester,
    ) async {
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(_host(renderer));
      await _run(tester, frames: 5);
      expect(_state(tester).isTurning, isTrue);
      final FistCells? early = _state(tester).shown;
      await _run(tester, frames: 5);
      expect(_state(tester).shown, isNot(same(early)));

      await _run(tester, frames: 60);
      // Eine Sekunde je Umdrehung und höchstens 12 Bilder je Sekunde.
      expect(renderer.turns, hasLength(12));
      expect(renderer.turns.toSet(), hasLength(12));
    });

    testWidgets('reduced_motion_shows_the_still_picture_and_no_timer', (
      WidgetTester tester,
    ) async {
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(_host(renderer, reduced: true, turn: 0.1));
      await _run(tester, frames: 10);
      expect(_state(tester).isTurning, isFalse);
      expect(renderer.turns, <double>[0.1]);
      expect(_state(tester).shown, isNotNull);

      // Umgeschaltet, während sie sich dreht, steht sie auf demselben Bild.
      final FistCells? still = _state(tester).shown;
      await tester.pumpWidget(_host(renderer, turn: 0.1));
      await _run(tester, frames: 5);
      expect(_state(tester).isTurning, isTrue);
      expect(_state(tester).shown, isNot(same(still)));
      await tester.pumpWidget(_host(renderer, reduced: true, turn: 0.1));
      expect(_state(tester).isTurning, isFalse);
      expect(_state(tester).shown, same(still));
    });

    testWidgets('a_window_that_is_not_in_front_stops_the_timer', (
      WidgetTester tester,
    ) async {
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(_host(renderer));
      await _run(tester, frames: 3);
      expect(_state(tester).isTurning, isTrue);

      // Ohne Fokus arbeitet die Person woanders (GitHub #274).
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      expect(_state(tester).isTurning, isFalse);

      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      expect(_state(tester).isTurning, isFalse);
      final int computed = renderer.turns.length;
      await tester.pump(const Duration(seconds: 5));
      expect(renderer.turns, hasLength(computed));

      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      expect(_state(tester).isTurning, isTrue);
    });

    // Mutation proof: without `!_resting` in `_sync` it never stops.
    testWidgets('it_rests_when_nobody_touches_the_app', (
      WidgetTester tester,
    ) async {
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(
        _host(renderer, restAfter: const Duration(seconds: 5)),
      );
      await _run(tester, frames: 3);
      expect(_state(tester).isTurning, isTrue);
      // Eine Taste hält sie wach, höchstens die doppelte Zeit.
      await tester.sendKeyEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump(const Duration(seconds: 6));
      expect(_state(tester).isTurning, isTrue);
      await tester.pump(const Duration(seconds: 5));
      expect(_state(tester).isTurning, isFalse);
      final FistCells? still = _state(tester).shown;
      await tester.pump(const Duration(seconds: 30));
      expect(_state(tester).shown, same(still));

      await tester.tapAt(Offset.zero);
      expect(_state(tester).isTurning, isTrue);
    });

    // Mutation proof: without `!_slow` in `_sync` it turns on.
    testWidgets('a_machine_that_paints_slowly_gets_the_still_picture', (
      WidgetTester tester,
    ) async {
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(_host(renderer));
      await _run(tester, frames: 3);
      void frames(int count, int milliseconds) {
        for (int i = 0; i < count; i++) {
          _state(tester).addRasterTime(Duration(milliseconds: milliseconds));
        }
      }

      // Die ersten Bilder bauen Shader, ein einzelnes langsames zählt nicht.
      frames(AsciiFist.slowFrames, 900);
      frames(AsciiFist.slowFrames - 1, 2);
      frames(1, 900);
      expect(_state(tester).isTurning, isTrue);
      frames(AsciiFist.slowFrames, 45);
      expect(_state(tester).isTurning, isFalse);
      expect(_state(tester).shown, isNotNull);
      // Auch eine Berührung weckt sie nicht: Der Rechner bleibt langsam.
      await tester.tapAt(Offset.zero);
      expect(_state(tester).isTurning, isFalse);
    });

    testWidgets('a_section_out_of_sight_stops_the_timer', (
      WidgetTester tester,
    ) async {
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(_host(renderer));
      await _run(tester, frames: 3);
      expect(_state(tester).isTurning, isTrue);
      await tester.pumpWidget(_host(renderer, ticking: false));
      expect(_state(tester).isTurning, isFalse);
      await tester.pumpWidget(_host(renderer));
      expect(_state(tester).isTurning, isTrue);
    });

    testWidgets('without_a_speed_it_stands_still', (WidgetTester tester) async {
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(_host(renderer, turnDuration: null, turn: 0.25));
      await _run(tester, frames: 10);
      expect(_state(tester).isTurning, isFalse);
      expect(renderer.turns, <double>[0.25]);
    });

    testWidgets('it_paints_glyphs_in_the_colours_and_at_the_opacity', (
      WidgetTester tester,
    ) async {
      final _Renderer renderer = _Renderer();
      Future<int> strongest(double opacity) async {
        await tester.pumpWidget(
          _host(renderer, turnDuration: null, opacity: opacity),
        );
        await _run(tester);
        final RenderRepaintBoundary boundary = tester.renderObject(
          find.descendant(
            of: find.byType(AsciiFist),
            matching: find.byType(RepaintBoundary),
          ),
        );
        late Uint8List bytes;
        await tester.runAsync(() async {
          final ui.Image image = await boundary.toImage();
          bytes = (await image.toByteData(
            format: ui.ImageByteFormat.rawStraightRgba,
          ))!.buffer.asUint8List();
          image.dispose();
        });
        int most = 0;
        for (int i = 0; i < bytes.length; i += 4) {
          if (bytes[i + 3] > most) {
            most = bytes[i + 3];
            // Gelb bis Ocker: nie mehr Blau als Rot.
            expect(bytes[i + 2], lessThanOrEqualTo(bytes[i]));
          }
        }
        return most;
      }

      expect(await strongest(1), 255);
      expect(await strongest(0.1), closeTo(26, 2));
      expect(await strongest(0), 0);
    });

    testWidgets('a_failing_renderer_leaves_it_empty_and_the_screen_alive', (
      WidgetTester tester,
    ) async {
      int asked = 0;
      Future<FistCells> failing(FistModel m, double t, int c, int r) async {
        asked++;
        throw StateError('no picture');
      }

      await tester.pumpWidget(_host(_Renderer(), render: failing));
      await _run(tester, frames: 10);
      expect(tester.takeException(), isA<StateError>());
      expect(asked, 1);
      expect(_state(tester).shown, isNull);
      expect(_state(tester).isTurning, isFalse);

      // Ein anderer Rechner fängt von vorn an.
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(_host(renderer));
      await _run(tester, frames: 3);
      expect(_state(tester).shown, isNotNull);
      expect(_state(tester).isTurning, isTrue);
    });

    testWidgets('a_model_that_does_not_load_leaves_it_empty', (
      WidgetTester tester,
    ) async {
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(_host(renderer, bundle: _BrokenBundle()));
      await _run(tester, frames: 5);
      expect(tester.takeException(), isFormatException);
      expect(renderer.turns, isEmpty);
      expect(_state(tester).isTurning, isFalse);
    });

    testWidgets('a_change_while_a_picture_is_computed_does_not_stall_it', (
      WidgetTester tester,
    ) async {
      final _Held held = _Held();
      final FistModel model = FistModel.parse(source);
      await tester.pumpWidget(_host(_Renderer(), render: held.call));
      await _run(tester);
      expect(held.asked, hasLength(1));

      // Neue Zeilen, während das erste Bild noch rechnet: Das neue wird
      // sofort bestellt, und die späte Antwort des alten ändert nichts.
      await tester.pumpWidget(_host(_Renderer(), render: held.call, rows: 6));
      await _run(tester);
      expect(held.asked, hasLength(2));
      held.asked.first.$2.complete(model.cells(0, 4, 8));
      // Die späte Antwort gibt den Rechner nicht frei, solange das neue Bild
      // noch rechnet: Kein zweites läuft daneben.
      await _run(tester, frames: 3);
      expect(held.asked, hasLength(2));
      expect(_state(tester).shown, isNull);
      held.asked[1].$2.complete(model.cells(0, 4, 6));
      await _run(tester, frames: 2);
      expect(_state(tester).shown, isNotNull);
      expect(held.asked.length, greaterThan(2));

      // Dasselbe, wenn die alte Antwort ein Fehler ist.
      final int before = held.asked.length;
      await tester.pumpWidget(_host(_Renderer(), render: held.call, rows: 5));
      await _run(tester);
      held.asked[before - 1].$2.completeError(StateError('late'));
      await _run(tester, frames: 2);
      expect(tester.takeException(), isNull);
      expect(held.asked.length, greaterThan(before));
      held.asked.last.$2.complete(model.cells(0, 4, 5));
      await _run(tester, frames: 2);
      expect(_state(tester).isTurning, isTrue);
    });

    testWidgets('the_kept_pictures_stay_below_the_bound', (
      WidgetTester tester,
    ) async {
      // Ein Bild dieser Größe ist ein Viertel der Grenze: Mehr als vier und
      // weniger als eine Umdrehung passen nie hinein.
      const int cols = 512;
      const int rows = AsciiFist.maxCachedCells ~/ 4 ~/ cols;
      final FistCells big = FistCells(
        cols,
        rows,
        Uint8List(cols * rows),
        Uint8List(cols * rows),
      );
      int asked = 0;
      Future<FistCells> huge(FistModel m, double t, int c, int r) async {
        asked++;
        return big;
      }

      await tester.pumpWidget(_host(_Renderer(), render: huge, rows: 4));
      await _run(tester, frames: 90);
      expect(_state(tester).isTurning, isTrue);
      expect(_state(tester).cachedCells, greaterThan(0));
      expect(
        _state(tester).cachedCells,
        lessThanOrEqualTo(AsciiFist.maxCachedCells),
      );
      // Was nicht mehr hineinpasst, wird in der nächsten Umdrehung neu
      // gerechnet.
      expect(asked, greaterThan(30));
    });

    testWidgets('an_unbounded_parent_gets_the_natural_size', (
      WidgetTester tester,
    ) async {
      final _Renderer renderer = _Renderer();
      await tester.pumpWidget(_host(renderer, bounded: false));
      expect(tester.takeException(), isNull);
      await _run(tester, frames: 2);
      expect(tester.takeException(), isNull);
      final Size size = tester.getSize(find.byType(AsciiFist));
      expect(size.height, 8 * 2 * AsciiFist.naturalColumnWidth);
      expect(size.width, greaterThan(0));
      expect(size.width.isFinite, isTrue);
      expect(_state(tester).shown, isNotNull);
    });

    test('a_tint_moves_every_tone_and_none_keeps_them', () {
      final FistModel model = FistModel.parse(source);
      expect(tintedTones(model, null), model.colours);
      expect(
        tintedTones(model, const Color(0xFF123456)),
        everyElement(0x123456),
      );
      // Eine halbe Tönung liegt dazwischen: Schwarz wird halb so hell.
      final List<int> half = tintedTones(model, const Color(0x80000000));
      for (int i = 0; i < half.length; i++) {
        expect(half[i] >> 16, closeTo((model.colours[i] >> 16) / 2, 1));
      }
    });
  });
}
