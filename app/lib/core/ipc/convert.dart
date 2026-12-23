/// Translation between the generated wire types (`generated/humanitl/v1`) and
/// the domain mirror (`core/domain`). The only file outside `generated/` that
/// knows a proto field by name.
///
/// Enums are mapped by position: every wire enum starts with `_UNSPECIFIED =
/// 0` and lists its members in the same order as the domain enum, so member
/// `n` of the wire enum is member `n - 1` of the domain enum. `test/core/ipc/
/// convert_test.dart` checks that both sides agree name by name, which is
/// what keeps this cheap trick honest. An unknown value from a newer daemon
/// becomes `null` on optional fields; required fields fall back to a value
/// that is wrong in the least harmful way and is documented at the site.
library;

import 'dart:convert';
import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:protobuf/well_known_types/google/protobuf/duration.pb.dart'
    as wkt;
import 'package:protobuf/well_known_types/google/protobuf/empty.pb.dart' as wkt;
import 'package:protobuf/well_known_types/google/protobuf/timestamp.pb.dart'
    as wkt;

import '../domain/domain.dart';
import 'generated/humanitl/v1/common.pbenum.dart' as pb;
import 'generated/humanitl/v1/humanitl.pb.dart' as pb;
import 'generated/humanitl/v1/rules.pb.dart' as pb;

/// Member `wire - 1` of [values], or null for `0` and unknown values.
T? enumFromWire<T>(List<T> values, int wire) =>
    wire >= 1 && wire <= values.length ? values[wire - 1] : null;

/// The wire number of [member]: its index plus one.
int enumToWire<T extends Enum>(T member) => member.index + 1;

DateTime _dateTime(wkt.Timestamp timestamp) =>
    timestamp.toDateTime(toLocal: true);

wkt.Timestamp _timestamp(DateTime dateTime) =>
    wkt.Timestamp.fromDateTime(dateTime.toUtc());

Duration _duration(wkt.Duration duration) => Duration(
  seconds: duration.seconds.toInt(),
  microseconds: duration.nanos ~/ 1000,
);

/// `Info` to [DaemonInfo].
extension InfoToDomain on pb.Info {
  /// The domain form.
  DaemonInfo toDomain() => DaemonInfo(
    daemonVersion: daemonVersion,
    protoMajor: protoMajor,
    protoMinor: protoMinor,
    capabilities: List<String>.unmodifiable(capabilities),
    sessionId: sessionId,
    intercept: hasIntercept() ? intercept.toDomain() : null,
  );
}

/// `Severity` to [Severity].
extension SeverityToDomain on pb.Severity {
  /// The domain form; unknown values count as [Severity.error].
  Severity toDomain() => enumFromWire(Severity.values, value) ?? Severity.error;
}

/// `FixAction` to [FixAction].
extension FixActionToDomain on pb.FixAction {
  /// The domain form, or null when no action is set.
  FixAction? toDomain() => switch (whichAction()) {
    pb.FixAction_Action.setEnv => FixAction.setEnv(
      key: setEnv.key,
      value: setEnv.value,
    ),
    pb.FixAction_Action.addRule => FixAction.addRule(rule: addRule.toDomain()),
    pb.FixAction_Action.installService => const FixAction.installService(),
    // A daemon before 1.50 sent an empty `ChangeSetting` for a field the
    // person fills in; it reads as the `EditSetting` of today (HUM-507).
    pb.FixAction_Action.changeSetting when changeSetting.value.isEmpty =>
      FixAction.editSetting(key: changeSetting.key),
    pb.FixAction_Action.changeSetting => FixAction.changeSetting(
      key: changeSetting.key,
      value: changeSetting.value,
    ),
    pb.FixAction_Action.editSetting => FixAction.editSetting(
      key: editSetting.key,
    ),
    pb.FixAction_Action.copyCommand => FixAction.copyCommand(
      command: copyCommand,
    ),
    pb.FixAction_Action.openUrl => FixAction.openUrl(url: openUrl),
    pb.FixAction_Action.remountReadOnly => FixAction.remountReadOnly(
      path: remountReadOnly,
    ),
    pb.FixAction_Action.notSet => null,
  };
}

/// `Diagnostic` to [Diagnostic].
extension DiagnosticToDomain on pb.Diagnostic {
  /// The domain form.
  Diagnostic toDomain() => Diagnostic(
    code: code,
    severity: severity.toDomain(),
    title: title,
    why: why,
    fix: hasFix() ? fix.toDomain() : null,
    docsUrl: docsUrl.isEmpty ? null : docsUrl,
  );
}

/// `Authority` to [Authority].
extension AuthorityToDomain on pb.Authority {
  /// The domain form.
  Authority toDomain() => Authority(
    host: host,
    port: port,
    isIpLiteral: isIpLiteral,
    displayHost: displayHost,
  );
}

/// `Header` to [Header].
extension HeaderToDomain on pb.Header {
  /// The domain form.
  Header toDomain() => Header(
    name: name,
    value: List<int>.unmodifiable(value),
    hiddenLength: hiddenLength.toInt(),
    hiddenUnusual: hiddenUnusual,
  );
}

/// `BodyRef` to [BodyRef].
extension BodyRefToDomain on pb.BodyRef {
  /// The domain form.
  BodyRef toDomain() => BodyRef(
    sha256: List<int>.unmodifiable(sha256),
    size: size.toInt(),
    truncated: truncated,
    contentType: contentType,
    contentEncoding: contentEncoding,
    decoded: decoded,
  );
}

/// [BodyRef] to `BodyRef`.
extension BodyRefToProto on BodyRef {
  /// The wire form.
  pb.BodyRef toProto() => pb.BodyRef()
    ..sha256 = sha256
    ..size = Int64(size)
    ..truncated = truncated
    ..contentType = contentType
    ..contentEncoding = contentEncoding
    ..decoded = decoded;
}

/// `HttpRequest` to [HttpRequest].
extension HttpRequestToDomain on pb.HttpRequest {
  /// The domain form. An unknown method is [Method.other] with the raw
  /// token kept; an unknown scheme counts as [Scheme.https].
  HttpRequest toDomain() => HttpRequest(
    method: enumFromWire(Method.values, method.value) ?? Method.other,
    methodRaw: methodRaw,
    scheme: enumFromWire(Scheme.values, scheme.value) ?? Scheme.https,
    authority: authority.toDomain(),
    pathAndQuery: pathAndQuery,
    headers: List<Header>.unmodifiable(headers.map((h) => h.toDomain())),
    body: body.toDomain(),
    version: version,
  );
}

/// `HttpResponseHead` to [HttpResponseHead].
extension ResponseHeadToDomain on pb.HttpResponseHead {
  /// The domain form.
  HttpResponseHead toDomain() => HttpResponseHead(
    status: status,
    headers: List<Header>.unmodifiable(headers.map((h) => h.toDomain())),
    version: version,
  );
}

/// `Finding` to [Finding].
extension FindingToDomain on pb.Finding {
  /// The domain form. Unknown locations count as the body, unknown tiers as
  /// [FindingTier.regex].
  Finding toDomain() => Finding(
    kind: kind,
    location:
        enumFromWire(FindingLocation.values, location.value) ??
        FindingLocation.body,
    headerName: headerName,
    spanStart: spanStart.toInt(),
    spanEnd: spanEnd.toInt(),
    tier: enumFromWire(FindingTier.values, tier.value) ?? FindingTier.regex,
    valueHash: List<int>.unmodifiable(valueHash),
    displayPrefix: displayPrefix,
    resolved: resolved,
  );
}

/// `DomainInfo` to [DomainInfo].
extension DomainInfoToDomain on pb.DomainInfo {
  /// The domain form.
  DomainInfo toDomain() => DomainInfo(
    apex: apex,
    catalogId: catalogId,
    trancoRank: trancoRank,
    firstSeen: hasFirstSeen() ? _dateTime(firstSeen) : null,
    seenCount: seenCount,
  );
}

/// `FlowSummary` to [Flow].
extension FlowSummaryToDomain on pb.FlowSummary {
  /// The domain form. An unknown state counts as [FlowState.received], which
  /// is the one state that never triggers an action in the UI.
  Flow toDomain() => Flow(
    id: FlowId(flowId),
    sessionId: SessionId(sessionId),
    receivedAt: hasReceivedAt()
        ? _dateTime(receivedAt)
        : DateTime.fromMillisecondsSinceEpoch(0),
    method: enumFromWire(Method.values, method.value) ?? Method.other,
    methodRaw: methodRaw,
    scheme: enumFromWire(Scheme.values, scheme.value) ?? Scheme.https,
    authority: authority.toDomain(),
    // What the daemon says, or the empty string: a missing field means "the
    // daemon does not know", and the client never derives one (HUM-091).
    apex: apex,
    // The service the daemon's catalog named, or the empty string: the client
    // never works one out from the host (HUM-094).
    catalogId: catalogId,
    path: path,
    state: enumFromWire(FlowState.values, state.value) ?? FlowState.received,
    decision: enumFromWire(DecisionKind.values, decision.value),
    decisionSource: enumFromWire(DecisionSource.values, decisionSource.value),
    blockReason: enumFromWire(BlockReason.values, blockReason.value),
    // What the person wrote to the agent, already cleaned by the daemon; the
    // empty string means there is no note (HUM-117).
    decisionNote: decisionNote,
    // Absent means "nothing left or nobody counted", never zero (HUM-160).
    unresolvedFindings: hasUnresolvedFindings() ? unresolvedFindings : null,
    // The hard block, as the daemon announced it on the flow (HUM-159);
    // absent means no lock was announced, never that sending is allowed.
    sendRefusal: hasSendRefusal() ? sendRefusal.toDomain() : null,
    ruleId: ruleId.isEmpty ? null : RuleId(ruleId),
    status: status,
    requestSize: requestSize.toInt(),
    responseSize: responseSize.toInt(),
    duration: hasDuration() ? _duration(duration) : null,
    findingCount: findingCount,
    edited: edited,
    passthrough: passthrough,
    meta: meta,
    deadline: hasDeadline() ? _dateTime(deadline) : null,
    originTool: originTool,
    upstreamError: enumFromWire(UpstreamError.values, upstreamError.value),
  );
}

