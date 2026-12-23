/// The projects of the start window and the starts made from it (HUM-537).
///
/// Everything here is a call to the daemon and its answer (ADR-018): the list
/// is `Projects(list)` in the daemon's order, a start is `Sandbox(Start)` with
/// the project's id in the register (a new folder gets its entry from the
/// first-start screen first, `first_start.dart`, HUM-538), and whether it may
/// start the daemon decides
/// (`CLI_005` while a session runs, `SANDBOX_053` without a folder). The
/// window only switches to the session view once the daemon reports the
/// session running.
library;

import 'dart:async';

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/widgets.dart' show AppLifecycleState, WidgetsBinding;
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/agents_provider.dart';
import '../../../core/ipc/client_diagnostics.dart';
import '../../../core/ipc/client_providers.dart';
import '../../../core/ipc/connection.dart';
import '../../../core/ipc/daemon_client.dart';
import '../../../core/ipc/live_sessions_feed.dart';
import '../../../core/ui/session_view.dart';
import '../setup/setup_steps.dart';
import 'agent_setup.dart';

/// `Projects(list)`, newest start first, as the daemon sorted it.
///
/// Disposed with the start window: coming back from a session view reads
/// the list again, with the session that runs now. While the window stays
/// open, a session that starts or ends elsewhere (`humanitl run` in a
/// terminal) reads it again too: the stream `Sessions` reports it, and the
/// shell passes it on through [liveSessionsProvider] (GitHub #327).
final AsyncNotifierProvider<ProjectsNotifier, List<ProjectEntry>>
projectsProvider =
    AsyncNotifierProvider.autoDispose<ProjectsNotifier, List<ProjectEntry>>(
      ProjectsNotifier.new,
    );

/// How often the open list is read again while it shows a running session
/// (GitHub #327). Only for the one end no event reports: the agent of a
/// session without a terminal exits on its own. The stream `Sessions` keeps
/// such a session as running (its state is the handle the background service
/// still holds), `Projects(list)` does not.
const Duration projectsRecheck = Duration(seconds: 5);

/// The notifier behind [projectsProvider].
class ProjectsNotifier extends AsyncNotifier<List<ProjectEntry>> {
  /// The number of the latest reading; only its answer counts (GitHub #327).
  int _reading = 0;

  /// How many readings are under way; the rhythm skips while one is.
  int _underWay = 0;

  /// The rhythm of [projectsRecheck]; it exists only while the list shows
  /// a running session.
  Timer? _recheck;

  @override
  Future<List<ProjectEntry>> build() {
    // Leise und nur, solange die Seite steht (der Provider lebt mit ihr) und
    // eine Sitzung als laufend dasteht; nur dann gibt es den Zeitgeber
    // überhaupt. Ein ruhendes Fenster ohne laufende Sitzung wacht nicht auf.
    ref.onDispose(_stopRhythm);
    listenSelf((
      AsyncValue<List<ProjectEntry>>? _,
      AsyncValue<List<ProjectEntry>> next,
    ) {
      final bool running =
          next.value?.any((ProjectEntry e) => e.running) ?? false;
      if (!running) {
        _stopRhythm();
      } else {
        _recheck ??= Timer.periodic(projectsRecheck, (Timer _) => _beat());
      }
    });
    // Kommt die Verbindung zurück, ist die Liste der letzte bekannte Stand
    // von vorher (#149): Sie wird neu gelesen, ohne dass sie dazwischen
    // verschwindet.
    ref
      ..listen<bool>(linkLiveProvider, (bool? previous, bool live) {
        if (previous == false && live) {
          unawaited(reload());
        }
      })
      // Eine Sitzung beginnt, endet oder bekommt ein Terminal: Der Strom
      // `Sessions` meldet es, dafür braucht es keinen Zeitgeber (GitHub #327).
      // Nur ein aktueller Stand zählt. Der erste nach einem Bruch des Stroms
      // liest immer neu, denn dazwischen kann eine Sitzung gekommen oder
      // gegangen sein; eine gleiche Liste ändert dann nichts.
      ..listen<LiveSessions>(liveSessionsProvider, (
        LiveSessions? previous,
        LiveSessions next,
      ) {
        if (!next.current) {
          return;
        }
        if (previous == null ||
            !previous.current ||
            !listEquals(previous.shape, next.shape)) {
          unawaited(reload());
        }
      });
    return ref.watch(daemonClientProvider).listProjects();
  }

  void _stopRhythm() {
    _recheck?.cancel();
    _recheck = null;
  }

