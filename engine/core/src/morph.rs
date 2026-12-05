//! Dynamic mathematical morphing (section 11 of the brief).
//!
//! * `intermediate BPM = BPM_A + (BPM_B − BPM_A) · p`
//! * `intermediate frequency = F_A + (F_B − F_A) · p`
//! * `K = max(1, round(f · bar_beats · 60 / bpm))` pulses per virtual bar
//! * `N = max(min_steps, K)` steps
//! * `cycle duration = K / f` so the integer pulse count never changes the
//!   intended average rhythmic frequency.
//! * master phase `Φ(t) = ∫ f(τ) dτ`, tabulated by `PhaseTable`.
//!
//! The virtual BPM is a parameter for rhythm generation only; it never changes
//! the tempo of either source track.

use crate::curve::Curve;
use serde::{Deserialize, Serialize};

pub fn interpolate(a: f64, b: f64, p: f64) -> f64 {
    a + (b - a) * p
}

/// Number of pulses in one virtual bar of `bar_beats` beats at `bpm`.
pub fn pulses_per_bar(freq_hz: f64, bpm: f64, bar_beats: f64) -> u32 {
    if !(freq_hz > 0.0) || !(bpm > 0.0) || !(bar_beats > 0.0) {
        return 1;
    }
    let k = (freq_hz * bar_beats * 60.0 / bpm).round();
    if !k.is_finite() {
        return 1;
    }
    (k as u32).max(1)
}

pub fn step_count(pulses: u32, min_steps: u32) -> u32 {
    pulses.max(min_steps).max(1)
}

pub fn cycle_duration(pulses: u32, freq_hz: f64) -> f64 {
    if !(freq_hz > 0.0) {
        return f64::INFINITY;
    }
    pulses.max(1) as f64 / freq_hz
}

/// Closed-form phase for a linear frequency ramp from `freq_a` to `freq_b`
/// over `duration`, at elapsed time `t` (clamped to the ramp).
pub fn phase_linear(freq_a: f64, freq_b: f64, t: f64, duration: f64) -> f64 {
    if duration <= 0.0 {
        return freq_b * t.max(0.0);
    }
    let t = t.clamp(0.0, duration);
    freq_a * t + (freq_b - freq_a) * t * t / (2.0 * duration)
}

/// The morph parameters at one point of the transition.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphState {
    /// Curve-shaped progress in [0, 1].
    pub progress: f64,
    pub bpm: f64,
    pub frequency_hz: f64,
    pub pulses: u32,
    pub steps: u32,
    pub cycle_duration: f64,
}

/// Everything needed to evaluate the morph at a normalised time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphSpec {
    pub bpm_a: f64,
    pub bpm_b: f64,
    pub freq_a: f64,
    pub freq_b: f64,
    pub curve: Curve,
    pub min_steps: u32,
    pub bar_beats: f64,
}

impl MorphSpec {
    pub fn new(bpm_a: f64, bpm_b: f64, freq_a: f64, freq_b: f64) -> Self {
        Self { bpm_a, bpm_b, freq_a, freq_b, curve: Curve::Linear, min_steps: 16, bar_beats: 4.0 }
    }

    pub fn with_curve(mut self, curve: Curve) -> Self {
        self.curve = curve;
        self
    }

    /// Progress for normalised time `u ∈ [0, 1]`.
    pub fn progress(&self, u: f64) -> f64 {
        self.curve.eval(u)
    }

    pub fn bpm_at_progress(&self, p: f64) -> f64 {
        interpolate(self.bpm_a, self.bpm_b, p)
    }

    pub fn freq_at_progress(&self, p: f64) -> f64 {
        interpolate(self.freq_a, self.freq_b, p)
    }

    /// State at a given (already curve-shaped) progress value.
    pub fn state_at_progress(&self, p: f64) -> MorphState {
        let p = p.clamp(0.0, 1.0);
        let bpm = self.bpm_at_progress(p);
        let f = self.freq_at_progress(p);
        let k = pulses_per_bar(f, bpm, self.bar_beats);
        let n = step_count(k, self.min_steps);
        MorphState { progress: p, bpm, frequency_hz: f, pulses: k, steps: n, cycle_duration: cycle_duration(k, f) }
    }

    /// State at normalised time `u` (curve applied).
    pub fn state_at(&self, u: f64) -> MorphState {
        self.state_at_progress(self.progress(u))
    }
}

/// Tabulated integral of a time-varying frequency: `Φ(t) = ∫_{t0}^{t} f(τ) dτ`.
///
/// Trapezoidal integration at a fixed `dt`; exact for a linear ramp. Outside
/// the table the phase is extrapolated with the end frequencies, so callers
/// may build the table over the morph window only.
#[derive(Clone, Debug)]
pub struct PhaseTable {
    t0: f64,
    dt: f64,
    phases: Vec<f64>,
    freq_start: f64,
    freq_end: f64,
}

