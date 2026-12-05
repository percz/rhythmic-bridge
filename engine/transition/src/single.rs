//! The single continuous Euclidean bridge (the default algorithm).
//!
//! The relationship: Track A's selected rate `FA`, Track B's selected rate
//! divided by the incoming divider `FB`, and `FB / FA ≈ k / n0`. One cycle
//! lasts `n0 / FA` seconds and holds `k` pulses, so the average rate is `FB`.
//! The bridge plays E(k, N) with `N = max(k, n0 + grid_offset)` steps across
//! that same cycle: the cycle and the average rate are unchanged, but the step
//! interval `cycle / N` no longer matches Track A's grid, which gives the
//! bridge its own identity. Nothing about the pattern changes during the
//! transition, and it never restarts.
//!
//! 120 → 170 BPM, triplets in A, eighths in B, divider 2: FA = 6 Hz,
//! FB = 2.833 Hz, k/n0 = 17/36, grid offset 5 → E(17,41), 6 s cycle,
//! 146.3 ms steps, 2.833 Hz on average.
//!
//! An exact average rate does not mean every bridge note meets a Track B
//! note: only the long-term rates agree; individual onsets fall between.

use crate::mapping::{grid, resolve_source};
use crate::nudges::plan_nudges;
use rb_core::{
    best_subdivision, AnalysisResult, BridgeMetrics, Curve, Marker, MorphSpec, NoteEvent, NoteLength, PitchSpec, RatioApprox, RbError, RbResult, RhythmSpec,
    SingleBridgeSummary, TransitionConfig, TransitionPlan, VoiceConfig, VoiceEvents, VoiceId,
};
use rb_rhythm::PatternContext;
use rb_sequencer::{build_grid, morph_table, voice_from_grid, GridRequest};
use std::f64::consts::{FRAC_PI_2, PI};

const MAX_STEPS: u32 = rb_rhythm::MAX_STEPS;

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Best approximations `k / n` of `ratio` with `n ≤ max_steps` and
/// `k ≤ MAX_STEPS`, in increasing step count: each is closer than every
/// shorter one. Ratios above 1 (Track B's reference faster than Track A's
/// grid) are allowed: the bridge grid is widened so `k ≤ steps` still holds.
pub fn rational_approximations(ratio: f64, max_steps: u32) -> Vec<RatioApprox> {
    let mut out = Vec::new();
    if !(ratio > 0.0 && ratio.is_finite()) {
        return out;
    }
    let mut best = f64::INFINITY;
    for n in 1..=max_steps.clamp(1, MAX_STEPS) {
        let k = (ratio * n as f64).round();
        if k < 1.0 || k > MAX_STEPS as f64 {
            continue;
        }
        let k = k as u32;
        if gcd(k as u64, n as u64) != 1 {
            continue;
        }
        let error = (k as f64 / n as f64 - ratio).abs() / ratio;
        if error < best - 1e-12 {
            best = error;
            out.push(RatioApprox { pulses: k, steps: n, error });
        }
    }
    out
}

/// The exact relationship for integer BPMs:
/// `k / n0 = (BPM_B · S_B) / (BPM_A · S_A · divider)` reduced by their GCD.
/// `None` for non-integer BPMs or when `k` exceeds the largest pattern.
pub fn exact_bpm_ratio(bpm_a: f64, sub_a: u32, bpm_b: f64, sub_b: u32, divider: u32) -> Option<(u32, u32)> {
    let int = |x: f64| (x.is_finite() && x > 0.0 && (x - x.round()).abs() < 1e-9).then(|| x.round() as u64);
    let (a, b) = (int(bpm_a)?, int(bpm_b)?);
    let num = b * sub_b as u64;
    let den = a * sub_a as u64 * divider.max(1) as u64;
    if num == 0 || den == 0 {
        return None;
    }
    let g = gcd(num, den);
    let (k, n) = (num / g, den / g);
    (k <= MAX_STEPS as u64 && n <= u32::MAX as u64).then_some((k as u32, n as u32))
}

