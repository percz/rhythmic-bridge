//! Shared data types: detected rhythmic components, patterns, scheduled
//! events, analysis results, relationships, candidates and the transition plan.

use crate::config::TransitionConfig;
use crate::subdivision::{PhraseMatch, SimpleRatio};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Sources and regions
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackId {
    A,
    B,
}

impl Default for TrackId {
    fn default() -> Self {
        TrackId::A
    }
}

impl TrackId {
    pub fn label(&self) -> &'static str {
        match self {
            TrackId::A => "Track A",
            TrackId::B => "Track B",
        }
    }
    pub fn other(&self) -> TrackId {
        match self {
            TrackId::A => TrackId::B,
            TrackId::B => TrackId::A,
        }
    }
    pub fn short(&self) -> &'static str {
        match self {
            TrackId::A => "A",
            TrackId::B => "B",
        }
    }
}

/// Where a component came from: a track and optionally a stem name
/// ("drums", "bass", ...) when the user imported separated stems.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SourceRef {
    pub track: TrackId,
    pub stem: Option<String>,
}

impl SourceRef {
    pub fn track(track: TrackId) -> Self {
        Self { track, stem: None }
    }
    pub fn stem(track: TrackId, stem: impl Into<String>) -> Self {
        Self { track, stem: Some(stem.into()) }
    }
    pub fn label(&self) -> String {
        match &self.stem {
            Some(s) => format!("{} / {}", self.track.label(), s),
            None => self.track.label().to_string(),
        }
    }
}

/// A time region in a track's own time, seconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Region {
    pub start: f64,
    pub end: f64,
}

impl Region {
    pub fn new(start: f64, end: f64) -> Self {
        Self { start: start.min(end), end: end.max(start) }
    }
    pub fn len(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
    pub fn is_empty(&self) -> bool {
        self.len() <= 0.0
    }
    pub fn contains(&self, t: f64) -> bool {
        t >= self.start && t < self.end
    }
    /// Clip to `[0, duration]`.
    pub fn clamp_to(&self, duration: f64) -> Region {
        let s = self.start.clamp(0.0, duration.max(0.0));
        let e = self.end.clamp(s, duration.max(0.0));
        Region { start: s, end: e }
    }
}

// ---------------------------------------------------------------------------
// Frequency bands
// ---------------------------------------------------------------------------

/// A descriptive audible-frequency region. These are not instrument
/// classifications; the labels only describe what usually lives there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Band {
    pub id: String,
    pub label: String,
    pub low_hz: f64,
    pub high_hz: f64,
}

impl Default for Band {
    fn default() -> Self {
        Band { id: "full".into(), label: "Full band".into(), low_hz: 20.0, high_hz: 11_025.0 }
    }
}

impl Band {
    pub fn new(id: &str, label: &str, low_hz: f64, high_hz: f64) -> Self {
        Band { id: id.into(), label: label.into(), low_hz, high_hz }
    }
}

/// The initial six regions from section 7 of the brief (upper edge is the
/// 22.05 kHz analysis Nyquist).
pub fn default_bands() -> Vec<Band> {
    vec![
        Band::new("kick", "Kick / sub-bass", 20.0, 100.0),
        Band::new("bass", "Bass / low percussion", 100.0, 300.0),
        Band::new("mid", "Mid-frequency instruments", 300.0, 1_000.0),
        Band::new("synth", "Synth sequences / percussion", 1_000.0, 4_000.0),
        Band::new("transient", "High-frequency transients", 4_000.0, 8_000.0),
        Band::new("hats", "Hi-hats / high textures", 8_000.0, 11_025.0),
    ]
}

// ---------------------------------------------------------------------------
// Rhythmic components
// ---------------------------------------------------------------------------

/// Approximate relationship between a rhythmic frequency and the beat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BpmRelation {
    pub bpm: f64,
    /// `frequency / (bpm / 60)`; 2.0 = eighth notes, 3.0 = eighth-note triplets.
    pub pulses_per_beat: f64,
    pub label: String,
}

