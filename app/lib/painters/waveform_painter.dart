import 'package:flutter/material.dart';

import '../theme.dart';

/// Static waveform overview ([min, max] per bin). Repaints only when the
/// data changes.
class WaveformPainter extends CustomPainter {
  WaveformPainter(this.bins, this.color);
  final List<List<double>> bins;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    if (bins.isEmpty) return;
    final mid = size.height / 2;
    final paint = Paint()
      ..color = color.withValues(alpha: 0.55)
      ..strokeWidth = 1;
    final w = size.width / bins.length;
    for (var i = 0; i < bins.length; i++) {
      final b = bins[i];
      final x = i * w + w / 2;
      canvas.drawLine(Offset(x, mid - b[1].clamp(-1, 1) * mid), Offset(x, mid - b[0].clamp(-1, 1) * mid), paint);
    }
  }

  @override
  bool shouldRepaint(WaveformPainter old) => old.bins != bins || old.color != color;
}

/// Region, transition point and playhead over the waveform (track seconds).
class WaveformOverlayPainter extends CustomPainter {
  WaveformOverlayPainter({required this.duration, required this.region, required this.marker, required this.playhead, required this.color});
  final double duration;
  final (double, double)? region;
  final double? marker;
  final double? playhead;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    if (duration <= 0) return;
    double x(double t) => (t / duration * size.width).clamp(0.0, size.width);
    final r = region;
    if (r != null) {
      canvas.drawRect(Rect.fromLTRB(x(r.$1), 0, x(r.$2), size.height), Paint()..color = color.withValues(alpha: 0.15));
      final edge = Paint()
        ..color = color
        ..strokeWidth = 1;
      canvas.drawLine(Offset(x(r.$1), 0), Offset(x(r.$1), size.height), edge);
      canvas.drawLine(Offset(x(r.$2), 0), Offset(x(r.$2), size.height), edge);
    }
    final m = marker;
    if (m != null) {
      canvas.drawLine(
        Offset(x(m), 0),
        Offset(x(m), size.height),
        Paint()
          ..color = RbColors.secondary
          ..strokeWidth = 2,
      );
    }
    final p = playhead;
    if (p != null && p >= 0 && p <= duration) {
      canvas.drawLine(
        Offset(x(p), 0),
        Offset(x(p), size.height),
        Paint()
          ..color = RbColors.playhead
          ..strokeWidth = 1.2,
      );
    }
  }

  @override
  bool shouldRepaint(WaveformOverlayPainter old) =>
      old.duration != duration || old.region != region || old.marker != marker || old.playhead != playhead || old.color != color;
}
