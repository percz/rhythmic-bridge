//! The complete export folder: stems, MIDI, `plan.json`,
//! `bridge_manifest.json` and the Strudel scripts.
//!
//! Layout written by [`export_bundle`]:
//!
//! ```text
//! <dir>/
//!   Bridge_01_Primary.wav      primary voice stem
//!   Bridge_02_Counter.wav      secondary voice stem
//!   Bridge_Combined.wav        both voices (as rendered by the caller)
//!   Bridge_01_Primary.mid      per-voice MIDI (not in absolute_audio mode)
//!   Bridge_02_Counter.mid
//!   Bridge_Combined.mid        format-1 file with both voices (when enabled)
//!   Audition_Mix.wav           only on request, and only when provided
//!   plan.json                  the TransitionPlan
//!   bridge_manifest.json       placement, timing mode, cycle summary, warnings
//!   strudel/bridge.strudel.js          built-in synth variant
//!   strudel/bridge_samples.strudel.js  sample variant
//!   strudel/samples/<name>.wav         one-shots for the sample variant
//!   strudel/README.md
//! ```
//!
//! Stems share the origin and the same length: frames before the origin are
//! dropped and every stem is zero-padded to
//! `max(bridge length − origin, plan.total_duration − origin)`. Nothing is
//! resampled, normalised or limited.

use crate::json::{io_error, write_json};
use crate::manifest::{build_manifest, export_origin_seconds, midi_mode_explanation, voice_key, BridgeManifest, ManifestFile};
use crate::midi::{midi_bytes, midi_combined, plan_midi_voices, MidiExportOptions, TimeMap};
use crate::strudel::{strudel_code, StrudelOptions, COUNTER_SAMPLE, PRIMARY_SAMPLE};
use crate::wav::{check_bits, write_wav, WavReport};
use rb_core::{AudioBuffer, ExportConfig, MidiTimingMode, RbError, RbResult, RenderedBridge, TransitionPlan, VoiceId};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// File name of the primary voice stem.
pub const PRIMARY_STEM: &str = "Bridge_01_Primary.wav";
/// File name of the secondary voice stem.
pub const SECONDARY_STEM: &str = "Bridge_02_Counter.wav";
/// File name of the combined stem.
pub const COMBINED_STEM: &str = "Bridge_Combined.wav";
/// Single bridge: the outgoing reference layer.
pub const OUTGOING_STEM: &str = "Reference_Outgoing.wav";
/// Single bridge: the incoming reference layer.
pub const INCOMING_STEM: &str = "Reference_Incoming.wav";
/// Single bridge: outgoing reference + bridge + incoming reference.
pub const GENERATED_LAYER: &str = "Generated_Layer.wav";

/// Single bridge: outgoing reference MIDI.
pub const OUTGOING_MIDI: &str = "Reference_Outgoing.mid";
/// Single bridge: incoming reference MIDI.
pub const INCOMING_MIDI: &str = "Reference_Incoming.mid";
/// File name of the primary voice MIDI file.
pub const PRIMARY_MIDI: &str = "Bridge_01_Primary.mid";
/// File name of the secondary voice MIDI file.
pub const SECONDARY_MIDI: &str = "Bridge_02_Counter.mid";
/// Single bridge: the fill voice's stem (written when the fill plays).
pub const FILL_STEM: &str = "Bridge_02_Fill.wav";
/// Single bridge: the fill voice's MIDI file (written when the fill plays).
pub const FILL_MIDI: &str = "Bridge_02_Fill.mid";
/// File name of the combined MIDI file.
pub const COMBINED_MIDI: &str = "Bridge_Combined.mid";
/// File name of the audition mix.
pub const AUDITION_MIX: &str = "Audition_Mix.wav";
/// File name of the serialised plan.
pub const PLAN_JSON: &str = "plan.json";
/// File name of the manifest.
pub const MANIFEST_JSON: &str = "bridge_manifest.json";
/// Sub-directory holding the Strudel scripts.
pub const STRUDEL_DIR: &str = "strudel";
/// Strudel script using built-in sounds.
pub const STRUDEL_SYNTH: &str = "bridge.strudel.js";
/// Strudel script using the exported one-shots.
pub const STRUDEL_SAMPLES: &str = "bridge_samples.strudel.js";

/// Peak above which a stem is reported as close to clipping (−0.1 dBFS).
const NEAR_CLIP_PEAK: f32 = 0.988_55;