/// `FlowDetail` to [FlowDetail].
extension FlowDetailToDomain on pb.FlowDetail {
  /// The domain form.
  FlowDetail toDomain() => FlowDetail(
    summary: summary.toDomain(),
    request: hasRequest() ? request.toDomain() : null,
    editedRequest: hasEditedRequest() ? editedRequest.toDomain() : null,
    response: hasResponse() ? response.toDomain() : null,
    responseBody: hasResponseBody() ? responseBody.toDomain() : null,
    findings: List<Finding>.unmodifiable(findings.map((f) => f.toDomain())),
    diagnostics: List<Diagnostic>.unmodifiable(
      diagnostics.map((d) => d.toDomain()),
    ),
    domain: hasDomain() ? domain.toDomain() : null,
    bodyPreview: bodyPreview,
  );
}

/// `FlowPage` to [FlowPage].
extension FlowPageToDomain on pb.FlowPage {
  /// The domain form.
  FlowPage toDomain() => FlowPage(
    flows: List<Flow>.unmodifiable(flows.map((f) => f.toDomain())),
    nextCursor: nextCursor,
    total: total.toInt(),
    capped: capped,
  );
}

/// [FlowFilter] to `ListFlowsRequest`.
extension FlowFilterToProto on FlowFilter {
  /// The wire form with paging.
  pb.ListFlowsRequest toProto({required int limit, String? cursor}) =>
      pb.ListFlowsRequest()
        ..filter = query
        ..sinceFlowId = since?.value ?? ''
        ..cursor = cursor ?? ''
        ..limit = limit
        ..orderBy = orderBy
        ..includePassthrough = includePassthrough;
}

/// `FlowEvent` to [FlowEvent].
extension FlowEventToDomain on pb.FlowEvent {
  /// The domain form, or null for an event this client does not know.
  FlowEvent? toDomain() {
    final DateTime when = hasAt()
        ? _dateTime(at)
        : DateTime.fromMillisecondsSinceEpoch(0);
    return switch (whichEvent()) {
      pb.FlowEvent_Event.received => FlowEvent.received(
        at: when,
        flow: received.summary.toDomain(),
        domain: received.hasDomain() ? received.domain.toDomain() : null,
      ),
      pb.FlowEvent_Event.analyzed => FlowEvent.analyzed(
        at: when,
        flowId: FlowId(analyzed.flowId),
        findings: List<Finding>.unmodifiable(
          analyzed.findings.map((f) => f.toDomain()),
        ),
      ),
      pb.FlowEvent_Event.held => FlowEvent.held(
        at: when,
        flowId: FlowId(held.flowId),
        deadline: held.hasDeadline() ? _dateTime(held.deadline) : when,
        queueBytes: held.queueBytes.toInt(),
        queueCount: held.queueCount,
      ),
      pb.FlowEvent_Event.decided => FlowEvent.decided(
        at: when,
        flowId: FlowId(decided.flowId),
        // An unknown kind is treated as a block: the safe reading of a
        // decision this client cannot interpret.
        kind:
            enumFromWire(DecisionKind.values, decided.kind.value) ??
            DecisionKind.block,
        source: enumFromWire(DecisionSource.values, decided.source.value),
        blockReason: enumFromWire(
          BlockReason.values,
          decided.blockReason.value,
        ),
        ruleId: decided.ruleId.isEmpty ? null : RuleId(decided.ruleId),
        note: decided.note,
        // Absent means "nothing left or nobody counted", never zero (HUM-160).
        unresolvedFindings: decided.hasUnresolvedFindings()
            ? decided.unresolvedFindings
            : null,
      ),
      pb.FlowEvent_Event.forwarded => FlowEvent.forwarded(
        at: when,
        flowId: FlowId(forwarded.flowId),
      ),
      pb.FlowEvent_Event.responseHeaders => FlowEvent.responseHeaders(
        at: when,
        flowId: FlowId(responseHeaders.flowId),
        head: responseHeaders.head.toDomain(),
        streaming: responseHeaders.streaming,
      ),
      pb.FlowEvent_Event.responseChunk => FlowEvent.responseChunk(
        at: when,
        flowId: FlowId(responseChunk.flowId),
        bytesSoFar: responseChunk.bytesSoFar.toInt(),
      ),
      pb.FlowEvent_Event.recorded => FlowEvent.recorded(
        at: when,
        flowId: FlowId(recorded.flowId),
      ),
      pb.FlowEvent_Event.timedOut => FlowEvent.timedOut(
        at: when,
        flowId: FlowId(timedOut.flowId),
      ),
      pb.FlowEvent_Event.lagged => FlowEvent.lagged(
        at: when,
        dropped: lagged.dropped.toInt(),
      ),
      pb.FlowEvent_Event.diagnostic => FlowEvent.diagnostic(
        at: when,
        diagnostic: diagnostic.toDomain(),
      ),
      // Ein Befund, der zu genau einem Fluss gehört (Feld 16). Die Kennung
      // reist mit: Sie ist der einzige Weg, einen Befund an die Anfrage zu
      // hängen, die gerade gescheitert ist, und ein Befund, der irgendwo
      // allgemein steht, erklärt diese Anfrage nicht.
      //
      // Ein leeres Feld bleibt null. Der ganze Sinn der Kennung ist die
      // Unterscheidung „gehört zu einem Fluss" von „gehört zur Sitzung", und
      // die läuft über null; ein `FlowId('')` wäre ein Fluss, den es nicht
      // gibt, und eine Ansicht spränge später in leere Details.
      pb.FlowEvent_Event.flowDiagnostic => FlowEvent.diagnostic(
        at: when,
        diagnostic: flowDiagnostic.diagnostic.toDomain(),
        flowId: flowDiagnostic.flowId.isEmpty
            ? null
            : FlowId(flowDiagnostic.flowId),
      ),
      pb.FlowEvent_Event.rulesChanged => FlowEvent.rulesChanged(
        at: when,
        revision: rulesChanged.revision.toInt(),
      ),
      pb.FlowEvent_Event.agentAsk => FlowEvent.agentAsk(
        at: when,
        askId: agentAsk.askId,
        text: agentAsk.text,
        suggestedHost: agentAsk.suggestedHost,
        suggestedPath: agentAsk.suggestedPath,
      ),
      pb.FlowEvent_Event.failed => FlowEvent.failed(
        at: when,
        flowId: FlowId(failed.flowId),
        // An unknown error counts as a connect failure.
        error:
            enumFromWire(UpstreamError.values, failed.error.value) ??
            UpstreamError.connect,
        resolvedIp: failed.resolvedIp,
      ),
      pb.FlowEvent_Event.intercept => FlowEvent.interceptChanged(
        at: when,
        status: intercept.status.toDomain(),
      ),
      pb.FlowEvent_Event.configChanged => FlowEvent.configChanged(
        at: when,
        keys: List<String>.unmodifiable(configChanged.keys),
        projectId: configChanged.projectId,
      ),
      pb.FlowEvent_Event.openInApp => FlowEvent.openInApp(
        at: when,
        path: openInApp.path,
      ),
      pb.FlowEvent_Event.notSet => null,
    };
  }
}

/// `InterceptStatus` to [InterceptStatus] (HUM-407).
extension InterceptStatusToDomain on pb.InterceptStatus {
  /// The domain form; a start time only travels with a pause.
  InterceptStatus toDomain() => InterceptStatus(
    paused: paused,
    pausedSince: paused && hasPausedSince() ? _dateTime(pausedSince) : null,
    revision: revision.toInt(),
    instance: instance,
  );
}

/// `SandboxBackendList` to [SandboxBackendList] (HUM-432).
extension SandboxBackendListToDomain on pb.SandboxBackendList {
  /// The domain form.
  SandboxBackendList toDomain() => SandboxBackendList(
    minIsolation: enumFromWire(IsolationLevel.values, minIsolation.value),
    // Leer bei einem Daemon vor 1.38 (HUM-440).
    autoBackend: autoBackend.isEmpty ? null : autoBackend,
    backends: List<SandboxBackendInfo>.unmodifiable(
      backends.map(
        (pb.SandboxBackend b) => SandboxBackendInfo(
          name: b.name,
          isolation: enumFromWire(
            IsolationLevel.values,
            b.isolationLevel.value,
          ),
          available: b.available,
          selected: b.selected,
          diagnostics: List<Diagnostic>.unmodifiable(
            b.diagnostics.map((d) => d.toDomain()),
          ),
        ),
      ),
    ),
  );
}

