//! Mathematical rhythm matching (section 9 of the brief): subdivision
//! frequencies, logarithmic distance, simple integer ratios and common phrase
//! durations.

use serde::{Deserialize, Serialize};

pub const DEFAULT_SUBDIVISIONS: [u32; 6] = [1, 2, 3, 4, 6, 8];

/// `F = BPM × S / 60`.
pub fn subdivision_frequency(bpm: f64, subdivision: u32) -> f64 {
    bpm * subdivision as f64 / 60.0
}

/// `|log2(fb / fa)|`; infinite for non-positive inputs.
pub fn log_distance(freq_a: f64, freq_b: f64) -> f64 {
    if freq_a > 0.0 && freq_b > 0.0 {
        (freq_b / freq_a).log2().abs()
    } else {
        f64::INFINITY
    }
}

/// Relative difference `|fb − fa| / fa`.
pub fn relative_difference(freq_a: f64, freq_b: f64) -> f64 {
    if freq_a > 0.0 {
        (freq_b - freq_a).abs() / freq_a
    } else {
        f64::INFINITY
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SubdivisionMatch {
    pub subdivision: u32,
    pub frequency_hz: f64,
    pub log_distance: f64,
    pub relative_difference: f64,
}

/// All candidate subdivisions of `bpm`, ranked by log distance to `target_hz`.
pub fn rank_subdivisions(bpm: f64, target_hz: f64, candidates: &[u32]) -> Vec<SubdivisionMatch> {
    let mut v: Vec<SubdivisionMatch> = candidates
        .iter()
        .filter(|&&s| s > 0)
        .map(|&s| {
            let f = subdivision_frequency(bpm, s);
            SubdivisionMatch {
                subdivision: s,
                frequency_hz: f,
                log_distance: log_distance(target_hz, f),
                relative_difference: relative_difference(target_hz, f),
            }
        })
        .collect();
    v.sort_by(|a, b| a.log_distance.partial_cmp(&b.log_distance).unwrap_or(std::cmp::Ordering::Equal));
    v
}

pub fn best_subdivision(bpm: f64, target_hz: f64, candidates: &[u32]) -> Option<SubdivisionMatch> {
    rank_subdivisions(bpm, target_hz, candidates).into_iter().next()
}

/// Simple integer relationships considered when comparing two rhythmic
/// frequencies, as `(num, den)` meaning `fb / fa ≈ num / den`.
pub const SIMPLE_RATIOS: [(u32, u32); 21] = [
    (1, 1),
    (1, 2),
    (2, 1),
    (2, 3),
    (3, 2),
    (3, 4),
    (4, 3),
    (4, 5),
    (5, 4),
    (5, 7),
    (7, 5),
    (1, 3),
    (3, 1),
    (1, 4),
    (4, 1),
    (3, 8),
    (8, 3),
    (5, 6),
    (6, 5),
    (5, 8),
    (8, 5),
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SimpleRatio {
    pub num: u32,
    pub den: u32,
    /// `|log2((fb/fa) / (num/den))|` — 0 means the ratio is exact.
    pub deviation: f64,
    /// The frequency Track B would need for the ratio to be exact.
    pub exact_frequency_b: f64,
}

impl SimpleRatio {
    pub fn label(&self) -> String {
        format!("{}:{}", self.den, self.num)
    }
    pub fn value(&self) -> f64 {
        self.num as f64 / self.den as f64
    }
}

/// All simple ratios ranked by how closely `fb / fa` matches them.
pub fn rank_simple_ratios(freq_a: f64, freq_b: f64) -> Vec<SimpleRatio> {
    if !(freq_a > 0.0) || !(freq_b > 0.0) {
        return Vec::new();
    }
    let r = freq_b / freq_a;
    let mut v: Vec<SimpleRatio> = SIMPLE_RATIOS
        .iter()
        .map(|&(num, den)| {
            let target = num as f64 / den as f64;
            SimpleRatio { num, den, deviation: (r / target).log2().abs(), exact_frequency_b: freq_a * target }
        })
        .collect();
    v.sort_by(|a, b| a.deviation.partial_cmp(&b.deviation).unwrap_or(std::cmp::Ordering::Equal));
    v
}

pub fn closest_simple_ratio(freq_a: f64, freq_b: f64) -> Option<SimpleRatio> {
    rank_simple_ratios(freq_a, freq_b).into_iter().next()
}

/// A common phrase duration: `beats_a` beats at BPM A last about as long as
/// `beats_b` beats at BPM B.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhraseMatch {
    pub beats_a: u32,
    pub beats_b: u32,
    pub seconds_a: f64,
    pub seconds_b: f64,
    /// Relative duration error `|Δ| / max(seconds)`.
    pub error: f64,
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Phrase-duration relationships between two tempos, best first. Multiples of
/// an already-listed pair (e.g. 10:14 after 5:7) are dropped.
pub fn phrase_matches(bpm_a: f64, bpm_b: f64, max_beats: u32, tolerance: f64) -> Vec<PhraseMatch> {
    if !(bpm_a > 0.0) || !(bpm_b > 0.0) {
        return Vec::new();
    }
    let mut out: Vec<PhraseMatch> = Vec::new();
    for na in 1..=max_beats {
        for nb in 1..=max_beats {
            if gcd(na, nb) != 1 && !(na == nb) {
                continue;
            }
            if na == nb && na != 1 {
                continue;
            }
            let sa = na as f64 * 60.0 / bpm_a;
            let sb = nb as f64 * 60.0 / bpm_b;
            let err = (sa - sb).abs() / sa.max(sb);
            if err <= tolerance {
                out.push(PhraseMatch { beats_a: na, beats_b: nb, seconds_a: sa, seconds_b: sb, error: err });
            }
        }
    }
    out.sort_by(|x, y| {
        x.error
            .partial_cmp(&y.error)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then((x.beats_a + x.beats_b).cmp(&(y.beats_a + y.beats_b)))
    });
    out
}

pub fn bpm_ratio(bpm_a: f64, bpm_b: f64) -> f64 {
    if bpm_a > 0.0 {
        bpm_b / bpm_a
    } else {
        f64::NAN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brief_frequencies() {
        assert!((subdivision_frequency(120.0, 3) - 6.0).abs() < 1e-12);
        assert!((subdivision_frequency(170.0, 2) - 5.666_666_7).abs() < 1e-6);
        assert!((subdivision_frequency(180.0, 2) - 6.0).abs() < 1e-12);
    }

    #[test]
    fn best_subdivision_for_170() {
        let m = best_subdivision(170.0, 6.0, &DEFAULT_SUBDIVISIONS).unwrap();
        assert_eq!(m.subdivision, 2);
        assert!((m.frequency_hz - 5.6667).abs() < 1e-3);
        assert!(m.relative_difference < 0.06);
        // BPM difference is 41.7 % but the secondary rhythms differ by ~5.6 %.
        assert!((bpm_ratio(120.0, 170.0) - 1.4167).abs() < 1e-3);
        let m95 = best_subdivision(95.0, 6.0, &DEFAULT_SUBDIVISIONS).unwrap();
        assert_eq!(m95.subdivision, 4); // 6.33 Hz
        let m200 = best_subdivision(200.0, 6.0, &DEFAULT_SUBDIVISIONS).unwrap();
        assert_eq!(m200.subdivision, 2); // 6.67 Hz
    }

    #[test]
    fn log_distance_symmetry() {
        assert!((log_distance(2.0, 4.0) - 1.0).abs() < 1e-12);
        assert!((log_distance(4.0, 2.0) - 1.0).abs() < 1e-12);
        assert!(log_distance(0.0, 1.0).is_infinite());
    }

    #[test]
    fn simple_ratio_detection() {
        let r = closest_simple_ratio(4.0, 6.0).unwrap();
        assert_eq!((r.num, r.den), (3, 2));
        assert!(r.deviation < 1e-12);
        assert_eq!(r.label(), "2:3");
        let r = closest_simple_ratio(6.0, 5.6667).unwrap();
        assert_eq!((r.num, r.den), (1, 1));
        assert!(r.deviation < 0.09);
        assert!(rank_simple_ratios(0.0, 1.0).is_empty());
    }

    #[test]
    fn phrase_durations_from_brief() {
        let m = phrase_matches(120.0, 170.0, 24, 0.02);
        let five_seven = m.iter().find(|p| p.beats_a == 5 && p.beats_b == 7).expect("5:7");
        assert!((five_seven.seconds_a - 2.5).abs() < 1e-9);
        assert!((five_seven.seconds_b - 2.4706).abs() < 1e-3);
        let twelve_seventeen = m.iter().find(|p| p.beats_a == 12 && p.beats_b == 17).expect("12:17");
        assert!((twelve_seventeen.seconds_a - 6.0).abs() < 1e-9);
        assert!((twelve_seventeen.seconds_b - 6.0).abs() < 1e-9);
        // Exact match ranks first.
        assert_eq!((m[0].beats_a, m[0].beats_b), (12, 17));
        // No multiples of a reduced pair.
        assert!(m.iter().all(|p| !(p.beats_a == 10 && p.beats_b == 14)));
    }
}
