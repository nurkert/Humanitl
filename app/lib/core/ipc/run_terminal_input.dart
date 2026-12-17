/// Types one line into the terminal of a running maintenance run (GitHub
/// #234): the code a sign-in page shows, pasted by the person, goes to the
/// agent that asks for it there (the token sign-in of #191).
///
/// The terminal is the one every client attaches to (`Terminal`); this
/// attaches as a writer, sends the line with Enter and leaves again. The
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

/// Types [line] and Enter into the terminal of the sandbox [sandboxId].
///
/// Throws a [DaemonException] with the finding of the background service
/// when it refuses the writer (a second writer, `TERM_001`), and when the
/// terminal does not answer within [runTerminalAttachWait].
Future<void> typeIntoRun(
  DaemonClient client,
  String sandboxId,
  String line, {
  Duration wait = runTerminalAttachWait,
}) async {
  final StreamController<TerminalCommand> input =
      StreamController<TerminalCommand>();
  final Completer<Diagnostic?> attached = Completer<Diagnostic?>();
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
    input.add(
      TerminalKeys(Uint8List.fromList(utf8.encode('${line.trim()}\r'))),
    );
    input.add(const TerminalDetach());
  } finally {
    await input.close();
    await frames.cancel();
  }
}

/// The finding for a terminal that ended or never answered.
const Diagnostic _ended = Diagnostic(
  code: DiagnosticCodes.terminalUnavailable,
  severity: Severity.error,
  why: 'the terminal of the run did not answer; the code was not sent',
);
