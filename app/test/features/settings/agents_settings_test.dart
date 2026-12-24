// Der Abschnitt „Agenten" der Einstellungen (HUM-521): eine Karte je Agent
// mit Quelle, Version, Anmeldung, Größe und den Knöpfen. Die App entscheidet
// nichts selbst: Ob ein Knopf offen ist, sagt `AgentDepot.actions`, die
// Sperre `locked_by`, welche URL sich öffnen lässt `openable`, ob das
// Callback-Feld erscheint `callback_paste`. Jeder Test prüft, was die App an
// den Daemon schickt und dass sie zeigt, was er antwortet (ADR-018).

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/core/ipc/agents_provider.dart';
import 'package:humanitl/core/ui/agents/login_url_opener.dart';
import 'package:humanitl/features/settings/settings_sheet.dart';

import '../../goldens/support/golden_variants.dart';
import '../../harness/settings_harness.dart';

/// Linux und macOS: Der Abschnitt hat keinen eigenen Weg je Plattform, und
/// das soll so bleiben (`flutter test` läuft sonst als Android).
final TargetPlatformVariant _desktops = TargetPlatformVariant(<TargetPlatform>{
  TargetPlatform.linux,
  TargetPlatform.macOS,
});

const String _policy = '/etc/humanitl/policy.toml';

/// Was der Test an Nebenwirkungen der Karte sieht.
class _Host {
  final List<String> opened = <String>[];
  int sessionsOpened = 0;
}

/// Das Overlay über [client], auf der Seite Agenten.
Future<_Host> _open(WidgetTester tester, FakeDaemonClient client) async {
  final _Host host = _Host();
  tester.view
    ..physicalSize = const Size(1280, 1000)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    goldenFrame(
      variant: GoldenVariant.darkEn,
      background: GoldenVariant.darkEn.tokens.colors.bg0,
      overrides: <Override>[
        daemonClientProvider.overrideWithValue(client),
        loginUrlOpenerProvider.overrideWithValue((String url) async {
          host.opened.add(url);
          return true;
        }),
      ],
      child: SettingsSheet(
        onClose: () {},
        onOpenSession: () => host.sessionsOpened++,
      ),
    ),
  );
  await tester.pump();
  await tester.pump();
  await tester.pumpAndSettle();
  await showSettingsCategory(tester, SettingsCategory.agents);
  return host;
}

Future<void> _tap(WidgetTester tester, String key) async {
  final Finder target = find.byKey(ValueKey<String>(key));
  await tester.ensureVisible(target);
  await tester.pumpAndSettle();
  await tester.tap(target);
  await tester.pumpAndSettle();
}

String _text(WidgetTester tester, String key) =>
    tester.widget<Text>(find.byKey(ValueKey<String>(key))).data ?? '';

/// Ob der Knopf [key] gedrückt werden kann.
bool _enabled(WidgetTester tester, String key) {
  final Finder button = find.byKey(ValueKey<String>(key));
  expect(button, findsOneWidget, reason: key);
  return tester.widget<HButton>(button).onPressed != null;
}

/// Ein Fake mit einem Claude Code in [entry] und Codex ohne Rezept.
FakeDaemonClient _with(AgentDepot entry) {
  final FakeDaemonClient client = FakeDaemonClient.empty();
  client
    ..agentsWithLogin = <String>{'claude'}
    ..agentsStatus = AgentsStatus(
      agents: <AgentDepot>[entry, FakeAgents.fakeAgent('codex', 'Codex')],
    );
  return client;
}

AgentDepot _installed({
  bool loggedIn = false,
  bool usesModelServer = false,
  bool usesStoredKey = false,
  String lockedBy = '',
  List<String> versions = const <String>['2.1.0', '2.0.31', '2.0.14'],
  List<Diagnostic> diagnostics = const <Diagnostic>[],
  AgentMaintenance? maintenance,
}) => FakeAgents.fakeAgent(
  'claude',
  'Claude Code',
  depotSupported: true,
  source: AgentSource.depot,
  lockedBy: lockedBy,
  version: '2.1.0',
  versions: versions,
  loggedIn: loggedIn,
  usesModelServer: usesModelServer,
  usesStoredKey: usesStoredKey,
  lastWriteback: loggedIn ? '2026-11-19T10:02:41Z session 7f3a9c' : '',
  sizeBytes: 187400000,
  loginDeclared: true,
  diagnostics: diagnostics,
  maintenance: maintenance,
);

