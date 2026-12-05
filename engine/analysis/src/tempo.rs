//! Tempo (BPM) estimation from the band rhythmic spectra.

use crate::params::AnalysisParams;
use crate::periodicity::periodicity;
use crate::positive;
use rb_core::{Band, BandAnalysis, BpmCandidate, BpmEstimate, RhythmSpectrum};
use std::cmp::Ordering;

/// Lowest tempo considered.
pub const BPM_MIN: f64 = 60.0;
/// Highest tempo considered.
pub const BPM_MAX: f64 = 200.0;
/// Tempo grid spacing.
pub const BPM_STEP: f64 = 0.5;
/// Beat multiples summed into the tempo score (weighted by `1/m`).
pub const TEMPO_HARMONICS: [f64; 3] = [1.0, 2.0, 4.0];
/// Bands (and whole results) below this activity are ignored. Activity is a
/// duty cycle (short hits at 0.5 Hz reach about 5 %), so the limits are low.
pub const BPM_MIN_ACTIVITY: f64 = 0.02;
/// Activity at which a band votes with its full weight.
pub const BPM_FULL_ACTIVITY: f64 = 0.05;
/// Number of tempo candidates reported.
pub const BPM_MAX_CANDIDATES: usize = 5;
/// A periodicity peak within this distance of the grid winner refines the BPM.
pub const BPM_SNAP_TOLERANCE: f64 = 1.0;

/// Weight of a band in the tempo score: 2 for the kick and bass bands (or any
/// band entirely below 300 Hz), 1 otherwise.
pub fn band_tempo_weight(band: &Band) -> f64 {
    if band.id == "kick" || band.id == "bass" || band.high_hz <= 300.0 {
        2.0
    } else {
        1.0
    }
}

/// Linear interpolation of a rhythm spectrum at `frequency_hz` (0 outside).
pub fn spectrum_value(spec: &RhythmSpectrum, frequency_hz: f64) -> f64 {
    let f = &spec.frequencies_hz;
    let m = &spec.magnitudes;
    let n = f.len().min(m.len());
    if n == 0 || !frequency_hz.is_finite() {
        return 0.0;
    }
    let x = frequency_hz as f32;
    if x < f[0] || x > f[n - 1] {
        return 0.0;
    }
    let idx = f[..n].partition_point(|&v| v < x);
    if idx == 0 {
        return m[0] as f64;
    }
    if idx >= n {
        return m[n - 1] as f64;
    }
    let (f0, f1) = (f[idx - 1], f[idx]);
    let (m0, m1) = (m[idx - 1], m[idx]);
    if f1 <= f0 {
        return m0.max(m1) as f64;
    }
    let u = (x - f0) / (f1 - f0);
    (m0 + (m1 - m0) * u) as f64
}

/// `Σ_{m ∈ {1,2,4}} spectrum(m · bpm / 60) / m`.
fn harmonic_sum(spec: &RhythmSpectrum, bpm: f64) -> f64 {
    let beat_hz = bpm / 60.0;
    TEMPO_HARMONICS.iter().map(|&m| spectrum_value(spec, m * beat_hz) / m).sum()
}

