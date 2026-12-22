/// The progress line of a running install or update in the interface
/// language (GitHub #247).
///
/// The background service names the step of a run as a key with values
/// (`AgentMaintenance.step`) next to its English line
/// (`AgentMaintenance.progress`), which the terminal prints. A key this
/// build knows is rendered from ARB with its values; any other key, a step
/// without the values its sentence needs, and a run without a step show the
/// English line, as before. The first-run flow (screen 4) and the agent run
/// panel of Settings both read it here.
library;

import 'package:flutter/widgets.dart';

import '../../../l10n/l10n.dart';
import '../../domain/domain.dart';
import '../ui.dart';

/// The sentence of [step] in the language of [l10n]; null when this build
/// does not know its key or a value its sentence needs is missing.
String? agentRunStepText(AppLocalizations l10n, AgentRunStep step) {
  final String? agent = step.values['agent'];
  final String? version = step.values['version'];
  return switch (step.key) {
    'run_installer' when agent != null => l10n.agentRunStepRunInstaller(agent),
    'check_files' when agent != null => l10n.agentRunStepCheckFiles(agent),
    'store_version' when agent != null && version != null =>
      l10n.agentRunStepStoreVersion(agent, version),
    _ => null,
  };
}

/// The progress line of a running run: [step] in the interface language
/// when this build knows it, otherwise the background service's [english]
/// line in a fixed-width face, since it may be a program's output. Nothing
/// when both are empty.
class AgentRunProgressLine extends StatelessWidget {
  /// Creates the line.
  const AgentRunProgressLine({
    required this.step,
    required this.english,
    this.textKey,
    super.key,
  });

  /// The step the background service names; null when it names none.
  final AgentRunStep? step;

  /// The background service's English line (`AgentMaintenance.progress`).
  final String english;

  /// The key of the text, for tests.
  final Key? textKey;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AgentRunStep? step = this.step;
    final String? localized = step == null
        ? null
        : agentRunStepText(context.l10n, step);
    final String line = localized ?? english;
    if (line.isEmpty) {
      return const SizedBox.shrink();
    }
    return Text(
      line,
      key: textKey,
      style:
          (localized != null
                  ? tokens.typography.ui12
                  : tokens.typography.mono11)
              .tinted(tokens.colors.fg1),
    );
  }
}
