/// The configuration and the access key, as the whole app reads them
/// (`configProvider`, CONVENTIONS 3.9; HUM-069, HUM-140).
///
/// They live in `core/ipc` and not in the settings feature: the theme of the
/// shell, the notifications of the tray and the language of the window read
/// the same values the form writes, and no feature imports another one
/// (ARCHITECTURE 5).
///
/// Every value comes from the daemon (`GetConfig`); nothing here reads
/// `config.toml` or decides what a key means beyond its default (ADR-018).
/// While no daemon answers, a reader gets the defaults of [ConfigValues].
library;

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../domain/domain.dart';
import 'client_diagnostics.dart';
import 'client_providers.dart';
import 'connection.dart';
import 'daemon_client.dart';
import 'flow_events.dart';

part 'config_providers.g.dart';

/// Kein stiller Wiederholungsversuch von Riverpod: Beide Provider fragen
/// neu, wenn die Verbindung zurückkommt (`linkLiveProvider`), und ein Timer,
/// der gegen einen Daemon ohne Antwort weiterfragte, wäre ein zweiter
/// Herzschlag neben dem der Verbindung.
Duration? noConfigRetry(int retryCount, Object error) => null;

/// The configuration as the next start of the daemon loads it.
///
/// Asked again whenever the link to the daemon comes back: a daemon that
/// restarted reads `config.toml` anew, and so does this provider.
@Riverpod(keepAlive: true, name: 'configProvider', retry: noConfigRetry)
class ConfigSetting extends _$ConfigSetting {
  @override
  Future<ConfigValues> build() {
    ref.watch(linkLiveProvider);
    return ref.watch(daemonClientProvider).getConfig();
  }

  /// Asks the daemon again. Nothing while the connection is frozen: the
  /// last answer stays, and the return of the connection asks anyway
  /// (#149).
  Future<void> refresh() async {
    if (!ref.read(linkLiveProvider)) {
      return;
    }
    state = await AsyncValue.guard(
      () => ref.read(daemonClientProvider).getConfig(),
    );
  }

  /// Writes [value] under [key] (`SetConfig`) and reads the configuration
  /// again. A refusal of the daemon arrives as the `DaemonException` it
  /// threw; nothing was written then.
  ///
  /// [expectedServer] is the saved server whose view the value belongs to
  /// (HUM-289); the daemon refuses the write once another one is active.
  Future<void> write(String key, String value, {String? expectedServer}) async {
    requireLive(ref);
    await ref
        .read(daemonClientProvider)
        .setConfig(key, value, expectedServer: expectedServer);
    await refresh();
  }
}

/// The settings catalog of the daemon in one language (HUM-534): categories,
/// order, titles, help, keywords and controls, with origin and lock per
/// entry. The argument is the language of the window, `en` or `de`, so the
/// texts match the rest of it.
///
/// Read again with the configuration: a write changes origins, and a
/// `config_changed` refreshes [configProvider] ([configChangesProvider]).
final settingsCatalogProvider = FutureProvider.family<SettingsCatalog, String>((
  Ref ref,
  String language,
) {
  final bool live = ref.watch(linkLiveProvider);
  ref.watch(configProvider);
  // Eingefroren keine Frage, die nicht ankommt (#149): Der zuletzt gelesene
  // Katalog bleibt als Wert des Fehlers stehen, und die Rückkehr der
  // Verbindung fragt neu.
  if (!live) {
    throw DaemonException(ClientDiagnostics.notSentWhileFrozen());
  }
  return ref.watch(daemonClientProvider).getSettingsCatalog(language: language);
}, retry: noConfigRetry);

/// Follows `FlowEvent.config_changed` (HUM-534): another client, the CLI or
/// an editor changed what the configuration resolves to, and every reader of
/// [configProvider] (and so of [settingsCatalogProvider]) asks again. The
/// shell keeps it alive; it holds no state of its own.
final Provider<void> configChangesProvider = Provider<void>((Ref ref) {
  ref.listen(flowEventsProvider, (
    AsyncValue<FlowEvent>? previous,
    AsyncValue<FlowEvent> next,
  ) {
    if (next.value is FlowEventConfigChanged) {
      unawaited(ref.read(configProvider.notifier).refresh());
    }
  });
});

