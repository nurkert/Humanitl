/// Screen 4 of the first-run flow (GitHub #190): install and sign in.
///
/// One row per chosen agent with how far it got: waiting, installing with
/// its progress line, installed, signing in, ready. The installs run one
/// after another without a click. A sign-in that needs the person opens in
/// its row, in the form the agent declares: a code pasted from the browser,
/// a device code with the address to open, or an API key; "Sign in later"
/// puts it off for that agent. A failed row says the cause in one line and offers
/// "Try again" and, quieter, "Skip this agent" (GitHub #229): a skipped
/// agent leaves the selection of this run, and its row stays and says so.
/// The other rows go on. "Continue" is enabled as soon as one agent is
/// ready, every sign-in was put off, or no agent is chosen any more. One
/// button is yellow at every moment, the next thing to do (GitHub #274).
///
/// After a code went to the sign-in, the row checks until the agent is
/// signed in or its run ended (GitHub #264). A sign-in run that ended
/// without a sign-in says so in plain words and offers a new one; the field
/// of an open sign-in keeps the code, and a refused hand-over stands under
/// it. When the agent rejects the code (GitHub #268), the open sign-in
/// names the reason and the next step: the field with the code for a
/// correction while the run still asks, otherwise "Sign in again", which
/// replaces the run with a new one. The field stays with its code, hidden,
/// while the code is being checked.
///
/// The failed row is the only place of the flow that shows a failure of an
/// install or a run, and it shows the cause sentence, never a code or a
/// severity. Where programs of this computer are missing (`AGENT_021`), it
/// also shows the command that installs them, ready to copy (GitHub #267).
library;

import 'dart:async';

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/agents/agent_run_step.dart';
import '../../../core/ui/agents/agent_sign_in_rejection.dart';
import '../../../core/ui/agents/install_programs_fix.dart';
import '../../../core/ui/keyring_window_hint.dart';
import '../../../core/ui/secret_field.dart';
import '../../../core/ui/stage/stage_frame.dart';
import '../../../core/ui/stage/stage_steps.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'agent_state.dart';
import 'refusal_line.dart';

/// The installs and sign-ins of the chosen agents.
class InstallScreen extends StatelessWidget {
  /// Creates the screen.
  const InstallScreen({required this.view, required this.callbacks, super.key});

  /// What to show.
  final OnboardingView view;

  /// What the person does.
  final OnboardingCallbacks callbacks;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final VoidCallback? next = view.canLeaveInstall && !view.busy
        ? callbacks.onContinue
        : null;
    final List<OnboardingAgent> rows = view.installRows;
    // Genau ein gelber Knopf: die nächste Handlung (GitHub #274).
    final bool settled = view.installSettled && next != null;
    final String? due = _due(rows, canContinue: settled);
    // Nach dem Öffnen der App und nach einem Abbruch anderswo startet nur
    // ein Klick mehr als den Lauf, der schon geht.
    final String? goOnLabel = heldActionLabel(l10n, rows);
    final VoidCallback? goOn = goOnLabel == null
        ? null
        : callbacks.onContinueInstalling;
    final bool goOnIsNext = goOn != null && due == null && !settled;
    return StageFrame(
      heading: StageHeading(
        title: l10n.onboardingInstallTitle,
        lead: l10n.onboardingInstallLead,
      ),
      // `Enter` drückt „Continue“ nur, solange es die nächste Handlung ist.
      onPrimary: due != null
          ? null
          : goOnIsNext
          ? goOn
          : settled
          ? next
          : null,
      onBack: callbacks.onBack,
      footer: StageActions(
        onBack: callbacks.onBack,
        primary: HButton(
          key: const Key('onboarding-primary'),
          variant: _variant(settled && due == null),
          size: HButtonSize.md,
          onPressed: next,
          child: Text(l10n.onboardingContinue),
        ),
      ),
      child: StageInset(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            if (view.refusal case final Diagnostic refusal)
              OnboardingRefusalLine(refusal: refusal),
            DecoratedBox(
              decoration: BoxDecoration(
                color: tokens.colors.bg1,
                borderRadius: BorderRadius.circular(tokens.radii.card),
                border: Border.all(color: tokens.colors.line),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  for (final OnboardingAgent agent in rows) ...<Widget>[
                    if (agent != rows.first) const HHairline(),
                    _ProgressRow(
                      key: ValueKey<String>('onboarding-install-${agent.id}'),
                      agent: agent,
                      callbacks: callbacks,
                      busy: view.busy,
                      due: agent.id == due,
                      heldBy: agent.held ? goOnLabel : null,
                    ),
                  ],
                ],
              ),
            ),
            if (goOnLabel != null)
              Padding(
                padding: EdgeInsets.only(top: tokens.spacing.x4),
                child: StageRingOnEdge(
                  child: Align(
                    alignment: AlignmentDirectional.centerStart,
                    child: HButton(
                      key: const Key('onboarding-install-go-on'),
                      variant: _variant(goOnIsNext),
                      onPressed: goOn,
                      child: Text(goOnLabel),
                    ),
                  ),
                ),
              ),
            if (next != null)
              if (_meanwhile(l10n, rows) case final String sentence)
                Padding(
                  padding: EdgeInsets.only(top: tokens.spacing.x4),
                  child: Text(
                    sentence,
                    key: const Key('onboarding-install-meanwhile'),
                    style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                  ),
                ),
          ],
        ),
      ),
    );
  }
}

