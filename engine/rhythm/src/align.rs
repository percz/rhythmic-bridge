//! Alignment helpers: choosing a rotation that lands pulses on reference
//! onsets, and comparing two patterns.

use rb_core::Pattern;

/// The rotation in `0..n` that puts the most active steps within a quarter of
/// a step of a reference pulse. Reference pulses are absolute seconds; only
/// those inside `[cycle_start, cycle_start + cycle_len)` are used. Ties go to
/// the smallest rotation; 0 when nothing applies.
pub fn best_rotation(pattern: &Pattern, cycle_start: f64, cycle_len: f64, pulse_times: &[f64]) -> i32 {
    let n = pattern.len();
    if n == 0 || !(cycle_len.is_finite() && cycle_len > 0.0) {
        return 0;
    }
    let step_len = cycle_len / n as f64;
    // Fractional step positions of the reference pulses inside this cycle.
    let refs: Vec<f64> = pulse_times
        .iter()
        .filter(|t| t.is_finite() && **t >= cycle_start && **t < cycle_start + cycle_len)
        .map(|t| (t - cycle_start) / step_len)
        .collect();
    if refs.is_empty() || pattern.pulses() == 0 {
        return 0;
    }
    let mut best = (0usize, 0usize);
    for r in 0..n {
        let mut hits = 0usize;
        for (i, s) in pattern.steps.iter().enumerate() {
            if !s.active {
                continue;
            }
            let pos = ((i + r) % n) as f64;
            let hit = refs.iter().any(|&p| {
                let d = (p - pos).abs();
                d.min(n as f64 - d) <= 0.25
            });
            if hit {
                hits += 1;
            }
        }
        if hits > best.1 {
            best = (r, hits);
        }
    }
    best.0 as i32
}

/// Similarity of two patterns in 0..1: the Jaccard index of their pulse
/// positions on a common grid (the longer pattern's step count; the shorter
/// pattern's pulses are placed at their positions in the cycle, see
/// `resample_pattern`). Two patterns with no pulses are identical (1.0).
pub fn pattern_similarity(a: &Pattern, b: &Pattern) -> f64 {
    let n = a.len().max(b.len());
    if n == 0 {
        return 1.0;
    }
    let ra = crate::extracted::resample_pattern(a, n as u32);
    let rb = crate::extracted::resample_pattern(b, n as u32);
    let at = |p: &Pattern, j: usize| p.steps.get(j).map(|s| s.active).unwrap_or(false);
    let (mut inter, mut union) = (0usize, 0usize);
    for j in 0..n {
        let (x, y) = (at(&ra, j), at(&rb, j));
        if x && y {
            inter += 1;
        }
        if x || y {
            union += 1;
        }
    }
    if union == 0 {
        1.0
    } else {
        inter as f64 / union as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patterns::euclidean;

    #[test]
    fn finds_rotation_onto_reference_pulses() {
        // E(4,16) has pulses on steps 0,4,8,12. Reference pulses sit on steps 2,6,10,14.
        let p = euclidean(4, 16, 0).unwrap();
        let cycle_start = 100.0;
        let cycle_len = 2.0;
        let refs: Vec<f64> = [2, 6, 10, 14].iter().map(|&s| cycle_start + s as f64 * cycle_len / 16.0).collect();
        assert_eq!(best_rotation(&p, cycle_start, cycle_len, &refs), 2);
        // Already aligned: rotation 0.
        let aligned: Vec<f64> = [0, 4, 8, 12].iter().map(|&s| cycle_start + s as f64 * cycle_len / 16.0).collect();
        assert_eq!(best_rotation(&p, cycle_start, cycle_len, &aligned), 0);
        // Nothing to align to.
        assert_eq!(best_rotation(&p, cycle_start, cycle_len, &[]), 0);
        assert_eq!(best_rotation(&p, cycle_start, 0.0, &refs), 0);
        assert_eq!(best_rotation(&p, cycle_start, cycle_len, &[5.0, 500.0]), 0);
    }

    #[test]
    fn similarity_bounds() {
        let a = euclidean(4, 16, 0).unwrap();
        let b = euclidean(4, 16, 2).unwrap();
        let c = euclidean(8, 16, 0).unwrap();
        assert_eq!(pattern_similarity(&a, &a), 1.0);
        assert_eq!(pattern_similarity(&a, &b), 0.0);
        assert!((pattern_similarity(&a, &c) - 0.5).abs() < 1e-12);
        // Different step counts, same pulse positions in the cycle: identical.
        let d = euclidean(4, 8, 0).unwrap();
        assert_eq!(pattern_similarity(&a, &d), 1.0);
        // Half-time against the original shares every other pulse.
        let e = euclidean(2, 8, 0).unwrap();
        assert!((pattern_similarity(&a, &e) - 0.5).abs() < 1e-12);
        assert_eq!(pattern_similarity(&Pattern::default(), &Pattern::default()), 1.0);
        assert_eq!(pattern_similarity(&Pattern::default(), &a), 0.0);
    }
}
