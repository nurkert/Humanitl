/// The way from a finding of the first-start screen into the guided agent
/// setup (GitHub #111): a finding that a step solves gets a button that
/// opens that step, instead of standing there as text alone.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../../core/domain/domain.dart';
import '../../../../core/ui/ui.dart';
import '../../../../l10n/l10n.dart';
import '../../providers/agent_setup.dart';
import '../../setup/setup_steps.dart';
import '../start_page.dart';

/// The button.
class SetupLink extends ConsumerWidget {
  /// Creates the button for [findings] of the agent [agent] in the folder
  /// [path] (and the project [projectId], when the register knows it).
  const SetupLink({
    required this.path,
    required this.agent,
    required this.agentName,
    required this.findings,
    this.projectId = '',
    this.label,
    this.primary = false,
    this.size = HButtonSize.sm,
    this.focusNode,
    super.key,
  });

  /// The folder.
  final String path;

  /// The project, empty for a new folder.
  final String projectId;

  /// The adapter id of the agent.
  final String agent;

  /// The name of the agent to show.
  final String agentName;

  /// The findings that lead into the setup.
  final List<Diagnostic> findings;

  /// The label of the button; `startAgentSetup` with the agent when null.
  final String? label;

  /// Whether the button is the one primary action of its screen: the
  /// first-start screen without an installed agent (#189).
  final bool primary;

  /// How tall the button is.
  final HButtonSize size;

  /// The focus of the button, held by its screen.
  final FocusNode? focusNode;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    SetupStepId? step;
    for (final Diagnostic d in findings) {
      step ??= setupStepFor(d.code);
    }
    // Eingefroren öffnet der Weg in die Einrichtung nicht (#149): Jeder
    // Schritt fragte den Hintergrunddienst.
    final bool live = startLive(ref);
    return dimWhenOff(
      off: !live,
      child: HButton(
        key: Key('agent-setup-link-$agent'),
        size: size,
        focusNode: focusNode,
        variant: primary ? HButtonVariant.primary : HButtonVariant.secondary,
        onPressed: !live
            ? null
            : () => unawaited(
                ref
                    .read(agentSetupProvider.notifier)
                    .open(
                      AgentSetupTarget(
                        path: path,
                        projectId: projectId,
                        agent: agent,
                        findings: findings,
                      ),
                      step: step,
                    ),
              ),
        child: Text(label ?? context.l10n.startAgentSetup(agentName)),
      ),
    );
  }
}
