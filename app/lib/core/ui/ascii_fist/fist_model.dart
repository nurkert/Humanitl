/// The ASCII fist as a model: a distance field of simple bodies, sampled with
/// rays (GitHub #275).
///
/// Bodies, light, glyph ramp and colours are not here but in
/// `assets/brand/ascii_fist.json` at the root of the repository; the app
/// bundles the copy [fistAsset] that `tools/splash_fist.py` writes. The boot
/// animation of `humanitl go` reads the same file
/// (`daemon/bin/humanitl/src/splash/fist.rs`).
///
/// **The same picture to the last bit.** This file and `fist.rs` are one
/// computation written twice. Both use only doubles with `+ - * /`, `sqrt`
/// and comparisons, which IEEE 754 rounds the same everywhere, in the same
/// order. Sine and cosine are an own series and powers a product, because the
/// last bit of the platform's `sin` and `pow` depends on the platform. Both
/// sides check against `assets/brand/ascii_fist.frames.json`; whoever
/// rearranges something here rearranges it there.
///
/// No Flutter import: the frames are computed on another isolate.
library;

import 'dart:convert';
import 'dart:math' as math;
import 'dart:typed_data';

/// The bundled copy of the model, byte for byte the source in `assets/brand/`
/// (`make fist-lint`).
const String fistAsset = 'assets/brand/ascii_fist.json';

const String _format = 'humanitl.ascii_fist/1';

/// A pixel without fist. Levels lie between 0 and 1.
const double fistMiss = -1;

const double _far = 1e9;
const double _tau = 2 * math.pi;

const int _capsule = 0;
const int _ellipsoid = 1;
const int _box = 2;

/// Numbers per body in [FistModel._bodies]: kind, centre, reach, stretch,
/// blend and up to nine numbers of the shape.
const int _stride = 16;

/// One picture: two square pixels on top of each other per cell.
final class FistFrame {
  /// Creates a frame from its levels.
  const FistFrame(this.cols, this.rows, this.pixels);

  /// Cells per row.
  final int cols;

  /// Rows of cells.
  final int rows;

  /// The levels, row by row, `2 * rows` rows; [fistMiss] without fist.
  final Float64List pixels;

  /// The level of one pixel; [row] counts half cells.
  double pixel(int col, int row) => pixels[row * cols + col];

  /// The level of a whole cell: the mean of its two pixels, the background
  /// counting as dark.
  double cell(int col, int row) {
    final double top = pixel(col, 2 * row);
    final double bottom = pixel(col, 2 * row + 1);
    if (top < 0 && bottom < 0) {
      return fistMiss;
    }
    return (_larger(top, 0) + _larger(bottom, 0)) / 2;
  }
}

/// One picture as the painter needs it: per cell the index of the glyph in
/// [FistModel.ramp] (0 is empty) and of the colour in [FistModel.colours].
final class FistCells {
  /// Creates the cells of one picture.
  const FistCells(this.cols, this.rows, this.glyphs, this.tones);

  /// Cells per row.
  final int cols;

  /// Rows of cells.
  final int rows;

  /// The glyph of each cell, row by row.
  final Uint8List glyphs;

  /// The colour step of each cell, row by row.
  final Uint8List tones;
}

/// The fist with everything that decides its picture.
final class FistModel {
  FistModel._({
    required this.ramp,
    required this.colours,
    required this._bodies,
    required this._light,
    required this._tilt,
    required this._cellAspect,
    required this._margin,
    required this._steps,
    required this._hitEps,
    required this._relax,
    required this._normalEps,
    required this._edgeContrast,
    required this._edgeOffset,
    required this._fadeLow,
    required this._fadeHigh,
    required this._reachX,
    required this._low,
    required this._high,
    required this._slack,
    required this._specPower,
    required this._rimPower,
    required this._aoSamples,
    required this._shadowSteps,
  });

  /// Reads a model in the format of [fistAsset].
  ///
  /// Throws a [FormatException] on another format, on a missing or wrongly
  /// typed value, a list of the wrong length, a colour that is not
  /// `#RRGGBB`, a ramp of fewer than two characters or no colour steps: the
  /// same files the splash refuses (`fist.rs`, `Model::parse`).
  factory FistModel.parse(String source) {
    try {
      return FistModel._read(source);
    } on TypeError catch (error) {
      throw FormatException('not a valid $_format model: $error');
    }
  }

