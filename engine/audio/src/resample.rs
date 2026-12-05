//! Sample-rate conversion, mono mixing and slicing of [`AudioBuffer`]s.

use rb_core::{AudioBuffer, RbError, RbResult};
use rubato::{Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction};

/// Input frames handed to the resampler per call.
const CHUNK_FRAMES: usize = 1024;
/// Sinc filter length in taps when the rate goes up (or stays close).
const SINC_LEN: usize = 128;
/// Longest sinc filter used when the rate goes down; it must stay well
/// below `CHUNK_FRAMES`.
const MAX_SINC_LEN: usize = 512;
/// Number of sub-sample sinc tables.
const OVERSAMPLING: usize = 128;
/// Largest supported rate ratio in either direction (8 kHz ↔ 384 kHz is 48).
/// Beyond it the conversion would take unbounded time and memory.
const MAX_RATIO: f64 = 256.0;

/// Mono copy of `buf` using [`AudioBuffer::to_mono_max`], which keeps
/// anti-phase stereo content from cancelling (what onset analysis wants).
pub fn to_mono(buf: &AudioBuffer) -> AudioBuffer {
    AudioBuffer::from_mono(buf.sample_rate, buf.to_mono_max())
}

/// Copy of `[start_s, end_s)` seconds of `buf`, clamped to the buffer.
///
/// Negative or NaN times become 0, times past the end become the end, and an
/// inverted or empty range yields an empty buffer. Never panics.
pub fn slice(buf: &AudioBuffer, start_s: f64, end_s: f64) -> AudioBuffer {
    buf.slice_frames(buf.frame_at_seconds(start_s), buf.frame_at_seconds(end_s))
}

/// Sinc filter length for a rate `ratio` (output / input), a multiple of 8.
///
/// When downsampling, rubato lowers the cut-off to the output Nyquist but
/// keeps the filter length in *input* frames, so the transition band would
/// widen (and aliasing rejection drop) in proportion. Lengthening the filter
/// by `1 / ratio` keeps the response the same relative to the output rate.
fn sinc_len(ratio: f64) -> usize {
    if ratio >= 1.0 {
        return SINC_LEN;
    }
    let taps = (SINC_LEN as f64 / ratio / 8.0).ceil() * 8.0;
    (taps as usize).clamp(SINC_LEN, MAX_SINC_LEN)
}

fn sinc_params(ratio: f64) -> SincInterpolationParameters {
    SincInterpolationParameters {
        sinc_len: sinc_len(ratio),
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Cubic,
        oversampling_factor: OVERSAMPLING,
        window: WindowFunction::BlackmanHarris2,
    }
}

/// Time alignment of rubato's `SincFixedIn` output.
///
/// Its raw output frame `n` holds the band-limited input at
/// `(n + 1) / ratio − (1 − 1 / OVERSAMPLING)` input frames (the index starts
/// at `−sinc_len / 2` and each sinc table is centred `sinc_len / 2 − 1 +
/// (sub + 1) / OVERSAMPLING` taps into its window; `output_delay()` does not
/// describe this). Prepending `pad` zero input frames and skipping `skip`
/// raw output frames makes output frame `m` the input at exactly `m / ratio`
/// when `skip = (pad + 1 − 1 / OVERSAMPLING) · ratio − 1` is integral, so
/// `pad` is chosen to make it as close to an integer as possible.
/// Returns `(pad, skip)`.
fn alignment(ratio: f64) -> (usize, usize) {
    let sub = 1.0 - 1.0 / OVERSAMPLING as f64;
    let mut best = (1usize, 0usize, f64::INFINITY);
    for pad in 1..=512usize {
        let skip = (pad as f64 + sub) * ratio - 1.0;
        if skip < -0.5 {
            continue;
        }
        let rounded = skip.round().max(0.0);
        let error = (skip - rounded).abs();
        if error < best.2 {
            best = (pad, rounded as usize, error);
        }
        if error < 1e-9 {
            break;
        }
    }
    (best.0, best.1)
}

