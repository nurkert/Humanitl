// Die Beispieldaten der Erstlauf-Strecke (GitHub #190): jeder Zustand, den
// die Spezifikation als Golden verlangt, als fester `OnboardingView`. Die
// Widget-Tests und die Goldens lesen dieselben Werte, damit ein Bild genau
// das zeigt, was ein Test geprüft hat.

import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/features/onboarding/onboarding_flow.dart';

/// Linux auf x86-64 ohne `/dev/kvm`: die Namensräume starten, der eigene
/// Kernel nicht, mit dem Befund des Hintergrunddienstes.
final SandboxBackendList linuxWithoutKernel = SandboxBackendList(
  minIsolation: IsolationLevel.policy,
  autoBackend: DoctorCheckId.sandboxTool,
  backends: <SandboxBackendInfo>[
    FakeSandboxBackends.defaultSandboxBackends.backends[0],
    FakeSandboxBackends.defaultSandboxBackends.backends[1],
    FakeSandboxBackends.kernelBackendUnavailable,
  ],
);

/// Linux auf x86-64 mit `/dev/kvm`: jede Stufe dieses Rechners startet.
const SandboxBackendList linuxWithKernel =
    FakeSandboxBackends.defaultSandboxBackends;

/// Ein Mac: nur die Kernel-Richtlinie.
const SandboxBackendList macos = SandboxBackendList(
  minIsolation: IsolationLevel.policy,
  autoBackend: 'seatbelt',
  backends: <SandboxBackendInfo>[
    SandboxBackendInfo(
      name: 'seatbelt',
      isolation: IsolationLevel.policy,
      available: true,
      selected: true,
    ),
  ],
);

final OnboardingIsolation isolationLinux = OnboardingIsolation(
  backends: linuxWithoutKernel,
  recommended: IsolationLevel.namespaces,
  chosen: IsolationLevel.namespaces,
);

const OnboardingIsolation isolationLinuxKernel = OnboardingIsolation(
  backends: linuxWithKernel,
  recommended: IsolationLevel.kernel,
  chosen: IsolationLevel.kernel,
);

const OnboardingIsolation isolationMacos = OnboardingIsolation(
  backends: macos,
  recommended: IsolationLevel.policy,
  chosen: IsolationLevel.policy,
);

/// Ein Agent mit den Namen der eingebauten Adapter.
OnboardingAgent agent(
  String id, {
  OnboardingAgentPresence presence = OnboardingAgentPresence.notInstalled,
  bool selected = false,
  OnboardingAgentSource source = OnboardingAgentSource.inIsolation,
  OnboardingIsolationUnavailable? unavailable,
  OnboardingAgentProgress progress = OnboardingAgentProgress.waiting,
  String progressLine = '',
  AgentRunStep? progressStep,
  double? progressFraction,
  OnboardingSignIn? signIn,
  OnboardingSignInEnd? signInEnd,
  bool codeNotTaken = false,
  AgentSignInRejection? rejection,
  Diagnostic? failure,
  bool installed = false,
  bool skipped = false,
  List<String> versionCheckHosts = const <String>[],
  List<String> updateHosts = const <String>[],
}) => OnboardingAgent(
  id: id,
  name: switch (id) {
    'claude' => 'Claude Code',
    'codex' => 'Codex',
    'opencode' => 'OpenCode',
    _ => id,
  },
  // Der Satz kommt in O.2 vom Adapter, wie der Hintergrunddienst ihn
  // schickt, auf Englisch.
  about: switch (id) {
    'claude' => 'The coding agent by Anthropic, for the terminal.',
    'codex' => 'The coding agent by OpenAI, for the terminal.',
    'opencode' =>
      'An open-source coding agent that works with many model servers.',
    'pi' => 'A small coding agent you can extend.',
    _ => '',
  },
  presence: presence,
  selected: selected,
  source: source,
  isolationUnavailable: unavailable,
  progress: progress,
  progressLine: progressLine,
  progressStep: progressStep,
  progressFraction: progressFraction,
  signIn: signIn,
  signInEnd: signInEnd,
  codeNotTaken: codeNotTaken,
  rejection: rejection,
  failure: failure,
  installed: installed,
  skipped: skipped,
  versionCheckHosts: versionCheckHosts,
  updateHosts: updateHosts,
);

OnboardingView _view(
  OnboardingStep step,
  List<OnboardingAgent> agents, {
  OnboardingIsolation? isolation,
  OnboardingUpdates? updates,
}) => OnboardingView(
  step: step,
  isolation: isolation ?? isolationLinux,
  agents: agents,
  updates: updates,
);

