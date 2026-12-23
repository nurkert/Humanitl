/// Screen 3 of the first-run flow (GitHub #190): which agents to use.
///
/// One tile per known agent, two beside each other where they fit (GitHub
/// #274): a box with its name, one line about it and where it is now.
/// Nothing is preselected except agents found on this computer. A chosen agent that is not installed says that it will be
/// installed in isolation; one found on this computer offers the quiet
/// choice between that program and a separate copy in isolation. Where an
/// install in isolation cannot happen on this system, one line says why and
/// what works instead.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/equal_rows.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/stage/stage_frame.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'refusal_line.dart';

/// The choice of the agents.
class AgentsScreen extends StatelessWidget {
  /// Creates the screen.
  const AgentsScreen({required this.view, required this.callbacks, super.key});

  /// What to show.
  final OnboardingView view;

  /// What the person does.
  final OnboardingCallbacks callbacks;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final VoidCallback? next = view.busy ? null : callbacks.onContinue;
    final Diagnostic? refusal = view.refusal;
    return StageFrame(
      heading: StageHeading(title: l10n.onboardingAgentsTitle),
      onPrimary: next,
      onBack: callbacks.onBack,
      footer: StageActions(
        onBack: callbacks.onBack,
        primary: HButton(
          key: const Key('onboarding-primary'),
          variant: HButtonVariant.primary,
          size: HButtonSize.md,
          onPressed: next,
          child: Text(
            view.installs
                ? l10n.onboardingInstallAndContinue
                : l10n.onboardingContinue,
          ),
        ),
      ),
      child: StageInset(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            if (refusal != null) OnboardingRefusalLine(refusal: refusal),
            _TileGrid(
              tiles: <Widget>[
                for (final OnboardingAgent agent in view.agents)
                  _AgentTile(
                    key: ValueKey<String>('onboarding-agent-${agent.id}'),
                    agent: agent,
                    callbacks: callbacks,
                  ),
              ],
            ),
            // Was „Weiter" ohne Agenten heißt (GitHub #269).
            if (view.chosenAgents.isEmpty)
              Padding(
                padding: EdgeInsets.only(top: tokens.spacing.x4),
                child: Text(
                  l10n.onboardingNoAgentLater,
                  key: const Key('onboarding-agents-none'),
                  style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// The tiles, two in a row and equally tall, or one below the other where
/// two would be too narrow for a German sentence.
class _TileGrid extends StatelessWidget {
  const _TileGrid({required this.tiles});

  final List<Widget> tiles;

  /// The least width of a tile beside another.
  static const double tileMinWidth = 280;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    // So weit wie zwei Stufenkarten, die für ihren Fokusring je Seite
    // [HFocusRing.width] freihalten.
    final double gap = tokens.spacing.x2 + 2 * HFocusRing.width;
    // Eine größere Schrift braucht mehr Breite.
    return EqualRows(
      columns: 2,
      minWidth: MediaQuery.textScalerOf(context).scale(tileMinWidth),
      gap: gap,
      children: tiles,
    );
  }
}

/// One agent: the box with its name, its line, its state, and what the
/// choice means.
class _AgentTile extends StatelessWidget {
  const _AgentTile({required this.agent, required this.callbacks, super.key});

  final OnboardingAgent agent;

  final OnboardingCallbacks callbacks;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String prefix = 'onboarding-agent-${agent.id}';
    final String about = _about(l10n);
    final bool offerSource =
        agent.selected &&
        agent.presence == OnboardingAgentPresence.onThisComputer &&
        agent.installableInIsolation;
    final String? note = _note(l10n);
    final TextStyle line = tokens.typography.ui12.tinted(tokens.colors.fg1);
    void toggle() => callbacks.onUseAgent?.call(agent.id, !agent.selected);
    // Eine Gruppe je Kachel: `Tab` geht erst durch alles, was zu einem
    // Agenten gehört, und dann zum nächsten.
    return FocusTraversalGroup(
      child: MouseRegion(
        cursor: agent.choosable ? SystemMouseCursors.click : MouseCursor.defer,
        // Die ganze Kachel nimmt den Zeiger; Taste und Vorleser haben das
        // Kästchen, ein zweiter Halt sagte dasselbe noch einmal.
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          excludeFromSemantics: true,
          onTap: agent.choosable ? toggle : null,
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: agent.selected
                  ? isolationCardSelectedFill(tokens)
                  : tokens.colors.bg1,
              borderRadius: BorderRadius.circular(tokens.radii.card),
              border: Border.all(
                color: agent.selected
                    ? tokens.colors.accent
                    : tokens.colors.line,
              ),
            ),
            child: Padding(
              padding: EdgeInsets.fromLTRB(
                tokens.spacing.x4,
                tokens.spacing.x2,
                tokens.spacing.x4,
                tokens.spacing.x3,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  HCheckbox(
                    key: ValueKey<String>('$prefix-use'),
                    label: agent.name,
                    value: agent.selected,
                    enabled: agent.choosable,
                    onChanged: (bool use) =>
                        callbacks.onUseAgent?.call(agent.id, use),
                  ),
                  Padding(
                    // Unter dem Namen, nicht unter dem Kästchen.
                    padding: EdgeInsets.only(
                      left: tokens.sizes.tick + tokens.spacing.x2 + 2,
                    ),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        if (about.isNotEmpty)
                          Text(
                            about,
                            key: ValueKey<String>('$prefix-about'),
                            style: line,
                          ),
                        SizedBox(height: tokens.spacing.x2),
                        // „Wird in Isolation installiert" sagt mit, dass der
                        // Agent noch fehlt; beides untereinander ließe die
                        // Kachel beim Anhaken wachsen.
                        if (!_installs)
                          Text(
                            _presence(l10n),
                            key: ValueKey<String>('$prefix-presence'),
                            style: line,
                          ),
                        if (note != null)
                          Padding(
                            padding: EdgeInsets.only(
                              top: _installs ? 0 : tokens.spacing.x1,
                            ),
                            child: Text(
                              note,
                              key: ValueKey<String>('$prefix-note'),
                              style: _installs
                                  ? line.tinted(tokens.colors.fg0)
                                  : line,
                            ),
                          ),
                      ],
                    ),
                  ),
                  if (offerSource) ...<Widget>[
                    SizedBox(height: tokens.spacing.x1),
                    // Der Ring steht auf der Kante des Namens; den Rest der
                    // Einrückung bringt der Knopf mit.
                    Padding(
                      padding: EdgeInsets.only(left: tokens.spacing.x4 - 4),
                      child: _SourceChoice(
                        prefix: prefix,
                        agent: agent.name,
                        source: agent.source,
                        onSelect: (OnboardingAgentSource source) =>
                            callbacks.onAgentSource?.call(agent.id, source),
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// What the agent is, in the language of the interface (GitHub #271). An
  /// agent this build does not know keeps the sentence of the background
  /// service, marked as untranslated outside English.
  String _about(AppLocalizations l10n) {
    final String known = l10n.agentAbout(agent.id);
    return known.isEmpty ? untranslatedSentence(l10n, agent.about) : known;
  }

  /// Whether going on installs this agent in isolation.
  bool get _installs =>
      agent.isolationUnavailable == null &&
      agent.selected &&
      agent.willInstall &&
      agent.presence == OnboardingAgentPresence.notInstalled;

  String _presence(AppLocalizations l10n) => switch (agent.presence) {
    OnboardingAgentPresence.onThisComputer => l10n.onboardingAgentFound,
    OnboardingAgentPresence.installedInIsolation =>
      l10n.onboardingAgentInIsolation,
    OnboardingAgentPresence.notInstalled => l10n.onboardingAgentNotInstalled,
  };

  /// The one line under the row: why it cannot be installed in isolation
  /// and what works, or that choosing it installs it.
  String? _note(AppLocalizations l10n) {
    if (agent.isolationUnavailable
        case final OnboardingIsolationUnavailable block) {
      final String why = switch (block) {
        OnboardingIsolationUnavailable.noRecipe => l10n.onboardingAgentNoRecipe,
        OnboardingIsolationUnavailable.macos =>
          l10n.onboardingAgentNoIsolationMacos,
        OnboardingIsolationUnavailable.ownKernel =>
          l10n.onboardingAgentOwnKernel(
            isolationLevelName(l10n, IsolationLevel.kernel),
          ),
      };
      final String? works = switch (agent.presence) {
        OnboardingAgentPresence.onThisComputer =>
          l10n.onboardingAgentUsesHostCopy,
        OnboardingAgentPresence.installedInIsolation =>
          block == OnboardingIsolationUnavailable.ownKernel
              ? l10n.onboardingAgentChooseOtherLevel
              : null,
        OnboardingAgentPresence.notInstalled =>
          l10n.onboardingAgentInstallOnHost,
      };
      return works == null ? why : '$why $works';
    }
    return _installs ? l10n.onboardingAgentWillInstall : null;
  }
}

/// The quiet choice of an agent found on this computer: that program, or a
/// separate copy in isolation. Two rows with a round mark, so a long German
/// label wraps instead of running out of a segmented control.
class _SourceChoice extends StatelessWidget {
  const _SourceChoice({
    required this.prefix,
    required this.agent,
    required this.source,
    required this.onSelect,
  });

  final String prefix;
  final String agent;
  final OnboardingAgentSource source;
  final ValueChanged<OnboardingAgentSource> onSelect;

  static String _word(AppLocalizations l10n, OnboardingAgentSource source) =>
      switch (source) {
        OnboardingAgentSource.onThisComputer => l10n.onboardingAgentSourceHost,
        OnboardingAgentSource.inIsolation =>
          l10n.onboardingAgentSourceIsolation,
      };

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        for (final OnboardingAgentSource option
            in OnboardingAgentSource.values) ...<Widget>[
          Semantics(
            inMutuallyExclusiveGroup: true,
            checked: option == source,
            child: HButton(
              key: ValueKey<String>('$prefix-source-${option.name}'),
              variant: HButtonVariant.ghost,
              leading: _Ring(selected: option == source),
              onPressed: () => onSelect(option),
              semanticsLabel: l10n.controlFor(_word(l10n, option), agent),
              child: Text(_word(l10n, option)),
            ),
          ),
          // Warum jemand das wählen würde, unter dem Wort der Wahl.
          if (option == OnboardingAgentSource.inIsolation)
            Padding(
              padding: EdgeInsets.only(
                left:
                    HButtonSize.sm.paddingIn(tokens) +
                    tokens.sizes.tick +
                    tokens.spacing.x2,
              ),
              child: Text(
                l10n.onboardingAgentSourceIsolationWhy,
                key: ValueKey<String>('$prefix-source-why'),
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ),
        ],
      ],
    );
  }
}

/// The round mark of a choice of one, as on the isolation cards.
class _Ring extends StatelessWidget {
  const _Ring({required this.selected});

  final bool selected;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return SizedBox.square(
      dimension: tokens.sizes.tick - 2,
      child: DecoratedBox(
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          border: Border.all(
            color: selected ? tokens.colors.accent : tokens.colors.fg2,
            width: selected ? 4 : 1.5,
          ),
        ),
      ),
    );
  }
}
