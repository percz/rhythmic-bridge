//! `rb-synthesis`: bridge instruments, one-shot rendering, voice rendering,
//! mixing, the audition mix and the synthetic demonstration tracks of
//! Rhythmic Bridge.
//!
//! All times are `f64` seconds on the audition timeline; audio is
//! `rb_core::AudioBuffer` (interleaved `f32`). Rendering is deterministic:
//! every noise source is an `rb_core::Rng` seeded from the event. Nothing in
//! this crate panics on user input; functions that can fail return
//! `rb_core::RbError`, the others sanitise their arguments.
//!
//! * [`render_voice`] — one voice's events to a stereo stem.
//! * [`render_plan`] — both bridge stems of a `TransitionPlan` plus their sum.
//! * [`audition_mix`] — sources and bridge mixed for a `MixMode` (the only
//!   place the soft limiter is applied).
//! * [`render_one_shot`] — one dry note for previews and sample export.
//! * [`mix_into`], [`apply_envelope`], [`soft_limit`], [`fade_edges`] —
//!   buffer helpers.
//! * [`demo`] — synthetic tracks A and B and their known components.

#![warn(missing_docs)]
// `!(x > 0.0)` is used deliberately throughout: unlike `x <= 0.0` it is also
// true for NaN, which is how non-finite user input is rejected.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

pub mod demo;
pub mod envelope;
pub mod filters;
pub mod instruments;
pub mod oneshot;
pub mod render;
pub mod reverb;

pub use oneshot::render_one_shot;
pub use rb_core;
pub use rb_core::{MixMode, RenderedBridge};
pub use render::{apply_envelope, audition_mix, ducking_gains, fade_edges, mix_into, render_plan, render_voice, soft_limit};

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::{NoteEvent, TransitionConfig, TransitionPlan, VoiceEvents, VoiceId};

    #[test]
    fn end_to_end_demo_mix() {
        let sr = 48_000;
        let mut plan = TransitionPlan { config: TransitionConfig::demo(120.0, 170.0), total_duration: 32.0, transition_start: 8.0, ..Default::default() };
        plan.config.timeline.a_transition_time = Some(8.0);
        let mut primary = VoiceEvents::new(VoiceId::Primary);
        let mut secondary = VoiceEvents::new(VoiceId::Secondary);
        for i in 0..48 {
            let t = 8.0 + i as f64 / 6.0;
            primary.events.push(NoteEvent { voice: VoiceId::Primary, time: t, duration: 0.08, note: 69, velocity: 100, ..Default::default() });
            if i % 3 == 0 {
                secondary.events.push(NoteEvent { voice: VoiceId::Secondary, time: t + 0.05, duration: 0.05, note: 42, velocity: 90, ..Default::default() });
            }
        }
        plan.voices = vec![primary, secondary];
        let bridge = render_plan(&plan, sr);
        assert!(bridge.combined.is_finite() && bridge.combined.peak() > 0.0);
        let a = demo::track_a(120.0, 12.0, sr);
        let b = demo::track_b(170.0, 12.0, sr);
        let mix = audition_mix(&plan, &bridge, Some(&a), Some(&b), MixMode::Full, sr).unwrap();
        assert_eq!(mix.channels, 2);
        assert!(mix.frames() >= 32 * sr as usize);
        assert!(mix.is_finite());
        assert!(mix.peak() <= 1.0 && mix.peak() > 0.2);
        // Track A audible in the pre-roll, Track B after its launch.
        assert!(mix.slice_frames(sr as usize, 2 * sr as usize).rms() > 0.01);
        assert!(mix.slice_frames(21 * sr as usize, 22 * sr as usize).rms() > 0.01);
    }
}

#[cfg(test)]
mod review_tests;
