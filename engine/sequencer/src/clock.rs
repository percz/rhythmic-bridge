//! The master clock of a voice: morph progress, instantaneous frequency and
//! virtual BPM, and the tabulated phase integrals.

use rb_core::{MorphSpec, MorphState, PhaseTable};

/// Most intervals a phase table may have. The tables use 1 ms steps for morph
/// windows of up to 1000 s; longer windows get proportionally coarser steps
/// (still exact for a linear morph), so no window can exhaust memory.
const MAX_TABLE_INTERVALS: f64 = 1_000_000.0;

/// Integration step for a morph window of `span` seconds.
fn table_step(span: f64) -> f64 {
    if span.is_finite() && span > 0.0 {
        (span / MAX_TABLE_INTERVALS).max(0.001)
    } else {
        0.001
    }
}

/// Phase-continuous clock for a frequency that morphs from `freq_a` to
/// `freq_b` across `morph_window` (absolute timeline seconds).
///
/// The phase is measured in pulses and is zero at the morph start. Before the
/// window the frequency is constant at the curve's start value, after it at
/// the end value, so `phase_at` and `time_at_phase` are defined for any time.
/// The clock integrates the virtual BPM in the same way (`beat_phase_at`,
/// `time_at_beat_phase`) for rhythms that are defined per virtual beat.
#[derive(Clone, Debug)]
pub struct VoiceClock {
    spec: MorphSpec,
    window: (f64, f64),
    /// `∫ f dτ` in pulses. `None` when the morph window has no length (an
    /// instantaneous switch).
    table: Option<PhaseTable>,
    /// `∫ bpm / 60 dτ` in virtual beats; present exactly when `table` is.
    beat_table: Option<PhaseTable>,
}

impl VoiceClock {
    /// Build the clock for `spec` morphing across `morph_window` (absolute
    /// seconds, start..end). The phase table has 1 ms resolution (coarser only
    /// for windows longer than 1000 s). A window with `end <= start` is an
    /// instantaneous switch at `start`.
    pub fn new(spec: &MorphSpec, morph_window: (f64, f64)) -> VoiceClock {
        let (s, e) = morph_window;
        let span = e - s;
        let tabulated = s.is_finite() && e.is_finite() && span.is_finite() && span > 1e-9;
        let table_dt = table_step(span);
        let progress = |t: f64| spec.progress(((t - s) / span).clamp(0.0, 1.0));
        let (table, beat_table) = if tabulated {
            (
                Some(PhaseTable::build(s, e, table_dt, |t| spec.freq_at_progress(progress(t)))),
                Some(PhaseTable::build(s, e, table_dt, |t| spec.bpm_at_progress(progress(t)) / 60.0)),
            )
        } else {
            (None, None)
        };
        VoiceClock { spec: spec.clone(), window: morph_window, table, beat_table }
    }

    /// The morph specification this clock integrates.
    pub fn spec(&self) -> &MorphSpec {
        &self.spec
    }

    /// The absolute morph window (start, end).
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

    /// Instantaneous pulse frequency (Hz) at time `t`.
    pub fn freq_at(&self, t: f64) -> f64 {
        self.spec.freq_at_progress(self.progress_at(t))
    }

    /// Virtual BPM at time `t`.
    pub fn bpm_at(&self, t: f64) -> f64 {
        self.spec.bpm_at_progress(self.progress_at(t))
    }

    /// Progress on one side of an instantaneous switch.
    fn switch_progress(&self, before: bool) -> f64 {
        self.spec.progress(if before { 0.0 } else { 1.0 })
    }

    /// Master phase in pulses (0 at the morph start, negative before it).
    pub fn phase_at(&self, t: f64) -> f64 {
        match &self.table {
            Some(table) => table.phase_at(t),
            None => {
                let s = self.window.0;
                (t - s) * self.spec.freq_at_progress(self.switch_progress(t < s))
            }
        }
    }

    /// The time at which the master phase reaches `phase`; `None` if the
    /// frequency is zero there.
    pub fn time_at_phase(&self, phase: f64) -> Option<f64> {
        match &self.table {
            Some(table) => table.time_at_phase(phase),
            None => {
                let f = self.spec.freq_at_progress(self.switch_progress(phase < 0.0));
                if f > 0.0 {
                    Some(self.window.0 + phase / f)
                } else {
                    None
                }
            }
        }
    }

    /// Virtual beats since the morph start (negative before it): the integral
    /// of `bpm(τ) / 60`. Like the master phase it is continuous and strictly
    /// increasing, so rhythms defined per virtual beat follow the morphing
    /// BPM without any jump.
    pub fn beat_phase_at(&self, t: f64) -> f64 {
        match &self.beat_table {
            Some(table) => table.phase_at(t),
            None => {
                let s = self.window.0;
                (t - s) * self.spec.bpm_at_progress(self.switch_progress(t < s)) / 60.0
            }
        }
    }

    /// The time at which the virtual beat phase reaches `beats`; `None` if
    /// the virtual BPM is zero there.
    pub fn time_at_beat_phase(&self, beats: f64) -> Option<f64> {
        match &self.beat_table {
            Some(table) => table.time_at_phase(beats),
            None => {
                let bps = self.spec.bpm_at_progress(self.switch_progress(beats < 0.0)) / 60.0;
                if bps > 0.0 {
                    Some(self.window.0 + beats / bps)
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
