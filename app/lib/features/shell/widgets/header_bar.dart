/// The 40 px header: wordmark, section title, intercept pill (a button since
/// HUM-407), hold count,
/// isolation ring, the palette button, the settings gear and the window
/// buttons. It is the title bar of the window as well (HUM-255). The hold
/// count stands only while no chip row stands above the session (#148): the
/// row names it for the session.
library;

import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/connection.dart';
import '../../../core/shortcuts/intents.dart';
import '../../../core/ui/app_mark.dart';
import '../../../core/ui/hover_label.dart';
import '../../../core/ui/shell_glyph.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../../intercept/providers/flows.dart';
import '../../onboarding/onboarding_queue.dart';
import '../../sandbox/providers/sandbox_status_provider.dart';
import '../../sandbox/sandbox_text.dart';
import '../providers/session_status.dart';
import '../section.dart';
import 'intercept_pill.dart';
import 'window_frame.dart';

/// The header.
///
/// A consumer rather than a plain widget so that the hold badge rebuilds on
/// its own: the count comes from [heldFlowsProvider], the very list the queue
/// pane draws, and reading it in the shell would rebuild every section on
/// every decision.
class HeaderBar extends ConsumerWidget {
  /// Creates the header for [section].
  const HeaderBar({
    required this.section,
    required this.onPalette,
    required this.onSettings,
    this.onAskPause,
    this.settingsFocus,
    super.key,
  });

  /// The shown section; its title sits next to the wordmark.
  final Section section;

  /// Opens the command palette.
  final VoidCallback onPalette;

  /// Opens the settings overlay, the same as `Ctrl+,` (HUM-275).
  final VoidCallback onSettings;

  /// Opens the question before intercepting is paused (HUM-407); without it
  /// the intercept pill only shows.
  final VoidCallback? onAskPause;

