import 'dart:async';
import 'dart:convert';
import 'dart:isolate';

import 'package:flutter/foundation.dart';

import '../model/models.dart';
import 'rb_ffi.dart';

class EngineException implements Exception {
  EngineException(this.message, [this.command]);
  final String message;
  final String? command;

  @override
  String toString() => command == null ? message : '$command: $message';
}

/// Owns the Rust engine handle and mirrors its state for the UI.
///
/// Every mutation goes through a JSON command (see engine/ffi/README.md).
/// Commands that can take longer than a frame run on a background isolate
/// (`Isolate.run`) so the interface stays responsive; the engine itself is
/// thread-safe. Job-style commands are polled until done.
class EngineController extends ChangeNotifier {
  int _engine = 0;

  /// Raw engine address, for the transport clock's per-frame reads.
  int get engineAddress => _engine;
  bool get isReady => _engine != 0;

  String? initError;
  String version = '';
  bool hasAudioDevice = false;
  int sampleRate = 48000;

  /// The full `TransitionConfig` as JSON (the engine is the source of truth;
  /// this copy is updated optimistically on edits).
  Map<String, dynamic> config = {};
  TransitionPlan? plan;
  Map<String, dynamic> planSummary = {};

  /// The eight LED / MIDI lanes of the plan (empty without a plan).
  List<LedLane> lanes = const [];

  /// MIDI output state from the engine: ports, virtual_port, port, channel, notes.
  Map<String, dynamic> midi = const {};
  AnalysisResult? analysisA;
  AnalysisResult? analysisB;
  TrackInfo trackA = TrackInfo.none;
  TrackInfo trackB = TrackInfo.none;
  List<List<double>> waveformA = const [];
  List<List<double>> waveformB = const [];
  List<Candidate> candidates = const [];
  String? selectedCandidateId;
  List<Relationship> relationships = const [];
  String mixMode = 'full';

  double demoBpmA = 120;
  double demoBpmB = 170;
  String demoMode = 'known';
  bool get isDemo => trackA.isDemo || trackB.isDemo;

  /// Description of the running long operation, or null when idle.
  String? busy;
  double jobProgress = 0;
  String? lastError;
  final List<String> log = [];

  /// Component currently being auditioned (clicks or filtered preview).
  String? auditioningComponent;

  Timer? _patchTimer;
  Map<String, dynamic> _pendingPatch = {};
  Future<void>? _patchInFlight;

  // ---------------------------------------------------------------------
  // Lifecycle
  // ---------------------------------------------------------------------

  Future<void> init() async {
    try {
      _engine = RbFfi.instance.engineNew();
      final v = await _call({'cmd': 'version'});
      version = v['version']?.toString() ?? '';
      hasAudioDevice = v['audio_device'] == true;
      sampleRate = (v['sample_rate'] as num?)?.toInt() ?? 48000;
      _logLine(
        'Engine ${version.isEmpty ? '' : 'v$version '}loaded from ${RbFfi.libraryPath}'
        '${hasAudioDevice ? '' : ' (no audio output device: playback disabled)'}',
      );
      await _refreshAll();
      // Demo mode is the starting point: generate the 120 → 170 BPM demo when
      // nothing is loaded yet.
      if (!trackA.loaded && !trackB.loaded) await setDemo();
    } catch (e) {
      initError = e.toString();
      _logLine('Engine failed to start: $e');
    }
    notifyListeners();
  }

  @override
  void dispose() {
    _patchTimer?.cancel();
    if (_engine != 0) {
      try {
        RbFfi.instance.command(_engine, '{"cmd":"stop"}');
        RbFfi.instance.engineFree(_engine);
      } catch (_) {}
      _engine = 0;
    }
    super.dispose();
  }

  // ---------------------------------------------------------------------
  // Command plumbing
  // ---------------------------------------------------------------------

  /// Runs a command and returns its `result`. Throws [EngineException].
  Future<dynamic> _call(Map<String, dynamic> req, {bool background = false}) async {
    if (_engine == 0) throw EngineException('engine not initialised', req['cmd']?.toString());
    final json = jsonEncode(req);
    final String res;
    if (background) {
      final addr = _engine;
      res = await Isolate.run(() => RbFfi.instance.command(addr, json));
    } else {
      res = RbFfi.instance.command(_engine, json);
    }
    final map = jsonDecode(res) as Map<String, dynamic>;
    if (map['ok'] != true) {
      throw EngineException(map['error']?.toString() ?? 'unknown engine error', req['cmd']?.toString());
    }
    if (map['warning'] != null) _logLine(map['warning'].toString());
    return map['result'];
  }

