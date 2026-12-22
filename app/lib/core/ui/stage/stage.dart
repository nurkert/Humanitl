/// The stage of a guided page such as the first-run flow (GitHub #274): the
/// backdrop, the rail with the steps, the ASCII fist, and the place of the
/// screen. It knows no feature: names of steps, screens and actions come in
/// from outside (`stage_steps.dart`, `stage_frame.dart`).
///
/// The stage stands once around all screens of a page, so the fist goes on
/// turning while the screens change. Every measure comes from
/// [StageLayout]; the screens read it through [StageLayoutScope].
library;

import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../../../l10n/l10n.dart';
import '../app_mark.dart';
import '../ascii_fist/ascii_fist.dart';
import '../ui.dart';
import '../window_bar_above.dart';
import 'stage_layout.dart';
import 'stage_steps.dart';

/// Hands the measures of the stage to the screen on it.
class StageLayoutScope extends InheritedWidget {
  /// Creates the scope of [layout].
  const StageLayoutScope({
    required this.layout,
    required super.child,
    this.steps,
    super.key,
  });

  /// The measures.
  final StageLayout layout;

  /// The steps of the page; null when it has none.
  final StageSteps? steps;

  /// The measures of the stage around [context].
  static StageLayout of(BuildContext context) => scopeOf(context).layout;

  /// Measures and steps of the stage around [context].
  static StageLayoutScope scopeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<StageLayoutScope>()!;

  @override
  bool updateShouldNotify(StageLayoutScope oldWidget) =>
      oldWidget.layout != layout || oldWidget.steps != steps;
}

/// The stage around [child], the screen at [steps].
class GuidedStage extends StatelessWidget {
  /// Creates the stage.
  const GuidedStage({
    required this.child,
    this.steps,
    this.fistInColumn = false,
    this.fistRenderer = isolateFistRenderer,
    super.key,
  });

  /// The steps of the page; null when it has none.
  final StageSteps? steps;

  /// Whether the small fist stands above a single column, where the screen
  /// keeps its place free, as the welcome screen does.
  final bool fistInColumn;

  /// The screen.
  final Widget child;

  /// Computes the pictures of the fist; a test passes its own.
  final FistRenderer fistRenderer;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return ColoredBox(
      isAntiAlias: false,
      color: tokens.colors.bg0,
      child: LayoutBuilder(
        builder: (BuildContext context, BoxConstraints constraints) {
          final StageLayout room = StageLayout.of(
            constraints.biggest,
            barAbove: WindowBarAbove.of(context),
          );
          final HTokens scaled = room.scale.tokens(tokens);
          final StageLayout layout = room.hasRail
              ? room.belowSteps(
                  room.railTop +
                      _RailContent.heightIn(
                        context,
                        scaled,
                        steps,
                        room.railWidth - 2 * room.gutter,
                      ) +
                      scaled.spacing.x3,
                )
              : room.compactFist(
                  free: fistInColumn,
                  textScale: MediaQuery.textScalerOf(context).scale(1),
                );
          return StageLayoutScope(
            layout: layout,
            steps: steps,
            child: HTheme(
              tokens: scaled,
              child: Stack(
                // Die Leiste malt hinter die Titelleiste weiter.
                clipBehavior: Clip.none,
                children: <Widget>[
                  Positioned.fromRect(
                    key: const Key('onboarding-panel'),
                    rect: layout.panel,
                    child: _Panel(
                      layout: layout,
                      steps: steps,
                      fistRenderer: fistRenderer,
                      child: child,
                    ),
                  ),
                ],
              ),
            ),
          );
        },
      ),
    );
  }
}

/// Rail and pane, or the single column, over the fist.
class _Panel extends StatelessWidget {
  const _Panel({
    required this.layout,
    required this.steps,
    required this.fistRenderer,
    required this.child,
  });

