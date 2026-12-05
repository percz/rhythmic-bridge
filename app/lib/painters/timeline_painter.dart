import 'package:flutter/material.dart' hide Step;

import '../model/models.dart';
import '../theme.dart';

/// Time ↔ x mapping of the timeline (audition seconds).
class TimelineScale {
  const TimelineScale(this.total, this.width);
  final double total;
  final double width;
  double x(double t) => total <= 0 ? 0 : (t / total * width).clamp(0.0, width);
  double t(double x) => total <= 0 ? 0 : (x / width).clamp(0.0, 1.0) * total;
}

/// Lane layout shared by painter and hit-testing.
class TimelineLanes {
  static const ruler = 16.0;
  static const names = ['Track A', 'Track B', 'Primary', 'Secondary', 'Morph'];
  static const singleNames = ['Track A', 'Track B', 'Bridge', 'References', 'Cycles'];
  static List<String> namesFor(TransitionPlan? p) => p?.single != null ? singleNames : names;
  static double laneH(double h) => (h - ruler) / names.length;
  static double top(int lane, double h) => ruler + lane * laneH(h);
}

/// A draggable timeline handle.
class TimelineHandle {
  const TimelineHandle(this.id, this.time, this.lane, {this.gain});
  final String id;
  final double time;
  final int lane;
  final double? gain;
}

/// Everything static on the timeline: lanes, gain envelopes, voice events
/// with fades, morph progress and cycle pattern labels, stage markers.
class TimelinePainter extends CustomPainter {
  TimelinePainter({required this.plan, required this.handles, required this.gainA, required this.gainB, required this.windows});
  final TransitionPlan plan;
  final List<TimelineHandle> handles;

  /// Absolute (time, gain) breakpoints.
  final List<(double, double)> gainA;
  final List<(double, double)> gainB;

  /// Absolute entrance/exit windows of primary and secondary.
  final ((double, double), (double, double)) windows;

  @override
  void paint(Canvas canvas, Size size) {
    final s = TimelineScale(plan.totalDuration, size.width);
    final lh = TimelineLanes.laneH(size.height);
    final grid = Paint()..color = RbColors.grid;
    // Ruler.
    for (var t = 0.0; t <= plan.totalDuration + 1e-9; t += 1) {
      final major = t % 4 == 0;
      canvas.drawLine(Offset(s.x(t), major ? 4 : 10), Offset(s.x(t), TimelineLanes.ruler), grid);
      if (major) _text(canvas, '${t.toInt()}s', Offset(s.x(t) + 2, 0), RbColors.textFaint);
    }
    for (var l = 0; l <= TimelineLanes.names.length; l++) {
      final y = TimelineLanes.ruler + l * lh;
      canvas.drawLine(Offset(0, y), Offset(size.width, y), grid);
    }
    _envelope(canvas, s, 0, lh, gainA, RbColors.trackA, null);
    final launch = plan.markers.where((m) => m.label == 'Track B launch').map((m) => m.time).firstOrNull ?? 0;
    _envelope(canvas, s, 1, lh, gainB, RbColors.trackB, launch);
    // Single bridge: the fill shares the bridge lane, drawn behind it.
    if (plan.single != null) _voice(canvas, s, 2, lh, plan.secondary, RbColors.secondary.withValues(alpha: 0.45), (0, 0));
    _voice(canvas, s, 2, lh, plan.primary, RbColors.primary, windows.$1);
    if (plan.single != null) {
      // Reference layers: outgoing (cyan) and incoming (purple); gated notes as faint ticks.
      _voice(canvas, s, 3, lh, plan.sourceA, RbColors.trackA, (0, 0));
      _voice(canvas, s, 3, lh, plan.sourceB, RbColors.trackB, (0, 0));
      final top = TimelineLanes.top(3, size.height);
      final faint = Paint()..color = RbColors.textFaint;
      for (final g in plan.gated) {
        canvas.drawLine(Offset(s.x(g.time), top + lh - 3), Offset(s.x(g.time), top + lh - 7), faint);
      }
    } else {
      _voice(canvas, s, 3, lh, plan.secondary, RbColors.secondary, windows.$2);
    }
    _morph(canvas, s, 4, lh);
    // Stage labels alternate between two rows so neighbours never collide.
    final stages = plan.markers.where((m) => m.kind == 'stage').toList();
    for (final (i, m) in stages.indexed) {
      final x = s.x(m.time);
      canvas.drawLine(Offset(x, TimelineLanes.ruler), Offset(x, size.height), Paint()..color = RbColors.textFaint.withValues(alpha: 0.5));
      _text(canvas, m.label, Offset(x + 2, size.height - (i.isEven ? 11 : 22)), RbColors.textDim);
    }
    for (final h in handles) {
      final top = TimelineLanes.top(h.lane, size.height);
      final y = h.gain == null ? top + lh / 2 : top + lh - 3 - h.gain!.clamp(0, 1) * (lh - 6);
      canvas.drawRect(
        Rect.fromCenter(center: Offset(s.x(h.time), y), width: 6, height: h.gain == null ? lh - 6 : 6),
        Paint()..color = RbColors.text.withValues(alpha: 0.8),
      );
    }
  }