/// `RuleMatcher` to [RuleMatcher].
extension RuleMatcherToDomain on pb.RuleMatcher {
  /// The domain form. Unknown methods are dropped from the list.
  RuleMatcher toDomain() => RuleMatcher(
    host: host,
    methods: List<Method>.unmodifiable(
      methods.map((m) => enumFromWire(Method.values, m.value)).nonNulls,
    ),
    path: path,
    scheme: enumFromWire(Scheme.values, scheme.value),
    port: port,
    upgrade: enumFromWire(Upgrade.values, upgrade.value),
    pathPrefixes: List<String>.unmodifiable(pathPrefixes),
  );
}

/// [RuleMatcher] to `RuleMatcher`.
extension RuleMatcherToProto on RuleMatcher {
  /// The wire form.
  pb.RuleMatcher toProto() {
    final pb.RuleMatcher out = pb.RuleMatcher()
      ..host = host
      ..path = path
      ..port = port;
    out.methods.addAll(methods.map((m) => pb.Method.valueOf(enumToWire(m))!));
    // Without this line every rule the screen changes goes back without its
    // prefixes, and the daemon reads an empty list as "any path" (HUM-205).
    out.pathPrefixes.addAll(pathPrefixes);
    final Scheme? scheme = this.scheme;
    if (scheme != null) {
      out.scheme = pb.Scheme.valueOf(enumToWire(scheme))!;
    }
    final Upgrade? upgrade = this.upgrade;
    if (upgrade != null) {
      out.upgrade = pb.Upgrade.valueOf(enumToWire(upgrade))!;
    }
    return out;
  }
}

/// `RuleExpiry` to [RuleExpiry].
extension RuleExpiryToDomain on pb.RuleExpiry {
  /// The domain form; an unset expiry counts as the session.
  RuleExpiry toDomain() => switch (whichExpiry()) {
    pb.RuleExpiry_Expiry.never => const RuleExpiry.never(),
    pb.RuleExpiry_Expiry.session => const RuleExpiry.session(),
    pb.RuleExpiry_Expiry.at => RuleExpiry.at(at: _dateTime(at)),
    pb.RuleExpiry_Expiry.notSet => const RuleExpiry.session(),
  };
}

/// [RuleExpiry] to `RuleExpiry`.
extension RuleExpiryToProto on RuleExpiry {
  /// The wire form.
  pb.RuleExpiry toProto() => switch (this) {
    RuleExpiryNever() => pb.RuleExpiry()..never = wkt.Empty(),
    RuleExpirySession() => pb.RuleExpiry()..session = wkt.Empty(),
    RuleExpiryAt(:final at) => pb.RuleExpiry()..at = _timestamp(at),
  };
}

/// `Rule` to [Rule].
extension RuleToDomain on pb.Rule {
  /// The domain form. An unknown action counts as `ask`, the safe default.
  Rule toDomain() => Rule(
    id: ruleId.isEmpty ? null : RuleId(ruleId),
    action: enumFromWire(RuleAction.values, action.value) ?? RuleAction.ask,
    matcher: matcher.toDomain(),
    expires: expires.toDomain(),
    stream: stream,
    createdFrom: createdFromFlowId.isEmpty ? null : FlowId(createdFromFlowId),
    bundled: bundled,
    disabled: disabled,
    note: note.isEmpty ? null : note,
    createdAt: hasCreatedAt() ? _dateTime(createdAt) : null,
    position: position,
    hitCount: hitCount.toInt(),
    allowPrivate: allowPrivate,
    passthroughLlm: passthroughLlm,
  );
}

/// [Rule] to `Rule`.
extension RuleToProto on Rule {
  /// The wire form.
  pb.Rule toProto() {
    final pb.Rule out = pb.Rule()
      ..ruleId = id?.value ?? ''
      ..action = pb.RuleAction.valueOf(enumToWire(action))!
      ..matcher = matcher.toProto()
      ..expires = expires.toProto()
      ..stream = stream
      ..createdFromFlowId = createdFrom?.value ?? ''
      ..bundled = bundled
      // Symmetric like `bundled`: the daemon ignores the field in a request,
      // but a rule that goes through `toProto()` on its way to a dry run or
      // back into the editor must not lose what it stands for (HUM-105).
      ..disabled = disabled
      ..note = note ?? ''
      ..position = position
      ..hitCount = Int64(hitCount)
      ..allowPrivate = allowPrivate
      // Symmetric for the same reason as `disabled`; the daemon ignores it in
      // a request (HUM-205).
      ..passthroughLlm = passthroughLlm;
    final DateTime? created = createdAt;
    if (created != null) {
      out.createdAt = _timestamp(created);
    }
    return out;
  }
}

/// [EditedRequest] to `EditedRequest`.
extension EditedRequestToProto on EditedRequest {
  /// The wire form.
  pb.EditedRequest toProto() {
    final pb.EditedRequest out = pb.EditedRequest()
      ..method = pb.Method.valueOf(enumToWire(method))!
      ..methodRaw = methodRaw
      ..url = url
      ..body = body;
    out.headers.addAll(
      headers.map(
        (h) => pb.Header()
          ..name = h.name
          ..value = h.value,
      ),
    );
    return out;
  }
}

/// [Decision] to `DecideRequest`.
extension DecisionToProto on Decision {
  /// The wire form for [flowId], with the optional rule to create first.
  pb.DecideRequest toProto(FlowId flowId, {Rule? remember}) {
    final pb.DecideRequest out = pb.DecideRequest()..flowIds.add(flowId.value);
    switch (this) {
      case DecisionAllow(:final List<int> acknowledgedFindings):
        out.allow = wkt.Empty();
        out.acknowledgedFindings.addAll(acknowledgedFindings);
      case DecisionAllowEdited(:final request):
        out.allowEdited = request.toProto();
      case DecisionBlock(:final note):
        out.block = pb.DecideRequest_Block()..note = note ?? '';
      case DecisionTimedOut():
        // A client never sends a timeout; the daemon's clock does. Sending
        // one is a programming error, not a wire case.
        throw ArgumentError.value(this, 'decision', 'not sendable');
    }
    if (remember != null) {
      out.remember = remember.toProto();
    }
    return out;
  }
}

/// `SandboxState` to [SandboxState].
extension SandboxStateToDomain on pb.SandboxState {
  /// The domain form; an unknown value counts as [SandboxState.stopped].
  ///
  /// Stopped is the least harmful guess: it never claims a sandbox is up, and
  /// it leaves the start control enabled rather than a stop that stops
  /// nothing.
  SandboxState toDomain() =>
      enumFromWire(SandboxState.values, value) ?? SandboxState.stopped;
}

/// `MountMode` to [MountMode].
extension MountModeToDomain on pb.MountMode {
  /// The domain form; an unknown value counts as [MountMode.ro].
  ///
  /// A mount from a newer daemon is still a mount and belongs in the table;
  /// read-only is the narrower of the two bind modes, so an unknown one is
  /// never shown as writable.
  MountMode toDomain() => enumFromWire(MountMode.values, value) ?? MountMode.ro;
}

/// `ValueOrigin` to [ValueOrigin].
extension ValueOriginToDomain on pb.ValueOrigin {
  /// The domain form; an unknown origin counts as [ValueOrigin.profile].
  ValueOrigin toDomain() =>
      enumFromWire(ValueOrigin.values, value) ?? ValueOrigin.profile;
}

/// `Mount` to [MountEntry].
extension MountToDomain on pb.Mount {
  /// The domain form.
  MountEntry toDomain() => MountEntry(
    dst: dst,
    src: src,
    mode: mode.toDomain(),
    origin: origin.toDomain(),
    linkTarget: linkTarget,
    profilePath: profilePath,
  );
}

/// `EnvVar` to [EnvEntry].
extension EnvVarToDomain on pb.EnvVar {
  /// The domain form. A withheld value arrives empty and stays that way.
  EnvEntry toDomain() => EnvEntry(
    key: key,
    value: value,
    origin: origin.toDomain(),
    withheld: withheld,
  );
}

/// `IsolationCheck` to [IsolationCheck].
extension IsolationCheckToDomain on pb.IsolationCheck {
  /// The domain form, or null for an unknown guarantee.
  ///
  /// Null and not a default: a guarantee this build does not know is not one
  /// of the three it draws, and putting it on one of their lines would attach
  /// the wrong evidence to the wrong sentence.
  IsolationCheck? toDomain() => enumFromWire(IsolationCheck.values, value);
}

/// `CheckResult` to [IsolationCheckResult].
extension CheckResultToDomain on pb.CheckResult {
  /// The domain form, or null when the guarantee is not one of the three.
  IsolationCheckResult? toDomain() {
    // `check_1`: the generated name of field `check`, which the protobuf
    // runtime renames because `GeneratedMessage` already has a `check`.
    final IsolationCheck? which = check_1.toDomain();
    if (which == null) {
      return null;
    }
    return IsolationCheckResult(
      check: which,
      passed: passed,
      evidence: evidence,
      diagnostic: hasDiagnostic() ? diagnostic.toDomain() : null,
    );
  }
}

