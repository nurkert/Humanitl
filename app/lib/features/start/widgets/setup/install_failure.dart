/// The one card of a failed install or sign-in in the guided agent setup
/// (#189).
///
/// What failed, the cause as the background service names it (its own
/// sentence, which carries exit status and last output), and that
/// nothing was taken over; then "Try again" as the one primary action and
/// "Show details" for code, documentation and a fix of the daemon. A fix
/// that only repeats the action that just failed (`humanitl agents install
/// opencode` after a failed install) is not offered: it would lead back
/// into the same failure.
library;

import 'package:flutter/widgets.dart';

import '../../../../core/domain/domain.dart';
import '../../../../core/ui/agents/agent_inset.dart';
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
  bool _details = false;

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
    final DiagnosticText? text = finding == null
        ? null
        : DiagnosticL10n.resolve(finding, l10n);
    final String failed = failedRunCommand(run.task, widget.agent);
    final FixAction? fix = finding?.fix;
    final bool offerFix = fix != null && !repeatsCommand(fix, failed);
    final String? docs = finding?.docsUrl;
    // Der Grund steht, wie der Hintergrunddienst ihn sagt: Nur sein Satz
    // nennt Exit-Status und letzte Ausgabe des Laufs; der übersetzte
    // allgemeine Satz wiederholte bloß, dass nichts übernommen wurde.
    final String cause = finding == null
        ? ''
        : (finding.why.isNotEmpty ? finding.why : text!.why);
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
          if (cause.isNotEmpty) ...<Widget>[
            SizedBox(height: tokens.spacing.x2),
            Text(
              cause,
              key: const Key('agent-setup-failure-cause'),
              style: tokens.typography.ui12.tinted(tokens.colors.fg1),
            ),
          ],
          SizedBox(height: tokens.spacing.x2),
          Text(
            l10n.settingsAgentsFailed,
            key: const Key('agent-setup-failure-kept'),
            style: tokens.typography.ui12.tinted(tokens.colors.fg2),
          ),
          if (_details && finding != null) ...<Widget>[
            SizedBox(height: tokens.spacing.x3),
            const HHairline(),
            SizedBox(height: tokens.spacing.x3),
            _Details(
              finding: finding,
              title: text!.title,
              docs: docs,
              fix: offerFix ? fix : null,
            ),
          ],
          AgentInsetActions(
            children: <Widget>[
              if (finding != null)
                HButton(
                  key: const Key('agent-setup-failure-details'),
                  variant: HButtonVariant.ghost,
                  onPressed: () => setState(() => _details = !_details),
                  child: Text(
                    _details
                        ? l10n.agentSetupHideDetails
                        : l10n.agentSetupShowDetails,
                  ),
                ),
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

/// Code, title, documentation and a fix that does not repeat the run.
class _Details extends StatelessWidget {
  const _Details({
    required this.finding,
    required this.title,
    required this.docs,
    required this.fix,
  });

  final Diagnostic finding;
  final String title;
  final String? docs;
  final FixAction? fix;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final String? docs = this.docs;
    return Column(
      key: const Key('agent-setup-failure-detail'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Row(
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: <Widget>[
            Text(
              finding.code,
              style: tokens.typography.mono11.tinted(tokens.colors.fg2),
            ),
            SizedBox(width: tokens.spacing.x2),
            Expanded(
              child: Text(
                title,
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ),
          ],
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
