/// The file dialog of a Linux desktop, over the XDG desktop portal (#319).
///
/// `file_picker` speaks the same protocol, but it returns null both for a
/// person who closed the dialog and for a portal that could not open one, and
/// it listens for the answer only after the call, so an early answer is lost.
/// Either way a click did nothing, without a word. This file tells the cases
/// apart:
///
/// * no portal on the bus, or one without `FileChooser`: the portal exports
///   that interface only when a backend for it is configured, so reading its
///   `version` settles it before anything opens;
/// * a portal that does not answer the question in [PortalDialog.answerWithin]:
///   nothing has opened yet, and a dialog that would still open is withdrawn;
/// * a dialog that ended by itself (response 2): see [PortalDialog._ended].
///
/// Once the portal has taken the request, a dialog may be open, and no time
/// limit applies any more.
library;

import 'dart:async';
import 'dart:io';
import 'dart:math';

import 'package:dbus/dbus.dart';

import 'path_question.dart';

/// A question the desktop is answering.
abstract interface class DesktopRequest {
  /// The answer; never an error.
  Future<PathAnswer> get answer;

  /// Completes once the desktop has taken the question, so that its dialog
  /// opens or is open; never when it does not.
  Future<void> get taken;

  /// Withdraws the question and closes the dialog if one is open. [answer]
  /// is then [PathCancelled].
  void withdraw();
}

/// Asks the desktop portal.
class PortalDialog {
  /// Creates the asker.
  ///
  /// [connect] opens the session bus and [backendNames] names the programs
  /// that show file dialogs; tests replace both, so that no test ever speaks
  /// to the bus of the person who runs it.
  PortalDialog({
    this.connect = DBusClient.session,
    this.backendNames = installedDialogBackends,
    this.answerWithin = const Duration(seconds: 4),
    this.tooShortForAPerson = const Duration(seconds: 1),
    this.checkEvery = const Duration(seconds: 2),
  });

  /// Opens the session bus.
  final DBusClient Function() connect;

  /// The bus names of the installed backends with a file dialog; empty when
  /// that is not known.
  final Future<Set<String>> Function() backendNames;

  /// How long the portal has for each answer before a dialog can be open.
  final Duration answerWithin;

  /// Nobody opens, reads and closes a dialog in less.
  final Duration tooShortForAPerson;

  /// How often an open question checks that the portal is still there. One
  /// that left, or a bus that is gone, can no longer answer.
  final Duration checkEvery;

  /// The bus name of the portal.
  static const String portalName = 'org.freedesktop.portal.Desktop';

  /// The object of the portal.
  static const String portalPath = '/org/freedesktop/portal/desktop';

  /// The interface of the file dialogs.
  static const String chooserInterface = 'org.freedesktop.portal.FileChooser';

  /// The interface of a running question.
  static const String requestInterface = 'org.freedesktop.portal.Request';

  /// Asks [question] under the heading [title].
  DesktopRequest ask(PathQuestion question, {required String title}) =>
      _PortalRequest(this, question, title);
}

class _PortalRequest implements DesktopRequest {
  _PortalRequest(this._portal, this._question, this._title) {
    unawaited(
      _run().then(
        _finish,
        // A portal that took the question has a dialog; the package would not
        // help.
        onError: (Object _) =>
            _finish(_taken.isCompleted ? _noAnswer : _noDialog),
      ),
    );
  }

  static const PathAnswer _noDialog = PathUnavailable(PathGap.noDialog);
  static const PathAnswer _noAnswer = PathUnavailable(PathGap.noAnswer);

  final PortalDialog _portal;
  final PathQuestion _question;
  final String _title;
  final Completer<PathAnswer> _answer = Completer<PathAnswer>();
  final Completer<void> _withdrawn = Completer<void>();

  final Completer<void> _taken = Completer<void>();

  @override
  Future<void> get taken => _taken.future;

  @override
  Future<PathAnswer> get answer => _answer.future;

  @override
  void withdraw() {
    if (!_withdrawn.isCompleted) {
      _withdrawn.complete();
    }
    _finish(const PathCancelled());
  }

