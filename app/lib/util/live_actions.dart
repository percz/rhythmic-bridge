/// Live performance actions: config patches that move the bridge's start,
/// the bridge's end or Track B's start to the transport position.
///
/// Playback is a pre-rendered mix, so a press recomposes the plan,
/// re-renders and swaps the mix in place; the change is therefore placed a
/// short lead ahead of the playhead.
library;

import '../model/models.dart';

/// Seconds between a press and the earliest time it takes effect.
const liveLead = 0.35;

/// What a live button press does.
class LiveAction {
  const LiveAction(this.patch, this.at, this.note);

  /// A press that cannot be applied; [note] says why.
  const LiveAction.refused(this.note) : patch = const {}, at = 0;

  /// Partial config to apply (empty when refused).
  final Map<String, dynamic> patch;

  /// Audition time at which the change takes effect.
  final double at;
  final String note;

  bool get refused => patch.isEmpty;
}

double _n(Map? m, String k, double def) => (m?[k] as num?)?.toDouble() ?? def;
double _ms(double x) => (x * 1000).roundToDouble() / 1000;

/// First tick of the clock `origin + k · period` at or after [t].
double nextTick(double t, double origin, double period) {
  if (period <= 0) return t;
  return origin + ((t - origin) / period - 1e-9).ceilToDouble() * period;
}

/// The bridge (and a fill that started with it) starts at the playhead.
LiveAction bridgeStart(Map<String, dynamic> config, double now) {
  final tl = config['timeline'] as Map?;
  final pre = _n(tl, 'pre_roll', 8);
  final end = _n(tl, 'duration', 16) + _n(tl, 'post_roll', 8);
  final primary = config['primary'] as Map?;
  final fill = config['secondary'] as Map?;
  final oldIn = _n(primary, 'entrance', 0);
  final at = _ms(now + liveLead);
  final rel = at - pre;
  if (rel >= end) return const LiveAction.refused('Bridge start: the playhead is at the end of the arrangement.');
  final patch = <String, dynamic>{
    'primary': {'entrance': rel, if (_n(primary, 'exit', end) <= rel) 'exit': end},
  };
  // A fill that started with the bridge keeps starting with it.
  if (fill != null && (_n(fill, 'entrance', 0) - oldIn).abs() < 1e-6) {
    patch['secondary'] = {'entrance': rel, if (_n(fill, 'exit', end) <= rel) 'exit': end};
  }
  return LiveAction(patch, at, 'Live: bridge starts at ${at.toStringAsFixed(2)} s');
}

/// The bridge (and a fill that ended with it) ends at the playhead; in the
/// single bridge the incoming reference takes over there.
LiveAction bridgeEnd(Map<String, dynamic> config, double now) {
  final tl = config['timeline'] as Map?;
  final pre = _n(tl, 'pre_roll', 8);
  final end = _n(tl, 'duration', 16) + _n(tl, 'post_roll', 8);
  final primary = config['primary'] as Map?;
  final fill = config['secondary'] as Map?;
  final oldOut = _n(primary, 'exit', end);
  final at = _ms(now + liveLead);
  final rel = at - pre;
  if (rel <= _n(primary, 'entrance', 0)) return const LiveAction.refused('Bridge end: the bridge has not started yet.');
  if (rel >= end) return const LiveAction.refused('Bridge end: the playhead is at the end of the arrangement.');
  final patch = <String, dynamic>{
    'primary': {'exit': rel},
  };
  if (fill != null && (_n(fill, 'exit', end) - oldOut).abs() < 1e-6 && _n(fill, 'entrance', 0) <= rel) {
    patch['secondary'] = {'exit': rel};
  }
  // The incoming reference must still have room after the new exit.
  final incoming = (config['single'] as Map?)?['incoming'] as Map?;
  if (incoming != null && _n(incoming, 'exit', end) <= rel) {
    patch['single'] = {
      'incoming': {'exit': end},
    };
  }
  return LiveAction(patch, at, 'Live: bridge ends at ${at.toStringAsFixed(2)} s');
}

/// Track B starts at the playhead. With the single bridge it starts on the
/// next bridge cycle, so a bridge cycle still begins at Track B's launch and
/// the pattern that is already playing does not move.
LiveAction trackBStart(Map<String, dynamic> config, SingleBridge? single, double now) {
  final tl = config['timeline'] as Map?;
  final pre = _n(tl, 'pre_roll', 8);
  final duration = _n(tl, 'duration', 16);
  final oldRel = _n(tl, 'b_launch', 0);
  final earliest = now + liveLead < pre ? pre : now + liveLead;
  final cycle = single?.cycleSeconds ?? 0;
  final at = _ms(cycle > 0 ? nextTick(earliest, pre + oldRel, cycle) : earliest);
  final rel = at - pre;
  if (rel > duration) return const LiveAction.refused('Track B start: too late in the arrangement to start Track B.');
  // Track B's gain envelope moves with its launch, keeping its shape.
  final delta = rel - oldRel;
  final points = ((tl?['gain_b'] as Map?)?['points'] as List?) ?? const [];
  return LiveAction(
    {
      'timeline': {
        'b_launch': rel,
        'gain_b': {
          'points': [
            for (final p in points) {...(p as Map).cast<String, dynamic>(), 'time': ((p['time'] as num?)?.toDouble() ?? oldRel) + delta},
            if (points.isEmpty) {'time': rel, 'gain': 1.0},
          ],
        },
      },
    },
    at,
    'Live: Track B starts at ${at.toStringAsFixed(2)} s${cycle > 0 ? ' (next bridge cycle)' : ''}',
  );
}