  factory FistModel._read(String source) {
    final Map<String, dynamic> file =
        jsonDecode(source) as Map<String, dynamic>;
    if (file['format'] != _format) {
      throw FormatException('not $_format', file['format']);
    }
    final Map<String, dynamic> r = file['renderer'] as Map<String, dynamic>;
    final Map<String, dynamic> march = r['march'] as Map<String, dynamic>;
    final Map<String, dynamic> edge = r['edge'] as Map<String, dynamic>;
    final Map<String, dynamic> bounds = r['bounds'] as Map<String, dynamic>;
    final Map<String, dynamic> light = r['light'] as Map<String, dynamic>;
    final List<double> fade = _numbers(r, 'fade_y', 2);
    final List<double> reachY = _numbers(bounds, 'reach_y', 2);
    // The splash writes its caption in this colour; read here so that both
    // refuse the same files.
    _hex(r['brand'] as String);
    return FistModel._(
      ramp: _ramp(r['ramp'] as String),
      colours: _colours(
        r['colour_stops'] as List<dynamic>,
        _count(r, 'colour_steps'),
      ),
      bodies: _readBodies(file['primitives'] as List<dynamic>),
      light: Float64List.fromList(<double>[
        ..._numbers(light, 'key_dir', 3),
        ..._numbers(light, 'rim_dir', 3),
        _number(light, 'key'),
        _number(light, 'ambient'),
        _number(light, 'spec'),
        _number(light, 'rim'),
        _number(light, 'ao_dist'),
        _number(light, 'ao_strength'),
        _number(light, 'ao_falloff'),
        _number(light, 'shadow_lift'),
        _number(light, 'shadow_start'),
        ..._numbers(light, 'shadow_step', 2),
        _number(light, 'shadow_dist'),
        _number(light, 'shadow_softness'),
        _number(light, 'shadow_floor'),
      ]),
      tilt: _number(r, 'tilt'),
      cellAspect: _number(r, 'cell_aspect'),
      margin: _number(r, 'margin'),
      steps: _count(march, 'steps'),
      hitEps: _number(march, 'hit_eps'),
      relax: _number(march, 'relax'),
      normalEps: _number(r, 'normal_eps'),
      edgeContrast: _number(edge, 'contrast'),
      edgeOffset: _number(edge, 'offset'),
      fadeLow: fade[0],
      fadeHigh: fade[1],
      reachX: _number(bounds, 'reach_x'),
      low: reachY[0],
      high: reachY[1],
      slack: _number(march, 'slack'),
      specPower: _count(light, 'spec_power'),
      rimPower: _count(light, 'rim_power'),
      aoSamples: _count(light, 'ao_samples'),
      shadowSteps: _count(light, 'shadow_steps'),
    );
  }

  /// The glyphs, dark to bright, one character (code point) each; the first
  /// one is the background.
  final List<String> ramp;

  /// The colour of each step as 0xRRGGBB, dark to bright.
  final List<int> colours;

  final Float64List _bodies;
  final Float64List _light;
  final double _tilt;
  final double _cellAspect;
  final double _margin;
  final int _steps;
  final double _hitEps;
  final double _relax;
  final double _normalEps;
  final double _edgeContrast;
  final double _edgeOffset;
  final double _fadeLow;
  final double _fadeHigh;
  final double _reachX;
  final double _low;
  final double _high;

  /// How far beside its enclosing sphere, beyond its blend, a body still
  /// counts for a ray.
  final double _slack;
  final int _specPower;
  final int _rimPower;
  final int _aoSamples;
  final int _shadowSteps;

  /// Height of a cell divided by its width.
  double get cellAspect => _cellAspect;

  /// The columns a picture of [rows] rows needs, so that the height decides
  /// the size of the fist and no column beside it stays empty for nothing.
  int columnsFor(int rows) =>
      math.max(1, (2 * _reachX / (_high - _low) * rows * _cellAspect).ceil());

  /// The index in [ramp] for a level: the background only without fist, so a
  /// dark place never looks like a hole.
  int glyph(double level) =>
      level < 0 ? 0 : 1 + _nearest(level, ramp.length - 2);

