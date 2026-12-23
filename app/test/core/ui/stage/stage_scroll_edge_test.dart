// Der Rand über „Mehr weiter unten" bei großer Schrift in wenig Höhe (GitHub
// #325): Muss er einen Knopf anschneiden, dann nie dessen Zeile.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/stage/stage_scroll.dart';

import '../../../goldens/support/golden_variants.dart';

void main() {
  // Mutation proof: `edge = height` instead of `above(lines)` cuts a line.
  testWidgets('the edge never cuts a line, not even where it cuts a button', (
    WidgetTester tester,
  ) async {
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      goldenFrame(
        variant: GoldenVariant.darkEn,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: 400,
            height: 170,
            child: StageScroll(
              child: Column(
                key: const Key('column'),
                children: <Widget>[
                  for (int i = 0; i < 6; i++)
                    DecoratedBox(
                      decoration: const BoxDecoration(),
                      child: SizedBox(
                        height: 92,
                        child: Align(
                          alignment: Alignment.bottomCenter,
                          child: Text(
                            'Button $i',
                            style: const TextStyle(fontSize: 14, height: 1),
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pump();
    final Finder fade = find.byKey(const Key('onboarding-more-fade'));
    final Finder solid = find.descendant(
      of: fade,
      matching: find.byType(ColoredBox),
    );
    final ScrollPosition position = tester
        .state<ScrollableState>(find.byType(Scrollable).first)
        .position;
    int cutButtons = 0;
    for (double at = 0; at < position.maxScrollExtent; at += 5) {
      position.jumpTo(at);
      await tester.pump();
      await tester.pump();
      if (fade.evaluate().isEmpty) {
        continue;
      }
      final double edge = solid.evaluate().isEmpty
          ? tester.getRect(fade).bottom
          : tester.getRect(solid).top;
      for (int i = 0; i < 6; i++) {
        final Finder text = find.text('Button $i');
        final Rect line = tester.getRect(text);
        expect(
          line.top < edge - 1 && line.bottom > edge + 1,
          isFalse,
          reason: 'button $i at $at, the edge at $edge',
        );
        final Rect box = tester.getRect(
          find.ancestor(of: text, matching: find.byType(DecoratedBox)).first,
        );
        if (box.top < edge - 1 && box.bottom > edge + 1) {
          cutButtons++;
        }
      }
    }
    expect(cutButtons, greaterThan(0), reason: 'the fallback was reached');
  });
}
