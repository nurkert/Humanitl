/// The application's own dialog for a path, where the desktop has none
/// (#319): a field that completes, a list to pick from, and one plain
/// sentence for whatever is wrong with the path.
library;

import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../l10n/l10n.dart';
import '../../body/body_span.dart';
import '../../domain/domain.dart';
import '../../ipc/client_providers.dart';
import '../../shortcuts/shortcut_catalog.dart';
import '../announce.dart';
import '../ui.dart';
import 'path_chooser.dart';
import 'path_question.dart';
import 'path_reader.dart';

/// Draws the path dialogs over [child]; the application has one, around
/// everything, so that every place that asks for a path gets the same dialog.
class PathDialogHost extends ConsumerWidget {
  /// Creates the host.
  const PathDialogHost({required this.child, super.key});

  /// The application.
  final Widget child;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final AppLocalizations l10n = context.l10n;
    final PathDialogs dialogs = ref.read(pathDialogsProvider.notifier)
      ..headingOf = (PathKind kind) => pathHeading(l10n, kind);
    final PathDialogState? state = ref.watch(pathDialogsProvider);
    return Stack(
      fit: StackFit.passthrough,
      children: <Widget>[
        child,
        switch (state) {
          null => const SizedBox.shrink(),
          PathWaiting(:final bool ended) => _over(
            _WaitingNote(
              ended: ended,
              onCancel: dialogs.cancel,
              onChooseHere: dialogs.chooseHere,
            ),
          ),
          PathAsking(:final PathQuestion question, :final PathGap? gap) =>
            _over(
              PathDialog(
                question: question,
                gap: gap,
                onAnswer: dialogs.answer,
              ),
            ),
        },
      ],
    );
  }

  /// [layer] over the whole application, which assistive technology reaches
  /// as little as the pointer does while it stands.
  static Widget _over(Widget layer) =>
      Positioned.fill(child: BlockSemantics(child: layer));
}

/// The usual heading of [kind].
String pathHeading(AppLocalizations l10n, PathKind kind) => switch (kind) {
  PathKind.project => l10n.pathDialogTitleProject,
  PathKind.folder => l10n.pathDialogTitleFolder,
  PathKind.file => l10n.pathDialogTitleFile,
  PathKind.save => l10n.pathDialogTitleSave,
};

/// Shown while the desktop's dialog may be open, or after it closed without
/// an answer ([ended]): an open one is never replaced, but a person who sees
/// none gets a way on.
class _WaitingNote extends StatelessWidget {
  const _WaitingNote({
    required this.ended,
    required this.onCancel,
    required this.onChooseHere,
  });

  final bool ended;
  final VoidCallback onCancel;
  final VoidCallback onChooseHere;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = context.l10n;
    return HModal(
      key: const Key('path-dialog-waiting'),
      title: Text(
        ended ? l10n.pathDialogEndedTitle : l10n.pathDialogWaitingTitle,
      ),
      onDismiss: onCancel,
      scrimSemanticsLabel: l10n.pathDialogCancel,
      keepClear: false,
      actions: <Widget>[
        HButton(
          key: const Key('path-dialog-waiting-cancel'),
          onPressed: onCancel,
          child: Text(l10n.pathDialogCancel),
        ),
        HButton(
          key: const Key('path-dialog-choose-here'),
          onPressed: onChooseHere,
          child: Text(l10n.pathDialogChooseHere),
        ),
      ],
      child: Text(
        ended ? l10n.pathDialogEndedBody : l10n.pathDialogWaitingBody,
      ),
    );
  }
}

/// One line of the list.
class _Choice {
  _Choice({
    required String label,
    required this.typed,
    this.note = '',
    this.isFolder = true,
  }) : label = sanitizeBodyText(label)
           .replaceAll(RegExp(r'[\t\n\r]'), bodyReplacementChar);

  /// What the line shows. Anybody may name a file, so a character that turns
  /// the direction or shows nothing stands masked; [typed] keeps the name.
  final String label;

