//! Voice rendering, mixing helpers, source gain envelopes, the soft limiter,
//! the bridge stems (`render_plan`) and the audition mix.

use crate::instruments::{synth_one_shot, velocity_to_amplitude, MAX_SAMPLE_RATE};
use crate::reverb;
use rb_core::{
    db_to_gain, AudioBuffer, DuckingConfig, EnvPoint, Envelope, MixMode, NoteEvent, RbError, RbResult, RenderedBridge, TransitionPlan, VoiceConfig,
    VoiceEvents, VoiceId,
};
use std::f64::consts::FRAC_PI_2;

/// Longest render (seconds) `render_voice`, `render_plan` and `audition_mix`
/// will produce; longer requests are clamped.
pub const MAX_RENDER_SECONDS: f64 = 600.0;
/// Largest absolute mix offset accepted by `mix_into` (seconds).
pub const MAX_OFFSET_SECONDS: f64 = 3_600.0;
/// Below this absolute level the limiter is the identity.
pub const LIMIT_KNEE: f32 = 0.8;
/// Lowest voice gain accepted (dB); non-finite gains become 0 dB.
pub const MIN_GAIN_DB: f64 = -120.0;
/// Highest voice gain accepted (dB).
pub const MAX_GAIN_DB: f64 = 24.0;

/// Clamp a duration to `[0, MAX_RENDER_SECONDS]`; non-finite becomes 0.
pub fn clamp_render_seconds(seconds: f64) -> f64 {
    if seconds.is_finite() && seconds > 0.0 {
        seconds.min(MAX_RENDER_SECONDS)
    } else {
        0.0
    }
}

/// `ceil(seconds · sample_rate)` frames, with products within 1e-6 of an
/// integer rounded to it (so 0.1 s at 48 kHz is 4 800 frames, not 4 801).
pub fn frame_count(seconds: f64, sample_rate: u32) -> usize {
    let x = clamp_render_seconds(seconds) * sample_rate as f64;
    let r = x.round();
    if (x - r).abs() < 1e-6 {
        r as usize
    } else {
        x.ceil() as usize
    }
}

/// Constant-power pan gains `(left, right)` for `pan ∈ [−1, 1]`.
pub fn pan_gains(pan: f64) -> (f32, f32) {
    let p = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
    let theta = (p + 1.0) * std::f64::consts::FRAC_PI_4;
    (theta.cos() as f32, theta.sin() as f32)
}

/// Linear gain for a voice gain in dB (clamped; non-finite is unity).
pub fn voice_gain(gain_db: f64) -> f32 {
    if gain_db.is_finite() {
        db_to_gain(gain_db.clamp(MIN_GAIN_DB, MAX_GAIN_DB))
    } else {
        1.0
    }
}

