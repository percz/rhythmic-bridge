//! Adversarial Strudel checks: the snippet must reproduce what the plan's
//! events actually play, at their real times.

use rb_export::rb_core::{
    CycleInfo, NoteEvent, Pattern, PatternKind, TransitionConfig, TransitionPlan, VoiceEvents, VoiceId,
};
use rb_export::{strudel_code, StrudelOptions};

/// Direct port of Strudel's `bjorklund` (packages/core/euclid.mjs).
fn strudel_bjorklund(ons: usize, steps: usize) -> Vec<bool> {
    let mut n = (ons, steps - ons);
    let mut xs: Vec<Vec<bool>> = vec![vec![true]; ons];
    let mut ys: Vec<Vec<bool>> = vec![vec![false]; steps - ons];
    while n.0.min(n.1) > 1 {
        let (ons, offs) = n;
        let zip = |a: &[Vec<bool>], b: &[Vec<bool>]| -> Vec<Vec<bool>> {
            a.iter().zip(b).map(|(p, q)| p.iter().chain(q).copied().collect()).collect()
        };
        if ons > offs {
            let rest = xs.split_off(offs);
            xs = zip(&xs, &ys);
            ys = rest;
            n = (offs, ons - offs);
        } else {
            let rest = ys.split_off(ons);
            xs = zip(&xs, &ys);
            ys = rest;
            n = (ons, offs - ons);
        }
    }
    xs.into_iter().chain(ys).flatten().collect()
}

/// Strudel's `rotate(b, -r)`: the pattern moved `r` steps later.
fn rotate_later(b: &[bool], r: usize) -> Vec<bool> {
    let n = b.len();
    (0..n).map(|i| b[(i + n - r % n) % n]).collect()
}

fn cycle(voice: VoiceId, index: u32, start: f64, duration: f64, bools: &[bool], kind: PatternKind) -> CycleInfo {
    CycleInfo {
        voice,
        index,
        start,
        duration,
        pattern: Pattern::from_bools(bools, kind),
        pulses: bools.iter().filter(|&&b| b).count() as u32,
        steps: bools.len() as u32,
        frequency_hz: 4.0,
        ..Default::default()
    }
}

/// One event per active step of every cycle whose (uniform) step time is inside `window`.
fn events_for(voice: VoiceId, cycles: &[CycleInfo], window: (f64, f64)) -> Vec<NoteEvent> {
    let mut out = Vec::new();
    for c in cycles {
        let n = c.pattern.len();
        for (i, s) in c.pattern.steps.iter().enumerate() {
            let t = c.start + c.duration * i as f64 / n as f64;
            if s.active && t >= window.0 && t < window.1 {
                out.push(NoteEvent { voice, time: t, duration: 0.05, cycle: c.index, step: i as u32, ..Default::default() });
            }
        }
    }
    out
}

fn plan_with(primary: VoiceEvents, secondary: Option<VoiceEvents>) -> TransitionPlan {
    let mut voices = vec![primary];
    voices.extend(secondary);
    TransitionPlan {
        config: TransitionConfig::default(),
        voices,
        total_duration: 32.0,
        transition_start: 8.0,
        freq_a: 6.0,
        freq_b: 5.667,
        ..Default::default()
    }
}

/// `(weight, expression)` of every segment of `const <var> = timeCat(`.
fn segments(code: &str, var: &str) -> Vec<(f64, String)> {
    let start = code.find(&format!("const {var} = timeCat(")).unwrap_or_else(|| panic!("no {var} block in:\n{code}"));
    code[start..]
        .lines()
        .skip(1)
        .take_while(|l| l.starts_with("  ["))
        .map(|l| {
            let body = l.trim_start_matches("  [");
            let (weight, rest) = body.split_once(", ").unwrap();
            let expr = rest.split(" //").next().unwrap().trim_end_matches(',').trim_end_matches(']');
            (weight.parse().unwrap(), expr.to_string())
        })
        .collect()
}

fn slow_value(code: &str, var: &str) -> f64 {
    let block = &code[code.find(&format!("const {var} = timeCat(")).unwrap()..];
    let at = block.find(".slow(").unwrap() + 6;
    block[at..].split(')').next().unwrap().parse().unwrap()
}

