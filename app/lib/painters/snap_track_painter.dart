import 'package:flutter/material.dart';

import '../theme.dart';

/// One mark on a [SnapTrackPainter] track.
typedef SnapMark = ({int value, Color color});

/// The track of a snapping slider: a thin bar, a coloured mark at every
/// suggested value, and the thumb. Static apart from the thumb; it repaints
/// only when the value, the range, the marks or the mode change.
class SnapTrackPainter extends CustomPainter {
  SnapTrackPainter({
    required this.min,
    required this.max,
    required this.value,
    required this.marks,
    required this.free,
    required this.onStop,
  });

  /// Horizontal inset of the first and last value, so the thumb fits.
  static const inset = 7.0;

  final int min;
  final int max;
  final int value;
  final List<SnapMark> marks;

  /// Any-value mode: the bar is drawn brighter, the marks stay as guides.
  final bool free;

  /// Whether [value] is one of the suggested values.
  final bool onStop;

  /// x position of [v] in a track of width [w].
  static double xOf(int v, int min, int max, double w) => inset + (max > min ? (v - min) / (max - min) : 0.5) * (w - 2 * inset);

  /// Nearest value at x position [x] in a track of width [w].
  static int valueAt(double x, int min, int max, double w) {
    final span = w - 2 * inset;
    if (span <= 0 || max <= min) return min;
    return (min + ((x - inset) / span).clamp(0.0, 1.0) * (max - min)).round();
  }

  @override
  void paint(Canvas canvas, Size size) {
    final cy = size.height / 2;
    final bar = RRect.fromRectAndRadius(Rect.fromLTRB(inset, cy - 1.5, size.width - inset, cy + 1.5), const Radius.circular(1.5));
    canvas.drawRRect(bar, Paint()..color = free ? RbColors.textDim : RbColors.border);
    for (final m in marks) {
      if (m.value < min || m.value > max) continue;
      final x = xOf(m.value, min, max, size.width);
      canvas.drawRect(Rect.fromLTRB(x - 1, cy - 6, x + 1, cy + 6), Paint()..color = m.color);
    }
    final tx = xOf(value.clamp(min, max), min, max, size.width);
    canvas.drawCircle(Offset(tx, cy), 6, Paint()..color = onStop ? RbColors.primary : RbColors.secondary);
    canvas.drawCircle(
      Offset(tx, cy),
      6,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.5
        ..color = RbColors.bg,
    );
  }

  @override
  bool shouldRepaint(SnapTrackPainter old) =>
      old.value != value || old.min != min || old.max != max || old.free != free || old.onStop != onStop || !_sameMarks(old.marks, marks);

  static bool _sameMarks(List<SnapMark> a, List<SnapMark> b) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i].value != b[i].value || a[i].color != b[i].color) return false;
    }
    return true;
  }
}
