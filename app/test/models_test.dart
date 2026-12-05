import 'package:flutter_test/flutter_test.dart';
import 'package:rhythmic_bridge/model/models.dart';

import 'support/fixtures.dart';

void main() {
  test('plan fixture parses with real cycles and events', () {
    final plan = TransitionPlan.fromJson(fixtureJson('plan.json'));
    expect(plan.totalDuration, closeTo(32, 1e-9));
    expect(plan.primary.cycles.first.pulses, 12);
    expect(plan.primary.cycles.first.steps, 16);
    expect(plan.primary.cycles.first.pattern.describe(), 'E(12,16)');
    expect(plan.primary.cycles.last.pulses, 8);
    expect(plan.secondary.events, isNotEmpty);
    expect(plan.sourceA.events, isNotEmpty);
    expect(plan.morphTable, isNotEmpty);
    expect(plan.markers.any((m) => m.label == 'Track B launch'), isTrue);
    expect(plan.morphSampleAt(5)!.pulses, 12);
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
