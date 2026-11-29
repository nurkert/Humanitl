// Goldens of the chip row above a session (#148, ADR-0026 point 2) in the
// four variants of `support/golden_variants.dart`, at 1280 and 800 px: a
// session with two waiting requests, a last block and changes, on a
// background service with a problem, and at 1280 px one request with twelve
// seconds left and a model server in the cloud. What the width cannot hold
// stands behind "+N". Renew with `make goldens-update`.

import 'package:flutter/widgets.dart';
// `Override` lebt in riverpod 3 im Nebeneingang `misc.dart`.
import 'package:flutter_riverpod/misc.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/features/shell/providers/session_status.dart';
import 'package:humanitl/features/shell/widgets/status_chips.dart';

import '../harness/fixed_now.dart';
import 'support/golden_variants.dart';

final DateTime _at = DateTime.utc(2026, 11, 29, 12);

/// A board that does not ask the background service.
class _FixedBoard extends SessionStatusNotifier {
  _FixedBoard(this.board);

  final SessionsBoard board;

  @override
  SessionsBoard build() => board;
}

/// The background service with a problem.
const DaemonStatus _problem = DaemonStatus(
  version: '0.0.0-fake',
  state: ServiceState.degraded,
  problems: <Diagnostic>[
    Diagnostic(
      code: 'LIMIT_006',
      severity: Severity.warning,
      why: 'the event buffer of the background service is full',
    ),
  ],
  sessions: 1,
  holds: 2,
);

List<Override> _overrides({
  required SessionStatus status,
  required DaemonStatus daemon,
}) {
  final ShownSession shown = ShownSession(status: status, receivedAt: _at);
  return <Override>[
    daemonClientProvider.overrideWithValue(FakeDaemonClient.empty()),
    linkLiveProvider.overrideWithValue(true),
    nowProvider.overrideWith(() => FixedNow(_at)),
    shownSessionProvider.overrideWithValue(shown),
    sessionStatusProvider.overrideWith(
      () => _FixedBoard(
        SessionsBoard(
          capable: true,
          sessions: <String, ShownSession>{shown.status.sessionId: shown},
          daemon: daemon,
        ),
      ),
    ),
  ];
}

Widget _row(GoldenVariant variant) => _frame(
  variant,
  status: FakeSessions.sessionWithHoldsStatus(_at),
  daemon: _problem,
);

/// One request with twelve seconds left, a model server in the cloud and a
/// last block, on a background service without a problem: the tones of
/// "soon" and "cloud" side by side.
Widget _tones(GoldenVariant variant) => _frame(
  variant,
  status: FakeSessions.sessionWithHoldsStatus(
    _at,
    holds: 1,
    secondsLeft: 12,
    reach: Reach.cloud,
  ),
  daemon: const DaemonStatus(
    version: '0.0.0-fake',
    state: ServiceState.running,
    sessions: 1,
    holds: 1,
  ),
);

Widget _frame(
  GoldenVariant variant, {
  required SessionStatus status,
  required DaemonStatus daemon,
}) => goldenFrame(
  variant: variant,
  background: variant.tokens.colors.bg0,
  overrides: _overrides(status: status, daemon: daemon),
  child: const Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: <Widget>[StatusChipRow()],
  ),
);

void main() {
  // Je ein Aufruf mit dem Namen als Literal: `golden_variants_complete_test`
  // liest die Namen aus dem Quelltext.
  goldenVariants(
    'status_chips_1280',
    constraints: const BoxConstraints.tightFor(width: 1280, height: 56),
    builder: _row,
  );

  goldenVariants(
    'status_chips_tones_1280',
    constraints: const BoxConstraints.tightFor(width: 1280, height: 56),
    builder: _tones,
  );

  goldenVariants(
    'status_chips_800',
    constraints: const BoxConstraints.tightFor(width: 800, height: 56),
    builder: _row,
  );
}
