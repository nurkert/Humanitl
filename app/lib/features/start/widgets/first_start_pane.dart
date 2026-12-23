/// The first-start screen in the projects tab (HUM-538, ADR-0024 point 3).
///
/// Collapsed it is one card: the line of defaults, "Start" with the focus
/// and "Customize…". Unfolded, the fields of the proposal stand under it,
/// one row each: a label column of fixed width and the options as one
/// segmented row, so the controls of all rows start on the same line. An
/// option the daemon calls not available stays visible and disabled, with
/// its reason under the row; a field a company policy locks stands
/// read-only with the policy named. Every word that is a value (option
/// names, the defaults line) is the daemon's; the labels are the app's.
///
/// No agent installed yet is the normal state of a new machine, not an
/// error (#189): instead of the daemon's `AGENT_001` or `AGENT_008` as a
/// card, the screen says so in one sentence and offers "Set up an agent"
/// as its one primary action; "Start" stays off and names the reason when
/// the pointer rests on it. Under "Customize…" an agent that is not
/// installed is one quiet row with "Set up"; the daemon's sentence on where
/// it looked is the row's hover label.
///
/// `Enter` on "Start" starts. `Enter` on an option chooses it; the choice
/// is taken once the daemon answered the new proposal, and until then
/// "Start" waits (`FirstStart.asking`), so `Enter` in an unfolded field
/// never starts with a choice that is not committed yet.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/config_providers.dart';
import '../../../core/ipc/connection.dart';
import '../../../core/ui/cloud_inference_tag.dart';
import '../../../core/ipc/sandbox_backends_feed.dart';
import '../../../core/ui/hover_label.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../providers/first_start.dart';
import '../setup/setup_steps.dart';
import 'setup/setup_link.dart';
import 'start_diagnostic.dart';
import 'start_page.dart';

/// Width of the label column of the unfolded fields.
const double _labelColumn = 132;

/// The first-start screen for [state].
class FirstStartPane extends ConsumerStatefulWidget {
  /// Creates the screen.
  const FirstStartPane({required this.state, super.key});

  /// What the screen shows.
  final FirstStart state;

  @override
  ConsumerState<FirstStartPane> createState() => _FirstStartPaneState();
}

class _FirstStartPaneState extends ConsumerState<FirstStartPane> {
  final FocusNode _cancel = FocusNode(debugLabel: 'first-start-cancel');

  /// The one thing to do here: "Start", or the way into the setup.
  final FocusNode _action = FocusNode(debugLabel: 'first-start-action');
  bool _expanded = false;

  @override
  void initState() {
    super.initState();
    // Was diesen Bildschirm öffnete, ist weg, und der Fokus fiele auf das
    // Bedienelement davor zurück, etwa den Knopf, der das Fenster schließt
    // (GitHub #325).
    _focus(() => true);
    // Ohne Hintergrunddienst nimmt die Aktion keinen Fokus an; er wartet auf
    // „Abbrechen" und geht weiter, sobald sie es kann.
    ref.listenManual<bool>(linkLiveProvider, (bool? was, bool live) {
      if (live) {
        _focus(_cancelHasFocus);
      }
    });
  }

  @override
  void didUpdateWidget(FirstStartPane old) {
    super.didUpdateWidget(old);
    if (old.state.proposal == null && widget.state.proposal != null) {
      _focus(_cancelHasFocus);
    }
  }

  @override
  void dispose() {
    _cancel.dispose();
    _action.dispose();
    super.dispose();
  }

  bool _cancelHasFocus() => _cancel.hasFocus;

