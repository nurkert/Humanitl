// Goldens des Abschnitts „Agenten" (HUM-521): die Karte in ihren Zuständen
// (nicht installiert, installiert und angemeldet mit älteren Versionen im
// Depot, gesperrt mit Befund, ohne Rezept) und die Läufe (Anmeldung mit der
// URL eines Anmeldehosts, einer fremden und dem Callback-Feld,
// Konfigurationslauf mit hervorgehobenen Befehls-Schlüsseln), dazu die
// Verschlüsselung der Zugangsdateien an und ohne Schlüsselbund (HUM-523) und
// die eigenen Schlüssel zweier Agenten (GitHub #199) und die Prüfung der
// Installation neben der Version (GitHub #202), dazu die neuere Version des
// Anbieters und das automatische Update (GitHub #203). Je
// in den vier Varianten aus `support/golden_variants.dart`.
//
// Erneuern mit `make goldens-update`.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/features/settings/widgets/agents/agent_card.dart';
import 'package:humanitl/features/settings/widgets/agents/credential_encryption_card.dart';

import 'support/golden_variants.dart';

/// Claude Code, installiert, angemeldet, mit zwei älteren Versionen.
AgentDepot installed() => FakeAgents.fakeAgent(
  'claude',
  'Claude Code',
  depotSupported: true,
  source: AgentSource.depot,
  version: '2.1.0',
  versions: const <String>['2.1.0', '2.0.31', '2.0.14'],
  loggedIn: true,
  lastWriteback: '2026-11-19T10:02:41Z session 7f3a9c',
  sizeBytes: 187400000,
  loginDeclared: true,
);

/// Claude Code mit Rezept, nichts installiert.
AgentDepot notInstalled() =>
    FakeAgents.fakeAgent('claude', 'Claude Code', depotSupported: true);

/// Claude Code, durch eine Firmenvorgabe auf das Depot gesperrt, ohne
/// Anmeldung: der Befund des Daemons an der Karte.
AgentDepot locked() => FakeAgents.fakeAgent(
  'claude',
  'Claude Code',
  depotSupported: true,
  source: AgentSource.depot,
  lockedBy: '/etc/humanitl/policy.toml',
  version: '2.1.0',
  sizeBytes: 187400000,
  diagnostics: const <Diagnostic>[
    Diagnostic(
      code: 'AGENT_009',
      severity: Severity.warning,
      why:
          'the depot holds Claude Code and no login for it; the agent asks '
          'for one in the session',
      fix: FixAction.copyCommand(command: 'humanitl agents login claude'),
    ),
  ],
);

/// Codex, dessen Adapter noch kein Rezept mitbringt.
AgentDepot noRecipe() => FakeAgents.fakeAgent('codex', 'Codex');

/// Eine Anmeldung, die läuft: eine URL eines Anmeldehosts, eine fremde, und
/// das Feld für die Callback-URL.
AgentDepot loggingIn() => FakeAgents.fakeAgent(
  'claude',
  'Claude Code',
  depotSupported: true,
  source: AgentSource.depot,
  version: '2.1.0',
  sizeBytes: 187400000,
  loginDeclared: true,
  maintenance: const AgentMaintenance(
    sandboxId: 'maint-claude-login',
    task: AgentRunTask.login,
    state: AgentRunState.running,
    loginUrls: <AgentLoginUrl>[
      AgentLoginUrl(
        url: 'https://claude.ai/oauth/authorize?code=true&client_id=9d1c&state=4f2e',
        openable: true,
      ),
      AgentLoginUrl(url: 'https://example.net/help/login'),
    ],
    callbackPaste: true,
  ),
);

/// Ein Update, das läuft (GitHub #247): Der Dienst legt die geprüfte
/// Version ab, und die Karte nennt den Schritt in der Sprache der
/// Oberfläche.
AgentDepot updatingWithStep() => FakeAgents.fakeAgent(
  'claude',
  'Claude Code',
  depotSupported: true,
  source: AgentSource.depot,
  version: '2.1.0',
  loggedIn: true,
  sizeBytes: 187400000,
  maintenance: const AgentMaintenance(
    sandboxId: 'maint-claude-update',
    task: AgentRunTask.update,
    state: AgentRunState.running,
    progress: 'Storing Claude Code 2.2.0 in the isolated installation',
    step: AgentRunStep(
      key: 'store_version',
      values: <String, String>{'agent': 'Claude Code', 'version': '2.2.0'},
    ),
  ),
);

/// Ein Konfigurationslauf, der auf Übernehmen oder Verwerfen wartet.
AgentDepot configWaiting() => FakeAgents.fakeAgent(
  'claude',
  'Claude Code',
  depotSupported: true,
  source: AgentSource.depot,
  version: '2.1.0',
  loggedIn: true,
  sizeBytes: 187400000,
  maintenance: const AgentMaintenance(
    sandboxId: 'maint-claude-config',
    task: AgentRunTask.config,
    state: AgentRunState.confirm,
    configDir: '/home/a/.local/share/humanitl/agents/.maintenance/claude.config-pending',
    configProposal: 'p1',
    configChanges: <AgentConfigChange>[
      AgentConfigChange(
        path: 'settings.json',
        change: 'changed',
        keys: <String>[
          'hooks.PreToolUse[0]',
          'mcpServers.search.command',
          'theme',
          'model',
        ],
        commandKeys: <String>[
          'hooks.PreToolUse[0]',
          'mcpServers.search.command',
        ],
        keysOmitted: 3,
      ),
      AgentConfigChange(
        path: 'agents/reviewer.md',
        unchecked: 'unknown_format',
      ),
    ],
  ),
);

