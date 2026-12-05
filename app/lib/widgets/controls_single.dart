import 'package:flutter/material.dart';

import '../engine/engine.dart';
import '../model/models.dart';

import '../util/format.dart';
import 'controls_fields.dart';

/// The simplified controls of the single Euclidean bridge (the default).
class SingleBridgeControls extends StatefulWidget {
  const SingleBridgeControls({super.key, required this.e});
  final EngineController e;

  @override
  State<SingleBridgeControls> createState() => _SingleBridgeControlsState();
}

class _SingleBridgeControlsState extends State<SingleBridgeControls> {
  bool _snap = true;

  Map<String, dynamic> _m(dynamic v) => (v as Map?)?.cast<String, dynamic>() ?? <String, dynamic>{};
  double _d(Map m, String k, double def) => (m[k] as num?)?.toDouble() ?? def;
  int _i(Map m, String k, int def) => (m[k] as num?)?.toInt() ?? def;

  EngineController get e => widget.e;
  Map<String, dynamic> get s => _m(e.config['single']);
  Map<String, dynamic> get tl => _m(e.config['timeline']);
  double get pre => _d(tl, 'pre_roll', 16);
  double get total => pre + _d(tl, 'duration', 68) + _d(tl, 'post_roll', 16);
  double get beat => 60 / ((e.config['bpm_a'] as num?)?.toDouble() ?? 120);

  /// Absolute (audition) seconds, snapped to Track A's beats when enabled.
  double _snapAbs(double t) => _snap ? (t / beat).roundToDouble() * beat : (t * 100).roundToDouble() / 100;

  void _setS(Map<String, dynamic> p) => e.patchConfig({'single': p});

