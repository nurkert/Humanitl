/// The projects tab of the start window: running, recent and new
/// (HUM-537).
///
/// One card per group, one row per project, and every row the same columns:
/// a tile with the initial, name over path, agent, time, "Start choice…"
/// and one button at the right edge. The columns have fixed widths so that
/// agent, time and buttons stand under each other from row to row.
///
/// "New project" opens the first-start screen for the chosen folder in
/// place of the lists (HUM-538); a folder the register knows starts without
/// it. "Start choice…" opens the same screen for a recent project.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/agents_provider.dart';
import '../../../core/ipc/connection.dart';
import '../../../core/ipc/daemon_client.dart';
import '../../../core/ipc/live_sessions_feed.dart';
import '../../../core/time/now.dart';
import '../../../core/ui/hover_label.dart';
import '../../../core/ui/ui.dart';
import '../../../core/ui/work_dir_picker.dart';
import '../../../l10n/l10n.dart';
import '../providers/agent_setup.dart';
import '../providers/first_start.dart';
import '../providers/preselection.dart';
import '../providers/projects.dart';
import '../start_text.dart';
import 'first_start_pane.dart';
import 'project_agent_cell.dart';
import 'setup/agent_setup_pane.dart';
import 'start_diagnostic.dart';
import 'start_page.dart';

/// Width of the agent column.
const double _agentColumn = 112;

/// Width of the time column.
const double _timeColumn = 104;

/// Height of the name line, the height of a badge.
const double _nameLine = 26;

/// Height a badge takes beside the buttons of a running project.
const double _sideBadge = 21;

/// Width of the button column.
const double _buttonColumn = 104;

/// Width added to the button column for "Start choice…"; on a running
/// project it holds the badges for waiting changes and for a session without
/// a terminal, so the other columns stand under each other in both cards. It
/// is wide enough for the German name of that button, also while the button
/// beside it says that the project starts (GitHub #318).
const double _choiceColumn = 146;

/// Below this width of a row, agent and time stand under each other: the name
/// of the project would keep too little of the line otherwise.
const double _narrowRow = 720;

/// The projects tab.
class ProjectsPane extends ConsumerStatefulWidget {
  /// Creates the tab.
  const ProjectsPane({super.key});

  @override
  ConsumerState<ProjectsPane> createState() => _ProjectsPaneState();
}

class _ProjectsPaneState extends ConsumerState<ProjectsPane> {
  /// Around whatever stands here: the lists, the first-start screen or the
  /// guided setup. It holds the focus itself while a new screen has no control
  /// of its own to take it.
  final FocusNode _page = FocusNode(
    debugLabel: 'start-projects-page',
    skipTraversal: true,
  );
  final FocusNode _new = FocusNode(debugLabel: 'start-new-project');

  @override
  void dispose() {
    _page.dispose();
    _new.dispose();
    super.dispose();
  }

  /// Gives the focus of a screen that goes to the one that comes (GitHub
  /// #325): to "New project" when the lists come back and it can be pressed,
  /// else to the page. A screen that takes the focus itself keeps it, and
  /// nothing happens when it was elsewhere.
  void _keepFocus() {
    if (!_page.hasFocus) {
      return;
    }
    WidgetsBinding.instance.addPostFrameCallback((Duration _) {
      // Ein Knopf, der eben ausging, hat den Fokus noch bis nach diesem Bild.
      final FocusNode? now = FocusManager.instance.primaryFocus;
      final bool taken =
          _page.hasFocus &&
          now != _page &&
          (now?.canRequestFocus ?? false) &&
          (now?.context?.mounted ?? false);
      if (!mounted || taken) {
        return;
      }
      final bool ready =
          (_new.context?.mounted ?? false) && _new.canRequestFocus;
      (ready ? _new : _page).requestFocus();
    });
  }

  @override
  Widget build(BuildContext context) =>
      Focus(focusNode: _page, includeSemantics: false, child: _screen(context));

