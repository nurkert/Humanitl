// Die Bühne des Erstlaufs (GitHub #274) auf dem Bildschirm: Rechteck der
// Faust, eine Höhe für jeden Titel, Kontrast, eine Kante für alles, dieselben
// Aussagen in jeder Anordnung, ein stilles Bild unter reduzierter Bewegung.
//
// Mutationsbeweise: Text einer Karte in `fg2`, und der Kontrast fällt; der
// Abstand über dem Titel je Schritt ein anderer, und der Titel springt; `_due` immer null, und bei
// einer offenen Anmeldung ist kein Knopf gelb, der geht; der Schlüssel
// `onboarding-pane` je Anordnung ein anderer, und ein Wechsel der Anordnung
// verliert den eingefügten Code.

import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' show CheckedState;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ui/ascii_fist/ascii_fist.dart';
import 'package:humanitl/core/ui/ascii_fist/fist_model.dart';
import 'package:humanitl/core/ui/isolation_level_cards.dart';
import 'package:humanitl/core/ui/secret_field.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/features/onboarding/onboarding_flow.dart';
import 'package:humanitl/core/ui/stage/stage_layout.dart';
import 'package:humanitl/core/ui/stage/stage.dart';

import '../../goldens/support/golden_variants.dart';
import '../../goldens/support/still_fist.dart';
import 'onboarding_examples.dart';

const Size _popup = Size(900, 640);
const Size _window = Size(1280, 800);
const Size _full = Size(2560, 1440);
const List<Size> _sizes = <Size>[_popup, _window, _full];

void _none() {}

void _choose(AgentUpdatesMode _) {}

/// What stands in the frame. `goldenFrame` builds its content once, so a
/// second [_show] in one test changes it through here.
final ValueNotifier<(Widget, bool)> _shown = ValueNotifier<(Widget, bool)>((
  const SizedBox(),
  false,
));

