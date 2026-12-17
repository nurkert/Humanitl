/// The port through which the app talks to the daemon (ARCHITECTURE 5).
///
/// Two adapters implement it: [GrpcDaemonClient] over the Unix socket and
/// [FakeDaemonClient] in process. Screens are built against this interface
/// and never see either adapter; widget tests always run against the fake.
///
/// [GrpcDaemonClient]: grpc_daemon_client.dart
/// [FakeDaemonClient]: fake_daemon_client.dart
library;

import 'dart:typed_data';

import '../domain/domain.dart';

/// Everything a client can ask the daemon (`service Humanitl`, MVP subset).
///
/// Every failure surfaces as a [DaemonException] carrying a [Diagnostic]
/// with a registered code; callers never see a raw transport error.
abstract class DaemonClient {
  /// `GetInfo`: version, protocol and capabilities of the daemon.
  Future<DaemonInfo> getInfo();

  /// `Subscribe`: the event stream, from now on or from [since].
  ///
  /// The stream ends with an error when the daemon goes away; reconnecting
  /// with backoff is the job of the provider that owns the stream (HUM-020).
  Stream<FlowEvent> subscribe({FlowId? since, bool includePassthrough = false});

  /// `Decide`: decides one held flow, optionally creating [remember] first.
  ///
  /// Returns the rule the daemon created, with the id it assigned, or null
  /// when the decision carried none. The id is what "undo" needs: undo takes
  /// back the rule, never the request (`docs/UX.md` 4.5).
  ///
  /// Throws a [DaemonException] with the daemon's diagnostic when the flow was
  /// not decided (`IPC_003` once it is no longer held). The rule is created
  /// first and taken back again when nothing was decided, so a refused
  /// decision never leaves a rule behind (`backlog/sprint-2.md`, HUM-027).
  Future<Rule?> decide(FlowId id, Decision decision, {Rule? remember});

  /// `Rules(remove)`: deletes the rule with [id].
  ///
  /// Answers nothing on purpose. The intercept screen uses it for the undo of
  /// a rule it has just created and has no list to refresh; the rules screen
  /// calls [listRules] afterwards, which is one round trip more and keeps this
  /// call the way its one other caller needs it.
  Future<void> removeRule(RuleId id);

  /// `Rules(list)`: the whole rule set, in the order it is evaluated.
  Future<RuleSet> listRules();

  /// `Rules(add)`: creates [rule].
  ///
  /// [Rule.position] is the wish of the client, one-based inside the group the
  /// rule belongs to, and zero means "at the end" (`rules.proto`). A rule the
  /// engine refuses arrives as a [DaemonException] whose diagnostic carries
  /// the field and, for a rule read from `rules.yaml`, the line.
  Future<RuleSet> addRule(Rule rule);

  /// `Rules(update)`: replaces the rule with the same id.
  Future<RuleSet> updateRule(Rule rule);

  /// `Rules(reorder)`: the new order, as the complete list of rule ids.
  ///
  /// The daemon sorts every group by this list, so it is sent whole; a group
  /// is the unit a position counts in (CONVENTIONS 4.5).
  Future<RuleSet> reorderRules(List<RuleId> order);

  /// `Rules(make_permanent)`: moves a session rule into `rules.yaml`.
  Future<RuleSet> makeRulePermanent(RuleId id);

  /// `Rules(reload)`: reads `rules.yaml` again.
  ///
  /// A file the engine refuses is not a failure of the call: the rules that
  /// were in force stay in force and the findings arrive in
  /// [RuleSet.diagnostics].
  Future<RuleSet> reloadRules();

  /// `Rules(dry_run)`: what [rule] alone would have matched among the last
  /// [limit] recorded requests.
  Future<DryRun> dryRunRule(Rule rule, {int limit = dryRunScanDefault});

  /// `Rules(set_disabled)`: switches a bundled rule off or back on.
  ///
  /// Any other rule is refused by the daemon with `RULES_010`: a rule of the
  /// person is deleted, not switched off (`rules_store.rs`,
  /// `set_bundled_disabled`). The answer carries the whole set, so the screen
  /// never has to guess what the new state is.
  Future<RuleSet> setRuleDisabled(RuleId id, {required bool disabled});

  /// `ListFlows`: one page of the history.
  Future<FlowPage> listFlows(
    FlowFilter filter, {
    int limit = 200,
    String? cursor,
  });

  /// `GetFlow`: everything about one flow.
  Future<FlowDetail> getFlow(FlowId id);

  /// `GetBody`: the content behind a body reference, in chunks.
  ///
  /// The bytes as the recording holds them. Use [getBodyChunks] when the
  /// reference asks the daemon to unpack: only a chunk says what is still on
  /// the bytes that arrive.
  Stream<Uint8List> getBody(BodyRef ref);

  /// `GetBody`, with what each chunk says about the encoding.
  ///
  /// The same RPC as [getBody]; the difference is only that the answer keeps
  /// `BodyChunk.encoding_left`. A reference built with [BodyRef.asking] comes
  /// back unpacked and with an empty [BodyChunk.encodingLeft]; one whose
  /// encoding the daemon cannot take off comes back as it was recorded, with
  /// the name of that encoding (HUM-119).
  Stream<BodyChunk> getBodyChunks(BodyRef ref);

  /// `Sandbox(Status)`: what the agent gets right now.
  ///
  /// The stream carries one snapshot and ends. It is a stream and not a
  /// future because the contract has one `Sandbox` RPC and every operation
  /// answers on it; a start reports twice, a status once.
  Stream<SandboxUpdate> sandboxStatus();

