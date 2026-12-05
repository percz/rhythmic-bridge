//! Continuity checks used by tests, the CLI and the UI.

use rb_core::{RbError, RbResult, VoiceEvents};

/// Verify the scheduling invariants of a voice:
///
/// * cycles are in order, have positive duration and are contiguous
///   (`|start[i+1] − end[i]| ≤ 1e-6`),
/// * events are sorted by time and no two are closer than 1 ms
///   (no double triggers),
/// * every event lies within the span of the cycles.
pub fn check_continuity(events: &VoiceEvents) -> RbResult<()> {
    for (i, c) in events.cycles.iter().enumerate() {
        if !(c.duration.is_finite() && c.duration > 0.0 && c.start.is_finite()) {
            return Err(RbError::Other(format!("cycle {i} has an invalid start or duration")));
        }
        if c.index as usize != i {
            return Err(RbError::Other(format!("cycle {i} is out of order (index {})", c.index)));
        }
        if let Some(next) = events.cycles.get(i + 1) {
            let gap = next.start - c.end();
            if gap.abs() > 1e-6 {
                return Err(RbError::Other(format!("cycles {i} and {} are not contiguous (gap {gap:.9} s)", i + 1)));
            }
        }
    }
    for w in events.events.windows(2) {
        if w[1].time < w[0].time {
            return Err(RbError::Other(format!("events are not sorted at {:.6} s", w[1].time)));
        }
        if w[1].time - w[0].time < 0.001 {
            return Err(RbError::Other(format!("double trigger: events at {:.6} s and {:.6} s", w[0].time, w[1].time)));
        }
    }
    if let (Some(first), Some(last)) = (events.cycles.first(), events.cycles.last()) {
        let (lo, hi) = (first.start - 1e-6, last.end() + 1e-6);
        // Swing and timing variation may push an event slightly past its
        // cycle end; allow one step of slack at the far end.
        let slack = last.step_duration();
        if let Some(e) = events.events.iter().find(|e| !e.time.is_finite() || e.time < lo || e.time > hi + slack) {
            return Err(RbError::Other(format!("event at {:.6} s lies outside the cycles", e.time)));
        }
    } else if !events.events.is_empty() {
        return Err(RbError::Other("events exist without any cycle".into()));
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
