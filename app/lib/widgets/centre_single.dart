import 'package:flutter/material.dart' hide Step;

import '../engine/engine.dart';
import '../model/models.dart';
import '../painters/three_ring_painter.dart';
import '../theme.dart';
import '../util/format.dart';

/// The three rings of the single bridge (repaints with the transport only).
class SingleRings extends StatelessWidget {
  const SingleRings({super.key, required this.plan, required this.single, required this.time, required this.cycle});
  final TransitionPlan plan;
  final SingleBridge single;
  final double time;
  final CycleInfo? cycle;

  @override
  Widget build(BuildContext context) {
    return Stack(
      children: [
        Positioned.fill(
          child: RepaintBoundary(
            child: CustomPaint(
              painter: ThreeRingPainter(time: time, plan: plan, single: single, cycle: cycle),
            ),
          ),
        ),
        Positioned(
          left: 4,
          top: 0,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              _legend(RbColors.trackA, 'Track A'),
              _legend(RbColors.primary, 'Bridge'),
              if (single.fillPulses > 0) _legend(RbColors.secondary, 'Fill'),
              _legend(RbColors.trackB, 'Track B'),
              _legend(RbColors.textFaint, 'Not played'),
              _legend(RbColors.textDim, 'Near source', hollow: true),
            ],
          ),
        ),
      ],
    );
  }

  Widget _legend(Color c, String t, {bool hollow = false}) => Padding(
    padding: const EdgeInsets.only(bottom: 2),
    child: Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: 7,
          height: 7,
          decoration: hollow
              ? BoxDecoration(
                  border: Border.all(color: c),
                  shape: BoxShape.circle,
                )
              : BoxDecoration(color: c, shape: BoxShape.circle),
        ),
        const SizedBox(width: 4),
        Text(t, style: const TextStyle(fontSize: 9, color: RbColors.textDim)),
      ],
    ),
  );
}

/// Numbers of the single bridge at the display time.
class SingleReadout extends StatelessWidget {
  const SingleReadout({super.key, required this.single, required this.cycle, required this.t});
  final SingleBridge single;
  final CycleInfo? cycle;
  final double t;

  @override
  Widget build(BuildContext context) {
    final style = Theme.of(context).textTheme.bodySmall!.copyWith(fontFeatures: const [FontFeature.tabularFigures()]);
    final s = single;
    final pattern = s.rotation == 0 ? 'E(${s.pulses},${s.steps})' : 'E(${s.pulses},${s.steps}) rot ${s.rotation}';
    final perCycleA = (s.freqA * s.cycleSeconds).round();
    final perCycleB = (s.freqB * s.cycleSeconds);
    return FittedBox(
      fit: BoxFit.scaleDown,
      alignment: Alignment.centerLeft,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(formatTime(t), style: style.copyWith(fontSize: 13, color: RbColors.text)),
          const SizedBox(height: 8),
          Text(
            'BRIDGE',
            style: style.copyWith(color: RbColors.primary, fontWeight: FontWeight.w600),
          ),
          Text(pattern, style: style.copyWith(fontSize: 16, color: RbColors.text)),
          Text('${s.pulses} pulses · ${s.steps} steps', style: style),
          Text(
            'relationship ${s.relationshipPulses}/${s.baseSteps} · grid offset ${s.gridOffset >= 0 ? '+' : ''}${s.gridOffset}',
            style: style,
          ),
          Text('cycle ${s.cycleSeconds.toStringAsFixed(3)} s · step ${(s.stepSeconds * 1000).toStringAsFixed(1)} ms', style: style),
          Text('average ${s.bridgeHz.toStringAsFixed(3)} Hz · ${(s.bridgeHz * 60).round()} per minute', style: style),
          if (s.fillPulses > 0) Text('fill ${s.fillPulses} per cycle', style: style.copyWith(color: RbColors.secondary)),
          Text('phase ${s.phaseSeconds.toStringAsFixed(3)} s · cycle ${cycle?.index ?? '-'}', style: style),
          const SizedBox(height: 8),
          Text('TRACK A ${s.freqA.toStringAsFixed(3)} Hz', style: style.copyWith(color: RbColors.trackA)),
          Text('$perCycleA ticks per cycle (${(1000 / s.freqA).toStringAsFixed(1)} ms)', style: style),
          Text('TRACK B ${s.freqB.toStringAsFixed(3)} Hz', style: style.copyWith(color: RbColors.trackB)),
          Text('${perCycleB.toStringAsFixed(perCycleB % 1 < 1e-6 ? 0 : 2)} ticks per cycle (÷${s.divider})', style: style),
          const SizedBox(height: 4),
          SizedBox(
            width: 180,
            child: Text(
              s.error < 1e-9
                  ? 'Average rate equals Track B\'s reference; single notes still fall between its ticks.'
                  : '${(s.error * 100).toStringAsFixed(2)} % from Track B\'s rate.',
              style: style.copyWith(fontSize: 9),
            ),
          ),
        ],
      ),
    );
  }
}

