//! The link to Ableton Live: a UDP socket on localhost that receives the
//! Rhythmic Bridge Link device's reports and sends it commands.
//!
//! From the device (to [`LISTEN_PORT`]), each with one JSON string argument:
//!
//! | Address | JSON |
//! |---|---|
//! | `/rb/hello` | `{"device": "1", "live_version": "12.1.5"}` |
//! | `/rb/song` | `{"tempo", "playing", "beat", "num", "den"}` |
//! | `/rb/tracks` | `{"count": n}`: tracks at index ≥ n are gone |
//! | `/rb/track` | `{"index", "name", "color", "clips": [{"slot", "name", "file", "audio", "warp", "length"}]}` |
//! | `/rb/play` | `[{"i", "p", "f", "m", "pos"}]`: per track the playing and fired slot, output meter, playing clip position (beats) |
//! | `/rb/here` | `{"id", "track", "name", "recording"}`: every instance, every 2 s (track −1 = Master) |
//! | `/rb/recording` | `{"seq", "track", "path", "seconds"}`: recording has started |
//! | `/rb/recorded` | `{"seq", "track", "path"}`: the file is closed and can be read |
//!
//! To the device (to [`SEND_PORT`]), each starting with a command id `seq`
//! (several instances may pass the same packet on; the id lets them act once):
//! `/rb/fire seq track slot`, `/rb/stop seq track`, `/rb/rescan seq`,
//! `/rb/record seq track seconds path`, `/rb/record_stop seq`.

use crate::osc::{self, Arg, Message};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Port the app listens on for the device.
pub const LISTEN_PORT: u16 = 9017;
/// Port the device listens on for commands.
pub const SEND_PORT: u16 = 9018;
/// No message for this long means the device has gone.
pub const TIMEOUT: Duration = Duration::from_secs(3);

/// One clip in a session-view slot.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveClip {
    pub slot: i32,
    pub name: String,
    /// The audio file behind an audio clip.
    pub file_path: Option<String>,
    pub is_audio: bool,
    /// Live time-stretches a warped clip to the set's tempo.
    pub warping: bool,
    pub length_beats: f64,
}

/// One track of the Live set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveTrack {
    pub index: i32,
    pub name: String,
    /// 0xRRGGBB.
    pub color: u32,
    pub clips: Vec<LiveClip>,
    /// Slot playing now, −1 for none.
    pub playing_slot: i32,
    /// Slot launched and waiting for its quantisation, −1 for none.
    pub fired_slot: i32,
    /// Output meter, 0..1.
    pub meter: f64,
    /// Position of the playing clip in beats.
    pub playing_position: f64,
}

impl LiveTrack {
    /// The clip playing now.
    pub fn playing_clip(&self) -> Option<&LiveClip> {
        (self.playing_slot >= 0).then(|| self.clips.iter().find(|c| c.slot == self.playing_slot)).flatten()
    }
}

/// The song's transport.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveSong {
    pub tempo: f64,
    pub playing: bool,
    /// Song position in beats.
    pub beat: f64,
    pub signature_numerator: u32,
    pub signature_denominator: u32,
}

/// A Rhythmic Bridge Link device in the set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveDevice {
    pub id: String,
    /// Index of the track it is on; −1 = Master, other negatives = elsewhere.
    pub track: i32,
    pub name: String,
    pub seconds_since: f64,
}

/// A recording of one track, made by the device on it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveRecording {
    pub seq: i32,
    pub track: i32,
    pub seconds: f64,
    /// The file the device writes (an AIFF in the app's temporary folder).
    pub path: String,
    /// "requested", "recording", "done", or "unanswered" (no device on that
    /// track answered within [`TIMEOUT`]).
    pub state: String,
    /// Seconds since recording started (0 before).
    pub elapsed: f64,
}

/// Everything known about the Live set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveState {
    /// A device message arrived within [`TIMEOUT`].
    pub connected: bool,
    pub seconds_since_message: Option<f64>,
    pub live_version: String,
    pub device_version: String,
    pub song: LiveSong,
    pub tracks: Vec<LiveTrack>,
    pub messages: u64,
    /// The last message that could not be read.
    pub last_problem: Option<String>,
    /// Devices heard from within [`TIMEOUT`].
    pub devices: Vec<LiveDevice>,
    /// The latest recording asked for.
    pub recording: Option<LiveRecording>,
}

impl LiveState {
    /// A device sits on `track`, so it can be recorded directly.
    pub fn has_device_on(&self, track: i32) -> bool {
        self.devices.iter().any(|d| d.track == track)
    }
}

struct Inner {
    state: LiveState,
    last: Option<Instant>,
    devices: Vec<(LiveDevice, Instant)>,
    requested: Option<Instant>,
    started: Option<Instant>,
}

