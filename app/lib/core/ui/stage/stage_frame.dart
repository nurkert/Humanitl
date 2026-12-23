/// The frame every screen of a guided page shares (GitHub #190): the
/// title at one height on every screen, the content below it, scrolled when
/// the window is small, the footer pinned below it, and the keys of the page. Where the
/// column stands decides the stage around it (GitHub #274).
///
/// `Enter` triggers the screen's one primary action and `Esc` goes back,
/// unless the focused control takes the key itself: a focused button
/// presses itself on `Enter`, a text field submits. The focus follows the
/// reading order, top to bottom and left to right: the content comes
/// before the footer, and each is read in reading order.
library;

import 'package:flutter/widgets.dart';

import '../../../l10n/l10n.dart';
import '../../shortcuts/shortcut_catalog.dart';
import '../ui.dart';
import 'stage.dart';
import 'stage_layout.dart';
import 'stage_scroll.dart';
import 'stage_steps.dart';
import 'stage_waiting.dart';

/// One screen of a guided page in its frame: the heading, the content below it
/// and the footer, all three on the one column of the stage.
class StageFrame extends StatelessWidget {
  /// Creates the frame.
  const StageFrame({
    required this.heading,
    required this.child,
    this.footer,
    required this.onPrimary,
    this.onBack,
    super.key,
  });

  /// What the screen asks or says.
  final Widget heading;

  /// The content below the heading.
  final Widget child;

  /// The row of actions at the bottom.
  ///
  /// Null for a screen that has none.
  final Widget? footer;

  /// The screen's primary action, for `Enter`; null while it is disabled.
  final VoidCallback? onPrimary;

