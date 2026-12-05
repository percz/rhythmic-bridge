//! cpal playback transport.
//!
//! The playback position — frames at the *device* sample rate — is the
//! authoritative clock: the UI polls [`Player::position_samples`] every
//! frame and never runs a timer of its own. All control goes through atomics
//! so the audio callback never blocks: the only lock it touches is taken
//! with `try_lock`, and when that is contended it simply keeps playing the
//! buffer it already holds. The callback never allocates or frees memory.
//!
//! The play flag and the position live in one atomic word, so a command
//! from the owner (`play`, `pause`, `stop`, `seek`) and the callback's
//! per-block advance can never interleave into a state neither of them
//! asked for: the owner always wins and the callback's update is dropped.

use std::fmt;
use std::sync::atomic::{fence, AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use rb_core::{db_to_gain, AudioBuffer, RbError, RbResult};

use crate::resample::resample;

/// Bit 63 of [`Shared::state`]: the transport is running.
const PLAYING_BIT: u64 = 1 << 63;
/// Low 63 bits of [`Shared::state`]: the position in device-rate frames.
const POSITION_MASK: u64 = !PLAYING_BIT;

/// The loop controls as one value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct LoopSetting {
    enabled: bool,
    /// First frame of the loop.
    start: u64,
    /// One past the last frame of the loop.
    end: u64,
}

impl LoopSetting {
    /// The loop as it applies to a buffer of `frames` frames:
    /// `Some((start, end))` with `start < end <= frames`, or `None` when
    /// looping is off or the range is empty, inverted or past the buffer.
    fn effective(self, frames: u64) -> Option<(u64, u64)> {
        let end = self.end.min(frames);
        (self.enabled && self.start < end).then_some((self.start, end))
    }
}

/// State shared between the owner and the audio callback.
struct Shared {
    /// `PLAYING_BIT | position` — one word so both change atomically.
    state: AtomicU64,
    /// Sequence lock over the three loop fields below: odd while the owner
    /// is writing them, so the callback never applies a half-updated range.
    loop_seq: AtomicU32,
    loop_enabled: AtomicBool,
    /// Loop range in frames; the end is exclusive.
    loop_start: AtomicU64,
    loop_end: AtomicU64,
    /// Linear gain stored as `f32` bits.
    gain: AtomicU32,
    /// The buffer the owner considers loaded (device rate, stereo).
    current: Mutex<Option<Arc<AudioBuffer>>>,
    /// Hand-over slot: `install` puts the new buffer here and the callback
    /// swaps it with the one it was playing, so the old buffer is freed by
    /// the owner, never on the audio thread.
    mailbox: Mutex<Option<Arc<AudioBuffer>>>,
    /// Set by `install` (while it holds the mailbox) and cleared by the
    /// callback (while it holds the mailbox).
    pending: AtomicBool,
    /// Length of `current` in frames (0 when nothing is loaded), readable
    /// without the lock.
    loaded_len: AtomicU64,
    /// Set by cpal's error callback (device lost, etc.).
    stream_error: AtomicBool,
}

impl Shared {
    fn new() -> Shared {
        Shared {
            state: AtomicU64::new(0),
            loop_seq: AtomicU32::new(0),
            loop_enabled: AtomicBool::new(false),
            loop_start: AtomicU64::new(0),
            loop_end: AtomicU64::new(0),
            gain: AtomicU32::new(1.0f32.to_bits()),
            current: Mutex::new(None),
            mailbox: Mutex::new(None),
            pending: AtomicBool::new(false),
            loaded_len: AtomicU64::new(0),
            stream_error: AtomicBool::new(false),
        }
    }

    fn lock_current(&self) -> MutexGuard<'_, Option<Arc<AudioBuffer>>> {
        self.current.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_mailbox(&self) -> MutexGuard<'_, Option<Arc<AudioBuffer>>> {
        self.mailbox.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn loaded_frames(&self) -> Option<u64> {
        self.lock_current().as_ref().map(|b| b.frames() as u64)
    }

    /// Replace the state word with `f(word)`, retrying until no other
    /// thread changed it in between; `None` leaves it as it is.
    fn update_state(&self, f: impl Fn(u64) -> Option<u64>) {
        let mut word = self.state.load(Ordering::Acquire);
        while let Some(new) = f(word) {
            match self.state.compare_exchange_weak(word, new, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return,
                Err(actual) => word = actual,
            }
        }
    }

