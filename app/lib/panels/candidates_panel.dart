import 'package:flutter/material.dart';

import '../theme.dart';
import '../widgets/panel_frame.dart';

/// Placeholder: implemented by the UI agents (see docs/ARCHITECTURE.md §5).
class CandidatesPanel extends StatelessWidget {
  const CandidatesPanel({super.key});

  @override
  Widget build(BuildContext context) {
    return const PanelFrame(
      title: 'Candidates and export',
      child: Center(child: Text('Candidates and export — pending', style: TextStyle(color: RbColors.textFaint))),
    );
  }
}
