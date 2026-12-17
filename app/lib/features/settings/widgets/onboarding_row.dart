/// "Run setup again" (GitHub #234): the first-run flow once more.
///
/// The button sends `Onboarding(reset)`, which only forgets that the flow
/// ran and changes no setting (#231). The state of the flow is read again
/// afterwards, and the start window shows the flow in its place; in the
/// settings of a session it shows the next time the start window does.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/client_providers.dart';
import '../../../core/ipc/daemon_client.dart';
import '../../../core/ipc/onboarding_provider.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../registry/setting_entry.dart';
import 'setting_row.dart';

/// The row with "Run setup again".
class OnboardingRow extends ConsumerStatefulWidget {
  /// Creates the row.
  const OnboardingRow({super.key});

  @override
  ConsumerState<OnboardingRow> createState() => _OnboardingRowState();
}

class _OnboardingRowState extends ConsumerState<OnboardingRow> {
  bool _busy = false;
  bool _done = false;
  Diagnostic? _refusal;

  Future<void> _reset() async {
    setState(() {
      _busy = true;
      _done = false;
      _refusal = null;
    });
    Diagnostic? refusal;
    try {
      await ref
          .read(daemonClientProvider)
          .onboarding(const OnboardingOp.reset());
    } on DaemonException catch (error) {
      refusal = error.diagnostic;
    }
    if (!mounted) {
      return;
    }
    if (refusal == null) {
      ref.read(onboardingDeferredProvider.notifier).clear();
      ref.invalidate(onboardingStatusProvider);
    }
    setState(() {
      _busy = false;
      _done = refusal == null;
      _refusal = refusal;
    });
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final Diagnostic? refusal = _refusal;
    return SettingRow(
      settingId: SettingIds.onboarding,
      refusal: refusal,
      refusalKey: const Key('settings-onboarding-refusal'),
      status: <Widget>[
        if (_done)
          Text(
            l10n.settingsOnboardingAgainDone,
            key: const Key('settings-onboarding-done'),
            style: tokens.typography.ui12.tinted(tokens.colors.fg1),
          ),
      ],
      child: HButton(
        key: const Key('settings-onboarding-again'),
        onPressed: _busy ? null : () => unawaited(_reset()),
        child: Text(l10n.settingsOnboardingAgain),
      ),
    );
  }
}