  void _envelope(Canvas canvas, TimelineScale s, int lane, double lh, List<(double, double)> pts, Color color, double? from) {
    final top = TimelineLanes.top(lane, TimelineLanes.ruler + lh * TimelineLanes.names.length);
    double y(double g) => top + lh - 3 - g.clamp(0, 1) * (lh - 6);
    final start = from ?? 0;
    final path = Path()..moveTo(s.x(start), top + lh - 3);
    double gainAt(double t) {
      if (pts.isEmpty) return 1;
      if (t <= pts.first.$1) return pts.first.$2;
      for (var i = 0; i + 1 < pts.length; i++) {
        final (a, b) = (pts[i], pts[i + 1]);
        if (t >= a.$1 && t <= b.$1) return b.$1 == a.$1 ? b.$2 : a.$2 + (b.$2 - a.$2) * (t - a.$1) / (b.$1 - a.$1);
      }
      return pts.last.$2;
    }

    for (var t = start; t <= s.total; t += s.total / 400) {
      path.lineTo(s.x(t), y(gainAt(t)));
    }
    path.lineTo(s.x(s.total), top + lh - 3);
    path.close();
    canvas.drawPath(path, Paint()..color = color.withValues(alpha: 0.25));
  }

  void _voice(Canvas canvas, TimelineScale s, int lane, double lh, VoiceEvents v, Color color, (double, double) w) {
    final top = TimelineLanes.top(lane, TimelineLanes.ruler + lh * TimelineLanes.names.length);
    canvas.drawRect(Rect.fromLTRB(s.x(w.$1), top + 2, s.x(w.$2), top + lh - 2), Paint()..color = color.withValues(alpha: 0.07));
    final p = Paint()
      ..color = color
      ..strokeWidth = 1;
    for (final e in v.events) {
      final h = (lh - 6) * e.velocity / 127;
      canvas.drawLine(Offset(s.x(e.time), top + lh - 3), Offset(s.x(e.time), top + lh - 3 - h), p);
    }
  }

  void _morph(Canvas canvas, TimelineScale s, int lane, double lh) {
    final top = TimelineLanes.top(lane, TimelineLanes.ruler + lh * TimelineLanes.names.length);
    final path = Path();
    for (var i = 0; i < plan.morphTable.length; i++) {
      final m = plan.morphTable[i];
      final pt = Offset(s.x(m.time), top + lh - 3 - m.progress * (lh - 6));
      i == 0 ? path.moveTo(pt.dx, pt.dy) : path.lineTo(pt.dx, pt.dy);
    }
    canvas.drawPath(
      path,
      Paint()
        ..color = RbColors.primary
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.2,
    );
    String? last;
    for (final c in plan.primary.cycles) {
      final d = c.pattern.describe();
      canvas.drawLine(Offset(s.x(c.start), top + 2), Offset(s.x(c.start), top + 8), Paint()..color = RbColors.secondary);
      if (d != last) _text(canvas, d, Offset(s.x(c.start) + 2, top + 1), RbColors.textDim);
      last = d;
    }
  }

  void _text(Canvas canvas, String s, Offset at, Color color) {
    final tp = TextPainter(
      text: TextSpan(
        text: s,
        style: TextStyle(fontSize: 9, color: color),
      ),
      textDirection: TextDirection.ltr,
    )..layout();
    tp.paint(canvas, at);
  }

  @override
  bool shouldRepaint(TimelinePainter old) =>
      old.plan != plan || old.handles != handles || old.gainA != gainA || old.gainB != gainB || old.windows != windows;
}

/// Playhead and loop region (repaints with the transport only).
class TimelineOverlayPainter extends CustomPainter {
  TimelineOverlayPainter({required this.total, required this.time, required this.loop});
  final double total;
  final double time;
  final (double, double)? loop;

  @override
  void paint(Canvas canvas, Size size) {
    final s = TimelineScale(total, size.width);
    final l = loop;
    if (l != null) {
      canvas.drawRect(Rect.fromLTRB(s.x(l.$1), 0, s.x(l.$2), size.height), Paint()..color = RbColors.secondary.withValues(alpha: 0.08));
    }
    canvas.drawLine(
      Offset(s.x(time), 0),
      Offset(s.x(time), size.height),
      Paint()
        ..color = RbColors.playhead
        ..strokeWidth = 1.2,
    );
  }

  @override
  bool shouldRepaint(TimelineOverlayPainter old) => old.time != time || old.loop != loop || old.total != total;
}
