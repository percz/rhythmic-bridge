import 'dart:math' as math;

import 'package:flutter/material.dart' hide Step;

import '../model/models.dart';
import '../theme.dart';

/// Geometry shared by the painter and hit-testing.
class RingGeometry {
  RingGeometry(Size size) : center = size.center(Offset.zero), rim = math.min(size.width, size.height) / 2 - 14;
  final Offset center;

  /// Track A's ring (outermost).
  final double rim;

  /// Primary bridge voice.
  double get outer => rim * 0.8;

  /// Secondary bridge voice.
  double get inner => rim * 0.58;

  /// Track B's ring (innermost).
  double get core => rim * 0.36;

  double radiusFor(VoiceId v) => v == VoiceId.primary ? outer : inner;

  Offset stepPos(double r, int i, int n) {
    final a = -math.pi / 2 + 2 * math.pi * i / n;
    return center + Offset(math.cos(a), math.sin(a)) * r;
  }

  /// (voice, step) under `p`, if within reach of a step dot.
  (VoiceId, int)? hit(Offset p, CycleInfo? primary, CycleInfo? secondary) {
    for (final (v, c) in [(VoiceId.primary, primary), (VoiceId.secondary, secondary)]) {
      if (c == null || c.steps == 0) continue;
      final r = radiusFor(v);
      for (var i = 0; i < c.steps; i++) {
        if ((stepPos(r, i, c.steps) - p).distance < 12) return (v, i);
      }
    }
    return null;
  }
}

/// Four concentric rings over the primary cycle that contains the display
/// time: Track A's rhythm (outermost, cyan), the primary voice (teal), the
/// secondary voice (amber) and Track B's rhythm (innermost, purple), with
/// the playhead, a polygon through each ring's pulses and flashes for notes
/// that just sounded. The tracks' pulses sit at their true times, not on the
/// bridge grid. A track's rhythm is fixed, so where it is not sounding
/// (Track B before its launch, Track A after it has faded) its pulse rate
/// continues with the same dots; only sounding pulses flash. A radial tick
/// marks where each track's own bar starts (`plan.bars_a` / `bars_b`), so it
/// shows how far each track's downbeat is from the cycle's 12 o'clock.
class CircularEuclidPainter extends CustomPainter {
  CircularEuclidPainter({
    required this.time,
    required this.plan,
    required this.primary,
    required this.secondary,
    required this.primaryDim,
    required this.secondaryDim,
  });

  final double time;
  final TransitionPlan plan;
  final CycleInfo? primary;
  final CycleInfo? secondary;
  final bool primaryDim;
  final bool secondaryDim;

  static const flash = 0.12;

  @override
  void paint(Canvas canvas, Size size) {
    final g = RingGeometry(size);
    final grid = Paint()
      ..color = RbColors.grid
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1;
    for (final r in [g.rim, g.outer, g.inner, g.core]) {
      canvas.drawCircle(g.center, r, grid);
    }

    final p = primary;
    if (p != null) {
      _source(canvas, g, p, plan.sourceA, plan.freqA, true, g.rim, RbColors.trackA);
      _source(canvas, g, p, plan.sourceB, plan.freqB, false, g.core, RbColors.trackB);
      _barStarts(canvas, g, p, plan.barsA, g.rim, RbColors.trackA);
      _barStarts(canvas, g, p, plan.barsB, g.core, RbColors.trackB);
    }
    _ring(canvas, g, p, plan.primary, g.outer, RbColors.primary, primaryDim);
    final s = secondary;
    final shared = p != null && s != null && (p.start - s.start).abs() < 1e-3 && (p.duration - s.duration).abs() < 1e-3;
    _ring(canvas, g, s, plan.secondary, g.inner, RbColors.secondary, secondaryDim);
    if (p != null) _playhead(canvas, g, p, g.rim, RbColors.playhead);
    if (s != null && !shared) _playhead(canvas, g, s, g.inner, RbColors.secondary);
  }

  /// Most dots extending a silent track's rhythm on one ring.
  static const _maxExtended = 256;

  /// One track's rhythm over the window of cycle `c`. Sounding pulses are the
  /// engine's own source events; `forward` says which way the pulse rate
  /// continues where the track is silent (Track A: after its last pulse,
  /// Track B: before its first).
  void _source(Canvas canvas, RingGeometry g, CycleInfo c, VoiceEvents src, double freq, bool forward, double r, Color color) {
    if (c.duration <= 0) return;
    Offset at(double t) {
      final a = -math.pi / 2 + 2 * math.pi * (t - c.start) / c.duration;
      return g.center + Offset(math.cos(a), math.sin(a)) * r;
    }

    final ev = src.events;
    final played = <double>[];
    for (var k = src.firstEventIndexAfter(c.start); k < ev.length && ev[k].time < c.end; k++) {
      played.add(ev[k].time);
    }
    final extended = <double>[];
    if (freq > 0 && ev.isNotEmpty) {
      final period = 1 / freq;
      if (forward) {
        final last = ev.last.time;
        final k0 = math.max(1, ((c.start - last) / period).ceil());
        for (var k = k0; extended.length < _maxExtended; k++) {
          final t = last + k * period;
          if (t >= c.end - 1e-9) break;
          extended.add(t);
        }
      } else {
        final first = ev.first.time;
        final k0 = math.max(1, ((first - c.end) / period).floor() + 1);
        for (var k = k0; extended.length < _maxExtended; k++) {
          final t = first - k * period;
          if (t < c.start) break;
          extended.add(t);
        }
      }
    }
    final all = [...played, ...extended]..sort();
    if (all.length > 2) {
      final path = Path();
      for (final (k, t) in all.indexed) {
        final q = at(t);
        k == 0 ? path.moveTo(q.dx, q.dy) : path.lineTo(q.dx, q.dy);
      }
      path.close();
      canvas.drawPath(
        path,
        Paint()
          ..color = color.withValues(alpha: 0.25)
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1,
      );
    }
    final dot = Paint()..color = color;
    for (final t in extended) {
      canvas.drawCircle(at(t), 3.2, dot);
    }
    for (final t in played) {
      final q = at(t);
      final age = time - t;
      final f = age >= 0 && age < flash ? 1 - age / flash : 0.0;
      if (f > 0) canvas.drawCircle(q, 7 + 4 * f, Paint()..color = color.withValues(alpha: 0.35 * f));
      canvas.drawCircle(q, 3.2 + 1.5 * f, Paint()..color = Color.lerp(color, Colors.white, 0.6 * f)!);
    }
  }

