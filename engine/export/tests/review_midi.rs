//! Adversarial MIDI checks: round-trip accuracy in every timing mode, edge
//! inputs and DAW-safe note encoding.

use rb_export::rb_core::{MidiTimingMode, NoteEvent, TempoPoint, VoiceConfig, VoiceEvents, VoiceId};
use rb_export::{midi_bytes, midi_combined, parse_midi, MidiExportOptions, TimeMap};

fn dense_voice(start: f64, end: f64, step: f64) -> VoiceEvents {
    let mut voice = VoiceEvents::new(VoiceId::Primary);
    let mut t = start;
    let mut i = 0u32;
    while t < end {
        // Irrational-ish spacing so events never sit on the tick grid.
        voice.events.push(NoteEvent {
            time: t,
            duration: 0.031 + 0.001 * f64::from(i % 7),
            note: 40 + (i % 50) as u8,
            velocity: 1 + (i % 127) as u8,
            step: i,
            ..Default::default()
        });
        t += step * (1.0 + 0.013 * f64::from(i % 5));
        i += 1;
    }
    voice
}

/// Largest on-time and duration error (seconds) of a round trip.
fn round_trip_error(voice: &VoiceEvents, opts: &MidiExportOptions) -> (f64, f64) {
    let bytes = midi_bytes(voice, &VoiceConfig::primary_default(), opts).unwrap();
    let notes = parse_midi(&bytes).unwrap();
    assert_eq!(notes.len(), voice.events.len());
    let mut worst_on = 0.0f64;
    let mut worst_len = 0.0f64;
    for (e, n) in voice.events.iter().zip(&notes) {
        assert_eq!(n.note, e.note);
        assert_eq!(n.velocity, e.velocity);
        worst_on = worst_on.max((n.on_seconds - (e.time - opts.origin_seconds)).abs());
        worst_len = worst_len.max(((n.off_seconds - n.on_seconds) - e.duration).abs());
    }
    (worst_on, worst_len)
}

#[test]
fn fixed_tempo_round_trip_is_within_a_millisecond() {
    for (bpm_a, origin) in [(120.0, 8.0), (170.0, 0.0), (61.3, 8.0), (93.17, 3.21)] {
        let opts = MidiExportOptions { bpm_a, origin_seconds: origin, ..Default::default() };
        let voice = dense_voice(origin, origin + 24.0, 0.0731);
        let (on, len) = round_trip_error(&voice, &opts);
        assert!(on < 1e-3, "bpm {bpm_a}: on error {on}");
        assert!(len < 1e-3, "bpm {bpm_a}: duration error {len}");
    }
}

#[test]
fn ramped_tempo_round_trip_is_within_a_millisecond() {
    let ramp = MidiTimingMode::TempoMap { points: None };
    // (bpm_a, bpm_b, origin, morph window)
    let cases = [
        (120.0, 170.0, 8.0, (13.0, 20.0)),
        (120.0, 170.0, 0.0, (13.0, 20.0)),
        (170.0, 120.0, 8.0, (13.0, 20.0)),
        (120.0, 170.0, 15.5, (13.0, 20.0)), // origin inside the ramp
        (70.0, 180.0, 8.0, (9.0, 11.0)),    // steep
        (60.0, 240.0, 8.0, (8.0, 8.5)),     // very steep
        (120.0, 170.0, 8.0, (13.0, 13.0)),  // a step
    ];
    for (bpm_a, bpm_b, origin, window) in cases {
        let opts = MidiExportOptions {
            mode: ramp.clone(),
            bpm_a,
            bpm_b,
            origin_seconds: origin,
            morph_window: window,
            ..Default::default()
        };
        let voice = dense_voice(origin, origin + 24.0, 0.0531);
        let (on, len) = round_trip_error(&voice, &opts);
        assert!(on < 1e-3, "{bpm_a}->{bpm_b} origin {origin} window {window:?}: on error {on}");
        assert!(len < 1e-3, "{bpm_a}->{bpm_b} origin {origin} window {window:?}: duration error {len}");
    }
}

#[test]
fn user_tempo_points_round_trip_is_within_a_millisecond() {
    let points = vec![
        TempoPoint { time: 6.0, bpm: 90.0 },
        TempoPoint { time: 1.0, bpm: 140.0 },
        TempoPoint { time: 3.0, bpm: 140.0 },
        TempoPoint { time: 3.0, bpm: 100.0 },
        TempoPoint { time: -2.0, bpm: 80.0 },
    ];
    let opts = MidiExportOptions {
        mode: MidiTimingMode::TempoMap { points: Some(points) },
        origin_seconds: 2.0,
        ..Default::default()
    };
    let voice = dense_voice(2.0, 14.0, 0.0431);
    let (on, len) = round_trip_error(&voice, &opts);
    assert!(on < 1e-3, "on error {on}");
    assert!(len < 1e-3, "duration error {len}");
}

