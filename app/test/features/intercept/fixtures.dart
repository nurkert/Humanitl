// Bausteine der Intercept-Tests: Flows, Details, Ereignisse und ein
// DaemonClient, dessen Stream der Test selbst füttert.

import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show listEquals;
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/daemon_client.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/features/intercept/providers/flows.dart';

// Die stehende Uhr liegt seit HUM-148 im geteilten Gerüst, weil auch die
// Sandbox-Tests sie brauchen; der Export hält jeden Aufrufer hier am Ort.
export '../../harness/fixed_now.dart';

/// Die Session, zu der jeder Test-Flow gehört.
const SessionId testSession = SessionId('018f0001-0000-7000-8000-000000000001');

/// Der Startzeitpunkt aller Tests; feste Uhr statt `DateTime.now()`.
final DateTime testStart = DateTime.utc(2026, 9, 3, 12);

/// Die Id des n-ten Test-Flows.
FlowId testFlowId(int n) =>
    FlowId('018f0020-0000-7000-8000-${n.toString().padLeft(12, '0')}');

/// Ein angehaltener Flow mit Frist [deadline].
///
/// [apex] ist die registrierbare Domain, die der Daemon zu [host] nennt
/// (`FlowSummary.apex`, HUM-091). Die Vorgabe ist leer, also „der Daemon weiß
/// es nicht": Wer die Gruppierung oder das Regel-Ziel „Domäne" prüft, schreibt
/// den Wert hin, statt ihn aus [host] ableiten zu lassen — eine Ableitung hier
/// wäre eine zweite Public Suffix List neben der des Daemons.
Flow heldFlow({
  required int n,
  required DateTime deadline,
  DateTime? receivedAt,
  Method method = Method.get,
  String host = 'api.github.com',
  String apex = '',
  String path = '/graphql',
  int requestSize = 0,
}) {
  final DateTime at = receivedAt ?? testStart;
  return Flow(
    id: testFlowId(n),
    sessionId: testSession,
    receivedAt: at,
    method: method,
    scheme: Scheme.https,
    authority: Authority(host: host, port: 443),
    apex: apex,
    path: path,
    state: FlowState.held,
    requestSize: requestSize,
    deadline: deadline,
    heldAt: at,
  );
}

/// Ein Fund, wie ihn der Daemon meldet: `kind` trägt Art und Parameter.
Finding testFinding({
  String kind = 'api_key:github',
  FindingLocation location = FindingLocation.body,
  String headerName = '',
  bool resolved = false,
}) => Finding(
  kind: kind,
  location: location,
  headerName: headerName,
  spanStart: 0,
  spanEnd: 8,
  tier: FindingTier.checksum,
  resolved: resolved,
);

/// Das Detail zu [flow], mit [headers] und [bodyPreview].
///
/// [apex] ist die registrierbare Domain, die der Katalog des Daemons kennt;
/// die Oberfläche rät sie nie (CONVENTIONS 4.13). [findings] sind die Funde,
/// die der Detektor gemeldet hat.
FlowDetail detailFor(
  Flow flow, {
  List<Header>? headers,
  String bodyPreview = '',
  String contentType = '',
  String apex = '',
  List<Finding> findings = const <Finding>[],
}) => FlowDetail(
  summary: flow,
  findings: findings,
  domain: apex.isEmpty ? null : DomainInfo(apex: apex),
  request: HttpRequest(
    method: flow.method,
    scheme: flow.scheme,
    authority: flow.authority,
    pathAndQuery: flow.path,
    // Ohne Angabe nur `Host`, wie jede HTTP/1.1-Anfrage: Eine Anfrage ganz
    // ohne Kopfzeilen gilt der Oberfläche als nicht lesbar (HUM-058).
    headers: headers ?? <Header>[header('host', flow.authority.host)],
    body: BodyRef(
      sha256: List<int>.filled(32, 7),
      size: utf8.encode(bodyPreview).length,
      contentType: contentType,
    ),
    version: 'HTTP/1.1',
  ),
  bodyPreview: bodyPreview,
);

/// Ein Header mit Klartextwert.
Header header(String name, String value) =>
    Header(name: name, value: value.codeUnits);

