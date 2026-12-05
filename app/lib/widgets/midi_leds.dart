import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../engine/engine.dart';
import '../engine/transport_clock.dart';
import '../model/models.dart';
import '../painters/led_painter.dart';
import '../theme.dart';
import '../util/format.dart';
import 'controls_fields.dart';

/// LED colours: bridge, Track A reference, Track B reference, then the
/// derived Euclidean lanes.
const ledColors = [
  RbColors.primary,
  RbColors.trackA,
  RbColors.trackB,
  RbColors.secondary,
  Color(0xFFF472B6),
  Color(0xFF4ADE80),
  Color(0xFFFB923C),
  Color(0xFFE879F9),
];

/// The eight LEDs and the MIDI output settings. The LEDs always follow the
/// transport (they blink whether or not a MIDI port is open); each lit LED is
/// a real hit of its lane at the current audition time.
class MidiLedsSection extends StatefulWidget {
  const MidiLedsSection({super.key});

  @override
  State<MidiLedsSection> createState() => _MidiLedsSectionState();
}

class _MidiLedsSectionState extends State<MidiLedsSection> {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) context.read<EngineController>().refreshMidi();
    });
  }

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    final small = Theme.of(context).textTheme.bodySmall;
    final m = e.midi;
    final ports = (m['ports'] as List? ?? const []).map((x) => x.toString()).toList();
    final virtualPort = m['virtual_port']?.toString();
    final open = m['port']?.toString();
    final channel = (m['channel'] as num?)?.toInt() ?? 10;
    final notes = [for (final n in (m['notes'] as List? ?? const [36, 38, 42, 46, 39, 37, 49, 51])) (n as num).toInt()];

    return ListView(
      children: [
        LedBank(lanes: e.lanes, notes: notes, onNote: (i, n) => e.setMidi({'notes': [for (var k = 0; k < notes.length; k++) k == i ? n : notes[k]]})),
        const SizedBox(height: 6),
        Row(
          children: [
            Expanded(
              child: DropField<String>(
                label: 'MIDI out',
                value: open ?? '',
                items: [
                  ('', 'Off (LEDs only)'),
                  if (virtualPort != null) (virtualPort, '$virtualPort (virtual port)'),
                  for (final p in ports)
                    if (p != virtualPort) (p, p),
                ],
                onChanged: (p) => e.setMidi({'port': p.isEmpty ? null : p}),
              ),
            ),
            IconButton(
              tooltip: 'Rescan MIDI ports',
              visualDensity: VisualDensity.compact,
              iconSize: 16,
              onPressed: e.refreshMidi,
              icon: const Icon(Icons.refresh),
            ),
          ],
        ),
        StepperField(label: 'Channel', value: channel, min: 1, max: 16, onChanged: (c) => e.setMidi({'channel': c})),
        Text(
          open == null
              ? 'MIDI is off: the LEDs still show every lane. Choose an output to send the lanes as notes.'
              : 'Sending the 8 lanes on channel $channel to "$open", locked to playback. Tap a note under an LED to change it.',
          style: small,
        ),
      ],
    );
  }
}

/// A row of eight LEDs with their lane labels and MIDI notes.
class LedBank extends StatelessWidget {
  const LedBank({super.key, required this.lanes, required this.notes, required this.onNote});
  final List<LedLane> lanes;
  final List<int> notes;
  final void Function(int lane, int note) onNote;

  @override
  Widget build(BuildContext context) {
    final glow = !MediaQuery.of(context).disableAnimations;
    final clock = context.read<TransportClock>();
    const style = TextStyle(fontSize: 9, color: RbColors.textDim);
    return Row(
      children: [
        for (var i = 0; i < 8; i++)
          Expanded(
            child: Builder(
              builder: (context) {
                final lane = i < lanes.length ? lanes[i] : null;
                final color = ledColors[i];
                final note = i < notes.length ? notes[i] : 0;
                return Tooltip(
                  message: lane == null
                      ? 'Lane ${i + 1}: empty'
                      : '${lane.label}${lane.pulses != null && lane.steps != null ? ' · E(${lane.pulses},${lane.steps}) rot ${lane.rotation ?? 0}' : ''} · ${lane.times.length} hits',
                  child: Column(
                    children: [
                      SizedBox(
                        height: 34,
                        child: RepaintBoundary(
                          child: ValueListenableBuilder<TransportState>(
                            valueListenable: clock,
                            builder: (_, t, _) => CustomPaint(
                              size: Size.infinite,
                              painter: LedPainter(
                                color: color,
                                velocity: lane == null || (!t.playing && t.seconds <= 0) ? 0 : lane.litAt(t.seconds),
                                glow: glow,
                              ),
                            ),
                          ),
                        ),
                      ),
                      Text('${i + 1}', style: style.copyWith(color: color, fontWeight: FontWeight.w600)),
                      Text(_short(lane), style: style, overflow: TextOverflow.ellipsis),
                      InkWell(
                        onTap: () => _editNote(context, i, note),
                        child: Text('$note ${noteName(note)}', style: style.copyWith(color: RbColors.text)),
                      ),
                    ],
                  ),
                );
              },
            ),
          ),
      ],
    );
  }

  static String _short(LedLane? l) {
    if (l == null) return '—';
    return switch (l.index) {
      1 => 'Bridge',
      2 => 'Ref A',
      3 => 'Ref B',
      _ => l.label,
    };
  }

  Future<void> _editNote(BuildContext context, int lane, int note) async {
    var value = note;
    final r = await showDialog<int>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, set) => AlertDialog(
          title: Text('Lane ${lane + 1} MIDI note', style: const TextStyle(fontSize: 14)),
          content: SizedBox(
            width: 260,
            child: StepperField(label: 'Note', value: value, min: 0, max: 127, suffix: noteName(value), onChanged: (n) => set(() => value = n)),
          ),
          actions: [
            TextButton(onPressed: () => Navigator.pop(ctx), child: const Text('Cancel')),
            TextButton(onPressed: () => Navigator.pop(ctx, value), child: const Text('OK')),
          ],
        ),
      ),
    );
    if (r != null && r != note) onNote(lane, r);
  }
}
