//! Turning a grid into note events: swing, timing variation, velocity,
//! accents, fades, pitch sequences and note lengths.

use crate::grid::{Grid, GridCycle};
use rb_core::{scale_intervals, ArpPattern, NoteEvent, NoteLength, PitchSpec, RbError, RbResult, Rng, VoiceConfig, VoiceEvents, VoiceId};

fn voice_salt(voice: VoiceId) -> u64 {
    match voice {
        VoiceId::Primary => 0x5052_494D_4152_5900,
        VoiceId::Secondary => 0x5345_434F_4E44_4152,
        VoiceId::SourceA => 0x534F_5552_4345_4100,
        VoiceId::SourceB => 0x534F_5552_4345_4200,
    }
}

/// Sequence of MIDI notes for a voice.
struct PitchSeq {
    notes: Vec<u8>,
    pattern: ArpPattern,
    idx: usize,
    descending: bool,
    started: bool,
}

impl PitchSeq {
    fn new(spec: &PitchSpec) -> PitchSeq {
        match spec {
            PitchSpec::Fixed { note } | PitchSpec::Percussion { note } => {
                PitchSeq { notes: vec![(*note).min(127)], pattern: ArpPattern::Up, idx: 0, descending: false, started: false }
            }
            PitchSpec::Arpeggio { root, scale, octaves, pattern } => {
                let intervals = scale_intervals(scale).or_else(|| scale_intervals("minor")).unwrap_or(&[0]);
                let mut notes = Vec::new();
                for octave in 0..(*octaves).clamp(1, 8) {
                    for iv in intervals {
                        let n = *root as u32 + 12 * octave + *iv as u32;
                        if n <= 127 {
                            notes.push(n as u8);
                        }
                    }
                }
                if notes.is_empty() {
                    notes.push((*root).min(127));
                }
                let idx = if *pattern == ArpPattern::Down { notes.len() - 1 } else { 0 };
                PitchSeq { notes, pattern: *pattern, idx, descending: *pattern == ArpPattern::Down, started: false }
            }
        }
    }

    fn next(&mut self, rng: &mut Rng) -> u8 {
        let len = self.notes.len();
        if len == 1 {
            return self.notes[0];
        }
        if self.pattern == ArpPattern::Random {
            return self.notes[rng.below(len as u32) as usize];
        }
        if !self.started {
            self.started = true;
            return self.notes[self.idx];
        }
        match self.pattern {
            ArpPattern::Up => self.idx = (self.idx + 1) % len,
            ArpPattern::Down => self.idx = (self.idx + len - 1) % len,
            ArpPattern::UpDown => {
                if self.descending {
                    if self.idx == 0 {
                        self.descending = false;
                        self.idx = 1;
                    } else {
                        self.idx -= 1;
                    }
                } else if self.idx + 1 >= len {
                    self.descending = true;
                    self.idx = len - 2;
                } else {
                    self.idx += 1;
                }
            }
            ArpPattern::Random => {}
        }
        self.notes[self.idx]
    }
}

fn fade_gain(t: f64, window: (f64, f64), fade_in: f64, fade_out: f64) -> f64 {
    let mut g: f64 = 1.0;
    if fade_in > 0.0 {
        g = g.min(((t - window.0) / fade_in).clamp(0.0, 1.0));
    }
    if fade_out > 0.0 {
        g = g.min(((window.1 - t) / fade_out).clamp(0.0, 1.0));
    }
    g
}

