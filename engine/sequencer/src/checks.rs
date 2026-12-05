//! Continuity checks used by tests, the CLI and the UI.

use rb_core::{RbError, RbResult, VoiceEvents};

/// Verify the scheduling invariants of a voice:
///
/// * cycles are in order, have positive duration and are contiguous
///   (`|start[i+1] − end[i]| ≤ 1e-6`),
/// * events are sorted by time and no two are closer than 1 ms,
/// * events come in step order: `(cycle, step)` strictly increases, so no step
///   is triggered twice and timing variation never swapped two steps,
/// * every event belongs to an existing cycle, sits on an active step of that
///   cycle's pattern and lies within one step of the cycle's span (swing and
///   timing variation move events by less than a step),
/// * no step is missing: every cycle strictly between the first and the last
///   cycle that have events plays all of its active steps (the first and last
///   may be clipped by the voice's entrance and exit).
///
/// A click track (`VoiceId::SourceA` / `SourceB`) has no cycles; only the
/// event-order checks apply to it. A bridge voice with events but no cycles is
/// an error.
pub fn check_continuity(events: &VoiceEvents) -> RbResult<()> {
    let cycles = &events.cycles;
    for (i, c) in cycles.iter().enumerate() {
        if !(c.duration.is_finite() && c.duration > 0.0 && c.start.is_finite()) {
            return Err(RbError::Other(format!("cycle {i} has an invalid start or duration")));
        }
        if c.index as usize != i {
            return Err(RbError::Other(format!("cycle {i} is out of order (index {})", c.index)));
        }
        if let Some(next) = cycles.get(i + 1) {
            let gap = next.start - c.end();
            if !(gap.abs() <= 1e-6) {
                return Err(RbError::Other(format!("cycles {i} and {} are not contiguous (gap {gap:.9} s)", i + 1)));
            }
        }
    }
    if let Some(e) = events.events.iter().find(|e| !(e.time.is_finite() && e.duration.is_finite())) {
        return Err(RbError::Other(format!("an event of cycle {} step {} has a non-finite time or duration", e.cycle, e.step)));
    }
    for w in events.events.windows(2) {
        if w[1].time < w[0].time {
            return Err(RbError::Other(format!("events are not sorted at {:.6} s", w[1].time)));
        }
        if w[1].time - w[0].time < 0.001 {
            return Err(RbError::Other(format!("double trigger: events at {:.6} s and {:.6} s", w[0].time, w[1].time)));
        }
        if (w[1].cycle, w[1].step) <= (w[0].cycle, w[0].step) {
            return Err(RbError::Other(format!(
                "events out of step order at {:.6} s: cycle {} step {} follows cycle {} step {}",
                w[1].time, w[1].cycle, w[1].step, w[0].cycle, w[0].step
            )));
        }
    }
    if cycles.is_empty() {
        if !events.events.is_empty() && events.voice.is_bridge() {
            return Err(RbError::Other("events exist without any cycle".into()));
        }
        return Ok(());
    }
    let mut played = vec![0u32; cycles.len()];
    for e in &events.events {
        let Some(c) = cycles.get(e.cycle as usize) else {
            return Err(RbError::Other(format!("event at {:.6} s refers to cycle {}, which does not exist", e.time, e.cycle)));
        };
        played[e.cycle as usize] += 1;
        let slack = c.step_duration() + 1e-6;
        if e.time < c.start - slack || e.time > c.end() + slack {
            return Err(RbError::Other(format!("event at {:.6} s lies outside its cycle {} ({:.6}..{:.6} s)", e.time, e.cycle, c.start, c.end())));
        }
        if !c.pattern.is_empty() && !c.pattern.steps.get(e.step as usize).map(|s| s.active).unwrap_or(false) {
            return Err(RbError::Other(format!("event at {:.6} s is on step {} of cycle {}, which is not an active step", e.time, e.step, e.cycle)));
        }
    }
    if let (Some(first), Some(last)) = (events.events.first(), events.events.last()) {
        for c in cycles.iter().filter(|c| c.index > first.cycle && c.index < last.cycle && !c.pattern.is_empty()) {
            let expected = c.pattern.pulses();
            let got = played[c.index as usize];
            if got != expected {
                return Err(RbError::Other(format!("cycle {} plays {got} of its {expected} pulses: steps are missing", c.index)));
            }
        }
    }
    Ok(())
}

/// Events per second inside `[t0, t1)`.
pub fn average_frequency(events: &VoiceEvents, t0: f64, t1: f64) -> f64 {
    if !(t1 > t0) {
        return 0.0;
    }
    events.events.iter().filter(|e| e.time >= t0 && e.time < t1).count() as f64 / (t1 - t0)
}