/// `SandboxEvent.Status` to [SandboxStatus].
extension SandboxStatusToDomain on pb.SandboxEvent_Status {
  /// The domain form, without the diagnostics of an operation: those arrive
  /// as their own events and are collected by the provider that reads the
  /// stream. The one finding the snapshot does carry is [SandboxStatus.llmDiagnostic].
  SandboxStatus toDomain() => SandboxStatus(
    state: state.toDomain(),
    sessionId: sessionId.isEmpty ? null : SessionId(sessionId),
    sandboxId: sandboxId.isEmpty ? null : SandboxId(sandboxId),
    startedAt: hasStartedAt() ? _dateTime(startedAt) : null,
    profile: profile,
    backend: backend,
    isolationLevel: enumFromWire(IsolationLevel.values, isolationLevel.value),
    llmEndpoint: llmEndpoint,
    workDirHost: workDir.isEmpty ? null : workDir,
    workMode: WorkMode.fromWire(workMode),
    mounts: List<MountEntry>.unmodifiable(
      mounts.map((pb.Mount mount) => mount.toDomain()),
    ),
    env: List<EnvEntry>.unmodifiable(
      env.map((pb.EnvVar entry) => entry.toDomain()),
    ),
    argvPreview: argvPreview,
    policyText: policyText,
    agentRunning: agentRunning,
    refusals: hasRefusals() ? refusals.toDomain() : null,
    llmDiagnostic: hasLlm() ? llm.toDomain() : null,
    effectiveSandboxMode: sandboxMode.isEmpty
        ? null
        : SandboxMode.fromWire(sandboxMode),
    sandboxModeNotice: hasSandboxModeNotice()
        ? sandboxModeNotice.toDomain()
        : null,
    llmServer: hasLlmServer() ? llmServer.toDomain() : null,
    egress: hasEgress() ? egress.toDomain() : null,
    askMode: askMode.isEmpty ? null : askMode,
    cloudInference: hasCloudInference() ? cloudInference.toDomain() : null,
  );
}

/// `CloudInference` to [CloudInference] (HUM-516).
extension CloudInferenceToDomain on pb.CloudInference {
  /// The domain form.
  CloudInference toDomain() => CloudInference(
    agent: agent,
    provider: provider,
    acknowledged: acknowledged,
    notice: hasNotice() ? notice.toDomain() : null,
  );
}

/// `EgressRoute` to [EgressRoute] (HUM-511).
extension EgressRouteToDomain on pb.EgressRoute {
  /// The domain form.
  EgressRoute toDomain() => EgressRoute(proxy: proxy, resolve: resolve);
}

/// `EgressStatus` to [EgressStatus] (HUM-511).
extension EgressStatusToDomain on pb.EgressStatus {
  /// The domain form; it has no field for the credentials.
  EgressStatus toDomain() => EgressStatus(
    configured: hasConfigured() ? configured.toDomain() : EgressRoute.direct,
    active: hasActive() ? active.toDomain() : EgressRoute.direct,
    proxyCa: proxyCa,
    authSet: authSet,
    authRef: authRef,
    checkTarget: checkTarget,
    reachable: reachable,
    diagnostics: List<Diagnostic>.unmodifiable(
      diagnostics.map((pb.Diagnostic d) => d.toDomain()),
    ),
  );
}

/// `LlmServerChoice` to [LlmServerChoice] (HUM-400).
extension LlmServerChoiceToDomain on pb.LlmServerChoice {
  /// The domain form. A source this build does not know reads as
  /// [LlmServerSource.unknown], so the badge still names the server.
  LlmServerChoice toDomain() => LlmServerChoice(
    name: name,
    source: switch (source) {
      pb.LlmServerChoice_Source.SOURCE_RUN => LlmServerSource.run,
      pb.LlmServerChoice_Source.SOURCE_PROJECT => LlmServerSource.project,
      pb.LlmServerChoice_Source.SOURCE_PROFILE => LlmServerSource.profile,
      pb.LlmServerChoice_Source.SOURCE_DEFAULT => LlmServerSource.active,
      _ => LlmServerSource.unknown,
    },
    detail: detail,
    refusal: hasRefusal() ? refusal.toDomain() : null,
    unconfirmed: hasUnconfirmed() ? unconfirmed.toDomain() : null,
    projectDir: projectDir,
    projectPath: projectPath,
  );
}

/// `SandboxEvent.Refusals` to [SandboxRefusals] (HUM-138).
extension SandboxRefusalsToDomain on pb.SandboxEvent_Refusals {
  /// The domain form. An entry with a reason this build does not know keeps
  /// its count under [SandboxRefusalReason.unknown]: dropping it would make the
  /// total smaller than what the daemon counted.
  SandboxRefusals toDomain() => SandboxRefusals(
    reporting: switch (reporting) {
      pb.RefusalReporting.REFUSAL_REPORTING_ON => SandboxRefusalReporting.on,
      pb.RefusalReporting.REFUSAL_REPORTING_OFF => SandboxRefusalReporting.off,
      _ => SandboxRefusalReporting.unknown,
    },
    offReason: offReason,
    entries: List<SandboxRefusal>.unmodifiable(
      entries.map(
        (pb.SandboxEvent_Refusal entry) => SandboxRefusal(
          syscall: entry.syscall,
          family: entry.family,
          socketType: entry.socketType,
          reason: switch (entry.reason) {
            pb.RefusalReason.REFUSAL_REASON_FAMILY =>
              SandboxRefusalReason.family,
            pb.RefusalReason.REFUSAL_REASON_TYPE => SandboxRefusalReason.type,
            pb.RefusalReason.REFUSAL_REASON_OVERFLOW =>
              SandboxRefusalReason.overflow,
            _ => SandboxRefusalReason.unknown,
          },
          count: entry.count.toInt(),
          firstAt: entry.hasFirstAt() ? _dateTime(entry.firstAt) : null,
          lastAt: entry.hasLastAt() ? _dateTime(entry.lastAt) : null,
        ),
      ),
    ),
  );
}

/// `DisposableChange` to [DisposableChange] (HUM-351).
extension DisposableChangeToDomain on pb.DisposableChange {
  /// The domain form. A kind this build does not know becomes
  /// [DisposableChangeKind.unknown]: the row stays, with its path, its id
  /// and the daemon's sentences, and only the word for the kind is missing.
  DisposableChange toDomain() => DisposableChange(
    id: id,
    path: path,
    mangled: mangled,
    kind:
        enumFromWire(DisposableChangeKind.values, kind.value) ??
        DisposableChangeKind.unknown,
    entry: entry,
    size: size.toInt(),
    mode: mode,
    sha256: sha256,
    symlinkTarget: symlinkTarget,
    diff: diff,
    binary: binary,
    conflict: conflict,
    refused: refused,
    strippedBits: strippedBits,
    hardlinked: hardlinked,
  );
}

/// `DisposableChanges` to [DisposableChanges] (HUM-351).
extension DisposableChangesToDomain on pb.DisposableChanges {
  /// The domain form, in the daemon's order (sorted by path).
  DisposableChanges toDomain() => DisposableChanges(
    sandboxId: sandboxId,
    workDir: workDir,
    changes: List<DisposableChange>.unmodifiable(
      changes.map((pb.DisposableChange change) => change.toDomain()),
    ),
    truncated: truncated,
  );
}

/// `DisposableOutcome` to [DisposableOutcome] (HUM-351).
extension DisposableOutcomeToDomain on pb.DisposableOutcome {
  /// The domain form.
  DisposableOutcome toDomain() => DisposableOutcome(
    sandboxId: sandboxId,
    outcome: DisposableOutcomeKind.fromWire(outcome),
    applied: List<String>.unmodifiable(applied),
    discarded: List<String>.unmodifiable(discarded),
  );
}

/// [TerminalCommand] to `TerminalInput` (HUM-042).
extension TerminalCommandToProto on TerminalCommand {
  /// The wire form of one message to the terminal.
  pb.TerminalInput toProto() => switch (this) {
    final TerminalOpen open => pb.TerminalInput(
      open: pb.TerminalInput_Open(
        sandboxId: open.sandboxId,
        cols: open.cols,
        rows: open.rows,
        readOnly: open.readOnly,
        shellId: open.shellId,
      ),
    ),
    final TerminalKeys keys => pb.TerminalInput(data: keys.bytes),
    final TerminalResize resize => pb.TerminalInput(
      resize: pb.TerminalInput_Resize(cols: resize.cols, rows: resize.rows),
    ),
    TerminalDetach() => pb.TerminalInput(close: wkt.Empty()),
  };
}

/// `ExecResponse` to [ShellStarted] (HUM-299, HUM-314).
extension ExecResponseToDomain on pb.ExecResponse {
  /// The shell the daemon started.
  ShellStarted toDomain() => ShellStarted(
    shellId: shellId,
    sandboxId: sandboxId,
    command: List<String>.unmodifiable(command),
  );
}