/// Screen 1.
final OnboardingView welcome = _view(
  OnboardingStep.welcome,
  const <OnboardingAgent>[],
);

/// Screen 2 under Linux without the own kernel.
final OnboardingView isolationOnLinux = _view(
  OnboardingStep.isolation,
  const <OnboardingAgent>[],
);

/// Screen 2 under Linux with the own kernel.
final OnboardingView isolationOnLinuxKernel = _view(
  OnboardingStep.isolation,
  const <OnboardingAgent>[],
  isolation: isolationLinuxKernel,
);

/// Screen 2 on a Mac.
final OnboardingView isolationOnMacos = _view(
  OnboardingStep.isolation,
  const <OnboardingAgent>[],
  isolation: isolationMacos,
);

/// Screen 3: no agent found, nothing chosen.
final OnboardingView agentsNoneFound = _view(
  OnboardingStep.agents,
  <OnboardingAgent>[
    agent('claude'),
    agent('codex'),
    agent('opencode'),
    agent('pi'),
  ],
);

/// Screen 3: Claude Code found on this computer and preselected; Codex
/// ticked by the person, so the picture shows what an install says.
final OnboardingView agentsOneFound = _view(
  OnboardingStep.agents,
  <OnboardingAgent>[
    agent(
      'claude',
      presence: OnboardingAgentPresence.onThisComputer,
      selected: true,
      source: OnboardingAgentSource.onThisComputer,
    ),
    agent('codex', selected: true),
    agent('opencode'),
    agent('pi'),
  ],
);

/// Screen 3 on a Mac: nothing can be installed in isolation; the agent
/// found on this computer is used from there.
final OnboardingView agentsOnMacos = _view(
  OnboardingStep.agents,
  <OnboardingAgent>[
    agent(
      'claude',
      presence: OnboardingAgentPresence.onThisComputer,
      selected: true,
      source: OnboardingAgentSource.onThisComputer,
      unavailable: OnboardingIsolationUnavailable.macos,
    ),
    agent('codex', unavailable: OnboardingIsolationUnavailable.macos),
    agent('opencode', unavailable: OnboardingIsolationUnavailable.macos),
    agent('pi', unavailable: OnboardingIsolationUnavailable.macos),
  ],
  isolation: isolationMacos,
);

/// The failure of an install, as the background service words it.
const Diagnostic installFailed = Diagnostic(
  code: 'AGENT_011',
  severity: Severity.error,
  why:
      'The install of Codex ended with exit status 1 at the step "npm '
      'install": the package registry did not answer. Nothing was taken over.',
);

OnboardingView _install(List<OnboardingAgent> agents) =>
    _view(OnboardingStep.install, agents);

OnboardingAgent _ready(String id) =>
    agent(id, selected: true, progress: OnboardingAgentProgress.ready);

/// Screen 4: one ready, one installing, one waiting.
final OnboardingView installRunning = _install(<OnboardingAgent>[
  _ready('claude'),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.installing,
    progressLine: 'Downloading @openai/codex 0.48.0 · 18 of 42 MB',
    progressFraction: 0.43,
  ),
  agent('pi', selected: true),
]);

/// Screen 4 with a failed row; the others go on.
final OnboardingView installFailedRow = _install(<OnboardingAgent>[
  _ready('claude'),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.failed,
    failure: installFailed,
  ),
  agent(
    'pi',
    selected: true,
    progress: OnboardingAgentProgress.installing,
    progressLine: 'Checking the files of pi',
  ),
]);

/// Screen 4 with a sign-in by a code pasted from the browser.
final OnboardingView installSignInCode = _install(<OnboardingAgent>[
  agent(
    'claude',
    selected: true,
    progress: OnboardingAgentProgress.signingIn,
    signIn: const OnboardingSignIn(
      flow: AgentLoginFlow.pastedCode,
      address: 'https://sign-in.example.com/oauth/authorize',
    ),
  ),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.installing,
    progressLine: 'Downloading @openai/codex 0.48.0 · 6 of 42 MB',
    progressFraction: 0.14,
  ),
  agent('pi', selected: true),
]);

/// Screen 4 with a sign-in by a device code.
final OnboardingView installSignInDevice = _install(<OnboardingAgent>[
  _ready('claude'),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.signingIn,
    signIn: const OnboardingSignIn(
      flow: AgentLoginFlow.deviceCode,
      address: 'https://sign-in.example.com/device',
      deviceCode: 'WDJB-MJHT',
    ),
  ),
  agent('pi', selected: true),
]);

