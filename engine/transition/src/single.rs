//! The single continuous Euclidean bridge.
//!
//! One pattern E(k, n) steps at Track A's selected rhythmic frequency `FA`
//! with `k / n ≈ FB / FA`, where `FB` is Track B's selected frequency divided
//! by the incoming divider. Its grid stays compatible with Track A, its
//! average pulse rate equals `FB`, and nothing about it changes during the
//! transition: no morph, no restarts, no tempo change. Two reference voices
//! state Track A's and Track B's selected rhythms with the same synth.
//!
//! For 120 → 170 BPM with triplets in A, eighths in B and a divider of 2:
//! FA = 6 Hz, FB = 5.667 / 2 = 2.833 Hz, FB / FA = 17 / 36, so the bridge is
//! E(17, 36) with a 6 s cycle and an average rate of 2.833 Hz.

use crate::mapping::{grid, resolve_source};
use crate::nudges::plan_nudges;
use rb_core::{
    best_subdivision, AnalysisResult, Curve, Marker, MorphSpec, RatioApprox, RbError, RbResult, RhythmSpec, SingleBridgeSummary, TransitionConfig,
    TransitionPlan, VoiceConfig, VoiceEvents, VoiceId,
};
use rb_rhythm::PatternContext;
use rb_sequencer::{build_grid, morph_table, voice_from_grid, GridRequest};

const MAX_STEPS: u32 = rb_rhythm::MAX_STEPS;

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Best approximations `k / n` of `ratio` (0 < ratio ≤ 1) with `n ≤ max_steps`,
/// in increasing step count: each entry is closer than every shorter one.
pub fn rational_approximations(ratio: f64, max_steps: u32) -> Vec<RatioApprox> {
    let mut out = Vec::new();
    if !(ratio > 0.0 && ratio <= 1.0 + 1e-12) {
        return out;
    }
    let mut best = f64::INFINITY;
    for n in 1..=max_steps.clamp(1, MAX_STEPS) {
        let k = (ratio * n as f64).round();
        if k < 1.0 || k > n as f64 {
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
/// `k / n = (BPM_B · S_B) / (BPM_A · S_A · divider)` reduced by their GCD.
/// `None` for non-integer BPMs or when Track B's reference is faster than
/// Track A's grid (k > n).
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
    (k <= n && n <= u32::MAX as u64).then_some((k as u32, n as u32))
}

/// Compute the bridge pattern. `fa_component` / `fb_component` are the
/// selected detected rates (Hz) when the artist chose components; otherwise
/// the BPM subdivisions are used.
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
    if ratio > 1.0 + 1e-9 {
        return Err(RbError::invalid(format!(
            "Track B's reference ({fb:.3} Hz) is faster than the bridge grid ({fa:.3} Hz): raise the incoming divider to at least {}",
            (divider as f64 * ratio).ceil()
        )));
    }
    let approximations = rational_approximations(ratio, s.max_steps);
    let (pulses, steps, exact) = match (s.pulses, s.steps) {
        (Some(k), Some(n)) => {
            if n == 0 || n > MAX_STEPS || k == 0 || k > n {
                return Err(RbError::invalid(format!("the bridge pattern needs 1 ≤ pulses ≤ steps ≤ {MAX_STEPS}")));
            }
            (k, n, false)
        }
        _ => match (sub_a, sub_b).0.zip(sub_b).and_then(|(sa, sb)| exact_bpm_ratio(config.bpm_a, sa, config.bpm_b, sb, divider)) {
            Some((k, n)) if n <= s.max_steps => (k, n, true),
            _ => {
                let pick = approximations
                    .iter()
                    .find(|a| a.error < 1e-3)
                    .or(approximations.last())
                    .ok_or_else(|| RbError::invalid("no bridge pattern fits; increase max_steps"))?;
                (pick.pulses, pick.steps, pick.error < 1e-12)
            }
        },
    };
    let cycle = steps as f64 / fa;
    let bridge_hz = pulses as f64 / cycle;
    let error = (bridge_hz - fb).abs() / fb;
    let from = |sub: Option<u32>, bpm: f64| match sub {
        Some(x) => format!("{x} per beat at {bpm:.1} BPM"),
        None => "the selected component".to_string(),
    };
    let explanation = format!(
        "Track A's reference is {fa:.3} Hz ({}); Track B's is {fb_raw:.3} Hz ({}) divided by {divider} = {fb:.3} Hz. \
         FB / FA ≈ {pulses}/{steps}, so the bridge is E({pulses},{steps}): steps at {fa:.3} Hz on Track A's grid, a {cycle:.3} s cycle, \
         and an average rate of {bridge_hz:.3} Hz{}.",
        from(sub_a, config.bpm_a),
        from(sub_b, config.bpm_b),
        if error < 1e-9 { " exactly matching Track B's reference".to_string() } else { format!(" ({:.2} % from Track B's reference)", error * 100.0) }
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
        approximations,
        explanation,
    })
}

