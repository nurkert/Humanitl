/// The seam between the history and a file on disk.
///
/// The encoders are pure and tested; this file is what turns their bytes into
/// a file somebody can open.
library;

import 'dart:convert';
import 'dart:io';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/foundation.dart';

import '../../../core/ui/path_dialog/path_question.dart';
import '../../../core/ui/path_dialog/path_reader.dart';
import 'csv.dart';
import 'curl.dart';
import 'export_entry.dart';
import 'har.dart';
import 'jsonl.dart';

/// The largest number of flows one export covers.
///
/// Beyond it the menu says so instead of starting a job that would hold every
/// body of five thousand flows in memory at once.
const int historyExportMaxFlows = 5000;

/// What an export writes.
enum HistoryExportFormat {
  /// HAR 1.2, the format every browser's network panel reads.
  har,

  /// JSON Lines, one flow per line, bodies base64.
  jsonl,

  /// The columns of the table, for a spreadsheet.
  csv,

  /// A single flow as a `curl` command line.
  curl;

  /// The media type of the file this format writes.
  String get mimeType => switch (this) {
    HistoryExportFormat.har => 'application/json',
    HistoryExportFormat.jsonl => 'application/x-ndjson',
    HistoryExportFormat.csv => 'text/csv',
    HistoryExportFormat.curl => 'text/x-shellscript',
  };

  /// The extension of the file this format writes, without the dot.
  String get fileExtension => switch (this) {
    HistoryExportFormat.har => 'har',
    HistoryExportFormat.jsonl => 'jsonl',
    HistoryExportFormat.csv => 'csv',
    HistoryExportFormat.curl => 'sh',
  };

  /// True for the format that covers exactly one flow.
  bool get singleFlowOnly => this == HistoryExportFormat.curl;
}

/// The bytes of one export, plus the extra file `curl` needs.
@immutable
class HistoryExportResult {
  /// Creates a result.
  const HistoryExportResult({
    required this.format,
    required this.bytes,
    required this.flowCount,
    this.bodyFile,
  });

  /// Which format was written.
  final HistoryExportFormat format;

  /// The document itself, UTF-8.
  final Uint8List bytes;

  /// How many flows it covers.
  final int flowCount;

  /// The request body that belongs next to a `curl` command, or null.
  final Uint8List? bodyFile;
}

/// Encodes [entries] in [format].
///
/// Top level and free of Flutter types on purpose: `Isolate.run` can call it
/// and hand the bytes back (`docs/UX.md` 7).
HistoryExportResult encodeHistoryExport({
  required HistoryExportFormat format,
  required List<HistoryExportEntry> entries,
  required String creatorVersion,
}) {
  if (format.singleFlowOnly && entries.length != 1) {
    throw ArgumentError.value(
      entries.length,
      'entries',
      'the ${format.name} export covers exactly one flow',
    );
  }
  final String text = switch (format) {
    HistoryExportFormat.har => encodeHar(
      entries: entries,
      creatorVersion: creatorVersion,
    ),
    HistoryExportFormat.jsonl => encodeJsonl(entries),
    HistoryExportFormat.csv => encodeCsv(entries),
    HistoryExportFormat.curl => encodeCurl(entries.single),
  };
  return HistoryExportResult(
    format: format,
    bytes: Uint8List.fromList(utf8.encode(text)),
    flowCount: entries.length,
    bodyFile: format == HistoryExportFormat.curl
        ? entries.single.requestBody
        : null,
  );
}

/// What an export covers.
enum HistoryExportScope {
  /// The one row that is selected.
  selected,

  /// Everything the current filter matches, up to [historyExportMaxFlows].
  filtered,
}

/// Where an export ends up.
///
/// An interface with one implementation is usually a defect; this one is the
/// named seam of the issue, and the second implementation is the one every
/// test uses, because a widget test must not open a file dialog.
abstract class HistoryExportTarget {
  /// Asks where to write and writes [result] there.
  ///
  /// Returns every file that was created, or an empty list when the person
  /// dismissed the dialog. [fileName] is the name the dialog offers.
  Future<List<String>> save(
    HistoryExportResult result, {
    required String fileName,
    required String dialogTitle,
  });
}

/// Asks where to save; null when the person cancelled.
typedef SavePathChooser = Future<SavePlace?> Function({
  required String fileName,
  required String dialogTitle,
});

