// The application's own path dialog, and the note beside a desktop's dialog
// that has not answered for a while (#319).

import 'dart:async';

import 'package:alchemist/alchemist.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/path_dialog/path_chooser.dart';
import 'package:humanitl/core/ui/path_dialog/path_dialog.dart';
import 'package:humanitl/core/ui/path_dialog/path_question.dart';
import 'package:humanitl/core/ui/path_dialog/path_reader.dart';

import '../core/ui/path_dialog/harness.dart';
import 'support/golden_variants.dart';

const BoxConstraints _small = BoxConstraints.tightFor(width: 900, height: 640);
const BoxConstraints _large = BoxConstraints.tightFor(width: 1280, height: 800);

PumpAction _asking({
  String typed = '',
  int marked = 0,
  PathQuestion question = const PathQuestion(PathKind.project),
  Duration wait = Duration.zero,
}) => (WidgetTester tester) async {
  await tester.pumpAndSettle();
  final ProviderContainer container = ProviderScope.containerOf(
    tester.element(find.byType(PathDialogHost)),
  );
  // Goldens run as Android; the platform is read once, when asking.
  debugDefaultTargetPlatformOverride = TargetPlatform.linux;
  unawaited(container.read(pathDialogsProvider.notifier).choose(question));
  debugDefaultTargetPlatformOverride = null;
  await tester.pump(wait);
  await tester.pumpAndSettle();
  if (typed.isNotEmpty) {
    await tester.enterText(find.byType(EditableText), typed);
    await tester.pumpAndSettle();
  }
  for (int i = 0; i < marked; i++) {
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
  }
  await tester.pumpAndSettle();
};

Widget Function(GoldenVariant) _host([
  PathAnswer? answer = const PathUnavailable(PathGap.noDialog),
]) =>
    (GoldenVariant variant) => goldenFrame(
      variant: variant,
      overrides: [
        portalDialogProvider.overrideWithValue(FakeDesktop()..atOnce = answer),
        pathReaderProvider.overrideWithValue(adasHome),
        daemonClientProvider.overrideWithValue(
          FakeDaemonClient()..projects = adasProjects,
        ),
      ],
      child: const PathDialogHost(child: SizedBox.expand()),
    );

void main() {
  goldenVariants(
    'path_dialog_900',
    constraints: _small,
    pumpBeforeTest: _asking(),
    builder: _host(),
  );
  goldenVariants(
    'path_dialog_1280',
    constraints: _large,
    pumpBeforeTest: _asking(),
    builder: _host(),
  );
  goldenVariants(
    'path_dialog_completing_900',
    constraints: _small,
    pumpBeforeTest: _asking(typed: '~/projects/', marked: 2),
    builder: _host(),
  );
  goldenVariants(
    'path_dialog_error_1280',
    constraints: _large,
    pumpBeforeTest: _asking(typed: '~/projects/analytic-engine'),
    builder: _host(),
  );
  goldenVariants(
    'path_dialog_save_900',
    constraints: _small,
    pumpBeforeTest: _asking(
      typed: '~/',
      question: const PathQuestion.save('flows-2026-12-22.har'),
    ),
    builder: _host(),
  );
  goldenVariants(
    'path_dialog_waiting_900',
    constraints: _small,
    pumpBeforeTest: _asking(wait: PathDialogs.noteAfter),
    builder: _host(null),
  );
}
