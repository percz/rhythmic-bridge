/// Dart mirrors of the engine's JSON types (see engine/core/src/types.rs and
/// engine/ffi/README.md). Only the fields the UI draws are typed; everything
/// else stays available through `raw`.
library;

double _d(dynamic v, [double fallback = 0]) => v is num ? v.toDouble() : fallback;
int _i(dynamic v, [int fallback = 0]) => v is num ? v.toInt() : fallback;
bool _b(dynamic v, [bool fallback = false]) => v is bool ? v : fallback;
String _s(dynamic v, [String fallback = '']) => v?.toString() ?? fallback;
List<double> _dl(dynamic v) => v is List ? v.map((e) => _d(e)).toList() : const [];

enum VoiceId {
  primary,
  secondary,
  sourceA,
  sourceB;

  static VoiceId parse(String s) => switch (s) {
    'secondary' => VoiceId.secondary,
    'source_a' => VoiceId.sourceA,
    'source_b' => VoiceId.sourceB,
    _ => VoiceId.primary,
  };

  String get json => switch (this) {
    VoiceId.primary => 'primary',
    VoiceId.secondary => 'secondary',
    VoiceId.sourceA => 'source_a',
    VoiceId.sourceB => 'source_b',
  };

  String get label => switch (this) {
    VoiceId.primary => 'Primary bridge voice',
    VoiceId.secondary => 'Secondary bridge voice',
    VoiceId.sourceA => 'Track A rhythm',
    VoiceId.sourceB => 'Track B rhythm',
  };
}

class Step {
  const Step({required this.active, required this.accent, required this.velocity});
  final bool active;
  final bool accent;
  final double velocity;

  factory Step.fromJson(Map<String, dynamic> j) => Step(active: _b(j['active']), accent: _b(j['accent']), velocity: _d(j['velocity'], 1));
}

class Pattern {
  const Pattern({required this.steps, required this.kind, required this.raw});
  final List<Step> steps;

  /// `euclidean`, `straight`, `extracted`, `polymetric` or `custom`.
  final String kind;
  final Map<String, dynamic> raw;

  int get length => steps.length;
  int get pulses => steps.where((s) => s.active).length;
  int get rotation => _i(raw['kind'] is Map ? (raw['kind'] as Map)['rotation'] : raw['rotation']);

  factory Pattern.fromJson(Map<String, dynamic> j) {
    final kindJ = j['kind'];
    final kind = kindJ is Map ? _s(kindJ['kind'], 'custom') : _s(kindJ, 'custom');
    return Pattern(
      steps: (j['steps'] as List? ?? const []).map((e) => Step.fromJson(e as Map<String, dynamic>)).toList(),
      kind: kind,
      raw: j,
    );
  }

  String describe() {
    final k = raw['kind'];
    if (k is Map && k['kind'] == 'euclidean') {
      final r = _i(k['rotation']);
      return r == 0 ? 'E(${k['pulses']},${k['steps']})' : 'E(${k['pulses']},${k['steps']}) rot $r';
    }
    if (k is Map && k['kind'] == 'straight') return 'straight ${k['pulses']}';
    return '$kind $pulses/$length';
  }
}

class NoteEvent {
  const NoteEvent({
    required this.voice,
    required this.time,
    required this.duration,
    required this.note,
    required this.velocity,
    required this.accent,
    required this.cycle,
    required this.step,
  });
  final VoiceId voice;
  final double time;
  final double duration;
  final int note;
  final int velocity;
  final bool accent;
  final int cycle;
  final int step;

  factory NoteEvent.fromJson(Map<String, dynamic> j) => NoteEvent(
    voice: VoiceId.parse(_s(j['voice'], 'primary')),
    time: _d(j['time']),
    duration: _d(j['duration']),
    note: _i(j['note'], 60),
    velocity: _i(j['velocity'], 100),
    accent: _b(j['accent']),
    cycle: _i(j['cycle']),
    step: _i(j['step']),
  );
}

