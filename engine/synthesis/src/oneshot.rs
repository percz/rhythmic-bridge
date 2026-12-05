//! Single-note rendering for previews, sample export and Strudel bundles.

use crate::envelope::Adsr;
use crate::instruments::{synth_one_shot, velocity_to_amplitude, MAX_SAMPLE_RATE};
use rb_core::{AudioBuffer, InstrumentSpec};

/// Longest one-shot returned by `render_one_shot` (seconds).
pub const MAX_ONE_SHOT_SECONDS: f64 = 2.0;
/// Peak level a one-shot is scaled down to when it exceeds it.
pub const ONE_SHOT_PEAK: f32 = 0.95;
/// Hold inserted between decay and release when the sustain level is > 0.
pub const ONE_SHOT_SUSTAIN_HOLD: f64 = 0.05;
/// Trim threshold: samples after the last one above this level are dropped (−80 dB).
pub const ONE_SHOT_TRIM_LEVEL: f32 = 1e-4;
/// Seed used for the noise generators so every preview is identical.
pub const ONE_SHOT_SEED: u64 = 0x0A1B_5EED;

/// Render one dry mono note of `instr` (no reverb). The gate is
/// `attack + decay`, plus a 50 ms hold when `sustain > 0`, followed by the
/// release. The result is trimmed to the last sample above −80 dB, capped at
/// 2 s and scaled down (never up) to a peak of 0.95. `velocity` is clamped
/// to 1..127. A zero or unsupported sample rate yields an empty buffer.
pub fn render_one_shot(instr: &InstrumentSpec, note: u8, velocity: u8, sample_rate: u32) -> AudioBuffer {
    if sample_rate == 0 || sample_rate > MAX_SAMPLE_RATE {
        return AudioBuffer::new(sample_rate, 1);
    }
    let adsr = Adsr::from_spec(instr);
    let gate = adsr.attack + adsr.decay + if adsr.sustain > 0.0 { ONE_SHOT_SUSTAIN_HOLD } else { 0.0 };
    let mut data = synth_one_shot(instr, note, gate, sample_rate, ONE_SHOT_SEED);
    let amp = velocity_to_amplitude(velocity.clamp(1, 127));
    for v in &mut data {
        *v = if v.is_finite() { *v * amp } else { 0.0 };
    }
    let max_len = (MAX_ONE_SHOT_SECONDS * sample_rate as f64) as usize;
    data.truncate(max_len);
    let last = data.iter().rposition(|v| v.abs() > ONE_SHOT_TRIM_LEVEL).map(|i| i + 1).unwrap_or(0);
    data.truncate(last);
    let peak = data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak > ONE_SHOT_PEAK {
        let g = ONE_SHOT_PEAK / peak;
        for v in &mut data {
            *v *= g;
        }
    }
    AudioBuffer::from_mono(sample_rate, data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::InstrumentKind;

    #[test]
    fn one_shots_are_trimmed_bounded_and_mono() {
        for kind in InstrumentKind::ALL {
            let spec = InstrumentSpec::for_kind(kind);
            let buf = render_one_shot(&spec, 60, 100, 48_000);
            assert_eq!(buf.channels, 1);
            assert!(buf.is_finite());
            assert!(!buf.is_empty(), "{kind:?}");
            assert!(buf.duration_seconds() <= 2.0);
            assert!(buf.peak() <= ONE_SHOT_PEAK + 1e-6);
            assert!(buf.data.last().unwrap().abs() > ONE_SHOT_TRIM_LEVEL, "{kind:?} trimmed");
            assert!(buf.duration_seconds() <= (spec.attack_ms + spec.decay_ms + spec.release_ms) / 1000.0 + 0.06 + 1e-3, "{kind:?}");
            assert_eq!(buf, render_one_shot(&spec, 60, 100, 48_000));
        }
        let mut long = InstrumentSpec::sine();
        long.sustain = 1.0;
        long.release_ms = 5_000.0;
        let buf = render_one_shot(&long, 60, 127, 48_000);
        assert_eq!(buf.frames(), 96_000);
        assert!(render_one_shot(&long, 60, 127, 0).is_empty());
        assert!(!render_one_shot(&long, 60, 0, 48_000).is_empty());
        let quiet = render_one_shot(&InstrumentSpec::sine(), 60, 1, 48_000);
        assert!(quiet.peak() < 0.01);
    }
}
