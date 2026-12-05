// Drives the real app against the real Rust engine (librb_ffi.dylib).
// Run: flutter test integration_test/app_flow_test.dart -d macos
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:provider/provider.dart';
import 'package:rhythmic_bridge/app_shell.dart';
import 'package:rhythmic_bridge/engine/engine.dart';
import 'package:rhythmic_bridge/engine/transport_clock.dart';
import 'package:rhythmic_bridge/main.dart' as app;

Future<void> _until(WidgetTester tester, bool Function() done, {int seconds = 30}) async {
  final end = DateTime.now().add(Duration(seconds: seconds));
  while (!done() && DateTime.now().isBefore(end)) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 100)));
    await tester.pump();
  }
  expect(done(), isTrue, reason: 'timed out');
}

/// Renders the app's own view to a PNG (no screen-recording permission needed).
Future<void> _shot(WidgetTester tester, String name) async {
  final view = tester.binding.renderViews.first;
  final layer = view.debugLayer! as OffsetLayer;
  final dpr = view.flutterView.devicePixelRatio;
  final image = await tester.runAsync(() => layer.toImage(Offset.zero & (view.size * dpr), pixelRatio: 1 / dpr));
  final bytes = await tester.runAsync(() => image!.toByteData(format: ui.ImageByteFormat.png));
  final dir = Directory('${Directory.current.path}/../docs/screenshots');
  dir.createSync(recursive: true);
  File('${dir.path}/$name.png').writeAsBytesSync(bytes!.buffer.asUint8List());
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('demo, playback, candidates, edits and export work against the engine', (tester) async {
    app.main();
    await tester.pump();
    final ctx = tester.element(find.byType(AppShell));
    final engine = ctx.read<EngineController>();
    final clock = ctx.read<TransportClock>();

    // The demo is generated automatically on first launch.
    await _until(tester, () => engine.plan != null && engine.busy == null);
    expect(engine.initError, isNull);
    final plan = engine.plan!;
    expect(plan.totalDuration, closeTo(100, 0.01));
    // The default single bridge: E(17,41) throughout, 6 s cycles.
    expect(
      plan.primary.cycles.every((c) => c.pulses == 17 && c.steps == 41 && (c.duration - 6).abs() < 1e-6),
      isTrue,
      reason: plan.primary.cycles.map((c) => '${c.pattern.describe()} ${c.duration.toStringAsFixed(4)}').join(', '),
    );
    await tester.pump(const Duration(milliseconds: 300));
    await _shot(tester, 'app_start');

    // Playback: the transport clock advances.
    if (engine.hasAudioDevice) {
      await engine.seek(19);
      await engine.play();
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 1500)));
      await tester.pump();
      expect(clock.value.seconds, greaterThan(19.5));
      await _shot(tester, 'app_playing_1');
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 1000)));
      await tester.pump();
      await _shot(tester, 'app_playing_2');
      await engine.pause();
    }

    // Candidates.
    await engine.generateCandidates();
    expect(engine.candidates.length, greaterThanOrEqualTo(3));
    await engine.selectCandidate(engine.candidates[1].id);
    await tester.pump();
    expect(engine.lastError, isNull);
    await _shot(tester, 'app_candidate_2');

    // A config edit recomposes the plan.
    await engine.setDemo(bpmA: 120, bpmB: 180);
    await _until(tester, () => engine.busy == null && engine.plan != null);
    expect(engine.plan!.freqB, closeTo(3.0, 1e-6)); // 180 BPM eighths ÷ 2

    // Every audition mix renders.
    for (final m in ['track_a', 'track_b', 'crossfade', 'primary', 'secondary', 'bridge', 'full', 'track_a_bridge', 'track_b_bridge']) {
      await engine.setMix(m);
      expect(engine.lastError, isNull, reason: m);
    }

    // Export.
    final dir = Directory.systemTemp.createTempSync('rb_app_export');
    final r = await engine.export(dir.path);
    expect((r['files'] as List).length, greaterThan(8));
    for (final f in [
      'Bridge_01_Primary.mid',
      'Bridge_01_Primary.wav',
      'Reference_Outgoing.mid',
      'Generated_Layer.wav',
      'bridge_manifest.json',
      'strudel/bridge.strudel.js',
      'klang/Bridge_Sequence.k',
    ]) {
      expect(File('${dir.path}/$f').existsSync(), isTrue, reason: f);
    }
    dir.deleteSync(recursive: true);
  });
}
