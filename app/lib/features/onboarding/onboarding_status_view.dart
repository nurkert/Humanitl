/// The answer of `Onboarding` as the view the five screens draw
/// (GitHub #231, O.2 in #86).
///
/// A conversion and nothing more: every value comes from the background
/// service, and what the person chooses afterwards (which agents, which
/// copy, which level) the flow keeps in the view it builds from here (O.4).
/// No provider, no request; [onboardingViewOf] is a pure function so that a
/// test can hold every field.
library;

import '../../core/domain/domain.dart';
import 'onboarding_view.dart';

/// The view of [status] on [step].
///
/// The level is preset to the one the flow set last, before the first run
/// to the recommended one. An agent is preset as chosen when it is on this
/// computer or installed in isolation, or when this flow started an install
/// or sign-in for it; its copy is preset to the one on this computer when
/// that is where it was found.
OnboardingView onboardingViewOf(
  OnboardingStatus status, {
  OnboardingStep step = OnboardingStep.welcome,
}) => OnboardingView(
  step: step,
  isolation: OnboardingIsolation(
    backends: status.backends,
    recommended: status.recommended,
    chosen: status.finished?.level ?? status.recommended,
  ),
  agents: <OnboardingAgent>[
    for (final OnboardingAgentState agent in status.agents)
      onboardingAgentOf(agent),
  ],
  // Ohne Sperre fragt die Strecke nur nach einem Wert, den sie kennt; eine
  // Sperre nennt sie auch mit einem unbekannten Wert.
  updates: switch (status.agentUpdates) {
    final OnboardingAgentUpdates updates
        when updates.locked || AgentUpdatesMode.parse(updates.mode) != null =>
      OnboardingUpdates(value: updates.mode, lockedBy: updates.lock?.lockedBy),
    _ => null,
  },
);

/// One agent of the answer as the row the screens draw.
OnboardingAgent onboardingAgentOf(OnboardingAgentState agent) {
  final AgentMaintenance? run = agent.maintenance;
  final OnboardingAgentPresence presence = switch (agent.presence) {
    AgentPresence.host => OnboardingAgentPresence.onThisComputer,
    AgentPresence.depot => OnboardingAgentPresence.installedInIsolation,
    AgentPresence.none => OnboardingAgentPresence.notInstalled,
  };
  final _Progress progress = _progressOf(agent, run);
  // Ein Lauf der Anmeldung setzt eine Installation voraus.
  final bool installed =
      agent.presence == AgentPresence.depot ||
      (run != null &&
          ((run.state == AgentRunState.done &&
                  (run.task == AgentRunTask.install ||
                      run.task == AgentRunTask.update)) ||
              run.task == AgentRunTask.login));
  return OnboardingAgent(
    id: agent.agent,
    name: agent.displayName,
    presence: presence,
    about: agent.about,
    selected: agent.presence != AgentPresence.none || run != null,
    source: agent.presence == AgentPresence.host
        ? OnboardingAgentSource.onThisComputer
        : OnboardingAgentSource.inIsolation,
    isolationUnavailable: _obstacleOf(agent),
    progress: progress.step,
    // Die letzte Zeile eines laufenden Laufs, auch einer Anmeldung: Dort
    // steht der Code einer Geräte-Anmeldung, wie der Hintergrunddienst ihn
    // liefert (maskiert, wo er maskiert).
    progressLine: run != null && run.running ? run.progress : '',
    // Der Schritt daneben, den die Zeile in der Sprache der Oberfläche
    // zeigt (GitHub #247).
    progressStep: run != null && run.running ? run.step : null,
    signIn: progress.signIn,
    failure: progress.failure,
    installed: installed,
    versionCheckHosts: agent.versionCheckHosts,
    updateHosts: agent.updateHosts,
  );
}

/// Why the agent cannot be installed in isolation. A finding of a case
/// this build does not know still counts: the row then says it cannot be
/// installed in isolation rather than offer an install that is refused.
OnboardingIsolationUnavailable? _obstacleOf(
  OnboardingAgentState agent,
) => switch (agent.obstacle) {
  IsolatedInstallObstacle.noRecipe => OnboardingIsolationUnavailable.noRecipe,
  IsolatedInstallObstacle.macos => OnboardingIsolationUnavailable.macos,
  IsolatedInstallObstacle.ownKernel => OnboardingIsolationUnavailable.ownKernel,
  null =>
    agent.isolationUnavailable == null
        ? null
        : OnboardingIsolationUnavailable.noRecipe,
};

