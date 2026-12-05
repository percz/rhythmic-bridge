//! End-to-end tests on synthetic signals (nothing is read from disk; the
//! only randomness is `rb_core::Rng` with a fixed seed).

use crate::*;
use rb_core::{AnalysisResult, AudioBuffer, Region, RhythmicComponent, Rng, SourceRef, TrackId};
use std::f64::consts::PI;
use std::time::Instant;

/// Add a percussive sine burst starting at `time`: 5 ms linear attack, then a
/// raised-cosine decay over the rest of `length_ms`.
fn add_burst(buf: &mut [f32], sr: u32, time: f64, carrier_hz: f64, length_ms: f64, amp: f32) {
    let n = (length_ms / 1000.0 * sr as f64).round().max(2.0) as usize;
    let attack = ((0.005 * sr as f64).round() as usize).clamp(1, n - 1);
    let start = (time * sr as f64).round() as usize;
    for i in 0..n {
        let idx = start + i;
        if idx >= buf.len() {
            break;
        }
        let env = if i < attack {
            i as f64 / attack as f64
        } else {
            let u = (i - attack) as f64 / (n - attack) as f64;
            0.5 + 0.5 * (PI * u).cos()
        };
        let v = (2.0 * PI * carrier_hz * i as f64 / sr as f64).sin();
        buf[idx] += amp * (env * v) as f32;
    }
}

fn train_times(rate_hz: f64, offset: f64, seconds: f64) -> Vec<f64> {
    (0..).map(|k| offset + k as f64 / rate_hz).take_while(|&t| t < seconds).collect()
}

fn silence(sr: u32, seconds: f64) -> Vec<f32> {
    vec![0.0; (sr as f64 * seconds).round() as usize]
}

fn noise(sr: u32, seconds: f64, seed: u64) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    (0..(sr as f64 * seconds).round() as usize).map(|_| (rng.next_f32() * 2.0 - 1.0) * 0.5).collect()
}

/// 2 Hz low clicks (60 Hz, 40 ms) plus 6 Hz high clicks (2 kHz, 10 ms).
fn two_rate_signal(sr: u32, seconds: f64) -> AudioBuffer {
    let mut v = silence(sr, seconds);
    for t in train_times(2.0, 0.05, seconds) {
        add_burst(&mut v, sr, t, 60.0, 40.0, 0.8);
    }
    for t in train_times(6.0, 0.02, seconds) {
        add_burst(&mut v, sr, t, 2_000.0, 10.0, 0.5);
    }
    AudioBuffer::from_mono(sr, v)
}

/// 16-step bars at `bpm`: kicks (60 Hz, 40 ms) on `kick_steps`, hats
/// (`hat_hz`, 10 ms) every `hat_every` steps.
fn beat_signal(sr: u32, seconds: f64, bpm: f64, kick_steps: &[usize], hat_every: usize, hat_hz: f64) -> AudioBuffer {
    let mut v = silence(sr, seconds);
    let bar = 240.0 / bpm;
    let step = bar / 16.0;
    let mut bar_start = 0.0;
    while bar_start < seconds {
        for &s in kick_steps {
            add_burst(&mut v, sr, bar_start + s as f64 * step, 60.0, 40.0, 0.8);
        }
        for s in (0..16).step_by(hat_every.max(1)) {
            add_burst(&mut v, sr, bar_start + s as f64 * step, hat_hz, 10.0, 0.4);
        }
        bar_start += bar;
    }
    AudioBuffer::from_mono(sr, v)
}

fn analyse(buf: &AudioBuffer) -> AnalysisResult {
    analyze_buffer(buf, SourceRef::track(TrackId::A), &AnalysisParams::default()).unwrap()
}

fn assert_finite(result: &AnalysisResult) {
    for b in &result.bands {
        assert!(b.frame_rate.is_finite() && b.activity.is_finite(), "band {}", b.band.id);
        assert!(b.onset_envelope.iter().all(|v| v.is_finite()), "onset envelope {}", b.band.id);
        assert!(b.energy_db.iter().all(|v| v.is_finite()), "energy {}", b.band.id);
        assert!(b.onsets.iter().all(|v| v.is_finite()));
        assert!(b.spectrum.frequencies_hz.iter().all(|v| v.is_finite()));
        assert!(b.spectrum.magnitudes.iter().all(|v| v.is_finite()), "spectrum {}", b.band.id);
        assert!(b.peaks.iter().all(|p| p.frequency_hz.is_finite() && p.magnitude.is_finite()));
    }
    for c in &result.components {
        assert!(c.frequency_hz.is_finite() && c.period_ms.is_finite() && c.phase_seconds.is_finite(), "{c:?}");
        assert!(c.strength.is_finite() && c.confidence.is_finite(), "{c:?}");
        assert!(c.time_range.start.is_finite() && c.time_range.end.is_finite());
        assert!(c.onsets.iter().all(|v| v.is_finite()));
        if let Some(a) = &c.accent_pattern {
            assert!(a.iter().all(|v| v.is_finite()));
        }
    }
    if let Some(b) = &result.bpm {
        assert!(b.bpm.is_finite() && b.confidence.is_finite() && b.beat_phase_seconds.is_finite());
        assert!(b.candidates.iter().all(|c| c.bpm.is_finite() && c.score.is_finite()));
    }
    if let Some(c) = &result.chroma {
        assert!(c.chroma.iter().all(|v| v.is_finite()));
        assert!(c.key_confidence.is_finite());
    }
}

