// Die leise Aktion „Nach Updates suchen" im Startfenster (GitHub #204): Sie
// steht da, solange `update.check` aus ist und niemand den Schlüssel gesetzt
// hat, fragt erst auf Klick und schaltet nichts ein.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';

import '../../harness/app_harness.dart';

final Finder _action = find.byKey(const Key('start-update-check'));
final Finder _result = find.byKey(const Key('start-update-result'));

Future<void> _pumpStart(WidgetTester tester, FakeDaemonClient client) async {
  await pumpApp(tester, client: client, startWindow: true);
  await tester.pump();
  await tester.pump();
}

ConfigValues _set(bool check) => ConfigValues(
  values: <String, Object?>{
    'update': <String, Object?>{'check': check},
  },
  origins: const <String, String>{'update.check': 'global'},
);

void main() {
  testWidgets('a fresh configuration shows the action and asks nobody', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..updateStatus = const UpdateStatus(
        currentVersion: '0.0.42',
        latestVersion: '0.0.42',
      );
    await _pumpStart(tester, client);
    await tester.pumpAndSettle();

    expect(_action, findsOneWidget);
    expect(_result, findsNothing);
    expect(
      client.updateChecks,
      isNot(contains(true)),
      reason: 'nothing may ask GitHub before a click',
    );

    await tester.tap(_action);
    await tester.pumpAndSettle();
    expect(client.updateChecks.last, isTrue);
    expect(tester.widget<Text>(_result).data, 'Humanitl 0.0.42 is up to date.');
    expect(
      client.configWrites.where(
        ((String, String) write) => write.$1 == 'update.check',
      ),
      isEmpty,
      reason: 'the action asks once and switches nothing on',
    );
  });

  testWidgets('a newer release is named under the action', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..updateStatus = const UpdateStatus(
        currentVersion: '0.0.42',
        latestVersion: '0.0.43',
        available: true,
      );
    await _pumpStart(tester, client);
    await tester.pumpAndSettle();
    await tester.tap(_action);
    await tester.pumpAndSettle();
    expect(tester.widget<Text>(_result).data, 'Humanitl 0.0.43 is available.');
  });

  for (final bool check in <bool>[false, true]) {
    testWidgets('an answered question (update.check = $check) hides it', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = FakeDaemonClient()
        ..configValues = _set(check);
      await _pumpStart(tester, client);
      await tester.pumpAndSettle();
      expect(_action, findsNothing);
    });
  }
}