/// Edit row for the single bridge: pulses, steps, grid offset (prominent),
/// rotation and absolute phase. Changing steps or the offset keeps the pulse
/// count and the cycle duration.
class SingleEditRow extends StatelessWidget {
  const SingleEditRow({super.key, required this.e, required this.single});
  final EngineController e;
  final SingleBridge single;

  void _set(Map<String, dynamic> patch) => e.patchConfig({'single': patch});

  @override
  Widget build(BuildContext context) {
    final s = single;
    final cfg = (e.config['single'] as Map?) ?? const {};
    Widget stepper(String label, String value, VoidCallback? minus, VoidCallback? plus, {bool big = false}) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(label, style: Theme.of(context).textTheme.labelSmall?.copyWith(color: big ? RbColors.primary : null)),
        IconButton(visualDensity: VisualDensity.compact, iconSize: 14, icon: const Icon(Icons.remove), onPressed: minus),
        Text(
          value,
          style: TextStyle(fontSize: big ? 15 : 12, fontWeight: big ? FontWeight.w600 : null),
        ),
        IconButton(visualDensity: VisualDensity.compact, iconSize: 14, icon: const Icon(Icons.add), onPressed: plus),
      ],
    );
    final manualSteps = cfg['steps'] != null;
    return Wrap(
      crossAxisAlignment: WrapCrossAlignment.center,
      spacing: 4,
      children: [
        stepper(
          'GRID OFFSET',
          '${s.gridOffset >= 0 ? '+' : ''}${s.gridOffset}',
          s.steps > s.pulses ? () => _set({'grid_offset': s.gridOffset - 1, 'steps': null}) : null,
          s.steps < 128 ? () => _set({'grid_offset': s.gridOffset + 1, 'steps': null}) : null,
          big: true,
        ),
        stepper(
          'STEPS',
          '${s.steps}${manualSteps ? '*' : ''}',
          s.steps > s.pulses ? () => _set({'steps': s.steps - 1}) : null,
          s.steps < 128 ? () => _set({'steps': s.steps + 1}) : null,
        ),
        stepper(
          'PULSES',
          '${s.pulses}${cfg['pulses'] != null ? '*' : ''}',
          s.pulses > 1 ? () => _set({'pulses': s.pulses - 1}) : null,
          s.pulses < s.steps ? () => _set({'pulses': s.pulses + 1}) : null,
        ),
        stepper('ROT', '${s.rotation}', () => _set({'rotation': s.rotation - 1}), () => _set({'rotation': s.rotation + 1})),
        stepper(
          'PHASE',
          '${s.phaseSeconds.toStringAsFixed(2)} s',
          () => _set({'phase_seconds': s.phaseSeconds - 0.05}),
          () => _set({'phase_seconds': s.phaseSeconds + 0.05}),
        ),
        TextButton(
          onPressed: () => _set({
            'pulses': null,
            'base_steps': null,
            'steps': null,
            'cycle_seconds': null,
            'grid_offset': 5,
            'rotation': 0,
            'phase_seconds': 0.0,
          }),
          child: const Text('Reset to calculated', style: TextStyle(fontSize: 11)),
        ),
        Text(
          'Steps and grid offset keep the ${s.pulses} pulses and the ${s.cycleSeconds.toStringAsFixed(2)} s cycle; * = set by hand.',
          style: Theme.of(context).textTheme.bodySmall,
        ),
      ],
    );
  }
}
