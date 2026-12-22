/// Cards in rows of equal height, or one below the other (GitHub #274).
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

/// Lays [children] out in rows of [columns] with equal widths, every child as
/// tall as the tallest of its row; below [minWidth] per child all of them in
/// one column.
///
/// One widget for both arrangements on purpose: the children stay where they
/// are in the tree when a window crosses the width between them, so the focus
/// and an opened "Details" survive it. A `Row` of cells that turns into a
/// `Column` builds every card anew.
class EqualRows extends MultiChildRenderObjectWidget {
  /// Creates the rows.
  const EqualRows({
    required this.columns,
    required this.minWidth,
    required this.gap,
    required super.children,
    this.settled = true,
    super.key,
  });

  /// False while something in a child is folded open. That child then grows
  /// alone, and the others keep the height their row had before.
  final bool settled;

  /// How many children stand beside each other where there is room.
  final int columns;

  /// The least width of a child beside another.
  final double minWidth;

  /// The room between two children, in both directions.
  final double gap;

  @override
  RenderEqualRows createRenderObject(BuildContext context) =>
      RenderEqualRows(columns, minWidth, gap, settled);

  @override
  void updateRenderObject(BuildContext context, RenderEqualRows renderObject) =>
      renderObject.update(columns, minWidth, gap, settled);
}

class _CellData extends ContainerBoxParentData<RenderBox> {}

/// The layout of [EqualRows].
class RenderEqualRows extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, _CellData>,
        RenderBoxContainerDefaultsMixin<RenderBox, _CellData> {
  /// Creates the layout.
  RenderEqualRows(this._columns, this._minWidth, this._gap, this._settled);

  int _columns;
  double _minWidth;
  double _gap;
  bool _settled;

  /// The heights of the rows when they were last settled, and the width they
  /// were measured at.
  final Map<int, double> _rowHeights = <int, double>{};
  double _rowWidth = 0;

  /// Takes new measures.
  void update(int columns, double minWidth, double gap, bool settled) {
    if (columns == _columns &&
        minWidth == _minWidth &&
        gap == _gap &&
        settled == _settled) {
      return;
    }
    _columns = columns;
    _minWidth = minWidth;
    _gap = gap;
    _settled = settled;
    markNeedsLayout();
  }

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! _CellData) {
      child.parentData = _CellData();
    }
  }

  @override
  void performLayout() {
    final double width = constraints.maxWidth;
    assert(width.isFinite, 'EqualRows needs a bounded width');
    final int columns = width >= _columns * _minWidth + (_columns - 1) * _gap
        ? _columns
        : 1;
    final double cell = (width - (columns - 1) * _gap) / columns;
    final List<RenderBox> cells = getChildrenAsList();
    if (width != _rowWidth) {
      _rowWidth = width;
      _rowHeights.clear();
    }
    double top = 0;
    for (int at = 0; at < cells.length; at += columns) {
      final List<RenderBox> row = cells.sublist(
        at,
        math.min(at + columns, cells.length),
      );
      double height = 0;
      for (final RenderBox child in row) {
        child.layout(
          BoxConstraints.tightFor(width: cell),
          parentUsesSize: true,
        );
        height = math.max(height, child.size.height);
      }
      if (_settled) {
        _rowHeights[at] = height;
      }
      final double least = _settled ? height : (_rowHeights[at] ?? 0);
      for (int i = 0; i < row.length; i++) {
        if (row[i].size.height < least) {
          row[i].layout(
            BoxConstraints.tightFor(width: cell, height: least),
            parentUsesSize: true,
          );
        }
        (row[i].parentData! as _CellData).offset = Offset(
          i * (cell + _gap),
          top + (at == 0 ? 0 : _gap),
        );
      }
      top += height + (at == 0 ? 0 : _gap);
    }
    size = constraints.constrain(Size(width, top));
  }

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);

  @override
  void paint(PaintingContext context, Offset offset) =>
      defaultPaint(context, offset);
}