/// Deterministic per-event seed for the noise generators.
fn event_seed(index: usize, ev: &NoteEvent) -> u64 {
    (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ev.time.to_bits().rotate_left(17) ^ ((ev.note as u64) << 8) ^ (ev.step as u64)
}

fn sanitize(buf: &mut AudioBuffer) {
    for v in &mut buf.data {
        if !v.is_finite() {
            *v = 0.0;
        }
    }
}

/// Render one voice's events to a stereo buffer of at least
/// `ceil(total_seconds · sample_rate)` frames (grown to cover the last note's
/// release and reverb tail when that ends later).
///
/// Each note is synthesised as a one-shot of `cfg.instrument` at pitch
/// `440 · 2^((note − 69) / 12)` (pitched kinds), amplitude
/// `(velocity / 127)^1.5`, sustained for `event.duration`, placed at frame
/// `round(time · sample_rate)` and summed. The sum is then panned
/// (constant power, `cfg.pan`), scaled by `cfg.gain_db` and sent through the
/// Schroeder reverb when `cfg.instrument.reverb > 0`. A muted or disabled
/// voice, or an empty event list, gives silence of the full length. The
/// output never contains NaN. A zero or unsupported sample rate yields an
/// empty buffer.
pub fn render_voice(events: &VoiceEvents, cfg: &VoiceConfig, sample_rate: u32, total_seconds: f64) -> AudioBuffer {
    if sample_rate == 0 || sample_rate > MAX_SAMPLE_RATE {
        return AudioBuffer::new(sample_rate, 2);
    }
    let frames = frame_count(total_seconds, sample_rate);
    if cfg.mute || !cfg.enabled || events.events.is_empty() {
        return AudioBuffer::silent(sample_rate, 2, frames);
    }
    let sr = sample_rate as f64;
    let mut mono: Vec<f32> = vec![0.0; frames];
    let mut last_end = 0usize;
    for (index, ev) in events.events.iter().enumerate() {
        if !ev.time.is_finite() || ev.time > MAX_RENDER_SECONDS || ev.velocity == 0 {
            continue;
        }
        let amp = velocity_to_amplitude(ev.velocity);
        let shot = synth_one_shot(&cfg.instrument, ev.note, ev.duration, sample_rate, event_seed(index, ev));
        if shot.is_empty() {
            continue;
        }
        let start = (ev.time * sr).round() as i64;
        if start + shot.len() as i64 <= 0 {
            continue;
        }
        let (dst0, src0) = if start < 0 { (0usize, (-start) as usize) } else { (start as usize, 0usize) };
        let count = shot.len() - src0;
        if mono.len() < dst0 + count {
            mono.resize(dst0 + count, 0.0);
        }
        for (d, s) in mono[dst0..dst0 + count].iter_mut().zip(&shot[src0..]) {
            *d += s * amp;
        }
        last_end = last_end.max(dst0 + count);
    }
    let (gl, gr) = pan_gains(cfg.pan);
    let g = voice_gain(cfg.gain_db);
    let mut out = AudioBuffer::new(sample_rate, 2);
    out.data.reserve(mono.len() * 2);
    for v in &mono {
        out.data.push(v * gl * g);
        out.data.push(v * gr * g);
    }
    let wet = reverb::wet_amount(cfg.instrument.reverb);
    if wet > 0.0 && last_end > 0 {
        let tail = (reverb::tail_seconds(wet) * sr).ceil() as usize;
        out.ensure_frames(frames.max(last_end + tail));
        reverb::apply_reverb(&mut out, wet);
    }
    out.ensure_frames(frames);
    sanitize(&mut out);
    out
}

/// Add `count` frames of `src` (from `src0`) into `dst` (from `dst0`) with a
/// per-frame gain. Mono sources are broadcast to every destination channel,
/// multi-channel sources into a mono destination are averaged, and other
/// mismatches map destination channel `c` to source channel `min(c, last)`.
fn add_frames(dst: &mut AudioBuffer, src: &AudioBuffer, dst0: usize, src0: usize, count: usize, gain: &dyn Fn(usize) -> f32) {
    let dch = dst.channels as usize;
    let sch = src.channels as usize;
    for i in 0..count {
        let g = gain(dst0 + i);
        if g == 0.0 || !g.is_finite() {
            continue;
        }
        let d = (dst0 + i) * dch;
        let s = (src0 + i) * sch;
        if sch == dch {
            for c in 0..dch {
                dst.data[d + c] += src.data[s + c] * g;
            }
        } else if sch == 1 {
            let v = src.data[s] * g;
            for c in 0..dch {
                dst.data[d + c] += v;
            }
        } else if dch == 1 {
            let mean = src.data[s..s + sch].iter().sum::<f32>() / sch as f32;
            dst.data[d] += mean * g;
        } else {
            for c in 0..dch {
                dst.data[d + c] += src.data[s + c.min(sch - 1)] * g;
            }
        }
    }
}

/// Place `src` into `dst` without growing it: destination frame `dst_start`
/// receives source frame `src_start`; negative values skip the start of the
/// other buffer.
fn place(dst: &mut AudioBuffer, src: &AudioBuffer, dst_start: i64, src_start: i64, gain: &dyn Fn(usize) -> f32) {
    let (mut dst_start, mut src_start) = (dst_start, src_start);
    if src_start < 0 {
        dst_start -= src_start;
        src_start = 0;
    }
    if dst_start < 0 {
        src_start -= dst_start;
        dst_start = 0;
    }
    let (dst0, src0) = (dst_start as usize, src_start as usize);
    if src.channels == 0 || dst.channels == 0 || src0 >= src.frames() || dst0 >= dst.frames() {
        return;
    }
    let count = (src.frames() - src0).min(dst.frames() - dst0);
    add_frames(dst, src, dst0, src0, count, gain);
}

/// Longest source position (seconds) the audition mix can address: one week.
const MAX_PLACEMENT_SECONDS: f64 = 604_800.0;

/// Convert seconds to a frame index for placing a source in the audition
/// mix (which never grows, so long tracks are fine). Non-finite counts as 0.
fn seconds_to_frame(seconds: f64, sample_rate: u32) -> i64 {
    if !seconds.is_finite() {
        return 0;
    }
    (seconds.clamp(-MAX_PLACEMENT_SECONDS, MAX_PLACEMENT_SECONDS) * sample_rate as f64).round() as i64
}

/// Add `src` into `dst` starting at destination time `offset_seconds`
/// (a negative offset skips the start of `src`), scaled by `gain`. A mono
/// source is upmixed to the destination's channels and `dst` grows to fit.
/// Fails with `RbError::Audio` when the sample rates differ, the rate is zero
/// or above `MAX_SAMPLE_RATE` (an hour at 4 GHz would be terabytes) or a
/// buffer has no channels, and with `RbError::InvalidParameter` for a
/// non-finite offset or gain or an offset beyond `MAX_OFFSET_SECONDS`.
pub fn mix_into(dst: &mut AudioBuffer, src: &AudioBuffer, offset_seconds: f64, gain: f32) -> RbResult<()> {
    if src.sample_rate != dst.sample_rate {
        return Err(RbError::Audio(format!("cannot mix {} Hz audio into a {} Hz buffer", src.sample_rate, dst.sample_rate)));
    }
    if dst.sample_rate == 0 || dst.sample_rate > MAX_SAMPLE_RATE {
        return Err(RbError::Audio(format!("unsupported sample rate {} Hz", dst.sample_rate)));
    }
    if dst.channels == 0 || src.channels == 0 {
        return Err(RbError::Audio("cannot mix a buffer without channels".into()));
    }
    if !offset_seconds.is_finite() || offset_seconds.abs() > MAX_OFFSET_SECONDS {
        return Err(RbError::invalid(format!("mix offset must be finite and within ±{MAX_OFFSET_SECONDS} s")));
    }
    if !gain.is_finite() {
        return Err(RbError::invalid("mix gain must be finite"));
    }
    let start = (offset_seconds * dst.sample_rate as f64).round() as i64;
    let (dst0, src0) = if start < 0 { (0usize, (-start) as usize) } else { (start as usize, 0usize) };
    let src_frames = src.frames();
    if src0 >= src_frames {
        return Ok(());
    }
    let count = src_frames - src0;
    dst.ensure_frames(dst0 + count);
    add_frames(dst, src, dst0, src0, count, &|_| gain);
    Ok(())
}

/// Sorted, sanitised copy of an `Envelope` with allocation-free evaluation
/// that reproduces `Envelope::value_at` exactly.
struct GainCurve {
    points: Vec<EnvPoint>,
}

impl GainCurve {
    fn new(env: &Envelope) -> GainCurve {
        let mut points: Vec<EnvPoint> = env
            .points
            .iter()
            .filter(|p| p.time.is_finite())
            .map(|p| EnvPoint { time: p.time, gain: if p.gain.is_finite() { p.gain } else { 0.0 } })
            .collect();
        points.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        GainCurve { points }
    }

    fn value_at(&self, t: f64) -> f64 {
        let pts = &self.points;
        if pts.is_empty() {
            return 1.0;
        }
        if t <= pts[0].time {
            return pts[0].gain;
        }
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if t >= a.time && t <= b.time {
                if (b.time - a.time).abs() < 1e-12 {
                    return b.gain;
                }
                let u = (t - a.time) / (b.time - a.time);
                return a.gain + (b.gain - a.gain) * u;
            }
        }
        pts[pts.len() - 1].gain
    }
}

