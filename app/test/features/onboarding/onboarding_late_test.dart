// Der Erstlauf, wenn der Hintergrunddienst spät, eine Weile gar nicht oder
// nach einem Neustart antwortet (GitHub #274). Im Gang durch die echte App
// warf eine einzige späte Antwort die Strecke auf Schritt 2 zurück, und der
// zweite Agent wurde nie installiert.
//
// Geprüft wird jeder Schritt: Er bleibt stehen, sagt es leise, geht mit der
// Antwort weiter, und die Warteschlange der Installationen übersteht es,
// auch über die Strecke hinaus. Dazu, was die Strecke zwischen zwei Starts
// der App behält (#269), und die Frage vor dem Schließen.

import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/core/ui_state/ui_state_file.dart';
import 'package:humanitl/features/onboarding/onboarding_memory.dart';
import 'package:humanitl/features/onboarding/onboarding_queue.dart';

import '../tray/fixtures.dart';
import 'onboarding_service.dart';

void main() {
  // Jeder Schritt, der auf eine Antwort wartet: wie man hinkommt, was man
  // drückt, woran man den alten und den neuen Schritt erkennt.
  final List<(String, Future<void> Function(WidgetTester), Finder, Finder)>
  steps = <(String, Future<void> Function(WidgetTester), Finder, Finder)>[
    (
      'isolation',
      (WidgetTester tester) async {
        await tapOn(tester, primaryButton);
        await tapOn(tester, keyOf('onboarding-isolation-namespaces'));
      },
      keyOf('onboarding-isolation-cards'),
      keyOf('onboarding-agent-alpha'),
    ),
    (
      'agents, on to the installs',
      (WidgetTester tester) async {
        await toAgents(tester);
        await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
      },
      keyOf('onboarding-agent-alpha'),
      keyOf('onboarding-install-alpha'),
    ),
    (
      'agents, none chosen',
      toAgents,
      keyOf('onboarding-agent-alpha'),
      keyOf('onboarding-ready-settings'),
    ),
  ];

  // Mutation proof: showing the finding of `_measure`, `_writeSources` or
  // `_finish` for a lost answer, as before, brings the refusal line.
  for (final (
        String name,
        Future<void> Function(WidgetTester) reach,
        Finder here,
        Finder there,
      )
      in steps) {
    for (final ServiceMode mode in <ServiceMode>[
      ServiceMode.late,
      ServiceMode.timeout,
      ServiceMode.gone,
    ]) {
      testWidgets('$name: ${mode.name}, the step waits and goes on', (
        WidgetTester tester,
      ) async {
        final SlowFake fake = SlowFake();
        await pumpFlow(tester, fake);
        await reach(tester);
        fake.mode = mode;
        await tapOn(tester, primaryButton);
        await letPass(tester, const Duration(seconds: 40));
        expect(here, findsOneWidget);
        expect(there, findsNothing);
        expect(refusalTitle, findsNothing);
        expect(
          tester.widget<Text>(waitingLine).data,
          enTexts.onboardingServiceWaiting,
        );
        fake.answer();
        await letPass(tester, const Duration(seconds: 2));
        expect(there, findsOneWidget);
        expect(waitingLine, findsNothing);
        await tester.pumpWidget(const SizedBox.shrink());
      });
    }
  }

  // Der Fund aus der echten App: Alpha wird installiert, Beta wartet, die
  // Lesung kommt nicht rechtzeitig.
  //
  // Mutation proof: without the `_schedule()` for a lost read the queue
  // stops and Beta is never started.
  for (final ServiceMode mode in <ServiceMode>[
    ServiceMode.late,
    ServiceMode.timeout,
    ServiceMode.gone,
  ]) {
    testWidgets('install: ${mode.name}, the queue survives', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake);
      await toInstall(tester);
      fake.mode = mode;
      await letPass(tester, const Duration(seconds: 40));
      expect(rowState(tester, 'alpha'), 'Installing…');
      expect(refusalTitle, findsNothing);
      expect(waitingLine, findsOneWidget);
      fake
        ..answer()
        ..finishAgentRun('alpha');
      await letPass(tester, const Duration(seconds: 3));
      expect(waitingLine, findsNothing);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      fake.finishAgentRun('beta');
      await letPass(tester, const Duration(seconds: 3));
      expect(rowState(tester, 'beta'), isNot('Waiting'));
      expect(fake.runs, hasLength(2));
      await tester.pumpWidget(const SizedBox.shrink());
    });
  }

  // `finish` kam an, seine Antwort nicht: kein Sprung zu Schritt 2.
  //
  // Mutation proof: sending every `DaemonException` of `_finish` to the
  // isolation screen brings its cards.
  testWidgets('install: a lost finish keeps the screen, then goes on', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    await pumpFlow(tester, fake);
    await toInstall(tester);
    fake.finishAgentRun('alpha');
    await letPass(tester, const Duration(seconds: 2));
    await tester.enterText(keyOf('onboarding-install-alpha-input'), 'sk-test');
    await tapOn(tester, keyOf('onboarding-install-alpha-submit'));
    expect(rowState(tester, 'alpha'), 'Ready');
    fake.mode = ServiceMode.timeout;
    await tapOn(tester, primaryButton);
    await letPass(tester, const Duration(seconds: 10));
    expect(keyOf('onboarding-isolation-cards'), findsNothing);
    expect(keyOf('onboarding-install-alpha'), findsOneWidget);
    expect(waitingLine, findsOneWidget);
    fake.answer();
    await letPass(tester, const Duration(seconds: 2));
    expect(keyOf('onboarding-ready-command'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('Skip waits too and then leads to the start window', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    await pumpFlow(tester, fake);
    fake.mode = ServiceMode.gone;
    await tapOn(tester, keyOf('onboarding-skip'));
    await letPass(tester, const Duration(seconds: 5));
    expect(welcomeLead, findsOneWidget);
    expect(waitingLine, findsOneWidget);
    fake.answer();
    await letPass(tester, const Duration(seconds: 2));
    expect(keyOf('start-projects'), findsOneWidget);
    expect(fake.runs, isEmpty);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('Back leaves a step that waits, and its answer changes nothing', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    await pumpFlow(tester, fake);
    await toAgents(tester);
    fake.mode = ServiceMode.late;
    await tapOn(tester, primaryButton);
    await letPass(tester, const Duration(seconds: 4));
    await tapOn(tester, keyOf('onboarding-back'));
    expect(keyOf('onboarding-isolation-cards'), findsOneWidget);
    expect(waitingLine, findsNothing);
    fake.answer();
    await letPass(tester, const Duration(seconds: 2));
    expect(keyOf('onboarding-isolation-cards'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('without a connection the banner speaks, not the footer', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    final ProviderContainer container = await pumpFlow(tester, fake);
    await toAgents(tester);
    fake.mode = ServiceMode.gone;
    container.read(linkSwitch.notifier).set(live: false);
    await tapOn(tester, primaryButton);
    await letPass(tester, const Duration(seconds: 6));
    expect(waitingLine, findsNothing);
    expect(keyOf('onboarding-agent-alpha'), findsOneWidget);
    fake.answer();
    container.read(linkSwitch.notifier).set(live: true);
    await tester.pump();
    await tester.pump();
    expect(keyOf('onboarding-ready-settings'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  // „… folgen, solange Humanitl offen ist" ist wahr: auf dem letzten
  // Bildschirm und im Startfenster.
  //
  // Mutation proof: limiting `nextRun` to the install screen again leaves
  // Beta waiting on the ready screen; dropping `take` in `leave()` leaves it
  // waiting behind the start window.
  for (final bool left in <bool>[false, true]) {
    testWidgets(
      'the waiting agent is installed ${left ? 'after the flow' : 'on the ready screen'}',
      (WidgetTester tester) async {
        final SlowFake again = SlowFake()
          ..agentsStatus = AgentsStatus(
            agents: <AgentDepot>[
              for (final String id in <String>['alpha', 'beta', 'gamma'])
                FakeAgents.fakeAgent(
                  id,
                  id,
                  depotSupported: true,
                  capabilities: const AgentCapabilities(isolatedInstall: true),
                ),
            ],
          );
        final ProviderContainer now = await pumpFlow(tester, again);
        await toAgents(tester);
        for (final String id in <String>['alpha', 'beta', 'gamma']) {
          await tapOn(tester, keyOf('onboarding-agent-$id-use'));
        }
        await tapOn(tester, primaryButton);
        await letPass(tester, const Duration(seconds: 1));
        again.finishAgentRun('alpha');
        await letPass(tester, const Duration(seconds: 2));
        expect(
          tester.widget<Text>(keyOf('onboarding-install-meanwhile')).data,
          enTexts.onboardingInstallMeanwhileBoth('beta'),
        );
        await tapOn(tester, primaryButton);
        expect(
          tester.widget<Text>(keyOf('onboarding-ready-skipped-gamma')).data,
          enTexts.onboardingReadyFollows('gamma'),
        );
        if (left) {
          await tapOn(tester, primaryButton);
          expect(keyOf('start-projects'), findsOneWidget);
          expect(now.read(installQueueProvider), <String>['gamma']);
          again.mode = ServiceMode.gone;
          await letPass(tester, const Duration(seconds: 6));
          expect(now.read(installQueueProvider), <String>['gamma']);
          again.answer();
        }
        await letPass(tester, const Duration(seconds: 5));
        expect(again.runs, <String>['install:alpha', 'install:beta']);
        again.finishAgentRun('beta');
        await letPass(tester, const Duration(seconds: 5));
        expect(again.runs, <String>[
          'install:alpha',
          'install:beta',
          'install:gamma',
        ]);
        again.finishAgentRun('gamma');
        await letPass(tester, const Duration(seconds: 5));
        expect(again.runs, hasLength(3));
        expect(now.read(installQueueProvider), isEmpty);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );
  }

  testWidgets('a choice about updates waits for its answer and stands', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    fake.onboardingVersionHosts = <String, List<String>>{
      'alpha': <String>['versions.example.org'],
    };
    await pumpFlow(tester, fake);
    await toInstall(tester);
    fake.finishAgentRun('alpha');
    await letPass(tester, const Duration(seconds: 2));
    fake.finishAgentRun('beta');
    await letPass(tester, const Duration(seconds: 2));
    for (final String id in <String>['alpha', 'beta']) {
      await tapOn(tester, keyOf('onboarding-install-$id-later'));
    }
    await tapOn(tester, primaryButton);
    fake.mode = ServiceMode.gone;
    await tapOn(tester, find.text(enTexts.onboardingUpdatesNotify));
    await letPass(tester, const Duration(seconds: 5));
    expect(keyOf('onboarding-updates-refusal'), findsNothing);
    expect(waitingLine, findsOneWidget);
    fake.answer();
    await letPass(tester, const Duration(seconds: 2));
    expect(
      tester.widget<Text>(keyOf('onboarding-updates-help')).data,
      enTexts.onboardingUpdatesNotifyHelp,
    );
    await tester.pumpWidget(const SizedBox.shrink());
  });

  // Mutation proof: without `look()` on the resumed window the row stays
  // "Install failed".
  testWidgets('an agent installed in a terminal is noticed on coming back', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake()
      ..agentsRefusals[AgentsOpKind.install] = const Diagnostic(
        code: 'AGENT_021',
        severity: Severity.error,
        why: 'npm is missing',
      );
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
    await tapOn(tester, primaryButton);
    await letPass(tester, const Duration(seconds: 2));
    expect(rowState(tester, 'alpha'), 'Install failed');
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    // Im Terminal: `humanitl agents install alpha`.
    await fake.agents(const AgentsOp.install('alpha'));
    fake.finishAgentRun('alpha');
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await letPass(tester, const Duration(seconds: 1));
    expect(rowState(tester, 'alpha'), isNot('Install failed'));
    expect(keyOf('onboarding-install-alpha-input'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  group('the next start of the app', () {
    // Mutation proof: beginning with a bare `OnboardingSession(status:)`
    // shows the welcome screen.
    testWidgets('goes on at the step with the level and the agents', (
      WidgetTester tester,
    ) async {
      final UiStateFile store = tempStore();
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake, store: store);
      await toAgents(tester);
      await tapOn(tester, keyOf('onboarding-agent-beta-use'));
      await tester.pumpWidget(const SizedBox.shrink());

      await pumpFlow(tester, fake, store: store);
      await letPass(tester, const Duration(seconds: 1));
      expect(welcomeLead, findsNothing);
      expect(
        tester.widget<HCheckbox>(keyOf('onboarding-agent-beta-use')).value,
        isTrue,
      );
      expect(
        tester.widget<HCheckbox>(keyOf('onboarding-agent-alpha-use')).value,
        isFalse,
      );
      expect(fake.onboardingCalls.last.level, IsolationLevel.namespaces);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('shows the run that goes on in the service', (
      WidgetTester tester,
    ) async {
      final UiStateFile store = tempStore();
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake, store: store);
      await toInstall(tester);
      await tester.pumpWidget(const SizedBox.shrink());

      await pumpFlow(tester, fake, store: store);
      await letPass(tester, const Duration(seconds: 1));
      expect(rowState(tester, 'alpha'), 'Installing…');
      fake.finishAgentRun('alpha');
      await letPass(tester, const Duration(seconds: 3));
      // Mehr startet erst ein Klick (`onboarding_interrupted_test.dart`).
      expect(fake.runs, <String>['install:alpha']);
      expect(rowState(tester, 'beta'), 'Waiting');
      await tester.pumpWidget(const SizedBox.shrink());
    });

    // Nichts geht hinaus, weil die App aufging.
    //
    // Mutation proof: resuming on the install screen in every case starts
    // Beta without a click.
    testWidgets('starts no install by itself', (WidgetTester tester) async {
      final UiStateFile store = tempStore();
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake, store: store);
      await toInstall(tester);
      await tester.pumpWidget(const SizedBox.shrink());
      fake.finishAgentRun('alpha');

      await pumpFlow(tester, fake, store: store);
      await letPass(tester, const Duration(seconds: 5));
      expect(fake.runs, <String>['install:alpha']);
      expect(
        tester.widget<HCheckbox>(keyOf('onboarding-agent-beta-use')).value,
        isTrue,
      );
      await tapOn(tester, primaryButton);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets('comes back to a sign-in with everything installed', (
      WidgetTester tester,
    ) async {
      final UiStateFile store = tempStore();
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake, store: store);
      await toInstall(tester);
      fake.finishAgentRun('alpha');
      await letPass(tester, const Duration(seconds: 2));
      fake.finishAgentRun('beta');
      await letPass(tester, const Duration(seconds: 2));
      await tester.pumpWidget(const SizedBox.shrink());

      await pumpFlow(tester, fake, store: store);
      await letPass(tester, const Duration(seconds: 1));
      expect(keyOf('onboarding-install-alpha-input'), findsOneWidget);
      expect(fake.runs, hasLength(2));
      await tester.pumpWidget(const SizedBox.shrink());
    });

    // #269: Ein neuer Durchlauf beginnt mit der letzten Wahl, nicht mit
    // allem, was installiert ist.
    //
    // Mutation proof: dropping `uses` from what `rememberWalk` keeps after
    // `finish` ticks Beta again.
    testWidgets('a new pass starts from the agents chosen last', (
      WidgetTester tester,
    ) async {
      final UiStateFile store = tempStore();
      final SlowFake fake = SlowFake();
      for (final String id in <String>['alpha', 'beta']) {
        await fake.agents(AgentsOp.install(id));
        fake.finishAgentRun(id);
      }
      await pumpFlow(tester, fake, store: store);
      await toAgents(tester);
      bool? use(String id) =>
          tester.widget<HCheckbox>(keyOf('onboarding-agent-$id-use')).value;
      expect(use('beta'), isTrue);
      await tapOn(tester, keyOf('onboarding-agent-beta-use'));
      await tapOn(tester, primaryButton);
      await letPass(tester, const Duration(seconds: 1));
      await tapOn(tester, keyOf('onboarding-install-alpha-later'));
      await tapOn(tester, primaryButton);
      expect(keyOf('onboarding-ready-settings'), findsOneWidget);
      // Ein zurückgestellter Agent nennt, wie man ihn später anmeldet.
      expect(
        tester.widget<Text>(keyOf('onboarding-ready-skipped-alpha')).data,
        contains('humanitl agents login alpha'),
      );
      await tester.pumpWidget(const SizedBox.shrink());

      fake.onboardingFinished = null;
      await pumpFlow(tester, fake, store: store);
      expect(welcomeLead, findsOneWidget);
      await toAgents(tester);
      expect(use('alpha'), isTrue);
      expect(use('beta'), isFalse);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    test('a stored walk nobody can read starts at the welcome screen', () {
      final OnboardingStatus status = OnboardingStatus(
        backends: SlowFake().sandboxBackendList,
        recommended: IsolationLevel.namespaces,
      );
      for (final Object? stored in <Object?>[
        null,
        'x',
        <String, Object?>{
          'step': 7,
          'uses': <String>['a'],
        },
        <String, Object?>{
          'step': 'later',
          'uses': <String, Object?>{'gone': true},
        },
      ]) {
        final walk = resumeWalk(status, stored);
        expect(walk.step.name, 'welcome', reason: '$stored');
        expect(walk.uses, isEmpty, reason: '$stored');
      }
    });

    testWidgets('no code and no key gets into the file', (
      WidgetTester tester,
    ) async {
      final UiStateFile store = tempStore();
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake, store: store);
      await toInstall(tester);
      fake.finishAgentRun('alpha');
      await letPass(tester, const Duration(seconds: 2));
      await tester.enterText(
        keyOf('onboarding-install-alpha-input'),
        'sk-secret',
      );
      await tapOn(tester, keyOf('onboarding-install-alpha-submit'));
      expect(jsonEncode(store.read()), isNot(contains('sk-secret')));
      expect(store.read()[onboardingWalkKey], isNotNull);
      await tester.pumpWidget(const SizedBox.shrink());
    });
  });

  group('the window buttons', () {
    // Mutation proof: without `descendantsAreTraversable: false` the focus
    // reaches the buttons after Continue.
    testWidgets('Tab passes them by, a screen reader does not', (
      WidgetTester tester,
    ) async {
      final SemanticsHandle handle = tester.ensureSemantics();
      final FakeDesktop desktop = FakeDesktop();
      await pumpFlow(tester, SlowFake(), desktop: desktop);
      for (int i = 0; i < 12; i++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.tab);
        await tester.pump();
        final BuildContext at = FocusManager.instance.primaryFocus!.context!;
        expect(
          at.findAncestorWidgetOfExactType<HIconButton>(),
          isNull,
          reason: 'stop $i',
        );
      }
      for (final String label in <String>[
        enTexts.shellWindowMinimize,
        enTexts.shellWindowMaximize,
        enTexts.shellWindowClose,
      ]) {
        expect(find.bySemanticsLabel(label), findsOneWidget);
      }
      await tester.tap(keyOf('window-close'));
      await tester.pump();
      expect(desktop.window.closes, 1, reason: 'nothing is installed yet');
      handle.dispose();
      await tester.pumpWidget(const SizedBox.shrink());
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

    // Mutation proof: `askBeforeClose` answering false closes at once.
    testWidgets('closing during an install asks once', (
      WidgetTester tester,
    ) async {
      final FakeDesktop desktop = FakeDesktop();
      await pumpFlow(tester, SlowFake(), desktop: desktop);
      await toInstall(tester);
      await tapOn(tester, keyOf('window-close'));
      expect(desktop.window.closes, 0);
      expect(keyOf('onboarding-close'), findsOneWidget);
      expect(
        find.text(enTexts.onboardingCloseRunning('Alpha')),
        findsOneWidget,
      );
      expect(find.text(enTexts.onboardingCloseWaiting), findsOneWidget);
      await tapOn(tester, keyOf('onboarding-close-stay'));
      expect(keyOf('onboarding-close'), findsNothing);
      await tapOn(tester, keyOf('window-close'));
      await tapOn(tester, keyOf('onboarding-close-yes'));
      expect(desktop.window.closes, 1);
      await tester.pumpWidget(const SizedBox.shrink());
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));
  });
}
