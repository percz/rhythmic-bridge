import 'package:flutter/material.dart';

import '../engine/engine.dart';
import '../model/models.dart';

import '../theme.dart';
import '../util/format.dart';
import 'controls_fields.dart';
import 'snap_slider.dart';

const _pitchClassNames = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];

/// The simplified controls of the single Euclidean bridge (the default).
class SingleBridgeControls extends StatefulWidget {
  const SingleBridgeControls({super.key, required this.e});
  final EngineController e;

  @override
  State<SingleBridgeControls> createState() => _SingleBridgeControlsState();
}

class _SingleBridgeControlsState extends State<SingleBridgeControls> {
  bool _snap = true;

  /// Offer every pitch class, including those that clash with a track.
  bool _allNotes = false;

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
    final hiHat = ins['kind'] == 'hi_hat';
    final gating = _m(s['gating']);
    final fill = _m(e.config['secondary']);
    final fillIns = _m(fill['instrument']);
    final fillOn = fill['enabled'] == true;
    final density = (s['density'] ?? 'reference').toString();
    final noteMode = s['follow_tracks'] == true
        ? 'follow'
        : s['match_note'] != false
        ? 'common'
        : 'set';
    final bpmA = (e.config['bpm_a'] as num?)?.toDouble() ?? 120;
    final bpmB = (e.config['bpm_b'] as num?)?.toDouble() ?? 170;
    final fillStart = pre + _d(fill, 'entrance', 0);
    final fillEnd = pre + _d(fill, 'exit', 68);
    final cycle = sb?.cycleSeconds ?? 6;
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
        if (sb?.subdivisionB != null) Text('B subdivision: ${sb!.subdivisionB} per beat (closest to A)', style: small),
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
            'Relationship ${sb.relationshipPulses}/${sb.baseSteps}: one cycle every ${sb.cycleSeconds.toStringAsFixed(3)} s. '
            'The bridge plays ${sb.pulses} notes per cycle, ${sb.bridgeHz.toStringAsFixed(3)} Hz on average.',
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
                  selected: sb.relationshipPulses == k && sb.baseSteps == n,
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
        SnapSliderField(
          label: 'Steps',
          value: sb?.steps ?? 41,
          min: sb?.pulses ?? 1,
          max: 128,
          stops: sb?.stepStops ?? const [],
          offStopText: 'Set by hand: off both tracks\' grids',
          // The own-grid stop hands the count back to the grid offset.
          onChanged: (x) => _setS({'steps': (sb?.stepStops.any((st) => st.value == x && st.tags.contains('own')) ?? false) ? null : x}),
        ),
        StepperField(
          label: 'Pulses',
          value: sb?.pulses ?? 17,
          min: 1,
          max: sb?.steps ?? 128,
          // Setting the count by hand turns the automatic density off.
          onChanged: (x) => _setS({'pulses': x, 'density': 'reference'}),
          suffix: density != 'reference'
              ? 'from density'
              : s['pulses'] == null
              ? 'calculated'
              : 'set by hand',
        ),
        DropField<String>(
          label: 'Density',
          value: density,
          items: const [('reference', 'Track B\'s reference rate'), ('between', 'Between the two tracks'), ('target', 'Notes per minute')],
          onChanged: (d) => _setS({'density': d}),
        ),
        if (density == 'target')
          SliderField(
            label: 'Notes per minute',
            value: _d(s, 'density_bpm', 140).clamp(30, 600),
            min: 30,
            max: 600,
            divisions: 570,
            decimals: 0,
            onChanged: (x) => _setS({'density_bpm': x.roundToDouble()}),
          ),
        if (sb != null)
          Text(
            'Bridge: ${(sb.bridgeHz * 60).round()} notes per minute '
            '(${(sb.bridgeHz * sb.cycleSeconds).round()} per cycle). '
            'Track A: ${bpmA.toStringAsFixed(0)} BPM, ${(bpmA / 60 * sb.cycleSeconds).toStringAsFixed(1)} beats per cycle. '
            'Track B: ${bpmB.toStringAsFixed(0)} BPM, ${(bpmB / 60 * sb.cycleSeconds).toStringAsFixed(1)} beats per cycle.',
            style: small,
          ),
        SnapSliderField(
          label: 'Rotation',
          // Rotations repeat every N steps: show the one in 0..N−1.
          value: _i(s, 'rotation', 0) % (sb?.steps ?? 41),
          min: 0,
          max: (sb?.steps ?? 41) - 1,
          stops: sb?.rotationStops ?? const [],
          offStopText: 'No note on the cycle start',
          onChanged: (x) => _setS({'rotation': x}),
        ),
        if (sb != null && sb.rotationStops.isNotEmpty)
          Text('Marks: grey = a note on the cycle start, blue = best fit to Track A, purple = best fit to Track B.', style: small),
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
        const SectionTitle('Fill'),
        SwitchField(
          label: 'Second sound on the bridge\'s grid',
          value: fillOn,
          onChanged: (b) => e.patchConfig({
            'secondary': {'enabled': b},
          }),
        ),
        if (fillOn) ...[
          DropField<String>(
            label: 'Fill steps',
            value: (s['fill_mode'] ?? 'complement').toString(),
            items: const [
              ('complement', 'Steps the bridge leaves empty'),
              ('every_step', 'Every step'),
              ('every_other', 'Every other step'),
            ],
            onChanged: (m) => _setS({'fill_mode': m}),
          ),
          if (sb != null)
            Text(
              sb.fillPulses == 0
                  ? 'The fill has no steps to play.'
                  : (s['fill_mode'] ?? 'complement') == 'complement'
                  ? '${sb.fillPulses} fill notes per cycle. Bridge and fill together play every step: '
                        'one even pulse of ${(sb.stepSeconds * 1000).toStringAsFixed(1)} ms '
                        '(${(60 / sb.stepSeconds).round()} per minute).'
                  : '${sb.fillPulses} fill notes per cycle, ${(sb.fillPulses / sb.cycleSeconds * 60).round()} per minute.',
              style: small,
            ),
          DropField<String>(
            label: 'Fill sound',
            value: (fillIns['kind'] ?? 'hi_hat').toString(),
            items: const [
              ('hi_hat', 'Hi-hat'),
              ('noise_perc', 'Noise percussion'),
              ('click', 'Click'),
              ('fm_metallic', 'Metallic FM'),
              ('square', 'Square synth'),
              ('triangle', 'Triangle synth'),
              ('sine', 'Sine synth'),
            ],
            onChanged: (k) => e.patchConfig({
              'secondary': {
                'instrument': {'kind': k},
                if (k == 'hi_hat')
                  'pitch': {'type': 'percussion', 'note': 42}
                else if (_m(fill['pitch'])['type'] == 'percussion')
                  'pitch': {'type': 'fixed', 'note': 72},
              },
            }),
          ),
          SliderField(
            label: 'Fill gain',
            value: _d(fill, 'gain_db', -10),
            min: -40,
            max: 6,
            decimals: 1,
            unit: ' dB',
            onChanged: (x) => e.patchConfig({
              'secondary': {'gain_db': x},
            }),
          ),
          SliderField(
            label: 'Level under the tracks',
            value: (_d(s, 'fill_under_tracks', 0.4) * 100).clamp(0, 100),
            min: 0,
            max: 100,
            divisions: 20,
            decimals: 0,
            unit: ' %',
            onChanged: (x) => _setS({'fill_under_tracks': x / 100}),
          ),
          Text('Full level where neither track plays (the gap); this level while a track is at full volume.', style: small),
          _time(
            'Fill start',
            fillStart,
            0,
            fillEnd,
            (t) => e.patchConfig({
              'secondary': {'entrance': t - pre},
            }),
          ),
          _time(
            'Fill end',
            fillEnd,
            fillStart,
            total,
            (t) => e.patchConfig({
              'secondary': {'exit': t - pre},
            }),
          ),
        ],
        const SectionTitle('Musical'),
        SwitchField(
          label: 'Pick notes from both tracks\' pulses',
          value: s['pick_from_tracks'] == true,
          onChanged: (b) => _setS({'pick_from_tracks': b}),
        ),
        Text(
          s['pick_from_tracks'] == true && sb != null && sb.pickFromTracks
              ? 'Each bridge note moves to the nearest pulse Track A or Track B plays: '
                    '${sb.pickedA} on Track A\'s, ${sb.pickedB} on Track B\'s, ${sb.pickedBoth} where both play'
                    '${sb.pickedNone > 0 ? ', ${sb.pickedNone} left on the grid' : ''}. The fill takes the pulses left free.'
              : 'Off: the notes stay on the bridge\'s own Euclidean grid.',
          style: small,
        ),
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
              // A hi-hat is always unpitched percussion; leaving it restores a note.
              if (k == 'hi_hat')
                'pitch': {'type': 'percussion', 'note': 42}
              else if (_m(primary['pitch'])['type'] == 'percussion')
                'pitch': {'type': 'fixed', 'note': 48},
            },
          }),
        ),
        if (hiHat) ...[
          Text('Hi-hat: unpitched percussion.', style: small),
          _noteStepper(
            'MIDI note',
            primary,
            (n) => e.patchConfig({
              'primary': {
                'pitch': {'type': 'percussion', 'note': n},
              },
            }),
          ),
        ] else ...[
          DropField<String>(
            label: 'Bridge notes',
            value: noteMode,
            items: const [
              ('follow', 'Track A\'s notes, then Track B\'s'),
              ('common', 'One note common to both tracks'),
              ('set', 'The note set below'),
            ],
            onChanged: (m) => _setS({'follow_tracks': m == 'follow', 'match_note': m == 'common'}),
          ),
          if (noteMode == 'follow') ...[
            Text(
              sb != null && sb.notesA.isNotEmpty
                  ? 'Track A: ${sb.notesA.map(noteName).join(' ')}, then Track B: ${sb.notesB.map(noteName).join(' ')} '
                        'from ${formatTime(sb.noteChangeTime ?? 0)}. The references take their own track\'s strongest note.'
                  : 'No pitch analysis of the tracks yet (in the demo, choose Analyse): using the note below.',
              style: small,
            ),
            SwitchField(
              label: 'Play each track\'s own note pattern',
              value: s['follow_pattern'] != false,
              onChanged: (b) => _setS({'follow_pattern': b}),
            ),
            if (s['follow_pattern'] != false && sb != null && sb.notesA.isNotEmpty) ...[
              Text(_patternLine('Track A', sb.patternA), style: small),
              Text(_patternLine('Track B', sb.patternB), style: small),
              Text('One entry per eighth note of the track, bar by bar; · = no clear note, the strongest notes fill in.', style: small),
            ],
            StepperField(
              label: 'Notes per track',
              value: _i(s, 'follow_notes', 3),
              min: 1,
              max: 6,
              onChanged: (x) => _setS({'follow_notes': x}),
              suffix: 'strongest first',
            ),
            SliderField(
              label: 'Notes change',
              value: (_d(s, 'note_change', 1) * 100).clamp(0, 100),
              min: 0,
              max: 100,
              divisions: 20,
              decimals: 0,
              unit: ' %',
              onChanged: (x) => _setS({'note_change': x / 100}),
            ),
            Text('0 % = the earlier of Track A ending and Track B starting, 100 % = the later.', style: small),
          ] else if (noteMode == 'common')
            Text(
              sb?.matchedNote != null
                  ? 'Common tone of both tracks: ${noteName(sb!.matchedNote!)}. The octave below sets its register.'
                  : 'No pitch analysis for both tracks yet: using the note below.',
              style: small,
            ),
          ..._bridgeNote(sb, primary, noteMode, small),
        ],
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
          noteMode == 'follow' ? 'Outgoing octave (near)' : 'Outgoing note',
          _m(s['outgoing']),
          (n) => _setS({
            'outgoing': {
              'pitch': {'type': 'fixed', 'note': n},
            },
          }),
        ),
        _noteStepper(
          noteMode == 'follow' ? 'Incoming octave (near)' : 'Incoming note',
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

  /// A track's note pattern, bars separated by "|".
  String _patternLine(String track, List<int?> pattern) {
    if (pattern.isEmpty) return '$track: no note pattern found; using its strongest notes in turn.';
    final parts = <String>[];
    for (var i = 0; i < pattern.length; i++) {
      if (i > 0 && i % 8 == 0) parts.add('|');
      parts.add(pattern[i] == null ? '·' : noteName(pattern[i]!));
    }
    return '$track: ${parts.join(' ')}';
  }

  /// The bridge note: with "The note set below", chips of the pitch classes
  /// that fit both tracks (best first; clashing ones hidden unless asked for),
  /// then an octave slider. In the other modes the engine picks the pitch
  /// classes and only the octave is set: the configured note is the "near"
  /// anchor, placed on F# so every pitch class lands in the chosen octave.
  List<Widget> _bridgeNote(SingleBridge? sb, Map<String, dynamic> primary, String noteMode, TextStyle? small) {
    final note = _i(_m(primary['pitch']), 'note', 48).clamp(0, 127);
    void setNote(int n) => e.patchConfig({
      'primary': {
        'pitch': {'type': 'fixed', 'note': n.clamp(0, 127)},
      },
    });
    // The engine picks the pitch classes only when it has the tracks' pitch
    // analysis; otherwise it plays the configured note, so it is chosen here.
    final engineChooses = (noteMode == 'common' && sb?.matchedNote != null) || (noteMode == 'follow' && (sb?.notesA.isNotEmpty ?? false));
    final set = !engineChooses;
    final octave = set
        ? note ~/ 12 - 1
        : noteMode == 'common'
        ? sb!.matchedNote! ~/ 12 - 1
        : (note - 6) ~/ 12 - 1;
    final octaveSlider = SnapSliderField(
      label: 'Bridge octave',
      value: octave.clamp(0, 7),
      min: 0,
      max: 7,
      stops: const [],
      display: (o) => set ? noteName(12 * (o + 1) + note % 12) : 'C$o–B$o',
      onChanged: (o) => setNote(set ? 12 * (o + 1) + note % 12 : 12 * (o + 1) + 6),
    );
    if (!set) return [octaveSlider];

    final fits = sb?.noteFits ?? const <NoteFit>[];
    final pc = note % 12;
    final byClass = {for (final f in fits) f.pitchClass: f};
    final offered = fits.isEmpty || _allNotes
        ? [for (var p = 0; p < 12; p++) p]
        : [for (final f in fits.where((f) => f.worst >= 0).take(5)) f.pitchClass];
    // The current note is always shown, even when it clashes.
    if (!offered.contains(pc)) offered.add(pc);
    String tip(int p) {
      final f = byClass[p];
      if (f == null) return 'No pitch analysis of both tracks yet';
      return 'Fit with Track A ${f.fitA.toStringAsFixed(2)}, Track B ${f.fitB.toStringAsFixed(2)}'
          '${f.worst < 0 ? ': clashes with ${f.fitA < 0 && f.fitB < 0
                    ? 'both tracks'
                    : f.fitA < 0
                    ? 'Track A'
                    : 'Track B'}' : ''}';
    }

    final best = fits.isEmpty ? null : fits.first.pitchClass;
    final clash = byClass[pc] != null && byClass[pc]!.worst < 0;
    return [
      Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(width: 86, child: Text('Bridge note', style: small)),
          Expanded(
            child: Wrap(
              spacing: 4,
              runSpacing: 4,
              children: [
                for (final p in offered)
                  Tooltip(
                    message: tip(p),
                    child: ChoiceChip(
                      visualDensity: VisualDensity.compact,
                      label: Text(
                        '${_pitchClassNames[p]}${p == best ? ' ★' : ''}',
                        style: TextStyle(fontSize: 10, color: (byClass[p]?.worst ?? 0) < 0 ? RbColors.danger : null),
                      ),
                      selected: p == pc,
                      onSelected: (_) => setNote(12 * (octave + 1) + p),
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
      Padding(
        padding: const EdgeInsets.only(left: 86, top: 2),
        child: Row(
          children: [
            Expanded(
              child: Text(
                fits.isEmpty
                    ? 'No pitch analysis of both tracks yet: every note is offered.'
                    : clash
                    ? '${_pitchClassNames[pc]} clashes with ${tip(pc).split(': clashes with ').last}.'
                    : _allNotes
                    ? 'Red notes clash with at least one track. ★ = best fit to both.'
                    : 'Only notes that fit both tracks. ★ = best fit to both.',
                style: small?.copyWith(color: clash ? RbColors.danger : null),
              ),
            ),
            if (fits.isNotEmpty)
              InkWell(
                onTap: () => setState(() => _allNotes = !_allNotes),
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 4),
                  child: Text(_allNotes ? 'fitting only' : 'all notes', style: small?.copyWith(color: RbColors.primary)),
                ),
              ),
          ],
        ),
      ),
      octaveSlider,
    ];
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
      // The morph mode needs its counter voice; the single bridge keeps
      // whatever the fill switch says.
      onChanged: (a) => e.patchConfig({
        'algorithm': a,
        if (a == 'morph') 'secondary': {'enabled': true},
      }),
    );
  }
}

/// A plan lookup convenience used by tests.
bool isSingle(TransitionPlan? p) => p?.single != null;
