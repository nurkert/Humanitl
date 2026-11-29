/// A part of the window that can be read but not used (#149): while the
/// connection to the background service is frozen, the settings and the
/// guided agent setup of the start window stay on screen, and nothing in
/// them reaches the background service.
///
/// Three things hold that:
///
/// - **No pointer.** An [EagerGestureRecognizer] above the area wins every
///   gesture arena at once, so no tap, press or drag below it fires. The
///   scroll wheel does not go through the arena; the area can still be
///   scrolled and read.
/// - **No keyboard.** [ExcludeFocus] takes the focus away, so `Enter` or
///   `Space` on a control cannot press it either.
/// - **It looks used up.** With [dim] the area takes [frozenOpacity], the
///   same as every switched-off action of the frozen start window.
///
/// The controls below do not know about it; the writes they would send are
/// refused once more by `requireLive` (`core/ipc/connection.dart`).
library;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

/// The opacity of an action that is off while the connection is frozen.
///
/// The disabled style of a button alone changes only the colour of its
/// word, and next to the snapshot of a list that reads as "available"
/// (#149); half the opacity says "not now" at a glance.
const double frozenOpacity = 0.5;

/// [child], at [frozenOpacity] while [off].
Widget dimWhenOff({required bool off, required Widget child}) =>
    off ? Opacity(opacity: frozenOpacity, child: child) : child;

/// The area.
class ReadOnlyArea extends StatelessWidget {
  /// Makes [child] read only while [readOnly].
  const ReadOnlyArea({
    required this.readOnly,
    required this.child,
    this.dim = false,
    super.key,
  });

  /// Whether the area is read only now.
  final bool readOnly;

  /// Whether the area also takes [frozenOpacity].
  final bool dim;

  /// The area.
  final Widget child;

  @override
  Widget build(BuildContext context) {
    // Immer dieselbe Gestalt, damit der Zustand darunter einen Wechsel
    // übersteht: nur die Schalter ändern sich.
    return RawGestureDetector(
      behavior: HitTestBehavior.translucent,
      gestures: <Type, GestureRecognizerFactory>{
        if (readOnly)
          EagerGestureRecognizer:
              GestureRecognizerFactoryWithHandlers<EagerGestureRecognizer>(
                EagerGestureRecognizer.new,
                (EagerGestureRecognizer _) {},
              ),
      },
      child: ExcludeFocus(
        excluding: readOnly,
        child: Opacity(
          opacity: readOnly && dim ? frozenOpacity : 1,
          child: child,
        ),
      ),
    );
  }
}