  /// One beat of the rhythm: skipped while the window is hidden, the
  /// connection is gone or a reading is under way.
  void _beat() {
    final AppLifecycleState? window = WidgetsBinding.instance.lifecycleState;
    if (window == AppLifecycleState.hidden ||
        window == AppLifecycleState.paused ||
        _underWay > 0 ||
        !ref.read(linkLiveProvider)) {
      return;
    }
    unawaited(reload());
  }

  /// Reads the list again: after a start, after a cleanup (a deleted
  /// project must not stay in an open list), after a session event, in the
  /// rhythm of [projectsRecheck] and on "Try again".
  ///
  /// A failed reading keeps a list that stands (GitHub #327): the service
  /// may be restarting, or an answer took longer than the rhythm. Only
  /// [showError] ("Try again") or a page without any list shows the error.
  Future<void> reload({bool showError = false}) async {
    // Eingefroren bleibt der letzte bekannte Stand stehen, statt einer
    // Liste, die nicht kommt (#149); die Rückkehr liest neu.
    if (!ref.read(linkLiveProvider)) {
      return;
    }
    final int mine = ++_reading;
    _underWay++;
    final AsyncValue<List<ProjectEntry>> read;
    try {
      read = await AsyncValue.guard(
        () => ref.read(daemonClientProvider).listProjects(),
      );
    } finally {
      _underWay--;
    }
    // Das Startfenster kann inzwischen zu sein, etwa weil die Verbindung
    // zurückkam und gleich darauf eine Sitzung geöffnet wurde. Eine ältere
    // Lesung, die nach einer jüngeren antwortet, zählt nicht.
    if (!ref.mounted || mine != _reading) {
      return;
    }
    if (read.hasError && !showError && state.hasValue && !state.hasError) {
      return;
    }
    // Eine gleiche Liste ersetzt nichts: kein Neubau, kein verlorener Fokus
    // (GitHub #327).
    final List<ProjectEntry>? before = state.value;
    final List<ProjectEntry>? after = read.value;
    if (state.hasValue &&
        !state.hasError &&
        before != null &&
        after != null &&
        listEquals(before, after)) {
      return;
    }
    state = read;
  }
}

/// What a start from the start window is doing.
final class StartLaunch {
  /// Creates the state.
  const StartLaunch({
    this.busyPath,
    this.diagnostics = const <Diagnostic>[],
    this.endedSilently = false,
  });

  /// The folder a start is under way for, or null.
  final String? busyPath;

  /// What the daemon said against the last start.
  final List<Diagnostic> diagnostics;

  /// True when the last start ended without a running session and without
  /// a finding of the daemon; the window says so instead of nothing.
  final bool endedSilently;
}

/// The starts of the start window.
final NotifierProvider<StartLaunchNotifier, StartLaunch> startLaunchProvider =
    NotifierProvider.autoDispose<StartLaunchNotifier, StartLaunch>(
      StartLaunchNotifier.new,
    );

/// The notifier behind [startLaunchProvider].
class StartLaunchNotifier extends Notifier<StartLaunch> {
  @override
  StartLaunch build() => const StartLaunch();

  /// Opens the session view of the running session in [entry]; with
  /// [openQueue] on its queue, for a row whose requests wait (GitHub #327).
  void attach(ProjectEntry entry, {bool openQueue = false}) {
    // Eingefroren öffnet nichts eine Sitzung, deren Stand niemand kennt
    // (#149).
    if (!ref.read(linkLiveProvider)) {
      return;
    }
    state = const StartLaunch();
    ref
        .read(sessionViewProvider.notifier)
        .attach(
          SessionView(
            projectPath: entry.path,
            projectId: entry.projectId,
            openQueue: openQueue,
          ),
        );
  }

  /// Starts a session in the recent project [entry], with its project
  /// choice: the daemon loads it for the folder of the start.
  ///
  /// The project goes out by its id (`Start.project_id`, contract 1.58):
  /// [ProjectEntry.path] is cleaned for display, and a folder with two
  /// spaces or a control character in its name would come back as another
  /// folder. A daemon before 1.58 ignores the id; against it nothing
  /// starts, and the window says how the daemon restarts. While `GetInfo`
  /// has not answered yet, the start waits for it rather than guess.
  ///
  /// A depot agent that is not installed or not signed in opens the guided
  /// setup instead (GitHub #111), as the depot state the window already has
  /// says; nothing starts then.
  Future<void> startRecent(ProjectEntry entry) async {
    if (!entry.startable) {
      return;
    }
    final AgentDepot? depot = ref
        .read(agentsProvider)
        .value
        ?.of(entry.lastAgent);
    if (depot != null && depotNeedsSetup(depot)) {
      state = const StartLaunch();
      await ref
          .read(agentSetupProvider.notifier)
          .open(AgentSetupTarget.of(entry));
      return;
    }
    return startKnown(entry.projectId, entry.path);
  }

