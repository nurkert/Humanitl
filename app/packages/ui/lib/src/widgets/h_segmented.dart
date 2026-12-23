import 'package:flutter/widgets.dart';
import 'package:shadcn_flutter/shadcn_flutter.dart' as shad;

import '../theme/h_theme.dart';
import '../theme/shadcn_theme.dart';
import '../tokens/spacing.dart';
import '../tokens/tokens.dart';
import '../tokens/typography.dart';
import 'h_control.dart';
import 'h_focus_ring.dart';
import 'h_hairline.dart';

/// Eine Wahlmöglichkeit in [HSegmented] oder [HChoiceChips].
@immutable
class HSegmentOption<T> {
  /// Creates an option.
  const HSegmentOption({
    required this.value,
    required this.label,
    this.leading,
    this.semanticsLabel,
    this.enabled = true,
  });

  /// Was die Wahl bedeutet.
  final T value;

  /// Die sichtbare Beschriftung, vom Aufrufer bereits übersetzt.
  final String label;

  /// Ein Glyph vor der Beschriftung, für eine Wahl, die eine Farbe trägt.
  final Widget? leading;

  /// Was ein Screenreader statt [label] sagt, wenn die Beschriftung ein
  /// Zeichen ist.
  final String? semanticsLabel;

  /// Falsch für eine einzelne Wahl, die gerade nicht geht, während die
  /// übrigen der Reihe wählbar bleiben. Warum sie nicht geht, sagt der
  /// Aufrufer daneben; das Segment selbst trägt keinen Text dafür.
  final bool enabled;
}

/// Eine Reihe sich ausschließender Wahlmöglichkeiten.
///
/// Die gewählte trägt die höchste Fläche und den Primärtext, nie die
/// Akzentfüllung: der Akzent gehört der einen Handlung des Screens, und ein
/// Formular mit vier gefüllten Segmenten hätte fünf (`docs/UX.md` 3.1).
/// Jedes Segment ist ein eigener Fokusstopp mit dem Ring von `HFocusRing` und
/// mindestens [HSize.hitMin] hoch (5.1, 6).
///
/// Der Rahmen um die Reihe ist ein `OutlinedContainer` der Bibliothek: er
/// bringt Fläche, Rahmen, Ecke und das Beschneiden mit, damit die Füllung
/// eines Segments an der Ecke nicht über den Rahmen läuft.
class HSegmented<T> extends StatelessWidget {
  /// Creates a segmented control.
  const HSegmented({
    required this.options,
    required this.selected,
    required this.onSelect,
    this.enabled = true,
    this.fitWidth,
    super.key,
  });

  /// Die Breite, in die die Reihe passen muss (GitHub #274): Sind die Wörter
  /// zusammen breiter, stehen die Segmente untereinander. Null lässt sie
  /// nebeneinander. Der Aufrufer nennt sie, weil ein `LayoutBuilder` hier
  /// jede Reihe unter `IntrinsicWidth` bräche.
  final double? fitWidth;

  /// Die Breite der Reihe mit [options] nebeneinander.
  double _rowWidth(BuildContext context, HTokens tokens) {
    double width = 2 * HSize.hairline + (options.length - 1) * HSize.hairline;
    for (final HSegmentOption<T> option in options) {
      final TextPainter painter = TextPainter(
        text: TextSpan(
          text: option.label,
          style: DefaultTextStyle.of(context).style
              .merge(tokens.typography.ui12.medium),
        ),
        textDirection: Directionality.of(context),
        textScaler: MediaQuery.textScalerOf(context),
      )..layout();
      width += painter.width + 2 * (HSpace.x2 + HFocusRing.width);
      if (option.leading != null) {
        width += tokens.sizes.tick + tokens.spacing.x1;
      }
      painter.dispose();
    }
    return width;
  }

  /// Die Wahlmöglichkeiten in der Reihenfolge, in der sie stehen.
  final List<HSegmentOption<T>> options;

  /// Die gewählte.
  final T selected;

  /// Wird mit der Wahl gerufen.
  final ValueChanged<T> onSelect;

