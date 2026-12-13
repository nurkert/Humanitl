// Goldens der drei Karten der Isolationsstufen (GitHub #156): auf dem
// Erststart-Bildschirm unter „Anpassen…", wo sie wählen, und im Reiter
// „Isolation", wo sie nur zeigen und die Stufe der laufenden Sitzung
// markieren. Gespielt wird Linux auf x86-64 ohne `/dev/kvm`: die
// Kernel-Richtlinie gibt es hier nicht, die Namensräume sind verfügbar, der
// eigene Kernel sagt in einer ruhigen Zeile warum nicht, mit seinem Fix. In
// den vier Varianten aus `support/golden_variants.dart`.
//
// Erneuern mit `make goldens-update`.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/features/start/providers/first_start.dart';
import 'package:humanitl/features/start/start_screen.dart';

import '../features/sandbox/harness.dart';
import '../harness/fixed_now.dart';
import '../harness/fresh_machine.dart';
import 'support/golden_variants.dart';

/// Das zweite Backend der Namensräume aus der Liste des Fakes.
final SandboxBackendInfo _engine =
    FakeSandboxBackends.defaultSandboxBackends.backends[1];

/// Linux auf x86-64 ohne `/dev/kvm`, wie `SandboxBackends` es meldet.
final SandboxBackendList _withoutKvm = SandboxBackendList(
  minIsolation: IsolationLevel.policy,
  autoBackend: DoctorCheckId.sandboxTool,
  backends: <SandboxBackendInfo>[
    SandboxBackendInfo(
      name: DoctorCheckId.sandboxTool,
      isolation: IsolationLevel.namespaces,
      available: true,
      selected: true,
    ),
    // Die Container-Engine, wie der Fake sie meldet.
    _engine,
    FakeSandboxBackends.kernelBackendUnavailable,
  ],
);

/// Der Erststart-Bildschirm, wie der Notifier ihn hielte, fest.
class _FixedFirstStart extends FirstStartNotifier {
  _FixedFirstStart(this._state);

  final FirstStart _state;

  @override
  FirstStart? build() => _state;
}

/// Der Vorschlag des neuen Rechners mit Claude Code installiert und dem
/// eigenen Kernel nicht verfügbar, wie der Daemon ihn ohne `/dev/kvm`
/// schickt.
StartProposal _proposal() {
  final StartProposal fresh = freshProposal(claudeFound: true);
  return StartProposal(
    path: fresh.path,
    displayName: fresh.displayName,
    defaultsLine:
        'Defaults: Claude Code on this computer · Working copy · '
        'Namespaces (shared kernel) · ask in the app · no saved model server · profile '
        'default',
    fields: <ProposalField>[
      for (final ProposalField field in fresh.fields)
        if (field.id == 'agent')
          ProposalField(id: field.id, value: 'claude', options: field.options)
        else if (field.id == 'isolation')
          ProposalField(
            id: field.id,
            value: field.value,
            options: <ProposalOption>[
              for (final ProposalOption option in field.options)
                if (option.value == 'kernel')
                  const ProposalOption(
                    value: 'kernel',
                    label: 'Own kernel',
                    available: false,
                    reasons: <Diagnostic>[
                      FakeSandboxBackends.kernelPrerequisiteMissing,
                    ],
                  )
                else
                  option,
            ],
          )
        else
          field,
    ],
  );
}

Widget _firstStart(GoldenVariant variant) {
  final FakeDaemonClient client = FakeDaemonClient()
    ..projects = const <ProjectEntry>[]
    ..sandboxBackendList = _withoutKvm;
  return goldenFrame(
    variant: variant,
    background: variant.tokens.colors.bg0,
    overrides: <Override>[
      daemonClientProvider.overrideWithValue(client),
      nowProvider.overrideWith(() => FixedNow(DateTime.utc(2026, 12, 12))),
      firstStartProvider.overrideWith(
        () => _FixedFirstStart(
          FirstStart(path: freshPath, proposal: _proposal()),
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

/// Eine laufende Sitzung mit den Namensräumen, ohne `/dev/kvm`.
SandboxTestClient _running() {
  final SandboxTestClient client = checkedClient(isolationGreenChecks);
  client
    ..sandboxBackendList = _withoutKvm
    ..sandbox = client.sandbox.copyWith(
      backend: DoctorCheckId.sandboxTool,
      isolationLevel: IsolationLevel.namespaces,
    );
  return client;
}

/// Anpassen aufklappen, sobald das Fenster steht.
Future<void> _customize(WidgetTester tester) async {
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const Key('first-start-customize')));
  await tester.pumpAndSettle();
}

/// Der Reiter „Isolation", sobald der Bildschirm steht.
Future<void> _openIsolation(WidgetTester tester) async {
  await tester.pump();
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 900));
  await tester.tap(find.byKey(const Key('sandbox-tab-isolation')));
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 900));
}

void main() {
  goldenVariants(
    'isolation_cards_first_start',
    constraints: const BoxConstraints.tightFor(width: 1000, height: 1100),
    pumpBeforeTest: _customize,
    builder: _firstStart,
  );

  goldenVariants(
    'isolation_cards_tab',
    constraints: const BoxConstraints.tightFor(width: 1280, height: 1800),
    pumpBeforeTest: _openIsolation,
    builder: (GoldenVariant variant) => sandboxUnderTest(
      client: _running(),
      mode: variant.mode,
      locale: variant.locale,
    ),
  );
}
