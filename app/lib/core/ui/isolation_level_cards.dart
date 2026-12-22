/// The three isolation levels as cards, each with one sentence (GitHub #156).
///
/// Three cards, or the ones the surface asks for
/// ([IsolationLevelCards.levels]), from the weakest level to the strongest:
/// the name of the level, the backends that give it on this computer as the
/// second detail, the card sentence of the glossary, and small state words. Where a
/// level cannot be had, one quiet line says why, with the fix of the
/// background service.
///
/// The cards decide nothing (ADR-018). Which backends exist, whether one can
/// start, the effective minimum and the reasons all come from
/// `SandboxBackends` ([SandboxBackendList]); a level without any backend in
/// that list is a level this kind of computer does not have. What a surface
/// writes when a card is chosen is the surface's business: the widget takes
/// plain inputs and calls [IsolationLevelCards.onSelect] with the level, so
/// the first-start screen, the isolation tab and the first-run setup (#190)
/// share it without a provider inside.
///
/// Lives in `core/ui` beside `sandbox_backend_choice.dart`, because several
/// features draw it and no feature imports another one (ARCHITECTURE 5).
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../../l10n/l10n.dart';
import '../domain/domain.dart';
import '../shortcuts/shortcut_catalog.dart';
import 'details_disclosure.dart';
import 'equal_rows.dart';
import 'fix_control.dart';
import 'ui.dart';

/// The state word that says whether a level can be had here; exactly one
/// per card.
enum IsolationCardAvailability {
  /// A session can start at this level on this computer.
  available,

  /// The background service is still checking the backends of the level.
  checking,

  /// Below the effective minimum isolation level (`SANDBOX_035`).
  belowMinimum,

  /// The level exists on this kind of computer, but none of its backends
  /// can start; the first reason stands under the card.
  missing,

  /// Kernel policy on a computer that is not a Mac.
  onlyMacos,

  /// Namespaces on a computer that does not run Linux.
  onlyLinux,

  /// Own kernel on a computer that cannot have it at all.
  onlyKvm,
}

/// Where the effective minimum comes from, as the status of a session or the
/// origin of `sandbox.min_isolation` names it.
@immutable
final class IsolationMinimumSource {
  /// Creates the source.
  const IsolationMinimumSource({
    required this.level,
    this.mark = '',
    this.choice = false,
  });

  /// The setting level that sets the minimum.
  final SettingLevel level;

  /// The mark of that level, for example "from profile work" or "from the
  /// repository"; may be empty.
  final String mark;

  /// Whether the minimum is the project choice itself, the setting the
  /// first-start screen writes (`project-choice`). A minimum from the
  /// profile in the repository is "This project" as well, but the choice
  /// cannot replace it, so it is no choice here.
  final bool choice;

  @override
  bool operator ==(Object other) =>
      other is IsolationMinimumSource &&
      other.level == level &&
      other.mark == mark &&
      other.choice == choice;

  @override
  int get hashCode => Object.hash(level, mark, choice);
}

/// Where the minimum comes from, by the origin name `GetConfig` reports for
/// `sandbox.min_isolation`; null for a name this build does not know.
IsolationMinimumSource? isolationMinimumSourceOfOrigin(
  AppLocalizations l10n,
  String? origin,
) {
  final SettingLevel? level = settingLevelOfOrigin(origin);
  if (level == null) {
    return null;
  }
  return IsolationMinimumSource(
    level: level,
    mark: origin == 'profile_project' ? l10n.isolationCardFromRepository : '',
    choice: origin == 'project-choice',
  );
}

/// The name of [level] as the status line writes it, the same on every
/// surface (`ISOLATION_LEVEL_WORDS` in the daemon).
String isolationLevelName(AppLocalizations l10n, IsolationLevel level) =>
    switch (level) {
      IsolationLevel.policy => l10n.statusChipIsolationPolicy,
      IsolationLevel.namespaces => l10n.statusChipIsolationNamespaces,
      IsolationLevel.kernel => l10n.statusChipIsolationKernel,
    };

/// The setting level of an origin name as `GetConfig` reports it
/// (`default`, `global`, `project-choice`, `policy`, ...), or null for a
/// name this build does not know.
SettingLevel? settingLevelOfOrigin(String? origin) => switch (origin) {
  'default' => SettingLevel.defaultLevel,
  'global' || 'profile_global' || 'profile_builtin' => SettingLevel.mine,
  'profile_project' || 'project-choice' => SettingLevel.thisProject,
  'env' || 'cli' => SettingLevel.thisSession,
  'policy' => SettingLevel.company,
  _ => null,
};

/// The name of a setting level, as the status chips write it.
String settingLevelName(AppLocalizations l10n, SettingLevel level) =>
    switch (level) {
      SettingLevel.defaultLevel => l10n.statusChipLevelDefault,
      SettingLevel.mine => l10n.statusChipLevelMine,
      SettingLevel.thisProject => l10n.statusChipLevelThisProject,
      SettingLevel.thisSession => l10n.statusChipLevelThisSession,
      SettingLevel.company => l10n.statusChipLevelCompany,
    };

