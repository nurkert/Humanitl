/// The own access key of an agent (GitHub #199): where the key of a session
/// of this agent comes from, never the key; the field for an own one; and
/// removing it again.
///
/// The key goes through `LlmKey` with `agent` and never into a setting the
/// app writes. Only an agent whose capabilities say `ownKey` shows the
/// field: one that speaks to its own provider. A daemon before contract
/// 1.66 declares no such agent, so the field never reaches a daemon that
/// would store the key as the shared one.
///
/// Without a key of its own the agent takes the shared key or signs in on
/// its own; both are normal states and read as such, never as a warning.
/// `Enter` in the field does not save: a key is pasted, and saving stays a
/// deliberate press of the button.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../domain/domain.dart';
import '../../ipc/agents_provider.dart';
import '../../ipc/client_providers.dart';
import '../../ipc/daemon_client.dart';
import '../ui.dart';
import 'agent_inset.dart';
import '../../../l10n/l10n.dart';
import '../key_store_notes.dart';
import '../keyring_window_hint.dart';
import '../secret_field.dart';

/// The own key of [entry].
class AgentKeyField extends ConsumerStatefulWidget {
  /// Creates the field for [entry].
  const AgentKeyField({required this.entry, super.key});

  /// The agent as `Agents` reports it.
  final AgentDepot entry;

  @override
  ConsumerState<AgentKeyField> createState() => _AgentKeyFieldState();
}

class _AgentKeyFieldState extends ConsumerState<AgentKeyField> {
  final TextEditingController _key = TextEditingController();
  bool _busy = false;

  Diagnostic? _refusal;

  /// What the last answer said about the key, such as that it lies in a
  /// file because the system keyring did not take it (GitHub #334).
  List<Diagnostic> _notes = const <Diagnostic>[];

  @override
  void initState() {
    super.initState();
    _key.addListener(_changed);
  }

  @override
  void dispose() {
    _key
      ..removeListener(_changed)
      ..dispose();
    super.dispose();
  }

  void _changed() => setState(() {});

  Future<void> _send({required bool remove}) async {
    final String agent = widget.entry.agent;
    final String typed = _key.text;
    // Das Feld wird vor dem Senden geleert: Der Schlüssel steht danach
    // nirgends mehr auf dem Bildschirm, auch wenn der Dienst ablehnt.
    _key.clear();
    setState(() {
      _busy = true;
      _refusal = null;
      _notes = const <Diagnostic>[];
    });
    try {
      final DaemonClient client = ref.read(daemonClientProvider);
      final LlmKeyStatus answer = remove
          ? await client.clearAgentKey(agent)
          : await client.setAgentKey(agent, typed);
      if (mounted) {
        setState(() => _notes = answer.diagnostics);
      }
      await ref.read(agentsProvider.notifier).refresh();
    } on DaemonException catch (error) {
      if (mounted) {
        setState(() => _refusal = error.diagnostic);
      }
    } finally {
      if (mounted) {
        setState(() => _busy = false);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final AgentDepot entry = widget.entry;
    final String name = entry.displayName;
    final bool own = entry.keyOrigin == AgentKeyOrigin.own;
    final String state = switch (entry.keyOrigin) {
      AgentKeyOrigin.own => l10n.agentKeyOwn(name, entry.keyRef),
      AgentKeyOrigin.shared => l10n.agentKeyShared(name),
      AgentKeyOrigin.none => l10n.agentKeyNone(name),
    };
    final Diagnostic? refusal = _refusal;
    return Column(
      key: ValueKey<String>('agent-key-${entry.agent}'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Text(
          l10n.agentKeyTitle(name),
          style: tokens.typography.ui13.tinted(tokens.colors.fg0),
        ),
        SizedBox(height: tokens.spacing.x1),
        Row(
          children: <Widget>[
            HGlyphIcon(
              HGlyph.lock,
              size: 12,
              color: own ? tokens.stateText.allowed : tokens.colors.fg2,
            ),
            SizedBox(width: tokens.spacing.x1),
            Expanded(
              child: Text(
                state,
                key: ValueKey<String>('agent-key-state-${entry.agent}'),
                style: tokens.typography.ui12.tinted(
                  own ? tokens.colors.fg0 : tokens.colors.fg1,
                ),
              ),
            ),
            if (own)
              HButton(
                key: ValueKey<String>('agent-key-remove-${entry.agent}'),
                variant: HButtonVariant.ghost,
                onPressed: _busy ? null : () => unawaited(_send(remove: true)),
                child: Text(l10n.settingsKeyRemove),
              ),
          ],
        ),
        SizedBox(height: tokens.spacing.x2),
        Row(
          children: <Widget>[
            Expanded(
              child: SecretField(
                controller: _key,
                inputKey: ValueKey<String>('agent-key-input-${entry.agent}'),
                semanticsLabel: l10n.agentKeyTitle(name),
                hint: own ? l10n.agentKeyReplaceHint : l10n.agentKeyHint,
                enabled: !_busy,
              ),
            ),
            SizedBox(width: tokens.spacing.x2),
            HButton(
              key: ValueKey<String>('agent-key-save-${entry.agent}'),
              variant: HButtonVariant.secondary,
              onPressed: _busy || _key.text.trim().isEmpty
                  ? null
                  : () => unawaited(_send(remove: false)),
              child: Text(l10n.agentKeySave),
            ),
          ],
        ),
        // Storing and removing alike: the keyring may ask in a window (GitHub
        // #334).
        if (_busy) ...<Widget>[
          SizedBox(height: tokens.spacing.x1),
          const KeyringWindowHint(),
        ],
        KeyStoreNotes(notes: _notes, keyName: 'agent-key-note-${entry.agent}'),
        SizedBox(height: tokens.spacing.x1),
        Text(
          l10n.agentKeyPrecedence(name),
          style: tokens.typography.ui12.tinted(tokens.colors.fg2),
        ),
        if (refusal != null) ...<Widget>[
          SizedBox(height: tokens.spacing.x2),
          AgentFinding(
            key: ValueKey<String>('agent-key-refusal-${entry.agent}'),
            diagnostic: refusal,
          ),
        ],
      ],
    );
  }
}