/// Longest stem [`export_bundle`] will write (two hours); a longer request is
/// a corrupt plan, not a transition.
const MAX_STEM_SECONDS: f64 = 7200.0;

/// What [`export_bundle`] wrote.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportReport {
    /// Every file written, as paths under the export directory, in the manifest's order.
    pub files: Vec<PathBuf>,
    /// Problems found while exporting (also stored in the manifest).
    pub warnings: Vec<String>,
    /// The manifest as written to `bridge_manifest.json`.
    pub manifest: BridgeManifest,
    /// What the three MIDI timing modes mean and which one was used.
    pub midi_mode_explanation: String,
}

struct Writer<'a> {
    dir: &'a Path,
    files: Vec<ManifestFile>,
    warnings: Vec<String>,
}

impl Writer<'_> {
    fn path(&self, relative: &str) -> PathBuf {
        let mut p = self.dir.to_path_buf();
        for part in relative.split('/') {
            p.push(part);
        }
        p
    }

    fn add(&mut self, relative: &str, kind: &str, voice: Option<VoiceId>) {
        self.files.push(ManifestFile::new(relative, kind, voice.map(voice_key)));
    }

    fn write_bytes(&mut self, relative: &str, kind: &str, voice: Option<VoiceId>, bytes: &[u8]) -> RbResult<()> {
        let path = self.path(relative);
        crate::json::ensure_parent(&path)?;
        std::fs::write(&path, bytes).map_err(|e| io_error(&path, "write", &e))?;
        self.add(relative, kind, voice);
        Ok(())
    }

    fn write_text(&mut self, relative: &str, kind: &str, text: &str) -> RbResult<()> {
        self.write_bytes(relative, kind, None, text.as_bytes())
    }

    fn write_audio(&mut self, relative: &str, kind: &str, voice: Option<VoiceId>, buf: &AudioBuffer, bits: u16) -> RbResult<WavReport> {
        let path = self.path(relative);
        let report = write_wav(buf, &path, bits)?;
        self.add(relative, kind, voice);
        Ok(report)
    }

    fn check_levels(&mut self, relative: &str, report: &WavReport, is_stem: bool) {
        if report.clipped_samples > 0 {
            self.warnings.push(format!(
                "{relative}: {} samples exceeded full scale and were clipped (peak {:.2} dBFS)",
                report.clipped_samples,
                report.peak_dbfs()
            ));
        } else if report.peak > 1.0 {
            self.warnings.push(format!(
                "{relative}: peak {:.2} dBFS is over full scale; the float file keeps it unclipped, but it will clip when \
                 converted to an integer format or played without headroom",
                report.peak_dbfs()
            ));
        } else if report.peak > NEAR_CLIP_PEAK {
            self.warnings.push(format!("{relative}: peak {:.2} dBFS is close to clipping", report.peak_dbfs()));
        }
        if is_stem && report.frames > 0 && report.peak <= 0.0 {
            self.warnings.push(format!("{relative} is silent"));
        }
    }
}

/// Drop everything before `start_frame`, convert to stereo and pad/trim to `frames`.
fn trim(buf: &AudioBuffer, start_frame: usize, frames: usize) -> AudioBuffer {
    let mut out = buf.to_stereo().slice_frames(start_frame, start_frame.saturating_add(frames));
    out.resize_frames(frames);
    out
}

fn sanitize_name(name: &str, index: usize) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if clean.is_empty() {
        format!("sample{index}")
    } else {
        clean
    }
}

fn klang_readme(plan: &TransitionPlan) -> String {
    let mut s = String::from(
        "# Klang Studio bridge\n\n`Bridge_Sequence.k` is a self-playing Klang Studio effect (https://nash.audio/klang) with this \
         bridge baked in. Put **Effect Studio** on an empty audio track (or on Track A: the input passes through), \
         open the file, and automate its **Run** toggle to switch on at the transition point: the bridge then plays \
         in absolute time, independent of the Live Set tempo. Gain, Pitch, Decay, Counter Gain and Spacing (a live \
         scale of the gaps between events: 1 = as generated) stay live.\n\n\
         The MIDI files work with the `BridgePrimary.k` / `BridgeCounter.k` synths in `integrations/klang/` too.\n\n\
         ## MicroNudge suggestions\n\n",
    );
    if plan.freq_b > 0.0 {
        s.push_str(&format!("- Echo (ms) for a rhythmic echo at Track B's bridge period: {:.1}\n", 1000.0 / plan.freq_b));
    }
    for n in plan.notes.iter().filter(|n| n.starts_with("Nudge: ")) {
        s.push_str(&format!("- {}\n", n.trim_start_matches("Nudge: ")));
    }
    s
}

