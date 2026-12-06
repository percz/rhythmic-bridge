//! User-editable configuration of a transition: timeline, morph, the two
//! bridge voices, counter-rhythm mode, parameter locks and export settings.
//! All structs use `#[serde(default)]` so a partial JSON document is valid.

use crate::curve::Curve;
use crate::envelope::Envelope;
use crate::error::{RbError, RbResult};
use crate::types::{Pattern, Region, TrackId};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Timeline
// ---------------------------------------------------------------------------

/// Shortest automatic analysis region (seconds), whatever the BPM.
pub const MIN_DEFAULT_ANALYSIS_SECONDS: f64 = 4.0;

/// See `docs/ARCHITECTURE.md` §2. Stage times are relative to the transition
/// start (`pre_roll` on the audition timeline).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineConfig {
    /// Seconds of Track A alone before the transition starts.
    pub pre_roll: f64,
    /// Transition duration D.
    pub duration: f64,
    /// Seconds of Track B alone after the transition ends.
    pub post_roll: f64,
    /// Seconds into Track A where the transition starts; `None` = `A.duration − duration`.
    pub a_transition_time: Option<f64>,
    /// Seconds into Track B that play when B launches.
    pub b_start_time: f64,
    /// When Track B starts, relative to the transition start.
    pub b_launch: f64,
    pub morph_start: f64,
    pub morph_end: f64,
    /// Outgoing analysis region in Track A time; `None` = auto.
    pub analysis_region_a: Option<Region>,
    /// Incoming analysis region in Track B time; `None` = auto.
    pub analysis_region_b: Option<Region>,
    /// Length of the automatic analysis regions in beats of each track's
    /// BPM (16 = four bars of 4/4): the last ones Track A plays, the first
    /// ones Track B plays.
    pub analysis_beats: f64,
    /// Audition-only gain envelope for Track A (times relative to transition start).
    pub gain_a: Envelope,
    /// Audition-only gain envelope for Track B (times relative to transition start).
    pub gain_b: Envelope,
    /// Number of stages for stepped morphs and stage markers.
    pub stages: u32,
}

impl Default for TimelineConfig {
    fn default() -> Self {
        TimelineConfig {
            pre_roll: 8.0,
            duration: 16.0,
            post_roll: 8.0,
            a_transition_time: None,
            b_start_time: 0.0,
            b_launch: 12.0,
            morph_start: 5.0,
            morph_end: 12.0,
            analysis_region_a: None,
            analysis_region_b: None,
            analysis_beats: 16.0,
            gain_a: Envelope::new(&[(0.0, 1.0), (6.0, 1.0), (12.0, 0.35), (14.0, 0.0)]),
            gain_b: Envelope::new(&[(12.0, 0.6), (14.0, 1.0)]),
            stages: 5,
        }
    }
}

impl TimelineConfig {
    pub fn transition_start(&self) -> f64 {
        self.pre_roll
    }

    pub fn transition_end(&self) -> f64 {
        self.pre_roll + self.duration
    }

    pub fn total_duration(&self) -> f64 {
        self.pre_roll + self.duration + self.post_roll
    }

    /// Convert a transition-relative time to the audition timeline.
    pub fn abs(&self, relative: f64) -> f64 {
        self.pre_roll + relative
    }

    pub fn morph_window_abs(&self) -> (f64, f64) {
        (self.abs(self.morph_start), self.abs(self.morph_end))
    }

    pub fn b_launch_abs(&self) -> f64 {
        self.abs(self.b_launch)
    }

    /// Seconds after the transition start that Track A is heard: where its
    /// gain envelope reaches silence for good, or the transition end.
    pub fn a_audible_after_start(&self) -> f64 {
        self.gain_a.end_of_sound().filter(|t| t.is_finite()).unwrap_or(self.duration).max(0.0)
    }

    /// Track A time where the transition starts, given the track length. By
    /// default the end of Track A lines up with the end of its fade-out, so
    /// the audition plays the end of the track, not its beginning.
    pub fn a_transition_time(&self, track_a_len: Option<f64>) -> f64 {
        match (self.a_transition_time, track_a_len) {
            (Some(t), _) => t.max(0.0),
            (None, Some(len)) => (len - self.a_audible_after_start()).max(0.0),
            (None, None) => 0.0,
        }
    }

    /// Track A time that corresponds to audition timeline t = 0 (may be negative).
    pub fn a_time_at_timeline_zero(&self, track_a_len: Option<f64>) -> f64 {
        self.a_transition_time(track_a_len) - self.pre_roll
    }

    /// Map a Track A time to the audition timeline.
    pub fn a_to_timeline(&self, a_time: f64, track_a_len: Option<f64>) -> f64 {
        a_time - self.a_time_at_timeline_zero(track_a_len)
    }

    /// Map a Track B time to the audition timeline.
    pub fn b_to_timeline(&self, b_time: f64) -> f64 {
        self.b_launch_abs() + (b_time - self.b_start_time)
    }

    /// Length of a default analysis region: `analysis_beats` beats at `bpm`,
    /// never shorter than `MIN_DEFAULT_ANALYSIS_SECONDS`.
    pub fn default_analysis_seconds(&self, bpm: f64) -> f64 {
        let bpm = if bpm.is_finite() && bpm > 0.0 { bpm } else { 120.0 };
        let beats = if self.analysis_beats.is_finite() && self.analysis_beats > 0.0 { self.analysis_beats } else { 16.0 };
        (beats * 60.0 / bpm).max(MIN_DEFAULT_ANALYSIS_SECONDS)
    }

    /// Default outgoing analysis region in Track A time: the last
    /// `analysis_beats` beats (at `bpm_a`) that Track A plays before its
    /// fade-out ends.
    pub fn analysis_region_a(&self, track_a_len: Option<f64>, bpm_a: f64) -> Region {
        if let Some(r) = self.analysis_region_a {
            return match track_a_len {
                Some(len) => r.clamp_to(len),
                None => r,
            };
        }
        let end = self.a_transition_time(track_a_len) + self.a_audible_after_start();
        let r = Region::new(end - self.default_analysis_seconds(bpm_a), end);
        match track_a_len {
            Some(len) => r.clamp_to(len),
            None => Region::new(r.start.max(0.0), r.end),
        }
    }

