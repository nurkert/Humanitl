/// The glyphs of the icon rail, painted like `HGlyphIcon` paints the
/// state glyphs: Lucide shapes on a 24-unit box, no icon font. Candidates for
/// `HGlyph` in `packages/ui` (handoff of HUM-019).
library;

import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import 'ui.dart';

/// A rail glyph.
enum ShellGlyph {
  /// Lucide `hourglass`: the queue of held requests.
  intercept,

  /// Lucide `history`: the recorded flows.
  history,

  /// Lucide `list-checks`: the rule list.
  rules,

  /// Lucide `box`: the sandbox.
  sandbox,

  /// Lucide `scroll-text`: the audit log.
  audit,

  /// Lucide `circle-check-big`: the checks that come before a start.
  setup,

  /// A gear after Lucide `settings`: the settings sheet, from the header
  /// (HUM-275). Not a rail entry; the sheet lies over every section.
  settings,

  /// Lucide `maximize-2`: show the terminal over the whole window (HUM-298).
  maximize,

  /// Lucide `minimize-2`: put the terminal back into its pane (HUM-298).
  minimize,

  /// After Lucide `picture-in-picture-2`: let the terminal float over the
  /// sections (HUM-300). The corners of the frame are drawn sharp; at 14 px
  /// the radius of the original is less than a pixel.
  pictureInPicture,

  /// After Lucide `globe`: the network mode of a session, in the chip row
  /// (#148).
  globe,

  /// After Lucide `cpu`: the model server of a session (#148).
  cpu,

  /// After Lucide `bot`: the agent of a session (#148).
  bot,

  /// After Lucide `file-diff`: the changes of a session (#148).
  fileDiff,

  /// `HGlyph.folder`: the folder mode of a session (#148).
  folder,

  /// The isolation ring of the header as a line glyph: three arcs, one per
  /// guarantee, in one colour (#148).
  isolation,
}

/// Draws one [ShellGlyph] at [size] in [color].
class ShellGlyphIcon extends StatelessWidget {
  /// Draws [glyph].
  const ShellGlyphIcon(this.glyph, {this.size = 18, this.color, super.key});

  /// The shape.
  final ShellGlyph glyph;

  /// Edge length of the square the glyph is drawn into.
  final double size;

  /// Stroke colour; the secondary text colour when null.
  final Color? color;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    if (glyph == ShellGlyph.intercept) {
      return HGlyphIcon(HGlyph.hourglass, size: size, color: color);
    }
    if (glyph == ShellGlyph.folder) {
      return HGlyphIcon(HGlyph.folder, size: size, color: color);
    }
    return ExcludeSemantics(
      child: CustomPaint(
        size: Size.square(size),
        painter: _ShellGlyphPainter(
          glyph: glyph,
          color: color ?? tokens.colors.fg1,
        ),
      ),
    );
  }
}

class _ShellGlyphPainter extends CustomPainter {
  _ShellGlyphPainter({required this.glyph, required this.color});

  final ShellGlyph glyph;
  final Color color;

  static const double _viewBox = 24;

