// Die Erstlauf-Strecke auf einem frischen Rechner, gegen einen echten
// Hintergrunddienst (GitHub #234).
//
// Ein eigener `humanitld` in einem leeren XDG-Baum ist der frische Rechner:
// kein `config.toml`, keine Notiz, dass die Strecke lief. Auf seinem `PATH`
// liegt ein Stellvertreter unter dem Namen eines Agenten und kein Programm
// eines Anbieters; der Dienst findet ihn „auf diesem Rechner". Der
// Stellvertreter ist `/bin/true`, weil der Dienst auf dem Rechner nur native
// Programme zählt (`daemon/crates/sandbox/src/agent/locate.rs`); die
// Shell-Stellvertreter aus `tests/agent-contract/stand-ins/` sähe er nicht.
// Gestartet wird er auf diesem Weg nie. Die Anwendung geht durch alle fünf Bildschirme und nimmt
// das Programm auf diesem Rechner.
//
// Gemessen wird am Draht: Ein Kanal, der jeden Aufruf mitschreibt, steht
// zwischen Anwendung und Dienst. Belegt wird, dass auf diesem Weg kein Aufruf
// hinausging, der den Dienst einen Anbieter fragen ließe (`Agents` mit
// install, update, login oder der Versionsfrage, `CheckUpdate`, `ProbeLlm`,
// `PullImage`), und dass `finish` genau einmal kam.
//
// Der Lauf braucht einen Bildschirm (`make flutter-test-integration`, in CI
// der Job `e2e-xvfb`) und kein Netz. Das Daemon-Log liegt mit
// `HUMANITL_INTEGRATION_LOGS` neben den anderen.

import 'dart:async';
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
// `Override` lebt in riverpod 3 im Nebeneingang `misc.dart`.
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/grpc.dart';
import 'package:humanitl/app.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/connection.dart';
import 'package:humanitl/core/ipc/generated/humanitl/v1/humanitl.pb.dart' as pb;
import 'package:humanitl/core/ipc/grpc_daemon_client.dart';
import 'package:humanitl/core/ui/work_dir_picker.dart';
import 'package:integration_test/integration_test.dart';

/// Der Stellvertreter, der als Programm auf diesem Rechner gefunden wird.
const String standIn = 'claude';

/// Ein Kanal, der jeden Aufruf mit seiner Anfrage mitschreibt.
class RecordingChannel extends ClientChannel {
  /// Der Kanal zum Socket [socket].
  RecordingChannel(String socket)
    : super(
        InternetAddress(socket, type: InternetAddressType.unix),
        port: 0,
        options: const ChannelOptions(
          credentials: ChannelCredentials.insecure(),
        ),
      );

  /// Methode und Anfrage jedes Aufrufs, in der Reihenfolge des Drahts.
  final List<(String, Object?)> calls = <(String, Object?)>[];

  @override
  ClientCall<Q, R> createCall<Q, R>(
    ClientMethod<Q, R> method,
    Stream<Q> requests,
    CallOptions options,
  ) => super.createCall(
    method,
    requests.map((Q request) {
      calls.add((method.path, request));
      return request;
    }),
    options,
  );

  /// Die Aufrufe von [rpc].
  Iterable<Object?> of(String rpc) => calls
      .where(((String, Object?) call) => call.$1.endsWith('/$rpc'))
      .map(((String, Object?) call) => call.$2);
}

/// Was den Dienst einen Anbieter fragen ließe.
List<String> outgoing(RecordingChannel channel) => <String>[
  for (final Object? request in channel.of('Agents'))
    if (request is pb.AgentsRequest)
      if (switch (request.whichOp()) {
        pb.AgentsRequest_Op.install ||
        pb.AgentsRequest_Op.update ||
        pb.AgentsRequest_Op.login => true,
        pb.AgentsRequest_Op.status => request.status.checkVersions,
        _ => false,
      })
        'Agents ${request.whichOp().name}',
  for (final String rpc in <String>['CheckUpdate', 'ProbeLlm', 'PullImage'])
    for (final Object? _ in channel.of(rpc)) rpc,
];

/// Der Hintergrunddienst dieses Laufs in seinem eigenen Baum.
class FreshDaemon {
  FreshDaemon._(this.root, this.process);