/// Compute the bridge pattern. `fa_component` / `fb_component` are the
/// selected detected rates (Hz) when the artist chose components; otherwise
/// the BPM subdivisions are used. Timing origins are filled in by `compose_single`.
pub fn single_bridge(config: &TransitionConfig, fa_component: Option<f64>, fb_component: Option<f64>) -> RbResult<SingleBridgeSummary> {
    let s = &config.single;
    if s.subdivision_a == 0 || s.incoming_divider == 0 {
        return Err(RbError::invalid("subdivision_a and incoming_divider must be at least 1"));
    }
    if !(2..=MAX_STEPS).contains(&s.max_steps) {
        return Err(RbError::invalid(format!("max_steps must be between 2 and {MAX_STEPS}")));
    }
    let (fa, sub_a) = match fa_component {
        Some(f) => (f, None),
        None => (config.bpm_a * s.subdivision_a as f64 / 60.0, Some(s.subdivision_a)),
    };
    if !(fa > 0.0 && fa.is_finite()) {
        return Err(RbError::invalid("Track A's reference rate must be positive"));
    }
    let (fb_raw, sub_b) = match (fb_component, s.subdivision_b) {
        (Some(f), _) => (f, None),
        (None, Some(sb)) if sb > 0 => (config.bpm_b * sb as f64 / 60.0, Some(sb)),
        _ => {
            let m = best_subdivision(config.bpm_b, fa, &s.subdivisions_b).ok_or_else(|| RbError::invalid("no Track B subdivisions to choose from"))?;
            (m.frequency_hz, Some(m.subdivision))
        }
    };
    let divider = s.incoming_divider;
    let fb = fb_raw / divider as f64;
    let ratio = fb / fa;
    if !(ratio > 0.0 && ratio.is_finite()) {
        return Err(RbError::invalid("Track B's reference rate must be positive"));
    }
    let approximations = rational_approximations(ratio, s.max_steps);
    // The relationship k / n0.
    let exact = sub_a.zip(sub_b).and_then(|(sa, sb)| exact_bpm_ratio(config.bpm_a, sa, config.bpm_b, sb, divider)).filter(|(_, n)| *n <= s.max_steps);
    let (k_rel, n_rel, is_exact) = match exact {
        Some((k, n)) => (k, n, true),
        None => {
            let pick = approximations
                .iter()
                .find(|a| a.error < 1e-3)
                .or(approximations.last())
                .ok_or_else(|| RbError::invalid("no bridge relationship fits; increase max_steps"))?;
            (pick.pulses, pick.steps, pick.error < 1e-12)
        }
    };
    let pulses = s.pulses.unwrap_or(k_rel);
    let base_steps = s.base_steps.unwrap_or(n_rel);
    if pulses == 0 || pulses > MAX_STEPS || base_steps == 0 {
        return Err(RbError::invalid(format!("the bridge needs 1 to {MAX_STEPS} pulses and at least one base step")));
    }
    let steps = match s.steps {
        Some(n) => n,
        None => (base_steps as i64 + s.grid_offset as i64).max(pulses as i64).max(1) as u32,
    };
    if steps < pulses || steps > MAX_STEPS {
        return Err(RbError::invalid(format!("the bridge needs pulses ≤ steps ≤ {MAX_STEPS} (got {pulses} pulses, {steps} steps)")));
    }
    let cycle = match s.cycle_seconds {
        Some(c) if c.is_finite() && c > 0.0 => c,
        Some(_) => return Err(RbError::invalid("cycle_seconds must be positive")),
        None => base_steps as f64 / fa,
    };
    let bridge_hz = pulses as f64 / cycle;
    let error = (bridge_hz - fb).abs() / fb;
    let exact = is_exact && s.pulses.is_none() && s.base_steps.is_none() && s.cycle_seconds.is_none();
    let from = |sub: Option<u32>, bpm: f64| match sub {
        Some(x) => format!("{x} per beat at {bpm:.1} BPM"),
        None => "the selected component".to_string(),
    };
    let explanation = format!(
        "Track A's reference is {fa:.3} Hz ({}); Track B's is {fb_raw:.3} Hz ({}) ÷ {divider} = {fb:.3} Hz. \
         FB / FA ≈ {pulses}/{base_steps}, so {pulses} pulses every {cycle:.3} s. The bridge plays E({pulses},{steps}): \
         {:.1} ms steps on its own grid (Track A's grid is {:.1} ms), averaging {bridge_hz:.3} Hz{}. \
         The average rate matches Track B's reference; individual notes do not all coincide with it.",
        from(sub_a, config.bpm_a),
        from(sub_b, config.bpm_b),
        cycle / steps as f64 * 1000.0,
        1000.0 / fa,
        if error < 1e-9 { String::new() } else { format!(" ({:.2} % from Track B's reference)", error * 100.0) }
    );
    Ok(SingleBridgeSummary {
        freq_a: fa,
        freq_b_raw: fb_raw,
        freq_b: fb,
        subdivision_a: sub_a,
        subdivision_b: sub_b,
        incoming_divider: divider,
        pulses,
        steps,
        rotation: s.rotation,
        cycle_seconds: cycle,
        bridge_hz,
        error,
        exact,
        base_steps,
        grid_offset: steps as i32 - base_steps as i32,
        step_seconds: cycle / steps as f64,
        cycle_origin: 0.0,
        phase_seconds: s.phase_seconds,
        clock_a_origin: 0.0,
        clock_b_origin: 0.0,
        approximations,
        explanation,
    })
}

