//! Drives the engine through the public C ABI, as the Flutter app does.

use rb_ffi::*;
use serde_json::{json, Value};
use std::ffi::{c_void, CStr, CString};

struct E(*mut c_void);

impl E {
    fn new() -> E {
        E(rb_engine_new())
    }
    fn raw(&self, s: &str) -> Value {
        let c = CString::new(s).unwrap();
        unsafe {
            let p = rb_engine_command(self.0, c.as_ptr());
            assert!(!p.is_null());
            let out = CStr::from_ptr(p).to_str().unwrap().to_string();
            rb_string_free(p);
            serde_json::from_str(&out).unwrap()
        }
    }
    fn cmd(&self, v: Value) -> Value {
        let r = self.raw(&v.to_string());
        assert_eq!(r["ok"], true, "{v} -> {r}");
        r["result"].clone()
    }
    fn fail(&self, v: Value) -> String {
        let r = self.raw(&v.to_string());
        assert_eq!(r["ok"], false, "{v} -> {r}");
        r["error"].as_str().unwrap().to_string()
    }
    fn job(&self, v: Value) -> Value {
        let r = self.cmd(v);
        let id = r["job"].as_u64().expect("job id");
        for _ in 0..600 {
            let st = self.cmd(json!({"cmd": "job_status", "job": id}));
            match st["state"].as_str().unwrap() {
                "done" => return st["result"].clone(),
                "error" => panic!("job failed: {st}"),
                _ => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        }
        panic!("job timed out");
    }
}

impl Drop for E {
    fn drop(&mut self) {
        unsafe { rb_engine_free(self.0) }
    }
}

#[test]
fn full_flow() {
    let e = E::new();
    let v = e.cmd(json!({"cmd": "version"}));
    assert_eq!(v["engine"], "rhythmic-bridge");
    assert_eq!(e.cmd(json!({"cmd": "demo_presets"})).as_array().unwrap().len(), 5);

    let d = e.cmd(json!({"cmd": "set_demo", "bpm_a": 120, "bpm_b": 170, "mode": "known"}));
    assert!((d["plan_summary"]["freq_a"].as_f64().unwrap() - 6.0).abs() < 1e-9);
    assert_eq!(d["track_a"]["is_demo"], true);
    for t in ["a", "b"] {
        assert!(!e.cmd(json!({"cmd": "analysis", "track": t}))["components"].as_array().unwrap().is_empty());
        assert!(e.cmd(json!({"cmd": "waveform", "track": t, "bins": 100})).as_array().unwrap().len() == 100);
    }
    assert!(!e.cmd(json!({"cmd": "relationships"})).as_array().unwrap().is_empty());
    let c = e.cmd(json!({"cmd": "generate_candidates"}));
    assert!(c.as_array().unwrap().len() >= 3);
    assert_eq!(e.cmd(json!({"cmd": "candidates"})).as_array().unwrap().len(), c.as_array().unwrap().len());
    let s = e.cmd(json!({"cmd": "select_candidate", "id": "cand_1"}));
    assert!((s["freq_a"].as_f64().unwrap() - 6.0).abs() < 1e-9);
    // The default single bridge: candidate 1 is the relationship itself, E(17,36).
    assert_eq!(s["primary"]["first_pattern"], "E(17,36)");
    let plan = e.cmd(json!({"cmd": "plan"}));
    assert_eq!(plan["single"]["base_steps"], 36);

    // Changing BPM B recalculates the relationship: 180 BPM eighths ÷ 2 = 3 Hz.
    let s = e.cmd(json!({"cmd": "set_demo", "bpm_a": 120, "bpm_b": 180, "mode": "known"}));
    assert!((s["plan_summary"]["freq_b"].as_f64().unwrap() - 3.0).abs() < 1e-9);
    let plan = e.cmd(json!({"cmd": "plan"}));
    assert_eq!((plan["single"]["pulses"].as_u64(), plan["single"]["base_steps"].as_u64()), (Some(1), Some(2)));
    let s = e.cmd(json!({"cmd": "set_config", "config": {"primary": {"gain_db": -3.0}}}));
    assert!(s["primary"]["events"].as_u64().unwrap() > 0);
    let before = e.cmd(json!({"cmd": "get_config"}));
    e.fail(json!({"cmd": "set_config", "config": {"timeline": {"morph_end": -1}}}));
    assert_eq!(e.cmd(json!({"cmd": "get_config"})), before);
    assert_eq!(before["primary"]["gain_db"], -3.0);

    let plan = e.cmd(json!({"cmd": "plan"}));
    assert!(!plan["voices"][0]["cycles"].as_array().unwrap().is_empty());
    for m in ["track_a", "track_b", "crossfade", "primary", "secondary", "bridge", "full", "track_a_bridge", "track_b_bridge"] {
        e.cmd(json!({"cmd": "render", "mix": m}));
    }
    let t = e.cmd(json!({"cmd": "transport"}));
    assert!((t["duration"].as_f64().unwrap() - 100.0).abs() < 2.0, "{t}");
    for c in [json!({"cmd": "seek", "seconds": 4.0}), json!({"cmd": "play"}), json!({"cmd": "pause"}), json!({"cmd": "stop"}), json!({"cmd": "set_gain", "db": -6}), json!({"cmd": "set_loop", "enabled": true, "start": 8, "end": 10})] {
        e.cmd(c);
    }
    e.cmd(json!({"cmd": "audition_component", "track": "a", "component_id": "a_synth", "mode": "click"}));
    e.cmd(json!({"cmd": "audition_component", "track": "b", "component_id": "b_hats", "mode": "filtered", "seconds": 4}));
    e.cmd(json!({"cmd": "stop_audition"}));

    // Export (job).
    let dir = std::env::temp_dir().join(format!("rb_ffi_export_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let r = e.job(json!({"cmd": "export", "dir": dir.to_str().unwrap()}));
    assert!(!r["files"].as_array().unwrap().is_empty());
    for f in ["Bridge_01_Primary.mid", "Bridge_01_Primary.wav", "Reference_Outgoing.wav", "Reference_Outgoing.mid", "Reference_Incoming.wav", "Reference_Incoming.mid", "Generated_Layer.wav", "bridge_manifest.json", "plan.json", "strudel/bridge.strudel.js", "klang/Bridge_Sequence.k"] {
        assert!(dir.join(f).is_file(), "missing {f}");
    }
    assert!(!dir.join("Audition_Mix.wav").exists());

    // A real file through load_track + analyze jobs.
    let wav = dir.join("source.wav");
    rb_audio::save_wav(&rb_synthesis::demo::track_a(120.0, 20.0, 44_100), &wav, 16).unwrap();
    let info = e.job(json!({"cmd": "load_track", "track": "a", "path": wav.to_str().unwrap()}));
    assert_eq!(info["is_demo"], false);
    assert_eq!(info["sample_rate"], 44_100);
    let a = e.job(json!({"cmd": "analyze", "track": "a"}));
    assert!(a["components"].as_u64().unwrap() > 0, "{a}");
    assert_eq!(e.cmd(json!({"cmd": "track_info", "track": "a"}))["loaded"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn auto_demo_analyses_the_audio() {
    let e = E::new();
    let d = e.cmd(json!({"cmd": "set_demo", "bpm_a": 120, "bpm_b": 170, "mode": "auto"}));
    let a = e.cmd(json!({"cmd": "analysis", "track": "a"}));
    assert_eq!(a["known_parameters"], false);
    assert!(!a["components"].as_array().unwrap().is_empty());
    println!("auto demo: BPM {} / {}, rhythm {} -> {} Hz", d["track_a"]["bpm"], d["track_b"]["bpm"], d["plan_summary"]["freq_a"], d["plan_summary"]["freq_b"]);
    assert!(d["plan_summary"]["primary"]["events"].as_u64().unwrap() > 0);
}

#[test]
fn errors_never_crash() {
    let e = E::new();
    assert!(e.raw("not json")["error"].as_str().unwrap().contains("invalid JSON"));
    e.fail(json!({"cmd": "frobnicate"}));
    e.fail(json!({}));
    e.fail(json!({"cmd": "plan"}));
    e.fail(json!({"cmd": "analysis", "track": "c"}));
    e.fail(json!({"cmd": "render", "mix": "full"}));
    e.fail(json!({"cmd": "relationships"}));
    e.fail(json!({"cmd": "set_demo", "mode": "maybe"}));
    unsafe {
        let n = std::ptr::null_mut();
        let p = rb_engine_command(n, std::ptr::null());
        assert!(!p.is_null());
        rb_string_free(p);
        rb_string_free(std::ptr::null_mut());
        assert_eq!(rb_transport_position(n), 0);
        assert_eq!(rb_transport_seconds(n), 0.0);
        assert_eq!(rb_transport_sample_rate(n), 0);
        assert_eq!(rb_transport_is_playing(n), 0);
        assert_eq!(rb_transport_duration(n), 0.0);
        rb_engine_free(n);
    }
}

#[test]
fn a_voice_entering_in_the_pre_roll_keeps_its_notes_in_the_export() {
    let e = E::new();
    e.cmd(json!({"cmd": "set_demo", "bpm_a": 120, "bpm_b": 170, "mode": "known"}));
    // The single-bridge pre-roll is 16 s: entrance −16 is audition time 0.
    e.cmd(json!({"cmd": "set_config", "config": {"primary": {"entrance": -16.0}}}));
    let plan = e.cmd(json!({"cmd": "plan"}));
    let first = plan["voices"][0]["events"][0]["time"].as_f64().unwrap();
    assert!(first < 0.6, "first primary event at {first}");
    let dir = std::env::temp_dir().join(format!("rb_ffi_preroll_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = e.job(json!({"cmd": "export", "dir": dir.to_str().unwrap()}));
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("bridge_manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["origin"], "audition_start");
    let notes = rb_export::parse_midi(&std::fs::read(dir.join("Bridge_01_Primary.mid")).unwrap()).unwrap();
    let events = plan["voices"][0]["events"].as_array().unwrap();
    assert_eq!(notes.len(), events.len(), "no notes dropped");
    assert!((notes[0].on_seconds - first).abs() < 0.001);
    let _ = std::fs::remove_dir_all(&dir);
}
