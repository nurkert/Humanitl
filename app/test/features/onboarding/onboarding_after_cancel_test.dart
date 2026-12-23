// Was der Erstlauf nach einem Abbruch im Terminal tut (GitHub #325): Auf dem
// Installationsbildschirm, auf dem letzten und in der Schlange dahinter beginnt
// nichts von selbst, und die wartenden Zeilen nennen den Knopf, der
// weitermacht. Dazu die übrigen Wege, auf denen ein ausdrücklicher Klick ohne
// einen zweiten weiterführen muss.

import 'package:flutter/semantics.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/core/ui_state/ui_state_file.dart';
import 'package:humanitl/features/onboarding/onboarding_controller.dart';
import 'package:humanitl/features/onboarding/onboarding_queue.dart';

import 'onboarding_service.dart';

const Duration _second = Duration(seconds: 1);

Future<void> _end(WidgetTester tester) =>
    tester.pumpWidget(const SizedBox.shrink());

String _text(WidgetTester tester, String key) =>
    tester.widget<Text>(keyOf(key)).data!;

bool _continues(WidgetTester tester) =>
    tester.widget<HButton>(primaryButton).enabled;

String get _waitsForInstalls =>
    enTexts.onboardingRowHeld(enTexts.onboardingContinueInstalling);

Future<void> _cancel(SlowFake fake, String agent) =>
    fake.agents(AgentsOp.cancel(agent));

/// Drei Agenten, damit nach dem abgebrochenen und dem fertigen noch einer
/// wartet.
SlowFake _three([AgentLoginFlow flow = AgentLoginFlow.terminalPrompt]) =>
    SlowFake(loginFlow: flow)
      ..agentsStatus = AgentsStatus(
        agents: <AgentDepot>[
          for (final String id in <String>['alpha', 'beta', 'gamma'])
            SlowFake.agent(id, id, flow),
        ],
      );

/// Alle drei gewählt; Alpha wird installiert.
Future<ProviderContainer> _threeToInstall(
  WidgetTester tester,
  SlowFake fake,
) async {
  final ProviderContainer container = await pumpFlow(tester, fake);
  await toAgents(tester);
  for (final String id in <String>['alpha', 'beta', 'gamma']) {
    await tapOn(tester, keyOf('onboarding-agent-$id-use'));
  }
  await tapOn(tester, primaryButton);
  await letPass(tester, _second);
  return container;
}

/// Alle drei gewählt, Alpha installiert, Beta läuft, der letzte Bildschirm
/// steht.
Future<ProviderContainer> _threeToReady(
  WidgetTester tester,
  SlowFake fake,
) async {
  final ProviderContainer container = await pumpFlow(tester, fake);
  await toAgents(tester);
  for (final String id in <String>['alpha', 'beta', 'gamma']) {
    await tapOn(tester, keyOf('onboarding-agent-$id-use'));
  }
  await tapOn(tester, primaryButton);
  await letPass(tester, _second);
  fake.finishAgentRun('alpha');
  await letPass(tester, _second * 2);
  await tapOn(tester, primaryButton);
  expect(fake.runs, <String>['install:alpha', 'install:beta']);
  return container;
}

