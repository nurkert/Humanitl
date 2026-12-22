/// The first-run flow at work (GitHub #234, O.4 in #86): what each choice
/// of the person sends to the background service, and the reading of
/// `Onboarding` while an install or a sign-in goes.
///
/// Every answer comes from the background service (ADR-018); the
/// controller keeps only the walk ([OnboardingSession]). Nothing that makes
/// the background service contact a vendor leaves before the person chose
/// it: `Agents(install)` and `Agents(login)` start only on the install
/// screen, after "Install and continue". `finish` is sent once, at the end,
/// with the chosen level, or by "Skip" with the level a start has today, so
/// the flow never lowers a setting. The question about agent updates on the
/// ready screen (GitHub #223) writes `agents.auto_update` with `SetConfig`
/// only when the person picks another value; nobody choosing keeps the
/// value that stands, `off` on a fresh machine, and choosing sends no
/// request to a vendor: the background service asks only in its own rounds,
/// at most once a day.
///
/// While a run goes, the state is read again at most once a second, and
/// only while the install screen shows and the connection stands; a
/// reconnect picks the running run up from the answer ([resume]). These
/// reads use the light form ([OnboardingOp.poll], GitHub #237), which
/// searches no sandbox backend; the full form is read when the install
/// screen shows and once after a run ended, so the kept levels hide no
/// change.
library;

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/domain/domain.dart';
import '../../core/ipc/client_providers.dart';
import '../../core/ipc/connection.dart';
import '../../core/ipc/daemon_client.dart';
import '../../core/ipc/onboarding_provider.dart';
import '../../core/ipc/run_terminal_input.dart';
import '../../core/ui/agents/login_url_opener.dart';
import 'onboarding_runs.dart';
import 'onboarding_session.dart';
import 'onboarding_view.dart';

/// How often the install screen reads the state while a run goes.
const Duration onboardingPollInterval = Duration(seconds: 1);

/// The walk through the flow; null while the flow does not show.
final NotifierProvider<OnboardingController, OnboardingSession?>
onboardingControllerProvider =
    NotifierProvider.autoDispose<OnboardingController, OnboardingSession?>(
      OnboardingController.new,
    );

/// The level a start has today: the selected backend's, at least the
/// minimum, as the background service counts it for `finish`. "Skip" sends
/// it, so `finish` never lowers a setting: it keeps the backend, and it
/// may raise `sandbox.min_isolation` to this level when the minimum lay
/// below the selected backend's level, which the start has already.
IsolationLevel todayLevel(SandboxBackendList backends) {
  final IsolationLevel minimum = backends.minIsolation ?? IsolationLevel.policy;
  final IsolationLevel? selected = backends.backends
      .where((SandboxBackendInfo backend) => backend.selected)
      .firstOrNull
      ?.isolation;
  return selected != null && selected.index > minimum.index
      ? selected
      : minimum;
}

/// The background service refuses a second run while one goes
/// (`second_start_refused` in the daemon); the flow then waits and tries
/// again.
const String _secondStartRefused = 'CLI_005';

/// Whether [diagnostic] says only that the connection is gone: the client
/// sent nothing or got no answer. Such a finding is never a failure of an
/// agent; the reading stops and a reconnect reads the state again.
bool connectionLost(Diagnostic diagnostic) =>
    diagnostic.code == DiagnosticCodes.daemonUnreachable ||
    diagnostic.code == DiagnosticCodes.tokenInvalid;

/// The notifier behind [onboardingControllerProvider].
class OnboardingController extends Notifier<OnboardingSession?> {
  Timer? _poll;

  /// True while [_tick] reads; a second call then only asks for one more
  /// read after it, so that two reads never start the same run twice.
  bool _ticking = false;
  bool _tickAgain = false;

  /// Whether the one more read of [_tickAgain] may be light: only when
  /// every call that asked for it was a poll.
  bool _againLight = true;

  @override
  OnboardingSession? build() {
    ref.onDispose(_stop);
    return null;
  }

  DaemonClient get _client => ref.read(daemonClientProvider);

  /// Starts the walk on screen 1 with [status]; a walk that goes on stays.
  void begin(OnboardingStatus status) {
    state ??= OnboardingSession(status: status);
  }

