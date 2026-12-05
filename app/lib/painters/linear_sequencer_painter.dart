import 'package:flutter/material.dart' hide Step;

import '../model/models.dart';
import '../theme.dart';

/// Four rows: Track A rhythm, primary, secondary, Track B rhythm.
/// Cycle view: the primary cycle containing the display time, bridge voices
/// as step cells, source rhythms as ticks at their true times (they do not
/// share the bridge grid, which is the point). Absolute view: ±2 s around
/// the display time on one time axis, every event as a tick.
class LinearSequencerPainter extends CustomPainter {
  LinearSequencerPainter({required this.time, required this.plan, required this.absolute, required this.window, this.rows = allRows});

  /// Rows shown; the single bridge has no counter voice.
  final List<VoiceId> rows;
  static const singleRows = [VoiceId.sourceA, VoiceId.primary, VoiceId.sourceB];
  static List<VoiceId> rowsFor(TransitionPlan plan) => plan.single != null ? singleRows : allRows;

  final double time;
  final TransitionPlan plan;
  final bool absolute;

  /// (start, end) of the displayed window in timeline seconds.
  final (double, double) window;

  static const allRows = [VoiceId.sourceA, VoiceId.primary, VoiceId.secondary, VoiceId.sourceB];

  static Color colorOf(VoiceId v) => switch (v) {
    VoiceId.sourceA => RbColors.trackA,
    VoiceId.primary => RbColors.primary,
    VoiceId.secondary => RbColors.secondary,
    VoiceId.sourceB => RbColors.trackB,
  };

  @override
  void paint(Canvas canvas, Size size) {
    final (w0, w1) = window;
    if (w1 <= w0) return;
    final rowH = size.height / rows.length;
    double x(double t) => (t - w0) / (w1 - w0) * size.width;
    final faint = Paint()..color = RbColors.grid;
    for (var r = 0; r < rows.length; r++) {
      final v = rows[r];
      final top = r * rowH;
      canvas.drawRect(Rect.fromLTWH(0, top + rowH - 1, size.width, 1), faint);
      final color = colorOf(v);
      final voice = plan.voice(v);
      final bridge = v == VoiceId.primary || v == VoiceId.secondary;
      // Notes picked from the tracks' pulses are off the step grid: ticks.
      if (bridge && !absolute && !(plan.single?.pickFromTracks ?? false)) {
        final c = voice.cycleAt(time) ?? _nearest(voice, time);
        if (c != null && c.steps > 0) {
          final cw = size.width / c.steps;
          // Steps that actually play (events), so clipped cycles show honestly.
          final played = {
            for (final e in voice.events)
              if (e.cycle == c.index) e.step: e,
          };
          for (var i = 0; i < c.steps && i < c.pattern.steps.length; i++) {
            final st = c.pattern.steps[i];
            final rect = Rect.fromLTWH(i * cw + 1, top + 4, cw - 2, rowH - 8);
            if (!st.active) {
              canvas.drawRRect(RRect.fromRectAndRadius(rect, const Radius.circular(2)), Paint()..color = RbColors.panelRaised);
              continue;
            }
            final ev = played[i];
            final a = ev == null ? 0.25 : 0.45 + 0.55 * ev.velocity / 127;
            canvas.drawRRect(RRect.fromRectAndRadius(rect, const Radius.circular(2)), Paint()..color = color.withValues(alpha: a));
            if (st.accent) canvas.drawRect(Rect.fromLTWH(rect.left, rect.top, rect.width, 2), Paint()..color = Colors.white70);
          }
        }
      } else {
        final tick = Paint()
          ..color = color
          ..strokeWidth = 2;
        final start = voice.firstEventIndexAfter(w0);
        for (var k = start; k < voice.events.length; k++) {
          final e = voice.events[k];
          if (e.time >= w1) break;
          final h = bridge ? (rowH - 8) * (0.4 + 0.6 * e.velocity / 127) : rowH - 10;
          canvas.drawLine(Offset(x(e.time), top + rowH - 4), Offset(x(e.time), top + rowH - 4 - h), tick);
        }
      }
    }
    if (absolute) {
      // Cycle boundaries of the primary voice.
      final line = Paint()
        ..color = RbColors.textFaint
        ..strokeWidth = 1;
      for (final c in plan.primary.cycles) {
        if (c.start >= w0 && c.start <= w1) canvas.drawLine(Offset(x(c.start), 0), Offset(x(c.start), size.height), line);
      }
    }
    // Playhead.
    final px = x(time).clamp(0.0, size.width);
    canvas.drawLine(
      Offset(px, 0),
      Offset(px, size.height),
      Paint()
        ..color = RbColors.playhead
        ..strokeWidth = 1.2,
    );
  }

  static CycleInfo? _nearest(VoiceEvents v, double t) {
    if (v.cycles.isEmpty) return null;
    if (t < v.cycles.first.start) return v.cycles.first;
    return v.cycles.last;
  }

  @override
  bool shouldRepaint(LinearSequencerPainter old) =>
      old.time != time || old.plan != plan || old.absolute != absolute || old.window != window;
}
