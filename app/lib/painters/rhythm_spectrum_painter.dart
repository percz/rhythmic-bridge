import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../model/models.dart';
import '../theme.dart';

/// Log-frequency axis of the rhythmic spectrum (0.5–20 Hz).
class SpectrumAxis {
  static const lo = 0.5, hi = 20.0;
  static double x(double hz, double width) => (math.log(hz.clamp(lo, hi) / lo) / math.log(hi / lo)) * width;
  static double hz(double x, double width) => lo * math.pow(hi / lo, (x / width).clamp(0.0, 1.0));
}

/// Rhythmic (not audible) frequency spectrum: x = rhythm in Hz (log), y =
/// magnitude. Draws the chosen band (or the max over bands), its peaks, the
/// selected component of this track and, dashed, of the other track.
class RhythmSpectrumPainter extends CustomPainter {
  RhythmSpectrumPainter({required this.bands, required this.color, required this.peaks, this.selectedHz, this.otherHz, this.otherColor});
  final List<BandAnalysis> bands;
  final Color color;
  final List<(double, double, String?)> peaks;
  final double? selectedHz;
  final double? otherHz;
  final Color? otherColor;

  @override
  void paint(Canvas canvas, Size size) {
    final grid = Paint()..color = RbColors.grid;
    for (final g in [1.0, 2.0, 4.0, 8.0, 16.0]) {
      final x = SpectrumAxis.x(g, size.width);
      canvas.drawLine(Offset(x, 0), Offset(x, size.height), grid);
    }
    for (final b in bands) {
      final path = Path();
      var started = false;
      for (var i = 0; i < b.spectrumHz.length && i < b.spectrumMag.length; i++) {
        final f = b.spectrumHz[i];
        if (f < SpectrumAxis.lo || f > SpectrumAxis.hi) continue;
        final px = SpectrumAxis.x(f, size.width), py = size.height - b.spectrumMag[i].clamp(0, 1) * (size.height - 4);
        if (!started) {
          path.moveTo(px, py);
          started = true;
        } else {
          path.lineTo(px, py);
        }
      }
      canvas.drawPath(
        path,
        Paint()
          ..color = color.withValues(alpha: bands.length > 1 ? 0.45 : 0.9)
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1,
      );
    }
    for (final p in peaks) {
      final px = SpectrumAxis.x(p.$1, size.width), py = size.height - p.$2.clamp(0, 1) * (size.height - 4);
      canvas.drawCircle(Offset(px, py), p.$3 == null ? 2 : 3.5, Paint()..color = p.$3 == null ? RbColors.textDim : color);
    }
    final o = otherHz;
    if (o != null) {
      final px = SpectrumAxis.x(o, size.width);
      final paint = Paint()
        ..color = (otherColor ?? RbColors.textDim).withValues(alpha: 0.8)
        ..strokeWidth = 1;
      for (var y = 0.0; y < size.height; y += 6) {
        canvas.drawLine(Offset(px, y), Offset(px, math.min(y + 3, size.height)), paint);
      }
    }
    final s = selectedHz;
    if (s != null) {
      final px = SpectrumAxis.x(s, size.width);
      canvas.drawLine(
        Offset(px, 0),
        Offset(px, size.height),
        Paint()
          ..color = Colors.white
          ..strokeWidth = 1.5,
      );
    }
  }

  @override
  bool shouldRepaint(RhythmSpectrumPainter old) =>
      old.bands != bands || old.selectedHz != selectedHz || old.otherHz != otherHz || old.peaks != peaks || old.color != color;
}
