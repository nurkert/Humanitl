/// One walk through the first-run flow (GitHub #234, O.4 in #86): the last
/// answer of `Onboarding` and what the person chose on top of it.
///
/// The answer stays the truth: where an agent is, whether a run goes, how it
/// ended and whether a sign-in is stored all come from [OnboardingSession.status].
/// The session only adds what the background service cannot know: the
/// screen, the level on the cards, the boxes "Use", the copy of each agent,
/// the sign-ins put off, the agents skipped and the keys stored in this
/// flow. [OnboardingSession.view]
/// lays the one over the other for the screens.
library;

import 'package:flutter/foundation.dart';

import '../../core/domain/domain.dart';
import 'onboarding_runs.dart';
import 'onboarding_status_view.dart';
import 'onboarding_view.dart';

/// Where the hand-over of a pasted code stands for one agent (GitHub #264).
enum OnboardingHandOver {
  /// The code went to the running sign-in; the flow waits for the answer.
  checking,

  /// The sign-in still ran [signInCheckReads] polls after the hand-over
  /// and nothing was stored: the agent did not take the code and asks
  /// again.
  notTaken,

  /// The sign-in run had ended when the code was to be sent; nothing was
  /// sent.
  lost,

  /// The agent rejected the code (GitHub #268): the run's rejection counted
  /// up after the hand-over, and the open sign-in names its reason with the
  /// next step.
  rejected,
}

/// How many reads after the start of a new sign-in the row waits for the
/// answer to show it running, before the run that ended shows again.
const int signInStartReads = 5;

/// How many polls of the state the flow waits after a hand-over, while the
/// sign-in still runs, before it says the code was not taken. Only the
/// polls count, which come once a second (`onboardingPollInterval`); a read
/// in between for another cause does not shorten the wait.
const int signInCheckReads = 20;

/// The state of one walk through the flow.
@immutable
final class OnboardingSession {
  /// Creates the session.
  const OnboardingSession({
    required this.status,
    this.step = OnboardingStep.welcome,
    this.level,
    this.uses = const <String, bool>{},
    this.sources = const <String, OnboardingAgentSource>{},
    this.later = const <String>{},
    this.keyStored = const <String>{},
    this.keyNotes = const <String, List<Diagnostic>>{},
    this.started = const <String>{},
    this.retry = const <String>{},
    this.skipped = const <String>{},
    this.failures = const <String, Diagnostic>{},
    this.handOvers = const <String, OnboardingHandOver>{},
    this.checkReads = const <String, int>{},
    this.rejectionCounts = const <String, int>{},
    this.handOverRefusals = const <String, Diagnostic>{},
    this.relogin = const <String>{},
    this.starting = const <String, int>{},
    this.interrupted = const <String>{},
    this.held = const <String>{},
    this.refusal,
    this.busy = false,
    this.waiting = false,
    this.closing = false,
    this.finished = false,
    this.updates,
    this.updatesWriting = false,
    this.updatesRefusal,
    this.presetRefusal,
  });

  /// The last answer of `Onboarding`.
  final OnboardingStatus status;

  /// The screen.
  final OnboardingStep step;

  /// The level the person chose on the cards; null keeps the one the
  /// answer presets (`onboardingViewOf`).
  final IsolationLevel? level;

  /// The boxes "Use" the person changed, by agent id.
  final Map<String, bool> uses;

  /// The copies the person chose, by agent id.
  final Map<String, OnboardingAgentSource> sources;

  /// The agents whose sign-in the person put off.
  final Set<String> later;

  /// The agents whose API key `LlmKey` stored in this flow.
  final Set<String> keyStored;

  /// What the background service said when it stored the key of an agent,
  /// by agent id: that it lies in a file, and why (GitHub #334).
  final Map<String, List<Diagnostic>> keyNotes;

  /// The runs this flow started, as `<task>:<agent>`, so that a run that
  /// ended is not started a second time without "Try again".
  final Set<String> started;

  /// The agents whose failed run the person asked to try again; the next
  /// run of each starts as soon as no other run goes. An agent stays here
  /// until the first read after that start, and its row shows as waiting
  /// meanwhile, never as failed: no second "Try again" and no "Skip this
  /// agent" while the new run is being started (GitHub #229).
  final Set<String> retry;

