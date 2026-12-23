// Das offene Startfenster folgt Sitzungen, die anderswo beginnen und enden,
// und führt zu ihren wartenden Anfragen (GitHub #327). Quelle ist der Strom
// `Sessions`, den die Shell offen hält; ein Zeitgeber gibt es nicht.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ipc/live_sessions_feed.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/features/shell/providers/navigation.dart';
import 'package:humanitl/features/shell/section.dart';
import 'package:humanitl/features/shell/shell_screen.dart';
import 'package:humanitl/features/start/providers/projects.dart';
import 'package:humanitl/features/start/start_screen.dart';

import '../../harness/app_harness.dart';
import '../../harness/fixed_now.dart';

final DateTime _now = DateTime.utc(2026, 12, 23, 12);

ProjectEntry _project(
  String id, {
  Duration ago = const Duration(hours: 2),
  bool running = false,
}) => ProjectEntry(
  projectId: id,
  path: '/home/dev/$id',
  displayName: id,
  lastStarted: _now.subtract(ago),
  lastAgent: 'claude',
  runs: 3,
  running: running,
  sessionId: running ? 'session-$id' : '',
  terminalClients: running ? 1 : 0,
);

/// The projects the fake lists; [running] names the one with a session.
List<ProjectEntry> _projects({
  String? running,
  int extra = 0,
}) => <ProjectEntry>[
  _project('api', ago: const Duration(minutes: 5), running: running == 'api'),
  _project('web', ago: const Duration(days: 2), running: running == 'web'),
  for (int i = 0; i < extra; i++)
    _project('more-$i', ago: Duration(days: 3 + i)),
];

SessionStatus _session(
  String id, {
  int held = 0,
  int revision = 1,
  bool registered = true,
  int terminals = 1,
}) => SessionStatus(
  sessionId: 'session-$id',
  projectId: registered ? id : '',
  projectDir: registered ? '/home/dev/$id' : '',
  state: SandboxState.running,
  terminalClients: terminals,
  revision: revision,
  holds: Holds(count: held),
);

const SessionsEvent _daemon = SessionsEvent.daemon(
  DaemonStatus(version: '0.0.0-fake', state: ServiceState.running),
);

Future<FakeDaemonClient> _pump(
  WidgetTester tester, {
  String? running,
  int extra = 0,
  Size size = const Size(1280, 800),
}) async {
  final FakeDaemonClient client =
      FakeDaemonClient(info: FakeSessions.sessionsInfo)
        ..projects = _projects(running: running, extra: extra)
        ..sessionsScenario = (DateTime now) => <SessionsEvent>[
          if (running != null) SessionsEvent.snapshot(_session(running)),
          _daemon,
        ];
  await pumpApp(
    tester,
    client: client,
    startWindow: true,
    size: size,
    overrides: [nowProvider.overrideWith(() => FixedNow(_now))],
  );
  await _settle(tester);
  return client;
}

/// Lets the stream, the reading of the list and the rebuild run.
Future<void> _settle(WidgetTester tester) async {
  for (int i = 0; i < 4; i++) {
    await tester.pump();
  }
}

Finder _under(String card, String id) => find.descendant(
  of: find.byKey(Key('start-$card')),
  matching: find.byKey(Key('start-project-$id')),
);

ProviderContainer _container(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(StartScreen)));

