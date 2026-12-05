//! Adversarial review tests: each one pins a checklist requirement to the
//! actual audio rather than to the code that generated it.

use crate::filters::{clamp_cutoff, Biquad};
use crate::instruments::synth_one_shot;
use crate::render::*;
use crate::reverb::{apply_reverb, TAIL_SECONDS};
use crate::{demo, render_one_shot};
use rb_core::{
    AudioBuffer, Envelope, InstrumentKind, InstrumentSpec, MixMode, NoteEvent, RenderedBridge, Rng, TransitionConfig, TransitionPlan,
    VoiceConfig, VoiceEvents, VoiceId,
};

const SR: u32 = 48_000;

fn voice(times: &[f64], id: VoiceId, duration: f64) -> VoiceEvents {
    let mut v = VoiceEvents::new(id);
    for (i, &t) in times.iter().enumerate() {
        v.events.push(NoteEvent { voice: id, time: t, duration, note: 69, velocity: 100, step: i as u32, ..Default::default() });
    }
    v
}

fn dry(kind: InstrumentKind) -> VoiceConfig {
    let mut cfg = VoiceConfig::primary_default();
    cfg.instrument = InstrumentSpec::for_kind(kind);
    cfg.instrument.reverb = 0.0;
    cfg.pan = 0.0;
    cfg.gain_db = 0.0;
    cfg
}

/// Requirement 3: an event at `t` puts sample 0 of its one-shot at exactly
/// frame `round(t · sr)` — checked against the one-shot itself, sample by
/// sample, for awkward times at two sample rates.
#[test]
fn events_land_on_the_exact_frame() {
    for sr in [44_100u32, 48_000] {
        for &t in &[0.0, 1.0 / 3.0, 0.123_456_7, 1.000_010_4, 2.5 - 1e-9, 0.999_989_6] {
            let cfg = dry(InstrumentKind::Sine);
            let ev = voice(&[t], VoiceId::Primary, 0.05);
            let buf = render_voice(&ev, &cfg, sr, 3.0);
            let shot = synth_one_shot(&cfg.instrument, 69, 0.05, sr, 0);
            let start = (t * sr as f64).round() as usize;
            let amp = crate::instruments::velocity_to_amplitude(100);
            let (gl, _) = pan_gains(0.0);
            assert_eq!(buf.sample(start.saturating_sub(1), 0), 0.0, "sr {sr} t {t}: nothing before the event");
            for (i, s) in shot.iter().enumerate() {
                let want = s * amp * gl;
                let got = buf.sample(start + i, 0);
                assert!((got - want).abs() < 1e-6, "sr {sr} t {t} sample {i}: {got} vs {want}");
            }
            assert_eq!(buf.sample(start + shot.len(), 0), 0.0, "sr {sr} t {t}: nothing after the note");
        }
    }
}

/// Requirement 3: every instrument, with reverb, at extreme settings, stays finite.
#[test]
fn render_voice_never_produces_nan_or_inf() {
    for kind in InstrumentKind::ALL {
        let mut cfg = dry(kind);
        cfg.instrument.reverb = 1.0;
        cfg.instrument.resonance = 1.0;
        cfg.instrument.fm_index = 1e9;
        cfg.instrument.pitch_env = -1e9;
        cfg.instrument.sustain = 1.0;
        cfg.gain_db = 1e9;
        cfg.pan = f64::NEG_INFINITY;
        let mut ev = voice(&[0.0, 0.0, 0.01, 0.5, 0.999], VoiceId::Primary, 0.4);
        ev.events[1].note = 127;
        ev.events[2].note = 0;
        ev.events[3].velocity = 255;
        ev.events[4].duration = -3.0;
        for sr in [8_000u32, 48_000] {
            let buf = render_voice(&ev, &cfg, sr, 1.0);
            assert!(buf.is_finite(), "{kind:?} at {sr}");
            assert!(buf.frames() >= sr as usize);
        }
    }
}

/// Requirement 6: the reverb neither runs away under sustained full-scale
/// input nor keeps ringing after the tail time.
#[test]
fn reverb_is_bounded_and_decays() {
    let mut rng = Rng::new(9);
    let n = 4 * SR as usize;
    let mut buf = AudioBuffer::silent(SR, 2, n + (TAIL_SECONDS * SR as f64) as usize);
    for f in 0..n {
        let v = if f < n / 2 { 1.0 } else { rng.next_f32() * 2.0 - 1.0 };
        buf.data[f * 2] = v;
        buf.data[f * 2 + 1] = v;
    }
    apply_reverb(&mut buf, 1.0);
    assert!(buf.is_finite());
    eprintln!("reverb peak under 2 s DC + 2 s noise: {}", buf.peak());
    assert!(buf.peak() < 8.0, "reverb gain is bounded, peak {}", buf.peak());
    let end = buf.frames();
    assert!(buf.slice_frames(end - 480, end).peak() < 2e-3, "tail has died away");
}

/// Requirement 6: filters stay stable (bounded output) even when the
/// sample rate is lower than twice the minimum cutoff.
#[test]
fn filters_are_stable_at_any_sample_rate() {
    for sr in [1u32, 8, 15, 21, 100, 8_000, 48_000, 192_000] {
        for hz in [0.0, 10.0, 7_000.0, 1e9] {
            assert!(clamp_cutoff(hz, sr) <= 0.45 * sr as f64 + 1e-12, "cutoff below Nyquist at {sr} Hz");
            for mut f in [Biquad::lowpass(sr, hz, 15.5), Biquad::highpass(sr, hz, 0.707), Biquad::bandpass(sr, hz, 40.0)] {
                let mut rng = Rng::new(3);
                let peak = (0..20_000).map(|_| f.process(rng.next_f32() * 2.0 - 1.0).abs()).fold(0.0f32, f32::max);
                assert!(peak.is_finite() && peak < 100.0, "sr {sr} hz {hz}: peak {peak}");
            }
        }
    }
}