  /// The index in [colours] for a level.
  int tone(double level) => _nearest(_larger(level, 0), colours.length - 1);

  /// The picture after [turn] turns, reduced to glyphs and colours.
  FistCells cells(double turn, int cols, int rows) {
    final FistFrame picture = frame(turn, cols, rows);
    final Uint8List glyphs = Uint8List(cols * rows);
    final Uint8List tones = Uint8List(cols * rows);
    for (int row = 0; row < rows; row++) {
      for (int col = 0; col < cols; col++) {
        final double level = picture.cell(col, row);
        glyphs[row * cols + col] = glyph(level);
        tones[row * cols + col] = tone(level);
      }
    }
    return FistCells(cols, rows, glyphs, tones);
  }

  /// The picture after [turn] turns, [cols] by [rows] cells.
  ///
  /// One ray meets the centre of every pixel. Where two neighbours differ a
  /// lot, at the outline and in the creases, four rays replace the one.
  FistFrame frame(double turn, int cols, int rows) {
    final int height = 2 * rows;
    if (cols <= 0 || rows <= 0) {
      return FistFrame(cols, rows, Float64List(0));
    }
    final _View view = _View(this, turn);
    final double pixel = _cellAspect / 2;
    final double scale = _larger(
      2.0 * _reachX / (cols * _margin),
      (_high - _low) / (height * pixel * _margin),
    );
    final double middle = (_high + _low) / 2.0;
    double ray(int col, int row, double dx, double dy) {
      final double sx = (col + 0.5 + dx - cols / 2.0) * scale;
      final double sy = middle - (row + 0.5 + dy - rows) * pixel * scale;
      return view.trace(sx, sy);
    }

    final Float64List coarse = Float64List(cols * height);
    for (int row = 0; row < height; row++) {
      for (int col = 0; col < cols; col++) {
        coarse[row * cols + col] = ray(col, row, 0, 0);
      }
    }
    bool differs(double a, double b) =>
        (a < 0) != (b < 0) || a - b > _edgeContrast || b - a > _edgeContrast;
    final Float64List pixels = Float64List.fromList(coarse);
    final double o = _edgeOffset;
    for (int row = 0; row < height; row++) {
      for (int col = 0; col < cols; col++) {
        final int at = row * cols + col;
        final double own = coarse[at];
        final bool edge =
            (col > 0 && differs(own, coarse[at - 1])) ||
            (col + 1 < cols && differs(own, coarse[at + 1])) ||
            (row > 0 && differs(own, coarse[at - cols])) ||
            (row + 1 < height && differs(own, coarse[at + cols]));
        if (!edge) {
          continue;
        }
        double sum = 0;
        int hits = 0;
        for (int corner = 0; corner < 4; corner++) {
          final double level = ray(
            col,
            row,
            corner.isEven ? -o : o,
            corner < 2 ? -o : o,
          );
          if (level >= 0) {
            sum += level;
            hits++;
          }
        }
        pixels[at] = hits >= 2 ? sum / 4.0 : fistMiss;
      }
    }
    return FistFrame(cols, rows, pixels);
  }
}

/// The viewer at one turn, in the axes of the model.
///
/// The three lists hold the bodies that can matter for the current ray, for
/// the surroundings of its hit and for the way from there to the light; all
/// others lie too far beside. Most often it is a handful out of thirty, and
/// beside the fist none, which carries most of the speed.
final class _View {
  factory _View(FistModel model, double turn) {
    final (double sy, double cy) = fistSinCos(turn);
    final (double st, double ct) = fistSinCos(model._tilt / _tau);
    final Float64List axes = Float64List.fromList(<double>[
      cy, 0.0, sy, // right
      -(st * sy), ct, st * cy, // up
      -(ct * sy), -st, ct * cy, // ahead
    ]);
    (double, double, double) turned((double, double, double) v) => (
      axes[0] * v.$1 + axes[3] * v.$2 + axes[6] * v.$3,
      axes[1] * v.$1 + axes[4] * v.$2 + axes[7] * v.$3,
      axes[2] * v.$1 + axes[5] * v.$2 + axes[8] * v.$3,
    );
    final Float64List l = model._light;
    final (double, double, double) key = _unit(l[0], l[1], l[2]);
    return _View._(
      model,
      axes,
      turned(key),
      turned(_unit(key.$1, key.$2, key.$3 - 1.0)),
      turned(_unit(l[3], l[4], l[5])),
    );
  }