#[test]
fn an_inverted_morph_window_never_ramps_backwards() {
    // end < start: the default ramp must not become a B -> A ramp.
    let opts = MidiExportOptions {
        mode: MidiTimingMode::TempoMap { points: None },
        morph_window: (20.0, 13.0),
        origin_seconds: 8.0,
        ..Default::default()
    };
    let map = TimeMap::new(&opts).unwrap();
    assert!((map.bpm_at(9.0) - 120.0).abs() < 1e-9, "before: {}", map.bpm_at(9.0));
    assert!((map.bpm_at(30.0) - 170.0).abs() < 1e-9, "after: {}", map.bpm_at(30.0));
}

#[test]
fn an_event_a_rounding_error_before_the_origin_is_kept() {
    let mut voice = VoiceEvents::new(VoiceId::Primary);
    voice.events.push(NoteEvent { time: 8.0 - 1e-9, duration: 0.1, ..Default::default() });
    voice.events.push(NoteEvent { time: 7.9, duration: 0.1, ..Default::default() });
    let opts = MidiExportOptions { origin_seconds: 8.0, ..Default::default() };
    let notes = parse_midi(&midi_bytes(&voice, &VoiceConfig::primary_default(), &opts).unwrap()).unwrap();
    assert_eq!(notes.len(), 1, "the event at the origin (minus float noise) must survive");
    assert_eq!(notes[0].on_seconds, 0.0);
}

#[test]
fn unrepresentable_tempos_are_errors() {
    let voice = dense_voice(0.0, 1.0, 0.1);
    let cfg = VoiceConfig::primary_default();
    for bpm in [1.0, 3.0, 1e9, f64::INFINITY, -5.0, 0.0] {
        let opts = MidiExportOptions { bpm_a: bpm, ..Default::default() };
        assert!(midi_bytes(&voice, &cfg, &opts).is_err(), "bpm {bpm} must be rejected");
    }
}

#[test]
fn empty_and_degenerate_voices_never_panic() {
    let cfg = VoiceConfig::primary_default();
    let empty = VoiceEvents::new(VoiceId::Primary);
    for mode in [MidiTimingMode::FixedHostTempo { bpm: None }, MidiTimingMode::TempoMap { points: None }] {
        let opts = MidiExportOptions { mode, ..Default::default() };
        assert!(parse_midi(&midi_bytes(&empty, &cfg, &opts).unwrap()).unwrap().is_empty());
        let combined = midi_combined(&[(&empty, &cfg), (&empty, &cfg)], &opts).unwrap();
        assert!(parse_midi(&combined).unwrap().is_empty());
        let mut odd = VoiceEvents::new(VoiceId::Primary);
        odd.events.push(NoteEvent { time: 0.0, duration: -3.0, note: 200, velocity: 0, ..Default::default() });
        odd.events.push(NoteEvent { time: 0.0, duration: 0.0, note: 200, velocity: 255, ..Default::default() });
        odd.events.push(NoteEvent { time: 1e-12, duration: f64::MAX, ..Default::default() });
        let _ = midi_bytes(&odd, &cfg, &opts).map(|b| parse_midi(&b).unwrap());
    }
    let empty_points = MidiTimingMode::TempoMap { points: Some(Vec::new()) };
    assert!(midi_bytes(&empty, &cfg, &MidiExportOptions { mode: empty_points, ..Default::default() }).is_ok());
    let nan_window = MidiExportOptions {
        mode: MidiTimingMode::TempoMap { points: None },
        morph_window: (f64::NAN, 1.0),
        ..Default::default()
    };
    assert!(midi_bytes(&empty, &cfg, &nan_window).is_err());
}

/// Raw (tick, is_on, key) of every note message in track 0.
fn raw_notes(bytes: &[u8]) -> Vec<(u64, bool, u8)> {
    use midly::{MidiMessage, Smf, TrackEventKind};
    let smf = Smf::parse(bytes).unwrap();
    let mut tick = 0u64;
    let mut out = Vec::new();
    for ev in &smf.tracks[0] {
        tick += u64::from(ev.delta.as_int());
        if let TrackEventKind::Midi { message, .. } = ev.kind {
            match message {
                MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => out.push((tick, true, key.as_int())),
                MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => out.push((tick, false, key.as_int())),
                _ => {}
            }
        }
    }
    out
}