  Widget _screen(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final AsyncValue<List<ProjectEntry>> projects = ref.watch(projectsProvider);
    final StartLaunch launch = ref.watch(startLaunchProvider);
    // Eingefroren (#149): Nichts, was den Hintergrunddienst braucht.
    final bool live = startLive(ref);
    // Der Stand der Depots für die Zeilen und für die Prüfung vor einem
    // Start (GitHub #111); dieselbe Quelle wie die Einstellungen.
    ref
      ..watch(agentsProvider)
      ..listen<FirstStart?>(firstStartProvider, (
        FirstStart? previous,
        FirstStart? next,
      ) {
        if (previous != null && next == null) {
          _keepFocus();
        }
      })
      ..listen<AgentSetup?>(agentSetupProvider, (
        AgentSetup? previous,
        AgentSetup? next,
      ) {
        if ((previous == null) != (next == null)) {
          _keepFocus();
        }
        // Zurück aus der Einrichtung fragt der Erststart-Bildschirm den
        // Daemon neu: Ein Agent kann jetzt installiert sein.
        if (previous != null && next == null) {
          unawaited(ref.read(firstStartProvider.notifier).refresh());
        }
      });
    // Die geführte Einrichtung steht an der Stelle der Liste (GitHub #111),
    // auch über dem Erststart-Bildschirm, aus dem sie geöffnet sein kann.
    final AgentSetup? setup = ref.watch(agentSetupProvider);
    if (setup != null) {
      return AgentSetupPane(state: setup);
    }
    // Der Erststart-Bildschirm steht an der Stelle der Liste (HUM-538).
    final FirstStart? firstStart = ref.watch(firstStartProvider);
    if (firstStart != null) {
      return FirstStartPane(state: firstStart);
    }
    final List<ProjectEntry> all = projects.value ?? const <ProjectEntry>[];
    final List<ProjectEntry> running = runningProjects(all);
    final List<ProjectEntry> recent = recentProjects(all);
    final bool canChoose = launch.busyPath == null && live;
    if (canChoose && _page.hasPrimaryFocus) {
      // Nach einem Start, der nicht zustande kam, ist der Knopf wieder an.
      _keepFocus();
    }
    return StartPage(
      key: const Key('start-projects'),
      title: l10n.startNavProjects,
      action: dimWhenOff(
        off: !live,
        child: HButton(
          key: const Key('start-new-project'),
          focusNode: _new,
          variant: HButtonVariant.primary,
          // Aus, trägt das Plus die Farbe der Beschriftung eines abgeschalteten
          // Knopfs; auf der Akzentfarbe gedacht, verschwände es sonst im
          // dunklen Thema (#149).
          leading: HGlyphIcon(
            HGlyph.plus,
            size: 14,
            color: canChoose ? tokens.colors.onAccent : tokens.colors.fg2,
          ),
          onPressed: !canChoose
              ? null
              : () => unawaited(
                  chooseWorkDir(
                    ref,
                    (String path) => unawaited(
                      ref.read(firstStartProvider.notifier).openFolder(path),
                    ),
                  ),
                ),
          child: Text(l10n.startNewProject),
        ),
      ),
      children: <Widget>[
        const StartFrozenNote(),
        for (final Diagnostic diagnostic in <Diagnostic>[
          ?ref.watch(folderDialogFailureProvider),
          // Ein Pfad aus `humanitl app`, der kein Ordner ist (HUM-539).
          ?ref.watch(
            preselectionProvider.select((Preselection? p) => p?.finding),
          ),
          ...launch.diagnostics,
        ])
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x3),
            child: StartDiagnostic(diagnostic: diagnostic),
          ),
        if (launch.endedSilently)
          Padding(
            padding: EdgeInsets.only(bottom: tokens.spacing.x3),
            child: Text(
              l10n.startEndedSilently,
              key: const Key('start-ended-silently'),
              style: tokens.typography.ui13.tinted(tokens.colors.fg1),
            ),
          ),
        switch (projects) {
          AsyncError(:final Object error) => _ListFailed(error: error),
          AsyncData() when all.isEmpty => _Empty(text: l10n.startEmpty),
          AsyncData() => Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              if (running.isNotEmpty) ...<Widget>[
                StartSectionLabel(text: l10n.startRunningTitle),
                _ProjectCard(
                  key: const Key('start-running'),
                  entries: running,
                  busyPath: launch.busyPath,
                ),
                SizedBox(height: tokens.spacing.x5),
              ],
              if (recent.isNotEmpty) ...<Widget>[
                StartSectionLabel(text: l10n.startRecentTitle),
                _ProjectCard(
                  key: const Key('start-recent'),
                  entries: recent,
                  busyPath: launch.busyPath,
                ),
              ],
            ],
          ),
          _ => const HSkeleton(rows: 3),
        },
      ],
    );
  }
}