/// Emit the events of `voice` for the given cycles (pattern + step times).
///
/// * Swing delays odd steps by `swing · 0.5 · spacing`.
/// * An active step is played when its (swung) time is inside
///   `[window.0, window.1)`. A disabled voice emits nothing.
/// * Timing variation then adds a seeded Gaussian offset (std
///   `timing_variation_ms`). It only ever moves an event: the offset is
///   limited to a fraction of the smaller of the two neighbouring step
///   spacings, so two steps can never swap (not even across a cycle boundary
///   where the spacing changes), and the result is kept inside the window, so
///   no seed adds or removes a note. An offset is drawn for every active step
///   of every cycle, so changing the window does not change the others' timing.
/// * Velocity: `velocity_min + (velocity − velocity_min) · step.velocity`,
///   raised towards 127 by `accent_strength` on accents, multiplied by the
///   linear fade-in/fade-out gain at the step's (swung) time and by
///   `step.level`, clamped to 1..=127.
pub(crate) fn emit_events(voice: VoiceId, cfg: &VoiceConfig, cycles: &[GridCycle], window: (f64, f64), seed: u64) -> VoiceEvents {
    let (w0, w1) = window;
    let mut out = VoiceEvents::new(voice);
    let mut time_rng = Rng::new(seed ^ voice_salt(voice));
    let mut pitch_rng = Rng::new(seed ^ voice_salt(voice) ^ 0x9E37_79B9_7F4A_7C15);
    let mut pitch = PitchSeq::new(&cfg.pitch);
    let swing = if cfg.swing.is_finite() { cfg.swing.clamp(0.0, 1.0) } else { 0.0 };
    let jitter_std = if cfg.timing_variation_ms.is_finite() { cfg.timing_variation_ms.max(0.0) / 1000.0 } else { 0.0 };
    // With `g` the gap between two neighbouring steps, the earlier one moves
    // at most `0.5 · swing · g + limit · g` later and the later one at most
    // `limit · g` earlier, so they stay at least `0.05 · g` apart.
    let jitter_limit = (0.45 * (1.0 - 0.5 * swing)).min(0.4);
    let v_max = cfg.velocity.clamp(1, 127) as f64;
    let v_min = (cfg.velocity_min.clamp(1, 127) as f64).min(v_max);
    let accent_strength = if cfg.accent_strength.is_finite() { cfg.accent_strength.clamp(0.0, 1.0) } else { 0.0 };

    // Spacing of the last step of the previous cycle (the gap in front of
    // step 0 of the current one).
    let mut gap_before_cycle: Option<f64> = None;
    for gc in cycles {
        let mut info = gc.info.clone();
        info.voice = voice;
        let n = info.pattern.len();
        let well_formed = n > 0 && gc.step_times.len() == n + 1;
        if cfg.enabled && well_formed {
            for (i, step) in info.pattern.steps.iter().enumerate() {
                if !step.active {
                    continue;
                }
                let spacing = gc.spacing(i);
                let before = if i == 0 { gap_before_cycle.unwrap_or(spacing) } else { gc.spacing(i - 1) };
                let mut swung = gc.step_times[i];
                if i % 2 == 1 {
                    swung += swing * 0.5 * spacing;
                }
                // Drawn before the window test so the stream does not depend on the window.
                let mut offset = 0.0;
                if jitter_std > 0.0 {
                    let limit = jitter_limit * spacing.min(before);
                    offset = (time_rng.gaussian() * jitter_std).clamp(-limit, limit);
                }
                if !(swung >= w0 && swung < w1) {
                    continue;
                }
                let mut t = swung + offset;
                if t < w0 {
                    t = w0;
                } else if !(t < w1) {
                    t = swung;
                }
                let weight = if step.velocity.is_finite() { step.velocity.clamp(0.0, 1.0) as f64 } else { 1.0 };
                let mut v = v_min + (v_max - v_min) * weight;
                if step.accent {
                    v += accent_strength * (127.0 - v);
                }
                v *= fade_gain(swung, window, cfg.fade_in, cfg.fade_out);
                v *= if step.level.is_finite() { step.level.clamp(0.0, 1.0) as f64 } else { 1.0 };
                let duration = match cfg.note_length {
                    NoteLength::Fraction { value } => (if value.is_finite() { value.clamp(0.01, 8.0) } else { 0.5 }) * spacing,
                    NoteLength::Seconds { value } => {
                        if value.is_finite() {
                            value
                        } else {
                            0.1
                        }
                    }
                }
                .max(0.005);
                out.events.push(NoteEvent {
                    voice,
                    time: t,
                    duration,
                    note: pitch.next(&mut pitch_rng),
                    velocity: v.round().clamp(1.0, 127.0) as u8,
                    accent: step.accent,
                    cycle: info.index,
                    step: i as u32,
                });
            }
        }
        gap_before_cycle = if well_formed { Some(gc.spacing(n - 1)) } else { None };
        out.cycles.push(info);
    }
    out.events.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Events of the voice that owns the grid, restricted to `window`
/// (absolute entrance..exit). The returned `cycles` are all grid cycles.
pub fn voice_from_grid(grid: &Grid, cfg: &VoiceConfig, voice: VoiceId, window: (f64, f64), seed: u64) -> RbResult<VoiceEvents> {
    if !(window.0.is_finite() && window.1.is_finite()) || window.1 < window.0 {
        return Err(RbError::invalid("the voice window must be finite and must not end before it starts"));
    }
    cfg.validate(voice.label())?;
    Ok(emit_events(voice, cfg, &grid.cycles, window, seed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arpeggio_patterns() {
        let mut rng = Rng::new(1);
        let spec = |pattern| PitchSpec::Arpeggio { root: 60, scale: "pentatonic_minor".into(), octaves: 1, pattern };
        let mut up = PitchSeq::new(&spec(ArpPattern::Up));
        let seq: Vec<u8> = (0..7).map(|_| up.next(&mut rng)).collect();
        assert_eq!(seq, vec![60, 63, 65, 67, 70, 60, 63]);
        let mut down = PitchSeq::new(&spec(ArpPattern::Down));
        let seq: Vec<u8> = (0..6).map(|_| down.next(&mut rng)).collect();
        assert_eq!(seq, vec![70, 67, 65, 63, 60, 70]);
        let mut ud = PitchSeq::new(&spec(ArpPattern::UpDown));
        let seq: Vec<u8> = (0..10).map(|_| ud.next(&mut rng)).collect();
        assert_eq!(seq, vec![60, 63, 65, 67, 70, 67, 65, 63, 60, 63]);
        let mut rnd = PitchSeq::new(&spec(ArpPattern::Random));
        for _ in 0..50 {
            assert!([60, 63, 65, 67, 70].contains(&rnd.next(&mut rng)));
        }
        // Unknown scale falls back to minor; notes above 127 are dropped.
        let mut hi = PitchSeq::new(&PitchSpec::Arpeggio { root: 120, scale: "nope".into(), octaves: 2, pattern: ArpPattern::Up });
        let seq: Vec<u8> = (0..5).map(|_| hi.next(&mut rng)).collect();
        assert_eq!(seq, vec![120, 122, 123, 125, 127]);
        let mut fixed = PitchSeq::new(&PitchSpec::Fixed { note: 69 });
        assert_eq!(fixed.next(&mut rng), 69);
        assert_eq!(fixed.next(&mut rng), 69);
    }

    #[test]
    fn fade_gain_shapes() {
        assert_eq!(fade_gain(8.0, (8.0, 24.0), 0.5, 3.0), 0.0);
        assert!((fade_gain(8.25, (8.0, 24.0), 0.5, 3.0) - 0.5).abs() < 1e-12);
        assert_eq!(fade_gain(12.0, (8.0, 24.0), 0.5, 3.0), 1.0);
        assert!((fade_gain(22.5, (8.0, 24.0), 0.5, 3.0) - 0.5).abs() < 1e-12);
        assert_eq!(fade_gain(12.0, (8.0, 24.0), 0.0, 0.0), 1.0);
    }
}