  final StageLayout layout;
  final StageSteps? steps;
  final FistRenderer fistRenderer;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final Rect? fist = layout.fist;
    final double rail = layout.railWidth;
    // Eine feste Zahl von Kindern mit Schlüsseln: Ein Wechsel der Anordnung
    // darf den Bildschirm nicht neu bauen, sonst verlöre ein Feld seinen
    // eingefügten Code.
    final Widget stage = Stack(
      clipBehavior: Clip.none,
      children: <Widget>[
        if (layout.hasRail)
          Positioned(
            key: const Key('onboarding-rail'),
            left: 0,
            top: -layout.barAbove,
            bottom: 0,
            width: rail,
            child: ColoredBox(isAntiAlias: false, color: tokens.colors.bg1),
          ),
        if (fist != null)
          Positioned.fromRect(
            key: const Key('onboarding-fist'),
            rect: fist,
            child: StageFist(renderer: fistRenderer, compact: !layout.hasRail),
          ),
        if (layout.hasRail) ...<Widget>[
          Positioned(
            key: const Key('onboarding-stripe'),
            left: rail - HSize.cautionTape,
            top: -layout.barAbove,
            bottom: 0,
            width: HSize.cautionTape,
            child: const _StillStripe(),
          ),
          Positioned(
            key: const Key('onboarding-rail-content'),
            left: layout.gutter,
            top: layout.railTop,
            bottom: layout.gutter,
            width: rail - 2 * layout.gutter,
            child: _RailContent(steps: steps),
          ),
        ],
        Positioned(
          key: const Key('onboarding-pane'),
          left: rail,
          right: 0,
          top: 0,
          bottom: 0,
          child: child,
        ),
      ],
    );
    final bool framed = layout.mode == StageMode.framed;
    final BorderRadius radius = BorderRadius.circular(
      framed ? tokens.radii.card : 0,
    );
    // Der Rahmen liegt über dem Inhalt, damit Leiste und Faust ihn nicht
    // überdecken; ohne Rahmen bleibt der Aufbau derselbe.
    return DecoratedBox(
      position: DecorationPosition.foreground,
      decoration: BoxDecoration(
        borderRadius: radius,
        border: framed ? Border.all(color: tokens.colors.lineStrong) : null,
      ),
      child: ClipRRect(
        borderRadius: radius,
        clipBehavior: framed ? Clip.antiAlias : Clip.none,
        child: stage,
      ),
    );
  }
}

/// Mark and name, one line about Humanitl, and the steps.
class _RailContent extends StatelessWidget {
  const _RailContent({required this.steps});

  final StageSteps? steps;

  /// The width of the line about Humanitl, which grows with its type.
  static double _lineWidth(HTokens tokens) =>
      330 * tokens.typography.ui13.fontSize! / 13;

