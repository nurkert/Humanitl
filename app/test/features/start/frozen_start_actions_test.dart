// Nichts im eingefrorenen Startfenster erreicht den Hintergrunddienst
// (#149, Review): Einstellungen, geführte Einrichtung, Erststart, die
// Bestätigung der Cloud-Inferenz, die Wiederholung der Liste und der offene
// Dialog des Aufräumens.
//
// Jeder Test zählt jeden Aufruf des Fakes, bevor der Fake prüft, ob er
// antworten kann: „null Aufrufe" heißt hier wirklich, dass keiner hinausging.
//
// Mutationsbeweise:
//
// - `requireLive` in `core/ipc/connection.dart` tut nichts: Die Tests, die
//   eine Handlung am Riegel vorbei über den Notifier auslösen
//   (`the_central_guard_refuses_what_gets_past_the_buttons`), werden rot.
// - `ReadOnlyArea` in `SettingsPanel` steht nicht auf `readOnly`:
//   `the_settings_stay_readable_and_write_nothing` wird rot.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/config_providers.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/daemon_client.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/features/start/providers/agent_setup.dart';
import 'package:humanitl/features/start/providers/cleanup.dart';
import 'package:humanitl/features/start/providers/first_start.dart';
import 'package:humanitl/features/start/providers/projects.dart';
import 'package:humanitl/features/start/start_screen.dart';

import '../../harness/app_harness.dart';
import '../../harness/fixed_now.dart';

final DateTime _now = DateTime.utc(2026, 11, 21, 12);

/// Ein Fake, der jeden Aufruf mitschreibt, der den Hintergrunddienst
/// erreichen würde.
class _Counting extends FakeDaemonClient {
  _Counting() {
    projects = <ProjectEntry>[
      ProjectEntry(
        projectId: 'p-web',
        path: '/home/dev/web',
        displayName: 'web',
        lastStarted: _now.subtract(const Duration(hours: 2)),
        lastAgent: 'claude',
        runs: 3,
        hasChoice: true,
      ),
    ];
  }

  final List<String> calls = <String>[];

  @override
  Future<void> setConfig(String key, String value, {String? expectedServer}) {
    calls.add('setConfig $key');
    return super.setConfig(key, value, expectedServer: expectedServer);
  }

  @override
  Future<SettingsCatalog> getSettingsCatalog({String language = ''}) {
    calls.add('catalog');
    return super.getSettingsCatalog(language: language);
  }

  @override
  Future<ConfigValues> getConfig() {
    calls.add('getConfig');
    return super.getConfig();
  }

  @override
  Future<StartProposal> projectsProposal({
    String? path,
    String? projectId,
    List<ChoiceValue> values = const <ChoiceValue>[],
  }) {
    calls.add('proposal');
    return super.projectsProposal(
      path: path,
      projectId: projectId,
      values: values,
    );
  }

  @override
  Future<ProjectEntry> projectsSaveChoice({
    String? projectId,
    String? path,
    required List<ChoiceValue> values,
  }) {
    calls.add('saveChoice');
    return super.projectsSaveChoice(
      projectId: projectId,
      path: path,
      values: values,
    );
  }

  @override
  Future<SavedServers> listLlmServers() {
    calls.add('listLlmServers');
    return super.listLlmServers();
  }

  @override
  Future<AgentsStatus> agents(AgentsOp op) {
    calls.add('agents ${op.kind.name}');
    return super.agents(op);
  }

  @override
  Future<LlmProbe> probeLlm(
    String endpoint, {
    Duration? timeout,
    String? apiKey,
    bool useStoredKey = false,
    String? server,
  }) {
    calls.add('probe');
    return super.probeLlm(
      endpoint,
      timeout: timeout,
      apiKey: apiKey,
      useStoredKey: useStoredKey,
      server: server,
    );
  }

  @override
  Future<void> acknowledgeCloudInference(String agent, String provider) {
    calls.add('acknowledge');
    return super.acknowledgeCloudInference(agent, provider);
  }

  @override
  Future<List<ProjectEntry>> listProjects() {
    calls.add('listProjects');
    return super.listProjects();
  }

  @override
  Future<CleanupPlan> projectsCleanupPlan(CleanupSelection selection) {
    calls.add('cleanupPlan');
    return super.projectsCleanupPlan(selection);
  }

  @override
  Future<CleanupResult> projectsCleanup(
    CleanupSelection selection,
    String digest,
  ) {
    calls.add('cleanup');
    return super.projectsCleanup(selection, digest);
  }

  @override
  Stream<SandboxUpdate> startSandbox({
    String? profile,
    WorkMode? workMode,
    SandboxMode? sandboxMode,
    String? backend,
    String? workDir,
    String? projectId,
  }) {
    calls.add('start');
    return super.startSandbox(
      profile: profile,
      workMode: workMode,
      sandboxMode: sandboxMode,
      backend: backend,
      workDir: workDir,
      projectId: projectId,
    );
  }
}

Future<void> _settle(WidgetTester tester) async {
  for (int i = 0; i < 4; i++) {
    await tester.pump();
  }
}

