/// The last maintenance run of an agent at its card (HUM-521 points 4 and 5).
///
/// While a run goes on: what runs, and the way to its terminal, which is the
/// terminal of the session like for any session. During a login: the URLs
/// the agent printed, with "Open in browser" only where the daemon marks one
/// openable (a login host of the adapter), and the field for the callback
/// URL only where the daemon says the adapter needs it; once the agent
/// rejected a pasted code, the reason and the next step (GitHub #268). After a
/// configuration run: the changed files and Accept or Discard. After the
/// end: one line, or the findings of a failed run.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../domain/domain.dart';
import '../../ipc/client_diagnostics.dart';
import '../ui.dart';
import '../../../l10n/l10n.dart';
import 'login_url_opener.dart';
import 'agent_config_files.dart';
import 'agent_inset.dart';
import 'agent_run_step.dart';
import 'agent_sign_in_rejection.dart';

/// The run [run] of [entry].
class AgentRunPanel extends ConsumerStatefulWidget {
  /// Creates the panel.
  const AgentRunPanel({
    required this.entry,
    required this.run,
    required this.busy,
    required this.onSend,
    this.onOpenSession,
    super.key,
  });

  /// The agent.
  final AgentDepot entry;

  /// Its last run.
  final AgentMaintenance run;

  /// A request is under way.
  final bool busy;

  /// Sends an operation of the run (Accept, Discard, the callback); the
  /// card shows a refusal.
  final Future<bool> Function(AgentsOp op) onSend;

  /// Shows the terminal of the running session; null without a shell.
  final VoidCallback? onOpenSession;

  @override
  ConsumerState<AgentRunPanel> createState() => _AgentRunPanelState();
}

class _AgentRunPanelState extends ConsumerState<AgentRunPanel> {
  final TextEditingController _callback = TextEditingController();
  bool _delivered = false;
  bool _openFailed = false;

  @override
  void initState() {
    super.initState();
    _callback.addListener(_typed);
  }

  @override
  void dispose() {
    _callback
      ..removeListener(_typed)
      ..dispose();
    super.dispose();
  }

  /// A new text: the line about the last delivery no longer speaks for it,
  /// and Send follows whether there is something to send.
  void _typed() => setState(() {
    if (_callback.text.isNotEmpty) {
      _delivered = false;
    }
  });

  Future<void> _open(String url) async {
    setState(() => _openFailed = false);
    final bool opened = await ref.read(loginUrlOpenerProvider)(url);
    if (mounted) {
      setState(() => _openFailed = !opened);
    }
  }

