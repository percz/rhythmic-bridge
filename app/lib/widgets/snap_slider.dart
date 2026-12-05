import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../model/models.dart';
import '../painters/snap_track_painter.dart';
import '../theme.dart';

/// Colour of a suggested value's mark, by its first reason.
Color stopColor(ValueStop s) {
  final t = s.tags;
  final a = t.contains('fit_a') || t.contains('grid_a');
  final b = t.contains('fit_b') || t.contains('grid_b');
  if (a && b) return RbColors.text;
  if (a) return RbColors.trackA;
  if (b) return RbColors.trackB;
  if (t.contains('own')) return RbColors.secondary;
  return RbColors.textDim;
}

/// An integer slider that only lands on the engine's suggested values
/// ([stops]), each marked on the track in its reason's colour, with the
/// reason shown underneath. The ‹ › buttons step to the previous / next
/// suggestion. Hold ⌥ while dragging, or switch to "any value", to reach
/// every integer in [min]..[max]. With no stops it behaves as a plain
/// integer slider.
class SnapSliderField extends StatefulWidget {
  const SnapSliderField({
    super.key,
    required this.label,
    required this.value,
    required this.min,
    required this.max,
    required this.stops,
    required this.onChanged,
    this.display,
    this.offStopText = 'Not a suggested value',
  });

  final String label;
  final int value;
  final int min;
  final int max;
  final List<ValueStop> stops;
  final ValueChanged<int> onChanged;

  /// Readout of a value (default: the number).
  final String Function(int value)? display;

  /// Caption when the value is not one of the stops.
  final String offStopText;

  @override
  State<SnapSliderField> createState() => _SnapSliderFieldState();
}

class _SnapSliderFieldState extends State<SnapSliderField> {
  bool _free = false;

  /// Value shown while dragging, before the engine has answered.
  int? _drag;
  Timer? _dragTimer;

  List<ValueStop> get _stops => [
    for (final s in widget.stops)
      if (s.value >= widget.min && s.value <= widget.max) s,
  ]..sort((a, b) => a.value.compareTo(b.value));

  bool get _snapping => !_free && _stops.isNotEmpty && !HardwareKeyboard.instance.isAltPressed;

  int _resolve(int raw) {
    if (!_snapping) return raw.clamp(widget.min, widget.max);
    var best = _stops.first.value;
    for (final s in _stops) {
      if ((s.value - raw).abs() < (best - raw).abs()) best = s.value;
    }
    return best;
  }

  void _set(int v) {
    if (v == (_drag ?? widget.value)) return;
    setState(() => _drag = v);
    widget.onChanged(v);
    // If the engine refuses the value, fall back to what it reports.
    _dragTimer?.cancel();
    _dragTimer = Timer(const Duration(milliseconds: 1500), () {
      if (mounted) setState(() => _drag = null);
    });
  }

  void _fromX(double x, double width) => _set(_resolve(SnapTrackPainter.valueAt(x, widget.min, widget.max, width)));

  /// Previous (dir −1) or next (+1) suggestion, or ±1 in any-value mode.
  int? _step(int dir) {
    final v = widget.value;
    if (!_snapping) {
      final n = v + dir;
      return n < widget.min || n > widget.max ? null : n;
    }
    final s = _stops.map((s) => s.value);
    final c = dir < 0 ? s.where((x) => x < v).toList() : s.where((x) => x > v).toList();
    if (c.isEmpty) return null;
    return dir < 0 ? c.last : c.first;
  }

  @override
  void didUpdateWidget(SnapSliderField old) {
    super.didUpdateWidget(old);
    if (old.value != widget.value) _drag = null;
  }

  @override
  void dispose() {
    _dragTimer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final small = Theme.of(context).textTheme.bodySmall;
    final shown = _drag ?? widget.value;
    final stops = _stops;
    final here = stops.where((s) => s.value == shown).firstOrNull;
    final marks = [for (final s in stops) (value: s.value, color: stopColor(s))];
    final prev = _step(-1), next = _step(1);
    Widget arrow(IconData icon, int? to) => IconButton(
      visualDensity: VisualDensity.compact,
      iconSize: 14,
      padding: EdgeInsets.zero,
      constraints: const BoxConstraints.tightFor(width: 22, height: 22),
      icon: Icon(icon),
      onPressed: to == null ? null : () => _set(to),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          height: 26,
          child: Row(
            children: [
              SizedBox(
                width: 86,
                child: Text(widget.label, style: small, overflow: TextOverflow.ellipsis),
              ),
              arrow(Icons.chevron_left, prev),
              Expanded(
                child: LayoutBuilder(
                  builder: (context, box) => GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTapDown: (d) => _fromX(d.localPosition.dx, box.maxWidth),
                    onHorizontalDragUpdate: (d) => _fromX(d.localPosition.dx, box.maxWidth),
                    child: RepaintBoundary(
                      child: CustomPaint(
                        size: Size(box.maxWidth, 26),
                        painter: SnapTrackPainter(
                          min: widget.min,
                          max: widget.max,
                          value: shown,
                          marks: marks,
                          free: _free,
                          onStop: here != null || stops.isEmpty,
                        ),
                      ),
                    ),
                  ),
                ),
              ),
              arrow(Icons.chevron_right, next),
              SizedBox(
                width: 44,
                child: Text(
                  widget.display?.call(shown) ?? '$shown',
                  textAlign: TextAlign.right,
                  style: const TextStyle(fontSize: 11, fontFeatures: [FontFeature.tabularFigures()]),
                ),
              ),
            ],
          ),
        ),
        if (stops.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(left: 86),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: Text(
                    here?.label ?? (stops.isEmpty ? '' : widget.offStopText),
                    style: small?.copyWith(color: here == null ? RbColors.secondary : null),
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
                if (stops.isNotEmpty)
                  Tooltip(
                    message: _free ? 'Snap to the suggested values again' : 'Allow every value (or hold ⌥ while dragging)',
                    child: InkWell(
                      onTap: () => setState(() => _free = !_free),
                      child: Padding(
                        padding: const EdgeInsets.symmetric(horizontal: 4),
                        child: Text(_free ? 'snap' : 'any value', style: small?.copyWith(color: RbColors.primary)),
                      ),
                    ),
                  ),
              ],
            ),
          ),
      ],
    );
  }
}
