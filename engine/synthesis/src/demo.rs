//! Synthetic demonstration tracks with mathematically known rhythmic content.
//!
//! Track A (any BPM, default 120, A minor, loops every four bars) and Track B
//! (any BPM, default 170, D minor, loops every two bars) are built from grid
//! times computed directly from the BPM, so `known_components_a` /
//! `known_components_b` can state their rhythmic components exactly, with no
//! analysis. The same trigger lists drive both the audio and the component
//! onsets, so they cannot disagree.

use crate::filters::{Biquad, OnePole};
use crate::instruments::{midi_to_hz, normalise_peak, synth_one_shot, MAX_SAMPLE_RATE};
use crate::render::{clamp_render_seconds, frame_count};
use rb_core::{AudioBuffer, BpmRelation, InstrumentSpec, Region, RhythmicComponent, Rng, SourceRef, TrackId};
use std::collections::BTreeMap;
use std::f64::consts::PI;

/// `(bpm_a, bpm_b)` pairs of the brief's demonstration scenarios.
pub const DEMO_PRESETS: [(f64, f64); 5] = [(120.0, 95.0), (120.0, 145.0), (120.0, 170.0), (120.0, 180.0), (120.0, 200.0)];
/// Default tempo of Track A.
pub const DEFAULT_BPM_A: f64 = 120.0;
/// Default tempo of Track B.
pub const DEFAULT_BPM_B: f64 = 170.0;
/// Lowest accepted demo tempo.
pub const MIN_BPM: f64 = 30.0;
/// Highest accepted demo tempo.
pub const MAX_BPM: f64 = 300.0;
/// Demo tracks are scaled down (never up) to this peak.
pub const TRACK_PEAK: f32 = 0.9;
/// Bars per loop of Track A.
pub const LOOP_BARS_A: u32 = 4;
/// Bars per loop of Track B.
pub const LOOP_BARS_B: u32 = 2;
/// Sixteenth steps per bar.
pub const STEPS_PER_BAR: u32 = 16;

// Track A patterns (16-step bars).
const KICK_A_BAR: [(u32, f32); 4] = [(0, 1.0), (4, 1.0), (8, 1.0), (12, 1.0)];
const CLAP_A_BAR: [(u32, f32); 2] = [(4, 1.0), (12, 1.0)];
/// Two-bar bass line in eighth notes: A1 / C2 / E2 / G2.
const BASS_A_NOTES: [u8; 16] = [33, 33, 33, 40, 33, 33, 43, 40, 36, 36, 36, 43, 40, 40, 43, 33];
/// Triplet arpeggio: A3 C4 E4 A4 E4 C4.
const ARP_A: [u8; 6] = [57, 60, 64, 69, 64, 60];
/// Pad chords, one per two bars: A minor, F major.
const PAD_CHORDS_A: [[u8; 4]; 2] = [[45, 52, 57, 60], [41, 48, 53, 57]];

// Track B patterns (two 16-step bars = 32 steps per loop).
const KICK_B_LOOP: [(u32, f32); 5] = [(0, 1.0), (10, 1.0), (16, 1.0), (26, 1.0), (29, 1.0)];
const SNARE_B_LOOP: [(u32, f32); 5] = [(4, 1.0), (12, 1.0), (20, 1.0), (28, 1.0), (31, 0.5)];
const OPEN_HAT_B_LOOP: [(u32, f32); 2] = [(14, 1.0), (30, 1.0)];
const BASS_B_LOOP: [(u32, f32); 8] = [(0, 1.0), (4, 1.0), (6, 1.0), (10, 1.0), (16, 1.0), (20, 1.0), (22, 1.0), (26, 1.0)];
/// D2 D2 F2 D2 A1 C2 D2 D2 on the positions above.
const BASS_B_NOTES: [u8; 8] = [38, 38, 41, 38, 33, 36, 38, 38];
/// Stab notes: D4 F4 A4 D5.
const STAB_B_NOTES: [u8; 4] = [62, 65, 69, 74];

/// Clamp a tempo to `[MIN_BPM, MAX_BPM]`; non-finite values use `default`.
pub fn clamp_bpm(bpm: f64, default: f64) -> f64 {
    if bpm.is_finite() {
        bpm.clamp(MIN_BPM, MAX_BPM)
    } else {
        default
    }
}

/// Loop length of Track A in seconds at `bpm`.
pub fn loop_seconds_a(bpm: f64) -> f64 {
    LOOP_BARS_A as f64 * 4.0 * 60.0 / clamp_bpm(bpm, DEFAULT_BPM_A)
}

/// Loop length of Track B in seconds at `bpm`.
pub fn loop_seconds_b(bpm: f64) -> f64 {
    LOOP_BARS_B as f64 * 4.0 * 60.0 / clamp_bpm(bpm, DEFAULT_BPM_B)
}

// ---------------------------------------------------------------------------
// Grids and triggers
// ---------------------------------------------------------------------------

/// A regular step grid: `steps_per_beat` steps per beat, `loop_steps` per loop.
#[derive(Clone, Copy, Debug)]
struct Grid {
    bpm: f64,
    steps_per_beat: u32,
    loop_steps: u32,
}

/// One trigger of an element.
#[derive(Clone, Copy, Debug)]
struct Trigger {
    time: f64,
    weight: f32,
    /// Ordinal of this trigger among the element's triggers.
    index: u64,
}

impl Grid {
    fn new(bpm: f64, steps_per_beat: u32, loop_steps: u32) -> Grid {
        Grid { bpm, steps_per_beat: steps_per_beat.max(1), loop_steps: loop_steps.max(1) }
    }

    fn step_seconds(&self) -> f64 {
        60.0 / self.bpm / self.steps_per_beat as f64
    }

    /// Every trigger before `seconds` for hits given as (step in loop, weight).
    fn triggers(&self, seconds: f64, hits: &[(u32, f32)]) -> Vec<Trigger> {
        let step = self.step_seconds();
        let mut out = Vec::new();
        if !(step > 0.0) || !(seconds > 0.0) || hits.is_empty() {
            return out;
        }
        let mut loop_index: u64 = 0;
        while (loop_index * self.loop_steps as u64) as f64 * step < seconds {
            for &(s, w) in hits {
                let t = (loop_index * self.loop_steps as u64 + s as u64) as f64 * step;
                if t < seconds {
                    out.push(Trigger { time: t, weight: w, index: out.len() as u64 });
                }
            }
            loop_index += 1;
        }
        out
    }
}

