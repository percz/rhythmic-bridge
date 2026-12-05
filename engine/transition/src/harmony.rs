//! Choosing a bridge note that fits both tracks: a common-tone pedal.
//!
//! Each track's chroma (12 pitch-class shares, C first, from its analysis
//! region: the end of Track A, the start of Track B) is scored against every
//! candidate pitch class `p`:
//!
//! `fit(p) = Σ_q chroma[q] · W(interval class of p − q)`
//!
//! with the consonance weights `W` below (unison/octave best, semitone
//! worst). The bridge takes the pitch class whose *worse* fit over the two
//! tracks is highest (ties: the higher sum), so it sits inside both
//! harmonies instead of matching one and clashing with the other. It
//! usually lands on a tone the two keys share. The note is then placed in
//! the octave nearest the configured note, so the register does not change.

use rb_core::{AnalysisResult, ChromaSummary, NoteFit, NoteFollow, NotePattern, TransitionConfig, VoiceEvents};
use serde::{Deserialize, Serialize};

/// Consonance weight by interval class 0..=6 (unison, semitone, whole tone,
/// minor third, major third, fourth/fifth, tritone).
pub const INTERVAL_WEIGHTS: [f64; 7] = [1.0, -1.0, -0.3, 0.5, 0.5, 0.7, -0.6];

/// Pitch-class names, C first.
const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The matched note and why it was chosen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchedNote {
    /// MIDI note (pitch class placed near the configured note).
    pub note: u8,
    pub pitch_class: u8,
    /// Fit against Track A's and Track B's chroma (−1..1).
    pub fit_a: f64,
    pub fit_b: f64,
}

impl MatchedNote {
    pub fn explanation(&self) -> String {
        format!(
            "Bridge note {}{} fits both tracks (fit {:.2} with Track A, {:.2} with Track B): \
             the pitch class whose worse fit over the two chromas is highest.",
            NAMES[self.pitch_class as usize % 12],
            self.note as i32 / 12 - 1,
            self.fit_a,
            self.fit_b
        )
    }
}

/// Fit of pitch class `p` against a 12-element chroma.
pub fn pitch_fit(chroma: &[f32], p: usize) -> f64 {
    let sum: f64 = chroma.iter().filter(|v| v.is_finite() && **v > 0.0).map(|v| *v as f64).sum();
    if chroma.len() != 12 || sum <= 0.0 {
        return 0.0;
    }
    (0..12)
        .map(|q| {
            let c = chroma[q];
            if !(c.is_finite() && c > 0.0) {
                return 0.0;
            }
            let d = (p + 12 - q) % 12;
            let ic = d.min(12 - d);
            c as f64 / sum * INTERVAL_WEIGHTS[ic]
        })
        .sum()
}

/// The note in pitch class `pc` nearest `near` (ties go down), within MIDI 0..=127.
pub fn place_near(pc: u8, near: u8) -> u8 {
    let near = near as i32;
    let base = near - (near - pc as i32).rem_euclid(12);
    let below = base;
    let above = base + 12;
    let pick = if near - below <= above - near { below } else { above };
    let pick = if pick < 0 { pick + 12 } else if pick > 127 { pick - 12 } else { pick };
    pick.clamp(0, 127) as u8
}

/// All 12 pitch classes ranked by how well they fit both chromas: the worse
/// of the two fits first, then their sum, then pitch-class order (so the
/// ranking is deterministic). Empty when either chroma is missing, the wrong
/// length or silent.
pub fn rank_pitch_classes(a: Option<&ChromaSummary>, b: Option<&ChromaSummary>) -> Vec<NoteFit> {
    let usable = |c: Option<&ChromaSummary>| c.filter(|c| c.chroma.len() == 12 && c.chroma.iter().any(|v| v.is_finite() && *v > 0.0)).map(|c| c.chroma.clone());
    let (Some(ca), Some(cb)) = (usable(a), usable(b)) else { return Vec::new() };
    let mut out: Vec<NoteFit> = (0..12).map(|p| NoteFit { pitch_class: p as u8, fit_a: pitch_fit(&ca, p), fit_b: pitch_fit(&cb, p) }).collect();
    // Fits differing by less than 1e-12 count as equal.
    let q = |x: f64| (x * 1e12).round();
    out.sort_by(|x, y| {
        q(y.fit_a.min(y.fit_b))
            .total_cmp(&q(x.fit_a.min(x.fit_b)))
            .then(q(y.fit_a + y.fit_b).total_cmp(&q(x.fit_a + x.fit_b)))
            .then(x.pitch_class.cmp(&y.pitch_class))
    });
    out
}

/// The common-tone pedal for two chromas, placed near `near`: the best of
/// [`rank_pitch_classes`]. `None` when either chroma is missing, the wrong
/// length or silent.
pub fn match_note(a: Option<&ChromaSummary>, b: Option<&ChromaSummary>, near: u8) -> Option<MatchedNote> {
    let best = *rank_pitch_classes(a, b).first()?;
    Some(MatchedNote { note: place_near(best.pitch_class, near), pitch_class: best.pitch_class, fit_a: best.fit_a, fit_b: best.fit_b })
}