#[test]
fn overlapping_notes_on_one_key_never_leave_a_note_cut_or_hanging() {
    // Legato longer than the spacing (NoteLength::Fraction > 1) on a fixed
    // pitch: a MIDI key can only sound once, so each note must end where the
    // next one on the same key starts, and no key is ever "on" twice.
    let mut voice = VoiceEvents::new(VoiceId::Primary);
    for i in 0..8 {
        voice.events.push(NoteEvent { time: 0.25 * f64::from(i), duration: 0.6, note: 69, ..Default::default() });
    }
    // A different key overlapping in time is untouched.
    voice.events.push(NoteEvent { time: 0.1, duration: 1.0, note: 72, ..Default::default() });
    let opts = MidiExportOptions::default();
    let bytes = midi_bytes(&voice, &VoiceConfig::primary_default(), &opts).unwrap();
    let mut sounding = std::collections::HashMap::<u8, u32>::new();
    for (tick, on, key) in raw_notes(&bytes) {
        let count = sounding.entry(key).or_default();
        if on {
            assert_eq!(*count, 0, "key {key} retriggered at tick {tick} while still sounding");
            *count += 1;
        } else {
            assert_eq!(*count, 1, "note-off for key {key} at tick {tick} with nothing sounding");
            *count -= 1;
        }
    }
    assert!(sounding.values().all(|&c| c == 0));
    let notes = parse_midi(&bytes).unwrap();
    assert_eq!(notes.len(), 9);
    let a: Vec<_> = notes.iter().filter(|n| n.note == 69).collect();
    for (i, n) in a.iter().enumerate() {
        assert!((n.on_seconds - 0.25 * i as f64).abs() < 1e-3);
        let expected = if i + 1 < a.len() { 0.25 } else { 0.6 };
        assert!((n.off_seconds - n.on_seconds - expected).abs() < 1e-3, "note {i}: {}", n.off_seconds - n.on_seconds);
    }
    let c = notes.iter().find(|n| n.note == 72).unwrap();
    assert!((c.off_seconds - c.on_seconds - 1.0).abs() < 1e-3);
}

#[test]
fn no_grid_quantisation_at_all() {
    // Events placed off any sixteenth grid keep sub-millisecond placement and
    // their own tick: nothing is snapped to 240-tick sixteenths.
    let mut voice = VoiceEvents::new(VoiceId::Primary);
    let times = [0.0, 0.1234, 0.2511, 0.4007, 0.5003, 0.7391];
    for t in times {
        voice.events.push(NoteEvent { time: t, duration: 0.05, ..Default::default() });
    }
    let bytes = midi_bytes(&voice, &VoiceConfig::primary_default(), &MidiExportOptions::default()).unwrap();
    let ons: Vec<u64> = raw_notes(&bytes).into_iter().filter(|n| n.1).map(|n| n.0).collect();
    let expected: Vec<u64> = times.iter().map(|t| (t * 2.0 * 960.0_f64).round() as u64).collect();
    assert_eq!(ons, expected);
    assert!(ons.iter().skip(1).any(|t| t % 240 != 0));
}

#[test]
fn coincident_notes_on_one_key_are_merged_not_doubled() {
    // Two events on the same key at the same instant (a scheduler collision):
    // a MIDI key cannot start twice at one tick, so exactly one note must be
    // written, keeping the louder velocity and the longer length.
    let mut voice = VoiceEvents::new(VoiceId::Primary);
    voice.events.push(NoteEvent { time: 1.0, duration: 0.1, note: 60, velocity: 80, ..Default::default() });
    voice.events.push(NoteEvent { time: 1.0, duration: 0.3, note: 60, velocity: 100, ..Default::default() });
    voice.events.push(NoteEvent { time: 1.0 + 1e-7, duration: 0.2, note: 60, velocity: 90, ..Default::default() });
    voice.events.push(NoteEvent { time: 1.0, duration: 0.2, note: 64, velocity: 70, ..Default::default() });
    let bytes = midi_bytes(&voice, &VoiceConfig::primary_default(), &MidiExportOptions::default()).unwrap();
    let mut sounding = std::collections::HashMap::<u8, u32>::new();
    for (tick, on, key) in raw_notes(&bytes) {
        let count = sounding.entry(key).or_default();
        if on {
            assert_eq!(*count, 0, "key {key} started twice at tick {tick}");
            *count += 1;
        } else {
            assert_eq!(*count, 1, "note-off for key {key} at tick {tick} with nothing sounding");
            *count -= 1;
        }
    }
    let notes = parse_midi(&bytes).unwrap();
    assert_eq!(notes.len(), 2, "{notes:?}");
    let c = notes.iter().find(|n| n.note == 60).unwrap();
    assert_eq!(c.velocity, 100);
    assert!((c.off_seconds - c.on_seconds - 0.3).abs() < 1e-3);
}

#[test]
fn absurd_tempo_point_times_are_errors_not_nan() {
    for time in [1e308, -1e308, 1e12] {
        let points = vec![TempoPoint { time, bpm: 1000.0 }, TempoPoint { time: 0.0, bpm: 100.0 }];
        assert!(TimeMap::tempo_map(&points, 960, 0.0).is_err(), "time {time} must be rejected");
    }
    // Ordinary long sessions are fine.
    let points = vec![TempoPoint { time: -3600.0, bpm: 100.0 }, TempoPoint { time: 7200.0, bpm: 140.0 }];
    assert!(TimeMap::tempo_map(&points, 960, 0.0).is_ok());
}