  /// Puts the focus on the first control of this screen when [wanted] still
  /// says so after the frame: its action, "Cancel" until that is there and
  /// can be pressed.
  void _focus(bool Function() wanted) {
    WidgetsBinding.instance.addPostFrameCallback((Duration _) {
      if (mounted && wanted()) {
        final bool ready =
            (_action.context?.mounted ?? false) && _action.canRequestFocus;
        (ready ? _action : _cancel).requestFocus();
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final FirstStart state = widget.state;
    final StartProposal? proposal = state.proposal;
    final FirstStartNotifier notifier = ref.read(firstStartProvider.notifier);
    final String name = proposal?.displayName ?? '';
    // Mit gesetztem `agent.command` heißt `AGENT_001` „falscher Pfad", nicht
    // „nichts installiert"; der Befund bleibt dann eine Karte (#189).
    final bool commandSet = agentCommandSet(ref.watch(configProvider).value);
    final List<Diagnostic> missing = proposal == null
        ? const <Diagnostic>[]
        : notInstalledFindings(proposal, commandSet: commandSet);
    final String? noAgent = proposal == null || missing.isEmpty
        ? null
        : notInstalledSentence(l10n, proposal);
    return StartPage(
      key: const Key('first-start'),
      title: name.isEmpty ? l10n.startNavProjects : name,
      subtitle: HMiddleEllipsis(
        proposal?.path ?? state.path,
        key: const Key('first-start-path'),
        style: tokens.typography.mono11.tinted(tokens.colors.fg2),
      ),
      // Ohne Agent verspricht die Einleitung keinen Start mit Enter (#189).
      intro: state.projectId.isNotEmpty
          ? l10n.firstStartChangeIntro
          : missing.isNotEmpty
          ? l10n.firstStartIntroNoAgent
          : l10n.firstStartIntro,
      action: HButton(
        key: const Key('first-start-cancel'),
        variant: HButtonVariant.ghost,
        focusNode: _cancel,
        onPressed: notifier.cancel,
        child: Text(l10n.firstStartCancel),
      ),
      children: <Widget>[
        if (proposal != null && missing.isNotEmpty)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x4),
            child: _NoAgent(
              proposal: proposal,
              findings: missing,
              sentence: noAgent!,
              focusNode: _action,
            ),
          ),
        for (final Diagnostic diagnostic in <Diagnostic>[
          ...?proposal?.diagnostics.where(
            (Diagnostic d) => !saysNotInstalled(d, commandSet: commandSet),
          ),
          ...state.diagnostics,
        ])
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x3),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                StartDiagnostic(diagnostic: diagnostic),
                // Ein Befund, den ein Schritt der Einrichtung löst, führt
                // dorthin (GitHub #111).
                if (proposal != null &&
                    setupStepFor(diagnostic.code) != null) ...<Widget>[
                  SizedBox(height: tokens.spacing.x2),
                  SetupLink(
                    path: proposal.path,
                    projectId: proposal.projectId,
                    agent: proposal.field('agent')?.value ?? '',
                    agentName: proposal.field('agent')?.chosen?.label ?? '',
                    findings: <Diagnostic>[diagnostic],
                  ),
                ],
              ],
            ),
          ),
        if (state.otherStartBusy)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x3),
            child: Text(
              l10n.firstStartOtherStartBusy,
              key: const Key('first-start-other-start-busy'),
              style: tokens.typography.ui13.tinted(tokens.colors.fg1),
            ),
          ),
        if (proposal == null)
          state.asking ? const HSkeleton(rows: 2) : const SizedBox.shrink()
        else ...<Widget>[
          _Summary(
            proposal: proposal,
            state: state,
            expanded: _expanded,
            onToggle: () => setState(() => _expanded = !_expanded),
            onStart: () => unawaited(notifier.start()),
            live: startLive(ref),
            noAgent: noAgent,
            focusNode: noAgent == null ? _action : null,
          ),
          if (_expanded) ...<Widget>[
            SizedBox(height: tokens.spacing.x5),
            StartSectionLabel(text: l10n.firstStartChoiceTitle),
            // Eingefroren keine Wahl: Jede fragte den Hintergrunddienst
            // (#149).
            dimWhenOff(
              off: !startLive(ref),
              child: _Fields(
                proposal: proposal,
                commandSet: commandSet,
                enabled: !state.saving && startLive(ref),
              ),
            ),
          ],
        ],
      ],
    );
  }
}