/// The card sentence of [level] (docs/GLOSSARY.md, "Isolation levels").
String isolationCardSentence(AppLocalizations l10n, IsolationLevel level) =>
    switch (level) {
      IsolationLevel.policy => l10n.isolationCardSentencePolicy,
      IsolationLevel.namespaces => l10n.isolationCardSentenceNamespaces,
      IsolationLevel.kernel => l10n.isolationCardSentenceKernel,
    };

/// What [level] does not protect against, in one short sentence (the middle
/// part of the sentence in docs/GLOSSARY.md, "Isolation levels").
String isolationCardLimit(AppLocalizations l10n, IsolationLevel level) =>
    switch (level) {
      IsolationLevel.policy ||
      IsolationLevel.namespaces => l10n.isolationCardLimitShared,
      IsolationLevel.kernel => l10n.isolationCardLimitKernel,
    };

/// Why a level cannot start here, in one plain sentence without paths,
/// commands or program names; those wait behind "Details" in the words of
/// the background service.
String _plainReason(AppLocalizations l10n, Diagnostic finding) =>
    finding.code == 'SANDBOX_045'
    ? l10n.isolationCardLacks
    : DiagnosticL10n.resolve(finding, l10n).title;

/// The surface of a chosen card; the agent tiles of the first run take the
/// same.
Color isolationCardSelectedFill(HTokens tokens) => Color.alphaBlend(
  tokens.colors.accent.withValues(alpha: 0.06),
  tokens.colors.bg1,
);

/// Everything one card shows, read from the answer of `SandboxBackends`.
@immutable
final class IsolationCardFacts {
  /// Creates the facts; see [IsolationCardFacts.of].
  const IsolationCardFacts({
    required this.level,
    required this.backends,
    required this.availability,
    required this.inUse,
    required this.minimum,
    this.reason,
  });

  /// The facts of [level] in [list]. [inUse] is the level of the running
  /// session, or null when none runs.
  factory IsolationCardFacts.of(
    SandboxBackendList list,
    IsolationLevel level, {
    IsolationLevel? inUse,
    IsolationLevel? minimum,
    Diagnostic? refusal,
  }) {
    final List<SandboxBackendInfo> backends = <SandboxBackendInfo>[
      for (final SandboxBackendInfo backend in list.offered)
        if (backend.isolation == level) backend,
    ];
    final IsolationLevel? floor = minimum ?? list.minIsolation;
    final bool below = floor != null && level.index < floor.index;
    Diagnostic? reason;
    for (final SandboxBackendInfo backend in backends) {
      if (backend.reason case final Diagnostic found when !backend.undecided) {
        reason = found;
        break;
      }
    }
    final IsolationCardAvailability availability = switch (level) {
      _ when backends.isEmpty => switch (level) {
        IsolationLevel.policy => IsolationCardAvailability.onlyMacos,
        IsolationLevel.namespaces => IsolationCardAvailability.onlyLinux,
        IsolationLevel.kernel => IsolationCardAvailability.onlyKvm,
      },
      _ when below => IsolationCardAvailability.belowMinimum,
      // Die Fläche kann die Stufe nicht schreiben, obwohl ein Backend
      // starten könnte: Ihr Grund gilt (GitHub #156).
      _ when refusal?.code == DiagnosticCodes.belowIsolationFloor =>
        IsolationCardAvailability.belowMinimum,
      _ when refusal != null => IsolationCardAvailability.missing,
      _ when backends.any((SandboxBackendInfo b) => b.available) =>
        IsolationCardAvailability.available,
      _ when backends.every((SandboxBackendInfo b) => b.undecided) =>
        IsolationCardAvailability.checking,
      _ => IsolationCardAvailability.missing,
    };
    return IsolationCardFacts(
      level: level,
      backends: backends,
      availability: availability,
      inUse: inUse == level,
      // Das Minimum steht nur an einer Stufe, die es hier gibt: Unter Linux
      // ist die Vorgabe `policy` eine Stufe, die nur macOS kennt.
      minimum: floor == level && backends.isNotEmpty,
      reason: switch (availability) {
        IsolationCardAvailability.missing => refusal ?? reason,
        IsolationCardAvailability.belowMinimum => refusal ?? reason,
        _ => null,
      },
    );
  }

  /// The level of the card.
  final IsolationLevel level;

  /// The backends of the level on this computer, in the daemon's order.
  final List<SandboxBackendInfo> backends;

  /// Whether the level can be had here.
  final IsolationCardAvailability availability;

  /// Whether the running session has this level.
  final bool inUse;

  /// Whether this level is the effective minimum.
  final bool minimum;