/// Die eigenen Schlüssel zweier Agenten (GitHub #199): Claude Code mit
/// eigenem Schlüssel, Codex mit dem gemeinsamen Rückfall. Ein Agent auf dem
/// Rechner ohne isolierte Installation, damit die Karte nur Quelle,
/// Rückschrift und Schlüssel zeigt.
List<AgentDepot> ownKeys() => <AgentDepot>[
  FakeAgents.fakeAgent(
    'claude',
    'Claude Code',
    capabilities: const AgentCapabilities(ownKey: true),
    keyOrigin: AgentKeyOrigin.own,
    keyRef: 'secret-service:humanitl/agent-claude',
  ),
  FakeAgents.fakeAgent(
    'codex',
    'Codex',
    capabilities: const AgentCapabilities(ownKey: true),
    keyOrigin: AgentKeyOrigin.shared,
    keyRef: 'secret-service:humanitl/llm',
  ),
];

/// [entries] als Karten untereinander, auf der Fläche einer Seite.
Widget cards(GoldenVariant variant, List<AgentDepot> entries) => goldenFrame(
  variant: variant,
  background: variant.tokens.colors.bg1,
  padding: const EdgeInsets.all(16),
  overrides: <Override>[
    daemonClientProvider.overrideWithValue(FakeDaemonClient.empty()),
  ],
  child: Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: <Widget>[
      for (int i = 0; i < entries.length; i++) ...<Widget>[
        if (i > 0) const SizedBox(height: 12),
        AgentCard(
          entry: entries[i],
          config: ConfigValues.empty,
          onOpenSession: () {},
        ),
      ],
    ],
  ),
);

/// Die Verschlüsselung der Zugangsdateien (HUM-523): eingeschaltet über
/// einer Karte, deren Anmeldung verschlüsselt liegt, und ausgeschaltet ohne
/// Schlüsselbund, mit dem Befund an der Karte.
Widget encryption(GoldenVariant variant) => goldenFrame(
  variant: variant,
  background: variant.tokens.colors.bg1,
  padding: const EdgeInsets.all(16),
  overrides: <Override>[
    daemonClientProvider.overrideWithValue(FakeDaemonClient.empty()),
  ],
  child: Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: <Widget>[
      const CredentialEncryptionCard(
        encryption: CredentialEncryption(
          enabled: true,
          configured: true,
          keyring: true,
        ),
      ),
      const SizedBox(height: 12),
      AgentCard(
        entry: AgentDepot(
          agent: 'claude',
          displayName: 'Claude Code',
          source: AgentSource.depot,
          origin: 'agents.<id>.source',
          depotSupported: true,
          version: '2.1.0',
          signature: 'verified',
          loggedIn: true,
          credentialsEncrypted: true,
          lastWriteback: '2026-11-19T10:02:41Z session 7f3a9c',
          sizeBytes: 187400000,
          actions: const AgentActions(
            update: true,
            login: true,
            config: true,
            configShow: true,
            remove: true,
            sourceHost: true,
            sourceDepot: true,
          ),
        ),
        config: ConfigValues.empty,
        onOpenSession: () {},
      ),
      const SizedBox(height: 12),
      const CredentialEncryptionCard(
        encryption: CredentialEncryption(
          diagnostics: <Diagnostic>[
            Diagnostic(
              code: 'AGENT_020',
              severity: Severity.error,
              why:
                  'the credential files of the depot cannot be encrypted or '
                  'opened: this system has no keyring the daemon can ask (on '
                  'Linux secret-tool of libsecret-tools), and the key lies only '
                  'there, never in a file next to the data; nothing was changed',
              fix: FixAction.copyCommand(
                command: 'sudo apt-get install libsecret-tools',
              ),
            ),
          ],
        ),
      ),
    ],
  ),
);

