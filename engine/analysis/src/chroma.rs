//! Chroma (pitch-class) summary and Krumhansl–Schmuckler key estimation.

use crate::stft::Spectrogram;
use rb_core::{scale_intervals, ChromaSummary};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// Krumhansl–Kessler major key profile (tonic first).
pub const KS_MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
/// Krumhansl–Kessler minor key profile (tonic first).
pub const KS_MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
/// Pitch-class names, C first.
pub const PITCH_CLASS_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
/// Lowest bin frequency that contributes to the chroma.
pub const CHROMA_MIN_HZ: f64 = 55.0;
/// Highest bin frequency that contributes to the chroma.
pub const CHROMA_MAX_HZ: f64 = 4_000.0;
/// Harmonic numbers whose pitch class differs from the fundamental's
/// (octaves are harmless) and that are removed from the chroma.
pub const CHROMA_OVERTONES: [f64; 4] = [3.0, 5.0, 6.0, 7.0];
/// Relative frequency tolerance when matching an overtone.
pub const CHROMA_OVERTONE_TOLERANCE: f64 = 0.02;

/// An estimated key.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct KeyEstimate {
    /// Tonic pitch class, 0 = C.
    pub tonic: usize,
    /// Major (true) or minor (false).
    pub major: bool,
    /// `(best − second) / |best|` correlation margin, 0..1.
    pub confidence: f64,
}

impl KeyEstimate {
    /// e.g. "A minor".
    pub fn name(&self) -> String {
        format!("{} {}", PITCH_CLASS_NAMES[self.tonic % 12], self.scale_name())
    }

    /// "major" or "minor" (names from `rb_core::SCALES`).
    pub fn scale_name(&self) -> &'static str {
        if self.major {
            "major"
        } else {
            "minor"
        }
    }

    /// Tonic triad followed by the remaining scale degrees, all in the octave
    /// 60..=71, tonic first, without duplicates.
    pub fn suggested_notes(&self) -> Vec<u8> {
        let tonic = (self.tonic % 12) as u8;
        let third = if self.major { 4 } else { 3 };
        let mut intervals: Vec<u8> = vec![0, third, 7];
        if let Some(scale) = scale_intervals(self.scale_name()) {
            intervals.extend_from_slice(scale);
        }
        let mut notes: Vec<u8> = Vec::new();
        for i in intervals {
            let note = 60 + (tonic + i) % 12;
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
        notes
    }
}

/// Nearest pitch class (0 = C) of a frequency; `None` for non-positive input.
pub fn pitch_class_of_hz(hz: f64) -> Option<usize> {
    if !(hz.is_finite() && hz > 0.0) {
        return None;
    }
    let midi = 69.0 + 12.0 * (hz / 440.0).log2();
    Some((midi.round() as i64).rem_euclid(12) as usize)
}

/// Pearson correlation of two equal-length vectors (0 when degenerate).
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let ma = a[..n].iter().sum::<f64>() / n as f64;
    let mb = b[..n].iter().sum::<f64>() / n as f64;
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for (x, y) in a[..n].iter().zip(b[..n].iter()) {
        num += (x - ma) * (y - mb);
        da += (x - ma) * (x - ma);
        db += (y - mb) * (y - mb);
    }
    if da <= 1e-18 || db <= 1e-18 {
        0.0
    } else {
        num / (da * db).sqrt()
    }
}