/// Events of a voice playing `rhythm` at a constant rate `hz`, aligned to `align`.
#[allow(clippy::too_many_arguments)]
fn steady_voice(
    voice: VoiceId,
    cfg: &VoiceConfig,
    rhythm: RhythmSpec,
    hz: f64,
    bpm: f64,
    window: (f64, f64),
    align: Vec<f64>,
    seed: u64,
) -> RbResult<(VoiceEvents, rb_sequencer::Grid)> {
    let mut c = cfg.clone();
    c.rhythm = rhythm;
    let spec = MorphSpec { bpm_a: bpm, bpm_b: bpm, freq_a: hz, freq_b: hz, curve: Curve::Linear, min_steps: 1, bar_beats: 4.0 };
    let g = build_grid(&GridRequest {
        voice,
        config: c.clone(),
        morph: spec,
        morph_window: window,
        grid_window: window,
        align_start: align,
        align_end: Vec::new(),
        context: PatternContext::default(),
        end_phase_correction: false,
    })?;
    Ok((voice_from_grid(&g, &c, voice, window, seed)?, g))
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
    let src = resolve_source(config, &config.primary, a, b, track_a_len, track_b_len)?;
    let s = &config.single;
    let chosen = |comp: &Option<String>, f: Option<f64>| s.use_components && (comp.is_some() || f.is_some());
    let fa_comp = chosen(&config.primary.source.component_a, config.primary.source.frequency_a).then_some(src.freq_a);
    let fb_comp = chosen(&config.primary.source.component_b, config.primary.source.frequency_b).then_some(src.freq_b);
    let summary = single_bridge(config, fa_comp, fb_comp)?;
    let (fa, fb) = (summary.freq_a, summary.freq_b);

    // Track A's reference grid: the component's pulses, or FA anchored on A's beats.
    let a_ref = if fa_comp.is_some() {
        src.pulse_times_a.clone()
    } else {
        let anchor = src.beat_times_a.first().copied().unwrap_or(tl.transition_start());
        grid(anchor, fa, -1.0 / fa, total)
    };
    // Track B's raw reference grid, then every `divider`-th pulse from its launch.
    let launch = tl.b_launch_abs();
    let b_raw = if fb_comp.is_some() {
        src.pulse_times_b.clone()
    } else {
        let phase = b.and_then(|r| r.bpm.as_ref()).map(|e| tl.b_to_timeline(b.map(|r| r.region.start).unwrap_or(0.0) + e.beat_phase_seconds));
        grid(phase.unwrap_or(launch), summary.freq_b_raw, 0.0, total)
    };
    let b_ref: Vec<f64> = b_raw.iter().copied().filter(|t| *t >= launch - 1e-9).step_by(summary.incoming_divider as usize).collect();

    // The bridge: one pattern for the whole voice window.
    let p_win = (tl.abs(config.primary.entrance), tl.abs(config.primary.exit));
    let rhythm = RhythmSpec::FixedEuclidean { pulses: summary.pulses, steps: summary.steps, rotation: summary.rotation };
    let (bridge, bridge_grid) = steady_voice(VoiceId::Primary, &config.primary, rhythm, summary.bridge_hz, config.bpm_a, p_win, a_ref.clone(), config.seed)?;

    let o = &s.outgoing;
    let source_a = if o.enabled {
        steady_voice(VoiceId::SourceA, o, RhythmSpec::Straight, fa, config.bpm_a, (tl.abs(o.entrance), tl.abs(o.exit)), a_ref.clone(), config.seed + 2)?.0
    } else {
        VoiceEvents::new(VoiceId::SourceA)
    };
    let i = &s.incoming;
    let source_b = if i.enabled {
        let win = (tl.abs(i.entrance).max(launch), tl.abs(i.exit));
        steady_voice(VoiceId::SourceB, i, RhythmSpec::Straight, fb, config.bpm_b, win, b_ref, config.seed + 3)?.0
    } else {
        VoiceEvents::new(VoiceId::SourceB)
    };

    let marker = |time: f64, label: &str, kind: &str| Marker { time, label: label.into(), kind: kind.into() };
    let mut markers = vec![
        marker(tl.transition_start(), "Transition start", "track"),
        marker(tl.transition_end(), "Transition end", "track"),
        marker(launch, "Track B launch", "track"),
        marker(p_win.0, "Bridge enters", "voice"),
        marker(p_win.1, "Bridge exits", "voice"),
        marker(p_win.0, "1 Bridge with Track A", "stage"),
        marker(launch, "2 Track B enters", "stage"),
        marker(p_win.1 - config.primary.fade_out.max(0.0), "3 Bridge leaves", "stage"),
    ];
    markers.sort_by(|x, y| x.time.total_cmp(&y.time));

    let mut plan = TransitionPlan {
        config: config.clone(),
        voices: vec![bridge, VoiceEvents::new(VoiceId::Secondary)],
        source_a,
        source_b,
        morph_table: morph_table(&bridge_grid.clock, 0.0, total, 0.05),
        total_duration: total,
        transition_start: tl.transition_start(),
        markers,
        freq_a: fa,
        freq_b: fb,
        secondary_actual_ratio: None,
        notes: vec![summary.explanation.clone()],
        single: Some(summary),
    };
    for n in plan_nudges(&plan) {
        plan.notes.push(n.note_line());
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compose, known_demo_analyses};
    use rb_sequencer::check_continuity;

    #[test]
    fn approximations_of_17_over_36() {
        let a = rational_approximations(17.0 / 36.0, 64);
        let pairs: Vec<(u32, u32)> = a.iter().map(|x| (x.pulses, x.steps)).collect();
        assert_eq!(pairs.last(), Some(&(17, 36)));
        assert!(pairs.contains(&(8, 17)) && pairs.contains(&(1, 2)));
        assert!(a.windows(2).all(|w| w[1].steps > w[0].steps && w[1].error < w[0].error));
        assert!(rational_approximations(1.5, 64).is_empty());
    }

    #[test]
    fn exact_ratios_from_the_brief() {
        assert_eq!(exact_bpm_ratio(120.0, 3, 170.0, 2, 2), Some((17, 36)));
        assert_eq!(exact_bpm_ratio(120.0, 3, 95.0, 4, 2), Some((19, 36)));
        assert_eq!(exact_bpm_ratio(120.0, 3, 180.0, 2, 2), Some((1, 2)));
        assert_eq!(exact_bpm_ratio(120.5, 3, 170.0, 2, 2), None);
        assert_eq!(exact_bpm_ratio(120.0, 3, 200.0, 2, 1), None); // faster than the grid
    }

    #[test]
    fn demo_bridge_is_e_17_36() {
        let cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        let s = single_bridge(&cfg, None, None).unwrap();
        assert_eq!((s.pulses, s.steps), (17, 36));
        assert!(s.exact);
        assert!((s.freq_a - 6.0).abs() < 1e-12);
        assert!((s.freq_b_raw - 170.0 / 30.0).abs() < 1e-9);
        assert!((s.freq_b - 170.0 / 60.0).abs() < 1e-9);
        assert_eq!(s.subdivision_b, Some(2));
        assert!((s.cycle_seconds - 6.0).abs() < 1e-12);
        assert!((s.bridge_hz - 17.0 / 6.0).abs() < 1e-12);
        assert!(s.explanation.contains("E(17,36)"));
    }

    #[test]
    fn divider_and_overrides() {
        let mut cfg = TransitionConfig::single_bridge_demo(120.0, 200.0);
        cfg.single.incoming_divider = 1;
        let e = single_bridge(&cfg, None, None).unwrap_err().to_string();
        assert!(e.contains("raise the incoming divider"), "{e}");
        cfg.single.incoming_divider = 2;
        assert_eq!(single_bridge(&cfg, None, None).map(|s| (s.pulses, s.steps)).unwrap(), (5, 9));
        let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        cfg.single.pulses = Some(8);
        cfg.single.steps = Some(17);
        let s = single_bridge(&cfg, None, None).unwrap();
        assert_eq!((s.pulses, s.steps), (8, 17));
        assert!(!s.exact && s.error > 0.0 && s.error < 0.005);
        // Measured rates that are not exact use a bounded approximation.
        let s = single_bridge(&TransitionConfig::single_bridge_demo(120.0, 170.0), Some(6.004), Some(5.661)).unwrap();
        assert!(s.steps <= 64 && s.error < 0.01, "{s:?}");
    }

    #[test]
    fn composed_bridge_is_one_continuous_pattern_on_track_a_grid() {
        let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
        let cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        let plan = compose(&cfg, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap();
        let p = plan.primary().unwrap();
        check_continuity(p).unwrap();
        assert!(p.cycles.iter().all(|c| c.pattern.describe() == "E(17,36)" && (c.duration - 6.0).abs() < 1e-9));
        // Every bridge note sits on Track A's 6 Hz grid (the grid starts on a beat at 8 s).
        for e in &p.events {
            let k = (e.time - 8.0) * 6.0;
            assert!((k - k.round()).abs() < 1e-6, "event at {} is off the 6 Hz grid", e.time);
        }
        // A full cycle holds exactly 17 notes: the average rate is 2.833 Hz.
        let c = &p.cycles[1];
        assert_eq!(p.events.iter().filter(|e| e.time >= c.start && e.time < c.end()).count(), 17);
        // The bridge plays through Track B's launch without restarting.
        assert!(p.events.first().unwrap().time < 10.0 && p.events.last().unwrap().time > 22.0);
        // References: outgoing at 6 Hz on C4, incoming at 2.833 Hz on C3 from the launch.
        let o = &plan.source_a;
        assert!(o.events.iter().all(|e| e.note == 60));
        assert!((o.events[1].time - o.events[0].time - 1.0 / 6.0).abs() < 1e-9);
        let i = &plan.source_b;
        assert!(i.events.iter().all(|e| e.note == 48));
        assert!((i.events[0].time - 20.0).abs() < 1e-9);
        assert!((i.events[1].time - i.events[0].time - 6.0 / 17.0).abs() < 1e-9);
        assert!(plan.single.as_ref().unwrap().exact);
        assert!(plan.secondary().unwrap().events.is_empty());
    }

    #[test]
    fn presets_give_their_exact_patterns() {
        for (bpm_b, want) in [(95.0, (19, 36)), (145.0, (29, 48)), (180.0, (1, 2)), (200.0, (5, 9))] {
            let cfg = TransitionConfig::single_bridge_demo(120.0, bpm_b);
            let plan = compose(&cfg, None, None, Some(32.0), Some(32.0)).unwrap();
            let s = plan.single.clone().unwrap();
            assert_eq!((s.pulses, s.steps), want, "120 → {bpm_b}");
            check_continuity(plan.primary().unwrap()).unwrap();
        }
    }
}
