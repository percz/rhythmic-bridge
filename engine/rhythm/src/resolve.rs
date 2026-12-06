//! Resolving a voice's `RhythmSpec` into the concrete pattern for one cycle.

use crate::extracted::resample_pattern;
use crate::patterns::{apply_accents, euclidean, polymetric, rotate, straight};
use crate::smooth::smooth_pattern;
use crate::MAX_STEPS;
use rb_core::{MorphState, Pattern, PatternKind, RbError, RbResult, RhythmSpec, TrackId, VoiceConfig};

/// Extra material a rhythm spec may need.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PatternContext {
    /// Bar pattern extracted from the selected Track A component.
    pub extracted_a: Option<Pattern>,
    /// Bar pattern extracted from the selected Track B component.
    pub extracted_b: Option<Pattern>,
    /// Custom pattern override (falls back to `VoiceConfig::custom_pattern`).
    pub custom: Option<Pattern>,
    /// Beats in the virtual bar (4 by default).
    pub bar_beats: f64,
    /// Smooth pattern changes (`MorphConfig::smooth_pattern`): `Some` turns
    /// them on, with the (pulses, steps) of the automatic Euclidean pattern
    /// at the start and at the end of the morph.
    pub smooth_ends: Option<[(u32, u32); 2]>,
}

impl Default for PatternContext {
    fn default() -> Self {
        PatternContext { extracted_a: None, extracted_b: None, custom: None, bar_beats: 4.0, smooth_ends: None }
    }
}

/// The pattern for one cycle plus the numbers that define the cycle's timing.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResolvedPattern {
    /// The steps to play (rotation and accents already applied).
    pub pattern: Pattern,
    /// Number of active steps.
    pub pulses: u32,
    /// Number of steps N of `pattern`.
    pub steps: u32,
    /// Effective rotation in `0..steps` (spec rotation plus the voice's).
    pub rotation: i32,
    /// The pulse frequency this cycle realises. Equal to the morph frequency
    /// for every spec that follows the master clock; `Subdivision` and
    /// `Polymetric` derive their own from the virtual BPM.
    pub frequency_hz: f64,
    /// Master-phase pulses spanned by one cycle, so that the cycle lasts
    /// `cycle_pulses / frequency_hz`. Normally equal to `pulses`.
    pub cycle_pulses: u32,
}

/// A smoothed pattern keeps the Euclidean name when it is that pattern.
fn named(smooth: Pattern, euclid: &Pattern) -> Pattern {
    if smooth.steps.iter().map(|s| s.active).eq(euclid.steps.iter().map(|s| s.active)) {
        euclid.clone()
    } else {
        smooth
    }
}

fn lerp_round(a: f64, b: f64, p: f64) -> f64 {
    (a + (b - a) * p.clamp(0.0, 1.0)).round()
}