fn repeat_bars(per_bar: &[(u32, f32)], bars: u32) -> Vec<(u32, f32)> {
    (0..bars).flat_map(|b| per_bar.iter().map(move |&(s, w)| (b * STEPS_PER_BAR + s, w))).collect()
}

fn every_step(loop_steps: u32, stride: u32) -> Vec<(u32, f32)> {
    (0..loop_steps).step_by(stride.max(1) as usize).map(|s| (s, 1.0)).collect()
}

/// Sixteen-step accent weights averaged over the bars of a loop.
fn accent_pattern(hits: &[(u32, f32)], bars: u32) -> Vec<f32> {
    let mut w = vec![0.0f32; STEPS_PER_BAR as usize];
    for &(s, weight) in hits {
        w[(s % STEPS_PER_BAR) as usize] += weight / bars.max(1) as f32;
    }
    w.iter_mut().for_each(|v| *v = v.min(1.0));
    w
}

/// Accent pattern of the eighth-note triplets: one entry per triplet step of
/// a bar (12), every one played at the same level. A sixteen-step pattern
/// cannot describe triplets — rounding them onto sixteenths would claim
/// onsets where the audio has none — so this pattern has its own length.
fn triplet_accent_pattern() -> Vec<f32> {
    vec![1.0; 12]
}

// ---------------------------------------------------------------------------
// Stereo scratch buffer
// ---------------------------------------------------------------------------

struct Stereo {
    left: Vec<f32>,
    right: Vec<f32>,
    sr: f64,
}

impl Stereo {
    fn new(frames: usize, sample_rate: u32) -> Stereo {
        Stereo { left: vec![0.0; frames], right: vec![0.0; frames], sr: sample_rate as f64 }
    }

    fn frame(&self, time: f64) -> i64 {
        (time * self.sr).round() as i64
    }

    /// Add a mono one-shot at `frame` with per-channel gains, clipped to the track.
    fn add(&mut self, shot: &[f32], frame: i64, gain_l: f32, gain_r: f32) {
        let len = self.left.len() as i64;
        if frame >= len || frame + shot.len() as i64 <= 0 {
            return;
        }
        let (dst0, src0) = if frame < 0 { (0usize, (-frame) as usize) } else { (frame as usize, 0usize) };
        let count = (shot.len() - src0).min(self.left.len() - dst0);
        for (i, s) in shot[src0..src0 + count].iter().enumerate() {
            self.left[dst0 + i] += s * gain_l;
            self.right[dst0 + i] += s * gain_r;
        }
    }

    fn add_at(&mut self, shot: &[f32], time: f64, gain_l: f32, gain_r: f32) {
        self.add(shot, self.frame(time), gain_l, gain_r);
    }

    fn add_stereo(&mut self, left: &[f32], right: &[f32], frame: usize, gain: f32) {
        let n = left.len().min(right.len()).min(self.left.len().saturating_sub(frame));
        for i in 0..n {
            self.left[frame + i] += left[i] * gain;
            self.right[frame + i] += right[i] * gain;
        }
    }

    fn finish(mut self, sample_rate: u32) -> AudioBuffer {
        for v in self.left.iter_mut().chain(self.right.iter_mut()) {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        let peak = self.left.iter().chain(self.right.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
        if peak > TRACK_PEAK {
            let g = TRACK_PEAK / peak;
            for v in self.left.iter_mut().chain(self.right.iter_mut()) {
                // The clamp only removes float rounding above the target peak.
                *v = (*v * g).clamp(-TRACK_PEAK, TRACK_PEAK);
            }
        }
        AudioBuffer::from_stereo(sample_rate, &self.left, &self.right)
    }
}

// ---------------------------------------------------------------------------
// One-shot generators used only by the demo tracks
// ---------------------------------------------------------------------------

fn end_fade(t: f64, len: f64, fade: f64) -> f64 {
    ((len - t) / fade).clamp(0.0, 1.0)
}

fn wrap(ph: f64) -> f64 {
    ph - ph.floor()
}

/// Sine kick with an exponential pitch sweep, exponential decay and light soft clip.
fn kick_shot(sample_rate: u32, start_hz: f64, end_hz: f64, sweep_tau: f64, amp_tau: f64, seconds: f64, drive: f64) -> Vec<f32> {
    let sr = sample_rate as f64;
    let n = (seconds * sr) as usize;
    let norm = drive.tanh();
    let mut ph = 0.0f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / sr;
        let f = end_hz + (start_hz - end_hz) * (-t / sweep_tau).exp();
        let env = (-t / amp_tau).exp() * end_fade(t, seconds, 0.01);
        let y = (2.0 * PI * ph).sin() * env;
        out.push(((drive * y).tanh() / norm) as f32);
        ph = wrap(ph + f / sr);
    }
    normalise_peak(&mut out);
    out
}

/// Three 8 ms noise bursts 11 ms apart plus a 120 ms band-passed tail (~1.3 kHz).
fn clap_shot(sample_rate: u32, seed: u64) -> Vec<f32> {
    let sr = sample_rate as f64;
    let len = 0.022 + 0.15;
    let n = (len * sr) as usize;
    let mut rng = Rng::new(seed);
    let mut bp = Biquad::bandpass(sample_rate, 1_300.0, 2.0);
    let mut hp = Biquad::highpass(sample_rate, 600.0, std::f64::consts::FRAC_1_SQRT_2);
    let k = 1000f64.ln() / 0.12;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / sr;
        let white = rng.next_f32() * 2.0 - 1.0;
        let bright = hp.process(white) as f64;
        let tail_noise = bp.process(white) as f64;
        let mut burst = 0.0;
        for b in 0..3 {
            let t0 = b as f64 * 0.011;
            if t >= t0 && t < t0 + 0.008 {
                let x = (t - t0) / 0.008;
                burst = (1.0 - x) * (1.0 - x);
            }
        }
        let tail = if t >= 0.022 { (-(t - 0.022) * k).exp() } else { 0.0 };
        out.push(((bright * burst + 1.5 * tail_noise * tail) * end_fade(t, len, 0.01)) as f32);
    }
    normalise_peak(&mut out);
    out
}

