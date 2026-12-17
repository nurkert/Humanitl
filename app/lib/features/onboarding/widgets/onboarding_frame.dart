/// The frame every screen of the first-run flow shares (GitHub #190): the
/// quiet progress mark of five dots on top, the screen's content in the
/// middle, scrolled when the window is small, and the keys of the flow.
///
/// `Enter` triggers the screen's one primary action and `Esc` goes back,
/// unless the focused control takes the key itself: a focused button
/// presses itself on `Enter`, a text field submits. The focus follows the
/// reading order, top to bottom and left to right: the content comes
/// before the footer, and each is read in reading order.
library;

import 'package:flutter/widgets.dart';

import '../../../core/shortcuts/shortcut_catalog.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_view.dart';

/// The width of the content of a screen with text and rows.
const double onboardingNarrowWidth = 640;

/// The width of the content of the isolation screen: wide enough for the
/// three cards side by side in a window of 1000 pixels, and still a centred
/// column with a margin to the window's edge, like every other screen
/// (GitHub #232).
const double onboardingWideWidth = isolationCardsRowWidth;

/// One screen of the flow in its frame.
class OnboardingFrame extends StatelessWidget {
  /// Creates the frame of [step].
  const OnboardingFrame({
    required this.step,
    required this.child,
    required this.onPrimary,
    this.onBack,
    this.footer,
    this.maxWidth = onboardingNarrowWidth,
    this.centered = false,
    super.key,
  });

  /// The screen, for the progress mark.
  final OnboardingStep step;

  /// The content.
  final Widget child;

  /// The screen's primary action, for `Enter`; null while it is disabled.
  final VoidCallback? onPrimary;

  /// Back, for `Esc`; null on the first screen.
  final VoidCallback? onBack;

  /// The row of actions at the bottom; null when the content carries them.
  final Widget? footer;

  /// The width of the content.
  final double maxWidth;