  /// What a screen reader says for the line.
  String get spoken => note.isEmpty ? label : '$label, $note';

  /// What the field holds once the line is taken.
  final String typed;

  /// Why the line is suggested; empty for a completion.
  final String note;

  /// Whether it is a folder.
  final bool isFolder;
}

/// The dialog.
class PathDialog extends ConsumerStatefulWidget {
  /// Creates the dialog for [question].
  const PathDialog({
    required this.question,
    required this.onAnswer,
    this.gap,
    super.key,
  });

  /// What is being asked.
  final PathQuestion question;

  /// Why the desktop did not answer, or null when that needs no word.
  final PathGap? gap;

  /// Called with the chosen absolute path, or with null for none.
  final ValueChanged<String?> onAnswer;

  /// How many of the last projects are suggested.
  static const int maxProjects = 5;

  @override
  ConsumerState<PathDialog> createState() => _PathDialogState();
}

class _PathDialogState extends ConsumerState<PathDialog> {
  final TextEditingController _text = TextEditingController();
  final FocusNode _focus = FocusNode(debugLabel: 'path-dialog');
  final ScrollController _scroll = ScrollController();
  final ScrollController _body = ScrollController();

  late final PathReader _reader = ref.read(pathReaderProvider);

  /// The last projects, newest first.
  List<String> _projects = const <String>[];

  /// The folder [_entries] were read from.
  String? _folder;
  List<PathEntry> _entries = const <PathEntry>[];

  /// What is wrong with the path in the field, or null.
  PathFinding? _finding;

  /// Whether the disk has the question for longer than [_slowAfter].
  bool _slow = false;
  Timer? _slowTimer;

  /// The marked line, or -1.
  int _marked = -1;

  /// Counts the questions to the disk; only the newest answer is shown.
  int _asked = 0;

  bool get _wantsFolder => widget.question.kind.asksForFolder;

  @override
  void initState() {
    super.initState();
    if (widget.question.kind == PathKind.project) {
      unawaited(_readProjects());
    }
  }

  @override
  void dispose() {
    _slowTimer?.cancel();
    _text.dispose();
    _focus.dispose();
    _scroll.dispose();
    _body.dispose();
    super.dispose();
  }

  Future<void> _readProjects() async {
    List<ProjectEntry> all;
    try {
      all = await ref.read(daemonClientProvider).listProjects();
    } on Object {
      // Without the background service there are no projects to suggest; the
      // field works all the same.
      return;
    }
    if (mounted) {
      setState(() {
        _projects = <String>[
          for (final ProjectEntry entry in all)
            if (!entry.missing && !entry.replaced) entry.path,
        ].take(PathDialog.maxProjects).toList();
      });
    }
  }

  /// The answer of [read] to the newest question; says that it reads when that
  /// takes a while.
  Future<T> _reading<T>(Future<T> Function() read) async {
    final int asked = _asked;
    _slowTimer?.cancel();
    _slowTimer = Timer(_slowAfter, () {
      setState(() => _slow = true);
      announcePolitely(context, context.l10n.pathDialogReading);
    });
    try {
      return await read();
    } finally {
      if (mounted && asked == _asked) {
        _slowTimer?.cancel();
        setState(() => _slow = false);
      }
    }
  }

  /// Shows [finding] and says it.
  void _find(PathFinding finding) {
    setState(() => _finding = finding);
    announcePolitely(context, _sentence(context.l10n, finding));
  }

  /// The part of the field up to and with its last slash, and the rest.
  (String, String) get _parts {
    final String text = _text.text;
    if (text == '~') {
      return ('~/', '');
    }
    final int slash = text.lastIndexOf('/');
    return (text.substring(0, slash + 1), text.substring(slash + 1));
  }

  List<_Choice> _choices(AppLocalizations l10n) =>
      _text.text.isEmpty ? _suggestions(l10n) : _completions();