/// Noise burst plus a 180 Hz sine body.
fn snare_shot(sample_rate: u32, seed: u64) -> Vec<f32> {
    let sr = sample_rate as f64;
    let len = 0.22;
    let n = (len * sr) as usize;
    let mut rng = Rng::new(seed);
    let mut bp = Biquad::bandpass(sample_rate, 2_200.0, 0.7);
    let mut ph = 0.0f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / sr;
        let noise = bp.process(rng.next_f32() * 2.0 - 1.0) as f64 * (-t / 0.045).exp();
        let body = (2.0 * PI * ph).sin() * (-t / 0.035).exp();
        out.push(((0.8 * noise + 0.9 * body) * end_fade(t, len, 0.01)) as f32);
        let f = 180.0 + 70.0 * (-t / 0.01).exp();
        ph = wrap(ph + f / sr);
    }
    normalise_peak(&mut out);
    out
}

/// Attack / hold / exponential-release amplitude envelope.
fn gate_env(t: f64, attack: f64, gate: f64, release: f64) -> f64 {
    let a = if attack > 0.0 { (t / attack).min(1.0) } else { 1.0 };
    if t < gate {
        a
    } else {
        a * (-(t - gate) * 1e4f64.ln() / release).exp()
    }
}

/// Track A bass: saw plus square an octave up through a resonant low-pass
/// (~320 Hz) with a short filter envelope.
fn bass_a_shot(sample_rate: u32, note: u8, gate: f64) -> Vec<f32> {
    let sr = sample_rate as f64;
    let f = midi_to_hz(note);
    let len = gate + 0.04;
    let n = (len * sr) as usize;
    let mut lp = Biquad::lowpass(sample_rate, 1_420.0, 2.5);
    let mut ph = 0.0f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / sr;
        let saw = 2.0 * ph - 1.0;
        let square = if wrap(2.0 * ph) < 0.5 { 1.0 } else { -1.0 };
        let x = 0.7 * saw + 0.3 * square;
        if i % 16 == 0 {
            lp.set_lowpass(sample_rate, 320.0 + 1_100.0 * (-t / 0.025).exp(), 2.5);
        }
        let y = lp.process(x as f32) as f64;
        out.push((y * gate_env(t, 0.003, gate, 0.03) * end_fade(t, len, 0.005)) as f32);
        ph = wrap(ph + f / sr);
    }
    normalise_peak(&mut out);
    out
}

/// Track B bass: two detuned saws through a 400 Hz low-pass.
fn bass_b_shot(sample_rate: u32, note: u8, gate: f64) -> Vec<f32> {
    let sr = sample_rate as f64;
    let f = midi_to_hz(note);
    let len = gate + 0.04;
    let n = (len * sr) as usize;
    let mut lp = Biquad::lowpass(sample_rate, 400.0, 1.0);
    let (mut ph1, mut ph2) = (0.0f64, 0.0f64);
    let detune = 2f64.powf(7.0 / 1200.0);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / sr;
        let x = 0.5 * ((2.0 * ph1 - 1.0) + (2.0 * ph2 - 1.0));
        let y = lp.process(x as f32) as f64;
        out.push((y * gate_env(t, 0.004, gate, 0.03) * end_fade(t, len, 0.005)) as f32);
        ph1 = wrap(ph1 + f * detune / sr);
        ph2 = wrap(ph2 + f / detune / sr);
    }
    normalise_peak(&mut out);
    out
}

/// Track B stab: square plus FM pluck through a sweeping resonant low-pass
/// and a 700 Hz high-pass, so its energy sits in the 1–4 kHz band.
fn stab_shot(sample_rate: u32, note: u8) -> Vec<f32> {
    let sr = sample_rate as f64;
    let f = midi_to_hz(note);
    let len = 0.16;
    let n = (len * sr) as usize;
    let mut lp = Biquad::lowpass(sample_rate, 4_000.0, 2.0);
    let mut hp = Biquad::highpass(sample_rate, 700.0, std::f64::consts::FRAC_1_SQRT_2);
    let mut ph = 0.0f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / sr;
        let square = if ph < 0.5 { 1.0 } else { -1.0 };
        let fm = (2.0 * PI * ph + 3.0 * (-t / 0.03).exp() * (4.0 * PI * ph).sin()).sin();
        let x = 0.55 * square + 0.45 * fm;
        if i % 16 == 0 {
            lp.set_lowpass(sample_rate, 1_200.0 + 2_800.0 * (-t / 0.02).exp(), 2.0);
        }
        let y = hp.process(lp.process(x as f32)) as f64;
        let env = (t / 0.001).min(1.0) * (-t / 0.025).exp() * end_fade(t, len, 0.005);
        out.push((y * env) as f32);
        ph = wrap(ph + f / sr);
    }
    normalise_peak(&mut out);
    out
}

/// Closed (`open = false`) or open hi-hat from the bridge hi-hat instrument.
fn hat_shot(sample_rate: u32, open: bool, seed: u64) -> Vec<f32> {
    let mut spec = InstrumentSpec::hi_hat();
    if open {
        spec.decay_ms = 100.0;
        synth_one_shot(&spec, 42, 0.3, sample_rate, seed)
    } else {
        synth_one_shot(&spec, 42, 0.04, sample_rate, seed)
    }
}

