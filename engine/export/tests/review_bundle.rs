//! Adversarial bundle checks: stems, default contents, warnings, edge plans.

use rb_export::rb_core::{
    AudioBuffer, ExportConfig, ExportOrigin, MidiTimingMode, NoteEvent, RenderedBridge, TransitionConfig,
    TransitionPlan, VoiceEvents, VoiceId,
};
use rb_export::{export_bundle, read_wav, BridgeManifest, ExportReport};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rb-export-review-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

const RATE: u32 = 48_000;

/// Primary hits at 8.0 s (the transition start) and 9.5 s, counter at 11.0 s.
fn plan() -> TransitionPlan {
    let hit = |voice, time, note| NoteEvent { voice, time, duration: 0.1, note, ..Default::default() };
    TransitionPlan {
        config: TransitionConfig::default(),
        voices: vec![
            VoiceEvents {
                voice: VoiceId::Primary,
                events: vec![hit(VoiceId::Primary, 8.0, 69), hit(VoiceId::Primary, 9.5, 69)],
                cycles: Vec::new(),
            },
            VoiceEvents { voice: VoiceId::Secondary, events: vec![hit(VoiceId::Secondary, 11.0, 42)], cycles: Vec::new() },
        ],
        total_duration: 12.0,
        transition_start: 8.0,
        ..Default::default()
    }
}

/// One-sample impulses of `amp` at each event, on the audition timeline.
fn impulses(voice: &VoiceEvents, seconds: f64, amp: f32) -> AudioBuffer {
    let mut buf = AudioBuffer::silent(RATE, 2, (seconds * f64::from(RATE)).round() as usize);
    for e in &voice.events {
        let f = (e.time * f64::from(RATE)).round() as usize;
        buf.data[f * 2] = amp;
        buf.data[f * 2 + 1] = -amp;
    }
    buf
}

fn bridge(plan: &TransitionPlan, amp_primary: f32, amp_secondary: f32) -> RenderedBridge {
    let primary = impulses(&plan.voices[0], plan.total_duration, amp_primary);
    let secondary = impulses(&plan.voices[1], plan.total_duration, amp_secondary);
    let mut combined = primary.clone();
    for (c, s) in combined.data.iter_mut().zip(&secondary.data) {
        *c += *s;
    }
    RenderedBridge { sample_rate: RATE, primary, secondary, combined, ..Default::default() }
}

fn names(report: &ExportReport) -> Vec<String> {
    report.manifest.files.iter().map(|f| f.path.clone()).collect()
}

fn nonzero_frames(buf: &AudioBuffer) -> Vec<usize> {
    (0..buf.frames()).filter(|&f| buf.sample(f, 0) != 0.0 || buf.sample(f, 1) != 0.0).collect()
}

fn wav_spec(path: &Path) -> hound::WavSpec {
    hound::WavReader::open(path).unwrap().spec()
}

