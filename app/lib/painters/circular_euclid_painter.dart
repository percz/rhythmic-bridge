import 'dart:math' as math;

import 'package:flutter/material.dart' hide Step;

import '../model/models.dart';
import '../theme.dart';

/// Geometry shared by the painter and hit-testing.
class RingGeometry {
  RingGeometry(Size size) : center = size.center(Offset.zero), outer = math.min(size.width, size.height) / 2 - 18;
  final Offset center;
  final double outer;
  double get inner => outer * 0.66;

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

/// Concentric Euclidean rings: primary (outer, teal) and secondary (inner,
/// amber) for the cycles that contain the display time, with the playhead,
/// the polygon through the active pulses, flashes for notes that just
/// sounded and tick marks for the source rhythms' pulses in the same window.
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
    canvas.drawCircle(g.center, g.outer, grid);
    canvas.drawCircle(g.center, g.inner, grid);

    final p = primary;
    if (p != null) {
      _ticks(canvas, g, p, plan.sourceA, RbColors.trackA, g.outer + 6);
      _ticks(canvas, g, p, plan.sourceB, RbColors.trackB, g.outer + 12);
    }
    _ring(canvas, g, p, plan.primary, g.outer, RbColors.primary, primaryDim);
    final s = secondary;
    final shared = p != null && s != null && (p.start - s.start).abs() < 1e-3 && (p.duration - s.duration).abs() < 1e-3;
    _ring(canvas, g, s, plan.secondary, g.inner, RbColors.secondary, secondaryDim);
    if (p != null) _playhead(canvas, g, p, shared ? g.outer : g.outer, RbColors.playhead);
    if (s != null && !shared) _playhead(canvas, g, s, g.inner, RbColors.secondary);
  }

  void _ticks(Canvas canvas, RingGeometry g, CycleInfo c, VoiceEvents src, Color color, double r) {
    final paint = Paint()
      ..color = color.withValues(alpha: 0.8)
      ..strokeWidth = 2;
    for (final e in src.events) {
      if (e.time < c.start || e.time >= c.end) continue;
      final a = -math.pi / 2 + 2 * math.pi * (e.time - c.start) / c.duration;
      final d = Offset(math.cos(a), math.sin(a));
      canvas.drawLine(g.center + d * (r - 3), g.center + d * (r + 3), paint);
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
      g.center + Offset(math.cos(a), math.sin(a)) * (r + 4),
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