class CycleInfo {
  const CycleInfo({
    required this.voice,
    required this.index,
    required this.start,
    required this.duration,
    required this.pattern,
    required this.pulses,
    required this.steps,
    required this.rotation,
    required this.frequencyHz,
    required this.virtualBpm,
    required this.progress,
    required this.phaseStart,
  });
  final VoiceId voice;
  final int index;
  final double start;
  final double duration;
  final Pattern pattern;
  final int pulses;
  final int steps;
  final int rotation;
  final double frequencyHz;
  final double virtualBpm;
  final double progress;
  final double phaseStart;

  double get end => start + duration;
  bool contains(double t) => t >= start && t < end;
  double get stepDuration => steps == 0 ? duration : duration / steps;

  factory CycleInfo.fromJson(Map<String, dynamic> j) => CycleInfo(
    voice: VoiceId.parse(_s(j['voice'], 'primary')),
    index: _i(j['index']),
    start: _d(j['start']),
    duration: _d(j['duration'], 1),
    pattern: Pattern.fromJson((j['pattern'] as Map<String, dynamic>?) ?? const {}),
    pulses: _i(j['pulses']),
    steps: _i(j['steps']),
    rotation: _i(j['rotation']),
    frequencyHz: _d(j['frequency_hz']),
    virtualBpm: _d(j['virtual_bpm']),
    progress: _d(j['progress']),
    phaseStart: _d(j['phase_start']),
  );
}

class VoiceEvents {
  const VoiceEvents({required this.voice, required this.events, required this.cycles});
  final VoiceId voice;
  final List<NoteEvent> events;
  final List<CycleInfo> cycles;

  static const empty = VoiceEvents(voice: VoiceId.primary, events: [], cycles: []);

  CycleInfo? cycleAt(double t) {
    for (final c in cycles) {
      if (c.contains(t)) return c;
    }
    return null;
  }

  /// Index of the first event at or after `t` (binary search; events are sorted).
  int firstEventIndexAfter(double t) {
    var lo = 0, hi = events.length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      if (events[mid].time < t) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return lo;
  }

  factory VoiceEvents.fromJson(Map<String, dynamic> j) => VoiceEvents(
    voice: VoiceId.parse(_s(j['voice'], 'primary')),
    events: (j['events'] as List? ?? const []).map((e) => NoteEvent.fromJson(e as Map<String, dynamic>)).toList(),
    cycles: (j['cycles'] as List? ?? const []).map((e) => CycleInfo.fromJson(e as Map<String, dynamic>)).toList(),
  );
}

class MorphSample {
  const MorphSample({
    required this.time,
    required this.progress,
    required this.bpm,
    required this.frequencyHz,
    required this.pulses,
    required this.steps,
    required this.cycleDuration,
    required this.phase,
  });
  final double time;
  final double progress;
  final double bpm;
  final double frequencyHz;
  final int pulses;
  final int steps;
  final double cycleDuration;
  final double phase;

  factory MorphSample.fromJson(Map<String, dynamic> j) => MorphSample(
    time: _d(j['time']),
    progress: _d(j['progress']),
    bpm: _d(j['bpm']),
    frequencyHz: _d(j['frequency_hz']),
    pulses: _i(j['pulses']),
    steps: _i(j['steps']),
    cycleDuration: _d(j['cycle_duration']),
    phase: _d(j['phase']),
  );
}

class Marker {
  const Marker({required this.time, required this.label, required this.kind});
  final double time;
  final String label;
  final String kind;

  factory Marker.fromJson(Map<String, dynamic> j) => Marker(time: _d(j['time']), label: _s(j['label']), kind: _s(j['kind']));
}

/// The single Euclidean bridge that was computed (engine `SingleBridgeSummary`).
/// A suggested control value from the engine, with its reasons.
class ValueStop {
  const ValueStop(this.value, this.label, this.tags);
  final int value;
  final String label;

  /// Why it is suggested: start, fit_a, fit_b, grid_a, grid_b, own.
  final List<String> tags;