/// Multiply every frame at buffer time `t` by `env.value_at(t − time_offset)`.
/// An envelope defined relative to the transition start is applied with
/// `time_offset = transition_start`. Non-finite offsets count as 0.
pub fn apply_envelope(buf: &mut AudioBuffer, env: &Envelope, time_offset: f64) {
    let curve = GainCurve::new(env);
    let offset = if time_offset.is_finite() { time_offset } else { 0.0 };
    let ch = buf.channels.max(1) as usize;
    let dt = if buf.sample_rate > 0 { 1.0 / buf.sample_rate as f64 } else { 0.0 };
    for (i, frame) in buf.data.chunks_mut(ch).enumerate() {
        let g = curve.value_at(i as f64 * dt - offset) as f32;
        for v in frame {
            *v *= g;
        }
    }
}

/// Soft clip one sample: identity below `LIMIT_KNEE`, tanh-shaped above it,
/// always strictly inside (−1, 1). Non-finite input becomes 0.
pub fn soft_clip(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let a = x.abs();
    if a <= LIMIT_KNEE {
        x
    } else {
        let room = 1.0 - LIMIT_KNEE;
        (LIMIT_KNEE + room * ((a - LIMIT_KNEE) / room).tanh()).copysign(x)
    }
}

/// Smooth soft limiter: linear below 0.8, tanh-shaped above, peak < 1.0.
/// Used only on the audition mix (and there only when the mix would
/// otherwise clip), never on exported stems.
pub fn soft_limit(buf: &mut AudioBuffer) {
    for v in &mut buf.data {
        *v = soft_clip(*v);
    }
}

/// Short linear fades at the start and end of the buffer (each at most half
/// the buffer) so that a sliced buffer does not click.
pub fn fade_edges(buf: &mut AudioBuffer, fade_seconds: f64) {
    let frames = buf.frames();
    if frames == 0 || !(fade_seconds > 0.0) || !fade_seconds.is_finite() {
        return;
    }
    let ch = buf.channels.max(1) as usize;
    let n = ((fade_seconds * buf.sample_rate as f64).round() as usize).min(frames / 2);
    if n == 0 {
        return;
    }
    for i in 0..n {
        let g = i as f32 / n as f32;
        for c in 0..ch {
            buf.data[i * ch + c] *= g;
            buf.data[(frames - 1 - i) * ch + c] *= g;
        }
    }
}

/// Per-frame gain (0..1] that a sidechain compressor keyed by `key` applies,
/// for `frames` destination frames (key frame `i` ↔ destination frame `i`).
/// The detector is a peak follower over all channels with separate attack
/// and release, read `lookahead_ms` ahead; the reduction above the threshold
/// is `(level − threshold) · (1 − 1/ratio)` dB, capped at `depth_db` (one track's depth).
/// Returns `None` when that depth is off, the threshold is not a finite
/// number, or the key is silent or empty.
pub fn ducking_gains(key: &AudioBuffer, cfg: &DuckingConfig, depth_db: f64, frames: usize) -> Option<Vec<f32>> {
    if !cfg.is_active(depth_db) || !cfg.threshold_db.is_finite() || key.channels == 0 || key.sample_rate == 0 || key.is_empty() || frames == 0 {
        return None;
    }
    let sr = key.sample_rate as f64;
    let ch = key.channels as usize;
    let coeff = |ms: f64| -> f64 {
        let n = ms.max(0.0) * 1e-3 * sr;
        if n < 1.0 {
            1.0
        } else {
            1.0 - (-1.0 / n).exp()
        }
    };
    let (att, rel) = (coeff(cfg.attack_ms), coeff(cfg.release_ms));
    let look = (cfg.lookahead_ms.clamp(0.0, 100.0) * 1e-3 * sr).round() as usize;
    let slope = 1.0 - 1.0 / cfg.ratio;
    let mut env = vec![0.0f64; key.frames()];
    let mut e = 0.0f64;
    for (f, slot) in env.iter_mut().enumerate() {
        let lvl = key.data[f * ch..(f + 1) * ch].iter().fold(0.0f32, |m, v| if v.is_finite() { m.max(v.abs()) } else { m }) as f64;
        e += (if lvl > e { att } else { rel }) * (lvl - e);
        *slot = e;
    }
    let mut any = false;
    let gains: Vec<f32> = (0..frames)
        .map(|f| {
            // Past the key's end the key is silent: no reduction.
            if f >= env.len() {
                return 1.0;
            }
            let level = env[(f + look).min(env.len() - 1)];
            if level <= 0.0 {
                return 1.0;
            }
            let over = 20.0 * level.log10() - cfg.threshold_db;
            if over <= 0.0 {
                return 1.0;
            }
            any = true;
            db_to_gain(-(over * slope).min(depth_db))
        })
        .collect();
    any.then_some(gains)
}

