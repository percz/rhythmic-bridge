//! `rb-core`: shared types, configuration and mathematics for Rhythmic Bridge.
//!
//! Everything in this crate is DAW- and UI-agnostic. All times are `f64`
//! seconds on the audition timeline (see `docs/ARCHITECTURE.md` §2), audio is
//! `f32` interleaved, and every public type is serialisable so the Flutter app
//! and the CLI can exchange it as JSON.

pub mod audio;
pub mod config;
pub mod curve;
pub mod envelope;
pub mod error;
pub mod morph;
pub mod rng;
pub mod subdivision;
pub mod types;

pub use audio::{db_to_gain, gain_to_db, AudioBuffer, RenderedBridge};
pub use config::*;
pub use curve::{Curve, Keyframe};
pub use envelope::{EnvPoint, Envelope};
pub use error::{RbError, RbResult};
pub use morph::{MorphSpec, MorphState, PhaseTable};
pub use rng::Rng;
pub use subdivision::*;
pub use types::*;

/// Semantic version of the engine, reported over FFI and by the CLI.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
