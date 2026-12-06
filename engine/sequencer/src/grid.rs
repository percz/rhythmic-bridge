//! The timing grid of a voice: cycles with their resolved patterns and the
//! exact time of every step.

use crate::clock::VoiceClock;
use rb_core::{CycleInfo, MorphSpec, RbError, RbResult, RhythmSpec, VoiceConfig, VoiceId};
use rb_rhythm::{resolve_pattern, PatternContext, CHANGE_LEVEL};

/// Hard cap on the number of cycles in one grid.
pub const MAX_CYCLES: usize = 100_000;

/// Definition of a voice's grid.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct GridRequest {
    /// The voice whose rhythm spec defines the grid.
    pub voice: VoiceId,
    /// The voice's configuration: rhythm spec, overrides, rotation, accents, phase.
    pub config: VoiceConfig,
    /// Frequencies and virtual BPMs at both ends, curve, `min_steps`, `bar_beats`.
    pub morph: MorphSpec,
    /// Absolute morph window on the audition timeline.
    pub morph_window: (f64, f64),
    /// Absolute span over which cycles are generated. Usually the voice's
    /// entrance..exit, or the union with a locked counter voice's window.
    pub grid_window: (f64, f64),
    /// Reference times for the start (sorted): when `config.auto_phase` is on,
    /// cycle 0 begins on the first of these at or after the grid start (if it
    /// is no further away than one cycle). Typically Track A's beat grid.
    pub align_start: Vec<f64>,
    /// Reference pulses for the end-phase correction: Track B's selected
    /// component pulses on the timeline.
    pub align_end: Vec<f64>,
    /// Extracted / custom patterns and `bar_beats` for the rhythm spec.
    pub context: PatternContext,
    /// Warp the grid by at most half a pulse across the morph so that the
    /// first pulse after the morph lands on a Track B pulse.
    pub end_phase_correction: bool,
}

/// One cycle of the grid.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GridCycle {
    /// The cycle as the UI sees it (pattern, K, N, timing, morph state).
    pub info: CycleInfo,
    /// Absolute time of every step boundary: `steps + 1` entries, the last
    /// one being the cycle end (= the next cycle's start).
    pub step_times: Vec<f64>,
}

impl GridCycle {
    /// The time at fractional cycle position `x` in `0..=1`, following the
    /// (possibly non-uniform) step times.
    pub fn time_at(&self, x: f64) -> f64 {
        let n = self.step_times.len().saturating_sub(1);
        if n == 0 {
            return self.info.start;
        }
        let p = x.clamp(0.0, 1.0) * n as f64;
        let i = (p.floor() as usize).min(n - 1);
        let frac = p - i as f64;
        self.step_times[i] + (self.step_times[i + 1] - self.step_times[i]) * frac
    }

    /// Spacing between step `i` and the next step boundary.
    pub fn spacing(&self, i: usize) -> f64 {
        match (self.step_times.get(i), self.step_times.get(i + 1)) {
            (Some(a), Some(b)) => (b - a).max(0.0),
            _ => 0.0,
        }
    }
}

/// The complete grid of a voice.
#[derive(Clone, Debug)]
pub struct Grid {
    /// The voice that owns the grid.
    pub voice: VoiceId,
    /// All cycles covering the grid window, in order and contiguous.
    pub cycles: Vec<GridCycle>,
    /// The master clock the cycles were laid out on.
    pub clock: VoiceClock,
    /// Start time of cycle 0 before any end-phase correction.
    pub anchor: f64,
    /// Seconds by which everything after the morph was shifted to land on
    /// Track B's pulses (0 when no correction was applied).
    pub end_correction_seconds: f64,
}

impl Grid {
    /// The cycle containing time `t`.
    pub fn cycle_at(&self, t: f64) -> Option<&GridCycle> {
        self.cycles.iter().find(|c| c.info.contains(t))
    }

    /// Cycle descriptions for display.
    pub fn cycle_infos(&self) -> Vec<CycleInfo> {
        self.cycles.iter().map(|c| c.info.clone()).collect()
    }
}

fn check_positive(name: &str, v: f64) -> RbResult<()> {
    if v.is_finite() && v > 0.0 {
        Ok(())
    } else {
        Err(RbError::invalid(format!("{name} must be a positive number, got {v}")))
    }
}

