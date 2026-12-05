import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:provider/provider.dart';
import 'package:rhythmic_bridge/engine/engine.dart';
import 'package:rhythmic_bridge/engine/transport_clock.dart';
import 'package:rhythmic_bridge/model/models.dart';
import 'package:rhythmic_bridge/theme.dart';

/// Loads a JSON fixture produced by the real engine (`test/fixtures/*.json`).
Map<String, dynamic> fixtureJson(String name) {
  final file = File('test/fixtures/$name');
  if (!file.existsSync()) {
    throw StateError('Missing fixture test/fixtures/$name — generate it with scripts/make_fixtures.sh');
  }
  return jsonDecode(file.readAsStringSync()) as Map<String, dynamic>;
}

List<dynamic> fixtureList(String name) {
  final file = File('test/fixtures/$name');
  if (!file.existsSync()) {
    throw StateError('Missing fixture test/fixtures/$name — generate it with scripts/make_fixtures.sh');
  }
  return jsonDecode(file.readAsStringSync()) as List<dynamic>;
}

/// An [EngineController] that was never initialised (no native engine) but
/// whose public state is filled from the fixtures, so panels render exactly
/// what the real engine would give them. Engine calls fail softly
/// (`lastError` is set) because there is no engine handle.
EngineController fixtureEngine({bool withPlan = true, bool withAnalyses = true, bool withCandidates = true}) {
  final engine = EngineController();
  engine.config = fixtureJson('config.json');
  if (withPlan) engine.plan = TransitionPlan.fromJson(fixtureJson('plan.json'));
  if (withAnalyses) {
    engine.analysisA = AnalysisResult.fromJson(fixtureJson('analysis_a.json'));
    engine.analysisB = AnalysisResult.fromJson(fixtureJson('analysis_b.json'));
  }
  if (withCandidates) {
    engine.candidates = fixtureList('candidates.json').map((e) => Candidate.fromJson(e as Map<String, dynamic>)).toList();
  }
  engine.trackA = TrackInfo.fromJson({
    'loaded': true,
    'is_demo': true,
    'duration': 32.0,
    'sample_rate': 48000,
    'channels': 2,
    'bpm': 120.0,
  });
  engine.trackB = TrackInfo.fromJson({
    'loaded': true,
    'is_demo': true,
    'duration': 32.0,
    'sample_rate': 48000,
    'channels': 2,
    'bpm': 170.0,
  });
  engine.waveformA = List.generate(600, (i) => [-0.4 * (i % 7) / 7, 0.4 * (i % 5) / 5]);
  engine.waveformB = List.generate(600, (i) => [-0.5 * (i % 3) / 3, 0.5 * (i % 4) / 4]);
  return engine;
}

/// A transport clock whose value tests can set directly (no ticker).
class FakeTransportClock extends TransportClock {
  FakeTransportClock() : super(() => 0);
  void set(double seconds, {bool playing = false, double duration = 32}) {
    value = TransportState(seconds: seconds, playing: playing, duration: duration);
  }
}

/// Pumps [child] inside the app theme with the given engine and clock,
/// at a desktop-like window size.
Future<void> pumpPanel(
  WidgetTester tester,
  Widget child, {
  EngineController? engine,
  FakeTransportClock? clock,
  Size size = const Size(1440, 900),
}) async {
  Provider.debugCheckInvalidValueType = null;
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1.0;
  addTearDown(tester.view.reset);
  final e = engine ?? fixtureEngine();
  final c = clock ?? FakeTransportClock();
  await tester.pumpWidget(
    MultiProvider(
      providers: [
        ChangeNotifierProvider<EngineController>.value(value: e),
        Provider<TransportClock>.value(value: c),
      ],
      child: MaterialApp(
        theme: buildRbTheme(),
        home: Scaffold(body: child),
      ),
    ),
  );
  await tester.pump();
}
