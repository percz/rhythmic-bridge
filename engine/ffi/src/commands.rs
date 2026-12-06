//! JSON command dispatch (see `ffi/README.md` for every request and response).

use crate::engine::{idx, Engine, TrackState};
use crate::jobs::Jobs;
use rb_analysis::{analyze_region, AnalysisParams};
use rb_core::{
    default_bands, AnalysisResult, ExportConfig, InstrumentSpec, MixMode, Region, SourceRef, TrackId, TransitionConfig, VoiceConfig, VoiceEvents, VoiceId,
    ENGINE_VERSION,
};
use rb_export::{export_bundle, strudel_code, StrudelOptions};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, MutexGuard};

pub type Shared = Arc<Mutex<Engine>>;
type Res = Result<Value, String>;

/// Outcome of a command: the result plus an optional top-level warning.
pub struct Reply {
    pub result: Res,
    pub warning: Option<String>,
}

fn lock(e: &Shared) -> MutexGuard<'_, Engine> {
    e.lock().unwrap_or_else(|p| p.into_inner())
}

fn s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn field<'a>(req: &'a Value, name: &str) -> Result<&'a Value, String> {
    req.get(name).ok_or_else(|| format!("missing field \"{name}\""))
}

fn num(req: &Value, name: &str) -> Result<f64, String> {
    field(req, name)?.as_f64().ok_or_else(|| format!("\"{name}\" must be a number"))
}

fn text<'a>(req: &'a Value, name: &str) -> Result<&'a str, String> {
    field(req, name)?.as_str().ok_or_else(|| format!("\"{name}\" must be a string"))
}

pub(crate) fn track(req: &Value) -> Result<TrackId, String> {
    match text(req, "track")? {
        "a" | "A" => Ok(TrackId::A),
        "b" | "B" => Ok(TrackId::B),
        other => Err(format!("track must be \"a\" or \"b\", got \"{other}\"")),
    }
}

fn region(req: &Value) -> Result<Option<Region>, String> {
    match req.get("region") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(v)) if v.len() == 2 => {
            let a = v[0].as_f64().ok_or("region must be [start, end]")?;
            let b = v[1].as_f64().ok_or("region must be [start, end]")?;
            Ok(Some(Region::new(a, b)))
        }
        _ => Err("region must be [start, end]".into()),
    }
}

