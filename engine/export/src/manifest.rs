//! `bridge_manifest.json`: where the stems and MIDI go, which MIDI timing mode
//! was used (and what the three modes mean), and a per-cycle summary of what
//! was generated.
//!
//! Every time in the manifest is in seconds from the export origin (the
//! transition start or the audition start), i.e. in the stems' own time.

use crate::midi::{MidiExportOptions, TimeMap};
use rb_core::{
    ExportConfig, ExportOrigin, MidiTimingMode, PitchSpec, TempoPoint, TransitionPlan, VoiceConfig, VoiceEvents,
    VoiceId, ENGINE_VERSION,
};
use serde::{Deserialize, Serialize};

/// `origin` value when stem/MIDI time 0 is the transition start.
pub const ORIGIN_TRANSITION_START: &str = "transition_start";
/// `origin` value when stem/MIDI time 0 is the start of the audition pre-roll.
pub const ORIGIN_AUDITION_START: &str = "audition_start";

/// Name used in the manifest for an export origin.
pub fn origin_name(origin: ExportOrigin) -> &'static str {
    match origin {
        ExportOrigin::TransitionStart => ORIGIN_TRANSITION_START,
        ExportOrigin::AuditionStart => ORIGIN_AUDITION_START,
    }
}

/// The audition-timeline second that becomes file time 0 for an export config.
pub fn export_origin_seconds(plan: &TransitionPlan, cfg: &ExportConfig) -> f64 {
    MidiExportOptions::origin_for(plan, cfg)
}

/// Manifest key of a voice: `primary`, `secondary`, `source_a` or `source_b`.
pub fn voice_key(id: VoiceId) -> &'static str {
    match id {
        VoiceId::Primary => "primary",
        VoiceId::Secondary => "secondary",
        VoiceId::SourceA => "source_a",
        VoiceId::SourceB => "source_b",
    }
}

/// Snake-case name of a MIDI timing mode, as used in JSON.
pub fn midi_mode_name(mode: &MidiTimingMode) -> &'static str {
    match mode {
        MidiTimingMode::FixedHostTempo { .. } => "fixed_host_tempo",
        MidiTimingMode::TempoMap { .. } => "tempo_map",
        MidiTimingMode::AbsoluteAudio => "absolute_audio",
    }
}

/// Plain-English description of the three MIDI timing modes, ending with
/// which one `mode` is and how it was resolved for tempos `bpm_a` → `bpm_b`.
pub fn midi_mode_explanation(mode: &MidiTimingMode, bpm_a: f64, bpm_b: f64) -> String {
    let used = match mode {
        MidiTimingMode::FixedHostTempo { bpm: Some(bpm) } => {
            format!("This export used fixed_host_tempo at {bpm:.3} BPM.")
        }
        MidiTimingMode::FixedHostTempo { bpm: None } => {
            format!("This export used fixed_host_tempo at {bpm_a:.3} BPM (Track A's tempo).")
        }
        MidiTimingMode::TempoMap { points: None } => format!(
            "This export used tempo_map with the default linear ramp from {bpm_a:.3} BPM to {bpm_b:.3} BPM across \
             the morph window (constant outside it)."
        ),
        MidiTimingMode::TempoMap { points: Some(points) } => {
            format!("This export used tempo_map with {} user-supplied tempo points.", points.len())
        }
        MidiTimingMode::AbsoluteAudio => "This export used absolute_audio: no MIDI files were written.".to_string(),
    };
    format!(
        "The bridge is generated in absolute seconds while MIDI files store beats, so a MIDI timing mode decides how \
         seconds become beats. fixed_host_tempo: every note is placed at beat = seconds x BPM / 60 against one host \
         tempo (Track A's BPM unless overridden) and the file carries a single tempo event; import it into a project \
         running at that tempo, with no tempo changes and the clip unwarped, and the bridge plays exactly as \
         rendered. tempo_map: the file carries tempo events describing the intended host tempo over time (by default \
         a linear ramp from BPM A to BPM B across the morph window, constant elsewhere) and the notes are placed by \
         integrating that tempo; a host that follows the embedded tempo map, or whose tempo track is the same ramp, \
         plays them at the rendered seconds. absolute_audio: no MIDI is written because no beat grid applies; the \
         rendered stems carry the timing, so place them at the stated position with warping or stretching off. {used}"
    )
}

/// One file of the export bundle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ManifestFile {
    /// Path relative to the export directory, with forward slashes.
    pub path: String,
    /// `midi`, `stem`, `combined`, `audition_mix`, `strudel`, `sample` or `json`.
    pub kind: String,
    /// `primary` / `secondary` (or `source_a` / `source_b` for the single
    /// bridge's reference layers) for per-voice files, otherwise `None`.
    pub voice: Option<String>,
}

