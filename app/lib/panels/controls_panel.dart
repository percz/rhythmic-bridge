import 'package:flutter/material.dart';

import '../theme.dart';
import '../widgets/panel_frame.dart';

/// Placeholder: implemented by the UI agents (see docs/ARCHITECTURE.md §5).
class ControlsPanel extends StatelessWidget {
  const ControlsPanel({super.key});

  @override
  Widget build(BuildContext context) {
    return const PanelFrame(
      title: 'Musical controls',
      child: Center(
        child: Text('Musical controls — pending', style: TextStyle(color: RbColors.textFaint)),
      ),
    );
  }
}
