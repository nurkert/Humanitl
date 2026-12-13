/// The quiet lines of the start window about automatic updates of agents
/// installed in isolation (GitHub #203), at the foot of its rail.
///
/// One line per agent whose last automatic update is recent: "Claude Code
/// was updated to 2.1.0; previous version 2.0.0 kept", or a quiet notice
/// with the cause and "Try again" when it failed. Never a banner: the
/// previous version keeps working. What is shown, and for how long, the
/// daemon decides (`AgentDepot.auto_update`).
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/agents_provider.dart';
import '../../../core/ui/agents/agent_updates.dart';
import '../../../core/ui/ui.dart';
import 'start_page.dart';

/// The lines, or nothing.
class StartAgentUpdates extends ConsumerWidget {
  /// Creates the lines.
  const StartAgentUpdates({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!startLive(ref)) {
      return const SizedBox.shrink();
    }
    final List<AgentDepot> updated = <AgentDepot>[
      for (final AgentDepot entry
          in ref.watch(agentsProvider).value?.agents ?? const <AgentDepot>[])
        if (entry.autoUpdate != null) entry,
    ];
    if (updated.isEmpty) {
      return const SizedBox.shrink();
    }
    final HTokens tokens = HTheme.of(context);
    return Padding(
      key: const Key('start-agent-updates'),
      padding: EdgeInsets.symmetric(
        horizontal: tokens.spacing.x3,
        vertical: tokens.spacing.x2,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          for (final AgentDepot entry in updated)
            Padding(
              padding: EdgeInsets.only(bottom: tokens.spacing.x2),
              child: AgentAutoUpdateNotice(
                entry: entry,
                onRetry: entry.actions.update
                    ? (String version) => unawaited(
                        ref
                            .read(agentsProvider.notifier)
                            .run(
                              AgentsOp.update(entry.agent, version: version),
                            ),
                      )
                    : null,
              ),
            ),
        ],
      ),
    );
  }
}