/// Convert `buf` to `target_rate` with a windowed-sinc resampler (rubato
/// `SincFixedIn`: 128 taps — up to 512 when downsampling, so the anti-alias
/// filter stays equally steep relative to the new Nyquist —
/// Blackman–Harris² window, cubic interpolation, −6 dB at 0.95 × the lower
/// Nyquist frequency).
///
/// * The same rate returns an identical copy; an empty input returns an empty
///   buffer at the target rate.
/// * Any channel count. The output has exactly
///   `round(frames · target / source)` frames, output frame `m` is the input
///   at time `m / target_rate` (the resampler's delay is compensated to a
///   small fraction of a frame), and the level is preserved (a 1 kHz sine
///   stays within a few hundredths of a dB).
/// * Non-finite samples are treated as 0.
///
/// Fails with [`RbError::InvalidParameter`] when either rate is 0 or the
/// rates differ by more than a factor of 256, and with [`RbError::Audio`] if
/// the resampler rejects the configuration.
pub fn resample(buf: &AudioBuffer, target_rate: u32) -> RbResult<AudioBuffer> {
    if target_rate == 0 {
        return Err(RbError::invalid("resample: target sample rate must be positive"));
    }
    if buf.sample_rate == 0 {
        return Err(RbError::invalid("resample: source sample rate must be positive"));
    }
    if buf.sample_rate == target_rate {
        return Ok(buf.clone());
    }
    let ratio = f64::from(target_rate) / f64::from(buf.sample_rate);
    if !(1.0 / MAX_RATIO..=MAX_RATIO).contains(&ratio) {
        return Err(RbError::invalid(format!(
            "resample: cannot convert {} Hz to {target_rate} Hz (rate ratio beyond 1:{MAX_RATIO})",
            buf.sample_rate
        )));
    }
    let channels = usize::from(buf.channels);
    let frames = buf.frames();
    if channels == 0 || frames == 0 {
        return Ok(AudioBuffer::new(target_rate, buf.channels));
    }
    let expected = (frames as f64 * ratio).round() as usize;
    let (pad, skip) = alignment(ratio);
    let mut resampler = SincFixedIn::<f32>::new(ratio, 1.0, sinc_params(ratio), CHUNK_FRAMES, channels)
        .map_err(|e| RbError::Audio(format!("resample: {e}")))?;
    let fail = |e: rubato::ResampleError| RbError::Audio(format!("resample: {e}"));

    // De-interleave into one zero-padded vector per channel.
    let total = pad + frames;
    let mut planar: Vec<Vec<f32>> = vec![vec![0.0; pad]; channels];
    for chan in &mut planar {
        chan.reserve(frames);
    }
    for frame in buf.data.chunks_exact(channels) {
        for (chan, &v) in planar.iter_mut().zip(frame) {
            chan.push(if v.is_finite() { v } else { 0.0 });
        }
    }

    let needed = skip + expected;
    let mut out: Vec<Vec<f32>> = vec![Vec::with_capacity(needed + CHUNK_FRAMES); channels];
    let mut pos = 0;
    while pos < total {
        let want = resampler.input_frames_next();
        let end = (pos + want).min(total);
        let chunk: Vec<&[f32]> = planar.iter().map(|c| &c[pos..end]).collect();
        let produced = if end - pos == want {
            resampler.process(&chunk, None)
        } else {
            resampler.process_partial(Some(chunk.as_slice()), None)
        }
        .map_err(fail)?;
        append(&mut out, produced);
        pos = end;
    }
    // Flush the delay line until the aligned output is long enough.
    while out.first().map_or(0, Vec::len) < needed {
        let produced = resampler.process_partial::<Vec<f32>>(None, None).map_err(fail)?;
        if produced.first().is_none_or(|c| c.is_empty()) {
            break;
        }
        append(&mut out, produced);
    }

    // Interleave the aligned window `[skip, skip + expected)`.
    let mut data = Vec::with_capacity(expected * channels);
    for i in skip..needed {
        for chan in &out {
            data.push(chan.get(i).copied().unwrap_or(0.0));
        }
    }
    Ok(AudioBuffer { sample_rate: target_rate, channels: buf.channels, data })
}