/// Whether an access key is stored, and where (`LlmKey`, HUM-140).
///
/// The state never holds the key: [LlmKeyStatus] has no field for it.
@Riverpod(keepAlive: true, name: 'llmKeyProvider', retry: noConfigRetry)
class LlmKeySetting extends _$LlmKeySetting {
  @override
  Future<LlmKeyStatus> build() {
    ref.watch(linkLiveProvider);
    return ref.watch(daemonClientProvider).llmKeyStatus();
  }

  /// Stores [key] and points `llm.api_key_ref` at it. A refusal arrives as
  /// the `DaemonException` it threw, and the state stays as it was.
  ///
  /// With [server] the key belongs to that saved server (HUM-289); the state
  /// is then asked again, because it is the active server's.
  Future<LlmKeyStatus> store(String key, {String? server}) async {
    requireLive(ref);
    final LlmKeyStatus status = await ref
        .read(daemonClientProvider)
        .setLlmKey(key, server: server);
    _settle(status, server);
    return status;
  }

  /// Removes the key and the reference, of [server] when given.
  Future<LlmKeyStatus> clear({String? server}) async {
    requireLive(ref);
    final LlmKeyStatus status = await ref
        .read(daemonClientProvider)
        .clearLlmKey(server: server);
    _settle(status, server);
    return status;
  }

  void _settle(LlmKeyStatus status, String? server) {
    ref.read(llmKeyRevisionProvider.notifier).bump();
    if (server == null) {
      state = AsyncValue<LlmKeyStatus>.data(status);
      return;
    }
    ref.read(serverKeyNotesProvider.notifier).record(server, status);
    ref.invalidateSelf();
    ref.invalidate(llmServersProvider);
  }
}

/// The saved model servers and which one is active (`LlmServers`, HUM-289).
///
/// Read by the settings and by the status bar, so it lives here and not in
/// a feature. Every change asks the configuration and the key state again:
/// the active server is what `llm.endpoint`, `llm.models` and the key
/// without a name show. A switch applies to the next session; nothing here
/// touches a running one.
@Riverpod(keepAlive: true, name: 'llmServersProvider', retry: noConfigRetry)
class LlmServersSetting extends _$LlmServersSetting {
  @override
  Future<SavedServers> build() {
    ref.watch(linkLiveProvider);
    return ref.watch(daemonClientProvider).listLlmServers();
  }

  /// The client for a write; refuses while the connection is frozen
  /// ([requireLive], #149).
  DaemonClient get _live {
    requireLive(ref);
    return ref.read(daemonClientProvider);
  }

  /// Saves a server and, when [key] is not empty, its key under its name.
  /// A refusal arrives as the `DaemonException` it threw.
  Future<SavedServers> add({
    required String name,
    required String endpoint,
    List<String> models = const <String>[],
    String key = '',
    bool activate = false,
  }) async {
    final DaemonClient client = _live;
    SavedServers list = await client.addLlmServer(
      name: name,
      endpoint: endpoint,
      models: models,
      activate: activate,
    );
    if (key.isNotEmpty) {
      try {
        final LlmKeyStatus stored = await client.setLlmKey(key, server: name);
        ref.read(serverKeyNotesProvider.notifier).record(name, stored);
      } on DaemonException catch (error) {
        // Der Server steht schon; nur der Schlüssel fehlt. Die Oberfläche
        // sagt das und bietet das Setzen erneut an, statt „gibt es schon".
        await _settled(await client.listLlmServers());
        throw ServerSavedWithoutKey(name, error.diagnostic);
      }
      ref.read(llmKeyRevisionProvider.notifier).bump();
      list = await client.listLlmServers();
    }
    return _settled(list);
  }

  /// Stores [key] for the saved server [server] and asks again.
  Future<SavedServers> storeKey(String server, String key) async {
    final DaemonClient client = _live;
    final LlmKeyStatus stored = await client.setLlmKey(key, server: server);
    ref.read(serverKeyNotesProvider.notifier).record(server, stored);
    ref.read(llmKeyRevisionProvider.notifier).bump();
    return _settled(await client.listLlmServers());
  }

  /// Renames a server; its key stays where it is.
  Future<SavedServers> rename(String name, String newName) async {
    final SavedServers list = await _live.renameLlmServer(name, newName);
    ref.read(serverKeyNotesProvider.notifier).renamed(name, newName);
    return _settled(list);
  }

  /// Removes a server, its keyring item with [deleteKey].
  Future<SavedServers> remove(
    String name, {
    bool deleteKey = false,
    String? replacement,
  }) async => _settled(
    await _live.removeLlmServer(
      name,
      deleteKey: deleteKey,
      replacement: replacement,
    ),
  );

