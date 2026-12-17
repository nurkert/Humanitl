/// The view of the first-run flow from the answer of the background
/// service (GitHub #231). Only the conversion; which screen shows when is
/// wired in O.4.
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/domain/domain.dart';
import '../../core/ipc/config_providers.dart' show noConfigRetry;
import '../../core/ipc/onboarding_provider.dart';
import 'onboarding_status_view.dart';
import 'onboarding_view.dart';

/// The first screen of the flow with what the background service answered,
/// or null when it has no first-run state (a background service before
/// contract 1.70): then the flow does not show. A refusal is not retried;
/// the screen shows it.
final FutureProvider<OnboardingView?> onboardingViewProvider =
    FutureProvider.autoDispose<OnboardingView?>((Ref ref) async {
      final OnboardingStatus? status = await ref.watch(
        onboardingStatusProvider.future,
      );
      return status == null ? null : onboardingViewOf(status);
    }, retry: noConfigRetry);
