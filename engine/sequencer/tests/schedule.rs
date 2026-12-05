//! Scheduling tests: the brief's 120 → 170 BPM demonstration and the
//! continuity invariants (section 26 of the brief).

use rb_core::{
    AccentMode, Curve, Keyframe, MorphSpec, NoteLength, PitchSpec, Ratio, RbError, RhythmSpec, TrackId, TransitionConfig, VoiceConfig, VoiceEvents,
    VoiceId,
};
use rb_rhythm::PatternContext;
use rb_sequencer::{
    average_frequency, build_grid, check_continuity, component_click_events, counter_from_grid, morph_table, schedule_voice, voice_from_grid,
    CounterScheduleRequest, GridRequest, VoiceClock, VoiceScheduleRequest,
};

const FB_170: f64 = 170.0 * 2.0 / 60.0;

fn beats(period: f64, offset: f64, until: f64) -> Vec<f64> {
    let mut v = Vec::new();
    let mut t = offset;
    while t < until {
        v.push(t);
        t += period;
    }
    v
}

fn demo_grid() -> GridRequest {
    let cfg = TransitionConfig::default();
    GridRequest {
        voice: VoiceId::Primary,
        config: cfg.primary.clone(),
        morph: MorphSpec::new(120.0, 170.0, 6.0, FB_170),
        morph_window: (13.0, 20.0),
        grid_window: (8.0, 24.0),
        align_start: beats(0.5, 0.0, 32.0),
        align_end: Vec::new(),
        context: PatternContext::default(),
        end_phase_correction: false,
    }
}

fn demo_request() -> VoiceScheduleRequest {
    VoiceScheduleRequest { grid: demo_grid(), window: (8.0, 24.0), seed: 1 }
}

fn lower(v: &VoiceEvents, i: usize) -> String {
    v.cycles[i].pattern.ascii().to_lowercase()
}

#[test]
fn demo_120_to_170_morph() {
    let v = schedule_voice(&demo_request()).unwrap();
    check_continuity(&v).unwrap();

    // Outgoing end: E(12,16) over a 2 s virtual bar of 120 BPM = 6 Hz.
    assert_eq!(v.cycles[0].start, 8.0);
    assert_eq!(lower(&v, 0), "x.xxx.xxx.xxx.xx");
    assert_eq!((v.cycles[0].pulses, v.cycles[0].steps), (12, 16));
    assert!((v.cycles[0].duration - 2.0).abs() < 1e-9);
    assert!((v.cycles[1].start - 10.0).abs() < 1e-9);
    assert!((v.cycles[1].duration - 2.0).abs() < 1e-9);
    // The third cycle starts before the morph (still 12 pulses) but the
    // frequency starts falling inside it, so it lasts a little longer.
    assert_eq!(v.cycles[2].pulses, 12);
    assert!(v.cycles[2].duration > 2.0 && v.cycles[2].duration < 2.05);
    assert!((average_frequency(&v, 8.0, 12.0) - 6.0).abs() < 1e-9);

    // The pulse count falls monotonically from 12 to 8 and N stays 16.
    let ks: Vec<u32> = v.cycles.iter().map(|c| c.pulses).collect();
    assert!(ks.windows(2).all(|w| w[1] <= w[0]), "{ks:?}");
    assert_eq!((ks[0], *ks.last().unwrap()), (12, 8));
    assert!(v.cycles.iter().all(|c| c.steps == 16));
    for k in [11, 10, 9] {
        assert!(ks.contains(&k), "K = {k} missing from {ks:?}");
    }

    // Incoming end: E(8,16) = straight eighths of 170 BPM = 5.667 Hz.
    let after: Vec<_> = v.cycles.iter().filter(|c| c.start >= 20.0).collect();
    assert!(!after.is_empty());
    for c in &after {
        assert_eq!(c.pattern.ascii().to_lowercase(), "x.x.x.x.x.x.x.x.");
        assert!((c.duration - 8.0 / FB_170).abs() < 1e-6, "duration {}", c.duration);
        assert!((c.frequency_hz - FB_170).abs() < 1e-9);
        assert!((c.virtual_bpm - 170.0).abs() < 1e-9);
    }
    let c = after[0];
    assert!((average_frequency(&v, c.start, c.start + c.duration) - FB_170).abs() < 1e-6);

    // Every cycle realises its intended average frequency: K pulses in K/f̄.
    for c in &v.cycles {
        let inside = v.events.iter().filter(|e| e.cycle == c.index).count() as u32;
        if c.start >= 8.0 && c.end() <= 24.0 {
            assert_eq!(inside, c.pulses, "cycle {}", c.index);
        }
    }
}

