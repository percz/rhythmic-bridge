//! Audio input capture: records an input device (for example a loopback
//! device that Ableton Live sends a track to) into a ring of the last few
//! minutes, so a track that is playing can be sampled and analysed.
//!
//! The callback never allocates or blocks: it writes into a preallocated ring
//! under `try_lock`, and drops the block (counting it) if a reader holds the
//! lock at that moment.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use rb_core::{AudioBuffer, RbError, RbResult};
use serde::{Deserialize, Serialize};

/// An audio input device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputDevice {
    /// Name as the system reports it.
    pub name: String,
    /// Channels of its default configuration.
    pub channels: u16,
    /// Rate of its default configuration.
    pub sample_rate: u32,
    /// The system's default input.
    pub is_default: bool,
}

/// The input devices with a usable default configuration.
pub fn input_devices() -> RbResult<Vec<InputDevice>> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.name().ok());
    let devices = host.input_devices().map_err(|e| RbError::Audio(format!("cannot list input devices: {e}")))?;
    let mut out = Vec::new();
    for d in devices {
        let Ok(name) = d.name() else { continue };
        let Ok(cfg) = d.default_input_config() else { continue };
        out.push(InputDevice { is_default: default.as_deref() == Some(name.as_str()), name, channels: cfg.channels(), sample_rate: cfg.sample_rate().0 });
    }
    Ok(out)
}

struct Ring {
    /// Interleaved stereo.
    data: Vec<f32>,
    /// Next frame to write, modulo the capacity.
    write: usize,
}

struct Shared {
    ring: Mutex<Ring>,
    capacity: usize,
    /// Frames written since the stream started.
    frames: AtomicU64,
    /// Frames lost because a reader held the ring.
    dropped: AtomicU64,
    /// Largest |sample| since the last [`Capture::take_peak`], as f32 bits.
    peak: AtomicU32,
    error: AtomicBool,
}

/// A running input stream. Dropping it stops the capture.
pub struct Capture {
    shared: Arc<Shared>,
    sample_rate: u32,
    device_channels: u16,
    first_channel: u16,
    device_name: String,
    _stream: cpal::Stream,
}

// SAFETY: as for `Player`: the stream is created in `Capture::open`, dropped
// with the `Capture` by its single owner and never touched in between; all
// access goes through `Shared`, which is `Send + Sync`.
unsafe impl Send for Capture {}

impl fmt::Debug for Capture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Capture")
            .field("device", &self.device_name)
            .field("sample_rate", &self.sample_rate)
            .field("first_channel", &self.first_channel)
            .field("frames", &self.frames_written())
            .finish()
    }
}

