/// Screen 5 of the first-run flow (GitHub #190): what was set, and the two
/// ways to start: "Open a folder", the primary action, and the command line
/// `humanitl <agent>` to copy. An agent skipped on the install screen
/// stands as not set up, with the two ways to set it up later: Settings or
/// `humanitl agents install <agent>`; one that is installed and failed its
/// sign-in stands as not signed in, with `humanitl agents login <agent>`
/// (GitHub #229).
///
/// When any agent has a copy installed in isolation, the screen asks once
/// whether Humanitl keeps such copies up to date (GitHub #223,
/// [AgentUpdatesQuestion]). It asks here, after `finish`, because only the
/// answer after `finish` says which copies are installed in isolation, in
/// this run or an earlier one, whatever this run chose or skipped; those
/// are the copies the background service's update rounds walk, and the
/// screen names the hosts their checks and updates may contact. The answer
/// needs no step of its own: nobody choosing keeps the value that stands.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/shell_command.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'agent_updates_question.dart';
import 'onboarding_frame.dart';

/// The command line that installs [agent] later, as a skipped agent names
/// it (CLI parity, ADR-018).
String installCommandOf(String agent) =>
    '${commandLineProgram()} agents install $agent';

/// The command line that signs [agent] in later, as a skipped agent that
/// is installed names it.
String signInCommandOf(String agent) =>
    '${commandLineProgram()} agents login $agent';

/// The end of the flow.
class ReadyScreen extends StatelessWidget {
  /// Creates the screen.
  const ReadyScreen({required this.view, required this.callbacks, super.key});

  /// What to show.
  final OnboardingView view;

  /// What the person does.
  final OnboardingCallbacks callbacks;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final IsolationLevel? level = view.isolation.chosen;
    final List<OnboardingAgent> ready = view.ready;
    final String agents = ready.map((OnboardingAgent a) => a.name).join(', ');
    // Ohne gesetzte Stufe fällt ihr Satzteil weg, statt leer dazustehen.
    final String summary = switch ((level, ready.isEmpty)) {
      (null, true) => l10n.onboardingReadyNoAgentOnly,
      (null, false) => l10n.onboardingReadyAgentsOnly(agents),
      (final IsolationLevel set, true) => l10n.onboardingReadySummaryNoAgent(
        isolationLevelName(l10n, set),
      ),
      (final IsolationLevel set, false) => l10n.onboardingReadySummary(
        isolationLevelName(l10n, set),
        agents,
      ),
    };
    final String? command = ready.isEmpty
        ? null
        : '${commandLineProgram()} ${ready.first.id}';
    final OnboardingUpdates? updates = view.updates;
    final List<OnboardingAgent> updateAgents = view.updateAgents;
    return OnboardingFrame(
      step: OnboardingStep.ready,
      onPrimary: callbacks.onOpenFolder,
      onBack: callbacks.onBack,
      footer: OnboardingActions(
        onBack: callbacks.onBack,
        primary: HButton(
          key: const Key('onboarding-primary'),
          variant: HButtonVariant.primary,
          size: HButtonSize.md,
          onPressed: callbacks.onOpenFolder,
          child: Text(l10n.onboardingOpenFolder),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          OnboardingHeading(title: l10n.onboardingReadyTitle, lead: summary),
          for (final OnboardingAgent agent in view.skipped)
            Padding(
              padding: EdgeInsets.only(bottom: tokens.spacing.x3),
              child: Text(
                agent.installed
                    ? l10n.onboardingReadySkippedSignIn(
                        agent.name,
                        signInCommandOf(agent.id),
                      )
                    : l10n.onboardingReadySkipped(
                        agent.name,
                        installCommandOf(agent.id),
                      ),
                key: ValueKey<String>('onboarding-ready-skipped-${agent.id}'),
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ),
          if (view.skipped.isNotEmpty) SizedBox(height: tokens.spacing.x2),
          if (updates != null && updateAgents.isNotEmpty) ...<Widget>[
            AgentUpdatesQuestion(
              updates: updates,
              agents: updateAgents,
              onChoose: callbacks.onChooseUpdates,
            ),
            SizedBox(height: tokens.spacing.x5),
          ],
          if (command != null) ...<Widget>[
            Text(
              l10n.onboardingReadyTerminal,
              style: tokens.typography.ui12.tinted(tokens.colors.fg1),
            ),
            SizedBox(height: tokens.spacing.x2),
            DecoratedBox(
              decoration: BoxDecoration(
                color: tokens.colors.bg1,
                borderRadius: BorderRadius.circular(tokens.radii.card),
                border: Border.all(color: tokens.colors.line),
              ),
              child: Padding(
                padding: EdgeInsets.fromLTRB(
                  tokens.spacing.x3,
                  tokens.spacing.x1,
                  tokens.spacing.x1,
                  tokens.spacing.x1,
                ),
                child: Row(
                  children: <Widget>[
                    Expanded(
                      child: Text(
                        command,
                        key: const Key('onboarding-ready-command'),
                        style: tokens.typography.mono13.tinted(
                          tokens.colors.fg0,
                        ),
                      ),
                    ),
                    HButton(
                      key: const Key('onboarding-ready-copy'),
                      variant: HButtonVariant.ghost,
                      onPressed: callbacks.onCopyCommand == null
                          ? null
                          : () => callbacks.onCopyCommand!(command),
                      child: Text(l10n.onboardingReadyCopy),
                    ),
                  ],
                ),
              ),
            ),
            SizedBox(height: tokens.spacing.x5),
          ],
          Text(
            // Unter einer Sperre lässt sich nicht „alles davon" ändern.
            updates != null && updates.locked && updateAgents.isNotEmpty
                ? l10n.onboardingReadySettingsLocked
                : l10n.onboardingReadySettings,
            key: const Key('onboarding-ready-settings'),
            style: tokens.typography.ui12.tinted(tokens.colors.fg2),
          ),
        ],
      ),
    );
  }
}
