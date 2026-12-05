//! Reading and writing audio files.
//!
//! `.wav` / `.wave` files go through `hound` (8/16/24/32-bit PCM and 32-bit
//! float, any channel count). Everything else — and any WAV that hound
//! rejects — goes through `symphonia` (WAV, AIFF, FLAC and MP3 are enabled
//! in the workspace). Files are only ever read, never modified. Loaded
//! buffers keep at most two channels because the engine works in
//! mono/stereo; extra channels are dropped.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use rb_core::{AudioBuffer, RbError, RbResult};
use serde::{Deserialize, Serialize};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CodecParameters, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The engine works in mono/stereo: [`load_audio`] keeps at most this many
/// channels (the first ones in file order).
pub const MAX_LOAD_CHANNELS: u16 = 2;

/// Header-level description of an audio file, as returned by [`audio_info`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioInfo {
    /// Sample rate in Hz (0 when the container does not state it).
    pub sample_rate: u32,
    /// Channel count as stored in the file ([`load_audio`] keeps at most two).
    pub channels: u16,
    /// Length in frames (samples per channel).
    pub frames: u64,
    /// `frames / sample_rate` (0 when the sample rate is unknown).
    pub duration_seconds: f64,
    /// Human-readable container/codec description, e.g. `"wav pcm 24-bit"`
    /// or `"flac"`.
    pub format: String,
}

impl AudioInfo {
    fn new(sample_rate: u32, channels: u16, frames: u64, format: String) -> Self {
        let duration_seconds = if sample_rate > 0 { frames as f64 / f64::from(sample_rate) } else { 0.0 };
        AudioInfo { sample_rate, channels, frames, duration_seconds, format }
    }
}

/// Lower-case file extension without the dot ("" when there is none).
fn extension(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default()
}

fn is_wav(ext: &str) -> bool {
    matches!(ext, "wav" | "wave")
}

/// `RbError::Audio("<path>: <reason>")`, listing hound's reason too when
/// the WAV reader was tried first.
fn load_error(path: &Path, wav_reason: Option<String>, decoder_reason: String) -> RbError {
    let reason = match wav_reason {
        Some(wav) => format!("wav: {wav}; decoder: {decoder_reason}"),
        None => decoder_reason,
    };
    RbError::Audio(format!("{}: {reason}", path.display()))
}

// ---------------------------------------------------------------------------
// Header information
// ---------------------------------------------------------------------------

/// Describe an audio file from its header, without decoding it.
///
/// WAV files are read with `hound`; other formats (or WAVs hound rejects)
/// are probed with `symphonia`. A container that does not state its length
/// (e.g. an MP3 without a Xing header) is demuxed — not decoded — to add up
/// its packet durations. A WAV header that claims more frames than the file
/// can hold is cut down to that bound. Fails with [`RbError::Audio`]
/// (`"<path>: <reason>"`).
pub fn audio_info(path: &Path) -> RbResult<AudioInfo> {
    let ext = extension(path);
    let mut wav_reason = None;
    if is_wav(&ext) {
        match wav_info(path) {
            Ok(info) => return Ok(info),
            Err(reason) => wav_reason = Some(reason),
        }
    }
    symphonia_info(path, &ext).map_err(|reason| load_error(path, wav_reason, reason))
}

fn wav_info(path: &Path) -> Result<AudioInfo, String> {
    let reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let kind = match spec.sample_format {
        hound::SampleFormat::Float => "float",
        hound::SampleFormat::Int => "pcm",
    };
    let frames = u64::from(reader.duration()).min(max_wav_frames(path, &spec));
    Ok(AudioInfo::new(spec.sample_rate, spec.channels, frames, format!("wav {kind} {}-bit", spec.bits_per_sample)))
}

