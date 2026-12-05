//! Schroeder reverb: four parallel damped feedback combs into two series
//! all-passes, one set per channel with the right-hand comb lengths offset by
//! half a millisecond for stereo width.
//!
//! Stability: every comb's loop gain is at most `COMB_FEEDBACK` (0.77) at any
//! frequency (the damping low-pass has unit gain at DC and less above), and
//! the all-passes are true unit-magnitude Schroeder sections with poles at
//! radius `ALLPASS_GAIN^(1/D)` < 1, so the structure cannot run away. The
//! −60 dB time is about 1.2 s (26 trips round the longest comb).

use rb_core::AudioBuffer;

/// Comb delay lengths in milliseconds.
pub const COMB_MS: [f64; 4] = [29.7, 37.1, 41.1, 43.7];
/// All-pass delay lengths in milliseconds.
pub const ALLPASS_MS: [f64; 2] = [5.0, 1.7];
/// Comb feedback gain.
pub const COMB_FEEDBACK: f32 = 0.77;
/// One-pole damping inside the comb feedback (0 = none).
pub const COMB_DAMPING: f32 = 0.25;
/// All-pass gain.
pub const ALLPASS_GAIN: f32 = 0.7;
/// Right-channel comb length offset in milliseconds.
pub const STEREO_SPREAD_MS: f64 = 0.5;
/// Scaling applied to the summed combs so that the wet signal has roughly the
/// energy of the dry signal at `wet = 1`.
pub const COMB_SUM_GAIN: f32 = 0.3;
/// Length of the audible tail after the last input (seconds); the comb
/// feedback has decayed by more than 60 dB after this time.
pub const TAIL_SECONDS: f64 = 1.5;

/// Seconds of extra buffer a render must keep for the reverb tail.
pub fn tail_seconds(wet: f64) -> f64 {
    if wet_amount(wet) > 0.0 {
        TAIL_SECONDS
    } else {
        0.0
    }
}

