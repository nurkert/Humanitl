/// What the header bar does in place of a toolkit title bar (HUM-255): it is
/// the handle that moves the window, and it carries the window buttons.
///
/// The Linux runner sets a GTK header bar but never shows it, so neither GTK
/// nor, on GNOME, the compositor draws a title bar above the app. Every call
/// to the window goes through [WindowPort]; no widget here knows
/// `window_manager`.
library;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/ui/hover_label.dart';
import '../../../core/ui/traffic_lights.dart';
import '../../../core/ui/ui.dart';
import '../../../core/ui/ui_scale.dart';
import '../../../l10n/l10n.dart';
import '../../tray/desktop_ports.dart';
import '../../tray/providers/attention.dart';

/// Lays [child] over a surface that moves the window when dragged and
/// maximizes or restores it on a double click.
///
/// The surface lies *below* [child], as a sibling in a [Stack], and not
/// around it. A double-tap recognizer in an ancestor would join the gesture
/// arena of every control in [child] and hold each click there until
/// `kDoubleTapTimeout` has passed. Below, it only gets the pointer where
/// [child] lets it through: on empty space and on whatever [child] wraps in
/// an [IgnorePointer]. A control in [child] takes its own clicks and drags,
/// so a click on it never moves the window.
class WindowDragArea extends ConsumerWidget {
  /// Creates the area around [child].
  const WindowDragArea({required this.child, super.key});

  /// The content of the bar.
  final Widget child;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    WindowPort window() => ref.read(desktopPortsProvider).window;
    return Stack(
      fit: StackFit.passthrough,
      children: <Widget>[
        Positioned.fill(
          child: GestureDetector(
            key: const Key('window-drag-area'),
            behavior: HitTestBehavior.opaque,
            onPanStart: (DragStartDetails _) => window().startDragging(),
            onDoubleTap: () => window().toggleMaximize(),
          ),
        ),
        child,
      ],
    );
  }
}

/// Whether the system draws the window buttons itself: the traffic lights of
/// macOS at the left end of the bar (HUM-325). Then [WindowButtons] stays
/// empty and the bar leaves [trafficLightInset] free.
bool get systemWindowButtons => defaultTargetPlatform == TargetPlatform.macOS;

/// The room the traffic lights take at the left end of the bar on macOS, in
/// pixels of the window.
const double trafficLightInset = 72;

/// The padding of a bar that doubles as title bar: [horizontal] on both
/// sides, plus [trafficLightInset] on the left where the system draws its
/// buttons.
///
/// Im Vollbild blendet macOS die Ampel aus, bis der Zeiger den oberen Rand
/// erreicht (HUM-383). Solange sie verborgen ist, gibt die Leiste ihren Platz
/// frei; [TrafficLightRoom] trägt, wie viel davon gerade frei bleibt, und
/// gleitet zwischen beiden Werten. Wer hier liest, baut in jedem Bild der
/// Bewegung neu.
///
/// Die Ampel zeichnet das System, nicht die Anwendung; sie wächst nicht mit
/// der Skalierung (HUM-356). Ihr Platz steht deshalb in Pixeln des Fensters
/// und wird durch die Skalierung geteilt, die unter [context] gilt: Bei 50 %
/// sind es 144 logische Pixel, die wieder 72 im Fenster ergeben, und der
/// Inhalt beginnt nicht unter der Ampel. Andere native Bedienelemente legt
/// die Anwendung nicht frei; die Knöpfe unter Linux zeichnet sie selbst.
EdgeInsets titleBarPadding(BuildContext context, double horizontal) {
  if (!systemWindowButtons) {
    return EdgeInsets.symmetric(horizontal: horizontal);
  }
  final double scale =
      (UiScaleScope.maybeOf(context)?.effective ?? uiScaleDefault) / 100;
  return EdgeInsets.only(
    left: horizontal + TrafficLightRoom.of(context) * trafficLightInset / scale,
    right: horizontal,
  );
}

/// Minimize, maximize or restore, and close: the window buttons at the right
/// end of the header bar.
///
/// They stay on every desktop. A tiling window manager may ignore minimize
/// and maximize, but GTK 3 cannot tell which one does, and guessing from
/// environment variables hides working buttons on desktops nobody listed
/// (HUM-255).
///
/// In front of a flow that is worked with the keyboard ([inTabOrder] false,
/// GitHub #274) `Tab` passes them by, so that no step ends on "Close"; a
/// pointer and assistive technology reach them as before, and the keyboard
/// has the window manager's own ways.
///
/// The focus never falls back on one of them (GitHub #325): when the control
/// that had it goes away, Flutter gives it to the one that had it before, and
/// if that was "Close", the next `Enter` would close the window. They take it
/// only from somebody who goes to them.
class WindowButtons extends ConsumerStatefulWidget {
  /// Creates the three buttons.
  const WindowButtons({this.inTabOrder = true, this.asksFirst, super.key});

