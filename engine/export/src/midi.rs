//! Standard MIDI File export of bridge voices and a reader for verification.
//!
//! The bridge is scheduled in absolute seconds while MIDI stores beats, so a
//! [`TimeMap`] converts timeline seconds to beats under one of the
//! [`MidiTimingMode`]s:
//!
//! * `FixedHostTempo { bpm }` — `beats = (t − origin) · bpm / 60` against one
//!   host tempo (Track A's BPM when `None`); the file carries a single tempo
//!   event at tick 0.
//! * `TempoMap { points }` — the host tempo is piecewise linear over time
//!   (`None` = a linear ramp from BPM A to BPM B across the morph window,
//!   constant outside it); beats are the exact integral of that tempo and the
//!   file carries tempo events at every point and every
//!   [`RAMP_TEMPO_STEP_SECONDS`] along a ramp (more often on very steep
//!   ramps). Each tempo event carries the
//!   mean tempo up to the next event, so a host that holds the tempo constant
//!   between events (which is what a MIDI tempo map means) lands on the
//!   intended second at every event and within a quarter of a millisecond in between.
//! * `AbsoluteAudio` — no MIDI: [`midi_bytes`] returns an explanatory
//!   [`RbError::Export`]; the rendered stems carry the timing.
//!
//! Events before the origin are dropped (an event within a microsecond of it
//! is written at tick 0). Nothing is quantised: every event goes to the tick
//! nearest its own time. Note-offs are placed at least one tick after their
//! note-on; a MIDI key cannot sound twice on one channel, so two notes on one
//! key at the same tick are merged (louder velocity, later off) and a note
//! that is still held when the same key starts again ends at that next
//! note-on; when offs and ons coincide the offs are written first so repeated
//! notes retrigger cleanly.

use midly::num::{u15, u24, u28, u4, u7};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, Track, TrackEvent, TrackEventKind};
use rb_core::{
    ExportConfig, ExportOrigin, MidiTimingMode, RbError, RbResult, TempoPoint, TimelineConfig, TransitionPlan,
    VoiceConfig, VoiceEvents,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Default pulses per quarter note.
pub const DEFAULT_PPQN: u16 = 960;

/// Seconds between tempo meta events along a linear tempo ramp (halved,
/// repeatedly, on ramps steep enough to drift more than a quarter of a millisecond
/// between events).
pub const RAMP_TEMPO_STEP_SECONDS: f64 = 0.25;

/// The error text returned when MIDI is requested in `AbsoluteAudio` mode.
pub const ABSOLUTE_AUDIO_MESSAGE: &str = "MIDI timing mode is absolute_audio: no MIDI file is written because no \
    beat grid applies to the bridge; the rendered stems carry the timing, so place them at the position given in \
    bridge_manifest.json with warping and stretching off. Choose fixed_host_tempo or tempo_map to get MIDI files.";

/// Largest timing error (seconds) tolerated between two tempo events of a ramp
/// before the step is halved.
const RAMP_MAX_ERROR_SECONDS: f64 = 0.000_25;
/// Smallest step between tempo events along a steep ramp.
const MIN_RAMP_STEP_SECONDS: f64 = 1.0 / 128.0;
/// Most tempo events written along one ramp segment (the step grows for very long ramps).
const MAX_RAMP_EVENTS: f64 = 4000.0;
/// Tempo assumed before the first tempo event when reading (MIDI default: 120 BPM).
const DEFAULT_US_PER_QUARTER: f64 = 500_000.0;
/// Largest value a MIDI tempo meta event can hold (microseconds per quarter).
const MAX_US_PER_QUARTER: f64 = 16_777_215.0;
/// Slowest tempo a MIDI tempo meta event can hold (24-bit microseconds per
/// quarter note stop just below 3.58 BPM).
pub const MIN_BPM: f64 = 4.0;
/// Fastest tempo accepted: beyond this the whole-microsecond rounding of a
/// tempo event drifts by more than a quarter of a millisecond per 30 s.
pub const MAX_BPM: f64 = 1000.0;
/// Events this close before the origin (float noise from the scheduler) are
/// written at tick 0 instead of being dropped.
const ORIGIN_TOLERANCE_SECONDS: f64 = 1e-6;
/// Largest delta time a track event can carry.
const MAX_DELTA: u64 = 0x0FFF_FFFF;
/// Farthest a tempo point may lie from the origin (seconds): beyond this the
/// beat integral loses precision and the ticks overflow the delta-time range
/// anyway.
const MAX_TEMPO_POINT_SECONDS: f64 = 1e7;

const ORDER_META: u8 = 0;
const ORDER_TEMPO: u8 = 1;
const ORDER_NOTE_OFF: u8 = 2;
const ORDER_NOTE_ON: u8 = 3;

/// How a voice is written to MIDI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiExportOptions {
    /// Seconds → beats conversion (see the module docs).
    pub mode: MidiTimingMode,
    /// Pulses per quarter note (1..=32767; default 960).
    pub ppqn: u16,
    /// Audition-timeline second that becomes MIDI time 0.
    pub origin_seconds: f64,
    /// Outgoing tempo: the fixed host tempo when `mode` carries none, and the
    /// start of the default tempo ramp.
    pub bpm_a: f64,
    /// Incoming tempo: the end of the default tempo ramp.
    pub bpm_b: f64,
    /// Morph window in absolute timeline seconds; the default tempo map ramps
    /// linearly from `bpm_a` to `bpm_b` across it.
    pub morph_window: (f64, f64),
    /// MIDI channel 0..=15 for [`midi_bytes`] (a combined file uses each
    /// voice's own `midi_channel`).
    pub channel: u8,
    /// Track name meta event; empty = the voice's label.
    pub track_name: String,
}

