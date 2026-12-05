//! Small `rubato` wrapper: mono resampling to the analysis sample rate.
//!
//! This crate deliberately does not depend on `rb-audio`; the synchronous
//! FFT resampler (`rubato::FftFixedIn`) is deterministic, fast for the
//! common 44.1 k / 48 k → 22.05 k cases and its group delay is compensated so
//! the output is time-aligned with the input.

use rb_core::{RbError, RbResult};
use rubato::{FftFixedIn, Resampler};

/// Input frames fed to the resampler per call.
const CHUNK: usize = 4096;
/// Sub-chunk hint for `FftFixedIn` (keeps the internal FFTs around 1024 samples).
const SUB_CHUNKS: usize = 4;

/// Resample a mono signal from `from_rate` to `to_rate`.
///
/// Identity (a sanitised copy) when the rates are equal. The output has
/// `round(len · to / from)` samples and the resampler's group delay is
/// removed, so sample `i` of the output corresponds to time `i / to_rate`.
/// Non-finite input samples are treated as 0.
pub fn resample_mono(input: &[f32], from_rate: u32, to_rate: u32) -> RbResult<Vec<f32>> {
    if from_rate == 0 || to_rate == 0 {
        return Err(RbError::invalid("sample rates must be positive"));
    }
    let clean = |v: &f32| if v.is_finite() { *v } else { 0.0 };
    if from_rate == to_rate {
        return Ok(input.iter().map(clean).collect());
    }
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let input: Vec<f32> = input.iter().map(clean).collect();
    let expected = (input.len() as f64 * to_rate as f64 / from_rate as f64).round() as usize;
    let mut rs = FftFixedIn::<f32>::new(from_rate as usize, to_rate as usize, CHUNK, SUB_CHUNKS, 1)
        .map_err(|e| RbError::Audio(format!("resampler construction failed: {e}")))?;
    let map_err = |e: rubato::ResampleError| RbError::Audio(format!("resampling failed: {e}"));
    let delay = rs.output_delay();
    let mut out: Vec<f32> = Vec::with_capacity(expected + delay + CHUNK);
    let mut pos = 0;
    while input.len() - pos >= CHUNK {
        let chunk = &input[pos..pos + CHUNK];
        let res = rs.process(&[chunk], None).map_err(map_err)?;
        out.extend_from_slice(&res[0]);
        pos += CHUNK;
    }
    if pos < input.len() {
        let rest = &input[pos..];
        let res = rs.process_partial(Some(&[rest]), None).map_err(map_err)?;
        out.extend_from_slice(&res[0]);
    }
    // Flush the delayed tail.
    let mut guard = 0;
    while out.len() < delay + expected && guard < 4096 {
        let res = rs.process_partial::<&[f32]>(None, None).map_err(map_err)?;
        if res[0].is_empty() {
            break;
        }
        out.extend_from_slice(&res[0]);
        guard += 1;
    }
    let mut result: Vec<f32> = out.into_iter().skip(delay).take(expected).collect();
    result.resize(expected, 0.0);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn sine(sr: u32, seconds: f64, hz: f64) -> Vec<f32> {
        let n = (sr as f64 * seconds) as usize;
        (0..n).map(|i| (2.0 * PI * hz * i as f64 / sr as f64).sin() as f32).collect()
    }

    #[test]
    fn identity_when_rates_match() {
        let v = vec![0.5, f32::NAN, -0.25];
        let out = resample_mono(&v, 22_050, 22_050).unwrap();
        assert_eq!(out, vec![0.5, 0.0, -0.25]);
        assert!(resample_mono(&v, 0, 22_050).is_err());
        assert!(resample_mono(&[], 48_000, 22_050).unwrap().is_empty());
    }

    #[test]
    fn sine_is_preserved_and_aligned() {
        for from in [44_100u32, 48_000, 96_000] {
            let a = sine(from, 2.0, 440.0);
            let out = resample_mono(&a, from, 22_050).unwrap();
            let expected = sine(22_050, 2.0, 440.0);
            assert_eq!(out.len(), expected.len());
            // Compare away from the edges (filter transients).
            let mut err = 0.0f32;
            for i in 2000..expected.len() - 2000 {
                err = err.max((out[i] - expected[i]).abs());
            }
            assert!(err < 0.02, "{from} Hz: max error {err}");
        }
    }

    #[test]
    fn impulse_position_is_preserved() {
        let from = 48_000u32;
        let mut a = vec![0.0f32; from as usize];
        let t = 0.5;
        a[(t * from as f64) as usize] = 1.0;
        let out = resample_mono(&a, from, 22_050).unwrap();
        let (idx, _) = out.iter().enumerate().fold((0, 0.0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m });
        let got = idx as f64 / 22_050.0;
        assert!((got - t).abs() < 0.0005, "impulse moved to {got}");
    }
}
