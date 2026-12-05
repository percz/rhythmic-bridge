//! WAV stems via `hound`: 16/24-bit integer or 32-bit float, stereo.
//!
//! Integer formats clamp samples to ±1 and count every sample beyond full
//! scale as clipped; nothing is normalised or limited. Mono buffers are
//! up-mixed to stereo (both channels identical); buffers with more channels
//! are written as they are.

use crate::json::ensure_parent;
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use rb_core::{AudioBuffer, RbError, RbResult};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Bit depths accepted by [`write_wav`]: 16 and 24 (integer PCM) and 32 (IEEE float).
pub const SUPPORTED_BITS: [u16; 3] = [16, 24, 32];

/// What [`write_wav`] found while converting a buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WavReport {
    /// Frames written (per channel).
    pub frames: u64,
    /// Samples (not frames) that exceeded ±1.0 and were clamped (integer
    /// formats), plus any non-finite samples, which are written as 0 in every
    /// format.
    pub clipped_samples: u64,
    /// Largest absolute sample value seen before clamping.
    pub peak: f32,
}

impl WavReport {
    /// Peak in dBFS (`-180` for silence).
    pub fn peak_dbfs(&self) -> f64 {
        rb_core::gain_to_db(self.peak)
    }
}

fn wav_error(path: &Path, action: &str, e: &hound::Error) -> RbError {
    RbError::Export(format!("cannot {action} {}: {e}", path.display()))
}

/// Check that `bits` is one of [`SUPPORTED_BITS`].
pub fn check_bits(bits: u16) -> RbResult<()> {
    if SUPPORTED_BITS.contains(&bits) {
        Ok(())
    } else {
        Err(RbError::invalid(format!("bit depth must be 16, 24 or 32 (float), got {bits}")))
    }
}

/// Write `buf` to `path` as a WAV file with `bits` bits per sample (16/24 = integer
/// PCM, 32 = float). Mono input is up-mixed to stereo. Returns the frame count,
/// clipped-sample count and peak.
pub fn write_wav(buf: &AudioBuffer, path: &Path, bits: u16) -> RbResult<WavReport> {
    check_bits(bits)?;
    if buf.sample_rate == 0 {
        return Err(RbError::invalid("sample rate must be positive"));
    }
    if buf.channels == 0 {
        return Err(RbError::invalid("channel count must be positive"));
    }
    let upmixed;
    let src = if buf.channels == 1 {
        upmixed = buf.to_stereo();
        &upmixed
    } else {
        buf
    };
    ensure_parent(path)?;
    let spec = WavSpec {
        channels: src.channels,
        sample_rate: src.sample_rate,
        bits_per_sample: bits,
        sample_format: if bits == 32 { SampleFormat::Float } else { SampleFormat::Int },
    };
    let mut writer = WavWriter::create(path, spec).map_err(|e| wav_error(path, "create", &e))?;
    let frames = src.frames();
    let samples = &src.data[..frames * usize::from(src.channels)];
    let mut report = WavReport { frames: frames as u64, clipped_samples: 0, peak: 0.0 };
    if bits == 32 {
        for &v in samples {
            let v = if v.is_finite() {
                v
            } else {
                report.clipped_samples += 1;
                0.0
            };
            report.peak = report.peak.max(v.abs());
            writer.write_sample(v).map_err(|e| wav_error(path, "write", &e))?;
        }
    } else {
        let scale = ((1i32 << (bits - 1)) - 1) as f32;
        for &v in samples {
            let v = if v.is_finite() {
                v
            } else {
                report.clipped_samples += 1;
                0.0
            };
            let magnitude = v.abs();
            report.peak = report.peak.max(magnitude);
            if magnitude > 1.0 {
                report.clipped_samples += 1;
            }
            let q = (v.clamp(-1.0, 1.0) * scale).round() as i32;
            writer.write_sample(q).map_err(|e| wav_error(path, "write", &e))?;
        }
    }
    writer.finalize().map_err(|e| wav_error(path, "finalise", &e))?;
    Ok(report)
}

