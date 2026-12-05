import 'package:flutter/material.dart';

/// Colour vocabulary from the brief: Track A cyan, Track B purple, primary
/// bridge voice teal, secondary bridge voice amber.
class RbColors {
  RbColors._();

  static const trackA = Color(0xFF38BDF8);
  static const trackB = Color(0xFFA78BFA);
  static const primary = Color(0xFF2DD4BF);
  static const secondary = Color(0xFFFBBF24);

  static const bg = Color(0xFF0B0F14);
  static const panel = Color(0xFF121820);
  static const panelRaised = Color(0xFF18212B);
  static const border = Color(0xFF243040);
  static const grid = Color(0xFF1C2631);
  static const text = Color(0xFFE6EDF3);
  static const textDim = Color(0xFF8B9BB0);
  static const textFaint = Color(0xFF55667A);
  static const playhead = Color(0xFFF8FAFC);
  static const danger = Color(0xFFF87171);
  static const ok = Color(0xFF4ADE80);

  static Color voice(String voice) => switch (voice) {
        'secondary' => secondary,
        'source_a' => trackA,
        'source_b' => trackB,
        _ => primary,
      };
}

ThemeData buildRbTheme() {
  final base = ThemeData(brightness: Brightness.dark, useMaterial3: true);
  final scheme = ColorScheme.fromSeed(
    seedColor: RbColors.primary,
    brightness: Brightness.dark,
    surface: RbColors.panel,
  );
  return base.copyWith(
    colorScheme: scheme,
    scaffoldBackgroundColor: RbColors.bg,
    canvasColor: RbColors.bg,
    visualDensity: VisualDensity.compact,
    dividerColor: RbColors.border,
    textTheme: base.textTheme.apply(bodyColor: RbColors.text, displayColor: RbColors.text).copyWith(
          bodySmall: const TextStyle(fontSize: 11, color: RbColors.textDim),
          bodyMedium: const TextStyle(fontSize: 12, color: RbColors.text),
          labelSmall: const TextStyle(fontSize: 10, color: RbColors.textDim, letterSpacing: 0.4),
          titleSmall: const TextStyle(fontSize: 12, fontWeight: FontWeight.w600, color: RbColors.text),
        ),
    sliderTheme: const SliderThemeData(
      trackHeight: 2,
      thumbShape: RoundSliderThumbShape(enabledThumbRadius: 6),
      overlayShape: RoundSliderOverlayShape(overlayRadius: 12),
    ),
    inputDecorationTheme: const InputDecorationTheme(
      isDense: true,
      border: OutlineInputBorder(),
      contentPadding: EdgeInsets.symmetric(horizontal: 8, vertical: 6),
    ),
    tooltipTheme: const TooltipThemeData(waitDuration: Duration(milliseconds: 400)),
  );
}
