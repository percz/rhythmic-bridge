//! `rb-cli`: the standalone, Flutter-free driver of the Rhythmic Bridge engine.

mod pipeline;
mod report;

use clap::{Parser, Subcommand};
use pipeline::{render_export_verify, timed, verify, Res, Sources, SR};
use rb_analysis::{analyze_region, AnalysisParams};
use rb_core::{AnalysisResult, AudioBuffer, Candidate, Region, SourceRef, TrackId, TransitionConfig, TransitionPlan};
use rb_export::{read_json, write_json};
use rb_transition::{compose, generate_candidates, known_demo_analyses, relationships, CandidateOptions};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "rb-cli", version, about = "Rhythmic Bridge: generative transitions that match rhythmic structures, not tempos")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Generate the synthetic demo tracks, build a bridge, export and verify it.
    Demo {
        #[arg(long, default_value_t = 120.0)]
        bpm_a: f64,
        #[arg(long, default_value_t = 170.0)]
        bpm_b: f64,
        #[arg(long, default_value_t = 32.0)]
        seconds: f64,
        /// "known" (synthetic parameters) or "auto" (analyse the generated audio).
        #[arg(long, default_value = "known")]
        mode: String,
        /// Candidate to compose (1-based); 0 = the default configuration.
        #[arg(long, default_value_t = 0)]
        candidate: usize,
        /// Bridge algorithm: "single" (one continuous Euclidean rhythm, default) or "morph" (the earlier experimental mode).
        #[arg(long, default_value = "single")]
        algorithm: String,
        /// Single bridge: grid offset (steps added to the relationship's step count).
        #[arg(long)]
        grid_offset: Option<i32>,
        /// Single bridge: disable dynamic gating of the reference layers.
        #[arg(long)]
        no_gating: bool,
        /// Single bridge: notes per cycle. "reference" (Track B's reference rate, default),
        /// "between" (between the two tracks' beat rates) or a number of notes per minute.
        #[arg(long, default_value = "reference")]
        density: String,
        /// Single bridge: fill steps, "complement" (default), "every_step" or "every_other".
        #[arg(long, default_value = "complement")]
        fill: String,
        /// Single bridge: no hi-hat fill voice.
        #[arg(long)]
        no_fill: bool,
        /// Single bridge: play Track A's strongest notes, then Track B's (needs --mode auto for a pitch analysis).
        #[arg(long)]
        follow_notes: bool,
        /// Single bridge: move every note onto the nearest pulse of Track A or Track B.
        #[arg(long)]
        pick_tracks: bool,
        /// Line the bridge's cycle start up with the tracks' bar starts
        /// (moves Track B's launch and start point; see docs/SINGLE_BRIDGE.md).
        #[arg(long)]
        align_bars: bool,
        /// Morph: change the pattern one note at a time instead of a fresh
        /// Euclidean pattern per cycle (see docs/MATHS.md §4).
        #[arg(long)]
        smooth_pattern: bool,
        #[arg(long, default_value = "out/demo")]
        out: PathBuf,
        /// Also write every audition mix to export/mixes/.
        #[arg(long)]
        all_mixes: bool,
        /// Write the Flutter widget-test fixtures (config, plan, analyses, candidates) here.
        #[arg(long)]
        json_fixtures: Option<PathBuf>,
    },
    /// Analyse one audio file region and print its rhythmic components.
    Analyze {
        file: PathBuf,
        #[arg(long, default_value_t = 0.0)]
        start: f64,
        #[arg(long)]
        end: Option<f64>,
        #[arg(long)]
        json: Option<PathBuf>,
        #[arg(long)]
        bands: bool,
    },
    /// Build a bridge between two real audio files.
    Bridge {
        #[arg(long)]
        a: PathBuf,
        #[arg(long)]
        b: PathBuf,
        #[arg(long)]
        bpm_a: Option<f64>,
        #[arg(long)]
        bpm_b: Option<f64>,
        /// Seconds into Track A where the transition starts (default: its length minus the duration).
        #[arg(long)]
        a_transition: Option<f64>,
        /// Seconds into Track B that play when it launches.
        #[arg(long)]
        b_start: Option<f64>,
        #[arg(long)]
        duration: Option<f64>,
        #[arg(long, default_value_t = 1)]
        candidate: usize,
        /// TransitionConfig JSON merged over the defaults.
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long, default_value = "out/bridge")]
        out: PathBuf,
        /// Also write Audition_Mix.wav (contains the source recordings).
        #[arg(long)]
        audition: bool,
    },
    /// Re-render and export an existing plan.json as it is.
    Render {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Check an export folder (stems, MIDI timing, clipping) against its plan.json.
    Verify { dir: PathBuf },
    /// Print the strongest rhythmic frequencies of a rendered WAV region.
    Measure {
        file: PathBuf,
        #[arg(long, default_value_t = 0.0)]
        start: f64,
        #[arg(long)]
        end: Option<f64>,
    },
    /// List the demo BPM presets.
    Presets,
    /// Play a WAV through the default output device.
    Play {
        file: PathBuf,
        #[arg(long = "loop")]
        looped: bool,
    },
    /// Write the "Rhythmic Bridge Link" Max for Live device and its script
    /// (default: Live's User Library, Presets/Audio Effects/Max Audio Effect).
    LiveDevice {
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.cmd {
        Cmd::Demo { bpm_a, bpm_b, seconds, mode, candidate, algorithm, grid_offset, no_gating, density, fill, no_fill, follow_notes, pick_tracks, align_bars, smooth_pattern, out, all_mixes, json_fixtures } => {
            let mut cfg = match algorithm.as_str() {
                "single" => TransitionConfig::single_bridge_demo(bpm_a, bpm_b),
                "morph" => TransitionConfig::demo(bpm_a, bpm_b),
                other => {
                    eprintln!("error: --algorithm must be single or morph, got {other}");
                    std::process::exit(1);
                }
            };
            if let Some(g) = grid_offset {
                cfg.single.grid_offset = g;
            }
            if no_gating {
                cfg.single.gating.enabled = false;
            }
            match density.as_str() {
                "reference" => cfg.single.density = rb_core::BridgeDensity::Reference,
                "between" => cfg.single.density = rb_core::BridgeDensity::Between,
                other => match other.parse::<f64>() {
                    Ok(bpm) if bpm > 0.0 => {
                        cfg.single.density = rb_core::BridgeDensity::Target;
                        cfg.single.density_bpm = bpm;
                    }
                    _ => {
                        eprintln!("error: --density must be reference, between or notes per minute, got {other}");
                        std::process::exit(1);
                    }
                },
            }
            cfg.single.fill_mode = match fill.as_str() {
                "complement" => rb_core::FillMode::Complement,
                "every_step" => rb_core::FillMode::EveryStep,
                "every_other" => rb_core::FillMode::EveryOther,
                other => {
                    eprintln!("error: --fill must be complement, every_step or every_other, got {other}");
                    std::process::exit(1);
                }
            };
            cfg.single.follow_tracks = follow_notes;
            cfg.single.pick_from_tracks = pick_tracks;
            cfg.bars.align = align_bars;
            cfg.morph.smooth_pattern = smooth_pattern;
            if no_fill && algorithm == "single" {
                cfg.secondary.enabled = false;
            }
            demo(cfg, seconds, &mode, candidate, &out, all_mixes, json_fixtures.as_deref())
        }
        Cmd::Analyze { file, start, end, json, bands } => analyze(&file, start, end, json.as_deref(), bands),
        Cmd::Bridge { a, b, bpm_a, bpm_b, a_transition, b_start, duration, candidate, config, out, audition } => {
            bridge(&a, &b, bpm_a, bpm_b, a_transition, b_start, duration, candidate, config.as_deref(), &out, audition)
        }
        Cmd::Render { plan, out } => render(&plan, &out),
        Cmd::Verify { dir } => verify(&dir).and_then(|ok| if ok { Ok(()) } else { Err("verification failed".into()) }),
        Cmd::Measure { file, start, end } => measure(&file, start, end),
        Cmd::Presets => {
            for (a, b) in rb_synthesis::demo::DEMO_PRESETS {
                println!("{a:.0} → {b:.0} BPM");
            }
            Ok(())
        }
        Cmd::Play { file, looped } => play(&file, looped),
        Cmd::LiveDevice { out } => match out.or_else(rb_live::device::default_install_dir) {
            None => Err("no --out folder and no home folder".to_string().into()),
            Some(dir) => rb_live::device::install(&dir).map(|files| {
                for f in files {
                    println!("wrote {}", f.display());
                }
            }).map_err(Into::into),
        },
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn analyse(buf: &AudioBuffer, region: Region, track: TrackId) -> Res<AnalysisResult> {
    Ok(timed(&format!("analyse {}", track.label()), || analyze_region(buf, region, SourceRef::track(track), &AnalysisParams::default(), &|_| {}))?)
}

/// Pick candidate `n` (1-based), or the base config for 0 / no candidates.
fn choose(cands: &[Candidate], n: usize, base: &TransitionConfig) -> TransitionConfig {
    match n.checked_sub(1).and_then(|i| cands.get(i)) {
        Some(c) => {
            println!("\nUsing {}: {}", c.id, c.title);
            c.config.clone()
        }
        None => {
            println!("\nUsing the default configuration (no candidate selected)");
            base.clone()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn demo(mut cfg: TransitionConfig, seconds: f64, mode: &str, candidate: usize, out: &Path, all_mixes: bool, fixtures: Option<&Path>) -> Res<()> {
    let (bpm_a, bpm_b) = (cfg.bpm_a, cfg.bpm_b);
    let single = cfg.algorithm == rb_core::BridgeAlgorithm::SingleEuclidean;
    let (len_a, len_b) = if single { cfg.demo_track_lengths() } else { (seconds, seconds) };
    if mode != "known" && mode != "auto" {
        return Err(format!("--mode must be known or auto, got {mode}").into());
    }
    println!("Rhythmic Bridge demo: {bpm_a:.1} → {bpm_b:.1} BPM, {seconds:.0} s tracks, {mode} analysis");
    let (ta, tb) = timed("generate demo tracks", || {
        (rb_synthesis::demo::track_a(bpm_a, len_a, SR), rb_synthesis::demo::track_b(bpm_b, len_b, SR))
    });
    let sources = out.join("sources");
    std::fs::create_dir_all(&sources)?;
    rb_audio::save_wav(&ta, &sources.join("TrackA.wav"), 24)?;
    rb_audio::save_wav(&tb, &sources.join("TrackB.wav"), 24)?;
    let (la, lb) = (ta.duration_seconds(), tb.duration_seconds());
    let (a, b) = if mode == "known" {
        (known_demo_analyses(bpm_a, bpm_b, la).0, known_demo_analyses(bpm_a, bpm_b, lb).1)
    } else {
        // Real analysis of the generated audio; the known parameters are not used.
        let a = analyse(&ta, cfg.timeline.analysis_region_a(Some(la), cfg.bpm_a), TrackId::A)?;
        let b = analyse(&tb, cfg.timeline.analysis_region_b(Some(lb), cfg.bpm_b), TrackId::B)?;
        if let Some(x) = a.bpm_value() {
            cfg.bpm_a = x;
        }
        if let Some(x) = b.bpm_value() {
            cfg.bpm_b = x;
        }
        println!("using analysed BPMs {:.2} → {:.2} (demo was generated at {bpm_a:.1} → {bpm_b:.1})", cfg.bpm_a, cfg.bpm_b);
        (a, b)
    };
    report::analysis("Track A", &a);
    report::analysis("Track B", &b);
    report::relationships(&relationships(&a, &b, cfg.bpm_a, cfg.bpm_b));
    let cands = generate_candidates(&a, &b, &cfg, &CandidateOptions { track_lengths: (Some(la), Some(lb)), ..Default::default() });
    report::candidates(&cands);
    let chosen = choose(&cands, candidate, &cfg);
    let plan = timed("compose", || compose(&chosen, Some(&a), Some(&b), Some(la), Some(lb)))?;
    report::plan(&plan);
    if let Some(dir) = fixtures {
        write_fixtures(dir, &plan, &a, &b, &cands)?;
    }
    render_export_verify(&plan, &Sources { a: Some(&ta), b: Some(&tb) }, &out.join("export"), true, all_mixes, Some(la))
}

fn write_fixtures(dir: &Path, plan: &TransitionPlan, a: &AnalysisResult, b: &AnalysisResult, cands: &[Candidate]) -> Res<()> {
    std::fs::create_dir_all(dir)?;
    write_json(&dir.join("config.json"), &plan.config)?;
    write_json(&dir.join("plan.json"), plan)?;
    write_json(&dir.join("analysis_a.json"), a)?;
    write_json(&dir.join("analysis_b.json"), b)?;
    write_json(&dir.join("candidates.json"), &cands.to_vec())?;
    println!("wrote test fixtures to {}", dir.display());
    Ok(())
}

fn analyze(file: &Path, start: f64, end: Option<f64>, json: Option<&Path>, bands: bool) -> Res<()> {
    let buf = timed("load", || rb_audio::load_audio(file))?;
    println!("{}: {:.2} s, {} Hz, {} channels", file.display(), buf.duration_seconds(), buf.sample_rate, buf.channels);
    let region = Region::new(start, end.unwrap_or(start + 60.0)).clamp_to(buf.duration_seconds());
    let a = analyse(&buf, region, TrackId::A)?;
    report::analysis("File", &a);
    if bands {
        report::bands(&a);
    }
    if let Some(p) = json {
        write_json(p, &a)?;
        println!("wrote {}", p.display());
    }
    Ok(())
}

fn merge(base: &mut serde_json::Value, patch: serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                merge(b.entry(k).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, p) => *b = p,
    }
}

#[allow(clippy::too_many_arguments)]
fn bridge(
    a_path: &Path,
    b_path: &Path,
    bpm_a: Option<f64>,
    bpm_b: Option<f64>,
    a_transition: Option<f64>,
    b_start: Option<f64>,
    duration: Option<f64>,
    candidate: usize,
    config: Option<&Path>,
    out: &Path,
    audition: bool,
) -> Res<()> {
    let ta = timed("load Track A", || rb_audio::load_audio(a_path))?;
    let tb = timed("load Track B", || rb_audio::load_audio(b_path))?;
    for (name, t) in [("Track A", &ta), ("Track B", &tb)] {
        println!("{name}: {:.2} s, {} Hz, {} channels", t.duration_seconds(), t.sample_rate, t.channels);
    }
    let mut cfg = TransitionConfig::default();
    if let Some(p) = config {
        let mut v = serde_json::to_value(&cfg)?;
        merge(&mut v, serde_json::from_str(&std::fs::read_to_string(p)?)?);
        cfg = serde_json::from_value(v)?;
    }
    if let Some(d) = duration {
        cfg.timeline.duration = d;
    }
    if a_transition.is_some() {
        cfg.timeline.a_transition_time = a_transition;
    }
    if let Some(s) = b_start {
        cfg.timeline.b_start_time = s;
    }
    let (la, lb) = (ta.duration_seconds(), tb.duration_seconds());
    let a = analyse(&ta, cfg.timeline.analysis_region_a(Some(la), cfg.bpm_a), TrackId::A)?;
    let b = analyse(&tb, cfg.timeline.analysis_region_b(Some(lb), cfg.bpm_b), TrackId::B)?;
    cfg.bpm_a = bpm_a.or(a.bpm_value()).unwrap_or(cfg.bpm_a);
    cfg.bpm_b = bpm_b.or(b.bpm_value()).unwrap_or(cfg.bpm_b);
    println!("BPM A: estimate {:?}, using {:.2}; BPM B: estimate {:?}, using {:.2}", a.bpm_value(), cfg.bpm_a, b.bpm_value(), cfg.bpm_b);
    cfg.name = format!("{:.0} → {:.0} BPM bridge", cfg.bpm_a, cfg.bpm_b);
    report::analysis("Track A", &a);
    report::analysis("Track B", &b);
    report::relationships(&relationships(&a, &b, cfg.bpm_a, cfg.bpm_b));
    let cands = generate_candidates(&a, &b, &cfg, &CandidateOptions::default());
    report::candidates(&cands);
    let chosen = choose(&cands, candidate, &cfg);
    let plan = timed("compose", || compose(&chosen, Some(&a), Some(&b), Some(la), Some(lb)))?;
    report::plan(&plan);
    let (ra, rb) = if audition {
        println!("warning: Audition_Mix.wav contains the source recordings; do not share it");
        (Some(rb_audio::resample(&ta, SR)?), Some(rb_audio::resample(&tb, SR)?))
    } else {
        (None, None)
    };
    render_export_verify(&plan, &Sources { a: ra.as_ref(), b: rb.as_ref() }, out, audition, false, Some(la))
}

fn render(plan_path: &Path, out: &Path) -> Res<()> {
    let plan: TransitionPlan = read_json(plan_path)?;
    report::plan(&plan);
    render_export_verify(&plan, &Sources { a: None, b: None }, out, false, false, None)
}

fn measure(file: &Path, start: f64, end: Option<f64>) -> Res<()> {
    let buf = rb_audio::load_audio(file)?;
    let region = Region::new(start, end.unwrap_or(buf.duration_seconds())).clamp_to(buf.duration_seconds());
    let a = analyze_region(&buf, region, SourceRef::track(TrackId::A), &AnalysisParams::default(), &|_| {})?;
    println!("{} {:.2}–{:.2} s", file.display(), region.start, region.end);
    let mut comps: Vec<_> = a.components.iter().filter(|c| c.harmonic_of.is_none()).collect();
    comps.sort_by(|x, y| (y.strength * y.confidence).total_cmp(&(x.strength * x.confidence)));
    for c in comps.iter().take(6) {
        println!("{:>8.3} Hz  band {:<10} strength {:.2} confidence {:.2}", c.frequency_hz, c.band, c.strength, c.confidence);
    }
    if comps.is_empty() {
        println!("no confident periodicity");
    }
    Ok(())
}

fn play(file: &Path, looped: bool) -> Res<()> {
    let buf = std::sync::Arc::new(rb_audio::load_audio(file)?);
    let player = match rb_audio::Player::new() {
        Ok(p) => p,
        Err(_) => {
            println!("no audio device");
            return Ok(());
        }
    };
    player.load(buf.clone())?;
    if looped {
        player.set_loop(true, 0.0, buf.duration_seconds());
    }
    player.play();
    while player.is_playing() {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(())
}