#[test]
fn phase_is_continuous_across_pattern_changes() {
    let grid = build_grid(&demo_grid()).unwrap();
    // The master phase at each cycle start equals the accumulated pulses.
    let mut expected = grid.cycles[0].info.phase_start;
    for c in &grid.cycles {
        assert!((c.info.phase_start - expected).abs() < 1e-9);
        assert!((grid.clock.phase_at(c.info.start) - expected).abs() < 1e-6);
        expected += c.info.pulses as f64;
        // Step times are strictly increasing and end at the next cycle start.
        assert!(c.step_times.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(c.step_times.len(), c.info.steps as usize + 1);
        assert!((c.step_times[0] - c.info.start).abs() < 1e-12);
    }
    for w in grid.cycles.windows(2) {
        assert_eq!(*w[0].step_times.last().unwrap(), w[1].step_times[0]);
    }
}

#[test]
fn every_curve_keeps_continuity() {
    let curves = [
        Curve::Linear,
        Curve::Smoothstep,
        Curve::Exponential { exponent: 2.5 },
        Curve::Stepped { stages: 5 },
        Curve::Keyframes { points: vec![Keyframe { t: 0.2, value: 0.7 }, Keyframe { t: 0.6, value: 0.75 }] },
    ];
    for curve in curves {
        let mut req = demo_request();
        req.grid.morph = req.grid.morph.with_curve(curve.clone());
        let v = schedule_voice(&req).unwrap();
        check_continuity(&v).unwrap_or_else(|e| panic!("{curve:?}: {e}"));
        assert_eq!(v.cycles.last().unwrap().pulses, 8, "{curve:?}");
        assert_eq!(v.cycles[0].pulses, 12, "{curve:?}");
    }
}

#[test]
fn changing_either_bpm_changes_the_bridge() {
    let mut req = demo_request();
    req.grid.morph = MorphSpec::new(120.0, 180.0, 6.0, 6.0);
    let v = schedule_voice(&req).unwrap();
    check_continuity(&v).unwrap();
    let last = v.cycles.iter().rev().find(|c| c.start >= 20.0).unwrap();
    assert_eq!((last.pulses, last.steps), (8, 16));
    assert!((last.duration - 8.0 / 6.0).abs() < 1e-6);
    assert!((last.frequency_hz - 6.0).abs() < 1e-12);

    let mut req = demo_request();
    req.grid.morph = MorphSpec::new(100.0, 170.0, 5.0, FB_170);
    let v = schedule_voice(&req).unwrap();
    assert_eq!(v.cycles[0].pulses, 12); // 5 Hz * 240 / 100
    assert!((v.cycles[0].duration - 2.4).abs() < 1e-9);
}

#[test]
fn deterministic_and_seeded_variation() {
    let a = schedule_voice(&demo_request()).unwrap();
    let b = schedule_voice(&demo_request()).unwrap();
    assert_eq!(a, b);

    let mut jitter = demo_request();
    jitter.grid.config.timing_variation_ms = 5.0;
    let j1 = schedule_voice(&jitter).unwrap();
    let j2 = schedule_voice(&jitter).unwrap();
    assert_eq!(j1, j2);
    assert_ne!(j1.events, a.events);
    check_continuity(&j1).unwrap();
    assert_eq!(j1.events.len(), a.events.len());
    let max_shift = j1.events.iter().zip(&a.events).map(|(x, y)| (x.time - y.time).abs()).fold(0.0, f64::max);
    assert!(max_shift > 0.0005 && max_shift < 0.06, "{max_shift}");
    jitter.seed = 2;
    let j3 = schedule_voice(&jitter).unwrap();
    assert_ne!(j1.events, j3.events);
}

#[test]
fn start_alignment_and_phase_offset() {
    let mut req = demo_request();
    req.grid.align_start = beats(0.5, 0.2, 32.0);
    let v = schedule_voice(&req).unwrap();
    assert!((v.cycles[0].start - 8.2).abs() < 1e-9);
    assert!((v.events[0].time - 8.2).abs() < 1e-9);

    req.grid.config.auto_phase = false;
    assert_eq!(schedule_voice(&req).unwrap().cycles[0].start, 8.0);

    let mut req = demo_request();
    req.grid.align_start = vec![20.0]; // further than one cycle away: ignored
    assert_eq!(schedule_voice(&req).unwrap().cycles[0].start, 8.0);
    req.grid.align_start.clear();
    assert_eq!(schedule_voice(&req).unwrap().cycles[0].start, 8.0);

    let mut req = demo_request();
    req.grid.config.phase_offset = 0.25;
    assert!((schedule_voice(&req).unwrap().cycles[0].start - 8.5).abs() < 1e-9);
}

#[test]
fn locked_counter_shares_the_grid() {
    let cfg = TransitionConfig::default();
    let grid = build_grid(&demo_grid()).unwrap();
    let primary = voice_from_grid(&grid, &cfg.primary, VoiceId::Primary, (8.0, 24.0), 1).unwrap();
    let req = CounterScheduleRequest {
        config: cfg.secondary.clone(),
        ratio: Ratio::default(),
        rotation: 2,
        window: (11.0, 23.5),
        seed: 2,
        context: PatternContext::default(),
    };
    let counter = counter_from_grid(&grid, &req).unwrap();
    check_continuity(&counter).unwrap();
    assert_eq!(counter.voice, VoiceId::Secondary);
    assert_eq!(counter.cycles.len(), primary.cycles.len());
    for (p, c) in primary.cycles.iter().zip(&counter.cycles) {
        assert_eq!(p.start, c.start);
        assert_eq!(p.duration, c.duration);
        assert_eq!(p.steps, c.steps);
        assert_eq!(c.pulses, ((p.pulses as f64 * 2.0 / 3.0).round() as u32).max(1));
        assert_eq!(c.voice, VoiceId::Secondary);
    }
    // K1 = 12 gives exactly 2:3; the middle of the morph only approximately.
    assert_eq!(counter.cycles[0].pulses, 8);
    assert!(counter.cycles.iter().any(|c| c.pulses == 7));
    // Every counter event sits exactly on one of the primary's step times.
    for e in &counter.events {
        assert!(e.time >= 11.0 && e.time < 23.5);
        let gc = &grid.cycles[e.cycle as usize];
        assert!(gc.step_times.iter().any(|t| (t - e.time).abs() < 1e-9), "event at {} off the grid", e.time);
    }
    assert!(!counter.events.is_empty());
    // A different ratio changes the pulse counts.
    let half = counter_from_grid(&grid, &CounterScheduleRequest { ratio: Ratio::new(1, 2), ..req.clone() }).unwrap();
    assert_eq!(half.cycles[0].pulses, 6);
    // A non-Euclidean counter spec still stays inside the shared cycles.
    let mut straight = req.clone();
    straight.config.rhythm = RhythmSpec::Straight;
    let s = counter_from_grid(&grid, &straight).unwrap();
    check_continuity(&s).unwrap();
    assert_eq!((s.cycles[0].pulses, s.cycles[0].steps), (8, 8));
    assert_eq!(s.cycles[0].start, primary.cycles[0].start);
}

#[test]
fn rhythm_types() {
    // Straight: N = K, evenly spaced at the component frequency.
    let mut req = demo_request();
    req.grid.config.rhythm = RhythmSpec::Straight;
    let v = schedule_voice(&req).unwrap();
    check_continuity(&v).unwrap();
    assert!(v.cycles.iter().all(|c| c.steps == c.pulses));
    let first: Vec<f64> = v.events.iter().take(6).map(|e| e.time).collect();
    assert!(first.windows(2).all(|w| (w[1] - w[0] - 1.0 / 6.0).abs() < 1e-9));

    // Subdivision 3 follows the virtual BPM: triplets of 120, then of 170.
    let mut req = demo_request();
    req.grid.config.rhythm = RhythmSpec::Subdivision { per_beat: 3 };
    let v = schedule_voice(&req).unwrap();
    check_continuity(&v).unwrap();
    assert!((v.cycles[0].duration - 2.0).abs() < 1e-9);
    let last = v.cycles.iter().rev().find(|c| c.start >= 20.0).unwrap();
    assert!((last.frequency_hz - 8.5).abs() < 1e-9);
    assert!((last.duration - 12.0 / 8.5).abs() < 1e-9);

    // Fixed Euclidean keeps its pattern while the cycle follows the frequency.
    let mut req = demo_request();
    req.grid.config.rhythm = RhythmSpec::FixedEuclidean { pulses: 5, steps: 8, rotation: 0 };
    let v = schedule_voice(&req).unwrap();
    check_continuity(&v).unwrap();
    assert!(v.cycles.iter().all(|c| c.pattern.ascii().to_lowercase() == "x.xx.xx."));
    assert!((v.cycles[0].duration - 5.0 / 6.0).abs() < 1e-9);

    // Polymetric: 5 pulses over 3 virtual beats.
    let mut req = demo_request();
    req.grid.config.rhythm = RhythmSpec::Polymetric { pulses: 5, steps: 10, beats: 3.0 };
    let v = schedule_voice(&req).unwrap();
    check_continuity(&v).unwrap();
    assert!((v.cycles[0].duration - 1.5).abs() < 1e-9);
}

#[test]
fn swing_velocity_accents_and_fades() {
    let mut req = demo_request();
    req.grid.config.rhythm = RhythmSpec::FixedEuclidean { pulses: 16, steps: 16, rotation: 0 };
    req.grid.config.swing = 1.0;
    req.grid.config.accent_mode = AccentMode::CycleStart;
    req.grid.config.note_length = NoteLength::Seconds { value: 0.02 };
    let v = schedule_voice(&req).unwrap();
    check_continuity(&v).unwrap();
    // 16 pulses at 6 Hz: steps are 1/6 s apart; odd steps are delayed by half a step.
    let step = 1.0 / 6.0;
    assert!((v.events[0].time - 8.0).abs() < 1e-9);
    assert!((v.events[1].time - (8.0 + step * 1.5)).abs() < 1e-9);
    assert!((v.events[2].time - (8.0 + step * 2.0)).abs() < 1e-9);
    assert!(v.events.iter().all(|e| (e.duration - 0.02).abs() < 1e-12));

    // Fade-in: the first note is nearly silent, half way through it is about half.
    assert_eq!(v.events[0].velocity, 1);
    let mid = v.events.iter().find(|e| e.time >= 8.25).unwrap();
    assert!(mid.velocity > 40 && mid.velocity < 80, "{}", mid.velocity);
    // Steady state: plain steps at the base velocity, the cycle start accented.
    let plain = v.events.iter().find(|e| e.time > 10.2 && e.time < 12.0 && !e.accent).unwrap();
    assert_eq!(plain.velocity, 100);
    let accent = v.events.iter().find(|e| e.time > 10.0 && e.accent).unwrap();
    assert_eq!(accent.velocity, 116); // 100 + 0.6 * 27
    // Fade-out over the last 3 s.
    let late = v.events.iter().rev().find(|e| !e.accent).unwrap();
    assert!(late.velocity < 20);
    assert!(v.events.iter().all(|e| (1..=127).contains(&e.velocity)));
}

#[test]
fn pitch_sequences_and_note_lengths() {
    let mut req = demo_request();
    req.grid.config.pitch = PitchSpec::Arpeggio { root: 57, scale: "minor".into(), octaves: 1, pattern: rb_core::ArpPattern::Up };
    let v = schedule_voice(&req).unwrap();
    let notes: Vec<u8> = v.events.iter().take(8).map(|e| e.note).collect();
    assert_eq!(notes, vec![57, 59, 60, 62, 64, 65, 67, 57]);
    // Fractional note length is half a step of E(12,16) at 6 Hz: 62.5 ms.
    assert!((v.events[0].duration - 0.0625).abs() < 1e-9);
    req.grid.config.pitch = PitchSpec::Percussion { note: 42 };
    assert!(schedule_voice(&req).unwrap().events.iter().all(|e| e.note == 42));
}

#[test]
fn end_phase_correction_lands_on_track_b() {
    let plain = build_grid(&demo_grid()).unwrap();
    let natural = plain
        .cycles
        .iter()
        .find_map(|c| c.info.pattern.steps.iter().enumerate().find(|(i, s)| s.active && c.step_times[*i] >= 20.0).map(|(i, _)| c.step_times[i]))
        .unwrap();
    for offset in [0.03, -0.05, 0.08] {
        let mut req = demo_grid();
        req.end_phase_correction = true;
        req.align_end = (-10..60).map(|k| natural + offset + k as f64 / FB_170).collect();
        let grid = build_grid(&req).unwrap();
        assert!((grid.end_correction_seconds - offset).abs() < 1e-9, "offset {offset}");
        let v = voice_from_grid(&grid, &req.config, VoiceId::Primary, (8.0, 24.0), 1).unwrap();
        check_continuity(&v).unwrap();
        // Every pulse after the morph now sits on a Track B pulse.
        for e in v.events.iter().filter(|e| e.time >= 20.0 + offset.abs() + 0.01) {
            let d = req.align_end.iter().map(|p| (p - e.time).abs()).fold(f64::MAX, f64::min);
            assert!(d < 1e-6, "event at {} is {} s from a B pulse", e.time, d);
        }
        // Nothing before the morph moved.
        for (a, b) in plain.cycles.iter().zip(&grid.cycles) {
            if a.info.end() <= 13.0 {
                assert_eq!(a.step_times, b.step_times);
            }
        }
        // The warp is smooth: step spacing changes by well under a step.
        for c in &grid.cycles {
            assert!(c.step_times.windows(2).all(|w| w[1] > w[0]));
        }
    }
    // Already aligned: no correction.
    let mut req = demo_grid();
    req.end_phase_correction = true;
    req.align_end = (-10..60).map(|k| natural + k as f64 / FB_170).collect();
    assert_eq!(build_grid(&req).unwrap().end_correction_seconds, 0.0);
}

#[test]
fn grid_window_can_exceed_the_voice_window() {
    // The grid spans both voices; the primary only plays inside its own window.
    let mut g = demo_grid();
    g.grid_window = (8.0, 28.0);
    let grid = build_grid(&g).unwrap();
    let v = voice_from_grid(&grid, &g.config, VoiceId::Primary, (10.0, 20.0), 1).unwrap();
    assert!(v.events.iter().all(|e| e.time >= 10.0 && e.time < 20.0));
    assert!(v.cycles.last().unwrap().end() >= 28.0);
    check_continuity(&v).unwrap();
}

#[test]
fn degenerate_inputs_never_panic() {
    // Zero-length window: nothing scheduled.
    let mut req = demo_request();
    req.grid.grid_window = (8.0, 8.0);
    req.window = (8.0, 8.0);
    let v = schedule_voice(&req).unwrap();
    assert!(v.events.is_empty() && v.cycles.is_empty());
    check_continuity(&v).unwrap();

    // Window that ends before it starts.
    let mut req = demo_request();
    req.grid.grid_window = (9.0, 8.0);
    assert!(matches!(schedule_voice(&req), Err(RbError::InvalidParameter(_))));

    // No morph at all (same tempo and frequency).
    let mut req = demo_request();
    req.grid.morph = MorphSpec::new(120.0, 120.0, 6.0, 6.0);
    let v = schedule_voice(&req).unwrap();
    check_continuity(&v).unwrap();
    assert!(v.cycles.iter().all(|c| c.pulses == 12 && (c.duration - 2.0).abs() < 1e-9));

    // Zero-length morph window: instant switch.
    let mut req = demo_request();
    req.grid.morph_window = (16.0, 16.0);
    let v = schedule_voice(&req).unwrap();
    check_continuity(&v).unwrap();
    assert_eq!(v.cycles.last().unwrap().pulses, 8);

    // Invalid numbers are rejected, not propagated.
    for bad in [f64::NAN, 0.0, -1.0, f64::INFINITY] {
        let mut req = demo_request();
        req.grid.morph.freq_b = bad;
        assert!(schedule_voice(&req).is_err(), "freq_b = {bad}");
        let mut req = demo_request();
        req.grid.morph.bpm_a = bad;
        assert!(schedule_voice(&req).is_err(), "bpm_a = {bad}");
    }

    // Overrides beyond the step count are clamped.
    let mut req = demo_request();
    req.grid.config.pulses_override = Some(99);
    let v = schedule_voice(&req).unwrap();
    assert!(v.cycles.iter().all(|c| c.pulses == c.steps));
    check_continuity(&v).unwrap();

    // A custom pattern with no active steps is silent but keeps its cycles.
    let mut req = demo_request();
    req.grid.config.rhythm = RhythmSpec::Custom;
    req.grid.config.custom_pattern = Some(rb_core::Pattern::empty(16));
    let v = schedule_voice(&req).unwrap();
    assert!(v.events.is_empty() && !v.cycles.is_empty());
    check_continuity(&v).unwrap();

    // Extracted without a source pattern is a clear error.
    let mut req = demo_request();
    req.grid.config.rhythm = RhythmSpec::Extracted { track: TrackId::A, steps: 16 };
    assert!(matches!(schedule_voice(&req), Err(RbError::NotFound(_))));

    // A disabled voice has cycles for display but no events.
    let mut req = demo_request();
    req.grid.config.enabled = false;
    let v = schedule_voice(&req).unwrap();
    assert!(v.events.is_empty() && !v.cycles.is_empty());

    // Very high rhythmic frequency: K exceeds 16 and N grows with it.
    let mut req = demo_request();
    req.grid.morph = MorphSpec::new(120.0, 120.0, 12.0, 12.0);
    let v = schedule_voice(&req).unwrap();
    assert_eq!((v.cycles[0].pulses, v.cycles[0].steps), (24, 24));
    check_continuity(&v).unwrap();
}

#[test]
fn clicks_and_morph_table() {
    let clicks = component_click_events(&[3.0, 1.0, f64::NAN, 2.0, 9.0], (1.5, 5.0), VoiceId::SourceA, 37, 90);
    assert_eq!(clicks.iter().map(|e| e.time).collect::<Vec<_>>(), vec![2.0, 3.0]);
    assert!(clicks.iter().all(|e| e.voice == VoiceId::SourceA && e.note == 37 && e.velocity == 90));

    let clock = VoiceClock::new(&MorphSpec::new(120.0, 170.0, 6.0, FB_170), (13.0, 20.0));
    let table = morph_table(&clock, 0.0, 32.0, 0.05);
    assert_eq!(table.len(), 641);
    assert_eq!((table[0].pulses, table[0].steps), (12, 16));
    assert_eq!(table.last().unwrap().pulses, 8);
    assert!((table.last().unwrap().time - 32.0).abs() < 1e-9);
    assert!(table.windows(2).all(|w| w[1].phase > w[0].phase && w[1].progress >= w[0].progress));
    assert!(morph_table(&clock, 0.0, 32.0, 0.0).is_empty());
    assert!(morph_table(&clock, 5.0, 1.0, 0.1).is_empty());
}

#[test]
fn scheduling_is_fast() {
    let start = std::time::Instant::now();
    for _ in 0..20 {
        let _ = schedule_voice(&demo_request()).unwrap();
    }
    let per_run = start.elapsed().as_secs_f64() / 20.0;
    assert!(per_run < 0.1, "scheduling the 16 s demo took {per_run} s");
}

#[test]
fn voice_config_is_validated() {
    let mut req = demo_request();
    req.grid.config = VoiceConfig { swing: 2.0, ..VoiceConfig::primary_default() };
    assert!(schedule_voice(&req).is_err());
}
