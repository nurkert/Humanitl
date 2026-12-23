// Der Hintergrunddienst des Erstlaufs für Tests, die ihn spät, gar nicht oder
// nach einem Neustart antworten lassen (GitHub #274), und die Wege durch die
// Strecke, die sie teilen.

import 'dart:async';
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/daemon_client.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/agents/login_url_opener.dart';
import 'package:humanitl/core/ui/work_dir_picker.dart';
import 'package:humanitl/core/ui_state/ui_state_file.dart';
import 'package:humanitl/features/tray/providers/attention.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../harness/app_harness.dart';
import '../tray/fixtures.dart';

Finder keyOf(String key) => find.byKey(ValueKey<String>(key));

final AppLocalizations enTexts = lookupAppLocalizations(const Locale('en'));

final Finder welcomeLead = keyOf('onboarding-welcome-lead');
final Finder primaryButton = keyOf('onboarding-primary');
final Finder waitingLine = keyOf('onboarding-waiting');
final Finder refusalTitle = keyOf('onboarding-refusal-title');

/// Was eine Anfrage bei [SlowFake] erlebt.
enum ServiceMode {
  /// Antwortet sofort.
  prompt,

  /// Arbeitet, und die Antwort kommt erst mit [SlowFake.answer].
  late,

  /// Arbeitet, aber die Frist des Clients ist vorher um: `CANCELLED:
  /// Timeout expired`, wie im Gang durch die echte App.
  timeout,

  /// Nimmt nichts an.
  gone,
}

/// Der Hintergrunddienst mit einem [mode] je Anfrage des Erstlaufs.
class SlowFake extends FakeDaemonClient {
  SlowFake({
    AgentLoginFlow loginFlow = AgentLoginFlow.apiKey,
    bool usesModelServer = false,
  }) {
    onboardingFinished = null;
    agentsStatus = AgentsStatus(
      agents: <AgentDepot>[
        for (final (String id, String name) in <(String, String)>[
          ('alpha', 'Alpha'),
          ('beta', 'Beta'),
        ])
          agent(id, name, loginFlow, usesModelServer: usesModelServer),
      ],
    );
  }

  /// An agent that can be installed in isolation and signs in as [loginFlow].
  static AgentDepot agent(
    String id,
    String name,
    AgentLoginFlow loginFlow, {
    bool usesModelServer = false,
  }) => FakeAgents.fakeAgent(
    id,
    name,
    depotSupported: true,
    usesModelServer: usesModelServer,
    capabilities: AgentCapabilities(
      loginFlow: loginFlow,
      isolatedInstall: true,
      ownKey: loginFlow == AgentLoginFlow.apiKey,
    ),
  );

  /// Whether a cancelled run ends; without it the run goes on for a while.
  bool cancels = true;

  /// The agent whose next install starts while its answer gets lost; then
  /// [meanwhile] happens before anybody reads again.
  String? losesInstallOf;
  Future<void> Function()? meanwhile;

  /// How many answers after the next install still show the state before it.
  int staleAfterInstall = 0;
  int _staleLeft = 0;
  OnboardingStatus? _last;

  /// Whether a second run is refused while one goes, as the daemon does.
  bool refusesSecondRun = false;

  ServiceMode mode = ServiceMode.prompt;
  Completer<void> _held = Completer<void>();

  /// Gibt frei, was wartet, und antwortet ab jetzt sofort.
  void answer() {
    mode = ServiceMode.prompt;
    _held.complete();
    _held = Completer<void>();
  }

  static const DaemonException _lost = DaemonException(
    Diagnostic(
      code: 'DAEMON_001',
      severity: Severity.error,
      why: 'CANCELLED: Timeout expired',
    ),
  );

  Future<T> _through<T>(Future<T> Function() work) async {
    switch (mode) {
      case ServiceMode.prompt:
        return work();
      case ServiceMode.late:
        await _held.future;
        return work();
      case ServiceMode.timeout:
        await work();
        throw _lost;
      case ServiceMode.gone:
        throw _lost;
    }
  }

  @override
  Future<OnboardingStatus?> onboarding(OnboardingOp op) => _through(() async {
    if (_staleLeft > 0) {
      _staleLeft--;
      return _last;
    }
    return _last = await super.onboarding(op);
  });

