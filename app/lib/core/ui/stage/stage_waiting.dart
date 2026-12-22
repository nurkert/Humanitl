/// The quiet word that the background service has not answered yet (GitHub
/// #274): the screen stays as it is, and nothing is lost.
library;

import 'package:flutter/widgets.dart';

import '../../../l10n/l10n.dart';
import '../ui.dart';

/// Whether the screens below it wait for the background service.
class StageWaiting extends InheritedWidget {
  /// Says [waiting] to [child].
  const StageWaiting({required this.waiting, required super.child, super.key});

  /// True once an answer took long.
  final bool waiting;

  /// The state above [context]; false without one.
  static bool of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<StageWaiting>()?.waiting ??
      false;

  @override
  bool updateShouldNotify(StageWaiting oldWidget) =>
      oldWidget.waiting != waiting;
}

/// "Waiting for the background service…"
class StageWaitingLine extends StatelessWidget {
  /// Creates the line.
  const StageWaitingLine({super.key});

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Semantics(
      liveRegion: true,
      child: Text(
        context.l10n.onboardingServiceWaiting,
        key: const Key('onboarding-waiting'),
        style: tokens.typography.ui12.tinted(tokens.colors.fg1),
      ),
    );
  }
}
