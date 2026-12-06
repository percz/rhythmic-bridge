import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';

import '../engine/engine.dart';
import '../engine/transport_clock.dart';
import '../model/models.dart';
import '../theme.dart';
import '../util/format.dart';
import '../util/live_actions.dart';

const _mixes = <(String, String)>[
  ('track_a', 'Track A'),
  ('track_b', 'Track B'),
  ('crossfade', 'Crossfade'),
  ('primary', 'Bridge alone'),
  ('secondary', 'Counter alone'),
  ('bridge', 'Generated layer'),
  ('full', 'Full transition'),
  ('track_a_bridge', 'Track A + bridge'),
  ('track_b_bridge', 'Track B + bridge'),
];

const _presets = <(double, double)>[(120, 95), (120, 145), (120, 170), (120, 180), (120, 200)];

/// Top bar: transport, position, the live performance buttons, mix mode,
/// preview volume and the synthetic demo controls. Everything that moves is driven by the
/// engine's transport clock.
class TransportBar extends StatefulWidget {
  const TransportBar({super.key});

  @override
  State<TransportBar> createState() => _TransportBarState();
}

class _TransportBarState extends State<TransportBar> {
  bool _loop = false;
  double _gainDb = 0;
  double? _dragSeek;
  late final TextEditingController _bpmA = TextEditingController();
  late final TextEditingController _bpmB = TextEditingController();

  @override
  void dispose() {
    _bpmA.dispose();
    _bpmB.dispose();
    super.dispose();
  }

  void _togglePlay(EngineController e, bool playing) => playing ? e.pause() : e.play();

  Future<void> _commitBpm(EngineController e) async {
    final a = double.tryParse(_bpmA.text);
    final b = double.tryParse(_bpmB.text);
    if (a == null || b == null || a < 40 || a > 260 || b < 40 || b > 260) return;
    if (e.isDemo || !e.trackA.loaded) {
      await e.setDemo(bpmA: a, bpmB: b);
    } else {
      e.patchConfig({'bpm_a': a, 'bpm_b': b});
    }
  }

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    final clock = context.read<TransportClock>();
    final plan = e.plan;
    if (_bpmA.text.isEmpty) _bpmA.text = e.demoBpmA.toStringAsFixed(0);
    if (_bpmB.text.isEmpty) _bpmB.text = e.demoBpmB.toStringAsFixed(0);
    final ts = plan?.transitionStart ?? 8;
    final dur = ((plan?.config['timeline'] as Map?)?['duration'] as num?)?.toDouble() ?? 16;

    return CallbackShortcuts(
      bindings: {const SingleActivator(LogicalKeyboardKey.space): () => _togglePlay(e, clock.value.playing)},
      child: Focus(
        autofocus: true,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 10),
          decoration: const BoxDecoration(
            color: RbColors.panel,
            border: Border(bottom: BorderSide(color: RbColors.border)),
          ),
          child: Row(
            children: [
              ValueListenableBuilder<TransportState>(
                valueListenable: clock,
                builder: (_, t, _) => IconButton(
                  tooltip: t.playing ? 'Pause (space)' : 'Play (space)',
                  icon: Icon(t.playing ? Icons.pause : Icons.play_arrow),
                  onPressed: plan == null ? null : () => _togglePlay(e, t.playing),
                ),
              ),
              IconButton(
                visualDensity: VisualDensity.compact,
                tooltip: 'Stop',
                icon: const Icon(Icons.stop),
                onPressed: plan == null ? null : e.stop,
              ),
              IconButton(
                tooltip: _loop ? 'Loop the transition (on)' : 'Loop the transition',
                icon: Icon(Icons.repeat, color: _loop ? RbColors.primary : null),
                onPressed: plan == null
                    ? null
                    : () {
                        setState(() => _loop = !_loop);
                        e.setLoop(_loop, ts, ts + dur);
                      },
              ),
              const SizedBox(width: 8),
              Expanded(
                child: _Position(
                  plan: plan,
                  dragSeek: _dragSeek,
                  onDrag: (v) => setState(() => _dragSeek = v),
                  onSeek: (v) {
                    setState(() => _dragSeek = null);
                    e.seek(v);
                  },
                ),
              ),
              const SizedBox(width: 10),
              _LiveButtons(e: e),
              const SizedBox(width: 6),
              DropdownButton<String>(
                value: e.mixMode,
                isDense: true,
                underline: const SizedBox(),
                style: const TextStyle(fontSize: 12, color: RbColors.text),
                items: [for (final (k, l) in _mixes) DropdownMenuItem(value: k, child: Text(l))],
                onChanged: plan == null ? null : (v) => v == null ? null : e.setMix(v),
              ),
              const SizedBox(width: 8),
              const Icon(Icons.volume_up, size: 16, color: RbColors.textDim),
              SizedBox(
                width: 64,
                child: Slider(value: _gainDb, min: -40, max: 6, onChanged: (v) => setState(() => _gainDb = v), onChangeEnd: e.setGainDb),
              ),
              SizedBox(width: 40, child: Text('${_gainDb.toStringAsFixed(0)} dB', style: Theme.of(context).textTheme.bodySmall)),
              _DemoControls(bpmA: _bpmA, bpmB: _bpmB, onCommit: () => _commitBpm(e)),
              const SizedBox(width: 12),
              if (e.busy != null) const SizedBox(width: 14, height: 14, child: CircularProgressIndicator(strokeWidth: 2)),
            ],
          ),
        ),
      ),
    );
  }
}