/// Deep merge `patch` into `base`; objects merge recursively.
pub fn merge(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(b), Value::Object(p)) => {
            for (k, v) in p {
                merge(b.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (b, p) => *b = p.clone(),
    }
}

pub(crate) fn track_info(e: &Engine, t: TrackId) -> Value {
    match e.track(t) {
        None => json!({"loaded": false, "path": null, "label": null, "is_demo": false, "duration": 0.0, "sample_rate": 0, "channels": 0, "bpm": null, "analysis_region": null}),
        Some(ts) => {
            let r = ts.analysis.as_ref().map(|a| a.region).unwrap_or_else(|| e.default_region(t));
            json!({
                "loaded": true, "path": ts.path, "label": ts.label, "is_demo": ts.is_demo, "duration": ts.duration(),
                "sample_rate": ts.buffer.sample_rate, "channels": ts.buffer.channels,
                "bpm": ts.analysis.as_ref().and_then(|a| a.bpm_value()),
                "analysis_region": [r.start, r.end],
            })
        }
    }
}

fn cycle_summary(v: Option<&VoiceEvents>) -> Value {
    match v {
        None => json!({"events": 0, "cycles": 0, "first_pattern": null, "last_pattern": null}),
        Some(v) => json!({
            "events": v.events.len(), "cycles": v.cycles.len(),
            "first_pattern": v.cycles.first().map(|c| c.pattern.describe()),
            "last_pattern": v.cycles.last().map(|c| c.pattern.describe()),
        }),
    }
}

fn plan_summary(e: &Engine) -> Res {
    let p = e.plan.as_ref().ok_or("there is no plan yet")?;
    Ok(json!({
        "freq_a": p.freq_a, "freq_b": p.freq_b, "total_duration": p.total_duration, "transition_start": p.transition_start,
        "primary": cycle_summary(p.primary()), "secondary": cycle_summary(p.secondary()),
        "secondary_actual_ratio": p.secondary_actual_ratio, "markers": p.markers, "notes": p.notes,
        "nudges": rb_transition::plan_nudges(p),
    }))
}

/// MIDI output state: available ports, the open one, channel and lane notes.
fn midi_status(e: &Engine) -> Res {
    let ports = rb_midi::output_names().unwrap_or_default();
    Ok(json!({
        "ports": ports,
        "virtual_port": rb_midi::virtual_supported().then_some(rb_midi::VIRTUAL_PORT),
        "port": e.midi.as_ref().map(|m| m.port().to_string()),
        "channel": e.midi_channel,
        "notes": e.midi_notes,
    }))
}

/// Configure MIDI output: `port` (a name, or null to close), optional
/// `channel` (1..16) and `notes` (one per lane).
fn set_midi(shared: &Shared, req: &Value) -> Res {
    let mut e = lock(shared);
    if let Some(c) = req.get("channel") {
        let c = c.as_u64().filter(|c| (1..=16).contains(c)).ok_or("\"channel\" must be 1..16")?;
        e.midi_channel = c as u8;
    }
    if let Some(n) = req.get("notes") {
        let list = n.as_array().ok_or("\"notes\" must be a list")?;
        if list.len() != rb_transition::LANE_COUNT {
            return Err(format!("\"notes\" must have {} entries", rb_transition::LANE_COUNT));
        }
        for (i, v) in list.iter().enumerate() {
            e.midi_notes[i] = v.as_u64().filter(|x| *x <= 127).ok_or("MIDI notes must be 0..127")? as u8;
        }
    }
    if let Some(p) = req.get("port") {
        match p.as_str() {
            None => e.midi = None,
            Some(name) => {
                if e.midi.as_ref().map(|m| m.port()) != Some(name) {
                    // Close the old port first (it releases its notes).
                    e.midi = None;
                    let clock = e.player.as_ref().map(|p| p.clock()).ok_or("no audio device: MIDI follows the audio transport")?;
                    let schedule = e.midi_schedule();
                    e.midi = Some(rb_midi::MidiOut::start(name, clock, schedule).map_err(s)?);
                }
            }
        }
    }
    e.refresh_midi();
    midi_status(&e)
}

/// Adopt an analysis result: store it, follow its BPM unless the user set one.
pub(crate) fn adopt_analysis(e: &mut Engine, t: TrackId, a: AnalysisResult) {
    if !e.bpm_user_set[idx(t)] {
        if let Some(b) = a.bpm_value().filter(|b| b.is_finite() && *b > 0.0) {
            match t {
                TrackId::A => e.config.bpm_a = b,
                TrackId::B => e.config.bpm_b = b,
            }
        }
    }
    // Selections that name components of a previous analysis no longer apply.
    for v in [&mut e.config.primary, &mut e.config.secondary] {
        let sel = match t {
            TrackId::A => &mut v.source.component_a,
            TrackId::B => &mut v.source.component_b,
        };
        if sel.as_deref().is_some_and(|id| a.component(id).is_none()) {
            *sel = None;
        }
    }
    if let Some(ts) = e.tracks[idx(t)].as_mut() {
        ts.analysis = Some(a);
    }
    e.candidates.clear();
}

fn analysis_summary(a: &AnalysisResult) -> Value {
    json!({"bpm": a.bpm_value(), "components": a.components.len(), "insufficient_rhythm": a.insufficient_rhythm, "messages": a.messages})
}

fn set_demo(shared: &Shared, req: &Value) -> Res {
    let mut e = lock(shared);
    let bpm_a = req.get("bpm_a").and_then(Value::as_f64).unwrap_or(e.demo.bpm_a);
    let bpm_b = req.get("bpm_b").and_then(Value::as_f64).unwrap_or(e.demo.bpm_b);
    let seconds = req.get("seconds").and_then(Value::as_f64).unwrap_or(e.demo.seconds).clamp(8.0, 300.0);
    let mode = req.get("mode").and_then(Value::as_str).unwrap_or(&e.demo.mode).to_string();
    if mode != "known" && mode != "auto" {
        return Err(format!("mode must be \"known\" or \"auto\", got \"{mode}\""));
    }
    if !(bpm_a > 0.0 && bpm_b > 0.0) {
        return Err("bpm_a and bpm_b must be positive".into());
    }
    let rate = e.render_rate;
    // An untouched single-bridge arrangement is rebuilt for the new tempo
    // (its cycles are bars of Track A); an edited one keeps the artist's timing.
    let single = e.config.algorithm == rb_core::BridgeAlgorithm::SingleEuclidean;
    if single && e.config == TransitionConfig::single_bridge_demo(e.config.bpm_a, e.config.bpm_b) {
        e.config = TransitionConfig::single_bridge_demo(bpm_a, bpm_b);
    }
    e.config.bpm_a = bpm_a;
    e.config.bpm_b = bpm_b;
    e.config.name = format!("{bpm_a:.0} → {bpm_b:.0} BPM bridge");
    // Single bridge: tracks as long as the arrangement needs; morph: `seconds` each.
    let (la, lb) = if single { e.config.demo_track_lengths() } else { (seconds, seconds) };
    e.demo = crate::engine::DemoState { bpm_a, bpm_b, seconds, mode: mode.clone() };
    let ta = rb_synthesis::demo::track_a(bpm_a, la, rate);
    let tb = rb_synthesis::demo::track_b(bpm_b, lb, rate);
    e.tracks = [Some(TrackState::new(ta, None, true)), Some(TrackState::new(tb, None, true))];
    e.bpm_user_set = [false, false];
    e.candidates.clear();
    e.selected_candidate = None;
    if mode == "known" {
        let a = rb_transition::known_demo_analyses(bpm_a, bpm_b, la).0;
        let b = rb_transition::known_demo_analyses(bpm_a, bpm_b, lb).1;
        e.tracks[0].as_mut().expect("set").analysis = Some(a);
        e.tracks[1].as_mut().expect("set").analysis = Some(b);
    } else {
        for t in [TrackId::A, TrackId::B] {
            let region = e.default_region(t);
            let buf = e.track(t).expect("set").buffer.clone();
            // Real analysis of the generated audio; the known parameters are not passed.
            let a = analyze_region(&buf, region, SourceRef::track(t), &AnalysisParams::default(), &|_| {}).map_err(s)?;
            adopt_analysis(&mut e, t, a);
        }
    }
    e.recompose().map_err(s)?;
    Ok(json!({"track_a": track_info(&e, TrackId::A), "track_b": track_info(&e, TrackId::B), "analysis_mode": mode, "plan_summary": plan_summary(&e)?}))
}

fn load_track(shared: &Shared, jobs: &Arc<Jobs>, req: &Value) -> Res {
    let t = track(req)?;
    let path = text(req, "path")?.to_string();
    let shared = Arc::clone(shared);
    let id = jobs.spawn(move |p| {
        p.set(0.1);
        let buf = rb_audio::load_audio(std::path::Path::new(&path)).map_err(s)?;
        let mut e = lock(&shared);
        e.tracks[idx(t)] = Some(TrackState::new(buf, Some(path), false));
        e.bpm_user_set[idx(t)] = false;
        e.candidates.clear();
        e.plan = None;
        e.bridge = None;
        Ok(track_info(&e, t))
    });
    Ok(json!({"job": id}))
}

fn analyze(shared: &Shared, jobs: &Arc<Jobs>, req: &Value) -> Res {
    let t = track(req)?;
    let explicit = region(req)?;
    let mut e = lock(shared);
    let ts = e.track(t).ok_or("load the track first")?;
    let mode = req.get("mode").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| if ts.is_demo { e.demo.mode.clone() } else { "auto".into() });
    if let Some(r) = explicit {
        match t {
            TrackId::A => e.config.timeline.analysis_region_a = Some(r),
            TrackId::B => e.config.timeline.analysis_region_b = Some(r),
        }
    }
    if mode == "known" && e.track(t).is_some_and(|x| x.is_demo) {
        let len = e.track_len(t).unwrap_or(e.demo.seconds);
        let (a, b) = rb_transition::known_demo_analyses(e.demo.bpm_a, e.demo.bpm_b, len);
        let r = if t == TrackId::A { a } else { b };
        let summary = analysis_summary(&r);
        adopt_analysis(&mut e, t, r);
        let _ = e.recompose();
        return Ok(summary);
    }
    let buf = e.track(t).expect("checked").buffer.clone();
    let reg = e.default_region(t);
    drop(e);
    let shared = Arc::clone(shared);
    let id = jobs.spawn(move |p| {
        let a = analyze_region(&buf, reg, SourceRef::track(t), &AnalysisParams::default(), &|x| p.set(x * 0.9)).map_err(s)?;
        let summary = analysis_summary(&a);
        let mut e = lock(&shared);
        adopt_analysis(&mut e, t, a);
        if e.track(TrackId::A).is_some() && e.track(TrackId::B).is_some() {
            e.recompose().map_err(s)?;
        }
        Ok(summary)
    });
    Ok(json!({"job": id}))
}