  _View._(this.model, this.axes, this.key, this.half, this.rim)
    : _seen = _Bodies(model._bodies.length ~/ _stride),
      _near = _Bodies(model._bodies.length ~/ _stride),
      _lit = _Bodies(model._bodies.length ~/ _stride);

  final FistModel model;
  final _Bodies _seen;
  final _Bodies _near;
  final _Bodies _lit;

  /// Right, up and ahead.
  final Float64List axes;

  /// Towards the key light, the highlight and the rim light.
  final (double, double, double) key;
  final (double, double, double) half;
  final (double, double, double) rim;

  /// The level at ([sx], [sy]) of the image plane, or [fistMiss].
  double trace(double sx, double sy) {
    final FistModel m = model;
    final Float64List b = m._bodies;
    final _Bodies seen = _seen;
    // The ray starts where it enters the first enclosing sphere and ends
    // where it leaves the last.
    int count = 0;
    double t = _far;
    double end = -_far;
    for (int i = 0; i < b.length; i += _stride) {
      final double cx = b[i + 1];
      final double cy = b[i + 2];
      final double cz = b[i + 3];
      final double dx = sx - (cx * axes[0] + cy * axes[1] + cz * axes[2]);
      final double dy = sy - (cx * axes[3] + cy * axes[4] + cz * axes[5]);
      final double reach = b[i + 4] + b[i + 6] + m._slack;
      final double inside = reach * reach - (dx * dx + dy * dy);
      if (inside <= 0) {
        continue;
      }
      final double half = math.sqrt(inside);
      final double middle = cx * axes[6] + cy * axes[7] + cz * axes[8];
      t = _smaller(t, middle - half);
      end = _larger(end, middle + half);
      seen.at[count++] = i;
    }
    if (count == 0) {
      return fistMiss;
    }
    seen.count = count;
    final double ox = axes[0] * sx + axes[3] * sy;
    final double oy = axes[1] * sx + axes[4] * sy;
    final double oz = axes[2] * sx + axes[5] * sy;
    final double ax = axes[6];
    final double ay = axes[7];
    final double az = axes[8];
    for (int step = 0; step < m._steps; step++) {
      final double px = ox + ax * t;
      final double py = oy + ay * t;
      final double pz = oz + az * t;
      final double d = _distance(b, seen, px, py, pz);
      if (d < m._hitEps) {
        return _shade(px, py, pz);
      }
      t += d * m._relax;
      if (t > end) {
        return fistMiss;
      }
    }
    return fistMiss;
  }

