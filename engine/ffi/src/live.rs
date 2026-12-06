//! Ableton Live link and audio-input sampling commands (see `README.md`).
//!
//! The link reports the Live set (tracks, clips with their audio files,
//! what is playing); a track can then be taken either by sampling it from an
//! audio input while it plays (Track A: "SAMPLING" until enough is recorded)
//! or by loading its clip's file (Track B, which is not playing yet). Live's
//! files are only ever read.

use crate::commands::{adopt_analysis, track_info, Shared};
use crate::engine::{idx, Sampling, TrackState};
use crate::jobs::Jobs;
use rb_analysis::{analyze_region, AnalysisParams};
use rb_core::{Region, SourceRef, TrackId};
use serde_json::{json, Value};
use std::sync::Arc;

type Res = Result<Value, String>;

fn lock(e: &Shared) -> std::sync::MutexGuard<'_, crate::engine::Engine> {
    e.lock().unwrap_or_else(|p| p.into_inner())
}

fn s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn int(req: &Value, name: &str) -> Result<i64, String> {
    req.get(name).and_then(Value::as_i64).ok_or_else(|| format!("\"{name}\" must be an integer"))
}

fn port(req: &Value, name: &str, default: u16) -> Result<u16, String> {
    match req.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p >= 1024).ok_or_else(|| format!("\"{name}\" must be a port 1024..65535")),
    }
}

/// Start listening for the Live device (no effect if already listening on the same ports).
pub fn start(shared: &Shared, req: &Value) -> Res {
    let listen = port(req, "listen_port", rb_live::LISTEN_PORT)?;
    let send = port(req, "send_port", rb_live::SEND_PORT)?;
    let mut e = lock(shared);
    let same = e.live.as_ref().is_some_and(|l| l.listen_port() == listen && l.send_port() == send);
    if !same {
        e.live = None;
        e.live = Some(rb_live::LiveLink::start(listen, send).map_err(|x| format!("cannot listen on 127.0.0.1:{listen}: {x}"))?);
    }
    Ok(status(&e))
}

pub fn stop(shared: &Shared) -> Res {
    let mut e = lock(shared);
    e.live = None;
    Ok(status(&e))
}

/// Link, capture and sampling state.
pub fn status(e: &crate::engine::Engine) -> Value {
    let link = e.live.as_ref().map(|l| {
        let mut v = json!(l.state());
        v["listen_port"] = json!(l.listen_port());
        v["send_port"] = json!(l.send_port());
        v
    });
    let capture = e.capture.as_ref().map(|c| {
        json!({
            "device": c.device_name(), "sample_rate": c.sample_rate(), "device_channels": c.device_channels(),
            "first_channel": c.first_channel(), "ring_seconds": c.ring_seconds(),
            "seconds": c.frames_written() as f64 / f64::from(c.sample_rate().max(1)),
            "peak": c.take_peak(), "dropped_frames": c.frames_dropped(), "error": c.stream_error(),
        })
    });
    let sampling = e.sampling.as_ref().map(|sm| {
        let have = e.capture.as_ref().map(|c| c.frames_written().saturating_sub(sm.start_frame) as f64 / f64::from(c.sample_rate().max(1))).unwrap_or(0.0);
        json!({
            "track": if sm.track == TrackId::A { "a" } else { "b" },
            "seconds_needed": sm.seconds, "seconds_captured": have.min(sm.seconds), "label": sm.label,
            "ready": have >= sm.seconds,
        })
    });
    json!({"link": link, "capture": capture, "sampling": sampling})
}

fn with_link(shared: &Shared, f: impl FnOnce(&rb_live::LiveLink) -> std::io::Result<()>) -> Res {
    let e = lock(shared);
    let l = e.live.as_ref().ok_or("the Live link is not running")?;
    f(l).map_err(s)?;
    Ok(json!({}))
}

pub fn fire(shared: &Shared, req: &Value) -> Res {
    let (t, slot) = (int(req, "track_index")? as i32, int(req, "slot")? as i32);
    with_link(shared, |l| l.fire(t, slot))
}

