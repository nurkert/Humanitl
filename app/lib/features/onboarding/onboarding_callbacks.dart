/// What the person can do in the first-run flow (GitHub #190): one
/// callback per choice, handed to the screens with the view.
library;

import 'package:flutter/widgets.dart';

import '../../core/domain/domain.dart';
import 'onboarding_view.dart';

/// Everything the person can do in the flow.
@immutable
final class OnboardingCallbacks {
  /// Creates the callbacks; every one may be null in a test that does not
  /// care.
  const OnboardingCallbacks({
    this.onSetUp,
    this.onSkip,
    this.onBack,
    this.onContinue,
    this.onChooseLevel,
    this.onUseAgent,
    this.onAgentSource,
    this.onContinueInstalling,
    this.onChooseAgents,
    this.onRetry,
    this.onSkipAgent,
    this.onSignInLater,
    this.onSubmitSignIn,
    this.onSignInAgain,
    this.onOpenSignInPage,
    this.onOpenFolder,
    this.onCopyCommand,
    this.onContinueWithout,
    this.onChooseUpdates,
  });

  /// Welcome: "Set up".
  final VoidCallback? onSetUp;

  /// Welcome: skip the flow and keep the strict defaults.
  final VoidCallback? onSkip;

  /// Back to the screen before.
  final VoidCallback? onBack;

  /// The primary action of screens 2 to 4: on to the next screen, on the
  /// agents screen with the installs started.
  final VoidCallback? onContinue;

  /// A card of the isolation screen was chosen.
  final ValueChanged<IsolationLevel>? onChooseLevel;

  /// The box "Use" of an agent changed.
  final void Function(String agent, bool use)? onUseAgent;

  /// The copy of an agent found on this computer was chosen.
  final void Function(String agent, OnboardingAgentSource source)?
  onAgentSource;

  /// "Continue installing" after the app was opened again (GitHub #274) or a
  /// run was cancelled elsewhere (GitHub #325).
  final VoidCallback? onContinueInstalling;

  /// Ready: "Choose an agent" when none was chosen (GitHub #325).
  final VoidCallback? onChooseAgents;

  /// "Try again" on a failed row.
  final ValueChanged<String>? onRetry;

  /// "Skip this agent" on a failed row (GitHub #229).
  final ValueChanged<String>? onSkipAgent;

  /// "Sign in later" on an open sign-in.
  final ValueChanged<String>? onSignInLater;

  /// A pasted code or an API key was submitted for an agent; completes
  /// with true when it was handed over (GitHub #264). The field keeps the
  /// value either way, for a correction after a rejection (GitHub #268).
  final Future<bool> Function(String agent, String value)? onSubmitSignIn;

  /// "Sign in again" or "Try again" on the row of a sign-in run that ended
  /// without a sign-in (GitHub #264), and "Sign in again" on an open
  /// sign-in whose code the agent did not accept (GitHub #268).
  final ValueChanged<String>? onSignInAgain;

  /// The sign-in page of an agent is to be opened in the browser.
  final ValueChanged<String>? onOpenSignInPage;

  /// Ready: "Open a folder".
  final VoidCallback? onOpenFolder;

  /// Ready: the command line was copied.
  final ValueChanged<String>? onCopyCommand;

  /// Isolation: "Continue without setup", the way to the start window when
  /// no level starts here or `finish` was refused (GitHub #234). Sends
  /// nothing; the flow comes back at the next start of the app.
  final VoidCallback? onContinueWithout;

  /// Ready: a value of the question about agent updates was chosen
  /// (GitHub #223).
  final ValueChanged<AgentUpdatesMode>? onChooseUpdates;
}