  static List<ValueStop> list(dynamic json) => [
    for (final s in (json as List? ?? const []))
      if (s is Map && s['value'] is num)
        ValueStop((s['value'] as num).toInt(), s['label']?.toString() ?? '', [
          for (final t in (s['tags'] as List? ?? const [])) t.toString(),
        ]),
  ];
}

/// How well a pitch class fits each track's harmony (−1..1).
class NoteFit {
  const NoteFit(this.pitchClass, this.fitA, this.fitB);
  factory NoteFit.fromJson(Map<String, dynamic> j) =>
      NoteFit((j['pitch_class'] as num?)?.toInt() ?? 0, (j['fit_a'] as num?)?.toDouble() ?? 0, (j['fit_b'] as num?)?.toDouble() ?? 0);
  final int pitchClass;
  final double fitA;
  final double fitB;

  /// The worse of the two fits: below 0 clashes with at least one track.
  double get worst => fitA < fitB ? fitA : fitB;
}

class SingleBridge {
  const SingleBridge(this.raw);
  final Map<String, dynamic> raw;
  double _n(String k) => (raw[k] as num?)?.toDouble() ?? 0;
  double get freqA => _n('freq_a');
  double get freqBRaw => _n('freq_b_raw');
  double get freqB => _n('freq_b');
  int get pulses => _n('pulses').toInt();
  int get steps => _n('steps').toInt();
  int get baseSteps => _n('base_steps').toInt();
  int get gridOffset => _n('grid_offset').toInt();
  int get rotation => _n('rotation').toInt();
  int get divider => _n('incoming_divider').toInt();
  int? get subdivisionA => (raw['subdivision_a'] as num?)?.toInt();
  int? get subdivisionB => (raw['subdivision_b'] as num?)?.toInt();
  int? get matchedNote => (raw['matched_note'] as num?)?.toInt();

  /// Pulse count of the relationship k / n0 (differs from [pulses] when the
  /// density setting chose the note count).
  int get relationshipPulses => _n('relationship_pulses') > 0 ? _n('relationship_pulses').toInt() : pulses;

  /// Notes per cycle of the fill voice (0 = no fill).
  int get fillPulses => _n('fill_pulses').toInt();

  /// Pick from both tracks: the notes were moved onto the tracks' pulses, so
  /// they sit at their event times, not on the step grid.
  bool get pickFromTracks => raw['pick_from_tracks'] == true;
  int get pickedA => _n('picked_a').toInt();
  int get pickedB => _n('picked_b').toInt();
  int get pickedBoth => _n('picked_both').toInt();
  int get pickedNone => _n('picked_none').toInt();

  /// Following the tracks: the bridge's notes before and after [noteChangeTime].
  List<int> get notesA => [for (final n in (raw['notes_a'] as List? ?? const [])) (n as num).toInt()];
  List<int> get notesB => [for (final n in (raw['notes_b'] as List? ?? const [])) (n as num).toInt()];
  double? get noteChangeTime => (raw['note_change_time'] as num?)?.toDouble();

  /// Each track's note pattern as MIDI notes, one per eighth-note step of
  /// the track (null = no clear note). Empty when the track has none.
  List<int?> get patternA => [for (final n in (raw['pattern_a'] as List? ?? const [])) (n as num?)?.toInt()];
  List<int?> get patternB => [for (final n in (raw['pattern_b'] as List? ?? const [])) (n as num?)?.toInt()];
  double get cycleSeconds => _n('cycle_seconds');
  double get stepSeconds => _n('step_seconds');
  double get bridgeHz => _n('bridge_hz');
  double get error => _n('error');
  bool get exact => raw['exact'] == true;
  double get cycleOrigin => _n('cycle_origin');
  double get phaseSeconds => _n('phase_seconds');
  double get clockAOrigin => _n('clock_a_origin');
  double get clockBOrigin => _n('clock_b_origin');
  String get explanation => raw['explanation']?.toString() ?? '';

