//! The locked counter-rhythm: a second voice on the primary's own grid.

use crate::events::emit_events;
use crate::grid::{Grid, GridCycle};
use rb_core::{CycleInfo, MorphState, Pattern, PatternKind, Ratio, RbError, RbResult, RhythmSpec, VoiceConfig, VoiceEvents, VoiceId};
use rb_rhythm::{apply_accents, counter_pulses, euclidean, resolve_pattern, rotate, smooth_pattern, PatternContext};

/// Definition of a locked counter voice.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CounterScheduleRequest {
    /// The counter voice: rhythm spec, rotation, accents, swing, pitch, fades.
    pub config: VoiceConfig,
    /// `K2 = max(1, round(K1 · ratio))`.
    pub ratio: Ratio,
    /// Rotation of the counter pattern in steps (added to `config.rotation`).
    pub rotation: i32,
    /// Absolute entrance..exit of the counter voice.
    pub window: (f64, f64),
    /// Seed of the counter's timing variation and random arpeggios.
    pub seed: u64,
    /// Extracted / custom patterns and `bar_beats` (the virtual bar length
    /// used for `AccentMode::Beats` and non-Euclidean counter specs).
    pub context: PatternContext,
}

/// Validate the request and return the virtual bar length in beats.
fn validate(req: &CounterScheduleRequest) -> RbResult<f64> {
    let (w0, w1) = req.window;
    if !(w0.is_finite() && w1.is_finite()) || w1 < w0 {
        return Err(RbError::invalid("the counter voice window must be finite and must not end before it starts"));
    }
    req.config.validate(VoiceId::Secondary.label())?;
    Ok(if req.context.bar_beats.is_finite() && req.context.bar_beats > 0.0 { req.context.bar_beats } else { 4.0 })
}

/// The counter pattern for one primary cycle.
///
/// With the default `AutoEuclidean` rhythm it is `E(K2, N1, rotation)` with
/// `K2 = max(1, round(K1 · ratio))` clamped to `N1`, accented by the voice's
/// accent mode. Any other rhythm spec is resolved against a morph state
/// rebuilt from the primary cycle (`pulses = K2`, `steps = N1`, frequency,
/// virtual BPM, progress) and then rotated by the request's rotation.
fn counter_pattern(info: &CycleInfo, req: &CounterScheduleRequest, bar_beats: f64) -> RbResult<Pattern> {
    let cfg = &req.config;
    let n1 = info.steps.max(1);
    let k2 = counter_pulses(info.pulses, req.ratio).clamp(1, n1);
    match &cfg.rhythm {
        RhythmSpec::AutoEuclidean => {
            let rot = (req.rotation as i64 + cfg.rotation as i64).rem_euclid(n1 as i64) as i32;
            let mut p = euclidean(k2, n1, rot)?;
            // Smooth changes: between the counter patterns of the two ends
            // of the morph, one note at a time (`context.smooth_ends` holds
            // the primary's pulses and steps there).
            if let Some(ends) = req.context.smooth_ends {
                let end = |(k1, n): (u32, u32)| (n == n1).then(|| counter_pulses(k1, req.ratio).clamp(1, n1));
                if let (Some(ka), Some(kb)) = (end(ends[0]), end(ends[1])) {
                    if ka != kb {
                        if let Some(s) = smooth_pattern(&euclidean(ka, n1, rot)?, &euclidean(kb, n1, rot)?, k2, info.progress) {
                            // It keeps the Euclidean name where it is that pattern.
                            if !s.steps.iter().map(|x| x.active).eq(p.steps.iter().map(|x| x.active)) {
                                p = s;
                            }
                        }
                    }
                }
            }
            apply_accents(&mut p, cfg.accent_mode, n1 as f64 / bar_beats);
            Ok(p)
        }
        other => {
            let state = MorphState {
                progress: info.progress,
                bpm: info.virtual_bpm,
                frequency_hz: info.frequency_hz,
                pulses: k2,
                steps: n1,
                cycle_duration: info.duration,
            };
            let resolved = resolve_pattern(other, &state, cfg, &req.context)?;
            Ok(if req.rotation != 0 { rotate(&resolved.pattern, req.rotation) } else { resolved.pattern })
        }
    }
}