class _Position extends StatelessWidget {
  const _Position({required this.plan, required this.dragSeek, required this.onDrag, required this.onSeek});
  final TransitionPlan? plan;
  final double? dragSeek;
  final ValueChanged<double> onDrag;
  final ValueChanged<double> onSeek;

  @override
  Widget build(BuildContext context) {
    final clock = context.read<TransportClock>();
    return ValueListenableBuilder<TransportState>(
      valueListenable: clock,
      builder: (context, t, _) {
        final total = (plan?.totalDuration ?? 0) > 0 ? plan!.totalDuration : (t.duration > 0 ? t.duration : 1.0);
        final pos = (dragSeek ?? t.seconds).clamp(0.0, total);
        return Row(
          children: [
            Text(
              '${formatTime(pos)} / ${formatTime(plan?.totalDuration ?? t.duration)}',
              style: const TextStyle(fontSize: 12, fontFeatures: [FontFeature.tabularFigures()]),
            ),
            Expanded(
              child: Slider(
                value: pos.toDouble(),
                max: total.toDouble(),
                onChanged: plan == null ? null : onDrag,
                onChangeEnd: plan == null ? null : onSeek,
              ),
            ),
          ],
        );
      },
    );
  }
}

/// Live performance buttons: each moves its event to the playhead. The
/// engine recomposes and swaps the playing mix in place.
class _LiveButtons extends StatefulWidget {
  const _LiveButtons({required this.e});
  final EngineController e;

  @override
  State<_LiveButtons> createState() => _LiveButtonsState();
}

class _LiveButtonsState extends State<_LiveButtons> {
  /// Track B start was pressed: show the countdown to its launch.
  bool _armedB = false;

  EngineController get e => widget.e;

  void _apply(LiveAction a) {
    if (a.refused) {
      e.report(a.note);
    } else {
      e.liveAction(a.patch, a.note);
    }
  }

  Widget _button(String label, String tip, Color color, VoidCallback? onPressed, {double? width}) => Padding(
    padding: const EdgeInsets.only(right: 6),
    child: Tooltip(
      message: tip,
      child: SizedBox(
        width: width,
        height: 30,
        child: FilledButton.tonal(
          style: FilledButton.styleFrom(
            visualDensity: VisualDensity.compact,
            padding: const EdgeInsets.symmetric(horizontal: 10),
            minimumSize: const Size(0, 30),
            foregroundColor: color,
            textStyle: const TextStyle(fontSize: 11, fontWeight: FontWeight.w600, fontFeatures: [FontFeature.tabularFigures()]),
          ),
          onPressed: onPressed,
          child: Text(label, maxLines: 1, softWrap: false),
        ),
      ),
    ),
  );

