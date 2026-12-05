//! The locked counter-rhythm: a second voice on the primary's own grid.

use crate::events::emit_events;
use crate::grid::{Grid, GridCycle};
use rb_core::{CycleInfo, MorphState, PatternKind, Ratio, RbError, RbResult, RhythmSpec, VoiceConfig, VoiceEvents, VoiceId};
use rb_rhythm::{apply_accents, counter_pulses, euclidean, resolve_pattern, rotate, PatternContext};

/// Definition of a locked counter voice.
#[derive(Clone, Debug)]
pub struct CounterScheduleRequest {
    pub config: VoiceConfig,
    /// `K2 = max(1, round(K1 · ratio))`.
    pub ratio: Ratio,
    /// Rotation of the counter pattern in steps (added to `config.rotation`).
    pub rotation: i32,
    /// Absolute entrance..exit of the counter voice.
    pub window: (f64, f64),
    pub seed: u64,
    pub context: PatternContext,
}

/// Schedule the secondary voice on the primary's grid.
///
/// For every primary cycle the counter uses the same start, duration and
/// step times. With the default `AutoEuclidean` rhythm its pattern is
/// `E(K2, N, rotation)` with `K2 = max(1, round(K1 · ratio))` (clamped to N).
/// Any other rhythm spec is resolved against a morph state rebuilt from the
/// primary cycle (with `pulses = K2`), and its steps are placed by
/// interpolating along the primary's step times, so even a pattern with a
/// different step count stays inside the shared cycle.
pub fn counter_from_grid(grid: &Grid, req: &CounterScheduleRequest) -> RbResult<VoiceEvents> {
    let (w0, w1) = req.window;
    if !(w0.is_finite() && w1.is_finite()) || w1 < w0 {
        return Err(RbError::invalid("the counter voice window must be finite and must not end before it starts"));
    }
    let cfg = &req.config;
    cfg.validate(VoiceId::Secondary.label())?;
    let bar_beats = if req.context.bar_beats.is_finite() && req.context.bar_beats > 0.0 { req.context.bar_beats } else { 4.0 };
    let mut cycles: Vec<GridCycle> = Vec::with_capacity(grid.cycles.len());
    for gc in &grid.cycles {
        let n1 = gc.info.steps.max(1);
        let k2 = counter_pulses(gc.info.pulses.max(1), req.ratio).clamp(1, n1);
        let pattern = match &cfg.rhythm {
            RhythmSpec::AutoEuclidean => {
                let rot = (req.rotation as i64 + cfg.rotation as i64).rem_euclid(n1 as i64) as i32;
                let mut p = euclidean(k2, n1, rot)?;
                apply_accents(&mut p, cfg.accent_mode, n1 as f64 / bar_beats);
                p
            }
            other => {
                let state = MorphState {
                    progress: gc.info.progress,
                    bpm: gc.info.virtual_bpm,
                    frequency_hz: gc.info.frequency_hz,
                    pulses: k2,
                    steps: n1,
                    cycle_duration: gc.info.duration,
                };
                let resolved = resolve_pattern(other, &state, cfg, &req.context)?;
                if req.rotation != 0 {
                    rotate(&resolved.pattern, req.rotation)
                } else {
                    resolved.pattern
                }
            }
        };
        let m = pattern.len().max(1);
        let step_times: Vec<f64> = (0..=m).map(|j| gc.time_at(j as f64 / m as f64)).collect();
        let rotation = match &pattern.kind {
            PatternKind::Euclidean { rotation, .. } => *rotation,
            _ => (req.rotation as i64 + cfg.rotation as i64).rem_euclid(m as i64) as i32,
        };
        let info = CycleInfo {
            voice: VoiceId::Secondary,
            pulses: pattern.pulses(),
            steps: pattern.len() as u32,
            rotation,
            pattern,
            ..gc.info.clone()
        };
        cycles.push(GridCycle { info, step_times });
    }
    Ok(emit_events(VoiceId::Secondary, cfg, &cycles, req.window, req.seed))
}