  /// `Sandbox(Plan)`: the snapshot a start with these settings would have,
  /// without starting anything.
  ///
  /// Mounts, environment and command line come back from the daemon for the
  /// stored project folder and the mode asked for. Every argument left out
  /// keeps the value the daemon already has.
  ///
  /// There is no folder argument (HUM-293): the project folder has one
  /// source, `sandbox.work_dir` in `config.toml`, and a chosen folder goes
  /// there through [setConfig]. A folder that lived only in the daemon's
  /// memory made the app start in one folder and `humanitl sandbox run` in
  /// another.
  ///
  /// [backend] is the backend of the session (`Plan.backend`, HUM-440), the
  /// same value a start sends in `Start.cli_overrides`: the snapshot and its
  /// findings are then the ones of a start on that backend. Null keeps
  /// `sandbox.backend`. A daemon before 1.38 ignores it.
  Stream<SandboxUpdate> planSandbox({
    String? profile,
    WorkMode? workMode,
    String? backend,
  });

  /// `Sandbox(Start)`: starts the sandbox and reports `starting`, then
  /// `running`, or a diagnostic and `failed`. The folder is the stored one,
  /// as for [planSandbox].
  ///
  /// [sandboxMode] goes out as `Start.sandbox_mode` (HUM-351); null leaves
  /// the field empty, and the daemon takes `sandbox.mode` from its
  /// configuration. A disposable run sends [SandboxUpdate.changes] on this
  /// stream after the agent ended.
  ///
  /// [backend] goes out as the one entry `sandbox.backend` of
  /// `Start.cli_overrides` (HUM-440): the backend of this session only, one
  /// of the names `SandboxBackends` lists or `auto`. Null sends no entry, and
  /// the daemon takes `sandbox.backend` from its configuration. Whether the
  /// backend may start, the daemon decides.
  ///
  /// [workDir] is the project the session starts in (`Start.work_dir`,
  /// HUM-537). The app sends it on every start it makes: the project goes
  /// with the start, and `sandbox.work_dir` is no silent "current project"
  /// (ADR-0024 point 2). The daemon loads the project choice of that folder
  /// and refuses a start without any folder with `SANDBOX_053`.
  ///
  /// [projectId] names a project of the register instead
  /// (`Start.project_id`, contract 1.58): the daemon takes the folder from
  /// the register row, never the cleaned path `Projects` shows. Send one of
  /// [workDir] and [projectId]; both is `CONFIG_003`.
  Stream<SandboxUpdate> startSandbox({
    String? profile,
    WorkMode? workMode,
    SandboxMode? sandboxMode,
    String? backend,
    String? workDir,
    String? projectId,
  });

  /// `Sandbox(Changes)`: the changes of a disposable run that wait for a
  /// decision (HUM-350). One [SandboxUpdate.changes], or a diagnostic
  /// (`SANDBOX_031`) when nothing waits or the sandbox still runs.
  Stream<SandboxUpdate> sandboxChanges();

  /// `Sandbox(ApplyChanges)`: writes the changes with [ids] into the project
  /// folder and discards the rest (HUM-350).
  ///
  /// [ids] are path hashes ([DisposableChange.id]), never paths. An empty
  /// list means "all" to the daemon; the changes panel therefore never sends
  /// one and names every id it means instead. [overwriteIds] are the ids
  /// whose conflict somebody confirmed one by one
  /// (`ApplyChanges.overwrite_ids`, HUM-351): the daemon writes a change whose
  /// file the person changed since the start only when its id is there, and
  /// stops the whole call before the first write at any other conflict. The
  /// app never sets the old flag `overwrite`, which confirms every chosen id.
  ///
  /// The answer is a [SandboxUpdate.changesOutcome], after a diagnostic when
  /// writing broke off midway (`partial`); a check that fails before the
  /// first write answers with the diagnostic alone.
  Stream<SandboxUpdate> applyChanges({
    required String sandboxId,
    required List<String> ids,
    required List<String> overwriteIds,
  });

  /// `Sandbox(DiscardChanges)`: drops every waiting change (HUM-350). The
  /// answer is a [SandboxUpdate.changesOutcome] with `discarded`.
  Stream<SandboxUpdate> discardChanges({required String sandboxId});

  /// `Sandbox(Stop)`: stops the sandbox and reports `stopping`, then
  /// `stopped`.
  Stream<SandboxUpdate> stopSandbox();

  /// `Sandbox(IsolationCheck)`: the three guarantees, measured inside the
  /// running sandbox.
  ///
  /// The stream carries one [SandboxUpdate.check] per guarantee. When no
  /// sandbox runs it carries none: nothing was measured, and three grey
  /// results on the wire could not be told apart from three measured ones
  /// (CONVENTIONS 4.13).
  Stream<SandboxUpdate> checkIsolation();

  /// `Doctor`: one line per precondition of the machine the daemon runs on
  /// (HUM-075).
  ///
  /// The eleven checks live in `humanitl_sandbox::doctor` and nowhere else;
  /// this call fetches their verdict, and since HUM-436 one group of lines
  /// per sandbox backend. It contacts nothing on the network: `DoctorRequest`
  /// has no field in which a client could ask for a connection, so opening a
  /// screen never opens one either. The `llm` line therefore always arrives
  /// as "not contacted" and is measured with [probeLlm] when a person asks.
  /// The app never sets `DoctorRequest.probe`: opening a screen starts no
  /// sandbox; a probe start remembered from `humanitl doctor --probe` still
  /// shows in its group.
  Future<DoctorReport> doctor();

