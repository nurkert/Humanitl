/// The install command for the programs an install in isolation is missing
/// (`AGENT_021`, GitHub #267), in sight and ready to copy.
///
/// Elsewhere a failed install keeps the fix of its finding behind
/// "Details" (#248): the fix there is a way to look closer, not the step
/// that helps. A finding `AGENT_021` is different. Installing an agent in
/// isolation was refused because programs of this computer are missing, and
/// the command of the background service that installs them (`sudo apt
/// install npm nodejs`, `brew install node`) is the one step before "Try
/// again". So the failed row of the first-run flow and the failure card of
/// the agent setup show it under the cause, with one sentence of what to do
/// and the copy row of [FixControl]. A command is no sentence of the
/// background service and needs no translation.
library;

import 'package:flutter/widgets.dart';

import '../../domain/domain.dart';
import '../fix_control.dart';
import '../ui.dart';
import '../../../l10n/l10n.dart';

/// The code of the finding whose fix installs missing programs of this
/// computer.
const String missingProgramsCode = 'AGENT_021';

/// The command to copy of [finding] when it says that programs of this
/// computer are missing; null for every other finding and for one without
/// a command.
FixActionCopyCommand? missingProgramsFix(Diagnostic? finding) =>
    switch (finding) {
      Diagnostic(
        code: missingProgramsCode,
        fix: final FixActionCopyCommand command,
      ) =>
        command,
      _ => null,
    };

/// One sentence of what to do and the command to copy.
class InstallProgramsFix extends StatelessWidget {
  /// Creates the block for [fix].
  const InstallProgramsFix({
    required this.fix,
    required this.keyPrefix,
    super.key,
  });

  /// The command that installs the missing programs.
  final FixActionCopyCommand fix;

  /// The start of the keys: the sentence is `<keyPrefix>-programs`, the
  /// copy button `<keyPrefix>-programs-copy`.
  final String keyPrefix;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        Text(
          context.l10n.agentInstallProgramsFix,
          key: ValueKey<String>('$keyPrefix-programs'),
          style: tokens.typography.ui12.tinted(tokens.colors.fg1),
        ),
        SizedBox(height: tokens.spacing.x1),
        FixControl(
          fix: fix,
          diagnosticCode: missingProgramsCode,
          wrapText: true,
          copyKey: ValueKey<String>('$keyPrefix-programs-copy'),
        ),
      ],
    );
  }
}