  /// `(pulses, steps, relative error)` of the shorter relationships.
  List<(int, int, double)> get approximations => [
    for (final a in (raw['approximations'] as List? ?? const []))
      (((a as Map)['pulses'] as num).toInt(), (a['steps'] as num).toInt(), (a['error'] as num).toDouble()),
  ];

  /// Rotations worth choosing (0..steps−1): a note on the cycle start, or the
  /// best fit to a track's grid.
  List<ValueStop> get rotationStops => ValueStop.list(raw['rotation_stops']);

  /// Step counts worth choosing: on a track's beat subdivisions, or the
  /// bridge's own grid.
  List<ValueStop> get stepStops => ValueStop.list(raw['step_stops']);

  /// All 12 pitch classes ranked by how well they fit both tracks (best
  /// first); empty without a pitch analysis of both tracks.
  List<NoteFit> get noteFits => [
    for (final f in (raw['note_fits'] as List? ?? const [])) NoteFit.fromJson((f as Map).cast<String, dynamic>()),
  ];

  /// Ticks of the clock `origin + k / freq` inside [t0, t1).
  static List<double> ticks(double origin, double freq, double t0, double t1) {
    if (freq <= 0 || t1 <= t0) return const [];
    final p = 1 / freq;
    var k = ((t0 - origin) / p).ceil();
    final out = <double>[];
    while (true) {
      final t = origin + k * p;
      if (t >= t1 || out.length > 4096) break;
      out.add(t);
      k++;
    }
    return out;
  }
}

/// What the bridge plays when it follows the tracks' notes (engine `NoteFollow`).
class NoteFollow {
  const NoteFollow(this.raw);
  final Map<String, dynamic> raw;
  List<int> _notes(String k) => [for (final n in (raw[k] as List? ?? const [])) (n as num).toInt()];
  List<int?> _pattern(String k) => [for (final n in (raw[k] as List? ?? const [])) (n as num?)?.toInt()];

  /// Each track's strongest notes in the bridge's register, strongest first.
  List<int> get notesA => _notes('notes_a');
  List<int> get notesB => _notes('notes_b');

  /// Each track's note pattern, one entry per eighth note (null = no clear note).
  List<int?> get patternA => _pattern('pattern_a');
  List<int?> get patternB => _pattern('pattern_b');

  /// Audition time of the change from Track A's notes to Track B's.
  double get changeTime => (raw['change_time'] as num?)?.toDouble() ?? 0;
}

/// The complete generated transition (engine `TransitionPlan`).
class TransitionPlan {
  /// What bar alignment moved, in seconds (+ = later): Track B's launch, the
  /// point its audio starts from, and the bridge's cycles. Null when bar
  /// alignment is off or could not move Track B.
  ({double launch, double start, double cycles})? get barAlignment {
    final v = raw['bar_alignment'];
    if (v is! Map) return null;
    double n(String k) => (v[k] as num?)?.toDouble() ?? 0;
    return (launch: n('launch_shift'), start: n('start_shift'), cycles: n('cycle_shift'));
  }

  /// The timeline this plan plays: the configured one, with Track B's launch
  /// and start point where bar alignment put them.
  Map<String, dynamic> get timeline => (config['timeline'] as Map?)?.cast<String, dynamic>() ?? const {};

  /// Where Track A's / Track B's bars start: (anchor, period) in seconds, so
  /// bar k starts at anchor + k · period.
  (double, double)? get barsA => _bars(raw['bars_a']);
  (double, double)? get barsB => _bars(raw['bars_b']);

  static (double, double)? _bars(Object? v) {
    if (v is! Map) return null;
    final a = v['anchor'], p = v['period'];
    return a is num && p is num && p > 0 ? (a.toDouble(), p.toDouble()) : null;
  }

  /// Present when the bridge follows the tracks' notes.
  NoteFollow? get noteFollow => raw['note_follow'] is Map ? NoteFollow((raw['note_follow'] as Map).cast<String, dynamic>()) : null;

