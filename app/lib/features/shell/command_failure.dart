/// Why a command of the status bar failed: the restart of the background
/// service (HUM-284) and the steps of an update (HUM-382).
///
/// Die Schritte halten fest, was geschah, als Daten: welcher Befehl, welcher
/// Exit-Code, was er schrieb. In Worte fasst es erst die Oberfläche, in ihrer
/// Sprache, über [describeCommandFailure] (#140). So erreicht ein Wechsel der
/// Sprache auch eine Meldung, die schon dasteht, und kein englischer Satz der
/// App landet ohne Übersetzung in einer deutschen Oberfläche. Was ein Programm
/// selbst schrieb (stderr, der Grund des Betriebssystems), bleibt wörtlich und
/// steht in einer anderen Sprache als Englisch hinter dem Hinweis, dass es
/// unübersetzt ist (HUM-569). Befehle bleiben Bezeichner in Backticks.
library;

import '../../l10n/l10n.dart';

/// What went wrong, before it is put into words.
sealed class CommandFailure {
  const CommandFailure();
}

/// No command line lies next to this app, so the app cannot ask the
/// background service to retire; [retire] and then [restart] are what the
/// person can run by hand.
final class CommandLineMissing extends CommandFailure {
  /// Creates the failure.
  const CommandLineMissing({required this.retire, required this.restart});

  /// The command that asks the background service to retire if idle.
  final String retire;

  /// The command that starts the new one afterwards.
  final String restart;
}

/// [command] found no running background service, although this window is
/// connected to one: the two do not look at the same service.
final class NoServiceFound extends CommandFailure {
  /// Creates the failure.
  const NoServiceFound(this.command);

  /// The command that answered `none`.
  final String command;
}

/// The background service still says a session holds it, after the person
/// agreed to end the session.
final class SessionStillHolds extends CommandFailure {
  /// Creates the failure.
  const SessionStillHolds();
}

/// [command] ran and exited with [code]; [output] is what it wrote to
/// stderr, untranslated, possibly empty.
final class CommandExited extends CommandFailure {
  /// Creates the failure.
  const CommandExited(this.command, this.code, this.output);

  /// The command line, joined by spaces.
  final String command;

  /// Its exit code.
  final int code;

  /// What it wrote to stderr, trimmed.
  final String output;
}

/// [command] could not be started at all; [reason] is the system's text.
final class CommandNotStarted extends CommandFailure {
  /// Creates the failure.
  const CommandNotStarted(this.command, this.reason);

  /// The command line, joined by spaces.
  final String command;

  /// The text of the operating system, untranslated.
  final String reason;
}

/// The background service named an upgrade [command] that is not one of the
/// constants this app runs; nothing was started.
final class UpgradeCommandRefused extends CommandFailure {
  /// Creates the failure.
  const UpgradeCommandRefused(this.command);

  /// The refused command, joined by spaces.
  final String command;
}

/// [failure] in the language of [l10n].
String describeCommandFailure(
  AppLocalizations l10n,
  CommandFailure failure,
) => switch (failure) {
  CommandLineMissing(:final String retire, :final String restart) =>
    l10n.shellFailureNoCommandLine(retire, restart),
  NoServiceFound(:final String command) => l10n.shellFailureNoService(command),
  SessionStillHolds() => l10n.shellFailureSessionHolds,
  CommandExited(:final String command, :final int code, output: '') =>
    l10n.shellFailureExited(command, code),
  CommandExited(:final String command, :final int code, :final String output) =>
    l10n.shellFailureExitedOutput(
      command,
      code,
      untranslatedSentence(l10n, output),
    ),
  CommandNotStarted(:final String command, :final String reason) =>
    l10n.shellFailureNotStarted(command, untranslatedSentence(l10n, reason)),
  UpgradeCommandRefused(:final String command) =>
    l10n.shellFailureUpgradeRefused(command),
};

/// The failure of a [command] that exited with [code] and wrote [stderr].
CommandFailure commandExited(List<String> command, int code, Object? stderr) =>
    CommandExited(
      command.join(' '),
      code,
      stderr is String ? stderr.trim() : '',
    );
