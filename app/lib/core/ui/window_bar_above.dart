/// How much empty title bar stands right above a screen (GitHub #274).
///
/// The bar has no surface of its own, only the handle and the window buttons
/// at its end. A screen with a surface that ends at the window's edge, as the
/// rail of the first-run flow does, paints it on behind the bar, so it does
/// not look cut off. It paints only: the bar keeps every pointer there.
library;

import 'package:flutter/widgets.dart';

/// Says that a bar of [height] stands directly above [child].
class WindowBarAbove extends InheritedWidget {
  /// Creates the note.
  const WindowBarAbove({required this.height, required super.child, super.key});

  /// The height of the bar; 0 when something stands between it and [child].
  final double height;

  /// The height above [context]; 0 without a bar.
  static double of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<WindowBarAbove>()?.height ?? 0;

  @override
  bool updateShouldNotify(WindowBarAbove oldWidget) =>
      oldWidget.height != height;
}