  /// `ProbeLlm`: asks exactly the endpoint the caller names (HUM-039).
  ///
  /// Two GET requests on two fixed paths, no redirect, nothing through the
  /// sandbox. Credentials go along only when asked for (HUM-140): [apiKey] is
  /// a key somebody has just typed, sent to this endpoint once and stored
  /// nowhere; [useStoredKey] asks the daemon to send the stored key, which it
  /// does only when [endpoint] has the origin of `llm.endpoint`. With
  /// [server] it is the key of that saved server instead, sent only when
  /// [endpoint] has that server's origin (HUM-289).
  /// [LlmProbe.keySent] says whether a key went. **This is the one call of the application
  /// that reaches a machine on the network, and it runs only on an explicit
  /// gesture** -- never while somebody types, because the name would go into
  /// DNS before anybody decided on it (HUM-044).
  ///
  /// An endpoint the daemon refuses (`LLM_007`) or one outside a private
  /// network (`LLM_006`) arrives as a finding, in the answer or as a
  /// [DaemonException]; neither is invented here.
  Future<LlmProbe> probeLlm(
    String endpoint, {
    Duration? timeout,
    String? apiKey,
    bool useStoredKey = false,
    String? server,
  });

  /// `DiscoverLlm`: searches the local network for LLM servers (HUM-076).
  ///
  /// The second call of this application that reaches machines on the network,
  /// and like [probeLlm] it runs only on an explicit gesture. It is a scan:
  /// one connection attempt per address and port in the local /24, four ports,
  /// nothing written and no credentials sent. What it costs and where it goes
  /// stands above the button that starts it; this method never runs on its
  /// own.
  ///
  /// Servers arrive as they answer, so a list can fill while the search runs.
  /// Cancelling the subscription ends the search in the daemon — that is what
  /// the sheet's close button does.
  ///
  /// [subnet] overrides the network, in CIDR notation and never wider than a
  /// /24; without it the daemon takes the local /24 of its default route.
  /// [ports] overrides the four default ports.
  Stream<LlmServer> discoverLlm({String? subnet, List<int> ports});

  /// `SetConfig`: writes one value into `config.toml` (HUM-151, HUM-069).
  ///
  /// The daemon accepts two kinds of write: a key of the settings form
  /// ([FormKeys]) with its value as text, the way `humanitl config set KEY
  /// VALUE` takes it (`-` removes the key, so the default applies), and
  /// `sandbox.env.<NAME>` set to the certificate path it mounts in the sandbox
  /// (`/etc/humanitl/ca.crt`), which is what a `TLS_001` finding proposes.
  /// Anything else arrives as a [DaemonException] carrying `CONFIG_014`, a
  /// value the schema refuses as `CONFIG_003`.
  ///
  /// The running daemon reads the value at its next start, and a running
  /// session keeps what stood when it started. The answer's snapshot is
  /// dropped on purpose: whoever shows the configuration asks [getConfig]
  /// afterwards, so there is one way a screen learns it.
  ///
  /// [expectedServer] names the saved server whose view (`llm.endpoint`,
  /// `llm.models`) the value was entered for (HUM-289): when another server
  /// is active by now, the daemon writes nothing and refuses with
  /// `CONFIG_021`.
  Future<void> setConfig(String key, String value, {String? expectedServer});

  /// `GetConfig`: the configuration as the next start loads it, fresh from
  /// the files (HUM-069).
  Future<ConfigValues> getConfig();

  /// `GetConfig` with `include_catalog` (HUM-534): the settings catalog in
  /// [language] (`en` or `de`; empty means `ui.language`), with origin, lock
  /// and project-choice flag per entry. The one source of categories, titles,
  /// order and controls; the app keeps no list of its own.
  Future<SettingsCatalog> getSettingsCatalog({String language = ''});

  /// `LlmKey(status)`: whether an access key is stored and where (HUM-140).
  ///
  /// None of the three key methods ever returns the key: the daemon does not
  /// send it, and [LlmKeyStatus] has no field for it. Without [server] they
  /// mean the active server's key; with it, that saved server's (HUM-289).
  Future<LlmKeyStatus> llmKeyStatus({String? server});

  /// `LlmKey(set)`: stores [key] in the system keyring, or in the 0600
  /// fallback file, and points `llm.api_key_ref` (or the reference of
  /// [server]) at it.
  Future<LlmKeyStatus> setLlmKey(String key, {String? server});

  /// `LlmKey(clear)`: removes the key and `llm.api_key_ref` (or the
  /// reference of [server]).
  Future<LlmKeyStatus> clearLlmKey({String? server});

  /// `LlmKey(set)` with `agent` (GitHub #199, contract 1.66): stores [key]
  /// as the own key of [agent] and points `agents.<id>.api_key_ref` at it;
  /// `llm.api_key_ref` stays. Never returns the key. Only for an agent whose
  /// capabilities say `ownKey`; a daemon before 1.66 would store it as the
  /// shared key, so a caller sends it only when the daemon declared `ownKey`.
  Future<LlmKeyStatus> setAgentKey(String agent, String key);

  /// `LlmKey(remove)` with `agent`: removes the own key of [agent] and its
  /// reference; the agent falls back to `llm.api_key_ref`.
  Future<LlmKeyStatus> clearAgentKey(String agent);

  /// `LlmServers(list)`: the saved model servers (HUM-289).
  Future<SavedServers> listLlmServers();

  /// `LlmServers(add)`: saves a server; the first one, or one with
  /// [activate], becomes the active one. Its key follows through
  /// [setLlmKey] with `server: name`.
  Future<SavedServers> addLlmServer({
    required String name,
    required String endpoint,
    List<String> models = const <String>[],
    bool activate = false,
  });

  /// `LlmServers(rename)`: renames a server; its key stays where it is.
  Future<SavedServers> renameLlmServer(String name, String newName);

  /// `LlmServers(remove)`: removes a server and, with [deleteKey], its
  /// keyring item when no other server refers to it. The active server goes
  /// only with a [replacement] while there are others (`CONFIG_021`).
  Future<SavedServers> removeLlmServer(
    String name, {
    bool deleteKey = false,
    String? replacement,
  });

