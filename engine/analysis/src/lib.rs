//! `rb-analysis`: two-stage rhythmic analysis of a track region.
//!
//! * Stage A (audible spectrum): the mono signal is resampled to
//!   `AnalysisParams::sample_rate`, transformed with a Hann STFT
//!   ([`stft()`]) and split into frequency bands whose energy and onset
//!   (spectral flux) envelopes are computed ([`band_envelopes`]).
//! * Stage B (rhythmic spectrum): each band's onset envelope is analysed for
//!   periodicities between `min_hz` and `max_hz` (FFT magnitude combined with
//!   the autocorrelation, averaged over overlapping windows;
//!   [`periodicity()`]). Peaks become [`rb_core::RhythmicComponent`]s with a
//!   frequency, phase, confidence, onsets and harmonic flags; a tempo
//!   estimate ([`estimate_bpm`]) and a chroma / key summary ([`chroma()`])
//!   complete the [`rb_core::AnalysisResult`].
//!
//! The original audio is only read. All times in the result are seconds from
//! the start of the analysed region. Everything is deterministic.

#![warn(missing_docs)]

pub mod bands;
pub mod chroma;
pub mod components;
pub mod onsets;
pub mod params;
pub mod periodicity;
pub mod resample;
pub mod stft;
pub mod tempo;

#[cfg(test)]
mod tests;

pub use rb_core;

pub use bands::{band_envelopes, flux_lead_frames, onset_depth_factor, BandEnvelopes};
pub use chroma::{chroma, estimate_key, note_pattern, pitch_class_of_hz, KeyEstimate};
pub use components::{decimate_spectrum, describe_band, fold_accent_pattern, is_harmonic, max_pool, snr_confidence};
pub use onsets::onset_peaks;
pub use params::AnalysisParams;
pub use periodicity::{periodicity, phase_at, Periodicity, PeriodicityPeak};
pub use resample::resample_mono;
pub use stft::{hann_window, stft, Spectrogram};
pub use tempo::{band_tempo_weight, estimate_bpm, spectrum_value};

use components::BandWork;
use rayon::prelude::*;
use rb_core::{AnalysisResult, AudioBuffer, Band, BandAnalysis, RbError, RbResult, Region, SourceRef, SpectrumPeak};

/// Shortest region (seconds) that can be analysed.
pub const MIN_REGION_SECONDS: f64 = 2.0;
/// Lowest accepted sample rate of the source buffer (Hz). Anything below is
/// not audio: the bands would lie above its Nyquist frequency, and
/// upsampling it to the analysis rate would be very expensive.
pub const MIN_SOURCE_SAMPLE_RATE: u32 = 1_000;

