// Die Goldens aus HUM-054, je in vier Varianten (`golden_variants.dart`).
//
// Die Liste ist die eine Stelle, an der ein Name dieses Satzes steht.
// `goldenVariants` nimmt nur Namen von hier an, und
// `golden_variants_complete_test.dart` verlangt zu jedem Namen genau die vier
// Bilddateien. Ein neuer Name kommt also hierher und in seinen Test, und die
// Bilder entstehen mit `make goldens-update`.
//
// Gegenüber der Liste in `backlog/sprint-4.md` fehlen zwei Namen, deren
// Gegenstand es im MVP nicht gibt, und drei sind umbenannt:
//
//  - `action_bar_edited` fehlt: „Editierte Version senden" steht nicht in der
//    Aktionsleiste, sondern im Editor (HUM-047), und `editor_replaced_glow`
//    zeigt es.
//  - `settings_group_with_expert` und `settings_env_overridden` gehören zum
//    Formular aus dem Schema, das die zweite Umfangsentscheidung vom
//    2026-09-18 hinter das MVP verschoben hat. An ihrer Stelle stehen die
//    Zustände des handgebauten Overlays; `settings_search_results` gibt es
//    seit HUM-404 wieder, als Suche über das Register.
//
// Die Namen mit `states_` gehören zu HUM-058 und stehen in derselben Form;
// welche Zustände dort fehlen, weil HUM-054 sie schon festhält, sagt
// `states_golden_test.dart`.
library;