/// A track whose sample value encodes its own frame index (left) so that a
/// mix reveals exactly which source frame was read.
fn ramp(frames: usize, scale: f32) -> AudioBuffer {
    let mut b = AudioBuffer::silent(SR, 2, frames);
    for f in 0..frames {
        b.data[f * 2] = f as f32 * scale;
        b.data[f * 2 + 1] = -(f as f32) * scale;
    }
    b
}

fn silent_bridge(frames: usize) -> RenderedBridge {
    let s = AudioBuffer::silent(SR, 2, frames);
    RenderedBridge { sample_rate: SR, primary: s.clone(), secondary: s.clone(), combined: s, ..Default::default() }
}

/// Requirement 5: source frames are read from exactly where TimelineConfig
/// says (constant test tracks cannot show this).
#[test]
fn audition_reads_the_right_source_frames() {
    let scale = 1.0e-7f32; // keeps every value below the limiter knee
    let mut plan = TransitionPlan { config: TransitionConfig::demo(120.0, 170.0), total_duration: 8.0, transition_start: 2.0, ..Default::default() };
    {
        let tl = &mut plan.config.timeline;
        tl.pre_roll = 2.0;
        tl.duration = 4.0;
        tl.post_roll = 2.0;
        tl.morph_start = 1.0;
        tl.morph_end = 3.0;
        tl.b_launch = 2.5;
        tl.b_start_time = 0.75;
        tl.a_transition_time = Some(5.25);
        tl.gain_a = Envelope::new(&[(0.0, 1.0), (4.0, 0.0)]);
        tl.gain_b = Envelope::new(&[(2.5, 0.5), (4.0, 1.0)]);
    }
    let a = ramp(10 * SR as usize, scale);
    let b = ramp(6 * SR as usize, scale);
    let bridge = silent_bridge(8 * SR as usize);
    let sr = SR as usize;
    let mix = |mode| audition_mix(&plan, &bridge, Some(&a), Some(&b), mode, SR).unwrap();

    // Track A: timeline t <-> A time t + (5.25 - 2.0).
    let ta = mix(MixMode::TrackA);
    let a0 = (3.25 * SR as f64) as usize;
    for f in [0usize, 1, 4_799, sr, 5 * sr + 17, 6 * sr + sr / 2] {
        assert_eq!(ta.sample(f, 0), (f + a0) as f32 * scale, "A frame {f}");
        assert_eq!(ta.sample(f, 1), -((f + a0) as f32) * scale);
    }
    // A is 10 s long, so it ends at timeline 6.75 s.
    assert_ne!(ta.sample(6 * sr + 3 * sr / 4 - 1, 0), 0.0);
    assert_eq!(ta.sample(6 * sr + 3 * sr / 4, 0), 0.0);

    // Track B: silent until pre_roll + b_launch = 4.5 s, then reads from 0.75 s.
    let tb = mix(MixMode::TrackB);
    let launch = 4 * sr + sr / 2;
    let b0 = 3 * sr / 4;
    assert!(tb.data[..launch * 2].iter().all(|v| *v == 0.0), "B silent before its launch");
    for f in [0usize, 1, sr, 3 * sr + sr / 2 - 1] {
        assert_eq!(tb.sample(launch + f, 0), (b0 + f) as f32 * scale, "B frame {f}");
    }

    // Full: envelopes relative to the transition start (2 s), not timeline 0.
    let full = mix(MixMode::Full);
    let at = |t: f64| (t * SR as f64).round() as usize;
    for t in [0.5, 2.0, 3.0, 4.0] {
        let f = at(t);
        let want = (f + a0) as f32 * scale * plan.config.timeline.gain_a.value_at(t - 2.0) as f32;
        assert!((full.sample(f, 0) - want).abs() < 1e-7, "A alone at {t}");
    }
    for t in [4.5, 5.0, 6.5, 7.5] {
        let f = at(t);
        let ga = plan.config.timeline.gain_a.value_at(t - 2.0) as f32;
        let gb = plan.config.timeline.gain_b.value_at(t - 2.0) as f32;
        let a_part = if f + a0 < a.frames() { (f + a0) as f32 * scale * ga } else { 0.0 };
        let want = a_part + (f - launch + b0) as f32 * scale * gb;
        assert!((full.sample(f, 0) - want).abs() < 1e-7, "A + B at {t}: {} vs {want}", full.sample(f, 0));
    }
    // Envelopes are NOT applied outside Full mode.
    assert_eq!(ta.sample(at(5.0), 0), (at(5.0) + a0) as f32 * scale);
    assert_eq!(tb.sample(at(4.6), 0), (at(4.6) - launch + b0) as f32 * scale);

    // A None a_transition_time means "A ends as the transition ends".
    plan.config.timeline.a_transition_time = None;
    let ta = audition_mix(&plan, &bridge, Some(&a), None, MixMode::TrackA, SR).unwrap();
    assert_eq!(ta.sample(0, 0), (4 * sr) as f32 * scale, "timeline 0 is A time 10 - 4 - 2");
    assert_ne!(ta.sample(6 * sr - 1, 0), 0.0);
    assert_eq!(ta.sample(6 * sr, 0), 0.0, "A ends exactly at the transition end");
}

/// Requirement 6: the diffusion stage really is all-pass, so the wet level
/// is set by the combs alone (roughly the dry energy at `wet = 1`).
#[test]
fn reverb_wet_energy_matches_dry() {
    let mut rev = crate::reverb::Reverb::new(SR);
    let n = 3 * SR as usize;
    let energy: f64 = (0..n).map(|i| rev.process_frame(if i == 0 { 1.0 } else { 0.0 }, 0.0).0 as f64).map(|y| y * y).sum();
    assert!(energy > 0.5 && energy < 1.5, "wet impulse-response energy {energy}");
}

