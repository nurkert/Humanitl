/// The agent depot (HUM-518 to HUM-521, ADR-0023): per known agent where
/// sessions take its program from, what the depot holds, and the last
/// maintenance run.
///
/// Plain value types, read-only views of an answer of `Agents`. Which
/// operation a client may offer comes from the daemon ([AgentActions]); the
/// app decides none of it itself.
library;

import 'diagnostic.dart';

/// The two sources of an agent's program (`agents.<id>.source`).
abstract final class AgentSource {
  /// The program installed on this machine.
  static const String host = 'host';

  /// The copy in Humanitl's depot.
  static const String depot = 'depot';
}

/// The states of a maintenance run (`AgentMaintenance.state`).
abstract final class AgentRunState {
  /// The run goes on.
  static const String running = 'running';

  /// The result was taken over.
  static const String done = 'done';

  /// Nothing was taken over.
  static const String failed = 'failed';

  /// A configuration run waits for Accept or Discard.
  static const String confirm = 'confirm';

  /// The person discarded a configuration run (HUM-521).
  static const String discarded = 'discarded';

  /// The person cancelled the run (GitHub #236): nothing was taken over,
  /// and no finding stands at it.
  static const String cancelled = 'cancelled';
}

/// The tasks of a maintenance run (`AgentMaintenance.task`).
abstract final class AgentRunTask {
  /// The first install.
  static const String install = 'install';

  /// A new version, or back to one the depot holds.
  static const String update = 'update';

  /// A login with the depot's program.
  static const String login = 'login';

  /// A configuration run on a writable copy.
  static const String config = 'config';
}

/// What `Agents` is asked to do.
enum AgentsOpKind {
  /// Read the state.
  status,

  /// `agents.<id>.source`: [AgentsOp.value] is `host` or `depot`.
  setSource,

  /// Remove the depot of one agent.
  remove,

  /// The first install; [AgentsOp.value] is the version, empty for the
  /// vendor's current one.
  install,

  /// A new version or back to a held one; [AgentsOp.value] as for install.
  update,

  /// A login run.
  login,

  /// A configuration run.
  config,

  /// Take over the waiting configuration.
  configAccept,

  /// Discard the waiting configuration.
  configDiscard,

  /// The files of `config/`, read only.
  configShow,

  /// A pasted callback URL into the running login; [AgentsOp.value] is it.
  deliverCallback,

  /// `agents.encrypt_credentials` (HUM-523): [AgentsOp.value] is `true` or
  /// `false`.
  setEncryption,

  /// Cancel the running maintenance run of one agent (GitHub #236); without
  /// one nothing changes.
  cancel,
}

/// One request to `Agents`: the operation, the agent, and the one value
/// some operations take.
final class AgentsOp {
  const AgentsOp._(this.kind, {this.agent = '', this.value = ''});

  /// Read the state.
  static const AgentsOp status = AgentsOp._(AgentsOpKind.status);

  /// Read the state after asking each installed agent's vendor for its
  /// current version (GitHub #203): a person's request, the only way a
  /// request leaves while `agents.auto_update` is `off`.
  static const AgentsOp checkVersions = AgentsOp._(
    AgentsOpKind.status,
    value: _checkVersions,
  );

  static const String _checkVersions = 'check-versions';

  /// For [AgentsOpKind.status]: whether the vendors are asked first.
  bool get checksVersions =>
      kind == AgentsOpKind.status && value == _checkVersions;

  /// Set the source of [agent] to [source].
  const AgentsOp.setSource(String agent, String source)
    : this._(AgentsOpKind.setSource, agent: agent, value: source);

  /// Remove the depot of [agent].
  const AgentsOp.remove(String agent)
    : this._(AgentsOpKind.remove, agent: agent);

  /// Install [agent] in [version], empty for the vendor's current one.
  const AgentsOp.install(String agent, {String version = ''})
    : this._(AgentsOpKind.install, agent: agent, value: version);

  /// Update [agent] to [version], empty for the vendor's current one.
  const AgentsOp.update(String agent, {String version = ''})
    : this._(AgentsOpKind.update, agent: agent, value: version);

  /// Log [agent] in.
  const AgentsOp.login(String agent) : this._(AgentsOpKind.login, agent: agent);

