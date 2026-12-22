/// The rotating ASCII fist as a widget (GitHub #275): the brand mark of the
/// boot animation of `humanitl go`, here as a quiet background.
///
/// Model, light and colours come from `assets/brand/ascii_fist.json` through
/// `fist_model.dart`; this file only decides when a picture is drawn and how
/// it reaches the canvas.
library;

import 'dart:async';
import 'dart:isolate';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../ui.dart';
import 'fist_model.dart';

/// Computes one picture of [model] after [turn] turns.
typedef FistRenderer = Future<FistCells> Function(
  FistModel model,
  double turn,
  int cols,
  int rows,
);

/// Computes on another isolate: a picture at background size takes longer
/// than a frame of the interface has.
Future<FistCells> isolateFistRenderer(
  FistModel model,
  double turn,
  int cols,
  int rows,
) => Isolate.run(() => model.cells(turn, cols, rows));

/// The ASCII fist, centred and as large as its box allows.
///
/// **Size and detail are two things.** The box the parent gives decides the
/// size on screen; [rows] decides how many lines of glyphs the fist has. A
/// resize only scales the glyphs and computes nothing.
///
/// **Cheap while it turns.** A turn has a fixed number of pictures. Each is
/// computed once, on another isolate and one at a time, and kept; after the
/// first turn nothing is computed any more. A timer moves from picture to
/// picture, at most [maxFramesPerSecond] times a second, so between two
/// pictures the engine has nothing to do. If a picture is not ready yet the
/// fist waits for it instead of jumping. A [RepaintBoundary] keeps the repaint
/// to the fist, and every glyph is a copy from one small atlas.
///
/// **Bounded memory.** The kept pictures hold at most [maxCachedCells] cells
/// together. A fist with so many rows that a whole turn does not fit keeps
/// the pictures it needs next and computes the others again on the next turn.
///
/// **Size.** It fills the box of its parent. Where the parent leaves a side
/// unbounded, as a [Row], a [Column] or a scroll view does, that side takes
/// the natural size of [naturalColumnWidth] logical pixels per column.
///
/// **Errors stay quiet.** A model that does not load or a renderer that
/// fails is reported to [FlutterError.reportError] and leaves the fist empty;
/// the screen around it goes on.
///
/// **It stops when nobody looks.** Without [turnDuration], under
/// [HReducedMotion], below a [TickerMode] that is off and while the window is
/// not in front there is no timer; the last picture stays. Under reduced
/// motion that is the picture at [turn]. With [restAfter] it also rests once
/// neither pointer nor key was used for that long, and goes on with the next
/// touch.
///
/// **It stands still without a graphics card.** A frame of the engine paints
/// the whole window again, not the fist alone. With software rendering that
/// takes most of a processor core even at a few pictures a second, so once
/// [slowFrames] frames took longer than [slowRaster] at the median, the fist
/// keeps the picture it shows.
///
/// Decorative: no semantics and no pointer events.
class AsciiFist extends StatefulWidget {
  /// Creates the fist.
  const AsciiFist({
    this.rows = 48,
    this.turn = 0,
    this.turnDuration,
    this.opacity = 1,
    this.tint,
    this.glyphScale = 1,
    this.renderer = isolateFistRenderer,
    this.restAfter,
    super.key,
  }) : assert(rows > 0, 'a picture needs rows'),
       assert(opacity >= 0 && opacity <= 1, 'opacity lies between 0 and 1');

  /// Lines of glyphs.
  final int rows;

  /// The angle in turns: where the rotation starts, and what the still
  /// picture shows. 0 is the front, 0.25 a side.
  final double turn;

  /// How long one turn takes; `null` stands still.
  final Duration? turnDuration;

  /// How strongly it is painted, from 0 to 1.
  final double opacity;

  /// A colour laid over every tone of the model, as strong as its alpha says;
  /// null keeps the tones. At low [opacity] the dark browns of the shading
  /// read as grey; a wash of the brand yellow keeps them warm, and the
  /// density of the glyphs still carries the shading.
  final Color? tint;

  /// The size of a glyph in its cell. Above 1 the glyphs close the gap
  /// between two lines, which otherwise reads as a scan line; what leaves the
  /// cell is cut.
  final double glyphScale;

  /// Computes the pictures. A widget test passes its own: an isolate needs
  /// real time, and a widget test runs on a fake clock.
  final FistRenderer renderer;

