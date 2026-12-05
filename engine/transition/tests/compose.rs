#![allow(clippy::field_reassign_with_default)]
use rb_core::{CounterConfig, Ratio, TransitionConfig};
use rb_sequencer::check_continuity;
use rb_transition::{compose, known_demo_analyses};

const FB: f64 = 170.0 / 30.0;

fn demo(bpm_b: f64) -> rb_core::TransitionPlan {
    let (a, b) = known_demo_analyses(120.0, bpm_b, 32.0);
    let mut cfg = TransitionConfig::default();
    cfg.bpm_b = bpm_b;
    compose(&cfg, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap()
}

#[test]
fn demo_120_to_170() {
    let plan = demo(170.0);
    assert!((plan.freq_a - 6.0).abs() < 1e-9);
    assert!((plan.freq_b - FB).abs() < 1e-3);
    let p = plan.primary().unwrap();
    let s = plan.secondary().unwrap();
    assert_eq!(p.cycles[0].start, 8.0);
    assert_eq!((p.cycles[0].pulses, p.cycles[0].steps), (12, 16));
    let last = p.cycles.last().unwrap();
    assert_eq!((last.pulses, last.steps), (8, 16));
    check_continuity(p).unwrap();
    check_continuity(s).unwrap();
    assert!((plan.secondary_actual_ratio.unwrap() - 2.0 / 3.0).abs() < 1e-9);
    assert!(plan.markers.iter().any(|m| m.label == "Track B launch" && (m.time - 20.0).abs() < 1e-9));
    assert!((plan.morph_table.first().unwrap().time).abs() < 1e-12);
    assert!((plan.morph_table.last().unwrap().time - 32.0).abs() < 1e-9);
    assert!(plan.morph_table.windows(2).all(|w| w[1].phase > w[0].phase));
    let nudges: Vec<&String> = plan.notes.iter().filter(|n| n.starts_with("Nudge: ")).collect();
    assert_eq!(nudges.len(), 2, "{:?}", plan.notes);
    let re = |n: &str| {
        let rest = n.strip_prefix("Nudge: Track ").unwrap();
        let mut it = rest.split(' ');
        let t = it.next().unwrap();
        let ms = it.next().unwrap();
        assert!(t == "A" || t == "B");
        assert!(ms.starts_with('+') || ms.starts_with('-'));
        assert!(ms.contains('.'));
        assert_eq!(it.next(), Some("ms"));
        assert_eq!(it.next(), Some("at"));
    };
    nudges.iter().for_each(|n| re(n));
    // After the morph every pulse of a post-morph cycle sits on Track B's grid.
    let post: Vec<_> = p.events.iter().filter(|e| p.cycles[e.cycle as usize].start >= 20.0).collect();
    assert!(!post.is_empty());
    for e in post {
        let d = plan.source_b.events.iter().map(|c| (c.time - e.time).abs()).fold(f64::MAX, f64::min);
        assert!(d < 0.001, "event at {} is {} s from Track B", e.time, d);
    }
    // Start: the first event is on Track A's beat grid.
    let first = p.events[0].time;
    assert!(plan.source_a.events.iter().any(|c| (c.time - first).abs() < 1e-6));
}

#[test]
fn demo_120_to_180() {
    let plan = demo(180.0);
    assert!((plan.freq_b - 6.0).abs() < 1e-9);
    let p = plan.primary().unwrap();
    let full: Vec<_> = p.cycles.iter().filter(|c| c.start >= 20.0 && c.end() <= 24.0).collect();
    assert!(!full.is_empty());
    for c in full {
        assert_eq!(c.pulses, 8);
        assert!((c.duration - 8.0 / 6.0).abs() < 1e-6);
    }
}

#[test]
fn no_analyses_use_subdivisions() {
    let plan = compose(&TransitionConfig::default(), None, None, None, None).unwrap();
    assert!((plan.freq_a - 6.0).abs() < 1e-12);
    assert!((plan.freq_b - FB).abs() < 1e-9);
    assert!(plan.notes.iter().any(|n| n.contains("falling back")));
}

#[test]
fn independent_counter_ratio() {
    let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
    let mut cfg = TransitionConfig::default();
    cfg.counter = CounterConfig::Independent { frequency_ratio: Some(Ratio::new(2, 3)) };
    let plan = compose(&cfg, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap();
    let f2 = plan.secondary().unwrap().cycles[0].frequency_hz;
    let f1 = plan.primary().unwrap().cycles[0].frequency_hz;
    assert!((f2 - f1 * 2.0 / 3.0).abs() < 1e-9);
    assert!(plan.secondary_actual_ratio.is_none());
    check_continuity(plan.secondary().unwrap()).unwrap();
}

#[test]
fn disabled_secondary_and_determinism() {
    let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
    let mut cfg = TransitionConfig::default();
    cfg.secondary.enabled = false;
    let plan = compose(&cfg, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap();
    assert!(plan.secondary().unwrap().events.is_empty());
    assert!(!plan.primary().unwrap().events.is_empty());
    assert_eq!(demo(170.0), demo(170.0));
    let json = serde_json::to_string(&demo(170.0)).unwrap();
    assert!(json.contains("\"freq_a\""));
}

#[test]
fn voices_can_play_into_the_post_roll() {
    let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
    let mut cfg = TransitionConfig::default();
    cfg.primary.exit = 22.0; // transition is 16 s; post-roll adds 8 s
    cfg.secondary.exit = 21.0;
    let plan = compose(&cfg, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap();
    let last = |v: &rb_core::VoiceEvents| v.events.last().unwrap().time;
    assert!(last(plan.primary().unwrap()) > 28.0, "{}", last(plan.primary().unwrap()));
    assert!(last(plan.secondary().unwrap()) > 27.0);
    check_continuity(plan.primary().unwrap()).unwrap();
    check_continuity(plan.secondary().unwrap()).unwrap();
}