  /// Whether `Tab` stops at the buttons.
  final bool inTabOrder;

  /// Called before "Close" closes; true keeps the window, because the screen
  /// asks first.
  final bool Function()? asksFirst;

  @override
  ConsumerState<WindowButtons> createState() => _WindowButtonsState();
}

class _WindowButtonsState extends ConsumerState<WindowButtons> {
  /// Around the three buttons, for asking whether one has the focus.
  final FocusNode _group = FocusNode(
    debugLabel: 'window-buttons',
    canRequestFocus: false,
    skipTraversal: true,
  );

  /// Who had the focus before the last change.
  FocusNode? _before;

  @override
  void initState() {
    super.initState();
    _before = FocusManager.instance.primaryFocus;
    FocusManager.instance.addListener(_focusMoved);
  }

  @override
  void dispose() {
    FocusManager.instance.removeListener(_focusMoved);
    _group.dispose();
    super.dispose();
  }

  void _focusMoved() {
    final FocusNode? now = FocusManager.instance.primaryFocus;
    final FocusNode? before = _before;
    if (identical(now, before)) {
      return;
    }
    _before = now;
    final bool gone =
        before != null &&
        (!(before.context?.mounted ?? false) || !before.canRequestFocus);
    if (gone && _group.hasFocus) {
      // Auf den Bereich darum, der bei `Enter` nichts tut; `Tab` geht von dort
      // weiter.
      now?.unfocus();
    }
  }

  @override
  Widget build(BuildContext context) {
    if (systemWindowButtons) {
      return const SizedBox.shrink();
    }
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    WindowPort window() => ref.read(desktopPortsProvider).window;
    final Widget row = Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        _WindowButton(
          key: const Key('window-minimize'),
          glyph: HGlyph.minus,
          label: l10n.shellWindowMinimize,
          onPressed: () => window().minimize(),
        ),
        SizedBox(width: tokens.spacing.x1),
        _WindowButton(
          key: const Key('window-maximize'),
          glyph: HGlyph.square,
          label: l10n.shellWindowMaximize,
          onPressed: () => window().toggleMaximize(),
        ),
        SizedBox(width: tokens.spacing.x1),
        // Der Weg des Fenstermanagers, nicht der des Tray-Menüs: `close`
        // schickt dasselbe `delete-event` wie das × eines Fenstermanagers.
        _WindowButton(
          key: const Key('window-close'),
          glyph: HGlyph.close,
          label: l10n.shellWindowClose,
          onPressed: () {
            if (!(widget.asksFirst?.call() ?? false)) {
              window().close();
            }
          },
        ),
      ],
    );
    return FocusTraversalGroup(
      descendantsAreTraversable: widget.inTabOrder,
      child: Focus(focusNode: _group, includeSemantics: false, child: row),
    );
  }
}

/// The title bar of a screen that fills the window without the shell: the
/// splash and the setup screen of a cold start (HUM-255).
///
/// The shell has its own: its header bar is the handle and carries the
/// buttons. Every other screen that takes the whole window stands below this
/// bar, so the window can be moved and closed with the mouse on every screen,
/// and the shell never shows two bars.
class WindowBar extends StatelessWidget {
  /// Creates the bar.
  const WindowBar({this.inTabOrder = true, this.asksFirst, super.key});

  /// See [WindowButtons.inTabOrder].
  final bool inTabOrder;

  /// See [WindowButtons.asksFirst].
  final bool Function()? asksFirst;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return SizedBox(
      key: const Key('window-bar'),
      height: tokens.sizes.headerBar,
      child: WindowDragArea(
        child: Padding(
          padding: titleBarPadding(context, tokens.spacing.x3),
          child: Row(
            children: <Widget>[
              const Spacer(),
              WindowButtons(inTabOrder: inTabOrder, asksFirst: asksFirst),
            ],
          ),
        ),
      ),
    );
  }
}

/// [child] below a [WindowBar], filling the rest of the window.
class WindowFramed extends StatelessWidget {
  /// Frames [child].
  const WindowFramed({
    required this.child,
    this.inTabOrder = true,
    this.asksFirst,
    super.key,
  });

  /// See [WindowButtons.inTabOrder].
  final bool inTabOrder;

  /// See [WindowButtons.asksFirst].
  final bool Function()? asksFirst;

  /// The screen below the bar.
  final Widget child;

  @override
  Widget build(BuildContext context) => Column(
    children: <Widget>[
      WindowBar(inTabOrder: inTabOrder, asksFirst: asksFirst),
      Expanded(child: child),
    ],
  );
}

class _WindowButton extends StatelessWidget {
  const _WindowButton({
    required this.glyph,
    required this.label,
    required this.onPressed,
    super.key,
  });

  final HGlyph glyph;
  final String label;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) => HoverLabel(
    label: label,
    side: HoverLabelSide.below,
    child: HIconButton(
      glyph: glyph,
      semanticsLabel: label,
      onPressed: onPressed,
    ),
  );
}
