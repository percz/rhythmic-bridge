//! Live MIDI output of the bridge rhythms, locked to the audition transport.
//!
//! A background thread polls the player's [`TransportClock`] (the sample
//! position is the authoritative clock) about once a millisecond and sends
//! note-on / note-off messages for the scheduled events whose time has been
//! reached. Seeking, looping or stopping silences every sounding note and
//! resumes from the new position; nothing is sent while the transport is
//! stopped. Events are on the audition timeline (seconds), the same times the
//! player plays, so MIDI and audio stay together (to within ~1 ms plus the
//! audio device's output latency).
//!
//! Ports: any CoreMIDI destination, or a virtual source named
//! [`VIRTUAL_PORT`] that other apps (a DAW) can listen to.

use rb_audio::TransportClock;
use rb_core::{RbError, RbResult};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Name of the virtual MIDI source this app can publish.
pub const VIRTUAL_PORT: &str = "Rhythmic Bridge";
/// Client name shown to CoreMIDI.
const CLIENT: &str = "Rhythmic Bridge";
/// Polling interval of the scheduler thread.
const TICK: Duration = Duration::from_millis(1);
/// A jump larger than this (or any jump backwards) counts as a seek.
const MAX_STEP_SECONDS: f64 = 0.25;
/// Shortest note length sent, so a note-on is never followed at once by its off.
const MIN_NOTE_SECONDS: f64 = 0.01;

/// One note to send.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MidiEvent {
    /// Audition timeline seconds.
    pub time: f64,
    pub duration: f64,
    pub note: u8,
    pub velocity: u8,
}

/// What the scheduler plays: a MIDI channel (1..=16) and time-sorted events.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    pub channel: u8,
    pub events: Vec<MidiEvent>,
}

/// Names of the MIDI destinations, in CoreMIDI order.
pub fn output_names() -> RbResult<Vec<String>> {
    let out = midir::MidiOutput::new(CLIENT).map_err(|e| RbError::Audio(format!("MIDI: {e}")))?;
    Ok(out.ports().iter().filter_map(|p| out.port_name(p).ok()).collect())
}

/// Whether this platform can publish a virtual MIDI source.
pub fn virtual_supported() -> bool {
    cfg!(unix)
}

/// Open a connection to `port` (a destination name, or [`VIRTUAL_PORT`] for
/// the virtual source).
fn connect(port: &str) -> RbResult<midir::MidiOutputConnection> {
    let out = midir::MidiOutput::new(CLIENT).map_err(|e| RbError::Audio(format!("MIDI: {e}")))?;
    if port == VIRTUAL_PORT {
        #[cfg(unix)]
        {
            use midir::os::unix::VirtualOutput;
            return out.create_virtual(VIRTUAL_PORT).map_err(|e| RbError::Audio(format!("MIDI virtual port: {e}")));
        }
        #[cfg(not(unix))]
        return Err(RbError::Audio("virtual MIDI ports are not supported on this platform".into()));
    }
    let found = out.ports().into_iter().find(|p| out.port_name(p).ok().as_deref() == Some(port));
    let Some(p) = found else {
        return Err(RbError::NotFound(format!("MIDI output \"{port}\" not found")));
    };
    out.connect(&p, "bridge out").map_err(|e| RbError::Audio(format!("MIDI connect to \"{port}\": {e}")))
}

/// Live MIDI output; stops (and silences every note) when dropped.
pub struct MidiOut {
    port: String,
    schedule: Arc<Mutex<(u64, Schedule)>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for MidiOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MidiOut").field("port", &self.port).finish()
    }
}