/// Render the two bridge stems of a plan at `sample_rate`, plus their exact
/// sum. All three buffers have the same frame count (at least
/// `ceil(plan.total_duration · sample_rate)`). Mixer solo rule: if any
/// rendered voice is soloed (primary, secondary, or the single bridge's
/// outgoing / incoming reference when `plan.single` is set) every voice
/// that is not soloed is rendered silent. No limiting is applied.
pub fn render_plan(plan: &TransitionPlan, sample_rate: u32) -> RenderedBridge {
    let cfg = &plan.config;
    let refs = plan.single.is_some();
    let any_solo = cfg.primary.solo || cfg.secondary.solo || (refs && (cfg.single.outgoing.solo || cfg.single.incoming.solo));
    let effective = |v: &VoiceConfig| -> VoiceConfig {
        if any_solo && !v.solo {
            VoiceConfig { mute: true, ..v.clone() }
        } else {
            v.clone()
        }
    };
    let empty_primary = VoiceEvents::new(VoiceId::Primary);
    let empty_secondary = VoiceEvents::new(VoiceId::Secondary);
    let total = plan.total_duration;
    let mut primary = render_voice(plan.primary().unwrap_or(&empty_primary), &effective(&cfg.primary), sample_rate, total);
    let mut secondary = render_voice(plan.secondary().unwrap_or(&empty_secondary), &effective(&cfg.secondary), sample_rate, total);
    // The single bridge also renders its outgoing and incoming reference layers.
    let (mut outgoing, mut incoming) = if refs {
        (
            render_voice(&plan.source_a, &effective(&cfg.single.outgoing), sample_rate, total),
            render_voice(&plan.source_b, &effective(&cfg.single.incoming), sample_rate, total),
        )
    } else {
        (AudioBuffer::new(sample_rate, 2), AudioBuffer::new(sample_rate, 2))
    };
    let mut frames = primary.frames().max(secondary.frames());
    if refs {
        frames = frames.max(outgoing.frames()).max(incoming.frames());
        outgoing.ensure_frames(frames);
        incoming.ensure_frames(frames);
    }
    primary.ensure_frames(frames);
    secondary.ensure_frames(frames);
    let mut combined = primary.clone();
    for (c, s) in combined.data.iter_mut().zip(&secondary.data) {
        *c += s;
    }
    if refs {
        for layer in [&outgoing, &incoming] {
            for (c, s) in combined.data.iter_mut().zip(&layer.data) {
                *c += s;
            }
        }
    }
    RenderedBridge { sample_rate, primary, secondary, combined, outgoing, incoming }
}

