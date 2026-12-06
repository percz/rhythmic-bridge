// Ableton Live link and audio-input sampling, as reported by the engine's
// `live_status` command (engine/ffi/src/live.rs).

double _d(Object? v, [double d = 0]) => v is num ? v.toDouble() : d;
int _i(Object? v, [int d = 0]) => v is num ? v.toInt() : d;
bool _b(Object? v) => v == true;

class LiveClip {
  const LiveClip({
    required this.slot,
    required this.name,
    required this.filePath,
    required this.isAudio,
    required this.warping,
    required this.lengthBeats,
  });
  final int slot;
  final String name;
  final String? filePath;
  final bool isAudio;
  final bool warping;
  final double lengthBeats;

  factory LiveClip.fromJson(Map<String, dynamic> j) => LiveClip(
    slot: _i(j['slot'], -1),
    name: j['name']?.toString() ?? '',
    filePath: (j['file_path']?.toString() ?? '').isEmpty ? null : j['file_path'].toString(),
    isAudio: _b(j['is_audio']),
    warping: _b(j['warping']),
    lengthBeats: _d(j['length_beats']),
  );
}

class LiveTrack {
  const LiveTrack({
    required this.index,
    required this.name,
    required this.color,
    required this.clips,
    required this.playingSlot,
    required this.firedSlot,
    required this.meter,
    required this.playingPosition,
  });
  final int index;
  final String name;
  final int color;
  final List<LiveClip> clips;
  final int playingSlot;
  final int firedSlot;
  final double meter;
  final double playingPosition;

  bool get isPlaying => playingSlot >= 0;
  LiveClip? clipAt(int slot) {
    for (final c in clips) {
      if (c.slot == slot) return c;
    }
    return null;
  }

  LiveClip? get playingClip => isPlaying ? clipAt(playingSlot) : null;

  factory LiveTrack.fromJson(Map<String, dynamic> j) => LiveTrack(
    index: _i(j['index'], -1),
    name: j['name']?.toString() ?? '',
    color: _i(j['color']),
    clips: [for (final c in (j['clips'] as List? ?? const [])) LiveClip.fromJson((c as Map).cast<String, dynamic>())],
    playingSlot: _i(j['playing_slot'], -1),
    firedSlot: _i(j['fired_slot'], -1),
    meter: _d(j['meter']),
    playingPosition: _d(j['playing_position']),
  );
}

/// The Live set, as the Rhythmic Bridge Link device reports it.
class LiveSet {
  const LiveSet({
    required this.connected,
    required this.liveVersion,
    required this.tempo,
    required this.playing,
    required this.beat,
    required this.tracks,
    required this.listenPort,
    required this.problem,
    required this.devices,
    required this.recording,
  });

  /// Live tracks with a Rhythmic Bridge Link device (−1 = Master).
  final List<int> devices;
  final LiveRecording? recording;

  bool hasDeviceOn(int track) => devices.contains(track);
  final bool connected;
  final String liveVersion;
  final double tempo;
  final bool playing;
  final double beat;
  final List<LiveTrack> tracks;
  final int listenPort;
  final String? problem;

  LiveTrack? track(int index) {
    for (final t in tracks) {
      if (t.index == index) return t;
    }
    return null;
  }

  factory LiveSet.fromJson(Map<String, dynamic> j) {
    final song = (j['song'] as Map?)?.cast<String, dynamic>() ?? const {};
    return LiveSet(
      connected: _b(j['connected']),
      liveVersion: j['live_version']?.toString() ?? '',
      tempo: _d(song['tempo']),
      playing: _b(song['playing']),
      beat: _d(song['beat']),
      tracks: [for (final t in (j['tracks'] as List? ?? const [])) LiveTrack.fromJson((t as Map).cast<String, dynamic>())],
      listenPort: _i(j['listen_port']),
      problem: j['last_problem']?.toString(),
      devices: [for (final d in (j['devices'] as List? ?? const [])) _i((d as Map)['track'], -2)],
      recording: j['recording'] is Map ? LiveRecording.fromJson((j['recording'] as Map).cast<String, dynamic>()) : null,
    );
  }
}

/// A recording made by the device on a Live track.
class LiveRecording {
  const LiveRecording({required this.track, required this.seconds, required this.state, required this.elapsed});
  final int track;
  final double seconds;

  /// 'requested', 'recording', 'done' or 'unanswered'.
  final String state;
  final double elapsed;

  factory LiveRecording.fromJson(Map<String, dynamic> j) => LiveRecording(
    track: _i(j['track'], -2),
    seconds: _d(j['seconds'], 16),
    state: j['state']?.toString() ?? '',
    elapsed: _d(j['elapsed']),
  );
}

/// Track A being sampled, by either route.
class SampleProgress {
  const SampleProgress({required this.captured, required this.needed, required this.label, required this.direct, required this.waiting});
  final double captured;
  final double needed;
  final String label;

  /// Straight from the Live track (its device records it), not an audio input.
  final bool direct;

  /// Asked for, not yet started.
  final bool waiting;

  double get fraction => needed > 0 ? (captured / needed).clamp(0.0, 1.0) : 0;
}

/// The open audio input.
class CaptureInfo {
  const CaptureInfo({
    required this.device,
    required this.firstChannel,
    required this.deviceChannels,
    required this.peak,
    required this.error,
  });
  final String device;
  final int firstChannel;
  final int deviceChannels;
  final double peak;
  final bool error;

  factory CaptureInfo.fromJson(Map<String, dynamic> j) => CaptureInfo(
    device: j['device']?.toString() ?? '',
    firstChannel: _i(j['first_channel']),
    deviceChannels: _i(j['device_channels'], 2),
    peak: _d(j['peak']),
    error: _b(j['error']),
  );
}

/// A track being sampled from the input.
class SamplingInfo {
  const SamplingInfo({required this.track, required this.needed, required this.captured, required this.label, required this.ready});
  final String track;
  final double needed;
  final double captured;
  final String label;
  final bool ready;

  double get fraction => needed > 0 ? (captured / needed).clamp(0.0, 1.0) : 0;

  factory SamplingInfo.fromJson(Map<String, dynamic> j) => SamplingInfo(
    track: j['track']?.toString() ?? 'a',
    needed: _d(j['seconds_needed'], 16),
    captured: _d(j['seconds_captured']),
    label: j['label']?.toString() ?? '',
    ready: _b(j['ready']),
  );
}

class LiveStatus {
  const LiveStatus({this.link, this.capture, this.sampling});
  final LiveSet? link;
  final CaptureInfo? capture;
  final SamplingInfo? sampling;

  static const none = LiveStatus();

  factory LiveStatus.fromJson(Map<String, dynamic> j) => LiveStatus(
    link: j['link'] is Map ? LiveSet.fromJson((j['link'] as Map).cast<String, dynamic>()) : null,
    capture: j['capture'] is Map ? CaptureInfo.fromJson((j['capture'] as Map).cast<String, dynamic>()) : null,
    sampling: j['sampling'] is Map ? SamplingInfo.fromJson((j['sampling'] as Map).cast<String, dynamic>()) : null,
  );
}

class InputDevice {
  const InputDevice({required this.name, required this.channels, required this.isDefault});
  final String name;
  final int channels;
  final bool isDefault;

  factory InputDevice.fromJson(Map<String, dynamic> j) =>
      InputDevice(name: j['name']?.toString() ?? '', channels: _i(j['channels'], 2), isDefault: _b(j['is_default']));
}
