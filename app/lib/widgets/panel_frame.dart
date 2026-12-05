import 'package:flutter/material.dart';

import '../theme.dart';

/// Standard framed panel: a thin title bar with optional trailing actions and
/// a body. Every panel in the layout uses this so the app reads as one tool.
class PanelFrame extends StatelessWidget {
  const PanelFrame({
    super.key,
    required this.title,
    required this.child,
    this.accent,
    this.actions = const [],
    this.padding = const EdgeInsets.all(8),
  });

  final String title;
  final Widget child;
  final Color? accent;
  final List<Widget> actions;
  final EdgeInsets padding;

  @override
  Widget build(BuildContext context) {
    return Container(
      decoration: BoxDecoration(
        color: RbColors.panel,
        border: Border.all(color: RbColors.border),
        borderRadius: BorderRadius.circular(6),
      ),
      clipBehavior: Clip.antiAlias,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Container(
            height: 26,
            padding: const EdgeInsets.symmetric(horizontal: 8),
            decoration: const BoxDecoration(
              color: RbColors.panelRaised,
              border: Border(bottom: BorderSide(color: RbColors.border)),
            ),
            child: Row(
              children: [
                if (accent != null) ...[
                  Container(
                    width: 8,
                    height: 8,
                    decoration: BoxDecoration(color: accent, shape: BoxShape.circle),
                  ),
                  const SizedBox(width: 6),
                ],
                Expanded(
                  child: Text(title.toUpperCase(), style: Theme.of(context).textTheme.labelSmall, overflow: TextOverflow.ellipsis),
                ),
                ...actions,
              ],
            ),
          ),
          Expanded(
            child: Material(
              type: MaterialType.transparency,
              child: Padding(padding: padding, child: child),
            ),
          ),
        ],
      ),
    );
  }
}