  /// Runs a possibly long command, polling `job_status` when the engine
  /// answers with a job id. Sets [busy] while running.
  Future<dynamic> _run(Map<String, dynamic> req, String label, {bool background = true}) async {
    busy = label;
    jobProgress = 0;
    lastError = null;
    notifyListeners();
    try {
      final result = await _call(req, background: background);
      if (result is Map && result['job'] != null) {
        final job = result['job'];
        while (true) {
          await Future<void>.delayed(const Duration(milliseconds: 80));
          final st = await _call({'cmd': 'job_status', 'job': job}) as Map<String, dynamic>;
          final p = (st['progress'] as num?)?.toDouble() ?? 0;
          if (p != jobProgress) {
            jobProgress = p;
            notifyListeners();
          }
          final state = st['state']?.toString();
          if (state == 'done') return st['result'];
          if (state == 'error') throw EngineException(st['message']?.toString() ?? 'job failed', req['cmd']?.toString());
        }
      }
      return result;
    } catch (e) {
      // Reported in the status bar; UI handlers never see an exception.
      lastError = e.toString();
      _logLine('Error: $e');
      return null;
    } finally {
      busy = null;
      notifyListeners();
    }
  }

  /// A plain command, for helpers such as the Live link (throws [EngineException]).
  Future<dynamic> command(Map<String, dynamic> req, {bool background = false}) => _call(req, background: background);

  /// A possibly long command shown in the status bar; null on failure.
  Future<dynamic> runJob(Map<String, dynamic> req, String label) => _run(req, label);

  /// Re-reads tracks, analyses, plan and candidates after a track changed.
  Future<void> refreshAll() => _refreshAll();

  void logLine(String s) {
    _logLine(s);
    notifyListeners();
  }

  void _logLine(String s) {
    log.add(s);
    if (log.length > 200) log.removeAt(0);
  }

  // ---------------------------------------------------------------------
  // State refresh
  // ---------------------------------------------------------------------

  Future<void> _refreshAll() async {
    await refreshConfig();
    await refreshTracks();
    await refreshAnalyses();
    await refreshPlan();
    await refreshCandidates();
    notifyListeners();
  }

  Future<void> refreshConfig() async {
    final c = await _call({'cmd': 'get_config'});
    if (c is Map<String, dynamic>) config = c;
  }

  Future<void> refreshTracks() async {
    for (final t in ['a', 'b']) {
      final info = await _call({'cmd': 'track_info', 'track': t});
      final ti = info is Map<String, dynamic> ? TrackInfo.fromJson(info) : TrackInfo.none;
      List<List<double>> wave = const [];
      if (ti.loaded) {
        final w = await _call({'cmd': 'waveform', 'track': t, 'bins': 600}, background: true);
        if (w is List) {
          wave = w.map((e) => (e as List).map((v) => (v as num).toDouble()).toList()).toList();
        }
      }
      if (t == 'a') {
        trackA = ti;
        waveformA = wave;
      } else {
        trackB = ti;
        waveformB = wave;
      }
    }
    notifyListeners();
  }

  Future<void> refreshAnalyses() async {
    for (final t in ['a', 'b']) {
      AnalysisResult? r;
      try {
        final a = await _call({'cmd': 'analysis', 'track': t}, background: true);
        if (a is Map<String, dynamic> && a.isNotEmpty) r = AnalysisResult.fromJson(a);
      } on EngineException {
        r = null; // not analysed yet
      }
      if (t == 'a') {
        analysisA = r;
      } else {
        analysisB = r;
      }
    }
    notifyListeners();
  }

  Future<void> refreshPlan() async {
    try {
      final p = await _call({'cmd': 'plan'}, background: true);
      plan = p is Map<String, dynamic> && p.isNotEmpty ? TransitionPlan.fromJson(p) : null;
      final s = await _call({'cmd': 'plan_summary'});
      planSummary = s is Map<String, dynamic> ? s : {};
      final l = await _call({'cmd': 'lanes'}, background: true);
      lanes = l is List ? [for (final x in l) LedLane.fromJson((x as Map).cast<String, dynamic>())] : const [];
    } on EngineException {
      plan = null;
      planSummary = {};
      lanes = const [];
    }
    notifyListeners();
  }

  // ---------------------------------------------------------------------
  // MIDI out
  // ---------------------------------------------------------------------

