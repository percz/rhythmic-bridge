import 'package:flutter/material.dart' hide Step;
import 'package:provider/provider.dart';

import '../engine/engine.dart';
import '../engine/transport_clock.dart';
import '../model/models.dart';
import '../painters/circular_euclid_painter.dart';
import '../painters/linear_sequencer_painter.dart';
import '../painters/morph_painter.dart';
import '../widgets/centre_single.dart';
import '../theme.dart';
import '../util/format.dart';
import '../widgets/panel_frame.dart';

const _presets = [(3, 8), (5, 8), (7, 12), (5, 16), (7, 16), (11, 16), (12, 16)];

/// The primary visual focus: circular Euclidean rings, the linear step
/// sequencer and the morph view with its scrubber. Every view draws the
/// engine's own cycles and events at one display time: the transport
/// position (the scrubber seeks the transport), or the scrubber alone when
/// there is no audio device.
class RhythmCenterPanel extends StatefulWidget {
  const RhythmCenterPanel({super.key});

  @override
  State<RhythmCenterPanel> createState() => _RhythmCenterPanelState();
}

class _RhythmCenterPanelState extends State<RhythmCenterPanel> {
  final _scrub = ValueNotifier<double>(-1);
  VoiceId _editVoice = VoiceId.primary;
  bool _absolute = false;

  @override
  void dispose() {
    _scrub.dispose();
    super.dispose();
  }

  double _displayTime(EngineController e, TransportState t, TransitionPlan plan) {
    if (e.hasAudioDevice && (t.playing || t.seconds > 0 || _scrub.value < 0)) {
      if (t.seconds > 0 || t.playing) return t.seconds;
    }
    if (_scrub.value >= 0) return _scrub.value;
    // Nothing played or scrubbed yet: show the start of the morph.
    final tl = plan.config['timeline'] as Map? ?? const {};
    return plan.transitionStart + ((tl['morph_start'] as num?)?.toDouble() ?? 0);
  }

  void _scrubTo(EngineController e, double t) {
    _scrub.value = t;
    e.seek(t);
  }

  Map<String, dynamic> _voiceCfg(EngineController e, VoiceId v) =>
      (e.config[v == VoiceId.primary ? 'primary' : 'secondary'] as Map?)?.cast<String, dynamic>() ?? {};

  String _key(VoiceId v) => v == VoiceId.primary ? 'primary' : 'secondary';

  bool _lockedCounter(EngineController e) => ((e.config['counter'] as Map?)?['type'] ?? 'locked') == 'locked';

