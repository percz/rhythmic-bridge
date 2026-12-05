//! `rb-sequencer`: absolute-time event scheduling along a phase-continuous
//! master clock (see `docs/ARCHITECTURE.md` §3 and `docs/MATHS.md` §5).
//!
//! The flow is:
//!
//! 1. [`VoiceClock`] tabulates the master phase `Φ(t) = ∫ f(τ) dτ` of a voice
//!    whose frequency morphs from `freq_a` to `freq_b`.
//! 2. [`build_grid`] walks that phase cycle by cycle. Each cycle resolves its
//!    pattern from the morph state at the cycle start and records the exact
//!    time of every step (`Φ(t) = Φ_c + K_c · i / N_c`; rhythms defined per
//!    virtual beat, `Subdivision` and `Polymetric`, use the integral of the
//!    virtual BPM instead). Patterns only change at cycle boundaries, so
//!    nothing is double-triggered, skipped or reset.
//! 3. [`voice_from_grid`] turns the grid into note events for the voice that
//!    owns it; [`counter_from_grid`] puts a locked counter-rhythm on the very
//!    same step times ([`schedule_locked_counter`] does the same from the
//!    primary's `VoiceEvents` alone).
//!
//! [`schedule_voice`] is the one-call form of steps 1–3 for a single voice.
//! All times are audition-timeline seconds. Everything is deterministic for a
//! given seed.
//!
//! The optional end-phase correction (`end_phase_correction` with Track B's
//! pulses in `pulse_times_b` / `align_end`) warps every step time by
//! `δ · smoothstep(u)`, `u` the position inside the morph window, so that the
//! first pulse after the morph (and with it every later cycle) lands on a
//! Track B pulse. `|δ|` is at most half a pulse of the end frequency and the
//! warp is spread over the whole morph: nothing before the morph moves and
//! everything after it moves by exactly `δ`.

// `!(x > 0.0)` is deliberate: it is true for NaN (see rb-core).
#![allow(clippy::neg_cmp_op_on_partial_ord)]
// Every public item is documented; `cargo clippy -- -D warnings` enforces it.
#![warn(missing_docs)]

pub mod checks;
pub mod clicks;
pub mod clock;
pub mod counter;
pub mod events;
pub mod grid;

pub use checks::{average_frequency, check_continuity};
pub use clicks::{component_click_events, morph_table};
pub use clock::VoiceClock;
pub use counter::{counter_from_grid, schedule_locked_counter, CounterScheduleRequest};
pub use events::voice_from_grid;
pub use grid::{build_grid, Grid, GridCycle, GridRequest, MAX_CYCLES};

use rb_core::{MorphSpec, RbResult, VoiceConfig, VoiceEvents, VoiceId};
use rb_rhythm::PatternContext;

/// Everything needed to schedule one self-clocked voice in a single call.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct VoiceScheduleRequest {
    /// Which voice the events belong to.
    pub voice: VoiceId,
    /// The voice's configuration (rhythm spec, phase, swing, velocity, fades...).
    pub config: VoiceConfig,
    /// Frequencies and virtual BPMs at both ends, curve, `min_steps`, `bar_beats`.
    pub morph: MorphSpec,
    /// Absolute morph window (start, end) on the audition timeline.
    pub morph_window: (f64, f64),
    /// Absolute entrance..exit of the voice: cycles cover it, events are
    /// emitted inside it (the cycle containing `window.1` is still reported).
    pub window: (f64, f64),
    /// Track A reference times (its beat grid, or the selected component's
    /// pulses) for `config.auto_phase`: cycle 0 starts on the first one at or
    /// after `window.0` when that is no more than one cycle away.
    pub pulse_times_a: Vec<f64>,
    /// Track B pulse times for the end-phase correction.
    pub pulse_times_b: Vec<f64>,
    /// Extracted / custom patterns and `bar_beats`.
    pub context: PatternContext,
    /// Apply the end-phase correction (see the crate notes).
    pub end_phase_correction: bool,
    /// Seed of the timing variation and random arpeggios.
    pub seed: u64,
}

impl VoiceScheduleRequest {
    /// The grid definition this request describes (grid window = voice window).
    pub fn grid_request(&self) -> GridRequest {
        GridRequest {
            voice: self.voice,
            config: self.config.clone(),
            morph: self.morph.clone(),
            morph_window: self.morph_window,
            grid_window: self.window,
            align_start: self.pulse_times_a.clone(),
            align_end: self.pulse_times_b.clone(),
            context: self.context.clone(),
            end_phase_correction: self.end_phase_correction,
        }
    }
}

/// Build the grid for a voice and emit its events: [`build_grid`] followed by
/// [`voice_from_grid`]. Validates the voice config and the window
/// (`RbError::InvalidParameter`); a runaway cycle count or a zero-length
/// cycle is `RbError::Other`.
pub fn schedule_voice(req: &VoiceScheduleRequest) -> RbResult<VoiceEvents> {
    let grid = build_grid(&req.grid_request())?;
    voice_from_grid(&grid, &req.config, req.voice, req.window, req.seed)
}
