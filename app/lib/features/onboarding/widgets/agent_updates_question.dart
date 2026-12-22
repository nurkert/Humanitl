/// The question of the ready screen whether Humanitl keeps the agents
/// installed in isolation up to date (GitHub #223): off, tell me, install
/// between sessions, and behind "Details" the host each agent's version
/// check would contact.
///
/// The value that stands comes from the background service
/// (`OnboardingStatus.agent_updates`), `off` on a fresh machine; nobody
/// choosing keeps it. A choice goes to `agents.auto_update` through the
/// callback, nothing else here sends anything. Under a company lock the
/// question does not show; one line names the locked value and the policy.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/details_disclosure.dart';
import '../../../core/ui/stage/stage.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_view.dart';
import 'refusal_line.dart';

/// The name of [mode] as the question offers it.
String agentUpdatesModeName(AppLocalizations l10n, AgentUpdatesMode mode) =>
    switch (mode) {
      AgentUpdatesMode.off => l10n.onboardingUpdatesOff,
      AgentUpdatesMode.notify => l10n.onboardingUpdatesNotify,
      AgentUpdatesMode.install => l10n.onboardingUpdatesInstall,
    };

/// The question about agent updates for [agents].
class AgentUpdatesQuestion extends StatelessWidget {
  /// Creates the question.
  const AgentUpdatesQuestion({
    required this.updates,
    required this.agents,
    this.onChoose,
    super.key,
  });

  /// The value that stands and its lock.
  final OnboardingUpdates updates;

  /// The agents installed in isolation the question concerns.
  final List<OnboardingAgent> agents;

  /// A value was chosen; null keeps the choices off.
  final ValueChanged<AgentUpdatesMode>? onChoose;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String? lockedBy = updates.lockedBy;
    final AgentUpdatesMode? mode = updates.mode;
    final ValueChanged<AgentUpdatesMode>? choose = onChoose;
    final Diagnostic? refusal = updates.refusal;
    // Ohne Sperre kommt nur ein bekannter Wert hierher (`onboardingViewOf`).
    if (lockedBy == null && mode == null) {
      return const SizedBox.shrink();
    }
    final TextStyle line = tokens.typography.ui12.tinted(tokens.colors.fg1);
    // Die Agenten, die eine Prüfung fragt; nur sie werden aktualisiert.
    final List<OnboardingAgent> checked = <OnboardingAgent>[
      for (final OnboardingAgent agent in agents)
        if (agent.versionCheckHosts.isNotEmpty) agent,
    ];
    return Column(
      key: const Key('onboarding-updates'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Semantics(
          header: true,
          child: Text(
            l10n.onboardingUpdatesTitle,
            style: tokens.typography.ui13.medium.tinted(tokens.colors.fg0),
          ),
        ),
        SizedBox(height: tokens.spacing.x1),
        if (lockedBy != null)
          Text(
            l10n.onboardingUpdatesLocked(
              mode == null ? updates.value : agentUpdatesModeName(l10n, mode),
              lockedBy,
            ),
            key: const Key('onboarding-updates-locked'),
            style: line,
          )
        else if (mode != null) ...<Widget>[
          Text(l10n.onboardingUpdatesLead, style: line),
          SizedBox(height: tokens.spacing.x3),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: HSegmented<AgentUpdatesMode>(
              key: const Key('onboarding-updates-choice'),
              // Untereinander, wo die Wörter breiter sind als die Spalte.
              fitWidth:
                  StageLayoutScope.of(context).columnWidth -
                  2 * HFocusRing.width,
              options: <HSegmentOption<AgentUpdatesMode>>[
                for (final AgentUpdatesMode option in AgentUpdatesMode.values)
                  HSegmentOption<AgentUpdatesMode>(
                    value: option,
                    label: agentUpdatesModeName(l10n, option),
                  ),
              ],
              selected: mode,
              enabled: choose != null && !updates.writing,
              onSelect: (AgentUpdatesMode chosen) => choose?.call(chosen),
            ),
          ),
          SizedBox(height: tokens.spacing.x2),
          Text(
            switch (mode) {
              AgentUpdatesMode.off => l10n.onboardingUpdatesOffHelp,
              AgentUpdatesMode.notify => l10n.onboardingUpdatesNotifyHelp,
              AgentUpdatesMode.install => l10n.onboardingUpdatesInstallHelp,
            },
            key: const Key('onboarding-updates-help'),
            style: line,
          ),
        ],
        if (refusal != null) ...<Widget>[
          SizedBox(height: tokens.spacing.x2),
          OnboardingReason(
            diagnostic: refusal,
            keyName: 'onboarding-updates-refusal',
            style: tokens.typography.ui12,
          ),
        ],
        // Die Hosts der Prüfung stehen hinter „Details" (GitHub #274),
        // solange eine Prüfung sie erreichen kann: immer bei der Frage, unter einer Sperre nur,
        // wenn der gesperrte Wert nicht `off` ist.
        if (lockedBy == null ||
            updates.value != AgentUpdatesMode.off.wire) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          DetailsDisclosure(
            keyPrefix: 'onboarding-updates',
            subject: l10n.onboardingUpdatesTitle,
            lines: const <String>[],
            more: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(l10n.onboardingUpdatesHosts, style: line),
                SizedBox(height: tokens.spacing.x1),
                for (final OnboardingAgent agent in agents)
                  Text(
                    agent.versionCheckHosts.isEmpty
                        ? l10n.onboardingUpdatesNoHost(agent.name)
                        : l10n.onboardingUpdatesHost(
                            agent.name,
                            agent.versionCheckHosts.join(', '),
                          ),
                    key: ValueKey<String>(
                      'onboarding-updates-host-${agent.id}',
                    ),
                    style: line,
                  ),
                // „Zwischen Sessions installieren" lädt herunter: dazu die
                // Hosts, die ein Update erreichen kann, je Agent, den eine
                // Prüfung fragt.
                if (mode == AgentUpdatesMode.install &&
                    checked.isNotEmpty) ...<Widget>[
                  SizedBox(height: tokens.spacing.x3),
                  Text(
                    l10n.onboardingUpdatesInstallHosts,
                    key: const Key('onboarding-updates-install-hosts'),
                    style: line,
                  ),
                  SizedBox(height: tokens.spacing.x1),
                  for (final OnboardingAgent agent in checked)
                    if (agent.updateHosts.isNotEmpty)
                      Text(
                        l10n.onboardingUpdatesHost(
                          agent.name,
                          agent.updateHosts.join(', '),
                        ),
                        key: ValueKey<String>(
                          'onboarding-updates-install-host-${agent.id}',
                        ),
                        style: line,
                      ),
                ],
              ],
            ),
          ),
        ],
      ],
    );
  }
}