  /// Re-reads the MIDI ports and the output state.
  Future<void> refreshMidi() async {
    try {
      final m = await _call({'cmd': 'midi_status'}, background: true);
      midi = m is Map<String, dynamic> ? m : const {};
    } on EngineException catch (x) {
      _logLine('MIDI: $x');
    }
    notifyListeners();
  }

  /// Opens (`port` = a name) or closes (`port` = null) the MIDI output and
  /// sets the channel and lane notes. Only the keys given are changed.
  Future<void> setMidi(Map<String, dynamic> change) async {
    final m = await _run({'cmd': 'set_midi', ...change}, 'MIDI out');
    if (m is Map<String, dynamic>) {
      midi = m;
      notifyListeners();
    } else {
      await refreshMidi();
    }
  }

  Future<void> refreshCandidates() async {
    try {
      final c = await _call({'cmd': 'candidates'});
      candidates = c is List ? c.map((e) => Candidate.fromJson(e as Map<String, dynamic>)).toList() : const [];
    } on EngineException {
      candidates = const [];
    }
    try {
      final r = await _call({'cmd': 'relationships'});
      relationships = r is List ? r.map((e) => Relationship.fromJson(e as Map<String, dynamic>)).toList() : const [];
    } on EngineException {
      relationships = const [];
    }
    notifyListeners();
  }

  // ---------------------------------------------------------------------
  // Sources and analysis
  // ---------------------------------------------------------------------

  Future<void> setDemo({double? bpmA, double? bpmB, String? mode, double seconds = 32}) async {
    demoBpmA = bpmA ?? demoBpmA;
    demoBpmB = bpmB ?? demoBpmB;
    demoMode = mode ?? demoMode;
    final ok = await _run({
      'cmd': 'set_demo',
      'bpm_a': demoBpmA,
      'bpm_b': demoBpmB,
      'seconds': seconds,
      'mode': demoMode,
    }, 'Generating demo tracks (${demoBpmA.round()} → ${demoBpmB.round()} BPM, $demoMode analysis)');
    if (ok == null) return;
    _logLine('Demo set: ${demoBpmA.round()} → ${demoBpmB.round()} BPM, analysis mode "$demoMode"');
    await _refreshAll();
  }

  Future<void> loadTrack(String track, String path) async {
    if (await _run({'cmd': 'load_track', 'track': track, 'path': path}, 'Loading ${track.toUpperCase()}: $path') == null) return;
    _logLine('Loaded Track ${track.toUpperCase()} from $path');
    await _refreshAll();
  }

  Future<void> analyze(String track, {List<double>? region, String? mode}) async {
    final req = <String, dynamic>{'cmd': 'analyze', 'track': track};
    if (region != null) req['region'] = region;
    if (mode != null) req['mode'] = mode;
    if (await _run(req, 'Analysing Track ${track.toUpperCase()}') == null) return;
    await refreshAnalyses();
    await refreshPlan();
    await refreshCandidates();
  }

  Future<void> generateCandidates() async {
    final r = await _run({'cmd': 'generate_candidates'}, 'Generating candidates');
    if (r == null) return;
    if (r is List) candidates = r.map((e) => Candidate.fromJson(e as Map<String, dynamic>)).toList();
    await refreshCandidates();
    _logLine('${candidates.length} candidates generated');
  }

  Future<void> selectCandidate(String id) async {
    if (await _run({'cmd': 'select_candidate', 'id': id}, 'Composing candidate') == null) return;
    selectedCandidateId = id;
    await refreshConfig();
    await refreshPlan();
    notifyListeners();
  }

  // ---------------------------------------------------------------------
  // Configuration edits
  // ---------------------------------------------------------------------

  /// Applies a partial config (deep-merged by the engine). Edits are merged
  /// into the local copy at once and sent after a short debounce so sliders
  /// stay smooth; the plan refreshes when the engine has recomposed.
  void patchConfig(Map<String, dynamic> patch) {
    config = deepMerge(config, patch);
    _pendingPatch = deepMerge(_pendingPatch, patch);
    selectedCandidateId = null;
    notifyListeners();
    _patchTimer?.cancel();
    _patchTimer = Timer(const Duration(milliseconds: 60), _flushPatch);
  }

  /// Live performance: applies [patch] at once (no debounce), so the engine
  /// recomposes, re-renders and swaps the playing mix as soon as it can.
  Future<void> liveAction(Map<String, dynamic> patch, String note) async {
    _logLine(note);
    config = deepMerge(config, patch);
    _pendingPatch = deepMerge(_pendingPatch, patch);
    selectedCandidateId = null;
    notifyListeners();
    _patchTimer?.cancel();
    await _flushPatch();
  }

