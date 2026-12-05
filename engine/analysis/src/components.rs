//! Component assembly: periodicity peaks → `RhythmicComponent`s plus the
//! per-band `BandAnalysis` summaries for display.

use crate::bands::{BandEnvelopes, BandLevel};
use crate::params::AnalysisParams;
use crate::periodicity::PeriodicityDetail;
use rb_core::{Band, BandAnalysis, BpmEstimate, BpmRelation, Region, RhythmSpectrum, RhythmicComponent, SourceRef, SpectrumPeak};
use std::cmp::Ordering;
use std::collections::HashSet;

/// Bands below this activity (fraction of audible frames) produce no
/// components. Activity is a duty cycle, so the limits are low: short hits
/// at 0.5 Hz are audible in only about 5 % of the frames.
pub const MIN_BAND_ACTIVITY: f64 = 0.02;
/// Activity at which the confidence is no longer penalised.
pub const FULL_ACTIVITY: f64 = 0.05;
/// Onsets within this fraction of the period from the grid belong to a component.
pub const ONSET_GRID_TOLERANCE: f64 = 0.15;
/// Relative tolerance for `f ≈ m·f0` (m = 2, 3, 4) when flagging harmonics.
pub const HARMONIC_TOLERANCE: f64 = 0.025;
/// Highest multiple checked when flagging harmonics.
pub const MAX_HARMONIC: u32 = 8;
/// Relative tolerance for the multiples 5..=[`MAX_HARMONIC`] (tighter because
/// consecutive integers are relatively closer together).
pub const HIGH_HARMONIC_TOLERANCE: f64 = 0.01;
/// Line-to-noise-floor ratio (`PeriodicityPeak::snr`) at or below which a peak
/// gets no confidence: single-window noise spectra reach about 9.
pub const SNR_NO_CONFIDENCE: f64 = 7.0;
/// Line-to-noise-floor ratio from which the confidence is not reduced.
pub const SNR_FULL_CONFIDENCE: f64 = 15.0;
/// Prominence (fraction of the band's strongest line) from which the
/// confidence is not reduced.
pub const FULL_PROMINENCE: f64 = 0.4;
/// Floor of the band energy weight applied to the strength.
pub const MIN_STRENGTH_WEIGHT: f64 = 0.2;
/// Display envelopes are max-pooled to at most this many points.
pub const MAX_ENVELOPE_POINTS: usize = 2000;
/// Display spectra are max-pooled to at most this many points.
pub const MAX_SPECTRUM_POINTS: usize = 1024;
/// Steps of the accent pattern (one bar).
pub const ACCENT_STEPS: usize = 16;
/// Beats per bar used for the accent pattern.
pub const ACCENT_BAR_BEATS: f64 = 4.0;

/// Descriptive label for a band ("low-frequency pulse", "percussion", ...).
pub fn describe_band(band: &Band) -> &'static str {
    match band.id.as_str() {
        "kick" => "low-frequency pulse",
        "bass" => "low percussion",
        "mid" => "mid-frequency repeating component",
        "synth" => "percussion",
        "transient" => "high-frequency transients",
        "hats" => "high-frequency rhythm",
        _ => {
            if band.low_hz < 150.0 {
                "low-frequency pulse"
            } else if band.low_hz < 400.0 {
                "low percussion"
            } else if band.low_hz < 1_500.0 {
                "mid-frequency repeating component"
            } else if band.low_hz < 5_000.0 {
                "percussion"
            } else {
                "high-frequency rhythm"
            }
        }
    }
}

/// Max-pool `values` to at most `max_points` points; returns the pooled
/// values and the decimation factor (1 = unchanged). Non-finite values count as 0.
pub fn max_pool(values: &[f32], max_points: usize) -> (Vec<f32>, usize) {
    let max_points = max_points.max(1);
    if values.len() <= max_points {
        return (values.iter().map(|&v| if v.is_finite() { v } else { 0.0 }).collect(), 1);
    }
    let factor = values.len().div_ceil(max_points);
    let pooled = values
        .chunks(factor)
        .map(|c| c.iter().map(|&v| if v.is_finite() { v } else { 0.0 }).fold(f32::NEG_INFINITY, f32::max))
        .collect();
    (pooled, factor)
}

