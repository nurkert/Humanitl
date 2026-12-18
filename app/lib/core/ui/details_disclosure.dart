/// The quiet "Details" that opens the daemon's own sentence in place
/// (GitHub #232, shared since #238).
///
/// Die Isolationskarten und die ruhigen Zeilen der Erstlauf-Strecke
/// (abgelehntes Beenden, gescheiterte Installation) zeigen den übersetzten
/// Grund und legen den Satz des Hintergrunddienstes dahinter. Ein Widget für
/// alle, damit Fokus, Taste und Vorleser überall gleich sind.
///
/// Lebt in `core/ui`, weil mehrere Features es zeichnen und kein Feature ein
/// anderes importiert (ARCHITECTURE 5).
library;

import 'package:flutter/widgets.dart';

import '../shortcuts/shortcut_catalog.dart';
import '../../l10n/l10n.dart';
import 'ui.dart';

/// [lines] and [more] under a quiet "Details" that opens in place.
///
/// Closed, neither is built at all, so neither the eye nor a screen reader
/// meets them before the person asks for them. The toggle carries the key
/// `<keyPrefix>-details-toggle`, the opened text `<keyPrefix>-details`.
class DetailsDisclosure extends StatefulWidget {
  /// Creates the toggle for [lines].
  const DetailsDisclosure({
    required this.keyPrefix,
    required this.lines,
    this.more,
    super.key,
  });

  /// The start of the keys of toggle and text.
  final String keyPrefix;

  /// What opens, one line each: typically the daemon's own sentence, behind
  /// the hint that it is untranslated where the interface speaks another
  /// language.
  final List<String> lines;

  /// What opens under [lines] beyond text, such as code, documentation and
  /// a fix of the finding (the failure card of the start window, #248).
  final Widget? more;

  @override
  State<DetailsDisclosure> createState() => _DetailsDisclosureState();
}

class _DetailsDisclosureState extends State<DetailsDisclosure> {
  bool _open = false;
  bool _focused = false;

  void _toggle() => setState(() => _open = !_open);

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String label = _open
        ? l10n.isolationCardHideDetails
        : l10n.isolationCardDetails;
    // Ein Wort mit Winkel, kein Knopf: Es steht auf der Kante des Grundes
    // und ist leiser als der Fix darüber. Ein Fokusstopp ist es trotzdem,
    // `Enter` und `Leertaste` klappen es auf (`docs/UX.md` 5.1).
    final Widget toggle = Semantics(
      key: ValueKey<String>('${widget.keyPrefix}-details-toggle'),
      button: true,
      focusable: true,
      expanded: _open,
      label: label,
      onTap: _toggle,
      excludeSemantics: true,
      child: FocusableActionDetector(
        mouseCursor: SystemMouseCursors.click,
        // Vor der Bindung des Rahmens, der `Enter` sonst an „Weiter" gibt.
        shortcuts: _activateShortcuts,
        onShowFocusHighlight: (bool on) => setState(() => _focused = on),
        actions: <Type, Action<Intent>>{
          ActivateIntent: CallbackAction<ActivateIntent>(
            onInvoke: (_) {
              _toggle();
              return null;
            },
          ),
        },
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: _toggle,
          child: HFocusRing.inline(
            visible: _focused,
            radius: tokens.radii.control,
            child: ConstrainedBox(
              constraints: const BoxConstraints(minHeight: HSize.hitMin),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  Text(
                    label,
                    style: tokens.typography.ui12.tinted(tokens.colors.fg2),
                  ),
                  SizedBox(width: tokens.spacing.x1),
                  RotatedBox(
                    quarterTurns: _open ? 1 : 0,
                    child: HGlyphIcon(
                      HGlyph.chevronRight,
                      size: 12,
                      color: tokens.colors.fg2,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        toggle,
        if (_open && widget.lines.isNotEmpty)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x1),
            child: Text(
              widget.lines.join('\n'),
              key: ValueKey<String>('${widget.keyPrefix}-details'),
              style: tokens.typography.ui12.tinted(tokens.colors.fg2),
            ),
          ),
        if (_open && widget.more != null)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x1),
            child: widget.more,
          ),
      ],
    );
  }
}

/// `Enter` and `Space` on a focused "Details", from the catalogue.
final Map<ShortcutActivator, Intent> _activateShortcuts =
    AppShortcut.bind<Intent>(<AppShortcut, Intent>{
      AppShortcut.controlActivate: const ActivateIntent(),
    });
