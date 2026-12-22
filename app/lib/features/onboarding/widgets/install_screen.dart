/// Screen 4 of the first-run flow (GitHub #190): install and sign in.
///
/// One row per chosen agent with how far it got: waiting, installing with
/// its progress line, installed, signing in, ready. The installs run one
/// after another without a click. A sign-in that needs the person opens in
/// its row, in the form the agent declares: a code pasted from the browser,
/// a device code with the address to open, or an API key; "Later" puts it
/// off for that agent. A failed row says the cause in one line and offers
/// "Try again" and, quieter, "Skip this agent" (GitHub #229): a skipped
/// agent leaves the selection of this run, and its row stays and says so.
/// The other rows go on. "Continue" is enabled as soon as one agent is
/// ready, every sign-in was put off, or no agent is chosen any more.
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
import '../../../core/ui/secret_field.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../onboarding_callbacks.dart';
import '../onboarding_view.dart';
import 'onboarding_frame.dart';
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
    return OnboardingFrame(
      step: OnboardingStep.install,
      onPrimary: next,
      onBack: callbacks.onBack,
      footer: OnboardingActions(
        onBack: callbacks.onBack,
        primary: HButton(
          key: const Key('onboarding-primary'),
          variant: HButtonVariant.primary,
          size: HButtonSize.md,
          onPressed: next,
          child: Text(l10n.onboardingContinue),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          OnboardingHeading(
            title: l10n.onboardingInstallTitle,
            lead: l10n.onboardingInstallLead,
          ),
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
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// One chosen or skipped agent and how far it got.
class _ProgressRow extends StatelessWidget {
  const _ProgressRow({
    required this.agent,
    required this.callbacks,
    this.busy = false,
    super.key,
  });

  final OnboardingAgent agent;
  final OnboardingCallbacks callbacks;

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
              Padding(
                padding: const EdgeInsets.only(top: 2),
                child: _StateMark(progress: progress, skipped: skipped),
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
              ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 200),
                child: Text(
                  skipped ? l10n.onboardingRowSkipped : _word(l10n, progress),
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
          if (!skipped && progress == OnboardingAgentProgress.installing)
            _Indented(
              child: _Installing(prefix: prefix, agent: agent),
            ),
          if (failed)
            _Indented(
              child: _Failure(
                prefix: prefix,
                agent: agent,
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
          if (ended)
            _Indented(
              child: _SignInEnded(
                prefix: prefix,
                agent: agent,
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
                ),
              ),
            ),
        ],
      ),
    );
  }

  static String _word(
    AppLocalizations l10n,
    OnboardingAgentProgress progress,
  ) => switch (progress) {
    OnboardingAgentProgress.waiting => l10n.onboardingRowWaiting,
    OnboardingAgentProgress.installing => l10n.onboardingRowInstalling,
    OnboardingAgentProgress.installed => l10n.onboardingRowInstalled,
    OnboardingAgentProgress.signingIn => l10n.onboardingRowSigningIn,
    OnboardingAgentProgress.ready => l10n.onboardingRowReady,
    OnboardingAgentProgress.signInLater => l10n.onboardingRowSignInLater,
    OnboardingAgentProgress.failed => l10n.onboardingRowFailed,
    OnboardingAgentProgress.checking => l10n.onboardingRowChecking,
    OnboardingAgentProgress.signInEnded => l10n.onboardingRowSignInEnded,
  };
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
        left: 14 + tokens.spacing.x3,
        top: tokens.spacing.x2,
      ),
      child: child,
    );
  }
}

/// The small mark in front of a row.
class _StateMark extends StatelessWidget {
  const _StateMark({required this.progress, required this.skipped});

  final OnboardingAgentProgress progress;

  /// A skipped row shows the ring of a row that waits, never the warning
  /// of its failure: the person chose to leave it.
  final bool skipped;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    if (skipped) {
      return _Dot(filled: false, color: tokens.colors.lineStrong);
    }
    return switch (progress) {
      OnboardingAgentProgress.ready => HGlyphIcon(
        HGlyph.check,
        size: 14,
        color: tokens.stateText.allowed,
      ),
      OnboardingAgentProgress.failed ||
      OnboardingAgentProgress.signInEnded => HGlyphIcon(
        HGlyph.triangleAlert,
        size: 14,
        color: tokens.stateText.error,
      ),
      OnboardingAgentProgress.waiting || OnboardingAgentProgress.signInLater =>
        _Dot(filled: false, color: tokens.colors.lineStrong),
      _ => _Dot(filled: true, color: tokens.colors.fg1),
    };
  }
}

/// A 14 px slot with a small round dot, filled or as a ring.
class _Dot extends StatelessWidget {
  const _Dot({required this.filled, required this.color});

  final bool filled;
  final Color color;

  @override
  Widget build(BuildContext context) => SizedBox.square(
    dimension: 14,
    child: Center(
      child: SizedBox.square(
        dimension: 8,
        child: DecoratedBox(
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: filled ? color : null,
            border: filled ? null : Border.all(color: color, width: 1.5),
          ),
        ),
      ),
    ),
  );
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
    required this.failure,
    required this.onRetry,
    required this.onSkip,
  });

  final String prefix;
  final OnboardingAgent agent;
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
        if (failure != null)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x2),
            child: OnboardingReason(
              diagnostic: failure,
              keyName: '$prefix-cause',
              style: tokens.typography.ui12,
            ),
          ),
        // Fehlen Programme dieses Rechners, steht der Befehl, der sie
        // installiert, vor „Try again" (GitHub #267); ist sein Node.js zu
        // alt, stehen dort beide Versionen und der Ausweg (GitHub #307).
        if (failure != null && installStepFix(failure) != null)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x2),
            child: InstallProgramsFix(finding: failure, keyPrefix: prefix),
          ),
        Wrap(
          spacing: tokens.spacing.x3,
          runSpacing: tokens.spacing.x2,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: <Widget>[
            HButton(
              key: ValueKey<String>('$prefix-retry'),
              onPressed: onRetry,
              child: Text(l10n.onboardingRetry),
            ),
            HButton(
              key: ValueKey<String>('$prefix-skip'),
              variant: HButtonVariant.ghost,
              onPressed: onSkip,
              child: Text(l10n.onboardingSkipAgent),
            ),
          ],
        ),
      ],
    );
  }
}

