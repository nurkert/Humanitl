// Der Schritt eines laufenden Installations- oder Updatelaufs in der Sprache
// der Oberfläche (GitHub #247). Der Daemon prüft, dass jeder Schritt, den er
// meldet, eine Zeile `agentRunStep…` in beiden ARB-Dateien hat
// (`run_step::tests::every_step_has_a_key_and_both_texts`); dieser Test
// schließt die Kette auf der Seite der App: Jede solche Zeile setzt
// `agentRunStepText` für ihren Schlüssel mit ihren Platzhaltern zusammen.
// Eine neue Zeile ohne Zweig in `agentRunStepText` ist hier rot.

import 'dart:convert';
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ui/agents/agent_run_step.dart';
import 'package:humanitl/l10n/l10n.dart';

Map<String, Object?> _arb(String name) =>
    jsonDecode(File('l10n/$name').readAsStringSync()) as Map<String, Object?>;

/// `agentRunStepCheckFiles` to `check_files`.
String _stepKey(String arbKey) => arbKey
    .substring('agentRunStep'.length)
    .replaceAllMapped(
      RegExp('[A-Z]'),
      (Match m) => '${m.start == 0 ? '' : '_'}${m[0]!.toLowerCase()}',
    );

/// The placeholders `{name}` of an ARB sentence.
Set<String> _placeholders(String text) => <String>{
  for (final Match m in RegExp(r'\{(\w+)\}').allMatches(text)) m[1]!,
};

void main() {
  final Map<String, Object?> en = _arb('app_en.arb');
  final List<String> stepKeys = en.keys
      .where((String key) => key.startsWith('agentRunStep'))
      .toList();

  test('the ARB names steps', () {
    expect(stepKeys, isNotEmpty);
  });

  for (final String locale in <String>['en', 'de']) {
    final AppLocalizations l10n = lookupAppLocalizations(Locale(locale));
    final Map<String, Object?> arb = _arb('app_$locale.arb');
    for (final String arbKey in stepKeys) {
      test('$locale: $arbKey is rendered for ${_stepKey(arbKey)}', () {
        final String sentence = arb[arbKey]! as String;
        final Set<String> names = _placeholders(sentence);
        final Map<String, String> values = <String, String>{
          for (final String name in names) name: 'v-$name',
        };
        String expected = sentence;
        for (final MapEntry<String, String> value in values.entries) {
          expected = expected.replaceAll('{${value.key}}', value.value);
        }
        expect(
          agentRunStepText(
            l10n,
            AgentRunStep(key: _stepKey(arbKey), values: values),
          ),
          expected,
        );
      });
    }
  }

  test('an unknown key or a missing value yields no sentence', () {
    final AppLocalizations l10n = lookupAppLocalizations(const Locale('de'));
    expect(
      agentRunStepText(
        l10n,
        const AgentRunStep(
          key: 'ask_mirror',
          values: <String, String>{'agent': 'pi'},
        ),
      ),
      isNull,
    );
    expect(
      agentRunStepText(
        l10n,
        const AgentRunStep(
          key: 'store_version',
          values: <String, String>{'agent': 'pi'},
        ),
      ),
      isNull,
    );
  });
}