  /// Falsch für etwas, das niemand ändern darf.
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final double? fitWidth = this.fitWidth;
    final bool vertical =
        fitWidth != null && _rowWidth(context, tokens) > fitWidth;
    return HTheme.host(
      context,
      _HSegmentFrame(
        // Ein `Flex` für beide Richtungen: Der Fokus eines Segments bleibt,
        // wenn die Reihe umbricht.
        child: Flex(
          direction: vertical ? Axis.vertical : Axis.horizontal,
          crossAxisAlignment: vertical
              ? CrossAxisAlignment.stretch
              : CrossAxisAlignment.center,
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            for (int i = 0; i < options.length; i++) ...<Widget>[
              if (i > 0)
                HHairline(
                  vertical: !vertical,
                  length: vertical ? null : tokens.sizes.hitMin,
                ),
              HSegment<T>(
                option: options[i],
                selected: options[i].value == selected,
                enabled: enabled && options[i].enabled,
                onSelect: onSelect,
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// Eine Gruppe von Wahlmöglichkeiten, von denen beliebig viele an sein dürfen.
class HChoiceChips<T> extends StatelessWidget {
  /// Creates a chip group.
  const HChoiceChips({
    required this.options,
    required this.selected,
    required this.onToggle,
    this.enabled = true,
    this.alignment = WrapAlignment.start,
    super.key,
  });

  /// Die Wahlmöglichkeiten.
  final List<HSegmentOption<T>> options;

  /// Welche davon an sind.
  final Set<T> selected;

  /// Wird mit der angetippten Wahl gerufen.
  final ValueChanged<T> onToggle;

  /// Falsch für etwas, das niemand ändern darf.
  final bool enabled;

  /// Wohin die Chips einer Zeile rücken, wenn sie umbrechen: an den Anfang,
  /// oder ans Ende, wo ein Control an der rechten Kante einer Zeile steht
  /// (die Einstellungen, HUM-404).
  final WrapAlignment alignment;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return HTheme.host(
      context,
      Wrap(
        alignment: alignment,
        spacing: tokens.spacing.x1,
        runSpacing: tokens.spacing.x1,
        children: <Widget>[
          for (final HSegmentOption<T> option in options)
            _HSegmentFrame(
              child: HSegment<T>(
                option: option,
                selected: selected.contains(option.value),
                enabled: enabled && option.enabled,
                onSelect: onToggle,
              ),
            ),
        ],
      ),
    );
  }
}

/// Der Rahmen um eine Reihe von Segmenten oder um einen einzelnen Chip.
class _HSegmentFrame extends StatelessWidget {
  const _HSegmentFrame({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return shad.OutlinedContainer(
      backgroundColor: const Color(0x00000000),
      borderColor: tokens.colors.line,
      borderWidth: HSize.hairline,
      borderRadius: HRadius.controlRadius,
      child: child,
    );
  }
}

/// Ein einzelnes Segment. Öffentlich, weil [HSegmented] und [HChoiceChips]
/// dasselbe Verhalten teilen und eine Kopie davon sofort auseinanderliefe.
class HSegment<T> extends StatelessWidget {
  /// Creates one segment.
  const HSegment({
    required this.option,
    required this.selected,
    required this.enabled,
    required this.onSelect,
    super.key,
  });

  /// Die Wahl, für die dieses Segment steht.
  final HSegmentOption<T> option;

  /// Ob sie gewählt ist.
  final bool selected;

  /// Ob das Segment auf Eingaben reagiert.
  final bool enabled;

  /// Wird mit dem Wert der Wahl gerufen.
  final ValueChanged<T> onSelect;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final Widget? leading = option.leading;
    return Semantics(
      button: true,
      selected: selected,
      enabled: enabled,
      label: option.semanticsLabel ?? option.label,
      onTap: enabled ? () => onSelect(option.value) : null,
      excludeSemantics: true,
      child: HControl(
        enabled: enabled,
        onPressed: enabled ? () => onSelect(option.value) : null,
        radius: tokens.radii.control,
        leading: leading,
        leadingGap: tokens.spacing.x1,
        fill: (HTokens tokens, Set<WidgetState> states) =>
            HShadcnButtonStyle.segmentFill(tokens, states, selected: selected),
        style: (HTokens tokens, Color fill) =>
            HShadcnButtonStyle.segment(tokens, selected: selected, fill: fill),
        builder: (BuildContext context, Set<WidgetState> states, Color fill) =>
            ConstrainedBox(
              constraints: BoxConstraints(minHeight: tokens.sizes.hitMin),
              child: Center(
                widthFactor: 1,
                heightFactor: 1,
                child: Text(option.label),
              ),
            ),
      ),
    );
  }
}
