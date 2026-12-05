import 'package:flutter/material.dart';

import '../theme.dart';
import '../widgets/panel_frame.dart';

/// Placeholder: implemented by the UI agents (see docs/ARCHITECTURE.md §5).
class TransitionTimelinePanel extends StatelessWidget {
  const TransitionTimelinePanel({super.key});

  @override
  Widget build(BuildContext context) {
    return const PanelFrame(
      title: 'Transition timeline',
      child: Center(
        child: Text('Transition timeline — pending', style: TextStyle(color: RbColors.textFaint)),
      ),
    );
  }
}
