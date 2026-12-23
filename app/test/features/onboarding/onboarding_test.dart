// Die fünf Bildschirme der Erstlauf-Strecke (GitHub #190): je genau eine
// primäre Handlung, `Enter` löst sie aus, `Esc` geht zurück, der Fokus
// folgt der Lesereihenfolge, und auf Deutsch läuft in keiner Anordnung der
// Bühne etwas über (GitHub #274).
// Dazu die Fallstricke: eine Stufe, die hier nicht startet, ist nie gewählt,
// und reduzierte Bewegung steht still.

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ui/diagnostic_reason_text.dart';
import 'package:humanitl/core/ui/ui.dart';
import 'package:humanitl/features/onboarding/onboarding_flow.dart';
import 'package:humanitl/l10n/l10n.dart';

import '../../goldens/support/golden_variants.dart';
import '../../l10n/register_codes.dart';
import 'onboarding_examples.dart';

/// What the callbacks saw.
class _Calls {
  final List<String> log = <String>[];

  /// What a submitted sign-in completes with: handed over or not.
  bool submitTaken = true;

  OnboardingCallbacks get callbacks => OnboardingCallbacks(
    onSetUp: () => log.add('setUp'),
    onSkip: () => log.add('skip'),
    onBack: () => log.add('back'),
    onContinue: () => log.add('continue'),
    onChooseLevel: (IsolationLevel level) => log.add('level:${level.name}'),
    onUseAgent: (String agent, bool use) => log.add('use:$agent:$use'),
    onAgentSource: (String agent, OnboardingAgentSource source) =>
        log.add('source:$agent:${source.name}'),
    onRetry: (String agent) => log.add('retry:$agent'),
    onSkipAgent: (String agent) => log.add('skipAgent:$agent'),
    onSignInLater: (String agent) => log.add('later:$agent'),
    onSubmitSignIn: (String agent, String value) async {
      log.add('signIn:$agent:$value');
      return submitTaken;
    },
    onSignInAgain: (String agent) => log.add('signInAgain:$agent'),
    onOpenSignInPage: (String agent) => log.add('open:$agent'),
    onOpenFolder: () => log.add('openFolder'),
    onCopyCommand: (String command) => log.add('copy:$command'),
  );
}

/// The primary action each screen's `Enter` must reach.
String _primaryCall(OnboardingStep step) => switch (step) {
  OnboardingStep.welcome => 'setUp',
  OnboardingStep.ready => 'openFolder',
  _ => 'continue',
};

