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
/// cycle instead of being forced into sync. A track's rhythm is fixed, so
/// every tick is drawn whether or not the track is sounding; a tick flashes
/// when its reference note plays. Grey dots mark pulses that are never
/// played: Track B's pulses skipped by the incoming divider (so the ring
/// shows the division of its full rhythm) and reference notes removed by
/// gating.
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

    final grey = Paint()..color = RbColors.textFaint;
    final pick = single.pickFromTracks;
    void refRing(double r, double origin, double f, Color color, Set<int> played, Set<int> gated, {double rawF = 0}) {
      final dot = Paint()..color = color;
      // The track's full rhythm where it runs faster than its reference:
      // the pulses the divider skips. Picking from both tracks uses them, so
      // they take the track's colour then.
      if (rawF > f * 1.001) {
        final skipped = pick ? (Paint()..color = color.withValues(alpha: 0.7)) : grey;
        for (final t in SingleBridge.ticks(origin, rawF, c.start, c.end)) {
          if (distanceToClock(t, origin, f) > 0.25 / rawF) canvas.drawCircle(at(r, (t - c.start) / c.duration), 2.2, skipped);
        }
      }
      for (final t in SingleBridge.ticks(origin, f, c.start, c.end)) {
        final p = at(r, (t - c.start) / c.duration);
        final state = stateOf(played, gated, t);
        if (state == RefState.gated) {
          canvas.drawCircle(p, 2.6, grey);
          continue;
        }
        final age = time - t;
        final fl = state == RefState.played && age >= 0 && age < flash ? 1 - age / flash : 0.0;
        if (fl > 0) {
          canvas.drawCircle(p, 7 + 4 * fl, Paint()..color = color.withValues(alpha: 0.35 * fl));
          canvas.drawCircle(p, 3.2 + 1.5 * fl, Paint()..color = Color.lerp(color, Colors.white, 0.6 * fl)!);
        } else {
          canvas.drawCircle(p, 3.2, dot);
        }
      }
    }

    refRing(rA, single.clockAOrigin, single.freqA, RbColors.trackA, idx.playedA, idx.gatedA);
    refRing(rB, single.clockBOrigin, single.freqB, RbColors.trackB, idx.playedB, idx.gatedB, rawF: single.freqBRaw);

    // Each track's own bar starts within this cycle, to compare with the
    // cycle's 12 o'clock. Track B's only from its launch: it has none before.
    void barStarts((double, double)? bars, double r, Color color, double from) {
      if (bars == null) return;
      final (anchor, period) = bars;
      final tick = Paint()
        ..color = color
        ..strokeWidth = 2.5
        ..strokeCap = StrokeCap.round;
      var k = ((math.max(c.start, from) - 1e-6 - anchor) / period).ceil();
      for (var i = 0; i < 64; i++, k++) {
        final t = anchor + k * period;
        if (t >= c.end - 1e-6) break;
        final a = -math.pi / 2 + 2 * math.pi * (t - c.start) / c.duration;
        final dir = Offset(math.cos(a), math.sin(a));
        canvas.drawLine(center + dir * (r - 8), center + dir * (r + 8), tick);
      }
    }

    final tl = plan.timeline;
    final launch = plan.transitionStart + ((tl['b_launch'] as num?)?.toDouble() ?? 0);
    barStarts(plan.barsA, rA, RbColors.trackA, double.negativeInfinity);
    barStarts(plan.barsB, rB, RbColors.trackB, launch);

    // Bridge: the actual pattern of this cycle (or, when the notes were moved
    // onto the tracks' pulses, the notes at their real times).
    final n = c.steps;
    if (pick) {
      _picked(canvas, c, at, rBridge);
    } else if (n > 0) {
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
      // Fill: the second sound on the same grid, drawn just inside the bridge ring.
      final fv = plan.secondary;
      CycleInfo? fc;
      for (final x in fv.cycles) {
        if ((x.start - c.start).abs() < 1e-3) {
          fc = x;
          break;
        }
      }
      if (fc != null && fc.pattern.steps.length == n) {
        final fFlash = <int, double>{};
        for (var k = fv.firstEventIndexAfter(time - flash); k < fv.events.length; k++) {
          final e = fv.events[k];
          if (e.time > time) break;
          if (e.cycle == fc.index) fFlash[e.step] = (1 - (time - e.time) / flash) * e.velocity / 127;
        }
        final base = RbColors.secondary.withValues(alpha: 0.7);
        for (var i = 0; i < n; i++) {
          if (!fc.pattern.steps[i].active) continue;
          final f = fFlash[i] ?? 0;
          canvas.drawCircle(at(rBridge - 10, i / n), 2.2 + 1.5 * f, Paint()..color = Color.lerp(base, Colors.white, 0.6 * f)!);
        }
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

  /// Picked notes: bridge and fill events of this cycle's time window at
  /// their own times, with the step grid they came from as faint dots.
  void _picked(Canvas canvas, CycleInfo c, Offset Function(double r, double frac) at, double rBridge) {
    final n = c.steps;
    final faint = Paint()..color = RbColors.textFaint.withValues(alpha: 0.5);
    for (var i = 0; i < n; i++) {
      canvas.drawCircle(at(rBridge, i / n), 1.4, faint);
    }
    List<NoteEvent> inCycle(VoiceEvents v) {
      final out = <NoteEvent>[];
      for (var k = v.firstEventIndexAfter(c.start); k < v.events.length && v.events[k].time < c.end; k++) {
        out.add(v.events[k]);
      }
      return out;
    }

    double flashOf(NoteEvent e) {
      final age = time - e.time;
      return age >= 0 && age < flash ? (1 - age / flash) * e.velocity / 127 : 0.0;
    }

    double frac(double t) => (t - c.start) / c.duration;
    final fillBase = RbColors.secondary.withValues(alpha: 0.7);
    for (final e in inCycle(plan.secondary)) {
      final f = flashOf(e);
      canvas.drawCircle(at(rBridge - 10, frac(e.time)), 2.2 + 1.5 * f, Paint()..color = Color.lerp(fillBase, Colors.white, 0.6 * f)!);
    }
    final notes = inCycle(plan.primary);
    if (notes.length > 1) {
      final path = Path();
      for (final (k, e) in notes.indexed) {
        final p = at(rBridge, frac(e.time));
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
    for (final e in notes) {
      final p = at(rBridge, frac(e.time));
      if (distanceToClock(e.time, single.clockAOrigin, single.freqA) <= nearTolerance) {
        canvas.drawCircle(
          p,
          7.5,
          Paint()
            ..color = RbColors.trackA.withValues(alpha: 0.7)
            ..style = PaintingStyle.stroke,
        );
      }
      if (distanceToClock(e.time, single.clockBOrigin, single.freqBRaw) <= nearTolerance) {
        canvas.drawCircle(
          p,
          9.5,
          Paint()
            ..color = RbColors.trackB.withValues(alpha: 0.7)
            ..style = PaintingStyle.stroke,
        );
      }
      final f = flashOf(e);
      if (f > 0) canvas.drawCircle(p, 9 + 5 * f, Paint()..color = RbColors.primary.withValues(alpha: 0.35 * f));
      canvas.drawCircle(p, 4.5 + 2 * f, Paint()..color = Color.lerp(RbColors.primary, Colors.white, 0.6 * f)!);
    }
  }

  @override
  bool shouldRepaint(ThreeRingPainter old) => old.time != time || old.plan != plan || old.cycle != cycle;
}
