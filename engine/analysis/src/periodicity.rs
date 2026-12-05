//! Stage B: rhythmic spectrum of an onset envelope (x axis = rhythmic
//! frequency in Hz), peak picking, persistence across windows and phase.

use crate::params::AnalysisParams;
use crate::stft::hann_window;
use rb_core::RhythmSpectrum;
use realfft::RealFftPlanner;
use rustfft::num_complex::Complex;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::f64::consts::PI;

/// Shortest envelope (seconds) for which a periodicity is computed.
pub const MIN_PERIODICITY_SECONDS: f64 = 4.0;
/// Minimum peak prominence as a fraction of the spectrum maximum.
pub const PEAK_MIN_PROMINENCE: f64 = 0.12;
/// A peak of the averaged spectrum must exceed this multiple of the local
/// noise floor (see [`PeriodicityPeak::snr`]) to be reported at all.
pub const PEAK_MIN_SNR: f64 = 4.0;
/// A window counts towards the persistence of a peak when it has a local
/// maximum there that exceeds this multiple of the window's own noise floor.
pub const WINDOW_MIN_SNR: f64 = 4.0;
/// Resolution cells (`1 / window length` Hz) analysed beyond `min_hz` and
/// `max_hz` so that lines exactly at the limits are still local maxima.
pub const EDGE_GUARD_CELLS: f64 = 2.0;
/// Relative frequency tolerance when counting a peak as present in a window
/// (clamped to 0.25..1 resolution cells).
pub const PERSISTENCE_TOLERANCE: f64 = 0.03;
/// Windows are zero-padded to the next power of two ≥ this factor × length.
pub const ZERO_PAD_FACTOR: usize = 8;
/// Largest reported line-to-floor ratio.
pub const SNR_CAP: f64 = 1000.0;
/// Half-width of the noise-floor neighbourhood in Hz (at least
/// [`FLOOR_HALF_WIDTH_CELLS`] resolution cells).
pub const FLOOR_HALF_WIDTH_HZ: f64 = 1.5;
/// Minimum half-width of the noise-floor neighbourhood in resolution cells
/// (`1 / window length` Hz each).
pub const FLOOR_HALF_WIDTH_CELLS: f64 = 16.0;

/// One peak of the averaged rhythmic spectrum.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct PeriodicityPeak {
    /// Rhythmic frequency in Hz (parabolically interpolated).
    pub frequency_hz: f64,
    /// Height of the peak, 0..1 of the band maximum.
    pub magnitude: f64,
    /// Height above the higher of the two surrounding minima, 0..1.
    pub prominence: f64,
    /// Fraction of windows with a significant local maximum (at least
    /// [`WINDOW_MIN_SNR`] × that window's noise floor) within ±3 % of the
    /// frequency (never less than a quarter and never more than one
    /// resolution cell).
    pub persistence: f64,
    /// Time within `[0, period)` at which the envelope is maximal, seconds.
    pub phase_seconds: f64,
    /// Height of the peak over the local noise floor (lower quartile of the
    /// surrounding spectrum), capped at [`SNR_CAP`].
    pub snr: f64,
}

/// Averaged rhythmic spectrum of one envelope with its peaks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Periodicity {
    /// Score spectrum (FFT magnitude × autocorrelation support), max 1, at the
    /// zero-padded FFT-bin resolution restricted to `min_hz..max_hz`.
    pub spectrum: RhythmSpectrum,
    /// Peaks sorted by `magnitude · persistence`, strongest first.
    pub peaks: Vec<PeriodicityPeak>,
    /// Number of analysis windows that were averaged.
    pub windows: usize,
}

/// `Periodicity` plus the window layout and, per peak, the first and last
/// window in which it was present (used for `time_range`).
#[derive(Clone, Debug, Default)]
pub(crate) struct PeriodicityDetail {
    pub periodicity: Periodicity,
    /// Window start times in seconds.
    pub window_starts: Vec<f64>,
    /// Window length in seconds.
    pub window_seconds: f64,
    /// `(first, last)` window index per peak.
    pub peak_windows: Vec<(usize, usize)>,
}