impl Default for MidiExportOptions {
    fn default() -> Self {
        MidiExportOptions {
            mode: MidiTimingMode::default(),
            ppqn: DEFAULT_PPQN,
            origin_seconds: 0.0,
            bpm_a: 120.0,
            bpm_b: 170.0,
            morph_window: TimelineConfig::default().morph_window_abs(),
            channel: 0,
            track_name: String::new(),
        }
    }
}

impl MidiExportOptions {
    /// Options for one voice of a plan: tempos and morph window from the
    /// plan's config, mode and PPQN from the export config, the voice's own
    /// channel and label.
    pub fn for_voice(plan: &TransitionPlan, export: &ExportConfig, voice: &VoiceConfig, origin_seconds: f64) -> Self {
        MidiExportOptions {
            mode: export.midi_mode.clone(),
            ppqn: export.ppqn,
            origin_seconds,
            bpm_a: plan.config.bpm_a,
            bpm_b: plan.config.bpm_b,
            morph_window: plan.config.timeline.morph_window_abs(),
            channel: voice.midi_channel,
            track_name: voice.label.clone(),
        }
    }

    /// Options for the combined (format 1) file of a plan: as
    /// [`MidiExportOptions::for_voice`] but named after the configuration.
    pub fn for_plan(plan: &TransitionPlan, export: &ExportConfig, origin_seconds: f64) -> Self {
        MidiExportOptions {
            channel: 0,
            track_name: plan.config.name.clone(),
            ..MidiExportOptions::for_voice(plan, export, &plan.config.primary, origin_seconds)
        }
    }

