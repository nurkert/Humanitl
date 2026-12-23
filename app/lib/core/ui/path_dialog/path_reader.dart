/// What the application's own path dialog reads from the disk (#319).
///
/// It lists and names what is there and whether this person can open it.
/// Whether a folder may become a project is the background service's decision
/// (ADR-018), and this file never guesses at it.
library;

import 'dart:io';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// What stands at a path.
enum PathFinding {
  /// What was asked for, and it can be opened.
  usable,

  /// Nothing.
  missing,

  /// A file where a folder was asked for.
  notFolder,

  /// A folder where a file was asked for.
  notFile,

  /// Something this person may not open.
  denied,

  /// A folder this person cannot save in.
  notWritable,

  /// Something that cannot be read right now: no plain file, a device that
  /// does not answer, an error of the disk.
  unreadable,
}

/// One entry of a folder.
@immutable
class PathEntry {
  /// Creates the entry.
  const PathEntry(this.name, {this.isFolder = true});

  /// Its name, without the folder.
  final String name;

  /// Whether it is a folder, or a link to one.
  final bool isFolder;

  /// Whether it is hidden by the convention of the leading dot.
  bool get isHidden => name.startsWith('.');
}

/// Reads folders for the dialog. Replaced in tests.
class PathReader {
  /// Creates the reader for [home] and the folder the application was
  /// started in, [start].
  const PathReader({required this.home, required this.start});

  /// The reader of this process.
  factory PathReader.system() {
    final String home = Platform.environment['HOME'] ?? '/';
    String start = home;
    try {
      start = Directory.current.path;
    } on FileSystemException {
      // The folder was removed since the start.
    }
    return PathReader(home: home, start: start);
  }

  /// The home folder.
  final String home;

  /// The folder the application was started in.
  final String start;

  /// The most entries read from one folder; beyond it, typing on finds the
  /// folder all the same.
  static const int maxEntries = 5000;

  /// The absolute path somebody means with [typed]: `~` is the home folder,
  /// and a path without a leading `/` starts there too.
  String absolute(String typed) {
    final String text = typed.trim();
    final String full = switch (text) {
      '~' => home,
      _ when text.startsWith('~/') => '$home/${text.substring(2)}',
      _ when text.startsWith('/') => text,
      _ => '$home/$text',
    };
    final String path = full
        .split('/')
        .where((String part) => part.isNotEmpty && part != '.')
        .join('/');
    return '/$path';
  }

  /// [path] with the home folder written as `~`.
  String display(String path) => path == home
      ? '~'
      : path.startsWith('$home/')
      ? '~${path.substring(home.length)}'
      : path;

  /// How long the links of one folder have together to say what they lead to.
  static const Duration linksWithin = Duration(seconds: 2);

  /// What stands at the absolute [path]; [toSave] also asks whether a new
  /// file can go there.
  Future<PathFinding> look(
    String path, {
    required bool folder,
    bool toSave = false,
  }) async {
    try {
      final String real = await File(path).resolveSymbolicLinks();
      final FileSystemEntityType type = await FileSystemEntity.type(real);
      if (folder) {
        if (type != FileSystemEntityType.directory) {
          return PathFinding.notFolder;
        }
        await Directory(real).list().isEmpty;
        return toSave && !await _takesFiles(real)
            ? PathFinding.notWritable
            : PathFinding.usable;
      }
      if (type == FileSystemEntityType.directory) {
        return PathFinding.notFile;
      }
      // Opening a pipe would wait for somebody who writes to it.
      if (type != FileSystemEntityType.file) {
        return PathFinding.unreadable;
      }
      await (await File(real).open()).close();
      return PathFinding.usable;
    } on FileSystemException catch (error) {
      return finding(error);
    }
  }

  /// Whether a new file can be created in [folder]. The rights alone do not
  /// say it, on a read-only disk for one, so this tries it with an empty file.
  static Future<bool> _takesFiles(String folder) async {
    final File probe = File(
      '$folder/.humanitl-${Random.secure().nextInt(1 << 32)}',
    );
    try {
      await probe.create(exclusive: true);
      await probe.delete();
      return true;
    } on FileSystemException {
      return false;
    }
  }

  /// What the entries of [folder] are, folders first, by name.
  ///
  /// Throws the [FileSystemException] of the system when it cannot be read;
  /// [finding] names it.
  Future<List<PathEntry>> entries(String folder) async {
    final List<FileSystemEntity> found = await Directory(folder)
        .list(followLinks: false)
        .take(maxEntries)
        .toList();
    // A link into a disk that does not answer must not hold up the list. It
    // counts as a folder until somebody opens it.
    final Map<String, bool> links = <String, bool>{};
    await Future.wait(<Future<void>>[
      for (final FileSystemEntity entry in found)
        if (entry is Link)
          leadsToFolder(entry.path)
              .then((bool isFolder) => links[entry.path] = isFolder),
    ]).timeout(linksWithin, onTimeout: () => const <void>[]);
    return <PathEntry>[
      for (final FileSystemEntity entry in found)
        PathEntry(
          entry.path.substring(entry.path.lastIndexOf('/') + 1),
          isFolder:
              entry is Directory ||
              (entry is Link && (links[entry.path] ?? true)),
        ),
    ]..sort(_byKindAndName);
  }

  /// Whether the link at [path] leads to a folder.
  @protected
  Future<bool> leadsToFolder(String path) => FileSystemEntity.isDirectory(path);

  static int _byKindAndName(PathEntry a, PathEntry b) {
    if (a.isFolder != b.isFolder) {
      return a.isFolder ? -1 : 1;
    }
    final int plain = a.name.toLowerCase().compareTo(b.name.toLowerCase());
    return plain != 0 ? plain : a.name.compareTo(b.name);
  }

  /// The finding behind [error].
  static PathFinding finding(FileSystemException error) => switch (error) {
    PathAccessException() => PathFinding.denied,
    // ENOTDIR: a file stands where the path goes on.
    FileSystemException(osError: OSError(errorCode: 20)) =>
      PathFinding.notFolder,
    // ENOENT.
    FileSystemException(osError: OSError(errorCode: 2)) => PathFinding.missing,
    _ => PathFinding.unreadable,
  };
}

/// The reader of the dialog.
final Provider<PathReader> pathReaderProvider = Provider<PathReader>(
  (Ref ref) => PathReader.system(),
);

/// Writes [bytes] to a new file [wanted] in [folder]: `a.har`, then
/// `a-2.har` and so on.
///
/// A name somebody did not confirm in a dialog never takes a file that is
/// already there. The system creates each one only where there is none, so
/// that holds for a file that appears meanwhile too.
Future<File> writeNewFile(String folder, String wanted, List<int> bytes) async {
  final int dot = wanted.lastIndexOf('.');
  final String stem = dot <= 0 ? wanted : wanted.substring(0, dot);
  final String suffix = dot <= 0 ? '' : wanted.substring(dot);
  final String base = folder.endsWith(Platform.pathSeparator)
      ? folder
      : '$folder${Platform.pathSeparator}';
  for (int n = 1; n < 1000; n++) {
    final File file = File('$base${n == 1 ? wanted : '$stem-$n$suffix'}');
    try {
      await file.create(exclusive: true);
    } on PathExistsException {
      continue;
    }
    return file.writeAsBytes(bytes, flush: true);
  }
  throw const FileSystemException('no free name for the file in this folder');
}