class _ListFailed extends ConsumerWidget {
  const _ListFailed({required this.error});

  final Object error;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final HTokens tokens = HTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        if (error case DaemonException(:final Diagnostic diagnostic))
          StartDiagnostic(diagnostic: diagnostic)
        else
          Text(
            '$error',
            style: tokens.typography.ui13.tinted(tokens.colors.fg1),
          ),
        SizedBox(height: tokens.spacing.x3),
        // Eingefroren käme die Wiederholung nicht an (#149).
        dimWhenOff(
          off: !startLive(ref),
          child: HButton(
            key: const Key('start-retry'),
            onPressed: startLive(ref)
                ? () => unawaited(
                    ref.read(projectsProvider.notifier).reload(showError: true),
                  )
                : null,
            child: Text(context.l10n.startRetry),
          ),
        ),
      ],
    );
  }
}

class _Empty extends StatelessWidget {
  const _Empty({required this.text});

  final String text;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return StartCard(
      child: Padding(
        padding: EdgeInsets.symmetric(
          horizontal: tokens.spacing.x4,
          vertical: tokens.spacing.x6,
        ),
        child: Text(
          text,
          key: const Key('start-empty'),
          textAlign: TextAlign.center,
          style: tokens.typography.ui13.tinted(tokens.colors.fg1),
        ),
      ),
    );
  }
}

/// One group of projects in a card, rows divided by hairlines.
class _ProjectCard extends StatelessWidget {
  const _ProjectCard({
    required this.entries,
    required this.busyPath,
    super.key,
  });

  final List<ProjectEntry> entries;
  final String? busyPath;

  @override
  Widget build(BuildContext context) => StartCard(
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        for (final (int index, ProjectEntry entry) in entries.indexed) ...[
          if (index > 0) const HHairline(),
          // Der Schlüssel hält Fokus und offene Menüs einer Zeile, die in
          // ihrer Karte bleibt, wenn andere Zeilen kommen, gehen oder rücken
          // (GitHub #327). Wechselt die Zeile selbst zwischen „Zuletzt" und
          // „Läuft", entsteht sie in der anderen Karte neu.
          _ProjectRow(
            key: ValueKey<String>('row-${entry.projectId}-${entry.path}'),
            entry: entry,
            busy: busyPath == entry.path,
          ),
        ],
      ],
    ),
  );
}

class _ProjectRow extends ConsumerWidget {
  const _ProjectRow({required this.entry, required this.busy, super.key});