  /// A configuration run of [agent].
  const AgentsOp.config(String agent)
    : this._(AgentsOpKind.config, agent: agent);

  /// Take over the waiting configuration of [agent]: the changes that
  /// [proposal] stands for ([AgentMaintenance.configProposal] of the list
  /// the person saw), and no others.
  const AgentsOp.configAccept(String agent, String proposal)
    : this._(AgentsOpKind.configAccept, agent: agent, value: proposal);

  /// Discard the waiting configuration of [agent].
  const AgentsOp.configDiscard(String agent)
    : this._(AgentsOpKind.configDiscard, agent: agent);

  /// The files of `config/` of [agent].
  const AgentsOp.configShow(String agent)
    : this._(AgentsOpKind.configShow, agent: agent);

  /// Deliver the pasted [url] into the running login of [agent].
  const AgentsOp.deliverCallback(String agent, String url)
    : this._(AgentsOpKind.deliverCallback, agent: agent, value: url);

  /// Cancel the running maintenance run of [agent] (GitHub #236).
  const AgentsOp.cancel(String agent)
    : this._(AgentsOpKind.cancel, agent: agent);

  /// Switch the encryption of the credential files on or off (HUM-523).
  const AgentsOp.setEncryption({required bool enabled})
    : this._(AgentsOpKind.setEncryption, value: enabled ? 'true' : 'false');

  /// For [AgentsOpKind.setEncryption]: whether it switches on.
  bool get enabled => value == 'true';

  /// The operation.
  final AgentsOpKind kind;

  /// The agent's id, empty for [AgentsOpKind.status].
  final String agent;

  /// The source, the version or the callback URL; empty otherwise.
  final String value;

  @override
  bool operator ==(Object other) =>
      other is AgentsOp &&
      other.kind == kind &&
      other.agent == agent &&
      other.value == value;

  @override
  int get hashCode => Object.hash(kind, agent, value);

  @override
  String toString() => 'AgentsOp(${kind.name}, $agent, $value)';
}

/// The operations the daemon accepts for one agent now, mirror of
/// `AgentActions`.
final class AgentActions {
  /// Creates the set.
  const AgentActions({
    this.install = false,
    this.update = false,
    this.login = false,
    this.config = false,
    this.configShow = false,
    this.remove = false,
    this.sourceHost = false,
    this.sourceDepot = false,
  });

  /// Nothing; what a daemon before contract 1.54 implies.
  static const AgentActions none = AgentActions();

  /// `install`.
  final bool install;

  /// `update`, also back to a held version.
  final bool update;

  /// `login`.
  final bool login;

  /// `config`.
  final bool config;

  /// `config_show`.
  final bool configShow;

  /// `remove`.
  final bool remove;

  /// `set_source` to `host`; false under a company lock.
  final bool sourceHost;

  /// `set_source` to `depot`.
  final bool sourceDepot;
}

/// How an agent signs in inside a login run, mirror of `AgentLoginFlow`
/// (GitHub #198).
enum AgentLoginFlow {
  /// Not known: no recipe for the isolated installation, a daemon before
  /// contract 1.65, or a value this build does not know. No sign-in form
  /// is shown.
  unknown,

  /// No stored sign-in; the agent takes an API key from Humanitl's keyring.
  apiKey,

  /// The agent prints a URL; the browser shows a code the person pastes
  /// into the terminal of the run.
  pastedCode,

  /// A device code, confirmed in the browser, with no callback into the
  /// sandbox.
  deviceCode,

  /// The agent asks in the terminal of the run for the provider and its
  /// key.
  terminalPrompt,
}

/// What an agent can do, mirror of `AgentCapabilities` (GitHub #198): the
/// daemon takes it from the adapter's description. The app keeps no list
/// of its own.
final class AgentCapabilities {
  /// Creates the capabilities.
  const AgentCapabilities({
    this.loginFlow = AgentLoginFlow.unknown,
    this.isolatedInstall = false,
    this.isolatedInstallRefused = '',
    this.ownInference = false,
    this.needsModelServer = false,
    this.fullscreenTui = false,
    this.docsUrl = '',
    this.installHint = '',
    this.ownKey = false,
    this.tokenSignIn = false,
  });

  /// How the sign-in goes.
  final AgentLoginFlow loginFlow;

