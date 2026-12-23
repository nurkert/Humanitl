// Vier Bildschirme mit den Schriften, die die App mitbringt (GitHub #318):
// Willkommen, das Startfenster, eine wartende Anfrage und ein Diff. Alle
// anderen Goldens zeichnen Text als Blöcke; nur diese zeigen, ob Schrift,
// Gewichte, Tabellenziffern und Umbrüche stimmen. Die Schriften kommen aus dem
// Repository, also sind die Bilder überall dieselben.
//
// Erneuern mit `make goldens-update`.

import 'package:alchemist/alchemist.dart';
import 'package:flutter/widgets.dart';
// `Override` lebt in riverpod 3 im Nebeneingang `misc.dart`.
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/features/start/start_screen.dart';

import '../harness/fixed_now.dart';
import '../harness/layout_fonts.dart';
import 'editor_golden_test.dart' show editor, settleEditor;
import 'intercept_golden_test.dart' show goldenDetails, screen;
import 'onboarding_golden_test.dart' show welcomeScreen;
import 'support/golden_variants.dart';

const BoxConstraints _window = BoxConstraints.tightFor(
  width: 1280,
  height: 800,
);

final DateTime _now = DateTime.utc(2026, 11, 27, 12);

ProjectEntry _project(String name, Duration ago, {bool running = false}) =>
    ProjectEntry(
      projectId: name,
      path: '/home/dev/$name',
      displayName: name,
      lastStarted: _now.subtract(ago),
      lastAgent: 'claude',
      runs: 3,
      running: running,
      sessionId: running ? 'session-$name' : '',
      terminalClients: running ? 1 : 0,
    );

Widget _startWindow(GoldenVariant variant) => goldenFrame(
  variant: variant,
  background: variant.tokens.colors.bg0,
  overrides: <Override>[
    daemonClientProvider.overrideWithValue(
      FakeDaemonClient()
        ..projects = <ProjectEntry>[
          _project('api', const Duration(minutes: 5), running: true),
          _project('web', const Duration(hours: 3)),
          _project('shop', const Duration(days: 2)),
        ],
    ),
    nowProvider.overrideWith(() => FixedNow(_now)),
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

Widget _waitingRequest(GoldenVariant variant) => screen(
  mode: variant.mode,
  details: goldenDetails(),
  language: variant.language,
);

void main() {
  setUpAll(loadLayoutFonts);

  AlchemistConfig.runWithConfig(
    config: const AlchemistConfig(
      platformGoldensConfig: PlatformGoldensConfig(enabled: false),
      ciGoldensConfig: CiGoldensConfig(obscureText: false),
    ),
    run: () {
      goldenVariants(
        'type_welcome',
        constraints: _window,
        builder: welcomeScreen,
      );
      goldenVariants(
        'type_start_window',
        constraints: _window,
        builder: _startWindow,
      );
      goldenVariants(
        'type_waiting_request',
        constraints: _window,
        builder: _waitingRequest,
      );
      goldenVariants(
        'type_diff',
        constraints: _window,
        pumpBeforeTest: settleEditor,
        builder: (GoldenVariant variant) => editor(variant, replaceAll: true),
      );
    },
  );
}
