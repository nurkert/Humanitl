// Was der Erstlauf sagt und tut, wenn ein Lauf ohne Ergebnis verschwindet
// (GitHub #274): Der Hintergrunddienst hält seine Läufe nur im Speicher, ein
// Neustart verliert sie, und ein Abbruch im Terminal sagt auch nichts. Dazu,
// was die Person währenddessen entscheidet: später anmelden, zurück, die
// Installation anderswo abbrechen, das Fenster schließen.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ui/session_view.dart';
import 'package:humanitl/core/ui_state/ui_state_file.dart';
import 'package:humanitl/features/onboarding/onboarding_controller.dart';
import 'package:humanitl/features/onboarding/onboarding_queue.dart';
import 'package:humanitl/features/shell/widgets/header_bar.dart';

import '../tray/fixtures.dart';
import 'onboarding_service.dart';

const Duration _second = Duration(seconds: 1);

/// Alpha allein gewählt, seine Installation läuft.
Future<void> _alphaInstalls(WidgetTester tester) async {
  await toAgents(tester);
  await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
  await tapOn(tester, primaryButton);
  await letPass(tester, _second);
  expect(rowState(tester, 'alpha'), 'Installing…');
}

/// Alpha ist installiert, seine Anmeldung läuft.
Future<void> _alphaSignsIn(WidgetTester tester, SlowFake fake) async {
  await _alphaInstalls(tester);
  fake.finishAgentRun('alpha');
  await letPass(tester, _second * 3);
  expect(rowState(tester, 'alpha'), enTexts.onboardingRowSigningIn);
  expect(fake.runs, <String>['install:alpha', 'login:alpha']);
}

/// Alpha ist fertig, Beta wird installiert, und der letzte Bildschirm steht.
Future<void> _toReady(WidgetTester tester, SlowFake fake) async {
  await toInstall(tester);
  fake.finishAgentRun('alpha');
  await letPass(tester, _second * 2);
  await tapOn(tester, primaryButton);
  expect(keyOf('onboarding-ready-settings'), findsOneWidget);
}

Future<void> _end(WidgetTester tester) =>
    tester.pumpWidget(const SizedBox.shrink());