  /// "Continue without setup": the start window for this run of the app,
  /// without `finish` and without any other write. The flow shows again at
  /// the next start of the app while `finished` stays empty.
  void continueWithout() {
    final OnboardingSession? now = state;
    if (now == null || now.busy) {
      return;
    }
    _stop();
    ref.read(onboardingDeferredProvider.notifier).defer();
    state = null;
  }

  /// Ends the walk; the gate shows the start window.
  void leave() {
    _stop();
    state = null;
    ref.invalidate(onboardingStatusProvider);
  }

  /// Welcome: "Set up".
  void setUp() => _show(OnboardingStep.isolation);

  /// The screen before; on screen 4 the reading stops.
  void back() {
    final OnboardingSession? now = state;
    if (now == null || now.busy) {
      return;
    }
    final OnboardingStep? before = switch (now.step) {
      OnboardingStep.welcome => null,
      OnboardingStep.isolation => OnboardingStep.welcome,
      OnboardingStep.agents => OnboardingStep.isolation,
      OnboardingStep.install => OnboardingStep.agents,
      // Nach `finish` gibt es kein Zurück: der Weg geht in das Startfenster.
      OnboardingStep.ready => now.finished ? null : OnboardingStep.install,
    };
    if (before != null) {
      _show(before);
    }
  }

  /// A card of screen 2 was chosen.
  void chooseLevel(IsolationLevel level) {
    final OnboardingSession? now = state;
    if (now != null && !now.busy) {
      state = now.copyWith(level: level, clearRefusal: true);
    }
  }

  /// The box "Use" of [agent]; it also takes back a skip of the agent.
  void useAgent(String agent, bool use) {
    final OnboardingSession? now = state;
    if (now != null && !now.busy) {
      state = now.copyWith(
        uses: <String, bool>{...now.uses, agent: use},
        skipped: <String>{...now.skipped}..remove(agent),
        clearRefusal: true,
      );
    }
  }

  /// The copy of [agent] found on this computer.
  void agentSource(String agent, OnboardingAgentSource source) {
    final OnboardingSession? now = state;
    if (now != null && !now.busy) {
      state = now.copyWith(
        sources: <String, OnboardingAgentSource>{...now.sources, agent: source},
        clearRefusal: true,
      );
    }
  }

  /// "Skip, use the strict defaults": `finish` with the level of today, then
  /// the start window. A refusal brings screen 2 with its reason.
  Future<void> skip() async {
    final OnboardingSession? now = state;
    if (now == null || now.busy) {
      return;
    }
    final bool taken = await _finish(
      todayLevel(now.status.backends),
      chosen: false,
    );
    if (taken && ref.mounted) {
      leave();
    }
  }

  /// The primary action of screens 2 to 4.
  Future<void> next() async {
    final OnboardingSession? now = state;
    if (now == null || now.busy) {
      return;
    }
    switch (now.step) {
      case OnboardingStep.welcome:
        setUp();
      case OnboardingStep.isolation:
        if (now.levelBlocked) {
          return;
        }
        // "Continue" under the cards takes the marked one: from here on it is
        // the person's choice, and `finish` says so (GitHub #297).
        state = now.copyWith(level: now.chosenLevel);
        await _measure();
      case OnboardingStep.agents:
        await _writeSources();
      case OnboardingStep.install:
        final IsolationLevel? level = now.chosenLevel;
        if (now.finished) {
          _show(OnboardingStep.ready);
        } else if (level != null) {
          await _finish(level);
        }
      case OnboardingStep.ready:
        break;
    }
  }

  /// The question about agent updates on the ready screen (GitHub #223):
  /// writes [mode] to `agents.auto_update` with `SetConfig`, the same write
  /// as the row in Settings. Nothing is sent when the value already stands,
  /// while a write goes, or under a company lock; a refusal stands under
  /// the question, and the value before stays.
  Future<void> chooseUpdates(AgentUpdatesMode mode) async {
    final OnboardingSession? now = state;
    final OnboardingUpdates? updates = now?.view.updates;
    if (now == null ||
        updates == null ||
        updates.locked ||
        updates.writing ||
        updates.mode == mode) {
      return;
    }
    state = now.copyWith(updatesWriting: true, clearUpdatesRefusal: true);
    try {
      requireLive(ref);
      await _client.setConfig(FormKeys.agentsAutoUpdate, mode.wire);
      _update(
        (OnboardingSession s) =>
            s.copyWith(updates: mode, updatesWriting: false),
      );
    } on DaemonException catch (error) {
      _update(
        (OnboardingSession s) =>
            s.copyWith(updatesWriting: false, updatesRefusal: error.diagnostic),
      );
    }
  }

