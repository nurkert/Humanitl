/// What the first-run flow shows, as one plain value (GitHub #190).
///
/// The five screens of the flow draw nothing but this value and call back
/// with what the person chose; they keep no state of their own beyond the
/// text in a field. [OnboardingView] is the shape the background service
/// answers with once the flow is wired (O.2 in #86), so its fields say what
/// is true, not how a widget draws it: which levels this computer offers,
/// which agents it found, how far an install got.
///
/// Nothing here decides (ADR-018). Which level is recommended, which agents
/// are found, why an agent cannot be installed in isolation and whether a
/// sign-in is due all come from the background service.
library;

import 'package:flutter/foundation.dart';

import '../../core/domain/domain.dart';
import '../../core/ui/service_start.dart';

/// The five screens, in the order the flow walks them.
enum OnboardingStep {
  /// The mark, the name, one sentence; "Set up" or skip.
  welcome,

  /// How strongly to isolate: the three isolation level cards.
  isolation,

  /// Which agents to use.
  agents,

  /// Install and sign in, one row per chosen agent.
  install,

  /// What was set, and the two ways to start.
  ready,
}

/// Where an agent program is right now, before the flow changes anything.
enum OnboardingAgentPresence {
  /// The program is installed on this computer.
  onThisComputer,

  /// Humanitl already installed a copy in isolation.
  installedInIsolation,

  /// Neither.
  notInstalled,
}

/// Which copy of an agent the sessions start.
enum OnboardingAgentSource {
  /// The program installed on this computer (`source = "host"`).
  onThisComputer,

  /// The copy installed in isolation (`source = "depot"`).
  inIsolation,
}

/// Why an agent cannot be installed in isolation on this system.
enum OnboardingIsolationUnavailable {
  /// Its adapter brings no recipe for an install in isolation.
  noRecipe,

  /// Installs in isolation do not exist on macOS yet.
  macos,

  /// The chosen level "Own kernel" cannot use a copy installed in
  /// isolation yet.
  ownKernel,
}

/// How far one chosen agent got on the install screen.
enum OnboardingAgentProgress {
  /// Its install waits for the one before it.
  waiting,

  /// Its install runs.
  installing,

  /// Installed; its sign-in has not started yet.
  installed,

  /// Its sign-in is open and waits for the person.
  signingIn,

  /// Installed and signed in, or nothing to do.
  ready,

  /// Installed, and it asks for the sign-in itself, in its first session
  /// (GitHub #325). Nothing is left to do here, but signed in it is not.
  signsInAtStart,

  /// Installed; the person chose to sign in later.
  signInLater,

  /// The install or the sign-in failed; [OnboardingAgent.failure] says why.
  failed,

  /// The code went to the running sign-in, and the flow waits for the
  /// answer that the agent is signed in or that its run ended (GitHub #264).
  checking,

  /// The sign-in run this flow saw ended without a stored sign-in (GitHub
  /// #264); [OnboardingAgent.signInEnd] says how.
  signInEnded,
}

/// Why a [OnboardingAgentProgress.ready] agent needs no sign-in although none
/// is stored (GitHub #320).
enum OnboardingSignInSpared {
  /// It uses the configured model server.
  modelServer,

  /// It uses an access key stored for it.
  storedKey,

  /// It is the installation of this computer, whose sign-in Humanitl cannot
  /// see (GitHub #325).
  onThisComputer,
}

/// How a sign-in run ended without a stored sign-in (GitHub #264).
enum OnboardingSignInEnd {
  /// It ended before any code reached it, for example because it waited
  /// too long.
  expired,

  /// It had ended when a pasted code was to be sent; the code was not
  /// submitted.
  beforeCode,

  /// It was cancelled, by "Later" in an earlier start of the app or from
  /// outside the flow, before a code reached it.
  cancelled,

  /// It ended after the code was handed over, without a sign-in: the agent
  /// did not accept the code.
  withoutLogin,