impl BpmRelation {
    pub fn describe(frequency_hz: f64, bpm: f64) -> BpmRelation {
        let beat_hz = bpm / 60.0;
        let ppb = if beat_hz > 0.0 { frequency_hz / beat_hz } else { 0.0 };
        let named: [(f64, &str); 12] = [
            (0.25, "one per bar (4 beats)"),
            (0.5, "half notes (every 2 beats)"),
            (2.0 / 3.0, "dotted quarters"),
            (0.75, "dotted eighths"),
            (1.0, "quarter notes (the beat)"),
            (1.5, "dotted eighths against the beat (3 per 2 beats)"),
            (2.0, "eighth notes"),
            (3.0, "eighth-note triplets"),
            (4.0, "sixteenth notes"),
            (6.0, "sixteenth-note triplets"),
            (8.0, "thirty-second notes"),
            (1.25, "5 per 4 beats"),
        ];
        let mut best: Option<(f64, &str)> = None;
        for (ratio, name) in named {
            if ppb <= 0.0 {
                break;
            }
            let dev = (ppb / ratio).log2().abs();
            if dev < 0.06 && best.map(|(d, _)| dev < d).unwrap_or(true) {
                best = Some((dev, name));
            }
        }
        let label = match best {
            Some((_, name)) => name.to_string(),
            None if ppb > 0.0 => format!("{ppb:.2} pulses per beat"),
            None => "unrelated".to_string(),
        };
        BpmRelation { bpm, pulses_per_beat: ppb, label }
    }
}

/// A detected (or manually defined) rhythmic periodicity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RhythmicComponent {
    pub id: String,
    pub source: SourceRef,
    /// Band id (see `default_bands`) or "manual" / "known".
    pub band: String,
    /// Human-readable description, e.g. "4.00 Hz — percussion".
    pub label: String,
    pub frequency_hz: f64,
    pub period_ms: f64,
    /// Offset in seconds, from the analysis region start, of one pulse
    /// (within `[0, period)`).
    pub phase_seconds: f64,
    /// Detected onset timestamps in seconds from the analysis region start.
    pub onsets: Vec<f64>,
    /// Peak strength relative to the strongest peak in the track (0..1).
    pub strength: f64,
    /// Detection confidence (0..1): persistence across windows × prominence.
    pub confidence: f64,
    /// Seconds (region-relative) over which the rhythm was observed.
    pub time_range: Region,
    pub bpm_relation: Option<BpmRelation>,
    /// Optional repeated accent pattern over one virtual bar, step weights 0..1.
    pub accent_pattern: Option<Vec<f32>>,
    /// Set when this looks like a harmonic of another component in the same band.
    pub harmonic_of: Option<String>,
    /// True when the user entered it by hand.
    pub manual: bool,
}

impl Default for RhythmicComponent {
    fn default() -> Self {
        RhythmicComponent {
            id: String::new(),
            source: SourceRef::default(),
            band: "manual".into(),
            label: String::new(),
            frequency_hz: 2.0,
            period_ms: 500.0,
            phase_seconds: 0.0,
            onsets: Vec::new(),
            strength: 1.0,
            confidence: 1.0,
            time_range: Region::default(),
            bpm_relation: None,
            accent_pattern: None,
            harmonic_of: None,
            manual: false,
        }
    }
}

impl RhythmicComponent {
    pub fn new(id: impl Into<String>, source: SourceRef, band: impl Into<String>, frequency_hz: f64) -> Self {
        let band = band.into();
        let mut c = RhythmicComponent {
            id: id.into(),
            source,
            band: band.clone(),
            frequency_hz,
            period_ms: if frequency_hz > 0.0 { 1000.0 / frequency_hz } else { 0.0 },
            ..Default::default()
        };
        c.label = format!("{frequency_hz:.2} Hz — {band}");
        c
    }

    pub fn period_seconds(&self) -> f64 {
        if self.frequency_hz > 0.0 {
            1.0 / self.frequency_hz
        } else {
            f64::INFINITY
        }
    }

    pub fn equivalent_bpm(&self) -> f64 {
        self.frequency_hz * 60.0
    }