  /// Starts the project [projectId] of the register, whose folder the list
  /// shows as [path], with its project choice; the daemon takes the folder
  /// from the register row (contract 1.58).
  Future<void> startKnown(String projectId, String path) async {
    if (state.busyPath != null) {
      return;
    }
    DaemonInfo? info = ref.read(daemonInfoProvider).value;
    if (info == null) {
      state = StartLaunch(busyPath: path);
      try {
        info = await ref.read(daemonInfoProvider.future);
      } on Object {
        info = null;
      }
      if (!ref.mounted) {
        return;
      }
      state = const StartLaunch();
    }
    if (!(info?.startsByProjectId ?? false)) {
      state = StartLaunch(
        diagnostics: <Diagnostic>[
          ClientDiagnostics.projectStartDaemonTooOld(info?.protoVersion ?? '?'),
        ],
      );
      return;
    }
    return _start(path, projectId: projectId);
  }

  /// Starts and switches to the session view as soon as the daemon reports
  /// the session running.
  ///
  /// The daemon keeps the stream of a start open for the whole session
  /// (`accompany` in `daemon/crates/ipc/src/sandbox.rs`); waiting for its
  /// end would leave the window on "Starting…" until the agent exits. The
  /// first `running` without a refusing finding before it is the answer,
  /// and leaving the loop cancels the subscription. The session does not
  /// depend on this stream.
  Future<void> _start(String path, {required String projectId}) async {
    if (state.busyPath != null) {
      return;
    }
    state = StartLaunch(busyPath: path);
    final DaemonClient client = ref.read(daemonClientProvider);
    final List<Diagnostic> said = <Diagnostic>[];
    bool running = false;
    bool refused() => said.any(
      (Diagnostic d) =>
          d.severity == Severity.error || d.severity == Severity.blocking,
    );
    try {
      // Eingefroren startet nichts (#149).
      requireLive(ref);
      await for (final SandboxUpdate update in client.startSandbox(
        projectId: projectId,
      )) {
        switch (update) {
          case SandboxUpdateDiagnostic(:final Diagnostic diagnostic):
            said.add(diagnostic);
          // Ein Befund, der den Start aufhält, hält auch den Wechsel auf:
          // Bei `CLI_005` meldet der Daemon nach dem Befund den Zustand der
          // Sitzung, die schon läuft, und die ist nicht die dieses Projekts.
          case SandboxUpdateStatus(:final SandboxStatus status)
              when status.state == SandboxState.running && !refused():
            running = true;
          default:
            break;
        }
        if (running) {
          break;
        }
      }
    } on DaemonException catch (error) {
      said.add(error.diagnostic);
    }
    if (!ref.mounted) {
      return;
    }
    if (running) {
      state = const StartLaunch();
      ref
          .read(sessionViewProvider.notifier)
          .attach(
            SessionView(
              projectPath: path,
              projectId: projectId,
              openTerminal: true,
            ),
          );
      return;
    }
    // Ein Befund, den ein Schritt der Einrichtung löst, führt in diesen
    // Schritt statt als Text unter die Liste (GitHub #111).
    if (leadsIntoSetup(said)) {
      state = const StartLaunch();
      await ref
          .read(agentSetupProvider.notifier)
          .open(
            AgentSetupTarget(
              path: path,
              projectId: projectId,
              agent: _lastAgent(projectId),
              displayName: _displayName(projectId),
              findings: List<Diagnostic>.unmodifiable(said),
            ),
          );
      return;
    }
    state = StartLaunch(
      diagnostics: List<Diagnostic>.unmodifiable(said),
      endedSilently: said.isEmpty,
    );
  }

  ProjectEntry? _entry(String projectId) {
    for (final ProjectEntry entry
        in ref.read(projectsProvider).value ?? const <ProjectEntry>[]) {
      if (entry.projectId == projectId) {
        return entry;
      }
    }
    return null;
  }

  String _lastAgent(String projectId) => _entry(projectId)?.lastAgent ?? '';

  String _displayName(String projectId) => _entry(projectId)?.displayName ?? '';

  /// Forgets the findings of the last start.
  void dismiss() => state = const StartLaunch();
}
