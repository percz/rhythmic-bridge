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

  /// What is being sampled for Track A now, by either route: straight from
  /// the Live track (its Rhythmic Bridge Link device records it), or from the
  /// audio input.
  SampleProgress? get progress {
    final rec = link?.recording;
    final label = _recLabel;
    if (label != null && rec != null && (rec.state == 'requested' || rec.state == 'recording' || rec.state == 'done')) {
      return SampleProgress(
        captured: rec.elapsed.clamp(0, rec.seconds).toDouble(),
        needed: rec.seconds,
        label: label,
        direct: true,
        waiting: rec.state == 'requested',
      );
    }
    final sm = status.sampling;
    if (sm != null && sm.track == 'a') {
      return SampleProgress(captured: sm.captured, needed: sm.needed, label: sm.label, direct: false, waiting: false);
    }
    return null;
  }

  /// Track A's Live track has a Rhythmic Bridge Link device, so it is
  /// recorded directly.
  bool get aDirect {
    final t = aLiveTrack;
    return t != null && (link?.hasDeviceOn(t.index) ?? false);
  }

  /// Label of the direct recording in progress (null = none).
  String? _recLabel;

  Future<void> _sampleLogic() async {
    if (_finishing) return;
    final rec = link?.recording;
    if (_recLabel != null && rec != null) {
      if (rec.state == 'done') {
        await _finishDirect();
        return;
      }
      if (rec.state == 'unanswered') {
        error = 'The Rhythmic Bridge Link device on that Live track did not answer';
        await cancelSampling();
        return;
      }
    }
    final sm = status.sampling;
    if (sm != null && sm.track == 'a' && sm.ready) {
      await _finish(early: false);
      return;
    }
    final t = aLiveTrack;
    final key = t != null && t.isPlaying ? '${t.index}:${t.playingSlot}' : null;
    if (progress != null) {
      // The clip changed while sampling: start again on the new one.
      if (key != null && key != _sampledKey) await _start(t!, key);
      return;
    }
    if (autoSample && key != null && key != _sampledKey) await _start(t!, key);
  }

  Future<void> _start(LiveTrack t, String key) async {
    _sampledKey = key;
    final direct = link?.hasDeviceOn(t.index) ?? false;
    if (!direct && status.capture == null) {
      error = 'To sample ${t.name}, add the Rhythmic Bridge Link device to its track in Live (or choose an input in Setup)';
      return;
    }
    if (progress != null) await cancelSampling();
    final label = _label(t);
    try {
      final Object? r;
      if (direct) {
        r = await engine.command({'cmd': 'live_record', 'track': 'a', 'track_index': t.index, 'seconds': sampleSeconds, 'label': label});
        _recLabel = label;
      } else {
        r = await engine.command({'cmd': 'sample_start', 'track': 'a', 'seconds': sampleSeconds, 'label': label});
      }
      if (r is Map) status = LiveStatus.fromJson(r.cast<String, dynamic>());
      error = null;
      engine.logLine('Sampling Track A ${direct ? 'straight from Live' : 'from the audio input'}: $label');
    } on EngineException catch (e) {
      error = e.message;
    }
  }

  /// Audio-input route: take the sample as Track A.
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

  /// Direct route: read the device's recording as Track A.
  Future<void> _finishDirect() async {
    _finishing = true;
    final label = _recLabel;
    _recLabel = null;
    try {
      final r = await engine.runJob({'cmd': 'live_record_finish'}, 'Analysing the recording of Track A');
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
    if (t != null) {
      await _start(t, '${t.index}:${t.playingSlot}');
    } else {
      try {
        if (progress != null) await cancelSampling();
        await engine.command({'cmd': 'sample_start', 'track': 'a', 'seconds': sampleSeconds, 'label': 'Live input'});
        _sampledKey = 'manual';
      } on EngineException catch (e) {
        error = e.message;
      }
    }
    notifyListeners();
  }

  /// Use what has been sampled so far (at least 4 s).
  Future<void> useSampleNow() async {
    if (_recLabel != null) {
      try {
        // The device stops, closes the file and reports it done.
        await engine.command({'cmd': 'live_record_stop'});
      } on EngineException catch (e) {
        error = e.message;
      }
      notifyListeners();
      return;
    }
    await _finish(early: true);
  }

  Future<void> cancelSampling() async {
    try {
      if (_recLabel != null) await engine.command({'cmd': 'live_record_cancel'});
      if (status.sampling != null) await engine.command({'cmd': 'sample_cancel'});
    } on EngineException catch (e) {
      error = e.message;
    }
    _recLabel = null;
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

  /// Write the Max for Live device into Live's User Library; the files written.
  Future<List<String>?> installDevice() async {
    try {
      final r = await engine.command({'cmd': 'live_install_device'});
      final files = r is Map && r['files'] is List ? [for (final f in r['files'] as List) f.toString()] : <String>[];
      engine.logLine('Wrote the Rhythmic Bridge Link device: ${files.join(', ')}');
      return files;
    } on EngineException catch (e) {
      error = e.message;
      notifyListeners();
      return null;
    }
  }
}