/// Periodicity of an onset envelope.
///
/// Windows of `params.window_seconds` with `params.window_overlap` overlap
/// (an envelope shorter than the window is one window; shorter than 4 s gives
/// an empty result). Per window: mean removed, Hann, zero-padded to the next
/// power of two ≥ 8× the length, real FFT magnitude restricted to
/// `min_hz..max_hz`, combined with the autocorrelation as
/// `score(f) = |X(f)| / max|X| · (0.5 + 0.5·max(0, acf(1/f)))`. Scores are
/// averaged across windows and normalised to 1. Peaks are local maxima with
/// prominence ≥ 0.12 that stand at least [`PEAK_MIN_SNR`] × above the local
/// noise floor (the lower quartile of the surrounding ±1.5 Hz of spectrum:
/// noise-like spectra stay below about 9, real lines reach tens to
/// hundreds), interpolated parabolically; the top `max_components_per_band`
/// by `magnitude · persistence` are kept, each refined in frequency
/// ([`refine_frequency`]) and with its phase over the whole envelope
/// ([`phase_at`]). A few resolution cells beyond `min_hz` and `max_hz` are
/// analysed as well, so a line exactly at a limit is still found; the
/// returned spectrum covers `min_hz..max_hz` only.
pub fn periodicity(envelope: &[f32], frame_rate: f64, params: &AnalysisParams) -> Periodicity {
    periodicity_detail(envelope, frame_rate, params).periodicity
}