/// A track's `count` strongest pitch classes, strongest first, each placed
/// near `near`. Classes weaker than half the strongest are left out, so a
/// track with one clear note gives one note. Empty when the chroma is
/// missing, the wrong length or silent.
pub fn track_notes(c: Option<&ChromaSummary>, count: usize, near: u8) -> Vec<u8> {
    track_classes(c, count).into_iter().map(|p| place_near(p, near)).collect()
}

/// A track's `count` strongest pitch classes, strongest first (see [`track_notes`]).
pub fn track_classes(c: Option<&ChromaSummary>, count: usize) -> Vec<u8> {
    let Some(c) = c.filter(|c| c.chroma.len() == 12) else { return Vec::new() };
    let mut classes: Vec<(usize, f32)> = c.chroma.iter().copied().enumerate().filter(|(_, v)| v.is_finite() && *v > 0.0).collect();
    // Strongest first; equal strengths keep pitch-class order, so the result is deterministic.
    classes.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0)));
    let Some(&(_, top)) = classes.first() else { return Vec::new() };
    classes.iter().take(count.max(1)).filter(|(_, v)| *v >= 0.5 * top).map(|(p, _)| *p as u8).collect()
}

/// Note line for a bridge that was asked to follow the tracks but cannot.
pub const NO_PITCH_ANALYSIS: &str = "The bridge cannot follow the tracks' notes: neither track has a pitch analysis, so it keeps its own note.";

/// The notes a voice plays when it follows the tracks: Track A's until
/// `change`, then Track B's. Used by both algorithms.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackNotes {
    /// Each track's strongest pitch classes, strongest first (empty = no
    /// pitch analysis: the voice keeps its own note on that side).
    pub classes_a: Vec<u8>,
    pub classes_b: Vec<u8>,
    /// Each track's note pattern with the timeline time of its region start.
    pub pattern_a: Option<(NotePattern, f64)>,
    pub pattern_b: Option<(NotePattern, f64)>,
    /// Timeline time of the change from Track A's notes to Track B's.
    pub change: f64,
}

/// The notes to follow for this config (`single.follow_tracks` and its
/// settings), or `None` when following is off or neither track has a chroma.
pub fn follow_tracks(config: &TransitionConfig, a: Option<&AnalysisResult>, b: Option<&AnalysisResult>, track_a_len: Option<f64>) -> Option<TrackNotes> {
    let s = &config.single;
    if !s.follow_tracks {
        return None;
    }
    let count = s.follow_notes.clamp(1, 6) as usize;
    fn chroma(r: Option<&AnalysisResult>) -> Option<&ChromaSummary> {
        r.and_then(|r| r.chroma.as_ref())
    }
    let (classes_a, classes_b) = (track_classes(chroma(a), count), track_classes(chroma(b), count));
    if classes_a.is_empty() && classes_b.is_empty() {
        return None;
    }
    let tl = &config.timeline;
    let launch = tl.b_launch_abs();
    let a_end = tl.abs(tl.gain_a.end_of_sound().unwrap_or(tl.duration));
    let at = if s.note_change.is_finite() { s.note_change.clamp(0.0, 1.0) } else { 1.0 };
    let (lo, hi) = (a_end.min(launch), a_end.max(launch));
    let pattern = |r: Option<&AnalysisResult>| r.filter(|_| s.follow_pattern).and_then(|r| chroma(Some(r)).and_then(|c| c.pattern.clone()).map(|p| (p, r.region.start)));
    Some(TrackNotes {
        classes_a,
        classes_b,
        pattern_a: pattern(a).map(|(p, start)| (p, tl.a_to_timeline(start, track_a_len))),
        pattern_b: pattern(b).map(|(p, start)| (p, tl.b_to_timeline(start))),
        change: lo + (hi - lo) * at,
    })
}

impl TrackNotes {
    fn placed(classes: &[u8], near: u8) -> Vec<u8> {
        if classes.is_empty() {
            vec![near]
        } else {
            classes.iter().map(|p| place_near(*p, near)).collect()
        }
    }

