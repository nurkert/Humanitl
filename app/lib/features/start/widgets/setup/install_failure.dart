/// The one card of a failed install or sign-in in the guided agent setup
/// (#189).
///
/// What failed, the title and cause of the finding in the language of the
/// interface (#248, as the first-run flow since #238), and that nothing was
/// taken over; then the quiet "Details" of [DetailsDisclosure] with the
/// background service's own sentence, which carries exit status and last
/// output, and code, documentation and a fix of the daemon; and "Try again"
/// as the one action. A fix that only repeats the action that just failed
/// (`humanitl agents install opencode` after a failed install) is not
/// offered: it would lead back into the same failure. The command that
/// installs missing programs of this computer (`AGENT_021`) stands before
/// "Details", under the cause (GitHub #267).
library;

import 'package:flutter/widgets.dart';

import '../../../../core/domain/domain.dart';
import '../../../../core/ui/agents/agent_inset.dart';
import '../../../../core/ui/agents/install_programs_fix.dart';
import '../../../../core/ui/details_disclosure.dart';
import '../../../../core/ui/diagnostic_reason_text.dart';
import '../../../../core/ui/fix_control.dart';
import '../../../../core/ui/ui.dart';
import '../../../../l10n/l10n.dart';

/// The command line that does what the run [task] of [agent] did.
String failedRunCommand(String task, String agent) => switch (task) {
  AgentRunTask.login => 'humanitl agents login $agent',
  AgentRunTask.update => 'humanitl agents update $agent',
  _ => 'humanitl agents install $agent',
};

/// Whether [fix] only repeats [command].
bool repeatsCommand(FixAction? fix, String command) => switch (fix) {
  FixActionCopyCommand(command: final String copy) =>
    copy.trim() == command.trim(),
  _ => false,
};

/// The card of the failed run [run] of [agent].
class InstallFailure extends StatefulWidget {
  /// Creates the card.
  const InstallFailure({
    required this.agent,
    required this.agentName,
    required this.run,
    required this.onRetry,
    super.key,
  });

  /// The adapter id.
  final String agent;

  /// The name of the agent to show.
  final String agentName;

  /// The failed run.
  final AgentMaintenance run;

  /// Runs the same action again; null while a request is under way.
  final VoidCallback? onRetry;

  @override
  State<InstallFailure> createState() => _InstallFailureState();
}

class _InstallFailureState extends State<InstallFailure> {
  /// "Try again" takes the focus when the card appears, so Enter retries.
  final FocusNode _retry = FocusNode(debugLabel: 'agent-setup-retry');

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _retry.requestFocus();
      }
    });
  }

  @override
  void dispose() {
    _retry.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final AgentMaintenance run = widget.run;
    final Diagnostic? finding = run.diagnostics.isEmpty
        ? null
        : run.diagnostics.first;
    // Vorn steht der Befund in der Sprache der Oberfläche; der Satz des
    // Hintergrunddienstes nennt zwar Exit-Status und letzte Ausgabe, ist
    // aber Englisch und steht deshalb erst hinter „Details" (#248).
    final DiagnosticReasonText? text = finding == null
        ? null
        : DiagnosticReasonText.of(finding, l10n);
    final String? sentence = text?.sentence;
    final String failed = failedRunCommand(run.task, widget.agent);
    final FixAction? fix = finding?.fix;
    // Der Befehl für fehlende Programme steht vor „Details" (GitHub #267),
    // der Ausweg aus einem zu alten Node.js auch (GitHub #307), und dort
    // nicht ein zweites Mal.
    final FixAction? programs = installStepFix(finding);
    final bool offerFix =
        fix != null && programs == null && !repeatsCommand(fix, failed);
    return AgentInset(
      key: const Key('agent-setup-failure'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Padding(
                padding: const EdgeInsets.only(top: 2),
                child: HGlyphIcon(
                  HGlyph.triangleAlert,
                  size: 14,
                  color: tokens.stateText.error,
                ),
              ),
              SizedBox(width: tokens.spacing.x2),
              Expanded(
                // Der Titel wird angesagt, sobald die Karte erscheint.
                child: Semantics(
                  liveRegion: true,
                  header: true,
                  child: Text(
                    run.task == AgentRunTask.login
                        ? l10n.agentSetupFailedLogin(widget.agentName)
                        : l10n.agentSetupFailedInstall(widget.agentName),
                    key: const Key('agent-setup-failure-title'),
                    style: tokens.typography.ui13.medium.tinted(
                      tokens.colors.fg0,
                    ),
                  ),
                ),
              ),
            ],
          ),
          if (text != null) ...<Widget>[
            SizedBox(height: tokens.spacing.x2),
            Text(
              text.title,
              key: const Key('agent-setup-failure-reason'),
              style: tokens.typography.ui12.medium.tinted(tokens.colors.fg1),
            ),
            if (text.cause.isNotEmpty) ...<Widget>[
              SizedBox(height: tokens.spacing.x1),
              Text(
                text.cause,
                key: const Key('agent-setup-failure-cause'),
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ],
          ],
          if (finding != null && programs != null) ...<Widget>[
            SizedBox(height: tokens.spacing.x2),
            InstallProgramsFix(
              finding: finding,
              keyPrefix: 'agent-setup-failure',
            ),
          ],
          SizedBox(height: tokens.spacing.x2),
          Text(
            l10n.settingsAgentsFailed,
            key: const Key('agent-setup-failure-kept'),
            style: tokens.typography.ui12.tinted(tokens.colors.fg2),
          ),
          if (finding != null) ...<Widget>[
            SizedBox(height: tokens.spacing.x1),
            // Ein „Details" für alles, was nicht übersetzt ist: der Satz
            // des Dienstes, Code, Dokumentation und Fix.
            DetailsDisclosure(
              keyPrefix: 'agent-setup-failure',
              lines: <String>[?sentence],
              more: _Details(finding: finding, fix: offerFix ? fix : null),
            ),
          ],
          AgentInsetActions(
            children: <Widget>[
              HButton(
                key: const Key('agent-setup-retry'),
                variant: HButtonVariant.primary,
                focusNode: _retry,
                onPressed: widget.onRetry,
                child: Text(l10n.agentSetupRetry),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// Code, documentation and a fix that does not repeat the run; the title
/// stands in the card already.
class _Details extends StatelessWidget {
  const _Details({required this.finding, required this.fix});

  final Diagnostic finding;
  final FixAction? fix;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final String? docs = finding.docsUrl;
    return Column(
      key: const Key('agent-setup-failure-detail'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Text(
          finding.code,
          style: tokens.typography.mono11.tinted(tokens.colors.fg2),
        ),
        if (docs != null && docs.isNotEmpty) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          Text(docs, style: tokens.typography.mono11.tinted(tokens.colors.fg2)),
        ],
        if (fix != null) ...<Widget>[
          SizedBox(height: tokens.spacing.x2),
          FixControl(
            fix: fix,
            copyKey: ValueKey<String>(
              'agent-setup-failure-fix-${finding.code}',
            ),
            diagnosticCode: finding.code,
          ),
        ],
      ],
    );
  }
}