/// Upper bound on the frames a WAV file of this size can hold (the whole
/// file length divided by the frame size). A header may promise more than
/// is there — a truncated copy, or a streamed file with a placeholder
/// length — and that promise must not be believed.
fn max_wav_frames(path: &Path, spec: &hound::WavSpec) -> u64 {
    let bytes_per_frame = u64::from(spec.bits_per_sample.div_ceil(8).max(1)) * u64::from(spec.channels.max(1));
    std::fs::metadata(path).map_or(u64::MAX, |m| m.len() / bytes_per_frame)
}

/// True when hound ran out of file in the middle of the audio data. hound
/// 3.5 reports that as an `Other` I/O error with a fixed message (see its
/// `ReadExt::read_into`); a genuine device error has another kind or text.
fn is_truncation(error: &hound::Error) -> bool {
    match error {
        hound::Error::IoError(e) => {
            e.kind() == std::io::ErrorKind::UnexpectedEof
                || (e.kind() == std::io::ErrorKind::Other && e.to_string().contains("Failed to read enough bytes"))
        }
        _ => false,
    }
}

/// An opened container with its first audio track selected.
struct Probed {
    format: Box<dyn FormatReader>,
    track_id: u32,
    params: CodecParameters,
}

fn probe(path: &Path, ext: &str) -> Result<Probed, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if !ext.is_empty() {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| e.to_string())?;
    let format = probed.format;
    let (track_id, params) = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .map(|t| (t.id, t.codec_params.clone()))
        .ok_or_else(|| "no audio track found".to_string())?;
    Ok(Probed { format, track_id, params })
}

fn codec_name(params: &CodecParameters) -> String {
    symphonia::default::get_codecs()
        .get_codec(params.codec)
        .map(|d| d.short_name.to_string())
        .unwrap_or_else(|| format!("{:?}", params.codec))
}

fn params_channels(params: &CodecParameters) -> u16 {
    params
        .channels
        .map(|c| c.count())
        .or_else(|| params.channel_layout.map(|l| l.into_channels().count()))
        .unwrap_or(0)
        .min(usize::from(u16::MAX)) as u16
}

/// Frame count stated by the `COMM` chunk when `path` is an AIFF / AIFF-C
/// file, `None` for anything else.
///
/// symphonia 0.5 sizes AIFF audio by the whole `SSND` chunk, which starts
/// with eight bytes of offset/block-size fields, so it decodes eight bytes
/// too many: whatever follows the sound data becomes a few junk samples at
/// the end of the track. `COMM` is authoritative, so both the loader and
/// [`audio_info`] cut the result down to it (never extend it).
fn aiff_frame_count(path: &Path) -> Option<u64> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 12];
    file.read_exact(&mut head).ok()?;
    if &head[..4] != b"FORM" || !matches!(&head[8..], b"AIFF" | b"AIFC") {
        return None;
    }
    // Chunks are `id (4) + big-endian length (4) + data`, padded to even.
    for _ in 0..4_096 {
        let mut chunk = [0u8; 8];
        file.read_exact(&mut chunk).ok()?;
        let len = i64::from(u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        if &chunk[..4] == b"COMM" {
            // channels (2 bytes), then the frame count (4 bytes).
            let mut comm = [0u8; 6];
            file.read_exact(&mut comm).ok()?;
            return Some(u64::from(u32::from_be_bytes([comm[2], comm[3], comm[4], comm[5]])));
        }
        file.seek(SeekFrom::Current(len + (len & 1))).ok()?;
    }
    None
}

fn symphonia_info(path: &Path, ext: &str) -> Result<AudioInfo, String> {
    let mut probed = probe(path, ext)?;
    let sample_rate = probed.params.sample_rate.unwrap_or(0);
    let channels = params_channels(&probed.params);
    let frames = match probed.params.n_frames {
        Some(n) => n,
        None => demux_frames(&mut probed, sample_rate),
    };
    let frames = aiff_frame_count(path).map_or(frames, |stated| frames.min(stated));
    let format = codec_name(&probed.params);
    Ok(AudioInfo::new(sample_rate, channels, frames, format))
}

