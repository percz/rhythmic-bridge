import 'dart:async';

import 'package:flutter/foundation.dart';

import '../model/live.dart';
import 'engine.dart';

/// The optional link to Ableton Live, for the "Live" tabs of the Track A
/// and Track B panels.
///
/// * Track A is sampled: while its Live track plays, the engine records it
///   from an audio input (a loopback device Live sends the track to). The
///   panel shows SAMPLING until [sampleSeconds] are in, then the recording
///   becomes Track A and is analysed.
/// * Track B is the next track: choosing one of Live's clips loads its audio
///   file (read only) and analyses it, and it can be launched in Live.
///
/// Nothing runs until a Live tab is first opened ([activate]).
class LiveController extends ChangeNotifier {
  LiveController(this.engine);

  final EngineController engine;

  /// Which tab each panel shows: 'live' or 'load'.
  final Map<String, String> tab = {'a': 'load', 'b': 'load'};

  LiveStatus status = LiveStatus.none;
  List<InputDevice> inputs = const [];
  String? error;

  /// Track A's Live track; null = whichever track is playing (the loudest).
  int? aTrack;

  /// Track B's clip in Live: (track index, slot).
  (int, int)? bClip;

  /// Seconds of Track A to record before analysing.
  double sampleSeconds = 16;

  /// Start sampling by itself when Track A's clip starts playing.
  bool autoSample = true;

  /// "track:slot" of the clip sampled (or being sampled) last, so a clip that
  /// keeps playing is sampled once.
  String? _sampledKey;
  String? lastSampledLabel;
  bool _finishing = false;
  Timer? _timer;
  bool _active = false;

  LiveSet? get link => status.link;
  bool get connected => link?.connected == true;

  void setTab(String track, String t) {
    tab[track] = t;
    if (t == 'live') activate();
    notifyListeners();
  }