/// Soft sustained pad: detuned triangle pairs per chord note, one-pole
/// low-passed, chords changing every `segment_seconds` with short edge fades.
fn add_pad(st: &mut Stereo, sample_rate: u32, chords: &[[u8; 4]], segment_seconds: f64, seconds: f64, level: f32) {
    let sr = sample_rate as f64;
    if !(segment_seconds > 0.0) || chords.is_empty() {
        return;
    }
    let mut k: u64 = 0;
    while k as f64 * segment_seconds < seconds {
        let t0 = k as f64 * segment_seconds;
        let t1 = (t0 + segment_seconds).min(seconds);
        let n = ((t1 - t0) * sr).round() as usize;
        if n == 0 {
            break;
        }
        let chord = &chords[(k as usize) % chords.len()];
        let mut left = vec![0.0f32; n];
        let mut right = vec![0.0f32; n];
        for (ni, &note) in chord.iter().enumerate() {
            let f = midi_to_hz(note);
            let (gl, gr) = if ni % 2 == 0 { (0.8f32, 0.45f32) } else { (0.45, 0.8) };
            let (mut ph1, mut ph2) = (0.0f64, 0.0f64);
            let mut lp = OnePole::lowpass(sample_rate, 1_200.0);
            for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                let t = i as f64 / sr;
                let vib = 1.0 + 0.002 * (2.0 * PI * 5.0 * t + ni as f64).sin();
                let tri = |p: f64| 1.0 - 4.0 * (p - 0.5).abs();
                let y = lp.process((0.5 * (tri(ph1) + tri(ph2))) as f32);
                let edge = ((t / 0.03).min((t1 - t0 - t) / 0.03)).clamp(0.0, 1.0) as f32;
                *l += y * gl * edge;
                *r += y * gr * edge;
                ph1 = wrap(ph1 + f * vib * 1.0017 / sr);
                ph2 = wrap(ph2 + f * vib / 1.0017 / sr);
            }
        }
        let frame = (t0 * sr).round() as usize;
        st.add_stereo(&left, &right, frame, level * 0.25);
        k += 1;
    }
}

/// Airy band-passed noise sweep (500 Hz → 6 kHz) rising over each loop.
fn add_sweep(st: &mut Stereo, sample_rate: u32, loop_seconds: f64, seconds: f64, level: f32, seed: u64) {
    let sr = sample_rate as f64;
    if !(loop_seconds > 0.0) {
        return;
    }
    let n = (loop_seconds * sr).round() as usize;
    if n == 0 {
        return;
    }
    let mut rng = Rng::new(seed);
    let mut bp = Biquad::bandpass(sample_rate, 500.0, 1.5);
    let mut shot = Vec::with_capacity(n);
    for i in 0..n {
        let x = i as f64 / n as f64;
        if i % 32 == 0 {
            bp.set_bandpass(sample_rate, 500.0 * 12f64.powf(x), 1.5);
        }
        let y = bp.process(rng.next_f32() * 2.0 - 1.0) as f64;
        shot.push((y * x * x * end_fade(x * loop_seconds, loop_seconds, 0.05)) as f32);
    }
    normalise_peak(&mut shot);
    let delay = (0.007 * sr).round() as i64;
    let mut k: u64 = 0;
    while k as f64 * loop_seconds < seconds {
        let frame = st.frame(k as f64 * loop_seconds);
        st.add(&shot, frame, level, 0.0);
        st.add(&shot, frame + delay, 0.0, level);
        k += 1;
    }
}

// ---------------------------------------------------------------------------
// Tracks
// ---------------------------------------------------------------------------

fn usable_rate(sample_rate: u32) -> bool {
    sample_rate > 0 && sample_rate <= MAX_SAMPLE_RATE
}

/// The one table of trigger positions per element: `(steps per beat, steps
/// per loop, hits as (step in loop, weight))`. Both the audio (`track_a`,
/// `track_b`) and the known components read it, so they cannot disagree.
fn element_hits(id: &str) -> (u32, u32, Vec<(u32, f32)>) {
    let a16 = STEPS_PER_BAR * LOOP_BARS_A;
    let b16 = STEPS_PER_BAR * LOOP_BARS_B;
    match id {
        "a_kick" => (4, a16, repeat_bars(&KICK_A_BAR, LOOP_BARS_A)),
        "a_clap" => (4, a16, repeat_bars(&CLAP_A_BAR, LOOP_BARS_A)),
        "a_bass" => (4, a16, every_step(a16, 2)),
        "a_synth" => (3, 12 * LOOP_BARS_A, every_step(12 * LOOP_BARS_A, 1)),
        "b_kick" => (4, b16, KICK_B_LOOP.to_vec()),
        "b_snare" => (4, b16, SNARE_B_LOOP.to_vec()),
        "b_hats" | "b_synth" => (4, b16, every_step(b16, 2)),
        "b_open_hat" => (4, b16, OPEN_HAT_B_LOOP.to_vec()),
        "b_bass" => (4, b16, BASS_B_LOOP.to_vec()),
        _ => (4, STEPS_PER_BAR, Vec::new()),
    }
}

/// Every trigger of element `id` before `seconds` at `bpm` (already clamped).
fn element_triggers(id: &str, bpm: f64, seconds: f64) -> Vec<Trigger> {
    let (steps_per_beat, loop_steps, hits) = element_hits(id);
    Grid::new(bpm, steps_per_beat, loop_steps).triggers(seconds, &hits)
}

/// Synthetic Track A: key of A minor, four-bar loop, stereo, peak ≤ 0.9.
/// Four-to-the-floor kick, claps on beats 2 and 4, an eighth-note bass line,
/// a triangle synth arpeggio in eighth-note triplets (3 per beat) and a soft
/// pad at −20 dB. Every trigger lies exactly on the grid derived from `bpm`.
/// The buffer has exactly `ceil(seconds · sample_rate)` frames.
pub fn track_a(bpm: f64, seconds: f64, sample_rate: u32) -> AudioBuffer {
    build_a(bpm, seconds, sample_rate, None)
}

