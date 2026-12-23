// The application's own path dialog and when it opens (#319).

import 'dart:async';

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/path_dialog/path_chooser.dart';
import 'package:humanitl/core/ui/path_dialog/path_question.dart';
import 'package:humanitl/core/ui/path_dialog/path_reader.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/core/ui/work_dir_picker.dart';

import '../../../harness/layout_fonts.dart';
import 'harness.dart';

/// The desktop of these tests is Linux; `flutter test` says Android.
const TargetPlatformVariant _linux = TargetPlatformVariant(<TargetPlatform>{
  TargetPlatform.linux,
});

final Finder _dialog = find.byKey(const Key('path-dialog'));
final Finder _waiting = find.byKey(const Key('path-dialog-waiting'));
final Finder _use = find.byKey(const Key('path-dialog-use'));

FakeDesktop _without([PathGap gap = PathGap.noDialog]) =>
    FakeDesktop()..atOnce = PathUnavailable(gap);

/// Asks, and keeps what came back.
class _Asked {
  String? path;
  bool done = false;
}

Future<_Asked> _ask(
  WidgetTester tester,
  ProviderContainer container, [
  PathQuestion question = const PathQuestion(PathKind.project),
]) async {
  final _Asked asked = _Asked();
  container.read(pathDialogsProvider.notifier).choose(question).then((
    String? path,
  ) {
    asked
      ..path = path
      ..done = true;
  }).ignore();
  await tester.pump();
  await tester.pump();
  await tester.pump();
  return asked;
}

Future<void> _type(WidgetTester tester, String text) async {
  await tester.enterText(
    find.descendant(of: _dialog, matching: find.byType(EditableText)),
    text,
  );
  await tester.pump();
  await tester.pump();
}

Future<void> _key(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyEvent(key);
  await tester.pump();
  await tester.pump();
}

String _field(WidgetTester tester) => tester
    .widget<EditableText>(
      find.descendant(of: _dialog, matching: find.byType(EditableText)),
    )
    .controller
    .text;

String _line(WidgetTester tester) =>
    tester.widget<Text>(find.byKey(const Key('path-dialog-line'))).data!;

List<String> _choices(WidgetTester tester) => <String>[
  for (final Element row
      in find
          .byWidgetPredicate(
            (Widget w) =>
                w.key is ValueKey<String> &&
                (w.key! as ValueKey<String>).value.startsWith('path-choice-'),
          )
          .evaluate())
    (row.widget.key! as ValueKey<String>).value.substring(12),
];