/// A sign-in run that ended without a sign-in (GitHub #264): why, in the
/// person's language, a new sign-in, and the quieter "Later" and "Skip this
/// agent". The row never holds the screen: Continue follows the others.
class _SignInEnded extends StatelessWidget {
  const _SignInEnded({
    required this.prefix,
    required this.agent,
    required this.onAgain,
    required this.onLater,
    required this.onSkip,
  });

  final String prefix;
  final OnboardingAgent agent;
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
                    OnboardingSignInEnd.withoutLogin =>
                      l10n.onboardingSignInEndedWithoutLogin(agent.name),
                  },
                  key: ValueKey<String>('$prefix-ended-${end.name}'),
                  style: tokens.typography.ui12.tinted(tokens.colors.fg0),
                ),
        ),
        Wrap(
          spacing: tokens.spacing.x3,
          runSpacing: tokens.spacing.x2,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: <Widget>[
            HButton(
              key: ValueKey<String>('$prefix-sign-in-again'),
              onPressed: onAgain,
              child: Text(
                end == OnboardingSignInEnd.withoutLogin
                    ? l10n.onboardingRetry
                    : l10n.onboardingSignInAgain,
              ),
            ),
            HButton(
              key: ValueKey<String>('$prefix-later'),
              variant: HButtonVariant.ghost,
              onPressed: onLater,
              child: Text(l10n.onboardingSignInLater),
            ),
            HButton(
              key: ValueKey<String>('$prefix-skip'),
              variant: HButtonVariant.ghost,
              onPressed: onSkip,
              child: Text(l10n.onboardingSkipAgent),
            ),
          ],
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
    super.key,
  });

  final String prefix;
  final OnboardingAgent agent;
  final OnboardingSignIn signIn;
  final OnboardingCallbacks callbacks;

  /// A step waits for the background service; "Sign in again" waits too.
  final bool busy;

  @override
  State<_SignInPanel> createState() => _SignInPanelState();
}

class _SignInPanelState extends State<_SignInPanel> {
  final TextEditingController _input = TextEditingController();

  /// True while a value is being handed over; a second press waits.
  bool _sending = false;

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
    final Widget later = HButton(
      key: ValueKey<String>('$prefix-later'),
      variant: HButtonVariant.ghost,
      onPressed: callbacks.onSignInLater == null
          ? null
          : () => callbacks.onSignInLater!(id),
      child: Text(l10n.onboardingSignInLater),
    );
    final Widget open = HButton(
      key: ValueKey<String>('$prefix-open'),
      onPressed: callbacks.onOpenSignInPage == null
          ? null
          : () => callbacks.onOpenSignInPage!(id),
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
    Widget field(Widget input, String submitLabel) => Padding(
      padding: EdgeInsets.only(top: tokens.spacing.x2),
      child: Row(
        children: <Widget>[
          // `Enter` im Feld schickt das Feld ab; der Rahmen lässt die Taste
          // durch, solange ein Textfeld den Fokus hat.
          Expanded(child: input),
          SizedBox(width: tokens.spacing.x2),
          HButton(
            key: ValueKey<String>('$prefix-submit'),
            onPressed: _sending ? null : () => unawaited(_submit()),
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
                style: tokens.typography.ui12,
              ),
            ),
          actions(<Widget>[
            HButton(
              key: ValueKey<String>('$prefix-sign-in-again'),
              onPressed: widget.busy || callbacks.onSignInAgain == null
                  ? null
                  : () => callbacks.onSignInAgain!(id),
              child: Text(l10n.onboardingSignInAgain),
            ),
            later,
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
        actions(<Widget>[open, later]),
      ],
      AgentLoginFlow.apiKey => <Widget>[
        Text(l10n.onboardingSignInKeyLead(widget.agent.name), style: lead),
        field(
          SecretField(
            inputKey: ValueKey<String>('$prefix-input'),
            controller: _input,
            semanticsLabel: l10n.onboardingSignInKeyHint,
            hint: l10n.onboardingSignInKeyHint,
            onSubmitted: (_) => unawaited(_submit()),
          ),
          l10n.onboardingSignInKeySave,
        ),
        ...notes,
        actions(<Widget>[later]),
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
            semanticsLabel: l10n.onboardingSignInCodeHint,
            hint: l10n.onboardingSignInCodeHint,
            onSubmitted: (_) => unawaited(_submit()),
          ),
          l10n.onboardingSignInSubmit,
        ),
        ...notes,
        actions(<Widget>[later]),
      ],
    };
    return DecoratedBox(
      decoration: BoxDecoration(
        color: tokens.colors.bg2,
        borderRadius: BorderRadius.circular(tokens.radii.card),
      ),
      child: Padding(
        padding: EdgeInsets.all(tokens.spacing.x3),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: body,
        ),
      ),
    );
  }
}