  /// Startet `humanitld` über einem leeren Baum mit dem Stellvertreter auf
  /// dem `PATH` und wartet auf den Socket.
  static Future<FreshDaemon> start() async {
    final String repo = Directory.current.path.endsWith('/app')
        ? Directory.current.parent.path
        : Directory.current.path;
    final File binary = File('$repo/daemon/target/debug/humanitld');
    if (!binary.existsSync()) {
      fail('daemon/target/debug/humanitld is missing; run cargo build first');
    }
    // Kurz, damit auch der Proxy-Socket in `sun_path` passt.
    final Directory root = Directory.systemTemp.createTempSync('hon-');
    for (final String path in <String>[
      'run/humanitl',
      'data',
      'config',
      'home',
      'bin',
    ]) {
      Directory('${root.path}/$path').createSync(recursive: true);
    }
    await Process.run('chmod', <String>['700', '${root.path}/run']);
    await Process.run('chmod', <String>['700', '${root.path}/run/humanitl']);
    final File agent = File('${root.path}/bin/$standIn');
    File('/bin/true').copySync(agent.path);
    await Process.run('chmod', <String>['755', agent.path, agent.parent.path]);
    final IOSink? log = _log();
    final Process process = await Process.start(
      binary.path,
      const <String>[],
      environment: <String, String>{
        'XDG_RUNTIME_DIR': '${root.path}/run',
        'XDG_DATA_HOME': '${root.path}/data',
        'XDG_CONFIG_HOME': '${root.path}/config',
        'HOME': '${root.path}/home',
        // Nur der Stellvertreter und die Werkzeuge des Systems: Ein Agent,
        // der auf dem Rechner des Laufs installiert ist, gehört nicht zum
        // frischen Rechner.
        'PATH': '${root.path}/bin:/usr/bin:/bin',
        if (Platform.environment['RUST_LOG'] case final String level)
          'RUST_LOG': level,
      },
      includeParentEnvironment: false,
    );
    final StringBuffer said = StringBuffer();
    void keep(List<int> bytes) {
      said.write(String.fromCharCodes(bytes));
      log?.add(bytes);
    }

    process.stdout.listen(keep);
    process.stderr.listen(keep);
    final FreshDaemon daemon = FreshDaemon._(root, process);
    final DateTime until = DateTime.now().add(const Duration(seconds: 30));
    while (!File(daemon.socket).existsSync() &&
        DateTime.now().isBefore(until)) {
      await Future<void>.delayed(const Duration(milliseconds: 100));
    }
    if (!File(daemon.socket).existsSync()) {
      await daemon.stop();
      fail('humanitld never opened ${daemon.socket}; it said: $said');
    }
    return daemon;
  }

  static IOSink? _log() {
    final String? dir = Platform.environment['HUMANITL_INTEGRATION_LOGS'];
    return dir == null
        ? null
        : File('$dir/onboarding_test.daemon.log').openWrite();
  }

  /// Der Baum des Laufs.
  final Directory root;

  /// Der Prozess.
  final Process process;

  /// Der Socket des Dienstes.
  String get socket => '${root.path}/run/humanitl/daemon.sock';

  /// Das Token neben dem Socket.
  String get token => '${root.path}/run/humanitl/token';

  /// Beendet den Dienst und räumt den Baum weg. `SIGKILL` wie in
  /// queue_freeze_test.dart: Mit `SIGTERM` wartete der Dienst auf die
  /// offenen Ströme der Anwendung und liefe in seine Frist.
  Future<void> stop() async {
    process.kill(ProcessSignal.sigkill);
    await process.exitCode;
    if (root.existsSync()) {
      root.deleteSync(recursive: true);
    }
  }
}

Finder _key(String key) => find.byKey(ValueKey<String>(key));

/// Pumpt, bis [finder] etwas findet, und bricht sonst mit [what] ab.
Future<void> waitFor(
  WidgetTester tester,
  Finder finder, {
  required String what,
  Duration timeout = const Duration(seconds: 30),
}) async {
  final Stopwatch clock = Stopwatch()..start();
  while (clock.elapsed < timeout) {
    await tester.pump(const Duration(milliseconds: 100));
    if (finder.evaluate().isNotEmpty) {
      return;
    }
  }
  fail('$what did not happen within ${timeout.inSeconds}s');
}

