/// The state of the first-run flow as `Onboarding` answers it (GitHub #231).
///
/// It lives in `core` because the flow (O.4), the settings ("Run setup
/// again") and the start of the app read the same state, and no feature
/// imports another one (ARCHITECTURE 5). Nothing is decided here: the
/// answer of the background service is the state.
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/domain.dart';
import 'client_providers.dart';
import 'config_providers.dart' show noConfigRetry;
import 'daemon_client.dart';

/// The state of the first-run flow, or null when the background service
/// has none to give: one before contract 1.70 answers `UNIMPLEMENTED` (the
/// client gives null) or `CONFIG_003`, and one that runs no sandbox answers
/// `IPC_006`. Then the app does not show the flow, and nothing is red.
/// Every other refusal stays an error.
///
/// Asked once per listener; whoever sends `finish` or `reset` invalidates it
/// (O.4), since both change the answer.
final FutureProvider<OnboardingStatus?> onboardingStatusProvider =
    FutureProvider.autoDispose<OnboardingStatus?>((Ref ref) async {
      final DaemonClient client = ref.watch(daemonClientProvider);
      try {
        return await client.onboarding(const OnboardingOp.status());
      } on DaemonException catch (error) {
        final String code = error.diagnostic.code;
        if (code == DiagnosticCodes.requestInvalid ||
            code == DiagnosticCodes.capabilityUnavailable) {
          return null;
        }
        rethrow;
      }
    }, retry: noConfigRetry);

/// True once the person left the first-run flow with "Continue without
/// setup" in this run of the app (GitHub #234): the start window shows
/// although `finished` is empty. Nothing is written; the flow comes back at
/// the next start of the app, and "Run setup again" shows it at once.
final NotifierProvider<OnboardingDeferred, bool> onboardingDeferredProvider =
    NotifierProvider<OnboardingDeferred, bool>(OnboardingDeferred.new);

/// The notifier behind [onboardingDeferredProvider].
class OnboardingDeferred extends Notifier<bool> {
  @override
  bool build() => false;

  /// The flow steps aside until the app starts again.
  void defer() => state = true;

  /// The flow may show again.
  void clear() => state = false;
}
