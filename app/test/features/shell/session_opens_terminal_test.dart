// After "Start" the person sees the agent (GitHub #344): the Sandbox page with
// the terminal and the keyboard in it, whatever the setup says, and what waits
// for a decision stands above it with the way to the queue.

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/session_view.dart';
import 'package:humanitl/core/ui/terminal_placement.dart';
import 'package:humanitl/features/sandbox/providers/sandbox_status_provider.dart';
import 'package:humanitl/features/sandbox/widgets/terminal_pane.dart';
import 'package:humanitl/features/shell/providers/navigation.dart';
import 'package:humanitl/features/shell/section.dart';
import 'package:humanitl/features/shell/shell_screen.dart';

import '../../harness/app_harness.dart';

const Key _held = Key('sandbox-terminal-held');

ProviderContainer _containerOf(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(ShellScreen)));

Future<void> _settle(WidgetTester tester) async {
  for (int i = 0; i < 10; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

FakeDaemonClient _withProject(FakeDaemonClient client) =>
    client
      ..projects = <ProjectEntry>[
        ProjectEntry(
          projectId: 'p-api',
          path: '/home/dev/api',
          displayName: 'api',
          lastStarted: DateTime.now().subtract(const Duration(hours: 1)),
          lastAgent: 'claude',
          runs: 1,
        ),
      ];

Future<void> _start(WidgetTester tester, FakeDaemonClient client) async {
  await pumpApp(tester, client: client, startWindow: true);
  await tester.pump();
  await tester.tap(find.byKey(const Key('start-start-p-api')));
  await _settle(tester);
}

/// Keeps the stream of a start open for the whole session, as the daemon does.
///
/// The session comes up after [comesUp]; a second start meanwhile is refused.
class _OpenStart extends FakeDaemonClient {
  _OpenStart({this.comesUp = Duration.zero})
    : super(script: const <ScriptedEvent>[]) {
    doctorReport = fakeDoctorOk();
  }

  final Duration comesUp;
  bool _under = false;

  /// The end of the stream of each start, in their order.
  final List<Completer<void>> ends = <Completer<void>>[];

  Completer<void> get end => ends.first;

  @override
  Stream<SandboxUpdate> startSandbox({
    String? profile,
    WorkMode? workMode,
    SandboxMode? sandboxMode,
    String? backend,
    String? workDir,
    String? projectId,
  }) async* {
    if (_under) {
      yield const SandboxUpdate.diagnostic(
        Diagnostic(
          code: 'CLI_005',
          severity: Severity.error,
          why: 'a session is starting',
        ),
      );
      return;
    }
    _under = true;
    final Completer<void> ended = Completer<void>();
    ends.add(ended);
    if (comesUp > Duration.zero) {
      await Future<void>.delayed(comesUp);
    }
    _under = false;
    yield* super.startSandbox(
      profile: profile,
      workMode: workMode,
      sandboxMode: sandboxMode,
      backend: backend,
      workDir: workDir,
      projectId: projectId,
    );
    await ended.future;
  }
}

/// Answers `Sandbox(Status)` some frames after the question, as a service on
/// a socket does: the shell then holds the keyboard already when the session
/// becomes known, and `autofocus` of the terminal would come too late.
class _LateStatus extends FakeDaemonClient {
  _LateStatus() : super(script: const <ScriptedEvent>[]) {
    doctorReport = fakeDoctorOk();
  }

  @override
  Stream<SandboxUpdate> sandboxStatus() async* {
    await Future<void>.delayed(const Duration(milliseconds: 250));
    yield* super.sandboxStatus();
  }
}

void main() {
  // Mutation proof: without `openTerminal` in `StartLaunchNotifier._start`, or
  // without the `go` for it in the shell, the queue shows; without `landing`
  // in `SandboxScreen` the terminal does not hold the keyboard.
  testWidgets('a start shows the terminal of the agent, with the keyboard', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _withProject(_LateStatus());
    await _start(tester, client);
    await _settle(tester);
    expect(find.byType(ShellScreen), findsOneWidget);
    expect(_containerOf(tester).read(navigationProvider), Section.sandbox);
    expect(find.byType(TerminalPane), findsOneWidget);
    expect(terminalHoldsKeyboard(), isTrue);
  });

  // Mutation proof: without the row in `_Banner`, or without the feed in the
  // shell, nothing above the terminal says that requests wait.
  testWidgets('waiting requests stand above it, and "Decide" shows them', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _withProject(
      FakeDaemonClient.burst(count: 3),
    );
    await _start(tester, client);
    final ProviderContainer container = _containerOf(tester);
    expect(container.read(navigationProvider), Section.sandbox);
    expect(find.byKey(_held), findsOneWidget);
    expect(find.textContaining('3 requests wait'), findsOneWidget);

    container.read(terminalPlacementProvider.notifier).toggleFullWindow();
    await _settle(tester);
    expect(find.byKey(_held), findsOneWidget);
    await tester.tap(find.byKey(const Key('sandbox-terminal-decide')));
    await _settle(tester);
    expect(
      container.read(terminalPlacementProvider),
      isNot(TerminalPlacement.fullWindow),
    );
    expect(container.read(navigationProvider), Section.intercept);
  });

  // Mutation proof: going on only after `run` in `SetupHost._startThenGo`
  // leaves the setup in place until the agent ends.
  testWidgets('a start from Setup goes there while its stream is open', (
    WidgetTester tester,
  ) async {
    final _OpenStart client = _OpenStart();
    await pumpApp(tester, client: client);
    final ProviderContainer container = _containerOf(tester);
    container.read(navigationProvider.notifier).go(Section.setup);
    await _settle(tester);
    await tester.tap(find.byKey(const Key('setup-start')));
    await _settle(tester);
    expect(client.end.isCompleted, isFalse);
    expect(container.read(navigationProvider), Section.sandbox);
    expect(terminalHoldsKeyboard(), isTrue);
    client.end.complete();
    await _settle(tester);
  });

  // Mutation proof: without the early return in `SetupHost._startThenGo` the
  // refused second start ends the wait, and the setup stays.
  testWidgets('a second click on "Start" does not lose the terminal', (
    WidgetTester tester,
  ) async {
    final _OpenStart client = _OpenStart(
      comesUp: const Duration(milliseconds: 500),
    );
    await pumpApp(tester, client: client);
    final ProviderContainer container = _containerOf(tester);
    container.read(navigationProvider.notifier).go(Section.setup);
    await _settle(tester);
    // Beide Klicks vor dem nächsten Bild: Der Knopf ist noch offen.
    await tester.tap(find.byKey(const Key('setup-start')));
    await tester.tap(find.byKey(const Key('setup-start')));
    await _settle(tester);
    await _settle(tester);
    expect(container.read(navigationProvider), Section.sandbox);
    expect(terminalHoldsKeyboard(), isTrue);
    client.end.complete();
    await _settle(tester);
  });

  // Mutation proof: without the number of the start in `_startThenGo` the end
  // of the first one clears the wait of the second, and the setup stays.
  testWidgets('the late end of one start does not end the wait of the next', (
    WidgetTester tester,
  ) async {
    final _OpenStart client = _OpenStart(
      comesUp: const Duration(milliseconds: 500),
    );
    await pumpApp(tester, client: client);
    final ProviderContainer container = _containerOf(tester);
    final Navigation pages = container.read(navigationProvider.notifier)
      ..go(Section.setup);
    await _settle(tester);
    await tester.tap(find.byKey(const Key('setup-start')));
    await _settle(tester);
    expect(container.read(navigationProvider), Section.sandbox);
    await container.read(sandboxStatusProvider.notifier).stop();
    await _settle(tester);

    pages.go(Section.setup);
    await _settle(tester);
    await tester.tap(find.byKey(const Key('setup-start')));
    await tester.pump(const Duration(milliseconds: 100));
    expect(client.ends, hasLength(2));
    client.end.complete();
    await tester.pump(const Duration(milliseconds: 100));
    expect(container.read(navigationProvider), Section.setup);
    await _settle(tester);
    expect(container.read(navigationProvider), Section.sandbox);
    client.ends.last.complete();
    await _settle(tester);
  });

  // Mutation proof: without the look at the page in `SetupHost._goOnceUp` the
  // window jumps to the terminal, and it takes the keyboard.
  testWidgets('who leaves Setup during the start stays where they went', (
    WidgetTester tester,
  ) async {
    final _OpenStart client = _OpenStart(
      comesUp: const Duration(milliseconds: 500),
    );
    await pumpApp(tester, client: client);
    final ProviderContainer container = _containerOf(tester);
    container.read(navigationProvider.notifier).go(Section.setup);
    await _settle(tester);
    await tester.tap(find.byKey(const Key('setup-start')));
    await tester.pump(const Duration(milliseconds: 100));
    container.read(navigationProvider.notifier).go(Section.rules);
    await _settle(tester);
    await _settle(tester);
    expect(container.read(sandboxStatusProvider).value?.isUp, isTrue);
    expect(container.read(navigationProvider), Section.rules);
    expect(terminalHoldsKeyboard(), isFalse);
    client.end.complete();
    await _settle(tester);
  });

  // Mutation proof: without the end of `_landing` in `SandboxScreen.build`
  // the terminal takes the keyboard on the way back.
  testWidgets('who leaves the page before the session arrives keeps the '
      'keyboard', (WidgetTester tester) async {
    final FakeDaemonClient client = _withProject(_LateStatus());
    await pumpApp(tester, client: client, startWindow: true);
    await tester.pump();
    await tester.tap(find.byKey(const Key('start-start-p-api')));
    for (
      int i = 0;
      i < 20 && find.byType(ShellScreen).evaluate().isEmpty;
      i++
    ) {
      await tester.pump(const Duration(milliseconds: 10));
    }
    await tester.pump(const Duration(milliseconds: 10));
    final ProviderContainer container = _containerOf(tester);
    expect(container.read(navigationProvider), Section.sandbox);
    expect(terminalHoldsKeyboard(), isFalse);
    container.read(navigationProvider.notifier).go(Section.rules);
    await _settle(tester);
    expect(container.read(navigationProvider), Section.rules);
    expect(terminalHoldsKeyboard(), isFalse);
    container.read(navigationProvider.notifier).go(Section.sandbox);
    await _settle(tester);
    expect(find.byType(TerminalPane), findsOneWidget);
    expect(terminalHoldsKeyboard(), isFalse);
  });

  testWidgets('who opens another tab of the start window stays there', (
    WidgetTester tester,
  ) async {
    final _OpenStart client = _OpenStart(
      comesUp: const Duration(milliseconds: 500),
    );
    await pumpApp(tester, client: _withProject(client), startWindow: true);
    await tester.pump();
    await tester.tap(find.byKey(const Key('start-start-p-api')));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('start-tab-settings')));
    await _settle(tester);
    expect(find.byKey(const Key('start-settings')), findsOneWidget);
    expect(find.byType(ShellScreen), findsNothing);
    client.end.complete();
    await _settle(tester);
  });

  test('the view with its terminal is another view', () {
    const SessionView plain = SessionView(projectPath: '/a');
    const SessionView open = SessionView(projectPath: '/a', openTerminal: true);
    expect(plain == open, isFalse);
  });
}