Future<void> tapAndWait(
  WidgetTester tester,
  Finder target,
  Finder next, {
  required String what,
}) async {
  await tester.ensureVisible(target);
  await tester.pump();
  await tester.tap(target);
  await waitFor(tester, next, what: what);
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('a fresh machine walks the first-run flow, and nothing asks a '
      'vendor', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final FreshDaemon daemon = await FreshDaemon.start();
    addTearDown(daemon.stop);
    final RecordingChannel channel = RecordingChannel(daemon.socket);
    final GrpcDaemonClient client = GrpcDaemonClient(
      socketPath: daemon.socket,
      tokenPath: daemon.token,
      channel: channel,
    );
    await tester.pumpWidget(
      ProviderScope(
        overrides: <Override>[
          daemonClientProvider.overrideWithValue(client),
          // Der Ordnerdialog des Desktops gehört nicht in diesen Lauf.
          directoryChooserProvider.overrideWithValue(() async => null),
        ],
        child: const HumanitlApp(),
      ),
    );

    // 1: der frische Rechner zeigt die Strecke statt des Startfensters.
    await waitFor(
      tester,
      _key('onboarding-welcome-lead'),
      what: 'screen 1 on a fresh machine',
    );
    expect(_key('start-projects'), findsNothing);

    // 2: die empfohlene Stufe ist vorgewählt.
    await tapAndWait(
      tester,
      _key('onboarding-primary'),
      _key('onboarding-isolation-cards'),
      what: 'screen 2',
    );
    // 3: der Stellvertreter ist auf diesem Rechner gefunden und gewählt.
    await tapAndWait(
      tester,
      _key('onboarding-primary'),
      _key('onboarding-agent-$standIn'),
      what: 'screen 3 with the stand-in',
    );
    expect(
      tester.widget<Text>(_key('onboarding-agent-$standIn-presence')).data,
      'Found on this computer',
    );
    expect(outgoing(channel), isEmpty);

    // 4: nichts zu installieren, das Programm auf diesem Rechner ist bereit.
    await tapAndWait(
      tester,
      _key('onboarding-primary'),
      _key('onboarding-install-$standIn-state'),
      what: 'screen 4',
    );
    expect(
      tester.widget<Text>(_key('onboarding-install-$standIn-state')).data,
      'Ready',
    );

    // 5: `finish`, dann das Ende.
    await tapAndWait(
      tester,
      _key('onboarding-primary'),
      _key('onboarding-ready-command'),
      what: 'screen 5',
    );
    expect(
      tester.widget<Text>(_key('onboarding-ready-command')).data,
      endsWith(' $standIn'),
    );
    final List<pb.OnboardingRequest> finishes = <pb.OnboardingRequest>[
      for (final Object? request in channel.of('Onboarding'))
        if (request is pb.OnboardingRequest &&
            request.whichOp() == pb.OnboardingRequest_Op.finish)
          request,
    ];
    expect(finishes, hasLength(1));
    final List<String> sources = <String>[
      for (final Object? request in channel.of('Agents'))
        if (request is pb.AgentsRequest &&
            request.whichOp() == pb.AgentsRequest_Op.setSource)
          '${request.setSource.agent}=${request.setSource.source}',
    ];
    expect(sources, <String>['$standIn=host']);

    // „Ordner öffnen", der Dialog abgebrochen: das Startfenster.
    await tapAndWait(
      tester,
      _key('onboarding-primary'),
      _key('start-projects'),
      what: 'the start window after the flow',
    );
    expect(_key('onboarding-welcome-lead'), findsNothing);

    // Der ganze Weg, am Draht gemessen.
    expect(outgoing(channel), isEmpty, reason: '${channel.calls.length} calls');

    // Der Dienst fällt hier, solange die Anwendung zusieht, und nicht erst
    // im `addTearDown`: Sonst würfe ein abbestellter Ereignisstrom
    // `DAEMON_001` ins Leere (siehe „Das Ende" in queue_freeze_test.dart).
    final ProviderContainer container = ProviderScope.containerOf(
      tester.element(find.byType(HumanitlApp)),
    );
    await daemon.stop();
    final Stopwatch gone = Stopwatch()..start();
    while (container.read(linkLiveProvider) &&
        gone.elapsed < const Duration(seconds: 15)) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(container.read(linkLiveProvider), isFalse);
    final Stopwatch settle = Stopwatch()..start();
    while (settle.elapsed < const Duration(seconds: 1)) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  });
}
