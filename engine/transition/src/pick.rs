//! Pick from both tracks: the single bridge's notes moved onto real pulses.
//!
//! The Euclidean pattern still decides how many notes a cycle has and
//! roughly where they go. Each note then moves to a pulse that one of the
//! tracks actually plays: Track A's selected rhythm, or Track B's full
//! rhythm (before the divider). Which track is preferred follows the
//! tracks' gains: Track A's pulses while it leads, Track B's once it has
//! taken over, either in the gap. A pulse both tracks play is always
//! preferred. The assignment keeps the notes in order, never puts two notes
//! on one pulse, and minimises the total movement, so the pattern keeps its
//! shape and its note count.

use rb_core::{NoteEvent, VoiceEvents};

/// Which track a candidate pulse belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PulseSource {
    A,
    B,
    Both,
}

/// A pulse a note may move to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub time: f64,
    pub source: PulseSource,
}

/// Cost (in bridge steps) of a pulse from the track that is not sounding.
/// A note moves to the other track's pulse only when its own track has no
/// pulse within about a step.
pub const WRONG_TRACK_COST: f64 = 1.0;
/// Cost (in bridge steps) of leaving a note on the Euclidean grid: more than
/// any reasonable move, so a note stays only when no pulse is near.
pub const STAY_COST: f64 = 2.0;
/// Ticks of the two tracks this close (seconds) are one shared pulse.
pub const SAME_PULSE: f64 = 0.002;
/// Largest assignment table (notes × pulses) solved in one piece.
const MAX_CELLS: usize = 20_000_000;

