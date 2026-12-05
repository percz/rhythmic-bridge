//! Tunable parameters of the two-stage analysis.

use rb_core::{default_bands, Band, RbError, RbResult};
use serde::{Deserialize, Serialize};

/// Shortest accepted periodicity window in seconds.
pub const MIN_WINDOW_SECONDS: f64 = 1.0;

/// Parameters of [`crate::analyze_region`]. Every field has a sensible
/// default (`AnalysisParams::default()`) and a partial JSON document is
/// accepted (`#[serde(default)]`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnalysisParams {
    /// Sample rate the audio is resampled to before analysis (22 050 Hz).
    pub sample_rate: u32,
    /// STFT size in samples (2048 → 10.8 Hz bins at 22.05 kHz).
    pub fft_size: usize,
    /// STFT hop in samples (256 → 86.1 envelope frames per second).
    pub hop: usize,
    /// Audible-frequency bands analysed separately (`rb_core::default_bands()`).
    /// The ids must be unique and not empty (component ids are built from them).
    pub bands: Vec<Band>,
    /// Lowest rhythmic frequency of interest in Hz (0.5 = one pulse every 2 s).
    pub min_hz: f64,
    /// Highest rhythmic frequency of interest in Hz.
    pub max_hz: f64,
    /// Length of one periodicity window in seconds.
    pub window_seconds: f64,
    /// Overlap between consecutive periodicity windows, 0..0.95.
    pub window_overlap: f64,
    /// Periodicity peaks kept per band.
    pub max_components_per_band: usize,
    /// Confidence a component needs to count as "confident". Components below
    /// a third of it are dropped from the result.
    pub min_confidence: f64,
    /// Also compute the chroma / key summary.
    pub compute_chroma: bool,
}

impl Default for AnalysisParams {
    fn default() -> Self {
        AnalysisParams {
            sample_rate: 22_050,
            fft_size: 2048,
            hop: 256,
            bands: default_bands(),
            min_hz: 0.5,
            max_hz: 20.0,
            window_seconds: 12.0,
            window_overlap: 0.5,
            max_components_per_band: 4,
            min_confidence: 0.3,
            compute_chroma: true,
        }
    }
}

impl AnalysisParams {
    /// Check the parameters; `analyze_region` calls this first.
    pub fn validate(&self) -> RbResult<()> {
        if !(1_000..=384_000).contains(&self.sample_rate) {
            return Err(RbError::invalid("analysis sample_rate must be within 1000..384000 Hz"));
        }
        if !(16..=(1 << 20)).contains(&self.fft_size) {
            return Err(RbError::invalid("fft_size must be within 16..1048576"));
        }
        if self.hop == 0 || self.hop > self.fft_size {
            return Err(RbError::invalid("hop must be within 1..=fft_size"));
        }
        if self.bands.is_empty() {
            return Err(RbError::invalid("at least one band is required"));
        }
        for (i, band) in self.bands.iter().enumerate() {
            if band.id.is_empty() || self.bands[..i].iter().any(|b| b.id == band.id) {
                return Err(RbError::invalid(format!("band ids must be unique and not empty ('{}')", band.id)));
            }
            if !(band.low_hz.is_finite() && band.high_hz.is_finite()) || band.low_hz < 0.0 || band.high_hz <= band.low_hz {
                return Err(RbError::invalid(format!("band '{}' has an invalid frequency range", band.id)));
            }
        }
        if !(self.min_hz.is_finite() && self.max_hz.is_finite()) || self.min_hz <= 0.0 || self.max_hz <= self.min_hz {
            return Err(RbError::invalid("min_hz must be positive and below max_hz"));
        }
        if !self.window_seconds.is_finite() || self.window_seconds < MIN_WINDOW_SECONDS {
            return Err(RbError::invalid(format!("window_seconds must be at least {MIN_WINDOW_SECONDS} s")));
        }
        if !self.window_overlap.is_finite() || !(0.0..=0.95).contains(&self.window_overlap) {
            return Err(RbError::invalid("window_overlap must be within 0..0.95"));
        }
        if !self.min_confidence.is_finite() || !(0.0..=1.0).contains(&self.min_confidence) {
            return Err(RbError::invalid("min_confidence must be within 0..1"));
        }
        // The onset envelope is sampled once per hop; rhythms up to max_hz
        // (and the harmonics of a pulse train) must be representable in it or
        // they alias into confident but spurious lines.
        if self.frame_rate() < 2.0 * self.max_hz {
            return Err(RbError::invalid(format!(
                "the onset envelope rate sample_rate / hop ({:.1} Hz) must be at least twice max_hz ({} Hz)",
                self.frame_rate(),
                self.max_hz
            )));
        }
        Ok(())
    }