fn set_config(shared: &Shared, req: &Value) -> Res {
    let patch = field(req, "config")?;
    if !patch.is_object() {
        return Err("config must be an object".into());
    }
    let mut e = lock(shared);
    let old = e.config.clone();
    let mut v = serde_json::to_value(&old).map_err(s)?;
    merge(&mut v, patch);
    let mut cfg: TransitionConfig = serde_json::from_value(v).map_err(|x| format!("invalid config: {x}"))?;
    cfg.normalize();
    cfg.validate().map_err(s)?;
    if patch.get("bpm_a").is_some() {
        e.bpm_user_set[0] = true;
    }
    if patch.get("bpm_b").is_some() {
        e.bpm_user_set[1] = true;
    }
    e.config = cfg;
    e.selected_candidate = None;
    if let Err(x) = e.recompose() {
        e.config = old;
        let _ = e.recompose();
        return Err(x.to_string());
    }
    plan_summary(&e)
}

fn audition_component(shared: &Shared, req: &Value) -> Res {
    let t = track(req)?;
    let id = text(req, "component_id")?;
    let mode = req.get("mode").and_then(Value::as_str).unwrap_or("click");
    let seconds = req.get("seconds").and_then(Value::as_f64).unwrap_or(8.0).clamp(1.0, 60.0);
    let mut e = lock(shared);
    let rate = e.render_rate;
    let a = e.analysis(t).ok_or("analyse the track first")?;
    let comp = a.component(id).ok_or_else(|| format!("component \"{id}\" not found"))?.clone();
    let region = a.region;
    let buf = match mode {
        "click" => {
            let times = comp.pulse_times(0.0, (0.0, seconds));
            let voice = if t == TrackId::A { VoiceId::SourceA } else { VoiceId::SourceB };
            let events = VoiceEvents { voice, events: rb_sequencer::component_click_events(&times, (0.0, seconds), voice, 76, 110), cycles: vec![] };
            let cfg = VoiceConfig { instrument: InstrumentSpec::click(), gain_db: -3.0, pan: 0.0, ..VoiceConfig::primary_default() };
            rb_synthesis::render_voice(&events, &cfg, rate, seconds)
        }
        "filtered" => {
            let src = e.track(t).ok_or("track not loaded")?.buffer.clone();
            let band = default_bands().into_iter().find(|b| b.id == comp.band);
            let (lo, hi) = band.map(|b| (b.low_hz, b.high_hz)).unwrap_or((20.0, 20_000.0));
            let clip = rb_audio::slice(&src, region.start, (region.start + seconds).min(region.end.max(region.start + 1.0)));
            let f = rb_audio::band_filter(&clip, lo, hi);
            if f.sample_rate == rate { f } else { rb_audio::resample(&f, rate).map_err(s)? }
        }
        other => return Err(format!("mode must be \"click\" or \"filtered\", got \"{other}\"")),
    };
    let d = e.load_preview(buf).map_err(s)?;
    Ok(json!({"duration": d, "mode": mode}))
}

