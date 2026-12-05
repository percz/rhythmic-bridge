//! One-shot generators for the bridge instruments (`InstrumentKind`).
//!
//! Every generator produces a dry mono note whose level before the ADSR
//! envelope is fixed — unit peak for the oscillator kinds, a fixed expected
//! level bounded below 1 for the noise-based kinds — so that velocity and
//! voice gain are the only level controls. Noise-based instruments draw from
//! an `rb_core::Rng` seeded per note, so renders are reproducible. Sample 0
//! of every one-shot is the note start: no generator delays its sound.

use crate::envelope::{clamp_gate, decay_curve, Adsr};
use crate::filters::{q_from_resonance, Biquad, OnePole};
use rb_core::{InstrumentKind, InstrumentSpec, Rng};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

/// Highest sample rate the synthesiser renders at; higher rates yield empty
/// output rather than enormous allocations.
pub const MAX_SAMPLE_RATE: u32 = 192_000;
/// Inharmonic modulator ratio used when `fm_ratio` is unusable.
pub const DEFAULT_FM_RATIO: f64 = 3.37;
/// Largest accepted FM index.
pub const MAX_FM_INDEX: f64 = 20.0;
/// High-pass applied to the metallic FM percussion (Hz).
pub const FM_HIGHPASS_HZ: f64 = 800.0;
/// Frequencies of the six hi-hat square waves (Hz): the TR-808 metal bank.
pub const HIHAT_FREQS_HZ: [f64; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
/// Share of white noise mixed with the square-wave metal bank.
pub const HIHAT_NOISE_MIX: f32 = 0.35;
/// A hi-hat note longer than this (seconds) is played as an open hat.
pub const OPEN_HAT_GATE_SECONDS: f64 = 0.12;
/// Decay multiplier for open hats.
pub const OPEN_HAT_DECAY_FACTOR: f64 = 3.0;
/// Length of the click's noise burst (seconds).
pub const CLICK_NOISE_SECONDS: f64 = 0.001;
/// Frequency of the click's tone (Hz).
pub const CLICK_TONE_HZ: f64 = 2_000.0;
/// Largest pitch-envelope depth in semitones.
pub const MAX_PITCH_ENV_SEMITONES: f64 = 48.0;

/// Equal-tempered frequency of a MIDI note (A4 = 69 = 440 Hz).
pub fn midi_to_hz(note: u8) -> f64 {
    440.0 * 2f64.powf((note as f64 - 69.0) / 12.0)
}

/// Velocity 1..127 → amplitude `(v / 127)^1.5`; 0 is silent, >127 is full.
pub fn velocity_to_amplitude(velocity: u8) -> f32 {
    (velocity.min(127) as f32 / 127.0).powf(1.5)
}

/// Scale a buffer so that its peak is 1 (no-op for silence).
pub fn normalise_peak(buf: &mut [f32]) {
    let peak = buf.iter().fold(0.0f32, |m, v| if v.is_finite() { m.max(v.abs()) } else { m });
    if peak > 1e-9 {
        let g = 1.0 / peak;
        for v in buf {
            *v = if v.is_finite() { *v * g } else { 0.0 };
        }
    } else {
        for v in buf {
            *v = 0.0;
        }
    }
}

/// The envelope used for a note of `gate_seconds`: the spec's ADSR, with the
/// decay tripled for open hi-hats (`HiHat` notes longer than 120 ms).
pub fn effective_adsr(spec: &InstrumentSpec, gate_seconds: f64) -> Adsr {
    let adsr = Adsr::from_spec(spec);
    if spec.kind == InstrumentKind::HiHat && clamp_gate(gate_seconds) > OPEN_HAT_GATE_SECONDS {
        adsr.with_decay_scaled(OPEN_HAT_DECAY_FACTOR)
    } else {
        adsr
    }
}

/// Seconds a note of `gate_seconds` occupies, including the release.
pub fn one_shot_seconds(spec: &InstrumentSpec, gate_seconds: f64) -> f64 {
    effective_adsr(spec, gate_seconds).end_time(gate_seconds)
}

/// Synthesise one dry mono note at unit peak amplitude (velocity is applied
/// by the caller). `gate_seconds` is the note duration from the note start;
/// `seed` drives the noise generators. Returns an empty buffer for a zero or
/// unsupported sample rate.
pub fn synth_one_shot(spec: &InstrumentSpec, note: u8, gate_seconds: f64, sample_rate: u32, seed: u64) -> Vec<f32> {
    if sample_rate == 0 || sample_rate > MAX_SAMPLE_RATE {
        return Vec::new();
    }
    let gate = clamp_gate(gate_seconds);
    let adsr = effective_adsr(spec, gate);
    let env = adsr.render(gate, sample_rate);
    let n = env.len();
    if n == 0 {
        return Vec::new();
    }
    let sr = sample_rate as f64;
    let mut raw = match spec.kind {
        InstrumentKind::Triangle => {
            let mut v = oscillator(n, sr, spec, note, &adsr, 1.0, |ph| {
                // Unit triangle starting at its rising zero crossing.
                let p = ph + 0.25;
                (4.0 * (p - (p + 0.5).floor()).abs() - 1.0) as f32
            });
            OnePole::lowpass(sample_rate, spec.filter_hz).process_buffer(&mut v);
            v
        }
        InstrumentKind::Sine => oscillator(n, sr, spec, note, &adsr, 1.0, |ph| (2.0 * PI * ph).sin() as f32),
        InstrumentKind::Square => {
            let mut v = oscillator(n, sr, spec, note, &adsr, 1.0, |ph| if ph.fract() < 0.5 { 1.0 } else { -1.0 });
            // Two one-pole stages take the edge off the naive square.
            OnePole::lowpass(sample_rate, spec.filter_hz).process_buffer(&mut v);
            OnePole::lowpass(sample_rate, spec.filter_hz).process_buffer(&mut v);
            v
        }
        InstrumentKind::NoisePerc => noise_perc(n, sample_rate, spec, seed),
        InstrumentKind::FmMetallic => {
            let mut v = fm_metallic(n, sr, spec, note, &adsr, &env);
            Biquad::highpass(sample_rate, FM_HIGHPASS_HZ, FRAC_1_SQRT_2).process_buffer(&mut v);
            v
        }
        InstrumentKind::HiHat => {
            let mut v = hihat_squares(n, sr, seed);
            Biquad::highpass(sample_rate, spec.filter_hz, FRAC_1_SQRT_2).process_buffer(&mut v);
            Biquad::highpass(sample_rate, spec.filter_hz, FRAC_1_SQRT_2).process_buffer(&mut v);
            level_hihat(&mut v, sr);
            v
        }
        InstrumentKind::Click => click(n, sr, seed),
    };
    // Deterministic waveforms are peak-normalised. The noise-based kinds are
    // levelled inside their generators with a gain that does not depend on
    // the noise realisation: peak-normalising noise would make every hit a
    // random couple of dB louder or quieter than its velocity asks for.
    if matches!(spec.kind, InstrumentKind::Triangle | InstrumentKind::Sine | InstrumentKind::Square | InstrumentKind::FmMetallic) {
        normalise_peak(&mut raw);
    }
    for (r, e) in raw.iter_mut().zip(&env) {
        *r *= e;
    }
    raw
}

/// Pitch-envelope depth in semitones, sanitised.
fn pitch_env_depth(spec: &InstrumentSpec) -> f64 {
    if spec.pitch_env.is_finite() {
        spec.pitch_env.clamp(-MAX_PITCH_ENV_SEMITONES, MAX_PITCH_ENV_SEMITONES)
    } else {
        0.0
    }
}

/// Phase (cycles, wrapped to `[0, 1)`) of an oscillator at `ratio` times the
/// note frequency, following the pitch envelope over the decay.
fn phases(n: usize, sr: f64, spec: &InstrumentSpec, note: u8, adsr: &Adsr, ratio: f64) -> Vec<f64> {
    let base = midi_to_hz(note) * ratio;
    let depth = pitch_env_depth(spec);
    let mut out = Vec::with_capacity(n);
    let mut ph = 0.0f64;
    for i in 0..n {
        out.push(ph);
        let f = if depth != 0.0 && adsr.decay > 0.0 {
            base * 2f64.powf(depth * decay_curve(i as f64 / sr / adsr.decay) / 12.0)
        } else {
            base
        };
        ph += f / sr;
        ph -= ph.floor();
    }
    out
}

fn oscillator(n: usize, sr: f64, spec: &InstrumentSpec, note: u8, adsr: &Adsr, ratio: f64, wave: impl Fn(f64) -> f32) -> Vec<f32> {
    phases(n, sr, spec, note, adsr, ratio).into_iter().map(wave).collect()
}

fn white_noise(n: usize, seed: u64) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    (0..n).map(|_| rng.next_f32() * 2.0 - 1.0).collect()
}

