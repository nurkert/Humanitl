// Die Umwandlung der Antwort von `Onboarding` in die Ansicht der fünf
// Bildschirme (GitHub #231): ein Test je Feld, und die Beispieldaten von #190
// gehen als Antwort hin und als Ansicht zurück.

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/daemon_client.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ipc/onboarding_provider.dart';
import 'package:humanitl/features/onboarding/onboarding_provider.dart';
import 'package:humanitl/features/onboarding/onboarding_status_view.dart';
import 'package:humanitl/features/onboarding/onboarding_view.dart';

import 'onboarding_examples.dart' as examples;

const OnboardingAgentState _bare = OnboardingAgentState(
  agent: 'claude',
  displayName: 'Claude Code',
);

OnboardingAgent _row(OnboardingAgentState state) => onboardingAgentOf(state);

OnboardingAgentState _with({
  AgentPresence presence = AgentPresence.none,
  IsolatedInstallObstacle? obstacle,
  Diagnostic? isolationUnavailable,
  AgentLoginFlow loginFlow = AgentLoginFlow.unknown,
  bool signedIn = false,
  AgentMaintenance? maintenance,
  Diagnostic? cannotStart,
}) => OnboardingAgentState(
  agent: _bare.agent,
  displayName: _bare.displayName,
  about: 'The coding agent by Anthropic, for the terminal.',
  presence: presence,
  obstacle: obstacle,
  isolationUnavailable: isolationUnavailable,
  loginFlow: loginFlow,
  signedIn: signedIn,
  maintenance: maintenance,
  cannotStart: cannotStart,
);

const Diagnostic _obstacle = Diagnostic(
  code: 'AGENT_023',
  severity: Severity.info,
  why: 'cannot be installed in isolation',
);

/// Die Antwort, aus der [view] entstünde: das Gegenstück der Umwandlung für
/// alles, was der Hintergrunddienst sagt.
OnboardingStatus _statusOf(OnboardingView view) => OnboardingStatus(
  backends: view.isolation.backends,
  recommended: view.isolation.recommended,
  finished: view.isolation.chosen == view.isolation.recommended
      ? null
      : OnboardingFinished(at: 'x', level: view.isolation.chosen),
  agentUpdates: switch (view.updates) {
    final OnboardingUpdates updates => OnboardingAgentUpdates(
      mode: updates.value,
      lock: switch (updates.lockedBy) {
        final String by => SettingsLock(lockedBy: by),
        null => null,
      },
    ),
    null => null,
  },
  agents: <OnboardingAgentState>[
    for (final OnboardingAgent agent in view.agents)
      OnboardingAgentState(
        agent: agent.id,
        displayName: agent.name,
        about: agent.about,
        presence: switch (agent.presence) {
          OnboardingAgentPresence.onThisComputer => AgentPresence.host,
          OnboardingAgentPresence.installedInIsolation => AgentPresence.depot,
          OnboardingAgentPresence.notInstalled => AgentPresence.none,
        },
        obstacle: switch (agent.isolationUnavailable) {
          OnboardingIsolationUnavailable.noRecipe =>
            IsolatedInstallObstacle.noRecipe,
          OnboardingIsolationUnavailable.macos => IsolatedInstallObstacle.macos,
          OnboardingIsolationUnavailable.ownKernel =>
            IsolatedInstallObstacle.ownKernel,
          null => null,
        },
        isolationUnavailable: agent.isolationUnavailable == null
            ? null
            : _obstacle,
        loginFlow: agent.signIn?.flow ?? AgentLoginFlow.unknown,
        signedIn: agent.progress == OnboardingAgentProgress.ready,
        versionCheckHosts: agent.versionCheckHosts,
        updateHosts: agent.updateHosts,
        maintenance: switch (agent.progress) {
          OnboardingAgentProgress.installing => AgentMaintenance(
            task: AgentRunTask.install,
            state: AgentRunState.running,
            progress: agent.progressLine,
          ),
          OnboardingAgentProgress.signingIn
              when agent.signIn?.flow != AgentLoginFlow.apiKey =>
            AgentMaintenance(
              task: AgentRunTask.login,
              state: AgentRunState.running,
              loginUrls: <AgentLoginUrl>[
                AgentLoginUrl(url: agent.signIn!.address, openable: true),
              ],
              deviceCode: agent.signIn!.deviceCode.isEmpty
                  ? null
                  : AgentDeviceCode(code: agent.signIn!.deviceCode),
            ),
          OnboardingAgentProgress.signingIn ||
          OnboardingAgentProgress.installed => const AgentMaintenance(
            task: AgentRunTask.install,
            state: AgentRunState.done,
          ),
          OnboardingAgentProgress.failed => AgentMaintenance(
            task: AgentRunTask.install,
            state: AgentRunState.failed,
            diagnostics: <Diagnostic>[agent.failure!],
          ),
          _ => null,
        },
      ),
  ],
);

