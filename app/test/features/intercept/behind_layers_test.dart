// Hinter einem Modal, dem Einstellungsblatt oder einem Menü entscheidet auch
// eine Bedienungshilfe nichts (GitHub #325): Der Zeiger kommt dort nicht
// vorbei, und die Semantik-Aktion von „Erlauben" und „Blockieren" auch nicht.

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/ui.dart';

import 'harness.dart';

SemanticsFinder _action(String label) => find.semantics.byPredicate(
  (SemanticsNode node) =>
      node.label == label &&
      node.getSemanticsData().hasAction(SemanticsAction.tap),
);

Future<void> _settle(WidgetTester tester) async {
  for (int i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

Future<void> _ctrl(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
  await tester.sendKeyEvent(key);
  await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
  await _settle(tester);
}

void main() {
  // Mutation proof: `HLayerScope` without `BlockSemantics` leaves both there.
  testWidgets('Allow and Block are out of reach behind every layer', (
    WidgetTester tester,
  ) async {
    final SemanticsHandle semantics = tester.ensureSemantics();
    final FakeDaemonClient client = fakeDaemon(
      arriveAt(held(1, host: 'api.example.com'), Duration.zero),
    );
    await pumpIntercept(tester, client: client);
    await playScript(tester);
    await _settle(tester);
    void reachable(Matcher matcher, String reason) {
      expect(_action('Allow'), matcher, reason: reason);
      expect(_action('Block'), matcher, reason: reason);
    }

    reachable(findsOne, 'nothing open');
    for (final (String name, LogicalKeyboardKey key)
        in <(String, LogicalKeyboardKey)>[
          ('the palette, an HModal', LogicalKeyboardKey.keyK),
          ('the settings', LogicalKeyboardKey.comma),
        ]) {
      await _ctrl(tester, key);
      expect(HLayerScope.openLayers.value, 1, reason: name);
      reachable(findsNothing, name);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await _settle(tester);
      reachable(findsOne, '$name closed');
    }
    expect(client.decisions, isEmpty);
    semantics.dispose();
  });
}
