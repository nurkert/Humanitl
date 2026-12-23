/// Starting the background service from the window (GitHub #317): one state
/// for the welcome of a new computer and for the setup overview.
///
/// Nothing here knows how a service is installed: [serviceInstallerProvider]
/// runs `humanitl daemon install`, and whether the service runs says the
/// connection.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../l10n/l10n.dart';
import '../domain/domain.dart';
import '../ipc/connection.dart';
import 'diagnostic_reason_text.dart';
import 'finding_details.dart';
import 'fix_control.dart';
import 'ui.dart';

/// How far the start is.
@immutable
class ServiceStart {
  /// Creates the state.
  const ServiceStart({this.running = false, this.failure});

  /// True from the click until the service answers or the start failed.
  final bool running;

  /// Why the last start failed.
  final Diagnostic? failure;

  @override
  bool operator ==(Object other) =>
      other is ServiceStart &&
      other.running == running &&
      other.failure == failure;

  @override
  int get hashCode => Object.hash(running, failure);
}

/// The start of the background service.
final NotifierProvider<ServiceStarter, ServiceStart> serviceStartProvider =
    NotifierProvider<ServiceStarter, ServiceStart>(ServiceStarter.new);

/// The notifier behind [serviceStartProvider].
class ServiceStarter extends Notifier<ServiceStart> {
  Timer? _patience;

  @override
  ServiceStart build() {
    ref.onDispose(() => _patience?.cancel());
    ref.listen<bool>(linkLiveProvider, (_, bool live) {
      if (live) {
        _patience?.cancel();
        state = const ServiceStart();
      }
    });
    return const ServiceStart();
  }

  /// Starts the service; a second call while one runs does nothing.
  Future<void> start() async {
    if (state.running) {
      return;
    }
    state = const ServiceStart(running: true);
    final Diagnostic? failure = await ref.read(serviceInstallerProvider)();
    if (!ref.mounted || !state.running) {
      return;
    }
    if (failure != null) {
      state = ServiceStart(failure: failure);
      return;
    }
    _patience = Timer(serviceAnswerWithin, () {
      state = ServiceStart(
        failure: switch (ref.read(connectionStateProvider)) {
          ConnectionFailed(:final Diagnostic diagnostic) => diagnostic,
          _ => const Diagnostic(
            code: DiagnosticCodes.daemonUnreachable,
            severity: Severity.error,
            why: '',
          ),
        },
      );
    });
    ref.read(connectionStateProvider.notifier).retry();
  }
}

/// That the start failed, why and what to do in plain words, and behind
/// "Details" the code, what the command wrote and the way by hand.
class ServiceStartFailure extends StatelessWidget {
  /// Creates the lines for [failure].
  const ServiceStartFailure({
    required this.failure,
    this.also = const <String>[],
    super.key,
  });

  /// What the command line reported.
  final Diagnostic failure;

  /// More lines for the details, such as where the service was looked for.
  final List<String> also;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final FixAction? fix = failure.fix;
    final (String reason, String cause) = _reason(l10n);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Semantics(
          liveRegion: true,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Text(
                l10n.serviceStartFailed,
                key: const Key('service-start-failed'),
                style: tokens.typography.ui13.medium.tinted(tokens.colors.fg0),
              ),
              for (final (String key, String line) in <(String, String)>[
                ('reason', reason),
                (
                  'next',
                  switch (fix) {
                    FixActionCopyCommand() => l10n.serviceStartNextCommand,
                    FixActionOpenUrl() => l10n.serviceStartNextPage,
                    _ => l10n.serviceStartNextAgain,
                  },
                ),
              ]) ...<Widget>[
                SizedBox(height: tokens.spacing.x1),
                Text(
                  line,
                  key: ValueKey<String>('service-start-$key'),
                  style: tokens.typography.ui13.tinted(tokens.colors.fg1),
                ),
              ],
            ],
          ),
        ),
        FindingDetails(
          diagnostic: failure,
          keyPrefix: 'service-start',
          subject: l10n.setupCheckDaemon,
          also: <String>[if (cause.isNotEmpty) cause, ...also],
          action: switch (fix) {
            FixActionCopyCommand() || FixActionOpenUrl() => _FixByHand(fix!),
            _ => const ServiceStartCommand(),
          },
        ),
      ],
    );
  }

  /// The reason in the person's language, and the longer cause for the
  /// details.
  ///
  /// [DiagnosticCodes.daemonUnreachable] only repeats that nothing answers.
  /// With a command to copy it is the installer that did not get through
  /// ([runInstallService]), without one the service that stayed silent.
  (String, String) _reason(AppLocalizations l10n) {
    if (failure.code == DiagnosticCodes.daemonUnreachable) {
      return (
        failure.fix is FixActionCopyCommand
            ? l10n.serviceStartReasonSetup
            : l10n.serviceStartReasonSilent,
        '',
      );
    }
    final DiagnosticReasonText text = DiagnosticReasonText.of(failure, l10n);
    return (l10n.serviceStartReason(text.title), text.cause);
  }
}

/// The command the start runs, ready to copy: before the click it says what
/// the click does, after a failure it is the way by hand.
class ServiceStartCommand extends StatelessWidget {
  /// Creates the command.
  const ServiceStartCommand({super.key});

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Text(
          context.l10n.serviceStartCommand,
          style: tokens.typography.ui12.tinted(tokens.colors.fg1),
        ),
        SizedBox(height: tokens.spacing.x1),
        _FixByHand(FixAction.copyCommand(command: installServiceLine)),
      ],
    );
  }
}

class _FixByHand extends StatelessWidget {
  const _FixByHand(this.fix);

  final FixAction fix;

  @override
  Widget build(BuildContext context) => FixControl(
    fix: fix,
    copyKey: const Key('service-start-copy'),
    reflow: true,
  );
}