  /// "Try again" on the failed row of [agent]. For a version that is
  /// installed and does not start on this computer (GitHub #307) that is a
  /// new look at the computer and no run: an install of what is installed is
  /// refused.
  void retry(String agent) {
    final OnboardingSession? now = state;
    if (now == null) {
      return;
    }
    // Steht dahinter ein Anmeldelauf, der ohne Anmeldung endete, beginnt
    // „Erneut versuchen" eine neue Anmeldung (GitHub #264).
    final AgentMaintenance? last = runOf(now.status, agent);
    final bool endedLogin =
        last != null &&
        last.task == AgentRunTask.login &&
        !last.running &&
        last.state != AgentRunState.failed;
    final bool installed = now.status.agents.any(
      (OnboardingAgentState entry) =>
          entry.agent == agent && entry.cannotStart != null,
    );
    state = _freshSignIn(now, agent).copyWith(
      failures: <String, Diagnostic>{...now.failures}..remove(agent),
      started: <String>{
        for (final String key in now.started)
          if (!key.endsWith(':$agent')) key,
      },
      retry: installed ? null : <String>{...now.retry, agent},
      relogin: endedLogin ? <String>{...now.relogin, agent} : null,
    );
    unawaited(_tick());
  }

  /// "Sign in again" or "Try again" on the row of a sign-in run that ended
  /// without a sign-in (GitHub #264): the next read starts a new sign-in
  /// run with `Agents(login)`, as after the install.
  ///
  /// On the open sign-in whose code the agent rejected (GitHub #268), the
  /// run still goes and takes no code of its page any more: it is
  /// cancelled first, then the new run starts the same way.
  void signInAgain(String agent) {
    final OnboardingSession? now = state;
    if (now == null || now.busy) {
      return;
    }
    final AgentMaintenance? run = runOf(now.status, agent);
    if (run != null && run.running && run.task == AgentRunTask.login) {
      unawaited(_restartSignIn(agent));
      return;
    }
    state = _freshSignIn(now, agent).copyWith(
      failures: <String, Diagnostic>{...now.failures}..remove(agent),
      started: <String>{...now.started}
        ..remove(runKey((agent: agent, kind: AgentsOpKind.login))),
      relogin: <String>{...now.relogin, agent},
      skipped: <String>{...now.skipped}..remove(agent),
    );
    unawaited(_tick());
  }

  /// Cancels the running sign-in of [agent] whose code was rejected, then
  /// starts a new one (GitHub #268). The row waits meanwhile; a refused
  /// cancel puts it back to the rejection, with the finding under it, so
  /// the row never waits without a way on.
  Future<void> _restartSignIn(String agent) async {
    _update(
      (OnboardingSession s) =>
          s.copyWith(busy: true, relogin: <String>{...s.relogin, agent}),
    );
    var restarted = false;
    try {
      try {
        requireLive(ref);
        await _client.agents(AgentsOp.cancel(agent));
      } on DaemonException catch (error) {
        final Diagnostic finding = error.diagnostic;
        _update(
          (OnboardingSession s) => s.copyWith(
            handOverRefusals: connectionLost(finding)
                ? null
                : <String, Diagnostic>{...s.handOverRefusals, agent: finding},
          ),
        );
        return;
      }
      if (!ref.mounted) {
        return;
      }
      _update(
        (OnboardingSession s) => _freshSignIn(s, agent).copyWith(
          busy: false,
          failures: <String, Diagnostic>{...s.failures}..remove(agent),
          started: <String>{...s.started}
            ..remove(runKey((agent: agent, kind: AgentsOpKind.login))),
        ),
      );
      restarted = true;
    } finally {
      // Was auch scheitert, auch ohne Befund: Die Knöpfe bleiben nie
      // gesperrt, und die Zeile steht wieder bei der Ablehnung.
      if (!restarted) {
        _update(
          (OnboardingSession s) => s.copyWith(
            busy: false,
            relogin: <String>{...s.relogin}..remove(agent),
          ),
        );
      }
    }
    await _tick();
  }

