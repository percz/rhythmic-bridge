import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';

import '../engine/engine.dart';
import '../engine/transport_clock.dart';
import '../painters/timeline_painter.dart';
import '../theme.dart';
import '../util/timeline_limits.dart';
import '../widgets/panel_frame.dart';

/// Editable transition timeline. Click the ruler to seek, shift-drag it to
/// set a loop, double-click it to clear the loop. Drag the handles to move
/// voice entrances/exits, the morph window, Track B's launch and the
/// audition gain breakpoints (snapped to 10 ms).
class TransitionTimelinePanel extends StatefulWidget {
  const TransitionTimelinePanel({super.key});

  @override
  State<TransitionTimelinePanel> createState() => _TransitionTimelinePanelState();
}

class _TransitionTimelinePanelState extends State<TransitionTimelinePanel> {
  (double, double)? _loop;
  double? _loopStart;
  TimelineHandle? _drag;
  Offset? _dragPos;

  static double _snap(double t) => (t * 100).round() / 100;

  Map<String, dynamic> _tl(EngineController e) => (e.config['timeline'] as Map?)?.cast<String, dynamic>() ?? {};
  double _num(Map m, String k, double d) => (m[k] as num?)?.toDouble() ?? d;

  List<(double, double)> _gain(EngineController e, String key, double pre) {
    final pts = ((_tl(e)[key] as Map?)?['points'] as List?) ?? const [];
    return [for (final p in pts) (pre + ((p as Map)['time'] as num).toDouble(), (p['gain'] as num).toDouble())];
  }

  List<TimelineHandle> _handles(EngineController e) {
    final tl = _tl(e);
    final pre = _num(tl, 'pre_roll', 8);
    final p = (e.config['primary'] as Map?) ?? const {};
    final s = (e.config['secondary'] as Map?) ?? const {};
    if ((e.config['algorithm'] ?? 'single_euclidean') == 'single_euclidean') {
      final sc = (e.config['single'] as Map?) ?? const {};
      final start = pre + _num(p, 'entrance', 0), end = pre + _num(p, 'exit', 16);
      return [
        TimelineHandle('primary.entrance', start, 2),
        TimelineHandle('primary.exit', end, 2),
        TimelineHandle('single.entry_overlap', start + _num(sc, 'entry_overlap', 8), 3),
        TimelineHandle('single.exit_overlap', end - _num(sc, 'exit_overlap', 0), 3),
        TimelineHandle('timeline.b_launch', pre + _num(tl, 'b_launch', 12), 1),
        for (final (i, g) in _gain(e, 'gain_a', pre).indexed) TimelineHandle('gain_a.$i', g.$1, 0, gain: g.$2),
      ];
    }
    return [
      TimelineHandle('primary.entrance', pre + _num(p, 'entrance', 0), 2),
      TimelineHandle('primary.exit', pre + _num(p, 'exit', 16), 2),
      TimelineHandle('secondary.entrance', pre + _num(s, 'entrance', 3), 3),
      TimelineHandle('secondary.exit', pre + _num(s, 'exit', 15.5), 3),
      TimelineHandle('timeline.morph_start', pre + _num(tl, 'morph_start', 5), 4),
      TimelineHandle('timeline.morph_end', pre + _num(tl, 'morph_end', 12), 4),
      TimelineHandle('timeline.b_launch', pre + _num(tl, 'b_launch', 12), 1),
      for (final (i, g) in _gain(e, 'gain_a', pre).indexed) TimelineHandle('gain_a.$i', g.$1, 0, gain: g.$2),
      for (final (i, g) in _gain(e, 'gain_b', pre).indexed) TimelineHandle('gain_b.$i', g.$1, 1, gain: g.$2),
    ];
  }

  TimelineHandle? _hit(List<TimelineHandle> hs, Offset p, Size size, TimelineScale sc) {
    final lh = TimelineLanes.laneH(size.height);
    for (final h in hs) {
      final top = TimelineLanes.top(h.lane, size.height);
      final y = h.gain == null ? top + lh / 2 : top + lh - 3 - h.gain!.clamp(0, 1) * (lh - 6);
      final dy = h.gain == null ? (p.dy >= top && p.dy <= top + lh ? 0 : 99) : (p.dy - y).abs();
      if ((sc.x(h.time) - p.dx).abs() <= 6 && dy <= 8) return h;
    }
    return null;
  }