/// `TerminalOutput` to [TerminalFrame] (HUM-042).
extension TerminalOutputToDomain on pb.TerminalOutput {
  /// The domain form, or null for a variant this version does not know: a
  /// newer daemon may send one, and a terminal that went blank at the first
  /// unknown frame would lose a session over a field it does not need.
  TerminalFrame? toDomain() => switch (whichOutput()) {
    pb.TerminalOutput_Output.data => TerminalOutput(Uint8List.fromList(data)),
    pb.TerminalOutput_Output.resize => TerminalGeometry(
      cols: resize.cols,
      rows: resize.rows,
    ),
    pb.TerminalOutput_Output.diagnostic => TerminalFinding(
      diagnostic.toDomain(),
    ),
    pb.TerminalOutput_Output.exit => TerminalExit(exit.code),
    // The line the daemon writes when one of the agent's requests waits for a
    // person. This side has its own place for it -- the strip above the
    // terminal, fed by the flow events -- so the emulator never sees these
    // bytes: a full-screen TUI would be painted over by them (HUM-042).
    pb.TerminalOutput_Output.notice => null,
    pb.TerminalOutput_Output.notSet => null,
  };
}

/// `CheckStatus` to [DoctorStatus] (HUM-075).
///
/// Not [enumFromWire]: the domain enum starts with [DoctorStatus.unknown] on
/// purpose, so `CHECK_STATUS_UNSPECIFIED` and every value a newer daemon may
/// invent land there. Folding an unknown status into [DoctorStatus.ok] would
/// be the one lie this whole check is built against (CONVENTIONS 4.13).
extension CheckStatusToDomain on pb.CheckStatus {
  /// The domain form.
  DoctorStatus toDomain() => switch (this) {
    pb.CheckStatus.CHECK_STATUS_OK => DoctorStatus.ok,
    pb.CheckStatus.CHECK_STATUS_WARN => DoctorStatus.warn,
    pb.CheckStatus.CHECK_STATUS_FAIL => DoctorStatus.fail,
    _ => DoctorStatus.unknown,
  };
}

/// `DoctorCheck` to [DoctorCheck].
extension DoctorCheckToDomain on pb.DoctorCheck {
  /// The domain form.
  DoctorCheck toDomain() => DoctorCheck(
    id: id,
    status: status.toDomain(),
    evidence: evidence,
    diagnostic: hasDiagnostic() ? diagnostic.toDomain() : null,
  );
}

/// `DoctorReport` to [DoctorReport].
extension DoctorReportToDomain on pb.DoctorReport {
  /// The domain form, in the order the daemon sent it.
  ///
  /// The order is the display order and part of the contract; it is never
  /// sorted here. A line this build does not know by name stays in the list:
  /// a daemon that grows a twelfth check must be able to show it.
  DoctorReport toDomain() => DoctorReport(
    checks: List<DoctorCheck>.unmodifiable(
      checks.map((pb.DoctorCheck check) => check.toDomain()),
    ),
    backends: List<DoctorBackendGroup>.unmodifiable(
      backends.map((pb.DoctorBackend group) => group.toDomain()),
    ),
  );
}

/// `DoctorBackend` to [DoctorBackendGroup] (HUM-436).
extension DoctorBackendToDomain on pb.DoctorBackend {
  /// The domain form, its lines in the order the daemon sent them.
  DoctorBackendGroup toDomain() => DoctorBackendGroup(
    name: name,
    stage: stage,
    selected: selected,
    checks: List<DoctorCheck>.unmodifiable(
      checks.map((pb.DoctorCheck check) => check.toDomain()),
    ),
  );
}

/// `LlmProduct` to [LlmFlavor].
extension LlmProductToDomain on pb.LlmProduct {
  /// The domain form; an unspecified or unknown product is
  /// [LlmFlavor.unknown], which claims nothing about the API.
  LlmFlavor toDomain() => switch (this) {
    pb.LlmProduct.LLM_PRODUCT_OLLAMA => LlmFlavor.ollama,
    pb.LlmProduct.LLM_PRODUCT_OPENAI_COMPATIBLE => LlmFlavor.openAiCompatible,
    _ => LlmFlavor.unknown,
  };
}

/// `DiscoverResult` to [LlmServer] (HUM-076).
extension DiscoverResultToDomain on pb.DiscoverResult {
  /// The domain form of one server the search found.
  ///
  /// The host stays the string the daemon sent. It is an address the search
  /// itself picked from the local network, never a name somebody typed, and
  /// parsing it here would only add a second opinion about a value that
  /// already has one.
  LlmServer toDomain() => LlmServer(
    host: host,
    port: port,
    flavor: product.toDomain(),
    models: List<String>.unmodifiable(models),
    latencyMs: latencyMs,
    authRequired: authRequired,
  );
}

/// `ProbeLlmResponse` to [LlmProbe] (HUM-039).
extension ProbeLlmResponseToDomain on pb.ProbeLlmResponse {
  /// The domain form for the endpoint that was asked.
  ///
  /// The endpoint travels alongside because the answer does not carry it: a
  /// result shown next to a field somebody has edited meanwhile would
  /// otherwise claim to be about the text standing there now.
  LlmProbe toDomain(String endpoint) => LlmProbe(
    endpoint: endpoint,
    models: List<String>.unmodifiable(models),
    flavor: flavor.toDomain(),
    latencyMs: latencyMs,
    endpointIsPrivate: endpointIsPrivate,
    diagnostics: List<Diagnostic>.unmodifiable(
      diagnostics.map((pb.Diagnostic finding) => finding.toDomain()),
    ),
    keySent: keySent,
    answer: answer,
  );
}

/// `ConfigSnapshot` to [ConfigValues] (HUM-069).
extension ConfigSnapshotToDomain on pb.ConfigSnapshot {
  /// The domain form. A `values_json` that is not a JSON object becomes an
  /// empty map, and every getter of [ConfigValues] answers its default: a
  /// daemon that sends less must not take the form down.
  ConfigValues toDomain() {
    Map<String, Object?> parsed = const <String, Object?>{};
    if (valuesJson.isNotEmpty) {
      try {
        final Object? decoded = jsonDecode(valuesJson);
        if (decoded is Map<String, Object?>) {
          parsed = decoded;
        }
      } on FormatException {
        parsed = const <String, Object?>{};
      }
    }
    return ConfigValues(
      values: parsed,
      origins: <String, String>{
        for (final pb.FieldOrigin origin in origins) origin.key: origin.origin,
      },
      configPath: configPath,
      diagnostics: List<Diagnostic>.unmodifiable(
        diagnostics.map((pb.Diagnostic finding) => finding.toDomain()),
      ),
    );
  }
}

/// `LlmKeyStatus` to its domain form (HUM-140).
extension LlmKeyStatusToDomain on pb.LlmKeyStatus {
  /// The domain form; an unknown store reads as [LlmKeyStore.none].
  LlmKeyStatus toDomain() => LlmKeyStatus(
    set: set,
    store: switch (store) {
      pb.LlmKeyStore.LLM_KEY_STORE_SECRET_SERVICE => LlmKeyStore.secretService,
      pb.LlmKeyStore.LLM_KEY_STORE_FILE => LlmKeyStore.file,
      _ => LlmKeyStore.none,
    },
    keyRef: keyRef,
    diagnostics: List<Diagnostic>.unmodifiable(
      diagnostics.map((pb.Diagnostic finding) => finding.toDomain()),
    ),
  );
}

/// `LlmServerList` to its domain form (HUM-289).
extension LlmServerListToDomain on pb.LlmServerList {
  /// The domain form. No field of the wire carries a key, and neither does
  /// this one.
  SavedServers toDomain() => SavedServers(
    servers: List<SavedServer>.unmodifiable(
      servers.map(
        (pb.LlmServer server) => SavedServer(
          name: server.name,
          endpoint: server.endpoint,
          models: List<String>.unmodifiable(server.models),
          keyRef: server.keyRef,
          active: server.active,
          profiles: List<String>.unmodifiable(server.profiles),
          local: server.local,
        ),
      ),
    ),
    active: active,
    implicit: implicit,
    diagnostics: List<Diagnostic>.unmodifiable(
      diagnostics.map((pb.Diagnostic finding) => finding.toDomain()),
    ),
    profiles: List<ProfileUse>.unmodifiable(
      profiles.map(
        (pb.LlmProfileUse profile) => ProfileUse(
          name: profile.name,
          server: profile.server,
          builtin: profile.builtin,
          description: profile.description,
        ),
      ),
    ),
    project: hasProject() && project.dir.isNotEmpty
        ? ProjectUse(
            dir: project.dir,
            server: project.server,
            confirmed: project.confirmed,
            effectiveServer: project.effectiveServer,
            viaProfile: project.viaProfile,
          )
        : null,
  );
}

/// `UpdateStatus` (HUM-382).
extension UpdateStatusToDomain on pb.UpdateStatus {
  /// The domain status.
  UpdateStatus toDomain() => UpdateStatus(
    currentVersion: currentVersion,
    latestVersion: latestVersion,
    available: available,
    canApply: canApply,
    checkedAt: hasCheckedAt() ? _dateTime(checkedAt) : null,
    size: size.toInt(),
    notice: hasNotice() ? notice.toDomain() : null,
    method: enumFromWire(UpdateMethod.values, method.value),
    upgradeCommand: List<String>.unmodifiable(upgradeCommand),
  );
}