/// Length of a stream whose header does not state it: the sum of the packet
/// durations of the selected track (demux only, nothing is decoded).
fn demux_frames(probed: &mut Probed, sample_rate: u32) -> u64 {
    let mut ticks: u64 = 0;
    while let Ok(packet) = probed.format.next_packet() {
        if packet.track_id() == probed.track_id {
            ticks = ticks.saturating_add(packet.dur());
        }
    }
    match probed.params.time_base {
        Some(time_base) if sample_rate > 0 => {
            let t = time_base.calc_time(ticks);
            ((t.seconds as f64 + t.frac) * f64::from(sample_rate)).round() as u64
        }
        _ => ticks,
    }
}

// ---------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------

/// Load a whole file into an interleaved `f32` [`AudioBuffer`].
///
/// `.wav` / `.wave` is read with `hound` (8/16/24/32-bit PCM and 32-bit
/// float); any other extension, or a WAV hound cannot read, is decoded with
/// `symphonia`. Files with more than two channels keep the first two. A WAV
/// that ends before its header says it should (truncated copy, unfinished
/// recording) yields the whole frames that are present. Integer PCM is
/// scaled by `1 / 2^(bits − 1)`, so full scale is `[−1, 1)`. The
/// file is only read. Fails with [`RbError::Audio`] (`"<path>: <reason>"`).
pub fn load_audio(path: &Path) -> RbResult<AudioBuffer> {
    let ext = extension(path);
    let mut wav_reason = None;
    if is_wav(&ext) {
        match load_wav(path) {
            Ok(buf) => return Ok(buf),
            Err(reason) => wav_reason = Some(reason),
        }
    }
    load_symphonia(path, &ext).map_err(|reason| load_error(path, wav_reason, reason))
}

fn load_wav(path: &Path) -> Result<AudioBuffer, String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    if spec.channels == 0 {
        return Err("zero channels".to_string());
    }
    let source_channels = usize::from(spec.channels);
    let keep = usize::from(spec.channels.min(MAX_LOAD_CHANNELS));
    // Reserve for what the file can actually hold, not for what its header
    // claims; a file that ends early keeps the whole frames that are there.
    let frames_hint = u64::from(reader.duration()).min(max_wav_frames(path, &spec));
    let mut data = Vec::with_capacity(usize::try_from(frames_hint).unwrap_or(0).saturating_mul(keep));
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for (i, sample) in reader.samples::<f32>().enumerate() {
                let sample = match sample {
                    Ok(sample) => sample,
                    Err(e) if is_truncation(&e) => break,
                    Err(e) => return Err(e.to_string()),
                };
                if i % source_channels < keep {
                    data.push(if sample.is_finite() { sample } else { 0.0 });
                }
            }
        }
        hound::SampleFormat::Int => {
            let bits = spec.bits_per_sample;
            if !(1..=32).contains(&bits) {
                return Err(format!("unsupported bit depth {bits}"));
            }
            let scale = 1.0 / (1u64 << (bits - 1)) as f32;
            for (i, sample) in reader.samples::<i32>().enumerate() {
                let sample = match sample {
                    Ok(sample) => sample,
                    Err(e) if is_truncation(&e) => break,
                    Err(e) => return Err(e.to_string()),
                };
                if i % source_channels < keep {
                    data.push(sample as f32 * scale);
                }
            }
        }
    }
    // A file cut inside a frame: drop the partial frame.
    data.truncate(data.len() / keep * keep);
    Ok(AudioBuffer { sample_rate: spec.sample_rate, channels: keep as u16, data })
}