impl PhaseTable {
    pub fn build(t0: f64, t1: f64, dt: f64, freq: impl Fn(f64) -> f64) -> PhaseTable {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.001 };
        let t1 = t1.max(t0);
        let n = ((t1 - t0) / dt).ceil().max(0.0) as usize;
        let mut phases = Vec::with_capacity(n + 1);
        phases.push(0.0);
        let mut prev_f = freq(t0).max(0.0);
        let mut acc = 0.0;
        for i in 1..=n {
            let t = t0 + i as f64 * dt;
            let f = freq(t).max(0.0);
            acc += 0.5 * (prev_f + f) * dt;
            phases.push(acc);
            prev_f = f;
        }
        PhaseTable { t0, dt, phases, freq_start: freq(t0).max(0.0), freq_end: prev_f }
    }

    pub fn start_time(&self) -> f64 {
        self.t0
    }

    pub fn end_time(&self) -> f64 {
        self.t0 + (self.phases.len() - 1) as f64 * self.dt
    }

    pub fn end_phase(&self) -> f64 {
        *self.phases.last().unwrap_or(&0.0)
    }

    /// Phase at time `t` (pulses since `t0`; negative before `t0`).
    pub fn phase_at(&self, t: f64) -> f64 {
        if t <= self.t0 {
            return (t - self.t0) * self.freq_start;
        }
        let end = self.end_time();
        if t >= end {
            return self.end_phase() + (t - end) * self.freq_end;
        }
        let x = (t - self.t0) / self.dt;
        let i = x.floor() as usize;
        let frac = x - i as f64;
        let a = self.phases[i];
        let b = self.phases[(i + 1).min(self.phases.len() - 1)];
        a + (b - a) * frac
    }

    /// Inverse mapping: the time at which the phase reaches `phase`.
    /// Returns `None` if the frequency is zero where the phase would be reached.
    pub fn time_at_phase(&self, phase: f64) -> Option<f64> {
        if phase <= 0.0 {
            if self.freq_start > 0.0 {
                return Some(self.t0 + phase / self.freq_start);
            }
            return if phase == 0.0 { Some(self.t0) } else { None };
        }
        let end_phase = self.end_phase();
        if phase >= end_phase {
            if self.freq_end > 0.0 {
                return Some(self.end_time() + (phase - end_phase) / self.freq_end);
            }
            return if phase == end_phase { Some(self.end_time()) } else { None };
        }
        // Binary search for the segment containing `phase` (phases are non-decreasing).
        let (mut lo, mut hi) = (0usize, self.phases.len() - 1);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if self.phases[mid] <= phase {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let a = self.phases[lo];
        let b = self.phases[hi];
        let frac = if b > a { (phase - a) / (b - a) } else { 0.0 };
        Some(self.t0 + (lo as f64 + frac) * self.dt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brief_examples() {
        // 120 BPM, 6 Hz triplets -> 12 pulses in a 2 s bar, N = 16, cycle 2 s.
        assert_eq!(pulses_per_bar(6.0, 120.0, 4.0), 12);
        assert_eq!(step_count(12, 16), 16);
        assert!((cycle_duration(12, 6.0) - 2.0).abs() < 1e-12);
        // 170 BPM, 5.667 Hz eighths -> 8 pulses, N = 16.
        assert_eq!(pulses_per_bar(170.0 * 2.0 / 60.0, 170.0, 4.0), 8);
        // K larger than 16 grows N.
        assert_eq!(step_count(20, 16), 20);
        // Degenerate inputs never panic.
        assert_eq!(pulses_per_bar(0.0, 120.0, 4.0), 1);
        assert_eq!(pulses_per_bar(f64::NAN, 120.0, 4.0), 1);
    }

    #[test]
    fn interpolation_midpoint() {
        let spec = MorphSpec::new(120.0, 170.0, 6.0, 170.0 * 2.0 / 60.0);
        let mid = spec.state_at(0.5);
        assert!((mid.bpm - 145.0).abs() < 1e-9);
        assert!((mid.frequency_hz - (6.0 + 5.6667) / 2.0).abs() < 1e-3);
        assert_eq!(mid.pulses, 10); // 5.8333*240/145 = 9.655 -> 10
        assert_eq!(mid.steps, 16);
        assert!((mid.cycle_duration - 10.0 / mid.frequency_hz).abs() < 1e-9);
        let start = spec.state_at(0.0);
        assert_eq!((start.pulses, start.steps), (12, 16));
        let end = spec.state_at(1.0);
        assert_eq!((end.pulses, end.steps), (8, 16));
    }

    #[test]
    fn changing_bpm_changes_bridge_parameters() {
        let a = MorphSpec::new(120.0, 170.0, 6.0, 170.0 * 2.0 / 60.0).state_at(1.0);
        let b = MorphSpec::new(120.0, 180.0, 6.0, 180.0 * 2.0 / 60.0).state_at(1.0);
        assert_ne!(a.frequency_hz, b.frequency_hz);
        assert!((b.frequency_hz - 6.0).abs() < 1e-9);
        assert_eq!(b.pulses, 8);
    }

    #[test]
    fn phase_linear_matches_table() {
        let (fa, fb, d) = (6.0, 5.6667, 7.0);
        let table = PhaseTable::build(0.0, d, 0.001, |t| fa + (fb - fa) * (t / d));
        for i in 0..=70 {
            let t = i as f64 * 0.1;
            let closed = phase_linear(fa, fb, t, d);
            assert!((table.phase_at(t) - closed).abs() < 1e-6, "t={t}");
        }
        // Extrapolation beyond the table uses the end frequency.
        assert!((table.phase_at(d + 1.0) - (phase_linear(fa, fb, d, d) + fb)).abs() < 1e-6);
        assert!((table.phase_at(-1.0) + fa).abs() < 1e-9);
        // Inverse mapping round-trips.
        for phase in [0.0, 1.0, 7.5, 20.0, 40.0, 60.0] {
            let t = table.time_at_phase(phase).unwrap();
            assert!((table.phase_at(t) - phase).abs() < 1e-6, "phase {phase}");
        }
    }

    #[test]
    fn phase_accumulation_is_monotonic() {
        let table = PhaseTable::build(2.0, 10.0, 0.001, |t| 4.0 + (t - 2.0).sin().abs());
        let mut prev = f64::NEG_INFINITY;
        for i in 0..1000 {
            let t = 1.0 + i as f64 * 0.01;
            let p = table.phase_at(t);
            assert!(p >= prev);
            prev = p;
        }
    }
}