/// Pearson correlation of two envelopes over their common length (0 when degenerate).
pub fn envelope_correlation(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let clean = |v: f32| if v.is_finite() { v as f64 } else { 0.0 };
    let ma = a[..n].iter().map(|&v| clean(v)).sum::<f64>() / n as f64;
    let mb = b[..n].iter().map(|&v| clean(v)).sum::<f64>() / n as f64;
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for (&x, &y) in a[..n].iter().zip(b[..n].iter()) {
        let (x, y) = (clean(x) - ma, clean(y) - mb);
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da <= 1e-18 || db <= 1e-18 {
        0.0
    } else {
        num / (da * db).sqrt()
    }
}

/// Phase of a beat grid: fold `envelope` at `period` (about one bin per
/// frame; every sample is shared linearly between the two nearest bins, so
/// bin `b` stands for the time `b · period / bins`) and return the
/// (parabolically refined) time within `[0, period)` of the folded maximum.
/// 0 for degenerate or silent input.
pub fn fold_phase(envelope: &[f32], frame_rate: f64, period: f64) -> f64 {
    if !positive(frame_rate) || !positive(period) || envelope.is_empty() {
        return 0.0;
    }
    let bins = ((period * frame_rate).round() as usize).clamp(8, 8192);
    let mut acc = vec![0f64; bins];
    let mut count = vec![0f64; bins];
    for (i, &v) in envelope.iter().enumerate() {
        if !v.is_finite() {
            continue;
        }
        let pos = (i as f64 / frame_rate).rem_euclid(period) / period * bins as f64;
        let floor = pos.floor().max(0.0);
        let u = (pos - floor).clamp(0.0, 1.0);
        let b0 = (floor as usize) % bins;
        let b1 = (b0 + 1) % bins;
        acc[b0] += v as f64 * (1.0 - u);
        count[b0] += 1.0 - u;
        acc[b1] += v as f64 * u;
        count[b1] += u;
    }
    let means: Vec<f64> = acc.iter().zip(count.iter()).map(|(&a, &c)| if c > 1e-9 { a / c } else { 0.0 }).collect();
    let (best, max) = means.iter().enumerate().fold((0, 0.0f64), |m, (i, &v)| if v > m.1 { (i, v) } else { m });
    if max <= 0.0 {
        return 0.0;
    }
    let a = means[(best + bins - 1) % bins];
    let c = means[(best + 1) % bins];
    let d = a - 2.0 * max + c;
    let offset = if d.abs() > 1e-12 { (0.5 * (a - c) / d).clamp(-0.5, 0.5) } else { 0.0 };
    ((best as f64 + offset) * period / bins as f64).rem_euclid(period)
}

/// Tempo estimate over 60–200 BPM on a 0.5 BPM grid.
///
/// For every active band (activity ≥ 0.02) the harmonic sum
/// `H_b(bpm) = Σ_{m ∈ {1,2,4}} spectrum_b(m · bpm / 60) / m` is computed on
/// the grid, normalised to its own maximum (so one clean periodicity, such as
/// hi-hats, is not outvoted by a band with many strong lines) and added with
/// weight `w_b · min(1, activity / 0.05) · (1 − ρ_b)`, where `w_b` is 2 for
/// the kick and bass bands and 1 otherwise, and `ρ_b` is the largest
/// correlation of the band's onset envelope with a lower band's (bands that
/// merely see the same source do not vote twice). The full-band flux spectrum
/// is added with weight 1. The best local maximum wins and is snapped to the
/// matching periodicity peak (`60 · f / m` within 1 BPM, the most prominent
/// `w_b · magnitude / m`) for precision; the top five local maxima are the
/// candidates with scores normalised to 1. `confidence = (best − second) /
/// best`, clipped to 0..1 and scaled by `min(1, max activity / 0.05)`. The
/// beat phase is the folded maximum of the kick band's onset envelope at the
/// beat period ([`fold_phase`]; falling back to the full-band flux). Returns
/// `None` when every band's activity is below 0.02.
pub fn estimate_bpm(bands: &[BandAnalysis], full_flux: &[f32], frame_rate: f64, params: &AnalysisParams) -> Option<BpmEstimate> {
    let active: Vec<&BandAnalysis> = bands.iter().filter(|b| b.activity.is_finite() && b.activity >= BPM_MIN_ACTIVITY).collect();
    if active.is_empty() {
        return None;
    }
    let max_activity = active.iter().map(|b| b.activity).fold(0.0, f64::max);
    let full = periodicity(full_flux, frame_rate, params).spectrum;
    let mut order: Vec<usize> = (0..active.len()).collect();
    order.sort_by(|&a, &b| active[a].band.low_hz.partial_cmp(&active[b].band.low_hz).unwrap_or(Ordering::Equal));
    let mut voters: Vec<(f64, &RhythmSpectrum)> = Vec::new();
    for (pos, &i) in order.iter().enumerate() {
        let b = active[i];
        let rho = order[..pos]
            .iter()
            .map(|&j| envelope_correlation(&b.onset_envelope, &active[j].onset_envelope))
            .fold(0.0f64, f64::max)
            .clamp(0.0, 1.0);
        let w = band_tempo_weight(&b.band) * (b.activity / BPM_FULL_ACTIVITY).min(1.0) * (1.0 - rho);
        if w > 0.0 && !b.spectrum.magnitudes.is_empty() {
            voters.push((w, &b.spectrum));
        }
    }
    if !full.magnitudes.is_empty() {
        voters.push((1.0, &full));
    }
    if voters.is_empty() {
        return None;
    }
    let steps = ((BPM_MAX - BPM_MIN) / BPM_STEP).round() as usize;
    let grid: Vec<f64> = (0..=steps).map(|i| BPM_MIN + i as f64 * BPM_STEP).collect();
    let mut scores = vec![0f64; grid.len()];
    for (w, spec) in &voters {
        let curve: Vec<f64> = grid.iter().map(|&bpm| harmonic_sum(spec, bpm)).collect();
        let max = curve.iter().copied().fold(0.0, f64::max);
        if max > 0.0 {
            for (t, c) in scores.iter_mut().zip(curve.iter()) {
                *t += w * c / max;
            }
        }
    }
    let mut maxima: Vec<(f64, f64)> = Vec::new();
    for (i, &s) in scores.iter().enumerate() {
        if !positive(s) {
            continue;
        }
        let left_ok = i == 0 || scores[i - 1] < s;
        let right_ok = i + 1 == grid.len() || scores[i + 1] <= s;
        if !(left_ok && right_ok) {
            continue;
        }
        let bpm = if i > 0 && i + 1 < grid.len() {
            let (a, c) = (scores[i - 1], scores[i + 1]);
            let d = a - 2.0 * s + c;
            if d.abs() > 1e-12 {
                grid[i] + (0.5 * (a - c) / d).clamp(-0.5, 0.5) * BPM_STEP
            } else {
                grid[i]
            }
        } else {
            grid[i]
        };
        maxima.push((bpm, s));
    }
    maxima.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal).then(a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal)));
    let &(grid_bpm, best) = maxima.first()?;
    let second = maxima.get(1).map_or(0.0, |m| m.1);
    let scale = (max_activity / BPM_FULL_ACTIVITY).min(1.0);
    let confidence = (((best - second) / best).clamp(0.0, 1.0) * scale).clamp(0.0, 1.0);
    let mut candidates: Vec<BpmCandidate> = maxima.iter().take(BPM_MAX_CANDIDATES).map(|&(bpm, s)| BpmCandidate { bpm, score: s / best }).collect();

    // Snap to the most prominent periodicity peak that explains the winner.
    let mut bpm = grid_bpm;
    let mut support = 0.0;
    for b in &active {
        let w = band_tempo_weight(&b.band);
        for p in &b.peaks {
            if !positive(p.frequency_hz) {
                continue;
            }
            for &m in &TEMPO_HARMONICS {
                let candidate = 60.0 * p.frequency_hz / m;
                let s = w * p.magnitude / m;
                if (candidate - grid_bpm).abs() <= BPM_SNAP_TOLERANCE && s > support {
                    support = s;
                    bpm = candidate;
                }
            }
        }
    }

    // The first candidate is the reported tempo.
    if let Some(first) = candidates.first_mut() {
        first.bpm = bpm;
    }

    let beat_period = 60.0 / bpm;
    let kick = active
        .iter()
        .find(|b| b.band.id == "kick")
        .or_else(|| active.iter().min_by(|a, b| a.band.low_hz.partial_cmp(&b.band.low_hz).unwrap_or(Ordering::Equal)));
    let beat_phase_seconds = match kick {
        Some(k) if !k.onset_envelope.is_empty() => fold_phase(&k.onset_envelope, k.frame_rate, beat_period),
        _ if !full_flux.is_empty() => fold_phase(full_flux, frame_rate, beat_period),
        _ => 0.0,
    };
    Some(BpmEstimate { bpm, confidence, beat_phase_seconds, candidates })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_interpolation() {
        let s = RhythmSpectrum { frequencies_hz: vec![1.0, 2.0, 3.0], magnitudes: vec![0.0, 1.0, 0.5] };
        assert_eq!(spectrum_value(&s, 0.5), 0.0);
        assert!((spectrum_value(&s, 1.5) - 0.5).abs() < 1e-6);
        assert!((spectrum_value(&s, 2.0) - 1.0).abs() < 1e-6);
        assert!((spectrum_value(&s, 2.5) - 0.75).abs() < 1e-6);
        assert_eq!(spectrum_value(&s, 3.5), 0.0);
        assert_eq!(spectrum_value(&RhythmSpectrum::default(), 2.0), 0.0);
        assert_eq!(spectrum_value(&s, f64::NAN), 0.0);
    }

    #[test]
    fn silent_bands_give_no_tempo() {
        let params = AnalysisParams::default();
        let bands = vec![BandAnalysis { band: Band::new("kick", "Kick", 20.0, 100.0), activity: 0.01, ..Default::default() }];
        assert!(estimate_bpm(&bands, &[], 86.0, &params).is_none());
        assert!(estimate_bpm(&[], &[], 86.0, &params).is_none());
    }

    #[test]
    fn folding_finds_the_beat_phase() {
        let fr = 100.0;
        let mut env = vec![0.0f32; 1000];
        for k in 0..20 {
            let i = (0.12 * fr) as usize + k * 50; // 0.12 + k·0.5 s
            env[i] = 1.0;
            env[i + 1] = 0.5;
        }
        let ph = fold_phase(&env, fr, 0.5);
        assert!((ph - 0.12).abs() < 0.01, "phase {ph}");
        // Single-frame pulses on an integer grid are located exactly (no half-bin bias) ...
        let mut exact = vec![0.0f32; 1000];
        for k in 0..20 {
            exact[12 + k * 50] = 1.0;
        }
        let ph = fold_phase(&exact, fr, 0.5);
        assert!((ph - 0.12).abs() < 1e-6, "exact phase {ph}");
        // ... and so are pulses whose period is not a whole number of frames.
        let fr2 = 86.1328125;
        let mut odd = vec![0.0f32; (30.0 * fr2) as usize];
        let period = 60.0 / 170.0;
        for k in 0..80 {
            let i = ((0.2 + k as f64 * period) * fr2).round() as usize;
            odd[i] = 1.0;
        }
        let ph = fold_phase(&odd, fr2, period);
        assert!((ph - 0.2).abs() < 0.004, "odd phase {ph}");
        // A pulse at the wrap-around point stays within [0, period).
        let mut wrap = vec![0.0f32; 1000];
        for k in 0..20 {
            wrap[k * 50] = 1.0;
        }
        let ph = fold_phase(&wrap, fr, 0.5);
        assert!((0.0..0.5).contains(&ph) && (ph < 1e-6 || ph > 0.5 - 1e-6), "wrap phase {ph}");
        assert_eq!(fold_phase(&[0.0; 100], fr, 0.5), 0.0);
        assert_eq!(fold_phase(&env, 0.0, 0.5), 0.0);
        assert!((envelope_correlation(&env, &env) - 1.0).abs() < 1e-9);
        assert_eq!(envelope_correlation(&env, &[]), 0.0);
    }

    #[test]
    fn synthetic_spectrum_peaks_pick_the_right_tempo() {
        // A kick spectrum with a 2 Hz fundamental and weaker harmonics → 120 BPM.
        let freqs: Vec<f32> = (0..2000).map(|i| 0.5 + i as f32 * 0.01).collect();
        let mags: Vec<f32> = freqs
            .iter()
            .map(|&f| {
                let peak = |c: f32, h: f32| h * (-(f - c).powi(2) / 0.002).exp();
                peak(2.0, 1.0) + peak(4.0, 0.5) + peak(6.0, 0.5) + peak(8.0, 0.5)
            })
            .collect();
        let bands = vec![BandAnalysis {
            band: Band::new("kick", "Kick", 20.0, 100.0),
            frame_rate: 86.0,
            onset_envelope: vec![0.0; 1000],
            spectrum: RhythmSpectrum { frequencies_hz: freqs, magnitudes: mags },
            peaks: vec![rb_core::SpectrumPeak { frequency_hz: 2.003, magnitude: 1.0, component_id: None }],
            activity: 1.0,
            ..Default::default()
        }];
        let est = estimate_bpm(&bands, &[], 86.0, &AnalysisParams::default()).unwrap();
        assert!((est.bpm - 120.18).abs() < 0.01, "bpm {}", est.bpm);
        assert!(!est.candidates.is_empty() && est.candidates[0].score == 1.0);
        assert!(est.confidence > 0.0 && est.confidence <= 1.0);
    }
}
