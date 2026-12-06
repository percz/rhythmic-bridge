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

#[test]
fn bar_starts_are_reported_for_both_tracks() {
    let plan = demo(170.0);
    let (a, b) = (plan.bars_a.expect("Track A bars"), plan.bars_b.expect("Track B bars"));
    assert!((a.period - 2.0).abs() < 1e-9, "4 beats at 120 BPM: {}", a.period);
    assert!((b.period - 240.0 / 170.0).abs() < 1e-9, "4 beats at 170 BPM: {}", b.period);
    // Track A's bars sit on its pulses: the anchor is one of its clicks' times
    // modulo its pulse period.
    let p = 1.0 / plan.freq_a;
    let off = (a.anchor / p - (a.anchor / p).round()).abs();
    let first = plan.source_a.events.first().map(|e| e.time).unwrap_or(0.0);
    let base = (first / p - (first / p).round()).abs();
    assert!((off - base).abs() < 1e-6, "anchor {} is off Track A's pulse grid", a.anchor);
}

#[test]
fn bar_alignment_moves_track_b_onto_the_grid() {
    let on = |t: f64, bars: rb_core::TrackBars| {
        let x = (t - bars.anchor) / bars.period;
        (x - x.round()).abs() * bars.period < 1e-6
    };
    // Off (the default): nothing is moved.
    assert!(demo(170.0).bar_alignment.is_none());

    let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
    let mut cfg = TransitionConfig::default();
    cfg.bars.align = true;
    cfg.bars.beat_shift_b = 1;
    let plan = compose(&cfg, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap();
    let al = plan.bar_alignment.expect("Track B was moved");
    let (ba, bb) = (plan.bars_a.unwrap(), plan.bars_b.unwrap());
    let tl = &plan.config.timeline;
    let p = plan.primary().unwrap();
    check_continuity(p).unwrap();
    // The first cycle starts on Track A's bar; the first one after the morph
    // on Track B's, and Track B launches on one of its own bar starts.
    assert!(on(p.cycles[0].start, ba));
    let morph_end = tl.morph_window_abs().1;
    let after = p.cycles.iter().find(|c| c.start >= morph_end - 1e-9).expect("a cycle after the morph");
    assert!(on(after.start, bb), "cycle at {} is off Track B's bars", after.start);
    assert!(on(tl.b_launch_abs(), bb));
    // The plan carries the moved timeline; the configuration is as it was.
    assert!(al.launch_shift.abs() <= bb.period / 2.0 + 1e-9);
    assert!((tl.b_launch - (cfg.timeline.b_launch + al.launch_shift)).abs() < 1e-9);
    assert!((tl.b_start_time - (cfg.timeline.b_start_time + al.start_shift)).abs() < 1e-9);
    assert!(tl.b_start_time >= 0.0);
    assert!(plan.markers.iter().any(|m| m.label == "Track B launch" && (m.time - tl.b_launch_abs()).abs() < 1e-9));
    // Track B is moved instead of the grid being warped.
    assert!(!plan.notes.iter().any(|n| n.starts_with("End-phase correction")));
    assert!(plan.notes.iter().any(|n| n.starts_with("Bar alignment")));
}

#[test]
fn smooth_pattern_changes_move_one_note_at_a_time() {
    let changed = |x: &rb_core::CycleInfo, y: &rb_core::CycleInfo| x.pattern.steps.iter().zip(&y.pattern.steps).filter(|(p, q)| p.active != q.active).count() as i64;
    let count_change = |x: &rb_core::CycleInfo, y: &rb_core::CycleInfo| (x.pulses as i64 - y.pulses as i64).abs();
    let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
    let mut cfg = TransitionConfig::default();
    cfg.morph.smooth_pattern = true;
    let plan = compose(&cfg, Some(&a), Some(&b), Some(32.0), Some(32.0)).unwrap();
    let plain = demo(170.0);
    let (p, q) = (plan.primary().unwrap(), plain.primary().unwrap());
    check_continuity(p).unwrap();
    check_continuity(plan.secondary().unwrap()).unwrap();
    // The timing and the pulse counts are those of the plain morph.
    assert_eq!(p.cycles.len(), q.cycles.len());
    for (x, y) in p.cycles.iter().zip(&q.cycles) {
        assert_eq!((x.pulses, x.steps), (y.pulses, y.steps));
        assert!((x.start - y.start).abs() < 1e-12 && (x.duration - y.duration).abs() < 1e-12);
    }
    for (x, y) in plan.secondary().unwrap().cycles.iter().zip(&plain.secondary().unwrap().cycles) {
        assert_eq!((x.pulses, x.steps), (y.pulses, y.steps));
    }
    // Both ends are the Euclidean patterns, note for note.
    assert_eq!(p.cycles[0].pattern.ascii(), q.cycles[0].pattern.ascii());
    assert_eq!(p.cycles.last().unwrap().pattern.ascii(), q.cycles.last().unwrap().pattern.ascii());
    // E(8,16)'s notes are all in E(12,16): each cycle differs from the last by
    // exactly the notes that left, and a note that leaves is softened first.
    let mut softened = 0;
    for w in p.cycles.windows(2) {
        assert_eq!(changed(&w[0], &w[1]), count_change(&w[0], &w[1]), "cycle {} moved notes", w[1].index);
        for (s, t) in w[0].pattern.steps.iter().zip(&w[1].pattern.steps) {
            if s.active && !t.active {
                assert!((s.level - 0.5).abs() < 1e-6);
                softened += 1;
            }
        }
    }
    assert_eq!(softened, 4);
    // The plain morph redistributes: somewhere more notes change than the count does.
    assert!(q.cycles.windows(2).any(|w| changed(&w[0], &w[1]) > count_change(&w[0], &w[1])));
    assert!(q.cycles.iter().all(|c| c.pattern.steps.iter().all(|s| s.level == 1.0)));
    // The softened notes are quieter in the events too.
    let quietest = |v: &rb_core::VoiceEvents| v.events.iter().map(|e| e.velocity).min().unwrap();
    assert!(quietest(p) < quietest(q));
    assert!(plan.notes.iter().any(|n| n.starts_with("Smooth pattern changes")));
}
