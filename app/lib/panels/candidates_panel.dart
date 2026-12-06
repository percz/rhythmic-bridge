import 'package:file_selector/file_selector.dart';
import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../engine/engine.dart';
import '../theme.dart';
import '../widgets/midi_leds.dart';
import '../widgets/panel_frame.dart';

/// Bridge out: MIDI out and the eight LEDs (first tab), and the export
/// section with the "why this bridge" notes (second tab).
class CandidatesPanel extends StatelessWidget {
  const CandidatesPanel({super.key});

  @override
  Widget build(BuildContext context) {
    final e = context.watch<EngineController>();
    return PanelFrame(
      title: 'Bridge out',
      actions: [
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
        length: 2,
        child: Column(
          children: [
            const TabBar(
              isScrollable: true,
              tabAlignment: TabAlignment.start,
              labelStyle: TextStyle(fontSize: 11, fontWeight: FontWeight.w600),
              unselectedLabelStyle: TextStyle(fontSize: 11),
              labelPadding: EdgeInsets.symmetric(horizontal: 10),
              tabs: [
                Tab(height: 26, text: 'MIDI out & LEDs'),
                Tab(height: 26, text: 'Export'),
              ],
            ),
            const SizedBox(height: 6),
            Expanded(
              child: TabBarView(
                children: [
                  const MidiLedsSection(),
                  ListView(
                    children: [
                      const ExportSection(),
                      if (e.plan != null) _WhyBox(notes: e.plan!.notes),
                    ],
                  ),
                ],
              ),
            ),
          ],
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