pub fn stop_track(shared: &Shared, req: &Value) -> Res {
    let t = int(req, "track_index")? as i32;
    with_link(shared, |l| l.stop_track(t))
}

pub fn rescan(shared: &Shared) -> Res {
    with_link(shared, |l| l.rescan())
}

pub fn audio_inputs() -> Res {
    rb_audio::input_devices().map(|d| json!(d)).map_err(s)
}

/// Open an input: `device` (name, or null for the default) and `first_channel` (0-based).
pub fn capture_open(shared: &Shared, req: &Value) -> Res {
    let device = req.get("device").and_then(Value::as_str).map(str::to_string);
    let first = req.get("first_channel").and_then(Value::as_u64).unwrap_or(0).min(255) as u16;
    let ring = req.get("ring_seconds").and_then(Value::as_f64).unwrap_or(120.0).clamp(10.0, 600.0);
    let mut e = lock(shared);
    e.sampling = None;
    e.capture = None;
    e.capture = Some(rb_audio::Capture::open(device.as_deref(), first, ring).map_err(s)?);
    Ok(status(&e))
}

pub fn capture_close(shared: &Shared) -> Res {
    let mut e = lock(shared);
    e.sampling = None;
    e.capture = None;
    Ok(status(&e))
}

/// Start sampling a track from the input: what arrives from now on, until
/// `seconds` have been recorded.
pub fn sample_start(shared: &Shared, req: &Value) -> Res {
    let t = crate::commands::track(req)?;
    let seconds = req.get("seconds").and_then(Value::as_f64).unwrap_or(16.0);
    if !(4.0..=120.0).contains(&seconds) {
        return Err("\"seconds\" must be 4..120".into());
    }
    let label = req.get("label").and_then(Value::as_str).unwrap_or("Live input").to_string();
    let mut e = lock(shared);
    let c = e.capture.as_ref().ok_or("choose an audio input first")?;
    if seconds > c.ring_seconds() {
        return Err(format!("the input keeps only {:.0} s", c.ring_seconds()));
    }
    let start_frame = c.frames_written();
    e.sampling = Some(Sampling { track: t, start_frame, seconds, label });
    Ok(status(&e))
}

pub fn sample_cancel(shared: &Shared) -> Res {
    let mut e = lock(shared);
    e.sampling = None;
    Ok(status(&e))
}

/// Take what has been sampled (all of it if `early`, else only once
/// `seconds` are in) as the track, analyse all of it and recompose.
pub fn sample_finish(shared: &Shared, jobs: &Arc<Jobs>, req: &Value) -> Res {
    let early = req.get("early").and_then(Value::as_bool).unwrap_or(false);
    let mut e = lock(shared);
    let sm = e.sampling.clone().ok_or("nothing is being sampled")?;
    let c = e.capture.as_ref().ok_or("the audio input is closed")?;
    let rate = f64::from(c.sample_rate().max(1));
    let have = c.frames_written().saturating_sub(sm.start_frame) as f64 / rate;
    if have < sm.seconds && !early {
        return Err(format!("only {have:.1} of {:.0} s sampled so far", sm.seconds));
    }
    if have < 4.0 {
        return Err("sample at least 4 s".into());
    }
    let mut buf = c.since(sm.start_frame);
    let keep = (sm.seconds * rate) as usize * 2;
    if buf.data.len() > keep {
        buf.data.truncate(keep);
    }
    e.sampling = None;
    drop(e);
    let shared = Arc::clone(shared);
    let id = jobs.spawn(move |p| adopt_sample(&shared, sm.track, buf, &sm.label, &|x| p.set(x)));
    Ok(json!({"job": id}))
}

/// Make `buf` track `t` (named `label`), analyse all of it and recompose.
fn adopt_sample(shared: &Shared, t: TrackId, buf: rb_core::AudioBuffer, label: &str, progress: &dyn Fn(f32)) -> Res {
    progress(0.05);
    let len = buf.duration_seconds();
    let a = analyze_region(&buf, Region::new(0.0, len), SourceRef::track(t), &AnalysisParams::default(), &|x| progress(0.05 + x * 0.85)).map_err(s)?;
    let mut e = lock(shared);
    let mut ts = TrackState::new(buf, None, false);
    ts.label = Some(format!("{label} (sampled {len:.0} s)"));
    e.tracks[idx(t)] = Some(ts);
    e.bpm_user_set[idx(t)] = false;
    e.candidates.clear();
    e.plan = None;
    e.bridge = None;
    adopt_analysis(&mut e, t, a);
    if e.track(TrackId::A).is_some() && e.track(TrackId::B).is_some() {
        e.recompose().map_err(s)?;
    }
    Ok(track_info(&e, t))
}

