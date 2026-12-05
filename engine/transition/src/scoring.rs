//! The interpretable heuristic score of a rhythmic relationship
//! (section 18 of the brief). It orders candidates; it is not a measurement
//! of musical quality.

use rb_core::{ScoreBreakdown, SimpleRatio};

/// Rhythmic compatibility in 0..1:
/// `max(exp(−d / 0.25), 0.85 · exp(−deviation / 0.04) · 2 / (num + den))`
/// where `d = |log2(fb / fa)|` and the second term rewards closeness to a
/// simple ratio other than 1:1 (simpler ratios score higher). An exact 1:1
/// scores 1.0, a 5.6 % difference about 0.72, an exact 2:3 about 0.34.
pub fn rhythmic_score(log_distance: f64, simple: Option<&SimpleRatio>) -> f64 {
    let near = if log_distance.is_finite() { (-log_distance / 0.25).exp() } else { 0.0 };
    let ratio = match simple {
        Some(r) if !(r.num == r.den) && r.deviation.is_finite() => 0.85 * (-r.deviation / 0.04).exp() * 2.0 / (r.num + r.den) as f64,
        _ => 0.0,
    };
    near.max(ratio).clamp(0.0, 1.0)
}

fn parse_key(key: &str) -> Option<(i32, bool)> {
    let mut parts = key.split_whitespace();
    let tonic = parts.next()?;
    let mode = parts.next()?;
    let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let pc = names.iter().position(|n| n.eq_ignore_ascii_case(tonic))? as i32;
    Some((pc, mode.eq_ignore_ascii_case("minor")))
}

/// Compatibility of two key names such as "A minor" and "C major": same key
/// 1.0, relative major/minor 0.85, tonics a fifth apart in the same mode 0.6,
/// otherwise 0.25. `None` when either key cannot be parsed.
pub fn key_compatibility(a: &str, b: &str) -> Option<f64> {
    let (pa, ma) = parse_key(a)?;
    let (pb, mb) = parse_key(b)?;
    let d = (pb - pa).rem_euclid(12);
    Some(if pa == pb && ma == mb {
        1.0
    } else if ma != mb && ((ma && d == 3) || (!ma && d == 9)) {
        0.85
    } else if ma == mb && (d == 5 || d == 7) {
        0.6
    } else {
        0.25
    })
}

/// Combine the features of a relationship with the default weights,
/// renormalised over the features that are available.
pub fn score_relationship(
    log_distance: f64,
    simple: Option<&SimpleRatio>,
    phase: f64,
    accent: Option<f64>,
    strength_a: f64,
    strength_b: f64,
    harmonic: Option<f64>,
) -> ScoreBreakdown {
    let energy = 1.0 - (strength_a.clamp(0.0, 1.0) - strength_b.clamp(0.0, 1.0)).abs();
    ScoreBreakdown::compute(Some(rhythmic_score(log_distance, simple)), Some(phase.clamp(0.0, 1.0)), accent, Some(energy), harmonic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::{closest_simple_ratio, log_distance};

    #[test]
    fn rhythmic_score_reference_values() {
        let same = log_distance(6.0, 6.0);
        assert!((rhythmic_score(same, closest_simple_ratio(6.0, 6.0).as_ref()) - 1.0).abs() < 1e-12);
        let fb = 170.0 / 30.0;
        let s = rhythmic_score(log_distance(6.0, fb), closest_simple_ratio(6.0, fb).as_ref());
        assert!((s - 0.72).abs() < 0.02, "{s}");
        let s = rhythmic_score(log_distance(4.0, 6.0), closest_simple_ratio(4.0, 6.0).as_ref());
        assert!((s - 0.34).abs() < 0.01, "{s}");
        assert_eq!(rhythmic_score(f64::INFINITY, None), 0.0);
    }

    #[test]
    fn key_rules() {
        assert_eq!(key_compatibility("A minor", "A minor"), Some(1.0));
        assert_eq!(key_compatibility("A minor", "C major"), Some(0.85));
        assert_eq!(key_compatibility("C major", "A minor"), Some(0.85));
        assert_eq!(key_compatibility("A minor", "E minor"), Some(0.6));
        assert_eq!(key_compatibility("A minor", "D minor"), Some(0.6));
        assert_eq!(key_compatibility("A minor", "F# major"), Some(0.25));
        assert_eq!(key_compatibility("nonsense", "A minor"), None);
    }

    #[test]
    fn weights_renormalise() {
        let s = score_relationship(0.0, None, 1.0, None, 1.0, 1.0, None);
        assert!((s.total - 1.0).abs() < 1e-12);
        assert_eq!(s.weights.len(), 3);
    }
}
