import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import 'engine/engine.dart';
import 'engine/transport_clock.dart';
import 'panels/candidates_panel.dart';
import 'panels/controls_panel.dart';
import 'panels/rhythm_center_panel.dart';
import 'panels/source_track_panel.dart';
import 'panels/transition_timeline_panel.dart';
import 'panels/transport_bar.dart';
import 'setup_menu.dart';
import 'theme.dart';

/// Five-region layout from the brief: transport on top, source tracks on the
/// left, rhythm visualisation in the centre, musical controls on the right,
/// transition timeline and candidates along the bottom.
class AppShell extends StatefulWidget {
  const AppShell({super.key});

  @override
  State<AppShell> createState() => _AppShellState();
}

class _AppShellState extends State<AppShell> with SingleTickerProviderStateMixin, WidgetsBindingObserver {
  TransportClock? _clock;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      _clock = context.read<TransportClock>()..attach(this);
      SetupMenu.attach(context);
    });
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _clock?.detach();
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    // Stop polling (and repainting) while the window is hidden.
    context.read<TransportClock>().setActive(state == AppLifecycleState.resumed || state == AppLifecycleState.inactive);
  }

  @override
  Widget build(BuildContext context) {
    final engine = context.watch<EngineController>();
    if (engine.initError != null) {
      return Scaffold(
        body: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 720),
            child: Padding(
              padding: const EdgeInsets.all(24),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  const Text('The Rust engine could not be loaded', style: TextStyle(fontSize: 18, fontWeight: FontWeight.w600)),
                  const SizedBox(height: 12),
                  SelectableText(engine.initError!, style: const TextStyle(fontSize: 12, color: RbColors.textDim)),
                  const SizedBox(height: 12),
                  const Text('Build it with  scripts/build_engine.sh  then restart the app.'),
                ],
              ),
            ),
          ),
        ),
      );
    }
    return Scaffold(
      body: Column(
        children: [
          const SizedBox(height: 60, child: TransportBar()),
          Expanded(
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 6),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  const SizedBox(
                    width: 340,
                    child: Column(
                      children: [
                        Expanded(child: SourceTrackPanel(track: 'a')),
                        SizedBox(height: 6),
                        Expanded(child: SourceTrackPanel(track: 'b')),
                      ],
                    ),
                  ),
                  const SizedBox(width: 6),
                  const Expanded(child: RhythmCenterPanel()),
                  const SizedBox(width: 6),
                  const SizedBox(width: 320, child: ControlsPanel()),
                ],
              ),
            ),
          ),
          const SizedBox(height: 6),
          const SizedBox(
            height: 250,
            child: Padding(
              padding: EdgeInsets.symmetric(horizontal: 6),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(child: TransitionTimelinePanel()),
                  SizedBox(width: 6),
                  SizedBox(width: 420, child: CandidatesPanel()),
                ],
              ),
            ),
          ),
          const StatusBar(),
        ],
      ),
    );
  }
}

/// Bottom status line: running job, last error, engine version.
class StatusBar extends StatelessWidget {
  const StatusBar({super.key});

  @override
  Widget build(BuildContext context) {
    final engine = context.watch<EngineController>();
    final busy = engine.busy;
    final err = engine.lastError;
    return Container(
      height: 22,
      padding: const EdgeInsets.symmetric(horizontal: 10),
      decoration: const BoxDecoration(
        border: Border(top: BorderSide(color: RbColors.border)),
      ),
      child: Row(
        children: [
          if (busy != null) ...[
            SizedBox(width: 120, child: LinearProgressIndicator(value: engine.jobProgress > 0 ? engine.jobProgress : null, minHeight: 3)),
            const SizedBox(width: 8),
            Text(busy, style: Theme.of(context).textTheme.bodySmall),
          ] else if (err != null)
            Expanded(
              child: Text(
                err,
                style: const TextStyle(fontSize: 11, color: RbColors.danger),
                overflow: TextOverflow.ellipsis,
              ),
            )
          else if (engine.log.isNotEmpty)
            Expanded(
              child: Text(engine.log.last, style: Theme.of(context).textTheme.bodySmall, overflow: TextOverflow.ellipsis),
            ),
          const Spacer(),
          Text(
            'engine ${engine.version}${engine.hasAudioDevice ? '' : ' · no audio device'}',
            style: Theme.of(context).textTheme.labelSmall,
          ),
        ],
      ),
    );
  }
}
