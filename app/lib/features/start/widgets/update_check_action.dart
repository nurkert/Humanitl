/// The quiet "Check for updates" at the foot of the start window's rail
/// (GitHub #204).
///
/// Humanitl sends no request of its own until a person switches it on, so a
/// fresh installation never asks GitHub by itself (`update.check` is off by
/// default). Until the onboarding asks the question once (GitHub #190), this
/// action stands in for it: it shows while `update.check` is off and nobody
/// has set the key, asks once when clicked (`Update(Check)` with `force`),
/// says what the daemon answered, and switches nothing on. A newer release
/// then appears in the status bar with its Update button as usual.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/config_providers.dart';
import '../../../core/ipc/daemon_client.dart';
import '../../../core/ipc/update_status.dart';
import '../../../core/ui/hover_label.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import 'start_page.dart';

/// True while the action belongs on the screen: the configuration is known,
/// `update.check` is off, and no level of the configuration set it, so the
/// question has never been answered.
bool updateCheckUnanswered(ConfigValues? config) =>
    config != null &&
    !config.updateCheck &&
    !config.isSet(FormKeys.updateCheck);

/// The action and, after a click, the daemon's answer beneath it.
class StartUpdateCheck extends ConsumerStatefulWidget {
  /// Creates the action.
  const StartUpdateCheck({super.key});

  @override
  ConsumerState<StartUpdateCheck> createState() => _StartUpdateCheckState();
}

class _StartUpdateCheckState extends ConsumerState<StartUpdateCheck> {
  bool _checking = false;

  /// The answer of the last check, or null.
  UpdateStatus? _status;

  /// The finding of the last check when it failed, or null; put into words
  /// in [build], so a change of the interface language reaches it.
  Diagnostic? _failure;

  Future<void> _check() async {
    setState(() {
      _checking = true;
      _status = null;
      _failure = null;
    });
    UpdateStatus? status;
    Diagnostic? failure;
    try {
      status = await ref.read(updateStatusProvider.notifier).check(force: true);
    } on DaemonException catch (error) {
      failure = error.diagnostic;
    }
    if (mounted) {
      setState(() {
        _checking = false;
        _status = status;
        _failure = failure;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final ConfigValues? config = ref.watch(configProvider).value;
    // Ohne lebende Verbindung kann niemand fragen (#149), und eine
    // beantwortete Frage braucht die Aktion nicht mehr.
    if (!startLive(ref) || !updateCheckUnanswered(config)) {
      return const SizedBox.shrink();
    }
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final UpdateStatus? status = _status;
    final Diagnostic? failure = _failure;
    final String? result = _checking
        ? l10n.startUpdateChecking
        : failure != null
        ? l10n.startUpdateFailed(DiagnosticL10n.resolve(failure, l10n).cause)
        : status == null
        ? null
        : status.available
        ? l10n.startUpdateAvailable(status.latestVersion)
        : l10n.startUpdateUpToDate(status.currentVersion);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        HoverLabel(
          label: l10n.startUpdateCheckHint,
          child: Align(
            alignment: Alignment.centerLeft,
            child: HButton(
              key: const Key('start-update-check'),
              variant: HButtonVariant.ghost,
              onPressed: _checking ? null : () => unawaited(_check()),
              child: Text(
                l10n.startUpdateCheck,
                style: tokens.typography.ui12.tinted(tokens.colors.fg1),
              ),
            ),
          ),
        ),
        if (result != null)
          Padding(
            // Unter der Beschriftung des Knopfs, nicht unter seinem Rand:
            // Innenabstand des kleinen Knopfs samt Fokusring.
            padding: EdgeInsets.only(
              left: tokens.spacing.x3,
              top: tokens.spacing.x1,
            ),
            child: Text(
              result,
              key: const Key('start-update-result'),
              style: tokens.typography.ui11.tinted(
                failure != null ? tokens.stateText.error : tokens.colors.fg2,
              ),
            ),
          ),
      ],
    );
  }
}