  @override
  Future<AgentsStatus> agents(AgentsOp op) => _through(() async {
    if (refusesSecondRun &&
        op.kind == AgentsOpKind.install &&
        agentsStatus.agents.any(
          (AgentDepot agent) => agent.maintenance?.running ?? false,
        )) {
      throw const DaemonException(
        Diagnostic(
          code: 'CLI_005',
          severity: Severity.error,
          why: 'another run goes',
        ),
      );
    }
    final AgentsStatus answer = await super.agents(
      op.kind == AgentsOpKind.cancel && !cancels ? AgentsOp.status : op,
    );
    if (op.kind == AgentsOpKind.install) {
      _staleLeft = staleAfterInstall;
      staleAfterInstall = 0;
      if (op.agent == losesInstallOf) {
        losesInstallOf = null;
        await meanwhile?.call();
        throw _lost;
      }
    }
    return answer;
  });

  @override
  Future<void> setConfig(String key, String value, {String? expectedServer}) =>
      _through(
        () => super.setConfig(key, value, expectedServer: expectedServer),
      );

  @override
  Future<LlmKeyStatus> setAgentKey(String agent, String key) =>
      _through(() => super.setAgentKey(agent, key));

  List<String> get runs => <String>[
    for (final AgentsOp op in agentsCalls)
      if (op.kind == AgentsOpKind.install || op.kind == AgentsOpKind.login)
        '${op.kind.name}:${op.agent}',
  ];
}

/// Lässt [time] in Schritten vergehen, wie es die Uhren der Strecke brauchen.
Future<void> letPass(WidgetTester tester, Duration time) async {
  for (Duration at = Duration.zero; at < time; at += _step) {
    await tester.pump(_step);
  }
  await tester.pump();
}

const Duration _step = Duration(milliseconds: 500);

Future<void> tapOn(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pump();
  await tester.tap(finder);
  for (int i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 50));
  }
}

class LinkSwitch extends Notifier<bool> {
  @override
  bool build() => true;

  void set({required bool live}) => state = live;
}

final NotifierProvider<LinkSwitch, bool> linkSwitch =
    NotifierProvider<LinkSwitch, bool>(LinkSwitch.new);

Future<ProviderContainer> pumpFlow(
  WidgetTester tester,
  FakeDaemonClient fake, {
  UiStateFile? store,
  FakeDesktop? desktop,
}) async {
  await pumpApp(
    tester,
    client: fake,
    startWindow: true,
    uiState: store == null
        ? null
        : uiStateFileProvider.overrideWithValue(store),
    overrides: <Override>[
      loginUrlOpenerProvider.overrideWithValue((String url) async => true),
      directoryChooserProvider.overrideWithValue(() async => null),
      linkLiveProvider.overrideWith((Ref ref) => ref.watch(linkSwitch)),
      if (desktop != null)
        desktopPortsProvider.overrideWithValue(desktop.ports),
    ],
  );
  await tester.pump();
  await tester.pump();
  return ProviderScope.containerOf(tester.element(keyOf('window-bar')));
}

String rowState(WidgetTester tester, String agent) =>
    tester.widget<Text>(keyOf('onboarding-install-$agent-state')).data!;

Future<void> toAgents(WidgetTester tester) async {
  await tapOn(tester, primaryButton);
  await tapOn(tester, keyOf('onboarding-isolation-namespaces'));
  await tapOn(tester, primaryButton);
  expect(keyOf('onboarding-agent-alpha'), findsOneWidget);
}

/// Beide Agenten gewählt, Alpha wird installiert, Beta wartet.
Future<void> toInstall(WidgetTester tester) async {
  await toAgents(tester);
  await tapOn(tester, keyOf('onboarding-agent-alpha-use'));
  await tapOn(tester, keyOf('onboarding-agent-beta-use'));
  await tapOn(tester, primaryButton);
  await letPass(tester, const Duration(seconds: 1));
  expect(rowState(tester, 'alpha'), 'Installing…');
  expect(rowState(tester, 'beta'), 'Waiting');
}

UiStateFile tempStore() {
  final Directory dir = Directory.systemTemp.createTempSync('humanitl-274-');
  addTearDown(() => dir.deleteSync(recursive: true));
  return UiStateFile('${dir.path}/${UiStateFile.fileName}');
}
