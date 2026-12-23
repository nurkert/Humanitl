// The agent chosen in the first run is the preset of new projects (GitHub
// #344): `agent.adapter` is written once, when the first run ends through the
// person's choice, and never over a value that is set.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/daemon_client.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/features/onboarding/onboarding_controller.dart';

import 'onboarding_service.dart';

const Duration _second = Duration(seconds: 1);

const Diagnostic _broken = Diagnostic(
  code: 'AGENT_009',
  severity: Severity.error,
  why: 'the download broke off',
);

/// The first write of `agent.adapter` gets no answer, and [setSince] is set
/// before anybody asks again.
class _LosesWrite extends SlowFake {
  _LosesWrite(this.setSince) : super(loginFlow: AgentLoginFlow.terminalPrompt);

  final ConfigValues setSince;
  bool _lost = false;

  @override
  Future<void> setConfig(
    String key,
    String value, {
    String? expectedServer,
  }) async {
    if (key == FormKeys.agentAdapter && !_lost) {
      _lost = true;
      configValues = setSince;
      throw const DaemonException(
        Diagnostic(
          code: 'DAEMON_001',
          severity: Severity.error,
          why: 'CANCELLED: Timeout expired',
        ),
      );
    }
    return super.setConfig(key, value, expectedServer: expectedServer);
  }
}

/// What the walk wrote to `agent.adapter`.
List<String> _presets(FakeDaemonClient fake) => <String>[
  for (final (String key, String value) in fake.configWrites)
    if (key == FormKeys.agentAdapter) value,
];

/// Alpha and Beta, both signing in at the start of a session.
SlowFake _service() => SlowFake(loginFlow: AgentLoginFlow.terminalPrompt);

ConfigValues _set(String key, Object value, String origin) => ConfigValues(
  values: <String, Object?>{
    key.split('.').first: <String, Object?>{key.split('.').last: value},
  },
  origins: <String, String>{key: origin},
);

/// The install screen with [agents] chosen, all of them installed.
Future<void> _installed(
  WidgetTester tester,
  SlowFake fake,
  List<String> agents,
) async {
  for (final String agent in agents) {
    await tapOn(tester, keyOf('onboarding-agent-$agent-use'));
  }
  await tapOn(tester, primaryButton);
  for (final String agent in agents) {
    await letPass(tester, _second);
    fake.finishAgentRun(agent);
    await letPass(tester, _second * 2);
  }
}

/// On to the ready screen, and with [left] out of the flow by "Open folder".
Future<void> _goOn(WidgetTester tester, {required bool left}) async {
  await tapOn(tester, primaryButton);
  expect(find.text(enTexts.onboardingReadyTitle), findsOneWidget);
  if (left) {
    await tapOn(tester, primaryButton);
    expect(keyOf('start-projects'), findsOneWidget);
  }
}

Future<void> _end(WidgetTester tester) async {
  await tester.pumpWidget(const _Gone());
}

class _Gone extends StatelessWidget {
  const _Gone();

  @override
  Widget build(BuildContext context) => const SizedBox.shrink();
}

