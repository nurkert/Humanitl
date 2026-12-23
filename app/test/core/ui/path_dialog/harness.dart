// The path dialog on a small file system in a temporary folder, and a desktop
// that answers as the test says (#319).

import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/path_dialog/path_chooser.dart';
import 'package:humanitl/core/ui/path_dialog/path_dialog.dart';
import 'package:humanitl/core/ui/path_dialog/path_question.dart';
import 'package:humanitl/core/ui/path_dialog/path_reader.dart';
import 'package:humanitl/core/ui/path_dialog/portal_dialog.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/l10n/l10n.dart';

/// A desktop that answers when the test says so.
class FakeDesktop extends PortalDialog {
  /// The questions, in order.
  final List<FakeRequest> asked = <FakeRequest>[];

  /// What every question is answered with at once, or null to wait.
  PathAnswer? atOnce;

  @override
  DesktopRequest ask(PathQuestion question, {required String title}) {
    final FakeRequest request = FakeRequest(question, title);
    asked.add(request);
    if (atOnce case final PathAnswer answer) {
      request.done.complete(answer);
    }
    return request;
  }
}

/// One question to [FakeDesktop].
class FakeRequest implements DesktopRequest {
  /// Creates the question.
  FakeRequest(this.question, this.title);

  /// What was asked.
  final PathQuestion question;

  /// Under which heading.
  final String title;

  /// Answers it.
  final Completer<PathAnswer> done = Completer<PathAnswer>();

  /// Completed when the desktop takes the question.
  final Completer<void> accepted = Completer<void>();

  @override
  Future<void> get taken => accepted.future;

  /// Whether the application took it back.
  bool withdrawn = false;

  @override
  Future<PathAnswer> get answer => done.future;

  @override
  void withdraw() {
    withdrawn = true;
    if (!done.isCompleted) {
      done.complete(const PathCancelled());
    }
  }
}

/// A reader of fixed folders, for a test that must not wait for the disk.
class FakeReader extends PathReader {
  /// Creates the reader over [tree]: a folder and its entries.
  const FakeReader(
    this.tree, {
    this.denied = const <String>{},
    this.readOnly = const <String>{},
    this.slow,
    super.home = '/home/ada',
    super.start = '/home/ada/projects/analytical-engine',
  });

  /// The folders, by absolute path.
  final Map<String, List<PathEntry>> tree;

  /// The paths nobody may open.
  final Set<String> denied;

  /// The folders nobody can save in.
  final Set<String> readOnly;

  /// What every answer waits for, or null.
  final Future<void>? slow;

  @override
  Future<List<PathEntry>> entries(String folder) async {
    await slow;
    if (denied.contains(folder)) {
      throw PathAccessException(folder, const OSError('', 13));
    }
    return tree[folder] ??
        (throw PathNotFoundException(folder, const OSError('', 2)));
  }

  @override
  Future<PathFinding> look(
    String path, {
    required bool folder,
    bool toSave = false,
  }) async {
    if (toSave && readOnly.contains(path)) {
      return PathFinding.notWritable;
    }
    if (denied.contains(path)) {
      return PathFinding.denied;
    }
    if (tree.containsKey(path)) {
      return folder ? PathFinding.usable : PathFinding.notFile;
    }
    final int slash = path.lastIndexOf('/');
    final bool file = (tree[path.substring(0, slash)] ?? const <PathEntry>[])
        .any(
          (PathEntry e) => !e.isFolder && e.name == path.substring(slash + 1),
        );
    return !file
        ? PathFinding.missing
        : folder
        ? PathFinding.notFolder
        : PathFinding.usable;
  }
}

/// A small home folder.
const FakeReader adasHome = FakeReader(
  <String, List<PathEntry>>{
    '/': <PathEntry>[PathEntry('home'), PathEntry('root')],
    '/home/ada': <PathEntry>[
      PathEntry('.config'),
      PathEntry('Documents'),
      PathEntry('photos'),
      PathEntry('projects'),
      PathEntry('notes.txt', isFolder: false),
    ],
    '/home/ada/.config': <PathEntry>[],
    '/home/ada/Documents': <PathEntry>[],
    '/home/ada/photos': <PathEntry>[],
    '/home/ada/projects': <PathEntry>[
      PathEntry('analytical-engine'),
      PathEntry('analytical-notes'),
      PathEntry('bernoulli'),
    ],
    '/home/ada/projects/analytical-engine': <PathEntry>[],
    '/home/ada/projects/analytical-notes': <PathEntry>[],
    '/home/ada/projects/bernoulli': <PathEntry>[],
  },
  denied: <String>{'/root'},
);

/// Two projects the background service remembers.
const List<ProjectEntry> adasProjects = <ProjectEntry>[
  ProjectEntry(
    projectId: 'p1',
    path: '/home/ada/projects/bernoulli',
    displayName: 'bernoulli',
  ),
  ProjectEntry(
    projectId: 'p2',
    path: '/srv/shared/thesis',
    displayName: 'thesis',
  ),
  ProjectEntry(
    projectId: 'p3',
    path: '/home/ada/gone',
    displayName: 'gone',
    missing: true,
  ),
];

/// What a screen reader is told from now on.
List<String> listen(WidgetTester tester) {
  final List<String> said = <String>[];
  tester.binding.defaultBinaryMessenger.setMockDecodedMessageHandler<Object?>(
    SystemChannels.accessibility,
    (Object? message) async {
      if (message case {'type': 'announce', 'data': {'message': String text}}) {
        said.add(text);
      }
      return null;
    },
  );
  addTearDown(
    () => tester.binding.defaultBinaryMessenger
        .setMockDecodedMessageHandler<Object?>(
          SystemChannels.accessibility,
          null,
        ),
  );
  return said;
}

/// The host over [screen], an empty one by default, and the container that asks it.
Future<ProviderContainer> pumpHost(
  WidgetTester tester,
  FakeDesktop desktop, {
  PathReader reader = adasHome,
  Locale locale = const Locale('en'),
  Size size = const Size(900, 640),
  double textScale = 1,
  FocusNode? below,
  Widget screen = const SizedBox.expand(),
}) async {
  await tester.binding.setSurfaceSize(size);
  addTearDown(() => tester.binding.setSurfaceSize(null));
  final ProviderContainer container = ProviderContainer(
    overrides: [
      portalDialogProvider.overrideWithValue(desktop),
      pathReaderProvider.overrideWithValue(reader),
      daemonClientProvider.overrideWithValue(
        FakeDaemonClient()..projects = adasProjects,
      ),
    ],
  );
  addTearDown(container.dispose);
  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: container,
      child: WidgetsApp(
        color: const Color(0xFF000000),
        locale: locale,
        localizationsDelegates: <LocalizationsDelegate<Object?>>[
          ...AppLocalizations.localizationsDelegates,
          ...hLocalizationsDelegates,
        ],
        supportedLocales: AppLocalizations.supportedLocales,
        pageRouteBuilder: <T>(RouteSettings settings, WidgetBuilder builder) =>
            PageRouteBuilder<T>(
              settings: settings,
              pageBuilder: (BuildContext context, _, _) => builder(context),
            ),
        builder: (BuildContext context, Widget? child) => MediaQuery(
          data: MediaQuery.of(context).copyWith(
            size: size,
            textScaler: TextScaler.linear(textScale),
            supportsAnnounce: true,
          ),
          child: HTheme(tokens: HTokens.dark, child: child!),
        ),
        home: PathDialogHost(
          child: Focus(focusNode: below, autofocus: true, child: screen),
        ),
      ),
    ),
  );
  await tester.pump();
  return container;
}
