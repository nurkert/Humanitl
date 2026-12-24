// Die Erstlauf-Strecke in der App auf dem Fake-Daemon (GitHub #234): wann
// sie statt des Startfensters steht, der Gang durch alle fünf Bildschirme
// mit zwei Agenten (einer installiert, einer scheitert und gelingt nach
// „Erneut versuchen"; einer meldet sich mit Schlüssel an, einer „Später"),
// „Überspringen" mit der Stufe von heute, ein abgelehntes `finish` und
// „Einrichtung erneut ausführen" in den Einstellungen.
//
// Dazu die Fallstricke: keine Anfrage, die den Hintergrunddienst einen
// Anbieter kontaktieren ließe, bevor die Person „Installieren und weiter"
// drückt; das Lesen des Zustands hört auf, wenn der Bildschirm wechselt.

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/daemon_client.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/fix_control.dart';
import 'package:humanitl/core/ui/agents/login_url_opener.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/core/ui/work_dir_picker.dart';
import 'package:humanitl/features/onboarding/onboarding_controller.dart';
import 'package:humanitl/core/ui/stage/stage.dart';
import 'package:humanitl/features/shell/widgets/frozen_banner.dart';
import 'package:humanitl/features/tray/providers/attention.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../harness/app_harness.dart';
import '../../harness/settings_harness.dart';
import '../tray/fixtures.dart';

Finder _key(String key) => find.byKey(ValueKey<String>(key));

final AppLocalizations _en = lookupAppLocalizations(const Locale('en'));

final Finder _welcome = _key('onboarding-welcome-lead');
final Finder _primary = _key('onboarding-primary');
final Finder _startWindow = _key('start-projects');

/// Two agents that can be installed in isolation: one takes an API key,
/// one signs in with a code pasted from the browser. Neutral ids: the app
/// names no agent.
AgentsStatus _twoAgents() => AgentsStatus(
  agents: <AgentDepot>[
    FakeAgents.fakeAgent(
      'alpha',
      'Alpha',
      depotSupported: true,
      capabilities: const AgentCapabilities(
        loginFlow: AgentLoginFlow.apiKey,
        isolatedInstall: true,
        ownKey: true,
      ),
    ),
    FakeAgents.fakeAgent(
      'beta',
      'Beta',
      depotSupported: true,
      capabilities: const AgentCapabilities(
        loginFlow: AgentLoginFlow.pastedCode,
        isolatedInstall: true,
      ),
    ),
  ],
);

/// A machine that never ran the flow.
FakeDaemonClient _fresh() => FakeDaemonClient()
  ..onboardingFinished = null
  ..agentsStatus = _twoAgents();

/// The operations of `Agents` that make the background service contact a
/// vendor.
Iterable<AgentsOp> _outgoing(FakeDaemonClient fake) => fake.agentsCalls.where(
  (AgentsOp op) =>
      op.kind == AgentsOpKind.install ||
      op.kind == AgentsOpKind.update ||
      op.kind == AgentsOpKind.login ||
      op.checksVersions,
);

int _statusReads(FakeDaemonClient fake) => fake.onboardingCalls
    .where((OnboardingOp op) => op.kind == OnboardingOpKind.status)
    .length;

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

/// Pumps one reading interval of the install screen.
Future<void> _poll(WidgetTester tester) async {
  await tester.pump(onboardingPollInterval);
  await tester.pumpAndSettle();
}

Future<void> _pump(
  WidgetTester tester,
  FakeDaemonClient fake, {
  List<Override> overrides = const <Override>[],
}) async {
  await pumpApp(
    tester,
    client: fake,
    startWindow: true,
    overrides: <Override>[
      loginUrlOpenerProvider.overrideWithValue((String url) async => true),
      ...overrides,
    ],
  );
  await tester.pumpAndSettle();
}

/// Welcome, the isolation level [level], the agents screen.
Future<void> _toAgents(WidgetTester tester, IsolationLevel level) async {
  await _tap(tester, _primary);
  await _tap(tester, _key('onboarding-isolation-${level.name}'));
  await _tap(tester, _primary);
  expect(_key('onboarding-agent-alpha'), findsOneWidget);
}

/// The link as a switch, behind `linkLiveProvider`.
class _Link extends Notifier<bool> {
  @override
  bool build() => true;

  void set({required bool live}) => state = live;
}

final NotifierProvider<_Link, bool> _linkProvider =
    NotifierProvider<_Link, bool>(_Link.new);

