//! Patterns extracted from detected onsets, and step-count resampling.

use rb_core::{Pattern, PatternKind, Step};

/// Fold onset times into one period and quantise them to `steps` bins.
///
/// Every onset is reduced modulo `period_len` (relative to `period_start`) and
/// assigned to the nearest step (wrapping). The weight of a step is its count
/// divided by the largest count; a step is active when its weight is at least
/// 0.4 and accented at 0.85 or more, and its velocity is the weight. The kind
/// is `Extracted` with an empty component id (the caller fills it in).
///
/// Empty onsets, `steps == 0`, a non-finite `period_start` or a non-positive
/// (or non-finite) period give `steps` inactive steps.
pub fn extracted_pattern(onsets: &[f64], period_start: f64, period_len: f64, steps: u32) -> Pattern {
    let n = steps.min(crate::MAX_STEPS) as usize;
    let kind = PatternKind::Extracted { component_id: String::new() };
    if n == 0 || onsets.is_empty() || !period_start.is_finite() || !(period_len.is_finite() && period_len > 0.0) {
        return Pattern { steps: vec![Step::off(); n], kind };
    }
    let mut counts = vec![0u32; n];
    for &t in onsets {
        if !t.is_finite() {
            continue;
        }
        let pos = (t - period_start).rem_euclid(period_len) / period_len; // 0..1
        let bin = ((pos * n as f64).round() as usize) % n;
        counts[bin] += 1;
    }
    let max = counts.iter().copied().max().unwrap_or(0);
    if max == 0 {
        return Pattern { steps: vec![Step::off(); n], kind };
    }
    let steps = counts
        .iter()
        .map(|&c| {
            let w = c as f32 / max as f32;
            Step { active: w >= 0.4, accent: w >= 0.85, velocity: if w >= 0.4 { w } else { 1.0 }, level: 1.0 }
        })
        .collect();
    Pattern { steps, kind }
}

/// Resample a pattern to `steps` steps, keeping every pulse at its position
/// in the cycle: source step `i` lands on step `round(i · steps / len)`
/// (wrapping). Going to a finer grid therefore never duplicates pulses, and
/// going to a coarser grid merges pulses that fall on the same step (accent
/// if any was accented, the largest velocity). The kind is preserved for
/// `Extracted` patterns and becomes `Custom` for anything else whose length
/// changes. `steps == 0` or an empty source returns the source unchanged.
pub fn resample_pattern(pattern: &Pattern, steps: u32) -> Pattern {
    let len = pattern.steps.len();
    let n = steps.min(crate::MAX_STEPS) as usize;
    if n == 0 || len == 0 || n == len {
        return pattern.clone();
    }
    let mut out = vec![Step::off(); n];
    for (i, s) in pattern.steps.iter().enumerate() {
        if !s.active {
            continue;
        }
        let j = ((i as f64 * n as f64 / len as f64) + 0.5).floor() as usize % n;
        let dst = &mut out[j];
        if dst.active {
            dst.accent |= s.accent;
            dst.velocity = dst.velocity.max(s.velocity);
        } else {
            *dst = *s;
        }
    }
    let kind = match &pattern.kind {
        PatternKind::Extracted { component_id } => PatternKind::Extracted { component_id: component_id.clone() },
        _ => PatternKind::Custom,
    };
    Pattern { steps: out, kind }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_onsets_over_repeated_bars() {
        // Kick on beats 1 and 3, snare-like hit on beat 2 only every other bar; bar = 2 s.
        let mut onsets = Vec::new();
        for bar in 0..4 {
            let t0 = 10.0 + bar as f64 * 2.0;
            onsets.push(t0);
            onsets.push(t0 + 1.0);
            if bar % 2 == 0 {
                onsets.push(t0 + 0.5);
            }
            if bar == 3 {
                onsets.push(t0 + 1.5); // a one-off that should not become a step
            }
        }
        let p = extracted_pattern(&onsets, 10.0, 2.0, 16);
        assert_eq!(p.len(), 16);
        assert!(p.steps[0].active && p.steps[0].accent);
        assert!(p.steps[8].active && p.steps[8].accent);
        assert!(p.steps[4].active && !p.steps[4].accent); // weight 0.5
        assert!(!p.steps[12].active); // weight 0.25
        assert_eq!(p.pulses(), 3);
        assert!(matches!(p.kind, PatternKind::Extracted { .. }));
    }

    #[test]
    fn wraps_late_onsets_to_step_zero() {
        let p = extracted_pattern(&[1.99, 3.99, 5.99], 0.0, 2.0, 8);
        assert!(p.steps[0].active);
        assert_eq!(p.pulses(), 1);
    }

    #[test]
    fn degenerate_inputs() {
        assert_eq!(extracted_pattern(&[], 0.0, 2.0, 8).pulses(), 0);
        assert_eq!(extracted_pattern(&[], 0.0, 2.0, 8).len(), 8);
        assert_eq!(extracted_pattern(&[1.0], 0.0, 0.0, 8).pulses(), 0);
        assert_eq!(extracted_pattern(&[1.0], 0.0, 2.0, 0).len(), 0);
        assert_eq!(extracted_pattern(&[f64::NAN], 0.0, 2.0, 4).pulses(), 0);
    }

    #[test]
    fn resampling() {
        let p = Pattern::from_bools(&[true, false, false, false], PatternKind::Custom);
        let up = resample_pattern(&p, 8);
        assert_eq!(up.ascii(), "x.......");
        let down = resample_pattern(&up, 4);
        assert_eq!(down.ascii(), "x...");
        // Coarser grid merges neighbours: sixteenths 0,1 and 8 become eighths 0,1? no: 0, 1→1 (rounded), 8→4.
        let fine = Pattern::from_bools(&[true, true, false, false, false, false, false, false, true, false, false, false, false, false, false, false], PatternKind::Custom);
        assert_eq!(resample_pattern(&fine, 8).ascii(), "xx..x...");
        assert_eq!(resample_pattern(&fine, 4).ascii(), "x.x.");
        assert_eq!(resample_pattern(&p, 0), p);
        assert_eq!(resample_pattern(&p, 4), p);
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn non_finite_period_start_gives_no_pulses() {
        for start in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let p = extracted_pattern(&[0.5, 1.0, 1.5], start, 2.0, 8);
            assert_eq!(p.len(), 8);
            assert_eq!(p.pulses(), 0, "period_start {start}");
        }
        assert_eq!(extracted_pattern(&[1.0], 0.0, f64::INFINITY, 8).pulses(), 0);
        assert_eq!(extracted_pattern(&[1.0], 0.0, f64::NAN, 8).pulses(), 0);
    }
}