  List<_Choice> _suggestions(AppLocalizations l10n) {
    final Set<String> seen = <String>{};
    return <_Choice>[
      for (final (String path, String note) in <(String, String)>[
        if (_reader.start != _reader.home && _reader.start != '/')
          (_reader.start, l10n.pathDialogFromStart),
        for (final String path in _projects) (path, l10n.pathDialogFromProject),
        (_reader.home, l10n.pathDialogFromHome),
      ])
        if (seen.add(path))
          _Choice(
            label: _reader.display(path),
            typed: '${_reader.display(path)}/',
            note: note,
          ),
    ];
  }

  List<_Choice> _completions() {
    final (String folder, String started) = _parts;
    if (_folder != _reader.absolute(folder)) {
      return const <_Choice>[];
    }
    final String prefix = started.toLowerCase();
    return <_Choice>[
      for (final PathEntry entry in _entries)
        if ((entry.isFolder || !_wantsFolder) &&
            (!entry.isHidden || prefix.startsWith('.')) &&
            entry.name.toLowerCase().startsWith(prefix))
          _Choice(
            label: entry.isFolder ? '${entry.name}/' : entry.name,
            typed: '$folder${entry.name}${entry.isFolder ? '/' : ''}',
            isFolder: entry.isFolder,
          ),
    ];
  }

  /// Follows what the field holds now: reads its folder when that is another
  /// one, and says what is wrong once nothing can complete it any more.
  Future<void> _follow() async {
    setState(() {
      _marked = -1;
      _finding = null;
      _slow = false;
    });
    _slowTimer?.cancel();
    if (_scroll.hasClients) {
      _scroll.jumpTo(0);
    }
    final int asked = ++_asked;
    if (_text.text.isEmpty) {
      return;
    }
    final String folder = _reader.absolute(_parts.$1);
    List<PathEntry> entries = _entries;
    PathFinding? finding;
    if (folder != _folder) {
      try {
        entries = await _reading(() => _reader.entries(folder));
      } on FileSystemException catch (error) {
        entries = const <PathEntry>[];
        finding = PathReader.finding(error);
      }
      if (!mounted || asked != _asked) {
        return;
      }
      setState(() {
        _folder = folder;
        _entries = entries;
      });
      if (finding != null) {
        _find(finding);
      }
    }
    if (finding == null && _parts.$2.isNotEmpty && _completions().isEmpty) {
      final String path = _reader.absolute(_text.text);
      final PathFinding there = await _reading(
        () => _reader.look(path, folder: _wantsFolder),
      );
      if (mounted && asked == _asked && there != PathFinding.usable) {
        _find(there);
      }
    }
  }

  void _put(String typed) {
    _text.value = TextEditingValue(
      text: typed,
      selection: TextSelection.collapsed(offset: typed.length),
    );
    _focus.requestFocus();
    unawaited(_follow());
  }

  void _mark(int delta, double extent) {
    final List<_Choice> choices = _choices(context.l10n);
    final int count = choices.length;
    if (count == 0) {
      return;
    }
    final int next = _marked < 0
        ? (delta > 0 ? 0 : count - 1)
        : (_marked + delta) % count;
    setState(() => _marked = next);
    // The field keeps the focus, so nothing else says which line it is.
    announcePolitely(context, choices[next].spoken);
    if (_scroll.hasClients) {
      final ScrollPosition position = _scroll.position;
      final double top = next * extent;
      final double bottom = top + extent - position.viewportDimension;
      _scroll.jumpTo(
        position.pixels
            .clamp(math.min<double>(bottom, top), top)
            .clamp(0.0, position.maxScrollExtent),
      );
    }
  }

  /// Completes as far as the entries agree; false when there is nothing to
  /// complete, and the key then moves the focus as everywhere else.
  bool _complete() {
    final List<_Choice> choices = _choices(context.l10n);
    if (_marked >= 0 && _marked < choices.length) {
      _put(choices[_marked].typed);
      return true;
    }
    if (_text.text.isEmpty || choices.isEmpty) {
      return false;
    }
    String common = choices.first.typed;
    for (final _Choice choice in choices.skip(1)) {
      int same = 0;
      while (same < common.length &&
          same < choice.typed.length &&
          common[same].toLowerCase() == choice.typed[same].toLowerCase()) {
        same++;
      }
      common = common.substring(0, same);
    }
    if (common.length <= _text.text.length) {
      return false;
    }
    _put(common);
    return true;
  }