void main() {
  testWidgets('the rail runs up behind the title bar, which still drags', (
    WidgetTester tester,
  ) async {
    final FakeDesktop desktop = FakeDesktop();
    final FakeDaemonClient fake = _fresh();
    await pumpApp(
      tester,
      client: fake,
      startWindow: true,
      heartbeat: const Duration(seconds: 1),
      overrides: <Override>[
        desktopPortsProvider.overrideWithValue(desktop.ports),
      ],
    );
    await tester.pump();
    await tester.pump();
    final Finder rail = _key('onboarding-rail');
    expect(tester.getRect(rail).top, 0);
    expect(tester.getRect(_key('onboarding-stripe')).top, 0);
    // Der Inhalt der Leiste bleibt unter der Titelleiste.
    expect(
      tester.getRect(find.byType(StageBrand)).top,
      greaterThanOrEqualTo(HSize.headerBar),
    );
    // Auf der Leiste gezogen, wo sie hinter der Titelleiste steht, und auf
    // dem Band: Beides bewegt das Fenster.
    final double tape = tester.getRect(_key('onboarding-stripe')).center.dx;
    for (final double x in <double>[200, tape]) {
      desktop.window.drags = 0;
      await tester.dragFrom(Offset(x, 20), const Offset(80, 30));
      await tester.pump();
      expect(desktop.window.drags, 1, reason: '$x');
    }

    // Steht das Banner dazwischen, endet die Leiste an ihm.
    fake.goOffline();
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    final double banner = tester.getRect(find.byType(FrozenBanner)).bottom;
    expect(banner, greaterThan(HSize.headerBar));
    expect(tester.getRect(rail).top, banner);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  group('when the flow shows', () {
    testWidgets('a fresh machine shows screen 1 instead of the start window', (
      WidgetTester tester,
    ) async {
      await _pump(tester, _fresh());
      expect(_welcome, findsOneWidget);
      expect(_startWindow, findsNothing);
    });

    testWidgets('a machine that ran the flow shows the start window', (
      WidgetTester tester,
    ) async {
      await _pump(tester, FakeDaemonClient());
      expect(_welcome, findsNothing);
      expect(_startWindow, findsOneWidget);
    });

    for (final (String name, FakeDaemonClient Function() make)
        in <(String, FakeDaemonClient Function())>[
          (
            'a background service before 1.70',
            () => _fresh()..onboardingKnown = false,
          ),
          (
            'CONFIG_003',
            () => _fresh()
              ..onboardingFailure = const Diagnostic(
                code: 'CONFIG_003',
                severity: Severity.error,
                why: 'the request names no operation',
              ),
          ),
          (
            'IPC_006',
            () => _fresh()
              ..onboardingFailure = const Diagnostic(
                code: 'IPC_006',
                severity: Severity.error,
                why: 'this background service runs no sandbox',
              ),
          ),
        ]) {
      testWidgets('$name: the start window, and no finding on screen', (
        WidgetTester tester,
      ) async {
        await _pump(tester, make());
        expect(_welcome, findsNothing);
        expect(_startWindow, findsOneWidget);
        expect(find.textContaining('CONFIG_003'), findsNothing);
        expect(find.textContaining('IPC_006'), findsNothing);
        expect(find.textContaining('no operation'), findsNothing);
        expect(find.textContaining('runs no sandbox'), findsNothing);
      });
    }
  });

  testWidgets('the walk through all five screens with two agents', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh();
    await _pump(
      tester,
      fake,
      overrides: <Override>[
        directoryChooserProvider.overrideWithValue(
          () async => '/home/person/project',
        ),
      ],
    );
    await _toAgents(tester, IsolationLevel.namespaces);
    await _tap(tester, _key('onboarding-agent-alpha-use'));
    await _tap(tester, _key('onboarding-agent-beta-use'));
    // Bis hierher ging nichts hinaus, was einen Anbieter fragt.
    expect(_outgoing(fake), isEmpty);
    expect(
      fake.onboardingCalls.where((OnboardingOp op) => op.level != null).single,
      isA<OnboardingOp>().having(
        (OnboardingOp op) => op.level,
        'level',
        IsolationLevel.namespaces,
      ),
    );

    // „Installieren und weiter": die Quelle beider, dann die erste
    // Installation ohne weiteren Klick.
    await _tap(tester, _primary);
    expect(
      fake.agentsCalls
          .where((AgentsOp op) => op.kind == AgentsOpKind.setSource)
          .map((AgentsOp op) => '${op.agent}=${op.value}'),
      <String>['alpha=depot', 'beta=depot'],
    );
    expect(_outgoing(fake).map((AgentsOp op) => op.agent), <String>['alpha']);
    // Die nächste Lesung, spätestens nach einer Sekunde, zeigt den Lauf.
    await _poll(tester);
    expect(
      tester.widget<Text>(_key('onboarding-install-alpha-state')).data,
      'Installing…',
    );

    // Alpha fertig: Beta folgt von selbst und scheitert.
    fake.finishAgentRun('alpha');
    await _poll(tester);
    expect(
      _outgoing(fake).map((AgentsOp op) => '${op.kind.name}:${op.agent}'),
      <String>['install:alpha', 'install:beta'],
    );
    fake.finishAgentRun(
      'beta',
      failure: const Diagnostic(
        code: 'AGENT_009',
        severity: Severity.error,
        why: 'the download of Beta broke off',
      ),
    );
    await _poll(tester);
    // Der übersetzte Grund steht in der Zeile, der Satz des Daemons erst
    // hinter „Details" (GitHub #238).
    expect(
      tester.widget<Text>(_key('onboarding-install-beta-cause')).data,
      _en.diagAGENT009Why,
    );
    expect(find.text('the download of Beta broke off'), findsNothing);
    await _tap(tester, _key('onboarding-install-beta-cause-details-toggle'));
    expect(
      tester.widget<Text>(_key('onboarding-install-beta-cause-details')).data,
      'the download of Beta broke off',
    );
    // Ein gescheiterter Lauf startet nicht von selbst neu.
    await _poll(tester);
    expect(_outgoing(fake), hasLength(2));

    await _tap(tester, _key('onboarding-install-beta-retry'));
    expect(
      _outgoing(fake).last,
      isA<AgentsOp>()
          .having((AgentsOp op) => op.kind, 'kind', AgentsOpKind.install)
          .having((AgentsOp op) => op.agent, 'agent', 'beta'),
    );
    fake.finishAgentRun('beta');
    await _poll(tester);

    // Beta meldet sich mit einem Code an: der Lauf startet nach der
    // Installation; Alpha nimmt einen Schlüssel, der keinen Lauf braucht.
    expect(
      _outgoing(fake).map((AgentsOp op) => '${op.kind.name}:${op.agent}'),
      <String>['install:alpha', 'install:beta', 'install:beta', 'login:beta'],
    );
    // Der Schlüsselbund nimmt den Schlüssel nicht: Der Agent ist bereit, und
    // darunter steht, dass er in einer Datei liegt (GitHub #334).
    // Mutationsbeweis: `_storeKey` ohne `keyNotes` zeigt nichts.
    fake.keyringFallback = const Diagnostic(
      code: 'CONFIG_028',
      severity: Severity.warning,
      why: 'the keyring is locked; it is stored in /home/u/keys/alpha.key',
    );
    await tester.enterText(_key('onboarding-install-alpha-input'), 'sk-test-1');
    await _tap(tester, _key('onboarding-install-alpha-submit'));
    expect(fake.setKeyLengths.last, 'sk-test-1'.length);
    expect(
      tester.widget<Text>(_key('onboarding-install-alpha-key-note')).data,
      _en.diagCONFIG028Why,
    );
    expect(
      tester.widget<Text>(_key('onboarding-install-alpha-state')).data,
      'Ready',
    );
    await _poll(tester);
    expect(
      tester.widget<Text>(_key('onboarding-install-beta-state')).data,
      'Signing in',
    );
    expect(_key('onboarding-install-beta-input'), findsOneWidget);
    await _tap(tester, _key('onboarding-install-beta-later'));
    expect(
      tester.widget<Text>(_key('onboarding-install-beta-state')).data,
      'Sign-in put off',
    );

    expect(
      fake.onboardingCalls.where(
        (OnboardingOp op) => op.kind == OnboardingOpKind.finish,
      ),
      isEmpty,
    );
    await _tap(tester, _primary);
    final List<OnboardingOp> finishes = fake.onboardingCalls
        .where((OnboardingOp op) => op.kind == OnboardingOpKind.finish)
        .toList();
    expect(finishes, hasLength(1));
    expect(finishes.single.level, IsolationLevel.namespaces);
    expect(_key('onboarding-ready-command'), findsOneWidget);
    expect(
      tester.widget<Text>(_key('onboarding-ready-command')).data,
      endsWith(' alpha'),
    );

    // Das Lesen hört mit dem Bildschirm auf.
    final int reads = _statusReads(fake);
    await tester.pump(const Duration(seconds: 5));
    expect(_statusReads(fake), reads);

    // „Ordner öffnen": der Ordner geht an das Startfenster, das ihn als neuen
    // Ordner mit dem Erststart-Bildschirm zeigt (HUM-538).
    await _tap(tester, _primary);
    expect(_welcome, findsNothing);
    expect(find.byKey(const Key('first-start')), findsOneWidget);
  });

  testWidgets('no RPC that contacts a vendor before the person chose it', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh();
    await _pump(tester, fake);
    await _toAgents(tester, IsolationLevel.namespaces);
    await _tap(tester, _key('onboarding-agent-alpha-use'));
    // Zurück und wieder vor: noch immer nichts.
    await _tap(tester, _key('onboarding-back'));
    await _tap(tester, _primary);
    expect(_outgoing(fake), isEmpty);
    expect(
      fake.agentsCalls.where(
        (AgentsOp op) => op.kind == AgentsOpKind.setSource,
      ),
      isEmpty,
    );
  });

  testWidgets('the reading stops when the install screen closes', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh();
    await _pump(tester, fake);
    await _toAgents(tester, IsolationLevel.namespaces);
    await _tap(tester, _key('onboarding-agent-alpha-use'));
    await _tap(tester, _primary);
    await _poll(tester);
    await _poll(tester);
    final int going = _statusReads(fake);
    // Höchstens einmal je Sekunde.
    await tester.pump(const Duration(milliseconds: 500));
    expect(_statusReads(fake), going);
    await _tap(tester, _key('onboarding-back'));
    final int after = _statusReads(fake);
    await tester.pump(const Duration(seconds: 5));
    expect(_statusReads(fake), after);
    // Zurück auf dem vierten Bildschirm nimmt sie den laufenden Lauf wieder
    // auf, ohne ihn ein zweites Mal zu starten.
    await _tap(tester, _primary);
    await _poll(tester);
    expect(_statusReads(fake), greaterThan(after));
    expect(_outgoing(fake), hasLength(1));
    fake.finishAgentRun('alpha');
    await _poll(tester);
    final int done = _statusReads(fake);
    await tester.pump(const Duration(seconds: 5));
    expect(_statusReads(fake), done);
  });

  testWidgets('the only chosen agent fails, skip it, Continue goes on', (
    WidgetTester tester,
  ) async {
    // GitHub #229: ohne „Skip this agent" bliebe der Bildschirm zu, und der
    // einzige Weg hinaus wäre „Zurück".
    final FakeDaemonClient fake = _fresh();
    await _pump(tester, fake);
    await _toAgents(tester, IsolationLevel.namespaces);
    await _tap(tester, _key('onboarding-agent-beta-use'));
    await _tap(tester, _primary);
    fake.finishAgentRun(
      'beta',
      failure: const Diagnostic(
        code: 'AGENT_009',
        severity: Severity.error,
        why: 'the download of Beta broke off',
      ),
    );
    await _poll(tester);
    expect(tester.widget<HButton>(_primary).enabled, isFalse);

    await _tap(tester, _key('onboarding-install-beta-skip'));
    expect(
      tester.widget<Text>(_key('onboarding-install-beta-state')).data,
      'Skipped',
    );
    expect(_key('onboarding-install-beta-retry'), findsNothing);
    expect(tester.widget<HButton>(_primary).enabled, isTrue);
    // Ausgelassen startet nichts mehr für ihn.
    await _poll(tester);
    expect(
      _outgoing(fake).map((AgentsOp op) => '${op.kind.name}:${op.agent}'),
      <String>['install:beta'],
    );

    await _tap(tester, _primary);
    expect(
      fake.onboardingCalls
          .where((OnboardingOp op) => op.kind == OnboardingOpKind.finish)
          .single
          .level,
      IsolationLevel.namespaces,
    );
    expect(
      tester.widget<Text>(_key('onboarding-ready-skipped-beta')).data,
      'Beta is not set up. Set it up later in Settings or with '
      'humanitl agents install beta.',
    );
    expect(_key('onboarding-ready-command'), findsNothing);
  });

  testWidgets('after Try again the row waits: no Skip, no second run', (
    WidgetTester tester,
  ) async {
    // GitHub #229, Review: bis die nächste Lesung den neuen Lauf bringt,
    // stand die Zeile noch als gescheitert da, mit „Skip this agent" und
    // einem zweiten „Try again".
    final FakeDaemonClient fake = _fresh();
    await _pump(tester, fake);
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(_welcome),
    );
    await _toAgents(tester, IsolationLevel.namespaces);
    await _tap(tester, _key('onboarding-agent-beta-use'));
    await _tap(tester, _primary);
    fake.finishAgentRun(
      'beta',
      failure: const Diagnostic(
        code: 'AGENT_009',
        severity: Severity.error,
        why: 'the download of Beta broke off',
      ),
    );
    await _poll(tester);
    await _tap(tester, _key('onboarding-install-beta-retry'));
    // Der neue Lauf ist gesendet, gelesen ist er noch nicht.
    expect(
      _outgoing(fake).map((AgentsOp op) => '${op.kind.name}:${op.agent}'),
      <String>['install:beta', 'install:beta'],
    );
    expect(_key('onboarding-install-beta-skip'), findsNothing);
    expect(_key('onboarding-install-beta-retry'), findsNothing);
    expect(
      tester.widget<Text>(_key('onboarding-install-beta-state')).data,
      'Waiting',
    );
    container.read(onboardingControllerProvider.notifier).skipAgent('beta');
    await tester.pump();
    expect(container.read(onboardingControllerProvider)!.skipped, isEmpty);

    await _poll(tester);
    expect(
      tester.widget<Text>(_key('onboarding-install-beta-state')).data,
      'Installing…',
    );
    await _poll(tester);
    expect(
      _outgoing(fake).map((AgentsOp op) => '${op.kind.name}:${op.agent}'),
      <String>['install:beta', 'install:beta'],
    );
  });

  testWidgets('ticking Use again takes a skipped agent back', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh();
    await _pump(tester, fake);
    await _toAgents(tester, IsolationLevel.namespaces);
    await _tap(tester, _key('onboarding-agent-beta-use'));
    await _tap(tester, _primary);
    fake.finishAgentRun(
      'beta',
      failure: const Diagnostic(
        code: 'AGENT_009',
        severity: Severity.error,
        why: 'the download of Beta broke off',
      ),
    );
    await _poll(tester);
    await _tap(tester, _key('onboarding-install-beta-skip'));
    await _tap(tester, _key('onboarding-back'));
    expect(
      tester.widget<HCheckbox>(_key('onboarding-agent-beta-use')).value,
      isFalse,
    );
    await _tap(tester, _key('onboarding-agent-beta-use'));
    await _tap(tester, _primary);
    await _poll(tester);
    // Zurück in der Auswahl: die Zeile steht wieder als gescheitert da.
    expect(
      tester.widget<Text>(_key('onboarding-install-beta-state')).data,
      'Install failed',
    );
    expect(_key('onboarding-install-beta-retry'), findsOneWidget);
    expect(tester.widget<HButton>(_primary).enabled, isFalse);
  });

  testWidgets('Skip finishes with the level of today and changes nothing', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh();
    final ConfigValues config = fake.configValues;
    final SandboxBackendList backends = fake.sandboxBackendList;
    await _pump(tester, fake);
    await _tap(tester, _key('onboarding-skip'));
    final OnboardingOp finish = fake.onboardingCalls.singleWhere(
      (OnboardingOp op) => op.kind == OnboardingOpKind.finish,
    );
    // Heute startet eine Sitzung mit „Namespaces"; empfohlen wäre der eigene
    // Kernel, und den setzt „Überspringen" nicht.
    expect(finish.level, IsolationLevel.namespaces);
    expect(fake.onboardingFinished?.level, IsolationLevel.namespaces);
    expect(identical(fake.configValues, config), isTrue);
    expect(fake.configWrites, isEmpty);
    // Die Stufe, mit der eine Sitzung startet, bleibt dieselbe: dasselbe
    // Backend, und das Minimum höchstens auf die Stufe von heute gehoben,
    // nie darüber.
    expect(
      fake.sandboxBackendList.minIsolation!.index,
      lessThanOrEqualTo(IsolationLevel.namespaces.index),
    );
    expect(
      fake.sandboxBackendList.backends
          .where((SandboxBackendInfo b) => b.selected)
          .map((SandboxBackendInfo b) => b.name),
      backends.backends
          .where((SandboxBackendInfo b) => b.selected)
          .map((SandboxBackendInfo b) => b.name),
    );
    expect(_startWindow, findsOneWidget);
    expect(_outgoing(fake), isEmpty);

    // Der nächste Start zeigt das Startfenster.
    await tester.pumpWidget(const SizedBox.shrink());
    await _pump(tester, fake);
    expect(_welcome, findsNothing);
    expect(_startWindow, findsOneWidget);
  });

  testWidgets('a refused finish brings screen 2 back with the reason', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh();
    final ConfigValues config = fake.configValues;
    await _pump(tester, fake);
    await _toAgents(tester, IsolationLevel.namespaces);
    fake.onboardingFailure = const Diagnostic(
      code: 'SANDBOX_056',
      severity: Severity.error,
      why: 'the isolation level "Namespaces" does not start on this computer',
    );
    // Kein Agent gewählt: „Weiter" geht direkt an `finish`.
    await _tap(tester, _primary);
    expect(_key('onboarding-isolation-cards'), findsOneWidget);
    expect(
      tester.widget<Text>(_key('onboarding-refusal-title')).data,
      _en.diagSANDBOX056Title,
    );
    expect(
      tester.widget<Text>(_key('onboarding-refusal')).data,
      _en.diagSANDBOX056Why,
    );
    await _tap(tester, _key('onboarding-refusal-details-toggle'));
    expect(
      tester.widget<Text>(_key('onboarding-refusal-details')).data,
      'the isolation level "Namespaces" does not start on this computer',
    );
    expect(fake.onboardingFinished, isNull);
    expect(identical(fake.configValues, config), isTrue);
    expect(find.textContaining('SANDBOX_056'), findsNothing);
  });

  group('a level below the settings (GitHub #321)', () {
    /// Both levels start; [kernel] says whether the settings ask for "Own
    /// kernel".
    SandboxBackendList levels({required bool kernel}) => SandboxBackendList(
      minIsolation: IsolationLevel.policy,
      backends: <SandboxBackendInfo>[
        SandboxBackendInfo(
          name: 'namespaces-backend',
          isolation: IsolationLevel.namespaces,
          available: true,
          selected: !kernel,
        ),
        SandboxBackendInfo(
          name: 'kernel-backend',
          isolation: IsolationLevel.kernel,
          available: true,
          selected: kernel,
        ),
      ],
    );

    Future<FakeDaemonClient> refused(WidgetTester tester) async {
      final FakeDaemonClient fake = _fresh()
        ..sandboxBackendList = levels(kernel: true);
      await _pump(tester, fake);
      await _toAgents(tester, IsolationLevel.namespaces);
      // Kein Agent gewählt: „Weiter" geht direkt an `finish`.
      await _tap(tester, _primary);
      expect(fake.onboardingFinished, isNull);
      return fake;
    }

    Future<void> comeBack(WidgetTester tester) async {
      tester.binding
        ..handleAppLifecycleStateChanged(AppLifecycleState.inactive)
        ..handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await tester.pumpAndSettle();
    }

    // Mutation proof: without `step` in `OnboardingRefusalLine` the command
    // is missing.
    testWidgets('the refusal shows the reason, the step, then Details', (
      WidgetTester tester,
    ) async {
      await refused(tester);
      expect(find.byType(FixControl), findsOneWidget);
      final Finder command = find.textContaining(
        'sandbox.min_isolation namespaces && '
        'humanitl config set sandbox.backend auto',
      );
      final double reason = tester.getTopLeft(_key('onboarding-refusal')).dy;
      final double step = tester.getTopLeft(command).dy;
      final double details = tester
          .getTopLeft(_key('onboarding-refusal-details-toggle'))
          .dy;
      expect(reason, lessThan(step));
      expect(step, lessThan(details));
    });

    // Mutation proof: without the refused level in `look()` the refusal
    // stays until a click.
    testWidgets('the refusal goes once the setting was lowered', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient fake = await refused(tester);
      await comeBack(tester);
      expect(
        _key('onboarding-refusal'),
        findsOneWidget,
        reason: 'the settings still ask for more',
      );
      // Im Terminal: der Befehl der Ablehnung.
      fake.sandboxBackendList = levels(kernel: false);
      await comeBack(tester);
      expect(_key('onboarding-refusal'), findsNothing);
      await _tap(tester, _primary);
      await _tap(tester, _primary);
      expect(fake.onboardingFinished?.level, IsolationLevel.namespaces);
    });

    testWidgets('Continue works without the window ever losing the focus', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient fake = await refused(tester);
      fake.sandboxBackendList = levels(kernel: false);
      await _tap(tester, _primary);
      await _tap(tester, _primary);
      expect(fake.onboardingFinished?.level, IsolationLevel.namespaces);
    });

    // The settings ask for "Own kernel", and no agent of this computer
    // starts there. Mutation proof: without `noAdvice` in `IsolationScreen`
    // neither the line nor the way without setup is there.
    testWidgets('without a recommendation the screen stays usable', (
      WidgetTester tester,
    ) async {
      final SandboxBackendList both = levels(kernel: true);
      final FakeDaemonClient fake = _fresh()
        ..ownKernelAgent = false
        ..sandboxBackendList = SandboxBackendList(
          minIsolation: IsolationLevel.kernel,
          backends: both.backends,
        );
      await _pump(tester, fake);
      await _tap(tester, _primary);
      expect(_key('onboarding-isolation-no-advice'), findsOneWidget);
      expect(_key('onboarding-continue-without'), findsOneWidget);
      expect(tester.widget<HButton>(_primary).enabled, isFalse);
      await _tap(tester, _key('onboarding-isolation-kernel'));
      expect(tester.widget<HButton>(_primary).enabled, isTrue);
      await _tap(tester, _primary);
      expect(_key('onboarding-agent-alpha'), findsOneWidget);
      await _tap(tester, _primary);
      expect(fake.onboardingFinished?.level, IsolationLevel.kernel);
    });
  });

  // GitHub #297: the app never replaces the removed level by itself.
  // Mutation proof: `_finish(…, chosen: true)` in `skip` ends the flow at
  // once, and the cards never show.
  testWidgets('Skip asks for a level while the saved one was removed', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh()
      ..onboardingRemovedLevel = const Diagnostic(
        code: 'SANDBOX_057',
        severity: Severity.blocking,
        why: 'this version no longer has the saved isolation level',
        fix: FixAction.changeSetting(key: 'sandbox.backend', value: 'auto'),
      );
    await _pump(tester, fake);
    await _tap(tester, _key('onboarding-skip'));
    expect(_key('onboarding-isolation-cards'), findsOneWidget);
    expect(
      tester.widget<Text>(_key('onboarding-refusal-title')).data,
      _en.diagSANDBOX057Title,
    );
    expect(fake.onboardingFinished, isNull);

    // „Weiter" unter den Karten ist die Wahl; „Weiter" ohne Agenten endet.
    await _tap(tester, _primary);
    await _tap(tester, _primary);
    final List<OnboardingOp> finishes = fake.onboardingCalls
        .where((OnboardingOp op) => op.kind == OnboardingOpKind.finish)
        .toList();
    expect(finishes.map((OnboardingOp op) => op.levelChosen), <bool>[
      false,
      true,
    ]);
    expect(fake.onboardingFinished, isNotNull);
  });

  testWidgets('Set up says why a level is chosen again', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh()
      ..onboardingRemovedLevel = const Diagnostic(
        code: 'SANDBOX_057',
        severity: Severity.blocking,
        why: 'this version no longer has the saved isolation level',
        fix: FixAction.changeSetting(key: 'sandbox.backend', value: 'auto'),
      );
    await _pump(tester, fake);
    await _tap(tester, _primary);
    expect(
      tester.widget<Text>(_key('onboarding-refusal-title')).data,
      _en.diagSANDBOX057Title,
    );
  });

  // Mutation proof: without `blocked` in `IsolationScreen` the button is on,
  // and the flow goes on to the agents.
  testWidgets('a removed level from the environment holds Continue', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh()
      ..onboardingRemovedLevel = const Diagnostic(
        code: 'SANDBOX_057',
        severity: Severity.blocking,
        why: 'this version no longer has the saved isolation level',
        fix: FixAction.setEnv(key: 'HUMANITL_SANDBOX__BACKEND', value: 'auto'),
      );
    await _pump(
      tester,
      fake,
      overrides: <Override>[
        linkLiveProvider.overrideWith((Ref ref) => ref.watch(_linkProvider)),
      ],
    );
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(_welcome),
    );
    await _tap(tester, _primary);
    await _tap(tester, _key('onboarding-isolation-namespaces'));
    expect(
      tester.widget<Text>(_key('onboarding-refusal-title')).data,
      _en.diagSANDBOX057Title,
    );
    expect(
      find.descendant(
        of: _key('onboarding-isolation-fix'),
        matching: find.textContaining('export HUMANITL_SANDBOX__BACKEND='),
      ),
      findsOneWidget,
    );
    expect(tester.widget<HButton>(_primary).onPressed, isNull);

    // Ohne die Variable neu gestartet: Die Stufe ist wieder wählbar.
    container.read(_linkProvider.notifier).set(live: false);
    await tester.pump();
    fake.onboardingRemovedLevel = null;
    container.read(_linkProvider.notifier).set(live: true);
    await tester.pumpAndSettle();
    expect(_key('onboarding-isolation-fix'), findsNothing);
    expect(tester.widget<HButton>(_primary).onPressed, isNotNull);
  });

  testWidgets('Run setup again in the settings shows screen 1', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = FakeDaemonClient();
    final ConfigValues config = fake.configValues;
    final SandboxBackendList backends = fake.sandboxBackendList;
    await _pump(tester, fake);
    expect(_startWindow, findsOneWidget);
    await _tap(tester, _key('start-tab-settings'));
    await showSettingsCategory(tester, 'daemon');
    await _tap(tester, _key('settings-onboarding-again'));
    expect(
      fake.onboardingCalls.map((OnboardingOp op) => op.kind),
      contains(OnboardingOpKind.reset),
    );
    expect(_welcome, findsOneWidget);
    expect(identical(fake.configValues, config), isTrue);
    expect(identical(fake.sandboxBackendList, backends), isTrue);
    expect(fake.configWrites, isEmpty);
  });

  testWidgets('Open a folder cancelled leads to the start window', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh();
    await _pump(
      tester,
      fake,
      overrides: <Override>[
        directoryChooserProvider.overrideWithValue(() async => null),
      ],
    );
    await _toAgents(tester, IsolationLevel.namespaces);
    // Kein Agent gewählt: „Weiter" geht direkt an `finish`.
    await _tap(tester, _primary);
    expect(_key('onboarding-ready-settings'), findsOneWidget);
    // Nach `finish` gibt es kein Zurück.
    expect(_key('onboarding-back'), findsNothing);
    await _tap(tester, _primary);
    expect(_welcome, findsNothing);
    expect(_startWindow, findsOneWidget);
    expect(fake.onboardingFinished, isNotNull);
  });

  testWidgets('a lost connection stops the reading, a new one resumes it', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh();
    await _pump(
      tester,
      fake,
      overrides: <Override>[
        linkLiveProvider.overrideWith((Ref ref) => ref.watch(_linkProvider)),
      ],
    );
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(_welcome),
    );
    await _toAgents(tester, IsolationLevel.namespaces);
    await _tap(tester, _key('onboarding-agent-alpha-use'));
    await _tap(tester, _primary);
    await _poll(tester);
    container.read(_linkProvider.notifier).set(live: false);
    await _poll(tester);
    final int lost = _statusReads(fake);
    await tester.pump(const Duration(seconds: 5));
    expect(_statusReads(fake), lost);
    // Der Lauf ging im Dienst weiter; die Antwort nach dem Wiederverbinden
    // zeigt ihn, und er startet kein zweites Mal.
    fake.finishAgentRun('alpha');
    container.read(_linkProvider.notifier).set(live: true);
    await tester.pumpAndSettle();
    expect(_statusReads(fake), greaterThan(lost));
    expect(_outgoing(fake), hasLength(1));
    expect(
      tester.widget<Text>(_key('onboarding-install-alpha-state')).data,
      isNot('Installing…'),
    );
  });

  // Die Lesungen während eines Laufs nehmen die leichte Form, die keine
  // Backends sucht; die volle Form beim Messen an der Stufe, beim Betreten
  // des vierten Bildschirms und genau einmal, nachdem ein Lauf endete
  // (GitHub #237).
  //
  // Mutation proof: polling with `OnboardingOp.status` instead of
  // `OnboardingOp.poll` fails the count of light reads; dropping the full
  // read after a light read without a running run fails the count of full
  // reads after the end of the run.
  testWidgets('the polls are light, a full read follows the end of a run', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient fake = _fresh();
    await _pump(tester, fake);
    Iterable<OnboardingOp> reads({required bool light}) =>
        fake.onboardingCalls.where(
          (OnboardingOp op) =>
              op.kind == OnboardingOpKind.status && op.light == light,
        );
    await _toAgents(tester, IsolationLevel.namespaces);
    await _tap(tester, _key('onboarding-agent-alpha-use'));
    final int fullBefore = reads(light: false).length;
    await _tap(tester, _primary);
    // Das Betreten des vierten Bildschirms liest die volle Form.
    expect(reads(light: false).length, fullBefore + 1);
    expect(reads(light: true), isEmpty);
    await _poll(tester);
    await _poll(tester);
    await _poll(tester);
    expect(reads(light: true).length, 3);
    expect(reads(light: false).length, fullBefore + 1);
    expect(
      reads(light: true).map((OnboardingOp op) => op.level),
      everyElement(IsolationLevel.namespaces),
    );

    fake.finishAgentRun('alpha');
    await _poll(tester);
    // Die leichte Lesung sieht das Ende, die volle folgt sofort.
    expect(reads(light: true).length, 4);
    expect(reads(light: false).length, fullBefore + 2);
    expect(
      tester.widget<Text>(_key('onboarding-install-alpha-state')).data,
      isNot('Installing…'),
    );
    final int done = fake.onboardingCalls.length;
    await tester.pump(const Duration(seconds: 5));
    expect(fake.onboardingCalls.length, done, reason: 'no read without a run');
  });

  // Scheitert die volle Lesung nach dem Ende eines Laufs, gilt die leichte
  // Antwort: Der nächste Lauf startet trotzdem (GitHub #237, Review).
  //
  // Mutation proof: returning on a refusal of the full read (dropping the
  // light answer) never starts the install of beta and fails.
  testWidgets('a refused full read after a run keeps the light answer', (
    WidgetTester tester,
  ) async {
    final _FullRefusedFake fake = _FullRefusedFake()
      ..onboardingFinished = null
      ..agentsStatus = _twoAgents();
    await _pump(tester, fake);
    await _toAgents(tester, IsolationLevel.namespaces);
    await _tap(tester, _key('onboarding-agent-alpha-use'));
    await _tap(tester, _key('onboarding-agent-beta-use'));
    await _tap(tester, _primary);
    await _poll(tester);
    expect(_outgoing(fake).map((AgentsOp op) => op.agent), <String>['alpha']);
    fake.refuseFull = true;
    fake.finishAgentRun('alpha');
    await _poll(tester);
    expect(fake.refusedFull, 1);
    expect(
      _outgoing(fake).map((AgentsOp op) => '${op.kind.name}:${op.agent}'),
      <String>['install:alpha', 'install:beta'],
    );
    expect(
      tester.widget<Text>(_key('onboarding-install-alpha-state')).data,
      isNot('Installing…'),
    );
  });

  group('review round 1', () {
    testWidgets('no level starts: a calm line and a way to the start window', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient fake = _fresh()
        ..sandboxBackendList = const SandboxBackendList(
          minIsolation: IsolationLevel.policy,
          backends: <SandboxBackendInfo>[
            SandboxBackendInfo(
              name: 'namespaces-backend',
              isolation: IsolationLevel.namespaces,
              available: false,
              selected: true,
            ),
            SandboxBackendInfo(
              name: 'kernel-backend',
              isolation: IsolationLevel.kernel,
              available: false,
            ),
          ],
        );
      final ConfigValues config = fake.configValues;
      await _pump(tester, fake);
      // „Überspringen" weist der Dienst ab: kein Level startet.
      await _tap(tester, _key('onboarding-skip'));
      expect(_key('onboarding-isolation-cards'), findsOneWidget);
      expect(_key('onboarding-refusal'), findsOneWidget);
      // Zurück und neu: ohne Abweisung sagt die ruhige Zeile, warum.
      await _tap(tester, _key('onboarding-back'));
      await _tap(tester, _primary);
      expect(_key('onboarding-isolation-none'), findsOneWidget);
      expect(
        tester.widget<HButton>(_primary).onPressed,
        isNull,
        reason: 'no level can be chosen',
      );
      await _tap(tester, _key('onboarding-continue-without'));
      expect(_welcome, findsNothing);
      expect(_startWindow, findsOneWidget);
      expect(fake.onboardingFinished, isNull);
      expect(identical(fake.configValues, config), isTrue);
      expect(find.textContaining('SANDBOX_056'), findsNothing);
      expect(
        fake.onboardingCalls.where(
          (OnboardingOp op) => op.kind == OnboardingOpKind.finish,
        ),
        hasLength(1),
        reason: 'only the refused Skip sent finish',
      );

      // Der nächste Start der Anwendung zeigt die Strecke wieder.
      await tester.pumpWidget(const SizedBox.shrink());
      await _pump(tester, fake);
      expect(_welcome, findsOneWidget);
    });

    testWidgets('a lost answer of install is no failure; a reconnect goes on', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient fake = _fresh();
      await _pump(
        tester,
        fake,
        overrides: <Override>[
          linkLiveProvider.overrideWith((Ref ref) => ref.watch(_linkProvider)),
        ],
      );
      final ProviderContainer container = ProviderScope.containerOf(
        tester.element(_welcome),
      );
      await _toAgents(tester, IsolationLevel.namespaces);
      await _tap(tester, _key('onboarding-agent-alpha-use'));
      fake.agentsRefusals[AgentsOpKind.install] = const Diagnostic(
        code: 'DAEMON_001',
        severity: Severity.error,
        why: 'no daemon answers on the socket',
      );
      await _tap(tester, _primary);
      await _poll(tester);
      expect(
        tester.widget<Text>(_key('onboarding-install-alpha-state')).data,
        isNot(contains('failed')),
      );
      expect(_key('onboarding-install-alpha-cause'), findsNothing);
      expect(find.textContaining('no daemon answers'), findsNothing);

      container.read(_linkProvider.notifier).set(live: false);
      await tester.pumpAndSettle();
      container.read(_linkProvider.notifier).set(live: true);
      await tester.pumpAndSettle();
      await _poll(tester);
      expect(
        tester.widget<Text>(_key('onboarding-install-alpha-state')).data,
        'Installing…',
      );
      fake.finishAgentRun('alpha');
      await _poll(tester);
      expect(_key('onboarding-install-alpha-cause'), findsNothing);
    });

    testWidgets('Later on a running sign-in lets the next one start', (
      WidgetTester tester,
    ) async {
      AgentDepot codeAgent(String id, String name) => FakeAgents.fakeAgent(
        id,
        name,
        depotSupported: true,
        source: AgentSource.depot,
        version: '1.0.0',
        capabilities: const AgentCapabilities(
          loginFlow: AgentLoginFlow.pastedCode,
          isolatedInstall: true,
        ),
      );
      final FakeDaemonClient fake = FakeDaemonClient()
        ..onboardingFinished = null
        ..agentsStatus = AgentsStatus(
          agents: <AgentDepot>[
            codeAgent('beta', 'Beta'),
            codeAgent('gamma', 'Gamma'),
          ],
        );
      await _pump(tester, fake);
      await _tap(tester, _primary);
      await _tap(tester, _key('onboarding-isolation-namespaces'));
      await _tap(tester, _primary);
      await _tap(tester, _primary);
      await _poll(tester);
      expect(
        _outgoing(fake).map((AgentsOp op) => '${op.kind.name}:${op.agent}'),
        <String>['login:beta'],
      );
      await _tap(tester, _key('onboarding-install-beta-later'));
      await _poll(tester);
      // „Später" bricht den Lauf von Beta ab (GitHub #236); Gamma wartet
      // nicht auf ihn.
      expect(
        fake.agentsCalls
            .where((AgentsOp op) => op.kind == AgentsOpKind.cancel)
            .map((AgentsOp op) => op.agent),
        <String>['beta'],
      );
      expect(
        _outgoing(fake).map((AgentsOp op) => '${op.kind.name}:${op.agent}'),
        <String>['login:beta', 'login:gamma'],
      );
      expect(tester.widget<HButton>(_primary).onPressed, isNull);
      await _tap(tester, _key('onboarding-install-gamma-later'));
      expect(tester.widget<HButton>(_primary).onPressed, isNotNull);
    });

    testWidgets('a device code shows in its row, and Later cancels the run', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient fake = FakeDaemonClient()
        ..onboardingFinished = null
        ..agentsStatus = AgentsStatus(
          agents: <AgentDepot>[
            FakeAgents.fakeAgent(
              'delta',
              'Delta',
              depotSupported: true,
              source: AgentSource.depot,
              version: '1.0.0',
              capabilities: const AgentCapabilities(
                loginFlow: AgentLoginFlow.deviceCode,
                isolatedInstall: true,
              ),
            ),
          ],
        );
      await _pump(tester, fake);
      await _tap(tester, _primary);
      await _tap(tester, _key('onboarding-isolation-namespaces'));
      await _tap(tester, _primary);
      await _tap(tester, _primary);
      expect(_outgoing(fake).single.kind, AgentsOpKind.login);
      final AgentDepot delta = fake.agentsStatus.agents.single;
      fake.agentsStatus = AgentsStatus(
        agents: <AgentDepot>[
          FakeAgents.fakeAgent(
            'delta',
            'Delta',
            depotSupported: true,
            source: AgentSource.depot,
            version: '1.0.0',
            capabilities: delta.capabilities,
            maintenance: AgentMaintenance(
              sandboxId: delta.maintenance!.sandboxId,
              task: AgentRunTask.login,
              state: AgentRunState.running,
              deviceCode: const AgentDeviceCode(
                code: 'WXYZ-1234',
                address: AgentLoginUrl(
                  url: 'https://sign-in.example.com/device',
                  openable: true,
                ),
              ),
            ),
          ),
        ],
      );
      await _poll(tester);
      expect(
        tester.widget<Text>(_key('onboarding-install-delta-device-code')).data,
        'WXYZ-1234',
      );

      // GitHub #236: „Später" bricht den laufenden Lauf im Hintergrunddienst
      // ab; die Zeile bleibt zurückgestellt, und kein Befund steht an ihr.
      await _tap(tester, _key('onboarding-install-delta-later'));
      expect(
        fake.agentsCalls
            .where((AgentsOp op) => op.kind == AgentsOpKind.cancel)
            .map((AgentsOp op) => op.agent),
        <String>['delta'],
      );
      expect(
        fake.agentsStatus.of('delta')?.maintenance?.state,
        AgentRunState.cancelled,
      );
      await _poll(tester);
      expect(
        tester.widget<Text>(_key('onboarding-install-delta-state')).data,
        'Sign-in put off',
      );
      expect(_key('onboarding-install-delta-device-code'), findsNothing);
      expect(_key('onboarding-install-delta-cause'), findsNothing);
      expect(tester.widget<HButton>(_primary).onPressed, isNotNull);
      // Ein zweites „Später" gibt es nicht: Die Zeile hat keinen Lauf mehr.
      expect(_key('onboarding-install-delta-later'), findsNothing);
    });

    // GitHub #307. Mutationsbeweis: ohne `installed` in `retry` geht nach
    // dem gescheiterten Lauf eine Installation hinaus.
    testWidgets('Try again on an installed agent that does not start looks '
        'again and installs nothing', (WidgetTester tester) async {
      final _OldNodeFake fake = _OldNodeFake()
        ..onboardingFinished = null
        ..agentsStatus = _twoAgents();
      await _pump(tester, fake);
      await _toAgents(tester, IsolationLevel.namespaces);
      await _tap(tester, _key('onboarding-agent-beta-use'));
      await _tap(tester, _primary);
      fake.finishAgentRun('beta', failure: _tooOld);
      fake.cannotStart = _tooOld;
      await _poll(tester);
      final int sent = _outgoing(fake).length;
      final int read = fake.onboardingCalls.length;
      await _tap(tester, _key('onboarding-install-beta-retry'));
      await _poll(tester);
      expect(_outgoing(fake), hasLength(sent));
      expect(fake.onboardingCalls.length, greaterThan(read));
      expect(
        tester.widget<Text>(_key('onboarding-install-beta-state')).data,
        'Does not start',
      );
    });

    testWidgets('Try again while a read goes: one read at a time, one run', (
      WidgetTester tester,
    ) async {
      final _HeldFake fake = _HeldFake()
        ..onboardingFinished = null
        ..agentsStatus = _twoAgents();
      await _pump(tester, fake);
      final ProviderContainer container = ProviderScope.containerOf(
        tester.element(_welcome),
      );
      await _toAgents(tester, IsolationLevel.namespaces);
      await _tap(tester, _key('onboarding-agent-beta-use'));
      await _tap(tester, _primary);
      fake.finishAgentRun(
        'beta',
        failure: const Diagnostic(
          code: 'AGENT_009',
          severity: Severity.error,
          why: 'the download of Beta broke off',
        ),
      );
      await _poll(tester);
      expect(_key('onboarding-install-beta-retry'), findsOneWidget);
      // Eine Lesung hängt, „Erneut versuchen" kommt dazu.
      fake.hold = Completer<void>();
      container.read(onboardingControllerProvider.notifier).resume();
      await tester.pump();
      await tester.tap(_key('onboarding-install-beta-retry'));
      await tester.pump();
      fake.hold!.complete();
      fake.hold = null;
      await tester.pumpAndSettle();
      await _poll(tester);
      expect(
        _outgoing(fake).map((AgentsOp op) => '${op.kind.name}:${op.agent}'),
        <String>['install:beta', 'install:beta'],
      );
      // Nie zwei Lesungen nebeneinander.
      expect(fake.mostOpen, 1);
    });
  });
}

