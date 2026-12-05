//! Waveform overviews and level helpers.

use rb_core::{gain_to_db, AudioBuffer};

/// Most bins [`overview`] returns; a larger request is capped (no display is
/// four million pixels wide, and the request size comes from the UI).
pub const MAX_OVERVIEW_BINS: usize = 1 << 22;

/// `[min, max]` of the channel-averaged mono mix in each of `bins` equal time
/// slices — what a waveform display draws.
///
/// * Bin `b` covers frames `[b · frames / bins, (b + 1) · frames / bins)`, so
///   bin `b` always sits at `b / bins` of the buffer's duration.
/// * `bins == 0` → empty; more than [`MAX_OVERVIEW_BINS`] → capped to it.
/// * Fewer frames than bins → each bin holds the one frame at its start
///   time (`[v, v]`), i.e. the waveform is stretched, never left-packed.
/// * An empty buffer → all bins `[0, 0]`.
/// * Non-finite samples are ignored; a bin without a finite sample is `[0, 0]`.
pub fn overview(buf: &AudioBuffer, bins: usize) -> Vec<[f32; 2]> {
    let bins = bins.min(MAX_OVERVIEW_BINS);
    if bins == 0 {
        return Vec::new();
    }
    let mut out = vec![[0.0f32; 2]; bins];
    let channels = usize::from(buf.channels);
    let frames = buf.frames();
    if channels == 0 || frames == 0 {
        return out;
    }
    let inv = 1.0 / channels as f32;
    let mono = |frame: usize| -> f32 {
        let base = frame * channels;
        buf.data[base..base + channels].iter().sum::<f32>() * inv
    };
    for (bin, slot) in out.iter_mut().enumerate() {
        // u128 arithmetic keeps `bin * frames` from overflowing on huge inputs.
        let start = (bin as u128 * frames as u128 / bins as u128) as usize;
        let end = ((bin as u128 + 1) * frames as u128 / bins as u128) as usize;
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for frame in start..end.max(start + 1).min(frames) {
            let v = mono(frame);
            if v.is_finite() {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        *slot = if lo <= hi { [lo, hi] } else { [0.0, 0.0] };
    }
    out
}

/// RMS level of all samples in dBFS (−180 dB for silence or an empty buffer).
pub fn rms_db(buf: &AudioBuffer) -> f64 {
    gain_to_db(buf.rms())
}

/// Peak absolute sample level in dBFS (−180 dB for silence or an empty buffer).
pub fn peak_db(buf: &AudioBuffer) -> f64 {
    gain_to_db(buf.peak())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_bins_cover_the_buffer() {
        // 10 frames of stereo whose mono mix is 0, 1, -2, 3, -4, 5, -6, 7, -8, 9.
        let mut data = Vec::new();
        for i in 0..10 {
            let v = if i % 2 == 0 { -(i as f32) } else { i as f32 };
            data.push(v + 0.5);
            data.push(v - 0.5);
        }
        let buf = AudioBuffer { sample_rate: 100, channels: 2, data };
        let bins = overview(&buf, 5);
        assert_eq!(bins, vec![[0.0, 1.0], [-2.0, 3.0], [-4.0, 5.0], [-6.0, 7.0], [-8.0, 9.0]]);
        let three = overview(&buf, 3);
        assert_eq!(three.len(), 3);
        assert_eq!(three[0], [-2.0, 1.0]);
        assert_eq!(three[2], [-8.0, 9.0]);
        let one = overview(&buf, 1);
        assert_eq!(one, vec![[-8.0, 9.0]]);
    }

    #[test]
    fn overview_edge_cases() {
        let buf = AudioBuffer::from_mono(100, vec![0.5, -0.25, 0.75]);
        assert!(overview(&buf, 0).is_empty());
        let more = overview(&buf, 6);
        assert_eq!(more, vec![[0.5, 0.5], [0.5, 0.5], [-0.25, -0.25], [-0.25, -0.25], [0.75, 0.75], [0.75, 0.75]]);
        // Not a whole multiple: every bin still shows the frame at its own start time.
        let five: Vec<f32> = overview(&buf, 5).iter().map(|b| b[0]).collect();
        assert_eq!(five, vec![0.5, 0.5, -0.25, -0.25, 0.75]);
        // An absurd bin count is capped instead of exhausting memory.
        assert_eq!(overview(&buf, usize::MAX).len(), MAX_OVERVIEW_BINS);
        // Trailing samples that do not make a whole frame are ignored.
        let ragged = AudioBuffer { sample_rate: 100, channels: 2, data: vec![0.5, 0.5, -1.0, -1.0, 9.0] };
        assert_eq!(overview(&ragged, 1), vec![[-1.0, 0.5]]);
        assert_eq!(overview(&AudioBuffer::new(100, 2), 4), vec![[0.0, 0.0]; 4]);
        let nan = AudioBuffer::from_mono(100, vec![f32::NAN, f32::NAN]);
        assert_eq!(overview(&nan, 1), vec![[0.0, 0.0]]);
        let mixed = AudioBuffer::from_mono(100, vec![f32::NAN, 0.3, -0.1, f32::INFINITY]);
        assert_eq!(overview(&mixed, 1), vec![[-0.1, 0.3]]);
    }

    #[test]
    fn level_helpers() {
        let n = 4_800;
        let data: Vec<f32> = (0..n).map(|i| (2.0 * std::f64::consts::PI * i as f64 / 48.0).sin() as f32).collect();
        let sine = AudioBuffer::from_mono(48_000, data);
        assert!((rms_db(&sine) + 3.01).abs() < 0.05, "{}", rms_db(&sine));
        assert!(peak_db(&sine).abs() < 0.01, "{}", peak_db(&sine));
        let silence = AudioBuffer::silent(48_000, 2, 100);
        assert!(rms_db(&silence) <= -179.0);
        assert!(peak_db(&silence) <= -179.0);
        assert!(rms_db(&AudioBuffer::new(48_000, 1)) <= -179.0);
    }
}
