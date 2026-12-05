//! Adversarial review tests: edge cases and invariants that the demo tests
//! in `schedule.rs` do not exercise. Each test documents the defect it guards.

use rb_core::{
    AccentMode, Curve, EuclidParams, Keyframe, MorphSpec, NoteLength, Pattern, PatternKind, Ratio, RhythmSpec, Step, TrackId, TransitionConfig,
    VoiceConfig, VoiceEvents, VoiceId,
};
use rb_rhythm::PatternContext;
use rb_sequencer::{
    build_grid, check_continuity, counter_from_grid, schedule_voice, voice_from_grid, CounterScheduleRequest, Grid, GridRequest, VoiceClock,
    VoiceScheduleRequest,
};

const FB_170: f64 = 170.0 * 2.0 / 60.0;

fn beats(period: f64, offset: f64, until: f64) -> Vec<f64> {
    let mut v = Vec::new();
    let mut k = 0;
    while offset + k as f64 * period < until {
        v.push(offset + k as f64 * period);
        k += 1;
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

/// `(cycle, step)` identity of every event, in emission order.
fn ids(v: &VoiceEvents) -> Vec<(u32, u32)> {
    v.events.iter().map(|e| (e.cycle, e.step)).collect()
}

/// Distance from `t` to the nearest of the pulses `b0 + k / f`.
fn off_grid(t: f64, b0: f64, f: f64) -> f64 {
    let x = (t - b0) * f;
    (x - x.round()).abs() / f
}

fn counter_request(cfg: &VoiceConfig) -> CounterScheduleRequest {
    CounterScheduleRequest { config: cfg.clone(), ratio: Ratio::default(), rotation: 2, window: (8.0, 24.0), seed: 2, context: PatternContext::default() }
}

// ---------------------------------------------------------------------------
// End-phase correction
// ---------------------------------------------------------------------------

/// The correction must put the FINAL cycles on Track B's pulses. Aligning the
/// first pulse after the morph is not enough: it can belong to a cycle that
/// started before the morph ended and still carries an intermediate pattern
/// (K = 9), whose steps are not a whole number of pulses away from the next
/// cycle start.
#[test]
#[ignore = "open finding from the interrupted review: end-phase correction for arbitrary anchors; see docs/HANDOFF.md"]
fn end_correction_aligns_the_final_cycles_for_any_anchor() {
    let mut straddling_intermediate = 0;
    for step in 0..40 {
        let phase_offset = step as f64 / 40.0;
        for b0 in [0.011, 0.07, 0.123] {
            let mut req = demo_grid();
            req.config.phase_offset = phase_offset;
            req.config.auto_phase = false;
            req.end_phase_correction = true;
            req.align_end = beats(1.0 / FB_170, 19.0 + b0, 30.0);
            let plain = build_grid(&GridRequest { end_phase_correction: false, ..req.clone() }).unwrap();
            let grid = build_grid(&req).unwrap();
            let half_pulse = 0.5 / FB_170;
            assert!(grid.end_correction_seconds.abs() <= half_pulse + 1e-9, "offset {phase_offset}: delta {}", grid.end_correction_seconds);
            if plain.cycles.iter().any(|c| c.info.start < 20.0 && c.info.end() > 20.0 && c.info.pulses != 8) {
                straddling_intermediate += 1;
            }
            // Every pulse of every cycle that starts after the morph is on a B pulse.
            let mut checked = 0;
            for c in grid.cycles.iter().filter(|c| c.info.progress >= 1.0) {
                assert_eq!(c.info.pattern.ascii().to_lowercase(), "x.x.x.x.x.x.x.x.");
                for (i, s) in c.info.pattern.steps.iter().enumerate() {
                    if s.active {
                        let d = off_grid(c.step_times[i], 19.0 + b0, FB_170);
                        assert!(d < 1e-6, "phase_offset {phase_offset}, b0 {b0}: pulse at {} is {d} s off B's grid", c.step_times[i]);
                        checked += 1;
                    }
                }
            }
            assert!(checked >= 8, "phase_offset {phase_offset}: only {checked} pulses after the morph");
            // The warp never reorders or collapses steps and leaves the pre-morph part alone.
            for (a, b) in plain.cycles.iter().zip(&grid.cycles) {
                assert!(b.step_times.windows(2).all(|w| w[1] > w[0]));
                if a.info.end() <= 13.0 {
                    assert_eq!(a.step_times, b.step_times);
                }
            }
            for w in grid.cycles.windows(2) {
                assert_eq!(*w[0].step_times.last().unwrap(), w[1].step_times[0]);
            }
        }
    }
    // The sweep really covers the hard case.
    assert!(straddling_intermediate > 0, "no anchor produced an intermediate cycle across the morph end");
}

/// The warp is gentle: with the default 7 s morph no step spacing changes by
/// more than a few percent relative to the uncorrected grid.
#[test]
fn end_correction_is_a_small_smooth_warp() {
    for b0 in [0.0, 0.03, 0.06, 0.09, 0.12, 0.15] {
        let mut req = demo_grid();
        req.end_phase_correction = true;
        req.align_end = beats(1.0 / FB_170, 19.0 + b0, 30.0);
        let plain = build_grid(&GridRequest { end_phase_correction: false, ..req.clone() }).unwrap();
        let grid = build_grid(&req).unwrap();
        for (a, b) in plain.cycles.iter().zip(&grid.cycles) {
            for (wa, wb) in a.step_times.windows(2).zip(b.step_times.windows(2)) {
                let ratio = (wb[1] - wb[0]) / (wa[1] - wa[0]);
                assert!((ratio - 1.0).abs() < 0.025, "b0 {b0}: spacing ratio {ratio}");
            }
        }
    }
}

/// Unsorted, non-finite and far-away reference pulses never break the grid.
#[test]
fn end_correction_ignores_unusable_references() {
    let plain = build_grid(&demo_grid()).unwrap();
    // Far away: more than half a pulse from anything -> no correction.
    for align_end in [vec![0.0, 1.0, 2.0], vec![500.0], vec![f64::NAN, f64::INFINITY], vec![]] {
        let mut req = demo_grid();
        req.end_phase_correction = true;
        req.align_end = align_end;
        let grid = build_grid(&req).unwrap();
        assert_eq!(grid.end_correction_seconds, 0.0);
        assert_eq!(grid.cycles, plain.cycles);
    }
    // Unsorted input gives the same result as sorted input.
    let sorted = beats(1.0 / FB_170, 19.04, 30.0);
    let mut shuffled = sorted.clone();
    shuffled.reverse();
    shuffled.swap(3, 17);
    shuffled.push(f64::NAN);
    let mut a = demo_grid();
    a.end_phase_correction = true;
    a.align_end = sorted;
    let mut b = a.clone();
    b.align_end = shuffled;
    let (ga, gb) = (build_grid(&a).unwrap(), build_grid(&b).unwrap());
    assert!(ga.end_correction_seconds != 0.0);
    assert_eq!(ga.end_correction_seconds, gb.end_correction_seconds);
    assert_eq!(ga.cycles, gb.cycles);
    // A morph window too short to hide the shift: no correction, nothing reordered.
    let mut short = demo_grid();
    short.morph_window = (19.9, 20.0);
    short.end_phase_correction = true;
    short.align_end = beats(1.0 / FB_170, 19.0, 30.0);
    let g = build_grid(&short).unwrap();
    assert!(g.end_correction_seconds.abs() * 4.0 <= 0.1 + 1e-9);
    for c in &g.cycles {
        assert!(c.step_times.windows(2).all(|w| w[1] > w[0]));
    }
}

#[allow(dead_code)]
fn unused(_: &Grid, _: &VoiceClock, _: Curve, _: Keyframe, _: EuclidParams, _: NoteLength, _: Pattern, _: PatternKind, _: Step, _: TrackId, _: AccentMode) {}

// ---------------------------------------------------------------------------
// Timing variation and swing
// ---------------------------------------------------------------------------

/// Timing variation is a displacement only: for any seed the voice plays
/// exactly the same steps as without it. (The first pulse of a voice sits on
/// the window start; a negative offset must not delete it.)
#[test]
fn timing_variation_never_adds_or_removes_events() {
    let plain = schedule_voice(&demo_request()).unwrap();
    assert_eq!(plain.events[0].time, 8.0);
    for seed in 0..64 {
        let mut req = demo_request();
        req.seed = seed;
        req.grid.config.timing_variation_ms = 12.0;
        let v = schedule_voice(&req).unwrap();
        assert_eq!(ids(&v), ids(&plain), "seed {seed}");
        assert!(v.events.iter().all(|e| e.time >= 8.0 && e.time < 24.0), "seed {seed}: event outside the window");
        assert!(v.events.windows(2).all(|w| w[1].time > w[0].time), "seed {seed}: reordered");
        // Velocities (fades included) do not depend on the random offsets.
        let vel = |x: &VoiceEvents| x.events.iter().map(|e| e.velocity).collect::<Vec<_>>();
        assert_eq!(vel(&v), vel(&plain), "seed {seed}");
        check_continuity(&v).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    }
    // The same holds for a window that starts and ends in the middle of the grid.
    let grid = build_grid(&demo_grid()).unwrap();
    let cfg = demo_grid().config;
    let base = voice_from_grid(&grid, &cfg, VoiceId::Primary, (10.0, 22.0), 0).unwrap();
    for seed in 0..64 {
        let jittered = VoiceConfig { timing_variation_ms: 30.0, swing: 0.6, ..cfg.clone() };
        let swung = VoiceConfig { swing: 0.6, ..cfg.clone() };
        let a = voice_from_grid(&grid, &swung, VoiceId::Primary, (10.0, 22.0), seed).unwrap();
        let b = voice_from_grid(&grid, &jittered, VoiceId::Primary, (10.0, 22.0), seed).unwrap();
        assert_eq!(ids(&a), ids(&b), "seed {seed}");
        assert!(b.events.iter().all(|e| e.time >= 10.0 && e.time < 22.0));
        assert_eq!(a.events.len(), base.events.len());
    }
}

/// Extreme jitter together with full swing can never swap two steps, even
/// where the step spacing jumps at a cycle boundary (here K goes 3 -> 4 with
/// N = 4, so the spacing grows by a third from one cycle to the next).
#[test]
fn jitter_and_swing_never_reorder_across_spacing_changes() {
    let mut req = demo_request();
    req.grid.morph = MorphSpec::new(120.0, 120.0, 1.5, 2.0);
    req.grid.morph.min_steps = 4;
    req.grid.morph_window = (9.0, 20.0);
    req.grid.config.rotation = 1;
    req.grid.config.swing = 1.0;
    req.grid.config.fade_in = 0.0;
    req.grid.config.fade_out = 0.0;
    let plain = schedule_voice(&req).unwrap();
    let ks: Vec<u32> = plain.cycles.iter().map(|c| c.pulses).collect();
    assert!(ks.contains(&3) && ks.contains(&4), "{ks:?}");
    for seed in 0..400 {
        let mut j = req.clone();
        j.seed = seed;
        j.grid.config.timing_variation_ms = 5000.0;
        let v = schedule_voice(&j).unwrap();
        assert_eq!(ids(&v), ids(&plain), "seed {seed}: steps were reordered or lost");
        for w in v.events.windows(2) {
            assert!(w[1].time - w[0].time > 0.001, "seed {seed}: events at {} and {}", w[0].time, w[1].time);
        }
        check_continuity(&v).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    }
}

/// The same on a locked counter whose step count differs from the primary's.
#[test]
fn counter_jitter_and_swing_keep_step_order() {
    let grid = build_grid(&demo_grid()).unwrap();
    let cfg = TransitionConfig::default();
    let mut c = counter_request(&cfg.secondary);
    c.config.rhythm = RhythmSpec::EuclideanMorph { start: EuclidParams { pulses: 3, steps: 3, rotation: 0 }, end: EuclidParams { pulses: 13, steps: 13, rotation: 0 } };
    c.config.swing = 1.0;
    let plain = counter_from_grid(&grid, &c).unwrap();
    for seed in 0..200 {
        let mut j = c.clone();
        j.seed = seed;
        j.config.timing_variation_ms = 5000.0;
        let v = counter_from_grid(&grid, &j).unwrap();
        assert_eq!(ids(&v), ids(&plain), "seed {seed}");
        assert!(v.events.windows(2).all(|w| w[1].time > w[0].time), "seed {seed}");
    }
}

// ---------------------------------------------------------------------------
// check_continuity
// ---------------------------------------------------------------------------

/// A voice whose first cycle starts after its window (start alignment) with
/// timing variation is still valid: an early first pulse is not "outside the
/// cycles".
#[test]
fn continuity_check_accepts_jitter_before_the_first_cycle() {
    for seed in 0..40 {
        let mut req = demo_request();
        req.seed = seed;
        req.grid.align_start = beats(0.5, 0.2, 32.0);
        req.grid.config.timing_variation_ms = 20.0;
        req.grid.config.fade_in = 0.0;
        let v = schedule_voice(&req).unwrap();
        assert!((v.cycles[0].start - 8.2).abs() < 1e-9);
        check_continuity(&v).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    }
}

/// The check must notice what it exists for: a missing step at a pattern
/// boundary, a duplicated step, an event of a step that is not in the pattern.
#[test]
fn continuity_check_detects_missing_and_duplicated_steps() {
    let good = schedule_voice(&demo_request()).unwrap();
    check_continuity(&good).unwrap();

    // Remove the first event of an interior cycle (a "missing event at a pattern boundary").
    let boundary = good.cycles.iter().find(|c| c.pulses == 10).unwrap().index;
    let mut missing = good.clone();
    let pos = missing.events.iter().position(|e| e.cycle == boundary).unwrap();
    missing.events.remove(pos);
    assert!(check_continuity(&missing).is_err(), "a missing step went unnoticed");

    // Duplicate a step 3 ms later (a double trigger that is not within 1 ms).
    let mut doubled = good.clone();
    let mut copy = doubled.events[40];
    copy.time += 0.003;
    doubled.events.insert(41, copy);
    assert!(check_continuity(&doubled).is_err(), "a double trigger went unnoticed");

    // An event on a step that is silent in its cycle's pattern.
    let mut wrong = good.clone();
    let silent = wrong.cycles[1].pattern.steps.iter().position(|s| !s.active).unwrap() as u32;
    let i = wrong.events.iter().position(|e| e.cycle == 1).unwrap();
    wrong.events[i].step = silent;
    assert!(check_continuity(&wrong).is_err(), "an event on a silent step went unnoticed");

    // An event that claims a cycle that does not exist.
    let mut orphan = good.clone();
    orphan.events.last_mut().unwrap().cycle = 9_999;
    assert!(check_continuity(&orphan).is_err());

    // Clipping by the voice window (first and last cycles incomplete) is fine.
    let grid = build_grid(&demo_grid()).unwrap();
    let clipped = voice_from_grid(&grid, &demo_grid().config, VoiceId::Primary, (9.1, 21.3), 1).unwrap();
    check_continuity(&clipped).unwrap();
}

// ---------------------------------------------------------------------------
// Start alignment
// ---------------------------------------------------------------------------

#[test]
#[ignore = "open finding from the interrupted review: unsorted or NaN align_start; see docs/HANDOFF.md"]
fn start_alignment_edge_cases() {
    let start = |align: Vec<f64>| {
        let mut req = demo_grid();
        req.align_start = align;
        build_grid(&req).unwrap().cycles[0].info.start
    };
    // Unsorted references: the earliest one at or after the grid start wins.
    assert!((start(vec![20.0, 9.0, 8.3, f64::NAN, 8.7]) - 8.3).abs() < 1e-12);
    assert!((start(vec![8.7, 8.3]) - 8.3).abs() < 1e-12);
    // Everything before the window, or non-finite: no alignment.
    assert_eq!(start(vec![1.0, 2.0, 7.9]), 8.0);
    assert_eq!(start(vec![f64::NAN, f64::INFINITY, f64::NEG_INFINITY]), 8.0);
    // A reference a hair before the grid start counts as "at" it.
    assert_eq!(start(vec![8.0 - 1e-12]), 8.0);
    // Exactly one cycle away is still used; further is not.
    assert!((start(vec![10.0]) - 10.0).abs() < 1e-12);
    assert_eq!(start(vec![10.5]), 8.0);
}