  /// The level of the surface at a point: ambient light, key light with a
  /// soft shadow, highlight and rim light; darker in the creases, faded out
  /// towards the bottom.
  double _shade(double px, double py, double pz) {
    final FistModel m = model;
    final Float64List l = m._light;
    final double fade = _clamp(
      (py - m._fadeLow) / (m._fadeHigh - m._fadeLow),
      0,
      1,
    );
    if (fade <= 0) {
      return fistMiss;
    }
    final Float64List bodies = m._bodies;
    final (double kx, double ky, double kz) = key;
    final double shadeReach = l[17] / l[18];
    int nearCount = 0;
    int litCount = 0;
    for (int i = 0; i < bodies.length; i += _stride) {
      final double x = bodies[i + 1] - px;
      final double y = bodies[i + 2] - py;
      final double z = bodies[i + 3] - pz;
      final double square = x * x + y * y + z * z;
      final double reach = bodies[i + 4];
      final double stretch = bodies[i + 5];
      final double blend = bodies[i + 6];
      final double near = reach + (blend + 2.0 * l[10]) * stretch;
      if (square < near * near) {
        _near.at[nearCount++] = i;
      }
      final double lit = reach + (blend + shadeReach) * stretch;
      final double ahead = x * kx + y * ky + z * kz;
      if (ahead > -lit && square - ahead * ahead < lit * lit) {
        _lit.at[litCount++] = i;
      }
    }
    _near.count = nearCount;
    _lit.count = litCount;
    final double e = m._normalEps;
    final double a = _distance(bodies, _near, px + e, py - e, pz - e);
    final double b = _distance(bodies, _near, px - e, py - e, pz + e);
    final double c = _distance(bodies, _near, px - e, py + e, pz - e);
    final double d = _distance(bodies, _near, px + e, py + e, pz + e);
    final (double nx, double ny, double nz) = _unit(
      a - b - c + d,
      c - a - b + d,
      b - a - c + d,
    );

    double occlusion = 0;
    double weight = 1;
    for (int i = 1; i <= m._aoSamples; i++) {
      final double h = l[10] * i / m._aoSamples;
      occlusion +=
          (h -
              _distance(bodies, _near, px + nx * h, py + ny * h, pz + nz * h)) *
          weight;
      weight *= l[12];
    }
    final double open = _clamp(1.0 - l[11] * occlusion, 0, 1);

    final double diffuse = _larger(nx * kx + ny * ky + nz * kz, 0);
    double lit = 1;
    // What faces away from the light needs no shadow ray.
    final int shadowSteps = diffuse > 0 ? m._shadowSteps : 0;
    if (diffuse <= 0) {
      lit = 0;
    }
    final double lx = px + nx * l[13];
    final double ly = py + ny * l[13];
    final double lz = pz + nz * l[13];
    double t = l[14];
    for (int step = 0; step < shadowSteps; step++) {
      final double far = _distance(
        bodies,
        _lit,
        lx + kx * t,
        ly + ky * t,
        lz + kz * t,
      );
      lit = _smaller(lit, l[18] * far / t);
      if (lit <= 0) {
        break;
      }
      t += _clamp(far, l[15], l[16]);
      if (t > l[17]) {
        break;
      }
    }
    lit = _smooth(_clamp(lit, 0, 1));

    final (double hx, double hy, double hz) = half;
    final double shine = _power(
      _larger(nx * hx + ny * hy + nz * hz, 0),
      m._specPower,
    );
    final double facing = _clamp(
      -(nx * axes[6] + ny * axes[7] + nz * axes[8]),
      0,
      1,
    );
    final double grazing = _power(1.0 - facing, m._rimPower);
    final (double rx, double ry, double rz) = this.rim;
    final double rim =
        grazing * _clamp((nx * rx + ny * ry + nz * rz) * 0.5 + 0.5, 0, 1);
    final double shadow = l[19] + (1.0 - l[19]) * lit;
    final double level =
        l[7] * open +
        l[6] * diffuse * shadow * (0.5 + 0.5 * open) +
        l[8] * shine * lit +
        l[9] * rim * open;
    return _clamp(level * _smooth(fade), 0, 1);
  }
}

/// Where some bodies start in [FistModel._bodies]; reused, never grown.
final class _Bodies {
  _Bodies(int most) : at = Int32List(most);

  final Int32List at;
  int count = 0;
}