/// `UpdateEvent` (HUM-382); null for an arm this build does not know.
extension UpdateEventToDomain on pb.UpdateEvent {
  /// The domain event.
  UpdateEvent? toDomain() => switch (whichEvent()) {
    pb.UpdateEvent_Event.status => UpdateEventStatus(status.toDomain()),
    pb.UpdateEvent_Event.progress => UpdateEventProgress(
      UpdateProgress(
        stage: enumFromWire(UpdateStage.values, progress.stage.value),
        doneBytes: progress.doneBytes.toInt(),
        totalBytes: progress.totalBytes.toInt(),
      ),
    ),
    pb.UpdateEvent_Event.installed => UpdateEventInstalled(
      version: installed.version,
      appPath: installed.appPath,
    ),
    pb.UpdateEvent_Event.notSet => null,
  };
}

/// `SettingsCatalog` to [SettingsCatalog] (HUM-534).
extension SettingsCatalogToDomain on pb.SettingsCatalog {
  /// The domain form, entries in the order the daemon sent them.
  SettingsCatalog toDomain() => SettingsCatalog(
    language: language,
    categories: <SettingsCatalogCategory>[
      for (final pb.SettingsCategory category in categories)
        SettingsCatalogCategory(
          id: category.id,
          order: category.order,
          title: category.title,
        ),
    ],
    entries: <SettingsCatalogEntry>[
      for (final pb.SettingsEntry entry in entries) entry.toDomain(),
    ],
  );
}

/// `SettingsEntry` to [SettingsCatalogEntry] (HUM-534).
extension SettingsEntryToDomain on pb.SettingsEntry {
  /// The domain form; a lock only when the daemon sent one.
  SettingsCatalogEntry toDomain() => SettingsCatalogEntry(
    id: id,
    category: category,
    order: order,
    title: title,
    help: help,
    details: details,
    keywords: List<String>.unmodifiable(keywords),
    control: SettingControl.parse(control),
    choices: <SettingsChoice>[
      for (final pb.SettingsChoice choice in choices)
        SettingsChoice(value: choice.value, title: choice.title),
    ],
    nextSession: nextSession,
    tier: tier,
    client: client,
    origin: origin,
    lock: hasLock()
        ? SettingsLock(lockedBy: lock.lockedBy, reason: lock.reason)
        : null,
    inProjectChoice: inProjectChoice,
  );
}

/// [AgentsOp] to `AgentsRequest` (HUM-521).
extension AgentsOpToProto on AgentsOp {
  /// The request with exactly one operation.
  pb.AgentsRequest toProto() {
    final pb.AgentsRequest request = pb.AgentsRequest();
    pb.AgentsRequest_Maintain maintain() =>
        pb.AgentsRequest_Maintain(agent: agent, version: value);
    pb.AgentsRequest_Agent named() => pb.AgentsRequest_Agent(agent: agent);
    switch (kind) {
      case AgentsOpKind.status:
        request.status = pb.AgentsRequest_Status(checkVersions: checksVersions);
      case AgentsOpKind.setSource:
        request.setSource = pb.AgentsRequest_SetSource(
          agent: agent,
          source: value,
        );
      case AgentsOpKind.remove:
        request.remove = pb.AgentsRequest_Remove(agent: agent);
      case AgentsOpKind.install:
        request.install = maintain();
      case AgentsOpKind.update:
        request.update = maintain();
      case AgentsOpKind.login:
        request.login = pb.AgentsRequest_Maintain(agent: agent);
      case AgentsOpKind.config:
        request.config = pb.AgentsRequest_Maintain(agent: agent);
      case AgentsOpKind.configAccept:
        request.configAccept = pb.AgentsRequest_Agent(
          agent: agent,
          configProposal: value,
        );
      case AgentsOpKind.configDiscard:
        request.configDiscard = named();
      case AgentsOpKind.configShow:
        request.configShow = named();
      case AgentsOpKind.deliverCallback:
        request.deliverCallback = pb.AgentsRequest_Callback(
          agent: agent,
          url: value,
        );
      case AgentsOpKind.setEncryption:
        request.setEncryption = pb.AgentsRequest_SetEncryption(
          enabled: enabled,
        );
      case AgentsOpKind.cancel:
        request.cancel = named();
    }
    return request;
  }
}

/// `AgentConfigChange` to [AgentConfigChange] (HUM-521).
extension AgentConfigChangeToDomain on pb.AgentConfigChange {
  /// The domain form.
  AgentConfigChange toDomain() => AgentConfigChange(
    path: path,
    change: change,
    keys: List<String>.unmodifiable(keys),
    commandKeys: List<String>.unmodifiable(commandKeys),
    keysOmitted: keysOmitted,
    unchecked: unchecked,
    commandKeysOmitted: commandKeysOmitted,
  );
}

/// `AgentConfigOmitted` to [AgentConfigOmitted].
extension AgentConfigOmittedToDomain on pb.AgentConfigOmitted {
  /// The domain form.
  AgentConfigOmitted toDomain() => AgentConfigOmitted(
    files: files,
    commandFiles: commandFiles,
    commandKeys: commandKeys,
    unchecked: unchecked,
  );
}

/// `AgentMaintenance` to [AgentMaintenance] (HUM-521).
extension AgentMaintenanceToDomain on pb.AgentMaintenance {
  /// The domain form.
  AgentMaintenance toDomain() => AgentMaintenance(
    sandboxId: sandboxId,
    task: task,
    state: state,
    version: version,
    previous: previous,
    diagnostics: List<Diagnostic>.unmodifiable(
      diagnostics.map((pb.Diagnostic d) => d.toDomain()),
    ),
    loginUrls: List<AgentLoginUrl>.unmodifiable(
      loginUrls.map(
        (pb.AgentLoginUrl url) =>
            AgentLoginUrl(url: url.url, openable: url.openable),
      ),
    ),
    callbackPaste: callbackPaste,
    configChanges: List<AgentConfigChange>.unmodifiable(
      configChanges.map((pb.AgentConfigChange c) => c.toDomain()),
    ),
    configProposal: configProposal,
    configDir: configDir,
    configChangesOmitted: configChangesOmitted.toDomain(),
    progress: progress,
    deviceCode: hasDeviceCode() && deviceCode.code.isNotEmpty
        ? AgentDeviceCode(
            code: deviceCode.code,
            address: deviceCode.hasAddress()
                ? AgentLoginUrl(
                    url: deviceCode.address.url,
                    openable: deviceCode.address.openable,
                  )
                : null,
          )
        : null,
    step: hasStep() && step.key.isNotEmpty
        ? AgentRunStep(
            key: step.key,
            values: Map<String, String>.unmodifiable(<String, String>{
              for (final pb.AgentRunStepValue value in step.values)
                value.name: value.value,
            }),
          )
        : null,
    // GitHub #268: reason and next step only; a rejection without a count
    // is none.
    signInRejection: hasSignInRejection() && signInRejection.count > 0
        ? AgentSignInRejection(
            reason: AgentRejectionReason.parse(signInRejection.reason),
            next: AgentRejectionNext.parse(signInRejection.next),
            count: signInRejection.count,
          )
        : null,
  );
}

/// The login flow; one this build does not know is
/// [AgentLoginFlow.unknown].
AgentLoginFlow _loginFlow(pb.AgentLoginFlow wire) => switch (wire) {
  pb.AgentLoginFlow.AGENT_LOGIN_FLOW_API_KEY => AgentLoginFlow.apiKey,
  pb.AgentLoginFlow.AGENT_LOGIN_FLOW_PASTED_CODE => AgentLoginFlow.pastedCode,
  pb.AgentLoginFlow.AGENT_LOGIN_FLOW_DEVICE_CODE => AgentLoginFlow.deviceCode,
  pb.AgentLoginFlow.AGENT_LOGIN_FLOW_TERMINAL_PROMPT =>
    AgentLoginFlow.terminalPrompt,
  _ => AgentLoginFlow.unknown,
};

/// `AgentCapabilities` to [AgentCapabilities] (GitHub #198).
extension AgentCapabilitiesToDomain on pb.AgentCapabilities {
  /// The domain form; a login flow this build does not know is
  /// [AgentLoginFlow.unknown].
  AgentCapabilities toDomain() => AgentCapabilities(
    loginFlow: _loginFlow(loginFlow),
    isolatedInstall: isolatedInstall,
    isolatedInstallRefused: isolatedInstallRefused,
    ownInference: ownInference,
    needsModelServer: needsModelServer,
    fullscreenTui: fullscreenTui,
    docsUrl: docsUrl,
    installHint: installHint,
    ownKey: ownKey,
    tokenSignIn: tokenSignIn,
  );
}

