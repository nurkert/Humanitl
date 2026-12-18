// Welcher Lauf auf dem vierten Bildschirm als Nächstes startet (GitHub
// #234), und mit welcher Stufe „Überspringen" `finish` schickt.

import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/features/onboarding/onboarding_controller.dart';
import 'package:humanitl/features/onboarding/onboarding_runs.dart';
import 'package:humanitl/features/onboarding/onboarding_session.dart';
import 'package:humanitl/features/onboarding/onboarding_view.dart';

const SandboxBackendInfo _namespaces = SandboxBackendInfo(
  name: 'namespaces-backend',
  isolation: IsolationLevel.namespaces,
  available: true,
  selected: true,
);

const SandboxBackendInfo _kernel = SandboxBackendInfo(
  name: 'kernel',
  isolation: IsolationLevel.kernel,
  available: true,
);

const SandboxBackendList _backends = SandboxBackendList(
  backends: <SandboxBackendInfo>[_namespaces, _kernel],
  minIsolation: IsolationLevel.policy,
);

OnboardingAgentState _agent(
  String id, {
  AgentPresence presence = AgentPresence.none,
  AgentLoginFlow flow = AgentLoginFlow.pastedCode,
  AgentMaintenance? run,
}) => OnboardingAgentState(
  agent: id,
  displayName: id,
  presence: presence,
  loginFlow: flow,
  maintenance: run,
);

OnboardingSession _session(
  List<OnboardingAgentState> agents, {
  OnboardingStep step = OnboardingStep.install,
  Set<String> started = const <String>{},
  Set<String> retry = const <String>{},
  Set<String> later = const <String>{},
}) => OnboardingSession(
  status: OnboardingStatus(
    backends: _backends,
    recommended: IsolationLevel.namespaces,
    agents: agents,
  ),
  step: step,
  uses: <String, bool>{
    for (final OnboardingAgentState a in agents) a.agent: true,
  },
  started: started,
  retry: retry,
  later: later,
);

const AgentMaintenance _running = AgentMaintenance(
  task: AgentRunTask.install,
  state: AgentRunState.running,
);

const AgentMaintenance _failed = AgentMaintenance(
  task: AgentRunTask.install,
  state: AgentRunState.failed,
);

void main() {
  test('installs go first, in order, then the sign-ins', () {
    final List<OnboardingAgentState> agents = <OnboardingAgentState>[
      _agent('a', presence: AgentPresence.depot),
      _agent('b'),
    ];
    expect(nextRun(_session(agents)), (agent: 'b', kind: AgentsOpKind.install));
    expect(nextRun(_session(agents, started: <String>{'install:b'})), (
      agent: 'a',
      kind: AgentsOpKind.login,
    ));
  });

  test('nothing starts on another screen or while a run goes', () {
    expect(
      nextRun(
        _session(<OnboardingAgentState>[
          _agent('a'),
        ], step: OnboardingStep.agents),
      ),
      isNull,
    );
    expect(
      nextRun(
        _session(<OnboardingAgentState>[
          _agent('a', run: _running),
          _agent('b'),
        ]),
      ),
      isNull,
    );
  });

  test('a failed run starts again only after Try again', () {
    final List<OnboardingAgentState> agents = <OnboardingAgentState>[
      _agent('a', run: _failed),
    ];
    expect(nextRun(_session(agents)), isNull);
    expect(nextRun(_session(agents, retry: <String>{'a'})), (
      agent: 'a',
      kind: AgentsOpKind.install,
    ));
  });

  test('an API key, a sign-in in the terminal and Later start no run', () {
    expect(
      nextRun(
        _session(
          <OnboardingAgentState>[
            _agent(
              'a',
              presence: AgentPresence.depot,
              flow: AgentLoginFlow.apiKey,
            ),
            _agent(
              'b',
              presence: AgentPresence.depot,
              flow: AgentLoginFlow.terminalPrompt,
            ),
            _agent('c', presence: AgentPresence.depot),
          ],
          later: <String>{'c'},
        ),
      ),
      isNull,
    );
  });

  test('the level of today: the selected backend, at least the minimum', () {
    expect(todayLevel(_backends), IsolationLevel.namespaces);
    expect(
      todayLevel(
        const SandboxBackendList(
          backends: <SandboxBackendInfo>[_namespaces, _kernel],
          minIsolation: IsolationLevel.kernel,
        ),
      ),
      IsolationLevel.kernel,
    );
    expect(
      todayLevel(
        const SandboxBackendList(
          backends: <SandboxBackendInfo>[],
          minIsolation: IsolationLevel.policy,
        ),
      ),
      IsolationLevel.policy,
    );
  });

  test('after finish the level is the one the service took', () {
    final OnboardingStatus taken = OnboardingStatus(
      backends: _backends,
      recommended: IsolationLevel.namespaces,
      finished: const OnboardingFinished(
        at: '2026-12-17T10:00:00Z',
        level: IsolationLevel.kernel,
      ),
    );
    final OnboardingSession before = OnboardingSession(
      status: taken,
      level: IsolationLevel.namespaces,
    );
    expect(before.chosenLevel, IsolationLevel.namespaces);
    expect(before.copyWith(finished: true).chosenLevel, IsolationLevel.kernel);
  });

  test('a run of an agent put off holds no other one back', () {
    final OnboardingSession session = _session(
      <OnboardingAgentState>[
        _agent(
          'beta',
          presence: AgentPresence.depot,
          run: const AgentMaintenance(
            sandboxId: 'maint-beta-login',
            task: AgentRunTask.login,
            state: AgentRunState.running,
          ),
        ),
        _agent('gamma', presence: AgentPresence.depot),
      ],
      started: <String>{'login:beta'},
      later: <String>{'beta'},
    );
    expect(nextRun(session), (agent: 'gamma', kind: AgentsOpKind.login));
  });

  test('a skipped agent leaves the selection and unlocks Continue', () {
    // GitHub #229: eine Auswahl, deren einziger Agent scheiterte.
    final List<OnboardingAgentState> agents = <OnboardingAgentState>[
      _agent('a', run: _failed),
      _agent('b', run: _running),
    ];
    final OnboardingSession failed = OnboardingSession(
      status: OnboardingStatus(
        backends: _backends,
        recommended: IsolationLevel.namespaces,
        agents: agents.sublist(0, 1),
      ),
      step: OnboardingStep.install,
      uses: const <String, bool>{'a': true},
      retry: const <String>{'a'},
    );
    expect(failed.view.canLeaveInstall, isFalse);
    final OnboardingSession skipped = failed.copyWith(skipped: <String>{'a'});
    final OnboardingAgent row = skipped.view.agents.single;
    expect(row.skipped, isTrue);
    expect(row.selected, isFalse);
    expect(skipped.view.chosenAgents, isEmpty);
    expect(skipped.view.installRows.map((OnboardingAgent a) => a.id), <String>[
      'a',
    ]);
    expect(skipped.view.skipped.map((OnboardingAgent a) => a.id), <String>[
      'a',
    ]);
    expect(skipped.view.canLeaveInstall, isTrue);
    // Auch ein offenes „Erneut versuchen" startet für ihn nichts mehr.
    expect(nextRun(skipped), isNull);

    // Läuft ein anderer gewählter Agent noch, bleibt der Bildschirm zu.
    final OnboardingSession other = _session(agents)
        .copyWith(skipped: <String>{'a'});
    expect(other.view.canLeaveInstall, isFalse);
  });
}
