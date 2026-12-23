/// Screen 2 of the first-run flow (GitHub #190): how strongly to isolate.
///
/// The cards are the widget of #156 ([IsolationLevelCards]), one per level
/// this kind of computer has: side by side beside the rail, as a list in one
/// column (GitHub #274). This screen only hands them what the background
/// service answered. The recommended level carries "Recommended here", a level that cannot start
/// says why in its one quiet line and cannot be chosen, and a level below
/// the minimum is held back by the cards themselves, so the flow never
/// offers a weaker level than the system's base level.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/fix_control.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/stage/stage.dart';
import '../../../core/ui/stage/stage_frame.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'refusal_line.dart';

/// The choice of the isolation level.
class IsolationScreen extends StatelessWidget {
  /// Creates the screen.
  const IsolationScreen({
    required this.isolation,
    required this.callbacks,
    this.refusal,
    this.blocked = false,
    this.busy = false,
    super.key,
  });

  /// What the cards show.
  final OnboardingIsolation isolation;

  /// What the person does.
  final OnboardingCallbacks callbacks;

  /// Why `finish` was refused, as one calm line above the cards (GitHub
  /// #234); null when nothing was refused.
  final Diagnostic? refusal;

  /// True when no level chosen here can replace the removed one (GitHub
  /// #297): the step of [refusal] stands under it, and "Continue" is off.
  final bool blocked;

  /// True while the flow waits for the background service.
  final bool busy;

  /// The levels this kind of computer has, from weak to strong: two under
  /// Linux, one on a Mac. Without any the cards of all three say why.
  List<IsolationLevel> get _levels {
    final List<IsolationLevel> here = <IsolationLevel>[
      for (final IsolationLevel level in IsolationLevel.values)
        if (IsolationCardFacts.of(
          isolation.backends,
          level,
        ).backends.isNotEmpty)
          level,
    ];
    return here.isEmpty ? IsolationLevel.values : here;
  }

  /// The chosen level, but only when it can start here: a level is never
  /// chosen "if available" (GitHub #190, pitfalls).
  IsolationLevel? get _chosen => _startable(isolation.chosen);

  /// The recommended level under the same rule: a level that cannot start
  /// here is never "Recommended here".
  IsolationLevel? get _recommended => _startable(isolation.recommended);

  /// [level] when a session can start at it on this computer, else null.
  IsolationLevel? _startable(IsolationLevel? level) {
    if (level == null) {
      return null;
    }
    return IsolationCardFacts.of(isolation.backends, level).available
        ? level
        : null;
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final IsolationLevel? chosen = _chosen;
    final VoidCallback? next = chosen == null || busy || blocked
        ? null
        : callbacks.onContinue;
    final Diagnostic? refusal = this.refusal;
    // Startet hier keine Stufe, oder wies der Hintergrunddienst `finish` ab,
    // führt ein Weg ohne Einrichtung ins Startfenster; sonst säße die Person
    // bei jedem Start der Anwendung hier fest.
    final bool noneStarts = IsolationLevel.values.every(
      (IsolationLevel level) => _startable(level) == null,
    );
    // Der Dienst empfiehlt nichts, etwa weil bei der verlangten Stufe hier
    // kein Agent startet (GitHub #321): Keine Karte ist markiert, die Wahl
    // liegt bei der Person, und der Weg ohne Einrichtung bleibt offen.
    final bool noAdvice = !noneStarts && _recommended == null;
    final VoidCallback? without = callbacks.onContinueWithout;
    return StageFrame(
      onPrimary: next,
      onBack: callbacks.onBack,
      heading: StageHeading(title: l10n.onboardingIsolationTitle),
      footer: StageActions(
        onBack: callbacks.onBack,
        primary: HButton(
          key: const Key('onboarding-primary'),
          variant: HButtonVariant.primary,
          size: HButtonSize.md,
          onPressed: next,
          child: Text(l10n.onboardingContinue),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          StageInset(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                if (refusal != null)
                  OnboardingRefusalLine(refusal: refusal, fixBelow: blocked)
                else if (noneStarts || noAdvice)
                  Padding(
                    padding: EdgeInsets.only(bottom: tokens.spacing.x4),
                    child: Semantics(
                      liveRegion: true,
                      child: Text(
                        noneStarts
                            ? l10n.onboardingIsolationNoneStarts
                            : l10n.onboardingIsolationNoAdvice,
                        key: Key(
                          noneStarts
                              ? 'onboarding-isolation-none'
                              : 'onboarding-isolation-no-advice',
                        ),
                        style: tokens.typography.ui13.tinted(tokens.colors.fg1),
                      ),
                    ),
                  ),
                if (blocked && refusal != null)
                  Padding(
                    padding: EdgeInsets.only(bottom: tokens.spacing.x4),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        StageRingOnEdge(
                          child: FixControl(
                            key: const Key('onboarding-isolation-fix'),
                            fix: refusal.fix,
                            diagnosticCode: refusal.code,
                            wrapText: true,
                          ),
                        ),
                        SizedBox(height: tokens.spacing.x2),
                        Text(
                          l10n.onboardingIsolationBlocked,
                          key: const Key('onboarding-isolation-blocked'),
                          style: tokens.typography.ui13.tinted(
                            tokens.colors.fg1,
                          ),
                        ),
                      ],
                    ),
                  ),
              ],
            ),
          ),
          IsolationLevelCards(
            key: const Key('onboarding-isolation-cards'),
            keyPrefix: 'onboarding-isolation',
            list: isolation.backends,
            recommended: _recommended,
            selected: chosen,
            levels: _levels,
            plain: true,
            stacked: !StageLayoutScope.of(context).hasRail,
            onSelect: (IsolationLevel level) =>
                callbacks.onChooseLevel?.call(level),
          ),
          SizedBox(height: tokens.spacing.x4),
          StageInset(
            child: Text(
              l10n.onboardingIsolationLater,
              key: const Key('onboarding-isolation-later'),
              style: tokens.typography.ui12.tinted(tokens.colors.fg1),
            ),
          ),
          if ((refusal != null || noneStarts || noAdvice) && without != null)
            Padding(
              padding: EdgeInsets.only(top: tokens.spacing.x4),
              child: Align(
                alignment: Alignment.centerLeft,
                child: HButton(
                  key: const Key('onboarding-continue-without'),
                  variant: HButtonVariant.secondary,
                  onPressed: busy ? null : without,
                  child: Text(l10n.onboardingContinueWithout),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