/// The distance of a point to the surface of [bodies], whose numbers are in
/// [b]; negative inside.
///
/// Folded in the order of the file. A body whose enclosing sphere is
/// farther away than the distance so far plus its blend could not change
/// the result and is skipped.
double _distance(
  Float64List b,
  _Bodies bodies,
  double px,
  double py,
  double pz,
) {
  double d = _far;
  for (int n = 0; n < bodies.count; n++) {
    final int i = bodies.at[n];
    final double x = px - b[i + 1];
    final double y = py - b[i + 2];
    final double z = pz - b[i + 3];
    final double blend = b[i + 6];
    final double limit = d + blend;
    if (limit > 0) {
      final double reach = b[i + 4] + limit * b[i + 5];
      if (x * x + y * y + z * z >= reach * reach) {
        continue;
      }
    }
    final double own;
    final double kind = b[i];
    if (kind == _capsule) {
      final double fx = x - b[i + 7];
      final double fy = y - b[i + 8];
      final double fz = z - b[i + 9];
      final double ax = b[i + 10];
      final double ay = b[i + 11];
      final double az = b[i + 12];
      final double h = _clamp((fx * ax + fy * ay + fz * az) * b[i + 13], 0, 1);
      final double ox = fx - ax * h;
      final double oy = fy - ay * h;
      final double oz = fz - az * h;
      own =
          math.sqrt(ox * ox + oy * oy + oz * oz) - (b[i + 14] + b[i + 15] * h);
    } else if (kind == _ellipsoid) {
      final double ax = x * b[i + 7];
      final double ay = y * b[i + 8];
      final double az = z * b[i + 9];
      final double bx = ax * b[i + 7];
      final double by = ay * b[i + 8];
      final double bz = az * b[i + 9];
      final double k0 = math.sqrt(ax * ax + ay * ay + az * az);
      final double k1 = math.sqrt(bx * bx + by * by + bz * bz);
      own = k0 * (k0 - 1.0) / _larger(k1, 1e-9);
    } else {
      final double ax = x.abs() - b[i + 7];
      final double ay = y.abs() - b[i + 8];
      final double az = z.abs() - b[i + 9];
      final double ox = _larger(ax, 0);
      final double oy = _larger(ay, 0);
      final double oz = _larger(az, 0);
      final double inside = _smaller(_larger(ax, _larger(ay, az)), 0);
      own = math.sqrt(ox * ox + oy * oy + oz * oz) + inside - b[i + 10];
    }
    if (blend <= 0) {
      d = _smaller(d, own);
    } else {
      final double h = _clamp(0.5 + 0.5 * (own - d) / blend, 0, 1);
      d = own * (1.0 - h) + d * h - blend * h * (1.0 - h);
    }
  }
  return d;
}

/// Sine and cosine of [turn] turns, to the same bit on every platform.
///
/// Reduced to an eighth around the nearest quarter turn and there a series up
/// to the fifteenth power, finer than a double resolves.
(double, double) fistSinCos(double turn) {
  final double part = turn - turn.floorToDouble();
  final double quarter = (part * 4.0 + 0.5).floorToDouble();
  final double x = (part - quarter / 4.0) * _tau;
  final double x2 = x * x;
  double sin = 1;
  double cos = 1;
  for (double k = 14; k > 0; k -= 2) {
    sin = 1.0 - x2 * sin / (k * (k + 1.0));
    cos = 1.0 - x2 * cos / (k * (k - 1.0));
  }
  sin = x * sin;
  return switch (quarter) {
    1.0 => (cos, -sin),
    2.0 => (-sin, -cos),
    3.0 => (-cos, sin),
    _ => (sin, cos),
  };
}

double _power(double base, int exponent) {
  double product = 1;
  for (int i = 0; i < exponent; i++) {
    product *= base;
  }
  return product;
}

double _smooth(double x) => x * x * (3.0 - 2.0 * x);

double _larger(double a, double b) => a > b ? a : b;

double _smaller(double a, double b) => a < b ? a : b;

double _clamp(double x, double low, double high) =>
    _smaller(_larger(x, low), high);

(double, double, double) _unit(double x, double y, double z) {
  final double length = _larger(math.sqrt(x * x + y * y + z * z), 1e-12);
  return (x / length, y / length, z / length);
}

/// The nearest of [steps] steps to a level between 0 and 1.
int _nearest(double level, int steps) =>
    math.min((_clamp(level, 0, 1) * steps + 0.5).floor(), steps);

double _number(Map<String, dynamic> map, String key) =>
    (map[key] as num).toDouble();

/// Exactly [length] numbers under [key].
List<double> _numbers(Map<String, dynamic> map, String key, int length) {
  final List<dynamic> values = map[key] as List<dynamic>;
  if (values.length != length) {
    throw FormatException('$key needs $length numbers', values);
  }
  return <double>[
    for (final dynamic value in values) (value as num).toDouble(),
  ];
}

/// A count under [key]: a whole number, not negative.
int _count(Map<String, dynamic> map, String key) {
  final int value = map[key] as int;
  if (value < 0) {
    throw FormatException('$key is negative', value);
  }
  return value;
}

/// The ramp split into characters as the splash counts them: code points,
/// not UTF-16 units.
List<String> _ramp(String text) {
  final List<String> glyphs = List<String>.unmodifiable(<String>[
    for (final int rune in text.runes) String.fromCharCode(rune),
  ]);
  if (glyphs.length < 2) {
    throw FormatException('the ramp needs at least two characters', text);
  }
  return glyphs;
}