void main() {
  setUpAll(loadLayoutFonts);

  testWidgets('a desktop that answers is all there is', (tester) async {
    final FakeDesktop desktop = FakeDesktop();
    final ProviderContainer container = await pumpHost(tester, desktop);
    final _Asked asked = await _ask(tester, container);
    expect(desktop.asked.single.title, 'Choose a project folder');
    expect(_dialog, findsNothing);
    desktop.asked.single.done.complete(const PathChosen('/work'));
    await tester.pump();
    expect(asked.path, '/work');
    expect(_dialog, findsNothing);
    expect(_waiting, findsNothing);
  }, variant: _linux);

  testWidgets('without a dialog of the desktop the own one opens', (
    tester,
  ) async {
    final ProviderContainer container = await pumpHost(tester, _without());
    final _Asked asked = await _ask(tester, container);
    expect(_dialog, findsOneWidget);
    expect(
      find.text(
        'Your desktop has no dialog for files and folders; the package '
        'xdg-desktop-portal-gtk adds one.',
      ),
      findsOneWidget,
    );
    expect(find.textContaining('DBus'), findsNothing);
    await _key(tester, LogicalKeyboardKey.escape);
    expect(asked.done, isTrue);
    expect(asked.path, isNull);
    expect(_dialog, findsNothing);
  }, variant: _linux);

  // The button every screen draws goes this way: nothing else to call, and
  // no card with the text of the platform. Mutation proof: read the desktop
  // directly in `directoryChooserProvider`.
  testWidgets('the project folder is chosen the same way everywhere', (
    tester,
  ) async {
    final ProviderContainer container = await pumpHost(tester, _without());
    String? chosen;
    container.read(directoryChooserProvider)().then((String? path) {
      chosen = path;
    }).ignore();
    await tester.pump();
    await tester.pump();
    await _type(tester, '~/projects/bernoulli');
    await _key(tester, LogicalKeyboardKey.enter);
    expect(chosen, '/home/ada/projects/bernoulli');
    expect(container.read(folderDialogFailureProvider), isNull);
  }, variant: _linux);

  // Mutation proof: keep the first time limit once the desktop has taken the
  // question, and the note stands behind every dialog that opened normally.
  testWidgets('no note stands behind a dialog that just opened', (
    tester,
  ) async {
    final FakeDesktop desktop = FakeDesktop();
    final ProviderContainer container = await pumpHost(tester, desktop);
    for (final Duration before in <Duration>[
      const Duration(milliseconds: 100),
      const Duration(seconds: 3),
    ]) {
      await _ask(tester, container);
      final FakeRequest request = desktop.asked.last;
      await tester.pump(before);
      await tester.pump();
      expect(
        _waiting,
        before < PathDialogs.noteAfter ? findsNothing : findsOneWidget,
        reason: 'nothing else shows that the press arrived',
      );
      request.accepted.complete();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 5900));
      await tester.pump();
      expect(_waiting, findsNothing, reason: 'taken after $before');
      expect((await _ask(tester, container)).done, isTrue);
      expect(
        request,
        desktop.asked.last,
        reason: 'a second press asks nothing',
      );
      await tester.pump(const Duration(milliseconds: 200));
      await tester.pump();
      expect(_waiting, findsOneWidget);
      request.done.complete(const PathCancelled());
      await tester.pump();
      await tester.pump();
    }
  }, variant: _linux);

  // Mutation proof: let `noteAfter` open the own dialog itself, and an open
  // dialog of the desktop is replaced.
  testWidgets('an open dialog of the desktop is never replaced', (
    tester,
  ) async {
    final FakeDesktop desktop = FakeDesktop();
    final ProviderContainer container = await pumpHost(tester, desktop);
    final _Asked asked = await _ask(tester, container);
    await tester.pump(PathDialogs.noteAfter);
    await tester.pump();
    expect(_waiting, findsOneWidget);
    await tester.pump(const Duration(minutes: 5));
    expect(_dialog, findsNothing);
    expect(desktop.asked.single.withdrawn, isFalse);
    desktop.asked.single.done.complete(const PathChosen('/late'));
    await tester.pump();
    await tester.pump();
    expect(asked.path, '/late');
    expect(_waiting, findsNothing);
  }, variant: _linux);

  testWidgets('whoever sees no dialog chooses here', (tester) async {
    final FakeDesktop desktop = FakeDesktop();
    final ProviderContainer container = await pumpHost(tester, desktop);
    final _Asked asked = await _ask(tester, container);
    await tester.pump(PathDialogs.noteAfter);
    await tester.pump();
    await tester.tap(find.byKey(const Key('path-dialog-choose-here')));
    await tester.pump();
    await tester.pump();
    expect(desktop.asked.single.withdrawn, isTrue);
    expect(_waiting, findsNothing);
    expect(_dialog, findsOneWidget);
    expect(find.byKey(const Key('path-dialog-gap')), findsNothing);
    await tester.tap(find.byKey(const Key('path-dialog-cancel')));
    await tester.pump();
    expect(asked.done, isTrue);
    expect(asked.path, isNull);
  }, variant: _linux);

  testWidgets('a second question while one is open asks nothing', (
    tester,
  ) async {
    final FakeDesktop desktop = FakeDesktop();
    final ProviderContainer container = await pumpHost(tester, desktop);
    await _ask(tester, container);
    final _Asked second = await _ask(tester, container);
    expect(second.done, isTrue);
    expect(desktop.asked, hasLength(1));
    desktop.asked.single.done.complete(const PathCancelled());
    await tester.pump();
    await _ask(tester, container);
    expect(desktop.asked, hasLength(2));
    desktop.asked.last.done.complete(const PathCancelled());
    await tester.pump();
  }, variant: _linux);

  testWidgets('suggests where the person started and the last projects', (
    tester,
  ) async {
    final ProviderContainer container = await pumpHost(tester, _without());
    await _ask(tester, container);
    expect(_choices(tester), <String>[
      '~/projects/analytical-engine/',
      '~/projects/bernoulli/',
      '/srv/shared/thesis/',
      '~/',
    ]);
  }, variant: _linux);

  // Mutation proof: draw the layer without [BlockSemantics].
  testWidgets('assistive technology presses nothing behind the note or the '
      'dialog', (tester) async {
    final SemanticsHandle semantics = tester.ensureSemantics();
    int pressed = 0;
    final FakeDesktop desktop = FakeDesktop();
    final ProviderContainer container = await pumpHost(
      tester,
      desktop,
      screen: Center(
        child: HButton(onPressed: () => pressed++, child: const Text('Behind')),
      ),
    );
    final int button = tester.getSemantics(find.text('Behind')).id;
    void press() => tester.binding.renderViews.single.owner!.semanticsOwner!
        .performAction(button, SemanticsAction.tap);
    press();
    expect(pressed, 1);

    final _Asked asked = await _ask(tester, container);
    await tester.pump(PathDialogs.noteAfter);
    await tester.pump();
    expect(_waiting, findsOneWidget);
    press();
    expect(pressed, 1);
    expect(find.semantics.byLabel('Behind'), findsNothing);

    await tester.tap(find.byKey(const Key('path-dialog-choose-here')));
    await tester.pumpAndSettle();
    expect(_dialog, findsOneWidget);
    press();
    expect(pressed, 1);

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(asked.done, isTrue);
    expect(find.semantics.byLabel('Behind'), findsOne);
    semantics.dispose();
  }, variant: _linux);

  testWidgets('the keyboard alone finds a folder', (tester) async {
    final FocusNode below = FocusNode();
    addTearDown(below.dispose);
    final ProviderContainer container = await pumpHost(
      tester,
      _without(),
      below: below,
    );
    final _Asked asked = await _ask(tester, container);
    expect(below.hasPrimaryFocus, isFalse);

    // Tab completes what is unambiguous, and then as far as names agree.
    await _type(tester, '~/pr');
    await _key(tester, LogicalKeyboardKey.tab);
    expect(_field(tester), '~/projects/');
    await _type(tester, '~/projects/an');
    await _key(tester, LogicalKeyboardKey.tab);
    expect(_field(tester), '~/projects/analytical-');

    // The arrows mark, Enter opens the marked folder, Enter takes it.
    await _key(tester, LogicalKeyboardKey.arrowDown);
    await _key(tester, LogicalKeyboardKey.arrowDown);
    await _key(tester, LogicalKeyboardKey.enter);
    expect(_field(tester), '~/projects/analytical-notes/');
    expect(asked.done, isFalse);
    await _key(tester, LogicalKeyboardKey.enter);
    await tester.pump();
    expect(asked.path, '/home/ada/projects/analytical-notes');
    expect(below.hasPrimaryFocus, isTrue);
  }, variant: _linux);

  testWidgets('Tab with nothing to complete moves on to the buttons', (
    tester,
  ) async {
    final ProviderContainer container = await pumpHost(tester, _without());
    final _Asked asked = await _ask(tester, container);
    await _type(tester, '~/projects/bernoulli/');
    await _key(tester, LogicalKeyboardKey.tab);
    await _key(tester, LogicalKeyboardKey.tab);
    await _key(tester, LogicalKeyboardKey.enter);
    await tester.pump();
    expect(asked.path, '/home/ada/projects/bernoulli');
  }, variant: _linux);

  testWidgets('hidden folders show after a dot, files never', (tester) async {
    final ProviderContainer container = await pumpHost(tester, _without());
    await _ask(tester, container);
    await _type(tester, '~/');
    expect(_choices(tester), <String>[
      '~/Documents/',
      '~/photos/',
      '~/projects/',
    ]);
    await _type(tester, '~/.');
    expect(_choices(tester), <String>['~/.config/']);
  }, variant: _linux);

  testWidgets('says plainly what is wrong with a path', (tester) async {
    final ProviderContainer container = await pumpHost(tester, _without());
    final _Asked asked = await _ask(tester, container);
    const String keys = 'Arrow keys select, Tab completes, Enter opens.';
    await _type(tester, '~/pro');
    expect(_line(tester), keys);
    await _type(tester, '~/nowhere');
    expect(_line(tester), 'This folder does not exist.');
    await _type(tester, '~/notes.txt');
    expect(_line(tester), 'This is a file, not a folder.');
    await _type(tester, '/root/');
    expect(_line(tester), 'You are not allowed to open this.');
    await tester.tap(_use);
    await tester.pump();
    expect(asked.done, isFalse);
    await _type(tester, '~/pro');
    expect(_line(tester), keys);
    await tester.tap(_use);
    await tester.pump();
    expect(_line(tester), 'This folder does not exist.');
  }, variant: _linux);

  testWidgets('a file is chosen among files', (tester) async {
    final ProviderContainer container = await pumpHost(tester, _without());
    final _Asked asked = await _ask(
      tester,
      container,
      const PathQuestion(PathKind.file, title: 'Choose a CA file'),
    );
    expect(find.text('Choose a CA file'), findsOneWidget);
    await _type(tester, '~/');
    expect(_choices(tester), contains('~/notes.txt'));
    await tester.tap(_use);
    await tester.pump();
    expect(_line(tester), 'This is a folder, not a file.');
    await tester.tap(
      find.byKey(const ValueKey<String>('path-choice-~/notes.txt')),
    );
    await tester.pump();
    await tester.tap(_use);
    await tester.pump();
    expect(asked.path, '/home/ada/notes.txt');
  }, variant: _linux);

  testWidgets('saving asks for the folder and keeps the name', (tester) async {
    final ProviderContainer container = await pumpHost(tester, _without());
    final Future<SavePlace?> saved = container
        .read(pathDialogsProvider.notifier)
        .chooseSave('flows.har');
    await tester.pump();
    await tester.pump();
    expect(find.text('Choose the folder for flows.har.'), findsOneWidget);
    await _type(tester, '~');
    await tester.tap(_use);
    await tester.pump();
    final SavePlace place = (await saved)!;
    expect(place.path, '/home/ada/flows.har');
    expect(place.confirmed, isFalse, reason: 'nobody was asked to replace it');
  }, variant: _linux);

  testWidgets('a folder nobody can save in keeps the dialog open', (
    tester,
  ) async {
    final ProviderContainer container = await pumpHost(
      tester,
      _without(),
      reader: FakeReader(
        adasHome.tree,
        readOnly: const <String>{'/home/ada/photos'},
      ),
    );
    final _Asked asked = await _ask(
      tester,
      container,
      const PathQuestion.save('flows.har'),
    );
    await _type(tester, '~/photos');
    await tester.tap(_use);
    await tester.pump();
    expect(asked.done, isFalse);
    expect(
      _line(tester),
      'You cannot save in this folder. Choose another one.',
    );
  }, variant: _linux);

  // Mutation proof: end the question there, and a click does nothing.
  testWidgets('a dialog that ended without a word leaves a way on', (
    tester,
  ) async {
    final FakeDesktop desktop = FakeDesktop()..atOnce = const PathEnded();
    final ProviderContainer container = await pumpHost(tester, desktop);
    final _Asked closed = await _ask(tester, container);
    expect(_waiting, findsOneWidget);
    expect(find.text("Your desktop's dialog has closed"), findsOneWidget);
    await _key(tester, LogicalKeyboardKey.escape);
    expect((closed.done, closed.path), (true, null));
    expect(_waiting, findsNothing);

    final _Asked failed = await _ask(tester, container);
    await tester.tap(find.byKey(const Key('path-dialog-choose-here')));
    await tester.pump();
    await tester.pump();
    expect(_dialog, findsOneWidget);
    await _type(tester, '~/photos');
    await tester.tap(_use);
    await tester.pump();
    expect(failed.path, '/home/ada/photos');
  }, variant: _linux);

  testWidgets('says that it reads once that takes a while', (tester) async {
    final List<String> said = listen(tester);
    final Completer<void> disk = Completer<void>();
    final ProviderContainer container = await pumpHost(
      tester,
      _without(),
      reader: FakeReader(adasHome.tree, slow: disk.future),
    );
    await _ask(tester, container);
    await _type(tester, '~/pro');
    expect(_line(tester), isNot('Reading…'));
    await tester.pump(const Duration(milliseconds: 1100));
    expect(_line(tester), 'Reading…');
    expect(said, <String>['Reading…']);
    disk.complete();
    await tester.pump();
    await tester.pump();
    expect(_line(tester), isNot('Reading…'));
    expect(_choices(tester), <String>['~/projects/']);
  }, variant: _linux);

  testWidgets('a marked line and a finding are said', (tester) async {
    final List<String> said = listen(tester);
    final ProviderContainer container = await pumpHost(tester, _without());
    await _ask(tester, container);
    await _key(tester, LogicalKeyboardKey.arrowDown);
    expect(said, hasLength(1));
    expect(said.single, startsWith('~/projects/analytical-engine, '));
    await _type(tester, '~/nowhere');
    expect(said.last, 'This folder does not exist.');
  }, variant: _linux);

  // Mutation proof: show the name as it is, and it reads as another one.
  testWidgets('a name that turns the direction stands masked', (tester) async {
    const String name = 'a\u202Egpj\n';
    final SemanticsHandle semantics = tester.ensureSemantics();
    final ProviderContainer container = await pumpHost(
      tester,
      _without(),
      reader: const FakeReader(<String, List<PathEntry>>{
        '/home/ada': <PathEntry>[PathEntry(name)],
        '/home/ada/$name': <PathEntry>[],
      }),
    );
    await _ask(tester, container);
    await _type(tester, '~/a');
    expect(
      tester.widget<HMiddleEllipsis>(find.byType(HMiddleEllipsis)).text,
      'a\uFFFDgpj\uFFFD/',
    );
    expect(find.bySemanticsLabel('a\uFFFDgpj\uFFFD/'), findsOneWidget);
    semantics.dispose();
    await _key(tester, LogicalKeyboardKey.arrowDown);
    await _key(tester, LogicalKeyboardKey.enter);
    expect(_field(tester), '~/$name/', reason: 'the choice keeps the name');
  }, variant: _linux);

  for (final String language in <String>['en', 'de']) {
    testWidgets('fits the smallest window at double text size ($language)', (
      tester,
    ) async {
      final ProviderContainer container = await pumpHost(
        tester,
        _without(),
        locale: Locale(language),
        textScale: 2,
      );
      await _ask(tester, container);
      expect(tester.takeException(), isNull);
      final Rect card = tester.getRect(_use);
      expect(card.bottom, lessThanOrEqualTo(640));
      expect(find.byType(HModal), findsOneWidget);
    }, variant: _linux);
  }
}