  /// Whether the recipe brings an install in isolation.
  final bool isolatedInstall;

  /// Why not, when [isolatedInstall] is false; empty otherwise.
  final String isolatedInstallRefused;

  /// Whether the adapter declares providers of its own
  /// (`agents.<id>.inference = "own"`).
  final bool ownInference;

  /// Whether the agent reaches a model only through the model server
  /// Humanitl sets.
  final bool needsModelServer;

  /// Whether the agent is a fullscreen terminal program.
  final bool fullscreenTui;

  /// The agent's documentation.
  final String docsUrl;

  /// The command that installs the program on this computer.
  final String installHint;

  /// Whether the agent takes an access key of its own
  /// (`agents.<id>.api_key_ref`, GitHub #199): it speaks to its own
  /// provider. False from a daemon before contract 1.66.
  final bool ownKey;

  /// Whether the sign-in ends in a token the background service keeps
  /// (GitHub #191), Claude Code with a subscription. False from a daemon
  /// before contract 1.69.
  final bool tokenSignIn;
}

/// Where the key of a session of an agent comes from (GitHub #199), mirror
/// of `AgentDepot.key_origin`.
enum AgentKeyOrigin {
  /// No key: neither an own one nor `llm.api_key_ref`.
  none,

  /// The agent's own key, `agents.<id>.api_key_ref`.
  own,

  /// The shared fallback, `llm.api_key_ref`.
  shared,
}

/// What binds an install in isolation to its vendor (GitHub #202), mirror
/// of `AgentInstallAnchor`.
enum AgentInstallAnchor {
  /// Not known: no recipe, a version from before contract 1.67, or a daemon
  /// that does not send it.
  unknown,

  /// The vendor's signature, checked by the background service.
  signature,

  /// The vendor's list of checksums, checked by the background service.
  checksums,

  /// GitHub's digest of an immutable release, checked by the background
  /// service.
  releaseDigest,

  /// The vendor's install script, trusted over TLS like the vendor's own
  /// instructions; run only in a maintenance run.
  vendorScript;

  /// Whether the background service checked the download itself.
  bool get checked =>
      this == signature || this == checksums || this == releaseDigest;
}

/// What the background service knows about the vendor's current version
/// of an agent (GitHub #203, #125), mirror of `AgentVersionCheck`.
final class AgentVersionCheck {
  /// Creates the state.
  const AgentVersionCheck({
    this.mode = 'off',
    this.available = false,
    this.latest = '',
    this.newer = false,
    this.checkedAt = '',
    this.diagnostics = const <Diagnostic>[],
  });

  /// The effective `agents.auto_update` of the agent: `off`, `notify` or
  /// `install`.
  final String mode;

  /// Whether the vendor names a version the background service can read.
  final bool available;

  /// The version the vendor named at the last check; empty if unknown.
  final String latest;

  /// Whether [latest] is newer than the installed version.
  final bool newer;

  /// When the vendor was last asked, RFC 3339; empty if never.
  final String checkedAt;

  /// Why the last check failed (`AGENT_022`).
  final List<Diagnostic> diagnostics;

  /// The time of [checkedAt], or null.
  DateTime? get checkedAtTime => DateTime.tryParse(checkedAt);
}

/// The last automatic update of an agent (GitHub #203), mirror of
/// `AgentAutoUpdate`.
final class AgentAutoUpdate {
  /// Creates the record.
  const AgentAutoUpdate({
    required this.done,
    this.version = '',
    this.previous = '',
    this.at = '',
    this.diagnostics = const <Diagnostic>[],
  });

  /// Whether the new version was taken over; false when it failed.
  final bool done;

  /// The version it went to, or should have.
  final String version;

  /// The version before; it stays and keeps working.
  final String previous;

  /// When, RFC 3339.
  final String at;

  /// The cause of a failure.
  final List<Diagnostic> diagnostics;
}

/// A stored sign-in that ended in a token the background service keeps
/// (GitHub #191), mirror of `AgentSignIn`: its days and whether a session
/// gets it, never the token.
final class AgentSignIn {
  /// Creates the record.
  const AgentSignIn({
    this.kind = '',
    this.storedOn = '',
    this.validUntil = '',
    this.expiring = false,
    this.expired = false,
    this.used = true,
    this.usedInstead = '',
  });