/// Screen 4 with a sign-in by an API key.
final OnboardingView installSignInKey = _install(<OnboardingAgent>[
  _ready('claude'),
  _ready('codex'),
  agent(
    'pi',
    selected: true,
    progress: OnboardingAgentProgress.signingIn,
    signIn: const OnboardingSignIn(flow: AgentLoginFlow.apiKey),
  ),
]);

/// Screen 4, everything ready.
final OnboardingView installAllReady = _install(<OnboardingAgent>[
  _ready('claude'),
  _ready('codex'),
  _ready('pi'),
]);

/// Screen 4 before anything is ready: "Continue" stays off.
final OnboardingView installNothingReady = _install(<OnboardingAgent>[
  agent(
    'claude',
    selected: true,
    progress: OnboardingAgentProgress.installing,
    progressLine: 'Downloading',
  ),
  agent('codex', selected: true),
]);

/// Screen 5.
final OnboardingView ready = _view(OnboardingStep.ready, <OnboardingAgent>[
  _ready('claude'),
  _ready('codex'),
  agent('opencode'),
]);

/// Every state with a golden, by the middle part of its name.
final Map<String, OnboardingView> goldenStates = <String, OnboardingView>{
  'welcome': welcome,
  'isolation_linux': isolationOnLinux,
  'isolation_linux_kernel': isolationOnLinuxKernel,
  'isolation_macos': isolationOnMacos,
  'agents_none_found': agentsNoneFound,
  'agents_one_found': agentsOneFound,
  'agents_macos': agentsOnMacos,
  'install_running': installRunning,
  'install_failed': installFailedRow,
  'install_sign_in_code': installSignInCode,
  'install_sign_in_device': installSignInDevice,
  'install_sign_in_key': installSignInKey,
  'install_ready': installAllReady,
  'ready': ready,
  'ready_updates': readyUpdates,
  'ready_updates_locked': readyUpdatesLocked,
  'install_step': installCheckingFiles,
  'install_checking': installChecking,
  'install_sign_in_ended': installSignInEnded,
  'install_code_rejected': installCodeRejected,
};

/// Screen 2 after a refused `finish` (GitHub #234): the reason in one calm
/// line above the cards.
final OnboardingView isolationRefused = OnboardingView(
  step: OnboardingStep.isolation,
  isolation: isolationLinux,
  refusal: const Diagnostic(
    code: 'SANDBOX_056',
    severity: Severity.error,
    why:
        'the isolation level "Own kernel" does not start on this computer: '
        '/dev/kvm is missing; nothing was written',
  ),
);

/// Screen 4 while the flow reads the state (GitHub #234): one agent ready
/// with its key, one installing with the line the background service
/// reports and no share done, one whose sign-in was put off.
final OnboardingView installPolling = _install(<OnboardingAgent>[
  _ready('claude'),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.installing,
    progressLine: 'added 312 packages in 9s',
  ),
  agent('pi', selected: true, progress: OnboardingAgentProgress.signInLater),
]);

/// The ready screen after the person skipped a failed agent (GitHub #229):
/// one agent ready, one named as not set up with the ways to set it up
/// later.
final OnboardingView readySkipped = _view(
  OnboardingStep.ready,
  <OnboardingAgent>[
    _ready('claude'),
    agent(
      'codex',
      progress: OnboardingAgentProgress.failed,
      failure: installFailed,
      skipped: true,
    ),
    agent('opencode'),
  ],
);

/// The agents of the ready screen with the question about agent updates
/// (GitHub #223): one set up in isolation in this run, one used from this
/// computer, which the question does not concern, and one installed in
/// isolation by an earlier run and not chosen now, which the update rounds
/// still walk.
final List<OnboardingAgent> _updateAgents = <OnboardingAgent>[
  agent(
    'claude',
    presence: OnboardingAgentPresence.installedInIsolation,
    selected: true,
    progress: OnboardingAgentProgress.ready,
    installed: true,
    versionCheckHosts: const <String>['downloads.claude.ai'],
    updateHosts: const <String>['downloads.claude.ai'],
  ),
  agent(
    'codex',
    presence: OnboardingAgentPresence.onThisComputer,
    selected: true,
    source: OnboardingAgentSource.onThisComputer,
    progress: OnboardingAgentProgress.ready,
    versionCheckHosts: const <String>['releases.openai.com', 'github.com'],
    updateHosts: const <String>['github.com'],
  ),
  agent(
    'opencode',
    presence: OnboardingAgentPresence.installedInIsolation,
    progress: OnboardingAgentProgress.installed,
    installed: true,
    versionCheckHosts: const <String>['api.github.com', 'github.com'],
    updateHosts: const <String>['github.com'],
  ),
];