    fn position(&self) -> u64 {
        self.state.load(Ordering::Acquire) & POSITION_MASK
    }

    fn is_playing(&self) -> bool {
        self.state.load(Ordering::Acquire) & PLAYING_BIT != 0
    }

    /// The loop as the callback applies it to a buffer of `frames` frames:
    /// `Some((start, end))` with `start < end <= frames`, or `None` when
    /// looping is off or the range is empty, inverted or past the buffer.
    fn effective_loop(&self, frames: u64) -> Option<(u64, u64)> {
        LoopSetting {
            enabled: self.loop_enabled.load(Ordering::Acquire),
            start: self.loop_start.load(Ordering::Acquire),
            end: self.loop_end.load(Ordering::Acquire),
        }
        .effective(frames)
    }

    /// A consistent copy of the loop fields for the callback, or `None`
    /// while the owner is in the middle of changing them (wait-free).
    fn loop_snapshot(&self) -> Option<LoopSetting> {
        let before = self.loop_seq.load(Ordering::Acquire);
        if before & 1 == 1 {
            return None;
        }
        let setting = LoopSetting {
            enabled: self.loop_enabled.load(Ordering::Acquire),
            start: self.loop_start.load(Ordering::Acquire),
            end: self.loop_end.load(Ordering::Acquire),
        };
        // The three loads above must be complete before the sequence is
        // re-read: an acquire *load* only orders what follows it, so without
        // this fence they could be satisfied after the check and a torn
        // range could pass as consistent.
        fence(Ordering::Acquire);
        (self.loop_seq.load(Ordering::Relaxed) == before).then_some(setting)
    }

    /// Where `stop` and a `play` from the end put the position: the start
    /// of the effective loop, otherwise 0.
    fn restart_frame(&self, frames: u64) -> u64 {
        self.effective_loop(frames).map_or(0, |(start, _)| start)
    }

    /// Make `ready` (device rate, stereo) the loaded buffer and hand it to
    /// the callback. The position is clamped to the new length.
    fn install(&self, ready: Arc<AudioBuffer>) {
        let frames = (ready.frames() as u64).min(POSITION_MASK);
        let (previous, unclaimed) = {
            // `current` stays locked across the hand-over so two loads can
            // never leave the owner's view and the mailbox on different
            // buffers. The callback only ever `try_lock`s the mailbox.
            let mut current = self.lock_current();
            let previous = current.replace(Arc::clone(&ready));
            self.loaded_len.store(frames, Ordering::Release);
            let mut slot = self.lock_mailbox();
            let unclaimed = slot.replace(ready);
            // Raised under the lock: the callback clears it under the same
            // lock, so a hand-over can never be acknowledged for the wrong
            // buffer when two loads follow each other closely.
            self.pending.store(true, Ordering::Release);
            (previous, unclaimed)
        };
        // Old buffers are freed here, on the owner's thread, outside the locks.
        drop(unclaimed);
        drop(previous);
        self.update_state(|word| {
            (word & POSITION_MASK > frames).then_some((word & PLAYING_BIT) | frames)
        });
    }

    /// Start or resume. Without a buffer this does nothing; at the end of
    /// the buffer playback restarts from [`Shared::restart_frame`].
    fn play(&self) {
        let Some(frames) = self.loaded_frames() else {
            return;
        };
        let restart = self.restart_frame(frames);
        self.update_state(|word| {
            let position = word & POSITION_MASK;
            Some(PLAYING_BIT | if position >= frames { restart } else { position })
        });
    }

    fn pause(&self) {
        self.state.fetch_and(POSITION_MASK, Ordering::AcqRel);
    }

    fn stop(&self) {
        let restart = self.restart_frame(self.loaded_frames().unwrap_or(0));
        self.state.store(restart, Ordering::Release);
    }

    /// Move the position to `frame` (clamped to the buffer when one is
    /// loaded), keeping the play flag.
    fn seek(&self, frame: u64) {
        let frame = self.loaded_frames().map_or(frame, |frames| frame.min(frames)).min(POSITION_MASK);
        self.update_state(|word| Some((word & PLAYING_BIT) | frame));
    }

