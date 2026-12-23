/// The installs that were still waiting when the person left the first-run
/// flow (GitHub #274).
///
/// The background service runs one maintenance run at a time and keeps no
/// queue, so the app starts the next one: the install screen and the ready
/// screen while they show, and this queue once the flow is gone. It goes on
/// as long as the app is open, and the flow says so. Only installs the
/// person asked for with "Install and continue" get here, no sign-ins.
///
/// What the person decides elsewhere meanwhile counts: cancelling the run the
/// queue waits for ends the queue, and an agent whose copy on this computer
/// was chosen is not installed.
library;

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/domain/domain.dart';
import '../../core/ipc/client_providers.dart';
import '../../core/ipc/connection.dart';
import '../../core/ipc/daemon_client.dart';
import 'onboarding_runs.dart';

/// How often the queue looks whether the run before it ended.
const Duration installQueueInterval = Duration(seconds: 2);

/// The agents still to install, in their order.
final NotifierProvider<InstallQueue, List<String>> installQueueProvider =
    NotifierProvider<InstallQueue, List<String>>(InstallQueue.new);

/// The notifier behind [installQueueProvider].
class InstallQueue extends Notifier<List<String>> {
  Timer? _next;

  /// The run the queue waits for.
  AwaitedRun _after = AwaitedRun();

  @override
  List<String> build() {
    ref.onDispose(() => _next?.cancel());
    return const <String>[];
  }

  /// Takes over [agents], which wait for the run of [after]; an empty list
  /// ends the queue.
  void take(List<String> agents, {AwaitedRun? after}) {
    _after = after ?? AwaitedRun();
    state = List<String>.unmodifiable(agents);
    _schedule();
  }

  void _schedule() {
    _next?.cancel();
    _next = state.isEmpty
        ? null
        : Timer(installQueueInterval, () => unawaited(_step()));
  }

  /// Starts the first agent once no run goes. An agent that is installed by
  /// now or starts the copy of this computer leaves the queue, and so does one
  /// the background service refuses: Settings then offers the install again.
  /// No answer keeps everything.
  Future<void> _step() async {
    final List<String> before = state;
    bool done = false;
    bool stopped = false;
    try {
      requireLive(ref);
      final DaemonClient client = ref.read(daemonClientProvider);
      final OnboardingStatus? status = await client.onboarding(
        const OnboardingOp.poll(),
      );
      final String? running = status == null ? null : runningAgent(status);
      if (status != null && _after.stoppedIn(status)) {
        // Zuerst der Abbruch: Er gilt auch, wenn schon etwas anderes läuft.
        stopped = true;
      } else if (status != null && running == null) {
        final bool missing = status.agents.any(
          (OnboardingAgentState agent) =>
              agent.agent == before.first &&
              agent.presence != AgentPresence.depot,
        );
        if (missing && await _inIsolation(client, before.first)) {
          // Wer inzwischen neu übergab oder die Liste leerte, entscheidet.
          if (!ref.mounted || !identical(state, before)) {
            return;
          }
          await _install(client, before.first, status);
        }
        done = true;
      }
    } on DaemonException catch (error) {
      done =
          !connectionLost(error.diagnostic) &&
          error.diagnostic.code != secondStartRefused;
    }
    // Wer inzwischen neu übergab, behält seine Liste.
    if (!ref.mounted || !identical(state, before)) {
      return;
    }
    if (stopped) {
      state = const <String>[];
    } else if (done) {
      state = List<String>.unmodifiable(before.skip(1));
    }
    _schedule();
  }

  /// Sends the install. The queue waits for its run also when the answer gets
  /// lost, since the run may go; only a refusal means that there is none.
  Future<void> _install(
    DaemonClient client,
    String agent,
    OnboardingStatus status,
  ) async {
    final AwaitedRun after = _after..expect(agent, status);
    try {
      await client.agents(AgentsOp.install(agent));
    } on DaemonException catch (error) {
      if (!connectionLost(error.diagnostic)) {
        after.clear();
      }
      rethrow;
    }
  }

  /// Whether the sessions of [agent] start the copy in isolation.
  static Future<bool> _inIsolation(DaemonClient client, String agent) async {
    final AgentsStatus now = await client.agents(AgentsOp.status);
    return now.of(agent)?.source != AgentSource.host;
  }
}

/// Whether the window asks before it closes although [installQueueProvider]
/// still has agents.
final NotifierProvider<QueueCloseQuestion, bool> queueCloseQuestionProvider =
    NotifierProvider<QueueCloseQuestion, bool>(QueueCloseQuestion.new);

/// The notifier behind [queueCloseQuestionProvider].
class QueueCloseQuestion extends Notifier<bool> {
  @override
  bool build() {
    // Leert sich die Schlange, während die Frage steht, verschwindet sie.
    ref.listen<List<String>>(installQueueProvider, (_, List<String> now) {
      if (now.isEmpty) {
        state = false;
      }
    });
    return false;
  }

  /// Asks once while agents wait; a second press closes.
  bool ask() {
    final bool asks = !state && ref.read(installQueueProvider).isNotEmpty;
    state = asks;
    return asks;
  }

  /// "Keep open".
  void stay() => state = false;
}
