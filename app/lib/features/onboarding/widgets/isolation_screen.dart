/// Screen 2 of the first-run flow (GitHub #190): how strongly to isolate.
///
/// The three cards are the widget of #156 ([IsolationLevelCards]); this
/// screen only hands them what the background service answered. The
/// recommended level carries "Recommended here", a level that cannot start
/// says why in its one quiet line and cannot be chosen, and a level below
/// the minimum is held back by the cards themselves, so the flow never
/// offers a weaker level than the system's base level.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/fix_control.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'onboarding_frame.dart';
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
    final VoidCallback? without = callbacks.onContinueWithout;
    return OnboardingFrame(
      step: OnboardingStep.isolation,
      onPrimary: next,
      onBack: callbacks.onBack,
      maxWidth: onboardingWideWidth,
      footer: OnboardingActions(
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
          OnboardingHeading(title: l10n.onboardingIsolationTitle),
          if (refusal != null)
            OnboardingRefusalLine(refusal: refusal)
          else if (noneStarts)
            Padding(
              padding: EdgeInsets.only(bottom: tokens.spacing.x4),
              child: Semantics(
                liveRegion: true,
                child: Text(
                  l10n.onboardingIsolationNoneStarts,
                  key: const Key('onboarding-isolation-none'),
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
                  FixControl(
                    key: const Key('onboarding-isolation-fix'),
                    fix: refusal.fix,
                    diagnosticCode: refusal.code,
                    wrapText: true,
                  ),
                  SizedBox(height: tokens.spacing.x2),
                  Text(
                    l10n.onboardingIsolationBlocked,
                    key: const Key('onboarding-isolation-blocked'),
                    style: tokens.typography.ui13.tinted(tokens.colors.fg1),
                  ),
                ],
              ),
            ),
          if ((refusal != null || noneStarts) && without != null)
            Padding(
              padding: EdgeInsets.only(bottom: tokens.spacing.x4),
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
          IsolationLevelCards(
            key: const Key('onboarding-isolation-cards'),
            keyPrefix: 'onboarding-isolation',
            list: isolation.backends,
            recommended: _recommended,
            selected: chosen,
            onSelect: (IsolationLevel level) =>
                callbacks.onChooseLevel?.call(level),
          ),
          SizedBox(height: tokens.spacing.x4),
          Text(
            l10n.onboardingIsolationLater,
            key: const Key('onboarding-isolation-later'),
            style: tokens.typography.ui12.tinted(tokens.colors.fg1),
          ),
        ],
      ),
    );
  }
}
