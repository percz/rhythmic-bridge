//! The eight LED / MIDI lanes: the bridge family.
//!
//! - Lane 1: the bridge as composed (its actual notes).
//! - Lane 2: Track A's outgoing reference (as played, after gating).
//! - Lane 3: Track B's incoming reference (as played, after gating).
//! - Lanes 4–8: other Euclidean patterns E(p, N) on the bridge's own grid: the same
//!   `N` steps per cycle, the same cycle origin and step interval, during the
//!   bridge's window. Their pulse counts are about ¼, ½, ¾, ⅓ and ⅔ of `N`
//!   (each distinct and different from the bridge's `k`), and each is rotated
//!   by a further eighth of the cycle, so all eight lock together and repeat
//!   every bridge cycle. The first step of a cycle is accented.
//!
//! Lanes 4–8 exist only for the single Euclidean bridge; with the morph
//! algorithm they are empty. Times are on the audition timeline.

use rb_core::{TransitionPlan, VoiceEvents};
use serde::{Deserialize, Serialize};

/// Number of lanes.
pub const LANE_COUNT: usize = 8;
/// Default MIDI notes of the lanes (General MIDI drums: kick, snare, closed
/// hat, open hat, clap, rim, crash, ride).
pub const DEFAULT_LANE_NOTES: [u8; LANE_COUNT] = [36, 38, 42, 46, 39, 37, 49, 51];
/// Fractions of the bridge's step count used for lanes 4–8.
const DERIVED_FRACTIONS: [f64; 5] = [0.25, 0.5, 0.75, 1.0 / 3.0, 2.0 / 3.0];
/// Velocities of derived lanes: cycle start, other pulses.
const ACCENT_VELOCITY: u8 = 112;
const PLAIN_VELOCITY: u8 = 88;

/// One hit of a lane.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaneHit {
    pub time: f64,
    pub duration: f64,
    pub velocity: u8,
}

/// One LED / MIDI lane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LedLane {
    /// 1-based lane number.
    pub index: u8,
    pub label: String,
    /// Euclidean parameters when the lane is a fixed E(pulses, steps).
    pub pulses: Option<u32>,
    pub steps: Option<u32>,
    pub rotation: Option<i32>,
    /// Hits, sorted by time.
    pub hits: Vec<LaneHit>,
}

fn from_events(index: u8, label: &str, v: Option<&VoiceEvents>, euclid: Option<(u32, u32, i32)>) -> LedLane {
    let mut hits: Vec<LaneHit> = v
        .map(|v| v.events.iter().filter(|e| e.time.is_finite() && e.velocity > 0).map(|e| LaneHit { time: e.time, duration: e.duration.max(0.0), velocity: e.velocity }).collect())
        .unwrap_or_default();
    hits.sort_by(|a, b| a.time.total_cmp(&b.time));
    LedLane { index, label: label.into(), pulses: euclid.map(|e| e.0), steps: euclid.map(|e| e.1), rotation: euclid.map(|e| e.2), hits }
}

/// Pulse counts for lanes 4–8: distinct, in 1..=n, none equal to `k`.
pub fn derived_pulses(k: u32, n: u32) -> Vec<u32> {
    let mut used = vec![k];
    let mut out = Vec::new();
    for f in DERIVED_FRACTIONS {
        let want = ((f * n as f64).round() as i64).clamp(1, n as i64);
        // Nearest free count, trying want, want+1, want−1, want+2, …
        let pick = (0..=n as i64).flat_map(|d| [want + d, want - d]).find(|p| *p >= 1 && *p <= n as i64 && !used.contains(&(*p as u32)));
        if let Some(p) = pick {
            used.push(p as u32);
            out.push(p as u32);
        }
    }
    out
}

/// The eight lanes of a plan.
pub fn led_lanes(plan: &TransitionPlan) -> Vec<LedLane> {
    let single = plan.single.as_ref();
    let bridge_euclid = single.map(|s| (s.pulses, s.steps, s.rotation));
    let mut lanes = vec![
        from_events(1, "Bridge", plan.primary(), bridge_euclid),
        from_events(2, "Track A reference", Some(&plan.source_a), None),
        from_events(3, "Track B reference", Some(&plan.source_b), None),
    ];
    let empty = |i: u8| LedLane { index: i, label: "—".into(), pulses: None, steps: None, rotation: None, hits: Vec::new() };
    let Some(s) = single.filter(|s| s.steps > 0 && s.step_seconds > 0.0 && s.cycle_seconds > 0.0) else {
        lanes.extend((4..=LANE_COUNT as u8).map(empty));
        return lanes;
    };
    let tl = &plan.config.timeline;
    let win = (tl.abs(plan.config.primary.entrance), tl.abs(plan.config.primary.exit));
    let n = s.steps;
    // First cycle start at or before the bridge entrance, on the bridge clock.
    let t0 = s.cycle_origin - ((s.cycle_origin - win.0) / s.cycle_seconds).ceil() * s.cycle_seconds;
    let duration = (s.step_seconds * 0.5).max(0.03);
    for (j, p) in derived_pulses(s.pulses, n).into_iter().enumerate() {
        let index = 4 + j as u8;
        let rotation = s.rotation + ((j as f64 + 1.0) * n as f64 / 8.0).round() as i32;
        let Ok(pattern) = rb_rhythm::euclidean(p, n, rotation) else {
            lanes.push(empty(index));
            continue;
        };
        let mut hits = Vec::new();
        let mut i: u64 = 0;
        loop {
            let t = t0 + i as f64 * s.step_seconds;
            if t >= win.1 - 1e-9 || i > 1_000_000 {
                break;
            }
            let step = (i % n as u64) as usize;
            if t >= win.0 - 1e-9 && pattern.steps.get(step).is_some_and(|st| st.active) {
                let first = pattern.steps.iter().position(|st| st.active) == Some(step);
                hits.push(LaneHit { time: t, duration, velocity: if first { ACCENT_VELOCITY } else { PLAIN_VELOCITY } });
            }
            i += 1;
        }
        lanes.push(LedLane { index, label: format!("E({p},{n})"), pulses: Some(p), steps: Some(n), rotation: Some(rotation.rem_euclid(n as i32)), hits });
    }
    while lanes.len() < LANE_COUNT {
        let i = lanes.len() as u8 + 1;
        lanes.push(empty(i));
    }
    lanes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_pulses_are_distinct_and_avoid_the_bridge() {
        let p = derived_pulses(17, 41);
        assert_eq!(p.len(), 5);
        assert!(!p.contains(&17));
        let mut q = p.clone();
        q.sort();
        q.dedup();
        assert_eq!(q.len(), 5);
        assert!(p.iter().all(|x| (1..=41).contains(x)));
        // Too few steps for five distinct counts: as many as fit.
        assert_eq!(derived_pulses(2, 3).len(), 2);
    }
}
