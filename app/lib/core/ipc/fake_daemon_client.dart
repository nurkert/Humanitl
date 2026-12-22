/// The in-process adapter of [DaemonClient]: no socket, no daemon, a scripted
/// session that replays on `subscribe` and reacts to `decide`.
///
/// Widget tests run against this; so does the app with
/// `--dart-define=HUMANITL_FAKE=<scenario>` for any scenario name other than
/// `1`/`default` (those mean the Rust fake daemon, CONVENTIONS 4.7). The
/// script here is a small cousin of `fixtures/sessions/mixed.jsonl`; a loader
/// for that format is HUM-058.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io' show gzip, zlib;
import 'dart:typed_data';

import '../domain/domain.dart';
import 'client_diagnostics.dart';
import 'daemon_client.dart';
import 'fake/generated/settings_catalog.dart';
import 'fake/start_proposal.dart';

/// One step of a script: after [after] from the start of the subscription,
/// [build] produces the event, or null when the state no longer calls for it
/// (a timeout for a flow that was decided meanwhile).
class ScriptedEvent {
  /// Creates a step.
  const ScriptedEvent(this.after, this.build);

  /// Delay from the start of the subscription.
  final Duration after;

  /// Produces the event from the current state, or nothing.
  final FlowEvent? Function(FakeSessionState state, DateTime now) build;
}

/// What the fake knows: flows, details and bodies.
class FakeSessionState {
  /// Flows by id, in arrival order.
  final Map<FlowId, Flow> flows = <FlowId, Flow>{};

  /// Request details by flow id.
  final Map<FlowId, FlowDetail> details = <FlowId, FlowDetail>{};

  /// Body content by hex digest, as the recording holds it: still packed when
  /// the message named a `Content-Encoding`.
  final Map<String, Uint8List> bodies = <String, Uint8List>{};

  /// What `GetBody` with `decoded` answers for a body this process cannot
  /// unpack itself, by hex digest.
  ///
  /// The daemon unpacks `gzip`, `deflate` and `br`
  /// (`daemon/crates/findings/src/decode.rs`); Dart brings a decoder for the
  /// first two and none for brotli. A fake that therefore handed brotli bytes
  /// back packed would play a daemon that does not exist, and every widget
  /// test would keep checking the old behaviour (CONVENTIONS 4.7). So the
  /// scenario puts the unpacked form here next to the packed one, and the
  /// fake answers from it. Empty for every body whose encoding this process
  /// can take off for real.
  final Map<String, Uint8List> unpacked = <String, Uint8List>{};

  /// The flow with [id], or null.
  Flow? flow(FlowId id) => flows[id];

  /// Replaces the flow with [id] by [update] applied to it.
  void update(FlowId id, Flow Function(Flow flow) update) {
    final Flow? current = flows[id];
    if (current != null) {
      flows[id] = update(current);
      final FlowDetail? detail = details[id];
      if (detail != null) {
        details[id] = detail.copyWith(summary: flows[id]!);
      }
    }
  }
}

/// A decision the fake received, for assertions in tests.
class RecordedDecision {
  /// Creates a record.
  const RecordedDecision(this.flowId, this.decision, this.remember);

  /// Which flow.
  final FlowId flowId;

  /// What was decided.
  final Decision decision;

  /// The rule that came with it, if any.
  final Rule? remember;
}

