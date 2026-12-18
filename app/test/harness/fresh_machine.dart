// Ein neuer Rechner, wie ihn 0.7.2 in einem leeren Profil sah (#189): kein
// Agent installiert, weder auf dem Rechner noch isoliert. Der Vorschlag des
// Hintergrunddienstes nennt `AGENT_001` für jeden Agenten und für die Quelle
// Rechner, `AGENT_008` für die isolierte Installation von OpenCode. Geteilt
// von den Widget-Tests und den Goldens dieses Zustands.

import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';

/// Die Ordner des neuen Rechners.
const String freshPath = '/home/dev/shop';

Diagnostic _missing(String program) => Diagnostic(
  code: 'AGENT_001',
  severity: Severity.blocking,
  why:
      '$program is not on this computer: neither in the PATH of the '
      'background service nor in the program folders of the user',
);

/// `AGENT_008` für OpenCode, mit dem Weg, den der Dienst vorschlägt.
const Diagnostic freshAgent008 = Diagnostic(
  code: 'AGENT_008',
  severity: Severity.blocking,
  why:
      'the source of opencode is the copy installed in isolation, and the '
      'isolated installation does not exist '
      '(/home/dev/.local/share/humanitl/agents/opencode); nothing on this '
      'computer is started instead',
  fix: FixAction.copyCommand(command: 'humanitl agents install opencode'),
);

ProposalOption _option(
  String value,
  String label, {
  List<Diagnostic> reasons = const <Diagnostic>[],
}) => ProposalOption(
  value: value,
  label: label,
  available: reasons.isEmpty,
  reasons: reasons,
);

ProposalField _field(String id, String value, List<ProposalOption> options) =>
    ProposalField(id: id, value: value, options: options);

/// Der Vorschlag für [freshPath] auf dem neuen Rechner, mit der Quelle
/// [source] von OpenCode: vom Rechner sagt der Dienst `AGENT_001`, aus der
/// isolierten Installation `AGENT_008`. Mit [claudeFound] liegt Claude Code
/// auf dem Rechner; gewählt bleibt OpenCode.
StartProposal freshProposal({
  String source = AgentSource.host,
  bool claudeFound = false,
}) => StartProposal(
  path: freshPath,
  displayName: 'shop',
  defaultsLine: source == AgentSource.depot
      ? 'Defaults: OpenCode installed in isolation · Working copy · '
            'Namespaces (shared kernel) · ask in the app · no saved model '
            'server · profile default'
      : 'Defaults: OpenCode on this computer · Working copy · Namespaces '
            '(shared kernel) · ask in the app · no saved model server · '
            'profile default',
  diagnostics: <Diagnostic>[
    if (source == AgentSource.depot) freshAgent008 else _missing('opencode'),
  ],
  fields: <ProposalField>[
    _field('agent', 'opencode', <ProposalOption>[
      _option(
        'opencode',
        'OpenCode',
        reasons: <Diagnostic>[
          if (source == AgentSource.depot)
            freshAgent008
          else
            _missing('opencode'),
        ],
      ),
      _option('pi', 'pi', reasons: <Diagnostic>[_missing('pi')]),
      _option(
        'claude',
        'Claude Code',
        reasons: <Diagnostic>[if (!claudeFound) _missing('claude')],
      ),
      _option('codex', 'Codex', reasons: <Diagnostic>[_missing('codex')]),
    ]),
    _field('agent_source', source, <ProposalOption>[
      _option(
        'host',
        'on this computer',
        reasons: <Diagnostic>[_missing('opencode')],
      ),
      _option(
        'depot',
        'installed in isolation',
        reasons: const <Diagnostic>[freshAgent008],
      ),
    ]),
    _field('folder_mode', 'disposable', <ProposalOption>[
      _option('disposable', 'Working copy'),
      _option('rw', 'Direct into the project folder'),
      _option('ro', 'Read only'),
    ]),
    // Je Stufe eine Option mit ihrem Namen als Wert (GitHub #156); die
    // Kernel-Richtlinie gibt es unter Linux nicht.
    _field('isolation', 'namespaces', <ProposalOption>[
      _option(
        'policy',
        'Kernel policy',
        reasons: const <Diagnostic>[
          Diagnostic(
            code: 'SANDBOX_034',
            severity: Severity.blocking,
            why:
                'the isolation level "Kernel policy" exists only on macOS '
                '(Seatbelt)',
          ),
        ],
      ),
      _option('namespaces', 'Namespaces (shared kernel)'),
      _option('kernel', 'Own kernel'),
    ]),
    _field('ask_mode', 'ui', <ProposalOption>[
      _option('ui', 'ask in the app'),
      _option('terminal', 'ask in the terminal'),
    ]),
    _field('llm_server', '', const <ProposalOption>[]),
    _field('profile', 'default', <ProposalOption>[
      _option('default', 'default'),
    ]),
  ],
);

/// OpenCode, wie der Dienst es auf dem neuen Rechner meldet: Quelle
/// [source], nichts installiert; mit [run] ein Lauf der Wartung.
AgentDepot freshOpencode({
  String source = AgentSource.host,
  AgentMaintenance? run,
}) => FakeAgents.fakeAgent(
  'opencode',
  'OpenCode',
  depotSupported: true,
  source: source,
  loginDeclared: true,
  diagnostics: source == AgentSource.depot
      ? const <Diagnostic>[freshAgent008]
      : const <Diagnostic>[],
  maintenance: run,
);

/// Der gescheiterte Lauf einer Installation, mit dem Grund des Dienstes.
const AgentMaintenance freshFailedInstall = AgentMaintenance(
  sandboxId: 'maint-opencode-install',
  task: AgentRunTask.install,
  state: AgentRunState.failed,
  diagnostics: <Diagnostic>[
    Diagnostic(
      code: 'AGENT_011',
      severity: Severity.error,
      why:
          'the install of opencode failed at the step run: the installer '
          'exited with status 1; last output: curl: (6) Could not resolve '
          'host: opencode.ai',
      fix: FixAction.copyCommand(command: 'humanitl agents install opencode'),
    ),
  ],
);