fn component_near<'a>(result: &'a AnalysisResult, band: &str, hz: f64, tolerance: f64) -> Option<&'a RhythmicComponent> {
    result
        .components
        .iter()
        .filter(|c| c.band == band && (c.frequency_hz / hz - 1.0).abs() <= tolerance)
        .max_by(|a, b| a.confidence.partial_cmp(&b.confidence).unwrap())
}

// (1) silence and noise ---------------------------------------------------

#[test]
fn silence_and_noise_are_insufficient() {
    let sr = 22_050;
    let cases = vec![
        ("silence 2 s", silence(sr, 2.0)),
        ("noise 20 s", noise(sr, 20.0, 7)),
        ("silence + noise", [silence(sr, 2.0), noise(sr, 20.0, 11)].concat()),
    ];
    for (name, data) in cases {
        let result = analyse(&AudioBuffer::from_mono(sr, data));
        assert!(result.insufficient_rhythm, "{name}: {:?}", result.components);
        assert!(result.components.iter().all(|c| c.confidence < 0.3), "{name}: {:?}", result.components);
        assert!(result.messages.iter().any(|m| m.contains("Insufficient")), "{name}: {:?}", result.messages);
        assert_finite(&result);
        assert_eq!(result.bands.len(), 6);
        assert!(!result.known_parameters);
    }
    let silent = analyse(&AudioBuffer::from_mono(sr, silence(sr, 2.0)));
    assert!(silent.bpm.is_none());
    assert!(silent.bands.iter().all(|b| b.activity == 0.0 && b.onsets.is_empty() && b.peaks.is_empty()));
    assert!(silent.chroma.as_ref().unwrap().key.is_none());
}

// (2) click trains in two bands ------------------------------------------

#[test]
fn click_trains_are_detected_in_their_bands() {
    let result = analyse(&two_rate_signal(22_050, 24.0));
    assert_finite(&result);
    assert!(!result.insufficient_rhythm, "{:?}", result.messages);
    let kick = component_near(&result, "kick", 2.0, 0.01).unwrap_or_else(|| panic!("no 2 Hz kick component: {:?}", result.components));
    assert!(kick.confidence >= 0.5, "kick confidence {}", kick.confidence);
    assert!(kick.harmonic_of.is_none());
    assert!((kick.period_ms - 500.0).abs() < 5.0);
    assert!(!kick.onsets.is_empty());
    assert!(kick.label.contains("low-frequency pulse"), "{}", kick.label);
    assert!(kick.id.starts_with("a_kick_"));
    let synth = component_near(&result, "synth", 6.0, 0.01).unwrap_or_else(|| panic!("no 6 Hz synth component: {:?}", result.components));
    assert!(synth.confidence >= 0.5, "synth confidence {}", synth.confidence);
    assert!(synth.harmonic_of.is_none());
    for c in result.components.iter().filter(|c| c.band == "kick") {
        for m in [2.0, 3.0] {
            if (c.frequency_hz / (m * 2.0) - 1.0).abs() < 0.025 {
                assert_eq!(c.harmonic_of.as_deref(), Some(kick.id.as_str()), "{c:?}");
            }
        }
    }
    // Strongest first, and every kept component is at least a third of min_confidence.
    for w in result.components.windows(2) {
        assert!(w[0].strength * w[0].confidence >= w[1].strength * w[1].confidence);
    }
    assert!(result.components.iter().all(|c| c.confidence >= 0.1));
    // Band summaries are bounded for display.
    for b in &result.bands {
        assert!(b.onset_envelope.len() <= 2000 && b.energy_db.len() == b.onset_envelope.len());
        assert!(b.spectrum.magnitudes.len() <= 1024);
        assert!(b.onset_envelope.iter().all(|&v| (0.0..=1.0).contains(&v)));
    }
    let kick_band = result.bands.iter().find(|b| b.band.id == "kick").unwrap();
    assert!(kick_band.peaks.iter().any(|p| p.component_id.as_deref() == Some(kick.id.as_str())));
    // Stage A per band: log energy (0 dB at the loudest frame, floored at
    // −90), the onset envelope and the onset timestamps themselves: 48 kicks
    // at 0.05 + k/2 s, each within 5 ms of the audible attack.
    assert!(kick_band.energy_db.iter().copied().fold(f32::MIN, f32::max).abs() < 1e-6);
    assert!(kick_band.energy_db.iter().all(|&e| (-90.0..=0.0).contains(&e)));
    assert_eq!(kick_band.onsets.len(), 48, "{:?}", kick_band.onsets);
    for (k, o) in kick_band.onsets.iter().enumerate() {
        assert!((o - (0.05 + k as f64 * 0.5)).abs() < 0.006, "kick onset {k} at {o}");
    }
    let synth_band = result.bands.iter().find(|b| b.band.id == "synth").unwrap();
    assert_eq!(synth_band.onsets.len(), 144, "{:?}", synth_band.onsets);
    assert!(synth_band.onsets.iter().enumerate().all(|(k, o)| (o - (0.02 + k as f64 / 6.0)).abs() < 0.006), "{:?}", synth_band.onsets);
    assert!((result.region.end - 24.0).abs() < 1e-9 && result.region.start == 0.0);
    assert_eq!(result.analysis_sample_rate, 22_050);
}