  /// Whether the content stands in the vertical middle (the welcome).
  final bool centered;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final VoidCallback? primary = onPrimary;
    final VoidCallback? back = onBack;
    final double side = tokens.spacing.x5;
    Widget bounded(Widget child) => Center(
      child: ConstrainedBox(
        constraints: BoxConstraints(maxWidth: maxWidth),
        child: child,
      ),
    );
    final Widget? footer = this.footer;
    // Die Tasten kommen aus dem Katalog (HUM-420). Eine Handlung, die
    // gerade nicht geht, lässt die Taste durch, statt sie zu schlucken.
    return Shortcuts(
      shortcuts: AppShortcut.bind<Intent>(<AppShortcut, Intent>{
        AppShortcut.onboardingPrimary: const _PrimaryIntent(),
        AppShortcut.onboardingBack: const _BackIntent(),
      }),
      child: Actions(
        actions: <Type, Action<Intent>>{
          _PrimaryIntent: _PrimaryAction(primary),
          _BackIntent: _CallbackIntentAction<_BackIntent>(back),
        },
        // Erst der Inhalt, dann die Fußzeile, je in Lesereihenfolge. Ohne die
        // zwei Gruppen sortierte die Lesereihenfolge nach Rechtecken über
        // beide hinweg, und ein gescrollter Inhalt schob „Zurück" vor die
        // Karten.
        child: FocusTraversalGroup(
          policy: OrderedTraversalPolicy(),
          child: ColoredBox(
            color: tokens.colors.bg0,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                // Der Rahmen hält den Fokus, solange kein Control ihn hat: so
                // erreichen `Enter` und `Esc` die Bindungen schon beim ersten
                // Bild. Ein Punkt ohne Fläche ganz oben und kein Halt der
                // Tab-Reihenfolge, damit `Tab` beim ersten Control beginnt.
                const FocusTraversalOrder(
                  order: NumericFocusOrder(0),
                  child: Focus(
                    autofocus: true,
                    skipTraversal: true,
                    child: SizedBox.shrink(),
                  ),
                ),
                Padding(
                  padding: EdgeInsets.only(
                    top: tokens.spacing.x6,
                    bottom: tokens.spacing.x4,
                  ),
                  child: Center(child: OnboardingDots(step: step)),
                ),
                Expanded(
                  child: LayoutBuilder(
                    builder:
                        (BuildContext context, BoxConstraints constraints) =>
                            SingleChildScrollView(
                              padding: EdgeInsets.symmetric(horizontal: side),
                              child: ConstrainedBox(
                                constraints: BoxConstraints(
                                  minHeight: centered
                                      ? constraints.maxHeight
                                      : 0,
                                ),
                                child: Align(
                                  alignment: centered
                                      ? Alignment.center
                                      : Alignment.topCenter,
                                  child: Padding(
                                    padding: EdgeInsets.symmetric(
                                      vertical: tokens.spacing.x4,
                                    ),
                                    child: _section(1, bounded(child)),
                                  ),
                                ),
                              ),
                            ),
                  ),
                ),
                if (footer != null)
                  DecoratedBox(
                    decoration: BoxDecoration(
                      border: Border(
                        top: BorderSide(color: tokens.colors.line),
                      ),
                    ),
                    child: Padding(
                      padding: EdgeInsets.symmetric(
                        horizontal: side,
                        vertical: tokens.spacing.x4,
                      ),
                      child: _section(2, bounded(footer)),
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

/// `Enter` on a screen of the flow.
class _PrimaryIntent extends Intent {
  const _PrimaryIntent();
}

/// `Esc` on a screen of the flow.
class _BackIntent extends Intent {
  const _BackIntent();
}

/// Runs [callback]; disabled, and so lets the key through, without one.
class _CallbackIntentAction<T extends Intent> extends Action<T> {
  _CallbackIntentAction(this.callback);

  final VoidCallback? callback;

  @override
  bool isEnabled(T intent) => callback != null;

  @override
  Object? invoke(T intent) {
    callback?.call();
    return null;
  }
}

/// The primary action on `Enter`, except while a text field has the focus:
/// there `Enter` submits the field, and the key goes on to the text input.
class _PrimaryAction extends _CallbackIntentAction<_PrimaryIntent> {
  _PrimaryAction(super.callback);

  @override
  bool isEnabled(_PrimaryIntent intent) {
    if (!super.isEnabled(intent)) {
      return false;
    }
    final BuildContext? focused = FocusManager.instance.primaryFocus?.context;
    if (focused == null) {
      return true;
    }
    if (focused.widget is EditableText) {
      return false;
    }
    return focused.findAncestorWidgetOfExactType<EditableText>() == null;
  }
}

/// Part [order] of the screen, its controls in reading order.
Widget _section(double order, Widget child) => FocusTraversalOrder(
  order: NumericFocusOrder(order),
  child: FocusTraversalGroup(
    policy: ReadingOrderTraversalPolicy(),
    child: child,
  ),
);

/// The five dots: the current one a short bar in the accent, the ones
/// behind in `fg2`, the ones ahead as a hairline ring.
class OnboardingDots extends StatelessWidget {
  /// Creates the mark for [step].
  const OnboardingDots({required this.step, super.key});

  /// The current screen.
  final OnboardingStep step;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    // Kleine Bewegung, die das System abschalten kann (GitHub #190,
    // Fallstrick „reduced motion").
    final Duration duration = HReducedMotion.displace(
      context,
      tokens.motion.arrive,
    );
    return Semantics(
      key: const Key('onboarding-dots'),
      label: context.l10n.onboardingProgress(
        step.index + 1,
        OnboardingStep.values.length,
      ),
      child: ExcludeSemantics(
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            for (final OnboardingStep dot in OnboardingStep.values) ...<Widget>[
              if (dot != OnboardingStep.values.first)
                SizedBox(width: tokens.spacing.x2),
              AnimatedContainer(
                key: ValueKey<String>('onboarding-dot-${dot.name}'),
                duration: duration,
                curve: tokens.motion.enter,
                width: dot == step ? 20 : 6,
                height: 6,
                decoration: BoxDecoration(
                  color: dot == step
                      ? tokens.colors.accent
                      : dot.index < step.index
                      ? tokens.colors.fg2
                      : null,
                  border: dot.index > step.index
                      ? Border.all(color: tokens.colors.lineStrong)
                      : null,
                  borderRadius: BorderRadius.circular(3),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// The footer of a screen: "Back" on the left, the primary action on the
/// right, and at most one quiet action between them.
class OnboardingActions extends StatelessWidget {
  /// Creates the footer.
  const OnboardingActions({
    required this.primary,
    this.onBack,
    this.secondary,
    super.key,
  });

  /// The one primary button.
  final Widget primary;

  /// Back; null on a screen without it.
  final VoidCallback? onBack;

  /// A quiet action before the primary one.
  final Widget? secondary;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final VoidCallback? back = onBack;
    final Widget? secondary = this.secondary;
    return Row(
      children: <Widget>[
        if (back != null)
          HButton(
            key: const Key('onboarding-back'),
            variant: HButtonVariant.ghost,
            size: HButtonSize.md,
            onPressed: back,
            child: Text(context.l10n.onboardingBack),
          ),
        const Spacer(),
        if (secondary != null) ...<Widget>[
          secondary,
          SizedBox(width: tokens.spacing.x2),
        ],
        primary,
      ],
    );
  }
}

/// The heading of a screen, with an optional sentence under it.
class OnboardingHeading extends StatelessWidget {
  /// Creates the heading.
  const OnboardingHeading({required this.title, this.lead, super.key});

  /// The question or the statement of the screen.
  final String title;

  /// One sentence under it.
  final String? lead;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final String? lead = this.lead;
    return Padding(
      padding: EdgeInsets.only(bottom: tokens.spacing.x5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Semantics(
            header: true,
            child: Text(
              title,
              key: const Key('onboarding-title'),
              style: tokens.typography.ui20.semibold.tinted(tokens.colors.fg0),
            ),
          ),
          if (lead != null) ...<Widget>[
            SizedBox(height: tokens.spacing.x2),
            Text(
              lead,
              key: const Key('onboarding-lead'),
              style: tokens.typography.ui13.tinted(tokens.colors.fg1),
            ),
          ],
        ],
      ),
    );
  }
}