    fn set_loop(&self, enabled: bool, start: u64, end: u64) {
        self.loop_seq.fetch_add(1, Ordering::AcqRel);
        self.loop_enabled.store(enabled, Ordering::Release);
        self.loop_start.store(start, Ordering::Release);
        self.loop_end.store(end, Ordering::Release);
        self.loop_seq.fetch_add(1, Ordering::AcqRel);
    }
}

/// Seconds → device-rate frames: NaN, negative and −∞ become 0, +∞ and
/// huge values saturate at the largest representable position.
fn seconds_to_frames(seconds: f64, sample_rate: u32) -> u64 {
    if seconds.is_nan() || seconds <= 0.0 {
        return 0;
    }
    ((seconds * f64::from(sample_rate)).round() as u64).min(POSITION_MASK)
}

/// Bring `buf` to the device format: resampled to `device_rate` if needed
/// and stereo (mono duplicated, extra channels dropped). A stereo buffer
/// already at the device rate is shared without copying.
fn prepare(buf: Arc<AudioBuffer>, device_rate: u32) -> RbResult<Arc<AudioBuffer>> {
    if buf.sample_rate == 0 {
        return Err(RbError::invalid("Player::load: buffer sample rate must be positive"));
    }
    if buf.channels == 0 {
        return Err(RbError::invalid("Player::load: buffer has no channels"));
    }
    if buf.sample_rate == device_rate {
        return Ok(if buf.channels == 2 { buf } else { Arc::new(buf.to_stereo()) });
    }
    let at_rate = resample(&buf, device_rate)?;
    Ok(Arc::new(if at_rate.channels == 2 { at_rate } else { at_rate.to_stereo() }))
}

/// Audio output transport built on cpal.
///
/// [`Player::new`] opens the default output device with its default stream
/// configuration and starts a stream that renders silence until a buffer is
/// loaded and [`Player::play`] is called. Buffers are converted to the device
/// rate and to stereo on load; the device may have any channel count (L/R go
/// to the first two channels, the rest get silence, a mono device gets the
/// average). Dropping the player stops the stream.
pub struct Player {
    shared: Arc<Shared>,
    sample_rate: u32,
    channels: u16,
    device_name: String,
    /// Keeps the stream alive; dropping the player stops playback.
    _stream: cpal::Stream,
}

// SAFETY: `cpal::Stream` is `!Send` only because some backends (Android's
// AAudio) tie a stream to the thread that created it. Here the stream is
// created in `Player::new` and dropped together with the `Player` by its
// single owner, and it is never touched in between: all control goes through
// the atomics and mutexes in `Shared`, which are `Send + Sync`. The engine
// needs `Send` to keep the player inside a `Mutex` on its own thread.
unsafe impl Send for Player {}

impl fmt::Debug for Player {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Player")
            .field("device", &self.device_name)
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .field("position", &self.position_samples())
            .field("playing", &self.is_playing())
            .field("has_buffer", &self.has_buffer())
            .finish()
    }
}