fn append(out: &mut [Vec<f32>], produced: Vec<Vec<f32>>) {
    for (dst, src) in out.iter_mut().zip(produced) {
        dst.extend_from_slice(&src);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::gain_to_db;

    fn sine(sample_rate: u32, hz: f64, seconds: f64, amplitude: f64, channels: u16) -> AudioBuffer {
        let frames = (seconds * f64::from(sample_rate)).round() as usize;
        let mut data = Vec::with_capacity(frames * usize::from(channels));
        for i in 0..frames {
            let t = i as f64 / f64::from(sample_rate);
            let v = (amplitude * (2.0 * std::f64::consts::PI * hz * t).sin()) as f32;
            for _ in 0..channels {
                data.push(v);
            }
        }
        AudioBuffer { sample_rate, channels, data }
    }

    fn rms(data: &[f32]) -> f64 {
        if data.is_empty() {
            return 0.0;
        }
        (data.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / data.len() as f64).sqrt()
    }

    fn check_resample(from: u32, to: u32) {
        let input = sine(from, 1_000.0, 0.5, 0.5, 2);
        let out = resample(&input, to).unwrap();
        assert_eq!(out.sample_rate, to);
        assert_eq!(out.channels, 2);
        let expected = (input.frames() as f64 * f64::from(to) / f64::from(from)).round() as i64;
        assert_eq!(out.frames() as i64, expected, "{from}->{to}: length ratio");
        let level_in = gain_to_db(rms(&input.data) as f32);
        let level_out = gain_to_db(rms(&out.data) as f32);
        assert!((level_in - level_out).abs() < 0.05, "{from}->{to}: level {level_in:.3} dB -> {level_out:.3} dB");
        assert!(out.is_finite());
    }

    #[test]
    fn downsample_44100_to_22050() {
        check_resample(44_100, 22_050);
    }

    #[test]
    fn upsample_44100_to_48000() {
        check_resample(44_100, 48_000);
    }

    /// The residual misalignment is at most half an output frame by
    /// construction and far smaller for the usual studio rates.
    #[test]
    fn alignment_is_near_integral() {
        let residual = |from: u32, to: u32| {
            let ratio = f64::from(to) / f64::from(from);
            let (pad, skip) = alignment(ratio);
            let exact = (pad as f64 + 1.0 - 1.0 / OVERSAMPLING as f64) * ratio - 1.0;
            (exact - skip as f64).abs()
        };
        for (from, to) in [(44_100u32, 22_050u32), (22_050, 44_100), (44_100, 48_000), (48_000, 44_100), (96_000, 48_000), (48_000, 96_000), (44_100, 96_000)] {
            let r = residual(from, to);
            assert!(r < 0.05, "{from}->{to}: residual {r} output frames");
        }
        for (from, to) in [(96_000u32, 22_050u32), (8_000, 192_000), (44_100, 11_025), (37_800, 48_000)] {
            let r = residual(from, to);
            assert!(r <= 0.5, "{from}->{to}: residual {r} output frames");
        }
    }

    /// An impulse must land on the output frame at the same instant, with
    /// its energy concentrated there (no half-frame smear).
    #[test]
    fn timing_is_preserved_for_an_impulse() {
        for (from, to, at, expected_at) in [
            (44_100u32, 22_050u32, 2_000usize, 1_000usize),
            (22_050, 44_100, 1_000, 2_000),
            (44_100, 48_000, 1_470, 1_600),
            (48_000, 44_100, 1_600, 1_470),
            (96_000, 48_000, 3_000, 1_500),
            (96_000, 22_050, 3_200, 735),
            (48_000, 22_050, 3_200, 1_470),
            (192_000, 48_000, 3_200, 800),
            (44_100, 96_000, 1_470, 3_200),
        ] {
            let mut input = AudioBuffer::silent(from, 1, 4_000);
            input.data[at] = 1.0;
            let out = resample(&input, to).unwrap();
            let expected_frames = (4_000.0 * f64::from(to) / f64::from(from)).round() as usize;
            assert_eq!(out.frames(), expected_frames, "{from}->{to}");
            let (peak_index, peak) = out
                .data
                .iter()
                .enumerate()
                .fold((0, 0.0f32), |acc, (i, &v)| if v.abs() > acc.1 { (i, v.abs()) } else { acc });
            assert_eq!(peak_index, expected_at, "{from}->{to}: impulse landed at {peak_index}");
            let expected_peak = f64::from(to).min(f64::from(from)) / f64::from(from);
            assert!(f64::from(peak) > 0.85 * expected_peak, "{from}->{to}: peak {peak} (expected about {expected_peak})");
            // Sub-frame alignment shows as symmetric neighbours (band-limited
            // interpolation legitimately spreads an impulse when upsampling).
            let before = out.data[peak_index - 1].abs();
            let after = out.data[peak_index + 1].abs();
            assert!((before - after).abs() < 0.1 * peak, "{from}->{to}: misaligned impulse {before} {peak} {after}");
        }
    }

    #[test]
    fn any_channel_count_and_degenerate_inputs() {
        let three = sine(48_000, 500.0, 0.05, 0.25, 3);
        let out = resample(&three, 44_100).unwrap();
        assert_eq!(out.channels, 3);
        assert_eq!(out.frames(), 2_205);
        let same = resample(&three, 48_000).unwrap();
        assert_eq!(same, three);
        let empty = resample(&AudioBuffer::new(44_100, 2), 48_000).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.sample_rate, 48_000);
        assert!(matches!(resample(&three, 0), Err(RbError::InvalidParameter(_))));
        assert!(matches!(resample(&AudioBuffer::new(0, 1), 48_000), Err(RbError::InvalidParameter(_))));
        let mut nan = sine(44_100, 100.0, 0.01, 0.5, 1);
        nan.data[3] = f32::NAN;
        assert!(resample(&nan, 48_000).unwrap().is_finite());
        // A single frame still produces the rounded length without panicking.
        let one = AudioBuffer::from_mono(44_100, vec![0.5]);
        assert_eq!(resample(&one, 48_000).unwrap().frames(), 1);
        // round(0.5) rounds away from zero, as the contract says.
        assert_eq!(resample(&one, 22_050).unwrap().frames(), 1);
    }

    #[test]
    fn slice_clamps_without_panicking() {
        let buf = sine(44_100, 100.0, 1.0, 0.5, 2);
        assert_eq!(slice(&buf, 0.25, 0.5).frames(), 11_025);
        assert_eq!(slice(&buf, -1.0, 10.0), buf);
        assert!(slice(&buf, 0.8, 0.2).is_empty());
        assert!(slice(&buf, f64::NAN, f64::NAN).is_empty());
        assert_eq!(slice(&buf, 0.5, f64::INFINITY).frames(), 22_050);
        assert!(slice(&buf, 5.0, 6.0).is_empty());
        assert!(slice(&AudioBuffer::new(44_100, 2), 0.0, 1.0).is_empty());
        let s = slice(&buf, 0.1, 0.2);
        assert_eq!(s.sample_rate, 44_100);
        assert_eq!(s.channels, 2);
        assert_eq!(s.data[0], buf.data[4_410 * 2]);
    }

    #[test]
    fn to_mono_avoids_phase_cancellation() {
        let anti = AudioBuffer::from_stereo(44_100, &[1.0, 0.5], &[-1.0, 0.5]);
        let mono = to_mono(&anti);
        assert_eq!(mono.channels, 1);
        assert_eq!(mono.sample_rate, 44_100);
        assert!(mono.data[0].abs() > 0.9);
        assert!((mono.data[1] - 0.5).abs() < 1e-6);
    }

    /// Requirement: amplitude and length ratio are preserved, for mono and
    /// for stereo with different material per channel. The output is
    /// compared sample by sample with the ideal sine at the new rate, which
    /// checks level, frequency, timing and channel order at once.
    #[test]
    fn mono_and_stereo_match_the_ideal_signal() {
        let tone = |rate: u32, hz: f64, amp: f64, i: usize| amp * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(rate)).sin();
        let rates = [(44_100u32, 48_000u32), (48_000, 44_100), (44_100, 22_050), (48_000, 22_050), (96_000, 48_000), (22_050, 44_100)];
        for (from, to) in rates {
            for channels in [1u16, 2] {
                // Left: 1 kHz at 0.5; right: 310 Hz at 0.25.
                let voices = [(1_000.0, 0.5), (310.0, 0.25)];
                let frames = from as usize / 2 + 1;
                let mut data = Vec::with_capacity(frames * usize::from(channels));
                for i in 0..frames {
                    for &(hz, amp) in voices.iter().take(usize::from(channels)) {
                        data.push(tone(from, hz, amp, i) as f32);
                    }
                }
                let input = AudioBuffer { sample_rate: from, channels, data };
                let out = resample(&input, to).unwrap();
                assert_eq!((out.sample_rate, out.channels), (to, channels));
                let expected_frames = (frames as f64 * f64::from(to) / f64::from(from)).round() as usize;
                assert_eq!(out.frames(), expected_frames, "{from}->{to} x{channels}: length ratio");
                let edge = to as usize / 50;
                for (ch, &(hz, amp)) in voices.iter().take(usize::from(channels)).enumerate() {
                    let mut worst = 0.0f64;
                    let mut sum_sq = 0.0f64;
                    for i in edge..expected_frames - edge {
                        let got = f64::from(out.sample(i, ch));
                        worst = worst.max((got - tone(to, hz, amp, i)).abs());
                        sum_sq += got * got;
                    }
                    assert!(worst < 2e-3 * amp / 0.5, "{from}->{to} x{channels} ch{ch}: off by {worst}");
                    let rms = (sum_sq / (expected_frames - 2 * edge) as f64).sqrt();
                    let level_db = 20.0 * (rms / (amp / 2f64.sqrt())).log10();
                    assert!(level_db.abs() < 0.02, "{from}->{to} x{channels} ch{ch}: level changed by {level_db:.4} dB");
                }
            }
        }
    }

    /// Downsampling must not fold content above the new Nyquist back into
    /// the band (the analysis runs at 22.05 kHz on 44.1/48/96 kHz files).
    #[test]
    fn downsampling_rejects_aliases() {
        for (from, to) in [(44_100u32, 22_050u32), (48_000, 22_050), (96_000, 22_050), (96_000, 48_000), (192_000, 48_000)] {
            let hz = 0.65 * f64::from(to); // 1.3 x the new Nyquist, below the old one
            let n = from as usize / 4;
            let data: Vec<f32> =
                (0..n).map(|i| (0.5 * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(from)).sin()) as f32).collect();
            let out = resample(&AudioBuffer::from_mono(from, data), to).unwrap();
            let middle = &out.data[out.frames() / 4..out.frames() * 3 / 4];
            let level_db = 20.0 * (rms(middle) / (0.5 / 2f64.sqrt())).max(1e-12).log10();
            assert!(level_db < -80.0, "{from}->{to}: alias at {level_db:.1} dB");
        }
        assert_eq!(sinc_len(2.0), 128);
        assert_eq!(sinc_len(0.5), 256);
        assert_eq!(sinc_len(22_050.0 / 96_000.0), 512);
        assert_eq!(sinc_len(0.01), 512);
        assert_eq!(sinc_len(48_000.0 / 44_100.0), 128);
        assert_eq!(sinc_len(44_100.0 / 48_000.0) % 8, 0);
    }

    /// Absurd rate pairs are refused up front instead of running for minutes.
    #[test]
    fn extreme_ratios_are_rejected_quickly() {
        let started = std::time::Instant::now();
        let buf = AudioBuffer::silent(44_100, 2, 1_000);
        assert!(matches!(resample(&buf, u32::MAX), Err(RbError::InvalidParameter(_))));
        assert!(matches!(resample(&buf, 1), Err(RbError::InvalidParameter(_))));
        assert!(matches!(resample(&AudioBuffer::silent(1, 1, 3), 48_000), Err(RbError::InvalidParameter(_))));
        assert!(matches!(resample(&AudioBuffer::new(1, 1), 48_000), Err(RbError::InvalidParameter(_))));
        // The widest pairs that occur in practice still work.
        assert_eq!(resample(&AudioBuffer::silent(8_000, 1, 80), 384_000).unwrap().frames(), 3_840);
        assert_eq!(resample(&AudioBuffer::silent(384_000, 1, 38_400), 8_000).unwrap().frames(), 800);
        assert_eq!(resample(&AudioBuffer::silent(44_100, 2, 1_000), 44_101).unwrap().frames(), 1_000);
        assert!(started.elapsed().as_secs_f64() < 2.0, "took {:?}", started.elapsed());
    }
}