    /// The timeline second that an export config makes MIDI/stem time 0.
    pub fn origin_for(plan: &TransitionPlan, export: &ExportConfig) -> f64 {
        match export.origin {
            ExportOrigin::TransitionStart => plan.transition_start,
            ExportOrigin::AuditionStart => 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum TimeMapKind {
    Fixed {
        bpm: f64,
    },
    Piecewise {
        /// Sorted by time (seconds from the origin).
        points: Vec<TempoPoint>,
        /// Beats from `points[0].time` to `points[i].time`.
        cumulative: Vec<f64>,
        /// Beats from `points[0].time` to the origin.
        beats_at_origin: f64,
    },
}

/// Timeline seconds → beats → ticks for one export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimeMap {
    origin: f64,
    ppqn: u16,
    kind: TimeMapKind,
}

fn check_ppqn(ppqn: u16) -> RbResult<()> {
    if ppqn == 0 || ppqn > u15::max_value().as_int() {
        return Err(RbError::invalid(format!("ppqn must be 1..=32767, got {ppqn}")));
    }
    Ok(())
}

fn check_bpm(bpm: f64, what: &str) -> RbResult<()> {
    if !bpm.is_finite() || bpm <= 0.0 {
        return Err(RbError::invalid(format!("{what} must be a positive number, got {bpm}")));
    }
    if !(MIN_BPM..=MAX_BPM).contains(&bpm) {
        return Err(RbError::invalid(format!(
            "{what} must be between {MIN_BPM} and {MAX_BPM} BPM to be written as a MIDI tempo event, got {bpm}"
        )));
    }
    Ok(())
}

impl TimeMap {
    /// Build the map an options set describes. `AbsoluteAudio` is an
    /// [`RbError::Export`] explaining that no MIDI applies.
    pub fn new(opts: &MidiExportOptions) -> RbResult<TimeMap> {
        if !opts.origin_seconds.is_finite() {
            return Err(RbError::invalid("origin_seconds must be finite"));
        }
        match &opts.mode {
            MidiTimingMode::FixedHostTempo { bpm } => {
                TimeMap::fixed(bpm.unwrap_or(opts.bpm_a), opts.ppqn, opts.origin_seconds)
            }
            MidiTimingMode::TempoMap { points } => {
                let default_ramp;
                let points: &[TempoPoint] = match points {
                    Some(p) if !p.is_empty() => p,
                    _ => {
                        let (start, end) = opts.morph_window;
                        if !(start.is_finite() && end.is_finite()) {
                            return Err(RbError::invalid("morph_window must be finite"));
                        }
                        // An inverted window is a step at its start, never a B -> A ramp.
                        let end = end.max(start);
                        default_ramp = [
                            TempoPoint { time: start - opts.origin_seconds, bpm: opts.bpm_a },
                            TempoPoint { time: end - opts.origin_seconds, bpm: opts.bpm_b },
                        ];
                        &default_ramp
                    }
                };
                TimeMap::tempo_map(points, opts.ppqn, opts.origin_seconds)
            }
            MidiTimingMode::AbsoluteAudio => Err(RbError::Export(ABSOLUTE_AUDIO_MESSAGE.to_string())),
        }
    }

    /// A single host tempo.
    pub fn fixed(bpm: f64, ppqn: u16, origin_seconds: f64) -> RbResult<TimeMap> {
        check_ppqn(ppqn)?;
        check_bpm(bpm, "host bpm")?;
        if !origin_seconds.is_finite() {
            return Err(RbError::invalid("origin_seconds must be finite"));
        }
        Ok(TimeMap { origin: origin_seconds, ppqn, kind: TimeMapKind::Fixed { bpm } })
    }

    /// A piecewise-linear tempo over time. Point times are seconds from the
    /// origin; the tempo is constant before the first and after the last
    /// point and interpolated linearly in between (two points at the same
    /// time make a step).
    pub fn tempo_map(points: &[TempoPoint], ppqn: u16, origin_seconds: f64) -> RbResult<TimeMap> {
        check_ppqn(ppqn)?;
        if !origin_seconds.is_finite() {
            return Err(RbError::invalid("origin_seconds must be finite"));
        }
        if points.is_empty() {
            return Err(RbError::invalid("tempo map needs at least one point"));
        }
        let mut sorted: Vec<TempoPoint> = Vec::with_capacity(points.len());
        for p in points {
            if !p.time.is_finite() || p.time.abs() > MAX_TEMPO_POINT_SECONDS {
                return Err(RbError::invalid(format!(
                    "tempo point time must be finite and within ±{MAX_TEMPO_POINT_SECONDS:.0} s of the origin, got {}",
                    p.time
                )));
            }
            check_bpm(p.bpm, "tempo point bpm")?;
            sorted.push(*p);
        }
        sorted.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mut cumulative = vec![0.0];
        for w in sorted.windows(2) {
            let (p, q) = (w[0], w[1]);
            let last = cumulative.last().copied().unwrap_or(0.0);
            cumulative.push(last + (p.bpm + q.bpm) / 2.0 * (q.time - p.time) / 60.0);
        }
        let mut map = TimeMap {
            origin: origin_seconds,
            ppqn,
            kind: TimeMapKind::Piecewise { points: sorted, cumulative, beats_at_origin: 0.0 },
        };
        let at_origin = map.beats_from_first(0.0);
        if let TimeMapKind::Piecewise { beats_at_origin, .. } = &mut map.kind {
            *beats_at_origin = at_origin;
        }
        Ok(map)
    }

    /// The timeline second that is MIDI time 0.
    pub fn origin_seconds(&self) -> f64 {
        self.origin
    }

    /// Pulses per quarter note.
    pub fn ppqn(&self) -> u16 {
        self.ppqn
    }

    /// True for a single host tempo.
    pub fn is_fixed(&self) -> bool {
        matches!(self.kind, TimeMapKind::Fixed { .. })
    }

    /// The tempo points (seconds from the origin) this map follows; a fixed
    /// map reports one point at time 0.
    pub fn points(&self) -> Vec<TempoPoint> {
        match &self.kind {
            TimeMapKind::Fixed { bpm } => vec![TempoPoint { time: 0.0, bpm: *bpm }],
            TimeMapKind::Piecewise { points, .. } => points.clone(),
        }
    }

    /// Beats from the first tempo point to `rel` seconds after the origin
    /// (negative before the first point).
    fn beats_from_first(&self, rel: f64) -> f64 {
        match &self.kind {
            TimeMapKind::Fixed { bpm } => rel * bpm / 60.0,
            TimeMapKind::Piecewise { points, cumulative, .. } => {
                let first = points[0];
                if rel <= first.time {
                    return (rel - first.time) * first.bpm / 60.0;
                }
                let i = points.partition_point(|p| p.time <= rel).saturating_sub(1);
                let p = points[i];
                let base = cumulative.get(i).copied().unwrap_or(0.0);
                match points.get(i + 1) {
                    Some(q) if q.time > p.time => {
                        let u = (rel - p.time) / (q.time - p.time);
                        let bpm_here = p.bpm + (q.bpm - p.bpm) * u;
                        base + (p.bpm + bpm_here) / 2.0 * (rel - p.time) / 60.0
                    }
                    _ => base + p.bpm * (rel - p.time) / 60.0,
                }
            }
        }
    }

    fn beats_rel(&self, rel: f64) -> f64 {
        match &self.kind {
            TimeMapKind::Fixed { bpm } => rel * bpm / 60.0,
            TimeMapKind::Piecewise { beats_at_origin, .. } => self.beats_from_first(rel) - beats_at_origin,
        }
    }

    fn bpm_rel(&self, rel: f64) -> f64 {
        match &self.kind {
            TimeMapKind::Fixed { bpm } => *bpm,
            TimeMapKind::Piecewise { points, .. } => {
                let first = points[0];
                if rel < first.time {
                    return first.bpm;
                }
                let i = points.partition_point(|p| p.time <= rel).saturating_sub(1);
                let p = points[i];
                match points.get(i + 1) {
                    Some(q) if q.time > p.time => p.bpm + (q.bpm - p.bpm) * (rel - p.time) / (q.time - p.time),
                    _ => p.bpm,
                }
            }
        }
    }

    fn ticks_rel(&self, rel: f64) -> u64 {
        let ticks = self.beats_rel(rel) * f64::from(self.ppqn);
        if !ticks.is_finite() || ticks <= 0.0 {
            0
        } else {
            ticks.round() as u64
        }
    }

    /// Host tempo at a timeline second.
    pub fn bpm_at(&self, timeline_seconds: f64) -> f64 {
        self.bpm_rel(timeline_seconds - self.origin)
    }

    /// Beats since the origin at a timeline second (negative before it).
    pub fn beats_at(&self, timeline_seconds: f64) -> f64 {
        self.beats_rel(timeline_seconds - self.origin)
    }

    /// Ticks since the origin at a timeline second (rounded; 0 before the origin).
    pub fn ticks_at(&self, timeline_seconds: f64) -> u64 {
        self.ticks_rel(timeline_seconds - self.origin)
    }

    /// Length in seconds of one tick at the slowest tempo of the map. Notes
    /// are rounded to the nearest tick, so the placement error is at most
    /// half of this (0.26 ms at 960 PPQN and 120 BPM).
    pub fn max_tick_seconds(&self) -> f64 {
        let slowest = match &self.kind {
            TimeMapKind::Fixed { bpm } => *bpm,
            TimeMapKind::Piecewise { points, .. } => points.iter().map(|p| p.bpm).fold(f64::INFINITY, f64::min),
        };
        60.0 / (slowest * f64::from(self.ppqn))
    }

    /// The tempo meta events to write, as `(tick, bpm)` in tick order: one at
    /// tick 0 for a fixed tempo; for a tempo map one at the origin, at every
    /// point and every [`RAMP_TEMPO_STEP_SECONDS`] along a ramp, each
    /// carrying the mean tempo up to the next event.
    pub fn tempo_events(&self) -> Vec<(u64, f64)> {
        let points = match &self.kind {
            TimeMapKind::Fixed { bpm } => return vec![(0, *bpm)],
            TimeMapKind::Piecewise { points, .. } => points,
        };
        let mut times = vec![0.0];
        times.extend(points.iter().map(|p| p.time).filter(|&t| t > 0.0));
        for w in points.windows(2) {
            let (p, q) = (w[0], w[1]);
            let span = q.time - p.time;
            if span <= 1e-9 || (q.bpm - p.bpm).abs() < 1e-9 {
                continue;
            }
            // A host holds the tempo between events, which is off by at most
            // slope x step^2 / (8 x bpm) seconds mid-step; halve the step on
            // steep ramps until that is inaudible.
            let slope = (q.bpm - p.bpm).abs() / span;
            let slowest = p.bpm.min(q.bpm);
            let mut step = RAMP_TEMPO_STEP_SECONDS;
            while step > MIN_RAMP_STEP_SECONDS && slope * step * step / (8.0 * slowest) > RAMP_MAX_ERROR_SECONDS {
                step /= 2.0;
            }
            let step = step.max(span / MAX_RAMP_EVENTS);
            let mut k = 1.0;
            loop {
                let t = p.time + k * step;
                if t >= q.time - 1e-9 {
                    break;
                }
                if t > 0.0 {
                    times.push(t);
                }
                k += 1.0;
            }
        }
        times.sort_by(f64::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        let mut out: Vec<(u64, f64)> = Vec::with_capacity(times.len());
        for (i, &t) in times.iter().enumerate() {
            let bpm = match times.get(i + 1) {
                Some(&next) => (self.beats_rel(next) - self.beats_rel(t)) * 60.0 / (next - t),
                None => self.bpm_rel(t),
            };
            let tick = self.ticks_rel(t);
            match out.last_mut() {
                Some(last) if last.0 == tick => last.1 = bpm,
                _ => out.push((tick, bpm)),
            }
        }
        out
    }
}

/// A track event with its absolute tick and a sort key for same-tick ordering.
struct Timed<'a> {
    tick: u64,
    order: u8,
    kind: TrackEventKind<'a>,
}

fn meta(order: u8, message: MetaMessage<'_>) -> Timed<'_> {
    Timed { tick: 0, order, kind: TrackEventKind::Meta(message) }
}

/// Microseconds per quarter note for a tempo, clamped to the meta event's range.
fn tempo_value(bpm: f64) -> u24 {
    let us = (60_000_000.0 / bpm).round();
    let us = if us.is_finite() { us.clamp(1.0, MAX_US_PER_QUARTER) } else { DEFAULT_US_PER_QUARTER };
    u24::new(us as u32)
}

fn tempo_entries<'a>(map: &TimeMap) -> Vec<Timed<'a>> {
    map.tempo_events()
        .into_iter()
        .map(|(tick, bpm)| Timed {
            tick,
            order: ORDER_TEMPO,
            kind: TrackEventKind::Meta(MetaMessage::Tempo(tempo_value(bpm))),
        })
        .collect()
}

fn note_entries<'a>(map: &TimeMap, voice: &VoiceEvents, channel: u8) -> RbResult<Vec<Timed<'a>>> {
    let channel = u4::new(channel.min(15));
    let origin = map.origin_seconds();
    // (on tick, off tick, key, velocity) of every note that is written.
    let mut notes: Vec<(u64, u64, u8, u8)> = Vec::with_capacity(voice.events.len());
    for e in &voice.events {
        if !e.time.is_finite() || !e.duration.is_finite() {
            return Err(RbError::invalid(format!(
                "note event (cycle {}, step {}) has a non-finite time or duration",
                e.cycle, e.step
            )));
        }
        if e.time < origin - ORIGIN_TOLERANCE_SECONDS {
            continue;
        }
        let on = map.ticks_at(e.time);
        let off = map.ticks_at(e.time + e.duration.max(0.0)).max(on.saturating_add(1));
        notes.push((on, off, e.note.min(127), e.velocity.clamp(1, 127)));
    }
    // A MIDI key sounds once per channel: two notes on one key at the same
    // tick become one note (the louder velocity, the later off), and a note
    // still held when the same key starts again would be cut by the earlier
    // note's off (leaving the later off dangling), so it ends where the next
    // one starts.
    notes.sort_by_key(|n| (n.2, n.0));
    let mut merged: Vec<(u64, u64, u8, u8)> = Vec::with_capacity(notes.len());
    for n in notes {
        match merged.last_mut() {
            Some(prev) if prev.2 == n.2 && prev.0 == n.0 => {
                prev.1 = prev.1.max(n.1);
                prev.3 = prev.3.max(n.3);
            }
            Some(prev) if prev.2 == n.2 && prev.1 > n.0 => {
                prev.1 = n.0;
                merged.push(n);
            }
            _ => merged.push(n),
        }
    }
    let mut notes = merged;
    notes.sort_by_key(|n| n.0);
    let mut out = Vec::with_capacity(notes.len() * 2);
    for (on, off, key, vel) in notes {
        let (key, vel) = (u7::new(key), u7::new(vel));
        out.push(Timed {
            tick: on,
            order: ORDER_NOTE_ON,
            kind: TrackEventKind::Midi { channel, message: MidiMessage::NoteOn { key, vel } },
        });
        out.push(Timed {
            tick: off,
            order: ORDER_NOTE_OFF,
            kind: TrackEventKind::Midi { channel, message: MidiMessage::NoteOff { key, vel: u7::new(64) } },
        });
    }
    Ok(out)
}

/// Sort by (tick, order), convert to delta times and append the end-of-track.
fn finish_track(mut entries: Vec<Timed<'_>>) -> RbResult<Track<'_>> {
    entries.sort_by_key(|e| (e.tick, e.order));
    let mut track = Vec::with_capacity(entries.len() + 1);
    let mut prev = 0u64;
    for e in entries {
        let delta = e.tick - prev;
        if delta > MAX_DELTA {
            return Err(RbError::Export(format!(
                "an event {delta} ticks after the previous one exceeds the MIDI delta-time range; lower the PPQN"
            )));
        }
        track.push(TrackEvent { delta: u28::new(delta as u32), kind: e.kind });
        prev = e.tick;
    }
    track.push(TrackEvent { delta: u28::new(0), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) });
    Ok(track)
}

fn encode(smf: &Smf<'_>) -> RbResult<Vec<u8>> {
    let mut bytes = Vec::new();
    smf.write_std(&mut bytes).map_err(|e| RbError::Export(format!("cannot encode MIDI: {e}")))?;
    Ok(bytes)
}

fn voice_track_name(opts: &MidiExportOptions, voice: &VoiceEvents, cfg: &VoiceConfig) -> String {
    if !opts.track_name.is_empty() {
        opts.track_name.clone()
    } else if !cfg.label.is_empty() {
        cfg.label.clone()
    } else {
        voice.voice.label().to_string()
    }
}

/// One voice as a format-0 SMF: track name, instrument name, 4/4 time
/// signature, tempo event(s), note on/off on `opts.channel`, end of track.
/// Notes use `event.note` (percussion voices already carry their configured
/// note) and `event.velocity`.
pub fn midi_bytes(voice: &VoiceEvents, cfg: &VoiceConfig, opts: &MidiExportOptions) -> RbResult<Vec<u8>> {
    let map = TimeMap::new(opts)?;
    let name = voice_track_name(opts, voice, cfg);
    let instrument = cfg.instrument.kind.label();
    let mut entries = vec![
        meta(ORDER_META, MetaMessage::TrackName(name.as_bytes())),
        meta(ORDER_META, MetaMessage::InstrumentName(instrument.as_bytes())),
        meta(ORDER_META, MetaMessage::TimeSignature(4, 2, 24, 8)),
    ];
    entries.extend(tempo_entries(&map));
    entries.extend(note_entries(&map, voice, opts.channel)?);
    let track = finish_track(entries)?;
    let mut smf = Smf::new(Header::new(Format::SingleTrack, Timing::Metrical(u15::new(map.ppqn()))));
    smf.tracks.push(track);
    encode(&smf)
}

/// Several voices as a format-1 SMF: track 0 carries the name, time
/// signature and tempo event(s); each voice gets its own track named by
/// `cfg.label` on `cfg.midi_channel`.
pub fn midi_combined(voices: &[(&VoiceEvents, &VoiceConfig)], opts: &MidiExportOptions) -> RbResult<Vec<u8>> {
    if voices.is_empty() {
        return Err(RbError::invalid("a combined MIDI file needs at least one voice"));
    }
    let map = TimeMap::new(opts)?;
    let title = if opts.track_name.is_empty() { "Rhythmic Bridge".to_string() } else { opts.track_name.clone() };
    let names: Vec<String> = voices
        .iter()
        .map(|(v, c)| if c.label.is_empty() { v.voice.label().to_string() } else { c.label.clone() })
        .collect();
    let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(u15::new(map.ppqn()))));
    let mut tempo_track = vec![
        meta(ORDER_META, MetaMessage::TrackName(title.as_bytes())),
        meta(ORDER_META, MetaMessage::TimeSignature(4, 2, 24, 8)),
    ];
    tempo_track.extend(tempo_entries(&map));
    smf.tracks.push(finish_track(tempo_track)?);
    for ((events, cfg), name) in voices.iter().zip(&names) {
        let mut entries = vec![
            meta(ORDER_META, MetaMessage::TrackName(name.as_bytes())),
            meta(ORDER_META, MetaMessage::InstrumentName(cfg.instrument.kind.label().as_bytes())),
        ];
        entries.extend(note_entries(&map, events, cfg.midi_channel)?);
        smf.tracks.push(finish_track(entries)?);
    }
    encode(&smf)
}

/// The bridge voices of a plan paired with their configurations, in plan order.
pub fn plan_midi_voices(plan: &TransitionPlan) -> Vec<(&VoiceEvents, &VoiceConfig)> {
    if plan.single.is_some() {
        // Single bridge: the outgoing reference, the bridge, the incoming reference.
        let mut v = vec![(&plan.source_a, &plan.config.single.outgoing)];
        if let Some(p) = plan.primary() {
            v.push((p, &plan.config.primary));
        }
        // The fill voice, when it plays.
        if let Some(f) = plan.secondary().filter(|f| !f.events.is_empty()) {
            v.push((f, &plan.config.secondary));
        }
        v.push((&plan.source_b, &plan.config.single.incoming));
        return v;
    }
    plan.voices.iter().filter_map(|v| plan.config.voice(v.voice).map(|c| (v, c))).collect()
}

/// [`midi_combined`] over every bridge voice of a plan.
pub fn midi_combined_for_plan(plan: &TransitionPlan, opts: &MidiExportOptions) -> RbResult<Vec<u8>> {
    midi_combined(&plan_midi_voices(plan), opts)
}

/// A note read back from a MIDI file, in seconds from the file start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ParsedNote {
    /// MIDI note number.
    pub note: u8,
    /// Note-on velocity (1..=127).
    pub velocity: u8,
    /// Note-on time in seconds, following the file's tempo events.
    pub on_seconds: f64,
    /// Note-off time in seconds (the end of the track for an unterminated note).
    pub off_seconds: f64,
    /// Index of the track the note was found in.
    pub track: usize,
}