  /// The agents whose failed row the person skipped ("Skip this agent",
  /// GitHub #229): they left the selection of this run. Ticking the box
  /// "Use" again takes an agent back.
  final Set<String> skipped;

  /// What the background service refused for one agent in this flow: an
  /// install or sign-in it did not start, a key it did not store. The row
  /// shows it like a failed run.
  final Map<String, Diagnostic> failures;

  /// Where the hand-over of a pasted code stands, by agent (GitHub #264).
  /// An entry stays until the person starts a new sign-in, so that the row
  /// of a run that ended can say whether a code had reached it.
  final Map<String, OnboardingHandOver> handOvers;

  /// The reads since the hand-over of each agent in
  /// [OnboardingHandOver.checking] while its sign-in still ran.
  final Map<String, int> checkReads;

  /// The count of the run's rejections at the last hand-over of each agent
  /// (GitHub #268): a higher count in a later answer is a rejection of the
  /// code handed over.
  final Map<String, int> rejectionCounts;

  /// Why a pasted code could not be handed over to a sign-in that still
  /// runs: a second writer, a callback the run does not take. The open
  /// sign-in shows it under its field, which keeps the code.
  final Map<String, Diagnostic> handOverRefusals;

  /// The agents whose ended sign-in the person asked to start again
  /// ("Sign in again", GitHub #264); the next read starts the new run, and
  /// the row waits meanwhile.
  final Set<String> relogin;

  /// The agents of [relogin] whose new sign-in run was sent and not seen
  /// running yet, with the reads since: the answer may still show the run
  /// that ended, and the row waits until a read shows the new one or
  /// [signInStartReads] reads have passed.
  final Map<String, int> starting;

  /// The agents whose install or sign-in this flow started and the answer
  /// knows no more, without a result ([interruptedIn], GitHub #274). They
  /// start again only on a click.
  final Set<String> interrupted;

  /// The agents nothing is started for until a click: every one of a walk
  /// that opening the app took up beside a running install (GitHub #274),
  /// or whose run somebody cancelled outside the flow (GitHub #325).
  final Set<String> held;

  /// Why the background service refused the last step, or the last read of
  /// the runs.
  final Diagnostic? refusal;

  /// True while a step waits for the background service.
  final bool busy;

  /// True while the background service has not answered for a while
  /// (GitHub #274): the flow stays where it is and says so.
  final bool waiting;

  /// True while the flow asks whether to close the app although agents are
  /// still being installed (GitHub #274).
  final bool closing;

  /// True once `finish` was taken: the flow then never sends it again.
  final bool finished;

  /// The value of `agents.auto_update` the person chose on the ready
  /// screen and the background service took (GitHub #223); null while the
  /// answer's value stands.
  final AgentUpdatesMode? updates;

  /// True while that choice is being written.
  final bool updatesWriting;

  /// Why the background service refused the last choice.
  final Diagnostic? updatesRefusal;

  /// Why the background service refused the agent for new projects (GitHub
  /// #344). It stands on the ready screen until a later try, whatever the
  /// readings there find; they clear [refusal].
  final Diagnostic? presetRefusal;

  /// The level the flow goes on with: after `finish` the one the
  /// background service took (it may be higher than the chosen one, never
  /// lower), before it the chosen one, else the preset.
  IsolationLevel? get chosenLevel =>
      (finished ? status.finished?.level : null) ??
      level ??
      status.finished?.level ??
      status.recommended;

