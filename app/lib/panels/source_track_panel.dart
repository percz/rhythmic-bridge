import 'package:file_selector/file_selector.dart';
import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../engine/engine.dart';
import '../engine/live_controller.dart';
import '../engine/transport_clock.dart';
import '../model/models.dart';
import '../painters/rhythm_spectrum_painter.dart';
import '../painters/waveform_painter.dart';
import '../theme.dart';
import '../widgets/live_source.dart';
import '../widgets/panel_frame.dart';

/// One source track: file, BPM, waveform with the analysis region and
/// playhead, the detected rhythmic components, and the rhythmic-frequency
/// spectrum. Selecting a component (row or spectrum peak) makes it drive the
/// bridge for this side.
class SourceTrackPanel extends StatefulWidget {
  const SourceTrackPanel({super.key, required this.track});

  /// 'a' or 'b'.
  final String track;

  @override
  State<SourceTrackPanel> createState() => _SourceTrackPanelState();
}

class _SourceTrackPanelState extends State<SourceTrackPanel> {
  bool _spectrum = false;
  String _band = 'all';
  String _unit = 'Hz';
  double? _dragStart;
  (double, double)? _dragRegion;
  final _bpm = TextEditingController();
  final _manual = TextEditingController();

  bool get _isA => widget.track == 'a';
  Color get _color => _isA ? RbColors.trackA : RbColors.trackB;
  String get _side => _isA ? 'a' : 'b';

  @override
  void dispose() {
    _bpm.dispose();
    _manual.dispose();
    super.dispose();
  }

  Map<String, dynamic> _timeline(EngineController e) => (e.config['timeline'] as Map?)?.cast<String, dynamic>() ?? {};

  /// The timeline Track B is heard on: the plan's when bar alignment moved
  /// its launch and start point, else the configured one.
  Map<String, dynamic> _heardTimeline(EngineController e) => e.plan?.barAlignment != null ? e.plan!.timeline : _timeline(e);

  String? _selected(EngineController e, String voice) => ((e.config[voice] as Map?)?['source'] as Map?)?['component_$_side']?.toString();

  /// Seconds after the transition start that Track A is heard: where its gain
  /// envelope falls silent for good, else the transition end
  /// (`TimelineConfig::a_audible_after_start` in the engine).
  double _aAudibleAfterStart(Map<String, dynamic> tl) {
    final dur = (tl['duration'] as num?)?.toDouble() ?? 16;
    final pts = [
      for (final p in ((tl['gain_a'] as Map?)?['points'] as List? ?? const []))
        if (p is Map) ((p['time'] as num?)?.toDouble() ?? 0, (p['gain'] as num?)?.toDouble() ?? 0),
    ]..sort((a, b) => a.$1.compareTo(b.$1));
    if (pts.isEmpty || pts.last.$2 > 0) return dur;
    var end = pts.last.$1;
    for (final p in pts.reversed) {
      if (p.$2 > 0) break;
      end = p.$1;
    }
    return end < 0 ? 0 : end;
  }

  /// Track A time where the transition starts. By default the end of Track A
  /// meets the end of its fade-out (`TimelineConfig::a_transition_time`).
  double _aTransitionTime(Map<String, dynamic> tl, double duration) =>
      (tl['a_transition_time'] as num?)?.toDouble() ?? (duration - _aAudibleAfterStart(tl)).clamp(0, double.infinity).toDouble();

  /// Track seconds for audition time `t` (docs/ARCHITECTURE.md §2).
  double? _trackTime(EngineController e, double t, double duration) {
    final tl = _timeline(e);
    final pre = (tl['pre_roll'] as num?)?.toDouble() ?? 8;
    if (_isA) {
      final at = _aTransitionTime(tl, duration);
      return t + (at - pre);
    }
    final heard = _heardTimeline(e);
    final bStart = (heard['b_start_time'] as num?)?.toDouble() ?? 0;
    final launch = pre + ((heard['b_launch'] as num?)?.toDouble() ?? 12);
    return t < launch ? null : bStart + t - launch;
  }

  Future<void> _load(EngineController e) async {
    const group = XTypeGroup(label: 'Audio', extensions: ['wav', 'wave', 'aif', 'aiff', 'flac', 'mp3']);
    final f = await openFile(acceptedTypeGroups: [group]);
    if (f != null) await e.loadTrack(widget.track, f.path);
  }