/// Max-pool a rhythm spectrum to at most `max_points` points, keeping the
/// frequency of the largest magnitude in each group so peaks stay exact.
pub fn decimate_spectrum(spec: &RhythmSpectrum, max_points: usize) -> RhythmSpectrum {
    let n = spec.frequencies_hz.len().min(spec.magnitudes.len());
    let max_points = max_points.max(1);
    if n <= max_points {
        return RhythmSpectrum { frequencies_hz: spec.frequencies_hz[..n].to_vec(), magnitudes: spec.magnitudes[..n].to_vec() };
    }
    let factor = n.div_ceil(max_points);
    let mut frequencies_hz = Vec::with_capacity(max_points);
    let mut magnitudes = Vec::with_capacity(max_points);
    for start in (0..n).step_by(factor) {
        let end = (start + factor).min(n);
        let mut best = start;
        for i in start..end {
            if spec.magnitudes[i] > spec.magnitudes[best] {
                best = i;
            }
        }
        frequencies_hz.push(spec.frequencies_hz[best]);
        magnitudes.push(spec.magnitudes[best]);
    }
    RhythmSpectrum { frequencies_hz, magnitudes }
}

/// Fold an envelope over one bar of `ACCENT_BAR_BEATS` beats at `bpm`,
/// starting at `beat_phase_seconds`, into `steps` mean weights normalised to
/// a maximum of 1. Step `i` is centred on `beat_phase + i · bar / steps`. `None` when the inputs are degenerate or the envelope is silent.
pub fn fold_accent_pattern(envelope: &[f32], frame_rate: f64, bpm: f64, beat_phase_seconds: f64, steps: usize) -> Option<Vec<f32>> {
    if steps == 0 || !(frame_rate.is_finite() && frame_rate > 0.0) || !(bpm.is_finite() && bpm > 0.0) || !beat_phase_seconds.is_finite() {
        return None;
    }
    let bar = ACCENT_BAR_BEATS * 60.0 / bpm;
    let step = bar / steps as f64;
    let mut acc = vec![0f64; steps];
    let mut count = vec![0usize; steps];
    for (i, &v) in envelope.iter().enumerate() {
        if !v.is_finite() {
            continue;
        }
        let t = i as f64 / frame_rate;
        // Each step is centred on its grid position (half a step of slack on either side).
        let pos = (t - beat_phase_seconds + 0.5 * step).rem_euclid(bar) / step;
        let s = (pos.floor().max(0.0) as usize).min(steps - 1);
        acc[s] += v as f64;
        count[s] += 1;
    }
    let means: Vec<f64> = acc.iter().zip(count.iter()).map(|(&a, &c)| if c > 0 { a / c as f64 } else { 0.0 }).collect();
    let max = means.iter().copied().fold(0.0, f64::max);
    if max <= 0.0 {
        return None;
    }
    Some(means.iter().map(|&m| (m / max) as f32).collect())
}

/// Confidence factor of a line-to-noise-floor ratio: 0 at or below
/// [`SNR_NO_CONFIDENCE`], rising linearly to 1 at [`SNR_FULL_CONFIDENCE`].
/// Non-finite input gives 0.
pub fn snr_confidence(snr: f64) -> f64 {
    if !snr.is_finite() {
        return 0.0;
    }
    ((snr - SNR_NO_CONFIDENCE) / (SNR_FULL_CONFIDENCE - SNR_NO_CONFIDENCE)).clamp(0.0, 1.0)
}

/// True when `f` is the `m`-th harmonic (m = 2..=[`MAX_HARMONIC`]) of `f0`.
pub fn is_harmonic(f: f64, f0: f64) -> bool {
    if !(crate::positive(f) && crate::positive(f0)) {
        return false;
    }
    (2..=MAX_HARMONIC).any(|m| {
        let tolerance = if m <= 4 { HARMONIC_TOLERANCE } else { HIGH_HARMONIC_TOLERANCE };
        (f / (m as f64 * f0) - 1.0).abs() <= tolerance
    })
}

/// Everything computed for one band before assembly.
#[derive(Clone, Debug)]
pub(crate) struct BandWork {
    pub band: Band,
    pub envelopes: BandEnvelopes,
    pub level: BandLevel,
    pub onsets: Vec<f64>,
    pub detail: PeriodicityDetail,
}

/// Output of [`assemble`].
#[derive(Clone, Debug, Default)]
pub(crate) struct Assembled {
    pub components: Vec<RhythmicComponent>,
    pub bands: Vec<BandAnalysis>,
    pub insufficient_rhythm: bool,
    pub messages: Vec<String>,
}

