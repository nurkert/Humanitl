// Tests der Übersetzung Proto ↔ Domäne (HUM-019). Der wichtigste Test ist
// der Namensabgleich: `convert.dart` bildet Enums nach Position ab und ist
// nur richtig, solange beide Seiten dieselbe Reihenfolge haben.

import 'dart:convert';

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/convert.dart';
import 'package:humanitl/core/ipc/generated/humanitl/v1/common.pbenum.dart'
    as pb;
import 'package:humanitl/core/ipc/generated/humanitl/v1/humanitl.pb.dart' as pb;
import 'package:humanitl/core/ipc/generated/humanitl/v1/rules.pb.dart' as pb;
import 'package:protobuf/protobuf.dart'
    show FieldInfo, GeneratedMessage, ProtobufEnum;
import 'package:protobuf/well_known_types/google/protobuf/empty.pb.dart';
import 'package:protobuf/well_known_types/google/protobuf/timestamp.pb.dart';

/// `FLOW_STATE_HELD` → `held`, `BLOCK_REASON_HOLD_MAX_FLOWS` → `holdMaxFlows`.
String camel(String wireName, String prefix) {
  final List<String> parts = wireName.substring(prefix.length).split('_');
  return parts.first.toLowerCase() +
      parts
          .skip(1)
          .map(
            (String p) =>
                p.substring(0, 1).toUpperCase() + p.substring(1).toLowerCase(),
          )
          .join();
}

void checkParity<T extends Enum>(
  List<ProtobufEnum> wire,
  List<T> domain,
  String prefix,
) {
  final List<String> wireNames = wire
      .where((ProtobufEnum e) => e.value != 0)
      .map((ProtobufEnum e) => camel(e.name, prefix))
      .toList();
  expect(wireNames, domain.map((T e) => e.name).toList(), reason: prefix);
  for (final ProtobufEnum e in wire) {
    expect(
      enumFromWire(domain, e.value)?.name,
      e.value == 0 ? isNull : camel(e.name, prefix),
    );
  }
  expect(enumFromWire(domain, 9999), isNull);
  for (final T member in domain) {
    expect(enumToWire(member), member.index + 1);
  }
}

