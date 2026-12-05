//! Minimal IIR filters: RBJ cookbook biquads (low-pass, high-pass, band-pass)
//! and a one-pole low-pass. Every constructor sanitises its arguments so a
//! corrupt configuration can only produce a dull filter, never NaN output.

use std::f64::consts::PI;

/// Lowest accepted cutoff / centre frequency in Hz.
pub const MIN_CUTOFF_HZ: f64 = 10.0;

/// Fallback cutoff used for non-finite frequencies.
const FALLBACK_HZ: f64 = 1_000.0;

/// Clamp a cutoff frequency to `[MIN_CUTOFF_HZ, 0.45 · sample_rate]`. The
/// upper bound always wins, so the result is below Nyquist (and the filter
/// stable) even at sample rates under `2 · MIN_CUTOFF_HZ`; a zero sample
/// rate counts as 1 Hz, as in the filter constructors.
pub fn clamp_cutoff(hz: f64, sample_rate: u32) -> f64 {
    let upper = sample_rate.max(1) as f64 * 0.45;
    let hz = if hz.is_finite() { hz } else { FALLBACK_HZ };
    hz.clamp(MIN_CUTOFF_HZ.min(upper), upper)
}

/// Clamp a quality factor to `[0.1, 40]` (non-finite becomes Butterworth).
pub fn clamp_q(q: f64) -> f64 {
    if q.is_finite() {
        q.clamp(0.1, 40.0)
    } else {
        std::f64::consts::FRAC_1_SQRT_2
    }
}

/// Map an `InstrumentSpec::resonance` value (0..1) to a filter Q
/// (`0.5 + 15 · r²`, i.e. 0.5 .. 15.5).
pub fn q_from_resonance(resonance: f64) -> f64 {
    let r = if resonance.is_finite() { resonance.clamp(0.0, 1.0) } else { 0.0 };
    0.5 + 15.0 * r * r
}

/// Second-order section in transposed direct form II with `f64` state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Default for Biquad {
    fn default() -> Self {
        Biquad::identity()
    }
}

impl Biquad {
    /// A filter that passes its input unchanged.
    pub fn identity() -> Biquad {
        Biquad { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }

    /// RBJ low-pass at `hz` with quality `q`.
    pub fn lowpass(sample_rate: u32, hz: f64, q: f64) -> Biquad {
        let mut f = Biquad::identity();
        f.set_lowpass(sample_rate, hz, q);
        f
    }

    /// RBJ high-pass at `hz` with quality `q`.
    pub fn highpass(sample_rate: u32, hz: f64, q: f64) -> Biquad {
        let mut f = Biquad::identity();
        f.set_highpass(sample_rate, hz, q);
        f
    }

    /// RBJ band-pass (constant 0 dB peak gain) centred at `hz` with quality `q`.
    pub fn bandpass(sample_rate: u32, hz: f64, q: f64) -> Biquad {
        let mut f = Biquad::identity();
        f.set_bandpass(sample_rate, hz, q);
        f
    }

    fn prepare(sample_rate: u32, hz: f64, q: f64) -> (f64, f64, f64) {
        let sr = if sample_rate == 0 { 1.0 } else { sample_rate as f64 };
        let w = 2.0 * PI * clamp_cutoff(hz, sample_rate) / sr;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * clamp_q(q));
        (c, alpha, 1.0 + alpha)
    }

    fn set(&mut self, b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) {
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    /// Retune as a low-pass, keeping the filter state (for cutoff sweeps).
    pub fn set_lowpass(&mut self, sample_rate: u32, hz: f64, q: f64) {
        let (c, alpha, a0) = Biquad::prepare(sample_rate, hz, q);
        self.set((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, a0, -2.0 * c, 1.0 - alpha);
    }

    /// Retune as a high-pass, keeping the filter state.
    pub fn set_highpass(&mut self, sample_rate: u32, hz: f64, q: f64) {
        let (c, alpha, a0) = Biquad::prepare(sample_rate, hz, q);
        self.set((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, a0, -2.0 * c, 1.0 - alpha);
    }

    /// Retune as a band-pass, keeping the filter state.
    pub fn set_bandpass(&mut self, sample_rate: u32, hz: f64, q: f64) {
        let (c, alpha, a0) = Biquad::prepare(sample_rate, hz, q);
        self.set(alpha, 0.0, -alpha, a0, -2.0 * c, 1.0 - alpha);
    }

    /// Clear the delay state.
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    /// Filter one sample.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y as f32
    }

    /// Filter a buffer in place.
    pub fn process_buffer(&mut self, buf: &mut [f32]) {
        for v in buf {
            *v = self.process(*v);
        }
    }
}

/// One-pole low-pass (`y += (1 − a)(x − y)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnePole {
    a: f64,
    z: f64,
}

impl OnePole {
    /// One-pole low-pass with its −3 dB point near `hz`.
    pub fn lowpass(sample_rate: u32, hz: f64) -> OnePole {
        let sr = if sample_rate == 0 { 1.0 } else { sample_rate as f64 };
        let w = 2.0 * PI * clamp_cutoff(hz, sample_rate) / sr;
        OnePole { a: (-w).exp(), z: 0.0 }
    }

