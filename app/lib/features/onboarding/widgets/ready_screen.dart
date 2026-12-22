/// Screen 5 of the first-run flow (GitHub #190): what was set, as a
/// checklist ([ReadyChecklist], GitHub #274), and the two ways to start:
/// "Open a folder", the primary action, and the command line
/// `humanitl <agent>` to copy. An agent skipped on the install screen
/// stands as not set up, with the two ways to set it up later: Settings or
/// `humanitl agents install <agent>`; one that is installed and failed its
/// sign-in stands as not signed in, with `humanitl agents login <agent>`
/// (GitHub #229). One the Node.js of this computer cannot run names what
/// helps instead, an older version or a newer Node.js (GitHub #307).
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
import '../../../core/ui/agents/install_programs_fix.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/shell_command.dart';
import '../../../core/ui/stage/stage_frame.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'agent_state.dart';
import 'agent_updates_question.dart';
import 'ready_checklist.dart';
import 'refusal_line.dart';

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
    final List<OnboardingAgent> ready = view.ready;
    final String? command = ready.isEmpty
        ? null
        : '${commandLineProgram()} ${ready.first.id}';
    final OnboardingUpdates? updates = view.updates;
    final List<OnboardingAgent> updateAgents = view.updateAgents;
    return StageFrame(
      heading: StageHeading(title: l10n.onboardingReadyTitle),
      onPrimary: callbacks.onOpenFolder,
      onBack: callbacks.onBack,
      footer: StageActions(
        onBack: callbacks.onBack,
        primary: HButton(
          key: const Key('onboarding-primary'),
          variant: HButtonVariant.primary,
          size: HButtonSize.md,
          onPressed: callbacks.onOpenFolder,
          child: Text(l10n.onboardingOpenFolder),
        ),
      ),
      child: StageInset(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            if (view.refusal case final Diagnostic refusal)
              OnboardingRefusalLine(refusal: refusal),
            ReadyChecklist(items: _items(tokens, l10n)),
            SizedBox(height: tokens.spacing.x6),
            if (updates != null && updateAgents.isNotEmpty) ...<Widget>[
              AgentUpdatesQuestion(
                updates: updates,
                agents: updateAgents,
                onChoose: callbacks.onChooseUpdates,
              ),
              SizedBox(height: tokens.spacing.x6),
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
              style: tokens.typography.ui12.tinted(tokens.colors.fg1),
            ),
          ],
        ),
      ),
    );
  }

  /// The isolation level, then every agent the run chose or skipped.
  List<ReadyItem> _items(HTokens tokens, AppLocalizations l10n) {
    final IsolationLevel? level = view.isolation.chosen;
    final List<OnboardingAgent> rows = view.installRows;
    return <ReadyItem>[
      // Ohne gesetzte Stufe fehlt ihre Zeile, statt leer dazustehen.
      if (level != null)
        ReadyItem(
          id: 'level',
          mark: const AgentStateMark(progress: OnboardingAgentProgress.ready),
          name: l10n.isolationCardsTitle,
          state: isolationLevelName(l10n, level),
        ),
      for (final OnboardingAgent agent in rows) _agent(tokens, l10n, agent),
      if (rows.isEmpty)
        ReadyItem(
          id: 'no-agent',
          mark: StateDot(filled: false, color: tokens.colors.lineStrong),
          name: l10n.onboardingStepAgents,
          state: l10n.onboardingReadyNoAgentOnly,
          note: l10n.onboardingNoAgentLater,
          noteKey: const Key('onboarding-ready-no-agent-note'),
        ),
    ];
  }

  /// What gets [agent] going after a finding about Node.js: the command for
  /// an older version that runs, otherwise the page Node.js comes from.
  String _nodeNote(AppLocalizations l10n, String agent, Diagnostic finding) {
    final FixAction? fix = installStepFix(finding);
    if (fix case FixActionCopyCommand(:final String command)) {
      return l10n.onboardingReadyNodeOlder(agent, command);
    }
    final String page = fix is FixActionOpenUrl ? fix.url : nodeDownloadPage;
    return finding.code == nodeMissingCode
        ? l10n.onboardingReadyNodeMissing(agent, page)
        : l10n.onboardingReadyNodeNewer(agent, page);
  }

  ReadyItem _agent(
    HTokens tokens,
    AppLocalizations l10n,
    OnboardingAgent agent,
  ) {
    final bool later =
        agent.progress == OnboardingAgentProgress.signInLater ||
        agent.progress == OnboardingAgentProgress.signInEnded ||
        agent.progress == OnboardingAgentProgress.installed;
    // Wartet noch auf seine Installation: Die App startet sie von hier aus
    // (GitHub #274).
    final bool follows =
        !agent.skipped &&
        agent.willInstall &&
        agent.progress == OnboardingAgentProgress.waiting;
    // Wer „Weiter" nahm, solange ein Agent wartete oder scheiterte, findet
    // hier denselben nächsten Schritt wie an einem ausgelassenen.
    final bool open =
        agent.skipped ||
        agent.progress == OnboardingAgentProgress.failed ||
        agent.progress == OnboardingAgentProgress.waiting;
    return ReadyItem(
      id: agent.id,
      mark: AgentStateMark(progress: agent.progress, skipped: agent.skipped),
      name: agent.name,
      state: agentStateWord(
        l10n,
        agent.progress,
        skipped: agent.skipped,
        installed: agent.installed,
        interrupted: agent.interrupted,
        failure: agent.failure,
      ),
      note: switch (agent) {
        _ when !open && !later => null,
        _ when follows => l10n.onboardingReadyFollows(agent.name),
        // Den Befehl der Installation wiese dasselbe Node.js wieder ab
        // (GitHub #307): hier steht der Schritt, der hilft.
        _ when isNodeFinding(agent.failure) => _nodeNote(
          l10n,
          agent.name,
          agent.failure!,
        ),
        _ when later || agent.installed => l10n.onboardingReadySkippedSignIn(
          agent.name,
          signInCommandOf(agent.id),
        ),
        _ => l10n.onboardingReadySkipped(
          agent.name,
          installCommandOf(agent.id),
        ),
      },
      noteKey: ValueKey<String>('onboarding-ready-skipped-${agent.id}'),
    );
  }
}
