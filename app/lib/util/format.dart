/// `m:ss.mmm` for a time in seconds.
String formatTime(double s) {
  if (!s.isFinite || s < 0) s = 0;
  final m = s ~/ 60;
  final rest = s - m * 60;
  return '$m:${rest.toStringAsFixed(3).padLeft(6, '0')}';
}

String hz(double f) => '${f.toStringAsFixed(2)} Hz';

/// MIDI note number to a name such as A4.
String noteName(int midi) {
  const names = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
  final n = midi.clamp(0, 127);
  return '${names[n % 12]}${n ~/ 12 - 1}';
}
