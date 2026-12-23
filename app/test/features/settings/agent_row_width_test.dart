// The agent choice at the smallest window (HUM-515, HUM-517, GitHub #198).
//
// Since GitHub #198 the row of `agent.adapter` is a button with a menu over
// the choices of the daemon's catalog, named as the daemon names them. In
// the sheet of a window at its minimum size (`appMinimumLayoutSize`) the
// button must stay whole inside its row with the longest name of the
// catalog chosen, in English and German, with the typefaces of the
// application (`harness/layout_fonts.dart`). The button cuts a long name with
// an ellipsis at 200 pixels, so a seventh agent with a long name widens
// nothing. An overflow of the row is a Flutter error and fails the test by
// itself.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ui/ui_scale.dart';
import 'package:humanitl/features/settings/widgets/servers/server_picker.dart';

import '../../harness/layout_fonts.dart';
import '../../harness/settings_harness.dart';
import 'settings_overlay_test.dart' show everything, open;

void main() {
  setUpAll(loadLayoutFonts);

  final TargetPlatformVariant desktops = TargetPlatformVariant(<TargetPlatform>{
    TargetPlatform.linux,
    TargetPlatform.macOS,
  });

  for (final bool german in <bool>[false, true]) {
    final String language = german ? 'de' : 'en';

    testWidgets('at the minimum window size the agent choice with the '
        'longest name stays whole inside its row ($language)', (
      WidgetTester tester,
    ) async {
      final FakeDaemonClient client = everything();
      final SettingsCatalog catalog = await client.getSettingsCatalog(
        language: language,
      );
      final List<SettingsChoice> choices = catalog
          .entry(FormKeys.agentAdapter)!
          .choices;
      expect(choices, isNotEmpty);
      final SettingsChoice longest = choices.reduce(
        (SettingsChoice a, SettingsChoice b) =>
            a.title.length >= b.title.length ? a : b,
      );
      client.configValues = ConfigValues(
        values: <String, Object?>{
          ...client.configValues.values,
          'agent': <String, Object?>{'adapter': longest.value},
        },
        configPath: client.configValues.configPath,
      );
      await open(
        tester,
        client: client,
        german: german,
        size: appMinimumLayoutSize,
      );
      await showSettingsCategory(tester, SettingsCategory.agent);
      final Finder control = find.byKey(const Key('settings-agent'));
      await tester.ensureVisible(control);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);

      final ServerPicker picker = tester.widget<ServerPicker>(control);
      expect(
        picker.options.map((ServerPickerOption option) => option.value),
        choices.map((SettingsChoice choice) => choice.value),
      );
      expect(picker.value, longest.value);
      final Rect row = tester.getRect(
        find.byKey(
          const ValueKey<String>('setting-row-${FormKeys.agentAdapter}'),
        ),
      );
      final Rect button = tester.getRect(control);
      expect(
        button.left >= row.left - 0.5 && button.right <= row.right + 0.5,
        isTrue,
        reason: 'the choice leaves its row: $button in $row',
      );
      expect(
        find.descendant(of: control, matching: find.text(longest.title)),
        findsOneWidget,
      );
    }, variant: desktops);
  }
}