  /// `LlmServers(activate)`: makes a server the active one, from the next
  /// session on; a running session keeps its server.
  Future<SavedServers> activateLlmServer(String name);

  /// `LlmServers(edit)`: changes the endpoint and, when [models] is given,
  /// the models of a saved server without making it the default (HUM-405).
  /// Its key stays and goes only to its own origin. [local] sets or clears
  /// the mark as a server in the own network (GitHub #115); null keeps it
  /// while the endpoint keeps its origin.
  Future<SavedServers> editLlmServer(
    String name, {
    String? endpoint,
    List<String>? models,
    bool? local,
  });

  /// `LlmServers(assign)`: lets the session profile [profile] or the project
  /// folder [projectDir] use the saved server [server]; an empty [server]
  /// removes the assignment (HUM-405). Exactly one of the two is given. An
  /// assignment of a project counts as confirmed for that folder.
  Future<SavedServers> assignLlmServer({
    required String server,
    String? profile,
    String? projectDir,
  });

  /// `LlmServers(confirm_project)`: confirms the saved server [server] that
  /// the project in [projectDir] chooses, for that folder (HUM-405).
  Future<SavedServers> confirmProjectServer(String projectDir, String server);

  /// `Terminal`: the output of the running session, and the keys on their way
  /// back (HUM-042).
  ///
  /// The first and only method of this port with a stream on both sides. The
  /// first message of [input] is a [TerminalOpen] -- by construction, not by
  /// convention: the daemon reads nothing before it.
  ///
  /// One client writes, any number watch. A second [TerminalOpen] with
  /// `readOnly: false` gets a [TerminalFinding] carrying `TERM_001` and its
  /// stream ends; the keys and resizes of a reader are dropped in the daemon,
  /// which is the side that can enforce it.
  ///
  /// The bytes in [TerminalOutput] are filtered in the daemon. This app adds
  /// no filter and registers no OSC handler on the emulator: two filters
  /// would be two promises (`docs/SECURITY.md` 3.3).
  Stream<TerminalFrame> terminal(Stream<TerminalCommand> input);

  /// `Exec`: a further shell in the running sandbox, next to the agent
  /// (HUM-299, HUM-314).
  ///
  /// An empty [command] is an interactive shell; [cols] and [rows] are the
  /// size of its terminal, 0 takes the daemon's default. The answer names the
  /// shell for [TerminalOpen.shellId]. Only a daemon that names `sandbox.exec`
  /// in its capabilities offers it. Throws a [DaemonException] with `TERM_002`
  /// when four further shells live already or the sandbox has no door for
  /// them, and with `IPC_006` when no session runs.
  ///
  /// There is no call that ends a shell: it ends with its process or with
  /// the sandbox.
  Future<ShellStarted> exec({
    String sandboxId = '',
    List<String> command = const <String>[],
    int cols = 0,
    int rows = 0,
  });

  /// `Audit(head)`: the end of the chain, without reading it end to end
  /// (HUM-051).
  ///
  /// The cheap half of the audit screen: how many records there are, what the
  /// last one hashes to, how many anchors stand beside them and when the last
  /// of those was set. It proves nothing on its own — the head hash of a chain
  /// somebody rewrote is the head hash of the rewritten chain — and that is why
  /// [auditVerify] exists next to it.
  Future<AuditHead> auditHead();

  /// `Audit(verify)`: the chain, checked record by record (HUM-050, HUM-051).
  ///
  /// Runs in the daemon and can take seconds over a long log, so a caller
  /// shows that it is waiting rather than blocking a frame on it. The answer
  /// says either that every record holds, or the first sequence number that
  /// does not and why; a chain that holds can still carry warnings about what
  /// the check could **not** prove.
  Future<AuditReport> auditVerify();

  /// `Audit(query)`: one page of records, newest first (HUM-051).
  ///
  /// Paged over [AuditPage.nextCursor], never fetched whole: the chain grows
  /// without a ceiling, and a table that loaded it all would be a table that
  /// stops working the longer the product is used.
  Future<AuditPage> auditQuery(
    AuditFilter filter, {
    int limit = auditPageSize,
    String? cursor,
  });

  /// `Audit(export)`: the daemon writes the export to [outPath] (HUM-051).
  ///
  /// **The daemon writes the file, not this application.** The chain lives
  /// beside the daemon, the app only names a path, and a JSONL export that has
  /// to be byte-identical with the source cannot travel through a second
  /// encoder on the way. The caller therefore asks a person for a path first
  /// and passes it here.
  ///
  /// [from] and [to] are the range of the table the person is looking at; both
  /// ends are inclusive, and null means no bound on that side.
  Future<AuditExport> auditExport({
    required AuditExportFormat format,
    required String outPath,
    DateTime? from,
    DateTime? to,
  });

  /// `Update(check)`: what the daemon knows about a newer release (HUM-382).
  ///
  /// With [force] false the daemon answers what it remembers, and asks
  /// GitHub first only when `update.check` is on and its last question is a
  /// day old; with [force] true it asks now. Throws a [DaemonException] with
  /// `UPDATE_001` or `UPDATE_002` when the question or the signed manifest
  /// fails. [appimage] is the AppImage this app runs from (`$APPIMAGE`),
  /// empty otherwise; only with it does the daemon know the file an update
  /// replaces, and it checks that file itself.
  Future<UpdateStatus> checkUpdate({bool force = false, String appimage = ''});