/// [DaemonClient] without a daemon.
class FakeDaemonClient
    with
        FakeUpdates,
        FakeIntercept,
        FakeSandboxBackends,
        FakeImagePull,
        FakeEgress,
        FakeCloudInference,
        FakeAgents,
        FakeProjects,
        FakeStartProposal,
        FakeSessions,
        FakeOnboarding
    implements DaemonClient {
  /// Creates a fake that answers `GetInfo` with [info] (or [defaultInfo]),
  /// or throws [infoFailure] when given, and replays [script] (or
  /// [defaultScript]) on `subscribe`.
  FakeDaemonClient({
    DaemonInfo? info,
    this.infoFailure,
    List<ScriptedEvent>? script,
    DateTime Function()? clock,
  }) : info = info ?? defaultInfo,
       script = script ?? defaultScript(),
       _clock = clock ?? DateTime.now;

  /// A fake whose daemon is not running: `GetInfo` throws `DAEMON_001`.
  factory FakeDaemonClient.unavailable({String socketPath = defaultSocket}) =>
      FakeDaemonClient(
        infoFailure: ClientDiagnostics.daemonUnreachable(
          socketPath: socketPath,
          detail: 'connection refused',
          fake: true,
        ),
      );

  /// A fake whose daemon speaks another major of the contract.
  factory FakeDaemonClient.incompatible({
    int protoMajor = 2,
    int protoMinor = 0,
  }) => FakeDaemonClient(
    info: defaultInfo.copyWith(protoMajor: protoMajor, protoMinor: protoMinor),
  );

  /// A fake that never emits an event; the queue stays empty.
  factory FakeDaemonClient.empty() =>
      FakeDaemonClient(script: const <ScriptedEvent>[]);

  /// A fake that holds [count] requests in a row, one every [spacing],
  /// each with a hold budget of [budget]: the load scenario of HUM-020
  /// (`burst`, `burst:200`).
  factory FakeDaemonClient.burst({
    int count = 30,
    Duration spacing = const Duration(milliseconds: 100),
    Duration budget = const Duration(seconds: 300),
    DateTime Function()? clock,
  }) => FakeDaemonClient(
    script: burstScript(count: count, spacing: spacing, budget: budget),
    clock: clock,
  );

  /// A fake whose recorder already holds [count] finished flows: the
  /// scenario of HUM-032 (`history`, `history:10000`).
  ///
  /// Nothing is scripted; the flows are simply there, the way a recorder that
  /// has been running for a while has them. They are laid out deterministically
  /// -- same input, same rows -- so that a golden and a paging test mean the
  /// same thing twice, and they cover all eight visual states, because the
  /// history is the one screen where all eight stand in one column.
  factory FakeDaemonClient.history({
    int count = 200,
    DateTime? start,
    DateTime Function()? clock,
  }) {
    final FakeDaemonClient client = FakeDaemonClient(
      script: const <ScriptedEvent>[],
      clock: clock,
    );
    seedHistory(client.state, count: count, start: start ?? historyEpoch);
    return client;
  }

  /// A fake that holds one request with a body of eight mebibytes: the
  /// `big_body` scenario of HUM-030.
  ///
  /// The body is generated rather than read from
  /// `fixtures/sessions/big_body.jsonl`: eight mebibytes of JSON cost every
  /// checkout more than they explain, and the content is generated anyway.
  /// One finding sits in it, so that the chips and the jump to a finding have
  /// something to do.
  factory FakeDaemonClient.bigBody({DateTime Function()? clock}) =>
      FakeDaemonClient(script: bigBodyScript(), clock: clock);

  /// The fake for a `HUMANITL_FAKE=<name>` scenario. Unknown names replay
  /// the default script, so a typo still shows a working shell.
  factory FakeDaemonClient.scenario(String name) {
    final String key = name.trim().toLowerCase();
    if (key.startsWith('burst')) {
      final int? count = int.tryParse(key.split(':').skip(1).join());
      return FakeDaemonClient.burst(count: count ?? 30);
    }
    if (key.startsWith('history')) {
      final int? count = int.tryParse(key.split(':').skip(1).join());
      return FakeDaemonClient.history(count: count ?? 200);
    }
    return switch (key) {
      'unavailable' ||
      'missing' ||
      'down' ||
      'daemon_missing' => FakeDaemonClient.unavailable(),
      'mismatch' || 'incompatible' => FakeDaemonClient.incompatible(),
      // HUM-058, Zeile 4: Der Daemon weist das Token zurück.
      'unauthenticated' || 'token_invalid' => FakeDaemonClient(
        infoFailure: ClientDiagnostics.tokenRejected(
          tokenPath: '/run/user/1000/humanitl/token',
          detail: 'UNAUTHENTICATED',
          // Ein Fake ist immer ein Daemon von Hand: Die Unit neu zu starten,
          // hülfe ihm nicht (`ClientDiagnostics.tokenRejected`).
          byHand: true,
        ),
      ),
      'empty' => FakeDaemonClient.empty(),
      'rules:broken' || 'broken-rules' => FakeDaemonClient.brokenRules(),
      'big_body' || 'big-body' => FakeDaemonClient.bigBody(),
      // HUM-351: eine Wegwerf-Sandbox, deren Aenderungen warten.
      'disposable' => FakeDaemonClient.disposable(),
      // #148: die Chipreihe über der Session, einmal mit wartenden Anfragen,
      // letzter Blockade und Änderungen, einmal mit einem Problem des
      // Hintergrunddiensts.
      'sessions' => FakeSessions.sessionsClient(),
      'sessions:problem' => FakeSessions.sessionsClient(problem: true),
      _ => FakeDaemonClient(),
    };
  }

  /// A fake whose `rules.yaml` was edited by hand into something the engine
  /// refuses: every reload answers with the finding, and the rules that were
  /// in force stay in force. The acceptance criterion of HUM-033 walks
  /// through exactly this.
  factory FakeDaemonClient.brokenRules() =>
      FakeDaemonClient()..reloadDiagnostics = <Diagnostic>[brokenFileReport];

  /// The socket the unavailable scenario pretends to have tried.
  static const String defaultSocket = '/run/user/1000/humanitl/daemon.sock';

  /// Die Sandbox, die der Fake startet.
  static const SandboxId defaultSandbox = SandboxId(
    '018f0002-0000-7000-8000-000000000001',
  );

  /// Das Projektverzeichnis, das der Fake einhaengt.
  static const String defaultWorkDir = '/home/nik/clients/acme';

  /// The session every scripted flow belongs to.
  static const SessionId defaultSession = SessionId(
    '018f0001-0000-7000-8000-000000000001',
  );

  /// The bundled rule that blocks `models.dev` (mirror of
  /// `BUNDLED_BLOCK_RULE` in the Rust fake).
  static const RuleId bundledBlockRule = RuleId(
    '018f0000-0000-7000-8000-0000000000a1',
  );

  /// The bundled rule itself: the one the default script decides `models.dev`
  /// with, so the rules screen shows the rule that took that decision.
  static final Rule bundledBlock = Rule(
    id: bundledBlockRule,
    action: RuleAction.block,
    matcher: const RuleMatcher(host: 'models.dev'),
    expires: const RuleExpiry.never(),
    bundled: true,
    note:
        'models.dev is a model index, not a dependency of any project. '
        'The bundled model list covers it.',
    createdAt: DateTime.utc(2026, 1, 1),
  );

  /// What a reload reports when the file was read without a finding.
  static const Diagnostic defaultReloadReport = Diagnostic(
    code: DiagnosticCodes.rulesReloaded,
    severity: Severity.info,
    title: 'Rules reloaded',
    why: 'rules.yaml reloaded: 0 added, 0 changed, 0 removed',
  );

  /// What a reload reports when the file was edited into something the
  /// engine refuses: the field, the line and the reason, in the shape
  /// `daemon/crates/rules/src/parse.rs` writes them.
  static const Diagnostic brokenFileReport = Diagnostic(
    code: DiagnosticCodes.rulesFileInvalid,
    severity: Severity.error,
    title: 'Invalid rules file',
    why:
        'rules[2].match.host (line 12): host pattern "*npmjs.org" is '
        'invalid: a wildcard must be a whole label',
  );

  /// What `GetInfo` answers by default.
  static const DaemonInfo defaultInfo = DaemonInfo(
    daemonVersion: '0.0.0-fake',
    protoMajor: 1,
    protoMinor: 0,
    capabilities: <String>[
      DaemonInfo.fakeCapability,
      'sandbox.run',
      'sandbox.bwrap',
      'proxy.h1',
    ],
    sessionId: '018f0001-0000-7000-8000-000000000001',
  );

  /// The answer to `GetInfo`.
  @override
  final DaemonInfo info;

  /// What `GetInfo` throws instead of answering, when set.
  final Diagnostic? infoFailure;

  /// The script replayed on `subscribe`.
  final List<ScriptedEvent> script;

  /// Everything the fake knows so far.
  final FakeSessionState state = FakeSessionState();

  /// Every decision received, oldest first.
  final List<RecordedDecision> decisions = <RecordedDecision>[];

  /// The session rules, in evaluation order. They are evaluated before every
  /// saved rule and never reach a file (CONVENTIONS 4.5).
  final List<Rule> sessionRules = <Rule>[];

  /// The rules that would stand in `rules.yaml`, in evaluation order. A rule
  /// with an end time belongs here too: it is written down, it just stops
  /// applying at some point.
  final List<Rule> savedRules = <Rule>[];

  /// The rules that ship with the product. They are evaluated last, cannot be
  /// changed and are deliberately **not** part of [rules]: they belong to the
  /// product, not to the person, and a test that counts what a decision
  /// remembered must not count them.
  final List<Rule> bundledRules = <Rule>[bundledBlock];

  /// What `Rules(reload)` reports. The default is the `RULES_011` a daemon
  /// answers with when the file was read again; the `rules:broken` scenario
  /// replaces it with a refused file.
  List<Diagnostic> reloadDiagnostics = <Diagnostic>[defaultReloadReport];

  /// Die Momentaufnahme der Sandbox (HUM-040). Sie steht hier und nicht in
  /// [state], weil sie kein Fluss ist und weil ein Test sie ohne Umweg setzen
  /// koennen soll -- etwa auf `failed` mit einem blockierenden Befund.
  @override
  SandboxStatus sandbox = defaultSandbox_();

  /// Was ein Start meldet, statt zu laufen. `null` heisst: er laeuft.
  Diagnostic? sandboxStartFailure;

  /// Die drei Garantien, die ein Start und `IsolationCheck` melden.
  ///
  /// Voreingestellt sind die drei gruenen des Rust-Fakes, jede mit einem
  /// Beleg, der ausdruecklich sagt, dass nichts gemessen wurde
  /// (CONVENTIONS 4.7). Ein Test setzt hier eine rote Pruefung ein oder
  /// [fakeIsolationNoReport]: **drei rote Ergebnisse mit `SANDBOX_013`**, was
  /// der echte Daemon bei ausgebliebenem Bericht schickt
  /// (`BwrapBackend::isolation_check`). Er schickt nie null Ereignisse und nie
  /// zwei von drei; ein Fake, der das taete, uebte die Oberflaeche auf eine
  /// Form, die es nicht gibt.
  List<IsolationCheckResult> isolationChecks = fakeIsolationChecks();

  /// Was `Doctor` antwortet (HUM-075, HUM-044).
  ///
  /// Voreingestellt sind die elf Zeilen des Rust-Fakes: **keine davon
  /// gemessen**, jede `warn` mit `DOCTOR_012`. Der Fake hat keine Maschine,
  /// und `ok` zu melden, weil niemand nachgesehen hat, ist die Luege, gegen
  /// die der Doctor gebaut ist. Ein Test, der den gruenen Weg braucht, setzt
  /// [fakeDoctorOk] ein; ein Test, der eine rote Maschine braucht,
  /// [fakeDoctorFailing].
  DoctorReport doctorReport = fakeDoctorUnmeasured();

  /// Wie oft `Doctor` gerufen wurde. Ein Bildschirm, der die Maschine bei
  /// jedem Frame neu pruefen liesse, faellt hier auf.
  int doctorCalls = 0;

  /// Jeder Endpunkt, den `ProbeLlm` bekommen hat, in der Reihenfolge der
  /// Aufrufe.
  ///
  /// Die Liste ist der Beweis fuer die Zusage, dass niemand je Tastendruck
  /// eine Verbindung aufbaut: Ein Test tippt eine Adresse und erwartet, dass
  /// sie leer bleibt, bis jemand den Knopf drueckt (HUM-044).
  final List<String> probedEndpoints = <String>[];

  /// Was `ProbeLlm` antwortet, statt die Vorgabe zu bauen. `null` heisst: die
  /// Vorgabe.
  LlmProbe? llmProbe;

  /// Der Befund, mit dem `ProbeLlm` scheitert. `null` heisst: es scheitert
  /// nicht.
  Diagnostic? llmProbeFailure;

  /// Jede Suche, die `DiscoverLlm` bekommen hat, als Netz-Angabe.
  ///
  /// Dieselbe Zusage wie [probedEndpoints], eine Stufe groesser: Ein
  /// Netzscan darf nicht entstehen, weil jemand einen Bildschirm oeffnet
  /// (HUM-076). Ein Test oeffnet das Setup und erwartet, dass die Liste leer
  /// bleibt, bis jemand den Knopf drueckt.
  final List<String> discoverCalls = <String>[];

  /// Was `DiscoverLlm` streamt, statt die Vorgabe zu bauen. `null` heisst:
  /// die Vorgabe.
  List<LlmServer>? llmServers;

  /// Der Befund, mit dem `DiscoverLlm` scheitert. `null` heisst: es scheitert
  /// nicht.
  Diagnostic? llmDiscoverFailure;

  /// Jeder Wert, den `SetConfig` angenommen hat, als (Schluessel, Wert), in
  /// der Reihenfolge der Aufrufe (HUM-151).
  ///
  /// Nur angenommene Auftraege stehen hier; ein abgelehnter hat nichts
  /// geschrieben, und die Liste soll zeigen, was in `config.toml` staende.
  final List<(String, String)> configWrites = <(String, String)>[];

  /// Der Befund, mit dem `SetConfig` scheitert, bevor es die Regel des
  /// Daemons prueft. `null` heisst: es scheitert nicht.
  Diagnostic? setConfigFailure;

  /// The rules the person created, session rules first. `Decide.remember`
  /// adds to it, `Rules(remove)` takes from it.
  List<Rule> get rules => <Rule>[...sessionRules, ...savedRules];

  int _ruleRevision = 0;
  int _ruleCount = 0;

  final DateTime Function() _clock;
  final StreamController<FlowEvent> _live =
      StreamController<FlowEvent>.broadcast();
  bool _offline = false;
  bool _closed = false;
  int _infoCalls = 0;

  /// How often `GetInfo` was called; the connection heartbeat shows here.
  int get infoCalls => _infoCalls;

  /// True after [close].
  bool get isClosed => _closed;

  /// From now on every call fails with `DAEMON_001`, as if the daemon had
  /// been stopped. [goOnline] reverses it.
  void goOffline() => _offline = true;

  /// The daemon is back.
  void goOnline() => _offline = false;

  @override
  Future<DaemonInfo> getInfo() async {
    _infoCalls++;
    _check();
    final Diagnostic? failure = infoFailure;
    if (failure != null) {
      throw DaemonException(failure);
    }
    // Wie der Daemon: der Stand der Pause in jedem `GetInfo` (HUM-407).
    return info.offersInterceptPause
        ? info.copyWith(intercept: interceptStatus)
        : info;
  }

  @override
  Stream<FlowEvent> subscribe({
    FlowId? since,
    bool includePassthrough = false,
  }) {
    _check();
    // The script and the live events (decisions taken while it still plays)
    // feed one controller, so a decision during the replay is not lost the
    // way it would be with `yield*` after the loop: a broadcast stream drops
    // what nobody listens to.
    final StreamController<FlowEvent> out = StreamController<FlowEvent>();
    StreamSubscription<FlowEvent>? live;
    final _CancellableDelay delay = _CancellableDelay();
    bool visible(FlowEvent event) =>
        includePassthrough || !_isPassthrough(event);
    out.onListen = () {
      live = _live.stream
          .where(visible)
          .listen(out.add, onError: out.addError, onDone: out.close);
      unawaited(_replay(out, visible, delay));
    };
    out.onCancel = () async {
      // Cancelling stops the replay at once and leaves no timer behind; a
      // widget test checks for pending timers once the tree is gone.
      delay.cancel();
      await live?.cancel();
    };
    return out.stream;
  }

  /// Plays [script] into [out] until it ends or [delay] is cancelled. A
  /// failing [_check] (offline, closed) ends the stream with the error, the
  /// way the transport would.
  Future<void> _replay(
    StreamController<FlowEvent> out,
    bool Function(FlowEvent event) visible,
    _CancellableDelay delay,
  ) async {
    final DateTime start = _clock();
    Duration elapsed = Duration.zero;
    for (final ScriptedEvent step in script) {
      final Duration wait = step.after - elapsed;
      if (wait > Duration.zero) {
        await delay.wait(wait);
      }
      elapsed = step.after;
      if (delay.cancelled || out.isClosed) {
        return;
      }
      try {
        _check();
      } on Object catch (error, stack) {
        out.addError(error, stack);
        await out.close();
        return;
      }
      final FlowEvent? event = step.build(state, start.add(step.after));
      if (event == null) {
        continue;
      }
      _apply(event);
      if (visible(event)) {
        out.add(event);
      }
    }
  }

  @override
  Future<Rule?> decide(FlowId id, Decision decision, {Rule? remember}) async {
    _check();
    final Flow? flow = state.flow(id);
    if (flow == null || !flow.isHeld) {
      throw DaemonException(
        Diagnostic(
          code: DiagnosticCodes.flowNotHeld,
          severity: Severity.warning,
          why: 'flow ${id.value} is not held',
        ),
      );
    }
    // Die harte Sperre vor allem anderen, wie im Daemon: Ein `Allow` auf einen
    // Flow mit bestätigtem Geheimnis endet mit `HOLD_004`, auch mit
    // bestätigten Funden, und der Flow bleibt gehalten (HUM-159).
    final Diagnostic? refusal = _sendRefusal(flow, decision);
    if (refusal != null) {
      throw DaemonException(refusal);
    }
    // The rule first, the decision second, exactly as the daemon does it: a
    // decision that is refused must not leave a rule behind (HUM-027). The
    // flow above is held, so nothing is refused after this point.
    final Set<int> acknowledged = _acknowledged(flow, decision);
    final Rule? created = _remember(remember);
    decisions.add(RecordedDecision(id, decision, remember));
    final DateTime now = _clock();
    final DecisionKind kind = decision.kind;
    _emit(
      FlowEvent.decided(
        at: now,
        flowId: id,
        kind: kind,
        source: DecisionSource.user,
        blockReason: decision is DecisionBlock ? decision.reason : null,
        note: decision is DecisionBlock ? decision.note ?? '' : '',
        // Like the daemon's hold queue: an allow leaves with its findings
        // minus the acknowledged ones. An edited request is not counted here;
        // the fake has no detectors for a second scan (HUM-160).
        unresolvedFindings: kind == DecisionKind.allow
            ? flow.findingCount - acknowledged.length
            : null,
      ),
    );
    if (kind == DecisionKind.allow || kind == DecisionKind.allowEdited) {
      _emit(FlowEvent.forwarded(at: now, flowId: id));
      _emit(
        FlowEvent.responseHeaders(
          at: now,
          flowId: id,
          head: const HttpResponseHead(status: 200, version: 'HTTP/1.1'),
        ),
      );
    }
    _emit(FlowEvent.recorded(at: now, flowId: id));
    return created;
  }

  /// The findings [decision] acknowledges, checked as the daemon checks them
  /// (HUM-160): with an allow only, and every index must name a finding of
  /// [flow]. An acknowledged finding is resolved in the detail afterwards.
  Set<int> _acknowledged(Flow flow, Decision decision) {
    if (decision is! DecisionAllow || decision.acknowledgedFindings.isEmpty) {
      return const <int>{};
    }
    final Set<int> indices = decision.acknowledgedFindings.toSet();
    final int? outside = indices
        .where((int index) => index < 0 || index >= flow.findingCount)
        .firstOrNull;
    if (outside != null) {
      throw DaemonException(
        Diagnostic(
          code: DiagnosticCodes.decideRequestInvalid,
          severity: Severity.error,
          why:
              'flow ${flow.id.value} has ${flow.findingCount} finding(s), so '
              'there is no finding $outside to acknowledge',
        ),
      );
    }
    final FlowDetail? detail = state.details[flow.id];
    if (detail != null) {
      state.details[flow.id] = detail.copyWith(
        findings: <Finding>[
          for (final (int index, Finding finding) in detail.findings.indexed)
            indices.contains(index)
                ? finding.copyWith(resolved: true)
                : finding,
        ],
      );
    }
    return indices;
  }

  @override
  Future<void> removeRule(RuleId id) async {
    _check();
    _take(id);
    _ruleSetChanged();
  }

  @override
  Future<RuleSet> listRules() async {
    _check();
    return _ruleSet();
  }

  @override
  Future<RuleSet> addRule(Rule rule) async {
    _check();
    if (rule.bundled) {
      // Mirror of `RulesStore::validated`: the flag belongs to the product,
      // and nothing that arrives over the wire carries it.
      throw DaemonException(
        const Diagnostic(
          code: DiagnosticCodes.ruleBundled,
          severity: Severity.error,
          why: 'a rule that arrives over the wire is never bundled',
        ),
      );
    }
    _validate(rule);
    final RuleId? given = rule.id;
    if (given != null && _find(given) != null) {
      throw DaemonException(_duplicateRule(given));
    }
    final Rule stored = rule.copyWith(
      id: given ?? RuleId(_nextRuleId()),
      createdAt: rule.createdAt ?? _clock(),
    );
    _insert(stored, rule.position);
    _ruleSetChanged();
    return _ruleSet();
  }

  @override
  Future<RuleSet> updateRule(Rule rule) async {
    _check();
    final RuleId? id = rule.id;
    final Rule? current = id == null ? null : _find(id);
    if (id == null || current == null) {
      throw DaemonException(_unknownRule(id));
    }
    if (current.bundled) {
      throw DaemonException(_bundled(current, 'changed'));
    }
    _validate(rule);
    final List<Rule> group = _groupOf(current);
    final int at = group.indexWhere((Rule other) => other.id == id);
    final Rule next = rule.copyWith(createdAt: current.createdAt);
    if (_isSession(next) == _isSession(current)) {
      group[at] = next;
    } else {
      // The daemon moves a rule that changes its lifetime into the other
      // group and hangs it at the end: its old place belongs to a list it is
      // no longer in (`rules_store.rs`, `update`).
      group.removeAt(at);
      _groupOf(next).add(next);
    }
    _ruleSetChanged();
    return _ruleSet();
  }

  @override
  Future<RuleSet> reorderRules(List<RuleId> order) async {
    _check();
    _sortByOrder(sessionRules, order);
    _sortByOrder(savedRules, order);
    _ruleSetChanged();
    return _ruleSet();
  }

  @override
  Future<RuleSet> makeRulePermanent(RuleId id) async {
    _check();
    final Rule? current = _find(id);
    if (current == null) {
      throw DaemonException(_unknownRule(id));
    }
    if (current.bundled) {
      throw DaemonException(_bundled(current, 'changed'));
    }
    if (!_isSession(current)) {
      throw DaemonException(
        Diagnostic(
          code: DiagnosticCodes.rulesRequestInvalid,
          severity: Severity.error,
          why: 'the rule ${id.value} is already permanent',
        ),
      );
    }
    sessionRules.removeWhere((Rule rule) => rule.id == id);
    savedRules.add(current.copyWith(expires: const RuleExpiry.never()));
    _ruleSetChanged();
    return _ruleSet();
  }

  @override
  Future<RuleSet> reloadRules() async {
    _check();
    final List<Diagnostic> found = List<Diagnostic>.unmodifiable(
      reloadDiagnostics,
    );
    // A refused file leaves the rules that were in force in force; only a
    // reload without a failure would change anything here, and the fake holds
    // no file to read.
    return _ruleSet(diagnostics: found);
  }

  @override
  Future<DryRun> dryRunRule(Rule rule, {int limit = dryRunScanDefault}) async {
    _check();
    _validate(rule);
    // Zero means "as many as the contract says", not "none": the daemon reads
    // it that way (`daemon/crates/ipc/src/rules.rs`, `dry_run`).
    final int count = limit <= 0 ? dryRunScanDefault : limit;
    final DateTime now = _clock();
    final List<Flow> recorded = state.flows.values.toList()
      ..sort((Flow a, Flow b) => b.receivedAt.compareTo(a.receivedAt));
    final List<Flow> scanned = recorded.take(count).toList();
    return DryRun(
      matches: List<Flow>.unmodifiable(
        scanned.where((Flow flow) => ruleMatchesFlow(rule, flow, now: now)),
      ),
      scanned: scanned.length,
    );
  }

  /// Switches a bundled rule off or back on, the way `RulesStore` does.
  ///
  /// It follows the daemon and not the Rust fake: the store answers
  /// `RULES_010` for every id that names no bundled rule -- an unknown one
  /// and a rule of the person alike, with one sentence for both
  /// (`rules_store.rs`, `set_bundled_disabled`) -- while the Rust fake
  /// (`daemon/crates/ipc/src/fake/mod.rs`) silently ignores such a request
  /// although its comment claims parity. A screen that practised against the
  /// silent variant would learn that a refusal looks like a success.
  @override
  Future<RuleSet> setRuleDisabled(RuleId id, {required bool disabled}) async {
    _check();
    final int at = bundledRules.indexWhere((Rule rule) => rule.id == id);
    if (at < 0) {
      throw DaemonException(_notBundled(id));
    }
    bundledRules[at] = bundledRules[at].copyWith(disabled: disabled);
    _ruleSetChanged();
    return _ruleSet();
  }

  /// Stores [rule] the way the daemon does: an empty id is filled in, the
  /// rule joins its group and the event stream says the rule set changed.
  Rule? _remember(Rule? rule) {
    if (rule == null) {
      return null;
    }
    final Rule stored = rule.id == null
        ? rule.copyWith(id: RuleId(_nextRuleId()), createdAt: _clock())
        : rule;
    _insert(stored, stored.position);
    _ruleSetChanged();
    return stored;
  }

  /// The whole set in evaluation order, each rule carrying its one-based
  /// place inside its own group.
  RuleSet _ruleSet({List<Diagnostic> diagnostics = const <Diagnostic>[]}) {
    final List<Rule> out = <Rule>[];
    for (final List<Rule> group in <List<Rule>>[
      sessionRules,
      savedRules,
      bundledRules,
    ]) {
      for (int i = 0; i < group.length; i++) {
        out.add(group[i].copyWith(position: i + 1));
      }
    }
    return RuleSet(
      rules: List<Rule>.unmodifiable(out),
      diagnostics: diagnostics,
    );
  }

  void _ruleSetChanged() =>
      _emit(FlowEvent.rulesChanged(at: _clock(), revision: ++_ruleRevision));

  /// The rule with [id], from any of the three groups.
  Rule? _find(RuleId id) {
    for (final Rule rule in <Rule>[
      ...sessionRules,
      ...savedRules,
      ...bundledRules,
    ]) {
      if (rule.id == id) {
        return rule;
      }
    }
    return null;
  }

  /// Removes the rule with [id] and answers it, or throws the diagnostic the
  /// daemon would.
  Rule _take(RuleId id) {
    final Rule? current = _find(id);
    if (current == null) {
      throw DaemonException(_unknownRule(id));
    }
    if (current.bundled) {
      throw DaemonException(_bundled(current, 'removed'));
    }
    _groupOf(current).removeWhere((Rule rule) => rule.id == id);
    return current;
  }

  /// Puts [rule] at [position] inside its group; zero means "at the end"
  /// (`rules.proto`).
  void _insert(Rule rule, int position) {
    final List<Rule> group = _groupOf(rule);
    final int at = position <= 0 || position > group.length
        ? group.length
        : position - 1;
    group.insert(at, rule);
  }

  List<Rule> _groupOf(Rule rule) =>
      _isSession(rule) ? sessionRules : savedRules;

  static bool _isSession(Rule rule) => rule.expires is RuleExpirySession;

  /// Sorts [group] by [order]; ids it does not name keep their order and stay
  /// at the end (mirror of `sort_by_order`).
  static void _sortByOrder(List<Rule> group, List<RuleId> order) {
    final List<Rule> rest = List<Rule>.of(group);
    final List<Rule> sorted = <Rule>[];
    for (final RuleId id in order) {
      final int at = rest.indexWhere((Rule rule) => rule.id == id);
      if (at >= 0) {
        sorted.add(rest.removeAt(at));
      }
    }
    group
      ..clear()
      ..addAll(sorted)
      ..addAll(rest);
  }

  /// Refuses what the engine would refuse, with the code and the shape of
  /// `why` the daemon uses: field first, then the reason.
  void _validate(Rule rule) {
    final HostPatternProblem? host = hostPatternProblem(rule.matcher.host);
    if (host != null) {
      throw DaemonException(
        Diagnostic(
          code: DiagnosticCodes.hostPatternInvalid,
          severity: Severity.error,
          why:
              'match.host: host pattern "${rule.matcher.host}" is invalid: '
              '${_hostReason(host)}',
        ),
      );
    }
    if (pathPatternProblem(rule.matcher.path) != null) {
      throw DaemonException(
        Diagnostic(
          code: DiagnosticCodes.pathPatternInvalid,
          severity: Severity.error,
          why:
              'match.path: path regex ${rule.matcher.path} is invalid or '
              'too large',
        ),
      );
    }
  }

  static String _hostReason(HostPatternProblem problem) => switch (problem) {
    HostPatternProblem.empty => 'empty pattern',
    HostPatternProblem.wildcardInLabel => 'a wildcard must be a whole label',
    HostPatternProblem.emptyLabel => 'empty label',
    HostPatternProblem.notAnAddress => 'not an ip address',
    HostPatternProblem.notALabel => 'not a valid label',
  };

  /// Word for word the diagnostics of `daemon/crates/proxy/src/rules_store.rs`
  /// -- code, severity, sentence and fix. A client that learns another
  /// sentence here learns the wrong one.
  static Diagnostic _unknownRule(RuleId? id) => Diagnostic(
    code: DiagnosticCodes.rulesRequestInvalid,
    severity: Severity.error,
    why: 'there is no rule with the id ${id?.value ?? ''}',
  );

  static Diagnostic _duplicateRule(RuleId id) => Diagnostic(
    code: DiagnosticCodes.ruleIdDuplicate,
    severity: Severity.error,
    why: 'the id ${id.value} is already taken; every rule needs its own',
  );

  /// The refusal of a bundled rule carries the way around it as a `FixAction`,
  /// not as a sentence: an own `ask` rule with the same match, to stand in
  /// front of it.
  static Diagnostic _bundled(Rule rule, String verb) => Diagnostic(
    code: DiagnosticCodes.ruleBundled,
    severity: Severity.error,
    why: 'the rule ${rule.id?.value ?? ''} is bundled and cannot be $verb',
    fix: FixAction.addRule(
      rule: Rule(
        action: RuleAction.ask,
        matcher: rule.matcher,
        note: 'overrides the bundled rule above it',
      ),
    ),
  );

  /// The refusal of `Rules(set_disabled)` for anything but a bundled rule.
  ///
  /// One sentence for two cases, exactly as the store has it: an unknown id
  /// and a rule of the person get the same answer, because switching off is
  /// defined for bundled rules alone. No `FixAction` here -- the way around
  /// it is to delete the rule, and deleting is what the row already offers.
  static Diagnostic _notBundled(RuleId id) => Diagnostic(
    code: DiagnosticCodes.ruleBundled,
    severity: Severity.error,
    why:
        'there is no bundled rule with the id ${id.value}; only bundled '
        'rules are disabled instead of removed',
  );

  String _nextRuleId() =>
      '018f0003-0000-7000-8000-${(++_ruleCount).toRadixString(16).padLeft(12, '0')}';

  /// `ListFlows`: filtered, sorted and paged the way the recorder does it.
  ///
  /// The history screen is only honest if it practises against the real
  /// contract: the filter grammar of `daemon/crates/recorder/src/filter.rs`
  /// with its sixteen keys, keyset paging that never duplicates or skips a
  /// row, the four sort keys, and a total that stops counting at
  /// [fakeCountCeiling] and says so in `FlowPage.capped`, exactly as the
  /// recorder does (`backlog/CONVENTIONS.md` 4.14).
  @override
  Future<FlowPage> listFlows(
    FlowFilter filter, {
    int limit = 200,
    String? cursor,
  }) async {
    _check();
    final FakeFlowFilter parsed = FakeFlowFilter.parse(filter.query, _clock());
    final (FakeSortKey sort, bool descending) = FakeFlowFilter.order(
      filter.orderBy,
    );
    final FlowId? since = filter.since;
    final List<Flow> all =
        state.flows.values
            .where(
              (Flow flow) => filter.includePassthrough || !flow.passthrough,
            )
            .where(parsed.matches)
            .where(
              (Flow flow) =>
                  since == null || flow.id.value.compareTo(since.value) > 0,
            )
            .toList()
          ..sort(
            (Flow a, Flow b) =>
                _compareFlows(sort, a, b) * (descending ? -1 : 1),
          );
    final int start = _cursorStart(all, cursor, sort, descending);
    final int size = limit <= 0 ? 200 : (limit > 1000 ? 1000 : limit);
    final int end = start + size < all.length ? start + size : all.length;
    final List<Flow> rows = all.sublist(start, end);
    final bool capped = all.length > fakeCountCeiling;
    return FlowPage(
      flows: rows,
      nextCursor: end < all.length && rows.isNotEmpty
          ? _encodeCursor(rows.last, sort)
          : '',
      total: capped ? fakeCountCeiling : all.length,
      capped: capped,
    );
  }

  /// Where the page after [cursor] begins.
  ///
  /// The id decides, because it is unique and because the row it names is
  /// still in the list in every normal case. Only when that row has gone --
  /// a retention run, a filter that no longer takes it -- does the keyset
  /// comparison take over, and it lands on the first row beyond the cursor
  /// rather than at the top: a page that started over would repeat rows the
  /// person has already read.
  int _cursorStart(
    List<Flow> rows,
    String? cursor,
    FakeSortKey sort,
    bool descending,
  ) {
    if (cursor == null || cursor.isEmpty) {
      return 0;
    }
    final (int ts, String id) = _decodeCursor(cursor);
    final int index = rows.indexWhere((Flow flow) => flow.id.value == id);
    if (index >= 0) {
      return index + 1;
    }
    final DateTime at = DateTime.fromMillisecondsSinceEpoch(ts);
    for (int i = 0; i < rows.length; i++) {
      final int order =
          rows[i].receivedAt.compareTo(at) * (descending ? -1 : 1);
      if (order > 0) {
        return i;
      }
    }
    return rows.length;
  }

  static String _encodeCursor(Flow flow, FakeSortKey sort) {
    final String sortPart = switch (sort) {
      FakeSortKey.ts => '',
      FakeSortKey.host => 't${flow.host}',
      FakeSortKey.duration => 'i${flow.duration?.inMilliseconds ?? -1}',
      FakeSortKey.size => 'i${flow.requestSize + flow.responseSize}',
    };
    final String text =
        '${flow.receivedAt.millisecondsSinceEpoch}\u001f${flow.id.value}'
        '\u001f$sortPart';
    return base64Url.encode(utf8.encode(text)).replaceAll('=', '');
  }

  (int, String) _decodeCursor(String cursor) {
    try {
      final String padded = cursor.padRight(
        cursor.length + (4 - cursor.length % 4) % 4,
        '=',
      );
      final List<String> parts = utf8
          .decode(base64Url.decode(padded))
          .split('\u001f');
      return (int.parse(parts[0]), parts[1]);
    } on Object {
      throw DaemonException(
        const Diagnostic(
          code: 'IPC_005',
          severity: Severity.error,
          why:
              'that is not a cursor from this daemon; ask again without a '
              'cursor to start at the first page',
        ),
      );
    }
  }

  static int _compareFlows(FakeSortKey sort, Flow a, Flow b) {
    final int primary = switch (sort) {
      FakeSortKey.ts => 0,
      FakeSortKey.host => a.host.compareTo(b.host),
      FakeSortKey.duration => (a.duration?.inMilliseconds ?? -1).compareTo(
        b.duration?.inMilliseconds ?? -1,
      ),
      FakeSortKey.size => (a.requestSize + a.responseSize).compareTo(
        b.requestSize + b.responseSize,
      ),
    };
    if (primary != 0) {
      return primary;
    }
    final int arrival = a.receivedAt.compareTo(b.receivedAt);
    return arrival != 0 ? arrival : a.id.compareTo(b.id);
  }

  @override
  Future<FlowDetail> getFlow(FlowId id) async {
    _check();
    final FlowDetail? detail = state.details[id];
    if (detail != null) {
      return detail;
    }
    final Flow? flow = state.flow(id);
    if (flow == null) {
      throw DaemonException(
        Diagnostic(
          code: DiagnosticCodes.flowNotHeld,
          severity: Severity.warning,
          why: 'unknown flow ${id.value}',
        ),
      );
    }
    return FlowDetail(summary: flow);
  }

  @override
  Stream<Uint8List> getBody(BodyRef ref) =>
      getBodyChunks(ref).map((BodyChunk chunk) => chunk.data);

  @override
  Stream<BodyChunk> getBodyChunks(BodyRef ref) async* {
    _check();
    final String key = _hex(ref.sha256);
    final Uint8List? body = state.bodies[key];
    if (body == null || body.isEmpty) {
      return;
    }
    if (!ref.decoded || ref.contentEncoding.isEmpty) {
      yield BodyChunk(data: body, last: true);
      return;
    }
    // Dieselbe Reihenfolge wie im Daemon (`humanitl_ipc::body::deliver`):
    // erst wirklich auspacken, dann das, was dieses Verfahren hier nicht
    // kann, und zuletzt die rohen Bytes mit dem Namen der Kodierung.
    final Uint8List? inflated = _inflate(body, ref.contentEncoding);
    if (inflated != null) {
      yield BodyChunk(data: inflated, last: true);
      return;
    }
    final Uint8List? prepared = state.unpacked[key];
    if (prepared != null) {
      yield BodyChunk(data: prepared, last: true);
      return;
    }
    yield BodyChunk(data: body, last: true, encodingLeft: ref.contentEncoding);
  }

  /// Packt [bytes] aus, wenn dieser Prozess die Kodierung kann.
  ///
  /// Null für alles andere und für einen Strom, der nicht aufgeht: Der Daemon
  /// gibt dann die rohen Bytes samt Namen zurück, und der Fake tut dasselbe.
  static Uint8List? _inflate(Uint8List bytes, String encoding) {
    try {
      return switch (encoding) {
        'gzip' || 'x-gzip' => Uint8List.fromList(gzip.decode(bytes)),
        'deflate' => Uint8List.fromList(zlib.decode(bytes)),
        _ => null,
      };
    } on Object {
      return null;
    }
  }

  // --- Sandbox (HUM-040) ---------------------------------------------------
  //
  // Der Fake spielt genau die Momentaufnahme, die der echte Daemon liefert:
  // dieselben Einhaengungen, dieselbe Umgebung samt einem Geheimnis und
  // dieselbe Kommandozeile. Sie ist als Fake gekennzeichnet, damit niemand
  // eine gemessene Zeile fuer eine gespielte haelt (CONVENTIONS 4.7).

  @override
  Stream<SandboxUpdate> sandboxStatus() async* {
    _check();
    // Wie beim echten Daemon: der Befund ist ein eigenes Ereignis und steckt
    // nicht in der Momentaufnahme. Der Vertrag kennt in `SandboxEvent.Status`
    // kein Feld dafuer, und ein Fake, der eines erfaende, pruefte einen Weg,
    // den es nicht gibt (CONVENTIONS 4.7).
    for (final Diagnostic diagnostic in sandbox.diagnostics) {
      yield SandboxUpdate.diagnostic(diagnostic);
    }
    sandbox = _withResolvedMode(sandbox);
    yield SandboxUpdate.status(sandbox);
  }

  @override
  Stream<SandboxUpdate> planSandbox({
    String? profile,
    WorkMode? workMode,
    String? backend,
  }) async* {
    _check();
    // Das Backend der Sitzung (HUM-440): wie der Daemon die Befunde eines
    // Starts mit diesem Backend, aus [planBackendFindings].
    planBackends.add(backend);
    for (final Diagnostic diagnostic
        in planBackendFindings[backend] ?? const <Diagnostic>[]) {
      yield SandboxUpdate.diagnostic(diagnostic);
    }
    // Der Ordner kommt, wie beim Daemon, aus `sandbox.work_dir`: `setConfig`
    // hat ihn in [sandbox] gelegt (HUM-293).
    sandbox = sandbox.copyWith(
      profile: profile ?? sandbox.profile,
      workMode: workMode ?? sandbox.workMode,
    );
    sandbox = sandbox.copyWith(
      mounts: fakeSandboxMounts(
        workDir: sandbox.workDirHost ?? '',
        workMode: sandbox.workMode,
      ),
      argvPreview: fakeSandboxArgv(
        workDir: sandbox.workDirHost ?? '',
        workMode: sandbox.workMode,
      ),
    );
    sandbox = _withResolvedMode(sandbox);
    yield SandboxUpdate.status(sandbox);
  }

  @override
  Stream<SandboxUpdate> startSandbox({
    String? profile,
    WorkMode? workMode,
    SandboxMode? sandboxMode,
    String? backend,
    String? workDir,
    String? projectId,
  }) async* {
    _check();
    startModes.add(sandboxMode);
    startBackends.add(backend);
    startWorkDirs.add(workDir);
    startProjectIds.add(projectId);
    // Wie der Daemon ab 1.58 (HUM-537): ein Projekt an seiner Kennung, der
    // Ordner aus dem Register.
    final (String? folder, Diagnostic? unknown) = startFolder(
      workDir,
      projectId,
    );
    if (unknown != null) {
      yield SandboxUpdate.diagnostic(unknown);
      return;
    }
    // Wie der Daemon (ADR-0024 Punkt 12): eine Sitzung je Daemon; ein
    // zweiter Start bekommt `CLI_005`, und die laufende bleibt, wie sie ist.
    if (sandbox.isUp) {
      final Diagnostic refusal = Diagnostic(
        code: 'CLI_005',
        severity: Severity.blocking,
        why:
            'a session is already running in this daemon (sandbox '
            '${sandbox.sandboxId ?? 'unknown'}); it keeps its own project '
            'directory, and a second one would not get it. End it where it '
            'was started, or watch it in the app.',
      );
      yield SandboxUpdate.diagnostic(refusal);
      yield SandboxUpdate.status(sandbox);
      return;
    }
    // Das Projekt geht mit dem Start (HUM-537): mitgeschickt gilt sein
    // Ordner, wie beim Daemon, statt `sandbox.work_dir`.
    if (folder != null) {
      sandbox = sandbox.copyWith(workDirHost: folder);
    }
    await for (final SandboxUpdate update in planSandbox(
      profile: profile,
      workMode: workMode,
    )) {
      // Der Plan ist nur die Vorbereitung; gemeldet wird er als `starting`.
      if (update is SandboxUpdateStatus) {
        sandbox = update.status.copyWith(state: SandboxState.starting);
        yield SandboxUpdate.status(sandbox);
      }
    }
    final Diagnostic? refusal =
        sandboxStartFailure ??
        _disposableRefusal(sandboxMode) ??
        // Wie der Daemon (HUM-405): Ein unbestätigter Server des Projekts
        // lässt nichts starten.
        sandbox.llmServer?.unconfirmed ??
        // Wie das Tor des Daemons (HUM-516): eine unbestätigte
        // Cloud-Inferenz ebenso wenig.
        _cloudRefusal();
    if (refusal != null) {
      sandbox = sandbox.copyWith(
        state: SandboxState.failed,
        agentRunning: false,
        diagnostics: <Diagnostic>[...sandbox.diagnostics, refusal],
      );
      yield SandboxUpdate.diagnostic(refusal);
      yield SandboxUpdate.status(sandbox);
      return;
    }
    // Wie beim echten Daemon: die drei Garantien stehen zwischen `starting`
    // und `running`, sie reisen als eigene Ereignisse und nicht in der
    // Momentaufnahme, und eine rote beendet den Start (HUM-041).
    for (final IsolationCheckResult result in isolationChecks) {
      yield SandboxUpdate.check(result);
    }
    final Diagnostic? isolationFailure = _isolationFailure();
    if (isolationFailure != null) {
      sandbox = sandbox.copyWith(
        state: SandboxState.failed,
        agentRunning: false,
        diagnostics: <Diagnostic>[...sandbox.diagnostics, isolationFailure],
      );
      yield SandboxUpdate.diagnostic(isolationFailure);
      yield SandboxUpdate.status(sandbox);
      return;
    }
    _disposableRun = _isDisposable(sandboxMode);
    sandbox = sandbox.copyWith(
      state: SandboxState.running,
      agentRunning: true,
      startedAt: _clock(),
      sandboxId: defaultSandbox,
      // Like the fake daemon (HUM-138): the played agent tries nothing past
      // the proxy, and the sandbox says it counts.
      refusals: const SandboxRefusals(reporting: SandboxRefusalReporting.on),
      // Das Backend der Sitzung und seine Stufe (HUM-440), aus der Liste,
      // die `SandboxBackends` hier spielt.
      backend: startedBackend(backend)?.name ?? sandbox.backend,
      isolationLevel:
          startedBackend(backend)?.isolation ?? sandbox.isolationLevel,
    );
    yield SandboxUpdate.log(
      SandboxLogLine(at: _clock(), text: 'sandbox started, pid 4711 (fake)'),
    );
    yield SandboxUpdate.status(sandbox);
    // Wie der Daemon hält der Strom eines Starts auf Wunsch offen, solange
    // die Sitzung läuft (HUM-537); ein Test gibt ihn frei.
    final Completer<void>? hold = startStreamHold;
    if (hold != null) {
      await hold.future;
    }
  }

  @override
  Stream<SandboxUpdate> stopSandbox() async* {
    _check();
    sandbox = sandbox.copyWith(state: SandboxState.stopping);
    yield SandboxUpdate.status(sandbox);
    sandbox = sandbox.copyWith(
      state: SandboxState.stopped,
      agentRunning: false,
      startedAt: null,
      sandboxId: null,
    );
    yield SandboxUpdate.log(
      SandboxLogLine(at: _clock(), text: 'sandbox stopped (fake)'),
    );
    // Wie der echte Dienst: Jeder Angeschlossene erfaehrt das Ende des
    // Agenten. Was der Fake dabei anders macht, steht an `endTerminals`.
    endTerminals();
    yield SandboxUpdate.status(sandbox);
    // HUM-351: siehe `_endDisposableRun`.
    if (_endDisposableRun() case final DisposableChanges changes) {
      yield SandboxUpdate.changes(changes);
    }
  }

  /// Schickt jedem offenen Terminal das Ende des Agenten, wie der Dienst es
  /// tut.
  ///
  /// Oeffentlich, weil ein Test den Augenblick braucht, in dem eine Sitzung
  /// endet, waehrend ein Fenster zusieht.
  ///
  /// **Der Strom bleibt danach offen, und das ist eine Abweichung mit Grund.**
  /// Der echte Dienst schliesst ihn nach dem `Exit`; hier zu schliessen haengt
  /// den Widget-Test auf, weil das Schliessen die Abonnements abbricht, die
  /// gerade noch dasselbe Ereignis zustellen (gemessen: der Test kommt nicht
  /// zurueck). Fuer die Oberflaeche zaehlt das Ereignis -- daran haengt die
  /// Phase --, und was das Schliessen ausloest, misst
  /// `daemon/crates/ipc/tests/terminal.rs`.
  void endTerminals({int code = 0}) {
    // Die Stroeme weiterer Shells enden wie bei `endShell`: das Exit, dann
    // ist der Strom zu. `endShell` nimmt sie dabei aus `_terminals`, damit
    // die Schleife darunter ihnen kein zweites Exit schickt.
    for (final String id in List<String>.of(_shellTerminals.keys)) {
      endShell(id, code: code);
    }
    for (final StreamController<TerminalFrame> out
        in List<StreamController<TerminalFrame>>.of(_terminals)) {
      if (!out.isClosed) {
        out.add(TerminalExit(code));
      }
    }
    // Die Sitzung ist vorbei, also fuehrt der Fake sie nicht weiter: sonst
    // bekaeme derselbe Strom bei jedem weiteren Stopp ein zweites `Exit`, und
    // die Liste wuechse ueber die Laufzeit eines Fakes hinweg an. Mit der
    // Sitzung faellt der Schreiber-Platz. Im Daemon faellt er, weil der Hub
    // fuer diese Sandbox verschwindet (`daemon/crates/ipc/src/terminal.rs`);
    // hier lebt der Fake ueber den Start hinaus, und ohne diese Zeile bekaeme
    // das erste Fenster der naechsten Sitzung `TERM_001` von einem Schreiber,
    // den es nicht mehr gibt.
    _terminals.clear();
    _terminalWriter = null;
    // Mit der Sitzung enden ihre weiteren Shells (HUM-299, HUM-314).
    _liveShells.clear();
    _shellTerminals.clear();
  }

  @override
  Stream<SandboxUpdate> checkIsolation() async* {
    _check();
    // Wie beim echten Daemon: ohne laufende Sandbox ist nichts gemessen, und
    // was nicht gemessen wurde, wird nicht als Ergebnis gesendet.
    if (sandbox.state != SandboxState.running) {
      yield SandboxUpdate.status(sandbox);
      return;
    }
    for (final IsolationCheckResult result in isolationChecks) {
      yield SandboxUpdate.check(result);
    }
  }

  /// Der Befund, der einen Start beendet, oder `null`, wenn alle drei
  /// Garantien belegt sind. Eine leere Liste ist kein Durchlauf.
  Diagnostic? _isolationFailure() {
    if (isolationChecks.isEmpty) {
      return const Diagnostic(
        code: DiagnosticCodes.isolationNoReport,
        severity: Severity.blocking,
        title: 'Isolation check without a report',
        why:
            'the sandbox reported no isolation check at all; nothing about '
            'its isolation is proven',
      );
    }
    for (final IsolationCheckResult result in isolationChecks) {
      if (!result.passed) {
        // Rot bleibt rot, auch ohne Befund daneben: geprueft wird `passed`,
        // nie das Vorhandensein des Befunds. Derselbe Boden wie `code_of` im
        // Daemon (`daemon/crates/ipc/src/sandbox.rs`).
        return result.diagnostic ??
            Diagnostic(
              code: _isolationCodeOf(result.check),
              severity: Severity.blocking,
              title: switch (result.check) {
                IsolationCheck.noNetworkInterface =>
                  'Isolation check 1: a network interface exists',
                IsolationCheck.singleSocket =>
                  'Isolation check 2: more than one socket',
                IsolationCheck.seccompActive =>
                  'Isolation check 3: seccomp not in effect',
              },
              why:
                  '${result.check.name}: ${result.evidence} '
                  '(no finding came with it)',
            );
      }
    }
    return null;
  }

  /// Der schreibende Terminal-Client, oder `null`.
  ///
  /// Der echte Daemon fuehrt genau einen; ein zweiter bekommt `TERM_001` und
  /// sein Strom endet (CONVENTIONS 4.10). Der Fake fuehrt denselben Platz,
  /// damit die Oberflaeche nicht gegen ein Verhalten uebt, das der Daemon
  /// ablehnt.
  ///
  /// Der Platz haelt den Strom seines Besitzers und nicht nur ein Ja/Nein,
  /// weil er zwei Besitzer nacheinander haben kann: Beim Ende des Agenten
  /// faellt er, und das naechste Fenster darf schreiben. Ein Flag wuerde dann
  /// vom Abschied des alten Besitzers geloescht -- mitten in der Sitzung des
  /// neuen, der ihn gerade haelt.
  StreamController<TerminalFrame>? _terminalWriter;

  /// Die offenen Terminal-Stroeme dieser Sitzung.
  ///
  /// Der echte Daemon schickt jedem Angeschlossenen `Exit` und schliesst,
  /// wenn der Agent endet (`daemon/crates/ipc/src/terminal.rs`). Ohne diese
  /// Liste endete der Fake stumm, und die Oberflaeche uebte gegen einen
  /// Ablauf, den es nicht gibt: Ein Fenster bliebe fuer immer `attached`.
  final List<StreamController<TerminalFrame>> _terminals =
      <StreamController<TerminalFrame>>[];

  /// Wie viele Terminal-Stroeme der Fake gerade fuehrt. Ein Test misst daran,
  /// dass keiner der drei Wege hinaus (Detach, Abbrechen, Ende des Agenten)
  /// einen Controller stehen laesst.
  int get openTerminals => _terminals.length;

  @override
  Stream<TerminalFrame> terminal(Stream<TerminalCommand> input) {
    _check();
    // Geschoben und nicht gezogen: Ein `async*`-Erzeuger, der auf die naechste
    // Nachricht wartet, laesst sich nicht abbrechen -- er haelt erst am
    // naechsten `yield`, und der kommt nie, wenn niemand mehr tippt. Ein
    // Abmelden am Terminal haenge dann fuer immer.
    final StreamController<TerminalFrame> out =
        StreamController<TerminalFrame>();
    StreamSubscription<TerminalCommand>? source;
    bool opened = false;
    bool writes = false;

    void release() {
      // Ein Strom an einer weiteren Shell faellt aus ihrer Liste, sobald er
      // abhaengt oder abgebrochen wird (HUM-314).
      _forgetShellStream(out);
      if (writes) {
        if (identical(_terminalWriter, out)) {
          _terminalWriter = null;
        }
        writes = false;
      }
    }

    void finish() {
      release();
      _terminals.remove(out);
      unawaited(source?.cancel());
      source = null;
      if (!out.isClosed) {
        unawaited(out.close());
      }
    }

    void onCommand(TerminalCommand command) {
      // Nach dem Ende einer Shell ist ihr Strom zu (HUM-314); was danach
      // noch kommt, faellt weg.
      if (out.isClosed) {
        return;
      }
      if (!opened) {
        // Die erste Nachricht ist `Open`; alles davor gehoert niemandem.
        if (command is TerminalDetach) {
          finish();
          return;
        }
        if (command is! TerminalOpen) {
          return;
        }
        opened = true;
        // Das Terminal einer weiteren Shell (HUM-314): eigener Weg, der
        // Schreibplatz des Agenten bleibt unberuehrt.
        if (command.shellId.isNotEmpty) {
          if (!_openShellTerminal(command, out)) {
            finish();
            return;
          }
          writes = !command.readOnly;
          return;
        }
        writes = !command.readOnly;
        if (writes && _terminalWriter != null) {
          writes = false;
          out.add(
            const TerminalFinding(
              Diagnostic(
                code: DiagnosticCodes.terminalSecondWriter,
                severity: Severity.error,
                title: 'A second writing terminal client was refused',
                why: 'this session already has a terminal client that writes',
              ),
            ),
          );
          finish();
          return;
        }
        if (writes) {
          _terminalWriter = out;
        }
        out
          ..add(
            TerminalGeometry(
              cols: command.cols == 0 ? 80 : command.cols,
              rows: command.rows == 0 ? 24 : command.rows,
            ),
          )
          ..add(
            TerminalOutput(
              Uint8List.fromList(
                utf8.encode('humanitl fake terminal: input is echoed\r\n'),
              ),
            ),
          );
        return;
      }
      switch (command) {
        // Was ein Leser schickt, faellt weg -- im Daemon, nicht im Client.
        case TerminalKeys(bytes: final Uint8List bytes) when writes:
          out.add(TerminalOutput(bytes));
        case TerminalResize(cols: final int cols, rows: final int rows)
            when writes:
          out.add(TerminalGeometry(cols: cols, rows: rows));
        case TerminalDetach():
          finish();
        case TerminalOpen():
        case TerminalKeys():
        case TerminalResize():
          break;
      }
    }

    _terminals.add(out);
    source = input.listen(onCommand, onDone: finish);
    out.onCancel = () {
      release();
      // Ein Abbrechen des Abonnements loest kein `onDone` aus, also raeumt
      // `finish()` hier nichts auf; ohne diese Zeile bliebe der Controller
      // fuer immer in `_terminals` stehen.
      _terminals.remove(out);
      final StreamSubscription<TerminalCommand>? pending = source;
      source = null;
      return pending?.cancel();
    };
    return out.stream;
  }

  // --- Schreibweg des TLS-Fixes (HUM-151) ---------------------------------
  //
  // Der Fake haelt die Tuer so schmal wie der Daemon: `sandbox.env.<NAME>`
  // mit Grossbuchstaben, Ziffern und `_` im Namen und genau dem Zertifikat,
  // das die Sandbox einhaengt, als Wert; alles andere ist `CONFIG_014`. Ein
  // Fake, der jeden Schluessel annaehme, liesse die Oberflaeche gegen einen
  // Schreibweg ueben, den es nicht gibt (CONVENTIONS 4.7).

  @override
  Future<void> setConfig(
    String key,
    String value, {
    String? expectedServer,
  }) async {
    _check();
    if (setConfigFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    // Wie der Daemon (HUM-534): ein gesperrter Schluessel ist nur lesbar.
    if (policyLocks[key] case final String lockedBy) {
      throw DaemonException(
        Diagnostic(
          code: 'AGENT_010',
          severity: Severity.blocking,
          why: 'the company lock $lockedBy fixes $key; writing it is refused',
        ),
      );
    }
    // Dieselbe Pruefung wie der Daemon (HUM-289): ein Wert fuer die Ansicht
    // eines Servers geht nicht in die eines anderen.
    final bool view = key == FormKeys.llmEndpoint || key == FormKeys.llmModels;
    if (expectedServer case final String expected
        when expected.isNotEmpty && expected != activeServer) {
      _refuseServers(
        '$key was entered for the server $expected, and the active server is '
        '${activeServer.isEmpty ? 'none' : activeServer} now',
      );
    }
    if (view &&
        (expectedServer == null || expectedServer.isEmpty) &&
        savedServers.isNotEmpty) {
      _refuseServers(
        '$key was not written: saved model servers exist, and the request '
        'names none',
      );
    }
    if (FormKeys.all.contains(key) ||
        key == FormKeys.agentsAutoUpdate ||
        key == FormKeys.llmCheckOnSetup) {
      _setFormValue(key, value);
      configWrites.add((key, value));
      if (view && activeServer.isNotEmpty) {
        _mirrorIntoActive(key, value);
      }
      // Der gespeicherte Ordner gilt fuer den naechsten Plan und Start; eine
      // laufende Sandbox behaelt ihren (HUM-293, wie HUM-277).
      if (key == FormKeys.sandboxWorkDir && !sandbox.isUp) {
        sandbox = sandbox.copyWith(workDirHost: value == '-' ? null : value);
      }
      // Wie der Daemon (HUM-534): jeder Abonnent erfaehrt die Aenderung.
      _emit(FlowEvent.configChanged(at: _clock(), keys: <String>[key]));
      return;
    }
    // Die Schlüssel je Agent (HUM-521), wie `is_form_key` im Daemon.
    if (writeAgentSetting(key, value)) {
      configWrites.add((key, value));
      _emit(FlowEvent.configChanged(at: _clock(), keys: <String>[key]));
      return;
    }
    const String prefix = 'sandbox.env.';
    final String name = key.startsWith(prefix)
        ? key.substring(prefix.length)
        : '';
    // Dieselbe Regel wie `config_rpc::accepted` im Daemon: kein Name, der mit
    // einer Ziffer beginnt, und keiner der drei Loader-Schluessel
    // (`LOADER_ENV_KEYS` in `daemon/crates/config/src/env.rs`).
    const Set<String> loaderKeys = <String>{
      'LD_PRELOAD',
      'LD_AUDIT',
      'LD_LIBRARY_PATH',
    };
    if (!RegExp(r'^[A-Z_][A-Z0-9_]*$').hasMatch(name) ||
        loaderKeys.contains(name) ||
        value != '/etc/humanitl/ca.crt') {
      throw DaemonException(
        Diagnostic(
          code: 'CONFIG_014',
          severity: Severity.error,
          why:
              'SetConfig did not write this: "$key" is not one of the '
              'settings of the form, and not sandbox.env.<NAME> set to '
              '/etc/humanitl/ca.crt. Anything else goes into config.toml by '
              'hand (humanitl config edit).',
        ),
      );
    }
    configWrites.add((key, value));
  }

  // --- Doctor und Endpunkt-Probe (HUM-075, HUM-044) ---------------------
  //
  // Der Fake hat keine Maschine, die er lesen koennte, und kein Netz, das er
  // ansprechen duerfte. Beide Antworten sind deshalb als Fake gekennzeichnet,
  // und die Vorgabe des Doctors ist nicht gruen: `ok`, weil niemand
  // nachgesehen hat, ist genau die Luege, gegen die der echte Doctor gebaut
  // ist (`daemon/crates/ipc/src/fake/mod.rs`, CONVENTIONS 4.7).

  @override
  Future<DoctorReport> doctor() async {
    _check();
    doctorCalls++;
    return doctorReport;
  }

  @override
  Future<LlmProbe> probeLlm(
    String endpoint, {
    Duration? timeout,
    String? apiKey,
    bool useStoredKey = false,
    String? server,
  }) async {
    _check();
    probedEndpoints.add(endpoint);
    probedServers.add(server ?? '');
    // Nur die Art, nie der Schluessel: Auch ein Fake haelt keinen Wert, den
    // ein Test aus Versehen zeigen koennte (HUM-140).
    probeKeyUses.add(
      apiKey != null && apiKey.isNotEmpty
          ? ProbeKeyUse.typed
          : useStoredKey
          ? ProbeKeyUse.stored
          : ProbeKeyUse.none,
    );
    if (llmProbeFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    // Was der echte Dienst nicht lesen kann, beantwortet auch der Fake nicht
    // mit einer erfundenen Modellliste: `LLM_007`, wie dort. Ein leerer
    // Endpunkt ist keine URL und wird nicht durch einen anderen ersetzt --
    // sonst uebte die Oberflaeche gegen einen Fehlerfall, den sie nie sieht.
    if (!_isUsableEndpoint(endpoint)) {
      throw DaemonException(
        Diagnostic(
          code: 'LLM_007',
          severity: Severity.blocking,
          title: 'LLM endpoint is not a readable HTTP address',
          why:
              'llm.endpoint must be an absolute http or https URL with a host; '
              '"$endpoint" is not one',
        ),
      );
    }
    final bool keySent =
        (apiKey != null && apiKey.isNotEmpty) ||
        (useStoredKey && _storedKeyGoesTo(endpoint, server));
    if (llmProbe case final LlmProbe fixed) {
      return fixed.copyWith(endpoint: endpoint, keySent: keySent);
    }
    // Ob der Endpunkt privat ist, wird am Namen entschieden und nicht
    // geraten; alles, was sich nicht als privat lesen laesst, zaehlt als
    // nicht privat -- die vorsichtige Seite, denn nur dann warnt die
    // Oberflaeche mit `LLM_006`.
    final bool private = _looksPrivate(endpoint);
    return LlmProbe(
      endpoint: endpoint,
      models: <String>[
        for (final String model in <String>['qwen2.5-coder:14b', 'llama3.1:8b'])
          '$fakeNothingMeasured: $model',
      ],
      flavor: LlmFlavor.ollama,
      // Null und keine Zahl: eine Latenz saehe in einem Screenshot wie eine
      // Messung aus.
      latencyMs: 0,
      endpointIsPrivate: private,
      keySent: keySent,
      diagnostics: <Diagnostic>[
        if (!private)
          Diagnostic(
            code: 'LLM_006',
            severity: Severity.info,
            title: 'LLM endpoint is not on a private network',
            why:
                '$endpoint is not on a private network. Traffic to this '
                'address bypasses the queue, so only put a machine you '
                'control here.',
          ),
      ],
    );
  }

  @override
  Stream<LlmServer> discoverLlm({
    String? subnet,
    List<int> ports = const <int>[],
  }) async* {
    _check();
    discoverCalls.add(subnet ?? '(default route)');
    if (llmDiscoverFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    // Ein Netz, das weiter ist als ein /24, weist der Dienst zurueck, bevor er
    // ein Paket schickt; der Fake tut dasselbe, damit die Oberflaeche gegen
    // die echte Weigerung uebt und nicht gegen eine leere Liste.
    if (subnet != null && !_isLocalScale(subnet)) {
      throw DaemonException(
        Diagnostic(
          code: 'LLM_008',
          severity: Severity.error,
          title: 'The network search cannot run',
          why:
              '$subnet is wider than the /24 this search stays in: it would be '
              'connection attempts into a network that may not be yours',
        ),
      );
    }
    final List<LlmServer> servers = llmServers ?? _defaultServers();
    for (final LlmServer server in servers) {
      // Die Zeilen kommen nacheinander, wie beim echten Scan; ohne diese Pause
      // uebte kein Test die Liste, die waehrend der Suche waechst.
      await Future<void>.delayed(const Duration(milliseconds: 30));
      yield server;
    }
  }

  /// Die Vorgabe: der Server aus der Sitzung, mit dem Vermerk, dass hier
  /// nichts gemessen wurde.
  List<LlmServer> _defaultServers() {
    final Uri? endpoint = Uri.tryParse(sandbox.llmEndpoint);
    final String host = endpoint?.host.isNotEmpty ?? false
        ? endpoint!.host
        : '192.168.1.50';
    final int port = (endpoint?.hasPort ?? false) ? endpoint!.port : 11434;
    return <LlmServer>[
      LlmServer(
        host: host,
        port: port,
        flavor: LlmFlavor.ollama,
        models: <String>[
          for (final String model in <String>[
            'qwen2.5-coder:14b',
            'llama3.1:8b',
          ])
            '$fakeNothingMeasured: $model',
        ],
        // Null und keine Zahl, aus demselben Grund wie bei der Probe.
        latencyMs: 0,
      ),
    ];
  }

  /// Ob die Netz-Angabe ein /24 oder enger ist.
  static bool _isLocalScale(String subnet) {
    final List<String> parts = subnet.split('/');
    if (parts.length != 2) {
      return false;
    }
    final int? prefix = int.tryParse(parts[1]);
    return prefix != null && prefix >= 24 && prefix <= 32;
  }

  /// Ob der Endpunkt eine absolute http- oder https-URL mit Host ist, wie
  /// `validate::llm_endpoint` sie verlangt.
  static bool _isUsableEndpoint(String endpoint) {
    final Uri? url = Uri.tryParse(endpoint.trim());
    if (url == null || !url.hasScheme || url.host.isEmpty) {
      return false;
    }
    return url.scheme == 'http' || url.scheme == 'https';
  }

  /// Spiegel von `looks_private` im Rust-Fake: Loopback, RFC 1918 und die
  /// vier Namensendungen des eigenen Netzes.
  static bool _looksPrivate(String endpoint) {
    final String host = (Uri.tryParse(endpoint.trim())?.host ?? '')
        .toLowerCase();
    if (host.isEmpty) {
      return false;
    }
    if (host == 'localhost' || host == '::1') {
      return true;
    }
    for (final String suffix in <String>[
      '.local',
      '.lan',
      '.home.arpa',
      '.internal',
    ]) {
      if (host.endsWith(suffix)) {
        return true;
      }
    }
    final List<int>? octets = _ipv4(host);
    if (octets == null) {
      return false;
    }
    return octets[0] == 127 ||
        octets[0] == 10 ||
        (octets[0] == 192 && octets[1] == 168) ||
        (octets[0] == 172 && octets[1] >= 16 && octets[1] <= 31) ||
        (octets[0] == 169 && octets[1] == 254) ||
        (octets[0] == 100 && octets[1] >= 64 && octets[1] <= 127);
  }

  /// Die vier Zahlen einer IPv4-Adresse, oder null.
  static List<int>? _ipv4(String host) {
    final List<String> parts = host.split('.');
    if (parts.length != 4) {
      return null;
    }
    final List<int> octets = <int>[];
    for (final String part in parts) {
      final int? value = int.tryParse(part);
      if (value == null || value < 0 || value > 255) {
        return null;
      }
      octets.add(value);
    }
    return octets;
  }

  // --- Audit (HUM-051) -------------------------------------------------------
  //
  // Die Kette des Fakes ist erfunden, und sie sagt das auch: Die Hashes sind
  // aus der Nummer gerechnet, nicht aus dem Inhalt. Was sie richtig nachbildet,
  // ist die **Form** -- kanonische Zeile mit acht Feldern nach Schlüsseln
  // sortiert, laufende Nummern ohne Lücke, Anker alle `auditAnchorEvery`
  // Records --, denn genau diese Form liest der Bildschirm.

  /// Wie viele Records die Kette des Fakes hat.
  int auditRecordCount = fakeAuditRecordCount;

  /// Jeder wievielte Record ein Anker ist; die Vorgabe von
  /// `audit.anchor_every`.
  int auditAnchorEvery = 100;

  /// Wahr, wenn die Prüfung eine gebrochene Kette melden soll.
  ///
  /// Das ist die Flagge aus Schritt 1 von HUM-051: Ohne sie antwortet
  /// `Audit(verify)` mit `Ok`, mit ihr mit dem Bruch ab
  /// [auditBreakSeq] und dem Befund `AUDIT_001`, so wie ihn
  /// `humanitl_audit::VerifyReport::diagnostic` baut.
  bool auditChainBroken = false;

  /// Ab welcher Nummer die Kette bricht, wenn [auditChainBroken] gesetzt ist.
  int auditBreakSeq = 150;

  /// Warum sie bricht.
  AuditBreakReason auditBreakReason = AuditBreakReason.hashMismatch;

  /// Was `Audit(verify)` an Warnungen meldet, auch wenn die Kette hält.
  List<AuditWarning> auditWarnings = const <AuditWarning>[];

  /// Jeder Export, den der Fake angenommen hat, in der Reihenfolge der Aufrufe.
  ///
  /// Ein Test misst daran, dass der Zeitraum der Filterleiste wirklich an den
  /// Daemon geht und nicht in der Oberfläche stecken bleibt.
  final List<FakeAuditExport> auditExports = <FakeAuditExport>[];

  /// Jede Abfrage, die der Fake bekommen hat, mit Filter und Cursor.
  final List<({AuditFilter filter, int limit, String cursor})> auditQueries =
      <({AuditFilter filter, int limit, String cursor})>[];

  /// Der Befund, mit dem jede Audit-Operation scheitert. `null` heißt: keiner.
  Diagnostic? auditFailure;

  /// Falsch spielt einen Daemon, der die Anker nicht meldet
  /// (`AuditResponse.anchors_reported`): Der Kopf trägt dann keine Zahl der
  /// Anker und keinen Zeitpunkt des letzten, statt einer erfundenen Null.
  bool auditAnchorsReported = true;

  /// Wie oft `Audit(verify)` gerufen wurde. Eine Prüfung, die sich von selbst
  /// wiederholte, fiele hier auf.
  int auditVerifyCalls = 0;

  /// Die Kette, jüngster Record zuerst.
  List<AuditRecordRow> get auditRecords =>
      fakeAuditChain(count: auditRecordCount);

  @override
  Future<AuditHead> auditHead() async {
    _check();
    _raiseAuditFailure();
    final List<AuditRecordRow> chain = auditRecords;
    if (chain.isEmpty) {
      return AuditHead.empty;
    }
    final AuditRecordRow head = chain.first;
    final int anchors = auditAnchorEvery <= 0
        ? 0
        : head.seq ~/ auditAnchorEvery;
    final int lastAnchorSeq = anchors * auditAnchorEvery;
    return AuditHead(
      seq: head.seq,
      hash: fakeAuditHash(head.seq),
      records: chain.length,
      anchors: auditAnchorsReported ? anchors : null,
      lastAnchorAt: !auditAnchorsReported || lastAnchorSeq == 0
          ? null
          : fakeAuditTimestamp(lastAnchorSeq),
    );
  }

  @override
  Future<AuditReport> auditVerify() async {
    auditVerifyCalls++;
    _check();
    _raiseAuditFailure();
    final List<AuditRecordRow> chain = auditRecords;
    if (!auditChainBroken) {
      return AuditReport(
        ok: true,
        records: chain.length,
        warnings: List<AuditWarning>.unmodifiable(auditWarnings),
      );
    }
    // Vor dem Bruch halten die Records; das ist genau die Zahl, die der
    // Bericht des Daemons in `records` trägt.
    final int held = auditBreakSeq > 0 ? auditBreakSeq - 1 : 0;
    return AuditReport(
      ok: false,
      records: held,
      firstBadSeq: auditBreakSeq,
      reason: auditBreakReason,
      warnings: List<AuditWarning>.unmodifiable(auditWarnings),
      diagnostic: fakeAuditBrokenDiagnostic(
        firstBadSeq: auditBreakSeq,
        reason: auditBreakReason,
        held: held,
      ),
    );
  }

  @override
  Future<AuditPage> auditQuery(
    AuditFilter filter, {
    int limit = auditPageSize,
    String? cursor,
  }) async {
    _check();
    auditQueries.add((filter: filter, limit: limit, cursor: cursor ?? ''));
    _raiseAuditFailure();
    final List<AuditRecordRow> matching = auditRecords
        .where((AuditRecordRow row) => _auditMatches(row, filter))
        .toList();
    final int size = limit <= 0 ? auditPageSize : limit;
    // Der Cursor gehört dem untersten Record der letzten Seite: Die nächste
    // Seite beginnt unter seiner Nummer. Eine Nummer und kein Index, damit
    // ein Record, der dazwischen wegfällt, keine Seite verschiebt.
    final int after = int.tryParse(cursor ?? '') ?? 0;
    final List<AuditRecordRow> rest = after <= 0
        ? matching
        : matching.where((AuditRecordRow row) => row.seq < after).toList();
    final List<AuditRecordRow> rows = rest.take(size).toList();
    return AuditPage(
      rows: List<AuditRecordRow>.unmodifiable(rows),
      nextCursor: rows.length < rest.length ? '${rows.last.seq}' : '',
      total: matching.length,
    );
  }

  @override
  Future<AuditExport> auditExport({
    required AuditExportFormat format,
    required String outPath,
    DateTime? from,
    DateTime? to,
  }) async {
    _check();
    auditExports.add(
      FakeAuditExport(format: format, outPath: outPath, from: from, to: to),
    );
    _raiseAuditFailure();
    final int records = auditRecords
        .where(
          (AuditRecordRow row) =>
              _auditMatches(row, AuditFilter(from: from, to: to)),
        )
        .length;
    return AuditExport(path: outPath, records: records);
  }

  /// Wirft den eingestellten Befund, falls einer eingestellt ist.
  void _raiseAuditFailure() {
    final Diagnostic? failure = auditFailure;
    if (failure != null) {
      throw DaemonException(failure);
    }
  }

  /// Ob [row] dem Filter entspricht. Beide Zeitgrenzen schließen ein.
  bool _auditMatches(AuditRecordRow row, AuditFilter filter) {
    if (filter.kindPrefix.isNotEmpty &&
        !row.kind.startsWith(filter.kindPrefix)) {
      return false;
    }
    if (filter.session.isNotEmpty && row.session != filter.session) {
      return false;
    }
    final DateTime? at = row.time;
    if (at == null) {
      return filter.from == null && filter.to == null;
    }
    if (filter.from case final DateTime from when at.isBefore(from.toUtc())) {
      return false;
    }
    if (filter.to case final DateTime to when at.isAfter(to.toUtc())) {
      return false;
    }
    return true;
  }

  @override
  Future<void> close() async {
    _closed = true;
    await _live.close();
  }

  void _check() {
    if (_closed) {
      throw StateError('FakeDaemonClient is closed');
    }
    if (_offline) {
      throw DaemonException(
        ClientDiagnostics.daemonUnreachable(
          socketPath: defaultSocket,
          detail: 'connection refused',
          fake: true,
        ),
      );
    }
  }

  @override
  void _emit(FlowEvent event) {
    _apply(event);
    _live.add(event);
  }

  bool _isPassthrough(FlowEvent event) {
    final FlowId? id = event.flowId;
    return id != null && (state.flow(id)?.passthrough ?? false);
  }

  /// Keeps [state] in step with the events, the way the daemon's automaton
  /// would; the queue of HUM-020 reads the same events, so the two agree.
  void _apply(FlowEvent event) {
    switch (event) {
      case FlowEventReceived(:final flow):
        state.flows[flow.id] = flow;
      case FlowEventAnalyzed(:final flowId, :final findings):
        state.update(
          flowId,
          (Flow flow) => flow.copyWith(
            state: FlowState.analyzed,
            findingCount: findings.length,
          ),
        );
        final FlowDetail? detail = state.details[flowId];
        if (detail != null) {
          state.details[flowId] = detail.copyWith(findings: findings);
        }
      case FlowEventHeld(:final flowId, :final deadline):
        state.update(
          flowId,
          (Flow flow) =>
              flow.copyWith(state: FlowState.held, deadline: deadline),
        );
      case FlowEventDecided(
        :final flowId,
        :final kind,
        :final source,
        :final blockReason,
        :final ruleId,
        :final note,
        :final unresolvedFindings,
      ):
        state.update(
          flowId,
          (Flow flow) => flow.copyWith(
            state: FlowState.decided,
            decision: kind,
            decisionSource: source,
            blockReason: blockReason,
            // The trail of open findings, as the daemon records it (HUM-160).
            unresolvedFindings: unresolvedFindings,
            // The note of a block belongs to the row, exactly as the recorder
            // stores it in the daemon: only where a person decided (HUM-117).
            decisionNote: humanBlockNote(
              kind: kind,
              blockReason: blockReason,
              source: source,
              note: note,
            ),
            ruleId: ruleId,
            edited: kind == DecisionKind.allowEdited,
            deadline: null,
            status: kind == DecisionKind.block
                ? 403
                : kind == DecisionKind.timedOut
                ? 504
                : flow.status,
          ),
        );
      case FlowEventForwarded(:final flowId):
        state.update(
          flowId,
          (Flow flow) => flow.copyWith(state: FlowState.forwarded),
        );
      case FlowEventResponseHeaders(:final flowId, :final head):
        state.update(
          flowId,
          (Flow flow) =>
              flow.copyWith(state: FlowState.responded, status: head.status),
        );
      case FlowEventRecorded(:final flowId):
        state.update(
          flowId,
          (Flow flow) => flow.copyWith(state: FlowState.recorded),
        );
      case FlowEventTimedOut(:final flowId):
        state.update(
          flowId,
          (Flow flow) => flow.copyWith(
            state: FlowState.decided,
            decision: DecisionKind.timedOut,
            decisionSource: DecisionSource.timeout,
            blockReason: BlockReason.timeout,
            status: 504,
            deadline: null,
          ),
        );
      case FlowEventFailed(:final flowId, :final error):
        state.update(
          flowId,
          (Flow flow) =>
              flow.copyWith(state: FlowState.failed, upstreamError: error),
        );
      // Die Ansage der harten Sperre steht am Flow, wie im Daemon (HUM-159).
      case FlowEventDiagnostic(:final diagnostic, flowId: final FlowId id?)
          when diagnostic.code == DiagnosticCodes.sendRefused:
        state.update(id, (Flow flow) => flow.copyWith(sendRefusal: diagnostic));
      case FlowEventResponseChunk() ||
          FlowEventLagged() ||
          FlowEventDiagnostic() ||
          FlowEventRulesChanged() ||
          FlowEventAgentAsk() ||
          FlowEventInterceptChanged() ||
          FlowEventConfigChanged() ||
          FlowEventOpenInApp():
        break;
    }
  }

  /// `hold.hard_block_checksum_secrets` of this fake (HUM-159).
  ///
  /// Mit dem Schalter weist [decide] ein `Allow` auf jeden gehaltenen Flow
  /// zurück, dessen Detail einen prüfsummen-bestätigten Fund der vier Arten
  /// trägt (`hard_blocks` im Daemon), auch wenn im Strom keine Ansage kam:
  /// Das ist der Client, der nach der Ansage startete. Ein Flow, dessen
  /// Ansage im Skript steht, wird unabhängig vom Schalter zurückgewiesen.
  bool hardBlockChecksumSecrets = false;

  /// Why [decision] on [flow] is refused under the hard block, or null.
  Diagnostic? _sendRefusal(Flow flow, Decision decision) {
    if (decision is! DecisionAllow) {
      return null;
    }
    final Diagnostic? announced = flow.sendRefusal;
    if (announced != null) {
      return announced;
    }
    if (!hardBlockChecksumSecrets) {
      return null;
    }
    final Finding? secret = state.details[flow.id]?.findings
        .where(
          (Finding finding) =>
              finding.tier == FindingTier.checksum &&
              (const <String>{
                    'iban',
                    'credit_card',
                    'jwt',
                  }.contains(finding.kind) ||
                  finding.kind.startsWith('api_key')),
        )
        .firstOrNull;
    if (secret == null) {
      return null;
    }
    return Diagnostic(
      code: DiagnosticCodes.sendRefused,
      severity: Severity.blocking,
      title: 'Confirmed secret locked',
      why:
          'the request carries a checksum-confirmed ${secret.kind} in the '
          '${secret.location.name} and hold.hard_block_checksum_secrets is '
          'on, so it cannot leave this machine unchanged; nothing was sent',
      fix: const FixAction.changeSetting(
        key: 'hold.hard_block_checksum_secrets',
        value: 'false',
      ),
    );
  }

  static String _hex(List<int> bytes) =>
      bytes.map((int b) => b.toRadixString(16).padLeft(2, '0')).join();

  /// [count] held requests to well-known hosts, one every [spacing], each
  /// held for [budget]; the queue of HUM-020 is measured against it.
  static List<ScriptedEvent> burstScript({
    required int count,
    required Duration spacing,
    required Duration budget,
  }) {
    // Host, die registrierbare Domain und die Katalog-Kennung, die der Daemon
    // dazu nennt. `googleapis.com` steht selbst in der Public Suffix List, also
    // ist `storage.googleapis.com` die Domain und nicht ihre Unterdomain. Die
    // Kennungen sind die aus `catalog/domains.yaml`; ein Ziel, das dort nicht
    // steht, trägt hier die leere Kennung, wie der Daemon sie schickte
    // (HUM-094).
    const List<(Method, String, String, String, String)> targets =
        <(Method, String, String, String, String)>[
          (Method.get, 'registry.npmjs.org', 'npmjs.org', 'npm', '/react'),
          (Method.post, 'api.github.com', 'github.com', 'github', '/graphql'),
          (Method.get, 'pypi.org', 'pypi.org', 'pypi', '/simple/requests/'),
          (
            Method.put,
            'storage.googleapis.com',
            'storage.googleapis.com',
            '',
            '/bucket/object.json',
          ),
          (
            Method.get,
            'crates.io',
            'crates.io',
            'crates-io',
            '/api/v1/crates/serde',
          ),
          (Method.delete, 'api.example.org', 'example.org', '', '/v1/items/42'),
        ];
    final List<ScriptedEvent> events = <ScriptedEvent>[];
    for (int i = 0; i < count; i++) {
      final (
        Method method,
        String host,
        String apex,
        String catalogId,
        String path,
      ) = targets[i % targets.length];
      final _ScriptedFlow flow = _ScriptedFlow(
        id: FlowId(
          '018f0002-0000-7000-8000-${(i + 1).toRadixString(16).padLeft(12, '0')}',
        ),
        method: method,
        host: host,
        apex: apex,
        catalogId: catalogId,
        path: '$path?n=$i',
        originTool: 'burst',
        body: method == Method.get ? '' : '{"n": $i}',
      );
      final Duration at = spacing * i;
      events
        ..add(flow.received(at))
        ..add(flow.analyzed(at + const Duration(milliseconds: 5), const []))
        ..add(flow.held(at + const Duration(milliseconds: 10), budget));
    }
    return events;
  }

  /// One held request whose body is eight mebibytes of JSON.
  ///
  /// The point of the scenario is what the surface does with it: the queue has
  /// to stay scrollable while the body is taken apart, and the tree has to
  /// appear (HUM-030 acceptance criteria). The address in the last record is
  /// reported as a finding, so the chips and the jump have a target.
  static List<ScriptedEvent> bigBodyScript() {
    final String body = bigBodyJson();
    final int mail = body.lastIndexOf('big.body@example.org');
    final _ScriptedFlow flow = _ScriptedFlow(
      id: const FlowId('018f0004-0000-7000-8000-000000000001'),
      method: Method.post,
      host: 'api.example.org',
      apex: 'example.org',
      path: '/v1/import',
      originTool: 'opencode',
      headers: const <Header>[Header(name: 'content-type', value: <int>[])],
      body: body,
    );
    return <ScriptedEvent>[
      flow.received(const Duration(milliseconds: 50)),
      flow.analyzed(const Duration(milliseconds: 80), <Finding>[
        Finding(
          kind: 'email',
          location: FindingLocation.body,
          spanStart: mail,
          spanEnd: mail + 'big.body@example.org'.length,
          tier: FindingTier.regex,
          displayPrefix: 'big.body@',
        ),
      ]),
      flow.held(
        const Duration(milliseconds: 100),
        const Duration(seconds: 300),
      ),
    ];
  }

  /// Eight mebibytes of JSON, deterministic, with one address in the last
  /// record.
  static String bigBodyJson() {
    const int limit = 8 * 1024 * 1024;
    final StringBuffer buffer = StringBuffer('{"records":[');
    int i = 0;
    while (buffer.length < limit - 256) {
      if (i > 0) {
        buffer.write(',');
      }
      buffer.write('{"id":$i,"name":"record $i","tags":["a","b"],"ok":true}');
      i++;
    }
    buffer.write(',{"id":$i,"mail":"big.body@example.org"}]}');
    return buffer.toString();
  }

  /// Der Rumpf der httpbin-Anfrage des Standardskripts, ungepackt.
  ///
  /// Der Bereich des Fundes zeigt hierhin: `indexOf` des Tokens ist 11, sein
  /// Ende 37.
  static const String _httpbinBody =
      '{"token": "eyJhbGciOiJIUzI1NiJ9.e30.x", '
      '"note": "uploaded from the sandbox", '
      '"pad": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}';

  /// Derselbe Rumpf, wie er auf der Leitung lag: 85 Bytes brotli.
  ///
  /// Als Konstante und nicht gepackt zur Laufzeit, weil Dart keinen
  /// brotli-Packer mitbringt. Erzeugt mit `brotli.compress(..., quality=5)`;
  /// wer den Text ändert, erzeugt die Zeile neu, sonst zeigt der Fake einen
  /// Rumpf, der zu seiner Vorschau nicht passt.
  static final Uint8List _httpbinPacked = base64.decode(
    'G34AAMT/3Jbqv5c3T1soDiSuizaiu8EBe0VhkS00DSJ7jD3bMiSmvgjzAZ6w3Hkfw3R0'
    'R079k3R7ZCcWq8QFRngyQCkPa5mTqf/8aQxGOIcZFwMFPw==',
  );

  /// The default script: a cousin of `fixtures/sessions/mixed.jsonl`.
  ///
  /// Three held requests (GitHub with two findings, httpbin with a JWT, a
  /// WebSocket upgrade), one rule block with a note, one LLM passthrough, one
  /// short hold that times out after five seconds, one `TLS_001` diagnostic.
  static List<ScriptedEvent> defaultScript() {
    const Duration holdBudget = Duration(seconds: 300);
    final _ScriptedFlow github = _ScriptedFlow(
      id: const FlowId('018f0001-0000-7000-8000-000000010000'),
      method: Method.post,
      host: 'api.github.com',
      apex: 'github.com',
      path: '/graphql',
      originTool: 'opencode',
      headers: const <Header>[
        Header(name: 'user-agent', value: <int>[]),
        Header(name: 'content-type', value: <int>[]),
      ],
      body:
          '{"query": "mutation { createIssue }", '
          '"variables": {"body": "Gemeldet von nils.hoffmann@acme-labs.io"}}',
    );
    final _ScriptedFlow models = _ScriptedFlow(
      id: const FlowId('018f0001-0000-7000-8000-000000020000'),
      method: Method.get,
      host: 'models.dev',
      apex: 'models.dev',
      path: '/api.json',
      originTool: 'opencode',
    );
    final _ScriptedFlow llm = _ScriptedFlow(
      id: const FlowId('018f0001-0000-7000-8000-000000030000'),
      method: Method.post,
      scheme: Scheme.http,
      host: '192.168.1.50',
      // Eine Adresse hat keine registrierbare Domain.
      port: 11434,
      isIp: true,
      path: '/api/chat',
      passthrough: true,
      body: '{"model":"llama3","messages":[]}',
    );
    final _ScriptedFlow example = _ScriptedFlow(
      id: const FlowId('018f0001-0000-7000-8000-000000040000'),
      method: Method.get,
      host: 'example.org',
      apex: 'example.org',
      path: '/',
      originTool: 'curl',
    );
    final _ScriptedFlow httpbin = _ScriptedFlow(
      id: const FlowId('018f0001-0000-7000-8000-000000050000'),
      method: Method.post,
      host: 'httpbin.org',
      // `httpbin.org` steht selbst in der Public Suffix List; darunter gibt es
      // keine registrierbare Domain, und der Daemon antwortet leer.
      path: '/post',
      originTool: 'opencode',
      headers: <Header>[
        Header(name: 'content-type', value: utf8.encode('application/json')),
        Header(name: 'content-encoding', value: utf8.encode('br')),
      ],
      // Der eine gepackte Rumpf des Skripts, und zwar mit `br`: Die App
      // bringt keinen brotli-Entpacker mit, der Daemon schon. Vor HUM-119
      // behielt der Fund hier seinen Namen und verlor seine Stelle; jetzt
      // zeigt die Karte den Klartext, und der Bereich 11..37 trifft den
      // Token. Die gepackten Bytes sind echt (`brotli.compress`, Qualität 5),
      // damit auch ein echter Entpacker sie lesen könnte.
      body: _httpbinBody,
      encoding: 'br',
      packedBody: _httpbinPacked,
    );
    final _ScriptedFlow ws = _ScriptedFlow(
      id: const FlowId('018f0001-0000-7000-8000-000000070000'),
      method: Method.get,
      scheme: Scheme.wss,
      host: 'ws.example.org',
      apex: 'example.org',
      path: '/agent',
      originTool: 'opencode',
    );

    return <ScriptedEvent>[
      github.received(const Duration(milliseconds: 400)),
      github.analyzed(const Duration(milliseconds: 430), const <Finding>[
        Finding(
          kind: 'api_key.github',
          location: FindingLocation.header,
          headerName: 'authorization',
          spanStart: 7,
          spanEnd: 47,
          tier: FindingTier.checksum,
          displayPrefix: 'ghp_R8kQ',
        ),
        Finding(
          kind: 'email',
          location: FindingLocation.body,
          spanStart: 239,
          spanEnd: 265,
          tier: FindingTier.regex,
          displayPrefix: 'nils.hof',
        ),
      ]),
      github.held(const Duration(milliseconds: 450), holdBudget),
      models.received(const Duration(milliseconds: 1200)),
      models.analyzed(const Duration(milliseconds: 1210), const <Finding>[]),
      ScriptedEvent(
        const Duration(milliseconds: 1260),
        (FakeSessionState _, DateTime now) => FlowEvent.decided(
          at: now,
          flowId: models.id,
          kind: DecisionKind.block,
          source: DecisionSource.rule,
          blockReason: BlockReason.rule,
          ruleId: bundledBlockRule,
          note:
              'models.dev is not needed for this project; use the bundled '
              'model list.',
        ),
      ),
      models.recorded(const Duration(milliseconds: 1300)),
      llm.received(const Duration(milliseconds: 2600)),
      ScriptedEvent(
        const Duration(milliseconds: 2601),
        (FakeSessionState _, DateTime now) => FlowEvent.decided(
          at: now,
          flowId: llm.id,
          kind: DecisionKind.allow,
          source: DecisionSource.passthrough,
        ),
      ),
      llm.forwarded(const Duration(milliseconds: 2602)),
      llm.responded(const Duration(milliseconds: 2900), 200),
      llm.recorded(const Duration(milliseconds: 2901)),
      example.received(const Duration(milliseconds: 3000)),
      example.analyzed(const Duration(milliseconds: 3010), const <Finding>[]),
      example.held(
        const Duration(milliseconds: 3020),
        const Duration(seconds: 5),
      ),
      httpbin.received(const Duration(milliseconds: 4000)),
      httpbin.analyzed(const Duration(milliseconds: 4030), const <Finding>[
        // Der Bereich zeigt in die **entpackten** Bytes, wie beim Daemon
        // (`humanitl_findings::decode`): `_httpbinBody.indexOf(token)` ist 11.
        Finding(
          kind: 'jwt',
          location: FindingLocation.body,
          spanStart: 11,
          spanEnd: 37,
          tier: FindingTier.regex,
          displayPrefix: 'eyJhbGci',
        ),
      ]),
      httpbin.held(const Duration(milliseconds: 4050), holdBudget),
      ScriptedEvent(
        const Duration(milliseconds: 5000),
        (FakeSessionState _, DateTime now) => FlowEvent.diagnostic(
          at: now,
          diagnostic: const Diagnostic(
            code: 'TLS_001',
            severity: Severity.warning,
            title: 'Client refused the Humanitl CA',
            why: 'curl in the sandbox does not trust the Humanitl CA yet',
            fix: FixAction.setEnv(
              key: 'CURL_CA_BUNDLE',
              value: '/etc/humanitl/ca.crt',
            ),
          ),
        ),
      ),
      ws.received(const Duration(milliseconds: 6000)),
      ws.analyzed(const Duration(milliseconds: 6010), const <Finding>[]),
      ws.held(const Duration(milliseconds: 6020), holdBudget),
      // The five second hold of example.org expires unless somebody decided.
      ScriptedEvent(const Duration(milliseconds: 8020), (
        FakeSessionState state,
        DateTime now,
      ) {
        final Flow? flow = state.flow(example.id);
        return flow != null && flow.isHeld
            ? FlowEvent.timedOut(at: now, flowId: example.id)
            : null;
      }),
      ScriptedEvent(const Duration(milliseconds: 8030), (
        FakeSessionState state,
        DateTime now,
      ) {
        final Flow? flow = state.flow(example.id);
        return flow != null && flow.decision == DecisionKind.timedOut
            ? FlowEvent.recorded(at: now, flowId: example.id)
            : null;
      }),
    ];
  }

  // --- Einstellungsformular und Zugangsschluessel (HUM-069, HUM-140) -----
  //
  // Der Fake haelt die Werte des Formulars im Speicher und prueft sie so
  // weit, wie es die Oberflaeche merkt: Aufzaehlungen, Wahrheitswerte und die
  // Haltefrist in ihrem Bereich, mit `CONFIG_003` wie der Daemon. Den
  // Zugangsschluessel haelt er nie, nur die Aussage, ob einer gesetzt ist.

  /// What `GetConfig` answers; `SetConfig` on a key of the form changes it.
  @override
  ConfigValues configValues = ConfigValues.empty;

  /// What `LlmKey` answers. `setLlmKey` and `clearLlmKey` change it; the key
  /// itself is never kept.
  LlmKeyStatus llmKey = LlmKeyStatus.unset;

  /// The length of every key `LlmKey(set)` received, in call order. The
  /// length and not the key: a test sees that the typed key arrived without
  /// the fake holding it.
  final List<int> setKeyLengths = <int>[];

  /// The finding `LlmKey(set)` fails with; null means it does not fail.
  Diagnostic? setLlmKeyFailure;

  /// Which kind of key each `ProbeLlm` carried, in call order.
  final List<ProbeKeyUse> probeKeyUses = <ProbeKeyUse>[];

  @override
  Future<ConfigValues> getConfig() async {
    _check();
    return configValues;
  }

  /// The locks of a company policy this fake plays (HUM-534): the key and
  /// who locks it. A locked entry carries its lock in the catalog, and
  /// `SetConfig` on it is refused with `AGENT_010`, as by the daemon.
  @override
  final Map<String, String> policyLocks = <String, String>{};

  /// The languages the catalog was asked in, in call order.
  final List<String> catalogLanguages = <String>[];

  /// The choices of `agent.adapter` in place of those of the recorded
  /// catalog (GitHub #198): a test names a sixth agent here, as a daemon
  /// with one more adapter in its registry would. Null keeps the catalog's.
  List<SettingsChoice>? agentChoices;

  /// The ids `agent.adapter` takes: the choices of the catalog, as the
  /// daemon checks them against its registry (HUM-274, GitHub #198).
  List<String> get _agentIds {
    if (agentChoices case final List<SettingsChoice> choices) {
      return <String>[
        for (final SettingsChoice choice in choices) choice.value,
      ];
    }
    final Map<String, Object?> all =
        jsonDecode(fakeSettingsCatalogJson) as Map<String, Object?>;
    final Map<String, Object?> en = all['en']! as Map<String, Object?>;
    for (final Object? item in en['entries']! as List<Object?>) {
      if (item case final Map<String, Object?> entry
          when entry['id'] == FormKeys.agentAdapter) {
        return <String>[
          for (final Object? choice in entry['choices']! as List<Object?>)
            if (choice case final Map<String, Object?> pair)
              pair['value']! as String,
        ];
      }
    }
    return const <String>[];
  }

  @override
  Future<SettingsCatalog> getSettingsCatalog({String language = ''}) async {
    _check();
    catalogLanguages.add(language);
    final String configured = configValues.values['ui'] is Map<String, Object?>
        ? ((configValues.values['ui']! as Map<String, Object?>)['language']
                  as String? ??
              'en')
        : 'en';
    final String code = language.isEmpty
        ? configured
        : (language.toLowerCase().startsWith('de') ? 'de' : 'en');
    final Map<String, Object?> all =
        jsonDecode(fakeSettingsCatalogJson) as Map<String, Object?>;
    final Map<String, Object?> json =
        (all[code] ?? all['en'])! as Map<String, Object?>;
    return SettingsCatalog(
      language: json['language']! as String,
      categories: <SettingsCatalogCategory>[
        for (final Object? item in json['categories']! as List<Object?>)
          if (item case final Map<String, Object?> category)
            SettingsCatalogCategory(
              id: category['id']! as String,
              order: category['order']! as int,
              title: category['title']! as String,
            ),
      ],
      entries: <SettingsCatalogEntry>[
        for (final Object? item in json['entries']! as List<Object?>)
          if (item case final Map<String, Object?> entry)
            // Wie der Daemon: ohne Wegwerf-Sandbox kein `sandbox.mode`.
            if (entry['id'] != FormKeys.sandboxMode || info.offersDisposable)
              _catalogEntry(entry),
      ],
    );
  }

  SettingsCatalogEntry _catalogEntry(Map<String, Object?> entry) {
    final String id = entry['id']! as String;
    // Wie der Daemon (`config_rpc::lock_of`): Die Zeilen der Server tragen
    // die Sperre jedes Schlüssels, den `LlmServers` berührt.
    const List<String> serverKeys = <String>[
      'llm.servers',
      'llm.active',
      'llm.server',
      'llm.endpoint',
      'llm.models',
      'llm.api_key_ref',
    ];
    final String? lockedBy = id == 'llm.servers' || id == 'llm.server'
        ? serverKeys.map((String key) => policyLocks[key]).nonNulls.firstOrNull
        : policyLocks[id];
    return SettingsCatalogEntry(
      id: id,
      category: entry['category']! as String,
      order: entry['order']! as int,
      title: entry['title']! as String,
      help: entry['help']! as String,
      details: entry['details']! as String,
      keywords: <String>[
        for (final Object? word in entry['keywords']! as List<Object?>)
          word! as String,
      ],
      control: SettingControl.parse(entry['control']! as String),
      choices: <SettingsChoice>[
        if (id == FormKeys.agentAdapter && agentChoices != null)
          ...agentChoices!
        else
          for (final Object? item in entry['choices']! as List<Object?>)
            if (item case final Map<String, Object?> choice)
              SettingsChoice(
                value: choice['value']! as String,
                title: choice['title']! as String,
              ),
      ],
      nextSession: entry['nextSession']! as bool,
      tier: entry['tier']! as String,
      client: entry['client']! as String,
      origin: lockedBy != null
          ? 'policy'
          : configValues.origins[id] ??
                ((entry['isKey']! as bool) ? 'default' : ''),
      lock: lockedBy == null
          ? null
          : SettingsLock(
              lockedBy: lockedBy,
              reason: 'your company fixes this value',
            ),
      inProjectChoice: entry['inProjectChoice']! as bool,
    );
  }

  @override
  Future<LlmKeyStatus> llmKeyStatus({String? server}) async {
    _check();
    if (_otherServer(server) case final String name) {
      return serverKeys[name] ?? LlmKeyStatus.unset;
    }
    return llmKey;
  }

  @override
  Future<LlmKeyStatus> setLlmKey(String key, {String? server}) async {
    _check();
    _refuseUnnamedKey(server);
    if (setLlmKeyFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    // Dieselbe Regel wie `ApiKey::new` im Daemon.
    if (key.isEmpty || key.length > 4096 || RegExp(r'\s').hasMatch(key)) {
      throw const DaemonException(
        Diagnostic(
          code: 'CONFIG_020',
          severity: Severity.error,
          why:
              'the access key was not stored: it is empty, too long, or '
              'contains white space',
        ),
      );
    }
    setKeyLengths.add(key.length);
    setKeyServers.add(server ?? '');
    final String? named = server == null || server.isEmpty ? null : server;
    final LlmKeyStatus stored = LlmKeyStatus(
      set: true,
      store: LlmKeyStore.secretService,
      keyRef: 'secret-service:humanitl/${named ?? _activeKeyName}',
    );
    if (_otherServer(server) case final String name) {
      serverKeys[name] = stored;
      _setKeyRef(name, stored.keyRef);
      return stored;
    }
    llmKey = stored;
    if (activeServer.isNotEmpty) {
      _setKeyRef(activeServer, stored.keyRef);
    }
    return llmKey;
  }

  @override
  Future<LlmKeyStatus> clearLlmKey({String? server}) async {
    _check();
    _refuseUnnamedKey(server);
    if (_otherServer(server) case final String name) {
      serverKeys.remove(name);
      _setKeyRef(name, '');
      return LlmKeyStatus.unset;
    }
    llmKey = LlmKeyStatus.unset;
    if (activeServer.isNotEmpty) {
      _setKeyRef(activeServer, '');
    }
    return llmKey;
  }

  /// The own key of an agent (GitHub #199), as the daemon does it: only for
  /// an agent whose capabilities say `ownKey`, under `agent-<id>`, and the
  /// entry of `Agents` names it as the origin. The key is never kept.
  @override
  Future<LlmKeyStatus> setAgentKey(String agent, String key) async {
    _check();
    final AgentDepot entry = _ownKeyAgent(agent);
    if (key.isEmpty || key.length > 4096 || RegExp(r'\s').hasMatch(key)) {
      throw const DaemonException(
        Diagnostic(
          code: 'CONFIG_020',
          severity: Severity.error,
          why:
              'the access key was not stored: it is empty, too long, or '
              'contains white space',
        ),
      );
    }
    setKeyLengths.add(key.length);
    final String ref = 'secret-service:humanitl/agent-$agent';
    _put(FakeAgents._copy(entry, keyOrigin: AgentKeyOrigin.own, keyRef: ref));
    return LlmKeyStatus(
      set: true,
      store: LlmKeyStore.secretService,
      keyRef: ref,
    );
  }

  /// Removes the own key of [agent]; the entry falls back to the shared key.
  @override
  Future<LlmKeyStatus> clearAgentKey(String agent) async {
    _check();
    final AgentDepot entry = _ownKeyAgent(agent);
    _put(
      FakeAgents._copy(
        entry,
        keyOrigin: llmKey.set ? AgentKeyOrigin.shared : AgentKeyOrigin.none,
        keyRef: llmKey.set ? llmKey.keyRef : '',
      ),
    );
    return LlmKeyStatus.unset;
  }

  /// The entry of [agent], or the refusal `CONFIG_021` of the daemon for an
  /// agent that takes no own key.
  AgentDepot _ownKeyAgent(String agent) {
    for (final AgentDepot entry in agentsStatus.agents) {
      if (entry.agent == agent && entry.takesOwnKey) {
        return entry;
      }
    }
    throw DaemonException(
      Diagnostic(
        code: 'CONFIG_021',
        severity: Severity.error,
        why:
            'LlmKey changed nothing: $agent reaches a model only through the '
            'model server, or is no agent',
      ),
    );
  }

  /// Prueft und uebernimmt einen Wert des Formulars.
  void _setFormValue(String key, String text) {
    Never refuse(String why) => throw DaemonException(
      Diagnostic(code: 'CONFIG_003', severity: Severity.error, why: why),
    );
    const Map<String, List<String>> choices = <String, List<String>>{
      FormKeys.holdAskMode: <String>['ui', 'terminal', 'none', 'upstream'],
      FormKeys.uiLanguage: <String>['en', 'de'],
      FormKeys.uiTheme: <String>['dark', 'light', 'system'],
      // The cloud lock (GitHub #113).
      FormKeys.llmCloud: FormKeys.llmCloudValues,
      // Agent updates (GitHub #203, #223).
      FormKeys.agentsAutoUpdate: <String>['off', 'notify', 'install'],
    };
    final Object? value;
    // The ids of the registry, as the daemon checks them (HUM-274).
    final List<String>? allowedOf = key == FormKeys.agentAdapter
        ? _agentIds
        : choices[key];
    if (text == '-') {
      value = null;
    } else if (allowedOf case final List<String> allowed) {
      if (!allowed.contains(text)) {
        refuse(
          '$text is not a value of $key; it takes one of '
          '${allowed.join(', ')}',
        );
      }
      value = text;
    } else if (key == FormKeys.holdTimeoutSecs) {
      final int? seconds = int.tryParse(text);
      if (seconds == null || seconds < 1 || seconds > 86400) {
        refuse(
          'hold.timeout_secs = $text is out of range; allowed is 1 to 86400',
        );
      }
      value = seconds;
    } else if (key == FormKeys.uiNotifications ||
        key == FormKeys.tlsTrustSystemStore ||
        key == FormKeys.updateCheck ||
        key == FormKeys.llmCheckOnSetup) {
      if (text != 'true' && text != 'false') {
        refuse('$key takes true or false, and $text is none');
      }
      value = text == 'true';
    } else if (key == FormKeys.llmModels) {
      final Object? decoded = jsonDecode(text);
      if (decoded is! List<Object?>) {
        refuse('llm.models takes a JSON list of strings');
      }
      value = decoded.whereType<String>().toList();
    } else if (key == FormKeys.llmEndpoint) {
      if (!_isUsableEndpoint(text)) {
        refuse(
          'llm.endpoint = "$text" is out of range; allowed is a URL with the '
          'scheme http or https',
        );
      }
      value = text;
    } else {
      value = text;
    }
    final List<String> path = key.split('.');
    final Map<String, Object?> values = Map<String, Object?>.of(
      configValues.values,
    );
    final Map<String, Object?> group = switch (values[path.first]) {
      final Map<String, Object?> existing => Map<String, Object?>.of(existing),
      _ => <String, Object?>{},
    };
    if (value == null) {
      group.remove(path.last);
    } else {
      group[path.last] = value;
    }
    values[path.first] = group;
    configValues = ConfigValues(
      values: values,
      origins: <String, String>{
        ...configValues.origins,
        key: value == null ? 'default' : 'global',
      },
      configPath: configValues.configPath,
    );
  }

  // --- Gespeicherte Modellserver (HUM-289) -------------------------------
  //
  // Der Fake haelt die Server im Speicher und prueft, was die Oberflaeche
  // merkt: Namen, doppelte und unbekannte Namen, den aktiven Server ohne
  // Nachfolger, mit `CONFIG_021` wie der Daemon. Aktivieren setzt die
  // flachen Werte `llm.endpoint` und `llm.models`, wie der Daemon sie als
  // Ansicht des aktiven Servers schreibt. Schluessel haelt er nie, nur die
  // Aussage je Server.

  /// The saved servers, in name order.
  List<SavedServer> savedServers = <SavedServer>[];

  /// The name of the active server; empty without one.
  String activeServer = '';

  /// What `LlmKey` says about the key of each server that is not active.
  final Map<String, LlmKeyStatus> serverKeys = <String, LlmKeyStatus>{};

  /// The server each `ProbeLlm` named, empty for none, in call order.
  final List<String> probedServers = <String>[];

  /// Every `LlmServers` request that changed something, as `op name`.
  final List<String> serverRequests = <String>[];

  /// The finding every `LlmServers` request fails with; null means none.
  Diagnostic? llmServersFailure;

  @override
  Future<SavedServers> listLlmServers() async {
    _check();
    return _serverList();
  }

  @override
  Future<SavedServers> addLlmServer({
    required String name,
    required String endpoint,
    List<String> models = const <String>[],
    bool activate = false,
  }) async {
    _serverCheck();
    _checkServerName(name);
    if (_server(name) != null) {
      _refuseServers('a server named $name exists already');
    }
    if (!_isUsableEndpoint(endpoint)) {
      throw DaemonException(
        Diagnostic(
          code: 'CONFIG_003',
          severity: Severity.error,
          why:
              'the endpoint of the server $name is not a URL with the scheme '
              'http or https and a host',
        ),
      );
    }
    serverRequests.add('add $name');
    savedServers = <SavedServer>[
      ...savedServers,
      SavedServer(name: name, endpoint: endpoint, models: models),
    ]..sort((SavedServer a, SavedServer b) => a.name.compareTo(b.name));
    if (activate || activeServer.isEmpty) {
      _activate(name);
    }
    return _serverList();
  }

  @override
  Future<SavedServers> renameLlmServer(String name, String newName) async {
    _serverCheck();
    _checkServerName(newName);
    final SavedServer old = _server(name) ?? _unknownServer(name);
    if (_server(newName) != null) {
      _refuseServers('a server named $newName exists already');
    }
    serverRequests.add('rename $name $newName');
    savedServers = <SavedServer>[
      for (final SavedServer server in savedServers)
        if (server.name == name)
          SavedServer(
            name: newName,
            endpoint: old.endpoint,
            models: old.models,
            keyRef: old.keyRef,
            local: old.local,
          )
        else
          server,
    ]..sort((SavedServer a, SavedServer b) => a.name.compareTo(b.name));
    if (serverKeys.remove(name) case final LlmKeyStatus status) {
      serverKeys[newName] = status;
    }
    if (activeServer == name) {
      activeServer = newName;
    }
    return _serverList();
  }

  @override
  Future<SavedServers> removeLlmServer(
    String name, {
    bool deleteKey = false,
    String? replacement,
  }) async {
    _serverCheck();
    _server(name) ?? _unknownServer(name);
    final String next = replacement ?? '';
    if (next.isNotEmpty && (next == name || _server(next) == null)) {
      _unknownServer(next);
    }
    if (activeServer == name && next.isEmpty && savedServers.length > 1) {
      _refuseServers(
        '$name is the active server; name the server to use instead',
      );
    }
    serverRequests.add(
      'remove $name${deleteKey ? ' delete-key' : ''}'
      '${next.isEmpty ? '' : ' use $next'}',
    );
    savedServers = <SavedServer>[
      for (final SavedServer server in savedServers)
        if (server.name != name) server,
    ];
    serverKeys.remove(name);
    if (activeServer == name) {
      if (next.isEmpty) {
        activeServer = '';
        llmKey = LlmKeyStatus.unset;
        _setFormValue(FormKeys.llmEndpoint, '-');
        _setFormValue(FormKeys.llmModels, '-');
      } else {
        // The removed server's key goes with it; nothing is kept for it.
        llmKey = LlmKeyStatus.unset;
        activeServer = '';
        _activate(next);
      }
    } else if (next.isNotEmpty) {
      _activate(next);
    }
    return _serverList();
  }

  @override
  Future<SavedServers> activateLlmServer(String name) async {
    _serverCheck();
    _server(name) ?? _unknownServer(name);
    serverRequests.add('activate $name');
    _activate(name);
    return _serverList();
  }

  /// The list as the daemon answers it.
  SavedServers _serverList() => SavedServers(
    servers: List<SavedServer>.unmodifiable(<SavedServer>[
      for (final SavedServer server in savedServers)
        SavedServer(
          name: server.name,
          endpoint: server.endpoint,
          models: server.models,
          keyRef: server.keyRef,
          active: server.name == activeServer,
          // Die Profile, die ihn wählen, wie der Test sie setzt (HUM-400).
          profiles: server.profiles,
          local: server.local,
        ),
    ]),
    active: activeServer,
    profiles: List<ProfileUse>.unmodifiable(profileUses),
    project: projectUse,
  );

  /// Makes [name] active: its key becomes the one `LlmKey` reports without a
  /// name, and its endpoint and models the flat values.
  void _activate(String name) {
    final SavedServer? server = _server(name);
    if (server == null) {
      return;
    }
    if (activeServer.isNotEmpty && activeServer != name) {
      serverKeys[activeServer] = llmKey;
    }
    llmKey = serverKeys.remove(name) ?? LlmKeyStatus.unset;
    activeServer = name;
    _setFormValue(FormKeys.llmEndpoint, server.endpoint);
    _setFormValue(
      FormKeys.llmModels,
      server.models.isEmpty ? '-' : jsonEncode(server.models),
    );
  }

  /// The saved server [name], or null.
  SavedServer? _server(String name) {
    for (final SavedServer server in savedServers) {
      if (server.name == name) {
        return server;
      }
    }
    return null;
  }

  /// [server] when it names a saved server that is not the active one.
  String? _otherServer(String? server) {
    if (server == null || server.isEmpty || server == activeServer) {
      return null;
    }
    if (_server(server) == null) {
      _unknownServer(server);
    }
    return server;
  }

  /// Like the daemon (HUM-289): with saved servers, a key is set or removed
  /// only for a named one.
  void _refuseUnnamedKey(String? server) {
    if ((server == null || server.isEmpty) && savedServers.isNotEmpty) {
      _refuseServers(
        'LlmKey changed nothing: saved model servers exist, and the request '
        'names none',
      );
    }
  }

  /// The key name of the active server's key.
  String get _activeKeyName => activeServer.isEmpty ? 'llm' : activeServer;

  /// Writes a flat view value into the active entry too, as the daemon does.
  void _mirrorIntoActive(String key, String value) {
    savedServers = <SavedServer>[
      for (final SavedServer server in savedServers)
        if (server.name == activeServer)
          SavedServer(
            name: server.name,
            endpoint: key == FormKeys.llmEndpoint
                ? (value == '-' ? '' : value)
                : server.endpoint,
            models: key == FormKeys.llmModels
                ? (value == '-'
                      ? const <String>[]
                      : (jsonDecode(value) as List<Object?>)
                            .whereType<String>()
                            .toList())
                : server.models,
            keyRef: server.keyRef,
            local: server.local,
          )
        else
          server,
    ];
  }

  /// Points the reference of [name] at [keyRef], or removes it.
  void _setKeyRef(String name, String keyRef) {
    savedServers = <SavedServer>[
      for (final SavedServer server in savedServers)
        if (server.name == name)
          SavedServer(
            name: server.name,
            endpoint: server.endpoint,
            models: server.models,
            keyRef: keyRef,
            local: server.local,
          )
        else
          server,
    ];
  }

  /// Whether the stored key of [server] (or the active one) would go to
  /// [endpoint]: only to its own server's endpoint, as in the daemon.
  bool _storedKeyGoesTo(String endpoint, String? server) {
    if (server == null || server.isEmpty) {
      return llmKey.set && endpoint == configValues.llmEndpoint;
    }
    final SavedServer saved = _server(server) ?? _unknownServer(server);
    final bool set = server == activeServer
        ? llmKey.set
        : (serverKeys[server]?.set ?? false);
    // Wie der Daemon: an dieselbe Herkunft (Schema, Host, Port), nicht an
    // denselben Text.
    return set && _sameOrigin(endpoint, saved.endpoint);
  }

  static bool _sameOrigin(String a, String b) {
    final Uri? left = Uri.tryParse(a);
    final Uri? right = Uri.tryParse(b);
    if (left == null || right == null || left.host.isEmpty) {
      return false;
    }
    return left.scheme == right.scheme &&
        left.host.toLowerCase() == right.host.toLowerCase() &&
        left.port == right.port;
  }

  // --- Weitere Shells (HUM-299, HUM-314) ----------------------------------
  //
  // Der Fake fuehrt die Grenze und die Kennungen wie der Daemon: hoechstens
  // [maxShells] leben zugleich, die fuenfte ist `TERM_002`, ohne laufende
  // Sitzung `IPC_006`, und eine Kennung, unter der keine Shell lebt,
  // beantwortet `Terminal` mit `IPC_006`. Er startet keinen Prozess: Das
  // Terminal einer Shell gibt Tasten zurueck wie das des Agenten, und
  // [endShell] spielt ihr Ende. Einen zweiten Schreiber derselben Shell lehnt
  // der Fake nicht ab.

  /// How many further shells live at a time, as in the shim and the daemon.
  static const int maxShells = 4;

  /// Every `Exec` received, oldest first: (cols, rows, command).
  final List<(int, int, List<String>)> execCalls = <(int, int, List<String>)>[];

  /// What `Exec` throws instead of answering, when set.
  Diagnostic? execFailure;

  /// The ids of the further shells that live, in the order they started.
  List<String> get liveShells => List<String>.unmodifiable(_liveShells);

  final List<String> _liveShells = <String>[];

  /// The open terminal streams per shell id.
  final Map<String, List<StreamController<TerminalFrame>>> _shellTerminals =
      <String, List<StreamController<TerminalFrame>>>{};

  int _shellCounter = 0;

  @override
  Future<ShellStarted> exec({
    String sandboxId = '',
    List<String> command = const <String>[],
    int cols = 0,
    int rows = 0,
  }) async {
    _check();
    execCalls.add((cols, rows, List<String>.unmodifiable(command)));
    if (execFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    final String running = sandbox.sandboxId?.value ?? '';
    if (sandbox.state != SandboxState.running ||
        running.isEmpty ||
        (sandboxId.isNotEmpty && sandboxId != running)) {
      throw const DaemonException(
        Diagnostic(
          code: DiagnosticCodes.capabilityUnavailable,
          severity: Severity.error,
          title: 'Not available in this background service',
          why: 'no session runs that a further shell could join',
        ),
      );
    }
    if (_liveShells.length >= maxShells) {
      throw const DaemonException(
        Diagnostic(
          code: DiagnosticCodes.terminalUnavailable,
          severity: Severity.error,
          title: 'Sandbox terminal not reachable',
          why:
              'four further shells already run in this sandbox; end one '
              'of them with exit, then open a new one',
        ),
      );
    }
    _shellCounter++;
    final String tag = running.replaceAll('-', '');
    final String short = tag.length <= 8 ? tag : tag.substring(tag.length - 8);
    final String id = '$short-$_shellCounter';
    _liveShells.add(id);
    return ShellStarted(
      shellId: id,
      sandboxId: running,
      command: command.isEmpty ? const <String>['bash', '-i'] : command,
    );
  }

  /// Ends the further shell [id] with [code], as its process would: every
  /// terminal attached to it gets the exit code, and its place is free again.
  void endShell(String id, {int code = 0}) {
    _liveShells.remove(id);
    final List<StreamController<TerminalFrame>> outs =
        _shellTerminals.remove(id) ?? <StreamController<TerminalFrame>>[];
    for (final StreamController<TerminalFrame> out in outs) {
      _terminals.remove(out);
      if (!out.isClosed) {
        // Wie der Daemon: das Exit, dann ist der Strom zu.
        out.add(TerminalExit(code));
        unawaited(out.close());
      }
    }
  }

  /// Removes [out] from the streams of every shell.
  void _forgetShellStream(StreamController<TerminalFrame> out) {
    for (final List<StreamController<TerminalFrame>> outs
        in _shellTerminals.values) {
      outs.remove(out);
    }
  }

  /// Attaches [out] to the terminal of the shell [open] names; false, with
  /// `IPC_006` in the stream, when no shell lives under that id.
  bool _openShellTerminal(
    TerminalOpen open,
    StreamController<TerminalFrame> out,
  ) {
    // Wie der Daemon: erst die Sandbox, dann die Shell darin.
    final String running = sandbox.sandboxId?.value ?? '';
    final bool otherSandbox =
        open.sandboxId.isNotEmpty && open.sandboxId != running;
    if (otherSandbox || !_liveShells.contains(open.shellId)) {
      out.addError(
        DaemonException(
          Diagnostic(
            code: DiagnosticCodes.capabilityUnavailable,
            severity: Severity.error,
            title: 'Not available in this background service',
            why: otherSandbox
                ? 'the sandbox ${open.sandboxId} does not run'
                : 'no further shell lives under the id ${open.shellId}',
          ),
        ),
      );
      return false;
    }
    _shellTerminals
        .putIfAbsent(open.shellId, () => <StreamController<TerminalFrame>>[])
        .add(out);
    out
      ..add(
        TerminalGeometry(
          cols: open.cols == 0 ? 80 : open.cols,
          rows: open.rows == 0 ? 24 : open.rows,
        ),
      )
      ..add(
        TerminalOutput(
          Uint8List.fromList(
            utf8.encode('humanitl fake shell ${open.shellId}\r\n'),
          ),
        ),
      );
    return true;
  }

  void _serverCheck() {
    _check();
    if (llmServersFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
  }

  void _checkServerName(String name) {
    if (!isServerName(name)) {
      _refuseServers(
        '"$name" is not a server name: a name has 1 to 32 characters a-z, '
        '0-9, - and _',
      );
    }
  }

  Never _unknownServer(String name) =>
      _refuseServers('there is no server named $name');

  Never _refuseServers(String why) => throw DaemonException(
    Diagnostic(
      code: 'CONFIG_021',
      severity: Severity.error,
      why: 'the model servers were not changed: $why',
    ),
  );

  // --- Wegwerf-Sandbox (HUM-351) -------------------------------------------
  //
  // Der Fake spielt die drei Operationen so, wie `daemon/crates/ipc/src/
  // disposable.rs` sie beantwortet: Jede gewaehlte Aenderung wird vor dem
  // ersten Schreiben geprueft (abgelehnt, Konflikt ohne `overwrite`), eine
  // gescheiterte Pruefung ist nur ein `SANDBOX_031`, und ein Abbruch mitten
  // im Schreiben ist ein Befund plus `partial`. Er urteilt dabei nur ueber
  // die Felder, die der Daemon in die Liste geschrieben hat; was als
  // Konflikt gilt, bestimmt das Szenario.

  /// Der Fake von `HUMANITL_FAKE=disposable`: ein Daemon, der Wegwerf-
  /// Sandboxen kann, und ein frueherer Lauf, dessen Aenderungen warten.
  ///
  /// Die Liste traegt eine geaenderte Textdatei, eine neue, eine geloeschte,
  /// einen Symlink aus dem Projekt hinaus und einen Konflikt
  /// ([fakeDisposableChanges]). Jeder weitere Wegwerf-Lauf hinterlaesst nach
  /// dem Stopp dieselbe Liste.
  factory FakeDaemonClient.disposable({DateTime Function()? clock}) {
    final FakeDaemonClient client = FakeDaemonClient(
      info: disposableInfo,
      script: const <ScriptedEvent>[],
      clock: clock,
    );
    client.pendingChanges = fakeDisposableChanges();
    client.disposableRunChanges = fakeDisposableChanges();
    // Dieses System kann eine Wegwerf-Sandbox: Die Vorgabe `auto` wird zu
    // `disposable`, wie der Daemon sie auf Linux mit bubblewrap 0.11 aufloest
    // (HUM-357).
    client.autoSandboxMode = SandboxMode.disposable;
    client.sandbox = client._withResolvedMode(client.sandbox);
    return client;
  }

  /// `GetInfo` eines Daemons, der `sandbox.disposable` nennt.
  static final DaemonInfo disposableInfo = defaultInfo.copyWith(
    protoMinor: 27,
    capabilities: <String>[
      ...defaultInfo.capabilities,
      DaemonInfo.disposableCapability,
    ],
  );

  /// Die Aenderungen, die auf eine Entscheidung warten, oder null.
  DisposableChanges? pendingChanges;

  /// Was ein Wegwerf-Lauf hinterlaesst, wenn er gestoppt wird, oder null fuer
  /// einen Lauf ohne Aenderungen.
  DisposableChanges? disposableRunChanges;

  /// Die Kennung, an der das Schreiben abbricht (`partial`), oder null.
  String? applyBreaksAt;

  /// Jeder Modus, den ein Start mitschickte, aeltester zuerst; null fuer ein
  /// leeres `Start.sandbox_mode`.
  final List<SandboxMode?> startModes = <SandboxMode?>[];

  /// Jedes `ApplyChanges`, aeltestes zuerst.
  final List<FakeApplyCall> applyCalls = <FakeApplyCall>[];

  /// Jedes `DiscardChanges` mit seiner Sandbox-Kennung, aeltestes zuerst.
  final List<String> discardCalls = <String>[];

  /// Wie oft `Sandbox(Changes)` gefragt wurde.
  int changesCalls = 0;

  /// Ob der laufende Lauf ein Wegwerf-Lauf ist.
  bool _disposableRun = false;

  /// Was dieses gespielte System aus `sandbox.mode = auto` macht (HUM-357).
  SandboxMode autoSandboxMode = SandboxMode.direct;

  /// Der Grund, wenn `auto` auf `direct` zurueckfaellt, sonst null.
  Diagnostic? autoSandboxNotice;

  /// Wie der Daemon: Jede Momentaufnahme nennt den aufgeloesten Modus, ein
  /// ausdrueckliches `sandbox.mode` gilt wie geschrieben (HUM-357).
  SandboxStatus _withResolvedMode(SandboxStatus status) {
    final SandboxMode? explicit = configValues.sandboxMode;
    return status.copyWith(
      effectiveSandboxMode: explicit ?? autoSandboxMode,
      sandboxModeNotice: explicit == null ? autoSandboxNotice : null,
    );
  }

  /// Wie der Daemon: Ein leeres `Start.sandbox_mode` heisst `sandbox.mode`
  /// aus der Konfiguration, und die Vorgabe `auto` heisst, was die
  /// Momentaufnahme als aufgeloesten Modus nennt (HUM-357).
  bool _isDisposable(SandboxMode? mode) =>
      info.offersDisposable &&
      (mode ?? configValues.sandboxMode ?? sandbox.effectiveSandboxMode) ==
          SandboxMode.disposable;

  /// `SANDBOX_030`, wenn ein Wegwerf-Start auf wartende Aenderungen trifft,
  /// wie im Daemon (Voraussetzung 3, HUM-350).
  Diagnostic? _disposableRefusal(SandboxMode? mode) =>
      _isDisposable(mode) && pendingChanges != null
      ? const Diagnostic(
          code: 'SANDBOX_030',
          severity: Severity.blocking,
          title: 'Working copy not possible',
          why:
              'the changes of an earlier disposable run still wait for a '
              'decision',
          fix: FixAction.copyCommand(command: 'humanitl sandbox changes'),
        )
      : null;

  /// Das Ende eines Wegwerf-Laufs: Seine Aenderungen warten ab jetzt.
  ///
  /// **Eine Abweichung mit Grund:** Der Daemon schickt `changes` auf dem
  /// Strom des Starts, sobald der Agent endet. Der Strom des Fakes endet mit
  /// `running`, weil sein Agent nie endet; also kommt die Liste mit dem
  /// Stopp. Fuer die Oberflaeche zaehlt, dass sie ohne Frage auf dem Strom
  /// einer Operation kommt, die die Sitzung beendet.
  DisposableChanges? _endDisposableRun() {
    if (!_disposableRun) {
      return null;
    }
    _disposableRun = false;
    final DisposableChanges? left = disposableRunChanges;
    if (left == null || left.changes.isEmpty) {
      return null;
    }
    return pendingChanges = left;
  }

  static Diagnostic _notApplied(String why, {String? command}) => Diagnostic(
    code: 'SANDBOX_031',
    severity: Severity.error,
    title: 'Change from a working copy not applied',
    why: why,
    fix: command == null ? null : FixAction.copyCommand(command: command),
  );

  @override
  Stream<SandboxUpdate> sandboxChanges() async* {
    _check();
    changesCalls++;
    final DisposableChanges? pending = pendingChanges;
    if (pending == null) {
      yield SandboxUpdate.diagnostic(
        _notApplied('no changes of a disposable run are waiting'),
      );
      return;
    }
    yield SandboxUpdate.changes(pending);
  }

  @override
  Stream<SandboxUpdate> applyChanges({
    required String sandboxId,
    required List<String> ids,
    required List<String> overwriteIds,
  }) async* {
    _check();
    applyCalls.add(
      FakeApplyCall(
        sandboxId: sandboxId,
        ids: List<String>.unmodifiable(ids),
        overwriteIds: List<String>.unmodifiable(overwriteIds),
      ),
    );
    final DisposableChanges? pending = pendingChanges;
    if (pending == null) {
      yield SandboxUpdate.diagnostic(
        _notApplied('no changes of a disposable run are waiting'),
      );
      return;
    }
    if (sandboxId.isNotEmpty && sandboxId != pending.sandboxId) {
      yield SandboxUpdate.diagnostic(
        _notApplied(
          'the changes of sandbox $sandboxId are not the ones waiting',
        ),
      );
      return;
    }
    if (ids.isEmpty && pending.truncated) {
      yield SandboxUpdate.diagnostic(
        _notApplied('the list is cut, so "apply all" is refused'),
      );
      return;
    }
    final Set<String> known = <String>{
      for (final DisposableChange change in pending.changes) change.id,
    };
    for (final String id in ids) {
      if (!known.contains(id)) {
        yield SandboxUpdate.diagnostic(
          _notApplied('$id names no waiting change'),
        );
        return;
      }
    }
    final List<DisposableChange> chosen = <DisposableChange>[
      for (final DisposableChange change in pending.changes)
        if (ids.isEmpty || ids.contains(change.id)) change,
    ];
    for (final DisposableChange change in chosen) {
      if (change.isRefused) {
        yield SandboxUpdate.diagnostic(
          _notApplied(
            '${change.path}: ${change.refused}; nothing was written',
            command: 'humanitl sandbox apply',
          ),
        );
        return;
      }
      // Wie der Daemon seit Minor 26: nur eine einzeln genannte Kennung darf
      // ueberschrieben werden (HUM-351).
      if (change.hasConflict && !overwriteIds.contains(change.id)) {
        yield SandboxUpdate.diagnostic(
          _notApplied(
            '${change.path}: ${change.conflict}; nothing was written',
            command: 'humanitl sandbox apply --overwrite ${change.id}',
          ),
        );
        return;
      }
    }
    final List<String> written = <String>[];
    final Set<String> writtenIds = <String>{};
    for (final DisposableChange change in chosen) {
      if (change.id == applyBreaksAt) {
        yield SandboxUpdate.diagnostic(
          _notApplied(
            '${change.path}: writing failed (fake: No space left on device); '
            '${written.length} written before it, the rest still waits',
          ),
        );
        pendingChanges = pending.copyWith(
          changes: <DisposableChange>[
            for (final DisposableChange left in pending.changes)
              if (!writtenIds.contains(left.id)) left,
          ],
        );
        yield SandboxUpdate.changesOutcome(
          DisposableOutcome(
            sandboxId: pending.sandboxId,
            outcome: DisposableOutcomeKind.partial,
            applied: List<String>.unmodifiable(written),
          ),
        );
        return;
      }
      written.add(change.path);
      writtenIds.add(change.id);
    }
    pendingChanges = null;
    yield SandboxUpdate.changesOutcome(
      DisposableOutcome(
        sandboxId: pending.sandboxId,
        outcome: DisposableOutcomeKind.applied,
        applied: List<String>.unmodifiable(written),
        discarded: <String>[
          for (final DisposableChange change in pending.changes)
            if (!writtenIds.contains(change.id)) change.path,
        ],
      ),
    );
  }

  @override
  Stream<SandboxUpdate> discardChanges({required String sandboxId}) async* {
    _check();
    discardCalls.add(sandboxId);
    final DisposableChanges? pending = pendingChanges;
    if (pending == null) {
      yield SandboxUpdate.diagnostic(
        _notApplied('no changes of a disposable run are waiting'),
      );
      return;
    }
    pendingChanges = null;
    yield SandboxUpdate.changesOutcome(
      DisposableOutcome(
        sandboxId: pending.sandboxId,
        outcome: DisposableOutcomeKind.discarded,
        discarded: <String>[
          for (final DisposableChange change in pending.changes) change.path,
        ],
      ),
    );
  }

  // --- Wer welchen Server nutzt (HUM-405) --------------------------------
  //
  // Bearbeiten, Zuordnen und Bestätigen wie der Daemon: Namen ohne Server
  // sind `CONFIG_021`, `default` lässt sich keinem Server zuordnen, eine
  // Zuordnung des Projekts gilt als bestätigt. Der Fake schreibt keine
  // Datei; er hält Profile und Projekt im Speicher.

  /// The server each `LlmKey(set)` named, empty for none, in call order.
  final List<String> setKeyServers = <String>[];

  /// The session profiles `LlmServers` lists, as the test sets them.
  List<ProfileUse> profileUses = <ProfileUse>[];

  /// The project folder with its server, as the test sets it.
  ProjectUse? projectUse;

  /// Every confirmation received, as `dir server`, in call order.
  final List<String> confirmedProjects = <String>[];

  @override
  Future<SavedServers> editLlmServer(
    String name, {
    String? endpoint,
    List<String>? models,
    bool? local,
  }) async {
    _serverCheck();
    final SavedServer old = _server(name) ?? _unknownServer(name);
    if (endpoint != null && !_isUsableEndpoint(endpoint)) {
      throw DaemonException(
        Diagnostic(
          code: 'CONFIG_003',
          severity: Severity.error,
          why:
              'the endpoint of the server $name is not a URL with the scheme '
              'http or https and a host',
        ),
      );
    }
    serverRequests.add('edit $name');
    // Wie der Daemon (HUM-405, Review): Eine neue Herkunft nimmt den
    // Schlüssel der alten Adresse mit.
    final bool moved = endpoint != null && !_sameOrigin(endpoint, old.endpoint);
    if (moved) {
      if (name == activeServer) {
        llmKey = LlmKeyStatus.unset;
      } else {
        serverKeys.remove(name);
      }
    }
    savedServers = <SavedServer>[
      for (final SavedServer server in savedServers)
        if (server.name == name)
          SavedServer(
            name: name,
            endpoint: endpoint ?? old.endpoint,
            models: models == null
                ? old.models
                : <String>[
                    for (final String model in models)
                      if (model.trim().isNotEmpty) model.trim(),
                  ],
            keyRef: moved ? '' : old.keyRef,
            profiles: old.profiles,
            // Wie der Daemon (GitHub #115): Eine neue Herkunft nimmt die
            // Markierung mit; ein `local` im selben Auftrag setzt sie neu.
            local: local ?? (!moved && old.local),
          )
        else
          server,
    ];
    if (name == activeServer) {
      final SavedServer now = _server(name)!;
      _setFormValue(FormKeys.llmEndpoint, now.endpoint);
      _setFormValue(
        FormKeys.llmModels,
        now.models.isEmpty ? '-' : jsonEncode(now.models),
      );
    }
    return _serverList();
  }

  @override
  Future<SavedServers> assignLlmServer({
    required String server,
    String? profile,
    String? projectDir,
  }) async {
    _serverCheck();
    if (server.isNotEmpty) {
      _checkServerName(server);
      _server(server) ?? _unknownServer(server);
    }
    if (profile == 'default') {
      _refuseServers('the profile default applies to every session');
    }
    if (profile != null) {
      serverRequests.add('assign $server profile $profile');
      profileUses = <ProfileUse>[
        for (final ProfileUse use in profileUses)
          if (use.name == profile)
            ProfileUse(
              name: use.name,
              server: server,
              description: use.description,
            )
          else
            use,
      ];
    } else if (projectDir != null) {
      serverRequests.add('assign $server project $projectDir');
      projectUse = ProjectUse(
        dir: projectDir,
        server: server,
        confirmed: server.isNotEmpty,
      );
    } else {
      _refuseServers(
        'the assignment names neither a session profile nor a project folder',
      );
    }
    return _serverList();
  }

  @override
  Future<SavedServers> confirmProjectServer(
    String projectDir,
    String server,
  ) async {
    _serverCheck();
    _server(server) ?? _unknownServer(server);
    confirmedProjects.add('$projectDir $server');
    if (projectUse case final ProjectUse use
        when use.dir == projectDir && use.server == server) {
      projectUse = ProjectUse(
        dir: use.dir,
        server: use.server,
        confirmed: true,
      );
    }
    if (sandbox.llmServer case final LlmServerChoice choice
        when choice.confirmPath == projectDir && choice.name == server) {
      sandbox = sandbox.copyWith(
        llmServer: LlmServerChoice(
          name: choice.name,
          source: choice.source,
          detail: choice.detail,
          refusal: choice.refusal,
          projectDir: choice.projectDir,
          projectPath: choice.projectPath,
        ),
      );
    }
    return _serverList();
  }
}

/// Builder of the events of one scripted flow.
class _ScriptedFlow {
  _ScriptedFlow({
    required this.id,
    required this.method,
    this.scheme = Scheme.https,
    required this.host,
    this.apex = '',
    this.catalogId = '',
    int? port,
    this.isIp = false,
    required this.path,
    this.originTool = '',
    this.passthrough = false,
    this.headers = const <Header>[],
    String body = '',
    this.encoding = '',
    Uint8List? packedBody,
  }) : port = port ?? scheme.defaultPort,
       plainBytes = Uint8List.fromList(utf8.encode(body)),
       bodyBytes = packedBody ?? Uint8List.fromList(utf8.encode(body));

  final FlowId id;
  final Method method;
  final Scheme scheme;
  final String host;

  /// The registrable domain the daemon's catalog would answer for [host].
  ///
  /// Written down per scenario, not derived: the public suffix list lives in
  /// the daemon, and a table here would be a second answer to the same
  /// question (HUM-091). Empty where there is none — an IP literal, or a host
  /// that is itself a public suffix.
  final String apex;

  /// Die Katalog-Kennung, die der Daemon zu [host] nennen würde.
  ///
  /// Wie [apex] je Szenario hingeschrieben und nicht abgeleitet: Die Zuordnung
  /// Host zu Eintrag trifft der Katalog des Daemons, und eine zweite hier wäre
  /// eine zweite Antwort auf dieselbe Frage (HUM-094). Leer, wo der Katalog
  /// nichts findet.
  final String catalogId;
  final int port;
  final bool isIp;
  final String path;
  final String originTool;
  final bool passthrough;
  final List<Header> headers;

  /// Die Bytes, wie die Aufzeichnung sie hält: gepackt, wenn [encoding] eine
  /// Kodierung nennt. `GetBody` ohne `decoded` liefert genau diese.
  final Uint8List bodyBytes;

  /// Dieselben Bytes ohne die Kodierung, also der Byteraum, in den die
  /// Bereiche der Funde zeigen.
  final Uint8List plainBytes;

  /// Der `Content-Encoding` der Anfrage, leer für keinen.
  final String encoding;

  BodyRef get bodyRef => BodyRef(
    sha256: List<int>.filled(32, id.value.hashCode & 0xff),
    size: bodyBytes.length,
    contentType: bodyBytes.isEmpty ? '' : 'application/json',
    contentEncoding: encoding,
  );

  Flow summary(DateTime now) => Flow(
    id: id,
    sessionId: FakeDaemonClient.defaultSession,
    receivedAt: now,
    method: method,
    scheme: scheme,
    authority: Authority(host: host, port: port, isIpLiteral: isIp),
    apex: apex,
    catalogId: catalogId,
    path: path,
    state: FlowState.received,
    requestSize: bodyBytes.length,
    passthrough: passthrough,
    originTool: originTool,
  );

  ScriptedEvent received(Duration after) =>
      ScriptedEvent(after, (FakeSessionState state, DateTime now) {
        final Flow flow = summary(now);
        state.details[id] = FlowDetail(
          summary: flow,
          request: HttpRequest(
            method: method,
            scheme: scheme,
            authority: flow.authority,
            pathAndQuery: path,
            // Eine HTTP/1.1-Anfrage trägt immer `Host`, und eine ohne jede
            // Kopfzeile gilt der Oberfläche als nicht lesbar und bleibt
            // gehalten (HUM-058). Der Fake schickt deshalb, wie der Daemon,
            // `Host` mit, wo ein Skript keine eigene Kopfzeile nennt.
            headers: headers.isEmpty
                ? <Header>[
                    Header(
                      name: 'host',
                      value: utf8.encode(flow.authority.display(scheme)),
                    ),
                  ]
                : headers,
            body: bodyRef,
            version: 'HTTP/1.1',
          ),
          bodyPreview: utf8.decode(bodyBytes, allowMalformed: true),
        );
        final String key = _hexOf(bodyRef.sha256);
        state.bodies[key] = bodyBytes;
        if (encoding.isNotEmpty && !identical(bodyBytes, plainBytes)) {
          state.unpacked[key] = plainBytes;
        }
        return FlowEvent.received(at: now, flow: flow);
      });

  ScriptedEvent analyzed(Duration after, List<Finding> findings) =>
      ScriptedEvent(
        after,
        (FakeSessionState _, DateTime now) =>
            FlowEvent.analyzed(at: now, flowId: id, findings: findings),
      );

  ScriptedEvent held(Duration after, Duration budget) => ScriptedEvent(
    after,
    (FakeSessionState state, DateTime now) => FlowEvent.held(
      at: now,
      flowId: id,
      deadline: now.add(budget),
      queueCount: state.flows.values.where((Flow f) => f.isHeld).length + 1,
    ),
  );

  ScriptedEvent forwarded(Duration after) => ScriptedEvent(
    after,
    (FakeSessionState _, DateTime now) =>
        FlowEvent.forwarded(at: now, flowId: id),
  );

  ScriptedEvent responded(Duration after, int status) => ScriptedEvent(
    after,
    (FakeSessionState _, DateTime now) => FlowEvent.responseHeaders(
      at: now,
      flowId: id,
      head: HttpResponseHead(status: status, version: 'HTTP/1.1'),
    ),
  );

  ScriptedEvent recorded(Duration after) => ScriptedEvent(
    after,
    (FakeSessionState _, DateTime now) =>
        FlowEvent.recorded(at: now, flowId: id),
  );

  static String _hexOf(List<int> bytes) =>
      bytes.map((int b) => b.toRadixString(16).padLeft(2, '0')).join();
}

/// A delay that can be cut short: [wait] completes early, and [cancelled]
/// turns true, when [cancel] is called. The timer is cancelled, not left to
/// fire.
class _CancellableDelay {
  Timer? _timer;
  Completer<void>? _completer;
  bool _cancelled = false;

  /// True after [cancel].
  bool get cancelled => _cancelled;

  /// Completes after [duration], or at once when cancelled.
  Future<void> wait(Duration duration) {
    if (_cancelled) {
      return Future<void>.value();
    }
    final Completer<void> completer = Completer<void>();
    _completer = completer;
    _timer = Timer(duration, () {
      _timer = null;
      _completer = null;
      completer.complete();
    });
    return completer.future;
  }

  /// Stops the pending wait, if any, and every later one.
  void cancel() {
    _cancelled = true;
    _timer?.cancel();
    _timer = null;
    final Completer<void>? completer = _completer;
    _completer = null;
    if (completer != null && !completer.isCompleted) {
      completer.complete();
    }
  }
}

/// True when [rule] alone would have matched [flow] at [now].
///
/// The fake evaluates rules because the daemon does; no screen ever calls
/// this. Every line mirrors `RuleSet::evaluate` and `CompiledRule::matches`
/// in `daemon/crates/rules/src/eval.rs`, because a fake that is more
/// permissive than the engine teaches every test a rule the daemon does not
/// keep.
bool ruleMatchesFlow(Rule rule, Flow flow, {required DateTime now}) {
  final RuleMatcher matcher = rule.matcher;
  // A method the contract does not know never matches anything: the engine
  // answers `Verdict::Default` for it before it looks at a single rule.
  if (flow.method == Method.other) {
    return false;
  }
  if (ruleExpiredAt(rule, now)) {
    return false;
  }
  // The upgrade dimension is symmetric in both directions: a rule without
  // `upgrade` never matches an upgrade, a rule with it never matches an
  // ordinary request. A WebSocket is a different thing from a GET to the same
  // host, and ADR-007 wants its own decision for it.
  final bool flowUpgrades =
      flow.scheme == Scheme.ws || flow.scheme == Scheme.wss;
  if (flowUpgrades != (matcher.upgrade == Upgrade.websocket)) {
    return false;
  }
  // The engine converts pattern and host to A-labels before it compares. The
  // fake carries no IDNA, so it compares the pattern with both forms of the
  // host it has: the A-label and the Unicode form the daemon sent with it.
  if (!hostPatternMatches(matcher.host, flow.host) &&
      !hostPatternMatches(matcher.host, flow.authority.shownHost)) {
    return false;
  }
  if (matcher.methods.isNotEmpty && !matcher.methods.contains(flow.method)) {
    return false;
  }
  if (matcher.scheme != null && matcher.scheme != flow.scheme) {
    return false;
  }
  if (matcher.port != 0 && matcher.port != flow.authority.port) {
    return false;
  }
  if (matcher.path.isNotEmpty && !pathPatternMatches(matcher.path, flow.path)) {
    return false;
  }
  return true;
}

/// True when the host glob [pattern] matches [host].
///
/// Labels are compared as labels, never as text: `*.github.com` matches
/// neither `evil-github.com` nor `github.com.evil.io`. A pattern that starts
/// with `**` also matches the name without those labels, so `**.example.com`
/// matches `example.com` itself.
bool hostPatternMatches(String pattern, String host) {
  if (pattern.isEmpty) {
    return false;
  }
  if (pattern.startsWith('ip:')) {
    return pattern.substring(3) == host;
  }
  if (pattern.startsWith('cidr:')) {
    // A network needs address arithmetic the fake has no reason to carry;
    // saying "no match" promises less than a guess would.
    return false;
  }
  if (!pattern.contains('*')) {
    return pattern.toLowerCase() == host.toLowerCase();
  }
  return _globMatches(
    pattern.toLowerCase().split('.'),
    host.toLowerCase().split('.'),
  );
}

/// The comparison of `host::glob_matches`, label by label.
bool _globMatches(List<String> pattern, List<String> labels) {
  if (_matchesFrom(pattern, labels)) {
    return true;
  }
  // The apex exception: `**.example.com` matches `example.com`. It holds only
  // for a leading `**` and only when something follows it -- a `**` in the
  // middle of a pattern still wants at least one label.
  return pattern.length > 1 &&
      pattern.first == '**' &&
      _matchesFrom(pattern.sublist(1), labels);
}

bool _matchesFrom(List<String> pattern, List<String> labels) {
  if (pattern.isEmpty) {
    return labels.isEmpty;
  }
  final String head = pattern.first;
  final List<String> rest = pattern.sublist(1);
  if (head == '**') {
    // One or more labels, never zero.
    for (int taken = 1; taken <= labels.length; taken++) {
      if (_matchesFrom(rest, labels.sublist(taken))) {
        return true;
      }
    }
    return false;
  }
  if (labels.isEmpty) {
    return false;
  }
  if (head != '*' && head != labels.first) {
    return false;
  }
  return _matchesFrom(rest, labels.sublist(1));
}

/// True when the path pattern matches [pathAndQuery].
///
/// A pattern that starts with `~` is an unanchored regular expression; every
/// other pattern is a glob in which `*` stops at a `/` and `**` does not.
bool pathPatternMatches(String pattern, String pathAndQuery) {
  final String path = pathAndQuery.split('?').first;
  if (pattern.startsWith('~')) {
    try {
      return RegExp(pattern.substring(1)).hasMatch(path);
    } on FormatException {
      return false;
    }
  }
  final StringBuffer expression = StringBuffer('^');
  for (int i = 0; i < pattern.length; i++) {
    final String char = pattern[i];
    if (char == '*') {
      if (i + 1 < pattern.length && pattern[i + 1] == '*') {
        expression.write('.*');
        i++;
      } else {
        expression.write('[^/]*');
      }
      continue;
    }
    expression.write(RegExp.escape(char));
  }
  expression.write(r'$');
  return RegExp(expression.toString()).hasMatch(path);
}

/// How far the fake counts before `FlowPage.total` becomes a lower bound.
///
/// The same ceiling the recorder uses (`COUNT_CEILING`, ten thousand), so the
/// history screen practises against the number it will really see: at the
/// ceiling the total means "at least this many" (`backlog/CONVENTIONS.md`
/// 4.14).
const int fakeCountCeiling = 10000;

/// Every key of the recorder's filter language, in the order the daemon lists
/// them in its refusal (`daemon/crates/recorder/src/filter.rs`, `KEYS`).
const List<String> fakeFilterKeys = <String>[
  'host',
  'apex',
  'state',
  'method',
  'decision',
  'reason',
  'rule',
  'status',
  'since',
  'until',
  'findings',
  'session',
  'path',
  'edited',
  'passthrough',
  'upgrade',
  // `meta:true` is exactly the requests to `humanitl.internal` the proxy
  // answered itself, `meta:false` exactly the rest; without the term both
  // appear (HUM-103). It stands next to `decision:`, not inside it: nobody
  // decided about a meta request, so `decision:allow` and `decision:block`
  // leave one out on their own.
  'meta',
];

/// What a page is sorted by in the fake; the four keys of `SortKey`.
enum FakeSortKey {
  /// Arrival time.
  ts,

  /// Target host.
  host,

  /// Duration.
  duration,

  /// Request plus response size.
  size,
}

/// The filter expression of `ListFlows`, as far as an in-memory list needs it.
///
/// The grammar is the recorder's, and so is the refusal: an unknown key comes
/// back as `RECORDER_002` naming every valid key, because the surface must
/// practise against the answer it will really get (`backlog/CONVENTIONS.md`
/// 4.12: the fake reports the same codes as the daemon).
class FakeFlowFilter {
  FakeFlowFilter._(this._tests);

  final List<bool Function(Flow flow)> _tests;

  /// A filter that takes every row.
  static FakeFlowFilter get all => FakeFlowFilter._(const []);

  /// Reads [input]; [now] is the reference point of `since:10m`.
  ///
  /// Throws a [DaemonException] with `RECORDER_002` for an unknown key, a
  /// missing value, a number that is none, an unreadable time or a comparison
  /// on a key that takes none.
  static FakeFlowFilter parse(String input, DateTime now) {
    final List<bool Function(Flow flow)> tests = <bool Function(Flow flow)>[];
    for (final String term in _tokenize(input)) {
      tests.add(_translate(term, now));
    }
    return FakeFlowFilter._(tests);
  }

  /// True when [flow] passes every term.
  bool matches(Flow flow) {
    for (final bool Function(Flow flow) test in _tests) {
      if (!test(flow)) {
        return false;
      }
    }
    return true;
  }

  static List<String> _tokenize(String input) {
    final List<String> terms = <String>[];
    final StringBuffer current = StringBuffer();
    bool quoted = false;
    bool started = false;
    for (final int rune in input.runes) {
      final String char = String.fromCharCode(rune);
      if (char == '"') {
        quoted = !quoted;
        started = true;
        current.write(char);
      } else if (!quoted && char.trim().isEmpty) {
        if (started) {
          terms.add(current.toString());
          current.clear();
          started = false;
        }
      } else {
        started = true;
        current.write(char);
      }
    }
    if (started) {
      terms.add(current.toString());
    }
    return terms.where((String term) => term.isNotEmpty).toList();
  }

  static bool Function(Flow flow) _translate(String term, DateTime now) {
    final (String? key, String rest) = _splitKey(term);
    if (key == null) {
      final String word = _unquote(term).toLowerCase();
      return (Flow flow) =>
          flow.host.toLowerCase().contains(word) ||
          flow.path.toLowerCase().contains(word);
    }
    if (!fakeFilterKeys.contains(key)) {
      throw DaemonException(_refuse(_unknownKey(term, key)));
    }
    final (String? cmp, String atom) = _splitCmp(rest);
    final String value = _unquote(atom);
    if (value.isEmpty) {
      throw DaemonException(
        _refuse('the filter term "$term" has no value; write $key:<value>'),
      );
    }
    final String lower = value.toLowerCase();
    switch (key) {
      case 'host':
        _rejectCmp(cmp, key, term);
        return (Flow flow) => _suffixMatch(flow.host, lower);
      // `apex:` compares exactly, like the daemon's `apex = ?`: the value in
      // the term and the value in the row are the same string. A suffix match
      // would put two strangers' registrations into one answer, and
      // `apex:github.io` would find `b.github.io`, which the daemon never
      // does (HUM-091).
      case 'apex':
        _rejectCmp(cmp, key, term);
        return (Flow flow) => flow.apex.toLowerCase() == lower;
      case 'state':
        _rejectCmp(cmp, key, term);
        return (Flow flow) => _snake(flow.state.name) == lower;
      case 'method':
        _rejectCmp(cmp, key, term);
        return (Flow flow) => flow.methodLabel == value.toUpperCase();
      case 'decision':
        _rejectCmp(cmp, key, term);
        return (Flow flow) =>
            flow.decision != null && _snake(flow.decision!.name) == lower;
      case 'reason':
        _rejectCmp(cmp, key, term);
        return (Flow flow) =>
            flow.blockReason != null && _snake(flow.blockReason!.name) == lower;
      case 'rule':
        _rejectCmp(cmp, key, term);
        return (Flow flow) => flow.ruleId?.value == value;
      case 'session':
        _rejectCmp(cmp, key, term);
        return (Flow flow) => flow.sessionId.value == value;
      case 'path':
        _rejectCmp(cmp, key, term);
        return (Flow flow) => flow.path.toLowerCase().contains(lower);
      case 'upgrade':
        _rejectCmp(cmp, key, term);
        // No flow carries an upgrade in M1; the key parses so that the
        // grammar of the daemon and of the fake stay the same size.
        return (Flow flow) => lower == 'none';
      case 'status':
        final int wanted = _number(value, term);
        return (Flow flow) => _compareInt(flow.status, cmp, wanted);
      case 'findings':
        final int wanted = _number(value, term);
        return (Flow flow) => _compareInt(flow.findingCount, cmp, wanted);
      case 'since':
        _rejectCmp(cmp, key, term);
        final DateTime from = _timestamp(value, now, term);
        return (Flow flow) => !flow.receivedAt.isBefore(from);
      case 'until':
        _rejectCmp(cmp, key, term);
        final DateTime to = _timestamp(value, now, term);
        return (Flow flow) => !flow.receivedAt.isAfter(to);
      case 'edited':
        _rejectCmp(cmp, key, term);
        final bool wanted = _boolean(value, term);
        return (Flow flow) => flow.edited == wanted;
      case 'passthrough':
        _rejectCmp(cmp, key, term);
        final bool wanted = _boolean(value, term);
        return (Flow flow) => flow.passthrough == wanted;
      case 'meta':
        _rejectCmp(cmp, key, term);
        final bool wanted = _boolean(value, term);
        return (Flow flow) => flow.meta == wanted;
      default:
        throw DaemonException(_refuse(_unknownKey(term, key)));
    }
  }

  /// The order of `ListFlows.order_by`; an unknown key is `IPC_005`, never a
  /// silent fallback to another order.
  static (FakeSortKey, bool) order(String orderBy) {
    final List<String> words = orderBy.toLowerCase().split(RegExp(r'\s+'))
      ..removeWhere((String word) => word.isEmpty);
    final String key = words.isEmpty ? 'ts' : words.first;
    final FakeSortKey sort = switch (key) {
      'received_at' || 'ts' || 'time' => FakeSortKey.ts,
      'host' => FakeSortKey.host,
      'duration' => FakeSortKey.duration,
      'size' => FakeSortKey.size,
      _ => throw DaemonException(
        Diagnostic(
          code: 'IPC_005',
          severity: Severity.error,
          why:
              '"$key" is not a sort key; list_flows sorts by received_at, '
              'host, duration or size',
        ),
      ),
    };
    return (sort, !words.skip(1).contains('asc'));
  }

  static String _unknownKey(String term, String key) =>
      'the filter term "$term" uses the unknown key "$key"; valid keys are '
      '${fakeFilterKeys.join(', ')}';

  static Diagnostic _refuse(String why) =>
      Diagnostic(code: 'RECORDER_002', severity: Severity.error, why: why);

  static (String?, String) _splitKey(String term) {
    if (term.startsWith('"')) {
      return (null, term);
    }
    final int index = term.indexOf(':');
    if (index <= 0) {
      return (null, term);
    }
    final String key = term.substring(0, index);
    final bool wordy = key.runes.every(
      (int rune) =>
          (rune >= 0x41 && rune <= 0x5a) ||
          (rune >= 0x61 && rune <= 0x7a) ||
          rune == 0x5f,
    );
    if (!wordy) {
      return (null, term);
    }
    return (key.toLowerCase(), term.substring(index + 1));
  }

  static (String?, String) _splitCmp(String value) {
    for (final String text in <String>['>=', '<=', '>', '<']) {
      if (value.startsWith(text)) {
        return (text, value.substring(text.length));
      }
    }
    return (null, value);
  }

  static void _rejectCmp(String? cmp, String key, String term) {
    if (cmp != null) {
      throw DaemonException(
        _refuse(
          'the filter term "$term" compares with an operator, but $key: takes '
          'a plain value; only status: and findings: accept >, >=, < and <=',
        ),
      );
    }
  }

  static bool _compareInt(int actual, String? cmp, int wanted) => switch (cmp) {
    '>=' => actual >= wanted,
    '<=' => actual <= wanted,
    '>' => actual > wanted,
    '<' => actual < wanted,
    _ => actual == wanted,
  };

  static int _number(String value, String term) {
    final int? parsed = int.tryParse(value);
    if (parsed == null) {
      throw DaemonException(
        _refuse(
          'the filter term "$term" needs a whole number, "$value" is not one',
        ),
      );
    }
    return parsed;
  }

  static bool _boolean(String value, String term) =>
      switch (value.toLowerCase()) {
        'true' || 'yes' || '1' => true,
        'false' || 'no' || '0' => false,
        _ => throw DaemonException(
          _refuse(
            'the filter term "$term" needs true or false, "$value" is neither',
          ),
        ),
      };

  static DateTime _timestamp(String value, DateTime now, String term) {
    final Duration? relative = _relative(value);
    if (relative != null) {
      return now.subtract(relative);
    }
    final DateTime? parsed = DateTime.tryParse(value);
    if (parsed != null) {
      return parsed;
    }
    throw DaemonException(
      _refuse(
        'the filter term "$term" needs an ISO-8601 timestamp '
        '(2026-09-03T10:00:00Z) or a relative duration (30s, 10m, 2h, 1d, '
        '1w), "$value" is neither',
      ),
    );
  }

  static Duration? _relative(String value) {
    if (value.length < 2) {
      return null;
    }
    final String unit = value.substring(value.length - 1).toLowerCase();
    final int? amount = int.tryParse(value.substring(0, value.length - 1));
    if (amount == null) {
      return null;
    }
    return switch (unit) {
      's' => Duration(seconds: amount),
      'm' => Duration(minutes: amount),
      'h' => Duration(hours: amount),
      'd' => Duration(days: amount),
      'w' => Duration(days: amount * 7),
      _ => null,
    };
  }

  /// `host:github.com` matches `github.com` and `api.github.com`, never
  /// `notgithub.com`: the comparison runs on whole labels.
  static bool _suffixMatch(String host, String suffix) {
    final String lower = host.toLowerCase();
    return lower == suffix || lower.endsWith('.$suffix');
  }

  static String _unquote(String value) {
    final String trimmed = value.replaceAll('"', '');
    return trimmed;
  }
}

/// A Dart enum name as the daemon writes it: `allowEdited` is `allow_edited`.
String _snake(String name) => name.replaceAllMapped(
  RegExp('[A-Z]'),
  (Match match) => '_${match.group(0)!.toLowerCase()}',
);

/// Wann die aufgezeichnete History beginnt.
///
/// Ein fester Zeitpunkt, damit derselbe Aufruf zweimal dieselben Zeilen
/// ergibt: ein Golden und ein Paging-Test bedeuten sonst zweimal etwas
/// anderes.
final DateTime historyEpoch = DateTime.utc(2026, 9, 3, 9);

/// Der Abstand zweier aufgezeichneter Anfragen.
///
/// Eine halbe Minute, damit eine Sitzung über Stunden läuft: nur dann sagen
/// `since:10m` und `until:` etwas, und nur dann stehen in der Zeitspalte
/// Stunden, Minuten und Sekunden nebeneinander.
const Duration historyStep = Duration(seconds: 30);

/// Die Sitzung, zu der die aufgezeichneten Flows gehören.
///
/// Nicht [FakeDaemonClient.defaultSession]: die History ist das Archiv
/// vergangener Sitzungen, und eine aufgezeichnete Zeile, die sich als die
/// laufende Sitzung ausgibt, wäre eine Unwahrheit über ihre Herkunft
/// (`backlog/CONVENTIONS.md` 4.13). Der Filter `session:` unterscheidet die
/// beiden damit auch im Fake.
const SessionId historySession = SessionId(
  '018f0004-0000-7000-8000-000000000001',
);

/// Die Regel, die in dieser Aufzeichnung entschieden hat.
///
/// Eine eigene, nicht [FakeDaemonClient.bundledBlockRule]: die gebündelte
/// Regel blockiert, und sie als Quelle einer Freigabe auszugeben behauptete
/// etwas, das ihr Regelsatz nicht hergibt.
const RuleId historyRule = RuleId('018f0005-0000-7000-8000-0000000000b7');

/// Die Ziele, die der Recorder gesehen hat, in fester Reihenfolge.
///
/// Acht, und alle sechs Methoden, die ein Badge hat: die Methodenspalte wird
/// sonst nie breit genug getestet.
/// Methode, Host, registrierbare Domain und Pfad einer aufgezeichneten Zeile.
///
/// Die Domain steht daneben, statt aus dem Host zu folgen: Sie kommt im echten
/// Betrieb aus der Public Suffix List des Daemons, und eine zweite Ableitung
/// hier waere eine zweite Antwort auf dieselbe Frage (HUM-091).
/// `googleapis.com` steht selbst in der Liste, also ist
/// `storage.googleapis.com` die Domain und nicht ihre Unterdomain.
const List<(Method, String, String, String)> _historyTargets =
    <(Method, String, String, String)>[
      (
        Method.get,
        'registry.npmjs.org',
        'npmjs.org',
        '/react/-/react-19.2.0.tgz',
      ),
      (Method.post, 'api.github.com', 'github.com', '/graphql'),
      (Method.get, 'pypi.org', 'pypi.org', '/simple/requests/'),
      (
        Method.put,
        'storage.googleapis.com',
        'storage.googleapis.com',
        '/bucket/object.json',
      ),
      (
        Method.patch,
        'gitlab.com',
        'gitlab.com',
        '/api/v4/projects/9/merge_requests/3',
      ),
      (Method.delete, 'api.example.org', 'example.org', '/v1/items/42'),
      (Method.head, 'example.org', 'example.org', '/'),
      (Method.post, 'telemetry.vendor.io', 'vendor.io', '/v2/collect'),
    ];

/// Legt [count] aufgezeichnete Flows in [state], ab [start], einen alle
/// [historyStep].
///
/// Deterministisch: derselbe Aufruf ergibt dieselben Zeilen, sonst bedeuten
/// ein Golden und ein Paging-Test zweimal etwas anderes. Zwölf Zeilen decken
/// alle acht Sichtzustände ab und geben dabei die Mischung wieder, die eine
/// echte Sitzung hat — die meisten Anfragen gehen durch, wenige werden
/// blockiert, eine wartet noch.
void seedHistory(
  FakeSessionState state, {
  required int count,
  required DateTime start,
}) {
  for (int i = 0; i < count; i++) {
    final _SeededFlow seeded = _SeededFlow(index: i, start: start);
    state.flows[seeded.id] = seeded.summary;
    state.details[seeded.id] = seeded.detail;
    if (seeded.bodyBytes.isNotEmpty) {
      state.bodies[_hexOfBytes(seeded.bodyRef.sha256)] = seeded.bodyBytes;
    }
    if (seeded.responseBytes.isNotEmpty) {
      state.bodies[_hexOfBytes(seeded.responseRef.sha256)] =
          seeded.responseBytes;
    }
    if (seeded.summary.edited) {
      state.bodies[_hexOfBytes(seeded.editedRef.sha256)] = seeded.editedBytes;
    }
  }
}

/// Eine aufgezeichnete Zeile, aus ihrem Index abgeleitet.
class _SeededFlow {
  _SeededFlow({required this.index, required DateTime start})
    : receivedAt = start.add(historyStep * index);

  final int index;
  final DateTime receivedAt;

  (Method, String, String, String) get _target =>
      _historyTargets[index % _historyTargets.length];

  Method get method => passthrough ? Method.post : _target.$1;
  String get host => _target.$2;

  /// Die registrierbare Domain der Zeile; leer fuer die Durchreiche, weil dort
  /// eine IP-Adresse steht und eine Adresse keine Domain hat.
  String get apex => passthrough ? '' : _target.$3;
  String get path => _target.$4;

  /// Welche der zwölf Zeilenformen diese ist.
  ///
  /// Zwölf und nicht acht: acht Formen ergäben genau eine Freigabe je acht
  /// Zeilen, und eine Liste, in der jeder achte Flow blockiert wurde, sieht
  /// aus wie ein Angriff und nicht wie ein Arbeitstag.
  int get _shape => index % 12;

  bool get passthrough => _shape == 10;

  FlowId get id => FlowId(
    '018f0004-0000-7000-8000-${(index + 1).toRadixString(16).padLeft(12, '0')}',
  );

  bool get _carriesBody =>
      method == Method.post || method == Method.put || method == Method.patch;

  /// Wie der Rumpf der Anfrage auf der Leitung stand.
  ///
  /// Die meisten Anfragen tragen JSON. Der Upload in den Bucket geht gepackt
  /// (`Content-Encoding: gzip`), die Telemetrie als Protobuf; ohne diese
  /// beiden zeigte `HUMANITL_FAKE=history` weder das Auspacken noch die
  /// Hex-Ansicht des History-Details (HUM-116).
  _SeededBody get _bodyForm => switch (host) {
    _ when passthrough => _SeededBody.json,
    'storage.googleapis.com' => _SeededBody.gzip,
    'telemetry.vendor.io' => _SeededBody.binary,
    _ => _SeededBody.json,
  };

  String get _contentType => _bodyForm == _SeededBody.binary
      ? 'application/x-protobuf'
      : 'application/json';

  Uint8List get bodyBytes {
    if (!_carriesBody) {
      return Uint8List(0);
    }
    final List<int> json = utf8.encode(
      '{"flow": "${id.value}", "path": "$_pathAndQuery"}',
    );
    return Uint8List.fromList(switch (_bodyForm) {
      _SeededBody.json => json,
      _SeededBody.gzip => gzip.encode(json),
      // Feldnummer und Länge wie in Protobuf, dann die Flow-Id im Klartext,
      // dann Steuerbytes. Die Bytes sind kein Text, bleiben aber gültiges
      // UTF-8 mit der Id darin: ein Rumpf muss seinem Flow zuzuordnen sein.
      _SeededBody.binary => <int>[
        0x08,
        0x01,
        0x12,
        id.value.length,
        ...utf8.encode(id.value),
        for (int i = 0; i < 48; i++) i % 8,
      ],
    });
  }

  /// Der Pfad mit einer Abfrage, die sich je Zeile ändert.
  ///
  /// Die Pfadspalte kürzt in der Mitte; ohne wechselnde Länge prüft das
  /// niemand.
  String get _pathAndQuery => passthrough ? '/api/chat' : '$path?page=$index';

  BodyRef get bodyRef => BodyRef(
    sha256: _digest('request'),
    size: bodyBytes.length,
    contentType: bodyBytes.isEmpty ? '' : _contentType,
    // Dieselbe Auskunft wie die Kopfzeile der Anfrage; der Daemon füllt sie
    // aus derselben Quelle (HUM-119).
    contentEncoding: _bodyForm == _SeededBody.gzip ? 'gzip' : '',
  );

  /// Ein Schlüssel, der zu genau einem Rumpf gehört.
  ///
  /// Aus der Flow-Id und der Rolle, nicht aus dem Index: ein einzelnes Byte
  /// hat 256 Werte, und ab der 257. Zeile lieferte `GetBody` die Bytes eines
  /// fremden Flows, während die Größe daneben etwas anderes behauptete. Die
  /// Aufzeichnung von zehntausend Zeilen ist genau der Fall, für den dieses
  /// Szenario da ist.
  ///
  /// Jedes Ausgabebyte faltet die **ganze** Zeichenkette (`FNV-1a`, je Byte
  /// mit anderem Startwert). Zwei Flow-Ids unterscheiden sich nur am Ende;
  /// ein Verfahren, das die ersten zweiunddreißig Zeichen abtastet, gäbe
  /// allen denselben Schlüssel.
  List<int> _digest(String role) {
    final List<int> seed = utf8.encode('${id.value}#$role');
    return List<int>.generate(32, (int i) {
      int hash = (0x811c9dc5 ^ (i * 0x01000193)) & 0xffffffff;
      for (final int byte in seed) {
        hash = ((hash ^ byte) * 0x01000193) & 0xffffffff;
      }
      return (hash >> 8) & 0xff;
    });
  }

  /// Der Status, den diese Zeilenform trägt.
  ///
  /// Steht vor [summary], damit [responseBytes] und [_responseSize] auf
  /// dieselbe Zahl zeigen: eine Zeile, die 900 Byte meldet und einen leeren
  /// Rumpf mitgibt, widerspricht sich selbst (`backlog/CONVENTIONS.md` 4.13).
  int get _status => switch (_shape) {
    0 || 11 => 0,
    4 => 204,
    6 || 7 => 403,
    9 => 504,
    _ => 200,
  };

  /// Der Rumpf der Antwort, wo eine ankam.
  ///
  /// Auch eine Ablehnung hat einen: die 403 schreibt der Proxy selbst, und
  /// der Export zeigt sie als `content.text` (`backlog/sprint-2.md`,
  /// HAR-Mapping). Die Füllung wächst mit dem Index, damit die Größenspalte
  /// und die Sortierung nach Größe etwas zu unterscheiden haben.
  Uint8List get responseBytes {
    if (_status == 0 || _status == 204) {
      return Uint8List(0);
    }
    final String head = switch (_status) {
      403 => '{"error": "blocked", "flow": "${id.value}"',
      504 => '{"error": "timeout", "flow": "${id.value}"',
      _ => '{"ok": true, "flow": "${id.value}"',
    };
    final String pad = List<String>.filled(index % 31, 'x').join();
    return Uint8List.fromList(utf8.encode('$head, "pad": "$pad"}'));
  }

  BodyRef get responseRef => BodyRef(
    sha256: _digest('response'),
    size: responseBytes.length,
    contentType: responseBytes.isEmpty ? '' : 'application/json',
  );

  /// Die Anfrage, wie der Mensch sie vor dem Senden geändert hat.
  ///
  /// Nur bei der bearbeiteten Form. Eine Zeile mit `edited: true` und einem
  /// leeren „Edited"-Tab behauptete eine Bearbeitung, die es nicht gab
  /// (`backlog/CONVENTIONS.md` 4.13).
  Uint8List get editedBytes => Uint8List.fromList(
    utf8.encode('{"flow": "${id.value}", "note": "redacted by hand"}'),
  );

  BodyRef get editedRef => BodyRef(
    sha256: _digest('request_edited'),
    size: editedBytes.length,
    contentType: 'application/json',
  );

  /// Die Funde, die [Flow.findingCount] zählt.
  ///
  /// Genau so viele, wie die Zeile behauptet: eine Zahl ohne Fundliste
  /// dahinter ist der Widerspruch, den 4.13 verbietet, und im JSONL-Export
  /// stünde `findings_count: 2` neben `findings: []`.
  List<Finding> get findings => _findingCount == 0
      ? const <Finding>[]
      : <Finding>[
          const Finding(
            kind: 'api_key.github',
            location: FindingLocation.header,
            headerName: 'authorization',
            spanStart: 7,
            spanEnd: 47,
            tier: FindingTier.checksum,
            displayPrefix: 'ghp_R8kQ',
          ),
          const Finding(
            kind: 'email',
            location: FindingLocation.body,
            spanStart: 12,
            spanEnd: 38,
            tier: FindingTier.regex,
            displayPrefix: 'nils.hof',
          ),
        ].take(_findingCount).toList(growable: false);

  /// Wie viele Funde diese Zeile trägt.
  int get _findingCount => index % 7 == 0 ? 2 : 0;

  /// Größen und Dauern bleiben beschränkt.
  ///
  /// Eine Dauer, die mit dem Index wächst, wäre bei zehntausend Zeilen eine
  /// Anfrage von einer Stunde, und die Sortierung nach Dauer wäre dieselbe
  /// wie die nach Zeit — ein Test, der beide unterscheiden soll, unterschiede
  /// dann nichts.
  int get _requestSize => 180 + (index % 17) * 64;

  /// Genau die Länge dessen, was aufgezeichnet wurde.
  int get _responseSize => responseBytes.length;
  Duration get _duration => Duration(milliseconds: 40 + (index % 23) * 17);

  Flow get summary {
    final Flow base = Flow(
      id: id,
      sessionId: historySession,
      receivedAt: receivedAt,
      method: method,
      scheme: passthrough ? Scheme.http : Scheme.https,
      authority: passthrough
          ? const Authority(
              host: '192.168.1.50',
              port: 11434,
              isIpLiteral: true,
            )
          : Authority(host: host, port: 443),
      apex: apex,
      path: _pathAndQuery,
      state: FlowState.recorded,
      status: _status,
      requestSize: _requestSize,
      responseSize: _responseSize,
      duration: _duration,
      // Findings folgen nicht der Zeilenform, damit ein Filter
      // `findings:>0` quer durch die Zustände schneidet und nicht einen
      // einzigen von ihnen auswählt.
      findingCount: _findingCount,
      originTool: 'opencode',
      decidedAt: receivedAt.add(const Duration(seconds: 2)),
    );
    return switch (_shape) {
      // Wartet noch: keine Entscheidung, kein Status, eine Frist.
      0 => base.copyWith(
        state: FlowState.held,
        duration: null,
        deadline: receivedAt.add(const Duration(minutes: 5)),
        heldAt: receivedAt,
        decidedAt: null,
      ),
      1 || 2 || 3 => base.copyWith(
        decision: DecisionKind.allow,
        decisionSource: DecisionSource.user,
      ),
      // Freigegeben, aber ohne Inhalt in der Antwort.
      4 => base.copyWith(
        decision: DecisionKind.allow,
        decisionSource: DecisionSource.user,
      ),
      5 => base.copyWith(
        decision: DecisionKind.allowEdited,
        decisionSource: DecisionSource.user,
        edited: true,
      ),
      // Von Hand blockiert, mit der Notiz an den Agenten. Nur diese Form
      // trägt eine: Eine Freigabe, ein Ablauf und eine Regel-Sperre haben
      // keine, und eine Aufzeichnung, in der jede Zeile eine hätte, zeigte
      // nicht mehr, wo der Mensch etwas dazugesagt hat (HUM-117).
      6 => base.copyWith(
        decision: DecisionKind.block,
        decisionSource: DecisionSource.user,
        blockReason: BlockReason.user,
        decisionNote: 'use PyPI, this endpoint is not approved',
      ),
      // Von einer Regel blockiert, der häufigste automatische Fall.
      7 => base.copyWith(
        decision: DecisionKind.block,
        decisionSource: DecisionSource.rule,
        blockReason: BlockReason.rule,
        ruleId: historyRule,
      ),
      8 => base.copyWith(
        decision: DecisionKind.allow,
        decisionSource: DecisionSource.rule,
        ruleId: historyRule,
      ),
      9 => base.copyWith(
        decision: DecisionKind.timedOut,
        decisionSource: DecisionSource.timeout,
        blockReason: BlockReason.timeout,
      ),
      10 => base.copyWith(
        decision: DecisionKind.allow,
        decisionSource: DecisionSource.passthrough,
        passthrough: true,
      ),
      _ => base.copyWith(
        state: FlowState.failed,
        decision: DecisionKind.allow,
        decisionSource: DecisionSource.user,
        upstreamError: UpstreamError.connect,
      ),
    };
  }

  FlowDetail get detail {
    final Flow flow = summary;
    return FlowDetail(
      summary: flow,
      findings: findings,
      editedRequest: flow.edited
          ? HttpRequest(
              method: method,
              scheme: flow.scheme,
              authority: flow.authority,
              pathAndQuery: flow.path,
              headers: <Header>[
                Header(name: 'accept', value: utf8.encode('application/json')),
                Header(
                  name: 'content-type',
                  value: utf8.encode('application/json'),
                ),
                Header(name: 'host', value: utf8.encode(flow.host)),
              ],
              body: editedRef,
              version: 'HTTP/1.1',
            )
          : null,
      // Dieselbe Bedingung wie beim Kopf darüber, damit die beiden nicht
      // auseinanderlaufen. Der Daemon setzt `response_body` genau dann,
      // wenn eine Antwortnachricht aufgezeichnet ist, und dann auch mit
      // null Bytes (ein 204 etwa); dieses Szenario hat für jeden Status
      // ungleich 0 eine solche Nachricht, deshalb steht sie hier am
      // Status. Der Status allein ist dafür kein Beweis: ein geblockter
      // Flow, eine Meta-Anfrage und ein `GetFlow` auf einen laufenden
      // Flow haben keine Antwortnachricht.
      responseBody: flow.status == 0 ? null : responseRef,
      request: HttpRequest(
        method: method,
        scheme: flow.scheme,
        authority: flow.authority,
        pathAndQuery: flow.path,
        headers: <Header>[
          Header(name: 'accept', value: utf8.encode('application/json')),
          if (_carriesBody)
            Header(name: 'content-type', value: utf8.encode(_contentType)),
          if (_carriesBody && _bodyForm == _SeededBody.gzip)
            Header(name: 'content-encoding', value: utf8.encode('gzip')),
          Header(name: 'host', value: utf8.encode(flow.host)),
          Header(name: 'user-agent', value: utf8.encode('opencode/0.4.2')),
        ],
        body: bodyRef,
        version: 'HTTP/1.1',
      ),
      response: flow.status == 0
          ? null
          : HttpResponseHead(
              status: flow.status,
              headers: <Header>[
                Header(
                  name: 'content-type',
                  value: utf8.encode('application/json'),
                ),
                Header(
                  name: 'content-length',
                  value: utf8.encode('${flow.responseSize}'),
                ),
              ],
              version: 'HTTP/1.1',
            ),
      bodyPreview: utf8.decode(bodyBytes, allowMalformed: true),
    );
  }
}

String _hexOfBytes(List<int> bytes) =>
    bytes.map((int b) => b.toRadixString(16).padLeft(2, '0')).join();

// --- Die gespielte Sandbox (HUM-040) ----------------------------------------
//
// Dieselbe Momentaufnahme, die der Rust-Fake liefert
// (`daemon/crates/ipc/src/fake/mod.rs`). Beide Seiten muessen dasselbe zeigen,
// sonst sieht der Bildschirm unter `--fake-client` anders aus als unter
// `humanitld --fake` (CONVENTIONS 4.7).

/// Der Zustand, mit dem der Fake beginnt: nichts laeuft, und der Bildschirm
/// zeigt, was ein Start taete.
SandboxStatus defaultSandbox_() => SandboxStatus(
  profile: 'default',
  sessionId: FakeDaemonClient.defaultSession,
  workDirHost: FakeDaemonClient.defaultWorkDir,
  llmEndpoint: 'http://192.168.1.50:11434',
  mounts: fakeSandboxMounts(
    workDir: FakeDaemonClient.defaultWorkDir,
    workMode: WorkMode.rw,
  ),
  env: fakeSandboxEnv(),
  argvPreview: fakeSandboxArgv(
    workDir: FakeDaemonClient.defaultWorkDir,
    workMode: WorkMode.rw,
  ),
  // Wie der Rust-Fake: ohne Wegwerf-Sandbox ist jeder Start direkt, ohne
  // Rueckfall und ohne Hinweis (HUM-357).
  effectiveSandboxMode: SandboxMode.direct,
);

/// Was der Daemon meldet, wenn der Shim keinen Bericht geliefert hat.
///
/// Drei rote Ergebnisse, jedes mit `SANDBOX_013` und derselben Evidenz --
/// genau die Form aus `BwrapBackend::isolation_check`. Der Daemon schickt
/// niemals gar nichts: „kein Bericht" ist selbst ein Ergebnis, und es ist rot.
List<IsolationCheckResult> fakeIsolationNoReport() => <IsolationCheckResult>[
  for (final IsolationCheck check in IsolationCheck.values)
    IsolationCheckResult(
      check: check,
      passed: false,
      evidence: _fakeNoReportEvidence,
      diagnostic: Diagnostic(
        code: DiagnosticCodes.isolationNoReport,
        severity: Severity.blocking,
        title: 'Isolation check without a report',
        why: '${check.name}: $_fakeNoReportEvidence',
      ),
    ),
];

/// Dieselbe Evidenz, die `bwrap.rs` bei ausgebliebenem Bericht schreibt.
const String _fakeNoReportEvidence =
    'no CHECK line from the shim within 5s; the report pipe is closed';

/// Der registrierte Code einer Garantie, als Boden fuer ein Ergebnis ohne
/// eigenen Befund. Die Zuordnung steht im Daemon (`codes.rs`, `bwrap.rs`).
String _isolationCodeOf(IsolationCheck check) => switch (check) {
  IsolationCheck.noNetworkInterface =>
    DiagnosticCodes.isolationNoNetworkInterface,
  IsolationCheck.singleSocket => DiagnosticCodes.isolationSingleSocket,
  IsolationCheck.seccompActive => DiagnosticCodes.isolationSeccompActive,
};

/// Die drei Garantien, wie der Rust-Fake sie meldet
/// (`daemon/crates/ipc/src/fake/mod.rs`, `isolation_checks`).
///
/// Gruen, und jede Evidenz sagt ausdruecklich, dass nichts gemessen wurde und
/// welcher Befehl es messen wuerde. Ein Fake, der einen Beleg vortaeuschte,
/// waere genau die Luege, die dieser Bildschirm nicht haben darf.
List<IsolationCheckResult> fakeIsolationChecks() => <IsolationCheckResult>[
  const IsolationCheckResult(
    check: IsolationCheck.noNetworkInterface,
    passed: true,
    evidence: '$_fakeNothingMeasured (would run: ip link)',
  ),
  const IsolationCheckResult(
    check: IsolationCheck.singleSocket,
    passed: true,
    evidence: '$_fakeNothingMeasured (would run: ss -x)',
  ),
  const IsolationCheckResult(
    check: IsolationCheck.seccompActive,
    passed: true,
    evidence:
        '$_fakeNothingMeasured (would run: grep Seccomp /proc/<agent>/status)',
  ),
];

/// Derselbe Satz wie `NOTHING_MEASURED` im Rust-Fake.
const String _fakeNothingMeasured = 'fake daemon: nothing was measured';

/// Jeder Pfad, den der Agent in der gespielten Sandbox saehe.
List<MountEntry> fakeSandboxMounts({
  required String workDir,
  required WorkMode workMode,
}) => <MountEntry>[
  const MountEntry(dst: '/usr', src: '/usr', mode: MountMode.ro),
  const MountEntry(dst: '/etc/ssl', src: '/etc/ssl', mode: MountMode.ro),
  const MountEntry(
    dst: '/etc/alternatives',
    src: '/etc/alternatives',
    mode: MountMode.ro,
  ),
  const MountEntry(dst: '/bin', mode: MountMode.symlink, linkTarget: 'usr/bin'),
  const MountEntry(dst: '/proc', mode: MountMode.proc),
  const MountEntry(dst: '/dev', mode: MountMode.dev),
  const MountEntry(dst: '/tmp', mode: MountMode.tmpfs),
  const MountEntry(dst: '/dev/shm', mode: MountMode.tmpfs),
  MountEntry(
    dst: '/work',
    src: workDir,
    mode: workMode == WorkMode.ro ? MountMode.ro : MountMode.rw,
    origin: ValueOrigin.session,
  ),
  const MountEntry(dst: '/work/.git/hooks', mode: MountMode.tmpfs),
  const MountEntry(dst: '/work/.envrc', mode: MountMode.masked),
  const MountEntry(dst: '/work/.git/config', mode: MountMode.masked),
  const MountEntry(
    dst: '/run/humanitl/proxy.sock',
    src: r'$XDG_RUNTIME_DIR/humanitl/proxy/proxy.sock',
    mode: MountMode.ro,
    origin: ValueOrigin.session,
  ),
  const MountEntry(
    dst: '/etc/humanitl/ca.crt',
    src: r'$XDG_DATA_HOME/humanitl/ca/ca.crt',
    mode: MountMode.ro,
    origin: ValueOrigin.session,
  ),
  const MountEntry(
    dst: '/run/humanitl/humanitl-shim',
    src: '/usr/lib/humanitl/humanitl-shim',
    mode: MountMode.ro,
    origin: ValueOrigin.session,
  ),
  const MountEntry(
    dst: '/etc/humanitl/AGENTS.md',
    mode: MountMode.masked,
    origin: ValueOrigin.adapter,
  ),
];

/// Die Umgebung der gespielten Sandbox, alphabetisch.
///
/// Zwei Werte sind zurueckgehalten, und beide heissen mit Absicht so, dass
/// keine Regel ueber verdaechtige Endungen sie faende: `AWS_ACCESS_KEY_ID`
/// endet auf `_ID`, `DATABASE_URL` traegt das Passwort in der URL. So zeigt
/// auch der Fake, dass die Vorgabe „zurueckgehalten" lautet und nicht
/// „sichtbar, ausser der Name klingt verdaechtig" (CONVENTIONS 4.17).
List<EnvEntry> fakeSandboxEnv() => <EnvEntry>[
  const EnvEntry(
    key: 'AWS_ACCESS_KEY_ID',
    origin: ValueOrigin.user,
    withheld: true,
  ),
  const EnvEntry(key: 'DATABASE_URL', origin: ValueOrigin.user, withheld: true),
  const EnvEntry(key: 'HOME', value: '/home/agent'),
  const EnvEntry(key: 'HTTPS_PROXY', value: 'http://127.0.0.1:3128'),
  const EnvEntry(key: 'HTTP_PROXY', value: 'http://127.0.0.1:3128'),
  const EnvEntry(
    key: 'HUMANITL_SESSION',
    value: '018f0001-0000-7000-8000-000000000001',
    origin: ValueOrigin.session,
  ),
  const EnvEntry(key: 'NO_PROXY'),
  const EnvEntry(
    key: 'OPENCODE_CONFIG',
    value: '/etc/humanitl/opencode.json',
    origin: ValueOrigin.adapter,
  ),
  const EnvEntry(key: 'PATH', value: '/usr/bin:/bin'),
  const EnvEntry(key: 'SSL_CERT_FILE', value: '/etc/humanitl/ca.crt'),
  const EnvEntry(key: 'TERM', value: 'xterm-256color'),
  const EnvEntry(key: 'USER', value: 'agent'),
];

/// Die Kommandozeile der gespielten Sandbox als eine Zeile.
String fakeSandboxArgv({required String workDir, required WorkMode workMode}) {
  final String work = workMode == WorkMode.ro ? '--ro-bind' : '--bind';
  return 'bwrap --unshare-user --unshare-ipc --unshare-pid --unshare-net '
      '--unshare-uts --unshare-cgroup --die-with-parent --new-session '
      '--cap-drop ALL --disable-userns --hostname sandbox '
      '--ro-bind /usr /usr --ro-bind /etc/ssl /etc/ssl '
      '--ro-bind /etc/alternatives /etc/alternatives --proc /proc --dev /dev '
      '--tmpfs /tmp --tmpfs /dev/shm $work $workDir /work '
      '--tmpfs /work/.git/hooks '
      r'--ro-bind $XDG_RUNTIME_DIR/humanitl/proxy/proxy.sock '
      '/run/humanitl/proxy.sock '
      r'--ro-bind $XDG_DATA_HOME/humanitl/ca/ca.crt /etc/humanitl/ca.crt '
      '--ro-bind /usr/lib/humanitl/humanitl-shim /run/humanitl/humanitl-shim '
      '--ro-bind-data 15 /work/.envrc --ro-bind-data 16 /work/.git/config '
      '--ro-bind-data 40 /etc/humanitl/AGENTS.md --clearenv '
      '--setenv HTTP_PROXY http://127.0.0.1:3128 '
      '--setenv HTTPS_PROXY http://127.0.0.1:3128 '
      // Wie beim echten Daemon: ein zurueckgehaltener Wert steht auch in der
      // Zeile nicht, die man kopieren kann (CONVENTIONS 4.17).
      "--setenv AWS_ACCESS_KEY_ID '<withheld>' "
      "--setenv DATABASE_URL '<withheld>' "
      '--setenv SSL_CERT_FILE /etc/humanitl/ca.crt --chdir /work '
      '-- /run/humanitl/humanitl-shim --proxy-port 3128 -- opencode';
}

/// Das Praefix jedes Belegs aus dem Fake: hier wurde nichts gemessen.
///
/// Wortgleich mit `NOTHING_MEASURED` im Rust-Fake. Ein Beleg, der wie eine
/// echte Messung aussieht, waere in einem Screenshot oder einem Fehlerbericht
/// nicht mehr von einer zu unterscheiden (CONVENTIONS 4.7).
const String fakeNothingMeasured = 'fake daemon: nothing was measured';

/// Die Kennungen der elf Pruefungen, in der Reihenfolge, in der der Daemon sie
/// schickt (`humanitl_sandbox::doctor::CheckId::ALL`).
const List<String> fakeDoctorCheckIds = <String>[
  DoctorCheckId.bwrap,
  DoctorCheckId.userns,
  DoctorCheckId.seccomp,
  DoctorCheckId.runtimeDir,
  DoctorCheckId.systemdUser,
  DoctorCheckId.daemon,
  DoctorCheckId.agent,
  DoctorCheckId.llm,
  DoctorCheckId.tray,
  DoctorCheckId.renderer,
  DoctorCheckId.diskSpace,
];

/// Der Bericht des Rust-Fakes: elf Zeilen, keine davon gemessen.
///
/// Genau die Form, die auch ein echter Daemon auf einem Rechner schickt, auf
/// dem keine der Quellen lesbar ist: `warn`, `DOCTOR_012`, ein Beleg, der mit
/// `not measured` beginnt, und ein Vorschlag, der den Weg zum Nachsehen nennt.
DoctorReport fakeDoctorUnmeasured() => DoctorReport(
  checks: List<DoctorCheck>.unmodifiable(<DoctorCheck>[
    for (final String id in fakeDoctorCheckIds)
      DoctorCheck(
        id: id,
        status: DoctorStatus.warn,
        evidence: 'not measured: $fakeNothingMeasured',
        diagnostic: Diagnostic(
          code: DiagnosticCodes.doctorNotPerformed,
          severity: Severity.warning,
          title: 'Check could not run',
          why: 'the check $id could not be performed: $fakeNothingMeasured',
          fix: const FixAction.copyCommand(command: 'humanitl doctor'),
        ),
      ),
  ]),
);

/// Elf gruene Zeilen, jede mit einem Beleg, der ausdruecklich sagt, dass
/// nichts gemessen wurde.
///
/// Fuer den Weg, auf dem alles stimmt. Er muss sich pruefen lassen, und ohne
/// diesen Bericht gaebe es im Fake keinen Zustand, in dem der Start-Knopf
/// jemals angeht. Der Beleg bleibt gekennzeichnet: gruen heisst hier
/// „gespielt", nicht „gemessen".
DoctorReport fakeDoctorOk() => DoctorReport(
  checks: List<DoctorCheck>.unmodifiable(<DoctorCheck>[
    for (final String id in fakeDoctorCheckIds)
      DoctorCheck(
        id: id,
        status: DoctorStatus.ok,
        evidence: '$fakeNothingMeasured (would check: $id)',
      ),
  ]),
);

/// Elf Zeilen, von denen genau eine `fail` traegt.
///
/// [failing] ist die Kennung der roten Zeile; alle anderen sind gruen. Damit
/// laesst sich pruefen, dass eine einzige rote Zeile den Start sperrt, und
/// zwar die genannte.
DoctorReport fakeDoctorFailing({String failing = DoctorCheckId.bwrap}) =>
    DoctorReport(
      checks: List<DoctorCheck>.unmodifiable(<DoctorCheck>[
        for (final DoctorCheck check in fakeDoctorOk().checks)
          if (check.id == failing)
            check.copyWith(
              status: DoctorStatus.fail,
              evidence: '$fakeNothingMeasured (played failure of $failing)',
              diagnostic: Diagnostic(
                code: 'DOCTOR_001',
                severity: Severity.blocking,
                title: 'Sandbox tool missing or too old',
                why:
                    '$fakeNothingMeasured: the played machine has no usable '
                    '$failing',
                fix: const FixAction.copyCommand(
                  command: 'sudo apt install bubblewrap',
                ),
              ),
            )
          else
            check,
      ]),
    );

/// Wie das History-Szenario einen Anfrage-Rumpf auf die Leitung legt
/// (`_SeededFlow._bodyForm`, HUM-116).
enum _SeededBody {
  /// Ungepacktes JSON, der Normalfall.
  json,

  /// JSON, mit `Content-Encoding: gzip` gepackt.
  gzip,

  /// Protobuf: Bytes, die kein Text sind.
  binary,
}

// --- Audit-Kette des Fakes (HUM-051) -----------------------------------------
//
// Zweihundert Records, immer dieselben. Die Hashes sind aus der Nummer
// gerechnet und nicht aus dem Inhalt; die Kette des Fakes beweist nichts und
// soll das auch nicht. Was sie nachbildet, ist die Form, die der Bildschirm
// liest: acht Felder je Zeile, nach Schlüsseln sortiert, laufende Nummern ohne
// Lücke.

/// Wie viele Records die Kette des Fakes hat (HUM-051 Schritt 1).
const int fakeAuditRecordCount = 200;

/// Der Zeitpunkt des ersten Records der gespielten Kette.
final DateTime fakeAuditEpoch = DateTime.utc(2026, 9, 11, 8);

/// Der Abstand zwischen zwei Records der gespielten Kette.
const Duration fakeAuditSpacing = Duration(seconds: 3);

/// Die zweite Sitzung der gespielten Kette, damit der Sitzungsfilter etwas zu
/// trennen hat.
const SessionId fakeAuditSecondSession = SessionId(
  '018f0001-0000-7000-8000-000000000002',
);

/// Der Zeitpunkt des Records [seq].
DateTime fakeAuditTimestamp(int seq) =>
    fakeAuditEpoch.add(fakeAuditSpacing * (seq - 1));

/// Der Zeitstempel des Records [seq] im Format des Logs: UTC, Mikrosekunden,
/// immer `Z` (`humanitl_audit::record::TS_FORMAT`).
String fakeAuditTs(int seq) {
  final DateTime at = fakeAuditTimestamp(seq);
  String two(int value) => value.toString().padLeft(2, '0');
  final String micros = (at.millisecond * 1000 + at.microsecond)
      .toString()
      .padLeft(6, '0');
  return '${at.year.toString().padLeft(4, '0')}-${two(at.month)}-'
      '${two(at.day)}T${two(at.hour)}:${two(at.minute)}:${two(at.second)}'
      '.${micros}Z';
}

/// Der gespielte Hash des Records [seq]: 64 Hex-Zeichen, aus der Nummer
/// gerechnet.
///
/// Ausdrücklich keine Prüfsumme über den Inhalt. Ein Fake, der echte Hashes
/// rechnete, behauptete eine Kette, die niemand geschrieben hat
/// (`backlog/CONVENTIONS.md` 4.7).
String fakeAuditHash(int seq) {
  final StringBuffer out = StringBuffer();
  int value = seq * 2654435761 + 0x9e3779b9;
  while (out.length < 64) {
    value = (value * 1103515245 + 12345) & 0x7fffffff;
    out.write(value.toRadixString(16).padLeft(8, '0'));
  }
  return out.toString().substring(0, 64);
}

/// Die Art des Records [seq] der gespielten Kette.
String fakeAuditKind(int seq) {
  if (seq == 1) {
    return 'session.started';
  }
  return switch (seq % 5) {
    0 => 'flow.received',
    1 => 'flow.decided',
    2 => 'rule.added',
    3 => 'config.changed',
    _ => 'audit.anchor',
  };
}

/// Die gespielte Kette, jüngster Record zuerst.
List<AuditRecordRow> fakeAuditChain({int count = fakeAuditRecordCount}) =>
    List<AuditRecordRow>.unmodifiable(<AuditRecordRow>[
      for (int seq = count; seq >= 1; seq--) fakeAuditRecord(seq),
    ]);

/// Der Record [seq] der gespielten Kette.
AuditRecordRow fakeAuditRecord(int seq) {
  final String kind = fakeAuditKind(seq);
  // Die erste Hälfte gehört der ersten Sitzung, die zweite der zweiten; ein
  // Anker gehört zu keiner.
  final String session = kind == 'audit.anchor'
      ? '-'
      : (seq * 2 <= fakeAuditRecordCount
            ? FakeDaemonClient.defaultSession.value
            : fakeAuditSecondSession.value);
  final Map<String, Object?> data = switch (kind) {
    'session.started' => <String, Object?>{
      'agent': 'opencode',
      'profile': 'default',
      'work_dir_hash': fakeAuditHash(seq),
      'work_mode': 'rw',
    },
    'flow.received' => <String, Object?>{
      'flow': '018f0003-0000-7000-8000-${seq.toString().padLeft(12, '0')}',
      'method': switch (seq % 3) {
        0 => 'GET',
        1 => 'POST',
        _ => 'PUT',
      },
      'scheme': 'https',
      'host': seq.isEven ? 'api.github.com' : 'registry.npmjs.org',
      'port': 443,
      'findings': 0,
    },
    'flow.decided' => <String, Object?>{
      'flow': '018f0003-0000-7000-8000-${seq.toString().padLeft(12, '0')}',
      'decision': seq % 7 == 0 ? 'block' : 'allow',
      'decided_by': seq % 7 == 0 ? 'rule' : 'user',
      'edited': false,
    },
    'rule.added' => <String, Object?>{
      'rule': '018f0004-0000-7000-8000-${seq.toString().padLeft(12, '0')}',
      'action': seq % 4 == 0 ? 'block' : 'allow',
      'match_host': '**.github.com',
      'expires': 'never',
      'origin': 'ui',
    },
    'config.changed' => <String, Object?>{
      'key': seq.isEven ? 'hold.timeout_secs' : 'llm.endpoint',
      'origin': 'global',
      'secret': !seq.isEven,
      if (seq.isEven) 'value': '300',
    },
    _ => <String, Object?>{'seq': seq, 'hash': fakeAuditHash(seq)},
  };
  final String dataJson = jsonEncode(data);
  return AuditRecordRow(
    seq: seq,
    ts: fakeAuditTs(seq),
    kind: kind,
    session: session,
    dataJson: dataJson,
    line: fakeAuditLine(
      seq: seq,
      ts: fakeAuditTs(seq),
      kind: kind,
      session: session,
      dataJson: dataJson,
    ),
  );
}

/// Die kanonische Zeile eines Records: acht Felder, nach Schlüsseln sortiert
/// (`data`, `hash`, `kind`, `mac`, `prev`, `seq`, `session`, `ts`).
String fakeAuditLine({
  required int seq,
  required String ts,
  required String kind,
  required String session,
  required String dataJson,
}) => jsonEncode(<String, Object?>{
  'data': jsonDecode(dataJson),
  'hash': fakeAuditHash(seq),
  'kind': kind,
  'mac': fakeAuditHash(seq + 1000000),
  'prev': seq == 1
      ? '0000000000000000000000000000000000000000000000000000000000000000'
      : fakeAuditHash(seq - 1),
  'seq': seq,
  'session': session,
  'ts': ts,
});

/// Der Befund einer gebrochenen Kette, so wie ihn der Daemon baut
/// (`humanitl_audit::VerifyReport::diagnostic`).
///
/// Der `why` trägt den Satz des Daemons: Pfad, Grund, Nummer und wie viele
/// Records davor halten. Der Vorschlag legt die Datei beiseite, statt sie zu
/// löschen — sie ist der Beleg.
Diagnostic fakeAuditBrokenDiagnostic({
  required int firstBadSeq,
  required AuditBreakReason reason,
  required int held,
}) {
  const String path = '/home/nik/.local/share/humanitl/audit/audit.jsonl';
  final String detail = switch (reason) {
    AuditBreakReason.seqGap => 'seq_gap at seq $firstBadSeq',
    AuditBreakReason.prevMismatch => 'prev_mismatch at seq $firstBadSeq',
    AuditBreakReason.hashMismatch => 'hash_mismatch at seq $firstBadSeq',
    AuditBreakReason.macMismatch => 'mac_mismatch at seq $firstBadSeq',
    AuditBreakReason.nonCanonicalLine =>
      'non_canonical_line at seq $firstBadSeq',
    AuditBreakReason.anchorMismatch =>
      'the anchor at seq $firstBadSeq names another hash',
    AuditBreakReason.truncatedBelowAnchor =>
      'the log ends at seq $firstBadSeq, below the anchor at seq $firstBadSeq',
    AuditBreakReason.unknown => 'the chain does not hold at seq $firstBadSeq',
  };
  return Diagnostic(
    code: DiagnosticCodes.auditChainBroken,
    severity: Severity.error,
    title: 'Tamper-evident log broken',
    why: '$path: $detail; $held records before it hold',
    // Der Aufruf von `date` gehört der Shell, nicht Dart: Der Backslash hält
    // ihn aus der Interpolation heraus, der Pfad geht durch sie hindurch.
    fix: FixAction.copyCommand(
      command: 'mv $path $path.broken-\$(date -u +%Y%m%dT%H%M%SZ)',
    ),
  );
}

/// Ein Export, den der Fake angenommen hat.
class FakeAuditExport {
  /// Legt den Vermerk eines Export-Aufrufs an.
  const FakeAuditExport({
    required this.format,
    required this.outPath,
    this.from,
    this.to,
  });

  /// Welches der beiden Dokumente verlangt war.
  final AuditExportFormat format;

  /// Wohin der Daemon schreiben sollte.
  final String outPath;

  /// Die untere Zeitgrenze, oder null.
  final DateTime? from;

  /// Die obere Zeitgrenze, oder null.
  final DateTime? to;
}

/// Which key a `ProbeLlm` of the fake carried (HUM-140); never the key.
enum ProbeKeyUse {
  /// No key.
  none,

  /// A key typed into the form, sent once.
  typed,

  /// The stored key, by `use_stored_key`.
  stored,
}

/// Ein `ApplyChanges`, wie der Fake es angenommen hat (HUM-351).
class FakeApplyCall {
  /// Legt den Vermerk an.
  const FakeApplyCall({
    required this.sandboxId,
    required this.ids,
    required this.overwriteIds,
  });

  /// `ApplyChanges.sandbox_id`.
  final String sandboxId;

  /// `ApplyChanges.ids`, in der geschickten Reihenfolge.
  final List<String> ids;

  /// `ApplyChanges.overwrite_ids`.
  final List<String> overwriteIds;
}

/// Die Sandbox des Szenarios `disposable` (HUM-351).
const String fakeDisposableSandbox = '018f0002-0000-7000-8000-0000000000d1';

/// Die Aenderungen des Szenarios `disposable`: eine geaenderte Textdatei,
/// eine neue, eine geloeschte, ein Symlink aus dem Projekt hinaus, ein
/// Konflikt, eine Datei, deren setuid-Bit nicht mitgeht, und ein neues Bild
/// ohne Text-Diff.
///
/// Die Saetze in `conflict` und `refused` stehen so da, wie der Daemon sie
/// schreibt; der Fake erfindet keine eigenen Gruende (CONVENTIONS 4.7). Die
/// Kennungen sind 16 Hex-Zeichen wie der Pfad-Hash des Daemons, aber hier
/// fest gewaehlt, damit Tests und Goldens sie nennen koennen.
DisposableChanges fakeDisposableChanges() => const DisposableChanges(
  sandboxId: fakeDisposableSandbox,
  workDir: FakeDaemonClient.defaultWorkDir,
  changes: <DisposableChange>[
    DisposableChange(
      id: '6071829304a5b6c7',
      path: 'assets/logo.png',
      kind: DisposableChangeKind.added,
      entry: 'file',
      size: 18432,
      mode: 420,
      binary: true,
      sha256:
          'a29180f7e6d5c4b3a29180f7e6d5c9f2c1e4b7a6d5c3b4b3a29180f7e6d5c4b3',
    ),
    DisposableChange(
      id: '0a1b2c3d4e5f6071',
      path: 'README.md',
      kind: DisposableChangeKind.modified,
      entry: 'file',
      size: 1184,
      mode: 420,
      sha256:
          '9f2c1e4b7a6d5c3b2a1908f7e6d5c4b3a29180f7e6d5c4b3a29180f7e6d5c4b3',
      diff:
          '--- a/README.md\n'
          '+++ b/README.md\n'
          '@@ -1,5 +1,6 @@\n'
          ' # acme\n'
          ' \n'
          '-Build with make.\n'
          '+Build with make, then run the tests:\n'
          '+\n'
          '+    make test\n'
          ' \n'
          ' Licensed under MIT.\n',
    ),
    DisposableChange(
      id: '1b2c3d4e5f607182',
      path: 'docs/old-notes.txt',
      kind: DisposableChangeKind.removed,
      entry: 'file',
    ),
    DisposableChange(
      id: '2c3d4e5f60718293',
      path: 'link-to-home',
      kind: DisposableChangeKind.symlink,
      entry: 'symlink',
      symlinkTarget: '../../.ssh',
      refused:
          'the symbolic link points outside the project folder '
          '(../../.ssh)',
    ),
    DisposableChange(
      id: '3d4e5f60718293a4',
      path: 'scripts/run.sh',
      kind: DisposableChangeKind.mode,
      entry: 'file',
      size: 212,
      mode: 493,
      strippedBits: 2048,
      sha256:
          '4b3a29180f7e6d5c4b3a29180f7e6d5c4b3a29180f7e6d5c9f2c1e4b7a6d5c3b',
    ),
    DisposableChange(
      id: '4e5f60718293a4b5',
      path: 'src/main.rs',
      kind: DisposableChangeKind.modified,
      entry: 'file',
      size: 96,
      mode: 420,
      sha256:
          'c4b3a29180f7e6d5c9f2c1e4b7a6d5c3b4b3a29180f7e6d5c4b3a29180f7e6d5',
      conflict:
          'the file in the project changed since the start (size 88 -> 91, '
          'mtime 2026-10-30 14:02:11)',
      diff:
          '--- a/src/main.rs\n'
          '+++ b/src/main.rs\n'
          '@@ -1,3 +1,3 @@\n'
          ' fn main() {\n'
          '-    println!("hello");\n'
          '+    println!("hello, world");\n'
          ' }\n',
    ),
    DisposableChange(
      id: '5f60718293a4b5c6',
      path: 'src/util.rs',
      kind: DisposableChangeKind.added,
      entry: 'file',
      size: 64,
      mode: 420,
      sha256:
          'e6d5c4b3a29180f7e6d5c9f2c1e4b7a6d5c3b4b3a29180f7e6d5c4b3a29180f7',
      diff:
          '--- /dev/null\n'
          '+++ b/src/util.rs\n'
          '@@ -0,0 +1,3 @@\n'
          '+pub fn twice(x: u32) -> u32 {\n'
          '+    x * 2\n'
          '+}\n',
    ),
  ],
);

// --- Updates (HUM-382) ----------------------------------------------------
//
// Ein Mixin am Ende der Datei, damit dieser Abschnitt die Klasse oben nur in
// ihrer Kopfzeile berührt. Der Fake prüft nichts: Ob es ein Update gibt und
// ob es sich installieren lässt, sagt der Test, wie sonst der Daemon.

/// The scriptable update half of [FakeDaemonClient].
mixin FakeUpdates {
  /// What `Update(check)` answers. The fake daemon is no build, so by default
  /// nothing is available.
  UpdateStatus updateStatus = const UpdateStatus(currentVersion: '0.0.0');

  /// When set, `Update(check)` throws it instead of answering.
  Diagnostic? updateCheckFailure;

  /// The `force` flag of every `Update(check)`, in call order.
  final List<bool> updateChecks = <bool>[];

  /// The `appimage` of every `Update(check)` and `Update(apply)`, in call
  /// order.
  final List<String> updateAppImages = <String>[];

  /// The version of every `Update(apply)`, in call order.
  final List<String> updateApplies = <String>[];

  /// What `Update(apply)` yields when [applyScript] is null: progress, then
  /// the installed app.
  List<UpdateEvent> applyEvents = const <UpdateEvent>[
    UpdateEventProgress(
      UpdateProgress(
        stage: UpdateStage.downloading,
        doneBytes: 512,
        totalBytes: 1024,
      ),
    ),
    UpdateEventProgress(UpdateProgress(stage: UpdateStage.verifying)),
    UpdateEventProgress(UpdateProgress(stage: UpdateStage.installing)),
    UpdateEventInstalled(
      version: '0.0.99',
      appPath: '/Applications/Humanitl.app',
    ),
  ];

  /// When set, `Update(apply)` ends with it after [applyEvents].
  Diagnostic? applyFailure;

  /// When set, `Update(apply)` returns this stream instead; a test drives
  /// the stages itself.
  Stream<UpdateEvent> Function(String version)? applyScript;

  /// `Update(check)`.
  Future<UpdateStatus> checkUpdate({
    bool force = false,
    String appimage = '',
  }) async {
    updateChecks.add(force);
    updateAppImages.add(appimage);
    if (updateCheckFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    return updateStatus;
  }

  /// `Update(apply)`.
  Stream<UpdateEvent> applyUpdate(String version, {String appimage = ''}) {
    updateApplies.add(version);
    updateAppImages.add(appimage);
    if (applyScript case final Stream<UpdateEvent> Function(String) script) {
      return script(version);
    }
    return _applyScripted();
  }

  Stream<UpdateEvent> _applyScripted() async* {
    for (final UpdateEvent event in applyEvents) {
      yield event;
    }
    if (applyFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
  }
}

// --- Pause des Abfangens (HUM-407) ----------------------------------------
//
// Ein Mixin am Ende der Datei, damit dieser Abschnitt die Klasse oben nur in
// ihrer Kopfzeile berührt. Wie der Daemon meldet der Fake jeden Wechsel im
// Ereignisstrom; was die Pause im Proxy bewirkt, spielt er nicht.

/// The scriptable intercept half of [FakeDaemonClient].
mixin FakeIntercept {
  /// What the fake daemon says about intercepting right now; an empty
  /// instance stands for this fake's own session.
  InterceptStatus _intercept = InterceptStatus.on;

  /// What the fake daemon says about intercepting right now.
  InterceptStatus get interceptStatus => _intercept.instance.isEmpty
      ? InterceptStatus(
          paused: _intercept.paused,
          pausedSince: _intercept.pausedSince,
          revision: _intercept.revision,
          instance: info.sessionId,
        )
      : _intercept;

  set interceptStatus(InterceptStatus status) => _intercept = status;

  /// Every `Intercept` operation, in call order.
  final List<InterceptOp> interceptCalls = <InterceptOp>[];

  /// When set, `Intercept` throws it instead of answering.
  Diagnostic? interceptFailure;

  /// `GetInfo` of a daemon that can pause intercepting.
  static final DaemonInfo interceptInfo = FakeDaemonClient.defaultInfo.copyWith(
    protoMinor: 31,
    capabilities: <String>[
      ...FakeDaemonClient.defaultInfo.capabilities,
      DaemonInfo.interceptPauseCapability,
    ],
  );

  /// Puts [event] on the fake's stream, like every other event.
  void _emit(FlowEvent event);

  /// What `GetInfo` answers; its session id names this fake daemon.
  DaemonInfo get info;

  /// Puts a change of the pause on the stream as if the daemon made it, with
  /// whatever revision and instance [status] carries; for tests that play a
  /// restarted daemon.
  void announceIntercept(InterceptStatus status) {
    interceptStatus = status;
    _emit(FlowEvent.interceptChanged(at: DateTime.now(), status: status));
  }

  /// `Intercept`.
  Future<InterceptStatus> intercept(InterceptOp op) async {
    interceptCalls.add(op);
    if (interceptFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    final int bumped = interceptStatus.revision + 1;
    final InterceptStatus next = switch (op) {
      InterceptOp.status => interceptStatus,
      InterceptOp.pause =>
        interceptStatus.paused
            ? interceptStatus
            : InterceptStatus(
                paused: true,
                pausedSince: DateTime.now(),
                revision: bumped,
                instance: info.sessionId,
              ),
      InterceptOp.resume =>
        interceptStatus.paused
            ? InterceptStatus(revision: bumped, instance: info.sessionId)
            : interceptStatus,
    };
    if (next != interceptStatus) {
      interceptStatus = next;
      _emit(FlowEvent.interceptChanged(at: DateTime.now(), status: next));
    }
    return interceptStatus;
  }
}

/// The fake's half of `SandboxBackends` (HUM-432, HUM-440).
///
/// Plays a Linux system where everything is installed, as the real daemon
/// sees it since HUM-449: the backend of the system chosen and available,
/// Podman admitted and available with the runtime `crun`, and the VM backend
/// of the kernel level ([kernelBackendName]) admitted and available as well,
/// as in the daemon's own fake.
mixin FakeSandboxBackends {
  /// The backend each start asked for in `Start.cli_overrides`, oldest
  /// first; null for a start without the entry (HUM-440).
  final List<String?> startBackends = <String?>[];

  /// `Plan.backend` of each `Sandbox(Plan)`, oldest first; null for a plan
  /// without it (HUM-440).
  final List<String?> planBackends = <String?>[];

  /// The findings a `Sandbox(Plan)` with this `Plan.backend` answers with
  /// before its snapshot, as the daemon's preflight and choice would
  /// (HUM-440). Empty by default: the fake's system has every backend.
  final Map<String?, List<Diagnostic>> planBackendFindings =
      <String?, List<Diagnostic>>{};

  /// `Plan.backend` of each `SandboxBackends`, oldest first (HUM-440).
  final List<String?> sandboxBackendsAsked = <String?>[];

  /// The entry a start with [asked] runs on: the named one, or for null and
  /// `auto` the one the configuration selects. Null when the list has none.
  SandboxBackendInfo? startedBackend(String? asked) {
    for (final SandboxBackendInfo entry in sandboxBackendList.backends) {
      final bool wanted = asked == null || asked == FormKeys.sandboxBackendAuto
          ? entry.selected
          : entry.name == asked;
      if (wanted) {
        return entry;
      }
    }
    return null;
  }

  /// Calls of `SandboxBackends`, for tests.
  int sandboxBackendsCalls = 0;

  /// Thrown as a [DaemonException] by `SandboxBackends` when set.
  Diagnostic? sandboxBackendsFailure;

  /// What `SandboxBackends` answers.
  SandboxBackendList sandboxBackendList = defaultSandboxBackends;

  /// The list the fake answers with unless a test sets another.
  static const SandboxBackendList defaultSandboxBackends = SandboxBackendList(
    minIsolation: IsolationLevel.policy,
    autoBackend: DoctorCheckId.sandboxTool,
    backends: <SandboxBackendInfo>[
      SandboxBackendInfo(
        // The backend of the system has the name of its doctor line.
        name: DoctorCheckId.sandboxTool,
        isolation: IsolationLevel.namespaces,
        available: true,
        selected: true,
      ),
      SandboxBackendInfo(
        name: 'podman',
        isolation: IsolationLevel.namespaces,
        available: true,
        runtimes: <SandboxRuntimeInfo>[
          SandboxRuntimeInfo(
            name: 'crun',
            isolation: IsolationLevel.namespaces,
            available: true,
            selected: true,
          ),
        ],
      ),
      SandboxBackendInfo(
        name: kernelBackendName,
        isolation: IsolationLevel.kernel,
        available: true,
      ),
    ],
  );

  /// The name `sandbox.backend` writes for the VM backend of the kernel
  /// level, as the daemon lists it (HUM-447). Tests take it from here so that
  /// the adapter's name stands in one place of the app (HUM-145).
  static const String kernelBackendName = 'qemu';

  /// The VM backend of the kernel level on a host where a prerequisite is
  /// missing: admitted, not available, with the daemon's finding (HUM-447).
  static const SandboxBackendInfo kernelBackendUnavailable = SandboxBackendInfo(
    name: kernelBackendName,
    isolation: IsolationLevel.kernel,
    diagnostics: <Diagnostic>[kernelPrerequisiteMissing],
  );

  /// The daemon's `SANDBOX_048` for a backend it does not admit, for tests
  /// that play one. Since HUM-449 the real daemon admits every backend it
  /// lists; the code stays for a level that is added before its admission.
  static const Diagnostic notAdmitted = Diagnostic(
    code: DiagnosticCodes.backendNotAdmitted,
    severity: Severity.blocking,
    why:
        'sandbox.backend = "container" is not admitted yet: a backend becomes '
        'selectable only after its mount check and the escape suite against it '
        'are green in CI.',
    fix: FixAction.changeSetting(key: 'sandbox.backend', value: 'auto'),
  );

  /// The daemon's `SANDBOX_045` for the kernel level on a host where this
  /// user may not use `/dev/kvm`, worded as the daemon's prerequisite check
  /// words it, without its closing hint (HUM-447); for tests and goldens
  /// that play a kernel level that cannot start.
  static const Diagnostic kernelPrerequisiteMissing = Diagnostic(
    code: 'SANDBOX_045',
    severity: Severity.blocking,
    why:
        'the isolation level "Own kernel" needs /dev/kvm readable and writable '
        'for this user, and it is not (Permission denied (os error 13)); after '
        'joining the group kvm, log in again; nothing starts, and no other '
        'backend takes over',
    fix: FixAction.copyCommand(command: 'sudo usermod -aG kvm "\$USER"'),
  );

  /// `SandboxBackends`. The plan changes nothing here: the fake has no
  /// project profiles, and [sandboxBackendList] is what a test plays.
  Future<SandboxBackendList> sandboxBackends({String? backend}) async {
    sandboxBackendsCalls += 1;
    sandboxBackendsAsked.add(backend);
    if (sandboxBackendsFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    return sandboxBackendList;
  }
}

/// The fake's half of `Sandbox(ImagePull)` (HUM-439).
///
/// Pulls nothing: a reference pinned by digest comes back as pulled with that
/// digest and an id that says `fake` (CONVENTIONS 4.7), anything else is the
/// daemon's `CONFIG_003`. The same answers as the Rust fake.
///
/// A pull answers at once, so a cancel finds nothing running and answers
/// "not cancelled", as the Rust fake does (HUM-457). With [imagePullHold]
/// set, a pull waits for it, and a cancel with its id ends it with
/// `SANDBOX_043` and answers "cancelled": the way a test sees the pulling
/// stage and its cancel. [imagePullCancelMisses] lets the first cancels miss,
/// as when a cancel overtakes the registration of its pull.
mixin FakeImagePull {
  /// The references `Sandbox(ImagePull)` was asked for, in order, for tests.
  final List<String> imagePulls = <String>[];

  /// Thrown as a [DaemonException] by `Sandbox(ImagePull)` when set.
  Diagnostic? imagePullFailure;

  /// When set, every pull waits for it before it answers (HUM-457).
  Completer<void>? imagePullHold;

  /// The `pull_id` of every `Sandbox(ImagePull)`, in order, for tests.
  final List<String> imagePullIds = <String>[];

  /// The backend of the session every `Sandbox(ImagePull)` carried in its
  /// plan, in order, for tests (HUM-500); null for none.
  final List<String?> imagePullBackends = <String?>[];

  /// The ids `Sandbox(CancelImagePull)` was asked for, in order, for tests.
  final List<String> imagePullCancels = <String>[];

  /// How many cancels answer "not running" before one finds its pull.
  int imagePullCancelMisses = 0;

  /// What a cancel that finds its pull reports as still running.
  int imagePullCancelStillRunning = 0;

  /// Thrown by a cancel that found its pull, after ending it: the daemon's
  /// warning that the pull had not ended in time leaves the outcome open.
  Diagnostic? imagePullCancelFailure;

  /// When set, a cancel fails with it before it reaches the pull, which
  /// goes on: a call lost on its way to the daemon (HUM-457).
  Diagnostic? imagePullCancelLost;

  /// The pulls waiting on [imagePullHold], by their id.
  final Map<String, Completer<void>> _heldPulls = <String, Completer<void>>{};

  /// `Sandbox(ImagePull)`.
  Future<PulledImage> pullImage({
    String reference = '',
    String pullId = '',
    String? backend,
  }) async {
    imagePulls.add(reference);
    imagePullIds.add(pullId);
    imagePullBackends.add(backend);
    if (pullId.isNotEmpty) {
      _checkPullId(pullId);
    }
    if (imagePullHold case final Completer<void> hold) {
      final Completer<void> cancelled = Completer<void>();
      if (pullId.isNotEmpty) {
        _heldPulls[pullId] = cancelled;
      }
      try {
        await Future.any(<Future<void>>[hold.future, cancelled.future]);
      } finally {
        _heldPulls.remove(pullId);
      }
      if (cancelled.isCompleted) {
        throw DaemonException(
          Diagnostic(
            code: 'SANDBOX_043',
            severity: Severity.error,
            why:
                'the pull of $reference was cancelled on request and the '
                'container engine was ended; nothing was started, and the '
                'image is not there yet',
          ),
        );
      }
    }
    if (imagePullFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    final RegExpMatch? pinned = RegExp(r'^[^@\s]+@sha256:([0-9a-f]{64})$')
        .firstMatch(reference);
    if (pinned == null) {
      throw DaemonException(
        Diagnostic(
          code: 'CONFIG_003',
          severity: Severity.error,
          why:
              '"$reference" is not pinned by digest; the fake daemon pulls '
              'nothing, and an image is only ever named as NAME@sha256: and '
              '64 hex digits',
        ),
      );
    }
    return PulledImage(
      reference: reference,
      digest: 'sha256:${pinned.group(1)}',
      imageId: 'fake-image',
    );
  }

  /// `Sandbox(CancelImagePull)` (HUM-457).
  Future<ImagePullCancelAnswer> cancelImagePull(String pullId) async {
    imagePullCancels.add(pullId);
    _checkPullId(pullId);
    if (imagePullCancelMisses > 0) {
      imagePullCancelMisses -= 1;
      return ImagePullCancelAnswer.notRunning;
    }
    if (imagePullCancelLost case final Diagnostic lost) {
      throw DaemonException(lost);
    }
    final Completer<void>? held = _heldPulls.remove(pullId);
    if (held == null) {
      return ImagePullCancelAnswer.notRunning;
    }
    held.complete();
    if (imagePullCancelFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    return ImagePullCancelAnswer(
      cancelled: true,
      stillRunning: imagePullCancelStillRunning,
    );
  }

  /// The daemon's `IPC_005` for an id that is not a UUID.
  static void _checkPullId(String pullId) {
    final bool uuid = RegExp(
      r'^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-'
      r'[0-9a-fA-F]{12}$',
    ).hasMatch(pullId);
    if (!uuid) {
      throw DaemonException(
        Diagnostic(
          code: 'IPC_005',
          severity: Severity.error,
          why: '"$pullId" is not the id of an image pull',
        ),
      );
    }
  }
}

// ---------------------------------------------------------------------------
// Egress (HUM-511)
// ---------------------------------------------------------------------------
// Ein Mixin am Ende der Datei, damit dieser Abschnitt die Klasse oben nur in
// ihrer Kopfzeile berührt. Wie der Rust-Fake geht der Fake direkt hinaus und
// hat keinen Schlüsselbund; ein Test spielt mit [egressStatus], was er will.

/// The scriptable `Egress` half of [FakeDaemonClient].
mixin FakeEgress {
  /// What `Egress(status)` answers. A test sets it to play a configured
  /// proxy.
  EgressStatus egressStatus = EgressStatus.none;

  /// What `Egress(check)` answers when set; without, the check answers like
  /// a daemon without `egress.proxy`, with `PROXY_017` first.
  EgressStatus? egressCheckResult;

  /// Thrown as a [DaemonException] by `Egress` when set.
  Diagnostic? egressFailure;

  /// Every operation asked for, in order, for tests.
  final List<EgressOp> egressCalls = <EgressOp>[];

  /// `Egress`. The credentials go nowhere: the fake only notes that some
  /// were set, and never keeps them.
  Future<EgressStatus> egress(EgressOp op, {String credentials = ''}) async {
    egressCalls.add(op);
    if (egressFailure case final Diagnostic failure) {
      throw DaemonException(failure);
    }
    switch (op) {
      case EgressOp.status:
        return egressStatus;
      case EgressOp.check:
        return egressCheckResult ??
            EgressStatus(
              configured: egressStatus.configured,
              active: egressStatus.active,
              proxyCa: egressStatus.proxyCa,
              authSet: egressStatus.authSet,
              authRef: egressStatus.authRef,
              checkTarget: 'example.com:443',
              diagnostics: const <Diagnostic>[
                Diagnostic(
                  code: 'PROXY_017',
                  severity: Severity.error,
                  why:
                      'egress.proxy is empty, so there is no decision proxy '
                      'to check; requests leave directly',
                ),
              ],
            );
      case EgressOp.setAuth:
        if (!credentials.contains(':') || credentials.startsWith(':')) {
          throw const DaemonException(
            Diagnostic(
              code: 'CONFIG_020',
              severity: Severity.error,
              why:
                  'the proxy credentials were not stored: they need the form '
                  'USER:PASSWORD',
            ),
          );
        }
        return egressStatus = _withAuth(
          set: true,
          ref: 'secret-service:humanitl/egress-proxy',
        );
      case EgressOp.removeAuth:
        return egressStatus = _withAuth(set: false, ref: '');
    }
  }

  EgressStatus _withAuth({required bool set, required String ref}) =>
      EgressStatus(
        configured: egressStatus.configured,
        active: egressStatus.active,
        proxyCa: egressStatus.proxyCa,
        authSet: set,
        authRef: ref,
      );
}

/// The confirmation of the notice on cloud inference (HUM-516).
///
/// Like the daemon: the confirmation is kept per agent and provider, and the
/// snapshot of a start with that combination says so afterwards. The app
/// keeps nothing of it.
mixin FakeCloudInference {
  /// The snapshot the fake answers with; the class holds it.
  SandboxStatus get sandbox;
  set sandbox(SandboxStatus value);

  /// Every confirmation the fake was asked to keep, as `agent provider`.
  final List<String> cloudAcknowledgements = <String>[];

  /// When set, the next confirmation fails with this finding.
  Diagnostic? cloudAcknowledgeFailure;

  /// `Sandbox(AcknowledgeCloudInference)` (HUM-516).
  Future<void> acknowledgeCloudInference(String agent, String provider) async {
    if (cloudAcknowledgeFailure case final Diagnostic failure) {
      cloudAcknowledgeFailure = null;
      throw DaemonException(failure);
    }
    cloudAcknowledgements.add('$agent $provider');
    final CloudInference? shown = sandbox.cloudInference;
    if (shown != null && shown.agent == agent && shown.provider == provider) {
      sandbox = sandbox.copyWith(cloudInference: shown.confirmed());
    }
  }

  /// `LLM_011`, wie der Daemon einen Start mit unbestätigter Cloud-Inferenz
  /// ablehnt (HUM-516); null, wenn nichts zu bestätigen ist.
  Diagnostic? _cloudRefusal() {
    final CloudInference? cloud = sandbox.cloudInference;
    if (cloud == null || !cloud.needsConfirmation) {
      return null;
    }
    return Diagnostic(
      code: 'LLM_011',
      severity: Severity.error,
      why:
          '${cloud.agent} would send its inference to ${cloud.provider}, '
          'outside this machine, and this combination of agent and provider '
          'was never confirmed; nothing started.',
      fix: const FixAction.copyCommand(command: 'humanitl run --yes'),
    );
  }
}

// ---------------------------------------------------------------------------
// Agents (HUM-521)
// ---------------------------------------------------------------------------
// Ein Mixin am Ende der Datei, damit dieser Abschnitt die Klasse oben nur in
// ihrer Kopfzeile berührt. Der Fake steht für den Daemon: Er rechnet
// `actions` so aus wie `daemon/crates/ipc/src/agents.rs`, und ein Test spielt
// mit [agentsStatus] und den Feldern daneben jeden Zustand.

/// The scriptable `Agents` half of [FakeDaemonClient].
mixin FakeAgents {
  /// What `Agents(status)` answers; every operation changes it as the daemon
  /// would. Claude Code with a recipe and nothing installed, Codex without
  /// one; each with the sign-in form its adapter declares (GitHub #198).
  AgentsStatus agentsStatus = AgentsStatus(
    agents: <AgentDepot>[
      fakeAgent(
        'claude',
        'Claude Code',
        depotSupported: true,
        capabilities: const AgentCapabilities(
          loginFlow: AgentLoginFlow.pastedCode,
          isolatedInstall: true,
          fullscreenTui: true,
          ownKey: true,
        ),
      ),
      fakeAgent(
        'codex',
        'Codex',
        capabilities: const AgentCapabilities(
          loginFlow: AgentLoginFlow.deviceCode,
          fullscreenTui: true,
          ownKey: true,
        ),
      ),
    ],
  );

  /// Every operation asked for, in order, for tests.
  final List<AgentsOp> agentsCalls = <AgentsOp>[];

  /// Whether the fake daemon could start a session now; without, it
  /// offers no run, as the daemon under a running session (HUM-521).
  bool agentsStartable = true;

  /// How many refreshes of the state fail with [agentsStatusFailure]
  /// before it answers again.
  int agentsStatusFailures = 0;

  /// What a failing refresh throws.
  Diagnostic agentsStatusFailure = const Diagnostic(
    code: 'DAEMON_001',
    severity: Severity.error,
    why: 'the daemon does not answer',
  );

  /// The configuration the class holds; `agents.<id>.credential_writeback`
  /// lands there.
  ConfigValues get configValues;
  set configValues(ConfigValues value);

  /// `SetConfig` of `agents.<id>.source` and
  /// `agents.<id>.credential_writeback` (and `agents.<id>.inference`,
  /// GitHub #112) for a known agent, as the daemon takes them
  /// (`is_form_key`); false for every other key.
  bool writeAgentSetting(String key, String value) {
    final List<String> path = key.split('.');
    if (path.length != 3 ||
        path.first != 'agents' ||
        agentsStatus.of(path[1]) == null ||
        (path[2] != 'credential_writeback' &&
            path[2] != 'source' &&
            path[2] != 'inference')) {
      return false;
    }
    // `agents.<id>.inference` (GitHub #112): `model-server` oder `own`, wie
    // der Daemon ihn annimmt; was er sonst ablehnt, lehnt auch der Fake ab.
    if (path[2] == 'inference' && value != 'model-server' && value != 'own') {
      throw DaemonException(
        Diagnostic(
          code: 'CONFIG_003',
          severity: Severity.error,
          why: '$key takes model-server or own, and $value is neither',
        ),
      );
    }
    final Object parsed = path[2] == 'source' || path[2] == 'inference'
        ? value
        : switch (value) {
            'true' => true,
            'false' => false,
            _ => throw DaemonException(
              Diagnostic(
                code: 'CONFIG_003',
                severity: Severity.error,
                why: '$key takes true or false, and $value is none',
              ),
            ),
          };
    final Map<String, Object?> values = Map<String, Object?>.of(
      configValues.values,
    );
    final Map<String, Object?> agents = switch (values['agents']) {
      final Map<String, Object?> existing => Map<String, Object?>.of(existing),
      _ => <String, Object?>{},
    };
    final Map<String, Object?> agent = switch (agents[path[1]]) {
      final Map<String, Object?> existing => Map<String, Object?>.of(existing),
      _ => <String, Object?>{},
    };
    agent[path[2]] = parsed;
    agents[path[1]] = agent;
    // Der Status sagt den wirksamen Wert, wie der Daemon (HUM-521).
    if (parsed case final bool on) {
      final AgentDepot entry = agentsStatus.of(path[1])!;
      _put(_copy(entry, credentialWriteback: on));
    }
    values['agents'] = agents;
    configValues = ConfigValues(
      values: values,
      origins: <String, String>{...configValues.origins, key: 'global'},
      configPath: configValues.configPath,
    );
    return true;
  }

  /// Thrown as a [DaemonException] by the next operation of that kind.
  final Map<AgentsOpKind, Diagnostic> agentsRefusals =
      <AgentsOpKind, Diagnostic>{};

  /// The agents whose adapter declares a login run.
  Set<String> agentsWithLogin = <String>{};

  /// The URLs a login run prints in the fake.
  List<AgentLoginUrl> agentsLoginUrls = const <AgentLoginUrl>[];

  /// Whether a login run in the fake offers the callback field.
  bool agentsCallbackPaste = false;

  /// What a finished configuration run changed.
  List<AgentConfigChange> agentsConfigChanges = const <AgentConfigChange>[];

  /// The files `config_show` names.
  List<AgentConfigChange> agentsConfigFiles = const <AgentConfigChange>[];

  /// The callback URLs delivered, for tests.
  final List<String> agentsCallbacks = <String>[];

  /// The encryption of the credential files (HUM-523) every answer
  /// carries; null plays a daemon before contract 1.56. Without
  /// [CredentialEncryption.keyring] switching on is refused with
  /// `AGENT_020`, as the daemon does.
  CredentialEncryption? agentsEncryption = const CredentialEncryption(
    keyring: true,
  );

  /// An entry as the daemon builds it for an agent without a depot, with
  /// its actions.
  static AgentDepot fakeAgent(
    String agent,
    String displayName, {
    bool depotSupported = false,
    String source = AgentSource.host,
    String lockedBy = '',
    String version = '',
    List<String> versions = const <String>[],
    bool loggedIn = false,
    String lastWriteback = '',
    int sizeBytes = 0,
    bool loginDeclared = false,
    List<Diagnostic> diagnostics = const <Diagnostic>[],
    AgentMaintenance? maintenance,
    AgentCapabilities? capabilities,
    AgentKeyOrigin keyOrigin = AgentKeyOrigin.none,
    String keyRef = '',
    AgentInstallAnchor installAnchor = AgentInstallAnchor.unknown,
    AgentVersionCheck? versionCheck,
    AgentAutoUpdate? autoUpdate,
    AgentSignIn? signIn,
  }) => withActions(
    AgentDepot(
      agent: agent,
      displayName: displayName,
      source: source,
      origin: lockedBy.isNotEmpty
          ? 'policy'
          : (source == AgentSource.host ? 'default' : 'agents.<id>.source'),
      lockedBy: lockedBy,
      depotSupported: depotSupported,
      version: version,
      signature: version.isEmpty ? '' : 'verified',
      versions: versions.isEmpty && version.isNotEmpty
          ? <String>[version]
          : versions,
      loggedIn: loggedIn,
      lastWriteback: lastWriteback,
      sizeBytes: sizeBytes,
      diagnostics: diagnostics,
      maintenance: maintenance,
      capabilities: capabilities,
      keyOrigin: keyOrigin,
      keyRef: keyRef,
      installAnchor: installAnchor,
      installPath: installAnchor == AgentInstallAnchor.unknown
          ? ''
          : 'verified',
      versionCheck: versionCheck,
      autoUpdate: autoUpdate,
      signIn: signIn,
    ),
    loginDeclared: loginDeclared,
  );

  /// [entry] with the actions the daemon derives (HUM-521): from recipe,
  /// depot, lock and a running run.
  static AgentDepot withActions(
    AgentDepot entry, {
    bool loginDeclared = false,
  }) {
    final bool installed = entry.version.isNotEmpty;
    final bool running = entry.maintenance?.running ?? false;
    final bool exists = installed || entry.sizeBytes > 0;
    return _copy(
      entry,
      actions: AgentActions(
        install: entry.depotSupported && !installed && !running,
        update: entry.depotSupported && installed && !running,
        login: installed && loginDeclared && !running,
        config: installed && entry.depotSupported && !running,
        configShow: installed,
        remove: exists && !entry.inUse && !running,
        sourceHost: entry.lockedBy.isEmpty,
        // `set_source depot` nimmt der Daemon immer an (HUM-521).
        sourceDepot: true,
      ),
    );
  }

  /// Ends the running run of [agent] the way the daemon would: an install
  /// or update with [version] taken over, a login stored, a configuration
  /// waiting for the confirmation; [failure] fails it instead.
  void finishAgentRun(
    String agent, {
    String version = '2.1.0',
    Diagnostic? failure,
  }) {
    final AgentDepot? entry = agentsStatus.of(agent);
    final AgentMaintenance? run = entry?.maintenance;
    if (entry == null || run == null) {
      return;
    }
    AgentDepot next = entry;
    String state = failure == null ? AgentRunState.done : AgentRunState.failed;
    List<AgentConfigChange> changes = const <AgentConfigChange>[];
    if (failure == null) {
      switch (run.task) {
        case AgentRunTask.install:
        case AgentRunTask.update:
          next = _copy(
            entry,
            version: version,
            signature: 'verified',
            versions: <String>[
              version,
              ...entry.versions.where((String held) => held != version),
            ],
            sizeBytes: entry.sizeBytes + 180 * 1024 * 1024,
          );
        case AgentRunTask.login:
          next = _copy(entry, loggedIn: true);
        case AgentRunTask.config:
          state = AgentRunState.confirm;
          changes = agentsConfigChanges;
      }
    }
    _put(
      _copy(
        next,
        maintenance: AgentMaintenance(
          sandboxId: run.sandboxId,
          task: run.task,
          state: state,
          version: failure == null ? version : '',
          previous: entry.version,
          diagnostics: failure == null
              ? const <Diagnostic>[]
              : <Diagnostic>[failure],
          configChanges: changes,
        ),
      ),
    );
  }

  /// `Agents`.
  Future<AgentsStatus> agents(AgentsOp op) async {
    agentsCalls.add(op);
    if (agentsRefusals.remove(op.kind) case final Diagnostic refusal) {
      throw DaemonException(refusal);
    }
    if (op.kind == AgentsOpKind.status) {
      if (agentsStatusFailures > 0) {
        agentsStatusFailures--;
        throw DaemonException(agentsStatusFailure);
      }
      return _answer();
    }
    if (op.kind == AgentsOpKind.setEncryption) {
      _setEncryption(on: op.enabled);
      return _answer();
    }
    final AgentDepot? entry = agentsStatus.of(op.agent);
    if (entry == null) {
      throw DaemonException(
        Diagnostic(
          code: 'CONFIG_003',
          severity: Severity.error,
          why: '"${op.agent}" is no agent of the depot',
        ),
      );
    }
    switch (op.kind) {
      case AgentsOpKind.status:
      case AgentsOpKind.setEncryption:
        break;
      case AgentsOpKind.cancel:
        // GitHub #236: a running run ends as `cancelled`; without one
        // nothing changes, and no finding comes.
        final AgentMaintenance? run = entry.maintenance;
        if (run != null && run.running) {
          _put(
            _copy(
              entry,
              maintenance: AgentMaintenance(
                sandboxId: run.sandboxId,
                task: run.task,
                state: AgentRunState.cancelled,
              ),
            ),
          );
        }
      case AgentsOpKind.setSource:
        if (op.value == AgentSource.host && entry.locked) {
          throw DaemonException(
            Diagnostic(
              code: 'AGENT_010',
              severity: Severity.error,
              why:
                  'the source of ${entry.displayName} is locked to the '
                  'depot by ${entry.lockedBy}',
            ),
          );
        }
        _put(_copy(entry, source: op.value, origin: 'agents.<id>.source'));
      case AgentsOpKind.remove:
        _put(
          AgentDepot(
            agent: entry.agent,
            displayName: entry.displayName,
            source: entry.source,
            origin: entry.origin,
            lockedBy: entry.lockedBy,
            depotSupported: entry.depotSupported,
            capabilities: entry.capabilities,
            keyOrigin: entry.keyOrigin,
            keyRef: entry.keyRef,
            installAnchor: entry.installAnchor,
            installPath: entry.installPath,
            versionCheck: entry.versionCheck,
          ),
        );
      case AgentsOpKind.install:
      case AgentsOpKind.update:
        if (op.kind == AgentsOpKind.update &&
            op.value.isNotEmpty &&
            entry.versions.contains(op.value)) {
          // Eine Version, die das Depot hält: umschalten ohne Lauf.
          _put(
            _copy(
              entry,
              version: op.value,
              maintenance: AgentMaintenance(
                task: AgentRunTask.update,
                state: AgentRunState.done,
                version: op.value,
                previous: entry.version,
              ),
            ),
          );
        } else {
          _start(entry, op.kind.name);
        }
      case AgentsOpKind.login:
        _start(
          entry,
          AgentRunTask.login,
          urls: agentsLoginUrls,
          callbackPaste: agentsCallbackPaste,
        );
      case AgentsOpKind.config:
        _start(entry, AgentRunTask.config);
      case AgentsOpKind.configAccept:
      case AgentsOpKind.configDiscard:
        final AgentMaintenance? run = entry.maintenance;
        if (run == null || run.state != AgentRunState.confirm) {
          throw const DaemonException(
            Diagnostic(
              code: 'AGENT_019',
              severity: Severity.error,
              why: 'no configuration run waits for a confirmation',
            ),
          );
        }
        _put(
          _copy(
            entry,
            maintenance: AgentMaintenance(
              sandboxId: run.sandboxId,
              task: run.task,
              state: op.kind == AgentsOpKind.configAccept
                  ? AgentRunState.done
                  : AgentRunState.discarded,
            ),
          ),
        );
      case AgentsOpKind.configShow:
        return _answer(
          AgentsStatus(
            agents: <AgentDepot>[
              for (final AgentDepot each in agentsStatus.agents)
                each.agent == entry.agent
                    ? _copy(each, configFiles: agentsConfigFiles)
                    : each,
            ],
          ),
        );
      case AgentsOpKind.deliverCallback:
        if (!(entry.maintenance?.callbackPaste ?? false) ||
            !op.value.startsWith('http://localhost:')) {
          throw const DaemonException(
            Diagnostic(
              code: 'AGENT_014',
              severity: Severity.error,
              why: 'the pasted URL is not the callback of this login',
            ),
          );
        }
        agentsCallbacks.add(op.value);
    }
    return _answer();
  }

  /// [agentsStatus] as the daemon answers it: without a possible start no
  /// run is offered.
  AgentsStatus _answer([AgentsStatus? status]) => agentsStartable
      ? AgentsStatus(
          agents: (status ?? agentsStatus).agents,
          encryption: (status ?? agentsStatus).encryption ?? agentsEncryption,
        )
      : AgentsStatus(
          encryption: (status ?? agentsStatus).encryption ?? agentsEncryption,
          agents: <AgentDepot>[
            for (final AgentDepot entry in (status ?? agentsStatus).agents)
              _copy(
                entry,
                actions: AgentActions(
                  configShow: entry.actions.configShow,
                  remove: entry.actions.remove,
                  sourceHost: entry.actions.sourceHost,
                  sourceDepot: entry.actions.sourceDepot,
                ),
              ),
          ],
        );

  void _start(
    AgentDepot entry,
    String task, {
    List<AgentLoginUrl> urls = const <AgentLoginUrl>[],
    bool callbackPaste = false,
  }) {
    _put(
      _copy(
        entry,
        maintenance: AgentMaintenance(
          sandboxId: 'maint-${entry.agent}-$task',
          task: task,
          state: AgentRunState.running,
          loginUrls: urls,
          callbackPaste: callbackPaste,
        ),
      ),
    );
  }

  void _put(AgentDepot entry) {
    agentsStatus = AgentsStatus(
      agents: <AgentDepot>[
        for (final AgentDepot each in agentsStatus.agents)
          each.agent == entry.agent
              ? withActions(
                  entry,
                  loginDeclared: agentsWithLogin.contains(entry.agent),
                )
              : each,
      ],
    );
  }

  static AgentDepot _copy(
    AgentDepot entry, {
    String? source,
    String? origin,
    String? version,
    String? signature,
    List<String>? versions,
    bool? loggedIn,
    int? sizeBytes,
    AgentMaintenance? maintenance,
    List<AgentConfigChange>? configFiles,
    AgentActions? actions,
    bool? credentialWriteback,
    bool? credentialsEncrypted,
    AgentKeyOrigin? keyOrigin,
    String? keyRef,
  }) => AgentDepot(
    agent: entry.agent,
    displayName: entry.displayName,
    source: source ?? entry.source,
    origin: origin ?? entry.origin,
    lockedBy: entry.lockedBy,
    depotSupported: entry.depotSupported,
    version: version ?? entry.version,
    signature: signature ?? entry.signature,
    loggedIn: loggedIn ?? entry.loggedIn,
    lastWriteback: entry.lastWriteback,
    sizeBytes: sizeBytes ?? entry.sizeBytes,
    inUse: entry.inUse,
    diagnostics: entry.diagnostics,
    maintenance: maintenance ?? entry.maintenance,
    configFiles: configFiles ?? const <AgentConfigChange>[],
    versions: versions ?? entry.versions,
    actions: actions ?? entry.actions,
    credentialWriteback: credentialWriteback ?? entry.credentialWriteback,
    credentialsEncrypted: credentialsEncrypted ?? entry.credentialsEncrypted,
    capabilities: entry.capabilities,
    keyOrigin: keyOrigin ?? entry.keyOrigin,
    keyRef: keyRef ?? entry.keyRef,
    installAnchor: entry.installAnchor,
    installPath: entry.installPath,
    // GitHub #203: a version taken over is no longer newer, and a finished
    // or failed automatic update stays as the daemon shows it.
    versionCheck: switch (entry.versionCheck) {
      final AgentVersionCheck check
          when version != null && version == check.latest =>
        AgentVersionCheck(
          mode: check.mode,
          available: check.available,
          latest: check.latest,
          checkedAt: check.checkedAt,
        ),
      final AgentVersionCheck? check => check,
    },
    autoUpdate: entry.autoUpdate,
    signIn: entry.signIn,
  );

  /// `set_encryption` as the daemon does it (HUM-523): refused without a
  /// keyring, otherwise every stored login follows the switch.
  void _setEncryption({required bool on}) {
    final CredentialEncryption state =
        agentsEncryption ?? const CredentialEncryption();
    if (on && !state.keyring) {
      throw const DaemonException(
        Diagnostic(
          code: 'AGENT_020',
          severity: Severity.error,
          why:
              'the credential files of the depot cannot be encrypted or '
              'opened: the system keyring cannot be used (secret-tool is not '
              'installed); nothing was changed',
        ),
      );
    }
    agentsEncryption = CredentialEncryption(
      enabled: on,
      configured: on,
      keyring: state.keyring,
    );
    agentsStatus = AgentsStatus(
      encryption: agentsStatus.encryption == null ? null : agentsEncryption,
      agents: <AgentDepot>[
        for (final AgentDepot each in agentsStatus.agents)
          _copy(each, credentialsEncrypted: on && each.loggedIn),
      ],
    );
  }
}

// --- Projects (HUM-537) ----------------------------------------------------
//
// Das Register spielt der Fake als Liste, die ein Test setzt; der Plan einer
// Auswahl nennt je gewaehltem Projekt seine aufgezeichneten Fluesse und
// seinen Registereintrag, mit der festen Zeile des Daemons. `cleanup` loescht
// wie der Daemon nur bei gleichem Digest und antwortet sonst `SANDBOX_054`.

/// `Projects` without a daemon (HUM-537).
mixin FakeProjects {
  /// What `Projects(list)` answers, in this order: the daemon sorts, the app
  /// does not.
  List<ProjectEntry> projects = <ProjectEntry>[
    ProjectEntry(
      projectId: '7d0f3c1e-0000-4000-8000-000000000001',
      path: '/home/dev/project',
      displayName: 'project',
      lastStarted: DateTime.utc(2026, 11, 20, 9),
      lastAgent: 'claude',
      runs: 4,
      hasChoice: true,
    ),
  ];

  /// Every `Projects` operation asked for, in order: `list`, `cleanup_plan`
  /// or `cleanup <digest>`.
  final List<String> projectsCalls = <String>[];

  /// The `work_dir` of every `Sandbox(Start)`, in order; null where the
  /// start sent none.
  final List<String?> startWorkDirs = <String?>[];

  /// The `project_id` of every `Sandbox(Start)`, in order; null where the
  /// start sent none.
  final List<String?> startProjectIds = <String?>[];

  /// When set, the stream of a start stays open after `running` until it
  /// completes, as the daemon keeps it open for the whole session.
  Completer<void>? startStreamHold;

  /// The folder of a start: [workDir], or the stored path of [projectId] in
  /// [projects]; `CONFIG_003` for both at once and for an unknown or
  /// replaced project, as the daemon answers from 1.58.
  (String?, Diagnostic?) startFolder(String? workDir, String? projectId) {
    if (projectId == null || projectId.isEmpty) {
      return (workDir, null);
    }
    Diagnostic refused(String why) =>
        Diagnostic(code: 'CONFIG_003', severity: Severity.error, why: why);
    if (workDir != null && workDir.isNotEmpty) {
      return (
        null,
        refused('the start names both a project id and a work_dir'),
      );
    }
    for (final ProjectEntry entry in projects) {
      if (entry.projectId == projectId && !entry.replaced) {
        return (projectFolders[projectId] ?? entry.path, null);
      }
    }
    return (
      null,
      refused('no project "$projectId" is known to this background service'),
    );
  }

  /// The stored folder of a project where it differs from the path the list
  /// shows (`ProjectEntry.path` is cleaned for display), by project id.
  Map<String, String> projectFolders = <String, String>{};

  /// When set, `cleanup` answers only once it completes.
  Completer<void>? cleanupHold;

  /// Every selection `cleanup` got, with its digest.
  final List<(CleanupSelection, String)> cleanupRequests =
      <(CleanupSelection, String)>[];

  /// What `Projects(list)` throws instead of answering, when set.
  Diagnostic? projectsListFailure;

  /// Bytes the recorded flows of a project take in the plan, by project id;
  /// 1 MB for every other one.
  Map<String, int> projectBytes = <String, int>{};

  /// The plan [projectsCleanupPlan] handed out last.
  CleanupPlan? lastCleanupPlan;

  /// How many plans were handed out; the digest carries the number.
  int _plans = 0;

  /// The fixed line of the daemon (`projects::NOT_DELETED`).
  static const String notDeletedLine =
      'Not deleted: the project folder, the audit log, rules, your own '
      'configuration and the agents installed in isolation (humanitl agents '
      'remove).';

  /// `Projects(list)`.
  Future<List<ProjectEntry>> listProjects() async {
    projectsCalls.add('list');
    final Diagnostic? failure = projectsListFailure;
    if (failure != null) {
      throw DaemonException(failure);
    }
    return List<ProjectEntry>.unmodifiable(projects);
  }

  /// `Projects(cleanup_plan)`: per chosen project its recorded flows and its
  /// register entry; a running one stays and is named under `kept`.
  Future<CleanupPlan> projectsCleanupPlan(CleanupSelection selection) async {
    projectsCalls.add('cleanup_plan');
    final List<ProjectEntry> chosen = <ProjectEntry>[
      for (final ProjectEntry entry in projects)
        if (selection.all || selection.projectIds.contains(entry.projectId))
          entry,
    ];
    final List<CleanupItem> items = <CleanupItem>[];
    final List<String> kept = <String>[];
    for (final ProjectEntry entry in chosen) {
      if (entry.running) {
        kept.add('The running session in ${entry.path} and its requests stay.');
        continue;
      }
      items
        ..add(
          CleanupItem(
            kind: 'recorded_flows',
            projectId: entry.projectId,
            path: entry.path,
            description:
                '12 recorded requests with responses and bodies from '
                '${entry.runs} sessions of ${entry.path}',
            bytes: projectBytes[entry.projectId] ?? 1000000,
            count: 12,
          ),
        )
        ..add(
          CleanupItem(
            kind: 'register_entry',
            projectId: entry.projectId,
            path: entry.path,
            description:
                'The register entry of ${entry.path}; its ${entry.runs} '
                'sessions stay without a project',
            count: 1,
          ),
        );
    }
    final CleanupPlan plan = CleanupPlan(
      items: List<CleanupItem>.unmodifiable(items),
      digest: 'fake-plan-${++_plans}',
      notDeleted: notDeletedLine,
      selection: CleanupSelection(
        projectIds: <String>[
          for (final ProjectEntry entry in chosen) entry.projectId,
        ],
        includeWaitingChanges: selection.includeWaitingChanges,
      ),
      kept: List<String>.unmodifiable(kept),
    );
    lastCleanupPlan = plan;
    return plan;
  }

  /// `Projects(cleanup)`: deletes the last plan when [digest] is its digest,
  /// and refuses with `SANDBOX_054` otherwise, as the daemon does.
  Future<CleanupResult> projectsCleanup(
    CleanupSelection selection,
    String digest,
  ) async {
    projectsCalls.add('cleanup $digest');
    cleanupRequests.add((selection, digest));
    final Completer<void>? hold = cleanupHold;
    if (hold != null) {
      await hold.future;
    }
    final CleanupPlan? plan = lastCleanupPlan;
    if (plan == null || digest.isEmpty || digest != plan.digest) {
      throw const DaemonException(
        Diagnostic(
          code: 'SANDBOX_054',
          severity: Severity.error,
          why:
              'the cleanup plan is out of date or was not confirmed; '
              'nothing was deleted',
        ),
      );
    }
    final Set<String> gone = <String>{
      for (final CleanupItem item in plan.items)
        if (item.kind == 'register_entry') item.projectId,
    };
    projects = <ProjectEntry>[
      for (final ProjectEntry entry in projects)
        if (!gone.contains(entry.projectId)) entry,
    ];
    lastCleanupPlan = null;
    return CleanupResult(
      deleted: plan.items.length,
      failed: 0,
      bytesFreed: plan.totalBytes,
    );
  }
}

/// `Sessions` (ADR-0026 point 1, #148): complete status snapshots of the
/// sessions and of the background service.
///
/// Without a [sessionsScenario] the fake answers only the status of the
/// background service, as a background service without a session does. The
/// app asks only a fake whose `info` names `sessions.status`
/// ([sessionsInfo]); every other fake keeps the displays of before.
///
/// With [sessionsFlows] the count of waiting requests and the nearest
/// deadline of every snapshot come from the flows the fake holds, as the
/// background service counts them, and a change is sent within half a
/// second. [sessionsClient] builds such a fake, so the queue and the chip
/// row never disagree.
mixin FakeSessions {
  /// What `GetInfo` answers for a fake that answers `Sessions`.
  static final DaemonInfo sessionsInfo = FakeDaemonClient.defaultInfo.copyWith(
    capabilities: <String>[
      ...FakeDaemonClient.defaultInfo.capabilities,
      sessionsStatusCapability,
    ],
  );

  /// The project of the scenarios: the id of the first entry of
  /// `Projects(list)`, so the start window finds it.
  static const String sessionsProjectId =
      '7d0f3c1e-0000-4000-8000-000000000001';

  /// Its folder: the one the fake keeps as `sandbox.work_dir`, so a session
  /// view of that folder finds the session too.
  static const String sessionsProjectDir = FakeDaemonClient.defaultWorkDir;

  /// The events every `Sessions` starts with, built from the fake's clock;
  /// null for a background service without a session.
  List<SessionsEvent> Function(DateTime now)? sessionsScenario;

  /// The clock the scenarios are built with; the wall clock when null.
  DateTime Function()? sessionsClock;

  /// The flows the fake holds, when the waiting requests of a snapshot are
  /// counted from them; null keeps the scenario's count.
  Iterable<Flow> Function()? sessionsFlows;

  /// How often `Sessions` was asked for.
  int sessionsCalls = 0;

  final StreamController<SessionsEvent> _sessionsLive =
      StreamController<SessionsEvent>.broadcast();

  /// Sends [event] to every `Sessions` that follows, as a change would.
  void pushSessions(SessionsEvent event) => _sessionsLive.add(event);

  /// [status] with the waiting requests the fake holds right now.
  SessionStatus _counted(SessionStatus status, int revision) {
    final List<Flow> held = <Flow>[
      for (final Flow flow in sessionsFlows?.call() ?? const <Flow>[])
        if (flow.state.isHeld) flow,
    ];
    DateTime? nearest;
    String nearestId = '';
    for (final Flow flow in held) {
      final DateTime? deadline = flow.deadline;
      if (deadline != null && (nearest == null || deadline.isBefore(nearest))) {
        nearest = deadline;
        nearestId = flow.id.value;
      }
    }
    return status.copyWith(
      revision: revision,
      serverTime: (sessionsClock ?? DateTime.now)(),
      holds: Holds(
        count: held.length,
        nearestDeadline: nearest,
        nearestFlowId: nearestId,
      ),
    );
  }

  /// `Sessions`.
  Stream<SessionsEvent> sessions({
    List<String> sessionIds = const <String>[],
    bool follow = true,
  }) {
    sessionsCalls++;
    StreamSubscription<SessionsEvent>? live;
    Timer? poll;
    late final StreamController<SessionsEvent> out;
    out = StreamController<SessionsEvent>(
      onListen: () {
        final DateTime now = (sessionsClock ?? DateTime.now)();
        final List<SessionsEvent> first =
            sessionsScenario?.call(now) ??
            <SessionsEvent>[
              const SessionsEvent.daemon(
                DaemonStatus(
                  version: '0.0.0-fake',
                  state: ServiceState.running,
                ),
              ),
            ];
        SessionStatus? followed;
        for (final SessionsEvent event in first) {
          if (event case SessionsEventSnapshot(:final SessionStatus status)) {
            if (sessionIds.isNotEmpty &&
                !sessionIds.contains(status.sessionId)) {
              continue;
            }
            if (sessionsFlows != null) {
              followed = _counted(status, status.revision);
              out.add(SessionsEvent.snapshot(followed));
              continue;
            }
          }
          out.add(event);
        }
        if (!follow) {
          unawaited(out.close());
          return;
        }
        live = _sessionsLive.stream.listen(out.add);
        final SessionStatus? base = followed;
        if (base != null) {
          SessionStatus shown = base;
          poll = Timer.periodic(const Duration(milliseconds: 500), (Timer _) {
            final SessionStatus next = _counted(shown, shown.revision + 1);
            if (next.holds != shown.holds) {
              shown = next;
              out.add(SessionsEvent.snapshot(next));
            }
          });
        }
      },
      onCancel: () async {
        poll?.cancel();
        await live?.cancel();
      },
    );
    return out.stream;
  }

  /// The fake of the scenarios `sessions` and `sessions:problem`: a running
  /// session in [sessionsProjectDir] with two requests that wait for a
  /// decision (42 seconds left), a request whose deadline passed and 14
  /// changes; with [problem] the background service reports a problem.
  static FakeDaemonClient sessionsClient({
    bool problem = false,
    DateTime Function()? clock,
  }) {
    final FakeDaemonClient client = FakeDaemonClient(
      info: sessionsInfo,
      script: FakeDaemonClient.burstScript(
        count: 2,
        spacing: const Duration(milliseconds: 10),
        budget: const Duration(seconds: 42),
      ),
      clock: clock,
    );
    client
      ..sessionsScenario = problem ? serviceProblem : sessionWithHolds
      ..sessionsClock = clock
      ..sessionsFlows = (() => client.state.flows.values)
      // Die Session läuft: Die Warteschlange zeigt dann nicht „Session
      // starten", während die Chipreihe von einer laufenden spricht.
      ..sandbox = client.sandbox.copyWith(
        state: SandboxState.running,
        agentRunning: true,
        sandboxId: FakeDaemonClient.defaultSandbox,
        startedAt: (clock ?? DateTime.now)().subtract(
          const Duration(hours: 2, minutes: 5),
        ),
      );
    return client;
  }

  /// A session with two requests that wait for a decision (the nearest
  /// deadline in 42 seconds), a request whose deadline passed, and 14
  /// changes in its working copy.
  static List<SessionsEvent> sessionWithHolds(DateTime now) => <SessionsEvent>[
    SessionsEvent.snapshot(sessionWithHoldsStatus(now)),
    const SessionsEvent.daemon(
      DaemonStatus(
        version: '0.0.0-fake',
        state: ServiceState.running,
        sessions: 1,
        holds: 2,
        pendingChanges: 14,
      ),
    ),
  ];

  /// The snapshot of [sessionWithHolds]; [reach] and [secondsLeft] vary it
  /// for the goldens.
  static SessionStatus sessionWithHoldsStatus(
    DateTime now, {
    int holds = 2,
    int revision = 1,
    int secondsLeft = 42,
    Reach reach = Reach.lan,
  }) => SessionStatus(
    sessionId: FakeDaemonClient.defaultSession.value,
    sandboxId: FakeDaemonClient.defaultSandbox.value,
    projectId: sessionsProjectId,
    projectDir: sessionsProjectDir,
    state: SandboxState.running,
    startedAt: now.subtract(const Duration(hours: 2, minutes: 5)),
    terminalClients: 1,
    revision: revision,
    serverTime: now,
    holds: Holds(
      count: holds,
      nearestDeadline: holds == 0
          ? null
          : now.add(Duration(seconds: secondsLeft)),
      nearestFlowId: holds == 0 ? '' : '018f0002-0000-7000-8000-000000000001',
    ),
    agent: const AgentStatus(
      id: 'claude',
      version: '2.1.3',
      source: AgentOrigin.depot,
      sourceLevel: SettingLevel.thisProject,
    ),
    modelServer: ModelServerStatus(
      name: reach == Reach.cloud ? 'anthropic' : 'llama-lan',
      level: SettingLevel.thisProject,
      reach: reach,
    ),
    isolation: const IsolationStatus(
      level: IsolationLevel.namespaces,
      backend: 'bubblewrap',
      minLevel: IsolationLevel.namespaces,
      minLevelSource: SettingLevel.defaultLevel,
      floorMet: true,
    ),
    folder: const FolderStatus(
      mode: FolderMode.workingCopy,
      level: SettingLevel.defaultLevel,
    ),
    network: const NetworkStatus(
      mode: NetworkMode.ask,
      level: SettingLevel.defaultLevel,
      askWhere: 'ui',
      decisionDeadline: Duration(minutes: 5),
    ),
    changes: <PendingChanges>[
      PendingChanges(
        count: 14,
        since: now.subtract(const Duration(hours: 2)),
        reviewable: true,
        fromSessionId: FakeDaemonClient.defaultSession.value,
      ),
    ],
    lastBlock: LastBlock(
      flowId: '018f0003-0000-7000-8000-0000000000b1',
      host: 'registry.npmjs.org',
      at: now.subtract(const Duration(minutes: 3)),
      outcome: WhyOutcome.deadlinePassed,
    ),
    expiries: Expiries(
      count: 1,
      lastAt: now.subtract(const Duration(minutes: 3)),
    ),
  );

  /// The session of [sessionWithHolds] on a background service with a
  /// problem: events it could not write to the tamper-evident log.
  static List<SessionsEvent> serviceProblem(DateTime now) => <SessionsEvent>[
    SessionsEvent.snapshot(sessionWithHoldsStatus(now)),
    const SessionsEvent.daemon(
      DaemonStatus(
        version: '0.0.0-fake',
        state: ServiceState.degraded,
        problems: <Diagnostic>[
          Diagnostic(
            code: 'LIMIT_006',
            severity: Severity.warning,
            why: 'the event buffer of the background service is full',
          ),
        ],
        sessions: 1,
        holds: 2,
      ),
    ),
  ];
}

// ---------------------------------------------------------------------------
// Onboarding (GitHub #231)
// ---------------------------------------------------------------------------
// Ein Mixin am Ende der Datei, damit dieser Abschnitt die Klasse oben nur in
// ihrer Kopfzeile berührt. Der Fake rechnet wie
// `daemon/crates/ipc/src/onboarding.rs`: aus [sandboxBackendList] die
// empfohlene Stufe, aus [agentsStatus] je Agent Ort, Hindernis und Anmeldung.

/// The scriptable `Onboarding` half of [FakeDaemonClient].
mixin FakeOnboarding {
  /// The levels the answer is measured against (from [FakeSandboxBackends]).
  SandboxBackendList get sandboxBackendList;
  set sandboxBackendList(SandboxBackendList list);

  /// The agents the answer lists (from [FakeAgents]).
  AgentsStatus get agentsStatus;

  /// The configuration `SetConfig` wrote, for `agents.auto_update`
  /// (GitHub #223).
  ConfigValues get configValues;

  /// The keys a company policy locks, with who locks them.
  Map<String, String> get policyLocks;

  /// The hosts each agent's version check may contact (GitHub #223), the
  /// address asked first; an agent missing here names none.
  Map<String, List<String>> onboardingVersionHosts = <String, List<String>>{
    'claude': <String>['downloads.claude.ai'],
    'codex': <String>['releases.openai.com', 'github.com'],
    'opencode': <String>['api.github.com', 'github.com'],
    'pi': <String>['registry.npmjs.org'],
  };

  /// The hosts an update of each agent may contact (GitHub #223).
  Map<String, List<String>> onboardingUpdateHosts = <String, List<String>>{
    'claude': <String>['downloads.claude.ai'],
    'codex': <String>['github.com'],
    'opencode': <String>['github.com'],
    'pi': <String>['registry.npmjs.org'],
  };

  /// Whether the fake knows `Onboarding`; false plays a background service
  /// before contract 1.70, and the call answers null.
  bool onboardingKnown = true;

  /// The agents whose program the fake finds on this computer.
  Set<String> onboardingOnHost = <String>{};

  /// Whether installs in isolation do not exist here, as on macOS.
  bool onboardingMacos = false;

  /// The adapters' sentences, as the background service sends them.
  Map<String, String> onboardingAbout = <String, String>{
    'claude': 'The coding agent by Anthropic, for the terminal.',
    'codex': 'The coding agent by OpenAI, for the terminal.',
    'opencode':
        'An open-source coding agent that works with many model servers.',
    'pi': 'A small coding agent you can extend.',
  };

  /// That the flow ran; null before and after a reset.
  ///
  /// The fake starts as a machine that ran the flow already (GitHub #234):
  /// every test of the start window would otherwise meet the first-run flow
  /// in its place. A test of the flow sets it to null.
  OnboardingFinished? onboardingFinished = const OnboardingFinished(
    at: '2026-12-01T09:00:00Z',
  );

  /// Every operation asked for, in order, for tests.
  final List<OnboardingOp> onboardingCalls = <OnboardingOp>[];

  /// Thrown once as a [DaemonException] by the next call when set.
  Diagnostic? onboardingFailure;

  /// The time `finish` records.
  String onboardingNow = '2026-12-17T10:00:00Z';

  /// `Onboarding`.
  Future<OnboardingStatus?> onboarding(OnboardingOp op) async {
    onboardingCalls.add(op);
    if (!onboardingKnown) {
      return null;
    }
    if (onboardingFailure case final Diagnostic failure) {
      onboardingFailure = null;
      throw DaemonException(failure);
    }
    IsolationLevel? measured = op.level;
    switch (op.kind) {
      case OnboardingOpKind.status:
        break;
      case OnboardingOpKind.finish:
        final IsolationLevel? level = op.level;
        if (level == null) {
          throw const DaemonException(
            Diagnostic(
              code: 'CONFIG_003',
              severity: Severity.error,
              why:
                  '`finish` names no isolation level; it takes policy, '
                  'namespaces or kernel',
            ),
          );
        }
        final ({SandboxBackendInfo? backend, IsolationLevel level})? planned =
            _onboardingPlan(level);
        if (planned == null) {
          throw DaemonException(
            Diagnostic(
              code: 'SANDBOX_056',
              severity: Severity.error,
              why:
                  'the isolation level ${level.name} does not start on this '
                  'computer; nothing was written',
              fix: const FixAction.copyCommand(command: 'humanitl doctor'),
            ),
          );
        }
        final IsolationLevel minimum = _minimum();
        final SandboxBackendInfo? target = planned.backend;
        final SandboxBackendList list = sandboxBackendList;
        sandboxBackendList = SandboxBackendList(
          backends: <SandboxBackendInfo>[
            for (final SandboxBackendInfo backend in list.backends)
              target == null
                  ? backend
                  : SandboxBackendInfo(
                      name: backend.name,
                      isolation: backend.isolation,
                      available: backend.available,
                      selected: backend.name == target.name,
                      diagnostics: backend.diagnostics,
                      runtimes: backend.runtimes,
                    ),
          ],
          // Nur heben, nie senken, wie der Daemon.
          minIsolation: planned.level.index > minimum.index
              ? planned.level
              : list.minIsolation,
          autoBackend: list.autoBackend,
        );
        onboardingFinished = OnboardingFinished(
          at: onboardingNow,
          level: planned.level,
        );
        measured = null;
      case OnboardingOpKind.reset:
        onboardingFinished = null;
        measured = null;
    }
    final IsolationLevel? recommended = _recommended();
    final IsolationLevel? level =
        measured ?? onboardingFinished?.level ?? recommended;
    return OnboardingStatus(
      backends: sandboxBackendList,
      recommended: recommended,
      agents: <OnboardingAgentState>[
        for (final AgentDepot entry in agentsStatus.agents)
          _onboardingAgent(entry, level),
      ],
      finished: onboardingFinished,
      agentUpdates: _onboardingAgentUpdates(),
    );
  }

  /// `agents.auto_update` as the background service answers it: the
  /// locked value under a lock, otherwise the written one, else `off`.
  OnboardingAgentUpdates _onboardingAgentUpdates() {
    const String key = FormKeys.agentsAutoUpdate;
    final String? lockedBy = policyLocks[key];
    final Object? written = configValues.at(key);
    return OnboardingAgentUpdates(
      mode: written is String ? written : 'off',
      lock: lockedBy == null
          ? null
          : SettingsLock(
              lockedBy: lockedBy,
              reason: 'your company fixes this value',
            ),
    );
  }

  IsolationLevel _minimum() =>
      sandboxBackendList.minIsolation ?? IsolationLevel.policy;

  /// Whether a backend starts here: available, or only below the present
  /// minimum (`SANDBOX_035`).
  static bool _startable(SandboxBackendInfo backend) =>
      backend.available ||
      (backend.diagnostics.isNotEmpty &&
          backend.diagnostics.every((Diagnostic d) => d.code == 'SANDBOX_035'));

  /// What `finish` with [level] does, as the background service decides it
  /// (`onboarding::plan`): the backend to select, null to keep the selected
  /// one, and the level a start has afterwards. A level below the one of
  /// today changes nothing. Null when no backend starts [level] here.
  ({SandboxBackendInfo? backend, IsolationLevel level})? _onboardingPlan(
    IsolationLevel level,
  ) {
    final List<SandboxBackendInfo> all = sandboxBackendList.backends;
    final SandboxBackendInfo? first = all
        .where((SandboxBackendInfo b) => b.isolation == level && _startable(b))
        .firstOrNull;
    if (first == null) {
      return null;
    }
    final SandboxBackendInfo? selected = all
        .where((SandboxBackendInfo b) => b.selected)
        .firstOrNull;
    final IsolationLevel minimum = _minimum();
    final IsolationLevel selectedLevel = selected?.isolation ?? minimum;
    final IsolationLevel today = selectedLevel.index > minimum.index
        ? selectedLevel
        : minimum;
    if (level.index < today.index) {
      return (backend: null, level: today);
    }
    final bool keeps =
        selected != null && selected.isolation == level && _startable(selected);
    return (backend: keeps ? null : first, level: level);
  }

  /// The strongest level a start takes after `finish` with it, never below
  /// the minimum.
  IsolationLevel? _recommended() {
    final IsolationLevel minimum = _minimum();
    for (final IsolationLevel level in IsolationLevel.values.reversed) {
      if (level.index >= minimum.index &&
          _onboardingPlan(level)?.level == level) {
        return level;
      }
    }
    return null;
  }

  OnboardingAgentState _onboardingAgent(
    AgentDepot entry,
    IsolationLevel? level,
  ) {
    final AgentCapabilities? capabilities = entry.capabilities;
    final (IsolatedInstallObstacle?, String) obstacle =
        capabilities == null || !capabilities.isolatedInstall
        ? (
            IsolatedInstallObstacle.noRecipe,
            '${entry.displayName} cannot be installed in isolation: '
                '${capabilities?.isolatedInstallRefused ?? ''}',
          )
        : onboardingMacos
        ? (
            IsolatedInstallObstacle.macos,
            '${entry.displayName} cannot be installed in isolation on macOS '
                'yet',
          )
        : level == IsolationLevel.kernel
        ? (
            IsolatedInstallObstacle.ownKernel,
            'the isolation level "Own kernel" cannot bind a copy of '
                '${entry.displayName} installed in isolation yet',
          )
        : (null, '');
    return OnboardingAgentState(
      agent: entry.agent,
      displayName: entry.displayName,
      presence: entry.version.isNotEmpty
          ? AgentPresence.depot
          : onboardingOnHost.contains(entry.agent)
          ? AgentPresence.host
          : AgentPresence.none,
      about: onboardingAbout[entry.agent] ?? '',
      isolationUnavailable: obstacle.$1 == null
          ? null
          : Diagnostic(
              code: 'AGENT_023',
              severity: Severity.info,
              why: obstacle.$2,
            ),
      obstacle: obstacle.$1,
      loginFlow: capabilities?.loginFlow ?? AgentLoginFlow.unknown,
      signedIn: entry.loggedIn,
      maintenance: entry.maintenance,
      versionCheckHosts:
          onboardingVersionHosts[entry.agent] ?? const <String>[],
      updateHosts: onboardingUpdateHosts[entry.agent] ?? const <String>[],
    );
  }
}
