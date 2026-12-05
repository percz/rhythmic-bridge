//! Relationships between the rhythmic components of two tracks.

use crate::scoring::{key_compatibility, score_relationship};
use rb_core::{
    closest_simple_ratio, log_distance, phrase_matches, relative_difference, AnalysisResult, BpmRelation, Pattern, PatternKind, PhraseMatch, Relationship,
    RhythmicComponent,
};
use rb_rhythm::{pattern_similarity, resample_pattern};

/// Fraction of a component's onsets that sit within 10 % of a period from its
/// ideal grid `phase + k · period`; 0.5 when it has no onsets.
pub fn grid_regularity(c: &RhythmicComponent) -> f64 {
    let p = c.period_seconds();
    if c.onsets.is_empty() || !p.is_finite() || p <= 0.0 {
        return 0.5;
    }
    let on = c
        .onsets
        .iter()
        .filter(|t| {
            let x = (*t - c.phase_seconds) / p;
            (x - x.round()).abs() <= 0.1
        })
        .count();
    on as f64 / c.onsets.len() as f64
}

/// An accent-weight vector as a 16-step pattern (weights ≥ 0.5 are pulses).
pub fn accent_to_pattern(weights: &[f32]) -> Pattern {
    let bools: Vec<bool> = weights.iter().map(|w| *w >= 0.5).collect();
    resample_pattern(&Pattern::from_bools(&bools, PatternKind::Custom), 16)
}

fn describe(c: &RhythmicComponent, bpm: f64) -> String {
    let rel = c.bpm_relation.clone().unwrap_or_else(|| BpmRelation::describe(c.frequency_hz, bpm));
    format!("a {:.2} Hz repeating component in the {} band ({} at {:.0} BPM)", c.frequency_hz, c.band, rel.label, bpm)
}

fn usable(c: &RhythmicComponent) -> Option<f64> {
    let conf = if c.harmonic_of.is_some() { c.confidence * 0.5 } else { c.confidence };
    let ok = c.confidence >= 0.2 && c.frequency_hz.is_finite() && c.frequency_hz > 0.0;
    ok.then_some(conf)
}

/// Plain-English explanation of one pair.
pub fn explain(ca: &RhythmicComponent, cb: &RhythmicComponent, bpm_a: f64, bpm_b: f64, phrase: Option<&PhraseMatch>) -> String {
    let pct = relative_difference(ca.frequency_hz, cb.frequency_hz) * 100.0;
    let mut s = format!(
        "Track A contains {}. Track B contains {}. The primary voice changes its average frequency by {:.1} %.",
        describe(ca, bpm_a),
        describe(cb, bpm_b),
        pct
    );
    if let Some(r) = closest_simple_ratio(ca.frequency_hz, cb.frequency_hz) {
        if r.num != r.den && r.deviation < 0.06 {
            s.push_str(&format!(" The two rhythms sit close to a {} relationship.", r.label()));
        }
    }
    if let Some(p) = phrase {
        s.push_str(&format!(
            " Phrases align: {} beats at {:.0} BPM last {:.3} s and {} beats at {:.0} BPM last {:.3} s.",
            p.beats_a, bpm_a, p.seconds_a, p.beats_b, bpm_b, p.seconds_b
        ));
    }
    s
}

/// Every pair of components with confidence ≥ 0.2 (harmonics included with
/// halved confidence), scored and sorted best first.
pub fn relationships(a: &AnalysisResult, b: &AnalysisResult, bpm_a: f64, bpm_b: f64) -> Vec<Relationship> {
    let phrase = phrase_matches(bpm_a, bpm_b, 24, 0.03).into_iter().next();
    let harmonic = match (&a.chroma, &b.chroma) {
        (Some(ca), Some(cb)) if ca.key_confidence >= 0.3 && cb.key_confidence >= 0.3 => match (&ca.key, &cb.key) {
            (Some(ka), Some(kb)) => key_compatibility(ka, kb),
            _ => None,
        },
        _ => None,
    };
    let mut out = Vec::new();
    for ca in &a.components {
        let Some(conf_a) = usable(ca) else { continue };
        for cb in &b.components {
            let Some(conf_b) = usable(cb) else { continue };
            let (fa, fb) = (ca.frequency_hz, cb.frequency_hz);
            let ld = log_distance(fa, fb);
            let simple = closest_simple_ratio(fa, fb);
            let phase_score = 0.5 * (grid_regularity(ca) + grid_regularity(cb));
            let accent = match (&ca.accent_pattern, &cb.accent_pattern) {
                (Some(x), Some(y)) => Some(pattern_similarity(&accent_to_pattern(x), &accent_to_pattern(y))),
                _ => None,
            };
            let confidence = (conf_a * conf_b).sqrt();
            let breakdown = score_relationship(ld, simple.as_ref(), phase_score, accent, ca.strength, cb.strength, harmonic);
            out.push(Relationship {
                id: format!("rel_{}_{}", ca.id, cb.id),
                component_a: ca.id.clone(),
                component_b: cb.id.clone(),
                freq_a: fa,
                freq_b: fb,
                ratio: fb / fa,
                log_distance: ld,
                relative_difference: relative_difference(fa, fb),
                simple_ratio: simple,
                phrase,
                phase_score,
                accent_score: accent.unwrap_or(0.5),
                confidence,
                score: breakdown.total * (0.5 + 0.5 * confidence),
                explanation: explain(ca, cb, bpm_a, bpm_b, phrase.as_ref()),
            });
        }
    }
    out.sort_by(|x, y| y.score.partial_cmp(&x.score).unwrap_or(std::cmp::Ordering::Equal).then_with(|| x.id.cmp(&y.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::known_demo_analyses;

    #[test]
    fn demo_best_relationship_is_six_to_five_point_six_seven() {
        let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
        let rels = relationships(&a, &b, 120.0, 170.0);
        assert!(!rels.is_empty());
        let best = &rels[0];
        assert!((best.freq_a - 6.0).abs() < 1e-9, "{best:?}");
        assert!((best.freq_b - 170.0 / 30.0).abs() < 1e-9, "{best:?}");
        assert!(best.explanation.contains("6.00 Hz") && best.explanation.contains("5.67 Hz"), "{}", best.explanation);
        assert!(rels.iter().all(|r| r.simple_ratio.is_some() && r.score.is_finite()));
        assert!(rels.windows(2).all(|w| w[0].score >= w[1].score));
        assert!(best.phrase.is_some());
    }

    #[test]
    fn regularity() {
        let mut c = RhythmicComponent::new("x", Default::default(), "kick", 2.0);
        assert_eq!(grid_regularity(&c), 0.5);
        c.onsets = vec![0.0, 0.5, 1.0, 1.27];
        assert!((grid_regularity(&c) - 0.75).abs() < 1e-12);
    }
}
