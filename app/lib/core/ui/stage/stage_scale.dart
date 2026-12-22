/// The type and the spacing of the first-run stage on a large screen (GitHub
/// #274).
///
/// A panel twice as large with the type of a list would look empty, and a
/// small panel on a large screen like a dialog. So the panel, the type, the
/// spacing and the controls grow together, in two steps: every size takes the next token
/// of its scale, or the one after it. Only the heading goes past the scale,
/// to a display size the rest of the program does not have.
library;

import 'package:flutter/widgets.dart';

import '../ui.dart';

/// How large the stage is drawn.
enum StageScale {
  /// The type and the spacing of the program.
  standard(panelWidth: 1440, panelHeight: 890, column: 640, gutter: 48),

  /// One token up, for a full screen of about 1920 × 1080.
  large(panelWidth: 1760, panelHeight: 1088, column: 720, gutter: 56),

  /// Two tokens up, for a full screen of about 2560 × 1440.
  grand(panelWidth: 2080, panelHeight: 1286, column: 880, gutter: 72);

  const StageScale({
    required this.panelWidth,
    required this.panelHeight,
    required this.column,
    required this.gutter,
  });

  /// The largest panel; with [panelHeight] a golden rectangle.
  final double panelWidth;

  /// The height that belongs to [panelWidth].
  final double panelHeight;

  /// The reading width of the content.
  final double column;

  /// The room beside the content column in a framed panel, at least.
  final double gutter;

  /// [base] with the type, the spacing and the controls of this scale.
  HTokens tokens(HTokens base) => switch (this) {
    standard => base,
    large => _scaled(base, _largeType, _largeSpace, _largeSize),
    grand => _scaled(base, _grandType, _grandSpace, _grandSize),
  };

  static final HTypography _largeType = HTypography(
    ui11: HType.ui12,
    ui12: HType.ui13,
    ui13: HType.ui14,
    ui14: HType.ui16,
    ui16: HType.ui20,
    ui20: _sized(HType.ui20, 26, 34),
    mono11: HType.mono12,
    mono12: HType.mono13,
    mono13: HType.mono14,
    mono14: _sized(HType.mono14, 16, 24),
  );

  static final HTypography _grandType = HTypography(
    ui11: HType.ui13,
    ui12: HType.ui14,
    ui13: HType.ui16,
    ui14: HType.ui16,
    ui16: HType.ui20,
    ui20: _sized(HType.ui20, 32, 40),
    mono11: HType.mono13,
    mono12: HType.mono14,
    mono13: _sized(HType.mono14, 16, 24),
    mono14: _sized(HType.mono14, 20, 28),
  );

  static const HSpacingTokens _largeSpace = HSpacingTokens(
    x3: HSpace.x4,
    x4: HSpace.x5,
    x5: HSpace.x6,
    x6: HSpace.x8,
    x7: HSpace.unit * 9,
    x8: HSpace.unit * 10,
  );

  static const HSpacingTokens _grandSpace = HSpacingTokens(
    x2: HSpace.x3,
    x3: HSpace.x5,
    x4: HSpace.x6,
    x5: HSpace.x8,
    x6: HSpace.unit * 10,
    x7: HSpace.unit * 11,
    x8: HSpace.unit * 12,
  );

  static const HSizeTokens _largeSize = HSizeTokens(
    hitMin: 32,
    hitDecision: Size(136, 36),
    tick: 16,
  );

  static const HSizeTokens _grandSize = HSizeTokens(
    hitMin: 36,
    hitDecision: Size(152, 40),
    tick: 18,
  );

  static TextStyle _sized(TextStyle style, double size, double line) =>
      style.copyWith(fontSize: size, height: line / size);

  static HTokens _scaled(
    HTokens base,
    HTypography typography,
    HSpacingTokens spacing,
    HSizeTokens sizes,
  ) => HTokens(
    brightness: base.brightness,
    colors: base.colors,
    state: base.state,
    method: base.method,
    stateText: base.stateText,
    methodText: base.methodText,
    terminal: base.terminal,
    typography: typography,
    spacing: spacing,
    radii: base.radii,
    sizes: sizes,
    motion: base.motion,
  );
}
