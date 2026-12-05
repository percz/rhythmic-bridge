//! Choosing the rhythmic frequencies a voice morphs between and mapping the
//! source tracks' pulses and beats onto the audition timeline.

use crate::relationships::relationships;
use crate::CONFIDENT;
use rb_core::{
    best_subdivision, AnalysisResult, Pattern, PatternKind, RbError, RbResult, Region, RhythmicComponent, TransitionConfig, VoiceConfig, DEFAULT_SUBDIVISIONS,
};
use rb_rhythm::extracted_pattern;

/// Everything `compose` needs about the source side of one voice.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSource {
    pub component_a: Option<RhythmicComponent>,
    pub component_b: Option<RhythmicComponent>,
    /// Rhythmic frequency (Hz) at the start and the end of the morph.
    pub freq_a: f64,
    pub freq_b: f64,
    /// Pulses of the chosen Track A rhythm on the timeline.
    pub pulse_times_a: Vec<f64>,
    /// Pulses of the chosen Track B rhythm on the timeline (from its launch).
    pub pulse_times_b: Vec<f64>,
    /// Track A's beat grid on the timeline (start alignment reference).
    pub beat_times_a: Vec<f64>,
    pub extracted_a: Option<Pattern>,
    pub extracted_b: Option<Pattern>,
    /// Plain-English description of how the frequencies were chosen.
    pub how: String,
}

fn confident(c: &RhythmicComponent) -> bool {
    c.confidence >= CONFIDENT && c.harmonic_of.is_none() && c.frequency_hz.is_finite() && c.frequency_hz > 0.0
}

fn strongest(a: &AnalysisResult) -> Option<&RhythmicComponent> {
    a.components
        .iter()
        .filter(|c| confident(c))
        .max_by(|x, y| (x.strength * x.confidence).partial_cmp(&(y.strength * y.confidence)).unwrap_or(std::cmp::Ordering::Equal))
}

/// Times `anchor + k / freq` inside `[lo, hi)`.
pub(crate) fn grid(anchor: f64, freq: f64, lo: f64, hi: f64) -> Vec<f64> {
    if !(freq > 0.0) || !anchor.is_finite() || hi <= lo {
        return Vec::new();
    }
    let p = 1.0 / freq;
    let mut k = ((lo - anchor) / p).ceil() as i64;
    let mut out = Vec::new();
    loop {
        let t = anchor + k as f64 * p;
        if t >= hi || out.len() > 200_000 {
            break;
        }
        if t >= lo {
            out.push(t);
        }
        k += 1;
    }
    out
}

fn check_explicit(name: &str, f: f64) -> RbResult<f64> {
    if f.is_finite() && f > 0.0 {
        Ok(f)
    } else {
        Err(RbError::invalid(format!("{name} must be a positive frequency in Hz, got {f}")))
    }
}

fn lookup<'a>(analysis: Option<&'a AnalysisResult>, id: &str, track: &str) -> RbResult<&'a RhythmicComponent> {
    analysis
        .and_then(|a| a.component(id))
        .ok_or_else(|| RbError::NotFound(format!("component \"{id}\" was not found in the {track} analysis")))
}

fn extracted(c: &RhythmicComponent, bar_len: f64, start: f64) -> Option<Pattern> {
    if c.onsets.is_empty() || !(bar_len > 0.0) {
        return None;
    }
    let mut p = extracted_pattern(&c.onsets, start, bar_len, 16);
    p.kind = PatternKind::Extracted { component_id: c.id.clone() };
    Some(p)
}