  /// Shows [message] in the status bar.
  void report(String message) {
    lastError = message;
    _logLine(message);
    notifyListeners();
  }

  /// Convenience for a single nested value.
  void setConfigValue(List<String> path, dynamic value) => patchConfig(pathPatch(path, value));

  Future<void> _flushPatch() async {
    if (_pendingPatch.isEmpty) return;
    if (_patchInFlight != null) {
      // Coalesce: send after the current one finishes.
      _patchTimer = Timer(const Duration(milliseconds: 60), _flushPatch);
      return;
    }
    final patch = _pendingPatch;
    _pendingPatch = {};
    final fut = _applyPatch(patch);
    _patchInFlight = fut;
    try {
      await fut;
    } finally {
      _patchInFlight = null;
    }
  }

  Future<void> _applyPatch(Map<String, dynamic> patch) async {
    try {
      lastError = null;
      final summary = await _call({'cmd': 'set_config', 'config': patch}, background: true);
      if (summary is Map<String, dynamic>) planSummary = summary;
      await refreshConfig();
      await refreshPlan();
    } catch (e) {
      lastError = e.toString();
      _logLine('Config rejected: $e');
      try {
        await refreshConfig();
      } on EngineException {
        // Nothing more to restore without an engine.
      }
      notifyListeners();
    }
  }

  /// Replaces the whole config (used by candidate editing / presets).
  Future<void> setConfig(Map<String, dynamic> full) async {
    config = full;
    notifyListeners();
    await _applyPatch(full);
  }

  // ---------------------------------------------------------------------
  // Playback
  // ---------------------------------------------------------------------

  Future<void> setMix(String mode) async {
    mixMode = mode;
    notifyListeners();
    await _run({'cmd': 'render', 'mix': mode}, 'Rendering ${mode.replaceAll('_', ' ')} mix');
  }

  Future<void> play() => _transport('play');
  Future<void> pause() => _transport('pause');
  Future<void> stop() => _transport('stop');
  Future<void> seek(double seconds) => _transport('seek', {'seconds': seconds});
  Future<void> setLoop(bool enabled, double start, double end) => _transport('set_loop', {'enabled': enabled, 'start': start, 'end': end});
  Future<void> setGainDb(double db) => _transport('set_gain', {'db': db});

  Future<void> _transport(String cmd, [Map<String, dynamic> extra = const {}]) async {
    try {
      await _call({'cmd': cmd, ...extra});
    } catch (e) {
      lastError = e.toString();
      _logLine('Transport: $e');
      notifyListeners();
    }
  }

  Future<Map<String, dynamic>> transport() async {
    final t = await _call({'cmd': 'transport'});
    return t is Map<String, dynamic> ? t : {};
  }

  Future<void> auditionComponent(String track, String componentId, {String mode = 'click', double seconds = 8}) async {
    await _run({
      'cmd': 'audition_component',
      'track': track,
      'component_id': componentId,
      'mode': mode,
      'seconds': seconds,
    }, 'Preparing ${mode == 'click' ? 'click' : 'filtered'} preview');
    auditioningComponent = componentId;
    notifyListeners();
    await play();
  }

  Future<void> stopAudition() async {
    if (auditioningComponent == null) return;
    auditioningComponent = null;
    await _run({'cmd': 'stop_audition'}, 'Restoring mix');
  }

  // ---------------------------------------------------------------------
  // Export
  // ---------------------------------------------------------------------

  Future<Map<String, dynamic>> export(String dir, {Map<String, dynamic>? exportConfig, bool includeAudition = false}) async {
    final r = await _run({
      'cmd': 'export',
      'dir': dir,
      'config': ?exportConfig,
      'include_audition_mix': includeAudition,
    }, 'Exporting to $dir');
    final map = r is Map<String, dynamic> ? r : <String, dynamic>{};
    final files = map['files'];
    _logLine('Exported ${files is List ? files.length : 0} files to $dir');
    return map;
  }

  Future<List<String>> cleanCaches() async {
    final r = await _run({'cmd': 'clean_caches'}, 'Cleaning caches');
    return r is List ? r.map((e) => e.toString()).toList() : const [];
  }

  Future<List<Map<String, dynamic>>> demoPresets() async {
    final r = await _call({'cmd': 'demo_presets'});
    return r is List ? r.map((e) => Map<String, dynamic>.from(e as Map)).toList() : const [];
  }
}
