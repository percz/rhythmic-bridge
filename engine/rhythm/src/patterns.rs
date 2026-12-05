//! Pattern construction: Euclidean patterns with rotation, straight pulses,
//! polymetric patterns, presets and accent policies.

use crate::bjorklund::bjorklund;
use rb_core::{AccentMode, Pattern, PatternKind, RbError, RbResult, Step};

/// `E(pulses, steps)` rotated to the RIGHT by `rotation` steps
/// (`out[(i + rotation) mod steps] = base[i]`), which is the convention of
/// Strudel's `euclidRot`. Any `i32` rotation is accepted and stored reduced
/// to `0..steps`.
pub fn euclidean(pulses: u32, steps: u32, rotation: i32) -> RbResult<Pattern> {
    let base = bjorklund(pulses, steps)?;
    let n = steps as usize;
    let r = (rotation as i64).rem_euclid(steps as i64) as usize;
    let mut out = vec![false; n];
    for (i, &b) in base.iter().enumerate() {
        out[(i + r) % n] = b;
    }
    Ok(Pattern::from_bools(&out, PatternKind::Euclidean { pulses, steps, rotation: r as i32 }))
}

/// Rotate any pattern to the right by `rotation` steps, keeping its kind
/// (the rotation field of a Euclidean kind is updated).
pub fn rotate(pattern: &Pattern, rotation: i32) -> Pattern {
    let n = pattern.steps.len();
    if n == 0 {
        return pattern.clone();
    }
    let r = (rotation as i64).rem_euclid(n as i64) as usize;
    if r == 0 {
        return pattern.clone();
    }
    let mut steps = vec![Step::default(); n];
    for (i, s) in pattern.steps.iter().enumerate() {
        steps[(i + r) % n] = *s;
    }
    let kind = match &pattern.kind {
        PatternKind::Euclidean { pulses, steps: st, rotation: r0 } => PatternKind::Euclidean {
            pulses: *pulses,
            steps: *st,
            rotation: (*r0 as i64 + rotation as i64).rem_euclid(n as i64) as i32,
        },
        other => other.clone(),
    };
    Pattern { steps, kind }
}

/// Evenly spaced pulses: every step is a pulse (N = K). `straight(0)` is a
/// single silent step.
pub fn straight(pulses: u32) -> Pattern {
    let n = pulses.clamp(1, crate::MAX_STEPS) as usize;
    let on = pulses > 0;
    Pattern::from_bools(&vec![on; n], PatternKind::Straight { pulses: pulses.min(crate::MAX_STEPS) })
}

/// A Euclidean distribution of `pulses` over `steps` that spans `beats`
/// virtual beats (the caller derives the cycle length from `beats`).
pub fn polymetric(pulses: u32, steps: u32, beats: f64) -> RbResult<Pattern> {
    if !(beats.is_finite() && beats > 0.0) {
        return Err(RbError::invalid("polymetric beats must be positive"));
    }
    let bools = bjorklund(pulses, steps)?;
    Ok(Pattern::from_bools(&bools, PatternKind::Polymetric { pulses, steps, beats }))
}

/// A named Euclidean preset.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EuclidPreset {
    /// Display name, e.g. `E(3,8)`.
    pub name: String,
    /// Pulses K.
    pub pulses: u32,
    /// Steps N.
    pub steps: u32,
}

/// Common presets (section 10 of the brief plus a few classics).
pub fn presets() -> Vec<EuclidPreset> {
    [(3, 8), (5, 8), (7, 12), (5, 16), (7, 16), (11, 16), (12, 16), (2, 5), (3, 7), (4, 9), (9, 16), (13, 24)]
        .iter()
        .map(|&(pulses, steps)| EuclidPreset { name: format!("E({pulses},{steps})"), pulses, steps })
        .collect()
}

