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
/// **The chosen agent is the preset of new projects** (GitHub #344). When the
/// first run ends through the person's choice, `agent.adapter` is written
/// with `SetConfig` once, and only while no level sets it
/// ([OnboardingController._presetAgent]).
///
/// **No answer is no refusal** (GitHub #274). A background service that is
/// busy, restarting or gone for a while never moves the flow and never loses
/// a choice: each step asks again until it is answered, the reading of the
/// runs goes on, and the screen says after [onboardingLateAfter] that it
/// waits. Only what the background service refuses changes the screen.
///
/// While a run goes, the state is read again at most once a second, and
/// only while the install screen or the ready screen shows and the
/// connection stands; a reconnect picks the running run up from the answer
/// ([resume]). These
/// reads use the light form ([OnboardingOp.poll], GitHub #237), which
/// searches no sandbox backend; the full form is read when the install
/// screen shows and once after a run ended, so the kept levels hide no
/// change.
library;

import 'dart:async';
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/domain/domain.dart';
import '../../core/ipc/client_providers.dart';
import '../../core/ipc/config_providers.dart';
import '../../core/ipc/connection.dart';
import '../../core/ipc/daemon_client.dart';
import '../../core/ipc/onboarding_provider.dart';
import '../../core/ipc/run_terminal_input.dart';
import '../../core/ui/agents/login_url_opener.dart';
import '../../core/ui/isolation_level_cards.dart';
import '../../core/ui_state/ui_state_file.dart';
import 'cold_welcome.dart';
import 'onboarding_memory.dart';
import 'onboarding_preset.dart';
import 'onboarding_queue.dart';
import 'onboarding_runs.dart';
import 'onboarding_session.dart';
import 'onboarding_status_view.dart';
import 'onboarding_view.dart';

/// How often the install screen reads the state while a run goes.
const Duration onboardingPollInterval = Duration(seconds: 1);

/// How soon a read of the runs the background service refused is tried again.
const Duration onboardingRefusedInterval = Duration(seconds: 5);

/// How long a call may take before the screen says that it waits for the
/// background service.
const Duration onboardingLateAfter = Duration(seconds: 3);

/// The walk through the flow; null while the flow does not show.
final NotifierProvider<OnboardingController, OnboardingSession?>
onboardingControllerProvider =
    NotifierProvider.autoDispose<OnboardingController, OnboardingSession?>(
      OnboardingController.new,
    );

