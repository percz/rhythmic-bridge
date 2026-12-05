//! Plain-text tables printed by the CLI.

use rb_core::{AnalysisResult, Candidate, Relationship, TransitionPlan, VoiceEvents};
use rb_sequencer::{average_frequency, check_continuity};

pub fn analysis(label: &str, a: &AnalysisResult) {
    println!("\n== {label} analysis ({}) ==", if a.known_parameters { "known synthetic parameters" } else { "audio analysis" });
    println!("region {:.2}–{:.2} s", a.region.start, a.region.end);
    match &a.bpm {
        Some(b) => println!("BPM estimate {:.2} (confidence {:.2})", b.bpm, b.confidence),
        None => println!("BPM estimate: none"),
    }
    if let Some(k) = a.chroma.as_ref().and_then(|c| c.key.clone()) {
        println!("key estimate {k}");
    }
    for m in &a.messages {
        println!("note: {m}");
    }
    println!("{:<16} {:<10} {:>8} {:>9} {:>7} {:>6} {:>6}  {:<28} harmonic_of", "id", "band", "Hz", "period ms", "phase s", "str", "conf", "relation");
    for c in &a.components {
        println!(
            "{:<16} {:<10} {:>8.3} {:>9.1} {:>7.3} {:>6.2} {:>6.2}  {:<28} {}",
            c.id,
            c.band,
            c.frequency_hz,
            c.period_ms,
            c.phase_seconds,
            c.strength,
            c.confidence,
            c.bpm_relation.as_ref().map(|r| r.label.clone()).unwrap_or_default(),
            c.harmonic_of.clone().unwrap_or_default()
        );
    }
}

pub fn bands(a: &AnalysisResult) {
    println!("\n-- bands --");
    for b in &a.bands {
        let peaks: Vec<String> = b.peaks.iter().take(4).map(|p| format!("{:.2} Hz ({:.2})", p.frequency_hz, p.magnitude)).collect();
        println!("{:<10} activity {:.2}  onsets {:>4}  peaks {}", b.band.id, b.activity, b.onsets.len(), peaks.join(", "));
    }
}

pub fn relationships(rels: &[Relationship]) {
    println!("\n== Relationships (top {}) ==", rels.len().min(8));
    for r in rels.iter().take(8) {
        println!(
            "{:.3}  {} ↔ {}  {:.3} → {:.3} Hz  ratio {:.3}{}",
            r.score,
            r.component_a,
            r.component_b,
            r.freq_a,
            r.freq_b,
            r.ratio,
            r.simple_ratio.map(|s| format!(" (≈{} dev {:.3})", s.label(), s.deviation)).unwrap_or_default()
        );
        println!("       {}", r.explanation);
    }
}

pub fn candidates(cands: &[Candidate]) {
    println!("\n== Candidates ==");
    for c in cands {
        let w: Vec<String> = c.breakdown.weights.iter().map(|(n, w)| format!("{n} {w:.2}")).collect();
        if w.is_empty() {
            println!("{}  [{:?}] {}", c.id, c.category, c.title);
        } else {
            println!("{}  [{:?}] {}  score {:.3} (heuristic; weights {})", c.id, c.category, c.title, c.score, w.join(", "));
        }
        println!("       {}", c.explanation);
    }
}

fn voice_cycles(v: &VoiceEvents) {
    println!("\n-- {} --", v.voice.label());
    println!("{:>5} {:>8} {:>7}  {:<18} {:<20} {:>3} {:>3} {:>7} {:>7} {:>5}", "cycle", "start", "dur", "steps", "pattern", "K", "N", "Hz", "BPM", "prog");
    for c in &v.cycles {
        println!(
            "{:>5} {:>8.3} {:>7.3}  {:<18} {:<20} {:>3} {:>3} {:>7.3} {:>7.2} {:>5.2}",
            c.index,
            c.start,
            c.duration,
            c.pattern.ascii(),
            c.pattern.describe(),
            c.pulses,
            c.steps,
            c.frequency_hz,
            c.virtual_bpm,
            c.progress
        );
    }
    match check_continuity(v) {
        Ok(()) => println!("continuity: ok ({} events)", v.events.len()),
        Err(e) => println!("continuity: FAILED: {e}"),
    }
    // Average frequency over the first and last complete cycles that have events.
    let (first, last) = (v.events.first().map(|e| e.time), v.events.last().map(|e| e.time));
    let full: Vec<_> = v.cycles.iter().filter(|c| first.is_some_and(|f| c.start >= f - 1e-9) && last.is_some_and(|l| c.end() <= l + 1e-9)).collect();
    if let (Some(a), Some(b)) = (full.first(), full.last()) {
        println!(
            "average rate: first full cycle {:.3} Hz ({}), last full cycle {:.3} Hz ({})",
            average_frequency(v, a.start, a.end()),
            a.pattern.describe(),
            average_frequency(v, b.start, b.end()),
            b.pattern.describe()
        );
    }
}

pub fn plan(plan: &TransitionPlan) {
    println!("\n== Plan ==\n{}", rb_transition::summarize(plan));
    if let Some(s) = &plan.single {
        println!(
            "Single bridge: E({},{}) rot {} (relationship {}/{}, grid offset {}), {:.3} s cycle, {:.1} ms steps, {:.4} Hz average (Track B reference {:.4} Hz), cycle origin {:.3} s",
            s.pulses, s.steps, s.rotation, s.relationship_pulses, s.base_steps, s.grid_offset, s.cycle_seconds, s.step_seconds * 1000.0, s.bridge_hz, s.freq_b, s.cycle_origin
        );
        println!("Reference layers: outgoing {} notes, incoming {} notes, {} gated", plan.source_a.events.len(), plan.source_b.events.len(), plan.gated.len());
        println!("Fill: {} notes per cycle, {} notes in all", s.fill_pulses, plan.secondary().map(|v| v.events.len()).unwrap_or(0));
    }
    for v in &plan.voices {
        voice_cycles(v);
    }
}
