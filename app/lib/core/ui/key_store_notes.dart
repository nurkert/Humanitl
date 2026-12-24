/// What the background service said while it stored a key (GitHub #334):
/// that the system keyring did not take it, and where it lies instead.
library;

import 'package:flutter/widgets.dart';

import '../domain/domain.dart';
import 'agents/agent_inset.dart';
import 'ui.dart';

/// The findings of one answer under the field of the key, one card each.
/// Without a finding it takes no room.
class KeyStoreNotes extends StatelessWidget {
  /// Creates the cards of [notes].
  const KeyStoreNotes({required this.notes, required this.keyName, super.key});

  /// The findings the answer carried.
  final List<Diagnostic> notes;

  /// The key of a card, followed by the code of its finding.
  final String keyName;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        for (final Diagnostic note in notes) ...<Widget>[
          SizedBox(height: tokens.spacing.x2),
          AgentFinding(
            key: ValueKey<String>('$keyName-${note.code}'),
            diagnostic: note,
          ),
        ],
      ],
    );
  }
}
