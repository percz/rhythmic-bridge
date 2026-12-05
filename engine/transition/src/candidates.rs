//! Generating musically distinct candidate transitions.

use crate::relationships::relationships;
use rb_core::{
    AnalysisResult, Candidate, CandidateCategory, CounterConfig, InstrumentKind, InstrumentSpec, PitchSpec, Ratio, Relationship, RhythmSpec, ScoreBreakdown,
    TransitionConfig,
};

/// Options for [`generate_candidates`].
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateOptions {
    pub max_candidates: usize,
    pub min_confidence: f64,
    /// Track lengths (seconds) for mapping source pulses onto the timeline.
    pub track_lengths: (Option<f64>, Option<f64>),
}

impl Default for CandidateOptions {
    fn default() -> Self {
        CandidateOptions { max_candidates: 5, min_confidence: 0.3, track_lengths: (None, None) }
    }
}

fn components_of<'a>(a: &'a AnalysisResult, b: &'a AnalysisResult, r: &Relationship) -> bool {
    let ok = |x: Option<&rb_core::RhythmicComponent>| x.is_some_and(|c| c.harmonic_of.is_none());
    ok(a.component(&r.component_a)) && ok(b.component(&r.component_b))
}

/// Re-apply everything the artist locked in `base`.
fn respect_locks(c: &mut TransitionConfig, base: &TransitionConfig) {
    let l = base.locks;
    c.locks = l;
    if l.primary {
        c.primary = base.primary.clone();
    }
    if l.secondary {
        c.secondary = base.secondary.clone();
    }
    if l.instruments {
        c.primary.instrument = base.primary.instrument.clone();
        c.primary.pitch = base.primary.pitch.clone();
        c.secondary.instrument = base.secondary.instrument.clone();
        c.secondary.pitch = base.secondary.pitch.clone();
    }
    if l.duration {
        c.timeline = base.timeline.clone();
    }
    if l.curve {
        c.morph.curve = base.morph.curve.clone();
    }
    if l.components {
        c.primary.source = base.primary.source.clone();
        c.secondary.source = base.secondary.source.clone();
    }
    if l.counter_ratio {
        c.counter = base.counter.clone();
    }
    for (v, bv) in [(&mut c.primary, &base.primary), (&mut c.secondary, &base.secondary)] {
        if l.pulses {
            v.pulses_override = bv.pulses_override;
        }
        if l.steps {
            v.steps_override = bv.steps_override;
        }
        if l.rotation {
            v.rotation = bv.rotation;
        }
    }
}

fn with_pair(base: &TransitionConfig, r: &Relationship) -> TransitionConfig {
    let mut c = base.clone();
    c.primary.source.component_a = Some(r.component_a.clone());
    c.primary.source.component_b = Some(r.component_b.clone());
    c.primary.source.frequency_a = None;
    c.primary.source.frequency_b = None;
    c.primary.rhythm = RhythmSpec::AutoEuclidean;
    c
}

fn counter_sentence(c: &TransitionConfig) -> String {
    match &c.counter {
        CounterConfig::Locked { ratio, rotation } => format!(
            " The secondary voice ({}) plays a {} counter-rhythm on the same grid, rotated by {} steps.",
            c.secondary.instrument.kind.label().to_lowercase(),
            ratio.label(),
            rotation
        ),
        CounterConfig::Independent { frequency_ratio: Some(r) } => format!(
            " The secondary voice ({}) runs its own clock at {} of the primary frequency, so the two voices state the polyrhythm.",
            c.secondary.instrument.kind.label().to_lowercase(),
            r.label()
        ),
        CounterConfig::Independent { frequency_ratio: None } => " The secondary voice follows its own components on an independent clock.".into(),
    }
}