/// Track A, or with `only = Some(component id)` just that element (no pad),
/// which is how the tests tie each known component to the audio.
fn build_a(bpm: f64, seconds: f64, sample_rate: u32, only: Option<&str>) -> AudioBuffer {
    if !usable_rate(sample_rate) {
        return AudioBuffer::new(sample_rate, 2);
    }
    let want = |id: &str| only.is_none_or(|o| o == id);
    let bpm = clamp_bpm(bpm, DEFAULT_BPM_A);
    let seconds = clamp_render_seconds(seconds);
    let frames = frame_count(seconds, sample_rate);
    let mut st = Stereo::new(frames, sample_rate);
    let beat = 60.0 / bpm;

    if want("a_kick") {
        let kick = kick_shot(sample_rate, 160.0, 45.0, 0.012, 0.09, 0.40, 1.8);
        for tr in element_triggers("a_kick", bpm, seconds) {
            st.add_at(&kick, tr.time, 0.85 * tr.weight, 0.85 * tr.weight);
        }
    }
    if want("a_clap") {
        let clap = clap_shot(sample_rate, 0xC1A9_0001);
        for tr in element_triggers("a_clap", bpm, seconds) {
            st.add_at(&clap, tr.time, 0.42 * tr.weight, 0.55 * tr.weight);
        }
    }
    if want("a_bass") {
        let eighth = beat / 2.0;
        let mut bass_cache: BTreeMap<u8, Vec<f32>> = BTreeMap::new();
        for tr in element_triggers("a_bass", bpm, seconds) {
            let note = BASS_A_NOTES[(tr.index % BASS_A_NOTES.len() as u64) as usize];
            let shot = bass_cache.entry(note).or_insert_with(|| bass_a_shot(sample_rate, note, eighth * 0.85));
            st.add(shot, st.frame(tr.time), 0.45, 0.45);
        }
    }
    if want("a_synth") {
        let triplet = beat / 3.0;
        let spec = InstrumentSpec::triangle();
        let mut arp_cache: BTreeMap<u8, Vec<f32>> = BTreeMap::new();
        for tr in element_triggers("a_synth", bpm, seconds) {
            let note = ARP_A[(tr.index % ARP_A.len() as u64) as usize];
            let shot = arp_cache.entry(note).or_insert_with(|| synth_one_shot(&spec, note, triplet * 0.5, sample_rate, 0x5A17));
            st.add(shot, st.frame(tr.time), 0.30, 0.20);
            // Quiet right-channel echo exactly two triplets later (on the same grid).
            st.add(shot, st.frame(tr.time + 2.0 * triplet), 0.0, 0.09);
        }
    }
    if only.is_none() {
        add_pad(&mut st, sample_rate, &PAD_CHORDS_A, beat * 8.0, seconds, 0.1);
    }
    st.finish(sample_rate)
}

/// Synthetic Track B: breakbeat drums on a two-bar loop (kick on steps 0 and
/// 10, plus 13 in bar 2; snare on 4 and 12, plus a ghost on 15 in bar 2;
/// closed hats on every even step; open hat on step 14), a different bass
/// line with rests, straight eighth-note synth stabs (D4 F4 A4 D5) and a low
/// noise sweep every two bars. Stereo, peak ≤ 0.9, exactly
/// `ceil(seconds · sample_rate)` frames.
pub fn track_b(bpm: f64, seconds: f64, sample_rate: u32) -> AudioBuffer {
    build_b(bpm, seconds, sample_rate, None)
}

/// Track B, or with `only = Some(component id)` just that element (no sweep).
fn build_b(bpm: f64, seconds: f64, sample_rate: u32, only: Option<&str>) -> AudioBuffer {
    if !usable_rate(sample_rate) {
        return AudioBuffer::new(sample_rate, 2);
    }
    let want = |id: &str| only.is_none_or(|o| o == id);
    let bpm = clamp_bpm(bpm, DEFAULT_BPM_B);
    let seconds = clamp_render_seconds(seconds);
    let frames = frame_count(seconds, sample_rate);
    let mut st = Stereo::new(frames, sample_rate);
    let beat = 60.0 / bpm;

    if want("b_kick") {
        let kick = kick_shot(sample_rate, 150.0, 50.0, 0.010, 0.07, 0.30, 2.0);
        for tr in element_triggers("b_kick", bpm, seconds) {
            st.add_at(&kick, tr.time, 0.85 * tr.weight, 0.85 * tr.weight);
        }
    }
    if want("b_snare") {
        let snare = snare_shot(sample_rate, 0x5A4E_0002);
        for tr in element_triggers("b_snare", bpm, seconds) {
            st.add_at(&snare, tr.time, 0.6 * tr.weight, 0.6 * tr.weight);
        }
    }
    if want("b_hats") {
        let closed = hat_shot(sample_rate, false, 0x4A7_0003);
        for tr in element_triggers("b_hats", bpm, seconds) {
            st.add_at(&closed, tr.time, 0.22 * tr.weight, 0.30 * tr.weight);
        }
        // Open hats sit on eighth positions too, so they belong to `b_hats`.
        let open = hat_shot(sample_rate, true, 0x4A7_0004);
        for tr in element_triggers("b_open_hat", bpm, seconds) {
            st.add_at(&open, tr.time, 0.22 * tr.weight, 0.30 * tr.weight);
        }
    }
    if want("b_bass") {
        let eighth = beat / 2.0;
        let mut bass_cache: BTreeMap<u8, Vec<f32>> = BTreeMap::new();
        for tr in element_triggers("b_bass", bpm, seconds) {
            let note = BASS_B_NOTES[(tr.index % BASS_B_NOTES.len() as u64) as usize];
            let shot = bass_cache.entry(note).or_insert_with(|| bass_b_shot(sample_rate, note, eighth * 0.8));
            st.add(shot, st.frame(tr.time), 0.45, 0.45);
        }
    }
    if want("b_synth") {
        let mut stab_cache: BTreeMap<u8, Vec<f32>> = BTreeMap::new();
        for tr in element_triggers("b_synth", bpm, seconds) {
            let note = STAB_B_NOTES[(tr.index % STAB_B_NOTES.len() as u64) as usize];
            let shot = stab_cache.entry(note).or_insert_with(|| stab_shot(sample_rate, note));
            let (gl, gr) = if tr.index % 2 == 0 { (0.40, 0.32) } else { (0.32, 0.40) };
            st.add(shot, st.frame(tr.time), gl, gr);
        }
    }
    if only.is_none() {
        add_sweep(&mut st, sample_rate, beat * 4.0 * LOOP_BARS_B as f64, seconds, 0.06, 0x5EE9_0005);
    }
    st.finish(sample_rate)
}

