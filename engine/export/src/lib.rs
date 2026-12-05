//! `rb-export`: turns a [`rb_core::TransitionPlan`] and its rendered bridge
//! stems into files a DAW or Strudel can use.
//!
//! * [`midi`] — Standard MIDI Files (one format-0 file per voice, one
//!   format-1 file with every voice) under the three
//!   [`rb_core::MidiTimingMode`]s, plus [`midi::parse_midi`] to read them back
//!   for verification.
//! * [`wav`] — WAV stems (16/24-bit integer or 32-bit float) with clipping
//!   and peak reporting, plus [`wav::read_wav`].
//! * [`manifest`] — `bridge_manifest.json`: where to place the stems, which
//!   MIDI timing mode was used and why, and a per-cycle summary.
//! * [`strudel`] — a complete Strudel snippet reproducing the bridge with
//!   `timeCat` of per-cycle `euclidRot` patterns, with a built-in-synth and a
//!   sample-based variant.
//! * [`klang`] — `klang/Bridge_Sequence.k`, a self-playing Klang Studio
//!   effect with the event timeline baked in and live Pitch / Spacing /
//!   Decay / gain dials.
//! * [`bundle`] — [`bundle::export_bundle`] writes the whole export folder.
//! * [`json`] — pretty JSON read/write helpers.
//!
//! All plan times are audition-timeline seconds (`docs/ARCHITECTURE.md` §2);
//! every exporter subtracts the chosen origin (`transition_start` or
//! `audition_start`) so that file time 0 is that origin. Nothing in this
//! crate modifies, stretches or normalises audio: stems are trimmed to the
//! origin and zero-padded to a common length, nothing else. The crate depends
//! only on `rb-core` (plus `midly`, `hound`, `serde`, `serde_json`).

#![warn(missing_docs)]

pub mod bundle;
pub mod json;
pub mod klang;
pub mod manifest;
pub mod midi;
pub mod strudel;
pub mod wav;

pub use bundle::{export_bundle, ExportReport};
pub use json::{read_json, write_json};
pub use klang::{klang_code, KlangOptions, KLANG_FILE};
pub use manifest::{
    build_manifest, export_origin_seconds, midi_mode_explanation, midi_mode_name, origin_name, parse_nudges, voice_key,
    BridgeManifest, CycleSummary, KlangNudge, KlangSection, ManifestFile, VoiceSummary,
};
pub use midi::{
    midi_bytes, midi_combined, midi_combined_for_plan, parse_midi, plan_midi_voices, MidiExportOptions, ParsedNote,
    TimeMap,
};
pub use strudel::{note_name, strudel_code, StrudelOptions};
pub use wav::{read_wav, write_wav, WavReport};

/// The shared contract crate, re-exported for callers that only link `rb-export`.
pub use rb_core;

/// Synthetic plans and buffers shared by the unit tests of every module.
#[cfg(test)]
pub(crate) mod testutil {
    use rb_core::{
        AudioBuffer, CycleInfo, NoteEvent, Pattern, PatternKind, RenderedBridge, TransitionConfig, TransitionPlan,
        VoiceEvents, VoiceId,
    };
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Primary frequency of the synthetic plan (120 BPM eighth-note triplets).
    pub const FREQ_A: f64 = 6.0;
    /// Incoming frequency of the synthetic plan (170 BPM eighth notes).
    pub const FREQ_B: f64 = 170.0 * 2.0 / 60.0;
    /// Transition start of the synthetic plan on the audition timeline.
    pub const ORIGIN: f64 = 8.0;

    fn euclid_cycle(voice: VoiceId, index: u32, start: f64, pulses: u32, steps: u32, freq: f64, bpm: f64) -> CycleInfo {
        let bools = crate::strudel::bjorklund(pulses, steps);
        CycleInfo {
            voice,
            index,
            start,
            duration: f64::from(pulses) / freq,
            pattern: Pattern::from_bools(&bools, PatternKind::Euclidean { pulses, steps, rotation: 0 }),
            pulses,
            steps,
            rotation: 0,
            frequency_hz: freq,
            virtual_bpm: bpm,
            progress: if index == 0 { 0.0 } else { 1.0 },
            phase_start: 0.0,
        }
    }

    /// `count` events of an E(count, 16) cycle, labelled with the pattern's own
    /// active step indices as the sequencer does.
    fn evenly_spaced(voice: VoiceId, start: f64, count: u32, freq: f64, cycle: u32, note: u8, velocity: u8) -> Vec<NoteEvent> {
        let active: Vec<u32> =
            crate::strudel::bjorklund(count, 16).iter().enumerate().filter(|(_, b)| **b).map(|(i, _)| i as u32).collect();
        (0..count)
            .map(|i| NoteEvent {
                voice,
                time: start + f64::from(i) / freq,
                duration: 0.5 / freq,
                note,
                velocity: velocity.saturating_sub((i % 3) as u8 * 10),
                accent: i == 0,
                cycle,
                step: active[i as usize],
            })
            .collect()
    }

