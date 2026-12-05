//! Composing the complete transition plan from a configuration.

use crate::mapping::resolve_source;
use crate::nudges::plan_nudges;
use rb_core::{
    AnalysisResult, CounterConfig, Marker, MorphSpec, RbResult, TransitionConfig, TransitionPlan, VoiceEvents, VoiceId,
};
use rb_rhythm::PatternContext;
use rb_sequencer::{build_grid, component_click_events, counter_from_grid, morph_table, voice_from_grid, CounterScheduleRequest, GridRequest};

fn marker(time: f64, label: &str, kind: &str) -> Marker {
    Marker { time, label: label.into(), kind: kind.into() }
}

/// Compose the transition: resolve the source rhythms, build the primary
/// voice's grid on the phase-continuous master clock, schedule both bridge
/// voices, add click representations of the source rhythms, the morph table,
/// markers, nudge suggestions and explanatory notes.
pub fn compose(
    config: &TransitionConfig,
    a: Option<&AnalysisResult>,
    b: Option<&AnalysisResult>,
    track_a_len: Option<f64>,
    track_b_len: Option<f64>,
) -> RbResult<TransitionPlan> {
    let config = &config.normalized();
    config.validate()?;
    if config.algorithm == rb_core::BridgeAlgorithm::SingleEuclidean {
        return crate::single::compose_single(config, a, b, track_a_len, track_b_len);
    }
    let tl = &config.timeline;
    let total = tl.total_duration();
    let src = resolve_source(config, &config.primary, a, b, track_a_len, track_b_len)?;
    let morph = MorphSpec {
        bpm_a: config.bpm_a,
        bpm_b: config.bpm_b,
        freq_a: src.freq_a,
        freq_b: src.freq_b,
        curve: config.morph.curve.clone(),
        min_steps: config.morph.min_steps,
        bar_beats: config.morph.bar_beats,
    };
    let morph_window = tl.morph_window_abs();
    let p_win = (tl.abs(config.primary.entrance), tl.abs(config.primary.exit));
    let s_win = (tl.abs(config.secondary.entrance), tl.abs(config.secondary.exit));
    let locked = matches!(config.counter, CounterConfig::Locked { .. });
    let mut grid_window = p_win;
    if locked && config.secondary.enabled {
        grid_window = (p_win.0.min(s_win.0), p_win.1.max(s_win.1));
    }
    let context = PatternContext {
        extracted_a: src.extracted_a.clone(),
        extracted_b: src.extracted_b.clone(),
        custom: config.primary.custom_pattern.clone(),
        bar_beats: config.morph.bar_beats,
    };
    let grid = build_grid(&GridRequest {
        voice: VoiceId::Primary,
        config: config.primary.clone(),
        morph: morph.clone(),
        morph_window,
        grid_window,
        align_start: src.beat_times_a.clone(),
        align_end: src.pulse_times_b.clone(),
        context: context.clone(),
        end_phase_correction: config.morph.end_phase_correction,
    })?;
    let mut primary = voice_from_grid(&grid, &config.primary, VoiceId::Primary, p_win, config.seed)?;

    let mut notes = vec![src.how.clone()];
    // Follow the tracks' notes (the same settings as the single bridge):
    // every voice with a fixed pitch plays Track A's notes, then Track B's.
    let fixed = |v: &rb_core::VoiceConfig| match v.pitch {
        rb_core::PitchSpec::Fixed { note } => Some(note),
        _ => None,
    };
    let follow = crate::harmony::follow_tracks(config, a, b, track_a_len);
    let mut note_follow = None;
    if let (Some(f), Some(note)) = (&follow, fixed(&config.primary)) {
        f.apply(&mut primary, note);
        notes.push(f.explanation(note));
        note_follow = Some(f.summary(note));
    } else if config.single.follow_tracks && fixed(&config.primary).is_some() {
        notes.push(crate::harmony::NO_PITCH_ANALYSIS.to_string());
    }
    let secondary_context = PatternContext { custom: config.secondary.custom_pattern.clone(), ..context };
    let (secondary, secondary_actual_ratio) = match &config.counter {
        CounterConfig::Locked { ratio, rotation } => {
            let s = counter_from_grid(
                &grid,
                &CounterScheduleRequest {
                    config: config.secondary.clone(),
                    ratio: *ratio,
                    rotation: *rotation,
                    window: s_win,
                    seed: config.seed.wrapping_add(1),
                    context: secondary_context,
                },
            )?;
            let actual = match (primary.cycles.first(), s.cycles.first()) {
                (Some(p), Some(c)) if p.pulses > 0 => Some(c.pulses as f64 / p.pulses as f64),
                _ => None,
            };
            notes.push(format!(
                "Counter voice locked to the primary grid at {} (requested {:.3}{}), rotation {}.",
                ratio.label(),
                ratio.value(),
                actual.map(|r| format!(", actual {r:.3} at the start")).unwrap_or_default(),
                rotation
            ));
            (s, actual)
        }
        CounterConfig::Independent { frequency_ratio } => {
            let (spec, align_end, how) = match frequency_ratio {
                Some(r) => (
                    MorphSpec { freq_a: src.freq_a * r.value(), freq_b: src.freq_b * r.value(), ..morph.clone() },
                    Vec::new(),
                    format!("Counter voice runs its own clock at {} of the primary frequency.", r.label()),
                ),
                None => {
                    let s2 = resolve_source(config, &config.secondary, a, b, track_a_len, track_b_len)?;
                    (MorphSpec { freq_a: s2.freq_a, freq_b: s2.freq_b, ..morph.clone() }, s2.pulse_times_b, format!("Counter voice runs its own clock. {}", s2.how))
                }
            };
            notes.push(how);
            let g2 = build_grid(&GridRequest {
                voice: VoiceId::Secondary,
                config: config.secondary.clone(),
                morph: spec,
                morph_window,
                grid_window: s_win,
                align_start: src.beat_times_a.clone(),
                align_end,
                context: secondary_context,
                end_phase_correction: config.morph.end_phase_correction,
            })?;
            (voice_from_grid(&g2, &config.secondary, VoiceId::Secondary, s_win, config.seed.wrapping_add(1))?, None)
        }
    };

    let a_end = total.min(tl.abs(tl.gain_a.end_of_sound().unwrap_or(tl.duration)));
    let source_a = VoiceEvents { voice: VoiceId::SourceA, events: component_click_events(&src.pulse_times_a, (0.0, a_end), VoiceId::SourceA, 37, 90), cycles: vec![] };
    let source_b = VoiceEvents {
        voice: VoiceId::SourceB,
        events: component_click_events(&src.pulse_times_b, (tl.b_launch_abs(), total), VoiceId::SourceB, 38, 90),
        cycles: vec![],
    };

    // Markers.
    let mut markers = vec![
        marker(tl.transition_start(), "Transition start", "track"),
        marker(tl.transition_end(), "Transition end", "track"),
        marker(tl.b_launch_abs(), "Track B launch", "track"),
        marker(morph_window.0, "Morph start", "morph"),
        marker(morph_window.1, "Morph end", "morph"),
        marker(p_win.0, "Primary enters", "voice"),
        marker(p_win.1, "Primary exits", "voice"),
        marker(tl.transition_start(), "1 Establish outgoing", "stage"),
        marker(morph_window.0, "3 Morph", "stage"),
        marker(tl.b_launch_abs(), "4 Establish incoming", "stage"),
    ];
    if config.secondary.enabled {
        markers.push(marker(s_win.0, "Secondary enters", "voice"));
        markers.push(marker(s_win.1, "Secondary exits", "voice"));
        markers.push(marker(s_win.0, "2 Introduce secondary", "stage"));
    }
    let mut fade_starts = vec![p_win.1 - config.primary.fade_out.max(0.0)];
    if config.secondary.enabled {
        fade_starts.push(s_win.1 - config.secondary.fade_out.max(0.0));
    }
    let fade = fade_starts.into_iter().fold(f64::INFINITY, f64::min);
    markers.push(marker(fade, "5 Remove layer", "stage"));
    markers.sort_by(|x, y| x.time.partial_cmp(&y.time).unwrap_or(std::cmp::Ordering::Equal));

    // Notes on the musical parameters.
    let s0 = morph.state_at(0.0);
    let s1 = morph.state_at(1.0);
    notes.push(format!(
        "Primary rhythm {:.3} Hz → {:.3} Hz ({:.1} % change); virtual bar K/N {}/{} ({:.3} s) → {}/{} ({:.3} s); curve {}.",
        src.freq_a,
        src.freq_b,
        rb_core::relative_difference(src.freq_a, src.freq_b) * 100.0,
        s0.pulses,
        s0.steps,
        s0.cycle_duration,
        s1.pulses,
        s1.steps,
        s1.cycle_duration,
        config.morph.curve.name()
    ));
    if grid.end_correction_seconds != 0.0 {
        notes.push(format!(
            "End-phase correction: the grid was warped by {:+.1} ms across the morph so the final cycles land on Track B's pulses.",
            grid.end_correction_seconds * 1000.0
        ));
    }

    let mut plan = TransitionPlan {
        config: config.clone(),
        voices: vec![primary, secondary],
        source_a,
        source_b,
        morph_table: morph_table(&grid.clock, 0.0, total, 0.05),
        total_duration: total,
        transition_start: tl.transition_start(),
        markers,
        freq_a: src.freq_a,
        freq_b: src.freq_b,
        secondary_actual_ratio,
        notes,
        single: None,
        gated: Vec::new(),
        note_follow,
    };
    // A pitched counter voice follows too, in its own register.
    if let (Some(f), Some(note)) = (&follow, fixed(&config.secondary)) {
        if let Some(v) = plan.voices.iter_mut().find(|v| v.voice == VoiceId::Secondary) {
            f.apply(v, note);
        }
    }
    for n in plan_nudges(&plan) {
        plan.notes.push(n.note_line());
    }
    Ok(plan)
}

/// Multi-line human-readable summary of a plan (used by the CLI).
pub fn summarize(plan: &TransitionPlan) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "{}: {:.1} → {:.1} BPM, rhythm {:.3} → {:.3} Hz, {:.1} s audition (transition at {:.1} s)\n",
        plan.config.name, plan.config.bpm_a, plan.config.bpm_b, plan.freq_a, plan.freq_b, plan.total_duration, plan.transition_start
    ));
    for v in &plan.voices {
        let first = v.cycles.first().map(|c| c.pattern.describe()).unwrap_or_else(|| "-".into());
        let last = v.cycles.last().map(|c| c.pattern.describe()).unwrap_or_else(|| "-".into());
        s.push_str(&format!("  {}: {} events in {} cycles, {} → {}\n", v.voice.label(), v.events.len(), v.cycles.len(), first, last));
    }
    if let Some(r) = plan.secondary_actual_ratio {
        s.push_str(&format!("  actual counter ratio {r:.3}\n"));
    }
    for n in &plan.notes {
        s.push_str(&format!("  - {n}\n"));
    }
    s
}