    /// Default incoming analysis region in Track B time: the first
    /// `analysis_beats` beats (at `bpm_b`) from where Track B starts playing.
    pub fn analysis_region_b(&self, track_b_len: Option<f64>, bpm_b: f64) -> Region {
        if let Some(r) = self.analysis_region_b {
            return match track_b_len {
                Some(len) => r.clamp_to(len),
                None => r,
            };
        }
        let r = Region::new(self.b_start_time, self.b_start_time + self.default_analysis_seconds(bpm_b));
        match track_b_len {
            Some(len) => r.clamp_to(len),
            None => r,
        }
    }

    pub fn validate(&self) -> RbResult<()> {
        for (name, v) in [("pre_roll", self.pre_roll), ("duration", self.duration), ("post_roll", self.post_roll)] {
            if !v.is_finite() || v < 0.0 {
                return Err(RbError::invalid(format!("timeline.{name} must be a non-negative number")));
            }
        }
        if self.duration <= 0.0 {
            return Err(RbError::invalid("timeline.duration must be positive"));
        }
        if !(self.morph_start.is_finite() && self.morph_end.is_finite()) || self.morph_end < self.morph_start {
            return Err(RbError::invalid("timeline.morph_end must be >= morph_start"));
        }
        if self.morph_start < 0.0 || self.morph_end > self.duration + 1e-9 {
            return Err(RbError::invalid("morph window must lie inside the transition"));
        }
        if !self.b_launch.is_finite() || self.b_launch < 0.0 || self.b_launch > self.duration + 1e-9 {
            return Err(RbError::invalid("timeline.b_launch must lie inside the transition"));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Morph
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MorphConfig {
    pub curve: Curve,
    /// Minimum step count N (brief: 16).
    pub min_steps: u32,
    /// Beats in the virtual bar used for K (brief: 4).
    pub bar_beats: f64,
    /// Add a tiny phase correction so the final cycles land on Track B pulses.
    pub end_phase_correction: bool,
    /// Change the pattern one note at a time: the cycles between the first
    /// and last Euclidean patterns keep every note the two share, drop the
    /// start's other notes one by one and bring the end's in one by one,
    /// instead of a fresh Euclidean pattern (several notes moving) each time
    /// the pulse count changes. A note is softened in its last cycle before
    /// it leaves and its first after it arrives. Needs the same step count
    /// at both ends of the morph; the timing and the pulse counts are
    /// unchanged. Applies to Euclidean rhythms of both voices.
    pub smooth_pattern: bool,
}

impl Default for MorphConfig {
    fn default() -> Self {
        MorphConfig { curve: Curve::Linear, min_steps: 16, bar_beats: 4.0, end_phase_correction: true, smooth_pattern: false }
    }
}

// ---------------------------------------------------------------------------
// Rhythm specification
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EuclidParams {
    pub pulses: u32,
    pub steps: u32,
    pub rotation: i32,
}

impl Default for EuclidParams {
    fn default() -> Self {
        EuclidParams { pulses: 5, steps: 16, rotation: 0 }
    }
}

/// How a voice's pattern is produced at each cycle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RhythmSpec {
    /// K and N from the morph formula (section 11).
    AutoEuclidean,
    /// Fixed Euclidean pattern; the cycle duration still follows the frequency.
    FixedEuclidean { pulses: u32, steps: u32, rotation: i32 },
    /// Interpolate K, N and rotation between two explicit patterns by progress.
    EuclideanMorph { start: EuclidParams, end: EuclidParams },
    /// Onset pattern extracted from the selected component of one track.
    Extracted { track: TrackId, steps: u32 },
    /// Evenly spaced pulses at the morph frequency (N = K).
    Straight,
    /// `per_beat` pulses per virtual beat (3 = triplets); N = K.
    Subdivision { per_beat: u32 },
    /// `pulses` in `steps` steps spanning `beats` virtual beats.
    Polymetric { pulses: u32, steps: u32, beats: f64 },
    /// The voice's `custom_pattern`.
    Custom,
}

impl Default for RhythmSpec {
    fn default() -> Self {
        RhythmSpec::AutoEuclidean
    }
}

impl RhythmSpec {
    pub const NAMES: [&'static str; 8] =
        ["auto_euclidean", "fixed_euclidean", "euclidean_morph", "extracted", "straight", "subdivision", "polymetric", "custom"];

    pub fn name(&self) -> &'static str {
        match self {
            RhythmSpec::AutoEuclidean => "auto_euclidean",
            RhythmSpec::FixedEuclidean { .. } => "fixed_euclidean",
            RhythmSpec::EuclideanMorph { .. } => "euclidean_morph",
            RhythmSpec::Extracted { .. } => "extracted",
            RhythmSpec::Straight => "straight",
            RhythmSpec::Subdivision { .. } => "subdivision",
            RhythmSpec::Polymetric { .. } => "polymetric",
            RhythmSpec::Custom => "custom",
        }
    }
}

/// Which detected components (or explicit frequencies) drive a voice.
/// Explicit frequencies override component lookups.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RhythmSource {
    pub component_a: Option<String>,
    pub component_b: Option<String>,
    pub frequency_a: Option<f64>,
    pub frequency_b: Option<f64>,
}

// ---------------------------------------------------------------------------
// Instruments and pitch
// ---------------------------------------------------------------------------

/// General MIDI closed hi-hat, the MIDI note of a hi-hat voice.
pub const HI_HAT_MIDI_NOTE: u8 = 42;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstrumentKind {
    Triangle,
    Sine,
    Square,
    NoisePerc,
    FmMetallic,
    HiHat,
    Click,
}

impl Default for InstrumentKind {
    fn default() -> Self {
        InstrumentKind::Triangle
    }
}

impl InstrumentKind {
    pub const ALL: [InstrumentKind; 7] = [
        InstrumentKind::Triangle,
        InstrumentKind::Sine,
        InstrumentKind::Square,
        InstrumentKind::NoisePerc,
        InstrumentKind::FmMetallic,
        InstrumentKind::HiHat,
        InstrumentKind::Click,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            InstrumentKind::Triangle => "Triangle synth",
            InstrumentKind::Sine => "Sine synth",
            InstrumentKind::Square => "Square synth",
            InstrumentKind::NoisePerc => "Filtered noise percussion",
            InstrumentKind::FmMetallic => "Metallic FM percussion",
            InstrumentKind::HiHat => "Hi-hat",
            InstrumentKind::Click => "Click",
        }
    }
    pub fn is_pitched(&self) -> bool {
        matches!(self, InstrumentKind::Triangle | InstrumentKind::Sine | InstrumentKind::Square | InstrumentKind::FmMetallic)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstrumentSpec {
    pub kind: InstrumentKind,
    pub attack_ms: f64,
    pub decay_ms: f64,
    /// Sustain level 0..1 (held for the note duration).
    pub sustain: f64,
    pub release_ms: f64,
    /// Filter cutoff for noise/hat instruments (Hz).
    pub filter_hz: f64,
    pub resonance: f64,
    pub fm_ratio: f64,
    pub fm_index: f64,
    /// Reverb wet amount 0..1 (0 = off).
    pub reverb: f64,
    /// Pitch envelope depth in semitones (drops to 0 over the decay).
    pub pitch_env: f64,
}

impl Default for InstrumentSpec {
    fn default() -> Self {
        InstrumentSpec::triangle()
    }
}

impl InstrumentSpec {
    pub fn triangle() -> Self {
        InstrumentSpec {
            kind: InstrumentKind::Triangle,
            attack_ms: 2.0,
            decay_ms: 80.0,
            sustain: 0.0,
            release_ms: 30.0,
            filter_hz: 8_000.0,
            resonance: 0.2,
            fm_ratio: 1.0,
            fm_index: 0.0,
            reverb: 0.12,
            pitch_env: 0.0,
        }
    }
    pub fn sine() -> Self {
        InstrumentSpec { kind: InstrumentKind::Sine, ..InstrumentSpec::triangle() }
    }
    /// Square-wave synth (the single-bridge demo sound), softened by a low-pass.
    pub fn square() -> Self {
        InstrumentSpec { kind: InstrumentKind::Square, filter_hz: 3_500.0, decay_ms: 120.0, ..InstrumentSpec::triangle() }
    }

    pub fn hi_hat() -> Self {
        InstrumentSpec {
            kind: InstrumentKind::HiHat,
            attack_ms: 0.5,
            decay_ms: 60.0,
            sustain: 0.0,
            release_ms: 20.0,
            filter_hz: 7_000.0,
            resonance: 0.3,
            fm_ratio: 1.0,
            fm_index: 0.0,
            reverb: 0.05,
            pitch_env: 0.0,
        }
    }
    pub fn noise_perc() -> Self {
        InstrumentSpec { kind: InstrumentKind::NoisePerc, decay_ms: 90.0, filter_hz: 2_500.0, resonance: 0.6, ..InstrumentSpec::hi_hat() }
    }
    pub fn fm_metallic() -> Self {
        InstrumentSpec { kind: InstrumentKind::FmMetallic, decay_ms: 120.0, fm_ratio: 3.37, fm_index: 4.0, reverb: 0.1, ..InstrumentSpec::hi_hat() }
    }
    pub fn click() -> Self {
        InstrumentSpec { kind: InstrumentKind::Click, attack_ms: 0.2, decay_ms: 12.0, release_ms: 5.0, filter_hz: 4_000.0, reverb: 0.0, ..InstrumentSpec::hi_hat() }
    }
    pub fn for_kind(kind: InstrumentKind) -> Self {
        match kind {
            InstrumentKind::Triangle => Self::triangle(),
            InstrumentKind::Sine => Self::sine(),
            InstrumentKind::NoisePerc => Self::noise_perc(),
            InstrumentKind::FmMetallic => Self::fm_metallic(),
            InstrumentKind::HiHat => Self::hi_hat(),
            InstrumentKind::Click => Self::click(),
            InstrumentKind::Square => Self::square(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArpPattern {
    Up,
    Down,
    UpDown,
    Random,
}

impl Default for ArpPattern {
    fn default() -> Self {
        ArpPattern::Up
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PitchSpec {
    Fixed { note: u8 },
    Arpeggio { root: u8, scale: String, octaves: u32, pattern: ArpPattern },
    /// Unpitched; `note` is only used for MIDI export (e.g. 36 kick, 42 hat).
    Percussion { note: u8 },
}

impl Default for PitchSpec {
    fn default() -> Self {
        PitchSpec::Fixed { note: 69 }
    }
}

impl PitchSpec {
    pub fn base_note(&self) -> u8 {
        match self {
            PitchSpec::Fixed { note } => *note,
            PitchSpec::Arpeggio { root, .. } => *root,
            PitchSpec::Percussion { note } => *note,
        }
    }
}

/// Supported scale names for arpeggios and suggestions.
pub const SCALES: [(&str, &[u8]); 8] = [
    ("major", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("pentatonic_major", &[0, 2, 4, 7, 9]),
    ("pentatonic_minor", &[0, 3, 5, 7, 10]),
    ("whole_tone", &[0, 2, 4, 6, 8, 10]),
    ("chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

pub fn scale_intervals(name: &str) -> Option<&'static [u8]> {
    SCALES.iter().find(|(n, _)| *n == name).map(|(_, i)| *i)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NoteLength {
    /// Fraction of the step duration (0..1].
    Fraction { value: f64 },
    Seconds { value: f64 },
}

impl Default for NoteLength {
    fn default() -> Self {
        NoteLength::Fraction { value: 0.5 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentMode {
    None,
    /// Accent the first pulse of each cycle.
    CycleStart,
    /// Accent pulses that fall on virtual beats.
    Beats,
    /// Accent every other pulse.
    Alternate,
}

impl Default for AccentMode {
    fn default() -> Self {
        AccentMode::CycleStart
    }
}

// ---------------------------------------------------------------------------
// Voices
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    pub enabled: bool,
    pub mute: bool,
    pub solo: bool,
    pub label: String,
    pub rhythm: RhythmSpec,
    pub source: RhythmSource,
    pub instrument: InstrumentSpec,
    pub pitch: PitchSpec,
    pub gain_db: f64,
    /// −1 (left) .. +1 (right).
    pub pan: f64,
    /// Base velocity 1..127.
    pub velocity: u8,
    /// Lowest velocity used for soft steps.
    pub velocity_min: u8,
    /// 0..1: how much an accent raises velocity towards 127.
    pub accent_strength: f64,
    pub accent_mode: AccentMode,
    pub note_length: NoteLength,
    /// 0..1: delays odd steps by `swing · step / 2`.
    pub swing: f64,
    /// Deterministic timing jitter, standard deviation in ms.
    pub timing_variation_ms: f64,
    /// Entrance / exit, relative to the transition start.
    pub entrance: f64,
    pub exit: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Extra phase offset in cycles (0..1) added to the start phase.
    pub phase_offset: f64,
    /// Align cycle 0 to the nearest Track A pulse.
    pub auto_phase: bool,
    /// Extra rotation applied to every generated pattern.
    pub rotation: i32,
    pub steps_override: Option<u32>,
    pub pulses_override: Option<u32>,
    pub custom_pattern: Option<Pattern>,
    pub midi_channel: u8,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        VoiceConfig::primary_default()
    }
}

impl VoiceConfig {
    pub fn primary_default() -> Self {
        VoiceConfig {
            enabled: true,
            mute: false,
            solo: false,
            label: "Primary".into(),
            rhythm: RhythmSpec::AutoEuclidean,
            source: RhythmSource::default(),
            instrument: InstrumentSpec::triangle(),
            pitch: PitchSpec::Fixed { note: 69 },
            gain_db: -6.0,
            pan: -0.2,
            velocity: 100,
            velocity_min: 70,
            accent_strength: 0.6,
            accent_mode: AccentMode::CycleStart,
            note_length: NoteLength::Fraction { value: 0.5 },
            swing: 0.0,
            timing_variation_ms: 0.0,
            entrance: 0.0,
            exit: 16.0,
            fade_in: 0.5,
            fade_out: 3.0,
            phase_offset: 0.0,
            auto_phase: true,
            rotation: 0,
            steps_override: None,
            pulses_override: None,
            custom_pattern: None,
            midi_channel: 0,
        }
    }

    pub fn secondary_default() -> Self {
        VoiceConfig {
            label: "Counter".into(),
            instrument: InstrumentSpec::hi_hat(),
            pitch: PitchSpec::Percussion { note: 42 },
            gain_db: -10.0,
            pan: 0.3,
            velocity: 90,
            velocity_min: 60,
            accent_mode: AccentMode::Alternate,
            entrance: 3.0,
            exit: 15.5,
            fade_in: 1.0,
            fade_out: 3.0,
            midi_channel: 1,
            ..VoiceConfig::primary_default()
        }
    }

    pub fn validate(&self, name: &str) -> RbResult<()> {
        if !(self.entrance.is_finite() && self.exit.is_finite()) || self.exit < self.entrance {
            return Err(RbError::invalid(format!("{name}: exit must be >= entrance")));
        }
        if !(-1.0..=1.0).contains(&self.pan) {
            return Err(RbError::invalid(format!("{name}: pan must be within -1..1")));
        }
        if !(0.0..=1.0).contains(&self.swing) {
            return Err(RbError::invalid(format!("{name}: swing must be within 0..1")));
        }
        if self.velocity == 0 || self.velocity > 127 {
            return Err(RbError::invalid(format!("{name}: velocity must be 1..127")));
        }
        if let RhythmSpec::FixedEuclidean { pulses, steps, .. } = &self.rhythm {
            if *steps == 0 || pulses > steps {
                return Err(RbError::invalid(format!("{name}: pulses must be between 0 and steps")));
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Counter rhythm
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ratio {
    pub num: u32,
    pub den: u32,
}

impl Default for Ratio {
    fn default() -> Self {
        Ratio { num: 2, den: 3 }
    }
}

impl Ratio {
    pub const PRESETS: [(&'static str, Ratio); 5] = [
        ("1:3", Ratio { num: 1, den: 3 }),
        ("1:2", Ratio { num: 1, den: 2 }),
        ("2:3", Ratio { num: 2, den: 3 }),
        ("3:4", Ratio { num: 3, den: 4 }),
        ("1:1", Ratio { num: 1, den: 1 }),
    ];
    pub fn new(num: u32, den: u32) -> Self {
        Ratio { num, den: den.max(1) }
    }
    pub fn value(&self) -> f64 {
        self.num as f64 / self.den.max(1) as f64
    }
    pub fn label(&self) -> String {
        format!("{}:{}", self.num, self.den)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CounterConfig {
    /// Secondary shares the primary's grid: `K2 = max(1, round(K1 · ratio))`, rotated.
    Locked { ratio: Ratio, rotation: i32 },
    /// Secondary has its own clock, components/frequencies and rhythm spec
    /// (`secondary.rhythm`, `secondary.source`). `frequency_ratio` optionally
    /// derives its frequencies from the primary's by an exact fraction.
    Independent { frequency_ratio: Option<Ratio> },
}

impl Default for CounterConfig {
    fn default() -> Self {
        CounterConfig::Locked { ratio: Ratio::default(), rotation: 2 }
    }
}

// ---------------------------------------------------------------------------
// Single Euclidean bridge
// ---------------------------------------------------------------------------

/// Which bridge algorithm `compose` uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeAlgorithm {
    /// One continuous Euclidean rhythm E(k, n) on Track A's grid whose
    /// average rate matches Track B's (divided) reference rate.
    SingleEuclidean,
    /// The original design: intermediate Euclidean patterns morphing from
    /// Track A's rhythm to Track B's, with a counter voice.
    Morph,
}

impl Default for BridgeAlgorithm {
    fn default() -> Self {
        BridgeAlgorithm::Morph
    }
}

/// Dynamic phase-dependent gating of the reference layers: a reference note
/// at time t plays only if it lies within a tolerance of the nearest tick of
/// the other track's reference clock. The tolerance narrows towards the
/// middle of the transition:
/// `tol = max − (max − min) · sin(progress · π)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GatingConfig {
    pub enabled: bool,
    pub min_tolerance_ms: f64,
    pub max_tolerance_ms: f64,
}

impl Default for GatingConfig {
    fn default() -> Self {
        GatingConfig { enabled: true, min_tolerance_ms: 0.0, max_tolerance_ms: 185.0 }
    }
}

/// How many notes the single bridge plays per cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BridgeDensity {
    /// The relationship's own pulse count: the average rate is Track B's reference.
    #[default]
    Reference,
    /// The pulse count whose rate is nearest the geometric mean of the two
    /// tracks' beat rates (between Track A's and Track B's beats per cycle).
    Between,
    /// The pulse count whose rate is nearest `density_bpm` notes per minute.
    Target,
}

/// Which steps of the bridge's own grid the fill voice plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FillMode {
    /// Every step the bridge does not play: bridge + fill is one even pulse.
    #[default]
    Complement,
    /// Every step of the grid.
    EveryStep,
    /// Every second step (an odd grid drops its last step, so the seam is a
    /// long gap rather than a double hit).
    EveryOther,
}

/// Settings of the single continuous Euclidean bridge.
///
/// The bridge steps at Track A's selected rhythmic frequency `FA`; its
/// pattern E(k, n) has `k / n ≈ FB / FA`, where `FB` is Track B's selected
/// rhythmic frequency divided by `incoming_divider`. Its average pulse rate
/// is therefore `FB` and one cycle lasts `n / FA` seconds. The pattern never
/// changes during the transition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SingleBridgeConfig {
    /// Subdivisions per beat of Track A's reference (3 = eighth-note triplets).
    pub subdivision_a: u32,
    /// Candidate subdivisions of Track B; the one closest to `FA` is used.
    pub subdivisions_b: Vec<u32>,
    /// Divides Track B's reference rate (2 = half as fast).
    pub incoming_divider: u32,
    /// Use the detected components selected for the primary voice when
    /// available, instead of BPM subdivisions.
    pub use_components: bool,
    /// Largest step count considered when approximating `FB / FA`.
    pub max_steps: u32,
    /// Artist-chosen relationship: pulses `k` per cycle and the cycle's step
    /// count `n0` on Track A's grid (cycle = n0 / FA). `None` = computed.
    pub pulses: Option<u32>,
    pub base_steps: Option<u32>,
    /// Bridge step count set directly (overrides `grid_offset`).
    pub steps: Option<u32>,
    /// Cycle duration in seconds set directly (overrides n0 / FA).
    pub cycle_seconds: Option<f64>,
    /// Steps added to the relationship's own step count n0:
    /// `steps = max(pulses, n0 + grid_offset)`. The cycle duration
    /// (`n0 / FA`) and the average rate stay the same; only the step interval
    /// changes, so the notes leave Track A's grid. Ignored when `steps` is set.
    pub grid_offset: i32,
    /// Rotation of the pattern, in steps (moves onsets, keeps the pulse count).
    pub rotation: i32,
    /// Absolute phase of the bridge clock in seconds, added to the cycle
    /// origin (which is Track B's launch). Independent of `rotation`.
    pub phase_seconds: f64,
    /// Seconds over which the outgoing reference hands over to the bridge
    /// (equal-power crossfade starting at the bridge entrance).
    pub entry_overlap: f64,
    /// Seconds over which the bridge hands over to the incoming reference
    /// (ending at the bridge exit). 0 = immediate handover.
    pub exit_overlap: f64,
    /// Optional dynamic gating of the reference layers.
    pub gating: GatingConfig,
    /// Set the bridge note (a fixed pitch) to the common tone of both
    /// tracks' chroma, in the octave of the configured note. Falls back to
    /// the configured note when either track has no chroma.
    pub match_note: bool,
    /// The bridge plays Track A's strongest notes (from its chroma), then
    /// changes to Track B's. This and the three settings below also apply to
    /// the morph algorithm's pitched voices. Takes precedence over `match_note`. Needs a
    /// pitched bridge sound and a pitch analysis of the tracks; a track
    /// without one keeps the configured note. The reference layers take
    /// their own track's strongest note.
    pub follow_tracks: bool,
    /// How many of each track's strongest notes the bridge cycles through (1..6).
    pub follow_notes: u32,
    /// Play each track's own note pattern (the note found at that position
    /// of its bars) where the analysis has one; steps without a clear note,
    /// and tracks without a pattern, use the strongest notes in turn.
    pub follow_pattern: bool,
    /// Where the notes change: 0 = the earlier of Track A's exit and Track
    /// B's launch, 1 = the later. With a gap between the tracks that is from
    /// Track A's exit to Track B's launch.
    pub note_change: f64,
    /// Notes per cycle: from the relationship, between the two tracks' beat
    /// rates, or nearest `density_bpm`. The cycle duration is unchanged.
    pub density: BridgeDensity,
    /// Notes per minute aimed for when `density` is `target`.
    pub density_bpm: f64,
    /// The fill voice is `TransitionConfig::secondary` (enabled, sound, level,
    /// entrance / exit). It shares the bridge's cycle and step grid exactly.
    pub fill_mode: FillMode,
    /// Level (0..1) of the fill while a source track plays at full gain; it
    /// rises to full level as the tracks' gain envelopes fall, so it is
    /// loudest in the gap between Track A ending and Track B starting.
    pub fill_under_tracks: f64,
    /// Pick from both tracks: every bridge (and fill) note moves to the
    /// nearest real pulse of Track A's rhythm or of Track B's full rhythm
    /// (before the divider), preferring the track that is sounding: Track A's
    /// pulses while it leads, Track B's once it has taken over, either in the
    /// gap. The Euclidean pattern still chooses roughly where the notes go and
    /// how many there are; the cycle and the note count are unchanged.
    pub pick_from_tracks: bool,
    /// Outgoing reference voice (Track A's selected rhythm).
    pub outgoing: VoiceConfig,
    /// Incoming reference voice (Track B's rhythm after the divider).
    pub incoming: VoiceConfig,
}

impl Default for SingleBridgeConfig {
    fn default() -> Self {
        let reference = |label: &str, note: u8, pan: f64, entrance: f64, exit: f64| VoiceConfig {
            label: label.into(),
            rhythm: RhythmSpec::Straight,
            instrument: InstrumentSpec::square(),
            pitch: PitchSpec::Fixed { note },
            gain_db: -12.0,
            pan,
            accent_mode: AccentMode::None,
            entrance,
            exit,
            fade_in: 1.0,
            fade_out: 2.0,
            ..VoiceConfig::primary_default()
        };
        SingleBridgeConfig {
            subdivision_a: 3,
            subdivisions_b: vec![1, 2, 3, 4, 6, 8],
            incoming_divider: 2,
            use_components: true,
            max_steps: 64,
            pulses: None,
            base_steps: None,
            steps: None,
            cycle_seconds: None,
            grid_offset: 5,
            rotation: 0,
            phase_seconds: 0.0,
            entry_overlap: 8.0,
            exit_overlap: 0.0,
            gating: GatingConfig::default(),
            match_note: true,
            follow_tracks: false,
            follow_notes: 3,
            follow_pattern: true,
            note_change: 1.0,
            density: BridgeDensity::Reference,
            density_bpm: 140.0,
            fill_mode: FillMode::Complement,
            fill_under_tracks: 0.4,
            pick_from_tracks: false,
            // Outgoing reference: C4 while Track A leads.
            outgoing: reference("Outgoing reference", 60, -0.4, 0.0, 8.0),
            // Incoming reference: C3 from Track B's launch.
            incoming: reference("Incoming reference", 48, 0.4, 12.0, 16.0),
        }
    }
}

// ---------------------------------------------------------------------------
// Locks
// ---------------------------------------------------------------------------

/// Parameters the artist has locked; regeneration keeps them unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Locks {
    pub pulses: bool,
    pub steps: bool,
    pub rotation: bool,
    pub counter_ratio: bool,
    pub primary: bool,
    pub secondary: bool,
    pub instruments: bool,
    pub duration: bool,
    pub curve: bool,
    pub components: bool,
}

// ---------------------------------------------------------------------------
// Bar alignment
// ---------------------------------------------------------------------------

/// Bar alignment: the bridge's cycle start (12 o'clock on the rings) lines up
/// with each track's bar start.
///
/// Off, the bridge starts on any beat of Track A and Track B launches where
/// the timeline says. On:
/// - the bridge's first cycle starts on a bar start of Track A (single
///   bridge: its cycles are moved by at most half a bar of Track A);
/// - Track B's launch moves to the nearest cycle start (the morph: the
///   nearest one counted back in Track B's bars from the first cycle after
///   the morph), and its audio starts on its own nearest bar start, so Track
///   B's beat 1 enters exactly on a 12 o'clock. The morph's end-phase
///   correction is not used: Track B is moved instead of the grid.
///
/// Beat 1 is the analysed beat phase (downbeats are not detected), so each
/// track has a shift in beats for when the guess is wrong. The shifts also
/// move the bar marks when `align` is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BarsConfig {
    pub align: bool,
    /// Beats to move Track A's beat 1 by (+ = later).
    pub beat_shift_a: i32,
    /// Beats to move Track B's beat 1 by (+ = later).
    pub beat_shift_b: i32,
}

// ---------------------------------------------------------------------------
// Transition config
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransitionConfig {
    pub name: String,
    pub bpm_a: f64,
    pub bpm_b: f64,
    pub timeline: TimelineConfig,
    pub morph: MorphConfig,
    pub primary: VoiceConfig,
    pub secondary: VoiceConfig,
    pub counter: CounterConfig,
    pub locks: Locks,
    pub seed: u64,
    /// Bridge algorithm (single continuous Euclidean rhythm or the morph).
    pub algorithm: BridgeAlgorithm,
    /// Settings of the single Euclidean bridge.
    pub single: SingleBridgeConfig,
    /// Audition-only sidechain compression of Track A by the bridge.
    pub ducking: DuckingConfig,
    /// Lining the bridge's cycles up with the tracks' bars.
    pub bars: BarsConfig,
}

/// Sidechain compression ("ducking") of the source tracks, keyed by the
/// bridge, in the audition mix only (Track A in `Full` and `TrackABridge`,
/// Track B in `Full` and `TrackBBridge`). The source files are never changed.
/// Whenever the bridge's level is above `threshold_db`, a track is turned
/// down by `(level − threshold) · (1 − 1/ratio)` dB, capped at its own depth
/// (`depth_a_db`, `depth_b_db`; 0 = off for that track). The detector is
/// shared and looks `lookahead_ms` ahead so the bridge's transients are not
/// masked.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DuckingConfig {
    /// Largest gain reduction of Track A in dB (0 = off).
    pub depth_a_db: f64,
    /// Largest gain reduction of Track B in dB (0 = off).
    pub depth_b_db: f64,
    /// Bridge level (dBFS, peak) above which a track is turned down.
    pub threshold_db: f64,
    /// Compression ratio (≥ 1).
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub lookahead_ms: f64,
}

impl Default for DuckingConfig {
    fn default() -> Self {
        DuckingConfig { depth_a_db: 0.0, depth_b_db: 0.0, threshold_db: -30.0, ratio: 4.0, attack_ms: 5.0, release_ms: 180.0, lookahead_ms: 5.0 }
    }
}

impl DuckingConfig {
    /// Whether a reduction of up to `depth_db` does anything.
    pub fn is_active(&self, depth_db: f64) -> bool {
        depth_db.is_finite() && depth_db > 0.0 && self.ratio.is_finite() && self.ratio > 1.0
    }

    pub fn validate(&self) -> RbResult<()> {
        let finite = [self.depth_a_db, self.depth_b_db, self.threshold_db, self.ratio, self.attack_ms, self.release_ms, self.lookahead_ms]
            .iter()
            .all(|v| v.is_finite());
        if !finite {
            return Err(RbError::invalid("ducking values must be finite"));
        }
        if !(0.0..=60.0).contains(&self.depth_a_db) || !(0.0..=60.0).contains(&self.depth_b_db) {
            return Err(RbError::invalid("ducking depths must be 0..60 dB"));
        }
        if self.ratio < 1.0 {
            return Err(RbError::invalid("ducking.ratio must be at least 1"));
        }
        if self.attack_ms < 0.0 || self.release_ms < 0.0 || !(0.0..=100.0).contains(&self.lookahead_ms) {
            return Err(RbError::invalid("ducking attack/release must be ≥ 0 and lookahead 0..100 ms"));
        }
        Ok(())
    }
}

impl Default for TransitionConfig {
    fn default() -> Self {
        TransitionConfig::demo(120.0, 170.0)
    }
}

impl TransitionConfig {
    /// The brief's synthetic demonstration defaults. Frequencies are left to
    /// the composer (selected components / subdivisions) unless overridden.
    pub fn demo(bpm_a: f64, bpm_b: f64) -> Self {
        TransitionConfig {
            name: format!("{bpm_a:.0} → {bpm_b:.0} BPM bridge"),
            bpm_a,
            bpm_b,
            timeline: TimelineConfig::default(),
            morph: MorphConfig::default(),
            primary: VoiceConfig::primary_default(),
            secondary: VoiceConfig::secondary_default(),
            counter: CounterConfig::default(),
            locks: Locks::default(),
            seed: 1,
            algorithm: BridgeAlgorithm::default(),
            single: SingleBridgeConfig::default(),
            ducking: DuckingConfig::default(),
            bars: BarsConfig::default(),
        }
    }

    /// The single-bridge demonstration defaults: the bridge is the primary
    /// voice, a square-wave synth on C3, playing through the whole transition.
    /// The single-bridge demonstration, reproducing the Strudel arrangement in
    /// cycles of four Track A beats (2 s at 120 BPM): 50 cycles in all, bridge
    /// from cycle 8 to 42, Track A until cycle 24, Track B from cycle 28, a
    /// 4-cycle entry overlap and an immediate exit handover. The source tracks
    /// do not overlap: the bridge carries the music between them.
    pub fn single_bridge_demo(bpm_a: f64, bpm_b: f64) -> Self {
        let mut c = TransitionConfig::demo(bpm_a, bpm_b);
        let cyc = if bpm_a > 0.0 { 240.0 / bpm_a } else { 2.0 };
        c.algorithm = BridgeAlgorithm::SingleEuclidean;
        let pre = 8.0 * cyc;
        let dur = 34.0 * cyc;
        let tl = &mut c.timeline;
        tl.pre_roll = pre;
        tl.duration = dur;
        tl.post_roll = 8.0 * cyc;
        // Track A's end lines up with its fade-out (the default placement).
        tl.a_transition_time = None;
        tl.b_start_time = 0.0;
        tl.b_launch = 20.0 * cyc; // cycle 28
        tl.morph_start = 0.0;
        tl.morph_end = dur;
        // Track A plays until cycle 24 (a 1 s fade at its end); Track B from its launch.
        tl.gain_a = Envelope::new(&[(-pre, 1.0), (16.0 * cyc - 1.0, 1.0), (16.0 * cyc, 0.0)]);
        tl.gain_b = Envelope::new(&[(20.0 * cyc, 1.0)]);
        c.primary.label = "Euclidean bridge".into();
        c.primary.instrument = InstrumentSpec::square();
        c.primary.pitch = PitchSpec::Fixed { note: 48 };
        c.primary.accent_mode = AccentMode::None;
        c.primary.auto_phase = false;
        c.primary.entrance = 0.0;
        c.primary.exit = dur;
        c.primary.fade_in = 0.0;
        c.primary.fade_out = 0.0;
        // The fill: a hi-hat on the bridge's own grid, for as long as the bridge plays.
        c.secondary.enabled = true;
        c.secondary.label = "Hi-hat fill".into();
        c.secondary.instrument = InstrumentSpec::hi_hat();
        c.secondary.pitch = PitchSpec::Percussion { note: 42 };
        c.secondary.accent_mode = AccentMode::None;
        c.secondary.auto_phase = false;
        c.secondary.entrance = 0.0;
        c.secondary.exit = dur;
        c.secondary.fade_in = 2.0 * cyc;
        c.secondary.fade_out = 2.0 * cyc;
        c.single.entry_overlap = 4.0 * cyc;
        c.single.exit_overlap = 0.0;
        c.single.outgoing.entrance = -pre;
        c.single.outgoing.fade_in = 0.0;
        c.single.outgoing.fade_out = 0.0;
        c.single.incoming.exit = dur + 8.0 * cyc;
        c.single.incoming.fade_in = 0.0;
        c.single.incoming.fade_out = 0.0;
        c
    }

    /// Length of synthetic demo tracks needed by this config: Track A until its
    /// gain envelope ends, Track B from its launch to the end of the audition.
    pub fn demo_track_lengths(&self) -> (f64, f64) {
        let tl = &self.timeline;
        let a_end = tl.abs(tl.gain_a.end_of_sound().unwrap_or(tl.duration + tl.post_roll));
        let a_len = (a_end - tl.a_time_at_timeline_zero(None).min(0.0)).max(8.0);
        let b_len = (tl.total_duration() - tl.b_launch_abs()).max(8.0) + tl.b_start_time;
        (a_len, b_len)
    }

    pub fn validate(&self) -> RbResult<()> {
        if !(self.bpm_a.is_finite() && self.bpm_a > 0.0 && self.bpm_b.is_finite() && self.bpm_b > 0.0) {
            return Err(RbError::invalid("bpm_a and bpm_b must be positive"));
        }
        self.timeline.validate()?;
        self.primary.validate("primary")?;
        self.secondary.validate("secondary")?;
        self.ducking.validate()?;
        if self.morph.min_steps == 0 || self.morph.min_steps > 128 {
            return Err(RbError::invalid("morph.min_steps must be 1..128"));
        }
        if !(self.morph.bar_beats > 0.0) {
            return Err(RbError::invalid("morph.bar_beats must be positive"));
        }
        Ok(())
    }

    /// Settings that follow from others: a hi-hat is always unpitched
    /// percussion (MIDI note 42, closed hi-hat, unless already percussion).
    pub fn normalize(&mut self) {
        for v in [&mut self.primary, &mut self.secondary, &mut self.single.outgoing, &mut self.single.incoming] {
            if v.instrument.kind == InstrumentKind::HiHat && !matches!(v.pitch, PitchSpec::Percussion { .. }) {
                v.pitch = PitchSpec::Percussion { note: HI_HAT_MIDI_NOTE };
            }
        }
    }

    /// Copy of the config with `normalize` applied.
    pub fn normalized(&self) -> TransitionConfig {
        let mut c = self.clone();
        c.normalize();
        c
    }

    pub fn voice(&self, id: crate::types::VoiceId) -> Option<&VoiceConfig> {
        match id {
            crate::types::VoiceId::Primary => Some(&self.primary),
            crate::types::VoiceId::Secondary => Some(&self.secondary),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Export and audition
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportOrigin {
    /// Stem/MIDI t = 0 is the transition start (Track A time `a_transition_time`).
    TransitionStart,
    /// Stem/MIDI t = 0 is the start of the audition pre-roll.
    AuditionStart,
}

impl Default for ExportOrigin {
    fn default() -> Self {
        ExportOrigin::TransitionStart
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct TempoPoint {
    /// Seconds from the export origin.
    pub time: f64,
    pub bpm: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MidiTimingMode {
    /// Whole bridge encoded against one host BPM (`None` = Track A's BPM).
    FixedHostTempo { bpm: Option<f64> },
    /// Event times converted through the intended host tempo changes
    /// (`None` = linear ramp A→B over the morph window).
    TempoMap { points: Option<Vec<TempoPoint>> },
    /// No MIDI timing conversion is meaningful; use the rendered stems with Warp off.
    AbsoluteAudio,
}

impl Default for MidiTimingMode {
    fn default() -> Self {
        MidiTimingMode::FixedHostTempo { bpm: None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportConfig {
    pub sample_rate: u32,
    pub bits: u16,
    pub origin: ExportOrigin,
    /// Also write `Audition_Mix.wav` (contains source audio; clearly separate).
    pub include_audition_mix: bool,
    pub midi_mode: MidiTimingMode,
    pub ppqn: u16,
    pub strudel: bool,
    /// Also write the combined multitrack MIDI file.
    pub combined_midi: bool,
}

impl Default for ExportConfig {
    fn default() -> Self {
        ExportConfig {
            sample_rate: 48_000,
            bits: 24,
            origin: ExportOrigin::TransitionStart,
            include_audition_mix: false,
            midi_mode: MidiTimingMode::FixedHostTempo { bpm: None },
            ppqn: 960,
            strudel: true,
            combined_midi: true,
        }
    }
}

/// What the audition player renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MixMode {
    TrackA,
    TrackB,
    Crossfade,
    Primary,
    Secondary,
    Bridge,
    Full,
    /// Track A as placed, plus the bridge voice.
    TrackABridge,
    /// Track B as placed, plus the bridge voice.
    TrackBBridge,
}

impl Default for MixMode {
    fn default() -> Self {
        MixMode::Full
    }
}

impl MixMode {
    pub const ALL: [MixMode; 9] = [
        MixMode::TrackA,
        MixMode::TrackB,
        MixMode::Crossfade,
        MixMode::Primary,
        MixMode::Secondary,
        MixMode::Bridge,
        MixMode::Full,
        MixMode::TrackABridge,
        MixMode::TrackBBridge,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            MixMode::TrackA => "Track A alone",
            MixMode::TrackB => "Track B alone",
            MixMode::Crossfade => "Conventional crossfade",
            MixMode::Primary => "Primary bridge alone",
            MixMode::Secondary => "Secondary bridge alone",
            MixMode::Bridge => "Combined bridge",
            MixMode::Full => "Complete transition",
            MixMode::TrackABridge => "Track A with the bridge",
            MixMode::TrackBBridge => "Track B with the bridge",
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            MixMode::TrackA => "track_a",
            MixMode::TrackB => "track_b",
            MixMode::Crossfade => "crossfade",
            MixMode::Primary => "primary",
            MixMode::Secondary => "secondary",
            MixMode::Bridge => "bridge",
            MixMode::Full => "full",
            MixMode::TrackABridge => "track_a_bridge",
            MixMode::TrackBBridge => "track_b_bridge",
        }
    }
    pub fn from_name(n: &str) -> Option<MixMode> {
        MixMode::ALL.iter().copied().find(|m| m.name() == n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_validate() {
        let c = TransitionConfig::default();
        c.validate().unwrap();
        assert_eq!(c.timeline.total_duration(), 32.0);
        assert_eq!(c.timeline.transition_start(), 8.0);
        assert_eq!(c.timeline.morph_window_abs(), (13.0, 20.0));
        assert_eq!(c.timeline.b_launch_abs(), 20.0);
    }

    #[test]
    fn invalid_configs_are_rejected() {
        let mut c = TransitionConfig::default();
        c.timeline.morph_end = 3.0;
        assert!(c.validate().is_err());
        let mut c = TransitionConfig::default();
        c.primary.rhythm = RhythmSpec::FixedEuclidean { pulses: 9, steps: 8, rotation: 0 };
        assert!(c.validate().is_err());
        let mut c = TransitionConfig::default();
        c.bpm_b = 0.0;
        assert!(c.validate().is_err());
    }

    #[test]
    fn track_time_mapping() {
        let t = TimelineConfig::default();
        // Track A of 100 s, fading out 14 s after the transition start: the
        // transition starts at 86 s so A's end meets the end of its fade.
        assert_eq!(t.a_transition_time(Some(100.0)), 86.0);
        assert_eq!(t.a_to_timeline(86.0, Some(100.0)), 8.0);
        assert_eq!(t.b_to_timeline(0.0), 20.0);
        // Last 16 beats of A at 120 BPM (8 s), first 16 beats of B.
        let ra = t.analysis_region_a(Some(100.0), 120.0);
        assert_eq!((ra.start, ra.end), (92.0, 100.0));
        let rb = t.analysis_region_b(Some(10.0), 120.0);
        assert_eq!((rb.start, rb.end), (0.0, 8.0));
        let rb = t.analysis_region_b(Some(100.0), 170.0);
        assert!((rb.end - 16.0 * 60.0 / 170.0).abs() < 1e-9);
        // Very fast tempo: never shorter than the minimum.
        let rb = t.analysis_region_b(Some(100.0), 400.0);
        assert_eq!(rb.end, MIN_DEFAULT_ANALYSIS_SECONDS);
        // Short track A: transition time clamps at 0.
        assert_eq!(t.a_transition_time(Some(5.0)), 0.0);
    }

    #[test]
    fn partial_json_fills_defaults() {
        let c: TransitionConfig = serde_json::from_str(r#"{"bpm_b": 145, "primary": {"gain_db": -3}}"#).unwrap();
        assert_eq!(c.bpm_a, 120.0);
        assert_eq!(c.bpm_b, 145.0);
        assert_eq!(c.primary.gain_db, -3.0);
        assert_eq!(c.primary.velocity, 100);
        let json = serde_json::to_string(&c).unwrap();
        let back: TransitionConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(c, back);
    }

    #[test]
    fn counter_ratio_values() {
        assert!((Ratio::default().value() - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(Ratio::new(3, 0).den, 1);
        assert_eq!(MixMode::from_name("bridge"), Some(MixMode::Bridge));
        assert!(scale_intervals("minor").is_some());
    }
}
