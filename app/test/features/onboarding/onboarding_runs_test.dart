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
  bool usesModelServer = false,
  bool usesStoredKey = false,
}) => OnboardingAgentState(
  agent: id,
  displayName: id,
  presence: presence,
  loginFlow: flow,
  maintenance: run,
  usesModelServer: usesModelServer,
  usesStoredKey: usesStoredKey,
);

/// The agents that would sign in otherwise, each in its own form.
const Map<String, AgentLoginFlow> _signIns = <String, AgentLoginFlow>{
  'claude': AgentLoginFlow.pastedCode,
  'codex': AgentLoginFlow.deviceCode,
  'pi': AgentLoginFlow.apiKey,
  'agy': AgentLoginFlow.apiKey,
};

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

  // GitHub #320. Mutation proof: with `signedIn` alone in `signInDone` every
  // row waits for a sign-in, and Claude Code starts one by itself.
  test('an agent on the model server or with a stored key is ready, without '
      'a key field and without a sign-in run', () {
    for (final (bool server, bool key) in <(bool, bool)>[
      (true, false),
      (false, true),
    ]) {
      final OnboardingSession session = _session(<OnboardingAgentState>[
        for (final MapEntry<String, AgentLoginFlow> entry in _signIns.entries)
          _agent(
            entry.key,
            presence: AgentPresence.depot,
            flow: entry.value,
            usesModelServer: server,
            usesStoredKey: key,
          ),
      ]);
      for (final OnboardingAgent agent in session.view.agents) {
        expect(agent.progress, OnboardingAgentProgress.ready, reason: agent.id);
        expect(agent.signIn, isNull, reason: agent.id);
      }
      expect(nextRun(session), isNull);
      // A sign-in run the person started and that got lost is no gap either.
      expect(
        interruptedIn(
          session.copyWith(started: <String>{'login:claude', 'login:codex'}),
          session.status,
        ),
        isEmpty,
      );
    }
  });

  // GitHub #325. Mutation proof: `ready` for the terminal and the unknown form
  // in `_overlay`.
  test(
    'Ready never stands at an agent without a sign-in, whatever its form',
    () {
      for (final AgentLoginFlow flow in AgentLoginFlow.values) {
        for (final (bool server, bool key) in <(bool, bool)>[
          (false, false),
          (true, false),
          (false, true),
        ]) {
          final OnboardingAgent agent = _session(<OnboardingAgentState>[
            _agent(
              'a',
              presence: AgentPresence.depot,
              flow: flow,
              usesModelServer: server,
              usesStoredKey: key,
            ),
          ]).view.agents.single;
          expect(
            agent.progress,
            server || key
                ? OnboardingAgentProgress.ready
                : switch (flow) {
                    AgentLoginFlow.apiKey => OnboardingAgentProgress.signingIn,
                    AgentLoginFlow.pastedCode || AgentLoginFlow.deviceCode =>
                      OnboardingAgentProgress.installed,
                    AgentLoginFlow.terminalPrompt || AgentLoginFlow.unknown =>
                      OnboardingAgentProgress.signsInAtStart,
                  },
            reason: '$flow, server $server, key $key',
          );
          expect(
            agent.signInSpared,
            server
                ? OnboardingSignInSpared.modelServer
                : key
                ? OnboardingSignInSpared.storedKey
                : null,
            reason: '$flow, server $server, key $key',
          );
        }
      }
    },
  );

  // Mutation proof: null for the installation of this computer.
  test('an agent of this computer is ready, and says that Humanitl cannot see '
      'its sign-in', () {
    for (final (bool server, OnboardingSignInSpared why)
        in <(bool, OnboardingSignInSpared)>[
          (false, OnboardingSignInSpared.onThisComputer),
          (true, OnboardingSignInSpared.modelServer),
        ]) {
      final OnboardingAgent agent = _session(<OnboardingAgentState>[
        _agent(
          'a',
          presence: AgentPresence.host,
          flow: AgentLoginFlow.apiKey,
          usesModelServer: server,
        ),
      ]).view.agents.single;
      expect(agent.progress, OnboardingAgentProgress.ready);
      expect(agent.signInSpared, why);
    }
  });

  test('without a server and a key each waits for its sign-in', () {
    final OnboardingSession session = _session(<OnboardingAgentState>[
      for (final MapEntry<String, AgentLoginFlow> entry in _signIns.entries)
        _agent(entry.key, presence: AgentPresence.depot, flow: entry.value),
    ]);
    for (final OnboardingAgent agent in session.view.agents) {
      expect(
        agent.progress,
        isNot(OnboardingAgentProgress.ready),
        reason: agent.id,
      );
      expect(
        agent.signIn != null,
        _signIns[agent.id] == AgentLoginFlow.apiKey,
        reason: agent.id,
      );
    }
    expect(nextRun(session), (agent: 'claude', kind: AgentsOpKind.login));
    expect(
      interruptedIn(
        session.copyWith(started: <String>{'login:claude'}),
        session.status,
      ),
      <String>{'claude'},
    );
  });

  // Mutation proof: without the presence in `signInDone` the row is ready
  // before anything is installed.
  test('the model server installs nothing: a missing agent still waits for '
      'its install', () {
    final OnboardingSession session = _session(<OnboardingAgentState>[
      _agent('claude', usesModelServer: true),
    ]);
    expect(
      session.view.agents.single.progress,
      OnboardingAgentProgress.waiting,
    );
    expect(nextRun(session), (agent: 'claude', kind: AgentsOpKind.install));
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

    // Läuft ein anderer gewählter Agent noch, geht es weiter, ohne der
    // nächste Schritt zu sein (GitHub #325).
    final OnboardingSession other = _session(agents)
        .copyWith(skipped: <String>{'a'});
    expect(other.view.canLeaveInstall, isTrue);
    expect(other.view.installSettled, isFalse);
  });
}