  /// The background service knows its run no more, for example after a
  /// restart (GitHub #274).
  interrupted,
}

/// The isolation part of the flow: what the cards of screen 2 show.
@immutable
final class OnboardingIsolation {
  /// Creates the isolation part.
  const OnboardingIsolation({
    required this.backends,
    this.recommended,
    this.chosen,
  });

  /// What `SandboxBackends` answered on this computer.
  final SandboxBackendList backends;

  /// The strongest level this computer offers without further setup,
  /// marked "Recommended here"; null when no level can start.
  final IsolationLevel? recommended;

  /// The level chosen so far, preset to [recommended].
  final IsolationLevel? chosen;

  @override
  bool operator ==(Object other) =>
      other is OnboardingIsolation &&
      other.backends == backends &&
      other.recommended == recommended &&
      other.chosen == chosen;

  @override
  int get hashCode => Object.hash(backends, recommended, chosen);
}

/// An open sign-in of one agent, in the form the agent declares.
@immutable
final class OnboardingSignIn {
  /// Creates an open sign-in.
  const OnboardingSignIn({
    required this.flow,
    this.address = '',
    this.deviceCode = '',
  });

  /// How the agent signs in: [AgentLoginFlow.pastedCode],
  /// [AgentLoginFlow.deviceCode] or [AgentLoginFlow.apiKey].
  final AgentLoginFlow flow;

  /// The page to open in the browser; empty for an API key.
  final String address;

  /// The code to confirm on that page, for [AgentLoginFlow.deviceCode].
  final String deviceCode;

  @override
  bool operator ==(Object other) =>
      other is OnboardingSignIn &&
      other.flow == flow &&
      other.address == address &&
      other.deviceCode == deviceCode;

  @override
  int get hashCode => Object.hash(flow, address, deviceCode);
}

/// One known agent.
@immutable
final class OnboardingAgent {
  /// Creates an agent.
  const OnboardingAgent({
    required this.id,
    required this.name,
    required this.presence,
    this.about = '',
    this.selected = false,
    this.source = OnboardingAgentSource.inIsolation,
    this.isolationUnavailable,
    this.progress = OnboardingAgentProgress.waiting,
    this.progressLine = '',
    this.progressStep,
    this.progressFraction,
    this.signIn,
    this.signInEnd,
    this.codeNotTaken = false,
    this.rejection,
    this.failure,
    this.keyNotes = const <Diagnostic>[],
    this.installed = false,
    this.skipped = false,
    this.interrupted = false,
    this.held = false,
    this.signInSpared,
    this.versionCheckHosts = const <String>[],
    this.updateHosts = const <String>[],
  });

  /// The adapter id, as `humanitl <id>` starts it.
  final String id;

  /// The name to show.
  final String name;

  /// Where the program is before the flow changes anything.
  final OnboardingAgentPresence presence;

  /// One line about the agent, as its adapter describes it; empty when it
  /// has none, and the row then shows the name only. The app names no
  /// agent itself (GitHub #197, #198).
  final String about;

  /// Whether the person chose to use it; preset for an agent found on this
  /// computer or installed in isolation, and for one whose install or
  /// sign-in this flow started (`onboardingViewOf`).
  final bool selected;

  /// Which copy the sessions start. Preset to the one on this computer for
  /// an agent found there.
  final OnboardingAgentSource source;

  /// Why it cannot be installed in isolation here; null when it can.
  final OnboardingIsolationUnavailable? isolationUnavailable;

  /// How far it got on the install screen.
  final OnboardingAgentProgress progress;

  /// The current step of a running install, as the install reports it:
  /// the English line of the background service, which the row shows only
  /// when [progressStep] is null or names a step this build does not know.
  final String progressLine;

  /// The step of a running install or update as a key with values
  /// (GitHub #247), which the row renders in the interface language; null
  /// when the background service names none.
  final AgentRunStep? progressStep;

