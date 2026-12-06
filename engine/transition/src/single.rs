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

use crate::mapping::{align_track_b, alignment_note, grid, resolve_source, ResolvedSource};
use crate::nudges::plan_nudges;
use rb_core::{
    best_subdivision, AnalysisResult, BarAlignment, BridgeDensity, BridgeMetrics, Curve, FillMode, Marker, MorphSpec, NoteEvent, NoteLength, Pattern, PatternKind, PitchSpec,
    RatioApprox, RbError, RbResult, RhythmSpec, SingleBridgeSummary, TransitionConfig, TransitionPlan, ValueStop, VoiceConfig, VoiceEvents, VoiceId,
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
    let (fb_raw, sub_b) = match fb_component {
        Some(f) => (f, None),
        None => {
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
    let rel_pulses = s.pulses.unwrap_or(k_rel);
    let base_steps = s.base_steps.unwrap_or(n_rel);
    if rel_pulses == 0 || rel_pulses > MAX_STEPS || base_steps == 0 {
        return Err(RbError::invalid(format!("the bridge needs 1 to {MAX_STEPS} pulses and at least one base step")));
    }
    let cycle = match s.cycle_seconds {
        Some(c) if c.is_finite() && c > 0.0 => c,
        Some(_) => return Err(RbError::invalid("cycle_seconds must be positive")),
        None => base_steps as f64 / fa,
    };
    // Density: how many notes the bridge plays in that cycle. The relationship
    // still sets the cycle; only the note count changes.
    let target_hz = match s.density {
        BridgeDensity::Reference => None,
        BridgeDensity::Between => Some((config.bpm_a * config.bpm_b).sqrt() / 60.0),
        BridgeDensity::Target => {
            if !(s.density_bpm.is_finite() && s.density_bpm > 0.0) {
                return Err(RbError::invalid("density_bpm must be positive"));
            }
            Some(s.density_bpm / 60.0)
        }
    };
    let pulses = match target_hz {
        None => rel_pulses,
        Some(hz) => ((hz * cycle).round().clamp(1.0, s.steps.unwrap_or(MAX_STEPS).clamp(1, MAX_STEPS) as f64)) as u32,
    };
    let own_steps = (base_steps as i64 + s.grid_offset as i64).max(pulses as i64).max(1) as u32;
    let steps = s.steps.unwrap_or(own_steps);
    if steps < pulses || steps > MAX_STEPS {
        return Err(RbError::invalid(format!("the bridge needs pulses ≤ steps ≤ {MAX_STEPS} (got {pulses} pulses, {steps} steps)")));
    }
    let bridge_hz = pulses as f64 / cycle;
    let error = (bridge_hz - fb).abs() / fb;
    let exact = is_exact && target_hz.is_none() && s.pulses.is_none() && s.base_steps.is_none() && s.cycle_seconds.is_none();
    let from = |sub: Option<u32>, bpm: f64| match sub {
        Some(x) => format!("{x} per beat at {bpm:.1} BPM"),
        None => "the selected component".to_string(),
    };
    let explanation = format!(
        "Track A's reference is {fa:.3} Hz ({}); Track B's is {fb_raw:.3} Hz ({}) ÷ {divider} = {fb:.3} Hz. \
         FB / FA ≈ {rel_pulses}/{base_steps}, so one cycle lasts {cycle:.3} s. The bridge plays E({pulses},{steps}): \
         {:.1} ms steps on its own grid (Track A's grid is {:.1} ms), averaging {bridge_hz:.3} Hz, {:.0} notes per minute{}. {}",
        from(sub_a, config.bpm_a),
        from(sub_b, config.bpm_b),
        cycle / steps as f64 * 1000.0,
        1000.0 / fa,
        bridge_hz * 60.0,
        if error < 1e-9 { String::new() } else { format!(" ({:.2} % from Track B's reference)", error * 100.0) },
        match target_hz {
            None => "The average rate matches Track B's reference; individual notes do not all coincide with it.".to_string(),
            Some(hz) => format!(
                "The note count was chosen for density ({:.0} per minute asked for; Track A has {:.1} beats per cycle, Track B {:.1}), \
                 so the average rate is not Track B's reference.",
                hz * 60.0,
                config.bpm_a / 60.0 * cycle,
                config.bpm_b / 60.0 * cycle
            ),
        }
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
        matched_note: None,
        relationship_pulses: rel_pulses,
        fill_pulses: 0,
        rotation_stops: Vec::new(),
        step_stops: step_stops(pulses, cycle, config.bpm_a, config.bpm_b, Some((own_steps, own_steps as i32 - base_steps as i32))),
        note_fits: Vec::new(),
        pick_from_tracks: false,
        picked_a: 0,
        picked_b: 0,
        picked_both: 0,
        picked_none: 0,
    })
}

/// Beat subdivisions offered as step-count stops, with their names.
const GRID_SUBDIVISIONS: [(u32, &str); 6] = [(1, "beats"), (2, "eighths"), (3, "triplets"), (4, "sixteenths"), (6, "sixteenth triplets"), (8, "32nds")];
/// How far (in the track's own grid steps per cycle) a step count may be
/// from a whole number of the track's subdivisions and still count as on its grid.
const ON_GRID_TOLERANCE: f64 = 0.05;
/// A bridge note within this many steps of a reference tick counts as on that grid.
const ROTATION_TOLERANCE_STEPS: f64 = 0.25;

fn push_stop(stops: &mut Vec<ValueStop>, value: i32, label: String, tag: &str) {
    if let Some(s) = stops.iter_mut().find(|s| s.value == value) {
        s.label = format!("{} · {label}", s.label);
        if !s.tags.iter().any(|t| t == tag) {
            s.tags.push(tag.into());
        }
    } else {
        stops.push(ValueStop { value, label, tags: vec![tag.into()] });
    }
}

/// Step counts worth choosing for a bridge of `pulses` notes per `cycle`
/// seconds: every count whose grid is a whole number of one of the tracks'
/// beat subdivisions per cycle (so bridge steps land on that track's beats,
/// eighths, triplets, …), and the bridge's own grid `own = (steps, offset)`.
/// Only counts in `pulses..=MAX_STEPS` are listed; sorted by value, with the
/// reasons merged when two coincide.
pub fn step_stops(pulses: u32, cycle: f64, bpm_a: f64, bpm_b: f64, own: Option<(u32, i32)>) -> Vec<ValueStop> {
    let mut stops = Vec::new();
    let fits = |n: f64| n >= pulses.max(1) as f64 && n <= MAX_STEPS as f64;
    for (bpm, track, tag) in [(bpm_a, "A", "grid_a"), (bpm_b, "B", "grid_b")] {
        if !(bpm > 0.0 && bpm.is_finite() && cycle > 0.0 && cycle.is_finite()) {
            continue;
        }
        let beats = bpm / 60.0 * cycle;
        for (sub, name) in GRID_SUBDIVISIONS {
            let x = beats * sub as f64;
            let n = x.round();
            if (x - n).abs() <= ON_GRID_TOLERANCE && fits(n) {
                push_stop(&mut stops, n as i32, format!("Track {track}'s {name}"), tag);
            }
        }
    }
    if let Some((n, offset)) = own.filter(|(n, _)| fits(*n as f64)) {
        push_stop(&mut stops, n as i32, format!("Own grid (offset {offset:+})"), "own");
    }
    stops.sort_by_key(|s| s.value);
    stops
}

/// Reference ticks inside `window`, folded into one bridge cycle (cycles
/// start at `origin`), as fractional step positions in `0..steps`.
fn folded_steps(ticks: &[f64], window: (f64, f64), origin: f64, cycle: f64, steps: u32) -> Vec<f64> {
    if !(cycle > 0.0 && cycle.is_finite()) || steps == 0 {
        return Vec::new();
    }
    let mut out: Vec<f64> =
        ticks.iter().filter(|t| t.is_finite() && **t >= window.0 && **t < window.1).map(|t| (t - origin).rem_euclid(cycle) / cycle * steps as f64).collect();
    out.sort_by(f64::total_cmp);
    out.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
    out
}

/// Rotations of E(pulses, steps) worth choosing (rotation to the right, as
/// in [`rb_rhythm::euclidean`]): those that put a note on the cycle's first
/// step, and the one that puts the most notes within a quarter step of each
/// track's reference ticks (`refs_a`, `refs_b`: fractional step positions in
/// one cycle). Only the first `steps / gcd(pulses, steps)` rotations are
/// considered, since the rest repeat the same patterns. Sorted by value.
pub fn rotation_stops(pulses: u32, steps: u32, refs_a: &[f64], refs_b: &[f64]) -> Vec<ValueStop> {
    let Ok(base) = rb_rhythm::euclidean(pulses, steps, 0) else { return Vec::new() };
    let n = base.steps.len();
    if n == 0 {
        return Vec::new();
    }
    let on: Vec<bool> = base.steps.iter().map(|s| s.active).collect();
    let period = n / gcd(pulses as u64, steps as u64).max(1) as usize;
    let near = |r: usize, refs: &[f64]| {
        (0..n)
            .filter(|&i| on[i])
            .filter(|&i| {
                let pos = ((i + r) % n) as f64;
                refs.iter().any(|&p| {
                    let d = (p - pos).abs();
                    d.min(n as f64 - d) <= ROTATION_TOLERANCE_STEPS
                })
            })
            .count()
    };
    let best = |refs: &[f64]| {
        let mut b: Option<(usize, usize)> = None;
        for r in 0..period {
            let c = near(r, refs);
            if c > 0 && b.is_none_or(|b| c > b.1) {
                b = Some((r, c));
            }
        }
        b
    };
    let (best_a, best_b) = (best(refs_a), best(refs_b));
    let mut out = Vec::new();
    for r in 0..period {
        let mut tags = Vec::new();
        let mut parts = Vec::new();
        if on[(n - r) % n] {
            tags.push("start".to_string());
            parts.push("Note on the cycle start".to_string());
        }
        for (b, track, tag) in [(best_a, "A", "fit_a"), (best_b, "B", "fit_b")] {
            if b.is_some_and(|b| b.0 == r) {
                tags.push(tag.to_string());
                parts.push(format!("best fit to Track {track}"));
            }
        }
        if tags.is_empty() {
            continue;
        }
        let mut counts = Vec::new();
        for (refs, track) in [(refs_a, "A"), (refs_b, "B")] {
            if !refs.is_empty() {
                counts.push(format!("{} of {pulses} notes on Track {track}'s grid", near(r, refs)));
            }
        }
        let mut label = parts.join(", ");
        if let Some(first) = label.get(0..1) {
            label = first.to_uppercase() + &label[1..];
        }
        if !counts.is_empty() {
            label = format!("{label} ({})", counts.join(", "));
        }
        out.push(ValueStop { value: r as i32, label, tags });
    }
    out
}

/// The fill voice's steps on the bridge's grid.
pub fn fill_pattern(mode: FillMode, bridge: &Pattern) -> Pattern {
    let n = bridge.steps.len();
    let bools: Vec<bool> = (0..n)
        .map(|i| match mode {
            FillMode::Complement => !bridge.steps[i].active,
            FillMode::EveryStep => true,
            // An odd grid drops its last step: a long gap at the seam, not a double hit.
            FillMode::EveryOther => i % 2 == 0 && !(n % 2 == 1 && n > 1 && i == n - 1),
        })
        .collect();
    Pattern::from_bools(&bools, PatternKind::Custom)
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

/// The detected rhythms the bridge is built from instead of BPM
/// subdivisions (Track A's, Track B's), when selected and asked for.
fn component_frequencies(config: &TransitionConfig, src: &ResolvedSource) -> (Option<f64>, Option<f64>) {
    let source = &config.primary.source;
    let chosen = |comp: &Option<String>, f: Option<f64>| config.single.use_components && (comp.is_some() || f.is_some());
    (chosen(&source.component_a, source.frequency_a).then_some(src.freq_a), chosen(&source.component_b, source.frequency_b).then_some(src.freq_b))
}

/// Bar alignment for the single bridge: the cycle the bridge enters in moves
/// onto Track A's nearest bar start (at most half a bar), Track B's launch
/// onto the nearest cycle start after that, and Track B's audio starts on
/// its own bar start. Returns the configuration with Track B moved; the
/// cycles follow, because they are counted from Track B's launch.
fn align_single(
    config: &TransitionConfig,
    a: Option<&AnalysisResult>,
    b: Option<&AnalysisResult>,
    track_a_len: Option<f64>,
    track_b_len: Option<f64>,
) -> RbResult<Option<(TransitionConfig, BarAlignment)>> {
    let tl = &config.timeline;
    let src = resolve_source(config, &config.primary, a, b, track_a_len, track_b_len)?;
    let (fa_comp, fb_comp) = component_frequencies(config, &src);
    let cycle = single_bridge(config, fa_comp, fb_comp)?.cycle_seconds;
    let Some(bars_a) = src.bars_a.filter(|x| x.period > 0.0 && x.period.is_finite() && cycle > 0.0 && cycle.is_finite()) else {
        return Ok(None);
    };
    let launch = tl.b_launch_abs();
    let entrance = tl.abs(config.primary.entrance);
    let t0 = launch - ((launch - entrance) / cycle).ceil() * cycle;
    let on_bar = bars_a.anchor + ((t0 - bars_a.anchor) / bars_a.period).round() * bars_a.period;
    Ok(align_track_b(config, src.bars_b, on_bar, cycle, track_b_len).map(|(timeline, mut al)| {
        al.cycle_shift = on_bar - t0;
        (TransitionConfig { timeline, ..config.clone() }, al)
    }))
}

/// Compose a plan with the single continuous Euclidean bridge.
pub fn compose_single(
    config: &TransitionConfig,
    a: Option<&AnalysisResult>,
    b: Option<&AnalysisResult>,
    track_a_len: Option<f64>,
    track_b_len: Option<f64>,
) -> RbResult<TransitionPlan> {
    let config = &config.normalized();
    config.validate()?;
    // Bar alignment: Track B is moved first, then everything is composed
    // from the moved timeline.
    let aligned = if config.bars.align { align_single(config, a, b, track_a_len, track_b_len)? } else { None };
    let alignment = aligned.as_ref().map(|x| x.1);
    let config = aligned.as_ref().map_or(config, |x| &x.0);
    let tl = &config.timeline;
    let total = tl.total_duration();
    let s = &config.single;
    let src = resolve_source(config, &config.primary, a, b, track_a_len, track_b_len)?;
    let (fa_comp, fb_comp) = component_frequencies(config, &src);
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
        // With bar alignment Track B's beats are counted from its bar start,
        // which enters exactly at the launch.
        let bar_start = alignment.and(src.bars_b).map(|x| x.anchor);
        grid(bar_start.or(phase).unwrap_or(launch), summary.freq_b_raw, 0.0, total + 1.0)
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
    // Rotations worth choosing: each track's reference ticks while it plays
    // (from a cycle before it meets the bridge), folded into one bridge cycle.
    let a_sound_end = tl.abs(tl.gain_a.end_of_sound().unwrap_or(tl.duration));
    let refs_a = folded_steps(&a_ticks, (p_win.0.min(a_sound_end) - cycle, a_sound_end), origin, cycle, summary.steps);
    let refs_b = folded_steps(&b_ticks, (launch, p_win.1.max(launch) + cycle), origin, cycle, summary.steps);
    summary.rotation_stops = rotation_stops(summary.pulses, summary.steps, &refs_a, &refs_b);
    // Every pitch class ranked against both tracks' harmony (for the note chips).
    summary.note_fits = crate::harmony::rank_pitch_classes(a.and_then(|r| r.chroma.as_ref()), b.and_then(|r| r.chroma.as_ref()));
    let mut bridge_cfg = config.primary.clone();
    // Bridge note: the common tone of both tracks' chroma, when asked for.
    let mut note_line = None;
    // Follow the tracks: Track A's notes, then Track B's (shared with the morph mode).
    let bridge_note = match bridge_cfg.pitch {
        PitchSpec::Fixed { note } => Some(note),
        _ => None,
    };
    let follow = bridge_note.and_then(|_| crate::harmony::follow_tracks(config, a, b, track_a_len));
    let mut ref_notes: (Option<u8>, Option<u8>) = (None, None);
    if let (Some(f), Some(note)) = (&follow, bridge_note) {
        // The references take their own track's strongest note, in their own register.
        let own = |classes: &[u8], cfg: &VoiceConfig| match cfg.pitch {
            PitchSpec::Fixed { note } => classes.first().map(|pc| crate::harmony::place_near(*pc, note)),
            _ => None,
        };
        ref_notes = (own(&f.classes_a, &s.outgoing), own(&f.classes_b, &s.incoming));
        note_line = Some(f.explanation(note));
    } else if s.follow_tracks && bridge_note.is_some() {
        note_line = Some(crate::harmony::NO_PITCH_ANALYSIS.to_string());
    }
    if s.match_note && !s.follow_tracks {
        if let PitchSpec::Fixed { note } = bridge_cfg.pitch {
            if let Some(m) = crate::harmony::match_note(a.and_then(|r| r.chroma.as_ref()), b.and_then(|r| r.chroma.as_ref()), note) {
                bridge_cfg.pitch = PitchSpec::Fixed { note: m.note };
                summary.matched_note = Some(m.note);
                note_line = Some(m.explanation());
            }
        }
    }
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
    // Pick from both tracks: move the notes onto pulses the tracks play.
    // Track B's candidates are its full rhythm (before the divider), counted
    // from its first pulse at the launch like its reference clock.
    let track_b_weight = |t: f64| {
        let rel = t - tl.transition_start();
        let ga = tl.gain_a.value_at(rel).clamp(0.0, 1.0);
        let gb = if t >= launch - 1e-9 { tl.gain_b.value_at(rel).clamp(0.0, 1.0) } else { 0.0 };
        if ga + gb > 1e-6 {
            gb / (ga + gb)
        } else if launch > a_sound_end + 1e-9 {
            // The gap: hand over evenly from Track A's exit to Track B's launch.
            ((t - a_sound_end) / (launch - a_sound_end)).clamp(0.0, 1.0)
        } else if t >= launch {
            1.0
        } else {
            0.0
        }
    };
    let mut picking = if s.pick_from_tracks {
        let b_full = grid(first_b, summary.freq_b_raw, -cycle, total + cycle);
        let cands = crate::pick::candidates(&a_ticks, &b_full, -cycle, total + cycle, crate::pick::SAME_PULSE);
        let mut used = vec![false; cands.len()];
        let counts = crate::pick::snap_voice(&mut bridge, &cands, &mut used, track_b_weight, summary.step_seconds);
        summary.pick_from_tracks = true;
        summary.picked_a = counts.a;
        summary.picked_b = counts.b;
        summary.picked_both = counts.both;
        summary.picked_none = counts.none;
        Some((cands, used))
    } else {
        None
    };
    if let (Some(f), Some(note)) = (&follow, bridge_note) {
        f.apply(&mut bridge, note);
    }

    // The fill (the secondary voice): a second sound on the same cycle and
    // step grid, on the steps chosen by `fill_mode`. Its clock has the same
    // origin and cycle as the bridge, so the two can never drift apart.
    let mut fill = VoiceEvents::new(VoiceId::Secondary);
    let fc = &config.secondary;
    let f_win = (tl.abs(fc.entrance), tl.abs(fc.exit));
    if fc.enabled && f_win.1 > f_win.0 {
        let pattern = fill_pattern(s.fill_mode, &rb_rhythm::euclidean(summary.pulses, summary.steps, s.rotation)?);
        let active = pattern.pulses();
        if active > 0 {
            let mut fill_cfg = fc.clone();
            fill_cfg.rhythm = RhythmSpec::Custom;
            fill_cfg.custom_pattern = Some(pattern);
            fill_cfg.auto_phase = false;
            fill_cfg.phase_offset = 0.0;
            fill_cfg.rotation = 0;
            fill_cfg.swing = 0.0;
            let f0 = origin - ((origin - f_win.0) / cycle).ceil() * cycle;
            let rate = active as f64 / cycle;
            let fg = build_grid(&GridRequest {
                voice: VoiceId::Secondary,
                config: fill_cfg.clone(),
                morph: MorphSpec { bpm_a: config.bpm_a, bpm_b: config.bpm_a, freq_a: rate, freq_b: rate, curve: Curve::Linear, min_steps: 1, bar_beats: 4.0 },
                morph_window: (f0, f_win.1),
                grid_window: (f0, f_win.1.max(f0)),
                align_start: Vec::new(),
                align_end: Vec::new(),
                context: PatternContext::default(),
                end_phase_correction: false,
            })?;
            fill = voice_from_grid(&fg, &fill_cfg, VoiceId::Secondary, f_win, config.seed)?;
            // The fill takes the pulses the bridge left free.
            if let Some((cands, used)) = picking.as_mut() {
                crate::pick::snap_voice(&mut fill, cands, used, track_b_weight, summary.step_seconds);
            }
            // Quieter under the tracks, full level where neither track sounds.
            let under = if s.fill_under_tracks.is_finite() { s.fill_under_tracks.clamp(0.0, 1.0) } else { 1.0 };
            if under < 1.0 {
                for e in &mut fill.events {
                    let rel = e.time - tl.transition_start();
                    let ga = tl.gain_a.value_at(rel);
                    let gb = if e.time >= launch - 1e-9 { tl.gain_b.value_at(rel) } else { 0.0 };
                    let tracks = ga.max(gb).clamp(0.0, 1.0);
                    scale_velocity(e, under + (1.0 - under) * (1.0 - tracks));
                }
            }
            summary.fill_pulses = active;
        }
    }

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
    let with_note = |cfg: &VoiceConfig, note: Option<u8>| {
        let mut c = cfg.clone();
        if let Some(n) = note {
            c.pitch = PitchSpec::Fixed { note: n };
        }
        c
    };
    let (o, i) = (&with_note(&s.outgoing, ref_notes.0), &with_note(&s.incoming, ref_notes.1));
    let mut source_a = reference_events(VoiceId::SourceA, o, &a_ticks, (tl.abs(o.entrance), entry_end), 1.0 / fa);
    for e in &mut source_a.events {
        if eo > 0.0 && e.time >= p_win.0 {
            scale_velocity(e, ((e.time - p_win.0) / eo * FRAC_PI_2).cos());
        }
    }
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
    notes.extend(note_line);
    if let Some(al) = &alignment {
        notes.push(alignment_note(al, tl));
    } else if config.bars.align {
        notes.push("Bar alignment: Track B could not be moved onto a cycle start inside the transition, so nothing was moved.".to_string());
    }
    if !gated.is_empty() {
        notes.push(format!("Dynamic gating skipped {} reference notes (shown dimmed).", gated.len()));
    }
    if summary.pick_from_tracks {
        notes.push(format!(
            "Pick from both tracks: of the bridge's notes, {} moved onto Track A's pulses, {} onto Track B's and {} onto pulses both tracks play{}. Track A's pulses are preferred while it leads, Track B's once it takes over. The Strudel and Klang exports still write the Euclidean grid; MIDI and stems have the moved notes.",
            summary.picked_a,
            summary.picked_b,
            summary.picked_both,
            if summary.picked_none > 0 { format!("; {} had no pulse near and stayed on the grid", summary.picked_none) } else { String::new() }
        ));
    }
    if summary.fill_pulses > 0 && summary.pick_from_tracks {
        notes.push(format!(
            "Fill: {} plays {} notes per cycle on the track pulses the bridge left free. It is at {:.0} % level under the tracks and full level in the gap.",
            fc.instrument.kind.label().to_lowercase(),
            summary.fill_pulses,
            s.fill_under_tracks.clamp(0.0, 1.0) * 100.0
        ));
    }
    if summary.fill_pulses > 0 && !summary.pick_from_tracks {
        let together = match s.fill_mode {
            FillMode::Complement => format!(
                "; bridge and fill together play every step, one even pulse of {:.1} ms",
                summary.step_seconds * 1000.0
            ),
            _ => String::new(),
        };
        notes.push(format!(
            "Fill: {} plays {} notes per cycle on the bridge's own grid{together}. It is at {:.0} % level under the tracks and full level in the gap.",
            fc.instrument.kind.label().to_lowercase(),
            summary.fill_pulses,
            s.fill_under_tracks.clamp(0.0, 1.0) * 100.0
        ));
    }
    let mut plan = TransitionPlan {
        config: {
            // The plan carries the effective bridge note, so exports use it too.
            let mut c = config.clone();
            if summary.matched_note.is_some() {
                c.primary.pitch = bridge_cfg.pitch.clone();
            }
            c.single.outgoing.pitch = o.pitch.clone();
            c.single.incoming.pitch = i.pitch.clone();
            c
        },
        voices: vec![bridge, fill],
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
        note_follow: follow.as_ref().zip(bridge_note).map(|(f, note)| f.summary(note)),
        bars_a: src.bars_a,
        bars_b: src.bars_b,
        bar_alignment: alignment,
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
    // Picked notes sit on the tracks' pulses, not on the step grid.
    let times: Vec<f64> = if s.pick_from_tracks {
        p.events.iter().filter(|e| e.cycle == c.index).map(|e| e.time).collect()
    } else {
        (0..c.steps as usize).filter(|i| c.pattern.steps.get(*i).is_some_and(|st| st.active)).map(|i| c.start + i as f64 * s.step_seconds).collect()
    };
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
    fn step_stops_land_on_the_tracks_grids() {
        // 6 s cycle: Track A (120 BPM) has 12 beats, Track B (170 BPM) 17.
        let v: Vec<i32> = step_stops(17, 6.0, 120.0, 170.0, Some((41, 5))).iter().map(|s| s.value).collect();
        assert_eq!(v, vec![17, 24, 34, 36, 41, 48, 51, 68, 72, 96, 102]);
        let s = step_stops(17, 6.0, 120.0, 170.0, Some((41, 5)));
        let at = |n: i32| s.iter().find(|x| x.value == n).unwrap();
        assert_eq!(at(36).tags, vec!["grid_a"]);
        assert_eq!(at(34).tags, vec!["grid_b"]);
        assert_eq!(at(41).tags, vec!["own"]);
        // A cycle that is not a whole number of beats offers no grid stops.
        assert!(step_stops(4, 6.1, 120.0, 170.0, None).is_empty());
    }

    #[test]
    fn rotation_stops_mark_the_start_and_the_best_fits() {
        // E(4,16): notes on 0,4,8,12, so only 4 distinct rotations; only
        // rotation 0 has a note on the cycle start. Track A's ticks sit on
        // steps 2,6,10,14: rotation 2 fits them all.
        let s = rotation_stops(4, 16, &[2.0, 6.0, 10.0, 14.0], &[]);
        let v: Vec<(i32, Vec<String>)> = s.iter().map(|x| (x.value, x.tags.clone())).collect();
        assert_eq!(v, vec![(0, vec!["start".to_string()]), (2, vec!["fit_a".to_string()])]);
        assert!(s[1].label.contains("4 of 4 notes on Track A's grid"));
        // The demo bridge: every stop is a distinct rotation inside 0..steps.
        let plan = demo_plan(&TransitionConfig::single_bridge_demo(120.0, 170.0));
        let sb = plan.single.unwrap();
        assert!(!sb.rotation_stops.is_empty());
        assert!(sb.rotation_stops.iter().all(|x| (0..sb.steps as i32).contains(&x.value)));
        assert_eq!(sb.rotation_stops.iter().filter(|x| x.tags.iter().any(|t| t == "start")).count(), sb.pulses as usize);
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

    #[test]
    fn fill_shares_the_bridge_grid_and_fills_the_gap() {
        let cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        let plan = demo_plan(&cfg);
        let s = plan.single.as_ref().unwrap();
        assert_eq!((s.pulses, s.steps, s.fill_pulses), (17, 41, 24));
        let (bridge, fill) = (plan.primary().unwrap(), plan.secondary().unwrap());
        assert!(!fill.events.is_empty());
        // One cycle in the gap (Track A ended at 48 s, Track B starts at 56 s):
        // bridge + fill together are every step, evenly spaced.
        let (c0, c1) = (s.cycle_origin - s.cycle_seconds, s.cycle_origin);
        let mut times: Vec<f64> = bridge.events.iter().chain(&fill.events).map(|e| e.time).filter(|t| *t >= c0 - 1e-6 && *t < c1 - 1e-6).collect();
        times.sort_by(f64::total_cmp);
        assert_eq!(times.len(), 41);
        assert!(times.windows(2).all(|w| (w[1] - w[0] - s.step_seconds).abs() < 1e-4), "bridge + fill must be one even pulse");
        // Louder in the gap than under Track A.
        let level = |from: f64, to: f64| fill.events.iter().filter(|e| e.time >= from && e.time < to).map(|e| e.velocity as u32).max().unwrap_or(0);
        assert!(level(50.0, 55.0) > level(28.0, 40.0), "the fill must be loudest where neither track plays");
        // Switched off: no fill, and the bridge is unchanged.
        let mut off = cfg.clone();
        off.secondary.enabled = false;
        let p_off = demo_plan(&off);
        assert!(p_off.secondary().unwrap().events.is_empty());
        assert_eq!(p_off.primary().unwrap().events, bridge.events);
        // The other fill modes.
        for (mode, want) in [(FillMode::EveryStep, 41), (FillMode::EveryOther, 20)] {
            let mut c = cfg.clone();
            c.single.fill_mode = mode;
            assert_eq!(demo_plan(&c).single.unwrap().fill_pulses, want, "{mode:?}");
        }
    }

    #[test]
    fn picking_from_both_tracks_moves_notes_onto_their_pulses() {
        let cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        let off = demo_plan(&cfg);
        let mut on_cfg = cfg.clone();
        on_cfg.single.pick_from_tracks = true;
        let on = demo_plan(&on_cfg);
        let s = on.single.as_ref().unwrap();
        assert!(s.pick_from_tracks);
        let (bridge, bridge_off) = (on.primary().unwrap(), off.primary().unwrap());
        // Same notes, same cycles: only the times moved.
        assert_eq!(bridge.events.len(), bridge_off.events.len());
        assert_eq!(s.picked_a + s.picked_b + s.picked_both + s.picked_none, bridge.events.len() as u32);
        assert_eq!(s.picked_none, 0, "every note has a track pulse within reach");
        let on_a = |t: f64| clock_distance(t, s.clock_a_origin, s.freq_a) < 1e-6;
        let on_b = |t: f64| clock_distance(t, s.clock_b_origin, s.freq_b_raw) < 1e-6;
        assert!(bridge.events.iter().all(|e| on_a(e.time) || on_b(e.time)), "every note on a track pulse");
        // Track A's pulses while it leads, Track B's once it has taken over.
        let at = |label: &str| on.markers.iter().find(|m| m.label == label).unwrap().time;
        let (a_exit, launch) = (at("Track A exit"), at("Track B launch"));
        let early: Vec<f64> = bridge.events.iter().map(|e| e.time).filter(|t| *t < a_exit - 8.0).collect();
        let late: Vec<f64> = bridge.events.iter().map(|e| e.time).filter(|t| *t > launch + 8.0).collect();
        assert!(!early.is_empty() && !late.is_empty());
        assert!(early.iter().all(|t| on_a(*t)), "early notes on Track A's pulses");
        assert!(late.iter().all(|t| on_b(*t)), "late notes on Track B's pulses");
        // No two notes (bridge or fill) share a pulse, and both stay in order.
        let fill = on.secondary().unwrap();
        let mut all: Vec<f64> = bridge.events.iter().chain(&fill.events).map(|e| e.time).collect();
        all.sort_by(f64::total_cmp);
        assert!(all.windows(2).all(|w| w[1] - w[0] > 1e-6), "a pulse is used once");
        assert!(bridge.events.windows(2).all(|w| w[0].time < w[1].time && w[0].time + w[0].duration <= w[1].time));
        // Off by default: the plan is unchanged.
        assert_eq!(TransitionConfig::single_bridge_demo(120.0, 170.0).single.pick_from_tracks, false);
    }

    #[test]
    fn bridge_follows_track_a_then_track_b() {
        let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        cfg.single.follow_tracks = true;
        let (la, lb) = cfg.demo_track_lengths();
        let (mut a, mut b) = known_demo_analyses(cfg.bpm_a, cfg.bpm_b, la.max(lb));
        let chroma = |classes: &[(usize, f32)]| {
            let mut c = vec![0.0f32; 12];
            for &(p, v) in classes {
                c[p] = v;
            }
            rb_core::ChromaSummary { chroma: c, ..Default::default() }
        };
        a.chroma = Some(chroma(&[(0, 0.5), (7, 0.3), (4, 0.2)])); // C G (E is too weak)
        b.chroma = Some(chroma(&[(9, 0.6), (4, 0.4)])); // A E
        let plan = compose(&cfg, Some(&a), Some(&b), Some(la), Some(lb)).unwrap();
        let s = plan.note_follow.as_ref().unwrap();
        // Near the bridge's C3 (48): C3 G2, then A2 E3.
        assert_eq!((s.notes_a.clone(), s.notes_b.clone()), (vec![48, 43], vec![45, 52]));
        // The notes change at Track B's launch (56 s) by default.
        assert_eq!(s.change_time, 56.0);
        let bridge = plan.primary().unwrap();
        assert!(bridge.events.iter().filter(|e| e.time < 56.0 - 1e-6).all(|e| [48, 43].contains(&e.note)));
        assert!(bridge.events.iter().filter(|e| e.time >= 56.0 - 1e-6).all(|e| [45, 52].contains(&e.note)));
        // Both notes of each set are used, and a cycle always starts on the strongest.
        assert!(bridge.events.iter().any(|e| e.note == 43) && bridge.events.iter().any(|e| e.note == 52));
        assert!(bridge.events.iter().filter(|e| e.step == 0 && e.time < 55.0).all(|e| e.note == 48));
        // The references take their own track's strongest note in their own register.
        assert!(plan.source_a.events.iter().all(|e| e.note == 60));
        assert!(plan.source_b.events.iter().all(|e| e.note == 45));
        // With note patterns the bridge plays each track's note at that
        // position of its bars; unclear steps fall back to the strongest notes.
        let pattern = |steps: &[Option<u8>]| rb_core::NotePattern {
            steps: steps.to_vec(),
            confidence: vec![1.0; steps.len()],
            steps_per_beat: 2,
            step_seconds: 0.25,
            origin_seconds: 0.0,
        };
        let (mut pa, mut pb) = (a.clone(), b.clone());
        pa.chroma.as_mut().unwrap().pattern = Some(pattern(&[Some(2), None])); // D, then unclear
        pb.chroma.as_mut().unwrap().pattern = Some(pattern(&[Some(11)])); // B throughout
        let with = compose(&cfg, Some(&pa), Some(&pb), Some(la), Some(lb)).unwrap();
        let ws = with.note_follow.as_ref().unwrap();
        assert_eq!((ws.pattern_a.clone(), ws.pattern_b.clone()), (vec![Some(50), None], vec![Some(47)]));
        let wb = with.primary().unwrap();
        assert!(wb.events.iter().filter(|e| e.time < 56.0 - 1e-6).all(|e| [50, 48, 43].contains(&e.note)));
        assert!(wb.events.iter().any(|e| e.note == 50) && wb.events.iter().filter(|e| e.time < 55.0).any(|e| e.note != 50));
        assert!(wb.events.iter().filter(|e| e.time >= 56.0 - 1e-6).all(|e| e.note == 47));
        // Switched off: the strongest notes in turn, as before.
        let mut no_pattern = cfg.clone();
        no_pattern.single.follow_pattern = false;
        assert_eq!(compose(&no_pattern, Some(&pa), Some(&pb), Some(la), Some(lb)).unwrap().primary().unwrap().events, bridge.events);
        // Changing when Track A ends instead (48 s).
        cfg.single.note_change = 0.0;
        let early = compose(&cfg, Some(&a), Some(&b), Some(la), Some(lb)).unwrap();
        assert_eq!(early.note_follow.as_ref().unwrap().change_time, 48.0);
        // Without a pitch analysis the bridge keeps its note.
        let plain = demo_plan(&cfg);
        assert!(plain.note_follow.is_none());
        assert!(plain.primary().unwrap().events.iter().all(|e| e.note == 48));
    }

    #[test]
    fn morph_mode_follows_the_tracks_too() {
        let mut cfg = TransitionConfig::demo(120.0, 170.0);
        cfg.single.follow_tracks = true;
        let (mut a, mut b) = known_demo_analyses(cfg.bpm_a, cfg.bpm_b, 32.0);
        let chroma = |pc: usize| {
            let mut c = vec![0.0f32; 12];
            c[pc] = 1.0;
            rb_core::ChromaSummary { chroma: c, ..Default::default() }
        };
        a.chroma = Some(chroma(0)); // C
        b.chroma = Some(chroma(9)); // A
        let plan = compose(&cfg, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap();
        assert!(plan.single.is_none());
        // Near the morph voice's own note (A4 = 69): C5, then A4.
        let f = plan.note_follow.as_ref().unwrap();
        assert_eq!((f.notes_a.clone(), f.notes_b.clone()), (vec![72], vec![69]));
        let p = plan.primary().unwrap();
        assert!(!p.events.is_empty());
        assert!(p.events.iter().all(|e| e.note == if e.time < f.change_time - 1e-9 { 72 } else { 69 }));
        // Off: the voice keeps its own note.
        cfg.single.follow_tracks = false;
        let plain = compose(&cfg, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap();
        assert!(plain.note_follow.is_none() && plain.primary().unwrap().events.iter().all(|e| e.note == 69));
    }

    #[test]
    fn density_changes_the_note_count_but_not_the_cycle() {
        let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
        cfg.single.density = BridgeDensity::Between;
        let s = single_bridge(&cfg, None, None).unwrap();
        // √(120 · 170) ≈ 142.8 per minute → 14 notes in the 6 s cycle (A has 12 beats, B has 17).
        assert_eq!((s.pulses, s.relationship_pulses, s.base_steps, s.steps), (14, 17, 36, 41));
        assert!((s.cycle_seconds - 6.0).abs() < 1e-12 && !s.exact);
        cfg.single.density = BridgeDensity::Target;
        cfg.single.density_bpm = 120.0;
        assert_eq!(single_bridge(&cfg, None, None).unwrap().pulses, 12);
        // A dense target widens the grid rather than failing.
        cfg.single.density_bpm = 600.0;
        let s = single_bridge(&cfg, None, None).unwrap();
        assert_eq!((s.pulses, s.steps), (60, 60));
        cfg.single.density_bpm = 0.0;
        assert!(single_bridge(&cfg, None, None).is_err());
        // The plan composes with the fill on the new pattern.
        cfg.single.density = BridgeDensity::Between;
        let plan = demo_plan(&cfg);
        assert_eq!(plan.single.as_ref().unwrap().fill_pulses, 41 - 14);
        check_continuity(plan.primary().unwrap()).unwrap();
    }

    #[test]
    fn bar_alignment_puts_the_cycle_start_on_both_tracks_bars() {
        let on = |t: f64, bars: rb_core::TrackBars| {
            let x = (t - bars.anchor) / bars.period;
            (x - x.round()).abs() * bars.period < 1e-6
        };
        // Off (the default): nothing moves and nothing is reported.
        let off = demo_plan(&TransitionConfig::single_bridge_demo(120.0, 170.0));
        assert!(off.bar_alignment.is_none());
        assert!((off.config.timeline.b_launch_abs() - 56.0).abs() < 1e-9);

        let mut launches = Vec::new();
        for shift_a in [0, 1] {
            let mut cfg = TransitionConfig::single_bridge_demo(120.0, 170.0);
            cfg.bars.align = true;
            cfg.bars.beat_shift_a = shift_a;
            cfg.bars.beat_shift_b = 1;
            let plan = demo_plan(&cfg);
            let al = plan.bar_alignment.expect("Track B was moved");
            let (ba, bb) = (plan.bars_a.unwrap(), plan.bars_b.unwrap());
            let tl = &plan.config.timeline;
            let launch = tl.b_launch_abs();
            let p = plan.primary().unwrap();
            check_continuity(p).unwrap();
            // A 6 s cycle is three bars of Track A: every cycle starts on one.
            assert!(p.cycles.iter().all(|c| on(c.start, ba)), "a cycle is off Track A's bars (shift {shift_a})");
            // Track B launches on a cycle start that is one of its own bar starts,
            // and its reference clock starts there.
            assert!(p.cycles.iter().any(|c| (c.start - launch).abs() < 1e-9));
            assert!(on(launch, bb));
            assert!((plan.single.as_ref().unwrap().clock_b_origin - launch).abs() < 1e-6);
            assert!(plan.markers.iter().any(|m| m.label == "Track B launch" && (m.time - launch).abs() < 1e-9));
            // The plan carries the moved timeline; the moves are small and reported.
            assert!(al.launch_shift.abs() <= ba.period / 2.0 + 1e-9);
            assert!((tl.b_launch - (cfg.timeline.b_launch + al.launch_shift)).abs() < 1e-9);
            assert!((tl.b_start_time - (cfg.timeline.b_start_time + al.start_shift)).abs() < 1e-9);
            assert!(tl.b_start_time >= 0.0 && al.start_shift.abs() <= bb.period);
            assert!(plan.notes.iter().any(|n| n.starts_with("Bar alignment")));
            launches.push(launch);
        }
        // Moving Track A's beat 1 by a beat (0.5 s) moves the cycles, and the launch with them.
        assert!((launches[1] - launches[0] - 0.5).abs() < 1e-9, "launches {launches:?}");
    }
}
