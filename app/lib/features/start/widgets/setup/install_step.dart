/// Step 2 of the guided agent setup (GitHub #111): install and sign in a
/// depot agent.
///
/// Version and sign-in as the depot says, then the one next action: install
/// while nothing is installed, sign in while no login is stored. Both are
/// maintenance runs of `Agents`, the same as in the settings and on the
/// command line, and show in the run panel the settings use, with the URLs
/// of a login, the field for a pasted callback and the way to the terminal
/// of the run. The run lives in the daemon: closing the window does not end
/// it, and the step shows it again when the setup opens.
///
/// Not installed is the starting point of this step, not a failure: the
/// version row says so and the install button changes it; the daemon's
/// `AGENT_008` stays in the data and never stands here as a card (#189). A
/// failed install or sign-in is one card with the cause and "Try again"
/// ([InstallFailure]), in place of the button.
///
/// A sign-in with a subscription (GitHub #191, Claude Code) stands in the
/// row "Sign-in" with the day it runs out; 30 days before, a quiet line
/// says so and the sign-in button comes back.
///
/// How the sign-in goes stands under it, before any run: the form the
/// adapter declares in its capabilities (GitHub #198), a code from the
/// browser, a device code, an API key or a question in the terminal. A
/// daemon that declares none (no recipe, or older than contract 1.65)
/// gets no such row; the rest of the step stays as it is. With a sign-in
/// stored the row goes; for an API key it stands in place of the row
/// "Sign-in", which would only say "not signed in".
///
/// For a program on this machine the step has nothing to install: that
/// and a login happen there. An agent that takes an API key of its own
/// (GitHub #199) gets the field for it either way: the key goes to the
/// keyring through the background service and never to the agent's own
/// files.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../../core/domain/domain.dart';
import '../../../../core/ui/agents/agent_inset.dart';
import '../../../../core/ui/agents/agent_run_panel.dart';
import '../../../../core/ui/agents/install_anchor.dart';
import '../../../../core/ui/ui.dart';
import '../../../../l10n/l10n.dart';
import '../../../../core/ui/agents/agent_key_field.dart';
import '../../providers/agent_setup.dart';
import '../../setup/setup_steps.dart';
import 'install_failure.dart';
import 'setup_step_frame.dart';
import 'setup_text.dart';
import 'setup_view.dart';

/// The step install and sign in.
class InstallStep extends ConsumerWidget {
  /// Creates the step over [view].
  const InstallStep({required this.view, super.key});

  /// The setup as this step sees it.
  final SetupView view;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final AppLocalizations l10n = context.l10n;
    final AgentDepot? depot = view.depot;
    final String name = view.agentName;
    final bool fromDepot = depot?.source == AgentSource.depot;
    final bool installRunning = depot?.maintenance?.running ?? false;
    return SetupStepFrame(
      step: view.step,
      // Installieren ist die eine Hauptaktion des Schritts; die Anmeldung
      // ist ein Angebot und bleibt ruhig.
      // Ein Konfigurationslauf, der auf Bestätigung wartet, zeigt im Panel
      // seinen eigenen Hauptknopf ("Übernehmen").
      bodyPrimary:
          (fromDepot &&
              (depot?.actions.install ?? false) &&
              !installRunning &&
              !view.setup.busy) ||
          depot?.maintenance?.state == AgentRunState.confirm,
      title: l10n.agentSetupInstallTitle(name),
      lead: fromDepot
          ? l10n.agentSetupInstallLead
          : l10n.agentSetupInstallHostLead(name),
      commands: setupCommands(SetupStepId.install, view.agent),
      refusal: view.setup.refusal,
      onBack: view.onBack,
      onNext: view.onNext,
      body: _body(context, depot, fromDepot: fromDepot),
    );
  }

  /// The depot part of the step, and for an agent that takes a key of its
  /// own the field for it, on this computer and from the depot alike
  /// (GitHub #199).
  Widget _body(
    BuildContext context,
    AgentDepot? depot, {
    required bool fromDepot,
  }) {
    if (depot == null) {
      return const SizedBox.shrink();
    }
    final Widget? install = fromDepot
        ? _DepotInstall(view: view, depot: depot)
        : null;
    if (!depot.takesOwnKey) {
      return install ?? const SizedBox.shrink();
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        if (install != null) ...<Widget>[
          install,
          SizedBox(height: HTheme.of(context).spacing.x4),
        ],
        AgentKeyField(entry: depot),
      ],
    );
  }
}

class _DepotInstall extends ConsumerWidget {
  const _DepotInstall({required this.view, required this.depot});

