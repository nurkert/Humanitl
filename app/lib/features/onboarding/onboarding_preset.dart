/// The agent of the first run that new projects start with (GitHub #344):
/// which one it is, and the one write of `agent.adapter`.
///
/// The flow asks here while it shows, and [InstallQueue] once the person
/// left it during an install. `humanitl setup` has the same rule in
/// `daemon/bin/humanitl/src/cmd/setup/preset.rs`.
library;

import '../../core/domain/domain.dart';
import '../../core/ipc/daemon_client.dart';
import 'onboarding_view.dart';

/// The answer of [presetOf]: the agent to write, or none yet while [waits],
/// or none at all.
typedef PresetChoice = ({String? agent, bool waits});

/// The preset among the chosen agents of [view], in their order: the first
/// one that is ready, at once; with none ready the first one installed, as
/// soon as no install of a chosen agent runs or waits any more. An agent that
/// failed, was skipped or does not start here is never it.
///
/// [queued] are the agents whose install still comes when the flow does not
/// show any more; without it every row that waits for its install counts,
/// except one that waits for a click.
PresetChoice presetOf(OnboardingView view, {List<String>? queued}) {
  final OnboardingAgent? ready = view.ready.firstOrNull;
  if (ready != null) {
    return (agent: ready.id, waits: false);
  }
  final bool waits = view.chosenAgents.any(
    (OnboardingAgent agent) =>
        agent.progress == OnboardingAgentProgress.installing ||
        (agent.progress == OnboardingAgentProgress.waiting &&
            !agent.installed &&
            (queued?.contains(agent.id) ?? !agent.held)),
  );
  return (
    agent: waits ? null : view.chosenAgents.where(_starts).firstOrNull?.id,
    waits: waits,
  );
}

/// Whether [agent] is installed and only its sign-in is missing.
bool _starts(OnboardingAgent agent) => switch (agent.progress) {
  OnboardingAgentProgress.installed ||
  OnboardingAgentProgress.signingIn ||
  OnboardingAgentProgress.checking ||
  OnboardingAgentProgress.signInLater ||
  OnboardingAgentProgress.signInEnded ||
  OnboardingAgentProgress.ready ||
  OnboardingAgentProgress.signsInAtStart => true,
  // Eine Anmeldung, die neu beginnt, wartet auch.
  OnboardingAgentProgress.waiting => agent.installed,
  OnboardingAgentProgress.installing || OnboardingAgentProgress.failed => false,
};

/// Writes [agent] to `agent.adapter`, unless a level sets it or
/// `agent.command`: what the person, a file or the company set stays, and
/// beside an own command the agent would not be what starts.
///
/// Reads right before it writes. Sent again after a lost answer, the whole of
/// it repeats, so a value set in between stays as well.
Future<void> writePreset(DaemonClient client, String agent) async {
  final ConfigValues config = await client.getConfig();
  if (!config.isSet(FormKeys.agentAdapter) &&
      !config.isSet(FormKeys.agentCommand)) {
    await client.setConfig(FormKeys.agentAdapter, agent);
  }
}