/// Build the stereo audition mix for `mode`. Its length is the same for
/// every mode: `ceil(plan.total_duration · sample_rate)` frames, or the
/// bridge stems' length when their tail runs past that.
///
/// Track A is the whole file: timeline `t` ↔ A time `t + a0` with
/// `a0 = timeline.a_time_at_timeline_zero(Some(A.duration))`. Track B plays
/// from `b_start_time` at `timeline.b_launch_abs()` and is silent before its
/// launch. Modes: `TrackA` / `TrackB` are a single source at unity gain;
/// `Crossfade` is both sources and no bridge, with an equal-power crossfade
/// (A `cos`, B `sin`) from B's launch to the end of the transition — the
/// only stretch where both tracks have audio — or a hard cut when B
/// launches at or after the transition end; `Primary` / `Secondary` / `Bridge` are that stem
/// alone (`Bridge` = combined); `Full` is A through `timeline.gain_a`, B
/// through `timeline.gain_b` (both relative to the transition start) plus the
/// combined bridge. Mono tracks are upmixed. Missing tracks are simply
/// absent. A mix whose peak exceeds 1.0 is soft-limited (`soft_limit`); a
/// mix that already fits is returned bit-exact, so the peak is always ≤ 1.0. Fails with `RbError::Audio` when a
/// track (or a non-empty stem) is not at `sample_rate`, or the rate is
/// unusable.
pub fn audition_mix(
    plan: &TransitionPlan,
    bridge: &RenderedBridge,
    track_a: Option<&AudioBuffer>,
    track_b: Option<&AudioBuffer>,
    mode: MixMode,
    sample_rate: u32,
) -> RbResult<AudioBuffer> {
    if sample_rate == 0 || sample_rate > MAX_SAMPLE_RATE {
        return Err(RbError::Audio(format!("unsupported audition sample rate {sample_rate} Hz")));
    }
    for (name, track) in [("A", track_a), ("B", track_b)] {
        if let Some(t) = track {
            if t.sample_rate != sample_rate {
                return Err(RbError::Audio(format!("track {name} is at {} Hz but the audition mix is at {sample_rate} Hz", t.sample_rate)));
            }
            if t.channels == 0 {
                return Err(RbError::Audio(format!("track {name} has no channels")));
            }
        }
    }
    let stem = match mode {
        MixMode::Primary | MixMode::TrackABridge | MixMode::TrackBBridge => Some(&bridge.primary),
        MixMode::Secondary => Some(&bridge.secondary),
        MixMode::Bridge | MixMode::Full => Some(&bridge.combined),
        MixMode::TrackA | MixMode::TrackB | MixMode::Crossfade => None,
    };
    if let Some(s) = stem {
        if !s.is_empty() && s.sample_rate != sample_rate {
            return Err(RbError::Audio(format!("bridge stems are at {} Hz but the audition mix is at {sample_rate} Hz", s.sample_rate)));
        }
    }
    let tl = &plan.config.timeline;
    let sr = sample_rate as f64;
    let total_frames = frame_count(plan.total_duration, sample_rate);
    // Every mode has the same length, so switching the audition mode never
    // changes the transport duration: the plan's length, or the bridge's
    // when its tail runs past the end (stems at another rate are ignored).
    let bridge_frames = [&bridge.primary, &bridge.secondary, &bridge.combined]
        .iter()
        .filter(|s| s.channels > 0 && s.sample_rate == sample_rate)
        .map(|s| s.frames())
        .max()
        .unwrap_or(0);
    let frames = total_frames.max(bridge_frames);
    let mut out = AudioBuffer::silent(sample_rate, 2, frames);
    let transition_start = tl.transition_start();
    // Crossfade window: from B's launch (B has no audio before it) to the
    // end of the transition. An empty or invalid window is a hard cut.
    let (fade_start, fade_end) = (tl.b_launch_abs(), tl.transition_end());
    let ramp = move |frame: usize| -> f64 {
        let t = frame as f64 / sr;
        if !(fade_end > fade_start) {
            if t >= fade_start {
                1.0
            } else {
                0.0
            }
        } else {
            ((t - fade_start) / (fade_end - fade_start)).clamp(0.0, 1.0)
        }
    };
    let duck_cfg = &plan.config.ducking;
    if let (Some(a), true) = (track_a, matches!(mode, MixMode::TrackA | MixMode::Crossfade | MixMode::Full | MixMode::TrackABridge)) {
        let a0 = tl.a_time_at_timeline_zero(Some(a.duration_seconds()));
        let dst_start = seconds_to_frame(-a0, sample_rate);
        let curve = GainCurve::new(&tl.gain_a);
        // Sidechain compression of A by the bridge stem it is heard with.
        let duck = match (mode, stem) {
            (MixMode::Full | MixMode::TrackABridge, Some(s)) if s.sample_rate == sample_rate => ducking_gains(s, duck_cfg, duck_cfg.depth_a_db, frames),
            _ => None,
        };
        let gain: Box<dyn Fn(usize) -> f32> = match mode {
            // cos(π/2) is 6e-17 in floating point, not 0: force silence once the fade is over.
            MixMode::Crossfade => Box::new(move |f| {
                let r = ramp(f);
                if r >= 1.0 {
                    0.0
                } else {
                    (r * FRAC_PI_2).cos() as f32
                }
            }),
            MixMode::Full | MixMode::TrackABridge => Box::new(move |f| {
                let d = duck.as_ref().and_then(|g| g.get(f).copied()).unwrap_or(1.0);
                curve.value_at(f as f64 / sr - transition_start) as f32 * d
            }),
            _ => Box::new(|_| 1.0),
        };
        place(&mut out, a, dst_start, 0, &gain);
    }
    if let (Some(b), true) = (track_b, matches!(mode, MixMode::TrackB | MixMode::Crossfade | MixMode::Full | MixMode::TrackBBridge)) {
        let dst_start = seconds_to_frame(tl.b_launch_abs(), sample_rate);
        let src_start = seconds_to_frame(tl.b_start_time, sample_rate);
        let curve = GainCurve::new(&tl.gain_b);
        // Sidechain compression of B by the bridge stem it is heard with.
        let duck = match (mode, stem) {
            (MixMode::Full | MixMode::TrackBBridge, Some(s)) if s.sample_rate == sample_rate => ducking_gains(s, duck_cfg, duck_cfg.depth_b_db, frames),
            _ => None,
        };
        let gain: Box<dyn Fn(usize) -> f32> = match mode {
            MixMode::Crossfade => Box::new(move |f| (ramp(f) * FRAC_PI_2).sin() as f32),
            MixMode::Full | MixMode::TrackBBridge => Box::new(move |f| {
                let d = duck.as_ref().and_then(|g| g.get(f).copied()).unwrap_or(1.0);
                curve.value_at(f as f64 / sr - transition_start) as f32 * d
            }),
            _ => Box::new(|_| 1.0),
        };
        place(&mut out, b, dst_start, src_start, &gain);
    }
    if let Some(s) = stem {
        place(&mut out, s, 0, 0, &|_| 1.0);
    }
    // A mix that already fits in [-1, 1] is left bit-exact (auditioning a
    // loud master on its own must not reshape its peaks); only a mix that
    // would clip, or carries a non-finite sample, goes through the limiter.
    if !out.is_finite() || out.peak() > 1.0 {
        soft_limit(&mut out);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::{InstrumentSpec, TransitionConfig};

    const SR: u32 = 48_000;

    fn events(times: &[f64], voice: VoiceId) -> VoiceEvents {
        let mut v = VoiceEvents::new(voice);
        for (i, &t) in times.iter().enumerate() {
            v.events.push(NoteEvent { voice, time: t, duration: 0.1, note: 69, velocity: 100, cycle: 0, step: i as u32, ..Default::default() });
        }
        v
    }

    fn first_audible(buf: &AudioBuffer) -> Option<usize> {
        (0..buf.frames()).find(|&f| buf.sample(f, 0).abs() > 1e-4 || buf.sample(f, 1).abs() > 1e-4)
    }

    #[test]
    fn ducking_follows_the_key_and_respects_depth() {
        // Key: silence for 0.5 s, then a 0 dBFS block for 0.5 s, then silence.
        let mut key = AudioBuffer::silent(SR, 2, SR as usize * 2);
        for f in SR as usize / 2..SR as usize {
            key.data[f * 2] = 1.0;
            key.data[f * 2 + 1] = -1.0;
        }
        let off = DuckingConfig::default();
        assert!(ducking_gains(&key, &off, off.depth_a_db, key.frames()).is_none(), "depth 0 is off");
        let cfg = off;
        let g = ducking_gains(&key, &cfg, 9.0, key.frames()).expect("active");
        assert_eq!(g.len(), key.frames());
        assert_eq!(g[1000], 1.0, "no reduction before the key");
        // 30 dB over the threshold at 4:1 wants 22.5 dB, capped at 9 dB.
        let floor = db_to_gain(-9.0);
        assert!((g[SR as usize * 3 / 4] - floor).abs() < 1e-3, "{}", g[SR as usize * 3 / 4]);
        assert!(g.iter().all(|&x| x >= floor - 1e-6 && x <= 1.0));
        // Lookahead: the reduction starts just before the key does.
        assert!(g[SR as usize / 2 - 10] < 1.0);
        // Release: recovered well after the key stops.
        assert!(g[SR as usize * 2 - 1] > 0.99);
    }

    #[test]
    fn event_lands_at_its_time() {
        let cfg = VoiceConfig::primary_default();
        let buf = render_voice(&events(&[1.0], VoiceId::Primary), &cfg, SR, 4.0);
        assert_eq!(buf.channels, 2);
        assert_eq!(buf.frames(), 4 * SR as usize);
        assert!(buf.is_finite());
        let first = first_audible(&buf).expect("audible");
        assert!(first >= SR as usize && first < SR as usize + 48, "first audible frame {first}");
    }

    #[test]
    fn mute_disabled_and_empty_are_silent_of_full_length() {
        let mut cfg = VoiceConfig::primary_default();
        let ev = events(&[0.5], VoiceId::Primary);
        cfg.mute = true;
        let buf = render_voice(&ev, &cfg, SR, 2.0);
        assert_eq!(buf.frames(), 2 * SR as usize);
        assert_eq!(buf.peak(), 0.0);
        cfg.mute = false;
        cfg.enabled = false;
        assert_eq!(render_voice(&ev, &cfg, SR, 2.0).peak(), 0.0);
        cfg.enabled = true;
        let empty = render_voice(&VoiceEvents::new(VoiceId::Primary), &cfg, SR, 2.0);
        assert_eq!(empty.frames(), 2 * SR as usize);
        assert_eq!(empty.peak(), 0.0);
        assert!(render_voice(&ev, &cfg, 0, 2.0).is_empty());
    }

    #[test]
    fn render_grows_for_late_notes_and_tolerates_bad_events() {
        let mut cfg = VoiceConfig::primary_default();
        cfg.instrument.reverb = 0.0;
        let buf = render_voice(&events(&[1.9], VoiceId::Primary), &cfg, SR, 2.0);
        assert!(buf.frames() > 2 * SR as usize);
        cfg.instrument.reverb = 0.3;
        let with_tail = render_voice(&events(&[1.9], VoiceId::Primary), &cfg, SR, 2.0);
        assert!(with_tail.frames() > buf.frames());
        let mut odd = events(&[f64::NAN, -0.05, 1e12, f64::INFINITY, 0.2, 0.3], VoiceId::Primary);
        odd.events[4].velocity = 0;
        odd.events[5].duration = f64::NAN;
        let buf = render_voice(&odd, &cfg, SR, 1.0);
        assert!(buf.is_finite());
        assert!(buf.peak() > 0.0, "partially negative-time note is audible");
        // A non-finite length counts as zero, but the buffer still grows to hold the notes.
        let nan_len = render_voice(&events(&[0.1], VoiceId::Primary), &cfg, SR, f64::NAN);
        assert!(nan_len.is_finite() && nan_len.frames() > 0 && nan_len.frames() < 3 * SR as usize);
        assert!(render_voice(&VoiceEvents::new(VoiceId::Primary), &cfg, SR, f64::NAN).is_empty());
    }

    #[test]
    fn pan_and_gain_are_applied() {
        let mut cfg = VoiceConfig::primary_default();
        cfg.instrument.reverb = 0.0;
        cfg.pan = -1.0;
        cfg.gain_db = 0.0;
        let buf = render_voice(&events(&[0.1], VoiceId::Primary), &cfg, SR, 1.0);
        let right = (0..buf.frames()).map(|f| buf.sample(f, 1).abs()).fold(0.0f32, f32::max);
        assert!(right < 1e-6);
        cfg.gain_db = -6.0206;
        let quieter = render_voice(&events(&[0.1], VoiceId::Primary), &cfg, SR, 1.0);
        assert!((quieter.peak() / buf.peak() - 0.5).abs() < 1e-3);
        cfg.gain_db = f64::NAN;
        assert!(render_voice(&events(&[0.1], VoiceId::Primary), &cfg, SR, 1.0).is_finite());
    }

    #[test]
    fn mix_into_offsets_and_growth() {
        let mut dst = AudioBuffer::silent(SR, 2, 100);
        let src = AudioBuffer::from_mono(SR, (1..=10).map(|i| i as f32).collect());
        mix_into(&mut dst, &src, -3.0 / SR as f64, 0.5).unwrap();
        assert_eq!(dst.frames(), 100);
        assert_eq!(dst.sample(0, 0), 2.0);
        assert_eq!(dst.sample(0, 1), 2.0);
        assert_eq!(dst.sample(6, 0), 5.0);
        assert_eq!(dst.sample(7, 0), 0.0);
        mix_into(&mut dst, &src, 95.0 / SR as f64, 1.0).unwrap();
        assert_eq!(dst.frames(), 105);
        assert_eq!(dst.sample(104, 1), 10.0);
        let stereo = AudioBuffer::from_stereo(SR, &[1.0], &[-1.0]);
        let mut mono = AudioBuffer::silent(SR, 1, 1);
        mix_into(&mut mono, &stereo, 0.0, 1.0).unwrap();
        assert_eq!(mono.data, vec![0.0]);
        let other = AudioBuffer::silent(44_100, 2, 10);
        assert!(matches!(mix_into(&mut dst, &other, 0.0, 1.0), Err(RbError::Audio(_))));
        assert!(mix_into(&mut dst, &src, f64::NAN, 1.0).is_err());
        assert!(mix_into(&mut dst, &src, 1e9, 1.0).is_err());
        assert!(mix_into(&mut dst, &src, 0.0, f32::INFINITY).is_err());
        let mut none = AudioBuffer { sample_rate: SR, channels: 0, data: vec![] };
        assert!(mix_into(&mut none, &src, 0.0, 1.0).is_err());
    }

    #[test]
    fn envelope_application_matches_core() {
        let env = Envelope::new(&[(0.0, 1.0), (6.0, 1.0), (12.0, 0.35), (14.0, 0.0)]);
        let mut buf = AudioBuffer::silent(100, 2, 2_500);
        buf.data.iter_mut().for_each(|v| *v = 1.0);
        apply_envelope(&mut buf, &env, 8.0);
        for f in (0..2_500).step_by(37) {
            let t = f as f64 / 100.0;
            assert!((buf.sample(f, 0) as f64 - env.value_at(t - 8.0)).abs() < 1e-6, "frame {f}");
        }
        let curve = GainCurve::new(&Envelope::new(&[(2.0, 1.0), (2.0, 0.5), (4.0, 0.5), (0.0, 0.0)]));
        let raw = Envelope::new(&[(2.0, 1.0), (2.0, 0.5), (4.0, 0.5), (0.0, 0.0)]);
        for t in [-1.0, 0.0, 1.0, 2.0, 2.5, 4.0, 9.0] {
            assert_eq!(curve.value_at(t), raw.value_at(t), "t {t}");
        }
        let mut nan = AudioBuffer::silent(10, 1, 5);
        nan.data.iter_mut().for_each(|v| *v = 1.0);
        apply_envelope(&mut nan, &Envelope::new(&[(f64::NAN, 1.0), (0.0, f64::NAN)]), f64::NAN);
        assert!(nan.is_finite());
    }

    #[test]
    fn soft_limit_bounds_and_identity() {
        let mut buf = AudioBuffer::from_mono(SR, vec![0.0, 0.5, -0.8, 0.8, 0.9, -1.5, 10.0, f32::NAN, 1e9]);
        soft_limit(&mut buf);
        assert_eq!(buf.data[1], 0.5);
        assert_eq!(buf.data[2], -0.8);
        assert_eq!(buf.data[3], 0.8);
        assert!(buf.data[4] > 0.8 && buf.data[4] < 0.9);
        assert!(buf.data.iter().all(|v| v.abs() <= 1.0 && v.is_finite()));
        assert!(buf.data[6] > buf.data[4]);
        // Smooth at the knee.
        assert!((soft_clip(0.8001) - 0.8001).abs() < 1e-5);
    }

    #[test]
    fn fade_edges_shapes_the_ends() {
        let mut buf = AudioBuffer::silent(1_000, 2, 1_000);
        buf.data.iter_mut().for_each(|v| *v = 1.0);
        fade_edges(&mut buf, 0.01);
        assert_eq!(buf.sample(0, 0), 0.0);
        assert_eq!(buf.sample(999, 1), 0.0);
        assert!((buf.sample(5, 0) - 0.5).abs() < 1e-6);
        assert_eq!(buf.sample(500, 0), 1.0);
        fade_edges(&mut buf, f64::NAN);
        fade_edges(&mut buf, 100.0);
        assert!(buf.is_finite());
        let mut empty = AudioBuffer::new(SR, 2);
        fade_edges(&mut empty, 0.1);
    }

    fn demo_plan() -> TransitionPlan {
        let mut plan = TransitionPlan { config: TransitionConfig::demo(120.0, 170.0), total_duration: 4.0, transition_start: 1.0, ..Default::default() };
        plan.config.secondary.instrument = InstrumentSpec::noise_perc();
        plan.voices.push(events(&[0.5, 1.0, 1.5, 2.0], VoiceId::Primary));
        plan.voices.push(events(&[0.75, 1.25, 1.75], VoiceId::Secondary));
        plan
    }

    #[test]
    fn render_plan_sums_stems_exactly() {
        let plan = demo_plan();
        let bridge = render_plan(&plan, SR);
        assert_eq!(bridge.sample_rate, SR);
        assert_eq!(bridge.primary.frames(), bridge.secondary.frames());
        assert_eq!(bridge.primary.frames(), bridge.combined.frames());
        assert!(bridge.primary.frames() >= 4 * SR as usize);
        assert!(bridge.primary.peak() > 0.0 && bridge.secondary.peak() > 0.0);
        let max_diff = bridge
            .combined
            .data
            .iter()
            .zip(bridge.primary.data.iter().zip(&bridge.secondary.data))
            .map(|(c, (p, s))| (c - (p + s)).abs())
            .fold(0.0f32, f32::max);
        assert!(max_diff < 1e-6);
        // Solo silences the other voice.
        let mut solo = plan.clone();
        solo.config.secondary.solo = true;
        let b = render_plan(&solo, SR);
        assert_eq!(b.primary.peak(), 0.0);
        assert!(b.secondary.peak() > 0.0);
        // A plan without voices renders silence of the right length.
        let empty = TransitionPlan { total_duration: 1.0, ..Default::default() };
        let b = render_plan(&empty, SR);
        assert_eq!(b.combined.frames(), SR as usize);
        assert_eq!(b.combined.peak(), 0.0);
    }

    fn constant(sr: u32, channels: u16, seconds: f64, value: f32) -> AudioBuffer {
        let mut b = AudioBuffer::silent(sr, channels, (seconds * sr as f64) as usize);
        b.data.iter_mut().for_each(|v| *v = value);
        b
    }

    fn energy(buf: &AudioBuffer, t0: f64, t1: f64) -> f32 {
        let s = buf.slice_frames((t0 * buf.sample_rate as f64) as usize, (t1 * buf.sample_rate as f64) as usize);
        s.rms()
    }

    /// 32 s plan with a bridge constant at 0.25 over 10..12 s only.
    fn mix_fixture() -> (TransitionPlan, RenderedBridge, AudioBuffer, AudioBuffer) {
        let mut plan = TransitionPlan { config: TransitionConfig::demo(120.0, 170.0), total_duration: 32.0, transition_start: 8.0, ..Default::default() };
        // Pin the Track A placement explicitly so the expected numbers below do
        // not depend on rb-core's default (`A.duration − a_audible`).
        plan.config.timeline.a_transition_time = Some(24.0);
        let mut primary = AudioBuffer::silent(SR, 2, 32 * SR as usize);
        for f in 10 * SR as usize..12 * SR as usize {
            primary.data[f * 2] = 0.25;
            primary.data[f * 2 + 1] = 0.25;
        }
        let secondary = AudioBuffer::silent(SR, 2, 32 * SR as usize);
        let combined = primary.clone();
        let bridge = RenderedBridge { sample_rate: SR, primary, secondary, combined, ..Default::default() };
        // Track A: 40 s of 0.5 (mono); transition starts at A time 24, so timeline 0 is A time 16.
        let track_a = constant(SR, 1, 40.0, 0.5);
        // Track B: 20 s of -0.4 (stereo).
        let track_b = constant(SR, 2, 20.0, -0.4);
        (plan, bridge, track_a, track_b)
    }

    #[test]
    fn audition_modes_contain_only_their_sources() {
        let (plan, bridge, a, b) = mix_fixture();
        let mix = |mode: MixMode| audition_mix(&plan, &bridge, Some(&a), Some(&b), mode, SR).unwrap();

        let ta = mix(MixMode::TrackA);
        assert_eq!(ta.channels, 2);
        assert_eq!(ta.frames(), 32 * SR as usize);
        assert!((ta.sample(0, 1) - 0.5).abs() < 1e-6, "A plays from timeline 0");
        // Bridge region carries nothing but A: zero correlation with the bridge.
        let dot: f64 = (10 * SR as usize..12 * SR as usize).map(|f| (ta.sample(f, 0) - 0.5) as f64 * bridge.combined.sample(f, 0) as f64).sum();
        assert!(dot.abs() < 1e-6);
        // A ends at timeline 24 s (40 - 16).
        assert!(energy(&ta, 23.0, 23.9) > 0.4 && energy(&ta, 24.1, 25.0) == 0.0);

        let tb = mix(MixMode::TrackB);
        assert_eq!(energy(&tb, 0.0, 19.9), 0.0, "B is silent before its launch at 20 s");
        assert!((tb.sample(20 * SR as usize + 10, 0) + 0.4).abs() < 1e-6);
        assert_eq!(energy(&tb, 10.0, 12.0), 0.0);

        let br = mix(MixMode::Bridge);
        assert_eq!(energy(&br, 0.0, 9.9), 0.0);
        assert!((br.sample(11 * SR as usize, 0) - 0.25).abs() < 1e-6);
        assert_eq!(energy(&br, 20.5, 31.0), 0.0, "no track energy in bridge mode");
        let pr = mix(MixMode::Primary);
        assert_eq!(pr.data, br.data);
        let se = mix(MixMode::Secondary);
        assert_eq!(se.peak(), 0.0);

        let cf = mix(MixMode::Crossfade);
        assert!((cf.sample(5 * SR as usize, 0) - 0.5).abs() < 1e-6);
        assert!((cf.sample(11 * SR as usize, 0) - 0.5).abs() < 1e-6, "no bridge in a crossfade");
        // A is untouched until B launches at 20 s ...
        assert!((cf.sample(19 * SR as usize, 0) - 0.5).abs() < 1e-6);
        // ... then both overlap in an equal-power crossfade until the transition ends at 24 s.
        let mid = cf.sample(22 * SR as usize, 0);
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!((mid - (0.5 * half - 0.4 * half)).abs() < 1e-4, "both tracks half way through the crossfade: {mid}");
        let quarter = cf.sample(21 * SR as usize, 1);
        let (c, s) = ((std::f32::consts::PI / 8.0).cos(), (std::f32::consts::PI / 8.0).sin());
        assert!((quarter - (0.5 * c - 0.4 * s)).abs() < 1e-4, "{quarter}");
        assert!((cf.sample(25 * SR as usize, 0) + 0.4).abs() < 1e-6, "B alone at full level afterwards");

        let full = mix(MixMode::Full);
        // 11 s: A at gain 1 plus bridge.
        assert!((full.sample(11 * SR as usize, 0) - 0.75).abs() < 1e-6);
        // 20 s: A at 0.35 (gain_a), B at 0.6 (gain_b).
        let at20 = full.sample(20 * SR as usize + 5, 0);
        assert!((at20 - (0.5 * 0.35 - 0.4 * 0.6)).abs() < 1e-3, "{at20}");
        // 25 s: A silent (after 22 s), B at unity.
        assert!((full.sample(25 * SR as usize, 1) + 0.4).abs() < 1e-6);
        assert!(full.data.iter().all(|v| v.abs() <= 1.0));

        // Missing sources are simply absent.
        let none = audition_mix(&plan, &bridge, None, None, MixMode::Full, SR).unwrap();
        assert_eq!(none.data, br.data);
        let only_b = audition_mix(&plan, &bridge, None, Some(&b), MixMode::TrackA, SR).unwrap();
        assert_eq!(only_b.peak(), 0.0);
    }

    #[test]
    fn audition_rejects_rate_mismatch_and_limits() {
        let (plan, bridge, a, b) = mix_fixture();
        let wrong = constant(44_100, 2, 1.0, 0.1);
        assert!(matches!(audition_mix(&plan, &bridge, Some(&wrong), Some(&b), MixMode::Full, SR), Err(RbError::Audio(_))));
        assert!(matches!(audition_mix(&plan, &bridge, Some(&a), Some(&wrong), MixMode::TrackB, SR), Err(RbError::Audio(_))));
        assert!(audition_mix(&plan, &bridge, Some(&a), Some(&b), MixMode::Full, 0).is_err());
        assert!(matches!(audition_mix(&plan, &bridge, Some(&a), Some(&b), MixMode::Bridge, 44_100), Err(RbError::Audio(_))));
        let loud = constant(SR, 2, 30.0, 3.0);
        let mix = audition_mix(&plan, &bridge, Some(&loud), None, MixMode::TrackA, SR).unwrap();
        assert!(mix.peak() <= 1.0 && mix.peak() > 0.9);
        // A longer bridge extends the mix.
        let mut long = bridge.clone();
        long.combined.ensure_frames(40 * SR as usize);
        let mix = audition_mix(&plan, &long, Some(&a), Some(&b), MixMode::Full, SR).unwrap();
        assert_eq!(mix.frames(), 40 * SR as usize);
    }

    #[test]
    fn helper_mappings() {
        assert_eq!(frame_count(0.1, 48_000), 4_800);
        assert_eq!(frame_count(32.0, 48_000), 1_536_000);
        assert_eq!(frame_count(1.00001, 1_000), 1_001);
        assert_eq!(frame_count(f64::NAN, 48_000), 0);
        assert_eq!(frame_count(-1.0, 48_000), 0);
        let (l, r) = pan_gains(0.0);
        assert!((l - r).abs() < 1e-6 && (l * l + r * r - 1.0).abs() < 1e-6);
        assert_eq!(pan_gains(f64::NAN), pan_gains(0.0));
        assert!((voice_gain(-6.0206) - 0.5).abs() < 1e-4);
        assert_eq!(voice_gain(f64::INFINITY), 1.0);
    }
}
