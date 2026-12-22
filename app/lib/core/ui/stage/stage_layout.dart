/// Where everything of the first-run stage stands (GitHub #274).
///
/// One pure function of the room there is: which of the three layouts, how
/// large the panel, where rail, pane and column, and where the ASCII fist.
/// The widgets of the stage only place what this file decides, so the
/// numbers can be tested without a widget and stand in one place. The
/// reasons behind them are in `docs/DESIGN.md`, "Onboarding stage".
///
/// Two proportions carry the composition. The golden ratio divides the
/// width into rail and pane, gives the fist its height and the capped panel
/// its shape; the lines of the thirds carry the middle of the fist.
library;

import 'dart:math' as math;
import 'dart:ui';

import 'package:flutter/foundation.dart';

import 'stage_scale.dart';

/// The golden section: the larger share of a length.
const double goldenShare = 0.618;

/// The smaller share of a length divided by the golden section.
const double goldenRest = 1 - goldenShare;

/// The three layouts of the stage.
enum StageMode {
  /// One column, for a popup and a tiled half of a screen.
  compact,

  /// Rail and pane over the whole room.
  wide,

  /// Rail and pane as one panel of bounded size in the middle.
  framed,
}

/// The measures of the stage in a room of a given size.
@immutable
final class StageLayout {
  const StageLayout._({
    required this.mode,
    required this.scale,
    required this.panel,
    required this.railWidth,
    required this.gutter,
    required this.columnWidth,
    required this.fist,
    this.barAbove = 0,
  });

  /// The layout for [room], with an empty title bar of [barAbove] over it.
  factory StageLayout.of(Size room, {double barAbove = 0}) {
    if (room.width < wideFrom || room.height < wideFromHeight) {
      return StageLayout._compact(room);
    }
    final StageScale scale = _scaleIn(room);
    final bool framed =
        room.width >= scale.panelWidth + 2 * panelMargin ||
        (room.height >= scale.panelHeight + 2 * panelMargin &&
            room.width >= framedFromWidth) ||
        scale != StageScale.standard;
    final Size size = framed
        ? Size(
            math.min(room.width - 2 * panelMargin, scale.panelWidth),
            // Ein breites, flaches Fenster gibt zuerst den Rand oben und
            // unten her, nie die Höhe, die Leiste und Inhalt brauchen.
            (room.height - 2 * panelMargin).clamp(
              wideFromHeight,
              scale.panelHeight,
            ),
          )
        : room;
    final double rail = (size.width * goldenRest).roundToDouble();
    final double gutter = framed ? scale.gutter : 32;
    // Ganz in der Leiste, auch auf einer schmalen, hohen Bühne.
    final double fistHeight = math.min(
      size.height * goldenShare,
      rail / fistAspect,
    );
    return StageLayout._(
      mode: framed ? StageMode.framed : StageMode.wide,
      scale: scale,
      panel: Rect.fromLTWH(
        ((room.width - size.width) / 2).roundToDouble(),
        ((room.height - size.height) / 2).roundToDouble(),
        size.width,
        size.height,
      ),
      railWidth: rail,
      gutter: gutter,
      columnWidth: math.min(scale.column, size.width - rail - 2 * gutter),
      // Unter der Liste der Schritte gehört die Leiste der Faust: auf ihrer
      // Achse, die Mitte auf der unteren Linie der Drittel. Ganz in einer
      // Fläche schneidet keine Kante sie an. Reicht die Liste so weit herab,
      // gibt die Faust oben nach ([belowSteps]).
      fist: Rect.fromCenter(
        center: Offset(rail / 2, size.height * 2 / 3),
        width: fistHeight * fistAspect,
        height: fistHeight,
      ),
      barAbove: framed ? 0 : barAbove,
    );
  }

  /// The largest scale whose panel the room can hold nearly whole.
  static StageScale _scaleIn(Size room) =>
      room.width >= grandFrom.width && room.height >= grandFrom.height
      ? StageScale.grand
      : room.width >= largeFrom.width && room.height >= largeFrom.height
      ? StageScale.large
      : StageScale.standard;

  factory StageLayout._compact(Size room) {
    const double gutter = 20;
    final double column = math.min(
      StageScale.standard.column,
      room.width - 2 * gutter,
    );
    final double third = room.height / 3;
    final double height = third * compactFistShare;
    final Rect fist = Rect.fromCenter(
      center: Offset(room.width * 2 / 3, third / 2),
      width: height * fistAspect,
      height: height,
    );
    final double heading = fist.left - gutter / 2 - (room.width - column) / 2;
    return StageLayout._(
      mode: StageMode.compact,
      scale: StageScale.standard,
      panel: Offset.zero & room,
      railWidth: 0,
      gutter: gutter,
      columnWidth: column,
      fist: room.height < compactFistFromHeight || heading < headingMinWidth
          ? null
          : fist,
    );
  }