fn busy_plan() -> TransitionPlan {
    let mut plan = TransitionPlan { config: TransitionConfig::demo(120.0, 170.0), total_duration: 32.0, transition_start: 8.0, ..Default::default() };
    let mut primary = VoiceEvents::new(VoiceId::Primary);
    let mut secondary = VoiceEvents::new(VoiceId::Secondary);
    for i in 0..(16 * 8) {
        let t = 8.0 + i as f64 / 8.0;
        primary.events.push(NoteEvent { voice: VoiceId::Primary, time: t, duration: 0.06, note: 57 + (i % 12) as u8, velocity: 100, step: i, ..Default::default() });
        if i % 3 != 1 {
            secondary.events.push(NoteEvent { voice: VoiceId::Secondary, time: t + 1.0 / 16.0, duration: 0.04, note: 42, velocity: 90, step: i, ..Default::default() });
        }
    }
    plan.voices = vec![primary, secondary];
    plan
}

/// Requirement 4: one origin, one length, combined is the bit-exact sum and
/// nothing limits the stems.
#[test]
fn render_plan_stems_share_origin_length_and_sum_exactly() {
    let mut plan = busy_plan();
    plan.config.primary.gain_db = 24.0;
    plan.config.primary.instrument.reverb = 0.0;
    plan.config.primary.instrument.kind = InstrumentKind::Sine;
    let bridge = render_plan(&plan, SR);
    assert_eq!(bridge.sample_rate, SR);
    for stem in [&bridge.primary, &bridge.secondary, &bridge.combined] {
        assert_eq!(stem.sample_rate, SR);
        assert_eq!(stem.channels, 2);
        assert_eq!(stem.frames(), 32 * SR as usize, "exactly total_duration when no tail runs past the end");
        assert!(stem.is_finite());
    }
    assert!(bridge.primary.peak() > 1.5, "stems are not limited or normalised (peak {})", bridge.primary.peak());
    for (i, c) in bridge.combined.data.iter().enumerate() {
        assert_eq!(*c, bridge.primary.data[i] + bridge.secondary.data[i], "combined sample {i}");
    }
    // Shared origin: timeline 0 is frame 0 of every stem, so the first
    // primary note (8 s) starts at frame 8 · sr and nothing sounds before it.
    let first = 8 * SR as usize;
    assert!(bridge.primary.data[..first * 2].iter().all(|v| *v == 0.0));
    assert!(bridge.combined.data[..first * 2].iter().all(|v| *v == 0.0));
    assert_ne!(bridge.primary.sample(first + 1, 0), 0.0);
    let second = first + SR as usize / 16;
    assert!(bridge.secondary.data[..second * 2].iter().all(|v| *v == 0.0));
    assert!((second..second + 48).any(|f| bridge.secondary.sample(f, 0) != 0.0), "hat starts within 1 ms of its event");
    // Deterministic, including the noise-based instruments.
    plan.config.secondary.instrument = InstrumentSpec::noise_perc();
    assert!(render_plan(&plan, SR) == render_plan(&plan, SR));
    // A tail that runs past the end lengthens all three stems together.
    plan.total_duration = 23.9;
    let long = render_plan(&plan, SR);
    assert!(long.primary.frames() > (23.9 * SR as f64) as usize);
    assert_eq!(long.primary.frames(), long.secondary.frames());
    assert_eq!(long.primary.frames(), long.combined.frames());
}

/// Requirement 5: which sources each mode contains, and that an in-range
/// mix is not touched by the limiter.
#[test]
fn audition_modes_and_limiter_transparency() {
    let mut plan = busy_plan();
    // Pin Track A's placement (transition at A time 14 s, so the 30 s track
    // ends at the transition end, 24 s) so the frame arithmetic below does
    // not depend on rb-core's default placement.
    plan.config.timeline.a_transition_time = Some(14.0);
    let bridge = render_plan(&plan, SR);
    // Full-scale "masters": the limiter must leave a lone track bit-exact.
    let mut a = demo::track_a(120.0, 30.0, SR);
    let mut b = demo::track_b(170.0, 20.0, SR);
    let (ga, gb) = (1.0 / a.peak(), 1.0 / b.peak());
    a.data.iter_mut().for_each(|v| *v = (*v * ga).clamp(-1.0, 1.0));
    b.data.iter_mut().for_each(|v| *v = (*v * gb).clamp(-1.0, 1.0));
    let mix = |mode| audition_mix(&plan, &bridge, Some(&a), Some(&b), mode, SR).unwrap();
    let sr = SR as usize;

    // Track A alone: a0 = 14 - 8 = 6 s, bit-exact copy of the source.
    let ta = mix(MixMode::TrackA);
    assert_eq!(ta.frames(), 32 * sr);
    assert!(ta.data[..24 * sr * 2] == a.data[6 * sr * 2..], "Track A mode is a bit-exact copy");
    assert!(ta.data[24 * sr * 2..].iter().all(|v| *v == 0.0));
    // Track B alone: launches at 8 + 12 = 20 s from its start.
    let tb = mix(MixMode::TrackB);
    assert!(tb.data[..20 * sr * 2].iter().all(|v| *v == 0.0));
    assert!(tb.data[20 * sr * 2..] == b.data[..12 * sr * 2], "Track B mode is a bit-exact copy");

    // Stem-only modes contain no source audio at all.
    for (mode, stem) in [(MixMode::Primary, &bridge.primary), (MixMode::Secondary, &bridge.secondary), (MixMode::Bridge, &bridge.combined)] {
        assert!(&mix(mode) == stem, "{mode:?} is exactly its stem");
    }
    // Crossfade has no bridge: it equals the same mix made with a silent bridge.
    let silent = silent_bridge(32 * sr);
    let cf = mix(MixMode::Crossfade);
    assert!(cf == audition_mix(&plan, &silent, Some(&a), Some(&b), MixMode::Crossfade, SR).unwrap());
    assert!(cf.data[..20 * sr * 2] == ta.data[..20 * sr * 2], "A untouched until B launches");
    assert!(cf.data[24 * sr * 2..] == tb.data[24 * sr * 2..], "B alone after the transition end");
    // Full contains the bridge (it differs from the silent-bridge mix only where the bridge sounds).
    // Full = sources through their envelopes + the combined bridge, then the
    // limiter because this sum clips. Rebuild it from its parts.
    let full = mix(MixMode::Full);
    let mut expected = audition_mix(&plan, &silent, Some(&a), Some(&b), MixMode::Full, SR).unwrap();
    assert!(expected.peak() <= 1.0);
    // Pre-roll of the source-only mix is A at unity (gain_a = 1 before the fade), unlimited.
    assert!(expected.data[..8 * sr * 2] == ta.data[..8 * sr * 2]);
    for (e, s) in expected.data.iter_mut().zip(&bridge.combined.data) {
        *e += s;
    }
    assert!(expected.peak() > 1.0, "the fixture is loud enough to need the limiter");
    soft_limit(&mut expected);
    assert!(full == expected, "Full is sources + bridge, soft-limited");
    assert!(full.peak() < 1.0 && full.is_finite());
}