    /// Envelope frames per second (`sample_rate / hop`).
    pub fn frame_rate(&self) -> f64 {
        self.sample_rate as f64 / self.hop.max(1) as f64
    }

    /// Nyquist frequency of the analysis sample rate.
    pub fn nyquist_hz(&self) -> f64 {
        self.sample_rate as f64 / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_round_trip() {
        let p = AnalysisParams::default();
        p.validate().unwrap();
        assert_eq!(p.bands.len(), 6);
        assert!((p.frame_rate() - 86.1328125).abs() < 1e-9);
        let json = serde_json::to_string(&p).unwrap();
        let back: AnalysisParams = serde_json::from_str(&json).unwrap();
        assert_eq!(p, back);
        let partial: AnalysisParams = serde_json::from_str(r#"{"hop": 512}"#).unwrap();
        assert_eq!(partial.hop, 512);
        assert_eq!(partial.fft_size, 2048);
    }

    #[test]
    fn invalid_params_are_rejected() {
        let mut p = AnalysisParams { hop: 0, ..Default::default() };
        assert!(p.validate().is_err());
        p.hop = 4096;
        assert!(p.validate().is_err());
        let p = AnalysisParams { bands: vec![], ..Default::default() };
        assert!(p.validate().is_err());
        let p = AnalysisParams { min_hz: f64::NAN, ..Default::default() };
        assert!(p.validate().is_err());
        let p = AnalysisParams { window_overlap: 1.0, ..Default::default() };
        assert!(p.validate().is_err());
        let p = AnalysisParams { sample_rate: 0, ..Default::default() };
        assert!(p.validate().is_err());
        // Band ids become component ids, so they must be unique and not empty.
        let twice = AnalysisParams { bands: vec![Band::new("x", "X", 20.0, 200.0), Band::new("x", "Y", 200.0, 400.0)], ..Default::default() };
        assert!(twice.validate().is_err());
        let unnamed = AnalysisParams { bands: vec![Band::new("", "X", 20.0, 200.0)], ..Default::default() };
        assert!(unnamed.validate().is_err());
        for window_seconds in [0.0, 1e-9, 0.99, -3.0, f64::INFINITY, f64::NAN] {
            assert!(AnalysisParams { window_seconds, ..Default::default() }.validate().is_err(), "{window_seconds}");
        }
        assert!(AnalysisParams { window_seconds: MIN_WINDOW_SECONDS, ..Default::default() }.validate().is_ok());
        assert!(AnalysisParams { max_hz: -1.0, ..Default::default() }.validate().is_err());
        assert!(AnalysisParams { min_confidence: 1.5, ..Default::default() }.validate().is_err());
        // The envelope rate (sample_rate / hop) must cover max_hz: a 10.8 Hz
        // envelope cannot hold 20 Hz rhythms, and a 3.9 Hz one even less.
        assert!(AnalysisParams { hop: 2048, ..Default::default() }.validate().is_err());
        assert!(AnalysisParams { sample_rate: 1000, ..Default::default() }.validate().is_err());
        assert!(AnalysisParams { hop: 2048, max_hz: 5.0, ..Default::default() }.validate().is_ok());
        assert!(AnalysisParams { hop: 512, ..Default::default() }.validate().is_ok()); // 43.07 Hz ≥ 40 Hz
        assert!(AnalysisParams { hop: 552, ..Default::default() }.validate().is_err()); // 39.95 Hz < 40 Hz
    }
}