  const TransitionPlan({
    required this.config,
    required this.voices,
    required this.sourceA,
    required this.sourceB,
    required this.morphTable,
    required this.totalDuration,
    required this.transitionStart,
    required this.markers,
    required this.freqA,
    required this.freqB,
    required this.secondaryActualRatio,
    required this.notes,
    required this.raw,
    this.single,
    this.gated = const [],
  });
  final Map<String, dynamic> config;
  final Map<VoiceId, VoiceEvents> voices;
  final VoiceEvents sourceA;
  final VoiceEvents sourceB;
  final List<MorphSample> morphTable;
  final double totalDuration;
  final double transitionStart;
  final List<Marker> markers;
  final double freqA;
  final double freqB;
  final double? secondaryActualRatio;
  final List<String> notes;
  final SingleBridge? single;

  /// Reference notes skipped by dynamic gating (never played).
  final List<NoteEvent> gated;
  final Map<String, dynamic> raw;

  VoiceEvents get primary => voices[VoiceId.primary] ?? VoiceEvents.empty;
  VoiceEvents get secondary => voices[VoiceId.secondary] ?? const VoiceEvents(voice: VoiceId.secondary, events: [], cycles: []);

  VoiceEvents voice(VoiceId id) => switch (id) {
    VoiceId.sourceA => sourceA,
    VoiceId.sourceB => sourceB,
    _ => voices[id] ?? VoiceEvents(voice: id, events: const [], cycles: const []),
  };

  MorphSample? morphSampleAt(double t) {
    if (morphTable.isEmpty) return null;
    var lo = 0, hi = morphTable.length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      if (morphTable[mid].time <= t) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return morphTable[(lo - 1).clamp(0, morphTable.length - 1)];
  }

  factory TransitionPlan.fromJson(Map<String, dynamic> j) {
    final voices = <VoiceId, VoiceEvents>{};
    for (final v in (j['voices'] as List? ?? const [])) {
      final ve = VoiceEvents.fromJson(v as Map<String, dynamic>);
      voices[ve.voice] = ve;
    }
    return TransitionPlan(
      config: (j['config'] as Map<String, dynamic>?) ?? const {},
      voices: voices,
      sourceA: VoiceEvents.fromJson((j['source_a'] as Map<String, dynamic>?) ?? const {'voice': 'source_a'}),
      sourceB: VoiceEvents.fromJson((j['source_b'] as Map<String, dynamic>?) ?? const {'voice': 'source_b'}),
      morphTable: (j['morph_table'] as List? ?? const []).map((e) => MorphSample.fromJson(e as Map<String, dynamic>)).toList(),
      totalDuration: _d(j['total_duration']),
      transitionStart: _d(j['transition_start']),
      markers: (j['markers'] as List? ?? const []).map((e) => Marker.fromJson(e as Map<String, dynamic>)).toList(),
      freqA: _d(j['freq_a']),
      freqB: _d(j['freq_b']),
      secondaryActualRatio: j['secondary_actual_ratio'] is num ? _d(j['secondary_actual_ratio']) : null,
      notes: (j['notes'] as List? ?? const []).map((e) => e.toString()).toList(),
      raw: j,
      // The note-following result lives on the plan (both algorithms use
      // it); the single bridge's readout also finds it under its old keys.
      single: j['single'] is Map
          ? SingleBridge({
              ...(j['single'] as Map).cast<String, dynamic>(),
              if (j['note_follow'] case final Map f) ...{
                'notes_a': f['notes_a'],
                'notes_b': f['notes_b'],
                'pattern_a': f['pattern_a'],
                'pattern_b': f['pattern_b'],
                'note_change_time': f['change_time'],
              },
            })
          : null,
      gated: (j['gated'] as List? ?? const []).map((e) => NoteEvent.fromJson(e as Map<String, dynamic>)).toList(),
    );
  }
}