  Future<void> _deliver() async {
    final String url = _callback.text.trim();
    if (url.isEmpty) {
      return;
    }
    final bool taken = await widget.onSend(
      AgentsOp.deliverCallback(widget.entry.agent, url),
    );
    if (mounted) {
      setState(() => _delivered = taken);
      if (taken) {
        _callback.clear();
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final AgentMaintenance run = widget.run;
    final String agent = widget.entry.agent;
    return switch (run.state) {
      AgentRunState.running => AgentInset(
        key: ValueKey<String>('agent-run-$agent'),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            _RunningLine(
              agent: agent,
              text: switch (run.task) {
                AgentRunTask.install => l10n.settingsAgentsRunInstall,
                AgentRunTask.update => l10n.settingsAgentsRunUpdate,
                AgentRunTask.login => l10n.settingsAgentsRunLogin,
                _ => l10n.settingsAgentsRunConfig,
              },
              onOpenSession: widget.onOpenSession,
            ),
            // GitHub #247: the step of a running install or update in the
            // interface language, the background service's English line for
            // a step this build does not know.
            if ((run.task == AgentRunTask.install ||
                    run.task == AgentRunTask.update) &&
                (run.step != null || run.progress.isNotEmpty))
              Padding(
                padding: EdgeInsets.only(
                  left: 14 + tokens.spacing.x2,
                  top: tokens.spacing.x1,
                ),
                child: AgentRunProgressLine(
                  step: run.step,
                  english: run.progress,
                  textKey: ValueKey<String>('agent-run-progress-$agent'),
                ),
              ),
            if (run.loginUrls.isNotEmpty) ..._urls(tokens, l10n, run),
            if (run.callbackPaste) ..._callbackField(tokens, l10n),
            // GitHub #268: the agent rejected a pasted code; reason and next
            // step, never its line. The line stays until the run ends or a
            // later rejection replaces it: The code goes into the terminal
            // of the session, not through this panel, so the panel sees no
            // hand-over after which the rejection would belong to an older
            // code. The first-run flow hands the code over itself and
            // compares the run's count instead.
            if (run.task == AgentRunTask.login)
              if (run.signInRejection case final AgentSignInRejection rejected)
                Padding(
                  padding: EdgeInsets.only(top: tokens.spacing.x3),
                  child: AgentSignInRejectionLine(
                    rejection: rejected,
                    agent: widget.entry.displayName,
                    textKey: ValueKey<String>('agent-run-rejected-$agent'),
                  ),
                ),
          ],
        ),
      ),
      AgentRunState.confirm => AgentInset(
        key: ValueKey<String>('agent-run-$agent'),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            AgentInsetTitle(l10n.settingsAgentsConfigChanged),
            SizedBox(height: tokens.spacing.x3),
            AgentConfigFiles(
              agent: agent,
              files: run.configChanges,
              omitted: run.configChangesOmitted,
              earlierDaemon: run.configOfEarlierDaemon,
            ),
            if (run.configDir.isNotEmpty) ...<Widget>[
              SizedBox(height: tokens.spacing.x2),
              Text(
                l10n.agentConfigWaitingIn(run.configDir),
                key: ValueKey<String>('agent-config-dir-$agent'),
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ],
            // An earlier daemon gives the list no identifier a consent could
            // name; a list that lacks keys the daemon refuses. The button
            // does not promise more.
            if (!run.configAcceptable) ...<Widget>[
              SizedBox(height: tokens.spacing.x2),
              Text(
                run.configOfEarlierDaemon
                    ? l10n.agentConfigEarlierDecide(
                        ClientDiagnostics.daemonRestartCommand,
                      )
                    : l10n.agentConfigNotAcceptable,
                key: ValueKey<String>('agent-config-not-acceptable-$agent'),
                style: tokens.typography.ui12.tinted(tokens.colors.fg0),
              ),
            ],
            AgentInsetActions(
              children: <Widget>[
                HButton(
                  key: ValueKey<String>('agent-config-discard-$agent'),
                  variant: HButtonVariant.secondary,
                  onPressed: widget.busy
                      ? null
                      : () => unawaited(
                          widget.onSend(AgentsOp.configDiscard(agent)),
                        ),
                  child: Text(l10n.settingsAgentsDiscard),
                ),
                HButton(
                  key: ValueKey<String>('agent-config-accept-$agent'),
                  variant: HButtonVariant.primary,
                  onPressed: widget.busy || !run.configAcceptable
                      ? null
                      : () => unawaited(
                          widget.onSend(
                            AgentsOp.configAccept(agent, run.configProposal),
                          ),
                        ),
                  child: Text(l10n.settingsAgentsAccept),
                ),
              ],
            ),
          ],
        ),
      ),
      AgentRunState.failed => Column(
        key: ValueKey<String>('agent-run-$agent'),
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Text(
            l10n.settingsAgentsFailed,
            style: tokens.typography.ui12.tinted(tokens.stateText.error),
          ),
          for (final Diagnostic found in run.diagnostics) ...<Widget>[
            SizedBox(height: tokens.spacing.x2),
            AgentFinding(diagnostic: found),
          ],
        ],
      ),
      _ => Row(
        key: ValueKey<String>('agent-run-$agent'),
        children: <Widget>[
          if (run.state == AgentRunState.discarded ||
              run.state == AgentRunState.cancelled)
            HGlyphIcon(HGlyph.close, size: 12, color: tokens.colors.fg1)
          else
            HGlyphIcon(HGlyph.check, size: 12, color: tokens.stateText.allowed),
          SizedBox(width: tokens.spacing.x1),
          Flexible(
            child: Text(
              _doneLine(l10n, run),
              style: tokens.typography.ui12.tinted(tokens.colors.fg1),
            ),
          ),
        ],
      ),
    };
  }

  List<Widget> _urls(
    HTokens tokens,
    AppLocalizations l10n,
    AgentMaintenance run,
  ) => <Widget>[
    SizedBox(height: tokens.spacing.x3),
    Text(
      l10n.settingsAgentsLoginUrls,
      style: tokens.typography.ui12.tinted(tokens.colors.fg2),
    ),
    for (int i = 0; i < run.loginUrls.length; i++) ...<Widget>[
      SizedBox(height: tokens.spacing.x2),
      _UrlRow(
        key: ValueKey<String>('agent-url-${widget.entry.agent}-$i'),
        url: run.loginUrls[i],
        index: i,
        agent: widget.entry.agent,
        onOpen: (String url) => unawaited(_open(url)),
      ),
    ],
    if (_openFailed) ...<Widget>[
      SizedBox(height: tokens.spacing.x1),
      Text(
        l10n.settingsAgentsOpenFailed,
        style: tokens.typography.ui12.tinted(tokens.stateText.error),
      ),
    ],
  ];

  List<Widget> _callbackField(HTokens tokens, AppLocalizations l10n) {
    final String agent = widget.entry.agent;
    return <Widget>[
      SizedBox(height: tokens.spacing.x3),
      Text(
        l10n.settingsAgentsCallback,
        style: tokens.typography.ui12.medium.tinted(tokens.colors.fg0),
      ),
      Text(
        l10n.settingsAgentsCallbackHelp,
        style: tokens.typography.ui12.tinted(tokens.colors.fg1),
      ),
      SizedBox(height: tokens.spacing.x2),
      Row(
        children: <Widget>[
          Expanded(
            child: HTextField(
              key: ValueKey<String>('agent-callback-input-$agent'),
              controller: _callback,
              semanticsLabel: l10n.settingsAgentsCallback,
              hint: l10n.settingsAgentsCallbackHint,
              onSubmitted: (String _) => unawaited(_deliver()),
            ),
          ),
          SizedBox(width: tokens.spacing.x2),
          HButton(
            key: ValueKey<String>('agent-callback-send-$agent'),
            onPressed: widget.busy || _callback.text.trim().isEmpty
                ? null
                : () => unawaited(_deliver()),
            child: Text(l10n.settingsAgentsCallbackSend),
          ),
        ],
      ),
      if (_delivered) ...<Widget>[
        SizedBox(height: tokens.spacing.x1),
        Text(
          l10n.settingsAgentsCallbackSent,
          key: ValueKey<String>('agent-callback-sent-$agent'),
          style: tokens.typography.ui12.tinted(tokens.stateText.allowed),
        ),
      ],
    ];
  }

  static String _doneLine(AppLocalizations l10n, AgentMaintenance run) =>
      switch (run.task) {
        _ when run.state == AgentRunState.discarded =>
          l10n.settingsAgentsDoneDiscard,
        // GitHub #236: a person cancelled the run; nothing was taken over.
        _ when run.state == AgentRunState.cancelled =>
          l10n.settingsAgentsCancelled,
        AgentRunTask.login => l10n.settingsAgentsDoneLogin,
        AgentRunTask.config => l10n.settingsAgentsDoneConfig,
        AgentRunTask.install => l10n.settingsAgentsDoneInstall(run.version),
        _ when run.previous.isEmpty || run.previous == run.version =>
          l10n.settingsAgentsDoneCurrent(run.version),
        _ => l10n.settingsAgentsDoneUpdate(run.previous, run.version),
      };
}