/// A colour from `#RRGGBB` as 0xRRGGBB.
int _hex(String text) {
  if (!RegExp(r'^#[0-9A-Fa-f]{6}$').hasMatch(text)) {
    throw FormatException('not a #RRGGBB colour', text);
  }
  return int.parse(text.substring(1), radix: 16);
}

/// The bodies of the file in one flat list, [_stride] numbers each.
Float64List _readBodies(List<dynamic> primitives) {
  final Float64List all = Float64List(primitives.length * _stride);
  for (final (int index, dynamic entry) in primitives.indexed) {
    final Map<String, dynamic> body = entry as Map<String, dynamic>;
    final int at = index * _stride;
    final List<double> values = switch (body['type']) {
      'capsule' => _readCapsule(body),
      'ellipsoid' => _readEllipsoid(body),
      'box' => _readBox(body),
      final dynamic type => throw FormatException('unknown body', type),
    };
    all.setAll(at, values);
    all[at + 6] = _number(body, 'blend');
  }
  return all;
}

List<double> _readCapsule(Map<String, dynamic> body) {
  final List<double> a = _numbers(body, 'a', 3);
  final List<double> b = _numbers(body, 'b', 3);
  final List<double> r = _numbers(body, 'r', 2);
  final double cx = (a[0] + b[0]) / 2.0;
  final double cy = (a[1] + b[1]) / 2.0;
  final double cz = (a[2] + b[2]) / 2.0;
  final double sx = b[0] - a[0];
  final double sy = b[1] - a[1];
  final double sz = b[2] - a[2];
  final double length2 = sx * sx + sy * sy + sz * sz;
  return <double>[
    _capsule.toDouble(), cx, cy, cz, //
    math.sqrt(length2) / 2.0 + _larger(r[0], r[1]), 1, 0,
    a[0] - cx, a[1] - cy, a[2] - cz, //
    sx, sy, sz, 1.0 / length2, r[0], r[1] - r[0],
  ];
}

List<double> _readEllipsoid(Map<String, dynamic> body) {
  final List<double> c = _numbers(body, 'c', 3);
  final List<double> r = _numbers(body, 'r', 3);
  final double longest = _larger(r[0], _larger(r[1], r[2]));
  final double shortest = _smaller(r[0], _smaller(r[1], r[2]));
  return <double>[
    _ellipsoid.toDouble(), ...c, longest, longest / shortest, 0, //
    1.0 / r[0], 1.0 / r[1], 1.0 / r[2],
  ];
}

List<double> _readBox(Map<String, dynamic> body) {
  final List<double> half = _numbers(body, 'half', 3);
  final double round = _number(body, 'round');
  final double x = half[0] - round;
  final double y = half[1] - round;
  final double z = half[2] - round;
  return <double>[
    _box.toDouble(), ..._numbers(body, 'c', 3), //
    math.sqrt(x * x + y * y + z * z) + round, 1, 0,
    x, y, z, round,
  ];
}

/// The colour of each of the `steps + 1` steps, linear between the stops.
List<int> _colours(List<dynamic> entries, int steps) {
  if (steps == 0 || entries.isEmpty) {
    throw const FormatException('no colour steps');
  }
  final List<(double, int)> stops = <(double, int)>[
    for (final dynamic entry in entries)
      (
        ((entry as List<dynamic>)[0] as num).toDouble(),
        _hex(entry[1] as String),
      ),
  ];
  return List<int>.unmodifiable(<int>[
    for (int step = 0; step <= steps; step++) _colourAt(stops, step / steps),
  ]);
}

int _colourAt(List<(double, int)> stops, double level) {
  for (int i = 0; i + 1 < stops.length; i++) {
    final (double from, int a) = stops[i];
    final (double to, int b) = stops[i + 1];
    if (level <= to) {
      final double f = _clamp((level - from) / (to - from), 0, 1);
      int channel(int shift) {
        final int low = (a >> shift) & 0xFF;
        final int high = (b >> shift) & 0xFF;
        return (low + (high - low) * f + 0.5).floor() << shift;
      }

      return channel(16) | channel(8) | channel(0);
    }
  }
  return stops.last.$2;
}