// (3) sample-rate independence --------------------------------------------

#[test]
fn frequencies_agree_across_sample_rates() {
    let a = analyse(&two_rate_signal(44_100, 24.0));
    let b = analyse(&two_rate_signal(48_000, 24.0));
    for (band, hz) in [("kick", 2.0), ("synth", 6.0)] {
        let ca = component_near(&a, band, hz, 0.01).unwrap_or_else(|| panic!("44.1 k {band}: {:?}", a.components));
        let cb = component_near(&b, band, hz, 0.01).unwrap_or_else(|| panic!("48 k {band}: {:?}", b.components));
        assert!((ca.frequency_hz / cb.frequency_hz - 1.0).abs() < 0.005, "{band}: {} vs {}", ca.frequency_hz, cb.frequency_hz);
        let period = 1.0 / hz;
        let d = (ca.phase_seconds - cb.phase_seconds).rem_euclid(period);
        assert!(d.min(period - d) < 0.012, "{band}: phases {} vs {}", ca.phase_seconds, cb.phase_seconds);
    }
}

// (4) phase sign ----------------------------------------------------------

#[test]
fn phase_sign_from_audio_click_train() {
    // Clicks at 0.1 + k/3 s; the recovered phase must be ≈ 0.1 (flux lead compensated).
    let sr = 22_050;
    for amp in [0.8f32, 0.05] {
        let mut v = silence(sr, 24.0);
        for t in train_times(3.0, 0.1, 24.0) {
            add_burst(&mut v, sr, t, 60.0, 40.0, amp);
        }
        let result = analyse(&AudioBuffer::from_mono(sr, v));
        let c = component_near(&result, "kick", 3.0, 0.01).unwrap_or_else(|| panic!("amp {amp}: {:?}", result.components));
        let d = (c.phase_seconds - 0.1).rem_euclid(1.0 / 3.0);
        let err = d.min(1.0 / 3.0 - d);
        // Within 8 ms over a 24 dB amplitude range (log compression makes
        // quiet onsets register slightly later than loud ones).
        assert!(err < 0.008, "amp {amp}: phase {} (error {err:.4})", c.phase_seconds);
        // Onsets snap to the same grid.
        assert!(c.onsets.len() > 60, "{} onsets", c.onsets.len());
        let mean_err: f64 = c.onsets.iter().map(|o| { let d = (o - 0.1).rem_euclid(1.0 / 3.0); d.min(1.0 / 3.0 - d) }).sum::<f64>() / c.onsets.len() as f64;
        assert!(mean_err < 0.008, "amp {amp}: mean onset error {mean_err}");
    }
}

// (5) 120 BPM ---------------------------------------------------------------