/// Ask the Rhythmic Bridge Link device on Live track `track_index` to record
/// `seconds` of it, for `track` ("a"). The device writes the file itself:
/// the audio comes straight from the Live track, no audio input involved.
pub fn record(shared: &Shared, req: &Value) -> Res {
    let t = crate::commands::track(req)?;
    let index = int(req, "track_index")? as i32;
    let seconds = req.get("seconds").and_then(Value::as_f64).unwrap_or(16.0);
    if !(4.0..=120.0).contains(&seconds) {
        return Err("\"seconds\" must be 4..120".into());
    }
    let label = req.get("label").and_then(Value::as_str).unwrap_or("Live track").to_string();
    let dir = std::env::temp_dir().join("rhythmic_bridge");
    std::fs::create_dir_all(&dir).map_err(s)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let path = dir.join(format!("live_track_{index}_{stamp}.aif"));
    let mut e = lock(shared);
    let link = e.live.as_ref().ok_or("the Live link is not running")?;
    if !link.state().has_device_on(index) {
        return Err(format!("no Rhythmic Bridge Link device on Live track {}", index + 1));
    }
    link.record(index, seconds, &path.display().to_string()).map_err(s)?;
    e.live_record = Some((t, label));
    Ok(status(&e))
}

/// Stop the recording early (the device then reports it done).
pub fn record_stop(shared: &Shared) -> Res {
    with_link(shared, |l| l.record_stop())
}

/// Drop the recording (stopping it if it is running) and its file.
pub fn record_cancel(shared: &Shared) -> Res {
    let mut e = lock(shared);
    if let Some(l) = e.live.as_ref() {
        let _ = l.record_stop();
        if let Some(r) = l.state().recording {
            let _ = std::fs::remove_file(&r.path);
        }
        l.clear_recording();
    }
    e.live_record = None;
    Ok(status(&e))
}

/// Read the finished recording (once the device reports it done) as the
/// track, delete the temporary file, analyse and recompose.
pub fn record_finish(shared: &Shared, jobs: &Arc<Jobs>) -> Res {
    let mut e = lock(shared);
    let link = e.live.as_ref().ok_or("the Live link is not running")?;
    let r = link.state().recording.ok_or("nothing is being recorded")?;
    if r.state != "done" {
        return Err(format!("the recording is {}", r.state));
    }
    link.clear_recording();
    let (t, label) = e.live_record.take().unwrap_or((TrackId::A, "Live track".into()));
    drop(e);
    let shared = Arc::clone(shared);
    let id = jobs.spawn(move |p| {
        let path = std::path::PathBuf::from(&r.path);
        let buf = rb_audio::load_audio(&path).map_err(|x| format!("cannot read the recording {}: {x}", path.display()));
        // The recording is the app's own temporary copy: remove it either way.
        let _ = std::fs::remove_file(&path);
        let buf = buf?;
        if buf.duration_seconds() < 1.0 {
            return Err("the recording is empty: is the track playing, and is the device after any instruments?".into());
        }
        adopt_sample(&shared, t, buf, &label, &|x| p.set(x))
    });
    Ok(json!({"job": id}))
}

/// Write the Max for Live device and its script (default: the User Library).
pub fn install_device(req: &Value) -> Res {
    let dir = match req.get("dir").and_then(Value::as_str) {
        Some(d) => std::path::PathBuf::from(d),
        None => rb_live::device::default_install_dir().ok_or("no home folder")?,
    };
    let files = rb_live::device::install(&dir).map_err(|x| format!("cannot write to {}: {x}", dir.display()))?;
    Ok(json!({"dir": dir.display().to_string(), "files": files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>()}))
}