  void _finish(PathAnswer answer) {
    if (!_answer.isCompleted) {
      _answer.complete(answer);
    }
  }

  Future<PathAnswer> _run() async {
    final DBusClient bus = _portal.connect();
    try {
      return await _ask(bus);
    } on TimeoutException {
      return _noAnswer;
    } finally {
      unawaited(bus.close().catchError((Object _) {}));
    }
  }

  Future<PathAnswer> _ask(DBusClient bus) async {
    final Duration limit = _portal.answerWithin;
    final DBusRemoteObject desktop = DBusRemoteObject(
      bus,
      name: PortalDialog.portalName,
      path: DBusObjectPath(PortalDialog.portalPath),
    );
    // Without a backend for file dialogs the interface is not there, and this
    // fails like a missing portal does: with an error of the bus.
    await desktop
        .getProperty(
          PortalDialog.chooserInterface,
          'version',
          signature: DBusSignature('u'),
        )
        .timeout(limit);
    final String? owner = await bus
        .getNameOwner(PortalDialog.portalName)
        .timeout(limit);
    if (owner == null) {
      return _noDialog;
    }

    // Listening starts before the call: a backend that fails at once answers
    // before the call returns.
    final String token = 'humanitl_${Random.secure().nextInt(1 << 32)}';
    final String caller = bus.uniqueName.substring(1).replaceAll('.', '_');
    final Set<DBusObjectPath> handles = <DBusObjectPath>{
      DBusObjectPath('${PortalDialog.portalPath}/request/$caller/$token'),
    };
    final List<DBusSignal> early = <DBusSignal>[];
    final Completer<DBusSignal> response = Completer<DBusSignal>();
    void take(DBusSignal signal) {
      if (signal.sender != owner) {
        return;
      }
      early.add(signal);
      if (handles.contains(signal.path) && !response.isCompleted) {
        response.complete(signal);
      }
    }

    final StreamSubscription<DBusSignal> answers = DBusSignalStream(
      bus,
      interface: PortalDialog.requestInterface,
      name: 'Response',
      pathNamespace: DBusObjectPath('${PortalDialog.portalPath}/request'),
    ).listen(take, onError: (Object _) {});
    try {
      if (_withdrawn.isCompleted) {
        return const PathCancelled();
      }
      final Stopwatch open = Stopwatch()..start();
      try {
        final DBusMethodSuccessResponse reply = await desktop
            .callMethod(
              PortalDialog.chooserInterface,
              _question.kind == PathKind.save ? 'SaveFile' : 'OpenFile',
              <DBusValue>[
                const DBusString(''),
                DBusString(_title),
                DBusDict.stringVariant(_options(token)),
              ],
              replySignature: DBusSignature('o'),
            )
            .timeout(limit);
        _taken.complete();
        handles.add(reply.returnValues.single.asObjectPath());
      } on TimeoutException {
        await _close(bus, handles);
        rethrow;
      }
      early.toList().forEach(take);
      final Completer<void> gone = Completer<void>();
      final Timer check = Timer.periodic(_portal.checkEvery, (Timer _) async {
        if (await _isGone(bus, owner) && !gone.isCompleted) {
          gone.complete();
        }
      });
      try {
        await Future.any(<Future<void>>[
          response.future,
          _withdrawn.future,
          gone.future,
        ]);
      } finally {
        check.cancel();
      }
      if (!response.isCompleted) {
        if (gone.isCompleted) {
          return _noAnswer;
        }
        await _close(bus, handles);
        return const PathCancelled();
      }
      return await _read(bus, await response.future, open.elapsed);
    } finally {
      unawaited(answers.cancel().catchError((Object _) {}));
    }
  }

  /// Whether nobody is left who could answer. A slow bus is not gone.
  Future<bool> _isGone(DBusClient bus, String owner) async {
    try {
      final String? now = await bus
          .getNameOwner(PortalDialog.portalName)
          .timeout(_portal.answerWithin);
      return now != owner;
    } on TimeoutException {
      return false;
    } on Object {
      return true;
    }
  }

