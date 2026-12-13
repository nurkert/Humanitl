// Die drei Karten der Isolationsstufen im Reiter „Isolation" (GitHub #156):
// nur Anzeige, die Stufe der laufenden Sitzung markiert, und „Für dieses
// Projekt ändern…" bittet das Startfenster um die Startwahl des Projekts.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/project_request.dart';
import 'package:humanitl/features/sandbox/sandbox_screen.dart';

import 'harness.dart';

/// The status of a session whose minimum a company lock sets.
final Provider<IsolationStatus?> _companyFloor = Provider<IsolationStatus?>(
  (Ref ref) => const IsolationStatus(
    level: IsolationLevel.kernel,
    minLevel: IsolationLevel.kernel,
    minLevelSource: SettingLevel.company,
    minLevelSourceMark: '/etc/humanitl/policy.toml',
    floorMet: true,
  ),
);

Future<void> _openIsolation(WidgetTester tester) async {
  await tester.tap(find.byKey(const Key('sandbox-tab-isolation')));
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 600));
}

void main() {
  // Mutationsbeweis: `inUse: null` statt der Stufe der Sitzung lässt
  // „In use" fehlen; `changeChoice` ohne `change: true` lässt die letzte
  // Prüfung rot werden.
  testWidgets('the cards show the running level and the change asks the '
      'start window for the project choice', (WidgetTester tester) async {
    final SandboxTestClient client = runningClient()
      ..sandboxBackendList = const SandboxBackendList(
        minIsolation: IsolationLevel.policy,
        autoBackend: DoctorCheckId.sandboxTool,
        backends: <SandboxBackendInfo>[
          SandboxBackendInfo(
            name: DoctorCheckId.sandboxTool,
            isolation: IsolationLevel.namespaces,
            available: true,
            selected: true,
          ),
          FakeSandboxBackends.kernelBackendUnavailable,
        ],
      );
    client.sandbox = client.sandbox.copyWith(
      backend: DoctorCheckId.sandboxTool,
      isolationLevel: IsolationLevel.namespaces,
    );
    await pumpSandbox(tester, client: client, size: const Size(1280, 1400));
    await _openIsolation(tester);

    expect(find.byKey(const Key('sandbox-isolation-levels')), findsOne);
    expect(
      find.descendant(
        of: find.byKey(
          const ValueKey<String>('sandbox-isolation-level-namespaces-in-use'),
        ),
        matching: find.text('In use'),
      ),
      findsOne,
    );
    expect(
      find.byKey(
        const ValueKey<String>('sandbox-isolation-level-kernel-reason'),
      ),
      findsOne,
    );
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(find.byType(SandboxScreen)),
    );
    final String? project = client.sandbox.workDirHost;
    expect(project, isNotNull);
    await tester.tap(find.byKey(const Key('sandbox-isolation-change')));
    await tester.pump();
    final ProjectRequest? request = container.read(projectRequestProvider);
    expect(request?.path, project);
    expect(request?.change, isTrue);
  });

  // Mutationsbeweis: Minimum und Herkunft aus der Liste und der
  // Konfiguration statt aus dem Status der Sitzung lassen die Zeile mit der
  // Firma fehlen, und der Test ist rot.
  testWidgets('for a running session the minimum and its source come from '
      'the session status', (WidgetTester tester) async {
    final SandboxTestClient client = runningClient();
    client.sandbox = client.sandbox.copyWith(
      backend: FakeSandboxBackends.kernelBackendName,
      isolationLevel: IsolationLevel.kernel,
    );
    await pumpSandbox(
      tester,
      client: client,
      size: const Size(1280, 1400),
      wrap: (Widget _) => SandboxScreen(isolation: _companyFloor),
    );
    await _openIsolation(tester);

    expect(
      find.descendant(
        of: find.byKey(
          const ValueKey<String>('sandbox-isolation-level-kernel-in-use'),
        ),
        matching: find.text('In use'),
      ),
      findsOne,
    );
    final Text why = tester.widget<Text>(
      find.byKey(
        const ValueKey<String>(
          'sandbox-isolation-level-namespaces-minimum-source',
        ),
      ),
    );
    expect(why.data, contains('Company (locked)'));
    expect(why.data, contains('/etc/humanitl/policy.toml'));
    expect(why.data, contains('Own kernel'));
  });
}
