/// The steps of a guided page as marks (GitHub #274): a list in the rail,
/// "Step 2 of 5" with a dot for each above a single column. Both carry the
/// same accessible name, and neither is a control: the page goes on and back
/// with its two buttons only.
library;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../../../l10n/l10n.dart';
import '../ui.dart';

/// The steps a guided page shows, and the one the person is at.
@immutable
final class StageSteps {
  /// Creates the steps.
  const StageSteps({required this.steps, required this.current})
    : assert(current >= 0, 'a guided page is at one of its steps');

  /// The steps in order: a stable word for the keys, and the short name.
  final List<({String id, String name})> steps;

  /// The place of the current one in [steps].
  final int current;

  String _progress(AppLocalizations l10n) =>
      l10n.onboardingProgress(current + 1, steps.length);

  String _label(AppLocalizations l10n) =>
      '${_progress(l10n)}: ${steps[current].name}';

  @override
  bool operator ==(Object other) =>
      other is StageSteps &&
      other.current == current &&
      listEquals(other.steps, steps);

  @override
  int get hashCode => Object.hash(current, Object.hashAll(steps));
}

/// The steps below each other: the ones behind with a check, the current one
/// in the accent and in primary text, the ones ahead as a ring.
class StageStepList extends StatelessWidget {
  /// Creates the list of [steps].
  const StageStepList({required this.steps, super.key});

  /// What to list.
  final StageSteps steps;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Semantics(
      key: const Key('onboarding-steps'),
      container: true,
      label: steps._label(context.l10n),
      child: ExcludeSemantics(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            for (final (int at, ({String id, String name}) row)
                in steps.steps.indexed)
              Padding(
                key: ValueKey<String>('onboarding-step-${row.id}'),
                padding: EdgeInsets.symmetric(vertical: tokens.spacing.x2),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    _StepMark(at: at, current: steps.current),
                    SizedBox(width: tokens.spacing.x3),
                    Flexible(
                      child: Text(
                        row.name,
                        style: at == steps.current
                            ? tokens.typography.ui13.semibold.tinted(
                                tokens.colors.fg0,
                              )
                            : tokens.typography.ui13.tinted(tokens.colors.fg1),
                      ),
                    ),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// The mark in front of a step, as tall as a line of its name.
class _StepMark extends StatelessWidget {
  const _StepMark({required this.at, required this.current});

  final int at;
  final int current;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final bool here = at == current;
    return MarkOnLine(
      child: at < current
          ? HGlyphIcon(
              HGlyph.check,
              size: tokens.sizes.tick,
              color: tokens.colors.fg1,
            )
          : SizedBox.square(
              dimension: tokens.sizes.tick - (here ? 4 : 6),
              child: DecoratedBox(
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: here ? tokens.colors.accent : null,
                  border: here
                      ? null
                      : Border.all(color: tokens.colors.fg2, width: 1.5),
                ),
              ),
            ),
    );
  }
}

/// "Step 2 of 5" and the dots: the current one a short bar in the accent,
/// the ones behind in `fg2`, the ones ahead as a hairline ring.
class StageStepLine extends StatelessWidget {
  /// Creates the line of [steps].
  const StageStepLine({required this.steps, super.key});

  /// What to show.
  final StageSteps steps;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final int current = steps.current;
    // Kleine Bewegung, die das System abschalten kann (GitHub #190,
    // Fallstrick „reduced motion").
    final Duration duration = HReducedMotion.displace(
      context,
      tokens.motion.arrive,
    );
    return Semantics(
      key: const Key('onboarding-dots'),
      container: true,
      label: steps._label(context.l10n),
      child: ExcludeSemantics(
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            Text(
              steps._progress(context.l10n),
              key: const Key('onboarding-step-label'),
              style: tokens.typography.ui12.tinted(tokens.colors.fg1),
            ),
            SizedBox(width: tokens.spacing.x3),
            for (final (int at, ({String id, String name}) dot)
                in steps.steps.indexed) ...<Widget>[
              if (at > 0) SizedBox(width: tokens.spacing.x2),
              AnimatedContainer(
                key: ValueKey<String>('onboarding-dot-${dot.id}'),
                duration: duration,
                curve: tokens.motion.enter,
                width: at == current ? 20 : 6,
                height: 6,
                decoration: BoxDecoration(
                  color: at == current
                      ? tokens.colors.accent
                      : at < current
                      ? tokens.colors.fg2
                      : null,
                  border: at > current
                      ? Border.all(color: tokens.colors.lineStrong)
                      : null,
                  borderRadius: BorderRadius.circular(3),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// A mark in the middle of one line of [HTokens.typography] `ui13`, whatever
/// the text scale, so it stays beside the first line of a name.
class MarkOnLine extends StatelessWidget {
  /// Places [child], a mark of [HSizeTokens.tick].
  const MarkOnLine({required this.child, super.key});

  /// The mark.
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final TextStyle line = tokens.typography.ui13;
    return SizedBox(
      width: tokens.sizes.tick,
      height:
          MediaQuery.textScalerOf(context).scale(line.fontSize!) * line.height!,
      child: Center(child: child),
    );
  }
}
