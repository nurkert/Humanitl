/// What the first-run flow keeps on this computer between two starts of the
/// app (GitHub #274, #269): the screen, the level and the agents of a walk
/// that was not finished, and after `finish` only which agents the person
/// chose, for the next pass.
///
/// One key in `ui-state.json` (`UiStateFile`), beside the width of the rail.
/// It holds ids and choices, never a code, a key or a line of a run. What is
/// installed and what runs is never kept: the background service says it.
library;

import '../../core/domain/domain.dart';
import 'onboarding_runs.dart';
import 'onboarding_session.dart';
import 'onboarding_view.dart';

/// The key in the file.
const String onboardingWalkKey = 'onboarding.walk';

/// [session] as the file keeps it. After `finish` every agent stands there
/// with whether it was chosen, except after "Skip" ([skipped]), where the
/// person chose none.
Map<String, Object?> rememberWalk(
  OnboardingSession session, {
  bool skipped = false,
}) {
  final Map<String, String> sources = <String, String>{
    for (final MapEntry<String, OnboardingAgentSource> entry
        in session.sources.entries)
      entry.key: entry.value.name,
  };
  if (session.finished) {
    return <String, Object?>{
      'uses': skipped
          ? session.uses
          : <String, bool>{
              for (final OnboardingAgent agent in session.view.agents)
                agent.id: agent.selected,
            },
      'sources': sources,
    };
  }
  return <String, Object?>{
    'step': session.step.name,
    'level': ?session.level?.name,
    'uses': session.uses,
    'sources': sources,
    'skipped': session.skipped.toList(),
    'later': session.later.toList(),
  };
}

/// The walk that starts with [status], from what [stored] holds. Anything
/// there that this build does not read counts as not stored.
///
/// It goes on at the screen where the person was, with one exception: the
/// install screen starts the next run by itself, and opening the app is no
/// "Install and continue". Without a run that goes, the walk shows the
/// agents, chosen as before; beside one it shows the run, and everything
/// further waits for a click ([OnboardingSession.held]). And [status] cannot say yet whether an install
/// is left, since it measures them at no chosen level: the controller asks
/// ([OnboardingController.begin]) and moves on when nothing would start.
OnboardingSession resumeWalk(OnboardingStatus status, Object? stored) {
  final Map<Object?, Object?> kept = stored is Map
      ? stored
      : const <Object?, Object?>{};
  final Set<String> known = <String>{
    for (final OnboardingAgentState agent in status.agents) agent.agent,
  };
  Map<String, T> perAgent<T>(String key, T? Function(Object?) read) {
    final Object? map = kept[key];
    return <String, T>{
      if (map is Map)
        for (final MapEntry<Object?, Object?> entry in map.entries)
          if (known.contains(entry.key))
            if (read(entry.value) case final T value)
              entry.key! as String: value,
    };
  }

  Set<String> agents(String key) {
    final Object? list = kept[key];
    return <String>{
      if (list is List)
        for (final Object? id in list)
          if (known.contains(id)) id! as String,
    };
  }

  final OnboardingSession session = OnboardingSession(
    status: status,
    step: _named(OnboardingStep.values, kept['step']) ?? OnboardingStep.welcome,
    level: _named(IsolationLevel.values, kept['level']),
    uses: perAgent<bool>('uses', (Object? v) => v is bool ? v : null),
    sources: perAgent<OnboardingAgentSource>(
      'sources',
      (Object? v) => _named(OnboardingAgentSource.values, v),
    ),
    skipped: agents('skipped'),
    later: agents('later'),
  );
  // Ohne gültige Stufe geht es nicht über deren Auswahl hinaus.
  if (session.step.index > OnboardingStep.isolation.index &&
      (status.removedLevel != null || session.chosenLevel == null)) {
    return session.copyWith(
      step: OnboardingStep.isolation,
      refusal: status.removedLevel,
    );
  }
  return switch (session.step) {
    // `finish` ging nie hinaus: Der letzte Schritt davor.
    OnboardingStep.ready => session.copyWith(step: OnboardingStep.agents),
    OnboardingStep.install when !anyRunGoing(status) => session.copyWith(
      step: OnboardingStep.agents,
    ),
    OnboardingStep.isolation => session.copyWith(refusal: status.removedLevel),
    // Der Lauf geht weiter, und mehr startet das Öffnen der App nicht.
    OnboardingStep.install => session.copyWith(held: known),
    _ => session,
  };
}

T? _named<T extends Enum>(List<T> values, Object? name) =>
    values.where((T value) => value.name == name).firstOrNull;