  /// How high the content is under [tokens] in a rail with [width] for it.
  /// The fist below has to know before anything is laid out; a test holds
  /// this against the real height.
  static double heightIn(
    BuildContext context,
    HTokens tokens,
    StageSteps? steps,
    double width,
  ) {
    final TextScaler scaler = MediaQuery.textScalerOf(context);
    final TextStyle line = tokens.typography.ui13;
    double lineOf(TextStyle style) =>
        scaler.scale(style.fontSize!) * style.height!;
    double heightOf(String text, TextStyle style, double maxWidth) {
      final TextPainter painter = TextPainter(
        text: TextSpan(
          text: text,
          style: DefaultTextStyle.of(context).style.merge(style),
        ),
        textDirection: Directionality.of(context),
        textScaler: scaler,
      )..layout(maxWidth: math.max(0, maxWidth));
      final double height = painter.height;
      painter.dispose();
      return height;
    }

    final AppLocalizations l10n = context.l10n;
    double height =
        math.max(StageBrand.markIn(tokens), lineOf(tokens.typography.ui16)) +
        tokens.spacing.x4 +
        heightOf(
          l10n.onboardingRailLine,
          line,
          math.min(width, _lineWidth(tokens)),
        ) +
        tokens.spacing.x8;
    for (final ({String id, String name}) step
        in steps?.steps ?? const <({String id, String name})>[]) {
      // Fett, wie der Schritt steht, an dem die Person ist: Die Faust soll
      // nicht von Schritt zu Schritt rücken, weil ein Name umbricht.
      height +=
          heightOf(
            step.name,
            line.semibold,
            width - tokens.sizes.tick - tokens.spacing.x3,
          ) +
          2 * tokens.spacing.x2;
    }
    return height;
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return SingleChildScrollView(
      // Nur eine sehr große Schrift braucht mehr Höhe, als die Leiste hat.
      primary: false,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          const StageBrand(),
          SizedBox(height: tokens.spacing.x4),
          ConstrainedBox(
            constraints: BoxConstraints(maxWidth: _lineWidth(tokens)),
            child: Text(
              context.l10n.onboardingRailLine,
              key: const Key('onboarding-rail-line'),
              style: tokens.typography.ui13.tinted(tokens.colors.fg1),
            ),
          ),
          SizedBox(height: tokens.spacing.x8),
          if (steps case final StageSteps steps) StageStepList(steps: steps),
        ],
      ),
    );
  }
}

/// The application icon with the name beside it.
class StageBrand extends StatelessWidget {
  /// Creates the brand line.
  const StageBrand({super.key});

  /// The side of the icon under [tokens].
  static double markIn(HTokens tokens) =>
      tokens.typography.ui16.fontSize! * 1.75;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        AppMark(size: markIn(tokens)),
        SizedBox(width: tokens.spacing.x3),
        Text(
          context.l10n.appTitle,
          key: const Key('onboarding-brand'),
          style: tokens.typography.ui16.semibold.tinted(tokens.colors.fg0),
        ),
      ],
    );
  }
}

/// The caution tape on the edge of the rail: upright, and still, because
/// nothing waits at it.
class _StillStripe extends StatelessWidget {
  const _StillStripe();

  @override
  Widget build(BuildContext context) => RotatedBox(
    quarterTurns: 1,
    child: CustomPaint(
      size: Size.infinite,
      painter: HCautionTapePainter(phase: kAlwaysDismissedAnimation),
    ),
  );
}

/// The ASCII fist as the quiet background of the stage.
class StageFist extends StatelessWidget {
  /// Creates the fist.
  const StageFist({required this.renderer, this.compact = false, super.key});

  /// Computes the pictures.
  final FistRenderer renderer;

  /// Whether it is the small one above a single column.
  final bool compact;

  /// One turn. At 120 pictures a turn that is five a second.
  static const Duration turnDuration = Duration(seconds: 24);

  /// How long after the last touch it rests.
  static const Duration restAfter = Duration(seconds: 20);

  /// The lines of glyphs beside a rail and in the small one. A fixed number,
  /// so a glyph grows with the stage, the fist is made of the same picture
  /// everywhere, and dragging the edge of the window computes nothing.
  static const int rows = 48;

  /// See [rows].
  static const int compactRows = 22;

  /// How strongly it shows on the dark and on the light theme.
  static double opacityOn(HTokens tokens) =>
      tokens.brightness == Brightness.dark ? 0.18 : 0.24;

  /// The brand yellow over the tones of the model: at this opacity its
  /// browns would read as grey.
  static Color tintOn(HTokens tokens) =>
      tokens.colors.accent.withValues(alpha: 0.6);

  /// Glyphs a little larger than their cells, so no scan lines stand between
  /// the rows.
  static const double glyphScale = 1.15;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return AsciiFist(
      rows: compact ? compactRows : rows,
      turn: 0.06,
      turnDuration: turnDuration,
      opacity: opacityOn(tokens),
      tint: tintOn(tokens),
      glyphScale: glyphScale,
      renderer: renderer,
      restAfter: restAfter,
    );
  }
}