void main() {
  group('the card follows the state of the daemon', () {
    testWidgets('not installed: Install is the one open step', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = _with(
        FakeAgents.fakeAgent('claude', 'Claude Code', depotSupported: true),
      );
      await _open(tester, client);
      expect(_text(tester, 'agent-version-claude'), 'Not installed');
      expect(_text(tester, 'agent-login-claude'), 'Not logged in');
      expect(_enabled(tester, 'agent-install-claude'), isTrue);
      for (final String closed in <String>[
        'agent-update-claude',
        'agent-log-in-claude',
        'agent-configure-claude',
        'agent-show-config-claude',
        'agent-remove-claude',
      ]) {
        expect(_enabled(tester, closed), isFalse, reason: closed);
      }
      // Codex bringt kein Rezept: keine Knöpfe, nur der Satz dazu.
      expect(
        find.byKey(const ValueKey<String>('agent-install-codex')),
        findsNothing,
      );
      expect(
        _text(tester, 'agent-meaning-codex'),
        'No recipe to install this agent in isolation yet, so its program comes from this computer.',
      );
    }, variant: _desktops);

    testWidgets('installed: version, signature and size, Update and Remove '
        'open, Install closed', (WidgetTester tester) async {
      await _open(tester, _with(_installed()));
      expect(_text(tester, 'agent-version-claude'), '2.1.0');
      expect(find.text('Signature verified'), findsOneWidget);
      expect(_text(tester, 'agent-size-claude'), '187 MB');
      expect(_enabled(tester, 'agent-install-claude'), isFalse);
      expect(_enabled(tester, 'agent-update-claude'), isTrue);
      expect(_enabled(tester, 'agent-configure-claude'), isTrue);
      expect(_enabled(tester, 'agent-remove-claude'), isTrue);
    }, variant: _desktops);

    // GitHub #320. Mutation proof: with `!entry.loggedIn` in `loginNext` the
    // sign-in is the primary step again and this fails.
    testWidgets('on the model server: no login is missing, and signing in '
        'stays on offer', (WidgetTester tester) async {
      HButtonVariant loginVariant() => tester
          .widget<HButton>(
            find.byKey(const ValueKey<String>('agent-log-in-claude')),
          )
          .variant;
      await _open(tester, _with(_installed()));
      expect(loginVariant(), HButtonVariant.primary);
      await _open(tester, _with(_installed(usesModelServer: true)));
      expect(
        _text(tester, 'agent-login-claude'),
        'Not needed: uses the model server',
      );
      expect(_enabled(tester, 'agent-log-in-claude'), isTrue);
      expect(loginVariant(), HButtonVariant.secondary);
      await _open(tester, _with(_installed(usesStoredKey: true)));
      expect(
        _text(tester, 'agent-login-claude'),
        'Not needed: uses a stored access key',
      );
      expect(loginVariant(), HButtonVariant.secondary);
    }, variant: _desktops);

    testWidgets('logged in: the state and the last write-back', (
      WidgetTester tester,
    ) async {
      await _open(tester, _with(_installed(loggedIn: true)));
      expect(_text(tester, 'agent-login-claude'), 'Logged in');
      // Lesbar in Ortszeit, mit der Sitzung; nie der Rohtext RFC 3339.
      final String last = _text(tester, 'agent-writeback-last-claude');
      expect(last, startsWith('Last write-back '));
      expect(last, contains('2026'));
      expect(last, endsWith('session 7f3a9c'));
      expect(last, isNot(contains('T10:02:41Z')));
    }, variant: _desktops);

    testWidgets('locked: the switch has no effect and the policy is named', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = _with(_installed(lockedBy: _policy));
      await _open(tester, client);
      expect(
        _text(tester, 'agent-lock-claude'),
        'Locked by your company ($_policy)',
      );
      await tapSegment(
        tester,
        const ValueKey<String>('agent-source-claude'),
        'On this computer',
      );
      expect(
        client.agentsCalls.where(
          (AgentsOp op) => op.kind == AgentsOpKind.setSource,
        ),
        isEmpty,
        reason: 'a locked source sends nothing',
      );
      expect(client.agentsStatus.of('claude')!.source, AgentSource.depot);
      expect(
        find.byKey(const ValueKey<String>('agent-refusal-claude')),
        findsNothing,
      );
    }, variant: _desktops);

    testWidgets('error: the findings stand at the card with why and fix', (
      WidgetTester tester,
    ) async {
      await _open(
        tester,
        _with(
          _installed(
            diagnostics: const <Diagnostic>[
              Diagnostic(
                code: 'AGENT_013',
                severity: Severity.error,
                why: 'the depot of Claude Code is unusable: current is no link',
                fix: FixAction.copyCommand(
                  command: 'humanitl agents remove claude',
                ),
              ),
            ],
          ),
        ),
      );
      expect(
        find.text('the depot of Claude Code is unusable: current is no link'),
        findsOneWidget,
      );
      expect(find.text('humanitl agents remove claude'), findsOneWidget);
    }, variant: _desktops);

    testWidgets('the section says when the daemon does not answer', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = _with(_installed())
        ..agentsRefusals[AgentsOpKind.status] = const Diagnostic(
          code: 'IPC_006',
          severity: Severity.error,
          why: 'this daemon runs no sandboxes',
        );
      await _open(tester, client);
      expect(find.byKey(const Key('settings-agents-failed')), findsOneWidget);
      expect(find.text('this daemon runs no sandboxes'), findsOneWidget);
      await _tap(tester, 'settings-agents-retry');
      expect(find.byKey(const Key('agent-card-claude')), findsOneWidget);
    }, variant: _desktops);
  });

  testWidgets('switching the source calls the RPC and shows the new state', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _with(
      FakeAgents.fakeAgent('claude', 'Claude Code', depotSupported: true),
    );
    await _open(tester, client);
    await tapSegment(
      tester,
      const ValueKey<String>('agent-source-claude'),
      'Installed in isolation',
    );
    expect(
      client.agentsCalls.last,
      const AgentsOp.setSource('claude', AgentSource.depot),
    );
    expect(
      _text(tester, 'agent-meaning-claude'),
      'Sessions start the copy installed in isolation, never one on this computer.',
    );
  }, variant: _desktops);

  testWidgets('the write-back switch writes the key and shows the new state', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _with(_installed(loggedIn: true));
    await _open(tester, client);
    await tapSegment(
      tester,
      const ValueKey<String>('agent-writeback-claude'),
      'Off',
    );
    expect(client.configWrites.last, (
      'agents.claude.credential_writeback',
      'false',
    ));
    expect(client.configValues.at('agents.claude.credential_writeback'), false);
    // Der neue Stand kommt aus `GetConfig`: „Aus" ist gewählt.
    await tapSegment(
      tester,
      const ValueKey<String>('agent-writeback-claude'),
      'Off',
    );
    expect(
      client.configWrites.where(
        ((String, String) write) =>
            write.$1 == 'agents.claude.credential_writeback',
      ),
      hasLength(1),
      reason: 'Off is shown as chosen, so a second tap sends nothing',
    );
    await tapSegment(
      tester,
      const ValueKey<String>('agent-writeback-claude'),
      'On',
    );
    expect(client.configWrites.last, (
      'agents.claude.credential_writeback',
      'true',
    ));
  }, variant: _desktops);

  testWidgets('Install sends the version typed, and the run opens its '
      'terminal like any session', (WidgetTester tester) async {
    final FakeDaemonClient client = _with(
      FakeAgents.fakeAgent('claude', 'Claude Code', depotSupported: true),
    );
    final _Host host = await _open(tester, client);
    await _tap(tester, 'agent-install-claude');
    await tapSegment(
      tester,
      const ValueKey<String>('agent-version-mode-claude'),
      'Specific version',
    );
    await tester.enterText(
      find.byKey(const ValueKey<String>('agent-version-input-claude')),
      '2.0.31',
    );
    await tester.pumpAndSettle();
    await _tap(tester, 'agent-version-start-claude');
    expect(
      client.agentsCalls.last,
      const AgentsOp.install('claude', version: '2.0.31'),
    );
    expect(host.sessionsOpened, 1);
    expect(_text(tester, 'agent-run-state-claude'), 'Installing in a sandbox');
    // Während des Laufs ist kein weiterer Lauf offen; das sagt der Daemon.
    expect(_enabled(tester, 'agent-install-claude'), isFalse);
    client.finishAgentRun('claude', version: '2.0.31');
    await tester.pump(agentsPollInterval);
    await tester.pumpAndSettle();
    expect(_text(tester, 'agent-version-claude'), '2.0.31');
  }, variant: _desktops);

  testWidgets('Latest sends no version', (WidgetTester tester) async {
    final FakeDaemonClient client = _with(_installed());
    await _open(tester, client);
    await _tap(tester, 'agent-update-claude');
    await _tap(tester, 'agent-version-start-claude');
    expect(client.agentsCalls.last, const AgentsOp.update('claude'));
  }, variant: _desktops);

  testWidgets('back to an older version from the list of the depot', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _with(_installed());
    final _Host host = await _open(tester, client);
    await _tap(tester, 'agent-update-claude');
    // Die installierte Version steht nicht in der Liste für ein Zurück.
    expect(
      find.byKey(const ValueKey<String>('agent-version-held-claude-2.1.0')),
      findsNothing,
    );
    await _tap(tester, 'agent-version-held-claude-2.0.14');
    expect(find.text('Switch to 2.0.14'), findsOneWidget);
    await _tap(tester, 'agent-version-start-claude');
    expect(
      client.agentsCalls.last,
      const AgentsOp.update('claude', version: '2.0.14'),
    );
    // Ein Umschalten ohne Lauf hat kein Terminal.
    expect(host.sessionsOpened, 0);
    expect(_text(tester, 'agent-version-claude'), '2.0.14');
  }, variant: _desktops);

  testWidgets('the configuration view shows the files of the depot', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _with(_installed())
      ..agentsConfigFiles = const <AgentConfigChange>[
        AgentConfigChange(
          path: 'settings.json',
          keys: <String>['hooks', 'theme'],
          commandKeys: <String>['hooks'],
        ),
        AgentConfigChange(path: 'CLAUDE.md', unchecked: 'unknown_format'),
        AgentConfigChange(path: 'cut.toml', unchecked: 'not_parsed'),
        AgentConfigChange(path: 'large.json', unchecked: 'not_read'),
        AgentConfigChange(path: 'other', unchecked: 'later'),
      ];
    await _open(tester, client);
    await _tap(tester, 'agent-show-config-claude');
    expect(client.agentsCalls.last, const AgentsOp.configShow('claude'));
    expect(find.text('settings.json'), findsOneWidget);
    expect(find.text('CLAUDE.md'), findsOneWidget);
    for (final (String path, String reason) in <(String, String)>[
      ('CLAUDE.md', ': it is neither JSON nor TOML.'),
      ('cut.toml', ': it cannot be parsed.'),
      ('large.json', ': it is too large or cannot be read.'),
      ('other', '.'),
    ]) {
      expect(
        find.descendant(
          of: find.byKey(
            ValueKey<String>('agent-config-unchecked-claude-$path'),
          ),
          matching: find.text('Not checked for keys that run commands$reason'),
        ),
        findsOneWidget,
      );
    }
    expect(
      find.byKey(
        const ValueKey<String>('agent-config-unchecked-claude-settings.json'),
      ),
      findsNothing,
    );
    expect(
      find.byKey(const ValueKey<String>('agent-command-key-claude-0-hooks')),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey<String>('agent-key-claude-1-theme')),
      findsOneWidget,
    );
    // Nur lesend: kein Übernehmen, kein Verwerfen.
    expect(
      find.byKey(const ValueKey<String>('agent-config-accept-claude')),
      findsNothing,
    );
    await _tap(tester, 'agent-show-config-claude');
    expect(find.text('settings.json'), findsNothing);
  }, variant: _desktops);

  testWidgets('after a configuration run: the changes with highlighted '
      'command keys, then Accept', (WidgetTester tester) async {
    final FakeDaemonClient client = _with(_installed(loggedIn: true))
      ..agentsConfigChanges = const <AgentConfigChange>[
        AgentConfigChange(
          path: 'settings.json',
          change: 'changed',
          keys: <String>['hooks', 'theme'],
          commandKeys: <String>['hooks'],
          keysOmitted: 2,
        ),
      ];
    final _Host host = await _open(tester, client);
    await _tap(tester, 'agent-configure-claude');
    expect(client.agentsCalls.last, const AgentsOp.config('claude'));
    expect(host.sessionsOpened, 1);
    client.finishAgentRun('claude');
    await tester.pump(agentsPollInterval);
    await tester.pumpAndSettle();
    expect(
      find.byKey(const ValueKey<String>('agent-command-key-claude-0-hooks')),
      findsOneWidget,
    );
    expect(
      find.text('2 more keys; none of them was recognised as running commands'),
      findsOneWidget,
    );
    await _tap(tester, 'agent-config-accept-claude');
    expect(
      client.agentsCalls.last,
      const AgentsOp.configAccept('claude', 'fake-proposal'),
    );
    expect(find.text('Configuration taken over.'), findsOneWidget);
  }, variant: _desktops);

  // Mutation proof: without the count in the condition of the button Accept
  // stays enabled and this fails.
  testWidgets('a list that lacks files with commands cannot be accepted', (
    WidgetTester tester,
  ) async {
    await _open(
      tester,
      _with(
        _installed(
          maintenance: const AgentMaintenance(
            task: AgentRunTask.config,
            state: AgentRunState.confirm,
            configProposal: 'p',
            configChanges: <AgentConfigChange>[
              AgentConfigChange(path: 'a.json'),
            ],
            configChangesOmitted: AgentConfigOmitted(
              files: 5,
              commandFiles: 2,
              commandKeys: 7,
              unchecked: 1,
            ),
          ),
        ),
      ),
    );
    expect(
      find.text('2 of them hold 7 keys that run commands.'),
      findsOneWidget,
    );
    expect(find.text('1 of them was not checked.'), findsOneWidget);
    expect(
      find.byKey(const ValueKey<String>('agent-config-not-acceptable-claude')),
      findsOneWidget,
    );
    expect(_enabled(tester, 'agent-config-accept-claude'), isFalse);
    expect(_enabled(tester, 'agent-config-discard-claude'), isTrue);
  }, variant: _desktops);

  // Mutation proof: without the files' own count in `configAcceptable` Accept
  // stays enabled and this fails.
  testWidgets('a file that lacks keys with commands cannot be accepted', (
    WidgetTester tester,
  ) async {
    await _open(
      tester,
      _with(
        _installed(
          maintenance: const AgentMaintenance(
            task: AgentRunTask.config,
            state: AgentRunState.confirm,
            configProposal: 'p',
            configChanges: <AgentConfigChange>[
              AgentConfigChange(path: 'a.json', commandKeysOmitted: 3),
            ],
          ),
        ),
      ),
    );
    expect(
      find.text('3 more keys that run commands are not shown.'),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey<String>('agent-config-not-acceptable-claude')),
      findsOneWidget,
    );
    expect(_enabled(tester, 'agent-config-accept-claude'), isFalse);
    expect(_enabled(tester, 'agent-config-discard-claude'), isTrue);
  }, variant: _desktops);

  // Mutation proof: without the identifier in `configAcceptable` Accept stays
  // enabled and this fails.
  testWidgets('changes of a daemon of an earlier version cannot be accepted', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _with(
      _installed(
        maintenance: const AgentMaintenance(
          task: AgentRunTask.config,
          state: AgentRunState.confirm,
          configChanges: <AgentConfigChange>[
            AgentConfigChange(path: 'config.toml', change: 'changed'),
          ],
        ),
      ),
    );
    await _open(tester, client);
    expect(
      find.byKey(const ValueKey<String>('agent-config-earlier-claude')),
      findsOneWidget,
    );
    expect(
      _text(tester, 'agent-config-not-acceptable-claude'),
      contains('humanitl daemon restart'),
    );
    expect(find.text('The content changed, no key differs.'), findsNothing);
    expect(_enabled(tester, 'agent-config-accept-claude'), isFalse);
    await _tap(tester, 'agent-config-discard-claude');
    expect(client.agentsCalls.last, const AgentsOp.configDiscard('claude'));
  }, variant: _desktops);

  testWidgets('the stored configuration of a daemon of an earlier version '
      'says that it names no unchecked file', (WidgetTester tester) async {
    for (final (int minor, Matcher warned) in <(int, Matcher)>[
      (79, findsOneWidget),
      (80, findsNothing),
    ]) {
      final FakeDaemonClient client =
          FakeDaemonClient(
              script: const <ScriptedEvent>[],
              info: FakeDaemonClient.defaultInfo.copyWith(
                protoMinor: minor,
                capabilities: const <String>[],
              ),
            )
            ..agentsStatus = AgentsStatus(agents: <AgentDepot>[_installed()])
            ..agentsConfigFiles = const <AgentConfigChange>[
              AgentConfigChange(path: 'config.toml'),
            ];
      await _open(tester, client);
      await _tap(tester, 'agent-show-config-claude');
      expect(
        find.byKey(const ValueKey<String>('agent-config-view-claude')),
        findsOneWidget,
      );
      expect(
        find.byKey(const ValueKey<String>('agent-config-earlier-claude')),
        warned,
      );
      expect(
        find.text(
          'Restart the background service to see that: humanitl daemon restart',
        ),
        warned,
      );
      await tester.pumpWidget(const SizedBox());
    }
  }, variant: _desktops);

  testWidgets('a consent to changes another run replaced takes nothing over '
      'and shows the new ones', (WidgetTester tester) async {
    AgentsStatus waiting(String proposal, String key) => AgentsStatus(
      agents: <AgentDepot>[
        _installed(
          maintenance: AgentMaintenance(
            task: AgentRunTask.config,
            state: AgentRunState.confirm,
            configProposal: proposal,
            configDir: '/made/up/claude.config-pending',
            configChangesOmitted: const AgentConfigOmitted(files: 2),
            configChanges: <AgentConfigChange>[
              AgentConfigChange(
                path: 'settings.json',
                change: 'changed',
                keys: <String>[key],
                commandKeys: <String>[key],
              ),
              const AgentConfigChange(path: 'theme.json', change: 'changed'),
            ],
          ),
        ),
      ],
    );
    final FakeDaemonClient client = _with(_installed())
      ..agentsStatus = waiting('first', 'env.A');
    await _open(tester, client);
    expect(find.text('env.A'), findsOneWidget);
    expect(
      find.text('The changed files wait in /made/up/claude.config-pending'),
      findsOneWidget,
    );
    expect(
      find.text('Too many changes to show all: 2 more files.'),
      findsOneWidget,
    );
    expect(find.text('The content changed, no key differs.'), findsOneWidget);
    client.agentsStatus = waiting('second', 'hooks.Stop');
    await _tap(tester, 'agent-config-accept-claude');
    expect(
      client.agentsCalls,
      contains(const AgentsOp.configAccept('claude', 'first')),
    );
    expect(find.text('hooks.Stop'), findsOneWidget);
    expect(find.text('env.A'), findsNothing);
    expect(
      find.byKey(const ValueKey<String>('agent-refusal-claude')),
      findsOneWidget,
    );
    await _tap(tester, 'agent-config-accept-claude');
    expect(
      client.agentsCalls.last,
      const AgentsOp.configAccept('claude', 'second'),
    );
    expect(find.text('Configuration taken over.'), findsOneWidget);
  }, variant: _desktops);

  testWidgets('two keys and two files that read the same stand side by side', (
    WidgetTester tester,
  ) async {
    const AgentConfigChange same = AgentConfigChange(
      path: 'settings.json',
      change: 'changed',
      keys: <String>['a.b', 'a.b'],
    );
    final FakeDaemonClient client = _with(
      _installed(
        maintenance: const AgentMaintenance(
          task: AgentRunTask.config,
          state: AgentRunState.confirm,
          configChanges: <AgentConfigChange>[same, same],
        ),
      ),
    );
    await _open(tester, client);
    expect(tester.takeException(), isNull);
    expect(find.text('a.b'), findsNWidgets(4));
  }, variant: _desktops);

  testWidgets('Discard drops the waiting configuration', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _with(
      _installed(
        maintenance: const AgentMaintenance(
          sandboxId: 'maint-claude-config',
          task: AgentRunTask.config,
          state: AgentRunState.confirm,
          configChanges: <AgentConfigChange>[
            AgentConfigChange(path: 'settings.json', change: 'changed'),
          ],
        ),
      ),
    );
    await _open(tester, client);
    await _tap(tester, 'agent-config-discard-claude');
    expect(client.agentsCalls.last, const AgentsOp.configDiscard('claude'));
    expect(
      find.text('Changes discarded; the configuration stays as it was.'),
      findsOneWidget,
    );
    expect(find.text('Configuration taken over.'), findsNothing);
  }, variant: _desktops);

  // GitHub #236: a cancelled sign-in is no sign-in.
  testWidgets('a cancelled sign-in says that nothing was taken over', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _with(
      _installed(
        maintenance: const AgentMaintenance(
          sandboxId: 'maint-claude-login',
          task: AgentRunTask.login,
          state: AgentRunState.cancelled,
        ),
      ),
    );
    await _open(tester, client);
    expect(find.text('Cancelled; nothing was taken over.'), findsOneWidget);
    expect(
      find.text('Login stored in the isolated installation.'),
      findsNothing,
    );
  }, variant: _desktops);

  testWidgets('a login offers Open in browser only for a login host; a URL '
      'of another host opens nothing', (WidgetTester tester) async {
    final FakeDaemonClient client = _with(_installed())
      ..agentsLoginUrls = const <AgentLoginUrl>[
        AgentLoginUrl(
          url: 'https://claude.ai/oauth/authorize?state=1',
          openable: true,
        ),
        AgentLoginUrl(url: 'https://evil.example/login'),
      ];
    final _Host host = await _open(tester, client);
    await _tap(tester, 'agent-log-in-claude');
    expect(client.agentsCalls.last, const AgentsOp.login('claude'));
    // Eine Anmeldung bleibt hier: URL und Callback-Feld stehen an der Karte.
    expect(host.sessionsOpened, 0);
    expect(
      find.byKey(const ValueKey<String>('agent-url-open-claude-1')),
      findsNothing,
    );
    expect(
      find.byKey(const ValueKey<String>('agent-url-shown-claude-1')),
      findsOneWidget,
    );
    await _tap(tester, 'agent-url-text-claude-1');
    expect(
      host.opened,
      isEmpty,
      reason: 'a foreign URL is shown, never opened',
    );
    await _tap(tester, 'agent-url-open-claude-0');
    expect(host.opened, <String>['https://claude.ai/oauth/authorize?state=1']);
    // Ohne `callback_paste` kein Feld.
    expect(
      find.byKey(const ValueKey<String>('agent-callback-input-claude')),
      findsNothing,
    );
  }, variant: _desktops);

  testWidgets('the callback field appears where the daemon asks for it and '
      'hands the URL to the login', (WidgetTester tester) async {
    final FakeDaemonClient client = _with(_installed())
      ..agentsCallbackPaste = true;
    await _open(tester, client);
    await _tap(tester, 'agent-log-in-claude');
    final Finder field = find.byKey(
      const ValueKey<String>('agent-callback-input-claude'),
    );
    await tester.ensureVisible(field);
    await tester.enterText(field, 'http://localhost:54545/callback?code=x');
    await _tap(tester, 'agent-callback-send-claude');
    expect(client.agentsCallbacks, <String>[
      'http://localhost:54545/callback?code=x',
    ]);
    expect(
      find.byKey(const ValueKey<String>('agent-callback-sent-claude')),
      findsOneWidget,
    );
  }, variant: _desktops);

  testWidgets('Remove asks first; Cancel keeps the depot', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _with(_installed());
    await _open(tester, client);
    await _tap(tester, 'agent-remove-claude');
    expect(
      client.agentsCalls.where((AgentsOp op) => op.kind == AgentsOpKind.remove),
      isEmpty,
    );
    await _tap(tester, 'agent-remove-cancel-claude');
    expect(client.agentsStatus.of('claude')!.installed, isTrue);
    await _tap(tester, 'agent-remove-claude');
    await _tap(tester, 'agent-remove-yes-claude');
    expect(client.agentsCalls.last, const AgentsOp.remove('claude'));
    expect(_text(tester, 'agent-version-claude'), 'Not installed');
  }, variant: _desktops);

  testWidgets('a refusal of the daemon stands at the card', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _with(_installed())
      ..agentsRefusals[AgentsOpKind.config] = const Diagnostic(
        code: 'CLI_005',
        severity: Severity.error,
        why: 'a session runs in this daemon; the configuration run waits',
      );
    await _open(tester, client);
    await _tap(tester, 'agent-configure-claude');
    expect(
      _text(tester, 'agent-refusal-claude'),
      'a session runs in this daemon; the configuration run waits',
    );
  }, variant: _desktops);

  group('review fixes', () {
    testWidgets('an agent without a recipe shows what the daemon accepts: '
        'its depot can go, the write-back key is settable, Depot is open', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = FakeDaemonClient.empty();
      client.agentsStatus = AgentsStatus(
        agents: <AgentDepot>[
          FakeAgents.fakeAgent(
            'opencode',
            'OpenCode',
            version: '1.0.0',
            sizeBytes: 4000000,
          ),
        ],
      );
      await _open(tester, client);
      expect(_enabled(tester, 'agent-remove-opencode'), isTrue);
      expect(_enabled(tester, 'agent-install-opencode'), isFalse);
      await tapSegment(
        tester,
        const ValueKey<String>('agent-writeback-opencode'),
        'Off',
      );
      expect(client.configWrites.last, (
        'agents.opencode.credential_writeback',
        'false',
      ));
      await tapSegment(
        tester,
        const ValueKey<String>('agent-source-opencode'),
        'Installed in isolation',
      );
      expect(
        client.agentsCalls.last,
        const AgentsOp.setSource('opencode', AgentSource.depot),
      );
      // Der Satz folgt der Quelle: mit Depot bricht eine Sitzung ab.
      expect(
        _text(tester, 'agent-meaning-opencode'),
        'No recipe to install this agent in isolation yet: sessions with the '
        'source Installed in isolation stop with AGENT_015 until there is one.',
      );
    }, variant: _desktops);

    testWidgets('while the daemon could not start a session, no run is open', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = _with(_installed())
        ..agentsStartable = false;
      await _open(tester, client);
      expect(_enabled(tester, 'agent-update-claude'), isFalse);
      expect(_enabled(tester, 'agent-configure-claude'), isFalse);
      expect(_enabled(tester, 'agent-remove-claude'), isTrue);
      // Auch die Antwort auf `config_show` öffnet keinen Lauf.
      await _tap(tester, 'agent-show-config-claude');
      expect(client.agentsCalls.last, const AgentsOp.configShow('claude'));
      expect(_enabled(tester, 'agent-update-claude'), isFalse);
      expect(_enabled(tester, 'agent-configure-claude'), isFalse);
    }, variant: _desktops);

    testWidgets('a configuration waiting on disk after a restart can be '
        'accepted', (WidgetTester tester) async {
      final FakeDaemonClient client = _with(
        _installed(
          maintenance: const AgentMaintenance(
            task: AgentRunTask.config,
            state: AgentRunState.confirm,
            configProposal: 'on-disk',
            configChanges: <AgentConfigChange>[
              AgentConfigChange(path: 'settings.json', change: 'changed'),
            ],
          ),
        ),
      );
      await _open(tester, client);
      await _tap(tester, 'agent-config-accept-claude');
      expect(
        client.agentsCalls.last,
        const AgentsOp.configAccept('claude', 'on-disk'),
      );
      expect(find.text('Configuration taken over.'), findsOneWidget);
    }, variant: _desktops);

    testWidgets('a poll that keeps failing ends in the finding, not in a '
        'run shown forever', (WidgetTester tester) async {
      final FakeDaemonClient client = _with(_installed());
      await _open(tester, client);
      await _tap(tester, 'agent-configure-claude');
      client.agentsStatusFailures = agentsPollFailureCap;
      for (int i = 0; i < agentsPollFailureCap; i++) {
        await tester.pump(agentsPollInterval);
      }
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('settings-agents-failed')), findsOneWidget);
      expect(find.text('the daemon does not answer'), findsOneWidget);
    }, variant: _desktops);

    testWidgets('a single failed poll is tried again', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = _with(_installed());
      await _open(tester, client);
      await _tap(tester, 'agent-configure-claude');
      client.agentsStatusFailures = 1;
      await tester.pump(agentsPollInterval);
      client.finishAgentRun('claude');
      await tester.pump(agentsPollInterval);
      await tester.pumpAndSettle();
      expect(
        find.byKey(const ValueKey<String>('agent-config-accept-claude')),
        findsOneWidget,
      );
    }, variant: _desktops);

    testWidgets('Send of the callback waits for text; the switch of the '
        'write-back rests during a run; Hide always works', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = _with(_installed())
        ..agentsCallbackPaste = true
        ..agentsConfigFiles = const <AgentConfigChange>[
          AgentConfigChange(path: 'settings.json'),
        ];
      await _open(tester, client);
      await _tap(tester, 'agent-show-config-claude');
      expect(find.text('settings.json'), findsOneWidget);
      await _tap(tester, 'agent-log-in-claude');
      expect(_enabled(tester, 'agent-callback-send-claude'), isFalse);
      await tester.enterText(
        find.byKey(const ValueKey<String>('agent-callback-input-claude')),
        'http://localhost:1/cb',
      );
      await tester.pump();
      expect(_enabled(tester, 'agent-callback-send-claude'), isTrue);
      final int writes = client.configWrites.length;
      await tapSegment(
        tester,
        const ValueKey<String>('agent-writeback-claude'),
        'Off',
      );
      expect(client.configWrites, hasLength(writes));
      // Sagt der Daemon, das Zeigen sei zu, bleibt Ausblenden offen.
      client.agentsStatus = AgentsStatus(
        agents: <AgentDepot>[
          AgentDepot(
            agent: 'claude',
            displayName: 'Claude Code',
            depotSupported: true,
            version: '2.1.0',
            maintenance: client.agentsStatus.of('claude')!.maintenance,
          ),
        ],
      );
      await tester.pump(agentsPollInterval);
      await tester.pumpAndSettle();
      expect(_enabled(tester, 'agent-show-config-claude'), isTrue);
      await _tap(tester, 'agent-show-config-claude');
      expect(find.text('settings.json'), findsNothing);
    }, variant: _desktops);
  });

  // HUM-523: die Verschlüsselung der Zugangsdateien als Schalter über den
  // Karten. Er zeigt, was der Daemon über das Depot sagt, und schickt jeden
  // Wechsel als `set_encryption`; ohne Schlüsselbund bleibt er aus, und der
  // Befund steht an der Karte.
  group('encryption of the credential files', () {
    String badge(WidgetTester tester) => tester
        .widget<HBadge>(find.byKey(const Key('agents-encryption-state')))
        .text;

    testWidgets('on and off each call the RPC, and the state follows', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = _with(_installed(loggedIn: true));
      await _open(tester, client);
      expect(badge(tester), 'Not encrypted');
      expect(_text(tester, 'agent-login-claude'), 'Logged in');

      await tapSegment(tester, const Key('agents-encryption-switch'), 'On');
      expect(
        client.agentsCalls.last,
        const AgentsOp.setEncryption(enabled: true),
      );
      expect(badge(tester), 'Encrypted');
      expect(_text(tester, 'agent-login-claude'), 'Logged in, encrypted');
      expect(
        find.byKey(const Key('agents-encryption-finding-0')),
        findsNothing,
      );

      await tapSegment(tester, const Key('agents-encryption-switch'), 'Off');
      expect(
        client.agentsCalls.last,
        const AgentsOp.setEncryption(enabled: false),
      );
      expect(
        client.agentsCalls
            .where((AgentsOp op) => op.kind == AgentsOpKind.setEncryption)
            .length,
        2,
      );
      expect(badge(tester), 'Not encrypted');
      expect(_text(tester, 'agent-login-claude'), 'Logged in');
    }, variant: _desktops);

    testWidgets('without a keyring the switch stays off and the finding '
        'stands at the card', (WidgetTester tester) async {
      final FakeDaemonClient client = _with(_installed(loggedIn: true))
        ..agentsEncryption = const CredentialEncryption(
          diagnostics: <Diagnostic>[
            Diagnostic(
              code: 'AGENT_020',
              severity: Severity.error,
              why:
                  'the credential files of the depot cannot be encrypted or '
                  'opened: this system has no keyring the daemon can ask; '
                  'nothing was changed',
              fix: FixAction.copyCommand(
                command: 'sudo apt-get install libsecret-tools',
              ),
            ),
          ],
        );
      await _open(tester, client);
      expect(badge(tester), 'Not encrypted');
      expect(
        find.byKey(const Key('agents-encryption-finding-0')),
        findsOneWidget,
      );
      expect(
        find.textContaining('no keyring the daemon can ask'),
        findsOneWidget,
      );
      final int calls = client.agentsCalls.length;
      await tapSegment(tester, const Key('agents-encryption-switch'), 'On');
      expect(client.agentsCalls, hasLength(calls), reason: 'switch is closed');
      expect(badge(tester), 'Not encrypted');
    }, variant: _desktops);

    testWidgets('a keyring that does not answer: the refusal stands at the '
        'card and the switch stays off', (WidgetTester tester) async {
      final FakeDaemonClient client = _with(_installed(loggedIn: true));
      client.agentsRefusals[AgentsOpKind.setEncryption] = const Diagnostic(
        code: 'AGENT_020',
        severity: Severity.error,
        why:
            'the credential files of the depot cannot be encrypted or '
            'opened: the system keyring cannot be used (secret-tool ended '
            'with 1); nothing was changed',
      );
      await _open(tester, client);
      await tapSegment(tester, const Key('agents-encryption-switch'), 'On');
      expect(
        client.agentsCalls.last,
        const AgentsOp.setEncryption(enabled: true),
      );
      expect(badge(tester), 'Not encrypted');
      expect(
        find.byKey(const Key('agents-encryption-finding-0')),
        findsOneWidget,
      );
      expect(find.textContaining('secret-tool ended with 1'), findsOneWidget);
    }, variant: _desktops);

    testWidgets('a daemon before 1.56 shows no switch', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = _with(_installed())
        ..agentsEncryption = null;
      await _open(tester, client);
      expect(find.byKey(const Key('agents-encryption')), findsNothing);
      expect(
        find.byKey(const ValueKey<String>('agent-card-claude')),
        findsOneWidget,
      );
    }, variant: _desktops);
  });

  testWidgets('an agent with its own provider takes its own key through '
      'LlmKey; the key never stands on the screen or in the state, and the '
      'card names its origin (GitHub #199)', (WidgetTester tester) async {
    const String key = 'sk-ant-own-0123456789abcdef';
    final FakeDaemonClient client = FakeDaemonClient();
    await _open(tester, client);
    expect(find.byKey(const ValueKey<String>('agent-key-claude')), findsOne);
    expect(
      _text(tester, 'agent-key-state-claude'),
      contains('signs in on its own'),
      reason: 'a fresh machine without any key is a normal state',
    );
    final Finder input = find.byKey(
      const ValueKey<String>('agent-key-input-claude'),
    );
    await tester.ensureVisible(input);
    await tester.enterText(input, key);
    await tester.pumpAndSettle();
    await _tap(tester, 'agent-key-save-claude');
    expect(client.setKeyLengths, <int>[key.length]);
    final AgentDepot claude = client.agentsStatus.of('claude')!;
    expect(claude.keyOrigin, AgentKeyOrigin.own);
    expect(claude.keyRef, 'secret-service:humanitl/agent-claude');
    expect(_text(tester, 'agent-key-state-claude'), contains('agent-claude'));
    expect(find.textContaining(key), findsNothing);
    expect(client.llmKey.set, isFalse, reason: 'the shared key stays');

    await _tap(tester, 'agent-key-remove-claude');
    expect(client.agentsStatus.of('claude')!.keyOrigin, AgentKeyOrigin.none);
  }, variant: _desktops);

  // GitHub #334. Mutationsbeweis: `_send`, das die Befunde der Antwort nicht
  // nimmt, zeigt keinen.
  testWidgets('an own key that went to a file says why', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..keyringFallback = const Diagnostic(
        code: 'CONFIG_028',
        severity: Severity.warning,
        why:
            'the system keyring is locked and was not unlocked; it is stored '
            'in /home/u/keys/agent-claude.key with mode 0600 instead',
      );
    await _open(tester, client);
    final Finder input = find.byKey(
      const ValueKey<String>('agent-key-input-claude'),
    );
    await tester.ensureVisible(input);
    await tester.enterText(input, 'sk-ant-0123456789');
    await tester.pumpAndSettle();
    await _tap(tester, 'agent-key-save-claude');
    final Finder note = find.byKey(
      const ValueKey<String>('agent-key-note-claude-CONFIG_028'),
    );
    expect(note, findsOneWidget);
    expect(
      find.descendant(
        of: note,
        matching: find.textContaining('/home/u/keys/agent-claude.key'),
      ),
      findsOneWidget,
    );
    client.keyringHold = Completer<void>();
    await _tap(tester, 'agent-key-remove-claude');
    expect(note, findsNothing);
    final Finder hint = find.byKey(const Key('keyring-window-hint'));
    expect(hint, findsOneWidget, reason: 'the keyring may ask here too');
    client.keyringHold!.complete();
    await tester.pumpAndSettle();
    expect(hint, findsNothing);
  }, variant: _desktops);

  testWidgets('an agent that reaches a model only through the model server '
      'shows no field for a key of its own (GitHub #199)', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..agentsStatus = AgentsStatus(
        agents: <AgentDepot>[
          FakeAgents.fakeAgent(
            'pi',
            'pi',
            capabilities: const AgentCapabilities(needsModelServer: true),
          ),
        ],
      );
    await _open(tester, client);
    expect(find.byKey(const ValueKey<String>('agent-key-pi')), findsNothing);
  }, variant: _desktops);

  group('a newer version and the automatic update (GitHub #203)', () {
    AgentDepot claude({AgentVersionCheck? check, AgentAutoUpdate? last}) =>
        FakeAgents.fakeAgent(
          'claude',
          'Claude Code',
          depotSupported: true,
          source: AgentSource.depot,
          version: '2.1.0',
          versions: const <String>['2.1.0', '2.0.31'],
          loggedIn: true,
          sizeBytes: 187400000,
          loginDeclared: true,
          versionCheck: check,
          autoUpdate: last,
        );

    testWidgets('a newer version is named, and the check is a request of '
        'the person', (WidgetTester tester) async {
      final FakeDaemonClient client = _with(
        claude(
          check: const AgentVersionCheck(
            mode: 'off',
            available: true,
            latest: '2.2.0',
            newer: true,
            checkedAt: '2026-12-13T08:00:00Z',
          ),
        ),
      );
      await _open(tester, client);
      expect(find.text('Newer: 2.2.0'), findsOneWidget);
      expect(
        client.agentsCalls.where((AgentsOp op) => op.checksVersions),
        isEmpty,
        reason: 'nothing is asked on its own',
      );
      await _tap(tester, 'agent-update-check-claude');
      expect(
        client.agentsCalls.where((AgentsOp op) => op.checksVersions),
        hasLength(1),
      );
    }, variant: _desktops);

    testWidgets('a daemon before 1.68 shows no update row', (
      WidgetTester tester,
    ) async {
      await _open(tester, _with(claude()));
      expect(
        find.byKey(const ValueKey<String>('agent-update-check-claude')),
        findsNothing,
      );
    }, variant: _desktops);

    testWidgets('a finished automatic update is one quiet line', (
      WidgetTester tester,
    ) async {
      await _open(
        tester,
        _with(
          claude(
            last: const AgentAutoUpdate(
              done: true,
              version: '2.1.0',
              previous: '2.0.31',
              at: '2026-12-13T08:01:12Z',
            ),
          ),
        ),
      );
      expect(
        _text(tester, 'agent-auto-update-claude'),
        'Claude Code was updated to 2.1.0; previous version 2.0.31 kept.',
      );
      expect(
        find.byKey(const ValueKey<String>('agent-auto-update-retry-claude')),
        findsNothing,
      );
    }, variant: _desktops);

    testWidgets('a failed automatic update names its cause and Try again '
        'starts the same update by hand', (WidgetTester tester) async {
      final FakeDaemonClient client = _with(
        claude(
          last: const AgentAutoUpdate(
            done: false,
            version: '2.2.0',
            previous: '2.1.0',
            at: '2026-12-13T08:01:12Z',
            diagnostics: <Diagnostic>[
              Diagnostic(
                code: 'AGENT_011',
                severity: Severity.warning,
                why: 'the maintenance run ended with exit status 22',
              ),
            ],
          ),
        ),
      );
      await _open(tester, client);
      expect(
        find.text(
          'The automatic update of Claude Code to 2.2.0 failed; 2.1.0 keeps '
          'working.',
        ),
        findsOneWidget,
      );
      expect(
        _text(tester, 'agent-auto-update-cause-claude'),
        contains('exit status 22'),
      );
      // The old version is what the card shows and what sessions start.
      expect(_text(tester, 'agent-version-claude'), '2.1.0');
      await _tap(tester, 'agent-auto-update-retry-claude');
      expect(
        client.agentsCalls,
        contains(const AgentsOp.update('claude', version: '2.2.0')),
      );
    }, variant: _desktops);
  });
}
