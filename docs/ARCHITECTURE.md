# Rhythmic Bridge — Architecture

Read `CLAUDE.md` first. This document is the engineering contract between the
crates and the Flutter app. `engine/core` implements the shared types named
here; other crates must use them rather than inventing parallel types.

## 1. Data flow

```
 Track A WAV ──► rb-audio::load ──► rb-analysis::analyze_region ──► AnalysisResult A ─┐
 Track B WAV ──► rb-audio::load ──► rb-analysis::analyze_region ──► AnalysisResult B ─┤
 (or rb-synthesis::demo tracks, optionally with "known parameters")                  ▼
                                   rb-transition::relationships ──► Vec<Relationship>
                                   rb-transition::candidates    ──► Vec<Candidate> (each holds a TransitionConfig)
                                   rb-transition::compose(config, analyses) ──► TransitionPlan
                                        │  (uses rb-rhythm patterns + rb-sequencer scheduling)
                                        ├──► rb-synthesis::render_plan ──► bridge stems + audition mix
                                        ├──► rb-export::midi / wav / strudel / manifest
                                        └──► rb-audio::Player (cpal) ◄── Flutter polls position each frame
```

Everything is local and offline. The Flutter UI never computes musical timing;
it reads the plan (events, cycles, morph table) and the transport position.

## 2. Timeline model (all crates use this)

All plan times are `f64` seconds on the **audition timeline**:

- `t = 0` — audition starts: Track A plays alone (pre-roll).
- `transition_start = timeline.pre_roll` (default 8 s).
- `duration` (D, default 16 s) — the transition window. Stage times inside the
  window (`morph_start`, `morph_end`, `b_launch`, voice `entrance`/`exit`,
  gain-envelope points) are **relative to `transition_start`**.
- `total_duration = pre_roll + duration + post_roll` (default 32 s).

Mapping to the source files:

- Track A time `a` ↔ timeline `t = a - (a_transition_time - pre_roll)`.
  `a_transition_time` defaults to `A.duration - a_audible`, where `a_audible`
  is where `gain_a` falls silent for good (else `duration`): the end of Track
  A meets the end of its fade-out, so the audition plays the end of the track.
  The outgoing analysis region defaults to the last `analysis_beats` beats
  (16 = four bars) at `bpm_a` that A plays: `[a_end - L, a_end]` with
  `a_end = a_transition_time + a_audible`, `L = max(beats·60/bpm, 4 s)`,
  clipped to the file.
- Track B plays from its `b_start_time` (default 0) starting at timeline
  `transition_start + b_launch` (default `b_launch = morph_end = 12`). The
  incoming analysis region defaults to the first `analysis_beats` beats at
  `bpm_b`: `[b_start_time, b_start_time + L]`.
- Component pulse times on the timeline: a `RhythmicComponent` has
  `phase_seconds` (offset of a pulse from its analysis region start) and
  `period_ms`; pulses are `region.start + phase_seconds + k * period`, mapped
  through the track→timeline relation above. `rb-transition` does this and
  passes pulse-time lists to the sequencer for phase alignment.

Default stage layout for D = 16 s (all editable):

| Stage | Window (s) | What happens |
|---|---|---|
| 1 Establish outgoing | 0–3 | primary voice enters (entrance 0, fade-in 0.5) |
| 2 Introduce secondary | 3–5 | secondary enters (entrance 3) |
| 3 Morph | 5–12 | `morph_start = 5`, `morph_end = 12`; A gain 1.0→0.35 |
| 4 Establish incoming | 12–14 | B launches at 12 at native tempo; A fades to 0 by 14 |
| 5 Remove layer | 14–16 | both voices fade out (`exit` 16 / 15.5) |

Exports use `ExportConfig.origin`: `transition_start` (default: stem/MIDI
t = 0 is the transition start, i.e. Track A time `a_transition_time`) or
`audition_start`. All stems share the origin and the same length. The manifest
JSON explains where to place them.

## 3. Master clock and scheduling (rb-sequencer)

For a voice with frequencies `freq_a → freq_b`, virtual BPM `bpm_a → bpm_b`
and morph curve `c`, the morph progress is
`p(t) = c(clamp((t - morph_start_abs) / (morph_end_abs - morph_start_abs)))`
(0 before the morph, 1 after). Instantaneous values: `f(t) = fa + (fb - fa) p(t)`,
`bpm(t)` likewise. The master phase `Φ(t) = ∫ f(τ) dτ` (pulses) is tabulated
with `rb_core::morph::PhaseTable` (1 ms trapezoidal; exact for linear). For the
linear curve it equals `fa t + (fb - fa) t² / (2D)` over the morph window.

