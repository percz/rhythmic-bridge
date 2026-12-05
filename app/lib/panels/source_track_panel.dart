import 'package:flutter/material.dart';

import '../theme.dart';
import '../widgets/panel_frame.dart';

/// Placeholder: implemented by the UI agents (see docs/ARCHITECTURE.md §5).
class SourceTrackPanel extends StatelessWidget {
  const SourceTrackPanel({super.key, required this.track});

  /// 'a' or 'b'.
  final String track;

  @override
  Widget build(BuildContext context) {
    return PanelFrame(
      title: 'Track ${track.toUpperCase()}',
      accent: track == 'a' ? RbColors.trackA : RbColors.trackB,
      child: const Center(
        child: Text('Source track — pending', style: TextStyle(color: RbColors.textFaint)),
      ),
    );
  }
}
