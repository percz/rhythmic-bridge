//! Strudel (<https://strudel.cc>) code generation.
//!
//! The snippet sets `setcps(1)` so one Strudel cycle is one second, then
//! builds every bridge voice as a `timeCat` (alias `stepcat`) whose weights are seconds: the
//! voice's leading silence, then one segment per cycle (`euclidRot(k, n, r)`
//! for Euclidean cycles, `struct("x*k")` for straight ones and an explicit
//! `struct("x ~ x ...")` otherwise), with silence for any gap between cycles.
//! Only the steps that have an event are played: the sequencer lists every
//! grid cycle of a voice but emits events only inside its entrance..exit
//! window, so a cycle cut by the entrance or the exit is written as an
//! explicit `struct` of its surviving steps and a cycle with no events is
//! silence. Steps that would start before time 0 are dropped the same way, so
//! a voice that enters during the pre-roll keeps its real timing.
//! The whole voice is `.slow(total)` where `total` is the sum of the weights,
//! so each segment lasts exactly its real duration. Fixed-pitch voices get
//! `.note(...)` after `.slow(...)`; an arpeggiated voice is written per hit
//! inside each cycle (`note("a4 ~ c5 ...").s(...)`, one token per step, from
//! the events' own notes) so it plays exactly what the stem and the MIDI
//! play. Synth sounds get a short decay; gains follow `gain_db`. Step times
//! within a cycle are uniform, which is exact outside the morph window and
//! within a few milliseconds inside it (the sequencer spaces steps by phase,
//! which curves slightly while the frequency ramps).
//!
//! The `euclidRot` rotation is derived from the cycle's actual step pattern:
//! the smallest `r` for which the Bjorklund pattern moved `r` steps later
//! (to the right) reproduces it. That is what Strudel's `euclidRot(k, n, r)`
//! does (`rotate(bjorklund(k, n), -r)` in its `euclid.mjs`) and it is also
//! `rb-rhythm`'s rotation convention. A pattern that is not a rotation of a
//! Bjorklund pattern is written out explicitly.

use rb_core::{
    db_to_gain, CycleInfo, Pattern, PatternKind, PitchSpec, TransitionPlan,
    VoiceConfig, VoiceEvents, VoiceId, ENGINE_VERSION,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Sample name of the primary voice's one-shot in the sample variant.
pub const PRIMARY_SAMPLE: &str = "primary";
/// Sample name of the secondary voice's one-shot in the sample variant.
pub const COUNTER_SAMPLE: &str = "counter";

/// Built-in Strudel oscillator sounds that take a decay/sustain envelope.
const SYNTH_SOUNDS: [&str; 8] = ["sine", "square", "triangle", "sawtooth", "saw", "tri", "supersaw", "pulse"];

/// What the generated snippet plays with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StrudelOptions {
    /// Use the exported one-shot samples (`samples/primary.wav`,
    /// `samples/counter.wav`) instead of built-in sounds.
    pub use_samples: bool,
    /// Base URL the samples are served from (`npx @strudel/sampler` serves
    /// the current folder at `http://localhost:5432/`).
    pub sample_base_url: String,
    /// Built-in sound of the primary voice (synth variant).
    pub primary_sound: String,
    /// Built-in sound of the secondary voice (synth variant).
    pub secondary_sound: String,
    /// Also emit the Track A / Track B click representations as layers.
    pub include_source_clicks: bool,
    /// Timeline second that becomes Strudel time 0 (default: the transition start).
    pub origin_seconds: Option<f64>,
}

impl Default for StrudelOptions {
    fn default() -> Self {
        StrudelOptions {
            use_samples: false,
            sample_base_url: "http://localhost:5432/".to_string(),
            primary_sound: "triangle".to_string(),
            secondary_sound: "hh".to_string(),
            include_source_clicks: false,
            origin_seconds: None,
        }
    }
}

/// Strudel note name of a MIDI note: 69 → `a4`, 61 → `c#3`... (`c4` = 60).
pub fn note_name(midi: u8) -> String {
    const NAMES: [&str; 12] = ["c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b"];
    let octave = i32::from(midi / 12) - 1;
    format!("{}{octave}", NAMES[usize::from(midi % 12)])
}