  /// `Enter`: takes the marked line, or answers with the path in the field.
  void _enter() {
    final List<_Choice> choices = _choices(context.l10n);
    if (_marked >= 0 && _marked < choices.length) {
      _put(choices[_marked].typed);
    } else {
      unawaited(_use());
    }
  }

  Future<void> _use() async {
    if (_text.text.trim().isEmpty) {
      return;
    }
    final int asked = ++_asked;
    final String path = _reader.absolute(_text.text);
    final PathFinding there = await _reading(
      () => _reader.look(
        path,
        folder: _wantsFolder,
        toSave: widget.question.kind == PathKind.save,
      ),
    );
    if (!mounted || asked != _asked) {
      return;
    }
    if (there == PathFinding.usable) {
      widget.onAnswer(path);
      return;
    }
    _find(there);
  }

  String _sentence(AppLocalizations l10n, PathFinding finding) =>
      switch (finding) {
        PathFinding.usable => '',
        PathFinding.missing when _wantsFolder => l10n.pathDialogNoFolder,
        PathFinding.missing => l10n.pathDialogNoFile,
        PathFinding.notFolder => l10n.pathDialogNotFolder,
        PathFinding.notFile => l10n.pathDialogNotFile,
        PathFinding.denied => l10n.pathDialogDenied,
        PathFinding.notWritable => l10n.pathDialogNotWritable,
        PathFinding.unreadable => l10n.pathDialogUnreadable,
      };

