// Das Startfenster über einer eingefrorenen Verbindung (#149, übernimmt #46).
//
// Bricht die Verbindung, während das Startfenster steht, bleibt es stehen:
// Der Mensch sieht weiter die laufende Sitzung und was das Banner sagt. Es
// trägt aber dasselbe Banner wie die Shell, nennt seine Listen den letzten
// bekannten Stand und bietet nichts an, was den Hintergrunddienst braucht.
// Kommt die Verbindung zurück, liest es die Listen neu, und alles ist wieder
// an.
//
// Mutationsbeweise:
//
// - `startLive` in `start_page.dart` antwortet immer `true` (eingefroren wie
//   verbunden): „Starten" ist an, der Druck erreicht den Fake, und
//   `nothing_that_needs_the_service_is_offered_while_frozen` wird rot.
// - Das Banner fällt aus dem Zweig des Startfensters in `connection_gate.dart`:
//   derselbe Test wird rot.
// - Der Horcher auf `linkLiveProvider` in `ProjectsNotifier.build` fehlt:
//   `a_reconnect_reloads_the_lists_and_turns_the_actions_back_on` wird rot,
//   weil das neue Projekt nicht erscheint.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/features/shell/widgets/frozen_banner.dart';
import 'package:humanitl/features/start/start_screen.dart';

import '../../harness/app_harness.dart';
import '../../harness/fixed_now.dart';

final DateTime _now = DateTime.utc(2026, 11, 21, 12);

ProjectEntry _project(String id, String name, {bool running = false}) =>
    ProjectEntry(
      projectId: id,
      path: '/home/dev/$name',
      displayName: name,
      lastStarted: _now.subtract(const Duration(hours: 2)),
      lastAgent: 'claude',
      runs: 3,
      running: running,
      sessionId: running ? 'session-$id' : '',
    );

/// Ein Fake, der jeden Start zählt, bevor er prüft, ob er antworten kann:
/// „kein Aufruf erreicht den Fake" heißt hier wirklich keiner, auch keiner,
/// der dann an der fehlenden Verbindung scheitert.
class _CountingClient extends FakeDaemonClient {
  _CountingClient() {
    projects = <ProjectEntry>[
      _project('p-run', 'api', running: true),
      _project('p-web', 'web'),
    ];
    sandbox = sandbox.copyWith(
      state: SandboxState.running,
      agentRunning: true,
      sandboxId: FakeDaemonClient.defaultSandbox,
      workDirHost: '/home/dev/api',
    );
  }

  int starts = 0;
  int plans = 0;

  @override
  Stream<SandboxUpdate> startSandbox({
    String? profile,
    WorkMode? workMode,
    SandboxMode? sandboxMode,
    String? backend,
    String? workDir,
    String? projectId,
  }) {
    starts++;
    return super.startSandbox(
      profile: profile,
      workMode: workMode,
      sandboxMode: sandboxMode,
      backend: backend,
      workDir: workDir,
      projectId: projectId,
    );
  }

  @override
  Future<CleanupPlan> projectsCleanupPlan(CleanupSelection selection) {
    plans++;
    return super.projectsCleanupPlan(selection);
  }
}

Future<void> _pumpStart(WidgetTester tester, FakeDaemonClient client) async {
  await pumpApp(
    tester,
    client: client,
    startWindow: true,
    // Ein Herzschlag, damit ein Daemon, der geht, als Bruch auffällt.
    heartbeat: const Duration(seconds: 1),
    overrides: [nowProvider.overrideWith(() => FixedNow(_now))],
  );
  await tester.pump();
  await tester.pump();
}

Future<void> _break(WidgetTester tester, FakeDaemonClient client) async {
  client.goOffline();
  await tester.pump(const Duration(seconds: 1));
  await tester.pump();
}

/// Ob der Knopf unter [key] gedrückt werden kann.
bool _enabled(WidgetTester tester, String key) =>
    tester.widget<HButton>(find.byKey(Key(key))).onPressed != null;

ProviderContainer _container(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(StartScreen)));

