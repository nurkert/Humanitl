// Die Anmeldung mit einem Code aus dem Browser im Erstlauf (GitHub #264):
// Der Code geht in das Terminal des Anmeldelaufs, Enter als eigener
// Schreibvorgang; danach prüft die Zeile, bis der Agent angemeldet ist oder
// sein Lauf endete. Kein Code verschwindet ohne ein Wort: Ein beendeter Lauf
// zeigt die Zeile als beendet mit „Sign in again", eine abgelehnte Übergabe
// steht unter dem Feld, das den Code behält.

import 'dart:async';
import 'dart:convert';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/agents/login_url_opener.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/features/onboarding/onboarding_controller.dart';
import 'package:humanitl/features/onboarding/onboarding_session.dart';
import 'package:humanitl/features/onboarding/onboarding_view.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../harness/app_harness.dart';

Finder _key(String key) => find.byKey(ValueKey<String>(key));

final AppLocalizations _en = lookupAppLocalizations(const Locale('en'));

final Finder _primary = _key('onboarding-primary');
final Finder _input = _key('onboarding-install-beta-input');
final Finder _submit = _key('onboarding-install-beta-submit');

/// A code as long as a real one (76 characters with `#`): a short code
/// passes even when the line and Enter go out as one chunk (GitHub #264).
const String _longCode =
    'Ab3dEf6hIj9kLm2nOp5qRs8tUv1wXy4zAb7dEf0hIj3kLm6nOp9q#Rs2tUv5wXy8zAb1dEf4hIj7';

const AgentCapabilities _pasted = AgentCapabilities(
  loginFlow: AgentLoginFlow.pastedCode,
  isolatedInstall: true,
);

/// Beta, installed in isolation and not signed in, with [maintenance] as
/// its last run.
AgentDepot _beta({AgentMaintenance? maintenance, bool loggedIn = false}) =>
    FakeAgents.fakeAgent(
      'beta',
      'Beta',
      depotSupported: true,
      source: AgentSource.depot,
      version: '1.0.0',
      loggedIn: loggedIn,
      maintenance: maintenance,
      capabilities: _pasted,
    );

/// A fake that records what reaches a terminal, and that can refuse the
/// writer or end the terminal at once.
class _SignInFake extends FakeDaemonClient {
  final List<TerminalCommand> commands = <TerminalCommand>[];

  /// Answers the attach with this finding instead of the terminal.
  Diagnostic? refuse;

  /// Ends the terminal at once: the run is gone.
  bool gone = false;

  @override
  Stream<TerminalFrame> terminal(Stream<TerminalCommand> input) {
    final Stream<TerminalCommand> recorded = input.map((
      TerminalCommand command,
    ) {
      commands.add(command);
      return command;
    });
    final Diagnostic? finding = refuse;
    if (finding != null || gone) {
      final StreamController<TerminalFrame> out =
          StreamController<TerminalFrame>();
      recorded.listen((TerminalCommand command) {
        if (command is TerminalOpen) {
          if (finding != null) {
            out.add(TerminalFinding(finding));
          }
          unawaited(out.close());
        }
      });
      return out.stream;
    }
    return super.terminal(recorded);
  }

  /// The keys that reached a terminal, one entry per write.
  List<String> get keys => <String>[
    for (final TerminalKeys keys in commands.whereType<TerminalKeys>())
      utf8.decode(keys.bytes),
  ];

  /// Ends the sign-in run of Beta without a stored sign-in.
  void endWithoutLogin() {
    agentsStatus = AgentsStatus(
      agents: <AgentDepot>[
        _beta(
          maintenance: AgentMaintenance(
            sandboxId: agentsStatus.of('beta')!.maintenance!.sandboxId,
            task: AgentRunTask.login,
            state: AgentRunState.done,
          ),
        ),
      ],
    );
  }
}

_SignInFake _fake({AgentMaintenance? before}) => _SignInFake()
  ..onboardingFinished = null
  ..agentsStatus = AgentsStatus(
    agents: <AgentDepot>[_beta(maintenance: before)],
  );

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

Future<void> _poll(WidgetTester tester) async {
  await tester.pump(onboardingPollInterval);
  await tester.pumpAndSettle();
}

String _state(WidgetTester tester) =>
    tester.widget<Text>(_key('onboarding-install-beta-state')).data!;

Iterable<AgentsOp> _logins(FakeDaemonClient fake) =>
    fake.agentsCalls.where((AgentsOp op) => op.kind == AgentsOpKind.login);