  KeyEventResult _onKey(KeyEvent event, double extent) {
    if (event is KeyUpEvent || HardwareKeyboard.instance.isControlPressed) {
      return KeyEventResult.ignored;
    }
    switch (event) {
      case _ when AppShortcut.pathNext.matches(event):
        _mark(1, extent);
      case _ when AppShortcut.pathPrevious.matches(event):
        _mark(-1, extent);
      case KeyDownEvent() when AppShortcut.pathUse.matches(event):
        _enter();
      case _
          when AppShortcut.pathComplete.matches(event) &&
              !HardwareKeyboard.instance.isShiftPressed &&
              _complete():
        break;
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final TextScaler scaler = MediaQuery.textScalerOf(context);
    final PathQuestion question = widget.question;
    final List<_Choice> choices = _choices(l10n);
    final PathFinding? finding = _finding;
    final double extent = math.max(HSize.hitMin, scaler.scale(_rowText));
    // The list takes what the rest of the card leaves, so that the card keeps
    // its height while typing and scrolls only where text is very large.
    final double list =
        (MediaQuery.sizeOf(context).height - scaler.scale(_aroundList)).clamp(
          extent * 2,
          extent * _rows,
        );
    return HModal(
      key: const Key('path-dialog'),
      title: Text(question.title ?? pathHeading(l10n, question.kind)),
      onDismiss: () => widget.onAnswer(null),
      scrimSemanticsLabel: l10n.pathDialogCancel,
      width: 560,
      keepClear: false,
      // With large text the card scrolls inside the window instead of leaving
      // it.
      bodyScrollController: _body,
      actions: <Widget>[
        HButton(
          key: const Key('path-dialog-cancel'),
          onPressed: () => widget.onAnswer(null),
          child: Text(l10n.pathDialogCancel),
        ),
        ValueListenableBuilder<TextEditingValue>(
          valueListenable: _text,
          builder: (BuildContext _, TextEditingValue value, Widget? _) =>
              HButton(
                key: const Key('path-dialog-use'),
                variant: HButtonVariant.primary,
                onPressed: value.text.trim().isEmpty
                    ? null
                    : () => unawaited(_use()),
                child: Text(switch (question.kind) {
                  PathKind.file => l10n.pathDialogUseFile,
                  PathKind.save => l10n.pathDialogSaveHere,
                  _ => l10n.pathDialogUseFolder,
                }),
              ),
        ),
      ],
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          if (question.kind == PathKind.save) ...<Widget>[
            Text(l10n.pathDialogSaveName(question.fileName)),
            SizedBox(height: tokens.spacing.x2),
          ],
          if (widget.gap case final PathGap gap) ...<Widget>[
            Text(switch (gap) {
              PathGap.noDialog => l10n.pathDialogGapNoDialog,
              PathGap.noAnswer => l10n.pathDialogGapNoAnswer,
            }, key: const Key('path-dialog-gap')),
            SizedBox(height: tokens.spacing.x2),
          ],
          SizedBox(height: tokens.spacing.x1),
          Focus(
            canRequestFocus: false,
            skipTraversal: true,
            onKeyEvent: (FocusNode _, KeyEvent event) => _onKey(event, extent),
            child: HTextField(
              key: const Key('path-dialog-field'),
              controller: _text,
              focusNode: _focus,
              autofocus: true,
              semanticsLabel: l10n.pathDialogField,
              hint: _wantsFolder ? '~/projects/my-project' : '~/',
              onChanged: (String _) => unawaited(_follow()),
            ),
          ),
          SizedBox(height: tokens.spacing.x2),
          // One line for the keys or for what is wrong, so nothing jumps.
          Text(
            finding != null
                ? _sentence(l10n, finding)
                : _slow
                ? l10n.pathDialogReading
                : l10n.pathDialogKeys,
            key: const Key('path-dialog-line'),
            style: tokens.typography.ui12.tinted(
              finding == null ? tokens.colors.fg1 : tokens.stateText.error,
            ),
          ),
          SizedBox(height: tokens.spacing.x2),
          SizedBox(
            height: list,
            child: ListView.builder(
              controller: _scroll,
              itemExtent: extent,
              itemCount: choices.length,
              itemBuilder: (BuildContext _, int index) => _ChoiceRow(
                key: ValueKey<String>('path-choice-${choices[index].typed}'),
                choice: choices[index],
                marked: index == _marked,
                onTap: () => _put(choices[index].typed),
              ),
            ),
          ),
        ],
      ),
    );
  }

  /// How long the disk has before the line says that it reads.
  static const Duration _slowAfter = Duration(seconds: 1);

  /// The height of a line for its text, at normal text size.
  static const double _rowText = 22;

  /// How many lines the list shows where the window has room.
  static const int _rows = 8;

  /// Everything of the card but the list, with the sentence of the gap on two
  /// lines, and the space around the card, at normal text size.
  static const double _aroundList = 330;
}

class _ChoiceRow extends StatelessWidget {
  const _ChoiceRow({
    required this.choice,
    required this.marked,
    required this.onTap,
    super.key,
  });

  final _Choice choice;
  final bool marked;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final Color color = marked ? tokens.colors.fg0 : tokens.colors.fg1;
    return Semantics(
      button: true,
      selected: marked,
      label: choice.spoken,
      excludeSemantics: true,
      onTap: onTap,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: onTap,
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: marked ? tokens.colors.bg3 : const Color(0x00000000),
              borderRadius: BorderRadius.circular(tokens.radii.control),
            ),
            child: Padding(
              padding: EdgeInsets.symmetric(horizontal: tokens.spacing.x2),
              child: Row(
                children: <Widget>[
                  if (choice.isFolder)
                    HGlyphIcon(HGlyph.folder, size: 14, color: color)
                  else
                    const SizedBox(width: 14),
                  SizedBox(width: tokens.spacing.x2),
                  Expanded(
                    child: HMiddleEllipsis(
                      choice.label,
                      style: tokens.typography.mono12.tinted(color),
                    ),
                  ),
                  if (choice.note.isNotEmpty) ...<Widget>[
                    SizedBox(width: tokens.spacing.x3),
                    Text(
                      choice.note,
                      style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
