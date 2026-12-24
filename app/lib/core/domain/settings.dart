/// The configuration as the settings form reads it, and the state of the
/// access key (HUM-069, HUM-140).
///
/// Plain value types and no freezed: both are read-only views of an answer of
/// the daemon, and neither is ever copied with a change. The form writes
/// through `SetConfig` and `LlmKey` and then asks again.
library;

import 'diagnostic.dart';
import 'disposable.dart';

/// The keys the settings form writes, in the order the form shows them.
///
/// The same list as `FORM_KEYS` in `daemon/crates/ipc/src/config_rpc.rs`;
/// the daemon refuses every other key with `CONFIG_014`. The access key is not
/// among them: it goes through `LlmKey` and never into `config.toml`.
abstract final class FormKeys {
  /// Seconds a held request waits for a decision.
  static const String holdTimeoutSecs = 'hold.timeout_secs';

  /// Where a held request is asked: `ui`, `terminal` or `none`.
  static const String holdAskMode = 'hold.ask_mode';

  /// The language of the interface: `en` or `de`.
  static const String uiLanguage = 'ui.language';

  /// The appearance: `dark`, `light` or `system`.
  static const String uiTheme = 'ui.theme';

  /// Whether the desktop announces a waiting request.
  static const String uiNotifications = 'ui.notifications';

  /// The project directory mounted as `/work`.
  static const String sandboxWorkDir = 'sandbox.work_dir';

  /// The OpenAI-compatible endpoint of the model.
  static const String llmEndpoint = 'llm.endpoint';

  /// The models the endpoint offers; the first is the agent's default.
  static const String llmModels = 'llm.models';

  /// Whether the daemon trusts the certificate store of the system on its
  /// way to a target, such as a company CA (HUM-257).
  static const String tlsTrustSystemStore = 'tls.trust_system_store';

  /// The agent the next session starts. Which ids exist, and their names,
  /// only the daemon knows: the choices of this entry in its catalog
  /// (GitHub #198).
  static const String agentAdapter = 'agent.adapter';

  /// The program every adapter starts instead of its own. Not in [all]: the
  /// form has no field for it.
  static const String agentCommand = 'agent.command';

  /// All of them.
  static const List<String> all = <String>[
    holdTimeoutSecs,
    holdAskMode,
    uiLanguage,
    uiTheme,
    uiNotifications,
    sandboxWorkDir,
    llmEndpoint,
    llmModels,
    tlsTrustSystemStore,
    agentAdapter,
    sandboxMode,
    updateCheck,
    sandboxBackend,
    egressProxy,
    egressProxyCa,
    egressProxyResolve,
    llmCloud,
  ];

  /// Whether the background service keeps agents installed in isolation up
  /// to date (GitHub #203): `off` (the default), `notify` or `install`. The
  /// first-run flow asks it once (GitHub #223). Not in [all]: the settings
  /// sheet has no field of its own for it; its row comes from the catalog.
  static const String agentsAutoUpdate = 'agents.auto_update';

  /// The cloud lock (GitHub #113): `allow` (the default) or `block`, local
  /// inference only. Over all levels the strictest value applies.
  static const String llmCloud = 'llm.cloud';

  /// Whether Setup contacts the saved model server by itself when it opens
  /// (GitHub #206). Default false: then only a click contacts it. Not in
  /// [all]: the settings sheet has no field of its own for it; its row comes
  /// from the catalog.
  static const String llmCheckOnSetup = 'llm.check_on_setup';

  /// The values of [llmCloud], in the order the form shows them.
  static const List<String> llmCloudValues = <String>['allow', 'block'];

  /// The decision proxy behind Humanitl, `http://HOST:PORT`; empty means
  /// none (HUM-511, ADR-0022). Effective after a daemon restart.
  static const String egressProxy = 'egress.proxy';

  /// The absolute path of the PEM with the decision proxy's CA (HUM-511).
  static const String egressProxyCa = 'egress.proxy_ca';

  /// Who resolves the target's name behind the decision proxy: `proxy` (the
  /// default) or `humanitl` (HUM-511).
  static const String egressProxyResolve = 'egress.proxy_resolve';

  /// The reference to the decision proxy's credentials. Not in [all]: the
  /// form sets it only through `Egress`, never through `SetConfig`.
  static const String egressProxyAuthRef = 'egress.proxy_auth_ref';

  /// Whether the daemon asks GitHub once a day, at most, for a newer release
  /// (HUM-382). Default true.
  static const String updateCheck = 'update.check';

  /// Where the agent's changes go: `auto` (the default), `direct` or
  /// `disposable` (HUM-350, HUM-357). In `FORM_KEYS` of the daemon since
  /// HUM-357; the app also reads it as the default of the switch
  /// "Disposable" at the start (HUM-351).
  static const String sandboxMode = 'sandbox.mode';