  /// `Update(apply)`: downloads, checks and installs [version] (HUM-382).
  ///
  /// Yields progress and ends with exactly one [UpdateEventInstalled]. Every
  /// refusal ends the stream with a [DaemonException] (`UPDATE_002` to
  /// `UPDATE_005`); the installed app then stays as it was. [appimage] as
  /// in [checkUpdate].
  Stream<UpdateEvent> applyUpdate(String version, {String appimage = ''});

  /// `Intercept`: reads, pauses or resumes intercepting (HUM-407).
  ///
  /// Answers with the status after the call. Every change also arrives on
  /// [subscribe] as [FlowEventInterceptChanged], for every client. Throws a
  /// [DaemonException] with `IPC_006` when the daemon has no proxy session.
  Future<InterceptStatus> intercept(InterceptOp op);

  /// `Egress`: the decision proxy behind Humanitl (HUM-511).
  ///
  /// [EgressOp.status] reads the state, [EgressOp.check] opens a tunnel
  /// through `egress.proxy` as `config.toml` names it now and the TLS
  /// handshake in it, [EgressOp.setAuth] stores [credentials]
  /// (`USER:PASSWORD`) in the keyring, [EgressOp.removeAuth] removes them.
  /// No answer carries the credentials. A failed check is no exception: the
  /// finding stands first in [EgressStatus.diagnostics]. Throws a
  /// [DaemonException] for a refusal, and `UNIMPLEMENTED` from a daemon
  /// before contract 1.41.
  Future<EgressStatus> egress(EgressOp op, {String credentials = ''});

  /// `Agents`: the agent depot (HUM-518 to HUM-521, ADR-0023).
  ///
  /// Every operation answers with the state afterwards. Install, update,
  /// login and configuration answer once their maintenance run stands; the
  /// run itself is a session with a terminal like any other. Which operation
  /// is open for an agent says [AgentDepot.actions]. Throws a
  /// [DaemonException] for a refusal, and `UNIMPLEMENTED` from a daemon
  /// before contract 1.44.
  Future<AgentsStatus> agents(AgentsOp op);

  /// `SandboxBackends`: the sandbox backends of this system with their
  /// isolation level, whether a start would pass, which one the
  /// configuration chooses and what is missing (HUM-432). Starts nothing.
  /// Throws a [DaemonException] with `IPC_006` when the daemon runs no
  /// sandbox, and `UNIMPLEMENTED` from a daemon before minor 34.
  ///
  /// The request carries the plan of this app's snapshots (HUM-440): the
  /// stored folder with its project profile, and [backend] as the backend of
  /// the session. A project that raises `sandbox.min_isolation` is thus in
  /// the list already. A daemon before 1.38 answers for the configuration
  /// without a wish.
  Future<SandboxBackendList> sandboxBackends({String? backend});

  /// `Onboarding`: the state of the first-run flow (GitHub #231), the same
  /// answer `humanitl setup` reads. `status` asks no vendor and starts
  /// nothing but the search of the backends; `finish` raises the lowest
  /// isolation level when the chosen one is stronger and records that the
  /// flow ran; `reset` forgets that, changing no setting.
  ///
  /// Null from a background service before contract 1.70, which does not
  /// know the call (`UNIMPLEMENTED`): there is no first-run state to show.
  /// Throws a [DaemonException] for a refusal, `SANDBOX_056` for a level
  /// that does not start here.
  Future<OnboardingStatus?> onboarding(OnboardingOp op);

  /// `Sandbox(ImagePull)`: pulls the image a sandbox starts from, on the
  /// explicit request of a person (HUM-439). [reference] is
  /// `name@sha256:<hex>` with the registry in the name, empty for the
  /// configured one.
  ///
  /// Pulling uses the network of the daemon directly, not through the proxy:
  /// the caller says so before it calls (`sandboxImagePullNetwork`). No start
  /// ever pulls. Throws a [DaemonException] with the daemon's diagnostic:
  /// `CONFIG_003` for a reference without digest or registry, `SANDBOX_043`
  /// when the pull fails, `SANDBOX_048` while the backend with images is not
  /// admitted, `SANDBOX_034` for a backend without images.
  ///
  /// [pullId] makes the pull cancellable (HUM-457): a UUID the caller
  /// chooses, so it can call [cancelImagePull] before the daemon answered.
  /// Empty means not cancellable. A cancelled pull throws `SANDBOX_043`.
  ///
  /// The request carries the plan of this app's snapshots (HUM-500), as
  /// [sandboxBackends] does, with [backend] as the backend of the session:
  /// the daemon pulls with the backend a start of this app would take, not
  /// only the one of the setting. A daemon before 1.40 pulls with the
  /// setting.
  Future<PulledImage> pullImage({
    String reference = '',
    String pullId = '',
    String? backend,
  });

  /// `Sandbox(CancelImagePull)`: cancels the pull started with [pullId]
  /// (HUM-457). The daemon kills the process group of the pull and answers
  /// once the pull has returned.
  ///
  /// [ImagePullCancelAnswer.cancelled] only when the daemon really
  /// interrupted the engine; false when no pull runs under the id (yet, or
  /// any more) or it finished on its own, which is no error. Throws a
  /// [DaemonException] with `IPC_005` for an id that is not a UUID, and with
  /// a `SANDBOX_043` warning when the pull did not end in time.
  Future<ImagePullCancelAnswer> cancelImagePull(String pullId);

  /// `Sandbox(AcknowledgeCloudInference)`: the person confirmed the notice on
  /// cloud inference for [agent] and [provider] (HUM-516). The daemon keeps
  /// it in its data directory, never the app; afterwards
  /// `SandboxStatus.cloudInference.acknowledged` is true for that
  /// combination. Throws a [DaemonException] with `CONFIG_003` for an id or
  /// host that is none, and with `CLI_004` from a daemon before contract
  /// 1.43, which does not know the operation.
  Future<void> acknowledgeCloudInference(String agent, String provider);