/// What "Continue" means for the agents that are not done (GitHub #274): a
/// running install belongs to the background service and ends there, and the
/// app starts the next one as long as it is open. Null when nothing is open.
String? _meanwhile(AppLocalizations l10n, List<OnboardingAgent> rows) {
  String? running;
  bool waiting = false;
  for (final OnboardingAgent agent in rows) {
    if (agent.skipped) {
      continue;
    }
    if (agent.progress == OnboardingAgentProgress.installing) {
      running ??= agent.name;
    }
    waiting |= !agent.held && agent.progress == OnboardingAgentProgress.waiting;
  }
  return switch ((running, waiting)) {
    (final String name, true) => l10n.onboardingInstallMeanwhileBoth(name),
    (final String name, false) => l10n.onboardingInstallMeanwhile(name),
    (null, true) => l10n.onboardingInstallMeanwhileWaiting,
    (null, false) => null,
  };
}

/// The agent whose row holds the next action (GitHub #274), or null when that
/// is "Continue". An open sign-in comes first, from top to bottom; a row that
/// failed or whose sign-in ended comes next while "Continue" is not possible.
String? _due(List<OnboardingAgent> rows, {required bool canContinue}) {
  String? stuck;
  for (final OnboardingAgent agent in rows) {
    if (agent.skipped) {
      continue;
    }
    if (agent.progress == OnboardingAgentProgress.signingIn &&
        agent.signIn != null) {
      return agent.id;
    }
    if (agent.progress == OnboardingAgentProgress.failed ||
        agent.progress == OnboardingAgentProgress.signInEnded) {
      stuck ??= agent.id;
    }
  }
  return canContinue ? null : stuck;
}

/// Filled with the accent for the one next action, tinted for the others.
HButtonVariant _variant(bool next) =>
    next ? HButtonVariant.primary : HButtonVariant.secondary;

/// One chosen or skipped agent and how far it got.
class _ProgressRow extends StatelessWidget {
  const _ProgressRow({
    required this.agent,
    required this.callbacks,
    this.busy = false,
    this.due = false,
    this.heldBy,
    super.key,
  });

  final OnboardingAgent agent;
  final OnboardingCallbacks callbacks;

  /// The word on the button this row waits for, or null.
  final String? heldBy;

  /// Whether this row holds the next action of the screen.
  final bool due;