impl MidiOut {
    /// Connect to `port` and follow `clock`. The connection is made on the
    /// scheduler thread; a failure is returned here.
    pub fn start(port: &str, clock: TransportClock, schedule: Schedule) -> RbResult<MidiOut> {
        let shared = Arc::new(Mutex::new((1u64, sanitize(schedule))));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<RbResult<()>>();
        let (s, st, name) = (Arc::clone(&shared), Arc::clone(&stop), port.to_string());
        let thread = std::thread::Builder::new()
            .name("rb-midi-out".into())
            .spawn(move || match connect(&name) {
                Ok(conn) => {
                    let _ = tx.send(Ok(()));
                    run(conn, clock, s, st);
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| RbError::Audio(format!("MIDI thread: {e}")))?;
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(MidiOut { port: port.to_string(), schedule: shared, stop, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Release);
                Err(RbError::Audio(format!("MIDI output \"{port}\" did not open")))
            }
        }
    }

    pub fn port(&self) -> &str {
        &self.port
    }

    /// Replace what is played; sounding notes are released first.
    pub fn set_schedule(&self, schedule: Schedule) {
        let mut g = self.schedule.lock().unwrap_or_else(|p| p.into_inner());
        g.0 = g.0.wrapping_add(1);
        g.1 = sanitize(schedule);
    }
}

impl Drop for MidiOut {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Clamp the channel and drop non-finite events; sort by time.
fn sanitize(mut s: Schedule) -> Schedule {
    s.channel = s.channel.clamp(1, 16);
    s.events.retain(|e| e.time.is_finite() && e.duration.is_finite() && e.velocity > 0);
    for e in &mut s.events {
        e.note = e.note.min(127);
        e.velocity = e.velocity.min(127);
        e.duration = e.duration.max(MIN_NOTE_SECONDS);
    }
    s.events.sort_by(|a, b| a.time.total_cmp(&b.time));
    s
}

/// A note that is sounding: its note number and when it is released.
struct Active {
    note: u8,
    off: f64,
}

/// The scheduler loop (runs until `stop`).
fn run(mut conn: midir::MidiOutputConnection, clock: TransportClock, shared: Arc<Mutex<(u64, Schedule)>>, stop: Arc<AtomicBool>) {
    let mut version = 0u64;
    let mut schedule = Schedule::default();
    let mut active: Vec<Active> = Vec::new();
    let mut cursor = 0usize;
    let mut last: Option<f64> = None;
    let send = |conn: &mut midir::MidiOutputConnection, msg: [u8; 3]| {
        let _ = conn.send(&msg);
    };
    let release_all = |conn: &mut midir::MidiOutputConnection, active: &mut Vec<Active>, ch: u8| {
        let status = 0x80 | (ch.clamp(1, 16) - 1);
        for a in active.drain(..) {
            send(conn, [status, a.note, 0]);
        }
    };
    while !stop.load(Ordering::Acquire) {
        // Pick up a new schedule.
        {
            let g = shared.lock().unwrap_or_else(|p| p.into_inner());
            if g.0 != version {
                release_all(&mut conn, &mut active, schedule.channel.max(1));
                version = g.0;
                schedule = g.1.clone();
                last = None;
            }
        }
        let ch = schedule.channel.clamp(1, 16) - 1;
        if !clock.is_playing() {
            if last.is_some() {
                release_all(&mut conn, &mut active, ch + 1);
                last = None;
            }
            std::thread::sleep(TICK);
            continue;
        }
        let pos = clock.position_seconds();
        // Start, seek or loop: release everything and continue from here.
        let continuous = last.is_some_and(|l| pos >= l && pos - l <= MAX_STEP_SECONDS);
        if !continuous {
            release_all(&mut conn, &mut active, ch + 1);
            cursor = schedule.events.partition_point(|e| e.time < pos);
        }
        // Releases due by now.
        let mut i = 0;
        while i < active.len() {
            if active[i].off <= pos {
                let a = active.swap_remove(i);
                send(&mut conn, [0x80 | ch, a.note, 0]);
            } else {
                i += 1;
            }
        }
        // Notes that have started by now.
        while let Some(e) = schedule.events.get(cursor) {
            if e.time > pos {
                break;
            }
            cursor += 1;
            // Retrigger: release a sounding copy of the same note first.
            if let Some(k) = active.iter().position(|a| a.note == e.note) {
                active.swap_remove(k);
                send(&mut conn, [0x80 | ch, e.note, 0]);
            }
            send(&mut conn, [0x90 | ch, e.note, e.velocity]);
            active.push(Active { note: e.note, off: e.time + e.duration });
        }
        last = Some(pos);
        std::thread::sleep(TICK);
    }
    let ch = schedule.channel.clamp(1, 16);
    release_all(&mut conn, &mut active, ch);
    // All notes off on the channel, for anything a receiver still holds.
    send(&mut conn, [0xB0 | (ch - 1), 123, 0]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_sorts_clamps_and_drops() {
        let s = sanitize(Schedule {
            channel: 0,
            events: vec![
                MidiEvent { time: 2.0, duration: 0.0, note: 200, velocity: 200 },
                MidiEvent { time: f64::NAN, duration: 0.1, note: 60, velocity: 100 },
                MidiEvent { time: 1.0, duration: 0.1, note: 60, velocity: 0 },
                MidiEvent { time: 0.5, duration: 0.1, note: 36, velocity: 90 },
            ],
        });
        assert_eq!(s.channel, 1);
        assert_eq!(s.events.len(), 2);
        assert_eq!(s.events[0].note, 36);
        assert_eq!((s.events[1].note, s.events[1].velocity), (127, 127));
        assert!(s.events[1].duration >= MIN_NOTE_SECONDS);
    }
}