/// Standard deviation the band-passed noise is levelled to before soft clipping.
pub const NOISE_PERC_TARGET_RMS: f64 = 0.3;
/// Samples of the filter's impulse response used to predict its noise gain.
pub const NOISE_GAIN_PROBE_SAMPLES: usize = 16_384;

/// Band-passed white noise, levelled by the filter's *predicted* noise gain
/// (the energy of its impulse response) so that every hit of a voice has the
/// same expected loudness whatever its seed, then soft clipped into (−1, 1).
fn noise_perc(n: usize, sample_rate: u32, spec: &InstrumentSpec, seed: u64) -> Vec<f32> {
    let mut bp = Biquad::bandpass(sample_rate, spec.filter_hz, q_from_resonance(spec.resonance));
    let mut probe = bp;
    let energy: f64 = (0..NOISE_GAIN_PROBE_SAMPLES).map(|k| probe.process(if k == 0 { 1.0 } else { 0.0 }) as f64).map(|y| y * y).sum();
    // Uniform noise in [−1, 1) has variance 1/3.
    let sigma = (energy / 3.0).sqrt();
    let gain = if sigma.is_finite() && sigma > 1e-9 { (NOISE_PERC_TARGET_RMS / sigma) as f32 } else { 0.0 };
    let mut v = white_noise(n, seed);
    for x in v.iter_mut() {
        let y = bp.process(*x) * gain;
        *x = if y.is_finite() { y.tanh() } else { 0.0 };
    }
    v
}