Cycles: cycle `c` starts at phase `Φ_c`; its pattern is computed from the morph
state at the cycle start time (`K = max(1, round(f · 240 / bpm))`, `N = max(16, K)`
for AutoEuclidean; other `RhythmSpec`s as documented in core). The cycle ends at
phase `Φ_c + K_c` (so its duration is `K/f` for constant `f`). Step `i` fires when
`Φ(t)` crosses `Φ_c + K_c · i / N_c`. Because `Φ` is monotonic and patterns only
change at cycle boundaries there are no double triggers, no missing steps and
no phase resets. Swing delays odd steps by `swing · step/2`; timing variation is a
seeded jitter. `auto_phase` starts cycle 0 on the first Track A **beat** at or after the grid
start (the bridge's first virtual bar then coincides with A's beat grid; the
component's own pulses are the fallback when no beat grid is known). The
optional end correction warps all step times by `δ · smoothstep(u(t))`
(|δ| ≤ 0.5 pulse, `u` = position inside the morph window) so the first pulse
after the morph, and with it the final cycles, land on Track B's pulses.

The sequencer first builds a **grid** (`build_grid`): the cycles with their
resolved patterns and the exact time of every step. `voice_from_grid` emits the
owning voice's events from it. A locked counter voice (`counter_from_grid`)
uses the very same step times with `K2 = max(1, round(K1 · ratio))` and its own
rotation, so the two voices interlock sample-accurately. An independent counter
voice gets its own grid (own clock, spec and phase).

Output: `VoiceEvents { voice, events: Vec<NoteEvent>, cycles: Vec<CycleInfo> }`.
`CycleInfo` is what the UI draws (pattern, K, N, rotation, start, duration, f,
bpm, progress). The displayed pattern at time t is the cycle containing t.

## 4. Crate APIs (minimum surface)

### rb-core
Types: `AudioBuffer`, `RbError`, `Rng`, `Curve`, `MorphSpec/MorphState/PhaseTable`,
subdivision/ratio/phrase helpers, `Band`, `RhythmicComponent`, `Pattern/Step`,
`NoteEvent`, `CycleInfo`, `VoiceEvents`, `AnalysisResult` family,
`Relationship`, `Candidate`, `TransitionConfig` family, `TransitionPlan`,
`ExportConfig`, `Envelope`. See the source — it is documented.

### rb-rhythm
```rust
pub fn bjorklund(pulses: u32, steps: u32) -> RbResult<Vec<bool>>;      // identical to Tidal/Strudel `bjork`
pub fn euclidean(pulses: u32, steps: u32, rotation: i32) -> RbResult<Pattern>;   // rotation moves the pattern right
pub fn rotate(pattern: &Pattern, rotation: i32) -> Pattern;
pub fn straight(pulses: u32) -> Pattern;                               // N = K
pub fn polymetric(pulses: u32, steps: u32, beats: f64) -> RbResult<Pattern>;
pub fn presets() -> Vec<EuclidPreset>;                                 // E(3,8), E(5,8), E(7,12), ...
pub fn apply_accents(pattern: &mut Pattern, mode: AccentMode, steps_per_beat: f64);
pub fn counter_pulses(primary_pulses: u32, ratio: Ratio) -> u32;
pub fn actual_ratio(primary_pulses: u32, counter_pulses: u32) -> f64;
pub fn extracted_pattern(onsets: &[f64], period_start: f64, period_len: f64, steps: u32) -> Pattern;
pub fn resample_pattern(pattern: &Pattern, steps: u32) -> Pattern;     // keeps pulse positions
pub fn best_rotation(pattern: &Pattern, cycle_start: f64, cycle_len: f64, pulse_times: &[f64]) -> i32;
pub fn pattern_similarity(a: &Pattern, b: &Pattern) -> f64;
pub struct PatternContext { pub extracted_a: Option<Pattern>, pub extracted_b: Option<Pattern>, pub custom: Option<Pattern>, pub bar_beats: f64 }
pub struct ResolvedPattern { pub pattern: Pattern, pub pulses: u32, pub steps: u32, pub rotation: i32, pub frequency_hz: f64, pub cycle_pulses: u32 }
pub fn resolve_pattern(spec: &RhythmSpec, state: &MorphState, voice: &VoiceConfig, ctx: &PatternContext) -> RbResult<ResolvedPattern>;
```

### rb-sequencer
```rust
pub struct VoiceClock { .. }   // VoiceClock::new(&MorphSpec, morph_window); progress_at/state_at/freq_at/bpm_at/phase_at(t), time_at_phase(φ)
pub struct GridRequest { pub voice: VoiceId, pub config: VoiceConfig, pub morph: MorphSpec, pub morph_window: (f64, f64),
                         pub grid_window: (f64, f64), pub align_start: Vec<f64>, pub align_end: Vec<f64>,
                         pub context: PatternContext, pub end_phase_correction: bool }
pub struct GridCycle { pub info: CycleInfo, pub step_times: Vec<f64> }          // steps + 1 entries
pub struct Grid { pub voice: VoiceId, pub cycles: Vec<GridCycle>, pub clock: VoiceClock, pub anchor: f64, pub end_correction_seconds: f64 }
pub fn build_grid(req: &GridRequest) -> RbResult<Grid>;
pub fn voice_from_grid(grid: &Grid, cfg: &VoiceConfig, voice: VoiceId, window: (f64, f64), seed: u64) -> RbResult<VoiceEvents>;
pub struct CounterScheduleRequest { pub config: VoiceConfig, pub ratio: Ratio, pub rotation: i32, pub window: (f64, f64), pub seed: u64, pub context: PatternContext }
pub fn counter_from_grid(grid: &Grid, req: &CounterScheduleRequest) -> RbResult<VoiceEvents>;
pub fn schedule_voice(req: &VoiceScheduleRequest) -> RbResult<VoiceEvents>;      // build_grid + voice_from_grid
pub fn component_click_events(pulse_times: &[f64], window: (f64, f64), voice: VoiceId, note: u8, velocity: u8) -> Vec<NoteEvent>;
pub fn morph_table(clock: &VoiceClock, t0: f64, t1: f64, step: f64) -> Vec<MorphSample>;
pub fn check_continuity(events: &VoiceEvents) -> RbResult<()>;                   // used by tests, the CLI and the UI
pub fn average_frequency(events: &VoiceEvents, t0: f64, t1: f64) -> f64;
```

### rb-synthesis
```rust
pub fn render_voice(events: &VoiceEvents, cfg: &VoiceConfig, sample_rate: u32, total_seconds: f64) -> AudioBuffer; // stereo
pub fn render_one_shot(instr: &InstrumentSpec, pitch: u8, velocity: u8, sample_rate: u32) -> AudioBuffer;
pub fn mix_into(dst: &mut AudioBuffer, src: &AudioBuffer, offset_seconds: f64, gain: f32);
pub fn apply_envelope(buf: &mut AudioBuffer, env: &Envelope, time_offset: f64);
pub fn soft_limit(buf: &mut AudioBuffer);
pub mod demo { pub fn track_a(bpm: f64, seconds: f64, sample_rate: u32) -> AudioBuffer; pub fn track_b(..) -> AudioBuffer; pub fn known_components_a(bpm) -> Vec<RhythmicComponent>; pub fn known_components_b(bpm) -> Vec<RhythmicComponent>; }
pub struct RenderedBridge { pub primary: AudioBuffer, pub secondary: AudioBuffer, pub combined: AudioBuffer }
pub fn render_plan(plan: &TransitionPlan, sample_rate: u32) -> RenderedBridge;
pub fn audition_mix(plan, bridge: &RenderedBridge, track_a: Option<&AudioBuffer>, track_b: Option<&AudioBuffer>, mode: MixMode, sample_rate) -> AudioBuffer;
```

### rb-audio
```rust
pub fn load_audio(path: &Path) -> Result<AudioBuffer, RbError>;   // hound first, symphonia fallback
pub fn to_mono(buf: &AudioBuffer) -> AudioBuffer;
pub fn resample(buf: &AudioBuffer, target_rate: u32) -> Result<AudioBuffer, RbError>;
pub fn slice(buf: &AudioBuffer, start_s: f64, end_s: f64) -> AudioBuffer;
pub fn overview(buf: &AudioBuffer, bins: usize) -> Vec<[f32; 2]>;   // min,max per bin (mono)
pub struct Player { .. }  // new() -> Result; load(Arc<AudioBuffer>) (resamples to device rate if needed); play/pause/stop/seek/set_loop/set_gain; position_samples() (AtomicU64); is_playing(); sample_rate(); duration_seconds()
pub fn band_filter(buf: &AudioBuffer, low_hz: f64, high_hz: f64) -> AudioBuffer;  // 2nd-order biquads, for "filtered preview"
```

### rb-analysis
```rust
pub struct AnalysisParams { pub sample_rate: u32 /*22050*/, pub fft_size: usize /*2048*/, pub hop: usize /*256*/, pub bands: Vec<Band>, pub min_hz: f64 /*0.5*/, pub max_hz: f64 /*20*/, pub window_seconds: f64 /*12*/, pub window_overlap: f64 /*0.5*/, pub max_components_per_band: usize }
pub fn analyze_region(buf: &AudioBuffer, region: Region, source: SourceRef, params: &AnalysisParams, progress: &dyn Fn(f32)) -> Result<AnalysisResult, RbError>;
pub fn stft(mono: &[f32], fft_size, hop) -> Spectrogram;  pub fn band_envelopes(..); pub fn onset_peaks(..); pub fn periodicity(envelope, frame_rate, params) -> RhythmSpectrum + peaks; pub fn estimate_bpm(..); pub fn chroma(..)
```
Hard requirements: silence/noise → `insufficient_rhythm = true` and no confident
components; synthetic click trains at known frequencies in different bands are
detected within 1 %; harmonics of the same pulse are flagged (`harmonic_of`);
44.1 k and 48 k inputs give the same frequencies.

### rb-transition
```rust
pub fn relationships(a: &AnalysisResult, b: &AnalysisResult, bpm_a: f64, bpm_b: f64) -> Vec<Relationship>;
pub fn generate_candidates(a, b, base: &TransitionConfig, opts: &CandidateOptions) -> Vec<Candidate>;   // 3–5 distinct
pub fn compose(config: &TransitionConfig, a: Option<&AnalysisResult>, b: Option<&AnalysisResult>, track_a_len: Option<f64>, track_b_len: Option<f64>) -> Result<TransitionPlan, RbError>;
pub fn known_demo_analyses(bpm_a, bpm_b) -> (AnalysisResult, AnalysisResult);   // from rb-synthesis::demo known components
```

### rb-export
```rust
pub fn midi_bytes(voice: &VoiceEvents, cfg: &VoiceConfig, opts: &MidiExportOptions) -> Result<Vec<u8>, RbError>;
pub fn midi_combined(plan, opts) -> Result<Vec<u8>, RbError>;
pub fn write_wav(buf: &AudioBuffer, path, bits: u16) -> Result<(), RbError>;
pub fn export_bundle(plan, bridge: &RenderedBridge, audition: Option<&AudioBuffer>, dir, cfg: &ExportConfig) -> Result<ExportReport, RbError>;  // writes Bridge_01_Primary.{mid,wav}, Bridge_02_Counter.{mid,wav}, Bridge_Combined.{mid,wav}, bridge_manifest.json, plan.json, strudel/
pub fn strudel_code(plan: &TransitionPlan, opts: &StrudelOptions) -> String;
```

### rb-ffi (C ABI)
```c
void*    rb_engine_new(void);
void     rb_engine_free(void* e);
char*    rb_engine_command(void* e, const char* json_utf8);  // returns JSON; free with rb_string_free
void     rb_string_free(char* s);
uint64_t rb_transport_position(void* e);      // samples at rb_transport_sample_rate
double   rb_transport_seconds(void* e);
uint32_t rb_transport_sample_rate(void* e);
int32_t  rb_transport_is_playing(void* e);
double   rb_transport_duration(void* e);
```
Command protocol: request `{"cmd": "<name>", ...}`; response `{"ok": true, "result": ...}`
or `{"ok": false, "error": "..."}`. Long operations return `{"job": <u32>}`;
poll with `{"cmd":"job_status","job":n}` → `{"state":"running"|"done"|"error","progress":0..1,"message":""}`.
Commands (minimum): `version`, `set_demo {bpm_a,bpm_b,seconds?}`,
`load_track {track:"a"|"b", path}` (job), `track_info {track}`,
`analyze {track, region?: [s,e], mode?: "auto"|"known"}` (job), `analysis {track}`,
`components {track}`, `relationships`, `generate_candidates {mode?}`, `candidates`,
`select_candidate {id}`, `get_config`, `set_config {config}` (recomposes + re-renders current mix),
`plan` (events, cycles, morph table, markers), `render {mix}` with mix ∈
`track_a|track_b|crossfade|primary|secondary|bridge|full`, `play`, `pause`, `stop`,
`seek {seconds}`, `set_loop {enabled,start,end}`, `set_gain {db}`, `transport`,
`audition_component {track, component_id, mode:"click"|"filtered", seconds}`,
`export {dir, config?}` → file list, `export_strudel {dir}`, `demo_presets`,
`waveform {track, bins}`, `clean_caches`.

### rb-cli
`rb-cli demo [--bpm-a 120] [--bpm-b 170] [--mode known|auto] [--out dir]`,
`rb-cli analyze <wav> [--start --end]`, `rb-cli bridge --a <wav> --b <wav> [--out dir] [--candidate n]`,
`rb-cli render --config plan.json --out dir`, `rb-cli strudel ...`.

## 5. Flutter app (`app/`)

`lib/engine/` — `rb_ffi.dart` (bindings), `engine.dart` (`EngineController`
ChangeNotifier: config, analyses, plan, candidates, transport; heavy commands
run via `Isolate.run`), `transport_clock.dart` (Ticker → position notifier).
`lib/model/` — Dart mirrors of the JSON (plain classes + fromJson/toJson).
`lib/panels/` — one widget per panel; `lib/painters/` — CustomPainters.
Layout: top transport; left source tracks; centre circular + linear + morph;
right controls; bottom timeline + "Bridge out" (tabs: MIDI out & LEDs,
candidates, export). Dark theme. Colours:
Track A cyan `#38BDF8`, Track B purple `#A78BFA`, primary teal `#2DD4BF`,
secondary amber `#FBBF24`.

**LEDs and MIDI out.** `rb_transition::led_lanes(plan)` gives eight lanes:
1 the bridge, 2 and 3 the outgoing and incoming references (as played, after
gating), 4–8 Euclidean E(p, N) on the bridge's own grid (same N, cycle origin
and step) during the bridge window, with p ≈ ¼, ½, ¾, ⅓, ⅔ of N (distinct, not
k) and each rotated a further eighth of a cycle. The app's LEDs light while
the transport is inside a lane's hit (at least 60 ms), so they always show the
real events, MIDI or not. With an output open (`set_midi`), `rb-midi` sends
each lane on its own note on one channel (default 10; GM drum notes 36, 38,
42, 46, 39, 37, 49, 51): a 1 ms thread follows the player's sample position,
releases every note on seek, loop or stop, and sends All Notes Off on close.
Outputs are CoreMIDI destinations or a virtual source "Rhythmic Bridge".
FFI: `lanes`, `midi_status`, `set_midi {port|null, channel, notes}`.