impl ManifestFile {
    /// A manifest entry.
    pub fn new(path: impl Into<String>, kind: &str, voice: Option<&str>) -> Self {
        ManifestFile { path: path.into(), kind: kind.to_string(), voice: voice.map(str::to_string) }
    }
}

/// One cycle of a voice, times in seconds from the export origin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CycleSummary {
    /// Cycle index within the voice.
    pub index: u32,
    /// Start, seconds from the origin.
    pub start: f64,
    /// Duration in seconds.
    pub duration: f64,
    /// `Pattern::describe()`, e.g. `E(12,16) rot 2`.
    pub pattern: String,
    /// `Pattern::ascii()`, e.g. `x..x..x.`.
    pub ascii: String,
    /// Pulses K.
    pub pulses: u32,
    /// Steps N.
    pub steps: u32,
    /// Rotation applied to the pattern.
    pub rotation: i32,
    /// Rhythmic frequency at the cycle start, Hz.
    pub frequency_hz: f64,
    /// Virtual BPM at the cycle start.
    pub virtual_bpm: f64,
    /// Morph progress (0..1) at the cycle start.
    pub progress: f64,
}

/// One exported voice: a bridge voice, or a reference layer of the single bridge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct VoiceSummary {
    /// `primary` / `secondary`, or `source_a` / `source_b` for the single
    /// bridge's outgoing and incoming reference layers.
    pub voice: String,
    /// The voice's label (also its MIDI track name).
    pub label: String,
    /// Instrument description.
    pub instrument: String,
    /// True when the voice plays pitches (its notes vary); false for percussion.
    pub pitched: bool,
    /// Base MIDI note (the fixed note, arpeggio root or percussion note).
    pub midi_note: u8,
    /// MIDI channel (0-based) of the voice's track.
    pub midi_channel: u8,
    /// Voice gain in dB as rendered into the stem.
    pub gain_db: f64,
    /// Entrance, seconds from the origin.
    pub entrance: f64,
    /// Exit, seconds from the origin.
    pub exit: f64,
    /// Number of note events.
    pub event_count: usize,
    /// First note time, seconds from the origin.
    pub first_event: Option<f64>,
    /// End of the last note, seconds from the origin.
    pub last_event_end: Option<f64>,
    /// Cycles in order.
    pub cycles: Vec<CycleSummary>,
}

/// Contents of `bridge_manifest.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BridgeManifest {
    /// Always "Rhythmic Bridge".
    pub generator: String,
    /// Engine semantic version.
    pub engine_version: String,
    /// `TransitionConfig::name`.
    pub config_name: String,
    /// Outgoing track tempo.
    pub bpm_a: f64,
    /// Incoming track tempo.
    pub bpm_b: f64,
    /// Primary rhythmic frequency at the start of the morph, Hz.
    pub freq_a: f64,
    /// Primary rhythmic frequency at the end of the morph, Hz.
    pub freq_b: f64,
    /// `transition_start` or `audition_start`: what file time 0 is.
    pub origin: String,
    /// The audition-timeline second that is file time 0.
    pub origin_timeline_seconds: f64,
    /// Length of Track A in seconds when the caller knew it.
    pub track_a_length_seconds: Option<f64>,
    /// Track A time (seconds) at which every stem and MIDI file starts.
    pub place_at_track_a_seconds: f64,
    /// Transition start, seconds from the origin (0 for the transition-start origin).
    pub transition_start_seconds: f64,
    /// Transition duration D in seconds.
    pub transition_duration: f64,
    /// When Track B should start, seconds from the origin.
    pub track_b_launch_offset_seconds: f64,
    /// Seconds into Track B that play when it launches.
    pub track_b_start_time: f64,
    /// Morph start, seconds from the origin.
    pub morph_start_seconds: f64,
    /// Morph end, seconds from the origin.
    pub morph_end_seconds: f64,
    /// Plan length from the origin (the minimum stem length).
    pub total_duration_seconds: f64,
    /// The bridge voices.
    pub voices: Vec<VoiceSummary>,
    /// Integer-rounded counter ratio K2/K1 at the start, when locked.
    pub secondary_actual_ratio: Option<f64>,
    /// `fixed_host_tempo`, `tempo_map` or `absolute_audio`.
    pub midi_timing_mode: String,
    /// The single host tempo (fixed mode only).
    pub midi_host_bpm: Option<f64>,
    /// The resolved tempo points, seconds from the origin (tempo-map mode only).
    pub midi_tempo_points: Option<Vec<TempoPoint>>,
    /// Pulses per quarter note of the MIDI files.
    pub midi_ppqn: u16,
    /// What the three timing modes mean and which one was used.
    pub midi_timing_explanation: String,
    /// Stem sample rate.
    pub sample_rate: u32,
    /// Stem bit depth (16/24 integer, 32 float).
    pub bits: u16,
    /// Every file written.
    pub files: Vec<ManifestFile>,
    /// Placement instructions and the plan's own notes.
    pub notes: Vec<String>,
    /// Klang Studio export details (present when the live-coding exports were written).
    pub klang: Option<KlangSection>,
    /// Problems found while exporting (clipping, missing voices, ...).
    pub warnings: Vec<String>,
}