/// Distance (s) from `t` to the nearest tick of the clock `origin + k / freq`.
pub fn clock_distance(t: f64, origin: f64, freq: f64) -> f64 {
    let phase = (t - origin) * freq;
    (phase - phase.round()).abs() / freq
}

/// Gating tolerance (s) at normalised progress `p`:
/// `max − (max − min) · sin(p · π)`.
pub fn gating_tolerance(min_ms: f64, max_ms: f64, p: f64) -> f64 {
    (max_ms - (max_ms - min_ms) * (p.clamp(0.0, 1.0) * PI).sin()) / 1000.0
}

/// Scale a note's velocity so that its rendered amplitude (∝ velocity^1.5)
/// changes by `gain`.
fn scale_velocity(e: &mut NoteEvent, gain: f64) {
    let g = gain.clamp(0.0, 1.0).powf(2.0 / 3.0);
    e.velocity = ((e.velocity as f64 * g).round() as u8).max(1);
}

/// Reference notes on the clock `ticks` inside `window`, using the voice's
/// pitch, velocity and note length.
fn reference_events(voice: VoiceId, cfg: &VoiceConfig, ticks: &[f64], window: (f64, f64), period: f64) -> VoiceEvents {
    let mut v = VoiceEvents::new(voice);
    if !cfg.enabled || cfg.mute {
        return v;
    }
    let note = match &cfg.pitch {
        PitchSpec::Fixed { note } | PitchSpec::Percussion { note } => *note,
        PitchSpec::Arpeggio { root, .. } => *root,
    };
    let duration = match cfg.note_length {
        NoteLength::Fraction { value } => value.clamp(0.01, 1.0) * period,
        NoteLength::Seconds { value } => value,
    }
    .max(0.005);
    for (i, &t) in ticks.iter().filter(|t| **t >= window.0 - 1e-9 && **t < window.1).enumerate() {
        v.events.push(NoteEvent { voice, time: t, duration, note, velocity: cfg.velocity.clamp(1, 127), accent: false, cycle: 0, step: i as u32 });
    }
    v
}

