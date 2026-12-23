/// The window while no background service has answered (GitHub #317): the
/// welcome on a new computer, the setup overview on every other.
///
/// The overview also stays for the moment after the service came up, until
/// its four steps are checked: then it goes by itself, without a click, and
/// only a step that blocks a session holds it, with a way past it.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/connection.dart';
import '../../../core/ipc/onboarding_provider.dart';
import '../../onboarding/cold_welcome.dart';
import '../providers/setup_state.dart';
import 'setup_host.dart';

/// How long the four checked steps stay in sight.
const Duration overviewLinger = Duration(milliseconds: 600);

/// Whether the overview stands in the window.
final NotifierProvider<OverviewShown, bool> overviewShownProvider =
    NotifierProvider<OverviewShown, bool>(OverviewShown.new);

/// The notifier behind [overviewShownProvider].
class OverviewShown extends Notifier<bool> {
  @override
  bool build() => false;

  /// The overview came up.
  void show() => state = true;

  /// The start window or the flow takes over.
  void leave() => state = false;
}

/// Keeps the overview, with what somebody typed in it, while the service comes
/// up and the window around it changes.
const GlobalObjectKey setupOverviewKey = GlobalObjectKey('setup-overview');

/// The welcome or the overview, for a start whose connection failed with
/// [diagnostic].
class ColdStart extends ConsumerWidget {
  /// Creates the window.
  const ColdStart({required this.diagnostic, super.key});

  /// Why the service does not answer.
  final Diagnostic diagnostic;

  @override
  Widget build(BuildContext context, WidgetRef ref) =>
      !ref.watch(knownComputerProvider) &&
          diagnostic.fix is FixActionInstallService
      ? const ColdWelcome()
      : const SetupOverview(key: setupOverviewKey);
}

/// The four steps over the whole window.
class SetupOverview extends ConsumerStatefulWidget {
  /// Creates the overview.
  const SetupOverview({super.key});

  @override
  ConsumerState<SetupOverview> createState() => _SetupOverviewState();
}

class _SetupOverviewState extends ConsumerState<SetupOverview> {
  Timer? _linger;

  @override
  void initState() {
    super.initState();
    unawaited(
      Future<void>.microtask(() {
        if (mounted) {
          ref.read(overviewShownProvider.notifier).show();
        }
      }),
    );
  }

  @override
  void dispose() {
    _linger?.cancel();
    super.dispose();
  }

  void _leaveAfter(Duration pause) => _linger ??= Timer(
    pause,
    () => ref.read(overviewShownProvider.notifier).leave(),
  );

  @override
  Widget build(BuildContext context) {
    final bool live = ref.watch(linkLiveProvider);
    final bool holds = ref.watch(setupStateProvider).holdsStart;
    final OnboardingStatus? answer = live
        ? ref.watch(onboardingStatusProvider).value
        : null;
    if (answer != null && answer.finished == null) {
      _linger?.cancel();
      _linger = null;
      _leaveAfter(Duration.zero);
    } else if (live && !holds) {
      _leaveAfter(overviewLinger);
    } else {
      _linger?.cancel();
      _linger = null;
    }
    return SetupHost(
      window: true,
      // Steht, sobald der Dienst antwortet: Er käme und ginge sonst mit jeder
      // Prüfung, die einen Augenblick dauert.
      onLeave: live ? ref.read(overviewShownProvider.notifier).leave : null,
    );
  }
}
