/// The one way this application asks for a folder or a file (#319).
///
/// The dialog of the desktop comes first. Where there is none, or it does not
/// answer, the application shows its own ([PathDialogHost] draws it), so that
/// a path can always be chosen. A dialog of the desktop that may be open is
/// never replaced: after [PathDialogs.noteAfterTaken] a note offers the own
/// dialog beside it, and the person decides.
library;

import 'dart:async';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'path_question.dart';
import 'portal_dialog.dart';

export 'path_question.dart' show PathKind, PathQuestion, SavePlace;

/// The asker of the desktop portal. Replaced in tests.
final Provider<PortalDialog> portalDialogProvider = Provider<PortalDialog>(
  (Ref ref) => PortalDialog(),
);

/// What the application shows while a path is being chosen, or null.
@immutable
sealed class PathDialogState {
  const PathDialogState(this.question);

  /// What is being asked.
  final PathQuestion question;
}

/// The desktop has the question and has not answered for a while, or its
/// dialog is gone without an answer ([ended]).
final class PathWaiting extends PathDialogState {
  /// Creates the state.
  const PathWaiting(super.question, {this.ended = false});

  /// Whether that dialog is gone.
  final bool ended;
}

/// The application's own dialog is open.
final class PathAsking extends PathDialogState {
  /// Creates the state.
  const PathAsking(super.question, {this.gap});

  /// Why the desktop did not answer; null when the person asked for the own
  /// dialog.
  final PathGap? gap;
}

/// The channel to the folder dialog of the macOS Runner.
const MethodChannel folderChannel = MethodChannel('humanitl/folder');

/// Asks for paths, one at a time.
final NotifierProvider<PathDialogs, PathDialogState?> pathDialogsProvider =
    NotifierProvider<PathDialogs, PathDialogState?>(PathDialogs.new);

/// The notifier behind [pathDialogsProvider].
class PathDialogs extends Notifier<PathDialogState?> {
  /// After how long the note appears while the desktop has not taken the
  /// question: until then nothing else shows that the press arrived.
  static const Duration noteAfter = Duration(seconds: 1);

  /// After how long the note appears once the desktop has taken the question.
  /// Its dialog opens then, and the note is only for whoever sees none.
  static const Duration noteAfterTaken = Duration(seconds: 6);

  /// The usual heading of a kind of question, in the person's language. The
  /// host sets it, because only it has the language.
  String Function(PathKind kind) headingOf = (PathKind kind) => 'Humanitl';

  bool _busy = false;

  /// Whether a question is open; another one then asks nothing.
  bool get isAsking => _busy;

  DesktopRequest? _desktop;
  Completer<String?>? _own;
  Completer<void>? _decided;
  bool _wantsOwn = false;

  @override
  PathDialogState? build() => null;

  /// Asks [question]; null when the person cancelled, and while another
  /// question is still open. [chooseSave] asks where to save.
  Future<String?> choose(PathQuestion question) async =>
      (await _choose(question))?.path;

  /// Asks where the new file [fileName] goes. The dialog of the desktop asks
  /// before it replaces a file; the own one names a folder only.
  Future<SavePlace?> chooseSave(String fileName, {String? title}) async {
    final ({String path, bool here})? chosen = await _choose(
      PathQuestion.save(fileName, title: title),
    );
    return switch (chosen) {
      null => null,
      (:final String path, here: false) => SavePlace(path, confirmed: true),
      (:final String path, here: true) => SavePlace(
        path.endsWith('/') ? '$path$fileName' : '$path/$fileName',
        confirmed: false,
      ),
    };
  }

  /// The answer, and whether it comes from the own dialog.
  Future<({String path, bool here})?> _choose(PathQuestion question) async {
    if (_busy) {
      return null;
    }
    _busy = true;
    _wantsOwn = false;
    try {
      final PathAnswer answer = await _askDesktop(question);
      if (answer case PathChosen(:final String path)) {
        return (path: path, here: false);
      }
      if (answer is PathEnded && !_wantsOwn) {
        // Whoever closed that dialog closes this note with one key.
        final Completer<void> decided = _decided = Completer<void>();
        state = PathWaiting(question, ended: true);
        await decided.future;
      }
      final PathGap? gap = answer is PathUnavailable ? answer.gap : null;
      if (gap == null && !_wantsOwn) {
        return null;
      }
      final String? path = await _askHere(question, gap);
      return path == null ? null : (path: path, here: true);
    } finally {
      _busy = false;
      if (ref.mounted) {
        state = null;
      }
    }
  }

  Future<PathAnswer> _askDesktop(PathQuestion question) async {
    if (defaultTargetPlatform != TargetPlatform.linux) {
      try {
        final String? path = await _askPlatform(question);
        return path == null ? const PathCancelled() : PathChosen(path);
      } on Object {
        return const PathUnavailable(PathGap.noAnswer);
      }
    }
    final DesktopRequest request = ref
        .read(portalDialogProvider)
        .ask(question, title: question.title ?? headingOf(question.kind));
    _desktop = request;
    void wait() => state = PathWaiting(question);
    Timer note = Timer(noteAfter, wait);
    request.taken.then((_) {
      if (_desktop == request && ref.mounted) {
        note.cancel();
        note = Timer(noteAfterTaken, wait);
        state = null;
      }
    }).ignore();
    try {
      return await request.answer;
    } finally {
      note.cancel();
      _desktop = null;
    }
  }

  /// The dialogs of macOS. The Runner opens the one for folders (HUM-379):
  /// `file_picker` never allows new folders there, and a project often starts
  /// as one.
  static Future<String?> _askPlatform(PathQuestion question) async =>
      question.kind.asksForFolder
      ? await folderChannel.invokeMethod<String>(
          'chooseFolder',
          <String, Object?>{'title': question.title},
        )
      : (await FilePicker.pickFile(dialogTitle: question.title))?.path;

  Future<String?> _askHere(PathQuestion question, PathGap? gap) async {
    final Completer<String?> own = _own = Completer<String?>();
    state = PathAsking(question, gap: gap);
    return own.future;
  }

  /// Takes the question back from the desktop and opens the own dialog.
  void chooseHere() {
    _wantsOwn = true;
    _desktop?.withdraw();
    _decide();
  }

  void _decide() {
    if (_decided case final Completer<void> decided when !decided.isCompleted) {
      decided.complete();
    }
  }

  /// Gives the question up.
  void cancel() {
    _desktop?.withdraw();
    _decide();
    answer(null);
  }

  /// Answers the own dialog with the absolute [path], or with null.
  void answer(String? path) {
    final Completer<String?>? own = _own;
    if (own != null && !own.isCompleted) {
      own.complete(path);
    }
  }
}
