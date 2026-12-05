//! `rb-transition`: turns two analyses into music. It compares the rhythmic
//! components of both tracks ([`relationships`]), proposes musically distinct
//! candidates ([`generate_candidates`]) and composes the complete
//! [`TransitionPlan`](rb_core::TransitionPlan) for a configuration
//! ([`compose`]) using `rb-rhythm` and `rb-sequencer`.
//!
//! All plan times are audition-timeline seconds (`docs/ARCHITECTURE.md` §2).

// `!(x > 0.0)` is deliberate: it is true for NaN (see rb-core).
#![allow(clippy::neg_cmp_op_on_partial_ord)]

pub mod candidates;
pub mod compose;
pub mod known;
pub mod leds;
pub mod harmony;
pub mod mapping;
pub mod nudges;
pub mod pick;
pub mod relationships;
pub mod scoring;
pub mod single;

pub use candidates::{generate_candidates, CandidateOptions};
pub use compose::{compose, summarize};
pub use known::known_demo_analyses;
pub use leds::{led_lanes, LaneHit, LedLane, DEFAULT_LANE_NOTES, LANE_COUNT};
pub use harmony::{follow_tracks, match_note, note_names, track_classes, track_notes, MatchedNote, TrackNotes};
pub use mapping::{resolve_source, ResolvedSource};
pub use nudges::{plan_nudges, NudgeSuggestion};
pub use relationships::relationships;
pub use scoring::{key_compatibility, rhythmic_score, score_relationship};
pub use single::{bridge_metrics, clock_distance, compose_single, exact_bpm_ratio, gating_tolerance, rational_approximations, single_bridge};

/// Minimum confidence for a component to be chosen automatically.
pub const CONFIDENT: f64 = 0.3;