#[test]
fn bpm_120_four_on_the_floor_with_eight_hz_hats() {
    let result = analyse(&beat_signal(22_050, 24.0, 120.0, &[0, 4, 8, 12], 2, 2_000.0));
    assert_finite(&result);
    let bpm = result.bpm.as_ref().expect("bpm");
    assert!((bpm.bpm - 120.0).abs() <= 1.2, "bpm {} candidates {:?}", bpm.bpm, bpm.candidates);
    assert!(bpm.confidence > 0.2, "confidence {}", bpm.confidence);
    assert!(!bpm.candidates.is_empty() && bpm.candidates.len() <= 5);
    assert!((bpm.candidates[0].score - 1.0).abs() < 1e-9);
    // The beat phase lands on a kick (kicks at 0, 0.5, 1.0, ... s).
    let d = bpm.beat_phase_seconds.rem_euclid(0.5);
    assert!(d.min(0.5 - d) < 0.008, "beat phase {}", bpm.beat_phase_seconds);
    let kick = component_near(&result, "kick", 2.0, 0.01).expect("kick 2 Hz");
    let rel = kick.bpm_relation.as_ref().expect("relation");
    assert_eq!(rel.label, "quarter notes (the beat)");
    let accent = kick.accent_pattern.as_ref().expect("accent");
    assert_eq!(accent.len(), 16);
    assert!(accent[0] > 0.9 && accent[4] > 0.9 && accent[8] > 0.9 && accent[12] > 0.9, "{accent:?}");
    assert!(accent[2] < 0.3 && accent[6] < 0.3, "{accent:?}");
}

// (6) 170 BPM ---------------------------------------------------------------

#[test]
fn bpm_170_syncopated_kick_with_eighth_hats() {
    // Kicks on steps 0 and 10 of a 16-step bar (no energy at the beat
    // frequency itself); hats every eighth note at 5.67 Hz. We return 170,
    // not 85: at 170 the hats are the m = 2 harmonic (weight 1/2) whereas at
    // 85 they are m = 4 (weight 1/4), and the kick's 2.125 Hz / 5.67 Hz
    // components also favour 170.
    let result = analyse(&beat_signal(22_050, 24.0, 170.0, &[0, 10], 2, 9_000.0));
    assert_finite(&result);
    let bpm = result.bpm.as_ref().expect("bpm");
    assert!((bpm.bpm / 170.0 - 1.0).abs() <= 0.02, "bpm {} candidates {:?}", bpm.bpm, bpm.candidates);
    let hats = component_near(&result, "hats", 170.0 / 30.0, 0.01).expect("hat eighths");
    assert_eq!(hats.bpm_relation.as_ref().unwrap().label, "eighth notes");
    assert!(hats.confidence >= 0.5);
}

// (7) chroma ----------------------------------------------------------------

#[test]
fn chroma_of_a_minor_triad() {
    let sr = 22_050;
    let freqs = [220.0, 261.63, 329.63];
    let v: Vec<f32> = (0..sr as usize * 4)
        .map(|i| freqs.iter().map(|f| (2.0 * PI * f * i as f64 / sr as f64).sin() as f32).sum::<f32>() * 0.2)
        .collect();
    let result = analyse(&AudioBuffer::from_mono(sr, v));
    let c = result.chroma.as_ref().expect("chroma");
    assert_eq!(c.key.as_deref(), Some("A minor"), "{c:?}");
    assert_eq!(c.suggested_scale.as_deref(), Some("minor"));
    assert_eq!(c.suggested_notes[0], 69);
    let no_chroma = analyze_buffer(
        &AudioBuffer::from_mono(sr, silence(sr, 3.0)),
        SourceRef::track(TrackId::B),
        &AnalysisParams { compute_chroma: false, ..Default::default() },
    )
    .unwrap();
    assert!(no_chroma.chroma.is_none());
    assert_eq!(no_chroma.source.track, TrackId::B);
}

// (8) short region ----------------------------------------------------------

