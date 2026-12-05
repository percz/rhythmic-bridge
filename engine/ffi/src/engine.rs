//! Engine state shared by the C ABI: tracks, analyses, configuration, plan,
//! rendered bridge, candidates and the audio player.

use rb_audio::Player;
use rb_core::{
    AnalysisResult, AudioBuffer, Candidate, MixMode, RbError, RbResult, Region, RenderedBridge, TrackId, TransitionConfig, TransitionPlan,
};
use std::sync::Arc;

/// One source track.
pub struct TrackState {
    pub path: Option<String>,
    pub is_demo: bool,
    /// Native rate, as loaded or generated.
    pub buffer: Arc<AudioBuffer>,
    /// `buffer` resampled to the render rate (cached).
    pub render: Option<Arc<AudioBuffer>>,
    pub analysis: Option<AnalysisResult>,
}

impl TrackState {
    pub fn new(buffer: AudioBuffer, path: Option<String>, is_demo: bool) -> TrackState {
        TrackState { path, is_demo, buffer: Arc::new(buffer), render: None, analysis: None }
    }
    pub fn duration(&self) -> f64 {
        self.buffer.duration_seconds()
    }
}

/// Synthetic demo settings.
#[derive(Clone, Debug)]
pub struct DemoState {
    pub bpm_a: f64,
    pub bpm_b: f64,
    pub seconds: f64,
    pub mode: String,
}

/// The whole engine. Lives in an `Arc<Mutex<_>>`; long work runs on job
/// threads that only lock it briefly to read inputs and store results.
pub struct Engine {
    pub tracks: [Option<TrackState>; 2],
    pub demo: DemoState,
    pub config: TransitionConfig,
    pub bpm_user_set: [bool; 2],
    pub plan: Option<TransitionPlan>,
    pub bridge: Option<RenderedBridge>,
    pub candidates: Vec<Candidate>,
    pub selected_candidate: Option<String>,
    pub mix_mode: MixMode,
    pub render_rate: u32,
    pub player: Option<Player>,
    pub loop_state: (bool, f64, f64),
}

pub fn idx(track: TrackId) -> usize {
    match track {
        TrackId::A => 0,
        TrackId::B => 1,
    }
}

impl Engine {
    pub fn new() -> Engine {
        let player = Player::new().ok();
        let render_rate = player.as_ref().map(|p| p.sample_rate()).filter(|r| *r > 0).unwrap_or(48_000);
        Engine {
            tracks: [None, None],
            demo: DemoState { bpm_a: 120.0, bpm_b: 170.0, seconds: 32.0, mode: "known".into() },
            config: TransitionConfig::single_bridge_demo(120.0, 170.0),
            bpm_user_set: [false, false],
            plan: None,
            bridge: None,
            candidates: Vec::new(),
            selected_candidate: None,
            mix_mode: MixMode::Full,
            render_rate,
            player,
            loop_state: (false, 0.0, 0.0),
        }
    }

    pub fn track(&self, t: TrackId) -> Option<&TrackState> {
        self.tracks[idx(t)].as_ref()
    }

    pub fn track_len(&self, t: TrackId) -> Option<f64> {
        self.track(t).map(|s| s.duration())
    }

    pub fn analysis(&self, t: TrackId) -> Option<&AnalysisResult> {
        self.track(t).and_then(|s| s.analysis.as_ref())
    }

    /// The region a track is analysed over (config override or default).
    pub fn default_region(&self, t: TrackId) -> Region {
        match t {
            TrackId::A => self.config.timeline.analysis_region_a(self.track_len(t)),
            TrackId::B => self.config.timeline.analysis_region_b(self.track_len(t)),
        }
    }

    /// The track at the render rate (resampled once and cached).
    pub fn render_track(&mut self, t: TrackId) -> RbResult<Option<Arc<AudioBuffer>>> {
        let rate = self.render_rate;
        let Some(ts) = self.tracks[idx(t)].as_mut() else { return Ok(None) };
        if ts.render.as_ref().map(|b| b.sample_rate) != Some(rate) {
            let r = if ts.buffer.sample_rate == rate { ts.buffer.clone() } else { Arc::new(rb_audio::resample(&ts.buffer, rate)?) };
            ts.render = Some(r);
        }
        Ok(ts.render.clone())
    }

    /// Recompose the plan from the config and current analyses and re-render
    /// the bridge and the current mix.
    pub fn recompose(&mut self) -> RbResult<()> {
        let plan = rb_transition::compose(
            &self.config,
            self.analysis(TrackId::A),
            self.analysis(TrackId::B),
            self.track_len(TrackId::A),
            self.track_len(TrackId::B),
        )?;
        self.bridge = Some(rb_synthesis::render_plan(&plan, self.render_rate));
        self.plan = Some(plan);
        self.load_mix()
    }

    /// Build the audition mix for `mix_mode` and load it into the player,
    /// keeping its position and play state.
    pub fn load_mix(&mut self) -> RbResult<()> {
        let a = self.render_track(TrackId::A)?;
        let b = self.render_track(TrackId::B)?;
        let (Some(plan), Some(bridge)) = (self.plan.as_ref(), self.bridge.as_ref()) else {
            return Err(RbError::NotFound("there is no plan yet: load or generate two tracks first".into()));
        };
        let mix = rb_synthesis::audition_mix(plan, bridge, a.as_deref(), b.as_deref(), self.mix_mode, self.render_rate)?;
        if let Some(p) = &self.player {
            p.load(Arc::new(mix))?;
            let (en, s, e) = self.loop_state;
            p.set_loop(en, s, e);
        }
        Ok(())
    }

    /// Load an arbitrary buffer for previewing (component auditions).
    pub fn load_preview(&mut self, buf: AudioBuffer) -> RbResult<f64> {
        let d = buf.duration_seconds();
        if let Some(p) = &self.player {
            p.load(Arc::new(buf))?;
            p.seek(0.0);
            p.set_loop(true, 0.0, d);
        }
        Ok(d)
    }
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new()
    }
}
