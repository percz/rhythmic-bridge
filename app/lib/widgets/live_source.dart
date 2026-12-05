import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../engine/live_controller.dart';
import '../model/live.dart';
import '../theme.dart';

/// The "Live" tab of a track panel: the link to Ableton Live, the Live track
/// this side takes, and (Track A) the audio input it is sampled from, with
/// SAMPLING while it records.
class LiveSourceView extends StatelessWidget {
  const LiveSourceView({super.key, required this.track});

  /// 'a' or 'b'.
  final String track;

  bool get _isA => track == 'a';
  Color get _color => _isA ? RbColors.trackA : RbColors.trackB;

  @override
  Widget build(BuildContext context) {
    final live = context.watch<LiveController>();
    final small = Theme.of(context).textTheme.bodySmall!.copyWith(fontSize: 10);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        _linkRow(context, live, small),
        if (live.error != null)
          Text(
            live.error!,
            style: small.copyWith(color: RbColors.danger),
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
          ),
        if (_isA) ..._trackA(context, live, small) else ..._trackB(context, live, small),
      ],
    );
  }

  Widget _linkRow(BuildContext context, LiveController live, TextStyle small) {
    final l = live.link;
    final ok = live.connected;
    final text = l == null
        ? 'Starting the Live link…'
        : ok
        ? 'Live ${l.liveVersion} · ${l.tempo.toStringAsFixed(1)} BPM · ${l.playing ? 'playing' : 'stopped'} · ${l.tracks.length} tracks'
        : 'Waiting for the Rhythmic Bridge Link device in Live (port ${l.listenPort})';
    return Row(
      children: [
        Container(
          width: 7,
          height: 7,
          margin: const EdgeInsets.only(right: 5),
          decoration: BoxDecoration(color: ok ? RbColors.ok : RbColors.textFaint, shape: BoxShape.circle),
        ),
        Expanded(
          child: Text(
            text,
            style: small.copyWith(color: ok ? RbColors.text : RbColors.textDim),
            overflow: TextOverflow.ellipsis,
          ),
        ),
        if (!ok)
          Tooltip(
            message:
                'Writes the Max for Live device to Live\'s User Library (Presets › Audio Effects › Max Audio Effect › Rhythmic Bridge). '
                'Put it on any track; it passes audio through unchanged.',
            child: TextButton(
              style: _compact,
              onPressed: () async {
                final dir = await live.installDevice();
                if (dir != null && context.mounted) {
                  ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text('Device written to $dir')));
                }
              },
              child: const Text('Install device…', style: TextStyle(fontSize: 10)),
            ),
          ),
      ],
    );
  }

  static final _compact = TextButton.styleFrom(
    visualDensity: VisualDensity.compact,
    padding: const EdgeInsets.symmetric(horizontal: 6),
    minimumSize: Size.zero,
    tapTargetSize: MaterialTapTargetSize.shrinkWrap,
  );

  Widget _dropdown<T>({required T? value, required List<DropdownMenuItem<T>> items, required ValueChanged<T?> onChanged, String? hint}) {
    return DropdownButton<T>(
      value: items.any((i) => i.value == value) ? value : null,
      isDense: true,
      isExpanded: true,
      underline: const SizedBox(),
      hint: hint == null ? null : Text(hint, style: const TextStyle(fontSize: 11, color: RbColors.textDim)),
      style: const TextStyle(fontSize: 11, color: RbColors.text),
      items: items,
      onChanged: onChanged,
    );
  }

  String _trackLabel(LiveTrack t) {
    final c = t.playingClip;
    return '${t.index + 1} ${t.name}${c != null ? ' ▶ ${c.name}' : ''}';
  }

  // ---------------------------------------------------------------- Track A

  List<Widget> _trackA(BuildContext context, LiveController live, TextStyle small) {
    final l = live.link;
    final cap = live.status.capture;
    final sm = live.status.sampling;
    final src = live.aLiveTrack;
    final inputNames = [for (final d in live.inputs) d.name];
    final channels = live.inputs.where((d) => d.name == cap?.device).firstOrNull?.channels ?? cap?.deviceChannels ?? 2;
    return [
      Row(
        children: [
          Text('From ', style: small),
          Expanded(
            child: _dropdown<int>(
              value: live.aTrack ?? -1,
              items: [
                const DropdownMenuItem(value: -1, child: Text('Whichever track is playing')),
                for (final t in l?.tracks ?? const <LiveTrack>[])
                  DropdownMenuItem(
                    value: t.index,
                    child: Text(_trackLabel(t), overflow: TextOverflow.ellipsis),
                  ),
              ],
              onChanged: (v) => live.setATrack(v == null || v < 0 ? null : v),
            ),
          ),
          const SizedBox(width: 6),
          SizedBox(
            width: 52,
            child: _dropdown<double>(
              value: live.sampleSeconds,
              items: [
                for (final s in [8.0, 16.0, 24.0, 32.0]) DropdownMenuItem(value: s, child: Text('${s.round()} s')),
              ],
              onChanged: (v) => live.setSampleSeconds(v ?? 16),
            ),
          ),
        ],
      ),
      Row(
        children: [
          Text('Input ', style: small),
          Expanded(
            child: _dropdown<String>(
              value: cap?.device,
              hint: 'Choose the input Live sends Track A to',
              items: [
                for (final n in inputNames)
                  DropdownMenuItem(
                    value: n,
                    child: Text(n, overflow: TextOverflow.ellipsis),
                  ),
              ],
              onChanged: (v) => v == null ? null : live.openInput(v, 0),
            ),
          ),
          const SizedBox(width: 6),
          SizedBox(
            width: 52,
            child: _dropdown<int>(
              value: cap?.firstChannel,
              items: [
                for (var c = 0; c < channels; c += 2)
                  DropdownMenuItem(value: c, child: Text(c + 1 < channels ? '${c + 1}/${c + 2}' : '${c + 1}')),
              ],
              onChanged: (v) => cap == null || v == null ? null : live.openInput(cap.device, v),
            ),
          ),
          IconButton(
            iconSize: 14,
            visualDensity: VisualDensity.compact,
            tooltip: 'List the inputs again',
            onPressed: live.refreshInputs,
            icon: const Icon(Icons.refresh),
          ),
        ],
      ),
      if (cap != null) _meter(cap.peak, cap.error),
      const SizedBox(height: 3),
      _sampleState(context, live, small, cap, sm, src),
    ];
  }

  Widget _meter(double peak, bool error) {
    final v = peak.clamp(0.0, 1.0);
    return Tooltip(
      message: error ? 'The input stream reported an error' : 'Input level',
      child: SizedBox(
        height: 3,
        child: LinearProgressIndicator(
          value: v,
          backgroundColor: RbColors.grid,
          color: error ? RbColors.danger : (v > 0.95 ? RbColors.danger : RbColors.ok),
        ),
      ),
    );
  }

  Widget _sampleState(BuildContext context, LiveController live, TextStyle small, CaptureInfo? cap, SamplingInfo? sm, LiveTrack? src) {
    if (cap == null) {
      return Text(
        'Track A is sampled from an audio input: send its Live track to a loopback device (for example BlackHole) and choose it here. '
        'Or load its clip\'s file below.',
        style: small,
        maxLines: 3,
        overflow: TextOverflow.ellipsis,
      );
    }
    if (sm != null && sm.track == 'a') {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            children: [
              Text(
                'SAMPLING',
                style: TextStyle(fontSize: 13, fontWeight: FontWeight.w700, letterSpacing: 2, color: _color),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  '${sm.captured.toStringAsFixed(1)} / ${sm.needed.round()} s · ${sm.label}',
                  style: small.copyWith(color: RbColors.text),
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              TextButton(
                style: _compact,
                onPressed: sm.captured >= 4 ? live.useSampleNow : null,
                child: const Text('Use now', style: TextStyle(fontSize: 10)),
              ),
              TextButton(
                style: _compact,
                onPressed: live.cancelSampling,
                child: const Text('Cancel', style: TextStyle(fontSize: 10)),
              ),
            ],
          ),
          SizedBox(
            height: 4,
            child: LinearProgressIndicator(value: sm.fraction, color: _color, backgroundColor: RbColors.grid),
          ),
        ],
      );
    }
    final clip = src?.playingClip;
    return Row(
      children: [
        Expanded(
          child: Text(
            src == null
                ? (live.connected ? 'Waiting for a track to play in Live' : 'Not linked to Live: sampling starts with “Sample now”')
                : !src.isPlaying
                ? 'Waiting for ${src.name} to play in Live'
                : live.lastSampledLabel != null
                ? 'Sampled: ${live.lastSampledLabel}'
                : 'Playing: ${src.name}',
            style: small.copyWith(color: RbColors.text),
            overflow: TextOverflow.ellipsis,
          ),
        ),
        Tooltip(
          message: live.autoSample ? 'Sampling starts by itself when a new clip plays' : 'Sampling starts only with “Sample now”',
          child: InkWell(
            onTap: () => live.setAutoSample(!live.autoSample),
            child: Text(' auto ', style: small.copyWith(color: live.autoSample ? _color : RbColors.textFaint)),
          ),
        ),
        TextButton(
          style: _compact,
          onPressed: live.sampleNow,
          child: const Text('Sample now', style: TextStyle(fontSize: 10)),
        ),
        if (src != null && clip?.filePath != null)
          Tooltip(
            message: 'Load ${clip!.name}\'s audio file instead of sampling (read only)',
            child: TextButton(
              style: _compact,
              onPressed: () => live.useClipFile('a', src, clip),
              child: const Text('Use file', style: TextStyle(fontSize: 10)),
            ),
          ),
      ],
    );
  }

  // ---------------------------------------------------------------- Track B

  List<Widget> _trackB(BuildContext context, LiveController live, TextStyle small) {
    final l = live.link;
    final entries = <(LiveTrack, LiveClip)>[
      for (final t in l?.tracks ?? const <LiveTrack>[])
        for (final c in t.clips)
          if (c.isAudio) (t, c),
    ];
    final sel = live.bClip;
    final t = sel == null ? null : l?.track(sel.$1);
    final c = live.bLiveClip;
    final key = sel == null ? null : '${sel.$1}:${sel.$2}';
    final launching = t != null && sel != null && t.firedSlot == sel.$2;
    final playing = t != null && sel != null && t.playingSlot == sel.$2;
    final tempoNote = c != null && c.warping && l != null
        ? 'Warped in Live: it plays at the set\'s ${l.tempo.toStringAsFixed(1)} BPM, not its own'
        : null;
    return [
      Row(
        children: [
          Text('Next ', style: small),
          Expanded(
            child: _dropdown<String>(
              value: key,
              hint: entries.isEmpty ? 'No audio clips in the Live set' : 'Choose the next track',
              items: [
                for (final (tr, cl) in entries)
                  DropdownMenuItem(
                    value: '${tr.index}:${cl.slot}',
                    child: Text(
                      '${tr.index + 1} ${tr.name} · ${cl.name}${cl.filePath == null ? ' (no file)' : ''}',
                      overflow: TextOverflow.ellipsis,
                    ),
                  ),
              ],
              onChanged: (v) {
                for (final (tr, cl) in entries) {
                  if ('${tr.index}:${cl.slot}' == v) live.useClipFile('b', tr, cl);
                }
              },
            ),
          ),
          TextButton(
            style: _compact,
            onPressed: sel != null && live.connected && !playing ? live.launchB : null,
            child: Text(
              playing
                  ? 'Playing'
                  : launching
                  ? 'Launching…'
                  : 'Launch in Live',
              style: TextStyle(fontSize: 10, color: playing || launching ? _color : null),
            ),
          ),
        ],
      ),
      Text(
        tempoNote ?? 'Track B is read from its clip\'s audio file (read only), so it can be analysed before it plays.',
        style: small.copyWith(color: tempoNote != null ? RbColors.secondary : null),
        maxLines: 2,
        overflow: TextOverflow.ellipsis,
      ),
    ];
  }
}