/// Requirement 7: every one-shot, at any pitch and velocity and with hostile
/// settings, peaks at or below 0.95; so do the demo tracks at every preset.
#[test]
fn one_shots_and_tracks_respect_the_peak_ceiling() {
    for kind in InstrumentKind::ALL {
        for note in [0u8, 24, 36, 60, 69, 96, 127] {
            for velocity in [0u8, 1, 64, 127, 255] {
                for sr in [22_050u32, 44_100, 48_000] {
                    let buf = render_one_shot(&InstrumentSpec::for_kind(kind), note, velocity, sr);
                    assert!(buf.is_finite() && buf.channels == 1);
                    assert!(buf.peak() <= 0.95, "{kind:?} note {note} vel {velocity} sr {sr}: peak {}", buf.peak());
                    assert!(buf.duration_seconds() <= 2.0);
                }
            }
        }
        let mut hot = InstrumentSpec::for_kind(kind);
        hot.sustain = 1.0;
        hot.resonance = 1.0;
        hot.fm_index = 50.0;
        hot.pitch_env = 48.0;
        hot.attack_ms = 0.0;
        hot.reverb = 1.0;
        let buf = render_one_shot(&hot, 60, 127, SR);
        assert!(buf.is_finite() && buf.peak() <= 0.95 && buf.peak() > 0.2, "{kind:?} hot peak {}", buf.peak());
        // Full velocity at default settings is a usable level, not a whisper.
        let full = render_one_shot(&InstrumentSpec::for_kind(kind), 60, 127, SR);
        assert!(full.peak() > 0.3, "{kind:?} full-velocity peak {}", full.peak());
    }
    for (bpm_a, bpm_b) in demo::DEMO_PRESETS {
        let a = demo::track_a(bpm_a, 9.0, SR);
        let b = demo::track_b(bpm_b, 9.0, SR);
        assert!(a.is_finite() && a.peak() <= 0.95 && a.peak() > 0.5, "A {bpm_a}: {}", a.peak());
        assert!(b.is_finite() && b.peak() <= 0.95 && b.peak() > 0.5, "B {bpm_b}: {}", b.peak());
    }
}

/// Requirement 3: no instrument delays its sound after the event — each
/// reaches 5 % of its peak within one millisecond of the note start
/// (2.5 ms for the 2 ms-attack synths).
#[test]
fn instruments_speak_at_the_note_start() {
    for kind in InstrumentKind::ALL {
        let spec = InstrumentSpec::for_kind(kind);
        let shot = synth_one_shot(&spec, 69, 0.1, SR, 11);
        let peak = shot.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let first = shot.iter().position(|v| v.abs() > 0.05 * peak).unwrap();
        let limit = ((spec.attack_ms + 0.5) / 1000.0 * SR as f64) as usize;
        assert!(first <= limit, "{kind:?}: first sound at sample {first}, limit {limit}");
    }
}

/// Requirement 7: a 32 s render of both bridge stems takes well under a
/// second (about 0.2 s here); the audition mix and both 32 s demo
/// tracks are timed too. The measured times are printed.
#[test]
fn thirty_two_second_renders_are_fast() {
    use std::time::Instant;
    let plan = busy_plan();
    // Best of three, so a machine busy with other builds does not fail the test.
    let mut render = std::time::Duration::MAX;
    let mut bridge = render_plan(&plan, SR);
    for _ in 0..2 {
        let t = Instant::now();
        bridge = render_plan(&plan, SR);
        render = render.min(t.elapsed());
    }
    let t = Instant::now();
    let a = demo::track_a(120.0, 32.0, SR);
    let b = demo::track_b(170.0, 32.0, SR);
    let tracks = t.elapsed();
    let t = Instant::now();
    let mix = audition_mix(&plan, &bridge, Some(&a), Some(&b), MixMode::Full, SR).unwrap();
    let audition = t.elapsed();
    eprintln!("32 s: render_plan {render:?}, both demo tracks {tracks:?}, audition mix {audition:?}");
    assert_eq!(mix.frames(), 32 * SR as usize);
    assert!(render.as_secs_f64() < 1.0, "render_plan took {render:?}");
    // The other two are not part of the requirement; the loose bounds only
    // catch a gross regression.
    assert!(tracks.as_secs_f64() < 5.0, "demo tracks took {tracks:?}");
    assert!(audition.as_secs_f64() < 5.0, "audition mix took {audition:?}");
}

