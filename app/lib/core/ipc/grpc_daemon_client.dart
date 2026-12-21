/// The gRPC adapter of [DaemonClient]: one Unix socket, one token, every call
/// translated into domain types and every failure into a [Diagnostic].
///
/// The socket needs `port: 0` on the channel; without it grpc-dart tries TCP
/// (HUM-019 Fallstricke). The token is read from the file next to the socket
/// on every call: the daemon writes a fresh one each start, and a cached token
/// would turn every restart into an `IPC_001`.
library;

import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:grpc/grpc.dart';
import 'package:protobuf/protobuf.dart' show InvalidProtocolBufferException;
import 'package:protobuf/well_known_types/google/protobuf/empty.pb.dart';
import 'package:protobuf/well_known_types/google/protobuf/timestamp.pb.dart'
    as wkt;

import '../domain/domain.dart';
import 'client_diagnostics.dart';
import 'convert.dart';
import 'daemon_client.dart';
import 'daemon_paths.dart';
import 'generated/humanitl/v1/humanitl.pbgrpc.dart' as pb;
// `Rule` and its parts live in their own wire file, and `humanitl.pb.dart`
// imports it without re-exporting it. Same prefix, one vocabulary.
import 'generated/humanitl/v1/rules.pb.dart' as pb;
import 'private_path.dart';
import 'proto_version.dart';

/// The trailer in which tonic ships a `Diagnostic` with a failed call.
const String statusDetailsTrailer = 'grpc-status-details-bin';

/// [DaemonClient] over the daemon's Unix socket.
class GrpcDaemonClient implements DaemonClient {
  /// Creates a client for the socket at [socketPath] with the token file at
  /// [tokenPath]. [channel] is injectable for tests; [fake] and [socketFlag]
  /// only shape the fix proposal of a `DAEMON_001`. [uid] is the account
  /// the runtime directory and token must belong to, by default this
  /// process's real user id; tests pass another one to stand in for a
  /// foreign owner.
  GrpcDaemonClient({
    required this.socketPath,
    required this.tokenPath,
    ClientChannel? channel,
    this.callTimeout = const Duration(seconds: 5),
    this.wakeTimeout = defaultWakeTimeout,
    this.fake = false,
    this.socketFlag = false,
    this.runtimeFallback = false,
    int? uid,
  }) : _uid = uid ?? DaemonPaths.currentUid(),
       _channel =
           channel ??
           ClientChannel(
             InternetAddress(socketPath, type: InternetAddressType.unix),
             port: 0,
             options: const ChannelOptions(
               credentials: ChannelCredentials.insecure(),
             ),
           );

  /// Path of the daemon socket.
  final String socketPath;

  /// Path of the token file.
  final String tokenPath;

  final int _uid;

  /// True when the runtime directory is the fallback below the temporary
  /// directory ([DaemonPaths.fallbackUsed]); only then does an untrusted
  /// directory propose one of the user's own (HUM-212).
  final bool runtimeFallback;

  /// Deadline of a unary call. Streams have none.
  final Duration callTimeout;

  /// Wie lange der Client auf das Token wartet, nachdem er den Socket zum
  /// Wecken des Daemons geöffnet hat (HUM-164).
  final Duration wakeTimeout;

  /// Der Vorgabewert von [wakeTimeout], derselbe wie
  /// `humanitl_ipc::client::WAKE_TIMEOUT`: Beim ersten Start legt der Daemon
  /// noch seine CA an, und auf einem ausgelasteten Rechner dauert das mehr
  /// als einen Augenblick. Ohne Frist hinge die Anwendung an einem Socket,
  /// hinter dem kein Daemon mehr startet.
  static const Duration defaultWakeTimeout = Duration(seconds: 10);

  /// Deadline of `ProbeLlm`.
  ///
  /// Longer than [callTimeout] because the probe waits for a machine on the
  /// network: the daemon clamps its own timeout at thirty seconds
  /// (`MAX_TIMEOUT_MS`), and this deadline lies above it so that it only
  /// bites when the daemon itself stops answering. `humanitl doctor` uses the
  /// same number for the same reason (`cmd/doctor.rs::PROBE_TIMEOUT`).
  static const Duration probeCallTimeout = Duration(seconds: 35);

  /// True when the app expects `humanitld --fake` on the socket.
  final bool fake;

  /// True when the socket was chosen with `--socket`.
  final bool socketFlag;

  final ClientChannel _channel;
  late final pb.HumanitlClient _stub = pb.HumanitlClient(_channel);

  @override
  Future<DaemonInfo> getInfo() async {
    final pb.Info info = await _unary(
      (CallOptions options) => _stub.getInfo(Empty(), options: options),
    );
    return info.toDomain();
  }