  final ProjectEntry entry;
  final bool busy;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final DateTime now = ref.watch(
      // Auf die Minute: Die Zeile baut sich einmal je Minute neu, nicht
      // viermal je Sekunde (`docs/UX.md` 7).
      nowProvider.select(
        (DateTime t) => DateTime.fromMillisecondsSinceEpoch(
          t.millisecondsSinceEpoch ~/
              Duration.millisecondsPerMinute *
              Duration.millisecondsPerMinute,
          isUtc: t.isUtc,
        ),
      ),
    );
    final bool dim = !entry.running && !entry.startable;
    final Color primary = dim ? tokens.colors.fg2 : tokens.colors.fg0;
    final StartLaunchNotifier launch = ref.read(startLaunchProvider.notifier);
    // Ein Daemon vor 1.58 startet kein Projekt an seiner Kennung (HUM-537);
    // solange `GetInfo` aussteht, bleibt der Knopf an, und der Start wartet.
    final DaemonInfo? info = ref.watch(daemonInfoProvider).value;
    final bool oldDaemon =
        !entry.running && info != null && !info.startsByProjectId;
    // Eingefroren (#149): Die Zeile ist der letzte bekannte Stand; weder
    // Start noch Wieder öffnen erreichen den Hintergrunddienst.
    final bool live = startLive(ref);
    // Anfragen dieser Sitzung, die auf eine Entscheidung warten, aus dem
    // Strom `Sessions` (GitHub #327). Der Knopf führt dann in die
    // Warteschlange statt nur in die Sitzung.
    final int held = entry.running
        ? ref.watch(
            liveSessionsProvider.select((LiveSessions s) => s.heldFor(entry)),
          )
        : 0;
    final bool changesWaiting = entry.running && entry.changesWaiting;
    // Die Sitzung läuft, aber kein Terminal hängt an ihr (#13): das Terminal
    // von `humanitl go` ist zu, oder der Bereich der App. Die Zahl sagt der
    // Daemon; einer vor 1.62 zählt nicht, dann steht hier nichts.
    final bool noTerminal =
        entry.running &&
        entry.terminalClients == 0 &&
        (info?.countsTerminalClients ?? false);
    final Widget button = dimWhenOff(
      off: !live,
      // Ein Knopf für „Wieder öffnen" und „Entscheiden", mit festem
      // Schlüssel: Kommt oder geht eine wartende Anfrage, ändern sich nur
      // Text, Art, Name und Wirkung, und der Fokus bleibt (GitHub #327).
      child: entry.running
          ? HButton(
              key: Key('start-attach-${entry.projectId}'),
              size: HButtonSize.sm,
              variant: held > 0
                  ? HButtonVariant.primary
                  : HButtonVariant.secondary,
              semanticsLabel: held > 0
                  ? l10n.startDecideLabel(entry.displayName)
                  : null,
              onPressed: live
                  ? () => launch.attach(entry, openQueue: held > 0)
                  : null,
              child: Text(held > 0 ? l10n.startDecide : l10n.startAttach),
            )
          : HButton(
              key: Key('start-start-${entry.projectId}'),
              size: HButtonSize.sm,
              onPressed: entry.startable && !busy && !oldDaemon && live
                  ? () => unawaited(launch.startRecent(entry))
                  : null,
              child: Text(busy ? l10n.startStarting : l10n.startStart),
            ),
    );
    // Der Ordner aus `humanitl app` (HUM-539): markiert wie der gewählte
    // Reiter der Leiste, mit Fläche und Balken in der Farbe der Marke.
    // Gestartet wird erst mit dem Knopf der Zeile.
    final bool preselected =
        entry.projectId.isNotEmpty &&
        ref.watch(
          preselectionProvider.select(
            (Preselection? p) => p?.projectId == entry.projectId,
          ),
        );
    // Ohne den Ordner sind auch die Änderungen nicht zu übernehmen; das
    // Abzeichen dafür geht vor.
    final bool changesLeft =
        !entry.running && entry.changesWaiting && !entry.missing;
    final bool preselectedBadge =
        preselected && held == 0 && !entry.missing && !changesLeft;
    final Widget row = Padding(
      key: Key('start-project-${entry.projectId}'),
      padding: EdgeInsets.symmetric(
        horizontal: tokens.spacing.x4,
        vertical: tokens.spacing.x3,
      ),
      child: LayoutBuilder(
        builder: (BuildContext context, BoxConstraints box) {
          final bool narrow = box.maxWidth < _narrowRow;
          final Widget agent = ProjectAgentCell(
            entry: entry,
            dim: dim,
            enabled: !entry.running && entry.startable && !busy && live,
          );
          final Widget age = Text(
            startAge(l10n, entry.lastStarted, now),
            key: Key('start-age-${entry.projectId}'),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: tokens.typography.ui12.figures.tinted(tokens.colors.fg2),
          );
          return Row(
            children: <Widget>[
              _InitialTile(entry: entry, dim: dim),
              SizedBox(width: tokens.spacing.x3),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    // Eine feste Höhe für die Namenszeile: Mit und ohne Badge
                    // sind alle Zeilen der Karte gleich hoch.
                    SizedBox(
                      height: _nameLine,
                      child: Row(
                        children: <Widget>[
                          Flexible(
                            child: Text(
                              entry.displayName,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: tokens.typography.ui13
                                  .copyWith(fontWeight: FontWeight.w600)
                                  .tinted(primary),
                              // Fläche und Balken hört niemand.
                              semanticsLabel: preselected && !preselectedBadge
                                  ? '${entry.displayName}, '
                                        '${l10n.startPreselected}'
                                  : null,
                            ),
                          ),
                          // Neben einem zweiten Abzeichen bliebe dem Namen in
                          // einem schmalen Fenster nichts; Fläche und Balken
                          // markieren die Zeile auch ohne dieses.
                          if (preselectedBadge) ...<Widget>[
                            SizedBox(width: tokens.spacing.x2),
                            HBadge(
                              key: Key('start-preselected-${entry.projectId}'),
                              text: l10n.startPreselected,
                              color: tokens.colors.accent,
                            ),
                          ],
                          if (entry.missing) ...<Widget>[
                            SizedBox(width: tokens.spacing.x2),
                            HBadge(
                              key: Key('start-missing-${entry.projectId}'),
                              text: l10n.startMissing,
                              color: tokens.colors.warning,
                            ),
                          ],
                          // Eine beendete Sitzung hat ihre Änderungen
                          // zurückgelassen. Neben dem Knopf ist hier kein
                          // Platz, dort steht „Projekteinstellungen…".
                          if (changesLeft) ...<Widget>[
                            SizedBox(width: tokens.spacing.x2),
                            HBadge(
                              key: Key('start-changes-${entry.projectId}'),
                              text: l10n.startChangesWaiting,
                              color: tokens.state.held,
                            ),
                          ],
                          // Fest und ungekürzt: Die Zahl ist der Grund, die
                          // Zeile anzusehen. Weichen muss der Name
                          // (GitHub #327).
                          if (held > 0) ...<Widget>[
                            SizedBox(width: tokens.spacing.x2),
                            HBadge(
                              key: Key('start-held-${entry.projectId}'),
                              text: l10n.startHeldBadge(held),
                              semanticsLabel: l10n.startHeldBadge(held),
                              color: tokens.state.held,
                            ),
                          ],
                        ],
                      ),
                    ),
                    HMiddleEllipsis(
                      entry.path,
                      style: tokens.typography.mono11.tinted(tokens.colors.fg2),
                    ),
                  ],
                ),
              ),
              SizedBox(width: narrow ? tokens.spacing.x2 : tokens.spacing.x4),
              if (narrow)
                SizedBox(
                  width: _agentColumn,
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: <Widget>[agent, age],
                  ),
                )
              else ...<Widget>[
                SizedBox(width: _agentColumn, child: agent),
                SizedBox(width: _timeColumn, child: age),
              ],
              // „Startwahl…" und der Knopf stehen rechtsbündig in einer Spalte
              // fester Breite: Agent und Zeit fluchten so in beiden Karten, und
              // zwischen den beiden Knöpfen bleibt nur der übliche Abstand.
              SizedBox(
                width: _choiceColumn + _buttonColumn,
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.end,
                  children: <Widget>[
                    if (!entry.running) ...<Widget>[
                      // Schmal geworden (große Schrift, längere Übersetzung)
                      // kürzt sich die Beschriftung, der Startknopf nie.
                      Flexible(
                        child: dimWhenOff(
                          off: !live,
                          child: HButton(
                            key: Key('start-choice-${entry.projectId}'),
                            variant: HButtonVariant.ghost,
                            semanticsLabel: l10n.firstStartChangeChoiceLabel(
                              entry.displayName,
                            ),
                            onPressed:
                                entry.startable && !busy && !oldDaemon && live
                                ? () => unawaited(
                                    ref
                                        .read(firstStartProvider.notifier)
                                        .openProject(entry),
                                  )
                                : null,
                            child: Text(
                              l10n.firstStartChangeChoice,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                            ),
                          ),
                        ),
                      ),
                      SizedBox(width: tokens.spacing.x2),
                    ],
                    // Den Platz von „Projekteinstellungen…" lässt eine
                    // laufende Zeile frei. Hier stehen ihre leiseren
                    // Abzeichen untereinander; in der Namenszeile nähmen sie
                    // dem Namen die Breite (GitHub #318).
                    if (changesWaiting || noTerminal) ...<Widget>[
                      Flexible(
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          crossAxisAlignment: CrossAxisAlignment.end,
                          children: <Widget>[
                            // Zwei Abzeichen sind so hoch wie Name und Pfad:
                            // Alle Zeilen der Karte bleiben gleich hoch.
                            for (final HBadge badge in <HBadge>[
                              if (changesWaiting)
                                HBadge(
                                  key: Key('start-changes-${entry.projectId}'),
                                  text: l10n.startChangesWaiting,
                                  semanticsLabel: l10n.startChangesWaiting,
                                  color: tokens.state.held,
                                  overflow: TextOverflow.ellipsis,
                                ),
                              if (noTerminal)
                                HBadge(
                                  key: Key(
                                    'start-no-terminal-${entry.projectId}',
                                  ),
                                  text: l10n.startNoTerminal,
                                  semanticsLabel: l10n.startNoTerminal,
                                  color: tokens.colors.fg2,
                                  overflow: TextOverflow.ellipsis,
                                ),
                            ])
                              SizedBox(height: _sideBadge, child: badge),
                          ],
                        ),
                      ),
                      SizedBox(width: tokens.spacing.x3),
                    ],
                    if (entry.missing || oldDaemon)
                      HoverLabel(
                        label: entry.missing
                            ? l10n.startMissingWhy
                            : l10n.startDaemonTooOld,
                        side: HoverLabelSide.below,
                        child: button,
                      )
                    else
                      button,
                  ],
                ),
              ),
            ],
          );
        },
      ),
    );
    if (!preselected) {
      return row;
    }
    return DecoratedBox(
      decoration: BoxDecoration(
        color: tokens.colors.bg2,
        border: Border(left: BorderSide(color: tokens.colors.accent, width: 3)),
      ),
      child: row,
    );
  }
}

