/// The category Agent: which coding agent a new session starts (HUM-274,
/// HUM-404).
library;

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/cloud_inference_provider.dart';
import '../../../core/ui/cloud_inference_tag.dart';
import '../../../core/ui/ui.dart';
import '../registry/settings_registry.dart';
import '../widgets/servers/server_picker.dart';
import '../widgets/setting_controls.dart';
import '../widgets/setting_row.dart';

/// `agent.adapter`. Welche Agenten es gibt und wie sie heißen, sagt nur der
/// Daemon: die Wahl seines Katalogs, die er aus den Beschreibungen seiner
/// Adapter ableitet (GitHub #198). Die Zeile kennt keinen Agenten beim
/// Namen; ein neuer Agent im Daemon steht ohne Änderung hier.
///
/// Die Wahl ist ein Knopf mit Menü wie die der Modellserver
/// ([ServerPicker]): Bei fünf und mehr Agenten passte eine Segmentreihe
/// nicht mehr in die Zeile eines kleinen Fensters.
///
/// Geht die Inferenz des gewählten Agenten an einen Anbieter außerhalb
/// dieses Rechners, steht darunter einmal der Hinweis darauf (HUM-516); ob
/// das so ist, sagt der Plan des Daemons.
class AgentRow extends ConsumerWidget {
  /// Creates the row for [config].
  const AgentRow({required this.config, super.key});

  /// The configuration as `GetConfig` answered.
  final ConfigValues config;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final CloudInference? cloud = ref
        .watch(plannedCloudInferenceProvider)
        .value;
    final Widget row = _row(context, ref);
    if (cloud == null) {
      return row;
    }
    final HTokens tokens = HTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        row,
        Padding(
          padding: EdgeInsets.fromLTRB(
            SettingRowGrid.inset,
            tokens.spacing.x1,
            SettingRowGrid.inset,
            tokens.spacing.x3,
          ),
          child: CloudInferenceNote(cloud: cloud),
        ),
      ],
    );
  }

  Widget _row(BuildContext context, WidgetRef ref) {
    final SettingsCatalogEntry? entry = SettingsView.of(
      context,
      ref,
    ).catalog.entry(FormKeys.agentAdapter);
    final List<SettingsChoice> choices =
        entry?.choices ?? const <SettingsChoice>[];
    // Ungesetzt gilt die Vorgabe des Schemas: der erste Agent im Register
    // des Daemons, die erste Wahl seines Katalogs.
    final String written = config.agentAdapter;
    final String selected = written.isEmpty && choices.isNotEmpty
        ? choices.first.value
        : written;
    return SettingRow(
      settingId: FormKeys.agentAdapter,
      refusalKey: const Key('settings-agent-refusal'),
      // Bis der Katalog da ist, Name und Hilfe ohne Wahl.
      child: choices.isEmpty
          ? const SizedBox.shrink()
          : ServerPicker(
              key: const Key('settings-agent'),
              value: selected,
              options: <ServerPickerOption>[
                for (final SettingsChoice choice in choices)
                  ServerPickerOption(value: choice.value, label: choice.title),
              ],
              semanticsLabel: entry?.title ?? '',
              font: ServerPickerFont.ui,
              onSelected: (String adapter) =>
                  writeSetting(context, FormKeys.agentAdapter, adapter),
            ),
    );
  }
}
