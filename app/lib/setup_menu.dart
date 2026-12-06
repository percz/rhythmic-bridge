import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';

import 'engine/live_controller.dart';
import 'model/live.dart';
import 'theme.dart';

/// The macOS "Setup" menu (built in `macos/Runner/MainFlutterWindow.swift`):
/// its items arrive here on a method channel and open dialogs.
class SetupMenu {
  static const _channel = MethodChannel('rhythmic_bridge/menu');

  /// Handle menu commands with dialogs shown over [context] (under the MaterialApp).
  static void attach(BuildContext context) {
    _channel.setMethodCallHandler((call) async {
      if (!context.mounted) return;
      switch (call.method) {
        case 'installLiveDevice':
          await _installDevice(context);
        case 'audioInput':
          await showDialog<void>(context: context, builder: (_) => const AudioInputDialog());
      }
    });
  }

  static Future<void> _installDevice(BuildContext context) async {
    final live = context.read<LiveController>();
    final files = await live.installDevice();
    if (!context.mounted) return;
    final small = Theme.of(context).textTheme.bodySmall!;
    await showDialog<void>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Ableton Live device'),
        content: SizedBox(
          width: 520,
          child: files == null
              ? Text(live.error ?? 'The device could not be written.', style: small.copyWith(color: RbColors.danger))
              : Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    const Text('Written:'),
                    for (final f in files) SelectableText(f, style: small),
                    const SizedBox(height: 12),
                    Text(
                      'In Live, find “Rhythmic Bridge Link” in the browser under User Library › Presets › Audio Effects › '
                      'Max Audio Effect › Rhythmic Bridge, and drop it on any track (the Master is fine). Audio passes '
                      'through unchanged. If it was already in the set, remove it and add it again.',
                      style: small,
                    ),
                  ],
                ),
        ),
        actions: [TextButton(onPressed: () => Navigator.pop(ctx), child: const Text('OK'))],
      ),
    );
  }
}

/// Setup › Audio Input for Sampling: the input Track A is recorded from.
class AudioInputDialog extends StatefulWidget {
  const AudioInputDialog({super.key});

  @override
  State<AudioInputDialog> createState() => _AudioInputDialogState();
}

class _AudioInputDialogState extends State<AudioInputDialog> {
  @override
  void initState() {
    super.initState();
    final live = context.read<LiveController>();
    live.activate();
    live.refreshInputs();
  }

  @override
  Widget build(BuildContext context) {
    final live = context.watch<LiveController>();
    final cap = live.status.capture;
    final small = Theme.of(context).textTheme.bodySmall!;
    final device = cap == null ? null : live.inputs.where((d) => d.name == cap.device).firstOrNull;
    final channels = device?.channels ?? cap?.deviceChannels ?? 2;
    return AlertDialog(
      title: const Text('Audio input for sampling'),
      content: SizedBox(
        width: 520,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              'Track A is sampled from this input while it plays in Live. Send its Live track to a loopback device '
              '(for example BlackHole 2ch) and choose that device and channel pair here.',
              style: small,
            ),
            const SizedBox(height: 12),
            Row(
              children: [
                Expanded(
                  child: DropdownButton<String>(
                    isExpanded: true,
                    value: live.inputs.any((d) => d.name == cap?.device) ? cap!.device : null,
                    hint: const Text('Choose an input'),
                    items: [
                      for (final InputDevice d in live.inputs)
                        DropdownMenuItem(
                          value: d.name,
                          child: Text('${d.name} (${d.channels} ch)', overflow: TextOverflow.ellipsis),
                        ),
                    ],
                    onChanged: (v) => v == null ? null : live.openInput(v, 0),
                  ),
                ),
                const SizedBox(width: 12),
                SizedBox(
                  width: 80,
                  child: DropdownButton<int>(
                    isExpanded: true,
                    value: cap?.firstChannel,
                    hint: const Text('Ch'),
                    items: [
                      for (var c = 0; c < channels; c += 2)
                        DropdownMenuItem(value: c, child: Text(c + 1 < channels ? '${c + 1}/${c + 2}' : '${c + 1}')),
                    ],
                    onChanged: (v) => cap == null || v == null ? null : live.openInput(cap.device, v),
                  ),
                ),
                IconButton(tooltip: 'List the inputs again', onPressed: live.refreshInputs, icon: const Icon(Icons.refresh, size: 18)),
              ],
            ),
            if (cap != null) ...[
              const SizedBox(height: 8),
              SizedBox(
                height: 4,
                child: LinearProgressIndicator(
                  value: cap.peak.clamp(0.0, 1.0),
                  backgroundColor: RbColors.grid,
                  color: cap.error || cap.peak > 0.95 ? RbColors.danger : RbColors.ok,
                ),
              ),
              const SizedBox(height: 4),
              Text(cap.error ? 'The input stream reported an error.' : 'Input level', style: small),
            ],
            if (live.error != null) Text(live.error!, style: small.copyWith(color: RbColors.danger)),
          ],
        ),
      ),
      actions: [
        if (cap != null) TextButton(onPressed: live.closeInput, child: const Text('Close input')),
        TextButton(onPressed: () => Navigator.pop(context), child: const Text('Done')),
      ],
    );
  }
}