/// Jeder Golden-Name dieses Satzes, nach Widget-Familie.
const List<String> goldenNames = <String>[
  // queue_row_golden_test.dart
  'queue_row_held',
  'queue_row_held_findings',
  'queue_row_selected',
  'queue_row_hover',
  'queue_group_header',
  // request_card_golden_test.dart
  'request_card_json',
  'request_card_form',
  'request_card_binary',
  'request_card_large',
  'request_card_timed_out',
  // action_bar_golden_test.dart
  'action_bar_default',
  'action_bar_findings',
  'action_bar_hard_block',
  'action_bar_remember_open',
  // findings_pause_golden_test.dart
  'findings_pause',
  // editor_golden_test.dart
  'editor_split_findings',
  'editor_replaced_glow',
  'editor_mapping_open',
  'editor_json_invalid',
  // domain_panel_golden_test.dart
  'domain_known',
  'domain_unknown',
  // history_golden_test.dart
  'history_table',
  'history_detail_edited',
  // rules_golden_test.dart
  'rules_list',
  // isolation_golden_test.dart
  'isolation_panel_ok',
  'isolation_panel_failed',
  'isolation_ring_states',
  // audit_golden_test.dart
  'audit_status_ok',
  'audit_status_broken',
  // settings_golden_test.dart
  'settings_form',
  'settings_probe_result',
  'settings_refusal',
  'settings_category',
  'settings_search_results',
  'settings_search_empty',
  'settings_shortcuts',
  // setup_golden_test.dart
  'setup_checklist',
  'setup_firstrun',
  'setup_partial',
  'setup_cold_welcome',
  'setup_cold_failed',
  'setup_window_off',
  'setup_window_failed',
  'setup_window_blocked',
  // ui_gallery_golden_test.dart
  'tokens_palette',
  // states_golden_test.dart (HUM-058)
  'states_daemon_missing',
  'states_incompatible',
  'states_sandbox_failed',
  'states_tls_rejected',
  'states_websocket_card',
  // icon_rail_golden_test.dart (HUM-254)
  'icon_rail_collapsed',
  'icon_rail_expanded',
  // states_golden_test.dart (HUM-250)
  'states_recorder_failure',
  // settings_entry_golden_test.dart (HUM-275)
  'settings_entry',
  // llm_servers_golden_test.dart (HUM-289)
  'settings_servers',
  'settings_server_remove',
  'status_llm_switch',
  // attention_notice_golden_test.dart (HUM-276)
  'attention_notice_banner',
  // terminal_strip_golden_test.dart (HUM-315)
  'terminal_strip',
  // intercept_pause_golden_test.dart (HUM-407)
  'intercept_pill_on',
  'intercept_pill_paused',
  'intercept_pause_modal',
  // llm_servers_golden_test.dart (HUM-405)
  'settings_server_detail',
  'settings_server_new',
  'sandbox_server_confirm',
  // sandbox_backend_golden_test.dart (HUM-440)
  'settings_sandbox_backend',
  'sandbox_backend_choice',
  // sandbox_backend_golden_test.dart (HUM-502)
  'settings_sandbox_backend_checking',
  // egress_golden_test.dart (HUM-511)
  'settings_egress',
  'isolation_egress',
  // upstream_golden_test.dart (HUM-512)
  'settings_ask_mode_upstream',
  'settings_ask_mode_no_proxy',
  'isolation_ask_mode_upstream',
  // cloud_inference_golden_test.dart (HUM-516)
  'sandbox_header_cloud',
  'sandbox_cloud_tag_open',
  'sandbox_cloud_confirm',
  // agents_golden_test.dart (HUM-521)
  'settings_agents_cards',
  'settings_agents_runs',
  // agents_golden_test.dart (HUM-523)
  'settings_agents_encryption',
  // GitHub #199: the own key of an agent and where the key of a session comes
  // from.
  'settings_agents_own_keys',
  // agent_setup_golden_test.dart (GitHub #111)
  'start_agent_setup_inference_1000',
  'start_agent_setup_inference_1400',
  'start_agent_setup_install_1000',
  'start_agent_setup_update_1400',
  // agent_setup_golden_test.dart (GitHub #198)
  'start_agent_setup_signin_1000',
  // agent_row_golden_test.dart (GitHub #198)
  'settings_agent_row',
  'settings_agent_row_menu',
  // status_chips_golden_test.dart (GitHub #148)
  'status_chips_1280',
  'status_chips_800',
  'status_chips_tones_1280',
  // start_window_frozen_golden_test.dart (GitHub #149)
  'start_window_frozen',
  // start_fresh_machine_golden_test.dart (#189)
  'start_fresh_first_start_1000',
  'start_fresh_first_start_1400',
  'start_fresh_customize_1000',
  'start_fresh_customize_1400',
  'start_fresh_source_host_1000',
  'start_fresh_source_host_1400',
  'start_fresh_source_depot_1000',
  'start_fresh_source_depot_1400',
  'start_fresh_install_1000',
  'start_fresh_install_1400',
  'start_fresh_install_failed_1000',
  'start_fresh_install_failed_1400',
  // agents_golden_test.dart and agent_setup_golden_test.dart (GitHub #202):
  // the anchor of an install.
  'settings_agents_install_anchors',
  'start_agent_setup_install_vendor_script_1000',
  // agents_golden_test.dart (GitHub #203): a newer version and the
  // automatic update.
  'settings_agents_newer_version',
  'settings_agents_auto_updated',
  // isolation_cards_golden_test.dart (GitHub #156): the three isolation
  // level cards on the first-start screen and on the isolation tab.
  'isolation_cards_first_start',
  'isolation_cards_tab',
  // onboarding_golden_test.dart (GitHub #190): the five screens of the
  // first-run flow in every state of the specification, at 900x640, 1280x800
  // and 2560x1440, one size per layout of the stage (GitHub #274).
  'onboarding_welcome_900',
  'onboarding_welcome_1280',
  'onboarding_welcome_2560',
  'onboarding_isolation_linux_900',
  'onboarding_isolation_linux_1280',
  'onboarding_isolation_linux_2560',
  'onboarding_isolation_linux_kernel_900',
  'onboarding_isolation_linux_kernel_1280',
  'onboarding_isolation_linux_kernel_2560',
  'onboarding_isolation_macos_900',
  'onboarding_isolation_macos_1280',
  'onboarding_isolation_macos_2560',
  'onboarding_agents_none_found_900',
  'onboarding_agents_none_found_1280',
  'onboarding_agents_none_found_2560',
  'onboarding_agents_one_found_900',
  'onboarding_agents_one_found_1280',
  'onboarding_agents_one_found_2560',
  'onboarding_agents_macos_900',
  'onboarding_agents_macos_1280',
  'onboarding_agents_macos_2560',
  'onboarding_install_running_900',
  'onboarding_install_running_1280',
  'onboarding_install_running_2560',
  'onboarding_install_failed_900',
  'onboarding_install_failed_1280',
  'onboarding_install_failed_2560',
  'onboarding_install_interrupted_900',
  'onboarding_install_held_1280',
  'onboarding_install_node_900',
  'onboarding_install_node_1280',
  'onboarding_install_node_2560',
  'onboarding_install_sign_in_code_900',
  'onboarding_install_sign_in_code_1280',
  'onboarding_install_sign_in_code_2560',
  'onboarding_install_sign_in_device_900',
  'onboarding_install_sign_in_device_1280',
  'onboarding_install_sign_in_device_2560',
  'onboarding_install_sign_in_key_900',
  'onboarding_install_sign_in_key_1280',
  'onboarding_install_sign_in_key_2560',
  'onboarding_install_ready_900',
  'onboarding_install_ready_1280',
  'onboarding_install_ready_2560',
  'onboarding_ready_900',
  'onboarding_ready_1280',
  'onboarding_ready_2560',
  // GitHub #234: ein abgelehntes `finish` und der vierte Bildschirm, während
  // die Strecke den Zustand liest.
  'onboarding_isolation_refused_900',
  'onboarding_install_polling_900',
  // GitHub #229: der Fertig-Bildschirm mit einem ausgelassenen Agenten.
  'onboarding_ready_skipped_900',
  // GitHub #223: die Frage nach Updates der Agenten, frei und gesperrt.
  'onboarding_ready_updates_900',
  'onboarding_ready_updates_1280',
  'onboarding_ready_updates_2560',
  'onboarding_ready_updates_locked_900',
  // GitHub #248: die Fehlkarte der geführten Einrichtung, geschlossen und mit
  // geöffnetem „Details".
  'start_agent_setup_failure_card',
  'start_agent_setup_failure_card_details',
  // GitHub #247: der Schritt eines laufenden Laufs in der Sprache der
  // Oberfläche, im vierten Bildschirm und an der Karte der Einstellungen.
  'onboarding_install_step_900',
  'settings_agents_run_step',
  // GitHub #264: der vierte Bildschirm, während ein Code geprüft wird, und
  // mit Anmeldungen, die ohne Anmeldung endeten.
  'onboarding_install_checking_900',
  'onboarding_install_sign_in_ended_900',
  // GitHub #268: der vierte Bildschirm mit einem Code, den der Agent
  // ablehnte, mit Grund und nächstem Schritt.
  'onboarding_install_code_rejected_900',
  'onboarding_isolation_details_900',
  'onboarding_isolation_details_1280',
  'onboarding_ready_no_agent_900',
  'onboarding_ready_put_off_900',
  'onboarding_ready_held_900',
  'onboarding_ready_sign_ins_900',
  'onboarding_install_service_waiting_900',
  'onboarding_close_question_900',
  // GitHub #289: die Doctor-Liste mit zwei `ok`-Zeilen, die einen Hinweis
  // tragen, leise, ohne Knopf, neben einer Warnung mit ihrem.
  'setup_doctor_notice',
  // GitHub #327: das Startfenster mit einer laufenden Sitzung, deren
  // Anfragen warten, und dem Knopf in die Warteschlange.
  'start_window_held',
  // GitHub #319: der eigene Dialog für Ordner und Dateien, mit Vorschlägen,
  // beim Ergänzen, mit einem Fehler und beim Speichern, und der Hinweis
  // neben einem Dialog des Schreibtischs, der noch nicht geantwortet hat.
  'path_dialog_900',
  'path_dialog_1280',
  'path_dialog_completing_900',
  'path_dialog_error_1280',
  'path_dialog_save_900',
  'path_dialog_waiting_900',
  // GitHub #344: die leere Warteschlange ohne Session und mit einer, die
  // läuft.
  'intercept_empty',
  'intercept_empty_working',
  // GitHub #318: vier Bildschirme mit den Schriften der App statt mit Blöcken.
  'type_welcome',
  'type_start_window',
  'type_waiting_request',
  'type_diff',
];