    /// 12 events at 6 Hz from t = 8 s (one E(12,16) cycle of 2 s) plus 8
    /// events at 5.667 Hz from t = 20 s (one E(8,16) cycle), note 69.
    pub fn synthetic_primary() -> VoiceEvents {
        let mut events = evenly_spaced(VoiceId::Primary, ORIGIN, 12, FREQ_A, 0, 69, 100);
        events.extend(evenly_spaced(VoiceId::Primary, 20.0, 8, FREQ_B, 1, 69, 96));
        VoiceEvents {
            voice: VoiceId::Primary,
            events,
            cycles: vec![
                euclid_cycle(VoiceId::Primary, 0, ORIGIN, 12, 16, FREQ_A, 120.0),
                euclid_cycle(VoiceId::Primary, 1, 20.0, 8, 16, FREQ_B, 170.0),
            ],
        }
    }

    /// 8 events at 4 Hz from t = 11 s (entrance 3 s) on MIDI note 42.
    pub fn synthetic_secondary() -> VoiceEvents {
        VoiceEvents {
            voice: VoiceId::Secondary,
            events: evenly_spaced(VoiceId::Secondary, 11.0, 8, 4.0, 0, 42, 90),
            cycles: vec![euclid_cycle(VoiceId::Secondary, 0, 11.0, 8, 16, 4.0, 120.0)],
        }
    }

    /// A default-config plan (120 → 170 BPM, pre-roll 8 s, 32 s total) carrying
    /// the two synthetic voices.
    pub fn synthetic_plan() -> TransitionPlan {
        TransitionPlan {
            config: TransitionConfig::default(),
            voices: vec![synthetic_primary(), synthetic_secondary()],
            total_duration: 32.0,
            transition_start: ORIGIN,
            freq_a: FREQ_A,
            freq_b: FREQ_B,
            secondary_actual_ratio: Some(2.0 / 3.0),
            notes: vec!["synthetic test plan".into()],
            ..Default::default()
        }
    }

    /// Stereo click stem: a 2 ms burst of `amp` at every event, `total_seconds` long.
    pub fn render_clicks(voice: &VoiceEvents, sample_rate: u32, total_seconds: f64, amp: f32) -> AudioBuffer {
        let frames = (total_seconds * f64::from(sample_rate)).round() as usize;
        let mut buf = AudioBuffer::silent(sample_rate, 2, frames);
        let burst = (0.002 * f64::from(sample_rate)).round() as usize;
        for e in &voice.events {
            let start = buf.frame_at_seconds(e.time);
            for f in start..(start + burst).min(frames) {
                buf.data[f * 2] = amp;
                buf.data[f * 2 + 1] = amp * 0.5;
            }
        }
        buf
    }

    /// Rendered bridge for the synthetic plan at `sample_rate`.
    pub fn synthetic_bridge(plan: &TransitionPlan, sample_rate: u32) -> RenderedBridge {
        let primary = render_clicks(plan.primary().unwrap(), sample_rate, plan.total_duration, 0.5);
        let secondary = render_clicks(plan.secondary().unwrap(), sample_rate, plan.total_duration, 0.25);
        let mut combined = primary.clone();
        for (c, s) in combined.data.iter_mut().zip(&secondary.data) {
            *c += *s;
        }
        RenderedBridge { sample_rate, primary, secondary, combined, outgoing: AudioBuffer::new(sample_rate, 2), incoming: AudioBuffer::new(sample_rate, 2) }
    }

    fn values_close(a: &serde_json::Value, b: &serde_json::Value) -> bool {
        use serde_json::Value;
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
                (Some(x), Some(y)) => (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0),
                _ => x == y,
            },
            (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| values_close(p, q)),
            (Value::Object(x), Value::Object(y)) => {
                x.len() == y.len() && x.iter().all(|(k, p)| y.get(k).is_some_and(|q| values_close(p, q)))
            }
            _ => a == b,
        }
    }

    /// Assert that two values serialise to the same JSON, allowing the last-digit
    /// differences a text round trip of an `f64` can introduce.
    pub fn assert_json_close<T: serde::Serialize>(a: &T, b: &T) {
        let (a, b) = (serde_json::to_value(a).unwrap(), serde_json::to_value(b).unwrap());
        assert!(values_close(&a, &b), "JSON differs:\n{a:#}\nvs\n{b:#}");
    }

    /// A fresh, unique directory under the system temp dir.
    pub fn temp_dir(name: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rb-export-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }
}