  /// Most bar marks on one ring (a very short cycle against a long bar never
  /// gets near this; it only bounds the loop).
  static const _maxBars = 64;

  /// A radial tick across ring `r` wherever the track's bar starts within
  /// cycle `c`: the track's own "12 o'clock", to compare with the cycle's.
  void _barStarts(Canvas canvas, RingGeometry g, CycleInfo c, (double, double)? bars, double r, Color color) {
    if (bars == null || c.duration <= 0) return;
    final (anchor, period) = bars;
    final paint = Paint()
      ..color = color
      ..strokeWidth = 2.5
      ..strokeCap = StrokeCap.round;
    var k = ((c.start - anchor) / period).ceil();
    for (var n = 0; n < _maxBars; n++, k++) {
      final t = anchor + k * period;
      if (t >= c.end - 1e-9) break;
      final a = -math.pi / 2 + 2 * math.pi * (t - c.start) / c.duration;
      final dir = Offset(math.cos(a), math.sin(a));
      canvas.drawLine(g.center + dir * (r - 9), g.center + dir * (r + 9), paint);
    }
  }

  void _ring(Canvas canvas, RingGeometry g, CycleInfo? c, VoiceEvents voice, double r, Color color, bool dim) {
    if (c == null || c.steps == 0) return;
    final alpha = dim ? 0.3 : 1.0;
    final n = c.steps;
    final active = <int>[];
    for (var i = 0; i < n && i < c.pattern.steps.length; i++) {
      if (c.pattern.steps[i].active) active.add(i);
    }
    if (active.length > 1) {
      final path = Path()..moveTo(g.stepPos(r, active.first, n).dx, g.stepPos(r, active.first, n).dy);
      for (final i in active.skip(1)) {
        final q = g.stepPos(r, i, n);
        path.lineTo(q.dx, q.dy);
      }
      path.close();
      canvas.drawPath(
        path,
        Paint()
          ..color = color.withValues(alpha: 0.35 * alpha)
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.2,
      );
    }
    // Notes of this cycle that sounded within the flash window.
    final flashes = <int, double>{};
    final start = voice.firstEventIndexAfter(time - flash);
    for (var k = start; k < voice.events.length; k++) {
      final ev = voice.events[k];
      if (ev.time > time) break;
      if (ev.cycle == c.index) flashes[ev.step] = (1 - (time - ev.time) / flash) * ev.velocity / 127;
    }
    for (var i = 0; i < n; i++) {
      final pos = g.stepPos(r, i, n);
      final st = i < c.pattern.steps.length ? c.pattern.steps[i] : const Step(active: false, accent: false, velocity: 1);
      if (!st.active) {
        canvas.drawCircle(pos, 2, Paint()..color = RbColors.textFaint.withValues(alpha: alpha));
        continue;
      }
      final f = flashes[i] ?? 0;
      if (f > 0) {
        canvas.drawCircle(pos, 9 + 5 * f, Paint()..color = color.withValues(alpha: 0.35 * f * alpha));
      }
      final rad = (st.accent ? 6.0 : 4.5) * (0.7 + 0.3 * st.velocity) + 2 * f;
      canvas.drawCircle(pos, rad, Paint()..color = Color.lerp(color, Colors.white, 0.6 * f)!.withValues(alpha: alpha));
    }
  }

  void _playhead(Canvas canvas, RingGeometry g, CycleInfo c, double r, Color color) {
    final frac = ((time - c.start) / c.duration).clamp(0.0, 1.0);
    final a = -math.pi / 2 + 2 * math.pi * frac;
    canvas.drawLine(
      g.center,
      g.center + Offset(math.cos(a), math.sin(a)) * (r + 5),
      Paint()
        ..color = color.withValues(alpha: 0.8)
        ..strokeWidth = 1.5,
    );
  }

  @override
  bool shouldRepaint(CircularEuclidPainter old) =>
      old.time != time ||
      old.plan != plan ||
      old.primary != primary ||
      old.secondary != secondary ||
      old.primaryDim != primaryDim ||
      old.secondaryDim != secondaryDim;
}

/// Playhead angle (radians from 12 o'clock, clockwise) for `t` in `c`.
double playheadAngle(CycleInfo c, double t) => 2 * math.pi * ((t - c.start) / c.duration).clamp(0.0, 1.0);