pub(crate) fn periodicity_detail(envelope: &[f32], frame_rate: f64, params: &AnalysisParams) -> PeriodicityDetail {
    let empty = PeriodicityDetail::default();
    if !(frame_rate.is_finite() && frame_rate > 0.0) {
        return empty;
    }
    let n = envelope.len();
    if (n as f64) < MIN_PERIODICITY_SECONDS * frame_rate || n < 8 {
        return empty;
    }
    let min_hz = if params.min_hz.is_finite() && params.min_hz > 0.0 { params.min_hz } else { 0.5 };
    let max_hz = if params.max_hz.is_finite() && params.max_hz > min_hz { params.max_hz } else { min_hz * 2.0 };
    let window_seconds = if params.window_seconds.is_finite() && params.window_seconds > 0.0 { params.window_seconds } else { 12.0 };
    let overlap = if params.window_overlap.is_finite() { params.window_overlap.clamp(0.0, 0.95) } else { 0.5 };
    let win = ((window_seconds * frame_rate).round() as usize).clamp(8, n);
    let hop = ((win as f64 * (1.0 - overlap)).round() as usize).max(1);
    let mut starts: Vec<usize> = Vec::new();
    let mut s = 0;
    while s + win <= n {
        starts.push(s);
        s += hop;
    }
    if let Some(&last) = starts.last() {
        if n - (last + win) > win / 4 {
            starts.push(n - win);
        }
    } else {
        starts.push(0);
    }
    let n_windows = starts.len();

    let fft_len = (ZERO_PAD_FACTOR * win).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(fft_len);
    let inv = planner.plan_fft_inverse(fft_len);
    let bin_hz = frame_rate / fft_len as f64;
    // Reported range.
    let out_min = ((min_hz / bin_hz).ceil() as usize).max(1);
    let out_max = ((max_hz / bin_hz).floor() as usize).min(fft_len / 2);
    if out_min > out_max {
        return empty;
    }
    // Analysed range: a guard of a few resolution cells on either side.
    let cell_hz = frame_rate / win as f64;
    let guard = (EDGE_GUARD_CELLS * cell_hz / bin_hz).ceil() as usize;
    let k_min = out_min.saturating_sub(guard).max(1);
    let k_max = (out_max + guard).min(fft_len / 2);
    let n_bins = k_max - k_min + 1;
    let out_range = (out_min - k_min)..(out_max - k_min + 1);
    let max_lag = ((frame_rate / (k_min as f64 * bin_hz)).ceil() as usize + 2).min(fft_len / 2);
    let hann = hann_window(win);

    let mut avg = vec![0f64; n_bins];
    let mut window_maxima: Vec<Vec<f64>> = Vec::with_capacity(n_windows);
    let cell_bins = fft_len as f64 / win as f64;
    let floor_half = (FLOOR_HALF_WIDTH_HZ / bin_hz).max(FLOOR_HALF_WIDTH_CELLS * cell_bins).round() as usize;
    let mut buf = fwd.make_input_vec();
    let mut spec = fwd.make_output_vec();
    let mut scratch = fwd.make_scratch_vec();
    let mut acf_buf = inv.make_output_vec();
    let mut inv_scratch = inv.make_scratch_vec();
    let mut x = vec![0f32; win];
    let mut acf = vec![0f64; max_lag + 1];
    let mut score = vec![0f64; n_bins];

    for &start in &starts {
        let seg = &envelope[start..start + win];
        let mean = seg.iter().map(|&v| if v.is_finite() { v as f64 } else { 0.0 }).sum::<f64>() / win as f64;
        for (xi, &v) in x.iter_mut().zip(seg.iter()) {
            *xi = if v.is_finite() { v - mean as f32 } else { -(mean as f32) };
        }
        // Windowed spectrum.
        buf.iter_mut().for_each(|b| *b = 0.0);
        for ((b, &xi), &w) in buf.iter_mut().zip(x.iter()).zip(hann.iter()) {
            *b = xi * w;
        }
        let mags: Vec<f64> = if fwd.process_with_scratch(&mut buf, &mut spec, &mut scratch).is_ok() {
            spec[k_min..=k_max].iter().map(|c| c.norm() as f64).collect()
        } else {
            vec![0.0; n_bins]
        };
        let max_mag = mags.iter().copied().fold(0.0, f64::max);
        // Autocorrelation of the un-windowed, mean-removed segment (linear,
        // thanks to the zero padding), normalised to acf(0) = 1 and corrected
        // for the zero-padding bias.
        buf.iter_mut().for_each(|b| *b = 0.0);
        buf[..win].copy_from_slice(&x);
        acf.iter_mut().for_each(|a| *a = 0.0);
        if fwd.process_with_scratch(&mut buf, &mut spec, &mut scratch).is_ok() {
            for c in spec.iter_mut() {
                *c = Complex::new(c.norm_sqr(), 0.0);
            }
            // The inverse may report InputValues for a non-zero imaginary part
            // at DC/Nyquist; the imaginary parts are exactly zero here.
            let _ = inv.process_with_scratch(&mut spec, &mut acf_buf, &mut inv_scratch);
            let acf0 = acf_buf[0] as f64;
            if acf0 > 1e-12 {
                for (lag, a) in acf.iter_mut().enumerate() {
                    let unbias = 1.0 / (1.0 - (lag as f64 / win as f64).min(0.75));
                    *a = (acf_buf.get(lag).copied().unwrap_or(0.0) as f64 / acf0 * unbias).clamp(-1.0, 1.0);
                }
            }
        }
        // Combined score.
        for (i, sc) in score.iter_mut().enumerate() {
            let f = (k_min + i) as f64 * bin_hz;
            let lag = frame_rate / f;
            let support = 0.5 + 0.5 * acf_support(&acf, lag);
            *sc = if max_mag > 0.0 { mags[i] / max_mag * support } else { 0.0 };
        }
        for (a, &sc) in avg.iter_mut().zip(score.iter()) {
            *a += sc;
        }
        let floor = noise_floor(&score, floor_half);
        let maxima: Vec<f64> = local_maxima(&score, 0.0)
            .into_iter()
            .filter(|&i| snr_of(score[i], floor[i]) >= WINDOW_MIN_SNR)
            .map(|i| (k_min + i) as f64 * bin_hz)
            .collect();
        window_maxima.push(maxima);
    }

    let avg_max = avg[out_range.clone()].iter().copied().fold(0.0, f64::max);
    if avg_max > 0.0 {
        avg.iter_mut().for_each(|a| *a /= avg_max);
    }
    let frequencies_hz: Vec<f32> = out_range.clone().map(|i| ((k_min + i) as f64 * bin_hz) as f32).collect();
    let magnitudes: Vec<f32> = avg[out_range].iter().map(|&a| a as f32).collect();

    // Peak picking on the averaged spectrum.
    let avg_floor = noise_floor(&avg, floor_half);
    let mut peaks: Vec<(PeriodicityPeak, (usize, usize))> = Vec::new();
    for i in local_maxima(&avg, 0.0) {
        let prominence = prominence_at(&avg, i);
        let snr = snr_of(avg[i], avg_floor[i]);
        if prominence < PEAK_MIN_PROMINENCE || snr < PEAK_MIN_SNR {
            continue;
        }
        let (offset, height) = refine_peak(&avg, i);
        let frequency_hz = ((k_min + i) as f64 + offset) * bin_hz;
        if frequency_hz < min_hz - 0.25 * cell_hz || frequency_hz > max_hz + 0.25 * cell_hz {
            continue;
        }
        let tolerance = (PERSISTENCE_TOLERANCE * frequency_hz).clamp(0.25 * cell_hz, cell_hz);
        let present: Vec<usize> = window_maxima
            .iter()
            .enumerate()
            .filter(|(_, m)| m.iter().any(|&fw| (fw - frequency_hz).abs() <= tolerance))
            .map(|(w, _)| w)
            .collect();
        let persistence = present.len() as f64 / n_windows as f64;
        let windows = match (present.first(), present.last()) {
            (Some(&a), Some(&b)) => (a, b),
            _ => (0, n_windows - 1),
        };
        let peak = PeriodicityPeak {
            frequency_hz,
            magnitude: height.clamp(0.0, 1.0),
            prominence: prominence.clamp(0.0, 1.0),
            persistence,
            phase_seconds: 0.0,
            snr,
        };
        peaks.push((peak, windows));
    }
    peaks.sort_by(|a, b| {
        let sa = a.0.magnitude * a.0.persistence;
        let sb = b.0.magnitude * b.0.persistence;
        sb.partial_cmp(&sa).unwrap_or(Ordering::Equal).then(a.0.frequency_hz.partial_cmp(&b.0.frequency_hz).unwrap_or(Ordering::Equal))
    });
    peaks.truncate(params.max_components_per_band);
    let mut peak_windows = Vec::with_capacity(peaks.len());
    let mut out_peaks = Vec::with_capacity(peaks.len());
    for (mut peak, windows) in peaks {
        peak.frequency_hz = refine_frequency(envelope, frame_rate, peak.frequency_hz);
        peak.phase_seconds = phase_at(envelope, frame_rate, peak.frequency_hz);
        out_peaks.push(peak);
        peak_windows.push(windows);
    }

    PeriodicityDetail {
        periodicity: Periodicity { spectrum: RhythmSpectrum { frequencies_hz, magnitudes }, peaks: out_peaks, windows: n_windows },
        window_starts: starts.iter().map(|&s| s as f64 / frame_rate).collect(),
        window_seconds: win as f64 / frame_rate,
        peak_windows,
    }
}