/// Bjorklund's algorithm: `pulses` onsets spread as evenly as possible over
/// `steps` steps, starting with an onset (E(3,8) = `x..x..x.`). Used to
/// recognise Euclidean cycles. This is the Tidal/Strudel formulation
/// (repeatedly pairing the shorter list of groups with the longer one), the
/// same recursion as Strudel's `bjorklund` in `euclid.mjs` and as
/// `rb-rhythm::bjorklund`, kept local so that this crate depends on `rb-core`
/// only. `pulses` beyond `steps` is treated as `steps`.
pub(crate) fn bjorklund(pulses: u32, steps: u32) -> Vec<bool> {
    let steps = steps as usize;
    let pulses = (pulses as usize).min(steps);
    let mut counts = (pulses, steps - pulses);
    let mut xs: Vec<Vec<bool>> = vec![vec![true]; counts.0];
    let mut ys: Vec<Vec<bool>> = vec![vec![false]; counts.1];
    while counts.0.min(counts.1) > 1 {
        let (ons, offs) = counts;
        if ons > offs {
            // "left": the first `offs` groups absorb the remainder groups.
            let tail = xs.split_off(offs);
            for (x, y) in xs.iter_mut().zip(ys.iter()) {
                x.extend_from_slice(y);
            }
            ys = tail;
            counts = (offs, ons - offs);
        } else {
            // "right": every group absorbs one of the first `ons` remainder groups.
            let tail = ys.split_off(ons);
            for (x, y) in xs.iter_mut().zip(ys.iter()) {
                x.extend_from_slice(y);
            }
            ys = tail;
            counts = (ons, offs - ons);
        }
    }
    xs.into_iter().flatten().chain(ys.into_iter().flatten()).collect()
}

/// The smallest rotation `r` (steps to the right, i.e. later) for which the
/// Bjorklund pattern of `(pulses, steps)` reproduces `bools`, if any:
/// `bools[(i + r) % n] == bjorklund[i]`, Strudel's `euclidRot` convention.
fn euclid_rotation(bools: &[bool], pulses: u32, steps: u32) -> Option<u32> {
    let base = bjorklund(pulses, steps);
    let n = base.len();
    if n == 0 || n != bools.len() {
        return None;
    }
    (0..n).find(|&r| (0..n).all(|i| bools[(i + r) % n] == base[i])).map(|r| r as u32)
}

/// Text that is safe inside a `//` comment: line breaks and other control
/// characters (which would end the comment and let the rest run as code)
/// become spaces.
fn comment_text(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || c == '\u{2028}' || c == '\u{2029}' { ' ' } else { c }).collect()
}

/// Text that is safe inside a quoted JavaScript string: quotes and backslashes
/// are escaped and control characters (a raw line break ends the literal) are
/// removed.
fn js_string(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control() && *c != '\u{2028}' && *c != '\u{2029}').collect();
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\'', "\\'")
}

fn struct_string(pattern: &Pattern) -> String {
    pattern.steps.iter().map(|s| if s.active { "x" } else { "~" }).collect::<Vec<_>>().join(" ")
}

/// The Strudel expression for one cycle's pattern played with `sound`.
fn pattern_expr(pattern: &Pattern, sound: &str) -> String {
    if pattern.is_empty() || pattern.pulses() == 0 {
        return "silence".to_string();
    }
    let s = format!("s(\"{}\")", js_string(sound));
    match &pattern.kind {
        PatternKind::Euclidean { pulses, steps, .. } if *steps as usize == pattern.len() && pulses <= steps => {
            if let Some(r) = euclid_rotation(&pattern.bools(), *pulses, *steps) {
                return format!("{s}.euclidRot({pulses}, {steps}, {r})");
            }
        }
        PatternKind::Straight { pulses } if *pulses as usize == pattern.len() && pattern.pulses() == *pulses => {
            return format!("{s}.struct(\"x*{pulses}\")");
        }
        _ => {}
    }
    format!("{s}.struct(\"{}\")", struct_string(pattern))
}

struct Segment {
    weight: f64,
    expr: String,
    comment: String,
}

/// Round a weight to the six decimals it is printed with.
fn round_weight(w: f64) -> f64 {
    (w * 1e6).round() / 1e6
}