  /// Why the level cannot be had: for [IsolationCardAvailability.missing]
  /// the first reason of its backends or of the surface, below the minimum
  /// the daemon's `SANDBOX_035`.
  final Diagnostic? reason;

  /// Whether a start at this level would pass.
  bool get available => availability == IsolationCardAvailability.available;

  /// Whether the background service gives a reason why it cannot be had.
  bool get unavailable => reason != null;
}

/// The three cards.
class IsolationLevelCards extends StatefulWidget {
  /// Creates the cards for [list]. Without [onSelect] they only show.
  const IsolationLevelCards({
    required this.list,
    this.inUse,
    this.selected,
    this.recommended,
    this.minimum,
    this.minimumSource,
    this.writes,
    this.choosable,
    this.refusals = const <IsolationLevel, Diagnostic>{},
    this.onSelect,
    this.enabled = true,
    this.pending = false,
    this.keyPrefix = 'isolation-card',
    this.levels = IsolationLevel.values,
    this.plain = false,
    this.stacked = false,
    super.key,
  });

  /// What `SandboxBackends` answered.
  final SandboxBackendList list;

  /// The level of the running session, marked "In use"; null when none runs.
  final IsolationLevel? inUse;

  /// The level chosen on this surface; only drawn when [onSelect] is set.
  final IsolationLevel? selected;

  /// The level this surface proposes, marked "Recommended here" (#190).
  final IsolationLevel? recommended;

  /// The effective minimum when the surface knows it better than [list],
  /// for example from the status of the running session; null takes
  /// [SandboxBackendList.minIsolation].
  final IsolationLevel? minimum;

  /// Where the effective minimum comes from, when the surface knows it.
  final IsolationMinimumSource? minimumSource;

  /// The setting level this surface writes, for example "This project" on
  /// the first-start screen. Only a minimum that is that very choice
  /// ([IsolationMinimumSource.choice]) does not hold a weaker card back,
  /// because choosing it replaces that minimum; one from any other level,
  /// the profile in the repository, or an unknown one, does.
  final SettingLevel? writes;

  /// Why the surface cannot write a level although a backend of it could
  /// start, as the daemon said it (the first reason of its option on the
  /// first-start screen). Such a card says so in its quiet line.
  final Map<IsolationLevel, Diagnostic> refusals;

  /// The levels the surface can write; null means every available one. The
  /// first-start screen passes the levels its proposal offers as available.
  final Set<IsolationLevel>? choosable;

  /// Called with the level of a chosen card; null shows the cards only.
  final ValueChanged<IsolationLevel>? onSelect;

  /// False while the surface cannot take a choice (an answer on its way).
  final bool enabled;

  /// Whether [list] belongs to a plan that is no longer current: the cards
  /// stand muted, as the backend lines do (HUM-504).
  final bool pending;

  /// The start of every key under the cards, for tests.
  final String keyPrefix;

  /// The levels that get a card, from weak to strong.
  final List<IsolationLevel> levels;

  /// Whether the cards speak to somebody who chooses for the first time
  /// (GitHub #274): what the level does not protect against stands in the
  /// card, the state words have a row of their own, and the technical name
  /// comes last. A level that cannot start says so in one plain sentence;
  /// everything technical waits behind "Details", which opens over the full
  /// width below the cards.
  final bool plain;

  /// Whether the cards stand below each other at any width.
  final bool stacked;

  /// Whether a minimum from another setting level holds [facts] back.
  bool _heldByMinimum(IsolationCardFacts facts) =>
      facts.availability == IsolationCardAvailability.belowMinimum &&
      !(writes != null &&
          minimumSource?.level == writes &&
          (minimumSource?.choice ?? false));

  /// Whether the card of [facts] can be chosen here.
  bool selectable(IsolationCardFacts facts) {
    if (onSelect == null || !enabled || pending) {
      return false;
    }
    if (choosable case final Set<IsolationLevel> levels
        when !levels.contains(facts.level)) {
      return false;
    }
    if (facts.available) {
      return true;
    }
    // Unter einem Minimum, das diese Fläche selbst geschrieben hat: Die
    // Wahl ersetzt es, und die Stufe ist wählbar, wenn ihr sonst nichts im
    // Weg steht (GitHub #156).
    return facts.availability == IsolationCardAvailability.belowMinimum &&
        !_heldByMinimum(facts) &&
        facts.backends.any(
          (SandboxBackendInfo b) => b.diagnostics.every(
            (Diagnostic d) => d.code == DiagnosticCodes.belowIsolationFloor,
          ),
        );
  }

  @override
  State<IsolationLevelCards> createState() => _IsolationLevelCardsState();
}

class _IsolationLevelCardsState extends State<IsolationLevelCards> {
  /// How many "Details" stand open inside a card.
  int _open = 0;

  /// The levels whose details stand open below plain cards.
  final Set<IsolationLevel> _below = <IsolationLevel>{};