/// Ein [DaemonClient], dessen Ereignisstrom der Test steuert.
///
/// Jeder `subscribe`-Aufruf legt einen neuen Controller an; [emit] schickt in
/// den jüngsten, [breakStream] lässt ihn scheitern. So sind Reconnect und
/// Resync ohne echte Zeit prüfbar.
class TestDaemonClient implements DaemonClient {
  @override
  Future<SettingsCatalog> getSettingsCatalog({String language = ''}) async =>
      SettingsCatalog.empty;

  /// Jeder bisher ausgegebene Strom, ältester zuerst.
  final List<StreamController<FlowEvent>> streams =
      <StreamController<FlowEvent>>[];

  /// Die Details, die `getFlow` beantwortet.
  final Map<FlowId, FlowDetail> details = <FlowId, FlowDetail>{};

  /// Jede angenommene Entscheidung, älteste zuerst.
  final List<(FlowId, Decision)> decisions = <(FlowId, Decision)>[];

  /// Jede Regel, die `decide` anlegen sollte, älteste zuerst.
  final List<Rule> remembered = <Rule>[];

  /// Jede Regel-Id, die `removeRule` löschen sollte.
  final List<RuleId> removed = <RuleId>[];

  /// Wie oft `listFlows` aufgerufen wurde.
  int listFlowsCalls = 0;

  /// Was `listFlows` beantwortet.
  FlowPage page = const FlowPage();

  /// Was `decide` wirft, wenn gesetzt.
  Diagnostic? decideFailure;

  /// Der jüngste Strom.
  StreamController<FlowEvent> get current => streams.last;

  /// Schickt [event] in den jüngsten Strom.
  void emit(FlowEvent event) => current.add(event);

  /// Lässt den jüngsten Strom scheitern, wie ein beendeter Daemon.
  void breakStream() =>
      current.addError(StateError('daemon gone'), StackTrace.empty);

  @override
  Future<DaemonInfo> getInfo() async => const DaemonInfo(
    daemonVersion: '0.0.0-test',
    protoMajor: 1,
    protoMinor: 0,
    sessionId: '018f0001-0000-7000-8000-000000000001',
  );

  @override
  Stream<FlowEvent> subscribe({
    FlowId? since,
    bool includePassthrough = false,
  }) {
    final StreamController<FlowEvent> controller =
        StreamController<FlowEvent>();
    streams.add(controller);
    return controller.stream;
  }

  @override
  Future<Rule?> decide(FlowId id, Decision decision, {Rule? remember}) async {
    final Diagnostic? failure = decideFailure;
    if (failure != null) {
      throw DaemonException(failure);
    }
    decisions.add((id, decision));
    if (remember == null) {
      return null;
    }
    final Rule created = remember.copyWith(
      id: RuleId(
        '018f0030-0000-7000-8000-${remembered.length.toString().padLeft(12, '0')}',
      ),
    );
    remembered.add(created);
    return created;
  }

  @override
  Future<void> removeRule(RuleId id) async {
    removed.add(id);
  }

  @override
  Future<FlowPage> listFlows(
    FlowFilter filter, {
    int limit = 200,
    String? cursor,
  }) async {
    listFlowsCalls++;
    return page;
  }

  @override
  Future<FlowDetail> getFlow(FlowId id) async {
    final FlowDetail? detail = details[id];
    if (detail == null) {
      throw DaemonException(
        const Diagnostic(
          code: DiagnosticCodes.flowNotHeld,
          severity: Severity.warning,
          why: 'unknown flow',
        ),
      );
    }
    return detail;
  }

  @override
  Stream<Uint8List> getBody(BodyRef ref) =>
      getBodyChunks(ref).map((BodyChunk chunk) => chunk.data);