fn export(shared: &Shared, jobs: &Arc<Jobs>, req: &Value) -> Res {
    let dir = std::path::PathBuf::from(text(req, "dir")?);
    let mut cfg_v = serde_json::to_value(ExportConfig::default()).map_err(s)?;
    if let Some(p) = req.get("config").filter(|v| v.is_object()) {
        merge(&mut cfg_v, p);
    }
    let mut cfg: ExportConfig = serde_json::from_value(cfg_v).map_err(|x| format!("invalid export config: {x}"))?;
    if let Some(b) = req.get("include_audition_mix").and_then(Value::as_bool) {
        cfg.include_audition_mix = b;
    }
    let e = lock(shared);
    let plan = e.plan.clone().ok_or("there is no plan to export yet")?;
    let ta = e.track(TrackId::A).map(|t| t.buffer.clone());
    let tb = e.track(TrackId::B).map(|t| t.buffer.clone());
    let la = e.track_len(TrackId::A);
    drop(e);
    let id = jobs.spawn(move |p| {
        let rate = cfg.sample_rate;
        let bridge = rb_synthesis::render_plan(&plan, rate);
        p.set(0.4);
        let shots = vec![
            ("primary".to_string(), rb_synthesis::render_one_shot(&plan.config.primary.instrument, plan.config.primary.pitch.base_note(), 110, rate)),
            ("counter".to_string(), rb_synthesis::render_one_shot(&plan.config.secondary.instrument, plan.config.secondary.pitch.base_note(), 110, rate)),
        ];
        let mix = if cfg.include_audition_mix {
            let rs = |b: Option<Arc<rb_core::AudioBuffer>>| -> Result<Option<rb_core::AudioBuffer>, String> {
                b.map(|b| if b.sample_rate == rate { Ok((*b).clone()) } else { rb_audio::resample(&b, rate).map_err(s) }).transpose()
            };
            let (a, b) = (rs(ta)?, rs(tb)?);
            Some(rb_synthesis::audition_mix(&plan, &bridge, a.as_ref(), b.as_ref(), MixMode::Full, rate).map_err(s)?)
        } else {
            None
        };
        p.set(0.7);
        let report = export_bundle(&plan, &bridge, mix.as_ref(), &shots, &dir, &cfg, la).map_err(s)?;
        Ok(json!({
            "files": report.files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
            "warnings": report.warnings,
            "manifest_path": dir.join("bridge_manifest.json").display().to_string(),
            "midi_mode_explanation": report.midi_mode_explanation,
        }))
    });
    Ok(json!({"job": id}))
}

