// The path dialog in the whole application (#319).

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/path_dialog/path_chooser.dart';
import 'package:humanitl/core/ui/path_dialog/path_question.dart';
import 'package:humanitl/core/ui/path_dialog/path_reader.dart';
import 'package:humanitl/features/onboarding/widgets/ready_screen.dart';
import 'package:humanitl/features/setup/setup_screen.dart';

import '../../../harness/app_harness.dart';
import 'harness.dart';

final TargetPlatformVariant _linux = TargetPlatformVariant.only(
  TargetPlatform.linux,
);

final Finder _dialog = find.byKey(const Key('path-dialog'));
final Finder _waiting = find.byKey(const Key('path-dialog-waiting'));
final Finder _primary = find.byKey(const Key('onboarding-primary'));
final Finder _projects = find.byKey(const Key('start-projects'));

List<Override> _with(FakeDesktop desktop) => <Override>[
  portalDialogProvider.overrideWithValue(desktop),
  pathReaderProvider.overrideWithValue(adasHome),
];

const Size _small = Size(900, 640);

FakeDesktop _noDialog() =>
    FakeDesktop()..atOnce = const PathUnavailable(PathGap.noDialog);

/// The dialog and its two buttons stand in the window and can be pressed.
void _expectInside(WidgetTester tester) {
  expect(_dialog, findsOneWidget);
  for (final String key in <String>['path-dialog-cancel', 'path-dialog-use']) {
    final Finder part = find.byKey(Key(key));
    expect(part.hitTestable(), findsOneWidget, reason: key);
    final Rect at = tester.getRect(part);
    expect(
      (Offset.zero & _small).expandToInclude(at),
      Offset.zero & _small,
      reason: key,
    );
  }
}

void main() {
  // Mutation proof: leave [PathDialogHost] out of the application.
  testWidgets('"New project" opens the own dialog where the desktop has none', (
    tester,
  ) async {
    await pumpApp(
      tester,
      client: FakeDaemonClient(),
      startWindow: true,
      overrides: _with(
        FakeDesktop()..atOnce = const PathUnavailable(PathGap.noDialog),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('start-new-project')));
    await tester.pumpAndSettle();
    expect(_dialog.hitTestable(), findsOneWidget);
    // The keyboard is in its field.
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(_dialog, findsNothing);
    expect(find.byKey(const Key('first-start')), findsOneWidget);
  }, variant: _linux);

  // Mutation proof: read the second press as a cancelled dialog, and the
  // setup is gone while the first question is still open.
  testWidgets('a second press while the desktop is asked leaves nothing', (
    tester,
  ) async {
    final FakeDesktop desktop = FakeDesktop();
    await pumpApp(
      tester,
      client: FakeDaemonClient()..onboardingFinished = null,
      startWindow: true,
      overrides: _with(desktop),
    );
    await tester.pumpAndSettle();
    for (int step = 0; step < 8 && desktop.asked.isEmpty; step++) {
      await tester.ensureVisible(_primary);
      await tester.tap(_primary);
      // Not a second longer: the note would already stand.
      await tester.pump(const Duration(milliseconds: 500));
    }
    expect(desktop.asked, hasLength(1));
    await tester.tap(_primary);
    await tester.pump();
    expect(desktop.asked, hasLength(1));
    expect(_primary, findsOneWidget);
    expect(_projects, findsNothing);

    await tester.pump(PathDialogs.noteAfter);
    await tester.pump();
    expect(_waiting, findsOneWidget);

    desktop.asked.single.done.complete(const PathCancelled());
    await tester.pumpAndSettle();
    expect(_waiting, findsNothing);
    expect(_projects, findsOneWidget);
  }, variant: _linux);

  testWidgets('the first run asks in a window of 900x640, and Escape closes '
      'the dialog only', (tester) async {
    await pumpApp(
      tester,
      client: FakeDaemonClient()..onboardingFinished = null,
      startWindow: true,
      size: _small,
      overrides: _with(_noDialog()),
    );
    await tester.pumpAndSettle();
    for (int step = 0; step < 8 && _dialog.evaluate().isEmpty; step++) {
      await tester.ensureVisible(_primary);
      await tester.tap(_primary);
      await tester.pumpAndSettle();
    }
    _expectInside(tester);
    expect(_primary.hitTestable(), findsNothing);
    // The flow below keeps its screen: neither "Back" nor "Next" answers to
    // a key meant for the dialog.
    expect(find.byType(ReadyScreen), findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(_dialog, findsNothing);
    expect(_projects.hitTestable(), findsOneWidget);
    expect(tester.takeException(), isNull);
  }, variant: _linux);

  testWidgets('the setup page asks in a window of 900x640, and the keyboard '
      'returns to its button', (tester) async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..doctorReport = fakeDoctorOk()
      ..sandbox = const SandboxStatus();
    await pumpApp(
      tester,
      client: client,
      size: _small,
      overrides: _with(_noDialog()),
    );
    await pressCtrl(tester, LogicalKeyboardKey.digit6);
    await tester.pumpAndSettle();
    final Finder button = find.descendant(
      of: find.byType(SetupScreen),
      matching: find.byKey(const Key('fix-choose-folder')),
    );
    await tester.ensureVisible(button);
    await tester.pumpAndSettle();
    bool onButton() {
      final BuildContext? at = FocusManager.instance.primaryFocus?.context;
      bool inside = false;
      at?.visitAncestorElements((Element e) {
        inside = e.widget.key == const Key('fix-choose-folder');
        return !inside;
      });
      return inside;
    }

    for (int tab = 0; tab < 40 && !onButton(); tab++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
    }
    expect(onButton(), isTrue);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    _expectInside(tester);
    expect(onButton(), isFalse);

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(_dialog, findsNothing);
    expect(find.byType(SetupScreen), findsOneWidget);
    expect(client.configWrites, isEmpty);
    expect(onButton(), isTrue);
    expect(tester.takeException(), isNull);
  }, variant: _linux);
}
