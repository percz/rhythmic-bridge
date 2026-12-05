import 'dart:math' as math;

import 'package:flutter/material.dart' hide Step;

import '../model/models.dart';
import '../theme.dart';

/// Per-plan lookup of played and gated reference notes (milliseconds),
/// built once per plan rather than every frame.
class _RefIndex {
  _RefIndex(TransitionPlan plan)
    : playedA = {for (final e in plan.sourceA.events) (e.time * 1000).round()},
      playedB = {for (final e in plan.sourceB.events) (e.time * 1000).round()},
      gatedA = {
        for (final e in plan.gated)
          if (e.voice == VoiceId.sourceA) (e.time * 1000).round(),
      },
      gatedB = {
        for (final e in plan.gated)
          if (e.voice == VoiceId.sourceB) (e.time * 1000).round(),
      };
  final Set<int> playedA, playedB, gatedA, gatedB;

  static final _cache = Expando<_RefIndex>();
  static _RefIndex of(TransitionPlan p) => _cache[p] ??= _RefIndex(p);
}

enum RefState { played, gated, silent }

/// Three concentric rings over one bridge cycle: Track A's reference clock
/// (outer), the Euclidean bridge's actual pattern (middle) and Track B's
/// reference clock (inner). The reference ticks are computed from their own
/// clocks, so with approximately related rates they drift from cycle to
/// cycle instead of being forced into sync.
class ThreeRingPainter extends CustomPainter {
  ThreeRingPainter({required this.time, required this.plan, required this.single, required this.cycle, this.nearTolerance = 0.02});

  final double time;
  final TransitionPlan plan;
  final SingleBridge single;
  final CycleInfo? cycle;
  final double nearTolerance;

  static const flash = 0.12;

  static RefState stateOf(Set<int> played, Set<int> gated, double t) {
    final ms = (t * 1000).round();
    bool has(Set<int> s) => s.contains(ms) || s.contains(ms - 1) || s.contains(ms + 1);
    if (has(played)) return RefState.played;
    if (has(gated)) return RefState.gated;
    return RefState.silent;
  }

  static double distanceToClock(double t, double origin, double f) {
    if (f <= 0) return double.infinity;
    final ph = (t - origin) * f;
    return (ph - ph.roundToDouble()).abs() / f;
  }

  @override
  void paint(Canvas canvas, Size size) {
    final c = cycle;
    if (c == null || c.duration <= 0) return;
    final center = size.center(Offset.zero);
    final outer = math.min(size.width, size.height) / 2 - 14;
    final rA = outer, rBridge = outer * 0.72, rB = outer * 0.46;
    Offset at(double r, double frac) {
      final a = -math.pi / 2 + 2 * math.pi * frac;
      return center + Offset(math.cos(a), math.sin(a)) * r;
    }

    final grid = Paint()
      ..color = RbColors.grid
      ..style = PaintingStyle.stroke;
    for (final r in [rA, rBridge, rB]) {
      canvas.drawCircle(center, r, grid);
    }
    final idx = _RefIndex.of(plan);

    void refRing(double r, double origin, double f, Color color, Set<int> played, Set<int> gated) {
      for (final t in SingleBridge.ticks(origin, f, c.start, c.end)) {
        final p = at(r, (t - c.start) / c.duration);
        switch (stateOf(played, gated, t)) {
          case RefState.played:
            final age = time - t;
            final fl = age >= 0 && age < flash ? 1 - age / flash : 0.0;
            if (fl > 0) canvas.drawCircle(p, 7 + 4 * fl, Paint()..color = color.withValues(alpha: 0.35 * fl));
            canvas.drawCircle(p, 3.2 + 1.5 * fl, Paint()..color = Color.lerp(color, Colors.white, 0.6 * fl)!);
          case RefState.gated:
            canvas.drawCircle(
              p,
              3.2,
              Paint()
                ..color = color.withValues(alpha: 0.45)
                ..style = PaintingStyle.stroke
                ..strokeWidth = 1,
            );
          case RefState.silent:
            canvas.drawCircle(p, 1.8, Paint()..color = color.withValues(alpha: 0.25));
        }
      }
    }

    refRing(rA, single.clockAOrigin, single.freqA, RbColors.trackA, idx.playedA, idx.gatedA);
    refRing(rB, single.clockBOrigin, single.freqB, RbColors.trackB, idx.playedB, idx.gatedB);

    // Bridge: the actual pattern of this cycle.
    final n = c.steps;
    if (n > 0) {
      final active = <int>[
        for (var i = 0; i < n && i < c.pattern.steps.length; i++)
          if (c.pattern.steps[i].active) i,
      ];
      if (active.length > 1) {
        final path = Path();
        for (final (k, i) in active.indexed) {
          final p = at(rBridge, i / n);
          k == 0 ? path.moveTo(p.dx, p.dy) : path.lineTo(p.dx, p.dy);
        }
        path.close();
        canvas.drawPath(
          path,
          Paint()
            ..color = RbColors.primary.withValues(alpha: 0.35)
            ..style = PaintingStyle.stroke,
        );
      }
      final flashes = <int, double>{};
      final voice = plan.primary;
      for (var k = voice.firstEventIndexAfter(time - flash); k < voice.events.length; k++) {
        final e = voice.events[k];
        if (e.time > time) break;
        if (e.cycle == c.index) flashes[e.step] = (1 - (time - e.time) / flash) * e.velocity / 127;
      }
      for (var i = 0; i < n; i++) {
        final p = at(rBridge, i / n);
        final on = i < c.pattern.steps.length && c.pattern.steps[i].active;
        if (!on) {
          canvas.drawCircle(p, 1.8, Paint()..color = RbColors.textFaint);
          continue;
        }
        final t = c.start + i * c.duration / n;
        // Mark pulses that land near a source tick.
        if (distanceToClock(t, single.clockAOrigin, single.freqA) <= nearTolerance) {
          canvas.drawCircle(
            p,
            7.5,
            Paint()
              ..color = RbColors.trackA.withValues(alpha: 0.7)
              ..style = PaintingStyle.stroke,
          );
        }
        if (distanceToClock(t, single.clockBOrigin, single.freqB) <= nearTolerance) {
          canvas.drawCircle(
            p,
            9.5,
            Paint()
              ..color = RbColors.trackB.withValues(alpha: 0.7)
              ..style = PaintingStyle.stroke,
          );
        }
        final f = flashes[i] ?? 0;
        if (f > 0) canvas.drawCircle(p, 9 + 5 * f, Paint()..color = RbColors.primary.withValues(alpha: 0.35 * f));
        canvas.drawCircle(p, 4.5 + 2 * f, Paint()..color = Color.lerp(RbColors.primary, Colors.white, 0.6 * f)!);
      }
    }
    // One playhead: all three rings share the bridge cycle's time window.
    final frac = ((time - c.start) / c.duration).clamp(0.0, 1.0);
    canvas.drawLine(
      center,
      at(rA + 6, frac),
      Paint()
        ..color = RbColors.playhead.withValues(alpha: 0.8)
        ..strokeWidth = 1.5,
    );
  }

  @override
  bool shouldRepaint(ThreeRingPainter old) => old.time != time || old.plan != plan || old.cycle != cycle;
}