const Diagnostic _tooOld = Diagnostic(
  code: 'AGENT_024',
  severity: Severity.blocking,
  why: 'needs Node.js 22.19 or newer, and this computer has 20.19.2',
);

/// A fake that says of "beta" that its installed copy does not start.
class _OldNodeFake extends FakeDaemonClient {
  Diagnostic? cannotStart;

  @override
  Future<OnboardingStatus?> onboarding(OnboardingOp op) async {
    final OnboardingStatus? status = await super.onboarding(op);
    return status == null || cannotStart == null
        ? status
        : OnboardingStatus(
            backends: status.backends,
            recommended: status.recommended,
            finished: status.finished,
            agentUpdates: status.agentUpdates,
            agents: <OnboardingAgentState>[
              for (final OnboardingAgentState agent in status.agents)
                if (agent.agent == 'beta')
                  OnboardingAgentState(
                    agent: agent.agent,
                    displayName: agent.displayName,
                    presence: AgentPresence.depot,
                    loginFlow: agent.loginFlow,
                    maintenance: agent.maintenance,
                    cannotStart: cannotStart,
                  )
                else
                  agent,
            ],
          );
  }
}

/// A fake whose reads of `Onboarding(status)` wait for [hold], and that
/// counts how many reads were open at once.
class _HeldFake extends FakeDaemonClient {
  Completer<void>? hold;
  int _open = 0;
  int mostOpen = 0;

  @override
  Future<OnboardingStatus?> onboarding(OnboardingOp op) async {
    if (op.kind != OnboardingOpKind.status) {
      return super.onboarding(op);
    }
    _open++;
    mostOpen = mostOpen > _open ? mostOpen : _open;
    try {
      final Completer<void>? wait = hold;
      if (wait != null) {
        await wait.future;
      }
      return await super.onboarding(op);
    } finally {
      _open--;
    }
  }
}

/// A fake that refuses every full read of `Onboarding(status)` while
/// [refuseFull] is set, and counts the refusals.
class _FullRefusedFake extends FakeDaemonClient {
  bool refuseFull = false;
  int refusedFull = 0;

  @override
  Future<OnboardingStatus?> onboarding(OnboardingOp op) async {
    if (refuseFull && op.kind == OnboardingOpKind.status && !op.light) {
      refusedFull++;
      throw const DaemonException(
        Diagnostic(
          code: 'IPC_001',
          severity: Severity.error,
          why: 'the full read broke off',
        ),
      );
    }
    return super.onboarding(op);
  }
}