  @override
  Stream<FlowEvent> subscribe({
    FlowId? since,
    bool includePassthrough = false,
  }) async* {
    final CallOptions options = await _options(timeout: null);
    final pb.SubscribeRequest request = pb.SubscribeRequest()
      ..sinceFlowId = since?.value ?? ''
      ..includePassthrough = includePassthrough
      // Dieser Client ist die Desktop-App, und `flowEventsProvider` ist sein
      // einziges Abonnement: Nur so erreicht ihn `humanitl app` (HUM-539).
      ..desktopApp = true;
    try {
      await for (final pb.FlowEvent event in _stub.subscribe(
        request,
        options: options,
      )) {
        final FlowEvent? domain = event.toDomain();
        if (domain != null) {
          yield domain;
        }
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  @override
  Future<Rule?> decide(FlowId id, Decision decision, {Rule? remember}) async {
    final pb.DecideResponse response = await _unary(
      (CallOptions options) => _stub.decide(
        decision.toProto(id, remember: remember),
        options: options,
      ),
    );
    for (final pb.DecideResult result in response.results) {
      if (!result.applied && result.hasDiagnostic()) {
        throw DaemonException(result.diagnostic.toDomain());
      }
    }
    return response.hasCreatedRule() ? response.createdRule.toDomain() : null;
  }

  @override
  Future<void> removeRule(RuleId id) async {
    final pb.RulesResponse response = await _unary(
      (CallOptions options) =>
          _stub.rules(pb.RulesRequest()..remove = id.value, options: options),
    );
    if (response.hasDiagnostic()) {
      throw DaemonException(response.diagnostic.toDomain());
    }
  }

  @override
  Future<RuleSet> listRules() => _rules(pb.RulesRequest()..list = Empty());

  @override
  Future<RuleSet> addRule(Rule rule) =>
      _rules(pb.RulesRequest()..add = rule.toProto());

  @override
  Future<RuleSet> updateRule(Rule rule) =>
      _rules(pb.RulesRequest()..update = rule.toProto());

  @override
  Future<RuleSet> reorderRules(List<RuleId> order) => _rules(
    pb.RulesRequest()
      ..reorder = (pb.RulesRequest_Reorder()
        ..ruleIdsInOrder.addAll(order.map((RuleId id) => id.value))),
  );

  @override
  Future<RuleSet> makeRulePermanent(RuleId id) =>
      _rules(pb.RulesRequest()..makePermanent = id.value);

  /// A reload never throws on the findings it carries: a refused file leaves
  /// the rules that were in force in force, and the findings are the answer,
  /// not an error (`daemon/crates/ipc/src/rules.rs`).
  @override
  Future<RuleSet> reloadRules() =>
      _rules(pb.RulesRequest()..reload = Empty(), raiseFirst: false);

  @override
  Future<DryRun> dryRunRule(Rule rule, {int limit = dryRunScanDefault}) async {
    final pb.RulesResponse response = await _unary(
      (CallOptions options) => _stub.rules(
        pb.RulesRequest()
          ..dryRun = (pb.RulesRequest_DryRun()
            ..rule = rule.toProto()
            ..limit = limit),
        options: options,
      ),
    );
    return DryRun(
      matches: List<Flow>.unmodifiable(
        response.dryRunMatches.map(
          (pb.FlowSummary summary) => summary.toDomain(),
        ),
      ),
      scanned: response.dryRunScanned,
    );
  }

  @override
  Future<RuleSet> setRuleDisabled(RuleId id, {required bool disabled}) =>
      _rules(
        pb.RulesRequest()
          ..setDisabled = (pb.RulesRequest_SetDisabled()
            ..ruleId = id.value
            ..disabled = disabled),
      );

  /// One `Rules` call, translated.
  ///
  /// With [raiseFirst] a diagnostic in the answer is thrown: the operation
  /// reported something it could not do, and the caller asked for an outcome,
  /// not for a report.
  Future<RuleSet> _rules(
    pb.RulesRequest request, {
    bool raiseFirst = true,
  }) async {
    final pb.RulesResponse response = await _unary(
      (CallOptions options) => _stub.rules(request, options: options),
    );
    if (raiseFirst && response.hasDiagnostic()) {
      throw DaemonException(response.diagnostic.toDomain());
    }
    return RuleSet(
      rules: List<Rule>.unmodifiable(
        response.rules.map((pb.Rule rule) => rule.toDomain()),
      ),
      diagnostics: List<Diagnostic>.unmodifiable(
        response.diagnostics.map((pb.Diagnostic d) => d.toDomain()),
      ),
    );
  }

  @override
  Future<FlowPage> listFlows(
    FlowFilter filter, {
    int limit = 200,
    String? cursor,
  }) async {
    final pb.FlowPage page = await _unary(
      (CallOptions options) => _stub.listFlows(
        filter.toProto(limit: limit, cursor: cursor),
        options: options,
      ),
    );
    return page.toDomain();
  }

  @override
  Future<FlowDetail> getFlow(FlowId id) async {
    final pb.FlowDetail detail = await _unary(
      (CallOptions options) =>
          _stub.getFlow(pb.FlowRef()..flowId = id.value, options: options),
    );
    return detail.toDomain();
  }

  @override
  Stream<Uint8List> getBody(BodyRef ref) =>
      getBodyChunks(ref).map((BodyChunk chunk) => chunk.data);

  @override
  Stream<BodyChunk> getBodyChunks(BodyRef ref) async* {
    final CallOptions options = await _options(timeout: null);
    try {
      await for (final pb.BodyChunk chunk in _stub.getBody(
        ref.toProto(),
        options: options,
      )) {
        yield BodyChunk(
          data: Uint8List.fromList(chunk.data),
          last: chunk.last,
          encodingLeft: chunk.encodingLeft,
        );
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  @override
  Stream<SandboxUpdate> sandboxStatus() =>
      _sandbox(pb.SandboxRequest()..status = Empty());

  @override
  Stream<SandboxUpdate> planSandbox({
    String? profile,
    WorkMode? workMode,
    String? backend,
  }) => _sandbox(
    pb.SandboxRequest()..plan = _plan(profile, workMode, backend: backend),
  );

  @override
  Stream<SandboxUpdate> startSandbox({
    String? profile,
    WorkMode? workMode,
    SandboxMode? sandboxMode,
    String? backend,
    String? workDir,
    String? projectId,
  }) {
    final pb.SandboxRequest_Plan plan = _plan(profile, workMode);
    return _sandbox(
      pb.SandboxRequest()
        ..start = (pb.SandboxRequest_Start()
          ..profile = plan.profile
          ..workMode = plan.workMode
          // Das Projekt geht mit dem Start (HUM-537, ADR-0024 Punkt 2).
          ..workDir = workDir ?? ''
          ..projectId = projectId ?? ''
          // Leer heißt: `sandbox.mode` aus der Konfiguration (HUM-350).
          ..sandboxMode = sandboxMode?.wire ?? ''
          // Das Backend nur dieser Sitzung (HUM-440); ohne Wahl kein
          // Eintrag, und der Daemon nimmt `sandbox.backend`.
          ..cliOverrides.addAll(<pb.SandboxRequest_CliOverride>[
            if (backend != null)
              pb.SandboxRequest_CliOverride()
                ..path = FormKeys.sandboxBackend
                ..value = backend,
          ])),
    );
  }

  @override
  Stream<SandboxUpdate> sandboxChanges() =>
      _sandbox(pb.SandboxRequest()..changes = Empty());

  @override
  Stream<SandboxUpdate> applyChanges({
    required String sandboxId,
    required List<String> ids,
    required List<String> overwriteIds,
  }) => _sandbox(
    pb.SandboxRequest()
      ..applyChanges = (pb.SandboxRequest_ApplyChanges()
        ..sandboxId = sandboxId
        ..ids.addAll(ids)
        // Je bestaetigte Datei, nie der Schalter fuer alle (HUM-351).
        ..overwriteIds.addAll(overwriteIds)),
  );

  @override
  Stream<SandboxUpdate> discardChanges({required String sandboxId}) => _sandbox(
    pb.SandboxRequest()
      ..discardChanges = (pb.SandboxRequest_DiscardChanges()
        ..sandboxId = sandboxId),
  );

  @override
  Stream<SandboxUpdate> stopSandbox() =>
      _sandbox(pb.SandboxRequest()..stop = Empty());

  @override
  Stream<SandboxUpdate> checkIsolation() =>
      _sandbox(pb.SandboxRequest()..isolationCheck = Empty());

  /// The wish of the caller; an argument left out stays empty, and the daemon
  /// reads empty as "keep what you have". `work_dir` stays empty for good:
  /// the daemon takes the stored `sandbox.work_dir` (HUM-293). [backend] is
  /// the backend of the session (`Plan.backend`, HUM-440); null leaves it
  /// empty, and the daemon takes `sandbox.backend`.
  pb.SandboxRequest_Plan _plan(
    String? profile,
    WorkMode? workMode, {
    String? backend,
  }) => pb.SandboxRequest_Plan()
    ..profile = profile ?? ''
    ..workMode = workMode?.wire ?? ''
    ..backend = backend ?? '';

  /// One `Sandbox` call, translated event by event.
  ///
  /// No deadline: a start waits for `bwrap`, and a client that gave up after
  /// five seconds would leave a sandbox running that nobody is watching.
  Stream<SandboxUpdate> _sandbox(pb.SandboxRequest request) async* {
    final CallOptions options = await _options(timeout: null);
    try {
      await for (final pb.SandboxEvent event in _stub.sandbox(
        request,
        options: options,
      )) {
        switch (event.whichEvent()) {
          case pb.SandboxEvent_Event.status:
            yield SandboxUpdate.status(event.status.toDomain());
          case pb.SandboxEvent_Event.diagnostic:
            yield SandboxUpdate.diagnostic(event.diagnostic.toDomain());
          case pb.SandboxEvent_Event.log:
            yield SandboxUpdate.log(
              SandboxLogLine(
                at: event.log.at.toDateTime(toLocal: true),
                text: event.log.line,
              ),
            );
          case pb.SandboxEvent_Event.argvLine:
            yield SandboxUpdate.argvLine(event.argvLine);
          case pb.SandboxEvent_Event.check_2:
            // A guarantee this build does not know is dropped rather than
            // shown on one of the three lines it does know: the wrong
            // evidence under the wrong sentence would be worse than a line
            // that stays unknown.
            final IsolationCheckResult? result = event.check_2.toDomain();
            if (result != null) {
              yield SandboxUpdate.check(result);
            }
          case pb.SandboxEvent_Event.output:
            // The bytes of the agent, filtered for a stream without a
            // terminal (`TerminalPolicy::ColourOnly`). The terminal pane does
            // not read them: it attaches to `Terminal`, which carries the
            // same bytes filtered for a full-screen agent, with the scrollback
            // and the geometry (HUM-042). Reading both would show every line
            // twice.
            break;
          case pb.SandboxEvent_Event.exit:
            // The end of the agent. The snapshot does not follow on its own
            // -- the daemon sends no `Status` after it --, and a snapshot
            // that still says "the agent runs" made the empty queue claim
            // that the agent works (HUM-306).
            yield SandboxUpdate.exit(event.exit.code);
          case pb.SandboxEvent_Event.summary:
            // What the run left in the project (HUM-043). The daemon sends it
            // once, after the agent has ended. The findings inside it also
            // arrive as `diagnostic` events, so nothing is lost here today;
            // what is missing is the sheet that shows the changed files, and
            // it arrives with the UI half of HUM-043.
            //
            // The arm is written out rather than left to a default: Dart 3
            // checks this switch at compile time, and that check is the one
            // thing that tells this client when the contract grows a ninth
            // event. A `default` would swallow it silently.
            break;
          case pb.SandboxEvent_Event.retire:
            // The answer to `retire_if_idle` (HUM-284). This client never
            // asks over gRPC: the restart button goes through
            // `humanitl daemon retire-if-idle` (`features/shell/daemon_restart.dart`).
            break;
          case pb.SandboxEvent_Event.refusals:
            // What the filter refused the agent, the whole tally each time
            // (HUM-138).
            yield SandboxUpdate.refusals(event.refusals.toDomain());
          case pb.SandboxEvent_Event.changes:
            // The waiting changes of a disposable sandbox (HUM-350), shown by
            // the changes panel (HUM-351).
            yield SandboxUpdate.changes(event.changes.toDomain());
          case pb.SandboxEvent_Event.changesOutcome:
            // The answer to apply or discard (HUM-350).
            yield SandboxUpdate.changesOutcome(event.changesOutcome.toDomain());
          case pb.SandboxEvent_Event.imagePulled:
            // The answer to `image_pull` (HUM-439); [pullImage] reads it
            // itself and never through this stream.
            break;
          case pb.SandboxEvent_Event.imagePullCancelled:
            // The answer to `cancel_image_pull` (HUM-457); only
            // [cancelImagePull] reads it.
            break;
          case pb.SandboxEvent_Event.cloudInferenceAcknowledged:
            // The answer to `acknowledge_cloud_inference` (HUM-516); only
            // [acknowledgeCloudInference] reads it.
            break;
          case pb.SandboxEvent_Event.cloudInferenceCheck:
            // The answer to `check_cloud_inference` (HUM-516), which this
            // client does not ask: its starts carry no overrides, and the
            // snapshot names the same provider.
            break;
          case pb.SandboxEvent_Event.notSet:
            break;
        }
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  @override
  Future<DoctorReport> doctor() async {
    final pb.DoctorReport report = await _unary(
      // Ohne `probe`: Der Bildschirm startet nichts (HUM-436); ein
      // gespeicherter Probestart steht trotzdem in den Gruppen.
      (CallOptions options) =>
          _stub.doctor(pb.DoctorRequest(), options: options),
    );
    return report.toDomain();
  }

  @override
  Future<LlmProbe> probeLlm(
    String endpoint, {
    Duration? timeout,
    String? apiKey,
    bool useStoredKey = false,
    String? server,
  }) async {
    // No deadline of this client's own beyond the daemon's: the probe clamps
    // its own timeout, and a client that gave up earlier would report "no
    // answer" about an endpoint that was still answering.
    final CallOptions options = await _options(timeout: probeCallTimeout);
    final pb.ProbeLlmRequest request = pb.ProbeLlmRequest()
      ..endpoint = endpoint
      ..timeoutMs = timeout?.inMilliseconds ?? 0
      ..apiKey = apiKey ?? ''
      ..useStoredKey = useStoredKey
      ..server = server ?? '';
    try {
      final pb.ProbeLlmResponse response = await _stub.probeLlm(
        request,
        options: options,
      );
      return response.toDomain(endpoint);
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  @override
  Future<ConfigValues> getConfig() async {
    final pb.ConfigSnapshot snapshot = await _unary(
      (CallOptions options) =>
          _stub.getConfig(pb.GetConfigRequest(), options: options),
    );
    return snapshot.toDomain();
  }

  @override
  Future<SettingsCatalog> getSettingsCatalog({String language = ''}) async {
    final pb.ConfigSnapshot snapshot = await _unary(
      (CallOptions options) => _stub.getConfig(
        pb.GetConfigRequest()
          ..includeCatalog = true
          ..language = language,
        options: options,
      ),
    );
    return snapshot.catalog.toDomain();
  }

  @override
  Future<LlmKeyStatus> llmKeyStatus({String? server}) => _llmKey(
    pb.LlmKeyRequest()
      ..status = pb.LlmKeyRequest_Status()
      ..server = server ?? '',
  );

  @override
  Future<LlmKeyStatus> setLlmKey(String key, {String? server}) => _llmKey(
    pb.LlmKeyRequest()
      ..set = (pb.LlmKeyRequest_Set()..key = key)
      ..server = server ?? '',
  );

  @override
  Future<LlmKeyStatus> clearLlmKey({String? server}) => _llmKey(
    pb.LlmKeyRequest()
      ..remove = pb.LlmKeyRequest_Remove()
      ..server = server ?? '',
  );

  @override
  Future<LlmKeyStatus> setAgentKey(String agent, String key) => _llmKey(
    pb.LlmKeyRequest()
      ..set = (pb.LlmKeyRequest_Set()..key = key)
      ..agent = agent,
  );

  @override
  Future<LlmKeyStatus> clearAgentKey(String agent) => _llmKey(
    pb.LlmKeyRequest()
      ..remove = pb.LlmKeyRequest_Remove()
      ..agent = agent,
  );

  @override
  Future<SavedServers> listLlmServers() =>
      _llmServers(pb.LlmServersRequest()..list = pb.LlmServersRequest_List());

  @override
  Future<SavedServers> addLlmServer({
    required String name,
    required String endpoint,
    List<String> models = const <String>[],
    bool activate = false,
  }) => _llmServers(
    pb.LlmServersRequest()
      ..add = (pb.LlmServersRequest_Add()
        ..name = name
        ..endpoint = endpoint
        ..models.addAll(models)
        ..activate = activate),
  );

  @override
  Future<SavedServers> renameLlmServer(String name, String newName) =>
      _llmServers(
        pb.LlmServersRequest()
          ..rename = (pb.LlmServersRequest_Rename()
            ..name = name
            ..newName = newName),
      );

  @override
  Future<SavedServers> removeLlmServer(
    String name, {
    bool deleteKey = false,
    String? replacement,
  }) => _llmServers(
    pb.LlmServersRequest()
      ..remove = (pb.LlmServersRequest_Remove()
        ..name = name
        ..deleteKey = deleteKey
        ..replacement = replacement ?? ''),
  );

  @override
  Future<SavedServers> activateLlmServer(String name) => _llmServers(
    pb.LlmServersRequest()
      ..activate = (pb.LlmServersRequest_Activate()..name = name),
  );

  @override
  Future<SavedServers> editLlmServer(
    String name, {
    String? endpoint,
    List<String>? models,
    bool? local,
  }) {
    final pb.LlmServersRequest_Edit edit = pb.LlmServersRequest_Edit()
      ..name = name;
    if (local != null) {
      edit.local = local;
    }
    if (endpoint != null) {
      edit.endpoint = endpoint;
    }
    if (models != null) {
      edit.models = pb.LlmServersRequest_Edit_Models()..names.addAll(models);
    }
    return _llmServers(pb.LlmServersRequest()..edit = edit);
  }

  @override
  Future<SavedServers> assignLlmServer({
    required String server,
    String? profile,
    String? projectDir,
  }) {
    final pb.LlmServersRequest_Assign assign = pb.LlmServersRequest_Assign()
      ..server = server;
    if (profile != null) {
      assign.profile = profile;
    } else if (projectDir != null) {
      assign.projectDir = projectDir;
    }
    return _llmServers(pb.LlmServersRequest()..assign = assign);
  }

  @override
  Future<SavedServers> confirmProjectServer(String projectDir, String server) =>
      _llmServers(
        pb.LlmServersRequest()
          ..confirmProject = (pb.LlmServersRequest_ConfirmProject()
            ..projectDir = projectDir
            ..server = server),
      );

  Future<SavedServers> _llmServers(pb.LlmServersRequest request) async {
    final pb.LlmServerList list = await _unary(
      (CallOptions options) => _stub.llmServers(request, options: options),
    );
    return list.toDomain();
  }

  @override
  Future<InterceptStatus> intercept(InterceptOp op) async {
    final pb.InterceptRequest request = pb.InterceptRequest();
    switch (op) {
      case InterceptOp.status:
        request.status = pb.InterceptRequest_Status();
      case InterceptOp.pause:
        request.pause = pb.InterceptRequest_Pause();
      case InterceptOp.resume:
        request.resume = pb.InterceptRequest_Resume();
    }
    final pb.InterceptStatus status = await _unary(
      (CallOptions options) => _stub.intercept(request, options: options),
    );
    return status.toDomain();
  }

  @override
  Future<EgressStatus> egress(EgressOp op, {String credentials = ''}) async {
    final pb.EgressRequest request = pb.EgressRequest();
    switch (op) {
      case EgressOp.status:
        request.status = pb.EgressRequest_Status();
      case EgressOp.check:
        request.checkConnection = pb.EgressRequest_CheckConnection();
      case EgressOp.setAuth:
        request.setAuth = pb.EgressRequest_SetAuth()..credentials = credentials;
      case EgressOp.removeAuth:
        request.removeAuth = pb.EgressRequest_RemoveAuth();
    }
    final pb.EgressStatus status = await _unary(
      (CallOptions options) => _stub.egress(request, options: options),
    );
    return status.toDomain();
  }

  @override
  Future<AgentsStatus> agents(AgentsOp op) async {
    final pb.AgentsStatus status = await _unary(
      (CallOptions options) => _stub.agents(op.toProto(), options: options),
    );
    return status.toDomain();
  }

  @override
  Future<SandboxBackendList> sandboxBackends({String? backend}) async {
    // Immer mit Plan, demselben wie für den Schnappschuss (HUM-440): Der
    // Daemon misst dann an der Konfiguration eines Starts dieser App, samt
    // dem Projekt-Profil des gespeicherten Ordners und dem Backend der
    // Sitzung.
    final pb.SandboxBackendsRequest request = pb.SandboxBackendsRequest()
      ..plan = _plan(null, null, backend: backend);
    final pb.SandboxBackendList list = await _unary(
      (CallOptions options) => _stub.sandboxBackends(request, options: options),
    );
    return list.toDomain();
  }

  @override
  Future<OnboardingStatus?> onboarding(OnboardingOp op) async {
    final CallOptions options = await _options(timeout: callTimeout);
    try {
      final pb.OnboardingStatus status = await _stub.onboarding(
        op.toProto(),
        options: options,
      );
      return status.toDomain();
    } on GrpcError catch (error) {
      // Ein Dienst vor 1.70 kennt den Aufruf nicht: kein Stand, kein Befund.
      if (error.code == StatusCode.unimplemented) {
        return null;
      }
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  Future<LlmKeyStatus> _llmKey(pb.LlmKeyRequest request) async {
    final pb.LlmKeyStatus status = await _unary(
      (CallOptions options) => _stub.llmKey(request, options: options),
    );
    return status.toDomain();
  }

  @override
  Future<void> setConfig(
    String key,
    String value, {
    String? expectedServer,
  }) async {
    // Der `ConfigSnapshot` der Antwort wird verworfen: Wer die Konfiguration
    // zeigt, fragt danach `getConfig`, damit es genau einen Weg gibt, auf dem
    // ein Bildschirm sie erfährt (HUM-069).
    await _unary(
      (CallOptions options) => _stub.setConfig(
        pb.SetConfigRequest()
          ..key = key
          ..value = value
          ..expectedServer = expectedServer ?? '',
        options: options,
      ),
    );
  }

  @override
  Future<AuditHead> auditHead() async {
    final pb.AuditResponse answer = await _audit(
      pb.AuditRequest()..head = Empty(),
    );
    return AuditHead(
      seq: answer.headSeq.toInt(),
      hash: _hex(answer.headHash),
      records: answer.entries.toInt(),
      // Ohne `anchors_reported` sind beide Felder nicht gemeldet und nicht
      // null: ein Daemon vor HUM-051 füllt sie nie.
      anchors: answer.anchorsReported ? answer.anchors.toInt() : null,
      lastAnchorAt: answer.anchorsReported && answer.hasLastAnchorAt()
          ? answer.lastAnchorAt.toDateTime(toLocal: true)
          : null,
    );
  }

  @override
  Future<AuditReport> auditVerify() async {
    // No `callTimeout`: the check reads the whole chain, and over a long log
    // that takes seconds. A client that gave up after five would report a
    // chain as unreadable that is merely long, which is the one answer an
    // audit screen must never give (CONVENTIONS 4.13).
    final pb.AuditResponse answer = await _audit(
      pb.AuditRequest()..verify = Empty(),
      bounded: false,
    );
    return AuditReport(
      ok: answer.ok,
      records: answer.entries.toInt(),
      firstBadSeq: answer.firstBadSeq.toInt(),
      reason: AuditBreakReason.parse(answer.breakReason),
      warnings: List<AuditWarning>.unmodifiable(<AuditWarning>[
        for (final pb.AuditWarning warning in answer.warnings)
          AuditWarning(kind: warning.kind, records: warning.records.toInt()),
      ]),
      diagnostic: answer.hasDiagnostic() ? answer.diagnostic.toDomain() : null,
    );
  }

  @override
  Future<AuditPage> auditQuery(
    AuditFilter filter, {
    int limit = auditPageSize,
    String? cursor,
  }) async {
    final pb.AuditRequest_Query query = pb.AuditRequest_Query()
      ..kindPrefix = filter.kindPrefix
      ..session = filter.session
      ..limit = limit
      ..cursor = cursor ?? '';
    if (filter.from case final DateTime from) {
      query.from = wkt.Timestamp.fromDateTime(from.toUtc());
    }
    if (filter.to case final DateTime to) {
      query.to = wkt.Timestamp.fromDateTime(to.toUtc());
    }
    final pb.AuditResponse answer = await _audit(
      pb.AuditRequest()..query = query,
    );
    return AuditPage(
      rows: List<AuditRecordRow>.unmodifiable(<AuditRecordRow>[
        for (final pb.AuditEntry entry in answer.records)
          AuditRecordRow(
            seq: entry.seq.toInt(),
            ts: entry.ts,
            kind: entry.kind,
            session: entry.session,
            dataJson: entry.dataJson,
            line: entry.line,
          ),
      ]),
      nextCursor: answer.nextCursor,
      total: answer.entries.toInt(),
    );
  }

  @override
  Future<AuditExport> auditExport({
    required AuditExportFormat format,
    required String outPath,
    DateTime? from,
    DateTime? to,
  }) async {
    final pb.AuditRequest_Export export = pb.AuditRequest_Export()
      ..format = format.wireName
      ..outPath = outPath;
    if (from != null) {
      export.from = wkt.Timestamp.fromDateTime(from.toUtc());
    }
    if (to != null) {
      export.to = wkt.Timestamp.fromDateTime(to.toUtc());
    }
    // No deadline, for the same reason as the check: the daemon writes the
    // file, and a long chain takes longer than a unary deadline.
    final pb.AuditResponse answer = await _audit(
      pb.AuditRequest()..export = export,
      bounded: false,
    );
    return AuditExport(path: answer.outPath, records: answer.entries.toInt());
  }

  /// One `Audit` call, with the diagnostic of the answer raised as a failure.
  ///
  /// A refused operation arrives as `ok: false` with a `Diagnostic` rather
  /// than as a gRPC status; it belongs in the same channel as a transport
  /// error, so the screen has one place to look. The one exception is the
  /// check itself: a broken chain is an **answer**, not a failed call, and the
  /// caller wants the report with the finding inside it.
  Future<pb.AuditResponse> _audit(
    pb.AuditRequest request, {
    bool bounded = true,
  }) async {
    final CallOptions options = await _options(
      timeout: bounded ? callTimeout : null,
    );
    final pb.AuditResponse answer;
    try {
      answer = await _stub.audit(request, options: options);
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
    final bool isVerify = request.whichOp() == pb.AuditRequest_Op.verify;
    if (!isVerify && !answer.ok) {
      // Eine Ablehnung ohne Befund ist trotzdem eine Ablehnung. Sie als Erfolg
      // zu lesen hieße, „Exportiert" über eine Datei zu schreiben, die es
      // nicht gibt (`backlog/CONVENTIONS.md` 4.13).
      throw DaemonException(
        answer.hasDiagnostic()
            ? answer.diagnostic.toDomain()
            : Diagnostic(
                code: DiagnosticCodes.capabilityUnavailable,
                severity: Severity.error,
                why:
                    'the daemon refused Audit(${request.whichOp().name}) '
                    'without saying why',
              ),
      );
    }
    return answer;
  }

  @override
  Stream<LlmServer> discoverLlm({
    String? subnet,
    List<int> ports = const <int>[],
  }) async* {
    // No deadline: the daemon bounds the scan itself (a /24 takes seconds),
    // and a client that gave up earlier would hide servers that answered.
    // Cancelling the subscription ends the call, and with it the search.
    final CallOptions options = await _options(timeout: null);
    final pb.DiscoverRequest request = pb.DiscoverRequest()
      ..subnet = subnet ?? ''
      ..ports.addAll(ports);
    try {
      await for (final pb.DiscoverResult result in _stub.discoverLlm(
        request,
        options: options,
      )) {
        yield result.toDomain();
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  @override
  Stream<TerminalFrame> terminal(Stream<TerminalCommand> input) async* {
    // No deadline, like every other stream here: a terminal is open for as
    // long as somebody works in it.
    final CallOptions options = await _options(timeout: null);
    try {
      await for (final pb.TerminalOutput output in _stub.terminal(
        input.map((TerminalCommand command) => command.toProto()),
        options: options,
      )) {
        final TerminalFrame? frame = output.toDomain();
        if (frame != null) {
          yield frame;
        }
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  @override
  Future<ShellStarted> exec({
    String sandboxId = '',
    List<String> command = const <String>[],
    int cols = 0,
    int rows = 0,
  }) async {
    final pb.ExecResponse response = await _unary(
      (CallOptions options) => _stub.exec(
        pb.ExecRequest(
          sandboxId: sandboxId,
          command: command,
          cols: cols,
          rows: rows,
        ),
        options: options,
      ),
    );
    return response.toDomain();
  }

  @override
  Future<UpdateStatus> checkUpdate({
    bool force = false,
    String appimage = '',
  }) async {
    // Unary in effect: `Check` answers with exactly one status. A question to
    // GitHub can take longer than an ordinary call, so no deadline here; the
    // daemon bounds its own requests.
    await for (final UpdateEvent event in _update(
      // The generator calls the field `check_1`: every message already has a
      // method `check()`.
      pb.UpdateRequest()
        ..check_1 = (pb.UpdateRequest_Check()
          ..force = force
          ..appimage = appimage),
    )) {
      if (event case UpdateEventStatus(:final UpdateStatus status)) {
        return status;
      }
    }
    throw DaemonException(
      _unreachable('the daemon ended Update(check) without a status'),
    );
  }

  @override
  Stream<UpdateEvent> applyUpdate(String version, {String appimage = ''}) =>
      _update(
        pb.UpdateRequest()
          ..apply = (pb.UpdateRequest_Apply()
            ..version = version
            ..appimage = appimage),
      );

  /// One `Update` call, translated event by event. No deadline: a download
  /// takes as long as the line needs, and the daemon bounds every stall.
  Stream<UpdateEvent> _update(pb.UpdateRequest request) async* {
    final CallOptions options = await _options(timeout: null);
    try {
      await for (final pb.UpdateEvent event in _stub.update(
        request,
        options: options,
      )) {
        final UpdateEvent? domain = event.toDomain();
        if (domain != null) {
          yield domain;
        }
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  @override
  Future<PulledImage> pullImage({
    String reference = '',
    String pullId = '',
    String? backend,
  }) async {
    // Kein Zeitlimit: Ein Ziehen dauert so lange, wie das Netz braucht; der
    // Daemon bricht es selbst nach einer halben Stunde ab (HUM-439), und der
    // Mensch kann es über [cancelImagePull] abbrechen (HUM-457).
    final CallOptions options = await _options(timeout: null);
    try {
      await for (final pb.SandboxEvent event in _stub.sandbox(
        pb.SandboxRequest()
          ..imagePull = (pb.SandboxRequest_ImagePull()
            ..reference = reference
            ..pullId = pullId
            // Derselbe Plan wie für den Schnappschuss (HUM-500): Der Daemon
            // zieht mit dem Backend eines Starts dieser App.
            ..plan = _plan(null, null, backend: backend)),
        options: options,
      )) {
        switch (event.whichEvent()) {
          case pb.SandboxEvent_Event.imagePulled:
            return event.imagePulled.toDomain();
          case pb.SandboxEvent_Event.diagnostic:
            throw DaemonException(event.diagnostic.toDomain());
          default:
            // Ein Daemon vor Minor 36 kennt die Operation nicht und
            // antwortet mit einer Momentaufnahme; die zählt nicht.
            break;
        }
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
    throw DaemonException(
      _unreachable('the daemon ended Sandbox(ImagePull) without an image'),
    );
  }

  @override
  Future<ImagePullCancelAnswer> cancelImagePull(String pullId) async {
    // Kein Zeitlimit des Clients: Der Daemon antwortet erst, wenn kein
    // Prozess des Ziehens mehr läuft, und begrenzt das Warten selbst
    // (HUM-457).
    final CallOptions options = await _options(timeout: null);
    try {
      await for (final pb.SandboxEvent event in _stub.sandbox(
        pb.SandboxRequest()
          ..cancelImagePull = (pb.SandboxRequest_CancelImagePull()
            ..pullId = pullId),
        options: options,
      )) {
        switch (event.whichEvent()) {
          case pb.SandboxEvent_Event.imagePullCancelled:
            return ImagePullCancelAnswer(
              cancelled: event.imagePullCancelled.cancelled,
              stillRunning: event.imagePullCancelled.stillRunning,
            );
          case pb.SandboxEvent_Event.diagnostic:
            throw DaemonException(event.diagnostic.toDomain());
          default:
            // Ein Daemon vor Minor 37 kennt die Operation nicht und
            // antwortet mit einer Momentaufnahme; die zählt nicht.
            break;
        }
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
    throw DaemonException(
      _unreachable(
        'the daemon ended Sandbox(CancelImagePull) without saying whether '
        'the pull ended',
      ),
    );
  }

  @override
  Future<void> acknowledgeCloudInference(String agent, String provider) async {
    final CallOptions options = await _options(timeout: callTimeout);
    try {
      await for (final pb.SandboxEvent event in _stub.sandbox(
        pb.SandboxRequest()
          ..acknowledgeCloudInference =
              (pb.SandboxRequest_AcknowledgeCloudInference()
                ..agent = agent
                ..provider = provider),
        options: options,
      )) {
        switch (event.whichEvent()) {
          case pb.SandboxEvent_Event.cloudInferenceAcknowledged:
            return;
          case pb.SandboxEvent_Event.diagnostic:
            throw DaemonException(event.diagnostic.toDomain());
          default:
            // Ein Daemon vor Minor 43 kennt die Operation nicht und
            // antwortet mit einer Momentaufnahme; gemerkt ist dann nichts.
            break;
        }
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
    throw const DaemonException(
      Diagnostic(
        code: 'CLI_004',
        severity: Severity.error,
        why:
            'the daemon does not keep the confirmation of cloud inference; it '
            'speaks a contract before 1.43',
        fix: FixAction.copyCommand(
          command: 'systemctl --user restart humanitld.service',
        ),
      ),
    );
  }

  @override
  Future<List<ProjectEntry>> listProjects() async {
    final pb.ProjectsResponse response = await _projects(
      pb.ProjectsRequest()..list = pb.ProjectsRequest_List(),
    );
    return List<ProjectEntry>.unmodifiable(
      response.projects.map((pb.ProjectEntry entry) => entry.toDomain()),
    );
  }

  @override
  Future<CleanupPlan> projectsCleanupPlan(CleanupSelection selection) async {
    final pb.ProjectsResponse response = await _projects(
      pb.ProjectsRequest()
        ..cleanupPlan = (pb.ProjectsRequest_CleanupPlan()
          ..selection = selection.toProto()),
    );
    return response.plan.toDomain();
  }

  @override
  Future<CleanupResult> projectsCleanup(
    CleanupSelection selection,
    String digest,
  ) async {
    final pb.ProjectsResponse response = await _projects(
      pb.ProjectsRequest()
        ..cleanup = (pb.ProjectsRequest_Cleanup()
          ..selection = selection.toProto()
          ..digest = digest),
    );
    return response.cleaned.toDomain();
  }

  @override
  Future<StartProposal> projectsProposal({
    String? path,
    String? projectId,
    List<ChoiceValue> values = const <ChoiceValue>[],
  }) async {
    final pb.ProjectsResponse response = await _projects(
      pb.ProjectsRequest()
        ..proposal = (pb.ProjectsRequest_Proposal()
          ..path = path ?? ''
          ..projectId = projectId ?? ''
          ..values.addAll(values.map((ChoiceValue v) => v.toProto()))),
    );
    return response.proposal.toDomain();
  }

  @override
  Future<ProjectEntry> projectsSaveChoice({
    String? projectId,
    String? path,
    required List<ChoiceValue> values,
  }) async {
    final pb.ProjectsResponse response = await _projects(
      pb.ProjectsRequest()
        ..saveChoice = (pb.ProjectsRequest_SaveChoice()
          ..projectId = projectId ?? ''
          ..path = path ?? ''
          ..values.addAll(values.map((ChoiceValue v) => v.toProto()))),
    );
    return response.project.toDomain();
  }

  /// One `Projects` call (HUM-537).
  Future<pb.ProjectsResponse> _projects(pb.ProjectsRequest request) => _unary(
    (CallOptions options) => _stub.projects(request, options: options),
  );

  @override
  Stream<SessionsEvent> sessions({
    List<String> sessionIds = const <String>[],
    bool follow = true,
  }) async* {
    final CallOptions options = await _options(timeout: null);
    final pb.SessionsRequest request = pb.SessionsRequest()
      ..sessionIds.addAll(sessionIds)
      ..follow = follow;
    try {
      await for (final pb.SessionsEvent event in _stub.sessions(
        request,
        options: options,
      )) {
        final SessionsEvent? domain = event.toDomain();
        if (domain != null) {
          yield domain;
        }
      }
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  @override
  Future<void> close() => _channel.shutdown();

  Future<T> _unary<T>(Future<T> Function(CallOptions options) call) async {
    final CallOptions options = await _options(timeout: callTimeout);
    try {
      return await call(options);
    } on GrpcError catch (error) {
      throw DaemonException(_translate(error));
    } on IOException catch (error) {
      throw DaemonException(_unreachable('$error'));
    }
  }

  Future<CallOptions> _options({required Duration? timeout}) async {
    final String token = await _readToken();
    return CallOptions(
      metadata: <String, String>{ProtoVersion.tokenMetadataKey: token},
      timeout: timeout,
    );
  }

  /// The token file is written by the daemon at start and removed at exit;
  /// an unreadable file therefore means "no daemon", not "bad token".
  ///
  /// Fehlt nur das Token, öffnet [_wakeAndAwait] den Socket einmal und
  /// wartet darauf (HUM-164).
  Future<String> _readToken() async {
    return switch (_tokenState()) {
      _TokenReady(:final String token) => token,
      _TokenFailed(:final Diagnostic diagnostic) => throw DaemonException(
        diagnostic,
      ),
      _TokenAbsent(:final String detail) => _wakeAndAwait(detail),
    };
  }

  /// Prüft und liest das Token.
  ///
  /// Before it is read, the directory that holds it and the file itself must
  /// pass [privatePathProblem]: no symlink, owned by this account, closed to
  /// group and others (HUM-212). With the directory checked nobody else can
  /// have put the socket beside it either.
  _TokenState _tokenState() {
    final int slash = tokenPath.lastIndexOf('/');
    final String dir = slash < 0
        ? '.'
        : (slash == 0 ? '/' : tokenPath.substring(0, slash));
    final PrivatePathProblem? dirProblem = privatePathProblem(
      dir,
      PrivateEntry.directory,
      uid: _uid,
    );
    if (dirProblem != null) {
      return _TokenFailed(_refusal(dirProblem));
    }
    final PrivatePathProblem? fileProblem = privatePathProblem(
      tokenPath,
      PrivateEntry.file,
      uid: _uid,
    );
    if (fileProblem != null) {
      return fileProblem.missing
          ? _TokenAbsent(fileProblem.why)
          : _TokenFailed(_refusal(fileProblem));
    }
    try {
      final String token = File(tokenPath).readAsStringSync().trim();
      // Seit #286 setzt `auth::write_token` die Datei atomar an ihren Platz.
      // Eine leere Datei kommt nur noch von einem älteren Dienst neben einem
      // neueren Client, der sie erst anlegt und danach beschreibt: Sie ist
      // ein Token unterwegs.
      return token.isEmpty
          ? _TokenAbsent('token file $tokenPath is empty')
          : _TokenReady(token);
    } on IOException catch (error) {
      return _TokenFailed(_unreachable('cannot read $tokenPath: $error'));
    }
  }

  Diagnostic _refusal(PrivatePathProblem problem) => problem.missing
      ? _unreachable(problem.why)
      : ClientDiagnostics.runtimeUntrusted(problem, fallback: runtimeFallback);

  /// Öffnet den Socket einmal und wartet höchstens [wakeTimeout] auf das
  /// Token (HUM-164), Spiegel von `humanitl_ipc::client::token_or_wake`.
  ///
  /// Hinter `humanitld.socket` startet systemd den Daemon erst, wenn der
  /// erste Client verbindet, und das Token schreibt erst der laufende Daemon.
  /// Ohne diese Verbindung fände kein Client je ein Token, und der Daemon
  /// startete nie. Die Verbindung bleibt offen, bis das Token da ist oder die
  /// Frist abläuft. Lauscht niemand auf dem Socket, kommt der Befund sofort,
  /// ohne zu warten. Das Token selbst kommt nie über den Socket, es bleibt
  /// eine Datei mit `0600`.
  Future<String> _wakeAndAwait(String absent) async {
    final Socket wake;
    try {
      wake = await Socket.connect(
        InternetAddress(socketPath, type: InternetAddressType.unix),
        0,
        timeout: callTimeout,
      );
    } on SocketException catch (error) {
      throw DaemonException(
        _unreachable(
          '$absent; nothing listens on $socketPath either '
          '(${error.osError?.message ?? error.message})',
        ),
      );
    }
    try {
      final Stopwatch waited = Stopwatch()..start();
      while (true) {
        await Future<void>.delayed(_wakePause);
        switch (_tokenState()) {
          case _TokenReady(:final String token):
            return token;
          case _TokenFailed(:final Diagnostic diagnostic):
            throw DaemonException(diagnostic);
          case _TokenAbsent():
            if (waited.elapsed >= wakeTimeout) {
              throw DaemonException(
                _unreachable(
                  '$socketPath accepted a connection, but no daemon wrote '
                  'the session token $tokenPath within '
                  '${wakeTimeout.inMilliseconds} ms',
                ),
              );
            }
        }
      }
    } finally {
      wake.destroy();
    }
  }

  Diagnostic _translate(GrpcError error) => diagnosticFromGrpcError(
    error,
    socketPath: socketPath,
    tokenPath: tokenPath,
    fake: fake,
    socketFlag: socketFlag,
  );

  Diagnostic _unreachable(String detail) => ClientDiagnostics.daemonUnreachable(
    socketPath: socketPath,
    detail: detail,
    fake: fake,
    socketFlag: socketFlag,
  );

  /// [bytes] as lowercase hex, the form the audit log and `humanitl audit
  /// verify --json` both print a hash in (HUM-051).
  static String _hex(List<int> bytes) {
    final StringBuffer out = StringBuffer();
    for (final int byte in bytes) {
      out.write(byte.toRadixString(16).padLeft(2, '0'));
    }
    return out.toString();
  }
}

/// Wie es um das Token steht, aus [GrpcDaemonClient._tokenState].
sealed class _TokenState {
  const _TokenState();
}

/// Geprüft und gelesen.
final class _TokenReady extends _TokenState {
  const _TokenReady(this.token);

  final String token;
}

/// Das Laufzeitverzeichnis ist geprüft, das Token fehlt aber oder ist noch
/// leer: Ein Weckruf über den Socket kann das ändern.
final class _TokenAbsent extends _TokenState {
  const _TokenAbsent(this.detail);

  final String detail;
}

/// Alles andere, auch ein fehlendes Laufzeitverzeichnis: Darin liegt kein
/// Socket, den ein Weckruf erreichte.
final class _TokenFailed extends _TokenState {
  const _TokenFailed(this.diagnostic);

  final Diagnostic diagnostic;
}

/// Der Abstand zweier Blicke auf das Token während des Wartens (HUM-164).
const Duration _wakePause = Duration(milliseconds: 50);

/// Translates a failed call into a [Diagnostic].
///
/// A diagnostic the daemon put into the status details wins, code and all.
/// Without one, `UNAUTHENTICATED` is `IPC_001` and everything else is
/// `DAEMON_001` with the gRPC status in `why`: when the only call of this
/// issue, `GetInfo`, fails for any other reason, the daemon is not usable,
/// and the register has no code for "some other transport failure".
Diagnostic diagnosticFromGrpcError(
  GrpcError error, {
  required String socketPath,
  required String tokenPath,
  bool fake = false,
  bool socketFlag = false,
}) {
  final Diagnostic? shipped = diagnosticFromTrailers(error.trailers);
  if (shipped != null) {
    return ClientDiagnostics.withTokenFix(shipped, byHand: fake || socketFlag);
  }
  final String detail = <String>[
    grpcStatusName(error.code),
    if (error.message case final String message when message.isNotEmpty)
      message,
  ].join(': ');
  if (error.code == StatusCode.unauthenticated) {
    return ClientDiagnostics.tokenRejected(
      tokenPath: tokenPath,
      detail: detail,
      byHand: fake || socketFlag,
    );
  }
  return ClientDiagnostics.daemonUnreachable(
    socketPath: socketPath,
    detail: detail,
    fake: fake,
    socketFlag: socketFlag,
  );
}

/// Reads the `Diagnostic` tonic ships in [statusDetailsTrailer], if any.
///
/// grpc-dart itself tries to parse the trailer as `google.rpc.Status` and
/// gives up quietly; the raw base64 stays in the trailers, which is where
/// this reads it. Both base64 alphabets and missing padding are accepted.
Diagnostic? diagnosticFromTrailers(Map<String, String>? trailers) {
  final String? raw = trailers?[statusDetailsTrailer];
  if (raw == null || raw.isEmpty) {
    return null;
  }
  try {
    final String normalized = raw.replaceAll('-', '+').replaceAll('_', '/');
    final String padded = normalized.padRight(
      (normalized.length + 3) & ~3,
      '=',
    );
    final pb.Diagnostic message = pb.Diagnostic.fromBuffer(
      base64.decode(padded),
    );
    if (message.code.isEmpty) {
      return null;
    }
    return message.toDomain();
  } on InvalidProtocolBufferException {
    return null;
  } on FormatException {
    return null;
  }
}

/// The name of a gRPC status code, for `why` lines.
String grpcStatusName(int code) => switch (code) {
  StatusCode.ok => 'OK',
  StatusCode.cancelled => 'CANCELLED',
  StatusCode.unknown => 'UNKNOWN',
  StatusCode.invalidArgument => 'INVALID_ARGUMENT',
  StatusCode.deadlineExceeded => 'DEADLINE_EXCEEDED',
  StatusCode.notFound => 'NOT_FOUND',
  StatusCode.alreadyExists => 'ALREADY_EXISTS',
  StatusCode.permissionDenied => 'PERMISSION_DENIED',
  StatusCode.resourceExhausted => 'RESOURCE_EXHAUSTED',
  StatusCode.failedPrecondition => 'FAILED_PRECONDITION',
  StatusCode.aborted => 'ABORTED',
  StatusCode.outOfRange => 'OUT_OF_RANGE',
  StatusCode.unimplemented => 'UNIMPLEMENTED',
  StatusCode.internal => 'INTERNAL',
  StatusCode.unavailable => 'UNAVAILABLE',
  StatusCode.dataLoss => 'DATA_LOSS',
  StatusCode.unauthenticated => 'UNAUTHENTICATED',
  _ => 'STATUS_$code',
};
