//! Counter-rhythm pulse counts (section 12 of the brief).

use rb_core::Ratio;

/// `K2 = max(1, round(K1 × ratio))`.
pub fn counter_pulses(primary_pulses: u32, ratio: Ratio) -> u32 {
    let k = (primary_pulses as f64 * ratio.value()).round();
    if k.is_finite() && k >= 1.0 {
        k.min(u32::MAX as f64) as u32
    } else {
        1
    }
}

/// The ratio actually produced after integer rounding, `K2 / K1`
/// (0 when the primary has no pulses).
pub fn actual_ratio(primary_pulses: u32, counter_pulses: u32) -> f64 {
    if primary_pulses == 0 {
        0.0
    } else {
        counter_pulses as f64 / primary_pulses as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_two_thirds() {
        let r = Ratio::default();
        assert_eq!(counter_pulses(12, r), 8);
        assert_eq!(counter_pulses(10, r), 7);
        assert_eq!(counter_pulses(8, r), 5);
        assert_eq!(counter_pulses(1, r), 1);
        assert_eq!(counter_pulses(0, r), 1);
        assert!((actual_ratio(12, 8) - 2.0 / 3.0).abs() < 1e-12);
        assert!((actual_ratio(10, 7) - 0.7).abs() < 1e-12);
        assert_eq!(actual_ratio(0, 3), 0.0);
    }

    #[test]
    fn preset_ratios() {
        assert_eq!(counter_pulses(12, Ratio::new(1, 3)), 4);
        assert_eq!(counter_pulses(12, Ratio::new(1, 2)), 6);
        assert_eq!(counter_pulses(12, Ratio::new(3, 4)), 9);
        assert_eq!(counter_pulses(12, Ratio::new(1, 1)), 12);
        assert_eq!(counter_pulses(12, Ratio::new(0, 1)), 1);
    }
}