fn voice_summary(events: &VoiceEvents, cfg: &VoiceConfig, plan: &TransitionPlan, origin: f64) -> VoiceSummary {
    let pitched = cfg.instrument.kind.is_pitched() && !matches!(cfg.pitch, PitchSpec::Percussion { .. });
    VoiceSummary {
        voice: voice_key(events.voice).to_string(),
        label: cfg.label.clone(),
        instrument: cfg.instrument.kind.label().to_string(),
        pitched,
        midi_note: cfg.pitch.base_note(),
        midi_channel: cfg.midi_channel,
        gain_db: cfg.gain_db,
        entrance: plan.transition_start + cfg.entrance - origin,
        exit: plan.transition_start + cfg.exit - origin,
        event_count: events.events.len(),
        first_event: events.first_time().map(|t| t - origin),
        last_event_end: events.last_end().map(|t| t - origin),
        cycles: events
            .cycles
            .iter()
            .map(|c| CycleSummary {
                index: c.index,
                start: c.start - origin,
                duration: c.duration,
                pattern: c.pattern.describe(),
                ascii: c.pattern.ascii(),
                pulses: c.pulses,
                steps: c.steps,
                rotation: c.rotation,
                frequency_hz: c.frequency_hz,
                virtual_bpm: c.virtual_bpm,
                progress: c.progress,
            })
            .collect(),
    }
}

