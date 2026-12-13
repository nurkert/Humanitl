/// Whether a newer version of an agent installed in isolation exists, the
/// action that asks now, and the last automatic update (GitHub #203, #125).
///
/// The daemon decides everything: whether it asked, what the vendor named,
/// whether that is newer (`AgentDepot.version_check`), and how the last
/// automatic update ended (`AgentDepot.auto_update`). The app only words it.
/// "Check for updates" is a person's request (`AgentsOp.checkVersions`), the
/// only way a request leaves while `agents.auto_update` is `off`.
///
/// A failed automatic update is a quiet notice with its cause and "Try
/// again", never a blocking banner: the previous version keeps working.
/// The section Agents, the guided setup and the start window use the same
/// widgets, so no feature imports another.
library;

import 'package:flutter/widgets.dart';

import '../../domain/domain.dart';
import '../../../l10n/l10n.dart';
import '../hover_label.dart';
import '../ui.dart';

/// The state of the vendor's version beside the button that asks now.
/// Nothing without an installed version or for an agent whose vendor names
/// none the background service can read.
class AgentUpdateFact extends StatelessWidget {
  /// Creates the row.
  const AgentUpdateFact({
    required this.entry,
    required this.busy,
    required this.onCheck,
    super.key,
  });

  /// The agent as `Agents` answered.
  final AgentDepot entry;

  /// Whether an operation is on its way; the button waits.
  final bool busy;

  /// Asks the vendors now; null hides the button.
  final VoidCallback? onCheck;

  /// Whether the row has anything to show for [entry].
  static bool shows(AgentDepot entry) =>
      entry.installed && (entry.versionCheck?.available ?? false);

  @override
  Widget build(BuildContext context) {
    final AgentVersionCheck? check = entry.versionCheck;
    if (check == null || !shows(entry)) {
      return const SizedBox.shrink();
    }
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String agent = entry.agent;
    final TextStyle note = tokens.typography.ui12.tinted(tokens.colors.fg2);
    // Nach einer gescheiterten Prüfung steht nur der Grund darunter.
    final String said = check.checkedAt.isEmpty
        ? l10n.agentUpdateNever
        : check.latest.isNotEmpty
        ? l10n.agentUpdateCurrent
        : '';
    final Widget? state = check.newer
        ? HBadge(
            key: ValueKey<String>('agent-update-newer-$agent'),
            text: l10n.agentUpdateNewer(check.latest),
            color: tokens.colors.accent,
          )
        : said.isEmpty
        ? null
        : Text(
            said,
            key: ValueKey<String>('agent-update-state-$agent'),
            style: tokens.typography.ui13.tinted(tokens.colors.fg1),
          );
    final VoidCallback? onCheck = this.onCheck;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Wrap(
          spacing: tokens.spacing.x2,
          runSpacing: tokens.spacing.x1,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: <Widget>[
            ?state,
            if (onCheck != null)
              HoverLabel(
                label: l10n.agentUpdateCheckHint,
                child: HButton(
                  key: ValueKey<String>('agent-update-check-$agent'),
                  variant: HButtonVariant.ghost,
                  onPressed: busy ? null : onCheck,
                  child: Text(
                    l10n.agentUpdateCheck,
                    style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                  ),
                ),
              ),
          ],
        ),
        for (final Diagnostic found in check.diagnostics)
          Text(
            l10n.agentUpdateCheckFailed(
              DiagnosticL10n.resolve(found, l10n).cause,
            ),
            key: ValueKey<String>('agent-update-failed-$agent'),
            style: note,
          ),
      ],
    );
  }
}

/// The last automatic update of [entry]: one quiet line when it went
/// through, a quiet notice with its cause and "Try again" when it failed.
/// Nothing without one.
class AgentAutoUpdateNotice extends StatelessWidget {
  /// Creates the notice.
  const AgentAutoUpdateNotice({
    required this.entry,
    this.busy = false,
    this.onRetry,
    super.key,
  });

  /// The agent as `Agents` answered.
  final AgentDepot entry;

  /// Whether an operation is on its way; the button waits.
  final bool busy;

  /// Starts the same update by hand; null hides the button (the daemon
  /// would not take a run now).
  final ValueChanged<String>? onRetry;

  @override
  Widget build(BuildContext context) {
    final AgentAutoUpdate? last = entry.autoUpdate;
    if (last == null) {
      return const SizedBox.shrink();
    }
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String agent = entry.agent;
    if (last.done) {
      return Text(
        l10n.agentAutoUpdateDone(
          entry.displayName,
          last.version,
          last.previous,
        ),
        key: ValueKey<String>('agent-auto-update-$agent'),
        style: tokens.typography.ui12.tinted(tokens.colors.fg1),
      );
    }
    final ValueChanged<String>? onRetry = this.onRetry;
    return Column(
      key: ValueKey<String>('agent-auto-update-$agent'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Text(
          l10n.agentAutoUpdateFailed(
            entry.displayName,
            last.version,
            last.previous,
          ),
          style: tokens.typography.ui12.tinted(tokens.colors.fg0),
        ),
        for (final Diagnostic found in last.diagnostics)
          Padding(
            padding: EdgeInsets.only(top: tokens.spacing.x1),
            child: Text(
              DiagnosticL10n.resolve(found, l10n).cause,
              key: ValueKey<String>('agent-auto-update-cause-$agent'),
              style: tokens.typography.ui12.tinted(tokens.colors.fg2),
            ),
          ),
        if (onRetry != null)
          Padding(
            padding: EdgeInsets.only(top: tokens.spacing.x1),
            child: HButton(
              key: ValueKey<String>('agent-auto-update-retry-$agent'),
              variant: HButtonVariant.ghost,
              onPressed: busy ? null : () => onRetry(last.version),
              child: Text(
                l10n.agentAutoUpdateRetry,
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ),
          ),
      ],
    );
  }
}
