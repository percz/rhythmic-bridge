//! The master clock of a voice: morph progress, instantaneous frequency and
//! virtual BPM, and the tabulated phase integral.

use rb_core::{MorphSpec, MorphState, PhaseTable};

/// Phase-continuous clock for a frequency that morphs from `freq_a` to
/// `freq_b` across `morph_window` (absolute timeline seconds).
///
/// The phase is measured in pulses and is zero at the morph start. Before the
/// window the frequency is constant at the curve's start value, after it at
/// the end value, so `phase_at` and `time_at_phase` are defined for any time.
#[derive(Clone, Debug)]
pub struct VoiceClock {
    spec: MorphSpec,
    window: (f64, f64),
    /// `None` when the morph window has no length (an instantaneous switch).
    table: Option<PhaseTable>,
}

impl VoiceClock {
    pub fn new(spec: &MorphSpec, morph_window: (f64, f64)) -> VoiceClock {
        let (s, e) = morph_window;
        let table = if e > s + 1e-9 && s.is_finite() && e.is_finite() {
            Some(PhaseTable::build(s, e, 0.001, |t| {
                let u = ((t - s) / (e - s)).clamp(0.0, 1.0);
                spec.freq_at_progress(spec.progress(u))
            }))
        } else {
            None
        };
        VoiceClock { spec: spec.clone(), window: morph_window, table }
    }

    pub fn spec(&self) -> &MorphSpec {
        &self.spec
    }

    pub fn morph_window(&self) -> (f64, f64) {
        self.window
    }

    /// Curve-shaped morph progress at time `t`.
    pub fn progress_at(&self, t: f64) -> f64 {
        let (s, e) = self.window;
        if self.table.is_some() {
            self.spec.progress(((t - s) / (e - s)).clamp(0.0, 1.0))
        } else if t < s {
            self.spec.progress(0.0)
        } else {
            self.spec.progress(1.0)
        }
    }

    /// The morph parameters (BPM, frequency, K, N, cycle duration) at time `t`.
    pub fn state_at(&self, t: f64) -> MorphState {
        self.spec.state_at_progress(self.progress_at(t))
    }

    pub fn freq_at(&self, t: f64) -> f64 {
        self.spec.freq_at_progress(self.progress_at(t))
    }

    pub fn bpm_at(&self, t: f64) -> f64 {
        self.spec.bpm_at_progress(self.progress_at(t))
    }

    /// Master phase in pulses (0 at the morph start, negative before it).
    pub fn phase_at(&self, t: f64) -> f64 {
        match &self.table {
            Some(table) => table.phase_at(t),
            None => {
                let s = self.window.0;
                let f = if t < s { self.spec.freq_at_progress(self.spec.progress(0.0)) } else { self.spec.freq_at_progress(self.spec.progress(1.0)) };
                (t - s) * f
            }
        }
    }

    /// The time at which the master phase reaches `phase`; `None` if the
    /// frequency is zero there.
    pub fn time_at_phase(&self, phase: f64) -> Option<f64> {
        match &self.table {
            Some(table) => table.time_at_phase(phase),
            None => {
                let s = self.window.0;
                let f = if phase < 0.0 { self.spec.freq_at_progress(self.spec.progress(0.0)) } else { self.spec.freq_at_progress(self.spec.progress(1.0)) };
                if f > 0.0 {
                    Some(s + phase / f)
                } else {
                    None
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::morph::phase_linear;
    use rb_core::Curve;

    fn demo() -> MorphSpec {
        MorphSpec::new(120.0, 170.0, 6.0, 170.0 * 2.0 / 60.0)
    }

    #[test]
    fn progress_and_state_across_the_window() {
        let c = VoiceClock::new(&demo(), (13.0, 20.0));
        assert_eq!(c.progress_at(0.0), 0.0);
        assert_eq!(c.progress_at(13.0), 0.0);
        assert!((c.progress_at(16.5) - 0.5).abs() < 1e-12);
        assert_eq!(c.progress_at(20.0), 1.0);
        assert_eq!(c.progress_at(99.0), 1.0);
        assert_eq!(c.state_at(5.0).pulses, 12);
        assert_eq!(c.state_at(16.5).pulses, 10);
        assert_eq!(c.state_at(25.0).pulses, 8);
        assert!((c.freq_at(25.0) - 5.666_666_666).abs() < 1e-6);
        assert!((c.bpm_at(16.5) - 145.0).abs() < 1e-9);
    }

    #[test]
    fn phase_matches_closed_form_for_linear_morph() {
        let c = VoiceClock::new(&demo(), (13.0, 20.0));
        let fb = 170.0 * 2.0 / 60.0;
        assert!((c.phase_at(20.0) - c.phase_at(13.0) - phase_linear(6.0, fb, 7.0, 7.0)).abs() < 1e-6);
        // Before the morph: constant 6 Hz.
        assert!((c.phase_at(13.0) - c.phase_at(8.0) - 30.0).abs() < 1e-9);
        // After the morph: constant fb.
        assert!((c.phase_at(23.0) - c.phase_at(20.0) - 3.0 * fb).abs() < 1e-9);
        // Round trip.
        for t in [0.0, 8.0, 13.0, 14.2, 16.5, 19.99, 20.0, 27.3] {
            let back = c.time_at_phase(c.phase_at(t)).unwrap();
            assert!((back - t).abs() < 1e-6, "t={t} back={back}");
        }
    }

    #[test]
    fn phase_is_monotonic_for_every_curve() {
        let curves = [
            Curve::Linear,
            Curve::Smoothstep,
            Curve::Exponential { exponent: 3.0 },
            Curve::Stepped { stages: 5 },
            Curve::Keyframes { points: vec![rb_core::Keyframe { t: 0.3, value: 0.9 }] },
        ];
        for curve in curves {
            let c = VoiceClock::new(&demo().with_curve(curve.clone()), (13.0, 20.0));
            let mut prev = f64::NEG_INFINITY;
            for i in 0..3200 {
                let p = c.phase_at(i as f64 * 0.01);
                assert!(p > prev, "{curve:?} at {i}");
                prev = p;
            }
        }
    }

    #[test]
    fn zero_length_morph_switches_instantly() {
        let c = VoiceClock::new(&demo(), (10.0, 10.0));
        assert_eq!(c.progress_at(9.999), 0.0);
        assert_eq!(c.progress_at(10.0), 1.0);
        assert!((c.phase_at(9.0) + 6.0).abs() < 1e-12);
        assert!((c.phase_at(11.0) - 170.0 * 2.0 / 60.0).abs() < 1e-12);
        assert!((c.time_at_phase(-6.0).unwrap() - 9.0).abs() < 1e-12);
        assert!((c.time_at_phase(170.0 * 2.0 / 60.0).unwrap() - 11.0).abs() < 1e-12);
    }
}
