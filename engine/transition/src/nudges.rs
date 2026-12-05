//! Few-millisecond alignment suggestions for the source tracks (applied with
//! the Klang MicroNudge effect or a track delay; never to the audio files).

use rb_core::{NoteEvent, TrackId, TransitionPlan};
use serde::{Deserialize, Serialize};

/// How far a source track's pulses sit from the bridge at one moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NudgeSuggestion {
    pub track: TrackId,
    pub component_id: Option<String>,
    pub at_timeline_seconds: f64,
    /// Click time − bridge event time. Positive: the track's pulse is late.
    pub offset_ms: f64,
    pub note: String,
}

impl NudgeSuggestion {
    /// The exact line `compose` writes into `plan.notes` (parsed by the exporter):
    /// `Nudge: Track A +0.0 ms at 8.000 s (free text)`.
    pub fn note_line(&self) -> String {
        let ms = if self.offset_ms.abs() < 0.05 { 0.0 } else { self.offset_ms };
        format!("Nudge: Track {} {:+.1} ms at {:.3} s ({})", self.track.short(), ms, self.at_timeline_seconds, self.note)
    }
}

fn nearest(clicks: &[NoteEvent], t: f64) -> Option<f64> {
    clicks.iter().map(|e| e.time).min_by(|a, b| (a - t).abs().partial_cmp(&(b - t).abs()).unwrap_or(std::cmp::Ordering::Equal))
}

fn advice(track: TrackId, offset_ms: f64) -> String {
    let name = track.label();
    if offset_ms.abs() < 0.5 {
        format!("{name} is on the bridge grid")
    } else if offset_ms > 0.0 {
        format!("{name}'s pulse is {offset_ms:.1} ms late; delay the bridge by that much or leave it")
    } else {
        format!("{name}'s pulse is {:.1} ms early; MicroNudge {name} by that much or leave it", -offset_ms)
    }
}

/// Suggestions at the first primary event (Track A) and at the first primary
/// event at or after Track B's launch (Track B).
pub fn plan_nudges(plan: &TransitionPlan) -> Vec<NudgeSuggestion> {
    let mut out = Vec::new();
    let Some(primary) = plan.primary() else { return out };
    let src = |_track: TrackId| plan.config.primary.source.clone();
    if let Some(first) = primary.events.first() {
        if let Some(c) = nearest(&plan.source_a.events, first.time) {
            let ms = (c - first.time) * 1000.0;
            out.push(NudgeSuggestion {
                track: TrackId::A,
                component_id: src(TrackId::A).component_a,
                at_timeline_seconds: first.time,
                offset_ms: ms,
                note: advice(TrackId::A, ms),
            });
        }
    }
    let launch = plan.config.timeline.b_launch_abs();
    if let Some(ev) = primary.events.iter().find(|e| e.time >= launch - 1e-9) {
        if let Some(c) = nearest(&plan.source_b.events, ev.time) {
            let ms = (c - ev.time) * 1000.0;
            out.push(NudgeSuggestion {
                track: TrackId::B,
                component_id: src(TrackId::B).component_b,
                at_timeline_seconds: ev.time,
                offset_ms: ms,
                note: advice(TrackId::B, ms),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_line_format() {
        let n = NudgeSuggestion { track: TrackId::B, component_id: None, at_timeline_seconds: 20.0, offset_ms: -3.24, note: "x".into() };
        assert_eq!(n.note_line(), "Nudge: Track B -3.2 ms at 20.000 s (x)");
        let z = NudgeSuggestion { offset_ms: -0.01, track: TrackId::A, ..n };
        assert_eq!(z.note_line(), "Nudge: Track A +0.0 ms at 20.000 s (x)");
    }
}
