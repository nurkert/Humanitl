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
  bool interrupted = false,
  bool held = false,
  OnboardingSignInSpared? signInSpared,
  List<String> versionCheckHosts = const <String>[],
  List<String> updateHosts = const <String>[],
}) => OnboardingAgent(
  id: id,
  name: switch (id) {
    'claude' => 'Claude Code',
    'codex' => 'Codex',
    'opencode' => 'OpenCode',
    'antigravity' => 'Antigravity',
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
    'antigravity' => 'The coding agent by Google, for the terminal.',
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
  interrupted: interrupted,
  held: held,
  signInSpared: signInSpared,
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

/// Screen 4 after the background service lost its runs, on an app opened
/// again (GitHub #274): an install and a sign-in are interrupted, and the
/// rest waits for a click.
final OnboardingView installInterrupted = _install(<OnboardingAgent>[
  agent(
    'claude',
    selected: true,
    progress: OnboardingAgentProgress.signInEnded,
    signInEnd: OnboardingSignInEnd.interrupted,
  ),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.failed,
    interrupted: true,
  ),
  agent('pi', selected: true, held: true),
]);

/// Screen 4 of an app opened again beside a run: the next install waits for
/// a click.
final OnboardingView installHeld = _install(<OnboardingAgent>[
  _ready('claude'),
  agent('pi', selected: true, held: true),
]);

/// The finding of an install refused because the Node.js of this computer is
/// too old (GitHub #307), as the background service words it, with [fix].
Diagnostic nodeTooOld(FixAction fix) => Diagnostic(
  code: 'AGENT_024',
  severity: Severity.error,
  why:
      'pi 1.11.0 needs Node.js 22.19 or newer, and this computer has 20.19.2 '
      '(/usr/bin/node). pi cannot start like this, so nothing was installed. '
      'Next step: install Node.js 22.19 or newer for the whole computer, '
      'under /usr or /usr/local (the sandbox does not see one in your home '
      'folder, where nvm puts it), then install pi again.',
  fix: fix,
);

/// Where Node.js comes from, as the background service names it.
const FixAction nodePage = FixAction.openUrl(
  url: 'https://nodejs.org/en/download',
);

/// The command for an older release that runs with the Node.js that is there.
const FixAction olderPi = FixAction.copyCommand(
  command: 'humanitl agents install pi --version 1.9.0',
);

/// The finding when this computer has no Node.js at all.
const Diagnostic nodeMissing = Diagnostic(
  code: 'AGENT_006',
  severity: Severity.error,
  why:
      'pi 1.11.0 needs Node.js 22.19 or newer, and a session finds no Node.js '
      'on this computer (it looks in /usr/bin). pi cannot start like this, so '
      'nothing was installed.',
  fix: nodePage,
);

/// Screen 4 after an install that Node.js refused, for [finding].
OnboardingView installNode(Diagnostic finding) => _install(<OnboardingAgent>[
  _ready('claude'),
  agent(
    'pi',
    selected: true,
    progress: OnboardingAgentProgress.failed,
    failure: finding,
  ),
]);

/// Screen 5 after such an agent was skipped.
OnboardingView readyNode(Diagnostic finding, {bool installed = false}) =>
    _view(OnboardingStep.ready, <OnboardingAgent>[
      _ready('claude'),
      agent(
        'pi',
        progress: OnboardingAgentProgress.failed,
        failure: finding,
        installed: installed,
        selected: installed,
        skipped: !installed,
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

/// Screen 4 before anything is ready: "Continue" is on and not yet the next
/// thing to do.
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

/// Screen 5 without any agent chosen (GitHub #269).
final OnboardingView readyNoAgent = _view(
  OnboardingStep.ready,
  <OnboardingAgent>[agent('claude'), agent('codex'), agent('opencode')],
);

/// Screen 5 with an agent put off with "Sign in later" (GitHub #269).
final OnboardingView readyPutOff = _view(
  OnboardingStep.ready,
  <OnboardingAgent>[
    _ready('claude'),
    agent(
      'codex',
      selected: true,
      progress: OnboardingAgentProgress.signInLater,
    ),
  ],
);

/// Screen 5 after a cancel in a terminal (GitHub #325): the rest waits for a
/// click.
final OnboardingView readyHeld = _view(OnboardingStep.ready, <OnboardingAgent>[
  _ready('claude'),
  agent(
    'codex',
    selected: true,
    progress: OnboardingAgentProgress.failed,
    interrupted: true,
  ),
  agent('pi', selected: true, held: true),
]);

/// The ready screen with every reason why no sign-in was asked for (GitHub
/// #320, #325).
final OnboardingView readySignIns = _view(
  OnboardingStep.ready,
  <OnboardingAgent>[
    agent(
      'claude',
      selected: true,
      progress: OnboardingAgentProgress.ready,
      signInSpared: OnboardingSignInSpared.onThisComputer,
    ),
    agent(
      'codex',
      selected: true,
      progress: OnboardingAgentProgress.ready,
      signInSpared: OnboardingSignInSpared.modelServer,
    ),
    agent(
      'antigravity',
      selected: true,
      progress: OnboardingAgentProgress.ready,
      signInSpared: OnboardingSignInSpared.storedKey,
    ),
    agent(
      'pi',
      selected: true,
      progress: OnboardingAgentProgress.signsInAtStart,
    ),
  ],
);

/// Screen 4 while the background service does not answer (GitHub #274).
final OnboardingView installServiceWaiting = OnboardingView(
  step: OnboardingStep.install,
  isolation: isolationLinux,
  agents: installRunning.agents,
  waiting: true,
);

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
  'install_node': installNode(nodeTooOld(nodePage)),
  'install_sign_in_code': installSignInCode,
  'install_sign_in_device': installSignInDevice,
  'install_sign_in_key': installSignInKey,
  'install_ready': installAllReady,
  'ready': ready,
  'ready_updates': readyUpdatesPicture,
  'ready_updates_locked': readyUpdatesLockedPicture,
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
        'the settings ask for the isolation level "Own kernel", and the setup '
        'never lowers a setting; no isolation setting was changed, and the '
        'setup is not finished',
    fix: FixAction.copyCommand(
      command:
          'humanitl config set sandbox.min_isolation namespaces && '
          'humanitl config set sandbox.backend auto',
    ),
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

/// The two agents of the pictures of the question about updates: both set
/// up in isolation in this run, so that the question names the agents the
/// checklist above it shows.
final List<OnboardingAgent> _pictureAgents = <OnboardingAgent>[
  for (final (String id, String host) in <(String, String)>[
    ('claude', 'downloads.claude.ai'),
    ('codex', 'github.com'),
  ])
    agent(
      id,
      presence: OnboardingAgentPresence.installedInIsolation,
      selected: true,
      progress: OnboardingAgentProgress.ready,
      installed: true,
      versionCheckHosts: <String>[host],
      updateHosts: <String>[host],
    ),
];

/// [readyUpdates] as its picture shows it.
final OnboardingView readyUpdatesPicture = _view(
  OnboardingStep.ready,
  _pictureAgents,
  updates: readyUpdates.updates,
);

/// [readyUpdatesLocked] as its picture shows it.
final OnboardingView readyUpdatesLockedPicture = _view(
  OnboardingStep.ready,
  _pictureAgents,
  updates: readyUpdatesLocked.updates,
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