fn load_symphonia(path: &Path, ext: &str) -> Result<AudioBuffer, String> {
    let mut probed = probe(path, ext)?;
    let mut decoder = symphonia::default::get_codecs()
        .make(&probed.params, &DecoderOptions::default())
        .map_err(|e| e.to_string())?;
    let max_keep = usize::from(MAX_LOAD_CHANNELS);
    let mut sample_rate = 0u32;
    let mut source_channels = 0usize;
    let mut data: Vec<f32> = Vec::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut capacity = 0usize;
    loop {
        let packet = match probed.format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => {
                if data.is_empty() {
                    return Err(e.to_string());
                }
                break;
            }
        };
        if packet.track_id() != probed.track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A corrupt packet is skipped; the rest of the file still loads.
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => {
                if data.is_empty() {
                    return Err(e.to_string());
                }
                break;
            }
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count();
        if channels == 0 || spec.rate == 0 {
            return Err("stream reports no channels or no sample rate".to_string());
        }
        if source_channels == 0 {
            source_channels = channels;
            sample_rate = spec.rate;
        }
        if channels != source_channels || spec.rate != sample_rate {
            // The layout changed mid-stream; keep what was decoded so far.
            break;
        }
        if decoded.frames() == 0 {
            continue;
        }
        if sample_buf.is_none() || decoded.capacity() > capacity {
            capacity = decoded.capacity();
            sample_buf = Some(SampleBuffer::<f32>::new(capacity as u64, spec));
        }
        let Some(buf) = sample_buf.as_mut() else { break };
        buf.copy_interleaved_ref(decoded);
        let samples = buf.samples();
        if channels <= max_keep {
            data.extend_from_slice(samples);
        } else {
            for frame in samples.chunks_exact(channels) {
                data.extend_from_slice(&frame[..max_keep]);
            }
        }
    }
    if source_channels == 0 {
        return Err("no decodable audio found".to_string());
    }
    let keep = source_channels.min(max_keep);
    if let Some(stated) = aiff_frame_count(path) {
        data.truncate(usize::try_from(stated).unwrap_or(usize::MAX).saturating_mul(keep));
    }
    Ok(AudioBuffer { sample_rate, channels: keep as u16, data })
}

// ---------------------------------------------------------------------------
// Saving
// ---------------------------------------------------------------------------

/// Write `buf` as a WAV file.
///
/// `bits` is 16 or 24 (integer PCM, samples clamped to ±1) or 32 (IEEE
/// float, written as-is with non-finite values zeroed). Only whole frames
/// are written. Fails with [`RbError::InvalidParameter`] for another depth
/// or a degenerate buffer, and [`RbError::Audio`] on I/O errors.
pub fn save_wav(buf: &AudioBuffer, path: &Path, bits: u16) -> RbResult<()> {
    if buf.channels == 0 {
        return Err(RbError::invalid("save_wav: buffer has no channels"));
    }
    if buf.sample_rate == 0 {
        return Err(RbError::invalid("save_wav: sample rate must be positive"));
    }
    let sample_format = match bits {
        16 | 24 => hound::SampleFormat::Int,
        32 => hound::SampleFormat::Float,
        other => {
            return Err(RbError::invalid(format!("save_wav: unsupported bit depth {other} (use 16, 24 or 32)")));
        }
    };
    let spec = hound::WavSpec {
        channels: buf.channels,
        sample_rate: buf.sample_rate,
        bits_per_sample: bits,
        sample_format,
    };
    let io = |e: hound::Error| RbError::Audio(format!("{}: {e}", path.display()));
    let mut writer = hound::WavWriter::create(path, spec).map_err(io)?;
    let samples = &buf.data[..buf.frames() * usize::from(buf.channels)];
    match bits {
        16 => {
            for &s in samples {
                writer.write_sample(to_int(s, 32_768.0) as i16).map_err(io)?;
            }
        }
        24 => {
            for &s in samples {
                writer.write_sample(to_int(s, 8_388_608.0)).map_err(io)?;
            }
        }
        _ => {
            for &s in samples {
                writer.write_sample(if s.is_finite() { s } else { 0.0 }).map_err(io)?;
            }
        }
    }
    writer.finalize().map_err(io)
}