  /// `subscription` for a sign-in with a subscription.
  final String kind;

  /// The day it was stored, `YYYY-MM-DD`.
  final String storedOn;

  /// The last day it is valid, `YYYY-MM-DD`.
  final String validUntil;

  /// Whether that day is at most 30 days away.
  final bool expiring;

  /// Whether it has passed.
  final bool expired;

  /// Whether a session of the agent gets it now.
  final bool used;

  /// What goes first when [used] is false: `agents.<id>.api_key_ref`,
  /// `llm.api_key_ref` or `llm.endpoint`.
  final String usedInstead;

  /// Whether it is a sign-in with a subscription.
  bool get subscription => kind == 'subscription';
}

/// A URL a login run printed, mirror of `AgentLoginUrl`.
final class AgentLoginUrl {
  /// Creates a URL.
  const AgentLoginUrl({required this.url, this.openable = false});

  /// As the agent printed it.
  final String url;

  /// True only for HTTPS to a login host of the adapter; every other URL
  /// is shown, never opened.
  final bool openable;
}

/// The one-time code of a running sign-in by device code (GitHub #236),
/// mirror of `AgentDeviceCode`: cleaned and masked by the background
/// service, good only while the run goes.
final class AgentDeviceCode {
  /// Creates a code.
  const AgentDeviceCode({required this.code, this.address});

  /// The code, as the agent printed it.
  final String code;

  /// The last address the agent printed before the code, where the person
  /// enters it; null when there was none.
  final AgentLoginUrl? address;
}

/// Why an agent rejected a pasted sign-in code (GitHub #268), the values of
/// `AgentSignInRejection.reason`.
enum AgentRejectionReason {
  /// The code is cut short: a part of it is missing.
  incomplete,

  /// The vendor did not accept the whole code: wrong, expired, already
  /// used, or from an earlier sign-in.
  notAccepted,

  /// A reason this build does not know; the app says the code was not
  /// taken.
  unknown;

  /// The value of [wire], [unknown] for any other.
  static AgentRejectionReason parse(String wire) => switch (wire) {
    'incomplete' => incomplete,
    'not_accepted' => notAccepted,
    _ => unknown,
  };
}

/// What puts the agent back into a state that takes a code after a
/// rejection (GitHub #268), the values of `AgentSignInRejection.next`.
enum AgentRejectionNext {
  /// The run still asks: a corrected code goes into the same run.
  pasteAgain,

  /// The run takes no code of this sign-in page any more: a new sign-in run
  /// brings a new page. Also every value this build does not know, since a
  /// new run always takes a code.
  newSignIn;

  /// The value of [wire], [newSignIn] for any other.
  static AgentRejectionNext parse(String wire) =>
      wire == 'paste_again' ? pasteAgain : newSignIn;
}

/// The last rejection of a pasted code in a sign-in run, mirror of
/// `AgentSignInRejection` (GitHub #268): the reason, the next step and a
/// count, never the agent's line and never the code.
final class AgentSignInRejection {
  /// Creates a rejection.
  const AgentSignInRejection({
    required this.reason,
    required this.next,
    required this.count,
  });

  /// Why the agent rejected the code.
  final AgentRejectionReason reason;

  /// What the person does next.
  final AgentRejectionNext next;

  /// How many rejections the run printed so far, from 1; a higher count
  /// than at the hand-over of a code is a rejection of that code.
  final int count;

  @override
  bool operator ==(Object other) =>
      other is AgentSignInRejection &&
      other.reason == reason &&
      other.next == next &&
      other.count == count;

  @override
  int get hashCode => Object.hash(reason, next, count);
}

/// The step a running install or update is at, mirror of `AgentRunStep`
/// (GitHub #247): a key and its named values. The app renders a key it knows
/// in the interface language and shows [AgentMaintenance.progress] for any
/// other.
final class AgentRunStep {
  /// Creates a step.
  const AgentRunStep({
    required this.key,
    this.values = const <String, String>{},
  });

  /// The key, for example `check_files`.
  final String key;

  /// The values by the name of their placeholder, for example `agent`.
  final Map<String, String> values;

  @override
  bool operator ==(Object other) =>
      other is AgentRunStep &&
      other.key == key &&
      other.values.length == values.length &&
      values.entries.every(
        (MapEntry<String, String> entry) =>
            other.values[entry.key] == entry.value,
      );