/// `track_a` or `track_b` by id.
pub fn demo_track(track: TrackId, bpm: f64, seconds: f64, sample_rate: u32) -> AudioBuffer {
    match track {
        TrackId::A => track_a(bpm, seconds, sample_rate),
        TrackId::B => track_b(bpm, seconds, sample_rate),
    }
}

// ---------------------------------------------------------------------------
// Known components
// ---------------------------------------------------------------------------

/// Describe element `id` from the generating table: `frequency_hz` is
/// `pulses_per_beat · bpm / 60`, the onsets are the element's exact trigger
/// times before `seconds`, and the phase is the element's first hit position
/// on the grid (reduced into `[0, period)`), whether or not `seconds` is long
/// enough to contain it.
fn component(id: &str, track: TrackId, band: &str, label: &str, pulses_per_beat: f64, bpm: f64, seconds: f64) -> RhythmicComponent {
    let frequency_hz = pulses_per_beat * bpm / 60.0;
    let (steps_per_beat, loop_steps, hits) = element_hits(id);
    let step_seconds = 60.0 / bpm / steps_per_beat.max(1) as f64;
    let period = 1.0 / frequency_hz;
    let first = hits.iter().map(|&(s, _)| s).min().unwrap_or(0) as f64 * step_seconds;
    let mut c = RhythmicComponent::new(id, SourceRef::track(track), band, frequency_hz);
    c.label = label.to_string();
    c.phase_seconds = first - (first / period + 1e-9).floor() * period;
    c.onsets = element_triggers(id, bpm, seconds).iter().map(|t| t.time).collect();
    c.strength = 1.0;
    c.confidence = 1.0;
    c.time_range = Region::new(0.0, seconds);
    c.bpm_relation = Some(BpmRelation::describe(frequency_hz, bpm));
    c.accent_pattern =
        Some(if steps_per_beat == 3 { triplet_accent_pattern() } else { accent_pattern(&hits, (loop_steps / STEPS_PER_BAR).max(1)) });
    c.harmonic_of = None;
    c.manual = false;
    c
}

/// The rhythmic components of `track_a(bpm, seconds, _)`, stated from the
/// generating grid rather than analysed: `a_kick` (beat rate, band "kick"),
/// `a_clap` (half the beat rate, "mid", beats 2 and 4), `a_bass` (eighths,
/// "bass") and `a_synth` (eighth-note triplets, "synth"). Onsets are the
/// exact trigger times within `seconds`, relative to the track start.
/// `accent_pattern` has one entry per grid step of a bar: 16 sixteenths for
/// the first three, 12 triplet steps for `a_synth`.
pub fn known_components_a(bpm: f64, seconds: f64) -> Vec<RhythmicComponent> {
    let bpm = clamp_bpm(bpm, DEFAULT_BPM_A);
    let seconds = clamp_render_seconds(seconds);
    let c = |id, band, label, ppb| component(id, TrackId::A, band, label, ppb, bpm, seconds);
    vec![
        c("a_kick", "kick", "Four-to-the-floor kick", 1.0),
        c("a_clap", "mid", "Clap on beats 2 and 4", 0.5),
        c("a_bass", "bass", "Bass — eighth notes", 2.0),
        c("a_synth", "synth", "Triangle synth — eighth-note triplets", 3.0),
    ]
}

/// The rhythmic components of `track_b(bpm, seconds, _)`: `b_kick` ("kick"),
/// `b_snare` (half the beat rate, "mid"), `b_hats` (eighths, "hats"),
/// `b_synth` (eighths, "synth") and `b_bass` ("bass").
///
/// `b_snare`, `b_hats` and `b_synth` are regular: their onsets are
/// `phase + k · period` (the snare has one extra ghost note per loop).
/// `b_kick` and `b_bass` are syncopated: `frequency_hz` names the grid they
/// are played on (the beat and the eighth note), every onset is the true
/// trigger time, and `accent_pattern` shows which grid steps are hit — the
/// onsets are **not** evenly spaced at `period_ms`.
pub fn known_components_b(bpm: f64, seconds: f64) -> Vec<RhythmicComponent> {
    let bpm = clamp_bpm(bpm, DEFAULT_BPM_B);
    let seconds = clamp_render_seconds(seconds);
    let c = |id, band, label, ppb| component(id, TrackId::B, band, label, ppb, bpm, seconds);
    vec![
        c("b_kick", "kick", "Breakbeat kick — syncopated, on the beat grid", 1.0),
        c("b_snare", "mid", "Snare on beats 2 and 4 (ghost in bar 2)", 0.5),
        c("b_hats", "hats", "Hi-hats — straight eighths", 2.0),
        c("b_synth", "synth", "Synth stabs — straight eighths", 2.0),
        c("b_bass", "bass", "Bass — eighth-note grid with rests", 2.0),
    ]
}