/// The hit times (seconds from time 0) a segment list plays, assuming the
/// documented semantics of timeCat + euclidRot/struct.
fn hit_times(segs: &[(f64, String)]) -> Vec<f64> {
    let mut t = 0.0;
    let mut out = Vec::new();
    for (w, expr) in segs {
        let bools: Vec<bool> = if let Some(args) = expr.split(".euclidRot(").nth(1) {
            let v: Vec<usize> = args.trim_end_matches(')').split(", ").map(|x| x.parse().unwrap()).collect();
            rotate_later(&strudel_bjorklund(v[0], v[1]), v[2])
        } else if let Some(s) = expr.split(".struct(\"").nth(1) {
            let s = s.trim_end_matches("\")");
            match s.strip_prefix("x*") {
                Some(k) => vec![true; k.parse().unwrap()],
                None => s.split(' ').map(|c| c == "x").collect(),
            }
        } else {
            assert_eq!(expr, "silence", "unexpected expression {expr}");
            Vec::new()
        };
        for (i, b) in bools.iter().enumerate() {
            if *b {
                out.push(t + w * i as f64 / bools.len() as f64);
            }
        }
        t += w;
    }
    out
}

#[test]
fn euclid_rot_matches_strudels_own_bjorklund_for_every_k_n_and_rotation() {
    let mut cycles = Vec::new();
    let mut expected = Vec::new();
    for n in 1..=24usize {
        for k in 1..=n {
            let base = strudel_bjorklund(k, n);
            assert_eq!(base.len(), n);
            for r in [0, 1, n / 2, n - 1] {
                let bools = rotate_later(&base, r);
                // The smallest rotation that reproduces the same booleans.
                let r_min = (0..n).find(|&q| rotate_later(&base, q) == bools).unwrap();
                let index = cycles.len() as u32;
                let kind = PatternKind::Euclidean { pulses: k as u32, steps: n as u32, rotation: 0 };
                cycles.push(cycle(VoiceId::Primary, index, 8.0 + f64::from(index), 1.0, &bools, kind));
                expected.push(format!("s(\"triangle\").euclidRot({k}, {n}, {r_min})"));
            }
        }
    }
    let events = events_for(VoiceId::Primary, &cycles, (0.0, 1e9));
    let plan = plan_with(VoiceEvents { voice: VoiceId::Primary, events, cycles }, None);
    let segs = segments(&strudel_code(&plan, &StrudelOptions::default()), "primary");
    assert_eq!(segs.len(), expected.len());
    for (i, ((w, expr), want)) in segs.iter().zip(&expected).enumerate() {
        assert_eq!(expr, want, "cycle {i}");
        assert_eq!(*w, 1.0);
    }
}

fn assert_times_match(code: &str, var: &str, events: &[NoteEvent], origin: f64) {
    let segs = segments(code, var);
    let played = hit_times(&segs);
    let wanted: Vec<f64> = events.iter().map(|e| e.time - origin).collect();
    assert_eq!(played.len(), wanted.len(), "{var}: played {played:?}\nwanted {wanted:?}\n{code}");
    for (p, w) in played.iter().zip(&wanted) {
        assert!((p - w).abs() < 1e-4, "{var}: played {p} but the plan has {w}\n{code}");
    }
    let total: f64 = segs.iter().map(|s| s.0).sum();
    assert!((slow_value(code, var) - total).abs() < 1e-5, "slow() must equal the sum of the weights");
}

/// The sequencer returns every grid cycle of a voice but emits events only
/// inside the voice's entrance..exit window, so a counter voice locked to the
/// primary grid has cycles from 0 s while it enters at 3 s and leaves at 15.5 s.
#[test]
fn a_voice_plays_only_the_steps_that_have_events() {
    let e58 = strudel_bjorklund(5, 8);
    let kind = PatternKind::Euclidean { pulses: 5, steps: 8, rotation: 0 };
    // Eight contiguous 2.2 s cycles from the transition start (8 s).
    let cycles: Vec<CycleInfo> =
        (0..8).map(|i| cycle(VoiceId::Secondary, i, 8.0 + 2.2 * f64::from(i), 2.2, &e58, kind.clone())).collect();
    let events = events_for(VoiceId::Secondary, &cycles, (11.0, 23.5));
    assert!(events.len() > 10 && events.len() < 40);
    let primary_cycles = vec![cycle(VoiceId::Primary, 0, 8.0, 2.0, &[true; 4], PatternKind::Straight { pulses: 4 })];
    let primary_events = events_for(VoiceId::Primary, &primary_cycles, (0.0, 1e9));
    let plan = plan_with(
        VoiceEvents { voice: VoiceId::Primary, events: primary_events.clone(), cycles: primary_cycles },
        Some(VoiceEvents { voice: VoiceId::Secondary, events: events.clone(), cycles }),
    );
    let code = strudel_code(&plan, &StrudelOptions::default());
    assert_times_match(&code, "counter", &events, 8.0);
    assert_times_match(&code, "primary", &primary_events, 8.0);
    // Fully played cycles stay Euclidean.
    assert!(code.contains("s(\"hh\").euclidRot(5, 8, 0)"), "{code}");
    assert!(code.contains("s(\"triangle\").struct(\"x*4\")"), "{code}");
}