  /// [now] without what the flow knew about the last sign-in of [agent]:
  /// the run it saw, the hand-over of a code and its refusal.
  static OnboardingSession _freshSignIn(OnboardingSession now, String agent) =>
      now.copyWith(
        handOvers: <String, OnboardingHandOver>{...now.handOvers}
          ..remove(agent),
        checkReads: <String, int>{...now.checkReads}..remove(agent),
        rejectionCounts: <String, int>{...now.rejectionCounts}..remove(agent),
        handOverRefusals: <String, Diagnostic>{...now.handOverRefusals}
          ..remove(agent),
      );

  /// "Skip this agent" on the failed row of [agent] (GitHub #229): the
  /// agent leaves the selection of this run, no run starts for it, and the
  /// ready screen names it as not set up. Only a failed row and the row of
  /// a sign-in that ended (GitHub #264) can be skipped; nothing is sent to
  /// the background service.
  void skipAgent(String agent) {
    final OnboardingSession? now = state;
    final OnboardingAgent? row = now?.view.agents
        .where((OnboardingAgent a) => a.id == agent)
        .firstOrNull;
    // Nach „Erneut versuchen" wird der neue Lauf gerade gestartet: kein
    // Auslassen, sonst liefe für einen ausgelassenen Agenten eine
    // Installation.
    if (now == null ||
        now.busy ||
        now.retry.contains(agent) ||
        row == null ||
        !row.selected ||
        (row.progress != OnboardingAgentProgress.failed &&
            row.progress != OnboardingAgentProgress.signInEnded)) {
      return;
    }
    state = now.copyWith(skipped: <String>{...now.skipped, agent});
  }

  /// "Later" on the open sign-in of [agent]: the row stands as put off,
  /// and the running sign-in is cancelled in the background service
  /// (GitHub #236), so it holds the agent and the next start no longer.
  void later(String agent) {
    final OnboardingSession? now = state;
    if (now != null) {
      state = now.copyWith(later: <String>{...now.later, agent});
      unawaited(_cancelSignIn(agent, runOf(now.status, agent)));
    }
  }

  /// Cancels the sign-in [run] of [agent] when it still goes, then reads
  /// the state again. A refusal changes nothing in the flow: the row stays
  /// put off, a background service before contract 1.71 knows no cancel,
  /// and the run then ends on its own.
  Future<void> _cancelSignIn(String agent, AgentMaintenance? run) async {
    if (run != null && run.running && run.task == AgentRunTask.login) {
      try {
        requireLive(ref);
        await _client.agents(AgentsOp.cancel(agent));
      } on DaemonException {
        // Siehe oben: Die Zeile bleibt zurückgestellt.
      }
    }
    if (ref.mounted) {
      await _tick();
    }
  }

  /// A pasted code or an API key for [agent]: a key goes to `LlmKey` with
  /// the agent (#199), a code into the running sign-in, as the callback the
  /// run waits for or as a line in its terminal (#191). True when the value
  /// was handed over (GitHub #264); the field keeps it either way (GitHub
  /// #268).
  ///
  /// A code is never dropped without a word: a sign-in run that ended
  /// shows its row as ended with "Sign in again", a refused hand-over
  /// stands under the field. After the hand-over the row checks until the
  /// answer says signed in or the run ended.
  Future<bool> submitSignIn(String agent, String value) async {
    final OnboardingSession? now = state;
    if (now == null || value.trim().isEmpty) {
      return false;
    }
    if (loginFlowOf(now.status, agent) == AgentLoginFlow.apiKey) {
      return _storeKey(now, agent, value.trim());
    }
    final AgentMaintenance? run = runOf(now.status, agent);
    if (run == null || !run.running || run.task != AgentRunTask.login) {
      _lost(agent);
      return false;
    }
    // Was der Lauf bis jetzt ablehnte, frisch gelesen (GitHub #268): Die
    // Antwort, aus der [run] stammt, kann eine Ablehnung des vorigen Codes
    // noch nicht kennen, und die zählte sonst diesem.
    final int base = await _rejectionsSoFar(now, agent, run);
    try {
      requireLive(ref);
      if (run.callbackPaste) {
        await _client.agents(AgentsOp.deliverCallback(agent, value.trim()));
      } else {
        await typeIntoRun(_client, run.sandboxId, value);
      }
    } on DaemonException catch (error) {
      final Diagnostic finding = error.diagnostic;
      if (finding.code == DiagnosticCodes.terminalUnavailable) {
        // Das Terminal des Laufs antwortet nicht: Meist ist der Lauf
        // vorbei, und die nächste Lesung zeigt ihn als beendet. Läuft er
        // doch noch, steht der Grund unter dem Feld (unten).
        _lost(agent);
      }
      if (!connectionLost(finding)) {
        // Ohne Verbindung ist nichts gescheitert: Die Zeile bleibt offen,
        // und nach dem Wiederverbinden liest der Gang den Stand neu. Jede
        // andere Ablehnung steht unter dem Feld, das den Code behält.
        _update(
          (OnboardingSession s) => s.copyWith(
            handOverRefusals: <String, Diagnostic>{
              ...s.handOverRefusals,
              agent: finding,
            },
          ),
        );
      }
      return false;
    }
    _update(
      (OnboardingSession s) => s.copyWith(
        handOvers: <String, OnboardingHandOver>{
          ...s.handOvers,
          agent: OnboardingHandOver.checking,
        },
        checkReads: <String, int>{...s.checkReads, agent: 0},
        // Was der Lauf bis zur Übergabe ablehnte; erst eine Ablehnung
        // danach gilt diesem Code (GitHub #268).
        rejectionCounts: <String, int>{...s.rejectionCounts, agent: base},
        handOverRefusals: <String, Diagnostic>{...s.handOverRefusals}
          ..remove(agent),
      ),
    );
    if (ref.mounted) {
      unawaited(_tick());
    }
    return true;
  }

