// GitHub #289: Eine `ok`-Zeile mit einem Hinweis (Schwere `info`, seit
// #265) steht in der Liste des Doctors leise da: grüne Marke, kein Knopf
// für eine Abhilfe, keine Farbe einer Warnung, der Grund lesbar.
//
// Mutationsbeweis: Ohne die Weiche `check.isNotice` in `doctor_list.dart`
// bekommt die Hinweiszeile wieder den Kopierknopf ihrer Abhilfe und keinen
// Titel; der zweite bis fünfte Test werden rot. Ohne die Prüfung des
// Status in `DoctorCheck.isNotice` wird der erste rot, ohne den neutralen
// Titel für unbekannte Codes der fünfte.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/fix_control.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/features/setup/providers/setup_provider.dart';
import 'package:humanitl/features/setup/widgets/doctor_list.dart';
import 'package:humanitl/features/setup/widgets/setup_check_row.dart';
import 'package:humanitl/l10n/l10n.dart';

/// What the daemon writes as the cause of the notice, in English.
const String _sentence =
    'installing OpenCode in isolation needs programs of this computer that '
    'are missing: npm; no sandbox was started';

/// The line `agent_install` for an agent nobody chose: `ok`, with the
/// finding of `AGENT_021` turned into a notice, and its install command still
/// on it.
const DoctorCheck _notice = DoctorCheck(
  id: DoctorCheckId.agentInstall,
  status: DoctorStatus.ok,
  evidence: 'npm missing for installing OpenCode in isolation',
  diagnostic: Diagnostic(
    code: 'AGENT_021',
    severity: Severity.info,
    why: _sentence,
    fix: FixAction.copyCommand(command: 'sudo apt install npm'),
  ),
);

/// The same line for the chosen agent: a warning, and the command is the
/// way out.
final DoctorCheck _warning = _notice.copyWith(
  status: DoctorStatus.warn,
  diagnostic: _notice.diagnostic!.copyWith(severity: Severity.warning),
);

Future<AppLocalizations> _pump(
  WidgetTester tester,
  List<DoctorCheck> checks, {
  Locale locale = const Locale('en'),
}) async {
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        daemonClientProvider.overrideWithValue(FakeDaemonClient.empty()),
      ],
      child: WidgetsApp(
        color: HColors.bg0,
        locale: locale,
        localizationsDelegates: <LocalizationsDelegate<Object?>>[
          ...AppLocalizations.localizationsDelegates,
          ...hLocalizationsDelegates,
        ],
        supportedLocales: AppLocalizations.supportedLocales,
        builder: (BuildContext context, Widget? _) => HTheme(
          tokens: HTokens.dark,
          child: Overlay(
            initialEntries: <OverlayEntry>[
              OverlayEntry(
                builder: (BuildContext context) => Align(
                  alignment: Alignment.topLeft,
                  child: SizedBox(
                    width: 720,
                    child: DoctorList(checks: checks),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return lookupAppLocalizations(locale);
}

void main() {
  test('a notice is an ok line with an info finding, nothing else', () {
    expect(_notice.isNotice, isTrue);
    expect(_warning.isNotice, isFalse);
    expect(
      _notice.copyWith(diagnostic: null).isNotice,
      isFalse,
      reason: 'an ok line without a finding has nothing to say',
    );
    expect(
      _notice.copyWith(status: DoctorStatus.unknown).isNotice,
      isFalse,
      reason: 'a status this build cannot read is never quiet',
    );
  });

  testWidgets('an ok line with a notice offers no fix and keeps its mark', (
    WidgetTester tester,
  ) async {
    final AppLocalizations l10n = await _pump(tester, <DoctorCheck>[_notice]);

    expect(find.byType(FixControl), findsNothing);
    expect(find.byKey(const Key('doctor-fix-agent_install')), findsNothing);
    expect(find.text('sudo apt install npm'), findsNothing);

    final SetupMark mark = tester.widget(find.byType(SetupMark));
    expect(mark.state, SetupCheckState.ok);

    // Der Grund: der Titel des Codes in der Sprache der Oberfläche, in der
    // Farbe gewöhnlichen Nebentexts, nie in der einer Warnung.
    final Text title = tester.widget(
      find.byKey(const Key('doctor-notice-agent_install')),
    );
    expect(title.data, l10n.diagAGENT021Title);
    final Color? colour = title.style?.color;
    expect(colour, HTokens.dark.colors.fg1);
    expect(colour, isNot(HTokens.dark.colors.warningText));
    expect(find.text(_notice.evidence), findsOneWidget);
  });

  testWidgets('the daemon sentence of a notice opens behind Details', (
    WidgetTester tester,
  ) async {
    await _pump(tester, <DoctorCheck>[_notice]);
    expect(find.text(_sentence), findsNothing);

    await tester.tap(
      find.byKey(
        const ValueKey<String>('doctor-notice-agent_install-details-toggle'),
      ),
    );
    await tester.pumpAndSettle();

    final Text opened = tester.widget(
      find.byKey(const ValueKey<String>('doctor-notice-agent_install-details')),
    );
    expect(opened.data, _sentence);
  });

  testWidgets('in German the notice title is German', (
    WidgetTester tester,
  ) async {
    final AppLocalizations de = await _pump(tester, <DoctorCheck>[
      _notice,
    ], locale: const Locale('de'));
    expect(find.text(de.diagAGENT021Title), findsOneWidget);
    expect(find.byType(FixControl), findsNothing);
  });

  testWidgets('a notice with an unknown code gets a neutral title', (
    WidgetTester tester,
  ) async {
    final DoctorCheck newer = _notice.copyWith(
      diagnostic: _notice.diagnostic!.copyWith(
        code: 'AGENT_999',
        title: 'Something newer',
      ),
    );
    final AppLocalizations l10n = await _pump(tester, <DoctorCheck>[newer]);

    final Text title = tester.widget(
      find.byKey(const Key('doctor-notice-agent_install')),
    );
    expect(title.data, l10n.doctorNoticeUnknownTitle);
    expect(find.text(l10n.onboardingReasonUnknownTitle), findsNothing);
    expect(find.byType(FixControl), findsNothing);

    // Die Worte des Dienstes warten hinter „Details".
    await tester.tap(
      find.byKey(
        const ValueKey<String>('doctor-notice-agent_install-details-toggle'),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.textContaining('Something newer'), findsOneWidget);
  });

  // Die Gegenprobe: dieselbe Zeile als Warnung behält ihren Knopf und
  // bekommt keinen Hinweis.
  testWidgets('a warning line keeps its fix and shows no notice', (
    WidgetTester tester,
  ) async {
    await _pump(tester, <DoctorCheck>[_warning]);

    expect(find.byType(FixControl), findsOneWidget);
    expect(find.byKey(const Key('doctor-notice-agent_install')), findsNothing);
    final SetupMark mark = tester.widget(find.byType(SetupMark));
    expect(mark.state, SetupCheckState.warn);
  });
}