  /// Back, for `Esc`; null on the first screen.
  final VoidCallback? onBack;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final StageLayoutScope scope = StageLayoutScope.scopeOf(context);
    final StageLayout layout = scope.layout;
    final double bottom = layout.hasRail ? layout.gutter : tokens.spacing.x3;
    final VoidCallback? primary = onPrimary;
    final VoidCallback? back = onBack;
    Widget column(Widget child) => Align(
      alignment: Alignment.topCenter,
      heightFactor: 1,
      child: SizedBox(width: layout.columnWidth, child: child),
    );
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
              if (!layout.hasRail)
                Padding(
                  padding: EdgeInsets.only(
                    top: tokens.spacing.x4,
                    bottom: tokens.spacing.x2,
                  ),
                  child: column(
                    StageInset(
                      child: Align(
                        alignment: Alignment.centerLeft,
                        // Unter sehr großer Schrift untereinander.
                        child: Wrap(
                          crossAxisAlignment: WrapCrossAlignment.center,
                          spacing: tokens.spacing.x5,
                          runSpacing: tokens.spacing.x2,
                          children: <Widget>[
                            const StageBrand(),
                            if (scope.steps case final StageSteps steps)
                              StageStepLine(steps: steps),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              Expanded(
                key: const Key('onboarding-content'),
                child: StageScroll(
                  bottom: bottom,
                  child: Padding(
                    padding: EdgeInsets.only(
                      top: layout.titleTop,
                      bottom: bottom,
                    ),
                    child: _section(1, column(_content(tokens))),
                  ),
                ),
              ),
              if (footer case final Widget footer)
                _section(
                  2,
                  Align(
                    alignment: Alignment.topCenter,
                    heightFactor: 1,
                    // Breiter als die Spalte: Die Fläche des leisen Knopfs
                    // reicht links über sie hinaus und nimmt dort den Zeiger.
                    child: SizedBox(
                      width: layout.columnWidth + 2 * _quietOverhang(tokens),
                      child: Column(
                        key: const Key('onboarding-footer'),
                        children: <Widget>[
                          Padding(
                            padding: EdgeInsets.symmetric(
                              horizontal:
                                  _quietOverhang(tokens) + HFocusRing.width,
                            ),
                            child: const HHairline(),
                          ),
                          if (StageWaiting.of(context))
                            Padding(
                              padding: EdgeInsets.only(
                                top: tokens.spacing.x3,
                                left: _quietOverhang(tokens) + HFocusRing.width,
                                right:
                                    _quietOverhang(tokens) + HFocusRing.width,
                              ),
                              child: const Align(
                                alignment: AlignmentDirectional.centerStart,
                                child: StageWaitingLine(),
                              ),
                            ),
                          Padding(
                            padding: EdgeInsets.only(
                              top: tokens.spacing.x4,
                              bottom: layout.hasRail
                                  ? tokens.spacing.x6
                                  : tokens.spacing.x4,
                            ),
                            child: footer,
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _content(HTokens tokens) => Column(
    key: const Key('onboarding-column'),
    crossAxisAlignment: CrossAxisAlignment.start,
    children: <Widget>[
      StageInset(child: heading),
      SizedBox(
        width: double.infinity,
        // Eine eigene Fläche: Scrollt die Begrüßung in einem niedrigen
        // Fenster, geht ihr Inhalt über die kleine Faust, nie ihr Text
        // durch sie.
        child: ColoredBox(
          isAntiAlias: false,
          color: tokens.colors.bg0,
          child: child,
        ),
      ),
    ],
  );
}

/// `Enter` on a guided page.
class _PrimaryIntent extends Intent {
  const _PrimaryIntent();
}

/// `Esc` on a guided page.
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

/// How far the surface of a quiet button in the footer reaches past the edge
/// of the column, so that its word stands on that edge.
double _quietOverhang(HTokens tokens) => HButtonSize.md.paddingIn(tokens);

/// The footer of a screen: "Back" or a quiet other way on the left, the
/// primary action on the right.
class StageActions extends StatelessWidget {
  /// Creates the footer.
  const StageActions({
    required this.primary,
    this.onBack,
    this.quiet,
    super.key,
  });

  /// The one primary button.
  final Widget primary;

  /// Back; null on a screen without it.
  final VoidCallback? onBack;

  /// What stands on the left on a screen without "Back".
  final Widget? quiet;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final VoidCallback? back = onBack;
    final Widget? quiet = this.quiet;
    // Links und rechts, und unter sehr großer Schrift untereinander, statt
    // dass ein langes deutsches Wort aus der Spalte läuft.
    return SizedBox(
      width: double.infinity,
      child: Wrap(
        alignment: back == null && quiet == null
            ? WrapAlignment.end
            : WrapAlignment.spaceBetween,
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: tokens.spacing.x3,
        runSpacing: tokens.spacing.x2,
        children: <Widget>[
          if (back != null)
            HButton(
              key: const Key('onboarding-back'),
              variant: HButtonVariant.ghost,
              size: HButtonSize.md,
              onPressed: back,
              child: Text(context.l10n.onboardingBack),
            )
          else
            ?quiet,
          Padding(
            padding: EdgeInsets.symmetric(horizontal: _quietOverhang(tokens)),
            child: primary,
          ),
        ],
      ),
    );
  }
}

/// Room for what stands beside a control with a focus ring outside its
/// edge: such a control keeps [HFocusRing.width] free on every side, and
/// text and surfaces without a ring take the same, so that all edges of a
/// screen meet on one line.
class StageInset extends StatelessWidget {
  /// Creates the room around [child].
  const StageInset({required this.child, super.key});

  /// The text or the surface.
  final Widget child;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.symmetric(horizontal: HFocusRing.width),
    child: child,
  );
}

/// The other way round: moves filled buttons inside an [StageInset]
/// back by the room their focus ring keeps, so that their surface and not
/// that room starts on the edge of the text.
class StageRingOnEdge extends StatelessWidget {
  /// Creates the shift of [child].
  const StageRingOnEdge({required this.child, super.key});

  /// A button, or a row that starts with one.
  final Widget child;

  @override
  Widget build(BuildContext context) => Transform.translate(
    offset: const Offset(-HFocusRing.width, 0),
    child: child,
  );
}

/// The heading of a screen, with an optional sentence under it.
class StageHeading extends StatelessWidget {
  /// Creates the heading.
  const StageHeading({required this.title, this.lead, super.key});

  /// The question or the statement of the screen.
  final String title;

  /// One sentence under it.
  final String? lead;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final String? lead = this.lead;
    return Padding(
      padding: EdgeInsets.only(bottom: tokens.spacing.x6),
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
            ConstrainedBox(
              constraints: BoxConstraints(
                maxWidth: StageLayoutScope.of(context).headingWidth,
              ),
              child: Text(
                lead,
                key: const Key('onboarding-lead'),
                style: tokens.typography.ui13.tinted(tokens.colors.fg1),
              ),
            ),
          ],
        ],
      ),
    );
  }
}