  void _toggleBelow(IsolationLevel level) => setState(
    () => _below.contains(level) ? _below.remove(level) : _below.add(level),
  );

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final IsolationLevelCards(
      :SandboxBackendList list,
      :ValueChanged<IsolationLevel>? onSelect,
      :IsolationLevel? minimum,
      :List<IsolationLevel> levels,
      :bool plain,
      :String keyPrefix,
    ) = widget;
    final bool choosing = onSelect != null;
    IsolationCardFacts factsOf(IsolationLevel level) => IsolationCardFacts.of(
      list,
      level,
      inUse: widget.inUse,
      minimum: minimum,
      refusal: widget.refusals[level],
    );
    Widget card(IsolationLevel level) {
      final IsolationCardFacts facts = factsOf(level);
      return _Card(
        key: ValueKey<String>('$keyPrefix-${level.name}'),
        facts: facts,
        keyPrefix: keyPrefix,
        choosing: choosing,
        selected: choosing && widget.selected == level,
        recommended: widget.recommended == level,
        selectable: widget.selectable(facts),
        minimumSource: widget._heldByMinimum(facts)
            ? widget.minimumSource
            : null,
        held: widget._heldByMinimum(facts),
        minimumLevel: minimum ?? list.minIsolation,
        pending: widget.pending,
        plain: plain,
        detailsOpen: _below.contains(level),
        onDetails: () => _toggleBelow(level),
        onSelect: () => onSelect?.call(level),
      );
    }

    return Semantics(
      container: true,
      explicitChildNodes: true,
      // Breit genug, stehen die Karten nebeneinander, gleich hoch, von
      // schwach nach stark von links nach rechts; sonst untereinander.
      child: NotificationListener<DetailsToggled>(
        onNotification: (DetailsToggled now) {
          setState(() => _open += now.open ? 1 : -1);
          return false;
        },
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            EqualRows(
              settled: _open == 0,
              columns: widget.stacked ? 1 : levels.length,
              minWidth: plain
                  ? math.max(
                      _cardMinWidth,
                      MediaQuery.textScalerOf(context)
                          .scale(_plainCardMinWidth),
                    )
                  : _cardMinWidth,
              gap: tokens.spacing.x2,
              children: <Widget>[
                for (final IsolationLevel level in levels) card(level),
              ],
            ),
            if (plain)
              for (final IsolationLevel level in levels)
                if (_below.contains(level) && factsOf(level).unavailable)
                  Padding(
                    key: ValueKey<String>('below-${level.name}'),
                    // Auf der Kante der Karten: Eine wählbare hält rundum
                    // Platz für ihren Fokusring.
                    padding:
                        EdgeInsets.only(top: tokens.spacing.x2) +
                        EdgeInsets.all(choosing ? HFocusRing.width : 0),
                    child: _LevelDetails(
                      facts: factsOf(level),
                      prefix: '$keyPrefix-${level.name}',
                    ),
                  ),
          ],
        ),
      ),
    );
  }
}

/// From this width on the three cards stand side by side: the wide column
/// of the first-run flow in a window of 1000 pixels, with the frame's margin
/// on both sides (GitHub #232).
const double isolationCardsRowWidth = 880;

/// The least width of a card beside others: one of three at
/// [isolationCardsRowWidth].
const double _cardMinWidth = (isolationCardsRowWidth - 2 * HSpace.x2) / 3;

/// The least width of a plain card for type at its normal size; a larger
/// type needs more, and the cards then stand below each other.
const double _plainCardMinWidth = 220;

/// One card: a radio mark when the surface chooses, the name with its state
/// words, the backends, the sentence and, where needed, one quiet line.
class _Card extends StatefulWidget {
  const _Card({
    required this.facts,
    required this.keyPrefix,
    required this.choosing,
    required this.selected,
    required this.recommended,
    required this.selectable,
    required this.minimumSource,
    required this.held,
    required this.minimumLevel,
    required this.pending,
    required this.plain,
    required this.detailsOpen,
    required this.onDetails,
    required this.onSelect,
    super.key,
  });

  final IsolationCardFacts facts;
  final String keyPrefix;
  final bool choosing;
  final bool selected;
  final bool recommended;
  final bool selectable;

  /// The source of a minimum that holds this card back, or null.
  final IsolationMinimumSource? minimumSource;

  /// Whether a minimum of another setting level holds this card back.
  final bool held;

  /// The effective minimum, for the line under a held-back card.
  final IsolationLevel? minimumLevel;

  final bool pending;

  /// See [IsolationLevelCards.plain].
  final bool plain;

  /// Whether the details of a plain card stand open below the cards.
  final bool detailsOpen;

  /// Opens or closes them.
  final VoidCallback onDetails;
  final VoidCallback onSelect;

  @override
  State<_Card> createState() => _CardState();
}

