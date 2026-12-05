//! `rb-sequencer`: absolute-time event scheduling along a phase-continuous
//! master clock (see `docs/ARCHITECTURE.md` §3 and `docs/MATHS.md` §5).
//!
//! The flow is:
//!
//! 1. [`VoiceClock`] tabulates the master phase `Φ(t) = ∫ f(τ) dτ` of a voice
//!    whose frequency morphs from `freq_a` to `freq_b`.
//! 2. [`build_grid`] walks that phase cycle by cycle. Each cycle resolves its
//!    pattern from the morph state at the cycle start and records the exact
//!    time of every step (`Φ(t) = Φ_c + K_c · i / N_c`). Patterns only change
//!    at cycle boundaries, so nothing is double-triggered, skipped or reset.
//! 3. [`voice_from_grid`] turns the grid into note events for the voice that
//!    owns it; [`counter_from_grid`] puts a locked counter-rhythm on the very
//!    same step times.
//!
//! All times are audition-timeline seconds. Everything is deterministic for a
//! given seed.

// `!(x > 0.0)` is deliberate: it is true for NaN (see rb-core).
#![allow(clippy::neg_cmp_op_on_partial_ord)]

pub mod checks;
pub mod clicks;
pub mod clock;
pub mod counter;
pub mod events;
pub mod grid;

pub use checks::{average_frequency, check_continuity};
pub use clicks::{component_click_events, morph_table};
pub use clock::VoiceClock;
pub use counter::{counter_from_grid, CounterScheduleRequest};
pub use events::voice_from_grid;
pub use grid::{build_grid, Grid, GridCycle, GridRequest};

use rb_core::{RbResult, VoiceEvents};

/// Everything needed to schedule one self-clocked voice.
#[derive(Clone, Debug)]
pub struct VoiceScheduleRequest {
    /// The grid definition (rhythm spec, morph, alignment).
    pub grid: GridRequest,
    /// Absolute entrance..exit of the voice; events are emitted only inside it.
    pub window: (f64, f64),
    pub seed: u64,
}

/// Convenience: build the grid for a voice and emit its events.
pub fn schedule_voice(req: &VoiceScheduleRequest) -> RbResult<VoiceEvents> {
    let grid = build_grid(&req.grid)?;
    voice_from_grid(&grid, &req.grid.config, req.grid.voice, req.window, req.seed)
}
