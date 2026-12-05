import 'package:flutter/material.dart';

import '../engine/engine.dart';
import '../util/format.dart';
import 'controls_fields.dart';

/// A track's note pattern as text, bars separated by "|".
String notePatternLine(String track, List<int?> pattern) {
  if (pattern.isEmpty) return '$track: no note pattern found; using its strongest notes in turn.';
  final parts = <String>[];
  for (var i = 0; i < pattern.length; i++) {
    if (i > 0 && i % 8 == 0) parts.add('|');
    parts.add(pattern[i] == null ? '·' : noteName(pattern[i]!));
  }
  return '$track: ${parts.join(' ')}';
}

/// "Follow the tracks' notes" for the morph algorithm: the pitched voices
/// play Track A's notes, then Track B's. The settings are the single
/// bridge's (`single.follow_*`), which the engine uses for both algorithms.
class FollowNotesControls extends StatelessWidget {
  const FollowNotesControls({super.key, required this.e});
  final EngineController e;

  @override
  Widget build(BuildContext context) {
    final small = Theme.of(context).textTheme.bodySmall;
    final s = (e.config['single'] as Map?)?.cast<String, dynamic>() ?? const <String, dynamic>{};
    void setS(Map<String, dynamic> p) => e.patchConfig({'single': p});
    final on = s['follow_tracks'] == true;
    final f = e.plan?.noteFollow;
    final patterns = s['follow_pattern'] != false;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SwitchField(label: 'Play Track A\'s notes, then Track B\'s', value: on, onChanged: (b) => setS({'follow_tracks': b})),
        if (on) ...[
          Text(
            f != null
                ? 'Track A: ${f.notesA.map(noteName).join(' ')}, then Track B: ${f.notesB.map(noteName).join(' ')} '
                      'from ${formatTime(f.changeTime)}. The note above sets the octave; voices with a fixed note follow.'
                : 'No pitch analysis of the tracks yet (in the demo, choose Analyse): using the note above.',
            style: small,
          ),
          SwitchField(label: 'Play each track\'s own note pattern', value: patterns, onChanged: (b) => setS({'follow_pattern': b})),
          if (patterns && f != null) ...[
            Text(notePatternLine('Track A', f.patternA), style: small),
            Text(notePatternLine('Track B', f.patternB), style: small),
            Text('One entry per eighth note of the track, bar by bar; · = no clear note, the strongest notes fill in.', style: small),
          ],
          StepperField(
            label: 'Notes per track',
            value: (s['follow_notes'] as num?)?.toInt() ?? 3,
            min: 1,
            max: 6,
            onChanged: (x) => setS({'follow_notes': x}),
            suffix: 'strongest first',
          ),
          SliderField(
            label: 'Notes change',
            value: (((s['note_change'] as num?)?.toDouble() ?? 1) * 100).clamp(0, 100),
            min: 0,
            max: 100,
            divisions: 20,
            decimals: 0,
            unit: ' %',
            onChanged: (x) => setS({'note_change': x / 100}),
          ),
          Text('0 % = the earlier of Track A ending and Track B starting, 100 % = the later.', style: small),
        ],
      ],
    );
  }
}