  /// How much of a running install is done, from 0 to 1; null when the
  /// install does not say.
  final double? progressFraction;

  /// The sign-in that waits for the person, while [progress] is
  /// [OnboardingAgentProgress.signingIn], and the one whose code is being
  /// checked, while [progress] is [OnboardingAgentProgress.checking]: its
  /// field then stays, hidden, with the code (GitHub #268).
  final OnboardingSignIn? signIn;

  /// How the sign-in run ended, while [progress] is
  /// [OnboardingAgentProgress.signInEnded].
  final OnboardingSignInEnd? signInEnd;

  /// Whether the agent kept asking for a code after one was handed over
  /// (GitHub #264): the open sign-in then says the code was not taken.
  final bool codeNotTaken;

  /// How the agent rejected the code handed over (GitHub #268), while
  /// [progress] is [OnboardingAgentProgress.signingIn]: the open sign-in
  /// names the reason and offers the next step, the field for a corrected
  /// code or a new sign-in.
  final AgentSignInRejection? rejection;

  /// Why the install or the sign-in failed. While [progress] is
  /// [OnboardingAgentProgress.signingIn], why the code could not be handed
  /// over; the open sign-in shows it under its field.
  final Diagnostic? failure;

  /// What the background service said about the key it stored for it, while
  /// [progress] is [OnboardingAgentProgress.ready]: that it lies in a file,
  /// and why (GitHub #334).
  final List<Diagnostic> keyNotes;

  /// Whether a copy in isolation is there: found there, installed by a run
  /// that finished, or past its install to a sign-in run. A skipped agent
  /// that is installed still needs its sign-in, not an install (GitHub
  /// #229).
  final bool installed;

  /// Whether the person skipped it on the install screen after its install
  /// or sign-in failed ("Skip this agent", GitHub #229). A skipped agent
  /// left the selection of this run: it is never [selected], no run starts
  /// for it, and the ready screen names it as not set up.
  final bool skipped;

  /// Whether its install ended without a result and without a finding: the
  /// background service restarted, or the run was cancelled in a terminal
  /// (GitHub #274). [progress] is [OnboardingAgentProgress.failed] then.
  final bool interrupted;

  /// Whether its next install or sign-in waits for a click, since opening
  /// the app starts nothing further (GitHub #274), and neither does a run
  /// somebody cancelled (GitHub #325).
  final bool held;

  /// Why it is ready without a stored sign-in; null when one is stored, or
  /// when it is not ready.
  final OnboardingSignInSpared? signInSpared;

  /// The hosts a version check of it may contact (GitHub #223), as the
  /// background service names them: the address asked first, then every
  /// host a redirect may lead to. Empty when its vendor names no version
  /// and it is never asked.
  final List<String> versionCheckHosts;

  /// The hosts an update of it may contact in its maintenance run
  /// (GitHub #223), for "Install between sessions".
  final List<String> updateHosts;

  /// Whether it can be installed in isolation on this system.
  bool get installableInIsolation => isolationUnavailable == null;

  /// Whether choosing it installs a copy in isolation.
  bool get willInstall =>
      selected &&
      installableInIsolation &&
      presence != OnboardingAgentPresence.installedInIsolation &&
      (presence == OnboardingAgentPresence.notInstalled ||
          source == OnboardingAgentSource.inIsolation);

  /// Whether it can be chosen at all: it is somewhere already, or it can
  /// be installed in isolation.
  bool get choosable =>
      presence != OnboardingAgentPresence.notInstalled ||
      installableInIsolation;