  void _toggleStep(EngineController e, CycleInfo c, VoiceId v, int i, {bool accent = false}) {
    if (v == VoiceId.secondary && _lockedCounter(e)) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(
          content: Text('The counter voice is locked to the primary grid. Switch it to Independent in the controls to edit its steps.'),
        ),
      );
      return;
    }
    final steps = [
      for (var k = 0; k < c.pattern.steps.length; k++)
        {
          'active': k == i && !accent ? !c.pattern.steps[k].active : c.pattern.steps[k].active,
          'accent': k == i && accent ? !c.pattern.steps[k].accent : c.pattern.steps[k].accent,
          'velocity': c.pattern.steps[k].velocity,
        },
    ];
    e.patchConfig({
      _key(v): {
        'rhythm': {'type': 'custom'},
        'custom_pattern': {
          'steps': steps,
          'kind': {'kind': 'custom'},
        },
      },
    });
  }

  void _setEuclid(EngineController e, VoiceId v, CycleInfo c, {int? pulses, int? steps, int? rotation}) {
    final type = (_voiceCfg(e, v)['rhythm'] as Map?)?['type'] ?? 'auto_euclidean';
    final n = (steps ?? c.steps).clamp(1, 64);
    final k = (pulses ?? c.pulses).clamp(0, n);
    if (type == 'auto_euclidean') {
      // Keep morphing automatically; only override what the artist changed.
      final patch = <String, dynamic>{};
      if (steps != null) patch['steps_override'] = n;
      if (pulses != null) patch['pulses_override'] = k;
      if (rotation != null) patch['rotation'] = rotation;
      e.patchConfig({_key(v): patch});
    } else {
      e.patchConfig({
        _key(v): {
          'rhythm': {'type': 'fixed_euclidean', 'pulses': k, 'steps': n, 'rotation': rotation ?? c.rotation},
        },
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    final plan = e.plan;
    if (plan == null) {
      return const PanelFrame(
        title: 'Rhythm',
        child: Center(
          child: Text('Generate the demo or load two tracks to see the bridge', style: TextStyle(color: RbColors.textFaint)),
        ),
      );
    }
    final clock = context.read<TransportClock>();
    return PanelFrame(
      title: 'Rhythm',
      accent: RbColors.primary,
      actions: [
        Text('absolute time', style: Theme.of(context).textTheme.labelSmall),
        Switch(value: _absolute, onChanged: (v) => setState(() => _absolute = v)),
      ],
      child: AnimatedBuilder(
        animation: Listenable.merge([clock, _scrub]),
        builder: (context, _) {
          final t = _displayTime(e, clock.value, plan);
          final p = plan.primary.cycleAt(t) ?? _nearest(plan.primary, t);
          final s = plan.secondary.cycleAt(t) ?? _nearest(plan.secondary, t);
          final m = plan.morphSampleAt(t);
          final edit = _editVoice == VoiceId.primary ? p : s;
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                flex: 5,
                child: Row(
                  children: [
                    Expanded(
                      child: plan.single != null
                          ? SingleRings(plan: plan, single: plan.single!, time: t, cycle: p)
                          : _Rings(
                              plan: plan,
                              time: t,
                              primary: p,
                              secondary: s,
                              e: e,
                              onTap: (v, i, accent) {
                                final c = v == VoiceId.primary ? p : s;
                                if (c != null) _toggleStep(e, c, v, i, accent: accent);
                              },
                            ),
                    ),
                    SizedBox(
                      width: 190,
                      child: plan.single != null
                          ? SingleReadout(single: plan.single!, cycle: p, t: t)
                          : _Readout(p: p, s: s, m: m, ratio: plan.secondaryActualRatio, t: t, freqA: plan.freqA, freqB: plan.freqB),
                    ),
                  ],
                ),
              ),
              if (plan.single != null)
                SingleEditRow(e: e, single: plan.single!)
              else
                _EditRow(
                  voice: _editVoice,
                  cycle: edit,
                  rhythmType: ((_voiceCfg(e, _editVoice)['rhythm'] as Map?)?['type'] ?? 'auto_euclidean').toString(),
                  onVoice: (v) => setState(() => _editVoice = v),
                  onChange: (k, n, r) => edit == null ? null : _setEuclid(e, _editVoice, edit, pulses: k, steps: n, rotation: r),
                  onPreset: (k, n) => e.patchConfig({
                    _key(_editVoice): {
                      'rhythm': {'type': 'fixed_euclidean', 'pulses': k, 'steps': n, 'rotation': 0},
                    },
                  }),
                  onAuto: () => e.patchConfig({
                    _key(_editVoice): {
                      'rhythm': {'type': 'auto_euclidean'},
                      'pulses_override': null,
                      'steps_override': null,
                      'rotation': 0,
                    },
                  }),
                ),
              const SizedBox(height: 4),
              Expanded(
                flex: 2,
                child: _Linear(plan: plan, time: t, absolute: _absolute),
              ),
              const SizedBox(height: 4),
              Expanded(
                flex: 2,
                child: _Morph(plan: plan, time: t, onScrub: (v) => _scrubTo(e, v), e: e),
              ),
            ],
          );
        },
      ),
    );
  }

  static CycleInfo? _nearest(VoiceEvents v, double t) {
    if (v.cycles.isEmpty) return null;
    return t < v.cycles.first.start ? v.cycles.first : v.cycles.last;
  }
}

class _Rings extends StatelessWidget {
  const _Rings({
    required this.plan,
    required this.time,
    required this.primary,
    required this.secondary,
    required this.e,
    required this.onTap,
  });
  final TransitionPlan plan;
  final double time;
  final CycleInfo? primary;
  final CycleInfo? secondary;
  final EngineController e;
  final void Function(VoiceId, int, bool accent) onTap;

