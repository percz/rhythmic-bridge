//! Rendering, exporting and verifying a plan.

use rb_core::{AudioBuffer, ExportConfig, MixMode, RbError, TransitionPlan};
use rb_export::{export_bundle, parse_midi, read_json, read_wav, write_wav, BridgeManifest};
use rb_synthesis::{audition_mix, render_one_shot, render_plan};
use std::path::Path;
use std::time::Instant;

pub const SR: u32 = 48_000;

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

pub fn timed<T>(label: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    println!("[time] {label}: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    r
}

fn peak_db(b: &AudioBuffer) -> f64 {
    20.0 * (b.peak().max(1e-9) as f64).log10()
}

/// Sources for the audition mix, already at `SR`.
pub struct Sources<'a> {
    pub a: Option<&'a AudioBuffer>,
    pub b: Option<&'a AudioBuffer>,
}

/// Render the plan, export everything into `dir`, then verify the export.
pub fn render_export_verify(plan: &TransitionPlan, src: &Sources, dir: &Path, include_audition: bool, all_mixes: bool, track_a_len: Option<f64>) -> Res<()> {
    let bridge = timed("render bridge", || render_plan(plan, SR));
    let shots = vec![
        ("primary".to_string(), render_one_shot(&plan.config.primary.instrument, plan.config.primary.pitch.base_note(), 110, SR)),
        ("counter".to_string(), render_one_shot(&plan.config.secondary.instrument, plan.config.secondary.pitch.base_note(), 110, SR)),
    ];
    let mix = if include_audition { Some(audition_mix(plan, &bridge, src.a, src.b, MixMode::Full, SR)?) } else { None };
    let cfg = ExportConfig { include_audition_mix: include_audition, ..ExportConfig::default() };
    let report = timed("export", || export_bundle(plan, &bridge, mix.as_ref(), &shots, dir, &cfg, track_a_len))?;
    if all_mixes {
        let mdir = dir.join("mixes");
        std::fs::create_dir_all(&mdir)?;
        for mode in MixMode::ALL {
            let m = audition_mix(plan, &bridge, src.a, src.b, mode, SR)?;
            write_wav(&m, &mdir.join(format!("mix_{}.wav", mode.name())), 24)?;
        }
        println!("wrote {} audition mixes to {}", MixMode::ALL.len(), mdir.display());
    }
    println!("\n== Levels ==");
    println!("primary stem   peak {:>7.2} dBFS", peak_db(&bridge.primary));
    println!("secondary stem peak {:>7.2} dBFS", peak_db(&bridge.secondary));
    println!("combined stem  peak {:>7.2} dBFS", peak_db(&bridge.combined));
    if let Some(m) = &mix {
        println!("audition mix   peak {:>7.2} dBFS (contains the source tracks)", peak_db(m));
    }
    println!("\n== Files ==");
    for f in &report.files {
        println!("{}", f.display());
    }
    for w in &report.warnings {
        println!("warning: {w}");
    }
    let ok = verify(dir)?;
    if !ok {
        return Err(Box::new(RbError::Export("verification failed".into())));
    }
    Ok(())
}