  @override
  Widget build(BuildContext context) {
    final sb = e.plan?.single;
    final small = Theme.of(context).textTheme.bodySmall;
    final primary = _m(e.config['primary']);
    final ins = _m(primary['instrument']);
    final gating = _m(s['gating']);
    final cycle = sb?.cycleSeconds ?? 6;
    final subsB = (s['subdivisions_b'] as List? ?? const [1, 2, 3, 4, 6, 8]).map((x) => (x as num).toInt()).toList();
    final bridgeStart = pre + _d(primary, 'entrance', 0);
    final bridgeEnd = pre + _d(primary, 'exit', 68);
    final launch = pre + _d(tl, 'b_launch', 40);
    final aExit = _trackAExit();

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SectionTitle('Source rhythms'),
        StepperField(
          label: 'A subdivision',
          value: _i(s, 'subdivision_a', 3),
          min: 1,
          max: 12,
          onChanged: (x) => _setS({'subdivision_a': x}),
          suffix: sb == null ? null : '${sb.freqA.toStringAsFixed(3)} Hz',
        ),
        DropField<int>(
          label: 'B subdivision',
          value: _i(s, 'subdivision_b', 0),
          items: [
            (0, 'Closest to A${sb?.subdivisionB != null ? ' (${sb!.subdivisionB})' : ''}'),
            for (final x in subsB) (x, '$x per beat'),
          ],
          onChanged: (x) => _setS({'subdivision_b': x == 0 ? null : x}),
        ),
        StepperField(
          label: 'Incoming divider',
          value: _i(s, 'incoming_divider', 2),
          min: 1,
          max: 8,
          onChanged: (x) => _setS({'incoming_divider': x}),
          suffix: sb == null ? null : '${sb.freqB.toStringAsFixed(3)} Hz',
        ),
        SwitchField(
          label: 'Use the components selected in the track panels',
          value: s['use_components'] != false,
          onChanged: (b) => _setS({'use_components': b}),
        ),
        const SectionTitle('Bridge rhythm'),
        if (sb != null) ...[
          Text(
            'Calculated ${sb.pulses}/${sb.baseSteps}: ${sb.pulses} pulses every ${sb.cycleSeconds.toStringAsFixed(3)} s, ${sb.bridgeHz.toStringAsFixed(3)} Hz on average.',
            style: small,
          ),
          const SizedBox(height: 4),
          Wrap(
            spacing: 4,
            runSpacing: 4,
            children: [
              for (final (k, n, err) in sb.approximations.reversed.take(5))
                ChoiceChip(
                  visualDensity: VisualDensity.compact,
                  label: Text('$k/$n${err < 1e-9 ? '' : ' ${(err * 100).toStringAsFixed(1)}%'}', style: const TextStyle(fontSize: 10)),
                  selected: sb.pulses == k && sb.baseSteps == n,
                  onSelected: (_) => _setS({'pulses': k, 'base_steps': n, 'steps': null, 'cycle_seconds': null}),
                ),
            ],
          ),
        ],
        SliderField(
          label: 'Grid offset',
          value: (sb?.gridOffset ?? _i(s, 'grid_offset', 5)).toDouble(),
          min: -20,
          max: 20,
          divisions: 40,
          decimals: 0,
          onChanged: (x) => _setS({'grid_offset': x.round(), 'steps': null}),
        ),
        Text(
          sb == null
              ? ''
              : 'E(${sb.pulses},${sb.steps}): ${(sb.stepSeconds * 1000).toStringAsFixed(1)} ms steps; Track A\'s grid is ${(1000 / sb.freqA).toStringAsFixed(1)} ms.',
          style: small,
        ),
        StepperField(
          label: 'Steps',
          value: sb?.steps ?? 41,
          min: sb?.pulses ?? 1,
          max: 128,
          onChanged: (x) => _setS({'steps': x}),
          suffix: s['steps'] == null ? 'from grid offset' : 'set by hand',
        ),
        StepperField(
          label: 'Pulses',
          value: sb?.pulses ?? 17,
          min: 1,
          max: sb?.steps ?? 128,
          onChanged: (x) => _setS({'pulses': x}),
          suffix: s['pulses'] == null ? 'calculated' : 'set by hand',
        ),
        StepperField(label: 'Rotation', value: _i(s, 'rotation', 0), min: -64, max: 64, onChanged: (x) => _setS({'rotation': x})),
        SliderField(
          label: 'Phase',
          value: _d(s, 'phase_seconds', 0),
          min: -cycle,
          max: cycle,
          decimals: 3,
          unit: ' s',
          onChanged: (x) => _setS({'phase_seconds': x}),
        ),
        Row(
          children: [
            Expanded(
              child: SliderField(
                label: 'Cycle',
                value: _d(s, 'cycle_seconds', cycle),
                min: 0.5,
                max: 16,
                decimals: 2,
                unit: ' s',
                onChanged: (x) => _setS({'cycle_seconds': x}),
              ),
            ),
            if (s['cycle_seconds'] != null)
              TextButton(
                onPressed: () => _setS({'cycle_seconds': null}),
                child: const Text('Auto', style: TextStyle(fontSize: 11)),
              ),
          ],
        ),
        const SectionTitle('Musical'),
        DropField<String>(
          label: 'Bridge sound',
          value: (ins['kind'] ?? 'square').toString(),
          items: const [
            ('square', 'Square synth'),
            ('triangle', 'Triangle synth'),
            ('sine', 'Sine synth'),
            ('fm_metallic', 'Metallic FM'),
            ('hi_hat', 'Hi-hat'),
            ('noise_perc', 'Noise percussion'),
            ('click', 'Click'),
          ],
          onChanged: (k) => e.patchConfig({
            'primary': {
              'instrument': {'kind': k},
            },
          }),
        ),
        _noteStepper(
          'Bridge note',
          primary,
          (n) => e.patchConfig({
            'primary': {
              'pitch': {'type': 'fixed', 'note': n},
            },
          }),
        ),
        SliderField(
          label: 'Decay',
          value: _d(ins, 'decay_ms', 120),
          min: 10,
          max: 1000,
          decimals: 0,
          unit: ' ms',
          onChanged: (x) => e.patchConfig({
            'primary': {
              'instrument': {'decay_ms': x},
            },
          }),
        ),
        SliderField(
          label: 'Bridge gain',
          value: _d(primary, 'gain_db', -6),
          min: -40,
          max: 6,
          decimals: 1,
          unit: ' dB',
          onChanged: (x) => e.patchConfig({
            'primary': {'gain_db': x},
          }),
        ),
        SliderField(
          label: 'Velocity',
          value: _d(primary, 'velocity', 100),
          min: 1,
          max: 127,
          divisions: 126,
          decimals: 0,
          onChanged: (x) => e.patchConfig({
            'primary': {'velocity': x.round(), 'velocity_min': x.round()},
          }),
        ),
        DropField<String>(
          label: 'Accents',
          value: (primary['accent_mode'] ?? 'none').toString(),
          items: const [('none', 'None'), ('cycle_start', 'Cycle start'), ('beats', 'On beats'), ('alternate', 'Alternate')],
          onChanged: (x) => e.patchConfig({
            'primary': {'accent_mode': x},
          }),
        ),
        _noteStepper(
          'Outgoing note',
          _m(s['outgoing']),
          (n) => _setS({
            'outgoing': {
              'pitch': {'type': 'fixed', 'note': n},
            },
          }),
        ),
        _noteStepper(
          'Incoming note',
          _m(s['incoming']),
          (n) => _setS({
            'incoming': {
              'pitch': {'type': 'fixed', 'note': n},
            },
          }),
        ),
        SliderField(
          label: 'Reference gain',
          value: _d(_m(s['outgoing']), 'gain_db', -12),
          min: -40,
          max: 6,
          decimals: 1,
          unit: ' dB',
          onChanged: (x) => _setS({
            'outgoing': {'gain_db': x},
            'incoming': {'gain_db': x},
          }),
        ),
        SwitchField(
          label: 'Dynamic gating of the references',
          value: gating['enabled'] != false,
          onChanged: (b) => _setS({
            'gating': {'enabled': b},
          }),
        ),
        if (gating['enabled'] != false) ...[
          SliderField(
            label: 'Min tolerance',
            value: _d(gating, 'min_tolerance_ms', 0),
            min: 0,
            max: 300,
            decimals: 0,
            unit: ' ms',
            onChanged: (x) => _setS({
              'gating': {'min_tolerance_ms': x},
            }),
          ),
          SliderField(
            label: 'Max tolerance',
            value: _d(gating, 'max_tolerance_ms', 185),
            min: 0,
            max: 300,
            decimals: 0,
            unit: ' ms',
            onChanged: (x) => _setS({
              'gating': {'max_tolerance_ms': x},
            }),
          ),
          if (e.plan != null) Text('${e.plan!.gated.length} reference notes skipped (dimmed on the rings).', style: small),
        ],
        const SectionTitle('Transition'),
        SwitchField(
          label: 'Snap times to Track A\'s beats (${(beat * 1000).round()} ms)',
          value: _snap,
          onChanged: (b) => setState(() => _snap = b),
        ),
        _time(
          'Bridge start',
          bridgeStart,
          0,
          bridgeEnd,
          (t) => e.patchConfig({
            'primary': {'entrance': t - pre},
          }),
        ),
        _time(
          'Bridge end',
          bridgeEnd,
          bridgeStart,
          total,
          (t) => e.patchConfig({
            'primary': {'exit': t - pre},
          }),
        ),
        SliderField(
          label: 'Outgoing overlap',
          value: _d(s, 'entry_overlap', 8),
          min: 0,
          max: 32,
          decimals: 1,
          unit: ' s',
          onChanged: (x) => _setS({'entry_overlap': _snap ? (x / beat).roundToDouble() * beat : x}),
        ),
        SliderField(
          label: 'Incoming overlap',
          value: _d(s, 'exit_overlap', 0),
          min: 0,
          max: 32,
          decimals: 1,
          unit: ' s',
          onChanged: (x) => _setS({'exit_overlap': _snap ? (x / beat).roundToDouble() * beat : x}),
        ),
        _time('Track A exit', aExit, 1, total, _setTrackAExit),
        _time(
          'Track B entrance',
          launch,
          pre,
          pre + _d(tl, 'duration', 68),
          (t) => e.patchConfig({
            'timeline': {
              'b_launch': t - pre,
              'gain_b': {
                'points': [
                  {'time': t - pre, 'gain': 1.0},
                ],
              },
            },
          }),
        ),
        Text(
          aExit <= launch
              ? 'The sources do not overlap: the bridge carries ${(launch - aExit).toStringAsFixed(1)} s on its own.'
              : 'The sources overlap for ${(aExit - launch).toStringAsFixed(1)} s.',
          style: small,
        ),
      ],
    );
  }

  Widget _noteStepper(String label, Map<String, dynamic> voice, ValueChanged<int> set) {
    final note = _i(_m(voice['pitch']), 'note', 48);
    return StepperField(label: label, value: note, min: 0, max: 127, suffix: noteName(note), onChanged: set);
  }

  Widget _time(String label, double value, double lo, double hi, ValueChanged<double> set) => SliderField(
    label: label,
    value: value,
    min: lo,
    max: hi <= lo ? lo + 1 : hi,
    decimals: 2,
    unit: ' s',
    onChanged: (x) => set(_snapAbs(x).clamp(lo, hi)),
  );

  /// Track A's exit is where its audition gain envelope reaches zero.
  double _trackAExit() {
    final pts = (_m(tl['gain_a'])['points'] as List? ?? const []);
    for (final p in pts.reversed) {
      final m = p as Map;
      if ((m['gain'] as num) > 0) {
        final next = pts.indexOf(p) + 1 < pts.length ? pts[pts.indexOf(p) + 1] as Map : null;
        return pre + ((next?['time'] ?? m['time']) as num).toDouble();
      }
    }
    return total;
  }

  void _setTrackAExit(double t) {
    final rel = t - pre;
    e.patchConfig({
      'timeline': {
        'gain_a': {
          'points': [
            {'time': -pre, 'gain': 1.0},
            {'time': rel - 1.0, 'gain': 1.0},
            {'time': rel, 'gain': 0.0},
          ],
        },
      },
    });
  }
}

/// Algorithm switch shown at the top of the controls.
class AlgorithmSwitch extends StatelessWidget {
  const AlgorithmSwitch({super.key, required this.e});
  final EngineController e;

  @override
  Widget build(BuildContext context) {
    final alg = (e.config['algorithm'] ?? 'single_euclidean').toString();
    return DropField<String>(
      label: 'Algorithm',
      value: alg,
      items: const [('single_euclidean', 'Single Euclidean bridge'), ('morph', 'Morph + counter (experimental)')],
      onChanged: (a) => e.patchConfig({
        'algorithm': a,
        'secondary': {'enabled': a == 'morph'},
      }),
    );
  }
}

/// A plan lookup convenience used by tests.
bool isSingle(TransitionPlan? p) => p?.single != null;