#[test]
fn short_regions_and_bad_input_are_errors() {
    let sr = 22_050;
    let buf = AudioBuffer::from_mono(sr, noise(sr, 10.0, 3));
    let params = AnalysisParams::default();
    let src = SourceRef::track(TrackId::A);
    let err = analyze_region(&buf, Region::new(1.0, 2.5), src.clone(), &params, &|_| {}).unwrap_err();
    assert!(matches!(err, rb_core::RbError::InsufficientRhythm(_)), "{err}");
    // A region reaching past the end is clamped; one entirely outside is empty.
    assert!(analyze_region(&buf, Region::new(20.0, 30.0), src.clone(), &params, &|_| {}).is_err());
    assert!(analyze_region(&buf, Region::new(-5.0, 1.0), src.clone(), &params, &|_| {}).is_err());
    assert!(analyze_region(&buf, Region::new(f64::NAN, 5.0), src.clone(), &params, &|_| {}).is_err());
    assert!(analyze_buffer(&AudioBuffer::from_mono(sr, vec![]), src.clone(), &params).is_err());
    assert!(analyze_buffer(&AudioBuffer::from_mono(0, noise(sr, 3.0, 1)), src.clone(), &params).is_err());
    // A source rate below MIN_SOURCE_SAMPLE_RATE is not audio (and would be
    // upsampled 20×+ before anything else happens).
    let slow = analyze_buffer(&AudioBuffer::from_mono(MIN_SOURCE_SAMPLE_RATE - 1, vec![0.1; 3 * MIN_SOURCE_SAMPLE_RATE as usize]), src.clone(), &params).unwrap_err();
    assert!(matches!(slow, rb_core::RbError::InvalidParameter(_)), "{slow}");
    assert!(analyze_buffer(&AudioBuffer::from_mono(MIN_SOURCE_SAMPLE_RATE, vec![0.1; 3 * MIN_SOURCE_SAMPLE_RATE as usize]), src.clone(), &params).is_ok());
    assert!(analyze_buffer(&buf, src.clone(), &AnalysisParams { hop: 0, ..Default::default() }).is_err());
    // Exactly 2 s is accepted, clamped regions report their clamped bounds and
    // progress reaches 1.
    let mut calls = std::sync::Mutex::new(Vec::new());
    let r = analyze_region(&buf, Region::new(7.0, 12.0), src.clone(), &params, &|p| calls.lock().unwrap().push(p)).unwrap();
    assert!((r.region.start - 7.0).abs() < 1e-9 && (r.region.end - 10.0).abs() < 1e-9);
    let calls = calls.get_mut().unwrap();
    assert_eq!(calls.first().copied(), Some(0.0));
    assert_eq!(calls.last().copied(), Some(1.0));
    assert!(calls.windows(2).all(|w| w[0] <= w[1]));
    let r2 = analyze_region(&buf, Region::new(0.0, 2.0), src, &params, &|_| {}).unwrap();
    assert!(r2.insufficient_rhythm); // too short for a periodicity (needs 4 s)
}

// (9) runtime ---------------------------------------------------------------

#[test]
fn analysing_32_seconds_is_fast() {
    // 32 s mono at the analysis rate, then 32 s of 44.1 kHz stereo (the
    // realistic case: mono conversion and resampling included). < 2 s in the
    // dev profile, < 0.5 s in release.
    let limit = if cfg!(debug_assertions) { 2.0 } else { 0.5 };
    let buf = beat_signal(22_050, 32.0, 120.0, &[0, 4, 8, 12], 2, 2_000.0);
    let t0 = Instant::now();
    let result = analyse(&buf);
    let elapsed = t0.elapsed();
    assert!(!result.insufficient_rhythm);
    eprintln!("32 s at 22.05 kHz mono: {elapsed:?}");
    assert!(elapsed.as_secs_f64() < limit, "took {elapsed:?}");
    let stereo = beat_signal(44_100, 32.0, 120.0, &[0, 4, 8, 12], 2, 2_000.0).to_stereo();
    let t0 = Instant::now();
    let result = analyse(&stereo);
    let elapsed = t0.elapsed();
    assert!(!result.insufficient_rhythm);
    eprintln!("32 s at 44.1 kHz stereo: {elapsed:?}");
    assert!(elapsed.as_secs_f64() < limit, "took {elapsed:?}");
}

// stereo / mono handling ------------------------------------------------------

#[test]
fn anti_phase_stereo_is_not_cancelled() {
    let mono = two_rate_signal(22_050, 12.0);
    let left = mono.data.clone();
    let right: Vec<f32> = mono.data.iter().map(|v| -v).collect();
    let stereo = AudioBuffer::from_stereo(22_050, &left, &right);
    let result = analyse(&stereo);
    assert!(component_near(&result, "kick", 2.0, 0.01).is_some(), "{:?}", result.components);
    let json = serde_json::to_string(&result).unwrap();
    let back: AnalysisResult = serde_json::from_str(&json).unwrap();
    assert_eq!(back.components.len(), result.components.len());
}

// reviewer additions -----------------------------------------------------------

fn sines(sr: u32, seconds: f64, freqs: &[f64], amp: f32) -> Vec<f32> {
    (0..(sr as f64 * seconds) as usize)
        .map(|i| freqs.iter().map(|f| (2.0 * PI * f * i as f64 / sr as f64).sin() as f32).sum::<f32>() * amp)
        .collect()
}

fn train(sr: u32, seconds: f64, rate_hz: f64, offset: f64, carrier_hz: f64, length_ms: f64) -> Vec<f32> {
    let mut v = silence(sr, seconds);
    for t in train_times(rate_hz, offset, seconds) {
        add_burst(&mut v, sr, t, carrier_hz, length_ms, 0.6);
    }
    v
}

/// Signed distance from `t` to the nearest point of the grid `phase + k·period`.
fn grid_error(t: f64, phase: f64, period: f64) -> f64 {
    let d = (t - phase).rem_euclid(period);
    if d > period / 2.0 {
        d - period
    } else {
        d
    }
}