/// A counter cycle on the primary cycle `info`: `pattern` laid over the
/// primary's span, step `j` of `m` at fractional position `j / m` through
/// `time_at` (so a pattern with a different step count still stays inside
/// the shared cycle).
fn counter_cycle(info: &CycleInfo, pattern: Pattern, time_at: impl Fn(f64) -> f64, req: &CounterScheduleRequest) -> GridCycle {
    let m = pattern.len().max(1);
    let step_times: Vec<f64> = (0..=m).map(|j| time_at(j as f64 / m as f64)).collect();
    let rotation = match &pattern.kind {
        PatternKind::Euclidean { rotation, .. } => *rotation,
        _ => (req.rotation as i64 + req.config.rotation as i64).rem_euclid(m as i64) as i32,
    };
    let info = CycleInfo { voice: VoiceId::Secondary, pulses: pattern.pulses(), steps: pattern.len() as u32, rotation, pattern, ..info.clone() };
    GridCycle { info, step_times }
}

/// Schedule the secondary voice on the primary's grid.
///
/// For every primary cycle the counter uses the same start, duration and
/// step times (sample-accurate interlocking, even where the frequency changes
/// inside a cycle). The pattern is `E(K2, N, rotation)` with
/// `K2 = max(1, round(K1 · ratio))` for `AutoEuclidean`; any other rhythm
/// spec is resolved from a morph state rebuilt from the primary cycle (see
/// the module notes on [`schedule_locked_counter`]). All primary cycles are
/// reported, events only inside `req.window`.
pub fn counter_from_grid(grid: &Grid, req: &CounterScheduleRequest) -> RbResult<VoiceEvents> {
    let bar_beats = validate(req)?;
    let mut cycles: Vec<GridCycle> = Vec::with_capacity(grid.cycles.len());
    for gc in &grid.cycles {
        let pattern = counter_pattern(&gc.info, req, bar_beats)?;
        cycles.push(counter_cycle(&gc.info, pattern, |x| gc.time_at(x), req));
    }
    if req.context.smooth_ends.is_some() {
        crate::grid::soften_changes(&mut cycles);
    }
    Ok(emit_events(VoiceId::Secondary, &req.config, &cycles, req.window, req.seed))
}

/// Schedule the secondary voice on the cycles of an already scheduled
/// primary voice (for callers that only hold `VoiceEvents`, not the `Grid`).
///
/// Every primary cycle becomes a counter cycle with the same start and
/// duration; step `i` of `N` sits at `start + i · duration / N` (plus the
/// counter's own swing and timing variation). The pattern rule is the one of
/// [`counter_from_grid`]: `E(K2, N, req.rotation + config.rotation)` with
/// `K2 = max(1, round(K1 · ratio))` clamped to `N`, accented by
/// `config.accent_mode` with `N / bar_beats` steps per beat. If
/// `config.rhythm` is not `AutoEuclidean` the counter still uses this locked
/// grid but resolves its pattern through `rb_rhythm::resolve_pattern` with a
/// `MorphState` rebuilt from the cycle (`pulses = K2`, `steps = N`, the
/// cycle's frequency, virtual BPM and progress), then rotates it by
/// `req.rotation`.
///
/// The step grid is linear inside each cycle. The primary's real steps are
/// phase-spaced, so while the frequency is changing inside a cycle the two
/// differ by a small fraction of a step; [`counter_from_grid`] uses the
/// primary's exact step times and is preferred when the `Grid` is at hand.
/// `CycleInfo`s are copied from the primary (voice `Secondary`, new pattern,
/// pulses and rotation); events are emitted only inside `req.window`.
pub fn schedule_locked_counter(primary: &VoiceEvents, req: &CounterScheduleRequest) -> RbResult<VoiceEvents> {
    let bar_beats = validate(req)?;
    let mut cycles: Vec<GridCycle> = Vec::with_capacity(primary.cycles.len());
    for info in &primary.cycles {
        if !(info.start.is_finite() && info.duration.is_finite() && info.duration > 0.0) {
            return Err(RbError::invalid(format!("primary cycle {} has an invalid start or duration", info.index)));
        }
        let pattern = counter_pattern(info, req, bar_beats)?;
        let (start, duration) = (info.start, info.duration);
        cycles.push(counter_cycle(info, pattern, |x| start + duration * x, req));
    }
    Ok(emit_events(VoiceId::Secondary, &req.config, &cycles, req.window, req.seed))
}