  /// How many rejections the sign-in [run] of [agent] counted right before a code goes
  /// in (GitHub #268), from a fresh light read; the count of [run] when that
  /// read fails or shows another run.
  Future<int> _rejectionsSoFar(
    OnboardingSession now,
    String agent,
    AgentMaintenance run,
  ) async {
    final int known = run.signInRejection?.count ?? 0;
    try {
      requireLive(ref);
      final OnboardingStatus? fresh = await _client.onboarding(
        OnboardingOp.poll(now.chosenLevel),
      );
      final AgentMaintenance? current = fresh == null
          ? null
          : runOf(fresh, agent);
      if (current == null || current.sandboxId != run.sandboxId) {
        return known;
      }
      final int counted = current.signInRejection?.count ?? 0;
      return counted > known ? counted : known;
    } on DaemonException {
      return known;
    }
  }

  /// Stores the API key of [agent] with `LlmKey` (#199). A refusal stands
  /// at its row like a failed run.
  Future<bool> _storeKey(
    OnboardingSession now,
    String agent,
    String key,
  ) async {
    final OnboardingSignIn? signIn = now.view.agents
        .where((OnboardingAgent a) => a.id == agent)
        .firstOrNull
        ?.signIn;
    if (signIn == null) {
      return false;
    }
    try {
      requireLive(ref);
      await _client.setAgentKey(agent, key);
    } on DaemonException catch (error) {
      if (!connectionLost(error.diagnostic)) {
        _update(
          (OnboardingSession s) => s.copyWith(
            failures: <String, Diagnostic>{
              ...s.failures,
              agent: error.diagnostic,
            },
          ),
        );
      }
      return false;
    }
    _update(
      (OnboardingSession s) =>
          s.copyWith(keyStored: <String>{...s.keyStored, agent}),
    );
    return true;
  }

  /// The sign-in run of [agent] had ended when a code was to be sent: the
  /// row says so once the read shows the ended run, and offers a new one.
  void _lost(String agent) {
    _update(
      (OnboardingSession s) => s.copyWith(
        handOvers: <String, OnboardingHandOver>{
          ...s.handOvers,
          agent: OnboardingHandOver.lost,
        },
      ),
    );
    if (ref.mounted) {
      unawaited(_tick());
    }
  }

  /// "Open in browser" for the sign-in of [agent]: only on this click, and
  /// only an address the background service marked as one to open.
  Future<void> openSignInPage(String agent) async {
    final String address =
        state?.view.agents
            .where((OnboardingAgent a) => a.id == agent)
            .firstOrNull
            ?.signIn
            ?.address ??
        '';
    if (address.isNotEmpty) {
      await ref.read(loginUrlOpenerProvider)(address);
    }
  }

