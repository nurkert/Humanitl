// Die drei Karten der Isolationsstufen (GitHub #156) gegen Antworten von
// `SandboxBackends`, wie der Fake sie spielt: Linux ohne KVM, Linux mit KVM
// und macOS. Je drei Karten, die richtigen Zustandswörter, die Karte, die es
// hier nicht gibt, mit Grund und Fix; ein Minimum einer anderen Ebene hält
// die schwächeren Karten fest und nennt die Ebene.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/isolation_level_cards.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/l10n/l10n.dart';

/// Das Backend des Systems, mit dem Namen seiner Zeile in `doctor`.
const String _system = DoctorCheckId.sandboxTool;

/// Ein erfundenes zweites Backend derselben Stufe: Die Karten kennen keinen
/// Namen und zeigen, was der Dienst meldet.
const String _engine = 'engine';

/// Linux auf x86-64 ohne `/dev/kvm`: das Backend des Systems und die Engine
/// verfügbar, das VM-Backend mit `SANDBOX_045`.
const SandboxBackendList linuxWithoutKvm = SandboxBackendList(
  minIsolation: IsolationLevel.policy,
  autoBackend: _system,
  backends: <SandboxBackendInfo>[
    SandboxBackendInfo(
      name: _system,
      isolation: IsolationLevel.namespaces,
      available: true,
      selected: true,
    ),
    SandboxBackendInfo(
      name: _engine,
      isolation: IsolationLevel.namespaces,
      available: true,
    ),
    FakeSandboxBackends.kernelBackendUnavailable,
  ],
);

/// Linux auf x86-64 mit `/dev/kvm`: alles verfügbar.
const SandboxBackendList linuxWithKvm =
    FakeSandboxBackends.defaultSandboxBackends;

/// macOS: nur Seatbelt.
const SandboxBackendList macos = SandboxBackendList(
  minIsolation: IsolationLevel.policy,
  autoBackend: 'seatbelt',
  backends: <SandboxBackendInfo>[
    SandboxBackendInfo(
      name: 'seatbelt',
      isolation: IsolationLevel.policy,
      available: true,
      selected: true,
    ),
  ],
);

/// Die Untergrenze unter dem Backend des Systems, wie der Daemon sie meldet.
const Diagnostic belowFloor = Diagnostic(
  code: DiagnosticCodes.belowIsolationFloor,
  severity: Severity.blocking,
  why:
      'the backend of the system isolates at namespaces, below the floor '
      'kernel',
);

/// Linux mit KVM und dem Minimum `kernel`: die Namensräume darunter.
const SandboxBackendList kernelFloor = SandboxBackendList(
  minIsolation: IsolationLevel.kernel,
  autoBackend: _system,
  backends: <SandboxBackendInfo>[
    SandboxBackendInfo(
      name: _system,
      isolation: IsolationLevel.namespaces,
      selected: true,
      diagnostics: <Diagnostic>[belowFloor],
    ),
    SandboxBackendInfo(
      name: _engine,
      isolation: IsolationLevel.namespaces,
      diagnostics: <Diagnostic>[belowFloor],
    ),
    SandboxBackendInfo(
      name: FakeSandboxBackends.kernelBackendName,
      isolation: IsolationLevel.kernel,
      available: true,
    ),
  ],
);

Widget host(Widget child) => WidgetsApp(
  color: HColors.bg0,
  debugShowCheckedModeBanner: false,
  locale: const Locale('en'),
  localizationsDelegates: AppLocalizations.localizationsDelegates,
  supportedLocales: AppLocalizations.supportedLocales,
  onGenerateTitle: (BuildContext context) => 'cards',
  builder: (BuildContext context, Widget? _) => HTheme(
    tokens: HTokens.dark,
    child: Align(
      alignment: Alignment.topLeft,
      child: SizedBox(width: 640, child: SingleChildScrollView(child: child)),
    ),
  ),
);

