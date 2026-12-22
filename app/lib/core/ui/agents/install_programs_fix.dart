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
///
/// `AGENT_024` (GitHub #307) is the second one: the Node.js of this computer
/// is too old for the agent. The step that helps is again in the fix, an
/// older release of the agent to install or the page Node.js comes from, and
/// the two versions stand in front of it ([nodeVersions]). `AGENT_006` with
/// the same page says that there is no Node.js at all.
library;

import 'package:flutter/widgets.dart';

import '../../../l10n/l10n.dart';
import '../../domain/domain.dart';
import '../fix_control.dart';
import '../ui.dart';

/// The code of the finding whose fix installs missing programs of this
/// computer.
const String missingProgramsCode = 'AGENT_021';

/// The code of the finding that says that the Node.js of this computer is too
/// old for an agent.
const String nodeTooOldCode = 'AGENT_024';

/// The code of the finding that says that a session finds no Node.js.
const String nodeMissingCode = 'AGENT_006';

/// The step before "Try again" that [finding] carries: the command that
/// installs missing programs of this computer, or the way out of a Node.js
/// that is too old, a command or a page, or missing, a page. Null for every other finding and for
/// one without such a fix.
FixAction? installStepFix(Diagnostic? finding) => switch (finding) {
  Diagnostic(
    code: missingProgramsCode || nodeTooOldCode,
    fix: final FixActionCopyCommand command,
  ) =>
    command,
  Diagnostic(
    code: nodeTooOldCode || nodeMissingCode,
    fix: final FixActionOpenUrl page,
  ) =>
    page,
  _ => null,
};

/// Whether [finding] is about the Node.js of this computer, too old or
/// missing.
bool isNodeFinding(Diagnostic? finding) =>
    finding?.code == nodeTooOldCode || finding?.code == nodeMissingCode;

/// Where Node.js comes from, for a finding without a page of its own; the
/// same address as `DOWNLOAD_URL` in
/// `daemon/crates/sandbox/src/agent/node/mod.rs`.
const String nodeDownloadPage = 'https://nodejs.org/en/download';

/// What stands under the title of [finding] in a row that also shows its
/// step (GitHub #274): the two versions where the finding names them, nothing
/// where title and step say it all. Null when the generic cause of the code
/// belongs there, for every finding that is not about Node.js.
String? nodeCause(Diagnostic finding, AppLocalizations l10n) {
  if (!isNodeFinding(finding) || installStepFix(finding) == null) {
    return null;
  }
  final ({String needed, String found})? versions = nodeVersions(finding);
  return versions == null
      ? ''
      : l10n.agentInstallNodeVersions(versions.needed, versions.found);
}

/// The two versions a finding `AGENT_024` names, the oldest Node.js the agent
/// runs on and the one of this computer; null when its sentence has another
/// form.
///
/// The sentence of the background service is English and waits behind
/// "Details" (#248), but the numbers in it are what the person needs to see,
/// in every language. Only the plain form is read (`needs Node.js 22.19 or
/// newer, and this computer has 20.19.2`), and nothing but digits and dots is
/// taken from it; `daemon/crates/sandbox/src/agent/node/mod.rs` writes it,
/// and its tests hold the words.
({String needed, String found})? nodeVersions(Diagnostic finding) {
  if (finding.code != nodeTooOldCode) {
    return null;
  }
  final RegExpMatch? match = RegExp(
    r'needs Node\.js (\d+(?:\.\d+){0,2}) or newer, '
    r'and this computer has (\d+\.\d+\.\d+) ',
  ).firstMatch(finding.why);
  return match == null ? null : (needed: match[1]!, found: match[2]!);
}

/// One sentence of what to do and the command or link to copy; nothing for a
/// finding without such a step ([installStepFix]).
class InstallProgramsFix extends StatelessWidget {
  /// Creates the block for [finding].
  const InstallProgramsFix({
    required this.finding,
    required this.keyPrefix,
    this.versions = true,
    this.surfaceOnEdge = false,
    super.key,
  });

  /// The finding of the run.
  final Diagnostic finding;

  /// The start of the keys: the sentence is `<keyPrefix>-programs`, the
  /// copy button `<keyPrefix>-programs-copy`, the versions of a Node.js that
  /// is too old `<keyPrefix>-node`.
  final String keyPrefix;

  /// Whether the versions of a Node.js that is too old stand here; false
  /// where [nodeCause] already shows them.
  final bool versions;

  /// Whether the surface of the copy button starts on the edge of the text,
  /// and not the room its focus ring keeps, as in the rows of the first-run
  /// flow (GitHub #274).
  final bool surfaceOnEdge;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final FixAction? fix = installStepFix(finding);
    if (fix == null) {
      return const SizedBox.shrink();
    }
    final ({String needed, String found})? versions = this.versions
        ? nodeVersions(finding)
        : null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        if (versions != null) ...<Widget>[
          Text(
            l10n.agentInstallNodeVersions(versions.needed, versions.found),
            key: ValueKey<String>('$keyPrefix-node'),
            style: tokens.typography.ui12.medium.tinted(tokens.colors.fg1),
          ),
          SizedBox(height: tokens.spacing.x1),
        ],
        Text(
          switch ((finding.code, fix)) {
            (nodeTooOldCode, FixActionCopyCommand()) =>
              l10n.agentInstallNodeOlder,
            (nodeMissingCode, _) => l10n.agentInstallNodeMissing,
            (nodeTooOldCode, _) => l10n.agentInstallNodeNewer,
            _ => l10n.agentInstallProgramsFix,
          },
          key: ValueKey<String>('$keyPrefix-programs'),
          style: tokens.typography.ui12.tinted(tokens.colors.fg1),
        ),
        SizedBox(height: tokens.spacing.x1),
        Transform.translate(
          offset: Offset(surfaceOnEdge ? -HFocusRing.width : 0, 0),
          child: FixControl(
            fix: fix,
            diagnosticCode: finding.code,
            wrapText: true,
            copyKey: ValueKey<String>('$keyPrefix-programs-copy'),
          ),
        ),
      ],
    );
  }
}
