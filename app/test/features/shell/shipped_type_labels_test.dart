// Beschriftungen, die ein neuer Nutzer sieht, stehen in der mitgelieferten
// Schrift ganz da (GitHub #318): im Startfenster, in der Leiste und in der
// Kopfzeile des Verlaufs, auf Deutsch wie auf Englisch.

import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart' hide Flow;
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ipc/live_sessions_feed.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/features/history/history_metrics.dart';
import 'package:humanitl/features/history/history_table.dart';
import 'package:humanitl/features/history/history_view.dart';
import 'package:humanitl/features/setup/widgets/doctor_list.dart';
import 'package:humanitl/features/start/providers/preselection.dart';
import 'package:humanitl/features/start/start_screen.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../harness/app_harness.dart';
import '../../harness/fixed_now.dart';
import '../../harness/layout_fonts.dart';
import '../history/harness.dart';
import 'icon_rail_test.dart' show railHarness;

final DateTime _now = DateTime.utc(2026, 11, 21, 12);

ProjectEntry _project(
  String name, {
  bool missing = false,
  bool changesWaiting = false,
}) => ProjectEntry(
  projectId: 'p-$name',
  path: '/home/dev/$name',
  displayName: name,
  lastStarted: _now.subtract(const Duration(days: 2)),
  lastAgent: 'claude',
  runs: 3,
  missing: missing,
  changesWaiting: changesWaiting,
);

/// A running project no terminal is attached to.
ProjectEntry _running(String name) => ProjectEntry(
  projectId: 'p-$name',
  path: '/home/dev/$name',
  displayName: name,
  lastStarted: _now.subtract(const Duration(minutes: 5)),
  lastAgent: 'claude',
  runs: 3,
  running: true,
  sessionId: 'session-$name',
  changesWaiting: true,
);

/// Twelve requests of the running project wait for a decision.
class _Held extends LiveSessionsFeed {
  @override
  LiveSessions build() => const LiveSessions(
    current: true,
    sessions: <LiveSession>[
      LiveSession(
        sessionId: 'session-storefront',
        projectId: 'p-storefront',
        projectDir: '/home/dev/storefront',
        held: 12,
      ),
    ],
  );

  /// The shell passes on the stream of the client, which knows no session.
  @override
  void set(LiveSessions value) {}
}

/// `humanitl app` ran in the folder of the running project.
class _Chosen extends PreselectionNotifier {
  @override
  Preselection? build() => const Preselection(
    path: '/home/dev/storefront',
    projectId: 'p-storefront',
  );
}

/// The texts under [scope] that are cut off.
List<String> _cut(WidgetTester tester, Finder scope) => <String>[
  for (final RenderParagraph paragraph
      in tester.renderObjectList<RenderParagraph>(
        find.descendant(of: scope, matching: find.byType(RichText)),
      ))
    if (paragraph.didExceedMaxLines) paragraph.text.toPlainText(),
];

/// A background service whose start of a project does not answer.
class _NeverStarts extends FakeDaemonClient {
  @override
  Stream<SandboxUpdate> startSandbox({
    String? profile,
    WorkMode? workMode,
    SandboxMode? sandboxMode,
    String? backend,
    String? workDir,
    String? projectId,
  }) => StreamController<SandboxUpdate>().stream;
}

/// The start window with a project, and one whose folder is gone.
Future<void> _pumpStart(
  WidgetTester tester,
  Locale locale,
  Size size, {
  FakeDaemonClient? client,
}) async {
  tester.binding.platformDispatcher.localesTestValue = <Locale>[locale];
  addTearDown(tester.binding.platformDispatcher.clearLocalesTestValue);
  await pumpApp(
    tester,
    size: size,
    client: (client ?? FakeDaemonClient())
      ..projects = <ProjectEntry>[
        _project('storefront'),
        _project('gone', missing: true),
      ],
    startWindow: true,
    overrides: [nowProvider.overrideWith(() => FixedNow(_now))],
  );
  await tester.pump();
  await tester.pump();
}