impl Capture {
    /// Open `device` (by name; `None` = the default input) and record its
    /// channels `first_channel` and `first_channel + 1` (0-based; a single
    /// channel is duplicated) into a ring of `ring_seconds`.
    pub fn open(device: Option<&str>, first_channel: u16, ring_seconds: f64) -> RbResult<Capture> {
        let host = cpal::default_host();
        let dev = match device {
            None => host.default_input_device().ok_or_else(|| RbError::Audio("no default audio input device".into()))?,
            Some(name) => host
                .input_devices()
                .map_err(|e| RbError::Audio(format!("cannot list input devices: {e}")))?
                .find(|d| d.name().is_ok_and(|n| n == name))
                .ok_or_else(|| RbError::Audio(format!("no input device called \"{name}\"")))?,
        };
        let device_name = dev.name().unwrap_or_else(|_| "unknown input device".into());
        let supported = dev.default_input_config().map_err(|e| RbError::Audio(format!("{device_name}: no default input configuration: {e}")))?;
        let config = supported.config();
        let sample_rate = config.sample_rate.0;
        let device_channels = config.channels;
        if sample_rate == 0 || device_channels == 0 {
            return Err(RbError::Audio(format!("{device_name}: unusable input configuration")));
        }
        if first_channel >= device_channels {
            return Err(RbError::invalid(format!("{device_name} has {device_channels} input channels; channel {} does not exist", first_channel + 1)));
        }
        if !(ring_seconds.is_finite() && ring_seconds >= 1.0) {
            return Err(RbError::invalid("capture ring must hold at least one second"));
        }
        let capacity = (ring_seconds.min(600.0) * f64::from(sample_rate)).ceil() as usize;
        let shared = Arc::new(Shared {
            ring: Mutex::new(Ring { data: vec![0.0; capacity * 2], write: 0 }),
            capacity,
            frames: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            peak: AtomicU32::new(0),
            error: AtomicBool::new(false),
        });
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&dev, &config, &shared, first_channel),
            SampleFormat::I16 => build::<i16>(&dev, &config, &shared, first_channel),
            SampleFormat::U16 => build::<u16>(&dev, &config, &shared, first_channel),
            SampleFormat::I8 => build::<i8>(&dev, &config, &shared, first_channel),
            SampleFormat::U8 => build::<u8>(&dev, &config, &shared, first_channel),
            SampleFormat::I32 => build::<i32>(&dev, &config, &shared, first_channel),
            SampleFormat::U32 => build::<u32>(&dev, &config, &shared, first_channel),
            SampleFormat::F64 => build::<f64>(&dev, &config, &shared, first_channel),
            other => Err(RbError::Audio(format!("{device_name}: unsupported input sample format {other:?}"))),
        }?;
        stream.play().map_err(|e| RbError::Audio(format!("{device_name}: cannot start input stream: {e}")))?;
        Ok(Capture { shared, sample_rate, device_channels, first_channel, device_name, _stream: stream })
    }

    /// The device being recorded.
    pub fn device_name(&self) -> &str {
        &self.device_name
    }
    /// Rate of the recording.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    /// Channels the device delivers.
    pub fn device_channels(&self) -> u16 {
        self.device_channels
    }
    /// First recorded channel, 0-based.
    pub fn first_channel(&self) -> u16 {
        self.first_channel
    }
    /// Seconds the ring holds.
    pub fn ring_seconds(&self) -> f64 {
        self.shared.capacity as f64 / f64::from(self.sample_rate)
    }
    /// Frames recorded since the stream started.
    pub fn frames_written(&self) -> u64 {
        self.shared.frames.load(Ordering::Acquire)
    }
    /// Frames lost while the ring was being read.
    pub fn frames_dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }
    /// The stream reported an error (device unplugged, for example).
    pub fn stream_error(&self) -> bool {
        self.shared.error.load(Ordering::Relaxed)
    }
    /// Largest |sample| since the previous call, 0..1 (more if the input clips).
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.shared.peak.swap(0, Ordering::AcqRel))
    }

    /// The audio recorded from frame `start` (a value of [`frames_written`]
    /// taken earlier) until now, at most the ring's length.
    ///
    /// [`frames_written`]: Capture::frames_written
    pub fn since(&self, start: u64) -> AudioBuffer {
        let ring = self.shared.ring.lock().unwrap_or_else(|p| p.into_inner());
        let now = self.shared.frames.load(Ordering::Acquire);
        let n = now.saturating_sub(start).min(self.shared.capacity as u64) as usize;
        let cap = self.shared.capacity;
        let first = (ring.write + cap - n) % cap;
        let mut data = Vec::with_capacity(n * 2);
        let tail = (cap - first).min(n);
        data.extend_from_slice(&ring.data[first * 2..(first + tail) * 2]);
        data.extend_from_slice(&ring.data[..(n - tail) * 2]);
        AudioBuffer { sample_rate: self.sample_rate, channels: 2, data }
    }

    /// The last `seconds` recorded (less if not that much has been).
    pub fn last(&self, seconds: f64) -> AudioBuffer {
        let n = (seconds.max(0.0) * f64::from(self.sample_rate)) as u64;
        self.since(self.frames_written().saturating_sub(n))
    }
}

fn build<T>(device: &cpal::Device, config: &StreamConfig, shared: &Arc<Shared>, first: u16) -> RbResult<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let ch = usize::from(config.channels).max(1);
    let l = usize::from(first);
    let r = if l + 1 < ch { l + 1 } else { l };
    let s = Arc::clone(shared);
    let e = Arc::clone(shared);
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                let frames = data.len() / ch;
                let mut peak = 0.0f32;
                let Ok(mut ring) = s.ring.try_lock() else {
                    s.dropped.fetch_add(frames as u64, Ordering::Relaxed);
                    return;
                };
                let cap = s.capacity;
                let mut w = ring.write;
                for f in 0..frames {
                    let a = data[f * ch + l].to_sample::<f32>();
                    let b = data[f * ch + r].to_sample::<f32>();
                    peak = peak.max(a.abs()).max(b.abs());
                    ring.data[w * 2] = a;
                    ring.data[w * 2 + 1] = b;
                    w += 1;
                    if w == cap {
                        w = 0;
                    }
                }
                ring.write = w;
                s.frames.fetch_add(frames as u64, Ordering::Release);
                drop(ring);
                if peak.is_finite() {
                    s.peak.fetch_max(peak.to_bits(), Ordering::AcqRel);
                }
            },
            move |_| e.error.store(true, Ordering::Relaxed),
            None,
        )
        .map_err(|x| RbError::Audio(format!("cannot open input stream: {x}")))
}