class _CardState extends State<_Card> {
  bool _focused = false;
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final IsolationCardFacts facts = widget.facts;
    final String prefix = '${widget.keyPrefix}-${facts.level.name}';
    final bool muted =
        widget.pending ||
        (!facts.available && !facts.inUse && !widget.selected);
    final Color border = widget.selected
        ? tokens.colors.accent
        : _hovered && widget.selectable
        ? tokens.colors.lineStrong
        : tokens.colors.line;
    final String name = isolationLevelName(l10n, facts.level);
    final String backends = facts.backends
        .map((SandboxBackendInfo b) => b.name)
        .join(' · ');
    final Widget? note = _note(context, prefix);
    final List<Widget> title = <Widget>[
      // Der Name steht auf der Mitte der Titelzeile, auf der
      // auch die Marke sitzt, ob die Wörter neben ihm stehen
      // oder darunter.
      ConstrainedBox(
        constraints: BoxConstraints(minHeight: _titleHeight(tokens)),
        child: Align(
          alignment: Alignment.centerLeft,
          widthFactor: 1,
          heightFactor: 1,
          child: Text(
            name,
            key: ValueKey<String>('$prefix-name'),
            style: tokens.typography.ui13.medium.tinted(
              muted ? tokens.colors.fg1 : tokens.colors.fg0,
            ),
          ),
        ),
      ),
      Wrap(spacing: tokens.spacing.x1, children: _badges(context, prefix)),
    ];
    final Widget head = Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        if (widget.choosing) ...<Widget>[
          Padding(
            // Die Marke sitzt auf der Mitte der ersten Zeile, nicht auf der
            // Oberkante ihres Kastens.
            padding: EdgeInsets.only(
              top: (_titleHeight(tokens) - tokens.sizes.tick) / 2,
            ),
            child: _RadioMark(
              selected: widget.selected,
              enabled: widget.selectable,
            ),
          ),
          SizedBox(width: tokens.spacing.x3),
        ],
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              // Name und Zustandswörter in einem Umbruch: Passen beide in
              // eine Zeile, steht der Name links und die Wörter rechts; sonst
              // rücken die Wörter unter den Namen, und ein Wort, das allein
              // breiter ist als die Karte, bricht in sich um. Kein Badge wird
              // abgeschnitten (GitHub #232).
              ConstrainedBox(
                constraints: BoxConstraints(
                  minHeight: _titleHeight(tokens),
                  minWidth: double.infinity,
                ),
                // In der schlichten Karte stehen die Wörter immer unter dem
                // Namen, damit alle Sätze auf einer Höhe beginnen.
                child: widget.plain
                    ? Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        mainAxisSize: MainAxisSize.min,
                        children: title,
                      )
                    : Wrap(
                        alignment: WrapAlignment.spaceBetween,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        spacing: tokens.spacing.x3,
                        children: title,
                      ),
              ),
              // Ein Zustandswort über zwei Zeilen ist höher als die Zeile,
              // die ein Badge sonst freihält; der Abstand hält es vom Satz
              // darunter fern.
              SizedBox(
                height: widget.plain ? tokens.spacing.x2 : tokens.spacing.x1,
              ),
              if (backends.isNotEmpty && !widget.plain)
                Padding(
                  padding: EdgeInsets.only(bottom: tokens.spacing.x1),
                  child: Text(
                    backends,
                    key: ValueKey<String>('$prefix-backends'),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: tokens.typography.mono11.tinted(tokens.colors.fg1),
                  ),
                ),
              Text(
                isolationCardSentence(l10n, facts.level),
                key: ValueKey<String>('$prefix-sentence'),
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
              if (widget.plain && !facts.unavailable)
                Padding(
                  padding: EdgeInsets.only(top: tokens.spacing.x2),
                  child: Text(
                    isolationCardLimit(l10n, facts.level),
                    key: ValueKey<String>('$prefix-limit'),
                    style: tokens.typography.ui12.medium.tinted(
                      muted ? tokens.colors.fg1 : tokens.colors.fg0,
                    ),
                  ),
                ),
            ],
          ),
        ),
      ],
    );
    // Die ruhige Zeile nimmt die ganze Breite der Karte, ihr Zeichen steht
    // unter der Marke und ihr Text auf der Kante des Satzes: In einer Karte
    // von einem Drittel des Fensters braucht der Knopf des Fixes die Breite
    // (GitHub #232).
    final bool nameLast =
        widget.plain && backends.isNotEmpty && !facts.unavailable;
    final Widget body = note == null && !nameLast
        ? head
        : Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              head,
              if (note != null) ...<Widget>[
                SizedBox(
                  height: widget.plain ? tokens.spacing.x3 : tokens.spacing.x2,
                ),
                note,
              ],
              if (nameLast)
                Padding(
                  padding: EdgeInsets.only(
                    top: tokens.spacing.x2,
                    left: widget.choosing
                        ? tokens.sizes.tick + tokens.spacing.x3
                        : 0,
                  ),
                  child: Text(
                    backends,
                    key: ValueKey<String>('$prefix-backends'),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: tokens.typography.mono11.tinted(tokens.colors.fg1),
                  ),
                ),
            ],
          );
    final Widget card = DecoratedBox(
      decoration: BoxDecoration(
        color: widget.selected
            ? isolationCardSelectedFill(tokens)
            : tokens.colors.bg1,
        borderRadius: BorderRadius.circular(tokens.radii.card),
        border: Border.all(color: border),
      ),
      child: Padding(
        padding: widget.plain
            ? EdgeInsets.all(tokens.spacing.x4)
            : EdgeInsets.fromLTRB(
                tokens.spacing.x4,
                tokens.spacing.x2,
                tokens.spacing.x3,
                tokens.spacing.x3,
              ),
        child: body,
      ),
    );
    if (!widget.choosing) {
      return Semantics(
        container: true,
        label: _semanticsLabel(l10n, name),
        child: ExcludeSemantics(excluding: false, child: card),
      );
    }
    return Semantics(
      container: true,
      button: true,
      inMutuallyExclusiveGroup: true,
      checked: widget.selected,
      enabled: widget.selectable,
      label: _semanticsLabel(l10n, name),
      onTap: widget.selectable ? widget.onSelect : null,
      child: FocusableActionDetector(
        enabled: widget.selectable,
        mouseCursor: widget.selectable
            ? SystemMouseCursors.click
            : MouseCursor.defer,
        onShowFocusHighlight: (bool on) => setState(() => _focused = on),
        onShowHoverHighlight: (bool on) => setState(() => _hovered = on),
        // Die eigene Bindung vor der des Rahmens: Im ersten Lauf bindet der
        // Rahmen `Enter` an „Weiter", und eine fokussierte Karte wählt sich
        // mit `Enter` selbst, statt den Bildschirm zu verlassen (GitHub #232).
        shortcuts: _activateShortcuts,
        actions: <Type, Action<Intent>>{
          ActivateIntent: CallbackAction<ActivateIntent>(
            onInvoke: (_) {
              widget.onSelect();
              return null;
            },
          ),
        },
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.selectable ? widget.onSelect : null,
          child: HFocusRing(
            visible: _focused && widget.selectable,
            radius: tokens.radii.card,
            child: card,
          ),
        ),
      ),
    );
  }

  /// The height of the title row: the badges need [HSize.hitMin]-ish room,
  /// the name a line of 13; the row takes the badge's chip height.
  static double _titleHeight(HTokens tokens) => tokens.sizes.hitMin;

  String _semanticsLabel(AppLocalizations l10n, String name) =>
      <String>[name, for (final String word in _words(l10n)) word].join(', ');

  /// The state words, in the order the badges stand.
  List<String> _words(AppLocalizations l10n) {
    final IsolationCardFacts facts = widget.facts;
    return <String>[
      if (widget.recommended) l10n.isolationCardRecommended,
      if (facts.inUse) l10n.isolationCardInUse,
      if (facts.minimum) l10n.isolationCardMinimum,
      if (_showsState) _availabilityWord(l10n),
    ];
  }

  /// "Available" beside "In use" said the same twice, and so it does beside
  /// "Recommended here" in a plain card.
  bool get _showsState =>
      !widget.facts.available ||
      !(widget.facts.inUse || widget.plain && widget.recommended);

  String _availabilityWord(AppLocalizations l10n) =>
      switch (widget.facts.availability) {
        IsolationCardAvailability.available => l10n.isolationCardAvailable,
        IsolationCardAvailability.checking => l10n.isolationCardChecking,
        IsolationCardAvailability.belowMinimum =>
          l10n.isolationCardBelowMinimum,
        IsolationCardAvailability.missing => l10n.isolationCardMissing,
        IsolationCardAvailability.onlyMacos => l10n.isolationCardOnlyMacos,
        IsolationCardAvailability.onlyLinux => l10n.isolationCardOnlyLinux,
        IsolationCardAvailability.onlyKvm => l10n.isolationCardOnlyKvm,
      };

  List<Widget> _badges(BuildContext context, String prefix) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final IsolationCardFacts facts = widget.facts;
    final Color quiet = tokens.colors.fg1;
    final List<(String, String, Color)> badges = <(String, String, Color)>[
      if (widget.recommended)
        ('recommended', l10n.isolationCardRecommended, tokens.colors.accent),
      if (facts.inUse) ('in-use', l10n.isolationCardInUse, tokens.colors.fg0),
      if (facts.minimum) ('minimum', l10n.isolationCardMinimum, quiet),
      if (_showsState)
        (
          'state',
          _availabilityWord(l10n),
          facts.availability == IsolationCardAvailability.belowMinimum
              ? tokens.colors.warning
              : quiet,
        ),
    ];
    return <Widget>[
      for (final (String id, String text, Color color) in badges)
        HBadge(
          key: ValueKey<String>('$prefix-$id'),
          text: isolationBadgeText(text),
          semanticsLabel: text,
          color: color,
          maxLines: null,
        ),
    ];
  }

  /// The one quiet line under a card: why its backends cannot start, with
  /// the fix, or which setting level holds the minimum above it.
  Widget? _note(BuildContext context, String prefix) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final IsolationCardFacts facts = widget.facts;
    final TextStyle style = tokens.typography.ui12.tinted(tokens.colors.fg1);
    if (widget.minimumSource case final IsolationMinimumSource source) {
      final IsolationLevel? floor = widget.minimumLevel;
      final String layer = source.mark.isEmpty
          ? settingLevelName(l10n, source.level)
          : '${settingLevelName(l10n, source.level)} · ${source.mark}';
      // Nur ein Minimum über dieser Stufe nennt seine Stufe; hat erst der
      // Daemon die Stufe abgelehnt, kennt die Liste es nicht.
      final bool floorKnown = floor != null && floor.index > facts.level.index;
      return _NoteLine(
        glyph: HGlyph.lock,
        choosing: widget.choosing,
        child: Text(
          floorKnown
              ? l10n.isolationCardMinimumSetBy(
                  isolationLevelName(l10n, floor),
                  layer,
                )
              : l10n.isolationCardMinimumSetByLayer(layer),
          key: ValueKey<String>('$prefix-minimum-source'),
          style: style,
        ),
      );
    }
    // Unter einem Minimum, dessen Ebene die Fläche nicht kennt, sagt der
    // Grund des Daemons, wer es setzt (`SANDBOX_035`).
    final bool heldWithoutSource =
        widget.held &&
        facts.availability == IsolationCardAvailability.belowMinimum &&
        facts.reason != null;
    if (facts.availability != IsolationCardAvailability.missing &&
        !heldWithoutSource) {
      return null;
    }
    final Diagnostic? reason = facts.reason;
    if (reason == null) {
      return _NoteLine(
        glyph: HGlyph.info,
        choosing: widget.choosing,
        child: Text(
          l10n.isolationCardUnavailable,
          key: ValueKey<String>('$prefix-reason'),
          style: style,
        ),
      );
    }
    if (widget.plain) {
      return _NoteLine(
        glyph: HGlyph.info,
        choosing: widget.choosing,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            Text(
              heldWithoutSource
                  ? DiagnosticL10n.resolve(reason, l10n).cause
                  : _plainReason(l10n, reason),
              key: ValueKey<String>('$prefix-reason'),
              style: style,
            ),
            SizedBox(height: tokens.spacing.x1),
            // Die Zeile der Wege aus der Karte: Ein Knopf „Einrichten"
            // (GitHub #324) steht hier vor „Details".
            Wrap(
              spacing: tokens.spacing.x3,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                DetailsToggle(
                  keyPrefix: prefix,
                  subject: isolationLevelName(l10n, facts.level),
                  open: widget.detailsOpen,
                  onToggle: widget.onDetails,
                ),
              ],
            ),
          ],
        ),
      );
    }
    // Ruhig und kurz: die Überschrift des Befunds aus ARB als Grund, der
    // Fix als kopierbarer Befehl, und der ganze Satz des Daemons erst hinter
    // „Details" (GitHub #232). Der Satz nennt Pfad und Fehlertext und ist in
    // einer anderen Sprache als Englisch unübersetzt; in der Karte stand er
    // laut und technisch.
    //
    // Nur unter einem Minimum, dessen Ebene die Fläche nicht kennt, steht der
    // Grund selbst in der Zeile: Allein er sagt, wer das Minimum setzt, und
    // die Überschrift „unter der Untergrenze" wiederholte nur das Badge.
    final DiagnosticText text = DiagnosticL10n.resolve(reason, l10n);
    final String? original = text.original;
    final FixAction? fix = reason.fix;
    final List<String> details = <String>[
      if (!heldWithoutSource) text.cause,
      if (original != null) l10n.diagnosticUntranslated(original),
    ];
    final Widget? fixControl = fix == null
        ? null
        : FixControl(
            fix: fix,
            diagnosticCode: reason.code,
            wrapText: true,
            reflow: true,
            copyKey: ValueKey<String>('$prefix-fix'),
          );
    return _NoteLine(
      glyph: HGlyph.info,
      choosing: widget.choosing,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          Text(
            heldWithoutSource ? text.cause : text.title,
            key: ValueKey<String>('$prefix-reason'),
            style: style,
          ),
          if (fixControl != null)
            Padding(
              padding: EdgeInsets.only(top: tokens.spacing.x1),
              child: fixControl,
            ),
          if (details.isNotEmpty)
            DetailsDisclosure(
              keyPrefix: prefix,
              subject: isolationLevelName(l10n, facts.level),
              lines: details,
            ),
        ],
      ),
    );
  }
}