  /// How long without a pointer or a key until it rests, at most twice as
  /// long; null never rests.
  final Duration? restAfter;

  /// Frames measured before the fist decides whether this machine can carry
  /// it. The first [slowFrames] do not count: they build the shaders.
  static const int slowFrames = 8;

  /// What a frame may take on the way to the screen. A graphics card needs a
  /// millisecond or two, software rendering forty and more.
  static const Duration slowRaster = Duration(milliseconds: 20);

  /// Pictures per second at most.
  static const int maxFramesPerSecond = 12;

  /// Pictures per turn at most: three degrees from one to the next.
  static const int maxFramesPerTurn = 120;

  /// Cells all kept pictures hold together at most; a cell takes two bytes.
  /// A whole turn at 48 rows takes a fifth of it.
  static const int maxCachedCells = 1 << 21;

  /// Width of a column on a side the parent leaves unbounded, in logical
  /// pixels.
  static const double naturalColumnWidth = 8;

  @override
  State<AsciiFist> createState() => AsciiFistState();
}

/// The state of an [AsciiFist]; public for [isTurning] in tests.
class AsciiFistState extends State<AsciiFist> {
  final ValueNotifier<FistCells?> _shown = ValueNotifier<FistCells?>(null);
  late final AppLifecycleListener _lifecycle;
  FistModel? _model;
  Timer? _timer;
  bool _visible = true;

  /// The pictures of one turn, filled as they are needed.
  List<FistCells?> _frames = <FistCells?>[null];
  int _step = 0;

  /// Counts the sets of pictures, so a late one of an old set is dropped.
  int _set = 0;
  bool _busy = false;

  /// Whether the renderer failed for the current set; then nothing is
  /// computed until the set changes.
  bool _failed = false;

  /// Fires every [AsciiFist.restAfter] while the fist turns, and rests it
  /// when nothing was touched since the last time.
  Timer? _rest;
  bool _touched = false;
  bool _resting = false;

  /// The raster times of the frames while it turns, in microseconds.
  final List<int> _raster = <int>[];
  bool _slow = false;

  /// Cells in [_frames] together.
  int _cached = 0;

  /// Whether the fist moves right now.
  @visibleForTesting
  bool get isTurning => _timer != null;

  /// The picture on screen.
  @visibleForTesting
  FistCells? get shown => _shown.value;

  /// Cells the kept pictures hold together.
  @visibleForTesting
  int get cachedCells => _cached;

  @override
  void initState() {
    super.initState();
    _visible = _isVisible(WidgetsBinding.instance.lifecycleState);
    _lifecycle = AppLifecycleListener(
      onStateChange: (AppLifecycleState state) {
        _visible = _isVisible(state);
        _sync();
      },
    );
    _frames = _emptyTurn();
    GestureBinding.instance.pointerRouter.addGlobalRoute(_onPointer);
    HardwareKeyboard.instance.addHandler(_onKey);
    SchedulerBinding.instance.addTimingsCallback(_onTimings);
  }

  void _onPointer(PointerEvent event) => _touch();

  bool _onKey(KeyEvent event) {
    _touch();
    return false;
  }

  void _touch() {
    _touched = true;
    if (_resting) {
      _resting = false;
      _sync();
    }
  }

  void _onTimings(List<FrameTiming> timings) {
    for (final FrameTiming timing in timings) {
      addRasterTime(timing.rasterDuration);
    }
  }

  /// Takes the time one frame took to reach the screen, and stops the fist
  /// for good when this machine paints too slowly to carry it.
  @visibleForTesting
  void addRasterTime(Duration time) {
    if (_slow || _timer == null) {
      return;
    }
    _raster.add(time.inMicroseconds);
    if (_raster.length < 2 * AsciiFist.slowFrames) {
      return;
    }
    final List<int> counted = _raster.sublist(AsciiFist.slowFrames)..sort();
    _raster.removeRange(AsciiFist.slowFrames, _raster.length);
    if (counted[counted.length ~/ 2] > AsciiFist.slowRaster.inMicroseconds) {
      _slow = true;
      _sync();
    }
  }

  void _restIfUntouched() {
    if (!_touched) {
      _resting = true;
      _sync();
    }
    _touched = false;
  }

