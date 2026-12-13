/// What binds an install in isolation to its vendor (GitHub #202), as the
/// section Agents and the guided setup name it: "Signature checked",
/// "Checksums checked", "Release digest checked" or "Vendor's install
/// script", the last with the sentence that it is trusted over TLS like the
/// vendor's own instructions and runs only in a maintenance run.
///
/// The daemon decides the anchor (`AgentDepot.install_anchor`); the app only
/// words it. A daemon before contract 1.67 sends none, and then nothing new
/// is shown: the callers keep the signature badge of before.
library;

import 'package:flutter/widgets.dart';

import '../../domain/domain.dart';
import '../ui.dart';
import '../../../l10n/l10n.dart';

/// The short words of [anchor]; null for [AgentInstallAnchor.unknown].
String? installAnchorWords(AppLocalizations l10n, AgentInstallAnchor anchor) =>
    switch (anchor) {
      AgentInstallAnchor.unknown => null,
      AgentInstallAnchor.signature => l10n.installAnchorSignature,
      AgentInstallAnchor.checksums => l10n.installAnchorChecksums,
      AgentInstallAnchor.releaseDigest => l10n.installAnchorReleaseDigest,
      AgentInstallAnchor.vendorScript => l10n.installAnchorVendorScript,
    };

/// A badge with the anchor of an install, beside its version: calm for a
/// download the background service checked, a warning tone for the
/// vendor's install script, which it does not check.
class InstallAnchorBadge extends StatelessWidget {
  /// Creates the badge; [anchor] must be known.
  const InstallAnchorBadge({required this.anchor, super.key});

  /// The anchor.
  final AgentInstallAnchor anchor;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return HBadge(
      text: installAnchorWords(context.l10n, anchor) ?? '',
      color: anchor.checked ? tokens.state.allowed : tokens.colors.warning,
    );
  }
}

/// The anchor as text with, for the vendor's install script, the sentence
/// what that trusts; for a row of facts.
class InstallAnchorText extends StatelessWidget {
  /// Creates the text; [anchor] must be known.
  const InstallAnchorText({required this.anchor, super.key});

  /// The anchor.
  final AgentInstallAnchor anchor;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    return Column(
      key: ValueKey<String>('install-anchor-${anchor.name}'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Text(
          installAnchorWords(l10n, anchor) ?? '',
          style: tokens.typography.ui13.tinted(
            anchor.checked ? tokens.colors.fg0 : tokens.colors.warning,
          ),
        ),
        if (anchor == AgentInstallAnchor.vendorScript) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          Text(
            l10n.installAnchorVendorScriptHint,
            style: tokens.typography.ui12.tinted(tokens.colors.fg2),
          ),
        ],
      ],
    );
  }
}