/// The flow up to the open sign-in of Beta.
Future<ProviderContainer> _toSignIn(
  WidgetTester tester,
  _SignInFake fake,
) async {
  await pumpApp(
    tester,
    client: fake,
    startWindow: true,
    overrides: <Override>[
      loginUrlOpenerProvider.overrideWithValue((String url) async => true),
    ],
  );
  await tester.pumpAndSettle();
  final ProviderContainer container = ProviderScope.containerOf(
    tester.element(_primary),
  );
  await _tap(tester, _primary);
  await _tap(tester, _key('onboarding-isolation-namespaces'));
  await _tap(tester, _primary);
  await _tap(tester, _primary);
  await _poll(tester);
  expect(_logins(fake), hasLength(1));
  expect(_state(tester), _en.onboardingRowSigningIn);
  expect(_input, findsOneWidget);
  return container;
}

/// Pastes [code] and presses "Sign in", with the pause before Enter.
Future<void> _paste(WidgetTester tester, String code) async {
  await tester.enterText(_input, code);
  await tester.ensureVisible(_submit);
  await tester.tap(_submit);
  await _handOver(tester);
}

/// Pumps through the pause before Enter and the leaving of the terminal.
Future<void> _handOver(WidgetTester tester) async {
  for (int i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
  await tester.pumpAndSettle();
}

String _fieldText(WidgetTester tester) => tester
    .widget<EditableText>(
      find.descendant(of: _input, matching: find.byType(EditableText)),
    )
    .controller
    .text;

void main() {
  testWidgets('the code, then Enter on its own; the row checks, then ready', (
    WidgetTester tester,
  ) async {
    final _SignInFake fake = _fake();
    await _toSignIn(tester, fake);
    await _paste(tester, '  $_longCode ');
    // Zwei Schreibvorgänge in dieser Reihenfolge, dann das Abmelden.
    expect(fake.keys, <String>[_longCode, '\r']);
    expect(fake.commands.last, isA<TerminalDetach>());
    // Die Zeile prüft, das Feld ist weg.
    expect(_state(tester), _en.onboardingRowChecking);
    expect(_key('onboarding-install-beta-checking'), findsOneWidget);
    expect(_input, findsNothing);
    await _poll(tester);
    expect(_state(tester), _en.onboardingRowChecking);

    fake.finishAgentRun('beta');
    await _poll(tester);
    expect(_state(tester), _en.onboardingRowReady);
  });

  testWidgets('a run that ends without a login: the reason and Try again', (
    WidgetTester tester,
  ) async {
    final _SignInFake fake = _fake();
    await _toSignIn(tester, fake);
    await _paste(tester, 'abc-123');
    expect(_state(tester), _en.onboardingRowChecking);

    fake.endWithoutLogin();
    await _poll(tester);
    expect(_state(tester), _en.onboardingRowSignInEnded);
    expect(
      tester
          .widget<Text>(_key('onboarding-install-beta-ended-withoutLogin'))
          .data,
      _en.onboardingSignInEndedWithoutLogin('Beta'),
    );
    // Kein neuer Lauf von selbst.
    await _poll(tester);
    expect(_logins(fake), hasLength(1));

    await _tap(tester, _key('onboarding-install-beta-sign-in-again'));
    expect(find.text(_en.onboardingRetry), findsNothing);
    expect(_logins(fake), hasLength(2));
    await _poll(tester);
    expect(_state(tester), _en.onboardingRowSigningIn);
    expect(_input, findsOneWidget);
  });

  testWidgets('no running run: the code is not dropped, the row says so', (
    WidgetTester tester,
  ) async {
    final _SignInFake fake = _fake();
    final ProviderContainer container = await _toSignIn(tester, fake);
    fake.endWithoutLogin();
    await _poll(tester);
    // Der Lauf endete, bevor ein Code kam.
    expect(_state(tester), _en.onboardingRowSignInEnded);
    expect(_key('onboarding-install-beta-ended-expired'), findsOneWidget);

    // Ein Code, der jetzt noch kommt, geht nirgendwohin, und das sagt die
    // Zeile, statt ihn still fallen zu lassen.
    final OnboardingController flow = container.read(
      onboardingControllerProvider.notifier,
    );
    final bool taken = await flow.submitSignIn('beta', 'abc-123');
    await tester.pumpAndSettle();
    expect(taken, isFalse);
    expect(fake.keys, isEmpty);
    final OnboardingSession session = container.read(
      onboardingControllerProvider,
    )!;
    final OnboardingAgent row = session.view.agents.single;
    expect(row.progress, OnboardingAgentProgress.signInEnded);
    expect(row.signInEnd, OnboardingSignInEnd.beforeCode);
    expect(
      tester
          .widget<Text>(_key('onboarding-install-beta-ended-beforeCode'))
          .data,
      _en.onboardingSignInEndedBeforeCode,
    );
    expect(
      find.descendant(
        of: _key('onboarding-install-beta-sign-in-again'),
        matching: find.text(_en.onboardingSignInAgain),
      ),
      findsOneWidget,
    );

    await _tap(tester, _key('onboarding-install-beta-sign-in-again'));
    expect(_logins(fake), hasLength(2));
  });

  testWidgets('a terminal that is gone keeps the code until the row ends', (
    WidgetTester tester,
  ) async {
    final _SignInFake fake = _fake();
    await _toSignIn(tester, fake);
    fake.gone = true;
    await _paste(tester, 'abc-123');
    // Die Lesung kam noch nicht: Das Feld behält den Code und sagt warum.
    expect(_fieldText(tester), 'abc-123');
    expect(_key('onboarding-install-beta-hand-over-cause'), findsOneWidget);
    expect(fake.keys, isEmpty);

    fake.endWithoutLogin();
    await _poll(tester);
    expect(_state(tester), _en.onboardingRowSignInEnded);
    expect(_key('onboarding-install-beta-ended-beforeCode'), findsOneWidget);
  });

  testWidgets('a refused hand-over stands under the field, the code stays', (
    WidgetTester tester,
  ) async {
    final _SignInFake fake = _fake()
      ..refuse = const Diagnostic(
        code: 'TERM_001',
        severity: Severity.error,
        why: 'this session already has a terminal client that writes',
      );
    await _toSignIn(tester, fake);
    await _paste(tester, 'abc-123');
    expect(_state(tester), _en.onboardingRowSigningIn);
    expect(_fieldText(tester), 'abc-123');
    expect(_key('onboarding-install-beta-hand-over-cause'), findsOneWidget);
    expect(fake.keys, isEmpty);

    // Der zweite Versuch geht durch; der Grund ist weg.
    fake.refuse = null;
    await tester.tap(_submit);
    await _handOver(tester);
    expect(fake.keys, <String>['abc-123', '\r']);
    expect(_state(tester), _en.onboardingRowChecking);
  });

  testWidgets('a code the agent does not take opens the field again', (
    WidgetTester tester,
  ) async {
    final _SignInFake fake = _fake();
    await _toSignIn(tester, fake);
    await _paste(tester, 'abc-12');
    // Lesungen aus anderem Anlass verkürzen die Frist nicht: Nur die
    // Abfragen im Sekundentakt zählen.
    final OnboardingController flow = ProviderScope.containerOf(
      tester.element(_primary),
    ).read(onboardingControllerProvider.notifier);
    for (int i = 0; i < signInCheckReads + 5; i++) {
      flow.resume();
      await tester.pump();
    }
    await tester.pumpAndSettle();
    expect(_state(tester), _en.onboardingRowChecking);
    // Eine Abfrage mehr oder weniger je nach Takt ist gleich.
    for (int i = 0; i < signInCheckReads ~/ 2; i++) {
      await _poll(tester);
    }
    expect(_state(tester), _en.onboardingRowChecking);
    for (int i = 0; i < signInCheckReads ~/ 2; i++) {
      await _poll(tester);
    }
    expect(_state(tester), _en.onboardingRowSigningIn);
    expect(
      tester.widget<Text>(_key('onboarding-install-beta-not-taken')).data,
      _en.onboardingSignInNotTaken('Beta'),
    );
    await _paste(tester, 'abc-123');
    expect(_state(tester), _en.onboardingRowChecking);
  });

  testWidgets('an ended sign-in of an earlier start offers every way on', (
    WidgetTester tester,
  ) async {
    // Der Lauf eines früheren Starts der App wurde abgebrochen: Die Zeile
    // steht nicht still auf „Installiert", sondern sagt es und bietet
    // „Erneut anmelden", „Später" und „Diesen Agenten auslassen"; sie hält
    // „Weiter" nicht auf.
    final _SignInFake fake = _fake(
      before: const AgentMaintenance(
        sandboxId: 'maint-beta-login',
        task: AgentRunTask.login,
        state: AgentRunState.cancelled,
      ),
    );
    await pumpApp(
      tester,
      client: fake,
      startWindow: true,
      overrides: <Override>[
        loginUrlOpenerProvider.overrideWithValue((String url) async => true),
      ],
    );
    await tester.pumpAndSettle();
    await _tap(tester, _primary);
    await _tap(tester, _key('onboarding-isolation-namespaces'));
    await _tap(tester, _primary);
    await _tap(tester, _primary);
    await _poll(tester);
    expect(_logins(fake), isEmpty);
    expect(_state(tester), _en.onboardingRowSignInEnded);
    expect(_key('onboarding-install-beta-ended-cancelled'), findsOneWidget);
    expect(_key('onboarding-install-beta-sign-in-again'), findsOneWidget);
    expect(_key('onboarding-install-beta-later'), findsOneWidget);
    expect(_key('onboarding-install-beta-skip'), findsOneWidget);
    expect(tester.widget<HButton>(_primary).onPressed, isNotNull);

    // „Erneut anmelden": Die Zeile wartet, bis der neue Lauf da ist, und
    // zeigt nie den alten als beendet.
    await tester.ensureVisible(_key('onboarding-install-beta-sign-in-again'));
    await tester.tap(_key('onboarding-install-beta-sign-in-again'));
    await tester.pump();
    expect(_key('onboarding-install-beta-ended-cancelled'), findsNothing);
    await tester.pumpAndSettle();
    expect(_logins(fake), hasLength(1));
    expect(_key('onboarding-install-beta-ended-cancelled'), findsNothing);
    await _poll(tester);
    expect(_state(tester), _en.onboardingRowSigningIn);
    expect(_input, findsOneWidget);
  });

  testWidgets('a cancelled sign-in: Later and Skip this agent on its row', (
    WidgetTester tester,
  ) async {
    final _SignInFake fake = _fake();
    await _toSignIn(tester, fake);
    // Abgebrochen außerhalb der Strecke, etwa mit `humanitl agents cancel`.
    fake.agentsStatus = AgentsStatus(
      agents: <AgentDepot>[
        _beta(
          maintenance: const AgentMaintenance(
            sandboxId: 'maint-beta-login',
            task: AgentRunTask.login,
            state: AgentRunState.cancelled,
          ),
        ),
      ],
    );
    await _poll(tester);
    expect(_state(tester), _en.onboardingRowSignInEnded);
    expect(tester.widget<HButton>(_primary).onPressed, isNotNull);
    await _tap(tester, _key('onboarding-install-beta-later'));
    expect(_state(tester), _en.onboardingRowSignInLater);
    expect(tester.widget<HButton>(_primary).onPressed, isNotNull);
  });

  testWidgets('Skip this agent on an ended sign-in leaves it out', (
    WidgetTester tester,
  ) async {
    final _SignInFake fake = _fake();
    await _toSignIn(tester, fake);
    fake.endWithoutLogin();
    await _poll(tester);
    await _tap(tester, _key('onboarding-install-beta-skip'));
    expect(_state(tester), _en.onboardingRowSkipped);
    await _poll(tester);
    expect(_logins(fake), hasLength(1));
    expect(tester.widget<HButton>(_primary).onPressed, isNotNull);
  });

  testWidgets('a read that drops the run before the code: no dead end', (
    WidgetTester tester,
  ) async {
    final _SignInFake fake = _fake();
    final ProviderContainer container = await _toSignIn(tester, fake);
    // Die Antwort nennt gar keinen Lauf mehr.
    fake.agentsStatus = AgentsStatus(agents: <AgentDepot>[_beta()]);
    await _poll(tester);
    final OnboardingController flow = container.read(
      onboardingControllerProvider.notifier,
    );
    expect(await flow.submitSignIn('beta', _longCode), isFalse);
    await tester.pumpAndSettle();
    expect(fake.keys, isEmpty);
    expect(_state(tester), _en.onboardingRowSignInEnded);
    expect(_key('onboarding-install-beta-ended-beforeCode'), findsOneWidget);
    expect(_key('onboarding-install-beta-sign-in-again'), findsOneWidget);
    expect(_key('onboarding-install-beta-later'), findsOneWidget);
    expect(_key('onboarding-install-beta-skip'), findsOneWidget);
    expect(tester.widget<HButton>(_primary).onPressed, isNotNull);

    await _tap(tester, _key('onboarding-install-beta-sign-in-again'));
    expect(_logins(fake), hasLength(2));
    await _poll(tester);
    expect(_state(tester), _en.onboardingRowSigningIn);
  });
}
