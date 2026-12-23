/// The first row: does the background service answer? (HUM-044)
///
/// This is the one row whose verdict does not come out of the daemon, and it
/// cannot: only a client knows whether it reaches one. The doctor says so
/// itself and sends its own `daemon` line as "not measured"
/// (`daemon/crates/ipc/src/server.rs`); the command line replaces that line
/// with what its own connection attempt found, and so does this row.
///
/// The row does not poll by itself. While the connection is down the shell
/// retries every two seconds (`core/ipc/connection.dart`), so
/// a service that starts in a terminal turns this row green without anybody
/// touching the window.
///
/// The line under the title counts those attempts (HUM-058, row 1). A red row
/// that stands still reads as a window that gave up; a number that grows says
/// the window is still asking, without a spinner for a wait nobody can
/// measure (`docs/UX.md` 2.11).
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/fix_control.dart';
import '../../../core/ui/service_start.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../providers/setup_provider.dart';
import '../setup_text.dart';
import 'setup_check_row.dart';

/// The daemon row.
class DaemonCheck extends StatelessWidget {
  /// Creates the row for [check].
  const DaemonCheck({
    required this.check,
    required this.onRetry,
    this.attempts = 0,
    this.reconnecting = false,
    this.start = const ServiceStart(),
    this.onStart,
    this.view = SetupStepView.focused,
    super.key,
  });

  /// Open or one line, in front or not (HUM-287).
  final SetupStepView view;

  /// What the row says.
  final SetupCheck check;

  /// How far the start of the service is (GitHub #317).
  final ServiceStart start;

  /// Starts the service, where the finding offers it.
  final VoidCallback? onStart;

  /// How many attempts failed so far; 0 hides the line.
  final int attempts;

  /// True while a connection that stood a moment ago is taken up again within
  /// its grace (HUM-385).
  ///
  /// A restart of the service takes the socket away for a second or two. The
  /// row then asks, says why it is asking, and offers nothing to install: the
  /// service was answering a moment ago. Once the grace is over, the finding
  /// of the connection stands here as before, with its remedy.
  final bool reconnecting;

  /// Tries the connection again, now.
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = context.l10n;
    final HTokens tokens = HTheme.of(context);
    final bool down = check.state != SetupCheckState.ok;
    // Bietet der Befund einen eigenen Knopf -- den Installer der Unit --,
    // ist der die eine Aktion dieses Schritts, und „Erneut verbinden" tritt
    // daneben zurück: zwei Primärknöpfe in einem Schritt sagen nicht, welcher
    // zuerst kommt (HUM-287).
    final bool fixIsPrimary = FixControl.offersButton(
      context,
      check.diagnostic?.fix,
    );
    if (check.diagnostic?.fix is FixActionInstallService && !reconnecting) {
      return _startable(tokens, l10n);
    }
    return SetupCheckRow(
      check: check,
      title: setupCheckTitle(l10n, SetupCheckKind.daemon),
      view: view,
      primaryFix: fixIsPrimary,
      body: down && reconnecting
          ? Text(
              l10n.setupDaemonReconnecting,
              key: const Key('setup-daemon-reconnecting'),
              style: tokens.typography.mono12.tinted(tokens.colors.fg1),
            )
          : down && attempts > 0
          ? Text(
              l10n.setupDaemonAttempts(attempts),
              key: const Key('setup-daemon-attempts'),
              style: tokens.typography.mono12.tinted(tokens.colors.fg1),
            )
          : null,
      actions: <Widget>[
        if (down)
          HButton(
            key: const Key('setup-daemon-retry'),
            variant: view.current && !fixIsPrimary
                ? HButtonVariant.primary
                : HButtonVariant.secondary,
            autofocus: view.current && !fixIsPrimary,
            onPressed: check.state == SetupCheckState.checking ? null : onRetry,
            child: Text(l10n.setupRetry),
          ),
      ],
      lineAction: down
          ? HButton(
              key: const Key('setup-daemon-retry'),
              size: HButtonSize.sm,
              onPressed: check.state == SetupCheckState.checking
                  ? null
                  : onRetry,
              child: Text(l10n.setupRetry),
            )
          : null,
    );
  }

  /// The step while the service is only not running: what the one button
  /// does, the button, and after a failed start its reason.
  Widget _startable(HTokens tokens, AppLocalizations l10n) {
    final Diagnostic? failure = start.failure;
    final String? tried = attempts > 0
        ? l10n.setupDaemonAttempts(attempts)
        : null;
    return SetupCheckRow(
      check: check,
      title: setupCheckTitle(l10n, SetupCheckKind.daemon),
      // Während des Starts blockiert nichts: Der Schritt ist unterwegs.
      view: start.running
          ? SetupStepView(
              open: true,
              current: view.current,
              calm: l10n.serviceStateStarting,
            )
          : view,
      about: true,
      body: failure != null
          ? ServiceStartFailure(
              failure: failure,
              also: <String>[
                if (check.diagnostic case final Diagnostic down
                    when down.why != failure.why)
                  down.why,
                ?tried,
              ],
            )
          : Text(
              l10n.serviceStartExplain,
              key: const Key('setup-service-explain'),
              style: tokens.typography.ui13.tinted(tokens.colors.fg1),
            ),
      actions: <Widget>[
        HButton(
          key: const Key('setup-service-start'),
          variant: HButtonVariant.primary,
          size: HButtonSize.md,
          autofocus: view.current,
          onPressed: start.running ? null : onStart,
          child: Text(
            start.running
                ? l10n.serviceStarting
                : failure == null
                ? l10n.serviceStart
                : l10n.serviceStartAgain,
          ),
        ),
      ],
      // Nach einem gescheiterten Start gibt es nur ein "Details", das der
      // Meldung; es trägt dann auch, wo der Dienst gesucht wurde.
      showDiagnostic: false,
      foldDiagnostic: failure == null,
      foldedLine: tried,
      foldedAction: const ServiceStartCommand(),
    );
  }
}