void main() {
  testWidgets('a session that starts and ends elsewhere appears under Running '
      'and leaves again without a click', (WidgetTester tester) async {
    final FakeDaemonClient client = await _pump(tester);
    expect(_under('recent', 'api'), findsOneWidget);
    expect(find.byKey(const Key('start-running')), findsNothing);

    // `humanitl run` in a terminal: the daemon lists the project as running
    // and the stream reports the new session.
    client.projects = _projects(running: 'api');
    client.pushSessions(SessionsEvent.snapshot(_session('api')));
    await _settle(tester);

    expect(_under('running', 'api'), findsOneWidget);
    expect(find.byKey(const Key('start-attach-api')), findsOneWidget);

    client.projects = _projects();
    client.pushSessions(const SessionsEvent.ended('session-api'));
    await _settle(tester);

    expect(find.byKey(const Key('start-running')), findsNothing);
    expect(_under('recent', 'api'), findsOneWidget);
  });

  testWidgets('an agent that exits on its own leaves Running within a few '
      'seconds, though the stream still keeps its session', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = await _pump(tester, running: 'api');
    expect(_under('running', 'api'), findsOneWidget);

    // No event: the stream keeps the session as long as the background
    // service holds its handle; only `Projects(list)` says it ended.
    client.projects = _projects();
    await tester.pump(projectsRecheck);
    await _settle(tester);

    expect(find.byKey(const Key('start-running')), findsNothing);
    expect(_under('recent', 'api'), findsOneWidget);
  });

  testWidgets('a page without a running session reads nothing while it '
      'stands', (WidgetTester tester) async {
    final FakeDaemonClient client = await _pump(tester);
    final int reads = client.projectsCalls.length;

    await tester.pump(const Duration(minutes: 1));
    await _settle(tester);

    expect(client.projectsCalls.length, reads);
  });

  testWidgets('a waiting request shows on its row, and Decide opens the '
      'session on its queue; decided, the row says Open again', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = await _pump(tester, running: 'api');
    expect(find.byKey(const Key('start-held-api')), findsNothing);
    final int reads = client.projectsCalls.length;

    client.pushSessions(
      SessionsEvent.snapshot(_session('api', held: 2, revision: 2)),
    );
    await _settle(tester);

    expect(find.byKey(const Key('start-held-api')), findsOneWidget);
    expect(find.text('2 requests waiting'), findsOneWidget);
    expect(find.text('Decide'), findsOneWidget);
    expect(find.text('Open again'), findsNothing);
    // A waiting request alone does not read the list again.
    expect(client.projectsCalls.length, reads);

    client.pushSessions(
      SessionsEvent.snapshot(_session('api', held: 0, revision: 3)),
    );
    await _settle(tester);
    expect(find.byKey(const Key('start-held-api')), findsNothing);
    expect(find.text('Open again'), findsOneWidget);
    expect(find.text('Decide'), findsNothing);

    client.pushSessions(
      SessionsEvent.snapshot(_session('api', held: 1, revision: 4)),
    );
    await _settle(tester);
    expect(find.text('1 request waiting'), findsOneWidget);

    // The shell showed another section last; Decide leads to the queue.
    _container(tester).read(navigationProvider.notifier).go(Section.history);
    await tester.tap(find.byKey(const Key('start-attach-api')));
    await _settle(tester);

    expect(find.byType(ShellScreen), findsOneWidget);
    expect(
      ProviderScope.containerOf(tester.element(find.byType(ShellScreen)))
          .read(navigationProvider),
      Section.intercept,
    );
  });

  testWidgets('a session reported before its project is registered shows '
      'once the next snapshot names the project', (WidgetTester tester) async {
    final FakeDaemonClient client = await _pump(tester);
    // A new folder: the list does not know it yet, and the first snapshot
    // of the session comes before the register entry.
    client.projects = _projects();
    client.pushSessions(
      SessionsEvent.snapshot(_session('new', registered: false, terminals: 0)),
    );
    await _settle(tester);
    expect(find.byKey(const Key('start-running')), findsNothing);

    client.projects = <ProjectEntry>[
      _project('new', ago: Duration.zero, running: true),
      ..._projects(),
    ];
    client.pushSessions(
      SessionsEvent.snapshot(_session('new', revision: 2, terminals: 0)),
    );
    await _settle(tester);
    expect(_under('running', 'new'), findsOneWidget);
  });

  testWidgets('a quiet reading that fails keeps the list and the rhythm', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = await _pump(tester, running: 'api');
    expect(_under('running', 'api'), findsOneWidget);

    client.projectsListFailure = const Diagnostic(
      code: 'DAEMON_001',
      severity: Severity.error,
      title: 'Background service not reachable',
      why: 'restarting',
    );
    final int reads = client.projectsCalls.length;
    await tester.pump(projectsRecheck);
    await _settle(tester);
    expect(client.projectsCalls.length, reads + 1);
    expect(_under('running', 'api'), findsOneWidget);
    expect(find.byKey(const Key('start-retry')), findsNothing);

    // The rhythm goes on and takes the next answer.
    client
      ..projectsListFailure = null
      ..projects = _projects();
    await tester.pump(projectsRecheck);
    await _settle(tester);
    expect(find.byKey(const Key('start-running')), findsNothing);
    expect(_under('recent', 'api'), findsOneWidget);
  });

  testWidgets('the focus stays on the button of a row whose request starts '
      'and stops waiting', (WidgetTester tester) async {
    final FakeDaemonClient client = await _pump(tester, running: 'api');
    FocusNode node() => Focus.of(
      tester.element(
        find.descendant(
          of: find.byKey(const Key('start-attach-api')),
          matching: find.byType(Text),
        ),
      ),
    );
    final FocusNode start = node()..requestFocus();
    await tester.pump();
    expect(start.hasFocus, isTrue);

    client.pushSessions(
      SessionsEvent.snapshot(_session('api', held: 1, revision: 2)),
    );
    await _settle(tester);
    expect(find.text('Decide'), findsOneWidget);
    expect(identical(node(), start), isTrue);
    expect(start.hasFocus, isTrue);

    client.pushSessions(SessionsEvent.snapshot(_session('api', revision: 3)));
    await _settle(tester);
    expect(find.text('Open again'), findsOneWidget);
    expect(identical(node(), start), isTrue);
    expect(start.hasFocus, isTrue);
  });

  testWidgets('two sessions: each row says its own number of waiting '
      'requests', (WidgetTester tester) async {
    final FakeDaemonClient client = await _pump(tester, running: 'api');
    client.projects = <ProjectEntry>[
      _project('api', ago: const Duration(minutes: 5), running: true),
      _project('web', ago: const Duration(days: 2), running: true),
    ];
    client
      ..pushSessions(SessionsEvent.snapshot(_session('web', held: 2)))
      ..pushSessions(
        SessionsEvent.snapshot(_session('api', held: 1, revision: 2)),
      );
    await _settle(tester);

    expect(
      find.descendant(
        of: find.byKey(const Key('start-held-api')),
        matching: find.text('1 request waiting'),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: find.byKey(const Key('start-held-web')),
        matching: find.text('2 requests waiting'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('the first current state after a break in the stream reads the '
      'list again, though the sessions look the same', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = await _pump(tester, running: 'api');
    final LiveSessionsFeed feed = _container(tester)
        .read(liveSessionsProvider.notifier);
    final LiveSessions before = _container(tester).read(liveSessionsProvider);
    expect(before.current, isTrue);

    // The stream breaks; meanwhile `doc` was started and ended elsewhere and
    // is now a project of the list. The state after the break names the same
    // sessions as before.
    feed.set(LiveSessions(sessions: before.sessions));
    await _settle(tester);
    client.projects = <ProjectEntry>[
      ..._projects(running: 'api'),
      _project('doc', ago: const Duration(days: 9)),
    ];
    final int reads = client.projectsCalls.length;
    feed.set(LiveSessions(sessions: before.sessions, current: true));
    await _settle(tester);

    expect(client.projectsCalls.length, reads + 1);
    expect(_under('recent', 'doc'), findsOneWidget);
  });

  testWidgets('a hidden window reads nothing in the rhythm', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = await _pump(tester, running: 'api');
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    addTearDown(
      () => tester.binding.handleAppLifecycleStateChanged(
        AppLifecycleState.resumed,
      ),
    );
    final int reads = client.projectsCalls.length;

    await tester.pump(projectsRecheck * 3);
    await _settle(tester);
    expect(client.projectsCalls.length, reads);

    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await tester.pump(projectsRecheck);
    await _settle(tester);
    expect(client.projectsCalls.length, reads + 1);
  });

  testWidgets('a change from outside keeps the focus and the scroll position, '
      'and an equal list replaces nothing', (WidgetTester tester) async {
    final FakeDaemonClient client = await _pump(
      tester,
      extra: 12,
      size: const Size(1280, 520),
    );
    final ScrollableState scrollable = tester.state<ScrollableState>(
      find.descendant(
        of: find.byKey(const Key('start-projects')),
        matching: find.byType(Scrollable),
      ),
    );
    scrollable.position.jumpTo(240);
    await tester.pump();

    final FocusNode start = Focus.of(
      tester.element(
        find.descendant(
          of: find.byKey(const Key('start-start-more-3')),
          matching: find.byType(Text),
        ),
      ),
    );
    start.requestFocus();
    await tester.pump();
    expect(start.hasFocus, isTrue);

    final List<ProjectEntry>? before = _container(tester)
        .read(projectsProvider)
        .value;
    final int reads = client.projectsCalls.length;

    // A session elsewhere that changes nothing on the list: read, compared,
    // kept.
    client.pushSessions(SessionsEvent.snapshot(_session('web')));
    await _settle(tester);
    expect(client.projectsCalls.length, reads + 1);
    expect(
      identical(_container(tester).read(projectsProvider).value, before),
      isTrue,
    );

    // One that moves a row to the top.
    client.projects = _projects(running: 'web', extra: 12);
    client.pushSessions(const SessionsEvent.ended('session-web'));
    client.pushSessions(SessionsEvent.snapshot(_session('web', revision: 2)));
    await _settle(tester);
    expect(_under('running', 'web'), findsOneWidget);

    // The focus stays on the same project's button, not on whatever row
    // took its place.
    final FocusNode after = Focus.of(
      tester.element(
        find.descendant(
          of: find.byKey(const Key('start-start-more-3')),
          matching: find.byType(Text),
        ),
      ),
    );
    expect(identical(after, start), isTrue);
    expect(after.hasFocus, isTrue);
    expect(scrollable.position.pixels, 240);
  });
}
