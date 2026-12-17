/// Screen 3 of the first-run flow (GitHub #190): which agents to use.
///
/// One row per known agent: its name, one line about it, where it is now,
/// and the box "Use". Nothing is preselected except agents found on this
/// computer. A chosen agent that is not installed says that it will be
/// installed in isolation; one found on this computer offers the quiet
/// choice between that program and a separate copy in isolation. Where an
/// install in isolation cannot happen on this system, one line says why and
/// what works instead.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'onboarding_frame.dart';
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
    return OnboardingFrame(
      step: OnboardingStep.agents,
      onPrimary: next,
      onBack: callbacks.onBack,
      footer: OnboardingActions(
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
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          OnboardingHeading(title: l10n.onboardingAgentsTitle),
          if (refusal != null) OnboardingRefusalLine(refusal: refusal),
          for (final OnboardingAgent agent in view.agents) ...<Widget>[
            if (agent != view.agents.first) SizedBox(height: tokens.spacing.x2),
            _AgentRow(
              key: ValueKey<String>('onboarding-agent-${agent.id}'),
              agent: agent,
              callbacks: callbacks,
            ),
          ],
        ],
      ),
    );
  }
}

/// One agent: name, line, state, "Use", and what the choice means.
class _AgentRow extends StatelessWidget {
  const _AgentRow({required this.agent, required this.callbacks, super.key});

  final OnboardingAgent agent;

  final OnboardingCallbacks callbacks;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String prefix = 'onboarding-agent-${agent.id}';
    final String about = agent.about;
    final bool offerSource =
        agent.selected &&
        agent.presence == OnboardingAgentPresence.onThisComputer &&
        agent.installableInIsolation;
    final String? note = _note(l10n);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: tokens.colors.bg1,
        borderRadius: BorderRadius.circular(tokens.radii.card),
        border: Border.all(
          color: agent.selected ? tokens.colors.lineStrong : tokens.colors.line,
        ),
      ),
      child: Padding(
        padding: EdgeInsets.fromLTRB(
          tokens.spacing.x4,
          tokens.spacing.x3,
          tokens.spacing.x3,
          tokens.spacing.x3,
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Wrap(
                        spacing: tokens.spacing.x3,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: <Widget>[
                          Text(
                            agent.name,
                            key: ValueKey<String>('$prefix-name'),
                            style: tokens.typography.ui13.medium.tinted(
                              tokens.colors.fg0,
                            ),
                          ),
                          Text(
                            _presence(l10n),
                            key: ValueKey<String>('$prefix-presence'),
                            style: tokens.typography.ui12.tinted(
                              agent.presence ==
                                      OnboardingAgentPresence.notInstalled
                                  ? tokens.colors.fg2
                                  : tokens.colors.fg1,
                            ),
                          ),
                        ],
                      ),
                      if (about.isNotEmpty) ...<Widget>[
                        SizedBox(height: tokens.spacing.x1),
                        Text(
                          about,
                          key: ValueKey<String>('$prefix-about'),
                          style: tokens.typography.ui12.tinted(
                            tokens.colors.fg1,
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
                SizedBox(width: tokens.spacing.x3),
                // Das Kästchen legt seine Beschriftung in ein `Expanded`;
                // `IntrinsicWidth` gibt ihm die Breite, die es braucht.
                IntrinsicWidth(
                  child: HCheckbox(
                    key: ValueKey<String>('$prefix-use'),
                    label: l10n.onboardingAgentUse,
                    value: agent.selected,
                    enabled: agent.choosable,
                    onChanged: (bool use) =>
                        callbacks.onUseAgent?.call(agent.id, use),
                  ),
                ),
              ],
            ),
            if (offerSource) ...<Widget>[
              SizedBox(height: tokens.spacing.x2),
              _SourceChoice(
                prefix: prefix,
                source: agent.source,
                onSelect: (OnboardingAgentSource source) =>
                    callbacks.onAgentSource?.call(agent.id, source),
              ),
            ],
            if (note != null) ...<Widget>[
              SizedBox(height: tokens.spacing.x2),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Padding(
                    padding: const EdgeInsets.only(top: 2),
                    child: HGlyphIcon(
                      HGlyph.info,
                      size: 12,
                      color: tokens.colors.fg2,
                    ),
                  ),
                  SizedBox(width: tokens.spacing.x2),
                  Expanded(
                    child: Text(
                      note,
                      key: ValueKey<String>('$prefix-note'),
                      style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                    ),
                  ),
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }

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
    if (agent.selected &&
        agent.willInstall &&
        agent.presence == OnboardingAgentPresence.notInstalled) {
      return l10n.onboardingAgentWillInstall;
    }
    return null;
  }
}

/// The quiet choice of an agent found on this computer: that program, or a
/// separate copy in isolation. Two rows with a round mark, so a long German
/// label wraps instead of running out of a segmented control.
class _SourceChoice extends StatelessWidget {
  const _SourceChoice({
    required this.prefix,
    required this.source,
    required this.onSelect,
  });

  final String prefix;
  final OnboardingAgentSource source;
  final ValueChanged<OnboardingAgentSource> onSelect;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        for (final OnboardingAgentSource option in OnboardingAgentSource.values)
          Semantics(
            inMutuallyExclusiveGroup: true,
            checked: option == source,
            child: HButton(
              key: ValueKey<String>('$prefix-source-${option.name}'),
              variant: HButtonVariant.ghost,
              leading: _Ring(selected: option == source),
              onPressed: () => onSelect(option),
              child: Text(switch (option) {
                OnboardingAgentSource.onThisComputer =>
                  l10n.onboardingAgentSourceHost,
                OnboardingAgentSource.inIsolation =>
                  l10n.onboardingAgentSourceIsolation,
              }),
            ),
          ),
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
      dimension: 12,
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