/// Requirement 3: mute, disabled, empty and solo.
#[test]
fn mute_solo_and_empty_voices() {
    let ev = voice(&[0.1, 0.2], VoiceId::Primary, 0.05);
    let mut cfg = dry(InstrumentKind::Click);
    assert!(render_voice(&ev, &cfg, SR, 1.0).peak() > 0.1);
    // `solo` on its own never silences the voice it is set on.
    cfg.solo = true;
    assert!(render_voice(&ev, &cfg, SR, 1.0).peak() > 0.1);
    cfg.mute = true;
    let muted = render_voice(&ev, &cfg, SR, 1.0);
    assert_eq!((muted.frames(), muted.channels, muted.peak()), (SR as usize, 2, 0.0));
    let empty = render_voice(&VoiceEvents::new(VoiceId::Secondary), &dry(InstrumentKind::HiHat), SR, 0.5);
    assert_eq!((empty.frames(), empty.channels, empty.peak()), (SR as usize / 2, 2, 0.0));
    // In a plan, a muted voice stays silent even when it is also soloed,
    // and soloing one voice silences the other.
    let mut plan = busy_plan();
    plan.config.primary.solo = true;
    let b = render_plan(&plan, SR);
    assert!(b.primary.peak() > 0.0 && b.secondary.peak() == 0.0);
    assert!(b.combined == b.primary);
    plan.config.primary.mute = true;
    let b = render_plan(&plan, SR);
    assert!(b.primary.peak() == 0.0 && b.secondary.peak() == 0.0 && b.combined.peak() == 0.0);
    assert_eq!(b.combined.frames(), 32 * SR as usize);
}

/// Hit-to-hit loudness must follow velocity, not the noise seed: the level
/// of the noise-based instruments is set by a seed-independent gain, so the
/// energy of 40 differently seeded hits stays within the spread that the
/// noise itself has (peak-normalising each hit used to add ±2 dB at random).
#[test]
fn noise_instrument_level_does_not_depend_on_the_seed() {
    for (kind, max_ratio) in [(InstrumentKind::NoisePerc, 1.45f32), (InstrumentKind::Click, 1.2), (InstrumentKind::HiHat, 1.15)] {
        let spec = InstrumentSpec::for_kind(kind);
        let energies: Vec<f32> = (0..40u64)
            .map(|seed| synth_one_shot(&spec, 69, 0.05, SR, seed * 7919 + 1).iter().map(|v| v * v).sum::<f32>().sqrt())
            .collect();
        let lo = energies.iter().cloned().fold(f32::MAX, f32::min);
        let hi = energies.iter().cloned().fold(0.0f32, f32::max);
        assert!(lo > 0.0 && hi / lo < max_ratio, "{kind:?}: energy spread {lo}..{hi}");
    }
}

/// Malformed buffers (a trailing partial frame, zero channels, empty data)
/// must never panic in the buffer helpers.
#[test]
fn malformed_buffers_do_not_panic() {
    let mut odd = AudioBuffer { sample_rate: SR, channels: 2, data: vec![0.5; 7] };
    apply_reverb(&mut odd, 0.5);
    apply_envelope(&mut odd, &Envelope::new(&[(0.0, 0.5)]), 0.0);
    soft_limit(&mut odd);
    fade_edges(&mut odd, 0.001);
    assert!(odd.is_finite());
    let mut dst = AudioBuffer::silent(SR, 2, 4);
    mix_into(&mut dst, &odd, 0.0, 1.0).unwrap();
    assert_eq!(dst.frames(), 4);
    let mut none = AudioBuffer { sample_rate: SR, channels: 0, data: vec![] };
    apply_reverb(&mut none, 0.5);
    apply_envelope(&mut none, &Envelope::default(), 1.0);
    fade_edges(&mut none, 1.0);
    let plan = TransitionPlan { total_duration: 0.5, ..Default::default() };
    let weird = RenderedBridge { sample_rate: SR, primary: none.clone(), secondary: odd.clone(), combined: odd.clone(), ..Default::default() };
    for mode in [MixMode::TrackA, MixMode::TrackB, MixMode::Crossfade, MixMode::Primary, MixMode::Secondary, MixMode::Bridge, MixMode::Full] {
        let mix = audition_mix(&plan, &weird, Some(&odd), None, mode, SR).unwrap();
        assert!(mix.is_finite() && mix.channels == 2 && mix.frames() >= SR as usize / 2, "{mode:?}");
    }
    // A default (empty) plan and zero-length renders.
    let empty = render_plan(&TransitionPlan::default(), SR);
    assert!(empty.combined.frames() == empty.primary.frames() && empty.combined.peak() == 0.0);
    assert!(audition_mix(&TransitionPlan::default(), &empty, None, None, MixMode::Full, SR).is_ok());
    assert!(render_plan(&busy_plan(), 0).combined.is_empty());
}

/// The audition mix has one length whatever the mode, including when the
/// bridge tail runs past the end of the plan.
#[test]
fn audition_length_is_the_same_in_every_mode() {
    let mut plan = busy_plan();
    plan.total_duration = 23.95; // the last notes ring past the end
    let bridge = render_plan(&plan, SR);
    assert!(bridge.combined.frames() > frame_count(23.95, SR));
    let a = demo::track_a(120.0, 4.0, SR);
    for mode in MixMode::ALL {
        let mix = audition_mix(&plan, &bridge, Some(&a), Some(&a), mode, SR).unwrap();
        assert_eq!(mix.frames(), bridge.combined.frames(), "{mode:?}");
    }
    // Stems at another rate are an error only for the modes that use them.
    let stale = render_plan(&plan, 44_100);
    assert_eq!(audition_mix(&plan, &stale, Some(&a), None, MixMode::TrackA, SR).unwrap().frames(), frame_count(23.95, SR));
    assert!(audition_mix(&plan, &stale, Some(&a), None, MixMode::Full, SR).is_err());
}

