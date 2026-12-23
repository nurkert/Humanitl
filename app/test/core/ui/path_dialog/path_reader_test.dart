// The reader of the path dialog on real folders (#319).

import 'dart:async';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/path_dialog/path_reader.dart';

/// A reader whose links never say what they lead to.
class _StuckLinks extends PathReader {
  _StuckLinks(String home) : super(home: home, start: home);

  @override
  Future<bool> leadsToFolder(String path) => Completer<bool>().future;
}

void main() {
  late Directory dir;
  late PathReader reader;

  setUp(() async {
    dir = await Directory.systemTemp.createTemp('hum-paths');
    addTearDown(() => dir.delete(recursive: true));
    reader = PathReader(home: dir.path, start: dir.path);
    await Directory('${dir.path}/beta').create();
    await Directory('${dir.path}/Alpha').create();
    await File('${dir.path}/file').writeAsString('x');
    await Link('${dir.path}/link').create('${dir.path}/beta');
  });

  test('a path may start with ~, with / or in the home folder', () {
    expect(reader.absolute('~'), dir.path);
    expect(reader.absolute(' ~/beta/ '), '${dir.path}/beta');
    expect(reader.absolute('beta'), '${dir.path}/beta');
    expect(reader.absolute('/etc//ssl/./'), '/etc/ssl');
    expect(reader.absolute('/'), '/');
    expect(reader.display('${dir.path}/beta'), '~/beta');
    expect(reader.display('${dir.path}-other'), '${dir.path}-other');
  });

  test('lists folders first, and a link to a folder is one', () async {
    final List<PathEntry> entries = await reader.entries(dir.path);
    expect(
      <String>[for (final PathEntry e in entries) e.name],
      <String>['Alpha', 'beta', 'link', 'file'],
    );
    expect(entries[2].isFolder, isTrue);
  });

  test('tells a folder, a file, nothing and a closed door apart', () async {
    Future<PathFinding> look(String name, {bool folder = true}) =>
        reader.look('${dir.path}/$name', folder: folder);
    expect(await look('link'), PathFinding.usable);
    expect(await look('file'), PathFinding.notFolder);
    expect(await look('file/deeper'), PathFinding.notFolder);
    expect(await look('beta', folder: false), PathFinding.notFile);
    expect(await look('file', folder: false), PathFinding.usable);
    expect(await look('gone'), PathFinding.missing);

    final String closed = '${dir.path}/beta';
    await Directory('$closed/inside').create();
    await Process.run('chmod', <String>['000', closed]);
    addTearDown(() => Process.run('chmod', <String>['755', closed]));
    if ((await Process.run('id', <String>['-u'])).stdout.toString().trim() ==
        '0') {
      markTestSkipped('root opens every folder');
      return;
    }
    expect(await look('beta'), PathFinding.denied);
    expect(await look('beta/inside'), PathFinding.denied);
    await expectLater(
      reader.entries(closed),
      throwsA(
        isA<FileSystemException>().having(
          PathReader.finding,
          'finding',
          PathFinding.denied,
        ),
      ),
    );
  });

  // Opening a pipe waits for a writer. Mutation proof: open what is no
  // folder, and this never ends.
  test('opens nothing but plain files', () async {
    final String pipe = '${dir.path}/pipe';
    expect((await Process.run('mkfifo', <String>[pipe])).exitCode, 0);
    expect(
      await reader
          .look(pipe, folder: false)
          .timeout(const Duration(seconds: 5)),
      PathFinding.unreadable,
    );
    expect(await reader.look(pipe, folder: true), PathFinding.notFolder);
  });

  test('only what is not there does not exist', () {
    PathFinding of(int code) =>
        PathReader.finding(FileSystemException('', '/a', OSError('', code)));
    expect(of(2), PathFinding.missing);
    for (final int code in <int>[5, 36, 40, 116]) {
      expect(of(code), PathFinding.unreadable, reason: 'errno $code');
    }
  });

  test('a link that does not answer never holds up the list', () async {
    final List<PathEntry> entries = await _StuckLinks(dir.path)
        .entries(dir.path)
        .timeout(const Duration(seconds: 10));
    expect(
      entries.firstWhere((PathEntry e) => e.name == 'link').isFolder,
      isTrue,
    );
    expect(entries, hasLength(4));
  });

  test('says when nobody can save in a folder', () async {
    final String beta = '${dir.path}/beta';
    Future<PathFinding> look() => reader.look(beta, folder: true, toSave: true);
    expect(await look(), PathFinding.usable);
    expect(await Directory(beta).list().isEmpty, isTrue, reason: 'left clean');
    if ((await Process.run('id', <String>['-u'])).stdout.toString().trim() ==
        '0') {
      markTestSkipped('root writes everywhere');
      return;
    }
    await Process.run('chmod', <String>['555', beta]);
    addTearDown(() => Process.run('chmod', <String>['755', beta]));
    expect(await look(), PathFinding.notWritable);
    expect(await reader.look(beta, folder: true), PathFinding.usable);
  });

  // Mutation proof: create the file without `exclusive`, and three writers at
  // once share one name.
  test('a new file never takes a name in use', () async {
    await File('${dir.path}/a.har').writeAsString('mine');
    // A dangling link is a name in use too.
    await Link('${dir.path}/a-2.har').create('${dir.path}/elsewhere');
    final List<File> written = await Future.wait(<Future<File>>[
      for (int n = 0; n < 3; n++)
        writeNewFile('${dir.path}/', 'a.har', <int>[n]),
    ]);
    expect(written.map((File f) => f.path).toSet(), <String>{
      for (int n = 3; n < 6; n++) '${dir.path}/a-$n.har',
    });
    expect(await File('${dir.path}/a.har').readAsString(), 'mine');
    expect(File('${dir.path}/elsewhere').existsSync(), isFalse);
  });
}
