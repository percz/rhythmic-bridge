//! Stage A: short-time Fourier transform of the mono signal.

use rayon::prelude::*;
use realfft::{RealFftPlanner, RealToComplex};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Magnitude spectrogram. `frames[i][k]` is the magnitude of bin `k` (centre
/// frequency `k · bin_hz`) in frame `i`, whose window is centred at time
/// `i / frame_rate`. Magnitudes are normalised by the window sum, so a
/// full-scale DC signal gives 1.0 and a full-scale sine gives 0.5 in its peak
/// bin (0.25 in the two neighbours, Hann window).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Spectrogram {
    /// Frames per second (`sample_rate / hop`).
    pub frame_rate: f64,
    /// Bin spacing in Hz (`sample_rate / fft_size`).
    pub bin_hz: f64,
    /// Magnitude per bin per frame (`fft_size / 2 + 1` bins per frame).
    pub frames: Vec<Vec<f32>>,
}

impl Spectrogram {
    /// Number of frames.
    pub fn num_frames(&self) -> usize {
        self.frames.len()
    }

    /// Number of bins per frame (0 when there are no frames).
    pub fn num_bins(&self) -> usize {
        self.frames.first().map_or(0, Vec::len)
    }

    /// Bins whose centre frequency lies in `[low_hz, high_hz)`; empty for
    /// degenerate inputs or bands above Nyquist.
    pub fn bin_range(&self, low_hz: f64, high_hz: f64) -> std::ops::Range<usize> {
        let bins = self.num_bins();
        if bins == 0 || !crate::positive(self.bin_hz) || !low_hz.is_finite() || !high_hz.is_finite() || high_hz <= low_hz {
            return 0..0;
        }
        let lo = ((low_hz.max(0.0) / self.bin_hz).ceil()).min(bins as f64) as usize;
        let hi = ((high_hz.max(0.0) / self.bin_hz).ceil()).min(bins as f64) as usize;
        lo..hi.max(lo)
    }

    /// Duration covered by the frames in seconds.
    pub fn duration_seconds(&self) -> f64 {
        if self.frame_rate > 0.0 {
            self.frames.len() as f64 / self.frame_rate
        } else {
            0.0
        }
    }
}

/// Periodic Hann window of length `n`.
pub fn hann_window(n: usize) -> Vec<f32> {
    if n == 0 {
        return Vec::new();
    }
    (0..n).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()) as f32).collect()
}

/// Magnitude STFT with a periodic Hann window. Frames are centred (zero
/// padded at both ends) so frame `i` is at time `i · hop / sample_rate`;
/// there are `ceil(len / hop)` frames. Degenerate arguments are sanitised
/// (`fft_size ≥ 2`, `hop ≥ 1`); an empty signal gives no frames.
pub fn stft(mono: &[f32], sample_rate: u32, fft_size: usize, hop: usize) -> Spectrogram {
    let fft_size = fft_size.max(2);
    let hop = hop.max(1);
    let sr = sample_rate as f64;
    let frame_rate = if sample_rate > 0 { sr / hop as f64 } else { 0.0 };
    let bin_hz = if sample_rate > 0 { sr / fft_size as f64 } else { 0.0 };
    let n = mono.len();
    if n == 0 {
        return Spectrogram { frame_rate, bin_hz, frames: Vec::new() };
    }
    let n_frames = n.div_ceil(hop);
    let window = hann_window(fft_size);
    let inv = 1.0 / window.iter().sum::<f32>().max(f32::EPSILON);
    let mut planner = RealFftPlanner::<f32>::new();
    let fft: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(fft_size);
    let bins = fft_size / 2 + 1;
    let half = (fft_size / 2) as i64;
    let frames: Vec<Vec<f32>> = (0..n_frames)
        .into_par_iter()
        .map_init(
            || (fft.make_input_vec(), fft.make_output_vec(), fft.make_scratch_vec()),
            |(input, output, scratch), i| {
                let start = (i * hop) as i64 - half;
                for (j, (slot, w)) in input.iter_mut().zip(window.iter()).enumerate() {
                    let idx = start + j as i64;
                    let v = if idx >= 0 && (idx as usize) < n { mono[idx as usize] } else { 0.0 };
                    *slot = if v.is_finite() { v * w } else { 0.0 };
                }
                if fft.process_with_scratch(input, output, scratch).is_err() {
                    return vec![0.0; bins];
                }
                output.iter().map(|c| c.norm() * inv).collect()
            },
        )
        .collect();
    Spectrogram { frame_rate, bin_hz, frames }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_lands_in_the_right_bin_with_unit_scale() {
        let sr = 22_050u32;
        let hz = 10.0 * sr as f64 / 2048.0; // exactly bin 10
        let mono: Vec<f32> = (0..sr as usize).map(|i| (2.0 * std::f64::consts::PI * hz * i as f64 / sr as f64).sin() as f32).collect();
        let spec = stft(&mono, sr, 2048, 256);
        assert_eq!(spec.num_bins(), 1025);
        assert_eq!(spec.num_frames(), 22_050usize.div_ceil(256));
        let frame = &spec.frames[spec.num_frames() / 2];
        let (k, m) = frame.iter().enumerate().fold((0, 0.0f32), |a, (k, &m)| if m > a.1 { (k, m) } else { a });
        assert_eq!(k, 10);
        assert!((m - 0.5).abs() < 0.01, "peak magnitude {m}");
        assert!((frame[9] - 0.25).abs() < 0.01);
        assert!((spec.bin_hz - sr as f64 / 2048.0).abs() < 1e-9);
        assert!((spec.frame_rate - sr as f64 / 256.0).abs() < 1e-9);
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let empty = stft(&[], 22_050, 2048, 256);
        assert_eq!(empty.num_frames(), 0);
        assert_eq!(empty.bin_range(20.0, 100.0), 0..0);
        let tiny = stft(&[1.0, f32::NAN, 0.5], 22_050, 0, 0);
        assert_eq!(tiny.num_frames(), 3);
        assert!(tiny.frames.iter().flatten().all(|v| v.is_finite()));
        let zero_rate = stft(&[0.0; 100], 0, 64, 16);
        assert_eq!(zero_rate.frame_rate, 0.0);
    }

    #[test]
    fn bin_ranges_follow_band_edges() {
        let spec = stft(&[0.0; 4096], 22_050, 2048, 256);
        assert_eq!(spec.bin_range(20.0, 100.0), 2..10);
        assert_eq!(spec.bin_range(100.0, 300.0), 10..28);
        assert_eq!(spec.bin_range(8_000.0, 11_025.0), 744..1024);
        assert_eq!(spec.bin_range(12_000.0, 20_000.0), 1025..1025);
        assert_eq!(spec.bin_range(f64::NAN, 100.0), 0..0);
    }
}
