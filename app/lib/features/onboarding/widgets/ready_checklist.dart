/// What was set in the first-run flow, as a checklist (GitHub #274): the
/// isolation level and every agent of this run, ready, put off or skipped,
/// with the command that catches up on what was left.
///
/// A row shows only what it is handed; which command stands where decides
/// `ReadyScreen`.
library;

import 'package:flutter/widgets.dart';

import '../../../core/ui/stage/stage_steps.dart';
import '../../../core/ui/ui.dart';

/// One line of the checklist.
@immutable
final class ReadyItem {
  /// Creates the line.
  const ReadyItem({
    required this.id,
    required this.mark,
    required this.name,
    required this.state,
    this.note,
    this.noteKey,
  });

  /// The end of its keys.
  final String id;

  /// The mark in front, [HSizeTokens.tick] wide.
  final Widget mark;

  /// What the line is about.
  final String name;

  /// How it stands, in a word or two.
  final String state;

  /// One sentence below: how to catch up.
  final String? note;

  /// The key of [note].
  final Key? noteKey;
}

/// The checklist as one bordered list.
class ReadyChecklist extends StatelessWidget {
  /// Creates the list of [items].
  const ReadyChecklist({required this.items, super.key});

  /// The lines, from top to bottom.
  final List<ReadyItem> items;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: tokens.colors.bg1,
        borderRadius: BorderRadius.circular(tokens.radii.card),
        border: Border.all(color: tokens.colors.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          for (final ReadyItem item in items) ...<Widget>[
            if (item != items.first) const HHairline(),
            _Line(
              key: ValueKey<String>('onboarding-ready-${item.id}'),
              item: item,
            ),
          ],
        ],
      ),
    );
  }
}

class _Line extends StatelessWidget {
  const _Line({required this.item, super.key});

  final ReadyItem item;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final String? note = item.note;
    return MergeSemantics(
      child: Padding(
        padding: EdgeInsets.symmetric(
          horizontal: tokens.spacing.x4,
          vertical: tokens.spacing.x3,
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            MarkOnLine(child: item.mark),
            SizedBox(width: tokens.spacing.x3),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  Wrap(
                    alignment: WrapAlignment.spaceBetween,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: tokens.spacing.x3,
                    children: <Widget>[
                      Text(
                        item.name,
                        style: tokens.typography.ui13.medium.tinted(
                          tokens.colors.fg0,
                        ),
                      ),
                      Text(
                        item.state,
                        key: ValueKey<String>(
                          'onboarding-ready-${item.id}-state',
                        ),
                        style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                      ),
                    ],
                  ),
                  if (note != null)
                    Padding(
                      padding: EdgeInsets.only(top: tokens.spacing.x1),
                      child: Text(
                        note,
                        key: item.noteKey,
                        style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