  /// Only a window in front: one without focus (`inactive`) is on screen, but
  /// the person works elsewhere.
  static bool _isVisible(AppLifecycleState? state) => switch (state) {
    null || AppLifecycleState.resumed => true,
    AppLifecycleState.inactive ||
    AppLifecycleState.hidden ||
    AppLifecycleState.paused ||
    AppLifecycleState.detached => false,
  };

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_model == null) {
      unawaited(_load(DefaultAssetBundle.of(context)));
    }
    _sync();
  }

  @override
  void didUpdateWidget(AsciiFist oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.rows != widget.rows ||
        oldWidget.turn != widget.turn ||
        oldWidget.renderer != widget.renderer ||
        _framesPerTurn(oldWidget.turnDuration) !=
            _framesPerTurn(widget.turnDuration)) {
      _frames = _emptyTurn();
      _cached = 0;
      _step = 0;
      _set++;
      _busy = false;
      _failed = false;
    }
    if (oldWidget.turnDuration != widget.turnDuration) {
      _stop();
    }
    _sync();
  }

  @override
  void dispose() {
    _stop();
    GestureBinding.instance.pointerRouter.removeGlobalRoute(_onPointer);
    HardwareKeyboard.instance.removeHandler(_onKey);
    SchedulerBinding.instance.removeTimingsCallback(_onTimings);
    _lifecycle.dispose();
    _shown.dispose();
    super.dispose();
  }

  Future<void> _load(AssetBundle bundle) async {
    final FistModel model;
    try {
      model = FistModel.parse(await bundle.loadString(fistAsset));
    } on Object catch (error, stack) {
      _report(error, stack, 'loading the model');
      return;
    }
    if (!mounted || _model != null) {
      return;
    }
    setState(() => _model = model);
    _sync();
  }

  static void _report(Object error, StackTrace stack, String doing) {
    FlutterError.reportError(
      FlutterErrorDetails(
        exception: error,
        stack: stack,
        library: 'humanitl ascii fist',
        context: ErrorDescription('while $doing'),
      ),
    );
  }

  static int _framesPerTurn(Duration? turn) {
    if (turn == null || turn <= Duration.zero) {
      return 1;
    }
    final int most = turn.inMilliseconds * AsciiFist.maxFramesPerSecond ~/ 1000;
    return most.clamp(1, AsciiFist.maxFramesPerTurn);
  }

  List<FistCells?> _emptyTurn() =>
      List<FistCells?>.filled(_framesPerTurn(widget.turnDuration), null);

  void _stop() {
    _timer?.cancel();
    _timer = null;
    _rest?.cancel();
    _rest = null;
  }

  /// Starts or stops the timer to match the widget, the motion setting and
  /// the visibility, and asks for the picture that is missing.
  void _sync() {
    final bool reduced = HReducedMotion.of(context);
    final bool moving =
        _model != null &&
        !_failed &&
        _visible &&
        !_resting &&
        !_slow &&
        _frames.length > 1 &&
        !reduced &&
        TickerMode.valuesOf(context).enabled;
    if (!moving) {
      _stop();
      if (reduced) {
        // Always the same still picture, not the one at which the setting
        // happened to change.
        _step = 0;
      }
    } else {
      _timer ??= Timer.periodic(
        widget.turnDuration! ~/ _frames.length,
        (_) => _advance(),
      );
      if (widget.restAfter case final Duration after) {
        _rest ??= Timer.periodic(after, (_) => _restIfUntouched());
      }
    }
    _show();
  }

  void _advance() {
    final int next = (_step + 1) % _frames.length;
    if (_frames[next] != null) {
      _step = next;
    }
    _show();
  }

  /// Puts the picture of the current step on screen, and computes it or,
  /// while the fist turns, the next one if it is missing.
  void _show() {
    final FistCells? now = _frames[_step];
    if (now != null) {
      _shown.value = now;
    }
    if (now == null) {
      unawaited(_compute(_step));
    } else if (_timer != null) {
      final int next = (_step + 1) % _frames.length;
      if (_frames[next] == null) {
        unawaited(_compute(next));
      }
    }
  }

  Future<void> _compute(int step) async {
    final FistModel? model = _model;
    if (model == null || _busy || _failed) {
      return;
    }
    _busy = true;
    final int set = _set;
    final FistCells cells;
    try {
      cells = await widget.renderer(
        model,
        widget.turn + step / _frames.length,
        model.columnsFor(widget.rows),
        widget.rows,
      );
    } on Object catch (error, stack) {
      if (mounted && set == _set) {
        _failed = true;
        _stop();
        _report(error, stack, 'computing a picture');
      }
      return;
    } finally {
      // A late answer of an old set leaves the busy flag alone: it belongs
      // to the computation of the new set by now.
      if (set == _set) {
        _busy = false;
      }
    }
    if (!mounted || set != _set) {
      return;
    }
    _keep(step, cells);
    _show();
  }

  /// Keeps [cells] for [step] and, past [AsciiFist.maxCachedCells], drops
  /// the pictures needed last: those just behind the current step.
  void _keep(int step, FistCells cells) {
    _frames[step] = cells;
    _cached += cells.glyphs.length;
    final int count = _frames.length;
    final int next = (_step + 1) % count;
    for (
      int back = 1;
      back < count && _cached > AsciiFist.maxCachedCells;
      back++
    ) {
      final int at = (_step - back) % count;
      final FistCells? old = _frames[at];
      if (old == null || at == step || at == next) {
        continue;
      }
      _frames[at] = null;
      _cached -= old.glyphs.length;
    }
  }

  /// The whole box where it is bounded, the natural size where it is not.
  Size _sizeIn(BoxConstraints constraints, FistModel? model) {
    final int cols = model?.columnsFor(widget.rows) ?? widget.rows * 2;
    final double aspect = model?.cellAspect ?? 2;
    final double width = constraints.hasBoundedWidth
        ? constraints.maxWidth
        : cols * AsciiFist.naturalColumnWidth;
    final double height = constraints.hasBoundedHeight
        ? constraints.maxHeight
        : widget.rows * aspect * AsciiFist.naturalColumnWidth;
    return constraints.constrain(Size(width, height));
  }

  @override
  Widget build(BuildContext context) {
    final FistModel? model = _model;
    return IgnorePointer(
      child: ExcludeSemantics(
        child: RepaintBoundary(
          child: LayoutBuilder(
            builder: (BuildContext context, BoxConstraints constraints) {
              final Size size = _sizeIn(constraints, model);
              return SizedBox.fromSize(
                size: size,
                child: model == null
                    ? null
                    : _FistCanvas(
                        model: model,
                        cells: _shown,
                        opacity: widget.opacity,
                        tint: widget.tint,
                        glyphScale: widget.glyphScale,
                        devicePixelRatio:
                            MediaQuery.maybeDevicePixelRatioOf(context) ?? 1,
                      ),
              );
            },
          ),
        ),
      ),
    );
  }
}

