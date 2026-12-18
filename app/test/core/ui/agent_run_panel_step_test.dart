// Der Schritt eines laufenden Installations- oder Updatelaufs an der Karte
// der Einstellungen (GitHub #247): Ein bekannter Schritt steht in der
// Sprache der Oberfläche, ein unbekannter als englischer Satz des
// Hintergrunddiensts, und ein Dienst ohne Schritt (vor Minor 74) zeigt
// seine Zeile wie bisher.
//
// Mutationsbeweis: Zeigt `AgentRunProgressLine` immer `english`, steht auf
// Deutsch der englische Satz, und der erste Test ist rot.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/features/settings/widgets/agents/agent_card.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../goldens/support/golden_variants.dart';

const String _english =
    'Storing Claude Code 2.2.0 in the isolated installation';

AgentDepot _updating({AgentRunStep? step, String progress = _english}) =>
    FakeAgents.fakeAgent(
      'claude',
      'Claude Code',
      depotSupported: true,
      source: AgentSource.depot,
      version: '2.1.0',
      maintenance: AgentMaintenance(
        sandboxId: 'maint-claude-update',
        task: AgentRunTask.update,
        state: AgentRunState.running,
        progress: progress,
        step: step,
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

String _line(WidgetTester tester) =>
    tester
        .widget<Text>(
          find.byKey(const ValueKey<String>('agent-run-progress-claude')),
        )
        .data ??
    '';

void main() {
  final AppLocalizations de = lookupAppLocalizations(const Locale('de'));

  testWidgets('a known step in German shows only German', (
    WidgetTester tester,
  ) async {
    await _pump(
      tester,
      _updating(
        step: const AgentRunStep(
          key: 'store_version',
          values: <String, String>{'agent': 'Claude Code', 'version': '2.2.0'},
        ),
      ),
    );
    expect(_line(tester), de.agentRunStepStoreVersion('Claude Code', '2.2.0'));
    expect(find.textContaining('Storing'), findsNothing);
  });

  testWidgets('an unknown step shows the English line', (
    WidgetTester tester,
  ) async {
    await _pump(
      tester,
      _updating(
        step: const AgentRunStep(
          key: 'ask_mirror',
          values: <String, String>{'agent': 'Claude Code'},
        ),
        progress: 'Asking the mirror of Claude Code',
      ),
    );
    expect(_line(tester), 'Asking the mirror of Claude Code');
  });

  testWidgets('a background service without a step shows its line', (
    WidgetTester tester,
  ) async {
    await _pump(tester, _updating(progress: 'Downloading 18 of 42 MB'));
    expect(_line(tester), 'Downloading 18 of 42 MB');
  });
}
