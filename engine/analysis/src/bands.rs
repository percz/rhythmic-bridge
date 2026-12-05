//! Band energy and onset (positive spectral flux) envelopes.

use crate::stft::Spectrogram;
use rb_core::Band;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// Compression of the magnitude before differencing: `log(1 + γ·m)`.
pub const FLUX_GAMMA: f32 = 100.0;
/// Floor of the relative energy envelope in dB.
pub const ENERGY_FLOOR_DB: f32 = -90.0;
/// Absolute band energy (sum of squared normalised magnitudes) above which a
/// frame counts as active: a sine at about −56 dBFS.
pub const ACTIVITY_THRESHOLD: f64 = 1e-6;
/// Smallest flux normaliser, so that digital silence stays at 0 instead of
/// being amplified to full scale.
pub const FLUX_NORMALISATION_FLOOR: f32 = 1e-2;
/// Fraction of the STFT window by which the log-compressed flux of a centred
/// frame leads the audible onset (measured on percussive bursts of 5 ms to
/// 40 ms over a 30 dB amplitude range; the residual spread is about ±4 ms at
/// the default settings). The flux is delayed by this amount, interpolated to
/// a fraction of a frame, so that onsets and phases line up with the audio.
pub const FLUX_LEAD_FRACTION: f64 = 0.16;
/// Onset depth (see [`BandEnvelopes::onset_depth`]) at or below which a band's
/// flux is treated as the ripple of steady tones, not as onsets.
pub const ONSET_DEPTH_MIN: f64 = 0.07;
/// Onset depth from which a band's periodicities are trusted fully.
pub const ONSET_DEPTH_FULL: f64 = 0.15;

/// Per-band envelopes at the spectrogram frame rate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct BandEnvelopes {
    /// Frames per second of the envelopes.
    pub frame_rate: f64,
    /// Band energy per frame in dB relative to the loudest frame (floor −90).
    pub energy_db: Vec<f32>,
    /// Positive spectral flux, smoothed, normalised so the 99th percentile is 1
    /// (less when the band has no real onsets, see `onset_depth`) and clipped
    /// to 0..1; delayed by [`flux_lead_frames`] to align with the audio.
    pub flux: Vec<f32>,
    /// Fraction of frames whose energy exceeds [`ACTIVITY_THRESHOLD`] (0..1).
    pub activity: f64,
    /// 99th percentile of the un-normalised flux divided by
    /// `log(1 + γ·√(max band energy))`, the flux a single bin would produce
    /// when rising from silence to the band's loudest level. Real onsets give
    /// 0.3 or more (even 20 dB below a steady tone in the same band); the
    /// side-lobe ripple of well separated steady partials stays below 0.06.
    pub onset_depth: f64,
}

/// Trust in a band's onset envelope from its [`BandEnvelopes::onset_depth`]:
/// 0 at or below [`ONSET_DEPTH_MIN`], rising linearly to 1 at
/// [`ONSET_DEPTH_FULL`]. Non-finite input gives 0.
pub fn onset_depth_factor(onset_depth: f64) -> f64 {
    if !onset_depth.is_finite() {
        return 0.0;
    }
    ((onset_depth - ONSET_DEPTH_MIN) / (ONSET_DEPTH_FULL - ONSET_DEPTH_MIN)).clamp(0.0, 1.0)
}

/// Absolute level of a band, used for strength weighting.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct BandLevel {
    /// Mean of the smoothed, un-normalised flux.
    pub mean_raw_flux: f64,
}

/// Number of frames (fractional) by which the flux is delayed to align it
/// with the audio: `FLUX_LEAD_FRACTION · fft_size / hop` (0 for a degenerate
/// spectrogram).
pub fn flux_lead_frames(spec: &Spectrogram) -> f64 {
    if !crate::positive(spec.bin_hz) || !crate::positive(spec.frame_rate) {
        return 0.0;
    }
    let window_frames = spec.frame_rate / spec.bin_hz; // fft_size / hop
    (FLUX_LEAD_FRACTION * window_frames).max(0.0)
}