/// The collapsed screen: the defaults over "Start" and "Customize…".
class _Summary extends StatelessWidget {
  const _Summary({
    required this.proposal,
    required this.state,
    required this.expanded,
    required this.onToggle,
    required this.onStart,
    required this.live,
    required this.noAgent,
    this.focusNode,
  });

  final StartProposal proposal;
  final FirstStart state;
  final bool expanded;
  final VoidCallback onToggle;
  final VoidCallback onStart;

  /// False while the connection is frozen (#149): "Start" is off.
  final bool live;

  /// The sentence why no agent can start yet, or null (#189): "Start" is
  /// then off and quiet, the way into the setup above is the primary
  /// action, and the sentence is the hover label and tooltip of "Start".
  final String? noAgent;

  /// The focus of "Start", when it is the action of the screen.
  final FocusNode? focusNode;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final CloudInference? cloud = proposal.cloudInference;
    return StartCard(
      child: Padding(
        padding: EdgeInsets.all(tokens.spacing.x5),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Text(
              l10n.firstStartDefaults.toUpperCase(),
              style: tokens.typography.ui11
                  .copyWith(fontWeight: FontWeight.w600, letterSpacing: 0.6)
                  .tinted(tokens.colors.fg2),
            ),
            SizedBox(height: tokens.spacing.x2),
            Text(
              defaultsText(proposal),
              key: const Key('first-start-defaults'),
              style: tokens.typography.ui14.tinted(tokens.colors.fg0),
            ),
            if (cloud != null) ...<Widget>[
              SizedBox(height: tokens.spacing.x3),
              Align(
                alignment: Alignment.centerLeft,
                child: CloudInferenceTag(cloud: cloud),
              ),
            ],
            SizedBox(height: tokens.spacing.x5),
            Row(
              children: <Widget>[
                HoverLabel(
                  key: const Key('first-start-start-reason'),
                  label: noAgent ?? '',
                  enabled: noAgent != null,
                  side: HoverLabelSide.below,
                  // Der Grund als Tooltip, nicht als Name: Der Knopf heißt
                  // für den Screenreader weiter „Start".
                  child: Semantics(
                    key: const Key('first-start-start-tooltip'),
                    tooltip: noAgent,
                    child: dimWhenOff(
                      off: !live,
                      child: HButton(
                        key: const Key('first-start-start'),
                        variant: noAgent != null
                            ? HButtonVariant.secondary
                            : HButtonVariant.primary,
                        size: HButtonSize.md,
                        focusNode: focusNode,
                        // Eingefroren (#149): kein Start ohne Hintergrunddienst.
                        onPressed: state.canStart && live && noAgent == null
                            ? onStart
                            : null,
                        child: Text(
                          state.saving ? l10n.startStarting : l10n.startStart,
                        ),
                      ),
                    ),
                  ),
                ),
                SizedBox(width: tokens.spacing.x2),
                HButton(
                  key: const Key('first-start-customize'),
                  size: HButtonSize.md,
                  onPressed: onToggle,
                  leading: Transform.rotate(
                    angle: expanded ? math.pi / 2 : 0,
                    child: HGlyphIcon(
                      HGlyph.chevronRight,
                      size: 14,
                      color: tokens.colors.fg1,
                    ),
                  ),
                  child: Text(l10n.firstStartCustomize),
                ),
                const Spacer(),
                // Ohne Agent startet Enter nichts; der Hinweis wäre
                // sonst ein falsches Versprechen (#189).
                if (noAgent == null) ...<Widget>[
                  ExcludeSemantics(child: HKeyHint(l10n.firstStartEnterKey)),
                  SizedBox(width: tokens.spacing.x1),
                  Text(
                    l10n.firstStartEnterHint,
                    style: tokens.typography.ui12.tinted(tokens.colors.fg2),
                  ),
                ],
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// The findings of [proposal] that only say the chosen agent is not
/// installed yet (#189): the daemon's own ones, else the reasons of the
/// chosen agent option when they say nothing else.
List<Diagnostic> notInstalledFindings(
  StartProposal proposal, {
  bool commandSet = false,
}) {
  final List<Diagnostic> own = <Diagnostic>[
    for (final Diagnostic d in proposal.diagnostics)
      if (saysNotInstalled(d, commandSet: commandSet)) d,
  ];
  if (own.isNotEmpty) {
    return own;
  }
  final ProposalOption? chosen = proposal.field('agent')?.chosen;
  if (chosen != null &&
      !chosen.available &&
      onlyNotInstalled(chosen.reasons, commandSet: commandSet)) {
    return chosen.reasons;
  }
  return const <Diagnostic>[];
}

/// Why the chosen agent cannot start yet, in one sentence: no agent at
/// all is installed, or another one is and only the chosen one is not.
String notInstalledSentence(AppLocalizations l10n, StartProposal proposal) {
  final String name = proposal.field('agent')?.chosen?.label ?? '';
  return anotherAgentAvailable(proposal) && name.isNotEmpty
      ? l10n.firstStartAgentNotInstalled(name)
      : l10n.firstStartNoAgent;
}

/// Whether the proposal offers an agent that can start now.
bool anotherAgentAvailable(StartProposal proposal) =>
    proposal
        .field('agent')
        ?.options
        .any((ProposalOption option) => option.available) ??
    false;

/// The chosen agent is not installed yet: one sentence and the way into
/// the setup.
class _NoAgent extends StatelessWidget {
  const _NoAgent({
    required this.proposal,
    required this.findings,
    required this.sentence,
    required this.focusNode,
  });

  final StartProposal proposal;
  final List<Diagnostic> findings;
  final String sentence;
  final FocusNode focusNode;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final ProposalField? agent = proposal.field('agent');
    return StartCard(
      key: const Key('first-start-no-agent'),
      child: Padding(
        padding: EdgeInsets.symmetric(
          horizontal: tokens.spacing.x5,
          vertical: tokens.spacing.x4,
        ),
        child: Row(
          children: <Widget>[
            Expanded(
              child: Text(
                sentence,
                key: const Key('first-start-no-agent-text'),
                style: tokens.typography.ui14.tinted(tokens.colors.fg0),
              ),
            ),
            SizedBox(width: tokens.spacing.x4),
            SetupLink(
              path: proposal.path,
              projectId: proposal.projectId,
              agent: agent?.value ?? '',
              agentName: agent?.chosen?.label ?? '',
              findings: findings,
              // Ist ein anderer Agent da, geht es um genau diesen einen.
              label: sentence != l10n.firstStartNoAgent
                  ? l10n.startAgentSetup(agent?.chosen?.label ?? '')
                  : l10n.firstStartSetUpAgent,
              primary: true,
              size: HButtonSize.md,
              focusNode: focusNode,
            ),
          ],
        ),
      ),
    );
  }
}

/// The defaults line of the daemon without its lead word `Defaults: `; the
/// card says that itself, in the person's language.
String defaultsText(StartProposal proposal) {
  const String lead = 'Defaults: ';
  final String line = proposal.defaultsLine;
  return line.startsWith(lead) ? line.substring(lead.length) : line;
}

/// The unfolded fields, one row each, divided by hairlines.
class _Fields extends StatelessWidget {
  const _Fields({
    required this.proposal,
    required this.enabled,
    required this.commandSet,
  });

  final StartProposal proposal;
  final bool enabled;

  /// Whether `agent.command` is set (see [saysNotInstalled]).
  final bool commandSet;

  @override
  Widget build(BuildContext context) {
    // A daemon with the source field (#15) offers both sources there,
    // choosable; only without it do they stand as notes under the agent.
    final bool sourceField = proposal.fields.any(
      (ProposalField field) => field.id == 'agent_source',
    );
    return StartCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          for (final (int index, ProposalField field)
              in proposal.fields.indexed) ...<Widget>[
            if (index > 0) const HHairline(),
            if (field.id == 'isolation')
              _IsolationRow(field: field, enabled: enabled)
            else
              _FieldRow(
                field: field,
                enabled: enabled,
                sourceNotes: !sourceField,
                commandSet: commandSet,
              ),
          ],
        ],
      ),
    );
  }
}

/// The label of a field in the person's language; an id this build does
/// not know keeps the daemon's id.
String fieldLabel(AppLocalizations l10n, String id) => switch (id) {
  'agent' => l10n.firstStartFieldAgent,
  'agent_source' => l10n.firstStartFieldSource,
  'folder_mode' => l10n.firstStartFieldFolder,
  'isolation' => l10n.firstStartFieldIsolation,
  'ask_mode' => l10n.firstStartFieldAsk,
  'llm_server' => l10n.firstStartFieldServer,
  'profile' => l10n.firstStartFieldProfile,
  _ => id,
};

/// Why the daemon proposes this agent when no level sets `agent.adapter`
/// (GitHub #200), in the person's language; null for every other origin,
/// which needs no note (`default`, `global`, `project-choice`, ...).
String? agentOriginLabel(AppLocalizations l10n, String origin) =>
    switch (origin) {
      'last_used' => l10n.firstStartAgentLastUsed,
      'only_installed' => l10n.firstStartAgentOnlyInstalled,
      'first_installed' => l10n.firstStartAgentFirstInstalled,
      _ => null,
    };

/// Where the program of the chosen agent comes from, in the person's
/// language; the daemon names the source `host` or `depot`.
String sourceLabel(AppLocalizations l10n, String source) => switch (source) {
  'depot' => l10n.firstStartSourceDepot,
  _ => l10n.firstStartSourceHost,
};

/// The short name of a source of an agent program.
String sourceName(AppLocalizations l10n, String source) => switch (source) {
  'depot' => l10n.firstStartSourceNameDepot,
  _ => l10n.firstStartSourceNameHost,
};

/// One field: label, options, and the lines under them.
class _FieldRow extends ConsumerWidget {
  const _FieldRow({
    required this.field,
    required this.enabled,
    required this.sourceNotes,
    required this.commandSet,
  });