impl Inner {
    /// Messages that need the clock; the rest go to [`apply`].
    fn take(&mut self, m: &Message) -> Result<(), String> {
        let json = || -> Result<Value, String> {
            let t = m.args.first().and_then(Arg::as_str).ok_or("expected one JSON string argument")?;
            serde_json::from_str(t).map_err(|e| e.to_string())
        };
        match m.address.as_str() {
            "/rb/here" => {
                let v = json()?;
                let d = LiveDevice { id: text(&v, "id"), track: i(&v, "track", -2) as i32, name: text(&v, "name"), seconds_since: 0.0 };
                self.devices.retain(|(x, _)| x.id != d.id);
                self.devices.push((d, Instant::now()));
                self.devices.retain(|(_, t)| t.elapsed() < TIMEOUT * 4);
            }
            "/rb/recording" | "/rb/recorded" => {
                let v = json()?;
                let seq = i(&v, "seq", 0) as i32;
                if let Some(r) = self.state.recording.as_mut().filter(|r| r.seq == seq) {
                    if m.address == "/rb/recording" {
                        r.state = "recording".into();
                        self.started = Some(Instant::now());
                    } else {
                        r.state = "done".into();
                    }
                }
            }
            _ => return apply(&mut self.state, m),
        }
        Ok(())
    }
}

/// A running link. Dropping it stops the listener.
pub struct LiveLink {
    inner: Arc<Mutex<Inner>>,
    socket: UdpSocket,
    device: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    listen_port: u16,
    seq: AtomicI32,
}

impl std::fmt::Debug for LiveLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveLink").field("listen_port", &self.listen_port).field("device", &self.device).finish()
    }
}

impl LiveLink {
    /// Listen on `127.0.0.1:listen_port`; commands go to `127.0.0.1:send_port`.
    /// Only the local machine is involved: nothing is sent over a network.
    pub fn start(listen_port: u16, send_port: u16) -> io::Result<LiveLink> {
        let socket = UdpSocket::bind(("127.0.0.1", listen_port))?;
        let listen_port = socket.local_addr()?.port();
        socket.set_read_timeout(Some(Duration::from_millis(200)))?;
        let rx = socket.try_clone()?;
        let inner = Arc::new(Mutex::new(Inner { state: LiveState::default(), last: None, devices: Vec::new(), requested: None, started: None }));
        let stop = Arc::new(AtomicBool::new(false));
        let (inner2, stop2) = (Arc::clone(&inner), Arc::clone(&stop));
        let thread = std::thread::Builder::new().name("rb-live-link".into()).spawn(move || {
            let mut buf = vec![0u8; 65_536];
            while !stop2.load(Ordering::Acquire) {
                match rx.recv_from(&mut buf) {
                    Ok((n, from)) if from.ip().is_loopback() => {
                        let msgs = osc::decode(&buf[..n]);
                        let mut g = inner2.lock().unwrap_or_else(|p| p.into_inner());
                        for m in &msgs {
                            g.state.messages += 1;
                            if let Err(e) = g.take(m) {
                                g.state.last_problem = Some(format!("{}: {e}", m.address));
                            }
                        }
                        if !msgs.is_empty() {
                            g.last = Some(Instant::now());
                        }
                    }
                    Ok(_) => {}
                    Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        })?;
        // Command ids start from the clock so a restarted app never repeats
        // ids the device has just seen.
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| (d.as_millis() % 1_000_000_000) as i32).unwrap_or(1);
        Ok(LiveLink {
            inner,
            socket,
            device: SocketAddr::from(([127, 0, 0, 1], send_port)),
            stop,
            thread: Some(thread),
            listen_port,
            seq: AtomicI32::new(seed.max(1)),
        })
    }

    pub fn listen_port(&self) -> u16 {
        self.listen_port
    }

    pub fn send_port(&self) -> u16 {
        self.device.port()
    }

    /// The current state, with `connected` worked out from the last message.
    pub fn state(&self) -> LiveState {
        let g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let mut s = g.state.clone();
        let age = g.last.map(|t| t.elapsed());
        s.seconds_since_message = age.map(|a| a.as_secs_f64());
        s.connected = age.is_some_and(|a| a < TIMEOUT);
        s.devices = g
            .devices
            .iter()
            .filter(|(_, t)| t.elapsed() < TIMEOUT)
            .map(|(d, t)| LiveDevice { seconds_since: t.elapsed().as_secs_f64(), ..d.clone() })
            .collect();
        s.devices.sort_by_key(|d| d.track);
        if let Some(r) = s.recording.as_mut() {
            r.elapsed = match (r.state.as_str(), g.started) {
                ("recording" | "done", Some(t)) => t.elapsed().as_secs_f64(),
                _ => 0.0,
            };
            if r.state == "requested" && g.requested.is_some_and(|t| t.elapsed() > TIMEOUT) {
                r.state = "unanswered".into();
            }
        }
        s
    }

    /// Send a command with a fresh id; returns the id.
    fn send(&self, address: &str, args: Vec<Arg>) -> io::Result<i32> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let mut all = vec![Arg::Int(seq)];
        all.extend(args);
        self.socket.send_to(&osc::encode(&Message { address: address.into(), args: all }), self.device)?;
        Ok(seq)
    }