  @override
  Stream<BodyChunk> getBodyChunks(BodyRef ref) {
    // Der Doppelgänger liefert den Rumpf, den `detailFor` angekündigt hat.
    // Ohne ihn kämen null Bytes zu einem Verweis, der mehr nennt, und jede
    // Rumpf-Ansicht sagte zu Recht "es kam weniger an als angekündigt" -- eine
    // Aussage über den Test, nicht über das Programm (HUM-030).
    //
    // Verglichen wird die Prüfsumme, nicht der ganze Verweis: Seit HUM-119
    // fragt die Ansicht mit `decoded = true`, und ein Vergleich auf Gleichheit
    // fände dann nichts mehr.
    for (final FlowDetail detail in details.values) {
      final BodyRef? body = detail.request?.body;
      if (body != null &&
          listEquals(body.sha256, ref.sha256) &&
          detail.bodyPreview.isNotEmpty) {
        return Stream<BodyChunk>.value(
          BodyChunk(
            data: Uint8List.fromList(utf8.encode(detail.bodyPreview)),
            last: true,
          ),
        );
      }
    }
    return const Stream<BodyChunk>.empty();
  }

  // Der Regel-Teil des Ports (HUM-033). Diese Tests fahren ihn nicht; die
  // Antworten sind der leere Regelsatz, damit nichts behauptet wird, was
  // dieser Doppelgänger nicht weiß.

  @override
  Future<RuleSet> listRules() async => RuleSet.empty;

  @override
  Future<RuleSet> addRule(Rule rule) async {
    remembered.add(rule);
    return RuleSet(rules: <Rule>[rule]);
  }

  @override
  Future<RuleSet> updateRule(Rule rule) async => RuleSet(rules: <Rule>[rule]);

  @override
  Future<RuleSet> reorderRules(List<RuleId> order) async => RuleSet.empty;

  @override
  Future<RuleSet> makeRulePermanent(RuleId id) async => RuleSet.empty;

  @override
  Future<RuleSet> reloadRules() async => RuleSet.empty;

  @override
  Future<DryRun> dryRunRule(Rule rule, {int limit = dryRunScanDefault}) async =>
      DryRun.empty;

  // Der Schalter mitgelieferter Regeln (HUM-105) gehört dem Rules-Screen; der
  // Intercept-Screen fährt ihn nicht.
  @override
  Future<RuleSet> setRuleDisabled(RuleId id, {required bool disabled}) async =>
      RuleSet.empty;

  // Der Sandbox-Teil des Ports (HUM-040). Diese Tests fahren ihn nicht; der
  // Sandbox-Bildschirm hat sein eigenes Gerüst mit dem FakeDaemonClient.
  //
  // Die Momentaufnahme nennt trotzdem einen Projektordner, weil ein echter
  // Daemon das immer tut. Ohne ihn wäre der Zustand dieses Clients „niemand
  // hat einen Ordner gewählt", und das ist ein blockierender Befund der
  // Setup-Zeile (HUM-044): Die Shell öffnete dann die Checkliste, und diese
  // Tests prüfen die Warteschlange.
  @override
  Stream<SandboxUpdate> sandboxStatus() => Stream<SandboxUpdate>.value(
    const SandboxUpdate.status(SandboxStatus(workDirHost: '/home/u/project')),
  );

  @override
  Stream<SandboxUpdate> planSandbox({
    String? profile,
    WorkMode? workMode,
    String? backend,
  }) => const Stream<SandboxUpdate>.empty();

  @override
  Stream<SandboxUpdate> startSandbox({
    String? profile,
    WorkMode? workMode,
    SandboxMode? sandboxMode,
    String? backend,
    String? workDir,
    String? projectId,
  }) => const Stream<SandboxUpdate>.empty();

  // Die Wegwerf-Sandbox (HUM-351): Dieser Client nennt die Fähigkeit nicht,
  // also fragt niemand.
  @override
  Stream<SandboxUpdate> sandboxChanges() => const Stream<SandboxUpdate>.empty();

  @override
  Stream<SandboxUpdate> applyChanges({
    required String sandboxId,
    required List<String> ids,
    required List<String> overwriteIds,
  }) => const Stream<SandboxUpdate>.empty();

  @override
  Stream<SandboxUpdate> discardChanges({required String sandboxId}) =>
      const Stream<SandboxUpdate>.empty();

  @override
  Stream<SandboxUpdate> stopSandbox() => const Stream<SandboxUpdate>.empty();