/// Analyse `region` (track time, seconds; clamped to the buffer) of `buf`.
///
/// Returns `RbError::InsufficientRhythm` when the clamped region is shorter
/// than [`MIN_REGION_SECONDS`] and `RbError::InvalidParameter` for invalid
/// parameters or buffers. `progress` is called a few times with 0..1. The
/// mono conversion uses `AudioBuffer::to_mono_max` (avoids stereo phase
/// cancellation) and the signal is resampled to `params.sample_rate`.
///
/// About 0.1 s of the buffer before and 0.06 s after the region (when it has
/// them) are analysed as context, so a region cut out of sounding audio does
/// not begin or end with a spurious onset; where the buffer itself begins or
/// ends, the audio really does start from or stop into silence. All times in
/// the result are seconds from the (clamped) region start.
pub fn analyze_region(
    buf: &AudioBuffer,
    region: Region,
    source: SourceRef,
    params: &AnalysisParams,
    progress: &dyn Fn(f32),
) -> RbResult<AnalysisResult> {
    params.validate()?;
    if buf.sample_rate < MIN_SOURCE_SAMPLE_RATE {
        return Err(RbError::invalid(format!(
            "audio buffer sample rate {} Hz is below {MIN_SOURCE_SAMPLE_RATE} Hz",
            buf.sample_rate
        )));
    }
    if buf.channels == 0 {
        return Err(RbError::invalid("audio buffer has no channels"));
    }
    if !(region.start.is_finite() && region.end.is_finite()) {
        return Err(RbError::invalid("region bounds must be finite"));
    }
    let duration = buf.duration_seconds();
    let region = Region::new(region.start, region.end).clamp_to(duration);
    if region.len() < MIN_REGION_SECONDS {
        return Err(RbError::InsufficientRhythm(format!(
            "analysis region is {:.2} s long; at least {MIN_REGION_SECONDS} s of audio are needed",
            region.len()
        )));
    }
    progress(0.0);
    let frames = buf.frames();
    let start_frame = buf.frame_at_seconds(region.start).min(frames);
    let end_frame = buf.frame_at_seconds(region.end).clamp(start_frame, frames);
    // Real audio around the region (when the buffer has it) is analysed as
    // context, so that a region cut out of sounding audio does not begin and
    // end with the spurious onsets that zero padding would create. The
    // context before the region is a whole number of STFT hops.
    let rate_ratio = params.sample_rate as f64 / buf.sample_rate as f64;
    let hop_seconds = params.hop as f64 / params.sample_rate as f64;
    let half_frames = (params.fft_size / 2).div_ceil(params.hop);
    let wanted_context = half_frames + (bands::FLUX_LEAD_FRACTION * params.fft_size as f64 / params.hop as f64).ceil() as usize + 2;
    let context = ((region.start / hop_seconds + 1e-9).floor() as usize).min(wanted_context);
    let tail_seconds = (half_frames + 1) as f64 * hop_seconds;
    let ext_start = buf.frame_at_seconds(region.start - context as f64 * hop_seconds).min(start_frame);
    let ext_end = buf.frame_at_seconds(region.end + tail_seconds).clamp(end_frame, frames);
    let region_samples = ((end_frame - start_frame) as f64 * rate_ratio).round() as usize;
    let region_frames = region_samples.div_ceil(params.hop);
    let mono = buf.slice_frames(ext_start, ext_end).to_mono_max();
    let mono = resample_mono(&mono, buf.sample_rate, params.sample_rate)?;
    progress(0.1);

    let mut spec = stft(&mono, params.sample_rate, params.fft_size, params.hop);
    let frame_rate = spec.frame_rate;
    let context = context.min(spec.num_frames());
    let region_frames = region_frames.min(spec.num_frames() - context);
    progress(0.3);

    let work: Vec<BandWork> = params
        .bands
        .par_iter()
        .map(|band| {
            let (envelopes, level) = bands::band_envelopes_detail(&spec, band, context, region_frames);
            // An inaudible band, or one whose flux is only the ripple of
            // steady tones, has no onsets.
            let audible = envelopes.activity >= components::MIN_BAND_ACTIVITY && envelopes.onset_depth > bands::ONSET_DEPTH_MIN;
            let onsets = if audible { onset_peaks(&envelopes.flux, frame_rate) } else { Vec::new() };
            let detail = periodicity::periodicity_detail(&envelopes.flux, frame_rate, params);
            BandWork { band: band.clone(), envelopes, level, onsets, detail }
        })
        .collect();
    progress(0.7);

    let full_band = Band::new("full", "Full band", 20.0, params.nyquist_hz());
    let full = bands::band_envelopes_detail(&spec, &full_band, context, region_frames).0;
    // Only the region's own frames are kept for the chroma.
    spec.frames.truncate(context + region_frames);
    spec.frames.drain(..context);
    let preliminary: Vec<BandAnalysis> = work
        .iter()
        .map(|w| BandAnalysis {
            band: w.band.clone(),
            frame_rate,
            onset_envelope: w.envelopes.flux.clone(),
            spectrum: w.detail.periodicity.spectrum.clone(),
            peaks: w
                .detail
                .periodicity
                .peaks
                .iter()
                .map(|p| SpectrumPeak { frequency_hz: p.frequency_hz, magnitude: p.magnitude, component_id: None })
                .collect(),
            // Bands whose flux is only the ripple of steady tones do not vote.
            activity: w.envelopes.activity * bands::onset_depth_factor(w.envelopes.onset_depth),
            ..Default::default()
        })
        .collect();
    let bpm = estimate_bpm(&preliminary, &full.flux, frame_rate, params);
    progress(0.8);

    let mut chroma = if params.compute_chroma { Some(chroma::chroma(&spec, params.sample_rate)) } else { None };
    // The note pattern needs the beat grid, so it follows the tempo estimate.
    if let (Some(c), Some(b)) = (chroma.as_mut(), bpm.as_ref()) {
        c.pattern = chroma::note_pattern(&spec, params.sample_rate, b.bpm, b.beat_phase_seconds);
    }
    progress(0.9);

    let assembled = components::assemble(&source, region.len(), params, &work, bpm.as_ref());
    progress(1.0);
    Ok(AnalysisResult {
        source,
        region,
        analysis_sample_rate: params.sample_rate,
        bpm,
        components: assembled.components,
        bands: assembled.bands,
        insufficient_rhythm: assembled.insufficient_rhythm,
        messages: assembled.messages,
        chroma,
        known_parameters: false,
    })
}

/// True for a finite, strictly positive number.
pub(crate) fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

/// Analyse the whole buffer (no progress reporting).
pub fn analyze_buffer(buf: &AudioBuffer, source: SourceRef, params: &AnalysisParams) -> RbResult<AnalysisResult> {
    analyze_region(buf, Region::new(0.0, buf.duration_seconds()), source, params, &|_| {})
}