/// Tick → seconds using the tempo events of a file (piecewise constant).
struct TickClock {
    /// `(start tick, seconds at that tick, seconds per tick from there on)`.
    segments: Vec<(u64, f64, f64)>,
}

impl TickClock {
    fn metrical(ppqn: u16, mut changes: Vec<(u64, u32)>) -> RbResult<TickClock> {
        if ppqn == 0 {
            return Err(RbError::Export("MIDI file declares 0 pulses per quarter note".into()));
        }
        let per_tick = |us: f64| us / 1_000_000.0 / f64::from(ppqn);
        changes.sort_by_key(|c| c.0);
        let mut segments = vec![(0u64, 0.0f64, per_tick(DEFAULT_US_PER_QUARTER))];
        for (tick, us) in changes {
            let (last_tick, last_seconds, last_rate) = segments.last().copied().unwrap_or((0, 0.0, 0.0));
            let rate = per_tick(f64::from(us));
            if tick == last_tick {
                if let Some(last) = segments.last_mut() {
                    last.2 = rate;
                }
            } else {
                segments.push((tick, last_seconds + (tick - last_tick) as f64 * last_rate, rate));
            }
        }
        Ok(TickClock { segments })
    }

    fn timecode(ticks_per_second: f64) -> RbResult<TickClock> {
        if !ticks_per_second.is_finite() || ticks_per_second <= 0.0 {
            return Err(RbError::Export("MIDI file declares an invalid SMPTE timing".into()));
        }
        Ok(TickClock { segments: vec![(0, 0.0, 1.0 / ticks_per_second)] })
    }