/// Key by Krumhansl–Schmuckler correlation of a 12-element chroma vector
/// (C first) with the 24 major/minor profiles. `None` for a flat or empty
/// chroma, or when no profile correlates positively.
pub fn estimate_key(chroma: &[f32]) -> Option<KeyEstimate> {
    if chroma.len() != 12 {
        return None;
    }
    let c: Vec<f64> = chroma.iter().map(|&v| if v.is_finite() { v as f64 } else { 0.0 }).collect();
    if c.iter().sum::<f64>() <= 0.0 {
        return None;
    }
    let mut scored: Vec<(f64, usize, bool)> = Vec::with_capacity(24);
    for tonic in 0..12 {
        for major in [true, false] {
            let profile = if major { &KS_MAJOR } else { &KS_MINOR };
            let rotated: Vec<f64> = (0..12).map(|i| profile[(i + 12 - tonic) % 12]).collect();
            scored.push((correlation(&rotated, &c), tonic, major));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
    let (best, tonic, major) = scored[0];
    if !crate::positive(best) {
        return None;
    }
    let second = scored[1].0;
    let confidence = ((best - second) / best.abs()).clamp(0.0, 1.0);
    Some(KeyEstimate { tonic, major, confidence })
}

/// Adds one frame's spectral peaks between bins `first..=last` to the
/// pitch-class sums `acc` (see [`chroma`] for the method). `peaks` is scratch
/// space.
fn add_frame_chroma(frame: &[f32], bin_hz: f64, first: usize, last: usize, max_hz: f64, peaks: &mut Vec<(f64, f64)>, acc: &mut [f64; 12]) {
    peaks.clear();
    for k in first..=last {
        let (a, b, c) = (frame[k - 1], frame[k], frame[k + 1]);
        if !(a.is_finite() && b.is_finite() && c.is_finite()) || b <= 0.0 || b <= a || b < c {
            continue;
        }
        // Log-parabolic interpolation of the peak position.
        let floor = b as f64 * 1e-6;
        let (la, lb, lc) = ((a as f64).max(floor).ln(), (b as f64).ln(), (c as f64).max(floor).ln());
        let curvature = la - 2.0 * lb + lc;
        let offset = if curvature < -1e-12 { (0.5 * (la - lc) / curvature).clamp(-0.5, 0.5) } else { 0.0 };
        let f = (k as f64 + offset) * bin_hz;
        if f >= CHROMA_MIN_HZ && f <= max_hz {
            peaks.push((f, b as f64));
        }
    }
    // Peaks are in ascending frequency. A peak that sits on the 3rd,
    // 5th, 6th or 7th harmonic of a peak that is at least as strong is
    // an overtone, not a note: it would add the fifth, the major third
    // or the minor seventh of every harmonically rich note.
    for (i, &(f, m)) in peaks.iter().enumerate() {
        let overtone = CHROMA_OVERTONES.iter().any(|&h| {
            let lo = f / (h * (1.0 + CHROMA_OVERTONE_TOLERANCE));
            let hi = f / (h * (1.0 - CHROMA_OVERTONE_TOLERANCE));
            let from = peaks[..i].partition_point(|&(f0, _)| f0 < lo);
            peaks[from..i].iter().take_while(|&&(f0, _)| f0 <= hi).any(|&(_, m0)| m0 >= m)
        });
        if overtone {
            continue;
        }
        if let Some(pc) = pitch_class_of_hz(f) {
            acc[pc] += m;
        }
    }
}

/// Chroma summary of a spectrogram: 12 pitch classes from the spectral peaks
/// between 55 Hz and 4 kHz. In every frame each local maximum is located by
/// parabolic interpolation of the log magnitudes (far finer than the bin
/// spacing, which is wider than a semitone below about 180 Hz) and its
/// magnitude goes to the nearest pitch class. The sums over all frames are
/// normalised to 1 and come with the estimated key, its confidence, the scale
/// name and suggested notes. Silence gives an all-zero chroma and no key.
pub fn chroma(spec: &Spectrogram, sample_rate: u32) -> ChromaSummary {
    let bins = spec.num_bins();
    let nyquist = if sample_rate > 0 { sample_rate as f64 / 2.0 } else { bins as f64 * spec.bin_hz };
    let max_hz = CHROMA_MAX_HZ.min(nyquist);
    let mut acc = [0f64; 12];
    if bins >= 3 && crate::positive(spec.bin_hz) {
        let first = ((CHROMA_MIN_HZ / spec.bin_hz).floor() as usize).max(1);
        let last = ((max_hz / spec.bin_hz).ceil() as usize).min(bins - 2);
        let mut peaks: Vec<(f64, f64)> = Vec::new();
        for frame in &spec.frames {
            if frame.len() < bins {
                continue;
            }
            add_frame_chroma(frame, spec.bin_hz, first, last, max_hz, &mut peaks, &mut acc);
        }
    }
    let total: f64 = acc.iter().sum();
    let chroma: Vec<f32> = if total > 0.0 { acc.iter().map(|&v| (v / total) as f32).collect() } else { vec![0.0; 12] };
    let key = estimate_key(&chroma);
    ChromaSummary {
        chroma,
        key: key.map(|k| k.name()),
        key_confidence: key.map_or(0.0, |k| k.confidence),
        suggested_notes: key.map(|k| k.suggested_notes()).unwrap_or_default(),
        suggested_scale: key.map(|k| k.scale_name().to_string()),
        pattern: None,
    }
}

/// Steps per beat of a note pattern (eighth notes: the analysis window is
/// about as long as a sixteenth, so finer steps would smear into each other).
pub const PATTERN_STEPS_PER_BEAT: u32 = 2;
/// Beats per bar assumed when folding a note pattern.
pub const PATTERN_BAR_BEATS: u32 = 4;
/// A step's strongest pitch class must hold at least this share of the
/// step's pitch energy to count as its note.
pub const PATTERN_MIN_SHARE: f64 = 0.3;
/// Steps quieter than this fraction of the loudest step have no note.
pub const PATTERN_MIN_LEVEL: f64 = 0.05;

/// The track's note pattern: the strongest pitch class at each eighth-note
/// step of its beat grid. `spec` holds the region's own frames (frame `i` at
/// `i / frame_rate` seconds); `beat_phase_seconds` is the time of a beat.
/// The pattern is folded over 4, 2 or 1 bars: the longest that repeats at
/// least twice inside the region, so every step is measured more than once.
/// Each step's chroma is summed over all its repetitions; the step's note is
/// the strongest class when it holds at least [`PATTERN_MIN_SHARE`] of the
/// energy and the step is not near-silent. `None` without a usable tempo,
/// for a region shorter than two bars, or when no step has a note.
pub fn note_pattern(spec: &Spectrogram, sample_rate: u32, bpm: f64, beat_phase_seconds: f64) -> Option<rb_core::NotePattern> {
    let bins = spec.num_bins();
    if !(crate::positive(bpm) && crate::positive(spec.frame_rate) && crate::positive(spec.bin_hz)) || bins < 3 || !beat_phase_seconds.is_finite() {
        return None;
    }
    let step = 60.0 / bpm / PATTERN_STEPS_PER_BEAT as f64;
    let bar_steps = (PATTERN_STEPS_PER_BEAT * PATTERN_BAR_BEATS) as usize;
    let region = spec.num_frames() as f64 / spec.frame_rate;
    let bars = [4usize, 2, 1].into_iter().find(|b| region >= 2.0 * (*b * bar_steps) as f64 * step)?;
    let len = bars * bar_steps;
    let nyquist = if sample_rate > 0 { sample_rate as f64 / 2.0 } else { bins as f64 * spec.bin_hz };
    let max_hz = CHROMA_MAX_HZ.min(nyquist);
    let first = ((CHROMA_MIN_HZ / spec.bin_hz).floor() as usize).max(1);
    let last = ((max_hz / spec.bin_hz).ceil() as usize).min(bins - 2);
    let mut acc = vec![[0f64; 12]; len];
    let mut peaks: Vec<(f64, f64)> = Vec::new();
    for (i, frame) in spec.frames.iter().enumerate() {
        if frame.len() < bins {
            continue;
        }
        let t = i as f64 / spec.frame_rate;
        let s = ((t - beat_phase_seconds) / step + 1e-6).floor() as i64;
        add_frame_chroma(frame, spec.bin_hz, first, last, max_hz, &mut peaks, &mut acc[s.rem_euclid(len as i64) as usize]);
    }
    let totals: Vec<f64> = acc.iter().map(|a| a.iter().sum()).collect();
    let loudest = totals.iter().cloned().fold(0.0, f64::max);
    if loudest <= 0.0 {
        return None;
    }
    let mut steps = Vec::with_capacity(len);
    let mut confidence = Vec::with_capacity(len);
    for (a, &total) in acc.iter().zip(&totals) {
        // Strongest class; equal sums keep the lower pitch class (deterministic).
        let (pc, top) = a.iter().copied().enumerate().fold((0usize, 0.0f64), |best, (p, v)| if v > best.1 { (p, v) } else { best });
        let share = if total > 0.0 { top / total } else { 0.0 };
        confidence.push(share as f32);
        steps.push((total >= PATTERN_MIN_LEVEL * loudest && share >= PATTERN_MIN_SHARE).then_some(pc as u8));
    }
    if steps.iter().all(Option::is_none) {
        return None;
    }
    Some(rb_core::NotePattern { steps, confidence, steps_per_beat: PATTERN_STEPS_PER_BEAT, step_seconds: step, origin_seconds: beat_phase_seconds })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stft::stft;

    #[test]
    fn pitch_classes() {
        assert_eq!(pitch_class_of_hz(440.0), Some(9));
        assert_eq!(pitch_class_of_hz(261.63), Some(0));
        assert_eq!(pitch_class_of_hz(55.0), Some(9));
        assert_eq!(pitch_class_of_hz(0.0), None);
        assert_eq!(pitch_class_of_hz(f64::NAN), None);
    }

    #[test]
    fn a_minor_triad_sum_of_sines() {
        let sr = 22_050u32;
        let freqs = [220.0, 261.63, 329.63, 440.0, 523.25, 659.26];
        let mono: Vec<f32> = (0..sr as usize * 3)
            .map(|i| freqs.iter().map(|f| (2.0 * std::f64::consts::PI * f * i as f64 / sr as f64).sin() as f32).sum::<f32>() * 0.15)
            .collect();
        let spec = stft(&mono, sr, 2048, 256);
        let c = chroma(&spec, sr);
        assert_eq!(c.key.as_deref(), Some("A minor"), "{c:?}");
        assert_eq!(c.suggested_scale.as_deref(), Some("minor"));
        assert!(c.key_confidence > 0.05, "confidence {}", c.key_confidence);
        assert!((c.chroma.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert_eq!(c.suggested_notes[..3], [69, 60, 64]);
        assert_eq!(c.suggested_notes.len(), 7);
        assert!(c.suggested_notes.iter().all(|&n| (60..=71).contains(&n)));
    }

    fn midi_hz(note: f64) -> f64 {
        440.0 * 2f64.powf((note - 69.0) / 12.0)
    }

    #[test]
    fn note_pattern_follows_a_repeating_line() {
        // 120 BPM, one note per beat: A C E G, repeated for 16 s (8 bars).
        let sr = 22_050u32;
        let line = [57.0, 60.0, 64.0, 67.0];
        let mono: Vec<f32> = (0..sr as usize * 17)
            .map(|i| {
                let t = i as f64 / sr as f64;
                let beat = (t / 0.5).floor() as usize;
                let env = (-(t - beat as f64 * 0.5) * 4.0).exp();
                ((2.0 * std::f64::consts::PI * midi_hz(line[beat % 4]) * t).sin() * env * 0.5) as f32
            })
            .collect();
        let spec = stft(&mono, sr, 2048, 256);
        let p = note_pattern(&spec, sr, 120.0, 0.0).unwrap();
        // 4 bars of eighth notes; both eighths of a beat carry the beat's note.
        assert_eq!((p.steps.len(), p.steps_per_beat), (32, 2));
        assert!((p.step_seconds - 0.25).abs() < 1e-12);
        let want = [9u8, 0, 4, 7];
        for (i, s) in p.steps.iter().enumerate() {
            assert_eq!(*s, Some(want[(i / 2) % 4]), "step {i}: {:?}", p.steps);
        }
        // Any time maps onto the pattern, before the region and after it.
        assert_eq!(p.pitch_class_at(0.6), Some(0));
        assert_eq!(p.pitch_class_at(100.6), Some(0));
        assert_eq!(p.pitch_class_at(-0.4), Some(7));
        // No tempo, a short region or silence: no pattern.
        assert!(note_pattern(&spec, sr, 0.0, 0.0).is_none());
        assert!(note_pattern(&stft(&mono[..sr as usize * 3], sr, 2048, 256), sr, 120.0, 0.0).is_none());
        assert!(note_pattern(&stft(&vec![0.0; sr as usize * 16], sr, 2048, 256), sr, 120.0, 0.0).is_none());
    }

    /// One note after the other, each 0.4 s with a decaying envelope and
    /// `harmonics` as (multiple, amplitude) pairs.
    fn melody(sr: u32, notes: &[f64], harmonics: &[(f64, f64)]) -> Vec<f32> {
        let per_note = (0.4 * sr as f64) as usize;
        let mut out = Vec::with_capacity(notes.len() * per_note);
        for &note in notes {
            let f = midi_hz(note);
            for i in 0..per_note {
                let t = i as f64 / sr as f64;
                let env = (1.0 - i as f64 / per_note as f64).sqrt();
                let v: f64 = harmonics.iter().map(|&(h, a)| a * (2.0 * std::f64::consts::PI * h * f * t).sin()).sum();
                out.push((0.3 * env * v) as f32);
            }
        }
        out
    }

    #[test]
    fn low_register_notes_land_on_their_own_pitch_class() {
        // C3 E3 G3 together: 10.8 Hz bins are wider than a semitone here, so
        // nearest-bin mapping would smear into C#, F and G#.
        let sr = 22_050u32;
        let mono: Vec<f32> = (0..sr as usize * 3)
            .map(|i| [48.0, 52.0, 55.0].iter().map(|&n| (2.0 * std::f64::consts::PI * midi_hz(n) * i as f64 / sr as f64).sin() as f32).sum::<f32>() * 0.2)
            .collect();
        let c = chroma(&stft(&mono, sr, 2048, 256), sr);
        assert_eq!(c.key.as_deref(), Some("C major"), "{c:?}");
        for pc in [0, 4, 7] {
            assert!(c.chroma[pc] > 0.3, "{:?}", c.chroma);
        }
        for pc in [1, 2, 3, 5, 6, 8, 9, 10, 11] {
            assert!(c.chroma[pc] < 0.01, "pitch class {pc}: {:?}", c.chroma);
        }
    }

    #[test]
    fn keys_of_bass_register_melodies() {
        // Scale degrees emphasising the tonic, third and fifth, two octaves
        // below middle C and lower, with second and third harmonics.
        let sr = 22_050u32;
        let harmonics = [(1.0, 1.0), (2.0, 0.4), (3.0, 0.2)];
        for (tonic, major, name) in [(36.0, true, "C major"), (39.0, true, "D# major"), (42.0, false, "F# minor"), (33.0, false, "A minor"), (71.0, false, "B minor")] {
            let (third, sixth, seventh) = if major { (4.0, 9.0, 11.0) } else { (3.0, 8.0, 10.0) };
            let degrees = [0.0, 7.0, third, 0.0, 5.0, 7.0, 2.0, 0.0, sixth, 7.0, third, seventh, 0.0, 7.0, 0.0, third];
            let notes: Vec<f64> = degrees.iter().map(|d| tonic + d).collect();
            let c = chroma(&stft(&melody(sr, &notes, &harmonics), sr, 2048, 256), sr);
            assert_eq!(c.key.as_deref(), Some(name), "{c:?}");
            assert!(c.key_confidence > 0.15, "{name}: confidence {}", c.key_confidence);
        }
    }

    #[test]
    fn overtones_do_not_add_pitch_classes() {
        // A2 with strong 3rd (E), 5th (C#) and 7th (G) harmonics is still just an A.
        let sr = 22_050u32;
        let mono = melody(sr, &[45.0; 6], &[(1.0, 1.0), (2.0, 0.6), (3.0, 0.6), (5.0, 0.5), (7.0, 0.4)]);
        let c = chroma(&stft(&mono, sr, 2048, 256), sr);
        assert!(c.chroma[9] > 0.9, "{:?}", c.chroma);
        assert!(c.chroma[4] < 0.03 && c.chroma[1] < 0.03 && c.chroma[7] < 0.03, "{:?}", c.chroma);
        // An E that is louder than the A below it is a note of its own.
        let both: Vec<f32> = (0..sr as usize * 2)
            .map(|i| {
                let t = i as f64 / sr as f64;
                (0.1 * (2.0 * std::f64::consts::PI * 110.0 * t).sin() + 0.3 * (2.0 * std::f64::consts::PI * 330.0 * t).sin()) as f32
            })
            .collect();
        let c = chroma(&stft(&both, sr, 2048, 256), sr);
        assert!(c.chroma[4] > 0.6 && c.chroma[9] > 0.15, "{:?}", c.chroma);
        // Degenerate spectrograms.
        assert!(chroma(&Spectrogram::default(), sr).key.is_none());
        let ragged = Spectrogram { frame_rate: 86.0, bin_hz: 10.0, frames: vec![vec![1.0; 100], vec![f32::NAN; 100], vec![1.0; 3]] };
        assert!(chroma(&ragged, 0).chroma.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn silence_has_no_key() {
        let spec = stft(&vec![0.0; 22_050], 22_050, 2048, 256);
        let c = chroma(&spec, 22_050);
        assert!(c.key.is_none());
        assert_eq!(c.key_confidence, 0.0);
        assert!(c.suggested_notes.is_empty());
        assert!(c.chroma.iter().all(|&v| v == 0.0));
        assert!(estimate_key(&[1.0; 12]).is_none());
        assert!(estimate_key(&[1.0; 5]).is_none());
    }

    #[test]
    fn c_major_notes() {
        let k = KeyEstimate { tonic: 0, major: true, confidence: 1.0 };
        assert_eq!(k.name(), "C major");
        assert_eq!(k.suggested_notes(), vec![60, 64, 67, 62, 65, 69, 71]);
    }
}