  /// Picks up the install screen after a reconnect: the running run comes
  /// from the answer. On the isolation screen, while the removed level holds
  /// it, a restart of the background service may have lifted that (GitHub
  /// #297): the state is read again.
  void resume() {
    final OnboardingSession? now = state;
    if (now?.step == OnboardingStep.install) {
      unawaited(_tick());
    } else if (now?.step == OnboardingStep.isolation && now!.levelBlocked) {
      unawaited(_readLevelAgain());
    }
  }

  /// Reads whether the removed level still holds the isolation screen; a
  /// refused read leaves it as it is.
  Future<void> _readLevelAgain() async {
    final OnboardingStatus? status;
    try {
      status = await _client.onboarding(OnboardingOp.status(null));
    } on DaemonException {
      return;
    }
    if (status == null || !ref.mounted) {
      return;
    }
    _update((OnboardingSession s) => s.copyWith(status: status));
    if (state?.step == OnboardingStep.isolation) {
      _show(OnboardingStep.isolation);
    }
  }

  void _show(OnboardingStep step) {
    final OnboardingSession? now = state;
    if (now == null) {
      return;
    }
    _stop();
    state = now.copyWith(
      step: step,
      clearRefusal: true,
      // Warum hier neu gewählt wird, solange die entfallene Stufe in der
      // Konfiguration steht (GitHub #297).
      refusal: step == OnboardingStep.isolation
          ? now.status.removedLevel
          : null,
    );
    if (step == OnboardingStep.install) {
      unawaited(_tick());
    }
  }

  void _update(OnboardingSession Function(OnboardingSession) change) {
    final OnboardingSession? now = state;
    if (ref.mounted && now != null) {
      state = change(now);
    }
  }

  /// Screen 2 on to 3: the agents measured against the chosen level.
  Future<void> _measure() async {
    final OnboardingSession now = state!;
    state = now.copyWith(busy: true, clearRefusal: true);
    try {
      requireLive(ref);
      final OnboardingStatus? status = await _client.onboarding(
        OnboardingOp.status(now.chosenLevel),
      );
      _update(
        (OnboardingSession s) => s.copyWith(
          status: status ?? s.status,
          busy: false,
          step: OnboardingStep.agents,
        ),
      );
    } on DaemonException catch (error) {
      _update(
        (OnboardingSession s) =>
            s.copyWith(busy: false, refusal: error.diagnostic),
      );
    }
  }

  /// Screen 3 on: `Agents(set_source)` for every chosen agent, then the
  /// installs, or `finish` when no agent was chosen.
  Future<void> _writeSources() async {
    final OnboardingSession now = state!;
    final List<OnboardingAgent> chosen = now.view.chosenAgents;
    state = now.copyWith(busy: true, clearRefusal: true);
    try {
      requireLive(ref);
      for (final OnboardingAgent agent in chosen) {
        await _client.agents(
          AgentsOp.setSource(agent.id, agentSourceValue(agent)),
        );
      }
    } on DaemonException catch (error) {
      _update(
        (OnboardingSession s) =>
            s.copyWith(busy: false, refusal: error.diagnostic),
      );
      return;
    }
    if (!ref.mounted) {
      return;
    }
    _update((OnboardingSession s) => s.copyWith(busy: false));
    final IsolationLevel? level = now.chosenLevel;
    if (chosen.isEmpty && level != null) {
      await _finish(level);
      return;
    }
    _show(OnboardingStep.install);
  }

  /// `finish` with [level]; taken, the ready screen, refused, screen 2 with
  /// the reason. True when taken.
  ///
  /// [chosen] is false for "Skip", which takes the level of today: the
  /// background service then never replaces the removed isolation level.
  Future<bool> _finish(IsolationLevel level, {bool chosen = true}) async {
    final OnboardingSession now = state!;
    _stop();
    state = now.copyWith(busy: true, clearRefusal: true);
    try {
      requireLive(ref);
      final OnboardingStatus? status = await _client.onboarding(
        OnboardingOp.finish(level, chosen: chosen),
      );
      if (!ref.mounted) {
        return true;
      }
      ref.invalidate(onboardingStatusProvider);
      _update(
        (OnboardingSession s) => s.copyWith(
          status: status ?? s.status,
          busy: false,
          finished: true,
          step: OnboardingStep.ready,
        ),
      );
      return true;
    } on DaemonException catch (error) {
      _update(
        (OnboardingSession s) => s.copyWith(
          busy: false,
          step: OnboardingStep.isolation,
          refusal: error.diagnostic,
        ),
      );
      return false;
    }
  }

