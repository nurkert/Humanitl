// Der Start der App, solange kein Hintergrunddienst antwortet (GitHub #317):
// die Begrüßung auf einem neuen Rechner, die Übersicht auf jedem anderen, und
// was nach dem Start des Dienstes folgt.

import 'dart:async';
import 'dart:io';

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/app.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_diagnostics.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/daemon_client.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/diagnostic_severity.dart';
import 'package:humanitl/core/ui/fix_control.dart';
import 'package:humanitl/core/ui_state/ui_state_file.dart';
import 'package:humanitl/features/onboarding/cold_welcome.dart';
import 'package:humanitl/features/onboarding/onboarding_controller.dart';
import 'package:humanitl/features/shell/widgets/cold_start.dart';
import 'package:humanitl/l10n/generated/app_localizations_en.dart';

final AppLocalizationsEn _en = AppLocalizationsEn();

Finder _key(String key) => find.byWidgetPredicate(
  (Widget w) =>
      w.key is ValueKey<String> && (w.key! as ValueKey<String>).value == key,
);

/// Ein Rechner, dessen Dienst erst läuft, wenn ihn jemand startet.
class _Machine extends FakeDaemonClient {
  bool runs = false;

  /// Der Dienst startet und antwortet doch nie.
  bool mute = false;

  /// Womit `Onboarding` scheitert, eines nach dem anderen.
  final List<DaemonException> refuses = <DaemonException>[];

  /// Hält die erste Antwort auf `Onboarding` auf.
  Completer<void>? holdsAnswer;

  DaemonException get _down => DaemonException(
    ClientDiagnostics.daemonUnreachable(
      socketPath: FakeDaemonClient.defaultSocket,
      detail: 'connection refused',
    ),
  );

  @override
  Future<DaemonInfo> getInfo() async =>
      runs && !mute ? super.getInfo() : throw _down;

  @override
  Future<DoctorReport> doctor() async => runs ? super.doctor() : throw _down;

  @override
  Future<OnboardingStatus?> onboarding(OnboardingOp op) async {
    if (!runs) {
      throw _down;
    }
    await holdsAnswer?.future;
    if (refuses.isNotEmpty) {
      throw refuses.removeAt(0);
    }
    return super.onboarding(op);
  }
}

/// Startet die App und gibt, was `ui-state.json` hält.
Future<(_Machine, UiStateFile, List<int>)> _open(
  WidgetTester tester, {
  bool fresh = true,
  bool finished = false,
  Diagnostic? failure,
  ServiceInstaller? installer,
  String? stored,
  void Function(_Machine)? machine,
}) async {
  await tester.binding.setSurfaceSize(const Size(1280, 800));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  final Directory dir = Directory.systemTemp.createTempSync('humanitl-cold');
  addTearDown(() => dir.deleteSync(recursive: true));
  final UiStateFile store = UiStateFile('${dir.path}/ui-state.json');
  if (stored != null) {
    File(store.path).writeAsStringSync(stored);
  } else if (!fresh) {
    store.setValue(onboardingFinishedKey, true);
  }
  final _Machine client = _Machine()..doctorReport = fakeDoctorOk();
  if (!finished) {
    client.onboardingFinished = null;
  }
  machine?.call(client);
  final List<int> starts = <int>[];
  await tester.pumpWidget(
    ProviderScope(
      overrides: <Override>[
        uiStateFileProvider.overrideWithValue(store),
        daemonClientProvider.overrideWithValue(client),
        connectionHeartbeatProvider.overrideWithValue(null),
        connectionReconnectProvider.overrideWithValue(null),
        serviceInstallerProvider.overrideWithValue(() async {
          starts.add(1);
          if (installer != null) {
            return installer();
          }
          if (failure == null || starts.length > 1) {
            client.runs = true;
            return null;
          }
          return failure;
        }),
      ],
      child: const HumanitlApp(),
    ),
  );
  await _pass(tester);
  return (client, store, starts);
}

Future<void> _pass(WidgetTester tester, [Duration time = Duration.zero]) async {
  await tester.pump(time);
  for (int i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 1));
  }
}

Future<void> _tap(WidgetTester tester, String key) async {
  await tester.ensureVisible(_key(key));
  await tester.tap(_key(key));
  await _pass(tester);
}