  /// A step waits for the background service; a new sign-in waits too.
  final bool busy;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String prefix = 'onboarding-install-${agent.id}';
    final OnboardingAgentProgress progress = agent.progress;
    final bool skipped = agent.skipped;
    final bool failed = !skipped && progress == OnboardingAgentProgress.failed;
    final bool ended =
        !skipped && progress == OnboardingAgentProgress.signInEnded;
    final bool checking =
        !skipped && progress == OnboardingAgentProgress.checking;
    // Während der Prüfung bleibt die offene Anmeldung verborgen im Baum,
    // damit ihr Feld den Code behält (GitHub #268).
    final OnboardingSignIn? signIn =
        !skipped && (progress == OnboardingAgentProgress.signingIn || checking)
        ? agent.signIn
        : null;
    final Diagnostic? failure = failed ? agent.failure : null;
    return Padding(
      padding: EdgeInsets.symmetric(
        horizontal: tokens.spacing.x4,
        vertical: tokens.spacing.x3,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              MarkOnLine(
                child: AgentStateMark(progress: progress, skipped: skipped),
              ),
              SizedBox(width: tokens.spacing.x3),
              Expanded(
                child: Text(
                  agent.name,
                  key: ValueKey<String>('$prefix-name'),
                  style: tokens.typography.ui13.medium.tinted(
                    tokens.colors.fg0,
                  ),
                ),
              ),
              SizedBox(width: tokens.spacing.x3),
              // Das Zustandswort steht rechtsbündig und nimmt höchstens
              // 200 Pixel; ein langes bricht um, statt den Namen zu kürzen.
              // Zwei Pixel tiefer steht es auf der Grundlinie des Namens.
              Container(
                constraints: const BoxConstraints(maxWidth: 200),
                margin: const EdgeInsets.only(top: 2),
                child: Text(
                  agentStateWord(
                    l10n,
                    progress,
                    skipped: skipped,
                    installed: agent.installed,
                    interrupted: agent.interrupted,
                    signInEnd: agent.signInEnd,
                    failure: agent.failure,
                  ),
                  key: ValueKey<String>('$prefix-state'),
                  textAlign: TextAlign.end,
                  style: tokens.typography.ui12.tinted(
                    failed || ended
                        ? tokens.stateText.error
                        : tokens.colors.fg1,
                  ),
                ),
              ),
            ],
          ),
          if (heldBy case final String button when !skipped)
            _Indented(
              child: Text(
                l10n.onboardingRowHeld(button),
                key: ValueKey<String>('$prefix-held'),
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ),
          if (agentSignInNote(l10n, agent) case final String note)
            _Indented(
              child: Text(
                note,
                key: ValueKey<String>('$prefix-sign-in-note'),
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ),
          if (!skipped && progress == OnboardingAgentProgress.installing)
            _Indented(
              child: _Installing(prefix: prefix, agent: agent),
            ),
          if (failed)
            _Indented(
              child: _Failure(
                prefix: prefix,
                agent: agent,
                due: due,
                failure: failure,
                onRetry: callbacks.onRetry == null
                    ? null
                    : () => callbacks.onRetry!(agent.id),
                onSkip: callbacks.onSkipAgent == null
                    ? null
                    : () => callbacks.onSkipAgent!(agent.id),
              ),
            ),
          if (checking)
            _Indented(
              child: Text(
                l10n.onboardingSignInChecking(agent.name),
                key: ValueKey<String>('$prefix-checking'),
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ),
          // Danach wird die Anmeldung gespeichert: Ein gesperrter
          // Schlüsselbund fragt dann in einem Fenster (GitHub #334).
          if (checking) const _Indented(child: KeyringWindowHint()),
          // Der Schlüssel ist gespeichert, nur nicht im Schlüsselbund
          // (GitHub #334): der Grund und der Schritt, ruhig unter der Zeile.
          if (!skipped)
            for (final Diagnostic note in agent.keyNotes)
              _Indented(
                child: OnboardingReason(
                  diagnostic: note,
                  keyName: '$prefix-key-note',
                  subject: agent.name,
                  style: tokens.typography.ui12,
                ),
              ),
          if (ended)
            _Indented(
              child: _SignInEnded(
                prefix: prefix,
                agent: agent,
                due: due,
                onAgain: busy || callbacks.onSignInAgain == null
                    ? null
                    : () => callbacks.onSignInAgain!(agent.id),
                onLater: callbacks.onSignInLater == null
                    ? null
                    : () => callbacks.onSignInLater!(agent.id),
                onSkip: callbacks.onSkipAgent == null
                    ? null
                    : () => callbacks.onSkipAgent!(agent.id),
              ),
            ),
          if (signIn != null)
            Visibility(
              key: ValueKey<String>('$prefix-sign-in-slot'),
              visible: !checking,
              maintainState: true,
              child: _Indented(
                child: _SignInPanel(
                  key: ValueKey<String>('$prefix-sign-in'),
                  prefix: prefix,
                  agent: agent,
                  signIn: signIn,
                  callbacks: callbacks,
                  busy: busy,
                  due: due,
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// Content under the name, in line with it.
class _Indented extends StatelessWidget {
  const _Indented({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Padding(
      padding: EdgeInsets.only(
        left: tokens.sizes.tick + tokens.spacing.x3,
        top: tokens.spacing.x2,
      ),
      child: child,
    );
  }
}

/// The progress line of a running install, with a thin bar when the
/// install says how much is done.
class _Installing extends StatelessWidget {
  const _Installing({required this.prefix, required this.agent});

  final String prefix;
  final OnboardingAgent agent;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final double? fraction = agent.progressFraction;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        if (fraction != null)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x2),
            child: ClipRRect(
              borderRadius: BorderRadius.circular(1),
              child: SizedBox(
                height: 2,
                child: ColoredBox(
                  color: tokens.colors.line,
                  child: TweenAnimationBuilder<double>(
                    key: ValueKey<String>('$prefix-bar'),
                    tween: Tween<double>(end: fraction.clamp(0, 1)),
                    // Der Balken rückt nur unter normaler Bewegung weich
                    // nach; unter reduzierter springt er.
                    duration: HReducedMotion.displace(
                      context,
                      tokens.motion.arrive,
                    ),
                    builder: (BuildContext context, double value, Widget? _) =>
                        FractionallySizedBox(
                          alignment: Alignment.centerLeft,
                          widthFactor: value,
                          child: ColoredBox(color: tokens.colors.fg1),
                        ),
                  ),
                ),
              ),
            ),
          ),
        // Ein bekannter Schritt in der Sprache der Oberfläche, sonst die
        // englische Zeile des Hintergrunddiensts wie bisher (GitHub #247).
        AgentRunProgressLine(
          step: agent.progressStep,
          english: agent.progressLine,
          textKey: ValueKey<String>('$prefix-line'),
        ),
      ],
    );
  }
}

/// The cause of a failed install or sign-in in the person's language, the
/// daemon's sentence behind "Details" (#238), "Try again" and the quieter
/// "Skip this agent".
class _Failure extends StatelessWidget {
  const _Failure({
    required this.prefix,
    required this.agent,
    required this.due,
    required this.failure,
    required this.onRetry,
    required this.onSkip,
  });

  final String prefix;
  final OnboardingAgent agent;
  final bool due;
  final Diagnostic? failure;
  final VoidCallback? onRetry;
  final VoidCallback? onSkip;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final Diagnostic? failure = this.failure;
    final AgentSignInRejection? rejection = agent.rejection;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        // Der Lauf endete, nachdem der Agent den Code abwies (GitHub #268):
        // zuerst dieser Grund, dann der Befund des Laufs.
        if (rejection != null)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x2),
            child: AgentSignInRejectionLine(
              rejection: rejection,
              agent: agent.name,
              textKey: ValueKey<String>('$prefix-rejected'),
            ),
          ),
        if (agent.interrupted)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x2),
            child: Text(
              l10n.onboardingInstallInterrupted,
              key: ValueKey<String>('$prefix-interrupted'),
              style: tokens.typography.ui12.tinted(tokens.colors.fg0),
            ),
          ),
        if (failure != null)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x2),
            child: OnboardingReason(
              diagnostic: failure,
              keyName: '$prefix-cause',
              subject: agent.name,
              style: tokens.typography.ui12,
              // Bei einem Befund zu Node.js stehen statt des allgemeinen
              // Grunds die beiden Versionen da (GitHub #274): Titel, Versionen
              // und Schritt sagen zusammen alles, und nichts zweimal.
              cause: nodeCause(failure, l10n),
              // Fehlen Programme dieses Rechners, steht der Befehl, der sie
              // installiert, vor „Try again" (GitHub #267); ist sein Node.js
              // zu alt, steht dort der Ausweg (GitHub #307).
              step: installStepFix(failure) == null
                  ? null
                  : InstallProgramsFix(
                      finding: failure,
                      keyPrefix: prefix,
                      versions: false,
                      surfaceOnEdge: true,
                    ),
            ),
          ),
        StageRingOnEdge(
          child: Wrap(
            spacing: tokens.spacing.x3,
            runSpacing: tokens.spacing.x2,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: <Widget>[
              HButton(
                key: ValueKey<String>('$prefix-retry'),
                variant: _variant(due),
                onPressed: onRetry,
                semanticsLabel: l10n.controlFor(
                  l10n.onboardingRetry,
                  agent.name,
                ),
                child: Text(l10n.onboardingRetry),
              ),
              HButton(
                key: ValueKey<String>('$prefix-skip'),
                variant: HButtonVariant.ghost,
                onPressed: onSkip,
                semanticsLabel: l10n.controlFor(
                  l10n.onboardingSkipAgent,
                  agent.name,
                ),
                child: Text(l10n.onboardingSkipAgent),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

/// A sign-in run that ended without a sign-in (GitHub #264): why, in the
/// person's language, a new sign-in, and the quieter "Sign in later" and "Skip this
/// agent". The row never holds the screen: Continue follows the others.
class _SignInEnded extends StatelessWidget {
  const _SignInEnded({
    required this.prefix,
    required this.agent,
    required this.due,
    required this.onAgain,
    required this.onLater,
    required this.onSkip,
  });

  final String prefix;
  final OnboardingAgent agent;
  final bool due;
  final VoidCallback? onAgain;
  final VoidCallback? onLater;
  final VoidCallback? onSkip;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final OnboardingSignInEnd end =
        agent.signInEnd ?? OnboardingSignInEnd.expired;
    final AgentSignInRejection? rejection = agent.rejection;
    final String again = end == OnboardingSignInEnd.withoutLogin
        ? l10n.onboardingRetry
        : l10n.onboardingSignInAgain;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        Padding(
          padding: EdgeInsets.only(bottom: tokens.spacing.x2),
          // Der Agent wies den Code ab, und der Lauf endete (GitHub #268):
          // Der Grund steht statt des allgemeinen Satzes.
          child: rejection != null
              ? AgentSignInRejectionLine(
                  rejection: rejection,
                  agent: agent.name,
                  textKey: ValueKey<String>('$prefix-rejected'),
                )
              : Text(
                  switch (end) {
                    OnboardingSignInEnd.expired =>
                      l10n.onboardingSignInEndedExpired,
                    OnboardingSignInEnd.cancelled =>
                      l10n.onboardingSignInEndedCancelled,
                    OnboardingSignInEnd.beforeCode =>
                      l10n.onboardingSignInEndedBeforeCode,
                    OnboardingSignInEnd.interrupted =>
                      l10n.onboardingSignInInterrupted,
                    OnboardingSignInEnd.withoutLogin =>
                      l10n.onboardingSignInEndedWithoutLogin(agent.name),
                  },
                  key: ValueKey<String>('$prefix-ended-${end.name}'),
                  style: tokens.typography.ui12.tinted(tokens.colors.fg0),
                ),
        ),
        StageRingOnEdge(
          child: Wrap(
            spacing: tokens.spacing.x3,
            runSpacing: tokens.spacing.x2,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: <Widget>[
              HButton(
                key: ValueKey<String>('$prefix-sign-in-again'),
                variant: _variant(due),
                onPressed: onAgain,
                semanticsLabel: l10n.controlFor(again, agent.name),
                child: Text(again),
              ),
              HButton(
                key: ValueKey<String>('$prefix-later'),
                variant: HButtonVariant.ghost,
                onPressed: onLater,
                semanticsLabel: l10n.controlFor(
                  l10n.onboardingSignInLater,
                  agent.name,
                ),
                child: Text(l10n.onboardingSignInLater),
              ),
              HButton(
                key: ValueKey<String>('$prefix-skip'),
                variant: HButtonVariant.ghost,
                onPressed: onSkip,
                semanticsLabel: l10n.controlFor(
                  l10n.onboardingSkipAgent,
                  agent.name,
                ),
                child: Text(l10n.onboardingSkipAgent),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

/// An open sign-in in the form the agent declares.
class _SignInPanel extends StatefulWidget {
  const _SignInPanel({
    required this.prefix,
    required this.agent,
    required this.signIn,
    required this.callbacks,
    this.busy = false,
    this.due = false,
    super.key,
  });

  final String prefix;
  final OnboardingAgent agent;
  final OnboardingSignIn signIn;
  final OnboardingCallbacks callbacks;

  /// A step waits for the background service; "Sign in again" waits too.
  final bool busy;

  /// Whether the next action of the screen is in this panel.
  final bool due;

  @override
  State<_SignInPanel> createState() => _SignInPanelState();
}

class _SignInPanelState extends State<_SignInPanel> {
  final TextEditingController _input = TextEditingController();

  /// True while a value is being handed over; a second press waits.
  bool _sending = false;

  /// Whether the field holds something to hand over.
  bool _filled = false;

  @override
  void initState() {
    super.initState();
    _input.addListener(() {
      final bool filled = _input.text.trim().isNotEmpty;
      if (filled != _filled) {
        setState(() => _filled = filled);
      }
    });
  }

  @override
  void dispose() {
    _input.dispose();
    super.dispose();
  }

  /// Hands the value over. The field keeps it (GitHub #268): a refusal, an
  /// ended run or an agent that rejects the code never loses it, and a code
  /// the agent called incomplete stands there for a correction. The field
  /// goes with the open sign-in once the agent is signed in or the row
  /// leaves the sign-in.
  Future<void> _submit() async {
    final String value = _input.text.trim();
    final Future<bool> Function(String, String)? submit =
        widget.callbacks.onSubmitSignIn;
    if (value.isEmpty || submit == null || _sending) {
      return;
    }
    setState(() => _sending = true);
    try {
      await submit(widget.agent.id, value);
    } finally {
      if (mounted) {
        setState(() => _sending = false);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String prefix = widget.prefix;
    final OnboardingSignIn signIn = widget.signIn;
    final String id = widget.agent.id;
    final OnboardingCallbacks callbacks = widget.callbacks;
    final TextStyle lead = tokens.typography.ui12.tinted(tokens.colors.fg1);
    final TextStyle address = tokens.typography.mono12.tinted(
      tokens.colors.fg0,
    );
    final Widget laterBeside = HButton(
      key: ValueKey<String>('$prefix-later'),
      variant: HButtonVariant.ghost,
      onPressed: callbacks.onSignInLater == null
          ? null
          : () => callbacks.onSignInLater!(id),
      semanticsLabel: l10n.controlFor(
        l10n.onboardingSignInLater,
        widget.agent.name,
      ),
      child: Text(l10n.onboardingSignInLater),
    );
    // Erst die Seite öffnen, dann den Code übergeben; ein Schlüssel hat
    // keine Seite (GitHub #274).
    final bool handOver =
        widget.due && (_filled || signIn.flow == AgentLoginFlow.apiKey);
    final Widget open = HButton(
      key: ValueKey<String>('$prefix-open'),
      variant: _variant(widget.due && !handOver),
      onPressed: callbacks.onOpenSignInPage == null
          ? null
          : () => callbacks.onOpenSignInPage!(id),
      semanticsLabel: l10n.controlFor(
        l10n.onboardingSignInOpen,
        widget.agent.name,
      ),
      child: Text(l10n.onboardingSignInOpen),
    );
    Widget actions(List<Widget> children) => Padding(
      padding: EdgeInsets.only(top: tokens.spacing.x2),
      child: Wrap(
        spacing: tokens.spacing.x2,
        runSpacing: tokens.spacing.x2,
        children: children,
      ),
    );
    // Allein in seiner Zeile steht das Wort auf der Kante von Knopf und Feld
    // darüber; seine Fläche reicht in den Rand der Tafel.
    final Widget later = actions(<Widget>[laterBeside]);
    Widget field(Widget input, String submitLabel) => Padding(
      padding: EdgeInsets.only(top: tokens.spacing.x2),
      child: Row(
        children: <Widget>[
          // `Enter` im Feld schickt das Feld ab; der Rahmen lässt die Taste
          // durch, solange ein Textfeld den Fokus hat.
          Expanded(
            child: Padding(
              padding: const EdgeInsetsDirectional.only(
                start: HFocusRing.width,
              ),
              child: input,
            ),
          ),
          SizedBox(width: tokens.spacing.x2),
          HButton(
            key: ValueKey<String>('$prefix-submit'),
            variant: _variant(handOver),
            onPressed: _sending ? null : () => unawaited(_submit()),
            semanticsLabel: l10n.controlFor(submitLabel, widget.agent.name),
            child: Text(submitLabel),
          ),
        ],
      ),
    );
    // Warum der Code nicht übergeben wurde, oder dass der Agent ihn nicht
    // nahm (GitHub #264): unter dem Feld, das ihn behält.
    final Diagnostic? refused = widget.agent.failure;
    // Wie der Agent den Code ablehnte (GitHub #268).
    final AgentSignInRejection? rejection = widget.agent.rejection;
    final Widget? rejected = rejection == null
        ? null
        : AgentSignInRejectionLine(
            rejection: rejection,
            agent: widget.agent.name,
            textKey: ValueKey<String>('$prefix-rejected'),
          );
    final List<Widget> notes = <Widget>[
      if (rejected != null)
        Padding(
          padding: EdgeInsets.only(top: tokens.spacing.x2),
          child: rejected,
        ),
      if (refused != null)
        Padding(
          padding: EdgeInsets.only(top: tokens.spacing.x2),
          child: OnboardingReason(
            diagnostic: refused,
            keyName: '$prefix-hand-over-cause',
            subject: widget.agent.name,
            style: tokens.typography.ui12,
          ),
        ),
      if (widget.agent.codeNotTaken)
        Padding(
          padding: EdgeInsets.only(top: tokens.spacing.x2),
          child: Text(
            l10n.onboardingSignInNotTaken(widget.agent.name),
            key: ValueKey<String>('$prefix-not-taken'),
            style: tokens.typography.ui12.tinted(tokens.stateText.error),
          ),
        ),
    ];
    final List<Widget> body = switch (signIn.flow) {
      // Der Lauf nimmt keinen Code seiner Seite mehr (GitHub #268): kein
      // Feld, das ins Leere schriebe, sondern eine neue Anmeldung.
      _
          when rejected != null &&
              rejection?.next == AgentRejectionNext.newSignIn =>
        <Widget>[
          rejected,
          if (refused != null)
            Padding(
              padding: EdgeInsets.only(top: tokens.spacing.x2),
              child: OnboardingReason(
                diagnostic: refused,
                keyName: '$prefix-hand-over-cause',
                subject: widget.agent.name,
                style: tokens.typography.ui12,
              ),
            ),
          actions(<Widget>[
            HButton(
              key: ValueKey<String>('$prefix-sign-in-again'),
              variant: _variant(widget.due),
              onPressed: widget.busy || callbacks.onSignInAgain == null
                  ? null
                  : () => callbacks.onSignInAgain!(id),
              semanticsLabel: l10n.controlFor(
                l10n.onboardingSignInAgain,
                widget.agent.name,
              ),
              child: Text(l10n.onboardingSignInAgain),
            ),
            laterBeside,
          ]),
        ],
      AgentLoginFlow.deviceCode => <Widget>[
        Text(l10n.onboardingSignInDeviceLead, style: lead),
        SizedBox(height: tokens.spacing.x2),
        Text(
          signIn.deviceCode,
          key: ValueKey<String>('$prefix-device-code'),
          style: tokens.typography.mono14.semibold.tinted(tokens.colors.fg0),
        ),
        SizedBox(height: tokens.spacing.x1),
        Text(
          signIn.address,
          key: ValueKey<String>('$prefix-address'),
          style: address,
        ),
        actions(<Widget>[open, laterBeside]),
      ],
      AgentLoginFlow.apiKey => <Widget>[
        Text(l10n.onboardingSignInKeyLead(widget.agent.name), style: lead),
        field(
          SecretField(
            inputKey: ValueKey<String>('$prefix-input'),
            controller: _input,
            semanticsLabel: l10n.controlFor(
              l10n.onboardingSignInKeyHint,
              widget.agent.name,
            ),
            hint: l10n.onboardingSignInKeyHint,
            onSubmitted: (_) => unawaited(_submit()),
          ),
          l10n.onboardingSignInKeySave,
        ),
        if (_sending)
          Padding(
            padding: EdgeInsets.only(top: tokens.spacing.x1),
            child: const KeyringWindowHint(),
          ),
        ...notes,
        later,
      ],
      // Ein Code aus dem Browser, und jede Form, die dieser Build nicht
      // kennt: die Seite öffnen und einfügen, was sie zeigt.
      _ => <Widget>[
        Text(l10n.onboardingSignInPastedLead, style: lead),
        if (signIn.address.isNotEmpty) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          Text(
            signIn.address,
            key: ValueKey<String>('$prefix-address'),
            style: address,
          ),
        ],
        // In der Reihenfolge des Tuns: Seite öffnen, Code einfügen.
        actions(<Widget>[open]),
        field(
          HTextField(
            key: ValueKey<String>('$prefix-input'),
            controller: _input,
            semanticsLabel: l10n.controlFor(
              l10n.onboardingSignInCodeHint,
              widget.agent.name,
            ),
            hint: l10n.onboardingSignInCodeHint,
            onSubmitted: (_) => unawaited(_submit()),
          ),
          l10n.onboardingSignInSubmit,
        ),
        ...notes,
        later,
      ],
    };
    final double overhang = HButtonSize.sm.paddingIn(tokens);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: tokens.colors.bg2,
        borderRadius: BorderRadius.circular(tokens.radii.card),
      ),
      child: Padding(
        padding: EdgeInsets.fromLTRB(
          tokens.spacing.x3 - overhang,
          tokens.spacing.x3,
          tokens.spacing.x3,
          tokens.spacing.x3,
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            // Text nimmt denselben Platz wie der Fokusring der Controls,
            // damit alles auf einer Kante steht.
            for (final Widget part in body)
              Padding(
                padding: EdgeInsets.only(
                  left: identical(part, later) ? 0 : overhang,
                ),
                child: part is Text ? StageInset(child: part) : part,
              ),
          ],
        ),
      ),
    );
  }
}