  final ProposalField field;
  final bool enabled;

  /// Whether the sources of the chosen agent stand as notes under the
  /// agent: only for a daemon without the source field.
  final bool sourceNotes;

  /// Whether `agent.command` is set (see [saysNotInstalled]).
  final bool commandSet;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final ProposalOption? chosen = field.chosen;
    final SettingsLock? lock = field.lock;
    final List<Widget> notes = <Widget>[
      if (lock != null)
        _Note(
          key: Key('first-start-locked-${field.id}'),
          glyph: HGlyph.lock,
          color: tokens.colors.fg2,
          text: l10n.firstStartLockedBy(lock.lockedBy),
        ),
      // Warum dieser Agent vorgeschlagen ist, wenn ihn keine Ebene setzt
      // (GitHub #200): zuletzt benutzt, der einzige installierte.
      if (field.id == 'agent' && lock == null)
        if (agentOriginLabel(l10n, field.origin) case final String why)
          _Note(
            key: const Key('first-start-agent-origin'),
            glyph: HGlyph.info,
            color: tokens.colors.fg2,
            text: why,
          ),
      if (field.id == 'agent' && sourceNotes && chosen != null)
        ..._sourceNotes(tokens, l10n, chosen),
      if (lock == null)
        for (final ProposalOption option in field.options)
          if (!option.available &&
              onlyNotInstalled(option.reasons, commandSet: commandSet))
            _NotInstalled(
              key: Key('first-start-reason-${field.id}-${option.value}'),
              label: _optionName(l10n, field, option),
              reason: _reason(l10n, option.reasons),
              action: field.id == 'agent'
                  ? SetupLink(
                      path: ref.read(firstStartProvider)?.path ?? '',
                      projectId: ref.read(firstStartProvider)?.projectId ?? '',
                      agent: option.value,
                      agentName: option.label,
                      findings: option.reasons,
                      label: l10n.firstStartSetUp,
                    )
                  : null,
            )
          else if (!option.available)
            _Note(
              key: Key('first-start-reason-${field.id}-${option.value}'),
              glyph: HGlyph.triangleAlert,
              color: tokens.colors.warning,
              text: l10n.firstStartUnavailable(
                option.label,
                _reason(l10n, option.reasons),
              ),
              // Ein Agent, den die Einrichtung bereitmachen kann, bekommt
              // den Weg dorthin (GitHub #111).
              action: field.id == 'agent' && leadsIntoSetup(option.reasons)
                  ? SetupLink(
                      path: ref.read(firstStartProvider)?.path ?? '',
                      projectId: ref.read(firstStartProvider)?.projectId ?? '',
                      agent: option.value,
                      agentName: option.label,
                      findings: option.reasons,
                    )
                  : null,
            ),
    ];
    final Widget control = switch (field) {
      _ when lock != null => _LockedValue(field: field, chosen: chosen),
      _ when field.options.isEmpty => Text(
        l10n.firstStartNoOption,
        style: tokens.typography.ui13.tinted(tokens.colors.fg2),
      ),
      _ => SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        child: HSegmented<String>(
          key: Key('first-start-options-${field.id}'),
          enabled: enabled,
          selected: field.value,
          options: <HSegmentOption<String>>[
            for (final ProposalOption option in field.options)
              HSegmentOption<String>(
                value: option.value,
                label: option.label,
                enabled: option.available,
              ),
          ],
          onSelect: (String value) {
            for (final ProposalOption option in field.options) {
              if (option.value == value) {
                unawaited(
                  ref.read(firstStartProvider.notifier).choose(field, option),
                );
              }
            }
          },
        ),
      ),
    };
    // Beschriftung und Control stehen in einer Zeile und auf derselben
    // Mitte; die Hinweise darunter beginnen an der Kante der Controls.
    return Padding(
      key: Key('first-start-field-${field.id}'),
      padding: EdgeInsets.symmetric(
        horizontal: tokens.spacing.x4,
        vertical: tokens.spacing.x3,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          ConstrainedBox(
            constraints: BoxConstraints(minHeight: tokens.sizes.hitMin),
            child: Row(
              children: <Widget>[
                SizedBox(
                  width: _labelColumn,
                  child: Text(
                    fieldLabel(l10n, field.id),
                    style: tokens.typography.ui13
                        .copyWith(fontWeight: FontWeight.w600)
                        .tinted(tokens.colors.fg1),
                  ),
                ),
                Flexible(child: control),
              ],
            ),
          ),
          for (final Widget note in notes)
            Padding(
              padding: EdgeInsets.only(
                left: _labelColumn,
                top: tokens.spacing.x2,
              ),
              child: note,
            ),
        ],
      ),
    );
  }

  /// Both sources of the chosen agent with their state, for a daemon
  /// without the source field (before #15): the one a start uses first,
  /// then the other; a source without the program names why.
  static List<Widget> _sourceNotes(
    HTokens tokens,
    AppLocalizations l10n,
    ProposalOption chosen,
  ) {
    if (chosen.sources.isEmpty) {
      return <Widget>[
        if (chosen.source.isNotEmpty)
          _Note(
            key: Key('first-start-source-${chosen.source}'),
            glyph: HGlyph.info,
            color: tokens.colors.fg2,
            text: sourceLabel(l10n, chosen.source),
          ),
      ];
    }
    final List<AgentSourceOption> ordered = <AgentSourceOption>[
      ...chosen.sources.where((AgentSourceOption s) => s.selected),
      ...chosen.sources.where((AgentSourceOption s) => !s.selected),
    ];
    return <Widget>[
      for (final AgentSourceOption source in ordered)
        _Note(
          key: Key('first-start-source-${source.source}'),
          glyph: source.available ? HGlyph.info : HGlyph.triangleAlert,
          color: source.available ? tokens.colors.fg2 : tokens.colors.warning,
          text: switch ((source.selected, source.available)) {
            (true, true) => sourceLabel(l10n, source.source),
            (true, false) => l10n.firstStartUnavailable(
              sourceLabel(l10n, source.source),
              _reason(l10n, source.reasons),
            ),
            (false, true) => l10n.firstStartSourceReady(
              sourceName(l10n, source.source),
            ),
            (false, false) => l10n.firstStartUnavailable(
              sourceName(l10n, source.source),
              _reason(l10n, source.reasons),
            ),
          },
        ),
    ];
  }

  /// The name of [option] in a line under its field: a source in the
  /// person's language, any other option as the daemon labels it.
  static String _optionName(
    AppLocalizations l10n,
    ProposalField field,
    ProposalOption option,
  ) => switch (field.id) {
    'agent_source' => sourceName(l10n, option.value),
    _ => option.label,
  };

  /// The cause of the first reason in the person's language.
  static String _reason(AppLocalizations l10n, List<Diagnostic> reasons) {
    if (reasons.isEmpty) {
      return '';
    }
    final DiagnosticText text = DiagnosticL10n.resolve(reasons.first, l10n);
    return text.causeWithOriginal(l10n);
  }
}