#[test]
fn default_export_is_24_bit_48k_generated_material_only() {
    let plan = plan();
    let rendered = bridge(&plan, 0.25, 0.125);
    // An audition mix is handed over but the default config does not ask for it.
    let audition = AudioBuffer::silent(RATE, 2, rendered.combined.frames());
    let dir = temp_dir("default");
    let cfg = ExportConfig::default();
    let report = export_bundle(&plan, &rendered, Some(&audition), &[], &dir, &cfg, Some(60.0)).unwrap();
    assert!(!names(&report).iter().any(|n| n.to_lowercase().contains("audition")), "{:?}", names(&report));
    assert!(!dir.join("Audition_Mix.wav").exists());
    for stem in ["Bridge_01_Primary.wav", "Bridge_02_Counter.wav", "Bridge_Combined.wav"] {
        let spec = wav_spec(&dir.join(stem));
        assert_eq!((spec.sample_rate, spec.bits_per_sample, spec.channels), (48_000, 24, 2), "{stem}");
        assert_eq!(spec.sample_format, hound::SampleFormat::Int);
    }
    // Identical origin and length; leading silence kept sample-accurately.
    let primary = read_wav(&dir.join("Bridge_01_Primary.wav")).unwrap();
    let secondary = read_wav(&dir.join("Bridge_02_Counter.wav")).unwrap();
    let combined = read_wav(&dir.join("Bridge_Combined.wav")).unwrap();
    assert_eq!(primary.frames(), 4 * 48_000);
    assert_eq!(secondary.frames(), primary.frames());
    assert_eq!(combined.frames(), primary.frames());
    assert_eq!(nonzero_frames(&primary), vec![0, 72_000]);
    assert_eq!(nonzero_frames(&secondary), vec![144_000]);
    assert_eq!(nonzero_frames(&combined), vec![0, 72_000, 144_000]);
    // No normalisation: quiet stems stay exactly as quiet as rendered.
    assert!((primary.peak() - 0.25).abs() < 1e-6, "{}", primary.peak());
    assert!((secondary.peak() - 0.125).abs() < 1e-6, "{}", secondary.peak());
    assert_eq!(primary.sample(0, 1), -primary.sample(0, 0));
    for ((c, p), s) in combined.data.iter().zip(&primary.data).zip(&secondary.data) {
        assert!((c - (p + s)).abs() < 3e-7);
    }
    // Asking for the mix writes it under its own clearly separate name.
    let with_mix = ExportConfig { include_audition_mix: true, ..Default::default() };
    let report = export_bundle(&plan, &rendered, Some(&audition), &[], &dir, &with_mix, Some(60.0)).unwrap();
    assert!(names(&report).contains(&"Audition_Mix.wav".to_string()));
    let entry = report.manifest.files.iter().find(|f| f.path == "Audition_Mix.wav").unwrap();
    assert_eq!(entry.kind, "audition_mix");
    // A later default export into the same folder must not leave the old mix
    // looking like part of the export.
    let report = export_bundle(&plan, &rendered, Some(&audition), &[], &dir, &cfg, Some(60.0)).unwrap();
    assert!(!names(&report).contains(&"Audition_Mix.wav".to_string()));
    assert!(
        !dir.join("Audition_Mix.wav").exists() || report.warnings.iter().any(|w| w.contains("Audition_Mix.wav")),
        "a stale Audition_Mix.wav is left in a default export without a word: {:?}",
        report.warnings
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clipping_and_non_sum_are_reported_and_nothing_is_normalised() {
    let plan = plan();
    // Each voice is under full scale; an extra coincident hit makes the sum clip.
    let mut rendered = bridge(&plan, 0.75, 0.5);
    let f = 9 * RATE as usize * 2;
    rendered.primary.data[f] = 0.75;
    rendered.secondary.data[f] = 0.5;
    rendered.combined.data[f] = 1.25;
    let dir = temp_dir("clip");
    let report = export_bundle(&plan, &rendered, None, &[], &dir, &ExportConfig::default(), None).unwrap();
    let clip: Vec<&String> = report.warnings.iter().filter(|w| w.contains("clipped")).collect();
    assert_eq!(clip.len(), 1, "{:?}", report.warnings);
    assert!(clip[0].contains("Bridge_Combined.wav") && clip[0].contains("1 sample"), "{}", clip[0]);
    let combined = read_wav(&dir.join("Bridge_Combined.wav")).unwrap();
    assert!(combined.peak() > 0.999 && combined.peak() <= 1.0);
    assert!((read_wav(&dir.join("Bridge_01_Primary.wav")).unwrap().peak() - 0.75).abs() < 1e-6);
    // Float stems are not clamped, but an over-range peak is still called out as over full scale.
    let float = ExportConfig { bits: 32, ..Default::default() };
    let report = export_bundle(&plan, &rendered, None, &[], &dir, &float, None).unwrap();
    assert_eq!(read_wav(&dir.join("Bridge_Combined.wav")).unwrap().peak(), 1.25);
    assert!(
        report.warnings.iter().any(|w| w.contains("Bridge_Combined.wav") && w.contains("full scale")),
        "{:?}",
        report.warnings
    );
    // A combined buffer that is not the sum is reported.
    rendered.combined.scale(0.5);
    let report = export_bundle(&plan, &rendered, None, &[], &dir, &ExportConfig::default(), None).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("not the plain sum")), "{:?}", report.warnings);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_and_corrupt_plans_never_panic() {
    let dir = temp_dir("empty");
    let empty_buf = || AudioBuffer::silent(RATE, 2, 0);
    let silent = RenderedBridge { sample_rate: RATE, primary: empty_buf(), secondary: empty_buf(), combined: empty_buf(), ..Default::default() };
    // A completely empty plan: every file is still written, with warnings.
    for origin in [ExportOrigin::TransitionStart, ExportOrigin::AuditionStart] {
        for midi_mode in [
            MidiTimingMode::FixedHostTempo { bpm: None },
            MidiTimingMode::TempoMap { points: None },
            MidiTimingMode::TempoMap { points: Some(Vec::new()) },
            MidiTimingMode::AbsoluteAudio,
        ] {
            let cfg = ExportConfig { origin, midi_mode, ..Default::default() };
            let report = export_bundle(&TransitionPlan::default(), &silent, None, &[], &dir, &cfg, None).unwrap();
            assert!(!report.warnings.is_empty());
            assert_eq!(read_wav(&dir.join("Bridge_Combined.wav")).unwrap().frames(), 0);
        }
    }
    // Voices that exist but have no events.
    let mut quiet = plan();
    for v in &mut quiet.voices {
        v.events.clear();
    }
    let report = export_bundle(&quiet, &silent, None, &[], &dir, &ExportConfig::default(), None).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("has no events")), "{:?}", report.warnings);
    assert!(report.warnings.iter().any(|w| w.contains("is silent")), "{:?}", report.warnings);
    assert_eq!(read_wav(&dir.join("Bridge_01_Primary.wav")).unwrap().frames(), 4 * 48_000);
    let manifest: BridgeManifest = rb_export::read_json(&dir.join("bridge_manifest.json")).unwrap();
    assert_eq!(manifest.voices.len(), 2);
    assert_eq!(manifest.voices[0].first_event, None);
    // Degenerate buffers and plans are errors or exports, never panics.
    let zero_channels = AudioBuffer { sample_rate: RATE, channels: 0, data: vec![0.0; 7] };
    let odd = RenderedBridge {
        sample_rate: RATE,
        primary: zero_channels,
        secondary: AudioBuffer::from_mono(RATE, vec![0.5; 3]),
        combined: AudioBuffer { sample_rate: RATE, channels: 2, data: vec![0.1; 5] },
        ..Default::default()
    };
    let _ = export_bundle(&plan(), &odd, None, &[(String::new(), empty_buf())], &dir, &ExportConfig::default(), None);
    for (start, total) in [(-1.0, 4.0), (f64::NAN, 4.0), (1.0, f64::INFINITY), (1.0, -4.0), (1e12, 2e12)] {
        let bad = TransitionPlan { transition_start: start, total_duration: total, ..plan() };
        assert!(
            export_bundle(&bad, &silent, None, &[], &dir, &ExportConfig::default(), None).is_err(),
            "transition_start {start}, total_duration {total} must be rejected"
        );
    }
    let nan = RenderedBridge { primary: AudioBuffer::from_mono(RATE, vec![f32::NAN]), ..silent.clone() };
    assert!(export_bundle(&plan(), &nan, None, &[], &dir, &ExportConfig::default(), None).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_says_where_everything_goes_and_coarse_midi_is_flagged() {
    let plan = plan();
    let rendered = bridge(&plan, 0.25, 0.125);
    let dir = temp_dir("manifest");
    let report = export_bundle(&plan, &rendered, None, &[], &dir, &ExportConfig::default(), Some(60.0)).unwrap();
    let m: BridgeManifest = rb_export::read_json(&dir.join("bridge_manifest.json")).unwrap();
    // Track A is 60 s and the transition lasts 16 s: stems start at 44 s of
    // Track A and Track B launches 12 s later.
    assert_eq!(m.place_at_track_a_seconds, 44.0);
    assert_eq!(m.track_b_launch_offset_seconds, 12.0);
    assert_eq!((m.sample_rate, m.bits, m.midi_ppqn), (48_000, 24, 960));
    assert!(m.notes.iter().any(|n| n.contains("44.000 s of Track A") && n.contains("12.000 s")), "{:?}", m.notes);
    for mode in ["fixed_host_tempo", "tempo_map", "absolute_audio"] {
        assert!(m.midi_timing_explanation.contains(mode), "{mode} is not explained");
    }
    assert!(m.midi_timing_explanation.contains("This export used fixed_host_tempo at 120.000 BPM"));
    assert!(!report.warnings.iter().any(|w| w.contains("resolution")), "{:?}", report.warnings);
    // 96 PPQN at 120 BPM is 5.2 ms per tick: worth a warning.
    let coarse = ExportConfig { ppqn: 96, ..Default::default() };
    let report = export_bundle(&plan, &rendered, None, &[], &dir, &coarse, Some(60.0)).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("resolution")), "{:?}", report.warnings);
    // Two exports of the same plan are byte-identical.
    let other = temp_dir("manifest-again");
    export_bundle(&plan, &rendered, None, &[], &other, &coarse, Some(60.0)).unwrap();
    for f in &report.manifest.files {
        assert_eq!(std::fs::read(dir.join(&f.path)).unwrap(), std::fs::read(other.join(&f.path)).unwrap(), "{}", f.path);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn bundle_midi_files_preserve_every_note_in_both_timing_modes() {
    // A denser plan: arpeggiated primary with varied velocities and lengths,
    // percussion counter, all off any musical grid.
    let mut plan = plan();
    plan.total_duration = 32.0;
    plan.voices[0].events = (0..90)
        .map(|i| NoteEvent {
            voice: VoiceId::Primary,
            time: 8.0 + 0.1713 * f64::from(i) + 0.004 * f64::from(i % 3),
            duration: 0.04 + 0.01 * f64::from(i % 5),
            note: 57 + (i % 7) as u8,
            velocity: 30 + (i * 7 % 97) as u8,
            ..Default::default()
        })
        .collect();
    plan.voices[1].events = (0..40)
        .map(|i| NoteEvent {
            voice: VoiceId::Secondary,
            time: 11.0 + 0.3071 * f64::from(i),
            duration: 0.05,
            note: 42,
            velocity: 50 + (i % 60) as u8,
            ..Default::default()
        })
        .collect();
    let silent = AudioBuffer::silent(RATE, 2, 0);
    let rendered = RenderedBridge { sample_rate: RATE, primary: silent.clone(), secondary: silent.clone(), combined: silent, ..Default::default() };
    for midi_mode in [MidiTimingMode::FixedHostTempo { bpm: None }, MidiTimingMode::TempoMap { points: None }] {
        let dir = temp_dir("midi");
        let cfg = ExportConfig { midi_mode, strudel: false, ..Default::default() };
        export_bundle(&plan, &rendered, None, &[], &dir, &cfg, None).unwrap();
        let read = |name: &str| rb_export::parse_midi(&std::fs::read(dir.join(name)).unwrap()).unwrap();
        let combined = read("Bridge_Combined.mid");
        let files = [("Bridge_01_Primary.mid", 0usize, 1usize), ("Bridge_02_Counter.mid", 1, 2)];
        for (name, voice, track) in files {
            let events = &plan.voices[voice].events;
            let solo = read(name);
            let in_combined: Vec<_> = combined.iter().filter(|n| n.track == track).copied().collect();
            assert_eq!(solo.len(), events.len(), "{name}");
            assert_eq!(in_combined.len(), events.len(), "{name} in the combined file");
            for notes in [&solo, &in_combined] {
                for (e, n) in events.iter().zip(notes.iter()) {
                    assert_eq!((n.note, n.velocity), (e.note, e.velocity), "{name}");
                    assert!((n.on_seconds - (e.time - 8.0)).abs() < 1e-3, "{name}: on {} vs {}", n.on_seconds, e.time - 8.0);
                    let len = n.off_seconds - n.on_seconds;
                    assert!((len - e.duration).abs() < 1e-3, "{name}: length {len} vs {}", e.duration);
                }
            }
        }
        assert_eq!(combined.len(), 130);
        assert_eq!(midly::Smf::parse(&std::fs::read(dir.join("Bridge_Combined.mid")).unwrap()).unwrap().header.format, midly::Format::Parallel);
        assert_eq!(midly::Smf::parse(&std::fs::read(dir.join("Bridge_01_Primary.mid")).unwrap()).unwrap().header.format, midly::Format::SingleTrack);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_failing_export_writes_nothing() {
    let plan = plan();
    let rendered = bridge(&plan, 0.25, 0.125);
    let bad_ppqn = ExportConfig { ppqn: 0, ..Default::default() };
    let mut nan_plan = plan.clone();
    nan_plan.voices[1].events[0].time = f64::NAN;
    let slow = ExportConfig { midi_mode: MidiTimingMode::FixedHostTempo { bpm: Some(0.5) }, ..Default::default() };
    for (p, cfg) in [(&plan, &bad_ppqn), (&nan_plan, &ExportConfig::default()), (&plan, &slow)] {
        let dir = temp_dir("atomic");
        assert!(export_bundle(p, &rendered, None, &[], &dir, cfg, None).is_err());
        assert!(!dir.exists(), "a failed export left files behind in {}", dir.display());
    }
}