  final SetupView view;
  final AgentDepot depot;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final AgentSetupNotifier setup = ref.read(agentSetupProvider.notifier);
    final bool busy = view.setup.busy;
    final AgentMaintenance? run = depot.maintenance;
    final bool ownRun =
        run != null &&
        (run.task == AgentRunTask.install || run.task == AgentRunTask.login);
    final bool running = ownRun && run.running;
    final bool failed = ownRun && run.state == AgentRunState.failed;
    final bool installNext = depot.actions.install;
    final AgentSignIn? signIn = depot.signIn;
    // Eine Anmeldung mit Abo, die bald abläuft, lässt sich erneuern
    // (GitHub #191).
    final bool renew = signIn != null && (signIn.expiring || signIn.expired);
    final bool loginNext =
        !installNext && depot.actions.login && (!depot.needsNoSignIn || renew);
    if (!depot.depotSupported) {
      return Text(
        l10n.agentSetupInstallNoRecipe(view.agentName),
        style: tokens.typography.ui13.tinted(tokens.colors.fg1),
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        SetupFact(
          label: l10n.settingsAgentsVersion,
          value: Text(
            depot.installed
                ? depot.version
                // Dieselbe Form wie in Schritt 1 und unter „Anpassen…" (#189).
                : l10n.agentSetupSourceNotInstalled,
            key: const Key('agent-setup-install-version'),
            style: depot.installed
                ? tokens.typography.mono12.tinted(tokens.colors.fg0)
                : tokens.typography.ui13.tinted(tokens.colors.fg1),
          ),
        ),
        // Woran die Installation hängt, schon vor ihr (GitHub #202): eine
        // Prüfung des Hintergrunddienstes oder das Skript des Anbieters.
        if (depot.installAnchor != AgentInstallAnchor.unknown)
          SetupFact(
            label: l10n.installAnchorLabel,
            value: InstallAnchorText(anchor: depot.installAnchor),
          ),
        // Mit API-Schlüssel gibt es keine Anmeldung zu speichern; „Nicht
        // angemeldet" daneben widerspräche der Zeile der Anmeldeform, die
        // dann an ihrer Stelle steht (GitHub #198).
        if (depot.loginFlow != AgentLoginFlow.apiKey || depot.needsNoSignIn)
          SetupFact(
            label: l10n.settingsAgentsLogin,
            value: signIn == null
                ? Text(
                    depot.loggedIn
                        ? l10n.settingsAgentsLoggedIn
                        : depot.usesModelServer
                        ? l10n.settingsAgentsUsesModelServer
                        : depot.usesStoredKey
                        ? l10n.settingsAgentsUsesStoredKey
                        : l10n.settingsAgentsLoggedOut,
                    key: const Key('agent-setup-install-login'),
                    style: tokens.typography.ui13.tinted(
                      depot.needsNoSignIn
                          ? tokens.colors.fg0
                          : tokens.colors.fg1,
                    ),
                  )
                : _SignInState(signIn: signIn),
          ),
        // Wie die Anmeldung geht, nur solange eine fehlt.
        if (!depot.needsNoSignIn)
          if (signInForm(
                l10n,
                depot.loginFlow,
                subscription: depot.capabilities?.tokenSignIn ?? false,
              )
              case (final String form, final String hint))
            SetupFact(
              label: l10n.agentSetupSignInForm,
              value: Column(
                key: ValueKey<String>(
                  'agent-setup-signin-form-${depot.loginFlow.name}',
                ),
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    form,
                    style: tokens.typography.ui13.tinted(tokens.colors.fg0),
                  ),
                  SizedBox(height: tokens.spacing.x1),
                  Text(
                    hint,
                    style: tokens.typography.ui12.tinted(tokens.colors.fg2),
                  ),
                ],
              ),
            ),
        for (final Diagnostic found in depot.diagnostics)
          // Nicht installiert sagt schon die Zeile der Version; was die
          // Fehlkarte nennt, steht nicht ein zweites Mal da (#189).
          if (!(saysNotInstalled(found) && !depot.installed) &&
              !(failed &&
                  run.diagnostics.any(
                    (Diagnostic d) => d.code == found.code,
                  ))) ...<Widget>[
            SizedBox(height: tokens.spacing.x2),
            AgentFinding(diagnostic: found),
          ],
        if (failed) ...<Widget>[
          SizedBox(height: tokens.spacing.x3),
          InstallFailure(
            agent: depot.agent,
            agentName: view.agentName,
            run: run,
            onRetry: busy
                ? null
                : () => unawaited(
                    setup.maintain(
                      run.task == AgentRunTask.login
                          ? AgentsOp.login(depot.agent)
                          : AgentsOp.install(depot.agent),
                      clears: installCodes,
                    ),
                  ),
          ),
        ] else if (ownRun) ...<Widget>[
          SizedBox(height: tokens.spacing.x3),
          AgentRunPanel(
            entry: depot,
            run: run,
            busy: busy,
            onSend: (AgentsOp op) async {
              await setup.maintain(op);
              return ref.read(agentSetupProvider)?.refusal == null;
            },
            onOpenSession: run.sandboxId.isEmpty ? null : view.onOpenSession,
          ),
        ],
        if (!running && !failed && (installNext || loginNext)) ...<Widget>[
          SizedBox(height: tokens.spacing.x4),
          // Der Knopf vorn, der Satz zu ihm darunter: neben dem Knopf
          // bräche er in einer schmalen Spalte in viele Zeilen.
          Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              HButton(
                key: Key(
                  installNext ? 'agent-setup-install' : 'agent-setup-login',
                ),
                variant: installNext
                    ? HButtonVariant.primary
                    : HButtonVariant.secondary,
                onPressed: busy
                    ? null
                    : () => unawaited(
                        setup.maintain(
                          installNext
                              ? AgentsOp.install(depot.agent)
                              : AgentsOp.login(depot.agent),
                          clears: installCodes,
                        ),
                      ),
                child: Text(
                  installNext
                      ? l10n.agentSetupInstallInstall(view.agentName)
                      : l10n.agentSetupInstallSignIn,
                ),
              ),
              SizedBox(height: tokens.spacing.x2),
              Text(
                installNext
                    ? l10n.agentSetupInstallInstallHint
                    : l10n.agentSetupInstallSignInHint,
                style: tokens.typography.ui12.tinted(tokens.colors.fg2),
              ),
            ],
          ),
        ],
        if (running) ...<Widget>[
          SizedBox(height: tokens.spacing.x2),
          Text(
            l10n.agentSetupRunSurvives,
            key: const Key('agent-setup-run-survives'),
            style: tokens.typography.ui12.tinted(tokens.colors.fg2),
          ),
        ],
      ],
    );
  }
}