/// Build the manifest for a plan exported with `cfg`. `track_a_len` (seconds)
/// resolves the Track A placement when the timeline has no explicit
/// `a_transition_time`; `files` lists what was written. Warnings are left
/// empty for the caller to fill.
pub fn build_manifest(
    plan: &TransitionPlan,
    cfg: &ExportConfig,
    track_a_len: Option<f64>,
    files: &[ManifestFile],
) -> BridgeManifest {
    let timeline = &plan.config.timeline;
    let origin = export_origin_seconds(plan, cfg);
    let place_at = match cfg.origin {
        ExportOrigin::TransitionStart => timeline.a_transition_time(track_a_len),
        ExportOrigin::AuditionStart => timeline.a_time_at_timeline_zero(track_a_len),
    };
    let (morph_start, morph_end) = timeline.morph_window_abs();
    let b_launch = timeline.b_launch_abs() - origin;
    let mut notes = vec![
        format!(
            "File time 0 is the {}. Place every stem and MIDI file so that it starts at {place_at:.3} s of Track A \
             (Track A keeps playing underneath at its own tempo; nothing is stretched), and start Track B at \
             {b_launch:.3} s after that, playing from {:.3} s into Track B. All stems share the origin and the same \
             length, so align them to the same position.",
            origin_name(cfg.origin).replace('_', " "),
            timeline.b_start_time
        ),
        "Stems contain only the generated bridge voices (never the source tracks); the audition mix, when present, \
         is for reference only."
            .to_string(),
    ];
    if place_at < 0.0 {
        notes.push(format!(
            "place_at_track_a_seconds is negative: file time 0 is {:.3} s before Track A starts, so start Track A \
             {:.3} s after the stems.",
            -place_at, -place_at
        ));
    }
    if timeline.a_transition_time.is_none() && track_a_len.is_none() {
        notes.push(
            "Track A's length and the transition start within Track A are both unknown, so place_at_track_a_seconds \
             assumes the transition starts at 0 s of Track A; set timeline.a_transition_time or export with the \
             track length to get the real position."
                .to_string(),
        );
    }
    notes.extend(plan.notes.iter().cloned());
    // The same voices, in the same order, as the MIDI files and stems.
    let voices = crate::midi::plan_midi_voices(plan)
        .into_iter()
        .map(|(v, c)| voice_summary(v, c, plan, origin))
        .collect();
    let map = TimeMap::new(&MidiExportOptions::for_plan(plan, cfg, origin)).ok();
    let midi_host_bpm = match &cfg.midi_mode {
        MidiTimingMode::FixedHostTempo { bpm } => Some(bpm.unwrap_or(plan.config.bpm_a)),
        _ => None,
    };
    let midi_tempo_points = match (&cfg.midi_mode, &map) {
        (MidiTimingMode::TempoMap { .. }, Some(map)) => Some(map.points()),
        _ => None,
    };
    BridgeManifest {
        klang: None,
        generator: "Rhythmic Bridge".to_string(),
        engine_version: ENGINE_VERSION.to_string(),
        config_name: plan.config.name.clone(),
        bpm_a: plan.config.bpm_a,
        bpm_b: plan.config.bpm_b,
        freq_a: plan.freq_a,
        freq_b: plan.freq_b,
        origin: origin_name(cfg.origin).to_string(),
        origin_timeline_seconds: origin,
        track_a_length_seconds: track_a_len,
        place_at_track_a_seconds: place_at,
        transition_start_seconds: plan.transition_start - origin,
        transition_duration: timeline.duration,
        track_b_launch_offset_seconds: b_launch,
        track_b_start_time: timeline.b_start_time,
        morph_start_seconds: morph_start - origin,
        morph_end_seconds: morph_end - origin,
        total_duration_seconds: (plan.total_duration - origin).max(0.0),
        voices,
        secondary_actual_ratio: plan.secondary_actual_ratio,
        midi_timing_mode: midi_mode_name(&cfg.midi_mode).to_string(),
        midi_host_bpm,
        midi_tempo_points,
        midi_ppqn: cfg.ppqn,
        midi_timing_explanation: midi_mode_explanation(&cfg.midi_mode, plan.config.bpm_a, plan.config.bpm_b),
        sample_rate: cfg.sample_rate,
        bits: cfg.bits,
        files: files.to_vec(),
        notes,
        warnings: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{assert_json_close, synthetic_plan, ORIGIN};

    fn files() -> Vec<ManifestFile> {
        vec![
            ManifestFile::new("Bridge_01_Primary.wav", "stem", Some("primary")),
            ManifestFile::new("Bridge_01_Primary.mid", "midi", Some("primary")),
            ManifestFile::new("Bridge_Combined.wav", "combined", None),
        ]
    }

    #[test]
    fn manifest_serialises_with_files_and_explanation() {
        let plan = synthetic_plan();
        let cfg = ExportConfig::default();
        let manifest = build_manifest(&plan, &cfg, Some(100.0), &files());
        assert_eq!(manifest.origin, "transition_start");
        assert_eq!(manifest.origin_timeline_seconds, ORIGIN);
        // Track A's end meets the end of its fade-out (the timeline contract).
        assert_eq!(manifest.place_at_track_a_seconds, plan.config.timeline.a_transition_time(Some(100.0)));
        assert!(manifest.place_at_track_a_seconds > 80.0 && manifest.place_at_track_a_seconds < 100.0);
        assert_eq!(manifest.track_b_launch_offset_seconds, 12.0);
        assert_eq!(manifest.morph_start_seconds, 5.0);
        assert_eq!(manifest.morph_end_seconds, 12.0);
        assert_eq!(manifest.total_duration_seconds, 24.0);
        assert_eq!(manifest.midi_timing_mode, "fixed_host_tempo");
        assert_eq!(manifest.midi_host_bpm, Some(120.0));
        assert!(manifest.midi_tempo_points.is_none());
        assert_eq!(manifest.voices.len(), 2);
        assert_eq!(manifest.voices[0].cycles.len(), 2);
        assert_eq!(manifest.voices[0].cycles[0].pattern, "E(12,16)");
        assert_eq!(manifest.voices[0].cycles[0].start, 0.0);
        assert_eq!(manifest.voices[1].entrance, 3.0);
        assert_eq!(manifest.voices[1].midi_note, 42);
        assert!(!manifest.voices[1].pitched);
        assert!(manifest.voices[0].pitched);
        let json = serde_json::to_string_pretty(&manifest).unwrap();
        assert!(json.contains("Bridge_01_Primary.wav"));
        assert!(json.contains("\"kind\": \"midi\""));
        assert!(json.contains("fixed_host_tempo"));
        assert!(json.contains("tempo_map"));
        assert!(json.contains("absolute_audio"));
        assert!(json.contains("This export used fixed_host_tempo at 120.000 BPM"));
        assert!(json.contains("synthetic test plan"));
        let back: BridgeManifest = serde_json::from_str(&json).unwrap();
        assert_json_close(&back, &manifest);
        assert_eq!(back.files, manifest.files);
        assert_eq!(back.midi_timing_explanation, manifest.midi_timing_explanation);
        let partial: BridgeManifest = serde_json::from_str(r#"{"bpm_a": 99.0}"#).unwrap();
        assert_eq!(partial.bpm_a, 99.0);
        assert!(partial.files.is_empty());
    }

    #[test]
    fn audition_origin_and_tempo_map_mode() {
        let plan = synthetic_plan();
        let cfg = ExportConfig {
            origin: ExportOrigin::AuditionStart,
            midi_mode: MidiTimingMode::TempoMap { points: None },
            ..Default::default()
        };
        let manifest = build_manifest(&plan, &cfg, None, &[]);
        assert_eq!(manifest.origin, "audition_start");
        assert_eq!(manifest.origin_timeline_seconds, 0.0);
        assert_eq!(manifest.transition_start_seconds, 8.0);
        assert_eq!(manifest.place_at_track_a_seconds, -8.0);
        assert_eq!(manifest.total_duration_seconds, 32.0);
        assert!(manifest.notes.iter().any(|n| n.contains("length")));
        let points = manifest.midi_tempo_points.unwrap();
        assert_eq!(points.len(), 2);
        assert_eq!((points[0].time, points[0].bpm), (13.0, 120.0));
        assert_eq!((points[1].time, points[1].bpm), (20.0, 170.0));
        assert!(manifest.midi_timing_explanation.contains("default linear ramp"));
        let absolute = ExportConfig { midi_mode: MidiTimingMode::AbsoluteAudio, ..Default::default() };
        let m = build_manifest(&plan, &absolute, None, &[]);
        assert_eq!(m.midi_timing_mode, "absolute_audio");
        assert!(m.midi_host_bpm.is_none());
        assert!(m.midi_timing_explanation.ends_with("no MIDI files were written."));
    }
}

/// One "Nudge:" line of the plan's notes, parsed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct KlangNudge {
    /// "a" or "b".
    pub track: String,
    /// Source pulse time − bridge event time; positive means the track is late.
    pub offset_ms: f64,
    /// Audition-timeline second the suggestion refers to.
    pub at_timeline_seconds: f64,
    /// The free-text advice from the note.
    pub text: String,
}

/// The `klang` section of the manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct KlangSection {
    /// The generated self-playing effect, relative to the export folder.
    pub file: String,
    /// MicroNudge "Echo (ms)" setting that matches Track B's bridge period.
    pub recommended_echo_ms: f64,
    /// Few-millisecond alignment suggestions for the source tracks.
    pub nudges: Vec<KlangNudge>,
}

