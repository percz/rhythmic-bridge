//! `rb-rhythm`: Euclidean (Bjorklund) patterns, rotation, presets, counter
//! rhythms, extracted and custom patterns, accenting, alignment helpers and
//! the resolution of a voice's `RhythmSpec` into a concrete pattern for one
//! cycle of the morph.
//!
//! The Bjorklund implementation is the same recursion Tidal Cycles and
//! Strudel use, so `E(k, n)` here is step-for-step identical to
//! `euclid(k, n)` there (e.g. `E(5,8) = x.xx.xx.`).

// `!(x > 0.0)` is deliberate: it is true for NaN (see rb-core).
#![allow(clippy::neg_cmp_op_on_partial_ord)]
// Every public item is documented; `cargo clippy -- -D warnings` enforces it.
#![warn(missing_docs)]

pub mod align;
pub mod bjorklund;
pub mod counter;
pub mod extracted;
pub mod patterns;
pub mod resolve;
pub mod smooth;

pub use align::{best_rotation, pattern_similarity};
pub use bjorklund::{bjorklund, MAX_STEPS};
pub use counter::{actual_ratio, counter_pulses};
pub use extracted::{extracted_pattern, resample_pattern};
pub use patterns::{apply_accents, euclidean, polymetric, presets, rotate, straight, EuclidPreset};
pub use resolve::{resolve_pattern, PatternContext, ResolvedPattern};
pub use smooth::{smooth_pattern, CHANGE_LEVEL};
