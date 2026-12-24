/// The line shown while something is being stored in the system keyring
/// (GitHub #334): a locked keyring may ask for its password in a window of
/// its own, and the daemon waits up to two minutes for an answer there.
library;

import 'package:flutter/widgets.dart';

import '../../l10n/l10n.dart';
import 'ui.dart';

/// Says that a password window of the keyring may be waiting for an answer.
class KeyringWindowHint extends StatelessWidget {
  /// Creates the line.
  const KeyringWindowHint({super.key = const Key('keyring-window-hint')});

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Text(
      context.l10n.keyringWindowHint,
      style: tokens.typography.ui12.tinted(tokens.colors.fg1),
    );
  }
}