/// Phase of a periodicity: `Σ w(n)·(env[n] − mean)·exp(−i·2π·f·n / frame_rate)`
/// over the whole envelope with a Hann weight `w` (the mean is removed, and
/// the weight keeps it from leaking back, so that the DC level of the
/// envelope does not bias the line); the returned time (within `[0, 1/f)`)
/// is where the envelope is maximal, `(−arg / (2π f)) mod period`. A click
/// train at `0.1 + k·T` gives 0.1. When `frequency_hz` is slightly off the
/// true rate the result is the phase at the envelope centre extrapolated to
/// `t = 0`, which is the grid that fits the whole envelope best. Degenerate
/// inputs give 0.
pub fn phase_at(envelope: &[f32], frame_rate: f64, frequency_hz: f64) -> f64 {
    if !(frame_rate.is_finite() && frame_rate > 0.0) || !(frequency_hz.is_finite() && frequency_hz > 0.0) {
        return 0.0;
    }
    let (re, im) = dft_at(envelope, 0, envelope.len(), frame_rate, frequency_hz);
    if re.abs() < 1e-12 && im.abs() < 1e-12 {
        return 0.0;
    }
    let period = 1.0 / frequency_hz;
    let phase = (-im.atan2(re) / (2.0 * PI * frequency_hz)).rem_euclid(period);
    if phase.is_finite() {
        phase
    } else {
        0.0
    }
}

/// Relative magnitude a refined frequency may lose against the input before
/// the correction is rejected (see [`refine_frequency`]).
pub const REFINE_MAGNITUDE_TOLERANCE: f64 = 0.005;

/// Hann-weighted complex sum `Σ w(n)·(env[n] − mean)·exp(−i·2π·f·n /
/// frame_rate)` over `envelope[start..end]` using the global index `n` as the
/// time base. The mean is that of the finite samples of the whole envelope;
/// non-finite samples are skipped. The Hann weight (symmetric about the
/// segment centre, so the phase of a line still refers to that centre) keeps
/// the removed DC level from leaking back into the sum when the segment does
/// not hold a whole number of periods: with a plain rectangle that leakage is
/// several per cent of the line and biases both the phase and the
/// phase-progression frequency estimate.
fn dft_at(envelope: &[f32], start: usize, end: usize, frame_rate: f64, frequency_hz: f64) -> (f64, f64) {
    let end = end.min(envelope.len());
    if start >= end {
        return (0.0, 0.0);
    }
    let (sum, count) = envelope.iter().filter(|v| v.is_finite()).fold((0.0f64, 0usize), |(s, c), &v| (s + v as f64, c + 1));
    let mean = if count > 0 { sum / count as f64 } else { 0.0 };
    let w = 2.0 * PI * frequency_hz / frame_rate;
    let len = (end - start) as f64;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in envelope[start..end].iter().enumerate() {
        if !v.is_finite() {
            continue;
        }
        let window = 0.5 - 0.5 * (2.0 * PI * (i as f64 + 0.5) / len).cos();
        let x = (v as f64 - mean) * window;
        let (s, c) = (w * (start + i) as f64).sin_cos();
        re += x * c;
        im -= x * s;
    }
    (re, im)
}