/// Check an export folder against its plan.json. Prints a report; returns
/// whether every check passed.
pub fn verify(dir: &Path) -> Res<bool> {
    println!("\n== Verify {} ==", dir.display());
    let plan: TransitionPlan = read_json(&dir.join("plan.json"))?;
    let manifest: BridgeManifest = read_json(&dir.join("bridge_manifest.json"))?;
    let origin = manifest.origin_timeline_seconds;
    let mut ok = true;
    let mut check = |name: &str, pass: bool, detail: String| {
        println!("{} {name}: {detail}", if pass { "PASS" } else { "FAIL" });
        ok &= pass;
    };
    let p = read_wav(&dir.join("Bridge_01_Primary.wav"))?;
    // Single bridge: bridge + two reference layers = Generated_Layer.wav.
    // Morph: primary + counter = Bridge_Combined.wav.
    let single = dir.join("Generated_Layer.wav").exists();
    let (parts, c, what) = if single {
        let mut parts = vec![read_wav(&dir.join("Reference_Outgoing.wav"))?, read_wav(&dir.join("Reference_Incoming.wav"))?];
        if dir.join("Bridge_02_Fill.wav").exists() {
            parts.push(read_wav(&dir.join("Bridge_02_Fill.wav"))?);
        }
        (parts, read_wav(&dir.join("Generated_Layer.wav"))?, "generated layer = outgoing + bridge + fill + incoming")
    } else {
        (vec![read_wav(&dir.join("Bridge_02_Counter.wav"))?], read_wav(&dir.join("Bridge_Combined.wav"))?, "combined = primary + counter")
    };
    let equal = parts.iter().all(|x| x.frames() == p.frames()) && c.frames() == p.frames();
    check("equal stem lengths", equal, format!("{} frames", p.frames()));
    let max_diff = (0..c.data.len())
        .map(|i| (c.data[i] - p.data.get(i).copied().unwrap_or(0.0) - parts.iter().map(|x| x.data.get(i).copied().unwrap_or(0.0)).sum::<f32>()).abs())
        .fold(0.0f32, f32::max);
    check(what, max_diff < 1e-4, format!("max difference {max_diff:.2e}"));
    let peak = parts.iter().fold(p.peak().max(c.peak()), |m, x| m.max(x.peak()));
    check("no clipping", peak < 1.0, format!("peak {:.3}", peak));
    check("format", p.sample_rate == manifest.sample_rate && p.channels == 2, format!("{} Hz, {} channels, {}-bit", p.sample_rate, p.channels, manifest.bits));
    // Leading silence: the first audible frame of the primary stem is its first event.
    if let Some(first) = plan.primary().and_then(|v| v.events.iter().find(|e| e.time >= origin)) {
        let frame = (0..p.frames()).find(|&f| p.sample(f, 0).abs() + p.sample(f, 1).abs() > 1e-4);
        let at = frame.map(|f| f as f64 / p.sample_rate as f64).unwrap_or(f64::NAN);
        let want = first.time - origin;
        check("leading silence", (at - want).abs() < 0.002, format!("first sound at {at:.4} s, first event at {want:.4} s"));
    }
    let absolute = manifest.midi_timing_mode == "absolute_audio";
    let midis: Vec<(&str, Option<&rb_core::VoiceEvents>)> = if single {
        vec![
            ("Bridge_01_Primary.mid", plan.primary()),
            ("Bridge_02_Fill.mid", plan.secondary()),
            ("Reference_Outgoing.mid", Some(&plan.source_a)),
            ("Reference_Incoming.mid", Some(&plan.source_b)),
        ]
    } else {
        vec![("Bridge_01_Primary.mid", plan.primary()), ("Bridge_02_Counter.mid", plan.secondary())]
    };
    for (file, voice) in midis {
        let path = dir.join(file);
        if absolute || !path.exists() {
            println!("skip {file}: {}", if absolute { "absolute-audio timing mode" } else { "not exported" });
            continue;
        }
        let notes = parse_midi(&std::fs::read(&path)?)?;
        let mut want: Vec<f64> = voice.map(|v| v.events.iter().filter(|e| e.time >= origin).map(|e| e.time - origin).collect()).unwrap_or_default();
        want.sort_by(f64::total_cmp);
        let mut got: Vec<f64> = notes.iter().map(|n| n.on_seconds).collect();
        got.sort_by(f64::total_cmp);
        let err = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        let pass = got.len() == want.len() && err < 0.001;
        check(&format!("{file} timing"), pass, format!("{} notes, max error {:.3} ms", got.len(), err * 1000.0));
    }
    println!("MIDI timing mode: {}", manifest.midi_timing_mode);
    println!("verification {}", if ok { "PASSED" } else { "FAILED" });
    Ok(ok)
}
