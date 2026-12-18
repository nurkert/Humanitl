// Eine Zeile in das Terminal eines laufenden Wartungslaufs (GitHub #234):
// als Schreiber anhängen, ohne die Größe zu ändern, die Zeile mit Enter,
// dann wieder ab; ein abgelehnter Schreiber kommt als Befund zurück.

import 'dart:async';
import 'dart:convert';

import 'package:fake_async/fake_async.dart';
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

/// A code as long as a real one (76 characters with `#`): a short code
/// passes even when the line and Enter go out as one chunk (GitHub #264).
const String _longCode =
    'Ab3dEf6hIj9kLm2nOp5qRs8tUv1wXy4zAb7dEf0hIj3kLm6nOp9q#Rs2tUv5wXy8zAb1dEf4hIj7';

void main() {
  test('types the line with Enter into the run and leaves', () async {
    final _Recorder fake = _Recorder(
      const TerminalGeometry(cols: 200, rows: 24),
    );
    await typeIntoRun(fake, 'maint-beta-login', '  $_longCode ');
    final TerminalOpen open = fake.commands.first as TerminalOpen;
    expect(open.sandboxId, 'maint-beta-login');
    expect(open.readOnly, isFalse);
    // 0 behält die Größe des Laufs.
    expect((open.cols, open.rows), (0, 0));
    // GitHub #264: die Zeile und Enter als zwei Schreibvorgänge, in dieser
    // Reihenfolge, und danach das Abmelden.
    final List<String> keys = <String>[
      for (final TerminalKeys keys in fake.commands.whereType<TerminalKeys>())
        utf8.decode(keys.bytes),
    ];
    expect(keys, <String>[_longCode, '\r']);
    expect(fake.commands[1], isA<TerminalKeys>());
    expect(fake.commands[2], isA<TerminalKeys>());
    expect(fake.commands.last, isA<TerminalDetach>());
    expect(fake.commands, hasLength(4));
  });

  test('Enter follows the line only after the pause', () {
    fakeAsync((FakeAsync async) {
      final _Recorder fake = _Recorder(
        const TerminalGeometry(cols: 200, rows: 24),
      );
      unawaited(
        typeIntoRun(
          fake,
          'maint-beta-login',
          'code-123',
          enterDelay: const Duration(milliseconds: 150),
        ),
      );
      async.flushMicrotasks();
      // Die Zeile ist geschrieben, Enter noch nicht.
      expect(
        fake.commands.whereType<TerminalKeys>().map(
          (TerminalKeys keys) => utf8.decode(keys.bytes),
        ),
        <String>['code-123'],
      );
      async.elapse(const Duration(milliseconds: 149));
      expect(fake.commands.whereType<TerminalKeys>(), hasLength(1));
      async.elapse(const Duration(milliseconds: 1));
      expect(
        fake.commands.whereType<TerminalKeys>().map(
          (TerminalKeys keys) => utf8.decode(keys.bytes),
        ),
        <String>['code-123', '\r'],
      );
      expect(fake.commands.last, isA<TerminalDetach>());
    });
  });

  test('a terminal that ends during the pause gets no Enter', () async {
    final _Ending fake = _Ending();
    await expectLater(
      typeIntoRun(
        fake,
        'maint-beta-login',
        'code-123',
        enterDelay: const Duration(milliseconds: 20),
      ),
      throwsA(
        isA<DaemonException>().having(
          (DaemonException e) => e.diagnostic.code,
          'code',
          DiagnosticCodes.terminalUnavailable,
        ),
      ),
    );
    expect(
      fake.commands.whereType<TerminalKeys>().map(
        (TerminalKeys keys) => utf8.decode(keys.bytes),
      ),
      <String>['code-123'],
    );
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

/// Attaches, then ends the terminal as soon as the line arrives: the run
/// ended between the line and its Enter.
class _Ending extends FakeDaemonClient {
  final List<TerminalCommand> commands = <TerminalCommand>[];

  @override
  Stream<TerminalFrame> terminal(Stream<TerminalCommand> input) {
    final StreamController<TerminalFrame> out =
        StreamController<TerminalFrame>();
    input.listen((TerminalCommand command) {
      commands.add(command);
      if (command is TerminalOpen) {
        out.add(const TerminalGeometry(cols: 80, rows: 24));
      } else if (command is TerminalKeys) {
        unawaited(out.close());
      }
    });
    return out.stream;
  }
}