fn strudel_readme(base_url: &str, sample_names: &[String]) -> String {
    let samples = if sample_names.is_empty() {
        "No one-shot samples were exported, so only the synth variant will play.".to_string()
    } else {
        format!("One-shot samples in `samples/`: {}.", sample_names.join(", "))
    };
    format!(
        "# Rhythmic Bridge — Strudel export\n\n\
         Two scripts for <https://strudel.cc>:\n\n\
         - `{STRUDEL_SYNTH}` uses Strudel's built-in sounds: open strudel.cc, paste the file's contents into the \
         editor and press play (Ctrl+Enter).\n\
         - `{STRUDEL_SAMPLES}` plays the exported one-shots instead. {samples}\n\n\
         ## Serving the samples\n\n\
         Browsers cannot read local files, so serve this folder over HTTP with the Strudel sampler (a Node.js tool; \
         no Python needed):\n\n\
         ```\n\
         cd <this strudel folder>\n\
         npx @strudel/sampler\n\
         ```\n\n\
         It serves the folder at `{base_url}`, which is the base URL in the script's `samples(...)` call; change \
         that URL if you serve from somewhere else. Then paste `{STRUDEL_SAMPLES}` into strudel.cc and press play.\n\n\
         ## Timing\n\n\
         `setcps(1)` makes one Strudel cycle one second. Each voice is a `timeCat` whose weights are its cycle \
         durations in seconds (plus the leading silence), slowed to its total length, so every cycle plays at the \
         rendered timing. Time 0 is the transition start; the primary voice is Euclidean per cycle \
         (`euclidRot(pulses, steps, rotation)`), the counter voice follows the same scheme.\n"
    )
}