  @override
  int get hashCode => Object.hash(
    key,
    Object.hashAllUnordered(
      values.entries.map(
        (MapEntry<String, String> entry) => Object.hash(entry.key, entry.value),
      ),
    ),
  );
}

/// A changed file of a configuration run, or a file of `config/`, mirror of
/// `AgentConfigChange`.
final class AgentConfigChange {
  /// Creates a change.
  const AgentConfigChange({
    required this.path,
    this.change = 'added',
    this.keys = const <String>[],
    this.commandKeys = const <String>[],
    this.keysOmitted = 0,
    this.unchecked = '',
    this.commandKeysOmitted = 0,
  });

  /// Relative to the configuration directory.
  final String path;

  /// `added`, `changed` or `removed`.
  final String change;

  /// The changed keys, those that run commands first.
  final List<String> keys;

  /// The keys that run commands; a client highlights them.
  final List<String> commandKeys;

  /// How many further keys [keys] leaves out.
  final int keysOmitted;

  /// Why nobody searched the file for keys that run commands:
  /// `unknown_format`, `not_parsed` or `not_read`; empty for a searched file.
  final String unchecked;

  /// How many further keys that run commands [commandKeys] leaves out,
  /// because the list is too long.
  final int commandKeysOmitted;
}

/// The files a list that is too long leaves out, mirror of
/// `AgentConfigOmitted`.
final class AgentConfigOmitted {
  /// Creates the counts.
  const AgentConfigOmitted({
    this.files = 0,
    this.commandFiles = 0,
    this.commandKeys = 0,
    this.unchecked = 0,
  });

  /// Nothing left out.
  static const AgentConfigOmitted none = AgentConfigOmitted();

  /// How many files.
  final int files;

  /// How many of them hold keys that run commands.
  final int commandFiles;

  /// How many such keys those files hold.
  final int commandKeys;

  /// How many of the files nobody searched.
  final int unchecked;
}

/// The last maintenance run of an agent, mirror of `AgentMaintenance`.
final class AgentMaintenance {
  /// Creates a run.
  const AgentMaintenance({
    required this.task,
    required this.state,
    this.sandboxId = '',
    this.version = '',
    this.previous = '',
    this.diagnostics = const <Diagnostic>[],
    this.loginUrls = const <AgentLoginUrl>[],
    this.callbackPaste = false,
    this.configChanges = const <AgentConfigChange>[],
    this.progress = '',
    this.deviceCode,
    this.step,
    this.signInRejection,
    this.configProposal = '',
    this.configDir = '',
    this.configChangesOmitted = AgentConfigOmitted.none,
  });

  /// The sandbox of the run; empty when no run was needed.
  final String sandboxId;

  /// One of [AgentRunTask].
  final String task;

  /// One of [AgentRunState].
  final String state;

  /// The version `current` names after the run; empty before and after a
  /// failure.
  final String version;

  /// The version before; empty at the first install.
  final String previous;

  /// What the daemon had to say.
  final List<Diagnostic> diagnostics;

  /// The URLs a login printed so far.
  final List<AgentLoginUrl> loginUrls;

  /// Whether a client shows the field for a callback URL.
  final bool callbackPaste;

  /// The changes waiting for Accept or Discard.
  final List<AgentConfigChange> configChanges;

  /// The last line a running install or update printed, cleaned and with
  /// secrets masked by the background service (GitHub #231); empty when the
  /// run does not go on, printed nothing yet, or keeps no output.
  final String progress;

  /// The one-time code of a running sign-in by device code (GitHub #236);
  /// null before the agent printed it, after the run and for every other
  /// run.
  final AgentDeviceCode? deviceCode;

  /// The step of a running install or update next to [progress]
  /// (GitHub #247); null for any other run and from a background service
  /// before protocol 1.74.
  final AgentRunStep? step;

  /// The last rejection of a pasted code in a sign-in run (GitHub #268);
  /// null before any, after a sign-in that went through, for every other
  /// run and from a background service before protocol 1.75.
  final AgentSignInRejection? signInRejection;

  /// Stands for exactly the changes in [configChanges]; goes back with
  /// [AgentsOp.configAccept].
  final String configProposal;