    /// Smoothing coefficient in (0, 1): closer to 1 is a lower cutoff.
    pub fn coefficient(&self) -> f64 {
        self.a
    }

    /// Clear the state.
    pub fn reset(&mut self) {
        self.z = 0.0;
    }

    /// Filter one sample.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.z += (1.0 - self.a) * (x as f64 - self.z);
        self.z as f32
    }

    /// Filter a buffer in place.
    pub fn process_buffer(&mut self, buf: &mut [f32]) {
        for v in buf {
            *v = self.process(*v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    fn sine(hz: f64, sr: u32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * PI * hz * i as f64 / sr as f64).sin() as f32).collect()
    }

    #[test]
    fn lowpass_passes_low_and_blocks_high() {
        let sr = 48_000;
        let mut lp = Biquad::lowpass(sr, 500.0, 0.707);
        let mut low = sine(50.0, sr, 48_000);
        lp.process_buffer(&mut low);
        let mut lp = Biquad::lowpass(sr, 500.0, 0.707);
        let mut high = sine(8_000.0, sr, 48_000);
        lp.process_buffer(&mut high);
        assert!(rms(&low[4_000..]) > 0.68);
        assert!(rms(&high[4_000..]) < 0.01);
    }

    #[test]
    fn highpass_and_bandpass_shapes() {
        let sr = 48_000;
        let mut hp = Biquad::highpass(sr, 2_000.0, 0.707);
        let mut low = sine(100.0, sr, 48_000);
        hp.process_buffer(&mut low);
        assert!(rms(&low[4_000..]) < 0.01);
        let mut bp = Biquad::bandpass(sr, 1_000.0, 4.0);
        let mut centre = sine(1_000.0, sr, 48_000);
        bp.process_buffer(&mut centre);
        assert!((rms(&centre[8_000..]) - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.05);
        let mut bp = Biquad::bandpass(sr, 1_000.0, 4.0);
        let mut far = sine(100.0, sr, 48_000);
        bp.process_buffer(&mut far);
        assert!(rms(&far[8_000..]) < 0.05);
    }

    #[test]
    fn one_pole_smooths() {
        let mut op = OnePole::lowpass(48_000, 100.0);
        let mut v = sine(10_000.0, 48_000, 4_800);
        op.process_buffer(&mut v);
        assert!(rms(&v[480..]) < 0.02);
        let mut op = OnePole::lowpass(48_000, 100.0);
        let mut step = vec![1.0f32; 48_000];
        op.process_buffer(&mut step);
        assert!((step[47_999] - 1.0).abs() < 1e-3);
    }

    #[test]
    fn degenerate_parameters_do_not_produce_nan() {
        let mut filters = [
            Biquad::lowpass(0, f64::NAN, f64::NAN),
            Biquad::highpass(48_000, -5.0, 0.0),
            Biquad::bandpass(48_000, 1e9, f64::INFINITY),
            Biquad::lowpass(48_000, 0.0, 1e9),
        ];
        for f in &mut filters {
            for i in 0..1000 {
                let y = f.process(if i % 2 == 0 { 1.0 } else { -1.0 });
                assert!(y.is_finite());
            }
        }
        let mut op = OnePole::lowpass(0, f64::NAN);
        assert!(op.process(1.0).is_finite());
        assert_eq!(clamp_cutoff(f64::NAN, 48_000), 1_000.0);
        assert_eq!(clamp_cutoff(1e9, 48_000), 48_000.0 * 0.45);
        assert!((q_from_resonance(0.6) - 5.9).abs() < 1e-9);
        assert_eq!(q_from_resonance(f64::NAN), 0.5);
    }
}
