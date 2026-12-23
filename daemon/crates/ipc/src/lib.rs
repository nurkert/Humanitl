//! gRPC-Server und Abbildung zwischen Protobuf und Kern-Typen. Einzige Crate mit Protobuf.
//!
//! Siehe `docs/ARCHITECTURE.md` für die Schichtung und `backlog/CONVENTIONS.md`
//! Abschnitt 3.1 für die erlaubten Abhängigkeiten dieser Crate.
//!
//! Der Vertrag selbst steht in `proto/humanitl/v1/`. Der Rust-Code dazu wird
//! bei jedem Build von `build.rs` erzeugt und liegt in `OUT_DIR`, nie im
//! Quellbaum; er ist niemals von Hand zu ändern. Wie man den Vertrag ändert,
//! steht in `docs/PROTOCOL.md`.
//!
//! Von Hand geschrieben ist der Rest:
//!
//! - [`convert`] mit der Abbildung zwischen Kern-Typen und Wire-Form; jede
//!   Übersetzung steht dort genau einmal,
//! - [`audit`] mit der `Audit`-RPC: Prüfung, Ende, Seiten und Export der
//!   Kette (HUM-156),
//! - [`auth`] mit dem Sitzungs-Token: erzeugen, ablegen, prüfen,
//! - [`domains`] mit dem Domain-Katalog am Ereignisstrom (HUM-031),
//! - [`server`] mit [`IpcServer`], dem Dienst des echten Daemons über
//!   Registry und Halte-Warteschlange (HUM-018),
//! - [`rules`] mit dem Regel-RPC über dem Regelspeicher des Proxys
//!   (HUM-027),
//! - [`sandbox`] mit der `Sandbox`-RPC: Einhängungen, Umgebung,
//!   Kommandozeile, Start und Stopp (HUM-040),
//! - [`terminal`] mit der `Terminal`-RPC: der Ausgabe der Sitzung am
//!   Pseudoterminal, gefiltert, mit einem Schreiber und beliebig vielen
//!   Lesern (HUM-042),
//! - [`summary`] mit dem, was ein Sandbox-Lauf im Projektverzeichnis
//!   hinterlassen hat: Schnappschuss davor, Schnappschuss danach, Fundscan
//!   dazwischen (HUM-043),
//! - [`client`] mit dem Gegenstück für CLI, Oberfläche und Tests,
//! - [`server_stub`] mit dem Port [`DaemonApi`] und dem tonic-Dienst darüber,
//! - [`fake`] mit einem Daemon, der statt eines Proxys eine aufgezeichnete
//!   Sitzung spielt (`humanitld --fake`, HUM-005),
//! - [`validate`] mit den Prüfungen, die für beide Dienste dieselben sind,
//! - [`config_rpc`] und [`llm_key`] mit dem Lesen und Schreiben der
//!   Einstellungen und des Zugangsschlüssels (HUM-069, HUM-140),
//! - [`status`] mit der `Sessions`-RPC: dem Stand jeder Sitzung als
//!   vollständiger Schnappschuss (GitHub #144).
//!
//! [`server`] und [`fake`] erfüllen denselben Vertrag (ADR-0003, ADR-0018);
//! ein Client soll den Unterschied nicht sehen können. Alles, was dafür an
//! einer Anfrage zu prüfen ist, bevor sie wirkt, steht in [`validate`] und
//! nirgends sonst; `tests/fake_parity.rs` fährt beide Dienste durch dieselbe
//! Tabelle von Anfragen und vergleicht gRPC-Code und Befund.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Major-Version des Vertrags. Ein Client mit kleinerer Major verweigert die
/// Verbindung (`Info.proto_major`).
pub const PROTO_MAJOR: u32 = 1;