/// A voice that enters before the transition start has a cycle straddling
/// time 0: the part before 0 is dropped, the rest stays on its real time.
#[test]
fn a_cycle_straddling_time_zero_is_trimmed_not_shifted() {
    let e38 = strudel_bjorklund(3, 8);
    let kind = PatternKind::Euclidean { pulses: 3, steps: 8, rotation: 0 };
    // Cycles of 2 s starting 1.25 s before the transition start.
    let cycles: Vec<CycleInfo> =
        (0..4).map(|i| cycle(VoiceId::Primary, i, 6.75 + 2.0 * f64::from(i), 2.0, &e38, kind.clone())).collect();
    let all = events_for(VoiceId::Primary, &cycles, (0.0, 1e9));
    let after: Vec<NoteEvent> = all.iter().filter(|e| e.time >= 8.0).copied().collect();
    assert!(after.len() < all.len());
    let plan = plan_with(VoiceEvents { voice: VoiceId::Primary, events: all, cycles }, None);
    let code = strudel_code(&plan, &StrudelOptions::default());
    assert_times_match(&code, "primary", &after, 8.0);
}

#[test]
fn contiguous_cycles_keep_their_real_durations() {
    // Durations shrink across a morph; every weight is its cycle's duration.
    let durations = [2.0, 1.93, 1.81, 1.66, 1.52, 1.4118];
    let mut start = 8.0;
    let mut cycles = Vec::new();
    for (i, d) in durations.iter().enumerate() {
        let k = 12 - i;
        let bools = strudel_bjorklund(k, 16);
        let kind = PatternKind::Euclidean { pulses: k as u32, steps: 16, rotation: 0 };
        cycles.push(cycle(VoiceId::Primary, i as u32, start, *d, &bools, kind));
        start += d;
    }
    let events = events_for(VoiceId::Primary, &cycles, (0.0, 1e9));
    let plan = plan_with(VoiceEvents { voice: VoiceId::Primary, events: events.clone(), cycles }, None);
    let code = strudel_code(&plan, &StrudelOptions::default());
    let segs = segments(&code, "primary");
    // The cycles, then silence padding the layer to the export length.
    assert_eq!(segs.len(), durations.len() + 1);
    for (i, ((w, expr), d)) in segs.iter().zip(&durations).enumerate() {
        assert!((w - d).abs() < 1e-6);
        assert_eq!(expr, &format!("s(\"triangle\").euclidRot({}, 16, 0)", 12 - i));
    }
    assert_eq!(segs.last().unwrap().1, "silence");
    assert!((slow_value(&code, "primary") - (plan.total_duration - plan.transition_start)).abs() < 1e-5);
    assert_times_match(&code, "primary", &events, 8.0);
    assert!(code.contains("setcps(1)"));
}

#[test]
fn hostile_names_cannot_break_out_of_comments_and_empty_plans_are_fine() {
    let mut plan = plan_with(VoiceEvents::new(VoiceId::Primary), None);
    plan.config.name = "evil\nalert(1) //\r\u{2028}x".to_string();
    let code = strudel_code(&plan, &StrudelOptions::default());
    for line in code.lines() {
        assert!(!line.trim_start().starts_with("alert"), "{code}");
    }
    assert!(!code.contains('\r') && !code.contains('\u{2028}'));
    let empty = strudel_code(&TransitionPlan::default(), &StrudelOptions { use_samples: true, include_source_clicks: true, ..Default::default() });
    assert!(empty.contains("setcps(1)"));
    // Cycles without any events: nothing sounds in the stems, so nothing here either.
    let cycles = vec![cycle(VoiceId::Primary, 0, 8.0, 2.0, &[true; 4], PatternKind::Straight { pulses: 4 })];
    let silent = plan_with(VoiceEvents { voice: VoiceId::Primary, events: Vec::new(), cycles }, None);
    let code = strudel_code(&silent, &StrudelOptions::default());
    assert!(!code.contains("s(\"triangle\")"), "{code}");
    // Degenerate cycles never panic.
    let bad = vec![
        cycle(VoiceId::Primary, 0, f64::NAN, 2.0, &[true; 4], PatternKind::Custom),
        cycle(VoiceId::Primary, 1, 8.0, -1.0, &[true; 4], PatternKind::Custom),
        cycle(VoiceId::Primary, 2, 8.0, 1.0, &[], PatternKind::Euclidean { pulses: 9, steps: 0, rotation: -3 }),
        cycle(VoiceId::Primary, 3, 9.0, 1e300, &[true, false], PatternKind::Euclidean { pulses: 7, steps: 2, rotation: 0 }),
    ];
    let events = vec![NoteEvent { time: 9.0, cycle: 3, step: 0, ..Default::default() }];
    let _ = strudel_code(&plan_with(VoiceEvents { voice: VoiceId::Primary, events, cycles: bad }, None), &StrudelOptions::default());
}