    /// Set every note of `voice`, in the register of `near`. A note takes
    /// its track's own note at that position of its bars when the track has
    /// a pattern with a clear note there; otherwise the strongest notes in
    /// turn, by the note's place among its cycle's pulses (so the figure
    /// repeats every cycle wherever the voice enters).
    pub fn apply(&self, voice: &mut VoiceEvents, near: u8) {
        let (na, nb) = (Self::placed(&self.classes_a, near), Self::placed(&self.classes_b, near));
        let ordinals: std::collections::BTreeMap<u32, Vec<usize>> = voice
            .cycles
            .iter()
            .map(|c| {
                let mut k = 0usize;
                let ord = c
                    .pattern
                    .steps
                    .iter()
                    .map(|st| {
                        let o = k;
                        k += st.active as usize;
                        o
                    })
                    .collect();
                (c.index, ord)
            })
            .collect();
        for e in &mut voice.events {
            let (set, pattern) = if e.time < self.change - 1e-9 { (&na, &self.pattern_a) } else { (&nb, &self.pattern_b) };
            let own = pattern.as_ref().and_then(|(p, start)| p.pitch_class_at(e.time - start)).map(|pc| place_near(pc, near));
            let k = ordinals.get(&e.cycle).and_then(|o| o.get(e.step as usize)).copied().unwrap_or(0);
            e.note = own.unwrap_or(set[k % set.len()]);
        }
    }

    /// The notes and patterns in the register of `near`, for display.
    pub fn summary(&self, near: u8) -> NoteFollow {
        let pattern = |p: &Option<(NotePattern, f64)>| p.as_ref().map(|(p, _)| p.steps.iter().map(|pc| pc.map(|pc| place_near(pc, near))).collect()).unwrap_or_default();
        NoteFollow {
            notes_a: Self::placed(&self.classes_a, near),
            notes_b: Self::placed(&self.classes_b, near),
            pattern_a: pattern(&self.pattern_a),
            pattern_b: pattern(&self.pattern_b),
            change_time: self.change,
        }
    }

    /// One line for the plan's notes.
    pub fn explanation(&self, near: u8) -> String {
        let how = |has: bool| if has { "its own note pattern" } else { "its strongest notes in turn" };
        format!(
            "The bridge plays Track A's notes ({}; {}) until {:.2} s, then Track B's ({}; {}).",
            note_names(&Self::placed(&self.classes_a, near)),
            how(self.pattern_a.is_some()),
            self.change,
            note_names(&Self::placed(&self.classes_b, near)),
            how(self.pattern_b.is_some())
        )
    }
}

/// Note names of MIDI notes, for explanations ("G2 B2 D3").
pub fn note_names(notes: &[u8]) -> String {
    notes.iter().map(|n| format!("{}{}", NAMES[*n as usize % 12], *n as i32 / 12 - 1)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strongest_notes_of_a_track() {
        let mut c = vec![0.0f32; 12];
        c[7] = 0.5; // G, strongest
        c[2] = 0.3; // D
        c[11] = 0.15; // B, below half of the strongest
        c[0] = 0.05;
        let ch = ChromaSummary { chroma: c, ..Default::default() };
        assert_eq!(track_notes(Some(&ch), 3, 48), vec![43, 50]);
        assert_eq!(track_notes(Some(&ch), 1, 48), vec![43]);
        assert_eq!(note_names(&[43, 50]), "G2 D3");
        assert!(track_notes(None, 3, 48).is_empty());
        assert!(track_notes(Some(&ChromaSummary::default()), 3, 48).is_empty());
    }

    fn chroma(classes: &[usize]) -> ChromaSummary {
        let mut c = vec![0.0f32; 12];
        for &q in classes {
            c[q] = 1.0 / classes.len() as f32;
        }
        ChromaSummary { chroma: c, ..Default::default() }
    }

    #[test]
    fn common_tone_of_two_triads() {
        // C major triad (C E G) and G major triad (G B D): G is common to both.
        let m = match_note(Some(&chroma(&[0, 4, 7])), Some(&chroma(&[7, 11, 2])), 48).unwrap();
        assert_eq!(m.pitch_class, 7);
        assert_eq!(m.note, 43);
        assert!(m.fit_a > 0.0 && m.fit_b > 0.0);
        // The ranking lists all 12 classes, the matched one first, and puts
        // the semitone clashes (C# against C, G# against G) below zero.
        let r = rank_pitch_classes(Some(&chroma(&[0, 4, 7])), Some(&chroma(&[7, 11, 2])));
        assert_eq!(r.len(), 12);
        assert_eq!(r[0].pitch_class, 7);
        let worse = |p: u8| r.iter().find(|f| f.pitch_class == p).map(|f| f.fit_a.min(f.fit_b)).unwrap();
        assert!(worse(1) < 0.0 && worse(8) < 0.0);
        assert!(r.windows(2).all(|w| w[0].fit_a.min(w[0].fit_b) >= w[1].fit_a.min(w[1].fit_b) - 1e-12));
        assert!(rank_pitch_classes(None, Some(&chroma(&[0]))).is_empty());
    }

    #[test]
    fn placement_and_missing_input() {
        assert_eq!(place_near(0, 48), 48);
        assert_eq!(place_near(11, 48), 47);
        assert_eq!(place_near(6, 48), 42);
        assert_eq!(place_near(7, 48), 43);
        assert_eq!(place_near(5, 127), 125);
        assert!(match_note(None, Some(&chroma(&[0])), 48).is_none());
        assert!(match_note(Some(&chroma(&[])), Some(&chroma(&[0])), 48).is_none());
    }
}