  bool _dim(String key) {
    final v = e.config[key] as Map? ?? const {};
    return v['enabled'] == false || v['mute'] == true;
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, box) {
        final size = Size(box.maxWidth, box.maxHeight);
        final g = RingGeometry(size);
        return GestureDetector(
          onTapUp: (d) {
            final h = g.hit(d.localPosition, primary, secondary);
            if (h != null) onTap(h.$1, h.$2, false);
          },
          onSecondaryTapUp: (d) {
            final h = g.hit(d.localPosition, primary, secondary);
            if (h != null) onTap(h.$1, h.$2, true);
          },
          onLongPressStart: (d) {
            final h = g.hit(d.localPosition, primary, secondary);
            if (h != null) onTap(h.$1, h.$2, true);
          },
          child: Stack(
            children: [
              RepaintBoundary(
                child: CustomPaint(
                  size: size,
                  painter: CircularEuclidPainter(
                    time: time,
                    plan: plan,
                    primary: primary,
                    secondary: secondary,
                    primaryDim: _dim('primary'),
                    secondaryDim: _dim('secondary'),
                  ),
                ),
              ),
              const Positioned(left: 4, top: 0, child: IgnorePointer(child: _RingLegend())),
            ],
          ),
        );
      },
    );
  }
}

/// Which ring is which, outermost first.
class _RingLegend extends StatelessWidget {
  const _RingLegend();

  static const _rows = [
    (RbColors.trackA, 'Track A'),
    (RbColors.primary, 'Primary'),
    (RbColors.secondary, 'Secondary'),
    (RbColors.trackB, 'Track B'),
  ];

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (final (c, t) in _rows)
          Padding(
            padding: const EdgeInsets.only(bottom: 2),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: 7,
                  height: 7,
                  decoration: BoxDecoration(color: c, shape: BoxShape.circle),
                ),
                const SizedBox(width: 4),
                Text(t, style: const TextStyle(fontSize: 9, color: RbColors.textDim)),
              ],
            ),
          ),
      ],
    );
  }
}

class _Readout extends StatelessWidget {
  const _Readout({
    required this.p,
    required this.s,
    required this.m,
    required this.ratio,
    required this.t,
    required this.freqA,
    required this.freqB,
  });
  final CycleInfo? p;
  final CycleInfo? s;
  final MorphSample? m;
  final double? ratio;
  final double t;

  /// Rhythmic frequencies (Hz) of the two tracks' chosen rhythms.
  final double freqA;
  final double freqB;

  @override
  Widget build(BuildContext context) {
    final style = Theme.of(context).textTheme.bodySmall!.copyWith(fontFeatures: const [FontFeature.tabularFigures()]);
    Widget voice(String name, Color c, CycleInfo? x) => Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            name,
            style: style.copyWith(color: c, fontWeight: FontWeight.w600),
          ),
          if (x == null)
            Text('—', style: style)
          else ...[
            Text(x.pattern.describe(), style: style.copyWith(fontSize: 14, color: RbColors.text)),
            Text('K ${x.pulses} · N ${x.steps} · rot ${x.rotation}', style: style),
            Text('${x.duration.toStringAsFixed(3)} s · ${x.frequencyHz.toStringAsFixed(3)} Hz', style: style),
            Text('virtual ${x.virtualBpm.toStringAsFixed(1)} BPM', style: style),
          ],
        ],
      ),
    );
    // A track's pulse rate, and how many of its pulses fit the primary cycle
    // on screen (compare with the primary's K).
    Widget track(String name, Color c, double f) => Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            name,
            style: style.copyWith(color: c, fontWeight: FontWeight.w600),
          ),
          if (f <= 0)
            Text('—', style: style)
          else
            Text(
              p == null ? '${f.toStringAsFixed(3)} Hz' : '${f.toStringAsFixed(3)} Hz · ${(f * p!.duration).toStringAsFixed(1)} per cycle',
              style: style,
            ),
        ],
      ),
    );
    return FittedBox(
      fit: BoxFit.scaleDown,
      alignment: Alignment.centerLeft,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          Text(formatTime(t), style: style.copyWith(fontSize: 13, color: RbColors.text)),
          Text('morph ${((m?.progress ?? 0) * 100).toStringAsFixed(0)} %', style: style),
          const SizedBox(height: 10),
          track('TRACK A', RbColors.trackA, freqA),
          voice('PRIMARY', RbColors.primary, p),
          voice('SECONDARY', RbColors.secondary, s),
          track('TRACK B', RbColors.trackB, freqB),
          if (ratio != null) Text('counter ratio ${ratio!.toStringAsFixed(3)} (actual)', style: style),
        ],
      ),
    );
  }
}

class _EditRow extends StatelessWidget {
  const _EditRow({
    required this.voice,
    required this.cycle,
    required this.rhythmType,
    required this.onVoice,
    required this.onChange,
    required this.onPreset,
    required this.onAuto,
  });
  final VoiceId voice;
  final CycleInfo? cycle;
  final String rhythmType;
  final ValueChanged<VoiceId> onVoice;
  final void Function(int? pulses, int? steps, int? rotation) onChange;
  final void Function(int pulses, int steps) onPreset;
  final VoidCallback onAuto;