  /// The directory on this computer where the changed files wait.
  final String configDir;

  /// The changed files [configChanges] leaves out, because the list is too
  /// long. With one that holds keys that run commands the daemon refuses to
  /// take the changes over ([configAcceptable]).
  final AgentConfigOmitted configChangesOmitted;

  /// Whether the run goes on.
  bool get running => state == AgentRunState.running;

  /// Whether a background service before protocol 1.80 sent the waiting
  /// changes: it gives them no [configProposal] a consent could name.
  bool get configOfEarlierDaemon =>
      state == AgentRunState.confirm && configProposal.isEmpty;

  /// Whether the waiting changes can be taken over. The daemon refuses a
  /// list that lacks keys that run commands, with their file or in a listed
  /// one.
  bool get configAcceptable =>
      configProposal.isNotEmpty &&
      configChangesOmitted.commandFiles == 0 &&
      configChanges.every(
        (AgentConfigChange file) => file.commandKeysOmitted == 0,
      );
}

/// One agent in the depot, mirror of `AgentDepot`.
final class AgentDepot {
  /// Creates an entry.
  const AgentDepot({
    required this.agent,
    required this.displayName,
    this.source = AgentSource.host,
    this.origin = 'default',
    this.lockedBy = '',
    this.depotSupported = false,
    this.version = '',
    this.signature = '',
    this.loggedIn = false,
    this.lastWriteback = '',
    this.sizeBytes = 0,
    this.inUse = false,
    this.diagnostics = const <Diagnostic>[],
    this.maintenance,
    this.configFiles = const <AgentConfigChange>[],
    this.configFilesOmitted = AgentConfigOmitted.none,
    this.versions = const <String>[],
    this.actions = AgentActions.none,
    this.credentialWriteback = true,
    this.credentialsEncrypted = false,
    this.capabilities,
    this.keyOrigin = AgentKeyOrigin.none,
    this.keyRef = '',
    this.installAnchor = AgentInstallAnchor.unknown,
    this.installPath = '',
    this.versionCheck,
    this.autoUpdate,
    this.signIn,
    this.usesModelServer = false,
    this.usesStoredKey = false,
  });

  /// The id, as in `agents.<id>`.
  final String agent;

  /// The name to show.
  final String displayName;

  /// The effective source, [AgentSource.host] or [AgentSource.depot].
  final String source;

  /// Where it comes from: `default`, `agents.source`, `agents.<id>.source`
  /// or `policy`.
  final String origin;

  /// The policy that locks the source; empty without a lock.
  final String lockedBy;

  /// Whether the adapter brings a recipe for the depot.
  final bool depotSupported;

  /// The installed version; empty without.
  final String version;

  /// The result of the signature check: `verified` or `unsigned`.
  final String signature;

  /// Whether the depot holds a login.
  final bool loggedIn;

  /// `<RFC 3339> session <id>` of the last write-back; empty without.
  final String lastWriteback;

  /// The bytes of every file of the depot.
  final int sizeBytes;

  /// Whether a session uses the depot now.
  final bool inUse;

  /// What the daemon has to say about the depot.
  final List<Diagnostic> diagnostics;

  /// The last maintenance run in this daemon, or null.
  final AgentMaintenance? maintenance;

  /// The files of `config/`, only in the answer to `config_show`.
  final List<AgentConfigChange> configFiles;

  /// The files [configFiles] leaves out, because the list is too long.
  final AgentConfigOmitted configFilesOmitted;

  /// The versions the depot holds, newest first.
  final List<String> versions;

  /// What a client may offer now.
  final AgentActions actions;

  /// The effective `agents.<id>.credential_writeback`, as the daemon reads
  /// it.
  final bool credentialWriteback;

  /// Whether the credential file lies encrypted in the depot (HUM-523), as
  /// the depot says on disk.
  final bool credentialsEncrypted;

  /// What the agent can do, from its adapter (GitHub #198); null from a
  /// daemon before contract 1.65.
  final AgentCapabilities? capabilities;

  /// Where the key of a session of this agent comes from (GitHub #199);
  /// [AgentKeyOrigin.none] from a daemon before contract 1.66.
  final AgentKeyOrigin keyOrigin;

  /// The reference of [keyOrigin], never the key; empty without one.
  final String keyRef;

