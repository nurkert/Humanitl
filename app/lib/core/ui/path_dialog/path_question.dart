/// What a dialog for a path is asked, and what it can answer (#319).
library;

import 'package:flutter/foundation.dart';

/// What the person chooses.
enum PathKind {
  /// A folder the agent will work in; the last projects are suggested.
  project,

  /// Any other folder.
  folder,

  /// A file that is already there.
  file,

  /// Where a new file goes.
  save;

  /// Whether the answer of the application's own dialog is a folder.
  bool get asksForFolder => this != PathKind.file;
}

/// One question for a path.
@immutable
class PathQuestion {
  /// Asks for a [kind] of path.
  const PathQuestion(this.kind, {this.title}) : fileName = '';

  /// Asks where to save a file, with [fileName] as the offered name.
  const PathQuestion.save(this.fileName, {this.title}) : kind = PathKind.save;

  /// What is chosen.
  final PathKind kind;

  /// The heading, localised; null for the usual one of [kind].
  final String? title;

  /// The name the new file gets; empty unless [kind] is [PathKind.save].
  final String fileName;
}

/// Where a new file goes.
@immutable
class SavePlace {
  /// Creates the place.
  const SavePlace(this.path, {required this.confirmed});

  /// The absolute path of the file.
  final String path;

  /// Whether the dialog of the desktop named this very file and asked before
  /// replacing one; otherwise the file is new and takes a free name.
  final bool confirmed;
}

/// Why the desktop did not answer a question itself.
enum PathGap {
  /// It has no dialog for files and folders; a package adds one.
  noDialog,

  /// It has one, but nothing came back.
  noAnswer,
}

/// What the dialog of the desktop answered.
sealed class PathAnswer {
  const PathAnswer();
}

/// The person chose [path].
final class PathChosen extends PathAnswer {
  /// Creates the answer.
  const PathChosen(this.path);

  /// The absolute path.
  final String path;
}

/// The dialog of the desktop is gone without a word on who closed it: the
/// person at the button of its window, or an error.
final class PathEnded extends PathAnswer {
  /// Creates the answer.
  const PathEnded();
}

/// The person closed the dialog without a choice.
final class PathCancelled extends PathAnswer {
  /// Creates the answer.
  const PathCancelled();
}

/// There was no dialog to choose in.
final class PathUnavailable extends PathAnswer {
  /// Creates the answer.
  const PathUnavailable(this.gap);

  /// Why.
  final PathGap gap;
}