/// Was der Hintergrunddienst an einer Zeile bestimmt. Nicht dabei: was der
/// Mensch wählt (Auswahl, Quelle, "später anmelden") und der Anteil einer
/// Installation, den kein Lauf meldet. Den Gerätecode trägt die Antwort
/// seit GitHub #236.
Object _daemonPart(OnboardingAgent agent) => (
  agent.id,
  agent.name,
  agent.about,
  agent.presence,
  agent.isolationUnavailable,
  agent.progress == OnboardingAgentProgress.signInLater
      ? OnboardingAgentProgress.installed
      : agent.progress,
  agent.progressLine,
  agent.signIn?.flow,
  agent.signIn?.address,
  agent.signIn?.deviceCode,
  agent.failure,
  agent.versionCheckHosts.join(' '),
  agent.updateHosts.join(' '),
);

void main() {
  group('the isolation part', () {
    final OnboardingStatus status = OnboardingStatus(
      backends: examples.linuxWithoutKernel,
      recommended: IsolationLevel.namespaces,
    );

    test('backends and recommendation come from the answer', () {
      final OnboardingView view = onboardingViewOf(status);
      expect(view.isolation.backends, examples.linuxWithoutKernel);
      expect(view.isolation.recommended, IsolationLevel.namespaces);
    });

    test('the chosen level is the recommended one before the first run', () {
      expect(
        onboardingViewOf(status).isolation.chosen,
        IsolationLevel.namespaces,
      );
    });

    test('the chosen level is the one the last run set', () {
      final OnboardingView view = onboardingViewOf(
        OnboardingStatus(
          backends: examples.linuxWithKernel,
          recommended: IsolationLevel.kernel,
          finished: const OnboardingFinished(
            at: '2026-12-17T10:00:00Z',
            level: IsolationLevel.namespaces,
          ),
        ),
      );
      expect(view.isolation.chosen, IsolationLevel.namespaces);
      expect(view.isolation.recommended, IsolationLevel.kernel);
    });

    test('no level that starts gives none to recommend or choose', () {
      final OnboardingView view = onboardingViewOf(
        OnboardingStatus(backends: examples.linuxWithoutKernel),
      );
      expect(view.isolation.recommended, isNull);
      expect(view.isolation.chosen, isNull);
    });

    test('the step is the welcome screen unless asked for another', () {
      expect(onboardingViewOf(status).step, OnboardingStep.welcome);
      expect(
        onboardingViewOf(status, step: OnboardingStep.agents).step,
        OnboardingStep.agents,
      );
    });

    test('the agents keep the order of the answer', () {
      final OnboardingView view = onboardingViewOf(
        OnboardingStatus(
          backends: examples.linuxWithoutKernel,
          agents: const <OnboardingAgentState>[
            OnboardingAgentState(agent: 'pi', displayName: 'pi'),
            _bare,
          ],
        ),
      );
      expect(view.agents.map((OnboardingAgent a) => a.id), <String>[
        'pi',
        'claude',
      ]);
    });
  });

  group('one row per field', () {
    test('id, name and the sentence about it', () {
      final OnboardingAgent row = _row(_with());
      expect(row.id, 'claude');
      expect(row.name, 'Claude Code');
      expect(row.about, 'The coding agent by Anthropic, for the terminal.');
    });

    test('an installed copy that does not start is failed with the reason, '
        'also when signed in (GitHub #307)', () {
      // Mutation proof: without `cannotStart` in `_progressOf` the row says
      // "ready".
      const Diagnostic finding = Diagnostic(
        code: 'AGENT_024',
        severity: Severity.blocking,
        why: 'needs Node.js 22.19 or newer, and this computer has 20.19.2',
      );
      for (final bool signedIn in <bool>[true, false]) {
        final OnboardingAgent row = _row(
          _with(
            presence: AgentPresence.depot,
            signedIn: signedIn,
            cannotStart: finding,
          ),
        );
        expect(row.progress, OnboardingAgentProgress.failed);
        expect(row.failure, finding);
      }
      // A run that is under way says more than what was there before it.
      expect(
        _row(
          _with(
            presence: AgentPresence.depot,
            cannotStart: finding,
            maintenance: const AgentMaintenance(
              task: AgentRunTask.update,
              state: AgentRunState.running,
            ),
          ),
        ).progress,
        OnboardingAgentProgress.installing,
      );
    });

    test('presence', () {
      expect(
        _row(_with(presence: AgentPresence.host)).presence,
        OnboardingAgentPresence.onThisComputer,
      );
      expect(
        _row(_with(presence: AgentPresence.depot)).presence,
        OnboardingAgentPresence.installedInIsolation,
      );
      expect(_row(_with()).presence, OnboardingAgentPresence.notInstalled);
    });

    test('selected: found, installed in isolation or started here', () {
      expect(_row(_with(presence: AgentPresence.host)).selected, isTrue);
      expect(_row(_with(presence: AgentPresence.depot)).selected, isTrue);
      expect(_row(_with()).selected, isFalse);
      expect(
        _row(
          _with(
            maintenance: const AgentMaintenance(
              task: AgentRunTask.install,
              state: AgentRunState.running,
            ),
          ),
        ).selected,
        isTrue,
      );
    });

    test('source: the computer only where it was found', () {
      expect(
        _row(_with(presence: AgentPresence.host)).source,
        OnboardingAgentSource.onThisComputer,
      );
      expect(
        _row(_with(presence: AgentPresence.depot)).source,
        OnboardingAgentSource.inIsolation,
      );
      expect(_row(_with()).source, OnboardingAgentSource.inIsolation);
    });

    test('isolationUnavailable, every case and an unknown one', () {
      for (final (
            IsolatedInstallObstacle obstacle,
            OnboardingIsolationUnavailable want,
          )
          in <(IsolatedInstallObstacle, OnboardingIsolationUnavailable)>[
            (
              IsolatedInstallObstacle.noRecipe,
              OnboardingIsolationUnavailable.noRecipe,
            ),
            (
              IsolatedInstallObstacle.macos,
              OnboardingIsolationUnavailable.macos,
            ),
            (
              IsolatedInstallObstacle.ownKernel,
              OnboardingIsolationUnavailable.ownKernel,
            ),
          ]) {
        expect(
          _row(_with(obstacle: obstacle, isolationUnavailable: _obstacle))
              .isolationUnavailable,
          want,
        );
      }
      expect(_row(_with()).isolationUnavailable, isNull);
      // Ein Fall, den dieser Build nicht kennt, bietet keine Installation an.
      expect(
        _row(_with(isolationUnavailable: _obstacle)).isolationUnavailable,
        OnboardingIsolationUnavailable.noRecipe,
      );
    });

    test('progress and progressLine of a running install', () {
      final OnboardingAgent row = _row(
        _with(
          maintenance: const AgentMaintenance(
            task: AgentRunTask.update,
            state: AgentRunState.running,
            progress: 'Downloading 18 of 42 MB',
          ),
        ),
      );
      expect(row.progress, OnboardingAgentProgress.installing);
      expect(row.progressLine, 'Downloading 18 of 42 MB');
      expect(row.progressFraction, isNull);
      expect(row.progressStep, isNull);
    });

    // GitHub #247: the step of a running run comes to the row; a finished
    // run leaves none.
    test('progressStep of a running install, none after it', () {
      const AgentRunStep step = AgentRunStep(
        key: 'check_files',
        values: <String, String>{'agent': 'pi'},
      );
      expect(
        _row(
          _with(
            maintenance: const AgentMaintenance(
              task: AgentRunTask.install,
              state: AgentRunState.running,
              progress: 'Checking the files of pi',
              step: step,
            ),
          ),
        ).progressStep,
        step,
      );
      expect(
        _row(
          _with(
            maintenance: const AgentMaintenance(
              task: AgentRunTask.install,
              state: AgentRunState.done,
              step: step,
            ),
          ),
        ).progressStep,
        isNull,
      );
    });

    test('signIn of a running sign-in takes the first openable address', () {
      final OnboardingAgent row = _row(
        _with(
          presence: AgentPresence.depot,
          loginFlow: AgentLoginFlow.pastedCode,
          maintenance: const AgentMaintenance(
            task: AgentRunTask.login,
            state: AgentRunState.running,
            progress: 'Paste code here if prompted >',
            loginUrls: <AgentLoginUrl>[
              AgentLoginUrl(url: 'http://localhost:1/callback'),
              AgentLoginUrl(
                url: 'https://sign-in.example.com/oauth/authorize',
                openable: true,
              ),
            ],
          ),
        ),
      );
      expect(row.progress, OnboardingAgentProgress.signingIn);
      expect(
        row.signIn,
        const OnboardingSignIn(
          flow: AgentLoginFlow.pastedCode,
          address: 'https://sign-in.example.com/oauth/authorize',
        ),
      );
      // Seit #234 auch für eine Anmeldung: Dort steht etwa der Code einer
      // Geräte-Anmeldung.
      expect(row.progressLine, 'Paste code here if prompted >');
    });

    // GitHub #236: Den Code nennt der Hintergrunddienst eigens, samt der
    // Adresse davor; die Fortschrittszeile ist es nicht mehr.
    test('a device code and its address come from the run', () {
      final OnboardingAgent row = _row(
        _with(
          presence: AgentPresence.depot,
          loginFlow: AgentLoginFlow.deviceCode,
          maintenance: const AgentMaintenance(
            task: AgentRunTask.login,
            state: AgentRunState.running,
            progress: 'Enter the code',
            loginUrls: <AgentLoginUrl>[
              AgentLoginUrl(
                url: 'https://first.example.com/other',
                openable: true,
              ),
            ],
            deviceCode: AgentDeviceCode(
              code: 'WXYZ-1234',
              address: AgentLoginUrl(
                url: 'https://sign-in.example.com/device',
                openable: true,
              ),
            ),
          ),
        ),
      );
      expect(
        row.signIn,
        const OnboardingSignIn(
          flow: AgentLoginFlow.deviceCode,
          address: 'https://sign-in.example.com/device',
          deviceCode: 'WXYZ-1234',
        ),
      );
    });

    test('without a code from the run the row shows none', () {
      final OnboardingAgent row = _row(
        _with(
          presence: AgentPresence.depot,
          loginFlow: AgentLoginFlow.deviceCode,
          maintenance: const AgentMaintenance(
            task: AgentRunTask.login,
            state: AgentRunState.running,
            progress: 'Enter the code WXYZ-1234',
            deviceCode: AgentDeviceCode(
              code: 'WXYZ-1234',
              address: AgentLoginUrl(url: 'https://shown.example.com/only'),
            ),
          ),
        ),
      );
      final OnboardingAgent before = _row(
        _with(
          presence: AgentPresence.depot,
          loginFlow: AgentLoginFlow.deviceCode,
          maintenance: const AgentMaintenance(
            task: AgentRunTask.login,
            state: AgentRunState.running,
            progress: 'Enter the code WXYZ-1234',
          ),
        ),
      );
      expect(before.signIn?.deviceCode, '');
      // An address that may not be opened is never offered.
      expect(row.signIn?.address, '');
      expect(row.signIn?.deviceCode, 'WXYZ-1234');
    });

    test('a cancelled sign-in waits for the next one', () {
      final OnboardingAgent row = _row(
        _with(
          presence: AgentPresence.depot,
          loginFlow: AgentLoginFlow.deviceCode,
          maintenance: const AgentMaintenance(
            task: AgentRunTask.login,
            state: AgentRunState.cancelled,
          ),
        ),
      );
      expect(row.progress, OnboardingAgentProgress.installed);
      expect(row.failure, isNull);
      expect(row.signIn, isNull);
    });

    test('failure of a failed run', () {
      const Diagnostic failed = Diagnostic(
        code: 'AGENT_011',
        severity: Severity.error,
        why: 'the run ended with exit status 1',
      );
      final OnboardingAgent row = _row(
        _with(
          maintenance: const AgentMaintenance(
            task: AgentRunTask.install,
            state: AgentRunState.failed,
            diagnostics: <Diagnostic>[failed],
          ),
        ),
      );
      expect(row.progress, OnboardingAgentProgress.failed);
      expect(row.failure, failed);
    });

    test('installed: a copy in isolation, a done install, a sign-in run', () {
      // GitHub #229: ein ausgelassener Agent braucht danach die Anmeldung,
      // nicht die Installation, wenn er schon installiert ist.
      const AgentMaintenance failedInstall = AgentMaintenance(
        task: AgentRunTask.install,
        state: AgentRunState.failed,
      );
      const AgentMaintenance failedLogin = AgentMaintenance(
        task: AgentRunTask.login,
        state: AgentRunState.failed,
      );
      expect(_row(_with()).installed, isFalse);
      expect(_row(_with(maintenance: failedInstall)).installed, isFalse);
      expect(_row(_with(maintenance: failedLogin)).installed, isTrue);
      expect(_row(_with(presence: AgentPresence.depot)).installed, isTrue);
      expect(
        _row(
          _with(
            maintenance: const AgentMaintenance(
              task: AgentRunTask.install,
              state: AgentRunState.done,
            ),
          ),
        ).installed,
        isTrue,
      );
    });

    test('a stored sign-in is ready', () {
      expect(
        _row(_with(presence: AgentPresence.depot, signedIn: true)).progress,
        OnboardingAgentProgress.ready,
      );
    });

    test('installed without a sign-in waits for it', () {
      expect(
        _row(
          _with(
            presence: AgentPresence.depot,
            loginFlow: AgentLoginFlow.deviceCode,
          ),
        ).progress,
        OnboardingAgentProgress.installed,
      );
      final OnboardingAgent key = _row(
        _with(presence: AgentPresence.depot, loginFlow: AgentLoginFlow.apiKey),
      );
      expect(key.progress, OnboardingAgentProgress.signingIn);
      expect(key.signIn, const OnboardingSignIn(flow: AgentLoginFlow.apiKey));
    });

    test('nothing to report waits', () {
      final OnboardingAgent row = _row(_with(presence: AgentPresence.host));
      expect(row.progress, OnboardingAgentProgress.waiting);
      expect(row.signIn, isNull);
      expect(row.failure, isNull);
    });
  });

  test('the example data of #190 go there and back', () {
    for (final MapEntry<String, OnboardingView> example
        in examples.goldenStates.entries) {
      // Das Prüfen eines Codes und das Ende einer Anmeldung legt erst die
      // Sitzung über die Antwort (GitHub #264); die Antwort allein kennt sie
      // nicht.
      if (example.key == 'install_checking' ||
          example.key == 'install_sign_in_ended') {
        continue;
      }
      final OnboardingView back = onboardingViewOf(
        _statusOf(example.value),
        step: example.value.step,
      );
      expect(back.step, example.value.step, reason: example.key);
      expect(back.isolation, example.value.isolation, reason: example.key);
      expect(back.updates, example.value.updates, reason: example.key);
      expect(
        back.agents.map(_daemonPart).toList(),
        example.value.agents.map(_daemonPart).toList(),
        reason: example.key,
      );
    }
  });

  group('the provider', () {
    Future<OnboardingView?> read(FakeDaemonClient fake) async {
      final ProviderContainer container = ProviderContainer(
        overrides: [daemonClientProvider.overrideWithValue(fake)],
      );
      addTearDown(container.dispose);
      // Hält den Provider über das Laden hinaus am Leben (autoDispose).
      container.listen(onboardingViewProvider, (_, _) {});
      return container.read(onboardingViewProvider.future);
    }

    test('turns the answer of the fake into the view', () async {
      final FakeDaemonClient fake = FakeDaemonClient()
        ..onboardingOnHost = <String>{'claude'};
      final OnboardingView? view = await read(fake);
      expect(view, isNotNull);
      expect(view!.isolation.recommended, IsolationLevel.kernel);
      final OnboardingAgent claude = view.agents.first;
      expect(claude.presence, OnboardingAgentPresence.onThisComputer);
      expect(claude.selected, isTrue);
      expect(claude.about, isNotEmpty);
    });

    test('a background service before 1.70 gives no state', () async {
      final FakeDaemonClient fake = FakeDaemonClient()..onboardingKnown = false;
      expect(await read(fake), isNull);
    });

    test('CONFIG_003 gives no state either, and no error', () async {
      final FakeDaemonClient fake = FakeDaemonClient()
        ..onboardingFailure = const Diagnostic(
          code: 'CONFIG_003',
          severity: Severity.error,
          why: 'the request names no operation',
        );
      expect(await read(fake), isNull);
    });

    test('a background service without a sandbox gives no state', () async {
      final FakeDaemonClient fake = FakeDaemonClient()
        ..onboardingFailure = const Diagnostic(
          code: 'IPC_006',
          severity: Severity.error,
          why: 'this background service runs no sandbox',
        );
      expect(await read(fake), isNull);
    });

    test('another refusal stays an error', () async {
      final FakeDaemonClient fake = FakeDaemonClient()
        ..onboardingFailure = const Diagnostic(
          code: 'SANDBOX_056',
          severity: Severity.error,
          why: 'the isolation level does not start',
        );
      await expectLater(read(fake), throwsA(isA<DaemonException>()));
    });

    test('the status provider reads the same answer', () async {
      final FakeDaemonClient fake = FakeDaemonClient()
        ..onboardingFinished = null;
      final ProviderContainer container = ProviderContainer(
        overrides: [daemonClientProvider.overrideWithValue(fake)],
      );
      addTearDown(container.dispose);
      container.listen(onboardingStatusProvider, (_, _) {});
      final OnboardingStatus? status = await container.read(
        onboardingStatusProvider.future,
      );
      expect(status?.finished, isNull);
      expect(fake.onboardingCalls.single.kind, OnboardingOpKind.status);
    });
  });
}