class RhythmicComponent {
  const RhythmicComponent({
    required this.id,
    required this.track,
    required this.band,
    required this.label,
    required this.frequencyHz,
    required this.periodMs,
    required this.phaseSeconds,
    required this.strength,
    required this.confidence,
    required this.relationLabel,
    required this.harmonicOf,
    required this.manual,
    required this.onsets,
    required this.accentPattern,
    required this.raw,
  });
  final String id;
  final String track; // 'a' or 'b'
  final String band;
  final String label;
  final double frequencyHz;
  final double periodMs;
  final double phaseSeconds;
  final double strength;
  final double confidence;
  final String relationLabel;
  final String? harmonicOf;
  final bool manual;
  final List<double> onsets;
  final List<double> accentPattern;
  final Map<String, dynamic> raw;

  double get equivalentBpm => frequencyHz * 60;

  factory RhythmicComponent.fromJson(Map<String, dynamic> j) {
    final src = j['source'];
    final rel = j['bpm_relation'];
    return RhythmicComponent(
      id: _s(j['id']),
      track: src is Map ? _s(src['track'], 'a') : 'a',
      band: _s(j['band']),
      label: _s(j['label']),
      frequencyHz: _d(j['frequency_hz']),
      periodMs: _d(j['period_ms']),
      phaseSeconds: _d(j['phase_seconds']),
      strength: _d(j['strength']),
      confidence: _d(j['confidence']),
      relationLabel: rel is Map ? _s(rel['label']) : '',
      harmonicOf: j['harmonic_of']?.toString(),
      manual: _b(j['manual']),
      onsets: _dl(j['onsets']),
      accentPattern: _dl(j['accent_pattern']),
      raw: j,
    );
  }
}

class BandAnalysis {
  const BandAnalysis({
    required this.bandId,
    required this.bandLabel,
    required this.lowHz,
    required this.highHz,
    required this.frameRate,
    required this.onsetEnvelope,
    required this.onsets,
    required this.spectrumHz,
    required this.spectrumMag,
    required this.peaks,
    required this.activity,
  });
  final String bandId;
  final String bandLabel;
  final double lowHz;
  final double highHz;
  final double frameRate;
  final List<double> onsetEnvelope;
  final List<double> onsets;
  final List<double> spectrumHz;
  final List<double> spectrumMag;

  /// `(frequencyHz, magnitude, componentId?)`
  final List<(double, double, String?)> peaks;
  final double activity;

  factory BandAnalysis.fromJson(Map<String, dynamic> j) {
    final band = (j['band'] as Map<String, dynamic>?) ?? const {};
    final spec = (j['spectrum'] as Map<String, dynamic>?) ?? const {};
    return BandAnalysis(
      bandId: _s(band['id']),
      bandLabel: _s(band['label']),
      lowHz: _d(band['low_hz']),
      highHz: _d(band['high_hz']),
      frameRate: _d(j['frame_rate']),
      onsetEnvelope: _dl(j['onset_envelope']),
      onsets: _dl(j['onsets']),
      spectrumHz: _dl(spec['frequencies_hz']),
      spectrumMag: _dl(spec['magnitudes']),
      peaks: (j['peaks'] as List? ?? const [])
          .map((p) => (_d((p as Map)['frequency_hz']), _d(p['magnitude']), p['component_id']?.toString()))
          .toList(),
      activity: _d(j['activity']),
    );
  }
}

class AnalysisResult {
  const AnalysisResult({
    required this.track,
    required this.regionStart,
    required this.regionEnd,
    required this.bpm,
    required this.bpmConfidence,
    required this.components,
    required this.bands,
    required this.insufficientRhythm,
    required this.messages,
    required this.knownParameters,
    required this.key,
    required this.raw,
  });
  final String track;
  final double regionStart;
  final double regionEnd;
  final double? bpm;
  final double bpmConfidence;
  final List<RhythmicComponent> components;
  final List<BandAnalysis> bands;
  final bool insufficientRhythm;
  final List<String> messages;
  final bool knownParameters;
  final String? key;
  final Map<String, dynamic> raw;

