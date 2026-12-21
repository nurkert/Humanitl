/// The rejection of a pasted sign-in code in the interface language
/// (GitHub #268).
///
/// The background service names how an agent rejected a code
/// (`AgentMaintenance.sign_in_rejection`) as a reason and the next step,
/// never with the agent's line and never with the code. This renders both as
/// two short sentences from ARB: why, then what to do. A reason this build
/// does not know says that the agent did not take the code. The first-run
/// flow (screen 4) and the agent run panel of Settings both read it here.
library;

import 'package:flutter/widgets.dart';

import '../../domain/domain.dart';
import '../ui.dart';
import '../../../l10n/l10n.dart';

/// The two sentences of [rejection] in the language of [l10n]; [agent] is
/// the name to show.
String agentSignInRejectionText(
  AppLocalizations l10n,
  AgentSignInRejection rejection,
  String agent,
) {
  final String why = switch (rejection.reason) {
    AgentRejectionReason.incomplete => l10n.agentSignInRejectedIncomplete,
    AgentRejectionReason.notAccepted => l10n.agentSignInRejectedNotAccepted,
    AgentRejectionReason.unknown => l10n.agentSignInRejectedUnknown(agent),
  };
  final String next = switch (rejection.next) {
    AgentRejectionNext.pasteAgain => l10n.agentSignInRejectedPasteAgain,
    AgentRejectionNext.newSignIn => l10n.agentSignInRejectedNewSignIn,
  };
  return '$why $next';
}

/// The line that says how the agent rejected a code, in the colour of an
/// error.
class AgentSignInRejectionLine extends StatelessWidget {
  /// Creates the line.
  const AgentSignInRejectionLine({
    required this.rejection,
    required this.agent,
    this.textKey,
    super.key,
  });

  /// How the agent rejected the code.
  final AgentSignInRejection rejection;

  /// The name of the agent to show.
  final String agent;

  /// The key of the text, for tests.
  final Key? textKey;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Text(
      agentSignInRejectionText(context.l10n, rejection, agent),
      key: textKey,
      style: tokens.typography.ui12.tinted(tokens.stateText.error),
    );
  }
}
