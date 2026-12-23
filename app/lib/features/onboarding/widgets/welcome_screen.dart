/// Screen 1 of the first-run flow (GitHub #190): the promise in one
/// sentence, and what the three questions are about (GitHub #274). "Set up"
/// is the primary action; skipping keeps the strict defaults, so the flow
/// never lowers a default. Mark and name stand in the rail; without a rail
/// they stand above the promise.
library;

import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/details_disclosure.dart';
import '../../../core/ui/service_start.dart';
import '../../../core/ui/stage/stage.dart';
import '../../../core/ui/stage/stage_frame.dart';
import '../../../core/ui/stage/stage_layout.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_step_name.dart';
import '../onboarding_view.dart';

/// The welcome.
class WelcomeScreen extends StatelessWidget {
  /// Creates the screen.
  const WelcomeScreen({
    required this.callbacks,
    this.busy = false,
    this.serviceStart,
    this.waiting = false,
    super.key,
  });

  /// What the person does.
  final OnboardingCallbacks callbacks;

  /// True while "Skip" waits for the background service.
  final bool busy;

  /// The start of the background service that both actions begin with, while
  /// it does not run yet (GitHub #317).
  final ServiceStart? serviceStart;

  /// True while a line above says that the service is awaited; what the click
  /// starts is past then.
  final bool waiting;

  @override
  Widget build(BuildContext context) {
    final VoidCallback? setUp = busy ? null : callbacks.onSetUp;
    final VoidCallback? skip = busy ? null : callbacks.onSkip;
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final StageLayout layout = StageLayoutScope.of(context);
    final ServiceStart? service = serviceStart;
    final Diagnostic? failure = service?.failure;
    return StageFrame(
      onPrimary: setUp,
      // So hoch wie die Faust daneben, damit die Liste erst unter ihr
      // beginnt und sie ganz bleibt.
      heading: ConstrainedBox(
        constraints: BoxConstraints(
          maxWidth: layout.headingWidth,
          minHeight: _besideFist(layout),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Semantics(
              header: true,
              child: Text(
                l10n.onboardingWelcomeLead,
                key: const Key('onboarding-welcome-lead'),
                style: tokens.typography.ui20.semibold.tinted(
                  tokens.colors.fg0,
                ),
              ),
            ),
            SizedBox(height: tokens.spacing.x3),
            for (final (String key, String line) in <(String, String)>[
              ('passes', l10n.onboardingWelcomePasses),
              ('next', l10n.onboardingWelcomeNext),
            ])
              Padding(
                padding: EdgeInsets.only(bottom: tokens.spacing.x1),
                child: Text(
                  line,
                  key: ValueKey<String>('onboarding-welcome-$key'),
                  style: tokens.typography.ui13.tinted(tokens.colors.fg1),
                ),
              ),
            SizedBox(height: tokens.spacing.x5),
          ],
        ),
      ),
      footer: _footer(
        tokens,
        // Gilt für beide Knöpfe darunter und steht da, bevor jemand klickt.
        line: service == null || waiting ? null : l10n.serviceStartExplain,
        // Nach einem gescheiterten Start trägt die Meldung die Details.
        details: failure == null
            ? DetailsDisclosure(
                keyPrefix: 'service-start',
                subject: l10n.setupCheckDaemon,
                lines: const <String>[],
                more: const ServiceStartCommand(),
              )
            : null,
        actions: StageActions(
          quiet: HButton(
            key: const Key('onboarding-skip'),
            variant: HButtonVariant.ghost,
            size: HButtonSize.md,
            onPressed: skip,
            child: Text(l10n.onboardingSkip),
          ),
          primary: HButton(
            key: const Key('onboarding-primary'),
            variant: HButtonVariant.primary,
            size: HButtonSize.md,
            onPressed: setUp,
            child: Text(
              service == null
                  ? l10n.onboardingSetUp
                  : service.running
                  ? l10n.serviceStarting
                  : failure == null
                  ? l10n.onboardingSetUp
                  : l10n.serviceStartAgain,
            ),
          ),
        ),
      ),
      child: StageInset(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            if (failure != null)
              Padding(
                padding: EdgeInsets.only(bottom: tokens.spacing.x4),
                child: ServiceStartFailure(failure: failure),
              ),
            for (final (int number, OnboardingStep step, String about)
                in <(int, OnboardingStep, String)>[
                  (
                    1,
                    OnboardingStep.isolation,
                    l10n.onboardingPreviewIsolation,
                  ),
                  (2, OnboardingStep.agents, l10n.onboardingPreviewAgents),
                  (3, OnboardingStep.install, l10n.onboardingPreviewInstall),
                ]) ...<Widget>[
              const HHairline(),
              _Question(
                number: number,
                name: onboardingStepName(l10n, step),
                about: about,
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// The actions, under the line about both of them.
Widget _footer(
  HTokens tokens, {
  required Widget actions,
  String? line,
  Widget? details,
}) => line == null
    ? actions
    : Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Padding(
            padding: EdgeInsets.symmetric(
              horizontal: HButtonSize.md.paddingIn(tokens) + HFocusRing.width,
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  line,
                  key: const Key('onboarding-service-line'),
                  style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                ),
                ?details,
              ],
            ),
          ),
          SizedBox(height: tokens.spacing.x3),
          actions,
        ],
      );

/// The least height of the heading: down to the foot of the fist beside it.
/// The heading starts below the brand line, 60 px down; a larger type only
/// starts it lower.
double _besideFist(StageLayout layout) => switch (layout.fist) {
  final Rect fist when !layout.hasRail => math.max(0, fist.bottom - 60),
  _ => 0,
};

/// One question to come: its number, its name and what it decides.
class _Question extends StatelessWidget {
  const _Question({
    required this.number,
    required this.name,
    required this.about,
  });

  final int number;
  final String name;
  final String about;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return MergeSemantics(
      child: Padding(
        padding: EdgeInsets.symmetric(vertical: tokens.spacing.x3),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            ConstrainedBox(
              constraints: BoxConstraints(minWidth: tokens.spacing.x6),
              child: Text(
                '$number',
                style: tokens.typography.ui13.tinted(tokens.colors.fg1),
              ),
            ),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    name,
                    style: tokens.typography.ui13.medium.tinted(
                      tokens.colors.fg0,
                    ),
                  ),
                  Text(
                    about,
                    style: tokens.typography.ui13.tinted(tokens.colors.fg1),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