/// Set the accent flags of a pattern according to `mode`.
///
/// * `None` clears every accent.
/// * `CycleStart` accents the first active step only.
/// * `Beats` accents active steps whose index is a multiple of
///   `max(1, round(steps_per_beat))`.
/// * `Alternate` accents every other active step (1st, 3rd, ...).
pub fn apply_accents(pattern: &mut Pattern, mode: AccentMode, steps_per_beat: f64) {
    for s in &mut pattern.steps {
        s.accent = false;
    }
    match mode {
        AccentMode::None => {}
        AccentMode::CycleStart => {
            if let Some(s) = pattern.steps.iter_mut().find(|s| s.active) {
                s.accent = true;
            }
        }
        AccentMode::Beats => {
            let spb = if steps_per_beat.is_finite() { steps_per_beat.round().max(1.0) as usize } else { 1 };
            for (i, s) in pattern.steps.iter_mut().enumerate() {
                if s.active && i % spb == 0 {
                    s.accent = true;
                }
            }
        }
        AccentMode::Alternate => {
            for (k, s) in pattern.steps.iter_mut().filter(|s| s.active).enumerate() {
                if k % 2 == 0 {
                    s.accent = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_moves_right() {
        assert_eq!(euclidean(3, 8, 0).unwrap().ascii(), "x..x..x.");
        assert_eq!(euclidean(3, 8, 1).unwrap().ascii(), ".x..x..x");
        assert_eq!(euclidean(3, 8, 2).unwrap().ascii(), "x.x..x..");
        assert_eq!(euclidean(3, 8, -1).unwrap().ascii(), "..x..x.x");
        assert_eq!(euclidean(3, 8, 8).unwrap().ascii(), "x..x..x.");
        assert_eq!(euclidean(3, 8, i32::MIN).unwrap().len(), 8);
        let p = euclidean(3, 8, 9).unwrap();
        assert_eq!(p.kind, PatternKind::Euclidean { pulses: 3, steps: 8, rotation: 1 });
    }

    #[test]
    fn rotate_matches_euclidean_rotation() {
        let base = euclidean(5, 16, 0).unwrap();
        for r in -20..20 {
            let a = rotate(&base, r);
            let b = euclidean(5, 16, r).unwrap();
            assert_eq!(a, b, "rotation {r}");
        }
        assert_eq!(rotate(&Pattern::default(), 3), Pattern::default());
    }

    #[test]
    fn straight_and_polymetric() {
        let s = straight(6);
        assert_eq!(s.ascii(), "xxxxxx");
        assert_eq!(s.kind, PatternKind::Straight { pulses: 6 });
        assert_eq!(straight(0).pulses(), 0);
        let p = polymetric(3, 5, 4.0).unwrap();
        assert_eq!(p.ascii(), "x.x.x");
        assert!(polymetric(3, 5, 0.0).is_err());
        assert!(polymetric(6, 5, 4.0).is_err());
    }

    #[test]
    fn presets_are_valid() {
        let p = presets();
        assert!(p.len() >= 7);
        for preset in &p {
            assert!(euclidean(preset.pulses, preset.steps, 0).is_ok());
        }
        for name in ["E(3,8)", "E(5,8)", "E(7,12)", "E(5,16)", "E(7,16)", "E(11,16)", "E(12,16)"] {
            assert!(p.iter().any(|x| x.name == name), "{name}");
        }
    }

    #[test]
    fn accent_modes() {
        let mut p = euclidean(4, 16, 2).unwrap(); // ..x...x...x...x.
        apply_accents(&mut p, AccentMode::CycleStart, 4.0);
        assert_eq!(p.ascii(), "..X...x...x...x.");
        apply_accents(&mut p, AccentMode::Alternate, 4.0);
        assert_eq!(p.ascii(), "..X...x...X...x.");
        apply_accents(&mut p, AccentMode::None, 4.0);
        assert_eq!(p.ascii(), "..x...x...x...x.");
        let mut q = euclidean(8, 16, 0).unwrap(); // x.x.x.x.x.x.x.x.
        apply_accents(&mut q, AccentMode::Beats, 4.0);
        assert_eq!(q.ascii(), "X.x.X.x.X.x.X.x.");
        apply_accents(&mut q, AccentMode::Beats, f64::NAN);
        assert_eq!(q.ascii(), "X.X.X.X.X.X.X.X.");
    }
}