  /// The values of [sandboxMode], in the order the form shows them.
  static const List<String> sandboxModes = <String>[
    'auto',
    'direct',
    'disposable',
  ];

  /// The sandbox backend of the next session: `auto` (the default) or one
  /// of the names `SandboxBackends` lists (HUM-440). Which names exist and
  /// which of them may be chosen, only the daemon says.
  static const String sandboxBackend = 'sandbox.backend';

  /// The value of [sandboxBackend] that leaves the choice to the daemon.
  static const String sandboxBackendAuto = 'auto';

  /// The reference to the access key, as the daemon names it in the
  /// `ChangeSetting` fix of `LLM_002` (HUM-275).
  ///
  /// Not in [all]: the form never writes it through `SetConfig`. Its field in
  /// the form is the access key, which goes through `LlmKey`.
  static const String llmApiKeyRef = 'llm.api_key_ref';

  /// Every key the settings sheet shows a field for, so a `ChangeSetting` on
  /// one of them can open the sheet at that field (HUM-275). A key outside
  /// this set keeps the badge that names it. [sandboxWorkDir] is in the set,
  /// but its fix stays with the folder chooser of the screen (HUM-262).
  static const Set<String> shownInSheet = <String>{
    ...all,
    llmApiKeyRef,
    egressProxyAuthRef,
  };
}

/// The effective configuration, mirror of `ConfigSnapshot` (HUM-069).
///
/// [values] is the configuration as one JSON object, nested by group. The
/// typed getters below read the keys of the form and fall back to the default
/// of the schema when a value is missing or of the wrong shape: a daemon that
/// answers with less never takes the form down.
final class ConfigValues {
  /// Creates a snapshot.
  const ConfigValues({
    this.values = const <String, Object?>{},
    this.origins = const <String, String>{},
    this.configPath = '',
    this.diagnostics = const <Diagnostic>[],
  });

  /// A snapshot that knows nothing; every getter answers its default.
  static const ConfigValues empty = ConfigValues();

  /// The configuration, nested by group as in `config.toml`.
  final Map<String, Object?> values;

  /// Where each value comes from: `default`, `global`, `env`, …
  final Map<String, String> origins;

  /// The `config.toml` that `SetConfig` writes; empty for a daemon without
  /// one, such as the fake.
  final String configPath;

  /// What the daemon reported while loading.
  final List<Diagnostic> diagnostics;

  /// The value at a dotted key such as `hold.timeout_secs`, or null.
  Object? at(String key) {
    Object? cursor = values;
    for (final String part in key.split('.')) {
      if (cursor is Map<String, Object?>) {
        cursor = cursor[part];
      } else {
        return null;
      }
    }
    return cursor;
  }

  String _text(String key, String fallback) => switch (at(key)) {
    final String text => text,
    _ => fallback,
  };

  /// `hold.timeout_secs`, default 300.
  int get holdTimeoutSecs => switch (at(FormKeys.holdTimeoutSecs)) {
    final int seconds => seconds,
    _ => 300,
  };

  /// `hold.ask_mode`, default `ui`.
  String get holdAskMode => _text(FormKeys.holdAskMode, 'ui');

  /// `ui.language`, default `en`.
  String get uiLanguage => _text(FormKeys.uiLanguage, 'en');

  /// `ui.theme`, default `dark`.
  String get uiTheme => _text(FormKeys.uiTheme, 'dark');

  /// `ui.notifications`, default true.
  bool get uiNotifications => switch (at(FormKeys.uiNotifications)) {
    final bool on => on,
    _ => true,
  };

  /// `ui.status_fields`, the fields of the status line and the chip row
  /// (ADR-0026 point 2, #148); null when the key is not set, which means all
  /// nine.
  List<String>? get uiStatusFields => switch (at('ui.status_fields')) {
    final List<Object?> names => <String>[
      for (final Object? name in names)
        if (name is String) name,
    ],
    _ => null,
  };

  /// `tls.trust_system_store`, default true (HUM-257).
  bool get tlsTrustSystemStore => switch (at(FormKeys.tlsTrustSystemStore)) {
    final bool on => on,
    _ => true,
  };

  /// `update.check`, default false (HUM-382; off since GitHub #204: no
  /// request leaves on its own).
  bool get updateCheck => switch (at(FormKeys.updateCheck)) {
    final bool on => on,
    _ => false,
  };

  /// `llm.check_on_setup`, default false (GitHub #206): Setup contacts the
  /// saved model server by itself only with this switch on.
  bool get llmCheckOnSetup => switch (at(FormKeys.llmCheckOnSetup)) {
    final bool on => on,
    _ => false,
  };