/// Whether the flow stands in the window.
final Provider<bool> onboardingShownProvider = Provider.autoDispose<bool>(
  (Ref ref) => ref.watch(
    onboardingControllerProvider.select(
      (OnboardingSession? session) => session != null,
    ),
  ),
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

  /// Counts up when the person leaves a step that still waits, so that its
  /// late answer changes nothing any more.
  int _walk = 0;

  /// The calls that run, and of them those that take longer than
  /// [onboardingLateAfter].
  final Set<_Wait> _waits = <_Wait>{};
  final Set<_Wait> _late = <_Wait>{};

  /// The wait of the reads, from the first one without an answer to the next
  /// that has one.
  _Wait? _reading;

  /// The pauses before a step is sent again.
  final Set<Completer<void>> _pauses = <Completer<void>>{};

  /// The agents whose new sign-in was sent and not answered: a run a read
  /// shows afterwards is the new one.
  final Set<String> _unheard = <String>{};

  /// The run the flow waits for: the one last seen going or last started.
  /// [InstallQueue] takes it over with the installs.
  AwaitedRun _awaited = AwaitedRun();

  /// The level the background service refused last with `finish`.
  IsolationLevel? _refusedLevel;

  /// "Skip" goes: the person chose no agents then.
  bool _skipping = false;

  /// The person ended the first run, and no preset stands yet: the agent
  /// that gets ready next, or the one chosen from the ready screen, becomes
  /// it (GitHub #344).
  bool _presetOpen = false;

  /// What the file holds, to write it only when it changes.
  Object? _kept;

  @override
  OnboardingSession? build() {
    ref.onDispose(() {
      _stop();
      for (final _Wait wait in _waits) {
        wait.cancel();
      }
      _wake();
    });
    listenSelf((_, OnboardingSession? now) {
      if (now != null) {
        _remember(now);
      }
    });
    return null;
  }

  void _remember(OnboardingSession now) {
    final Map<String, Object?> walk = rememberWalk(now, skipped: _skipping);
    final String written = jsonEncode(walk);
    if (written != _kept) {
      _kept = written;
      ref.read(uiStateFileProvider).setValue(onboardingWalkKey, walk);
    }
  }

  DaemonClient get _client => ref.read(daemonClientProvider);

  /// The walk that starts with [status]: where the last one stopped, with
  /// its choices, otherwise screen 1 ([resumeWalk]), or the one after it when
  /// "Set up" was pressed before the service ran ([choice], GitHub #317).
  OnboardingSession first(OnboardingStatus status, {ColdChoice? choice}) {
    final OnboardingSession session = resumeWalk(
      status,
      ref.read(uiStateFileProvider).read()[onboardingWalkKey],
    );
    return choice == ColdChoice.setUp && session.step == OnboardingStep.welcome
        ? session.copyWith(step: OnboardingStep.isolation)
        : session;
  }

  /// Starts the walk with [status]; a walk that goes on stays.
  void begin(OnboardingStatus status, {ColdChoice? choice}) {
    if (state != null) {
      return;
    }
    final OnboardingSession now = first(status, choice: choice);
    final bool installs = _installsBefore();
    _awaited = AwaitedRun()..follow(status);
    _presetOpen = false;
    state = now;
    if (choice == ColdChoice.skip) {
      unawaited(skip());
      return;
    }
    if (now.step == OnboardingStep.agents) {
      // [status] misst die Agenten an keiner Stufe; dieser Bildschirm schon.
      unawaited(_measure(installs: installs));
    } else if (_polls(now)) {
      unawaited(_tick());
    }
  }

  /// Whether the walk before stopped on the install screen.
  bool _installsBefore() {
    final Object? stored = ref
        .read(uiStateFileProvider)
        .read()[onboardingWalkKey];
    return stored is Map && stored['step'] == OnboardingStep.install.name;
  }

  /// "Continue without setup": the start window for this run of the app,
  /// without `finish` and without any other write. The flow shows again at
  /// the next start of the app while `finished` stays empty.
  void continueWithout() {
    if (state == null) {
      return;
    }
    _abandon();
    _stop();
    ref.read(onboardingDeferredProvider.notifier).defer();
    state = null;
  }

  /// Ends the walk; the gate shows the start window. The installs still
  /// waiting go on in [InstallQueue], and so does a preset still open, unless
  /// the person skipped the flow.
  void leave() {
    final OnboardingSession? now = state;
    if (now != null && now.finished && !_skipping) {
      ref
          .read(installQueueProvider.notifier)
          .take(
            installsLeft(now),
            after: _awaited,
            preset: _presetOpen ? now : null,
          );
    }
    _abandon();
    _stop();
    state = null;
    ref.invalidate(onboardingStatusProvider);
  }

  /// Welcome: "Set up".
  void setUp() => _show(OnboardingStep.isolation);

  /// The screen before; on screen 4 the reading stops. It also leaves a step
  /// that still waits for its answer (GitHub #274).
  void back() {
    final OnboardingSession? now = state;
    if (now == null) {
      return;
    }
    final OnboardingStep? before = switch (now.step) {
      OnboardingStep.welcome => null,
      OnboardingStep.isolation => OnboardingStep.welcome,
      // Von dort aus gewählt ([chooseAgents]): zurück an das Ende, das steht.
      OnboardingStep.agents =>
        now.finished ? OnboardingStep.ready : OnboardingStep.isolation,
      OnboardingStep.install => OnboardingStep.agents,
      // Nach `finish` gibt es kein Zurück: der Weg geht in das Startfenster.
      OnboardingStep.ready => now.finished ? null : OnboardingStep.install,
    };
    if (before == null) {
      return;
    }
    _abandon();
    if (before == OnboardingStep.ready) {
      unawaited(_endAgain());
    } else {
      _show(before);
    }
  }

  /// Whether the flow asks before the window closes (GitHub #274): once,
  /// and only while an agent is being installed or waits for it. A second
  /// press closes.
  bool askBeforeClose() {
    final OnboardingSession? now = state;
    if (now == null || now.closing || !_polls(now)) {
      return false;
    }
    final bool open = _installsOpen(now);
    if (open) {
      state = now.copyWith(closing: true);
    }
    return open;
  }

  static bool _installsOpen(OnboardingSession now) =>
      now.view.installing != null || now.view.installsFollow;

  /// "Keep open" on that question.
  void stayOpen() =>
      _update((OnboardingSession s) => s.copyWith(closing: false));

  /// "Choose an agent" on the ready screen of a walk without one (GitHub
  /// #325): the agents once more, and from there the installs as usual.
  void chooseAgents() {
    if (state?.finished ?? false) {
      _show(OnboardingStep.agents);
    }
  }

  /// "Continue installing" after the app was opened again (GitHub #274) or a
  /// run was cancelled elsewhere (GitHub #325): what waited for a click starts
  /// now, one after another.
  void continueInstalling() {
    _update((OnboardingSession s) => s.copyWith(held: const <String>{}));
    unawaited(_tick());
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
    _skipping = true;
    final bool taken = await _finish(
      todayLevel(now.status.backends),
      chosen: false,
    );
    if (taken && ref.mounted) {
      leave();
    }
    _skipping = false;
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
          await _endAgain();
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
      final _Answer<void>? taken = await _patient(
        () => _client.setConfig(FormKeys.agentsAutoUpdate, mode.wire),
      );
      _update(
        (OnboardingSession s) => s.copyWith(
          updates: taken == null ? null : mode,
          updatesWriting: false,
        ),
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
      interrupted: <String>{...now.interrupted}..remove(agent),
      held: <String>{...now.held}..remove(agent),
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
      interrupted: <String>{...now.interrupted}..remove(agent),
      held: <String>{...now.held}..remove(agent),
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
        await _heard(() => _client.agents(AgentsOp.cancel(agent)));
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

  /// "Sign in later" on the open sign-in of [agent]: the row stands as put off,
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
        await _heard(() => _client.agents(AgentsOp.cancel(agent)));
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
    final int walk = _walk;
    final int? base = await _rejectionsSoFar(now, agent, run);
    // Die Lesung kann gedauert haben: Der Code geht nur an den Lauf, für den
    // er eingefügt wurde, und nur, solange die Person ihn noch will.
    final OnboardingSession? then = ref.mounted ? state : null;
    if (then == null || walk != _walk || then.later.contains(agent)) {
      return false;
    }
    if (base == null) {
      _lost(agent);
      return false;
    }
    try {
      await _heard(
        () => run.callbackPaste
            ? _client.agents(AgentsOp.deliverCallback(agent, value.trim()))
            : typeIntoRun(_client, run.sandboxId, value),
      );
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
  /// read fails, null when it shows that [run] goes no more.
  Future<int?> _rejectionsSoFar(
    OnboardingSession now,
    String agent,
    AgentMaintenance run,
  ) async {
    final int known = run.signInRejection?.count ?? 0;
    try {
      final OnboardingStatus? fresh = await _heard(
        () => _client.onboarding(OnboardingOp.poll(now.chosenLevel)),
      );
      if (fresh == null) {
        return known;
      }
      final AgentMaintenance? current = runOf(fresh, agent);
      if (current == null ||
          !current.running ||
          current.task != AgentRunTask.login ||
          current.sandboxId != run.sandboxId) {
        return null;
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
      final _Answer<LlmKeyStatus>? stored = await _patient(
        () => _client.setAgentKey(agent, key),
        still: () => !(state?.later.contains(agent) ?? true),
      );
      if (stored == null) {
        return false;
      }
      _update(
        (OnboardingSession s) => s.copyWith(
          keyNotes: <String, List<Diagnostic>>{
            ...s.keyNotes,
            agent: stored.value.diagnostics,
          },
        ),
      );
    } on DaemonException catch (error) {
      _update(
        (OnboardingSession s) => s.copyWith(
          failures: <String, Diagnostic>{
            ...s.failures,
            agent: error.diagnostic,
          },
        ),
      );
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

  /// Picks the walk up after a reconnect: a step that waits is sent again at
  /// once, and on the install screen the running run comes from the answer. On the isolation screen, while the removed level holds
  /// it, a restart of the background service may have lifted that (GitHub
  /// #297): the state is read again.
  void resume() {
    _wake();
    final OnboardingSession? now = state;
    if (now != null && _polls(now)) {
      unawaited(_tick());
    } else if (now?.step == OnboardingStep.isolation && now!.levelBlocked) {
      unawaited(_readLevelAgain());
    }
  }

  /// The window came back to the front (GitHub #274): the person may have
  /// installed or signed in an agent in a terminal, so a screen that shows
  /// the agents reads them again. The same for a refused isolation level
  /// (GitHub #321): the person may have lowered the setting there.
  void look() {
    final OnboardingSession? now = state;
    if (now == null) {
      return;
    }
    if (_polls(now)) {
      unawaited(_tick());
    } else if (_levelRefused(now)) {
      unawaited(_readRefusedLevelAgain());
    }
  }

  static bool _levelRefused(OnboardingSession now) =>
      now.step == OnboardingStep.isolation &&
      !now.busy &&
      !now.levelBlocked &&
      now.refusal?.code == DiagnosticCodes.isolationLevelDoesNotStart;

  /// Reads the levels once more and drops the refusal when the refused level
  /// starts here now and does not lie below the settings any more; "Continue"
  /// then goes on with it. `finish` decides again (ADR-018).
  Future<void> _readRefusedLevelAgain() async {
    final IsolationLevel? refused = _refusedLevel;
    final Diagnostic? refusal = state?.refusal;
    final OnboardingStatus? status;
    try {
      status = await _client.onboarding(OnboardingOp.status(refused));
    } on DaemonException {
      return;
    }
    final OnboardingSession? now = ref.mounted ? state : null;
    if (status == null ||
        now == null ||
        !_levelRefused(now) ||
        !identical(now.refusal, refusal)) {
      return;
    }
    final SandboxBackendList backends = status.backends;
    final bool taken =
        refused != null &&
        status.removedLevel == null &&
        refused.index >= todayLevel(backends).index &&
        IsolationCardFacts.of(backends, refused).available;
    state = now.copyWith(status: status, clearRefusal: taken);
  }

  /// Whether [now] shows a screen that follows the runs.
  static bool _polls(OnboardingSession now) =>
      now.step == OnboardingStep.install ||
      (now.step == OnboardingStep.ready && now.finished);

  /// Reads the state once more after a step the person left before its
  /// answer, so that the screens show what the background service did.
  Future<void> _readAgain() async {
    if (!ref.mounted || state == null) {
      return;
    }
    try {
      final _Answer<OnboardingStatus?>? answer = await _patient(
        () => _client.onboarding(OnboardingOp.status(state?.chosenLevel)),
      );
      _update((OnboardingSession s) => s.copyWith(status: answer?.value));
    } on DaemonException {
      // Abgelehnt: Der alte Stand bleibt, der nächste Schritt liest neu.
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
    if (_polls(state!)) {
      unawaited(_tick());
    }
  }

  /// Gives up what the current step waits for.
  void _abandon() {
    _walk++;
    for (final _Wait wait in _waits.toList()) {
      wait.end();
    }
    _reading = null;
    _wake();
    _update((OnboardingSession s) => s.copyWith(busy: false));
  }

  /// Ends every pause of [_patient].
  void _wake() {
    for (final Completer<void> pause in _pauses.toList()) {
      if (!pause.isCompleted) {
        pause.complete();
      }
    }
  }

  /// Starts to count the time of a call.
  _Wait _wait() {
    final _Wait wait = _Wait(_heardLate);
    _waits.add(wait);
    return wait;
  }

  void _heardLate(_Wait wait, _WaitState now) {
    if (now == _WaitState.late) {
      _late.add(wait);
    } else {
      _late.remove(wait);
      _waits.remove(wait);
    }
    final bool waiting = _late.isNotEmpty;
    if (ref.mounted && state != null && state!.waiting != waiting) {
      _update((OnboardingSession s) => s.copyWith(waiting: waiting));
    }
  }

  /// [call] once, with the word that it waits when the answer takes long.
  Future<T> _heard<T>(Future<T> Function() call) async {
    final _Wait wait = _wait();
    try {
      requireLive(ref);
      return await call();
    } finally {
      wait.end();
    }
  }

  /// The answer of [call], sent again until there is one (GitHub #274). Only
  /// for calls that change nothing when they arrive twice. A refusal is
  /// thrown; null means that the person left the step meanwhile, or that
  /// [still], asked before every call, says it is not wanted any more.
  Future<_Answer<T>?> _patient<T>(
    Future<T> Function() call, {
    bool Function()? still,
  }) async {
    final int walk = _walk;
    final _Wait wait = _wait();
    try {
      while (ref.mounted && walk == _walk && (still?.call() ?? true)) {
        try {
          requireLive(ref);
          final T value = await call();
          return ref.mounted && walk == _walk ? (value: value) : null;
        } on DaemonException catch (error) {
          if (!ref.mounted || walk != _walk) {
            return null;
          }
          if (!connectionLost(error.diagnostic)) {
            rethrow;
          }
        }
        wait.say();
        final Completer<void> pause = Completer<void>();
        final Timer timer = Timer(onboardingPollInterval, () {
          if (!pause.isCompleted) {
            pause.complete();
          }
        });
        _pauses.add(pause);
        await pause.future;
        _pauses.remove(pause);
        timer.cancel();
      }
      return null;
    } finally {
      wait.end();
    }
  }

  void _update(OnboardingSession Function(OnboardingSession) change) {
    final OnboardingSession? now = state;
    if (ref.mounted && now != null) {
      state = change(now);
    }
  }

  /// Screen 2 on to 3: the agents measured against the chosen level. With
  /// [installs] on to 4 when nothing would start there by itself.
  Future<void> _measure({bool installs = false}) async {
    final OnboardingSession now = state!;
    state = now.copyWith(busy: true, clearRefusal: true);
    try {
      final _Answer<OnboardingStatus?>? answer = await _patient(
        () => _client.onboarding(OnboardingOp.status(now.chosenLevel)),
      );
      if (answer == null) {
        return;
      }
      _update(
        (OnboardingSession s) => s.copyWith(
          status: answer.value ?? s.status,
          busy: false,
          step: OnboardingStep.agents,
        ),
      );
      if (state case final OnboardingSession now
          when installs &&
              nextRun(now.copyWith(step: OnboardingStep.install)) == null) {
        _show(OnboardingStep.install);
      }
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
      for (final OnboardingAgent agent in chosen) {
        final AgentsOp op = AgentsOp.setSource(
          agent.id,
          agentSourceValue(agent),
        );
        if (await _patient(() => _client.agents(op)) == null) {
          return;
        }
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
    // „Installieren und weiter" ist der ausdrückliche Klick (GitHub #325):
    // Nichts wartet mehr auf einen zweiten, und auch eine unterbrochene
    // Installation beginnt neu. Eine gescheiterte bleibt bei „Erneut
    // versuchen", das ihren Grund daneben hat.
    _awaited.clear();
    final int walk = _walk;
    final OnboardingStatus? fresh = await _afterStarts(chosen);
    if (!ref.mounted || walk != _walk) {
      return;
    }
    _update((OnboardingSession s) {
      final OnboardingStatus status = fresh ?? s.status;
      final Set<String> lost = interruptedIn(s, status);
      return s.copyWith(
        busy: false,
        status: status,
        held: const <String>{},
        started: <String>{...s.started}
          ..removeAll(<String>[
            for (final OnboardingAgent agent in chosen)
              if (lost.contains(agent.id))
                runKey((agent: agent.id, kind: AgentsOpKind.install)),
          ]),
        interrupted: <String>{
          for (final String id in lost)
            if (!chosen.any((OnboardingAgent a) => a.id == id && a.willInstall))
              id,
        },
      );
    });
    final IsolationLevel? level = now.chosenLevel;
    if (chosen.isEmpty && now.finished) {
      _show(OnboardingStep.ready);
    } else if (chosen.isEmpty && level != null) {
      await _finish(level);
    } else {
      _show(OnboardingStep.install);
    }
  }

  /// The state after the click when an install of [chosen] was started
  /// before: nobody reads on the screen of the agents, so a run may have been
  /// lost there unseen (GitHub #325). Null when none was, or without an
  /// answer; the install screen then reads by itself.
  Future<OnboardingStatus?> _afterStarts(List<OnboardingAgent> chosen) async {
    final OnboardingSession? now = state;
    if (now == null ||
        !chosen.any(
          (OnboardingAgent agent) => now.started.contains(
            runKey((agent: agent.id, kind: AgentsOpKind.install)),
          ),
        )) {
      return null;
    }
    try {
      return await _client.onboarding(OnboardingOp.status(now.chosenLevel));
    } on DaemonException {
      return null;
    }
  }

  /// Back on the ready screen of a walk that ended, now with the agent the
  /// person chose from there.
  Future<void> _endAgain() async {
    if (_presetOpen) {
      _update((OnboardingSession s) => s.copyWith(busy: true));
      if (!await _presetAgent(state!)) {
        return;
      }
      _update((OnboardingSession s) => s.copyWith(busy: false));
    }
    _show(OnboardingStep.ready);
  }

  /// Makes the agent the person chose in [session] the preset of new projects
  /// (GitHub #344), as [presetOf] names it and [writePreset] writes it. While
  /// none can be named yet, the preset stays open: [_presetLate] writes it,
  /// or [InstallQueue] once the person left. False when the person left the
  /// step; a refusal stands in [OnboardingSession.presetRefusal].
  Future<bool> _presetAgent(OnboardingSession session) async {
    _update((OnboardingSession s) => s.copyWith(clearPresetRefusal: true));
    final String? agent = presetOf(session.view).agent;
    if (agent == null) {
      return true;
    }
    try {
      if (await _patient(() => writePreset(_client, agent)) == null) {
        return false;
      }
      _presetOpen = false;
      ref.invalidate(configProvider);
    } on DaemonException catch (error) {
      _update(
        (OnboardingSession s) => s.copyWith(presetRefusal: error.diagnostic),
      );
    }
    return true;
  }

  /// The preset of a first run that ended while an install still ran: written
  /// when a reading on the ready screen is the first to name an agent.
  Future<void> _presetLate(OnboardingSession before) async {
    final OnboardingSession? now = state;
    if (_presetOpen &&
        now != null &&
        now.finished &&
        now.step == OnboardingStep.ready &&
        presetOf(before.view).agent == null) {
      await _presetAgent(now);
    }
  }

  /// `finish` with [level]; taken, the ready screen, refused, screen 2 with
  /// the reason. True when taken. Without an answer the screen stays, and
  /// `finish` goes out again: a second one changes nothing.
  ///
  /// [chosen] is false for "Skip", which takes the level of today: the
  /// background service then never replaces the removed isolation level.
  Future<bool> _finish(IsolationLevel level, {bool chosen = true}) async {
    final OnboardingSession now = state!;
    _stop();
    // Beim ersten Lauf, und bis der Agent steht: „Zurück" nach einem
    // angenommenen `finish` verliert ihn nicht.
    _presetOpen = chosen && (_presetOpen || now.status.finished == null);
    state = now.copyWith(busy: true, clearRefusal: true);
    try {
      final _Answer<OnboardingStatus?>? answer = await _patient(
        () => _client.onboarding(OnboardingOp.finish(level, chosen: chosen)),
      );
      if (answer == null) {
        // „Zurück", während `finish` unterwegs war: Vielleicht hob es die
        // Stufe schon, und die Karten zeigen, was gilt.
        unawaited(_readAgain());
        return false;
      }
      // Eine Lesung von vor `finish` kennt dessen Stand nicht.
      _walk++;
      ref.invalidate(onboardingStatusProvider);
      // Beim ersten Lauf steht der gewählte Agent, bevor „Bereit" zum ersten
      // Ordner führt; nach einem späteren bleibt, was seitdem gilt.
      if (_presetOpen &&
          !await _presetAgent(now.copyWith(status: answer.value))) {
        unawaited(_readAgain());
        return false;
      }
      _update(
        (OnboardingSession s) =>
            _afterCancel(s, answer.value ?? s.status).copyWith(
              status: answer.value,
              busy: false,
              finished: true,
              step: OnboardingStep.ready,
            ),
      );
      if (chosen) {
        await _goOn();
      }
      return true;
    } on DaemonException catch (error) {
      _refusedLevel = level;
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
  /// screen, without a connection until it is back, and on a refusal of the
  /// read; a read without an answer comes again. A call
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
    if (before == null || !_polls(before) || !ref.read(linkLiveProvider)) {
      return;
    }
    final int walk = _walk;
    final _Wait wait = _reading ??= _wait();
    OnboardingStatus? status;
    try {
      status = await _client.onboarding(
        light
            ? OnboardingOp.poll(before.chosenLevel)
            : OnboardingOp.status(before.chosenLevel),
      );
    } on DaemonException catch (error) {
      if (!ref.mounted) {
        return;
      }
      if (walk != _walk) {
        _schedule();
      } else if (connectionLost(error.diagnostic)) {
        // Keine Antwort: Die Läufe gehen weiter, also auch das Lesen. Ist
        // die Verbindung weg, liest erst das Wiederverbinden ([resume]).
        wait.say();
        _schedule();
      } else {
        // Der Dienst antwortet und lehnt ab, etwa wegen einer eben kaputten
        // `config.toml`: Der Befund steht da, und langsam geht es weiter.
        _heardAgain();
        _update((OnboardingSession s) => s.copyWith(refusal: error.diagnostic));
        _schedule(onboardingRefusedInterval);
      }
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
    if (walk != _walk) {
      _schedule();
      return;
    }
    _heardAgain();
    final OnboardingSession? now = state;
    if (status == null || now == null || !_polls(now)) {
      return;
    }
    final OnboardingStatus fresh = status;
    final Set<String> relogin = <String>{
      for (final String agent in now.relogin)
        if (!(_unheard.contains(agent) && _signingIn(fresh, agent))) agent,
    };
    _unheard.removeWhere((String agent) => !relogin.contains(agent));
    final OnboardingSession read = _checked(
      polled: light,
      _afterCancel(now, fresh).copyWith(
        status: status,
        clearRefusal: true,
        interrupted: interruptedIn(now, fresh),
        relogin: relogin,
        failures: _stillFailed(now.failures, now.status, status),
        retry: _stillToRetry(now.retry, now.started, status),
      ),
    );
    // Ist nichts mehr offen, fragt auch niemand mehr vor dem Schließen.
    state = read.copyWith(closing: read.closing && _installsOpen(read));
    await _goOn();
    await _presetLate(now);
  }

  /// [now] when [fresh] shows that somebody cancelled the run the flow waited
  /// for ([AwaitedRun], GitHub #325): every agent waits for a click. The row
  /// of the cancelled one has its own way on.
  OnboardingSession _afterCancel(
    OnboardingSession now,
    OnboardingStatus fresh,
  ) {
    final Set<String> own = <String>{...now.later, ...now.relogin};
    if (!_awaited.stoppedIn(fresh, except: own)) {
      return now;
    }
    return now.copyWith(
      held: <String>{
        for (final OnboardingAgentState agent in fresh.agents) agent.agent,
      },
    );
  }

  static bool _signingIn(OnboardingStatus status, String agent) {
    final AgentMaintenance? run = runOf(status, agent);
    return run != null && run.running && run.task == AgentRunTask.login;
  }

  void _heardAgain() {
    _reading?.end();
    _reading = null;
  }

  /// Starts the next run of the state, or reads again while one goes.
  Future<void> _goOn() async {
    final OnboardingSession? now = state;
    if (now == null) {
      return;
    }
    final OnboardingRun? run = nextRun(now);
    if (run != null) {
      await _start(run);
    } else if (anyRunGoing(now.status, except: now.later)) {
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
    bool running(String agent) => _signingIn(status, agent);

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
  /// whose agent now has a run going or a stored sign-in is gone, and so is
  /// one of an agent installed since [before], for example in a terminal
  /// (GitHub #274).
  static Map<String, Diagnostic> _stillFailed(
    Map<String, Diagnostic> failures,
    OnboardingStatus before,
    OnboardingStatus status,
  ) => <String, Diagnostic>{
    for (final MapEntry<String, Diagnostic> entry in failures.entries)
      if (!_overtaken(status, entry.key) &&
          (_installed(before, entry.key) || !_installed(status, entry.key)))
        entry.key: entry.value,
  };

  static bool _installed(OnboardingStatus status, String agent) =>
      status.agents.any(
        (OnboardingAgentState entry) =>
            entry.agent == agent && entry.presence == AgentPresence.depot,
      );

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
    return (answer?.maintenance?.running ?? false) || signInDone(answer);
  }

  /// Sends [run]; a refusal stands at its row. A lost connection and a run
  /// of another agent that still goes are no refusal: the run is not
  /// counted as started, and the next read starts it.
  Future<void> _start(OnboardingRun run) async {
    final String key = runKey(run);
    _awaited.expect(run.agent, state!.status);
    _update(
      (OnboardingSession s) => s.copyWith(started: <String>{...s.started, key}),
    );
    try {
      await _heard(
        () => _client.agents(switch (run.kind) {
          AgentsOpKind.login => AgentsOp.login(run.agent),
          _ => AgentsOp.install(run.agent),
        }),
      );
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
      if (!connectionLost(finding)) {
        _awaited.clear();
      }
      if (connectionLost(finding) || finding.code == secondStartRefused) {
        _update(
          (OnboardingSession s) =>
              s.copyWith(started: <String>{...s.started}..remove(key)),
        );
        // Vielleicht läuft er doch: Die nächste Lesung sagt es und startet
        // ihn sonst noch einmal.
        if (connectionLost(finding) && run.kind == AgentsOpKind.login) {
          _unheard.add(run.agent);
        }
      } else {
        _update(
          (OnboardingSession s) => s.copyWith(
            failures: <String, Diagnostic>{...s.failures, run.agent: finding},
          ),
        );
      }
    }
    if (ref.mounted) {
      _schedule();
    }
  }

  /// The next read, a light one after [onboardingPollInterval], the full one
  /// after a longer pause.
  void _schedule([Duration after = onboardingPollInterval]) {
    _poll?.cancel();
    final OnboardingSession? now = state;
    if (now == null || !_polls(now)) {
      return;
    }
    _poll = Timer(
      after,
      () => unawaited(_tick(light: after == onboardingPollInterval)),
    );
  }

  void _stop() {
    _poll?.cancel();
    _poll = null;
  }
}

/// An answer that came, also when it carries nothing.
typedef _Answer<T> = ({T value});

/// The time of one call: reports itself late after [onboardingLateAfter],
/// or at once with [say].
class _Wait {
  _Wait(this._report) {
    _timer = Timer(onboardingLateAfter, say);
  }

  final void Function(_Wait wait, _WaitState now) _report;
  late final Timer _timer;
  _WaitState _state = _WaitState.quiet;

  /// No answer so far.
  void say() {
    if (_state == _WaitState.quiet) {
      _state = _WaitState.late;
      _report(this, _state);
    }
  }

  /// The answer came, or nobody waits for it any more.
  void end() {
    _timer.cancel();
    if (_state != _WaitState.over) {
      _state = _WaitState.over;
      _report(this, _state);
    }
  }

  /// Stops the time without a report.
  void cancel() => _timer.cancel();
}

enum _WaitState { quiet, late, over }
