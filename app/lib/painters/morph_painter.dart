import 'package:flutter/material.dart';

import '../model/models.dart';
import '../theme.dart';

/// Static morph chart over the whole audition: the morph window, and lanes
/// for progress, frequency, virtual BPM, pulses K and cycle duration, plus
/// the primary's cycle boundaries. Repaints only when the plan changes.
class MorphChartPainter extends CustomPainter {
  MorphChartPainter(this.plan);
  final TransitionPlan plan;

  static const lanes = ['progress', 'Hz', 'BPM', 'K', 'cycle s'];

  @override
  void paint(Canvas canvas, Size size) {
    final total = plan.totalDuration;
    if (total <= 0 || plan.morphTable.isEmpty) return;
    double x(double t) => t / total * size.width;
    final tl = (plan.config['timeline'] as Map?) ?? const {};
    final pre = (tl['pre_roll'] as num?)?.toDouble() ?? 8;
    final ms = pre + ((tl['morph_start'] as num?)?.toDouble() ?? 5);
    final me = pre + ((tl['morph_end'] as num?)?.toDouble() ?? 12);
    canvas.drawRect(Rect.fromLTRB(x(ms), 0, x(me), size.height), Paint()..color = RbColors.primary.withValues(alpha: 0.07));
    final laneH = size.height / lanes.length;
    final table = plan.morphTable;
    double get(MorphSample m, int lane) => switch (lane) {
      0 => m.progress,
      1 => m.frequencyHz,
      2 => m.bpm,
      3 => m.pulses.toDouble(),
      _ => m.cycleDuration,
    };
    for (var lane = 0; lane < lanes.length; lane++) {
      var lo = double.infinity, hi = -double.infinity;
      for (final m in table) {
        final v = get(m, lane);
        if (v.isFinite) {
          lo = lo < v ? lo : v;
          hi = hi > v ? hi : v;
        }
      }
      if (!(hi > lo)) {
        lo -= 1;
        hi += 1;
      }
      final top = lane * laneH;
      double y(double v) => top + laneH - 3 - (v - lo) / (hi - lo) * (laneH - 6);
      final path = Path();
      for (var i = 0; i < table.length; i++) {
        final m = table[i];
        final px = x(m.time), py = y(get(m, lane));
        if (i == 0) {
          path.moveTo(px, py);
        } else if (lane == 3) {
          path.lineTo(px, y(get(table[i - 1], lane)));
          path.lineTo(px, py);
        } else {
          path.lineTo(px, py);
        }
      }
      canvas.drawPath(
        path,
        Paint()
          ..color = lane == 0 ? RbColors.primary : RbColors.text.withValues(alpha: 0.7)
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.2,
      );
      canvas.drawLine(Offset(0, top + laneH), Offset(size.width, top + laneH), Paint()..color = RbColors.grid);
    }
    final tick = Paint()..color = RbColors.secondary.withValues(alpha: 0.6);
    for (final c in plan.primary.cycles) {
      canvas.drawLine(Offset(x(c.start), size.height - 6), Offset(x(c.start), size.height), tick);
    }
  }

  @override
  bool shouldRepaint(MorphChartPainter old) => old.plan != plan;
}

/// The moving scrub/playhead line over the morph chart.
class MorphPlayheadPainter extends CustomPainter {
  MorphPlayheadPainter(this.time, this.total);
  final double time;
  final double total;

  @override
  void paint(Canvas canvas, Size size) {
    if (total <= 0) return;
    final px = (time / total * size.width).clamp(0.0, size.width);
    canvas.drawLine(
      Offset(px, 0),
      Offset(px, size.height),
      Paint()
        ..color = RbColors.playhead
        ..strokeWidth = 1.5,
    );
  }

  @override
  bool shouldRepaint(MorphPlayheadPainter old) => old.time != time || old.total != total;
}