Future<_Calls> _pump(
  WidgetTester tester,
  OnboardingView view, {
  GoldenVariant variant = GoldenVariant.darkEn,
  Size size = const Size(1000, 700),
  bool reducedMotion = false,
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final _Calls calls = _Calls();
  await tester.pumpWidget(
    goldenFrame(
      variant: variant,
      child: Builder(
        builder: (BuildContext context) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(disableAnimations: reducedMotion),
          child: OnboardingFlow(view: view, callbacks: calls.callbacks),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return calls;
}

/// The state word of line [id] in the checklist of the last screen.
String? _readyState(WidgetTester tester, String id) => tester
    .widget<Text>(find.byKey(ValueKey<String>('onboarding-ready-$id-state')))
    .data;

int _primaries(WidgetTester tester) => tester
    .widgetList<HButton>(find.byType(HButton))
    .where((HButton b) => b.variant == HButtonVariant.primary)
    .length;

/// The rectangles of every focus stop, in the order `Tab` visits them,
/// starting from the frame's own focus, and the button or checkbox each
/// stop belongs to.
Future<(List<Rect>, Set<Element>)> _tabOrder(WidgetTester tester) async {
  final List<Rect> order = <Rect>[];
  final Set<Element> controls = <Element>{};
  for (int i = 0; i < 40; i++) {
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pump();
    final FocusNode node = FocusManager.instance.primaryFocus!;
    final Rect rect = node.rect;
    if (order.isNotEmpty && rect == order.first) {
      break;
    }
    order.add(rect);
    node.context?.visitAncestorElements((Element element) {
      if (element.widget is HButton || element.widget is HCheckbox) {
        controls.add(element);
        return false;
      }
      return true;
    });
  }
  return (order, controls);
}

/// Every button and checkbox that can be pressed.
Set<Element> _enabledControls(WidgetTester tester) => <Element>{
  for (final Element element in find.byType(HButton).evaluate())
    if ((element.widget as HButton).enabled) element,
  for (final Element element in find.byType(HCheckbox).evaluate())
    if ((element.widget as HCheckbox).enabled) element,
};

/// Whether [b] comes after [a] in reading order: below it, or on the same
/// line to its right.
bool _readsAfter(Rect a, Rect b) {
  final bool sameLine = b.top < a.bottom && a.top < b.bottom;
  return sameLine ? b.left >= a.right - 1 : b.top >= a.bottom - 1;
}

void main() {
  group('every screen', () {
    for (final MapEntry<String, OnboardingView> state in goldenStates.entries) {
      final OnboardingView view = state.value;

      testWidgets('${state.key}: exactly one primary action', (
        WidgetTester tester,
      ) async {
        await _pump(tester, view);
        expect(_primaries(tester), 1);
        expect(find.byKey(const Key('onboarding-primary')), findsOneWidget);
      });

      testWidgets('${state.key}: Enter triggers the primary action', (
        WidgetTester tester,
      ) async {
        final _Calls calls = await _pump(tester, view);
        // Ist eine offene Anmeldung dran, ist „Continue“ nicht gelb, und
        // `Enter` übergeht sie nicht (GitHub #274).
        final HButton button = tester.widget<HButton>(
          find.byKey(const Key('onboarding-primary')),
        );
        final bool enabled =
            button.enabled && button.variant == HButtonVariant.primary;
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        await tester.pump();
        // Eine abgeschaltete Handlung löst auch `Enter` nicht aus.
        expect(
          calls.log,
          enabled ? <String>[_primaryCall(view.step)] : isEmpty,
        );
      });

      testWidgets('${state.key}: Esc goes back', (WidgetTester tester) async {
        final _Calls calls = await _pump(tester, view);
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pump();
        expect(
          calls.log,
          view.step == OnboardingStep.welcome ? isEmpty : <String>['back'],
        );
      });

      testWidgets('${state.key}: focus follows the reading order', (
        WidgetTester tester,
      ) async {
        await _pump(tester, view);
        final (List<Rect> order, Set<Element> visited) = await _tabOrder(
          tester,
        );
        expect(order, isNotEmpty);
        // Kein Control, das sich drücken lässt, fehlt im Tab-Zyklus.
        expect(visited, containsAll(_enabledControls(tester)));
        final List<Rect> tiles = <Rect>[
          for (final OnboardingAgent agent in view.agents)
            if (find
                .byKey(ValueKey<String>('onboarding-agent-${agent.id}'))
                .evaluate()
                .isNotEmpty)
              tester.getRect(
                find.byKey(ValueKey<String>('onboarding-agent-${agent.id}')),
              ),
        ];
        int tileOf(Rect stop) =>
            tiles.indexWhere((Rect tile) => tile.contains(stop.center));
        for (int i = 1; i < order.length; i++) {
          // Von Kachel zu Kachel zählt die Folge der Agenten: Erst alles,
          // was zu einem gehört, dann der nächste (GitHub #274).
          final int before = tileOf(order[i - 1]);
          final int now = tileOf(order[i]);
          if (before >= 0 && now >= 0 && before != now) {
            expect(now, before + 1, reason: 'stop $i skips a tile in $order');
            continue;
          }
          expect(
            _readsAfter(order[i - 1], order[i]),
            isTrue,
            reason: 'stop $i ${order[i]} after ${order[i - 1]} in $order',
          );
        }
        // The primary action is a stop when it can be pressed; below the
        // welcome it is the last one, bottom right.
        final Finder primary = find.byKey(const Key('onboarding-primary'));
        if (tester.widget<HButton>(primary).enabled) {
          final Rect rect = tester.getRect(primary);
          if (view.step == OnboardingStep.welcome) {
            expect(order.where((Rect r) => r.overlaps(rect)), isNotEmpty);
          } else {
            expect(order.last.overlaps(rect), isTrue);
          }
        }
      });

      for (final Size size in const <Size>[
        Size(900, 640),
        Size(1000, 700),
        Size(1280, 800),
        Size(2560, 1440),
      ]) {
        testWidgets('${state.key}: German at ${size.width.toInt()}x'
            '${size.height.toInt()} does not overflow', (
          WidgetTester tester,
        ) async {
          await _pump(tester, view, variant: GoldenVariant.lightDe, size: size);
          expect(tester.takeException(), isNull);
        });
      }
    }
  });

  testWidgets('welcome: skip keeps the strict defaults', (
    WidgetTester tester,
  ) async {
    final _Calls calls = await _pump(tester, welcome);
    await tester.tap(find.byKey(const Key('onboarding-skip')));
    expect(calls.log, <String>['skip']);
  });

  testWidgets('a focused button takes Enter for itself', (
    WidgetTester tester,
  ) async {
    // Der erste Halt der letzten Seite ist „Kopieren": `Enter` drückt ihn,
    // nicht die primäre Handlung.
    final _Calls calls = await _pump(tester, ready);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    expect(calls.log, <String>['copy:humanitl claude']);
  });

  group('isolation', () {
    testWidgets('the recommended level is chosen and marked', (
      WidgetTester tester,
    ) async {
      await _pump(tester, isolationOnLinux);
      expect(
        find.byKey(const Key('onboarding-isolation-namespaces-recommended')),
        findsOneWidget,
      );
      expect(
        find.byKey(const Key('onboarding-isolation-kernel-recommended')),
        findsNothing,
      );
    });

    testWidgets('a level that cannot start is never chosen', (
      WidgetTester tester,
    ) async {
      // Der Hintergrunddienst schlüge die Stufe vor, die hier nicht startet:
      // Die Karte bleibt ungewählt, und es geht nicht weiter.
      final _Calls calls = await _pump(
        tester,
        OnboardingView(
          step: OnboardingStep.isolation,
          isolation: OnboardingIsolation(
            backends: linuxWithoutKernel,
            chosen: IsolationLevel.kernel,
          ),
        ),
      );
      final HButton primary = tester.widget<HButton>(
        find.byKey(const Key('onboarding-primary')),
      );
      expect(primary.enabled, isFalse);
      await tester.tap(find.byKey(const Key('onboarding-isolation-kernel')));
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(calls.log, isEmpty);
    });

    testWidgets('a level that cannot start is never recommended', (
      WidgetTester tester,
    ) async {
      await _pump(
        tester,
        OnboardingView(
          step: OnboardingStep.isolation,
          isolation: OnboardingIsolation(
            backends: linuxWithoutKernel,
            recommended: IsolationLevel.kernel,
            chosen: IsolationLevel.namespaces,
          ),
        ),
      );
      expect(
        find.byKey(const Key('onboarding-isolation-kernel-recommended')),
        findsNothing,
      );
    });

    // Auf Deutsch bei 1000×700 steht jedes Zustandswort ganz da: keine
    // Zeile über ihre Grenze, kein Wort breiter als sein Absatz, kein Badge
    // über den Rand seiner Karte (GitHub #232). Mutationsbeweis: die
    // Zustandswörter wieder in einer Zeile neben dem Namen, je auf eine
    // Zeile begrenzt, und „Nicht auf diesem Rechner" wird abgeschnitten, der
    // Test ist rot.
    for (final MapEntry<String, OnboardingView> state
        in <String, OnboardingView>{
          'linux': isolationOnLinux,
          'linux with kernel': isolationOnLinuxKernel,
          'macOS': isolationOnMacos,
        }.entries) {
      testWidgets('${state.key}: German at 1000x700 cuts no badge', (
        WidgetTester tester,
      ) async {
        await _pump(tester, state.value, variant: GoldenVariant.lightDe);
        final Finder badges = find.descendant(
          of: find.byKey(const Key('onboarding-isolation-cards')),
          matching: find.byType(HBadge),
        );
        expect(badges, findsAtLeastNWidgets(2));
        for (final Element badge in badges.evaluate()) {
          final String key = (badge.widget.key! as ValueKey<String>).value;
          final String level = key.split('-')[2];
          final Rect card = tester.getRect(
            find.byKey(ValueKey<String>('onboarding-isolation-$level')),
          );
          final Rect rect = tester.getRect(find.byWidget(badge.widget));
          expect(
            card.contains(rect.topLeft) && card.contains(rect.bottomRight),
            isTrue,
            reason: '$key $rect outside its card $card',
          );
          final RenderParagraph text = tester.renderObject<RenderParagraph>(
            find.descendant(
              of: find.byWidget(badge.widget),
              matching: find.byType(RichText),
            ),
          );
          // Mit `maxLines: null` ist das immer falsch; es hält eine
          // Rückkehr zur Grenze von einer Zeile fest, die das Wort hinter
          // ihr abschnitte. Ein Wort, breiter als sein Badge, fängt der
          // Vergleich der Breiten darunter.
          expect(text.didExceedMaxLines, isFalse, reason: '$key is cut');
          expect(
            text.getMinIntrinsicWidth(double.infinity),
            lessThanOrEqualTo(text.size.width + 0.01),
            reason: '$key has a word wider than its label',
          );
        }
      });
    }

    // Eine fokussierte Karte und ihr „Details" nehmen `Enter` selbst; der
    // Rahmen gäbe es sonst an „Weiter" (GitHub #232). Mutationsbeweis: die
    // eigenen `shortcuts` an Karte oder „Details" entfernt, und `Enter`
    // ruft „continue", der Test ist rot.
    testWidgets('Enter on a focused Details opens it and does not continue', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, isolationOnLinux);
      final Finder toggle = find.byKey(
        const ValueKey<String>('onboarding-isolation-kernel-details-toggle'),
      );
      Focus.of(
        tester.element(
          find.descendant(of: toggle, matching: find.byType(GestureDetector)),
        ),
      ).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
      expect(calls.log, isEmpty);
      expect(
        find.byKey(
          const ValueKey<String>('onboarding-isolation-kernel-details'),
        ),
        findsOneWidget,
      );
    });

    testWidgets('Enter on a focused card chooses it and does not continue', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, isolationOnLinuxKernel);
      Focus.of(
        tester.element(
          find
              .descendant(
                of: find.byKey(const Key('onboarding-isolation-namespaces')),
                matching: find.byType(GestureDetector),
              )
              .first,
        ),
      ).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(calls.log, <String>['level:namespaces']);
    });

    testWidgets('Details opens through its semantics action', (
      WidgetTester tester,
    ) async {
      final SemanticsHandle handle = tester.ensureSemantics();
      await _pump(tester, isolationOnLinux);
      tester.semantics.tap(find.semantics.byLabel('Details, Own kernel'));
      await tester.pumpAndSettle();
      expect(
        find.byKey(
          const ValueKey<String>('onboarding-isolation-kernel-details'),
        ),
        findsOneWidget,
      );
      handle.dispose();
    });

    testWidgets('choosing an available card calls back with its level', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, isolationOnLinuxKernel);
      await tester.tap(
        find.byKey(const Key('onboarding-isolation-namespaces')),
      );
      expect(calls.log, <String>['level:namespaces']);
    });
  });

  group('agents', () {
    testWidgets('the primary action says when something is installed', (
      WidgetTester tester,
    ) async {
      await _pump(tester, agentsOneFound);
      expect(find.text('Install and continue'), findsOneWidget);
      expect(
        find.byKey(const Key('onboarding-agent-codex-note')),
        findsOneWidget,
      );
    });

    testWidgets('nothing to install: the primary action says Continue', (
      WidgetTester tester,
    ) async {
      await _pump(tester, agentsNoneFound);
      expect(find.text('Install and continue'), findsNothing);
      expect(find.text('Continue'), findsOneWidget);
    });

    testWidgets('an agent found here offers the quiet source choice', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, agentsOneFound);
      await tester.tap(
        find.byKey(const Key('onboarding-agent-claude-source-inIsolation')),
      );
      await tester.tap(find.byKey(const Key('onboarding-agent-opencode-use')));
      expect(calls.log, <String>[
        'source:claude:inIsolation',
        'use:opencode:true',
      ]);
    });

    testWidgets('on macOS an agent that is nowhere cannot be chosen', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, agentsOnMacos);
      expect(
        find.byKey(const Key('onboarding-agent-claude-source-inIsolation')),
        findsNothing,
      );
      expect(
        tester
            .widget<HCheckbox>(
              find.byKey(const Key('onboarding-agent-codex-use')),
            )
            .enabled,
        isFalse,
      );
      expect(
        find.byKey(const Key('onboarding-agent-codex-note')),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('onboarding-agent-codex-use')));
      expect(calls.log, isEmpty);
    });
  });

  group('install', () {
    testWidgets('Enter presses Continue only once one agent is ready', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, installNothingReady);
      final HButton next = tester.widget<HButton>(
        find.byKey(const Key('onboarding-primary')),
      );
      // An, weil die Installation ohne den Bildschirm weitergeht (GitHub
      // #325), aber noch nicht die nächste Handlung.
      expect(next.enabled, isTrue);
      expect(next.variant, HButtonVariant.secondary);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(calls.log, isEmpty);
    });

    test('every sign-in put off lets the flow go on', () {
      final OnboardingView later = OnboardingView(
        step: OnboardingStep.install,
        isolation: isolationLinux,
        agents: <OnboardingAgent>[
          agent(
            'claude',
            selected: true,
            progress: OnboardingAgentProgress.signInLater,
          ),
          agent('pi'),
        ],
      );
      expect(later.canLeaveInstall, isTrue);
      expect(installNothingReady.installSettled, isFalse);
      expect(installNothingReady.canLeaveInstall, isTrue);
      expect(installFailedRow.canLeaveInstall, isTrue);
    });

    testWidgets('no agent chosen: Continue leaves the install screen', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(
        tester,
        OnboardingView(
          step: OnboardingStep.install,
          isolation: isolationLinux,
          agents: agentsNoneFound.agents,
        ),
      );
      expect(
        tester
            .widget<HButton>(find.byKey(const Key('onboarding-primary')))
            .enabled,
        isTrue,
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(calls.log, <String>['continue']);
    });

    testWidgets('Enter in the key field submits the key, not the screen', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, installSignInKey);
      await tester.enterText(
        find.byKey(const Key('onboarding-install-pi-input')),
        'sk-test',
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(calls.log, <String>['signIn:pi:sk-test']);
    });

    test('the view keeps its own copy of the agents', () {
      final List<OnboardingAgent> agents = <OnboardingAgent>[agent('pi')];
      final OnboardingView view = OnboardingView(
        step: OnboardingStep.agents,
        isolation: isolationLinux,
        agents: agents,
      );
      agents.add(agent('claude'));
      expect(view.agents, hasLength(1));
      expect(() => view.agents.add(agent('codex')), throwsUnsupportedError);
    });

    testWidgets('a failed row shows its cause, Try again and Skip this agent', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, installFailedRow);
      expect(
        find.byKey(const Key('onboarding-install-codex-cause')),
        findsOneWidget,
      );
      expect(find.textContaining('AGENT_011'), findsNothing);
      await tester.tap(find.byKey(const Key('onboarding-install-codex-retry')));
      await tester.tap(find.byKey(const Key('onboarding-install-codex-skip')));
      expect(calls.log, <String>['retry:codex', 'skipAgent:codex']);
      expect(find.text('Skip this agent'), findsOneWidget);
      // Die anderen Zeilen bieten weder das eine noch das andere.
      expect(find.byKey(const Key('onboarding-install-pi-skip')), findsNothing);
    });

    // GitHub #267: fehlen Programme dieses Rechners (AGENT_021), nennt die
    // Zeile den Befehl, der sie installiert, zum Kopieren vor „Try again".
    // Mutationsbeweis: `step` in `_Failure` immer null, und dieser Test ist rot.
    testWidgets('a row refused for missing programs shows the command to '
        'copy', (WidgetTester tester) async {
      const String command = 'sudo apt install npm nodejs';
      OnboardingView failedWith(Diagnostic failure) => OnboardingView(
        step: OnboardingStep.install,
        isolation: isolationLinux,
        agents: <OnboardingAgent>[
          agent(
            'pi',
            selected: true,
            progress: OnboardingAgentProgress.failed,
            failure: failure,
          ),
        ],
      );
      await _pump(
        tester,
        failedWith(
          const Diagnostic(
            code: 'AGENT_021',
            severity: Severity.error,
            why:
                'the install of pi needs programs of this computer that are '
                'missing: npm, node',
            fix: FixAction.copyCommand(command: command),
          ),
        ),
        variant: GoldenVariant.darkDe,
      );
      expect(
        tester
            .widget<Text>(
              find.byKey(
                const ValueKey<String>('onboarding-install-pi-programs'),
              ),
            )
            .data,
        lookupAppLocalizations(const Locale('de')).agentInstallProgramsFix,
      );
      expect(find.text(command), findsOneWidget);
      final Finder copy = find.byKey(
        const ValueKey<String>('onboarding-install-pi-programs-copy'),
      );
      expect(copy, findsOneWidget);
      String? copied;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (MethodCall call) async {
          if (call.method == 'Clipboard.setData') {
            copied =
                (call.arguments as Map<Object?, Object?>)['text'] as String?;
          }
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      await tester.ensureVisible(copy);
      await tester.tap(copy);
      await tester.pump();
      expect(copied, command);
      // Die Rückmeldung „Kopiert" läuft ab, bevor der Test endet.
      await tester.pump(HMotion.copyFeedback);
    });

    // GitHub #307: das Node.js dieses Rechners ist zu alt (AGENT_024): beide
    // Versionen und der Weg zu einem neueren stehen in der Zeile.
    // Mutationsbeweis: `step` in `_Failure` immer null, und dieser Test ist rot.
    testWidgets('a row refused for an old Node.js says both versions', (
      WidgetTester tester,
    ) async {
      await _pump(
        tester,
        OnboardingView(
          step: OnboardingStep.install,
          isolation: isolationLinux,
          agents: <OnboardingAgent>[
            agent(
              'pi',
              selected: true,
              progress: OnboardingAgentProgress.failed,
              failure: const Diagnostic(
                code: 'AGENT_024',
                severity: Severity.error,
                why:
                    'pi 1.11.0 needs Node.js 22.19 or newer, and this computer '
                    'has 20.19.2 (/usr/bin/node). pi cannot start like this, '
                    'so nothing was installed.',
                fix: FixAction.openUrl(url: 'https://nodejs.org/en/download'),
              ),
            ),
          ],
        ),
      );
      expect(
        find.text('Needs Node.js 22.19 or newer. This computer has 20.19.2.'),
        findsOneWidget,
      );
      expect(find.text('https://nodejs.org/en/download'), findsOneWidget);
    });

    // GitHub #274: Titel, Versionen und der eine Schritt sagen zusammen
    // alles; der allgemeine Grund des Codes sagte es ein zweites Mal. Auch
    // im Popup auf Deutsch ist nichts abgeschnitten.
    // Mutationsbeweise: `cause` in `_Failure` entfernt, `versions` dort auf
    // true gestellt, oder in `nodeCause` für AGENT_006 null zurückgegeben,
    // und dieser Test ist rot.
    testWidgets('a row refused for Node.js says its reason once, then one '
        'step', (WidgetTester tester) async {
      final AppLocalizations en = lookupAppLocalizations(const Locale('en'));
      final AppLocalizations de = lookupAppLocalizations(const Locale('de'));
      for (final (GoldenVariant variant, AppLocalizations l10n)
          in <(GoldenVariant, AppLocalizations)>[
            (GoldenVariant.darkEn, en),
            (GoldenVariant.darkDe, de),
          ]) {
        for (final (
              Diagnostic finding,
              String title,
              String? cause,
              String step,
              String copy,
            )
            in <(Diagnostic, String, String?, String, String)>[
              (
                nodeTooOld(nodePage),
                l10n.diagAGENT024Title,
                l10n.agentInstallNodeVersions('22.19', '20.19.2'),
                l10n.agentInstallNodeNewer,
                (nodePage as FixActionOpenUrl).url,
              ),
              (
                nodeTooOld(olderPi),
                l10n.diagAGENT024Title,
                l10n.agentInstallNodeVersions('22.19', '20.19.2'),
                l10n.agentInstallNodeOlder,
                (olderPi as FixActionCopyCommand).command,
              ),
              (
                nodeMissing,
                l10n.diagAGENT006Title,
                null,
                l10n.agentInstallNodeMissing,
                (nodePage as FixActionOpenUrl).url,
              ),
            ]) {
          final _Calls calls = await _pump(
            tester,
            installNode(finding),
            variant: variant,
            size: const Size(900, 640),
          );
          final Finder row = find.byKey(const Key('onboarding-install-pi'));
          final List<String> said = <String>[
            for (final Text text in tester.widgetList<Text>(
              find.descendant(of: row, matching: find.byType(Text)),
            ))
              ?text.data,
          ];
          expect(said, <String>[
            'pi',
            l10n.onboardingRowInstallFailed,
            title,
            ?cause,
            step,
            if (finding.fix is FixActionOpenUrl)
              l10n.setupFixCopyLink
            else
              l10n.setupFixCopyCommand,
            copy,
            l10n.isolationCardDetails,
            l10n.onboardingRetry,
            l10n.onboardingSkipAgent,
          ]);
          for (final RenderParagraph text in tester.renderObjectList(
            find.descendant(of: row, matching: find.byType(RichText)),
          )) {
            expect(text.didExceedMaxLines, isFalse);
          }
          expect(tester.takeException(), isNull);
          await tester.ensureVisible(
            find.byKey(const Key('onboarding-install-pi-skip')),
          );
          await tester.tap(
            find.byKey(const Key('onboarding-install-pi-retry')),
          );
          await tester.tap(find.byKey(const Key('onboarding-install-pi-skip')));
          expect(calls.log, <String>['retry:pi', 'skipAgent:pi']);
          await tester.pumpWidget(const SizedBox.shrink());
        }
      }
    });

    // Ein anderer Befund mit Befehl zeigt keinen: dort ist der Fix kein
    // Schritt vor „Try again".
    testWidgets('a row refused for another reason shows no command', (
      WidgetTester tester,
    ) async {
      await _pump(
        tester,
        OnboardingView(
          step: OnboardingStep.install,
          isolation: isolationLinux,
          agents: <OnboardingAgent>[
            agent(
              'pi',
              selected: true,
              progress: OnboardingAgentProgress.failed,
              failure: const Diagnostic(
                code: 'AGENT_011',
                severity: Severity.error,
                why: 'the registry did not answer',
                fix: FixAction.copyCommand(command: 'humanitl doctor'),
              ),
            ),
          ],
        ),
      );
      expect(
        find.byKey(const ValueKey<String>('onboarding-install-pi-cause')),
        findsOneWidget,
      );
      expect(
        find.byKey(const ValueKey<String>('onboarding-install-pi-programs')),
        findsNothing,
      );
      expect(find.text('humanitl doctor'), findsNothing);
    });

    testWidgets('a skipped row stays, says so and offers nothing', (
      WidgetTester tester,
    ) async {
      await _pump(
        tester,
        OnboardingView(
          step: OnboardingStep.install,
          isolation: isolationLinux,
          agents: <OnboardingAgent>[
            agent(
              'codex',
              progress: OnboardingAgentProgress.failed,
              failure: installFailed,
              skipped: true,
            ),
          ],
        ),
      );
      expect(
        tester
            .widget<Text>(
              find.byKey(const Key('onboarding-install-codex-state')),
            )
            .data,
        'Skipped',
      );
      expect(
        find.byKey(const Key('onboarding-install-codex-retry')),
        findsNothing,
      );
      expect(
        find.byKey(const Key('onboarding-install-codex-skip')),
        findsNothing,
      );
      // Kein Agent ist mehr gewählt: Continue geht.
      expect(
        tester
            .widget<HButton>(find.byKey(const Key('onboarding-primary')))
            .enabled,
        isTrue,
      );
    });

    testWidgets('a pasted code is sent, Later puts the sign-in off', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, installSignInCode);
      await tester.enterText(
        find.byKey(const Key('onboarding-install-claude-input')),
        'abc123',
      );
      await tester.tap(
        find.byKey(const Key('onboarding-install-claude-submit')),
      );
      await tester.tap(
        find.byKey(const Key('onboarding-install-claude-later')),
      );
      expect(calls.log, <String>['signIn:claude:abc123', 'later:claude']);
    });

    testWidgets('a device code shows the code and the address', (
      WidgetTester tester,
    ) async {
      await _pump(tester, installSignInDevice);
      expect(find.text('WDJB-MJHT'), findsOneWidget);
      expect(find.text('https://sign-in.example.com/device'), findsOneWidget);
    });

    // GitHub #268: Das Feld behält den Code, übergeben oder nicht: Lehnt
    // der Agent ihn ab, steht er dort zur Berichtigung.
    for (final bool taken in <bool>[true, false]) {
      testWidgets('a code ${taken ? 'handed over' : 'not handed over'} '
          'stays in the field', (WidgetTester tester) async {
        final _Calls calls = await _pump(tester, installSignInCode)
          ..submitTaken = taken;
        final Finder input = find.byKey(
          const Key('onboarding-install-claude-input'),
        );
        await tester.enterText(input, 'abc123');
        await tester.tap(
          find.byKey(const Key('onboarding-install-claude-submit')),
        );
        await tester.pumpAndSettle();
        expect(calls.log, <String>['signIn:claude:abc123']);
        expect(
          tester
              .widget<EditableText>(
                find.descendant(of: input, matching: find.byType(EditableText)),
              )
              .controller
              .text,
          'abc123',
        );
      });
    }

    testWidgets('a code being checked shows its line and no field', (
      WidgetTester tester,
    ) async {
      await _pump(tester, installChecking);
      final AppLocalizations en = lookupAppLocalizations(const Locale('en'));
      expect(
        tester
            .widget<Text>(
              find.byKey(const Key('onboarding-install-claude-state')),
            )
            .data,
        en.onboardingRowChecking,
      );
      expect(
        tester
            .widget<Text>(
              find.byKey(const Key('onboarding-install-claude-checking')),
            )
            .data,
        en.onboardingSignInChecking('Claude Code'),
      );
      expect(
        find.byKey(const Key('onboarding-install-claude-input')),
        findsNothing,
      );
    });

    testWidgets('an ended sign-in says why and offers a new one', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, installSignInEnded);
      final AppLocalizations en = lookupAppLocalizations(const Locale('en'));
      expect(
        tester
            .widget<Text>(
              find.byKey(
                const Key('onboarding-install-claude-ended-withoutLogin'),
              ),
            )
            .data,
        en.onboardingSignInEndedWithoutLogin('Claude Code'),
      );
      expect(
        find.descendant(
          of: find.byKey(const Key('onboarding-install-claude-sign-in-again')),
          matching: find.text(en.onboardingRetry),
        ),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: find.byKey(const Key('onboarding-install-codex-sign-in-again')),
          matching: find.text(en.onboardingSignInAgain),
        ),
        findsOneWidget,
      );
      for (final String key in <String>[
        'onboarding-install-claude-sign-in-again',
        'onboarding-install-codex-later',
        'onboarding-install-codex-skip',
      ]) {
        await tester.ensureVisible(find.byKey(Key(key)));
        await tester.tap(find.byKey(Key(key)));
      }
      expect(calls.log, <String>[
        'signInAgain:claude',
        'later:codex',
        'skipAgent:codex',
      ]);
    });

    testWidgets('while a step waits, Sign in again is off', (
      WidgetTester tester,
    ) async {
      await _pump(
        tester,
        OnboardingView(
          step: installSignInEnded.step,
          isolation: installSignInEnded.isolation,
          agents: installSignInEnded.agents,
          busy: true,
        ),
      );
      expect(
        tester
            .widget<HButton>(
              find.byKey(const Key('onboarding-install-claude-sign-in-again')),
            )
            .onPressed,
        isNull,
      );
    });

    testWidgets('a refused hand-over and a code not taken stand under it', (
      WidgetTester tester,
    ) async {
      await _pump(tester, installCodeNotTaken);
      final AppLocalizations en = lookupAppLocalizations(const Locale('en'));
      expect(
        find.byKey(const Key('onboarding-install-claude-hand-over-cause')),
        findsOneWidget,
      );
      expect(
        tester
            .widget<Text>(
              find.byKey(const Key('onboarding-install-claude-not-taken')),
            )
            .data,
        en.onboardingSignInNotTaken('Claude Code'),
      );
    });
  });

  testWidgets('ready: the command line names the first ready agent', (
    WidgetTester tester,
  ) async {
    final _Calls calls = await _pump(tester, ready);
    await tester.tap(find.byKey(const Key('onboarding-ready-copy')));
    expect(calls.log, <String>['copy:humanitl claude']);
  });

  testWidgets('ready names a skipped agent with the ways to set it up', (
    WidgetTester tester,
  ) async {
    await _pump(tester, readySkipped);
    expect(
      tester
          .widget<Text>(find.byKey(const Key('onboarding-ready-skipped-codex')))
          .data,
      'Codex is not set up. Set it up later in Settings or with '
      'humanitl agents install codex.',
    );
    expect(_readyState(tester, 'claude'), 'Ready');
    expect(_readyState(tester, 'codex'), 'Skipped');
    expect(
      find.byKey(const Key('onboarding-ready-skipped-claude')),
      findsNothing,
    );
  });

  // GitHub #307: derselbe Befehl zur Installation scheiterte wieder am selben
  // Node.js. Der letzte Bildschirm nennt den Schritt, der hilft.
  // Mutationsbeweis: der Zweig mit `isNodeFinding` in `_agent` entfernt, und
  // dieser Test ist rot.
  testWidgets('ready names what helps an agent that Node.js holds up', (
    WidgetTester tester,
  ) async {
    for (final bool installed in <bool>[false, true]) {
      for (final (Diagnostic finding, String note) in <(Diagnostic, String)>[
        (
          nodeTooOld(olderPi),
          'pi does not run with your Node.js. An older version does; install '
              'it with humanitl agents install pi --version 1.9.0.',
        ),
        (
          nodeTooOld(nodePage),
          'pi needs a newer Node.js. Get it from '
              'https://nodejs.org/en/download and install it for the whole '
              'computer, then set up pi in Settings.',
        ),
        (
          nodeMissing,
          'pi needs Node.js. Get it from https://nodejs.org/en/download and '
              'install it for the whole computer, then set up pi in Settings.',
        ),
      ]) {
        await _pump(tester, readyNode(finding, installed: installed));
        expect(
          tester
              .widget<Text>(
                find.byKey(const Key('onboarding-ready-skipped-pi')),
              )
              .data,
          note,
        );
        expect(
          _readyState(tester, 'pi'),
          installed ? 'Does not start' : 'Skipped',
        );
        await tester.pumpWidget(const SizedBox.shrink());
      }
    }
  });

  testWidgets('ready names the sign-in of a skipped agent that is installed', (
    WidgetTester tester,
  ) async {
    await _pump(
      tester,
      OnboardingView(
        step: OnboardingStep.ready,
        isolation: isolationLinux,
        agents: <OnboardingAgent>[
          agent(
            'codex',
            progress: OnboardingAgentProgress.failed,
            failure: installFailed,
            installed: true,
            skipped: true,
          ),
        ],
      ),
    );
    expect(
      tester
          .widget<Text>(find.byKey(const Key('onboarding-ready-skipped-codex')))
          .data,
      'Codex is not signed in. Sign in later in Settings or with '
      'humanitl agents login codex.',
    );
    expect(find.textContaining('agents install'), findsNothing);
  });

  testWidgets('ready without a level leaves the level out', (
    WidgetTester tester,
  ) async {
    await _pump(
      tester,
      OnboardingView(
        step: OnboardingStep.ready,
        isolation: OnboardingIsolation(backends: linuxWithoutKernel),
        agents: ready.agents,
      ),
    );
    expect(_readyState(tester, 'claude'), 'Ready');
    expect(_readyState(tester, 'codex'), 'Ready');
    expect(find.byKey(const Key('onboarding-ready-level')), findsNothing);
  });

  group('reduced motion', () {
    Duration dotDuration(WidgetTester tester) => tester
        .widget<AnimatedContainer>(
          find.byKey(const Key('onboarding-dot-agents')),
        )
        .duration;

    testWidgets('the progress mark moves a little', (
      WidgetTester tester,
    ) async {
      await _pump(tester, agentsNoneFound);
      expect(dotDuration(tester), greaterThan(Duration.zero));
    });

    testWidgets('and stands still under reduced motion', (
      WidgetTester tester,
    ) async {
      await _pump(tester, agentsNoneFound, reducedMotion: true);
      expect(dotDuration(tester), Duration.zero);
    });
  });

  // Die ruhigen Zeilen sprechen die Sprache der Oberfläche; der Satz des
  // Daemons steht erst hinter „Details" (GitHub #238). Mutationsbeweis: in
  // `DiagnosticReasonText.of` `cause: text.why` durch `cause: own` ersetzt,
  // und die deutsche Zeile trägt den englischen Satz, die Tests sind rot;
  // `DetailsDisclosure` in `OnboardingReason` entfernt, und „Details" fehlt;
  // die eigenen `shortcuts` von `DetailsDisclosure` geleert, und `Enter`
  // ruft „continue".
  group('reasons in the language of the interface', () {
    final AppLocalizations de = lookupAppLocalizations(const Locale('de'));
    final String refusalSentence = isolationRefused.refusal!.why;

    testWidgets('a refused finish in German shows only German until Details', (
      WidgetTester tester,
    ) async {
      await _pump(tester, isolationRefused, variant: GoldenVariant.darkDe);
      expect(
        tester
            .widget<Text>(find.byKey(const Key('onboarding-refusal-title')))
            .data,
        de.diagSANDBOX056Title,
      );
      expect(
        tester.widget<Text>(find.byKey(const Key('onboarding-refusal'))).data,
        de.diagSANDBOX056Why,
      );
      expect(find.textContaining(refusalSentence), findsNothing);
      expect(find.textContaining('SANDBOX_056'), findsNothing);

      await tester.tap(
        find.byKey(const ValueKey<String>('onboarding-refusal-details-toggle')),
      );
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<Text>(
              find.byKey(const ValueKey<String>('onboarding-refusal-details')),
            )
            .data,
        de.diagnosticUntranslated(refusalSentence),
      );
    });

    testWidgets('a failed row in German shows only German until Details', (
      WidgetTester tester,
    ) async {
      await _pump(tester, installFailedRow, variant: GoldenVariant.darkDe);
      expect(
        tester
            .widget<Text>(
              find.byKey(const Key('onboarding-install-codex-cause-title')),
            )
            .data,
        de.diagAGENT011Title,
      );
      expect(
        tester
            .widget<Text>(
              find.byKey(const Key('onboarding-install-codex-cause')),
            )
            .data,
        de.diagAGENT011Why,
      );
      expect(find.textContaining(installFailed.why), findsNothing);

      final Finder toggle = find.byKey(
        const ValueKey<String>('onboarding-install-codex-cause-details-toggle'),
      );
      await tester.ensureVisible(toggle);
      await tester.tap(toggle);
      await tester.pumpAndSettle();
      expect(
        find.text(de.diagnosticUntranslated(installFailed.why)),
        findsOneWidget,
      );
    });

    testWidgets('in English the daemon sentence also waits behind Details', (
      WidgetTester tester,
    ) async {
      await _pump(tester, installFailedRow);
      expect(find.textContaining(installFailed.why), findsNothing);
      final Finder toggle = find.byKey(
        const ValueKey<String>('onboarding-install-codex-cause-details-toggle'),
      );
      await tester.ensureVisible(toggle);
      await tester.tap(toggle);
      await tester.pumpAndSettle();
      expect(find.text(installFailed.why), findsOneWidget);
    });

    testWidgets('Enter on the Details of a refusal opens it, not Continue', (
      WidgetTester tester,
    ) async {
      final _Calls calls = await _pump(tester, isolationRefused);
      Focus.of(
        tester.element(
          find.descendant(
            of: find.byKey(
              const ValueKey<String>('onboarding-refusal-details-toggle'),
            ),
            matching: find.byType(GestureDetector),
          ),
        ),
      ).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
      expect(calls.log, isEmpty);
      expect(
        find.byKey(const ValueKey<String>('onboarding-refusal-details')),
        findsOneWidget,
      );
    });

    test('every code of the register resolves without its code', () {
      final AppLocalizations en = lookupAppLocalizations(const Locale('en'));
      final List<String> codes = registerCodes();
      expect(codes, isNotEmpty);
      for (final AppLocalizations l10n in <AppLocalizations>[en, de]) {
        for (final String code in codes) {
          final DiagnosticReasonText text = DiagnosticReasonText.of(
            Diagnostic(code: code, severity: Severity.error, why: 'raw'),
            l10n,
          );
          expect(text.title, isNot(contains(code)), reason: code);
          expect(
            text.title,
            isNot(l10n.onboardingReasonUnknownTitle),
            reason: '$code has no ARB texts',
          );
          expect(text.cause, isNot('raw'), reason: code);
          expect(
            text.sentence,
            l10n == en ? 'raw' : de.diagnosticUntranslated('raw'),
            reason: code,
          );
        }
      }
    });

    testWidgets('an unknown code shows only German until Details', (
      WidgetTester tester,
    ) async {
      const Diagnostic unknown = Diagnostic(
        code: 'NEWER_999',
        severity: Severity.error,
        title: 'Neuer Befund',
        why: 'something newer broke',
      );
      await _pump(
        tester,
        OnboardingView(
          step: OnboardingStep.isolation,
          isolation: isolationLinux,
          refusal: unknown,
        ),
        variant: GoldenVariant.darkDe,
      );
      expect(
        tester
            .widget<Text>(find.byKey(const Key('onboarding-refusal-title')))
            .data,
        de.onboardingReasonUnknownTitle,
      );
      expect(
        tester.widget<Text>(find.byKey(const Key('onboarding-refusal'))).data,
        de.onboardingReasonUnknownWhy,
      );
      expect(find.textContaining('something newer broke'), findsNothing);
      expect(find.textContaining('Neuer Befund'), findsNothing);
      expect(find.textContaining('NEWER_999'), findsNothing);

      await tester.tap(
        find.byKey(const ValueKey<String>('onboarding-refusal-details-toggle')),
      );
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<Text>(
              find.byKey(const ValueKey<String>('onboarding-refusal-details')),
            )
            .data,
        de.diagnosticUntranslated('Neuer Befund: something newer broke'),
      );
    });
  });

  // Der Schritt eines laufenden Laufs spricht die Sprache der Oberfläche
  // (GitHub #247); einen Schlüssel, den dieser Build nicht kennt, zeigt die
  // Zeile als englischen Satz des Hintergrunddiensts wie bisher.
  // Mutationsbeweis: zeigt `AgentRunProgressLine` immer `english`, trägt
  // die deutsche Zeile den englischen Satz, und der erste Test ist rot.
  group('the step of a running install', () {
    final AppLocalizations de = lookupAppLocalizations(const Locale('de'));

    testWidgets('a known step in German shows only German', (
      WidgetTester tester,
    ) async {
      await _pump(tester, installCheckingFiles, variant: GoldenVariant.darkDe);
      expect(
        tester
            .widget<Text>(
              find.byKey(const Key('onboarding-install-codex-line')),
            )
            .data,
        de.agentRunStepCheckFiles('Codex'),
      );
      expect(find.textContaining('Checking the files'), findsNothing);
    });

    testWidgets('an unknown step shows the English line', (
      WidgetTester tester,
    ) async {
      final OnboardingView view = OnboardingView(
        step: OnboardingStep.install,
        isolation: isolationLinux,
        agents: <OnboardingAgent>[
          agent(
            'codex',
            selected: true,
            progress: OnboardingAgentProgress.installing,
            progressLine: 'Asking the mirror of Codex',
            progressStep: const AgentRunStep(
              key: 'ask_mirror',
              values: <String, String>{'agent': 'Codex'},
            ),
          ),
        ],
      );
      await _pump(tester, view, variant: GoldenVariant.darkDe);
      expect(
        tester
            .widget<Text>(
              find.byKey(const Key('onboarding-install-codex-line')),
            )
            .data,
        'Asking the mirror of Codex',
      );
    });
  });
}