/// Energy, onset envelope and activity of one band.
///
/// * energy = Σ magnitude² over the band's bins per frame → dB relative to
///   the frame maximum (floor −90 dB);
/// * flux = `Σ_bins max(0, log(1 + γ·m[t][k]) − log(1 + γ·m[t−1][k]))` with
///   γ = 100, 3-frame mean, normalised so the 99th percentile is 1 (floored so
///   silence stays 0), clipped to 0..1 and delayed by [`flux_lead_frames`]
///   (linear interpolation between frames for the fractional part);
/// * activity = fraction of frames above an absolute −56 dBFS-equivalent
///   energy, so silence gives ≈ 0.
pub fn band_envelopes(spec: &Spectrogram, band: &Band) -> BandEnvelopes {
    band_envelopes_detail(spec, band, 0, spec.num_frames()).0
}

/// [`band_envelopes`] of the frames `context..context + len` of `spec`. The
/// frames before (and after) that range are real audio context: the flux of
/// the first frames is computed against them, so a region cut out of
/// sounding audio does not start (or end) with a spurious onset.
pub(crate) fn band_envelopes_detail(spec: &Spectrogram, band: &Band, context: usize, len: usize) -> (BandEnvelopes, BandLevel) {
    let total = spec.num_frames();
    let context = context.min(total);
    let n = len.min(total - context);
    let range = spec.bin_range(band.low_hz, band.high_hz);
    let mut energy_all = vec![0f64; total];
    let mut raw = vec![0f32; total];
    let mut prev = vec![0f32; range.len()];
    for (t, frame) in spec.frames.iter().enumerate() {
        let slice = frame.get(range.clone()).unwrap_or(&[]);
        let mut e = 0f64;
        let mut fl = 0f32;
        for (c_prev, &m) in prev.iter_mut().zip(slice.iter()) {
            let m = if m.is_finite() { m.max(0.0) } else { 0.0 };
            e += m as f64 * m as f64;
            // The frame before the first is silence (the spectrogram's zero
            // padding), so an onset inside frame 0 counts from there too.
            let c = (1.0 + FLUX_GAMMA * m).ln();
            fl += (c - *c_prev).max(0.0);
            *c_prev = c;
        }
        energy_all[t] = e;
        raw[t] = fl;
    }
    // 3-frame mean, delayed by the (fractional) flux lead with linear
    // interpolation; frames before the spectrogram count as 0.
    let delay = flux_lead_frames(spec);
    let whole = delay.floor() as usize;
    let frac = (delay - whole as f64) as f32;
    let smooth_at = |t: usize| -> f32 {
        let a = if t > 0 { raw[t - 1] } else { 0.0 };
        let c = if t + 1 < total { raw[t + 1] } else { 0.0 };
        (a + raw[t] + c) / 3.0
    };
    let delayed_at = |t: usize| -> f32 {
        let a = if t >= whole { smooth_at(t - whole) } else { 0.0 };
        let b = if frac > 0.0 && t > whole { smooth_at(t - whole - 1) } else { 0.0 };
        a * (1.0 - frac) + b * frac
    };
    let delayed: Vec<f32> = (0..n).map(|t| delayed_at(context + t)).collect();
    let energy = &energy_all[context..context + n];
    let mean_raw_flux = delayed.iter().map(|&v| v as f64).sum::<f64>() / n.max(1) as f64;
    let mut sorted = delayed.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let p99 = if n == 0 { 0.0 } else { sorted[((n - 1) as f64 * 0.99).floor() as usize] };
    let max_energy = energy.iter().copied().fold(0.0, f64::max);
    let reference = (1.0 + FLUX_GAMMA as f64 * max_energy.sqrt()).ln();
    let onset_depth = if reference > 1e-9 { p99 as f64 / reference } else { 0.0 };
    // The normaliser never drops below the ripple level of the band, so the
    // envelope of a band without real onsets stays small instead of being
    // blown up to full scale.
    let scale = p99.max(FLUX_NORMALISATION_FLOOR).max((ONSET_DEPTH_MIN * reference) as f32);
    let flux: Vec<f32> = delayed.iter().map(|&v| (v / scale).clamp(0.0, 1.0)).collect();
    let energy_db = energy
        .iter()
        .map(|&e| {
            if max_energy > 0.0 && e > 0.0 {
                (10.0 * (e / max_energy).log10()).max(ENERGY_FLOOR_DB as f64) as f32
            } else {
                ENERGY_FLOOR_DB
            }
        })
        .collect();
    let active = energy.iter().filter(|&&e| e > ACTIVITY_THRESHOLD).count();
    let activity = if n > 0 { active as f64 / n as f64 } else { 0.0 };
    (
        BandEnvelopes { frame_rate: spec.frame_rate, energy_db, flux, activity, onset_depth },
        BandLevel { mean_raw_flux },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stft::stft;

    #[test]
    fn silence_gives_zero_activity_and_flux() {
        let spec = stft(&vec![0.0f32; 22_050], 22_050, 2048, 256);
        let env = band_envelopes(&spec, &Band::new("kick", "Kick", 20.0, 100.0));
        assert_eq!(env.activity, 0.0);
        assert!(env.flux.iter().all(|&v| v == 0.0));
        assert!(env.energy_db.iter().all(|&v| v == ENERGY_FLOOR_DB));
        assert_eq!(env.flux.len(), spec.num_frames());
    }

    #[test]
    fn clicks_produce_flux_peaks_near_the_click() {
        let sr = 22_050u32;
        let mut mono = vec![0.0f32; sr as usize * 2];
        let click_at = 1.0;
        let start = (click_at * sr as f64) as usize;
        for i in 0..400 {
            mono[start + i] = 0.8 * (2.0 * std::f64::consts::PI * 60.0 * i as f64 / sr as f64).sin() as f32;
        }
        let spec = stft(&mono, sr, 2048, 256);
        let env = band_envelopes(&spec, &Band::new("kick", "Kick", 20.0, 100.0));
        let (t, m) = env.flux.iter().enumerate().fold((0, 0.0f32), |a, (t, &v)| if v > a.1 { (t, v) } else { a });
        assert!(m > 0.5, "flux max {m}");
        let t_s = t as f64 / env.frame_rate;
        assert!((t_s - click_at).abs() < 0.03, "flux peak at {t_s}");
        assert!(env.activity > 0.05 && env.activity < 0.3, "activity {}", env.activity);
        assert!((flux_lead_frames(&spec) - 0.16 * 8.0).abs() < 1e-9);
        assert_eq!(flux_lead_frames(&Spectrogram::default()), 0.0);
    }

    #[test]
    fn fractional_delay_interpolates_between_frames() {
        // A one-frame spike in the kick band of a synthetic spectrogram at
        // the default geometry (fft_size / hop = 8 → delay 1.28 frames).
        // Smoothing spreads it over frames 9..=11 (equal thirds); the
        // fractional delay then gives 0.72·s[t−1] + 0.28·s[t−2]:
        // 0.72, 1, 1, 0.28 (relative to the 99th percentile) at 10..=13.
        let bins = 1025;
        let mut frames = vec![vec![0.0f32; bins]; 100];
        frames[10][2..10].fill(0.5);
        let spec = Spectrogram { frame_rate: 86.1328125, bin_hz: 22_050.0 / 2048.0, frames };
        assert!((flux_lead_frames(&spec) - 1.28).abs() < 1e-9);
        let env = band_envelopes(&spec, &Band::new("kick", "Kick", 20.0, 100.0));
        let expected = [(10, 0.72f32), (11, 1.0), (12, 1.0), (13, 0.28)];
        for (t, e) in expected {
            assert!((env.flux[t] - e).abs() < 1e-4, "frame {t}: {} expected {e}", env.flux[t]);
        }
        assert!(env.flux.iter().enumerate().all(|(t, &v)| (10..=13).contains(&t) || v == 0.0), "{:?}", &env.flux[..20]);
        // With a whole-frame delay (fft_size / hop = 25 → 4.0 frames) the
        // plateau is simply shifted.
        let spec4 = Spectrogram { frame_rate: 86.1328125, bin_hz: 86.1328125 / 25.0, ..spec.clone() };
        assert!((flux_lead_frames(&spec4) - 4.0).abs() < 1e-9);
        let env4 = band_envelopes(&spec4, &Band::new("kick", "Kick", 20.0, 100.0));
        assert!(env4.flux[13] > 0.0 && env4.flux[14] > 0.0 && env4.flux[15] > 0.0 && env4.flux[12] == 0.0 && env4.flux[16] == 0.0, "{:?}", &env4.flux[..20]);
        // An onset inside the very first frame is an onset (the frame before
        // it is the zero padding of the STFT).
        let mut first = vec![vec![0.0f32; bins]; 100];
        first[0][2..10].fill(0.5);
        let spec0 = Spectrogram { frame_rate: 86.1328125, bin_hz: 86.1328125 / 25.0, frames: first };
        let env0 = band_envelopes(&spec0, &Band::new("kick", "Kick", 20.0, 100.0));
        assert!(env0.flux[4] > 0.0 && env0.flux[5] > 0.0 && env0.flux[6] == 0.0, "{:?}", &env0.flux[..10]);
    }

    #[test]
    fn depth_separates_onsets_from_the_ripple_of_steady_tones() {
        let sr = 22_050u32;
        let n = sr as usize * 6;
        let tone = |f: f64, i: usize| (2.0 * std::f64::consts::PI * f * i as f64 / sr as f64).sin() as f32;
        let band = Band::new("bass", "Bass", 100.0, 300.0);
        // Two steady partials 57 Hz apart: only side-lobe ripple, analysed with real context.
        let steady: Vec<f32> = (0..n).map(|i| 0.1 * (tone(220.0, i) + tone(277.18, i))).collect();
        let spec = stft(&steady, sr, 2048, 256);
        let (env, _) = band_envelopes_detail(&spec, &band, 10, spec.num_frames() - 20);
        assert_eq!(env.flux.len(), spec.num_frames() - 20);
        assert!(env.activity > 0.99);
        assert!(env.onset_depth < ONSET_DEPTH_MIN, "steady depth {}", env.onset_depth);
        assert_eq!(onset_depth_factor(env.onset_depth), 0.0);
        assert!(env.flux.iter().all(|&v| v < 0.9), "ripple must not be normalised to full scale");
        // Without context the cut itself is an onset at both ends (zero padding).
        let cut = band_envelopes(&spec, &band);
        assert!(cut.flux[..8].iter().any(|&v| v > 0.9));
        // Bursts 20 dB below a steady tone in the same band are still onsets.
        let mut masked: Vec<f32> = (0..n).map(|i| 0.4 * tone(250.0, i)).collect();
        for k in 0..12 {
            let start = (0.1 * sr as f64) as usize + k * (sr as usize / 2);
            for i in 0..400 {
                masked[start + i] += 0.04 * tone(180.0, i);
            }
        }
        let spec = stft(&masked, sr, 2048, 256);
        let (env, _) = band_envelopes_detail(&spec, &band, 10, spec.num_frames() - 20);
        assert!(env.onset_depth > ONSET_DEPTH_FULL, "masked depth {}", env.onset_depth);
        assert_eq!(onset_depth_factor(env.onset_depth), 1.0);
        assert_eq!(onset_depth_factor(f64::NAN), 0.0);
        assert!((onset_depth_factor(0.5 * (ONSET_DEPTH_MIN + ONSET_DEPTH_FULL)) - 0.5).abs() < 1e-9);
        // Context beyond the spectrogram is clamped.
        let (clamped, _) = band_envelopes_detail(&spec, &band, 1_000_000, 5);
        assert!(clamped.flux.is_empty() && clamped.activity == 0.0);
    }

    #[test]
    fn band_above_nyquist_is_silent() {
        let spec = stft(&vec![0.5f32; 4096], 8_000, 1024, 256);
        let env = band_envelopes(&spec, &Band::new("hats", "Hats", 8_000.0, 11_025.0));
        assert_eq!(env.activity, 0.0);
        assert!(env.flux.iter().all(|&v| v == 0.0));
    }
}