fn strength_order(a: &RhythmicComponent, b: &RhythmicComponent) -> Ordering {
    let sa = a.strength * a.confidence;
    let sb = b.strength * b.confidence;
    sb.partial_cmp(&sa).unwrap_or(Ordering::Equal).then_with(|| a.id.cmp(&b.id))
}

/// Build the components and band summaries. `region_len` is the analysed
/// region length in seconds (time ranges are clamped to it).
pub(crate) fn assemble(source: &SourceRef, region_len: f64, params: &AnalysisParams, work: &[BandWork], bpm: Option<&BpmEstimate>) -> Assembled {
    let max_flux = work.iter().map(|w| w.level.mean_raw_flux).fold(0.0, f64::max);
    let track = source.track.short().to_lowercase();
    let mut all: Vec<RhythmicComponent> = Vec::new();
    let mut peak_ids: Vec<Vec<Option<String>>> = Vec::with_capacity(work.len());
    for w in work {
        let peaks = &w.detail.periodicity.peaks;
        let mut ids: Vec<Option<String>> = vec![None; peaks.len()];
        let activity = w.envelopes.activity;
        if activity < MIN_BAND_ACTIVITY {
            peak_ids.push(ids);
            continue;
        }
        let weight = if max_flux > 0.0 { (w.level.mean_raw_flux / max_flux).max(MIN_STRENGTH_WEIGHT) } else { MIN_STRENGTH_WEIGHT };
        let activity_factor = if activity >= FULL_ACTIVITY { 1.0 } else { activity / FULL_ACTIVITY };
        let band_factor = activity_factor * crate::bands::onset_depth_factor(w.envelopes.onset_depth);
        let band_start = all.len();
        let band_id = &w.band.id;
        let descr = describe_band(&w.band);
        let accent = bpm.and_then(|b| fold_accent_pattern(&w.envelopes.flux, w.envelopes.frame_rate, b.bpm, b.beat_phase_seconds, ACCENT_STEPS));
        for (index, peak) in peaks.iter().enumerate() {
            let f = peak.frequency_hz;
            if !(f.is_finite() && f > 0.0) {
                continue;
            }
            let id = format!("{track}_{band_id}_{index}");
            let period = 1.0 / f;
            let phase = if peak.phase_seconds.is_finite() { peak.phase_seconds.rem_euclid(period) } else { 0.0 };
            let onsets: Vec<f64> = w
                .onsets
                .iter()
                .copied()
                .filter(|&o| {
                    let d = (o - phase).rem_euclid(period);
                    d.min(period - d) <= ONSET_GRID_TOLERANCE * period
                })
                .collect();
            let (first, last) = w.detail.peak_windows.get(index).copied().unwrap_or((0, 0));
            let t0 = w.detail.window_starts.get(first).copied().unwrap_or(0.0);
            let t1 = w.detail.window_starts.get(last).copied().unwrap_or(0.0) + w.detail.window_seconds;
            let time_range = Region::new(t0, t1).clamp_to(region_len.max(0.0));
            // A line at a multiple of a lower line that is at least as strong
            // is a harmonic of it. Ties go to the lower line: two saturated
            // lines (magnitude and persistence both 1) at f and 2f are one
            // pulse, not two. References only ever point at lower
            // frequencies, so chains are finite.
            let own = peak.magnitude * peak.persistence;
            let harmonic_of = peaks
                .iter()
                .enumerate()
                .find(|(j, q)| *j != index && q.magnitude * q.persistence >= own && is_harmonic(f, q.frequency_hz))
                .map(|(j, _)| format!("{track}_{band_id}_{j}"));
            let confidence = (peak.persistence * (peak.prominence / FULL_PROMINENCE).min(1.0) * snr_confidence(peak.snr) * band_factor).clamp(0.0, 1.0);
            let confidence = if confidence.is_finite() { confidence } else { 0.0 };
            let strength = (peak.magnitude * weight).clamp(0.0, 1.0);
            all.push(RhythmicComponent {
                id: id.clone(),
                source: source.clone(),
                band: band_id.clone(),
                label: format!("{f:.2} Hz — {descr}"),
                frequency_hz: f,
                period_ms: 1000.0 * period,
                phase_seconds: phase,
                onsets,
                strength,
                confidence,
                time_range,
                bpm_relation: bpm.map(|b| BpmRelation::describe(f, b.bpm)),
                accent_pattern: accent.clone(),
                harmonic_of,
                manual: false,
            });
            ids[index] = Some(id);
        }
        // Point harmonics of harmonics at the fundamental (references only
        // go to stronger peaks, so the chains are finite).
        for i in band_start..all.len() {
            let mut target = all[i].harmonic_of.clone();
            for _ in 0..peaks.len() {
                let next = target.as_ref().and_then(|t| all[band_start..].iter().find(|c| &c.id == t)).and_then(|c| c.harmonic_of.clone());
                match next {
                    Some(n) => target = Some(n),
                    None => break,
                }
            }
            all[i].harmonic_of = target;
        }
        peak_ids.push(ids);
    }
    all.sort_by(strength_order);
    let drop_below = params.min_confidence / 3.0;
    let mut components: Vec<RhythmicComponent> = all.into_iter().filter(|c| c.confidence >= drop_below).collect();
    let kept: HashSet<String> = components.iter().map(|c| c.id.clone()).collect();
    for c in &mut components {
        if c.harmonic_of.as_ref().is_some_and(|h| !kept.contains(h)) {
            c.harmonic_of = None;
        }
    }
    let insufficient_rhythm = !components.iter().any(|c| c.confidence >= params.min_confidence);
    let mut messages = Vec::new();
    for w in work {
        if w.envelopes.activity >= MIN_BAND_ACTIVITY
            && !components.iter().any(|c| c.band == w.band.id && c.confidence >= params.min_confidence)
        {
            messages.push(format!("No confident periodicity found in {}", w.band.label));
        }
    }
    if insufficient_rhythm {
        messages.push("Insufficient rhythmic information — define a rhythm manually".to_string());
    }
    let bands = work
        .iter()
        .zip(peak_ids.iter())
        .map(|(w, ids)| {
            let (onset_envelope, factor) = max_pool(&w.envelopes.flux, MAX_ENVELOPE_POINTS);
            let (energy_db, _) = max_pool(&w.envelopes.energy_db, MAX_ENVELOPE_POINTS);
            let peaks = w
                .detail
                .periodicity
                .peaks
                .iter()
                .zip(ids.iter())
                .map(|(p, id)| SpectrumPeak {
                    frequency_hz: p.frequency_hz,
                    magnitude: p.magnitude,
                    component_id: id.clone().filter(|i| kept.contains(i)),
                })
                .collect();
            BandAnalysis {
                band: w.band.clone(),
                frame_rate: w.envelopes.frame_rate / factor as f64,
                onset_envelope,
                energy_db,
                onsets: w.onsets.clone(),
                spectrum: decimate_spectrum(&w.detail.periodicity.spectrum, MAX_SPECTRUM_POINTS),
                peaks,
                activity: w.envelopes.activity,
            }
        })
        .collect();
    Assembled { components, bands, insufficient_rhythm, messages }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pooling() {
        let v: Vec<f32> = (0..10).map(|i| i as f32).collect();
        let (p, f) = max_pool(&v, 4);
        assert_eq!(f, 3);
        assert_eq!(p, vec![2.0, 5.0, 8.0, 9.0]);
        let (p, f) = max_pool(&v, 20);
        assert_eq!((p.len(), f), (10, 1));
        let (p, _) = max_pool(&[f32::NAN, 1.0], 1);
        assert_eq!(p, vec![1.0]);
        let s = RhythmSpectrum { frequencies_hz: v.clone(), magnitudes: vec![0.0, 1.0, 0.0, 0.0, 0.0, 5.0, 0.0, 2.0, 0.0, 0.0] };
        let d = decimate_spectrum(&s, 4);
        assert_eq!(d.frequencies_hz, vec![1.0, 5.0, 7.0, 9.0]);
        assert_eq!(d.magnitudes, vec![1.0, 5.0, 2.0, 0.0]);
    }

    #[test]
    fn accent_pattern_folds_the_bar() {
        // 120 BPM: bar = 2 s, step = 125 ms. Envelope pulses at 0.3, 0.8 (beats 1 and 2 from phase 0.3).
        let fr = 100.0;
        let mut env = vec![0.0f32; 400];
        for t in [0.3, 0.8, 2.3, 2.8] {
            env[(t * fr) as usize] = 1.0;
        }
        let p = fold_accent_pattern(&env, fr, 120.0, 0.3, 16).unwrap();
        assert_eq!(p.len(), 16);
        assert_eq!(p[0], 1.0);
        assert_eq!(p[4], 1.0);
        assert!(p[1] == 0.0 && p[8] == 0.0);
        assert!(fold_accent_pattern(&env, fr, 0.0, 0.0, 16).is_none());
        assert!(fold_accent_pattern(&[0.0; 10], fr, 120.0, 0.0, 16).is_none());
    }

    #[test]
    fn confidence_and_harmonic_helpers() {
        assert_eq!(snr_confidence(SNR_NO_CONFIDENCE), 0.0);
        assert_eq!(snr_confidence(1.0), 0.0);
        assert_eq!(snr_confidence(SNR_FULL_CONFIDENCE), 1.0);
        assert_eq!(snr_confidence(1e9), 1.0);
        assert_eq!(snr_confidence(f64::NAN), 0.0);
        assert!((snr_confidence(11.0) - 0.5).abs() < 1e-12);
        // The largest ratio seen for noise (about 9) stays below the default min_confidence.
        assert!(snr_confidence(9.0) < AnalysisParams::default().min_confidence);
        for m in 2..=8 {
            assert!(is_harmonic(2.0 * m as f64, 2.0), "multiple {m}");
        }
        assert!(is_harmonic(4.08, 2.0) && !is_harmonic(4.12, 2.0)); // 2.5 % for 2..4
        assert!(is_harmonic(14.1, 2.0) && !is_harmonic(14.3, 2.0)); // 1 % for 5..8
        assert!(!is_harmonic(2.0, 2.0) && !is_harmonic(3.0, 2.0) && !is_harmonic(18.0, 2.0) && !is_harmonic(1.0, 2.0));
        assert!(!is_harmonic(f64::NAN, 2.0) && !is_harmonic(4.0, 0.0) && !is_harmonic(-4.0, -2.0));
    }

    #[test]
    fn equally_strong_harmonic_is_flagged_and_chains_collapse() {
        use crate::bands::BandEnvelopes;
        use crate::periodicity::{Periodicity, PeriodicityPeak};
        let peak = |f: f64| PeriodicityPeak { frequency_hz: f, magnitude: 1.0, prominence: 1.0, persistence: 1.0, phase_seconds: 0.0, snr: 100.0 };
        // 4 Hz is listed first and is exactly as strong as 2 Hz; 8 Hz is a
        // harmonic of 4 Hz (and of 2 Hz) and must point at the fundamental.
        let peaks = vec![peak(4.0), peak(2.0), peak(8.0)];
        let detail = PeriodicityDetail {
            periodicity: Periodicity { spectrum: Default::default(), peaks, windows: 3 },
            window_starts: vec![0.0, 6.0, 12.0],
            window_seconds: 12.0,
            peak_windows: vec![(0, 2), (0, 2), (1, 2)],
        };
        let work = vec![BandWork {
            band: Band::new("hats", "Hats", 8_000.0, 11_025.0),
            envelopes: BandEnvelopes { frame_rate: 86.0, energy_db: vec![0.0; 100], flux: vec![0.5; 100], activity: 1.0, onset_depth: 1.0 },
            level: BandLevel { mean_raw_flux: 1.0 },
            onsets: vec![0.0, 0.5, 1.0],
            detail,
        }];
        let out = assemble(&SourceRef::track(rb_core::TrackId::B), 24.0, &AnalysisParams::default(), &work, None);
        let by_id = |id: &str| out.components.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id}: {:?}", out.components));
        assert_eq!(by_id("b_hats_1").harmonic_of, None);
        assert_eq!(by_id("b_hats_0").harmonic_of.as_deref(), Some("b_hats_1"));
        assert_eq!(by_id("b_hats_2").harmonic_of.as_deref(), Some("b_hats_1"));
        assert!(!out.insufficient_rhythm);
        assert!((by_id("b_hats_2").time_range.start - 6.0).abs() < 1e-9 && (by_id("b_hats_2").time_range.end - 24.0).abs() < 1e-9);
        // The 2 Hz grid keeps every onset; the 4 Hz one too; strength ordering is by id on ties.
        assert_eq!(by_id("b_hats_1").onsets.len(), 3);
        assert!(out.components.windows(2).all(|w| w[0].strength * w[0].confidence >= w[1].strength * w[1].confidence));
    }

    #[test]
    fn band_descriptions() {
        assert_eq!(describe_band(&Band::new("kick", "", 20.0, 100.0)), "low-frequency pulse");
        assert_eq!(describe_band(&Band::new("synth", "", 1000.0, 4000.0)), "percussion");
        assert_eq!(describe_band(&Band::new("custom", "", 600.0, 900.0)), "mid-frequency repeating component");
        assert_eq!(describe_band(&Band::new("air", "", 9000.0, 11000.0)), "high-frequency rhythm");
    }
}