/// The initial of the folder on a tile; a green dot at its corner while a
/// session runs in it.
class _InitialTile extends StatelessWidget {
  const _InitialTile({required this.entry, required this.dim});

  final ProjectEntry entry;
  final bool dim;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final String name = entry.displayName.trim();
    final String initial = name.isEmpty
        ? '?'
        : String.fromCharCode(name.runes.first).toUpperCase();
    return SizedBox.square(
      dimension: 32,
      child: Stack(
        clipBehavior: Clip.none,
        children: <Widget>[
          Positioned.fill(
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: tokens.colors.bg3,
                borderRadius: BorderRadius.circular(tokens.radii.control),
                border: Border.all(color: tokens.colors.line),
              ),
              child: Center(
                child: Text(
                  initial,
                  style: tokens.typography.ui14
                      .copyWith(fontWeight: FontWeight.w600)
                      .tinted(dim ? tokens.colors.fg2 : tokens.colors.fg1),
                ),
              ),
            ),
          ),
          if (entry.running)
            Positioned(
              right: -2,
              bottom: -2,
              child: Container(
                key: Key('start-running-dot-${entry.projectId}'),
                width: 10,
                height: 10,
                decoration: BoxDecoration(
                  color: tokens.state.allowed,
                  shape: BoxShape.circle,
                  border: Border.all(color: tokens.colors.bg1, width: 2),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