  Map<String, DBusValue> _options(String token) => <String, DBusValue>{
    'handle_token': DBusString(token),
    'modal': const DBusBoolean(false),
    if (_question.kind == PathKind.save)
      'current_name': DBusString(_question.fileName)
    else
      'directory': DBusBoolean(_question.kind.asksForFolder),
  };

  Future<PathAnswer> _read(
    DBusClient bus,
    DBusSignal response,
    Duration open,
  ) async {
    final int code = response.values[0].asUint32();
    if (code == 1) {
      return const PathCancelled();
    }
    if (code != 0) {
      return _ended(bus, open);
    }
    final Iterable<String> uris =
        response.values[1].asStringVariantDict()['uris']?.asStringArray() ??
        const <String>[];
    final Uri? uri = uris.isEmpty ? null : Uri.tryParse(uris.first);
    if (uri == null || !uri.isScheme('file')) {
      return _noAnswer;
    }
    try {
      return PathChosen(uri.toFilePath());
    } on Object {
      // Another computer (`file://host/`), or a name that is not UTF-8: no
      // path this application can use.
      return _noAnswer;
    }
  }

  /// Response 2, "ended in some other way".
  ///
  /// The portal sends it when its backend could not be started, but the GTK
  /// backend also sends it when somebody closes the dialog with the button of
  /// the window. Once it was open long enough to be seen, only a backend that
  /// is known to be gone settles it; otherwise the person says ([PathEnded]).
  Future<PathAnswer> _ended(DBusClient bus, Duration open) async {
    if (open < _portal.tooShortForAPerson) {
      return _noDialog;
    }
    final Set<String> backends = await _portal.backendNames();
    if (backends.isEmpty) {
      return const PathEnded();
    }
    for (final String name in backends) {
      if (await bus.nameHasOwner(name).timeout(_portal.answerWithin)) {
        return const PathEnded();
      }
    }
    return _noDialog;
  }

  /// Closes the question under every handle it may have; the portal does not
  /// know some of them, and that is fine.
  Future<void> _close(DBusClient bus, Set<DBusObjectPath> handles) async {
    for (final DBusObjectPath handle in handles) {
      try {
        await bus
            .callMethod(
              destination: PortalDialog.portalName,
              path: handle,
              interface: PortalDialog.requestInterface,
              name: 'Close',
            )
            .timeout(_portal.tooShortForAPerson);
      } on Object {
        // Nothing was open under this handle.
      }
    }
  }
}

/// The bus names of the installed portal backends that show file dialogs,
/// from the files they are declared in. [environment] is that of this process
/// unless a test gives another.
Future<Set<String>> installedDialogBackends([
  Map<String, String>? environment,
]) async {
  final Map<String, String> env = environment ?? Platform.environment;
  final String? only = env['XDG_DESKTOP_PORTAL_DIR'];
  final String shared = env['XDG_DATA_DIRS'] ?? '';
  final List<String> folders = only != null && only.isNotEmpty
      ? <String>[only]
      : <String>[
          for (final String base
              in (shared.isEmpty ? '/usr/local/share:/usr/share' : shared)
                  .split(':'))
            if (base.isNotEmpty) '$base/xdg-desktop-portal/portals',
        ];
  final Set<String> names = <String>{};
  for (final String folder in folders) {
    try {
      await for (final FileSystemEntity entry in Directory(folder).list()) {
        if (entry.path.endsWith('.portal')) {
          final String? name = dialogBackendName(
            await File(entry.path).readAsString(),
          );
          if (name != null) {
            names.add(name);
          }
        }
      }
    } on FileSystemException {
      // Not every folder of the list exists.
    }
  }
  return names;
}

/// The bus name in the `.portal` file [text] when that backend shows file
/// dialogs, or null.
String? dialogBackendName(String text) {
  String? name;
  bool dialogs = false;
  for (final String line in text.split('\n')) {
    final int equals = line.indexOf('=');
    if (equals < 0) {
      continue;
    }
    final String value = line.substring(equals + 1).trim();
    switch (line.substring(0, equals).trim()) {
      case 'DBusName':
        name = value;
      case 'Interfaces':
        dialogs = value
            .split(';')
            .contains('org.freedesktop.impl.portal.FileChooser');
    }
  }
  return dialogs ? name : null;
}
