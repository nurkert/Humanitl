// Die Frage nach Updates der Agenten auf dem Fertig-Bildschirm der
// Erstlauf-Strecke (GitHub #223): aus, hinweisen, zwischen Sessions
// installieren, mit dem Host, den die Prüfung jedes Agenten fragt. Die
// Vorgabe ist „aus", wer nichts wählt, behält sie, und eine Wahl schreibt
// `agents.auto_update` über `SetConfig`, ohne dass eine Anfrage an einen
// Anbieter hinausgeht. Unter einer Sperre der Firma steht keine Frage,
// sondern der gesperrte Wert.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/agents/login_url_opener.dart';
import 'package:humanitl/core/ui/work_dir_picker.dart';
import 'package:humanitl/features/onboarding/onboarding_controller.dart';
import 'package:humanitl/features/onboarding/onboarding_flow.dart';
import 'package:humanitl/features/onboarding/onboarding_session.dart';
import 'package:humanitl/features/onboarding/onboarding_status_view.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../goldens/support/golden_variants.dart';
import '../../harness/app_harness.dart';
import 'onboarding_examples.dart';

Finder _key(String key) => find.byKey(ValueKey<String>(key));

final AppLocalizations _en = lookupAppLocalizations(const Locale('en'));

final Finder _primary = _key('onboarding-primary');
final Finder _question = _key('onboarding-updates');
final Finder _choice = _key('onboarding-updates-choice');

Finder _segment(String label) =>
    find.descendant(of: _choice, matching: find.text(label));

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

// ---------------------------------------------------------------------------
// Der Bildschirm allein
// ---------------------------------------------------------------------------

