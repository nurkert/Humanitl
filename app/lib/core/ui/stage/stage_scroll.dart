/// The scrolling part of a first-run screen (GitHub #274). Where more
/// content waits below the edge, it fades out there and a small button says
/// so on a strip of its own, where it covers nothing; content that fits
/// shows neither.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';

import '../../../l10n/l10n.dart';
import '../ui.dart';

/// Scrolls [child] and hints at what is out of sight.
class StageScroll extends StatefulWidget {
  /// Creates the scrolling part.
  const StageScroll({required this.child, this.bottom = 0, super.key});

  /// The content.
  final Widget child;

  /// The empty room at the end of [child]; that alone is nothing to scroll
  /// to.
  final double bottom;

  @override
  State<StageScroll> createState() => _OnboardingScrollState();
}

class _OnboardingScrollState extends State<StageScroll> {
  final ScrollController _scroll = ScrollController();

  /// Whether content is out of sight above and below.
  bool _above = false;
  bool _below = false;

  /// The height of the strip under the content.
  double _strip = 0;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  bool _read(ScrollMetrics metrics) {
    final bool above = metrics.extentBefore > 0.5;
    // Der Streifen nimmt dem Inhalt seine Höhe: Gerechnet wird, als stünde er
    // nicht da, sonst bliebe er stehen, wo alles passte.
    final double after = metrics.extentAfter - (_below ? _strip : 0);
    final bool below = after > widget.bottom + 0.5;
    if (above != _above || below != _below) {
      setState(() {
        _above = above;
        _below = below;
      });
    }
    return false;
  }

  /// One view further, less a little for orientation.
  void _further() {
    final ScrollPosition position = _scroll.position;
    final double to = (position.pixels + position.viewportDimension * 0.8)
        .clamp(0, position.maxScrollExtent);
    if (HReducedMotion.of(context)) {
      position.jumpTo(to);
      return;
    }
    final HTokens tokens = HTheme.of(context);
    unawaited(
      position.animateTo(
        to,
        duration: tokens.motion.arrive,
        curve: tokens.motion.enter,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final TextStyle line = tokens.typography.ui12;
    _strip =
        MediaQuery.textScalerOf(context).scale(line.fontSize!) * line.height! +
        2 * tokens.spacing.x1 +
        2 +
        2 * tokens.spacing.x1;
    return NotificationListener<ScrollMetricsNotification>(
      onNotification: (ScrollMetricsNotification n) =>
          n.depth == 0 && _read(n.metrics),
      child: NotificationListener<ScrollUpdateNotification>(
        onNotification: (ScrollUpdateNotification n) =>
            n.depth == 0 && _read(n.metrics),
        child: Column(
          children: <Widget>[
            Expanded(
              child: Stack(
                fit: StackFit.expand,
                children: <Widget>[
                  SingleChildScrollView(
                    controller: _scroll,
                    child: widget.child,
                  ),
                  if (_above)
                    Positioned(
                      left: 0,
                      right: 0,
                      top: 0,
                      height: tokens.spacing.x4,
                      child: const _Fade(down: false),
                    ),
                  if (_below)
                    Positioned(
                      key: const Key('onboarding-more-fade'),
                      left: 0,
                      right: 0,
                      bottom: 0,
                      height: tokens.spacing.x4,
                      child: const _Fade(down: true),
                    ),
                ],
              ),
            ),
            if (_below)
              SizedBox(
                key: const Key('onboarding-more-strip'),
                height: _strip,
                child: Center(child: _More(onTap: _further)),
              ),
          ],
        ),
      ),
    );
  }
}

/// The surface of the pane, coming in towards the edge.
class _Fade extends StatelessWidget {
  const _Fade({required this.down});

  final bool down;

  @override
  Widget build(BuildContext context) {
    final Color ground = HTheme.of(context).colors.bg0;
    return IgnorePointer(
      child: DecoratedBox(
        decoration: BoxDecoration(
          gradient: LinearGradient(
            begin: down ? Alignment.topCenter : Alignment.bottomCenter,
            end: down ? Alignment.bottomCenter : Alignment.topCenter,
            colors: <Color>[ground.withValues(alpha: 0), ground],
          ),
        ),
      ),
    );
  }
}

/// "More below", for the eye and the pointer. No focus stop and no node for
/// a reader: both reach the content itself, which scrolls into view.
class _More extends StatelessWidget {
  const _More({required this.onTap});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return ExcludeSemantics(
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          key: const Key('onboarding-more-below'),
          behavior: HitTestBehavior.opaque,
          onTap: onTap,
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: tokens.colors.bg2,
              borderRadius: BorderRadius.circular(tokens.radii.control),
              border: Border.all(color: tokens.colors.lineStrong),
            ),
            child: Padding(
              padding: EdgeInsets.symmetric(
                horizontal: tokens.spacing.x3,
                vertical: tokens.spacing.x1,
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  Text(
                    context.l10n.onboardingMoreBelow,
                    style: tokens.typography.ui12.tinted(tokens.colors.fg0),
                  ),
                  SizedBox(width: tokens.spacing.x2),
                  RotatedBox(
                    quarterTurns: 1,
                    child: HGlyphIcon(
                      HGlyph.chevronRight,
                      size: tokens.sizes.tick - 2,
                      color: tokens.colors.fg1,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
