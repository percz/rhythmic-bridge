import 'package:flutter/material.dart';

import '../theme.dart';
import '../widgets/panel_frame.dart';

/// Placeholder: implemented by the UI agents (see docs/ARCHITECTURE.md §5).
class RhythmCenterPanel extends StatelessWidget {
  const RhythmCenterPanel({super.key});

  @override
  Widget build(BuildContext context) {
    return const PanelFrame(
      title: 'Rhythm visualisation',
      child: Center(child: Text('Rhythm visualisation — pending', style: TextStyle(color: RbColors.textFaint))),
    );
  }
}