/// Compose a plan with the single continuous Euclidean bridge.
pub fn compose_single(
    config: &TransitionConfig,
    a: Option<&AnalysisResult>,
    b: Option<&AnalysisResult>,
    track_a_len: Option<f64>,
    track_b_len: Option<f64>,
) -> RbResult<TransitionPlan> {
    config.validate()?;
    let tl = &config.timeline;
    let total = tl.total_duration();
    let s = &config.single;
    let src = resolve_source(config, &config.primary, a, b, track_a_len, track_b_len)?;
    let chosen = |comp: &Option<String>, f: Option<f64>| s.use_components && (comp.is_some() || f.is_some());
    let fa_comp = chosen(&config.primary.source.component_a, config.primary.source.frequency_a).then_some(src.freq_a);
    let fb_comp = chosen(&config.primary.source.component_b, config.primary.source.frequency_b).then_some(src.freq_b);
    let mut summary = single_bridge(config, fa_comp, fb_comp)?;
    let (fa, fb) = (summary.freq_a, summary.freq_b);
    let launch = tl.b_launch_abs();

    // Reference clocks. A: the component's pulses, or FA anchored on Track A's beats.
    let a_ticks = if fa_comp.is_some() {
        src.pulse_times_a.clone()
    } else {
        let anchor = src.beat_times_a.first().copied().unwrap_or(tl.transition_start());
        grid(anchor, fa, -1.0 / fa, total + 1.0)
    };
    // B: Track B's selected rhythm, every `divider`-th pulse counted from its launch.
    let b_raw = if fb_comp.is_some() {
        src.pulse_times_b.clone()
    } else {
        let phase = b.and_then(|r| r.bpm.as_ref()).map(|e| tl.b_to_timeline(b.map(|r| r.region.start).unwrap_or(0.0) + e.beat_phase_seconds));
        grid(phase.unwrap_or(launch), summary.freq_b_raw, 0.0, total + 1.0)
    };
    let first_b = b_raw.iter().copied().find(|t| *t >= launch - 1e-9).unwrap_or(launch);
    let b_ticks = grid(first_b, fb, -1.0 / fb, total + 1.0);
    summary.clock_a_origin = a_ticks.iter().copied().find(|t| *t >= 0.0).unwrap_or(0.0);
    summary.clock_b_origin = first_b;

    // The bridge clock: cycles start at Track B's launch + phase, extended
    // backwards to before the bridge entrance, so the pattern never restarts.
    let p_win = (tl.abs(config.primary.entrance), tl.abs(config.primary.exit));
    let cycle = summary.cycle_seconds;
    let origin = launch + s.phase_seconds;
    summary.cycle_origin = origin;
    let t0 = origin - ((origin - p_win.0) / cycle).ceil() * cycle;
    let mut bridge_cfg = config.primary.clone();
    bridge_cfg.rhythm = RhythmSpec::FixedEuclidean { pulses: summary.pulses, steps: summary.steps, rotation: s.rotation };
    bridge_cfg.auto_phase = false;
    bridge_cfg.phase_offset = 0.0;
    bridge_cfg.rotation = 0;
    let spec = MorphSpec {
        bpm_a: config.bpm_a,
        bpm_b: config.bpm_a,
        freq_a: summary.bridge_hz,
        freq_b: summary.bridge_hz,
        curve: Curve::Linear,
        min_steps: 1,
        bar_beats: 4.0,
    };
    let g = build_grid(&GridRequest {
        voice: VoiceId::Primary,
        config: bridge_cfg.clone(),
        morph: spec,
        morph_window: (t0, p_win.1),
        grid_window: (t0, p_win.1.max(t0)),
        align_start: Vec::new(),
        align_end: Vec::new(),
        context: PatternContext::default(),
        end_phase_correction: false,
    })?;
    let mut bridge = voice_from_grid(&g, &bridge_cfg, VoiceId::Primary, p_win, config.seed)?;

    // Handovers: equal-power crossfades between the references and the bridge.
    let eo = s.entry_overlap.max(0.0);
    let xo = s.exit_overlap.max(0.0);
    let entry_end = p_win.0 + eo;
    let exit_start = p_win.1 - xo;
    for e in &mut bridge.events {
        if eo > 0.0 && e.time < entry_end {
            scale_velocity(e, ((e.time - p_win.0) / eo * FRAC_PI_2).sin());
        }
        if xo > 0.0 && e.time >= exit_start {
            scale_velocity(e, ((e.time - exit_start) / xo * FRAC_PI_2).cos());
        }
    }
    let o = &s.outgoing;
    let mut source_a = reference_events(VoiceId::SourceA, o, &a_ticks, (tl.abs(o.entrance), entry_end), 1.0 / fa);
    for e in &mut source_a.events {
        if eo > 0.0 && e.time >= p_win.0 {
            scale_velocity(e, ((e.time - p_win.0) / eo * FRAC_PI_2).cos());
        }
    }
    let i = &s.incoming;
    let mut source_b = reference_events(VoiceId::SourceB, i, &b_ticks, (exit_start, tl.abs(i.exit)), 1.0 / fb);
    for e in &mut source_b.events {
        if xo > 0.0 && e.time < p_win.1 {
            scale_velocity(e, ((e.time - exit_start) / xo * FRAC_PI_2).sin());
        }
    }

    // Optional dynamic gating of the reference layers against the other clock.
    let mut gated = Vec::new();
    if s.gating.enabled {
        let progress = |t: f64| if p_win.1 > p_win.0 { (t - p_win.0) / (p_win.1 - p_win.0) } else { 0.0 };
        let tol = |t: f64| gating_tolerance(s.gating.min_tolerance_ms, s.gating.max_tolerance_ms, progress(t));
        let (keep, drop): (Vec<_>, Vec<_>) = source_a.events.into_iter().partition(|e| clock_distance(e.time, first_b, fb) <= tol(e.time) + 1e-9);
        source_a.events = keep;
        gated.extend(drop);
        let a_origin = summary.clock_a_origin;
        let (keep, drop): (Vec<_>, Vec<_>) = source_b.events.into_iter().partition(|e| clock_distance(e.time, a_origin, fa) <= tol(e.time) + 1e-9);
        source_b.events = keep;
        gated.extend(drop);
    }

    let marker = |time: f64, label: &str, kind: &str| Marker { time, label: label.into(), kind: kind.into() };
    let a_exit = tl.abs(tl.gain_a.end_of_sound().unwrap_or(tl.duration));
    let mut markers = vec![
        marker(p_win.0, "Bridge enters", "voice"),
        marker(p_win.1, "Bridge exits", "voice"),
        marker(a_exit, "Track A exit", "track"),
        marker(launch, "Track B launch", "track"),
        marker(p_win.0, "1 Handover from Track A", "stage"),
        marker(entry_end, "2 Bridge alone", "stage"),
        marker(launch, "3 Track B enters", "stage"),
        marker(exit_start, "4 Incoming reference", "stage"),
    ];
    markers.sort_by(|x, y| x.time.total_cmp(&y.time));

    let mut notes = vec![summary.explanation.clone()];
    if !gated.is_empty() {
        notes.push(format!("Dynamic gating skipped {} reference notes (shown dimmed).", gated.len()));
    }
    let mut plan = TransitionPlan {
        config: config.clone(),
        voices: vec![bridge, VoiceEvents::new(VoiceId::Secondary)],
        source_a,
        source_b,
        morph_table: morph_table(&g.clock, 0.0, total, 0.05),
        total_duration: total,
        transition_start: tl.transition_start(),
        markers,
        freq_a: fa,
        freq_b: fb,
        secondary_actual_ratio: None,
        notes,
        single: Some(summary),
        gated,
    };
    for n in plan_nudges(&plan) {
        plan.notes.push(n.note_line());
    }
    Ok(plan)
}