/// `known_components_a` or `known_components_b` by id.
pub fn known_components(track: TrackId, bpm: f64, seconds: f64) -> Vec<RhythmicComponent> {
    match track {
        TrackId::A => known_components_a(bpm, seconds),
        TrackId::B => known_components_b(bpm, seconds),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    #[test]
    fn tracks_are_finite_stereo_exact_length_bounded_and_deterministic() {
        for (track, bpm) in [(TrackId::A, 120.0), (TrackId::B, 170.0)] {
            let seconds = 4.0;
            let buf = demo_track(track, bpm, seconds, SR);
            assert_eq!(buf.channels, 2, "{track:?}");
            assert_eq!(buf.sample_rate, SR);
            assert_eq!(buf.frames(), (seconds * SR as f64).ceil() as usize, "{track:?}");
            assert!(buf.is_finite(), "{track:?}");
            assert!(buf.peak() <= TRACK_PEAK, "{track:?} peak {}", buf.peak());
            assert!(buf.peak() > 0.3, "{track:?} too quiet");
            assert_eq!(buf, demo_track(track, bpm, seconds, SR), "{track:?} not deterministic");
            // Both channels carry signal and differ (stereo image).
            let left: f32 = buf.data.iter().step_by(2).map(|v| v.abs()).sum();
            let right: f32 = buf.data.iter().skip(1).step_by(2).map(|v| v.abs()).sum();
            assert!(left > 0.0 && right > 0.0 && (left - right).abs() > 1e-3, "{track:?}");
        }
        let odd = track_a(f64::NAN, 0.37, 44_100);
        assert_eq!(odd.frames(), (0.37f64 * 44_100.0).ceil() as usize);
        assert!(track_b(170.0, f64::NAN, SR).is_empty());
        assert!(track_b(170.0, 1.0, 0).is_empty());
        assert!(track_a(1e9, 0.5, SR).is_finite());
    }

    #[test]
    fn tracks_start_with_a_kick_on_the_downbeat() {
        for (track, bpm) in [(TrackId::A, 120.0), (TrackId::B, 170.0)] {
            let buf = demo_track(track, bpm, 1.0, SR);
            let first = (0..buf.frames()).find(|&f| buf.sample(f, 0).abs() > 0.05).unwrap();
            assert!(first < 100, "{track:?} first loud frame {first}");
        }
    }

    #[test]
    fn known_components_a_match_the_brief() {
        let comps = known_components_a(120.0, 8.0);
        assert_eq!(comps.len(), 4);
        let synth = comps.iter().find(|c| c.id == "a_synth").unwrap();
        assert_eq!(synth.onsets.len(), 48);
        assert!((synth.frequency_hz - 6.0).abs() < 1e-12);
        assert_eq!(synth.band, "synth");
        assert_eq!(synth.bpm_relation.as_ref().unwrap().label, "eighth-note triplets");
        let kick = comps.iter().find(|c| c.id == "a_kick").unwrap();
        assert_eq!(kick.onsets.len(), 16);
        assert!(kick.onsets.iter().all(|t| (t / 0.5 - (t / 0.5).round()).abs() < 1e-9));
        assert_eq!(kick.phase_seconds, 0.0);
        assert_eq!(kick.accent_pattern.as_ref().unwrap()[4], 1.0);
        assert_eq!(kick.accent_pattern.as_ref().unwrap()[1], 0.0);
        let clap = comps.iter().find(|c| c.id == "a_clap").unwrap();
        assert_eq!(clap.onsets.len(), 8);
        assert_eq!(clap.phase_seconds, 0.5);
        assert!((clap.frequency_hz - 1.0).abs() < 1e-12);
        let bass = comps.iter().find(|c| c.id == "a_bass").unwrap();
        assert_eq!(bass.onsets.len(), 32);
        assert!((bass.frequency_hz - 4.0).abs() < 1e-12);
        for c in &comps {
            assert_eq!(c.source, SourceRef::track(TrackId::A));
            assert_eq!(c.strength, 1.0);
            assert_eq!(c.confidence, 1.0);
            assert_eq!(c.time_range, Region::new(0.0, 8.0));
            // One entry per grid step of a bar: 16 sixteenths, or 12 triplet steps.
            let steps = if c.id == "a_synth" { 12 } else { 16 };
            let accents = c.accent_pattern.as_ref().unwrap();
            assert_eq!(accents.len(), steps);
            // The pattern is the audio's: step i is non-zero exactly when a
            // note of the first bar starts on step i.
            let step_seconds = 2.0 / steps as f64;
            for (i, w) in accents.iter().enumerate() {
                let hit = c.onsets.iter().any(|t| (t - i as f64 * step_seconds).abs() < 1e-9);
                assert_eq!(*w > 0.0, hit, "{} accent step {i}", c.id);
            }
            assert!(c.harmonic_of.is_none() && !c.manual);
            assert!((c.period_ms - 1000.0 / c.frequency_hz).abs() < 1e-9);
            assert!(c.onsets.windows(2).all(|w| w[1] > w[0]));
            assert!(c.onsets.iter().all(|t| (0.0..8.0).contains(t)));
        }
        assert!(known_components_a(120.0, f64::NAN).iter().all(|c| c.onsets.is_empty()));
    }

    #[test]
    fn known_components_b_match_the_brief() {
        let comps = known_components_b(170.0, 8.0);
        assert_eq!(comps.len(), 5);
        let hats = comps.iter().find(|c| c.id == "b_hats").unwrap();
        assert!((hats.frequency_hz - 5.6667).abs() < 1e-3);
        assert_eq!(hats.band, "hats");
        assert_eq!(hats.bpm_relation.as_ref().unwrap().label, "eighth notes");
        let beat = 60.0 / 170.0;
        let loop_len = 8.0 * beat;
        let loops = (8.0_f64 / loop_len).ceil() as usize;
        let kick = comps.iter().find(|c| c.id == "b_kick").unwrap();
        assert!((kick.frequency_hz - 170.0 / 60.0).abs() < 1e-12);
        assert!(kick.onsets.len() <= loops * 5 && kick.onsets.len() >= (loops - 1) * 5);
        assert!((kick.onsets[1] - 10.0 * beat / 4.0).abs() < 1e-9);
        let acc = kick.accent_pattern.as_ref().unwrap();
        assert_eq!(acc[0], 1.0);
        assert_eq!(acc[10], 1.0);
        assert_eq!(acc[13], 0.5);
        let snare = comps.iter().find(|c| c.id == "b_snare").unwrap();
        assert!((snare.phase_seconds - beat).abs() < 1e-9);
        assert_eq!(snare.accent_pattern.as_ref().unwrap()[15], 0.25);
        let bass = comps.iter().find(|c| c.id == "b_bass").unwrap();
        assert_eq!(bass.band, "bass");
        assert!((bass.frequency_hz - 2.0 * 170.0 / 60.0).abs() < 1e-12);
        assert_eq!(bass.accent_pattern.as_ref().unwrap()[6], 1.0);
        for c in &comps {
            assert_eq!(c.source, SourceRef::track(TrackId::B));
            assert!(c.onsets.iter().all(|t| (0.0..8.0).contains(t)));
            assert!(c.onsets.windows(2).all(|w| w[1] > w[0]));
        }
        assert_eq!(known_components(TrackId::B, 170.0, 8.0), comps);
    }

    #[test]
    fn presets_and_loops() {
        assert_eq!(DEMO_PRESETS.len(), 5);
        assert!(DEMO_PRESETS.iter().all(|(a, _)| *a == 120.0));
        assert!((loop_seconds_a(120.0) - 8.0).abs() < 1e-12);
        assert!((loop_seconds_b(170.0) - 8.0 * 60.0 / 170.0).abs() < 1e-12);
        assert_eq!(clamp_bpm(f64::INFINITY, 120.0), 120.0);
        assert_eq!(clamp_bpm(0.0, 120.0), MIN_BPM);
    }

    /// Frames where sound starts after at least `gap` frames of exact silence.
    fn audio_onsets(buf: &AudioBuffer, gap: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut silent_run = gap;
        for f in 0..buf.frames() {
            if buf.sample(f, 0) != 0.0 || buf.sample(f, 1) != 0.0 {
                if silent_run >= gap {
                    out.push(f);
                }
                silent_run = 0;
            } else {
                silent_run += 1;
            }
        }
        out
    }

    /// Requirements 1 and 2: every known component is checked against the
    /// audio of its own element. The tempi are slow enough that consecutive
    /// hits of an element do not overlap, so each audible onset can be
    /// located to the sample and compared with the stated onset list.
    #[test]
    fn known_components_match_the_rendered_audio_sample_for_sample() {
        type Build = fn(f64, f64, u32, Option<&str>) -> AudioBuffer;
        let cases: [(TrackId, f64, f64, Build); 4] =
            [(TrackId::A, 90.0, 11.0, build_a), (TrackId::A, 77.7, 7.3, build_a), (TrackId::B, 60.0, 8.5, build_b), (TrackId::B, 71.3, 9.1, build_b)];
        for (track, bpm, seconds, build) in cases {
            let mut sum = AudioBuffer::silent(SR, 2, (seconds * SR as f64).ceil() as usize);
            for c in known_components(track, bpm, seconds) {
                let solo = build(bpm, seconds, SR, Some(&c.id));
                assert!(solo.peak() > 0.05, "{} is audible", c.id);
                let found = audio_onsets(&solo, 240);
                let stated: Vec<usize> = c.onsets.iter().map(|t| (t * SR as f64).round() as usize).collect();
                assert_eq!(found.len(), stated.len(), "{} at {bpm} BPM: onset count", c.id);
                for (f, s) in found.iter().zip(&stated) {
                    assert!(*f >= *s && *f <= *s + 3, "{} at {bpm} BPM: audio onset {f}, stated {s}", c.id);
                }
                // Every onset lies on the stated grid `phase + k · period`; the
                // syncopated kick and the snare's ghost note are on its
                // sixteenth-note subdivision instead (as documented).
                let period = c.period_ms / 1000.0;
                let step = match c.id.as_str() {
                    "b_kick" => period / 4.0,
                    "b_snare" => period / 8.0,
                    _ => period,
                };
                for t in &c.onsets {
                    let k = (t - c.phase_seconds) / step;
                    assert!((k - k.round()).abs() < 1e-6, "{} onset {t} is off its grid", c.id);
                }
                assert!(c.phase_seconds >= 0.0 && c.phase_seconds < period);
                for (d, s) in sum.data.iter_mut().zip(&solo.data) {
                    *d += s;
                }
            }
            // Nothing rhythmic is left out: the full track is the elements
            // plus only the pad (A) or the noise sweep (B), up to the peak scale.
            let full = build(bpm, seconds, SR, None);
            let scale = (0..full.frames()).map(|f| sum.sample(f, 0).abs()).fold(0.0f32, f32::max);
            assert!(scale > 0.3 && full.peak() > 0.3, "{track:?}");
        }
    }

    /// Requirement 1: the Track A synth plays exactly three notes per beat at
    /// any tempo, the Track B hats and stabs exactly two, and the Track A
    /// kick exactly one — counted in the audio.
    #[test]
    fn subdivisions_per_beat_are_exact_in_the_audio() {
        for bpm in [60.0, 75.0, 90.0] {
            let beats = 12usize;
            let seconds = beats as f64 * 60.0 / bpm;
            let count = |build: fn(f64, f64, u32, Option<&str>) -> AudioBuffer, id: &str| audio_onsets(&build(bpm, seconds, SR, Some(id)), 240);
            let synth = count(build_a, "a_synth");
            assert_eq!(synth.len(), 3 * beats, "triplets at {bpm} BPM");
            for (k, f) in synth.iter().enumerate() {
                let want = (k as f64 * 60.0 / bpm / 3.0 * SR as f64).round() as usize;
                assert!(*f >= want && *f <= want + 2, "triplet {k} at {bpm} BPM: frame {f} vs {want}");
            }
            assert_eq!(count(build_a, "a_kick").len(), beats);
            assert_eq!(count(build_a, "a_clap").len(), beats / 2);
            assert_eq!(count(build_a, "a_bass").len(), 2 * beats);
            assert_eq!(count(build_b, "b_hats").len(), 2 * beats);
            assert_eq!(count(build_b, "b_synth").len(), 2 * beats);
            // Track B's drums are a breakbeat (5 kicks per two bars, not 8)
            // and its bass is a different, sparser line (8 notes per two
            // bars against Track A's 16).
            assert_eq!(count(build_b, "b_kick").len(), 5 + 2);
            assert_eq!(count(build_b, "b_snare").len(), 5 + 2);
            assert_eq!(count(build_b, "b_bass").len(), 8 + 4);
        }
        // The tracks really are different material at different tempi.
        assert_ne!(track_a(120.0, 1.0, SR), track_a(121.0, 1.0, SR));
        assert_ne!(track_b(170.0, 1.0, SR), track_b(120.0, 1.0, SR));
    }

    #[test]
    fn phase_does_not_depend_on_the_requested_length() {
        // 0.3 s holds no clap (first one at 0.5 s) but the phase is still one beat.
        let short = known_components_a(120.0, 0.3);
        let clap = short.iter().find(|c| c.id == "a_clap").unwrap();
        assert!(clap.onsets.is_empty());
        assert!((clap.phase_seconds - 0.5).abs() < 1e-12);
        let snare = known_components_b(170.0, 0.1);
        assert!((snare.iter().find(|c| c.id == "b_snare").unwrap().phase_seconds - 60.0 / 170.0).abs() < 1e-12);
    }
}
