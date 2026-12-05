//! Onset peak picking on a normalised flux envelope.

/// Peaks closer than this are merged (the larger one wins).
pub const ONSET_MIN_SPACING_SECONDS: f64 = 0.05;
/// Half-width of the local mean used as the adaptive threshold.
pub const ONSET_LOCAL_MEAN_SECONDS: f64 = 0.4;
/// Local maxima are compared with their ±3 neighbours.
pub const ONSET_NEIGHBOURHOOD: usize = 3;

/// Onset times in seconds: local maxima (±3 frames) that exceed both the
/// local mean (±0.4 s) + 0.08·max and 0.1·max, with a minimum spacing of
/// 50 ms. Each time is refined to a fraction of a frame by parabolic
/// interpolation through the peak and its two neighbours (at most ±½ frame),
/// so a two-frame plateau is placed between its frames. Non-finite values
/// are treated as 0; a degenerate frame rate gives no onsets.
pub fn onset_peaks(flux: &[f32], frame_rate: f64) -> Vec<f64> {
    if !(frame_rate.is_finite() && frame_rate > 0.0) || flux.is_empty() {
        return Vec::new();
    }
    let v: Vec<f32> = flux.iter().map(|x| if x.is_finite() { x.max(0.0) } else { 0.0 }).collect();
    let n = v.len();
    let max = v.iter().copied().fold(0.0f32, f32::max);
    if max <= 0.0 {
        return Vec::new();
    }
    let half = (ONSET_LOCAL_MEAN_SECONDS * frame_rate).round() as usize;
    let mut prefix = vec![0f64; n + 1];
    for (i, &x) in v.iter().enumerate() {
        prefix[i + 1] = prefix[i] + x as f64;
    }
    let mut picked: Vec<(usize, f32)> = Vec::new();
    for (t, &x) in v.iter().enumerate() {
        if x < 0.1 * max {
            continue;
        }
        let mut is_max = true;
        for d in 1..=ONSET_NEIGHBOURHOOD {
            if (t >= d && v[t - d] >= x) || (t + d < n && v[t + d] > x) {
                is_max = false;
                break;
            }
        }
        if !is_max {
            continue;
        }
        let lo = t.saturating_sub(half);
        let hi = (t + half + 1).min(n);
        let mean = (prefix[hi] - prefix[lo]) / (hi - lo) as f64;
        if x as f64 <= mean + 0.08 * max as f64 {
            continue;
        }
        if let Some(last) = picked.last_mut() {
            if (t - last.0) as f64 / frame_rate < ONSET_MIN_SPACING_SECONDS {
                if x > last.1 {
                    *last = (t, x);
                }
                continue;
            }
        }
        picked.push((t, x));
    }
    let refine = |t: usize| -> f64 {
        if t == 0 || t + 1 >= n {
            return t as f64;
        }
        let (a, b, c) = (v[t - 1] as f64, v[t] as f64, v[t + 1] as f64);
        let d = a - 2.0 * b + c;
        if d.abs() < 1e-12 {
            t as f64
        } else {
            t as f64 + (0.5 * (a - c) / d).clamp(-0.5, 0.5)
        }
    };
    picked.into_iter().map(|(t, _)| refine(t) / frame_rate).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_isolated_peaks_and_merges_close_ones() {
        let fr = 100.0;
        let mut flux = vec![0.0f32; 500];
        flux[100] = 1.0;
        flux[101] = 0.6; // within 50 ms of 100 → merged
        flux[300] = 0.8;
        flux[303] = 0.9; // 30 ms later and larger → replaces 300
        flux[450] = 0.05; // below 0.1·max
        let peaks = onset_peaks(&flux, fr);
        assert_eq!(peaks.len(), 2, "{peaks:?}");
        // The first peak leans towards its 0.6 neighbour: parabola through
        // (0, 1.0, 0.6) → +0.214 frames; the second is symmetric.
        assert!((peaks[0] - (1.0 + 0.5 * (0.0 - 0.6) / (0.0 - 2.0 + 0.6) / fr)).abs() < 1e-9, "{peaks:?}");
        assert!((peaks[1] - 3.03).abs() < 1e-9, "{peaks:?}");
    }

    #[test]
    fn plateaus_are_placed_between_their_frames() {
        // A 3-frame-smoothed, fractionally delayed click: [0.72, 1, 1, 0.28]
        // at frames 10..14 is centred at 11.5 frames.
        let fr = 100.0;
        let mut flux = vec![0.0f32; 200];
        flux[10] = 0.72;
        flux[11] = 1.0;
        flux[12] = 1.0;
        flux[13] = 0.28;
        let peaks = onset_peaks(&flux, fr);
        assert_eq!(peaks.len(), 1);
        assert!((peaks[0] - 0.115).abs() < 1e-9, "{peaks:?}");
        // Never more than half a frame, and edge peaks are not refined.
        let mut edge = vec![0.0f32; 200];
        edge[0] = 1.0;
        edge[199] = 1.0;
        assert_eq!(onset_peaks(&edge, fr), vec![0.0, 1.99]);
    }

    #[test]
    fn degenerate_inputs() {
        assert!(onset_peaks(&[], 100.0).is_empty());
        assert!(onset_peaks(&[0.0; 50], 100.0).is_empty());
        assert!(onset_peaks(&[1.0, f32::NAN, 0.5], 0.0).is_empty());
        assert_eq!(onset_peaks(&[1.0, f32::NAN, 0.5], 100.0), vec![0.0]);
        // A lone sample equals its local mean, so it is not an onset.
        assert!(onset_peaks(&[1.0], 100.0).is_empty());
    }

    #[test]
    fn adaptive_threshold_rejects_small_bumps_on_a_plateau() {
        let fr = 100.0;
        let mut flux = vec![0.5f32; 400];
        flux[200] = 0.53; // local max but only 0.03 above the local mean (< 0.08·max)
        flux[300] = 1.0;
        assert_eq!(onset_peaks(&flux, fr), vec![3.0]);
    }
}