void main() {
  goldenVariants(
    'settings_agents_cards',
    constraints: const BoxConstraints.tightFor(width: 900, height: 1780),
    builder: (GoldenVariant variant) => cards(variant, <AgentDepot>[
      notInstalled(),
      installed(),
      locked(),
      noRecipe(),
    ]),
  );

  goldenVariants(
    'settings_agents_encryption',
    constraints: const BoxConstraints.tightFor(width: 900, height: 1020),
    builder: encryption,
  );

  goldenVariants(
    'settings_agents_own_keys',
    constraints: const BoxConstraints.tightFor(width: 900, height: 900),
    builder: (GoldenVariant variant) => cards(variant, ownKeys()),
  );

  // GitHub #202: the badge beside the version names the anchor of each
  // install, a checked digest calm, the vendor's install script in the
  // warning tone.
  goldenVariants(
    'settings_agents_install_anchors',
    constraints: const BoxConstraints.tightFor(width: 900, height: 900),
    builder: (GoldenVariant variant) => cards(variant, <AgentDepot>[
      FakeAgents.fakeAgent(
        'opencode',
        'OpenCode',
        depotSupported: true,
        source: AgentSource.depot,
        version: '1.19.6',
        sizeBytes: 96000000,
        installAnchor: AgentInstallAnchor.releaseDigest,
      ),
      FakeAgents.fakeAgent(
        'pi',
        'pi',
        depotSupported: true,
        source: AgentSource.depot,
        version: '1.3.0',
        sizeBytes: 41000000,
        installAnchor: AgentInstallAnchor.vendorScript,
      ),
    ]),
  );

  // GitHub #203, #125: whether a newer version exists, beside the button
  // that asks the vendors now; a check that found nothing says why.
  goldenVariants(
    'settings_agents_newer_version',
    constraints: const BoxConstraints.tightFor(width: 900, height: 1300),
    builder: (GoldenVariant variant) => cards(variant, <AgentDepot>[
      FakeAgents.fakeAgent(
        'claude',
        'Claude Code',
        depotSupported: true,
        source: AgentSource.depot,
        version: '2.1.0',
        loggedIn: true,
        sizeBytes: 187400000,
        installAnchor: AgentInstallAnchor.signature,
        versionCheck: const AgentVersionCheck(
          mode: 'notify',
          available: true,
          latest: '2.2.0',
          newer: true,
          checkedAt: '2026-12-13T08:00:00Z',
        ),
      ),
      FakeAgents.fakeAgent(
        'opencode',
        'OpenCode',
        depotSupported: true,
        source: AgentSource.depot,
        version: '1.19.6',
        sizeBytes: 96000000,
        installAnchor: AgentInstallAnchor.releaseDigest,
        versionCheck: const AgentVersionCheck(
          available: true,
          checkedAt: '2026-12-13T08:00:00Z',
          diagnostics: <Diagnostic>[
            Diagnostic(
              code: 'AGENT_022',
              severity: Severity.warning,
              why:
                  'https://api.github.com/repos/anomalyco/opencode/releases/'
                  'latest answered with status 503',
            ),
          ],
        ),
      ),
    ]),
  );

  // GitHub #203: after an automatic update, one quiet line; after a failed
  // one, a quiet notice with its cause and "Try again", the old version
  // still installed.
  goldenVariants(
    'settings_agents_auto_updated',
    constraints: const BoxConstraints.tightFor(width: 900, height: 1300),
    builder: (GoldenVariant variant) => cards(variant, <AgentDepot>[
      FakeAgents.fakeAgent(
        'claude',
        'Claude Code',
        depotSupported: true,
        source: AgentSource.depot,
        version: '2.2.0',
        versions: const <String>['2.2.0', '2.1.0'],
        loggedIn: true,
        sizeBytes: 187400000,
        installAnchor: AgentInstallAnchor.signature,
        versionCheck: const AgentVersionCheck(
          mode: 'install',
          available: true,
          latest: '2.2.0',
          checkedAt: '2026-12-13T08:00:00Z',
        ),
        autoUpdate: const AgentAutoUpdate(
          done: true,
          version: '2.2.0',
          previous: '2.1.0',
          at: '2026-12-13T08:01:12Z',
        ),
      ),
      FakeAgents.fakeAgent(
        'codex',
        'Codex',
        depotSupported: true,
        source: AgentSource.depot,
        version: '0.41.0',
        sizeBytes: 64000000,
        installAnchor: AgentInstallAnchor.checksums,
        versionCheck: const AgentVersionCheck(
          mode: 'install',
          available: true,
          latest: '0.42.0',
          newer: true,
          checkedAt: '2026-12-13T08:00:00Z',
        ),
        autoUpdate: const AgentAutoUpdate(
          done: false,
          version: '0.42.0',
          previous: '0.41.0',
          at: '2026-12-13T08:01:40Z',
          diagnostics: <Diagnostic>[
            Diagnostic(
              code: 'AGENT_011',
              severity: Severity.warning,
              why:
                  'the maintenance run ended with exit status 22: curl: (22) '
                  'The requested URL returned error: 503',
            ),
          ],
        ),
      ),
    ]),
  );

  goldenVariants(
    'settings_agents_runs',
    constraints: const BoxConstraints.tightFor(width: 900, height: 1660),
    builder: (GoldenVariant variant) =>
        cards(variant, <AgentDepot>[loggingIn(), configWaiting()]),
  );

  // GitHub #247: the step of a running update in the interface language
  // under the state line of the run.
  goldenVariants(
    'settings_agents_run_step',
    constraints: const BoxConstraints.tightFor(width: 900, height: 560),
    builder: (GoldenVariant variant) =>
        cards(variant, <AgentDepot>[updatingWithStep()]),
  );
}
