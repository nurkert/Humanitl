// Der Erststart-Bildschirm (HUM-538): unter „Neu" für einen unbekannten
// Ordner, alles aus `Projects.proposal`, `Enter` startet mit den Vorgaben,
// nicht verfügbare und gesperrte Werte sagen warum, ein bekanntes Projekt
// startet ohne ihn.

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/time/now.dart';
import 'package:humanitl/core/ui/h_diagnostic_card.dart';
import 'package:humanitl/core/ui/hover_label.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/core/ui/work_dir_picker.dart';
import 'package:humanitl/features/shell/shell_screen.dart';
import 'package:humanitl/features/start/providers/first_start.dart';
import 'package:humanitl/features/start/providers/projects.dart';
import 'package:humanitl/features/start/start_screen.dart';

import '../../harness/app_harness.dart';
import '../../harness/fixed_now.dart';
import '../../harness/fresh_machine.dart';

final DateTime _now = DateTime.utc(2026, 11, 21, 12);

/// Ein Fake mit einem bekannten Projekt `api`.
FakeDaemonClient _client() => FakeDaemonClient()
  ..projects = <ProjectEntry>[
    ProjectEntry(
      projectId: 'p-api',
      path: '/home/dev/api',
      displayName: 'api',
      lastStarted: _now.subtract(const Duration(hours: 2)),
      lastAgent: 'claude',
      runs: 3,
      hasChoice: true,
    ),
  ];

/// Lehnt jeden Start ab, aber erst mit [answer].
class _SlowRefusal extends FakeDaemonClient {
  final Completer<void> answer = Completer<void>();

  @override
  Stream<SandboxUpdate> startSandbox({
    String? profile,
    WorkMode? workMode,
    SandboxMode? sandboxMode,
    String? backend,
    String? workDir,
    String? projectId,
  }) async* {
    await answer.future;
    yield const SandboxUpdate.diagnostic(
      Diagnostic(
        code: 'SANDBOX_001',
        severity: Severity.error,
        why: 'no sandbox',
      ),
    );
  }
}

Future<void> _pump(
  WidgetTester tester,
  FakeDaemonClient client, {
  String folder = '/home/dev/fresh',
}) async {
  await pumpApp(
    tester,
    client: client,
    startWindow: true,
    overrides: [
      nowProvider.overrideWith(() => FixedNow(_now)),
      directoryChooserProvider.overrideWithValue(() async => folder),
    ],
  );
  await tester.pump();
  await tester.pump();
}

Future<void> _settle(WidgetTester tester) async {
  for (int i = 0; i < 4; i++) {
    await tester.pump();
  }
}

/// „Neu", der Ordnerdialog liefert den Ordner, und der Vorschlag kommt.
Future<void> _openNew(WidgetTester tester) async {
  await tester.tap(find.byKey(const Key('start-new-project')));
  await _settle(tester);
}

Future<void> _customize(WidgetTester tester) async {
  await tester.tap(find.byKey(const Key('first-start-customize')));
  await _settle(tester);
}

/// Das Segment mit dieser Beschriftung im Feld [field].
HSegment<String> _segment(WidgetTester tester, String field, String label) =>
    tester.widget<HSegment<String>>(
      find.descendant(
        of: find.byKey(Key('first-start-options-$field')),
        matching: find.byWidgetPredicate(
          (Widget w) => w is HSegment<String> && w.option.label == label,
        ),
      ),
    );

class _Link extends Notifier<bool> {
  @override
  bool build() => true;

  void set({required bool live}) => state = live;
}

final NotifierProvider<_Link, bool> _link = NotifierProvider<_Link, bool>(
  _Link.new,
);

bool _startEnabled(WidgetTester tester) =>
    tester
        .widget<HButton>(find.byKey(const Key('first-start-start')))
        .onPressed !=
    null;