/// The ready screen asking about agent updates (GitHub #223), with the
/// default answer off.
final OnboardingView readyUpdates = _view(
  OnboardingStep.ready,
  _updateAgents,
  updates: const OnboardingUpdates(value: 'off'),
);

/// The ready screen under a company lock of `agents.auto_update`
/// (GitHub #223): no question, one line with the locked value, and the
/// hosts of the check and of an update, since the locked value installs.
final OnboardingView readyUpdatesLocked = _view(
  OnboardingStep.ready,
  _updateAgents,
  updates: const OnboardingUpdates(
    value: 'install',
    lockedBy: '/etc/humanitl/policy.toml',
  ),
);

/// Screen 4 while the background service checks the files of a finished
/// install (GitHub #247): the step comes as a key with values next to the
/// English line, and the row shows it in the interface language.
final OnboardingView installCheckingFiles = _install(<OnboardingAgent>[
  _ready('claude'),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.installing,
    progressLine: 'Checking the files of Codex',
    progressStep: const AgentRunStep(
      key: 'check_files',
      values: <String, String>{'agent': 'Codex'},
    ),
  ),
  agent('pi', selected: true),
]);

/// Screen 4 after a pasted code went to the sign-in (GitHub #264): the row
/// checks until the agent is signed in or its run ended.
final OnboardingView installChecking = _install(<OnboardingAgent>[
  agent(
    'claude',
    selected: true,
    progress: OnboardingAgentProgress.checking,
    installed: true,
  ),
  _ready('codex'),
  agent('pi', selected: true),
]);

/// Screen 4 with two sign-ins that ended without a sign-in (GitHub #264):
/// one after its code was handed over, with "Try again", one that had
/// ended when the code was to be sent, with "Sign in again".
final OnboardingView installSignInEnded = _install(<OnboardingAgent>[
  agent(
    'claude',
    selected: true,
    progress: OnboardingAgentProgress.signInEnded,
    signInEnd: OnboardingSignInEnd.withoutLogin,
    installed: true,
  ),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.signInEnded,
    signInEnd: OnboardingSignInEnd.beforeCode,
    installed: true,
  ),
  _ready('pi'),
]);

/// Screen 4 with an open sign-in whose agent did not take the code it was
/// sent, and whose last hand-over was refused (GitHub #264).
final OnboardingView installCodeNotTaken = _install(<OnboardingAgent>[
  agent(
    'claude',
    selected: true,
    progress: OnboardingAgentProgress.signingIn,
    signIn: const OnboardingSignIn(
      flow: AgentLoginFlow.pastedCode,
      address: 'https://sign-in.example.com/oauth/authorize',
    ),
    codeNotTaken: true,
    failure: const Diagnostic(
      code: 'TERM_001',
      severity: Severity.error,
      why: 'this session already has a terminal client that writes',
    ),
  ),
  _ready('codex'),
]);

/// Screen 4 with two open sign-ins whose agent rejected the code handed
/// over (GitHub #268): one called the code incomplete and still asks, with
/// the field for a correction; one did not accept it and takes no code of
/// its page any more, with "Sign in again" instead of the field.
final OnboardingView installCodeRejected = _install(<OnboardingAgent>[
  agent(
    'claude',
    selected: true,
    progress: OnboardingAgentProgress.signingIn,
    installed: true,
    signIn: const OnboardingSignIn(
      flow: AgentLoginFlow.pastedCode,
      address: 'https://sign-in.example.com/oauth/authorize',
    ),
    rejection: const AgentSignInRejection(
      reason: AgentRejectionReason.incomplete,
      next: AgentRejectionNext.pasteAgain,
      count: 1,
    ),
  ),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.signingIn,
    installed: true,
    signIn: const OnboardingSignIn(
      flow: AgentLoginFlow.pastedCode,
      address: 'https://sign-in.example.com/oauth/authorize',
    ),
    rejection: const AgentSignInRejection(
      reason: AgentRejectionReason.notAccepted,
      next: AgentRejectionNext.newSignIn,
      count: 2,
    ),
  ),
]);