  @override
  bool operator ==(Object other) =>
      other is OnboardingAgent &&
      other.id == id &&
      other.name == name &&
      other.presence == presence &&
      other.about == about &&
      other.selected == selected &&
      other.source == source &&
      other.isolationUnavailable == isolationUnavailable &&
      other.progress == progress &&
      other.progressLine == progressLine &&
      other.progressStep == progressStep &&
      other.progressFraction == progressFraction &&
      other.signIn == signIn &&
      other.signInEnd == signInEnd &&
      other.codeNotTaken == codeNotTaken &&
      other.rejection == rejection &&
      other.failure == failure &&
      listEquals(other.keyNotes, keyNotes) &&
      other.installed == installed &&
      other.skipped == skipped &&
      other.interrupted == interrupted &&
      other.held == held &&
      other.signInSpared == signInSpared &&
      listEquals(other.versionCheckHosts, versionCheckHosts) &&
      listEquals(other.updateHosts, updateHosts);

  @override
  int get hashCode => Object.hash(
    id,
    name,
    presence,
    about,
    selected,
    source,
    isolationUnavailable,
    progress,
    progressLine,
    progressStep,
    progressFraction,
    signIn,
    signInEnd,
    codeNotTaken,
    rejection,
    failure,
    Object.hash(installed, skipped, interrupted, held, signInSpared),
    Object.hashAll(keyNotes),
    Object.hashAll(versionCheckHosts),
    Object.hashAll(updateHosts),
  );
}

/// The question of the ready screen whether Humanitl keeps the agents
/// installed in isolation up to date (GitHub #223): the value that stands,
/// and whether a company policy fixes it.
@immutable
final class OnboardingUpdates {
  /// Creates the question.
  const OnboardingUpdates({
    required this.value,
    this.lockedBy,
    this.writing = false,
    this.refusal,
  });

  /// The value of `agents.auto_update` that stands, as the background
  /// service sends it, or the one the person chose in this flow. Under a
  /// lock it may be one this build does not know.
  final String value;

  /// [value] as a choice; null for one this build does not know.
  AgentUpdatesMode? get mode => AgentUpdatesMode.parse(value);

  /// The company policy that fixes the value; null when the person may
  /// choose. Under a lock the screen does not ask and names the value.
  final String? lockedBy;

  /// True while a choice is being written.
  final bool writing;

  /// Why the background service refused the last choice.
  final Diagnostic? refusal;

  /// Whether a company policy fixes the value.
  bool get locked => lockedBy != null;

  @override
  bool operator ==(Object other) =>
      other is OnboardingUpdates &&
      other.value == value &&
      other.lockedBy == lockedBy &&
      other.writing == writing &&
      other.refusal == refusal;

  @override
  int get hashCode => Object.hash(value, lockedBy, writing, refusal);
}

/// Everything the first-run flow shows.
@immutable
final class OnboardingView {
  /// Creates the view. [agents] is copied, so the view stays as it was
  /// built even when the caller changes its list afterwards.
  OnboardingView({
    required this.step,
    required this.isolation,
    List<OnboardingAgent> agents = const <OnboardingAgent>[],
    this.refusal,
    this.levelBlocked = false,
    this.busy = false,
    this.waiting = false,
    this.updates,
    this.serviceStart,
  }) : agents = List<OnboardingAgent>.unmodifiable(agents);

  /// The screen to show.
  final OnboardingStep step;

  /// The isolation part.
  final OnboardingIsolation isolation;

  /// Every known agent, in the order of the background service;
  /// unmodifiable.
  final List<OnboardingAgent> agents;

  /// Why the background service refused the last step, shown as one calm
  /// line on the screen it brought back (GitHub #234): a refused `finish`
  /// on the isolation screen, a refused source on the agents screen. Null
  /// when nothing was refused.
  final Diagnostic? refusal;

  /// True while the configuration names the removed isolation level in a
  /// place `finish` does not write, such as the environment of the
  /// background service (GitHub #297): the isolation screen then shows the
  /// step of [refusal], and its primary action is off.
  final bool levelBlocked;

  /// True while the flow waits for the background service after a step;
  /// the primary action of the screen is off meanwhile.
  final bool busy;

  /// True while the background service has not answered for a while; the
  /// screen stays and says so in one quiet line (GitHub #274).
  final bool waiting;

