import 'package:flutter/material.dart';

import '../theme.dart';

/// Compact labelled slider with a value readout.
class SliderField extends StatelessWidget {
  const SliderField({
    super.key,
    required this.label,
    required this.value,
    required this.min,
    required this.max,
    required this.onChanged,
    this.unit = '',
    this.decimals = 2,
    this.divisions,
    this.lock,
  });

  final String label;
  final double value;
  final double min;
  final double max;
  final ValueChanged<double> onChanged;
  final String unit;
  final int decimals;
  final int? divisions;
  final Widget? lock;

  @override
  Widget build(BuildContext context) {
    final v = value.isFinite ? value.clamp(min, max).toDouble() : min;
    return SizedBox(
      height: 26,
      child: Row(
        children: [
          SizedBox(
            width: 86,
            child: Text(label, style: Theme.of(context).textTheme.bodySmall, overflow: TextOverflow.ellipsis),
          ),
          Expanded(
            child: Slider(value: v, min: min, max: max, divisions: divisions, onChanged: onChanged),
          ),
          SizedBox(
            width: 58,
            child: Text(
              '${v.toStringAsFixed(decimals)}$unit',
              textAlign: TextAlign.right,
              style: const TextStyle(fontSize: 11, fontFeatures: [FontFeature.tabularFigures()]),
            ),
          ),
          ?lock,
        ],
      ),
    );
  }
}

/// Labelled integer stepper.
class StepperField extends StatelessWidget {
  const StepperField({
    super.key,
    required this.label,
    required this.value,
    required this.min,
    required this.max,
    required this.onChanged,
    this.lock,
    this.suffix,
  });
  final String label;
  final int value;
  final int min;
  final int max;
  final ValueChanged<int> onChanged;
  final Widget? lock;
  final String? suffix;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      height: 28,
      child: Row(
        children: [
          SizedBox(width: 86, child: Text(label, style: Theme.of(context).textTheme.bodySmall)),
          IconButton(
            visualDensity: VisualDensity.compact,
            iconSize: 14,
            icon: const Icon(Icons.remove),
            onPressed: value > min ? () => onChanged(value - 1) : null,
          ),
          SizedBox(
            width: 30,
            child: Text('$value', textAlign: TextAlign.center, style: const TextStyle(fontSize: 12)),
          ),
          IconButton(
            visualDensity: VisualDensity.compact,
            iconSize: 14,
            icon: const Icon(Icons.add),
            onPressed: value < max ? () => onChanged(value + 1) : null,
          ),
          if (suffix != null)
            Expanded(
              child: Text(suffix!, style: Theme.of(context).textTheme.bodySmall, overflow: TextOverflow.ellipsis),
            )
          else
            const Spacer(),
          ?lock,
        ],
      ),
    );
  }
}

/// Labelled dropdown.
class DropField<T> extends StatelessWidget {
  const DropField({super.key, required this.label, required this.value, required this.items, required this.onChanged});
  final String label;
  final T value;
  final List<(T, String)> items;
  final ValueChanged<T> onChanged;

  @override
  Widget build(BuildContext context) {
    final has = items.any((i) => i.$1 == value);
    return SizedBox(
      height: 28,
      child: Row(
        children: [
          SizedBox(width: 86, child: Text(label, style: Theme.of(context).textTheme.bodySmall)),
          Expanded(
            child: DropdownButton<T>(
              value: has ? value : null,
              isExpanded: true,
              isDense: true,
              style: const TextStyle(fontSize: 11, color: RbColors.text),
              items: [
                for (final (v, l) in items)
                  DropdownMenuItem(
                    value: v,
                    child: Text(l, overflow: TextOverflow.ellipsis),
                  ),
              ],
              onChanged: (v) => v == null ? null : onChanged(v),
            ),
          ),
        ],
      ),
    );
  }
}

/// Labelled switch.
class SwitchField extends StatelessWidget {
  const SwitchField({super.key, required this.label, required this.value, required this.onChanged});
  final String label;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      height: 28,
      child: Row(
        children: [
          Expanded(child: Text(label, style: Theme.of(context).textTheme.bodySmall)),
          Transform.scale(
            scale: 0.7,
            child: Switch(value: value, onChanged: onChanged),
          ),
        ],
      ),
    );
  }
}

/// Small lock toggle.
class LockIcon extends StatelessWidget {
  const LockIcon({super.key, required this.locked, required this.onChanged, this.tooltip = 'Lock: keep this when regenerating'});
  final bool locked;
  final ValueChanged<bool> onChanged;
  final String tooltip;

  @override
  Widget build(BuildContext context) {
    return IconButton(
      tooltip: tooltip,
      visualDensity: VisualDensity.compact,
      iconSize: 13,
      icon: Icon(locked ? Icons.lock : Icons.lock_open, color: locked ? RbColors.secondary : RbColors.textFaint),
      onPressed: () => onChanged(!locked),
    );
  }
}

/// Section heading.
class SectionTitle extends StatelessWidget {
  const SectionTitle(this.text, {super.key});
  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(top: 10, bottom: 2),
    child: Text(text.toUpperCase(), style: Theme.of(context).textTheme.labelSmall?.copyWith(color: RbColors.primary)),
  );
}
