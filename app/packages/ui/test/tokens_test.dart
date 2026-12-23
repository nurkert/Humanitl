import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl_ui/humanitl_ui.dart';
// Die Bruecke steht mit Absicht nicht in `humanitl_ui.dart`: sie fuehrt Typen
// der Bibliothek in ihrer Signatur, und was dort hinausginge, koennte ein
// Feature benutzen. Der Test des Pakets greift ueber den Pfad zu.
import 'package:humanitl_ui/src/theme/shadcn_theme.dart';
import 'package:shadcn_flutter/shadcn_flutter.dart' as shad;

import 'harness.dart';

/// The four light surfaces a state colour is painted on: the application
/// background, the panel, and the two raised surfaces a selected row, a
/// secondary button and a modal use.
const List<Color> lightSurfaces = <Color>[
  HColors.lBg0,
  HColors.lBg1,
  HColors.lBg2,
  HColors.lBg3,
];

/// The four dark surfaces a state colour is painted on.
const List<Color> darkSurfaces = <Color>[
  HColors.bg0,
  HColors.bg1,
  HColors.bg2,
  HColors.bg3,
];

/// The light palette as it is *expected* to derive. Frozen on purpose: the
/// derivation in `HColorDerivation.lightState` is the only producer of these
/// values, so a test that recomputed them could not fail. A change to the
/// derivation shows up here as a diff to review, not as a silent re-statement.
const Map<HFlowState, int> frozenLightStates = <HFlowState, int>{
  HFlowState.held: 0xFFB56BC6,
  HFlowState.allowed: 0xFF36956A,
  HFlowState.allowedEdited: 0xFF3E957E,
  HFlowState.blocked: 0xFFDC303D,
  HFlowState.timedOut: 0xFF717171,
  HFlowState.autoRule: 0x991C4E38,
  HFlowState.passthroughLlm: 0xFF9154E9,
  HFlowState.error: 0xFFEB4D17,
};

/// Die Textpalette, wie sie sich *erwartungsgemäß* ableitet. Eingefroren wie
/// [frozenLightStates]: die Ableitung ist der einzige Erzeuger dieser Werte,
/// also könnte ein Test, der sie nachrechnet, nicht fehlschlagen. Eine
/// geänderte Ableitung erscheint hier als Diff, den jemand ansieht.
const Map<HFlowState, int> frozenDarkStateText = <HFlowState, int>{
  HFlowState.held: 0xFFD8B1E1,
  HFlowState.allowed: 0xFF4FBF8C,
  HFlowState.allowedEdited: 0xFF5BBBA1,
  HFlowState.blocked: 0xFFEB878F,
  HFlowState.timedOut: 0xFFA7A7A7,
  HFlowState.autoRule: 0x99E8F7F0,
  HFlowState.passthroughLlm: 0xFFBD98F2,
  HFlowState.error: 0xFFF28A66,
};

/// Dasselbe für das helle Theme.
const Map<HFlowState, int> frozenLightStateText = <HFlowState, int>{
  HFlowState.held: 0xFF883B9A,
  HFlowState.allowed: 0xFF26684A,
  HFlowState.allowedEdited: 0xFF2B6656,
  HFlowState.blocked: 0xFFA81C27,
  HFlowState.timedOut: 0xFF5A5A5A,
  HFlowState.autoRule: 0x99020705,
  HFlowState.passthroughLlm: 0xFF7122E3,
  HFlowState.error: 0xFFA2340E,
};

/// WCAG 2.1 contrast, written out here so the test does not lean on the
/// package's own implementation of the formula.
double wcagContrast(Color foreground, Color background) {
  final Color flat = Color.alphaBlend(foreground, background);
  final double a = flat.computeLuminance();
  final double b = background.computeLuminance();
  return (a > b ? a + 0.05 : b + 0.05) / (a > b ? b + 0.05 : a + 0.05);
}

/// The lowest contrast [color] reaches over any of [surfaces].
double worstOf(Color color, List<Color> surfaces) => surfaces
    .map((Color surface) => wcagContrast(color, surface))
    .reduce((double a, double b) => a < b ? a : b);

/// The fill of the outermost `ColoredBox` of the gallery: its application
/// background, `bg0` of whichever theme is active.
Color galleryBackground(WidgetTester tester) => tester
    .widget<ColoredBox>(
      find
          .descendant(
            of: find.byType(HGalleryPage),
            matching: find.byType(ColoredBox),
          )
          .first,
    )
    .color;

/// The HSL hue of [color] in degrees.
double hueOf(Color color) => HSLColor.fromColor(color).hue;

/// sRGB channel to linear light.
double _linear(double c) =>
    c <= 0.04045 ? c / 12.92 : math.pow((c + 0.055) / 1.055, 2.4).toDouble();

/// Die Simulation einer Farbsehschwäche nach Machado, Oliveira und Fernandes
/// (2009), volle Schwere, auf linearem RGB. Hier ausgeschrieben und nicht aus
/// dem Paket geholt: der Test soll die Palette messen, nicht sich selbst.
const Map<String, List<List<double>>> machado = <String, List<List<double>>>{
  'protanopia': <List<double>>[
    <double>[0.152286, 1.052583, -0.204868],
    <double>[0.114503, 0.786281, 0.099216],
    <double>[-0.003882, -0.048116, 1.051998],
  ],
  'deuteranopia': <List<double>>[
    <double>[0.367322, 0.860646, -0.227968],
    <double>[0.280085, 0.672501, 0.047413],
    <double>[-0.011820, 0.042940, 0.968881],
  ],
};

/// [color] in linear RGB, so wie ein Auge mit [vision] es sieht; `null` ist
/// normales Sehen.
List<double> seenAs(Color color, String? vision) {
  final List<double> rgb = <double>[
    _linear(color.r),
    _linear(color.g),
    _linear(color.b),
  ];
  if (vision == null) {
    return rgb;
  }
  final List<List<double>> m = machado[vision]!;
  return <double>[
    for (int i = 0; i < 3; i++)
      (m[i][0] * rgb[0] + m[i][1] * rgb[1] + m[i][2] * rgb[2]).clamp(0.0, 1.0),
  ];
}

/// Linear RGB nach OKLab (Björn Ottosson, 2020).
List<double> oklab(List<double> rgb) {
  double cbrt(double x) => math.pow(x, 1 / 3).toDouble();
  final double l = cbrt(
    0.4122214708 * rgb[0] + 0.5363325363 * rgb[1] + 0.0514459929 * rgb[2],
  );
  final double m = cbrt(
    0.2119034982 * rgb[0] + 0.6806995451 * rgb[1] + 0.1073969566 * rgb[2],
  );
  final double s = cbrt(
    0.0883024619 * rgb[0] + 0.2817188376 * rgb[1] + 0.6299787005 * rgb[2],
  );
  return <double>[
    0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
  ];
}

/// Der Abstand zweier Farben in OKLab, so wie ein Auge mit [vision] sie sieht.
///
/// Rund 0,02 ist die kleinste Differenz, die man nebeneinander noch sieht.
/// Zum Vergleich: `allowed` und `allowedEdited` liegen 0,037 auseinander,
/// `allowed` und `blocked` unter Deuteranopie 0,057.
double perceivedDistance(Color a, Color b, String? vision) {
  final List<double> pa = oklab(seenAs(a, vision));
  final List<double> pb = oklab(seenAs(b, vision));
  double sum = 0;
  for (int i = 0; i < 3; i++) {
    sum += (pa[i] - pb[i]) * (pa[i] - pb[i]);
  }
  return math.sqrt(sum);
}

