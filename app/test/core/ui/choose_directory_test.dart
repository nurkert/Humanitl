// HUM-379: on macOS the folder dialog comes from the Runner, which allows new
// folders.

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/ui/path_dialog/path_chooser.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('macOS asks the Runner and passes the title on', () async {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    MethodCall? seen;
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(folderChannel, (MethodCall call) async {
          seen = call;
          return '/Users/me/new';
        });
    final ProviderContainer container = ProviderContainer();
    addTearDown(container.dispose);
    final String? chosen = await container
        .read(pathDialogsProvider.notifier)
        .choose(const PathQuestion(PathKind.folder, title: 'Where'));
    debugDefaultTargetPlatformOverride = null;
    expect(chosen, '/Users/me/new');
    expect(seen?.method, 'chooseFolder');
    expect((seen?.arguments as Map<Object?, Object?>)['title'], 'Where');
  });
}