/// Resolve `spec` for the morph `state` at a cycle start.
///
/// * `AutoEuclidean`: `K = state.pulses`, `N = state.steps`, then the voice's
///   `steps_override` / `pulses_override` (K clamped to N).
/// * `FixedEuclidean`: as given.
/// * `EuclideanMorph`: K, N and rotation interpolated by `state.progress` and rounded.
/// * `Extracted`: the extracted bar of the chosen track, resampled to the
///   requested step count; the cycle still spans one virtual bar
///   (`cycle_pulses = state.pulses`).
/// * `Straight`: `K = N = state.pulses`.
/// * `Subdivision`: `per_beat` pulses per virtual beat, `K = N = round(per_beat · bar_beats)`,
///   frequency `per_beat · bpm / 60`.
/// * `Polymetric`: `pulses` in `steps` steps spanning `beats` virtual beats.
/// * `Custom`: `ctx.custom`, else the voice's `custom_pattern`.
///
/// `voice.rotation` is applied on top, then the voice's accent mode (generated
/// kinds only: extracted and custom patterns keep their own accents).
pub fn resolve_pattern(spec: &RhythmSpec, state: &MorphState, voice: &VoiceConfig, ctx: &PatternContext) -> RbResult<ResolvedPattern> {
    let bar_beats = if ctx.bar_beats.is_finite() && ctx.bar_beats > 0.0 { ctx.bar_beats } else { 4.0 };
    let state_pulses = state.pulses.max(1);
    let mut keep_accents = false;
    let (pattern, frequency_hz, cycle_pulses): (Pattern, f64, u32) = match spec {
        RhythmSpec::AutoEuclidean => {
            let mut n = state.steps.max(1);
            let mut k = state.pulses;
            if let Some(s) = voice.steps_override {
                n = s.max(1);
            }
            if let Some(p) = voice.pulses_override {
                k = p;
            }
            n = n.min(MAX_STEPS);
            k = k.min(n);
            // Smooth changes: between the two end patterns, one note at a time.
            let smooth = match ctx.smooth_ends {
                Some(ends) if voice.pulses_override.is_none() => {
                    let fit = |(pulses, steps): (u32, u32)| {
                        let steps = voice.steps_override.unwrap_or(steps).clamp(1, MAX_STEPS);
                        (pulses.min(steps), steps)
                    };
                    let ((ka, na), (kb, nb)) = (fit(ends[0]), fit(ends[1]));
                    if na == n && nb == n && ka != kb {
                        smooth_pattern(&euclidean(ka, n, 0)?, &euclidean(kb, n, 0)?, k, state.progress)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            let plain = euclidean(k, n, 0)?;
            (smooth.map_or(plain.clone(), |p| named(p, &plain)), state.frequency_hz, if k == 0 { state_pulses } else { k })
        }
        RhythmSpec::FixedEuclidean { pulses, steps, rotation } => {
            let p = euclidean(*pulses, *steps, *rotation)?;
            (p, state.frequency_hz, if *pulses == 0 { state_pulses } else { *pulses })
        }
        RhythmSpec::EuclideanMorph { start, end } => {
            let p = state.progress;
            let n = (lerp_round(start.steps as f64, end.steps as f64, p) as u32).clamp(1, MAX_STEPS);
            let k = (lerp_round(start.pulses as f64, end.pulses as f64, p) as u32).min(n);
            let r = lerp_round(start.rotation as f64, end.rotation as f64, p) as i32;
            let plain = euclidean(k, n, r)?;
            // Smooth changes: the notes move one at a time from the start
            // pattern to the end pattern (rotations included).
            let smooth = if ctx.smooth_ends.is_some() && start.steps.clamp(1, MAX_STEPS) == n && end.steps.clamp(1, MAX_STEPS) == n {
                smooth_pattern(&euclidean(start.pulses.min(n), n, start.rotation)?, &euclidean(end.pulses.min(n), n, end.rotation)?, k, p)
            } else {
                None
            };
            (smooth.map_or(plain.clone(), |s| named(s, &plain)), state.frequency_hz, if k == 0 { state_pulses } else { k })
        }
        RhythmSpec::Extracted { track, steps } => {
            let src = match track {
                TrackId::A => ctx.extracted_a.as_ref(),
                TrackId::B => ctx.extracted_b.as_ref(),
            }
            .ok_or_else(|| {
                RbError::NotFound(format!(
                    "no extracted onset pattern is available for {}; select a detected component with onsets first",
                    track.label()
                ))
            })?;
            if src.is_empty() {
                return Err(RbError::NotFound(format!("the extracted pattern for {} has no steps", track.label())));
            }
            keep_accents = true;
            (resample_pattern(src, *steps), state.frequency_hz, state_pulses)
        }
        RhythmSpec::Straight => {
            let k = state_pulses.min(MAX_STEPS);
            (straight(k), state.frequency_hz, k)
        }
        RhythmSpec::Subdivision { per_beat } => {
            if *per_beat == 0 {
                return Err(RbError::invalid("subdivision per_beat must be at least 1"));
            }
            let k = ((*per_beat as f64 * bar_beats).round() as u32).clamp(1, MAX_STEPS);
            (straight(k), *per_beat as f64 * state.bpm / 60.0, k)
        }
        RhythmSpec::Polymetric { pulses, steps, beats } => {
            let p = polymetric(*pulses, *steps, *beats)?;
            if !(state.bpm > 0.0) {
                return Err(RbError::invalid("virtual BPM must be positive for a polymetric rhythm"));
            }
            let cycle_len = beats * 60.0 / state.bpm;
            let cp = (*pulses).max(1);
            (p, cp as f64 / cycle_len, cp)
        }
        RhythmSpec::Custom => {
            let src = ctx.custom.as_ref().or(voice.custom_pattern.as_ref()).ok_or_else(|| {
                RbError::NotFound("the rhythm type is Custom but no custom step pattern has been defined".into())
            })?;
            if src.is_empty() || src.len() > MAX_STEPS as usize {
                return Err(RbError::invalid(format!("a custom pattern needs between 1 and {MAX_STEPS} steps")));
            }
            keep_accents = true;
            let mut p = src.clone();
            p.kind = PatternKind::Custom;
            let active = p.pulses();
            (p, state.frequency_hz, if active == 0 { state_pulses } else { active })
        }
    };
    if !(frequency_hz.is_finite() && frequency_hz > 0.0) {
        return Err(RbError::invalid("the rhythmic frequency must be positive"));
    }
    let mut pattern = if voice.rotation != 0 { rotate(&pattern, voice.rotation) } else { pattern };
    let steps = pattern.len() as u32;
    if !keep_accents {
        apply_accents(&mut pattern, voice.accent_mode, steps as f64 / bar_beats);
    }
    let rotation = match &pattern.kind {
        PatternKind::Euclidean { rotation, .. } => *rotation,
        _ => (voice.rotation as i64).rem_euclid(steps.max(1) as i64) as i32,
    };
    Ok(ResolvedPattern { pulses: pattern.pulses(), steps, rotation, frequency_hz, cycle_pulses, pattern })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::{AccentMode, EuclidParams, MorphSpec};

    fn voice() -> VoiceConfig {
        VoiceConfig { accent_mode: AccentMode::None, ..VoiceConfig::primary_default() }
    }

    fn demo_spec() -> MorphSpec {
        MorphSpec::new(120.0, 170.0, 6.0, 170.0 * 2.0 / 60.0)
    }

    #[test]
    fn auto_euclidean_follows_the_morph() {
        let ctx = PatternContext::default();
        let start = resolve_pattern(&RhythmSpec::AutoEuclidean, &demo_spec().state_at(0.0), &voice(), &ctx).unwrap();
        assert_eq!((start.pulses, start.steps, start.cycle_pulses), (12, 16, 12));
        assert_eq!(start.pattern.ascii(), "x.xxx.xxx.xxx.xx");
        assert!((start.frequency_hz - 6.0).abs() < 1e-12);
        let mid = resolve_pattern(&RhythmSpec::AutoEuclidean, &demo_spec().state_at(0.5), &voice(), &ctx).unwrap();
        assert_eq!((mid.pulses, mid.steps), (10, 16));
        let end = resolve_pattern(&RhythmSpec::AutoEuclidean, &demo_spec().state_at(1.0), &voice(), &ctx).unwrap();
        assert_eq!((end.pulses, end.steps), (8, 16));
        assert_eq!(end.pattern.ascii(), "x.x.x.x.x.x.x.x.");
    }

    #[test]
    fn overrides_and_voice_rotation() {
        let ctx = PatternContext::default();
        let mut v = voice();
        v.steps_override = Some(12);
        let r = resolve_pattern(&RhythmSpec::AutoEuclidean, &demo_spec().state_at(0.0), &v, &ctx).unwrap();
        assert_eq!((r.pulses, r.steps), (12, 12));
        v.pulses_override = Some(40); // clamped to N
        let r = resolve_pattern(&RhythmSpec::AutoEuclidean, &demo_spec().state_at(0.0), &v, &ctx).unwrap();
        assert_eq!((r.pulses, r.steps), (12, 12));
        v.pulses_override = Some(0); // silent cycle keeps the bar length
        let r = resolve_pattern(&RhythmSpec::AutoEuclidean, &demo_spec().state_at(0.0), &v, &ctx).unwrap();
        assert_eq!((r.pulses, r.cycle_pulses), (0, 12));
        let mut v = voice();
        v.rotation = 1;
        let r = resolve_pattern(&RhythmSpec::FixedEuclidean { pulses: 3, steps: 8, rotation: 1 }, &demo_spec().state_at(0.0), &v, &ctx).unwrap();
        assert_eq!(r.pattern.ascii(), "x.x..x..");
        assert_eq!(r.rotation, 2);
        assert_eq!(r.cycle_pulses, 3);
    }

    #[test]
    fn fixed_and_morphing_patterns() {
        let ctx = PatternContext::default();
        assert!(resolve_pattern(&RhythmSpec::FixedEuclidean { pulses: 9, steps: 8, rotation: 0 }, &demo_spec().state_at(0.0), &voice(), &ctx).is_err());
        let spec = RhythmSpec::EuclideanMorph {
            start: EuclidParams { pulses: 3, steps: 8, rotation: 0 },
            end: EuclidParams { pulses: 7, steps: 16, rotation: 4 },
        };
        let a = resolve_pattern(&spec, &demo_spec().state_at(0.0), &voice(), &ctx).unwrap();
        let m = resolve_pattern(&spec, &demo_spec().state_at(0.5), &voice(), &ctx).unwrap();
        let b = resolve_pattern(&spec, &demo_spec().state_at(1.0), &voice(), &ctx).unwrap();
        assert_eq!((a.pulses, a.steps, a.rotation), (3, 8, 0));
        assert_eq!((m.pulses, m.steps, m.rotation), (5, 12, 2));
        assert_eq!((b.pulses, b.steps, b.rotation), (7, 16, 4));
    }

    #[test]
    fn straight_subdivision_and_polymetric() {
        let ctx = PatternContext::default();
        let st = demo_spec().state_at(0.0);
        let s = resolve_pattern(&RhythmSpec::Straight, &st, &voice(), &ctx).unwrap();
        assert_eq!((s.pulses, s.steps, s.cycle_pulses), (12, 12, 12));
        let t = resolve_pattern(&RhythmSpec::Subdivision { per_beat: 3 }, &st, &voice(), &ctx).unwrap();
        assert_eq!((t.pulses, t.steps), (12, 12));
        assert!((t.frequency_hz - 6.0).abs() < 1e-12);
        let end = demo_spec().state_at(1.0);
        let t = resolve_pattern(&RhythmSpec::Subdivision { per_beat: 3 }, &end, &voice(), &ctx).unwrap();
        assert!((t.frequency_hz - 8.5).abs() < 1e-12); // triplets of 170 BPM
        assert!(resolve_pattern(&RhythmSpec::Subdivision { per_beat: 0 }, &st, &voice(), &ctx).is_err());
        let p = resolve_pattern(&RhythmSpec::Polymetric { pulses: 5, steps: 10, beats: 3.0 }, &st, &voice(), &ctx).unwrap();
        // 5 pulses over 3 beats at 120 BPM = 1.5 s.
        assert!((p.cycle_pulses as f64 / p.frequency_hz - 1.5).abs() < 1e-12);
        assert_eq!((p.pulses, p.steps), (5, 10));
    }

    #[test]
    fn extracted_and_custom() {
        let st = demo_spec().state_at(0.0);
        let none = PatternContext::default();
        assert!(matches!(resolve_pattern(&RhythmSpec::Extracted { track: TrackId::A, steps: 16 }, &st, &voice(), &none), Err(RbError::NotFound(_))));
        assert!(matches!(resolve_pattern(&RhythmSpec::Custom, &st, &voice(), &none), Err(RbError::NotFound(_))));
        let mut bar = Pattern::from_bools(&[true, false, false, false, true, false, false, false], PatternKind::Extracted { component_id: "a_kick".into() });
        bar.steps[0].accent = true;
        let ctx = PatternContext { extracted_a: Some(bar.clone()), ..Default::default() };
        let mut v = voice();
        v.accent_mode = AccentMode::Alternate; // must not overwrite extracted accents
        let e = resolve_pattern(&RhythmSpec::Extracted { track: TrackId::A, steps: 16 }, &st, &v, &ctx).unwrap();
        assert_eq!(e.steps, 16);
        assert_eq!(e.pulses, 2); // pulses keep their positions on the finer grid
        assert_eq!(e.cycle_pulses, 12); // still one virtual bar of the morph
        assert!(e.pattern.steps[0].accent && e.pattern.steps[8].active && !e.pattern.steps[8].accent);
        let mut v = voice();
        v.custom_pattern = Some(Pattern::from_bools(&[true, true, false], PatternKind::Custom));
        let c = resolve_pattern(&RhythmSpec::Custom, &st, &v, &none).unwrap();
        assert_eq!((c.pulses, c.steps, c.cycle_pulses), (2, 3, 2));
        v.custom_pattern = Some(Pattern::empty(4));
        let c = resolve_pattern(&RhythmSpec::Custom, &st, &v, &none).unwrap();
        assert_eq!((c.pulses, c.cycle_pulses), (0, 12));
        v.custom_pattern = Some(Pattern::default());
        assert!(resolve_pattern(&RhythmSpec::Custom, &st, &v, &none).is_err());
    }

    #[test]
    fn accents_follow_the_voice_mode() {
        let ctx = PatternContext::default();
        let mut v = voice();
        v.accent_mode = AccentMode::Beats;
        let r = resolve_pattern(&RhythmSpec::AutoEuclidean, &demo_spec().state_at(1.0), &v, &ctx).unwrap();
        assert_eq!(r.pattern.ascii(), "X.x.X.x.X.x.X.x.");
    }
}