  /// From this width on there is room for rail and pane: the pane then holds
  /// two level cards side by side.
  static const double wideFrom = 1080;

  /// From this width on a tall room frames the panel: its column then still
  /// holds two level cards side by side, as the wide layout before it.
  static const double framedFromWidth = 1200;

  /// From this height on the rail holds its five steps above the fist.
  static const double wideFromHeight = 620;

  /// From this room on the stage takes [StageScale.large].
  static const Size largeFrom = Size(1760, 980);

  /// From this room on the stage takes [StageScale.grand].
  static const Size grandFrom = Size(2176, 1300);

  /// The backdrop beside a capped panel, at least.
  static const double panelMargin = 48;

  /// Width of the fist by its height, over a whole turn (the bounds of
  /// `assets/brand/ascii_fist.json`).
  static const double fistAspect = 0.784;

  /// The share of the top third the fist of the compact layout takes.
  static const double compactFistShare = 0.92;

  /// Below this height the compact layout has no fist.
  static const double compactFistFromHeight = 480;

  /// The least width a heading keeps beside the compact fist.
  static const double headingMinWidth = 320;

  /// The least height at which the fist beside a rail is still a fist.
  static const double railFistMinHeight = 200;

  /// This layout with the fist clear of the steps, which end at [bottom] of
  /// the panel, their gap included. The fist keeps its foot and gives up
  /// height at the top; where too little is left there is no fist.
  StageLayout belowSteps(double bottom) {
    final Rect? fist = this.fist;
    if (!hasRail || fist == null || fist.top >= bottom) {
      return this;
    }
    final double height = fist.bottom - bottom;
    return StageLayout._(
      mode: mode,
      scale: scale,
      panel: panel,
      railWidth: railWidth,
      gutter: gutter,
      columnWidth: columnWidth,
      fist: height < railFistMinHeight
          ? null
          : Rect.fromLTWH(
              fist.center.dx - height * fistAspect / 2,
              bottom,
              height * fistAspect,
              height,
            ),
      barAbove: barAbove,
    );
  }

  /// Which of the three layouts.
  final StageMode mode;

  /// How large type, spacing and panel are.
  final StageScale scale;

  /// The stage in the room: all of it, or the capped panel in its middle.
  final Rect panel;

  /// The width of the rail; 0 without one.
  final double railWidth;

  /// The room beside the content column, at least.
  final double gutter;

  /// The width of the content and of the footer.
  final double columnWidth;

  /// Where the fist stands, from the top left of [panel]; null without one.
  final Rect? fist;

  /// How far the rail and its tape are painted on above the stage, behind
  /// the empty title bar; 0 in a framed panel, which has an edge of its own.
  final double barAbove;

  /// The room above the mark in the rail. The strip behind the title bar
  /// already gives some, so half of it is taken off.
  double get railTop => math.max(12, gutter - barAbove / 2);

  /// Whether the stage has a rail.
  bool get hasRail => mode != StageMode.compact;

  /// The left edge of the content column in [panel].
  double get columnLeft =>
      railWidth + (panel.width - railWidth - columnWidth) / 2;

  /// The width of the heading: in one column it ends before the fist, title
  /// and sentence alike; with a rail it takes the column.
  double get headingWidth {
    final Rect? fist = this.fist;
    return hasRail || fist == null
        ? columnWidth
        : math.min(columnWidth, fist.left - gutter / 2 - columnLeft);
  }

  /// The room above the title in the pane. One height for every screen in a
  /// window of one size, so that the title never jumps from step to step;
  /// only what stands below it differs. Beside the rail it is the golden
  /// section taken four times, which leaves the longest screen its room.
  double get titleTop =>
      hasRail ? math.max(gutter, (panel.height * 0.146).roundToDouble()) : 16;

  /// This layout in one column without its fist, unless [free]: the screen
  /// keeps the place beside its heading empty. A larger type needs the width
  /// for the heading, at [textScale].
  StageLayout compactFist({required bool free, double textScale = 1}) {
    if (hasRail ||
        fist == null ||
        free && headingWidth >= headingMinWidth * textScale) {
      return this;
    }
    return StageLayout._(
      mode: mode,
      scale: scale,
      panel: panel,
      railWidth: railWidth,
      gutter: gutter,
      columnWidth: columnWidth,
      fist: null,
      barAbove: barAbove,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is StageLayout &&
      other.mode == mode &&
      other.scale == scale &&
      other.panel == panel &&
      other.railWidth == railWidth &&
      other.gutter == gutter &&
      other.columnWidth == columnWidth &&
      other.fist == fist &&
      other.barAbove == barAbove;

  @override
  int get hashCode => Object.hash(
    mode,
    scale,
    panel,
    railWidth,
    gutter,
    columnWidth,
    fist,
    barAbove,
  );
}
