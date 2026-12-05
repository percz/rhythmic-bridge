import 'package:flutter/material.dart';

import '../engine/engine.dart';
import 'controls_fields.dart';

/// Sidechain compression of Track A and Track B by the bridge
/// (`config.ducking`). It acts only on the audition mix (Full and Track A/B +
/// bridge); the files are never changed. Each track has its own depth (0 dB =
/// off); the shared detector sliders show once either depth is on.
class DuckingControls extends StatelessWidget {
  const DuckingControls({super.key, required this.e});
  final EngineController e;

  @override
  Widget build(BuildContext context) {
    final d = (e.config['ducking'] as Map?)?.cast<String, dynamic>() ?? <String, dynamic>{};
    double v(String k, double def) => (d[k] as num?)?.toDouble() ?? def;
    void set(Map<String, dynamic> p) => e.patchConfig({'ducking': p});
    final depthA = v('depth_a_db', 0);
    final depthB = v('depth_b_db', 0);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SectionTitle('Duck the tracks under the bridge'),
        SliderField(
          label: 'Track A depth (0 = off)',
          value: depthA,
          min: 0,
          max: 24,
          decimals: 1,
          unit: ' dB',
          onChanged: (x) => set({'depth_a_db': x}),
        ),
        SliderField(
          label: 'Track B depth (0 = off)',
          value: depthB,
          min: 0,
          max: 24,
          decimals: 1,
          unit: ' dB',
          onChanged: (x) => set({'depth_b_db': x}),
        ),
        if (depthA > 0 || depthB > 0) ...[
          SliderField(
            label: 'Threshold',
            value: v('threshold_db', -30),
            min: -60,
            max: 0,
            decimals: 1,
            unit: ' dB',
            onChanged: (x) => set({'threshold_db': x}),
          ),
          SliderField(
            label: 'Ratio',
            value: v('ratio', 4),
            min: 1,
            max: 20,
            decimals: 1,
            unit: ' : 1',
            onChanged: (x) => set({'ratio': x}),
          ),
          SliderField(
            label: 'Attack',
            value: v('attack_ms', 5),
            min: 0,
            max: 100,
            decimals: 0,
            unit: ' ms',
            onChanged: (x) => set({'attack_ms': x}),
          ),
          SliderField(
            label: 'Release',
            value: v('release_ms', 180),
            min: 10,
            max: 1000,
            decimals: 0,
            unit: ' ms',
            onChanged: (x) => set({'release_ms': x}),
          ),
        ],
      ],
    );
  }
}