/// Parse `Nudge: Track A +0.0 ms at 8.000 s (free text)` lines; anything
/// malformed is skipped.
pub fn parse_nudges(notes: &[String]) -> Vec<KlangNudge> {
    notes
        .iter()
        .filter_map(|line| {
            let rest = line.strip_prefix("Nudge: Track ")?;
            let mut it = rest.splitn(6, ' ');
            let track = it.next()?.to_ascii_lowercase();
            if track != "a" && track != "b" {
                return None;
            }
            let offset_ms: f64 = it.next()?.parse().ok()?;
            (it.next()? == "ms").then_some(())?;
            (it.next()? == "at").then_some(())?;
            let at_timeline_seconds: f64 = it.next()?.parse().ok()?;
            let tail = it.next().unwrap_or("");
            let text = tail.trim_start_matches("s").trim().trim_start_matches('(').trim_end_matches(')').to_string();
            (offset_ms.is_finite() && at_timeline_seconds.is_finite()).then_some(KlangNudge { track, offset_ms, at_timeline_seconds, text })
        })
        .collect()
}

#[cfg(test)]
mod klang_section_tests {
    use super::*;

    #[test]
    fn parses_well_formed_nudges_and_skips_the_rest() {
        let notes = vec![
            "Nudge: Track A +0.0 ms at 8.000 s (Track A is on the bridge grid)".to_string(),
            "Nudge: Track B -3.2 ms at 20.000 s (early)".to_string(),
            "Nudge: Track C +1.0 ms at 1.000 s (bad track)".to_string(),
            "Nudge: Track A x ms at 1 s".to_string(),
            "Something else".to_string(),
        ];
        let n = parse_nudges(&notes);
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].track, "a");
        assert_eq!(n[1].offset_ms, -3.2);
        assert_eq!(n[1].at_timeline_seconds, 20.0);
        assert_eq!(n[1].text, "early");
    }
}
