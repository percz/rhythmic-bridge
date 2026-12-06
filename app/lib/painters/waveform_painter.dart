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

/// The analysis region over the waveform (track seconds), always shown: the
/// audio outside it is dimmed, the region gets a tinted band with solid
/// edges, grab tabs and an "Analysis" label. Static: it repaints only when
/// the region changes, never with the playhead.
class AnalysisRegionPainter extends CustomPainter {
  AnalysisRegionPainter({required this.duration, required this.region, required this.color, this.dragging = false});
  final double duration;
  final (double, double)? region;
  final Color color;
  final bool dragging;

  @override
  void paint(Canvas canvas, Size size) {
    final r = region;
    if (duration <= 0 || r == null) return;
    double x(double t) => (t / duration * size.width).clamp(0.0, size.width);
    final (x0, x1) = (x(r.$1), x(r.$2));
    // Dim what is not analysed.
    final dim = Paint()..color = Colors.black.withValues(alpha: 0.45);
    canvas.drawRect(Rect.fromLTRB(0, 0, x0, size.height), dim);
    canvas.drawRect(Rect.fromLTRB(x1, 0, size.width, size.height), dim);
    // Tinted band, top bar and solid edges.
    canvas.drawRect(Rect.fromLTRB(x0, 0, x1, size.height), Paint()..color = color.withValues(alpha: dragging ? 0.30 : 0.20));
    canvas.drawRect(Rect.fromLTRB(x0, 0, x1, 3), Paint()..color = color);
    canvas.drawRect(Rect.fromLTRB(x0, size.height - 3, x1, size.height), Paint()..color = color);
    final edge = Paint()
      ..color = color
      ..strokeWidth = 2;
    canvas.drawLine(Offset(x0, 0), Offset(x0, size.height), edge);
    canvas.drawLine(Offset(x1, 0), Offset(x1, size.height), edge);
    // Grab tabs at mid-height.
    final tab = Paint()..color = color;
    for (final ex in [x0, x1]) {
      canvas.drawRRect(
        RRect.fromRectAndRadius(Rect.fromCenter(center: Offset(ex, size.height / 2), width: 6, height: 18), const Radius.circular(2)),
        tab,
      );
    }
    // Label inside the band when it fits.
    final label = TextPainter(
      text: TextSpan(
        text: 'Analysis ${(r.$2 - r.$1).toStringAsFixed(1)} s',
        style: const TextStyle(color: Colors.black, fontSize: 9, fontWeight: FontWeight.w600),
      ),
      textDirection: TextDirection.ltr,
    )..layout();
    if (label.width + 8 <= x1 - x0) {
      canvas.drawRRect(
        RRect.fromRectAndRadius(Rect.fromLTWH(x0 + 3, 5, label.width + 6, label.height + 2), const Radius.circular(2)),
        Paint()..color = color,
      );
      label.paint(canvas, Offset(x0 + 6, 6));
    }
  }

  @override
  bool shouldRepaint(AnalysisRegionPainter old) =>
      old.duration != duration || old.region != region || old.color != color || old.dragging != dragging;
}

/// Transition point and playhead over the waveform (track seconds).
class WaveformOverlayPainter extends CustomPainter {
  WaveformOverlayPainter({required this.duration, required this.marker, required this.playhead, required this.color});
  final double duration;
  final double? marker;
  final double? playhead;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    if (duration <= 0) return;
    double x(double t) => (t / duration * size.width).clamp(0.0, size.width);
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
      old.duration != duration || old.marker != marker || old.playhead != playhead || old.color != color;
}