/// The state of a stored sign-in with a subscription (GitHub #191): until
/// when it holds, and as quiet lines whether it runs out soon or something
/// else goes first. Never the token, which the app never gets.
class _SignInState extends StatelessWidget {
  const _SignInState({required this.signIn});

  final AgentSignIn signIn;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String? note = signIn.expired
        ? l10n.agentSetupSubscriptionExpired(signIn.validUntil)
        : signIn.expiring
        ? l10n.agentSetupSubscriptionExpiring(signIn.validUntil)
        : null;
    return Column(
      key: const Key('agent-setup-install-login'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Text(
          signIn.subscription
              ? l10n.agentSetupSignedInSubscription(signIn.validUntil)
              : l10n.settingsAgentsLoggedIn,
          key: const Key('agent-setup-install-signin-state'),
          style: tokens.typography.ui13.tinted(tokens.colors.fg0),
        ),
        if (note != null) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          Text(
            note,
            key: const Key('agent-setup-install-signin-expiring'),
            style: tokens.typography.ui12.tinted(tokens.colors.fg2),
          ),
        ],
        if (!signIn.used && signIn.usedInstead.isNotEmpty) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          Text(
            l10n.agentSetupSubscriptionNotUsed(signIn.usedInstead),
            key: const Key('agent-setup-install-signin-not-used'),
            style: tokens.typography.ui12.tinted(tokens.colors.fg2),
          ),
        ],
      ],
    );
  }
}

/// The name and the sentence of the sign-in form [flow], or null for
/// [AgentLoginFlow.unknown]: then the step shows no such row. With
/// [subscription] the sign-in ends in a token the background service keeps
/// (GitHub #191), and the row says so.
(String, String)? signInForm(
  AppLocalizations l10n,
  AgentLoginFlow flow, {
  bool subscription = false,
}) => subscription && flow != AgentLoginFlow.unknown
    ? (
        l10n.agentSetupSignInFormSubscription,
        l10n.agentSetupSignInFormSubscriptionHint,
      )
    : switch (flow) {
        AgentLoginFlow.pastedCode => (
          l10n.agentSetupSignInFormPastedCode,
          l10n.agentSetupSignInFormPastedCodeHint,
        ),
        AgentLoginFlow.deviceCode => (
          l10n.agentSetupSignInFormDeviceCode,
          l10n.agentSetupSignInFormDeviceCodeHint,
        ),
        AgentLoginFlow.apiKey => (
          l10n.agentSetupSignInFormApiKey,
          l10n.agentSetupSignInFormApiKeyHint,
        ),
        AgentLoginFlow.terminalPrompt => (
          l10n.agentSetupSignInFormTerminal,
          l10n.agentSetupSignInFormTerminalHint,
        ),
        AgentLoginFlow.unknown => null,
      };
