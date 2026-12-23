// `Onboarding` from the wire into the domain and back (GitHub #231): the
// enums agree member by member with the wire, an answer keeps every field,
// and a request carries its operation and level.

import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/convert.dart';
import 'package:humanitl/core/ipc/generated/humanitl/v1/humanitl.pb.dart' as pb;

import 'convert_test.dart' show checkParity;

void main() {
  test('the onboarding enums agree with the wire', () {
    checkParity(
      pb.OnboardingPresence.values,
      AgentPresence.values,
      'ONBOARDING_PRESENCE_',
    );
    checkParity(
      pb.OnboardingIsolationUnavailable.values,
      IsolatedInstallObstacle.values,
      'ONBOARDING_ISOLATION_UNAVAILABLE_',
    );
  });

  test('an answer keeps levels, agents and the note of the run', () {
    final pb.OnboardingStatus wire = pb.OnboardingStatus(
      backends: pb.SandboxBackendList(
        minIsolation: pb.IsolationLevel.ISOLATION_LEVEL_NAMESPACES,
        autoBackend: 'system',
        backends: <pb.SandboxBackend>[
          pb.SandboxBackend(
            name: 'system',
            isolationLevel: pb.IsolationLevel.ISOLATION_LEVEL_NAMESPACES,
            available: true,
          ),
        ],
      ),
      recommended: pb.IsolationLevel.ISOLATION_LEVEL_NAMESPACES,
      agents: <pb.OnboardingAgent>[
        pb.OnboardingAgent(
          agent: 'sixth',
          displayName: 'Sixth Agent',
          presence: pb.OnboardingPresence.ONBOARDING_PRESENCE_DEPOT,
          about: 'A stand-in.',
          isolationUnavailable: pb.Diagnostic(
            code: 'AGENT_023',
            why: 'no recipe',
          ),
          isolationUnavailableReason: pb
              .OnboardingIsolationUnavailable
              .ONBOARDING_ISOLATION_UNAVAILABLE_OWN_KERNEL,
          loginFlow: pb.AgentLoginFlow.AGENT_LOGIN_FLOW_DEVICE_CODE,
          signedIn: true,
          cannotStart: pb.Diagnostic(code: 'AGENT_024', why: 'too old'),
          usesModelServer: true,
          usesStoredKey: true,
          maintenance: pb.AgentMaintenance(
            task: 'install',
            state: 'running',
            progress: 'Downloading 6 of 42 MB',
            step: pb.AgentRunStep(
              key: 'run_installer',
              values: <pb.AgentRunStepValue>[
                pb.AgentRunStepValue(name: 'agent', value: 'Sixth Agent'),
              ],
            ),
          ),
        ),
      ],
      finished: pb.OnboardingFinished(
        at: '2026-12-17T10:00:00Z',
        level: pb.IsolationLevel.ISOLATION_LEVEL_KERNEL,
      ),
    );
    final OnboardingStatus status = wire.toDomain();
    expect(status.backends.minIsolation, IsolationLevel.namespaces);
    expect(status.backends.backends.single.available, isTrue);
    expect(status.recommended, IsolationLevel.namespaces);
    expect(
      status.finished,
      const OnboardingFinished(
        at: '2026-12-17T10:00:00Z',
        level: IsolationLevel.kernel,
      ),
    );
    final OnboardingAgentState agent = status.agents.single;
    expect(agent.agent, 'sixth');
    expect(agent.displayName, 'Sixth Agent');
    expect(agent.presence, AgentPresence.depot);
    expect(agent.about, 'A stand-in.');
    expect(agent.isolationUnavailable?.code, 'AGENT_023');
    expect(agent.obstacle, IsolatedInstallObstacle.ownKernel);
    expect(agent.loginFlow, AgentLoginFlow.deviceCode);
    expect(agent.signedIn, isTrue);
    expect(agent.cannotStart?.code, 'AGENT_024');
    expect(agent.usesModelServer, isTrue);
    expect(agent.usesStoredKey, isTrue);
    expect(agent.maintenance?.running, isTrue);
    expect(agent.maintenance?.progress, 'Downloading 6 of 42 MB');
    // GitHub #247: the step comes over the wire next to the English line.
    expect(
      agent.maintenance?.step,
      const AgentRunStep(
        key: 'run_installer',
        values: <String, String>{'agent': 'Sixth Agent'},
      ),
    );
  });

  test('an answer without a note, a recommendation or a known presence', () {
    final OnboardingStatus status = pb.OnboardingStatus(
      agents: <pb.OnboardingAgent>[pb.OnboardingAgent(agent: 'sixth')],
    ).toDomain();
    expect(status.finished, isNull);
    expect(status.recommended, isNull);
    final OnboardingAgentState agent = status.agents.single;
    expect(agent.presence, AgentPresence.none);
    expect(agent.isolationUnavailable, isNull);
    expect(agent.obstacle, isNull);
    expect(agent.loginFlow, AgentLoginFlow.unknown);
    expect(agent.maintenance, isNull);
  });

  test('a request carries its operation and its level', () {
    final pb.OnboardingRequest status = const OnboardingOp.status().toProto();
    expect(status.hasStatus(), isTrue);
    expect(status.status.level, pb.IsolationLevel.ISOLATION_LEVEL_UNSPECIFIED);
    final pb.OnboardingRequest looked = const OnboardingOp.status(
      IsolationLevel.kernel,
    ).toProto();
    expect(looked.status.level, pb.IsolationLevel.ISOLATION_LEVEL_KERNEL);
    final pb.OnboardingRequest finish = const OnboardingOp.finish(
      IsolationLevel.namespaces,
    ).toProto();
    expect(finish.hasFinish(), isTrue);
    expect(finish.finish.level, pb.IsolationLevel.ISOLATION_LEVEL_NAMESPACES);
    expect(finish.finish.levelChosen, isFalse);
    final pb.OnboardingRequest chosen = const OnboardingOp.finish(
      IsolationLevel.namespaces,
      chosen: true,
    ).toProto();
    expect(chosen.finish.levelChosen, isTrue);
    expect(const OnboardingOp.reset().toProto().hasReset(), isTrue);
  });

  // GitHub #236: the code of a running sign-in and the cancel of a run.
  test('a device code comes over the wire, and a cancel goes out', () {
    final AgentMaintenance run = pb.AgentMaintenance(
      task: 'login',
      state: 'running',
      deviceCode: pb.AgentDeviceCode(
        code: 'WXYZ-1234',
        address: pb.AgentLoginUrl(
          url: 'https://sign-in.example.com/device',
          openable: true,
        ),
      ),
    ).toDomain();
    expect(run.deviceCode?.code, 'WXYZ-1234');
    expect(run.deviceCode?.address?.url, 'https://sign-in.example.com/device');
    expect(run.deviceCode?.address?.openable, isTrue);
    final AgentMaintenance bare = pb.AgentMaintenance(
      task: 'login',
      state: 'running',
      deviceCode: pb.AgentDeviceCode(code: 'WXYZ-1234'),
    ).toDomain();
    expect(bare.deviceCode?.address, isNull);
    expect(
      pb.AgentMaintenance(
        task: 'login',
        state: 'running',
      ).toDomain().deviceCode,
      isNull,
    );
    final pb.AgentsRequest cancel = const AgentsOp.cancel('sixth').toProto();
    expect(cancel.hasCancel(), isTrue);
    expect(cancel.cancel.agent, 'sixth');
  });

  // GitHub #268: the rejection of a pasted code, reason and next step only.
  test(
    'a rejected code comes over the wire as reason, next step and count',
    () {
      AgentSignInRejection? of(pb.AgentSignInRejection? wire) =>
          pb.AgentMaintenance(
            task: 'login',
            state: 'running',
            signInRejection: wire,
          ).toDomain().signInRejection;
      expect(
        of(
          pb.AgentSignInRejection(
            reason: 'incomplete',
            next: 'paste_again',
            count: 1,
          ),
        ),
        const AgentSignInRejection(
          reason: AgentRejectionReason.incomplete,
          next: AgentRejectionNext.pasteAgain,
          count: 1,
        ),
      );
      expect(
        of(
          pb.AgentSignInRejection(
            reason: 'not_accepted',
            next: 'new_sign_in',
            count: 3,
          ),
        ),
        const AgentSignInRejection(
          reason: AgentRejectionReason.notAccepted,
          next: AgentRejectionNext.newSignIn,
          count: 3,
        ),
      );
      // A later reason or step this build does not know: a new sign-in,
      // which always takes a code.
      expect(
        of(pb.AgentSignInRejection(reason: 'locked', next: 'wait', count: 2)),
        const AgentSignInRejection(
          reason: AgentRejectionReason.unknown,
          next: AgentRejectionNext.newSignIn,
          count: 2,
        ),
      );
      expect(of(null), isNull);
      expect(of(pb.AgentSignInRejection()), isNull);
    },
  );
}