/// Sanitised wet amount in `[0, 1]`.
pub fn wet_amount(wet: f64) -> f64 {
    if wet.is_finite() {
        wet.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Dry gain used alongside a given wet amount: `1 − 0.3 · wet`.
pub fn dry_amount(wet: f64) -> f64 {
    1.0 - 0.3 * wet_amount(wet)
}

fn delay_samples(ms: f64, sample_rate: u32) -> usize {
    ((ms * sample_rate as f64 / 1000.0).round() as usize).max(1)
}

#[derive(Clone, Debug)]
struct Comb {
    buf: Vec<f32>,
    idx: usize,
    store: f32,
}

impl Comb {
    fn new(len: usize) -> Comb {
        Comb { buf: vec![0.0; len.max(1)], idx: 0, store: 0.0 }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let out = self.buf[self.idx];
        self.store = out * (1.0 - COMB_DAMPING) + self.store * COMB_DAMPING;
        self.buf[self.idx] = x + self.store * COMB_FEEDBACK;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }
}

#[derive(Clone, Debug)]
struct Allpass {
    buf: Vec<f32>,
    idx: usize,
}

impl Allpass {
    fn new(len: usize) -> Allpass {
        Allpass { buf: vec![0.0; len.max(1)], idx: 0 }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        // Schroeder all-pass: v[n] = x[n] + g·v[n−D], y[n] = v[n−D] − g·v[n],
        // i.e. H(z) = (z^−D − g) / (1 − g·z^−D), unit magnitude everywhere.
        let delayed = self.buf[self.idx];
        let v = x + delayed * ALLPASS_GAIN;
        let out = delayed - ALLPASS_GAIN * v;
        self.buf[self.idx] = v;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }
}

#[derive(Clone, Debug)]
struct Channel {
    combs: Vec<Comb>,
    allpasses: Vec<Allpass>,
}

impl Channel {
    fn new(sample_rate: u32, spread_ms: f64) -> Channel {
        Channel {
            combs: COMB_MS.iter().map(|ms| Comb::new(delay_samples(ms + spread_ms, sample_rate))).collect(),
            allpasses: ALLPASS_MS.iter().map(|ms| Allpass::new(delay_samples(*ms, sample_rate))).collect(),
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let mut sum = 0.0;
        for c in &mut self.combs {
            sum += c.process(x);
        }
        let mut y = sum * COMB_SUM_GAIN;
        for a in &mut self.allpasses {
            y = a.process(y);
        }
        y
    }
}

/// Stereo Schroeder reverb producing the wet signal only.
#[derive(Clone, Debug)]
pub struct Reverb {
    left: Channel,
    right: Channel,
}

impl Reverb {
    /// Reverb tuned for `sample_rate` (0 is treated as 1 Hz, i.e. unusable but safe).
    pub fn new(sample_rate: u32) -> Reverb {
        Reverb { left: Channel::new(sample_rate, 0.0), right: Channel::new(sample_rate, STEREO_SPREAD_MS) }
    }

    /// Process one stereo frame and return the wet frame.
    #[inline]
    pub fn process_frame(&mut self, left: f32, right: f32) -> (f32, f32) {
        (self.left.process(left), self.right.process(right))
    }
}

/// Apply the reverb in place with the given wet amount: the output is
/// `dry_amount(wet) · x + wet · reverb(x)`. The buffer is not extended, so the
/// caller should add `tail_seconds(wet)` of silence first if it wants the
/// tail. Mono buffers use the left reverb channel; extra channels beyond two
/// are left dry. A wet amount of zero is a no-op.
pub fn apply_reverb(buf: &mut AudioBuffer, wet: f64) {
    let wet_gain = wet_amount(wet) as f32;
    if wet_gain <= 0.0 || buf.sample_rate == 0 || buf.data.is_empty() {
        return;
    }
    let dry_gain = dry_amount(wet) as f32;
    let ch = buf.channels.max(1) as usize;
    let mut reverb = Reverb::new(buf.sample_rate);
    if ch == 1 {
        for v in &mut buf.data {
            let (w, _) = reverb.process_frame(*v, 0.0);
            *v = dry_gain * *v + wet_gain * w;
        }
        return;
    }
    // `chunks_exact_mut`: a malformed buffer with a trailing partial frame
    // must not panic; the stray samples are left dry.
    for frame in buf.data.chunks_exact_mut(ch) {
        let (l, r) = (frame[0], frame[1]);
        let (wl, wr) = reverb.process_frame(l, r);
        frame[0] = dry_gain * l + wet_gain * wl;
        frame[1] = dry_gain * r + wet_gain * wr;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_response_decays_within_tail() {
        let sr = 48_000;
        let mut buf = AudioBuffer::silent(sr, 2, (TAIL_SECONDS * sr as f64) as usize + 100);
        buf.data[0] = 1.0;
        buf.data[1] = 1.0;
        apply_reverb(&mut buf, 1.0);
        assert!(buf.is_finite());
        // Energy exists shortly after the impulse ...
        let early = buf.slice_frames(1_000, 8_000).rms();
        assert!(early > 1e-4, "early rms {early}");
        // ... and has decayed by more than 60 dB at the end of the tail.
        let tail_start = (TAIL_SECONDS * sr as f64) as usize - 2_400;
        let late = buf.slice_frames(tail_start, tail_start + 2_400).peak();
        assert!(late < 1e-3, "late peak {late}");
        // Left and right differ (stereo spread).
        assert!(buf.data.chunks(2).skip(2_000).take(1_000).any(|f| (f[0] - f[1]).abs() > 1e-6));
    }

    #[test]
    fn zero_wet_is_identity_and_degenerate_rates_are_safe() {
        let mut buf = AudioBuffer::from_stereo(48_000, &[0.5, -0.25], &[0.1, 0.2]);
        let copy = buf.clone();
        apply_reverb(&mut buf, 0.0);
        assert_eq!(buf, copy);
        apply_reverb(&mut buf, f64::NAN);
        assert_eq!(buf, copy);
        let mut mono = AudioBuffer::from_mono(1, vec![1.0; 10]);
        apply_reverb(&mut mono, 0.5);
        assert!(mono.is_finite());
        assert_eq!(tail_seconds(0.0), 0.0);
        assert_eq!(tail_seconds(0.2), TAIL_SECONDS);
        assert!((dry_amount(1.0) - 0.7).abs() < 1e-12);
    }
}