/// Minor-Version des Vertrags. Steigt bei jeder additiven Änderung
/// (`Info.proto_minor`).
///
/// `80` seit `AgentConfigChange.unchecked`: Eine Datei eines
/// Konfigurationslaufs, die niemand nach Schlüsseln mit Befehlen durchsucht
/// hat, sagt es. `config_accept` nennt mit `config_proposal` die gezeigten
/// Änderungen und gilt nur für sie; `config_dir` nennt ihren Ordner, und die
/// Felder `*_omitted` zählen, was eine zu lange Liste auslässt;
/// `79` seit dem Agenten, der keine eigene Anmeldung braucht (GitHub
/// #320): `uses_model_server` und `uses_stored_key` in `AgentDepot` und
/// `OnboardingAgent`;
/// `78` seit den Stufen je Agent und Quelle (GitHub #321):
/// `OnboardingAgent.starts` sagt für `host` und `depot`, auf welchen Stufen
/// der Agent hier startet, und `OnboardingStatus.recommended` nennt `KERNEL`
/// nur noch, wenn ein Agent, der schon da ist, dort startet;
/// `77` seit der Länge eines verborgenen Werts (GitHub #312):
/// `Header.hidden_length` und `Header.hidden_unusual`; der Bericht des Doctors
/// kann die Zeile `recording` tragen;
/// `76` seit dem Ende der Isolationsstufe mit Containern (GitHub #297,
/// ADR-0031): Die Operationen `image_pull` und `cancel_image_pull`, ihre
/// Antworten, `MOUNT_MODE_IMAGE` und `SandboxBackend.runtimes` sind
/// entfallen, ihre Nummern `reserved`. Ein älterer Client bekommt auf die
/// beiden Operationen eine Momentaufnahme wie auf `status`, und
/// eine gespeicherte Wahl der Stufe ist aus jeder Ebene `SANDBOX_057`.
/// `OnboardingStatus.removed_level` trägt diesen Befund, und ohne
/// `Finish.level_chosen` ersetzt `finish` die Stufe nicht. In derselben
/// Minor nennt `OnboardingAgent.cannot_start`, warum eine isoliert
/// installierte Fassung hier nicht startet (GitHub #307).
/// `75` war die Ablehnung eines eingefügten Codes (GitHub #268):
/// `AgentMaintenance.sign_in_rejection` nennt Grund, nächsten Schritt und
/// Zähler, sobald der Agent eine Zeile ausgab, die sein Adapter als
/// Ablehnung erklärt, nie die Zeile oder den Code.
/// `74` war der Schritt eines laufenden Installations- oder Updatelaufs
/// (GitHub #247): `AgentMaintenance.step` nennt ihn als Schlüssel mit Werten
/// neben der englischen Zeile in `progress`, damit ein Client ihn in seiner
/// Sprache zeigt.
/// `73` war die Frage nach Updates der Agenten in der ersten Einrichtung
/// (GitHub #223): `OnboardingStatus.agent_updates` nennt den wirksamen Wert
/// von `agents.auto_update` und seine Sperre, `OnboardingAgent.version_check_hosts`
/// je Agent die Hosts, die die Frage nach seiner Version erreichen kann, und
/// `OnboardingAgent.update_hosts` die eines Updates.
/// `72` war die leichte Form des Stands der ersten Einrichtung (GitHub
/// #237): `OnboardingRequest.Status.light` misst die Backends nicht neu und
/// nimmt Stufen und Empfehlung aus der letzten Messung dieses Daemons; ein
/// Client fragt so, solange ein Lauf geht.
/// `71` war Code und Abbruch einer Anmeldung (GitHub #236):
/// `AgentMaintenance.device_code` nennt den einmaligen Code einer laufenden
/// Anmeldung mit Gerätecode samt der Adresse davor, und
/// `AgentsRequest.cancel` bricht den laufenden Wartungslauf eines Agenten
/// ab, ohne etwas zu übernehmen (Zustand `cancelled`).
/// `70` war der erste Lauf als eine RPC (GitHub #231): `Onboarding` mit
/// `status`, `finish` und `reset` nennt Stufen samt Empfehlung, je Agent Ort,
/// Satz, Hindernis der Installation in Isolation und Anmeldung, und ob die
/// Strecke lief; `AgentMaintenance.progress` die letzte Zeile eines
/// laufenden Wartungslaufs.
/// `69` war die Anmeldung mit Abo, deren Token der Hintergrunddienst hält
/// (GitHub #191): `AgentDepot.sign_in` nennt Tag, Gültigkeit und ob eine
/// Sitzung das Token bekäme, `AgentCapabilities.token_sign_in` und
/// `AgentActions.logout` sagen, was ein Client anbietet, und
/// `AgentsRequest.logout` entfernt eine gespeicherte Anmeldung.
/// `68` war die Frage nach der aktuellen Version eines isoliert
/// installierten Agenten (GitHub #203): `AgentsRequest.Status.check_versions` fragt auf
/// Wunsch jeden Anbieter nach seiner Version, `AgentDepot.version_check` nennt
/// Modus, letzte Antwort und ob sie neuer ist, `AgentDepot.auto_update` das
/// letzte automatische Update.
/// `67` war das Installationsskript des Anbieters als zweiter Weg der
/// Installation in Isolation (GitHub #202): `AgentDepot.install_anchor` sagt,
/// woran eine Installation hängt (Signatur, Prüfsummen, Release-Digest oder
/// das Skript des Anbieters), `AgentDepot.install_path` den wirksamen Wert
/// von `agents.<id>.install`.
/// `66` war der eigene Schlüssel je Agent (GitHub #199):
/// `LlmKeyRequest.agent` legt den Schlüssel eines Agenten ab und richtet
/// `agents.<id>.api_key_ref` darauf, `AgentCapabilities.own_key` sagt, ob
/// ein Agent einen nimmt, und `AgentDepot.key_origin` und `.key_ref`, woher
/// der Schlüssel einer Sitzung des Agenten käme. Ein Daemon davor kennt
/// `agent` nicht und legte den Schlüssel als `llm.api_key_ref` ab; ein Client
/// schickt ihn deshalb nur an einen Daemon ab Minor 66.
/// `65` war die Fähigkeiten eines Agenten (GitHub #198):
/// `AgentDepot.capabilities` mit `AgentCapabilities` (Anmeldeform als
/// `AgentLoginFlow`, Installation in Isolation oder ihr Hinderungsgrund,
/// eigene Anbieter, Modellserver nötig, Vollbild-TUI, Dokumentation und
/// Installationsbefehl für diesen Rechner), aus der Beschreibung des Adapters.
/// Ein Daemon davor schickt das Feld nicht; ein Client zeigt dann keine
/// Anmeldeform.
/// `64` war der Stand jeder Sitzung (GitHub #144, ADR-0026 Punkt 1): die
/// RPC `Sessions` mit `SessionsRequest` und dem Strom aus `SessionsEvent`
/// (`SessionStatus`, `DaemonStatus`, `ended_session_id`), die Nachrichten
/// der Felder (`Holds`, `AgentStatus`, `ModelServerStatus`,
/// `IsolationStatus`, `FolderStatus`, `NetworkStatus`, `PendingChanges`,
/// `LastBlock`, `Expiries`), die Enums `ServiceState`, `AgentSource`,
/// `Reach`, `FolderMode`, `NetworkMode`, `SettingLevel` und `WhyOutcome`,
/// und `Info.capabilities` nennt `sessions.status`. Ein Daemon davor
/// antwortet `UNIMPLEMENTED`.
/// `63` waren die Marke eines Modellservers im eigenen Netz und die Sperre
/// der Cloud-Inferenz als Wert der Sitzung (#115, #113).
/// `62` seit dem Terminal, das sich schließen lässt (#13):
/// `SandboxEvent.Status.terminal_clients` und `ProjectEntry.terminal_clients`
/// zählen die Clients am Terminal des Agenten, damit `humanitl sessions` und
/// die Liste „Running" eine Sitzung ohne angehängtes Terminal zeigen, und
/// `ProjectEntry.sandbox_id` nennt die Sandbox, an die sich ein zweites
/// `humanitl go` hängt. Ein Daemon davor schickt die Felder nicht; ein
/// Client liest sie erst ab 1.62.
/// `61` war der Agent eines Starts (#8): `agent.adapter` steht in der
/// Erlaubnisliste von `Start.cli_overrides`, `Plan.cli_overrides` und
/// `Proposal.cli_overrides` (`session::SESSION_OVERRIDE_KEYS`);
/// `humanitl go claude` wählt den Agenten damit für genau diesen Start,
/// über der Projektwahl. Ein Daemon davor lehnt den Schlüssel mit
/// `CONFIG_003` ab, und der Client sagt stattdessen `CLI_004`.
/// `60` war die Bitte an die verbundene App (HUM-539):
/// `ProjectsRequest.open_in_app` gibt einen Ordner als
/// `FlowEvent.open_in_app` an jeden Strom mit `SubscribeRequest.desktop_app`
/// und sagt in `ProjectsResponse.app_reached`, ob einer da war;
/// `humanitl app` startet sonst die App selbst.
/// `59` war das Speichern der Projektwahl an einem Ordner (HUM-538):
/// `ProjectsRequest.SaveChoice.path` nennt den Ordner statt der Kennung, und
/// ein Ordner, den das Register nicht kennt, bekommt seinen Eintrag ohne
/// Start; der Erststart-Bildschirm speichert so vor dem ersten Start.
/// `58` war der Start an der Kennung eines Projekts (HUM-537):
/// `SandboxRequest.Start.project_id` nennt das Projekt statt seines
/// Ordners, und der Daemon nimmt den Pfad aus der Zeile des Registers; das
/// Startfenster der App schickt nie den gesäuberten Pfad der Anzeige zurück.
/// `57` waren die Werte der Sitzung für Vorschlag, Kommandozeile und Ziehen
/// (HUM-567): `ProjectsRequest.Proposal.cli_overrides` trägt dieselben Werte
/// wie `Start.cli_overrides`, die neue Operation `SandboxRequest.argv_plan`
/// die Kommandozeile eines Starts mit einem `Plan`, und `argv`,
/// `argv_plan` und `image_pull` lösen mit der gespeicherten Projektwahl des
/// Ordners auf wie Start und Vorschau.
/// `56` waren die verschlüsselten Zugangsdateien des Depots (HUM-523):
/// `AgentsRequest.set_encryption` schaltet `agents.encrypt_credentials` und
/// verschlüsselt oder entschlüsselt dabei die vorhandenen Dateien,
/// `AgentsStatus.encryption` (`CredentialEncryption`) nennt den Stand auf der
/// Platte, den Wert in `config.toml`, ob ein Schlüsselbund da ist, und die
/// Befunde, `AgentDepot.credentials_encrypted`, ob die Zugangsdatei eines
/// Agenten verschlüsselt liegt.
/// `55` war die Vorschau mit den Werten der Sitzung (HUM-559):
/// `SandboxRequest.Plan.cli_overrides` trägt dieselben Werte wie
/// `Start.cli_overrides`, mit derselben Erlaubnisliste; vor allem die
/// Untergrenze `sandbox.min_isolation` der Kommandozeile gilt so auch für den
/// Plan, und eine Vorschau mit `kernel` und `auto` nennt `SANDBOX_035` wie
/// der Start.
/// `54` war der Abschnitt „Agenten" der App (HUM-521): `AgentDepot.versions`
/// nennt die Versionen im Depot für ein Zurück, `AgentDepot.actions`
/// (`AgentActions`) die Operationen, die ein Client jetzt anbieten darf; der
/// Daemon entscheidet sie aus Rezept, Prüfung des Depots, Sperre, laufendem
/// Lauf und ob eine Sitzung starten könnte. `AgentDepot.credential_writeback`
/// nennt den wirksamen Wert des Schlüssels; `AgentMaintenance.state` kennt
/// `discarded`, und eine Konfiguration, die nach einem Neustart noch auf der
/// Platte wartet, steht als `confirm` da.
/// `53` war die Anmeldung im Agent-Depot (HUM-520): `AgentsRequest` trägt
/// `login` und `config` (je `Maintain`), `config_accept`, `config_discard`,
/// `config_show` und `deliver_callback`; `AgentMaintenance` nennt die URLs
/// eines Anmeldelaufs (`AgentLoginUrl`, nur die Anmeldehosts des Adapters
/// zum Öffnen), ob das Feld für die Callback-URL erscheint, und die
/// wartenden Änderungen eines Konfigurationslaufs (`AgentConfigChange`, Zustand
/// `confirm`); `AgentDepot.config_files` antwortet auf `config_show`. Ein
/// Daemon davor antwortet auf die neuen Operationen `CONFIG_003`.
/// `52` war der Wartungslauf des Agent-Depots (HUM-563): `AgentsRequest`
/// trägt `install` und `update` (je `Maintain` mit Agent und Version), und
/// `AgentDepot.maintenance` nennt den letzten Lauf eines Agenten in diesem
/// Daemon (`AgentMaintenance`: Sandbox, Aufgabe, Zustand, Version, Befunde).
/// Ein Daemon davor kennt die Operationen nicht und antwortet `CONFIG_003`
/// („keine Operation"), `humanitl agents install` sagt dann, dass der Daemon
/// zu alt ist.
/// `51` seit dem Schließen hinter dem Entscheidungs-Proxy (HUM-555):
/// `UPSTREAM_ERROR_PROXY_CLOSED` heißt, die Anfrage ging über den Proxy
/// hinaus, und die Verbindung endete ohne Antwort, geschlossen vom Proxy
/// oder vom Ziel dahinter. Dazu trägt eine geladene Zeile der Aufzeichnung
/// `FlowSummary.upstream_error` aus ihrer Spalte `error`. Ein Daemon davor nannte das
/// `UPSTREAM_ERROR_CONNECT`; eine ältere App kennt die neue Zahl nicht und
/// liest sie im Ereignis als `connect`, in der Zusammenfassung als keinen
/// Fehler.
/// `50` war das Feld ohne Wert (HUM-507): `FixAction.edit_setting`
/// (`EditSetting`, nur der Schlüssel) öffnet ein Feld, dessen Wert nur der
/// Mensch kennt (Zugangsschlüssel, Projektordner, Entscheidungs-Proxy, Adresse
/// des Modells). Ein `ChangeSetting` trägt seither immer einen Wert, den
/// `humanitl config set` annimmt; ein Daemon davor schickte für das Feld ein
/// `ChangeSetting` mit leerem Wert, und die App liest das weiter so.
/// `49` war die Untergrenze der Sitzung (HUM-489): `Start.cli_overrides`
/// nimmt `sandbox.min_isolation` an. Der Wunsch hebt die Untergrenze der
/// Sitzung und senkt sie nie, weil über alle Ebenen der strengste Wert gilt;
/// ein älterer Daemon antwortet mit `CONFIG_003`, und `humanitl run` sagt
/// davor `CLI_004`, statt den Wunsch zu schicken.
/// `48` war der Startvorschlag (HUM-536): `ProjectsRequest.proposal` mit
/// Ordner oder Kennung und einer Teilwahl antwortet mit
/// `ProjectsResponse.proposal` (`StartProposal`: je Feld Schlüssel, Vorgabe,
/// Herkunft, Sperre und Optionen mit Verfügbarkeit, Gründen und den Paaren
/// der Wahl, beim Agenten die Quellen, bei Agent und Server der Hinweis auf
/// Cloud-Inferenz; dazu die Wahl der Vorgaben, die Zeile `Defaults: …` und
/// die Befunde). Speichert nichts.
/// `47` war der Einstellungskatalog (HUM-534): `GetConfigRequest.include_catalog`
/// und `language` mit der Antwort `ConfigSnapshot.catalog` (`SettingsCatalog`
/// mit Kategorien und Einträgen samt Herkunft, `SettingLock` und
/// `in_project_choice`), `GetConfigRequest.project_id` auch als Ordner und
/// ohne Fehler für ein unbekanntes Projekt, die Herkunft `policy` und das
/// Ereignis `FlowEvent.config_changed`.
/// `46` war das Aufräumen (HUM-533): `ProjectsRequest.cleanup_plan` und
/// `ProjectsRequest.cleanup` mit `CleanupSelection`, die Antworten
/// `ProjectsResponse.plan` (`CleanupPlanView` mit Einträgen, Digest, der
/// Zeile, was nie gelöscht wird, und den bekannten Arten) und
/// `ProjectsResponse.cleaned` (`CleanupResult`).
/// `45` war das Projektregister (HUM-532): die RPC `Projects` mit
/// `ProjectsRequest` (`list`, `get`, `save_choice`) und `ProjectsResponse`,
/// `GetConfigRequest.project_id` und die Herkunft `project-choice` in
/// `FieldOrigin`.
/// `44` war das Agent-Depot (HUM-518): die RPC `Agents` mit
/// `AgentsRequest` (Stand, Quelle setzen, Depot entfernen) und
/// `AgentsStatus` je bekanntem Agenten.
/// `43` war der Hinweis auf Cloud-Inferenz (HUM-516):
/// `SandboxEvent.Status.cloud_inference` mit Agent, Anbieter und Bestätigung,
/// die Operation `SandboxRequest.acknowledge_cloud_inference` und ihre
/// Antwort `SandboxEvent.cloud_inference_acknowledged`.
/// `42` war der Frage-Modus `upstream` (HUM-512): `DecisionSource`
/// `DECISION_SOURCE_UPSTREAM` für eine Anfrage, die der Entscheidungs-Proxy
/// hinter Humanitl entschied, `SandboxEvent.Status.ask_mode` für die
/// Moduszeile und `upstream` als Wert von `Start.ask_mode`.
/// `41` war der Entscheidungs-Proxy hinter Humanitl (HUM-511): die RPC
/// `Egress` mit `EgressRequest` und `EgressStatus` (Stand, Prüfung der
/// Verbindung, Zugangsdaten) und `SandboxEvent.Status.egress`, der Weg
/// hinaus des laufenden Daemons.
/// `40` war das Backend der Sitzung beim Ziehen (HUM-500):
/// `SandboxRequest.ImagePull.plan` trägt den Plan des Starts, für den gezogen
/// wird, und das Ziehen nimmt das Backend, das ein Start mit diesem Plan
/// bekäme, samt `Plan.backend`; ohne Plan wie bisher die Einstellung.
/// `39` war das VM-Backend der Kernel-Stufe (HUM-464): `SandboxBackendList`
/// nennt unter Linux auf x86-64 ein drittes Backend mit der Stufe `kernel`,
/// bis zu seiner Zulassung nicht verfügbar (`SANDBOX_048`, dazu `SANDBOX_045`
/// mit der ersten fehlenden Voraussetzung), und die Container-Engine hat nur
/// noch eine Laufzeit; die zweite, nie zugelassene, ist entfallen.
/// `38` war die Wahl des Backends je Sitzung (HUM-440): `SandboxBackends`
/// nimmt `SandboxBackendsRequest` statt `Empty` (auf der Leitung ohne
/// gesetztes Feld dieselbe leere Nachricht); mit `plan` misst die Liste an
/// der Konfiguration eines Starts mit diesem Plan samt Projekt-Profil,
/// `SandboxBackendList.auto_backend` nennt das Backend, das `auto` meint, und
/// `SandboxRequest.Plan.backend` gibt dem Schnappschuss das Backend eines
/// Starts mit `sandbox.backend` in `cli_overrides`.
/// `37` war der Abbruch eines Ziehens (HUM-457): `ImagePull.pull_id` ist
/// die Kennung, die der Client wählt, `SandboxRequest.cancel_image_pull`
/// bricht das Ziehen mit dieser Kennung ab und antwortet mit
/// `SandboxEvent.image_pull_cancelled`.
/// `36` war das Abbild als Wurzel (HUM-439): `SandboxRequest.image_pull`
/// zieht ein Abbild auf ausdrücklichen Wunsch und antwortet mit
/// `SandboxEvent.image_pulled`; `MountMode.MOUNT_MODE_IMAGE` nennt in der
/// Tabelle die Wurzel, wenn sie ein Abbild ist, mit dem Verweis samt Digest in
/// `Mount.src`.
/// `35` war der Doctor je Backend (HUM-436): `Doctor` nimmt
/// `DoctorRequest` statt `Empty` (auf der Leitung ohne gesetztes Feld
/// dieselbe leere Nachricht), `DoctorRequest.probe` bittet um einen
/// Probestart je zugelassenem Backend, und `DoctorReport.backends` trägt je
/// Backend eine `DoctorBackend`-Gruppe mit Stufe, Wahl und Zeilen.
/// `34` war die Liste der Backends (HUM-432): die RPC `SandboxBackends` mit
/// `SandboxBackendList`, `SandboxBackend` und `SandboxRuntime`, das Enum
/// `IsolationLevel`, und `SandboxEvent.Status.isolation_level` nennt die
/// Stufe des Backends in `backend`.
/// `33` war die Tür im Schnappschuss (HUM-429): `SandboxEvent.Status.door`
/// nennt die eine Tür in die Sandbox als Text, Art und Adresse aus der
/// Vorschau des Backends (`socket_file /run/humanitl/proxy.sock` unter
/// Linux, `loopback_port 127.0.0.1:SESSION_PORT` unter Seatbelt); leer im
/// Schnappschuss eines Befunds.
/// `32` war die Fassung der Modellserver, frisch gedacht (HUM-405):
/// `LlmServersRequest.Edit` ändert Endpunkt und Modelle eines Servers, ohne
/// ihn zum Standard zu machen, `.Assign` ordnet einem Profil der Sitzung
/// oder einem Projekt einen Server zu oder nimmt die Zuordnung weg,
/// `.ConfirmProject` bestätigt die Wahl eines Projekts für seinen Ordner,
/// `LlmServerList.profiles` nennt jedes Profil mit seinem Server
/// (`LlmProfileUse`), `LlmServerList.project` den Projektordner mit
/// seinem Server (`LlmProjectUse`), und `LlmServerChoice.unconfirmed` und `.project_dir`
/// sagen, dass ein Start mit `CONFIG_022` ablehnt, bis die Wahl des
/// Projekts bestätigt ist.
/// `31` war die Pause des Abfangens (HUM-407): die RPC `Intercept` mit
/// `InterceptRequest` (`Status`, `Pause`, `Resume`) und `InterceptStatus`,
/// der Arm `FlowEvent.intercept` mit `InterceptChanged` und
/// `InterceptResumeReason`, die Herkunft `DECISION_SOURCE_PAUSED`, und
/// `Info.capabilities` nennt `intercept.pause`.
/// `30` war das Update aus der App (HUM-382): die RPC `Update` mit
/// `UpdateRequest` (`Check`, `Apply`) und dem Strom aus `UpdateEvent`
/// (`UpdateStatus` mit `UpdateMethod`, `UpdateProgress`, `UpdateInstalled`),
/// und `Info.capabilities` nennt `update`.
/// `29` war, was wirklich läuft (HUM-376).
/// `28` war der Server je Projekt und Profil (HUM-400):
/// `SandboxRequest.Start.llm_server` und `.Plan.llm_server` wählen einen
/// gespeicherten Server für einen Lauf, `SandboxEvent.Status.llm_server`
/// (`LlmServerChoice`) nennt den Server der Sitzung und woher die Wahl kommt,
/// und `LlmServer.profiles` die Profile, die ihn wählen.
/// `27` war die Wegwerf-Sandbox als Vorgabe (HUM-357):
/// `SandboxEvent.Status.sandbox_mode` nennt den Modus, den der nächste Start
/// bekäme, und `sandbox_mode_notice` den Grund, wenn er von `sandbox.mode`
/// abweicht; `Start.sandbox_mode` kennt `auto`.
/// `26` war das Überschreiben je Datei (HUM-351):
/// `SandboxRequest.ApplyChanges.overwrite_ids` nennt die Kennungen, deren
/// Konflikt jemand einzeln bestätigt hat; nur diese werden überschrieben,
/// `overwrite` bleibt für die Kommandozeile und heißt „alle gewählten".
/// `25` war die Wegwerf-Sandbox (HUM-350): `SandboxRequest.Start.sandbox_mode`
/// wählt `disposable`, die Operationen `changes`, `apply_changes` und
/// `discard_changes` zeigen, übernehmen und verwerfen die Änderungen der
/// oberen Schicht, `SandboxEvent.changes` und `.changes_outcome` tragen die
/// Antworten, und `Info.capabilities` nennt `sandbox.disposable`.
/// `24` war der abgebrochene Tunnel (HUM-316): `BLOCK_REASON_CLIENT_ABORTED`
/// kennzeichnet einen Flow, dessen Client die TLS-Verbindung zum Proxy
/// abgebrochen, abgelehnt oder leer geschlossen hat, bevor es etwas zu
/// entscheiden gab; `FlowSummary.error` trägt dazu
/// `tls_handshake_failed:<klasse>`.
/// `23` waren die weiteren Shells (HUM-299): die RPC `Exec` mit
/// `ExecRequest` und `ExecResponse` öffnet neben dem Agenten eine Shell mit
/// eigenem Terminal, `TerminalInput.Open.shell_id` hängt sich an deren
/// Terminal, und `Info.capabilities` nennt `sandbox.exec`.
/// `22` war der Befund zur Durchreiche im Lauf (HUM-251):
/// `SandboxEvent.Status.llm` trägt `LLM_001` mit `ChangeSetting` auf
/// `llm.endpoint`, solange die letzte Anfrage der Durchreiche an der
/// Verbindung scheiterte, und der Isolations-Reiter färbt die Zeile „LLM“
/// danach rot.
/// `21` war die Quelle des Projektverzeichnisses (HUM-293):
/// `SandboxRequest.Start.work_dir_source` und `.Plan.work_dir_source` sagen,
/// woher der Client `work_dir` hat (`--work`, das aktuelle Verzeichnis, eine
/// Konfigurationsdatei, eine Umgebungsvariable, ein Profil), und jeder
/// `SANDBOX_006` über dieses Verzeichnis nennt genau diese Quelle.
/// `20` war die Reihe der gespeicherten Modellserver (HUM-289): die RPC
/// `LlmServers` mit `LlmServer`, `LlmServersRequest` und `LlmServerList`,
/// `LlmKeyRequest.server` für den Schlüssel eines bestimmten Servers und
/// `ProbeLlmRequest.server`, mit dem die Probe den Schlüssel dieses Servers
/// nur an dessen eigene Herkunft schickt.
/// `19` war `SandboxRequest.retire_if_idle` und `SandboxEvent.retire`
/// (HUM-284): Der Daemon endet auf Anfrage, wenn keine Sitzung ihn hält,
/// atomar gegen jeden Start; `postinst` und der Knopf der Statusleiste
/// starten danach das neue Programm.
/// `18` war `ProbeLlmResponse.answer` (HUM-283): Kam keine Modellliste,
/// sagt das Feld, was zurückkam (Status und Inhaltstyp), damit keine
/// Oberfläche „0 Modelle" neben `LLM_003` schreibt.
/// `17` war das Einstellungsformular mit Modell und Zugangsschlüssel
/// (HUM-069, HUM-140): `GetConfig` antwortet, `ConfigSnapshot.values_json`
/// und `.config_path` tragen die Werte als JSON und die Datei, die
/// `SetConfig` schreibt, `ProbeLlmRequest.api_key` und `.use_stored_key`
/// lassen die Probe einen Schlüssel mitschicken, `ProbeLlmResponse.key_sent`
/// sagt, ob einer ging, und die RPC `LlmKey` mit `LlmKeyStore` setzt, prüft
/// und entfernt den Schlüssel, ohne ihn je zurückzugeben.
/// `16` war die harte Sperre in der Zeile (HUM-159):
/// `FlowSummary.send_refusal` trägt den Befund `HOLD_004`, solange ein Flow
/// der laufenden Sitzung nur bearbeitet hinaus darf; ein Client, der nach der
/// Ansage im Strom startet, liest ihn aus `ListFlows`.
/// `15` war der Zeitpunkt des Kopfes (HUM-162): `AuditResponse.head_ts`
/// trägt bei `verify` und `head` den Zeitstempel des letzten Records mit den
/// Zeichen seiner Zeile.
/// `14` waren die verweigerten Versuche (HUM-138): `SandboxEvent.refusals`
/// und `SandboxEvent.Status.refusals` tragen, was der Filter dem Agenten an
/// `socket(2)` verweigert hat, je Paar aus Familie und Typ gezählt, samt
/// `RefusalReporting` und `RefusalReason`.
/// `13` war die Spur offener Funde: `DecideRequest.acknowledged_findings`
/// trägt die Funde, die der Mensch mit „Trotzdem senden" bestätigt, und
/// `FlowEvent.Decided.unresolved_findings` wie `FlowSummary.unresolved_findings`
/// sagen, wie viele ohne Ersetzung und ohne Bestätigung hinausgingen; bei
/// einer bearbeiteten Freigabe die des zweiten Scans (HUM-160).
/// `12` war die `Audit`-RPC im Daemon: `verify` mit Schlüssel und Ankern,
/// `head`, `query` mit Filter und Cursor und `export` als JSONL oder CSV
/// antworten, und `AuditResponse` füllt die Felder 7 bis 14, die HUM-051
/// angelegt hat (HUM-156); `anchors_reported` sagt einem Client, dass Zahl und
/// Zeitpunkt der Anker gemeldet sind.
/// `11` war der Dienst in der Zeile: `FlowSummary.catalog_id` trägt die
/// Kennung des Katalogeintrags, den der Daemon zum Host gefunden hat, leer
/// wenn er keinen gefunden hat. Damit benennt die Warteschlange eine Gruppe
/// nach dem Dienst, ohne den Katalog ein zweites Mal zu fragen (HUM-094);
/// `10` war die Notiz einer Entscheidung: `FlowSummary.decision_note` und
/// `FlowDetail.decision_note` tragen den Satz, den der Mensch beim Blocken an
/// den Agenten gerichtet hat, aus der Aufzeichnung in jede Zeile und in jedes
/// Detail; er überdauert damit einen Neustart des Daemons (HUM-117);
/// `9` war der entpackte Body: `BodyRef.content_encoding` nennt die
/// Kodierung der aufgezeichneten Bytes, `BodyRef.decoded` bittet `GetBody`
/// darum, sie abzunehmen, und `BodyChunk.encoding_left` sagt, was danach noch
/// auf den Bytes liegt (HUM-119);
/// `8` war `FlowSummary.apex`: die registrierbare Domain des Hosts nach der
/// Public Suffix List steht in jeder Zeile, leer wenn der Daemon sie nicht
/// kennt, und ist derselbe Wert, den `apex:` im Filter vergleicht (HUM-091);
/// `7` war die Hinweiszeile als eigener Rahmen: `TerminalOutput.notice`
/// trug die Zeile zu einem gehaltenen oder entschiedenen Fluss neben den
/// Bytes des Agenten statt darin, damit ein Client mit eigener Anzeige sie
/// nicht in sein Bild bekommt (HUM-042);
/// `6` war die Zusammenfassung eines Sandbox-Laufs: `SessionSummary` samt
/// `FileChange`, `SymlinkEscape` und `SummaryFinding`, dem achten Arm
/// `SandboxEvent.summary` und der RPC `GetSessionSummary` (HUM-043);
/// `5` war `FlowSummary.meta`, der Vermerk an einer Anfrage, die der Proxy
/// selbst beantwortet hat (`humanitl.internal`, HUM-103);
/// `4` war die Sitzungskonfiguration am Start (`Start.session_profile`,
/// `Start.ask_mode`, `Start.cli_overrides`) samt den beiden Ereignissen, die
/// den Agenten begleiten (`SandboxEvent.output`, `SandboxEvent.exit`,
/// HUM-067);
/// `3` war die Sandbox-Momentaufnahme mit `Mount`, `EnvVar`, `argv_preview`
/// und `agent_running` samt der Operation `SandboxRequest.Plan` (HUM-040);
/// `2` war `ProbeLlm` samt `Rule.passthrough_llm` und
/// `RuleMatcher.path_prefixes` (HUM-039); `1` war `FlowDetail.findings_truncated`
/// (HUM-026, Feld 10). Die
/// Spiegelung in `app/lib/core/ipc/proto_version.dart` darf nachziehen: eine
/// abweichende Minor ist verabredetermaßen kein Grund, die Verbindung
/// abzulehnen (`docs/PROTOCOL.md`).
pub const PROTO_MINOR: u32 = 80;