  /// A copy with the given parts replaced; [clearRefusal] drops the
  /// refusal.
  OnboardingSession copyWith({
    OnboardingStatus? status,
    OnboardingStep? step,
    IsolationLevel? level,
    Map<String, bool>? uses,
    Map<String, OnboardingAgentSource>? sources,
    Set<String>? later,
    Set<String>? keyStored,
    Map<String, List<Diagnostic>>? keyNotes,
    Set<String>? started,
    Set<String>? retry,
    Set<String>? skipped,
    Map<String, Diagnostic>? failures,
    Map<String, OnboardingHandOver>? handOvers,
    Map<String, int>? checkReads,
    Map<String, int>? rejectionCounts,
    Map<String, Diagnostic>? handOverRefusals,
    Set<String>? relogin,
    Map<String, int>? starting,
    Set<String>? interrupted,
    Set<String>? held,
    Diagnostic? refusal,
    bool clearRefusal = false,
    bool? busy,
    bool? waiting,
    bool? closing,
    bool? finished,
    AgentUpdatesMode? updates,
    bool? updatesWriting,
    Diagnostic? updatesRefusal,
    bool clearUpdatesRefusal = false,
    Diagnostic? presetRefusal,
    bool clearPresetRefusal = false,
  }) => OnboardingSession(
    status: status ?? this.status,
    step: step ?? this.step,
    level: level ?? this.level,
    uses: uses ?? this.uses,
    sources: sources ?? this.sources,
    later: later ?? this.later,
    keyStored: keyStored ?? this.keyStored,
    keyNotes: keyNotes ?? this.keyNotes,
    started: started ?? this.started,
    retry: retry ?? this.retry,
    skipped: skipped ?? this.skipped,
    failures: failures ?? this.failures,
    handOvers: handOvers ?? this.handOvers,
    checkReads: checkReads ?? this.checkReads,
    rejectionCounts: rejectionCounts ?? this.rejectionCounts,
    handOverRefusals: handOverRefusals ?? this.handOverRefusals,
    relogin: relogin ?? this.relogin,
    starting: starting ?? this.starting,
    interrupted: interrupted ?? this.interrupted,
    held: held ?? this.held,
    refusal: refusal ?? (clearRefusal ? null : this.refusal),
    busy: busy ?? this.busy,
    waiting: waiting ?? this.waiting,
    closing: closing ?? this.closing,
    finished: finished ?? this.finished,
    updates: updates ?? this.updates,
    updatesWriting: updatesWriting ?? this.updatesWriting,
    updatesRefusal: clearUpdatesRefusal
        ? null
        : (updatesRefusal ?? this.updatesRefusal),
    presetRefusal: clearPresetRefusal
        ? null
        : (presetRefusal ?? this.presetRefusal),
  );

  /// True while no level chosen here can replace the removed one (GitHub
  /// #297): its finding offers another step than a setting, so `finish`
  /// would refuse every choice.
  bool get levelBlocked {
    final Diagnostic? removed = status.removedLevel;
    return removed != null && removed.fix is! FixActionChangeSetting;
  }

  /// What the screens draw: the answer as `onboardingViewOf` reads it, with
  /// the choices of the person laid over it.
  OnboardingView get view {
    final OnboardingView base = onboardingViewOf(status, step: step);
    return OnboardingView(
      step: step,
      isolation: OnboardingIsolation(
        backends: base.isolation.backends,
        recommended: base.isolation.recommended,
        chosen: chosenLevel,
      ),
      agents: <OnboardingAgent>[
        for (final OnboardingAgent agent in base.agents) _overlay(agent),
      ],
      // Der Grund bleibt stehen, solange er sperrt, auch nach dem Klick auf
      // eine andere Karte.
      refusal: step == OnboardingStep.isolation && levelBlocked
          ? status.removedLevel
          : refusal ?? (step == OnboardingStep.ready ? presetRefusal : null),
      levelBlocked: levelBlocked,
      busy: busy,
      waiting: waiting,
      updates: switch (base.updates) {
        final OnboardingUpdates answer => OnboardingUpdates(
          // Unter einer Sperre gilt der gesperrte Wert der Antwort, nie
          // eine Wahl dieses Gangs.
          value: answer.locked ? answer.value : (updates?.wire ?? answer.value),
          lockedBy: answer.lockedBy,
          writing: updatesWriting,
          refusal: updatesRefusal,
        ),
        null => null,
      },
    );
  }

