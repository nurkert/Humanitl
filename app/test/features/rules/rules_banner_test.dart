// Das Banner über der Regelliste in der Sprache der Oberfläche (#140): der
// Titel ist der ARB-Titel des Codes, nie der Registertitel des Daemons, und
// der englische Satz des Daemons steht in einer deutschen Oberfläche nur
// aufklappbar hinter dem Hinweis, dass er unübersetzt ist.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/core/ui/untranslated_wording.dart';
import 'package:humanitl/features/rules/providers/rules.dart';
import 'package:humanitl/features/rules/widgets/rules_banner.dart';
import 'package:humanitl/l10n/l10n.dart';

/// The register title of `RULES_001` in `codes.rs`, which is German.
const String _registerTitle = 'Regel-Datei ungültig';

/// What the daemon writes as the cause, in English.
const String _sentence = 'rules.yaml line 4: unknown field `hots`';

const Diagnostic _rules001 = Diagnostic(
  code: 'RULES_001',
  severity: Severity.error,
  title: _registerTitle,
  why: _sentence,
);

Future<void> _pump(
  WidgetTester tester,
  Locale locale,
  List<Diagnostic> found,
) async {
  final ProviderContainer container = ProviderContainer(
    overrides: [
      daemonClientProvider.overrideWithValue(FakeDaemonClient.empty()),
    ],
  );
  addTearDown(container.dispose);
  container.read(rulesBannerProvider.notifier).show(found);
  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: container,
      child: WidgetsApp(
        color: HColors.bg0,
        locale: locale,
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        builder: (BuildContext context, Widget? _) => HTheme(
          tokens: HTokens.dark,
          child: const Align(
            alignment: Alignment.topCenter,
            child: RulesBannerView(),
          ),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  for (final String language in <String>['en', 'de']) {
    testWidgets('RULES_001 carries its ARB title in $language', (
      WidgetTester tester,
    ) async {
      final AppLocalizations l10n = lookupAppLocalizations(Locale(language));
      await _pump(tester, Locale(language), <Diagnostic>[_rules001]);
      expect(find.text(l10n.diagRULES001Title), findsOneWidget);
      expect(find.textContaining(_registerTitle), findsNothing);
    });
  }

  testWidgets('in German the English sentence stands only behind the hint', (
    WidgetTester tester,
  ) async {
    final AppLocalizations de = lookupAppLocalizations(const Locale('de'));
    await _pump(tester, const Locale('de'), <Diagnostic>[_rules001]);
    expect(find.text(de.diagRULES001Why), findsOneWidget);
    expect(find.byType(UntranslatedWording), findsOneWidget);
    expect(find.text(de.diagnosticOriginalWording), findsOneWidget);
    // Der Satz des Daemons steht nur unter dem Hinweis, nirgends sonst.
    expect(find.textContaining(_sentence), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(UntranslatedWording),
        matching: find.textContaining(_sentence),
      ),
      findsOneWidget,
    );
  });

  testWidgets('in English the daemon sentence names the place', (
    WidgetTester tester,
  ) async {
    await _pump(tester, const Locale('en'), <Diagnostic>[_rules001]);
    expect(find.text(_sentence), findsOneWidget);
    expect(find.byType(UntranslatedWording), findsNothing);
  });

  testWidgets('a code this build does not know shows its code, never the '
      'register title', (WidgetTester tester) async {
    await _pump(tester, const Locale('de'), <Diagnostic>[
      const Diagnostic(
        code: 'RULES_999',
        severity: Severity.error,
        title: 'Neuer Befund',
        why: 'something new happened',
      ),
    ]);
    expect(find.text('RULES_999'), findsWidgets);
    expect(find.textContaining('Neuer Befund'), findsNothing);
    // Der Satz eines unbekannten Codes steht da, aber mit dem Hinweis davor.
    final AppLocalizations de = lookupAppLocalizations(const Locale('de'));
    expect(
      find.text(de.diagnosticUntranslated('something new happened')),
      findsOneWidget,
    );
  });
}