/// Metadata-Schlüssel für das Session-Token aus
/// `$XDG_RUNTIME_DIR/humanitl/token` (CONVENTIONS.md 3.6).
pub const TOKEN_METADATA_KEY: &str = "x-humanitl-token";

/// Der erzeugte Vertrag `humanitl.v1`: Nachrichten, Client und Server.
///
/// Der Inhalt ist generiert, deshalb sind die Lints hier abgeschaltet. Alles,
/// was von Hand geschrieben wird, gehört in ein Nachbarmodul, nicht hierher.
#[allow(
    missing_docs,
    clippy::all,
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown
)]
pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/humanitl.v1.rs"));
}

pub mod agent_install;
pub mod agent_updates;
pub mod agents;
pub mod app_requests;
pub mod audit;
pub mod auth;
pub mod body;
pub mod client;
pub mod cloud;
#[cfg(test)]
mod config_catalog_tests;
pub mod config_events;
pub mod config_rpc;
pub mod convert;
mod deadline;
pub mod disposable;
pub mod doctor_agents;
pub mod domains;
pub mod egress;
pub mod exec;
pub mod fake;
pub mod intercept;
pub mod llm_key;
pub mod llm_reach;
pub mod llm_servers;
pub mod onboarding;
pub mod own_kernel;
pub mod policy_guard;
pub mod projects;
pub mod removed_level;
pub mod rules;
pub mod rules_doctor;
pub mod sandbox;
pub mod server;
pub mod server_stub;
pub mod session;
#[cfg(test)]
mod sixth_agent_tests;
pub mod status;
pub mod summary;
pub mod terminal;
/// Werkzeug, das nur die Unit-Tests dieser Crate benutzen (HUM-267).
#[cfg(test)]
pub(crate) mod test_support;
pub mod update;
pub mod validate;
pub mod work_dir;

/// Die Ports, die `DiscoverLlm` ohne eigene Angabe fragt (HUM-076).
///
/// Re-Export aus `humanitl-proxy`, damit die Kommandozeile die Zahlen nennen
/// kann, ohne die Proxy-Crate zu kennen: Sie steht eine Schicht weiter innen
/// (`backlog/CONVENTIONS.md` 3.1).
pub use humanitl_proxy::DEFAULT_PORTS as DEFAULT_DISCOVER_PORTS;

pub use crate::audit::AuditService;
pub use crate::client::connect;
pub use crate::convert::diagnostic_to_proto;
pub use crate::domains::DomainTable;
pub use crate::rules::RulesService;
pub use crate::sandbox::SandboxService;
pub use crate::server::{IpcServer, bind_socket, serve};
pub use crate::server_stub::{
    BoxStream, DaemonApi, DaemonService, diagnostic_from_status, diagnostic_to_status,
};
pub use crate::terminal::{HeldNotices, TerminalHub, notice_line};