    fn seconds_at(&self, tick: u64) -> f64 {
        let i = self.segments.partition_point(|s| s.0 <= tick).saturating_sub(1);
        let (start, seconds, rate) = self.segments.get(i).copied().unwrap_or((0, 0.0, 0.0));
        seconds + tick.saturating_sub(start) as f64 * rate
    }
}

/// Read a Standard MIDI File back, converting ticks to seconds with the
/// embedded tempo events (piecewise constant between them; 120 BPM before
/// the first). Used by the tests and the CLI "verify" step.
pub fn parse_midi(bytes: &[u8]) -> RbResult<Vec<ParsedNote>> {
    let smf = Smf::parse(bytes).map_err(|e| RbError::Export(format!("cannot parse MIDI data: {e}")))?;
    let tracks: Vec<Vec<(u64, TrackEventKind<'_>)>> = smf
        .tracks
        .iter()
        .map(|track| {
            let mut tick = 0u64;
            track
                .iter()
                .map(|ev| {
                    tick += u64::from(ev.delta.as_int());
                    (tick, ev.kind)
                })
                .collect()
        })
        .collect();
    let clock = match smf.header.timing {
        Timing::Metrical(ppqn) => {
            let changes = tracks
                .iter()
                .flatten()
                .filter_map(|&(tick, kind)| match kind {
                    TrackEventKind::Meta(MetaMessage::Tempo(us)) => Some((tick, us.as_int())),
                    _ => None,
                })
                .collect();
            TickClock::metrical(ppqn.as_int(), changes)?
        }
        Timing::Timecode(fps, subframes) => TickClock::timecode(f64::from(fps.as_f32()) * f64::from(subframes))?,
    };
    let mut notes = Vec::new();
    for (track_index, events) in tracks.iter().enumerate() {
        let mut pending: BTreeMap<(u8, u8), Vec<(u64, u8)>> = BTreeMap::new();
        let end_tick = events.last().map_or(0, |e| e.0);
        for &(tick, kind) in events {
            let TrackEventKind::Midi { channel, message } = kind else { continue };
            match message {
                MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                    pending.entry((channel.as_int(), key.as_int())).or_default().push((tick, vel.as_int()));
                }
                MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                    if let Some(queue) = pending.get_mut(&(channel.as_int(), key.as_int())) {
                        if !queue.is_empty() {
                            let (on, velocity) = queue.remove(0);
                            notes.push(ParsedNote {
                                note: key.as_int(),
                                velocity,
                                on_seconds: clock.seconds_at(on),
                                off_seconds: clock.seconds_at(tick),
                                track: track_index,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        for ((_, key), queue) in pending {
            for (on, velocity) in queue {
                notes.push(ParsedNote {
                    note: key,
                    velocity,
                    on_seconds: clock.seconds_at(on),
                    off_seconds: clock.seconds_at(end_tick),
                    track: track_index,
                });
            }
        }
    }
    notes.sort_by(|a, b| {
        a.on_seconds.total_cmp(&b.on_seconds).then(a.track.cmp(&b.track)).then(a.note.cmp(&b.note))
    });
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{synthetic_plan, synthetic_primary, synthetic_secondary, FREQ_A, FREQ_B, ORIGIN};
    use rb_core::{NoteEvent, VoiceId};

    fn fixed_opts() -> MidiExportOptions {
        MidiExportOptions { origin_seconds: ORIGIN, track_name: "Primary".into(), ..Default::default() }
    }

    fn ramp_opts() -> MidiExportOptions {
        MidiExportOptions { mode: MidiTimingMode::TempoMap { points: None }, ..fixed_opts() }
    }

    /// Absolute ticks of every note-on in track `track` of a parsed file.
    fn note_on_ticks(bytes: &[u8], track: usize) -> Vec<u64> {
        let smf = Smf::parse(bytes).unwrap();
        let mut tick = 0u64;
        let mut out = Vec::new();
        for ev in &smf.tracks[track] {
            tick += u64::from(ev.delta.as_int());
            if let TrackEventKind::Midi { message: MidiMessage::NoteOn { vel, .. }, .. } = ev.kind {
                if vel.as_int() > 0 {
                    out.push(tick);
                }
            }
        }
        out
    }

    #[test]
    fn fixed_tempo_round_trip_preserves_times_notes_and_velocities() {
        let voice = synthetic_primary();
        let cfg = VoiceConfig::primary_default();
        let bytes = midi_bytes(&voice, &cfg, &fixed_opts()).unwrap();
        let notes = parse_midi(&bytes).unwrap();
        assert_eq!(notes.len(), voice.events.len());
        for (e, n) in voice.events.iter().zip(&notes) {
            assert!((n.on_seconds - (e.time - ORIGIN)).abs() < 1e-3, "on {} vs {}", n.on_seconds, e.time - ORIGIN);
            assert_eq!(n.note, e.note);
            assert_eq!(n.velocity, e.velocity);
            assert!(n.off_seconds > n.on_seconds);
            assert!((n.off_seconds - n.on_seconds - e.duration).abs() < 1e-3);
            assert_eq!(n.track, 0);
        }
    }

    #[test]
    fn tempo_map_round_trip_under_a_120_to_170_ramp() {
        let opts = ramp_opts();
        let map = TimeMap::new(&opts).unwrap();
        // Exact integral over the morph window (13 s .. 20 s): mean 145 BPM for 7 s.
        let ramp_beats = map.beats_at(20.0) - map.beats_at(13.0);
        assert!((ramp_beats - 145.0 * 7.0 / 60.0).abs() < 1e-9);
        assert!((map.bpm_at(16.5) - 145.0).abs() < 1e-9);
        assert!((map.bpm_at(5.0) - 120.0).abs() < 1e-12);
        assert!((map.bpm_at(30.0) - 170.0).abs() < 1e-12);
        // Dense events across the whole timeline, including the ramp.
        let mut voice = VoiceEvents::new(VoiceId::Primary);
        let mut t = 8.5;
        while t < 26.0 {
            voice.events.push(NoteEvent { time: t, duration: 0.1, ..Default::default() });
            t += 0.37;
        }
        let bytes = midi_bytes(&voice, &VoiceConfig::primary_default(), &opts).unwrap();
        let notes = parse_midi(&bytes).unwrap();
        assert_eq!(notes.len(), voice.events.len());
        for (e, n) in voice.events.iter().zip(&notes) {
            let expected = e.time - ORIGIN;
            assert!((n.on_seconds - expected).abs() < 1e-3, "expected {expected}, got {}", n.on_seconds);
        }
        // Tempo events: at the origin, every 0.125 s along the 7 s ramp (the
        // 0.25 s default is halved once for this slope), and at its end.
        let tempos = map.tempo_events();
        assert_eq!(tempos.len(), 1 + 1 + 55 + 1);
        assert_eq!(tempos[0], (0, 120.0));
        assert!((tempos.last().unwrap().1 - 170.0).abs() < 1e-9);
        assert!(tempos.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn ppqn_960_preserves_six_hz_spacing() {
        let voice = synthetic_primary();
        let bytes = midi_bytes(&voice, &VoiceConfig::primary_default(), &fixed_opts()).unwrap();
        let ticks = note_on_ticks(&bytes, 0);
        assert_eq!(ticks.len(), 20);
        // 1/6 s at 120 BPM = 1/3 beat = 320 ticks, exactly.
        for w in ticks[..12].windows(2) {
            assert_eq!(w[1] - w[0], 320);
        }
        // 1/5.667 s = 338.8 ticks: deltas alternate 338/339 and the span is right.
        for w in ticks[12..].windows(2) {
            assert!((338..=339).contains(&(w[1] - w[0])));
        }
        let span = (ticks[19] - ticks[12]) as f64;
        assert!((span - 7.0 / FREQ_B * 2.0 * 960.0).abs() <= 1.0);
        assert_eq!(ticks[0], 0);
        assert!((ticks[1] as f64 - 960.0 * 2.0 / FREQ_A).abs() <= 0.5);
    }

    #[test]
    fn absolute_audio_mode_explains_instead_of_writing_midi() {
        let opts = MidiExportOptions { mode: MidiTimingMode::AbsoluteAudio, ..fixed_opts() };
        let err = midi_bytes(&synthetic_primary(), &VoiceConfig::primary_default(), &opts).unwrap_err();
        match err {
            RbError::Export(msg) => assert!(msg.contains("stems carry the timing"), "{msg}"),
            other => panic!("unexpected error {other:?}"),
        }
        assert!(TimeMap::new(&opts).is_err());
    }

    #[test]
    fn events_before_the_origin_are_dropped_and_offs_precede_ons() {
        let mut voice = synthetic_primary();
        voice.events.insert(0, NoteEvent { time: 7.0, duration: 0.5, ..Default::default() });
        // A long note that ends exactly when the next one starts.
        voice.events.push(NoteEvent { time: 30.0, duration: 1.0, note: 60, ..Default::default() });
        voice.events.push(NoteEvent { time: 31.0, duration: 1.0, note: 60, ..Default::default() });
        let bytes = midi_bytes(&voice, &VoiceConfig::primary_default(), &fixed_opts()).unwrap();
        let notes = parse_midi(&bytes).unwrap();
        assert_eq!(notes.len(), 22);
        assert!(notes.iter().all(|n| n.on_seconds >= 0.0));
        let sixties: Vec<&ParsedNote> = notes.iter().filter(|n| n.note == 60).collect();
        assert_eq!(sixties.len(), 2);
        assert!((sixties[0].off_seconds - 23.0).abs() < 1e-3);
        assert!((sixties[1].on_seconds - 23.0).abs() < 1e-3);
        // Off before on at the shared tick.
        let smf = Smf::parse(&bytes).unwrap();
        let mut tick = 0u64;
        let mut order_at_23 = Vec::new();
        for ev in &smf.tracks[0] {
            tick += u64::from(ev.delta.as_int());
            if tick == 23 * 2 * 960 {
                if let TrackEventKind::Midi { message, .. } = ev.kind {
                    order_at_23.push(matches!(message, MidiMessage::NoteOff { .. }));
                }
            }
        }
        assert_eq!(order_at_23, vec![true, false]);
    }

    #[test]
    fn combined_file_has_a_tempo_track_and_one_track_per_voice() {
        let plan = synthetic_plan();
        let opts = MidiExportOptions::for_plan(&plan, &ExportConfig::default(), ORIGIN);
        let bytes = midi_combined_for_plan(&plan, &opts).unwrap();
        let smf = Smf::parse(&bytes).unwrap();
        assert_eq!(smf.header.format, Format::Parallel);
        assert_eq!(smf.tracks.len(), 3);
        let notes = parse_midi(&bytes).unwrap();
        assert_eq!(notes.iter().filter(|n| n.track == 1).count(), 20);
        assert_eq!(notes.iter().filter(|n| n.track == 2).count(), 8);
        let first_secondary = notes.iter().find(|n| n.track == 2).unwrap();
        assert!((first_secondary.on_seconds - 3.0).abs() < 1e-3);
        assert_eq!(first_secondary.note, 42);
        let channels: Vec<u8> = smf.tracks[2]
            .iter()
            .filter_map(|ev| match ev.kind {
                TrackEventKind::Midi { channel, .. } => Some(channel.as_int()),
                _ => None,
            })
            .collect();
        assert!(channels.iter().all(|&c| c == 1));
        assert!(midi_combined(&[], &opts).is_err());
    }

    #[test]
    fn invalid_options_and_data_are_errors_not_panics() {
        let voice = synthetic_secondary();
        let cfg = VoiceConfig::secondary_default();
        assert!(midi_bytes(&voice, &cfg, &MidiExportOptions { ppqn: 0, ..fixed_opts() }).is_err());
        assert!(midi_bytes(&voice, &cfg, &MidiExportOptions { bpm_a: f64::NAN, ..fixed_opts() }).is_err());
        let bad_points = MidiTimingMode::TempoMap { points: Some(vec![TempoPoint { time: 1.0, bpm: 0.0 }]) };
        assert!(midi_bytes(&voice, &cfg, &MidiExportOptions { mode: bad_points, ..fixed_opts() }).is_err());
        let mut nan_voice = voice.clone();
        nan_voice.events[0].time = f64::NAN;
        assert!(midi_bytes(&nan_voice, &cfg, &fixed_opts()).is_err());
        let mut far_voice = voice.clone();
        far_voice.events[0].time = 1e300;
        assert!(midi_bytes(&far_voice, &cfg, &fixed_opts()).is_err());
        assert!(parse_midi(b"not midi").is_err());
        assert!(parse_midi(&[]).is_err());
        let empty = VoiceEvents::new(VoiceId::Primary);
        let bytes = midi_bytes(&empty, &cfg, &fixed_opts()).unwrap();
        assert!(parse_midi(&bytes).unwrap().is_empty());
    }

    #[test]
    fn user_tempo_points_make_steps_and_ramps() {
        let points = vec![
            TempoPoint { time: 2.0, bpm: 100.0 },
            TempoPoint { time: 2.0, bpm: 200.0 },
            TempoPoint { time: 4.0, bpm: 100.0 },
        ];
        let map = TimeMap::tempo_map(&points, 960, 0.0).unwrap();
        assert!((map.bpm_at(1.0) - 100.0).abs() < 1e-12);
        assert!((map.bpm_at(2.0) - 200.0).abs() < 1e-12);
        assert!((map.bpm_at(3.0) - 150.0).abs() < 1e-12);
        assert!((map.bpm_at(9.0) - 100.0).abs() < 1e-12);
        // 2 s at 100 + 2 s ramp 200→100 (mean 150) = 10/3 + 5 beats.
        assert!((map.beats_at(4.0) - (2.0 * 100.0 / 60.0 + 2.0 * 150.0 / 60.0)).abs() < 1e-9);
        assert_eq!(map.ticks_at(-1.0), 0);
        let mut voice = VoiceEvents::new(VoiceId::Primary);
        for i in 0..20 {
            voice.events.push(NoteEvent { time: 0.3 * f64::from(i), duration: 0.05, ..Default::default() });
        }
        let opts = MidiExportOptions {
            mode: MidiTimingMode::TempoMap { points: Some(points) },
            origin_seconds: 0.0,
            ..Default::default()
        };
        let notes = parse_midi(&midi_bytes(&voice, &VoiceConfig::primary_default(), &opts).unwrap()).unwrap();
        for (e, n) in voice.events.iter().zip(&notes) {
            assert!((n.on_seconds - e.time).abs() < 1e-3, "{} vs {}", n.on_seconds, e.time);
        }
    }
}