#[test]
fn noise_is_never_confident_across_seeds_lengths_and_rates() {
    // One 12 s window is the hardest case: nothing is averaged away.
    for seconds in [5.0, 12.0, 20.0] {
        for seed in 1..=6u64 {
            for sr in [22_050u32, 44_100] {
                let result = analyse(&AudioBuffer::from_mono(sr, noise(sr, seconds, seed)));
                let worst = result.components.iter().map(|c| c.confidence).fold(0.0, f64::max);
                assert!(result.insufficient_rhythm && worst < 0.3, "{seconds} s seed {seed} at {sr} Hz: confidence {worst}: {:?}", result.components);
                // A tempo may be guessed, but never with confidence (clear beats reach 0.4 and more).
                let tempo_confidence = result.bpm.as_ref().map_or(0.0, |b| b.confidence);
                assert!(tempo_confidence < 0.25, "{seconds} s seed {seed} at {sr} Hz: tempo confidence {tempo_confidence}");
                assert_finite(&result);
            }
        }
    }
}

#[test]
fn steady_tones_are_not_a_rhythm_and_regions_have_no_edge_onsets() {
    // Well separated steady partials: the only flux is side-lobe ripple.
    let sr = 44_100;
    let buf = AudioBuffer::from_mono(sr, sines(sr, 20.0, &[110.0, 220.0, 277.18, 329.63, 1318.5, 5274.0], 0.1));
    let src = SourceRef::track(TrackId::A);
    for (start, end) in [(5.0, 11.0), (5.0, 17.5)] {
        let r = analyze_region(&buf, Region::new(start, end), src.clone(), &AnalysisParams::default(), &|_| {}).unwrap();
        assert!(r.insufficient_rhythm, "{start}-{end}: {:?}", r.components);
        assert!(r.components.iter().all(|c| c.confidence < 0.3), "{:?}", r.components);
        assert!(r.bpm.is_none(), "{:?}", r.bpm);
        // The region is cut out of sounding audio: cutting must not create onsets.
        for b in &r.bands {
            assert!(b.onsets.is_empty(), "{} onsets {:?}", b.band.id, b.onsets);
            assert!(b.onset_envelope.iter().all(|&v| v < 0.9), "{} envelope is blown up", b.band.id);
        }
    }
}

#[test]
fn region_times_are_relative_to_the_region_start() {
    // Clicks at 0.1 + k/3 s in two bands of a 40 s buffer; a region starting
    // at 7.05 s must report the phase (0.1 − 7.05) mod 1/3 = 0.05 s.
    let sr = 48_000;
    let mut v = train(sr, 40.0, 3.0, 0.1, 60.0, 40.0);
    for (a, b) in v.iter_mut().zip(train(sr, 40.0, 3.0, 0.1, 3_000.0, 8.0)) {
        *a += b;
    }
    let buf = AudioBuffer::from_mono(sr, v);
    let period = 1.0 / 3.0;
    for (start, end) in [(7.05, 31.05), (0.0, 24.0), (16.0, 40.0)] {
        let r = analyze_region(&buf, Region::new(start, end), SourceRef::track(TrackId::A), &AnalysisParams::default(), &|_| {}).unwrap();
        let expected = (0.1 - start).rem_euclid(period);
        for band in ["kick", "synth"] {
            let c = component_near(&r, band, 3.0, 0.01).unwrap_or_else(|| panic!("{start}: {band}: {:?}", r.components));
            let err = grid_error(c.phase_seconds, expected, period);
            assert!(err.abs() < 0.006, "{start} {band}: phase {} expected {expected} ({err:+.4})", c.phase_seconds);
            assert!(c.phase_seconds >= 0.0 && c.phase_seconds < period);
            assert_eq!(c.onsets.len(), 72, "{start} {band}");
            assert!(c.onsets.iter().all(|&o| o >= 0.0 && o < end - start && grid_error(o, expected, period).abs() < 0.008), "{:?}", c.onsets);
            assert!(c.time_range.start == 0.0 && (c.time_range.end - (end - start)).abs() < 0.05, "{:?}", c.time_range);
        }
        // Same input, same output.
        let again = analyze_region(&buf, Region::new(start, end), SourceRef::track(TrackId::A), &AnalysisParams::default(), &|_| {}).unwrap();
        assert_eq!(again, r);
    }
}