  @override
  Stream<SandboxUpdate> checkIsolation() => const Stream<SandboxUpdate>.empty();

  @override
  Stream<TerminalFrame> terminal(Stream<TerminalCommand> input) =>
      const Stream<TerminalFrame>.empty();

  // Kein Daemon, also keine Sitzung, in der eine weitere Shell laufen könnte
  // (HUM-314).
  @override
  Future<ShellStarted> exec({
    String sandboxId = '',
    List<String> command = const <String>[],
    int cols = 0,
    int rows = 0,
  }) async => throw const DaemonException(
    Diagnostic(
      code: DiagnosticCodes.capabilityUnavailable,
      severity: Severity.error,
      why: 'this test client runs no session',
    ),
  );

  // Updates gehören der Statusleiste (HUM-382); dieser Client hat keine.
  @override
  Future<UpdateStatus> checkUpdate({
    bool force = false,
    String appimage = '',
  }) async => const UpdateStatus();

  @override
  Stream<UpdateEvent> applyUpdate(String version, {String appimage = ''}) =>
      const Stream<UpdateEvent>.empty();

  // Die Pause des Abfangens gehört der Kopfleiste (HUM-407); dieser Client
  // fängt immer ab.
  @override
  Future<InterceptStatus> intercept(InterceptOp op) async => InterceptStatus.on;

  // Die Liste der Backends gehört den Einstellungen (HUM-432, HUM-440); eine
  // leere Liste behauptet hier nichts.
  @override
  Future<SandboxBackendList> sandboxBackends({String? backend}) async =>
      const SandboxBackendList();

  // Den ersten Lauf kennt dieser Client nicht, wie ein Hintergrunddienst vor
  // Vertrag 1.70 (GitHub #231).
  @override
  Future<OnboardingStatus?> onboarding(OnboardingOp op) async => null;

  // Der Entscheidungs-Proxy gehört den Einstellungen (HUM-511); dieser
  // Client geht direkt hinaus.
  @override
  Future<EgressStatus> egress(EgressOp op, {String credentials = ''}) async =>
      EgressStatus.none;

  // Das Agent-Depot gehört den Einstellungen (HUM-521); dieser Client kennt
  // keinen Agenten.
  @override
  Future<AgentsStatus> agents(AgentsOp op) async => AgentsStatus.none;

  // Das Ziehen eines Abbilds gehört dem Sandbox-Bildschirm (HUM-439); dieser
  // Client zieht nichts und sagt das.
  @override
  Future<PulledImage> pullImage({
    String reference = '',
    String pullId = '',
    String? backend,
  }) async => throw const DaemonException(
    Diagnostic(
      code: 'SANDBOX_034',
      severity: Severity.blocking,
      why: 'the test client has no images',
    ),
  );

  // Ohne Ziehen läuft nie eines, das ein Abbruch treffen könnte (HUM-457).
  @override
  Future<ImagePullCancelAnswer> cancelImagePull(String pullId) async =>
      ImagePullCancelAnswer.notRunning;

  // Kein Agent dieses Clients schickt Inferenz hinaus (HUM-516).
  @override
  Future<void> acknowledgeCloudInference(String agent, String provider) async {}

  // Das Register (HUM-537) gehört dem Startfenster; dieser Client kennt kein
  // Projekt, und aufräumen lässt sich bei ihm nichts.
  @override
  Future<List<ProjectEntry>> listProjects() async => const <ProjectEntry>[];

  @override
  Future<CleanupPlan> projectsCleanupPlan(CleanupSelection selection) async =>
      CleanupPlan(
        items: const <CleanupItem>[],
        digest: '',
        notDeleted: '',
        selection: selection,
      );

  @override
  Future<CleanupResult> projectsCleanup(
    CleanupSelection selection,
    String digest,
  ) async => const CleanupResult(deleted: 0, failed: 0, bytesFreed: 0);

  // Der Erststart-Bildschirm (HUM-538) gehört ebenso dem Startfenster.
  @override
  Future<StartProposal> projectsProposal({
    String? path,
    String? projectId,
    List<ChoiceValue> values = const <ChoiceValue>[],
  }) async => StartProposal(
    path: path ?? '',
    displayName: '',
    fields: const <ProposalField>[],
  );