void main() {
  group('after humanitl agents cancel', () {
    // Mutation proof: `runStopped` answering false installs Beta at once.
    testWidgets('the install screen starts nothing until a click', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake);
      await toInstall(tester);
      await _cancel(fake, 'alpha');
      await letPass(tester, _second * 6);
      expect(rowState(tester, 'alpha'), enTexts.onboardingRowInterrupted);
      expect(fake.runs, <String>['install:alpha']);
      expect(_text(tester, 'onboarding-install-beta-held'), _waitsForInstalls);
      await tapOn(tester, keyOf('onboarding-install-go-on'));
      await letPass(tester, _second * 2);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      expect(keyOf('onboarding-install-beta-held'), findsNothing);
      await _end(tester);
    });

    testWidgets('a cancelled sign-in holds the next one, by its own name', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.pastedCode);
      await pumpFlow(tester, fake);
      await toInstall(tester);
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 2);
      fake.finishAgentRun('beta');
      await letPass(tester, _second * 3);
      expect(fake.runs.last, 'login:alpha');
      await _cancel(fake, 'alpha');
      await letPass(tester, _second * 5);
      expect(fake.runs.last, 'login:alpha');
      expect(rowState(tester, 'alpha'), enTexts.onboardingRowInterrupted);
      expect(
        _text(tester, 'onboarding-install-beta-held'),
        enTexts.onboardingRowHeld(enTexts.onboardingContinueSignIns),
      );
      await tapOn(tester, keyOf('onboarding-install-go-on'));
      await letPass(tester, _second);
      expect(fake.runs.last, 'login:beta');
      await _end(tester);
    });

    // Mutation proof: without `own` in `_afterCancel` the sign-in the flow
    // cancels itself stops Beta.
    testWidgets('Sign in later is no cancel: the next sign-in starts', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.pastedCode);
      await pumpFlow(tester, fake);
      await toInstall(tester);
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 2);
      fake.finishAgentRun('beta');
      await letPass(tester, _second * 3);
      await tapOn(tester, keyOf('onboarding-install-alpha-later'));
      await letPass(tester, _second * 2);
      expect(fake.runs.last, 'login:beta');
      await _end(tester);
    });

    testWidgets('the last screen starts nothing until a click', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = _three();
      final ProviderContainer container = await _threeToReady(tester, fake);
      await _cancel(fake, 'beta');
      await letPass(tester, _second * 5);
      expect(fake.runs, hasLength(2));
      expect(
        _text(tester, 'onboarding-ready-skipped-gamma'),
        _waitsForInstalls,
      );
      await tapOn(tester, keyOf('onboarding-ready-go-on'));
      await letPass(tester, _second * 2);
      expect(fake.runs.last, 'install:gamma');
      expect(container.read(onboardingControllerProvider)!.held, isEmpty);
      await _end(tester);
    });

    testWidgets('leaving the last screen afterwards hands nothing on', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = _three();
      final ProviderContainer container = await _threeToReady(tester, fake);
      await _cancel(fake, 'beta');
      await letPass(tester, _second * 2);
      await tapOn(tester, primaryButton);
      expect(keyOf('start-projects'), findsOneWidget);
      expect(container.read(installQueueProvider), isEmpty);
      await letPass(tester, _second * 5);
      expect(fake.runs, hasLength(2));
      await _end(tester);
    });

    // Mutation proof: looking for a running run first misses the cancel.
    testWidgets('a cancel counts although something else runs by now', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = _three();
      await _threeToInstall(tester, fake);
      await _cancel(fake, 'alpha');
      await fake.agents(const AgentsOp.install('beta'));
      await letPass(tester, _second * 3);
      expect(rowState(tester, 'beta'), 'Installing…');
      fake.finishAgentRun('beta');
      await letPass(tester, _second * 5);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      expect(_text(tester, 'onboarding-install-gamma-held'), _waitsForInstalls);
      await _end(tester);
    });

    testWidgets('the queue behind the flow sees such a cancel too', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = _three();
      final ProviderContainer container = await _threeToReady(tester, fake);
      await tapOn(tester, primaryButton);
      expect(container.read(installQueueProvider), <String>['gamma']);
      await _cancel(fake, 'beta');
      await fake.agents(const AgentsOp.update('alpha'));
      await letPass(tester, _second * 3);
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 5);
      expect(fake.runs, hasLength(2));
      expect(container.read(installQueueProvider), isEmpty);
      await _end(tester);
    });

    // Mutation proof: clearing the awaited run on a lost answer installs Beta
    // a second time.
    testWidgets('a cancel counts although the answer to the start got lost', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = _three();
      await _threeToInstall(tester, fake);
      fake
        ..losesInstallOf = 'beta'
        ..meanwhile = (() => _cancel(fake, 'beta'))
        ..finishAgentRun('alpha');
      await letPass(tester, _second * 6);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      expect(_text(tester, 'onboarding-install-gamma-held'), _waitsForInstalls);
      await _end(tester);
    });

    // Mutation proof: the queue waiting for the run only after its answer.
    testWidgets('and so it does in the queue behind the flow', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = _three();
      final ProviderContainer container = await _threeToReady(tester, fake);
      await tapOn(tester, primaryButton);
      expect(container.read(installQueueProvider), <String>['gamma']);
      fake
        ..losesInstallOf = 'gamma'
        ..meanwhile = (() => _cancel(fake, 'gamma'))
        ..finishAgentRun('beta');
      await letPass(tester, _second * 8);
      expect(fake.runs, <String>[
        'install:alpha',
        'install:beta',
        'install:gamma',
      ]);
      expect(container.read(installQueueProvider), isEmpty);
      await _end(tester);
    });

    testWidgets('a start whose answer got lost goes on when nobody cancels', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = _three();
      await _threeToInstall(tester, fake);
      fake
        ..losesInstallOf = 'beta'
        ..finishAgentRun('alpha');
      await letPass(tester, _second * 4);
      expect(rowState(tester, 'beta'), 'Installing…');
      fake.finishAgentRun('beta');
      await letPass(tester, _second * 3);
      expect(fake.runs.last, 'install:gamma');
      expect(fake.runs, hasLength(3));
      await _end(tester);
    });

    // Mutation proof: without comparing the sandbox of the run Beta starts.
    testWidgets('a cancel and a new start between two reads count too', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake);
      await toInstall(tester);
      await _cancel(fake, 'alpha');
      await fake.agents(const AgentsOp.install('alpha'));
      await letPass(tester, _second * 2);
      expect(rowState(tester, 'alpha'), 'Installing…');
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 5);
      expect(fake.runs, <String>['install:alpha', 'install:alpha']);
      expect(_text(tester, 'onboarding-install-beta-held'), _waitsForInstalls);
      await _end(tester);
    });

    // Mutation proof: without `_replaced` the old cancel holds Beta again.
    testWidgets('an answer that still shows the cancelled run stops nothing', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake);
      await toInstall(tester);
      await _cancel(fake, 'alpha');
      await letPass(tester, _second * 3);
      await tapOn(tester, keyOf('onboarding-back'));
      fake
        ..staleAfterInstall = 2
        ..refusesSecondRun = true;
      await tapOn(tester, primaryButton);
      await letPass(tester, _second * 4);
      expect(fake.runs, <String>['install:alpha', 'install:alpha']);
      expect(rowState(tester, 'alpha'), 'Installing…');
      expect(keyOf('onboarding-install-beta-held'), findsNothing);
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 2);
      expect(fake.runs.last, 'install:beta');
      await _end(tester);
    });

    // Mutation proof: with `starting` among the exempt agents Gamma signs in.
    testWidgets('a cancel right after Sign in again counts', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = _three(AgentLoginFlow.pastedCode);
      await _threeToInstall(tester, fake);
      for (final String id in <String>['alpha', 'beta', 'gamma']) {
        fake.finishAgentRun(id);
        await letPass(tester, _second * 2);
      }
      await letPass(tester, _second);
      expect(fake.runs.last, 'login:alpha');
      fake.loseAgentRuns();
      await letPass(tester, _second * 3);
      expect(fake.runs.last, 'login:beta');
      await tapOn(tester, keyOf('onboarding-install-alpha-sign-in-again'));
      fake.finishAgentRun('beta');
      for (int i = 0; i < 40 && fake.runs.last != 'login:alpha'; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      expect(fake.runs.last, 'login:alpha');
      await _cancel(fake, 'alpha');
      await letPass(tester, _second * 12);
      expect(fake.runs.last, 'login:alpha');
      expect(
        _text(tester, 'onboarding-install-gamma-held'),
        enTexts.onboardingRowHeld(enTexts.onboardingContinueSignIns),
      );
      await _end(tester);
    });

    // Mutation proof: `_finish` without `_afterCancel` starts Beta with the
    // answer.
    testWidgets('a cancel seen first by the answer of finish counts too', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = _three();
      final ProviderContainer container = await pumpFlow(tester, fake);
      await toAgents(tester);
      for (final String id in <String>['alpha', 'beta', 'gamma']) {
        await tapOn(tester, keyOf('onboarding-agent-$id-use'));
      }
      await tapOn(tester, primaryButton);
      await letPass(tester, _second);
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 2);
      await _cancel(fake, 'beta');
      await tapOn(tester, primaryButton);
      expect(container.read(onboardingControllerProvider)!.finished, isTrue);
      await letPass(tester, _second * 5);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      await _end(tester);
    });
  });

  // Mutation proof: without clearing `held` in `_writeSources` nothing starts.
  testWidgets(
    'Back beside a run taken up, one more ticked: one click installs',
    (WidgetTester tester) async {
      final UiStateFile store = tempStore();
      final SlowFake fake = SlowFake();
      await pumpFlow(tester, fake, store: store);
      await toAgents(tester);
      await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
      await tapOn(tester, primaryButton);
      await letPass(tester, _second);
      await _end(tester);

      await pumpFlow(tester, fake, store: store);
      await letPass(tester, _second);
      expect(rowState(tester, 'alpha'), 'Installing…');
      // Der Dienst startet neu und verliert den Lauf.
      fake.loseAgentRuns();
      await letPass(tester, _second * 3);
      await tapOn(tester, keyOf('onboarding-back'));
      await tapOn(tester, keyOf('onboarding-agent-beta-use'));
      await tapOn(tester, primaryButton);
      await letPass(tester, _second * 2);
      expect(fake.runs, <String>['install:alpha', 'install:alpha']);
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 2);
      expect(fake.runs.last, 'install:beta');
      await _end(tester);
    },
  );

  testWidgets('Install and continue starts an interrupted install again', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    await pumpFlow(tester, fake);
    await toInstall(tester);
    fake.loseAgentRuns();
    await letPass(tester, _second);
    await tapOn(tester, keyOf('onboarding-back'));
    await tapOn(tester, primaryButton);
    await letPass(tester, _second);
    fake.finishAgentRun('beta');
    await letPass(tester, _second * 2);
    expect(fake.runs.last, 'install:alpha');
    expect(rowState(tester, 'alpha'), 'Installing…');
    await _end(tester);
  });

  // Mutation proof: without `agentSignInNote` neither screen says it.
  testWidgets('an agent that signs in in its first session says so, and the '
      'flow goes on', (WidgetTester tester) async {
    final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.terminalPrompt);
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
    await tapOn(tester, primaryButton);
    await letPass(tester, _second);
    fake.finishAgentRun('alpha');
    await letPass(tester, _second * 2);
    expect(rowState(tester, 'alpha'), enTexts.onboardingRowInstalled);
    expect(find.text(enTexts.onboardingNoteSignsInAtStart), findsOneWidget);
    await tapOn(tester, primaryButton);
    expect(find.text(enTexts.onboardingReadyTitle), findsOneWidget);
    expect(find.text(enTexts.onboardingNoteSignsInAtStart), findsOneWidget);
    expect(
      _text(tester, 'onboarding-ready-alpha-state'),
      enTexts.onboardingRowInstalled,
    );
    expect(find.text('humanitl alpha'), findsOneWidget);
    await _end(tester);
  });

  // Mutation proof: without the read of `_afterStarts` nothing starts.
  testWidgets('a run lost on the screen of the agents: one click installs', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
    await tapOn(tester, primaryButton);
    await letPass(tester, _second);
    await tapOn(tester, keyOf('onboarding-back'));
    fake.loseAgentRuns();
    await letPass(tester, _second * 3);
    await tapOn(tester, primaryButton);
    await letPass(tester, _second * 2);
    expect(fake.runs, <String>['install:alpha', 'install:alpha']);
    expect(rowState(tester, 'alpha'), 'Installing…');
    await _end(tester);
  });

  // Mutation proof: `canLeaveInstall` without `installing` turns it off.
  testWidgets('Continue is on while an install runs, the first and a retry', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake();
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
    await tapOn(tester, primaryButton);
    await letPass(tester, _second);
    expect(_continues(tester), isTrue);
    // Der nächste Schritt ist es noch nicht.
    expect(
      tester.widget<HButton>(primaryButton).variant,
      HButtonVariant.secondary,
    );
    await _cancel(fake, 'alpha');
    await letPass(tester, _second * 2);
    expect(_continues(tester), isFalse);
    await tapOn(tester, keyOf('onboarding-install-alpha-retry'));
    await letPass(tester, _second * 2);
    expect(rowState(tester, 'alpha'), 'Installing…');
    expect(_continues(tester), isTrue);
    await _end(tester);
  });

  // Mutation proof: without the tick in `_show` the way back to the last
  // screen leaves Beta waiting.
  testWidgets('no agent chosen: the last screen leads back to choose one', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.terminalPrompt);
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await tapOn(tester, primaryButton);
    expect(
      find.descendant(
        of: keyOf('onboarding-ready-choose'),
        matching: find.text(enTexts.onboardingReadyChoose),
      ),
      findsOneWidget,
    );
    await tapOn(tester, keyOf('onboarding-ready-choose'));
    expect(keyOf('onboarding-agent-alpha'), findsOneWidget);
    // Zurück und ohne Wahl weiter: beide Male wieder das Ende.
    await tapOn(tester, keyOf('onboarding-back'));
    expect(keyOf('onboarding-ready-choose'), findsOneWidget);
    await tapOn(tester, keyOf('onboarding-ready-choose'));
    await tapOn(tester, primaryButton);
    expect(keyOf('onboarding-ready-choose'), findsOneWidget);
    await tapOn(tester, keyOf('onboarding-ready-choose'));
    await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
    await tapOn(tester, keyOf('onboarding-agent-beta-use'));
    await tapOn(tester, primaryButton);
    await letPass(tester, _second);
    expect(rowState(tester, 'alpha'), 'Installing…');
    await tapOn(tester, keyOf('onboarding-back'));
    await tapOn(tester, keyOf('onboarding-back'));
    fake.finishAgentRun('alpha');
    await letPass(tester, _second * 3);
    expect(fake.runs, <String>['install:alpha', 'install:beta']);
    expect(keyOf('onboarding-ready-choose'), findsNothing);
    expect(
      fake.onboardingCalls.where(
        (OnboardingOp op) => op.kind == OnboardingOpKind.finish,
      ),
      hasLength(1),
    );
    await _end(tester);
  });

  // Mutation proof: `HCheckbox` without `onTap` in its semantics offers none.
  testWidgets('the box of an agent is ticked through accessibility', (
    WidgetTester tester,
  ) async {
    final SemanticsHandle semantics = tester.ensureSemantics();
    final SlowFake fake = SlowFake();
    final ProviderContainer container = await pumpFlow(tester, fake);
    await toAgents(tester);
    tester.semantics.performAction(
      find.semantics.byPredicate(
        (SemanticsNode node) =>
            node.getSemanticsData().hasAction(SemanticsAction.tap) &&
            node.label.contains('Alpha'),
      ),
      SemanticsAction.tap,
    );
    await tester.pump();
    expect(
      container.read(onboardingControllerProvider)!.view.chosenAgents.single.id,
      'alpha',
    );
    semantics.dispose();
    await _end(tester);
  });
}