/// The field "Isolation" as the three isolation level cards (GitHub #156).
///
/// The cards show what `SandboxBackends` says about each level; which level
/// can be chosen here and what choosing it writes are the daemon's proposal:
/// each option of the field carries the name of its level as its value and
/// the pairs `sandbox.backend` and `sandbox.min_isolation`. A card is chosen
/// with the option of its level, through the same `choose` as every other
/// field, and "Start" saves the pairs (`Projects.save_choice`). Without an
/// answer of `SandboxBackends` (a daemon before it, or none yet) the field
/// stays the segmented row of the other fields.
class _IsolationRow extends ConsumerWidget {
  const _IsolationRow({required this.field, required this.enabled});

  final ProposalField field;
  final bool enabled;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final SandboxBackendList? list = ref
        .watch(sandboxBackendsProvider(null))
        .value;
    final Map<IsolationLevel, ProposalOption> byLevel =
        <IsolationLevel, ProposalOption>{
          for (final ProposalOption option in field.options)
            for (final IsolationLevel level in IsolationLevel.values)
              if (level.name == option.value) level: option,
        };
    // Ohne Liste, oder von einem Daemon, dessen Optionen noch keine Stufe
    // nennen (vor GitHub #156: `shared_kernel`), bleibt das Feld die Zeile
    // mit Segmenten.
    if (list == null || byLevel.isEmpty) {
      return _FieldRow(
        field: field,
        enabled: enabled,
        sourceNotes: false,
        commandSet: false,
      );
    }
    final SettingsLock? lock = field.lock;
    final IsolationMinimumSource? floorSource = isolationMinimumSourceOfOrigin(
      l10n,
      ref.watch(configProvider).value?.origins['sandbox.min_isolation'],
    );
    final FirstStartNotifier notifier = ref.read(firstStartProvider.notifier);
    return Padding(
      key: Key('first-start-field-${field.id}'),
      padding: EdgeInsets.symmetric(
        horizontal: tokens.spacing.x4,
        vertical: tokens.spacing.x3,
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Padding(
            // Die Beschriftung steht auf der Mitte der Titelzeile der ersten
            // Karte (Rahmen, Innenabstand, Zeile), wie in den anderen Zeilen
            // auf der Mitte ihres Controls.
            padding: EdgeInsets.only(top: 1 + tokens.spacing.x2),
            child: SizedBox(
              width: _labelColumn,
              height: tokens.sizes.hitMin,
              child: Align(
                alignment: Alignment.centerLeft,
                child: Text(
                  fieldLabel(l10n, field.id),
                  style: tokens.typography.ui13
                      .copyWith(fontWeight: FontWeight.w600)
                      .tinted(tokens.colors.fg1),
                ),
              ),
            ),
          ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                IsolationLevelCards(
                  key: const Key('first-start-options-isolation'),
                  keyPrefix: 'first-start-isolation',
                  list: list,
                  selected: byLevel.entries
                      .where(
                        (MapEntry<IsolationLevel, ProposalOption> e) =>
                            e.value.value == field.value,
                      )
                      .map(
                        (MapEntry<IsolationLevel, ProposalOption> e) => e.key,
                      )
                      .firstOrNull,
                  writes: SettingLevel.thisProject,
                  minimumSource: floorSource,
                  // Warum der Daemon eine Stufe hier nicht anbietet, auch
                  // wenn eines ihrer Backends starten könnte.
                  refusals: <IsolationLevel, Diagnostic>{
                    for (final MapEntry<IsolationLevel, ProposalOption> e
                        in byLevel.entries)
                      if (!e.value.available && e.value.reasons.isNotEmpty)
                        e.key: e.value.reasons.first,
                  },
                  choosable: <IsolationLevel>{
                    for (final MapEntry<IsolationLevel, ProposalOption> e
                        in byLevel.entries)
                      if (e.value.available) e.key,
                  },
                  enabled: enabled && lock == null,
                  onSelect: (IsolationLevel level) {
                    if (byLevel[level] case final ProposalOption option) {
                      unawaited(notifier.choose(field, option));
                    }
                  },
                ),
                if (lock != null)
                  Padding(
                    padding: EdgeInsets.only(top: tokens.spacing.x2),
                    child: _Note(
                      key: Key('first-start-locked-${field.id}'),
                      glyph: HGlyph.lock,
                      color: tokens.colors.fg2,
                      text: l10n.firstStartLockedBy(lock.lockedBy),
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// A locked field: the value read-only, with the badge.
class _LockedValue extends StatelessWidget {
  const _LockedValue({required this.field, required this.chosen});

  final ProposalField field;
  final ProposalOption? chosen;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        Flexible(
          child: Text(
            chosen?.label ?? field.value,
            key: Key('first-start-value-${field.id}'),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: tokens.typography.ui13.tinted(tokens.colors.fg0),
          ),
        ),
        SizedBox(width: tokens.spacing.x2),
        HBadge(text: l10n.firstStartLocked, color: tokens.colors.fg2),
      ],
    );
  }
}

/// An option whose program is not installed yet (#189): its name, "Not
/// installed" and the way into the setup, without a warning glyph; the
/// daemon's sentence on where it looked is the hover label.
class _NotInstalled extends StatelessWidget {
  const _NotInstalled({
    required this.label,
    required this.reason,
    this.action,
    super.key,
  });

  final String label;
  final String reason;
  final Widget? action;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    return Row(
      children: <Widget>[
        Expanded(
          child: Align(
            alignment: Alignment.centerLeft,
            child: HoverLabel(
              label: reason,
              enabled: reason.isNotEmpty,
              side: HoverLabelSide.below,
              child: Semantics(
                tooltip: reason.isEmpty ? null : reason,
                child: Text.rich(
                  TextSpan(
                    children: <InlineSpan>[
                      TextSpan(
                        text: label,
                        style: tokens.typography.ui12.tinted(tokens.colors.fg0),
                      ),
                      TextSpan(
                        text: ' · ${l10n.firstStartNotInstalled}',
                        style: tokens.typography.ui12.tinted(tokens.colors.fg2),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        ),
        if (action case final Widget action) ...<Widget>[
          SizedBox(width: tokens.spacing.x3),
          action,
        ],
      ],
    );
  }
}

/// One line under a field: a glyph and a sentence.
class _Note extends StatelessWidget {
  const _Note({
    required this.glyph,
    required this.color,
    required this.text,
    this.action,
    super.key,
  });

  final HGlyph glyph;
  final Color color;
  final String text;

  /// A button at the end of the line.
  final Widget? action;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Padding(
          padding: const EdgeInsets.only(top: 2),
          child: HGlyphIcon(glyph, size: 12, color: color),
        ),
        SizedBox(width: tokens.spacing.x2),
        Expanded(
          child: Text(
            text,
            style: tokens.typography.ui12.tinted(tokens.colors.fg1),
          ),
        ),
        if (action case final Widget action) ...<Widget>[
          SizedBox(width: tokens.spacing.x3),
          action,
        ],
      ],
    );
  }
}