    /// Launch the clip in `slot` of `track` (Live applies its launch quantisation).
    pub fn fire(&self, track: i32, slot: i32) -> io::Result<()> {
        self.send("/rb/fire", vec![Arg::Int(track), Arg::Int(slot)]).map(|_| ())
    }

    /// Stop the clips of `track`.
    pub fn stop_track(&self, track: i32) -> io::Result<()> {
        self.send("/rb/stop", vec![Arg::Int(track)]).map(|_| ())
    }

    /// Ask the device to report the set's tracks and clips again now.
    pub fn rescan(&self) -> io::Result<()> {
        self.send("/rb/rescan", vec![]).map(|_| ())
    }

    /// Ask the device on `track` to record `seconds` of it into `path`
    /// (replacing any recording in progress). Returns the command id.
    pub fn record(&self, track: i32, seconds: f64, path: &str) -> io::Result<i32> {
        let mut g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let seq = self.send("/rb/record", vec![Arg::Int(track), Arg::Float(seconds as f32), Arg::Str(path.into())])?;
        g.state.recording = Some(LiveRecording { seq, track, seconds, path: path.into(), state: "requested".into(), elapsed: 0.0 });
        g.requested = Some(Instant::now());
        g.started = None;
        Ok(seq)
    }

    /// Stop the recording now; the device then reports it done as usual.
    pub fn record_stop(&self) -> io::Result<()> {
        let seq = self.inner.lock().unwrap_or_else(|p| p.into_inner()).state.recording.as_ref().map(|r| r.seq);
        match seq {
            Some(s) => self.send("/rb/record_stop", vec![Arg::Int(s)]).map(|_| ()),
            None => Ok(()),
        }
    }

    /// Forget the recording (after its file has been read, or to cancel it).
    pub fn clear_recording(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        g.state.recording = None;
        g.requested = None;
        g.started = None;
    }
}

impl Drop for LiveLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn f(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn i(v: &Value, k: &str, default: i64) -> i64 {
    v.get(k).and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f.round() as i64))).unwrap_or(default)
}

fn text(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn flag(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(x) => x.as_f64().is_some_and(|n| n != 0.0),
        None => false,
    }
}

