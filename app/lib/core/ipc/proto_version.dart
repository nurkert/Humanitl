/// The protocol version this app speaks, mirror of `PROTO_MAJOR`,
/// `PROTO_MINOR` and `TOKEN_METADATA_KEY` in `humanitl-ipc`.
///
/// The daemon reports its own pair in `Info`; a different major means the two
/// sides disagree about the shape of the contract and the app refuses to go on
/// (`DAEMON_002`). A different minor is fine: minors are additive.
library;

/// Version constants of the `humanitl.v1` contract.
abstract final class ProtoVersion {
  /// Major version. Must equal `Info.proto_major`.
  static const int major = 1;

  /// Minor version. Informational: minors are additive, so an app with an
  /// older minor keeps working against a newer daemon and simply does not
  /// read the newer fields. Raised to 1 with the rule test operation, the
  /// truncated-findings flag and the domain info (HUM-023 to HUM-031), to 2
  /// with the endpoint probe (HUM-039), to 3 with the sandbox snapshot —
  /// mounts, environment, command line and the `Plan` operation (HUM-040) —
  /// and to 5 with `FlowSummary.meta`, the mark on a request the proxy
  /// answered itself, which the history reads (HUM-103). Minor 4 is skipped
  /// on this side on purpose: the five fields of the per-session start
  /// (HUM-067) have no reader in the app yet. Minor 6 is skipped for the same
  /// reason: the session summary of a sandbox run — the diff over the project,
  /// the secret scan across it and the symlinks leaving it (HUM-043) — arrives
  /// on the wire and has no reader here until the sheet that shows it is
  /// built, and so is minor 7, the notice beside the terminal bytes (HUM-042).
  /// Raised to 8 with `FlowSummary.apex`, the registrable domain of the host,
  /// which the queue groups by and the rule scope writes into a rule
  /// (HUM-091). Raised to 9 with the unpacked body: `BodyRef.content_encoding`
  /// names the encoding of the recorded bytes, `BodyRef.decoded` asks `GetBody`
  /// to take it off, and `BodyChunk.encoding_left` says what is still on the
  /// bytes that arrive, which is what places a finding of a brotli body at its
  /// column (HUM-119). Raised to 10 with the note of a decision:
  /// `FlowSummary.decision_note` carries the sentence the person wrote to the
  /// agent when they blocked, and the history detail shows it under the
  /// decision (HUM-117). Raised to 11 with the service in the row:
  /// `FlowSummary.catalog_id` carries the id of the catalog entry the daemon
  /// found for the host, and the queue names a group after the service it
  /// stands for instead of after one of its hosts (HUM-094). Raised to 12
  /// with the `Audit` service in the daemon: `verify` with key and anchors,
  /// `head`, `query` and `export` answer, and the audit screen reads
  /// `AuditResponse.anchors_reported` to tell "no anchors" from "not
  /// reported" (HUM-156). Raised to 13 with the trail of open findings:
  /// "Send anyway" sends `DecideRequest.acknowledged_findings`, and the
  /// history detail reads `FlowSummary.unresolved_findings` to say how many
  /// findings left unresolved (HUM-160). Raised to 14 with the refused
  /// attempts: `SandboxEvent.refusals` and `SandboxEvent.Status.refusals`
  /// carry what the filter refused the agent, counted by family and type,
  /// and the isolation tab of the sandbox screen shows them (HUM-138).
  /// Minor 15, the time of the audit head (HUM-162), has no reader here yet.
  /// Raised to 16 with the hard block in the row: `FlowSummary.send_refusal`
  /// carries `HOLD_004` while a held request may leave only edited, and the
  /// release valve reads it after a resync (HUM-159). Raised to 17 with the
  /// settings form: `GetConfig` answers with `ConfigSnapshot.values_json` and
  /// `config_path`, the probe sends `api_key` or `use_stored_key` and reads
  /// `key_sent`, and `LlmKey` stores, reports and removes the access key
  /// (HUM-069, HUM-140). Raised to 18 with `ProbeLlmResponse.answer`: when no
  /// model list came, the probe line of the setup screen says what came back
  /// (status and content type) instead of "0 models" (HUM-283). Raised to 19
  /// with `SandboxRequest.retire_if_idle`: from that minor on the restart
  /// button of the status bar lets the daemon decide atomically whether a
  /// session holds it, through `humanitl daemon retire-if-idle`, and only for
  /// an older daemon asks `Sandbox(Status)` itself (HUM-284). Raised to 20
  /// with the saved model servers: the switcher of the settings and of the
  /// status bar reads `LlmServers`, `LlmKey` names a server, the probe of a
  /// saved server sends `ProbeLlmRequest.server`, and a form value for the
  /// active server's view carries `SetConfigRequest.expected_server`
  /// (HUM-289). Minor 21, the source of the project folder (HUM-293), has no
  /// reader here: the app sends no folder and writes `sandbox.work_dir`
  /// instead. Raised to 22 with `SandboxEvent.Status.llm`: the isolation tab
  /// draws the line of the model passthrough red while the daemon says the
  /// model cannot be reached (`LLM_001`, HUM-251). Raised to 23 with
  /// further shells: the terminal pane opens one with `Exec` when
  /// `Info.capabilities` names `sandbox.exec` and shows it as a tab through
  /// `TerminalInput.Open.shell_id` (HUM-314). Raised to 24 with
  /// `BlockReason.clientAborted`: the history writes "aborted" for a flow
  /// whose client gave up the TLS connection to the proxy before there was
  /// anything to decide, instead of a block nobody made (HUM-316). Raised to
  /// 25 with the disposable sandbox: the start sends `Start.sandbox_mode`
  /// when `Info.capabilities` names `sandbox.disposable`, and the changes
  /// panel reads `SandboxEvent.changes` and answers with `apply_changes` or
  /// `discard_changes` (HUM-351); 26 because the panel names every confirmed
  /// conflict in `ApplyChanges.overwrite_ids` instead of setting `overwrite`
  /// for the whole call (HUM-351). Raised to 27 with the disposable sandbox
  /// as the default: the switch and the settings row read
  /// `SandboxEvent.Status.sandbox_mode` and `sandbox_mode_notice`, and the
  /// form writes `sandbox.mode` (HUM-357). Raised to 28 with the server per
  /// project and profile: the sandbox header reads
  /// `SandboxEvent.Status.llm_server` and shows the session's saved server
  /// with the source of the choice, and the server list of the settings reads
  /// `LlmServer.profiles` (HUM-400).
  /// Raised to 29 with what really runs: the mounts tab and the command sheet
  /// read `Status.policy_text`, `Mount.profile_path`, `MOUNT_MODE_DENIED` and
  /// `Status.backend` (HUM-376).
  /// Raised to 30 with updates from inside the app: the status bar notice
  /// reads `Update(check)` and installs with `Update(apply)`, and the
  /// settings row "Check now" asks with `force` (HUM-382).
  /// Raised to 31 with the pause of intercepting: the header pill reads and
  /// sets `Intercept` behind `intercept.pause` and follows
  /// `FlowEvent.intercept`, and the history names `DECISION_SOURCE_PAUSED`
  /// (HUM-407).
  /// Raised to 32 with the model servers thought anew: the Models category
  /// edits each server with `LlmServers(edit)`, sets "Who uses which server"
  /// with `assign` and reads `LlmServerList.profiles` and `.project`, and the
  /// start asks once with `confirm_project` while
  /// `LlmServerChoice.unconfirmed` is set (HUM-405).
  /// Raised to 35 with the doctor per sandbox backend: the machine row
  /// reads `DoctorReport.backends` and shows the lines grouped by backend
  /// (HUM-436). The number covers 33 and 34 as well, which were not raised
  /// here on their own.
  /// Raised to 36 with the image as the root of the sandbox: the mounts tab
  /// names `MOUNT_MODE_IMAGE` "image", and the SANDBOX_043 card pulls with
  /// `Sandbox(ImagePull)` after saying that the network is used directly
  /// (HUM-439).
  /// Raised to 37 with the cancel of a pull: the SANDBOX_043 card sends
  /// `ImagePull.pull_id` and cancels with `Sandbox(CancelImagePull)`
  /// (HUM-457).
  /// Raised to 38 with the backend per session: the sandbox screen sends the
  /// chosen backend as `Plan.backend` with every snapshot, asks
  /// `SandboxBackends` with the same plan, and reads
  /// `SandboxBackendList.auto_backend` for the segment "Automatic"
  /// (HUM-440).
  /// Raised to 40 with the backend of the session for a pull: the
  /// SANDBOX_043 card sends the plan of the snapshots, with the chosen
  /// backend, as `ImagePull.plan` (HUM-500). The number covers 39 as well,
  /// which was not raised here on its own.
  /// Raised to 41 with the decision proxy behind Humanitl: the settings
  /// section "Decision proxy" reads and writes through `Egress`, and the
  /// isolation tab reads `SandboxEvent.Status.egress` (HUM-511).
  /// Raised to 42 with the ask mode `upstream`: the settings offer it as a
  /// fourth choice, the isolation tab reads `SandboxEvent.Status.ask_mode`
  /// for the mode line, and the history names `DECISION_SOURCE_UPSTREAM`
  /// (HUM-512).
  /// Raised to 43 with the notice on cloud inference: the sandbox header
  /// reads `SandboxEvent.Status.cloud_inference` for its orange tag, and the
  /// first start per agent and provider confirms through
  /// `SandboxRequest.acknowledge_cloud_inference` (HUM-516).
  /// Raised to 47 with the settings catalog: the settings draw categories,
  /// order, names and help from `ConfigSnapshot.catalog` and reload on
  /// `FlowEvent.config_changed` (HUM-534). 44 to 46 have no reader here.
  /// Raising the number without a reader would claim otherwise.
  /// Raised to 50 with the field without a value: `FixAction.edit_setting`
  /// opens the same field or folder chooser as an empty `ChangeSetting` of
  /// a daemon before 1.50, which the app still reads that way (HUM-507).
  /// 48 and 49 have no reader here.
  /// Raised to 51 with `UPSTREAM_ERROR_PROXY_CLOSED`: a failed flow says
  /// that the connection through the decision proxy closed without an
  /// answer, by the proxy or the target behind it, instead of a connection
  /// error (HUM-555).
  /// Raised to 54 with the settings section "Agents": it reads and writes
  /// through `Agents`, switches its buttons by `AgentDepot.actions` and
  /// offers the way back from `AgentDepot.versions` (HUM-521). 52 and 53
  /// have no reader here of their own; 54 is the first this app reads.
  /// Raised to 56 with the encrypted credential files of the depot: the
  /// section "Agents" shows `AgentsStatus.encryption` as a switch and calls
  /// `AgentsRequest.set_encryption`, and each card says whether its
  /// credential file is encrypted (HUM-523). 55 has no reader here.
  /// Raised to 58 with the start window: a start of a known project sends
  /// `Start.project_id`, and the daemon takes the folder from its register
  /// instead of the cleaned display path (HUM-537). 57 has no reader here.
  /// Raised to 59 with the first-start screen: "Start" saves the choice of
  /// a folder the register does not know yet by its path
  /// (`SaveChoice.path`) before the first start (HUM-538).
  /// Raised to 60 with `humanitl app`: the event stream of the app carries
  /// `SubscribeRequest.desktop_app`, and the start window preselects the
  /// folder of `FlowEvent.open_in_app` (HUM-539).
  /// Raised to 62 with the session that runs without a terminal: the entry
  /// under "Running" in the start window reads
  /// `ProjectEntry.terminal_clients` and says when no terminal hangs on it
  /// (#13). 61 has no reader here.
  /// Raised to 63 with the mark of a saved model server in the own network:
  /// the server card reads `LlmServer.local` and writes it with
  /// `LlmServersRequest.Edit.local` (#115).
  /// Raised to 65 with the capabilities of an agent: the guided setup reads
  /// the sign-in form and the own providers from `AgentDepot.capabilities`
  /// (GitHub #198). 64 has no reader here.
  /// Raised to 66 with the key per agent: the app reads
  /// `AgentCapabilities.own_key` and `AgentDepot.key_origin` and sends
  /// `LlmKeyRequest.agent` only for an agent that declared `own_key`
  /// (GitHub #199).
  /// Raised to 67 with the anchor of an install: the section Agents and the
  /// guided setup read `AgentDepot.install_anchor` (GitHub #202).
  /// Raised to 68 with the version check of an agent installed in
  /// isolation: the section Agents and the guided setup read
  /// `AgentDepot.version_check` and `AgentDepot.auto_update`, and "Check for
  /// updates" sends `AgentsRequest.Status.check_versions` (GitHub #203).
  /// Raised to 69 with the subscription sign-in of Claude Code: the guided
  /// setup reads `AgentDepot.sign_in` (GitHub #191).
  /// Raised to 70 with `Onboarding`, the state of the first-run flow, and
  /// `AgentMaintenance.progress` (GitHub #231).
  /// Raised to 71 with the device code of a sign-in and its cancel: the
  /// first-run flow reads `AgentMaintenance.device_code`, and "Later" sends
  /// `AgentsRequest.cancel` (GitHub #236).
  /// Raised to 72 with the light form of the first-run state: while a run
  /// goes, the first-run flow polls `Onboarding` with
  /// `OnboardingRequest.Status.light`, which measures no sandbox backend
  /// (GitHub #237).
  /// Raised to 73 with the question about agent updates: the first-run
  /// flow reads `OnboardingStatus.agent_updates` and
  /// `OnboardingAgent.version_check_host` and writes the answer with
  /// `SetConfig` (`agents.auto_update`, GitHub #223).
  /// Raised to 74 with the step of a running install or update: the
  /// first-run flow and the agent run panel read `AgentMaintenance.step`
  /// and show a known step in the interface language (GitHub #247).
  /// Raised to 75 with the rejection of a pasted code: the first-run flow
  /// and the agent run panel read `AgentMaintenance.sign_in_rejection` and
  /// name the reason with a working next step (GitHub #268).
  /// Raised to 76 with the end of the container isolation level: `image_pull`,
  /// `cancel_image_pull` and `SandboxBackend.runtimes` are gone, and a saved
  /// choice of it is refused with `SANDBOX_057` (GitHub #297). The first-run
  /// flow reads `OnboardingStatus.removed_level` and says with
  /// `Finish.level_chosen` whether the person chose the level. It also
  /// reads `OnboardingAgent.cannot_start` and shows the row of an installed
  /// agent that would not start as failed (GitHub #307).
  /// Raised to 77 with the length of a hidden header value: the request card
  /// and the history read `Header.hidden_length` and `Header.hidden_unusual`
  /// (GitHub #312).
  /// Raised to 79 with the agent that needs no sign-in of its own: the
  /// agents page and the first-run flow read `uses_model_server` and
  /// `uses_stored_key` of `AgentDepot` and `OnboardingAgent` (GitHub #320).
  /// Raised to 80 with the files of a configuration run nobody searched for
  /// keys that run commands: the list of changes reads
  /// `AgentConfigChange.unchecked`.
  static const int minor = 80;

  /// `major.minor` as text.
  static const String text = '$major.$minor';

  /// Metadata key that carries the session token on every call.
  static const String tokenMetadataKey = 'x-humanitl-token';

  /// True when a daemon with [daemonMajor] can be talked to.
  static bool isCompatible(int daemonMajor) => daemonMajor == major;
}
