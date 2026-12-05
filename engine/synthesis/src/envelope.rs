//! ADSR amplitude envelope shared by every bridge instrument.
//!
//! Stages: a linear attack to 1.0, an exponential-ish decay to the sustain
//! level, the sustain held until the gate (the note duration, measured from
//! the note start) closes, then an exponential release that reaches −80 dB
//! after exactly `release` seconds and is zero afterwards. When the gate
//! closes before the attack and decay have finished, the release starts
//! from the level reached at that moment.

use rb_core::InstrumentSpec;

/// Linear level treated as silence (−80 dB).
pub const SILENCE_LEVEL: f64 = 1e-4;

/// Longest accepted attack, decay or release in seconds. Larger, negative or
/// non-finite values are clamped so that a corrupt configuration can only
/// produce a long note, never an unbounded render.
pub const MAX_STAGE_SECONDS: f64 = 10.0;

/// Longest accepted gate (note duration) in seconds.
pub const MAX_GATE_SECONDS: f64 = 30.0;

/// Curvature of the decay stage (`decay_curve`): larger values are more
/// exponential. Public so an external mirror of the instruments (the Klang
/// Studio synths) can reproduce the envelope exactly.
pub const DECAY_SHAPE: f64 = 5.0;

/// `ln(10^4)`: the release reaches −80 dB after exactly `release` seconds.
pub const RELEASE_SHAPE: f64 = 9.210_340_371_976_184;

/// Exponential-ish decay curve: 1 at `x = 0`, 0 at `x = 1`, clamped outside
/// that range (non-finite input counts as 0). Also used for pitch envelopes.
pub fn decay_curve(x: f64) -> f64 {
    if !(x > 0.0) {
        return 1.0;
    }
    if x >= 1.0 {
        return 0.0;
    }
    let floor = (-DECAY_SHAPE).exp();
    ((-DECAY_SHAPE * x).exp() - floor) / (1.0 - floor)
}

/// Clamp a stage length given in milliseconds to a safe number of seconds.
fn stage_seconds(ms: f64) -> f64 {
    if ms.is_finite() && ms > 0.0 {
        (ms / 1000.0).min(MAX_STAGE_SECONDS)
    } else {
        0.0
    }
}

/// Clamp a gate length in seconds (non-finite or negative becomes 0).
pub fn clamp_gate(gate_seconds: f64) -> f64 {
    if gate_seconds.is_finite() && gate_seconds > 0.0 {
        gate_seconds.min(MAX_GATE_SECONDS)
    } else {
        0.0
    }
}

/// A sanitised ADSR envelope; all stage lengths are in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adsr {
    /// Linear attack length.
    pub attack: f64,
    /// Decay length from 1.0 down to `sustain`.
    pub decay: f64,
    /// Sustain level 0..1.
    pub sustain: f64,
    /// Release length from the level at gate close down to −80 dB.
    pub release: f64,
}

impl Adsr {
    /// Build from millisecond stage lengths, clamping every value.
    pub fn new(attack_ms: f64, decay_ms: f64, sustain: f64, release_ms: f64) -> Adsr {
        Adsr {
            attack: stage_seconds(attack_ms),
            decay: stage_seconds(decay_ms),
            sustain: if sustain.is_finite() { sustain.clamp(0.0, 1.0) } else { 0.0 },
            release: stage_seconds(release_ms),
        }
    }

    /// The envelope described by an instrument specification.
    pub fn from_spec(spec: &InstrumentSpec) -> Adsr {
        Adsr::new(spec.attack_ms, spec.decay_ms, spec.sustain, spec.release_ms)
    }

    /// Copy with the decay multiplied by `factor` (used for open hi-hats).
    pub fn with_decay_scaled(mut self, factor: f64) -> Adsr {
        let factor = if factor.is_finite() && factor > 0.0 { factor } else { 1.0 };
        self.decay = (self.decay * factor).min(MAX_STAGE_SECONDS);
        self
    }

    /// The gate actually used: clamped, and never shorter than the attack so
    /// that every note at least completes its attack.
    pub fn effective_gate(&self, gate_seconds: f64) -> f64 {
        clamp_gate(gate_seconds).max(self.attack)
    }