/// The two tracks' pulses within `[lo, hi)`, merged and sorted. Ticks within
/// `same` seconds of each other become one `Both` pulse.
pub fn candidates(a: &[f64], b: &[f64], lo: f64, hi: f64, same: f64) -> Vec<Candidate> {
    let mut all: Vec<Candidate> = a
        .iter()
        .map(|t| Candidate { time: *t, source: PulseSource::A })
        .chain(b.iter().map(|t| Candidate { time: *t, source: PulseSource::B }))
        .filter(|c| c.time.is_finite() && c.time >= lo && c.time < hi)
        .collect();
    all.sort_by(|x, y| x.time.total_cmp(&y.time));
    let mut out: Vec<Candidate> = Vec::with_capacity(all.len());
    for c in all {
        if let Some(last) = out.last_mut() {
            if c.time - last.time <= same {
                if last.source != c.source {
                    last.source = PulseSource::Both;
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// Order-preserving assignment of sorted `times` to `cands`: each time gets
/// `Some(candidate index)` (distinct, increasing) or `None` (it stays where
/// it is, at `stay` cost). Minimises the summed `cost(time index, candidate
/// index)`. Returns all `None` when the problem is too large to solve.
pub fn assign(times: &[f64], cands: &[Candidate], cost: impl Fn(usize, usize) -> f64, stay: f64) -> Vec<Option<usize>> {
    let (n, m) = (times.len(), cands.len());
    if n == 0 {
        return Vec::new();
    }
    if m == 0 || (n + 1).saturating_mul(m + 1) > MAX_CELLS {
        return vec![None; n];
    }
    let w = m + 1;
    // dp[i][j]: least cost of the first i notes using only the first j pulses.
    let mut dp = vec![0.0f64; (n + 1) * w];
    // 0 = pulse j-1 unused, 1 = note i-1 on pulse j-1, 2 = note i-1 stays.
    let mut how = vec![0u8; (n + 1) * w];
    for i in 1..=n {
        dp[i * w] = dp[(i - 1) * w] + stay;
        how[i * w] = 2;
        for j in 1..=m {
            let mut best = dp[i * w + j - 1];
            let mut pick = 0u8;
            let take = dp[(i - 1) * w + j - 1] + cost(i - 1, j - 1);
            if take < best {
                best = take;
                pick = 1;
            }
            let keep = dp[(i - 1) * w + j] + stay;
            if keep < best {
                best = keep;
                pick = 2;
            }
            dp[i * w + j] = best;
            how[i * w + j] = pick;
        }
    }
    let mut out = vec![None; n];
    let (mut i, mut j) = (n, m);
    while i > 0 {
        match how[i * w + j] {
            1 => {
                out[i - 1] = Some(j - 1);
                i -= 1;
                j -= 1;
            }
            2 => i -= 1,
            _ => j -= 1,
        }
    }
    out
}

/// What happened to one voice's notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PickCounts {
    pub a: u32,
    pub b: u32,
    pub both: u32,
    pub none: u32,
}

/// Move `voice`'s notes onto `cands`, skipping pulses marked in `used` and
/// marking the ones taken. `track_b_weight(t)` is how much Track B (rather
/// than Track A) leads at `t`, 0..1; `step` is the bridge step in seconds.
/// Events stay sorted, and a note is shortened if it would run into the next.
pub fn snap_voice(voice: &mut VoiceEvents, cands: &[Candidate], used: &mut [bool], track_b_weight: impl Fn(f64) -> f64, step: f64) -> PickCounts {
    let mut counts = PickCounts::default();
    if voice.events.is_empty() || !(step > 0.0) {
        return counts;
    }
    voice.events.sort_by(|x, y| x.time.total_cmp(&y.time));
    let free: Vec<usize> = (0..cands.len()).filter(|j| !used.get(*j).copied().unwrap_or(false)).collect();
    let pool: Vec<Candidate> = free.iter().map(|j| cands[*j]).collect();
    let times: Vec<f64> = voice.events.iter().map(|e| e.time).collect();
    let cost = |i: usize, j: usize| {
        let c = pool[j];
        let wb = track_b_weight(c.time).clamp(0.0, 1.0);
        let wrong = match c.source {
            PulseSource::A => wb,
            PulseSource::B => 1.0 - wb,
            PulseSource::Both => 0.0,
        };
        (times[i] - c.time).abs() / step + WRONG_TRACK_COST * wrong
    };
    let picks = assign(&times, &pool, cost, STAY_COST);
    for (e, pick) in voice.events.iter_mut().zip(&picks) {
        match pick {
            Some(j) => {
                let c = pool[*j];
                e.time = c.time;
                used[free[*j]] = true;
                match c.source {
                    PulseSource::A => counts.a += 1,
                    PulseSource::B => counts.b += 1,
                    PulseSource::Both => counts.both += 1,
                }
            }
            None => counts.none += 1,
        }
    }
    voice.events.sort_by(|x, y| x.time.total_cmp(&y.time));
    shorten_overlaps(&mut voice.events);
    counts
}

/// A note never runs into the next one of the same voice.
fn shorten_overlaps(events: &mut [NoteEvent]) {
    for k in 1..events.len() {
        let gap = events[k].time - events[k - 1].time;
        if events[k - 1].duration > gap {
            events[k - 1].duration = (gap - 0.001).max(0.005);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::VoiceId;

    fn cand(time: f64, source: PulseSource) -> Candidate {
        Candidate { time, source }
    }

    #[test]
    fn shared_ticks_become_one_pulse() {
        let c = candidates(&[0.0, 1.0, 2.0], &[0.0005, 1.5], 0.0, 3.0, SAME_PULSE);
        assert_eq!(c, vec![cand(0.0, PulseSource::Both), cand(1.0, PulseSource::A), cand(1.5, PulseSource::B), cand(2.0, PulseSource::A)]);
    }

    #[test]
    fn assignment_keeps_order_and_never_shares_a_pulse() {
        let cands = [cand(0.0, PulseSource::A), cand(1.0, PulseSource::A), cand(2.0, PulseSource::A)];
        // Both notes are nearest pulse 1; one must take a neighbour.
        let times = [0.9, 1.1];
        let picks = assign(&times, &cands, |i, j| (times[i] - cands[j].time).abs(), 10.0);
        let taken: Vec<usize> = picks.iter().flatten().copied().collect();
        assert_eq!(taken.len(), 2);
        assert!(taken[0] < taken[1]);
        assert!(taken.contains(&1));
    }

    #[test]
    fn a_note_with_no_pulse_near_stays() {
        let cands = [cand(10.0, PulseSource::A)];
        let times = [0.0];
        assert_eq!(assign(&times, &cands, |i, j| (times[i] - cands[j].time).abs(), 2.0), vec![None]);
    }

    #[test]
    fn the_sounding_track_is_preferred() {
        // A note between an A pulse (0.04 s away) and a B pulse (0.02 s away), step 0.1 s.
        let cands = [cand(0.96, PulseSource::A), cand(1.02, PulseSource::B)];
        let ev = |t: f64| NoteEvent { time: t, ..NoteEvent::default() };
        for (wb, expect) in [(0.0, 0.96), (1.0, 1.02)] {
            let mut v = VoiceEvents { voice: VoiceId::Primary, events: vec![ev(1.0)], cycles: vec![] };
            let mut used = vec![false; cands.len()];
            snap_voice(&mut v, &cands, &mut used, |_| wb, 0.1);
            assert!((v.events[0].time - expect).abs() < 1e-12, "weight {wb}: {}", v.events[0].time);
        }
    }

    #[test]
    fn used_pulses_are_left_for_the_other_voice() {
        let cands = [cand(0.0, PulseSource::A), cand(0.1, PulseSource::A)];
        let ev = |t: f64| NoteEvent { time: t, ..NoteEvent::default() };
        let mut used = vec![true, false];
        let mut v = VoiceEvents { voice: VoiceId::Secondary, events: vec![ev(0.0)], cycles: vec![] };
        let counts = snap_voice(&mut v, &cands, &mut used, |_| 0.0, 0.1);
        assert_eq!(v.events[0].time, 0.1);
        assert_eq!(counts, PickCounts { a: 1, ..PickCounts::default() });
        assert!(used[1]);
    }
}