  /// Reads the state once, starts the next run when none goes, and reads
  /// again in [onboardingPollInterval] while one goes. Stops on another
  /// screen, without a connection and on a refusal of the read. A call
  /// while a read goes asks for one more read after it instead of a second
  /// one beside it. [light] is the poll of [_schedule]: the light form;
  /// every other read is the full one.
  Future<void> _tick({bool light = false}) async {
    if (_ticking) {
      _againLight = _tickAgain ? _againLight && light : light;
      _tickAgain = true;
      return;
    }
    _ticking = true;
    try {
      bool read = light;
      do {
        _tickAgain = false;
        _againLight = true;
        await _readOnce(light: read);
        read = _againLight;
      } while (_tickAgain && ref.mounted);
    } finally {
      _ticking = false;
    }
  }

  /// One read; a light one that finds no run going any more reads the
  /// full form at once, since a run ended or never began.
  Future<void> _readOnce({required bool light}) async {
    _stop();
    final OnboardingSession? before = state;
    if (before == null ||
        before.step != OnboardingStep.install ||
        !ref.read(linkLiveProvider)) {
      return;
    }
    OnboardingStatus? status;
    try {
      status = await _client.onboarding(
        light
            ? OnboardingOp.poll(before.chosenLevel)
            : OnboardingOp.status(before.chosenLevel),
      );
    } on DaemonException {
      return;
    }
    if (light && status != null && !anyRunGoing(status) && ref.mounted) {
      try {
        status =
            await _client.onboarding(OnboardingOp.status(before.chosenLevel)) ??
            status;
      } on DaemonException {
        // Die leichte Antwort gilt dann: Sie trägt die Agenten und ihre
        // Läufe so frisch wie die volle, nur die Stufen sind gemerkt.
      }
    }
    if (!ref.mounted) {
      return;
    }
    final OnboardingSession? now = state;
    if (status == null || now == null || now.step != OnboardingStep.install) {
      return;
    }
    final OnboardingSession read = _checked(
      polled: light,
      now.copyWith(
        status: status,
        failures: _stillFailed(now.failures, status),
        retry: _stillToRetry(now.retry, now.started, status),
      ),
    );
    state = read;
    final OnboardingRun? run = nextRun(read);
    if (run != null) {
      await _start(run);
      return;
    }
    if (anyRunGoing(status, except: read.later)) {
      _schedule();
    }
  }

  /// [session] after a read (GitHub #264): a refused hand-over is gone once
  /// its run is, and a code still being checked counts one more poll
  /// ([polled]) while its run goes; after [signInCheckReads] such polls the
  /// code was not taken. A rejection the run counted after the hand-over
  /// is the agent's answer at once (GitHub #268). A new
  /// sign-in in `starting` waits until a read shows it running, or until
  /// [signInStartReads] reads have passed.
  static OnboardingSession _checked(
    OnboardingSession session, {
    required bool polled,
  }) {
    final OnboardingStatus status = session.status;
    bool running(String agent) {
      final AgentMaintenance? run = runOf(status, agent);
      return run != null && run.running && run.task == AgentRunTask.login;
    }

    // Eine Ablehnung, die der Lauf nach der Übergabe ausgab, auch wenn er
    // seitdem endete: Sein letzter Stand behält den Zähler (GitHub #268).
    bool rejectedSince(String agent) {
      final AgentMaintenance? run = runOf(status, agent);
      return run != null &&
          run.task == AgentRunTask.login &&
          (run.signInRejection?.count ?? 0) >
              (session.rejectionCounts[agent] ?? 0);
    }

    final Map<String, int> reads = <String, int>{
      for (final MapEntry<String, int> entry in session.checkReads.entries)
        if (session.handOvers[entry.key] == OnboardingHandOver.checking)
          entry.key: running(entry.key) && polled
              ? entry.value + 1
              : entry.value,
    };
    return session.copyWith(
      // Erst eine Lesung, die den neuen Lauf zeigt, beendet das Warten,
      // höchstens nach [signInStartReads] Lesungen.
      starting: <String, int>{
        for (final MapEntry<String, int> entry in session.starting.entries)
          if (!running(entry.key) && entry.value + 1 < signInStartReads)
            entry.key: entry.value + 1,
      },
      handOverRefusals: <String, Diagnostic>{
        for (final MapEntry<String, Diagnostic> entry
            in session.handOverRefusals.entries)
          if (running(entry.key)) entry.key: entry.value,
      },
      handOvers: <String, OnboardingHandOver>{
        for (final MapEntry<String, OnboardingHandOver> entry
            in session.handOvers.entries)
          entry.key: switch (entry.value) {
            // Der Agent lehnte den übergebenen Code ab (GitHub #268): Der
            // Zähler des Laufs stieg seit der Übergabe.
            OnboardingHandOver.checking when rejectedSince(entry.key) =>
              OnboardingHandOver.rejected,
            OnboardingHandOver.checking
                when (reads[entry.key] ?? 0) >= signInCheckReads &&
                    running(entry.key) =>
              OnboardingHandOver.notTaken,
            final OnboardingHandOver other => other,
          },
      },
      checkReads: reads,
    );
  }