/// `AgentsStatus` to [AgentsStatus] (HUM-521).
extension AgentsStatusToDomain on pb.AgentsStatus {
  /// The domain form. A daemon before contract 1.54 sends no `actions`;
  /// then nothing is offered.
  AgentsStatus toDomain() => AgentsStatus(
    agents: List<AgentDepot>.unmodifiable(
      agents.map(
        (pb.AgentDepot entry) => AgentDepot(
          agent: entry.agent,
          displayName: entry.displayName,
          source: entry.source,
          origin: entry.origin,
          lockedBy: entry.lockedBy,
          depotSupported: entry.depotSupported,
          version: entry.version,
          signature: entry.signature,
          loggedIn: entry.loggedIn,
          lastWriteback: entry.lastWriteback,
          sizeBytes: entry.sizeBytes.toInt(),
          inUse: entry.inUse,
          diagnostics: List<Diagnostic>.unmodifiable(
            entry.diagnostics.map((pb.Diagnostic d) => d.toDomain()),
          ),
          maintenance: entry.hasMaintenance()
              ? entry.maintenance.toDomain()
              : null,
          configFiles: List<AgentConfigChange>.unmodifiable(
            entry.configFiles.map((pb.AgentConfigChange c) => c.toDomain()),
          ),
          configFilesOmitted: entry.configFilesOmitted.toDomain(),
          versions: List<String>.unmodifiable(entry.versions),
          actions: entry.hasActions()
              ? AgentActions(
                  install: entry.actions.install,
                  update: entry.actions.update,
                  login: entry.actions.login,
                  config: entry.actions.config,
                  configShow: entry.actions.configShow,
                  remove: entry.actions.remove,
                  sourceHost: entry.actions.sourceHost,
                  sourceDepot: entry.actions.sourceDepot,
                )
              : AgentActions.none,
          credentialWriteback: entry.credentialWriteback,
          credentialsEncrypted: entry.credentialsEncrypted,
          capabilities: entry.hasCapabilities()
              ? entry.capabilities.toDomain()
              : null,
          keyOrigin: switch (entry.keyOrigin) {
            'own' => AgentKeyOrigin.own,
            'shared' => AgentKeyOrigin.shared,
            _ => AgentKeyOrigin.none,
          },
          keyRef: entry.keyRef,
          usesModelServer: entry.usesModelServer,
          usesStoredKey: entry.usesStoredKey,
          installAnchor: switch (entry.installAnchor) {
            pb.AgentInstallAnchor.AGENT_INSTALL_ANCHOR_SIGNATURE =>
              AgentInstallAnchor.signature,
            pb.AgentInstallAnchor.AGENT_INSTALL_ANCHOR_CHECKSUMS =>
              AgentInstallAnchor.checksums,
            pb.AgentInstallAnchor.AGENT_INSTALL_ANCHOR_RELEASE_DIGEST =>
              AgentInstallAnchor.releaseDigest,
            pb.AgentInstallAnchor.AGENT_INSTALL_ANCHOR_VENDOR_SCRIPT =>
              AgentInstallAnchor.vendorScript,
            _ => AgentInstallAnchor.unknown,
          },
          installPath: entry.installPath,
          versionCheck: entry.hasVersionCheck()
              ? AgentVersionCheck(
                  mode: entry.versionCheck.mode,
                  available: entry.versionCheck.available,
                  latest: entry.versionCheck.latest,
                  newer: entry.versionCheck.newer,
                  checkedAt: entry.versionCheck.checkedAt,
                  diagnostics: entry.versionCheck.diagnostics
                      .map((pb.Diagnostic d) => d.toDomain())
                      .toList(growable: false),
                )
              : null,
          autoUpdate: entry.hasAutoUpdate()
              ? AgentAutoUpdate(
                  done: entry.autoUpdate.state == 'done',
                  version: entry.autoUpdate.version,
                  previous: entry.autoUpdate.previous,
                  at: entry.autoUpdate.at,
                  diagnostics: entry.autoUpdate.diagnostics
                      .map((pb.Diagnostic d) => d.toDomain())
                      .toList(growable: false),
                )
              : null,
          signIn: entry.hasSignIn()
              ? AgentSignIn(
                  kind: entry.signIn.kind,
                  storedOn: entry.signIn.storedOn,
                  validUntil: entry.signIn.validUntil,
                  expiring: entry.signIn.expiring,
                  expired: entry.signIn.expired,
                  used: entry.signIn.used,
                  usedInstead: entry.signIn.usedInstead,
                )
              : null,
        ),
      ),
    ),
    encryption: hasEncryption()
        ? CredentialEncryption(
            enabled: encryption.enabled,
            configured: encryption.configured,
            keyring: encryption.keyring,
            diagnostics: List<Diagnostic>.unmodifiable(
              encryption.diagnostics.map((pb.Diagnostic d) => d.toDomain()),
            ),
          )
        : null,
  );
}

/// `ProjectEntry` as the start window draws it (HUM-537).
extension ProjectEntryToDomain on pb.ProjectEntry {
  /// The domain entry.
  ProjectEntry toDomain() => ProjectEntry(
    projectId: projectId,
    path: path,
    displayName: displayName,
    lastStarted: hasLastStarted() ? _dateTime(lastStarted) : null,
    lastAgent: lastAgent,
    runs: runs.toInt(),
    running: running,
    sessionId: sessionId,
    changesWaiting: changesWaiting,
    missing: missing,
    replaced: replaced,
    hasChoice: hasChoice,
    terminalClients: terminalClients,
  );
}

/// [CleanupSelection] on the wire (HUM-537).
extension CleanupSelectionToProto on CleanupSelection {
  /// The wire selection.
  pb.CleanupSelection toProto() => pb.CleanupSelection()
    ..projectIds.addAll(projectIds)
    ..all = all
    ..unassigned = unassigned
    ..includeWaitingChanges = includeWaitingChanges;
}

/// `CleanupSelection` back from a plan (HUM-537).
///
/// The plan returns the selection in the form `cleanup` takes back; paths
/// are already project ids there. `before` and `older_than_days` the app
/// never sends, so they are not carried.
extension CleanupSelectionToDomain on pb.CleanupSelection {
  /// The domain selection.
  CleanupSelection toDomain() => CleanupSelection(
    projectIds: List<String>.unmodifiable(projectIds),
    all: all,
    unassigned: unassigned,
    includeWaitingChanges: includeWaitingChanges,
  );
}

/// `CleanupPlanView` as the confirmation shows it (HUM-537).
extension CleanupPlanToDomain on pb.CleanupPlanView {
  /// The domain plan.
  CleanupPlan toDomain() => CleanupPlan(
    items: List<CleanupItem>.unmodifiable(
      items.map(
        (pb.CleanupItem item) => CleanupItem(
          kind: item.kind,
          projectId: item.projectId,
          path: item.path,
          description: item.description,
          bytes: item.bytes.toInt(),
          count: item.count.toInt(),
          warning: item.warning,
        ),
      ),
    ),
    digest: digest,
    notDeleted: notDeleted,
    selection: selection.toDomain(),
    kept: List<String>.unmodifiable(kept),
  );
}

/// `CleanupResult` as the start window reports it (HUM-537).
extension CleanupResultToDomain on pb.CleanupResult {
  /// The domain result.
  CleanupResult toDomain() => CleanupResult(
    deleted: outcomes.where((pb.CleanupOutcome o) => o.deleted).length,
    failed: outcomes.where((pb.CleanupOutcome o) => !o.deleted).length,
    bytesFreed: bytesFreed.toInt(),
    reasons: List<String>.unmodifiable(
      outcomes
          .where((pb.CleanupOutcome o) => o.reason.isNotEmpty)
          .map((pb.CleanupOutcome o) => o.reason),
    ),
  );
}

/// [ChoiceValue] on the wire and back (HUM-538).
extension ChoiceValueToProto on ChoiceValue {
  /// The wire pair.
  pb.ChoiceValue toProto() => pb.ChoiceValue(key: key, value: value);
}

/// `ChoiceValue` to [ChoiceValue] (HUM-538).
extension ChoiceValueToDomain on pb.ChoiceValue {
  /// The domain pair.
  ChoiceValue toDomain() => ChoiceValue(key, value);
}

List<Diagnostic> _diagnostics(Iterable<pb.Diagnostic> found) =>
    List<Diagnostic>.unmodifiable(found.map((pb.Diagnostic d) => d.toDomain()));

List<ChoiceValue> _choice(Iterable<pb.ChoiceValue> pairs) =>
    List<ChoiceValue>.unmodifiable(
      pairs.map((pb.ChoiceValue v) => v.toDomain()),
    );

/// `StartProposal` as the first-start screen shows it (HUM-538).
extension StartProposalToDomain on pb.StartProposal {
  /// The domain proposal.
  StartProposal toDomain() => StartProposal(
    path: path,
    displayName: displayName,
    projectId: projectId,
    hasChoice: hasChoice,
    fields: List<ProposalField>.unmodifiable(
      fields.map((pb.ProposalField field) => field.toDomain()),
    ),
    choice: _choice(choice),
    defaultsLine: defaultsLine,
    diagnostics: _diagnostics(diagnostics),
    cloudInference: hasCloudInference() ? cloudInference.toDomain() : null,
  );
}

/// `ProposalField` to [ProposalField] (HUM-538).
extension ProposalFieldToDomain on pb.ProposalField {
  /// The domain field.
  ProposalField toDomain() => ProposalField(
    id: id,
    keys: List<String>.unmodifiable(keys),
    value: value,
    origin: origin,
    lock: hasLock()
        ? SettingsLock(lockedBy: lock.lockedBy, reason: lock.reason)
        : null,
    options: List<ProposalOption>.unmodifiable(
      options.map(
        (pb.ProposalOption option) => ProposalOption(
          value: option.value,
          label: option.label,
          available: option.available,
          reasons: _diagnostics(option.reasons),
          choice: _choice(option.choice),
          source: option.source,
          sources: List<AgentSourceOption>.unmodifiable(
            option.sources.map(
              (pb.AgentSourceOption source) => AgentSourceOption(
                source: source.source,
                available: source.available,
                reasons: _diagnostics(source.reasons),
                selected: source.selected,
              ),
            ),
          ),
          cloudInference: option.hasCloudInference()
              ? option.cloudInference.toDomain()
              : null,
        ),
      ),
    ),
  );
}