Future<void> _pumpStart(WidgetTester tester, _Counting client) async {
  await pumpApp(
    tester,
    client: client,
    startWindow: true,
    heartbeat: const Duration(seconds: 1),
    overrides: [nowProvider.overrideWith(() => FixedNow(_now))],
  );
  await _settle(tester);
}

/// Bricht die Verbindung und lässt die Abrufe, die ein Bruch von selbst
/// auslöst, verklingen; danach zählt jeder Aufruf als einer, den ein Mensch
/// ausgelöst hätte.
Future<void> _break(WidgetTester tester, _Counting client) async {
  client.goOffline();
  await tester.pump(const Duration(seconds: 1));
  await _settle(tester);
  expect(
    _container(tester).read(connectionStateProvider),
    isA<ConnectionFrozen>(),
  );
  client.calls.clear();
}

ProviderContainer _container(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(StartScreen)));

bool _enabled(WidgetTester tester, String key) =>
    tester.widget<HButton>(find.byKey(Key(key))).onPressed != null;

/// Tippt jede [HButton] unter [area] an, außer denen in [skip].
Future<void> _tapEveryButton(
  WidgetTester tester,
  Finder area, {
  Set<String> skip = const <String>{},
}) async {
  final List<Element> buttons = find
      .descendant(of: area, matching: find.byType(HButton))
      .evaluate()
      .toList();
  for (final Element element in buttons) {
    final Key? key = element.widget.key;
    if (key is ValueKey<String> && skip.contains(key.value)) {
      continue;
    }
    if (!element.mounted) {
      continue;
    }
    await tester.tap(find.byWidget(element.widget), warnIfMissed: false);
    await _settle(tester);
  }
}

/// Stoppt den Herzschlag, damit kein Timer den Test überlebt.
Future<void> _end(WidgetTester tester) async {
  await tester.pumpWidget(const SizedBox.shrink());
}

