use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rb-cli")).args(args).output().unwrap()
}

#[test]
fn known_demo_exports_and_verifies() {
    let dir = std::env::temp_dir().join(format!("rb_cli_known_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let out = run(&["demo", "--mode", "known", "--out", dir.to_str().unwrap()]);
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let export = dir.join("export");
    for f in ["Bridge_01_Primary.wav", "Bridge_02_Counter.wav", "Bridge_Combined.wav", "Bridge_01_Primary.mid", "Bridge_02_Counter.mid", "bridge_manifest.json", "plan.json", "strudel/bridge.strudel.js", "klang/Bridge_Sequence.k"] {
        assert!(export.join(f).is_file(), "missing {f}");
    }
    assert!(dir.join("sources/TrackA.wav").is_file());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("E(12,16)") && text.contains("E(8,16)"));
    assert!(run(&["verify", export.to_str().unwrap()]).status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn auto_demo_to_180_runs() {
    let dir = std::env::temp_dir().join(format!("rb_cli_auto_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let out = run(&["demo", "--mode", "auto", "--bpm-b", "180", "--out", dir.to_str().unwrap()]);
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_mode_fails_cleanly() {
    let out = run(&["demo", "--mode", "nope", "--out", "/nonexistent"]);
    assert!(!out.status.success());
}