  /// How far the start of the background service is, on a welcome that
  /// stands before it runs (GitHub #317); null once it does.
  final ServiceStart? serviceStart;

  /// The question about agent updates (GitHub #223); null when the
  /// background service does not answer it (before contract 1.73).
  final OnboardingUpdates? updates;

  /// The agents the question about updates concerns: every agent with a
  /// copy installed in isolation, as the background service answers after
  /// `finish`, whether or not this run chose, skipped or started it. These
  /// are exactly the agents the background service's update rounds walk;
  /// the program on this computer is never updated by Humanitl.
  List<OnboardingAgent> get updateAgents => <OnboardingAgent>[
    for (final OnboardingAgent agent in agents)
      if (agent.presence == OnboardingAgentPresence.installedInIsolation) agent,
  ];

  /// The agents the person chose.
  List<OnboardingAgent> get chosenAgents => <OnboardingAgent>[
    for (final OnboardingAgent agent in agents)
      if (agent.selected) agent,
  ];

  /// The agents the person skipped on the install screen (GitHub #229).
  List<OnboardingAgent> get skipped => <OnboardingAgent>[
    for (final OnboardingAgent agent in agents)
      if (agent.skipped) agent,
  ];

  /// The chosen agents whose install waits for the one before it, without
  /// those that wait for a click.
  bool get installsFollow => chosenAgents.any(
    (OnboardingAgent a) =>
        a.willInstall &&
        !a.held &&
        a.progress == OnboardingAgentProgress.waiting,
  );

  /// The name of the agent whose install runs, or null.
  String? get installing => chosenAgents
      .where(
        (OnboardingAgent a) => a.progress == OnboardingAgentProgress.installing,
      )
      .firstOrNull
      ?.name;

  /// The rows of the install screen: the chosen agents and the skipped
  /// ones, in the order of [agents]. A skipped row stays in place and says
  /// so, instead of disappearing under the pointer.
  List<OnboardingAgent> get installRows => <OnboardingAgent>[
    for (final OnboardingAgent agent in agents)
      if (agent.selected || agent.skipped) agent,
  ];

  /// Whether going on from the agents screen installs something.
  bool get installs => agents.any((OnboardingAgent a) => a.willInstall);

  /// The chosen agents that can start a session, also one that asks for its
  /// sign-in there.
  List<OnboardingAgent> get ready => <OnboardingAgent>[
    for (final OnboardingAgent agent in chosenAgents)
      if (agent.progress == OnboardingAgentProgress.ready ||
          agent.progress == OnboardingAgentProgress.signsInAtStart)
        agent,
  ];

  /// Whether the install screen may go on: it [installSettled], or an
  /// install runs, which goes on without the screen (GitHub #325).
  bool get canLeaveInstall => installSettled || installing != null;

  /// Whether going on is the next thing to do on the install screen: no
  /// agent was chosen, at least one is ready, or every chosen one was
  /// installed and its sign-in put off or ended without a sign-in (GitHub
  /// #264). A skipped agent counts as not chosen, so skipping the last failed
  /// row settles the screen when no other row is pending.
  bool get installSettled {
    final List<OnboardingAgent> chosen = chosenAgents;
    return chosen.isEmpty ||
        ready.isNotEmpty ||
        (chosen.every(
          (OnboardingAgent a) =>
              a.progress == OnboardingAgentProgress.signInLater ||
              a.progress == OnboardingAgentProgress.signInEnded,
        ));
  }

  @override
  bool operator ==(Object other) =>
      other is OnboardingView &&
      other.step == step &&
      other.isolation == isolation &&
      listEquals(other.agents, agents) &&
      other.refusal == refusal &&
      other.busy == busy &&
      other.waiting == waiting &&
      other.updates == updates &&
      other.serviceStart == serviceStart;

  @override
  int get hashCode => Object.hash(
    step,
    isolation,
    Object.hashAll(agents),
    refusal,
    busy,
    waiting,
    updates,
    serviceStart,
  );
}