impl Player {
    /// Open the default output device with its default configuration and
    /// start the (silent) stream. Fails with [`RbError::Audio`] when there is
    /// no output device, its configuration is unusable or its sample format
    /// is not one of i8/i16/i32/i64/u8/u16/u32/u64/f32/f64; the rest of the
    /// engine keeps working without playback.
    pub fn new() -> RbResult<Player> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| RbError::Audio("no default audio output device".to_string()))?;
        let device_name = device.name().unwrap_or_else(|_| "unknown output device".to_string());
        let supported = device
            .default_output_config()
            .map_err(|e| RbError::Audio(format!("{device_name}: no default output configuration: {e}")))?;
        let config = supported.config();
        let sample_rate = config.sample_rate.0;
        let channels = config.channels;
        if sample_rate == 0 || channels == 0 {
            return Err(RbError::Audio(format!(
                "{device_name}: unusable output configuration ({sample_rate} Hz, {channels} channels)"
            )));
        }
        let shared = Arc::new(Shared::new());
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build_stream::<f32>(&device, &config, &shared),
            SampleFormat::I16 => build_stream::<i16>(&device, &config, &shared),
            SampleFormat::U16 => build_stream::<u16>(&device, &config, &shared),
            SampleFormat::I8 => build_stream::<i8>(&device, &config, &shared),
            SampleFormat::U8 => build_stream::<u8>(&device, &config, &shared),
            SampleFormat::I32 => build_stream::<i32>(&device, &config, &shared),
            SampleFormat::U32 => build_stream::<u32>(&device, &config, &shared),
            SampleFormat::I64 => build_stream::<i64>(&device, &config, &shared),
            SampleFormat::U64 => build_stream::<u64>(&device, &config, &shared),
            SampleFormat::F64 => build_stream::<f64>(&device, &config, &shared),
            other => Err(RbError::Audio(format!("{device_name}: unsupported output sample format {other:?}"))),
        }?;
        stream.play().map_err(|e| RbError::Audio(format!("{device_name}: cannot start output stream: {e}")))?;
        Ok(Player { shared, sample_rate, channels, device_name, _stream: stream })
    }

    /// Load a buffer for playback.
    ///
    /// The buffer is resampled to the device rate if needed and brought to
    /// stereo (mono is duplicated, extra channels are dropped); a stereo
    /// buffer already at the device rate is shared without copying. The
    /// current position is clamped to the new length and the play/pause
    /// state is kept, so a re-rendered mix can replace the playing one in
    /// place. Resampling a long track takes a moment on the calling thread.
    /// Fails with [`RbError::InvalidParameter`] for a buffer without
    /// channels or sample rate, or with the resampler's error.
    pub fn load(&self, buf: Arc<AudioBuffer>) -> RbResult<()> {
        self.shared.install(prepare(buf, self.sample_rate)?);
        Ok(())
    }

    /// Start or resume playback. When the position sits at the end of the
    /// buffer, playback restarts from the loop start (when looping) or 0.
    /// Does nothing while no buffer is loaded.
    pub fn play(&self) {
        self.shared.play();
    }

    /// Pause, keeping the position.
    pub fn pause(&self) {
        self.shared.pause();
    }

    /// Stop: pause and move the position to the loop start when a valid
    /// loop is active, otherwise to 0.
    pub fn stop(&self) {
        self.shared.stop();
    }

    /// Move the position to `seconds`, clamped to `[0, duration]`
    /// (NaN and negative values become 0). The play/pause state is kept.
    pub fn seek(&self, seconds: f64) {
        self.shared.seek(seconds_to_frames(seconds, self.sample_rate));
    }

    /// Enable or disable looping over `[start_s, end_s)` seconds. While
    /// looping, the frame before the loop end (or before the end of the
    /// buffer, whichever comes first) is followed by the frame at the loop
    /// start; a position at or past the loop end jumps to the loop start. A
    /// range that is empty, inverted or starts past the buffer plays to the
    /// end and stops like a non-looping transport.
    pub fn set_loop(&self, enabled: bool, start_s: f64, end_s: f64) {
        self.shared.set_loop(
            enabled,
            seconds_to_frames(start_s, self.sample_rate),
            seconds_to_frames(end_s, self.sample_rate),
        );
    }

    /// Set the output gain (linear, clamped to ≥ 0; NaN becomes 0). Applied
    /// per sample in the callback; the output is hard-limited to ±1.
    pub fn set_gain(&self, linear: f32) {
        let gain = if linear.is_finite() { linear.max(0.0) } else { 0.0 };
        self.shared.gain.store(gain.to_bits(), Ordering::Relaxed);
    }

    /// Set the output gain in dB (clamped to −120..+24 dB; NaN becomes −120 dB).
    pub fn set_gain_db(&self, db: f64) {
        let db = if db.is_finite() { db.clamp(-120.0, 24.0) } else { -120.0 };
        self.set_gain(db_to_gain(db));
    }

    /// Current linear gain.
    pub fn gain(&self) -> f32 {
        f32::from_bits(self.shared.gain.load(Ordering::Relaxed))
    }

    /// A lock-free handle on this player's clock for other threads; see
    /// [`TransportClock`].
    pub fn clock(&self) -> TransportClock {
        TransportClock { shared: Arc::clone(&self.shared), sample_rate: self.sample_rate }
    }

    /// Playback position in frames at the device rate — the authoritative clock.
    pub fn position_samples(&self) -> u64 {
        self.shared.position()
    }

    /// Playback position in seconds (`position_samples / sample_rate`).
    pub fn position_seconds(&self) -> f64 {
        self.position_samples() as f64 / f64::from(self.sample_rate)
    }

    /// True while the transport runs; becomes false when the end of the
    /// buffer is reached without looping.
    pub fn is_playing(&self) -> bool {
        self.shared.is_playing()
    }

    /// Device sample rate: the rate of [`Player::position_samples`] and of
    /// every loaded buffer.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Device output channel count.
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Name of the output device.
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// Length of the loaded buffer in seconds (0 when nothing is loaded).
    pub fn duration_seconds(&self) -> f64 {
        self.duration_samples() as f64 / f64::from(self.sample_rate)
    }

    /// Length of the loaded buffer in frames at the device rate (0 when
    /// nothing is loaded).
    pub fn duration_samples(&self) -> u64 {
        self.shared.loaded_frames().unwrap_or(0)
    }

    /// Whether a buffer is loaded.
    pub fn has_buffer(&self) -> bool {
        self.shared.lock_current().is_some()
    }

    /// Whether looping is enabled.
    pub fn loop_enabled(&self) -> bool {
        self.shared.loop_enabled.load(Ordering::Acquire)
    }

    /// Loop range in seconds as `(start, end)`.
    pub fn loop_range_seconds(&self) -> (f64, f64) {
        let rate = f64::from(self.sample_rate);
        (
            self.shared.loop_start.load(Ordering::Acquire) as f64 / rate,
            self.shared.loop_end.load(Ordering::Acquire) as f64 / rate,
        )
    }

    /// True once cpal has reported a stream error (for example the device
    /// disappeared); the position then stops advancing and a new `Player`
    /// is needed.
    pub fn stream_error(&self) -> bool {
        self.shared.stream_error.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // The stream stops with the player; a surviving `TransportClock`
        // must not keep reporting a running transport.
        self.shared.pause();
    }
}