  /// The node of the gear, so the overlay can give the keyboard back to it
  /// when it closes (HUM-404).
  final FocusNode? settingsFocus;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final int heldCount = ref.watch(heldFlowsProvider).length;
    // Steht die Chipreihe über der Session, nennt sie die wartenden
    // Anfragen dieser Session; der Kopf wiederholt die Zahl dann nicht
    // (#148).
    final bool chips = ref.watch(statusChipsShownProvider);
    return SizedBox(
      height: tokens.sizes.headerBar,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: tokens.colors.bg1,
          border: Border(bottom: BorderSide(color: tokens.colors.line)),
        ),
        // Die Kopfleiste ist die Titelleiste des Fensters (HUM-255): Wer auf
        // ihr zieht, verschiebt das Fenster. Was nur anzeigt, laesst den
        // Zeiger deshalb zur Griff-Flaeche darunter durch; ein Text meldet
        // sich sonst selbst als getroffen und waere ein toter Fleck. Was
        // bedient wird, faengt ihn selbst.
        child: WindowDragArea(
          child: Padding(
            padding: titleBarPadding(context, tokens.spacing.x3),
            child: Row(
              children: <Widget>[
                const IgnorePointer(child: Wordmark()),
                SizedBox(width: tokens.spacing.x4),
                // Der Titel nimmt den freien Platz und kuerzt sich als
                // Erstes, damit Abzeichen und Fensterknoepfe auch bei
                // doppelter Schriftgroesse in die Leiste passen.
                Expanded(
                  child: IgnorePointer(
                    child: Text(
                      section.label(l10n),
                      key: const Key('header-section-title'),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: tokens.typography.ui13.medium.tinted(
                        tokens.colors.fg1,
                      ),
                    ),
                  ),
                ),
                // Die Pille ist ein Knopf, sobald der Daemon pausieren kann
                // (HUM-407); ohne Verbindung zeigt sie grau, warum niemand
                // abfaengt.
                InterceptPill(onAskPause: onAskPause),
                if (!chips) ...<Widget>[
                  SizedBox(width: tokens.spacing.x2),
                  IgnorePointer(
                    child: HBadge(
                      key: const Key('header-held-badge'),
                      text: l10n.shellHeldCount(heldCount),
                      color: heldCount > 0
                          ? tokens.state.held
                          : tokens.colors.fg1,
                    ),
                  ),
                ],
                SizedBox(width: tokens.spacing.x3),
                // Der Ring bleibt auch neben der Chipreihe: Er zeigt die
                // gemessenen Garantien, auch eine, die nicht hält; der Chip
                // nennt nur die Isolationsstufe (#148).
                const IsolationRing(),
                SizedBox(width: tokens.spacing.x3),
                HButton(
                  key: const Key('header-palette-button'),
                  variant: HButtonVariant.ghost,
                  onPressed: onPalette,
                  semanticsLabel: l10n.shellPaletteTitle,
                  child: Text(l10n.shellPaletteHint),
                ),
                SizedBox(width: tokens.spacing.x2),
                SettingsButton(onPressed: onSettings, focusNode: settingsFocus),
                SizedBox(width: tokens.spacing.x3),
                WindowButtons(
                  // Noch wartende Installationen des Erstlaufs (#274).
                  asksFirst: () =>
                      ref.read(queueCloseQuestionProvider.notifier).ask(),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// The gear that opens the settings sheet (HUM-275).
///
/// It stands in the header and not in the rail: the header is there in every
/// section and keeps its width when the rail is collapsed (HUM-254), so the
/// settings are one click away from anywhere without knowing `Ctrl+,`. The
/// tooltip names the shortcut, so the click also teaches it.
class SettingsButton extends StatelessWidget {
  /// Creates the button; [onPressed] opens the sheet.
  const SettingsButton({required this.onPressed, this.focusNode, super.key});

  /// Opens the settings overlay.
  final VoidCallback onPressed;

  /// A node held from outside, or null.
  final FocusNode? focusNode;

  @override
  Widget build(BuildContext context) {
    final String label = context.l10n.shellSettingsButton;
    // Ein `HButton` in der stillen Variante wie der Ring daneben: Fokus,
    // Enter, Leertaste und Druckzustand wie bei jedem Control
    // (`docs/UX.md` 5.1).
    // Below, not to the right: the gear sits beside the window buttons, and a
    // label to its right would run past the window edge.
    return HoverLabel(
      label: label,
      side: HoverLabelSide.below,
      child: HIconButton.builder(
        key: const Key('header-settings-button'),
        semanticsLabel: label,
        onPressed: onPressed,
        focusNode: focusNode,
        icon: (Color color) =>
            ShellGlyphIcon(ShellGlyph.settings, size: 16, color: color),
      ),
    );
  }
}

/// The application icon and the product name.
class Wordmark extends StatelessWidget {
  /// Creates the wordmark.
  const Wordmark({this.markSize = 16, this.style, super.key});

  /// Edge length of the application icon ([AppMark]).
  final double markSize;

  /// Text style of the name; 13/600 when null.
  final TextStyle? style;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        AppMark(size: markSize),
        SizedBox(width: tokens.spacing.x2),
        Text(
          context.l10n.appTitle,
          style:
              style ??
              tokens.typography.ui13.semibold.tinted(tokens.colors.fg0),
        ),
      ],
    );
  }
}

/// The 20 px isolation ring: one arc per guarantee, always in the header.
///
/// This is the product promise where it can always be seen (BACKLOG.md 5,
/// signature element 2). Each arc carries the state of one guarantee, and the
/// three states it can be in are the three the panel shows: grey when nothing
/// was measured, the warning yellow while the sandbox starts, green when the guarantee
/// holds and red when it does not. Grey is never a claim, and a closed green
/// ring is only ever three measured results.
///
/// A click goes to the sandbox section and opens the isolation tab, where the
/// evidence stands. It travels as a [NavIntent], the same way `Ctrl+4` does,
/// so there is exactly one way into a section.
///
/// **Ohne Verbindung macht der Ring keine Aussage.** Die drei Bögen zeigen
/// dann grau, den Zustand `IsolationSegment.unknown`, und der Atem hört auf.
/// Der Kopf steht außerhalb der eingefrorenen Fläche, also greift weder das
/// `TickerMode` darin noch der stehengebliebene Uhrenersatz; ohne diesen
/// Zweig malte der Ring die letzte Messung weiter grün und atmete gelb
/// vor sich hin, während das Banner darunter sagt, dass niemand antwortet.
/// Grün heißt „gemessen und hält" und ist nach `docs/UX.md` 4.2 Fall 4 nicht
/// mehr zu haben; grau ist keine Behauptung in beide Richtungen
/// (`backlog/CONVENTIONS.md` 4.13).
class IsolationRing extends ConsumerStatefulWidget {
  /// Creates the ring.
  const IsolationRing({this.size = 20, super.key});

  /// Diameter of the ring.
  final double size;

  @override
  ConsumerState<IsolationRing> createState() => _IsolationRingState();
}

class _IsolationRingState extends ConsumerState<IsolationRing>
    with SingleTickerProviderStateMixin {
  late final AnimationController _breath = AnimationController(
    vsync: this,
    duration: HMotion.breathe,
  );

  /// The breath runs while a guarantee is being measured and stops with it:
  /// a flag, not a scale (`docs/UX.md` 2.7). Under reduced motion the yellow
  /// stands still and says the same thing (2.10).
  void _syncBreath(bool measuring) {
    final bool wanted = measuring && !HReducedMotion.of(context);
    if (wanted && !_breath.isAnimating) {
      _breath.repeat(reverse: true);
    } else if (!wanted && _breath.isAnimating) {
      _breath
        ..stop()
        ..value = 0;
    }
  }

  @override
  void dispose() {
    _breath.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final bool live = ref.watch(linkLiveProvider);
    final SandboxStatus status =
        ref.watch(sandboxStatusProvider).value ?? const SandboxStatus();
    final List<IsolationSegment> segments = <IsolationSegment>[
      for (final IsolationCheck check in IsolationCheck.values)
        if (live) status.segmentFor(check) else IsolationSegment.unknown,
    ];
    _syncBreath(segments.contains(IsolationSegment.running));
    final IsolationCheckResult? failed = status.failedCheck;
    final Diagnostic? diagnostic = failed?.diagnostic;
    final String label = switch (failed) {
      null => l10n.shellIsolationPassed(
        status.checksPassed,
        IsolationCheck.values.length,
      ),
      _ => l10n.shellIsolationFailed(
        diagnostic == null
            ? isolationCheckSentence(l10n, failed.check)
            : DiagnosticL10n.resolve(diagnostic, l10n).title,
      ),
    };
    // Nothing measured is not a count of zero out of three: it is no answer
    // at all, and the label says that instead (CONVENTIONS 4.13). Und ohne
    // Verbindung wird gerade gar nichts gemessen, was ein dritter Satz ist:
    // Es gab eine Antwort, sie ist nur nicht mehr aktuell.
    final String tooltip = switch ((live, status.checks.isEmpty)) {
      (false, _) => l10n.shellIsolationDisconnected,
      (true, true) => l10n.shellIsolationUnknown,
      (true, false) => label,
    };
    // An `HButton` and not a bare gesture: the ring is a control, so it takes
    // focus, answers Enter and Space, and shows a pressed state like every
    // other control (`docs/UX.md` 5.1). The label is the ghost variant's
    // child, which is the painted ring itself.
    return HoverLabel(
      label: tooltip,
      child: HButton(
        key: const Key('header-isolation-ring'),
        variant: HButtonVariant.ghost,
        semanticsLabel: tooltip,
        onPressed: () => _open(context),
        child: AnimatedBuilder(
          animation: _breath,
          builder: (BuildContext context, Widget? _) => CustomPaint(
            size: Size.square(widget.size),
            painter: _RingPainter(
              colours: <Color>[
                for (final IsolationSegment segment in segments)
                  isolationSegmentColor(tokens, segment),
              ],
              // Only the arcs that are being measured breathe; a guarantee
              // that is proven or refuted stands still, because its answer is
              // in.
              breathing: <bool>[
                for (final IsolationSegment segment in segments)
                  segment == IsolationSegment.running,
              ],
              breath: _breath.value,
            ),
          ),
        ),
      ),
    );
  }

  /// Shows the sandbox section with the isolation tab open.
  void _open(BuildContext context) {
    ref.read(sandboxTabChoiceProvider.notifier).go(SandboxTab.isolation);
    Actions.invoke(context, NavIntent(Section.sandbox.index));
  }
}

class _RingPainter extends CustomPainter {
  _RingPainter({
    required this.colours,
    required this.breathing,
    required this.breath,
  });

  /// One colour per guarantee, in the order of the panel.
  final List<Color> colours;

  /// Which arcs are being measured right now.
  final List<bool> breathing;

  /// Where in the breath the ring is, 0 to 1.
  final double breath;

  @override
  void paint(Canvas canvas, Size size) {
    final Paint paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2
      ..strokeCap = StrokeCap.butt;
    final Rect rect = (Offset.zero & size).deflate(1);
    const double gap = 0.35;
    final double sweep = (2 * math.pi - 3 * gap) / colours.length;
    final double dim = 1 - breath * (1 - HMotion.breatheMinOpacity);
    for (int i = 0; i < colours.length; i++) {
      final double start = -math.pi / 2 + i * (sweep + gap);
      final Color colour = breathing[i]
          ? colours[i].withValues(alpha: colours[i].a * dim)
          : colours[i];
      canvas.drawArc(rect, start, sweep, false, paint..color = colour);
    }
  }

  @override
  bool shouldRepaint(_RingPainter oldDelegate) =>
      !listEquals(oldDelegate.colours, colours) ||
      !listEquals(oldDelegate.breathing, breathing) ||
      oldDelegate.breath != breath;
}