  /// Starts the link (listening on localhost) and polling.
  Future<void> activate() async {
    if (_active) return;
    _active = true;
    try {
      await engine.command({'cmd': 'live_start'});
      error = null;
    } on EngineException catch (e) {
      error = e.message;
    }
    await refreshInputs();
    _timer = Timer.periodic(const Duration(milliseconds: 250), (_) => _poll());
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> refreshInputs() async {
    try {
      final r = await engine.command({'cmd': 'audio_inputs'}, background: true);
      inputs = r is List ? [for (final d in r) InputDevice.fromJson((d as Map).cast<String, dynamic>())] : const [];
    } on EngineException catch (e) {
      error = e.message;
    }
    notifyListeners();
  }

  /// The Live track Track A follows now.
  LiveTrack? get aLiveTrack {
    final l = link;
    if (l == null) return null;
    if (aTrack != null) return l.track(aTrack!);
    LiveTrack? best;
    for (final t in l.tracks) {
      if (!t.isPlaying || (bClip != null && t.index == bClip!.$1)) continue;
      if (best == null || t.meter > best.meter) best = t;
    }
    return best;
  }

  LiveClip? get bLiveClip {
    final b = bClip;
    return b == null ? null : link?.track(b.$1)?.clipAt(b.$2);
  }

  Future<void> _poll() async {
    try {
      final r = await engine.command({'cmd': 'live_status'});
      if (r is Map) status = LiveStatus.fromJson(r.cast<String, dynamic>());
    } on EngineException catch (e) {
      error = e.message;
    }
    await _sampleLogic();
    notifyListeners();
  }

  String _label(LiveTrack t) {
    final c = t.playingClip;
    return c == null || c.name.isEmpty ? t.name : '${t.name} · ${c.name}';
  }

  Future<void> _sampleLogic() async {
    if (status.capture == null || _finishing) return;
    final sm = status.sampling;
    if (sm != null && sm.track == 'a' && sm.ready) {
      await _finish(early: false);
      return;
    }
    final t = aLiveTrack;
    final key = t != null && t.isPlaying ? '${t.index}:${t.playingSlot}' : null;
    if (sm != null && sm.track == 'a') {
      // The clip changed while sampling: start again on the new one.
      if (key != null && key != _sampledKey) await _start(t!, key);
      return;
    }
    if (autoSample && key != null && key != _sampledKey) await _start(t!, key);
  }

  Future<void> _start(LiveTrack t, String key) async {
    try {
      final r = await engine.command({'cmd': 'sample_start', 'track': 'a', 'seconds': sampleSeconds, 'label': _label(t)});
      if (r is Map) status = LiveStatus.fromJson(r.cast<String, dynamic>());
      _sampledKey = key;
      error = null;
      engine.logLine('Sampling Track A from Live: ${_label(t)}');
    } on EngineException catch (e) {
      error = e.message;
    }
  }

  Future<void> _finish({required bool early}) async {
    _finishing = true;
    final label = status.sampling?.label;
    try {
      final r = await engine.runJob({'cmd': 'sample_finish', 'track': 'a', 'early': early}, 'Analysing the sample of Track A');
      if (r != null) {
        lastSampledLabel = label;
        await engine.refreshAll();
      }
    } finally {
      _finishing = false;
    }
  }

  /// Sample Track A's Live track again from now, whether or not it is playing.
  Future<void> sampleNow() async {
    final t = aLiveTrack;
    final key = t == null ? 'manual' : '${t.index}:${t.playingSlot}';
    if (t != null) {
      await _start(t, key);
    } else {
      try {
        await engine.command({'cmd': 'sample_start', 'track': 'a', 'seconds': sampleSeconds, 'label': 'Live input'});
        _sampledKey = key;
      } on EngineException catch (e) {
        error = e.message;
      }
    }
    notifyListeners();
  }

  /// Use what has been sampled so far (at least 4 s).
  Future<void> useSampleNow() => _finish(early: true);

  Future<void> cancelSampling() async {
    try {
      await engine.command({'cmd': 'sample_cancel'});
    } on EngineException catch (e) {
      error = e.message;
    }
    notifyListeners();
  }

  void setATrack(int? index) {
    aTrack = index;
    _sampledKey = null;
    notifyListeners();
  }

  void setSampleSeconds(double s) {
    sampleSeconds = s;
    notifyListeners();
  }

  void setAutoSample(bool b) {
    autoSample = b;
    notifyListeners();
  }

  /// Open an input device (`null` = the system default) from `firstChannel` (0-based).
  Future<void> openInput(String? device, int firstChannel) async {
    try {
      final r = await engine.command({'cmd': 'capture_open', 'device': device, 'first_channel': firstChannel}, background: true);
      if (r is Map) status = LiveStatus.fromJson(r.cast<String, dynamic>());
      _sampledKey = null;
      error = null;
    } on EngineException catch (e) {
      error = e.message;
    }
    notifyListeners();
  }

  Future<void> closeInput() async {
    try {
      await engine.command({'cmd': 'capture_close'});
    } on EngineException catch (e) {
      error = e.message;
    }
    notifyListeners();
  }

  /// Load a Live clip's file as `track` (read only) and analyse it.
  Future<void> useClipFile(String track, LiveTrack t, LiveClip c) async {
    final path = c.filePath;
    if (path == null) {
      error = '${c.name}: no audio file (MIDI clip?)';
      notifyListeners();
      return;
    }
    if (track == 'b') bClip = (t.index, c.slot);
    notifyListeners();
    await engine.loadTrack(track, path);
    if (engine.lastError == null) await engine.analyze(track);
  }

  /// Launch Track B's clip in Live (at Live's launch quantisation).
  Future<void> launchB() async {
    final b = bClip;
    if (b == null) return;
    try {
      await engine.command({'cmd': 'live_fire', 'track_index': b.$1, 'slot': b.$2});
      engine.logLine('Launched Track B in Live');
    } on EngineException catch (e) {
      error = e.message;
      notifyListeners();
    }
  }

  /// Write the Max for Live device into Live's User Library.
  Future<String?> installDevice() async {
    try {
      final r = await engine.command({'cmd': 'live_install_device'});
      final dir = r is Map ? r['dir']?.toString() : null;
      engine.logLine('Wrote the Rhythmic Bridge Link device to $dir');
      return dir;
    } on EngineException catch (e) {
      error = e.message;
      notifyListeners();
      return null;
    }
  }
}