fn push_segment(segments: &mut Vec<Segment>, weight: f64, expr: String, comment: String) {
    let weight = round_weight(weight);
    if weight.is_finite() && weight > 0.0 {
        segments.push(Segment { weight, expr, comment });
    }
}

/// The `(cycle index, step)` pairs that an event of the voice actually plays,
/// or `None` when the events do not carry usable labels (a hand-built plan
/// whose events name a missing cycle or an inactive step), in which case
/// every active step is taken to play.
fn played_steps(events: &VoiceEvents) -> Option<BTreeSet<(u32, u32)>> {
    let mut patterns: BTreeMap<u32, &Pattern> = BTreeMap::new();
    for c in &events.cycles {
        if patterns.insert(c.index, &c.pattern).is_some() {
            return None;
        }
    }
    let mut played = BTreeSet::new();
    for e in &events.events {
        let step = patterns.get(&e.cycle).and_then(|p| p.steps.get(e.step as usize));
        if !step.is_some_and(|s| s.active) {
            return None;
        }
        played.insert((e.cycle, e.step));
    }
    Some(played)
}

/// Append silence from `*cursor` to `until` (merging with a preceding rest).
fn push_rest(segments: &mut Vec<Segment>, cursor: &mut f64, until: f64, origin: f64) {
    let gap = until - *cursor;
    if gap > 1e-6 {
        let comment = format!("rest until {:.3} s", until - origin);
        match segments.last_mut() {
            Some(last) if last.expr == "silence" => {
                last.weight = round_weight(last.weight + gap);
                last.comment = comment;
            }
            _ => push_segment(segments, gap, "silence".to_string(), comment),
        }
        *cursor = until;
    }
}

/// Segments from the voice's cycles: leading silence from the origin, each
/// cycle, and silence for any gap. Only the steps that have an event sound
/// (the sequencer lists every grid cycle but emits events only inside the
/// voice's entrance..exit window), and steps that start before the origin
/// (or before the end of the previous segment) are dropped, so every segment
/// stays on its real time.
fn cycle_segments(events: &VoiceEvents, sound: &str, origin: f64, per_hit_notes: bool) -> Vec<Segment> {
    let played = played_steps(events);
    // Per-hit note names for arpeggios: one token per step.
    let notes: Option<BTreeMap<(u32, u32), u8>> =
        (per_hit_notes && played.is_some()).then(|| events.events.iter().map(|e| ((e.cycle, e.step), e.note)).collect());
    let mut cycles: Vec<&CycleInfo> = events
        .cycles
        .iter()
        .filter(|c| c.start.is_finite() && c.duration.is_finite() && c.duration > 0.0)
        .filter(|c| c.end().is_finite() && c.end() > origin)
        .collect();
    cycles.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut segments = Vec::new();
    let mut cursor = origin;
    for c in cycles {
        let n = c.pattern.len();
        let end = c.end();
        if end <= cursor + 1e-6 {
            continue;
        }
        let sounding: Vec<bool> = c
            .pattern
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| s.active && played.as_ref().is_none_or(|p| p.contains(&(c.index, i as u32))))
            .collect();
        let masked = sounding != c.pattern.bools();
        // Steps that start before the cursor are not played.
        let step = c.duration / n.max(1) as f64;
        let first = if c.start < cursor - 1e-6 {
            ((((cursor - c.start) / step) - 1e-6).ceil().max(0.0) as usize).min(n)
        } else {
            0
        };
        let kept = &sounding[first.min(sounding.len())..];
        if !kept.contains(&true) {
            push_rest(&mut segments, &mut cursor, end, origin);
            continue;
        }
        let start = c.start + first as f64 * step;
        push_rest(&mut segments, &mut cursor, start, origin);
        let expr = if let Some(nm) = notes.as_ref() {
            let tokens: Vec<String> = (first..n)
                .map(|i| match (sounding[i], nm.get(&(c.index, i as u32))) {
                    (true, Some(&note)) => note_name(note),
                    _ => "~".to_string(),
                })
                .collect();
            format!("note(\"{}\").s(\"{}\")", tokens.join(" "), js_string(sound))
        } else if first == 0 && !masked {
            pattern_expr(&c.pattern, sound)
        } else {
            pattern_expr(&Pattern::from_bools(kept, PatternKind::Custom), sound)
        };
        let mut comment = format!(
            "cycle {} @ {:.3} s: {} {} {:.3} Hz",
            c.index,
            c.start - origin,
            c.pattern.describe(),
            c.pattern.ascii(),
            c.frequency_hz
        );
        if first > 0 {
            let _ = write!(comment, " (its first {first} steps are before {:.3} s; dropped)", start - origin);
        }
        if masked {
            let hits = kept.iter().filter(|&&b| b).count();
            let _ = write!(comment, " ({hits} of {} hits have events)", c.pattern.pulses());
        }
        push_segment(&mut segments, end - start, expr, comment);
        cursor = end;
    }
    segments
}