  void _select(EngineController e, String id, {bool secondary = false}) {
    final voice = secondary ? 'secondary' : 'primary';
    final already = _selected(e, voice) == id;
    e.patchConfig({
      voice: {
        'source': {'component_$_side': already && secondary ? null : id, 'frequency_$_side': null},
      },
    });
  }

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    final info = _isA ? e.trackA : e.trackB;
    final analysis = _isA ? e.analysisA : e.analysisB;
    final small = Theme.of(context).textTheme.bodySmall!;
    final tab = context.select<LiveController, String>((l) => l.tab[widget.track] ?? 'load');
    final name = !info.loaded
        ? 'No file'
        : info.isDemo
        ? 'Synthetic demo track'
        : info.label ?? info.path?.split('/').last ?? 'Untitled';
    final bpmKey = _isA ? 'bpm_a' : 'bpm_b';
    final cfgBpm = (e.config[bpmKey] as num?)?.toDouble();
    if (_bpm.text.isEmpty && cfgBpm != null) _bpm.text = cfgBpm.toStringAsFixed(1);

    return PanelFrame(
      title: 'Track ${widget.track.toUpperCase()}${_isA ? ' (outgoing)' : ' (incoming)'}',
      accent: _color,
      actions: [
        for (final (t, label, tip) in [
          ('live', 'Live', _isA ? 'Sample the track playing in Ableton Live' : 'Choose the next track from Ableton Live'),
          ('load', 'Load', 'Load an audio file'),
        ])
          Tooltip(
            message: tip,
            child: TextButton(
              style: TextButton.styleFrom(
                visualDensity: VisualDensity.compact,
                padding: const EdgeInsets.symmetric(horizontal: 8),
                minimumSize: Size.zero,
                backgroundColor: tab == t ? _color.withValues(alpha: 0.15) : null,
              ),
              onPressed: () => context.read<LiveController>().setTab(widget.track, t),
              child: Text(label, style: TextStyle(fontSize: 11, color: tab == t ? _color : RbColors.textDim)),
            ),
          ),
      ],
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (tab == 'live') ...[LiveSourceView(track: widget.track), const SizedBox(height: 3)],
          Row(
            children: [
              Expanded(
                child: Text(
                  name,
                  style: small.copyWith(color: RbColors.text),
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              if (info.loaded)
                Text('${info.duration.toStringAsFixed(1)} s · ${info.sampleRate ~/ 1000} kHz · ${info.channels} ch', style: small),
              if (tab == 'load')
                TextButton(
                  style: TextButton.styleFrom(
                    visualDensity: VisualDensity.compact,
                    padding: const EdgeInsets.symmetric(horizontal: 6),
                    minimumSize: Size.zero,
                  ),
                  onPressed: e.busy == null ? () => _load(e) : null,
                  child: const Text('Load…', style: TextStyle(fontSize: 11)),
                ),
            ],
          ),
          Row(
            children: [
              Flexible(
                child: Text(
                  analysis?.bpm == null ? 'est. —' : 'est. ${analysis!.bpm!.toStringAsFixed(1)}',
                  style: small,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              if (analysis?.bpm != null)
                Container(
                  width: 30,
                  height: 3,
                  margin: const EdgeInsets.symmetric(horizontal: 4),
                  child: LinearProgressIndicator(value: analysis!.bpmConfidence.clamp(0, 1), color: _color),
                ),
              const SizedBox(width: 6),
              SizedBox(
                width: 52,
                child: Tooltip(
                  message: 'BPM used for the bridge (Enter applies; overrides the estimate)',
                  child: TextField(
                    controller: _bpm,
                    style: const TextStyle(fontSize: 11),
                    onSubmitted: (v) {
                      final b = double.tryParse(v);
                      if (b != null && b > 20 && b < 400) e.setConfigValue([bpmKey], b);
                    },
                  ),
                ),
              ),
              const Spacer(),
              Tooltip(
                message: 'Stem import (e.g. Ableton 12.3 stem separation) is not implemented yet',
                child: DropdownButton<String>(
                  value: 'full',
                  isDense: true,
                  underline: const SizedBox(),
                  style: const TextStyle(fontSize: 11, color: RbColors.text),
                  items: const [
                    DropdownMenuItem(value: 'full', child: Text('Full mix')),
                    DropdownMenuItem(value: 'stems', enabled: false, child: Text('Stems…')),
                  ],
                  onChanged: (_) {},
                ),
              ),
            ],
          ),
          const SizedBox(height: 4),
          SizedBox(height: 46, child: _waveform(e, info, analysis)),
          Row(
            children: [
              Expanded(
                child: Text(
                  _isA ? 'Drag: analysis region · right-click: transition point' : 'Drag: analysis region · right-click: start point',
                  style: small.copyWith(fontSize: 10),
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              TextButton(
                style: TextButton.styleFrom(visualDensity: VisualDensity.compact),
                onPressed: info.loaded && e.busy == null ? () => e.analyze(widget.track) : null,
                child: const Text('Analyse region', style: TextStyle(fontSize: 11)),
              ),
            ],
          ),
          if (analysis?.knownParameters == true)
            Text('Known synthetic parameters (no audio analysis)', style: small.copyWith(color: RbColors.secondary, fontSize: 10)),
          if (analysis?.insufficientRhythm == true)
            Text(
              analysis!.messages.join(' '),
              style: small.copyWith(color: RbColors.danger, fontSize: 10),
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
            ),
          Row(
            children: [
              for (final (v, l) in [(false, 'Components'), (true, 'Rhythm spectrum')])
                TextButton(
                  style: TextButton.styleFrom(
                    visualDensity: VisualDensity.compact,
                    padding: const EdgeInsets.symmetric(horizontal: 6),
                    minimumSize: Size.zero,
                  ),
                  onPressed: () => setState(() => _spectrum = v),
                  child: Text(l, style: TextStyle(fontSize: 11, color: _spectrum == v ? _color : RbColors.textDim)),
                ),
            ],
          ),
          Expanded(
            child: analysis == null
                ? Center(child: Text('Not analysed yet', style: small))
                : (_spectrum ? _spectrumView(e, analysis) : _componentList(e, analysis)),
          ),
        ],
      ),
    );
  }

  Widget _waveform(EngineController e, TrackInfo info, AnalysisResult? analysis) {
    if (!info.loaded) return const SizedBox();
    final bins = _isA ? e.waveformA : e.waveformB;
    final d = info.duration;
    final tl = _timeline(e);
    // Always show a region: the one being dragged, the one set in the config,
    // the analysed one, or the engine's default for this track.
    final set = tl['analysis_region_$_side'] as Map?;
    final infoRegion = info.raw['analysis_region'] as List?;
    final region =
        _dragRegion ??
        (set != null ? ((set['start'] as num).toDouble(), (set['end'] as num).toDouble()) : null) ??
        (analysis != null ? (analysis.regionStart, analysis.regionEnd) : null) ??
        (infoRegion != null && infoRegion.length == 2 ? ((infoRegion[0] as num).toDouble(), (infoRegion[1] as num).toDouble()) : null);
    final marker = _isA ? _aTransitionTime(tl, d) : ((_heardTimeline(e)['b_start_time'] as num?)?.toDouble() ?? 0);
    return LayoutBuilder(
      builder: (context, box) {
        double toT(double x) => (x / box.maxWidth).clamp(0.0, 1.0) * d;
        return GestureDetector(
          onHorizontalDragStart: (g) => _dragStart = toT(g.localPosition.dx),
          onHorizontalDragUpdate: (g) {
            final s = _dragStart ?? 0, t = toT(g.localPosition.dx);
            setState(() => _dragRegion = (s < t ? s : t, s < t ? t : s));
          },
          onHorizontalDragEnd: (_) {
            final r = _dragRegion;
            if (r != null && r.$2 - r.$1 >= 4) e.setConfigValue(['timeline', 'analysis_region_$_side'], {'start': r.$1, 'end': r.$2});
            setState(() => _dragRegion = null);
          },
          onSecondaryTapUp: (g) => e.setConfigValue(['timeline', _isA ? 'a_transition_time' : 'b_start_time'], toT(g.localPosition.dx)),
          child: Stack(
            children: [
              Positioned.fill(
                child: RepaintBoundary(child: CustomPaint(painter: WaveformPainter(bins, _color))),
              ),
              Positioned.fill(
                child: RepaintBoundary(
                  child: CustomPaint(
                    painter: AnalysisRegionPainter(duration: d, region: region, color: _color, dragging: _dragRegion != null),
                  ),
                ),
              ),
              Positioned.fill(
                child: ValueListenableBuilder<TransportState>(
                  valueListenable: context.read<TransportClock>(),
                  builder: (_, t, _) => RepaintBoundary(
                    child: CustomPaint(
                      painter: WaveformOverlayPainter(
                        duration: d,
                        marker: marker,
                        playhead: t.playing || t.seconds > 0 ? _trackTime(e, t.seconds, d) : null,
                        color: _color,
                      ),
                    ),
                  ),
                ),
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _componentList(EngineController e, AnalysisResult a) {
    final small = Theme.of(context).textTheme.bodySmall!;
    final selP = _selected(e, 'primary');
    final selS = _selected(e, 'secondary');
    final drivingHz = _isA ? e.plan?.freqA : e.plan?.freqB;
    return Column(
      children: [
        Expanded(
          child: ListView(
            children: [
              for (final c in a.components)
                InkWell(
                  onTap: () => _select(e, c.id),
                  child: Container(
                    height: 24,
                    padding: const EdgeInsets.symmetric(horizontal: 4),
                    color:
                        selP == c.id ||
                            (selP == null &&
                                e.plan?.single == null &&
                                drivingHz != null &&
                                (c.frequencyHz - drivingHz).abs() < 1e-6 &&
                                c.harmonicOf == null)
                        ? _color.withValues(alpha: 0.18)
                        : null,
                    child: Row(
                      children: [
                        SizedBox(
                          width: 62,
                          child: Text(
                            '${c.frequencyHz.toStringAsFixed(2)} Hz',
                            style: small.copyWith(color: c.harmonicOf == null ? RbColors.text : RbColors.textFaint),
                          ),
                        ),
                        Expanded(
                          child: Text(
                            '${c.band} · ${c.relationLabel}${c.harmonicOf != null ? ' · harmonic of ${c.harmonicOf}' : ''}${c.manual ? ' · manual' : ''}',
                            style: small.copyWith(fontSize: 10, color: c.harmonicOf == null ? RbColors.textDim : RbColors.textFaint),
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                        Tooltip(
                          message: 'confidence ${c.confidence.toStringAsFixed(2)} · strength ${c.strength.toStringAsFixed(2)}',
                          child: SizedBox(
                            width: 28,
                            height: 3,
                            child: LinearProgressIndicator(value: c.confidence.clamp(0, 1), color: _color),
                          ),
                        ),
                        Tooltip(
                          message: 'Use for the secondary voice (needs an independent counter)',
                          child: InkWell(
                            onTap: () => _select(e, c.id, secondary: true),
                            child: Padding(
                              padding: const EdgeInsets.symmetric(horizontal: 4),
                              child: Text(
                                '2',
                                style: TextStyle(fontSize: 11, color: selS == c.id ? RbColors.secondary : RbColors.textFaint),
                              ),
                            ),
                          ),
                        ),
                        if (e.auditioningComponent == c.id)
                          IconButton(
                            visualDensity: VisualDensity.compact,
                            iconSize: 14,
                            tooltip: 'Stop preview',
                            icon: const Icon(Icons.stop),
                            onPressed: e.stopAudition,
                          )
                        else
                          PopupMenuButton<String>(
                            tooltip: 'Audition',
                            iconSize: 14,
                            padding: EdgeInsets.zero,
                            icon: const Icon(Icons.hearing),
                            itemBuilder: (_) => const [
                              PopupMenuItem(value: 'click', child: Text('Click at this rate')),
                              PopupMenuItem(value: 'filtered', child: Text('Filtered preview (not a stem)')),
                            ],
                            onSelected: (m) => e.auditionComponent(widget.track, c.id, mode: m),
                          ),
                      ],
                    ),
                  ),
                ),
            ],
          ),
        ),
        Row(
          children: [
            Text('Manual rhythm ', style: small.copyWith(fontSize: 10)),
            SizedBox(
              width: 60,
              child: TextField(
                controller: _manual,
                style: const TextStyle(fontSize: 11),
                decoration: const InputDecoration(hintText: 'Hz'),
                onSubmitted: (v) {
                  final f = double.tryParse(v);
                  if (f != null && f > 0.1 && f < 40) e.setConfigValue(['primary', 'source', 'frequency_$_side'], f);
                },
              ),
            ),
            const SizedBox(width: 4),
            Expanded(child: Text('overrides detection', style: small.copyWith(fontSize: 10))),
          ],
        ),
      ],
    );
  }

  Widget _spectrumView(EngineController e, AnalysisResult a) {
    final small = Theme.of(context).textTheme.bodySmall!;
    if (a.bands.isEmpty) {
      return Center(
        child: Text('No spectrum: these are known parameters, not an audio analysis', style: small, textAlign: TextAlign.center),
      );
    }
    final bands = _band == 'all' ? a.bands : a.bands.where((b) => b.bandId == _band).toList();
    final peaks = [for (final b in bands) ...b.peaks];
    final sel = _isA ? e.plan?.freqA : e.plan?.freqB;
    final other = _isA ? e.plan?.freqB : e.plan?.freqA;
    String label(double hz) => switch (_unit) {
      'BPM' => (hz * 60).toStringAsFixed(0),
      'ms' => (1000 / hz).toStringAsFixed(0),
      _ => hz.toStringAsFixed(hz < 2 ? 1 : 0),
    };
    final ratio = (sel != null && other != null && sel > 0)
        ? ' · A ${(_isA ? sel : other).toStringAsFixed(2)} → B ${(_isA ? other : sel).toStringAsFixed(2)}'
        : '';
    return Column(
      children: [
        Row(
          children: [
            Expanded(
              child: DropdownButton<String>(
                value: _band,
                isExpanded: true,
                isDense: true,
                underline: const SizedBox(),
                style: const TextStyle(fontSize: 10, color: RbColors.text),
                items: [
                  const DropdownMenuItem(value: 'all', child: Text('All bands')),
                  for (final b in a.bands) DropdownMenuItem(value: b.bandId, child: Text(b.bandLabel)),
                ],
                onChanged: (v) => setState(() => _band = v ?? 'all'),
              ),
            ),
            for (final u in ['Hz', 'BPM', 'ms'])
              InkWell(
                onTap: () => setState(() => _unit = u),
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 3),
                  child: Text(u, style: TextStyle(fontSize: 10, color: _unit == u ? _color : RbColors.textDim)),
                ),
              ),
          ],
        ),
        Expanded(
          child: LayoutBuilder(
            builder: (context, box) {
              return GestureDetector(
                onTapUp: (d) {
                  (double, double, String?)? best;
                  var bestD = 8.0;
                  for (final p in peaks) {
                    final dx = (SpectrumAxis.x(p.$1, box.maxWidth) - d.localPosition.dx).abs();
                    if (p.$3 != null && dx < bestD) {
                      bestD = dx;
                      best = p;
                    }
                  }
                  if (best != null) _select(e, best.$3!);
                },
                child: RepaintBoundary(
                  child: CustomPaint(
                    size: Size.infinite,
                    painter: RhythmSpectrumPainter(
                      bands: bands,
                      color: _color,
                      peaks: peaks,
                      selectedHz: sel,
                      otherHz: other,
                      otherColor: _isA ? RbColors.trackB : RbColors.trackA,
                    ),
                  ),
                ),
              );
            },
          ),
        ),
        SizedBox(
          height: 12,
          child: LayoutBuilder(
            builder: (context, box) => Stack(
              children: [
                for (final g in [0.5, 1.0, 2.0, 4.0, 8.0, 16.0])
                  Positioned(
                    left: SpectrumAxis.x(g, box.maxWidth).clamp(0.0, box.maxWidth - 24),
                    child: Text(label(g), style: small.copyWith(fontSize: 9)),
                  ),
                Positioned(
                  right: 0,
                  child: Text(_unit, style: small.copyWith(fontSize: 9, color: _color)),
                ),
              ],
            ),
          ),
        ),
        if (sel != null) Text('selected ${sel.toStringAsFixed(2)} Hz$ratio Hz (dashed: other track)', style: small.copyWith(fontSize: 10)),
      ],
    );
  }
}
