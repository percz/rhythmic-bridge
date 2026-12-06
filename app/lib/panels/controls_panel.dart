import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../engine/engine.dart';
import '../model/models.dart';
import '../util/format.dart';
import '../util/timeline_limits.dart';
import '../widgets/controls_bars.dart';
import '../widgets/controls_ducking.dart';
import '../widgets/controls_fields.dart';
import '../widgets/controls_follow.dart';
import '../widgets/controls_single.dart';
import '../widgets/panel_frame.dart';

const _rhythmTypes = [
  ('auto_euclidean', 'Automatic Euclidean'),
  ('fixed_euclidean', 'Fixed Euclidean'),
  ('euclidean_morph', 'Euclidean morph'),
  ('extracted', 'Extracted onset pattern'),
  ('straight', 'Straight pulse'),
  ('subdivision', 'Subdivision (e.g. triplets)'),
  ('polymetric', 'Polymetric'),
  ('custom', 'Custom step pattern'),
];

const _instrumentKinds = [
  ('triangle', 'Triangle synth'),
  ('sine', 'Sine synth'),
  ('noise_perc', 'Filtered noise percussion'),
  ('fm_metallic', 'Metallic FM percussion'),
  ('hi_hat', 'Hi-hat'),
  ('click', 'Click'),
];

/// Per-kind starting values (mirrors InstrumentSpec in engine/core/src/config.rs).
const _kindDefaults = <String, Map<String, dynamic>>{
  'triangle': {
    'attack_ms': 2.0,
    'decay_ms': 80.0,
    'sustain': 0.0,
    'release_ms': 30.0,
    'filter_hz': 8000.0,
    'resonance': 0.2,
    'reverb': 0.12,
  },
  'sine': {'attack_ms': 2.0, 'decay_ms': 80.0, 'sustain': 0.0, 'release_ms': 30.0, 'filter_hz': 8000.0, 'resonance': 0.2, 'reverb': 0.12},
  'hi_hat': {'attack_ms': 0.5, 'decay_ms': 60.0, 'sustain': 0.0, 'release_ms': 20.0, 'filter_hz': 7000.0, 'resonance': 0.3, 'reverb': 0.05},
  'noise_perc': {
    'attack_ms': 0.5,
    'decay_ms': 90.0,
    'sustain': 0.0,
    'release_ms': 20.0,
    'filter_hz': 2500.0,
    'resonance': 0.6,
    'reverb': 0.05,
  },
  'fm_metallic': {
    'attack_ms': 0.5,
    'decay_ms': 120.0,
    'sustain': 0.0,
    'release_ms': 20.0,
    'fm_ratio': 3.37,
    'fm_index': 4.0,
    'reverb': 0.1,
  },
  'click': {'attack_ms': 0.2, 'decay_ms': 12.0, 'release_ms': 5.0, 'filter_hz': 4000.0, 'reverb': 0.0},
};

const _scales = ['major', 'minor', 'dorian', 'mixolydian', 'pentatonic_major', 'pentatonic_minor', 'whole_tone', 'chromatic'];
const _ratios = [(1, 3), (1, 2), (2, 3), (3, 4), (1, 1)];

/// Right-hand musical controls. Everything edits the engine's
/// TransitionConfig (deep-merged patches), so candidate selection and the
/// other panels stay in sync.
class ControlsPanel extends StatefulWidget {
  const ControlsPanel({super.key});

  @override
  State<ControlsPanel> createState() => _ControlsPanelState();
}

class _ControlsPanelState extends State<ControlsPanel> {
  String _voice = 'primary';

  Map<String, dynamic> _m(dynamic v) => (v as Map?)?.cast<String, dynamic>() ?? <String, dynamic>{};
  double _d(Map m, String k, double def) => (m[k] as num?)?.toDouble() ?? def;
  int _i(Map m, String k, int def) => (m[k] as num?)?.toInt() ?? def;

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    if (e.config.isEmpty) return const PanelFrame(title: 'Musical controls', child: SizedBox());
    if ((e.config['algorithm'] ?? 'single_euclidean') == 'single_euclidean') {
      return PanelFrame(
        title: 'Musical controls',
        child: ListView(
          children: [
            AlgorithmSwitch(e: e),
            SingleBridgeControls(e: e),
            DuckingControls(e: e),
          ],
        ),
      );
    }
    final locks = _m(e.config['locks']);
    final v = _m(e.config[_voice]);
    void setV(Map<String, dynamic> patch) => e.patchConfig({_voice: patch});
    Widget lock(String k) => LockIcon(locked: locks[k] == true, onChanged: (b) => e.setConfigValue(['locks', k], b));
    final primaryRhythm = _m(_m(e.config['primary'])['rhythm'])['type'] ?? 'auto_euclidean';