/// Segments from bare events (voices without cycles, source click tracks):
/// one hit per event, each lasting until the next event.
fn event_segments(events: &VoiceEvents, sound: &str, origin: f64) -> Vec<Segment> {
    let mut hits: Vec<(f64, f64)> = events
        .events
        .iter()
        .filter(|e| e.time.is_finite() && e.time >= origin - 1e-6)
        .map(|e| (e.time, if e.duration.is_finite() { e.duration.max(0.05) } else { 0.05 }))
        .collect();
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut segments = Vec::new();
    let Some(&(first, _)) = hits.first() else {
        return segments;
    };
    if first - origin > 1e-6 {
        push_segment(&mut segments, first - origin, "silence".to_string(), "rest".to_string());
    }
    let hit = format!("s(\"{}\")", js_string(sound));
    for (i, &(t, d)) in hits.iter().enumerate() {
        let weight = match hits.get(i + 1) {
            Some(&(next, _)) => next - t,
            None => d,
        };
        push_segment(&mut segments, weight, hit.clone(), format!("hit @ {:.3} s", t - origin));
    }
    segments
}

fn note_modifier(cfg: &VoiceConfig) -> Option<String> {
    if !cfg.instrument.kind.is_pitched() {
        return None;
    }
    match &cfg.pitch {
        PitchSpec::Fixed { note } => Some(format!(".note(\"{}\")", note_name(*note))),
        // Arpeggios are written per hit inside each cycle (see `cycle_segments`).
        PitchSpec::Arpeggio { .. } => None,
        PitchSpec::Percussion { .. } => None,
    }
}

/// Append trailing silence so the segments add up to `total` seconds.
fn pad_to(segments: &mut Vec<Segment>, total: f64) {
    let sum: f64 = segments.iter().map(|s| s.weight).sum();
    if !segments.is_empty() && total - sum > 1e-6 {
        push_segment(segments, total - sum, "silence".to_string(), "rest until the end of the export".to_string());
    }
}

fn write_block(out: &mut String, var: &str, title: &str, segments: &[Segment], modifiers: &[String]) {
    let title = comment_text(title);
    if segments.is_empty() {
        let _ = writeln!(out, "// {title}: nothing to play\nconst {var} = silence\n");
        return;
    }
    let total: f64 = round_weight(segments.iter().map(|s| s.weight).sum());
    let _ = writeln!(out, "// {title}: {} segments, {total:.3} s", segments.len());
    let _ = writeln!(out, "const {var} = timeCat(");
    for (i, s) in segments.iter().enumerate() {
        let comma = if i + 1 < segments.len() { "," } else { "" };
        let _ = writeln!(out, "  [{:.6}, {}]{comma} // {}", s.weight, s.expr, comment_text(&s.comment));
    }
    // `.slow` comes first so that the modifiers (an arpeggio's `<...>` in
    // particular) keep running in real seconds instead of being stretched too.
    let _ = write!(out, ")\n  .slow({total:.6})");
    for m in modifiers {
        let _ = write!(out, "\n  {m}");
    }
    out.push_str("\n\n");
}

