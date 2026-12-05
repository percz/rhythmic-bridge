import 'package:flutter_test/flutter_test.dart';
import 'package:rhythmic_bridge/model/models.dart';
import 'package:rhythmic_bridge/util/live_actions.dart';

Map<String, dynamic> _config() => {
  'timeline': {
    'pre_roll': 16.0,
    'duration': 68.0,
    'post_roll': 16.0,
    'b_launch': 40.0,
    'gain_b': {
      'points': [
        {'time': 40.0, 'gain': 1.0},
      ],
    },
  },
  'primary': {'entrance': 0.0, 'exit': 68.0},
  'secondary': {'entrance': 0.0, 'exit': 68.0},
  'single': {
    'incoming': {'exit': 84.0},
  },
};

void main() {
  test('next tick of a clock', () {
    expect(nextTick(57.0, 56.0, 6.0), closeTo(62.0, 1e-9));
    expect(nextTick(56.0, 56.0, 6.0), closeTo(56.0, 1e-9));
    expect(nextTick(30.0, 56.0, 6.0), closeTo(32.0, 1e-9)); // earlier than the old launch
  });

  test('bridge start moves the bridge and the fill to the playhead', () {
    final a = bridgeStart(_config(), 30.0);
    expect(a.refused, isFalse);
    expect(a.at, closeTo(30.0 + liveLead, 1e-9));
    expect((a.patch['primary'] as Map)['entrance'], closeTo(14.0 + liveLead, 1e-9));
    expect((a.patch['secondary'] as Map)['entrance'], closeTo(14.0 + liveLead, 1e-9));
    expect(bridgeStart(_config(), 100.0).refused, isTrue);
  });

  test('bridge end needs a started bridge', () {
    final a = bridgeEnd(_config(), 60.0);
    expect((a.patch['primary'] as Map)['exit'], closeTo(44.0 + liveLead, 1e-9));
    expect((a.patch['secondary'] as Map)['exit'], closeTo(44.0 + liveLead, 1e-9));
    expect(bridgeEnd(_config(), 10.0).refused, isTrue);
  });

  test('track B starts on the next bridge cycle', () {
    const single = SingleBridge({'cycle_seconds': 6.0});
    final a = trackBStart(_config(), single, 45.0);
    // Old launch 56 s, cycles every 6 s: 50 s is the next one after 45.35 s.
    expect(a.at, closeTo(50.0, 1e-9));
    final tl = a.patch['timeline'] as Map;
    expect(tl['b_launch'], closeTo(34.0, 1e-9));
    expect((((tl['gain_b'] as Map)['points'] as List).first as Map)['time'], closeTo(34.0, 1e-9));
    // Without a single bridge it starts at once.
    expect(trackBStart(_config(), null, 45.0).at, closeTo(45.0 + liveLead, 1e-9));
    expect(trackBStart(_config(), single, 90.0).refused, isTrue);
  });
}