fn key(c: &TransitionConfig) -> String {
    let counter = match &c.counter {
        CounterConfig::Locked { ratio, .. } => format!("L{}", ratio.label()),
        CounterConfig::Independent { frequency_ratio } => format!("I{:?}", frequency_ratio.map(|r| r.label())),
    };
    format!("{:?}|{:?}|{}|{}|{:?}", c.primary.source.component_a, c.primary.source.component_b, counter, c.primary.rhythm.name(), c.primary.instrument.kind)
}

/// Up to `max_candidates` musically distinct candidate transitions, built
/// from the relationships between the two analyses and respecting the
/// artist's locks in `base`. Empty when there are no relationships. The
/// score orders candidates; it is a heuristic, not a quality measurement.
pub fn generate_candidates(a: &AnalysisResult, b: &AnalysisResult, base: &TransitionConfig, opts: &CandidateOptions) -> Vec<Candidate> {
    if base.algorithm == rb_core::BridgeAlgorithm::SingleEuclidean {
        return single_candidates(a, b, base, opts);
    }
    let all = relationships(a, b, base.bpm_a, base.bpm_b);
    if all.is_empty() {
        return Vec::new();
    }
    let mut pool: Vec<&Relationship> = all.iter().filter(|r| r.confidence >= opts.min_confidence && components_of(a, b, r)).collect();
    if pool.is_empty() {
        pool = all.iter().filter(|r| r.confidence >= 0.1).collect();
    }
    if pool.is_empty() {
        pool = all.iter().collect();
    }
    let by_distance = |rs: &[&Relationship]| -> Option<Relationship> {
        rs.iter().min_by(|x, y| x.log_distance.partial_cmp(&y.log_distance).unwrap_or(std::cmp::Ordering::Equal)).map(|r| (*r).clone())
    };
    let closest = by_distance(&pool).expect("pool is not empty");

    let mut drafts: Vec<(CandidateCategory, Relationship, TransitionConfig, String, f64)> = Vec::new();

    // 1. Closest secondary frequency.
    let mut c1 = with_pair(base, &closest);
    c1.counter = CounterConfig::Locked { ratio: Ratio::new(2, 3), rotation: 2 };
    drafts.push((CandidateCategory::ClosestFrequency, closest.clone(), c1, String::new(), 1.0));

    // 2. Strongest phase-compatible relationship (another pair if possible).
    let phase_key = |r: &&Relationship| r.phase_score * r.confidence;
    let mut by_phase = pool.clone();
    by_phase.sort_by(|x, y| phase_key(y).partial_cmp(&phase_key(x)).unwrap_or(std::cmp::Ordering::Equal).then_with(|| y.score.partial_cmp(&x.score).unwrap_or(std::cmp::Ordering::Equal)));
    if let Some(r) = by_phase.iter().find(|r| r.id != closest.id).or(by_phase.first()) {
        let mut c = with_pair(base, r);
        c.primary.rhythm = RhythmSpec::Straight;
        c.counter = CounterConfig::Locked { ratio: Ratio::new(1, 2), rotation: 1 };
        drafts.push((
            CandidateCategory::PhaseCompatible,
            (*r).clone(),
            c,
            " Its evenly spaced pulses sit on Track A's grid at the start and on Track B's grid at the end.".into(),
            1.0,
        ));
    }

    // 3. Polyrhythmic relationship.
    if let Some(r) = pool.iter().find(|r| r.simple_ratio.is_some_and(|s| s.num != s.den && s.deviation < 0.06)) {
        let s = r.simple_ratio.expect("checked");
        let mut c = with_pair(base, r);
        c.counter = CounterConfig::Independent { frequency_ratio: Some(Ratio::new(s.num, s.den)) };
        c.secondary.rhythm = RhythmSpec::Straight;
        c.secondary.instrument = InstrumentSpec::fm_metallic();
        drafts.push((CandidateCategory::Polyrhythmic, (*r).clone(), c, String::new(), 1.0));
    }

    // 4. Common phrase duration.
    if let Some(p) = closest.phrase {
        let mut c = with_pair(base, &closest);
        c.primary.rhythm = RhythmSpec::Straight;
        c.primary.source.frequency_a = Some(base.bpm_a / 60.0);
        c.primary.source.frequency_b = Some(base.bpm_b / 60.0);
        let phrase = p.beats_a as f64 * 60.0 / base.bpm_a;
        let tl = &mut c.timeline;
        let end = tl.morph_end.min(tl.duration);
        let mut m = ((tl.morph_end - tl.morph_start) / phrase).round().max(1.0);
        while m > 0.0 && m * phrase > end + 1e-9 {
            m -= 1.0;
        }
        if m > 0.0 {
            tl.morph_start = end - m * phrase;
            tl.morph_end = end;
            tl.b_launch = end;
        }
        c.counter = CounterConfig::Locked { ratio: Ratio::new(3, 4), rotation: 0 };
        let why = format!(
            " The bridge pulses on the beat and its morph spans {} phrase(s) of {} beats at {:.0} BPM ({:.3} s), which lasts as long as {} beats at {:.0} BPM ({:.3} s).",
            m, p.beats_a, base.bpm_a, p.seconds_a, p.beats_b, base.bpm_b, p.seconds_b
        );
        drafts.push((CandidateCategory::PhraseDuration, closest.clone(), c, why, 1.0));
    }

    // 5. Minimal percussive bridge.
    {
        let mut c = with_pair(base, &closest);
        c.primary.instrument = InstrumentSpec::noise_perc();
        c.primary.rhythm = RhythmSpec::Straight;
        c.primary.pitch = PitchSpec::Percussion { note: 37 };
        c.primary.gain_db = -12.0;
        let tl = c.timeline.clone();
        c.primary.entrance = (tl.morph_start - 1.0).max(0.0);
        c.primary.exit = (tl.morph_end + 2.0).min(tl.duration);
        c.secondary.instrument = InstrumentSpec::hi_hat();
        c.secondary.pitch = PitchSpec::Percussion { note: 42 };
        c.secondary.entrance = tl.morph_start;
        c.secondary.exit = (tl.morph_end + 2.0).min(tl.duration);
        c.counter = CounterConfig::Locked { ratio: Ratio::new(1, 2), rotation: 0 };
        drafts.push((
            CandidateCategory::MinimalPercussive,
            closest.clone(),
            c,
            " A minimal, unpitched bridge: only the morph itself is marked.".into(),
            0.9,
        ));
    }

    // Variants until there are at least three distinct candidates.
    let variants: [(Ratio, Option<InstrumentKind>); 3] = [(Ratio::new(1, 3), None), (Ratio::new(3, 4), Some(InstrumentKind::Sine)), (Ratio::new(1, 2), None)];
    let mut extra = pool.iter().filter(|r| r.id != closest.id).cycle().take(pool.len().max(1) * 3);
    for (ratio, instr) in variants {
        let r = extra.next().copied().unwrap_or(&closest);
        let mut c = with_pair(base, r);
        c.counter = CounterConfig::Locked { ratio, rotation: 1 };
        if let Some(k) = instr {
            c.primary.instrument = InstrumentSpec::for_kind(k);
        }
        drafts.push((CandidateCategory::ClosestFrequency, r.clone(), c, " A variation on the closest match.".into(), 0.95));
    }

    let mut out: Vec<Candidate> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let primary_count = drafts.len() - 3;
    for (i, (category, rel, mut config, why, factor)) in drafts.into_iter().enumerate() {
        if out.len() >= opts.max_candidates.max(1) || (i >= primary_count && out.len() >= 3) {
            break;
        }
        respect_locks(&mut config, base);
        if !seen.insert(key(&config)) {
            continue;
        }
        let breakdown: ScoreBreakdown = crate::scoring::score_relationship(
            rel.log_distance,
            rel.simple_ratio.as_ref(),
            rel.phase_score,
            match (a.component(&rel.component_a), b.component(&rel.component_b)) {
                (Some(x), Some(y)) if x.accent_pattern.is_some() && y.accent_pattern.is_some() => Some(rel.accent_score),
                _ => None,
            },
            a.component(&rel.component_a).map(|c| c.strength).unwrap_or(1.0),
            b.component(&rel.component_b).map(|c| c.strength).unwrap_or(1.0),
            None,
        );
        let n = out.len() + 1;
        config.name = format!("Candidate {n}: {}", category.label());
        let explanation = format!("{}{}{}", rel.explanation, why, counter_sentence(&config));
        out.push(Candidate {
            id: format!("cand_{n}"),
            category,
            title: format!("{}: {:.2} Hz → {:.2} Hz", category.label(), rel.freq_a, rel.freq_b),
            explanation,
            score: rel.score * factor,
            breakdown,
            relationship: Some(rel),
            config,
            metrics: None,
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use crate::{compose, known_demo_analyses};

    #[test]
    fn demo_candidates_are_distinct_and_compose() {
        let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
        let base = TransitionConfig::default();
        let cands = generate_candidates(&a, &b, &base, &CandidateOptions::default());
        assert!(cands.len() >= 3, "{}", cands.len());
        let mut ids = std::collections::HashSet::new();
        let mut cats = std::collections::HashSet::new();
        for c in &cands {
            assert!(ids.insert(c.id.clone()));
            cats.insert(c.category);
            assert!(c.explanation.contains("Hz"), "{}", c.explanation);
            let plan = compose(&c.config, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap_or_else(|e| panic!("{}: {e}", c.title));
            assert!(!plan.voices[0].cycles.is_empty());
        }
        assert!(cats.len() >= 3);
    }

    #[test]
    fn locks_are_respected() {
        let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
        let mut base = TransitionConfig::default();
        base.locks.primary = true;
        base.primary.gain_db = -3.0;
        for c in generate_candidates(&a, &b, &base, &CandidateOptions::default()) {
            assert_eq!(c.config.primary, base.primary, "{}", c.title);
        }
        let mut base = TransitionConfig::default();
        base.locks.duration = true;
        for c in generate_candidates(&a, &b, &base, &CandidateOptions::default()) {
            assert_eq!(c.config.timeline, base.timeline);
        }
    }

    #[test]
    fn no_components_no_candidates() {
        let empty = AnalysisResult::default();
        assert!(generate_candidates(&empty, &empty, &TransitionConfig::default(), &CandidateOptions::default()).is_empty());
    }
}

/// Single-bridge candidates: variations of the same rhythmic relationship
/// (step count via the grid offset, rotation, a shorter relationship), each
/// with descriptive metrics. Maximum alignment with a source is not treated
/// as better: some independence is the point.
pub fn single_candidates(a: &AnalysisResult, b: &AnalysisResult, base: &TransitionConfig, opts: &CandidateOptions) -> Vec<Candidate> {
    use crate::single::{bridge_metrics, compose_single, single_bridge};
    let (la, lb) = opts.track_lengths;
    let Ok(plan0) = compose_single(base, Some(a), Some(b), la, lb) else { return Vec::new() };
    let Some(s0) = plan0.single.clone() else { return Vec::new() };
    let locks = base.locks;
    let mut drafts: Vec<(CandidateCategory, TransitionConfig, String)> = Vec::new();
    let with = |f: &dyn Fn(&mut TransitionConfig)| {
        let mut c = base.clone();
        c.single.steps = None;
        f(&mut c);
        if locks.rotation {
            c.single.rotation = base.single.rotation;
        }
        if locks.pulses {
            c.single.pulses = base.single.pulses;
        }
        if locks.steps {
            c.single.steps = base.single.steps;
            c.single.grid_offset = base.single.grid_offset;
        }
        c
    };
    for off in [0, 3, 5, 7, 9] {
        let why = if off == 0 {
            "The relationship itself: every note on Track A's grid.".to_string()
        } else {
            format!("Grid offset {off}: the same pulses and cycle on a {}-step grid of its own.", s0.base_steps as i32 + off)
        };
        drafts.push((CandidateCategory::GridVariation, with(&|c| c.single.grid_offset = off), why));
    }
    let rot = (s0.steps / 4) as i32;
    drafts.push((
        CandidateCategory::RotationVariation,
        with(&|c| c.single.rotation = base.single.rotation + rot),
        format!("Rotated by {rot} steps: different onset positions, same pulses and cycle."),
    ));
    if let Some(short) = s0.approximations.iter().rev().find(|x| x.steps * 2 <= s0.base_steps && x.error <= 0.02) {
        let (k, n) = (short.pulses, short.steps);
        drafts.push((
            CandidateCategory::ShorterRelationship,
            with(&|c| {
                c.single.pulses = Some(k);
                c.single.base_steps = Some(n);
            }),
            format!("A shorter relationship {k}/{n} ({:.2} % from Track B's rate) repeats sooner.", short.error * 100.0),
        ));
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (category, mut config, why) in drafts {
        let Ok(s) = single_bridge(&config, None, None).or_else(|_| single_bridge(base, None, None)) else { continue };
        let Ok(plan) = compose_single(&config, Some(a), Some(b), la, lb) else { continue };
        let ps = plan.single.clone().unwrap_or(s);
        if !seen.insert((ps.pulses, ps.steps, ps.rotation, (ps.cycle_seconds * 1e6).round() as i64)) {
            continue;
        }
        let m = bridge_metrics(&plan, 0.02);
        let n = out.len() + 1;
        let pattern = if ps.rotation != 0 { format!("E({},{}) rot {}", ps.pulses, ps.steps, ps.rotation) } else { format!("E({},{})", ps.pulses, ps.steps) };
        config.name = format!("Candidate {n}: {pattern}");
        let metrics_text = m
            .as_ref()
            .map(|m| {
                format!(
                    " {:.0} % of notes within 20 ms of Track A's reference, {:.0} % of Track B's; intervals {:.0}–{:.0} ms ({} kinds); repeats every {:.2} s.",
                    m.near_a * 100.0,
                    m.near_b * 100.0,
                    m.ioi_min * 1000.0,
                    m.ioi_max * 1000.0,
                    m.ioi_kinds,
                    m.repeat_seconds
                )
            })
            .unwrap_or_default();
        out.push(Candidate {
            id: format!("cand_{n}"),
            category,
            title: format!("{pattern} · {:.2} s cycle · {:.3} Hz", ps.cycle_seconds, ps.bridge_hz),
            explanation: format!("{why}{metrics_text}"),
            score: 1.0 - ps.error.min(1.0),
            breakdown: rb_core::ScoreBreakdown::default(),
            relationship: None,
            config,
            metrics: m,
        });
    }
    out
}

#[cfg(test)]
mod single_candidate_tests {
    use super::*;
    use crate::known_demo_analyses;

    #[test]
    fn variations_of_one_relationship() {
        let base = TransitionConfig::single_bridge_demo(120.0, 170.0);
        let (la, lb) = base.demo_track_lengths();
        let (a, b) = known_demo_analyses(120.0, 170.0, la.max(lb));
        let opts = CandidateOptions { track_lengths: (Some(la), Some(lb)), ..Default::default() };
        let c = generate_candidates(&a, &b, &base, &opts);
        let titles: Vec<&str> = c.iter().map(|c| c.title.as_str()).collect();
        for p in ["E(17,36)", "E(17,39)", "E(17,41)", "E(17,43)", "E(17,45)"] {
            assert!(titles.iter().any(|t| t.starts_with(p)), "{p} missing from {titles:?}");
        }
        assert!(c.iter().all(|c| c.metrics.is_some()));
        assert!(c.iter().filter(|c| c.category == CandidateCategory::GridVariation).all(|c| c.title.contains("6.00 s cycle")));
        assert!(c.iter().any(|c| c.category == CandidateCategory::RotationVariation));
        assert!(c.iter().any(|c| c.category == CandidateCategory::ShorterRelationship));
    }
}
