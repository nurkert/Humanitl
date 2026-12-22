// Die Fehlkarte der geführten Einrichtung spricht die Sprache der
// Oberfläche; der Satz des Hintergrunddienstes, der Englisch ist, steht erst
// hinter „Details" (GitHub #248, wie die Erstlauf-Strecke seit #238).
//
// Mutationsbeweis: in `install_failure.dart` statt `text.cause` wieder
// `finding.why` als sichtbaren Grund gesetzt, und der deutsche Test ist rot,
// weil der englische Satz vor „Details" steht. Zweiter Mutationsbeweis:
// `_Details` außerhalb von `more` direkt in die Karte gebaut, und der
// deutsche Test ist rot, weil Code und Fix vor „Details" stehen.

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ui/agents/install_programs_fix.dart';
import 'package:humanitl/core/ui/fix_control.dart';
import 'package:humanitl/features/start/widgets/setup/install_failure.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../goldens/support/golden_variants.dart';

const String _sentence = 'the checksum did not match (exit status 1)';

/// A failed install of OpenCode with [findings].
AgentMaintenance _failed(List<Diagnostic> findings) => AgentMaintenance(
  task: AgentRunTask.install,
  state: AgentRunState.failed,
  diagnostics: findings,
);

Future<void> _pump(
  WidgetTester tester,
  Diagnostic? finding, {
  VoidCallback? onRetry,
}) async {
  await tester.pumpWidget(
    goldenFrame(
      variant: GoldenVariant.lightDe,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: 640,
          child: InstallFailure(
            agent: 'opencode',
            agentName: 'OpenCode',
            run: _failed(<Diagnostic>[?finding]),
            onRetry: onRetry ?? () {},
          ),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

/// Every text the card shows right now.
Set<String> _texts(WidgetTester tester) => <String>{
  for (final Text text in tester.widgetList<Text>(find.byType(Text)))
    ?text.data,
};

Future<void> _openDetails(WidgetTester tester) async {
  await tester.tap(
    find.byKey(const ValueKey<String>('agent-setup-failure-details-toggle')),
  );
  await tester.pumpAndSettle();
}

const Diagnostic _agent011 = Diagnostic(
  code: 'AGENT_011',
  severity: Severity.error,
  why: _sentence,
  docsUrl: 'https://humanitl.de/docs/agents#install',
  fix: FixAction.copyCommand(command: 'humanitl doctor'),
);

void main() {
  final AppLocalizations de = lookupAppLocalizations(const Locale('de'));

  testWidgets('in German the card shows only German until Details, then '
      'the service sentence, code, documentation and fix', (
    WidgetTester tester,
  ) async {
    await _pump(tester, _agent011);

    expect(_texts(tester), <String>{
      de.agentSetupFailedInstall('OpenCode'),
      de.diagAGENT011Title,
      de.diagAGENT011Why,
      de.settingsAgentsFailed,
      de.isolationCardDetails,
      de.agentSetupRetry,
    });
    expect(find.textContaining('checksum'), findsNothing);
    expect(find.text('AGENT_011'), findsNothing);
    expect(find.byType(FixControl), findsNothing);

    await _openDetails(tester);

    expect(
      tester
          .widget<Text>(
            find.byKey(const ValueKey<String>('agent-setup-failure-details')),
          )
          .data,
      de.diagnosticUntranslated(_sentence),
    );
    expect(find.text('AGENT_011'), findsOneWidget);
    expect(
      find.text('https://humanitl.de/docs/agents#install'),
      findsOneWidget,
    );
    expect(find.byType(FixControl), findsOneWidget);
    expect(
      find.byKey(const ValueKey<String>('agent-setup-failure-details-toggle')),
      findsOneWidget,
      reason: 'one Details, no second toggle',
    );
  });

  testWidgets('an unknown code shows a German title and keeps the service '
      'words behind Details', (WidgetTester tester) async {
    await _pump(
      tester,
      const Diagnostic(
        code: 'NEWER_999',
        severity: Severity.error,
        title: 'Newer finding',
        why: 'something newer broke',
      ),
    );

    expect(_texts(tester), <String>{
      de.agentSetupFailedInstall('OpenCode'),
      de.onboardingReasonUnknownTitle,
      de.onboardingReasonUnknownWhy,
      de.settingsAgentsFailed,
      de.isolationCardDetails,
      de.agentSetupRetry,
    });

    await _openDetails(tester);

    expect(
      tester
          .widget<Text>(
            find.byKey(const ValueKey<String>('agent-setup-failure-details')),
          )
          .data,
      de.diagnosticUntranslated('Newer finding: something newer broke'),
    );
    expect(find.text('NEWER_999'), findsOneWidget);
  });

  testWidgets('a fix that repeats the failed install stays out of Details', (
    WidgetTester tester,
  ) async {
    await _pump(
      tester,
      const Diagnostic(
        code: 'AGENT_011',
        severity: Severity.error,
        why: _sentence,
        fix: FixAction.copyCommand(command: 'humanitl agents install opencode'),
      ),
    );
    await _openDetails(tester);

    expect(find.byKey(const Key('agent-setup-failure-detail')), findsOneWidget);
    expect(find.byType(FixControl), findsNothing);
  });

  // GitHub #307: ein zu altes Node.js. Beide Versionen und der eine nächste
  // Schritt stehen in der Sprache der Oberfläche vor „Details".
  // Mutationsbeweise: `nodeTooOldCode` aus `installStepFix` entfernt, oder
  // `nodeVersions` immer null, und dieser Test ist rot.
  testWidgets('a Node.js that is too old shows both versions and one step', (
    WidgetTester tester,
  ) async {
    const String why =
        'pi 1.11.0 needs Node.js 22.19 or newer, and this computer has '
        '20.19.2 (/usr/bin/node). pi cannot start like this, so nothing was '
        'installed. Next step: something.';
    const String command = 'humanitl agents install pi --version 1.9.0';
    const String page = 'https://nodejs.org/en/download';
    for (final (FixAction fix, String shown, String sentence)
        in <(FixAction, String, String)>[
          (
            const FixAction.copyCommand(command: command),
            command,
            de.agentInstallNodeOlder,
          ),
          (const FixAction.openUrl(url: page), page, de.agentInstallNodeNewer),
        ]) {
      await _pump(
        tester,
        Diagnostic(
          code: 'AGENT_024',
          severity: Severity.error,
          why: why,
          fix: fix,
        ),
      );
      expect(find.text(de.diagAGENT024Title), findsOneWidget);
      expect(
        tester
            .widget<Text>(
              find.byKey(const ValueKey<String>('agent-setup-failure-node')),
            )
            .data,
        'Braucht Node.js 22.19 oder neuer. Dieser Rechner hat 20.19.2.',
      );
      expect(find.text(sentence), findsOneWidget);
      expect(find.text(shown), findsOneWidget);
      expect(find.byType(FixControl), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    }
  });

  // Ohne jedes Node.js ist dieselbe Seite der nächste Schritt.
  // Mutationsbeweis: `nodeMissingCode` aus `installStepFix` entfernt, und
  // dieser Test ist rot.
  testWidgets('a missing Node.js shows where to get one', (
    WidgetTester tester,
  ) async {
    const String page = 'https://nodejs.org/en/download';
    await _pump(
      tester,
      const Diagnostic(
        code: 'AGENT_006',
        severity: Severity.blocking,
        why: 'a session finds no Node.js on this computer',
        fix: FixAction.openUrl(url: page),
      ),
    );
    expect(find.text(de.agentInstallNodeMissing), findsOneWidget);
    expect(find.text(page), findsOneWidget);
    expect(find.byType(FixControl), findsOneWidget);
  });

  test('only plain version numbers are taken from the sentence', () {
    Diagnostic said(String why, {String code = 'AGENT_024'}) =>
        Diagnostic(code: code, severity: Severity.error, why: why);
    const String there = 'and this computer has 20.19.2 (/usr/bin/node).';
    expect(nodeVersions(said('x needs Node.js 18 or newer, $there')), (
      needed: '18',
      found: '20.19.2',
    ));
    expect(
      nodeVersions(said('x needs Node.js 20, or 22 or newer, $there')),
      isNull,
    );
    expect(nodeVersions(said('something else')), isNull);
    expect(
      nodeVersions(
        said('x needs Node.js 18 or newer, $there', code: 'AGENT_011'),
      ),
      isNull,
    );
  });

  // GitHub #267: der Befehl für fehlende Programme (AGENT_021) steht vor
  // „Details", unter dem Grund, und hinter „Details" nicht ein zweites Mal.
  // Mutationsbeweis: den Block `if (programs != null)` in
  // `install_failure.dart` entfernt, und dieser Test ist rot; `programs ==
  // null` aus `offerFix` entfernt, und er ist rot, weil der Befehl hinter
  // „Details" ein zweites Mal steht.
  testWidgets('missing programs show their install command before Details', (
    WidgetTester tester,
  ) async {
    const String command = 'sudo apt install npm nodejs';
    await _pump(
      tester,
      const Diagnostic(
        code: 'AGENT_021',
        severity: Severity.error,
        why:
            'the install of OpenCode needs programs of this computer that '
            'are missing: npm, node',
        fix: FixAction.copyCommand(command: command),
      ),
    );

    expect(
      tester
          .widget<Text>(
            find.byKey(const ValueKey<String>('agent-setup-failure-programs')),
          )
          .data,
      de.agentInstallProgramsFix,
    );
    expect(find.byType(FixControl), findsOneWidget);
    expect(find.text(command), findsOneWidget);
    expect(
      find.byKey(const ValueKey<String>('agent-setup-failure-programs-copy')),
      findsOneWidget,
    );
    expect(find.text('AGENT_021'), findsNothing, reason: 'no code in sight');

    await _openDetails(tester);

    expect(find.text('AGENT_021'), findsOneWidget);
    expect(find.byType(FixControl), findsOneWidget, reason: 'not twice');
    expect(find.text(command), findsOneWidget);
  });

  testWidgets('missing programs without a command show no command', (
    WidgetTester tester,
  ) async {
    await _pump(
      tester,
      const Diagnostic(
        code: 'AGENT_021',
        severity: Severity.error,
        why:
            'the install of OpenCode needs programs of this computer that '
            'are missing: npm, node',
      ),
    );

    expect(
      find.byKey(const ValueKey<String>('agent-setup-failure-programs')),
      findsNothing,
    );
    expect(find.byType(FixControl), findsNothing);
  });

  testWidgets('opening Details leaves the focus on Try again, and Enter '
      'retries', (WidgetTester tester) async {
    int retries = 0;
    await _pump(tester, _agent011, onRetry: () => retries++);
    await _openDetails(tester);

    final FocusNode? focus = FocusManager.instance.primaryFocus;
    expect(focus, isNotNull);
    expect(
      find.ancestor(
        of: find.byWidgetPredicate(
          (Widget w) => w is Focus && w.focusNode == focus,
        ),
        matching: find.byKey(const Key('agent-setup-retry')),
      ),
      findsOneWidget,
      reason: 'the focus stays on Try again',
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(retries, 1);
  });

  testWidgets('a run without a finding shows no reason and no Details', (
    WidgetTester tester,
  ) async {
    await _pump(tester, null);

    expect(find.byKey(const Key('agent-setup-failure-cause')), findsNothing);
    expect(
      find.byKey(const ValueKey<String>('agent-setup-failure-details-toggle')),
      findsNothing,
    );
    expect(_texts(tester), <String>{
      de.agentSetupFailedInstall('OpenCode'),
      de.settingsAgentsFailed,
      de.agentSetupRetry,
    });
  });
}