  /// `Projects(list)`: the known projects, the newest start first, with the
  /// running session (HUM-532). Throws a [DaemonException] for a refusal,
  /// and `UNIMPLEMENTED` from a daemon before the register.
  Future<List<ProjectEntry>> listProjects();

  /// `Projects(cleanup_plan)`: what a cleanup of [selection] would delete,
  /// item by item with its size, and what stays (HUM-533). Deletes nothing.
  Future<CleanupPlan> projectsCleanupPlan(CleanupSelection selection);

  /// `Projects(cleanup)`: deletes exactly the plan the person confirmed,
  /// [selection] and [digest] as that plan returned them (HUM-533). The
  /// daemon computes the plan again in the deleting transaction and refuses
  /// with `SANDBOX_054` when the digest no longer matches.
  Future<CleanupResult> projectsCleanup(
    CleanupSelection selection,
    String digest,
  );

  /// `Projects(proposal)`: the first-start screen as data for the folder
  /// [path] or the project [projectId] (HUM-536, HUM-538). [values] is a
  /// partial choice laid over the stored one; the proposal comes back
  /// computed with it, and nothing is saved.
  Future<StartProposal> projectsProposal({
    String? path,
    String? projectId,
    List<ChoiceValue> values = const <ChoiceValue>[],
  });

  /// `Projects(save_choice)`: replaces the project choice of [projectId],
  /// or of the folder [path] (contract 1.59), which the daemon registers
  /// without a start when it does not know it yet (HUM-538). Send one of
  /// both. Throws a [DaemonException] with `CONFIG_024` for a choice the
  /// daemon refuses; nothing is saved then.
  Future<ProjectEntry> projectsSaveChoice({
    String? projectId,
    String? path,
    required List<ChoiceValue> values,
  });

  /// `Sessions`: complete status snapshots of the sessions [sessionIds]
  /// (empty: every session) and of the background service (ADR-0026
  /// point 1, #148). With [follow] a new snapshot follows every change;
  /// without it the stream ends after one of each. Only a background service
  /// whose `Info.capabilities` names `sessions.status` answers it; the app
  /// asks no other one.
  Stream<SessionsEvent> sessions({
    List<String> sessionIds = const <String>[],
    bool follow = true,
  });

  /// Releases the transport. The client is unusable afterwards.
  Future<void> close();
}

/// How many audit records one page asks for. The wire default of `Query`.
const int auditPageSize = 200;

/// The daemon's answer to `Sandbox(CancelImagePull)`, mirror of
/// `SandboxEvent.ImagePullCancelled` (HUM-457).
final class ImagePullCancelAnswer {
  /// Creates the answer.
  const ImagePullCancelAnswer({required this.cancelled, this.stillRunning = 0});

  /// Nothing was interrupted: no pull runs under the id, or it ended on its
  /// own.
  static const ImagePullCancelAnswer notRunning = ImagePullCancelAnswer(
    cancelled: false,
  );

  /// True when the daemon interrupted the container engine.
  final bool cancelled;

  /// With [cancelled]: how many processes of the pull still ran after the
  /// kill; zero means nothing of it runs any more.
  final int stillRunning;
}

/// Which of the two documents an audit export writes.
enum AuditExportFormat {
  /// Every record as the chain holds it, one canonical JSON line each.
  ///
  /// This is the form the acceptance of HUM-051 measures: for a range, the
  /// file is byte-identical with the corresponding lines of `audit.jsonl`.
  jsonl,

  /// One row per record with the twelve columns of HUM-050.
  csv;

  /// The value the `Export.format` field of the contract carries.
  String get wireName => switch (this) {
    AuditExportFormat.jsonl => 'jsonl',
    AuditExportFormat.csv => 'csv',
  };

  /// The extension of the file the save dialog offers.
  String get fileExtension => switch (this) {
    AuditExportFormat.jsonl => 'jsonl',
    AuditExportFormat.csv => 'csv',
  };
}

/// The end of the audit chain (`Audit(head)`).
final class AuditHead {
  /// Creates a head.
  const AuditHead({
    this.seq = 0,
    this.hash = '',
    this.records = 0,
    this.anchors,
    this.lastAnchorAt,
  });

  /// An empty chain: nothing written, nothing anchored.
  static const AuditHead empty = AuditHead();

  /// The sequence number of the last record; 0 for an empty chain.
  final int seq;

  /// The hash of the last record as lowercase hex; empty for an empty chain.
  ///
  /// The same string `humanitl audit verify --json | jq .head` prints.
  final String hash;

  /// How many records the chain holds.
  final int records;

  /// How many anchors stand beside it, in `audit_anchors`, or null when the
  /// daemon did not report them.
  ///
  /// Null and zero are two different answers. Zero means the daemon looked
  /// and found no anchor, so every record could be cut off unnoticed; null
  /// means nobody said, which is what a daemon answers that predates the
  /// field (`AuditResponse.anchors_reported`, HUM-051).
  final int? anchors;

  /// When the last anchor was set; null when there is none or when [anchors]
  /// was not reported.
  final DateTime? lastAnchorAt;

  @override
  bool operator ==(Object other) =>
      other is AuditHead &&
      other.seq == seq &&
      other.hash == hash &&
      other.records == records &&
      other.anchors == anchors &&
      other.lastAnchorAt == lastAnchorAt;

  @override
  int get hashCode => Object.hash(seq, hash, records, anchors, lastAnchorAt);
}

/// Why a chain broke, in the words of `humanitl_audit::BreakReason`.
///
/// The wire carries `snake_case`; an unknown value becomes
/// [AuditBreakReason.unknown] rather than an exception, because a daemon that
/// learned a new reason must not take down the screen that reports it.
enum AuditBreakReason {
  /// A sequence number is missing or out of place.
  seqGap,