/// Resolve the frequencies, pulses, beats and extracted patterns for `voice`.
///
/// Precedence per side: explicit `voice.source.frequency_x` > the component
/// named by `voice.source.component_x` > the best relationship between the
/// two analyses > the strongest confident component of that analysis > a
/// subdivision fallback (A: eighth-note triplets of BPM A; B: the subdivision
/// of BPM B closest to A's frequency).
pub fn resolve_source(
    config: &TransitionConfig,
    voice: &VoiceConfig,
    a: Option<&AnalysisResult>,
    b: Option<&AnalysisResult>,
    track_a_len: Option<f64>,
    track_b_len: Option<f64>,
) -> RbResult<ResolvedSource> {
    let tl = &config.timeline;
    let total = tl.total_duration();
    let src = &voice.source;

    // Best automatic pair, computed once.
    let auto_pair = match (a, b) {
        (Some(aa), Some(bb)) if aa.components.iter().any(confident) && bb.components.iter().any(confident) => relationships(aa, bb, config.bpm_a, config.bpm_b)
            .into_iter()
            .find(|r| aa.component(&r.component_a).is_some_and(confident) && bb.component(&r.component_b).is_some_and(confident)),
        _ => None,
    };

    let mut how = Vec::new();
    // ---- Track A side
    let (comp_a, mut freq_a) = if let Some(f) = src.frequency_a {
        how.push(format!("Track A: manual frequency {f:.3} Hz."));
        (src.component_a.as_deref().map(|id| lookup(a, id, "Track A")).transpose()?.cloned(), check_explicit("frequency_a", f)?)
    } else if let Some(id) = src.component_a.as_deref() {
        let c = lookup(a, id, "Track A")?;
        how.push(format!("Track A: selected component {} ({:.3} Hz).", c.id, c.frequency_hz));
        (Some(c.clone()), c.frequency_hz)
    } else if let Some(r) = auto_pair.as_ref() {
        let c = a.and_then(|x| x.component(&r.component_a)).cloned();
        how.push(format!("Track A: best relationship picked {} ({:.3} Hz).", r.component_a, r.freq_a));
        (c, r.freq_a)
    } else if let Some(c) = a.and_then(strongest) {
        how.push(format!("Track A: strongest confident component {} ({:.3} Hz).", c.id, c.frequency_hz));
        (Some(c.clone()), c.frequency_hz)
    } else {
        how.push(format!("Track A: no confident rhythm detected, falling back to eighth-note triplets of {:.1} BPM.", config.bpm_a));
        (None, 3.0 * config.bpm_a / 60.0)
    };
    if !(freq_a > 0.0) || !freq_a.is_finite() {
        freq_a = 3.0 * config.bpm_a / 60.0;
    }

    // ---- Track B side
    let (comp_b, freq_b) = if let Some(f) = src.frequency_b {
        how.push(format!("Track B: manual frequency {f:.3} Hz."));
        (src.component_b.as_deref().map(|id| lookup(b, id, "Track B")).transpose()?.cloned(), check_explicit("frequency_b", f)?)
    } else if let Some(id) = src.component_b.as_deref() {
        let c = lookup(b, id, "Track B")?;
        how.push(format!("Track B: selected component {} ({:.3} Hz).", c.id, c.frequency_hz));
        (Some(c.clone()), c.frequency_hz)
    } else if let Some(r) = auto_pair.as_ref() {
        let c = b.and_then(|x| x.component(&r.component_b)).cloned();
        how.push(format!("Track B: best relationship picked {} ({:.3} Hz).", r.component_b, r.freq_b));
        (c, r.freq_b)
    } else if let Some(c) = b.and_then(strongest) {
        how.push(format!("Track B: strongest confident component {} ({:.3} Hz).", c.id, c.frequency_hz));
        (Some(c.clone()), c.frequency_hz)
    } else {
        let m = best_subdivision(config.bpm_b, freq_a, &DEFAULT_SUBDIVISIONS)
            .ok_or_else(|| RbError::invalid("bpm_b must be positive"))?;
        how.push(format!(
            "Track B: no confident rhythm detected, falling back to {} pulses per beat of {:.1} BPM ({:.3} Hz), the subdivision closest to Track A.",
            m.subdivision, config.bpm_b, m.frequency_hz
        ));
        (None, m.frequency_hz)
    };

    // ---- Timeline mapping
    let region_a = a.map(|x| x.region).unwrap_or_else(|| tl.analysis_region_a(track_a_len, config.bpm_a));
    let region_b = b.map(|x| x.region).unwrap_or_else(|| tl.analysis_region_b(track_b_len, config.bpm_b));
    let offset_a = tl.a_to_timeline(region_a.start, track_a_len);
    let offset_b = tl.b_to_timeline(region_b.start);
    let beat_phase = |x: Option<&AnalysisResult>| x.and_then(|r| r.bpm.as_ref()).map(|e| e.beat_phase_seconds);
    let explicit_a = src.frequency_a.is_some();
    let explicit_b = src.frequency_b.is_some();

    let pulse_times_a = match (&comp_a, explicit_a) {
        (Some(c), false) => c.pulse_times(offset_a, (-c.period_seconds(), total)),
        _ => match beat_phase(a) {
            Some(ph) => grid(offset_a + ph, freq_a, -1.0 / freq_a, total),
            None => grid(tl.transition_start(), freq_a, -1.0 / freq_a, total),
        },
    };
    let pulse_times_b = match (&comp_b, explicit_b) {
        (Some(c), false) => c.pulse_times(offset_b, (0.0, total)),
        _ => match beat_phase(b) {
            Some(ph) => grid(offset_b + ph, freq_b, 0.0, total),
            None => grid(tl.b_launch_abs(), freq_b, 0.0, total),
        },
    };
    let beat_times_a = match a.and_then(|r| r.bpm.as_ref()) {
        Some(e) if config.bpm_a > 0.0 => {
            let period = 60.0 / config.bpm_a;
            let mut anchor = offset_a + e.beat_phase_seconds;
            // The selected component's phase is usually more precise than the
            // tempo estimate's beat phase: snap the beat grid onto its nearest
            // pulse so the bridge starts exactly on Track A's rhythm.
            if let (Some(c), false) = (&comp_a, explicit_a) {
                let p = c.period_seconds();
                if p.is_finite() && p > 0.0 && p <= period {
                    let base = offset_a + c.phase_seconds;
                    anchor = base + ((anchor - base) / p).round() * p;
                }
            }
            grid(anchor, 1.0 / period, -period, total)
        }
        _ => pulse_times_a.clone(),
    };

    let bar = |bpm: f64| config.morph.bar_beats * 60.0 / bpm;
    let extracted_a = comp_a.as_ref().and_then(|c| extracted(c, bar(config.bpm_a), beat_phase(a).unwrap_or(0.0)));
    let extracted_b = comp_b.as_ref().and_then(|c| extracted(c, bar(config.bpm_b), beat_phase(b).unwrap_or(0.0)));

    Ok(ResolvedSource {
        component_a: comp_a,
        component_b: comp_b,
        freq_a,
        freq_b,
        pulse_times_a,
        pulse_times_b,
        beat_times_a,
        extracted_a,
        extracted_b,
        how: how.join(" "),
    })
}

