import 'package:flutter/material.dart';

import '../engine/engine.dart';
import 'controls_fields.dart';

/// Bar alignment (`config.bars`): the bridge's 12 o'clock on each track's bar
/// start. Off by default, so the two can be compared by ear. Beat 1 is the
/// analysed beat phase, so each track has a shift for when that is the wrong
/// beat of the bar.
class BarAlignControls extends StatelessWidget {
  const BarAlignControls({super.key, required this.e});
  final EngineController e;

  static String _ms(double seconds) {
    final ms = (seconds * 1000).round();
    return ms == 0 ? 'not moved' : '${ms.abs()} ms ${ms > 0 ? 'later' : 'earlier'}';
  }

  @override
  Widget build(BuildContext context) {
    final bars = (e.config['bars'] as Map?)?.cast<String, dynamic>() ?? <String, dynamic>{};
    final on = bars['align'] == true;
    final small = Theme.of(context).textTheme.bodySmall;
    final al = e.plan?.barAlignment;
    void set(Map<String, dynamic> p) => e.patchConfig({'bars': p});
    int shift(String k) => (bars[k] as num?)?.toInt() ?? 0;
    String beats(int n) => n == 0 ? 'as analysed' : '${n.abs()} beat${n.abs() == 1 ? '' : 's'} ${n > 0 ? 'later' : 'earlier'}';

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SwitchField(label: 'Line 12 o\'clock up with the tracks\' bars', value: on, onChanged: (b) => set({'align': b})),
        Text(
          !on
              ? 'Off: the bridge starts on any beat of Track A, and Track B launches where the timeline says.'
              : al == null
              ? 'On, but Track B could not be moved onto a cycle start inside the transition.'
              : 'The bridge\'s cycle starts on Track A\'s bar start'
                    '${al.cycles.abs() > 0.0005 ? ' (cycles ${_ms(al.cycles)})' : ''}. '
                    'Track B\'s launch: ${_ms(al.launch)}; its audio starts on its own bar start (${_ms(al.start)}).',
          style: small,
        ),
        if (on) ...[
          StepperField(
            label: 'A beat 1',
            value: shift('beat_shift_a'),
            min: -3,
            max: 3,
            onChanged: (x) => set({'beat_shift_a': x}),
            suffix: beats(shift('beat_shift_a')),
          ),
          StepperField(
            label: 'B beat 1',
            value: shift('beat_shift_b'),
            min: -3,
            max: 3,
            onChanged: (x) => set({'beat_shift_b': x}),
            suffix: beats(shift('beat_shift_b')),
          ),
          Text('Beat 1 is taken from the analysis. If a track\'s bar marks sit on the wrong beat, move them here.', style: small),
        ],
      ],
    );
  }
}