/// The colours of [model] as `0xRRGGBB` under [tint].
List<int> tintedTones(FistModel model, Color? tint) => tint == null
    ? model.colours
    : <int>[
        for (final int tone in model.colours)
          Color.alphaBlend(tint, Color(0xFF000000 | tone)).toARGB32() &
              0xFFFFFF,
      ];

/// Owns the glyph atlas of the painter, which has to be disposed of.
class _FistCanvas extends StatefulWidget {
  const _FistCanvas({
    required this.model,
    required this.cells,
    required this.opacity,
    required this.tint,
    required this.glyphScale,
    required this.devicePixelRatio,
  });

  final FistModel model;
  final ValueListenable<FistCells?> cells;
  final double opacity;
  final Color? tint;
  final double glyphScale;
  final double devicePixelRatio;

  @override
  State<_FistCanvas> createState() => _FistCanvasState();
}

class _FistCanvasState extends State<_FistCanvas> {
  final _GlyphAtlas _atlas = _GlyphAtlas();

  @override
  void dispose() {
    _atlas.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => CustomPaint(
    size: Size.infinite,
    painter: _FistPainter(
      model: widget.model,
      cells: widget.cells,
      opacity: widget.opacity,
      tint: widget.tint,
      glyphScale: widget.glyphScale,
      devicePixelRatio: widget.devicePixelRatio,
      atlas: _atlas,
    ),
  );
}

/// The glyphs of the ramp in white, side by side in one image.
class _GlyphAtlas {
  ui.Image? _image;
  Size _cell = Size.zero;
  double _scale = 1;