  /// `prev` is not the hash of the record before it.
  prevMismatch,

  /// The hash does not match the fields.
  hashMismatch,

  /// The MAC does not match the hash: the chain was rebuilt without the key.
  macMismatch,

  /// The line is not a record, or not its own canonical form.
  nonCanonicalLine,

  /// The anchor for this number names another hash.
  anchorMismatch,

  /// The file ends below an anchor.
  truncatedBelowAnchor,

  /// The daemon named a reason this app does not know.
  unknown;

  /// Reads the `snake_case` name off the wire.
  static AuditBreakReason parse(String wire) => switch (wire) {
    'seq_gap' => AuditBreakReason.seqGap,
    'prev_mismatch' => AuditBreakReason.prevMismatch,
    'hash_mismatch' => AuditBreakReason.hashMismatch,
    'mac_mismatch' => AuditBreakReason.macMismatch,
    'non_canonical_line' => AuditBreakReason.nonCanonicalLine,
    'anchor_mismatch' => AuditBreakReason.anchorMismatch,
    'truncated_below_anchor' => AuditBreakReason.truncatedBelowAnchor,
    _ => AuditBreakReason.unknown,
  };
}

/// What the check could not prove, although the chain holds.
final class AuditWarning {
  /// Creates a warning.
  const AuditWarning({required this.kind, this.records = 0});

  /// `no_hmac_key`, `unanchored_tail` or `pruned` (HUM-157).
  final String kind;

  /// For `unanchored_tail`, how many records stand behind the last anchor;
  /// for `pruned`, the number of the last record the retention run deleted.
  final int records;

  @override
  bool operator ==(Object other) =>
      other is AuditWarning && other.kind == kind && other.records == records;

  @override
  int get hashCode => Object.hash(kind, records);
}

/// The result of `Audit(verify)`.
final class AuditReport {
  /// Creates a report.
  const AuditReport({
    required this.ok,
    this.records = 0,
    this.firstBadSeq = 0,
    this.reason = AuditBreakReason.unknown,
    this.warnings = const <AuditWarning>[],
    this.diagnostic,
  });

  /// True when every record holds and no anchor lies beyond the end.
  final bool ok;

  /// How many records passed the check.
  final int records;

  /// The first sequence number that does not hold; only when [ok] is false.
  final int firstBadSeq;

  /// Why it does not hold; only when [ok] is false.
  final AuditBreakReason reason;

  /// What the check could not prove, although the chain holds.
  final List<AuditWarning> warnings;

  /// The finding of the daemon for a broken chain (`AUDIT_001`), or null.
  ///
  /// The screen shows this one and invents none of its own: the sentence that
  /// says what happened belongs to the side that read the file
  /// (`docs/UX.md` 4.4).
  final Diagnostic? diagnostic;

  @override
  bool operator ==(Object other) =>
      other is AuditReport &&
      other.ok == ok &&
      other.records == records &&
      other.firstBadSeq == firstBadSeq &&
      other.reason == reason &&
      _same(other.warnings, warnings) &&
      other.diagnostic == diagnostic;

  @override
  int get hashCode => Object.hash(
    ok,
    records,
    firstBadSeq,
    reason,
    Object.hashAll(warnings),
    diagnostic,
  );
}

/// Which records a query asks for.
final class AuditFilter {
  /// Creates a filter. Every field left out means "no bound".
  const AuditFilter({
    this.kindPrefix = '',
    this.session = '',
    this.from,
    this.to,
  });

  /// Nothing filtered.
  static const AuditFilter none = AuditFilter();

  /// Prefix of the kind, such as `flow.` or `flow.decided`.
  final String kindPrefix;

  /// The session as UUID text; empty means every session.
  final String session;

  /// Earliest timestamp, inclusive.
  final DateTime? from;

  /// Latest timestamp, inclusive.
  final DateTime? to;

  /// A copy with the named fields replaced; [clearFrom] and [clearTo] remove a
  /// bound, because null means "unchanged" here as everywhere else.
  AuditFilter copyWith({
    String? kindPrefix,
    String? session,
    DateTime? from,
    DateTime? to,
    bool clearFrom = false,
    bool clearTo = false,
  }) => AuditFilter(
    kindPrefix: kindPrefix ?? this.kindPrefix,
    session: session ?? this.session,
    from: clearFrom ? null : (from ?? this.from),
    to: clearTo ? null : (to ?? this.to),
  );

  @override
  bool operator ==(Object other) =>
      other is AuditFilter &&
      other.kindPrefix == kindPrefix &&
      other.session == session &&
      other.from == from &&
      other.to == to;

  @override
  int get hashCode => Object.hash(kindPrefix, session, from, to);
}

/// One record of the chain, as the table and the sheet show it.
final class AuditRecordRow {
  /// Creates a row.
  const AuditRecordRow({
    required this.seq,
    required this.ts,
    required this.kind,
    this.session = '',
    this.dataJson = '{}',
    this.line = '',
  });

  /// The sequence number.
  final int seq;

  /// The timestamp in the format of the log: UTC, microseconds, always `Z`.
  ///
  /// Text and not a [DateTime], because these very characters are what the
  /// hash covers. [time] is the parsed form for anybody who needs to compare.
  final String ts;

  /// The kind, such as `flow.decided`.
  final String kind;

  /// The session as UUID text, or `-` for a record that belongs to none.
  final String session;

  /// `data` of the record as a JSON object.
  final String dataJson;

  /// The complete canonical line, byte for byte as it stands in the file.
  final String line;

  /// [ts] parsed, or null when it is not a timestamp this app can read.
  DateTime? get time => DateTime.tryParse(ts)?.toUtc();