  @override
  Widget build(BuildContext context) {
    final c = cycle;
    Widget stepper(String label, int value, void Function(int) set) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(label, style: Theme.of(context).textTheme.labelSmall),
        IconButton(
          visualDensity: VisualDensity.compact,
          iconSize: 14,
          icon: const Icon(Icons.remove),
          onPressed: c == null ? null : () => set(value - 1),
        ),
        Text('$value', style: const TextStyle(fontSize: 12)),
        IconButton(
          visualDensity: VisualDensity.compact,
          iconSize: 14,
          icon: const Icon(Icons.add),
          onPressed: c == null ? null : () => set(value + 1),
        ),
      ],
    );
    return Wrap(
      crossAxisAlignment: WrapCrossAlignment.center,
      spacing: 6,
      children: [
        SegmentedButton<VoiceId>(
          style: const ButtonStyle(visualDensity: VisualDensity.compact, textStyle: WidgetStatePropertyAll(TextStyle(fontSize: 11))),
          segments: const [
            ButtonSegment(value: VoiceId.primary, label: Text('Primary')),
            ButtonSegment(value: VoiceId.secondary, label: Text('Secondary')),
          ],
          selected: {voice},
          onSelectionChanged: (s) => onVoice(s.first),
        ),
        stepper('STEPS', c?.steps ?? 0, (v) => onChange(null, v, null)),
        stepper('PULSES', c?.pulses ?? 0, (v) => onChange(v, null, null)),
        stepper('ROT', c?.rotation ?? 0, (v) => onChange(null, null, v)),
        PopupMenuButton<(int, int)>(
          tooltip: 'Euclidean presets',
          itemBuilder: (_) => [for (final p in _presets) PopupMenuItem(value: p, child: Text('E(${p.$1},${p.$2})'))],
          onSelected: (p) => onPreset(p.$1, p.$2),
          child: const Padding(
            padding: EdgeInsets.all(4),
            child: Text('Presets ▾', style: TextStyle(fontSize: 11)),
          ),
        ),
        Chip(
          visualDensity: VisualDensity.compact,
          label: Text(
            rhythmType.replaceAll('_', ' ') + (rhythmType == 'auto_euclidean' ? ' (edits override)' : ''),
            style: const TextStyle(fontSize: 10),
          ),
        ),
        if (rhythmType != 'auto_euclidean')
          TextButton(
            onPressed: onAuto,
            child: const Text('Back to automatic', style: TextStyle(fontSize: 11)),
          ),
        Text('Tap a step to toggle it; right-click for an accent.', style: Theme.of(context).textTheme.bodySmall),
      ],
    );
  }
}

class _Linear extends StatelessWidget {
  const _Linear({required this.plan, required this.time, required this.absolute});
  final TransitionPlan plan;
  final double time;
  final bool absolute;

  @override
  Widget build(BuildContext context) {
    final c = plan.primary.cycleAt(time) ?? (plan.primary.cycles.isEmpty ? null : plan.primary.cycles.first);
    final window = absolute ? (time - 2.0, time + 2.0) : (c?.start ?? 0.0, c?.end ?? 1.0);
    final style = Theme.of(context).textTheme.bodySmall!;
    String info(VoiceId v) {
      final voice = plan.voice(v);
      if (v == VoiceId.sourceA || v == VoiceId.sourceB) {
        final f = v == VoiceId.sourceA ? plan.freqA : plan.freqB;
        return '${f.toStringAsFixed(3)} Hz source';
      }
      final x = voice.cycleAt(time);
      if (x == null) return '—';
      return 'K${x.pulses} N${x.steps} ${x.duration.toStringAsFixed(2)}s ${x.frequencyHz.toStringAsFixed(2)}Hz r${x.rotation}';
    }

    return Row(
      children: [
        SizedBox(
          width: 70,
          child: Column(
            children: [
              for (final v in LinearSequencerPainter.rowsFor(plan))
                Expanded(
                  child: Align(
                    alignment: Alignment.centerLeft,
                    child: Text(v.label.replaceAll(' bridge voice', ''), style: style.copyWith(color: LinearSequencerPainter.colorOf(v))),
                  ),
                ),
            ],
          ),
        ),
        Expanded(
          child: RepaintBoundary(
            child: CustomPaint(
              painter: LinearSequencerPainter(
                time: time,
                plan: plan,
                absolute: absolute,
                window: window,
                rows: LinearSequencerPainter.rowsFor(plan),
              ),
              size: Size.infinite,
            ),
          ),
        ),
        SizedBox(
          width: 170,
          child: Column(
            children: [
              for (final v in LinearSequencerPainter.rowsFor(plan))
                Expanded(
                  child: Align(
                    alignment: Alignment.centerRight,
                    child: Text(info(v), style: style.copyWith(fontSize: 10)),
                  ),
                ),
            ],
          ),
        ),
      ],
    );
  }
}