/// The region a track was (or would be) analysed over.
pub fn analysis_region(config: &TransitionConfig, a_side: bool, analysis: Option<&AnalysisResult>, len: Option<f64>) -> Region {
    match analysis {
        Some(r) => r.region,
        None if a_side => config.timeline.analysis_region_a(len, config.bpm_a),
        None => config.timeline.analysis_region_b(len, config.bpm_b),
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use rb_core::{BpmEstimate, SourceRef, TrackId};

    #[test]
    fn maps_component_pulses_onto_the_timeline() {
        // 100 s track A, default timeline: transition at 84 s, timeline zero at A time 76 s.
        let cfg = TransitionConfig::default();
        let mut comp = RhythmicComponent::new("a_x", SourceRef::track(TrackId::A), "kick", 2.0);
        comp.phase_seconds = 0.25;
        comp.confidence = 1.0;
        let a = AnalysisResult {
            region: Region::new(60.0, 92.0),
            components: vec![comp],
            bpm: Some(BpmEstimate { bpm: 120.0, confidence: 1.0, beat_phase_seconds: 0.1, candidates: vec![] }),
            ..Default::default()
        };
        let r = resolve_source(&cfg, &cfg.primary, Some(&a), None, Some(100.0), None).unwrap();
        // Region start 60 s is timeline −16; pulses at −15.75 + 0.5 k.
        assert!(r.pulse_times_a.iter().any(|t| (t - 0.25).abs() < 1e-9));
        assert!(r.pulse_times_a.iter().any(|t| (t - 8.25).abs() < 1e-9));
        assert!(r.pulse_times_a.iter().all(|t| ((t - 0.25) / 0.5 - ((t - 0.25) / 0.5).round()).abs() < 1e-9));
        // The beat phase (0.1 s) snaps onto the component's nearest pulse (0.25 s).
        assert!(r.beat_times_a.iter().any(|t| (t - 8.25).abs() < 1e-9));
        assert!(!r.beat_times_a.iter().any(|t| (t - 8.1).abs() < 1e-9));
        assert!((r.freq_a - 2.0).abs() < 1e-12);
    }

    #[test]
    fn precedence_and_errors() {
        let (a, b) = crate::known_demo_analyses(120.0, 170.0, 32.0);
        let mut cfg = TransitionConfig::default();
        cfg.primary.source.frequency_a = Some(4.5);
        cfg.primary.source.component_b = Some("b_kick".into());
        let r = resolve_source(&cfg, &cfg.primary, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap();
        assert_eq!(r.freq_a, 4.5);
        assert!((r.freq_b - 170.0 / 60.0).abs() < 1e-9);
        cfg.primary.source.component_b = Some("nope".into());
        assert!(matches!(resolve_source(&cfg, &cfg.primary, Some(&a), Some(&b), None, None), Err(RbError::NotFound(_))));
        cfg.primary.source.component_b = None;
        cfg.primary.source.frequency_a = Some(f64::NAN);
        assert!(resolve_source(&cfg, &cfg.primary, Some(&a), Some(&b), None, None).is_err());
    }

    #[test]
    fn subdivision_fallback() {
        let cfg = TransitionConfig::default();
        let r = resolve_source(&cfg, &cfg.primary, None, None, None, None).unwrap();
        assert!((r.freq_a - 6.0).abs() < 1e-12);
        assert!((r.freq_b - 170.0 / 30.0).abs() < 1e-9);
        assert!(r.how.contains("falling back"));
        assert!(r.pulse_times_b.iter().any(|t| (t - 20.0).abs() < 1e-9));
    }
}