/// Descriptive metrics of the composed bridge (one cycle, notes within
/// `tolerance` seconds of a reference tick count as "near").
pub fn bridge_metrics(plan: &TransitionPlan, tolerance: f64) -> Option<BridgeMetrics> {
    let s = plan.single.as_ref()?;
    let p = plan.primary()?;
    let c = p.cycles.iter().find(|c| p.events.iter().filter(|e| e.cycle == c.index).count() as u32 == c.pulses)?;
    let times: Vec<f64> = (0..c.steps as usize).filter(|i| c.pattern.steps.get(*i).is_some_and(|st| st.active)).map(|i| c.start + i as f64 * s.step_seconds).collect();
    if times.is_empty() {
        return None;
    }
    let near = |origin: f64, f: f64| times.iter().filter(|t| clock_distance(**t, origin, f) <= tolerance).count() as f64 / times.len() as f64;
    let near_a = near(s.clock_a_origin, s.freq_a);
    let near_b = near(s.clock_b_origin, s.freq_b);
    let mut iois: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    iois.push(times[0] + s.cycle_seconds - times[times.len() - 1]);
    let kinds: std::collections::BTreeSet<i64> = iois.iter().map(|x| (x * 1000.0).round() as i64).collect();
    Some(BridgeMetrics {
        pulses: s.pulses,
        steps: s.steps,
        rotation: s.rotation,
        average_hz: s.bridge_hz,
        frequency_error: s.error,
        near_a,
        near_b,
        tolerance,
        ioi_min: iois.iter().cloned().fold(f64::INFINITY, f64::min),
        ioi_mean: iois.iter().sum::<f64>() / iois.len() as f64,
        ioi_max: iois.iter().cloned().fold(0.0, f64::max),
        ioi_kinds: kinds.len() as u32,
        repeat_seconds: s.cycle_seconds,
        independence: 1.0 - near_a.max(near_b),
    })
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use crate::{compose, known_demo_analyses};
    use rb_sequencer::check_continuity;

    fn demo_plan(cfg: &TransitionConfig) -> TransitionPlan {
        let (la, lb) = cfg.demo_track_lengths();
        let (a, b) = known_demo_analyses(cfg.bpm_a, cfg.bpm_b, la.max(lb));
        compose(cfg, Some(&a), Some(&b), Some(la), Some(lb)).unwrap()
    }

    #[test]
    fn approximations_and_exact_ratios() {
        let a = rational_approximations(17.0 / 36.0, 64);
        let pairs: Vec<(u32, u32)> = a.iter().map(|x| (x.pulses, x.steps)).collect();
        assert_eq!(pairs.last(), Some(&(17, 36)));
        assert!(pairs.contains(&(8, 17)) && pairs.contains(&(1, 2)));
        assert!(a.windows(2).all(|w| w[1].steps > w[0].steps && w[1].error < w[0].error));
        // Faster destination: k > n is fine, the bridge widens its grid.
        assert!(rational_approximations(10.0 / 9.0, 64).iter().any(|x| (x.pulses, x.steps) == (10, 9)));
        assert_eq!(exact_bpm_ratio(120.0, 3, 170.0, 2, 2), Some((17, 36)));
        assert_eq!(exact_bpm_ratio(120.0, 3, 95.0, 4, 2), Some((19, 36)));
        assert_eq!(exact_bpm_ratio(120.0, 3, 200.0, 2, 1), Some((10, 9)));
        assert_eq!(exact_bpm_ratio(120.5, 3, 170.0, 2, 2), None);
    }

    #[test]
    fn acceptance_numbers_for_the_default_demo() {
        let cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        let s = single_bridge(&cfg, None, None).unwrap();
        assert!((s.freq_a - 6.0).abs() < 1e-12);
        assert!((s.freq_b - 170.0 / 60.0).abs() < 1e-9);
        assert_eq!((s.pulses, s.base_steps), (17, 36)); // the relationship E(17,36)
        assert_eq!(s.steps, 41); // grid offset 5
        assert!((s.cycle_seconds - 6.0).abs() < 1e-12);
        assert!((s.bridge_hz - 17.0 / 6.0).abs() < 1e-12);
        assert!((s.step_seconds - 6.0 / 41.0).abs() < 1e-12); // 146.341 ms
        assert!(s.exact);
    }

    #[test]
    fn grid_offset_changes_note_timing_but_not_cycle_or_rate() {
        for (offset, steps) in [(-7, 29), (0, 36), (3, 39), (5, 41), (7, 43), (9, 45)] {
            let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
            cfg.single.grid_offset = offset;
            let plan = demo_plan(&cfg);
            let s = plan.single.as_ref().unwrap();
            assert_eq!((s.pulses, s.steps), (17, steps));
            let p = plan.primary().unwrap();
            check_continuity(p).unwrap();
            assert!(p.cycles.iter().all(|c| (c.duration - 6.0).abs() < 1e-9 && c.pulses == 17 && c.steps == steps));
            let full = &p.cycles[2];
            assert_eq!(p.events.iter().filter(|e| e.time >= full.start && e.time < full.end()).count(), 17);
        }
        // Offset 0 keeps every note on Track A's grid; offset 5 does not.
        let on_a = |offset: i32| {
            let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
            cfg.single.grid_offset = offset;
            let plan = demo_plan(&cfg);
            plan.primary().unwrap().events.iter().all(|e| clock_distance(e.time, 0.0, 6.0) < 1e-6)
        };
        assert!(on_a(0));
        assert!(!on_a(5));
        // A negative offset below the pulse count is clamped: steps never drop below pulses.
        let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        cfg.single.grid_offset = -30;
        assert_eq!(single_bridge(&cfg, None, None).unwrap().steps, 17);
    }

    #[test]
    fn rotation_keeps_the_pulse_count() {
        for r in [0, 1, 7, -3] {
            let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
            cfg.single.rotation = r;
            let plan = demo_plan(&cfg);
            assert!(plan.primary().unwrap().cycles.iter().all(|c| c.pattern.pulses() == 17));
        }
    }

    #[test]
    fn one_continuous_pattern_aligned_to_track_b_launch() {
        let cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        let plan = demo_plan(&cfg);
        let p = plan.primary().unwrap();
        check_continuity(p).unwrap();
        // A cycle starts exactly at Track B's launch (56 s), and the bridge spans 16–84 s.
        assert!(p.cycles.iter().any(|c| (c.start - 56.0).abs() < 1e-9));
        assert!(p.events.first().unwrap().time >= 16.0 - 1e-9 && p.events.first().unwrap().time < 17.0);
        assert!(p.events.last().unwrap().time < 84.0 && p.events.last().unwrap().time > 83.0);
        assert!(p.cycles.iter().all(|c| c.pattern.describe() == "E(17,41)"));
        // Phase moves the origin without touching the pattern.
        let mut cfg2 = cfg.clone();
        cfg2.single.phase_seconds = 0.5;
        let p2 = demo_plan(&cfg2);
        assert!(p2.primary().unwrap().cycles.iter().any(|c| (c.start - 56.5).abs() < 1e-9));
    }

    #[test]
    fn arrangement_and_overlaps_match_the_strudel_reference() {
        let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        cfg.single.gating.enabled = false;
        let plan = demo_plan(&cfg);
        assert!((plan.total_duration - 100.0).abs() < 1e-9);
        let o = &plan.source_a.events;
        // Outgoing reference: 6 Hz on C4 from 0 s until the bridge has faded in at 24 s.
        assert!(o.iter().all(|e| e.note == 60) && (o[0].time).abs() < 1e-9);
        assert!(o.last().unwrap().time < 24.0 && o.last().unwrap().time > 23.7);
        // Equal-power crossfade 16–24 s: outgoing falls, bridge rises.
        let vel_at = |ev: &[NoteEvent], t: f64| ev.iter().min_by(|a, b| (a.time - t).abs().total_cmp(&(b.time - t).abs())).unwrap().velocity;
        assert!(vel_at(o, 15.0) > vel_at(o, 20.0) && vel_at(o, 20.0) > vel_at(o, 23.8));
        let br = &plan.primary().unwrap().events;
        assert!(vel_at(br, 16.2) < vel_at(br, 20.0) && vel_at(br, 20.0) < vel_at(br, 30.0));
        // Incoming reference: 2.833 Hz on C3 from the bridge exit (84 s) to the end.
        let i = &plan.source_b.events;
        assert!(i.iter().all(|e| e.note == 48));
        assert!(i[0].time >= 84.0 - 1e-9 && i[0].time < 84.0 + 1.0 / plan.freq_b);
        assert!(((i[1].time - i[0].time) - 6.0 / 17.0).abs() < 1e-9);
        // The sources never overlap: A ends at 48 s, B launches at 56 s.
        assert!(plan.markers.iter().any(|m| m.label == "Track A exit" && (m.time - 48.0).abs() < 1e-9));
        assert!(plan.markers.iter().any(|m| m.label == "Track B launch" && (m.time - 56.0).abs() < 1e-9));
    }

    #[test]
    fn exit_overlap_hands_over_gradually() {
        let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        cfg.single.exit_overlap = 8.0;
        cfg.single.gating.enabled = false;
        let plan = demo_plan(&cfg);
        let i = &plan.source_b.events;
        assert!(i[0].time >= 76.0 - 1e-9 && i[0].time < 77.0);
        let first = i.first().unwrap().velocity;
        let later = i.iter().find(|e| e.time > 84.0).unwrap().velocity;
        assert!(first < later);
    }

    #[test]
    fn gating_skips_reference_notes_deterministically_and_can_be_disabled() {
        assert!((gating_tolerance(0.0, 185.0, 0.0) - 0.185).abs() < 1e-12);
        assert!(gating_tolerance(0.0, 185.0, 0.5).abs() < 1e-12);
        let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        cfg.single.exit_overlap = 16.0; // so the incoming reference crosses the middle
        cfg.single.entry_overlap = 30.0;
        let on = demo_plan(&cfg);
        cfg.single.gating.enabled = false;
        let off = demo_plan(&cfg);
        assert!(!on.gated.is_empty());
        assert!(off.gated.is_empty());
        assert_eq!(on.source_a.events.len() + on.source_b.events.len() + on.gated.len(), off.source_a.events.len() + off.source_b.events.len());
        // The bridge itself is never gated.
        assert_eq!(on.primary().unwrap().events.len(), off.primary().unwrap().events.len());
        assert_eq!(on, demo_plan(&{
            let mut c = cfg.clone();
            c.single.gating.enabled = true;
            c
        }));
    }

    #[test]
    fn changing_bpm_recalculates_a_valid_relationship() {
        for (bpm_b, rel) in [(95.0, (19, 36)), (145.0, (29, 48)), (180.0, (1, 2)), (200.0, (5, 9))] {
            let cfg = TransitionConfig::single_bridge_demo(120.0, bpm_b);
            let plan = demo_plan(&cfg);
            let s = plan.single.clone().unwrap();
            assert_eq!((s.pulses, s.base_steps), rel, "120 → {bpm_b}");
            assert!(s.steps >= s.pulses);
            check_continuity(plan.primary().unwrap()).unwrap();
        }
        // A destination faster than A's grid still gives a valid pattern.
        let mut cfg = TransitionConfig::single_bridge_demo(120.0, 200.0);
        cfg.single.incoming_divider = 1;
        let s = single_bridge(&cfg, None, None).unwrap();
        assert_eq!((s.pulses, s.base_steps, s.steps), (10, 9, 14));
    }

    #[test]
    fn metrics_describe_independence() {
        let cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        let m = bridge_metrics(&demo_plan(&cfg), 0.02).unwrap();
        assert_eq!((m.pulses, m.steps), (17, 41));
        assert!((m.average_hz - 17.0 / 6.0).abs() < 1e-9);
        assert!(m.near_a < 0.5 && m.independence > 0.3, "{m:?}");
        assert!(m.ioi_max >= m.ioi_mean && m.ioi_mean >= m.ioi_min);
        let mut cfg0 = cfg.clone();
        cfg0.single.grid_offset = 0;
        let m0 = bridge_metrics(&demo_plan(&cfg0), 0.02).unwrap();
        assert!((m0.near_a - 1.0).abs() < 1e-12); // E(17,36) sits entirely on Track A's grid
    }
}
