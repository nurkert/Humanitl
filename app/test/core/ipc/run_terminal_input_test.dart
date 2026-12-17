// Eine Zeile in das Terminal eines laufenden Wartungslaufs (GitHub #234):
// als Schreiber anhängen, ohne die Größe zu ändern, die Zeile mit Enter,
// dann wieder ab; ein abgelehnter Schreiber kommt als Befund zurück.

import 'dart:async';
import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/daemon_client.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/core/ipc/run_terminal_input.dart';

/// Records what reaches the terminal and answers with [first].
class _Recorder extends FakeDaemonClient {
  _Recorder(this.first);

  final TerminalFrame? first;
  final List<TerminalCommand> commands = <TerminalCommand>[];

  @override
  Stream<TerminalFrame> terminal(Stream<TerminalCommand> input) {
    final StreamController<TerminalFrame> out =
        StreamController<TerminalFrame>();
    input.listen((TerminalCommand command) {
      commands.add(command);
      if (command is TerminalOpen && first != null) {
        out.add(first!);
      }
    }, onDone: out.close);
    return out.stream;
  }
}

void main() {
  test('types the line with Enter into the run and leaves', () async {
    final _Recorder fake = _Recorder(
      const TerminalGeometry(cols: 200, rows: 24),
    );
    await typeIntoRun(fake, 'maint-beta-login', '  code-123 ');
    final TerminalOpen open = fake.commands.first as TerminalOpen;
    expect(open.sandboxId, 'maint-beta-login');
    expect(open.readOnly, isFalse);
    // 0 behält die Größe des Laufs.
    expect((open.cols, open.rows), (0, 0));
    final TerminalKeys keys = fake.commands[1] as TerminalKeys;
    expect(utf8.decode(keys.bytes), 'code-123\r');
    expect(fake.commands.last, isA<TerminalDetach>());
  });

  test('a refused writer sends nothing and says why', () async {
    final _Recorder fake = _Recorder(
      const TerminalFinding(
        Diagnostic(
          code: 'TERM_001',
          severity: Severity.error,
          why: 'this session already has a terminal client that writes',
        ),
      ),
    );
    await expectLater(
      typeIntoRun(fake, 'maint-beta-login', 'code-123'),
      throwsA(
        isA<DaemonException>().having(
          (DaemonException e) => e.diagnostic.code,
          'code',
          'TERM_001',
        ),
      ),
    );
    expect(fake.commands.whereType<TerminalKeys>(), isEmpty);
  });

  test('a terminal that does not answer sends nothing', () async {
    final _Recorder fake = _Recorder(null);
    await expectLater(
      typeIntoRun(
        fake,
        'maint-beta-login',
        'code-123',
        wait: const Duration(milliseconds: 10),
      ),
      throwsA(isA<DaemonException>()),
    );
    expect(fake.commands.whereType<TerminalKeys>(), isEmpty);
  });
}