/// What is technical about a level that cannot start, over the full width
/// below plain cards: what it does not protect against, the reason in the
/// words of the background service, the fix, and the name of the backend.
class _LevelDetails extends StatefulWidget {
  const _LevelDetails({required this.facts, required this.prefix});

  final IsolationCardFacts facts;
  final String prefix;

  @override
  State<_LevelDetails> createState() => _LevelDetailsState();
}

class _LevelDetailsState extends State<_LevelDetails> {
  @override
  void initState() {
    super.initState();
    // In einem kleinen Fenster öffnet sich der Kasten unter dem Rand.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        unawaited(
          Scrollable.ensureVisible(
            context,
            alignmentPolicy: ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
          ),
        );
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final IsolationCardFacts facts = widget.facts;
    final Diagnostic reason = facts.reason!;
    final DiagnosticText text = DiagnosticL10n.resolve(reason, l10n);
    final TextStyle style = tokens.typography.ui12.tinted(tokens.colors.fg1);
    final FixAction? fix = reason.fix;
    return DecoratedBox(
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(tokens.radii.card),
        border: Border.all(color: tokens.colors.line),
      ),
      child: Padding(
        padding: EdgeInsets.all(tokens.spacing.x4),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            Text(
              isolationLevelName(l10n, facts.level),
              style: tokens.typography.ui13.medium.tinted(tokens.colors.fg0),
            ),
            SizedBox(height: tokens.spacing.x2),
            Text(isolationCardLimit(l10n, facts.level), style: style),
            SizedBox(height: tokens.spacing.x2),
            Text(
              <String>[
                text.cause,
                if (text.original case final String original)
                  l10n.diagnosticUntranslated(original),
              ].join('\n'),
              key: ValueKey<String>('${widget.prefix}-details'),
              style: style,
            ),
            if (fix != null) ...<Widget>[
              SizedBox(height: tokens.spacing.x3),
              // Der Knopf hält links Platz für seinen Fokusring; seine Fläche
              // steht auf der Kante des Texts.
              Transform.translate(
                offset: const Offset(-HFocusRing.width, 0),
                child: FixControl(
                  fix: fix,
                  diagnosticCode: reason.code,
                  wrapText: true,
                  reflow: true,
                  copyKey: ValueKey<String>('${widget.prefix}-fix'),
                ),
              ),
            ],
            SizedBox(height: tokens.spacing.x3),
            Text(
              facts.backends.map((SandboxBackendInfo b) => b.name).join(' · '),
              key: ValueKey<String>('${widget.prefix}-backends'),
              style: tokens.typography.mono11.tinted(tokens.colors.fg1),
            ),
          ],
        ),
      ),
    );
  }
}