  @override
  void paint(Canvas canvas, Size size) {
    final double scale = size.shortestSide / _viewBox;
    canvas.save();
    canvas.scale(scale, scale);
    final Paint stroke = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round
      ..color = color;
    switch (glyph) {
      case ShellGlyph.intercept || ShellGlyph.folder:
        break;
      case ShellGlyph.history:
        canvas
          ..drawArc(const Rect.fromLTWH(3, 3, 18, 18), -2.6, 5.4, false, stroke)
          ..drawPath(
            _polyline(const <Offset>[Offset(3, 3), Offset(3, 8), Offset(8, 8)]),
            stroke,
          )
          ..drawPath(
            _polyline(const <Offset>[
              Offset(12, 7),
              Offset(12, 12),
              Offset(16, 14),
            ]),
            stroke,
          );
      case ShellGlyph.rules:
        canvas
          ..drawPath(
            _polyline(const <Offset>[Offset(3, 6), Offset(5, 8), Offset(9, 4)]),
            stroke,
          )
          ..drawPath(
            _polyline(const <Offset>[
              Offset(3, 16),
              Offset(5, 18),
              Offset(9, 14),
            ]),
            stroke,
          )
          ..drawLine(const Offset(13, 6), const Offset(21, 6), stroke)
          ..drawLine(const Offset(13, 12), const Offset(21, 12), stroke)
          ..drawLine(const Offset(13, 18), const Offset(21, 18), stroke);
      case ShellGlyph.sandbox:
        canvas
          ..drawPath(
            _polyline(const <Offset>[
              Offset(12, 2.5),
              Offset(20.5, 7),
              Offset(20.5, 17),
              Offset(12, 21.5),
              Offset(3.5, 17),
              Offset(3.5, 7),
            ], close: true),
            stroke,
          )
          ..drawPath(
            _polyline(const <Offset>[
              Offset(3.5, 7),
              Offset(12, 12),
              Offset(20.5, 7),
            ]),
            stroke,
          )
          ..drawLine(const Offset(12, 12), const Offset(12, 21.5), stroke);
      case ShellGlyph.setup:
        canvas
          ..drawCircle(const Offset(12, 12), 9, stroke)
          ..drawPath(
            _polyline(const <Offset>[
              Offset(8, 12),
              Offset(11, 15),
              Offset(16.5, 9),
            ]),
            stroke,
          );
      case ShellGlyph.settings:
        // Acht Zähne um einen Ring, die Nabe in der Mitte. Gezeichnet statt
        // als Lucide-Pfad abgeschrieben: Die Bögen der Vorlage brauchten
        // einen SVG-Parser, und die Form liest sich bei 18 px gleich.
        canvas
          ..drawPath(_gear(), stroke)
          ..drawCircle(const Offset(12, 12), 3, stroke);
      case ShellGlyph.maximize:
        canvas
          ..drawPath(
            _polyline(const <Offset>[
              Offset(15, 3),
              Offset(21, 3),
              Offset(21, 9),
            ]),
            stroke,
          )
          ..drawPath(
            _polyline(const <Offset>[
              Offset(9, 21),
              Offset(3, 21),
              Offset(3, 15),
            ]),
            stroke,
          )
          ..drawLine(const Offset(21, 3), const Offset(14, 10), stroke)
          ..drawLine(const Offset(3, 21), const Offset(10, 14), stroke);
      case ShellGlyph.minimize:
        canvas
          ..drawPath(
            _polyline(const <Offset>[
              Offset(4, 14),
              Offset(10, 14),
              Offset(10, 20),
            ]),
            stroke,
          )
          ..drawPath(
            _polyline(const <Offset>[
              Offset(20, 10),
              Offset(14, 10),
              Offset(14, 4),
            ]),
            stroke,
          )
          ..drawLine(const Offset(14, 10), const Offset(21, 3), stroke)
          ..drawLine(const Offset(3, 21), const Offset(10, 14), stroke);
      case ShellGlyph.pictureInPicture:
        canvas
          ..drawPath(
            _polyline(const <Offset>[
              Offset(21, 9),
              Offset(21, 4),
              Offset(2, 4),
              Offset(2, 18),
              Offset(8, 18),
            ]),
            stroke,
          )
          ..drawRRect(
            RRect.fromLTRBR(12, 13, 22, 20, const Radius.circular(2)),
            stroke,
          );
      case ShellGlyph.audit:
        canvas
          ..drawPath(
            _polyline(const <Offset>[
              Offset(8, 3),
              Offset(19, 3),
              Offset(19, 21),
              Offset(8, 21),
            ]),
            stroke,
          )
          ..drawPath(
            _polyline(const <Offset>[
              Offset(8, 3),
              Offset(5, 3),
              Offset(5, 8),
              Offset(8, 8),
            ]),
            stroke,
          )
          ..drawPath(
            _polyline(const <Offset>[
              Offset(8, 21),
              Offset(5, 21),
              Offset(5, 16),
              Offset(8, 16),
            ]),
            stroke,
          )
          ..drawLine(const Offset(11, 9), const Offset(16, 9), stroke)
          ..drawLine(const Offset(11, 13), const Offset(16, 13), stroke);
      case ShellGlyph.globe:
        canvas
          ..drawCircle(const Offset(12, 12), 10, stroke)
          ..drawLine(const Offset(2, 12), const Offset(22, 12), stroke)
          ..drawOval(const Rect.fromLTRB(7.5, 2, 16.5, 22), stroke);
      case ShellGlyph.cpu:
        canvas.drawRRect(
          RRect.fromLTRBR(5, 5, 19, 19, const Radius.circular(2)),
          stroke,
        );
        canvas.drawRect(const Rect.fromLTRB(9, 9, 15, 15), stroke);
        for (final double at in <double>[9, 15]) {
          canvas
            ..drawLine(Offset(at, 2), Offset(at, 5), stroke)
            ..drawLine(Offset(at, 19), Offset(at, 22), stroke)
            ..drawLine(Offset(2, at), Offset(5, at), stroke)
            ..drawLine(Offset(19, at), Offset(22, at), stroke);
        }
      case ShellGlyph.bot:
        canvas
          ..drawRRect(
            RRect.fromLTRBR(4, 8, 20, 20, const Radius.circular(2)),
            stroke,
          )
          ..drawLine(const Offset(12, 8), const Offset(12, 4), stroke)
          ..drawLine(const Offset(12, 4), const Offset(8, 4), stroke)
          ..drawLine(const Offset(2, 14), const Offset(4, 14), stroke)
          ..drawLine(const Offset(20, 14), const Offset(22, 14), stroke)
          ..drawLine(const Offset(9, 13), const Offset(9, 15), stroke)
          ..drawLine(const Offset(15, 13), const Offset(15, 15), stroke);
      case ShellGlyph.fileDiff:
        canvas
          ..drawPath(
            _polyline(const <Offset>[
              Offset(15, 2),
              Offset(6, 2),
              Offset(4, 4),
              Offset(4, 20),
              Offset(6, 22),
              Offset(18, 22),
              Offset(20, 20),
              Offset(20, 7),
            ], close: true),
            stroke,
          )
          ..drawLine(const Offset(9, 10), const Offset(15, 10), stroke)
          ..drawLine(const Offset(12, 7), const Offset(12, 13), stroke)
          ..drawLine(const Offset(9, 17), const Offset(15, 17), stroke);
      case ShellGlyph.isolation:
        // Wie der Ring der Kopfleiste: drei Bögen mit Lücken.
        const double gap = 0.35;
        const double sweep = (2 * math.pi - 3 * gap) / 3;
        for (int i = 0; i < 3; i++) {
          canvas.drawArc(
            const Rect.fromLTWH(3, 3, 18, 18),
            -math.pi / 2 + i * (sweep + gap),
            sweep,
            false,
            stroke,
          );
        }
    }
    canvas.restore();
  }

  /// Der Umriss des Zahnrads: acht Zähne, jeder zwei Punkte auf dem äußeren
  /// und zwei auf dem inneren Radius.
  static Path _gear() {
    const int teeth = 8;
    const double outer = 10;
    const double inner = 7.5;
    const int corners = teeth * 4;
    final Path gear = Path();
    for (int i = 0; i < corners; i++) {
      final double angle = i * math.pi * 2 / corners - math.pi / 2;
      final double radius = (i % 4 == 1 || i % 4 == 2) ? outer : inner;
      final double x = 12 + radius * math.cos(angle);
      final double y = 12 + radius * math.sin(angle);
      if (i == 0) {
        gear.moveTo(x, y);
      } else {
        gear.lineTo(x, y);
      }
    }
    return gear..close();
  }

  static Path _polyline(List<Offset> points, {bool close = false}) {
    final Path path = Path()..moveTo(points.first.dx, points.first.dy);
    for (final Offset point in points.skip(1)) {
      path.lineTo(point.dx, point.dy);
    }
    if (close) {
      path.close();
    }
    return path;
  }

  @override
  bool shouldRepaint(_ShellGlyphPainter oldDelegate) =>
      oldDelegate.glyph != glyph || oldDelegate.color != color;
}
