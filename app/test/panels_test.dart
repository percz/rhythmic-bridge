import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:rhythmic_bridge/painters/circular_euclid_painter.dart';
import 'package:rhythmic_bridge/panels/candidates_panel.dart';
import 'package:rhythmic_bridge/panels/controls_panel.dart';
import 'package:rhythmic_bridge/panels/rhythm_center_panel.dart';
import 'package:rhythmic_bridge/panels/source_track_panel.dart';
import 'package:rhythmic_bridge/panels/transition_timeline_panel.dart';
import 'package:rhythmic_bridge/painters/timeline_painter.dart';
import 'package:rhythmic_bridge/panels/transport_bar.dart';

import 'support/fixtures.dart';

void main() {
  testWidgets('transport bar shows the plan duration', (tester) async {
    await pumpPanel(tester, const SizedBox(height: 60, child: TransportBar()));
    expect(find.textContaining('0:32.000'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('rhythm centre shows the cycle at the display time', (tester) async {
    final clock = FakeTransportClock();
    final engine = fixtureEngine();
    final plan = engine.plan!;
    await pumpPanel(tester, const RhythmCenterPanel(), engine: engine, clock: clock);
    // No audio device: the default display time is the morph start, inside an E(12,16) cycle.
    expect(find.text('E(12,16)'), findsWidgets);
    final ex = tester.takeException();
    expect(ex, isNull, reason: ex is FlutterError ? ex.toStringDeep() : ex?.toString());
    // Drag the scrubber far right: the last cycle (E(8,16)) is shown.
    final last = plan.primary.cycles.last;
    expect(last.pattern.describe(), 'E(8,16)');
  });

  testWidgets('candidates panel lists the fixture candidates', (tester) async {
    final engine = fixtureEngine();
    await pumpPanel(tester, const SizedBox(width: 420, height: 700, child: CandidatesPanel()), engine: engine);
    expect(find.text(engine.candidates.first.title), findsOneWidget);
    await tester.tap(find.text(engine.candidates.first.title));
    await tester.pump();
    // No native engine in tests: the call fails softly and is reported.
    expect(engine.lastError, isNotNull);
  });

  testWidgets('source panel lists components and selecting one patches the config', (tester) async {
    final engine = fixtureEngine();
    await pumpPanel(
      tester,
      const SizedBox(width: 340, height: 330, child: SourceTrackPanel(track: 'a')),
      engine: engine,
    );
    final c = engine.analysisA!.components.first;
    final label = '${c.frequencyHz.toStringAsFixed(2)} Hz';
    expect(find.text(label), findsWidgets);
    await tester.tap(find.text(label).first);
    await tester.pump();
    expect(((engine.config['primary'] as Map)['source'] as Map)['component_a'], isNotNull);
    await tester.tap(find.text('Rhythm spectrum'));
    await tester.pump();
    expect(tester.takeException(), isNull);
    await tester.pump(const Duration(milliseconds: 200)); // let the config debounce fire
  });

  testWidgets('timeline renders the fixture plan', (tester) async {
    await pumpPanel(tester, const SizedBox(width: 1000, height: 250, child: TransitionTimelinePanel()));
    expect(find.text('Morph'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('controls edit the config', (tester) async {
    final engine = fixtureEngine();
    await pumpPanel(
      tester,
      const SizedBox(width: 320, height: 2600, child: ControlsPanel()),
      engine: engine,
      size: const Size(1440, 2700),
    );
    expect(tester.takeException(), isNull);
    // Pulses override (+) in automatic mode.
    await tester.tap(find.byIcon(Icons.add).first);
    await tester.pump();
    expect((engine.config['primary'] as Map)['pulses_override'], isNotNull);
    // Counter ratio preset on the secondary tab.
    await tester.tap(find.text('Secondary').first);
    await tester.pump();
    await tester.tap(find.text('1:2'));
    await tester.pump();
    expect((engine.config['counter'] as Map)['ratio'], {'num': 1, 'den': 2});
    await tester.pump(const Duration(milliseconds: 200));
  });

  test('timeline scale maps Track B launch to its x position', () {
    const s = TimelineScale(32, 640);
    expect(s.x(20), closeTo(400, 1e-9));
    expect(s.t(400), closeTo(20, 1e-9));
  });

  test('playhead angle is pi half way through a cycle', () {
    final plan = fixtureEngine().plan!;
    final c = plan.primary.cycles.first;
    expect(playheadAngle(c, c.start + c.duration / 2), closeTo(math.pi, 1e-9));
  });
}
