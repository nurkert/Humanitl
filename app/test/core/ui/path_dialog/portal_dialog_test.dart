// The question to the desktop portal, against a stand-in on a private bus
// (#319): each way a portal has no dialog leads to the own one, and a dialog
// that may be open is never given up on.
//
// Only on Linux: the application asks the portal nowhere else, and package:dbus
// cannot sign in to a bus on macOS.
@TestOn('linux')
library;

import 'dart:io';

import 'package:dbus/dbus.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/path_dialog/path_question.dart';
import 'package:humanitl/core/ui/path_dialog/portal_dialog.dart';

import 'fake_portal.dart';

/// A limit that is waited for.
const Duration _short = Duration(seconds: 1);

const PathQuestion _folder = PathQuestion(PathKind.project);

Matcher _unavailable(PathGap gap) =>
    isA<PathUnavailable>().having((PathUnavailable a) => a.gap, 'gap', gap);

Matcher _chosen(String path) =>
    isA<PathChosen>().having((PathChosen a) => a.path, 'path', path);

void main() {
  test('no session bus at all has no dialog', () async {
    final PortalDialog dialog = PortalDialog(
      connect: () => DBusClient(DBusAddress.unix(path: '/nonexistent/bus')),
      backendNames: () async => const <String>{},
    );
    expect(
      await dialog.ask(_folder, title: 'T').answer,
      _unavailable(PathGap.noDialog),
    );
  });

  test('a bus without a portal has no dialog', () async {
    final FakeBus bus = await FakeBus.start();
    expect(
      await bus.dialog().ask(_folder, title: 'T').answer,
      _unavailable(PathGap.noDialog),
    );
  });

  test('a portal without file dialogs is never asked to open one', () async {
    final FakeBus bus = await FakeBus.start();
    final FakePortal portal = FakePortal(PortalManner.withoutDialogs);
    await bus.serve(portal);
    expect(
      await bus.dialog().ask(_folder, title: 'T').answer,
      _unavailable(PathGap.noDialog),
    );
    expect(portal.asked, isEmpty);
  });

  test('a portal that never answers is given up on in time', () async {
    final FakeBus bus = await FakeBus.start();
    final FakePortal portal = FakePortal(PortalManner.mute);
    await bus.serve(portal);
    final DesktopRequest request = bus
        .dialog(answerWithin: _short)
        .ask(_folder, title: 'T');
    bool taken = false;
    request.taken.then((_) => taken = true).ignore();
    expect(await request.answer, _unavailable(PathGap.noAnswer));
    expect(taken, isFalse);
    expect(portal.asked, isEmpty);
  });

  // Mutation proof: leave out `_close` after the time limit, and a dialog
  // could still open beside the own one.
  test('a question the portal does not take is withdrawn', () async {
    final FakeBus bus = await FakeBus.start();
    final FakePortal portal = FakePortal(PortalManner.muteOnOpen);
    await bus.serve(portal);
    expect(
      await bus.dialog(answerWithin: _short).ask(_folder, title: 'T').answer,
      _unavailable(PathGap.noAnswer),
    );
    expect(portal.closed, hasLength(1));
  });

  // The portal takes the question, and its backend cannot start: the answer
  // is there before the call returns. Mutation proof: listen only after the
  // call, and nothing ever comes back.
  test('a backend that fails at once has no dialog', () async {
    final FakeBus bus = await FakeBus.start();
    await bus.serve(FakePortal(PortalManner.answersEarly, response: 2));
    expect(
      await bus
          .dialog()
          .ask(_folder, title: 'T')
          .answer
          .timeout(const Duration(seconds: 5)),
      _unavailable(PathGap.noDialog),
    );
  });

  test('a choice comes back, also one made at once', () async {
    final FakeBus bus = await FakeBus.start();
    await bus.serve(
      FakePortal(
        PortalManner.answersEarly,
        uris: <String>['file:///home/a/my%20thesis'],
      ),
    );
    expect(
      await bus.dialog().ask(_folder, title: 'T').answer,
      _chosen('/home/a/my thesis'),
    );
  });

  // Mutation proof: put a time limit on the wait for the response, and the
  // slow person loses the dialog.
  test('an open dialog has all the time it needs', () async {
    final FakeBus bus = await FakeBus.start();
    final FakePortal portal = FakePortal(PortalManner.takes);
    await bus.serve(portal);
    final DesktopRequest request = bus
        .dialog(answerWithin: _short)
        .ask(_folder, title: 'Pick');
    bool answered = false;
    request.answer.then((PathAnswer _) => answered = true).ignore();
    await portal.opened.future;
    await request.taken.timeout(const Duration(seconds: 5));
    await Future<void>.delayed(_short * 1.5);
    expect(answered, isFalse);
    expect(portal.closed, isEmpty);
    await portal.answer(0, <String>['file:///work']);
    expect(await request.answer, _chosen('/work'));
    final (String call, String title, Map<String, DBusValue> options) =
        portal.asked.single;
    expect(call, 'OpenFile');
    expect(title, 'Pick');
    expect(options['directory']!.asBoolean(), isTrue);
  });

  // Mutation proof: take the answer of anybody on the bus.
  test('only the portal answers', () async {
    final FakeBus bus = await FakeBus.start();
    final FakePortal portal = FakePortal(PortalManner.takes);
    await bus.serve(portal);
    final DesktopRequest request = bus.dialog().ask(_folder, title: 'T');
    await portal.opened.future;
    await Future<void>.delayed(const Duration(milliseconds: 100));
    await bus.connect().emitSignal(
      path: portal.requestPath,
      interface: PortalDialog.requestInterface,
      name: 'Response',
      values: <DBusValue>[
        const DBusUint32(0),
        DBusDict.stringVariant(<String, DBusValue>{
          'uris': DBusArray.string(<String>['file:///foreign']),
        }),
      ],
    );
    await Future<void>.delayed(const Duration(milliseconds: 200));
    await portal.answer(0, <String>['file:///work']);
    expect(await request.answer, _chosen('/work'));
  });

  test('a cancelled dialog is an answer', () async {
    final FakeBus bus = await FakeBus.start();
    await bus.serve(FakePortal(PortalManner.answersEarly, response: 1));
    expect(
      await bus.dialog().ask(_folder, title: 'T').answer,
      isA<PathCancelled>(),
    );
  });

  // The GTK backend answers 2 when the person closes the window itself, and
  // the portal answers 2 when a backend failed. Mutation proof: read it as a
  // cancelled dialog, and a click ends with nothing.
  test('a dialog that ended without a word is left to the person', () async {
    for (final Set<String> backends in <Set<String>>[
      <String>{'org.example.gone', fakeBackend},
      <String>{},
    ]) {
      final FakeBus bus = await FakeBus.start();
      final FakePortal portal = FakePortal(PortalManner.takes);
      await bus.serve(portal);
      await bus.runBackend();
      final DesktopRequest request = bus
          .dialog(backends: backends)
          .ask(_folder, title: 'T');
      await portal.opened.future;
      await Future<void>.delayed(const Duration(milliseconds: 200));
      await portal.answer(2);
      expect(await request.answer, isA<PathEnded>(), reason: '$backends');
    }
  });

  // Mutation proof: leave out the check of the owner, and nothing ever comes.
  test('a portal or a bus that is gone gives no answer', () async {
    for (final bool wholeBus in <bool>[false, true]) {
      final FakeBus bus = await FakeBus.start();
      final FakePortal portal = FakePortal(PortalManner.takes);
      await bus.serve(portal);
      final DesktopRequest request = bus.dialog().ask(_folder, title: 'T');
      await portal.opened.future;
      await Future<void>.delayed(const Duration(milliseconds: 150));
      await (wholeBus
          ? bus.stop()
          : bus.portalClient.releaseName(PortalDialog.portalName));
      expect(
        await request.answer.timeout(const Duration(seconds: 5)),
        _unavailable(PathGap.noAnswer),
        reason: 'whole bus: $wholeBus',
      );
    }
  });

  // Mutation proof: name every error a missing dialog, and the person is told
  // to install what they have.
  test('an error after the question was taken is no answer', () async {
    for (final String uri in <String>[
      'file:///home/a/%FF',
      'file://host/share',
      'https://example.org/a',
    ]) {
      final FakeBus bus = await FakeBus.start();
      await bus.serve(
        FakePortal(PortalManner.answersEarly, uris: <String>[uri]),
      );
      expect(
        await bus.dialog().ask(_folder, title: 'T').answer,
        _unavailable(PathGap.noAnswer),
        reason: uri,
      );
    }
    final FakeBus bus = await FakeBus.start();
    final FakePortal portal = FakePortal(PortalManner.takes);
    await bus.serve(portal);
    final DesktopRequest request = bus
        .dialog(readBackends: () async => throw const FormatException('x'))
        .ask(_folder, title: 'T');
    await portal.opened.future;
    await Future<void>.delayed(const Duration(milliseconds: 200));
    await portal.answer(2);
    expect(await request.answer, _unavailable(PathGap.noAnswer));
  });

  test('a backend that failed late has no dialog', () async {
    final FakeBus bus = await FakeBus.start();
    final FakePortal portal = FakePortal(PortalManner.takes);
    await bus.serve(portal);
    final DesktopRequest request = bus.dialog().ask(_folder, title: 'T');
    await portal.opened.future;
    await Future<void>.delayed(const Duration(milliseconds: 200));
    await portal.answer(2);
    expect(await request.answer, _unavailable(PathGap.noDialog));
  });

  test('a withdrawn question closes its dialog', () async {
    final FakeBus bus = await FakeBus.start();
    final FakePortal portal = FakePortal(PortalManner.takes);
    await bus.serve(portal);
    final DesktopRequest request = bus.dialog().ask(_folder, title: 'T');
    await portal.opened.future;
    await Future<void>.delayed(const Duration(milliseconds: 100));
    request.withdraw();
    expect(await request.answer, isA<PathCancelled>());
    await Future<void>.delayed(const Duration(milliseconds: 200));
    expect(portal.closed, isNotEmpty);
  });

  test('saving offers the name, and a file is not a folder', () async {
    final FakeBus bus = await FakeBus.start();
    final FakePortal portal = FakePortal(
      PortalManner.answersEarly,
      uris: <String>['file:///work/a.har'],
    );
    await bus.serve(portal);
    await bus.dialog().ask(const PathQuestion.save('a.har'), title: 'T').answer;
    await bus
        .dialog()
        .ask(const PathQuestion(PathKind.file), title: 'T')
        .answer;
    expect(portal.asked.first.$1, 'SaveFile');
    expect(portal.asked.first.$3['current_name']!.asString(), 'a.har');
    expect(portal.asked.last.$1, 'OpenFile');
    expect(portal.asked.last.$3['directory']!.asBoolean(), isFalse);
  });

  test('finds the installed backends in their files', () async {
    final Directory dir = await Directory.systemTemp.createTemp('hum-portals');
    addTearDown(() => dir.delete(recursive: true));
    final Directory portals = Directory(
      '${dir.path}/xdg-desktop-portal/portals',
    );
    await portals.create(recursive: true);
    String file(String name, String interface) =>
        '[portal]\nDBusName=org.example.$name\n'
        'Interfaces=org.freedesktop.impl.portal.$interface;\n';
    await File('${portals.path}/files.portal')
        .writeAsString(file('files', 'FileChooser'));
    await File('${portals.path}/shots.portal')
        .writeAsString(file('shots', 'Screenshot'));
    await File('${portals.path}/files.portal.bak')
        .writeAsString(file('old', 'FileChooser'));
    const Set<String> found = <String>{'org.example.files'};
    expect(
      await installedDialogBackends(<String, String>{
        'XDG_DATA_DIRS': '/nonexistent:${dir.path}',
      }),
      found,
    );
    expect(
      await installedDialogBackends(<String, String>{
        'XDG_DESKTOP_PORTAL_DIR': portals.path,
        'XDG_DATA_DIRS': '/nonexistent',
      }),
      found,
    );
  });

  test('a portal file names its backend only when it shows dialogs', () {
    expect(
      dialogBackendName(
        '[portal]\nDBusName=org.gnome.Nautilus\n'
        'Interfaces=org.freedesktop.impl.portal.FileChooser;\n',
      ),
      'org.gnome.Nautilus',
    );
    expect(
      dialogBackendName(
        '[portal]\nDBusName=org.freedesktop.impl.portal.desktop.wlr\n'
        'Interfaces=org.freedesktop.impl.portal.Screenshot;\n',
      ),
      isNull,
    );
  });
}
