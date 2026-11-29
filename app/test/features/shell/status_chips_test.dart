// The chip row above a session (#148, ADR-0026 point 2): its words, where
// each chip leads, what goes behind "+N", `ui.status_fields`, the revision
// of a snapshot, the announcements, and a background service without
// `sessions.status`.

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/features/sandbox/providers/disposable_review.dart';
import 'package:humanitl/features/sandbox/providers/sandbox_status_provider.dart';
import 'package:humanitl/features/settings/settings_sheet.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/features/shell/providers/navigation.dart';
import 'package:humanitl/features/shell/providers/session_status.dart';
import 'package:humanitl/features/shell/section.dart';
import 'package:humanitl/features/shell/shell_screen.dart';
import 'package:humanitl/features/shell/widgets/status_chips.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../harness/app_harness.dart';
import '../../harness/fixed_now.dart';
import '../../harness/layout_fonts.dart';
import '../intercept/fixtures.dart' show testStart;
import '../intercept/harness.dart' show captureAnnouncements;

/// A problem of the background service.
const DaemonStatus _problem = DaemonStatus(
  version: '0.0.0-fake',
  state: ServiceState.degraded,
  problems: <Diagnostic>[
    Diagnostic(
      code: 'LIMIT_006',
      severity: Severity.warning,
      why: 'the event buffer of the background service is full',
    ),
  ],
  sessions: 1,
  holds: 2,
);

/// The drop order of ADR-0026 point 2.
const List<StatusField> _dropOrder = <StatusField>[
  StatusField.agent,
  StatusField.changes,
  StatusField.model,
  StatusField.folder,
  StatusField.network,
  StatusField.isolation,
  StatusField.lastBlock,
];

/// Wide enough for every chip of the scenario, so each one can be tapped.
const Size _wide = Size(3000, 800);

/// The chip of [field].
Finder _chip(StatusField field) => find.byKey(Key('status-chip-${field.key}'));

/// The clock of the test, also the clock the fake builds its snapshots with.
late FixedNow _now;

/// The app in the session view over a fake that answers `Sessions` with a
/// session with holds, a last block and changes, and with [daemon].
Future<FakeDaemonClient> _pump(
  WidgetTester tester, {
  Size size = _wide,
  DaemonStatus daemon = _problem,
  ConfigValues config = ConfigValues.empty,
}) async {
  final FakeDaemonClient client =
      FakeDaemonClient(
          info: FakeSessions.sessionsInfo,
          // No flows: the queue's own announcements stay out of the count.
          script: const <ScriptedEvent>[],
        )
        ..configValues = config
        ..sessionsClock = (() => testStart)
        ..sessionsScenario = (DateTime now) => <SessionsEvent>[
          SessionsEvent.snapshot(FakeSessions.sessionWithHoldsStatus(now)),
          SessionsEvent.daemon(daemon),
        ];
  _now = FixedNow(testStart);
  await pumpApp(
    tester,
    client: client,
    size: size,
    overrides: [nowProvider.overrideWith(() => _now)],
  );
  await tester.pump();
  await tester.pump();
  return client;
}

ProviderContainer _container(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(ShellScreen)));

/// Moves the shell to [section] first, so a tap that leads elsewhere shows.
Future<void> _goTo(WidgetTester tester, Section section) async {
  _container(tester).read(navigationProvider.notifier).go(section);
  await tester.pump();
}

Future<void> _tap(WidgetTester tester, StatusField field) async {
  await tester.tap(_chip(field));
  await tester.pump();
  await tester.pump();
}

StatusChip _chipWidget(WidgetTester tester, StatusField field) =>
    tester.widget<StatusChip>(
      find.byWidgetPredicate(
        (Widget w) => w is StatusChip && w.data.field == field,
      ),
    );

/// The text the chip of [field] shows, in the form it stands in.
String _textOf(WidgetTester tester, StatusField field) {
  final StatusChip chip = _chipWidget(tester, field);
  return chip.data.text(chip.level);
}

