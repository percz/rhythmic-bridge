//! RBJ ("Audio EQ Cookbook") biquads and the 4th-order Butterworth band-pass used
//! for the *filtered preview* of a frequency band. The preview is a
//! listening aid for a detected component's band; it is not stem isolation.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

/// Quality factors of the two 2nd-order sections of a 4th-order Butterworth
/// filter: `1 / (2 cos(π/8))` and `1 / (2 cos(3π/8))`.
const BUTTERWORTH4_Q: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_376_5];

use rb_core::AudioBuffer;

/// Second-order IIR section (transposed direct form II, `f64` state).
///
/// Constructors never fail: a non-positive or non-finite sample rate, or a
/// non-finite frequency, gives a pass-through section; the frequency is
/// clamped inside `(0, Nyquist)` and a non-positive `q` becomes `1/√2`.
/// [`Biquad::process`] never panics and recovers from non-finite input.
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
    /// A pass-through section.
    pub fn identity() -> Biquad {
        Biquad { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }

    /// RBJ low-pass with cutoff `hz` and quality `q` (`1/√2` = Butterworth).
    pub fn lowpass(sample_rate: f64, hz: f64, q: f64) -> Biquad {
        let Some((cos_w0, alpha)) = rbj_terms(sample_rate, hz, q) else {
            return Biquad::identity();
        };
        let b1 = 1.0 - cos_w0;
        Biquad::normalised(b1 / 2.0, b1, b1 / 2.0, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
    }

    /// RBJ high-pass with cutoff `hz` and quality `q` (`1/√2` = Butterworth).
    pub fn highpass(sample_rate: f64, hz: f64, q: f64) -> Biquad {
        let Some((cos_w0, alpha)) = rbj_terms(sample_rate, hz, q) else {
            return Biquad::identity();
        };
        let sum = 1.0 + cos_w0;
        Biquad::normalised(sum / 2.0, -sum, sum / 2.0, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
    }

    /// RBJ band-pass (constant 0 dB peak gain) centred on `hz`; `q` sets the
    /// bandwidth (`hz / q` between the −3 dB points).
    pub fn bandpass(sample_rate: f64, hz: f64, q: f64) -> Biquad {
        let Some((cos_w0, alpha)) = rbj_terms(sample_rate, hz, q) else {
            return Biquad::identity();
        };
        Biquad::normalised(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
    }

    fn normalised(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Biquad {
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z1: 0.0, z2: 0.0 }
    }

    /// Normalised coefficients `[b0, b1, b2, a1, a2]` (`a0 = 1`).
    pub fn coefficients(&self) -> [f64; 5] {
        [self.b0, self.b1, self.b2, self.a1, self.a2]
    }

    /// Filter one sample. Non-finite input counts as 0; if the state ever
    /// becomes non-finite it is cleared and 0 is returned.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let x = if x.is_finite() { f64::from(x) } else { 0.0 };
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        if y.is_finite() {
            y as f32
        } else {
            self.reset();
            0.0
        }
    }

    /// Clear the delay line (coefficients are kept).
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// `(cos ω0, α)` for the RBJ formulas, or `None` when the parameters cannot
/// describe a filter (the caller then passes the signal through).
fn rbj_terms(sample_rate: f64, hz: f64, q: f64) -> Option<(f64, f64)> {
    if !(sample_rate.is_finite() && sample_rate > 0.0) || !hz.is_finite() {
        return None;
    }
    let hz = hz.clamp(sample_rate * 1e-6, sample_rate * 0.499_99);
    let q = if q.is_finite() && q > 0.0 { q } else { FRAC_1_SQRT_2 };
    let w0 = 2.0 * PI * hz / sample_rate;
    Some((w0.cos(), w0.sin() / (2.0 * q)))
}

/// 4th-order Butterworth band-pass for the *filtered preview* of a band.
///
/// A 4th-order Butterworth high-pass at `low_hz` (skipped when
/// `low_hz <= 20`) followed by a 4th-order Butterworth low-pass at `high_hz`
/// (skipped when `high_hz >= 0.45 · sample_rate`), each built from two
/// 2nd-order biquads and run per channel with fresh filter state. The edges
/// are the −3 dB points, the skirts fall at 24 dB per octave and the pass
/// band is flat (within 0.1 dB at the centre of a band an octave or more
/// wide). All sections are stable for every edge frequency (edges are
/// clamped inside `(0, Nyquist)`); an inverted band (`low_hz >= high_hz`)
/// is not an error and simply leaves next to nothing. Returns a new buffer;
/// the input is untouched. This is **not** stem isolation: everything inside
/// the band stays.
pub fn band_filter(buf: &AudioBuffer, low_hz: f64, high_hz: f64) -> AudioBuffer {
    let mut out = buf.clone();
    let channels = usize::from(buf.channels);
    let sample_rate = f64::from(buf.sample_rate);
    if channels == 0 || buf.frames() == 0 || sample_rate <= 0.0 {
        return out;
    }
    let use_hp = low_hz.is_finite() && low_hz > 20.0;
    let use_lp = high_hz.is_finite() && high_hz < 0.45 * sample_rate;
    if !use_hp && !use_lp {
        return out;
    }
    for channel in 0..channels {
        let mut stages: Vec<Biquad> = Vec::with_capacity(4);
        if use_hp {
            stages.extend(BUTTERWORTH4_Q.map(|q| Biquad::highpass(sample_rate, low_hz, q)));
        }
        if use_lp {
            stages.extend(BUTTERWORTH4_Q.map(|q| Biquad::lowpass(sample_rate, high_hz, q)));
        }
        for frame in out.data.chunks_exact_mut(channels) {
            let mut v = frame[channel];
            for stage in &mut stages {
                v = stage.process(v);
            }
            frame[channel] = v;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 44_100.0;

    fn sine(hz: f64, seconds: f64) -> Vec<f32> {
        let n = (seconds * SR).round() as usize;
        (0..n).map(|i| (2.0 * PI * hz * i as f64 / SR).sin() as f32).collect()
    }

    /// RMS of the second half of the signal (after the filter transient).
    fn settled_rms(data: &[f32]) -> f64 {
        let tail = &data[data.len() / 2..];
        (tail.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / tail.len() as f64).sqrt()
    }

    fn run(mut filter: Biquad, input: &[f32]) -> Vec<f32> {
        input.iter().map(|&x| filter.process(x)).collect()
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.max(1e-12).log10()
    }

    #[test]
    fn lowpass_attenuates_10k_and_passes_100hz() {
        let lp = Biquad::lowpass(SR, 1_000.0, FRAC_1_SQRT_2);
        let high = sine(10_000.0, 0.2);
        let out = run(lp, &high);
        let attenuation = -db(settled_rms(&out) / settled_rms(&high));
        assert!(attenuation > 20.0, "10 kHz attenuated by only {attenuation:.1} dB");
        let low = sine(100.0, 0.2);
        let out = run(lp, &low);
        let change = db(settled_rms(&out) / settled_rms(&low));
        assert!(change.abs() < 0.5, "100 Hz changed by {change:.2} dB");
    }

    #[test]
    fn highpass_and_bandpass_shapes() {
        let hp = Biquad::highpass(SR, 1_000.0, FRAC_1_SQRT_2);
        let low = sine(100.0, 0.2);
        let attenuation = -db(settled_rms(&run(hp, &low)) / settled_rms(&low));
        assert!(attenuation > 20.0, "HP: 100 Hz attenuated by only {attenuation:.1} dB");
        let high = sine(10_000.0, 0.2);
        let change = db(settled_rms(&run(hp, &high)) / settled_rms(&high));
        assert!(change.abs() < 0.5, "HP: 10 kHz changed by {change:.2} dB");

        let bp = Biquad::bandpass(SR, 1_000.0, 2.0);
        let centre = sine(1_000.0, 0.3);
        let change = db(settled_rms(&run(bp, &centre)) / settled_rms(&centre));
        assert!(change.abs() < 0.2, "BP: centre changed by {change:.2} dB");
        let far = sine(8_000.0, 0.2);
        let attenuation = -db(settled_rms(&run(bp, &far)) / settled_rms(&far));
        assert!(attenuation > 15.0, "BP: 8 kHz attenuated by only {attenuation:.1} dB");
    }

    #[test]
    fn invalid_parameters_pass_through_and_never_panic() {
        let input = sine(440.0, 0.01);
        for filter in [
            Biquad::lowpass(0.0, 1_000.0, 0.7),
            Biquad::lowpass(f64::NAN, 1_000.0, 0.7),
            Biquad::highpass(SR, f64::NAN, 0.7),
            Biquad::bandpass(f64::INFINITY, 1_000.0, 0.7),
            Biquad::identity(),
            Biquad::default(),
        ] {
            assert_eq!(filter.coefficients(), [1.0, 0.0, 0.0, 0.0, 0.0]);
            assert_eq!(run(filter, &input), input);
        }
        // Out-of-range frequency / q are clamped, not fatal.
        let mut odd = Biquad::lowpass(SR, 1e9, -3.0);
        assert!(odd.coefficients().iter().all(|c| c.is_finite()));
        let mut clean = Biquad::lowpass(SR, -5.0, f64::NAN);
        for &x in &input {
            assert!(odd.process(x).is_finite());
            assert!(clean.process(x).is_finite());
        }
        // Non-finite input is swallowed and the state stays usable.
        let mut lp = Biquad::lowpass(SR, 1_000.0, 0.7);
        assert_eq!(lp.process(f32::NAN), 0.0);
        assert!(lp.process(0.5).is_finite());
        lp.reset();
        assert_eq!(lp.process(0.0), 0.0);
    }

    #[test]
    fn band_filter_rejects_60hz_and_passes_2khz() {
        let make = |hz: f64| {
            let mono = sine(hz, 0.3);
            let mut data = Vec::with_capacity(mono.len() * 2);
            for v in mono {
                data.push(v);
                data.push(v * 0.5);
            }
            AudioBuffer { sample_rate: SR as u32, channels: 2, data }
        };
        let low = make(60.0);
        let out = band_filter(&low, 1_000.0, 4_000.0);
        assert_eq!(out.channels, 2);
        assert_eq!(out.frames(), low.frames());
        let attenuation = -db(settled_rms(&out.data) / settled_rms(&low.data));
        assert!(attenuation > 24.0, "60 Hz attenuated by only {attenuation:.1} dB");

        let mid = make(2_000.0);
        let out = band_filter(&mid, 1_000.0, 4_000.0);
        let change = db(settled_rms(&out.data) / settled_rms(&mid.data));
        // The centre of this two-octave band is flat (4th-order Butterworth
        // edges, each one octave away).
        assert!(change.abs() < 0.1, "2 kHz changed by {change:.2} dB");
        assert!(out.is_finite());
        // The input is untouched.
        assert_eq!(mid, make(2_000.0));
    }

    #[test]
    fn band_filter_edge_cases() {
        let buf = AudioBuffer { sample_rate: SR as u32, channels: 1, data: sine(500.0, 0.05) };
        // Whole band: nothing to do, identical copy.
        assert_eq!(band_filter(&buf, 20.0, 30_000.0), buf);
        assert_eq!(band_filter(&buf, f64::NAN, f64::INFINITY), buf);
        // Only one side applied.
        let hp_only = band_filter(&buf, 1_000.0, 30_000.0);
        assert!(settled_rms(&hp_only.data) < settled_rms(&buf.data) * 0.2);
        let lp_only = band_filter(&buf, 0.0, 200.0);
        assert!(settled_rms(&lp_only.data) < settled_rms(&buf.data) * 0.2);
        // Degenerate buffers never panic.
        assert!(band_filter(&AudioBuffer::new(44_100, 2), 100.0, 1_000.0).is_empty());
        assert!(band_filter(&AudioBuffer::new(0, 2), 100.0, 1_000.0).is_empty());
        let odd = AudioBuffer { sample_rate: 44_100, channels: 0, data: vec![0.1, 0.2] };
        assert_eq!(band_filter(&odd, 100.0, 1_000.0), odd);
    }

    /// Steady-state gain in dB of `band_filter(low, high)` for a sine at
    /// `hz`, at sample rate `sr` (mono).
    fn band_gain_db(sr: u32, low: f64, high: f64, hz: f64) -> f64 {
        let n = (0.6 * f64::from(sr)) as usize;
        let data: Vec<f32> = (0..n).map(|i| (2.0 * PI * hz * i as f64 / f64::from(sr)).sin() as f32).collect();
        let input = AudioBuffer::from_mono(sr, data);
        let out = band_filter(&input, low, high);
        db(settled_rms(&out.data) / settled_rms(&input.data))
    }

    /// The band edges are the −3 dB points, the pass band is flat and the
    /// skirts fall at 24 dB per octave — at both studio rates.
    #[test]
    fn band_filter_edges_are_the_minus_3_db_points() {
        for sr in [44_100u32, 48_000] {
            for (low, high) in [(100.0, 300.0), (300.0, 1_000.0), (1_000.0, 4_000.0), (4_000.0, 8_000.0)] {
                let at_low = band_gain_db(sr, low, high, low);
                let at_high = band_gain_db(sr, low, high, high);
                assert!((at_low + 3.01).abs() < 0.15, "{sr} Hz, {low}-{high}: low edge at {at_low:.2} dB");
                assert!((at_high + 3.01).abs() < 0.15, "{sr} Hz, {low}-{high}: high edge at {at_high:.2} dB");
                let centre = band_gain_db(sr, low, high, (low * high).sqrt());
                assert!(centre.abs() < 0.6, "{sr} Hz, {low}-{high}: centre at {centre:.2} dB");
                // One octave outside each edge: at least 23 dB down (4th order).
                let below = band_gain_db(sr, low, high, low / 2.0);
                let above = band_gain_db(sr, low, high, high * 2.0);
                assert!(below < -23.0, "{sr} Hz, {low}-{high}: an octave below at {below:.1} dB");
                assert!(above < -23.0, "{sr} Hz, {low}-{high}: an octave above at {above:.1} dB");
            }
            // The narrow top band of the default analysis bands stays usable.
            let centre = band_gain_db(sr, 8_000.0, 11_025.0, 9_400.0);
            assert!(centre > -2.0, "{sr} Hz: hats band centre at {centre:.2} dB");
        }
    }

    /// Every section the band filter can build has its poles inside the unit
    /// circle, and its impulse response dies away.
    #[test]
    fn band_filter_is_stable() {
        for sr in [8_000.0, 22_050.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for hz in [0.0, 1e-3, 20.5, 25.0, 100.0, 1_000.0, 0.2 * sr, 0.449 * sr, 0.5 * sr, 10.0 * sr] {
                for q in BUTTERWORTH4_Q {
                    for section in [Biquad::highpass(sr, hz, q), Biquad::lowpass(sr, hz, q)] {
                        let [_, _, _, a1, a2] = section.coefficients();
                        assert!(a2.abs() < 1.0 && a1.abs() < 1.0 + a2, "unstable section at {hz} Hz / {sr} Hz: a1 {a1}, a2 {a2}");
                    }
                }
            }
        }
        for sr in [44_100u32, 192_000] {
            let mut impulse = AudioBuffer::silent(sr, 1, sr as usize * 2);
            impulse.data[0] = 1.0;
            for (low, high) in [(25.0, 60.0), (20.0, 100.0), (8_000.0, 11_025.0), (500.0, 500.0), (2_000.0, 200.0)] {
                let out = band_filter(&impulse, low, high);
                assert!(out.is_finite());
                assert!(out.peak() <= 1.0, "{low}-{high} at {sr}: peak {}", out.peak());
                let tail = out.data[out.data.len() - 1_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(tail < 1e-6, "{low}-{high} at {sr}: impulse response still at {tail} after 2 s");
            }
        }
    }
}