/// Was `humanitl --json daemon install` ohne Nutzersitzung schreibt
/// (`no_user_session` in `daemon/bin/humanitl/src/cmd/daemon.rs`).
const String _noUserSession =
    '{"code":"DAEMON_010","severity":"blocking",'
    '"title":"No systemd user session",'
    '"why":"XDG_RUNTIME_DIR is not set here",'
    r'"fix":{"kind":"copy_command","command":"loginctl enable-linger $USER"},'
    '"docs":"#daemon_010"}';

/// Der Dienst antwortet und lehnt ab.
const DaemonException _broken = DaemonException(
  Diagnostic(
    code: 'CONFIG_001',
    severity: Severity.error,
    why: 'config.toml is not valid TOML',
  ),
);

void main() {
  group('a new computer', () {
    // Gegenprobe: Ohne `serviceSeenProvider` steht hier die Übersicht.
    testWidgets('the welcome comes first and says what a click starts', (
      WidgetTester tester,
    ) async {
      final (_, _, List<int> starts) = await _open(tester);
      expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
      expect(find.text(_en.serviceStartExplain), findsOneWidget);
      expect(find.textContaining('DAEMON_001'), findsNothing);
      expect(find.textContaining('/'), findsNothing);
      expect(starts, isEmpty);
    });

    for (final String stored in <String>['{"broken', '[]', '{}']) {
      testWidgets('a memory of $stored counts as none', (
        WidgetTester tester,
      ) async {
        await _open(tester, stored: stored);
        expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('an unfinished first run, as last answered, counts as new', (
      WidgetTester tester,
    ) async {
      await _open(tester, stored: '{"onboarding.finished": false}');
      expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
    });

    testWidgets('so does one where only the size was changed', (
      WidgetTester tester,
    ) async {
      await _open(tester, stored: '{"uiScale": 1.2}');
      expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
    });

    // Gegenprobe: Ohne die Wahl in `first` steht die Begrüßung ein zweites
    // Mal da.
    testWidgets('Set up: starts the service and goes on to the isolation', (
      WidgetTester tester,
    ) async {
      final (_, UiStateFile store, List<int> starts) = await _open(tester);
      await _tap(tester, 'onboarding-primary');
      expect(starts, hasLength(1));
      await _pass(tester);
      expect(find.text(_en.onboardingWelcomeLead), findsNothing);
      expect(find.byKey(const Key('onboarding-back')), findsOneWidget);
      expect(store.read()[onboardingFinishedKey], isFalse);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('Enter does the same', (WidgetTester tester) async {
      final (_, _, List<int> starts) = await _open(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _pass(tester);
      expect(starts, hasLength(1));
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('Skip: finishes with the strict defaults', (
      WidgetTester tester,
    ) async {
      final (_Machine client, _, List<int> starts) = await _open(tester);
      await _tap(tester, 'onboarding-skip');
      await _pass(tester);
      expect(starts, hasLength(1));
      expect(client.onboardingFinished, isNotNull);
      expect(_key('start-projects'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('finished before: straight to the start window, no overview', (
      WidgetTester tester,
    ) async {
      final (_Machine client, _, _) = await _open(tester, finished: true);
      client.holdsAnswer = Completer<void>();
      await _tap(tester, 'onboarding-primary');
      expect(find.byType(SetupOverview), findsNothing);
      expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
      client.holdsAnswer!.complete();
      await _pass(tester);
      expect(find.byType(SetupOverview), findsNothing);
      expect(_key('start-projects'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('a late first answer: the welcome stays and says so', (
      WidgetTester tester,
    ) async {
      final (_Machine client, _, List<int> starts) = await _open(tester);
      client.holdsAnswer = Completer<void>();
      await _tap(tester, 'onboarding-primary');
      await _pass(tester, const Duration(seconds: 20));
      expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
      expect(find.text(_en.onboardingServiceWaiting), findsOneWidget);
      expect(find.text(_en.serviceStartExplain), findsNothing);
      await tester.tap(_key('onboarding-primary'), warnIfMissed: false);
      expect(starts, hasLength(1));
      client.holdsAnswer!.complete();
      await _pass(tester);
      expect(find.byKey(const Key('onboarding-back')), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    // Gegenprobe: Ohne `sanitizeBodyText` steht das Steuerzeichen im Text.
    testWidgets(
      'a failed start stays there; exit code and log in the details',
      (WidgetTester tester) async {
        final (_, _, List<int> starts) = await _open(
          tester,
          failure: const Diagnostic(
            code: 'DAEMON_001',
            severity: Severity.error,
            why: 'humanitl exited with 3: no \u001b[31mbus',
            fix: FixAction.copyCommand(command: 'humanitl daemon install'),
          ),
        );
        await _tap(tester, 'onboarding-primary');
        expect(find.text(_en.serviceStartFailed), findsOneWidget);
        expect(find.text(_en.serviceStartReasonSetup), findsOneWidget);
        expect(find.text(_en.serviceStartNextCommand), findsOneWidget);
        expect(find.text(_en.serviceStartAgain), findsOneWidget);
        expect(find.textContaining('exited with 3'), findsNothing);
        await _tap(tester, 'service-start-details-toggle');
        expect(find.textContaining('exited with 3'), findsOneWidget);
        expect(find.textContaining('\u001b'), findsNothing);
        expect(find.text('humanitl daemon install'), findsOneWidget);
        await _tap(tester, 'onboarding-primary');
        expect(starts, hasLength(2));
        expect(find.byKey(const Key('onboarding-back')), findsOneWidget);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    testWidgets('installed, but nothing answers: it fails after a while', (
      WidgetTester tester,
    ) async {
      final (_Machine client, _, _) = await _open(tester);
      // Der Installer meldet Erfolg, der Dienst bleibt weg.
      client.mute = true;
      await _tap(tester, 'onboarding-primary');
      expect(find.text(_en.serviceStarting), findsOneWidget);
      await _pass(tester, const Duration(seconds: 11));
      expect(find.text(_en.serviceStartFailed), findsOneWidget);
      expect(find.text(_en.serviceStartReasonSilent), findsOneWidget);
      expect(find.text(_en.serviceStartNextAgain), findsOneWidget);
      await _tap(tester, 'service-start-details-toggle');
      expect(find.text(installServiceLine), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    // Gegenprobe: Ohne den Titel des Codes steht für jede Ursache derselbe
    // Satz da.
    testWidgets('no user session: its own reason, its own command', (
      WidgetTester tester,
    ) async {
      await _open(
        tester,
        installer: () => runInstallService(
          resolve: () => (path: '/opt/humanitl/bin/humanitl', refusal: null),
          run: (String _, List<String> _) async =>
              ProcessResult(1, 78, _noUserSession, ''),
        ),
      );
      await _tap(tester, 'onboarding-primary');
      expect(find.text('No systemd user session.'), findsOneWidget);
      expect(find.text(_en.serviceStartNextCommand), findsOneWidget);
      expect(find.textContaining('XDG_RUNTIME_DIR'), findsNothing);
      await _tap(tester, 'service-start-details-toggle');
      expect(find.text(r'loginctl enable-linger $USER'), findsOneWidget);
      for (final String part in <String>[
        'DAEMON_010 · ${severityLabel(_en, Severity.blocking)}',
        'XDG_RUNTIME_DIR is not set here',
        '#daemon_010',
      ]) {
        expect(find.textContaining(part), findsOneWidget, reason: part);
      }
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('a refused command line: why, and no log is promised', (
      WidgetTester tester,
    ) async {
      await _open(
        tester,
        installer: () => runInstallService(
          resolve: () => installServiceCandidate(
            runningExecutable: '/srv/shared/humanitl',
            exists: (String path) => path == '/srv/shared/bin/humanitl',
            modeOf: (String _) => 0x1ff,
          ),
        ),
      );
      await _tap(tester, 'onboarding-primary');
      expect(find.text(_en.serviceStartReasonSetup), findsOneWidget);
      expect(
        find.textContaining(RegExp('log', caseSensitive: false)),
        findsNothing,
      );
      expect(find.textContaining('/srv/shared'), findsNothing);
      await _tap(tester, 'service-start-details-toggle');
      expect(
        find.textContaining('may be written by somebody other than you'),
        findsOneWidget,
      );
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('before the click, the details name the command', (
      WidgetTester tester,
    ) async {
      await _open(tester);
      expect(find.text(installServiceLine), findsNothing);
      await _tap(tester, 'service-start-details-toggle');
      expect(find.text(installServiceLine), findsOneWidget);
      expect(_key('service-start-copy'), findsOneWidget);
    });

    // Gegenprobe: Zählt ein Fehler als Antwort, steht das Startfenster da.
    for (final (String button, String then) in <(String, String)>[
      ('onboarding-primary', 'onboarding-back'),
      ('onboarding-skip', 'start-projects'),
    ]) {
      testWidgets('the first answers fail: $button still counts', (
        WidgetTester tester,
      ) async {
        final (_Machine client, _, List<int> starts) = await _open(tester);
        client.refuses.addAll(<DaemonException>[client._down, _broken]);
        await _tap(tester, button);
        await _pass(tester);
        expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
        expect(find.text(_en.onboardingServiceWaiting), findsOneWidget);
        expect(_key('start-projects'), findsNothing);
        await _pass(tester, onboardingPollInterval);
        expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
        await _pass(tester, onboardingRefusedInterval);
        await _pass(tester);
        expect(_key(then), findsOneWidget);
        expect(client.onboardingFinished != null, then == 'start-projects');
        expect(starts, hasLength(1));
        await tester.pumpWidget(const SizedBox.shrink());
      });
    }

    testWidgets('a service that keeps refusing: the start window after a '
        'while', (WidgetTester tester) async {
      final (_Machine client, _, _) = await _open(tester);
      client.refuses.addAll(List<DaemonException>.filled(9, _broken));
      await _tap(tester, 'onboarding-primary');
      for (int i = 0; i < 4; i++) {
        expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
        await _pass(tester, onboardingRefusedInterval);
      }
      expect(_key('start-projects'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });
  });

  group('a computer that was set up', () {
    // Gegenprobe: Zählt nur der Schlüssel, steht hier die Begrüßung.
    testWidgets('by an app that did not keep the answer yet', (
      WidgetTester tester,
    ) async {
      await _open(tester, stored: '{"interceptCoachMarkSeen": true}');
      expect(find.byType(SetupOverview), findsOneWidget);
    });

    testWidgets('says what the step is for, and is calm while it starts', (
      WidgetTester tester,
    ) async {
      final (_Machine client, _, _) = await _open(
        tester,
        fresh: false,
        finished: true,
      );
      expect(find.text(_en.setupAboutDaemon), findsOneWidget);
      expect(find.text(_en.setupHeadDaemonDown), findsNothing);
      expect(find.text(_en.serviceStartExplain), findsOneWidget);
      client.mute = true;
      await _tap(tester, 'setup-service-start');
      expect(find.text(_en.serviceStateStarting), findsOneWidget);
      expect(find.text(_en.setupStateFailed), findsNothing);
      await _pass(tester, const Duration(seconds: 11));
      expect(find.text(_en.setupStateFailed), findsOneWidget);
      expect(find.text(_en.setupHeadDaemonDown), findsNothing);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('four steps, one button, no code and no path', (
      WidgetTester tester,
    ) async {
      await _open(tester, fresh: false, finished: true);
      expect(find.byType(SetupOverview), findsOneWidget);
      expect(find.text(_en.setupStateAfterService), findsNWidgets(3));
      expect(find.text(_en.serviceStart), findsOneWidget);
      expect(find.textContaining('DAEMON_001'), findsNothing);
      expect(find.textContaining('refused'), findsNothing);
      expect(_key('setup-leave'), findsNothing);
      // Nichts ist geprüft, also zählt der Satz darüber nichts.
      expect(find.text(_en.setupIntro), findsOneWidget);
      await _tap(tester, 'setup-finding-DAEMON_001-details-toggle');
      expect(find.textContaining('DAEMON_001'), findsOneWidget);
      expect(find.textContaining('refused'), findsOneWidget);
      expect(find.text(installServiceLine), findsOneWidget);
    });

    // Gegenprobe: Ohne `isOpenChoice` hält der leere Ordner die Übersicht.
    testWidgets('one click, and it goes on by itself', (
      WidgetTester tester,
    ) async {
      final (_, _, List<int> starts) = await _open(
        tester,
        fresh: false,
        finished: true,
        machine: (_Machine m) => m.sandbox = const SandboxStatus(),
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _pass(tester);
      expect(starts, hasLength(1));
      expect(find.byType(SetupOverview), findsOneWidget);
      expect(_key('setup-leave'), findsOneWidget);
      await _pass(tester, overviewLinger);
      expect(find.byType(SetupOverview), findsNothing);
      expect(_key('start-projects'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    // Gegenprobe: Ohne `overviewShownProvider` am Banner spricht es vom
    // Startfenster, das hier noch nicht steht (GitHub #325).
    testWidgets('a service lost over the overview: the banner speaks of the '
        'setup', (WidgetTester tester) async {
      final (_Machine client, _, _) = await _open(
        tester,
        fresh: false,
        finished: true,
        machine: (_Machine m) => m.doctorReport = fakeDoctorFailing(),
      );
      await _tap(tester, 'setup-service-start');
      await _pass(tester, overviewLinger);
      expect(find.byType(SetupOverview), findsOneWidget);
      client.runs = false;
      ProviderScope.containerOf(tester.element(find.byType(SetupOverview)))
          .read(connectionStateProvider.notifier)
          .retry();
      await _pass(tester, const Duration(seconds: 6));
      expect(find.byType(SetupOverview), findsOneWidget);
      expect(find.text(_en.onboardingFrozenConsequence), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    // Gegenprobe: Ohne `foldDiagnostic: failure == null` stehen zwei da.
    testWidgets('a failed start says so, with one "Details" for all of it', (
      WidgetTester tester,
    ) async {
      final (_, _, List<int> starts) = await _open(
        tester,
        fresh: false,
        finished: true,
        failure: const Diagnostic(
          code: 'DAEMON_001',
          severity: Severity.error,
          why: 'humanitl exited with 3',
        ),
      );
      await _tap(tester, 'setup-service-start');
      expect(find.text(_en.serviceStartFailed), findsOneWidget);
      expect(find.text(_en.isolationCardDetails), findsOneWidget);
      await _tap(tester, 'service-start-details-toggle');
      for (final String part in <String>[
        'DAEMON_001',
        'exited with 3',
        FakeDaemonClient.defaultSocket,
        '1 attempt failed',
      ]) {
        expect(find.textContaining(part), findsOneWidget, reason: part);
      }
      // Während des Starts war der Knopf aus und gab den Fokus her; `Enter`
      // versucht es trotzdem noch einmal.
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _pass(tester);
      expect(starts, hasLength(2));
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('a step that blocks holds it, with a way past', (
      WidgetTester tester,
    ) async {
      await _open(
        tester,
        fresh: false,
        finished: true,
        machine: (_Machine m) => m.doctorReport = fakeDoctorFailing(),
      );
      await _tap(tester, 'setup-service-start');
      await _pass(tester, overviewLinger * 3);
      expect(find.byType(SetupOverview), findsOneWidget);
      expect(find.text(_en.setupHeadSandboxFailed), findsOneWidget);
      await _tap(tester, 'setup-leave');
      expect(_key('start-projects'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('reset since: the flow follows without waiting for the steps', (
      WidgetTester tester,
    ) async {
      await _open(tester, fresh: false);
      await _tap(tester, 'setup-service-start');
      await _pass(tester);
      expect(find.text(_en.onboardingWelcomeLead), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('every control has a name of its own', (
      WidgetTester tester,
    ) async {
      final SemanticsHandle handle = tester.ensureSemantics();
      await _open(
        tester,
        fresh: false,
        finished: true,
        machine: (_Machine m) => m.doctorReport = fakeDoctorFailing(),
      );
      await _tap(tester, 'setup-service-start');
      await _pass(tester);
      final List<String> names = <String>[
        for (final SemanticsNode node
            in find.semantics
                .byPredicate((SemanticsNode n) => n.flagsCollection.isButton)
                .evaluate())
          node.label,
      ];
      expect(names, isNotEmpty);
      expect(names.toSet(), hasLength(names.length), reason: '$names');
      handle.dispose();
      await tester.pumpWidget(const SizedBox.shrink());
    });
  });
}