void main() {
  // Mutation proof: without the call of `_presetAgent` in `_finish` nothing
  // is written.
  testWidgets('the end of the first run writes the chosen agent, once', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _service();
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await _installed(tester, fake, <String>['beta']);
    expect(_presets(fake), isEmpty);
    await tapOn(tester, primaryButton);
    expect(keyOf('onboarding-ready-command'), findsOneWidget);
    expect(_presets(fake), <String>['beta']);
    await _end(tester);
  });

  // Mutation proof: taking the first chosen agent, ready or not, writes alpha.
  testWidgets('of several chosen agents the first one that is ready', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _service();
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
    await tapOn(tester, keyOf('onboarding-agent-beta-use'));
    await tapOn(tester, primaryButton);
    await letPass(tester, _second);
    fake.finishAgentRun('alpha', failure: _broken);
    await letPass(tester, _second * 2);
    fake.finishAgentRun('beta');
    await letPass(tester, _second * 2);
    await tapOn(tester, primaryButton);
    expect(_presets(fake), <String>['beta']);
    await _end(tester);
  });

  // Mutation proof: with every chosen agent in `presetOf`, failed or not,
  // the click writes alpha, whose install failed; without `_presetLate` in
  // `_readOnce` nothing is written.
  testWidgets('going on while the second one installs waits for it', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _service();
    await pumpFlow(tester, fake);
    await toInstall(tester);
    fake.finishAgentRun('alpha', failure: _broken);
    await letPass(tester, _second * 2);
    expect(rowState(tester, 'beta'), 'Installing…');
    await tapOn(tester, primaryButton);
    expect(find.text(enTexts.onboardingReadyTitle), findsOneWidget);
    expect(_presets(fake), isEmpty);

    fake.finishAgentRun('beta');
    await letPass(tester, _second * 2);
    expect(_presets(fake), <String>['beta']);
    await letPass(tester, _second * 2);
    expect(_presets(fake), <String>['beta']);
    await _end(tester);
  });

  testWidgets('an install that fails after the click is not the preset', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _service();
    await pumpFlow(tester, fake);
    await toInstall(tester);
    await tapOn(tester, primaryButton);
    fake.finishAgentRun('alpha', failure: _broken);
    await letPass(tester, _second * 2);
    expect(_presets(fake), isEmpty);
    fake.finishAgentRun('beta');
    await letPass(tester, _second * 2);
    expect(_presets(fake), <String>['beta']);
    await _end(tester);
  });

  // Claude Code signs in with a pasted code: installed, but not ready.
  for (final bool left in <bool>[false, true]) {
    final String where = left ? 'after "Open folder"' : 'on the ready screen';

    // Mutation proof: asking only for a ready agent in `presetOf` writes
    // nothing; without `preset:` in `leave` the second one writes nothing.
    testWidgets('an agent that signs in later is written $where', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.pastedCode);
      await pumpFlow(tester, fake);
      await toAgents(tester);
      await tapOn(tester, keyOf('onboarding-agent-beta-use'));
      await tapOn(tester, primaryButton);
      await letPass(tester, _second);
      expect(rowState(tester, 'beta'), 'Installing…');
      await _goOn(tester, left: left);
      await letPass(tester, _second * 5);
      expect(_presets(fake), isEmpty);
      fake.finishAgentRun('beta');
      await letPass(tester, _second * 5);
      expect(_presets(fake), <String>['beta']);
      await letPass(tester, _second * 5);
      expect(_presets(fake), <String>['beta']);
      await _end(tester);
    });

    // Mutation proof: with `waits` always false in `presetOf` alpha is
    // written while beta still installs.
    testWidgets('the last install decides, a failed one is not it, $where', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.pastedCode);
      await pumpFlow(tester, fake);
      await toInstall(tester);
      await _goOn(tester, left: left);
      fake.finishAgentRun('alpha');
      await letPass(tester, _second * 5);
      expect(fake.runs, <String>['install:alpha', 'install:beta']);
      expect(_presets(fake), isEmpty);
      fake.finishAgentRun('beta', failure: _broken);
      await letPass(tester, _second * 5);
      expect(_presets(fake), <String>['alpha']);
      await _end(tester);
    });

    // Mutation proof: without the reading in `writePreset` beta is written.
    testWidgets('a value set during the install stays, $where', (
      WidgetTester tester,
    ) async {
      final SlowFake fake = SlowFake(loginFlow: AgentLoginFlow.pastedCode);
      await pumpFlow(tester, fake);
      await toAgents(tester);
      await tapOn(tester, keyOf('onboarding-agent-beta-use'));
      await tapOn(tester, primaryButton);
      await letPass(tester, _second);
      await _goOn(tester, left: left);
      fake
        ..configValues = _set(FormKeys.agentAdapter, 'alpha', 'global')
        ..finishAgentRun('beta');
      await letPass(tester, _second * 5);
      expect(_presets(fake), isEmpty);
      await _end(tester);
    });
  }

  // Mutation proof: with `now.status.finished == null` in place of
  // `_presetOpen` in `_finish` nothing is written: the service took the first
  // `finish` already.
  testWidgets('"Back" after `finish` was taken keeps the preset open', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _service();
    final ProviderContainer container = await pumpFlow(tester, fake);
    await toAgents(tester);
    await _installed(tester, fake, <String>['beta']);
    final OnboardingController controller = container.read(
      onboardingControllerProvider.notifier,
    );
    fake.mode = ServiceMode.timeout;
    await tapOn(tester, primaryButton);
    expect(fake.onboardingFinished, isNotNull);
    controller.back();
    fake.mode = ServiceMode.prompt;
    await letPass(tester, _second * 2);
    expect(
      container.read(onboardingControllerProvider)?.status.finished,
      isNotNull,
    );
    expect(_presets(fake), isEmpty);

    await controller.next();
    await letPass(tester, _second);
    await tapOn(tester, primaryButton);
    expect(keyOf('onboarding-ready-command'), findsOneWidget);
    expect(_presets(fake), <String>['beta']);
    await _end(tester);
  });

  // Mutation proof: reading the configuration once, before the write repeats,
  // writes beta over the value set meanwhile.
  testWidgets('a value set while the write goes out again stays', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _LosesWrite(
      _set(FormKeys.agentAdapter, 'alpha', 'global'),
    );
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await _installed(tester, fake, <String>['beta']);
    await tapOn(tester, primaryButton);
    await letPass(tester, _second * 3);
    expect(keyOf('onboarding-ready-command'), findsOneWidget);
    expect(_presets(fake), isEmpty);
    await _end(tester);
  });

  // Mutation proof: without `isSet(agentAdapter)` in `_presetAgent` the first
  // case writes; without `isSet(agentCommand)` the second one does.
  for (final (String name, String key, Object value)
      in <(String, String, Object)>[
        ('an agent set in a file', FormKeys.agentAdapter, 'alpha'),
        ('an own command', FormKeys.agentCommand, <Object?>['/bin/sh']),
      ]) {
    testWidgets('$name stays', (WidgetTester tester) async {
      final SlowFake fake = _service()
        ..configValues = _set(key, value, 'global');
      await pumpFlow(tester, fake);
      await toAgents(tester);
      await _installed(tester, fake, <String>['beta']);
      await tapOn(tester, primaryButton);
      expect(keyOf('onboarding-ready-command'), findsOneWidget);
      expect(_presets(fake), isEmpty);
      await _end(tester);
    });
  }

  // Mutation proof: without `now.status.finished == null` in `_finish` the
  // second walk writes, although the person took the setting back since.
  testWidgets('the flow opened again writes nothing', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _service();
    await pumpFlow(tester, fake);
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(keyOf('window-bar')),
    );
    await toAgents(tester);
    await _installed(tester, fake, <String>['beta']);
    await tapOn(tester, primaryButton);
    expect(_presets(fake), <String>['beta']);

    fake.configValues = ConfigValues.empty;
    final OnboardingController controller = container.read(
      onboardingControllerProvider.notifier,
    )..leave();
    await tester.pump();
    controller.begin((await fake.onboarding(const OnboardingOp.status()))!);
    await tester.pump();
    controller.setUp();
    await controller.next();
    await controller.next();
    await letPass(tester, _second);
    if (container.read(onboardingControllerProvider)?.finished != true) {
      await controller.next();
    }
    expect(container.read(onboardingControllerProvider)?.finished, isTrue);
    expect(_presets(fake), <String>['beta']);
    await _end(tester);
  });

  testWidgets('"Skip" writes nothing', (WidgetTester tester) async {
    final SlowFake fake = _service();
    await pumpFlow(tester, fake);
    await tapOn(tester, keyOf('onboarding-skip'));
    await letPass(tester, _second);
    expect(fake.onboardingFinished, isNotNull);
    expect(_presets(fake), isEmpty);
    await _end(tester);
  });

  // Mutation proof: without the write in `_endAgain` nothing is written.
  testWidgets('an agent chosen from the ready screen is the preset too', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _service();
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await tapOn(tester, primaryButton);
    expect(_presets(fake), isEmpty);
    await tapOn(tester, keyOf('onboarding-ready-choose'));
    await _installed(tester, fake, <String>['alpha']);
    await tapOn(tester, primaryButton);
    expect(keyOf('onboarding-ready-command'), findsOneWidget);
    expect(_presets(fake), <String>['alpha']);
    await _end(tester);
  });

  // Mutation proof: without the catch in `_presetAgent` the walk goes back to
  // the isolation screen.
  testWidgets('a refused write stands on the ready screen', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _service();
    await pumpFlow(tester, fake);
    await toAgents(tester);
    await _installed(tester, fake, <String>['beta']);
    fake.setConfigFailure = const Diagnostic(
      code: 'CONFIG_003',
      severity: Severity.error,
      why: 'the file is read-only',
    );
    await tapOn(tester, primaryButton);
    expect(keyOf('onboarding-ready-command'), findsOneWidget);
    expect(refusalTitle, findsOneWidget);
    await _end(tester);
  });

  // Mutation proof: with the finding in `refusal` the next reading clears it.
  testWidgets('a refused write stays while another install goes on', (
    WidgetTester tester,
  ) async {
    final SlowFake fake = _service();
    await pumpFlow(tester, fake);
    await toInstall(tester);
    fake.finishAgentRun('alpha');
    await letPass(tester, _second * 2);
    expect(rowState(tester, 'beta'), 'Installing…');
    fake.setConfigFailure = const Diagnostic(
      code: 'CONFIG_003',
      severity: Severity.error,
      why: 'the file is read-only',
    );
    await tapOn(tester, primaryButton);
    expect(refusalTitle, findsOneWidget);
    await letPass(tester, _second * 6);
    expect(refusalTitle, findsOneWidget);
    await _end(tester);
  });
}
