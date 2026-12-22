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

import '../../l10n/l10n.dart';
import '../shortcuts/shortcut_catalog.dart';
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
    this.subject,
    super.key,
  });

  /// What the details are about, for the name of the toggle where several
  /// stand on one screen: "Details, Codex".
  final String? subject;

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

  void _toggle() {
    setState(() => _open = !_open);
    DetailsToggled(open: _open).dispatch(context);
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        DetailsToggle(
          keyPrefix: widget.keyPrefix,
          subject: widget.subject,
          open: _open,
          onToggle: _toggle,
        ),
        if (_open && widget.lines.isNotEmpty)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x1),
            child: Text(
              widget.lines.join('\n'),
              key: ValueKey<String>('${widget.keyPrefix}-details'),
              style: tokens.typography.ui12.tinted(tokens.colors.fg1),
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

/// The word "Details" alone, for a surface that puts what opens somewhere
/// else, as the plain isolation cards do.
class DetailsToggle extends StatefulWidget {
  /// Creates the toggle.
  const DetailsToggle({
    required this.keyPrefix,
    required this.open,
    required this.onToggle,
    this.subject,
    super.key,
  });

  /// See [DetailsDisclosure.keyPrefix].
  final String keyPrefix;

  /// See [DetailsDisclosure.subject].
  final String? subject;

  /// Whether the details stand open.
  final bool open;

  /// Opens or closes them.
  final VoidCallback onToggle;

  @override
  State<DetailsToggle> createState() => _DetailsToggleState();
}

class _DetailsToggleState extends State<DetailsToggle> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String label = widget.open
        ? l10n.isolationCardHideDetails
        : l10n.isolationCardDetails;
    // Ein Wort mit Winkel, kein Knopf: Es steht auf der Kante des Grundes
    // und ist leiser als der Fix darüber. Ein Fokusstopp ist es trotzdem,
    // `Enter` und `Leertaste` klappen es auf (`docs/UX.md` 5.1).
    return Semantics(
      key: ValueKey<String>('${widget.keyPrefix}-details-toggle'),
      // Ein eigener Knoten: Als einziges Control einer Karte ginge der
      // Knopf sonst in ihrem Namen auf (GitHub #274).
      container: true,
      button: true,
      focusable: true,
      expanded: widget.open,
      label: switch (widget.subject) {
        final String subject => l10n.controlFor(label, subject),
        null => label,
      },
      onTap: widget.onToggle,
      excludeSemantics: true,
      child: FocusableActionDetector(
        mouseCursor: SystemMouseCursors.click,
        // Vor der Bindung des Rahmens, der `Enter` sonst an „Weiter" gibt.
        shortcuts: _activateShortcuts,
        onShowFocusHighlight: (bool on) => setState(() => _focused = on),
        actions: <Type, Action<Intent>>{
          ActivateIntent: CallbackAction<ActivateIntent>(
            onInvoke: (_) {
              widget.onToggle();
              return null;
            },
          ),
        },
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onToggle,
          child: HFocusRing.inline(
            visible: _focused,
            radius: tokens.radii.control,
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: tokens.sizes.hitMin),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  Text(
                    label,
                    style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                  ),
                  SizedBox(width: tokens.spacing.x1),
                  RotatedBox(
                    quarterTurns: widget.open ? 1 : 0,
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

/// Says upwards that a "Details" opened or closed.
class DetailsToggled extends Notification {
  /// Creates the note.
  const DetailsToggled({required this.open});

  /// Whether it is open now.
  final bool open;
}

/// `Enter` and `Space` on a focused "Details", from the catalogue.
final Map<ShortcutActivator, Intent> _activateShortcuts =
    AppShortcut.bind<Intent>(<AppShortcut, Intent>{
      AppShortcut.controlActivate: const ActivateIntent(),
    });