  @override
  bool operator ==(Object other) =>
      other is AuditRecordRow &&
      other.seq == seq &&
      other.ts == ts &&
      other.kind == kind &&
      other.session == session &&
      other.dataJson == dataJson &&
      other.line == line;

  @override
  int get hashCode => Object.hash(seq, ts, kind, session, dataJson, line);
}

/// One page of `Audit(query)`.
final class AuditPage {
  /// Creates a page.
  const AuditPage({
    this.rows = const <AuditRecordRow>[],
    this.nextCursor = '',
    this.total = 0,
  });

  /// Nothing loaded.
  static const AuditPage empty = AuditPage();

  /// The records, newest first.
  final List<AuditRecordRow> rows;

  /// Where the next page begins; empty when there is none.
  final String nextCursor;

  /// How many records the filter matches, as the daemon counted them.
  final int total;

  @override
  bool operator ==(Object other) =>
      other is AuditPage &&
      _same(other.rows, rows) &&
      other.nextCursor == nextCursor &&
      other.total == total;

  @override
  int get hashCode => Object.hash(Object.hashAll(rows), nextCursor, total);
}

/// What an export wrote.
final class AuditExport {
  /// Creates a result.
  const AuditExport({required this.path, this.records = 0});

  /// The file the daemon wrote.
  final String path;

  /// How many records went into it.
  final int records;

  @override
  bool operator ==(Object other) =>
      other is AuditExport && other.path == path && other.records == records;

  @override
  int get hashCode => Object.hash(path, records);
}

/// How many recorded requests a dry run looks at when the caller says
/// nothing. The number the contract itself uses (`rules.proto`).
const int dryRunScanDefault = 500;

/// The whole rule set after a `Rules` operation.
///
/// Every answer to `Rules` carries the complete set, in the order it is
/// evaluated: session rules first, then the persistent ones, then the bundled
/// ones (CONVENTIONS 4.5). [diagnostics] is what the daemon reported about the
/// operation itself -- a reload that changed something, a file it refused --
/// and is empty when there was nothing to say.
class RuleSet {
  /// Wraps [rules] and [diagnostics].
  const RuleSet({
    this.rules = const <Rule>[],
    this.diagnostics = const <Diagnostic>[],
  });

  /// An answer with no rules and nothing to report.
  static const RuleSet empty = RuleSet();

  /// Every rule, in evaluation order.
  final List<Rule> rules;

  /// What the daemon reported about the operation.
  final List<Diagnostic> diagnostics;

  /// The first diagnostic, the one a client with room for one shows.
  Diagnostic? get first => diagnostics.isEmpty ? null : diagnostics.first;

  @override
  bool operator ==(Object other) =>
      other is RuleSet &&
      _same<Rule>(rules, other.rules) &&
      _same<Diagnostic>(diagnostics, other.diagnostics);

  @override
  int get hashCode =>
      Object.hash(Object.hashAll(rules), Object.hashAll(diagnostics));
}

/// The answer to `Rules(dry_run)`.
///
/// [scanned] is how many recorded requests the daemon looked at, [matches]
/// the ones this rule alone would have matched. Both are counted, never
/// estimated: a dry run that guessed would promise more than it knows
/// (CONVENTIONS 4.13).
class DryRun {
  /// Wraps [matches] out of [scanned].
  const DryRun({this.matches = const <Flow>[], this.scanned = 0});

  /// Nothing scanned, nothing matched.
  static const DryRun empty = DryRun();

  /// The recorded requests the rule would have matched.
  final List<Flow> matches;

  /// How many recorded requests were looked at.
  final int scanned;

  @override
  bool operator ==(Object other) =>
      other is DryRun &&
      other.scanned == scanned &&
      _same<Flow>(matches, other.matches);

  @override
  int get hashCode => Object.hash(scanned, Object.hashAll(matches));
}

/// Element-wise equality; `package:collection` is not a dependency of the app
/// and `listEquals` would pull `package:flutter` into the port.
bool _same<T>(List<T> a, List<T> b) {
  if (identical(a, b)) {
    return true;
  }
  if (a.length != b.length) {
    return false;
  }
  for (int i = 0; i < a.length; i++) {
    if (a[i] != b[i]) {
      return false;
    }
  }
  return true;
}

/// One chunk of `GetBody`.
///
/// [encodingLeft] is the same in every chunk of one answer: empty when the
/// bytes are what the findings of the daemon point into — either nothing was
/// packed or the daemon took the packing off — and otherwise the name of the
/// encoding that is still on them, such as `zstd` or the chain `gzip, br`
/// (HUM-119). A view that places a finding must look at it: a span into
/// unpacked bytes lands anywhere in packed ones.
final class BodyChunk {
  /// Creates a chunk.
  const BodyChunk({
    required this.data,
    required this.last,
    this.encodingLeft = '',
  });

  /// The bytes of this chunk.
  final Uint8List data;

  /// True for the chunk that ends the body (`BodyChunk.last`).
  ///
  /// Required, not defaulted: a stream that stops without one stopped in the
  /// middle, and a client that forgets to say so turns a body cut short on
  /// the wire into a body that merely looks complete. Every answer of the
  /// daemon carries exactly one, an empty body included.
  final bool last;

  /// The encoding still on [data], empty when there is none.
  final String encodingLeft;
}

/// A daemon call failed. [diagnostic] says why in a form a person can read.
class DaemonException implements Exception {
  /// Wraps [diagnostic].
  const DaemonException(this.diagnostic);

  /// The cause, with a registered code.
  final Diagnostic diagnostic;

  /// The code of [diagnostic], for quick matching.
  String get code => diagnostic.code;

  @override
  String toString() => 'DaemonException(${diagnostic.code}: ${diagnostic.why})';
}