void main() {
  testWidgets('Enter without further input saves exactly the defaults of the '
      'proposal and starts the new folder by the id it got; the next start '
      'of the folder needs no screen', (WidgetTester tester) async {
    final FakeDaemonClient client = _client();
    final List<ChoiceValue> defaults =
        (await FakeDaemonClient().projectsProposal(path: '/home/dev/fresh'))
            .choice;
    await _pump(tester, client);
    await _openNew(tester);

    expect(find.byKey(const Key('first-start')), findsOneWidget);
    expect(client.proposalCalls.single.$1, '/home/dev/fresh');
    expect(
      tester.widget<Text>(find.byKey(const Key('first-start-defaults'))).data,
      'Claude Code on this computer · Working copy · Namespaces (shared kernel) · '
      'ask in the app · model server local · profile default',
    );
    // Die Felder stehen erst hinter „Anpassen…".
    expect(find.byKey(const Key('first-start-field-agent')), findsNothing);

    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await _settle(tester);

    expect(client.savedChoices, hasLength(1));
    final (String? id, String? path, List<ChoiceValue> saved) =
        client.savedChoices.single;
    expect(id, isNull);
    expect(path, '/home/dev/fresh');
    expect(saved, defaults);
    expect(client.startWorkDirs, <String?>[null]);
    expect(client.startProjectIds, <String?>['fake-project-1']);
    expect(find.byType(ShellScreen), findsOneWidget);

    // Der Ordner steht jetzt im Register; der nächste Start ist bekannt.
    final StartProposal next = await client.projectsProposal(
      path: '/home/dev/fresh',
    );
    expect(next.known, isTrue);
  });

  // Mutation proof: without `_focus` in `initState` the focus lands on
  // `window-close`, and `Enter` closes the window (GitHub #325).
  testWidgets('after the folder is chosen the focus stands on the new screen, '
      'never on the button that closes the window', (
    WidgetTester tester,
  ) async {
    bool on(String key) =>
        Focus.maybeOf(
          tester.element(
            find
                .descendant(
                  of: find.byKey(Key(key)),
                  matching: find.byType(Text),
                )
                .first,
          ),
        )?.hasFocus ??
        false;
    final FakeDaemonClient client = _client();
    await _pump(tester, client);
    final FocusNode close = Focus.of(
      tester.element(
        find
            .descendant(
              of: find.byKey(const Key('window-close')),
              matching: find.byType(HGlyphIcon),
            )
            .first,
      ),
    );
    close.requestFocus();
    await tester.pump();
    expect(close.hasFocus, isTrue);
    Focus.of(
      tester.element(
        find.descendant(
          of: find.byKey(const Key('start-new-project')),
          matching: find.byType(Text),
        ),
      ),
    ).requestFocus();
    await tester.pump();
    final Completer<void> gate = Completer<void>();
    client.proposalHold = gate;
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await _settle(tester);
    expect(on('first-start-cancel'), isTrue);
    gate.complete();
    await _settle(tester);
    expect(on('first-start-start'), isTrue);
    expect(close.hasFocus, isFalse);
  }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

  group('the focus never falls on the button that closes the window', () {
    FocusNode nodeOf(WidgetTester tester, String key, Type inside) => Focus.of(
      tester.element(
        find
            .descendant(of: find.byKey(Key(key)), matching: find.byType(inside))
            .first,
      ),
    );

    /// „Schließen" hatte den Fokus zuletzt, dann „Neues Projekt" und `Enter`.
    Future<FocusNode> open(
      WidgetTester tester,
      FakeDaemonClient client, {
      String folder = '/home/dev/fresh',
    }) async {
      await _pump(tester, client, folder: folder);
      final FocusNode close = nodeOf(tester, 'window-close', HGlyphIcon);
      close.requestFocus();
      await tester.pump();
      expect(close.hasFocus, isTrue);
      nodeOf(tester, 'start-new-project', Text).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _settle(tester);
      return close;
    }

    // Mutation proof: without `_keepFocus` once the button is on again the
    // page keeps the focus.
    testWidgets('a known folder whose start is refused', (
      WidgetTester tester,
    ) async {
      final _SlowRefusal client = _SlowRefusal()..projects = _client().projects;
      final FocusNode close = await open(
        tester,
        client,
        folder: '/home/dev/api',
      );
      // Solange der Start läuft, ist der Knopf aus.
      expect(close.hasFocus, isFalse);
      expect(
        FocusManager.instance.primaryFocus?.debugLabel,
        'start-projects-page',
      );
      client.answer.complete();
      await _settle(tester);
      expect(find.byKey(const Key('start-projects')), findsOneWidget);
      expect(find.byKey(const Key('start-diagnostic-SANDBOX_001')), findsOne);
      expect(close.hasFocus, isFalse);
      expect(nodeOf(tester, 'start-new-project', Text).hasFocus, isTrue);
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

    testWidgets('Cancel', (WidgetTester tester) async {
      final FocusNode close = await open(tester, _client());
      nodeOf(tester, 'first-start-cancel', Text).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _settle(tester);
      expect(find.byKey(const Key('start-projects')), findsOneWidget);
      expect(close.hasFocus, isFalse);
      expect(nodeOf(tester, 'start-new-project', Text).hasFocus, isTrue);
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

    testWidgets('Start, refused by the background service', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = _client()
        ..sandboxStartFailure = const Diagnostic(
          code: 'SANDBOX_001',
          severity: Severity.error,
          why: 'no sandbox',
        );
      final FocusNode close = await open(tester, client);
      expect(nodeOf(tester, 'first-start-start', Text).hasFocus, isTrue);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _settle(tester);
      expect(client.savedChoices, hasLength(1));
      expect(find.byKey(const Key('start-projects')), findsOneWidget);
      expect(close.hasFocus, isFalse);
      expect(nodeOf(tester, 'start-new-project', Text).hasFocus, isTrue);
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

    testWidgets('Set up, and back', (WidgetTester tester) async {
      final FocusNode close = await open(tester, _client());
      final ProviderContainer container = ProviderScope.containerOf(
        tester.element(find.byType(StartScreen)),
      );
      container
          .read(firstStartProvider.notifier)
          .show(freshPath, freshProposal());
      await _settle(tester);
      nodeOf(tester, 'agent-setup-link-opencode', Text).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _settle(tester);
      expect(find.byKey(const Key('agent-setup')), findsOneWidget);
      expect(close.hasFocus, isFalse);
      expect(
        FocusManager.instance.primaryFocus?.debugLabel,
        'start-projects-page',
      );
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

    // Mutation proof: without listening to the connection "Cancel" keeps it.
    testWidgets('without a connection it waits on Cancel, and goes on to the '
        'action once it is back', (WidgetTester tester) async {
      await pumpApp(
        tester,
        client: _client(),
        startWindow: true,
        overrides: [
          nowProvider.overrideWith(() => FixedNow(_now)),
          linkLiveProvider.overrideWith((Ref ref) => ref.watch(_link)),
        ],
      );
      await _settle(tester);
      final ProviderContainer container = ProviderScope.containerOf(
        tester.element(find.byType(StartScreen)),
      );
      container.read(_link.notifier).set(live: false);
      container
          .read(firstStartProvider.notifier)
          .show(freshPath, freshProposal());
      await _settle(tester);
      expect(nodeOf(tester, 'first-start-cancel', Text).hasFocus, isTrue);
      container.read(_link.notifier).set(live: true);
      await _settle(tester);
      expect(
        FocusManager.instance.primaryFocus?.debugLabel,
        'first-start-action',
      );
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

    // Mutation proof: without `canRequestFocus` in `_focusMoved` the focus
    // lands on "Close".
    testWidgets('a button that stays and only goes off', (
      WidgetTester tester,
    ) async {
      await _pump(tester, _client());
      final FocusNode close = nodeOf(tester, 'window-close', HGlyphIcon);
      final FocusNode other = FocusNode(debugLabel: 'other');
      final ValueNotifier<bool> on = ValueNotifier<bool>(true);
      addTearDown(other.dispose);
      addTearDown(on.dispose);
      final OverlayEntry entry = OverlayEntry(
        builder: (BuildContext context) => Align(
          child: ValueListenableBuilder<bool>(
            valueListenable: on,
            builder: (BuildContext context, bool on, Widget? _) => HButton(
              focusNode: other,
              onPressed: on ? () {} : null,
              child: const Text('other'),
            ),
          ),
        ),
      );
      Overlay.of(tester.element(find.byType(StartScreen))).insert(entry);
      await tester.pump();
      close.requestFocus();
      await tester.pump();
      other.requestFocus();
      await tester.pump();
      expect(other.hasPrimaryFocus, isTrue);
      on.value = false;
      await _settle(tester);
      expect(other.context?.mounted, isTrue);
      expect(close.hasFocus, isFalse);
      entry.remove();
      entry.dispose();
      await tester.pump();
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

    // Mutation proof: without `_focusMoved` the focus lands on "Close".
    testWidgets('any other control that goes away', (
      WidgetTester tester,
    ) async {
      await _pump(tester, _client());
      final FocusNode close = nodeOf(tester, 'window-close', HGlyphIcon);
      final FocusNode other = FocusNode(debugLabel: 'other');
      addTearDown(other.dispose);
      final OverlayEntry entry = OverlayEntry(
        builder: (BuildContext context) =>
            Focus(focusNode: other, child: const SizedBox()),
      );
      Overlay.of(tester.element(find.byType(StartScreen))).insert(entry);
      await tester.pump();
      close.requestFocus();
      await tester.pump();
      other.requestFocus();
      await tester.pump();
      expect(other.hasPrimaryFocus, isTrue);
      entry.remove();
      entry.dispose();
      await tester.pump();
      await tester.pump();
      expect(close.hasFocus, isFalse);
      // Wer hingeht, bekommt ihn weiter.
      close.requestFocus();
      await tester.pump();
      expect(close.hasFocus, isTrue);
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));
  });

  testWidgets('a folder the register knows starts without the screen and '
      'saves nothing', (WidgetTester tester) async {
    final FakeDaemonClient client = _client();
    await _pump(tester, client, folder: '/home/dev/api');
    await _openNew(tester);

    expect(find.byKey(const Key('first-start')), findsNothing);
    expect(client.savedChoices, isEmpty);
    expect(client.startProjectIds, <String?>['p-api']);
    expect(find.byType(ShellScreen), findsOneWidget);
  });

  testWidgets('the field Isolation is the three level cards; a level that '
      'is not available stands with its reason, and tapping it asks nothing', (
    WidgetTester tester,
  ) async {
    // Mutationsbeweis: `choosable` in `_IsolationRow` aus allen Optionen
    // statt aus den verfügbaren gebaut lässt den Tipp auf „Own kernel"
    // fragen, und der Test ist rot.
    final FakeDaemonClient client = _client()
      ..sandboxBackendList = const SandboxBackendList(
        minIsolation: IsolationLevel.policy,
        autoBackend: DoctorCheckId.sandboxTool,
        backends: <SandboxBackendInfo>[
          SandboxBackendInfo(
            name: DoctorCheckId.sandboxTool,
            isolation: IsolationLevel.namespaces,
            available: true,
            selected: true,
          ),
          FakeSandboxBackends.kernelBackendUnavailable,
        ],
      );
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    expect(find.byKey(const Key('first-start-field-isolation')), findsOne);
    for (final String level in <String>['policy', 'namespaces', 'kernel']) {
      expect(find.byKey(Key('first-start-isolation-$level')), findsOne);
    }
    expect(
      find.descendant(
        of: find.byKey(const Key('first-start-isolation-kernel-state')),
        matching: find.text('Not on this computer'),
      ),
      findsOne,
    );
    expect(
      tester
          .widget<Text>(
            find.byKey(const Key('first-start-isolation-kernel-reason')),
          )
          .data,
      'Own kernel: prerequisite missing',
    );

    final int asked = client.proposalCalls.length;
    await tester.ensureVisible(
      find.byKey(const Key('first-start-isolation-kernel-sentence')),
    );
    await tester.pump();
    await tester.tap(
      find.byKey(const Key('first-start-isolation-kernel-sentence')),
      warnIfMissed: false,
    );
    await _settle(tester);
    expect(client.proposalCalls, hasLength(asked));
  });

  testWidgets('choosing Own kernel saves the floor and the backend of the '
      'level in the project choice', (WidgetTester tester) async {
    // Mutationsbeweis: Die Option „Own kernel" nur mit `sandbox.backend`
    // (ohne das Paar `sandbox.min_isolation`, im Daemon wie im Fake) lässt
    // die letzte Prüfung rot werden.
    final FakeDaemonClient client = _client()..proposalKernelAvailable = true;
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    final Finder kernel = find.byKey(
      const Key('first-start-isolation-kernel-sentence'),
    );
    await tester.ensureVisible(kernel);
    await tester.pump();
    await tester.tap(kernel);
    await _settle(tester);
    expect(
      client.proposalCalls.last.$3,
      containsAll(<ChoiceValue>[
        const ChoiceValue(
          'sandbox.backend',
          FakeSandboxBackends.kernelBackendName,
        ),
        const ChoiceValue('sandbox.min_isolation', 'kernel'),
      ]),
    );
    await tester.ensureVisible(find.byKey(const Key('first-start-start')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('first-start-start')));
    await _settle(tester);

    expect(client.savedChoices, hasLength(1));
    final List<ChoiceValue> saved = client.savedChoices.single.$3;
    expect(
      saved,
      contains(
        const ChoiceValue(
          'sandbox.backend',
          FakeSandboxBackends.kernelBackendName,
        ),
      ),
    );
    expect(
      saved,
      contains(const ChoiceValue('sandbox.min_isolation', 'kernel')),
    );
  });

  testWidgets('a minimum the company policy sets holds the weaker level back '
      'and names the company', (WidgetTester tester) async {
    // Mutationsbeweis: `writes` des Felds auf `SettingLevel.company`
    // gesetzt (das Minimum gälte als eigenes) lässt die Zeile mit der Ebene
    // verschwinden, und der Test ist rot.
    const Diagnostic below = Diagnostic(
      code: DiagnosticCodes.belowIsolationFloor,
      severity: Severity.blocking,
      why:
          'the backend of the system isolates at namespaces, below the floor '
          'kernel',
    );
    final FakeDaemonClient client = _client()
      ..proposalKernelAvailable = true
      ..proposalOuterFloor = IsolationLevel.kernel
      ..configValues = const ConfigValues(
        origins: <String, String>{'sandbox.min_isolation': 'policy'},
      )
      ..sandboxBackendList = const SandboxBackendList(
        minIsolation: IsolationLevel.kernel,
        autoBackend: DoctorCheckId.sandboxTool,
        backends: <SandboxBackendInfo>[
          SandboxBackendInfo(
            name: DoctorCheckId.sandboxTool,
            isolation: IsolationLevel.namespaces,
            selected: true,
            diagnostics: <Diagnostic>[below],
          ),
          SandboxBackendInfo(
            name: FakeSandboxBackends.kernelBackendName,
            isolation: IsolationLevel.kernel,
            available: true,
          ),
        ],
      );
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    expect(
      tester
          .widget<Text>(
            find.byKey(
              const Key('first-start-isolation-namespaces-minimum-source'),
            ),
          )
          .data,
      contains('Company (locked)'),
    );
    final int asked = client.proposalCalls.length;
    await tester.ensureVisible(
      find.byKey(const Key('first-start-isolation-namespaces-sentence')),
    );
    await tester.pump();
    await tester.tap(
      find.byKey(const Key('first-start-isolation-namespaces-sentence')),
      warnIfMissed: false,
    );
    await _settle(tester);
    expect(client.proposalCalls, hasLength(asked));
  });

  testWidgets('a minimum from the profile in the repository holds Namespaces '
      'back and names the profile', (WidgetTester tester) async {
    // Mutationsbeweis: `isolationMinimumSourceOfOrigin` mit `choice: true`
    // für `profile_project` lässt die Zeile mit der Herkunft fehlen.
    final FakeDaemonClient client = _client()
      ..proposalKernelAvailable = true
      ..proposalOuterFloor = IsolationLevel.kernel
      ..configValues = const ConfigValues(
        origins: <String, String>{'sandbox.min_isolation': 'profile_project'},
      );
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    final Finder namespaces = find.byKey(
      const Key('first-start-isolation-namespaces-sentence'),
    );
    await tester.ensureVisible(namespaces);
    await tester.pump();
    expect(
      find.descendant(
        of: find.byKey(const Key('first-start-isolation-namespaces-state')),
        matching: find.text('Below the minimum'),
      ),
      findsOne,
    );
    expect(
      tester
          .widget<Text>(
            find.byKey(
              const Key('first-start-isolation-namespaces-minimum-source'),
            ),
          )
          .data,
      contains('from the repository'),
    );
    final int asked = client.proposalCalls.length;
    await tester.tap(namespaces, warnIfMissed: false);
    await _settle(tester);
    expect(client.proposalCalls, hasLength(asked));
  });

  testWidgets('a value the company policy locks stands read-only with the '
      'policy as its reason', (WidgetTester tester) async {
    final FakeDaemonClient client = _client()
      ..proposalLocks = <String, String>{
        'ask_mode': '/etc/humanitl/policy.toml',
      };
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    expect(find.byKey(const Key('first-start-options-ask_mode')), findsNothing);
    expect(
      tester
          .widget<Text>(find.byKey(const Key('first-start-value-ask_mode')))
          .data,
      'ask in the app',
    );
    final Text locked = tester.widget<Text>(
      find.descendant(
        of: find.byKey(const Key('first-start-locked-ask_mode')),
        matching: find.byType(Text),
      ),
    );
    expect(locked.data, contains('/etc/humanitl/policy.toml'));
    // Ein ungesperrtes Feld daneben bleibt wählbar.
    expect(_segment(tester, 'folder_mode', 'Read only').enabled, isTrue);
  });

  testWidgets('Enter on an option chooses it and asks the daemon again; it '
      'does not start, and Start waits until the answer is there', (
    WidgetTester tester,
  ) async {
    // Mutationsbeweis: `asking` aus `FirstStart.canStart` entfernt färbt den
    // Test rot; „Start" wäre dann schon vor der Antwort an.
    final FakeDaemonClient client = _client();
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    final Completer<void> hold = Completer<void>();
    client.proposalHold = hold;
    final Finder codex = find.descendant(
      of: find.byKey(const Key('first-start-options-agent')),
      matching: find.text('Codex'),
    );
    Focus.of(tester.element(codex)).requestFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();

    expect(
      client.proposalCalls.last.$3,
      contains(const ChoiceValue('agent.adapter', 'codex')),
    );
    expect(_startEnabled(tester), isFalse);
    // Noch ein Enter, bevor der Daemon antwortet: nichts startet.
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    expect(client.savedChoices, isEmpty);
    expect(client.startProjectIds, isEmpty);

    client.proposalHold = null;
    hold.complete();
    await _settle(tester);
    expect(_startEnabled(tester), isTrue);
    expect(
      tester.widget<Text>(find.byKey(const Key('first-start-defaults'))).data,
      startsWith('Codex on this computer'),
    );
    expect(client.savedChoices, isEmpty);

    await tester.tap(find.byKey(const Key('first-start-start')));
    await _settle(tester);
    expect(
      client.savedChoices.single.$3,
      contains(const ChoiceValue('agent.adapter', 'codex')),
    );
  });

  testWidgets(
    '"Project settings…" on a recent project opens the screen for it, '
    'and Start saves by its id and starts it',
    (WidgetTester tester) async {
      final FakeDaemonClient client = _client();
      await _pump(tester, client);

      await tester.tap(find.byKey(const Key('start-choice-p-api')));
      await _settle(tester);
      expect(find.byKey(const Key('first-start')), findsOneWidget);
      expect(client.proposalCalls.single.$2, 'p-api');

      await tester.tap(find.byKey(const Key('first-start-start')));
      await _settle(tester);
      expect(client.savedChoices.single.$1, 'p-api');
      expect(client.savedChoices.single.$2, isNull);
      expect(client.startProjectIds, <String?>['p-api']);
    },
  );

  testWidgets('cloud inference asks first; cancel starts nothing, confirm '
      'acknowledges, saves and starts', (WidgetTester tester) async {
    final FakeDaemonClient client = _client()
      ..proposalCloud = const CloudInference(
        agent: 'claude',
        provider: 'api.anthropic.com',
      );
    await _pump(tester, client);
    await _openNew(tester);

    await tester.tap(find.byKey(const Key('first-start-start')));
    await _settle(tester);
    expect(find.byKey(const Key('sandbox-cloud-confirm')), findsOneWidget);
    await tester.tap(find.byKey(const Key('sandbox-cloud-confirm-cancel')));
    await _settle(tester);
    expect(find.byKey(const Key('sandbox-cloud-confirm')), findsNothing);
    expect(client.savedChoices, isEmpty);

    await tester.tap(find.byKey(const Key('first-start-start')));
    await _settle(tester);
    await tester.tap(find.byKey(const Key('sandbox-cloud-confirm-yes')));
    await _settle(tester);
    expect(client.cloudAcknowledgements, <String>['claude api.anthropic.com']);
    expect(client.savedChoices, hasLength(1));
    expect(client.startProjectIds, <String?>['fake-project-1']);
  });

  testWidgets('a refused choice stays on the screen with the finding and '
      'starts nothing', (WidgetTester tester) async {
    final FakeDaemonClient client = _client()
      ..saveChoiceFailure = const Diagnostic(
        code: 'CONFIG_024',
        severity: Severity.error,
        why: 'the project choice lowers sandbox.min_isolation',
      );
    await _pump(tester, client);
    await _openNew(tester);
    await tester.tap(find.byKey(const Key('first-start-start')));
    await _settle(tester);

    expect(find.byType(StartScreen), findsOneWidget);
    expect(find.byKey(const Key('first-start')), findsOneWidget);
    expect(find.byKey(const Key('start-diagnostic-CONFIG_024')), findsOne);
    expect(client.startProjectIds, isEmpty);
  });

  testWidgets('Cancel leaves the screen; nothing is saved or started', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _client();
    await _pump(tester, client);
    await _openNew(tester);
    await tester.tap(find.byKey(const Key('first-start-cancel')));
    await _settle(tester);

    expect(find.byKey(const Key('first-start')), findsNothing);
    expect(find.byKey(const Key('start-new-project')), findsOneWidget);
    expect(client.savedChoices, isEmpty);
    expect(client.startProjectIds, isEmpty);
  });

  testWidgets('a daemon without the source field: both sources of the chosen '
      'agent stand with their state; the one without the program says why', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _client()..proposalSourceField = false;
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    String note(String source) => tester
        .widget<Text>(
          find.descendant(
            of: find.byKey(Key('first-start-source-$source')),
            matching: find.byType(Text),
          ),
        )
        .data!;
    expect(note('host'), 'Program on this computer');
    expect(note('depot'), startsWith('Installed in isolation: '));
    expect(note('depot'), contains('is not installed in isolation'));
  });

  testWidgets('the source is a field of its own: host and agent depot '
      'choosable as the daemon says, the one without the program with its '
      'reason, and no second note under the agent (#15)', (
    WidgetTester tester,
  ) async {
    // Mutationsbeweis: Stehen die Hinweise der Quellen wieder immer unter dem
    // Agenten (`sourceNotes` ignoriert), findet der Test
    // `first-start-source-host` und wird rot.
    final FakeDaemonClient client = _client();
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    final Finder row = find.byKey(const Key('first-start-field-agent_source'));
    expect(row, findsOneWidget);
    expect(
      find.descendant(of: row, matching: find.text('Source')),
      findsOneWidget,
    );
    expect(
      _segment(tester, 'agent_source', 'on this computer').enabled,
      isTrue,
    );
    expect(
      _segment(tester, 'agent_source', 'installed in isolation').enabled,
      isFalse,
    );
    final Text reason = tester.widget<Text>(
      find.descendant(
        of: find.byKey(const Key('first-start-reason-agent_source-depot')),
        matching: find.byType(Text),
      ),
    );
    expect(reason.data, contains('is not installed in isolation'));
    expect(find.byKey(const Key('first-start-source-host')), findsNothing);
    expect(find.byKey(const Key('first-start-source-depot')), findsNothing);
    // Die Zeile der Vorgaben nennt die Quelle beim Agenten, nicht doppelt.
    expect(
      tester.widget<Text>(find.byKey(const Key('first-start-defaults'))).data,
      isNot(contains('installed in isolation')),
    );
  });

  testWidgets('a company lock of the source stands read-only with the policy '
      'named (#15)', (WidgetTester tester) async {
    final FakeDaemonClient client = _client()
      ..proposalLocks = <String, String>{
        'agent_source': '/etc/humanitl/policy.toml',
      };
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    expect(
      find.byKey(const Key('first-start-options-agent_source')),
      findsNothing,
    );
    expect(
      tester
          .widget<Text>(find.byKey(const Key('first-start-value-agent_source')))
          .data,
      'installed in isolation',
    );
    final Text locked = tester.widget<Text>(
      find.descendant(
        of: find.byKey(const Key('first-start-locked-agent_source')),
        matching: find.byType(Text),
      ),
    );
    expect(locked.data, contains('/etc/humanitl/policy.toml'));
    // Der Agent daneben bleibt wählbar.
    expect(_segment(tester, 'agent', 'Codex').enabled, isTrue);
  });

  testWidgets('a failed proposal keeps the choice before it', (
    WidgetTester tester,
  ) async {
    // Mutationsbeweis: im Fehlerfall von `_ask` den Zustand der Frage statt
    // `failed` setzen färbt den Test rot; die abgelehnte Wahl Codex reiste
    // dann mit der nächsten Frage mit.
    final FakeDaemonClient client = _client();
    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);

    client.proposalFailure = const Diagnostic(
      code: 'CONFIG_024',
      severity: Severity.error,
      why: 'the partial choice does not hold',
    );
    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('first-start-options-agent')),
        matching: find.text('Codex'),
      ),
    );
    await _settle(tester);
    expect(find.byKey(const Key('start-diagnostic-CONFIG_024')), findsOne);
    expect(_segment(tester, 'agent', 'Claude Code').selected, isTrue);

    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('first-start-options-folder_mode')),
        matching: find.text('Read only'),
      ),
    );
    await _settle(tester);
    expect(
      client.proposalCalls.last.$3,
      isNot(contains(const ChoiceValue('agent.adapter', 'codex'))),
    );
    expect(
      client.proposalCalls.last.$3,
      contains(const ChoiceValue('sandbox.work_mode', 'ro')),
    );
  });

  testWidgets('Start while another start of the window runs keeps the screen, '
      'says so and saves nothing', (WidgetTester tester) async {
    // Mutationsbeweis: die Prüfung auf `busyPath` in `_saveAndStart`
    // entfernt färbt den Test rot; die Wahl wäre gespeichert und der
    // Bildschirm still geschlossen.
    final FakeDaemonClient client = _client();
    await _pump(tester, client);
    await _openNew(tester);
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(find.byType(StartScreen)),
    );

    unawaited(
      container
          .read(startLaunchProvider.notifier)
          .startKnown('p-api', '/home/dev/api'),
    );
    await container.read(firstStartProvider.notifier).start();

    expect(container.read(firstStartProvider)?.otherStartBusy, isTrue);
    expect(client.savedChoices, isEmpty);
    await _settle(tester);
  });

  testWidgets('without an installed agent the screen says so in one sentence, '
      'offers Set up an agent as the primary action and keeps Start off with '
      'the reason; Customize shows quiet rows (#189)', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _client()
      ..agentsStatus = AgentsStatus(agents: <AgentDepot>[freshOpencode()]);
    await _pump(tester, client);
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(find.byType(StartScreen)),
    );
    container
        .read(firstStartProvider.notifier)
        .show(freshPath, freshProposal());
    await _settle(tester);

    expect(find.byKey(const Key('first-start-no-agent')), findsOneWidget);
    expect(find.text('No agent is installed yet.'), findsOneWidget);
    expect(find.text('First start in this folder.'), findsOneWidget);
    expect(find.textContaining('Enter starts'), findsNothing);
    expect(find.byType(HDiagnosticCard), findsNothing);
    expect(find.byType(HBadge), findsNothing, reason: 'no code, no severity');
    expect(_startEnabled(tester), isFalse);
    final HoverLabel reason = tester.widget<HoverLabel>(
      find.byKey(const Key('first-start-start-reason')),
    );
    expect(reason.enabled, isTrue);
    expect(reason.label, 'No agent is installed yet.');
    final HButton setUp = tester.widget<HButton>(
      find.byKey(const Key('agent-setup-link-opencode')),
    );
    expect(setUp.variant, HButtonVariant.primary);
    expect(
      tester
          .widget<HButton>(find.byKey(const Key('first-start-start')))
          .variant,
      isNot(HButtonVariant.primary),
      reason: 'one primary action per screen',
    );
    expect(
      find.descendant(
        of: find.byKey(const Key('agent-setup-link-opencode')),
        matching: find.text('Set up an agent'),
      ),
      findsOneWidget,
    );

    await _customize(tester);
    final Finder row = find.byKey(
      const Key('first-start-reason-agent-opencode'),
    );
    expect(row, findsOneWidget);
    expect(
      find.descendant(
        of: row,
        matching: find.byWidgetPredicate(
          (Widget w) => w is HGlyphIcon && w.glyph == HGlyph.triangleAlert,
        ),
      ),
      findsNothing,
    );
    expect(
      find.descendant(of: row, matching: find.text('Set up')),
      findsOneWidget,
    );
    expect(find.textContaining('PATH', findRichText: true), findsNothing);
    final HoverLabel path = tester.widget<HoverLabel>(
      find.descendant(of: row, matching: find.byType(HoverLabel)),
    );
    expect(path.label, contains('PATH'));
    expect(
      find.byWidgetPredicate(
        (Widget w) => w is HGlyphIcon && w.glyph == HGlyph.triangleAlert,
      ),
      findsNothing,
      reason: 'not installed is never a warning line',
    );

    await tester.tap(find.byKey(const Key('agent-setup-link-opencode')).first);
    await _settle(tester);
    expect(find.byKey(const Key('agent-setup')), findsOneWidget);
    expect(find.byKey(const Key('agent-setup-panel-source')), findsOneWidget);
  });

  testWidgets('with another agent available the sentence names the chosen '
      'one, and Start keeps its name with the reason as tooltip (#189)', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = _client()
      ..agentsStatus = AgentsStatus(agents: <AgentDepot>[freshOpencode()]);
    await _pump(tester, client);
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(find.byType(StartScreen)),
    );
    container
        .read(firstStartProvider.notifier)
        .show(freshPath, freshProposal(claudeFound: true));
    await _settle(tester);

    const String sentence = 'OpenCode is not installed yet.';
    expect(find.text(sentence), findsOneWidget);
    expect(find.text('No agent is installed yet.'), findsNothing);
    expect(
      find.descendant(
        of: find.byKey(const Key('agent-setup-link-opencode')),
        matching: find.text('Set up OpenCode'),
      ),
      findsOneWidget,
    );
    expect(_startEnabled(tester), isFalse);
    expect(
      tester
          .widget<HoverLabel>(find.byKey(const Key('first-start-start-reason')))
          .label,
      sentence,
    );
    expect(
      tester
          .widget<Semantics>(find.byKey(const Key('first-start-start-tooltip')))
          .properties
          .tooltip,
      sentence,
    );
    expect(
      tester
          .widget<HButton>(find.byKey(const Key('first-start-start')))
          .semanticsLabel,
      isNull,
      reason: 'the button keeps its own name',
    );
  });

  testWidgets('with agent.command set, AGENT_001 means a wrong path and stays '
      'a diagnostic card (#189)', (WidgetTester tester) async {
    final FakeDaemonClient client = _client()
      ..agentsStatus = AgentsStatus(agents: <AgentDepot>[freshOpencode()])
      ..configValues = const ConfigValues(
        values: <String, Object?>{
          'agent': <String, Object?>{
            'command': <Object?>['/opt/tools/opencode'],
          },
        },
      );
    await _pump(tester, client);
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(find.byType(StartScreen)),
    );
    container
        .read(firstStartProvider.notifier)
        .show(freshPath, freshProposal());
    await _settle(tester);

    expect(find.byKey(const Key('start-diagnostic-AGENT_001')), findsOneWidget);
    expect(find.byKey(const Key('first-start-no-agent')), findsNothing);
  });

  testWidgets('only Claude Code installed and nothing started: the new folder '
      'proposes Claude Code as the only one installed (GitHub #200)', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..projects = <ProjectEntry>[]
      ..proposalMissingAgents = <String>{'codex', 'opencode'};
    final StartProposal proposal = await client.projectsProposal(
      path: '/home/dev/fresh',
    );
    final ProposalField agent = proposal.field('agent')!;
    expect(agent.value, 'claude');
    expect(agent.origin, 'only_installed');
    expect(
      proposal.choice,
      contains(const ChoiceValue('agent.adapter', 'claude')),
    );

    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);
    expect(
      tester
          .widget<Text>(
            find.descendant(
              of: find.byKey(const Key('first-start-agent-origin')),
              matching: find.byType(Text),
            ),
          )
          .data,
      'The only one installed',
    );
  });

  testWidgets('after a start with Codex the next new folder proposes Codex as '
      'last used, even beside an agent installed (GitHub #200)', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..proposalMissingAgents = <String>{'opencode'}
      ..projects = <ProjectEntry>[
        ProjectEntry(
          projectId: 'p-old',
          path: '/home/dev/old',
          displayName: 'old',
          lastStarted: _now.subtract(const Duration(days: 2)),
          lastAgent: 'claude',
          runs: 1,
        ),
        ProjectEntry(
          projectId: 'p-api',
          path: '/home/dev/api',
          displayName: 'api',
          lastStarted: _now.subtract(const Duration(hours: 2)),
          lastAgent: 'codex',
          runs: 3,
        ),
      ];
    final ProposalField agent = (await client.projectsProposal(
      path: '/home/dev/fresh',
    )).field('agent')!;
    expect(agent.value, 'codex');
    expect(agent.origin, 'last_used');

    // Nicht mehr installiert startet er nicht (GitHub #344).
    client.proposalMissingAgents = <String>{'codex', 'opencode'};
    expect(
      (await client.projectsProposal(path: '/home/dev/fresh'))
          .field('agent')!
          .value,
      'claude',
    );
    client.proposalMissingAgents = <String>{'opencode'};

    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);
    expect(
      tester
          .widget<Text>(
            find.descendant(
              of: find.byKey(const Key('first-start-agent-origin')),
              matching: find.byType(Text),
            ),
          )
          .data,
      'Last used',
    );
  });

  testWidgets('a chosen agent wins over the last start and the only one '
      'installed, and needs no note (GitHub #200)', (
    WidgetTester tester,
  ) async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..proposalMissingAgents = <String>{'opencode'}
      ..projects = <ProjectEntry>[
        ProjectEntry(
          projectId: 'p-api',
          path: '/home/dev/api',
          displayName: 'api',
          lastStarted: _now.subtract(const Duration(hours: 2)),
          lastAgent: 'claude',
          runs: 3,
        ),
      ];
    final ProposalField agent = (await client.projectsProposal(
      path: '/home/dev/fresh',
      values: const <ChoiceValue>[ChoiceValue('agent.adapter', 'codex')],
    )).field('agent')!;
    expect(agent.value, 'codex');
    expect(agent.origin, 'project-choice');

    await _pump(tester, client);
    await _openNew(tester);
    await _customize(tester);
    expect(find.byKey(const Key('first-start-agent-origin')), findsOneWidget);
    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('first-start-options-agent')),
        matching: find.text('Codex'),
      ),
    );
    await _settle(tester);
    expect(find.byKey(const Key('first-start-agent-origin')), findsNothing);
  });

  test('nothing installed and nothing started: the first agent of the '
      'registry with origin default, and a saved choice without an agent '
      'resolves too (GitHub #200)', () async {
    final FakeDaemonClient client = FakeDaemonClient()
      ..projects = <ProjectEntry>[]
      ..proposalMissingAgents = <String>{'claude', 'codex', 'opencode'};
    final ProposalField none = (await client.projectsProposal(
      path: '/home/dev/fresh',
    )).field('agent')!;
    expect(none.value, none.options.first.value);
    expect(none.value, isNotEmpty);
    expect(none.origin, 'default');

    client.proposalMissingAgents = <String>{'codex', 'opencode'};
    final ProjectEntry saved = await client.projectsSaveChoice(
      path: '/home/dev/saved',
      values: const <ChoiceValue>[ChoiceValue('hold.ask_mode', 'ui')],
    );
    final ProposalField agent = (await client.projectsProposal(
      projectId: saved.projectId,
    )).field('agent')!;
    expect(agent.value, 'claude');
    expect(agent.origin, 'only_installed');
  });
}