  RhythmicComponent? component(String id) {
    for (final c in components) {
      if (c.id == id) return c;
    }
    return null;
  }

  factory AnalysisResult.fromJson(Map<String, dynamic> j) {
    final src = j['source'];
    final region = (j['region'] as Map<String, dynamic>?) ?? const {};
    final bpm = j['bpm'];
    final chroma = j['chroma'];
    return AnalysisResult(
      track: src is Map ? _s(src['track'], 'a') : 'a',
      regionStart: _d(region['start']),
      regionEnd: _d(region['end']),
      bpm: bpm is Map ? _d(bpm['bpm']) : null,
      bpmConfidence: bpm is Map ? _d(bpm['confidence']) : 0,
      components: (j['components'] as List? ?? const []).map((e) => RhythmicComponent.fromJson(e as Map<String, dynamic>)).toList(),
      bands: (j['bands'] as List? ?? const []).map((e) => BandAnalysis.fromJson(e as Map<String, dynamic>)).toList(),
      insufficientRhythm: _b(j['insufficient_rhythm']),
      messages: (j['messages'] as List? ?? const []).map((e) => e.toString()).toList(),
      knownParameters: _b(j['known_parameters']),
      key: chroma is Map ? chroma['key']?.toString() : null,
      raw: j,
    );
  }
}

class Relationship {
  const Relationship({
    required this.id,
    required this.componentA,
    required this.componentB,
    required this.freqA,
    required this.freqB,
    required this.ratio,
    required this.logDistance,
    required this.relativeDifference,
    required this.simpleRatioLabel,
    required this.score,
    required this.explanation,
    required this.raw,
  });
  final String id;
  final String componentA;
  final String componentB;
  final double freqA;
  final double freqB;
  final double ratio;
  final double logDistance;
  final double relativeDifference;
  final String? simpleRatioLabel;
  final double score;
  final String explanation;
  final Map<String, dynamic> raw;

  factory Relationship.fromJson(Map<String, dynamic> j) {
    final sr = j['simple_ratio'];
    return Relationship(
      id: _s(j['id']),
      componentA: _s(j['component_a']),
      componentB: _s(j['component_b']),
      freqA: _d(j['freq_a']),
      freqB: _d(j['freq_b']),
      ratio: _d(j['ratio']),
      logDistance: _d(j['log_distance']),
      relativeDifference: _d(j['relative_difference']),
      simpleRatioLabel: sr is Map ? '${sr['den']}:${sr['num']}' : null,
      score: _d(j['score']),
      explanation: _s(j['explanation']),
      raw: j,
    );
  }
}

class Candidate {
  const Candidate({
    required this.id,
    required this.category,
    required this.title,
    required this.explanation,
    required this.score,
    required this.breakdown,
    required this.config,
    required this.raw,
  });
  final String id;
  final String category;
  final String title;
  final String explanation;
  final double score;
  final Map<String, dynamic> breakdown;
  final Map<String, dynamic> config;
  final Map<String, dynamic> raw;

  factory Candidate.fromJson(Map<String, dynamic> j) => Candidate(
    id: _s(j['id']),
    category: _s(j['category']),
    title: _s(j['title']),
    explanation: _s(j['explanation']),
    score: _d(j['score']),
    breakdown: (j['breakdown'] as Map<String, dynamic>?) ?? const {},
    config: (j['config'] as Map<String, dynamic>?) ?? const {},
    raw: j,
  );
}

class TrackInfo {
  const TrackInfo({
    required this.loaded,
    required this.path,
    required this.isDemo,
    required this.duration,
    required this.sampleRate,
    required this.channels,
    required this.bpm,
    required this.raw,
  });
  final bool loaded;
  final String? path;
  final bool isDemo;
  final double duration;
  final int sampleRate;
  final int channels;
  final double? bpm;
  final Map<String, dynamic> raw;

  static const none = TrackInfo(loaded: false, path: null, isDemo: false, duration: 0, sampleRate: 0, channels: 0, bpm: null, raw: {});