fn fm_metallic(n: usize, sr: f64, spec: &InstrumentSpec, note: u8, adsr: &Adsr, env: &[f32]) -> Vec<f32> {
    let ratio = if spec.fm_ratio.is_finite() && spec.fm_ratio > 0.0 { spec.fm_ratio.min(32.0) } else { DEFAULT_FM_RATIO };
    let index = if spec.fm_index.is_finite() { spec.fm_index.clamp(0.0, MAX_FM_INDEX) } else { 0.0 };
    let carrier = phases(n, sr, spec, note, adsr, 1.0);
    let modulator = phases(n, sr, spec, note, adsr, ratio);
    carrier
        .iter()
        .zip(&modulator)
        .zip(env)
        .map(|((pc, pm), e)| (2.0 * PI * pc + index * *e as f64 * (2.0 * PI * pm).sin()).sin() as f32)
        .collect()
}

/// Time of each hi-hat square's first edge after the note start (seconds;
/// the first is one sample). Even-numbered squares start high and odd ones
/// low, so the sum starts at zero (no DC step), no two edges coincide, and
/// the hat sounds from the very first samples of the note instead of
/// waiting milliseconds for a 40–94 Hz square to turn over.
pub const HIHAT_FIRST_EDGE_SECONDS: [f64; 6] = [0.0, 0.000_2, 0.000_4, 0.000_65, 0.000_9, 0.001_2];
/// RMS the hi-hat is levelled to (over `HIHAT_LEVEL_WINDOW_SECONDS`) before
/// soft clipping.
pub const HIHAT_TARGET_RMS: f32 = 0.35;
/// Length of the window at the note start whose RMS sets the hi-hat level.
pub const HIHAT_LEVEL_WINDOW_SECONDS: f64 = 0.020;

/// Level the high-passed hi-hat squares. The level is set from the RMS of a
/// fixed 20 ms window (so closed and open hats are equally loud whatever
/// their length) and the sparse edge spikes are soft clipped into (-1, 1).
fn level_hihat(v: &mut [f32], sr: f64) {
    let window = ((HIHAT_LEVEL_WINDOW_SECONDS * sr) as usize).clamp(1, v.len().max(1)).min(v.len());
    if window == 0 {
        return;
    }
    let rms = (v[..window].iter().map(|x| x * x).sum::<f32>() / window as f32).sqrt();
    let gain = if rms.is_finite() && rms > 1e-9 { HIHAT_TARGET_RMS / rms } else { 0.0 };
    for x in v.iter_mut() {
        *x = if x.is_finite() { (*x * gain).tanh() } else { 0.0 };
    }
}

