//! Click representations of source rhythms and the sampled morph table.

use crate::clock::VoiceClock;
use rb_core::{MorphSample, NoteEvent, VoiceId};

/// Click events at the given pulse times inside `window` (for the "Track A /
/// Track B detected rhythm" rows and for auditioning a periodicity).
pub fn component_click_events(pulse_times: &[f64], window: (f64, f64), voice: VoiceId, note: u8, velocity: u8) -> Vec<NoteEvent> {
    let mut times: Vec<f64> = pulse_times.iter().copied().filter(|t| t.is_finite() && *t >= window.0 && *t < window.1).collect();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    times
        .into_iter()
        .enumerate()
        .map(|(i, time)| NoteEvent {
            voice,
            time,
            duration: 0.03,
            note: note.min(127),
            velocity: velocity.clamp(1, 127),
            accent: false,
            cycle: 0,
            step: i as u32,
        })
        .collect()
}

/// The morph parameters sampled every `step` seconds from `t0` to `t1`
/// (inclusive), for the morph visualisation and the scrubber.
pub fn morph_table(clock: &VoiceClock, t0: f64, t1: f64, step: f64) -> Vec<MorphSample> {
    if !(t0.is_finite() && t1.is_finite() && step.is_finite()) || step <= 0.0 || t1 < t0 {
        return Vec::new();
    }
    let n = (((t1 - t0) / step).floor() as usize).min(1_000_000);
    let mut out = Vec::with_capacity(n + 2);
    for i in 0..=n {
        out.push(sample(clock, t0 + i as f64 * step));
    }
    if out.last().map(|m| t1 - m.time > 1e-9).unwrap_or(false) {
        out.push(sample(clock, t1));
    }
    out
}

fn sample(clock: &VoiceClock, time: f64) -> MorphSample {
    let s = clock.state_at(time);
    MorphSample {
        time,
        progress: s.progress,
        bpm: s.bpm,
        frequency_hz: s.frequency_hz,
        pulses: s.pulses,
        steps: s.steps,
        cycle_duration: s.cycle_duration,
        phase: clock.phase_at(time),
    }
}
