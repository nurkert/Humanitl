/// A choice among the saved model servers, as a button that opens a menu
/// under itself (HUM-405).
///
/// `packages/ui` has no select; this is the context menu of the status bar
/// switch (HUM-289), opened by a click on a button that names the current
/// choice. The entry of the current choice stays in the menu, disabled, so
/// the menu keeps its order (`docs/UX.md` 5.2).
///
/// The menu opens under the button with its right edge on the button's
/// right edge: the button stands at the right of a settings row, and a menu
/// that started at its left edge ran past it to the edge of the window
/// (GitHub #198).
library;

import 'package:flutter/widgets.dart';

import '../../../../core/ui/ui.dart';

/// The font of a [ServerPicker]'s label.
enum ServerPickerFont {
  /// `mono12`: names that are identifiers, such as a saved model server.
  mono,

  /// The font of a segmented choice (`ui12` medium), at the height of one:
  /// product names such as the agents (GitHub #198), in a row beside rows
  /// with segmented choices.
  ui,
}

/// One choice of a [ServerPicker].
@immutable
class ServerPickerOption {
  /// A choice with [value] and the text [label].
  const ServerPickerOption({required this.value, required this.label});

  /// What is chosen; the empty text means "the default".
  final String value;

  /// What the menu and the button say.
  final String label;
}

/// The button with the current choice and the menu of [options].
class ServerPicker extends StatefulWidget {
  /// Creates a picker on [value].
  const ServerPicker({
    required this.value,
    required this.options,
    required this.onSelected,
    required this.semanticsLabel,
    this.enabled = true,
    this.font = ServerPickerFont.mono,
    super.key,
  });

  /// The current choice.
  final String value;

  /// The choices, in menu order.
  final List<ServerPickerOption> options;

  /// Called with the chosen value, never with the current one.
  final ValueChanged<String> onSelected;

  /// What a screen reader says for the button.
  final String semanticsLabel;

  /// Whether the menu opens.
  final bool enabled;

  /// The font of the label, and with it the height of the button.
  final ServerPickerFont font;

  @override
  State<ServerPicker> createState() => _ServerPickerState();
}

class _ServerPickerState extends State<ServerPicker> {
  final HContextMenuController _menu = HContextMenuController();
  final GlobalKey _anchor = GlobalKey();

  void _open() {
    final RenderObject? box = _anchor.currentContext?.findRenderObject();
    if (box is! RenderBox || !box.hasSize) {
      return;
    }
    // In den Koordinaten des Knopfs, damit eine Skalierung der ganzen
    // Anwendung (HUM-356) Knopf und Menü gleich trifft. Links bleibt das
    // Menü im Fenster; dort fängt `HContextMenu` es ab.
    _menu.open(
      box.localToGlobal(
        Offset(box.size.width - HContextMenu.menuWidth, box.size.height + 2),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    String label = widget.value;
    for (final ServerPickerOption option in widget.options) {
      if (option.value == widget.value) {
        label = option.label;
      }
    }
    return HContextMenu(
      controller: _menu,
      semanticsLabel: widget.semanticsLabel,
      itemsBuilder: () => <HMenuItem>[
        for (final ServerPickerOption option in widget.options)
          HMenuItem(
            label: option.label,
            enabled: option.value != widget.value,
            onSelected: () => widget.onSelected(option.value),
          ),
      ],
      child: KeyedSubtree(
        key: _anchor,
        child: HButton(
          semanticsLabel: '${widget.semanticsLabel}: $label',
          onPressed: widget.enabled ? _open : null,
          child: ConstrainedBox(
            // Ein Segment ist `hitMin` hoch und hat seinen Rahmen darum; der
            // Knopf hat den Rahmen innen und `x1` Abstand oben und unten.
            constraints: BoxConstraints(
              minHeight: widget.font == ServerPickerFont.ui
                  ? HSize.hitMin + 2 * HSize.hairline - 2 * HSpace.x1
                  : 0,
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 200),
                  child: Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    // `ui` erbt die Schrift des Knopfs, die der Segmente.
                    style: widget.font == ServerPickerFont.mono
                        ? tokens.typography.mono12
                        : null,
                  ),
                ),
                SizedBox(width: tokens.spacing.x2),
                RotatedBox(
                  quarterTurns: 1,
                  child: HGlyphIcon(
                    HGlyph.chevronRight,
                    size: 12,
                    color: tokens.colors.fg1,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