/// Apply one device message to `s`.
pub fn apply(s: &mut LiveState, m: &Message) -> Result<(), String> {
    let json = || -> Result<Value, String> {
        let t = m.args.first().and_then(Arg::as_str).ok_or("expected one JSON string argument")?;
        serde_json::from_str(t).map_err(|e| e.to_string())
    };
    match m.address.as_str() {
        "/rb/hello" => {
            let v = json()?;
            s.live_version = text(&v, "live_version");
            s.device_version = text(&v, "device");
        }
        "/rb/song" => {
            let v = json()?;
            s.song = LiveSong {
                tempo: f(&v, "tempo"),
                playing: flag(&v, "playing"),
                beat: f(&v, "beat"),
                signature_numerator: i(&v, "num", 4).clamp(1, 64) as u32,
                signature_denominator: i(&v, "den", 4).clamp(1, 64) as u32,
            };
        }
        "/rb/tracks" => {
            let n = i(&json()?, "count", 0).clamp(0, 4096) as usize;
            s.tracks.retain(|t| (t.index as usize) < n);
        }
        "/rb/track" => {
            let v = json()?;
            let index = i(&v, "index", -1);
            if !(0..4096).contains(&index) {
                return Err(format!("bad track index {index}"));
            }
            let clips = v
                .get("clips")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .map(|c| LiveClip {
                            slot: i(c, "slot", -1) as i32,
                            name: text(c, "name"),
                            file_path: Some(text(c, "file")).filter(|p| !p.is_empty()),
                            is_audio: flag(c, "audio"),
                            warping: flag(c, "warp"),
                            length_beats: f(c, "length"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let t = LiveTrack { index: index as i32, name: text(&v, "name"), color: i(&v, "color", 0).clamp(0, 0xFF_FFFF) as u32, clips, playing_slot: -1, fired_slot: -1, ..LiveTrack::default() };
            match s.tracks.iter_mut().find(|x| x.index == t.index) {
                Some(old) => {
                    old.name = t.name;
                    old.color = t.color;
                    old.clips = t.clips;
                }
                None => {
                    s.tracks.push(t);
                    s.tracks.sort_by_key(|x| x.index);
                }
            }
        }
        "/rb/play" => {
            let v = json()?;
            for p in v.as_array().ok_or("expected a list")? {
                let index = i(p, "i", -1) as i32;
                if let Some(t) = s.tracks.iter_mut().find(|x| x.index == index) {
                    t.playing_slot = i(p, "p", -1) as i32;
                    t.fired_slot = i(p, "f", -1) as i32;
                    t.meter = f(p, "m").clamp(0.0, 1.0);
                    t.playing_position = f(p, "pos");
                }
            }
        }
        other => return Err(format!("unknown address {other}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(address: &str, json: &str) -> Message {
        Message { address: address.into(), args: vec![Arg::Str(json.into())] }
    }

    #[test]
    fn device_reports_build_the_set() {
        let mut s = LiveState::default();
        apply(&mut s, &msg("/rb/song", r#"{"tempo":124.5,"playing":1,"beat":32.25,"num":4,"den":4}"#)).unwrap();
        apply(&mut s, &msg("/rb/track", r#"{"index":1,"name":"Two","color":255,"clips":[{"slot":0,"name":"B","file":"/x/b.wav","audio":1,"warp":0,"length":64}]}"#)).unwrap();
        apply(&mut s, &msg("/rb/track", r#"{"index":0,"name":"One","color":0,"clips":[]}"#)).unwrap();
        apply(&mut s, &msg("/rb/play", r#"[{"i":1,"p":0,"f":-1,"m":0.5,"pos":3.5}]"#)).unwrap();
        assert_eq!(s.song.tempo, 124.5);
        assert!(s.song.playing);
        assert_eq!(s.tracks.iter().map(|t| t.index).collect::<Vec<_>>(), vec![0, 1]);
        let two = &s.tracks[1];
        assert_eq!(two.playing_clip().and_then(|c| c.file_path.as_deref()), Some("/x/b.wav"));
        assert_eq!(two.meter, 0.5);
        apply(&mut s, &msg("/rb/tracks", r#"{"count":1}"#)).unwrap();
        assert_eq!(s.tracks.len(), 1);
    }

    #[test]
    fn bad_messages_are_reported_not_applied() {
        let mut s = LiveState::default();
        assert!(apply(&mut s, &msg("/rb/song", "not json")).is_err());
        assert!(apply(&mut s, &Message { address: "/rb/song".into(), args: vec![] }).is_err());
        assert!(apply(&mut s, &msg("/rb/track", r#"{"index":-1}"#)).is_err());
        assert_eq!(s, LiveState::default());
    }

    #[test]
    fn devices_and_recordings_are_tracked() {
        let mut g = Inner { state: LiveState::default(), last: None, devices: Vec::new(), requested: None, started: None };
        g.take(&msg("/rb/here", r#"{"id":"rb1","track":2,"name":"Song","recording":0}"#)).unwrap();
        g.take(&msg("/rb/here", r#"{"id":"rb1","track":3,"name":"Moved","recording":0}"#)).unwrap();
        assert_eq!(g.devices.len(), 1);
        assert_eq!(g.devices[0].0.track, 3);
        g.state.recording = Some(LiveRecording { seq: 7, track: 3, seconds: 16.0, path: "/tmp/x.aif".into(), state: "requested".into(), elapsed: 0.0 });
        // Another recording's reports are ignored.
        g.take(&msg("/rb/recording", r#"{"seq":6,"track":3}"#)).unwrap();
        assert_eq!(g.state.recording.as_ref().unwrap().state, "requested");
        g.take(&msg("/rb/recording", r#"{"seq":7,"track":3}"#)).unwrap();
        assert_eq!(g.state.recording.as_ref().unwrap().state, "recording");
        assert!(g.started.is_some());
        g.take(&msg("/rb/recorded", r#"{"seq":7,"track":3,"path":"/tmp/x.aif"}"#)).unwrap();
        assert_eq!(g.state.recording.as_ref().unwrap().state, "done");
    }

    #[test]
    fn link_receives_on_localhost() {
        // Port 0: the OS picks a free port, so the test never clashes with a running app.
        let link = LiveLink::start(0, SEND_PORT).expect("bind");
        let port = link.socket.local_addr().unwrap().port();
        let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
        tx.send_to(&osc::encode(&msg("/rb/song", r#"{"tempo":99}"#)), ("127.0.0.1", port)).unwrap();
        let t0 = Instant::now();
        while link.state().song.tempo != 99.0 && t0.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let st = link.state();
        assert_eq!(st.song.tempo, 99.0);
        assert!(st.connected);
    }
}