/// Ob in der Karte [level] ein Zustandswort mit [text] steht.
Finder badge(String level, String id, String text) => find.descendant(
  of: find.byKey(ValueKey<String>('cards-$level-$id')),
  matching: find.text(text),
);

void main() {
  testWidgets('Linux without KVM: three cards, own kernel says why', (
    WidgetTester tester,
  ) async {
    await tester.pumpWidget(
      host(
        const IsolationLevelCards(
          keyPrefix: 'cards',
          list: linuxWithoutKvm,
          inUse: IsolationLevel.namespaces,
        ),
      ),
    );
    await tester.pumpAndSettle();

    for (final IsolationLevel level in IsolationLevel.values) {
      expect(find.byKey(ValueKey<String>('cards-${level.name}')), findsOne);
      expect(
        find.byKey(ValueKey<String>('cards-${level.name}-sentence')),
        findsOne,
      );
    }
    expect(badge('policy', 'state', 'Only on macOS'), findsOne);
    expect(badge('namespaces', 'in-use', 'In use'), findsOne);
    // „Verfügbar" neben „Im Einsatz" sagte dasselbe zweimal.
    expect(
      find.byKey(const ValueKey<String>('cards-namespaces-state')),
      findsNothing,
    );
    expect(badge('kernel', 'state', 'Not on this computer'), findsOne);
    expect(
      find.byKey(const ValueKey<String>('cards-namespaces-backends')),
      findsOne,
    );
    expect(find.text('$_system · $_engine'), findsOne);
    // Der Grund des VM-Backends kurz, aus der Überschrift des Befunds, mit
    // seinem Fix; der Satz des Daemons erst hinter „Details" (GitHub #232).
    final Text reason = tester.widget<Text>(
      find.byKey(const ValueKey<String>('cards-kernel-reason')),
    );
    expect(reason.data, 'Own kernel: prerequisite missing');
    expect(find.byKey(const ValueKey<String>('cards-kernel-fix')), findsOne);
    expect(
      find.byKey(const ValueKey<String>('cards-policy-reason')),
      findsNothing,
    );
  });

  testWidgets('Linux with KVM: every level of Linux is available', (
    WidgetTester tester,
  ) async {
    await tester.pumpWidget(
      host(const IsolationLevelCards(keyPrefix: 'cards', list: linuxWithKvm)),
    );
    await tester.pumpAndSettle();

    expect(badge('policy', 'state', 'Only on macOS'), findsOne);
    expect(badge('namespaces', 'state', 'Available'), findsOne);
    expect(badge('kernel', 'state', 'Available'), findsOne);
    expect(find.text(FakeSandboxBackends.kernelBackendName), findsOne);
    expect(
      find.byKey(const ValueKey<String>('cards-kernel-reason')),
      findsNothing,
    );
    // Ohne laufende Sitzung steht nirgends „In use".
    expect(find.text('In use'), findsNothing);
  });

  testWidgets('macOS: kernel policy is available and the minimum', (
    WidgetTester tester,
  ) async {
    await tester.pumpWidget(
      host(
        const IsolationLevelCards(
          keyPrefix: 'cards',
          list: macos,
          inUse: IsolationLevel.policy,
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(badge('policy', 'in-use', 'In use'), findsOne);
    expect(badge('policy', 'minimum', 'Minimum'), findsOne);
    expect(badge('namespaces', 'state', 'Only on Linux'), findsOne);
    expect(
      // Der Pfad bricht nicht nach seinen Schrägstrichen um (GitHub #232).
      badge(
        'kernel',
        'state',
        'Only on Linux on x86-64 with /\u2060dev/\u2060kvm',
      ),
      findsOne,
    );
    expect(find.text('seatbelt'), findsOne);
  });

  group('a minimum from another setting level', () {
    Future<List<IsolationLevel>> pumpAndTapAll(
      WidgetTester tester,
      IsolationMinimumSource source,
    ) async {
      final List<IsolationLevel> chosen = <IsolationLevel>[];
      await tester.pumpWidget(
        host(
          IsolationLevelCards(
            keyPrefix: 'cards',
            list: kernelFloor,
            selected: IsolationLevel.kernel,
            writes: SettingLevel.thisProject,
            minimumSource: source,
            onSelect: chosen.add,
          ),
        ),
      );
      await tester.pumpAndSettle();
      for (final IsolationLevel level in IsolationLevel.values) {
        await tester.tap(
          find.byKey(ValueKey<String>('cards-${level.name}-sentence')),
        );
        await tester.pump();
      }
      return chosen;
    }

    // Mutationsbeweis: `selectable` ohne `_heldByMinimum` lässt die
    // Namensräume unter dem Minimum der Firma wählen, und `chosen` enthält
    // sie; ohne die Zeile zum Minimum fehlt der Name der Ebene.
    testWidgets('holds the weaker cards back and names the level', (
      WidgetTester tester,
    ) async {
      final List<IsolationLevel> chosen = await pumpAndTapAll(
        tester,
        const IsolationMinimumSource(level: SettingLevel.company),
      );

      expect(chosen, <IsolationLevel>[IsolationLevel.kernel]);
      expect(badge('namespaces', 'state', 'Below the minimum'), findsOne);
      expect(badge('kernel', 'minimum', 'Minimum'), findsOne);
      final Text why = tester.widget<Text>(
        find.byKey(const ValueKey<String>('cards-namespaces-minimum-source')),
      );
      expect(why.data, contains('Company (locked)'));
      expect(why.data, contains('Own kernel'));
      // Die Kernel-Richtlinie gibt es unter Linux nicht; sie ist nie wählbar.
      expect(badge('policy', 'state', 'Only on macOS'), findsOne);
    });

    // Das Minimum, das die Fläche selbst geschrieben hat, ersetzt die Wahl:
    // Die schwächere Stufe bleibt wählbar.
    testWidgets('of this very level does not hold a card back', (
      WidgetTester tester,
    ) async {
      final List<IsolationLevel> chosen = await pumpAndTapAll(
        tester,
        const IsolationMinimumSource(
          level: SettingLevel.thisProject,
          choice: true,
        ),
      );

      expect(chosen, <IsolationLevel>[
        IsolationLevel.namespaces,
        IsolationLevel.kernel,
      ]);
      expect(
        find.byKey(const ValueKey<String>('cards-namespaces-minimum-source')),
        findsNothing,
      );
    });
  });

  testWidgets('a level the surface cannot write is not chosen', (
    WidgetTester tester,
  ) async {
    final List<IsolationLevel> chosen = <IsolationLevel>[];
    await tester.pumpWidget(
      host(
        IsolationLevelCards(
          keyPrefix: 'cards',
          list: linuxWithKvm,
          selected: IsolationLevel.namespaces,
          choosable: const <IsolationLevel>{IsolationLevel.namespaces},
          onSelect: chosen.add,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(
      find.byKey(const ValueKey<String>('cards-kernel-sentence')),
    );
    await tester.pump();
    expect(chosen, isEmpty);
  });

  // Mutationsbeweis: `_heldByMinimum` ohne den Blick auf
  // `IsolationMinimumSource.choice` behandelt das Profil im Repository wie
  // die eigene Wahl, die Namensräume werden wählbar, und der Test ist rot.
  testWidgets('a minimum from the profile in the repository holds the '
      'weaker card back and names it', (WidgetTester tester) async {
    final List<IsolationLevel> chosen = <IsolationLevel>[];
    await tester.pumpWidget(
      host(
        IsolationLevelCards(
          keyPrefix: 'cards',
          list: kernelFloor,
          selected: IsolationLevel.kernel,
          writes: SettingLevel.thisProject,
          minimumSource: const IsolationMinimumSource(
            level: SettingLevel.thisProject,
            mark: 'from the repository',
          ),
          onSelect: chosen.add,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(
      find.byKey(const ValueKey<String>('cards-namespaces-sentence')),
    );
    await tester.pump();

    expect(chosen, isEmpty);
    expect(badge('namespaces', 'state', 'Below the minimum'), findsOne);
    final Text why = tester.widget<Text>(
      find.byKey(const ValueKey<String>('cards-namespaces-minimum-source')),
    );
    expect(why.data, contains('This project · from the repository'));
  });

  // Mutationsbeweis: `refusal` in `IsolationCardFacts.of` übergangen lässt
  // die Karte „Available" sagen, ohne Grund, und der Test ist rot.
  testWidgets('a level the surface refuses although a backend could start '
      'says why in its quiet line', (WidgetTester tester) async {
    await tester.pumpWidget(
      host(
        IsolationLevelCards(
          keyPrefix: 'cards',
          list: linuxWithKvm,
          selected: IsolationLevel.kernel,
          writes: SettingLevel.thisProject,
          onSelect: (_) {},
          refusals: const <IsolationLevel, Diagnostic>{
            IsolationLevel.namespaces: belowFloor,
          },
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(badge('namespaces', 'state', 'Below the minimum'), findsOne);
    expect(
      tester
          .widget<Text>(
            find.byKey(const ValueKey<String>('cards-namespaces-reason')),
          )
          .data,
      contains('below the floor kernel'),
    );
    // Der Satz steht schon in der Zeile, er sagt, wer das Minimum setzt;
    // ein „Details" wiederholte ihn nur.
    expect(
      find.byKey(const ValueKey<String>('cards-namespaces-details-toggle')),
      findsNothing,
    );
  });

  // Die Karte, die hier nicht startet, sagt kurz warum; der ganze Satz des
  // Daemons steht erst nach „Details" da, an Ort und Stelle (GitHub #232).
  // Stünde der Satz schon zugeklappt im Baum oder gleich in der Grundzeile,
  // fände der erste Blick ihn, und der Test ist rot.
  testWidgets('the daemon sentence of an unavailable card waits behind '
      'Details', (WidgetTester tester) async {
    await tester.pumpWidget(
      host(
        const IsolationLevelCards(
          keyPrefix: 'cards',
          list: linuxWithoutKvm,
          inUse: IsolationLevel.namespaces,
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.textContaining('/dev/kvm'), findsNothing);
    expect(find.textContaining('Permission denied'), findsNothing);
    expect(
      find.byKey(const ValueKey<String>('cards-kernel-details')),
      findsNothing,
    );

    await tester.tap(
      find.byKey(const ValueKey<String>('cards-kernel-details-toggle')),
    );
    await tester.pumpAndSettle();

    final Text details = tester.widget<Text>(
      find.byKey(const ValueKey<String>('cards-kernel-details')),
    );
    expect(
      details.data,
      contains(FakeSandboxBackends.kernelPrerequisiteMissing.why),
    );
    // Der Knopf sagt jetzt, dass er wieder zuklappt, und tut es.
    expect(find.text('Hide details'), findsOne);
    await tester.tap(
      find.byKey(const ValueKey<String>('cards-kernel-details-toggle')),
    );
    await tester.pumpAndSettle();
    expect(find.textContaining('/dev/kvm'), findsNothing);
  });

  // GitHub #346: Ein Startversuch des ersten Laufs scheiterte. Die Karte
  // sagt es in einfachen Worten, nicht mit der Überschrift von SANDBOX_012
  // („Invalid launcher command line"), und die Zeile von bubblewrap steht
  // hinter „Details", auf Englisch wie auf Deutsch.
  for (final (String locale, String title) in <(String, String)>[
    ('en', 'A sandbox of this level did not start on this computer'),
    ('de', 'Eine Sandbox dieser Stufe ist auf diesem Rechner nicht gestartet'),
  ]) {
    testWidgets('a failed start check names itself plainly ($locale)', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(
        hostIn(
          Locale(locale),
          const IsolationLevelCards(keyPrefix: 'cards', list: startFailed),
        ),
      );
      await tester.pumpAndSettle();

      final Text reason = tester.widget<Text>(
        find.byKey(const ValueKey<String>('cards-namespaces-reason')),
      );
      expect(reason.data, title);
      expect(find.textContaining('launcher'), findsNothing);
      expect(find.textContaining('symlink destination'), findsNothing);

      await tester.tap(
        find.byKey(const ValueKey<String>('cards-namespaces-details-toggle')),
      );
      await tester.pumpAndSettle();
      final Text details = tester.widget<Text>(
        find.byKey(const ValueKey<String>('cards-namespaces-details')),
      );
      expect(details.data, contains("Can't mount on symlink destination"));
    });
  }

  // Eine Ursache mit eigenem Code behält ihren Satz (GitHub #343, #346).
  for (final (String locale, String title) in <(String, String)>[
    ('en', 'AppArmor blocks the sandbox'),
    ('de', 'AppArmor sperrt die Sandbox'),
  ]) {
    testWidgets('a start blocked by AppArmor says so ($locale)', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(
        hostIn(
          Locale(locale),
          const IsolationLevelCards(keyPrefix: 'cards', list: startBlocked),
        ),
      );
      await tester.pumpAndSettle();
      final Text reason = tester.widget<Text>(
        find.byKey(const ValueKey<String>('cards-namespaces-reason')),
      );
      expect(reason.data, title);
      expect(find.textContaining('RTM_NEWADDR'), findsNothing);
    });
  }
}

/// Wie [host], in der Sprache [locale].
Widget hostIn(Locale locale, Widget child) => WidgetsApp(
  color: HColors.bg0,
  debugShowCheckedModeBanner: false,
  locale: locale,
  localizationsDelegates: AppLocalizations.localizationsDelegates,
  supportedLocales: AppLocalizations.supportedLocales,
  onGenerateTitle: (BuildContext context) => 'cards',
  builder: (BuildContext context, Widget? _) => HTheme(
    tokens: HTokens.dark,
    child: Align(
      alignment: Alignment.topLeft,
      child: SizedBox(width: 640, child: SingleChildScrollView(child: child)),
    ),
  ),
);

/// Linux, auf dem die leere Sandbox des ersten Laufs nicht startete (GitHub
/// #346): der Befund, wie der Dienst ihn meldet.
const SandboxBackendList startFailed = SandboxBackendList(
  minIsolation: IsolationLevel.policy,
  autoBackend: _system,
  backends: <SandboxBackendInfo>[
    SandboxBackendInfo(
      name: _system,
      isolation: IsolationLevel.namespaces,
      selected: true,
      diagnostics: <Diagnostic>[
        Diagnostic(
          code: 'SANDBOX_060',
          severity: Severity.error,
          why:
              'an empty sandbox of this isolation level did not start on '
              'this computer; SANDBOX_012: the sandbox backend ended before '
              "starting the command: Can't mount on symlink destination "
              '/newroot/etc/ssl/certs/ca-certificates.crt',
        ),
      ],
    ),
    FakeSandboxBackends.kernelBackendUnavailable,
  ],
);

/// Ubuntu, dessen AppArmor die Sandbox sperrt (GitHub #343).
const SandboxBackendList startBlocked = SandboxBackendList(
  minIsolation: IsolationLevel.policy,
  autoBackend: _system,
  backends: <SandboxBackendInfo>[
    SandboxBackendInfo(
      name: _system,
      isolation: IsolationLevel.namespaces,
      selected: true,
      diagnostics: <Diagnostic>[
        Diagnostic(
          code: 'SANDBOX_058',
          severity: Severity.blocking,
          why:
              'no AppArmor profile that lets Humanitl start a sandbox is '
              'loaded; the sandbox backend said: Failed RTM_NEWADDR',
        ),
      ],
    ),
    FakeSandboxBackends.kernelBackendUnavailable,
  ],
);
