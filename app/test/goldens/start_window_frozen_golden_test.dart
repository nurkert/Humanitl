// Goldens des Startfensters über einer eingefrorenen Verbindung (#149): das
// Banner der Shell über dem ganzen Startfenster, die Zeile „Letzter bekannter
// Stand" über den Listen, und jeder Knopf, der den Hintergrunddienst braucht,
// aus. Eine laufende Sitzung und zwei zuletzt genutzte Projekte, eines davon
// ohne Ordner. Je in den vier Varianten aus `support/golden_variants.dart`.
//
// Das Banner steht hier so über dem Startfenster, wie `ConnectionGate` es
// stellt; das Gate selbst braucht eine Verbindung, die erst steht und dann
// bricht, und das prüft `test/features/start/frozen_start_window_test.dart`.
//
// Erneuern mit `make goldens-update`.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_diagnostics.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/features/shell/widgets/frozen_banner.dart';
import 'package:humanitl/features/start/start_screen.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../harness/fixed_now.dart';
import 'support/golden_variants.dart';

final DateTime _now = DateTime.utc(2026, 11, 27, 12);

ProjectEntry _project(
  String id,
  String name, {
  Duration ago = const Duration(hours: 2),
  bool running = false,
  bool missing = false,
}) => ProjectEntry(
  projectId: id,
  path: '/home/dev/$name',
  displayName: name,
  lastStarted: _now.subtract(ago),
  lastAgent: 'claude',
  runs: 3,
  running: running,
  sessionId: running ? 'session-$id' : '',
  missing: missing,
  terminalClients: running ? 1 : 0,
);

Widget _window(GoldenVariant variant) {
  final FakeDaemonClient client = FakeDaemonClient()
    ..projects = <ProjectEntry>[
      _project('p-api', 'api', ago: const Duration(minutes: 5), running: true),
      _project('p-gone', 'gone', ago: const Duration(hours: 3), missing: true),
      _project('p-web', 'web', ago: const Duration(days: 2)),
    ];
  return goldenFrame(
    variant: variant,
    background: variant.tokens.colors.bg0,
    overrides: <Override>[
      daemonClientProvider.overrideWithValue(client),
      nowProvider.overrideWith(() => FixedNow(_now)),
      // Eingefroren: Die Verbindung, die stand, antwortet nicht mehr.
      linkLiveProvider.overrideWithValue(false),
    ],
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Builder(
          builder: (BuildContext context) => FrozenBanner(
            consequence: context.l10n.startFrozenConsequence,
            diagnostic: ClientDiagnostics.daemonUnreachable(
              socketPath: '/run/user/1000/humanitl/daemon.sock',
            ),
            onReconnect: () {},
          ),
        ),
        Expanded(
          child: StartScreen(
            settings: const SizedBox.shrink(),
            cloudConfirm: (
              CloudInference cloud,
              VoidCallback cancel,
              VoidCallback confirm,
            ) => const SizedBox.shrink(),
          ),
        ),
      ],
    ),
  );
}

void main() {
  goldenVariants(
    'start_window_frozen',
    constraints: const BoxConstraints.tightFor(width: 1280, height: 720),
    builder: _window,
  );
}
