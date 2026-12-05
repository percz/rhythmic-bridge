/// Allowed range for a draggable timeline value, in seconds relative to the
/// transition start (the config's convention).
///
/// Voices may enter anywhere in the transition and play on into the
/// post-roll, where Track B continues alone; exports cover the post-roll, so
/// nothing is lost. The morph window and Track B's launch must stay inside
/// the transition (the engine validates that).
(double, double) handleLimits(String id, Map<String, dynamic> config) {
  num? n(Map? m, String k) => m?[k] as num?;
  final tl = config['timeline'] as Map?;
  final duration = (n(tl, 'duration') ?? 16).toDouble();
  final post = (n(tl, 'post_roll') ?? 8).toDouble();
  final parts = id.split('.');
  final voice = config[parts.first] as Map?;
  switch (id) {
    case 'primary.entrance':
    case 'secondary.entrance':
      return (0, (n(voice, 'exit') ?? duration).toDouble());
    case 'primary.exit':
    case 'secondary.exit':
      return ((n(voice, 'entrance') ?? 0).toDouble(), duration + post);
    case 'timeline.morph_start':
      return (0, (n(tl, 'morph_end') ?? duration).toDouble());
    case 'timeline.morph_end':
      return ((n(tl, 'morph_start') ?? 0).toDouble(), duration);
    default:
      return (0, duration);
  }
}

/// `rel` clamped to [handleLimits].
double clampHandle(String id, double rel, Map<String, dynamic> config) {
  final (lo, hi) = handleLimits(id, config);
  return rel.clamp(lo, hi < lo ? lo : hi).toDouble();
}
