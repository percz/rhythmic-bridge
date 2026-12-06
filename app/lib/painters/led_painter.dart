import 'package:flutter/material.dart';

/// One LED: a dark lens, and when lit a bright core with a soft halo whose
/// strength follows the hit's velocity. It repaints only when [velocity]
/// changes (on/off or a new hit), never every frame.
class LedPainter extends CustomPainter {
  LedPainter({required this.color, required this.velocity, this.glow = true});

  final Color color;

  /// 0 = dark, else the lit hit's MIDI velocity (1..127).
  final int velocity;

  /// Draw the halo (off under reduced motion).
  final bool glow;

  @override
  void paint(Canvas canvas, Size size) {
    final c = size.center(Offset.zero);
    final r = size.shortestSide * 0.32;
    // Lens (always drawn).
    canvas.drawCircle(c, r, Paint()..color = Color.lerp(const Color(0xFF0B0F14), color, 0.18)!);
    canvas.drawCircle(
      c,
      r,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1
        ..color = color.withValues(alpha: 0.45),
    );
    if (velocity <= 0) return;
    final level = 0.55 + 0.45 * (velocity.clamp(1, 127) / 127);
    if (glow) {
      canvas.drawCircle(
        c,
        size.shortestSide * 0.5,
        Paint()
          ..shader = RadialGradient(
            colors: [
              color.withValues(alpha: 0.55 * level),
              color.withValues(alpha: 0),
            ],
          ).createShader(Rect.fromCircle(center: c, radius: size.shortestSide * 0.5)),
      );
    }
    canvas.drawCircle(c, r, Paint()..color = color.withValues(alpha: level));
    canvas.drawCircle(c.translate(-r * 0.3, -r * 0.3), r * 0.3, Paint()..color = Colors.white.withValues(alpha: 0.55 * level));
  }

  @override
  bool shouldRepaint(LedPainter old) => old.velocity != velocity || old.color != color || old.glow != glow;
}
