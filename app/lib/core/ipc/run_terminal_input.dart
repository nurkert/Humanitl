/// Types one line into the terminal of a running maintenance run (GitHub
/// #234): the code a sign-in page shows, pasted by the person, goes to the
/// agent that asks for it there (the token sign-in of #191).
///
/// The terminal is the one every client attaches to (`Terminal`); this
/// attaches as a writer, sends the line, then after a short pause Enter as
/// a write of its own (GitHub #264), and leaves again. A terminal interface
/// that reads its input in chunks takes a chunk with the line and Enter
/// together as pasted text, and the Enter then never submits the line. The
/// output is not read: the background service reads the run's output
/// itself and masks what must not be shown. A run whose terminal has a fixed
/// size keeps it; a writer does not resize it.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import '../domain/domain.dart';
import 'daemon_client.dart';

/// How long the attach may take before the line is given up.
const Duration runTerminalAttachWait = Duration(seconds: 5);

/// How long leaving the terminal may take before the writer stops waiting
/// for it; the line and its Enter are out by then.
const Duration runTerminalLeaveWait = Duration(milliseconds: 500);

/// The pause between the line and its Enter, long enough that the terminal
/// interface has read the line before Enter arrives.
const Duration runTerminalEnterDelay = Duration(milliseconds: 150);

/// Types [line] and Enter into the terminal of the sandbox [sandboxId]: the
/// line as one write, after [enterDelay] Enter as a second one.
///
/// Throws a [DaemonException] with the finding of the background service
/// when it refuses the writer (a second writer, `TERM_001`), and when the
/// terminal does not answer within [runTerminalAttachWait] or ends before
/// the Enter went out.
Future<void> typeIntoRun(
  DaemonClient client,
  String sandboxId,
  String line, {
  Duration wait = runTerminalAttachWait,
  Duration enterDelay = runTerminalEnterDelay,
}) async {
  final StreamController<TerminalCommand> input =
      StreamController<TerminalCommand>();
  final Completer<Diagnostic?> attached = Completer<Diagnostic?>();
  // Der Strom des Terminals endete: Der Lauf ist vorbei.
  bool gone = false;
  final StreamSubscription<TerminalFrame> frames = client
      .terminal(input.stream)
      .listen(
        (TerminalFrame frame) {
          if (attached.isCompleted) {
            return;
          }
          attached.complete(switch (frame) {
            TerminalFinding(:final Diagnostic diagnostic) => diagnostic,
            _ => null,
          });
        },
        onError: (Object error) {
          if (!attached.isCompleted) {
            attached.completeError(error);
          }
        },
        onDone: () {
          gone = true;
          if (!attached.isCompleted) {
            attached.complete(_ended);
          }
        },
      );
  try {
    input.add(TerminalOpen(sandboxId: sandboxId, cols: 0, rows: 0));
    final Diagnostic? refused = await attached.future.timeout(
      wait,
      onTimeout: () => _ended,
    );
    if (refused != null) {
      throw DaemonException(refused);
    }
    // Erst die Zeile, nach einer Pause Enter als eigener Schreibvorgang
    // (GitHub #264): In einem Stück liest eine Terminal-Oberfläche beides
    // als eingefügten Text, und Enter schickt die Zeile nie ab.
    input.add(TerminalKeys(Uint8List.fromList(utf8.encode(line.trim()))));
    await Future<void>.delayed(enterDelay);
    if (gone) {
      throw const DaemonException(_ended);
    }
    input.add(TerminalKeys(Uint8List.fromList(const <int>[0x0d])));
    input.add(const TerminalDetach());
  } finally {
    // Das Schließen gibt Enter und das Abmelden erst an den Empfänger
    // weiter; gewartet wird darauf nur begrenzt (GitHub #264): Hat der
    // Empfänger die Eingabe nach dem Abmelden schon abbestellt, endet das
    // Warten nie, und die Übergabe meldete sich nie zurück. Auf das
    // Abbestellen der Ausgabe wartet niemand, aus demselben Grund.
    await input.close().timeout(runTerminalLeaveWait, onTimeout: () {});
    unawaited(frames.cancel());
  }
}

/// The finding for a terminal that ended or never answered.
const Diagnostic _ended = Diagnostic(
  code: DiagnosticCodes.terminalUnavailable,
  severity: Severity.error,
  why: 'the terminal of the run ended or did not answer; nothing submitted',
);