/// Crossfade edge cases: a track A that outlasts the transition is exactly
/// silent after it, and a B that launches at the transition end is a hard cut.
#[test]
fn crossfade_ends_cleanly_and_degenerates_to_a_cut() {
    let mut plan = busy_plan();
    let sr = SR as usize;
    let mut a = AudioBuffer::silent(SR, 2, 60 * sr);
    a.data.iter_mut().for_each(|v| *v = 0.5);
    let mut b = AudioBuffer::silent(SR, 1, 30 * sr);
    b.data.iter_mut().for_each(|v| *v = -0.25);
    plan.config.timeline.a_transition_time = Some(10.0);
    let bridge = silent_bridge(32 * sr);
    let cf = audition_mix(&plan, &bridge, Some(&a), Some(&b), MixMode::Crossfade, SR).unwrap();
    // Constant-power law inside the window: gA² + gB² = 1.
    for t in [20.5f64, 21.0, 22.0, 23.5] {
        let x = (t - 20.0) / 4.0 * std::f64::consts::FRAC_PI_2;
        let want = 0.5 * x.cos() - 0.25 * x.sin();
        assert!((cf.sample((t * SR as f64) as usize, 0) as f64 - want).abs() < 1e-5, "t {t}");
    }
    assert!(cf.data[24 * sr * 2..].iter().all(|v| *v == -0.25), "only B after the transition end");
    // B launching at the very end of the transition: A until then, B after.
    plan.config.timeline.b_launch = 16.0;
    let cut = audition_mix(&plan, &bridge, Some(&a), Some(&b), MixMode::Crossfade, SR).unwrap();
    assert!(cut.data[..24 * sr * 2].iter().all(|v| *v == 0.5));
    assert!(cut.data[24 * sr * 2..].iter().all(|v| *v == -0.25));
}

/// Placement edge cases: A starting after timeline zero, B read from past
/// its end, and non-finite timeline values.
#[test]
fn audition_placement_edge_cases() {
    let scale = 1.0e-7f32;
    let sr = SR as usize;
    let mut plan = TransitionPlan { config: TransitionConfig::demo(120.0, 170.0), total_duration: 6.0, transition_start: 2.0, ..Default::default() };
    plan.config.timeline.pre_roll = 2.0;
    plan.config.timeline.duration = 3.0;
    plan.config.timeline.post_roll = 1.0;
    plan.config.timeline.b_launch = 1.0;
    plan.config.timeline.a_transition_time = Some(0.5);
    let a = ramp(2 * sr, scale);
    let b = ramp(2 * sr, scale);
    let bridge = silent_bridge(6 * sr);
    // A time 0 is timeline 1.5 s: silence before, frame 1 of A at 1.5 s + 1 frame.
    let ta = audition_mix(&plan, &bridge, Some(&a), Some(&b), MixMode::TrackA, SR).unwrap();
    let start = sr + sr / 2;
    assert!(ta.data[..(start + 1) * 2].iter().all(|v| *v == 0.0));
    assert_eq!(ta.sample(start + 1, 0), scale);
    assert_eq!(ta.sample(start + 2 * sr - 1, 0), (2 * sr - 1) as f32 * scale);
    assert_eq!(ta.sample(start + 2 * sr, 0), 0.0);
    // B read from beyond its end is silent; a short B simply stops.
    plan.config.timeline.b_start_time = 5.0;
    assert_eq!(audition_mix(&plan, &bridge, None, Some(&b), MixMode::TrackB, SR).unwrap().peak(), 0.0);
    plan.config.timeline.b_start_time = 1.5;
    let tb = audition_mix(&plan, &bridge, None, Some(&b), MixMode::TrackB, SR).unwrap();
    assert_eq!(tb.sample(3 * sr, 0), (sr + sr / 2) as f32 * scale);
    assert_eq!(tb.sample(3 * sr + sr / 2 - 1, 0), (2 * sr - 1) as f32 * scale);
    assert_eq!(tb.sample(3 * sr + sr / 2, 0), 0.0);
    // Corrupt timeline values never panic or produce non-finite audio.
    for bad in [f64::NAN, f64::INFINITY, -1e300, 1e300] {
        let mut p = plan.clone();
        p.config.timeline.pre_roll = bad;
        p.config.timeline.b_launch = bad;
        p.config.timeline.b_start_time = bad;
        p.config.timeline.a_transition_time = Some(bad);
        p.config.timeline.duration = bad;
        // (A huge finite total would just be clamped to a 600 s render.)
        p.total_duration = if bad.is_finite() && bad > 0.0 { 6.0 } else { bad };
        for mode in MixMode::ALL {
            let mix = audition_mix(&p, &bridge, Some(&a), Some(&b), mode, SR).unwrap();
            assert!(mix.is_finite(), "{mode:?} with {bad}");
        }
        assert!(render_plan(&p, SR).combined.is_finite());
    }
}