void main() {
  // GitHub #320, through the screens: after the install the row is ready, and
  // the background service gets no sign-in run.
  for (final AgentLoginFlow flow in <AgentLoginFlow>[
    AgentLoginFlow.pastedCode,
    AgentLoginFlow.deviceCode,
    AgentLoginFlow.apiKey,
  ]) {
    testWidgets('on the model server an installed agent is ready '
        '(${flow.name})', (WidgetTester tester) async {
      final SlowFake fake = SlowFake(loginFlow: flow, usesModelServer: true);
      await pumpFlow(tester, fake);
      await _alphaInstalls(tester);
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 4);
      expect(rowState(tester, 'alpha'), enTexts.onboardingRowReady);
      expect(keyOf('onboarding-install-alpha-input'), findsNothing);
      expect(fake.runs, <String>['install:alpha']);
      await _end(tester);
    });
  }

  group('a run without a result', () {
    // Mutation proof: `interruptedIn` answering nothing leaves the row on
    // "Waiting" without a button.
    for (final bool cancelled in <bool>[false, true]) {
      testWidgets(
        '${cancelled ? 'cancelled in a terminal' : 'lost in a restart'}: '
        'the row says so, and only Try again installs',
        (WidgetTester tester) async {
          final SlowFake fake = SlowFake();
          await pumpFlow(tester, fake);
          await _alphaInstalls(tester);
          if (cancelled) {
            await fake.agents(const AgentsOp.cancel('alpha'));
          } else {
            fake.loseAgentRuns();
          }
          await letPass(tester, _second * 6);
          expect(rowState(tester, 'alpha'), enTexts.onboardingRowInterrupted);
          expect(
            find.text(enTexts.onboardingInstallInterrupted),
            findsOneWidget,
          );
          expect(fake.runs, <String>['install:alpha']);
          await tapOn(tester, keyOf('onboarding-install-alpha-retry'));
          await letPass(tester, _second);
          expect(rowState(tester, 'alpha'), 'Installing…');
          expect(fake.runs, <String>['install:alpha', 'install:alpha']);
          fake.finishAgentRun('alpha');
          await letPass(tester, _second * 2);
          expect(keyOf('onboarding-install-alpha-input'), findsOneWidget);
          await _end(tester);
        },
      );
    }

    testWidgets('the others go on, and an interrupted one can be skipped', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake);
      await toInstall(tester);
      await fake.agents(const AgentsOp.cancel('alpha'));
      await letPass(tester, _second * 3);
      expect(rowState(tester, 'alpha'), enTexts.onboardingRowInterrupted);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      await tapOn(tester, keyOf('onboarding-install-alpha-skip'));
      expect(rowState(tester, 'alpha'), enTexts.onboardingRowSkipped);
      await _end(tester);
    });

    testWidgets('a sign-in: Sign in again, never by itself', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.pastedCode);
      await pumpFlow(tester, fake);
      await _alphaSignsIn(tester, fake);
      fake.loseAgentRuns();
      await letPass(tester, _second * 6);
      expect(rowState(tester, 'alpha'), enTexts.onboardingRowSignInEnded);
      expect(find.text(enTexts.onboardingSignInInterrupted), findsOneWidget);
      expect(fake.runs, hasLength(2));
      await tapOn(tester, keyOf('onboarding-install-alpha-sign-in-again'));
      await letPass(tester, _second);
      expect(fake.runs.last, 'login:alpha');
      expect(fake.runs, hasLength(3));
      expect(rowState(tester, 'alpha'), enTexts.onboardingRowSigningIn);
      await _end(tester);
    });

    testWidgets('the last screen promises no install that nobody starts', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.terminalPrompt);
      await pumpFlow(tester, fake);
      await _toReady(tester, fake);
      fake.loseAgentRuns();
      await letPass(tester, _second * 4);
      expect(
        tester.widget<Text>(keyOf('onboarding-ready-beta-state')).data,
        enTexts.onboardingRowInterrupted,
      );
      expect(
        tester.widget<Text>(keyOf('onboarding-ready-skipped-beta')).data,
        contains('agents install beta'),
      );
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      await _end(tester);
    });
  });

  // Mutation proof: without `held` Beta starts by itself after Alpha.
  testWidgets('opening the app beside a run starts nothing further', (
    WidgetTester tester,
  ) async {
    final UiStateFile store = tempStore();
    final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.pastedCode);
    await pumpFlow(tester, fake, store: store);
    await toInstall(tester);
    await _end(tester);

    await pumpFlow(tester, fake, store: store);
    await letPass(tester, _second);
    expect(rowState(tester, 'alpha'), 'Installing…');
    fake.finishAgentRun('alpha');
    await letPass(tester, _second * 5);
    expect(fake.runs, <String>['install:alpha']);
    await tapOn(tester, keyOf('onboarding-install-go-on'));
    expect(keyOf('onboarding-install-go-on'), findsNothing);
    expect(fake.runs, <String>['install:alpha', 'install:beta']);
    fake.finishAgentRun('beta');
    await letPass(tester, _second * 3);
    expect(fake.runs.last, 'login:alpha');
    await _end(tester);
  });

  group('the queue behind the flow', () {
    late SlowFake fake;
    late FakeDesktop desktop;

    Future<ProviderContainer> toQueue(WidgetTester tester) async {
      desktop = FakeDesktop();
      fake = SlowFake(loginFlow: AgentLoginFlow.terminalPrompt)
        ..agentsStatus = AgentsStatus(
          agents: <AgentDepot>[
            for (final String id in <String>['alpha', 'beta', 'gamma'])
              SlowFake.agent(id, id, AgentLoginFlow.terminalPrompt),
          ],
        );
      final ProviderContainer container = await pumpFlow(
        tester,
        fake,
        desktop: desktop,
      );
      await toAgents(tester);
      for (final String id in <String>['alpha', 'beta', 'gamma']) {
        await tapOn(tester, keyOf('onboarding-agent-$id-use'));
      }
      await tapOn(tester, primaryButton);
      await letPass(tester, _second);
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 2);
      await tapOn(tester, primaryButton);
      await tapOn(tester, primaryButton);
      expect(keyOf('start-projects'), findsOneWidget);
      expect(container.read(installQueueProvider), <String>['gamma']);
      return container;
    }

    // Mutation proof: without the check of `cancelled` gamma is installed.
    testWidgets('ends when the running install is cancelled', (
      WidgetTester tester,
    ) async {
      final ProviderContainer container = await toQueue(tester);
      await fake.agents(const AgentsOp.cancel('beta'));
      await letPass(tester, _second * 5);
      expect(container.read(installQueueProvider), isEmpty);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      await _end(tester);
    });

    // Mutation proof: without `_inIsolation` gamma is installed.
    testWidgets('leaves out an agent whose copy on this computer was chosen', (
      WidgetTester tester,
    ) async {
      final ProviderContainer container = await toQueue(tester);
      await fake.agents(const AgentsOp.setSource('gamma', AgentSource.host));
      fake.finishAgentRun('beta');
      await letPass(tester, _second * 5);
      expect(container.read(installQueueProvider), isEmpty);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      await _end(tester);
    });

    testWidgets('closing asks while an agent waits, and no longer after', (
      WidgetTester tester,
    ) async {
      await toQueue(tester);
      await tapOn(tester, keyOf('window-close'));
      expect(desktop.window.closes, 0);
      expect(find.text(enTexts.onboardingCloseWaitingReady), findsOneWidget);
      await tapOn(tester, keyOf('onboarding-close-stay'));
      expect(keyOf('onboarding-close'), findsNothing);
      await tapOn(tester, keyOf('window-close'));
      expect(keyOf('onboarding-close'), findsOneWidget);
      fake.finishAgentRun('beta');
      await letPass(tester, _second * 5);
      expect(fake.runs.last, 'install:gamma');
      expect(keyOf('onboarding-close'), findsNothing);
      await tapOn(tester, keyOf('window-close'));
      expect(desktop.window.closes, 1);
      await _end(tester);
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

    // Mutation proof: without `asksFirst` in the header bar it closes.
    testWidgets('closing asks inside a session as well', (
      WidgetTester tester,
    ) async {
      final ProviderContainer container = await toQueue(tester);
      container
          .read(sessionViewProvider.notifier)
          .attach(const SessionView(projectPath: '/work/demo'));
      await letPass(tester, _second);
      expect(find.byType(HeaderBar), findsOneWidget);
      await tapOn(tester, keyOf('window-close'));
      expect(desktop.window.closes, 0);
      expect(find.text(enTexts.onboardingCloseWaitingReady), findsOneWidget);
      await tapOn(tester, keyOf('onboarding-close-yes'));
      expect(desktop.window.closes, 1);
      await _end(tester);
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));
  });

  // Mutation proof: without the check in `_readOnce` the question stays.
  testWidgets('the question before closing goes once nothing is open', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    await pumpFlow(tester, fake, desktop: FakeDesktop());
    await _alphaInstalls(tester);
    await tapOn(tester, keyOf('window-close'));
    expect(keyOf('onboarding-close'), findsOneWidget);
    fake.finishAgentRun('alpha');
    await letPass(tester, _second * 2);
    expect(keyOf('onboarding-close'), findsNothing);
    await _end(tester);
  }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

  // Mutation proof: without `still` the key is stored with the answer.
  testWidgets('Sign in later while a key waits: it is not stored', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    await pumpFlow(tester, fake);
    await _alphaInstalls(tester);
    fake.finishAgentRun('alpha');
    await letPass(tester, _second * 2);
    final int before = fake.setKeyLengths.length;
    fake.mode = ServiceMode.gone;
    await tester.enterText(keyOf('onboarding-install-alpha-input'), 'sk-test');
    await tapOn(tester, keyOf('onboarding-install-alpha-submit'));
    await tapOn(tester, keyOf('onboarding-install-alpha-later'));
    fake.answer();
    await letPass(tester, _second * 4);
    expect(fake.setKeyLengths, hasLength(before));
    expect(rowState(tester, 'alpha'), enTexts.onboardingRowSignInLater);
    await _end(tester);
  });

  // Mutation proof: without the checks after `_rejectionsSoFar` the code
  // reaches the background service.
  for (final (String name, void Function(SlowFake) change, bool later)
      in <(String, void Function(SlowFake), bool)>[
        ('Sign in later', (SlowFake fake) => fake.cancels = false, true),
        ('its run is gone', (SlowFake fake) => fake.loseAgentRuns(), false),
      ]) {
    testWidgets('a code waits for a read, then $name: it is not sent', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.pastedCode)
        ..agentsCallbackPaste = true;
      await pumpFlow(tester, fake);
      await _alphaSignsIn(tester, fake);
      fake.mode = ServiceMode.late;
      await tester.enterText(
        keyOf('onboarding-install-alpha-input'),
        'http://localhost:1/callback?code=x',
      );
      await tapOn(tester, keyOf('onboarding-install-alpha-submit'));
      change(fake);
      if (later) {
        await tapOn(tester, keyOf('onboarding-install-alpha-later'));
      }
      fake.answer();
      await letPass(tester, _second * 3);
      expect(
        fake.agentsCalls.where(
          (AgentsOp op) => op.kind == AgentsOpKind.deliverCallback,
        ),
        isEmpty,
      );
      expect(
        rowState(tester, 'alpha'),
        later
            ? enTexts.onboardingRowSignInLater
            : enTexts.onboardingRowSignInEnded,
      );
      await _end(tester);
    });
  }

  // Mutation proof: without the slow `_schedule` Beta is never started.
  testWidgets('a refused read shows its finding, and the installs go on', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    await pumpFlow(tester, fake);
    await toInstall(tester);
    fake.onboardingFailure = const Diagnostic(
      code: 'CONFIG_003',
      severity: Severity.error,
      why: 'config.toml does not parse',
    );
    fake.finishAgentRun('alpha');
    await letPass(tester, _second * 2);
    expect(refusalTitle, findsOneWidget);
    await letPass(tester, _second * 6);
    expect(refusalTitle, findsNothing);
    expect(fake.runs, <String>['install:alpha', 'install:beta']);
    await _end(tester);
  });

  // Mutation proof: without `_readAgain` the flow keeps the state from
  // before `finish`.
  testWidgets('Back while finish waits: the raised level is read again', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.terminalPrompt);
    final ProviderContainer container = await pumpFlow(tester, fake);
    await _alphaInstalls(tester);
    fake.finishAgentRun('alpha');
    await letPass(tester, _second * 2);
    fake.mode = ServiceMode.late;
    await tapOn(tester, primaryButton);
    await tapOn(tester, keyOf('onboarding-back'));
    expect(keyOf('onboarding-agent-alpha'), findsOneWidget);
    expect(
      container.read(onboardingControllerProvider)!.status.finished,
      isNull,
    );
    fake.answer();
    await letPass(tester, _second * 2);
    expect(keyOf('onboarding-agent-alpha'), findsOneWidget);
    expect(
      container.read(onboardingControllerProvider)!.status.finished?.level,
      IsolationLevel.namespaces,
    );
    await _end(tester);
  });
}