    /// Idealised pulse times `offset + phase + k·period` inside `window`
    /// (both in the same clock as `offset`, i.e. the caller adds the region
    /// start / timeline mapping).
    pub fn pulse_times(&self, offset: f64, window: (f64, f64)) -> Vec<f64> {
        let p = self.period_seconds();
        if !p.is_finite() || p <= 0.0 || window.1 <= window.0 {
            return Vec::new();
        }
        let base = offset + self.phase_seconds;
        let k0 = ((window.0 - base) / p).floor() as i64;
        let mut out = Vec::new();
        let mut k = k0;
        loop {
            let t = base + k as f64 * p;
            if t >= window.1 {
                break;
            }
            if t >= window.0 {
                out.push(t);
            }
            k += 1;
            if out.len() > 100_000 {
                break;
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub active: bool,
    pub accent: bool,
    /// Per-step velocity scale 0..1 (1 = full).
    pub velocity: f32,
    /// Overall level 0..1 of the step's note, applied to its final velocity
    /// (1 = full). Smooth pattern changes use it to soften a note in its
    /// last cycle before it leaves and its first after it arrives.
    pub level: f32,
}

impl Default for Step {
    fn default() -> Self {
        Step { active: false, accent: false, velocity: 1.0, level: 1.0 }
    }
}

impl Step {
    pub fn on() -> Step {
        Step { active: true, ..Default::default() }
    }
    pub fn off() -> Step {
        Step::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PatternKind {
    Euclidean { pulses: u32, steps: u32, rotation: i32 },
    /// Every step is a pulse (N = K): evenly spaced at the cycle frequency.
    Straight { pulses: u32 },
    Extracted { component_id: String },
    Polymetric { pulses: u32, steps: u32, beats: f64 },
    Custom,
}

impl Default for PatternKind {
    fn default() -> Self {
        PatternKind::Custom
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Pattern {
    pub steps: Vec<Step>,
    pub kind: PatternKind,
}

impl Pattern {
    pub fn from_bools(bools: &[bool], kind: PatternKind) -> Pattern {
        Pattern { steps: bools.iter().map(|&b| if b { Step::on() } else { Step::off() }).collect(), kind }
    }

    pub fn empty(steps: usize) -> Pattern {
        Pattern { steps: vec![Step::off(); steps], kind: PatternKind::Custom }
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn pulses(&self) -> u32 {
        self.steps.iter().filter(|s| s.active).count() as u32
    }

    pub fn active_indices(&self) -> Vec<usize> {
        self.steps.iter().enumerate().filter(|(_, s)| s.active).map(|(i, _)| i).collect()
    }

    pub fn bools(&self) -> Vec<bool> {
        self.steps.iter().map(|s| s.active).collect()
    }

    pub fn is_euclidean(&self) -> bool {
        matches!(self.kind, PatternKind::Euclidean { .. })
    }

    /// Toggle a step. A modified Euclidean pattern becomes a custom pattern.
    pub fn set_step(&mut self, index: usize, active: bool) {
        if let Some(s) = self.steps.get_mut(index) {
            if s.active != active {
                s.active = active;
                if !active {
                    s.accent = false;
                }
                self.kind = PatternKind::Custom;
            }
        }
    }

    pub fn set_accent(&mut self, index: usize, accent: bool) {
        if let Some(s) = self.steps.get_mut(index) {
            s.accent = accent && s.active;
        }
    }

    pub fn describe(&self) -> String {
        match &self.kind {
            PatternKind::Euclidean { pulses, steps, rotation } => {
                if *rotation == 0 {
                    format!("E({pulses},{steps})")
                } else {
                    format!("E({pulses},{steps}) rot {rotation}")
                }
            }
            PatternKind::Straight { pulses } => format!("straight {pulses}"),
            PatternKind::Extracted { component_id } => format!("extracted {}/{} from {component_id}", self.pulses(), self.len()),
            PatternKind::Polymetric { pulses, steps, beats } => format!("poly {pulses}/{steps} over {beats} beats"),
            PatternKind::Custom => format!("custom {}/{}", self.pulses(), self.len()),
        }
    }

    /// Text form such as `x..x..x.`.
    pub fn ascii(&self) -> String {
        self.steps
            .iter()
            .map(|s| if s.accent { 'X' } else if s.active { 'x' } else { '.' })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Events and cycles
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceId {
    Primary,
    Secondary,
    /// Click track reproducing the selected Track A component (display/audition only).
    SourceA,
    /// Click track reproducing the selected Track B component (display/audition only).
    SourceB,
}

impl Default for VoiceId {
    fn default() -> Self {
        VoiceId::Primary
    }
}

impl VoiceId {
    pub fn label(&self) -> &'static str {
        match self {
            VoiceId::Primary => "Primary bridge voice",
            VoiceId::Secondary => "Secondary bridge voice",
            VoiceId::SourceA => "Track A rhythm",
            VoiceId::SourceB => "Track B rhythm",
        }
    }
    pub fn is_bridge(&self) -> bool {
        matches!(self, VoiceId::Primary | VoiceId::Secondary)
    }
}

/// One scheduled note in absolute timeline seconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteEvent {
    pub voice: VoiceId,
    pub time: f64,
    pub duration: f64,
    pub note: u8,
    pub velocity: u8,
    pub accent: bool,
    pub cycle: u32,
    pub step: u32,
}

impl Default for NoteEvent {
    fn default() -> Self {
        NoteEvent { voice: VoiceId::Primary, time: 0.0, duration: 0.1, note: 60, velocity: 100, accent: false, cycle: 0, step: 0 }
    }
}

/// One cycle of a voice: the pattern that was active, when, and the morph
/// parameters that produced it. This is what the visualisation draws.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CycleInfo {
    pub voice: VoiceId,
    pub index: u32,
    pub start: f64,
    pub duration: f64,
    pub pattern: Pattern,
    pub pulses: u32,
    pub steps: u32,
    pub rotation: i32,
    pub frequency_hz: f64,
    pub virtual_bpm: f64,
    /// Morph progress (curve-shaped) at the cycle start.
    pub progress: f64,
    /// Master phase (pulses) at the cycle start.
    pub phase_start: f64,
}

impl Default for CycleInfo {
    fn default() -> Self {
        CycleInfo {
            voice: VoiceId::Primary,
            index: 0,
            start: 0.0,
            duration: 1.0,
            pattern: Pattern::default(),
            pulses: 0,
            steps: 0,
            rotation: 0,
            frequency_hz: 0.0,
            virtual_bpm: 0.0,
            progress: 0.0,
            phase_start: 0.0,
        }
    }
}

impl CycleInfo {
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }
    pub fn contains(&self, t: f64) -> bool {
        t >= self.start && t < self.end()
    }
    pub fn step_duration(&self) -> f64 {
        if self.steps == 0 {
            self.duration
        } else {
            self.duration / self.steps as f64
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct VoiceEvents {
    pub voice: VoiceId,
    pub events: Vec<NoteEvent>,
    pub cycles: Vec<CycleInfo>,
}

impl VoiceEvents {
    pub fn new(voice: VoiceId) -> Self {
        VoiceEvents { voice, events: Vec::new(), cycles: Vec::new() }
    }

    pub fn cycle_at(&self, t: f64) -> Option<&CycleInfo> {
        self.cycles.iter().find(|c| c.contains(t))
    }

    pub fn events_between(&self, t0: f64, t1: f64) -> impl Iterator<Item = &NoteEvent> {
        self.events.iter().filter(move |e| e.time >= t0 && e.time < t1)
    }

    pub fn first_time(&self) -> Option<f64> {
        self.events.first().map(|e| e.time)
    }

    pub fn last_end(&self) -> Option<f64> {
        self.events.iter().map(|e| e.time + e.duration).fold(None, |m, t| Some(m.map_or(t, |m: f64| m.max(t))))
    }
}

// ---------------------------------------------------------------------------
// Analysis results
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct BpmCandidate {
    pub bpm: f64,
    pub score: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BpmEstimate {
    pub bpm: f64,
    pub confidence: f64,
    /// Seconds from the region start to a beat.
    pub beat_phase_seconds: f64,
    pub candidates: Vec<BpmCandidate>,
}

/// Rhythmic-frequency spectrum (x axis in Hz of *rhythm*, not audio).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RhythmSpectrum {
    pub frequencies_hz: Vec<f32>,
    /// Normalised 0..1 within the band.
    pub magnitudes: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SpectrumPeak {
    pub frequency_hz: f64,
    pub magnitude: f64,
    pub component_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BandAnalysis {
    pub band: Band,
    /// Frames per second of the envelopes below.
    pub frame_rate: f64,
    /// Positive spectral flux / onset envelope, normalised 0..1.
    pub onset_envelope: Vec<f32>,
    /// Log energy per frame in dB (relative).
    pub energy_db: Vec<f32>,
    /// Significant transient timestamps, seconds from the region start.
    pub onsets: Vec<f64>,
    pub spectrum: RhythmSpectrum,
    pub peaks: Vec<SpectrumPeak>,
    /// Fraction of frames with meaningful energy (0..1); low means the band is silent.
    pub activity: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ChromaSummary {
    /// 12 pitch-class energies, C first, normalised to sum 1.
    pub chroma: Vec<f32>,
    pub key: Option<String>,
    pub key_confidence: f64,
    /// Suggested MIDI notes (one octave around 60) that fit the estimated key.
    pub suggested_notes: Vec<u8>,
    pub suggested_scale: Option<String>,
    /// The strongest pitch class at each step of the track's own beat grid,
    /// folded over a few bars (needs a BPM estimate).
    pub pattern: Option<NotePattern>,
}

/// A track's note pattern: the strongest pitch class at each step of its
/// beat grid, folded over `steps.len()` steps (a whole number of bars).
/// Step `i` covers region time `origin_seconds + (i + k · len) · step_seconds`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NotePattern {
    /// Pitch class (0 = C) per step; `None` where no note stands out.
    pub steps: Vec<Option<u8>>,
    /// Share (0..1) of the step's pitch energy in its strongest class.
    pub confidence: Vec<f32>,
    pub steps_per_beat: u32,
    pub step_seconds: f64,
    /// Seconds from the region start to the start of step 0 (a beat).
    pub origin_seconds: f64,
}

impl NotePattern {
    /// The pitch class at `seconds` from the region start (any time: the
    /// pattern repeats), or `None` where no note stands out.
    pub fn pitch_class_at(&self, seconds: f64) -> Option<u8> {
        let len = self.steps.len();
        if len == 0 || !(self.step_seconds > 0.0) || !seconds.is_finite() {
            return None;
        }
        let i = ((seconds - self.origin_seconds) / self.step_seconds + 1e-6).floor() as i64;
        self.steps[i.rem_euclid(len as i64) as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AnalysisResult {
    pub source: SourceRef,
    pub region: Region,
    pub analysis_sample_rate: u32,
    pub bpm: Option<BpmEstimate>,
    pub components: Vec<RhythmicComponent>,
    pub bands: Vec<BandAnalysis>,
    /// True when no confident periodicity was found; the user should define a rhythm manually.
    pub insufficient_rhythm: bool,
    pub messages: Vec<String>,
    pub chroma: Option<ChromaSummary>,
    /// True when the components come from known synthetic parameters rather than audio analysis.
    pub known_parameters: bool,
}

impl AnalysisResult {
    pub fn component(&self, id: &str) -> Option<&RhythmicComponent> {
        self.components.iter().find(|c| c.id == id)
    }

    /// Strongest non-harmonic component, if any.
    pub fn strongest(&self) -> Option<&RhythmicComponent> {
        self.components
            .iter()
            .filter(|c| c.harmonic_of.is_none())
            .max_by(|a, b| (a.strength * a.confidence).partial_cmp(&(b.strength * b.confidence)).unwrap_or(std::cmp::Ordering::Equal))
    }

    pub fn bpm_value(&self) -> Option<f64> {
        self.bpm.as_ref().map(|b| b.bpm)
    }
}

// ---------------------------------------------------------------------------
// Relationships and candidates
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Relationship {
    pub id: String,
    pub component_a: String,
    pub component_b: String,
    pub freq_a: f64,
    pub freq_b: f64,
    pub ratio: f64,
    pub log_distance: f64,
    pub relative_difference: f64,
    pub simple_ratio: Option<SimpleRatio>,
    pub phrase: Option<PhraseMatch>,
    /// 0..1, how well the two components' onset grids can be aligned.
    pub phase_score: f64,
    /// 0..1, similarity of accent patterns (None-equivalent = 0.5 when unknown).
    pub accent_score: f64,
    pub confidence: f64,
    pub score: f64,
    pub explanation: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateCategory {
    ClosestFrequency,
    PhaseCompatible,
    Polyrhythmic,
    PhraseDuration,
    MinimalPercussive,
    Manual,
    /// Single bridge: same relationship, different step count (grid offset).
    GridVariation,
    /// Single bridge: same pattern, different rotation.
    RotationVariation,
    /// Single bridge: a shorter approximate relationship.
    ShorterRelationship,
}

impl Default for CandidateCategory {
    fn default() -> Self {
        CandidateCategory::Manual
    }
}

impl CandidateCategory {
    pub fn label(&self) -> &'static str {
        match self {
            CandidateCategory::ClosestFrequency => "Closest secondary frequency",
            CandidateCategory::PhaseCompatible => "Strongest phase-compatible",
            CandidateCategory::Polyrhythmic => "Polyrhythmic relationship",
            CandidateCategory::PhraseDuration => "Common phrase duration",
            CandidateCategory::MinimalPercussive => "Minimal percussive bridge",
            CandidateCategory::Manual => "Manual",
            CandidateCategory::GridVariation => "Independent grid",
            CandidateCategory::RotationVariation => "Rotation",
            CandidateCategory::ShorterRelationship => "Shorter relationship",
        }
    }
}

/// Interpretable heuristic score. `None` features were unavailable and the
/// remaining weights were renormalised. Not a measure of musical quality.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ScoreBreakdown {
    pub rhythmic: Option<f64>,
    pub phase: Option<f64>,
    pub accent: Option<f64>,
    pub energy: Option<f64>,
    pub harmonic: Option<f64>,
    /// `(feature, weight)` actually used after renormalisation.
    pub weights: Vec<(String, f64)>,
    pub total: f64,
}

impl ScoreBreakdown {
    /// Default weights from section 18 of the brief.
    pub const DEFAULT_WEIGHTS: [(&'static str, f64); 5] =
        [("rhythmic", 0.35), ("phase", 0.25), ("accent", 0.15), ("energy", 0.15), ("harmonic", 0.10)];

    /// Combine available features with renormalised weights.
    pub fn compute(rhythmic: Option<f64>, phase: Option<f64>, accent: Option<f64>, energy: Option<f64>, harmonic: Option<f64>) -> ScoreBreakdown {
        let feats = [rhythmic, phase, accent, energy, harmonic];
        let mut used = Vec::new();
        let mut sum_w = 0.0;
        for (i, (name, w)) in Self::DEFAULT_WEIGHTS.iter().enumerate() {
            if feats[i].is_some() {
                used.push((name.to_string(), *w));
                sum_w += w;
            }
        }
        let mut total = 0.0;
        if sum_w > 0.0 {
            for (name, w) in &mut used {
                let v = match name.as_str() {
                    "rhythmic" => rhythmic,
                    "phase" => phase,
                    "accent" => accent,
                    "energy" => energy,
                    _ => harmonic,
                }
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
                *w /= sum_w;
                total += v * *w;
            }
        }
        ScoreBreakdown { rhythmic, phase, accent, energy, harmonic, weights: used, total }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Candidate {
    pub id: String,
    pub category: CandidateCategory,
    pub title: String,
    pub explanation: String,
    pub score: f64,
    pub breakdown: ScoreBreakdown,
    pub relationship: Option<Relationship>,
    pub config: TransitionConfig,
    /// Descriptive metrics of a single-bridge candidate.
    pub metrics: Option<BridgeMetrics>,
}

/// Descriptive (not evaluative) metrics of a single Euclidean bridge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BridgeMetrics {
    pub pulses: u32,
    pub steps: u32,
    pub rotation: i32,
    /// Average pulse rate (Hz).
    pub average_hz: f64,
    /// Relative difference of the average rate from Track B's reference rate.
    pub frequency_error: f64,
    /// Fraction of bridge notes within the tolerance of a Track A reference tick.
    pub near_a: f64,
    /// Fraction of bridge notes within the tolerance of a Track B reference tick.
    pub near_b: f64,
    /// Tolerance used for `near_a` / `near_b` (seconds).
    pub tolerance: f64,
    /// Inter-onset intervals within one cycle: shortest, mean, longest (seconds).
    pub ioi_min: f64,
    pub ioi_mean: f64,
    pub ioi_max: f64,
    /// Distinct inter-onset interval values (rounded to 1 ms).
    pub ioi_kinds: u32,
    /// Seconds before the pattern repeats.
    pub repeat_seconds: f64,
    /// 1 − max(near_a, near_b): how much the bridge has its own grid.
    pub independence: f64,
}

// ---------------------------------------------------------------------------
// Transition plan
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MorphSample {
    pub time: f64,
    pub progress: f64,
    pub bpm: f64,
    pub frequency_hz: f64,
    pub pulses: u32,
    pub steps: u32,
    pub cycle_duration: f64,
    pub phase: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Marker {
    pub time: f64,
    pub label: String,
    /// "stage", "voice", "morph", "track", "cycle"
    pub kind: String,
}

/// A suggested value for a control: a value that is musically meaningful,
/// with the reasons. `tags` name the reasons for the app (e.g. `"start"`,
/// `"fit_a"`, `"fit_b"`, `"grid_a"`, `"grid_b"`, `"own"`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ValueStop {
    pub value: i32,
    pub label: String,
    pub tags: Vec<String>,
}

/// How well a pitch class fits each track's harmony (−1..1; see
/// `rb_transition::harmony`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NoteFit {
    /// 0 = C … 11 = B.
    pub pitch_class: u8,
    pub fit_a: f64,
    pub fit_b: f64,
}

/// A shorter or exact pulses/steps pair approximating `FB / FA`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RatioApprox {
    pub pulses: u32,
    pub steps: u32,
    /// Relative error of the average bridge rate against `FB`.
    pub error: f64,
}

/// The single Euclidean bridge that was computed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SingleBridgeSummary {
    /// Track A's reference rate: the bridge's step rate.
    pub freq_a: f64,
    /// Track B's selected rate before the divider.
    pub freq_b_raw: f64,
    /// Track B's reference rate after the divider: the bridge's average rate target.
    pub freq_b: f64,
    pub subdivision_a: Option<u32>,
    pub subdivision_b: Option<u32>,
    pub incoming_divider: u32,
    pub pulses: u32,
    pub steps: u32,
    pub rotation: i32,
    /// `steps / freq_a`.
    pub cycle_seconds: f64,
    /// `pulses / cycle_seconds`.
    pub bridge_hz: f64,
    pub error: f64,
    /// True when the pattern is the exact BPM-derived relationship.
    pub exact: bool,
    /// Step count of the rational relationship itself (n0, e.g. 36).
    pub base_steps: u32,
    pub grid_offset: i32,
    /// `cycle_seconds / steps`: the bridge's own step interval.
    pub step_seconds: f64,
    /// Timeline time of a bridge cycle start (Track B's launch + phase).
    pub cycle_origin: f64,
    pub phase_seconds: f64,
    /// Timeline time of a Track A reference tick, and of a Track B reference tick.
    pub clock_a_origin: f64,
    pub clock_b_origin: f64,
    /// Best approximations by step count, for the artist to choose from.
    pub approximations: Vec<RatioApprox>,
    pub explanation: String,
    /// Bridge note chosen to fit both tracks (`match_note`), if any.
    pub matched_note: Option<u8>,
    /// Pulse count of the relationship itself (k of k / n0); equals `pulses`
    /// unless the density setting chose a different note count.
    pub relationship_pulses: u32,
    /// Notes per cycle of the fill voice (0 = no fill).
    pub fill_pulses: u32,
    /// Rotations worth choosing, in `0..steps`: those that put a note on the
    /// cycle start, and the best fits to each track's reference grid. Only
    /// distinct patterns are listed.
    pub rotation_stops: Vec<ValueStop>,
    /// Step counts worth choosing: those whose grid lands on a track's beat
    /// subdivisions, and the bridge's own grid (base steps + grid offset).
    pub step_stops: Vec<ValueStop>,
    /// All 12 pitch classes ranked by how well they fit both tracks (best
    /// first). Empty without a pitch analysis of both tracks.
    pub note_fits: Vec<NoteFit>,
    /// The notes were moved onto the tracks' pulses (`pick_from_tracks`).
    pub pick_from_tracks: bool,
    /// Bridge notes that landed on a pulse of Track A only, of Track B only,
    /// of both tracks at once, and that stayed on the Euclidean grid
    /// (no pulse near enough). All zero unless `pick_from_tracks`.
    pub picked_a: u32,
    pub picked_b: u32,
    pub picked_both: u32,
    pub picked_none: u32,
}

/// What the bridge plays when it follows the tracks' notes
/// (`single.follow_tracks`, used by both algorithms).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NoteFollow {
    /// Each track's strongest notes in the bridge's register, strongest first.
    pub notes_a: Vec<u8>,
    pub notes_b: Vec<u8>,
    /// Each track's note pattern as MIDI notes in the bridge's register, one
    /// per eighth-note step of the track (`None` = no clear note there).
    /// Empty when the track has no pattern or patterns are switched off.
    pub pattern_a: Vec<Option<u8>>,
    pub pattern_b: Vec<Option<u8>>,
    /// Timeline time at which the bridge changes from Track A's notes to Track B's.
    pub change_time: f64,
}

/// Where a track's bars start on the audition timeline: `anchor + k · period`
/// for every integer k. From the track's beat grid, taking the analysed beat
/// phase as beat 1 (downbeats are not detected separately).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TrackBars {
    pub anchor: f64,
    /// Seconds per bar (`morph.bar_beats` beats at the track's BPM).
    pub period: f64,
}

/// What bar alignment (`TransitionConfig::bars`) changed. The plan's own
/// `config.timeline` holds the moved launch and start point, so the audition
/// and the exports use them; the configuration it was composed from is not
/// changed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BarAlignment {
    /// Seconds Track B's launch moved (+ = later).
    pub launch_shift: f64,
    /// Seconds the point Track B's audio starts from moved (+ = later).
    pub start_shift: f64,
    /// Seconds the bridge's cycles moved to start on Track A's bar (single
    /// bridge; 0 for the morph, whose first cycle simply starts there).
    pub cycle_shift: f64,
}

/// The complete generated transition: events for both bridge voices, click
/// representations of the selected source rhythms, the morph table and
/// markers. All times are audition-timeline seconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TransitionPlan {
    pub config: TransitionConfig,
    pub voices: Vec<VoiceEvents>,
    pub source_a: VoiceEvents,
    pub source_b: VoiceEvents,
    pub morph_table: Vec<MorphSample>,
    pub total_duration: f64,
    pub transition_start: f64,
    pub markers: Vec<Marker>,
    /// Resolved primary frequencies at the ends of the morph.
    pub freq_a: f64,
    pub freq_b: f64,
    /// Actual integer-rounded counter ratio (K2/K1) at the start, when locked.
    pub secondary_actual_ratio: Option<f64>,
    pub notes: Vec<String>,
    /// Present when the single Euclidean bridge algorithm composed the plan.
    pub single: Option<SingleBridgeSummary>,
    /// Reference notes removed by dynamic gating (shown dimmed; never played).
    pub gated: Vec<NoteEvent>,
    /// Present when the bridge follows the tracks' notes.
    pub note_follow: Option<NoteFollow>,
    /// Each track's bar starts (drawn on the rings).
    pub bars_a: Option<TrackBars>,
    pub bars_b: Option<TrackBars>,
    /// Present when bar alignment moved Track B.
    pub bar_alignment: Option<BarAlignment>,
}

impl TransitionPlan {
    pub fn voice(&self, id: VoiceId) -> Option<&VoiceEvents> {
        match id {
            VoiceId::SourceA => Some(&self.source_a),
            VoiceId::SourceB => Some(&self.source_b),
            _ => self.voices.iter().find(|v| v.voice == id),
        }
    }

    pub fn primary(&self) -> Option<&VoiceEvents> {
        self.voice(VoiceId::Primary)
    }

    pub fn secondary(&self) -> Option<&VoiceEvents> {
        self.voice(VoiceId::Secondary)
    }

    pub fn morph_sample_at(&self, t: f64) -> Option<&MorphSample> {
        if self.morph_table.is_empty() {
            return None;
        }
        let idx = self.morph_table.partition_point(|m| m.time <= t);
        self.morph_table.get(idx.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_pulse_times() {
        let mut c = RhythmicComponent::new("a1", SourceRef::track(TrackId::A), "kick", 2.0);
        c.phase_seconds = 0.1;
        let t = c.pulse_times(10.0, (10.0, 12.0));
        assert_eq!(t, vec![10.1, 10.6, 11.1, 11.6]);
        let t = c.pulse_times(0.0, (-1.0, 0.2));
        assert_eq!(t, vec![-0.9, -0.4, 0.1]);
        assert!((c.period_ms - 500.0).abs() < 1e-9);
    }

    #[test]
    fn bpm_relation_labels() {
        assert_eq!(BpmRelation::describe(6.0, 120.0).label, "eighth-note triplets");
        assert_eq!(BpmRelation::describe(5.6667, 170.0).label, "eighth notes");
        assert_eq!(BpmRelation::describe(2.0, 120.0).label, "quarter notes (the beat)");
        assert!(BpmRelation::describe(2.37, 120.0).label.contains("pulses per beat"));
    }

    #[test]
    fn pattern_edit_becomes_custom() {
        let mut p = Pattern::from_bools(&[true, false, false, true, false, false, true, false], PatternKind::Euclidean { pulses: 3, steps: 8, rotation: 0 });
        assert_eq!(p.describe(), "E(3,8)");
        assert_eq!(p.ascii(), "x..x..x.");
        assert_eq!(p.pulses(), 3);
        p.set_step(1, true);
        assert!(!p.is_euclidean());
        assert_eq!(p.pulses(), 4);
        assert!(p.describe().starts_with("custom"));
        p.set_accent(0, true);
        assert_eq!(p.ascii(), "Xx.x..x.");
    }

    #[test]
    fn score_breakdown_renormalises() {
        let s = ScoreBreakdown::compute(Some(1.0), Some(1.0), None, None, None);
        assert!((s.total - 1.0).abs() < 1e-12);
        let w: f64 = s.weights.iter().map(|(_, w)| w).sum();
        assert!((w - 1.0).abs() < 1e-12);
        assert!((s.weights[0].1 - 0.35 / 0.60).abs() < 1e-12);
        let all = ScoreBreakdown::compute(Some(0.5), Some(0.5), Some(0.5), Some(0.5), Some(0.5));
        assert!((all.total - 0.5).abs() < 1e-12);
    }

    #[test]
    fn plan_lookup() {
        let mut plan = TransitionPlan::default();
        plan.morph_table = vec![
            MorphSample { time: 0.0, pulses: 12, ..Default::default() },
            MorphSample { time: 1.0, pulses: 10, ..Default::default() },
        ];
        assert_eq!(plan.morph_sample_at(0.5).unwrap().pulses, 12);
        assert_eq!(plan.morph_sample_at(1.0).unwrap().pulses, 10);
        assert_eq!(plan.morph_sample_at(-1.0).unwrap().pulses, 12);
    }

    #[test]
    fn serde_round_trip() {
        let c = RhythmicComponent::new("x", SourceRef::stem(TrackId::B, "drums"), "hats", 8.5);
        let json = serde_json::to_string(&c).unwrap();
        let back: RhythmicComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(c, back);
        let partial: RhythmicComponent = serde_json::from_str(r#"{"id":"m","frequency_hz":3.0}"#).unwrap();
        assert_eq!(partial.frequency_hz, 3.0);
    }
}