/// A cheap, cloneable, read-only view of a [`Player`]'s clock that can be
/// polled from any thread (`Send + Sync`) without locking — for a UI that
/// reads the position every frame while another thread owns the player and
/// may be busy loading. Obtained from [`Player::clock`]. After the player is
/// dropped the clock keeps its last position and reports not playing.
#[derive(Clone)]
pub struct TransportClock {
    shared: Arc<Shared>,
    sample_rate: u32,
}

impl fmt::Debug for TransportClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TransportClock")
            .field("sample_rate", &self.sample_rate)
            .field("position", &self.position_samples())
            .field("playing", &self.is_playing())
            .finish()
    }
}

impl TransportClock {
    /// Playback position in frames at the device rate (see
    /// [`Player::position_samples`]).
    pub fn position_samples(&self) -> u64 {
        self.shared.position()
    }

    /// Playback position in seconds.
    pub fn position_seconds(&self) -> f64 {
        self.position_samples() as f64 / f64::from(self.sample_rate)
    }

    /// True while the transport runs.
    pub fn is_playing(&self) -> bool {
        self.shared.is_playing()
    }

    /// Device sample rate, the rate of [`TransportClock::position_samples`].
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Length of the loaded buffer in device-rate frames (0 when nothing
    /// is loaded).
    pub fn duration_samples(&self) -> u64 {
        self.shared.loaded_len.load(Ordering::Acquire)
    }

    /// Length of the loaded buffer in seconds (0 when nothing is loaded).
    pub fn duration_seconds(&self) -> f64 {
        self.duration_samples() as f64 / f64::from(self.sample_rate)
    }
}

/// What the audio callback keeps between calls.
#[derive(Default)]
struct CallbackState {
    /// The buffer being played (owned by the callback until the next swap).
    held: Option<Arc<AudioBuffer>>,
    /// Last consistent copy of the loop controls.
    looping: LoopSetting,
}

fn build_stream<T>(device: &cpal::Device, config: &StreamConfig, shared: &Arc<Shared>) -> RbResult<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let out_channels = usize::from(config.channels).max(1);
    let state = Arc::clone(shared);
    let mut local = CallbackState::default();
    let data_fn = move |out: &mut [T], _: &cpal::OutputCallbackInfo| render(&state, &mut local, out, out_channels);
    let error_state = Arc::clone(shared);
    let error_fn = move |_: cpal::StreamError| error_state.stream_error.store(true, Ordering::Relaxed);
    device
        .build_output_stream(config, data_fn, error_fn, None)
        .map_err(|e| RbError::Audio(format!("cannot open output stream: {e}")))
}

