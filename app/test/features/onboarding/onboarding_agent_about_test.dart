// Der Satz unter dem Namen eines Agenten steht in der Sprache der Oberfläche
// (GitHub #271).
//
// Mutationsbeweis: Zeigt die Kachel wieder `agent.about`, steht in der
// deutschen Oberfläche der englische Satz, und der erste Test ist rot.
library;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/features/onboarding/onboarding_flow.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../goldens/support/golden_variants.dart';
import 'onboarding_examples.dart';

final AppLocalizations _en = lookupAppLocalizations(const Locale('en'));
final AppLocalizations _de = lookupAppLocalizations(const Locale('de'));

/// The agents screen with one tile per entry of [agents]: id and the
/// sentence of the background service.
Future<void> _pump(
  WidgetTester tester,
  Map<String, String> agents,
  GoldenVariant variant,
) async {
  await tester.pumpWidget(
    goldenFrame(
      variant: variant,
      child: OnboardingFlow(
        view: OnboardingView(
          step: OnboardingStep.agents,
          isolation: isolationLinux,
          agents: <OnboardingAgent>[
            for (final MapEntry<String, String> agent in agents.entries)
              OnboardingAgent(
                id: agent.key,
                name: agent.key,
                presence: OnboardingAgentPresence.notInstalled,
                about: agent.value,
              ),
          ],
        ),
        callbacks: const OnboardingCallbacks(),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

String? _about(WidgetTester tester, String id) => tester
    .widget<Text>(find.byKey(ValueKey<String>('onboarding-agent-$id-about')))
    .data;

void main() {
  testWidgets('a known agent is described in the interface language', (
    WidgetTester tester,
  ) async {
    final Map<String, String> agents = FakeDaemonClient().onboardingAbout;
    await _pump(tester, agents, GoldenVariant.darkDe);
    for (final MapEntry<String, String> agent in agents.entries) {
      expect(_about(tester, agent.key), _de.agentAbout(agent.key));
      expect(_about(tester, agent.key), isNot(contains(agent.value)));
      // Englisch ist der Satz des Adapters, Wort für Wort.
      expect(_en.agentAbout(agent.key), agent.value);
    }
  });

  testWidgets('an agent this build does not know keeps the service sentence, '
      'marked outside English', (WidgetTester tester) async {
    const String sentence = 'A stand-in for the terminal.';
    const Map<String, String> agents = <String, String>{'sixth': sentence};
    await _pump(tester, agents, GoldenVariant.darkEn);
    expect(_about(tester, 'sixth'), sentence);
    await _pump(tester, agents, GoldenVariant.darkDe);
    expect(_about(tester, 'sixth'), _de.diagnosticUntranslated(sentence));
  });
}