Future<List<AgentUpdatesMode>> _pumpView(
  WidgetTester tester,
  OnboardingView view,
) async {
  tester.view.physicalSize = const Size(1000, 700);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final List<AgentUpdatesMode> chosen = <AgentUpdatesMode>[];
  await tester.pumpWidget(
    goldenFrame(
      variant: GoldenVariant.darkEn,
      child: OnboardingFlow(
        view: view,
        callbacks: OnboardingCallbacks(
          onOpenFolder: () {},
          onChooseUpdates: chosen.add,
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return chosen;
}

Future<void> _openHosts(WidgetTester tester) =>
    _tap(tester, _key('onboarding-updates-details-toggle'));

OnboardingView _readyWith(
  List<OnboardingAgent> agents, {
  OnboardingUpdates? updates = const OnboardingUpdates(value: 'off'),
}) => OnboardingView(
  step: OnboardingStep.ready,
  isolation: isolationLinux,
  agents: agents,
  updates: updates,
);

// ---------------------------------------------------------------------------
// Der Gang auf dem Fake-Daemon
// ---------------------------------------------------------------------------

/// One agent that installs in isolation and signs in with a key, with the
/// hosts its version check and its update contact, and one installed in
/// isolation by an earlier run, which this run does not choose. Neutral
/// ids: the app names no agent.
FakeDaemonClient _fresh() => FakeDaemonClient()
  ..onboardingFinished = null
  ..onboardingVersionHosts = <String, List<String>>{
    'alpha': <String>['versions.example.org', 'downloads.example.org'],
    'gamma': <String>['gamma.example.org'],
  }
  ..onboardingUpdateHosts = <String, List<String>>{
    'alpha': <String>['downloads.example.org'],
    'gamma': <String>['gamma.example.org'],
  }
  ..agentsStatus = AgentsStatus(
    agents: <AgentDepot>[
      FakeAgents.fakeAgent(
        'gamma',
        'Gamma',
        depotSupported: true,
        source: AgentSource.depot,
        version: '2.0.0',
        capabilities: const AgentCapabilities(isolatedInstall: true),
      ),
      FakeAgents.fakeAgent(
        'alpha',
        'Alpha',
        depotSupported: true,
        capabilities: const AgentCapabilities(
          loginFlow: AgentLoginFlow.apiKey,
          isolatedInstall: true,
          ownKey: true,
        ),
      ),
    ],
  );

/// Welcome to the ready screen: the level of the namespaces, Alpha
/// installed in isolation and signed in with a key.
Future<void> _toReady(WidgetTester tester, FakeDaemonClient fake) async {
  await pumpApp(
    tester,
    client: fake,
    startWindow: true,
    overrides: <Override>[
      loginUrlOpenerProvider.overrideWithValue((String url) async => true),
      directoryChooserProvider.overrideWithValue(() async => null),
    ],
  );
  await tester.pumpAndSettle();
  await _tap(tester, _primary);
  await _tap(tester, _key('onboarding-isolation-namespaces'));
  await _tap(tester, _primary);
  await _tap(tester, _key('onboarding-agent-alpha-use'));
  // Gamma liegt aus einem früheren Lauf in Isolation; dieser Lauf nimmt ihn
  // nicht.
  await _tap(tester, _key('onboarding-agent-gamma-use'));
  await _tap(tester, _primary);
  await tester.pump(const Duration(seconds: 1));
  await tester.pumpAndSettle();
  fake.finishAgentRun('alpha');
  await tester.pump(const Duration(seconds: 1));
  await tester.pumpAndSettle();
  await tester.enterText(_key('onboarding-install-alpha-input'), 'sk-test-1');
  await _tap(tester, _key('onboarding-install-alpha-submit'));
  await _tap(tester, _primary);
  expect(_key('onboarding-ready-command'), findsOneWidget);
}

/// The writes of `agents.auto_update`.
Iterable<String> _updateWrites(FakeDaemonClient fake) => <String>[
  for (final (String key, String value) in fake.configWrites)
    if (key == FormKeys.agentsAutoUpdate) value,
];

/// Whether anything asked the background service to contact a vendor.
bool _contacted(FakeDaemonClient fake) => fake.agentsCalls.any(
  (AgentsOp op) => op.checksVersions || op.kind == AgentsOpKind.update,
);

void main() {
  group('the ready screen', () {
    testWidgets('asks with off chosen and names each host', (
      WidgetTester tester,
    ) async {
      final List<AgentUpdatesMode> chosen = await _pumpView(
        tester,
        readyUpdates,
      );
      expect(_question, findsOneWidget);
      expect(_segment(_en.onboardingUpdatesOff), findsOneWidget);
      expect(_segment(_en.onboardingUpdatesNotify), findsOneWidget);
      expect(_segment(_en.onboardingUpdatesInstall), findsOneWidget);
      expect(
        tester.widget<Text>(_key('onboarding-updates-help')).data,
        _en.onboardingUpdatesOffHelp,
      );
      // Die Hosts erst hinter „Details" (GitHub #274).
      expect(_key('onboarding-updates-host-claude'), findsNothing);
      await _openHosts(tester);
      expect(
        tester.widget<Text>(_key('onboarding-updates-host-claude')).data,
        _en.onboardingUpdatesHost('Claude Code', 'downloads.claude.ai'),
      );
      // Jeder Host, den die Prüfung erreichen kann, auch der einer
      // Weiterleitung; dazu ein Agent aus einem früheren Lauf, den dieser
      // Lauf nicht gewählt hat.
      expect(
        tester.widget<Text>(_key('onboarding-updates-host-opencode')).data,
        _en.onboardingUpdatesHost('OpenCode', 'api.github.com, github.com'),
      );
      // Das Programm auf diesem Rechner hält Humanitl nie aktuell.
      expect(_key('onboarding-updates-host-codex'), findsNothing);
      // Die Hosts eines Updates erst bei „Zwischen Sessions installieren".
      expect(_key('onboarding-updates-install-hosts'), findsNothing);
      expect(chosen, isEmpty);

      await _tap(tester, _segment(_en.onboardingUpdatesNotify));
      expect(chosen, <AgentUpdatesMode>[AgentUpdatesMode.notify]);
    });

    testWidgets('an agent whose vendor names no version is never asked', (
      WidgetTester tester,
    ) async {
      await _pumpView(
        tester,
        _readyWith(<OnboardingAgent>[
          agent(
            'pi',
            presence: OnboardingAgentPresence.installedInIsolation,
            selected: true,
            progress: OnboardingAgentProgress.ready,
            installed: true,
          ),
        ]),
      );
      await _openHosts(tester);
      expect(
        tester.widget<Text>(_key('onboarding-updates-host-pi')).data,
        _en.onboardingUpdatesNoHost('pi'),
      );
    });

    testWidgets('a company lock shows the value and asks nothing', (
      WidgetTester tester,
    ) async {
      final List<AgentUpdatesMode> chosen = await _pumpView(
        tester,
        readyUpdatesLocked,
      );
      expect(_choice, findsNothing);
      expect(
        tester.widget<Text>(_key('onboarding-updates-locked')).data,
        _en.onboardingUpdatesLocked(
          _en.onboardingUpdatesInstall,
          '/etc/humanitl/policy.toml',
        ),
      );
      // Der gesperrte Wert installiert: die Hosts eines Updates stehen da.
      await _openHosts(tester);
      expect(
        tester
            .widget<Text>(_key('onboarding-updates-install-host-opencode'))
            .data,
        _en.onboardingUpdatesHost('OpenCode', 'github.com'),
      );
      // „Alles davon" ließe sich unter der Sperre nicht ändern.
      expect(
        tester.widget<Text>(_key('onboarding-ready-settings')).data,
        _en.onboardingReadySettingsLocked,
      );
      expect(chosen, isEmpty);
    });

    testWidgets('a lock names even a value this build does not know', (
      WidgetTester tester,
    ) async {
      await _pumpView(
        tester,
        onboardingViewOf(
          OnboardingStatus(
            backends: linuxWithoutKernel,
            agentUpdates: const OnboardingAgentUpdates(
              mode: 'weekly',
              lock: SettingsLock(lockedBy: '/etc/humanitl/policy.toml'),
            ),
            agents: const <OnboardingAgentState>[
              OnboardingAgentState(
                agent: 'pi',
                displayName: 'pi',
                presence: AgentPresence.depot,
                versionCheckHosts: <String>['registry.npmjs.org'],
              ),
            ],
          ),
          step: OnboardingStep.ready,
        ),
      );
      expect(
        tester.widget<Text>(_key('onboarding-updates-locked')).data,
        _en.onboardingUpdatesLocked('weekly', '/etc/humanitl/policy.toml'),
      );
      expect(_choice, findsNothing);
    });

    test('without a lock an unknown value asks nothing', () {
      final OnboardingView view = onboardingViewOf(
        OnboardingStatus(
          backends: linuxWithoutKernel,
          agentUpdates: const OnboardingAgentUpdates(mode: 'weekly'),
        ),
      );
      expect(view.updates, isNull);
    });

    testWidgets('no question without an agent in isolation', (
      WidgetTester tester,
    ) async {
      await _pumpView(
        tester,
        _readyWith(<OnboardingAgent>[
          agent(
            'codex',
            presence: OnboardingAgentPresence.onThisComputer,
            selected: true,
            source: OnboardingAgentSource.onThisComputer,
            progress: OnboardingAgentProgress.ready,
            versionCheckHosts: const <String>['releases.openai.com'],
          ),
        ]),
      );
      expect(_question, findsNothing);
    });

    testWidgets('no question from a background service before 1.73', (
      WidgetTester tester,
    ) async {
      await _pumpView(tester, ready);
      expect(_question, findsNothing);
    });
  });

  test('under a lock the session never overlays a choice', () {
    final OnboardingSession session = OnboardingSession(
      status: OnboardingStatus(
        backends: linuxWithoutKernel,
        agentUpdates: const OnboardingAgentUpdates(
          mode: 'off',
          lock: SettingsLock(lockedBy: '/etc/humanitl/policy.toml'),
        ),
      ),
      updates: AgentUpdatesMode.install,
    );
    expect(session.view.updates!.mode, AgentUpdatesMode.off);
    expect(session.view.updates!.locked, isTrue);
  });

  test('the controller writes nothing under a lock', () async {
    final FakeDaemonClient fake = FakeDaemonClient();
    final ProviderContainer container = ProviderContainer(
      overrides: <Override>[
        daemonClientProvider.overrideWithValue(fake),
        linkLiveProvider.overrideWith((Ref ref) => true),
      ],
    );
    addTearDown(container.dispose);
    container.listen(onboardingControllerProvider, (_, _) {});
    final OnboardingController flow = container.read(
      onboardingControllerProvider.notifier,
    );
    OnboardingStatus status({SettingsLock? lock}) => OnboardingStatus(
      backends: linuxWithoutKernel,
      agentUpdates: OnboardingAgentUpdates(mode: 'off', lock: lock),
    );
    flow.begin(
      status(lock: const SettingsLock(lockedBy: '/etc/humanitl/policy.toml')),
    );
    await flow.chooseUpdates(AgentUpdatesMode.install);
    expect(_updateWrites(fake), isEmpty);

    // Ohne Sperre schreibt dieselbe Wahl: Der Test sieht also wirklich die
    // Sperre und nicht eine Leitung, die nichts sendet.
    flow.leave();
    flow.begin(status());
    await flow.chooseUpdates(AgentUpdatesMode.install);
    expect(_updateWrites(fake), <String>['install']);
  });

  group('the walk', () {
    testWidgets('nobody choosing keeps off and writes nothing', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient fake = _fresh();
      await _toReady(tester, fake);
      expect(_question, findsOneWidget);
      expect(
        tester.widget<Text>(_key('onboarding-updates-help')).data,
        _en.onboardingUpdatesOffHelp,
      );
      await _openHosts(tester);
      expect(
        tester.widget<Text>(_key('onboarding-updates-host-alpha')).data,
        _en.onboardingUpdatesHost(
          'Alpha',
          'versions.example.org, downloads.example.org',
        ),
      );
      // Gamma hat dieser Lauf nicht gewählt; seine Kopie in Isolation hält
      // der Dienst trotzdem aktuell, also steht er in der Liste.
      expect(
        tester.widget<Text>(_key('onboarding-updates-host-gamma')).data,
        _en.onboardingUpdatesHost('Gamma', 'gamma.example.org'),
      );
      await _tap(tester, _primary);
      expect(_question, findsNothing);
      expect(_updateWrites(fake), isEmpty);
      expect(fake.configValues.at(FormKeys.agentsAutoUpdate), isNull);
      expect(_contacted(fake), isFalse);
    });

    testWidgets('a choice writes agents.auto_update and contacts nobody', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient fake = _fresh();
      await _toReady(tester, fake);
      await _tap(tester, _segment(_en.onboardingUpdatesNotify));
      expect(_updateWrites(fake), <String>['notify']);
      expect(fake.configValues.at(FormKeys.agentsAutoUpdate), 'notify');
      expect(
        tester.widget<Text>(_key('onboarding-updates-help')).data,
        _en.onboardingUpdatesNotifyHelp,
      );
      // Dieselbe Wahl noch einmal schreibt nichts.
      await _tap(tester, _segment(_en.onboardingUpdatesNotify));
      expect(_updateWrites(fake), <String>['notify']);
      await _tap(tester, _segment(_en.onboardingUpdatesInstall));
      expect(_updateWrites(fake), <String>['notify', 'install']);
      await _openHosts(tester);
      expect(
        tester.widget<Text>(_key('onboarding-updates-install-host-alpha')).data,
        _en.onboardingUpdatesHost('Alpha', 'downloads.example.org'),
      );
      await _tap(tester, _segment(_en.onboardingUpdatesOff));
      expect(_updateWrites(fake), <String>['notify', 'install', 'off']);
      expect(_contacted(fake), isFalse);
    });

    testWidgets('a refused write keeps the value and says why', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient fake = _fresh();
      await _toReady(tester, fake);
      fake.setConfigFailure = const Diagnostic(
        code: 'CONFIG_003',
        severity: Severity.error,
        why: 'agents.auto_update was not written',
      );
      await _tap(tester, _segment(_en.onboardingUpdatesInstall));
      expect(_updateWrites(fake), isEmpty);
      expect(_key('onboarding-updates-refusal'), findsOneWidget);
      expect(
        tester.widget<Text>(_key('onboarding-updates-help')).data,
        _en.onboardingUpdatesOffHelp,
      );
    });

    testWidgets('a company lock asks nothing and writes nothing', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient fake = _fresh();
      fake.policyLocks[FormKeys.agentsAutoUpdate] = '/etc/humanitl/policy.toml';
      await _toReady(tester, fake);
      expect(_choice, findsNothing);
      expect(_key('onboarding-updates-locked'), findsOneWidget);
      await _tap(tester, _primary);
      expect(_updateWrites(fake), isEmpty);
    });
  });
}