Future<void> _show(
  WidgetTester tester,
  Widget child, {
  Size size = _window,
  bool reducedMotion = false,
  GoldenVariant variant = GoldenVariant.darkEn,
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  _shown.value = (child, reducedMotion);
  await tester.pumpWidget(
    withFistModel(
      goldenFrame(
        variant: variant,
        child: ValueListenableBuilder<(Widget, bool)>(
          valueListenable: _shown,
          builder: (BuildContext context, (Widget, bool) now, _) => MediaQuery(
            data: MediaQuery.of(context).copyWith(disableAnimations: now.$2),
            child: now.$1,
          ),
        ),
      ),
    ),
  );
  await tester.pump();
  await tester.pump();
}

Widget _flow(OnboardingView view) => OnboardingFlow(
  view: view,
  callbacks: const OnboardingCallbacks(
    onBack: _none,
    onContinue: _none,
    onChooseUpdates: _choose,
  ),
  fistRenderer: immediateFistRenderer,
);

Finder _key(String key) => find.byKey(ValueKey<String>(key));

double _luminance(Color color) => color.computeLuminance();

double _contrast(Color a, Color b) {
  final double one = _luminance(a);
  final double two = _luminance(b);
  return (math.max(one, two) + 0.05) / (math.min(one, two) + 0.05);
}

void main() {
  group('the fist', () {
    for (final Size size in _sizes) {
      testWidgets('stands where the layout says at $size', (
        WidgetTester tester,
      ) async {
        await _show(
          tester,
          _flow(size == _popup ? welcome : agentsNoneFound),
          size: size,
        );
        final Rect panel = tester.getRect(_key('onboarding-panel'));
        final Rect fist = tester.getRect(_key('onboarding-fist'));
        final Rect column = tester.getRect(_key('onboarding-column'));
        if (size == _popup) {
          expect(fist.center.dx, closeTo(size.width * 2 / 3, 0.01));
          expect(fist.bottom, lessThanOrEqualTo(size.height / 3));
          // Frei und ganz: Titel und Satz enden vor ihr, die Liste beginnt
          // unter ihr.
          for (final String text in <String>['lead', 'passes', 'next']) {
            expect(
              tester.getRect(_key('onboarding-welcome-$text')).right,
              lessThan(fist.left),
            );
          }
          expect(
            tester.getRect(find.byType(HHairline).first).top,
            greaterThan(fist.bottom),
          );
        } else {
          final Rect rail = tester.getRect(_key('onboarding-rail'));
          final Rect tape = tester.getRect(_key('onboarding-stripe'));
          expect(rail.width, closeTo(panel.width * goldenRest, 0.5));
          expect(fist.center.dx, closeTo(rail.center.dx, 0.01));
          // Der Fuß steht fest: goldene Höhe um die untere Drittellinie.
          expect(
            fist.bottom,
            closeTo(panel.top + panel.height * (2 / 3 + goldenShare / 2), 0.01),
          );
          // Oben hält sie Abstand zu den Schritten und ist dabei so groß,
          // wie es geht.
          final double steps = tester.getRect(_key('onboarding-steps')).bottom;
          final double gap = size == _full ? 20 : 12;
          expect(
            fist.top,
            closeTo(
              math.max(steps + gap, fist.bottom - panel.height * goldenShare),
              0.5,
            ),
          );
          // Das Band läuft über die ganze Höhe, und die Faust kreuzt weder
          // das Band noch die Spalte des Inhalts.
          expect(tape.top, panel.top);
          expect(tape.bottom, panel.bottom);
          expect(tape.right, rail.right);
          expect(fist.right, lessThanOrEqualTo(tape.left));
          expect(fist.right, lessThan(column.left));
        }
      });
    }

    testWidgets('leaves the welcome its width at a larger text scale', (
      WidgetTester tester,
    ) async {
      for (final double scale in <double>[1, 1.3, 2]) {
        await _show(
          tester,
          Builder(
            builder: (BuildContext context) => MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: TextScaler.linear(scale)),
              child: _flow(welcome),
            ),
          ),
          size: _popup,
        );
        expect(tester.takeException(), isNull);
        expect(
          _key('onboarding-fist'),
          scale == 1 ? findsOneWidget : findsNothing,
        );
        expect(_key('onboarding-welcome-lead'), findsOneWidget);
      }
    });

    testWidgets('in one column stands only beside the welcome', (
      WidgetTester tester,
    ) async {
      for (final OnboardingView view in goldenStates.values) {
        await _show(tester, _flow(view), size: _popup);
        expect(
          _key('onboarding-fist'),
          view.step == OnboardingStep.welcome ? findsOneWidget : findsNothing,
        );
      }
    });

    testWidgets('keeps clear of the steps at a larger text scale', (
      WidgetTester tester,
    ) async {
      for (final double scale in <double>[1.3, 2]) {
        await _show(
          tester,
          Builder(
            builder: (BuildContext context) => MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: TextScaler.linear(scale)),
              child: _flow(welcome),
            ),
          ),
          size: _full,
        );
        final Finder fist = _key('onboarding-fist');
        if (fist.evaluate().isNotEmpty) {
          expect(
            tester.getRect(fist).top,
            greaterThan(tester.getRect(_key('onboarding-steps')).bottom),
            reason: '$scale',
          );
        }
      }
    });

    testWidgets('turns slowly, and stands still under reduced motion', (
      WidgetTester tester,
    ) async {
      final Finder fist = find.byType(AsciiFist);
      await _show(tester, _flow(welcome));
      expect(tester.state<AsciiFistState>(fist).isTurning, isTrue);
      final AsciiFist widget = tester.widget<AsciiFist>(fist);
      expect(
        widget.turnDuration! ~/ AsciiFist.maxFramesPerTurn,
        greaterThanOrEqualTo(const Duration(milliseconds: 200)),
      );
      await _show(tester, _flow(welcome), reducedMotion: true);
      expect(tester.state<AsciiFistState>(fist).isTurning, isFalse);
      expect(tester.state<AsciiFistState>(fist).shown, isNotNull);
    });

    testWidgets('goes on over a change of the screen', (
      WidgetTester tester,
    ) async {
      await _show(tester, _flow(welcome));
      final AsciiFistState before = tester.state<AsciiFistState>(
        find.byType(AsciiFist),
      );
      await _show(tester, _flow(agentsNoneFound));
      expect(_key('onboarding-agent-pi'), findsOneWidget);
      expect(tester.state(find.byType(AsciiFist)), same(before));
    });

    test('leaves the text over it at 4.5:1 in both themes', () {
      final FistModel model = FistModel.parse(
        File('../assets/brand/ascii_fist.json').readAsStringSync(),
      );
      for (final HTokens tokens in <HTokens>[HTokens.dark, HTokens.light]) {
        for (final int tone in tintedTones(model, StageFist.tintOn(tokens))) {
          for (final Color surface in <Color>[
            tokens.colors.bg0,
            tokens.colors.bg1,
          ]) {
            final Color under = Color.alphaBlend(
              Color(0xFF000000 | tone)
                  .withValues(alpha: StageFist.opacityOn(tokens)),
              surface,
            );
            expect(
              _contrast(tokens.colors.fg1, under),
              greaterThanOrEqualTo(4.5),
              reason: '${tokens.brightness} $tone',
            );
          }
        }
      }
    });
  });

  testWidgets('buttons, fields and boxes grow with the type', (
    WidgetTester tester,
  ) async {
    double heightOf(String key) => tester
        .getSize(
          find
              .descendant(of: _key(key), matching: find.byType(ConstrainedBox))
              .first,
        )
        .height;
    double? button;
    double? field;
    double? box;
    for (final Size size in const <Size>[_window, Size(1920, 1080), _full]) {
      await _show(tester, _flow(installSignInCode), size: size);
      final double nowButton = heightOf('onboarding-primary');
      final double nowField = tester
          .getSize(_key('onboarding-install-claude-input'))
          .height;
      // Feld und Knopf daneben sind gleich hoch, bis auf den Rand des Felds.
      final double submit = tester
          .getSize(_key('onboarding-install-claude-submit'))
          .height;
      expect((nowField - submit).abs(), lessThanOrEqualTo(4));
      await _show(tester, _flow(agentsNoneFound), size: size);
      final double nowBox = tester
          .getSize(
            find
                .descendant(
                  of: _key('onboarding-agent-claude-use'),
                  matching: find.byType(AnimatedContainer),
                )
                .first,
          )
          .height;
      if (button != null) {
        expect(nowButton, greaterThan(button), reason: '$size');
        expect(nowField, greaterThan(field!), reason: '$size');
        expect(nowBox, greaterThan(box!), reason: '$size');
      }
      button = nowButton;
      field = nowField;
      box = nowBox;
    }
  });

  group('the content', () {
    // Ein Titel je Fenstergröße auf einer Höhe, in jedem Zustand jedes
    // Schritts; nur darunter unterscheiden sich die Bildschirme.
    for (final Size size in _sizes) {
      testWidgets('has its title at one height on every step at $size', (
        WidgetTester tester,
      ) async {
        final Set<double> tops = <double>{};
        for (final OnboardingView view in <OnboardingView>[
          ...goldenStates.values,
          isolationRefused,
          readySkipped,
        ]) {
          await _show(tester, _flow(view), size: size);
          final Finder title = view.step == OnboardingStep.welcome
              ? _key('onboarding-welcome-lead')
              : _key('onboarding-title');
          tops.add(tester.getRect(title).top);
          final Rect column = tester.getRect(_key('onboarding-column'));
          final Rect footer = tester.getRect(_key('onboarding-footer'));
          final Rect room = tester.getRect(_key('onboarding-content'));
          expect(column.center.dx, closeTo(room.center.dx, 0.5));
          final Rect line = tester.getRect(
            find.descendant(
              of: _key('onboarding-footer'),
              matching: find.byType(HHairline),
            ),
          );
          expect(footer.center.dx, closeTo(column.center.dx, 0.5));
          expect(line.left, closeTo(column.left + HFocusRing.width, 0.01));
          expect(line.right, closeTo(column.right - HFocusRing.width, 0.01));
        }
        expect(tops, hasLength(1));
      });
    }

    testWidgets('fades and says so where more waits below, else not', (
      WidgetTester tester,
    ) async {
      final Finder more = _key('onboarding-more-below');
      final Finder fade = _key('onboarding-more-fade');
      await _show(tester, _flow(readyUpdatesPicture), size: _popup);
      await tester.pump();
      expect(more, findsOneWidget);
      expect(fade, findsOneWidget);
      // Auf einem eigenen Streifen, nie über dem Inhalt (GitHub #274).
      expect(
        tester.getRect(more).top,
        greaterThanOrEqualTo(
          tester
              .getRect(
                find.descendant(
                  of: _key('onboarding-content'),
                  matching: find.byType(SingleChildScrollView),
                ),
              )
              .bottom,
        ),
      );
      while (more.evaluate().isNotEmpty) {
        await tester.tap(more);
        await tester.pumpAndSettle();
      }
      expect(fade, findsNothing);
      expect(
        tester.getRect(_key('onboarding-ready-settings')).bottom,
        lessThanOrEqualTo(tester.getRect(_key('onboarding-footer')).top),
      );
      await _show(tester, _flow(isolationOnMacos), size: _popup);
      await tester.pump();
      expect(more, findsNothing);
      expect(fade, findsNothing);
    });

    // Mutation proof: without `_edgeOf` the first line below is cut.
    testWidgets('cuts no line above "More below" at any offset', (
      WidgetTester tester,
    ) async {
      final Finder fade = _key('onboarding-more-fade');
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      int seen = 0;
      for (final (Size size, OnboardingView view, double scale)
          in <(Size, OnboardingView, double)>[
            (_popup, readyUpdatesPicture, 1),
            (_window, readyUpdatesPicture, 1),
            (_popup, installSignInCode, 1),
            (_popup, readyUpdatesPicture, 2),
            (_window, readyUpdatesPicture, 2),
            (_popup, installSignInCode, 2),
          ]) {
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        await _show(tester, _flow(view), size: size);
        await tester.pump();
        final ScrollPosition position = tester
            .state<ScrollableState>(
              find
                  .descendant(
                    of: _key('onboarding-content'),
                    matching: find.byWidgetPredicate(
                      (Widget w) =>
                          w is Scrollable &&
                          w.axisDirection == AxisDirection.down,
                    ),
                  )
                  .first,
            )
            .position;
        for (double at = 0; at < position.maxScrollExtent; at += 7) {
          position.jumpTo(at);
          await tester.pump();
          await tester.pump();
          if (fade.evaluate().isEmpty) {
            continue;
          }
          final Finder solid = find.descendant(
            of: fade,
            matching: find.byType(ColoredBox),
          );
          final double edge = solid.evaluate().isEmpty
              ? tester.getRect(fade).bottom
              : tester.getRect(solid).top;
          for (final RenderParagraph text
              in tester.renderObjectList<RenderParagraph>(
                find.descendant(
                  of: _key('onboarding-column'),
                  matching: find.byType(RichText),
                ),
              )) {
            final double top = text.localToGlobal(Offset.zero).dy;
            for (final TextBox line in text.getBoxesForSelection(
              TextSelection(
                baseOffset: 0,
                extentOffset: text.text.toPlainText().length,
              ),
            )) {
              seen++;
              expect(
                top + line.top < edge - 1 && top + line.bottom > edge + 1,
                isFalse,
                reason: '${text.text.toPlainText()} at $at in $size, x$scale',
              );
            }
          }
        }
      }
      expect(seen, greaterThan(100));
    });

    // Mutation proof: a step of 80 % of the view jumps over hidden lines.
    testWidgets('"More below" goes on with what it hid', (
      WidgetTester tester,
    ) async {
      final Finder more = _key('onboarding-more-below');
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      int pressed = 0;
      for (final double scale in <double>[1, 2]) {
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        await _show(tester, _flow(readyUpdatesPicture), size: _popup);
        await tester.pump();
        final Finder view = find.descendant(
          of: _key('onboarding-content'),
          matching: find.byType(SingleChildScrollView),
        );
        while (more.evaluate().isNotEmpty) {
          final Rect fade = tester.getRect(_key('onboarding-more-fade'));
          final double edge = tester.getRect(view).bottom;
          final Finder solid = find.descendant(
            of: _key('onboarding-more-fade'),
            matching: find.byType(ColoredBox),
          );
          final double from = solid.evaluate().isEmpty
              ? fade.bottom
              : tester.getRect(solid).top;
          final ScrollPosition position = Scrollable.of(
            tester.element(_key('onboarding-ready-settings')),
          ).position;
          final double before = position.pixels;
          await tester.tap(more);
          await tester.pumpAndSettle();
          pressed++;
          final double moved = position.pixels - before;
          expect(moved, greaterThan(0));
          // Was an der Kante begann, steht jetzt unter der oberen.
          expect(
            from - moved,
            greaterThan(tester.getRect(view).top),
            reason: 'x$scale, the edge was at $from of $edge',
          );
        }
      }
      expect(pressed, greaterThan(1));
    });

    testWidgets('a pasted code survives a change of the layout', (
      WidgetTester tester,
    ) async {
      await _show(tester, _flow(installSignInCode));
      await tester.enterText(_key('onboarding-install-claude-input'), 'abc123');
      for (final Size size in <Size>[_popup, _full, _window]) {
        tester.view.physicalSize = size;
        await tester.pump();
        expect(find.text('abc123'), findsOneWidget, reason: '$size');
      }
    });
  });

  // Text, den man lesen muss, hat 4,5:1 auf seiner Fläche: auf der Karte, auf
  // der gewählten Karte und auf dem Grund. Ausgenommen sind nur abgeschaltete
  // Controls und der Platzhalter eines Felds.
  for (final GoldenVariant variant in <GoldenVariant>[
    GoldenVariant.darkEn,
    GoldenVariant.lightEn,
  ]) {
    testWidgets('text to read has 4.5:1 in ${variant.slug}', (
      WidgetTester tester,
    ) async {
      final HTokens tokens = variant.tokens;
      for (final OnboardingView view in <OnboardingView>[
        ...goldenStates.values,
        isolationRefused,
        readySkipped,
      ]) {
        await _show(tester, _flow(view), variant: variant);
        for (final Element element in find.byType(RichText).evaluate()) {
          final RichText text = element.widget as RichText;
          final String plain = text.text.toPlainText();
          bool off = plain.trim().isEmpty;
          Color ground = tokens.colors.bg0;
          bool found = false;
          element.visitAncestorElements((Element up) {
            final Widget widget = up.widget;
            if (widget is HButton &&
                    (!widget.enabled ||
                        widget.variant == HButtonVariant.primary) ||
                widget is HTextField ||
                widget is SecretField ||
                widget is HBadge ||
                widget is HCheckbox && !widget.enabled) {
              off = true;
            }
            if (!found) {
              final Color? fill = switch (widget) {
                ColoredBox(:final Color color) => color,
                DecoratedBox(
                  position: DecorationPosition.background,
                  decoration: BoxDecoration(:final Color? color),
                ) =>
                  color,
                _ => null,
              };
              if (fill != null && fill.a == 1) {
                ground = fill;
                found = true;
              }
            }
            return true;
          });
          if (off) {
            continue;
          }
          final Color ink =
              (text.text.style?.color ??
              DefaultTextStyle.of(element).style.color)!;
          expect(
            _contrast(ink, ground),
            greaterThanOrEqualTo(4.5),
            reason: '${view.step.name}: "$plain" $ink on $ground',
          );
        }
        // Die Zustandswörter auf ihrer getönten Fläche.
        for (final HBadge badge in tester.widgetList<HBadge>(
          find.byType(HBadge),
        )) {
          expect(
            badge.color == tokens.colors.accent ||
                badge.color == tokens.colors.fg1,
            isTrue,
            reason: badge.text,
          );
        }
      }
    });

    test('an empty box has 3:1, a disabled one less, in ${variant.slug}', () {
      final HSurfaceColors c = variant.tokens.colors;
      final Color chosen = isolationCardSelectedFill(variant.tokens);
      for (final Color ground in <Color>[c.bg0, c.bg1, chosen]) {
        expect(_contrast(c.fg2, ground), greaterThanOrEqualTo(3));
        expect(
          _contrast(c.lineStrong, ground),
          lessThan(_contrast(c.fg2, ground)),
        );
      }
    });
  }

  // Genau ein gelber Knopf, und er ist das, was jetzt dran ist.
  group('the one yellow button', () {
    String yellow(WidgetTester tester) => tester
        .widgetList<HButton>(find.byType(HButton))
        .where((HButton b) => b.variant == HButtonVariant.primary)
        .map((HButton b) => (b.key! as ValueKey<String>).value)
        .single;

    testWidgets('opens the page, then hands over the code', (
      WidgetTester tester,
    ) async {
      await _show(tester, _flow(installSignInCode));
      expect(yellow(tester), 'onboarding-install-claude-open');
      await tester.enterText(_key('onboarding-install-claude-input'), 'abc');
      await tester.pump();
      expect(yellow(tester), 'onboarding-install-claude-submit');
      await tester.enterText(_key('onboarding-install-claude-input'), ' ');
      await tester.pump();
      expect(yellow(tester), 'onboarding-install-claude-open');
    });

    testWidgets('is the key of an agent without a page', (
      WidgetTester tester,
    ) async {
      await _show(tester, _flow(installSignInKey));
      expect(yellow(tester), endsWith('-submit'));
    });

    testWidgets('goes on once nothing waits for the person', (
      WidgetTester tester,
    ) async {
      for (final OnboardingView view in <OnboardingView>[
        installAllReady,
        installRunning,
        installChecking,
        // Ein Agent ist bereit: Der fehlgeschlagene hält niemanden auf.
        installFailedRow,
      ]) {
        await _show(tester, _flow(view));
        expect(yellow(tester), 'onboarding-primary');
      }
    });

    testWidgets('tries again when nothing else is possible', (
      WidgetTester tester,
    ) async {
      await _show(
        tester,
        _flow(
          OnboardingView(
            step: OnboardingStep.install,
            isolation: isolationLinux,
            agents: <OnboardingAgent>[
              agent(
                'claude',
                selected: true,
                progress: OnboardingAgentProgress.failed,
              ),
            ],
          ),
        ),
      );
      expect(yellow(tester), 'onboarding-install-claude-retry');
    });
  });

  testWidgets('page, field and "Later" of a sign-in stand on one edge', (
    WidgetTester tester,
  ) async {
    await _show(tester, _flow(installSignInCode));
    const String prefix = 'onboarding-install-claude';
    final double edge = tester.getRect(_key('$prefix-address')).left;
    expect(tester.getRect(_key('$prefix-input')).left, edge);
    expect(
      tester
          .getRect(
            find.descendant(
              of: _key('$prefix-later'),
              matching: find.byType(Text),
            ),
          )
          .left,
      edge,
    );
    expect(tester.getRect(_key('$prefix-open')).left + HFocusRing.width, edge);
    // Auch die Knöpfe einer gescheiterten Zeile, unter deren Grund.
    await _show(tester, _flow(installFailedRow));
    const String failed = 'onboarding-install-codex';
    expect(
      tester.getRect(_key('$failed-retry')).left + HFocusRing.width,
      tester.getRect(_key('$failed-cause')).left,
    );
  });

  // Nichts ändert zwischen den Anordnungen seine Aussage: derselbe Schritt,
  // dieselbe Überschrift, dieselben Controls.
  for (final MapEntry<String, OnboardingView> state in goldenStates.entries) {
    testWidgets('${state.key} says the same in every layout', (
      WidgetTester tester,
    ) async {
      final SemanticsHandle handle = tester.ensureSemantics();
      Set<String>? controls;
      final OnboardingStep step = state.value.step;
      for (final Size size in _sizes) {
        await _show(tester, _flow(state.value), size: size);
        expect(
          find.bySemanticsLabel(RegExp('^Step ${step.index + 1} of 5: ')),
          findsOneWidget,
        );
        final Set<String> now = <String>{
          for (final Element element in find.byType(HButton).evaluate())
            '${element.widget.key}',
          for (final Element element in find.byType(HCheckbox).evaluate())
            '${element.widget.key}',
          for (final IsolationLevel level in IsolationLevel.values)
            if (_key('onboarding-isolation-${level.name}')
                .evaluate()
                .isNotEmpty)
              level.name,
        };
        controls ??= now;
        expect(now, controls, reason: '$size');
      }
      handle.dispose();
    });
  }

  testWidgets('level cards stand side by side, or as a list in one column', (
    WidgetTester tester,
  ) async {
    Future<(Rect, Rect)> cards(Size size) async {
      await _show(tester, _flow(isolationOnLinuxKernel), size: size);
      return (
        tester.getRect(_key('onboarding-isolation-namespaces')),
        tester.getRect(_key('onboarding-isolation-kernel')),
      );
    }

    final (Rect weak, Rect strong) = await cards(_window);
    expect(strong.left, greaterThan(weak.right));
    expect(strong.height, weak.height);
    // Beide Sätze beginnen auf einer Höhe, und der Abstand ist der zweier
    // Kacheln.
    Rect at(String key) => tester.getRect(_key(key));
    for (final OnboardingView view in <OnboardingView>[
      isolationOnLinuxKernel,
      isolationOnLinux,
    ]) {
      // Die Schrift der Tests ist fast doppelt so breit wie Inter; klein
      // gestellt bricht der Name wie in Inter nicht um.
      await _show(
        tester,
        Builder(
          builder: (BuildContext context) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: const TextScaler.linear(0.6)),
            child: _flow(view),
          ),
        ),
      );
      expect(
        at('onboarding-isolation-kernel-sentence').top,
        at('onboarding-isolation-namespaces-sentence').top,
      );
      // Der technische Name steht zuletzt.
      expect(
        at('onboarding-isolation-namespaces-backends').top,
        greaterThan(at('onboarding-isolation-namespaces-limit').bottom),
      );
    }
    final double between =
        at('onboarding-isolation-kernel').left -
        at('onboarding-isolation-namespaces').right +
        2 * HFocusRing.width;
    await _show(tester, _flow(agentsNoneFound));
    expect(
      at('onboarding-agent-codex').left - at('onboarding-agent-claude').right,
      closeTo(between, 0.01),
    );
    final (Rect first, Rect second) = await cards(_popup);
    expect(second.top, greaterThan(first.bottom));
    expect(second.left, first.left);
  });

  testWidgets('only the levels of this kind of computer get a card', (
    WidgetTester tester,
  ) async {
    await _show(tester, _flow(isolationOnLinux));
    expect(_key('onboarding-isolation-policy'), findsNothing);
    expect(_key('onboarding-isolation-namespaces'), findsOneWidget);
    expect(_key('onboarding-isolation-kernel'), findsOneWidget);
    // Der Befehl wartet hinter „Details".
    expect(_key('onboarding-isolation-kernel-fix'), findsNothing);
    await tester.tap(_key('onboarding-isolation-kernel-details-toggle'));
    await tester.pump();
    expect(_key('onboarding-isolation-kernel-fix'), findsOneWidget);

    await _show(tester, _flow(isolationOnMacos));
    expect(_key('onboarding-isolation-policy'), findsOneWidget);
    expect(_key('onboarding-isolation-namespaces'), findsNothing);
    expect(_key('onboarding-isolation-kernel'), findsNothing);
  });

  testWidgets('the box of an agent carries the name of the agent', (
    WidgetTester tester,
  ) async {
    final SemanticsHandle handle = tester.ensureSemantics();
    await _show(tester, _flow(agentsOneFound));
    expect(
      tester.getSemantics(_key('onboarding-agent-claude-use')),
      isSemantics(label: 'Claude Code', hasCheckedState: true, isChecked: true),
    );
    expect(
      tester.getSemantics(_key('onboarding-agent-pi-use')),
      isSemantics(label: 'pi', hasCheckedState: true, isChecked: false),
    );
    handle.dispose();
  });

  testWidgets('the whole tile takes the pointer', (WidgetTester tester) async {
    final List<String> log = <String>[];
    await _show(
      tester,
      OnboardingFlow(
        view: agentsOneFound,
        fistRenderer: immediateFistRenderer,
        callbacks: OnboardingCallbacks(
          onUseAgent: (String agent, bool use) => log.add('$agent:$use'),
        ),
      ),
    );
    await tester.tap(_key('onboarding-agent-opencode-about'));
    await tester.tap(_key('onboarding-agent-opencode-use'));
    expect(log, <String>['opencode:true', 'opencode:true']);
  });

  testWidgets('a sign-in put off names its command in the checklist', (
    WidgetTester tester,
  ) async {
    await _show(
      tester,
      _flow(
        OnboardingView(
          step: OnboardingStep.ready,
          isolation: isolationLinux,
          agents: <OnboardingAgent>[
            agent(
              'claude',
              selected: true,
              progress: OnboardingAgentProgress.signInLater,
            ),
          ],
        ),
      ),
    );
    expect(
      tester.widget<Text>(_key('onboarding-ready-skipped-claude')).data,
      contains('humanitl agents login claude'),
    );
  });

  testWidgets('an agent that failed or still waits names its next step', (
    WidgetTester tester,
  ) async {
    for (final (OnboardingAgentProgress progress, bool installed, String verb)
        in <(OnboardingAgentProgress, bool, String)>[
          (OnboardingAgentProgress.failed, false, 'install'),
          (OnboardingAgentProgress.failed, true, 'login'),
        ]) {
      await _show(
        tester,
        _flow(
          OnboardingView(
            step: OnboardingStep.ready,
            isolation: isolationLinux,
            agents: <OnboardingAgent>[
              agent(
                'codex',
                selected: true,
                progress: progress,
                installed: installed,
              ),
            ],
          ),
        ),
      );
      expect(
        tester.widget<Text>(_key('onboarding-ready-skipped-codex')).data,
        contains('humanitl agents $verb codex'),
      );
    }
    // Was noch wartet, installiert die App von hier aus.
    await _show(
      tester,
      _flow(
        OnboardingView(
          step: OnboardingStep.ready,
          isolation: isolationLinux,
          agents: <OnboardingAgent>[agent('codex', selected: true)],
        ),
      ),
    );
    expect(
      tester.widget<Text>(_key('onboarding-ready-skipped-codex')).data,
      'Codex is installed next, in the background, as long as Humanitl is '
      'open.',
    );
  });

  testWidgets('a quiet button takes the pointer up to its left edge', (
    WidgetTester tester,
  ) async {
    int calls = 0;
    void call() => calls++;
    Future<void> tapAt(String key) async {
      final Rect surface = tester.getRect(_key(key)).deflate(HFocusRing.width);
      await tester.tapAt(surface.centerLeft + const Offset(1, 0));
      await tester.pump();
    }

    for (final Size size in _sizes) {
      for (final (OnboardingView view, String key)
          in <(OnboardingView, String)>[
            (welcome, 'onboarding-skip'),
            (agentsNoneFound, 'onboarding-back'),
            (installSignInCode, 'onboarding-install-claude-later'),
          ]) {
        calls = 0;
        await _show(
          tester,
          OnboardingFlow(
            view: view,
            fistRenderer: immediateFistRenderer,
            callbacks: OnboardingCallbacks(
              onSkip: call,
              onBack: call,
              onSignInLater: (_) => call(),
            ),
          ),
          size: size,
        );
        await tapAt(key);
        expect(calls, 1, reason: '$key at $size');
      }
    }
  });

  testWidgets('focus and an open Details survive another arrangement', (
    WidgetTester tester,
  ) async {
    final List<String> log = <String>[];
    Future<void> show(OnboardingView view, Size size) => _show(
      tester,
      OnboardingFlow(
        view: view,
        fistRenderer: immediateFistRenderer,
        callbacks: OnboardingCallbacks(
          onUseAgent: (String agent, bool use) => log.add(agent),
        ),
      ),
      size: size,
    );
    // Zwei Kacheln nebeneinander, dann untereinander, und zurück.
    const Size narrow = Size(560, 640);
    await show(agentsNoneFound, _popup);
    Focus.of(
      tester.element(
        find
            .descendant(
              of: _key('onboarding-agent-opencode-use'),
              matching: find.byType(Text),
            )
            .first,
      ),
    ).requestFocus();
    await tester.pump();
    for (final Size size in <Size>[_popup, narrow, _full, _popup]) {
      await show(agentsNoneFound, size);
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pump();
    }
    expect(log, List<String>.filled(4, 'opencode'));

    await show(isolationOnLinux, _popup);
    await tester.tap(_key('onboarding-isolation-kernel-details-toggle'));
    await tester.pump();
    for (final Size size in <Size>[_full, narrow, _popup]) {
      await show(isolationOnLinux, size);
      expect(
        _key('onboarding-isolation-kernel-details'),
        findsOneWidget,
        reason: '$size',
      );
    }
  });

  testWidgets('German at scale 2 overflows nowhere and stays off the fist', (
    WidgetTester tester,
  ) async {
    for (final Size size in const <Size>[
      Size(1176, 1026),
      Size(1200, 1026),
      _popup,
      _full,
    ]) {
      for (final OnboardingView view in goldenStates.values) {
        await _show(
          tester,
          Builder(
            builder: (BuildContext context) => MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: const TextScaler.linear(2)),
              child: _flow(view),
            ),
          ),
          size: size,
          variant: GoldenVariant.darkDe,
        );
        expect(tester.takeException(), isNull, reason: '$size ${view.step}');
        // Kein Name und kein Zustandswort läuft aus seiner Karte.
        for (final Element card
            in find.byType(IsolationLevelCards).evaluate()) {
          final Rect cards = tester.getRect(find.byWidget(card.widget));
          for (final String level in <String>['namespaces', 'kernel']) {
            final Finder box = _key('onboarding-isolation-$level');
            for (final Finder part in <Finder>[
              _key('onboarding-isolation-$level-name'),
              find.descendant(of: box, matching: find.byType(HBadge)),
            ]) {
              for (final Element element in part.evaluate()) {
                expect(
                  tester.getRect(find.byWidget(element.widget)).right,
                  lessThanOrEqualTo(tester.getRect(box).right),
                  reason: '$size $level in $cards',
                );
              }
            }
          }
        }
        if (_key('onboarding-steps').evaluate().isNotEmpty &&
            _key('onboarding-fist').evaluate().isNotEmpty) {
          expect(
            tester.getRect(_key('onboarding-fist')).top,
            greaterThan(tester.getRect(_key('onboarding-steps')).bottom),
            reason: '$size ${view.step}',
          );
        }
      }
    }
  });

  // Ein Satz ohne Pfad, Befehl und Programmname (GitHub #274); alles Technische
  // hinter „Details", über die ganze Breite unter den Karten.
  //
  // Mutation proof: the title of the finding, its cause or the backend name
  // in the card changes the list of texts.
  testWidgets('a level that cannot start stays calm until asked', (
    WidgetTester tester,
  ) async {
    for (final Size size in <Size>[_popup, _window, _full]) {
      await _show(tester, _flow(isolationOnLinux), size: size);
      final Finder card = _key('onboarding-isolation-kernel');
      final Finder toggle = _key('onboarding-isolation-kernel-details-toggle');
      expect(
        tester
            .widgetList<Text>(
              find.descendant(of: card, matching: find.byType(Text)),
            )
            .map((Text text) => text.data)
            .toList(),
        <String>[
          'Own kernel',
          'Not on this computer',
          'The agent runs on its own kernel in a micro-VM; this costs extra '
              'packages, more memory and a longer start.',
          'This computer lacks something this level needs.',
          'Details',
        ],
      );
      expect(_key('onboarding-isolation-kernel-details'), findsNothing);
      expect(_key('onboarding-isolation-kernel-backends'), findsNothing);
      final Size closed = tester.getSize(card);
      final Finder other = _key('onboarding-isolation-namespaces');
      final Size before = tester.getSize(other);

      await tester.tap(toggle);
      await tester.pumpAndSettle();
      expect(tester.getSize(card), closed);
      expect(tester.getSize(other), before);
      final Rect panel = tester.getRect(
        find
            .ancestor(
              of: _key('onboarding-isolation-kernel-details'),
              matching: find.byType(DecoratedBox),
            )
            .first,
      );
      final Rect cards = tester.getRect(_key('onboarding-isolation-cards'));
      expect(panel.left, cards.left + HFocusRing.width);
      expect(panel.right, cards.right - HFocusRing.width);
      expect(panel.top, greaterThan(tester.getRect(card).bottom));
      expect(_key('onboarding-isolation-kernel-backends'), findsOneWidget);
      expect(_key('onboarding-isolation-kernel-fix'), findsOneWidget);

      await tester.tap(toggle);
      await tester.pumpAndSettle();
      expect(_key('onboarding-isolation-kernel-details'), findsNothing);
    }
  });

  testWidgets('the install screen says what Continue leaves behind', (
    WidgetTester tester,
  ) async {
    final Finder line = _key('onboarding-install-meanwhile');
    await _show(tester, _flow(installNothingReady));
    expect(tester.widget<Text>(line).data, startsWith('If you continue now, '));
    await _show(tester, _flow(installRunning));
    expect(
      tester.widget<Text>(line).data,
      'If you continue now, Codex keeps installing in the background. The '
      'agents still waiting follow as long as Humanitl is open.',
    );
    // Was auf einen Klick wartet, folgt nicht von selbst (GitHub #325).
    for (final OnboardingView view in <OnboardingView>[
      installAllReady,
      installHeld,
    ]) {
      await _show(tester, _flow(view));
      expect(line, findsNothing);
    }
  });

  // Ein Gang durch die App über die Bedienhilfe findet jedes Control an Rolle
  // und Namen (GitHub #274): Kein Name steht zweimal auf einem Bildschirm.
  //
  // Mutation proof: a plain "Try again" on the failed rows stands twice.
  testWidgets('every control has a name of its own, every step a heading', (
    WidgetTester tester,
  ) async {
    final SemanticsHandle handle = tester.ensureSemantics();
    final List<OnboardingAgent> failed = <OnboardingAgent>[
      for (final String id in <String>['claude', 'codex'])
        agent(
          id,
          selected: true,
          progress: OnboardingAgentProgress.failed,
          failure: const Diagnostic(
            code: 'AGENT_009',
            severity: Severity.error,
            why: 'the download broke off',
          ),
        ),
    ];
    for (final OnboardingView view in <OnboardingView>[
      ...goldenStates.values,
      readyUpdates,
      isolationRefused,
      readySkipped,
      installSignInEnded,
      installCodeNotTaken,
      installCodeRejected,
      OnboardingView(
        step: OnboardingStep.install,
        isolation: isolationLinux,
        agents: failed,
      ),
    ]) {
      await _show(tester, _flow(view));
      final List<String> names = <String>[];
      int headings = 0;
      void visit(SemanticsNode node) {
        if (node.isMergedIntoParent) {
          return;
        }
        final SemanticsData data = node.getSemanticsData();
        if (data.flagsCollection.isHeader) {
          headings++;
        }
        if (data.flagsCollection.isButton ||
            data.flagsCollection.isTextField ||
            data.flagsCollection.isChecked != CheckedState.none) {
          expect(
            data.label,
            isNotEmpty,
            reason: '${view.step.name}, below ${node.parent?.label}: $data',
          );
          names.add(data.label);
        }
        node.visitChildren((SemanticsNode child) {
          visit(child);
          return true;
        });
      }

      visit(
        tester
            .binding
            .renderViews
            .first
            .owner!
            .semanticsOwner!
            .rootSemanticsNode!,
      );
      expect(names, isNotEmpty);
      expect(names.toSet(), hasLength(names.length), reason: '$names');
      expect(headings, greaterThanOrEqualTo(1), reason: view.step.name);
    }
    handle.dispose();
  });
}
