//! Bjorklund's algorithm: distribute `pulses` as evenly as possible over
//! `steps`.

use rb_core::{RbError, RbResult};

/// Largest supported step count.
pub const MAX_STEPS: u32 = 128;

/// The Euclidean rhythm `E(pulses, steps)` as booleans, starting with a pulse
/// whenever `pulses > 0`.
///
/// This is the Tidal/Strudel formulation of Bjorklund's algorithm (repeatedly
/// pairing the shorter list of groups with the longer one), so the result is
/// identical to their `euclid`: `E(3,8) = x..x..x.`, `E(5,8) = x.xx.xx.`,
/// `E(7,16) = x..x.x.x..x.x.x.`, `E(12,16) = x.xxx.xxx.xxx.xx`.
///
/// Errors unless `1 <= steps <= MAX_STEPS` and `0 <= pulses <= steps`.
pub fn bjorklund(pulses: u32, steps: u32) -> RbResult<Vec<bool>> {
    if steps == 0 || steps > MAX_STEPS {
        return Err(RbError::invalid(format!("steps must be between 1 and {MAX_STEPS}, got {steps}")));
    }
    if pulses > steps {
        return Err(RbError::invalid(format!("pulses ({pulses}) must be between 0 and the number of steps ({steps})")));
    }
    let mut counts = (pulses as usize, (steps - pulses) as usize);
    let mut xs: Vec<Vec<bool>> = vec![vec![true]; counts.0];
    let mut ys: Vec<Vec<bool>> = vec![vec![false]; counts.1];
    while counts.0.min(counts.1) > 1 {
        let (ons, offs) = counts;
        if ons > offs {
            // "left": the first `offs` groups absorb the remainder groups.
            let tail = xs.split_off(offs);
            for (x, y) in xs.iter_mut().zip(ys.iter()) {
                x.extend_from_slice(y);
            }
            ys = tail;
            counts = (offs, ons - offs);
        } else {
            // "right": every group absorbs one of the first `ons` remainder groups.
            let tail = ys.split_off(ons);
            for (x, y) in xs.iter_mut().zip(ys.iter()) {
                x.extend_from_slice(y);
            }
            ys = tail;
            counts = (ons, offs - ons);
        }
    }
    Ok(xs.into_iter().flatten().chain(ys.into_iter().flatten()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(k: u32, n: u32) -> String {
        bjorklund(k, n).unwrap().iter().map(|&b| if b { 'x' } else { '.' }).collect()
    }

    #[test]
    fn canonical_patterns() {
        assert_eq!(s(3, 8), "x..x..x.");
        assert_eq!(s(5, 8), "x.xx.xx.");
        assert_eq!(s(7, 12), "x.xx.x.xx.x.");
        assert_eq!(s(5, 16), "x..x..x..x..x...");
        assert_eq!(s(7, 16), "x..x.x.x..x.x.x.");
        assert_eq!(s(12, 16), "x.xxx.xxx.xxx.xx");
        assert_eq!(s(8, 16), "x.x.x.x.x.x.x.x.");
        assert_eq!(s(10, 16), "x.xx.x.xx.xx.x.x");
        assert_eq!(s(2, 5), "x.x..");
        assert_eq!(s(4, 9), "x.x.x.x..");
    }

    #[test]
    fn pulse_count_is_exact_for_every_valid_pair() {
        for n in 1..=64u32 {
            for k in 0..=n {
                let p = bjorklund(k, n).unwrap();
                assert_eq!(p.len(), n as usize, "E({k},{n}) length");
                assert_eq!(p.iter().filter(|&&b| b).count(), k as usize, "E({k},{n}) pulses");
                if k > 0 {
                    assert!(p[0], "E({k},{n}) starts with a pulse");
                }
            }
        }
    }

    #[test]
    fn pulses_are_maximally_even() {
        // Gaps between consecutive pulses differ by at most one step.
        for n in 2..=48u32 {
            for k in 1..=n {
                let p = bjorklund(k, n).unwrap();
                let idx: Vec<usize> = p.iter().enumerate().filter(|(_, &b)| b).map(|(i, _)| i).collect();
                let mut gaps: Vec<usize> = idx.windows(2).map(|w| w[1] - w[0]).collect();
                gaps.push(idx[0] + n as usize - idx[idx.len() - 1]);
                let (lo, hi) = (gaps.iter().min().unwrap(), gaps.iter().max().unwrap());
                assert!(hi - lo <= 1, "E({k},{n}) gaps {gaps:?}");
            }
        }
    }

    #[test]
    fn edge_cases_and_validation() {
        assert_eq!(s(0, 4), "....");
        assert_eq!(s(4, 4), "xxxx");
        assert_eq!(s(1, 1), "x");
        assert_eq!(s(1, 4), "x...");
        assert!(bjorklund(5, 4).is_err());
        assert!(bjorklund(0, 0).is_err());
        assert!(bjorklund(1, MAX_STEPS + 1).is_err());
        assert!(bjorklund(MAX_STEPS, MAX_STEPS).is_ok());
    }
}
