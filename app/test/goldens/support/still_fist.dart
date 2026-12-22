// Die ASCII-Faust für Tests (GitHub #274): ihr Modell liegt sofort da, und
// ihre Bilder entstehen ohne Isolate, denn ein Isolate braucht echte Zeit,
// und ein Widget-Test läuft auf einer gestellten Uhr.
library;

import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:humanitl/core/ui/ascii_fist/fist_model.dart';

/// Computes a picture at once.
Future<FistCells> immediateFistRenderer(
  FistModel model,
  double turn,
  int cols,
  int rows,
) async => model.cells(turn, cols, rows);

/// [child] below a bundle that holds the model of the fist.
Widget withFistModel(Widget child) =>
    DefaultAssetBundle(bundle: _FistBundle(), child: child);

class _FistBundle extends AssetBundle {
  static final Uint8List _model = File('../assets/brand/ascii_fist.json')
      .readAsBytesSync();

  @override
  Future<ByteData> load(String key) async => ByteData.sublistView(_model);

  @override
  Future<String> loadString(String key, {bool cache = true}) async =>
      utf8.decode(_model);

  @override
  Future<T> loadStructuredData<T>(
    String key,
    Future<T> Function(String value) parser,
  ) => throw UnimplementedError(key);
}