fn export_strudel(shared: &Shared, req: &Value) -> Res {
    let dir = std::path::PathBuf::from(text(req, "dir")?);
    let e = lock(shared);
    let plan = e.plan.as_ref().ok_or("there is no plan yet")?;
    std::fs::create_dir_all(&dir).map_err(s)?;
    let synth = dir.join("bridge.strudel.js");
    let samples = dir.join("bridge_samples.strudel.js");
    std::fs::write(&synth, strudel_code(plan, &StrudelOptions::default())).map_err(s)?;
    std::fs::write(&samples, strudel_code(plan, &StrudelOptions { use_samples: true, ..Default::default() })).map_err(s)?;
    Ok(json!({"files": [synth.display().to_string(), samples.display().to_string()]}))
}

/// Execute one command.
pub fn dispatch(shared: &Shared, jobs: &Arc<Jobs>, req: &Value) -> Reply {
    let mut warning = None;
    let cmd = req.get("cmd").and_then(Value::as_str).unwrap_or("");
    let mut transport = |f: &dyn Fn(&rb_audio::Player)| -> Res {
        let e = lock(shared);
        match &e.player {
            Some(p) => f(p),
            None => warning = Some("no audio device".to_string()),
        }
        Ok(json!({}))
    };
    let result: Res = match cmd {
        "version" => {
            let e = lock(shared);
            Ok(json!({"version": ENGINE_VERSION, "engine": "rhythmic-bridge", "audio_device": e.player.is_some(), "sample_rate": e.render_rate}))
        }
        "job_status" => {
            let id = req.get("job").and_then(Value::as_u64).unwrap_or(0) as u32;
            jobs.status(id).ok_or_else(|| format!("unknown job {id}"))
        }
        "demo_presets" => Ok(Value::Array(
            rb_synthesis::demo::DEMO_PRESETS.iter().map(|(a, b)| json!({"bpm_a": a, "bpm_b": b, "label": format!("{a:.0} → {b:.0} BPM")})).collect(),
        )),
        "set_demo" => set_demo(shared, req),
        "load_track" => load_track(shared, jobs, req),
        "track_info" => track(req).map(|t| track_info(&lock(shared), t)),
        "waveform" => track(req).and_then(|t| {
            let bins = req.get("bins").and_then(Value::as_u64).unwrap_or(600).min(10_000) as usize;
            let e = lock(shared);
            let ts = e.track(t).ok_or("track not loaded")?;
            Ok(json!(rb_audio::overview(&ts.buffer, bins)))
        }),
        "analyze" => analyze(shared, jobs, req),
        "analysis" => track(req).and_then(|t| lock(shared).analysis(t).map(|a| json!(a)).ok_or_else(|| "track not analysed yet".into())),
        "components" => track(req).and_then(|t| lock(shared).analysis(t).map(|a| json!(a.components)).ok_or_else(|| "track not analysed yet".into())),
        "relationships" => {
            let e = lock(shared);
            match (e.analysis(TrackId::A), e.analysis(TrackId::B)) {
                (Some(a), Some(b)) => Ok(json!(rb_transition::relationships(a, b, e.config.bpm_a, e.config.bpm_b))),
                _ => Err("analyse both tracks first".into()),
            }
        }
        "generate_candidates" => {
            let mut e = lock(shared);
            let max = req.get("max").and_then(Value::as_u64).unwrap_or(5) as usize;
            let c = match (e.analysis(TrackId::A), e.analysis(TrackId::B)) {
                (Some(a), Some(b)) => Ok(rb_transition::generate_candidates(a, b, &e.config, &rb_transition::CandidateOptions { max_candidates: max, track_lengths: (e.track_len(TrackId::A), e.track_len(TrackId::B)), ..Default::default() })),
                _ => Err("analyse both tracks first".to_string()),
            };
            c.map(|c| {
                e.candidates = c;
                json!(e.candidates)
            })
        }
        "candidates" => Ok(json!(lock(shared).candidates)),
        "select_candidate" => text(req, "id").map(str::to_string).and_then(|id| {
            let mut e = lock(shared);
            let c = e.candidates.iter().find(|c| c.id == id).ok_or_else(|| format!("unknown candidate \"{id}\""))?.config.clone();
            e.config = c;
            e.selected_candidate = Some(id);
            e.recompose().map_err(s)?;
            plan_summary(&e)
        }),
        "get_config" => Ok(json!(lock(shared).config)),
        "set_config" => set_config(shared, req),
        "plan" => lock(shared).plan.as_ref().map(|p| json!(p)).ok_or_else(|| "there is no plan yet".into()),
        "plan_summary" => plan_summary(&lock(shared)),
        "lanes" => lock(shared).plan.as_ref().map(|p| json!(rb_transition::led_lanes(p))).ok_or_else(|| "there is no plan yet".into()),
        "midi_status" => midi_status(&lock(shared)),
        "set_midi" => set_midi(shared, req),
        "render" | "set_mix" => text(req, "mix").and_then(|m| {
            let mode = MixMode::from_name(m).ok_or_else(|| format!("unknown mix \"{m}\""))?;
            let mut e = lock(shared);
            e.mix_mode = mode;
            e.load_mix().map_err(s)?;
            let d = e.player.as_ref().map(|p| p.duration_seconds()).or(e.plan.as_ref().map(|p| p.total_duration));
            Ok(json!({"duration": d, "mix": m}))
        }),
        "play" => transport(&|p| p.play()),
        "pause" => transport(&|p| p.pause()),
        "stop" => transport(&|p| p.stop()),
        "seek" => match num(req, "seconds") {
            Ok(sec) => transport(&|p| p.seek(sec)),
            Err(x) => Err(x),
        },
        "set_gain" => match num(req, "db") {
            Ok(db) => transport(&|p| p.set_gain_db(db)),
            Err(x) => Err(x),
        },
        "set_loop" => {
            let en = req.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            let st = req.get("start").and_then(Value::as_f64).unwrap_or(0.0);
            let en_t = req.get("end").and_then(Value::as_f64).unwrap_or(0.0);
            lock(shared).loop_state = (en, st, en_t);
            transport(&|p| p.set_loop(en, st, en_t))
        }
        "transport" => {
            let e = lock(shared);
            let (en, st, et) = e.loop_state;
            let (pos, playing, dur) = e.player.as_ref().map(|p| (p.position_seconds(), p.is_playing(), p.duration_seconds())).unwrap_or((
                0.0,
                false,
                e.plan.as_ref().map(|p| p.total_duration).unwrap_or(0.0),
            ));
            Ok(json!({"position": pos, "playing": playing, "duration": dur, "sample_rate": e.render_rate, "loop": {"enabled": en, "start": st, "end": et}, "mix": e.mix_mode.name()}))
        }
        "audition_component" => audition_component(shared, req),
        "stop_audition" => {
            let mut e = lock(shared);
            e.loop_state = (false, 0.0, 0.0);
            e.load_mix().map(|_| json!({})).map_err(s)
        }
        "live_start" => crate::live::start(shared, req),
        "live_stop" => crate::live::stop(shared),
        "live_status" => Ok(crate::live::status(&lock(shared))),
        "live_fire" => crate::live::fire(shared, req),
        "live_stop_track" => crate::live::stop_track(shared, req),
        "live_rescan" => crate::live::rescan(shared),
        "live_install_device" => crate::live::install_device(req),
        "audio_inputs" => crate::live::audio_inputs(),
        "capture_open" => crate::live::capture_open(shared, req),
        "capture_close" => crate::live::capture_close(shared),
        "sample_start" => crate::live::sample_start(shared, req),
        "sample_cancel" => crate::live::sample_cancel(shared),
        "sample_finish" => crate::live::sample_finish(shared, jobs, req),
        "live_record" => crate::live::record(shared, req),
        "live_record_stop" => crate::live::record_stop(shared),
        "live_record_cancel" => crate::live::record_cancel(shared),
        "live_record_finish" => crate::live::record_finish(shared, jobs),
        "export" => export(shared, jobs, req),
        "export_strudel" => export_strudel(shared, req),
        "clean_caches" => {
            let dir = std::env::temp_dir().join("rhythmic_bridge");
            let removed = if dir.exists() { std::fs::remove_dir_all(&dir).map(|_| vec![dir.display().to_string()]).map_err(s) } else { Ok(vec![]) };
            removed.map(|r| json!(r))
        }
        "" => Err("missing \"cmd\"".into()),
        other => Err(format!("unknown command \"{other}\"")),
    };
    Reply { result, warning }
}