  /// Makes a server the active one, from the next session on.
  Future<SavedServers> activate(String name) async =>
      _settled(await _live.activateLlmServer(name));

  /// Changes the endpoint and, when given, the models of [name] without
  /// making it the default (HUM-405); [local] sets or clears its mark as a
  /// server in the own network (GitHub #115).
  Future<SavedServers> edit(
    String name, {
    String? endpoint,
    List<String>? models,
    bool? local,
  }) async => _settled(
    await _live.editLlmServer(
      name,
      endpoint: endpoint,
      models: models,
      local: local,
    ),
  );

  /// Lets the session profile [profile] or the project folder [projectDir]
  /// use [server]; an empty [server] gives it back to the default (HUM-405).
  Future<SavedServers> assign({
    required String server,
    String? profile,
    String? projectDir,
  }) async => _settled(
    await _live.assignLlmServer(
      server: server,
      profile: profile,
      projectDir: projectDir,
    ),
  );

  /// Confirms the server [server] the project in [projectDir] chooses, for
  /// that folder (HUM-405).
  Future<SavedServers> confirmProject(String projectDir, String server) async =>
      _settled(await _live.confirmProjectServer(projectDir, server));

  /// Takes [list] as the new state and asks for what follows from it.
  Future<SavedServers> _settled(SavedServers list) async {
    state = AsyncValue<SavedServers>.data(list);
    await ref.read(configProvider.notifier).refresh();
    ref.invalidate(llmKeyProvider);
    return list;
  }
}

/// The server was saved, and its key was not (HUM-289): the daemon refused
/// the key with [diagnostic]. The server stands; only the key is missing.
final class ServerSavedWithoutKey implements Exception {
  /// Creates the exception for the saved server [name].
  const ServerSavedWithoutKey(this.name, this.diagnostic);

  /// The saved server.
  final String name;

  /// Why the key was refused.
  final Diagnostic diagnostic;

  @override
  String toString() => 'ServerSavedWithoutKey($name, ${diagnostic.code})';
}

/// What the background service said when it last stored the key of each
/// saved server, by name: that the system keyring did not take it and in
/// which file it lies instead (`CONFIG_028`, `CONFIG_029`, GitHub #334).
///
/// Only the answer to the store or the removal carries it, and the view of a
/// new server starts fresh after the save, so the whole answer is kept here:
/// what it says holds only while the key still lies where it lay then.
final NotifierProvider<ServerKeyNotes, Map<String, LlmKeyStatus>>
serverKeyNotesProvider =
    NotifierProvider<ServerKeyNotes, Map<String, LlmKeyStatus>>(
      ServerKeyNotes.new,
    );

/// The notifier behind [serverKeyNotesProvider].
class ServerKeyNotes extends Notifier<Map<String, LlmKeyStatus>> {
  /// Nothing said yet.
  @override
  Map<String, LlmKeyStatus> build() => const <String, LlmKeyStatus>{};

  /// Takes what [status], the answer to a store or a removal, says about the
  /// key of [server]; an answer without a finding clears it.
  void record(String server, LlmKeyStatus status) =>
      state = <String, LlmKeyStatus>{
        for (final MapEntry<String, LlmKeyStatus> entry in state.entries)
          if (entry.key != server) entry.key: entry.value,
        if (status.diagnostics.isNotEmpty) server: status,
      };

  /// Moves what was said about [from] to [to] after a rename.
  void renamed(String from, String to) => state = <String, LlmKeyStatus>{
    for (final MapEntry<String, LlmKeyStatus> entry in state.entries)
      if (entry.key != to || from == to)
        entry.key == from ? to : entry.key: entry.value,
  };
}

/// How often this app stored or cleared an access key of a model server.
///
/// The daemon never says which key it holds, only whether one is stored and
/// under which reference. A key replaced by another under the same reference
/// looks the same from here, so the app counts its own changes: a
/// measurement made before one of them is not a measurement of the key that
/// is stored now (HUM-287).
final NotifierProvider<LlmKeyRevision, int> llmKeyRevisionProvider =
    NotifierProvider<LlmKeyRevision, int>(LlmKeyRevision.new);

/// The notifier behind [llmKeyRevisionProvider].
class LlmKeyRevision extends Notifier<int> {
  /// No change yet.
  @override
  int build() => 0;

  /// Counts one change of a stored key.
  void bump() => state = state + 1;
}