  @override
  Future<ProjectEntry> projectsSaveChoice({
    String? projectId,
    String? path,
    required List<ChoiceValue> values,
  }) async => ProjectEntry(
    projectId: projectId ?? '',
    path: path ?? '',
    displayName: '',
  );

  // Der Doctor und die Endpunkt-Probe (HUM-075, HUM-044) gehören dem
  // Setup-Bildschirm. Der leere Bericht ist hier die ehrliche Antwort: nicht
  // elf grüne Zeilen, sondern gar keine, denn dieser Client hat nichts
  // gemessen (CONVENTIONS 4.13).
  @override
  Future<DoctorReport> doctor() async => DoctorReport.empty;

  @override
  Future<LlmProbe> probeLlm(
    String endpoint, {
    Duration? timeout,
    String? apiKey,
    bool useStoredKey = false,
    String? server,
  }) async => LlmProbe(endpoint: endpoint);

  // Der Schreibweg des Fixes (HUM-151) gehört der Karte, nicht der
  // Warteschlange. Dieser Client schreibt nichts und behauptet nichts.
  @override
  Future<void> setConfig(
    String key,
    String value, {
    String? expectedServer,
  }) async {}

  // Das Einstellungsformular (HUM-069, HUM-140) gehört nicht zur
  // Warteschlange: Die Vorgaben genügen, und ein Schlüssel ist nicht gesetzt.
  @override
  Future<ConfigValues> getConfig() async => ConfigValues.empty;

  @override
  Future<LlmKeyStatus> llmKeyStatus({String? server}) async =>
      LlmKeyStatus.unset;

  @override
  Future<LlmKeyStatus> setLlmKey(String key, {String? server}) async =>
      LlmKeyStatus.unset;

  @override
  Future<LlmKeyStatus> clearLlmKey({String? server}) async =>
      LlmKeyStatus.unset;

  @override
  Future<LlmKeyStatus> setAgentKey(String agent, String key) async =>
      LlmKeyStatus.unset;

  @override
  Future<LlmKeyStatus> clearAgentKey(String agent) async => LlmKeyStatus.unset;

  // Die gespeicherten Modellserver (HUM-289) gehören nicht zur
  // Warteschlange: keiner gespeichert, und nichts ändert sich.
  @override
  Future<SavedServers> listLlmServers() async => SavedServers.none;

  @override
  Future<SavedServers> addLlmServer({
    required String name,
    required String endpoint,
    List<String> models = const <String>[],
    bool activate = false,
  }) async => SavedServers.none;

  @override
  Future<SavedServers> renameLlmServer(String name, String newName) async =>
      SavedServers.none;

  @override
  Future<SavedServers> removeLlmServer(
    String name, {
    bool deleteKey = false,
    String? replacement,
  }) async => SavedServers.none;

  @override
  Future<SavedServers> activateLlmServer(String name) async =>
      SavedServers.none;

  @override
  Future<SavedServers> editLlmServer(
    String name, {
    String? endpoint,
    List<String>? models,
    bool? local,
  }) async => SavedServers.none;

  @override
  Future<SavedServers> assignLlmServer({
    required String server,
    String? profile,
    String? projectDir,
  }) async => SavedServers.none;

  @override
  Future<SavedServers> confirmProjectServer(
    String projectDir,
    String server,
  ) async => SavedServers.none;

  @override
  Stream<LlmServer> discoverLlm({
    String? subnet,
    List<int> ports = const <int>[],
  }) => const Stream<LlmServer>.empty();

  // Die vier Audit-Aufrufe (HUM-051) gehören dem Audit-Bildschirm. Dieser
  // Client steht unter der Warteschlange und hat keine Kette. Er lehnt ab wie
  // der Rust-Fake (`IPC_006`), statt eine heile, leere Kette zu behaupten, die
  // es hier nicht gibt (`backlog/CONVENTIONS.md` 4.13).
  static const Diagnostic _noAuditLog = Diagnostic(
    code: DiagnosticCodes.capabilityUnavailable,
    severity: Severity.error,
    why: 'the test client keeps no audit log',
  );