/// Refine a periodicity frequency from the phase progression between the
/// two halves of the envelope: a sinusoid at `f·(1 + ε)` advances its
/// measured phase by `2π·ε·f·Δt` between the (Hann-weighted) half centres.
/// The result is kept within ±2 % of the input and is only accepted when the
/// magnitude of the line over the whole envelope does not drop by more than
/// [`REFINE_MAGNITUDE_TOLERANCE`] (the input is returned when the envelope
/// is too short, silent or the correction is implausible). On a clean pulse
/// train of 24 s or more the result is within 0.02 % of the true rate.
pub fn refine_frequency(envelope: &[f32], frame_rate: f64, frequency_hz: f64) -> f64 {
    let n = envelope.len();
    if n < 16 || !crate::positive(frame_rate) || !crate::positive(frequency_hz) {
        return frequency_hz;
    }
    let half = n / 2;
    let (re1, im1) = dft_at(envelope, 0, half, frame_rate, frequency_hz);
    let (re2, im2) = dft_at(envelope, half, n, frame_rate, frequency_hz);
    let (m1, m2) = (re1.hypot(im1), re2.hypot(im2));
    if m1 < 1e-9 || m2 < 1e-9 {
        return frequency_hz;
    }
    let delta = (im2.atan2(re2) - im1.atan2(re1)).rem_euclid(2.0 * PI);
    let delta = if delta > PI { delta - 2.0 * PI } else { delta };
    // Centres of the two Hann-weighted segments, in frames.
    let centre1 = (half as f64 - 1.0) / 2.0;
    let centre2 = half as f64 + ((n - half) as f64 - 1.0) / 2.0;
    let dt = (centre2 - centre1) / frame_rate;
    let refined = frequency_hz + delta / (2.0 * PI * dt);
    if !(refined.is_finite() && refined > 0.0 && (refined / frequency_hz - 1.0).abs() <= 0.02) {
        return frequency_hz;
    }
    // Accept the correction only when it does not weaken the line over the
    // whole envelope (guards against leakage-driven phase differences when
    // there is no real line at `frequency_hz`). A real line is flat to well
    // below 0.5 % across a sub-0.1 % correction, while a bogus 2 % correction
    // on a 24 s envelope halves the magnitude.
    let (re0, im0) = dft_at(envelope, 0, n, frame_rate, frequency_hz);
    let (re3, im3) = dft_at(envelope, 0, n, frame_rate, refined);
    if re3.hypot(im3) >= (1.0 - REFINE_MAGNITUDE_TOLERANCE) * re0.hypot(im0) {
        refined
    } else {
        frequency_hz
    }
}