/// What runs, and the way to its terminal.
class _RunningLine extends StatelessWidget {
  const _RunningLine({
    required this.agent,
    required this.text,
    required this.onOpenSession,
  });

  final String agent;
  final String text;
  final VoidCallback? onOpenSession;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final VoidCallback? open = onOpenSession;
    return Row(
      children: <Widget>[
        HGlyphIcon(HGlyph.hourglass, size: 14, color: tokens.colors.fg1),
        SizedBox(width: tokens.spacing.x2),
        Expanded(
          child: Text(
            text,
            key: ValueKey<String>('agent-run-state-$agent'),
            style: tokens.typography.ui13.medium.tinted(tokens.colors.fg0),
          ),
        ),
        if (open != null) ...<Widget>[
          SizedBox(width: tokens.spacing.x2),
          HButton(
            key: ValueKey<String>('agent-open-terminal-$agent'),
            onPressed: open,
            child: Text(context.l10n.settingsAgentsOpenTerminal),
          ),
        ],
      ],
    );
  }
}

/// One URL of a login: the URL itself, always; "Open in browser" only when
/// the daemon marks it openable. A URL of another host has no button, and
/// a click on its text opens nothing.
class _UrlRow extends StatelessWidget {
  const _UrlRow({
    required this.url,
    required this.index,
    required this.agent,
    required this.onOpen,
    super.key,
  });

  final AgentLoginUrl url;
  final int index;
  final String agent;
  final ValueChanged<String> onOpen;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              HMiddleEllipsis(
                url.url,
                textKey: ValueKey<String>('agent-url-text-$agent-$index'),
                style: tokens.typography.mono12.tinted(tokens.colors.fg0),
              ),
              if (!url.openable)
                Text(
                  l10n.settingsAgentsUrlNotOpenable,
                  key: ValueKey<String>('agent-url-shown-$agent-$index'),
                  style: tokens.typography.ui12.tinted(tokens.colors.fg2),
                ),
            ],
          ),
        ),
        if (url.openable) ...<Widget>[
          SizedBox(width: tokens.spacing.x2),
          HButton(
            key: ValueKey<String>('agent-url-open-$agent-$index'),
            variant: HButtonVariant.primary,
            leading: HGlyphIcon(
              HGlyph.arrowUpRight,
              size: 14,
              color: tokens.colors.onAccent,
            ),
            onPressed: () => onOpen(url.url),
            child: Text(l10n.settingsAgentsOpenInBrowser),
          ),
        ],
      ],
    );
  }
}
