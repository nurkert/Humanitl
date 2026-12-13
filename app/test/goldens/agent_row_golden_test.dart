// Goldens der Zeile `agent.adapter` (GitHub #198), in den vier Varianten aus
// `support/golden_variants.dart`: die Wahl als Knopf mit Menü über die Wahl
// des Katalogs, mit den Namen, die der Daemon gibt. Einmal geschlossen mit
// einem gewählten Agenten, einmal mit offenem Menü und einem sechsten
// Agenten, den nur der Katalog des Fakes nennt.
//
// Erneuern mit `make goldens-update`.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/features/settings/categories/agent_category.dart';

import 'support/golden_variants.dart';

/// The configuration with `agent.adapter` set to [agent].
ConfigValues _config(String agent) => ConfigValues(
  values: <String, Object?>{
    'agent': <String, Object?>{'adapter': agent},
  },
);

/// A fake whose catalog names a sixth agent behind the five of the record.
FakeDaemonClient _sixAgents() =>
    FakeDaemonClient(script: const <ScriptedEvent>[])
      ..agentChoices = const <SettingsChoice>[
        SettingsChoice(value: 'opencode', title: 'OpenCode'),
        SettingsChoice(value: 'pi', title: 'pi'),
        SettingsChoice(value: 'claude', title: 'Claude Code'),
        SettingsChoice(value: 'codex', title: 'Codex'),
        SettingsChoice(value: 'agy', title: 'Antigravity CLI'),
        SettingsChoice(value: 'sixth', title: 'Sixth Agent'),
      ];

Widget _row(GoldenVariant variant, FakeDaemonClient client, String agent) =>
    goldenFrame(
      variant: variant,
      padding: const EdgeInsets.all(12),
      overrides: <Override>[daemonClientProvider.overrideWithValue(client)],
      child: Align(
        alignment: Alignment.topCenter,
        child: AgentRow(config: _config(agent)),
      ),
    );

Future<void> _openMenu(WidgetTester tester) async {
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const Key('settings-agent')));
  await tester.pumpAndSettle();
}

void main() {
  // Je ein Aufruf mit dem Namen als Literal: `golden_variants_complete_test`
  // liest die Namen aus dem Quelltext.
  goldenVariants(
    'settings_agent_row',
    constraints: const BoxConstraints.tightFor(width: 720, height: 160),
    builder: (GoldenVariant variant) => _row(
      variant,
      FakeDaemonClient(script: const <ScriptedEvent>[]),
      'claude',
    ),
  );

  goldenVariants(
    'settings_agent_row_menu',
    constraints: const BoxConstraints.tightFor(width: 720, height: 420),
    pumpBeforeTest: _openMenu,
    builder: (GoldenVariant variant) => _row(variant, _sixAgents(), 'sixth'),
  );
}