/// Local noise floor of a rhythm spectrum: for blocks of bins, the lower
/// quartile of the values within `half_width` bins on either side (the
/// neighbourhood keeps its full width at the edges). The lower quartile sits
/// in the valleys of a comb of lines, so a real periodicity towers above it,
/// while for a noise-like spectrum it is about 0.64 × the median.
fn noise_floor(values: &[f64], half_width: usize) -> Vec<f64> {
    let n = values.len();
    let mut floor = vec![0f64; n];
    if n == 0 {
        return floor;
    }
    let half = half_width.max(2);
    let block = (half / 4).max(1);
    let span = (2 * half + block).min(n);
    let mut scratch: Vec<f64> = Vec::with_capacity(span);
    let mut start = 0;
    while start < n {
        let end = (start + block).min(n);
        let lo = start.saturating_sub(half).min(n - span);
        scratch.clear();
        scratch.extend(values[lo..lo + span].iter().map(|&v| if v.is_finite() { v } else { 0.0 }));
        let q = scratch.len() / 4;
        let (_, quartile, _) = scratch.select_nth_unstable_by(q, |a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
        let quartile = *quartile;
        floor[start..end].iter_mut().for_each(|f| *f = quartile);
        start = end;
    }
    floor
}

/// `value / floor`, capped at [`SNR_CAP`] (a zero floor gives the cap for a
/// positive value).
fn snr_of(value: f64, floor: f64) -> f64 {
    if !(value.is_finite() && value > 0.0) {
        0.0
    } else if floor > value / SNR_CAP {
        value / floor
    } else {
        SNR_CAP
    }
}
/// Autocorrelation support at `lag` frames: the largest value within ±1
/// frame (interpolated at the ends), clamped at 0, so the support is flat
/// across a spectral peak and does not bias its frequency when the period
/// is not an integer number of frames.
fn acf_support(acf: &[f64], lag: f64) -> f64 {
    if !lag.is_finite() || acf.is_empty() {
        return 0.0;
    }
    let lo = (lag - 1.0).max(0.0);
    let hi = lag + 1.0;
    let mut best = interpolate(acf, lo).max(interpolate(acf, hi));
    let mut l = lo.ceil() as usize;
    while (l as f64) <= hi {
        if let Some(&v) = acf.get(l) {
            best = best.max(v);
        }
        l += 1;
    }
    best.max(0.0)
}

/// Linear interpolation of `values` at fractional index `x` (0 outside).
fn interpolate(values: &[f64], x: f64) -> f64 {
    if !x.is_finite() || x < 0.0 || values.is_empty() {
        return 0.0;
    }
    let i = x.floor() as usize;
    if i + 1 >= values.len() {
        return if i < values.len() { values[i] } else { 0.0 };
    }
    let frac = x - i as f64;
    values[i] + (values[i + 1] - values[i]) * frac
}

/// Indices of strict-left / non-strict-right local maxima at or above `floor`.
fn local_maxima(values: &[f64], floor: f64) -> Vec<usize> {
    let mut out = Vec::new();
    for i in 1..values.len().saturating_sub(1) {
        if values[i] > values[i - 1] && values[i] >= values[i + 1] && values[i] >= floor && values[i] > 0.0 {
            out.push(i);
        }
    }
    out
}

/// Peak prominence: height above the higher of the minima found on either
/// side before a higher value (or the edge) is reached.
fn prominence_at(values: &[f64], i: usize) -> f64 {
    let peak = values[i];
    let mut left_min = peak;
    let mut j = i;
    while j > 0 {
        j -= 1;
        if values[j] > peak {
            break;
        }
        left_min = left_min.min(values[j]);
    }
    let mut right_min = peak;
    let mut j = i + 1;
    while j < values.len() {
        if values[j] > peak {
            break;
        }
        right_min = right_min.min(values[j]);
        j += 1;
    }
    peak - left_min.max(right_min)
}

/// Parabolic interpolation around a local maximum: `(offset in bins, height)`.
fn refine_peak(values: &[f64], i: usize) -> (f64, f64) {
    if i == 0 || i + 1 >= values.len() {
        return (0.0, values[i]);
    }
    let (a, b, c) = (values[i - 1], values[i], values[i + 1]);
    let denom = a - 2.0 * b + c;
    if denom.abs() < 1e-12 {
        return (0.0, b);
    }
    let offset = (0.5 * (a - c) / denom).clamp(-0.5, 0.5);
    (offset, b - 0.25 * (a - c) * offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_train(frame_rate: f64, seconds: f64, hz: f64, offset: f64) -> Vec<f32> {
        let n = (seconds * frame_rate) as usize;
        let mut env = vec![0.0f32; n];
        let mut k = 0.0;
        loop {
            let t = offset + k / hz;
            let i = (t * frame_rate).round() as usize;
            if i >= n {
                break;
            }
            env[i] = 1.0;
            k += 1.0;
        }
        env
    }

    #[test]
    fn phase_sign_click_train_at_0_1_plus_k_thirds() {
        let fr = 86.1328125;
        let env = impulse_train(fr, 24.0, 3.0, 0.1);
        let p = periodicity(&env, fr, &AnalysisParams::default());
        assert!(p.windows >= 3, "{} windows", p.windows);
        let peak = p.peaks.iter().find(|pk| (pk.frequency_hz - 3.0).abs() < 0.03).expect("3 Hz peak");
        assert!((peak.phase_seconds - 0.1).abs() < 0.006, "phase {}", peak.phase_seconds);
        assert!(peak.persistence > 0.99);
        assert!(peak.magnitude > 0.99);
        // The direct phase function agrees and the grid is rounded to frames.
        let direct = phase_at(&env, fr, 3.0);
        assert!((direct - 0.1).abs() < 0.006, "direct phase {direct}");
        // A train shifted by half a period lands half a period later.
        let shifted = impulse_train(fr, 24.0, 3.0, 0.1 + 1.0 / 6.0);
        let ph = phase_at(&shifted, fr, 3.0);
        assert!((ph - (0.1 + 1.0 / 6.0)).abs() < 0.006, "shifted phase {ph}");
    }

    #[test]
    fn harmonics_are_weaker_than_the_fundamental() {
        let fr = 86.1328125;
        let env = impulse_train(fr, 24.0, 2.0, 0.25);
        let p = periodicity(&env, fr, &AnalysisParams::default());
        assert!((p.peaks[0].frequency_hz - 2.0).abs() < 0.02, "{:?}", p.peaks);
        for pk in &p.peaks[1..] {
            assert!(pk.magnitude < 0.7, "{pk:?}");
        }
        assert_eq!(p.spectrum.frequencies_hz.len(), p.spectrum.magnitudes.len());
        assert!(p.spectrum.frequencies_hz[0] >= 0.5);
        assert!(*p.spectrum.frequencies_hz.last().unwrap() <= 20.0);
    }

    #[test]
    fn short_or_degenerate_envelopes_give_nothing() {
        let params = AnalysisParams::default();
        assert_eq!(periodicity(&[], 86.0, &params).windows, 0);
        assert_eq!(periodicity(&vec![1.0; 100], 86.0, &params).windows, 0);
        assert_eq!(periodicity(&vec![1.0; 1000], 0.0, &params).windows, 0);
        let silent = periodicity(&vec![0.0; 1000], 86.0, &params);
        assert_eq!(silent.windows, 1);
        assert!(silent.peaks.is_empty());
        assert!(silent.spectrum.magnitudes.iter().all(|m| m.is_finite()));
        let nan = periodicity(&vec![f32::NAN; 1000], 86.0, &params);
        assert!(nan.spectrum.magnitudes.iter().all(|m| m.is_finite()));
        assert_eq!(phase_at(&[], 86.0, 2.0), 0.0);
        assert_eq!(phase_at(&[1.0, 2.0], 86.0, f64::NAN), 0.0);
    }

    #[test]
    fn helpers() {
        assert_eq!(local_maxima(&[0.0, 1.0, 0.5, 0.5, 2.0, 0.0], 0.0), vec![1, 4]);
        let v = [0.0, 1.0, 0.2, 0.6, 0.4, 0.9, 0.0];
        assert!((prominence_at(&v, 1) - 1.0).abs() < 1e-12);
        assert!((prominence_at(&v, 3) - 0.2).abs() < 1e-12);
        assert!((prominence_at(&v, 5) - 0.7).abs() < 1e-12);
        let (off, h) = refine_peak(&[0.5, 1.0, 0.5], 1);
        assert!(off.abs() < 1e-12 && (h - 1.0).abs() < 1e-12);
        let (off, _) = refine_peak(&[0.6, 1.0, 0.4], 1);
        assert!(off < 0.0);
        assert!((interpolate(&[0.0, 1.0], 0.5) - 0.5).abs() < 1e-12);
        assert_eq!(interpolate(&[0.0, 1.0], 5.0), 0.0);
        let acf = [1.0, 0.0, 0.0, 0.8, 0.0, 0.0];
        assert!((acf_support(&acf, 2.3) - 0.8).abs() < 1e-12);
        assert!((acf_support(&acf, 3.9) - 0.8).abs() < 1e-12);
        assert!((acf_support(&acf, 4.7) - 0.24).abs() < 1e-12); // only the interpolated lower end (3.7) sees the peak
        assert_eq!(acf_support(&acf, 5.5), 0.0);
    }

    #[test]
    fn noise_floor_and_snr() {
        // A comb of narrow lines on a flat floor of 0.1: the floor is found in the valleys.
        let mut v = vec![0.1f64; 400];
        for i in (20..400).step_by(40) {
            v[i] = 5.0;
            v[i + 1] = 2.0;
        }
        let floor = noise_floor(&v, 60);
        assert_eq!(floor.len(), v.len());
        assert!(floor.iter().all(|&f| (f - 0.1).abs() < 1e-12), "{floor:?}");
        assert!((snr_of(5.0, floor[20]) - 50.0).abs() < 1e-9);
        // Degenerate cases: zero floor is capped, non-positive or non-finite values give 0.
        assert_eq!(snr_of(1.0, 0.0), SNR_CAP);
        assert_eq!(snr_of(0.0, 0.0), 0.0);
        assert_eq!(snr_of(f64::NAN, 1.0), 0.0);
        assert!(noise_floor(&[], 10).is_empty());
        assert_eq!(noise_floor(&[1.0, f64::NAN, 3.0], 0), vec![0.0; 3]); // quartile of [0, 1, 3] with NaN → 0
        // The neighbourhood keeps its width at the edges: a ramp has a rising floor.
        let ramp: Vec<f64> = (0..200).map(|i| i as f64).collect();
        let f = noise_floor(&ramp, 20);
        assert!(f[0] < f[100] && f[100] < f[199]);
    }

    #[test]
    fn a_line_exactly_at_min_hz_is_a_peak() {
        let fr = 86.1328125;
        let params = AnalysisParams::default();
        let p = periodicity(&impulse_train(fr, 32.0, 0.5, 0.3), fr, &params);
        let peak = &p.peaks[0];
        assert!((peak.frequency_hz - 0.5).abs() < 0.005, "{:?}", p.peaks);
        assert!(peak.persistence > 0.99 && peak.snr > 20.0, "{peak:?}");
        assert!((peak.phase_seconds - 0.3).abs() < 0.012, "phase {}", peak.phase_seconds);
        // The reported spectrum still covers min_hz..max_hz only and is normalised to 1.
        assert!(p.spectrum.frequencies_hz[0] >= 0.5 && *p.spectrum.frequencies_hz.last().unwrap() <= 20.0);
        let max = p.spectrum.magnitudes.iter().copied().fold(0.0f32, f32::max);
        assert!((max - 1.0).abs() < 1e-6);
        // k larger than the number of peaks and k = 0 are fine.
        assert!(periodicity(&impulse_train(fr, 32.0, 0.5, 0.3), fr, &AnalysisParams { max_components_per_band: 0, ..params.clone() }).peaks.is_empty());
        let all = periodicity(&impulse_train(fr, 32.0, 0.5, 0.3), fr, &AnalysisParams { max_components_per_band: 10_000, ..params });
        assert!(all.peaks.len() > 10 && all.peaks.len() < 100);
    }

    #[test]
    fn white_noise_envelopes_have_no_significant_line() {
        // Single 12 s window (the worst case): the best line stays far below
        // the ratio that real periodicities reach (tens to hundreds).
        let fr = 86.1328125;
        let mut worst = 0.0f64;
        for seed in 1..=20u64 {
            let mut rng = rb_core::Rng::new(seed);
            let env: Vec<f32> = (0..(12.0 * fr) as usize).map(|_| rng.next_f32()).collect();
            let p = periodicity(&env, fr, &AnalysisParams::default());
            assert_eq!(p.windows, 1);
            worst = p.peaks.iter().map(|pk| pk.snr).fold(worst, f64::max);
        }
        assert!(worst < 10.0, "noise line-to-floor ratio {worst}");
    }

    #[test]
    fn phase_ignores_the_dc_level() {
        // A weak 0.6 Hz ripple on a large constant: without removing the mean
        // the leakage of the constant would dominate the phase.
        let fr = 86.1328125;
        let n = (10.3 * fr) as usize;
        let env: Vec<f32> = (0..n).map(|i| (5.0 + 0.01 * (2.0 * PI * 0.6 * (i as f64 / fr - 0.4)).cos()) as f32).collect();
        let ph = phase_at(&env, fr, 0.6);
        assert!((ph - 0.4).abs() < 0.02, "phase {ph}");
        assert_eq!(phase_at(&[3.0; 500], fr, 0.6), 0.0);
    }

    #[test]
    fn low_rates_are_exact_so_the_phase_does_not_drift() {
        // Rates whose period is not a whole number of frames and whose count
        // of periods in the envelope is not whole either: a 0.1 % frequency
        // error would move the phase at t = 0 by (Δf/f)·T/2 ≈ 15 ms here.
        let fr = 86.1328125;
        let params = AnalysisParams::default();
        for rate in [0.6, 0.75, 0.9, 1.3, 2.37, 7.3] {
            let env = impulse_train(fr, 32.0, rate, 0.137);
            let p = periodicity(&env, fr, &params);
            let peak = p.peaks.iter().find(|pk| (pk.frequency_hz / rate - 1.0).abs() < 0.01).unwrap_or_else(|| panic!("{rate} Hz: {:?}", p.peaks));
            assert!((peak.frequency_hz / rate - 1.0).abs() < 2e-4, "{rate} Hz: found {}", peak.frequency_hz);
            let period = 1.0 / rate;
            let d = (peak.phase_seconds - 0.137).rem_euclid(period);
            let err = d.min(period - d);
            // The impulses are rounded to frames (±5.8 ms) and average out.
            assert!(err < 0.004, "{rate} Hz: phase {} (error {err:.4})", peak.phase_seconds);
            let direct = refine_frequency(&env, fr, rate * 1.004);
            assert!((direct / rate - 1.0).abs() < 2e-4, "{rate} Hz: refined {direct} from {}", rate * 1.004);
        }
    }

    #[test]
    fn frequency_refinement_recovers_the_true_frequency() {
        let fr = 86.1328125;
        let n = (24.0 * fr) as usize;
        let env: Vec<f32> = (0..n).map(|i| (0.5 + 0.5 * (2.0 * PI * 2.37 * i as f64 / fr).cos()) as f32).collect();
        let refined = refine_frequency(&env, fr, 2.36);
        assert!((refined - 2.37).abs() < 0.0005, "refined {refined}");
        // Far from any line the result is still bounded to ±2 % of the input.
        let far = refine_frequency(&env, fr, 3.0);
        assert!((far / 3.0 - 1.0).abs() <= 0.02, "far {far}");
        assert!(refine_frequency(&env, fr, f64::NAN).is_nan());
        assert_eq!(refine_frequency(&[0.0; 100], fr, 2.0), 2.0);
    }
}