void main() {
  testWidgets('the_settings_stay_readable_and_write_nothing', (
    WidgetTester tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(1280, 900));
    final _Counting client = _Counting();
    await _pumpStart(tester, client);
    // Die Einstellungen standen schon, als die Verbindung brach: Sie bleiben
    // mit dem letzten Stand lesbar.
    await tester.tap(find.byKey(const Key('start-tab-settings')));
    await _settle(tester);
    await _break(tester, client);
    expect(find.byKey(const Key('settings-read-only')), findsOneWidget);
    expect(find.byKey(const Key('settings-loading')), findsNothing);
    expect(find.byKey(const Key('settings-panel')), findsOneWidget);

    // Alles, was auf der Seite ein Knopf ist, und jede Fläche, die eine
    // Wahl trägt: nichts davon schreibt, fragt neu oder startet neu.
    final Finder page = find.byType(ReadOnlyArea);
    await _tapEveryButton(tester, page);
    for (final Element element
        in find
            .descendant(of: page, matching: find.byType(GestureDetector))
            .evaluate()
            .take(40)
            .toList()) {
      if (element.mounted) {
        await tester.tap(find.byWidget(element.widget), warnIfMissed: false);
        await tester.pump();
      }
    }
    await _settle(tester);
    expect(client.calls, isEmpty);
    // Die Seite nahm keinen Druck an: Sonst stünde an einer Zeile die
    // Ablehnung des Riegels (`DAEMON_001`, „not sent"), auch wenn nichts
    // hinausging.
    expect(find.textContaining('not sent'), findsNothing);

    // Am Riegel vorbei: eine Schreibung über den Provider selbst.
    await expectLater(
      _container(tester)
          .read(configProvider.notifier)
          .write('ui.theme', 'dark'),
      throwsA(isA<DaemonException>()),
    );
    await _container(tester).read(configProvider.notifier).refresh();
    expect(client.calls, isEmpty);
    await _end(tester);
  });

  testWidgets('first_start_wizard_cloud_and_retry_send_nothing_while_frozen', (
    WidgetTester tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(1400, 900));
    final _Counting client = _Counting()
      ..proposalCloud = const CloudInference(
        agent: 'claude',
        provider: 'api.anthropic.com',
      );
    await _pumpStart(tester, client);
    expect(find.byKey(const Key('start-agent-setup-p-web')), findsOneWidget);

    // Der Erststart steht, die Frage nach der Cloud-Inferenz ist offen.
    await tester.tap(find.byKey(const Key('start-choice-p-web')));
    await _settle(tester);
    await tester.tap(find.byKey(const Key('first-start-customize')));
    await _settle(tester);
    await tester.tap(find.byKey(const Key('first-start-start')));
    await _settle(tester);
    expect(find.byKey(const Key('sandbox-cloud-confirm')), findsOneWidget);

    await _break(tester, client);

    // Die Bestätigung aus dem Dialog, der vor dem Bruch aufging.
    await tester.tap(find.byKey(const Key('sandbox-cloud-confirm-yes')));
    await _settle(tester);
    expect(client.calls, isEmpty);

    // Erststart: „Starten" ist aus, die Wahlen auch.
    expect(_enabled(tester, 'first-start-start'), isFalse);
    await tester.tap(find.byKey(const Key('first-start-start')));
    await _settle(tester);
    await _tapEveryButton(
      tester,
      find.byKey(const Key('first-start')),
      skip: <String>{'first-start-cancel', 'first-start-customize'},
    );
    expect(client.calls, isEmpty);

    // Zurück zur Liste: Die Spalte des Agenten öffnet keine Einrichtung.
    await tester.tap(find.byKey(const Key('first-start-cancel')));
    await _settle(tester);
    expect(find.byKey(const Key('start-agent-setup-p-web')), findsNothing);
    expect(client.calls, isEmpty);
    await _end(tester);
  });

  testWidgets('an_open_wizard_runs_no_step_while_frozen', (
    WidgetTester tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(1400, 900));
    final _Counting client = _Counting();
    await _pumpStart(tester, client);
    await _container(tester)
        .read(agentSetupProvider.notifier)
        .open(
          const AgentSetupTarget(
            path: '/home/dev/web',
            projectId: 'p-web',
            agent: 'claude',
          ),
        );
    await _settle(tester);
    expect(find.byKey(const Key('agent-setup')), findsOneWidget);

    await _break(tester, client);
    expect(find.byKey(const Key('start-frozen-lists')), findsOneWidget);
    await _tapEveryButton(tester, find.byType(ReadOnlyArea));
    expect(client.calls, isEmpty);
    await _end(tester);
  });

  testWidgets('the_retry_of_a_failed_list_is_off_while_frozen', (
    WidgetTester tester,
  ) async {
    final _Counting client = _Counting()
      ..projectsListFailure = const Diagnostic(
        code: 'DAEMON_001',
        severity: Severity.error,
        why: 'no answer',
      );
    await _pumpStart(tester, client);
    // Riverpod versucht einen gescheiterten Abruf selbst noch einige Male;
    // erst danach steht der Fehler mit seinem Knopf.
    for (int i = 0; i < 12; i++) {
      await tester.pump(const Duration(seconds: 7));
    }
    await _settle(tester);
    expect(_enabled(tester, 'start-retry'), isTrue);

    await _break(tester, client);
    expect(_enabled(tester, 'start-retry'), isFalse);
    await tester.tap(find.byKey(const Key('start-retry')));
    await _settle(tester);
    expect(client.calls, isEmpty);
    await _end(tester);
  });

  testWidgets('delete_is_off_when_the_connection_breaks_under_the_dialog', (
    WidgetTester tester,
  ) async {
    final _Counting client = _Counting();
    await _pumpStart(tester, client);
    await tester.tap(find.byKey(const Key('start-tab-cleanup')));
    await _settle(tester);
    await tester.tap(find.byKey(const Key('start-cleanup-project-p-web')));
    await _settle(tester);
    await tester.tap(find.byKey(const Key('start-cleanup-review')));
    await _settle(tester);
    expect(find.byKey(const Key('start-cleanup-confirm')), findsOneWidget);
    expect(_enabled(tester, 'start-cleanup-delete'), isTrue);

    await _break(tester, client);
    expect(find.byKey(const Key('start-cleanup-confirm')), findsOneWidget);
    expect(_enabled(tester, 'start-cleanup-delete'), isFalse);
    await tester.tap(find.byKey(const Key('start-cleanup-delete')));
    await _settle(tester);
    expect(client.calls, isEmpty);
    await _end(tester);
  });

  // Der Riegel hinter den Knöpfen: Was über einen Notifier kommt, geht
  // eingefroren nicht hinaus, sondern wird als `DAEMON_001` gezeigt.
  testWidgets('the_central_guard_refuses_what_gets_past_the_buttons', (
    WidgetTester tester,
  ) async {
    final _Counting client = _Counting();
    await _pumpStart(tester, client);
    await _break(tester, client);
    final ProviderContainer container = _container(tester);

    await container
        .read(firstStartProvider.notifier)
        .openProject(client.projects.single);
    await container
        .read(agentSetupProvider.notifier)
        .open(
          const AgentSetupTarget(
            path: '/home/dev/web',
            projectId: 'p-web',
            agent: 'claude',
          ),
        );
    // Gleich nach dem Öffnen: Der erste Bau des Assistenten wählt danach
    // einen Schritt und räumt den Befund weg.
    expect(container.read(agentSetupProvider)?.refusal?.code, 'DAEMON_001');
    await container.read(agentSetupProvider.notifier).setSource('depot');
    await container
        .read(startLaunchProvider.notifier)
        .startKnown('p-web', '/home/dev/web');
    await container.read(projectsProvider.notifier).reload();
    container.read(cleanupProvider.notifier).toggleProject('p-web');
    await container.read(cleanupProvider.notifier).review();
    await _settle(tester);

    expect(client.calls, isEmpty);
    expect(container.read(cleanupProvider).diagnostic?.code, 'DAEMON_001');
    await _end(tester);
  });
}