/// `SessionsEvent` to [SessionsEvent] (ADR-0026 point 1, #148); null for an
/// event a newer background service sends and this app does not know.
extension SessionsEventToDomain on pb.SessionsEvent {
  /// The domain form.
  SessionsEvent? toDomain() => switch (whichEvent()) {
    pb.SessionsEvent_Event.snapshot => SessionsEvent.snapshot(
      snapshot.toDomain(),
    ),
    pb.SessionsEvent_Event.endedSessionId => SessionsEvent.ended(
      endedSessionId,
    ),
    pb.SessionsEvent_Event.daemon => SessionsEvent.daemon(daemon.toDomain()),
    pb.SessionsEvent_Event.notSet => null,
  };
}

/// `SettingLevel` to [SettingLevel], null for none or an unknown one.
SettingLevel? _settingLevel(pb.SettingLevel level) =>
    enumFromWire(SettingLevel.values, level.value);

/// `SessionStatus` to [SessionStatus] (#148).
extension SessionStatusToDomain on pb.SessionStatus {
  /// The domain form. An unknown enum value stays null and shows as
  /// "unknown"; nothing is guessed in its place.
  SessionStatus toDomain() => SessionStatus(
    sessionId: sessionId,
    sandboxId: sandboxId,
    projectId: projectId,
    projectDir: projectDir,
    state: state.toDomain(),
    startedAt: hasStartedAt() ? _dateTime(startedAt) : null,
    terminalClients: terminalClients,
    revision: revision.toInt(),
    serverTime: hasServerTime() ? _dateTime(serverTime) : null,
    holds: Holds(
      count: holds.count,
      nearestDeadline: holds.hasNearestDeadline()
          ? _dateTime(holds.nearestDeadline)
          : null,
      nearestFlowId: holds.nearestFlowId,
      queueBytes: holds.queueBytes.toInt(),
    ),
    agent: hasAgent()
        ? AgentStatus(
            id: agent.id,
            version: agent.version,
            source: enumFromWire(AgentOrigin.values, agent.source.value),
            sourceLevel: _settingLevel(agent.sourceLevel),
            sourceMark: agent.sourceMark,
          )
        : null,
    modelServer: hasModelServer()
        ? ModelServerStatus(
            name: modelServer.name,
            level: _settingLevel(modelServer.level),
            mark: modelServer.mark,
            reach: enumFromWire(Reach.values, modelServer.reach.value),
            cloudInference: modelServer.hasCloudInference()
                ? modelServer.cloudInference.toDomain()
                : null,
            problem: modelServer.hasProblem()
                ? modelServer.problem.toDomain()
                : null,
          )
        : null,
    isolation: hasIsolation()
        ? IsolationStatus(
            level: enumFromWire(IsolationLevel.values, isolation.level.value),
            backend: isolation.backend,
            minLevel: enumFromWire(
              IsolationLevel.values,
              isolation.minLevel.value,
            ),
            minLevelSource: _settingLevel(isolation.minLevelSource),
            minLevelSourceMark: isolation.minLevelSourceMark,
            floorMet: isolation.floorMet,
          )
        : null,
    folder: hasFolder()
        ? FolderStatus(
            mode: enumFromWire(FolderMode.values, folder.mode.value),
            level: _settingLevel(folder.level),
            mark: folder.mark,
            notice: folder.hasNotice() ? folder.notice.toDomain() : null,
          )
        : null,
    network: hasNetwork()
        ? NetworkStatus(
            mode: enumFromWire(NetworkMode.values, network.mode.value),
            level: _settingLevel(network.level),
            mark: network.mark,
            askWhere: network.askWhere,
            paused: network.paused,
            decisionDeadline: network.hasDecisionDeadline()
                ? _duration(network.decisionDeadline)
                : null,
          )
        : null,
    changes: List<PendingChanges>.unmodifiable(
      changes.map(
        (pb.PendingChanges layer) => PendingChanges(
          count: layer.count,
          since: layer.hasSince() ? _dateTime(layer.since) : null,
          truncated: layer.truncated,
          reviewable: layer.reviewable,
          fromSessionId: layer.fromSessionId,
          notCounted: layer.notCounted,
        ),
      ),
    ),
    lastBlock: hasLastBlock()
        ? LastBlock(
            flowId: lastBlock.flowId,
            host: lastBlock.host,
            at: lastBlock.hasAt() ? _dateTime(lastBlock.at) : null,
            outcome: enumFromWire(WhyOutcome.values, lastBlock.outcome.value),
            code: lastBlock.code,
          )
        : null,
    expiries: Expiries(
      count: expiries.count,
      lastAt: expiries.hasLastAt() ? _dateTime(expiries.lastAt) : null,
    ),
  );
}

/// `DaemonStatus` to [DaemonStatus] (#148).
extension DaemonStatusToDomain on pb.DaemonStatus {
  /// The domain form.
  DaemonStatus toDomain() => DaemonStatus(
    version: version,
    state: enumFromWire(ServiceState.values, state.value),
    problems: _diagnostics(problems),
    sessions: sessions,
    holds: holds,
    expiredSinceDetach: expiredSinceDetach,
    pendingChanges: pendingChanges,
  );
}

/// [OnboardingOp] to `OnboardingRequest` (GitHub #231).
extension OnboardingOpToProto on OnboardingOp {
  /// The request with exactly one operation.
  pb.OnboardingRequest toProto() {
    final pb.OnboardingRequest request = pb.OnboardingRequest();
    final pb.IsolationLevel wire = switch (level) {
      final IsolationLevel chosen => pb.IsolationLevel.valueOf(
        enumToWire(chosen),
      )!,
      null => pb.IsolationLevel.ISOLATION_LEVEL_UNSPECIFIED,
    };
    switch (kind) {
      case OnboardingOpKind.status:
        request.status = pb.OnboardingRequest_Status(level: wire, light: light);
      case OnboardingOpKind.finish:
        request.finish = pb.OnboardingRequest_Finish(
          level: wire,
          levelChosen: levelChosen,
        );
      case OnboardingOpKind.reset:
        request.reset = pb.OnboardingRequest_Reset();
    }
    return request;
  }
}

/// `OnboardingAgent` to [OnboardingAgentState] (GitHub #231).
extension OnboardingAgentToDomain on pb.OnboardingAgent {
  /// The domain form. A presence this build does not know counts as
  /// [AgentPresence.none]: the flow then offers what it offers for an agent
  /// that is nowhere, never less.
  OnboardingAgentState toDomain() => OnboardingAgentState(
    agent: agent,
    displayName: displayName,
    presence:
        enumFromWire(AgentPresence.values, presence.value) ??
        AgentPresence.none,
    about: about,
    isolationUnavailable: hasIsolationUnavailable()
        ? isolationUnavailable.toDomain()
        : null,
    obstacle: enumFromWire(
      IsolatedInstallObstacle.values,
      isolationUnavailableReason.value,
    ),
    loginFlow: _loginFlow(loginFlow),
    signedIn: signedIn,
    maintenance: hasMaintenance() ? maintenance.toDomain() : null,
    versionCheckHosts: List<String>.unmodifiable(versionCheckHosts),
    updateHosts: List<String>.unmodifiable(updateHosts),
    cannotStart: hasCannotStart() ? cannotStart.toDomain() : null,
    usesModelServer: usesModelServer,
    usesStoredKey: usesStoredKey,
  );
}

/// `OnboardingAgentUpdates` to [OnboardingAgentUpdates] (GitHub #223). The
/// value travels as it came: a lock names even a value this build does not
/// know, and without a lock the flow then does not ask (`onboardingViewOf`).
OnboardingAgentUpdates _agentUpdates(pb.OnboardingAgentUpdates updates) {
  return OnboardingAgentUpdates(
    mode: updates.mode,
    lock: updates.hasLock()
        ? SettingsLock(
            lockedBy: updates.lock.lockedBy,
            reason: updates.lock.reason,
          )
        : null,
  );
}

/// `OnboardingStatus` to [OnboardingStatus] (GitHub #231).
extension OnboardingStatusToDomain on pb.OnboardingStatus {
  /// The domain form.
  OnboardingStatus toDomain() => OnboardingStatus(
    backends: backends.toDomain(),
    recommended: enumFromWire(IsolationLevel.values, recommended.value),
    agents: agents.map((pb.OnboardingAgent a) => a.toDomain()).toList(),
    finished: hasFinished()
        ? OnboardingFinished(
            at: finished.at,
            level: enumFromWire(IsolationLevel.values, finished.level.value),
          )
        : null,
    agentUpdates: hasAgentUpdates() ? _agentUpdates(agentUpdates) : null,
    removedLevel: hasRemovedLevel() ? removedLevel.toDomain() : null,
  );
}