#[test]
fn rates_from_half_a_hertz_upwards_are_found_within_one_percent() {
    // 0.5 Hz sits exactly on `min_hz` and is audible in only ~5 % of the frames.
    let sr = 44_100;
    for (band, carrier, length_ms, rates) in [("kick", 60.0, 40.0, [0.5, 1.3, 7.3, 13.3]), ("hats", 9_500.0, 5.0, [0.75, 2.37, 9.9, 17.0])] {
        for rate in rates {
            let result = analyse(&AudioBuffer::from_mono(sr, train(sr, 32.0, rate, 0.137, carrier, length_ms)));
            let c = component_near(&result, band, rate, 0.01).unwrap_or_else(|| panic!("{band} {rate} Hz: {:?}", result.components));
            assert!((c.frequency_hz / rate - 1.0).abs() < 0.002, "{band} {rate} Hz: found {}", c.frequency_hz);
            assert!(c.confidence >= 0.8, "{band} {rate} Hz: confidence {}", c.confidence);
            assert!(c.harmonic_of.is_none(), "{band} {rate} Hz: {:?}", c.harmonic_of);
            assert!(!result.insufficient_rhythm);
            if rate <= 10.0 {
                // Above ~10 Hz the 93 ms STFT window smears the pulse and the phase is only approximate.
                let err = grid_error(c.phase_seconds, 0.137, 1.0 / rate);
                assert!(err.abs() < 0.006, "{band} {rate} Hz: phase error {err:+.4}");
            }
        }
    }
}

#[test]
fn every_harmonic_points_at_the_fundamental() {
    let buf = beat_signal(22_050, 24.0, 120.0, &[0, 4, 8, 12], 1000, 9_000.0);
    let params = AnalysisParams { max_components_per_band: 8, ..Default::default() };
    let result = analyze_buffer(&buf, SourceRef::track(TrackId::B), &params).unwrap();
    let kick: Vec<&RhythmicComponent> = result.components.iter().filter(|c| c.band == "kick").collect();
    let fundamental = kick.iter().find(|c| (c.frequency_hz - 2.0).abs() < 0.02).expect("2 Hz");
    assert!(fundamental.harmonic_of.is_none() && fundamental.id.starts_with("b_kick_"));
    assert!(kick.len() >= 6, "{kick:?}");
    for c in kick.iter().filter(|c| c.id != fundamental.id) {
        let multiple = c.frequency_hz / 2.0;
        assert!((multiple - multiple.round()).abs() < 0.02 && multiple.round() >= 2.0, "{c:?}");
        assert_eq!(c.harmonic_of.as_deref(), Some(fundamental.id.as_str()), "{} Hz", c.frequency_hz);
    }
    assert!(kick.iter().any(|c| c.frequency_hz > 9.0), "the 5th and higher harmonics are covered: {kick:?}");
}

#[test]
fn two_pulses_in_one_band_are_both_fundamentals() {
    let sr = 22_050;
    let mut v = train(sr, 24.0, 2.0, 0.05, 2_000.0, 10.0);
    for (a, b) in v.iter_mut().zip(train(sr, 24.0, 3.0, 0.11, 3_000.0, 10.0)) {
        *a += b;
    }
    let result = analyse(&AudioBuffer::from_mono(sr, v));
    let two = component_near(&result, "synth", 2.0, 0.01).unwrap_or_else(|| panic!("{:?}", result.components));
    let three = component_near(&result, "synth", 3.0, 0.01).unwrap_or_else(|| panic!("{:?}", result.components));
    assert!(two.harmonic_of.is_none() && three.harmonic_of.is_none());
    assert!(two.confidence >= 0.5 && three.confidence >= 0.5);
    assert!(grid_error(two.phase_seconds, 0.05, 0.5).abs() < 0.006 && grid_error(three.phase_seconds, 0.11, 1.0 / 3.0).abs() < 0.006);
}