  /// The image for glyph cells of [cell] device pixels with glyphs of
  /// [scale], drawn anew only when one of them changes.
  ui.Image of(List<String> ramp, Size cell, double scale) {
    final ui.Image? kept = _image;
    if (kept != null && _cell == cell && _scale == scale) {
      return kept;
    }
    kept?.dispose();
    final ui.PictureRecorder recorder = ui.PictureRecorder();
    final Canvas canvas = Canvas(recorder);
    final TextStyle style = HType.monoBase.copyWith(
      color: const Color(0xFFFFFFFF),
      fontSize: scale * cell.width / HSize.monoAdvance,
      height: 1,
      letterSpacing: 0,
    );
    for (int i = 1; i < ramp.length; i++) {
      final TextPainter glyph = TextPainter(
        text: TextSpan(text: ramp[i], style: style),
        textDirection: TextDirection.ltr,
      )..layout();
      canvas
        ..save()
        ..clipRect(Offset(i * cell.width, 0) & cell);
      glyph.paint(
        canvas,
        Offset(
          i * cell.width + (cell.width - glyph.width) / 2,
          (cell.height - glyph.height) / 2,
        ),
      );
      canvas.restore();
      glyph.dispose();
    }
    final ui.Picture picture = recorder.endRecording();
    final ui.Image image = picture.toImageSync(
      (cell.width * ramp.length).ceil(),
      cell.height.ceil(),
    );
    picture.dispose();
    _cell = cell;
    _scale = scale;
    return _image = image;
  }

  void dispose() => _image?.dispose();
}

class _FistPainter extends CustomPainter {
  _FistPainter({
    required this.model,
    required this.cells,
    required this.opacity,
    required this.tint,
    required this.glyphScale,
    required this.devicePixelRatio,
    required this.atlas,
  }) : super(repaint: cells);

  final FistModel model;
  final ValueListenable<FistCells?> cells;
  final double opacity;
  final Color? tint;
  final double glyphScale;
  final double devicePixelRatio;
  final _GlyphAtlas atlas;

  @override
  void paint(Canvas canvas, Size size) {
    final FistCells? now = cells.value;
    if (now == null || size.isEmpty || opacity == 0) {
      return;
    }
    // Whole device pixels per glyph, so every copy from the atlas is sharp.
    final double fit = math.min(
      size.width / now.cols,
      size.height / (now.rows * model.cellAspect),
    );
    final double wide = math.max(1, (fit * devicePixelRatio).floorToDouble());
    final Size glyph = Size(wide, (wide * model.cellAspect).roundToDouble());
    final double cellWidth = glyph.width / devicePixelRatio;
    final double cellHeight = glyph.height / devicePixelRatio;
    final double left = (size.width - cellWidth * now.cols) / 2;
    final double top = (size.height - cellHeight * now.rows) / 2;

    int drawn = 0;
    for (final int index in now.glyphs) {
      if (index > 0) {
        drawn++;
      }
    }
    final int alpha = (opacity * 255).round() << 24;
    final List<int> tones = tintedTones(model, tint);
    final Float32List transforms = Float32List(drawn * 4);
    final Float32List sources = Float32List(drawn * 4);
    final Int32List colours = Int32List(drawn);
    int at = 0;
    for (int row = 0; row < now.rows; row++) {
      for (int col = 0; col < now.cols; col++) {
        final int cell = row * now.cols + col;
        final int index = now.glyphs[cell];
        if (index == 0) {
          continue;
        }
        transforms[4 * at] = 1 / devicePixelRatio;
        transforms[4 * at + 2] = left + col * cellWidth;
        transforms[4 * at + 3] = top + row * cellHeight;
        sources[4 * at] = index * glyph.width;
        sources[4 * at + 2] = (index + 1) * glyph.width;
        sources[4 * at + 3] = glyph.height;
        colours[at] = alpha | tones[now.tones[cell]];
        at++;
      }
    }
    canvas.drawRawAtlas(
      atlas.of(model.ramp, glyph, glyphScale),
      transforms,
      sources,
      colours,
      BlendMode.modulate,
      null,
      Paint()..filterQuality = FilterQuality.none,
    );
  }

  @override
  bool shouldRepaint(_FistPainter oldDelegate) =>
      oldDelegate.model != model ||
      oldDelegate.cells != cells ||
      oldDelegate.opacity != opacity ||
      oldDelegate.tint != tint ||
      oldDelegate.glyphScale != glyphScale ||
      oldDelegate.devicePixelRatio != devicePixelRatio;
}
