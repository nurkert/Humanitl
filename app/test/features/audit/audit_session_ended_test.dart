// Die Zeile `session.ended` im Audit-Screen nennt die gescheiterten Flows
// (GitHub #145): „2 requests failed" auf Englisch, „2 Anfragen gescheitert"
// auf Deutsch, und mit einem Flow die Einzahl. Bei
// `failed = 0` und bei einem Record von vor #145 ohne das Feld steht nichts
// Zusätzliches da, auch keine Null.
//
// Die Kette kommt aus einer Unterklasse des Fakes und nicht aus dem Fake
// selbst: Dessen gespielte Kette ist gemeinsam genutzt, und drei Zeilen für
// diesen einen Test gehören nicht hinein.

import 'dart:convert';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ipc/daemon_client.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';

import 'harness.dart';

final TargetPlatformVariant _linux = TargetPlatformVariant.only(
  TargetPlatform.linux,
);

/// Ein Fake, dessen Kette vier `session.ended` trägt: mit einem und mit zwei
/// gescheiterten Flows, mit keinem und in der Form von vor #145.
class _EndedSessions extends FakeDaemonClient {
  @override
  List<AuditRecordRow> get auditRecords => <AuditRecordRow>[
    _ended(4, <String, Object?>{'flows_total': 6, 'failed': 1}),
    _ended(3, <String, Object?>{'flows_total': 5, 'failed': 2}),
    _ended(2, <String, Object?>{'flows_total': 4, 'failed': 0}),
    _ended(1, <String, Object?>{'flows_total': 3}),
  ];
}

AuditRecordRow _ended(int seq, Map<String, Object?> data) {
  final String dataJson = jsonEncode(data);
  return AuditRecordRow(
    seq: seq,
    ts: fakeAuditTs(seq),
    kind: 'session.ended',
    session: FakeDaemonClient.defaultSession.value,
    dataJson: dataJson,
    line: fakeAuditLine(
      seq: seq,
      ts: fakeAuditTs(seq),
      kind: 'session.ended',
      session: FakeDaemonClient.defaultSession.value,
      dataJson: dataJson,
    ),
  );
}

/// Der Text der Zusammenfassung in der Zeile [seq].
String _summary(WidgetTester tester, int seq) {
  final Iterable<Text> texts = tester.widgetList<Text>(
    find.descendant(
      of: find.byKey(ValueKey<int>(seq)),
      matching: find.byType(Text),
    ),
  );
  // Die letzte Zelle ist die Zusammenfassung.
  return texts.last.data ?? '';
}

void main() {
  for (final (Locale locale, String one, String expected)
      in <(Locale, String, String)>[
        (const Locale('en'), '1 request failed', '2 requests failed'),
        (const Locale('de'), '1 Anfrage gescheitert', '2 Anfragen gescheitert'),
      ]) {
    testWidgets('session_ended_row_names_failed_flows_${locale.languageCode}', (
      WidgetTester tester,
    ) async {
      await pumpAudit(tester, client: _EndedSessions(), locale: locale);

      expect(_summary(tester, 4), one);
      expect(_summary(tester, 3), expected);
      expect(find.text(expected), findsOneWidget);
      // Null gescheitert und ein alter Record ohne das Feld: nichts dazu.
      expect(_summary(tester, 2), isEmpty);
      expect(_summary(tester, 1), isEmpty);
      expect(
        find.textContaining(
          RegExp(r'\b0 (requests? failed|Anfragen? gescheitert)'),
        ),
        findsNothing,
      );
    }, variant: _linux);
  }
}
