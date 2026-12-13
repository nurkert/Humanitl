/// The isolation levels at the top of the isolation tab (GitHub #156).
///
/// The three cards as display: what `SandboxBackends` says about each level
/// on this computer, the running session's level marked "In use", and the
/// effective minimum. Nothing is chosen here; "Change for this project…"
/// opens the start choice of the project in the start window, where the
/// cards choose. The expert choice of the backend (HUM-440) stays
/// below, in [SandboxBackendSection].
library;

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
// `ProviderListenable` lebt in riverpod 3 im Nebeneingang `misc.dart`.
import 'package:flutter_riverpod/misc.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/config_providers.dart';
import '../../../core/ipc/sandbox_backends_feed.dart';
import '../../../core/ui/isolation_level_cards.dart';
import '../../../core/ui/project_request.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../providers/backend_choice.dart';

/// The section; nothing while the daemon lists no backend (an older daemon,
/// no answer yet).
///
/// A choice in the backend section below asks the list for that backend
/// anew. Until the answer is there the cards keep the list they showed,
/// muted, so the tab neither collapses nor shifts (HUM-504), and the focus
/// of the choice below keeps its neighbours (HUM-570).
class IsolationLevelSection extends ConsumerStatefulWidget {
  /// Creates the section for [status].
  const IsolationLevelSection({
    required this.status,
    this.isolation,
    super.key,
  });

  /// What the daemon last said.
  final SandboxStatus status;

  /// The isolation of the running session from its status (1.2a): level,
  /// minimum and where the minimum comes from. Without it, the minimum is
  /// that of the list and its source the origin in the configuration.
  final ProviderListenable<IsolationStatus?>? isolation;

  @override
  ConsumerState<IsolationLevelSection> createState() =>
      _IsolationLevelSectionState();
}

class _IsolationLevelSectionState extends ConsumerState<IsolationLevelSection> {
  /// The list the cards showed last.
  SandboxBackendList? _lastShown;

  @override
  Widget build(BuildContext context) {
    final SandboxStatus status = widget.status;
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    // Dieselbe Liste wie die Wahl des Backends darunter (HUM-440).
    final String? session = ref.watch(sessionSandboxBackendProvider);
    final AsyncValue<SandboxBackendList> answer = ref.watch(
      sandboxBackendsProvider(session),
    );
    final SandboxBackendList? list = answer.hasError
        ? null
        : answer.value ?? _lastShown;
    _lastShown = list;
    if (list == null || list.offered.isEmpty) {
      return const SizedBox.shrink();
    }
    final bool running = status.isUp || status.isBusy;
    // Läuft eine Sitzung, gelten Stufe, Minimum und dessen Herkunft aus
    // ihrem Status (1.2a); sonst das Minimum der Liste und die Herkunft aus
    // der Konfiguration.
    final ProviderListenable<IsolationStatus?>? source = widget.isolation;
    final IsolationStatus? live = running && source != null
        ? ref.watch(source)
        : null;
    final SettingLevel? sessionSource = live?.minLevelSource;
    final IsolationMinimumSource? floorSource = sessionSource != null
        ? IsolationMinimumSource(
            level: sessionSource,
            mark: live?.minLevelSourceMark ?? '',
          )
        : live == null
        ? isolationMinimumSourceOfOrigin(
            l10n,
            ref.watch(configProvider).value?.origins['sandbox.min_isolation'],
          )
        : null;
    final String? project = status.workDirHost;
    return Padding(
      key: const Key('sandbox-isolation-levels'),
      padding: EdgeInsets.only(bottom: tokens.spacing.x3),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Text(
            l10n.isolationCardsTitle,
            style: tokens.typography.ui13.medium.tinted(tokens.colors.fg0),
          ),
          SizedBox(height: tokens.spacing.x2),
          ConstrainedBox(
            // Drei Karten nebeneinander, je eine Satzbreite schmal; nicht
            // die ganze Breite der Fläche.
            constraints: const BoxConstraints(maxWidth: 1080),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                IsolationLevelCards(
                  keyPrefix: 'sandbox-isolation-level',
                  list: list,
                  inUse: running ? live?.level ?? status.isolationLevel : null,
                  minimum: live?.minLevel,
                  minimumSource: floorSource,
                  pending: !answer.hasValue || sandboxBackendsOutdated(answer),
                ),
                if (project != null && project.isNotEmpty) ...<Widget>[
                  SizedBox(height: tokens.spacing.x2),
                  Align(
                    alignment: Alignment.centerLeft,
                    child: HButton(
                      key: const Key('sandbox-isolation-change'),
                      variant: HButtonVariant.ghost,
                      size: HButtonSize.sm,
                      onPressed: () => ref
                          .read(projectRequestProvider.notifier)
                          .changeChoice(project),
                      child: Text(l10n.isolationCardsChange),
                    ),
                  ),
                ],
              ],
            ),
          ),
          SizedBox(height: tokens.spacing.x3),
          const HHairline(),
        ],
      ),
    );
  }
}
