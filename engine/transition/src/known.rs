//! Analyses built from the synthetic demo's known parameters.

use rb_core::{AnalysisResult, BpmCandidate, BpmEstimate, Region, SourceRef, TrackId};
use rb_synthesis::demo::{known_components_a, known_components_b};

fn known(track: TrackId, bpm: f64, seconds: f64) -> AnalysisResult {
    let components = match track {
        TrackId::A => known_components_a(bpm, seconds),
        TrackId::B => known_components_b(bpm, seconds),
    };
    AnalysisResult {
        source: SourceRef::track(track),
        region: Region::new(0.0, seconds),
        analysis_sample_rate: 0,
        bpm: Some(BpmEstimate { bpm, confidence: 1.0, beat_phase_seconds: 0.0, candidates: vec![BpmCandidate { bpm, score: 1.0 }] }),
        components,
        bands: Vec::new(),
        insufficient_rhythm: false,
        messages: vec!["Known synthetic parameters (no audio analysis)".into()],
        chroma: None,
        known_parameters: true,
    }
}

/// Analyses of the synthetic demo tracks from their known parameters (no
/// audio analysis). `seconds` is the length of the generated tracks.
pub fn known_demo_analyses(bpm_a: f64, bpm_b: f64, seconds: f64) -> (AnalysisResult, AnalysisResult) {
    (known(TrackId::A, bpm_a, seconds), known(TrackId::B, bpm_b, seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_analyses_carry_the_demo_components() {
        let (a, b) = known_demo_analyses(120.0, 170.0, 32.0);
        assert!(a.known_parameters && b.known_parameters);
        assert!(a.components.iter().any(|c| (c.frequency_hz - 6.0).abs() < 1e-9));
        assert!(b.components.iter().any(|c| (c.frequency_hz - 170.0 / 30.0).abs() < 1e-9));
        assert_eq!(a.bpm_value(), Some(120.0));
        assert_eq!(b.region, Region::new(0.0, 32.0));
    }
}