void main() {
  // Mutation proof: `startFrozenConsequence` in both branches of
  // `connection_gate.dart` speaks of the start window (GitHub #325).
  testWidgets('over the first run the banner speaks of the setup, with the '
      'raw text behind Details', (WidgetTester tester) async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..onboardingFinished = null;
    await _pumpStart(tester, client);
    expect(find.byKey(const Key('onboarding-welcome-lead')), findsOneWidget);
    await _break(tester, client);
    expect(
      tester
          .widget<Text>(find.byKey(const Key('shell-frozen-consequence')))
          .data,
      'Setup goes on from here once the service answers again.',
    );
    expect(find.textContaining('no daemon answers'), findsNothing);
    await tester.tap(find.byKey(const Key('shell-frozen-details-toggle')));
    await tester.pump();
    expect(find.textContaining('no daemon answers'), findsOneWidget);
  });

  testWidgets('nothing_that_needs_the_service_is_offered_while_frozen', (
    WidgetTester tester,
  ) async {
    final _CountingClient client = _CountingClient();
    await _pumpStart(tester, client);
    expect(find.byType(FrozenBanner), findsNothing);
    expect(find.byKey(const Key('start-frozen-lists')), findsNothing);
    expect(_enabled(tester, 'start-start-p-web'), isTrue);

    await _break(tester, client);

    // Das Startfenster bleibt, mit dem Banner der Shell darüber.
    expect(find.byType(StartScreen), findsOneWidget);
    expect(find.byType(FrozenBanner), findsOneWidget);
    // Über dem Startfenster steht keine Warteschlange: Das Banner sagt, was
    // ausbleibt, nicht dass Countdowns stillstehen.
    expect(
      find.text(
        'Start, Open again and cleanup come back once the service answers '
        'again.',
      ),
      findsOneWidget,
    );
    expect(
      _container(tester).read(connectionStateProvider),
      isA<ConnectionFrozen>(),
    );
    // Die Listen stehen weiter, als letzter bekannter Stand.
    expect(find.byKey(const Key('start-frozen-lists')), findsOneWidget);
    expect(find.byKey(const Key('start-project-p-run')), findsOneWidget);
    expect(find.byKey(const Key('start-project-p-web')), findsOneWidget);
    // Nichts, was den Hintergrunddienst braucht, ist an.
    expect(_enabled(tester, 'start-start-p-web'), isFalse);
    expect(_enabled(tester, 'start-choice-p-web'), isFalse);
    expect(_enabled(tester, 'start-attach-p-run'), isFalse);
    expect(_enabled(tester, 'start-new-project'), isFalse);

    await tester.tap(find.byKey(const Key('start-start-p-web')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('start-attach-p-run')));
    await tester.pump();
    expect(client.starts, 0);
    expect(find.byType(StartScreen), findsOneWidget);

    // Aufräumen: Die Auswahl bleibt möglich, der Plan nicht.
    await tester.tap(find.byKey(const Key('start-tab-cleanup')));
    await tester.pump();
    expect(find.byKey(const Key('start-frozen-lists')), findsOneWidget);
    await tester.tap(find.byKey(const Key('start-cleanup-project-p-web')));
    await tester.pump();
    expect(_enabled(tester, 'start-cleanup-review'), isFalse);
    await tester.tap(find.byKey(const Key('start-cleanup-review')));
    await tester.pump();
    expect(client.plans, 0);

    // Die Einstellungen bleiben lesbar.
    await tester.tap(find.byKey(const Key('start-tab-settings')));
    await tester.pump();
    expect(find.byKey(const Key('start-settings')), findsOneWidget);
  });

  testWidgets('a_reconnect_reloads_the_lists_and_turns_the_actions_back_on', (
    WidgetTester tester,
  ) async {
    final _CountingClient client = _CountingClient();
    await _pumpStart(tester, client);
    await _break(tester, client);
    final int listed = client.projectsCalls
        .where((String call) => call == 'list')
        .length;
    expect(_enabled(tester, 'start-start-p-web'), isFalse);

    // Während des Bruchs kam ein Projekt dazu.
    client
      ..projects = <ProjectEntry>[...client.projects, _project('p-new', 'docs')]
      ..goOnline();
    _container(tester).read(connectionStateProvider.notifier).retry();
    await tester.pump();
    await tester.pump();
    await tester.pump();

    expect(find.byType(FrozenBanner), findsNothing);
    expect(find.byKey(const Key('start-frozen-lists')), findsNothing);
    expect(
      client.projectsCalls.where((String call) => call == 'list').length,
      listed + 1,
    );
    expect(find.byKey(const Key('start-project-p-new')), findsOneWidget);
    expect(_enabled(tester, 'start-start-p-web'), isTrue);
    expect(_enabled(tester, 'start-attach-p-run'), isTrue);
    expect(_enabled(tester, 'start-new-project'), isTrue);

    await tester.tap(find.byKey(const Key('start-start-p-web')));
    await tester.pump();
    expect(client.starts, 1);
  });
}