void main() {
  group('state colours', () {
    test('every_state_has_distinct_color_dark', () {
      final Set<int> seen = HStateColors.dark.all
          .map((Color color) => color.toARGB32())
          .toSet();
      expect(seen, hasLength(HFlowState.values.length));
    });

    test('every_state_has_distinct_color_light', () {
      final Set<int> seen = HStateColors.light.all
          .map((Color color) => color.toARGB32())
          .toSet();
      expect(seen, hasLength(HFlowState.values.length));
    });

    test('every state resolves in both themes', () {
      for (final HFlowState state in HFlowState.values) {
        final Color dark = FlowStateColor.of(state, Brightness.dark);
        final Color light = FlowStateColor.of(state, Brightness.light);
        expect(dark, isNot(light), reason: '${state.name} must be theme aware');
        expect(state.color(Brightness.dark), dark);
        expect(state.color(Brightness.light), light);
        expect(HTokens.dark.stateColor(state), dark);
        expect(HTokens.light.stateColor(state), light);
      }
    });

    test('state_colors_contrast_on_bg1', () {
      // The issue names bg1 and lBg1; the widgets also paint state colours on
      // bg2 and bg3 (selected row, secondary button, modal), so every surface
      // of the ladder is measured. bg1 and lBg1 are asserted on their own too,
      // so the acceptance criterion stays visible as a line of its own.
      for (final HFlowState state in HFlowState.values) {
        final Color dark = FlowStateColor.of(state, Brightness.dark);
        final Color light = FlowStateColor.of(state, Brightness.light);
        expect(
          wcagContrast(dark, HColors.bg1),
          greaterThanOrEqualTo(3.0),
          reason: '${state.name} on bg1',
        );
        expect(
          wcagContrast(light, HColors.lBg1),
          greaterThanOrEqualTo(3.0),
          reason: '${state.name} on lBg1',
        );
        final double darkWorst = worstOf(dark, darkSurfaces);
        expect(
          darkWorst,
          greaterThanOrEqualTo(3.0),
          reason:
              '${state.name} dark contrast is ${darkWorst.toStringAsFixed(2)}',
        );
        final double lightWorst = worstOf(light, lightSurfaces);
        expect(
          lightWorst,
          greaterThanOrEqualTo(3.0),
          reason:
              '${state.name} light contrast is '
              '${lightWorst.toStringAsFixed(2)}',
        );
      }
    });

    test('the derivation clamps against every surface of the ladder', () {
      expect(HColorDerivation.lightSurfaces, lightSurfaces);
      expect(HColorDerivation.darkSurfaces, darkSurfaces);
      // A clamp against the two lightest surfaces only is not enough: held
      // would pass on white and fail on the raised surfaces.
      final Color heldOnWhite = HColorDerivation.lightState(
        HColors.held,
        surfaces: const <Color>[HColors.lBg0, HColors.lBg1],
      );
      expect(worstOf(heldOnWhite, lightSurfaces), lessThan(3.0));
      expect(
        worstOf(HColorDerivation.lightState(HColors.held), lightSurfaces),
        greaterThanOrEqualTo(3.0),
      );
    });

    test('light states match the frozen table', () {
      for (final HFlowState state in HFlowState.values) {
        final Color light = FlowStateColor.of(state, Brightness.light);
        expect(
          light.toARGB32(),
          frozenLightStates[state],
          reason:
              '${state.name} derived to ${HColorDerivation.toHex(light)}; '
              'if the derivation changed on purpose, update the table',
        );
      }
    });

    test('light states are derived, never hand written', () {
      const Map<HFlowState, Color> sources = <HFlowState, Color>{
        HFlowState.held: HColors.held,
        HFlowState.allowed: HColors.allowed,
        HFlowState.allowedEdited: HColors.allowedEdited,
        HFlowState.blocked: HColors.blocked,
        HFlowState.timedOut: HColors.timedOut,
        HFlowState.autoRule: HColors.autoRule,
        HFlowState.passthroughLlm: HColors.passthrough,
        HFlowState.error: HColors.secret,
      };
      sources.forEach((HFlowState state, Color dark) {
        expect(
          HStateColors.light.resolve(state),
          HColorDerivation.lightState(dark),
          reason: state.name,
        );
        // The derivation never lightens and it keeps the alpha.
        expect(
          HSLColor.fromColor(HStateColors.light.resolve(state)).lightness,
          lessThanOrEqualTo(HSLColor.fromColor(dark).lightness - 0.12 + 0.01),
        );
        expect(HStateColors.light.resolve(state).a, closeTo(dark.a, 1e-6));
      });
    });

    test('auto rule is the allowed hue at sixty percent', () {
      expect(HColors.autoRule.a, closeTo(HColors.autoRuleOpacity, 0.01));
      expect(HColors.autoRule.r, closeTo(HColors.allowed.r, 1e-9));
      expect(HColors.autoRule.g, closeTo(HColors.allowed.g, 1e-9));
      expect(HColors.autoRule.b, closeTo(HColors.allowed.b, 1e-9));
    });

    test('allowed edited stays the teal it was before the accent turned', () {
      // Bis HUM-260 war die Fläche `allowed`, 18 % zum blauen Akzent gezogen.
      // Seit der Akzent gelb ist, steht sie als fester Wert: zum Gelb gezogen
      // rückte sie zum Grün hin statt vom Grün weg.
      expect(HColors.allowedEdited.toARGB32(), 0xFF57B99F);
      final Color towardsYellow = Color.lerp(
        HColors.allowed,
        HColors.accent,
        0.18,
      )!;
      expect(hueOf(towardsYellow), lessThan(hueOf(HColors.allowed)));
      expect(hueOf(HColors.allowedEdited), greaterThan(hueOf(HColors.allowed)));
      expect(HFlowState.allowedEdited.hasAccentDot, isTrue);
      expect(HFlowState.allowed.hasAccentDot, isFalse);
    });

    test('every state names an ARB key and a glyph', () {
      final Set<String> keys = HFlowState.values
          .map((HFlowState s) => s.l10nKey)
          .toSet();
      expect(keys, hasLength(HFlowState.values.length));
      const Map<HFlowState, String> expected = <HFlowState, String>{
        HFlowState.held: 'stateHeld',
        HFlowState.allowed: 'stateAllowed',
        HFlowState.allowedEdited: 'stateAllowedEdited',
        HFlowState.blocked: 'stateBlocked',
        HFlowState.timedOut: 'stateTimedOut',
        HFlowState.autoRule: 'stateAutoRule',
        HFlowState.passthroughLlm: 'statePassthroughLlm',
        HFlowState.error: 'stateError',
      };
      for (final HFlowState state in HFlowState.values) {
        expect(state.l10nKey, expected[state]);
        expect(HGlyph.values, contains(state.glyph));
      }
    });
  });

  group('contrast', () {
    // Jede Fläche, auf der eine Zustands- oder Methodenfarbe als Text stehen
    // kann: die vier Flächen der Leiter, dieselben vier mit der Zehn-Prozent-
    // Tönung derselben Farbe, und dieselben vier mit der Hover-, der Druck-
    // und der Haltefüllung eines Controls (`docs/UX.md` 6). Die Liste steht
    // hier ausgeschrieben und nicht als Verweis auf
    // `HColorDerivation.fillAlphas`, damit sie nicht mit der Palette
    // mitwandert; ein eigener Test hält die beiden Listen gleich.
    const List<double> alphas = <double>[
      0,
      HColors.tintAlpha,
      HColors.fillHoverAlpha,
      HColors.fillPressedAlpha,
      HColors.fillHoldAlpha,
    ];
    List<Color> backgrounds(Color area, List<Color> surfaces) {
      final List<Color> out = <Color>[];
      for (final Color surface in surfaces) {
        for (final double alpha in alphas) {
          out.add(
            alpha == 0
                ? surface
                : Color.alphaBlend(area.withValues(alpha: alpha), surface),
          );
        }
      }
      return out;
    }

    double worstText(Color text, Color area, List<Color> surfaces) =>
        worstOf(text, backgrounds(area, surfaces));

    test('the area palette is exactly what it claims: 3:1, not 4.5:1', () {
      // Der Grund, aus dem es die Textpalette gibt. Ohne diese Zeile liest
      // sich der Rest der Gruppe wie eine Verdopplung.
      final Map<HFlowState, double> lightArea = <HFlowState, double>{
        for (final HFlowState state in HFlowState.values)
          state: worstText(
            HStateColors.light.resolve(state),
            HStateColors.light.resolve(state),
            lightSurfaces,
          ),
      };
      for (final MapEntry<HFlowState, double> entry in lightArea.entries) {
        expect(
          entry.value,
          greaterThanOrEqualTo(2.4),
          reason: '${entry.key.name} is ${entry.value.toStringAsFixed(2)}',
        );
        expect(
          entry.value,
          lessThan(4.5),
          reason:
              'if ${entry.key.name} reached 4.5:1 as an area, the text '
              'palette would be pointless',
        );
      }
      // Die gemessenen Zahlen, damit ein Rückschritt hier auffällt und nicht
      // erst auf dem Schirm. Der schlechteste Fall ist seit der Aufnahme der
      // Haltefüllung in `fillAlphas` diese Füllung (`docs/UX.md` 6). Die
      // Orchidee, die `held` seit HUM-355 trägt, misst auf ihr 2,48:1; das
      // Cyan davor kam auf 2,44:1, das Amber vor HUM-260 auf 2,49:1.
      expect(lightArea[HFlowState.held]!, closeTo(2.48, 0.01));
      expect(lightArea[HFlowState.blocked]!, closeTo(2.95, 0.01));
      expect(lightArea[HFlowState.error]!, closeTo(2.49, 0.01));
    });

    test('every fill of the system is a fill the derivation saw', () {
      // Die vierte Füllung, die niemand misst, ist der Fehler, den dieser
      // Test verhindert: `HoldToConfirm` malte 20 % Zustandsfarbe, und die
      // Textableitung wusste nichts davon (`docs/UX.md` 6).
      expect(HColorDerivation.fillAlphas, alphas);
      expect(HColors.fillHoldAlpha, 0.20);
      // Die Haltefüllung ist die dunkelste Fläche, also der strenge Fall.
      expect(HColors.fillHoldAlpha, greaterThan(HColors.fillPressedAlpha));
      expect(HColors.fillPressedAlpha, greaterThan(HColors.fillHoverAlpha));
      expect(HColors.fillHoverAlpha, greaterThan(HColors.tintAlpha));
      // Und sie trägt Text: ohne die Aufnahme in `fillAlphas` misst die
      // Textvariante von `error` dunkel 4,44:1 auf ihr.
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        for (final HFlowState state in HFlowState.values) {
          final Color area = tokens.stateColor(state);
          final Color text = tokens.stateTextColor(state);
          for (final Color surface in tokens.colors.ladder) {
            final Color hold = Color.alphaBlend(
              area.withValues(alpha: HColors.fillHoldAlpha),
              surface,
            );
            final double ratio = wcagContrast(text, hold);
            expect(
              ratio,
              greaterThanOrEqualTo(HColorDerivation.textMinContrast),
              reason:
                  '${brightness.name} ${state.name} on its hold fill is '
                  '${ratio.toStringAsFixed(2)}',
            );
          }
        }
      }
    });

    test('the accent carries text and fills at 4.5:1 in both themes', () {
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final HSurfaceColors c = tokens.colors;
        // Die Fläche bleibt eine Fläche: 3:1, nicht mehr.
        expect(
          worstOf(c.accent, tokens.colors.ladder),
          greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
        );
        // Das Wort darauf erreicht 4,5:1, auch auf der eigenen Tönung und auf
        // jeder Füllung (`docs/UX.md` 6).
        final double text = worstText(c.accentText, c.accent, c.ladder);
        expect(
          text,
          greaterThanOrEqualTo(HColorDerivation.textMinContrast),
          reason: '${brightness.name} accentText is ${text.toStringAsFixed(2)}',
        );
        // Und der Akzent selbst trägt keines: das ist der Grund, aus dem es
        // die Variante gibt.
        if (brightness == Brightness.light) {
          expect(
            worstText(c.accent, c.accent, c.ladder),
            lessThan(HColorDerivation.textMinContrast),
          );
        }
        // Die gefüllte Variante: das Wort auf ihr erreicht 4,5:1.
        expect(
          wcagContrast(c.onAccent, c.accentFill),
          greaterThanOrEqualTo(HColorDerivation.textMinContrast),
        );
        // Und sie bleibt eine Fläche, die man auf jedem Untergrund sieht.
        expect(
          worstOf(c.accentFill, c.ladder),
          greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
        );
      }
      // Seit HUM-260 steht die Füllung in beiden Themes schon weit genug: der
      // dunkle Vordergrund erreicht Gelb und Ocker ohne Rückweichen. Weiß
      // erreichte den Ocker nicht; deshalb ist das Wort dunkel.
      expect(HTokens.dark.colors.accentFill, HColors.accent);
      expect(HTokens.light.colors.accentFill, HColors.lAccent);
      expect(
        wcagContrast(HColors.lBg1, HColors.lAccent),
        lessThan(HColorDerivation.textMinContrast),
      );
    });

    test('stateTextOf resolves an area colour of either theme', () {
      final HTokens light = HTokens.light;
      final HTokens dark = HTokens.dark;
      for (final HFlowState state in HFlowState.values) {
        // Die eigene Palette.
        expect(
          light.stateTextOf(light.stateColor(state)),
          light.stateTextColor(state),
          reason: state.name,
        );
        // Und die des anderen Themes: wer `HColors.held` schreibt statt
        // `tokens.state.held`, bekam vorher seine Farbe unverändert zurück
        // und malte bei rund 2,5:1.
        expect(
          light.stateTextOf(dark.stateColor(state)),
          light.stateTextColor(state),
          reason: state.name,
        );
        expect(
          dark.stateTextOf(light.stateColor(state)),
          dark.stateTextColor(state),
          reason: state.name,
        );
      }
      // Der Akzent ist eine Fläche wie die Zustandsfarben.
      expect(light.stateTextOf(HColors.lAccent), light.colors.accentText);
      expect(light.stateTextOf(HColors.accent), light.colors.accentText);
      expect(dark.stateTextOf(HColors.accent), dark.colors.accentText);
      // Die Textleiter kommt unverändert zurück.
      expect(light.stateTextOf(HColors.lFg1), HColors.lFg1);
      expect(dark.stateTextOf(HColors.fg0), HColors.fg0);
    });

    test('a derivation that cannot reach its floor fails loudly', () {
      // Beide Schleifen enden am Rand der Leiter. Ohne Zusicherung käme von
      // dort eine Farbe zurück, die die Grenze verfehlt, und niemand merkte
      // es (`docs/UX.md` 9).
      expect(
        () => HColorDerivation.textVariant(
          const Color(0xFFFFFFFF),
          surfaces: const <Color>[Color(0xFFFFFFFF)],
          minContrast: 21,
        ),
        throwsAssertionError,
      );
      expect(
        () => HColorDerivation.readableFill(
          const Color(0xFFFFFFFF),
          const Color(0xFFFFFFFF),
          minContrast: 21,
        ),
        throwsAssertionError,
      );
      // Der erreichbare Fall kommt durch und erreicht die Grenze wirklich.
      final Color fill = HColorDerivation.readableFill(
        HColors.lAccent,
        HColors.lBg1,
      );
      expect(
        wcagContrast(HColors.lBg1, fill),
        greaterThanOrEqualTo(HColorDerivation.textMinContrast),
      );
      // Ton und Sättigung bleiben; nur die Helligkeit weicht.
      final HSLColor before = HSLColor.fromColor(HColors.lAccent);
      final HSLColor after = HSLColor.fromColor(fill);
      expect(after.hue, closeTo(before.hue, 2.0));
      expect(after.lightness, lessThan(before.lightness));
    });

    test('every state colour carries text at 4.5:1 in both themes', () {
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final List<Color> surfaces = tokens.colors.ladder;
        for (final HFlowState state in HFlowState.values) {
          final Color area = tokens.stateColor(state);
          final Color text = tokens.stateTextColor(state);
          final double ratio = worstText(text, area, surfaces);
          expect(
            ratio,
            greaterThanOrEqualTo(HColorDerivation.textMinContrast),
            reason:
                '${brightness.name} ${state.name} text is '
                '${ratio.toStringAsFixed(2)}:1 on '
                '${HColorDerivation.toHex(area)}',
          );
        }
      }
    });

    test('every method hue carries its verb at 4.5:1 in both themes', () {
      const List<String> methods = <String>[
        'GET',
        'HEAD',
        'POST',
        'PUT',
        'PATCH',
        'DELETE',
        'PROPFIND',
      ];
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final List<Color> surfaces = tokens.colors.ladder;
        for (final String method in methods) {
          final Color area = tokens.method.of(method);
          final Color text = tokens.methodTextColor(method);
          final double ratio = worstText(text, area, surfaces);
          expect(
            ratio,
            greaterThanOrEqualTo(HColorDerivation.textMinContrast),
            reason:
                '${brightness.name} $method is '
                '${ratio.toStringAsFixed(2)}:1',
          );
        }
      }
    });

    test('the area palette is untouched by the text palette', () {
      // Flächen bleiben, wo sie sind: die Rail, der Bogen und die Tönung
      // hätten von 4,5:1 nichts, und `held` bei voller Sättigung wäre eine
      // andere Farbe.
      for (final HFlowState state in HFlowState.values) {
        expect(
          HStateColors.dark.resolve(state).toARGB32(),
          state == HFlowState.autoRule
              ? HColors.autoRule.toARGB32()
              : isNotNull,
          reason: state.name,
        );
        expect(
          HStateColors.light.resolve(state).toARGB32(),
          frozenLightStates[state],
          reason: state.name,
        );
      }
    });

    test('the text palettes match the frozen tables', () {
      for (final HFlowState state in HFlowState.values) {
        expect(
          HStateColors.darkText.resolve(state).toARGB32(),
          frozenDarkStateText[state],
          reason:
              '${state.name} derived to '
              '${HColorDerivation.toHex(HStateColors.darkText.resolve(state))}',
        );
        expect(
          HStateColors.lightText.resolve(state).toARGB32(),
          frozenLightStateText[state],
          reason:
              '${state.name} derived to '
              '${HColorDerivation.toHex(HStateColors.lightText.resolve(state))}',
        );
      }
    });

    test('the text variant keeps hue, saturation and alpha', () {
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        for (final HFlowState state in HFlowState.values) {
          final Color area = tokens.stateColor(state);
          final Color text = tokens.stateTextColor(state);
          expect(text.a, closeTo(area.a, 1e-6), reason: state.name);
          final HSLColor areaHsl = HSLColor.fromColor(area);
          final HSLColor textHsl = HSLColor.fromColor(text);
          // Der Ton bleibt, solange die Farbe ihn tragen kann. Nahe an
          // Schwarz oder Weiß tut sie das nicht mehr: `autoRule` hat 60 %
          // Deckkraft, und die einzige Helligkeit, mit der es hell 4,5:1
          // erreicht, liegt so dicht an Schwarz, dass das Runden auf acht Bit
          // je Kanal den Ton verschiebt. Das ist der Preis dafür, dass die
          // Textvariante das Alpha behält, statt eine zweite Farbe zu
          // erfinden.
          if (areaHsl.saturation > 0.05 &&
              textHsl.lightness > 0.1 &&
              textHsl.lightness < 0.9) {
            expect(textHsl.hue, closeTo(areaHsl.hue, 2.0), reason: state.name);
          }
          // Von den Flächen weg: im hellen Theme dunkler, im dunklen heller.
          if (brightness == Brightness.light) {
            expect(
              textHsl.lightness,
              lessThanOrEqualTo(areaHsl.lightness),
              reason: state.name,
            );
          } else {
            expect(
              textHsl.lightness,
              greaterThanOrEqualTo(areaHsl.lightness),
              reason: state.name,
            );
          }
        }
      }
    });

    test('the countdown arc reaches 3:1 on every surface it lies on', () {
      // Die Entscheidung aus `docs/UX.md` 9, Punkt 6: die verbrauchte Zeit
      // ist eine Lücke, keine Spur. Eine Spur bräuchte eine eigene Farbe, die
      // auf jeder Panelfläche zu sehen ist — die Haarlinie war das nicht, sie
      // misst hell 1,01:1 bis 1,19:1 gegen die vier Flächen — und gegen die
      // der Bogen trotzdem 3:1 erreicht. Der Bogen allein schafft seine 3:1
      // auf jeder Fläche, und die Lücke braucht kein Token.
      for (final Color surface in lightSurfaces) {
        expect(
          wcagContrast(HColors.lLine, surface),
          lessThan(1.27),
          reason:
              'die alte Spur war auf ${HColorDerivation.toHex(surface)} '
              'nicht zu sehen',
        );
      }
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        for (final HFlowState state in HFlowState.values) {
          final double ratio = worstOf(
            tokens.stateColor(state),
            tokens.colors.ladder,
          );
          expect(
            ratio,
            greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
            reason:
                '${brightness.name} ${state.name} arc is '
                '${ratio.toStringAsFixed(2)}',
          );
        }
      }
    });
  });

  group('HUM-260: yellow accent and a held that is not yellow', () {
    // Die drei Sehweisen, unter denen `held` von jeder anderen Farbe des
    // Systems unterscheidbar bleiben muss: normal und die beiden
    // Rot-Grün-Schwächen.
    const List<String?> visions = <String?>[null, 'protanopia', 'deuteranopia'];
    // Unter diesem Abstand gilt eine Farbe als zu nah an `held`: rund das
    // Doppelte des Abstands zwischen `allowed` und `allowedEdited` (0,037),
    // die das Glyph trennt. `held` steht oft ohne Nachbarn und muss allein
    // erkennbar sein.
    const double heldMinDistance = 0.08;

    test('the accent clears 3:1 on bg0 and bg1 in both themes', () {
      for (final (Color accent, List<Color> surfaces, String name)
          in <(Color, List<Color>, String)>[
            (HColors.accent, <Color>[HColors.bg0, HColors.bg1], 'dark'),
            (HColors.lAccent, <Color>[HColors.lBg0, HColors.lBg1], 'light'),
          ]) {
        for (final Color surface in surfaces) {
          final double ratio = wcagContrast(accent, surface);
          expect(
            ratio,
            greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
            reason:
                '$name accent on ${HColorDerivation.toHex(surface)} is '
                '${ratio.toStringAsFixed(2)}',
          );
        }
      }
      // Die gemessenen Zahlen, damit eine Verschiebung als Diff auffällt.
      expect(worstOf(HColors.accent, darkSurfaces), closeTo(8.21, 0.02));
      expect(wcagContrast(HColors.lAccent, HColors.lBg1), closeTo(3.89, 0.02));
      expect(worstOf(HColors.lAccent, lightSurfaces), closeTo(3.29, 0.02));
    });

    test('text on the accent is dark, never white, in both themes', () {
      for (final Brightness brightness in Brightness.values) {
        final HSurfaceColors c = HTokens.forBrightness(brightness).colors;
        expect(c.onAccent, HColors.onAccent, reason: brightness.name);
        for (final Color fill in <Color>[c.accent, c.accentFill]) {
          final double ratio = wcagContrast(c.onAccent, fill);
          expect(
            ratio,
            greaterThanOrEqualTo(HColorDerivation.textMinContrast),
            reason:
                '${brightness.name} onAccent on '
                '${HColorDerivation.toHex(fill)} is '
                '${ratio.toStringAsFixed(2)}',
          );
          // Weiß wäre dort unlesbar: das ist der Grund für das Token.
          expect(
            wcagContrast(const Color(0xFFFFFFFF), fill),
            lessThan(HColorDerivation.textMinContrast),
            reason: brightness.name,
          );
        }
        expect(c.onAccent.computeLuminance(), lessThan(0.02));
      }
      expect(
        wcagContrast(HColors.onAccent, HColors.accent),
        closeTo(9.81, 0.02),
      );
      expect(
        wcagContrast(HColors.onAccent, HColors.lAccent),
        closeTo(4.65, 0.02),
      );
    });

    test('both accents carry the hue of the brand', () {
      // Die Kachel des App-Icons läuft von #EBC05A nach #D49E34, 40 bis 42
      // Grad. Der helle Akzent ist dunkler, nicht anders getönt.
      for (final Color accent in <Color>[HColors.accent, HColors.lAccent]) {
        expect(hueOf(accent), inInclusiveRange(38.0, 46.0));
      }
      // `held` ist seit HUM-355 eine Orchidee, weder gelb noch blau. Der
      // HSL-Farbton ist hier nur eine billige Wache; maßgeblich ist der
      // OKLab-Test der Gruppe HUM-355 weiter unten.
      expect(hueOf(HColors.held), inInclusiveRange(280.0, 300.0));
    });

    test('held is far from every other state colour and the accent', () {
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final Color panel = tokens.colors.bg1;
        // Durchscheinende Farben (`autoRule`) so, wie sie auf dem Panel
        // stehen.
        Color onPanel(Color color) => Color.alphaBlend(color, panel);
        final Color held = onPanel(tokens.state.held);
        final Map<String, Color> others = <String, Color>{
          for (final HFlowState state in HFlowState.values)
            if (state != HFlowState.held)
              state.name: onPanel(tokens.stateColor(state)),
          'accent': onPanel(tokens.colors.accent),
        };
        for (final String? vision in visions) {
          for (final MapEntry<String, Color> other in others.entries) {
            final double d = perceivedDistance(held, other.value, vision);
            expect(
              d,
              greaterThanOrEqualTo(heldMinDistance),
              reason:
                  '${brightness.name} held vs ${other.key} under '
                  '${vision ?? 'normal vision'} is ${d.toStringAsFixed(3)}',
            );
          }
        }
      }
    });

    test('the old amber held would fail the distance check', () {
      // Der Gegenbeweis, ohne den die Prüfung oben nichts bewiese: das alte
      // `held` (#E0B24A) liegt neben dem neuen Akzent in jeder Sehweise unter
      // der Grenze.
      for (final String? vision in visions) {
        expect(
          perceivedDistance(const Color(0xFFE0B24A), HColors.accent, vision),
          lessThan(heldMinDistance),
          reason: vision ?? 'normal vision',
        );
      }
      // Und die Simulation tut etwas: unter Deuteranopie rücken `allowed` und
      // `blocked` sichtbar zusammen.
      expect(
        perceivedDistance(HColors.allowed, HColors.blocked, 'deuteranopia'),
        lessThan(perceivedDistance(HColors.allowed, HColors.blocked, null) / 2),
      );
    });

    test('the primary button moves away from its dark word', () {
      // Ruhe, Hover und Druck sind drei verschiedene Farben, und auf jeder
      // steht das dunkle Wort bei 4,5:1. Die alte Regel dunkelte im hellen
      // Theme beim Hover ab und nahm dem Wort damit die Grenze (3,84:1).
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final List<Color> fills =
            <Set<WidgetState>>[
                  const <WidgetState>{},
                  const <WidgetState>{WidgetState.hovered},
                  const <WidgetState>{WidgetState.pressed},
                ]
                .map(
                  (Set<WidgetState> states) => HShadcnButtonStyle.fillOf(
                    tokens,
                    HShadcnButtonRole.primary,
                    states,
                  ),
                )
                .toList();
        expect(fills.toSet(), hasLength(3), reason: brightness.name);
        for (final Color fill in fills) {
          expect(
            wcagContrast(tokens.colors.onAccent, fill),
            greaterThanOrEqualTo(HColorDerivation.textMinContrast),
            reason: '${brightness.name} ${HColorDerivation.toHex(fill)}',
          );
        }
        // Hover hellt auf, weg vom dunklen Wort.
        expect(
          fills[1].computeLuminance(),
          greaterThan(fills[0].computeLuminance()),
          reason: brightness.name,
        );
      }
    });

    test('the primary button steps visibly on hover and on press', () {
      // HUM-272: im hellen Theme lagen Ruhe, Hover und Druck 0,011 und 0,012
      // auseinander, unter der Schwelle dessen, was man überhaupt sieht. Der
      // Abstand wird hier mit dem OKLab dieser Datei gemessen und nicht mit
      // dem der Ableitung, damit ein Fehler dort nicht beide Seiten zugleich
      // verschiebt.
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final HSurfaceColors c = tokens.colors;
        Color fill(Set<WidgetState> states) => HShadcnButtonStyle.fillOf(
          tokens,
          HShadcnButtonRole.primary,
          states,
        );
        final Color rest = fill(const <WidgetState>{});
        final Color hover = fill(const <WidgetState>{WidgetState.hovered});
        final Color pressed = fill(const <WidgetState>{WidgetState.pressed});
        expect(hover, c.accentFillHover, reason: brightness.name);
        expect(pressed, c.accentFillPressed, reason: brightness.name);
        expect(
          perceivedDistance(rest, hover, null),
          greaterThanOrEqualTo(HColorDerivation.interactionStepMin),
          reason: '${brightness.name} rest to hover',
        );
        // Vom Hover in den Druck trägt die Farbe nur einen Teil des Schritts,
        // den Rest der Ring (Variante V2, Owner 2026-10-22). Die Farbe hält
        // trotzdem eine Untergrenze über der Sichtbarkeitsschwelle; den Ring
        // prüft der Test darunter.
        expect(
          perceivedDistance(hover, pressed, null),
          greaterThanOrEqualTo(HColorDerivation.interactionJumpMin),
          reason: '${brightness.name} hover to pressed',
        );
        // Ein Tastendruck springt ohne Hover von der Ruhe in den Druck; auch
        // dieser Schritt muss über der Sichtbarkeitsschwelle liegen.
        expect(
          perceivedDistance(rest, pressed, null),
          greaterThanOrEqualTo(HColorDerivation.interactionJumpMin),
          reason: '${brightness.name} rest to pressed',
        );
        // Kräftig, nicht blass: der erste Entwurf nahm dem Hover Buntheit,
        // und der Ocker wurde khakifarben (Owner, 2026-10-22). Hover ist
        // satter als die Ruhe, der Druck mindestens so satt wie der Hover.
        double chroma(Color color) {
          final List<double> lab = oklab(seenAs(color, null));
          return math.sqrt(lab[1] * lab[1] + lab[2] * lab[2]);
        }

        expect(
          chroma(hover),
          greaterThan(chroma(rest)),
          reason: '${brightness.name} hover is not more saturated than rest',
        );
        expect(
          chroma(pressed),
          greaterThanOrEqualTo(chroma(hover)),
          reason: '${brightness.name} pressed is not more saturated than hover',
        );
        for (final Color state in <Color>[rest, hover, pressed]) {
          final String hex = HColorDerivation.toHex(state);
          expect(state.a, 1.0, reason: '${brightness.name} $hex');
          expect(
            wcagContrast(c.onAccent, state),
            greaterThanOrEqualTo(HColorDerivation.textMinContrast),
            reason: '${brightness.name} word on $hex',
          );
          for (final Color surface in c.ladder) {
            expect(
              wcagContrast(state, surface),
              greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
              reason:
                  '${brightness.name} $hex as area on '
                  '${HColorDerivation.toHex(surface)}',
            );
          }
        }
      }
    });

    test('only the pressed primary button carries the ring', () {
      // HUM-272, V2: der Ring ist der zweite Träger des Druckschritts. Er
      // steht nur im Druck, ist ein Bestandteil einer Bedienung und braucht
      // deshalb 3:1 gegen die Füllung, auf der er liegt (WCAG 1.4.11).
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final HSurfaceColors c = tokens.colors;
        BoxDecoration paint(Set<WidgetState> states) =>
            HShadcnButtonStyle.decoration(
              tokens,
              HShadcnButtonRole.primary,
              states,
            ) as BoxDecoration;
        final BoxDecoration rest = paint(const <WidgetState>{});
        final BoxDecoration hover = paint(const <WidgetState>{
          WidgetState.hovered,
        });
        final BoxDecoration pressed = paint(const <WidgetState>{
          WidgetState.pressed,
        });
        expect(rest.border!.top.color, rest.color, reason: brightness.name);
        expect(hover.border!.top.color, hover.color, reason: brightness.name);
        expect(
          pressed.border!.top.color,
          c.accentPressedRing,
          reason: brightness.name,
        );
        expect(
          pressed.border!.top.color,
          isNot(pressed.color),
          reason: '${brightness.name}: the pressed button has no ring',
        );
        // Eine Breite für alle Zustände: der Ring darf nichts verschieben.
        for (final BoxDecoration d in <BoxDecoration>[rest, hover, pressed]) {
          expect(d.border!.top.width, 1.0, reason: brightness.name);
        }
        expect(
          wcagContrast(c.accentPressedRing, pressed.color!),
          greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
          reason:
              '${brightness.name} ring '
              '${HColorDerivation.toHex(c.accentPressedRing)} on '
              '${HColorDerivation.toHex(pressed.color!)}',
        );
      }
    });

    test('the OKLab of the derivation matches the reference', () {
      // Die Ableitung trägt ihr eigenes OKLab; es muss dasselbe messen wie
      // das dieser Datei, sonst stünde die Schwelle auf zwei Maßstäben.
      for (final Color color in <Color>[
        HColors.accent,
        HColors.lAccent,
        HColors.onAccent,
        HColors.info,
        HColors.lBg3,
      ]) {
        expect(
          HColorDerivation.perceivedDistance(color, HColors.bg0),
          closeTo(perceivedDistance(color, HColors.bg0, null), 1e-9),
          reason: HColorDerivation.toHex(color),
        );
      }
      // Und genau auf den Paaren, an denen die Schwelle hängt.
      for (final Brightness brightness in Brightness.values) {
        final HSurfaceColors c = HTokens.forBrightness(brightness).colors;
        for (final (Color a, Color b) in <(Color, Color)>[
          (c.accentFill, c.accentFillHover),
          (c.accentFillHover, c.accentFillPressed),
          (c.accentFill, c.accentFillPressed),
        ]) {
          expect(
            HColorDerivation.perceivedDistance(a, b),
            closeTo(perceivedDistance(a, b, null), 1e-9),
            reason:
                '${brightness.name} ${HColorDerivation.toHex(a)} '
                'to ${HColorDerivation.toHex(b)}',
          );
        }
      }
    });

    test('a closed window never passes silently as an unchanged fill', () {
      // Findet die Ableitung keinen Schritt, der Wort und Fläche hält, gibt
      // sie die Ruhefarbe zurück. Das darf nie still durchgehen: ein Hover,
      // der aussieht wie die Ruhe, ist genau der Fehler aus HUM-272.
      for (final Brightness brightness in Brightness.values) {
        final HSurfaceColors c = HTokens.forBrightness(brightness).colors;
        expect(
          c.accentFillHover,
          isNot(c.accentFill),
          reason: '${brightness.name}: hover fill equals the resting fill',
        );
        expect(
          c.accentFillPressed,
          isNot(c.accentFill),
          reason: '${brightness.name}: pressed fill equals the resting fill',
        );
        expect(
          c.accentFillPressed,
          isNot(c.accentFillHover),
          reason: '${brightness.name}: pressed fill equals the hover fill',
        );
      }
      // Und die Ableitung meldet ein geschlossenes Fenster wirklich mit der
      // Ruhefarbe: ein Wort, das schon auf der Ruhefarbe unter 4,5:1 liegt,
      // lässt keinen Schritt zu.
      const Color fill = Color(0xFF808080);
      const Color word = Color(0xFF909090);
      expect(
        HColorDerivation.fillHover(fill, word, HColorDerivation.lightSurfaces),
        fill,
      );
      // Die Ränder der Helligkeit: Schwarz unter Weiß will beim Hover unter
      // null, Weiß unter Schwarz über eins. Die Ableitung überspringt, was
      // es nicht gibt, statt daran zu scheitern: heraus kommt die Ruhefarbe
      // oder ein Schritt, der Wort und Fläche hält.
      const Color black = Color(0xFF000000);
      const Color white = Color(0xFFFFFFFF);
      for (final (Color f, Color w) in <(Color, Color)>[
        (black, white),
        (white, black),
      ]) {
        for (final List<Color> surfaces in <List<Color>>[
          HColorDerivation.darkSurfaces,
          HColorDerivation.lightSurfaces,
        ]) {
          for (final Color step in <Color>[
            HColorDerivation.fillHover(f, w, surfaces),
            HColorDerivation.fillPressed(f, w, surfaces),
          ]) {
            if (step == f) {
              continue;
            }
            expect(
              wcagContrast(w, step),
              greaterThanOrEqualTo(HColorDerivation.textMinContrast),
            );
            expect(
              worstOf(step, surfaces),
              greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
            );
          }
        }
      }
    });

    test('warning is the brand yellow, info a quiet neutral', () {
      expect(HColors.warning, HColors.accent);
      expect(HColors.lWarning, HColors.lAccent);
      // Seit HUM-355 kein Blau mehr: ein Silber und sein Graphit.
      expect(HColors.info.toARGB32(), 0xFFE0E0E0);
      expect(HColors.lInfo.toARGB32(), 0xFF404040);
      expect(HTokens.dark.colors.warning, HColors.warning);
      expect(HTokens.light.colors.warning, HColors.lWarning);
      expect(HTokens.dark.colors.info, HColors.info);
      expect(HTokens.light.colors.info, HColors.lInfo);
      // Eine Warnung ist nie `held`: `held` heißt ausschließlich „gehalten".
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        expect(tokens.colors.warning, isNot(tokens.state.held));
        expect(tokens.colors.info, isNot(tokens.colors.accent));
      }
    });

    test('warning and info carry area and word like every state colour', () {
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final HSurfaceColors c = tokens.colors;
        for (final (String name, Color area, Color text)
            in <(String, Color, Color)>[
              ('warning', c.warning, c.warningText),
              ('info', c.info, c.infoText),
            ]) {
          final double areaRatio = worstOf(area, c.ladder);
          expect(
            areaRatio,
            greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
            reason:
                '${brightness.name} $name area is '
                '${areaRatio.toStringAsFixed(2)}',
          );
          // Das Wort auf allen Flächen und auf der eigenen Tönung und
          // Füllung, wie bei jeder Zustandsfarbe (`docs/UX.md` 6).
          final double textRatio = worstOf(
            text,
            HColorDerivation.textBackgrounds(area, c.ladder),
          );
          expect(
            textRatio,
            greaterThanOrEqualTo(HColorDerivation.textMinContrast),
            reason:
                '${brightness.name} $name text is '
                '${textRatio.toStringAsFixed(2)}',
          );
          // Ein Badge, dem jemand die Fläche reicht, schreibt von selbst in
          // der Textvariante.
          expect(tokens.stateTextOf(area), text, reason: name);
        }
      }
    });

    test('outflow carries area and word and stands apart (HUM-516)', () {
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final HSurfaceColors c = tokens.colors;
        final double areaRatio = worstOf(c.outflow, c.ladder);
        expect(
          areaRatio,
          greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
          reason: '${brightness.name} outflow area is $areaRatio',
        );
        final double textRatio = worstOf(
          c.outflowText,
          HColorDerivation.textBackgrounds(c.outflow, c.ladder),
        );
        expect(
          textRatio,
          greaterThanOrEqualTo(HColorDerivation.textMinContrast),
          reason: '${brightness.name} outflow text is $textRatio',
        );
        expect(tokens.stateTextOf(c.outflow), c.outflowText);
        // Orange, nicht das Gelb der Warnung, nicht das Rot der Fehler und
        // Sperren, nicht die Orchidee des Haltens.
        for (final (String name, Color other) in <(String, Color)>[
          ('warning', c.warning),
          ('accent', c.accent),
          ('error', tokens.state.error),
          ('blocked', tokens.state.blocked),
          ('held', tokens.state.held),
        ]) {
          final double d = perceivedDistance(c.outflow, other, null);
          expect(
            d,
            greaterThanOrEqualTo(heldMinDistance),
            reason:
                '${brightness.name} outflow/$name is ${d.toStringAsFixed(3)}',
          );
        }
        for (final String? vision in visions) {
          expect(
            perceivedDistance(c.outflow, tokens.state.held, vision),
            greaterThanOrEqualTo(heldMinDistance),
            reason: '${brightness.name} outflow/held under $vision',
          );
        }
      }
    });

    test('info, warning and held never share a family', () {
      // Gelb heißt Achtung, Silber heißt Auskunft, Orchidee heißt gehalten.
      // Info und Warnung stehen immer mit ihrem Wort da (`HDiagnosticCard`);
      // der Abstand sorgt dafür, dass die Farbe dem Wort nicht widerspricht.
      // Seit HUM-355 steht auch `info/held` in der Liste: Silber und die
      // helle Orchidee rücken unter Deuteranopie am nächsten zusammen.
      for (final Brightness brightness in Brightness.values) {
        final HSurfaceColors c = HTokens.forBrightness(brightness).colors;
        final Color held = HTokens.forBrightness(brightness).state.held;
        for (final String? vision in visions) {
          for (final (String name, Color a, Color b)
              in <(String, Color, Color)>[
                ('info/warning', c.info, c.warning),
                ('info/accent', c.info, c.accent),
                ('warning/held', c.warning, held),
                ('info/held', c.info, held),
              ]) {
            final double d = perceivedDistance(a, b, vision);
            expect(
              d,
              greaterThanOrEqualTo(heldMinDistance),
              reason:
                  '${brightness.name} $name under '
                  '${vision ?? 'normal vision'} is ${d.toStringAsFixed(3)}',
            );
          }
        }
      }
    });

    test('the methods that borrow held and the accent follow them', () {
      expect(HColors.methodPutPatch, HColors.held);
      expect(HColors.methodGet, HColors.accent);
      expect(HTokens.light.method.putPatch, HStateColors.light.held);
      expect(HTokens.light.method.get, HColors.lAccent);
    });

    test('the terminal answers yellow with yellow and cyan with cyan', () {
      // Seit HUM-355 trägt die Oberfläche weder Blau noch Cyan; das Terminal
      // behält beide, weil ein Agent mit `ESC [ 34 m` und `ESC [ 36 m` zwei
      // Dinge meint. Cyan ist deshalb nicht mehr `held`.
      // ANSI: schwarz, rot, grün, gelb, blau, magenta, cyan, weiß.
      for (final HTerminalPalette palette in <HTerminalPalette>[
        HTerminalPalette.dark,
        HTerminalPalette.light,
      ]) {
        for (final List<Color> ramp in <List<Color>>[
          palette.normal,
          palette.bright,
        ]) {
          expect(hueOf(ramp[3]), inInclusiveRange(38.0, 60.0));
          expect(hueOf(ramp[4]), inInclusiveRange(210.0, 240.0));
          expect(hueOf(ramp[6]), inInclusiveRange(180.0, 205.0));
        }
      }
      expect(HTerminalPalette.dark.normal[3], HColors.accent);
      expect(HTerminalPalette.dark.normal[6].toARGB32(), 0xFF79C9EC);
      expect(HTerminalPalette.dark.normal[6], isNot(HColors.held));
    });
  });

  group('HUM-355: neutral greys and no blue next to the yellow', () {
    // Die Buntheit in OKLab, ab der ein Grau sichtbar getönt ist. Ein reines
    // Grau misst 0 (bis auf Rundung); die alte Leiter lag bei 0,008 (`bg0`)
    // bis 0,039 (`lineStrong`), `bg1` bei 0,0185.
    const double greyChromaMax = 0.004;

    double chroma(Color color) {
      final List<double> lab = oklab(seenAs(color, null));
      return math.sqrt(lab[1] * lab[1] + lab[2] * lab[2]);
    }

    /// Der Ton in OKLab, 0 bis 360 Grad.
    double okHue(Color color) {
      final List<double> lab = oklab(seenAs(color, null));
      return (math.atan2(lab[2], lab[1]) * 180 / math.pi) % 360;
    }

    const Map<String, Color> greys = <String, Color>{
      'bg0': HColors.bg0,
      'bg1': HColors.bg1,
      'bg2': HColors.bg2,
      'bg3': HColors.bg3,
      'line': HColors.line,
      'lineStrong': HColors.lineStrong,
      'fg0': HColors.fg0,
      'fg1': HColors.fg1,
      'fg2': HColors.fg2,
      'onAccent': HColors.onAccent,
      'timedOut': HColors.timedOut,
      'info': HColors.info,
      'lBg0': HColors.lBg0,
      'lBg1': HColors.lBg1,
      'lBg2': HColors.lBg2,
      'lBg3': HColors.lBg3,
      'lLine': HColors.lLine,
      'lLineStrong': HColors.lLineStrong,
      'lFg0': HColors.lFg0,
      'lFg1': HColors.lFg1,
      'lFg2': HColors.lFg2,
      'lInfo': HColors.lInfo,
    };

    test('no grey token carries a hue', () {
      greys.forEach((String name, Color color) {
        expect(
          chroma(color),
          lessThanOrEqualTo(greyChromaMax),
          reason:
              '$name ${HColorDerivation.toHex(color)} has OKLab chroma '
              '${chroma(color).toStringAsFixed(4)}',
        );
      });
      // Und was aus der Leiter abgeleitet wird, bleibt unbunt: die Flächen
      // des Themes, das abgeleitete `timedOut` und seine Textvariante.
      for (final HTokens tokens in <HTokens>[HTokens.dark, HTokens.light]) {
        for (final Color color in <Color>[
          ...tokens.colors.ladder,
          tokens.state.timedOut,
          tokens.stateText.timedOut,
          tokens.colors.infoText,
          tokens.method.of('PROPFIND'),
        ]) {
          expect(
            chroma(color),
            lessThanOrEqualTo(greyChromaMax),
            reason:
                '${tokens.brightness.name} ${HColorDerivation.toHex(color)}',
          );
        }
      }
    });

    test('the threshold bites: the old blue ladder fails it', () {
      // Der Gegenbeweis: ohne ihn bewiese die Prüfung oben nichts.
      for (final Color old in <Color>[
        const Color(0xFF0F1115), // bg0
        const Color(0xFF151821), // bg1
        const Color(0xFF6B7186), // fg2
        const Color(0xFFE9ECF3), // lBg3
      ]) {
        expect(chroma(old), greaterThan(greyChromaMax));
      }
    });

    test('every text step reads on every surface of its ladder', () {
      // fg0 und fg1 tragen Text (4,5:1), fg2 ist die ausgenommene Stufe des
      // Deaktivierten und hält die 3:1 einer Fläche (`docs/UX.md` 6).
      for (final (
            String theme,
            List<Color> surfaces,
            Color f0,
            Color f1,
            Color f2,
          )
          in <(String, List<Color>, Color, Color, Color)>[
            ('dark', darkSurfaces, HColors.fg0, HColors.fg1, HColors.fg2),
            ('light', lightSurfaces, HColors.lFg0, HColors.lFg1, HColors.lFg2),
          ]) {
        for (final Color surface in surfaces) {
          final String on = '$theme on ${HColorDerivation.toHex(surface)}';
          expect(
            wcagContrast(f0, surface),
            greaterThanOrEqualTo(4.5),
            reason: on,
          );
          expect(
            wcagContrast(f1, surface),
            greaterThanOrEqualTo(4.5),
            reason: on,
          );
          expect(
            wcagContrast(f2, surface),
            greaterThanOrEqualTo(3.0),
            reason: on,
          );
        }
      }
      // Die gemessenen Zahlen aus den Doc-Kommentaren, auf der jeweils
      // strengsten Fläche, damit eine Verschiebung als Diff auffällt.
      expect(wcagContrast(HColors.fg0, HColors.bg3), closeTo(12.35, 0.01));
      expect(wcagContrast(HColors.fg1, HColors.bg3), closeTo(6.36, 0.01));
      expect(wcagContrast(HColors.fg2, HColors.bg3), closeTo(3.06, 0.01));
      expect(wcagContrast(HColors.lFg0, HColors.lBg3), closeTo(15.03, 0.01));
      expect(wcagContrast(HColors.lFg1, HColors.lBg3), closeTo(6.72, 0.01));
      expect(wcagContrast(HColors.lFg2, HColors.lBg3), closeTo(3.25, 0.01));
      // `lineStrong` ist die Druckfläche neutraler Controls und trägt dort
      // `fg1`.
      expect(
        wcagContrast(HColors.fg1, HColors.lineStrong),
        closeTo(4.57, 0.01),
      );
      expect(wcagContrast(HColors.lInfo, HColors.lBg3), closeTo(8.78, 0.01));
    });

    test('accent and onAccent hold on the neutral ladder', () {
      for (final Color surface in darkSurfaces) {
        expect(
          wcagContrast(HColors.accent, surface),
          greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
        );
      }
      for (final Color surface in lightSurfaces) {
        expect(
          wcagContrast(HColors.lAccent, surface),
          greaterThanOrEqualTo(HColorDerivation.areaMinContrast),
        );
      }
      expect(HColors.onAccent.computeLuminance(), lessThan(0.02));
      expect(
        wcagContrast(HColors.onAccent, HColors.accent),
        closeTo(9.81, 0.02),
      );
      expect(
        wcagContrast(HColors.onAccent, HColors.lAccent),
        closeTo(4.65, 0.02),
      );
    });

    test('every state colour reads on bg0 to bg3 in both themes', () {
      for (final HTokens tokens in <HTokens>[HTokens.dark, HTokens.light]) {
        for (final HFlowState state in HFlowState.values) {
          for (final Color surface in tokens.colors.ladder) {
            final double area = wcagContrast(tokens.stateColor(state), surface);
            final double text = wcagContrast(
              tokens.stateTextColor(state),
              surface,
            );
            final String name =
                '${tokens.brightness.name} ${state.name} on '
                '${HColorDerivation.toHex(surface)}';
            expect(area, greaterThanOrEqualTo(3.0), reason: '$name area');
            expect(text, greaterThanOrEqualTo(4.5), reason: '$name text');
          }
        }
      }
    });

    test('held and info carry no blue, in neither theme', () {
      // Blau und Cyan reichen in OKLab von rund 195 bis 285 Grad: das alte
      // `held` (#79C9EC) lag bei 228, das alte `info` (#7C9CF5) bei 268.
      bool isBlue(Color color) {
        if (chroma(color) <= greyChromaMax) {
          return false;
        }
        final double hue = okHue(color);
        return hue >= 195 && hue <= 285;
      }

      expect(isBlue(const Color(0xFF79C9EC)), isTrue, reason: 'old held');
      expect(isBlue(const Color(0xFF7C9CF5)), isTrue, reason: 'old info');
      expect(isBlue(const Color(0xFF5B7FE6)), isTrue, reason: 'old lInfo');
      for (final HTokens tokens in <HTokens>[HTokens.dark, HTokens.light]) {
        for (final (String name, Color color) in <(String, Color)>[
          ('held', tokens.state.held),
          ('heldText', tokens.stateText.held),
          ('info', tokens.colors.info),
          ('infoText', tokens.colors.infoText),
          ('PUT', tokens.method.of('PUT')),
        ]) {
          expect(
            isBlue(color),
            isFalse,
            reason:
                '${tokens.brightness.name} $name '
                '${HColorDerivation.toHex(color)} has OKLab hue '
                '${okHue(color).toStringAsFixed(0)}',
          );
        }
      }
    });
  });

  group('token tables', () {
    test('BACKLOG hexes are literal', () {
      // Seit HUM-355 unbunt: die Leiter aus BACKLOG 5 hatte einen blauen
      // Stich (Ton ~230), die Werte hier sind reine Graustufen derselben
      // Leuchtdichte.
      expect(HColors.bg0.toARGB32(), 0xFF111111);
      expect(HColors.bg1.toARGB32(), 0xFF171717);
      expect(HColors.bg2.toARGB32(), 0xFF1E1E1E);
      expect(HColors.bg3.toARGB32(), 0xFF262626);
      expect(HColors.line.toARGB32(), 0xFF2E2E2E);
      expect(HColors.lineStrong.toARGB32(), 0xFF3D3D3D);
      expect(HColors.fg0.toARGB32(), 0xFFE8E8E8);
      expect(HColors.fg1.toARGB32(), 0xFFA8A8A8);
      expect(HColors.fg2.toARGB32(), 0xFF707070);
      // Seit HUM-260: Gelb der Marke als Akzent und ein dunkler Vordergrund
      // auf dem Akzent in beiden Themes; seit HUM-355 `held` eine Orchidee.
      expect(HColors.accent.toARGB32(), 0xFFE8B84B);
      expect(HColors.onAccent.toARGB32(), 0xFF161616);
      expect(HColors.held.toARGB32(), 0xFFD8B1E1);
      expect(HColors.allowed.toARGB32(), 0xFF4FBF8C);
      expect(HColors.blocked.toARGB32(), 0xFFE5646E);
      expect(HColors.timedOut.toARGB32(), 0xFF909090);
      expect(HColors.passthrough.toARGB32(), 0xFFB48AF0);
      expect(HColors.secret.toARGB32(), 0xFFF0784F);
      expect(HColors.lBg0.toARGB32(), 0xFFFBFBFB);
      expect(HColors.lBg1.toARGB32(), 0xFFFFFFFF);
      expect(HColors.lBg2.toARGB32(), 0xFFF5F5F5);
      expect(HColors.lBg3.toARGB32(), 0xFFECECEC);
      expect(HColors.lLine.toARGB32(), 0xFFE5E5E5);
      expect(HColors.lLineStrong.toARGB32(), 0xFFCFCFCF);
      expect(HColors.lFg0.toARGB32(), 0xFF181818);
      expect(HColors.lFg1.toARGB32(), 0xFF515151);
      expect(HColors.lFg2.toARGB32(), 0xFF828282);
      expect(HColors.lAccent.toARGB32(), 0xFFA57A1C);
      expect(HColors.tintAlpha, 0.10);
      expect(HColors.fillHoverAlpha, 0.14);
      expect(HColors.fillPressedAlpha, 0.18);
      expect(HColors.fillHoldAlpha, 0.20);
    });

    test('tokens differ between light and dark', () {
      expect(HTokens.dark.brightness, Brightness.dark);
      expect(HTokens.light.brightness, Brightness.light);
      final HSurfaceColors dark = HTokens.dark.colors;
      final HSurfaceColors light = HTokens.light.colors;
      expect(dark.bg0, isNot(light.bg0));
      expect(dark.bg1, isNot(light.bg1));
      expect(dark.bg2, isNot(light.bg2));
      expect(dark.bg3, isNot(light.bg3));
      expect(dark.line, isNot(light.line));
      expect(dark.lineStrong, isNot(light.lineStrong));
      expect(dark.fg0, isNot(light.fg0));
      expect(dark.fg1, isNot(light.fg1));
      expect(dark.fg2, isNot(light.fg2));
      expect(dark.accent, isNot(light.accent));
      // The dark ladder rises, the light ladder falls.
      expect(
        dark.bg0.computeLuminance(),
        lessThan(dark.bg3.computeLuminance()),
      );
      expect(
        light.bg0.computeLuminance(),
        greaterThan(light.bg3.computeLuminance()),
      );
      // Scales are theme independent.
      expect(HTokens.dark.spacing.unit, HTokens.light.spacing.unit);
      expect(HTokens.dark.typography.ui13, HTokens.light.typography.ui13);
      expect(HTokens.dark.motion.enter, HTokens.light.motion.enter);
    });

    test('primary text clears 4.5:1 on the panel surface', () {
      expect(
        HColorDerivation.contrast(HColors.fg0, HColors.bg1),
        greaterThanOrEqualTo(4.5),
      );
      expect(
        HColorDerivation.contrast(HColors.lFg0, HColors.lBg1),
        greaterThanOrEqualTo(4.5),
      );
    });

    test('method_badge_colors_are_not_state_colors', () {
      // The constants are what the badge paints in the dark theme, so the
      // assertion runs over the code path the widget uses, in both themes.
      for (final HTokens tokens in <HTokens>[HTokens.dark, HTokens.light]) {
        for (final String method in <String>[
          'GET',
          'HEAD',
          'POST',
          'PUT',
          'PATCH',
          'DELETE',
          'PROPFIND',
        ]) {
          final Color color = HMethodBadge.colorFor(method, tokens);
          final String name = '${tokens.brightness.name} $method';
          expect(color, isNot(tokens.state.blocked), reason: name);
          expect(color, isNot(tokens.state.error), reason: name);
          expect(color, isNot(HColors.blocked), reason: name);
          expect(color, isNot(HColors.secret), reason: name);
        }
        // DELETE borrows the blocked hue, but never at full strength: the
        // same hue and saturation at seventy percent alpha. In the light theme
        // its lightness is lower than the state colour's, because a
        // translucent colour needs a darker base than an opaque one to reach
        // 3:1 over the light surfaces.
        final Color delete = HMethodBadge.colorFor('DELETE', tokens);
        final HSLColor deleteHsl = HSLColor.fromColor(delete);
        final HSLColor blockedHsl = HSLColor.fromColor(tokens.state.blocked);
        expect(delete.a, closeTo(0.7, 0.01), reason: tokens.brightness.name);
        expect(deleteHsl.hue, closeTo(blockedHsl.hue, 1.0));
        expect(deleteHsl.saturation, closeTo(blockedHsl.saturation, 0.02));
        expect(deleteHsl.lightness, lessThanOrEqualTo(blockedHsl.lightness));
      }
    });

    test('the light DELETE hue is derived, not faded', () {
      // Fading the light blocked colour to seventy percent composites to
      // 2.8:1 on the raised light surfaces; that is why the table does not do
      // it. The derivation clamps the translucent colour against every light
      // surface instead.
      final Color faded = HColorDerivation.fade(
        HStateColors.light.blocked,
        0.7,
      );
      expect(worstOf(faded, lightSurfaces), lessThan(3.0));
      expect(
        HTokens.light.method.delete,
        HColorDerivation.lightState(HColors.methodDelete),
      );
      expect(
        HTokens.light.method.delete.a,
        closeTo(HColors.methodDelete.a, 1e-6),
      );
      expect(HTokens.dark.method.all, <Color>[
        HColors.methodGet,
        HColors.methodPost,
        HColors.methodPutPatch,
        HColors.methodDelete,
        HColors.fg2,
      ]);
    });

    test('light method and state colours clear 3:1 on every light surface', () {
      const List<String> methodNames = <String>[
        'GET',
        'POST',
        'PUT/PATCH',
        'DELETE',
        'unknown',
      ];
      const List<String> surfaceNames = <String>[
        'lBg0',
        'lBg1',
        'lBg2',
        'lBg3',
      ];
      final List<Color> methods = HTokens.light.method.all;
      expect(methods, hasLength(methodNames.length));
      expect(lightSurfaces, hasLength(surfaceNames.length));
      final Map<String, Color> colours = <String, Color>{
        for (int i = 0; i < methods.length; i++)
          'method ${methodNames[i]}': methods[i],
        for (final HFlowState state in HFlowState.values)
          'state ${state.name}': HTokens.light.stateColor(state),
      };
      expect(colours, hasLength(methodNames.length + HFlowState.values.length));
      colours.forEach((String name, Color color) {
        for (int i = 0; i < lightSurfaces.length; i++) {
          final double ratio = wcagContrast(color, lightSurfaces[i]);
          expect(
            ratio,
            greaterThanOrEqualTo(3.0),
            reason:
                '$name on ${surfaceNames[i]} is '
                '${ratio.toStringAsFixed(2)}',
          );
        }
      });
    });

    test('the dark method table is the HColors constants', () {
      expect(HMethodBadge.colorFor('GET', HTokens.dark), HColors.methodGet);
      expect(HMethodBadge.colorFor('head', HTokens.dark), HColors.methodGet);
      expect(HMethodBadge.colorFor('POST', HTokens.dark), HColors.methodPost);
      expect(
        HMethodBadge.colorFor('PUT', HTokens.dark),
        HColors.methodPutPatch,
      );
      expect(
        HMethodBadge.colorFor('PATCH', HTokens.dark),
        HColors.methodPutPatch,
      );
      expect(
        HMethodBadge.colorFor('DELETE', HTokens.dark),
        HColors.methodDelete,
      );
      expect(HMethodBadge.colorFor('PROPFIND', HTokens.dark), HColors.fg2);
      expect(HTokens.dark.method, same(HMethodColors.dark));
    });

    test('method hues follow the table in both themes', () {
      for (final HTokens tokens in <HTokens>[HTokens.dark, HTokens.light]) {
        expect(HMethodBadge.colorFor('get', tokens), tokens.colors.accent);
        expect(HMethodBadge.colorFor('HEAD', tokens), tokens.colors.accent);
        expect(
          HMethodBadge.colorFor('POST', tokens),
          tokens.state.passthroughLlm,
        );
        expect(HMethodBadge.colorFor('PUT', tokens), tokens.state.held);
        expect(HMethodBadge.colorFor('PATCH', tokens), tokens.state.held);
        expect(
          HMethodBadge.colorFor('DELETE', tokens),
          isNot(tokens.state.blocked),
        );
        expect(HMethodBadge.colorFor('PROPFIND', tokens), tokens.colors.fg2);
      }
      // The light table is theme aware, not the dark one re-used.
      expect(HTokens.light.method.get, isNot(HTokens.dark.method.get));
      expect(
        HTokens.light.method.putPatch,
        isNot(HTokens.dark.method.putPatch),
      );
    });

    test('tint never exceeds ten percent', () {
      for (final HFlowState state in HFlowState.values) {
        final Color tint = HTokens.dark.tint(HTokens.dark.stateColor(state));
        expect(tint.a, lessThanOrEqualTo(HColors.tintAlpha + 1e-9));
      }
      expect(
        HColorDerivation.tint(HColors.accent, 0.9).a,
        closeTo(HColors.tintAlpha, 1e-6),
      );
    });
  });

  group('typography', () {
    test('mono_disables_ligatures', () {
      const List<TextStyle> mono = <TextStyle>[
        HType.mono11,
        HType.mono12,
        HType.mono13,
        HType.mono14,
      ];
      for (final TextStyle style in mono) {
        expect(style.fontFamily, HType.monoFamily);
        expect(style.fontFamilyFallback, HType.monoFallback);
        expect(style.fontFeatures, contains(const FontFeature.disable('liga')));
        expect(style.fontFeatures, contains(const FontFeature.disable('calt')));
        expect(
          style.fontFeatures,
          contains(const FontFeature.tabularFigures()),
        );
      }
    });

    test('ui scale is 11/16 12/16 13/20 14/22 16/24 20/28', () {
      const List<(String, TextStyle, double, double)> scale =
          <(String, TextStyle, double, double)>[
            ('ui11', HType.ui11, 11, 16),
            ('ui12', HType.ui12, 12, 16),
            ('ui13', HType.ui13, 13, 20),
            ('ui14', HType.ui14, 14, 22),
            ('ui16', HType.ui16, 16, 24),
            ('ui20', HType.ui20, 20, 28),
            ('mono11', HType.mono11, 11, 16),
            ('mono12', HType.mono12, 12, 16),
            ('mono13', HType.mono13, 13, 20),
            ('mono14', HType.mono14, 14, 22),
          ];
      for (final (String name, TextStyle style, double size, double line)
          in scale) {
        expect(style.fontSize, size, reason: name);
        expect(
          style.fontSize! * style.height!,
          closeTo(line, 1e-9),
          reason: name,
        );
        expect(style.fontWeight, HType.regular, reason: name);
      }
    });

    test('weights are 400, 500 and 600 only', () {
      expect(HType.ui13.fontWeight, FontWeight.w400);
      expect(HType.ui13.medium.fontWeight, FontWeight.w500);
      expect(HType.ui13.semibold.fontWeight, FontWeight.w600);
      expect(HType.semibold.value, lessThan(FontWeight.w700.value));
    });

    test('the ui family carries cv11, and tabular figures only on demand', () {
      expect(HType.ui13.fontFamily, HType.uiFamily);
      expect(HType.ui13.fontFamilyFallback, HType.uiFallback);
      expect(HType.ui13.fontFeatures, contains(const FontFeature('cv11')));
      expect(
        HType.ui13.fontFeatures,
        contains(const FontFeature.disable('calt')),
      );
      expect(
        HType.ui13.fontFeatures,
        isNot(contains(const FontFeature.tabularFigures())),
      );
      expect(HType.ui13.figures.fontFeatures, <FontFeature>[
        ...HType.uiFeatures,
        const FontFeature.tabularFigures(),
      ]);
    });
  });

  group('layout tokens', () {
    test('everything is a multiple of the base unit', () {
      expect(HSpace.unit, 4);
      for (final double step in <double>[
        HSpace.x1,
        HSpace.x2,
        HSpace.x3,
        HSpace.x4,
        HSpace.x5,
        HSpace.x6,
        HSpace.x7,
        HSpace.x8,
        HSize.headerBar,
        HSize.statusBar,
        HSize.row,
        HSize.rowSelected,
        HSize.rowHistory,
        HSize.rowBody,
        HSize.rowActionSlot,
        HSize.hitMin,
        HSize.hitDecision.width,
        HSize.hitDecision.height,
      ]) {
        expect(step % HSpace.unit, 0, reason: '$step is not on the grid');
      }
      expect(HSpace.panelPadding, 12);
      expect(HRadius.control, 4);
      expect(HRadius.card, 6);
      expect(HRadius.panel, 0);
      expect(HSize.row, 36);
      expect(HSize.rowSelected, 56);
      expect(HSize.headerBar, 40);
      expect(HSize.statusBar, 24);
      // Die drei Dichten von `docs/UX.md` 3.2, jede als eigenes Token, damit
      // kein Screen eine 28 in eine Feature-Datei schreibt.
      expect(HSize.row, 36);
      expect(HSize.rowHistory, 28);
      expect(HSize.rowBody, 24);
      expect(HSize.rowActionSlot, 28);
      expect(HSize.rowActionSlot, HSize.hitMin);
      expect(HSize.hitDecision, const Size(120, 32));
      // Der Streifen des schwebenden Terminals ohne Platz (HUM-315): so hoch
      // wie ein Ziel und wie die Titelleiste des Fensters.
      expect(HSize.terminalStrip, const Size(240, 28));
      expect(HSize.terminalStrip.height, HSize.hitMin);
      expect(HTokens.dark.sizes.terminalStrip, HSize.terminalStrip);
      // Das Maß ist eine Zeichenzahl, keine Pixelbreite.
      expect(HSize.measureChars, 90);
      expect(HSize.measureWidth(12), closeTo(90 * 0.6 * 12, 1e-9));
      expect(HTokens.dark.sizes.measureChars, 90);
      expect(HTokens.dark.sizes.rowHistory, HSize.rowHistory);
      expect(HTokens.dark.sizes.rowBody, HSize.rowBody);
      expect(HTokens.dark.sizes.rowActionSlot, HSize.rowActionSlot);
      expect(HSize.paneRatio, (28, 44, 28));
      expect(HSize.paneRatio.$1 + HSize.paneRatio.$2 + HSize.paneRatio.$3, 100);
    });

    test('motion curves are the ones BACKLOG names', () {
      expect(HMotion.enter, const Cubic(0.2, 0, 0, 1));
      expect(HMotion.exit, const Cubic(0.4, 0, 1, 1));
      expect(HMotion.enter, isNot(Curves.easeOut));
      expect(HMotion.arrive.inMilliseconds, 180);
      expect(HMotion.press.inMilliseconds, 120);
      expect(HMotion.sweep.inMilliseconds, 200);
      expect(HMotion.leave.inMilliseconds, 220);
      expect(HMotion.ruleDraw.inMilliseconds, 240);
      expect(HMotion.breathe.inMilliseconds, 1200);
      expect(HMotion.holdToConfirm.inMilliseconds, 400);
    });

    test('motion vocabulary of docs/UX.md', () {
      // Leaving must read as a longer travel than arriving.
      expect(HMotion.arriveOffset, 8);
      expect(HMotion.leaveOffset, 12);
      expect(HMotion.leaveOffset, HMotion.arriveOffset * 1.5);
      // A burst of arrivals is fully in place after five staggered rows.
      expect(HMotion.stagger.inMilliseconds, 30);
      expect(HMotion.staggerMax, 5);
      expect(
        HMotion.stagger * HMotion.staggerMax,
        const Duration(milliseconds: 150),
      );
      // The two phases of an exit overlap; together they cover more than one.
      expect(HMotion.leaveGlideFraction, 0.6);
      expect(HMotion.leaveGlideFraction * 2, greaterThan(1.0));
      // Deliberateness scales with reach, so a single block holds shorter than
      // the release valve.
      expect(HMotion.holdToBlock.inMilliseconds, 250);
      expect(HMotion.holdToBlock, lessThan(HMotion.holdToConfirm));
      // Policy windows.
      expect(HMotion.confirm, const Duration(seconds: 3));
      expect(HMotion.undoWindow, const Duration(seconds: 10));
      expect(HMotion.freezeAfterKey, const Duration(seconds: 2));
      expect(HMotion.freezeAfterPointer, const Duration(milliseconds: 500));
      expect(HMotion.clockTick, const Duration(seconds: 1));
      // Die beiden Fristen, die vorher als Literale in `core/ui` standen
      // (`docs/UX.md` 2.1 und 9).
      expect(HMotion.hoverLabel, const Duration(milliseconds: 350));
      expect(HMotion.copyFeedback, const Duration(seconds: 2));
      // Erlauben ist unumkehrbar und wird deshalb neu armiert, Blockieren
      // nicht; die Frist bleibt unter der Halte-Bestaetigung.
      expect(HMotion.rearm, const Duration(milliseconds: 350));
      expect(HMotion.rearm, lessThan(HMotion.holdToConfirm));
      // Warten: erst zugeben, dann lange genug stehen bleiben.
      expect(HMotion.waitVisible, const Duration(milliseconds: 150));
      expect(HMotion.waitMinVisible, const Duration(milliseconds: 400));
      expect(HMotion.waitVisible, lessThan(HMotion.waitMinVisible));
      // Der Ring bekommt erst unter einer Minute einen eigenen Controller.
      expect(HMotion.ringSmoothBelow, const Duration(seconds: 60));
      expect(HMotion.ringSmoothBelow, greaterThan(HMotion.clockTick));
      // The breath is bounded, brightening, and never hides the glyph.
      expect(HMotion.breatheBelow, 0.2);
      expect(HMotion.breatheBelowUrgent, 0.05);
      expect(HMotion.breatheBelowUrgent, lessThan(HMotion.breatheBelow));
      expect(HMotion.breatheCycles, 3);
      expect(HMotion.breatheMinOpacity, 0.72);
      expect(HMotion.reducedRingAlpha, 0.4);
    });

    test('the splitter has a width and a keyboard step', () {
      // Kein Literal mehr im Splitter, und ein Schritt, den man sieht
      // (`docs/UX.md` 2.1 und 5.1).
      expect(HSize.splitterActive, HSize.hairline * 2);
      expect(HSize.splitterStep, HSpace.x2);
      expect(HSize.splitterStep % HSpace.unit, 0);
    });

    testWidgets('reduced motion drops travel and keeps feedback', (
      WidgetTester tester,
    ) async {
      late BuildContext moving;
      late BuildContext still;
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: Column(
            children: <Widget>[
              MediaQuery(
                data: const MediaQueryData(),
                child: Builder(
                  builder: (BuildContext context) {
                    moving = context;
                    return const SizedBox.shrink();
                  },
                ),
              ),
              MediaQuery(
                data: const MediaQueryData(disableAnimations: true),
                child: Builder(
                  builder: (BuildContext context) {
                    still = context;
                    return const SizedBox.shrink();
                  },
                ),
              ),
            ],
          ),
        ),
      );

      expect(HReducedMotion.of(moving), isFalse);
      expect(HReducedMotion.of(still), isTrue);

      expect(HReducedMotion.distance(moving, HMotion.leaveOffset), 12);
      expect(HReducedMotion.distance(still, HMotion.leaveOffset), 0);
      expect(HReducedMotion.displace(moving, HMotion.leave), HMotion.leave);
      expect(HReducedMotion.displace(still, HMotion.leave), Duration.zero);
      expect(HReducedMotion.cycles(moving, HMotion.breatheCycles), 3);
      expect(HReducedMotion.cycles(still, HMotion.breatheCycles), 0);
    });

    testWidgets('reduced motion without a MediaQuery is off', (
      WidgetTester tester,
    ) async {
      late BuildContext bare;
      await tester.pumpWidget(
        Builder(
          builder: (BuildContext context) {
            bare = context;
            return const SizedBox.shrink();
          },
        ),
      );
      expect(HReducedMotion.of(bare), isFalse);
    });

    test('theme mode resolves the platform brightness', () {
      expect(HThemeMode.dark.resolve(Brightness.light), HTokens.dark);
      expect(HThemeMode.light.resolve(Brightness.dark), HTokens.light);
      expect(HThemeMode.system.resolve(Brightness.dark), HTokens.dark);
      expect(HThemeMode.system.resolve(Brightness.light), HTokens.light);
      expect(HThemeMode.system.configValue, 'system');
    });
  });

  group('das Theme der Bibliothek', () {
    // Die Richtung ist die eigentliche Entwurfsfrage: `HTokens` speist das
    // `ThemeData` von `shadcn_flutter`, nicht umgekehrt. Zwei Paletten
    // nebeneinander sind keine Lösung, und dieser Test ist die Sicherung
    // dagegen (`app/packages/ui/lib/src/theme/shadcn_theme.dart`).
    test('jede Farbe des ColorScheme ist eine Farbe unserer Leiter', () {
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        final shad.ColorScheme scheme = HShadcnTheme.colorScheme(tokens);
        final HSurfaceColors c = tokens.colors;
        expect(scheme.brightness, tokens.brightness);
        expect(scheme.background, c.bg0);
        expect(scheme.foreground, c.fg0);
        expect(scheme.card, c.bg1);
        expect(scheme.popover, c.bg2);
        expect(scheme.primary, c.accentFill);
        expect(scheme.primaryForeground, c.onAccent);
        expect(scheme.secondary, c.bg2);
        expect(scheme.muted, c.bg2);
        expect(scheme.mutedForeground, c.fg2);
        // `accent` heißt in shadcn die Hover-Fläche eines Menüeintrags und
        // nicht die Markenfarbe; unser Akzent gehört auf `ring` und `primary`.
        expect(scheme.accent, c.bg3);
        expect(scheme.accent, isNot(c.accent));
        expect(scheme.ring, c.accent);
        expect(scheme.destructive, tokens.state.blocked);
        expect(scheme.border, c.line);
        expect(scheme.input, c.line);

        // Und dann über die Farbkarte des Schemas selbst, nicht über eine
        // Handliste: sonst prüft der Test die Liste und nicht das Schema, und
        // ein Feld, das die Bibliothek beim nächsten Aufstieg hinzufügt —
        // oder eines, das wir heute übersehen —, fiele durch. `toMap` ist
        // ihre eigene vollständige Aufzählung.
        final Set<String> ours = <Color>[
          c.bg0,
          c.bg1,
          c.bg2,
          c.bg3,
          c.line,
          c.lineStrong,
          c.fg0,
          c.fg1,
          c.fg2,
          c.accent,
          c.accentText,
          c.accentFill,
          c.onAccent,
          for (final HFlowState state in HFlowState.values)
            tokens.stateColor(state),
          for (final HFlowState state in HFlowState.values)
            tokens.stateTextColor(state),
        ].map(shad.hexFromColor).toSet();
        final Map<String, String> painted = scheme.toMap();
        // Beide Aufzählungen der Bibliothek — `colorKeys` und `toMap` — sind
        // von Hand gepflegt. Ein Feld, das ein Aufstieg hinzufügt, ohne in
        // beide einzugehen, fiele durch. Deshalb ein Kanarienvogel auf die
        // Anzahl: er zwingt bei jedem Aufstieg zu einem Blick in
        // `color_scheme.dart`.
        expect(
          shad.ColorScheme.colorKeys.length,
          24,
          reason:
              'shadcn_flutter führt eine andere Zahl von Farbfeldern als '
              'zuletzt geprüft; die Zuordnung in HShadcnTheme nachziehen',
        );
        expect(
          painted.keys.where((String key) => key != 'brightness').toSet(),
          shad.ColorScheme.colorKeys,
          reason:
              'die Bibliothek führt ein Farbfeld, das die Liste nicht kennt',
        );
        for (final String key in shad.ColorScheme.colorKeys) {
          final String? hex = painted[key];
          expect(hex, isNotNull, reason: '$key fehlt in der Farbkarte');
          expect(
            ours.contains(hex),
            isTrue,
            reason:
                '${brightness.name} $key ist $hex und steht in keinem Token',
          );
        }
      }
    });

    test('jede Füllung eines Controls trägt ihr Wort', () {
      // Die Kontrastprüfungen sweepen die Zustandsleiter; die neutralen
      // Füllungen der Controls standen nicht darin. Mit dem Umbau ist
      // `lineStrong` als Druckfläche dazugekommen — die einzige neutrale
      // Farbe über `bg3` —, und eine Fläche, die niemand nachrechnet, ist
      // genau die, auf der ein Wort verschwindet (`docs/UX.md` 6).
      for (final Brightness brightness in Brightness.values) {
        final HTokens tokens = HTokens.forBrightness(brightness);
        for (final HShadcnButtonRole role in HShadcnButtonRole.values) {
          for (final Set<WidgetState> states in <Set<WidgetState>>[
            const <WidgetState>{},
            const <WidgetState>{WidgetState.hovered},
            const <WidgetState>{WidgetState.pressed},
            const <WidgetState>{WidgetState.disabled},
          ]) {
            final Color fill = HShadcnButtonStyle.fillOf(tokens, role, states);
            final Color label = HShadcnButtonStyle.textStyle(
              tokens,
              role,
              states,
            ).color!;
            for (final Color surface in tokens.colors.ladder) {
              final double contrast = HColorDerivation.contrast(
                label,
                HColorDerivation.flatten(fill, surface),
              );
              // Ein wirklich deaktiviertes Control trägt `fg2`, und `fg2` ist
              // von der 4,5:1 ausgenommen: `docs/UX.md` 6 hält die Stufe
              // genau dafür frei und nennt ihre 3,06:1 namentlich.
              final double floor = states.contains(WidgetState.disabled)
                  ? HColorDerivation.areaMinContrast
                  : HColorDerivation.textMinContrast;
              expect(
                contrast,
                greaterThanOrEqualTo(floor),
                reason:
                    '${brightness.name} ${role.name} $states auf '
                    '${HColorDerivation.toHex(surface)} misst '
                    '${contrast.toStringAsFixed(2)}',
              );
            }
          }
        }
        for (final bool selected in <bool>[true, false]) {
          // Auch `disabled`: `HSegment(enabled: false)` ist erreichbar — der
          // Regel-Editor schaltet die Segmente einer gebündelten Regel ab —,
          // und beide Segment-Funktionen führen dafür einen eigenen Zweig.
          // Genau diese Rolle-mal-Zustand-Kombination ist die, für die dieser
          // Sweep geschrieben ist.
          for (final Set<WidgetState> states in <Set<WidgetState>>[
            const <WidgetState>{},
            const <WidgetState>{WidgetState.hovered},
            const <WidgetState>{WidgetState.pressed},
            const <WidgetState>{WidgetState.disabled},
          ]) {
            final Color fill = HShadcnButtonStyle.segmentFill(
              tokens,
              states,
              selected: selected,
            );
            final Color label = HShadcnButtonStyle.segmentTextColor(
              tokens,
              states,
              selected: selected,
            );
            final double floor = states.contains(WidgetState.disabled)
                ? HColorDerivation.areaMinContrast
                : HColorDerivation.textMinContrast;
            for (final Color surface in tokens.colors.ladder) {
              final double contrast = HColorDerivation.contrast(
                label,
                HColorDerivation.flatten(fill, surface),
              );
              expect(
                contrast,
                greaterThanOrEqualTo(floor),
                reason:
                    '${brightness.name} Segment selected=$selected $states '
                    'auf ${HColorDerivation.toHex(surface)} misst '
                    '${contrast.toStringAsFixed(2)}',
              );
            }
          }
        }
      }
    });

    test('die Typografie der Bibliothek ist die Skala aus BACKLOG 5', () {
      final shad.Typography type = HShadcnTheme.typography(HTokens.dark);
      expect(type.xSmall, HType.ui11);
      expect(type.small, HType.ui12);
      expect(type.base, HType.ui13);
      expect(type.large, HType.ui16);
      expect(type.xLarge, HType.ui20);
      // Die Skala kennt kein 700 und kein 800; alles Schwerere fällt auf 600.
      for (final TextStyle style in <TextStyle>[
        type.bold,
        type.extraBold,
        type.black,
        type.semiBold,
      ]) {
        expect(style.fontWeight, HType.semibold);
      }
      for (final TextStyle style in <TextStyle>[
        type.thin,
        type.light,
        type.extraLight,
        type.normal,
      ]) {
        expect(style.fontWeight, HType.regular);
      }
    });

    test('Ecke und Dichte der Bibliothek kommen aus den Token', () {
      final shad.ThemeData theme = HShadcnTheme.of(HTokens.dark);
      // `radiusMd` ist die Ecke, die jedes Control der Bibliothek nimmt.
      expect(theme.radiusMd, closeTo(HRadius.control, 1e-9));
      expect(theme.scaling, 1);
      expect(theme.density.baseGap, HSpace.x2);
      expect(theme.density.baseContentPadding, HSpace.x3);
      expect(theme.density.baseContainerPadding, HSpace.x3);
      // Die Rueckmeldung auf einen Druck ist eine Fuellung und kein
      // Schrumpfen der Flaeche (`docs/UX.md` 2.2 und 2.8).
      expect(theme.enableFeedback, isFalse);
    });

    test('dasselbe Token liefert dasselbe Bündel', () {
      // `ButtonTheme` und Verwandte vergleichen sich über
      // Funktionsidentität; ein bei jedem Aufbau neu erzeugtes Bündel meldete
      // jedem Button des Baumes eine Themenänderung.
      expect(
        identical(
          HShadcnTheme.bundle(HTokens.dark),
          HShadcnTheme.bundle(HTokens.dark),
        ),
        isTrue,
      );
      expect(
        HShadcnTheme.bundle(HTokens.dark),
        isNot(HShadcnTheme.bundle(HTokens.light)),
      );
      // Auch für Token, die nicht die beiden Singletons sind: der Speicher
      // hängt am Token und nicht in einer Karte, die niemand räumt. Zwei
      // gleich aussehende Token-Sätze sind zwei Objekte — [HTokens] hat kein
      // `==` — und bekommen deshalb zwei Bündel.
      final HTokens one = HTokens(
        brightness: Brightness.dark,
        colors: HSurfaceColors.dark,
        state: HStateColors.dark,
        method: HMethodColors.dark,
        stateText: HStateColors.darkText,
        methodText: HMethodColors.darkText,
        terminal: HTerminalPalette.dark,
      );
      final HTokens two = HTokens(
        brightness: Brightness.dark,
        colors: HSurfaceColors.dark,
        state: HStateColors.dark,
        method: HMethodColors.dark,
        stateText: HStateColors.darkText,
        methodText: HMethodColors.darkText,
        terminal: HTerminalPalette.dark,
      );
      expect(
        identical(HShadcnTheme.bundle(one), HShadcnTheme.bundle(one)),
        isTrue,
      );
      expect(HShadcnTheme.bundle(one), isNot(HShadcnTheme.bundle(two)));
    });
  });

  group('hit targets', () {
    testWidgets('hit_targets_min_28', (WidgetTester tester) async {
      await tester.pumpWidget(
        harness(
          Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              HButton(
                size: HButtonSize.sm,
                onPressed: () {},
                child: const Text('sm'),
              ),
              HButton(onPressed: () {}, child: const Text('md')),
              const HBadge(text: 'tls'),
              const HMethodBadge(method: 'GET'),
              HIconButton(
                glyph: HGlyph.close,
                onPressed: () {},
                semanticsLabel: 'close',
              ),
              HPill(left: const Text('Allow'), onLeft: () {}),
            ],
          ),
        ),
      );
      for (final Type type in <Type>[
        HButton,
        HBadge,
        HMethodBadge,
        HIconButton,
        HPill,
      ]) {
        final Iterable<Element> elements = find.byType(type).evaluate();
        expect(elements, isNotEmpty, reason: '$type was not built');
        for (final Element element in elements) {
          final RenderBox box = element.renderObject! as RenderBox;
          expect(
            box.size.height,
            greaterThanOrEqualTo(HSize.hitMin),
            reason: '$type is ${box.size.height} tall',
          );
        }
      }
    });
  });

  group('gallery', () {
    for (final (HThemeMode mode, Color background) in <(HThemeMode, Color)>[
      (HThemeMode.dark, HColors.bg0),
      (HThemeMode.light, HColors.lBg0),
    ]) {
      testWidgets('builds in ${mode.name}', (WidgetTester tester) async {
        await tester.pumpWidget(HGalleryPage(initialMode: mode));
        await tester.pump();
        expect(tester.takeException(), isNull);
        expect(find.byType(HGalleryPage), findsOneWidget);
        expect(find.byType(HStateGlyph), findsWidgets);
        // The root fill is the application background of the mode, so the
        // two modes render differently and not merely without throwing.
        expect(galleryBackground(tester), background);
      });
    }

    testWidgets('every button variant appears in every interaction state', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(const HGalleryPage());
      await tester.pump();
      for (final HButtonVariant variant in HButtonVariant.values) {
        for (final HButtonSize size in HButtonSize.values) {
          for (final HButtonPreview? preview in <HButtonPreview?>[
            null,
            ...HButtonPreview.values,
          ]) {
            expect(
              find.byWidgetPredicate(
                (Widget widget) =>
                    widget is HButton &&
                    widget.variant == variant &&
                    widget.size == size &&
                    widget.preview == preview &&
                    widget.enabled,
              ),
              findsWidgets,
              reason: '${size.name} ${variant.name} ${preview?.name}',
            );
          }
          expect(
            find.byWidgetPredicate(
              (Widget widget) =>
                  widget is HButton &&
                  widget.variant == variant &&
                  widget.size == size &&
                  !widget.enabled,
            ),
            findsWidgets,
            reason: '${size.name} ${variant.name} disabled',
          );
        }
      }
    });

    testWidgets('the theme toggle swaps the tokens', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(const HGalleryPage());
      await tester.pump();
      expect(find.text('brightness dark · taps 0'), findsOneWidget);
      expect(galleryBackground(tester), HColors.bg0);
      await tester.tap(find.widgetWithText(HButton, 'Light'));
      await tester.pump();
      expect(find.text('brightness light · taps 0'), findsOneWidget);
      expect(galleryBackground(tester), HColors.lBg0);
      expect(tester.takeException(), isNull);
    });

    test('hex formatting drops a full alpha channel', () {
      expect(HColorDerivation.toHex(HColors.bg0), '#111111');
      expect(HColorDerivation.toHex(HColors.autoRule), '#994FBF8C');
    });
  });
}
