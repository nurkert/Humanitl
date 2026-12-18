/// Which run the install screen of the first-run flow starts next (GitHub
/// #234): one after another, without a click, and only for an agent the
/// person chose.
///
/// A pure function of the session, so that a test can hold every case: no
/// run while one goes, nothing for a failed row until "Try again", an
/// install for a chosen agent that is to be installed in isolation, then
/// the sign-in its adapter declares as a run (a code pasted from the
/// browser, a device code). An API key needs no run; a sign-in in the
/// terminal of the agent happens at its first start.
library;

import '../../core/domain/domain.dart';
import 'onboarding_session.dart';
import 'onboarding_view.dart';

/// One run the flow starts: [AgentsOpKind.install] or [AgentsOpKind.login]
/// of [agent].
typedef OnboardingRun = ({String agent, AgentsOpKind kind});

/// The key of [run] in [OnboardingSession.started].
String runKey(OnboardingRun run) => '${run.kind.name}:${run.agent}';

/// The sign-in forms that need a run of the background service.
const Set<AgentLoginFlow> loginRunFlows = <AgentLoginFlow>{
  AgentLoginFlow.pastedCode,
  AgentLoginFlow.deviceCode,
};

/// Whether a maintenance run of any agent goes on, apart from the runs of
/// the agents in [except]: a sign-in the person put off ("Later") holds no
/// other agent back.
bool anyRunGoing(
  OnboardingStatus status, {
  Set<String> except = const <String>{},
}) => status.agents.any(
  (OnboardingAgentState agent) =>
      !except.contains(agent.agent) && (agent.maintenance?.running ?? false),
);

/// The run to start next on the install screen, or null: while a run goes,
/// on every other screen, and when nothing is left to start.
///
/// The installs go first, one after another in the order of the agents;
/// the sign-ins follow. A sign-in waits for the person, and an install
/// behind it would wait as long, since one run goes at a time. A failed
/// row starts again only after "Try again", with the task that failed, and
/// only once: the row stays in [OnboardingSession.retry] until a read after
/// the start (GitHub #229).
OnboardingRun? nextRun(OnboardingSession session) {
  if (session.step != OnboardingStep.install ||
      anyRunGoing(session.status, except: session.later)) {
    return null;
  }
  final List<OnboardingAgent> chosen = session.view.chosenAgents;
  for (final OnboardingAgent agent in chosen) {
    final AgentMaintenance? last = runOf(session.status, agent.id);
    if (session.retry.contains(agent.id) &&
        !session.failures.containsKey(agent.id) &&
        last != null &&
        !last.running &&
        last.state == AgentRunState.failed) {
      // „Erneut versuchen" zeigt die Zeile als wartend, bis eine Lesung
      // nach dem Start den neuen Lauf bringt; gestartet wird er einmal.
      final OnboardingRun again = (
        agent: agent.id,
        kind: last.task == AgentRunTask.login
            ? AgentsOpKind.login
            : AgentsOpKind.install,
      );
      if (!session.started.contains(runKey(again))) {
        return again;
      }
      continue;
    }
    if (agent.progress == OnboardingAgentProgress.failed) {
      continue;
    }
    final OnboardingRun install = (agent: agent.id, kind: AgentsOpKind.install);
    if (agent.willInstall && !session.started.contains(runKey(install))) {
      return install;
    }
  }
  for (final OnboardingAgent agent in chosen) {
    final OnboardingRun login = (agent: agent.id, kind: AgentsOpKind.login);
    // Nach „Erneut anmelden" (GitHub #264) wartet die Zeile eines beendeten
    // Laufs; die neue Anmeldung startet wie die erste.
    final bool again =
        session.relogin.contains(agent.id) &&
        agent.progress == OnboardingAgentProgress.waiting;
    if ((agent.progress == OnboardingAgentProgress.installed || again) &&
        loginRunFlows.contains(loginFlowOf(session.status, agent.id)) &&
        !session.later.contains(agent.id) &&
        !session.started.contains(runKey(login))) {
      return login;
    }
  }
  return null;
}

/// The sign-in form of [agent] as the answer declares it.
AgentLoginFlow loginFlowOf(OnboardingStatus status, String agent) =>
    status.agents
        .where((OnboardingAgentState entry) => entry.agent == agent)
        .firstOrNull
        ?.loginFlow ??
    AgentLoginFlow.unknown;

/// The last run of [agent] in the answer, or null.
AgentMaintenance? runOf(OnboardingStatus status, String agent) => status.agents
    .where((OnboardingAgentState entry) => entry.agent == agent)
    .firstOrNull
    ?.maintenance;
