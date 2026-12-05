import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';

import 'rb_ffi.dart';

/// Snapshot of the engine transport, read from the audio callback's sample
/// counter. This is the only clock the visualisations use.
@immutable
class TransportState {
  const TransportState({required this.seconds, required this.playing, required this.duration});

  final double seconds;
  final bool playing;
  final double duration;

  static const idle = TransportState(seconds: 0, playing: false, duration: 0);

  @override
  bool operator ==(Object other) =>
      other is TransportState && other.seconds == seconds && other.playing == playing && other.duration == duration;

  @override
  int get hashCode => Object.hash(seconds, playing, duration);
}

/// Polls the engine's transport position once per frame (three cheap FFI
/// calls) and notifies only when something changed, so nothing repaints while
/// playback is stopped. Pause the ticker when the window is hidden.
class TransportClock extends ValueNotifier<TransportState> {
  TransportClock(this._engineAddress) : super(TransportState.idle);

  final int Function() _engineAddress;
  Ticker? _ticker;

  void attach(TickerProvider vsync) {
    _ticker ??= vsync.createTicker(_tick)..start();
  }

  /// Release the ticker (the widget that provided it is going away).
  void detach() {
    _ticker?.dispose();
    _ticker = null;
  }

  void setActive(bool active) {
    final t = _ticker;
    if (t == null) return;
    if (active && !t.isActive) {
      t.start();
    } else if (!active && t.isActive) {
      t.stop();
    }
  }

  void _tick(Duration _) {
    final addr = _engineAddress();
    if (addr == 0) return;
    final ffi = RbFfi.instance;
    final next = TransportState(
      seconds: ffi.transportSeconds(addr),
      playing: ffi.transportIsPlaying(addr),
      duration: ffi.transportDuration(addr),
    );
    if (next != value) value = next;
  }

  @override
  void dispose() {
    detach();
    super.dispose();
  }
}