#[test]
fn broken_input_never_panics_or_produces_nan() {
    let sr = 22_050;
    let params = AnalysisParams::default();
    let src = SourceRef::track(TrackId::A);
    let n = sr as usize * 5;
    let spikes = |hi: f32, lo: f32| -> Vec<f32> { (0..n).map(|i| if i % 5000 < 200 { hi } else { lo }).collect() };
    for (name, data) in [("nan", vec![f32::NAN; n]), ("inf", vec![f32::INFINITY; n]), ("dc", vec![0.7; n]), ("huge", spikes(1e30, -1e30)), ("max", spikes(f32::MAX, 0.0)), ("denormal", vec![1e-40; n])] {
        let r = analyze_buffer(&AudioBuffer::from_mono(sr, data), src.clone(), &params).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_finite(&r);
        if matches!(name, "nan" | "inf" | "dc" | "denormal") {
            assert!(r.insufficient_rhythm && r.components.is_empty() && r.bpm.is_none(), "{name}: {:?}", r.components);
        }
    }
    // More channels than samples per frame suggest, ragged interleaving, k = 0 and k > number of peaks.
    let beat = beat_signal(sr, 10.0, 120.0, &[0, 4, 8, 12], 2, 2_000.0);
    let ragged = AudioBuffer { sample_rate: sr, channels: 2, data: beat.data[..beat.data.len() - 1].to_vec() };
    assert_finite(&analyze_buffer(&ragged, src.clone(), &params).unwrap());
    let none = analyze_buffer(&beat, src.clone(), &AnalysisParams { max_components_per_band: 0, ..Default::default() }).unwrap();
    assert!(none.components.is_empty() && none.insufficient_rhythm && none.bands.iter().all(|b| b.peaks.is_empty()));
    let many = analyze_buffer(&beat, src.clone(), &AnalysisParams { max_components_per_band: 1000, ..Default::default() }).unwrap();
    assert!(many.components.len() > none.components.len());
    assert_finite(&many);
    // Extreme but valid parameters.
    for p in [
        AnalysisParams { hop: 2048, max_hz: 5.0, ..Default::default() },
        AnalysisParams { hop: 2048, min_hz: 0.1, max_hz: 5.0, window_seconds: 1.0, window_overlap: 0.95, ..Default::default() },
        AnalysisParams { fft_size: 1001, hop: 333, ..Default::default() },
        AnalysisParams { fft_size: 16, hop: 1, ..Default::default() },
        AnalysisParams { window_seconds: 1e12, ..Default::default() },
        AnalysisParams { min_hz: 30.0, max_hz: 40.0, ..Default::default() },
        AnalysisParams { min_hz: 100.0, max_hz: 200.0, hop: 50, ..Default::default() },
        AnalysisParams { max_hz: 43.0, ..Default::default() },
        AnalysisParams { bands: vec![rb_core::Band::new("x", "X", 20_000.0, 30_000.0)], ..Default::default() },
        AnalysisParams { sample_rate: 1000, hop: 16, ..Default::default() },
        AnalysisParams { sample_rate: 384_000, fft_size: 65_536, hop: 8_192, ..Default::default() },
    ] {
        assert_finite(&analyze_buffer(&beat, src.clone(), &p).unwrap_or_else(|e| panic!("{p:?}: {e}")));
    }
    // An envelope rate below 2·max_hz would alias the harmonics of every
    // pulse train into confident, spurious lines, so it is rejected.
    assert!(analyze_buffer(&beat, src.clone(), &AnalysisParams { hop: 2048, ..Default::default() }).is_err());
    assert!(analyze_buffer(&beat, src.clone(), &AnalysisParams { max_hz: 1e12, ..Default::default() }).is_err());
}

#[test]
fn the_first_bpm_candidate_is_the_reported_tempo() {
    for (bpm, kicks) in [(120.0, vec![0usize, 4, 8, 12]), (170.0, vec![0, 10]), (128.0, vec![0, 4, 8, 12])] {
        let result = analyse(&beat_signal(22_050, 24.0, bpm, &kicks, 2, 9_000.0));
        let est = result.bpm.as_ref().expect("bpm");
        assert_eq!(est.candidates[0].bpm, est.bpm);
        assert!((est.bpm / bpm - 1.0).abs() < 0.01, "{bpm}: {} {:?}", est.bpm, est.candidates);
        assert!(est.candidates.windows(2).all(|w| w[0].score >= w[1].score));
        assert!((0.0..=1.0).contains(&est.confidence));
        // The beat phase lands on a kick (for the break: step 0 or step 10 = half a beat later).
        let beat = 60.0 / bpm;
        let err = grid_error(est.beat_phase_seconds, 0.0, beat / 2.0);
        assert!(err.abs() < 0.02, "{bpm}: beat phase {}", est.beat_phase_seconds);
        assert!(est.beat_phase_seconds >= 0.0 && est.beat_phase_seconds < beat);
    }
}




#[test]
fn any_source_sample_rate_gives_the_same_frequency_and_phase() {
    // Includes rates with no small integer ratio to 22.05 kHz.
    let mut seen: Vec<(u32, f64, f64)> = Vec::new();
    for sr in [8_000u32, 11_025, 22_050, 32_000, 44_100, 44_101, 48_000, 96_000] {
        let result = analyse(&AudioBuffer::from_mono(sr, train(sr, 12.0, 3.0, 0.1, 60.0, 40.0)));
        let c = component_near(&result, "kick", 3.0, 0.01).unwrap_or_else(|| panic!("{sr}: {:?}", result.components));
        assert!(c.confidence >= 0.8, "{sr}: confidence {}", c.confidence);
        assert_eq!(result.analysis_sample_rate, 22_050);
        seen.push((sr, c.frequency_hz, c.phase_seconds));
    }
    for &(sr, f, phase) in &seen {
        assert!((f / 3.0 - 1.0).abs() < 0.001, "{sr}: {f} Hz");
        assert!((phase - seen[0].2).abs() < 0.003, "{sr}: phase {phase} vs {}", seen[0].2);
    }
}