class _Morph extends StatelessWidget {
  const _Morph({required this.plan, required this.time, required this.onScrub, required this.e});
  final TransitionPlan plan;
  final double time;
  final ValueChanged<double> onScrub;
  final EngineController e;

  (double, double)? _stage() {
    final stages = plan.markers.where((m) => m.kind == 'stage').toList();
    for (var i = 0; i < stages.length; i++) {
      final end = i + 1 < stages.length ? stages[i + 1].time : plan.totalDuration;
      if (time >= stages[i].time && time < end && end > stages[i].time) return (stages[i].time, end);
    }
    return null;
  }

  @override
  Widget build(BuildContext context) {
    final m = plan.morphSampleAt(time);
    final c = plan.primary.cycleAt(time);
    final style = Theme.of(context).textTheme.bodySmall!;
    final first = plan.morphTable.isEmpty ? null : plan.morphTable.first;
    final last = plan.morphTable.isEmpty ? null : plan.morphTable.last;
    return Row(
      children: [
        SizedBox(
          width: 70,
          child: Column(
            children: [
              for (final l in MorphChartPainter.lanes)
                Expanded(
                  child: Align(
                    alignment: Alignment.centerLeft,
                    child: Text(l, style: style),
                  ),
                ),
            ],
          ),
        ),
        Expanded(
          child: LayoutBuilder(
            builder: (context, box) {
              double toT(double x) => (x / box.maxWidth).clamp(0.0, 1.0) * plan.totalDuration;
              return GestureDetector(
                onTapDown: (d) => onScrub(toT(d.localPosition.dx)),
                onHorizontalDragUpdate: (d) => onScrub(toT(d.localPosition.dx)),
                child: Stack(
                  children: [
                    Positioned.fill(
                      child: RepaintBoundary(child: CustomPaint(painter: MorphChartPainter(plan))),
                    ),
                    Positioned.fill(
                      child: RepaintBoundary(child: CustomPaint(painter: MorphPlayheadPainter(time, plan.totalDuration))),
                    ),
                  ],
                ),
              );
            },
          ),
        ),
        SizedBox(
          width: 170,
          child: FittedBox(
            fit: BoxFit.scaleDown,
            alignment: Alignment.centerRight,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.end,
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                if (first != null && last != null) ...[
                  Text('${first.frequencyHz.toStringAsFixed(2)} → ${last.frequencyHz.toStringAsFixed(2)} Hz', style: style),
                  Text(
                    'K ${first.pulses} → ${last.pulses} · ${first.bpm.toStringAsFixed(0)} → ${last.bpm.toStringAsFixed(0)} BPM',
                    style: style,
                  ),
                ],
                if (m != null)
                  Text(
                    'now ${(m.progress * 100).toStringAsFixed(0)} % · ${m.frequencyHz.toStringAsFixed(3)} Hz · K${m.pulses}/${m.steps} · phase ${m.phase.toStringAsFixed(1)}',
                    style: style.copyWith(color: RbColors.text, fontSize: 10),
                  ),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    TextButton(
                      onPressed: c == null
                          ? null
                          : () async {
                              await e.setLoop(true, c.start, c.end);
                              await e.seek(c.start);
                              await e.play();
                            },
                      child: const Text('Loop cycle', style: TextStyle(fontSize: 10)),
                    ),
                    TextButton(
                      onPressed: _stage() == null
                          ? null
                          : () async {
                              final s = _stage()!;
                              await e.setLoop(true, s.$1, s.$2);
                              await e.seek(s.$1);
                              await e.play();
                            },
                      child: const Text('Loop stage', style: TextStyle(fontSize: 10)),
                    ),
                    TextButton(
                      onPressed: () => e.setLoop(false, 0, 0),
                      child: const Text('Clear loop', style: TextStyle(fontSize: 10)),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ],
    );
  }
}
