// Die Maße der Bühne des Erstlaufs (GitHub #274), ohne ein Widget: wo die
// Anordnung wechselt, wie groß die Tafel wird und wo die Faust im Raster der
// Drittel steht.
//
// Mutationsbeweise (je ein Wert in `stage_layout.dart` geändert, dieser
// Test rot): `wideFrom` 1080 -> 1100, `wideFromHeight` 620 -> 640,
// `largeFrom` 1760 -> 1800, `grandFrom` 1300 -> 1450 hoch, die Mitte der Faust
// von der Achse der Leiste auf ein Drittel der Breite und von zwei Dritteln
// auf die Hälfte der Höhe, ihre Höhe von `goldenShare` auf `goldenRest`.

import 'dart:convert';
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/core/ui/stage/stage_layout.dart';
import 'package:humanitl/core/ui/stage/stage_scale.dart';

StageMode _mode(double width, double height) =>
    StageLayout.of(Size(width, height)).mode;

void main() {
  const StageMode compact = StageMode.compact;
  const StageMode wide = StageMode.wide;
  const StageMode framed = StageMode.framed;

  test('the layout switches at the documented sizes', () {
    expect(_mode(900, 640), compact);
    expect(_mode(1079, 800), compact);
    expect(_mode(1080, 800), wide);
    expect(_mode(1280, 619), compact);
    expect(_mode(1280, 620), wide);
    expect(_mode(1280, 800), wide);
    expect(_mode(1535, 800), wide);
    expect(_mode(1536, 800), framed);
    // Eine hohe, schmale Hälfte eines Bildschirms.
    expect(_mode(1199, 1400), wide);
    expect(_mode(1200, 985), wide);
    expect(_mode(1200, 986), framed);
    expect(_mode(2560, 1440), framed);
  });

  test('panel, type and spacing grow in two steps on a large screen', () {
    StageScale scale(double width, double height) =>
        StageLayout.of(Size(width, height)).scale;
    expect(scale(900, 640), StageScale.standard);
    expect(scale(1536, 800), StageScale.standard);
    expect(scale(1759, 1080), StageScale.standard);
    expect(scale(1760, 979), StageScale.standard);
    expect(scale(1760, 980), StageScale.large);
    expect(scale(1920, 1080), StageScale.large);
    expect(scale(2175, 1440), StageScale.large);
    expect(scale(2560, 1299), StageScale.large);
    expect(scale(2176, 1300), StageScale.grand);
    expect(scale(2560, 1440), StageScale.grand);
    // Jeder Schritt ist in jeder Größe wirklich größer als der davor.
    for (final HTokens base in <HTokens>[HTokens.dark, HTokens.light]) {
      final List<HTokens> steps = <HTokens>[
        for (final StageScale scale in StageScale.values) scale.tokens(base),
      ];
      expect(steps.first, same(base));
      for (int i = 1; i < steps.length; i++) {
        double size(HTokens t, TextStyle Function(HTypography) of) =>
            of(t.typography).fontSize!;
        for (final TextStyle Function(HTypography) of
            in <TextStyle Function(HTypography)>[
              (HTypography t) => t.ui12,
              (HTypography t) => t.ui13,
              (HTypography t) => t.ui20,
              (HTypography t) => t.mono12,
            ]) {
          expect(size(steps[i], of), greaterThan(size(steps[i - 1], of)));
        }
        expect(steps[i].spacing.x4, greaterThan(steps[i - 1].spacing.x4));
        expect(steps[i].colors, same(base.colors));
      }
    }
  });

  test('the framed panel is a capped golden rectangle in the middle', () {
    for (final Size room in const <Size>[
      Size(1536, 800),
      Size(1920, 1080),
      Size(2560, 1440),
      Size(3840, 2160),
      Size(1300, 1500),
      Size(1920, 640),
    ]) {
      final StageLayout layout = StageLayout.of(room);
      final Rect panel = layout.panel;
      expect(layout.mode, framed, reason: '$room');
      expect(panel.width, lessThanOrEqualTo(layout.scale.panelWidth));
      expect(panel.height, lessThanOrEqualTo(layout.scale.panelHeight));
      expect(panel.height, greaterThanOrEqualTo(StageLayout.wideFromHeight));
      expect(panel.center.dx, closeTo(room.width / 2, 0.5), reason: '$room');
      expect(panel.center.dy, closeTo(room.height / 2, 0.5), reason: '$room');
      expect(panel.top, greaterThanOrEqualTo(0), reason: '$room');
    }
    expect(
      StageLayout.of(const Size(2560, 1440)).panel.size,
      const Size(2080, 1286),
    );
    expect(
      StageLayout.of(const Size(1920, 1080)).panel.size,
      const Size(1760, 984),
    );
    for (final StageScale scale in StageScale.values) {
      expect(scale.panelHeight / scale.panelWidth, closeTo(goldenShare, 0.001));
    }
  });

  test('the fist stands on the axis of the rail and the lower third', () {
    for (final Size room in const <Size>[
      Size(1080, 620),
      Size(1280, 800),
      Size(1920, 1080),
      Size(2560, 1440),
    ]) {
      final StageLayout layout = StageLayout.of(room);
      final Size stage = layout.panel.size;
      final Rect fist = layout.fist!;
      expect(layout.railWidth, closeTo(stage.width * 0.382, 0.5));
      expect(fist.center.dx, closeTo(layout.railWidth / 2, 0.01));
      expect(
        fist.center.dy,
        closeTo(stage.height * 2 / 3, 0.01),
        reason: '$room',
      );
      expect(fist.height, closeTo(stage.height * 0.618, 0.01));
      expect(fist.bottom, lessThan(stage.height), reason: '$room');
    }
  });

  // Die Unterkante der Schritte samt Abstand, wie die Schriften von Inter sie
  // ergeben, bei je einem Schritt der Größen.
  test('the fist gives way to the steps from the top, and keeps its foot', () {
    for (final (Size room, double steps) in const <(Size, double)>[
      (Size(1280, 760), 320),
      (Size(1920, 1040), 401),
      (Size(2560, 1400), 487),
    ]) {
      final StageLayout free = StageLayout.of(room);
      final StageLayout layout = free.belowSteps(steps);
      final double height = layout.panel.height;
      final Rect fist = layout.fist!;
      expect(fist.top, steps, reason: '$room');
      expect(fist.bottom, closeTo(free.fist!.bottom, 0.01));
      expect(fist.center.dx, closeTo(layout.railWidth / 2, 0.01));
      expect(fist.width / fist.height, closeTo(StageLayout.fistAspect, 0.001));
      // So bleibt sie nah an beiden Maßen: ihre Mitte keine 4 % der Höhe
      // unter der Linie der Drittel, sie selbst höchstens 11 % kleiner.
      expect(fist.center.dy / height, inInclusiveRange(2 / 3, 2 / 3 + 0.04));
      expect(fist.height / free.fist!.height, greaterThan(0.89));
    }
  });

  test('where the steps leave room the fist keeps its measures', () {
    final StageLayout layout = StageLayout.of(const Size(1280, 760));
    expect(layout.belowSteps(200), same(layout));
  });

  test('where the steps leave too little there is no fist', () {
    final StageLayout layout = StageLayout.of(const Size(1080, 620));
    expect(layout.belowSteps(layout.fist!.bottom - 200).fist, isNotNull);
    expect(layout.belowSteps(layout.fist!.bottom - 199).fist, isNull);
  });

  test('the rail goes on behind a title bar, a framed panel does not', () {
    final StageLayout wide = StageLayout.of(
      const Size(1280, 760),
      barAbove: 40,
    );
    expect(wide.barAbove, 40);
    expect(wide.railTop, 12);
    expect(StageLayout.of(const Size(1280, 760)).railTop, 32);
    final StageLayout large = StageLayout.of(
      const Size(1920, 1040),
      barAbove: 40,
    );
    expect(large.barAbove, 0);
    expect(large.railTop, large.gutter);
  });

  test('the fist never leaves the rail, on a tall stage it shrinks', () {
    for (final Size room in const <Size>[
      Size(1080, 1000),
      Size(1199, 1400),
      Size(1200, 1400),
      Size(1280, 800),
      Size(1536, 1200),
      Size(2560, 1440),
    ]) {
      final StageLayout layout = StageLayout.of(room);
      expect(layout.fist!.left, greaterThanOrEqualTo(-0.01), reason: '$room');
      expect(
        layout.fist!.right,
        lessThanOrEqualTo(layout.railWidth + 0.01),
        reason: '$room',
      );
    }
  });

  test('in one column the fist stays in the top third, on the right line', () {
    for (final Size room in const <Size>[
      Size(700, 500),
      Size(900, 640),
      Size(1079, 900),
    ]) {
      final StageLayout layout = StageLayout.of(room);
      final Rect fist = layout.fist!;
      expect(fist.center.dx, closeTo(room.width * 2 / 3, 0.01));
      expect(fist.top, greaterThanOrEqualTo(0));
      expect(fist.bottom, lessThanOrEqualTo(room.height / 3));
      // Fließtext in der Überschrift endet vor ihr.
      expect(
        layout.columnLeft + layout.headingWidth,
        lessThan(fist.left),
        reason: '$room',
      );
      expect(layout.headingWidth, greaterThanOrEqualTo(260));
    }
  });

  test('a very small window has no fist and gives the text its width', () {
    for (final Size room in const <Size>[Size(900, 479), Size(420, 640)]) {
      final StageLayout layout = StageLayout.of(room);
      expect(layout.fist, isNull, reason: '$room');
      expect(layout.headingWidth, layout.columnWidth);
    }
  });

  test('the column keeps its margin and its reading width', () {
    for (double width = 360; width <= 3000; width += 20) {
      final StageLayout layout = StageLayout.of(Size(width, 800));
      expect(layout.columnWidth, lessThanOrEqualTo(layout.scale.column));
      expect(
        layout.columnLeft - layout.railWidth,
        greaterThanOrEqualTo(layout.gutter - 0.01),
        reason: '$width',
      );
      if (layout.hasRail) {
        // Zwei Karten nebeneinander brauchen 584 Pixel.
        expect(layout.columnWidth, greaterThanOrEqualTo(584));
      }
    }
  });

  test('the aspect of the fist is the one of its model', () {
    final Map<String, dynamic> renderer =
        (jsonDecode(File('../assets/brand/ascii_fist.json').readAsStringSync())
                as Map<String, dynamic>)['renderer']
            as Map<String, dynamic>;
    final Map<String, dynamic> bounds =
        renderer['bounds'] as Map<String, dynamic>;
    final List<dynamic> reach = bounds['reach_y'] as List<dynamic>;
    final double aspect =
        2 *
        (bounds['reach_x'] as num) /
        ((reach[1] as num) - (reach[0] as num));
    expect(StageLayout.fistAspect, closeTo(aspect, 0.001));
  });

  test('a rail always leaves the width of two level cards', () {
    for (double width = 1080; width <= 2600; width += 1) {
      for (final double height in <double>[620, 800, 985, 986, 1300, 1600]) {
        expect(
          StageLayout.of(Size(width, height)).columnWidth,
          greaterThanOrEqualTo(584),
          reason: '$width x $height',
        );
      }
    }
  });

  test('the title has one height per window', () {
    double top(double width, double height) =>
        StageLayout.of(Size(width, height)).titleTop;
    expect(top(900, 600), 16);
    expect(top(1280, 760), 111);
    expect(top(1080, 620), 91);
    expect(top(2560, 1400), closeTo(1286 * 0.146, 2));
  });

  test('the compact fist needs a free place and room for the heading', () {
    final StageLayout compact = StageLayout.of(const Size(900, 600));
    expect(compact.compactFist(free: true).fist, compact.fist);
    expect(compact.compactFist(free: false).fist, isNull);
    expect(compact.compactFist(free: true, textScale: 1.3).fist, isNull);
    final StageLayout wide = StageLayout.of(const Size(1280, 760));
    expect(wide.compactFist(free: false), same(wide));
  });
}