  /// What binds the install to its vendor (GitHub #202): the installed
  /// version's, otherwise that of the path an install would take now;
  /// [AgentInstallAnchor.unknown] from a daemon before contract 1.67.
  final AgentInstallAnchor installAnchor;

  /// The effective `agents.<id>.install`, `verified` or `vendor-script`;
  /// empty from a daemon before contract 1.67.
  final String installPath;

  /// What is known about a newer version (GitHub #203); null from a
  /// daemon before contract 1.68.
  final AgentVersionCheck? versionCheck;

  /// The last automatic update while it is recent (GitHub #203); null
  /// without one.
  final AgentAutoUpdate? autoUpdate;

  /// A stored sign-in with a token (GitHub #191); null without one and from
  /// a daemon before contract 1.69.
  final AgentSignIn? signIn;

  /// Whether a session of it uses the configured model server (GitHub #320).
  /// Then it needs no login of its own; false from a daemon before contract
  /// 1.79.
  final bool usesModelServer;

  /// Whether a session of it uses a stored access key at its own vendor
  /// (GitHub #320), so that it needs no login either; false from a daemon
  /// before contract 1.79.
  final bool usesStoredKey;

  /// Whether no login is missing: one is stored, the configured model server
  /// serves the agent, or it uses a stored access key. The background service
  /// decides all three.
  bool get needsNoSignIn => loggedIn || usesModelServer || usesStoredKey;

  /// The newer version the vendor named, or empty.
  String get newerVersion {
    final AgentVersionCheck? check = versionCheck;
    return installed && check != null && check.newer ? check.latest : '';
  }

  /// Whether the agent takes an access key of its own.
  bool get takesOwnKey => capabilities?.ownKey ?? false;

  /// The sign-in form the capabilities declare; [AgentLoginFlow.unknown]
  /// without them.
  AgentLoginFlow get loginFlow =>
      capabilities?.loginFlow ?? AgentLoginFlow.unknown;

  /// The time of [lastWriteback], or null when it names none the app can
  /// read; the daemon writes `<RFC 3339> session <id>`.
  DateTime? get lastWritebackAt =>
      DateTime.tryParse(lastWriteback.split(' session ').first);

  /// The session of [lastWriteback]; empty without.
  String get lastWritebackSession {
    final int at = lastWriteback.indexOf(' session ');
    return at < 0 ? '' : lastWriteback.substring(at + ' session '.length);
  }

  /// Whether a company policy locks the source.
  bool get locked => lockedBy.isNotEmpty;

  /// Whether a version is installed.
  bool get installed => version.isNotEmpty;

  /// Whether the vendor's signature was checked at install.
  bool get signatureVerified => signature == 'verified';

  /// The held versions other than the installed one: the way back.
  List<String> get olderVersions => <String>[
    for (final String held in versions)
      if (held != version) held,
  ];
}

/// The encryption of the depot's credential files (HUM-523), mirror of
/// `CredentialEncryption`.
final class CredentialEncryption {
  /// Creates the state.
  const CredentialEncryption({
    this.enabled = false,
    this.configured = false,
    this.keyring = false,
    this.diagnostics = const <Diagnostic>[],
  });

  /// Whether the files are written encrypted now, as the depot says.
  final bool enabled;

  /// `agents.encrypt_credentials` in `config.toml`.
  final bool configured;

  /// Whether this system has a keyring the daemon can ask.
  final bool keyring;

  /// No keyring, or a hand edit of `config.toml` not yet followed.
  final List<Diagnostic> diagnostics;
}

/// The state of every known agent, mirror of `AgentsStatus`.
final class AgentsStatus {
  /// Creates the state.
  const AgentsStatus({this.agents = const <AgentDepot>[], this.encryption});

  /// No agent known.
  static const AgentsStatus none = AgentsStatus();

  /// In the order of `agents.<id>`.
  final List<AgentDepot> agents;

  /// The encryption of the credential files; null from a daemon before
  /// contract 1.56, and then no switch is shown.
  final CredentialEncryption? encryption;

  /// The entry of [agent], or null.
  AgentDepot? of(String agent) {
    for (final AgentDepot entry in agents) {
      if (entry.agent == agent) {
        return entry;
      }
    }
    return null;
  }
}
