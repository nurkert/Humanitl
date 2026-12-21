// Die Ablehnung eines eingefügten Codes an der Karte der Einstellungen
// (GitHub #268): Grund und nächster Schritt in der Sprache der Oberfläche,
// nie die Zeile des Agenten; ein Grund, den dieser Build nicht kennt, sagt,
// dass der Agent den Code nicht nahm. Eine Anmeldung ohne Ablehnung zeigt
// keine Zeile.
//
// Mutationsbeweis: Lässt `AgentRunPanel` die Zeile weg, ist der erste Test
// rot; nimmt `agentSignInRejectionText` für jeden Grund denselben Satz, ist
// der zweite rot.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/features/settings/widgets/agents/agent_card.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../goldens/support/golden_variants.dart';

AgentDepot _signingIn(AgentSignInRejection? rejection) => FakeAgents.fakeAgent(
  'claude',
  'Claude Code',
  depotSupported: true,
  source: AgentSource.depot,
  version: '2.1.0',
  maintenance: AgentMaintenance(
    sandboxId: 'maint-claude-login',
    task: AgentRunTask.login,
    state: AgentRunState.running,
    signInRejection: rejection,
  ),
);

Future<void> _pump(WidgetTester tester, AgentDepot entry) async {
  tester.view
    ..physicalSize = const Size(900, 700)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    goldenFrame(
      variant: GoldenVariant.darkDe,
      overrides: <Override>[
        daemonClientProvider.overrideWithValue(FakeDaemonClient.empty()),
      ],
      child: AgentCard(entry: entry, config: ConfigValues.empty),
    ),
  );
  await tester.pumpAndSettle();
}

final Finder _line = find.byKey(
  const ValueKey<String>('agent-run-rejected-claude'),
);

String _text(WidgetTester tester) => tester.widget<Text>(_line).data ?? '';

void main() {
  final AppLocalizations de = lookupAppLocalizations(const Locale('de'));

  testWidgets('a code not accepted: reason and next step in German', (
    WidgetTester tester,
  ) async {
    await _pump(
      tester,
      _signingIn(
        const AgentSignInRejection(
          reason: AgentRejectionReason.notAccepted,
          next: AgentRejectionNext.newSignIn,
          count: 1,
        ),
      ),
    );
    expect(
      _text(tester),
      '${de.agentSignInRejectedNotAccepted} ${de.agentSignInRejectedNewSignIn}',
    );
  });

  testWidgets('an incomplete code: paste the whole code again', (
    WidgetTester tester,
  ) async {
    await _pump(
      tester,
      _signingIn(
        const AgentSignInRejection(
          reason: AgentRejectionReason.incomplete,
          next: AgentRejectionNext.pasteAgain,
          count: 1,
        ),
      ),
    );
    expect(
      _text(tester),
      '${de.agentSignInRejectedIncomplete} ${de.agentSignInRejectedPasteAgain}',
    );
  });

  testWidgets('a reason this build does not know', (WidgetTester tester) async {
    await _pump(
      tester,
      _signingIn(
        const AgentSignInRejection(
          reason: AgentRejectionReason.unknown,
          next: AgentRejectionNext.newSignIn,
          count: 2,
        ),
      ),
    );
    expect(
      _text(tester),
      '${de.agentSignInRejectedUnknown('Claude Code')} '
      '${de.agentSignInRejectedNewSignIn}',
    );
  });

  testWidgets('a sign-in without a rejection shows no line', (
    WidgetTester tester,
  ) async {
    await _pump(tester, _signingIn(null));
    expect(_line, findsNothing);
  });
}
