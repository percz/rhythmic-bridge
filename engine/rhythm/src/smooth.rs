//! Note-preserving pattern changes for the morph.
//!
//! Normally every cycle of the morph gets a fresh Euclidean pattern for its
//! pulse count, so when the count changes by one several notes move.
//! Here the patterns in between are built from the two end patterns instead:
//! a note both ends play stays where it is for the whole morph, the notes
//! only the start plays leave one at a time, and the notes only the end plays
//! arrive one at a time. Each cycle then differs from the last by as few
//! notes as its pulse count allows. Only the two end patterns are Euclidean.

use rb_core::{Pattern, PatternKind};

/// Level of a note in its last cycle before it leaves, or its first after it
/// arrives (see `rb_sequencer::soften_changes`).
pub const CHANGE_LEVEL: f32 = 0.5;

/// The order in which `candidates` leave the onsets `active`: each time the
/// most crowded one (the smallest distance to its neighbours on both sides),
/// then the one furthest from those that already left, so the changes spread
/// around the cycle, then the lowest step.
fn leaving_order(active: &[bool], candidates: &[usize]) -> Vec<usize> {
    let n = active.len();
    let mut on = active.to_vec();
    let mut left = candidates.to_vec();
    let mut order: Vec<usize> = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let key = |i: usize| {
            let forward = (1..=n).find(|d| on[(i + d) % n]).unwrap_or(n);
            let back = (1..=n).find(|d| on[(i + n - d) % n]).unwrap_or(n);
            let apart = order.iter().map(|&j| i.abs_diff(j).min(n - i.abs_diff(j))).min().unwrap_or(n);
            (forward + back, std::cmp::Reverse(apart), i)
        };
        let pos = (0..left.len()).min_by_key(|&p| key(left[p])).unwrap_or(0);
        let i = left.remove(pos);
        on[i] = false;
        order.push(i);
    }
    order
}

/// The pattern with `pulses` notes on the way from `start` to `end`.
///
/// `progress` (0..1) only matters when notes both leave and arrive: it says
/// how many have arrived, and the pulse count then fixes how many have left.
/// The result's kind is `Custom`. `None` when the two patterns have different
/// step counts or the same notes, or when `pulses` cannot be reached with the
/// notes of the two patterns (the caller then uses its own pattern).
pub fn smooth_pattern(start: &Pattern, end: &Pattern, pulses: u32, progress: f64) -> Option<Pattern> {
    let n = start.len();
    if n == 0 || end.len() != n {
        return None;
    }
    let s: Vec<bool> = start.steps.iter().map(|x| x.active).collect();
    let e: Vec<bool> = end.steps.iter().map(|x| x.active).collect();
    let leaving: Vec<usize> = (0..n).filter(|&i| s[i] && !e[i]).collect();
    let arriving: Vec<usize> = (0..n).filter(|&i| e[i] && !s[i]).collect();
    if leaving.is_empty() && arriving.is_empty() {
        return None;
    }
    let leave = leaving_order(&s, &leaving);
    // Arrivals are the end pattern's departures in reverse: the same rule
    // run backwards from the end.
    let mut arrive = leaving_order(&e, &arriving);
    arrive.reverse();
    let (r, a) = (leave.len() as i64, arrive.len() as i64);
    // Notes fewer than the start pattern has.
    let fewer = s.iter().filter(|x| **x).count() as i64 - pulses as i64;
    let (lo, hi) = ((-fewer).max(0), a.min(r - fewer));
    if lo > hi {
        return None;
    }
    let p = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
    let arrived = ((p * a as f64).round() as i64).clamp(lo, hi);
    let left = fewer + arrived;
    let mut on = s;
    for &i in &leave[..left as usize] {
        on[i] = false;
    }
    for &i in &arrive[..arrived as usize] {
        on[i] = true;
    }
    Some(Pattern::from_bools(&on, PatternKind::Custom))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patterns::euclidean;

    fn onsets(p: &Pattern) -> Vec<usize> {
        p.steps.iter().enumerate().filter(|(_, s)| s.active).map(|(i, _)| i).collect()
    }

    #[test]
    fn notes_leave_one_at_a_time_and_spread_around_the_cycle() {
        // The demo morph: E(12,16) → E(8,16). The end's notes are all in the start.
        let (start, end) = (euclidean(12, 16, 0).unwrap(), euclidean(8, 16, 0).unwrap());
        let mut prev = onsets(&start);
        let mut gone = Vec::new();
        for k in (8..12).rev() {
            let p = smooth_pattern(&start, &end, k, (12 - k) as f64 / 4.0).unwrap();
            let now = onsets(&p);
            assert_eq!(now.len(), k as usize);
            // Exactly one note left, and every other note stayed where it was.
            assert!(now.iter().all(|i| prev.contains(i)));
            gone.extend(prev.iter().filter(|i| !now.contains(i)).copied());
            prev = now;
        }
        assert_eq!(prev, onsets(&end));
        // Opposite sides of the cycle first, not one side thinning out.
        assert_eq!(gone, vec![3, 11, 7, 15]);
        // The ends themselves.
        assert_eq!(onsets(&smooth_pattern(&start, &end, 12, 0.0).unwrap()), onsets(&start));
        assert_eq!(onsets(&smooth_pattern(&start, &end, 8, 1.0).unwrap()), onsets(&end));
    }

    #[test]
    fn notes_arrive_and_leave_between_unrelated_patterns() {
        // E(5,16) → E(7,16): some notes stay, some leave, some arrive.
        let (start, end) = (euclidean(5, 16, 0).unwrap(), euclidean(7, 16, 0).unwrap());
        let (s, e) = (onsets(&start), onsets(&end));
        let mut prev = s.clone();
        for (k, p) in [(5, 0.0), (5, 0.25), (6, 0.5), (6, 0.75), (7, 1.0)] {
            let now = onsets(&smooth_pattern(&start, &end, k, p).unwrap());
            assert_eq!(now.len(), k as usize);
            // Only notes of the two ends are ever played, and the shared ones always.
            assert!(now.iter().all(|i| s.contains(i) || e.contains(i)));
            assert!(s.iter().filter(|i| e.contains(i)).all(|i| now.contains(i)));
            // A note that left does not come back, and one that arrived stays.
            assert!(prev.iter().filter(|i| e.contains(i)).all(|i| now.contains(i)));
            assert!(now.iter().filter(|i| !e.contains(i)).all(|i| prev.contains(i)));
            prev = now;
        }
        assert_eq!(prev, e);
    }

    #[test]
    fn unusable_inputs_fall_back() {
        let e = |k, n| euclidean(k, n, 0).unwrap();
        assert!(smooth_pattern(&e(5, 16), &e(5, 12), 5, 0.5).is_none());
        assert!(smooth_pattern(&e(5, 16), &e(5, 16), 5, 0.5).is_none());
        // 12 → 8 shares 8 notes: fewer than that cannot be made from the two.
        assert!(smooth_pattern(&e(12, 16), &e(8, 16), 7, 0.5).is_none());
        assert!(smooth_pattern(&e(12, 16), &e(8, 16), 13, 0.5).is_none());
        assert!(smooth_pattern(&e(12, 16), &e(8, 16), 10, f64::NAN).is_some());
    }
}