## 6. Exports

- MIDI: PPQN 960; per-voice files + combined format-1 file. Timing modes:
  `fixed_host_tempo {bpm}` (beat = t·bpm/60, one tempo meta event),
  `tempo_map {points}` (integrate tempo; tempo meta events written), and
  `absolute_audio` (no MIDI; stems carry the timing). Pitched voices use their
  notes; percussion voices use the configured MIDI note (default 36/42).
- WAV: stereo 24-bit 48 kHz default; identical origin and length; soft limiter
  only on the audition mix, never on stems; no per-stem normalisation.
- Ducking (`config.ducking`): Track A (in the `full` and `track_a_bridge`
  audition mixes) and Track B (in `full` and `track_b_bridge`) pass through a
  sidechain compressor keyed by the bridge stem they are heard with (peak detector, attack/release, 5 ms lookahead; reduction
  `(level − threshold)·(1 − 1/ratio)` dB capped at `depth_a_db` or `depth_b_db`; detector settings are shared). It
  is applied in the mix only, so stems and the source files are unchanged. Off
  by default (both depths 0).
- Strudel: `bridge.strudel.js` with one `stepcat([seconds, pattern], ...)` per
  voice (weights are real seconds, `.slow(total)`, `setcpm(60)` so a cycle is a
  second). Every cycle is an explicit `.struct("x ~ x x ...")` derived from the
  plan's events when the voice window clips it; complete Euclidean cycles are
  written as `euclidRot(k, n, r)` (Strudel's Bjorklund and rotation convention
  were verified against its source and match `rb-rhythm`). One
  variant uses built-in synths, one the exported one-shot samples
  (`strudel/samples/<sound>/<sound>.wav`, served by `npx @strudel/sampler`).
- Klang Studio: `klang/Bridge_Sequence.k`, a self-playing Stereo::Effect with
  the event timeline baked in (see `integrations/klang/README.md`).