void main() {
  // HUM-507: a field the person fills in travels as `EditSetting`; a daemon
  // before 1.50 sent an empty `ChangeSetting` for it, and that still opens
  // the same control. A `ChangeSetting` with a value stays one.
  test('an empty ChangeSetting of an older daemon reads as EditSetting', () {
    FixAction? read(pb.FixAction action) => action.toDomain();
    expect(
      read(
        pb.FixAction(
          editSetting: pb.FixAction_EditSetting(key: 'llm.api_key_ref'),
        ),
      ),
      const FixAction.editSetting(key: 'llm.api_key_ref'),
    );
    expect(
      read(
        pb.FixAction(
          changeSetting: pb.FixAction_ChangeSetting(key: 'sandbox.work_dir'),
        ),
      ),
      const FixAction.editSetting(key: 'sandbox.work_dir'),
    );
    expect(
      read(
        pb.FixAction(
          changeSetting: pb.FixAction_ChangeSetting(
            key: 'sandbox.backend',
            value: 'auto',
          ),
        ),
      ),
      const FixAction.changeSetting(key: 'sandbox.backend', value: 'auto'),
    );
  });

  test('every domain enum lists the wire members in wire order', () {
    checkParity(pb.FlowState.values, FlowState.values, 'FLOW_STATE_');
    checkParity(pb.DecisionKind.values, DecisionKind.values, 'DECISION_KIND_');
    checkParity(pb.BlockReason.values, BlockReason.values, 'BLOCK_REASON_');
    checkParity(
      pb.DecisionSource.values,
      DecisionSource.values,
      'DECISION_SOURCE_',
    );
    checkParity(
      pb.UpstreamError.values,
      UpstreamError.values,
      'UPSTREAM_ERROR_',
    );
    checkParity(pb.Method.values, Method.values, 'METHOD_');
    checkParity(pb.Scheme.values, Scheme.values, 'SCHEME_');
    checkParity(pb.Upgrade.values, Upgrade.values, 'UPGRADE_');
    checkParity(pb.Severity.values, Severity.values, 'SEVERITY_');
    checkParity(pb.RuleAction.values, RuleAction.values, 'RULE_ACTION_');
    checkParity(pb.FindingTier.values, FindingTier.values, 'FINDING_TIER_');
    checkParity(
      pb.FindingLocation.values,
      FindingLocation.values,
      'FINDING_LOCATION_',
    );
    checkParity(pb.SandboxState.values, SandboxState.values, 'SANDBOX_STATE_');
    checkParity(pb.MountMode.values, MountMode.values, 'MOUNT_MODE_');
    checkParity(pb.ValueOrigin.values, ValueOrigin.values, 'VALUE_ORIGIN_');
    checkParity(
      pb.IsolationLevel.values,
      IsolationLevel.values,
      'ISOLATION_LEVEL_',
    );
  });

  test('SandboxBackendList keeps levels, availability and findings', () {
    final SandboxBackendList list =
        (pb.SandboxBackendList()
              ..minIsolation = pb.IsolationLevel.ISOLATION_LEVEL_KERNEL
              ..backends.add(
                pb.SandboxBackend()
                  ..name = 'other'
                  ..isolationLevel =
                      pb.IsolationLevel.ISOLATION_LEVEL_NAMESPACES
                  ..diagnostics.add(
                    pb.Diagnostic()
                      ..code = 'SANDBOX_048'
                      ..severity = pb.Severity.SEVERITY_BLOCKING,
                  ),
              ))
            .toDomain();
    expect(list.minIsolation, IsolationLevel.kernel);
    final SandboxBackendInfo other = list.backends.single;
    expect(other.name, 'other');
    expect(other.isolation, IsolationLevel.namespaces);
    expect(other.available, isFalse);
    expect(other.diagnostics.single.code, 'SANDBOX_048');
  });

  test('DoctorReport keeps its backend groups in order (HUM-436)', () {
    final DoctorReport report =
        (pb.DoctorReport()
              ..checks.add(
                pb.DoctorCheck()
                  ..id = 'seccomp'
                  ..status = pb.CheckStatus.CHECK_STATUS_OK,
              )
              ..backends.add(
                pb.DoctorBackend()
                  ..name = 'chosen'
                  ..stage = 'chosen'
                  ..selected = true
                  ..checks.add(
                    pb.DoctorCheck()
                      ..id = 'probe'
                      ..status = pb.CheckStatus.CHECK_STATUS_FAIL
                      ..evidence = 'not started: SANDBOX_011'
                      ..diagnostic = (pb.Diagnostic()
                        ..code = 'DOCTOR_014'
                        ..severity = pb.Severity.SEVERITY_BLOCKING),
                  ),
              )
              ..backends.add(
                pb.DoctorBackend()
                  ..name = 'other'
                  ..stage = 'other/plain'
                  ..checks.add(
                    pb.DoctorCheck()
                      ..id = 'admitted'
                      ..status = pb.CheckStatus.CHECK_STATUS_WARN,
                  ),
              ))
            .toDomain();
    expect(report.checks.single.id, 'seccomp');
    expect(
      report.backends.map((DoctorBackendGroup group) => group.name),
      <String>['chosen', 'other'],
    );
    final DoctorBackendGroup chosen = report.backends.first;
    expect(chosen.selected, isTrue);
    expect(chosen.worst, DoctorStatus.fail);
    expect(chosen.checks.single.diagnostic?.code, 'DOCTOR_014');
    final DoctorBackendGroup other = report.backends.last;
    expect(other.selected, isFalse);
    expect(other.stage, 'other/plain');
    expect(other.worst, DoctorStatus.warn);
    // Ein Daemon vor Minor 35 schickt keine Gruppe.
    expect(pb.DoctorReport().toDomain().backends, isEmpty);
  });

  test('Info becomes DaemonInfo', () {
    final DaemonInfo info =
        (pb.Info()
              ..daemonVersion = '0.1.0'
              ..protoMajor = 1
              ..protoMinor = 3
              ..capabilities.addAll(<String>['fake', 'proxy.h1'])
              ..sessionId = 'abc')
            .toDomain();
    expect(info.daemonVersion, '0.1.0');
    expect(info.protoVersion, '1.3');
    expect(info.isFake, isTrue);
    expect(info.hasSession, isTrue);
  });

  test('a row carries the apex, and a missing field is the empty string', () {
    final Flow known =
        (pb.FlowSummary()
              ..flowId = '018f0000-0000-7000-8000-000000000002'
              ..authority = (pb.Authority()..host = 'a.b.github.io')
              ..apex = 'b.github.io')
            .toDomain();
    expect(known.apex, 'b.github.io');

    // Ein Daemon, der nichts sagt, sagt nicht „unbedenklich": Das Feld bleibt
    // leer, und der Client leitet nichts aus dem Host ab (HUM-091).
    final Flow unknown =
        (pb.FlowSummary()
              ..flowId = '018f0000-0000-7000-8000-000000000003'
              ..authority = (pb.Authority()..host = 'a.b.github.io'))
            .toDomain();
    expect(unknown.apex, isEmpty);
  });

  test('a row carries the catalog id, and a missing field is empty', () {
    final Flow known =
        (pb.FlowSummary()
              ..flowId = '018f0000-0000-7000-8000-000000000005'
              ..authority = (pb.Authority()..host = 'registry.npmjs.org')
              ..apex = 'npmjs.org'
              ..catalogId = 'npm')
            .toDomain();
    expect(known.catalogId, 'npm');

    // Ein Daemon, der keinen Dienst kennt, sagt nicht „unbedenklich": Das Feld
    // bleibt leer, und der Client schlägt nichts aus dem Host nach (HUM-094).
    final Flow unknown =
        (pb.FlowSummary()
              ..flowId = '018f0000-0000-7000-8000-000000000006'
              ..authority = (pb.Authority()..host = 'evil.example'))
            .toDomain();
    expect(unknown.catalogId, isEmpty);
  });

  test(
    'a row carries the note of a block, and no note is the empty string',
    () {
      final Flow blocked =
          (pb.FlowSummary()
                ..flowId = '018f0000-0000-7000-8000-000000000004'
                ..authority = (pb.Authority()..host = 'api.github.com')
                ..decision = pb.DecisionKind.DECISION_KIND_BLOCK
                ..blockReason = pb.BlockReason.BLOCK_REASON_USER
                ..decisionNote = 'use PyPI')
              .toDomain();
      expect(blocked.decisionNote, 'use PyPI');

      // Kein Feld heißt: zu dieser Entscheidung gibt es keine Notiz. Der Client
      // erfindet keine und säubert keine nach (HUM-117).
      final Flow allowed =
          (pb.FlowSummary()
                ..flowId = '018f0000-0000-7000-8000-000000000005'
                ..authority = (pb.Authority()..host = 'api.github.com')
                ..decision = pb.DecisionKind.DECISION_KIND_ALLOW)
              .toDomain();
      expect(allowed.decisionNote, isEmpty);
    },
  );

  test('the trail of open findings travels both ways (HUM-160)', () {
    const FlowId id = FlowId('018f0000-0000-7000-8000-000000000006');
    expect(
      const Decision.allow(acknowledgedFindings: <int>[0, 2])
          .toProto(id)
          .acknowledgedFindings,
      <int>[0, 2],
    );
    expect(const Decision.allow().toProto(id).acknowledgedFindings, isEmpty);

    final Flow counted =
        (pb.FlowSummary()
              ..flowId = id.value
              ..authority = (pb.Authority()..host = 'api.example.com')
              ..unresolvedFindings = 0)
            .toDomain();
    expect(counted.unresolvedFindings, 0, reason: 'a zero is a count');
    final Flow uncounted =
        (pb.FlowSummary()
              ..flowId = id.value
              ..authority = (pb.Authority()..host = 'api.example.com'))
            .toDomain();
    expect(uncounted.unresolvedFindings, isNull, reason: 'absent is not zero');

    final FlowEvent? decided =
        (pb.FlowEvent()
              ..decided = (pb.FlowEvent_Decided()
                ..flowId = id.value
                ..kind = pb.DecisionKind.DECISION_KIND_ALLOW
                ..unresolvedFindings = 1))
            .toDomain();
    expect((decided as FlowEventDecided).unresolvedFindings, 1);
  });

  test('the hard block travels in the row (HUM-159)', () {
    final Flow locked =
        (pb.FlowSummary()
              ..flowId = 'f'
              ..authority = (pb.Authority()..host = 'bank.example.com')
              ..sendRefusal = (pb.Diagnostic()
                ..code = 'HOLD_004'
                ..why = 'the request carries a checksum-confirmed iban'))
            .toDomain();
    expect(locked.sendRefusal?.code, 'HOLD_004');
    expect(
      locked.sendRefusal?.why,
      'the request carries a checksum-confirmed iban',
    );
    final Flow open =
        (pb.FlowSummary()
              ..flowId = 'g'
              ..authority = (pb.Authority()..host = 'bank.example.com'))
            .toDomain();
    expect(open.sendRefusal, isNull, reason: 'absent is no lock');
  });

  test('FlowEvent.received carries the summary and the deadline', () {
    final DateTime deadline = DateTime.utc(2026, 9, 3, 10, 5);
    final pb.FlowEvent event = pb.FlowEvent()
      ..at = Timestamp.fromDateTime(DateTime.utc(2026, 9, 3, 10))
      ..received = (pb.FlowEvent_Received()
        ..summary = (pb.FlowSummary()
          ..flowId = '018f0000-0000-7000-8000-000000000002'
          ..sessionId = '018f0000-0000-7000-8000-000000000001'
          ..method = pb.Method.METHOD_POST
          ..scheme = pb.Scheme.SCHEME_HTTPS
          ..authority = (pb.Authority()
            ..host = 'xn--mnchen-3ya.example'
            ..port = 443
            ..displayHost = 'münchen.example')
          ..path = '/graphql'
          ..state = pb.FlowState.FLOW_STATE_HELD
          ..requestSize = Int64(306)
          ..deadline = Timestamp.fromDateTime(deadline)
          ..originTool = 'opencode'));

    final FlowEvent? domain = event.toDomain();

    expect(domain, isA<FlowEventReceived>());
    final Flow flow = (domain! as FlowEventReceived).flow;
    expect(flow.id, const FlowId('018f0000-0000-7000-8000-000000000002'));
    expect(flow.method, Method.post);
    expect(flow.methodLabel, 'POST');
    // Angezeigt wird das A-Label; die Unicode-Form bleibt am Authority-Wert
    // erhalten (GitHub #103).
    expect(flow.host, 'xn--mnchen-3ya.example');
    expect(flow.authority.display(Scheme.https), 'xn--mnchen-3ya.example');
    expect(flow.authority.unicodeHost, 'münchen.example');
    expect(flow.state, FlowState.held);
    expect(flow.isHeld, isTrue);
    expect(flow.decision, isNull);
    expect(flow.deadline?.toUtc(), deadline);
    expect(flow.requestSize, 306);
    expect(domain.flowId, flow.id);
  });

  test('FlowEvent.open_in_app carries the folder and belongs to no flow '
      '(HUM-539)', () {
    final FlowEvent? domain =
        (pb.FlowEvent()
              ..at = Timestamp.fromDateTime(DateTime.utc(2026, 11, 21))
              ..openInApp = (pb.FlowEvent_OpenInApp()..path = '/home/dev/api'))
            .toDomain();
    expect(domain, isA<FlowEventOpenInApp>());
    expect((domain! as FlowEventOpenInApp).path, '/home/dev/api');
    expect(domain.flowId, isNull);
  });

  test('an unset event is null, an unknown method keeps its raw token', () {
    expect(pb.FlowEvent().toDomain(), isNull);
    final Flow flow =
        (pb.FlowSummary()
              ..method = pb.Method.METHOD_OTHER
              ..methodRaw = 'propfind')
            .toDomain();
    expect(flow.method, Method.other);
    expect(flow.methodLabel, 'PROPFIND');
  });

  test('Decision becomes a DecideRequest', () {
    const FlowId id = FlowId('018f0000-0000-7000-8000-000000000004');
    expect(
      const Decision.allow().toProto(id).whichDecision(),
      pb.DecideRequest_Decision.allow,
    );
    final pb.DecideRequest block = const Decision.block(note: 'use PyPI')
        .toProto(id);
    expect(block.whichDecision(), pb.DecideRequest_Decision.block);
    expect(block.block.note, 'use PyPI');
    expect(block.flowIds, <String>[id.value]);
    final pb.DecideRequest edited = const Decision.allowEdited(
      request: EditedRequest(
        method: Method.post,
        url: 'https://api.github.com/repos',
        headers: <Header>[
          Header(name: 'x', value: <int>[1]),
        ],
        body: <int>[0, 255],
      ),
    ).toProto(id);
    expect(edited.allowEdited.body, <int>[0, 255]);
    expect(edited.allowEdited.method, pb.Method.METHOD_POST);
    expect(
      () => const Decision.timedOut().toProto(id),
      throwsA(isA<ArgumentError>()),
    );
  });

  test('a rule survives the round trip', () {
    final Rule rule = Rule(
      id: const RuleId('018f0000-0000-7000-8000-0000000000a1'),
      action: RuleAction.allow,
      matcher: const RuleMatcher(
        host: '**.npmjs.org',
        methods: <Method>[Method.get, Method.head],
        path: '/**',
        scheme: Scheme.https,
        port: 443,
        upgrade: Upgrade.none,
      ),
      expires: RuleExpiry.at(at: DateTime.utc(2026, 9, 3, 12)),
      createdFrom: const FlowId('018f0000-0000-7000-8000-000000000002'),
      note: 'npm install',
      createdAt: DateTime.utc(2026, 9, 3, 11),
      position: 2,
      hitCount: 14,
      allowPrivate: true,
    );
    final Rule back = rule.toProto().toDomain();
    // Zeitstempel kommen lokal zurück; verglichen wird der Zeitpunkt.
    expect(
      back.copyWith(expires: rule.expires, createdAt: rule.createdAt),
      rule,
    );
    expect(
      (back.expires as RuleExpiryAt).at.toUtc(),
      DateTime.utc(2026, 9, 3, 12),
    );
    expect(back.createdAt?.toUtc(), DateTime.utc(2026, 9, 3, 11));
    expect(back.createdAt?.isUtc, isFalse);
    final Rule remembered = const Decision.allow()
        .toProto(const FlowId('x'), remember: rule)
        .remember
        .toDomain();
    expect(remembered.matcher.host, '**.npmjs.org');
    expect(
      (pb.Rule()..expires = pb.RuleExpiry()).toDomain().expires,
      const RuleExpiry.session(),
    );
  });

  test('rule_disabled_survives_the_round_trip', () {
    // Lesen: eine Proto, die das Feld trägt, kommt als abgeschaltete Regel an.
    expect((pb.Rule()..disabled = true).toDomain().disabled, isTrue);
    expect(pb.Rule().toDomain().disabled, isFalse);

    // Schreiben: `toProto` gibt das Feld weiter. Ohne diese Zeile verlöre
    // jede Regel, die einmal durch den Konverter läuft -- Probelauf, Editor --
    // ihren Zustand.
    final Rule off = Rule(
      id: const RuleId('018f0000-0000-7000-8000-0000000000a1'),
      action: RuleAction.block,
      matcher: const RuleMatcher(host: 'models.dev'),
      expires: const RuleExpiry.never(),
      bundled: true,
      disabled: true,
    );
    expect(off.toProto().disabled, isTrue);
    expect(off.toProto().toDomain().disabled, isTrue);
    expect(off.copyWith(disabled: false).toProto().disabled, isFalse);
  });

  test('a diagnostic with a fix and a docs link converts', () {
    final Diagnostic diagnostic =
        (pb.Diagnostic()
              ..code = 'TLS_001'
              ..severity = pb.Severity.SEVERITY_WARNING
              ..why = 'curl does not trust the CA'
              ..fix = (pb.FixAction()
                ..setEnv = (pb.FixAction_SetEnv()
                  ..key = 'CURL_CA_BUNDLE'
                  ..value = '/etc/humanitl/ca.crt'))
              ..docsUrl = 'https://example.invalid/#tls_001')
            .toDomain();
    expect(diagnostic.code, 'TLS_001');
    expect(diagnostic.area, 'tls');
    expect(diagnostic.isFailure, isFalse);
    expect(
      diagnostic.fix,
      const FixAction.setEnv(
        key: 'CURL_CA_BUNDLE',
        value: '/etc/humanitl/ca.crt',
      ),
    );
    expect(pb.Diagnostic().toDomain().fix, isNull);
  });

  test('flow_diagnostic_carries_the_flow_id', () {
    // Feld 16 nennt den Fluss, zu dem der Befund gehört; Feld 12 nennt keinen.
    // Fällt die Kennung hier weg, kann keine Ansicht den Befund mehr an die
    // Anfrage hängen, die gerade gescheitert ist. Rot, sobald `convert.dart`
    // `flowId` wieder weglässt.
    final pb.Diagnostic refused = pb.Diagnostic()
      ..code = 'TLS_001'
      ..severity = pb.Severity.SEVERITY_WARNING
      ..why = 'curl in the sandbox does not trust the Humanitl CA yet';
    final FlowEvent? event =
        (pb.FlowEvent()
              ..flowDiagnostic = (pb.FlowEvent_FlowDiagnostic()
                ..flowId = '018f0001-0000-7000-8000-000000060000'
                ..diagnostic = refused))
            .toDomain();
    expect(event, isA<FlowEventDiagnostic>());
    final FlowEventDiagnostic withFlow = event! as FlowEventDiagnostic;
    expect(
      withFlow.flowId,
      const FlowId('018f0001-0000-7000-8000-000000060000'),
    );
    // Und über den gemeinsamen Getter, den jeder Aufrufer benutzt, der nur
    // ein `FlowEvent` in der Hand hat.
    expect(
      (withFlow as FlowEvent).flowId,
      const FlowId('018f0001-0000-7000-8000-000000060000'),
    );
    expect(withFlow.diagnostic.code, 'TLS_001');

    final FlowEvent? plain = (pb.FlowEvent()..diagnostic = refused).toDomain();
    expect(plain, isA<FlowEventDiagnostic>());
    final FlowEventDiagnostic sessionWide = plain! as FlowEventDiagnostic;
    expect(sessionWide.flowId, isNull);
    expect((sessionWide as FlowEvent).flowId, isNull);

    // Ein leeres Feld 16 ist keine Kennung. Die ganze Unterscheidung „gehört
    // zu einem Fluss" gegen „gehört zur Sitzung" läuft über null; ein
    // `FlowId('')` wäre ein Fluss, den es nicht gibt.
    // Rot, sobald der Zweig wieder bedingungslos `FlowId(...)` schreibt.
    final FlowEvent? empty =
        (pb.FlowEvent()
              ..flowDiagnostic = (pb.FlowEvent_FlowDiagnostic()
                ..flowId = ''
                ..diagnostic = refused))
            .toDomain();
    expect((empty! as FlowEventDiagnostic).flowId, isNull);
    expect(empty.flowId, isNull);
  });

  // Der Hinweis des Daemons erreicht den Emulator nie (HUM-042). Er kommt als
  // eigener Rahmen, und diese Seite hat eine eigene Fläche dafür: den Streifen
  // über dem Terminal. Ginge er als Bild-Frame durch, stünde die Zeile quer
  // über dem Bild eines Vollbild-TUI -- so war es bis zum 2026-09-07, und ein
  // Mensch vor dem Bildschirm hat es gemeldet.
  test('a notice of the daemon never becomes a terminal frame', () {
    expect(
      (pb.TerminalOutput()
            ..notice = '[humanitl] request held: GET example.com/ · waiting')
          .toDomain(),
      isNull,
    );
    // Und die Bytes daneben kommen weiterhin an, sonst wäre oben nur alles
    // still.
    expect(
      (pb.TerminalOutput()..data = <int>[104, 105]).toDomain(),
      isA<TerminalOutput>(),
    );
  });

  test('FlowFilter becomes a ListFlowsRequest', () {
    final pb.ListFlowsRequest request = const FlowFilter(
      query: 'host:github.com',
      since: FlowId('018f'),
      includePassthrough: true,
    ).toProto(limit: 50, cursor: 'c1');
    expect(request.filter, 'host:github.com');
    expect(request.sinceFlowId, '018f');
    expect(request.limit, 50);
    expect(request.cursor, 'c1');
    expect(request.includePassthrough, isTrue);
  });

  group('HUM-205: nothing of a rule is lost on the way', () {
    /// Die Feldnamen einer Proto-Nachricht, wie `protoc-gen-dart` sie nennt.
    Set<String> wireFields(GeneratedMessage message) => message
        .info_
        .fieldInfo
        .values
        .map((FieldInfo<Object?> f) => f.name)
        .toSet();

    test('rule_matcher_names_every_wire_field', () {
      // Voll besetzt, damit `toJson` jeden Schlüssel schreibt.
      const RuleMatcher matcher = RuleMatcher(
        host: 'api.example.com',
        methods: <Method>[Method.get],
        path: '/**',
        scheme: Scheme.https,
        port: 443,
        upgrade: Upgrade.none,
        pathPrefixes: <String>['/v1/'],
      );
      expect(matcher.toJson().keys.toSet(), wireFields(pb.RuleMatcher()));
    });

    test('rule_names_every_wire_field', () {
      final Rule rule = Rule(
        id: const RuleId('018f0000-0000-7000-8000-0000000000a1'),
        action: RuleAction.allow,
        matcher: const RuleMatcher(host: 'api.example.com'),
        createdFrom: const FlowId('018f0000-0000-7000-8000-000000000002'),
        note: 'n',
        createdAt: DateTime.utc(2026, 9, 23),
      );
      // Zwei Namen weichen ab, weil die Domäne Id-Typen trägt.
      const Map<String, String> renamed = <String, String>{
        'id': 'ruleId',
        'createdFrom': 'createdFromFlowId',
      };
      expect(
        rule.toJson().keys.map((String k) => renamed[k] ?? k).toSet(),
        wireFields(pb.Rule()),
      );
    });

    // Die Namensgleichheit oben schützt keine Zuweisung im Konverter. Dieser
    // Rundlauf tut es: jedes Feld trägt einen Wert, der nicht der Vorgabe
    // entspricht, also fällt jede fehlende Zuweisung in `toDomain` oder
    // `toProto` als Unterschied auf.
    pb.RuleMatcher fullMatcher() {
      final pb.RuleMatcher m = pb.RuleMatcher()
        ..host = '**.example.com'
        ..path = '/api/**'
        ..scheme = pb.Scheme.SCHEME_WSS
        ..port = 8443
        ..upgrade = pb.Upgrade.UPGRADE_WEBSOCKET;
      m.methods.addAll(<pb.Method>[
        pb.Method.METHOD_GET,
        pb.Method.METHOD_POST,
      ]);
      m.pathPrefixes.addAll(<String>['/v1/', '/v2/admin']);
      return m;
    }

    test('a fully populated matcher survives toDomain then toProto', () {
      final pb.RuleMatcher p = fullMatcher();
      expect(p.toDomain().toProto(), p);
    });

    test('a fully populated rule survives toDomain then toProto', () {
      final List<pb.RuleExpiry> expiries = <pb.RuleExpiry>[
        pb.RuleExpiry()..never = Empty(),
        pb.RuleExpiry()..session = Empty(),
        pb.RuleExpiry()
          ..at = Timestamp.fromDateTime(DateTime.utc(2099, 1, 2, 3, 4, 5)),
      ];
      for (final pb.RuleExpiry expiry in expiries) {
        final pb.Rule p = pb.Rule()
          ..ruleId = '018f0000-0000-7000-8000-0000000002a5'
          ..action = pb.RuleAction.RULE_ACTION_ALLOW
          ..matcher = fullMatcher()
          ..expires = expiry
          ..stream = true
          ..createdFromFlowId = '018f0000-0000-7000-8000-000000000002'
          ..bundled = true
          ..note = 'npm install'
          ..createdAt = Timestamp.fromDateTime(DateTime.utc(2026, 9, 23, 11))
          ..position = 3
          ..hitCount = Int64(14)
          ..allowPrivate = true
          ..disabled = true
          ..passthroughLlm = true;
        expect(p.toDomain().toProto(), p, reason: expiry.whichExpiry().name);
      }
    });

    test('path_prefixes_survive_list_then_make_permanent', () {
      // Wie `list` sie liefert: eine Regel mit Frist und zwei Präfixen.
      final pb.Rule listed = pb.Rule()
        ..ruleId = '018f0000-0000-7000-8000-0000000002a5'
        ..action = pb.RuleAction.RULE_ACTION_ALLOW
        ..matcher = (pb.RuleMatcher()..host = 'api.example.com')
        ..expires = (pb.RuleExpiry()
          ..at = Timestamp.fromDateTime(DateTime.utc(2099)))
        ..passthroughLlm = true;
      listed.matcher.pathPrefixes.addAll(<String>['/v1/', '/v2/admin']);

      final Rule rule = listed.toDomain();
      expect(rule.matcher.pathPrefixes, <String>['/v1/', '/v2/admin']);
      expect(rule.passthroughLlm, isTrue);

      // „Dauerhaft machen" bei einer Frist schickt `update` mit `never`.
      final pb.Rule sent = rule
          .copyWith(expires: const RuleExpiry.never())
          .toProto();
      expect(sent.matcher.pathPrefixes, <String>['/v1/', '/v2/admin']);
      expect(sent.passthroughLlm, isTrue);
    });

    test('a proposed rule in a fix keeps its path prefix', () {
      final pb.Rule proposed = pb.Rule()
        ..action = pb.RuleAction.RULE_ACTION_ALLOW
        ..matcher = (pb.RuleMatcher()..host = 'api.example.com');
      proposed.matcher.pathPrefixes.add('/v1/');
      final FixAction? fix = (pb.FixAction()..addRule = proposed).toDomain();
      expect((fix! as FixActionAddRule).rule.matcher.pathPrefixes, <String>[
        '/v1/',
      ]);
    });
  });

  // HUM-138: der Stand der verweigerten Versuche, aus der Momentaufnahme und
  // als eigenes Ereignis.
  test('refused sockets reach the domain with count, reason and time', () {
    final pb.SandboxEvent_Refusals wire = pb.SandboxEvent_Refusals(
      reporting: pb.RefusalReporting.REFUSAL_REPORTING_ON,
      entries: <pb.SandboxEvent_Refusal>[
        pb.SandboxEvent_Refusal(
          syscall: 'socket',
          family: 'AF_UNIX',
          socketType: 'SOCK_STREAM',
          reason: pb.RefusalReason.REFUSAL_REASON_FAMILY,
          count: Int64(3),
          lastAt: Timestamp(seconds: Int64(1_790_000_000)),
        ),
        pb.SandboxEvent_Refusal(
          family: 'AF_INET',
          socketType: 'SOCK_DGRAM',
          reason: pb.RefusalReason.REFUSAL_REASON_TYPE,
          count: Int64(2),
        ),
      ],
    );
    final SandboxStatus status = pb.SandboxEvent_Status(
      state: pb.SandboxState.SANDBOX_STATE_RUNNING,
      refusals: wire,
    ).toDomain();
    final SandboxRefusals? refusals = status.refusals;
    expect(refusals, isNotNull);
    expect(refusals!.reporting, SandboxRefusalReporting.on);
    expect(refusals.total, 5);
    expect(refusals.entries.first.family, 'AF_UNIX');
    expect(refusals.entries.first.reason, SandboxRefusalReason.family);
    expect(
      refusals.entries.first.lastAt!.toUtc(),
      DateTime.fromMillisecondsSinceEpoch(1_790_000_000_000, isUtc: true),
    );
    expect(refusals.entries.last.reason, SandboxRefusalReason.type);
    expect(refusals.entries.last.lastAt, isNull);

    // Without the field the snapshot says nothing, not "nothing refused".
    expect(
      pb.SandboxEvent_Status(state: pb.SandboxState.SANDBOX_STATE_RUNNING)
          .toDomain()
          .refusals,
      isNull,
    );
    expect(
      pb.SandboxEvent_Refusals(
        reporting: pb.RefusalReporting.REFUSAL_REPORTING_OFF,
        offReason: 'errno16',
      ).toDomain(),
      const SandboxRefusals(
        reporting: SandboxRefusalReporting.off,
        offReason: 'errno16',
      ),
    );
  });

  test('HUM-400: the server of the session arrives with name, source and '
      'refusal', () {
    final SandboxStatus project = pb.SandboxEvent_Status(
      llmServer: pb.LlmServerChoice(
        name: 'work',
        source: pb.LlmServerChoice_Source.SOURCE_PROJECT,
        detail: '/p/.humanitl/profile.toml',
      ),
    ).toDomain();
    expect(
      project.llmServer,
      const LlmServerChoice(
        name: 'work',
        source: LlmServerSource.project,
        detail: '/p/.humanitl/profile.toml',
      ),
    );
    expect(project.startRefusal, isNull);

    final SandboxStatus missing = pb.SandboxEvent_Status(
      llmServer: pb.LlmServerChoice(
        name: 'gone',
        source: pb.LlmServerChoice_Source.SOURCE_RUN,
        refusal: pb.Diagnostic(code: 'CONFIG_021', why: 'not saved'),
      ),
    ).toDomain();
    expect(missing.llmServer?.source, LlmServerSource.run);
    expect(missing.llmServer?.saved, isFalse);
    expect(missing.startRefusal?.code, 'CONFIG_021');

    expect(pb.SandboxEvent_Status().toDomain().llmServer, isNull);
    final SavedServers listed = pb.LlmServerList(
      servers: <pb.LlmServer>[
        pb.LlmServer(name: 'work', profiles: <String>['team', 'work']),
      ],
    ).toDomain();
    expect(listed.servers.single.profiles, <String>['team', 'work']);
  });

  test(
    'a change of the intercept pause arrives as its own event (HUM-407)',
    () {
      final DateTime since = DateTime.utc(2026, 11, 1, 9);
      final FlowEvent? paused = pb.FlowEvent(
        at: Timestamp.fromDateTime(since),
        intercept: pb.FlowEvent_InterceptChanged(
          status: pb.InterceptStatus(
            paused: true,
            pausedSince: Timestamp.fromDateTime(since),
          ),
        ),
      ).toDomain();
      expect(paused, isA<FlowEventInterceptChanged>());
      final InterceptStatus status =
          (paused! as FlowEventInterceptChanged).status;
      expect(status.paused, isTrue);
      expect(status.pausedSince!.toUtc(), since);
      expect(paused.flowId, isNull);

      final FlowEvent? resumed = pb.FlowEvent(
        intercept: pb.FlowEvent_InterceptChanged(
          status: pb.InterceptStatus(),
          resumed: pb.InterceptResumeReason.INTERCEPT_RESUME_REASON_REQUESTED,
        ),
      ).toDomain();
      expect(
        (resumed! as FlowEventInterceptChanged).status,
        InterceptStatus.on,
      );
    },
  );

  test('a request the pause let through keeps its source (HUM-407)', () {
    final Flow flow = pb.FlowSummary(
      flowId: '018f0004-0000-7000-8000-000000000407',
      decision: pb.DecisionKind.DECISION_KIND_ALLOW,
      decisionSource: pb.DecisionSource.DECISION_SOURCE_PAUSED,
    ).toDomain();
    expect(flow.decisionSource, DecisionSource.paused);
  });

  test('AgentDepot.capabilities carries every field and each sign-in form; '
      'without them the entry has none (GitHub #198)', () {
    AgentsStatus of(pb.AgentCapabilities? capabilities) =>
        (pb.AgentsStatus()
              ..agents.add(
                pb.AgentDepot(agent: 'sixth', displayName: 'Sixth Agent')
                  ..capabilities = capabilities ?? pb.AgentCapabilities(),
              ))
            .toDomain();
    final AgentCapabilities shown = of(
      pb.AgentCapabilities(
        loginFlow: pb.AgentLoginFlow.AGENT_LOGIN_FLOW_DEVICE_CODE,
        isolatedInstall: false,
        isolatedInstallRefused: 'no pin',
        ownInference: true,
        needsModelServer: true,
        fullscreenTui: true,
        docsUrl: 'https://example.test/docs',
        installHint: 'true',
      ),
    ).agents.single.capabilities!;
    expect(shown.loginFlow, AgentLoginFlow.deviceCode);
    expect(shown.isolatedInstall, isFalse);
    expect(shown.isolatedInstallRefused, 'no pin');
    expect(shown.ownInference, isTrue);
    expect(shown.needsModelServer, isTrue);
    expect(shown.fullscreenTui, isTrue);
    expect(shown.docsUrl, 'https://example.test/docs');
    expect(shown.installHint, 'true');
    for (final (pb.AgentLoginFlow wire, AgentLoginFlow flow)
        in <(pb.AgentLoginFlow, AgentLoginFlow)>[
          (
            pb.AgentLoginFlow.AGENT_LOGIN_FLOW_UNSPECIFIED,
            AgentLoginFlow.unknown,
          ),
          (pb.AgentLoginFlow.AGENT_LOGIN_FLOW_API_KEY, AgentLoginFlow.apiKey),
          (
            pb.AgentLoginFlow.AGENT_LOGIN_FLOW_PASTED_CODE,
            AgentLoginFlow.pastedCode,
          ),
          (
            pb.AgentLoginFlow.AGENT_LOGIN_FLOW_DEVICE_CODE,
            AgentLoginFlow.deviceCode,
          ),
          (
            pb.AgentLoginFlow.AGENT_LOGIN_FLOW_TERMINAL_PROMPT,
            AgentLoginFlow.terminalPrompt,
          ),
        ]) {
      expect(
        of(pb.AgentCapabilities(loginFlow: wire)).agents.single.loginFlow,
        flow,
        reason: wire.name,
      );
    }
    final AgentDepot old =
        (pb.AgentsStatus()..agents.add(pb.AgentDepot(agent: 'sixth')))
            .toDomain()
            .agents
            .single;
    expect(old.capabilities, isNull);
    expect(old.loginFlow, AgentLoginFlow.unknown);
  });

  test('AgentDepot carries where the key of a session comes from and the '
      'capability of an own key, never the key (GitHub #199)', () {
    AgentDepot of(String origin, String ref, {bool ownKey = true}) =>
        (pb.AgentsStatus()
              ..agents.add(
                pb.AgentDepot(
                  agent: 'sixth',
                  displayName: 'Sixth Agent',
                  keyOrigin: origin,
                  keyRef: ref,
                )..capabilities = pb.AgentCapabilities(ownKey: ownKey),
              ))
            .toDomain()
            .agents
            .single;
    final AgentDepot own = of('own', 'secret-service:humanitl/agent-sixth');
    expect(own.keyOrigin, AgentKeyOrigin.own);
    expect(own.keyRef, 'secret-service:humanitl/agent-sixth');
    expect(own.takesOwnKey, isTrue);
    expect(of('shared', 'file:llm').keyOrigin, AgentKeyOrigin.shared);
    expect(
      of('somewhere', '').keyOrigin,
      AgentKeyOrigin.none,
      reason: 'a word this build does not know claims no key',
    );
    expect(of('', '').keyOrigin, AgentKeyOrigin.none);
    expect(of('', '', ownKey: false).takesOwnKey, isFalse);
    final AgentDepot old =
        (pb.AgentsStatus()..agents.add(pb.AgentDepot(agent: 'sixth')))
            .toDomain()
            .agents
            .single;
    expect(old.keyOrigin, AgentKeyOrigin.none);
    expect(old.takesOwnKey, isFalse, reason: 'a daemon before 1.66');
  });

  test('AgentDepot carries the anchor of its install and the install path '
      '(GitHub #202)', () {
    AgentDepot of(pb.AgentInstallAnchor anchor, String path) =>
        (pb.AgentsStatus()
              ..agents.add(
                pb.AgentDepot(
                  agent: 'sixth',
                  installAnchor: anchor,
                  installPath: path,
                ),
              ))
            .toDomain()
            .agents
            .single;
    for (final (pb.AgentInstallAnchor wire, AgentInstallAnchor domain)
        in <(pb.AgentInstallAnchor, AgentInstallAnchor)>[
          (
            pb.AgentInstallAnchor.AGENT_INSTALL_ANCHOR_SIGNATURE,
            AgentInstallAnchor.signature,
          ),
          (
            pb.AgentInstallAnchor.AGENT_INSTALL_ANCHOR_CHECKSUMS,
            AgentInstallAnchor.checksums,
          ),
          (
            pb.AgentInstallAnchor.AGENT_INSTALL_ANCHOR_RELEASE_DIGEST,
            AgentInstallAnchor.releaseDigest,
          ),
          (
            pb.AgentInstallAnchor.AGENT_INSTALL_ANCHOR_VENDOR_SCRIPT,
            AgentInstallAnchor.vendorScript,
          ),
        ]) {
      expect(of(wire, 'verified').installAnchor, domain);
    }
    final AgentDepot vendor = of(
      pb.AgentInstallAnchor.AGENT_INSTALL_ANCHOR_VENDOR_SCRIPT,
      'vendor-script',
    );
    expect(vendor.installPath, 'vendor-script');
    expect(vendor.installAnchor.checked, isFalse);
    expect(AgentInstallAnchor.signature.checked, isTrue);
    final AgentDepot old =
        (pb.AgentsStatus()..agents.add(pb.AgentDepot(agent: 'sixth')))
            .toDomain()
            .agents
            .single;
    expect(old.installAnchor, AgentInstallAnchor.unknown);
    expect(old.installPath, isEmpty, reason: 'a daemon before 1.67');
  });

  test('AgentDepot carries the version check and the last automatic update, '
      'and checkVersions asks for them (GitHub #203)', () {
    expect(AgentsOp.checkVersions.toProto().status.checkVersions, isTrue);
    expect(AgentsOp.status.toProto().status.checkVersions, isFalse);
    expect(AgentsOp.checkVersions.checksVersions, isTrue);
    expect(AgentsOp.status.checksVersions, isFalse);
    final AgentDepot entry =
        (pb.AgentsStatus()
              ..agents.add(
                pb.AgentDepot(
                  agent: 'claude',
                  version: '2.1.0',
                  versionCheck: pb.AgentVersionCheck(
                    mode: 'notify',
                    available: true,
                    latest: '2.2.0',
                    newer: true,
                    checkedAt: '2026-12-13T08:00:00Z',
                  ),
                  autoUpdate: pb.AgentAutoUpdate(
                    state: 'failed',
                    version: '2.2.0',
                    previous: '2.1.0',
                    at: '2026-12-13T08:01:12Z',
                    diagnostics: <pb.Diagnostic>[
                      pb.Diagnostic(code: 'AGENT_011', why: 'exit status 22'),
                    ],
                  ),
                ),
              ))
            .toDomain()
            .agents
            .single;
    expect(entry.versionCheck!.mode, 'notify');
    expect(entry.newerVersion, '2.2.0');
    expect(entry.versionCheck!.checkedAtTime, isNotNull);
    expect(entry.autoUpdate!.done, isFalse);
    expect(entry.autoUpdate!.previous, '2.1.0');
    expect(entry.autoUpdate!.diagnostics.single.code, 'AGENT_011');
    final AgentDepot old =
        (pb.AgentsStatus()..agents.add(pb.AgentDepot(agent: 'sixth')))
            .toDomain()
            .agents
            .single;
    expect(old.versionCheck, isNull, reason: 'a daemon before 1.68');
    expect(old.autoUpdate, isNull);
    expect(old.newerVersion, isEmpty);
  });

  test('AgentDepot carries a stored subscription sign-in and the capability '
      'says the sign-in is a token (GitHub #191)', () {
    final AgentDepot entry =
        (pb.AgentsStatus()
              ..agents.add(
                pb.AgentDepot(
                  agent: 'claude',
                  capabilities: pb.AgentCapabilities(tokenSignIn: true),
                  signIn: pb.AgentSignIn(
                    kind: 'subscription',
                    storedOn: '2026-12-13',
                    validUntil: '2027-12-13',
                    expiring: true,
                    used: false,
                    usedInstead: 'llm.endpoint',
                  ),
                ),
              ))
            .toDomain()
            .agents
            .single;
    final AgentSignIn signIn = entry.signIn!;
    expect(signIn.subscription, isTrue);
    expect(signIn.storedOn, '2026-12-13');
    expect(signIn.validUntil, '2027-12-13');
    expect(signIn.expiring, isTrue);
    expect(signIn.expired, isFalse);
    expect(signIn.used, isFalse);
    expect(signIn.usedInstead, 'llm.endpoint');
    expect(entry.capabilities!.tokenSignIn, isTrue);
    final AgentDepot old =
        (pb.AgentsStatus()..agents.add(pb.AgentDepot(agent: 'sixth')))
            .toDomain()
            .agents
            .single;
    expect(old.signIn, isNull, reason: 'a daemon before 1.69');
  });

  test('a file of a configuration run says why it was not searched', () {
    AgentConfigChange of(pb.AgentConfigChange change) =>
        (pb.AgentsStatus()
              ..agents.add(
                pb.AgentDepot(
                  agent: 'codex',
                  configFiles: <pb.AgentConfigChange>[change],
                ),
              ))
            .toDomain()
            .agents
            .single
            .configFiles
            .single;
    expect(
      of(pb.AgentConfigChange(path: 'a.md', unchecked: 'unknown_format'))
          .unchecked,
      'unknown_format',
    );
    expect(of(pb.AgentConfigChange(path: 'a.json')).unchecked, isEmpty);
    expect(
      of(pb.AgentConfigChange(commandKeysOmitted: 3)).commandKeysOmitted,
      3,
    );
  });

  test('an acceptance carries the identifier of the changes shown', () {
    final AgentMaintenance run = pb.AgentMaintenance(
      state: 'confirm',
      configProposal: 'abc',
      configDir: '/made/up',
      configChangesOmitted: pb.AgentConfigOmitted(
        files: 4,
        commandFiles: 1,
        commandKeys: 3,
        unchecked: 2,
      ),
    ).toDomain();
    expect(run.configProposal, 'abc');
    expect(run.configDir, '/made/up');
    final AgentConfigOmitted omitted = run.configChangesOmitted;
    expect(
      <int>[
        omitted.files,
        omitted.commandFiles,
        omitted.commandKeys,
        omitted.unchecked,
      ],
      <int>[4, 1, 3, 2],
    );
    final pb.AgentsRequest request = AgentsOp.configAccept(
      'claude',
      run.configProposal,
    ).toProto();
    expect(request.configAccept.agent, 'claude');
    expect(request.configAccept.configProposal, 'abc');
  });

  // GitHub #312: the length of a hidden value travels beside it and never goes
  // back with an edit.
  test('a header carries the length of what is hidden in it, one way', () {
    final Header header =
        (pb.Header()
              ..name = 'x-csrf-token'
              ..value = utf8.encode('••••')
              ..hiddenLength = Int64(90000)
              ..hiddenUnusual = true)
            .toDomain();
    expect(header.hiddenLength, 90000);
    expect(header.hiddenUnusual, isTrue);
    expect(header.text, '••••');

    final pb.EditedRequest sent = EditedRequest(
      method: Method.post,
      url: 'https://api.github.com/repos',
      headers: <Header>[header],
      body: const <int>[],
    ).toProto();
    expect(sent.headers.single.hasHiddenLength(), isFalse);
    expect(sent.headers.single.hasHiddenUnusual(), isFalse);
  });
}