fn smoothstep(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Smooth pattern changes: a note the next cycle no longer plays is softened
/// to `CHANGE_LEVEL` in this one, and a note the previous cycle did not play
/// is softened in its first, so notes fade out and in across a cycle instead
/// of cutting. Only between cycles with the same step count whose patterns
/// differ by a few notes (a wholesale change is left as it is).
pub(crate) fn soften_changes(cycles: &mut [GridCycle]) {
    for i in 1..cycles.len() {
        let (before, after) = cycles.split_at_mut(i);
        let (prev, cur) = (&mut before[i - 1].info.pattern, &mut after[0].info.pattern);
        if prev.len() != cur.len() {
            continue;
        }
        let changed = prev.steps.iter().zip(&cur.steps).filter(|(p, c)| p.active != c.active).count();
        if changed == 0 || changed > (prev.len() / 4).max(2) {
            continue;
        }
        for (p, c) in prev.steps.iter_mut().zip(cur.steps.iter_mut()) {
            if p.active && !c.active {
                p.level = p.level.min(CHANGE_LEVEL);
            }
            if c.active && !p.active {
                c.level = c.level.min(CHANGE_LEVEL);
            }
        }
    }
}

/// Build the grid: walk the master phase cycle by cycle.
///
/// For a spec that follows the master clock, cycle `c` spans `cycle_pulses`
/// pulses of phase and step `i` sits at phase `Φ_c + cycle_pulses · i / N`, so
/// the frequency may keep changing inside the cycle. `Subdivision` and
/// `Polymetric` specs are defined per virtual beat: their cycles span a fixed
/// number of virtual beats (`bar_beats`, or the polymetric `beats`) and step
/// `i` sits at virtual-beat phase `B_c + beats · i / N` on the integral of the
/// morphing BPM (`VoiceClock::time_at_beat_phase`), so they follow the tempo
/// morph continuously too. `CycleInfo::frequency_hz` is the frequency at the
/// cycle start in both cases.
pub fn build_grid(req: &GridRequest) -> RbResult<Grid> {
    req.config.validate(req.voice.label())?;
    check_positive("bpm_a", req.morph.bpm_a)?;
    check_positive("bpm_b", req.morph.bpm_b)?;
    check_positive("freq_a", req.morph.freq_a)?;
    check_positive("freq_b", req.morph.freq_b)?;
    check_positive("bar_beats", req.morph.bar_beats)?;
    let (g0, g1) = req.grid_window;
    let (m0, m1) = req.morph_window;
    if !(g0.is_finite() && g1.is_finite() && m0.is_finite() && m1.is_finite()) {
        return Err(RbError::invalid("grid and morph windows must be finite"));
    }
    if g1 < g0 {
        return Err(RbError::invalid("the voice window ends before it starts"));
    }
    if !req.config.phase_offset.is_finite() {
        return Err(RbError::invalid("phase_offset must be finite"));
    }
    let clock = VoiceClock::new(&req.morph, req.morph_window);
    let cfg = &req.config;
    // Rhythms defined per virtual beat are laid out on the integral of the
    // virtual BPM; everything else on the master phase.
    let beat_based = matches!(cfg.rhythm, RhythmSpec::Subdivision { .. } | RhythmSpec::Polymetric { .. });

    // Anchor of cycle 0.
    let mut t0 = g0;
    if cfg.auto_phase {
        let earliest = req.align_start.iter().copied().filter(|p| p.is_finite() && *p >= g0 - 1e-9).fold(None, |m: Option<f64>, p| Some(m.map_or(p, |m| m.min(p))));
        if let Some(p) = earliest {
            let max_wait = clock.state_at(g0).cycle_duration;
            // A reference beyond the grid end would leave the voice without cycles.
            if p - g0 <= max_wait && p < g1 {
                t0 = p.max(g0);
            }
        }
    }
    let frac = cfg.phase_offset.rem_euclid(1.0);
    if frac > 0.0 {
        t0 += frac * clock.state_at(t0).cycle_duration;
    }
    let anchor = t0;

    let mut cycles: Vec<GridCycle> = Vec::new();
    let mut cycle_start = t0;
    let mut phase = clock.phase_at(t0);
    while cycle_start < g1 {
        if cycles.len() >= MAX_CYCLES {
            return Err(RbError::Other(format!("more than {MAX_CYCLES} cycles; the voice window is too long for this rhythm")));
        }
        let state = clock.state_at(cycle_start);
        let resolved = resolve_pattern(&cfg.rhythm, &state, cfg, &req.context)?;
        let n = resolved.steps.max(1) as usize;
        let cycle_pulses = resolved.cycle_pulses.max(1) as f64;
        let phase_start = phase;
        let mut step_times = Vec::with_capacity(n + 1);
        step_times.push(cycle_start);
        if beat_based {
            // The cycle spans a fixed number of virtual beats (`cycle_pulses`
            // pulses at `frequency_hz` pulses per second, `bpm / 60` beats per
            // second: both scale with the BPM, so the quotient is constant).
            let beats = cycle_pulses * state.bpm / (60.0 * resolved.frequency_hz);
            let beat_start = clock.beat_phase_at(cycle_start);
            for i in 1..=n {
                let b = beat_start + beats * i as f64 / n as f64;
                let t = clock
                    .time_at_beat_phase(b)
                    .ok_or_else(|| RbError::Other("the virtual BPM reached zero inside the voice window".into()))?;
                step_times.push(t);
            }
            phase = clock.phase_at(step_times[n]);
        } else {
            for i in 1..=n {
                let ph = phase_start + cycle_pulses * i as f64 / n as f64;
                let t = clock
                    .time_at_phase(ph)
                    .ok_or_else(|| RbError::Other("the rhythmic frequency reached zero inside the voice window".into()))?;
                step_times.push(t);
            }
            phase = phase_start + cycle_pulses;
        }
        let cycle_end = step_times[n];
        if !(cycle_end.is_finite() && cycle_end > cycle_start + 1e-6) {
            return Err(RbError::Other("a cycle has no duration; check the rhythmic frequency".into()));
        }
        cycles.push(GridCycle {
            info: CycleInfo {
                voice: req.voice,
                index: cycles.len() as u32,
                start: cycle_start,
                duration: cycle_end - cycle_start,
                pattern: resolved.pattern,
                pulses: resolved.pulses,
                steps: n as u32,
                rotation: resolved.rotation,
                frequency_hz: resolved.frequency_hz,
                virtual_bpm: state.bpm,
                progress: state.progress,
                phase_start,
            },
            step_times,
        });
        cycle_start = cycle_end;
    }

    if req.context.smooth_ends.is_some() {
        soften_changes(&mut cycles);
    }

    // End-phase correction: a smooth warp of at most half a pulse.
    let mut delta = 0.0;
    if req.end_phase_correction && m1 > m0 {
        // Reference: the first active step of the first cycle that starts at or
        // after the morph end. Its pattern is the final one, so aligning it puts
        // the whole post-morph lattice on Track B's grid (a straddling cycle
        // with an intermediate pattern would not).
        let first_after = cycles
            .iter()
            .filter(|c| c.info.start >= m1 - 1e-9)
            .find_map(|c| c.info.pattern.steps.iter().position(|s| s.active).map(|i| c.step_times[i]));
        let nearest = first_after.and_then(|te| {
            req.align_end
                .iter()
                .filter(|p| p.is_finite())
                .min_by(|a, b| (*a - te).abs().partial_cmp(&(*b - te).abs()).unwrap_or(std::cmp::Ordering::Equal))
                .map(|p| p - te)
        });
        if let Some(d) = nearest {
            let half_pulse = 0.5 / clock.freq_at(m1);
            if d.abs() > 1e-7 && d.abs() <= half_pulse + 1e-9 && (m1 - m0) >= 4.0 * d.abs() {
                delta = d;
                for c in &mut cycles {
                    for t in &mut c.step_times {
                        *t += delta * smoothstep((*t - m0) / (m1 - m0));
                    }
                    let n = c.step_times.len() - 1;
                    c.info.start = c.step_times[0];
                    c.info.duration = c.step_times[n] - c.step_times[0];
                }
            }
        }
    }

    Ok(Grid { voice: req.voice, cycles, clock, anchor, end_correction_seconds: delta })
}
