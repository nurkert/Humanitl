// Golden des Startfensters mit einer laufenden Sitzung, in der zwei Anfragen
// auf eine Entscheidung warten (GitHub #327): das Abzeichen in der Zeile und
// „Entscheiden" an der Stelle von „Wieder öffnen". Die Zahl kommt aus dem
// Strom `Sessions`, den die Shell in `liveSessionsProvider` schreibt; hier
// steht sie fest. Je in den vier Varianten aus `support/golden_variants.dart`.
//
// Erneuern mit `make goldens-update`.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ipc/live_sessions_feed.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/features/start/start_screen.dart';

import '../harness/fixed_now.dart';
import 'support/golden_variants.dart';

final DateTime _now = DateTime.utc(2026, 12, 23, 12);

ProjectEntry _project(
  String id,
  String name, {
  Duration ago = const Duration(hours: 2),
  bool running = false,
}) => ProjectEntry(
  projectId: id,
  path: '/home/dev/$name',
  displayName: name,
  lastStarted: _now.subtract(ago),
  lastAgent: 'claude',
  runs: 3,
  running: running,
  sessionId: running ? 'session-$id' : '',
  terminalClients: running ? 1 : 0,
);

/// The stream as it stands: one session in `api` with two waiting requests.
class _Held extends LiveSessionsFeed {
  @override
  LiveSessions build() => const LiveSessions(
    current: true,
    sessions: <LiveSession>[
      LiveSession(
        sessionId: 'session-p-api',
        projectId: 'p-api',
        projectDir: '/home/dev/api',
        terminalClients: 1,
        held: 2,
      ),
    ],
  );
}

Widget _window(GoldenVariant variant) {
  final FakeDaemonClient client = FakeDaemonClient()
    ..projects = <ProjectEntry>[
      _project('p-api', 'api', ago: const Duration(minutes: 5), running: true),
      _project('p-web', 'web', ago: const Duration(days: 2)),
    ];
  return goldenFrame(
    variant: variant,
    background: variant.tokens.colors.bg0,
    overrides: <Override>[
      daemonClientProvider.overrideWithValue(client),
      nowProvider.overrideWith(() => FixedNow(_now)),
      linkLiveProvider.overrideWithValue(true),
      liveSessionsProvider.overrideWith(_Held.new),
    ],
    child: StartScreen(
      settings: const SizedBox.shrink(),
      cloudConfirm: (
        CloudInference cloud,
        VoidCallback cancel,
        VoidCallback confirm,
      ) => const SizedBox.shrink(),
    ),
  );
}

void main() {
  goldenVariants(
    'start_window_held',
    constraints: const BoxConstraints.tightFor(width: 1280, height: 560),
    builder: _window,
  );
}