/// Gain, then a hard limit to ±1; a non-finite sample becomes silence so a
/// damaged buffer can never reach the device as NaN or infinity.
#[inline]
fn output_sample(sample: f32, gain: f32) -> f32 {
    let v = sample * gain;
    if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// The audio callback body. Never blocks, never allocates or frees, never
/// panics. `out` is interleaved with `out_channels` channels.
///
/// Output frame `i` of this call is buffer frame `position + i`, wrapped
/// from the loop end to the loop start when a loop is active (the position
/// never rests on the loop end); after the last frame of the buffer the rest
/// of the block is silence, the position is left at the buffer length (never
/// past the length the owner has loaded) and the transport stops in that
/// same callback.
fn render<T>(shared: &Shared, local: &mut CallbackState, out: &mut [T], out_channels: usize)
where
    T: SizedSample + FromSample<f32>,
{
    let out_channels = out_channels.max(1);
    // Pick up a newly loaded buffer without waiting: if the owner holds the
    // mailbox right now, keep playing the buffer we already have. The old
    // buffer goes back into the mailbox for the owner to free.
    if shared.pending.load(Ordering::Acquire) {
        let slot = match shared.mailbox.try_lock() {
            Ok(slot) => Some(slot),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(mut slot) = slot {
            std::mem::swap(&mut *slot, &mut local.held);
            shared.pending.store(false, Ordering::Release);
        }
    }
    if let Some(setting) = shared.loop_snapshot() {
        local.looping = setting;
    }
    let silence = T::from_sample(0.0f32);
    let word = shared.state.load(Ordering::Acquire);
    let buf: &AudioBuffer = match local.held.as_deref() {
        Some(buf) if word & PLAYING_BIT != 0 => buf,
        _ => {
            out.fill(silence);
            return;
        }
    };
    let frames = (buf.frames() as u64).min(POSITION_MASK);
    let mut pos = word & POSITION_MASK;
    let gain = f32::from_bits(shared.gain.load(Ordering::Relaxed));
    let active_loop = local.looping.effective(frames);
    let end = active_loop.map_or(frames, |(_, loop_end)| loop_end);
    let src_channels = usize::from(buf.channels).max(1);
    let mut finished = false;
    // A position at or past the end on entry (after a seek, a shorter buffer
    // or a new loop) wraps or stops before any output.
    if pos >= end {
        match active_loop {
            Some((loop_start, _)) => pos = loop_start,
            None => finished = true,
        }
    }
    for frame in out.chunks_mut(out_channels) {
        if finished {
            frame.fill(silence);
            continue;
        }
        let base = pos as usize * src_channels;
        let left = output_sample(buf.data.get(base).copied().unwrap_or(0.0), gain);
        let right = if src_channels > 1 {
            output_sample(buf.data.get(base + 1).copied().unwrap_or(0.0), gain)
        } else {
            left
        };
        if out_channels == 1 {
            frame[0] = T::from_sample(0.5 * (left + right));
        } else {
            frame[0] = T::from_sample(left);
            if let Some(sample) = frame.get_mut(1) {
                *sample = T::from_sample(right);
            }
            for sample in frame.iter_mut().skip(2) {
                *sample = silence;
            }
        }
        pos += 1;
        // Wrap (or stop) right after the last frame, so the published
        // position is always the next frame to be played.
        if pos >= end {
            match active_loop {
                Some((loop_start, _)) => pos = loop_start,
                None => finished = true,
            }
        }
    }
    // Publish the advance (and the stop at the end of the buffer) only if
    // the owner did not issue a command meanwhile: play/pause/stop/seek/load
    // always win over the callback. The owner may have loaded a shorter
    // buffer while this block rendered (the hand-over is picked up at the
    // start of a block), so the position is capped at the length the owner
    // reports: the clock never runs past `duration_samples()`.
    let limit = shared.loaded_len.load(Ordering::Acquire);
    let advanced = if finished { frames.min(limit) } else { PLAYING_BIT | pos.min(limit) };
    let _ = shared.state.compare_exchange(word, advanced, Ordering::AcqRel, Ordering::Relaxed);
}

#[cfg(test)]
mod tests;