void main() {
  // Proportional type, so the widths at 800 px are those of a screen.
  setUpAll(loadLayoutFonts);

  testWidgets('two waiting requests read with their countdown and open '
      'Decisions', (WidgetTester tester) async {
    await _pump(tester);
    expect(_textOf(tester, StatusField.holds), '2 wait for a decision · 0:42');
    await _goTo(tester, Section.history);
    await _tap(tester, StatusField.holds);
    expect(_container(tester).read(navigationProvider), Section.intercept);
  });

  group('each chip opens its place', () {
    testWidgets('service opens the machine check', (WidgetTester tester) async {
      await _pump(tester);
      await _tap(tester, StatusField.service);
      expect(_container(tester).read(navigationProvider), Section.setup);
    });

    testWidgets('last_block opens the request in History', (
      WidgetTester tester,
    ) async {
      await _pump(tester);
      await _tap(tester, StatusField.lastBlock);
      expect(_container(tester).read(navigationProvider), Section.history);
    });

    testWidgets('isolation opens the Isolation tab of the sandbox', (
      WidgetTester tester,
    ) async {
      await _pump(tester);
      await _tap(tester, StatusField.isolation);
      final ProviderContainer container = _container(tester);
      expect(container.read(navigationProvider), Section.sandbox);
      expect(container.read(sandboxTabChoiceProvider), SandboxTab.isolation);
    });

    for (final StatusField field in <StatusField>[
      StatusField.folder,
      StatusField.network,
      StatusField.model,
    ]) {
      testWidgets('${field.key} opens the session settings on the Sandbox '
          'page', (WidgetTester tester) async {
        await _pump(tester);
        await _tap(tester, field);
        expect(_container(tester).read(navigationProvider), Section.sandbox);
      });
    }

    testWidgets('agent opens the agents in Settings', (
      WidgetTester tester,
    ) async {
      await _pump(tester);
      await _tap(tester, StatusField.agent);
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.byType(SettingsSheet), findsOneWidget);
      expect(
        tester.widget<SettingsSheet>(find.byType(SettingsSheet)).focusKey,
        'agents.depot',
      );
    });

    testWidgets('changes opens the review of changes', (
      WidgetTester tester,
    ) async {
      await _pump(tester);
      await _tap(tester, StatusField.changes);
      final ProviderContainer container = _container(tester);
      expect(container.read(navigationProvider), Section.sandbox);
      expect(container.read(disposableReviewProvider).open, isTrue);
    });
  });

  testWidgets('at 800 px what does not fit goes behind "+N" in the drop '
      'order, holds and service stay', (WidgetTester tester) async {
    await _pump(tester, size: const Size(800, 600));
    expect(_chip(StatusField.holds), findsOneWidget);
    expect(_chip(StatusField.service), findsOneWidget);
    final List<StatusField> hidden = <StatusField>[
      for (final StatusField field in StatusField.values)
        if (_chip(field).evaluate().isEmpty) field,
    ];
    expect(hidden, isNotEmpty);
    // Hidden are exactly the first fields of the drop order of ADR-0026
    // point 2, written out here and not read from the code under test.
    expect(hidden.toSet(), _dropOrder.take(hidden.length).toSet());
    expect(find.text('+${hidden.length}'), findsOneWidget);
    // The menu of "+N" holds the hidden ones, and each leads to its place.
    await tester.tap(find.byKey(const Key('status-chip-more')));
    await tester.pump();
    // Narrow: every chip that stands is shortened before any goes behind
    // "+N".
    for (final StatusField field in StatusField.values) {
      if (_chip(field).evaluate().isNotEmpty) {
        expect(
          _chipWidget(tester, field).level,
          greaterThan(0),
          reason: field.key,
        );
      }
    }
    final String agent = 'claude 2.1.3 · installed in isolation';
    expect(find.text(agent), findsOneWidget);
    await tester.tap(find.text(agent));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byType(SettingsSheet), findsOneWidget);
  });

  test('chips shorten one by one, least important first, then drop', () {
    // Long 200 px, short 100 px, the tight form of holds 60 px, 8 px between
    // chips, "+N" 40 px.
    double width(StatusField field, int level) => switch (level) {
      0 => 200,
      1 => 100,
      _ => 60,
    };
    int forms(StatusField field) => field == StatusField.holds ? 3 : 2;
    StatusChipFit fit(double available) => fitStatusChips(
      fields: StatusField.values,
      available: available,
      width: width,
      forms: forms,
      more: (int hidden) => 40,
      gap: 8,
    );
    // Step by step: exactly the first k chips of the shorten order are
    // short, in the order written out here.
    const List<StatusField> shortenOrder = <StatusField>[
      ..._dropOrder,
      StatusField.service,
      StatusField.holds,
    ];
    for (int k = 0; k <= shortenOrder.length; k++) {
      final double room = (9 - k) * 200.0 + k * 100 + 8 * 8;
      final StatusChipFit step = fit(room);
      expect(step.hidden, isEmpty, reason: '$k short');
      expect(
        <StatusField>{
          for (final StatusField field in StatusField.values)
            if (step.levelOf(field) == 1) field,
        },
        shortenOrder.take(k).toSet(),
        reason: '$k short',
      );
      expect(step.levelOf(StatusField.holds) < 2, isTrue);
    }
    // Then the drop order, every count of hidden chips, while holds keeps
    // its short form "2 waiting · 0:42".
    for (int hidden = 1; hidden <= 7; hidden++) {
      final int rest = 9 - hidden;
      // The rest short, "+N" and the gaps.
      final double room = rest * 100.0 + 40 + rest * 8;
      final StatusChipFit step = fit(room);
      final Set<StatusField> dropped = _dropOrder.take(hidden).toSet();
      expect(step.hidden, <StatusField>[
        for (final StatusField field in StatusField.values)
          if (dropped.contains(field)) field,
      ], reason: '$hidden hidden');
      expect(step.shown, <StatusField>[
        for (final StatusField field in StatusField.values)
          if (!dropped.contains(field)) field,
      ], reason: '$hidden hidden');
      expect(
        step.levelOf(StatusField.holds),
        1,
        reason: '$hidden hidden: holds short, not tight',
      );
    }
    // The tight form of holds is the very last resort: only when holds and
    // service alone do not fit.
    final StatusChipFit tight = fit(60 + 100 + 40 + 2 * 8.0);
    expect(tight.hidden, hasLength(7));
    expect(tight.levelOf(StatusField.holds), 2);
    // Even without room holds and service stay.
    final StatusChipFit none = fit(10);
    expect(none.shown, <StatusField>[StatusField.holds, StatusField.service]);
    expect(none.hidden, hasLength(7));
    expect(none.fits, isFalse);
    expect(tight.fits, isTrue);
  });

  testWidgets('ui.status_fields = ["agent"] shows agent, holds and service '
      'only', (WidgetTester tester) async {
    await _pump(
      tester,
      config: const ConfigValues(
        values: <String, Object?>{
          'ui': <String, Object?>{
            'status_fields': <Object?>['agent'],
          },
        },
      ),
    );
    final List<StatusField> shown = <StatusField>[
      for (final StatusField field in StatusField.values)
        if (_chip(field).evaluate().isNotEmpty) field,
    ];
    expect(shown, <StatusField>[
      StatusField.holds,
      StatusField.service,
      StatusField.agent,
    ]);
    expect(find.byKey(const Key('status-chip-more')), findsNothing);
  });

  testWidgets('a snapshot with a lower revision changes nothing', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = await _pump(tester);
    client.pushSessions(
      SessionsEvent.snapshot(
        FakeSessions.sessionWithHoldsStatus(testStart, holds: 5, revision: 0),
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(_textOf(tester, StatusField.holds), '2 wait for a decision · 0:42');
    // The newer one does change it.
    client.pushSessions(
      SessionsEvent.snapshot(
        FakeSessions.sessionWithHoldsStatus(testStart, holds: 3, revision: 2),
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(_textOf(tester, StatusField.holds), '3 wait for a decision · 0:42');
  });

  testWidgets('a passed deadline is announced once, ten seconds of '
      'countdown not at all', (WidgetTester tester) async {
    final SemanticsHandle semantics = tester.ensureSemantics();
    final List<String> said = captureAnnouncements(tester);
    final FakeDaemonClient client = await _pump(tester);
    expect(said, isEmpty);
    final SessionStatus passed = FakeSessions.sessionWithHoldsStatus(
      testStart,
      holds: 1,
      revision: 2,
    );
    client.pushSessions(
      SessionsEvent.snapshot(
        passed.copyWith(expiries: const Expiries(count: 2)),
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(said, <String>[
      'A decision deadline passed; the request was blocked.',
    ]);
    for (int second = 1; second <= 10; second++) {
      _now.moveTo(testStart.add(Duration(seconds: second)));
      await tester.pump(const Duration(seconds: 1));
    }
    // The background service still counts two in all sessions: the other
    // one is named, and the countdown went on.
    expect(
      _textOf(tester, StatusField.holds),
      '1 waits for a decision · 0:32 · +1 in other sessions',
    );
    expect(said, hasLength(1));
    semantics.dispose();
  });

  testWidgets('a new problem of the background service is announced, its '
      'first report is not', (WidgetTester tester) async {
    final SemanticsHandle semantics = tester.ensureSemantics();
    final List<String> said = captureAnnouncements(tester);
    final FakeDaemonClient client = await _pump(
      tester,
      daemon: const DaemonStatus(state: ServiceState.running, holds: 2),
    );
    expect(_chip(StatusField.service), findsNothing);
    client.pushSessions(const SessionsEvent.daemon(_problem));
    await tester.pump();
    await tester.pump();
    expect(_chip(StatusField.service), findsOneWidget);
    expect(said, <String>['Background service: 1 problem']);
    semantics.dispose();
  });

  testWidgets('against a background service without sessions.status no '
      'chip row stands and the header and status bar are as before', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = FakeDaemonClient();
    await pumpApp(tester, client: client);
    await tester.pump();
    expect(find.byKey(const Key('status-chip-row')), findsNothing);
    expect(find.byKey(const Key('header-held-badge')), findsOneWidget);
    expect(find.byKey(const Key('header-isolation-ring')), findsOneWidget);
    expect(client.sessionsCalls, 0);
  });

  testWidgets('with the chip row the header leaves out the count and keeps '
      'the isolation ring', (WidgetTester tester) async {
    await _pump(tester);
    expect(find.byKey(const Key('status-chip-row')), findsOneWidget);
    expect(find.byKey(const Key('header-held-badge')), findsNothing);
    expect(find.byKey(const Key('header-isolation-ring')), findsOneWidget);
  });

  testWidgets('a chip that fits is never shortened by the row', (
    WidgetTester tester,
  ) async {
    for (final double width in <double>[800, 1000, 1400]) {
      await _pump(tester, size: Size(width, 600));
      for (final Element element in find.byType(StatusChip).evaluate()) {
        final StatusChip chip = element.widget as StatusChip;
        expect(
          tester.getSize(find.byWidget(chip)).width,
          moreOrLessEquals(
            statusChipWidth(element, chip.data, level: chip.level),
            epsilon: 1,
          ),
          reason: '${chip.data.field.key} at $width px',
        );
      }
    }
  });

  testWidgets('chip widths are measured exactly', (WidgetTester tester) async {
    await _pump(tester);
    final Finder chips = find.byType(StatusChip);
    expect(chips, findsNWidgets(9));
    for (final Element element in chips.evaluate()) {
      final StatusChip chip = element.widget as StatusChip;
      expect(
        statusChipWidth(element, chip.data, level: chip.level),
        moreOrLessEquals(tester.getSize(find.byWidget(chip)).width, epsilon: 1),
        reason: chip.data.field.key,
      );
    }
  });

  testWidgets('the menu of "+N" works with the keyboard', (
    WidgetTester tester,
  ) async {
    await _pump(tester, size: const Size(800, 600));
    await tester.tap(find.byKey(const Key('status-chip-more')));
    await tester.pump();
    await tester.pump();
    expect(find.byKey(const Key('status-chip-menu')), findsOneWidget);
    // The keyboard is in the menu, on its first entry.
    bool focusedIn(Key key) {
      final BuildContext? focused = FocusManager.instance.primaryFocus?.context;
      if (focused == null) {
        return false;
      }
      bool found = false;
      focused.visitAncestorElements((Element element) {
        found = element.widget.key == key;
        return !found;
      });
      return found;
    }

    final List<StatusField> hidden = <StatusField>[
      for (final StatusField field in StatusField.values)
        if (find
            .byKey(Key('status-chip-menu-${field.key}'))
            .evaluate()
            .isNotEmpty)
          field,
    ];
    expect(hidden, isNotEmpty);
    expect(focusedIn(Key('status-chip-menu-${hidden.first.key}')), isTrue);
    // `Esc` closes it.
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    expect(find.byKey(const Key('status-chip-menu')), findsNothing);
    // Open again; down to the agent and `Enter` opens its place.
    await tester.tap(find.byKey(const Key('status-chip-more')));
    await tester.pump();
    await tester.pump();
    for (final StatusField field in hidden) {
      if (field == StatusField.agent) {
        break;
      }
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await tester.pump();
    }
    expect(focusedIn(const Key('status-chip-menu-agent')), isTrue);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byKey(const Key('status-chip-menu')), findsNothing);
    expect(find.byType(SettingsSheet), findsOneWidget);
  });

  testWidgets('the countdown is the value of the holds chip, its label '
      'stays', (WidgetTester tester) async {
    final SemanticsHandle semantics = tester.ensureSemantics();
    await _pump(tester);
    SemanticsNode node() => tester.getSemantics(_chip(StatusField.holds));
    final String label = node().label;
    expect(label, contains('2 wait for a decision'));
    expect(label, isNot(contains('0:42')));
    expect(node().value, '0:42');
    _now.moveTo(testStart.add(const Duration(seconds: 5)));
    await tester.pump(const Duration(seconds: 1));
    expect(node().label, label);
    expect(node().value, '0:37');
    semantics.dispose();
  });

  testWidgets('without a connection the countdown stands still', (
    WidgetTester tester,
  ) async {
    final DateTime at = testStart;
    final FixedNow clock = FixedNow(at);
    final NotifierProvider<_Link, bool> link = NotifierProvider<_Link, bool>(
      _Link.new,
    );
    final ShownSession shown = ShownSession(
      status: FakeSessions.sessionWithHoldsStatus(at),
      receivedAt: at,
    );
    await tester.binding.setSurfaceSize(_wide);
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          daemonClientProvider.overrideWithValue(FakeDaemonClient.empty()),
          nowProvider.overrideWith(() => clock),
          linkLiveProvider.overrideWith((Ref ref) => ref.watch(link)),
          shownSessionProvider.overrideWithValue(shown),
        ],
        child: WidgetsApp(
          color: HColors.bg0,
          locale: const Locale('en'),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (BuildContext context, Widget? _) => HTheme(
            tokens: HTokens.dark,
            child: Overlay(
              initialEntries: <OverlayEntry>[
                OverlayEntry(
                  builder: (BuildContext context) =>
                      const Column(children: <Widget>[StatusChipRow()]),
                ),
              ],
            ),
          ),
        ),
      ),
    );
    await tester.pump();
    expect(
      _textOf(tester, StatusField.holds),
      startsWith('2 wait for a decision · 0:42'),
    );
    ProviderScope.containerOf(tester.element(find.byType(StatusChipRow)))
        .read(link.notifier)
        .set(false);
    await tester.pump();
    clock.moveTo(at.add(const Duration(seconds: 10)));
    await tester.pump(const Duration(seconds: 1));
    expect(
      _textOf(tester, StatusField.holds),
      startsWith('2 wait for a decision · 0:42'),
    );
    // Back: it counts on.
    ProviderScope.containerOf(tester.element(find.byType(StatusChipRow)))
        .read(link.notifier)
        .set(true);
    await tester.pump();
    expect(
      _textOf(tester, StatusField.holds),
      startsWith('2 wait for a decision · 0:32'),
    );
  });
}

/// Whether the connection is live, set by hand.
class _Link extends Notifier<bool> {
  @override
  bool build() => true;

  void set(bool live) => state = live;
}