/// A small glyph in front of a line of text, on the text's first line.
///
/// In a card that chooses, the glyph stands under the radio mark and the
/// text on the edge of the card's sentence.
class _NoteLine extends StatelessWidget {
  const _NoteLine({
    required this.glyph,
    required this.child,
    required this.choosing,
  });

  final HGlyph glyph;
  final Widget child;
  final bool choosing;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Padding(
          padding: const EdgeInsets.only(top: 2),
          child: SizedBox(
            width: choosing ? tokens.sizes.tick : null,
            child: Center(
              widthFactor: choosing ? null : 1,
              heightFactor: 1,
              child: HGlyphIcon(
                glyph,
                size: tokens.sizes.tick - 2,
                color: tokens.colors.fg2,
              ),
            ),
          ),
        ),
        SizedBox(width: choosing ? tokens.spacing.x3 : tokens.spacing.x2),
        Expanded(child: child),
      ],
    );
  }
}

/// The round mark of a choice of one: a ring, filled with the accent when
/// chosen.
class _RadioMark extends StatelessWidget {
  const _RadioMark({required this.selected, required this.enabled});

  final bool selected;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final Color ring = selected
        ? tokens.colors.accent
        : enabled
        ? tokens.colors.fg2
        : tokens.colors.line;
    return SizedBox.square(
      dimension: tokens.sizes.tick,
      child: DecoratedBox(
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          border: Border.all(color: ring, width: selected ? 4 : 1.5),
        ),
      ),
    );
  }
}

/// `Enter` and `Space` on a focused card, from the catalogue.
final Map<ShortcutActivator, Intent> _activateShortcuts =
    AppShortcut.bind<Intent>(<AppShortcut, Intent>{
      AppShortcut.controlActivate: const ActivateIntent(),
    });

/// [word] as a badge shows it: a path such as `/dev/kvm` does not break
/// after its slashes, only before it (GitHub #232).
String isolationBadgeText(String word) => word.replaceAll('/', '/\u2060');