/// How far an agent got, with the sign-in that waits and the failure.
typedef _Progress = ({
  OnboardingAgentProgress step,
  OnboardingSignIn? signIn,
  Diagnostic? failure,
});

/// The address a running sign-in shows: the one the device code names when
/// it may be opened, otherwise the first address of the run that may.
String _signInAddress(AgentMaintenance run) {
  final AgentLoginUrl? beforeCode = run.deviceCode?.address;
  if (beforeCode != null && beforeCode.openable) {
    return beforeCode.url;
  }
  return <AgentLoginUrl>[
        for (final AgentLoginUrl url in run.loginUrls)
          if (url.openable) url,
      ].firstOrNull?.url ??
      '';
}

/// The step of the install screen, from the last run, the sign-in and the
/// place of the program:
///
/// - a running install or update is `installing`, a running sign-in
///   `signingIn` with the first address the agent printed that may be
///   opened;
/// - a failed run is `failed` with its first finding;
/// - an installed copy that would not start on this computer is `failed`
///   with the reason, also with a stored sign-in (GitHub #307);
/// - an agent that needs no sign-in any more ([signInDone]) is `ready`;
/// - an installed copy without a sign-in waits for it: `signingIn` for an
///   agent that takes a key, since a key needs no run, otherwise
///   `installed`;
/// - everything else waits.
_Progress _progressOf(OnboardingAgentState agent, AgentMaintenance? run) {
  if (run != null && run.running) {
    return switch (run.task) {
      AgentRunTask.install || AgentRunTask.update => (
        step: OnboardingAgentProgress.installing,
        signIn: null,
        failure: null,
      ),
      AgentRunTask.login => (
        step: OnboardingAgentProgress.signingIn,
        signIn: OnboardingSignIn(
          flow: agent.loginFlow,
          // Den Code nennt der Hintergrunddienst eigens (GitHub #236), samt
          // der Adresse, die der Agent davor ausgab.
          deviceCode: agent.loginFlow == AgentLoginFlow.deviceCode
              ? run.deviceCode?.code ?? ''
              : '',
          address: _signInAddress(run),
        ),
        failure: null,
      ),
      _ => (step: OnboardingAgentProgress.waiting, signIn: null, failure: null),
    };
  }
  if (run != null && run.state == AgentRunState.failed) {
    return (
      step: OnboardingAgentProgress.failed,
      signIn: null,
      failure: run.diagnostics.firstOrNull,
    );
  }
  if (agent.cannotStart case final Diagnostic finding) {
    return (
      step: OnboardingAgentProgress.failed,
      signIn: null,
      failure: finding,
    );
  }
  if (signInDone(agent)) {
    return (step: OnboardingAgentProgress.ready, signIn: null, failure: null);
  }
  final bool installed =
      agent.presence == AgentPresence.depot ||
      (run != null &&
          run.state == AgentRunState.done &&
          (run.task == AgentRunTask.install ||
              run.task == AgentRunTask.update));
  if (installed && agent.loginFlow == AgentLoginFlow.apiKey) {
    return (
      step: OnboardingAgentProgress.signingIn,
      signIn: const OnboardingSignIn(flow: AgentLoginFlow.apiKey),
      failure: null,
    );
  }
  if (installed) {
    return (
      step: OnboardingAgentProgress.installed,
      signIn: null,
      failure: null,
    );
  }
  return (step: OnboardingAgentProgress.waiting, signIn: null, failure: null);
}

/// Whether [agent] needs no sign-in of the person any more: one is stored, or
/// it is installed in isolation and uses the configured model server or a
/// stored access key (GitHub #320). Before its installation the last two say
/// nothing: the row waits for the install, and a refusal stays. The one place
/// of the flow that asks it.
bool signInDone(OnboardingAgentState? agent) =>
    agent != null &&
    (agent.signedIn ||
        (agent.presence == AgentPresence.depot && agent.needsNoSignIn));
