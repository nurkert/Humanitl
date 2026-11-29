/// Wo die Oberfläche welche RPC des Daemons bedient (ADR-018, HUM-078).
///
/// `cargo xtask docs` liest diese Datei als Text, nicht als Dart, und erzeugt
/// daraus die Spalte „UI" von `docs/reference/parity.md`. Das Format ist
/// deshalb streng: eine Zeile je RPC, genau `'Humanitl.<Rpc>': '<ort>',`,
/// Kommentare nur als eigene Zeile. Der Ort ist der Pfad der Datei unter
/// `app/lib/` ohne `.dart`, und die Datei muss es geben; ein verschobenes
/// Widget bricht den CI-Job `parity-check`, bis die Zeile nachgezogen ist.
///
/// Eine RPC ohne Zeile ist erlaubt und erscheint als Warnung und im Abschnitt
/// „UI-Lücken" der Tabelle: Die Oberfläche darf einen Sprint hinter der
/// Kommandozeile sein, nicht länger.
library;

/// RPC-Name (`Service.Methode`) → Ort in der Oberfläche.
const parity = <String, String>{
  // Eine Karte je Agent: Quelle, Installieren, Anmelden, Konfigurieren
  // (HUM-521).
  'Humanitl.Agents': 'features/settings/categories/agents_category',
  'Humanitl.Audit': 'features/audit/audit_screen',
  'Humanitl.Decide': 'features/intercept/widgets/action_bar',
  'Humanitl.DiscoverLlm': 'features/setup/widgets/llm_discover_sheet',
  'Humanitl.Doctor': 'features/setup/widgets/doctor_list',
  // "+ Shell" über dem Terminal der Sandbox (HUM-314).
  'Humanitl.Exec': 'features/sandbox/widgets/terminal_tabs',
  'Humanitl.GetBody': 'features/history/history_detail',
  'Humanitl.GetConfig': 'features/settings/settings_panel',
  'Humanitl.GetFlow': 'features/history/history_detail',
  'Humanitl.GetInfo': 'features/shell/connection_gate',
  // The header pill and the question before a pause (HUM-407).
  'Humanitl.Intercept': 'features/shell/widgets/intercept_pill',
  'Humanitl.ListFlows': 'features/history/history_screen',
  'Humanitl.LlmKey': 'features/settings/widgets/servers/server_detail',
  // Karten, Detailansicht und „Wer nutzt welchen Server“ (HUM-405).
  'Humanitl.LlmServers': 'features/settings/categories/models_category',
  'Humanitl.ProbeLlm': 'features/setup/widgets/llm_check',
  'Humanitl.Rules': 'features/rules/rules_screen',
  'Humanitl.Sandbox': 'features/sandbox/sandbox_screen',
  // Die Knöpfe unter einem Befund, die einen Wert in `config.toml` setzen.
  'Humanitl.SetConfig': 'core/ui/fix_control',
  // Die Chipreihe über der Session (#148, ADR-0026 Punkt 2).
  'Humanitl.Sessions': 'features/shell/widgets/status_chips',
  'Humanitl.Subscribe': 'features/intercept/widgets/queue_pane',
  'Humanitl.Terminal': 'features/sandbox/widgets/terminal_pane',
  // The notice "Humanitl X is available" with its Update button (HUM-382).
  'Humanitl.Update': 'features/shell/widgets/update_notice',
};