  /// `agent.adapter` as written (HUM-274); empty when unset. Then the
  /// default of the schema holds, the first choice of the daemon's catalog
  /// (GitHub #198), and a new folder starts the agent its start proposal
  /// resolves (last used, the only one installed, GitHub #200).
  String get agentAdapter => _text(FormKeys.agentAdapter, '');

  /// `sandbox.mode` as written, default `auto` (HUM-357).
  String get sandboxModeSetting => _text(FormKeys.sandboxMode, 'auto');

  /// The mode `sandbox.mode` chooses outright, or null for `auto` and every
  /// value this build does not know: what `auto` becomes, only the daemon
  /// knows, and it says so in `SandboxStatus.effectiveSandboxMode`
  /// (HUM-357).
  SandboxMode? get sandboxMode =>
      switch (sandboxModeSetting.trim().toLowerCase()) {
        'direct' => SandboxMode.direct,
        'disposable' => SandboxMode.disposable,
        _ => null,
      };

  /// `sandbox.backend` as written, default `auto` (HUM-440).
  String get sandboxBackend =>
      _text(FormKeys.sandboxBackend, FormKeys.sandboxBackendAuto);

  /// `sandbox.work_dir`, empty when unset.
  String get sandboxWorkDir => _text(FormKeys.sandboxWorkDir, '');

  /// `llm.endpoint`, empty when unset.
  String get llmEndpoint => _text(FormKeys.llmEndpoint, '');

  /// `egress.proxy`, empty when unset (HUM-511).
  String get egressProxy => _text(FormKeys.egressProxy, '');

  /// `egress.proxy_ca`, empty when unset (HUM-511).
  String get egressProxyCa => _text(FormKeys.egressProxyCa, '');

  /// `egress.proxy_resolve`, default `proxy` (HUM-511).
  String get egressProxyResolve => _text(FormKeys.egressProxyResolve, 'proxy');

  /// `llm.models`, empty when unset.
  List<String> get llmModels => switch (at(FormKeys.llmModels)) {
    final List<Object?> list => List<String>.unmodifiable(
      list.whereType<String>(),
    ),
    _ => const <String>[],
  };

  /// Whether the value at [key] was set by somebody, in any file, the
  /// environment or the command line, rather than left at its default.
  bool isSet(String key) {
    final String? origin = origins[key];
    return origin != null && origin != 'default';
  }
}

/// Where an access key lies (`LlmKeyStore`).
enum LlmKeyStore {
  /// No key is stored.
  none,

  /// In the system keyring: the Secret Service, on macOS the Keychain.
  secretService,

  /// In a file with mode 0600, because the system keyring did not answer.
  file,
}

/// The state of the access key, without the key (`LlmKeyStatus`, HUM-140).
///
/// There is no field for the key itself, and that is the point: the daemon
/// never sends it back, so this type cannot carry it to a widget by mistake.
final class LlmKeyStatus {
  /// Creates a state.
  const LlmKeyStatus({
    this.set = false,
    this.store = LlmKeyStore.none,
    this.keyRef = '',
    this.diagnostics = const <Diagnostic>[],
  });

  /// No key stored, nothing to say.
  static const LlmKeyStatus unset = LlmKeyStatus();

  /// True when a key is stored: the store hands it out, or it lies behind
  /// a locked system keyring ([keyringLocked]).
  final bool set;

  /// Where it lies.
  final LlmKeyStore store;

  /// `llm.api_key_ref`, such as `secret-service:humanitl/llm` or
  /// `keychain:humanitl/llm`.
  final String keyRef;

  /// The fallback to the file (`CONFIG_019`), or `LLM_009` when the
  /// configuration names a key the store does not hold.
  final List<Diagnostic> diagnostics;

  /// True when the key is stored behind a locked system keyring
  /// (`CONFIG_026`, GitHub #334): it is there and can be removed, but
  /// nothing reads it until the keyring is unlocked.
  bool get keyringLocked =>
      set && diagnostics.any((Diagnostic found) => found.code == 'CONFIG_026');

  /// True when the system keyring did not answer in time (`CONFIG_030`,
  /// GitHub #334): nobody knows whether the key is there. Without a
  /// reference nothing is stored, and the finding speaks of an earlier entry.
  bool get keyringSilent =>
      !set &&
      keyRef.isNotEmpty &&
      diagnostics.any((Diagnostic found) => found.code == 'CONFIG_030');

  @override
  bool operator ==(Object other) =>
      other is LlmKeyStatus &&
      other.set == set &&
      other.store == store &&
      other.keyRef == keyRef &&
      _same(other.diagnostics, diagnostics);

  @override
  int get hashCode =>
      Object.hash(set, store, keyRef, Object.hashAll(diagnostics));
}

bool _same<T>(List<T> a, List<T> b) {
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