/// A complete Strudel snippet reproducing the bridge voices of `plan`, with
/// times relative to `plan.transition_start`. See the module docs for the
/// structure; the result is plain text and never fails.
pub fn strudel_code(plan: &TransitionPlan, opts: &StrudelOptions) -> String {
    let origin = opts.origin_seconds.filter(|o| o.is_finite()).unwrap_or(plan.transition_start);
    // Every layer lasts exactly the export length so stacked voices stay aligned.
    let export_len = (plan.total_duration - origin).max(0.0);
    let cfg = &plan.config;
    let mut out = String::new();
    let _ = writeln!(out, "// Generated by Rhythmic Bridge v{ENGINE_VERSION} — \"{}\"", comment_text(&cfg.name));
    let _ = writeln!(
        out,
        "// Track A {:.1} BPM (primary {:.3} Hz) → Track B {:.1} BPM (primary {:.3} Hz)",
        cfg.bpm_a, plan.freq_a, cfg.bpm_b, plan.freq_b
    );
    let _ = writeln!(
        out,
        "// Time 0 is audition timeline {origin:.3} s (the transition starts at {:.3} s); Track B launches {:.3} s after the transition start.",
        plan.transition_start,
        cfg.timeline.b_launch
    );
    let _ = writeln!(out, "// Each voice is a timeCat of its cycles weighted in seconds, slowed to its real length.");
    let _ = writeln!(out, "// Paste into https://strudel.cc and press play.");
    let _ = writeln!(out, "setcps(1) // one cycle = one second");
    if opts.use_samples {
        let _ = writeln!(out, "// Serve the samples first: run `npx @strudel/sampler` inside the strudel folder.");
        let _ = writeln!(
            out,
            "samples({{ {PRIMARY_SAMPLE}: 'samples/{PRIMARY_SAMPLE}.wav', {COUNTER_SAMPLE}: \
             'samples/{COUNTER_SAMPLE}.wav' }}, '{}')",
            js_string(&opts.sample_base_url)
        );
    }
    out.push('\n');
    let mut layers: Vec<&str> = Vec::new();
    let voices = [
        (VoiceId::Primary, "primary", PRIMARY_SAMPLE, opts.primary_sound.as_str()),
        (VoiceId::Secondary, "counter", COUNTER_SAMPLE, opts.secondary_sound.as_str()),
    ];
    for (id, var, sample, synth_sound) in voices {
        let (Some(events), Some(vcfg)) = (plan.voice(id), cfg.voice(id)) else {
            continue;
        };
        // No events means nothing sounds in the stems or the MIDI either.
        if events.events.is_empty() {
            continue;
        }
        let sound = if opts.use_samples { sample } else { synth_sound };
        let per_hit = vcfg.instrument.kind.is_pitched() && matches!(vcfg.pitch, PitchSpec::Arpeggio { .. });
        let mut segments = if events.cycles.is_empty() {
            event_segments(events, sound, origin)
        } else {
            cycle_segments(events, sound, origin, per_hit)
        };
        pad_to(&mut segments, export_len);
        let mut modifiers = Vec::new();
        if let Some(note) = note_modifier(vcfg) {
            modifiers.push(note);
        }
        modifiers.push(format!(".gain({:.3})", db_to_gain(vcfg.gain_db)));
        modifiers.push(format!(".pan({:.2})", ((vcfg.pan.clamp(-1.0, 1.0) + 1.0) / 2.0)));
        if !opts.use_samples && SYNTH_SOUNDS.contains(&sound) {
            modifiers.push(".decay(0.08).sustain(0)".to_string());
        }
        let title = format!(
            "{} — {}, entrance {:.3} s, exit {:.3} s",
            id.label(),
            vcfg.instrument.kind.label(),
            vcfg.entrance,
            vcfg.exit
        );
        write_block(&mut out, var, &title, &segments, &modifiers);
        layers.push(var);
    }
    if opts.include_source_clicks {
        let click = if opts.use_samples { COUNTER_SAMPLE } else { "hh" };
        for (id, var) in [(VoiceId::SourceA, "sourceA"), (VoiceId::SourceB, "sourceB")] {
            let Some(events) = plan.voice(id) else { continue };
            if events.events.is_empty() {
                continue;
            }
            let mut segments = event_segments(events, click, origin);
            pad_to(&mut segments, export_len);
            let title = format!("{} (click representation of the selected source rhythm)", id.label());
            write_block(&mut out, var, &title, &segments, &[".gain(0.3)".to_string()]);
            layers.push(var);
        }
    }
    if layers.is_empty() {
        let _ = writeln!(out, "// The plan has no events.\nsilence");
    } else {
        let _ = writeln!(out, "stack({})", layers.join(", "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{synthetic_plan, FREQ_B, ORIGIN};
    use rb_core::{ArpPattern, InstrumentSpec, NoteEvent, Step};

    /// Weights of the `const <var> = timeCat(` block.
    fn weights(code: &str, var: &str) -> Vec<f64> {
        let start = code.find(&format!("const {var} = timeCat(")).unwrap();
        code[start..]
            .lines()
            .skip(1)
            .take_while(|l| l.starts_with("  ["))
            .map(|l| l.trim_start_matches("  [").split(',').next().unwrap().parse::<f64>().unwrap())
            .collect()
    }

    fn slow_value(code: &str, var: &str) -> f64 {
        let start = code.find(&format!("const {var} = timeCat(")).unwrap();
        let block = &code[start..];
        let at = block.find(".slow(").unwrap() + 6;
        block[at..].split(')').next().unwrap().parse().unwrap()
    }

    #[test]
    fn snippet_has_the_required_structure_and_exact_weights() {
        let plan = synthetic_plan();
        let code = strudel_code(&plan, &StrudelOptions::default());
        assert!(code.contains("setcps(1)"));
        assert!(code.contains("timeCat("));
        assert!(code.contains("euclidRot(12, 16, 0)"));
        assert!(code.contains("euclidRot(8, 16, 0)"));
        assert!(code.contains("s(\"triangle\")"));
        assert!(code.contains("s(\"hh\")"));
        assert!(code.contains(".note(\"a4\")"));
        assert!(code.contains(".decay(0.08).sustain(0)"));
        assert!(code.contains(".gain(0.501)"));
        assert!(code.contains("stack(primary, counter)"));
        assert!(!code.contains("samples("));
        // Primary: cycle 0 (2 s from the origin), a 10 s rest, cycle 1 (8/5.667 s).
        // Every layer lasts the export length so stacked voices stay aligned.
        let export_len = plan.total_duration - ORIGIN;
        let w = weights(&code, "primary");
        assert_eq!(w.len(), 4);
        assert!((w[0] - 2.0).abs() < 1e-6);
        assert!((w[1] - 10.0).abs() < 1e-6);
        assert!((w[2] - 8.0 / FREQ_B).abs() < 1e-5);
        let total: f64 = w.iter().sum();
        assert!((total - export_len).abs() < 1e-5, "{total} vs {export_len}");
        assert!((slow_value(&code, "primary") - total).abs() < 2e-6);
        // Counter: 3 s of silence, one 2 s cycle, then silence to the end.
        let w = weights(&code, "counter");
        assert_eq!(w.len(), 3);
        assert!((w[0] - 3.0).abs() < 1e-6);
        assert!((w[1] - 2.0).abs() < 1e-6);
        assert!((w.iter().sum::<f64>() - export_len).abs() < 1e-5);
        assert!((slow_value(&code, "counter") - export_len).abs() < 2e-5);
        assert!(!code.contains(".note(\"f#2\")"));
    }

    #[test]
    fn sample_variant_uses_served_samples() {
        let plan = synthetic_plan();
        let opts = StrudelOptions { use_samples: true, include_source_clicks: true, ..Default::default() };
        let code = strudel_code(&plan, &opts);
        assert!(code.contains("samples({ primary: 'samples/primary.wav', counter: 'samples/counter.wav' }, 'http://localhost:5432/')"));
        assert!(code.contains("s(\"primary\").euclidRot(12, 16, 0)"));
        assert!(code.contains("s(\"counter\").euclidRot(8, 16, 0)"));
        assert!(!code.contains(".decay("));
        // The synthetic plan has no source clicks, so no extra layers appear.
        assert!(code.contains("stack(primary, counter)"));
    }

    #[test]
    fn source_clicks_and_bare_events_become_hits() {
        let mut plan = synthetic_plan();
        plan.source_a.events = (0..4)
            .map(|i| NoteEvent { voice: VoiceId::SourceA, time: 9.0 + 0.5 * f64::from(i), duration: 0.1, ..Default::default() })
            .collect();
        let opts = StrudelOptions { include_source_clicks: true, ..Default::default() };
        let code = strudel_code(&plan, &opts);
        assert!(code.contains("stack(primary, counter, sourceA)"));
        let w = weights(&code, "sourceA");
        assert_eq!(&w[..5], &[1.0, 0.5, 0.5, 0.5, 0.1]);
        assert!((w.iter().sum::<f64>() - (plan.total_duration - plan.transition_start)).abs() < 1e-5);
    }

    #[test]
    fn pattern_expressions_cover_every_kind() {
        let sound = "triangle";
        let e38 = Pattern::from_bools(&bjorklund(3, 8), PatternKind::Euclidean { pulses: 3, steps: 8, rotation: 0 });
        assert_eq!(e38.ascii(), "x..x..x.");
        assert_eq!(pattern_expr(&e38, sound), "s(\"triangle\").euclidRot(3, 8, 0)");
        // A rotated Euclidean pattern: the rotation is recovered from the steps.
        // E(3,8) moved one step later is `.x..x..x`, Strudel's euclidRot(3, 8, 1).
        let rotated = Pattern::from_bools(
            &[false, true, false, false, true, false, false, true],
            PatternKind::Euclidean { pulses: 3, steps: 8, rotation: 1 },
        );
        assert_eq!(pattern_expr(&rotated, sound), "s(\"triangle\").euclidRot(3, 8, 1)");
        // Two steps earlier is six steps later, whatever the kind's rotation field says.
        let earlier = Pattern::from_bools(
            &[false, true, false, false, true, false, true, false],
            PatternKind::Euclidean { pulses: 3, steps: 8, rotation: 0 },
        );
        assert_eq!(pattern_expr(&earlier, sound), "s(\"triangle\").euclidRot(3, 8, 6)");
        let straight = Pattern::from_bools(&[true; 5], PatternKind::Straight { pulses: 5 });
        assert_eq!(pattern_expr(&straight, sound), "s(\"triangle\").struct(\"x*5\")");
        let custom = Pattern::from_bools(&[true, false, true, true], PatternKind::Custom);
        assert_eq!(pattern_expr(&custom, sound), "s(\"triangle\").struct(\"x ~ x x\")");
        // A Euclidean label whose steps are not Euclidean falls back to the explicit form.
        let not_euclid = Pattern::from_bools(&[true, true, false, false, false, false, false, true], PatternKind::Euclidean { pulses: 3, steps: 8, rotation: 0 });
        assert_eq!(pattern_expr(&not_euclid, sound), "s(\"triangle\").struct(\"x x ~ ~ ~ ~ ~ x\")");
        assert_eq!(pattern_expr(&Pattern::empty(4), sound), "silence");
        assert_eq!(pattern_expr(&Pattern { steps: vec![Step::on()], kind: PatternKind::Custom }, "a\"b"), "s(\"a\\\"b\").struct(\"x\")");
        assert_eq!(bjorklund(5, 8).iter().map(|&b| if b { 'x' } else { '.' }).collect::<String>(), "x.xx.xx.");
        assert_eq!(bjorklund(0, 4), vec![false; 4]);
        assert_eq!(bjorklund(4, 4), vec![true; 4]);
        assert!(bjorklund(3, 0).is_empty());
        assert_eq!(bjorklund(9, 4), vec![true; 4]);
    }

    #[test]
    fn note_names_and_arpeggios() {
        assert_eq!(note_name(69), "a4");
        assert_eq!(note_name(60), "c4");
        assert_eq!(note_name(61), "c#4");
        assert_eq!(note_name(0), "c-1");
        assert_eq!(note_name(127), "g9");
        let mut plan = synthetic_plan();
        plan.config.primary.pitch =
            PitchSpec::Arpeggio { root: 57, scale: "pentatonic_minor".into(), octaves: 1, pattern: ArpPattern::UpDown };
        let code = strudel_code(&plan, &StrudelOptions::default());
        // Arpeggios are written per hit from the events' notes, one token per step.
        assert!(code.contains("note(\"a4 "), "{code}");
        assert!(!code.contains(".note(\"<"), "{code}");
        plan.config.primary.instrument = InstrumentSpec::click();
        let code = strudel_code(&plan, &StrudelOptions::default());
        assert!(!code.contains(".note("));
        let empty = TransitionPlan::default();
        let code = strudel_code(&empty, &StrudelOptions::default());
        assert!(code.contains("setcps(1)"));
        assert!(code.trim_end().ends_with("silence"));
    }
}