/// Write the complete export folder for `plan`. The caller renders `bridge`
/// (and the optional `audition` mix) at `cfg.sample_rate`; `one_shots` are
/// `(name, buffer)` pairs written to `strudel/samples/<name>.wav` (the sample
/// variant expects `primary` and `counter`); `track_a_len` resolves the
/// Track A placement in the manifest. Returns the files written, warnings
/// (clipping, missing voices) and the manifest.
pub fn export_bundle(
    plan: &TransitionPlan,
    bridge: &RenderedBridge,
    audition: Option<&AudioBuffer>,
    one_shots: &[(String, AudioBuffer)],
    dir: &Path,
    cfg: &ExportConfig,
    track_a_len: Option<f64>,
) -> RbResult<ExportReport> {
    check_bits(cfg.bits)?;
    if cfg.sample_rate == 0 {
        return Err(RbError::invalid("export sample_rate must be positive"));
    }
    if bridge.sample_rate != cfg.sample_rate {
        return Err(RbError::Export(format!(
            "bridge was rendered at {} Hz but the export asks for {} Hz; render at the export sample rate",
            bridge.sample_rate, cfg.sample_rate
        )));
    }
    let single = plan.single.is_some();
    let mut layers = vec![("primary", &bridge.primary), ("secondary", &bridge.secondary), ("combined", &bridge.combined)];
    if single {
        layers.extend([("outgoing", &bridge.outgoing), ("incoming", &bridge.incoming)]);
    }
    for (name, buf) in layers.iter().copied() {
        if buf.sample_rate != bridge.sample_rate {
            return Err(RbError::Export(format!("{name} stem sample rate {} differs from the bridge's {}", buf.sample_rate, bridge.sample_rate)));
        }
        if !buf.is_finite() {
            return Err(RbError::Export(format!("{name} stem contains non-finite samples")));
        }
    }
    if !plan.transition_start.is_finite()
        || plan.transition_start < 0.0
        || !plan.total_duration.is_finite()
        || plan.total_duration < 0.0
    {
        return Err(RbError::invalid("plan transition_start and total_duration must be finite and non-negative"));
    }
    // A voice that enters during the pre-roll would be cut by a transition-start
    // origin, so the export then starts at the audition start instead.
    let refs = single.then_some([&plan.source_a, &plan.source_b]);
    let earliest = [plan.primary(), plan.secondary()]
        .into_iter()
        .flatten()
        .chain(refs.into_iter().flatten())
        .filter_map(|v| v.events.first())
        .map(|e| e.time)
        .fold(f64::INFINITY, f64::min);
    let mut adjusted = cfg.clone();
    let mut origin_note = None;
    if cfg.origin == rb_core::ExportOrigin::TransitionStart && earliest < plan.transition_start - 1e-9 {
        adjusted.origin = rb_core::ExportOrigin::AuditionStart;
        // User tempo points are seconds from the origin: keep them on the
        // same timeline seconds when the origin moves.
        if let MidiTimingMode::TempoMap { points: Some(points) } = &mut adjusted.midi_mode {
            for p in points.iter_mut() {
                p.time += plan.transition_start;
            }
        }
        // The single bridge's references always start with the arrangement,
        // so that is its normal origin, not a warning.
        origin_note = (!single).then(|| format!(
            "a generated layer starts {:.3} s before the transition, so every file starts at the audition start instead; see place_at_track_a_seconds in the manifest",
            plan.transition_start - earliest
        ));
    }
    let cfg = &adjusted;
    let origin = export_origin_seconds(plan, cfg);

    // Encode the MIDI first: a bad PPQN, tempo or event time is then an error
    // before anything is written, not a half-finished folder.
    let mut midi_files: Vec<(&str, &str, Option<VoiceId>, Vec<u8>)> = Vec::new();
    let mut midi_warnings: Vec<String> = Vec::new();
    if matches!(cfg.midi_mode, MidiTimingMode::AbsoluteAudio) {
        midi_warnings
            .push("MIDI timing mode absolute_audio: no MIDI files were written; the stems carry the timing".to_string());
    } else {
        // Notes go to the nearest tick, so they can be half a tick off.
        let tick_ms = TimeMap::new(&MidiExportOptions::for_plan(plan, cfg, origin))?.max_tick_seconds() * 1000.0;
        if tick_ms > 1.0 {
            midi_warnings.push(format!(
                "MIDI resolution is coarse: one tick lasts {tick_ms:.2} ms at {} PPQN and the slowest tempo, so notes \
                 can sit up to {:.2} ms from their rendered time; raise ppqn (960 or more) for sub-millisecond timing",
                cfg.ppqn,
                tick_ms / 2.0
            ));
        }
        if single {
            for (events, vcfg, relative, id) in [
                (&plan.source_a, &plan.config.single.outgoing, OUTGOING_MIDI, VoiceId::SourceA),
                (&plan.source_b, &plan.config.single.incoming, INCOMING_MIDI, VoiceId::SourceB),
            ] {
                let opts = MidiExportOptions::for_voice(plan, cfg, vcfg, origin);
                midi_files.push((relative, "midi", Some(id), midi_bytes(events, vcfg, &opts)?));
            }
        }
        let has_fill = single && plan.secondary().is_some_and(|v| !v.events.is_empty());
        let voice_midis: &[(VoiceId, &str)] = match (single, has_fill) {
            (true, false) => &[(VoiceId::Primary, PRIMARY_MIDI)],
            (true, true) => &[(VoiceId::Primary, PRIMARY_MIDI), (VoiceId::Secondary, FILL_MIDI)],
            _ => &[(VoiceId::Primary, PRIMARY_MIDI), (VoiceId::Secondary, SECONDARY_MIDI)],
        };
        for &(id, relative) in voice_midis {
            match (plan.voice(id), plan.config.voice(id)) {
                (Some(events), Some(vcfg)) => {
                    let opts = MidiExportOptions::for_voice(plan, cfg, vcfg, origin);
                    midi_files.push((relative, "midi", Some(id), midi_bytes(events, vcfg, &opts)?));
                    if events.events.is_empty() {
                        midi_warnings.push(format!("{relative}: the {} has no events", id.label()));
                    }
                }
                _ => midi_warnings.push(format!("the plan has no {}; {relative} was not written", id.label())),
            }
        }
        if cfg.combined_midi {
            let voices = plan_midi_voices(plan);
            if voices.is_empty() {
                midi_warnings.push(format!("the plan has no bridge voices; {COMBINED_MIDI} was not written"));
            } else {
                let opts = MidiExportOptions::for_plan(plan, cfg, origin);
                midi_files.push((COMBINED_MIDI, "combined", None, midi_combined(&voices, &opts)?));
            }
        }
    }

    let rate = f64::from(cfg.sample_rate);
    let start_frame = (origin.max(0.0) * rate).round() as usize;
    let bridge_frames = layers.iter().map(|(_, b)| b.frames()).max().unwrap_or(0);
    let from_plan = ((plan.total_duration - origin).max(0.0) * rate).round() as usize;
    let frames = bridge_frames.saturating_sub(start_frame).max(from_plan);
    if frames as f64 / rate > MAX_STEM_SECONDS {
        return Err(RbError::Export(format!(
            "the export would be {:.0} s long, more than the {MAX_STEM_SECONDS:.0} s limit; check plan.total_duration",
            frames as f64 / rate
        )));
    }

    std::fs::create_dir_all(dir).map_err(|e| io_error(dir, "create directory", &e))?;
    let mut w = Writer { dir, files: Vec::new(), warnings: Vec::new() };
    w.warnings.extend(origin_note);
    if bridge_frames < start_frame.saturating_add(from_plan) {
        w.warnings.push(format!(
            "the rendered bridge ({:.3} s) is shorter than the plan ({:.3} s); stems are zero-padded",
            bridge.duration_seconds(),
            plan.total_duration
        ));
    }

    let primary = trim(&bridge.primary, start_frame, frames);
    let secondary = trim(&bridge.secondary, start_frame, frames);
    let combined = trim(&bridge.combined, start_frame, frames);
    let outgoing = if single { trim(&bridge.outgoing, start_frame, frames) } else { AudioBuffer::new(cfg.sample_rate, 2) };
    let incoming = if single { trim(&bridge.incoming, start_frame, frames) } else { AudioBuffer::new(cfg.sample_rate, 2) };
    let at = |b: &AudioBuffer, i: usize| b.data.get(i).copied().unwrap_or(0.0);
    let max_diff = (0..combined.data.len())
        .map(|i| (at(&combined, i) - (at(&primary, i) + at(&secondary, i) + at(&outgoing, i) + at(&incoming, i))).abs())
        .fold(0.0f32, f32::max);
    if max_diff > 1e-3 {
        w.warnings.push(format!("the combined stem is not the plain sum of the voice stems (max difference {max_diff:.4})"));
    }
    let stems: Vec<(&str, Option<VoiceId>, &AudioBuffer)> = if single {
        let mut v = vec![(PRIMARY_STEM, Some(VoiceId::Primary), &primary)];
        if plan.secondary().is_some_and(|v| !v.events.is_empty()) {
            v.push((FILL_STEM, Some(VoiceId::Secondary), &secondary));
        }
        v.extend([(OUTGOING_STEM, Some(VoiceId::SourceA), &outgoing), (INCOMING_STEM, Some(VoiceId::SourceB), &incoming), (GENERATED_LAYER, None, &combined)]);
        v
    } else {
        vec![(PRIMARY_STEM, Some(VoiceId::Primary), &primary), (SECONDARY_STEM, Some(VoiceId::Secondary), &secondary), (COMBINED_STEM, None, &combined)]
    };
    for (relative, voice, buf) in stems {
        let kind = if voice.is_some() { "stem" } else { "combined" };
        let report = w.write_audio(relative, kind, voice, buf, cfg.bits)?;
        w.check_levels(relative, &report, true);
    }

    let explanation = midi_mode_explanation(&cfg.midi_mode, plan.config.bpm_a, plan.config.bpm_b);
    for (relative, kind, voice, bytes) in &midi_files {
        w.write_bytes(relative, kind, *voice, bytes)?;
    }
    w.warnings.append(&mut midi_warnings);

    if cfg.include_audition_mix {
        match audition {
            Some(mix) if mix.sample_rate == cfg.sample_rate => {
                let mix_frames = mix.frames().saturating_sub(start_frame);
                let trimmed = trim(mix, start_frame, mix_frames);
                let report = w.write_audio(AUDITION_MIX, "audition_mix", None, &trimmed, cfg.bits)?;
                w.check_levels(AUDITION_MIX, &report, false);
            }
            Some(mix) => w.warnings.push(format!(
                "audition mix was rendered at {} Hz, not {} Hz; {AUDITION_MIX} was not written",
                mix.sample_rate, cfg.sample_rate
            )),
            None => w.warnings.push(format!("audition mix requested but none was provided; {AUDITION_MIX} was not written")),
        }
    }

    write_json(&w.path(PLAN_JSON), plan)?;
    w.add(PLAN_JSON, "json", None);

    if cfg.strudel {
        let synth = strudel_code(plan, &StrudelOptions { origin_seconds: Some(origin), ..Default::default() });
        w.write_text(&format!("{STRUDEL_DIR}/{STRUDEL_SYNTH}"), "strudel", &synth)?;
        let sample_opts = StrudelOptions { use_samples: true, origin_seconds: Some(origin), ..Default::default() };
        let with_samples = strudel_code(plan, &sample_opts);
        w.write_text(&format!("{STRUDEL_DIR}/{STRUDEL_SAMPLES}"), "strudel", &with_samples)?;
        let mut names = Vec::new();
        for (i, (name, buf)) in one_shots.iter().enumerate() {
            let clean = sanitize_name(name, i);
            if buf.sample_rate == 0 || buf.is_empty() {
                w.warnings.push(format!("one-shot {clean} is empty; not written"));
                continue;
            }
            let relative = format!("{STRUDEL_DIR}/samples/{clean}.wav");
            let voice = match clean.as_str() {
                PRIMARY_SAMPLE => Some(VoiceId::Primary),
                COUNTER_SAMPLE => Some(VoiceId::Secondary),
                _ => None,
            };
            let report = w.write_audio(&relative, "sample", voice, buf, cfg.bits)?;
            w.check_levels(&relative, &report, false);
            names.push(clean);
        }
        for expected in [PRIMARY_SAMPLE, COUNTER_SAMPLE] {
            if !names.iter().any(|n| n == expected) {
                w.warnings.push(format!(
                    "no one-shot named {expected} was provided; {STRUDEL_SAMPLES} refers to samples/{expected}.wav"
                ));
            }
        }
        let readme = strudel_readme(&sample_opts.sample_base_url, &names);
        w.write_text(&format!("{STRUDEL_DIR}/README.md"), "strudel", &readme)?;

        let origin = crate::manifest::export_origin_seconds(plan, cfg);
        let k = crate::klang::klang_code(plan, origin, &crate::klang::KlangOptions::default());
        w.write_text(crate::klang::KLANG_FILE, "klang", &k)?;
        w.write_text("klang/README.md", "klang", &klang_readme(plan))?;
    }

    // Files of an earlier export into the same folder that this export did not
    // write (the other layout's stems, MIDI files switched off, the audition
    // mix, the live-coding scripts) would otherwise pass for part of it.
    let strudel_synth = format!("{STRUDEL_DIR}/{STRUDEL_SYNTH}");
    let strudel_samples = format!("{STRUDEL_DIR}/{STRUDEL_SAMPLES}");
    for stale in [
        AUDITION_MIX,
        SECONDARY_STEM,
        COMBINED_STEM,
        OUTGOING_STEM,
        INCOMING_STEM,
        GENERATED_LAYER,
        OUTGOING_MIDI,
        INCOMING_MIDI,
        PRIMARY_MIDI,
        SECONDARY_MIDI,
        FILL_STEM,
        FILL_MIDI,
        COMBINED_MIDI,
        strudel_synth.as_str(),
        strudel_samples.as_str(),
        crate::klang::KLANG_FILE,
    ] {
        if !w.files.iter().any(|f| f.path == stale) && w.path(stale).exists() {
            let what = if stale == AUDITION_MIX { " (it contains source-track audio)" } else { "" };
            w.warnings.push(format!(
                "{stale} from an earlier export is still in the folder{what}; it is not part of this export, delete it \
                 before passing the folder on"
            ));
        }
    }

    w.add(MANIFEST_JSON, "json", None);
    let mut manifest = build_manifest(plan, cfg, track_a_len, &w.files);
    if cfg.strudel {
        manifest.klang = Some(crate::manifest::KlangSection {
            file: crate::klang::KLANG_FILE.to_string(),
            recommended_echo_ms: if plan.freq_b > 0.0 { 1000.0 / plan.freq_b } else { 0.0 },
            nudges: crate::manifest::parse_nudges(&plan.notes),
        });
    }
    manifest.warnings.clone_from(&w.warnings);
    write_json(&w.path(MANIFEST_JSON), &manifest)?;

    let files = w.files.iter().map(|f| w.path(&f.path)).collect();
    Ok(ExportReport { files, warnings: w.warnings, manifest, midi_mode_explanation: explanation })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::read_json;
    use crate::midi::parse_midi;
    use crate::testutil::{assert_json_close, synthetic_bridge, synthetic_plan, temp_dir, ORIGIN};
    use crate::wav::read_wav;
    use rb_core::ExportOrigin;

    fn one_shots(sample_rate: u32) -> Vec<(String, AudioBuffer)> {
        let click = |amp: f32| {
            let n = sample_rate as usize / 100;
            AudioBuffer::from_mono(sample_rate, (0..n).map(|i| amp * (1.0 - i as f32 / n as f32)).collect())
        };
        vec![("primary".to_string(), click(0.8)), ("counter".to_string(), click(0.5))]
    }

    fn first_audible_frame(buf: &AudioBuffer) -> Option<usize> {
        (0..buf.frames()).find(|&f| buf.sample(f, 0).abs() > 1e-4 || buf.sample(f, 1).abs() > 1e-4)
    }

    #[test]
    fn bundle_writes_everything_with_aligned_stems() {
        let plan = synthetic_plan();
        let cfg = ExportConfig { include_audition_mix: true, ..Default::default() };
        let bridge = synthetic_bridge(&plan, cfg.sample_rate);
        let audition = AudioBuffer::silent(cfg.sample_rate, 2, bridge.combined.frames());
        let dir = temp_dir("bundle");
        let report = export_bundle(&plan, &bridge, Some(&audition), &one_shots(cfg.sample_rate), &dir, &cfg, Some(100.0)).unwrap();
        let names: Vec<String> = report.files.iter().map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/")).collect();
        for expected in [
            "Bridge_01_Primary.wav",
            "Bridge_02_Counter.wav",
            "Bridge_Combined.wav",
            "Bridge_01_Primary.mid",
            "Bridge_02_Counter.mid",
            "Bridge_Combined.mid",
            "Audition_Mix.wav",
            "plan.json",
            "bridge_manifest.json",
            "strudel/bridge.strudel.js",
            "strudel/bridge_samples.strudel.js",
            "strudel/samples/primary.wav",
            "strudel/samples/counter.wav",
            "strudel/README.md",
            "klang/Bridge_Sequence.k",
            "klang/README.md",
        ] {
            assert!(names.contains(&expected.to_string()), "missing {expected} in {names:?}");
            assert!(dir.join(expected).is_file(), "{expected} not on disk");
        }
        assert_eq!(names.len(), 16);
        let manifest: crate::manifest::BridgeManifest = read_json(&dir.join("bridge_manifest.json")).unwrap();
        let klang = manifest.klang.expect("klang section");
        assert_eq!(klang.file, "klang/Bridge_Sequence.k");
        assert!(klang.recommended_echo_ms > 0.0);
        let primary = read_wav(&dir.join("Bridge_01_Primary.wav")).unwrap();
        let secondary = read_wav(&dir.join("Bridge_02_Counter.wav")).unwrap();
        let combined = read_wav(&dir.join("Bridge_Combined.wav")).unwrap();
        let expected_frames = ((plan.total_duration - ORIGIN) * f64::from(cfg.sample_rate)).round() as usize;
        assert_eq!(primary.frames(), expected_frames);
        assert_eq!(secondary.frames(), expected_frames);
        assert_eq!(combined.frames(), expected_frames);
        assert_eq!(primary.sample_rate, cfg.sample_rate);
        // The first event is at the origin, so the primary stem starts sounding at frame 0.
        let first = first_audible_frame(&primary).unwrap();
        let first_event = plan.primary().unwrap().events[0].time - ORIGIN;
        assert!((first as f64 / f64::from(cfg.sample_rate) - first_event).abs() < 1e-3);
        // The secondary voice enters 3 s after the origin.
        let first_secondary = first_audible_frame(&secondary).unwrap();
        assert!((first_secondary as f64 / f64::from(cfg.sample_rate) - 3.0).abs() < 1e-3);
        for ((c, p), s) in combined.data.iter().zip(&primary.data).zip(&secondary.data) {
            assert!((c - (p + s)).abs() < 5e-7);
        }
        // MIDI agrees with the stems.
        let notes = parse_midi(&std::fs::read(dir.join("Bridge_01_Primary.mid")).unwrap()).unwrap();
        assert_eq!(notes.len(), 20);
        assert!(notes[0].on_seconds.abs() < 1e-3);
        let manifest: BridgeManifest = read_json(&dir.join("bridge_manifest.json")).unwrap();
        assert_json_close(&manifest, &report.manifest);
        assert_eq!(manifest.files.len(), 16);
        assert_eq!(manifest.place_at_track_a_seconds, plan.config.timeline.a_transition_time(Some(100.0)));
        assert!(manifest.files.iter().any(|f| f.kind == "midi" && f.voice.as_deref() == Some("primary")));
        assert!(manifest.files.iter().any(|f| f.kind == "sample" && f.path == "strudel/samples/counter.wav"));
        assert!(report.midi_mode_explanation.contains("fixed_host_tempo"));
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let plan_back: TransitionPlan = read_json(&dir.join("plan.json")).unwrap();
        assert_json_close(&plan_back, &plan);
        assert_eq!(plan_back.voices[0].events.len(), 20);
        let readme = std::fs::read_to_string(dir.join("strudel/README.md")).unwrap();
        assert!(readme.contains("npx @strudel/sampler"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audition_origin_absolute_audio_and_warnings() {
        let plan = synthetic_plan();
        let cfg = ExportConfig {
            origin: ExportOrigin::AuditionStart,
            midi_mode: MidiTimingMode::AbsoluteAudio,
            include_audition_mix: true,
            strudel: false,
            bits: 16,
            sample_rate: 16_000,
            ..Default::default()
        };
        let mut bridge = synthetic_bridge(&plan, cfg.sample_rate);
        // One over-range sample just after the first event (8 s on the audition timeline).
        let hot = (8 * 16_000 + 1) * 2;
        bridge.primary.data[hot] = 1.7;
        bridge.combined.data[hot] = 1.7;
        let dir = temp_dir("bundle-abs");
        let report = export_bundle(&plan, &bridge, None, &[], &dir, &cfg, None).unwrap();
        let names: Vec<String> = report.manifest.files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(
            names,
            vec!["Bridge_01_Primary.wav", "Bridge_02_Counter.wav", "Bridge_Combined.wav", "plan.json", "bridge_manifest.json"]
        );
        assert!(!dir.join("Bridge_01_Primary.mid").exists());
        assert!(!dir.join("strudel").exists());
        let primary = read_wav(&dir.join("Bridge_01_Primary.wav")).unwrap();
        assert_eq!(primary.frames(), 32 * 16_000);
        let first = first_audible_frame(&primary).unwrap();
        assert!((first as f64 / 16_000.0 - ORIGIN).abs() < 1e-3);
        assert!(report.warnings.iter().any(|w| w.contains("clipped")));
        assert!(report.warnings.iter().any(|w| w.contains("absolute_audio")));
        assert!(report.warnings.iter().any(|w| w.contains("audition mix requested")));
        assert_eq!(report.manifest.warnings, report.warnings);
        assert!(report.midi_mode_explanation.contains("no MIDI files were written"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sample_rate_mismatch_and_bad_config_are_errors() {
        let plan = synthetic_plan();
        let cfg = ExportConfig { sample_rate: 8_000, strudel: false, ..Default::default() };
        let bridge = synthetic_bridge(&plan, 16_000);
        let dir = temp_dir("bundle-bad");
        let err = export_bundle(&plan, &bridge, None, &[], &dir, &cfg, None).unwrap_err();
        assert!(matches!(err, RbError::Export(_)), "{err:?}");
        let bad_bits = ExportConfig { bits: 12, ..cfg.clone() };
        let bridge = synthetic_bridge(&plan, 8_000);
        assert!(export_bundle(&plan, &bridge, None, &[], &dir, &bad_bits, None).is_err());
        // An absurd plan length is an error, not an allocation failure.
        let endless = TransitionPlan { total_duration: 1e15, ..synthetic_plan() };
        assert!(matches!(export_bundle(&endless, &bridge, None, &[], &dir, &cfg, None), Err(RbError::Export(_))));
        // A plan with no voices still exports (padded, silent) stems and warns.
        let empty_plan = TransitionPlan { total_duration: 2.0, transition_start: 1.0, ..Default::default() };
        let silent = RenderedBridge {
            sample_rate: 8_000,
            primary: AudioBuffer::silent(8_000, 2, 0),
            secondary: AudioBuffer::silent(8_000, 2, 0),
            combined: AudioBuffer::silent(8_000, 2, 0),
            ..Default::default()
        };
        let report = export_bundle(&empty_plan, &silent, None, &[], &dir, &cfg, None).unwrap();
        assert_eq!(read_wav(&dir.join("Bridge_Combined.wav")).unwrap().frames(), 8_000);
        assert!(report.warnings.iter().any(|w| w.contains("no Primary bridge voice")));
        assert!(report.warnings.iter().any(|w| w.contains("is silent")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