/// Read a WAV file into an interleaved `f32` buffer (integer formats are scaled
/// to ±1; the channel count and sample rate are kept).
pub fn read_wav(path: &Path) -> RbResult<AudioBuffer> {
    let mut reader = WavReader::open(path).map_err(|e| wav_error(path, "open", &e))?;
    let spec = reader.spec();
    if spec.channels == 0 || spec.sample_rate == 0 {
        return Err(RbError::Export(format!("{} has no channels or no sample rate", path.display())));
    }
    let data: Vec<f32> = match spec.sample_format {
        SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|e| wav_error(path, "read", &e))?,
        SampleFormat::Int => {
            let bits = spec.bits_per_sample.clamp(1, 32);
            let scale = 1.0 / 2f64.powi(i32::from(bits) - 1);
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| (f64::from(v) * scale) as f32))
                .collect::<Result<Vec<f32>, _>>()
                .map_err(|e| wav_error(path, "read", &e))?
        }
    };
    Ok(AudioBuffer { sample_rate: spec.sample_rate, channels: spec.channels, data })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    fn ramp_buffer() -> AudioBuffer {
        let left: Vec<f32> = (0..200).map(|i| (i as f32 / 100.0) - 1.0).collect();
        let right: Vec<f32> = left.iter().map(|v| -v * 0.5).collect();
        AudioBuffer::from_stereo(48_000, &left, &right)
    }

    #[test]
    fn round_trip_24_bit_counts_clipping() {
        let dir = temp_dir("wav24");
        let mut buf = ramp_buffer();
        buf.data[10] = 1.5;
        buf.data[11] = -1.25;
        buf.data[12] = f32::NAN;
        let path = dir.join("stem.wav");
        let report = write_wav(&buf, &path, 24).unwrap();
        assert_eq!(report.frames, 200);
        assert_eq!(report.clipped_samples, 3);
        assert!((report.peak - 1.5).abs() < 1e-6);
        let back = read_wav(&path).unwrap();
        assert_eq!(back.sample_rate, 48_000);
        assert_eq!(back.channels, 2);
        assert_eq!(back.frames(), 200);
        let lsb = 1.0 / 8_388_607.0;
        for (i, (&a, &b)) in buf.data.iter().zip(&back.data).enumerate() {
            let expected = if a.is_finite() { a.clamp(-1.0, 1.0) } else { 0.0 };
            assert!((expected - b).abs() <= lsb * 1.01, "sample {i}: {expected} vs {b}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trip_float_is_exact_and_unclamped() {
        let dir = temp_dir("wav32");
        let mut buf = ramp_buffer();
        buf.data[0] = 2.5;
        let path = dir.join("float.wav");
        let report = write_wav(&buf, &path, 32).unwrap();
        assert_eq!(report.clipped_samples, 0);
        assert!((report.peak - 2.5).abs() < 1e-6);
        let back = read_wav(&path).unwrap();
        assert_eq!(back.data, buf.data);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mono_is_upmixed_and_16_bit_is_close() {
        let dir = temp_dir("wav16");
        let mono = AudioBuffer::from_mono(44_100, vec![0.0, 0.25, -0.5, 1.0]);
        let path = dir.join("mono.wav");
        let report = write_wav(&mono, &path, 16).unwrap();
        assert_eq!(report.frames, 4);
        let back = read_wav(&path).unwrap();
        assert_eq!(back.channels, 2);
        assert_eq!(back.sample_rate, 44_100);
        for (frame, &v) in mono.data.iter().enumerate() {
            assert!((back.sample(frame, 0) - v).abs() < 1.0 / 32_000.0);
            assert!((back.sample(frame, 1) - v).abs() < 1.0 / 32_000.0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_bad_input_without_panicking() {
        let dir = temp_dir("wavbad");
        let path = dir.join("x.wav");
        assert!(write_wav(&ramp_buffer(), &path, 20).is_err());
        assert!(write_wav(&AudioBuffer::silent(0, 2, 10), &path, 24).is_err());
        let empty = AudioBuffer::silent(48_000, 2, 0);
        let report = write_wav(&empty, &path, 24).unwrap();
        assert_eq!(report.frames, 0);
        assert_eq!(read_wav(&path).unwrap().frames(), 0);
        assert!(read_wav(&dir.join("missing.wav")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