  @override
  Future<AuditHead> auditHead() async =>
      throw const DaemonException(_noAuditLog);

  @override
  Future<AuditReport> auditVerify() async =>
      throw const DaemonException(_noAuditLog);

  @override
  Future<AuditPage> auditQuery(
    AuditFilter filter, {
    int limit = auditPageSize,
    String? cursor,
  }) async => throw const DaemonException(_noAuditLog);

  @override
  Future<AuditExport> auditExport({
    required AuditExportFormat format,
    required String outPath,
    DateTime? from,
    DateTime? to,
  }) async => throw const DaemonException(_noAuditLog);

  // Dieser Client nennt `sessions.status` nicht; die App fragt ihn nie
  // (#148).
  @override
  Stream<SessionsEvent> sessions({
    List<String> sessionIds = const <String>[],
    bool follow = true,
  }) => const Stream<SessionsEvent>.empty();

  @override
  Future<void> close() async {
    for (final StreamController<FlowEvent> controller in streams) {
      if (!controller.isClosed) {
        await controller.close();
      }
    }
  }
}

/// Eine Queue mit festem Inhalt, ohne Ereignisstrom.
class FixedFlows extends Flows {
  /// Zeigt [_flows].
  FixedFlows(this._flows);

  final Map<FlowId, Flow> _flows;

  @override
  Map<FlowId, Flow> build() => _flows;
}

/// Wartet, bis Mikrotasks und Stromereignisse durch sind.
Future<void> settle() async {
  for (int i = 0; i < 8; i++) {
    await Future<void>.delayed(Duration.zero);
  }
}

/// Ein Skript für den [FakeDaemonClient]: jedes Detail wird empfangen und
/// sofort angehalten, im Abstand [spacing], mit dem Budget [budget].
List<ScriptedEvent> holdScript(
  List<FlowDetail> details, {
  Duration budget = const Duration(minutes: 5),
  Duration spacing = const Duration(milliseconds: 10),
}) {
  final List<ScriptedEvent> script = <ScriptedEvent>[];
  for (int i = 0; i < details.length; i++) {
    final FlowDetail detail = details[i];
    final Duration at = spacing * i;
    script
      ..add(
        ScriptedEvent(at, (FakeSessionState state, DateTime now) {
          state.details[detail.summary.id] = detail;
          return FlowEvent.received(
            at: now,
            flow: detail.summary.copyWith(
              state: FlowState.received,
              deadline: null,
              heldAt: null,
              receivedAt: now,
            ),
          );
        }),
      )
      ..add(
        ScriptedEvent(
          at + const Duration(milliseconds: 1),
          (FakeSessionState state, DateTime now) => FlowEvent.held(
            at: now,
            flowId: detail.summary.id,
            deadline: now.add(budget),
          ),
        ),
      );
  }
  return script;
}

/// Hängt an [script] einen Ablauf für den Flow mit [id] nach [after].
ScriptedEvent timeoutAfter(FlowId id, Duration after) => ScriptedEvent(
  after,
  (FakeSessionState state, DateTime now) =>
      FlowEvent.timedOut(at: now, flowId: id),
);

/// Der Satz, den der Daemon für `LLM_005` schreibt, Zeichen für Zeichen
/// (HUM-354).
///
/// Gegenstück ist `llm_warning_sentence` in
/// `daemon/crates/proxy/src/pipeline.rs`; dessen Test
/// `the_llm_warning_sentence_is_pinned` hält denselben Text fest. Wer den
/// einen ändert, ändert den anderen mit, sonst prüfen die Tests der
/// Oberfläche eine Form, die der Daemon nicht schreibt.
String llm005Why(String host, int fresh, int total) =>
    'this request to your language model at $host carries potential '
    'secret(s) or personal data: $fresh new, $total in total. Findings '
    'already warned about in this session repeat only after 15 minutes; every '
    'finding stays recorded with its request. It was sent because the LLM '
    'endpoint is a declared trust boundary: traffic to it is logged, it never '
    'waits for a decision.';
