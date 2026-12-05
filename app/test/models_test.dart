import 'package:flutter_test/flutter_test.dart';
import 'package:rhythmic_bridge/model/models.dart';

import 'support/fixtures.dart';

void main() {
  test('plan fixture parses with real cycles and events', () {
    final plan = TransitionPlan.fromJson(fixtureJson('plan.json'));
    expect(plan.totalDuration, closeTo(100, 1e-9));
    // The default single bridge: E(17,41) throughout, over the 17/36 relationship.
    expect(plan.primary.cycles.every((c) => c.pattern.describe() == 'E(17,41)'), isTrue);
    final s = plan.single!;
    expect((s.pulses, s.baseSteps, s.steps), (17, 36, 41));
    // Fixtures come from the automatic analysis (120.002 BPM), hence 1e-3.
    expect(s.cycleSeconds, closeTo(6, 1e-3));
    expect(s.freqA, closeTo(6, 1e-3));
    expect(s.freqB, closeTo(170 / 60, 1e-3));
    // Three rings over one cycle: 36 Track A ticks, 17 of 41 bridge steps, 17 Track B ticks.
    final c = plan.primary.cycles[3];
    expect(SingleBridge.ticks(s.clockAOrigin, s.freqA, c.start, c.end).length, 36);
    expect(SingleBridge.ticks(s.clockBOrigin, s.freqB, c.start, c.end).length, 17);
    expect((c.pulses, c.steps), (17, 41));
    expect(plan.secondary.events, isEmpty); // one bridge instrument, no counter voice
    expect(plan.sourceA.events, isNotEmpty);
    expect(plan.morphTable, isNotEmpty);
    expect(plan.markers.any((m) => m.label == 'Track B launch'), isTrue);
  });

  test('analysis and candidate fixtures parse', () {
    final a = AnalysisResult.fromJson(fixtureJson('analysis_a.json'));
    expect(a.components, isNotEmpty);
    expect(a.bands, isNotEmpty);
    expect(a.bands.first.spectrumHz, isNotEmpty);
    expect(a.bpm, closeTo(120, 1));
    final c = fixtureList('candidates.json').map((e) => Candidate.fromJson(e as Map<String, dynamic>)).toList();
    expect(c.length, greaterThanOrEqualTo(3));
    expect(c.first.title, contains('Hz'));
  });
}
