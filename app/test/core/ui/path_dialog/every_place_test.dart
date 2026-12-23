// Every place that asks for a folder or a file asks in the same way (#319):
// where the desktop has no dialog, the application's own one opens for it.

import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/path_dialog/path_chooser.dart';
import 'package:humanitl/core/ui/path_dialog/path_question.dart';
import 'package:humanitl/core/ui/work_dir_picker.dart';
import 'package:humanitl/features/audit/providers/audit_provider.dart';
import 'package:humanitl/features/history/export/history_export.dart';
import 'package:humanitl/features/history/providers/history_export.dart';
import 'package:humanitl/features/settings/categories/egress_category.dart';

import 'harness.dart';

/// The files that may open a dialog of the platform themselves: the shared
/// way, and the export for macOS, where the platform writes the file.
const Set<String> _platformDialogs = <String>{
  'lib/core/ui/path_dialog/path_chooser.dart',
  'lib/features/history/export/history_export.dart',
};

void main() {
  late ProviderContainer container;
  late FakeDesktop desktop;

  setUp(() {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    desktop = FakeDesktop()..atOnce = const PathUnavailable(PathGap.noDialog);
    container = ProviderContainer(
      overrides: [portalDialogProvider.overrideWithValue(desktop)],
    );
  });
  tearDown(() {
    debugDefaultTargetPlatformOverride = null;
    container.dispose();
  });

  /// Answers the own dialog with [path] and returns what it was asked.
  Future<PathQuestion> answerHere(String path) async {
    await pumpEventQueue();
    final PathDialogState? shown = container.read(pathDialogsProvider);
    expect(shown, isA<PathAsking>());
    container.read(pathDialogsProvider.notifier).answer(path);
    return shown!.question;
  }

  test('a project folder', () async {
    final Future<String?> chosen = container.read(directoryChooserProvider)();
    expect((await answerHere('/srv/thesis')).kind, PathKind.project);
    expect(await chosen, '/srv/thesis');
  });

  test('the folder of an audit export', () async {
    final Future<String?> chosen = container.read(auditFolderChooserProvider)(
      dialogTitle: 'Audit',
    );
    final PathQuestion asked = await answerHere('/srv/audit');
    expect((asked.kind, asked.title), (PathKind.folder, 'Audit'));
    expect(await chosen, '/srv/audit');
  });

  test('the certificate of an upstream proxy', () async {
    final Future<String?> chosen = container.read(caFileChooserProvider)(
      dialogTitle: 'CA',
    );
    final PathQuestion asked = await answerHere('/srv/ca.pem');
    expect((asked.kind, asked.title), (PathKind.file, 'CA'));
    expect(await chosen, '/srv/ca.pem');
  });

  test('the export of the history, over no file that is there', () async {
    final Directory dir = Directory.systemTemp.createTempSync('humanitl-319-');
    addTearDown(() => dir.deleteSync(recursive: true));
    File('${dir.path}/flows.har').writeAsStringSync('older');
    final Future<List<String>> written = container
        .read(historyExportTargetProvider)
        .save(
          HistoryExportResult(
            bytes: Uint8List.fromList(<int>[1, 2]),
            format: HistoryExportFormat.har,
            flowCount: 1,
          ),
          fileName: 'flows.har',
          dialogTitle: 'Export',
        );
    final PathQuestion asked = await answerHere(dir.path);
    expect((asked.kind, asked.fileName), (PathKind.save, 'flows.har'));
    expect(await written, <String>['${dir.path}/flows-2.har']);
    expect(File('${dir.path}/flows-2.har').readAsBytesSync(), <int>[1, 2]);
    expect(File('${dir.path}/flows.har').readAsStringSync(), 'older');
  });

  test('a file the person agreed to replace is replaced', () async {
    final Directory dir = Directory.systemTemp.createTempSync('humanitl-319-');
    addTearDown(() => dir.deleteSync(recursive: true));
    final String path = '${dir.path}/flows.har';
    File(path).writeAsStringSync('older');
    desktop.atOnce = PathChosen(path);
    expect(
      await container
          .read(historyExportTargetProvider)
          .save(
            HistoryExportResult(
              bytes: Uint8List.fromList(<int>[1, 2]),
              format: HistoryExportFormat.har,
              flowCount: 1,
            ),
            fileName: 'flows.har',
            dialogTitle: 'Export',
          ),
      <String>[path],
    );
    expect(File(path).readAsBytesSync(), <int>[1, 2]);
  });

  test('no other file opens a dialog of the platform', () {
    final Set<String> found = <String>{
      for (final FileSystemEntity file in Directory(
        'lib',
      ).listSync(recursive: true))
        if (file.path.endsWith('.dart') &&
            File(file.path).readAsStringSync().contains('FilePicker.'))
          file.path,
    };
    expect(found, _platformDialogs);
  });
}