  /// Name of a track without a file (sampled from Live's audio).
  String? get label => raw['label']?.toString();

  factory TrackInfo.fromJson(Map<String, dynamic> j) => TrackInfo(
    loaded: _b(j['loaded']),
    path: j['path']?.toString(),
    isDemo: _b(j['is_demo']),
    duration: _d(j['duration']),
    sampleRate: _i(j['sample_rate']),
    channels: _i(j['channels']),
    bpm: j['bpm'] is num ? _d(j['bpm']) : null,
    raw: j,
  );
}

/// Deep-merges `patch` into `base` (maps merged recursively, everything else
/// replaced). Returns a new map; inputs are not modified.
Map<String, dynamic> deepMerge(Map<String, dynamic> base, Map<String, dynamic> patch) {
  final out = Map<String, dynamic>.from(base);
  patch.forEach((k, v) {
    final existing = out[k];
    if (v is Map<String, dynamic> && existing is Map<String, dynamic>) {
      out[k] = deepMerge(existing, v);
    } else if (v is Map) {
      out[k] = deepMerge(existing is Map ? Map<String, dynamic>.from(existing) : {}, Map<String, dynamic>.from(v));
    } else {
      out[k] = v;
    }
  });
  return out;
}

/// Reads a nested value by path, e.g. `getPath(config, ['primary', 'gain_db'])`.
dynamic getPath(Map<String, dynamic> m, List<String> path) {
  dynamic cur = m;
  for (final k in path) {
    if (cur is Map && cur.containsKey(k)) {
      cur = cur[k];
    } else {
      return null;
    }
  }
  return cur;
}

/// Builds a nested single-value patch, e.g. `pathPatch(['primary','gain_db'], -6)`
/// gives `{'primary': {'gain_db': -6}}`.
Map<String, dynamic> pathPatch(List<String> path, dynamic value) {
  Map<String, dynamic> out = {path.last: value};
  for (var i = path.length - 2; i >= 0; i--) {
    out = {path[i]: out};
  }
  return out;
}

/// One LED / MIDI lane (`rb_transition::LedLane`): hits on the audition
/// timeline, sorted by time.
class LedLane {
  LedLane({
    required this.index,
    required this.label,
    required this.pulses,
    required this.steps,
    required this.rotation,
    required this.times,
    required this.ends,
    required this.velocities,
  });

  final int index;
  final String label;
  final int? pulses;
  final int? steps;
  final int? rotation;
  final List<double> times;

  /// When each hit's LED goes dark (at least [minLitSeconds] after it starts).
  final List<double> ends;
  final List<int> velocities;

  /// Shortest time an LED stays lit, so very short notes are still seen.
  static const minLitSeconds = 0.06;

  factory LedLane.fromJson(Map<String, dynamic> j) {
    final hits = (j['hits'] as List? ?? const []).cast<Map>();
    final times = [for (final h in hits) (h['time'] as num).toDouble()];
    final ends = [
      for (final h in hits)
        (h['time'] as num).toDouble() +
            (((h['duration'] as num?)?.toDouble() ?? 0) < minLitSeconds ? minLitSeconds : (h['duration'] as num).toDouble()),
    ];
    return LedLane(
      index: (j['index'] as num?)?.toInt() ?? 0,
      label: (j['label'] ?? '').toString(),
      pulses: (j['pulses'] as num?)?.toInt(),
      steps: (j['steps'] as num?)?.toInt(),
      rotation: (j['rotation'] as num?)?.toInt(),
      times: times,
      ends: ends,
      velocities: [for (final h in hits) (h['velocity'] as num?)?.toInt() ?? 100],
    );
  }

  /// Velocity (1..127) of the hit lit at audition time [t], or 0 when dark.
  int litAt(double t) {
    // Last hit starting at or before t (binary search).
    var lo = 0, hi = times.length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      if (times[mid] <= t) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    final i = lo - 1;
    return i >= 0 && t < ends[i] ? velocities[i] : 0;
  }
}