  void _commit(EngineController e, TimelineHandle h, Offset pos, Size size, TimelineScale sc) {
    final tl = _tl(e);
    final pre = _num(tl, 'pre_roll', 8);
    final rel = _snap(sc.t(pos.dx) - pre);
    final parts = h.id.split('.');
    if (parts[0] == 'gain_a' || parts[0] == 'gain_b') {
      final i = int.parse(parts[1]);
      final lh = TimelineLanes.laneH(size.height);
      final top = TimelineLanes.top(h.lane, size.height);
      final gain = ((top + lh - 3 - pos.dy) / (lh - 6)).clamp(0.0, 1.0);
      final pts = [for (final p in ((tl[parts[0]] as Map?)?['points'] as List? ?? const [])) Map<String, dynamic>.from(p as Map)];
      if (i < pts.length) {
        pts[i] = {'time': rel, 'gain': (gain * 100).round() / 100};
        pts.sort((a, b) => (a['time'] as num).compareTo(b['time'] as num));
        e.setConfigValue(['timeline', parts[0]], {'points': pts});
      }
      return;
    }
    if (parts[0] == 'single') {
      // Overlap handles: the distance from the bridge entrance / to the bridge exit.
      final p = (e.config['primary'] as Map?) ?? const {};
      final start = _num(p, 'entrance', 0), end = _num(p, 'exit', 16);
      final v = parts[1] == 'entry_overlap' ? rel - start : end - rel;
      e.setConfigValue(['single', parts[1]], v.clamp(0.0, (end - start).clamp(0.0, double.infinity)));
      return;
    }
    e.setConfigValue([parts[0], parts[1]], clampHandle(h.id, rel, e.config));
  }

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    final plan = e.plan;
    if (plan == null) {
      return const PanelFrame(
        title: 'Transition timeline',
        child: Center(
          child: Text('No transition yet', style: TextStyle(color: RbColors.textFaint)),
        ),
      );
    }
    final tl = _tl(e);
    final pre = _num(tl, 'pre_roll', 8);
    final p = (e.config['primary'] as Map?) ?? const {};
    final s = (e.config['secondary'] as Map?) ?? const {};
    final handles = _handles(e);
    return PanelFrame(
      title: 'Transition timeline',
      actions: [
        Text(
          'click ruler: seek · shift-drag: loop · double-click: clear loop · drag handles to edit',
          style: Theme.of(context).textTheme.labelSmall,
        ),
      ],
      child: Row(
        children: [
          SizedBox(
            width: 64,
            child: Column(
              children: [
                const SizedBox(height: TimelineLanes.ruler),
                for (final (i, n) in TimelineLanes.namesFor(plan).indexed)
                  Expanded(
                    child: Align(
                      alignment: Alignment.centerLeft,
                      child: Text(
                        n,
                        style: TextStyle(
                          fontSize: 10,
                          color: [RbColors.trackA, RbColors.trackB, RbColors.primary, RbColors.secondary, RbColors.textDim][i],
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
          Expanded(
            child: LayoutBuilder(
              builder: (context, box) {
                final size = Size(box.maxWidth, box.maxHeight);
                final sc = TimelineScale(plan.totalDuration, size.width);
                final dragged = _drag;
                final shown = [
                  for (final h in handles)
                    if (dragged != null && h.id == dragged.id && _dragPos != null)
                      TimelineHandle(h.id, sc.t(_dragPos!.dx), h.lane, gain: h.gain)
                    else
                      h,
                ];
                return Listener(
                  onPointerDown: (ev) {
                    final shift = HardwareKeyboard.instance.isShiftPressed;
                    if (ev.localPosition.dy <= TimelineLanes.ruler) {
                      if (shift) {
                        _loopStart = sc.t(ev.localPosition.dx);
                      } else {
                        e.seek(sc.t(ev.localPosition.dx));
                      }
                      return;
                    }
                    final h = _hit(handles, ev.localPosition, size, sc);
                    if (h != null) setState(() => (_drag = h, _dragPos = ev.localPosition));
                  },
                  onPointerMove: (ev) {
                    if (_drag != null) {
                      setState(() => _dragPos = ev.localPosition);
                    } else if (_loopStart != null) {
                      final t = sc.t(ev.localPosition.dx);
                      setState(() => _loop = (_loopStart! < t ? _loopStart! : t, _loopStart! < t ? t : _loopStart!));
                    }
                  },
                  onPointerUp: (ev) {
                    final h = _drag;
                    if (h != null) _commit(e, h, ev.localPosition, size, sc);
                    final l = _loop;
                    if (_loopStart != null && l != null && l.$2 - l.$1 > 0.05) e.setLoop(true, l.$1, l.$2);
                    setState(() {
                      _drag = null;
                      _dragPos = null;
                      _loopStart = null;
                    });
                  },
                  child: GestureDetector(
                    onDoubleTapDown: (d) {
                      if (d.localPosition.dy <= TimelineLanes.ruler) {
                        setState(() => _loop = null);
                        e.setLoop(false, 0, 0);
                      }
                    },
                    dragStartBehavior: DragStartBehavior.down,
                    child: Stack(
                      children: [
                        Positioned.fill(
                          child: RepaintBoundary(
                            child: CustomPaint(
                              painter: TimelinePainter(
                                plan: plan,
                                handles: shown,
                                gainA: _gain(e, 'gain_a', pre),
                                gainB: _gain(e, 'gain_b', pre),
                                windows: (
                                  (pre + _num(p, 'entrance', 0), pre + _num(p, 'exit', 16)),
                                  (pre + _num(s, 'entrance', 3), pre + _num(s, 'exit', 15.5)),
                                ),
                              ),
                            ),
                          ),
                        ),
                        Positioned.fill(
                          child: ValueListenableBuilder<TransportState>(
                            valueListenable: context.read<TransportClock>(),
                            builder: (_, t, _) => RepaintBoundary(
                              child: CustomPaint(
                                painter: TimelineOverlayPainter(total: plan.totalDuration, time: t.seconds, loop: _loop),
                              ),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}
