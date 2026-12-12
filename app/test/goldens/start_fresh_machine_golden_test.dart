// Goldens des Startfensters auf einem neuen Rechner (#189): kein Agent
// installiert, weder auf dem Rechner noch isoliert. Der Erststart ohne
// Agent, derselbe unter „Anpassen…", Schritt 1 mit der Quelle Rechner und
// mit gewählter isolierter Installation, Schritt 2 vor der Installation und
// nach einer gescheiterten. Keines zeigt für „nicht installiert" ein
// Abzeichen mit Code oder Schweregrad. Je bei 1000 und 1400 px Breite, in
// den vier Varianten aus `support/golden_variants.dart`.
//
// Erneuern mit `make goldens-update`.

import 'package:alchemist/alchemist.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/features/start/providers/agent_setup.dart';
import 'package:humanitl/features/start/providers/first_start.dart';
import 'package:humanitl/features/start/setup/setup_steps.dart';
import 'package:humanitl/features/start/start_screen.dart';

import '../harness/fixed_now.dart';
import '../harness/fresh_machine.dart';
import 'support/golden_variants.dart';

/// The first-start screen as the notifier would hold it, fixed.
class _FixedFirstStart extends FirstStartNotifier {
  _FixedFirstStart(this._state);

  final FirstStart _state;

  @override
  FirstStart? build() => _state;
}

/// The setup as the notifier would hold it, fixed.
class _FixedSetup extends AgentSetupNotifier {
  _FixedSetup(this._state);

  final AgentSetup _state;

  @override
  AgentSetup? build() => _state;
}

Widget _window(
  GoldenVariant variant, {
  required AgentDepot depot,
  FirstStart? firstStart,
  SetupStepId? step,
}) {
  final FakeDaemonClient client = FakeDaemonClient()
    ..projects = const <ProjectEntry>[]
    ..agentsWithLogin = <String>{'opencode'}
    ..agentsStatus = AgentsStatus(agents: <AgentDepot>[depot]);
  return goldenFrame(
    variant: variant,
    background: variant.tokens.colors.bg0,
    overrides: <Override>[
      daemonClientProvider.overrideWithValue(client),
      nowProvider.overrideWith(() => FixedNow(DateTime.utc(2026, 12, 12))),
      if (firstStart != null)
        firstStartProvider.overrideWith(() => _FixedFirstStart(firstStart)),
      if (step != null)
        agentSetupProvider.overrideWith(
          () => _FixedSetup(
            AgentSetup(
              target: const AgentSetupTarget(
                path: freshPath,
                displayName: 'shop',
                agent: 'opencode',
              ),
              step: step,
              proposal: freshProposal(source: depot.source),
              servers: const SavedServers(servers: <SavedServer>[]),
              loading: false,
            ),
          ),
        ),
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

/// Taps [key] once the window settled, then lets it settle again.
PumpAction _tapping(String key) => (WidgetTester tester) async {
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(Key(key)));
  await tester.pumpAndSettle();
};

final FirstStart _firstStart = FirstStart(
  path: freshPath,
  proposal: freshProposal(),
);

BoxConstraints _screen(double width) =>
    BoxConstraints.tightFor(width: width, height: 760);

BoxConstraints _tall(double width) =>
    BoxConstraints.tightFor(width: width, height: 1100);

Widget _first(GoldenVariant variant) =>
    _window(variant, depot: freshOpencode(), firstStart: _firstStart);

Widget _source(GoldenVariant variant) =>
    _window(variant, depot: freshOpencode(), step: SetupStepId.source);

Widget _install(GoldenVariant variant) => _window(
  variant,
  depot: freshOpencode(source: AgentSource.depot),
  step: SetupStepId.install,
);

Widget _failed(GoldenVariant variant) => _window(
  variant,
  depot: freshOpencode(source: AgentSource.depot, run: freshFailedInstall),
  step: SetupStepId.install,
);

void main() {
  // Die Namen stehen ausgeschrieben: der Meta-Test liest sie aus dem
  // Quelltext (`golden_variants_complete_test.dart`).
  goldenVariants(
    'start_fresh_first_start_1000',
    constraints: _screen(1000),
    builder: _first,
  );
  goldenVariants(
    'start_fresh_first_start_1400',
    constraints: _screen(1400),
    builder: _first,
  );
  goldenVariants(
    'start_fresh_customize_1000',
    constraints: _tall(1000),
    pumpBeforeTest: _tapping('first-start-customize'),
    builder: _first,
  );
  goldenVariants(
    'start_fresh_customize_1400',
    constraints: _tall(1400),
    pumpBeforeTest: _tapping('first-start-customize'),
    builder: _first,
  );
  goldenVariants(
    'start_fresh_source_host_1000',
    constraints: _screen(1000),
    builder: _source,
  );
  goldenVariants(
    'start_fresh_source_host_1400',
    constraints: _screen(1400),
    builder: _source,
  );
  goldenVariants(
    'start_fresh_source_depot_1000',
    constraints: _screen(1000),
    pumpBeforeTest: _tapping('agent-setup-source-depot'),
    builder: _source,
  );
  goldenVariants(
    'start_fresh_source_depot_1400',
    constraints: _screen(1400),
    pumpBeforeTest: _tapping('agent-setup-source-depot'),
    builder: _source,
  );
  goldenVariants(
    'start_fresh_install_1000',
    constraints: _screen(1000),
    builder: _install,
  );
  goldenVariants(
    'start_fresh_install_1400',
    constraints: _screen(1400),
    builder: _install,
  );
  goldenVariants(
    'start_fresh_install_failed_1000',
    constraints: _tall(1000),
    builder: _failed,
  );
  goldenVariants(
    'start_fresh_install_failed_1400',
    constraints: _tall(1400),
    builder: _failed,
  );
}