/// The save dialog of the desktop, or the application's own where that has
/// none (#319).
class DialogExportTarget implements HistoryExportTarget {
  /// Creates the target; [choosePath] asks on Linux. On macOS the dialog
  /// comes from `file_picker`, which writes the file itself.
  const DialogExportTarget(this.choosePath);

  /// Asks where to write.
  final SavePathChooser choosePath;

  @override
  Future<List<String>> save(
    HistoryExportResult result, {
    required String fileName,
    required String dialogTitle,
  }) async {
    final String? path;
    if (defaultTargetPlatform == TargetPlatform.linux) {
      final SavePlace? place = await choosePath(
        fileName: fileName,
        dialogTitle: dialogTitle,
      );
      final File? written = switch (place) {
        null => null,
        // The dialog of the desktop asked before it replaced a file.
        SavePlace(:final String path, confirmed: true) => await File(
          path,
        ).writeAsBytes(result.bytes, flush: true),
        SavePlace(:final String path) => await writeNewFile(
          File(path).parent.path,
          path.substring(path.lastIndexOf('/') + 1),
          result.bytes,
        ),
      };
      path = written?.path;
    } else {
      final Uri? written = await FilePicker.saveFile(
        fileName: fileName,
        bytes: result.bytes,
        mimeType: result.format.mimeType,
        dialogTitle: dialogTitle,
      );
      path = written == null || !written.isScheme('file')
          ? written?.toString()
          : written.toFilePath();
    }
    // Dismissed: nothing was written, and the surface says exactly that.
    return path == null ? const <String>[] : writeBeside(result, path);
  }

  /// Writes the file the dialog named, plus the body file a `curl` export
  /// needs beside it.
  ///
  /// Split out so that a test can exercise the part that does not open a
  /// dialog: what happens to a file that is already there is the half worth
  /// proving.
  @visibleForTesting
  Future<List<String>> writeBeside(
    HistoryExportResult result,
    String path,
  ) async => writeBodyBeside(result, path);
}

/// The paths of [path] and of the body file a `curl` export needs beside it.
///
/// The caller has already put the document itself at [path]; only the second
/// file is written here. An existing file is never overwritten: nobody asked
/// for that file, so nothing of theirs may disappear under it.
Future<List<String>> writeBodyBeside(
  HistoryExportResult result,
  String path,
) async {
  final List<String> paths = <String>[path];
  final Uint8List? body = result.bodyFile;
  if (body != null && body.isNotEmpty) {
    // The dialog asked about one file; the second one is the export's own
    // idea, so it may not take a name that is already in use.
    final File beside = await writeNewFile(
      File(path).parent.path,
      curlBodyFileName,
      body,
    );
    paths.add(beside.path);
  }
  return paths;
}

/// Ein Ziel, das ohne Dialog an einen vorher genannten Pfad schreibt.
///
/// Der Weg, den ein Lauf ohne Bildschirm-Dialog nimmt: `HUMANITL_E2E_HAR`
/// nennt den Pfad, [LaunchOptions.harExportPath] trägt ihn, und der Anbieter
/// des Exportziels wählt diese Klasse statt [DialogExportTarget]. Der
/// Rest des Weges bleibt derselbe wie für einen Menschen — dieselbe Menge,
/// derselbe Kodierer, dieselben Bytes —, denn nur der Dialog fehlt hier, nicht
/// der Export (`backlog/CONVENTIONS.md` 4.13, 4.22). Unter `xvfb` gibt es
/// kein XDG-Portal und niemanden, der einen Dialog beantwortet.
///
/// [LaunchOptions.harExportPath]: ../../../core/ipc/launch_options.dart
class FileExportTarget implements HistoryExportTarget {
  /// Creates a target that writes to [path].
  const FileExportTarget(this.path);

  /// The file every export of this run is written to.
  final String path;

  @override
  Future<List<String>> save(
    HistoryExportResult result, {
    required String fileName,
    required String dialogTitle,
  }) async {
    final File file = File(path);
    final Directory parent = file.parent;
    if (!parent.existsSync()) {
      await parent.create(recursive: true);
    }
    await file.writeAsBytes(result.bytes, flush: true);
    return writeBodyBeside(result, file.path);
  }
}
