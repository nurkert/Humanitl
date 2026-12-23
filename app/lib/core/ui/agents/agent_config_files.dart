/// Files of an agent's configuration with their keys (HUM-521 point 5): the
/// changes of a configuration run, or the files of `config/` read only.
///
/// The keys that run commands come from the daemon (`command_keys`) and stand
/// first and highlighted; the app marks nothing by a list of its own. A file
/// the daemon could not search says so.
library;

import 'package:flutter/widgets.dart';

import '../../domain/domain.dart';
import '../ui.dart';
import '../../../l10n/l10n.dart';

/// The list of [files]; [showChange] adds the badge Added, Changed or
/// Removed, which a read-only view of `config/` leaves out.
class AgentConfigFiles extends StatelessWidget {
  /// Creates the list.
  const AgentConfigFiles({
    required this.agent,
    required this.files,
    this.showChange = true,
    this.omitted = AgentConfigOmitted.none,
    this.earlierDaemon = false,
    super.key,
  });

  /// The agent's id, for the keys of the rows.
  final String agent;

  /// The files.
  final List<AgentConfigChange> files;

  /// Whether each file shows how it changed.
  final bool showChange;

  /// The files the daemon left out, because the list is too long.
  final AgentConfigOmitted omitted;

  /// Whether a daemon of an earlier version sent the list; it does not say
  /// which files nobody searched.
  final bool earlierDaemon;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final bool commands = files.any(
      (AgentConfigChange file) => file.commandKeys.isNotEmpty,
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        for (int i = 0; i < files.length; i++) ...<Widget>[
          if (i > 0) SizedBox(height: tokens.spacing.x2),
          _FileRow(
            key: ValueKey<String>(
              'agent-config-file-$agent-$i-${files[i].path}',
            ),
            agent: agent,
            file: files[i],
            showChange: showChange,
            earlierDaemon: earlierDaemon,
          ),
        ],
        if (earlierDaemon) ...<Widget>[
          SizedBox(height: tokens.spacing.x2),
          _Warning(
            l10n.agentConfigEarlierList,
            textKey: ValueKey<String>('agent-config-earlier-$agent'),
          ),
        ],
        if (omitted.files > 0) ...<Widget>[
          SizedBox(height: tokens.spacing.x2),
          _Warning(
            l10n.agentConfigFilesOmitted(omitted.files),
            textKey: ValueKey<String>('agent-config-files-omitted-$agent'),
          ),
        ],
        if (omitted.commandFiles > 0) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          _Warning(
            l10n.agentConfigCommandFilesOmitted(
              omitted.commandFiles,
              omitted.commandKeys,
            ),
          ),
        ],
        if (omitted.unchecked > 0) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          _Warning(l10n.agentConfigUncheckedOmitted(omitted.unchecked)),
        ],
        if (commands) ...<Widget>[
          SizedBox(height: tokens.spacing.x2),
          _Warning(l10n.settingsAgentsCommandKeys),
        ],
      ],
    );
  }
}

/// One line with a warning sign.
class _Warning extends StatelessWidget {
  const _Warning(this.text, {this.textKey, super.key});

  final String text;
  final Key? textKey;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Row(
      children: <Widget>[
        HGlyphIcon(
          HGlyph.triangleAlert,
          size: 12,
          color: tokens.colors.warningText,
        ),
        SizedBox(width: tokens.spacing.x1),
        Flexible(
          child: Text(
            text,
            key: textKey,
            style: tokens.typography.ui12.tinted(tokens.colors.fg1),
          ),
        ),
      ],
    );
  }
}

class _FileRow extends StatelessWidget {
  const _FileRow({
    required this.agent,
    required this.file,
    required this.showChange,
    required this.earlierDaemon,
    super.key,
  });

  final String agent;
  final AgentConfigChange file;
  final bool showChange;
  final bool earlierDaemon;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final String change = switch (file.change) {
      'removed' => l10n.settingsAgentsChangeRemoved,
      'changed' => l10n.settingsAgentsChangeChanged,
      _ => l10n.settingsAgentsChangeAdded,
    };
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Row(
          children: <Widget>[
            if (showChange) ...<Widget>[
              HBadge(text: change, minLabelWidth: 56),
              SizedBox(width: tokens.spacing.x2),
            ],
            Flexible(
              child: HMiddleEllipsis(
                file.path,
                style: tokens.typography.mono12.tinted(tokens.colors.fg0),
              ),
            ),
          ],
        ),
        if (file.unchecked.isNotEmpty) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          _Warning(
            key: ValueKey<String>('agent-config-unchecked-$agent-${file.path}'),
            switch (file.unchecked) {
              'unknown_format' => l10n.agentConfigUncheckedFormat,
              'not_parsed' => l10n.agentConfigUncheckedParse,
              'not_read' => l10n.agentConfigUncheckedRead,
              _ => l10n.agentConfigUnchecked,
            },
          ),
        ],
        if (file.commandKeysOmitted > 0) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          _Warning(l10n.agentConfigCommandKeysOmitted(file.commandKeysOmitted)),
        ],
        if (showChange &&
            !earlierDaemon &&
            file.change == 'changed' &&
            file.unchecked.isEmpty &&
            file.keys.isEmpty &&
            file.keysOmitted == 0 &&
            file.commandKeysOmitted == 0) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          Text(
            l10n.agentConfigNoKey,
            style: tokens.typography.ui12.tinted(tokens.colors.fg2),
          ),
        ],
        if (file.keys.isNotEmpty || file.keysOmitted > 0) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          Wrap(
            spacing: tokens.spacing.x1,
            runSpacing: tokens.spacing.x1,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: <Widget>[
              // Two keys can read the same; the place in the list tells
              // their widgets apart.
              for (final (int i, String key) in file.keys.indexed)
                if (file.commandKeys.contains(key))
                  HBadge(
                    key: ValueKey<String>('agent-command-key-$agent-$i-$key'),
                    text: key,
                    mono: true,
                    color: tokens.colors.warning,
                  )
                else
                  HBadge(
                    key: ValueKey<String>('agent-key-$agent-$i-$key'),
                    text: key,
                    mono: true,
                  ),
              if (file.keysOmitted > 0)
                Text(
                  l10n.settingsAgentsKeysOmitted(file.keysOmitted),
                  style: tokens.typography.ui12.tinted(tokens.colors.fg2),
                ),
            ],
          ),
        ],
      ],
    );
  }
}
