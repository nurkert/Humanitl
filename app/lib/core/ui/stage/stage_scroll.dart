/// The scrolling part of a first-run screen (GitHub #274). Where more
/// content waits below the edge, it ends there after a whole line and a small
/// button says so on a strip of its own, where it covers nothing; content that
/// fits shows neither.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/rendering.dart';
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

  final GlobalKey _port = GlobalKey();

  /// What the edge above the strip hides, from the bottom of the view: the
  /// part of a line that would stand there cut in half (GitHub #325), and the
  /// free room above it, in which the content fades.
  ({double hidden, double fade}) _edge = (hidden: 0, fade: 0);
  bool _measuring = false;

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
    _measureSoon();
    return false;
  }

  void _measureSoon() {
    if (_measuring) {
      return;
    }
    _measuring = true;
    WidgetsBinding.instance.addPostFrameCallback((Duration _) {
      _measuring = false;
      final RenderObject? port = _port.currentContext?.findRenderObject();
      if (!mounted || !_below || port is! RenderBox) {
        return;
      }
      final HTokens tokens = HTheme.of(context);
      final ({double hidden, double fade}) edge = _edgeOf(
        port,
        single: MediaQuery.textScalerOf(context).scale(2 * tokens.sizes.hitMin),
        fade: tokens.spacing.x4,
      );
      if (edge != _edge) {
        setState(() => _edge = edge);
      }
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  /// One view further: what the edge hides now stands at the top then, under a
  /// little of what was read, for orientation.
  void _further() {
    final HTokens tokens = HTheme.of(context);
    final ScrollPosition position = _scroll.position;
    final double shown = position.viewportDimension - _edge.hidden;
    final double step = math.max(shown - tokens.spacing.x8, shown / 2);
    final double to = (position.pixels + step).clamp(
      0,
      position.maxScrollExtent,
    );
    if (HReducedMotion.of(context)) {
      position.jumpTo(to);
      return;
    }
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
    _measureSoon();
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
                    key: _port,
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
                      height: _edge.hidden + _edge.fade,
                      child: _Fade(down: true, solid: _edge.hidden),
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

/// Where the content of [port] ends so that nothing is cut in half: what
/// stands across the bottom edge is hidden from its top on. A line of text
/// counts, and so does a box up to [single] high, such as a button or a field;
/// a card may be cut. The content fades above that over at most [fade], never
/// over what still shows.
({double hidden, double fade}) _edgeOf(
  RenderBox port, {
  required double single,
  required double fade,
}) {
  final List<({double top, double bottom})> lines =
      <({double top, double bottom})>[];
  final List<({double top, double bottom})> boxes =
      <({double top, double bottom})>[];
  ({double top, double bottom}) at(RenderBox box, double top, double bottom) {
    final double y = box.localToGlobal(Offset.zero, ancestor: port).dy;
    return (top: y + top, bottom: y + bottom);
  }

  void visit(RenderObject node) {
    if (node is RenderOffstage && node.offstage) {
      return;
    }
    if (node is RenderParagraph) {
      final TextSelection all = TextSelection(
        baseOffset: 0,
        extentOffset: node.text.toPlainText().length,
      );
      for (final TextBox line in node.getBoxesForSelection(all)) {
        lines.add(at(node, line.top, line.bottom));
      }
    } else if ((node is RenderDecoratedBox ||
            node is RenderCustomPaint ||
            node is RenderEditable) &&
        node is RenderBox &&
        node.size.height <= single) {
      boxes.add(at(node, 0, node.size.height));
    }
    node.visitChildren(visit);
  }

  port.visitChildren(visit);
  final double height = port.size.height;
  double above(List<({double top, double bottom})> whole) {
    double edge = height;
    for (bool moved = true; moved;) {
      moved = false;
      for (final (:double top, :double bottom) in whole) {
        if (top < edge - 0.5 && bottom > edge + 0.5) {
          edge = top;
          moved = true;
        }
      }
    }
    return edge;
  }

  final List<({double top, double bottom})> whole =
      <({double top, double bottom})>[...lines, ...boxes];
  double edge = above(whole);
  if (edge < height / 2) {
    // Bei großer Schrift verdeckte das zu viel: Dann darf ein Knopf
    // angeschnitten sein, eine Zeile nie.
    edge = above(lines);
  }
  double free = fade;
  for (final (top: _, :double bottom) in whole) {
    if (bottom <= edge + 0.5) {
      free = math.min(free, math.max(0, edge - bottom));
    }
  }
  return (hidden: height - edge, fade: free);
}

/// The surface of the pane, coming in towards the edge.
class _Fade extends StatelessWidget {
  const _Fade({required this.down, this.solid = 0});

  final bool down;

  /// How much at the edge it covers whole.
  final double solid;

  @override
  Widget build(BuildContext context) {
    final Color ground = HTheme.of(context).colors.bg0;
    final Widget fade = DecoratedBox(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: down ? Alignment.topCenter : Alignment.bottomCenter,
          end: down ? Alignment.bottomCenter : Alignment.topCenter,
          colors: <Color>[ground.withValues(alpha: 0), ground],
        ),
      ),
    );
    return IgnorePointer(
      child: solid == 0
          ? fade
          : Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                Expanded(child: fade),
                ColoredBox(
                  color: ground,
                  child: SizedBox(height: solid),
                ),
              ],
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