/// Scale a unit-range sample to a signed integer of full scale `full`
/// (`2^(bits-1)`), clamping to `[-full, full - 1]`; non-finite values are 0.
/// This is the inverse of the `1 / 2^(bits-1)` scale used when loading, so
/// values representable at that depth round-trip exactly.
fn to_int(s: f32, full: f32) -> i32 {
    if s.is_finite() {
        (s * full).round().clamp(-full, full - 1.0) as i32
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_path(name: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("rb_audio_load_{}_{n}_{name}", std::process::id()))
    }

    fn stereo_sine(sample_rate: u32, frames: usize) -> AudioBuffer {
        let mut data = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f64 / f64::from(sample_rate);
            data.push((0.8 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()) as f32);
            data.push((0.4 * (2.0 * std::f64::consts::PI * 660.0 * t).sin()) as f32);
        }
        AudioBuffer { sample_rate, channels: 2, data }
    }

    #[test]
    fn wav_round_trip_16_24_32() {
        let original = stereo_sine(44_100, 4_410);
        for (bits, tolerance) in [(16u16, 0.5 / 32_768.0 + 1e-7), (24, 2e-7), (32, 0.0)] {
            let path = temp_path(&format!("rt{bits}.wav"));
            save_wav(&original, &path, bits).unwrap();
            let loaded = load_audio(&path).unwrap();
            assert_eq!(loaded.sample_rate, 44_100);
            assert_eq!(loaded.channels, 2);
            assert_eq!(loaded.frames(), original.frames());
            let max_err = original
                .data
                .iter()
                .zip(&loaded.data)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(max_err <= tolerance as f32, "{bits}-bit max error {max_err}");

            let info = audio_info(&path).unwrap();
            assert_eq!(info.sample_rate, 44_100);
            assert_eq!(info.channels, 2);
            assert_eq!(info.frames, 4_410);
            assert!((info.duration_seconds - 0.1).abs() < 1e-9);
            let expected_format = if bits == 32 { "wav float 32-bit".to_string() } else { format!("wav pcm {bits}-bit") };
            assert_eq!(info.format, expected_format);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn multichannel_wav_keeps_first_two_channels() {
        let path = temp_path("four.wav");
        let spec = hound::WavSpec {
            channels: 4,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for frame in 0..100i16 {
            for ch in 0..4i16 {
                writer.write_sample(frame * 10 + ch).unwrap();
            }
        }
        writer.finalize().unwrap();
        let info = audio_info(&path).unwrap();
        assert_eq!((info.channels, info.frames, info.sample_rate), (4, 100, 48_000));
        let loaded = load_audio(&path).unwrap();
        assert_eq!(loaded.channels, 2);
        assert_eq!(loaded.frames(), 100);
        let expected = |frame: usize, ch: usize| (frame * 10 + ch) as f32 / 32_768.0;
        assert!((loaded.sample(7, 0) - expected(7, 0)).abs() < 1e-7);
        assert!((loaded.sample(7, 1) - expected(7, 1)).abs() < 1e-7);
        assert!((loaded.sample(99, 1) - expected(99, 1)).abs() < 1e-7);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn symphonia_fallback_decodes_wav_with_other_extension() {
        let original = stereo_sine(22_050, 2_205);
        let wav = temp_path("fallback.wav");
        save_wav(&original, &wav, 16).unwrap();
        let other = temp_path("fallback.dat");
        std::fs::copy(&wav, &other).unwrap();
        let loaded = load_audio(&other).unwrap();
        assert_eq!(loaded.sample_rate, 22_050);
        assert_eq!(loaded.channels, 2);
        assert_eq!(loaded.frames(), 2_205);
        let max_err = original
            .data
            .iter()
            .zip(&loaded.data)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_err < 1.0 / 32_768.0 + 1e-6, "max error {max_err}");
        let info = audio_info(&other).unwrap();
        assert_eq!((info.sample_rate, info.channels, info.frames), (22_050, 2, 2_205));
        assert!((info.duration_seconds - 0.1).abs() < 1e-9);
        assert!(!info.format.is_empty());
        let _ = std::fs::remove_file(&wav);
        let _ = std::fs::remove_file(&other);
    }

    #[test]
    fn missing_or_garbage_files_are_audio_errors() {
        let missing = temp_path("missing.wav");
        match load_audio(&missing) {
            Err(RbError::Audio(msg)) => assert!(msg.contains("missing.wav"), "{msg}"),
            other => panic!("expected audio error, got {other:?}"),
        }
        assert!(matches!(audio_info(&missing), Err(RbError::Audio(_))));
        let garbage = temp_path("garbage.flac");
        std::fs::write(&garbage, b"this is not audio at all").unwrap();
        assert!(matches!(load_audio(&garbage), Err(RbError::Audio(_))));
        assert!(matches!(audio_info(&garbage), Err(RbError::Audio(_))));
        let _ = std::fs::remove_file(&garbage);
    }

    #[test]
    fn save_wav_validates_and_clamps() {
        let buf = AudioBuffer { sample_rate: 8_000, channels: 1, data: vec![2.0, -2.0, f32::NAN, 0.5] };
        let path = temp_path("clamp.wav");
        assert!(matches!(save_wav(&buf, &path, 8), Err(RbError::InvalidParameter(_))));
        assert!(matches!(save_wav(&AudioBuffer { sample_rate: 0, ..buf.clone() }, &path, 16), Err(RbError::InvalidParameter(_))));
        save_wav(&buf, &path, 16).unwrap();
        let loaded = load_audio(&path).unwrap();
        assert!((loaded.data[0] - 32_767.0 / 32_768.0).abs() < 1e-6);
        assert!((loaded.data[1] + 1.0).abs() < 1e-7);
        assert_eq!(loaded.data[2], 0.0);
        assert!((loaded.data[3] - 0.5).abs() < 1e-4);
        let _ = std::fs::remove_file(&path);
        // Unwritable location.
        let bad = PathBuf::from("/nonexistent-dir-rb-audio/x.wav");
        assert!(matches!(save_wav(&buf, &bad, 16), Err(RbError::Audio(_))));
    }

    /// Deterministic integer test signal: distinct per frame and channel,
    /// covering both signs and the extremes of the bit depth.
    fn int_sample(frame: usize, channel: usize, bits: u16) -> i32 {
        let full = 1i64 << (bits - 1);
        match frame {
            0 => (full - 1) as i32,
            1 => (-full) as i32,
            2 => 0,
            3 => 1,
            4 => -1,
            _ => {
                let span = (2 * full) as u64;
                let v = (frame as u64 * 2_654_435_761 + channel as u64 * 40_503 + 12_345) % span;
                (v as i64 - full) as i32
            }
        }
    }

    /// Requirement: 8/16/24/32-bit PCM and float WAVs at 44.1 k and 48 k,
    /// mono and stereo, load with the exact sample values, channel count,
    /// rate and length — and the file on disk is left byte-for-byte alone.
    #[test]
    fn wav_files_load_exactly_and_are_never_modified() {
        use std::os::unix::fs::PermissionsExt;
        let frames = 1_237usize;
        for sample_rate in [44_100u32, 48_000] {
            for channels in [1u16, 2] {
                for (bits, float) in [(8u16, false), (16, false), (24, false), (32, false), (32, true)] {
                    let name = format!("exact_{sample_rate}_{channels}_{bits}_{float}.wav");
                    let path = temp_path(&name);
                    let sample_format = if float { hound::SampleFormat::Float } else { hound::SampleFormat::Int };
                    let spec = hound::WavSpec { channels, sample_rate, bits_per_sample: bits, sample_format };
                    let mut expected = Vec::with_capacity(frames * usize::from(channels));
                    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
                    for frame in 0..frames {
                        for ch in 0..usize::from(channels) {
                            if float {
                                let v = ((frame * 7 + ch * 3) % 2_001) as f32 / 1_000.0 - 1.0;
                                writer.write_sample(v).unwrap();
                                expected.push(v);
                            } else {
                                let v = int_sample(frame, ch, bits);
                                match bits {
                                    8 => writer.write_sample(v as i8).unwrap(),
                                    16 => writer.write_sample(v as i16).unwrap(),
                                    _ => writer.write_sample(v).unwrap(),
                                }
                                expected.push((f64::from(v) / (1u64 << (bits - 1)) as f64) as f32);
                            }
                        }
                    }
                    writer.finalize().unwrap();
                    // Read-only on disk: loading must not need write access.
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
                    let bytes_before = std::fs::read(&path).unwrap();
                    let modified_before = std::fs::metadata(&path).unwrap().modified().unwrap();

                    let loaded = load_audio(&path).unwrap();
                    assert_eq!(loaded.sample_rate, sample_rate, "{name}");
                    assert_eq!(loaded.channels, channels, "{name}");
                    assert_eq!(loaded.frames(), frames, "{name}");
                    assert_eq!(loaded.data, expected, "{name}: sample values");
                    assert!(loaded.peak() <= 1.0, "{name}");
                    let info = audio_info(&path).unwrap();
                    assert_eq!((info.sample_rate, info.channels, info.frames), (sample_rate, channels, frames as u64), "{name}");

                    assert_eq!(std::fs::read(&path).unwrap(), bytes_before, "{name}: file changed");
                    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), modified_before, "{name}: mtime changed");
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644));
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }

    /// The symphonia path (used for non-`.wav` names and WAVs hound rejects)
    /// must give the same samples as the hound path.
    #[test]
    fn both_decoders_agree_on_24_bit_and_float() {
        for (bits, sample_rate) in [(16u16, 44_100u32), (24, 48_000), (32, 44_100)] {
            let original = stereo_sine(sample_rate, 3_001);
            let wav = temp_path(&format!("agree{bits}.wav"));
            save_wav(&original, &wav, bits).unwrap();
            let other = temp_path(&format!("agree{bits}.audio"));
            std::fs::copy(&wav, &other).unwrap();
            let via_hound = load_audio(&wav).unwrap();
            let via_symphonia = load_audio(&other).unwrap();
            assert_eq!(via_symphonia.sample_rate, sample_rate);
            assert_eq!(via_symphonia.channels, 2);
            assert_eq!(via_symphonia.frames(), 3_001, "{bits}-bit");
            let max_err = via_hound.data.iter().zip(&via_symphonia.data).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(max_err <= 1e-7, "{bits}-bit: decoders differ by {max_err}");
            let _ = std::fs::remove_file(&wav);
            let _ = std::fs::remove_file(&other);
        }
    }

    /// A header that promises far more audio than the file holds (truncated
    /// download, streamed WAV with a 4 GB placeholder length) and an empty
    /// WAV must neither panic nor reserve memory for the promised length.
    #[test]
    fn lying_and_empty_wav_headers_are_handled() {
        let original = stereo_sine(44_100, 1_000);
        let path = temp_path("lying.wav");
        save_wav(&original, &path, 16).unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
        bytes[data_at + 4..data_at + 8].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&0xFFFF_FFF8u32.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        // Everything that is in the file loads, and nothing more is claimed.
        let buf = load_audio(&path).unwrap();
        assert_eq!((buf.sample_rate, buf.channels, buf.frames()), (44_100, 2, 1_000));
        assert_eq!(buf.data, original_quantised(&original));
        let info = audio_info(&path).unwrap();
        assert!((1_000..1_100).contains(&info.frames), "header claimed {} frames", info.frames);
        // Cut in the middle of a frame: the whole frames before the cut load.
        bytes.truncate(data_at + 8 + 4 * 250 + 3);
        std::fs::write(&path, &bytes).unwrap();
        let cut = load_audio(&path).unwrap();
        assert_eq!(cut.frames(), 250);
        assert_eq!(cut.data.len(), 500);
        assert_eq!(cut.data[..], original_quantised(&original)[..500]);
        let _ = std::fs::remove_file(&path);

        let empty = temp_path("empty.wav");
        save_wav(&AudioBuffer::new(48_000, 2), &empty, 24).unwrap();
        let loaded = load_audio(&empty).unwrap();
        assert_eq!((loaded.sample_rate, loaded.channels, loaded.frames()), (48_000, 2, 0));
        assert_eq!(audio_info(&empty).unwrap().frames, 0);
        let _ = std::fs::remove_file(&empty);

        let zero_bytes = temp_path("zero.wav");
        std::fs::write(&zero_bytes, b"").unwrap();
        assert!(matches!(load_audio(&zero_bytes), Err(RbError::Audio(_))));
        let _ = std::fs::remove_file(&zero_bytes);
        // A directory is not a file.
        assert!(matches!(load_audio(&std::env::temp_dir()), Err(RbError::Audio(_))));
    }

    /// What a 16-bit round trip does to a buffer.
    fn original_quantised(buf: &AudioBuffer) -> Vec<f32> {
        buf.data.iter().map(|&s| to_int(s, 32_768.0) as f32 / 32_768.0).collect()
    }

    /// Minimal AIFF writer for the non-WAV decode path: big-endian PCM in a
    /// FORM/AIFF container with COMM and SSND chunks.
    fn aiff_bytes(sample_rate: u32, channels: u16, bits: u16, samples: &[i32]) -> Vec<u8> {
        let bytes_per_sample = usize::from(bits / 8);
        let frames = (samples.len() / usize::from(channels)) as u32;
        // 80-bit IEEE extended sample rate.
        let shift = sample_rate.leading_zeros();
        let exponent = (16_383 + 31 - shift) as u16;
        let mantissa = u64::from(sample_rate << shift) << 32;
        let mut comm = Vec::new();
        comm.extend_from_slice(&channels.to_be_bytes());
        comm.extend_from_slice(&frames.to_be_bytes());
        comm.extend_from_slice(&bits.to_be_bytes());
        comm.extend_from_slice(&exponent.to_be_bytes());
        comm.extend_from_slice(&mantissa.to_be_bytes());
        let mut ssnd = vec![0u8; 8];
        for &s in samples {
            ssnd.extend_from_slice(&s.to_be_bytes()[4 - bytes_per_sample..]);
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"FORM");
        out.extend_from_slice(&((4 + 8 + comm.len() + 8 + ssnd.len()) as u32).to_be_bytes());
        out.extend_from_slice(b"AIFF");
        out.extend_from_slice(b"COMM");
        out.extend_from_slice(&(comm.len() as u32).to_be_bytes());
        out.extend_from_slice(&comm);
        out.extend_from_slice(b"SSND");
        out.extend_from_slice(&(ssnd.len() as u32).to_be_bytes());
        out.extend_from_slice(&ssnd);
        out
    }

    /// AIFF goes through symphonia: exact values, rate, channels, length,
    /// and the file is left alone.
    #[test]
    fn aiff_files_load_exactly() {
        for (sample_rate, channels, bits) in [(48_000u32, 2u16, 16u16), (44_100, 1, 24), (44_100, 2, 24)] {
            let frames = 2_000usize;
            let samples: Vec<i32> = (0..frames * usize::from(channels))
                .map(|i| int_sample(i / usize::from(channels), i % usize::from(channels), bits))
                .collect();
            let path = temp_path(&format!("exact_{sample_rate}_{channels}_{bits}.aiff"));
            let bytes = aiff_bytes(sample_rate, channels, bits, &samples);
            std::fs::write(&path, &bytes).unwrap();
            let loaded = load_audio(&path).unwrap();
            assert_eq!((loaded.sample_rate, loaded.channels, loaded.frames()), (sample_rate, channels, frames));
            let expected: Vec<f32> = samples.iter().map(|&v| (f64::from(v) / (1u64 << (bits - 1)) as f64) as f32).collect();
            let worst = loaded.data.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(worst <= 1e-7, "{bits}-bit AIFF differs by {worst}");
            let info = audio_info(&path).unwrap();
            assert_eq!((info.sample_rate, info.channels, info.frames), (sample_rate, channels, frames as u64));
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "file changed");
            let _ = std::fs::remove_file(&path);
        }
    }
}
