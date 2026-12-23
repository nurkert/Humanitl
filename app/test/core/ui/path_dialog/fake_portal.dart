// A desktop portal for tests, on a bus of its own (#319).
//
// The bus is the server of the `dbus` package, inside the test process and on
// a socket in a temporary folder. No test here ever connects to the session
// bus of the person who runs it, so no window opens on their desktop.

import 'dart:async';
import 'dart:io';

import 'package:dbus/dbus.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/path_dialog/portal_dialog.dart';

/// The bus name of the stand-in backend.
const String fakeBackend = 'org.freedesktop.impl.portal.desktop.test';

/// A private bus and what runs on it.
class FakeBus {
  FakeBus._(this._address);

  /// Starts an empty bus and stops it after the test.
  static Future<FakeBus> start() async {
    final Directory dir = await Directory.systemTemp.createTemp('hum-bus');
    final DBusServer server = DBusServer();
    final DBusAddress address = await server.listenAddress(
      DBusAddress.unix(path: '${dir.path}/bus'),
    );
    final FakeBus bus = FakeBus._(address)..stop = server.close;
    addTearDown(() async {
      for (final DBusClient client in bus._clients) {
        await client.close();
      }
      await server.close();
      await dir.delete(recursive: true);
    });
    return bus;
  }

  /// The connection that holds the name of the portal.
  late DBusClient portalClient;

  /// Stops the bus itself.
  late Future<void> Function() stop;

  final DBusAddress _address;
  final List<DBusClient> _clients = <DBusClient>[];

  /// A new connection; the test closes it.
  DBusClient connect() {
    final DBusClient client = DBusClient(_address);
    _clients.add(client);
    return client;
  }

  /// Puts [portal] on the bus under the name of the desktop portal.
  Future<void> serve(FakePortal portal) async {
    final DBusClient client = portalClient = connect();
    await client.registerObject(portal);
    await client.requestName(PortalDialog.portalName);
  }

  /// Puts a running backend on the bus.
  Future<void> runBackend() async {
    await connect().requestName(fakeBackend);
  }

  /// The asker under test. A test that waits for [answerWithin] to pass sets
  /// a short one; the others give a busy computer all the time it needs.
  PortalDialog dialog({
    Set<String> backends = const <String>{fakeBackend},
    Duration answerWithin = const Duration(seconds: 5),
    Duration tooShortForAPerson = const Duration(milliseconds: 100),
    Future<Set<String>> Function()? readBackends,
  }) => PortalDialog(
    // The asker closes its connection itself.
    connect: () => DBusClient(_address),
    backendNames: readBackends ?? () async => backends,
    answerWithin: answerWithin,
    tooShortForAPerson: tooShortForAPerson,
    checkEvery: const Duration(milliseconds: 100),
  );
}

/// What the stand-in does with a question.
enum PortalManner {
  /// Has no `FileChooser`, like a portal without a backend for it.
  withoutDialogs,

  /// Never answers anything.
  mute,

  /// Knows the interface, but never answers the question.
  muteOnOpen,

  /// Takes the question and leaves the dialog to the test.
  takes,

  /// Answers before the call returns.
  answersEarly,
}

/// The stand-in portal.
class FakePortal extends DBusObject {
  /// Creates the portal.
  FakePortal(this.manner, {this.response = 0, this.uris = const <String>[]})
    : super(DBusObjectPath(PortalDialog.portalPath));

  /// What it does.
  final PortalManner manner;

  /// The code of an early answer.
  final int response;

  /// The files of an early answer.
  final List<String> uris;

  /// The calls for a dialog, with their options.
  final List<(String, String, Map<String, DBusValue>)> asked =
      <(String, String, Map<String, DBusValue>)>[];

  /// The questions that were closed.
  final List<String> closed = <String>[];

  /// Completes with the first question.
  final Completer<void> opened = Completer<void>();

  late _FakeRequest _request;

  /// The object of the open question.
  DBusObjectPath get requestPath => _request.path;

  /// Answers the open question.
  Future<void> answer(int code, [List<String> uris = const <String>[]]) =>
      _request.answer(code, uris);

  @override
  Future<DBusMethodResponse> getProperty(String interface, String name) async {
    if (manner == PortalManner.mute) {
      return Completer<DBusMethodResponse>().future;
    }
    if (manner == PortalManner.withoutDialogs) {
      return DBusMethodErrorResponse.unknownInterface();
    }
    return DBusGetPropertyResponse(const DBusUint32(4));
  }

  @override
  Future<DBusMethodResponse> handleMethodCall(DBusMethodCall call) async {
    if (call.interface != PortalDialog.chooserInterface) {
      return DBusMethodErrorResponse.unknownInterface();
    }
    final Map<String, DBusValue> options = call.values[2].asStringVariantDict();
    asked.add((call.name, call.values[1].asString(), options));
    final String caller = call.sender!.substring(1).replaceAll('.', '_');
    _request = _FakeRequest(
      this,
      '${PortalDialog.portalPath}/request/$caller/'
      '${options['handle_token']!.asString()}',
    );
    await client!.registerObject(_request);
    if (!opened.isCompleted) {
      opened.complete();
    }
    if (manner == PortalManner.muteOnOpen) {
      return Completer<DBusMethodResponse>().future;
    }
    if (manner == PortalManner.answersEarly) {
      await answer(response, uris);
    }
    return DBusMethodSuccessResponse(<DBusValue>[_request.path]);
  }
}

class _FakeRequest extends DBusObject {
  _FakeRequest(this._portal, String path) : super(DBusObjectPath(path));

  final FakePortal _portal;

  Future<void> answer(int code, List<String> uris) =>
      emitSignal(PortalDialog.requestInterface, 'Response', <DBusValue>[
        DBusUint32(code),
        DBusDict.stringVariant(<String, DBusValue>{
          if (uris.isNotEmpty) 'uris': DBusArray.string(uris),
        }),
      ]);

  @override
  Future<DBusMethodResponse> handleMethodCall(DBusMethodCall call) async {
    if (call.name != 'Close') {
      return DBusMethodErrorResponse.unknownMethod();
    }
    _portal.closed.add(path.value);
    return DBusMethodSuccessResponse();
  }
}