  @override
  Widget build(BuildContext context) {
    final clock = context.read<TransportClock>();
    final plan = e.plan;
    final tl = e.config['timeline'] as Map?;
    final primary = e.config['primary'] as Map?;
    double n(Map? m, String k) => (m?[k] as num?)?.toDouble() ?? 0;
    final pre = n(tl, 'pre_roll');
    // Bar alignment may have moved Track B's launch: count down to the real one.
    final launch = pre + n(plan?.barAlignment != null ? plan!.timeline : tl, 'b_launch');
    final ready = plan != null;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        _button(
          'Bridge start',
          'Start the bridge at the playhead (now set to ${formatTime(pre + n(primary, 'entrance'))})',
          RbColors.primary,
          ready ? () => _apply(bridgeStart(e.config, clock.value.seconds)) : null,
        ),
        _button(
          'Bridge end',
          'End the bridge at the playhead (now set to ${formatTime(pre + n(primary, 'exit'))})',
          RbColors.primary,
          ready ? () => _apply(bridgeEnd(e.config, clock.value.seconds)) : null,
        ),
        // Only the armed button follows the clock, for its countdown.
        ValueListenableBuilder<TransportState>(
          valueListenable: _armedB ? clock : const AlwaysStoppedAnimation(TransportState.idle),
          builder: (_, t, _) {
            final wait = launch - t.seconds;
            return _button(
              _armedB && wait > 0 ? 'Track B in ${wait.toStringAsFixed(1)} s' : 'Track B start',
              'Start Track B on the next bridge cycle after the playhead (now set to ${formatTime(launch)})',
              RbColors.trackB,
              ready
                  ? () {
                      final a = trackBStart(e.config, plan.single, clock.value.seconds);
                      setState(() => _armedB = !a.refused);
                      _apply(a);
                    }
                  : null,
              width: 118,
            );
          },
        ),
      ],
    );
  }
}

class _DemoControls extends StatelessWidget {
  const _DemoControls({required this.bpmA, required this.bpmB, required this.onCommit});
  final TextEditingController bpmA;
  final TextEditingController bpmB;
  final VoidCallback onCommit;

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    Widget bpm(TextEditingController c, Color color, String tip) => SizedBox(
      width: 46,
      child: Tooltip(
        message: tip,
        child: TextField(
          controller: c,
          style: TextStyle(fontSize: 12, color: color),
          keyboardType: TextInputType.number,
          onSubmitted: (_) => onCommit(),
        ),
      ),
    );
    return Row(
      children: [
        Text(e.isDemo ? 'DEMO ' : 'FILES ', style: TextStyle(fontSize: 10, color: e.isDemo ? RbColors.primary : RbColors.textDim)),
        bpm(bpmA, RbColors.trackA, 'Track A BPM (Enter applies)'),
        const Text(' → ', style: TextStyle(fontSize: 12)),
        bpm(bpmB, RbColors.trackB, 'Track B BPM (Enter applies)'),
        PopupMenuButton<(double, double)>(
          tooltip: 'Demo presets',
          icon: const Icon(Icons.library_music, size: 18),
          itemBuilder: (_) => [for (final p in _presets) PopupMenuItem(value: p, child: Text('${p.$1.round()} → ${p.$2.round()} BPM'))],
          onSelected: (p) {
            bpmA.text = p.$1.toStringAsFixed(0);
            bpmB.text = p.$2.toStringAsFixed(0);
            e.setDemo(bpmA: p.$1, bpmB: p.$2);
          },
        ),
        Tooltip(
          message: 'Known: use the known synthetic parameters. Analyse: detect the rhythms from the generated audio.',
          child: DropdownButton<String>(
            value: e.demoMode,
            isDense: true,
            underline: const SizedBox(),
            style: const TextStyle(fontSize: 11, color: RbColors.text),
            items: const [
              DropdownMenuItem(value: 'known', child: Text('Known')),
              DropdownMenuItem(value: 'auto', child: Text('Analyse')),
            ],
            onChanged: (v) => v == null ? null : e.setDemo(mode: v),
          ),
        ),
        IconButton(
          visualDensity: VisualDensity.compact,
          tooltip: 'Regenerate the demo tracks',
          icon: const Icon(Icons.refresh, size: 18),
          onPressed: onCommit,
        ),
      ],
    );
  }
}
