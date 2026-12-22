/// How far an agent got, as a word and as a mark (GitHub #190): the same on
/// the row that installs it and in the checklist at the end (GitHub #274).
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/agents/install_programs_fix.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_view.dart';

/// The word for [progress], or that the person skipped the agent. A failure
/// names its step: an agent already [installed] failed at the sign-in, or it
/// cannot start with the Node.js of this computer, which [failure] says.
String agentStateWord(
  AppLocalizations l10n,
  OnboardingAgentProgress progress, {
  bool skipped = false,
  bool installed = false,
  bool interrupted = false,
  Diagnostic? failure,
}) => skipped
    ? l10n.onboardingRowSkipped
    : switch (progress) {
        OnboardingAgentProgress.waiting => l10n.onboardingRowWaiting,
        OnboardingAgentProgress.installing => l10n.onboardingRowInstalling,
        OnboardingAgentProgress.installed => l10n.onboardingRowInstalled,
        OnboardingAgentProgress.signingIn => l10n.onboardingRowSigningIn,
        OnboardingAgentProgress.ready => l10n.onboardingRowReady,
        OnboardingAgentProgress.signInLater => l10n.onboardingRowSignInLater,
        OnboardingAgentProgress.failed when interrupted =>
          l10n.onboardingRowInterrupted,
        OnboardingAgentProgress.failed
            when installed && isNodeFinding(failure) =>
          l10n.onboardingRowCannotStart,
        OnboardingAgentProgress.failed when installed =>
          l10n.onboardingRowSignInFailed,
        OnboardingAgentProgress.failed => l10n.onboardingRowInstallFailed,
        OnboardingAgentProgress.checking => l10n.onboardingRowChecking,
        OnboardingAgentProgress.signInEnded => l10n.onboardingRowSignInEnded,
      };

/// The small mark in front of a row.
class AgentStateMark extends StatelessWidget {
  /// Creates the mark for [progress].
  const AgentStateMark({
    required this.progress,
    this.skipped = false,
    super.key,
  });

  /// How far the agent got.
  final OnboardingAgentProgress progress;

  /// A skipped row shows the ring of a row that waits, never the warning
  /// of its failure: the person chose to leave it.
  final bool skipped;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    if (skipped) {
      return StateDot(filled: false, color: tokens.colors.lineStrong);
    }
    return switch (progress) {
      OnboardingAgentProgress.ready => HGlyphIcon(
        HGlyph.check,
        size: tokens.sizes.tick,
        color: tokens.stateText.allowed,
      ),
      OnboardingAgentProgress.failed ||
      OnboardingAgentProgress.signInEnded => HGlyphIcon(
        HGlyph.triangleAlert,
        size: tokens.sizes.tick,
        color: tokens.stateText.error,
      ),
      OnboardingAgentProgress.waiting || OnboardingAgentProgress.signInLater =>
        StateDot(filled: false, color: tokens.colors.lineStrong),
      _ => StateDot(filled: true, color: tokens.colors.fg1),
    };
  }
}

/// A slot of [HSizeTokens.tick] with a small round dot, filled or as a ring.
class StateDot extends StatelessWidget {
  /// Creates the dot.
  const StateDot({required this.filled, required this.color, super.key});

  /// Filled, or only a ring.
  final bool filled;

  /// Its colour.
  final Color color;

  @override
  Widget build(BuildContext context) => SizedBox.square(
    dimension: HTheme.of(context).sizes.tick,
    child: Center(
      child: SizedBox.square(
        dimension: HTheme.of(context).sizes.tick - 6,
        child: DecoratedBox(
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: filled ? color : null,
            border: filled ? null : Border.all(color: color, width: 1.5),
          ),
        ),
      ),
    ),
  );
}