/// `mix_into` must refuse a sample rate the synthesiser cannot handle (zero
/// or above `MAX_SAMPLE_RATE`) instead of trying to allocate for it: a 4 GHz
/// buffer with an offset of an hour would ask for terabytes.
#[test]
fn mix_into_rejects_unusable_sample_rates() {
    for rate in [0u32, u32::MAX, crate::instruments::MAX_SAMPLE_RATE + 1] {
        let mut dst = AudioBuffer::silent(rate, 2, 4);
        let src = AudioBuffer::from_mono(rate, vec![0.5; 4]);
        assert!(matches!(mix_into(&mut dst, &src, 0.0, 1.0), Err(rb_core::RbError::Audio(_))), "rate {rate}");
        assert_eq!(dst.frames(), 4, "rate {rate}: untouched");
    }
    let mut dst = AudioBuffer::silent(crate::instruments::MAX_SAMPLE_RATE, 2, 4);
    let src = AudioBuffer::from_mono(crate::instruments::MAX_SAMPLE_RATE, vec![0.5; 4]);
    mix_into(&mut dst, &src, 0.0, 1.0).unwrap();
}

/// A ducking threshold that is not a number must switch the ducking off,
/// not duck every frame at full depth.
#[test]
fn ducking_with_non_finite_threshold_is_off() {
    let mut key = AudioBuffer::silent(SR, 2, SR as usize);
    key.data.iter_mut().for_each(|v| *v = 0.5);
    let mut cfg = rb_core::DuckingConfig { threshold_db: f64::NAN, ..Default::default() };
    assert!(ducking_gains(&key, &cfg, 12.0, key.frames()).is_none());
    cfg.threshold_db = f64::NEG_INFINITY;
    assert!(ducking_gains(&key, &cfg, 12.0, key.frames()).is_none());
    cfg.threshold_db = -30.0;
    assert!(ducking_gains(&key, &cfg, 12.0, key.frames()).is_some());
}

/// Requirement 5: the two "track with the bridge" modes are that source
/// through its audition envelope plus the primary stem, ducking reduces the
/// source where the bridge sounds (Full / TrackABridge / TrackBBridge only),
/// and neither the stems nor the source-only modes are touched by it.
#[test]
fn track_with_bridge_modes_and_ducking_in_the_mix() {
    let sr = SR as usize;
    let mut plan = TransitionPlan { config: TransitionConfig::demo(120.0, 170.0), total_duration: 32.0, transition_start: 8.0, ..Default::default() };
    plan.config.timeline.a_transition_time = Some(24.0);
    // Primary: 0.25 over 10..12 s; secondary: 0.1 over 26..28 s.
    let mut primary = AudioBuffer::silent(SR, 2, 32 * sr);
    primary.data[10 * sr * 2..12 * sr * 2].iter_mut().for_each(|v| *v = 0.25);
    let mut secondary = AudioBuffer::silent(SR, 2, 32 * sr);
    secondary.data[26 * sr * 2..28 * sr * 2].iter_mut().for_each(|v| *v = 0.1);
    let mut combined = primary.clone();
    combined.data.iter_mut().zip(&secondary.data).for_each(|(c, s)| *c += s);
    let bridge = RenderedBridge { sample_rate: SR, primary, secondary, combined, ..Default::default() };
    let mut a = AudioBuffer::silent(SR, 2, 40 * sr);
    a.data.iter_mut().for_each(|v| *v = 0.5);
    let mut b = AudioBuffer::silent(SR, 2, 20 * sr);
    b.data.iter_mut().for_each(|v| *v = -0.4);
    let mix = |plan: &TransitionPlan, mode| audition_mix(plan, &bridge, Some(&a), Some(&b), mode, SR).unwrap();
    let ga = |t: f64| plan.config.timeline.gain_a.value_at(t - 8.0) as f32;
    let gb = |t: f64| plan.config.timeline.gain_b.value_at(t - 8.0) as f32;

    // No ducking (default): A through gain_a + primary only.
    let ab = mix(&plan, MixMode::TrackABridge);
    assert_eq!(ab.frames(), 32 * sr);
    assert!((ab.sample(11 * sr, 0) - (0.5 * ga(11.0) + 0.25)).abs() < 1e-6, "A + primary at 11 s");
    assert!((ab.sample(20 * sr + 5, 1) - 0.5 * ga(20.0)).abs() < 1e-3, "A fading at 20 s, no B");
    assert_eq!(ab.sample(27 * sr, 0), 0.0, "no secondary, A silent after its fade");
    let bb = mix(&plan, MixMode::TrackBBridge);
    assert_eq!(bb.sample(11 * sr, 0), 0.25, "primary alone before B launches");
    assert!((bb.sample(21 * sr, 0) + 0.4 * gb(21.0)).abs() < 1e-3, "B through gain_b");
    assert_eq!(bb.sample(27 * sr, 1), -0.4, "no secondary; B at unity");

    // Ducking A by 12 dB: Full and TrackABridge reduce A under the bridge.
    let mut ducked = plan.clone();
    ducked.config.ducking.depth_a_db = 12.0;
    let floor = rb_core::db_to_gain(-12.0);
    for mode in [MixMode::Full, MixMode::TrackABridge] {
        let m = mix(&ducked, mode);
        // Well inside the bridge block the reduction has settled at the cap.
        let under = m.sample(11 * sr, 0);
        assert!((under - (0.5 * floor + 0.25)).abs() < 2e-3, "{mode:?}: A ducked under the bridge: {under}");
        // Well before the bridge (and before the 5 ms lookahead) A is untouched.
        assert!((m.sample(9 * sr, 0) - 0.5).abs() < 1e-6, "{mode:?}: A untouched before the bridge");
        // Away from the bridge the ducked mix equals the same mix with a silent bridge.
        let m_silent = audition_mix(&ducked, &silent_bridge(32 * sr), Some(&a), Some(&b), mode, SR).unwrap();
        assert!(m.data[..9 * sr * 2] == m_silent.data[..9 * sr * 2], "{mode:?}: identical before the bridge");
        assert!(m.data[13 * sr * 2..26 * sr * 2] == m_silent.data[13 * sr * 2..26 * sr * 2], "{mode:?}: identical once the duck has released (before the secondary)");
    }
    // Source-only modes and B are not ducked by depth_a_db.
    assert!(mix(&ducked, MixMode::TrackA) == mix(&plan, MixMode::TrackA));
    assert!(mix(&ducked, MixMode::Crossfade) == mix(&plan, MixMode::Crossfade));
    assert!(mix(&ducked, MixMode::TrackBBridge) == mix(&plan, MixMode::TrackBBridge));
    // Ducking B by its own depth, keyed by the combined stem in Full.
    let mut ducked_b = plan.clone();
    ducked_b.config.ducking.depth_b_db = 6.0;
    let full = mix(&ducked_b, MixMode::Full);
    let under = full.sample(27 * sr, 0);
    let want = -0.4 * rb_core::db_to_gain(-6.0) + 0.1;
    assert!((under - want).abs() < 2e-3, "B ducked under the secondary in Full: {under} vs {want}");
    assert!((full.sample(25 * sr, 0) + 0.4).abs() < 1e-6, "B untouched away from the bridge");
}