  /// The refusals of this flow the answer has not overtaken: a refusal
  /// whose agent now has a run going or a stored sign-in is gone.
  static Map<String, Diagnostic> _stillFailed(
    Map<String, Diagnostic> failures,
    OnboardingStatus status,
  ) => <String, Diagnostic>{
    for (final MapEntry<String, Diagnostic> entry in failures.entries)
      if (!_overtaken(status, entry.key)) entry.key: entry.value,
  };

  /// The agents of "Try again" whose new run was not sent yet: the answer
  /// still shows the failed run, and no run of the agent is in `started`.
  /// [retry] clears the runs of its agent from `started`, so a run there is
  /// the new one, and this read came after its start, since the reads and
  /// the starts go one after another ([_tick]). Any other "Try again" (a
  /// refusal without a failed run) is done with the first read.
  static Set<String> _stillToRetry(
    Set<String> retry,
    Set<String> started,
    OnboardingStatus status,
  ) => <String>{
    for (final String agent in retry)
      if (runOf(status, agent) case final AgentMaintenance last
          when !last.running &&
              last.state == AgentRunState.failed &&
              !started.any((String key) => key.endsWith(':$agent')))
        agent,
  };

  static bool _overtaken(OnboardingStatus status, String agent) {
    final OnboardingAgentState? answer = status.agents
        .where((OnboardingAgentState entry) => entry.agent == agent)
        .firstOrNull;
    return (answer?.maintenance?.running ?? false) ||
        (answer?.signedIn ?? false);
  }

  /// Sends [run]; a refusal stands at its row. A lost connection and a run
  /// of another agent that still goes are no refusal: the run is not
  /// counted as started, and the next read starts it.
  Future<void> _start(OnboardingRun run) async {
    final String key = runKey(run);
    _update(
      (OnboardingSession s) => s.copyWith(started: <String>{...s.started, key}),
    );
    bool wait = true;
    try {
      requireLive(ref);
      await _client.agents(switch (run.kind) {
        AgentsOpKind.login => AgentsOp.login(run.agent),
        _ => AgentsOp.install(run.agent),
      });
      if (run.kind == AgentsOpKind.login) {
        // Bis zur nächsten Lesung zeigt die Antwort noch den beendeten
        // Lauf; die Zeile wartet so lange (GitHub #264).
        _update(
          (OnboardingSession s) => s.copyWith(
            relogin: <String>{...s.relogin}..remove(run.agent),
            starting: s.relogin.contains(run.agent)
                ? <String, int>{...s.starting, run.agent: 0}
                : null,
          ),
        );
      }
    } on DaemonException catch (error) {
      final Diagnostic finding = error.diagnostic;
      if (connectionLost(finding) || finding.code == _secondStartRefused) {
        _update(
          (OnboardingSession s) =>
              s.copyWith(started: <String>{...s.started}..remove(key)),
        );
        // Ohne Verbindung liest erst das Wiederverbinden neu ([resume]).
        wait = !connectionLost(finding);
      } else {
        _update(
          (OnboardingSession s) => s.copyWith(
            failures: <String, Diagnostic>{...s.failures, run.agent: finding},
          ),
        );
      }
    }
    if (wait && ref.mounted && state?.step == OnboardingStep.install) {
      _schedule();
    }
  }

  void _schedule() {
    _poll?.cancel();
    _poll = Timer(onboardingPollInterval, () => unawaited(_tick(light: true)));
  }

  void _stop() {
    _poll?.cancel();
    _poll = null;
  }
}