void main() {
  setUpAll(loadLayoutFonts);

  for (final Locale locale in const <Locale>[Locale('en'), Locale('de')]) {
    for (final Size size in const <Size>[Size(900, 640), Size(1280, 800)]) {
      testWidgets('start window, $locale, ${size.width}: no label is cut', (
        WidgetTester tester,
      ) async {
        await _pumpStart(tester, locale, size);

        expect(
          find.text(lookupAppLocalizations(locale).firstStartChangeChoice),
          findsNWidgets(2),
        );
        expect(_cut(tester, find.byType(StartScreen)), isEmpty);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('side bar, $locale: every name stands whole', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(railHarness(expanded: true, locale: locale));
      await tester.pumpAndSettle();
      expect(_cut(tester, find.byKey(const Key('icon-rail'))), isEmpty);
    });

    testWidgets('setup, $locale: every heading of a check stands whole', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(
        WidgetsApp(
          color: const Color(0xFF000000),
          locale: locale,
          localizationsDelegates: <LocalizationsDelegate<Object?>>[
            ...AppLocalizations.localizationsDelegates,
            ...hLocalizationsDelegates,
          ],
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (BuildContext context, Widget? _) => HTheme(
            tokens: HThemeMode.dark.resolve(Brightness.dark),
            child: SingleChildScrollView(
              child: DoctorList(
                checks: <DoctorCheck>[
                  for (final String id in const <String>[
                    DoctorCheckId.runtimeDir,
                    DoctorCheckId.systemdUser,
                    DoctorCheckId.egress,
                    DoctorCheckId.inference,
                    DoctorCheckId.rules,
                    DoctorCheckId.agentInstall,
                  ])
                    DoctorCheck(
                      id: id,
                      status: DoctorStatus.ok,
                      evidence: 'ok',
                    ),
                ],
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(DoctorList), findsOneWidget);
      expect(_cut(tester, find.byType(DoctorList)), isEmpty);
    });
  }

  // Mutation proof: `_narrowRow` at 640 runs over between 947 and 970 px.
  testWidgets('start window, de: no width runs over', (
    WidgetTester tester,
  ) async {
    await _pumpStart(tester, const Locale('de'), const Size(900, 640));
    for (double width = 900; width <= 1300; width += 5) {
      await tester.binding.setSurfaceSize(Size(width, 640));
      await tester.pump();
      expect(tester.takeException(), isNull, reason: '$width');
      expect(_cut(tester, find.byType(StartScreen)), isEmpty, reason: '$width');
    }
  });

  // Mutation proof: the badge for a session without a terminal in the line of
  // the name; the badge of the preselected row beside the waiting requests;
  // `_sideBadge` at 26.
  testWidgets('start window, de: a running project whose requests wait', (
    WidgetTester tester,
  ) async {
    const Locale locale = Locale('de');
    final AppLocalizations l10n = lookupAppLocalizations(locale);
    tester.binding.platformDispatcher.localesTestValue = <Locale>[locale];
    addTearDown(tester.binding.platformDispatcher.clearLocalesTestValue);
    await pumpApp(
      tester,
      size: const Size(900, 640),
      client: FakeDaemonClient()
        ..projects = <ProjectEntry>[
          _running('storefront'),
          _running('atelier'),
          _project('gone', missing: true),
        ],
      startWindow: true,
      overrides: [
        nowProvider.overrideWith(() => FixedNow(_now)),
        liveSessionsProvider.overrideWith(_Held.new),
        preselectionProvider.overrideWith(_Chosen.new),
      ],
    );
    await tester.pump();
    await tester.pump();
    for (double width = 900; width <= 1300; width += 5) {
      await tester.binding.setSurfaceSize(Size(width, 640));
      await tester.pump();
      expect(tester.takeException(), isNull, reason: '$width');
      expect(find.text(l10n.startHeldBadge(12)), findsOneWidget);
      expect(find.text(l10n.startDecide), findsOneWidget);
      expect(find.text(l10n.startAttach), findsOneWidget);
      expect(find.text(l10n.startNoTerminal), findsNWidgets(2));
      // Neben zwölf wartenden Anfragen fehlen dem Namen unter 910 px ein paar
      // Punkte; der Pfad darunter steht ganz da.
      expect(
        _cut(tester, find.byType(StartScreen)),
        width < 910 ? const <String>['storefront'] : isEmpty,
        reason: '$width',
      );
      expect(
        <double>{
          for (final String name in const <String>[
            'storefront',
            'atelier',
            'gone',
          ])
            tester.getSize(find.byKey(Key('start-project-p-$name'))).height,
        },
        hasLength(1),
        reason: 'a row with badges is as high as one without',
      );
    }
  });

  // Mutation proof: `changesLeft` false; the label of the name without the
  // word for the preselected row.
  testWidgets('start window, de: changes an ended session left behind stay '
      'visible, and the row still says that it is preselected', (
    WidgetTester tester,
  ) async {
    const Locale locale = Locale('de');
    final AppLocalizations l10n = lookupAppLocalizations(locale);
    tester.binding.platformDispatcher.localesTestValue = <Locale>[locale];
    addTearDown(tester.binding.platformDispatcher.clearLocalesTestValue);
    await pumpApp(
      tester,
      size: const Size(900, 640),
      client: FakeDaemonClient()
        ..projects = <ProjectEntry>[
          _project('storefront', changesWaiting: true),
          _project('atelier'),
        ],
      startWindow: true,
      overrides: [
        nowProvider.overrideWith(() => FixedNow(_now)),
        preselectionProvider.overrideWith(_Chosen.new),
      ],
    );
    await tester.pump();
    await tester.pump();
    for (double width = 900; width <= 1300; width += 5) {
      await tester.binding.setSurfaceSize(Size(width, 640));
      await tester.pump();
      expect(tester.takeException(), isNull, reason: '$width');
      expect(find.text(l10n.startChangesWaiting), findsOneWidget);
      // As beside the waiting requests, the name yields first; its path stands
      // whole below.
      expect(
        _cut(tester, find.byType(StartScreen)),
        width < 915 ? const <String>['storefront'] : isEmpty,
        reason: '$width',
      );
    }
    expect(
      find.bySemanticsLabel(
        RegExp('storefront, ${RegExp.escape(l10n.startPreselected)}'),
      ),
      findsOneWidget,
    );
  });

  // Mutation proof: `_choiceColumn` at 140.
  testWidgets('start window, de: nothing is cut while a project starts', (
    WidgetTester tester,
  ) async {
    await _pumpStart(
      tester,
      const Locale('de'),
      const Size(1280, 800),
      client: _NeverStarts(),
    );
    await tester.tap(find.byKey(const Key('start-start-p-storefront')));
    await tester.pump();
    await tester.pump();
    expect(
      find.text(lookupAppLocalizations(const Locale('de')).startStarting),
      findsOneWidget,
    );
    expect(_cut(tester, find.byType(StartScreen)), isEmpty);
    expect(tester.takeException(), isNull);
  });

  // Mutation proof: a cut at the end instead of in the middle.
  testWidgets('a long host in the history keeps the end that says whose it is, '
      'and one that fits stands whole', (WidgetTester tester) async {
    final FakeDaemonClient client = FakeDaemonClient.history(count: 3);
    final List<String> hosts = <String>[
      'raw.githubusercontent.com.example.org',
      'generativelanguage.googleapis.com',
      'api.github.com',
    ];
    for (final (int i, Flow flow)
        in client.state.flows.values.toList().indexed) {
      client.state.flows[flow.id] = flow.copyWith(
        authority: Authority(host: hosts[i], port: 443),
      );
    }
    await pumpHistory(tester, client: client);
    String shown(String host) => tester
        .widget<Text>(
          find.descendant(
            of: find.byWidgetPredicate(
              (Widget widget) =>
                  widget is HMiddleEllipsis && widget.text == host,
            ),
            matching: find.byType(Text),
          ),
        )
        .data!;
    final String foreign = shown(hosts[0]);
    expect(foreign, startsWith('raw.'));
    expect(foreign, contains(HMiddleEllipsis.ellipsis));
    expect(foreign, endsWith('.example.org'));
    expect(shown(hosts[1]), endsWith('googleapis.com'));
    expect(shown(hosts[2]), hosts[2]);
    for (final RenderParagraph paragraph
        in tester.renderObjectList<RenderParagraph>(
          find.descendant(
            of: find.byType(HMiddleEllipsis),
            matching: find.byType(RichText),
          ),
        )) {
      expect(
        paragraph.getMaxIntrinsicWidth(double.infinity),
        lessThanOrEqualTo(paragraph.size.width),
        reason: paragraph.text.toPlainText(),
      );
    }
  });

  testWidgets('the size column of the history holds its longest value', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = FakeDaemonClient.history(count: 24);
    await pumpHistory(tester, client: client);
    expect(
      _cut(
        tester,
        find.byType(HistoryTable),
      ).where((String text) => text == 'State' || text.contains(' / ')),
      isEmpty,
    );
    final Flow flow = client.state.flows.values.first;
    for (final int bytes in <int>[
      999,
      9949,
      999499,
      999500,
      999999,
      999499999,
    ]) {
      final TextPainter pair = TextPainter(
        text: TextSpan(
          text: formatHistorySizePair(
            flow.copyWith(requestSize: bytes, responseSize: bytes),
            unknown: '',
          ),
          style: HTokens.dark.typography.mono12,
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      addTearDown(pair.dispose);
      expect(
        pair.width,
        lessThanOrEqualTo(HistoryColumn.size.width - historyCellGap),
        reason: '$bytes',
      );
    }
  });
}