/// Mixer solo rule for every rendered voice: soloing the single bridge's
/// reference layer silences the others, and a soloed reference is heard.
#[test]
fn solo_on_a_reference_layer_follows_the_mixer_rule() {
    let mut plan = busy_plan();
    plan.config.algorithm = rb_core::BridgeAlgorithm::SingleEuclidean;
    plan.single = Some(rb_core::SingleBridgeSummary::default());
    plan.source_a = voice(&[1.0, 2.0, 3.0], VoiceId::SourceA, 0.05);
    plan.source_b = voice(&[21.0, 22.0], VoiceId::SourceB, 0.05);
    let all = render_plan(&plan, SR);
    assert!(all.outgoing.peak() > 0.0 && all.incoming.peak() > 0.0 && all.primary.peak() > 0.0);
    plan.config.single.outgoing.solo = true;
    let solo = render_plan(&plan, SR);
    assert!(solo.outgoing.peak() > 0.0, "the soloed reference is heard");
    assert_eq!(solo.primary.peak(), 0.0);
    assert_eq!(solo.secondary.peak(), 0.0);
    assert_eq!(solo.incoming.peak(), 0.0);
    assert!(solo.combined == solo.outgoing);
    // Soloing the primary silences the references too.
    plan.config.single.outgoing.solo = false;
    plan.config.primary.solo = true;
    let p = render_plan(&plan, SR);
    assert!(p.primary.peak() > 0.0 && p.outgoing.peak() == 0.0 && p.incoming.peak() == 0.0);
    // Without the single bridge, a reference solo flag has no effect.
    plan.single = None;
    plan.config.primary.solo = false;
    plan.config.single.outgoing.solo = true;
    let m = render_plan(&plan, SR);
    assert!(m.primary.peak() > 0.0 && m.secondary.peak() > 0.0 && m.outgoing.is_empty());
}

/// The instrument recipe an external mirror (Klang Studio) needs is public.
#[test]
fn instrument_recipe_constants_are_public() {
    use crate::envelope::{DECAY_SHAPE, RELEASE_SHAPE};
    use crate::instruments::{HIHAT_FIRST_EDGE_SECONDS, HIHAT_LEVEL_WINDOW_SECONDS, HIHAT_TARGET_RMS, NOISE_GAIN_PROBE_SAMPLES, NOISE_PERC_TARGET_RMS};
    use std::hint::black_box as bb;
    assert!((bb(RELEASE_SHAPE) - 1e4f64.ln()).abs() < 1e-12);
    assert!(bb(DECAY_SHAPE) > 0.0 && bb(HIHAT_TARGET_RMS) > 0.0 && bb(NOISE_PERC_TARGET_RMS) > 0.0);
    assert_eq!(bb(HIHAT_FIRST_EDGE_SECONDS).len(), bb(crate::instruments::HIHAT_FREQS_HZ).len());
    assert!(bb(HIHAT_LEVEL_WINDOW_SECONDS) > 0.0 && bb(NOISE_GAIN_PROBE_SAMPLES) > 0);
}

/// Tiny sample rates collapse every window, delay and one-shot to zero or
/// one sample; nothing may panic and nothing may be non-finite.
#[test]
fn tiny_sample_rates_do_not_panic() {
    let plan = busy_plan();
    for sr in [1u32, 2, 7, 50] {
        for kind in InstrumentKind::ALL {
            let spec = InstrumentSpec::for_kind(kind);
            assert!(render_one_shot(&spec, 60, 100, sr).is_finite(), "{kind:?} at {sr}");
            let mut cfg = dry(kind);
            cfg.instrument.reverb = 0.5;
            assert!(render_voice(&voice(&[0.0, 0.3, 2.0], VoiceId::Primary, 0.5), &cfg, sr, 3.0).is_finite(), "{kind:?} voice at {sr}");
        }
        let bridge = render_plan(&plan, sr);
        assert!(bridge.combined.is_finite() && bridge.combined.frames() >= 32 * sr as usize, "plan at {sr}");
        let a = demo::track_a(120.0, 9.0, sr);
        let b = demo::track_b(170.0, 9.0, sr);
        assert!(a.is_finite() && b.is_finite() && a.frames() == 9 * sr as usize, "demo at {sr}");
        for mode in MixMode::ALL {
            let mix = audition_mix(&plan, &bridge, Some(&a), Some(&b), mode, sr).unwrap();
            assert!(mix.is_finite() && mix.frames() == bridge.combined.frames(), "{mode:?} at {sr}");
        }
        assert!(!demo::known_components_a(120.0, 9.0).is_empty());
    }
}
