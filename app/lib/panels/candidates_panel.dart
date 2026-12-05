import 'package:file_selector/file_selector.dart';
import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../engine/engine.dart';
import '../model/models.dart';
import '../theme.dart';
import '../widgets/midi_leds.dart';
import '../widgets/panel_frame.dart';

const _categoryLabels = {
  'closest_frequency': 'Closest secondary frequency',
  'phase_compatible': 'Strongest phase-compatible',
  'polyrhythmic': 'Polyrhythmic relationship',
  'phrase_duration': 'Common phrase duration',
  'minimal_percussive': 'Minimal percussive bridge',
  'manual': 'Manual',
  'grid_variation': 'Independent grid',
  'rotation_variation': 'Rotation',
  'shorter_relationship': 'Shorter relationship',
};

const _featureColors = {
  'rhythmic': RbColors.primary,
  'phase': RbColors.trackA,
  'accent': RbColors.secondary,
  'energy': RbColors.trackB,
  'harmonic': Color(0xFF94A3B8),
};

/// Bridge out: MIDI out and the eight LEDs (first tab), the candidate list
/// with "why this bridge" notes, and the export section.
class CandidatesPanel extends StatelessWidget {
  const CandidatesPanel({super.key});

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    final analysed = e.analysisA != null && e.analysisB != null;
    return PanelFrame(
      title: 'Bridge out',
      actions: [
        TextButton.icon(
          onPressed: analysed && e.busy == null ? e.generateCandidates : null,
          icon: const Icon(Icons.auto_awesome, size: 14),
          label: const Text('Generate', style: TextStyle(fontSize: 11)),
          style: TextButton.styleFrom(visualDensity: VisualDensity.compact),
        ),
        TextButton.icon(
          onPressed: e.plan == null
              ? null
              : () async {
                  await e.setMix('full');
                  await e.play();
                },
          icon: const Icon(Icons.headphones, size: 14),
          label: const Text('Audition', style: TextStyle(fontSize: 11)),
          style: TextButton.styleFrom(visualDensity: VisualDensity.compact),
        ),
      ],
      child: DefaultTabController(
        length: 3,
        child: Column(
          children: [
            const TabBar(
              isScrollable: true,
              tabAlignment: TabAlignment.start,
              labelStyle: TextStyle(fontSize: 11, fontWeight: FontWeight.w600),
              unselectedLabelStyle: TextStyle(fontSize: 11),
              labelPadding: EdgeInsets.symmetric(horizontal: 10),
              tabs: [Tab(height: 26, text: 'MIDI out & LEDs'), Tab(height: 26, text: 'Candidates'), Tab(height: 26, text: 'Export')],
            ),
            const SizedBox(height: 6),
            Expanded(
              child: TabBarView(
                children: [
                  const MidiLedsSection(),
                  ListView(
                    children: [
                      if (!analysed)
                        const Padding(
                          padding: EdgeInsets.all(8),
                          child: Text('Analyse both tracks to generate candidates', style: TextStyle(color: RbColors.textFaint, fontSize: 11)),
                        )
                      else if (e.candidates.isEmpty)
                        const Padding(
                          padding: EdgeInsets.all(8),
                          child: Text('Press Generate to propose candidate bridges', style: TextStyle(color: RbColors.textFaint, fontSize: 11)),
                        )
                      else
                        for (final c in e.candidates) _CandidateCard(c: c, selected: c.id == e.selectedCandidateId),
                      if (e.plan != null) _WhyBox(notes: e.plan!.notes),
                    ],
                  ),
                  ListView(children: const [ExportSection()]),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _CandidateCard extends StatelessWidget {
  const _CandidateCard({required this.c, required this.selected});
  final Candidate c;
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final weights = (c.breakdown['weights'] as List? ?? const []).map((w) => (w[0].toString(), (w[1] as num).toDouble())).toList();
    return Card(
      margin: const EdgeInsets.only(bottom: 6),
      color: selected ? RbColors.primary.withValues(alpha: 0.12) : RbColors.panelRaised,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(4),
        side: BorderSide(color: selected ? RbColors.primary : RbColors.border),
      ),
      child: InkWell(
        onTap: () => context.read<EngineController>().selectCandidate(c.id),
        child: Padding(
          padding: const EdgeInsets.all(8),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(c.title, style: Theme.of(context).textTheme.titleSmall),
              Text(_categoryLabels[c.category] ?? c.category, style: Theme.of(context).textTheme.labelSmall),
              const SizedBox(height: 4),
              Tooltip(
                message:
                    'Heuristic score ${c.score.toStringAsFixed(2)} used to order candidates. It is not a measure of musical quality.\n'
                    '${weights.map((w) => '${w.$1}: weight ${w.$2.toStringAsFixed(2)}, value ${((c.breakdown[w.$1] as num?) ?? 0).toStringAsFixed(2)}').join('\n')}',
                child: Row(
                  children: [
                    for (final w in weights)
                      Expanded(
                        flex: (w.$2 * 100).round().clamp(1, 100),
                        child: Container(
                          height: 4,
                          margin: const EdgeInsets.only(right: 1),
                          color: (_featureColors[w.$1] ?? RbColors.textDim).withValues(
                            alpha: 0.25 + 0.75 * (((c.breakdown[w.$1] as num?) ?? 0).toDouble().clamp(0, 1)),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
              const SizedBox(height: 4),
              Text(c.explanation, style: Theme.of(context).textTheme.bodySmall),
            ],
          ),
        ),
      ),
    );
  }
}

class _WhyBox extends StatelessWidget {
  const _WhyBox({required this.notes});
  final List<String> notes;

  @override
  Widget build(BuildContext context) {
    return ExpansionTile(
      dense: true,
      tilePadding: EdgeInsets.zero,
      title: const Text('Why this bridge', style: TextStyle(fontSize: 11)),
      children: [
        for (final n in notes)
          Align(
            alignment: Alignment.centerLeft,
            child: Text('• $n', style: Theme.of(context).textTheme.bodySmall),
          ),
      ],
    );
  }
}

const _modeExplanations = {
  'fixed_host_tempo': 'MIDI encoded against one host BPM. Correct while the Live Set stays at that tempo.',
  'tempo_map': 'MIDI converted through a tempo ramp from BPM A to BPM B over the morph. Correct only if Live automates the same ramp.',
  'absolute_audio': 'No MIDI. Use the WAV stems with Warp off: their timing ignores the Live Set tempo.',
};

/// Export options and buttons.
class ExportSection extends StatefulWidget {
  const ExportSection({super.key});

  @override
  State<ExportSection> createState() => _ExportSectionState();
}

class _ExportSectionState extends State<ExportSection> {
  String? _dir;
  String _mode = 'fixed_host_tempo';
  int _rate = 48000;
  int _bits = 24;
  bool _live = true;
  bool _combined = true;
  bool _audition = false;

  Map<String, dynamic> _config(EngineController e) => {
    'sample_rate': _rate,
    'bits': _bits,
    'strudel': _live,
    'combined_midi': _combined,
    'midi_mode': _mode == 'fixed_host_tempo'
        ? {'type': 'fixed_host_tempo', 'bpm': e.config['bpm_a']}
        : _mode == 'tempo_map'
        ? {'type': 'tempo_map', 'points': null}
        : {'type': 'absolute_audio'},
  };

  Future<void> _pick() async {
    final d = await getDirectoryPath(confirmButtonText: 'Export here');
    if (d != null) setState(() => _dir = d);
  }

  Future<void> _export(EngineController e) async {
    if (_dir == null) await _pick();
    final dir = _dir;
    if (dir == null || !mounted) return;
    try {
      final r = await e.export(dir, exportConfig: _config(e), includeAudition: _audition);
      if (!mounted) return;
      final files = (r['files'] as List? ?? const []).map((f) => f.toString()).toList();
      if (files.isEmpty) return; // the error is shown in the status bar
      final warnings = (r['warnings'] as List? ?? const []).map((f) => f.toString()).toList();
      await showDialog<void>(
        context: context,
        builder: (ctx) => AlertDialog(
          title: Text('Exported ${files.length} files'),
          content: SizedBox(
            width: 560,
            child: SingleChildScrollView(
              child: SelectableText(
                [
                  'Folder: $dir',
                  '',
                  ...files.map((f) => f.replaceFirst('$dir/', '')),
                  if (warnings.isNotEmpty) ...['', 'Warnings:', ...warnings],
                ].join('\n'),
                style: const TextStyle(fontSize: 11),
              ),
            ),
          ),
          actions: [TextButton(onPressed: () => Navigator.pop(ctx), child: const Text('OK'))],
        ),
      );
    } catch (_) {
      // The controller already reports the error in the status bar.
    }
  }

  Future<void> _clean(EngineController e) async {
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Clean caches?'),
        content: const Text('Deletes the engine\'s temporary files. Exports and your audio files are not touched.'),
        actions: [
          TextButton(onPressed: () => Navigator.pop(ctx, false), child: const Text('Cancel')),
          TextButton(onPressed: () => Navigator.pop(ctx, true), child: const Text('Clean')),
        ],
      ),
    );
    if (ok == true) await e.cleanCaches();
  }

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    final small = Theme.of(context).textTheme.bodySmall;
    Widget check(String label, bool v, ValueChanged<bool> f, {Color? color}) => InkWell(
      onTap: () => setState(() => f(!v)),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Checkbox(value: v, visualDensity: VisualDensity.compact, onChanged: (x) => setState(() => f(x ?? false))),
          Flexible(
            child: Text(label, style: small?.copyWith(color: color)),
          ),
        ],
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Row(
          children: [
            Expanded(
              child: Text(_dir ?? 'No export folder chosen', style: small, overflow: TextOverflow.ellipsis),
            ),
            TextButton(
              onPressed: _pick,
              child: const Text('Folder…', style: TextStyle(fontSize: 11)),
            ),
          ],
        ),
        Wrap(
          spacing: 8,
          children: [
            DropdownButton<String>(
              value: _mode,
              isDense: true,
              style: const TextStyle(fontSize: 11, color: RbColors.text),
              items: const [
                DropdownMenuItem(value: 'fixed_host_tempo', child: Text('MIDI: fixed host tempo')),
                DropdownMenuItem(value: 'tempo_map', child: Text('MIDI: tempo ramp A→B')),
                DropdownMenuItem(value: 'absolute_audio', child: Text('Absolute-time audio only')),
              ],
              onChanged: (v) => setState(() => _mode = v ?? _mode),
            ),
            DropdownButton<int>(
              value: _rate,
              isDense: true,
              style: const TextStyle(fontSize: 11, color: RbColors.text),
              items: const [
                44100,
                48000,
                96000,
              ].map((r) => DropdownMenuItem(value: r, child: Text('${r ~/ 1000}${r % 1000 == 0 ? '' : '.1'} kHz'))).toList(),
              onChanged: (v) => setState(() => _rate = v ?? _rate),
            ),
            DropdownButton<int>(
              value: _bits,
              isDense: true,
              style: const TextStyle(fontSize: 11, color: RbColors.text),
              items: const [16, 24, 32].map((b) => DropdownMenuItem(value: b, child: Text(b == 32 ? '32-bit float' : '$b-bit'))).toList(),
              onChanged: (v) => setState(() => _bits = v ?? _bits),
            ),
          ],
        ),
        Text(_modeExplanations[_mode]!, style: small),
        Wrap(
          children: [
            check('Strudel + Klang', _live, (v) => _live = v),
            check('Combined MIDI', _combined, (v) => _combined = v),
            check(
              'Audition mix (contains the source recordings)',
              _audition,
              (v) => _audition = v,
              color: _audition ? RbColors.danger : null,
            ),
          ],
        ),
        Wrap(
          spacing: 6,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            FilledButton(
              onPressed: e.plan == null || e.busy != null ? null : () => _export(e),
              child: const Text('Export MIDI + stems', style: TextStyle(fontSize: 11)),
            ),
            Tooltip(
              message: 'Max for Live integration is future work; drag the exported files into Live.',
              child: OutlinedButton(onPressed: null, child: const Text('Send to Ableton', style: TextStyle(fontSize: 11))),
            ),
            TextButton(
              onPressed: () => _clean(e),
              child: const Text('Clean caches', style: TextStyle(fontSize: 11)),
            ),
          ],
        ),
      ],
    );
  }
}