  OnboardingAgent _overlay(OnboardingAgent agent) {
    final String id = agent.id;
    final OnboardingAgentSource source = sources[id] ?? agent.source;
    // Ein ausgelassener Agent ist nicht mehr gewählt, gleich was die
    // Antwort voreinstellt; erst das Häkchen „Use" nimmt ihn zurück.
    final bool skip = skipped.contains(id);
    final bool selected =
        !skip && (uses[id] ?? agent.selected) && agent.choosable;
    final bool onHost =
        agent.presence == OnboardingAgentPresence.onThisComputer &&
        (source == OnboardingAgentSource.onThisComputer ||
            !agent.installableInIsolation);
    final OnboardingAgentState? answer = status.agents
        .where((OnboardingAgentState entry) => entry.agent == id)
        .firstOrNull;
    final AgentLoginFlow flow = answer?.loginFlow ?? AgentLoginFlow.unknown;
    final bool loginRun = answer?.maintenance?.task == AgentRunTask.login;
    // Das Programm auf diesem Rechner braucht hier nichts: Installation und
    // Anmeldung geschehen dort. Ein gespeicherter Schlüssel ist die Anmeldung
    // eines Agenten, der einen nimmt; „Später" stellt die Anmeldung zurück.
    // Wer sich im Terminal anmeldet oder keine Form erklärt, tut das in der
    // ersten Sitzung: Hier bleibt nichts zu tun, und die Zeile sagt es so,
    // statt ihn bereit zu nennen (GitHub #325).
    final Diagnostic? refused = failures[id];
    final OnboardingHandOver? handOver = handOvers[id];
    // Ein Anmeldelauf endete ohne gespeicherte Anmeldung, auch abgebrochen
    // oder aus einem früheren Start der App (GitHub #264): Die Zeile sagt es
    // und bietet einen neuen an, statt still auf „Installiert" stehen zu
    // bleiben. Nach „Erneut anmelden" wartet sie, bis der neue Lauf da ist.
    final AgentMaintenance? run = answer?.maintenance;
    final bool signedIn = signInDone(answer);
    final bool gone = interrupted.contains(id) && !(run?.running ?? false);
    // Fand die Übergabe keinen Lauf mehr, endet die Anmeldung auch dann,
    // wenn die Antwort gar keinen Lauf mehr nennt.
    final bool loginEnded =
        !signedIn &&
        ((run != null &&
                run.task == AgentRunTask.login &&
                !run.running &&
                run.state != AgentRunState.failed) ||
            gone ||
            (handOver == OnboardingHandOver.lost && !(run?.running ?? false)));
    final OnboardingAgentProgress progress = switch (agent.progress) {
      _ when onHost => OnboardingAgentProgress.ready,
      _ when refused != null => OnboardingAgentProgress.failed,
      // „Erneut anmelden" bei laufendem Lauf (GitHub #268): Der alte Lauf
      // wird gerade abgebrochen, die Zeile wartet auf den neuen.
      OnboardingAgentProgress.signingIn when relogin.contains(id) =>
        OnboardingAgentProgress.waiting,
      // Der alte Lauf steht noch als gescheitert in der Antwort, der neue
      // wird gerade gestartet.
      OnboardingAgentProgress.failed when retry.contains(id) =>
        OnboardingAgentProgress.waiting,
      OnboardingAgentProgress.signingIn || OnboardingAgentProgress.installed
          when keyStored.contains(id) =>
        OnboardingAgentProgress.ready,
      OnboardingAgentProgress.installed
          when flow == AgentLoginFlow.terminalPrompt ||
              flow == AgentLoginFlow.unknown =>
        OnboardingAgentProgress.signsInAtStart,
      OnboardingAgentProgress.signingIn || OnboardingAgentProgress.installed
          when later.contains(id) =>
        OnboardingAgentProgress.signInLater,
      // Eine zurückgestellte Anmeldung, deren Lauf danach endete, bleibt
      // zurückgestellt: Sie ist kein Fehler dieses Gangs.
      OnboardingAgentProgress.failed when later.contains(id) && loginRun =>
        OnboardingAgentProgress.signInLater,
      OnboardingAgentProgress.signingIn
          when handOver == OnboardingHandOver.checking =>
        OnboardingAgentProgress.checking,
      OnboardingAgentProgress.installed
          when loginEnded &&
              (relogin.contains(id) || starting.containsKey(id)) =>
        OnboardingAgentProgress.waiting,
      OnboardingAgentProgress.installed when loginEnded =>
        OnboardingAgentProgress.signInEnded,
      OnboardingAgentProgress.waiting when gone =>
        OnboardingAgentProgress.failed,
      final OnboardingAgentProgress other => other,
    };
    final bool waitsForClick =
        held.contains(id) &&
        (progress == OnboardingAgentProgress.waiting ||
            (progress == OnboardingAgentProgress.installed &&
                loginRunFlows.contains(flow)));
    return OnboardingAgent(
      id: id,
      name: agent.name,
      presence: agent.presence,
      about: agent.about,
      selected: selected,
      source: source,
      isolationUnavailable: agent.isolationUnavailable,
      progress: progress,
      progressLine: agent.progressLine,
      progressStep: agent.progressStep,
      progressFraction: agent.progressFraction,
      // Auch während der Prüfung: Das Feld bleibt so erhalten und behält
      // den Code für eine Berichtigung (GitHub #268).
      signIn:
          progress == OnboardingAgentProgress.signingIn ||
              progress == OnboardingAgentProgress.checking
          ? agent.signIn
          : null,
      signInEnd: progress == OnboardingAgentProgress.signInEnded
          ? switch (handOver) {
              _ when gone => OnboardingSignInEnd.interrupted,
              OnboardingHandOver.checking ||
              OnboardingHandOver.notTaken ||
              OnboardingHandOver.rejected => OnboardingSignInEnd.withoutLogin,
              OnboardingHandOver.lost => OnboardingSignInEnd.beforeCode,
              null when run?.state == AgentRunState.cancelled =>
                OnboardingSignInEnd.cancelled,
              null => OnboardingSignInEnd.expired,
            }
          : null,
      codeNotTaken:
          progress == OnboardingAgentProgress.signingIn &&
          handOver == OnboardingHandOver.notTaken,
      rejection: handOver != OnboardingHandOver.rejected
          ? null
          : switch (progress) {
              OnboardingAgentProgress.signingIn => run?.signInRejection,
              // Der Lauf ist vorbei (GitHub #268): Der Grund bleibt, der Weg
              // weiter ist immer eine neue Anmeldung.
              OnboardingAgentProgress.signInEnded ||
              OnboardingAgentProgress.failed => _ended(run?.signInRejection),
              _ => null,
            },
      failure:
          refused ??
          (progress == OnboardingAgentProgress.signingIn
              ? handOverRefusals[id]
              : null) ??
          agent.failure,
      keyNotes: progress == OnboardingAgentProgress.ready
          ? keyNotes[id] ?? const <Diagnostic>[]
          : const <Diagnostic>[],
      installed: agent.installed,
      skipped: skip,
      interrupted:
          gone && progress == OnboardingAgentProgress.failed && refused == null,
      held: waitsForClick,
      signInSpared: progress != OnboardingAgentProgress.ready || answer == null
          ? null
          : answer.signedIn || keyStored.contains(id)
          ? null
          : answer.usesModelServer
          ? OnboardingSignInSpared.modelServer
          : answer.usesStoredKey
          ? OnboardingSignInSpared.storedKey
          : onHost
          ? OnboardingSignInSpared.onThisComputer
          : null,
      versionCheckHosts: agent.versionCheckHosts,
      updateHosts: agent.updateHosts,
    );
  }
}

/// [rejection] of a sign-in run that ended (GitHub #268): the same reason,
/// and a new sign-in as the way on, since no code reaches the run any more.
AgentSignInRejection? _ended(AgentSignInRejection? rejection) =>
    rejection == null
    ? null
    : AgentSignInRejection(
        reason: rejection.reason,
        next: AgentRejectionNext.newSignIn,
        count: rejection.count,
      );

/// The value `Agents(set_source)` takes for [agent] as chosen.
String agentSourceValue(OnboardingAgent agent) =>
    agent.presence == OnboardingAgentPresence.onThisComputer &&
        (agent.source == OnboardingAgentSource.onThisComputer ||
            !agent.installableInIsolation)
    ? AgentSource.host
    : AgentSource.depot;
