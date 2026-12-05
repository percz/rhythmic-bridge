import 'package:flutter_test/flutter_test.dart';
import 'package:rhythmic_bridge/util/timeline_limits.dart';

void main() {
  final config = <String, dynamic>{
    'timeline': {'duration': 16.0, 'post_roll': 8.0, 'morph_start': 5.0, 'morph_end': 12.0},
    'primary': {'entrance': 0.0, 'exit': 16.0},
    'secondary': {'entrance': 3.0, 'exit': 15.5},
  };

  test('exits can be dragged right into the post-roll', () {
    expect(clampHandle('primary.exit', 20.0, config), 20.0);
    expect(clampHandle('secondary.exit', 22.5, config), 22.5);
    expect(clampHandle('primary.exit', 30.0, config), 24.0); // transition + post-roll
  });

  test('entrances and exits cannot cross', () {
    expect(clampHandle('secondary.exit', 1.0, config), 3.0);
    expect(clampHandle('secondary.entrance', 18.0, config), 15.5);
    // Entrances may start in the pre-roll, as early as the audition start.
    expect(clampHandle('primary.entrance', -2.0, config), -2.0);
    expect(clampHandle('primary.entrance', -20.0, config), -8.0);
  });

  test('morph window and Track B launch stay inside the transition', () {
    expect(clampHandle('timeline.morph_end', 20.0, config), 16.0);
    expect(clampHandle('timeline.morph_start', 13.0, config), 12.0);
    expect(clampHandle('timeline.b_launch', 18.0, config), 16.0);
  });
}