    return PanelFrame(
      title: 'Musical controls',
      child: ListView(
        children: [
          AlgorithmSwitch(e: e),
          Row(
            children: [
              Expanded(
                child: SegmentedButton<bool>(
                  style: const ButtonStyle(
                    visualDensity: VisualDensity.compact,
                    textStyle: WidgetStatePropertyAll(TextStyle(fontSize: 11)),
                  ),
                  segments: const [
                    ButtonSegment(value: true, label: Text('Automatic')),
                    ButtonSegment(value: false, label: Text('Manual')),
                  ],
                  selected: {primaryRhythm == 'auto_euclidean'},
                  onSelectionChanged: (s) => s.first
                      ? e.patchConfig({
                          'primary': {
                            'rhythm': {'type': 'auto_euclidean'},
                          },
                        })
                      : e.patchConfig({
                          'primary': {
                            'rhythm': {
                              'type': 'fixed_euclidean',
                              'pulses': e.plan?.primary.cycles.firstOrNull?.pulses ?? 5,
                              'steps': e.plan?.primary.cycles.firstOrNull?.steps ?? 16,
                              'rotation': 0,
                            },
                          },
                        }),
                ),
              ),
            ],
          ),
          TextButton.icon(
            onPressed: e.analysisA != null && e.analysisB != null && e.busy == null
                ? () async {
                    await e.generateCandidates();
                    if (e.candidates.isNotEmpty) await e.selectCandidate(e.candidates.first.id);
                  }
                : null,
            icon: const Icon(Icons.casino, size: 14),
            label: const Text('Regenerate (respects locks)', style: TextStyle(fontSize: 11)),
          ),
          const SizedBox(height: 4),
          SegmentedButton<String>(
            style: const ButtonStyle(visualDensity: VisualDensity.compact, textStyle: WidgetStatePropertyAll(TextStyle(fontSize: 11))),
            segments: const [
              ButtonSegment(value: 'primary', label: Text('Primary')),
              ButtonSegment(value: 'secondary', label: Text('Secondary')),
            ],
            selected: {_voice},
            onSelectionChanged: (s) => setState(() => _voice = s.first),
          ),
          Row(
            children: [
              for (final (k, l) in [('enabled', 'On'), ('mute', 'Mute'), ('solo', 'Solo')])
                Expanded(
                  child: Row(
                    children: [
                      Checkbox(visualDensity: VisualDensity.compact, value: v[k] == true, onChanged: (b) => setV({k: b ?? false})),
                      Text(l, style: const TextStyle(fontSize: 11)),
                    ],
                  ),
                ),
              lock(_voice),
            ],
          ),
          ..._rhythm(e, v, setV, lock),
          if (_voice == 'secondary') ..._counter(e),
          ..._instrument(v, setV, lock),
          ..._pitch(e, v, setV),
          ..._morph(e, lock),
          DuckingControls(e: e),
          const SectionTitle('Locks'),
          Wrap(
            spacing: 4,
            runSpacing: 4,
            children: [
              for (final k in [
                'pulses',
                'steps',
                'rotation',
                'counter_ratio',
                'primary',
                'secondary',
                'instruments',
                'duration',
                'curve',
                'components',
              ])
                FilterChip(
                  visualDensity: VisualDensity.compact,
                  label: Text(k.replaceAll('_', ' '), style: const TextStyle(fontSize: 10)),
                  selected: locks[k] == true,
                  onSelected: (b) => e.setConfigValue(['locks', k], b),
                ),
            ],
          ),
        ],
      ),
    );
  }

  List<Widget> _rhythm(EngineController e, Map<String, dynamic> v, void Function(Map<String, dynamic>) setV, Widget Function(String) lock) {
    final r = _m(v['rhythm']);
    final type = (r['type'] ?? 'auto_euclidean').toString();
    final cycle = e.plan?.voice(_voice == 'primary' ? VoiceId.primary : VoiceId.secondary).cycles.firstOrNull;
    final k = cycle?.pulses ?? 5, n = cycle?.steps ?? 16;
    Map<String, dynamic> fresh(String t) => switch (t) {
      'fixed_euclidean' => {'type': t, 'pulses': k, 'steps': n, 'rotation': 0},
      'euclidean_morph' => {
        'type': t,
        'start': {'pulses': 12, 'steps': 16, 'rotation': 0},
        'end': {'pulses': 8, 'steps': 16, 'rotation': 0},
      },
      'extracted' => {'type': t, 'track': 'a', 'steps': 16},
      'subdivision' => {'type': t, 'per_beat': 3},
      'polymetric' => {'type': t, 'pulses': 5, 'steps': 8, 'beats': 3.0},
      _ => {'type': t},
    };
    void setR(Map<String, dynamic> patch) => setV({
      'rhythm': {...r, ...patch},
    });
    return [
      const SectionTitle('Rhythm'),
      DropField<String>(label: 'Type', value: type, items: _rhythmTypes, onChanged: (t) => setV({'rhythm': fresh(t)})),
      if (type == 'auto_euclidean') ...[
        StepperField(
          label: 'Pulses override',
          value: _i(v, 'pulses_override', k),
          min: 0,
          max: 64,
          onChanged: (x) => setV({'pulses_override': x}),
          suffix: v['pulses_override'] == null ? 'auto' : 'override',
          lock: lock('pulses'),
        ),
        StepperField(
          label: 'Steps override',
          value: _i(v, 'steps_override', n),
          min: 1,
          max: 64,
          onChanged: (x) => setV({'steps_override': x}),
          suffix: v['steps_override'] == null ? 'auto' : 'override',
          lock: lock('steps'),
        ),
        if (v['pulses_override'] != null || v['steps_override'] != null)
          TextButton(
            onPressed: () => setV({'pulses_override': null, 'steps_override': null}),
            child: const Text('Clear overrides', style: TextStyle(fontSize: 11)),
          ),
      ],
      if (type == 'fixed_euclidean' || type == 'polymetric') ...[
        StepperField(
          label: 'Pulses',
          value: _i(r, 'pulses', 5),
          min: 0,
          max: _i(r, 'steps', 16),
          onChanged: (x) => setR({'pulses': x}),
          lock: lock('pulses'),
        ),
        StepperField(
          label: 'Steps',
          value: _i(r, 'steps', 16),
          min: 1,
          max: 64,
          onChanged: (x) => setR({'steps': x, 'pulses': _i(r, 'pulses', 5).clamp(0, x)}),
          lock: lock('steps'),
        ),
      ],
      if (type == 'fixed_euclidean')
        StepperField(label: 'Pattern rotation', value: _i(r, 'rotation', 0), min: -32, max: 32, onChanged: (x) => setR({'rotation': x})),
      if (type == 'polymetric')
        SliderField(
          label: 'Beats',
          value: _d(r, 'beats', 3),
          min: 1,
          max: 16,
          divisions: 30,
          decimals: 1,
          onChanged: (x) => setR({'beats': x}),
        ),
      if (type == 'subdivision')
        StepperField(label: 'Per beat', value: _i(r, 'per_beat', 3), min: 1, max: 12, onChanged: (x) => setR({'per_beat': x})),
      if (type == 'extracted') ...[
        DropField<String>(
          label: 'From track',
          value: (r['track'] ?? 'a').toString(),
          items: const [('a', 'Track A'), ('b', 'Track B')],
          onChanged: (x) => setR({'track': x}),
        ),
        StepperField(label: 'Steps', value: _i(r, 'steps', 16), min: 4, max: 64, onChanged: (x) => setR({'steps': x})),
      ],
      if (type == 'euclidean_morph')
        for (final end in ['start', 'end']) ...[
          Text(end == 'start' ? 'Start pattern' : 'End pattern', style: Theme.of(context).textTheme.bodySmall),
          for (final f in ['pulses', 'steps', 'rotation'])
            StepperField(
              label: '  $f',
              value: _i(_m(r[end]), f, f == 'steps' ? 16 : 0),
              min: f == 'rotation' ? -32 : (f == 'steps' ? 1 : 0),
              max: 64,
              onChanged: (x) => setR({
                end: {..._m(r[end]), f: x},
              }),
            ),
        ],
      if (type == 'custom') Text('Edit steps by tapping them on the circle.', style: Theme.of(context).textTheme.bodySmall),
      StepperField(
        label: 'Voice rotation',
        value: _i(v, 'rotation', 0),
        min: -32,
        max: 32,
        onChanged: (x) => setV({'rotation': x}),
        lock: lock('rotation'),
      ),
      SliderField(
        label: 'Phase offset',
        value: _d(v, 'phase_offset', 0),
        min: 0,
        max: 1,
        onChanged: (x) => setV({'phase_offset': x}),
        unit: ' cyc',
      ),
      SwitchField(label: 'Align start to Track A', value: v['auto_phase'] != false, onChanged: (b) => setV({'auto_phase': b})),
      DropField<String>(
        label: 'Accents',
        value: (v['accent_mode'] ?? 'cycle_start').toString(),
        items: const [('none', 'None'), ('cycle_start', 'Cycle start'), ('beats', 'On beats'), ('alternate', 'Alternate')],
        onChanged: (x) => setV({'accent_mode': x}),
      ),
      SliderField(
        label: 'Accent strength',
        value: _d(v, 'accent_strength', 0.6),
        min: 0,
        max: 1,
        onChanged: (x) => setV({'accent_strength': x}),
      ),
      SliderField(label: 'Swing', value: _d(v, 'swing', 0), min: 0, max: 1, onChanged: (x) => setV({'swing': x})),
      SliderField(
        label: 'Timing variation',
        value: _d(v, 'timing_variation_ms', 0),
        min: 0,
        max: 20,
        decimals: 1,
        unit: ' ms',
        onChanged: (x) => setV({'timing_variation_ms': x}),
      ),
      SliderField(
        label: 'Note length',
        value: (_m(v['note_length'])['value'] as num?)?.toDouble() ?? 0.5,
        min: 0.05,
        max: 1,
        unit: ' step',
        onChanged: (x) => setV({
          'note_length': {'type': 'fraction', 'value': x},
        }),
      ),
      ..._entryExit(e, v, setV),
    ];
  }

  List<Widget> _entryExit(EngineController e, Map<String, dynamic> v, void Function(Map<String, dynamic>) setV) {
    final dur = _d(_m(e.config['timeline']), 'duration', 16);
    final maxExit = handleLimits('$_voice.exit', e.config).$2;
    return [
      SliderField(
        label: 'Entrance',
        value: _d(v, 'entrance', 0),
        min: handleLimits('$_voice.entrance', e.config).$1,
        max: dur,
        decimals: 2,
        unit: ' s',
        onChanged: (x) => setV({'entrance': clampHandle('$_voice.entrance', x, e.config)}),
      ),
      SliderField(
        label: 'Exit',
        value: _d(v, 'exit', dur),
        min: 0,
        max: maxExit,
        decimals: 2,
        unit: ' s',
        onChanged: (x) => setV({'exit': clampHandle('$_voice.exit', x, e.config)}),
      ),
      SliderField(
        label: 'Fade in',
        value: _d(v, 'fade_in', 0.5),
        min: 0,
        max: 8,
        decimals: 1,
        unit: ' s',
        onChanged: (x) => setV({'fade_in': x}),
      ),
      SliderField(
        label: 'Fade out',
        value: _d(v, 'fade_out', 3),
        min: 0,
        max: 8,
        decimals: 1,
        unit: ' s',
        onChanged: (x) => setV({'fade_out': x}),
      ),
    ];
  }

  List<Widget> _counter(EngineController e) {
    final c = _m(e.config['counter']);
    final type = (c['type'] ?? 'locked').toString();
    final ratio = _m(c['ratio']);
    final num = _i(ratio, 'num', 2), den = _i(ratio, 'den', 3);
    final actual = e.plan?.secondaryActualRatio;
    final fr = c['frequency_ratio'] == null ? null : _m(c['frequency_ratio']);
    return [
      const SectionTitle('Counter rhythm'),
      DropField<String>(
        label: 'Mode',
        value: type,
        items: const [('locked', 'Locked to the primary grid'), ('independent', 'Independent clock')],
        onChanged: (t) => e.patchConfig({
          'counter': t == 'locked'
              ? {
                  'type': 'locked',
                  'ratio': {'num': 2, 'den': 3},
                  'rotation': 2,
                }
              : {'type': 'independent', 'frequency_ratio': null},
        }),
      ),
      if (type == 'locked') ...[
        Wrap(
          spacing: 4,
          children: [
            for (final (a, b) in _ratios)
              ChoiceChip(
                visualDensity: VisualDensity.compact,
                label: Text('$a:$b', style: const TextStyle(fontSize: 10)),
                selected: a == num && b == den,
                onSelected: (_) => e.setConfigValue(['counter', 'ratio'], {'num': a, 'den': b}),
              ),
          ],
        ),
        StepperField(
          label: 'Ratio num',
          value: num,
          min: 0,
          max: 16,
          onChanged: (x) => e.setConfigValue(['counter', 'ratio'], {'num': x, 'den': den}),
        ),
        StepperField(
          label: 'Ratio den',
          value: den,
          min: 1,
          max: 16,
          onChanged: (x) => e.setConfigValue(['counter', 'ratio'], {'num': num, 'den': x}),
        ),
        StepperField(
          label: 'Rotation',
          value: _i(c, 'rotation', 2),
          min: -32,
          max: 32,
          onChanged: (x) => e.setConfigValue(['counter', 'rotation'], x),
        ),
        Text(
          actual == null ? 'actual ratio —' : 'actual ratio at the start: ${actual.toStringAsFixed(3)} (integer pulse counts)',
          style: Theme.of(context).textTheme.bodySmall,
        ),
      ] else ...[
        SwitchField(
          label: 'Exact fraction of the primary frequency',
          value: fr != null,
          onChanged: (b) => e.setConfigValue(['counter', 'frequency_ratio'], b ? {'num': 2, 'den': 3} : null),
        ),
        if (fr != null) ...[
          StepperField(
            label: 'Ratio num',
            value: _i(fr, 'num', 2),
            min: 1,
            max: 16,
            onChanged: (x) => e.setConfigValue(['counter', 'frequency_ratio'], {'num': x, 'den': _i(fr, 'den', 3)}),
          ),
          StepperField(
            label: 'Ratio den',
            value: _i(fr, 'den', 3),
            min: 1,
            max: 16,
            onChanged: (x) => e.setConfigValue(['counter', 'frequency_ratio'], {'num': _i(fr, 'num', 2), 'den': x}),
          ),
        ] else
          Text('Uses its own components (the "2" toggles in the track panels).', style: Theme.of(context).textTheme.bodySmall),
      ],
    ];
  }

  List<Widget> _instrument(Map<String, dynamic> v, void Function(Map<String, dynamic>) setV, Widget Function(String) lock) {
    final ins = _m(v['instrument']);
    final kind = (ins['kind'] ?? 'triangle').toString();
    void setI(Map<String, dynamic> p) => setV({'instrument': p});
    return [
      const SectionTitle('Instrument'),
      Row(
        children: [
          Expanded(
            child: DropField<String>(
              label: 'Sound',
              value: kind,
              items: _instrumentKinds,
              onChanged: (k) => setV({
                'instrument': {'kind': k, ...?_kindDefaults[k]},
                // A hi-hat is always unpitched percussion; leaving it restores a note.
                if (k == 'hi_hat')
                  'pitch': {'type': 'percussion', 'note': 42}
                else if (kind == 'hi_hat')
                  'pitch': {'type': 'fixed', 'note': 69},
              }),
            ),
          ),
          lock('instruments'),
        ],
      ),
      SliderField(
        label: 'Attack',
        value: _d(ins, 'attack_ms', 2),
        min: 0,
        max: 50,
        decimals: 1,
        unit: ' ms',
        onChanged: (x) => setI({'attack_ms': x}),
      ),
      SliderField(
        label: 'Decay',
        value: _d(ins, 'decay_ms', 80),
        min: 5,
        max: 1000,
        decimals: 0,
        unit: ' ms',
        onChanged: (x) => setI({'decay_ms': x}),
      ),
      SliderField(label: 'Sustain', value: _d(ins, 'sustain', 0), min: 0, max: 1, onChanged: (x) => setI({'sustain': x})),
      SliderField(
        label: 'Release',
        value: _d(ins, 'release_ms', 30),
        min: 1,
        max: 1000,
        decimals: 0,
        unit: ' ms',
        onChanged: (x) => setI({'release_ms': x}),
      ),
      if (kind != 'fm_metallic')
        SliderField(
          label: 'Filter',
          value: _d(ins, 'filter_hz', 8000),
          min: 200,
          max: 16000,
          decimals: 0,
          unit: ' Hz',
          onChanged: (x) => setI({'filter_hz': x}),
        ),
      if (kind != 'fm_metallic')
        SliderField(label: 'Resonance', value: _d(ins, 'resonance', 0.2), min: 0, max: 1, onChanged: (x) => setI({'resonance': x})),
      if (kind == 'fm_metallic') ...[
        SliderField(label: 'FM ratio', value: _d(ins, 'fm_ratio', 3.37), min: 0.5, max: 8, onChanged: (x) => setI({'fm_ratio': x})),
        SliderField(
          label: 'FM index',
          value: _d(ins, 'fm_index', 4),
          min: 0,
          max: 20,
          decimals: 1,
          onChanged: (x) => setI({'fm_index': x}),
        ),
      ],
      SliderField(label: 'Reverb', value: _d(ins, 'reverb', 0.1), min: 0, max: 1, onChanged: (x) => setI({'reverb': x})),
      if (kind == 'triangle' || kind == 'sine' || kind == 'fm_metallic')
        SliderField(
          label: 'Pitch env',
          value: _d(ins, 'pitch_env', 0),
          min: 0,
          max: 24,
          decimals: 1,
          unit: ' st',
          onChanged: (x) => setI({'pitch_env': x}),
        ),
      SliderField(
        label: 'Gain',
        value: _d(v, 'gain_db', -6),
        min: -40,
        max: 6,
        decimals: 1,
        unit: ' dB',
        onChanged: (x) => setV({'gain_db': x}),
      ),
      SliderField(label: 'Pan', value: _d(v, 'pan', 0), min: -1, max: 1, onChanged: (x) => setV({'pan': x})),
      SliderField(
        label: 'Velocity',
        value: _d(v, 'velocity', 100),
        min: 1,
        max: 127,
        divisions: 126,
        decimals: 0,
        onChanged: (x) => setV({'velocity': x.round(), 'velocity_min': _i(v, 'velocity_min', 70).clamp(1, x.round())}),
      ),
      SliderField(
        label: 'Velocity min',
        value: _d(v, 'velocity_min', 70),
        min: 1,
        max: 127,
        divisions: 126,
        decimals: 0,
        onChanged: (x) => setV({'velocity_min': x.round().clamp(1, _i(v, 'velocity', 100))}),
      ),
    ];
  }

  List<Widget> _pitch(EngineController e, Map<String, dynamic> v, void Function(Map<String, dynamic>) setV) {
    final p = _m(v['pitch']);
    final hiHat = _m(v['instrument'])['kind'] == 'hi_hat';
    // A hi-hat is always unpitched percussion (the engine enforces it too).
    final type = hiHat ? 'percussion' : (p['type'] ?? 'fixed').toString();
    final note = _i(p, type == 'arpeggio' ? 'root' : 'note', hiHat ? 42 : 69);
    final key = e.analysisA?.key ?? e.analysisB?.key;
    void setP(Map<String, dynamic> x) => setV({
      'pitch': {...p, if (hiHat) 'type': 'percussion', ...x},
    });
    return [
      const SectionTitle('Pitch'),
      if (hiHat)
        Text('Hi-hat: unpitched percussion.', style: Theme.of(context).textTheme.bodySmall)
      else
        DropField<String>(
          label: 'Mode',
          value: type,
          items: const [('fixed', 'Fixed note'), ('arpeggio', 'Arpeggio'), ('percussion', 'Unpitched percussion')],
          onChanged: (t) => setV({
            'pitch': switch (t) {
              'arpeggio' => {'type': t, 'root': note, 'scale': 'minor', 'octaves': 1, 'pattern': 'up'},
              _ => {'type': t, 'note': note},
            },
          }),
        ),
      StepperField(
        label: type == 'arpeggio' ? 'Root' : (type == 'percussion' ? 'MIDI note' : 'Note'),
        value: note,
        min: 0,
        max: 127,
        suffix: noteName(note),
        onChanged: (x) => setP({type == 'arpeggio' ? 'root' : 'note': x}),
      ),
      // Shared by every voice with a fixed note.
      if (type == 'fixed') FollowNotesControls(e: e),
      if (type == 'arpeggio') ...[
        DropField<String>(
          label: 'Scale',
          value: (p['scale'] ?? 'minor').toString(),
          items: [for (final s in _scales) (s, s.replaceAll('_', ' '))],
          onChanged: (s) => setP({'scale': s}),
        ),
        StepperField(label: 'Octaves', value: _i(p, 'octaves', 1), min: 1, max: 4, onChanged: (x) => setP({'octaves': x})),
        DropField<String>(
          label: 'Pattern',
          value: (p['pattern'] ?? 'up').toString(),
          items: const [('up', 'Up'), ('down', 'Down'), ('up_down', 'Up-down'), ('random', 'Random')],
          onChanged: (x) => setP({'pattern': x}),
        ),
      ],
      if (key != null && type != 'percussion')
        Row(
          children: [
            Expanded(child: Text('Suggested from the tracks: $key', style: Theme.of(context).textTheme.bodySmall)),
            TextButton(
              onPressed: () {
                const names = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
                final pc = names.indexOf(key.split(' ').first);
                if (pc < 0) return;
                final tonic = 60 + pc;
                type == 'arpeggio' ? setP({'root': tonic, 'scale': key.endsWith('minor') ? 'minor' : 'major'}) : setP({'note': tonic});
              },
              child: const Text('Use', style: TextStyle(fontSize: 11)),
            ),
          ],
        ),
    ];
  }

  List<Widget> _morph(EngineController e, Widget Function(String) lock) {
    final m = _m(e.config['morph']);
    final tl = _m(e.config['timeline']);
    final curve = _m(m['curve']);
    final ctype = (curve['type'] ?? 'linear').toString();
    final dur = _d(tl, 'duration', 16);
    final ms = _d(tl, 'morph_start', 5), me = _d(tl, 'morph_end', 12);
    void setT(Map<String, dynamic> x) => e.patchConfig({'timeline': x});
    return [
      const SectionTitle('Morph and transition'),
      BarAlignControls(e: e),
      Row(
        children: [
          Expanded(
            child: DropField<String>(
              label: 'Curve',
              value: ctype,
              items: const [
                ('linear', 'Linear'),
                ('smoothstep', 'Smoothstep'),
                ('exponential', 'Exponential'),
                ('stepped', 'Stepped'),
                ('keyframes', 'Keyframes'),
              ],
              onChanged: (t) => e.patchConfig({
                'morph': {
                  'curve': switch (t) {
                    'exponential' => {'type': t, 'exponent': 2.0},
                    'stepped' => {'type': t, 'stages': 5},
                    'keyframes' => {
                      'type': t,
                      'points': [
                        {'t': 0.5, 'value': 0.25},
                      ],
                    },
                    _ => {'type': t},
                  },
                },
              }),
            ),
          ),
          lock('curve'),
        ],
      ),
      if (ctype == 'exponential')
        SliderField(
          label: 'Exponent',
          value: _d(curve, 'exponent', 2),
          min: 0.2,
          max: 5,
          onChanged: (x) => e.patchConfig({
            'morph': {
              'curve': {'type': 'exponential', 'exponent': x},
            },
          }),
        ),
      if (ctype == 'stepped')
        StepperField(
          label: 'Stages',
          value: _i(curve, 'stages', 5),
          min: 2,
          max: 16,
          onChanged: (x) => e.patchConfig({
            'morph': {
              'curve': {'type': 'stepped', 'stages': x},
            },
          }),
        ),
      if (ctype == 'keyframes')
        Text('Keyframes: one point at 50 % → 25 % (edit in a config file for more).', style: Theme.of(context).textTheme.bodySmall),
      SwitchField(
        label: 'Land the end on Track B\'s pulses',
        value: m['end_phase_correction'] != false,
        onChanged: (b) => e.setConfigValue(['morph', 'end_phase_correction'], b),
      ),
      SwitchField(
        label: 'Change the pattern one note at a time',
        value: m['smooth_pattern'] == true,
        onChanged: (b) => e.setConfigValue(['morph', 'smooth_pattern'], b),
      ),
      Text(
        m['smooth_pattern'] == true
            ? 'Notes both end patterns play stay put; the others leave or arrive one per change, softened as they go. '
                  'The cycles in between are not Euclidean.'
            : 'Off: every cycle is a fresh Euclidean pattern, so several notes move each time the count changes.',
        style: Theme.of(context).textTheme.bodySmall,
      ),
      StepperField(
        label: 'Min steps (N)',
        value: _i(m, 'min_steps', 16),
        min: 1,
        max: 64,
        onChanged: (x) => e.setConfigValue(['morph', 'min_steps'], x),
      ),
      SliderField(
        label: 'Bar beats',
        value: _d(m, 'bar_beats', 4),
        min: 1,
        max: 8,
        divisions: 14,
        decimals: 1,
        onChanged: (x) => e.setConfigValue(['morph', 'bar_beats'], x),
      ),
      SliderField(
        label: 'Duration',
        value: dur,
        min: 4,
        max: 64,
        decimals: 1,
        unit: ' s',
        lock: lock('duration'),
        onChanged: (x) {
          final f = x / dur;
          setT({'duration': x, 'morph_start': ms * f, 'morph_end': me * f, 'b_launch': _d(tl, 'b_launch', 12) * f});
          e.patchConfig({
            'primary': {'entrance': _d(_m(e.config['primary']), 'entrance', 0) * f, 'exit': _d(_m(e.config['primary']), 'exit', dur) * f},
            'secondary': {
              'entrance': _d(_m(e.config['secondary']), 'entrance', 3) * f,
              'exit': _d(_m(e.config['secondary']), 'exit', dur) * f,
            },
          });
        },
      ),
      SizedBox(
        height: 26,
        child: Row(
          children: [
            SizedBox(width: 86, child: Text('Morph window', style: Theme.of(context).textTheme.bodySmall)),
            Expanded(
              child: RangeSlider(
                values: RangeValues(ms.clamp(0, dur), me.clamp(0, dur)),
                max: dur,
                onChanged: (r) => setT({'morph_start': r.start, 'morph_end': r.end}),
              ),
            ),
            SizedBox(
              width: 58,
              child: Text(
                '${ms.toStringAsFixed(1)}–${me.toStringAsFixed(1)}',
                textAlign: TextAlign.right,
                style: const TextStyle(fontSize: 11),
              ),
            ),
          ],
        ),
      ),
      SliderField(
        label: 'Track B launch',
        value: _d(tl, 'b_launch', 12),
        min: 0,
        max: dur,
        unit: ' s',
        onChanged: (x) => setT({'b_launch': x}),
      ),
      SliderField(
        label: 'B start time',
        value: _d(tl, 'b_start_time', 0),
        min: 0,
        max: 120,
        decimals: 1,
        unit: ' s',
        onChanged: (x) => setT({'b_start_time': x}),
      ),
      SliderField(
        label: 'Pre-roll',
        value: _d(tl, 'pre_roll', 8),
        min: 0,
        max: 30,
        decimals: 1,
        unit: ' s',
        onChanged: (x) => setT({'pre_roll': x}),
      ),
      SliderField(
        label: 'Post-roll',
        value: _d(tl, 'post_roll', 8),
        min: 0,
        max: 30,
        decimals: 1,
        unit: ' s',
        onChanged: (x) => setT({'post_roll': x}),
      ),
      StepperField(label: 'Stages', value: _i(tl, 'stages', 5), min: 2, max: 12, onChanged: (x) => setT({'stages': x})),
      Row(
        children: [
          Expanded(
            child: Text(
              tl['a_transition_time'] == null
                  ? 'A transition point: auto (end of Track A)'
                  : 'A transition point: ${_d(tl, 'a_transition_time', 0).toStringAsFixed(2)} s',
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ),
          if (tl['a_transition_time'] != null)
            TextButton(
              onPressed: () => setT({'a_transition_time': null}),
              child: const Text('Auto', style: TextStyle(fontSize: 11)),
            ),
        ],
      ),
    ];
  }
}