fn hihat_squares(n: usize, sr: f64, seed: u64) -> Vec<f32> {
    let mut rng = Rng::new(seed ^ 0x4841_5448);
    let inc: Vec<f64> = HIHAT_FREQS_HZ.iter().map(|f| f / sr).collect();
    let mut ph = [0.0f64; 6];
    for (i, p) in ph.iter_mut().enumerate() {
        // Phase that reaches its next edge (0.5 going low, 1.0 going high)
        // after the stagger time, and no sooner than one sample.
        let until_edge = (HIHAT_FIRST_EDGE_SECONDS[i] * sr).max(1.0) * inc[i];
        let edge = if i % 2 == 0 { 0.5 } else { 1.0 };
        *p = (edge - until_edge).clamp(edge - 0.5, edge - 1e-9);
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let mut sum = 0.0f32;
        for (p, i) in ph.iter_mut().zip(&inc) {
            sum += if *p < 0.5 { 1.0 } else { -1.0 };
            *p += i;
            *p -= p.floor();
        }
        let noise = rng.next_f32() * 2.0 - 1.0;
        out.push((1.0 - HIHAT_NOISE_MIX) * sum / 6.0 + HIHAT_NOISE_MIX * noise);
    }
    out
}

fn click(n: usize, sr: f64, seed: u64) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            let noise = if t < CLICK_NOISE_SECONDS { (rng.next_f32() * 2.0 - 1.0) * (1.0 - t / CLICK_NOISE_SECONDS) as f32 } else { 0.0 };
            let tone = (2.0 * PI * CLICK_TONE_HZ * t).sin() as f32;
            // Fixed weights summing to 1: bounded without normalising, so the
            // level does not depend on the noise burst.
            0.45 * noise + 0.55 * tone
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn midi_and_velocity_mappings() {
        assert!((midi_to_hz(69) - 440.0).abs() < 1e-9);
        assert!((midi_to_hz(57) - 220.0).abs() < 1e-9);
        assert!((velocity_to_amplitude(127) - 1.0).abs() < 1e-6);
        assert_eq!(velocity_to_amplitude(0), 0.0);
        assert!((velocity_to_amplitude(64) - (64.0f32 / 127.0).powf(1.5)).abs() < 1e-6);
    }

    #[test]
    fn every_kind_renders_finite_unit_peak_audio() {
        for kind in InstrumentKind::ALL {
            let spec = InstrumentSpec::for_kind(kind);
            let v = synth_one_shot(&spec, 60, 0.1, 48_000, 7);
            assert!(!v.is_empty(), "{kind:?}");
            assert!(v.iter().all(|x| x.is_finite()), "{kind:?}");
            let p = peak(&v);
            assert!(p > 0.3 && p <= 1.0 + 1e-6, "{kind:?} peak {p}");
            let expected = effective_adsr(&spec, 0.1).sample_count(0.1, 48_000);
            assert_eq!(v.len(), expected);
            // Deterministic.
            assert_eq!(v, synth_one_shot(&spec, 60, 0.1, 48_000, 7));
        }
        assert_ne!(synth_one_shot(&InstrumentSpec::noise_perc(), 60, 0.1, 48_000, 1), synth_one_shot(&InstrumentSpec::noise_perc(), 60, 0.1, 48_000, 2));
    }

    #[test]
    fn open_hat_is_longer_than_closed() {
        let spec = InstrumentSpec::hi_hat();
        let closed = synth_one_shot(&spec, 42, 0.05, 48_000, 1);
        let open = synth_one_shot(&spec, 42, 0.3, 48_000, 1);
        assert!(open.len() > closed.len());
        assert!((effective_adsr(&spec, 0.3).decay - 0.18).abs() < 1e-9);
        assert!((effective_adsr(&spec, 0.05).decay - 0.06).abs() < 1e-9);
    }

    #[test]
    fn pitch_envelope_and_degenerate_specs_are_safe() {
        let mut spec = InstrumentSpec::sine();
        spec.pitch_env = 24.0;
        let swept = synth_one_shot(&spec, 48, 0.1, 48_000, 0);
        assert!(swept.iter().all(|x| x.is_finite()));
        spec.pitch_env = f64::NAN;
        spec.filter_hz = f64::INFINITY;
        spec.fm_index = -1.0;
        spec.fm_ratio = 0.0;
        spec.attack_ms = -1.0;
        spec.decay_ms = f64::NAN;
        spec.release_ms = 1e9;
        for kind in InstrumentKind::ALL {
            spec.kind = kind;
            let v = synth_one_shot(&spec, 127, f64::NAN, 44_100, 3);
            assert!(v.iter().all(|x| x.is_finite()), "{kind:?}");
        }
        assert!(synth_one_shot(&spec, 60, 0.1, 0, 0).is_empty());
        assert!(synth_one_shot(&spec, 60, 0.1, u32::MAX, 0).is_empty());
    }
}
