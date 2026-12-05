//! Interleaved `f32` audio buffer shared by every crate.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioBuffer {
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved samples, `frames * channels` long.
    pub data: Vec<f32>,
}

impl Default for AudioBuffer {
    fn default() -> Self {
        AudioBuffer::new(48_000, 2)
    }
}

impl AudioBuffer {
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        Self { sample_rate, channels: channels.max(1), data: Vec::new() }
    }

    pub fn silent(sample_rate: u32, channels: u16, frames: usize) -> Self {
        let channels = channels.max(1);
        Self { sample_rate, channels, data: vec![0.0; frames * channels as usize] }
    }

    pub fn from_mono(sample_rate: u32, data: Vec<f32>) -> Self {
        Self { sample_rate, channels: 1, data }
    }

    pub fn from_stereo(sample_rate: u32, left: &[f32], right: &[f32]) -> Self {
        let n = left.len().min(right.len());
        let mut data = Vec::with_capacity(n * 2);
        for i in 0..n {
            data.push(left[i]);
            data.push(right[i]);
        }
        Self { sample_rate, channels: 2, data }
    }

    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.data.len() / self.channels as usize
        }
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn duration_seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames() as f64 / self.sample_rate as f64
        }
    }

    pub fn frame_at_seconds(&self, seconds: f64) -> usize {
        (seconds.max(0.0) * self.sample_rate as f64).round() as usize
    }

    #[inline]
    pub fn sample(&self, frame: usize, channel: usize) -> f32 {
        self.data
            .get(frame * self.channels as usize + channel)
            .copied()
            .unwrap_or(0.0)
    }

    /// Channel-averaged mono copy (sum / channels, so a centred stereo signal
    /// keeps its level and anti-phase content cancels — callers that care
    /// about phase cancellation should use `to_mono_max`).
    pub fn to_mono(&self) -> Vec<f32> {
        let ch = self.channels as usize;
        if ch == 1 {
            return self.data.clone();
        }
        let frames = self.frames();
        let inv = 1.0 / ch as f32;
        (0..frames)
            .map(|f| {
                let base = f * ch;
                self.data[base..base + ch].iter().sum::<f32>() * inv
            })
            .collect()
    }

    /// Mono copy that avoids stereo phase cancellation: per frame it takes the
    /// mean of the channels unless they are strongly anti-phase, in which case
    /// it falls back to the mean of their absolute values with the sign of the
    /// larger channel. Good enough for onset analysis.
    pub fn to_mono_max(&self) -> Vec<f32> {
        let ch = self.channels as usize;
        if ch == 1 {
            return self.data.clone();
        }
        let frames = self.frames();
        (0..frames)
            .map(|f| {
                let base = f * ch;
                let slice = &self.data[base..base + ch];
                let mean = slice.iter().sum::<f32>() / ch as f32;
                let mean_abs = slice.iter().map(|v| v.abs()).sum::<f32>() / ch as f32;
                if mean.abs() < 0.25 * mean_abs {
                    let dominant = slice
                        .iter()
                        .copied()
                        .fold(0.0f32, |acc, v| if v.abs() > acc.abs() { v } else { acc });
                    mean_abs.copysign(dominant)
                } else {
                    mean
                }
            })
            .collect()
    }

    pub fn to_stereo(&self) -> AudioBuffer {
        match self.channels {
            2 => self.clone(),
            1 => {
                let mut data = Vec::with_capacity(self.data.len() * 2);
                for &s in &self.data {
                    data.push(s);
                    data.push(s);
                }
                AudioBuffer { sample_rate: self.sample_rate, channels: 2, data }
            }
            _ => {
                let frames = self.frames();
                let ch = self.channels as usize;
                let mut data = Vec::with_capacity(frames * 2);
                for f in 0..frames {
                    data.push(self.data[f * ch]);
                    data.push(self.data[f * ch + 1]);
                }
                AudioBuffer { sample_rate: self.sample_rate, channels: 2, data }
            }
        }
    }

    pub fn peak(&self) -> f32 {
        self.data.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    pub fn rms(&self) -> f32 {
        if self.data.is_empty() {
            return 0.0;
        }
        (self.data.iter().map(|v| v * v).sum::<f32>() / self.data.len() as f32).sqrt()
    }

    pub fn is_finite(&self) -> bool {
        self.data.iter().all(|v| v.is_finite())
    }

    pub fn resize_frames(&mut self, frames: usize) {
        self.data.resize(frames * self.channels as usize, 0.0);
    }

    /// Grow (never shrink) to at least `frames` frames.
    pub fn ensure_frames(&mut self, frames: usize) {
        if self.frames() < frames {
            self.resize_frames(frames);
        }
    }

    pub fn scale(&mut self, gain: f32) {
        for v in &mut self.data {
            *v *= gain;
        }
    }

    pub fn slice_frames(&self, start: usize, end: usize) -> AudioBuffer {
        let ch = self.channels as usize;
        let frames = self.frames();
        let s = start.min(frames);
        let e = end.clamp(s, frames);
        AudioBuffer {
            sample_rate: self.sample_rate,
            channels: self.channels,
            data: self.data[s * ch..e * ch].to_vec(),
        }
    }
}

pub fn db_to_gain(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

pub fn gain_to_db(gain: f32) -> f64 {
    20.0 * (gain.max(1e-9) as f64).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_and_duration() {
        let b = AudioBuffer::silent(48_000, 2, 48_000);
        assert_eq!(b.frames(), 48_000);
        assert!((b.duration_seconds() - 1.0).abs() < 1e-9);
        assert_eq!(b.frame_at_seconds(0.5), 24_000);
    }

    #[test]
    fn mono_and_stereo_conversion() {
        let b = AudioBuffer::from_stereo(44_100, &[1.0, 0.5], &[0.0, 0.5]);
        assert_eq!(b.to_mono(), vec![0.5, 0.5]);
        let anti = AudioBuffer::from_stereo(44_100, &[1.0], &[-1.0]);
        assert_eq!(anti.to_mono(), vec![0.0]);
        assert!((anti.to_mono_max()[0].abs() - 1.0).abs() < 1e-6);
        let m = AudioBuffer::from_mono(48_000, vec![0.25]);
        assert_eq!(m.to_stereo().data, vec![0.25, 0.25]);
    }

    #[test]
    fn db_conversions() {
        assert!((db_to_gain(0.0) - 1.0).abs() < 1e-6);
        assert!((db_to_gain(-6.0206) - 0.5).abs() < 1e-4);
        assert!((gain_to_db(0.5) + 6.0206).abs() < 1e-3);
    }
}

/// The rendered bridge voices at one sample rate. Stems share the audition
/// timeline origin (t = 0) and length; `combined` is the plain sum.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct RenderedBridge {
    pub sample_rate: u32,
    pub primary: AudioBuffer,
    pub secondary: AudioBuffer,
    /// The complete generated layer: primary + secondary + both reference
    /// layers (when the single bridge composed the plan).
    pub combined: AudioBuffer,
    /// Outgoing reference layer (single bridge only; same length, else empty).
    #[serde(default)]
    pub outgoing: AudioBuffer,
    /// Incoming reference layer (single bridge only; same length, else empty).
    #[serde(default)]
    pub incoming: AudioBuffer,
}

impl RenderedBridge {
    pub fn duration_seconds(&self) -> f64 {
        self.combined.duration_seconds()
    }
}