    /// Level `t` seconds after the note start while the gate is still open.
    pub fn open_level(&self, t: f64) -> f64 {
        if !(t >= 0.0) {
            return 0.0;
        }
        if t < self.attack {
            return t / self.attack;
        }
        let td = t - self.attack;
        if td < self.decay {
            return self.sustain + (1.0 - self.sustain) * decay_curve(td / self.decay);
        }
        self.sustain
    }

    /// Level `t` seconds after the note start for a gate of `gate_seconds`.
    pub fn level_at(&self, t: f64, gate_seconds: f64) -> f64 {
        if !(t >= 0.0) {
            return 0.0;
        }
        let gate = self.effective_gate(gate_seconds);
        if t < gate {
            return self.open_level(t);
        }
        let tr = t - gate;
        if tr >= self.release {
            return 0.0;
        }
        self.open_level(gate) * (-RELEASE_SHAPE * tr / self.release).exp()
    }

    /// Time (seconds from the note start) after which the envelope is zero.
    pub fn end_time(&self, gate_seconds: f64) -> f64 {
        self.effective_gate(gate_seconds) + self.release
    }

    /// Number of samples needed to hold the whole envelope.
    pub fn sample_count(&self, gate_seconds: f64, sample_rate: u32) -> usize {
        if sample_rate == 0 {
            return 0;
        }
        (self.end_time(gate_seconds) * sample_rate as f64).ceil() as usize + 1
    }

    /// Sampled envelope covering the whole note (see `sample_count`).
    pub fn render(&self, gate_seconds: f64, sample_rate: u32) -> Vec<f32> {
        let n = self.sample_count(gate_seconds, sample_rate);
        let sr = sample_rate as f64;
        (0..n).map(|i| self.level_at(i as f64 / sr, gate_seconds) as f32).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reaches_one_at_end_of_attack_and_silence_after_release() {
        let env = Adsr::new(10.0, 100.0, 0.5, 50.0);
        assert!((env.level_at(0.010, 0.5) - 1.0).abs() < 1e-12);
        assert!(env.level_at(0.005, 0.5) < 1.0);
        // Sustain is held until the gate closes.
        assert!((env.level_at(0.3, 0.5) - 0.5).abs() < 1e-12);
        // Release is exponential and below -60 dB after it ends.
        let l = env.level_at(0.5 + 0.049, 0.5);
        assert!(l > 0.0 && l < 0.5 * 2e-4);
        assert_eq!(env.level_at(0.5 + 0.05, 0.5), 0.0);
        assert_eq!(env.level_at(10.0, 0.5), 0.0);
        assert!(env.level_at(0.56, 0.5) < 1e-3);
    }

    #[test]
    fn early_gate_releases_from_current_level() {
        let env = Adsr::new(10.0, 200.0, 0.0, 100.0);
        // Gate closes 50 ms in, half way down the decay.
        let at_gate = env.open_level(0.05);
        assert!(at_gate > 0.0 && at_gate < 1.0);
        let just_after = env.level_at(0.0500001, 0.05);
        assert!((just_after - at_gate).abs() < 1e-3);
        // Gate shorter than the attack still completes the attack.
        assert!((env.level_at(0.010, 0.001) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn degenerate_inputs_are_safe() {
        let env = Adsr::new(f64::NAN, -5.0, f64::INFINITY, 1e12);
        assert_eq!(env.attack, 0.0);
        assert_eq!(env.decay, 0.0);
        assert_eq!(env.sustain, 0.0);
        assert_eq!(env.release, MAX_STAGE_SECONDS);
        assert!(env.level_at(0.0, 0.0).is_finite());
        assert_eq!(Adsr::new(0.0, 0.0, 0.7, 0.0).level_at(0.0, 1.0), 0.7);
        assert!(env.render(f64::NAN, 48_000).iter().all(|v| v.is_finite()));
        assert!(env.render(1.0, 0).is_empty());
        assert_eq!(decay_curve(0.0), 1.0);
        assert_eq!(decay_curve(1.0), 0.0);
        assert_eq!(decay_curve(f64::NAN), 1.0);
    }
}
