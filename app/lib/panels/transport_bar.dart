import 'package:flutter/material.dart';

import '../theme.dart';
import '../widgets/panel_frame.dart';

/// Placeholder: implemented by the UI agents (see docs/ARCHITECTURE.md §5).
class TransportBar extends StatelessWidget {
  const TransportBar({super.key});

  @override
  Widget build(BuildContext context) {
    return const PanelFrame(
      title: 'Transport',
      child: Center(child: Text('Transport — pending', style: TextStyle(color: RbColors.textFaint))),
    );
  }
}
