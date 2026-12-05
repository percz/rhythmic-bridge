export const meta = {
  name: 'rb-engine-wave1b',
  description: 'Finish the interrupted analysis, synthesis and export crates and review all four independent engine crates',
  phases: [
    { title: 'Implement', detail: 'finish synthesis, analysis, export (audio already done)' },
    { title: 'Review', detail: 'adversarial review, extra tests and fixes per crate' },
  ],
}

const ROOT = '/Users/alan/Documents/CodeSpace/RhythmicBridge'
const ENGINE = ROOT + '/engine'

const PREAMBLE = `You are implementing one part of the Rhythmic Bridge engine, a Rust workspace at ${ENGINE} (project root ${ROOT}). Rhythmic Bridge generates a new rhythmic layer (two "bridge voices") that morphs from being compatible with an outgoing track to being compatible with an incoming track, without ever modifying the original tracks.

FIRST read, in this order: ${ROOT}/CLAUDE.md, ${ROOT}/docs/ARCHITECTURE.md, and EVERY file in ${ENGINE}/core/src/ (rb-core is the shared contract: use its types exactly; never duplicate them).

Rules:
- Only create or modify files inside your own crate directory (its Cargo.toml and src/). Never edit rb-core or any other crate. If rb-core is missing something you truly need, define it locally in your crate and say so in your report.
- No Python, ever. No network access. Deterministic output: all randomness through rb_core::Rng with a seed.
- Other agents are building the other crates concurrently in the same workspace and share the cargo target directory. "Blocking waiting for file lock on build directory" is normal: wait for it. Do not run cargo on the whole workspace; always use -p <crate>.
- From ${ENGINE} run: cargo test -p <crate>  and  cargo clippy -p <crate> --all-targets -- -D warnings. Finish with both clean (zero warnings in your crate, including cargo's "unused dependency" warnings: remove unused deps from your Cargo.toml).
- Library code never panics on user input (empty buffers, zero/NaN/huge values, empty event lists): return rb_core::RbError. Every public item gets a /// doc comment.
- When unsure of a dependency's API, read its source under ~/.cargo/registry/src/*/<crate>-<version>/ (it is already downloaded) rather than guessing.
- Tests must be fast (whole crate under 10 s in dev profile).
- Your final output is parsed as data, not read by a human: fill the structured fields accurately. Give exact public signatures in api_summary. Do not claim tests pass unless you ran them and saw the result.

`

const IMPL_SCHEMA = {
  type: 'object',
  properties: {
    crate: { type: 'string' },
    api_summary: { type: 'string', description: 'Exact public API: every pub fn/struct/enum with signature, grouped by module' },
    files: { type: 'array', items: { type: 'string' } },
    tests_passed: { type: 'boolean' },
    test_summary: { type: 'string', description: 'e.g. "41 passed, 0 failed, 1.8 s"' },
    clippy_clean: { type: 'boolean' },
    limitations: { type: 'array', items: { type: 'string' } },
    notes_for_integrators: { type: 'string', description: 'What rb-transition / rb-ffi / rb-cli authors must know to call this crate correctly' },
  },
  required: ['crate', 'api_summary', 'tests_passed', 'test_summary', 'limitations', 'notes_for_integrators'],
}

const REVIEW_SCHEMA = {
  type: 'object',
  properties: {
    crate: { type: 'string' },
    issues: {
      type: 'array',
      items: {
        type: 'object',
        properties: {
          title: { type: 'string' },
          severity: { type: 'string', description: 'critical | major | minor' },
          fixed: { type: 'boolean' },
          notes: { type: 'string' },
        },
        required: ['title', 'severity', 'fixed'],
      },
    },
    tests_passed: { type: 'boolean' },
    test_summary: { type: 'string' },
    clippy_clean: { type: 'boolean' },
    api_changes: { type: 'array', items: { type: 'string' } },
    remaining_concerns: { type: 'array', items: { type: 'string' } },
    api_summary: { type: 'string', description: 'The FINAL exact public API after your fixes (signatures), so integrators can rely on it' },
  },
  required: ['crate', 'issues', 'tests_passed', 'test_summary', 'api_summary'],
}

const CRATES = [
  {
    key: 'rhythm-sequencer',
    crates: 'rb-rhythm and rb-sequencer',
    dir: 'engine/rhythm and engine/sequencer',
    brief: `Implement BOTH crates rb-rhythm (${ENGINE}/rhythm) and rb-sequencer (${ENGINE}/sequencer). You own both because the sequencer depends on the rhythm crate. Replace the placeholder lib.rs files.

## rb-rhythm (${ENGINE}/rhythm/src/): lib.rs, bjorklund.rs, patterns.rs, counter.rs, extracted.rs, align.rs
Required API (exact):
- pub fn bjorklund(pulses: u32, steps: u32) -> RbResult<Vec<bool>> : E(k,n) evenly distributed with a pulse at index 0 when k > 0 (the formulation "step i is a pulse iff floor((i+1)*k/n) != floor(i*k/n)" rotated so that index 0 is a pulse is acceptable, as is the recursive Bjorklund algorithm). Must give E(3,8)="x..x..x.", E(5,8)="x.xx.xx.", E(7,16)="x.x.x.x.x.x.x...", E(12,16)="xxx.xxx.xxx.xxx.", E(5,16)="x..x..x..x..x...", E(0,n) all off, E(n,n) all on. Validate 0 <= pulses <= steps and 1 <= steps <= 128, else RbError::InvalidParameter.
- pub fn euclidean(pulses: u32, steps: u32, rotation: i32) -> RbResult<Pattern> with kind PatternKind::Euclidean{pulses,steps,rotation}. Positive rotation moves the pattern RIGHT by that many steps (out[(i + rotation) mod n] = base[i]). Any i32 rotation is valid (reduce mod n).
- pub fn rotate(pattern: &Pattern, rotation: i32) -> Pattern (same rule; keeps kind, adds to the rotation field for Euclidean kind).
- pub struct EuclidPreset { pub name: String, pub pulses: u32, pub steps: u32 } and pub fn presets() -> Vec<EuclidPreset> containing E(3,8), E(5,8), E(7,12), E(5,16), E(7,16), E(11,16), E(12,16) plus E(2,5), E(3,7), E(4,9), E(9,16), E(13,24).
- pub fn counter_pulses(primary_pulses: u32, ratio: Ratio) -> u32  = max(1, round(K1 * ratio.value())); pub fn actual_ratio(primary_pulses: u32, counter_pulses: u32) -> f64.
- pub fn straight(pulses: u32) -> Pattern : all steps active, kind Straight{pulses}.
- pub fn polymetric(pulses: u32, steps: u32, beats: f64) -> RbResult<Pattern> : Euclidean distribution with kind Polymetric{pulses,steps,beats}.
- pub fn extracted_pattern(onsets: &[f64], period_start: f64, period_len: f64, steps: u32) -> Pattern : fold onsets modulo period_len (relative to period_start) into "steps" bins (nearest bin, wrapping), weight per bin = count / max count; active if weight >= 0.4, accent if weight >= 0.85, Step.velocity = weight; kind Extracted{component_id: String::new()} (caller sets the id). Empty onsets or steps==0 → pattern with "steps" inactive steps.
- pub fn apply_accents(pattern: &mut Pattern, mode: AccentMode, steps_per_beat: f64) : None clears all accents; CycleStart accents the first active step only; Beats accents active steps whose index is a multiple of max(1, round(steps_per_beat)); Alternate accents every other active step (the 1st, 3rd, ...).
- pub fn best_rotation(pattern: &Pattern, cycle_start: f64, cycle_len: f64, pulse_times: &[f64]) -> i32 : rotation in 0..n maximising the number of active steps within ±(step_len/4) of a reference pulse (reference pulses are absolute seconds; use only those inside [cycle_start, cycle_start+cycle_len), mapped to fractional step positions). 0 if nothing applies.
- pub fn pattern_similarity(a: &Pattern, b: &Pattern) -> f64 in 0..1 (resample the shorter to the longer by nearest index; Jaccard of active steps; 1.0 for two empty patterns).
- pub struct PatternContext { pub extracted_a: Option<Pattern>, pub extracted_b: Option<Pattern>, pub custom: Option<Pattern>, pub bar_beats: f64 } with Default (bar_beats 4.0).
- pub struct ResolvedPattern { pub pattern: Pattern, pub pulses: u32, pub steps: u32, pub rotation: i32, pub frequency_hz: f64, pub cycle_pulses: u32 } where cycle_pulses is the number of master-phase pulses one cycle spans (normally == pulses, see Extracted/Custom).
- pub fn resolve_pattern(spec: &RhythmSpec, state: &MorphState, voice: &VoiceConfig, ctx: &PatternContext) -> RbResult<ResolvedPattern> with rules:
  * AutoEuclidean: K = state.pulses, N = state.steps; then voice.steps_override replaces N and voice.pulses_override replaces K (K clamped to N). frequency = state.frequency_hz. cycle_pulses = K.
  * FixedEuclidean{pulses,steps,rotation}: as given (validate), frequency = state.frequency_hz, cycle_pulses = pulses.
  * EuclideanMorph{start,end}: K = round(lerp(start.pulses,end.pulses,p)), N = round(lerp(steps)), rotation = round(lerp(rotation)), p = state.progress; K clamped to N; frequency = state.frequency_hz; cycle_pulses = K.
  * Extracted{track,steps}: use ctx.extracted_a (track A) or ctx.extracted_b, resampled to "steps" steps by nearest index; RbError::NotFound if absent. pulses = active count; cycle_pulses = state.pulses (the extracted bar is played over one virtual bar of the morph); frequency = state.frequency_hz.
  * Straight: K = N = state.pulses (all active), frequency = state.frequency_hz, cycle_pulses = K.
  * Subdivision{per_beat}: frequency = per_beat * state.bpm / 60; K = N = max(1, round(per_beat * ctx.bar_beats)); cycle_pulses = K.
  * Polymetric{pulses,steps,beats}: pattern = polymetric(); cycle_len = beats * 60 / state.bpm; frequency = pulses / cycle_len; cycle_pulses = pulses.
  * Custom: ctx.custom, else voice.custom_pattern, else RbError::NotFound; pulses = active count; cycle_pulses = max(1, active count) unless the pattern is empty (then state.pulses); frequency = state.frequency_hz.
  Afterwards: add voice.rotation (rotate), then apply_accents(voice.accent_mode, steps_per_beat = N / ctx.bar_beats).

## rb-sequencer (${ENGINE}/sequencer/src/): lib.rs, clock.rs, schedule.rs, counter.rs, clicks.rs, checks.rs
- pub struct VoiceClock built by VoiceClock::new(spec: &MorphSpec, morph_window: (f64, f64)) -> VoiceClock where morph_window is ABSOLUTE audition-timeline seconds (start, end). Methods: progress_at(t) = spec.curve.eval(clamp((t-start)/(end-start),0,1)) (0 before start, 1 at/after end; if end <= start then 0 before start and 1 from start), state_at(t) -> MorphState (= spec.state_at_progress(progress_at(t))), freq_at(t), bpm_at(t), phase_at(t) and time_at_phase(phase). Build the phase with rb_core::PhaseTable::build(start, end, 0.001, |t| freq_at(t)); the table extrapolates linearly with the end frequencies outside the window, so phase_at works for any t (phase 0 at morph start; negative before). Also pub fn spec(&self) -> &MorphSpec and morph_window().
- pub struct VoiceScheduleRequest { pub voice: VoiceId, pub config: VoiceConfig, pub morph: MorphSpec, pub morph_window: (f64,f64), pub window: (f64,f64) /* absolute entrance..exit */, pub pulse_times_a: Vec<f64>, pub pulse_times_b: Vec<f64>, pub context: rb_rhythm::PatternContext, pub end_phase_correction: bool, pub seed: u64 }
- pub fn schedule_voice(req: &VoiceScheduleRequest) -> RbResult<VoiceEvents>. Algorithm:
  1. t0 = window.0. If config.auto_phase and pulse_times_a is non-empty: let period = 1/morph.freq_a; find the first pulse p >= window.0; t0 = window.0 + ((p - window.0) mod period) (so cycle 0 starts on the source grid, at most one period late). Then t0 += config.phase_offset.fract() * state_at(t0).cycle_duration.
  2. Cycle loop while cycle_start < window.1 (hard cap 100000 cycles and 200000 events → RbError::Other): state = clock.state_at(cycle_start); resolved = rb_rhythm::resolve_pattern(&config.rhythm, &state, &config, &req.context)?; phase_start = clock.phase_at(cycle_start). If resolved.frequency_hz is within 1e-9 of state.frequency_hz (the spec follows the master clock) then cycle_end = clock.time_at_phase(phase_start + resolved.cycle_pulses) and step i fires at clock.time_at_phase(phase_start + resolved.cycle_pulses * i / N) (phase-continuous: the frequency may change inside the cycle). Otherwise (Subdivision/Polymetric) cycle_end = cycle_start + resolved.cycle_pulses / resolved.frequency_hz and steps are linear inside the cycle. Require cycle_end > cycle_start + 1e-6 else RbError::Other.
     Swing: odd steps delayed by config.swing * 0.5 * step_duration. Timing variation: + rng.gaussian() * timing_variation_ms/1000, clamped to ±0.4*step_duration (rng = Rng::new(seed ^ voice-specific constant)). Emit an event for each ACTIVE step whose (final) time is inside [window.0, window.1).
     Velocity: v = velocity_min + (velocity - velocity_min) * step.velocity; if step.accent: v += accent_strength * (127 - v); fades: multiply by the linear fade gain (ramp 0→1 over fade_in after window.0, 1→0 over fade_out before window.1); round, clamp 1..127. Note: PitchSpec::Fixed{note} → note; Percussion{note} → note; Arpeggio{root,scale,octaves,pattern} → the scale notes (rb_core::scale_intervals; unknown scale → minor) across max(1,octaves) octaves from root, advancing one note per emitted event: Up, Down, UpDown (bounce without repeating the ends), Random (rng). Duration: NoteLength::Fraction{value} → value * step_duration; Seconds{value} → value; min 0.005 s.
     Push CycleInfo{voice, index, start: cycle_start, duration: cycle_end - cycle_start, pattern: resolved.pattern, pulses: resolved.pulses, steps: N, rotation: resolved.rotation, frequency_hz: resolved.frequency_hz, virtual_bpm: state.bpm, progress: state.progress, phase_start}. Cycles are recorded even when the window clips their events; include the cycle that contains window.1 so the UI can draw it.
  3. End-phase correction when req.end_phase_correction && !pulse_times_b.is_empty() && the spec follows the master clock: take the first emitted event at or after morph_window.1 (if none, skip), find the nearest pulse in pulse_times_b, delta = pulse - event_time; if |delta| <= 0.5 / morph.freq_b apply to EVERY event and cycle boundary time t: t += delta * s where s = smoothstep(clamp((t - morph_window.0)/(morph_window.1 - morph_window.0))) (so nothing before the morph moves, everything after moves by delta). Recompute cycle durations from the shifted boundaries; keep events sorted. Document that this is at most a half-pulse warp spread over the morph.
  4. Return VoiceEvents sorted by time, cycles sorted by index. Validate config (config.validate) and that window.1 >= window.0 (else RbError::InvalidParameter).
- pub struct CounterScheduleRequest { pub config: VoiceConfig, pub ratio: Ratio, pub rotation: i32, pub window: (f64,f64), pub seed: u64, pub bar_beats: f64 }
- pub fn schedule_locked_counter(primary: &VoiceEvents, req: &CounterScheduleRequest) -> RbResult<VoiceEvents>: for every primary cycle that overlaps the window: K2 = rb_rhythm::counter_pulses(cycle.pulses, ratio).min(cycle.steps).max(1); pattern = euclidean(K2, cycle.steps, req.rotation + config.rotation)? then apply_accents(config.accent_mode, steps/bar_beats); step times on the SAME grid as the primary: cycle.start + i * cycle.duration / steps (plus the counter's own swing/jitter); velocities, notes, durations and fades as in schedule_voice; events only inside the window; CycleInfo copied from the primary cycle with voice=Secondary and the new pattern/pulses/rotation. If config.rhythm is not AutoEuclidean the counter still uses this locked grid but resolves its pattern via resolve_pattern with a MorphState rebuilt from the cycle (pulses, steps, frequency, bpm, progress) — document this.
- pub fn component_click_events(pulse_times: &[f64], window: (f64,f64), voice: VoiceId, note: u8, velocity: u8) -> Vec<NoteEvent> (duration 0.03, cycle 0, step = running index).
- pub fn morph_table(clock: &VoiceClock, t0: f64, t1: f64, step: f64) -> Vec<MorphSample> (one sample every "step" seconds, inclusive of t1; phase from clock.phase_at).
- pub fn check_continuity(events: &VoiceEvents) -> RbResult<()>: error if cycles are not contiguous (|start[i+1] - end[i]| > 1e-6), any cycle duration <= 0, cycles out of order, events unsorted, two events closer than 1 ms, or an event time outside [first cycle start - 1e-6, last cycle end + 1e-6].
- pub fn average_frequency(events: &VoiceEvents, t0: f64, t1: f64) -> f64 (events per second inside the window).

Tests that MUST exist and pass: exact Euclid strings above; rotation direction; invalid params; counter_pulses(12, Ratio{2,3}) == 8 and actual_ratio; extracted_pattern folding; best_rotation; the demo schedule: TransitionConfig::default() with MorphSpec::new(120, 170, 6.0, 170*2/60), window (8, 24), morph_window (13, 20), pulse_times_a = every 0.5 s from 0.0 (so t0 stays 8.0 with auto_phase): the first cycles are E(12,16) lasting 2.0 s, the last cycle is E(8,16) lasting 8/5.6667 ≈ 1.4118 s; check_continuity passes; average_frequency over (8, 12) within 2 % of 6 Hz and over (21, 24) within 2 % of 5.6667 Hz; with Curve::Linear the clock's phase_at(20) - phase_at(13) equals rb_core::morph::phase_linear(6.0, 5.6667, 7, 7) within 1e-6; bpm_b = 180 makes the final cycle E(8,16) at 6.0 Hz (different cycle duration); two runs with the same seed are identical, timing_variation_ms = 5 changes times but stays deterministic; auto_phase: with pulse_times_a offset by 0.2 s the first cycle starts at 8.2; locked counter shares cycle boundaries and K2 == round(K1*2/3); Straight gives N == K; swing delays odd steps; end-phase correction moves the first post-morph event onto a B pulse within 1 ms and continuity still holds; morph_table monotonic phase.`,
    requirements: [
      'Canonical Euclidean strings E(3,8)=x..x..x., E(5,8)=x.xx.xx., E(7,16)=x.x.x.x.x.x.x..., E(12,16)=xxx.xxx.xxx.xxx.',
      'Rotation direction consistent between euclidean(), rotate() and the rotation field; any i32 rotation accepted',
      'Phase continuity: cycles contiguous, no double triggers, no missing steps at pattern changes, no phase resets (check_continuity) across the whole 120→170 demo and for Smoothstep/Stepped/Keyframes curves',
      'Average pulse rate equals the intended frequency at both ends and the phase integral matches the closed form for the linear curve',
      'Changing either BPM changes the bridge parameters (K, N, cycle duration)',
      'Deterministic for a seed; swing/jitter/fades/velocity/arpeggio/note length rules exactly as specified',
      'Locked counter rhythm shares the grid and K2 = max(1, round(K1 * ratio)); actual ratio reported',
      'No panics for degenerate inputs: zero-length window, freq_a == freq_b, bpm_a == bpm_b, empty pulse lists, pulses_override > steps, custom pattern with no active steps, Extracted without context',
      'Timing: scheduling the 32 s demo takes well under 100 ms',
    ],
  },
  {
    key: 'synthesis',
    crates: 'rb-synthesis',
    dir: 'engine/synthesis',
    brief: `Implement rb-synthesis (${ENGINE}/synthesis/src/): lib.rs, envelope.rs (ADSR), filters.rs (RBJ biquad LP/HP/BP + one-pole), instruments.rs (one-shot generators), reverb.rs, render.rs (render_voice, mixing, audition mix, limiter), oneshot.rs, demo.rs (synthetic tracks + known components). Replace the placeholder lib.rs. Use rayon only if it clearly helps (otherwise remove it from Cargo.toml).

API (exact):
- pub fn render_voice(events: &VoiceEvents, cfg: &VoiceConfig, sample_rate: u32, total_seconds: f64) -> AudioBuffer : stereo buffer of ceil(total_seconds * sr) frames (grown to cover the last note's end + release + reverb tail if later). For each NoteEvent: synthesise the instrument one-shot (velocity 1..127 → amplitude (v/127)^1.5), pitch 440*2^((note-69)/12) for pitched kinds, sustain held for event.duration, placed at frame round(time*sr) and summed in. Then constant-power pan (cfg.pan, −1..1), gain rb_core::db_to_gain(cfg.gain_db), then reverb if cfg.instrument.reverb > 0 (Schroeder: 4 parallel feedback combs ≈ 29.7/37.1/41.1/43.7 ms with feedback 0.77 and one-pole damping, 2 series allpasses ≈ 5.0 and 1.7 ms g=0.7, right channel comb lengths +0.5 ms for width, wet = reverb, dry = 1 − 0.3*reverb). cfg.mute or !cfg.enabled → silent buffer of the full length. Empty events → silent. Never NaN.
- Instrument one-shots (InstrumentKind): Triangle (plain triangle, slight 1-pole lowpass at filter_hz), Sine, NoisePerc (white noise from Rng seeded per event → resonant bandpass at filter_hz with Q from resonance → ADSR), FmMetallic (carrier sin(2πft + index·env(t)·sin(2π·f·ratio·t)) with default inharmonic ratio, index = fm_index, highpass 800 Hz → ADSR), HiHat (sum of 6 square waves at 808-style ratios 1, 1.342, 1.2312, 1.6532, 1.9465, 2.3465 × 40 Hz (note is ignored) → highpass at filter_hz (2 biquads) → ADSR; event.duration > 0.12 s triples the decay, i.e. open-hat style), Click (1 ms noise burst + 2 kHz sine, 12 ms). ADSR: attack_ms linear to 1, decay_ms exponential-ish to sustain, hold sustain until event.duration from note start (if the duration ends before attack+decay, release starts then from the current level), release_ms exponential to −80 dB. pitch_env semitones decays to 0 over decay_ms (pitched kinds).
- pub fn render_one_shot(instr: &InstrumentSpec, note: u8, velocity: u8, sample_rate: u32) -> AudioBuffer : mono, dry (no reverb), duration = attack+decay+release (sustain 0 treated as a short 50 ms hold if sustain > 0), trimmed to the last sample above −80 dB, max 2 s; peak ≤ 0.95.
- pub fn mix_into(dst: &mut AudioBuffer, src: &AudioBuffer, offset_seconds: f64, gain: f32) -> RbResult<()> : adds src into dst starting at dst time offset_seconds (negative offset skips the start of src); mono src is upmixed to dst's channels; dst grows to fit; RbError::Audio if sample rates differ.
- pub fn apply_envelope(buf: &mut AudioBuffer, env: &Envelope, time_offset: f64) : multiplies each frame by env.value_at(t_buffer − time_offset) (an envelope defined relative to the transition start is applied with time_offset = transition_start).
- pub fn soft_limit(buf: &mut AudioBuffer) : smooth soft clip (linear below 0.8, tanh-shaped above, output peak ≤ 1.0).
- pub fn fade_edges(buf: &mut AudioBuffer, fade_seconds: f64) (short linear fades at start and end to avoid clicks when slicing).
- pub fn render_plan(plan: &TransitionPlan, sample_rate: u32) -> RenderedBridge : primary/secondary via render_voice with plan.config.primary/secondary (solo rule: if any bridge voice has solo, the others are rendered silent), total = plan.total_duration; combined = exact sum; all three buffers the SAME frame count; NO limiting on stems.
- pub fn audition_mix(plan: &TransitionPlan, bridge: &RenderedBridge, track_a: Option<&AudioBuffer>, track_b: Option<&AudioBuffer>, mode: MixMode, sample_rate: u32) -> RbResult<AudioBuffer> : stereo, at least plan.total_duration long. Track A buffer = the WHOLE track: timeline t ↔ A time t + a0 where a0 = plan.config.timeline.a_time_at_timeline_zero(Some(track_a.duration_seconds())), so mix_into(dst, track_a, −a0, 1.0); Track B: offset = plan.config.timeline.b_launch_abs() − plan.config.timeline.b_start_time. Modes: TrackA → A only, unity gain; TrackB → B only at its launch, unity; Crossfade → A and B as placed, with an equal-power crossfade over the morph window (A: cos ramp 1→0 over [morph_start_abs, morph_end_abs], B: sin ramp 0→1 over the same window, B silent before its launch), no bridge; Primary/Secondary/Bridge → only that stem (bridge = combined), no sources; Full → A with timeline.gain_a (apply_envelope with time_offset = transition_start), B with gain_b, plus bridge.combined. Mono tracks upmixed; RbError::Audio if a track's sample rate differs from sample_rate; missing tracks are simply absent. Truncate/extend to plan.total_duration (bridge tail may extend). soft_limit only here, never on stems.
- pub mod demo: pub fn track_a(bpm: f64, seconds: f64, sample_rate: u32) -> AudioBuffer; pub fn track_b(bpm: f64, seconds: f64, sample_rate: u32) -> AudioBuffer; pub fn known_components_a(bpm: f64, seconds: f64) -> Vec<RhythmicComponent>; pub fn known_components_b(bpm: f64, seconds: f64) -> Vec<RhythmicComponent>; pub const DEMO_PRESETS: [(f64, f64); 5] = [(120.0, 95.0), (120.0, 145.0), (120.0, 170.0), (120.0, 180.0), (120.0, 200.0)]; pub fn demo_track(track: TrackId, bpm, seconds, sample_rate).
  Track A (key A minor, loops every 4 bars, any bpm 60–220, stereo, peak ≤ 0.9): four-to-the-floor kick (sine with pitch sweep 160→45 Hz over 50 ms, 300 ms decay, light soft clip); clap on beats 2 and 4 (three 8 ms noise bursts 11 ms apart + 120 ms bandpassed noise tail ~1.3 kHz, slightly right); bass: eighth notes, two-bar pattern using A1/C2/E2/G2 (saw+square octave, resonant lowpass ~320 Hz with a short filter envelope, mono centre); triangle-wave synth playing EIGHTH-NOTE TRIPLETS (3 per beat = 6 Hz at 120 BPM) arpeggiating A3 C4 E4 A4 E4 C4 with 2 ms attack / 80 ms decay, panned slightly left with a subtle delay echo on the right; optional soft sustained pad at −20 dB. Every element's trigger times must be exactly on the grid (times from bpm) so known_components_a is truthful.
  Track B (170 BPM default, stereo, peak ≤ 0.9, loops every 2 bars): breakbeat-style drums on a 16-step bar: kick at steps 0 and 10 (bar 2: also 13), snare at 4 and 12 (bar 2: also 15 as a ghost), closed hi-hats at every EVEN step (straight eighths → 2 per beat = 5.667 Hz at 170), open hat at step 14 (longer decay); snare = noise burst + 180 Hz sine body; bass: a DIFFERENT sequence from A, e.g. D2 D2 F2 D2 A1 C2 D2 (eighth-note positions with rests), two detuned saws → lowpass 400 Hz; secondary synth: a straight EIGHTH-NOTE stab pattern (2 per beat) alternating D4 F4 A4 D5 with a short FM/square pluck (so a strong 5.667 Hz 'synth sequence' sits in the 1–4 kHz band). Also an airy noise sweep every 2 bars at low level.
  Known components (mathematically known parameters, no analysis): A: "a_kick" (bpm/60 Hz, band "kick", label "Four-to-the-floor kick"), "a_clap" (bpm/120 Hz, band "mid", onsets on beats 2 and 4), "a_bass" (2*bpm/60, band "bass"), "a_synth" (3*bpm/60, band "synth", label "Triangle synth — eighth-note triplets"). B: "b_kick" (bpm/60 Hz but onsets = the actual kick times; accent_pattern from the 16-step pattern), "b_snare" (bpm/120), "b_hats" (2*bpm/60, band "hats"), "b_synth" (2*bpm/60, band "synth"), "b_bass" (2*bpm/60, band "bass"). For every component: phase_seconds = time of the first pulse in the track (0 for grid-aligned elements), onsets = the actual trigger times within "seconds", strength 1, confidence 1, time_range (0, seconds), bpm_relation = BpmRelation::describe(f, bpm), accent_pattern = 16-step weights of the element's bar pattern (Some), source = SourceRef::track(A or B), manual false, harmonic_of None, label descriptive.

Tests (must exist and pass): tracks finite, stereo, exact frame count ceil(seconds*sr), peak ≤ 0.95, deterministic (two calls equal); known_components_a(120.0, 8.0): the synth component has 48 onsets and frequency 6.0, the kick 16 onsets at multiples of 0.5; known_components_b(170.0, …) hats frequency 5.6667; render_voice places an event at 1.000 s so that the first |sample| > 1e-4 is within 1 ms of frame sr (test at 48 000); render_voice silent when mute; mix_into with negative offset and growth; render_plan: three equal lengths and combined == primary + secondary (max abs diff < 1e-6); audition_mix: TrackA mode output has zero correlation with the bridge (bridge-only energy absent), Bridge mode has no track energy, Crossfade has no bridge, Full has both, sample-rate mismatch → Err; soft_limit output ≤ 1.0 and identity below 0.8; render_one_shot trimmed and ≤ 2 s; ADSR reaches 1.0 at the end of the attack and is below −60 dB after release.`,
    requirements: [
      'Synthetic Track A (120 BPM) contains four-to-the-floor kick, clap, bass sequence and a triangle synth playing eighth-note triplets at exactly 3 per beat; Track B (170 BPM) contains breakbeat percussion with straight-eighth hats, a different bass sequence and a straight-eighth synth pattern; both BPMs adjustable and all triggers exactly on the grid',
      'known_components_* are truthful descriptions of the generated audio (frequencies, onsets, phases) and never derived from analysis',
      'render_voice is sample-accurate (events land at round(time*sr)), handles empty/mute/solo, and never produces NaN or inf',
      'render_plan stems share one origin and exact length; combined == primary + secondary; no limiter on stems',
      'audition_mix places the source tracks exactly according to TimelineConfig (a_time_at_timeline_zero, b_launch_abs, b_start_time) and applies audition gain envelopes only in Full mode; Crossfade has no bridge; stem-only modes have no source audio',
      'Reverb and filters are stable (no runaway feedback), deterministic noise via rb_core::Rng',
      'All one-shots and tracks peak ≤ 0.95; render of 32 s runs well under 1 s in dev profile',
    ],
  },
  {
    key: 'audio',
    crates: 'rb-audio',
    dir: 'engine/audio',
    brief: `Implement rb-audio (${ENGINE}/audio/src/): lib.rs, load.rs, resample.rs, overview.rs, filter.rs, player.rs. Replace the placeholder lib.rs. Dependencies already declared: hound 3.5, rubato 0.16, symphonia 0.5 (features wav,pcm,aiff,flac,mp3), cpal 0.15 — read their source in ~/.cargo/registry if unsure (rubato 0.16's API: SincFixedIn::new(ratio, max_ratio_relative, params, chunk_size, channels) with process(&[Vec<f32>], None) returning Vec<Vec<f32>>; or FftFixedIn::new(sr_in, sr_out, chunk, sub_chunks, channels)).

API (exact):
- pub struct AudioInfo { pub sample_rate: u32, pub channels: u16, pub frames: u64, pub duration_seconds: f64, pub format: String }
- pub fn audio_info(path: &Path) -> RbResult<AudioInfo> (header only).
- pub fn load_audio(path: &Path) -> RbResult<AudioBuffer> : hound for .wav/.wave (8/16/24/32-bit int and 32-bit float, any channel count; more than 2 channels → keep the first two), symphonia fallback for other extensions or if hound fails (decode fully, convert to f32); RbError::Audio("<path>: <reason>") on failure. The file is only read, never modified.
- pub fn save_wav(buf: &AudioBuffer, path: &Path, bits: u16) -> RbResult<()> : 16/24-bit int or 32-bit float (bits == 32), samples clamped to ±1 for int formats.
- pub fn to_mono(buf: &AudioBuffer) -> AudioBuffer (AudioBuffer::to_mono_max).
- pub fn resample(buf: &AudioBuffer, target_rate: u32) -> RbResult<AudioBuffer> : identical rate → clone; otherwise rubato (sinc quality) for any channel count; output length within ±2 frames of round(frames * target / source); amplitude preserved (1 kHz sine at −6 dBFS stays within 0.5 dB); empty input → empty output at the target rate.
- pub fn slice(buf: &AudioBuffer, start_s: f64, end_s: f64) -> AudioBuffer (clamped, never panics).
- pub fn overview(buf: &AudioBuffer, bins: usize) -> Vec<[f32; 2]> : [min, max] of the mono mix per bin (bins == 0 → empty; fewer frames than bins → remaining bins [0,0]).
- pub struct Biquad with pub fn lowpass(sr, hz, q), highpass(sr, hz, q), bandpass(sr, hz, q) (RBJ cookbook), pub fn process(&mut self, x: f32) -> f32, reset().
- pub fn band_filter(buf: &AudioBuffer, low_hz: f64, high_hz: f64) -> AudioBuffer : 4th-order Linkwitz–Riley band-pass (two cascaded Butterworth 2nd-order HP at low_hz unless low_hz <= 20, two LP at high_hz unless high_hz >= 0.45*sr), per channel, fresh filter state per channel. This is the "filtered preview" — it is NOT stem isolation.
- pub fn rms_db(buf: &AudioBuffer) -> f64 and pub fn peak_db(buf) -> f64 helpers.
- pub struct Player (cpal 0.15): pub fn new() -> RbResult<Player> opens the default output device with its default stream config (supports f32, i16 and u16 output sample formats; handles any channel count by writing L/R to the first two channels and zero to the rest; mono devices get the average). Shared state in an Arc: AtomicU64 position (frames at the DEVICE rate), AtomicBool playing, AtomicBool loop_enabled, AtomicU64 loop_start/loop_end (frames), AtomicU32 gain (f32 bits), Mutex<Option<Arc<AudioBuffer>>> for the current buffer, Mutex<Option<Arc<AudioBuffer>>> mailbox for a pending buffer. The audio callback NEVER blocks: it uses try_lock (keeping its last Arc clone when a lock is contended), reads atomics, writes samples, advances the position; at the end of the buffer: wrap to loop_start if looping (and loop_end > loop_start), else set playing=false and leave the position at the end. Methods: load(&self, buf: Arc<AudioBuffer>) -> RbResult<()> (resample to the device rate if needed, upmix mono to stereo, clamp the current position to the new length), play(), pause() (keeps position), stop() (position → loop_start if looping else 0), seek(seconds), set_loop(enabled: bool, start_s: f64, end_s: f64), set_gain(linear), set_gain_db(db), position_samples() -> u64, position_seconds() -> f64, is_playing() -> bool, sample_rate() -> u32 (device rate), duration_seconds() -> f64, has_buffer() -> bool. The cpal::Stream is stored in the Player for its lifetime; implement unsafe impl Send for Player (with a comment: the stream is only created and dropped by the owner; all control goes through atomics) so the engine can hold it inside a Mutex. If no output device exists, new() returns RbError::Audio and the rest of the engine must keep working without playback.

Tests: WAV round trip at 16/24/32-bit through save_wav/load_audio in a temp dir (std::env::temp_dir()), audio_info values, >2-channel WAV keeps two channels; resample 44100→22050 and 44100→48000 length and amplitude checks; slice clamping; overview bins; Biquad lowpass attenuates 10 kHz by > 20 dB at 1 kHz cutoff; band_filter(1000, 4000) attenuates a 60 Hz sine by > 24 dB and passes 2 kHz within 1 dB; Player test: if Player::new() is Err return early (no device in CI), else load 0.5 s of silence at 48 kHz, play, sleep 150 ms, assert position advanced and is_playing or finished, seek(0.1) sets the position, stop resets; set_loop wraps.`,
    requirements: [
      'load_audio reads 16-bit, 24-bit and float WAVs at 44.1 k and 48 k correctly (sample values, channel count, length) and never modifies the file',
      'resample preserves amplitude and length ratio; works for mono and stereo',
      'band_filter is a stable 4th-order band-pass with correct edges',
      'Player audio callback never blocks or allocates after start (try_lock only; no Vec allocation in the callback), position is the authoritative clock, looping wraps sample-accurately, end-of-buffer stops cleanly',
      'Player::load resamples to the device rate; position_seconds uses the device rate',
      'Graceful RbError when no device or file',
    ],
  },
  {
    key: 'analysis',
    crates: 'rb-analysis',
    dir: 'engine/analysis',
    brief: `Implement rb-analysis (${ENGINE}/analysis/src/): lib.rs, resample.rs (small rubato wrapper — this crate must NOT depend on rb-audio), stft.rs, bands.rs, onsets.rs, periodicity.rs, tempo.rs, components.rs, chroma.rs, params.rs. Replace the placeholder lib.rs. Dependencies declared: rustfft 6, realfft 3, rubato 0.16, rayon.

This is the two-stage analysis of sections 7–8 of the brief. Stage A: audible spectrum. Stage B: rhythmic spectrum of the onset envelopes (x axis = rhythmic frequency in Hz, 0.5–20 Hz).

API (exact):
- pub struct AnalysisParams { pub sample_rate: u32 /*22050*/, pub fft_size: usize /*2048*/, pub hop: usize /*256*/, pub bands: Vec<Band> /*rb_core::default_bands()*/, pub min_hz: f64 /*0.5*/, pub max_hz: f64 /*20.0*/, pub window_seconds: f64 /*12.0*/, pub window_overlap: f64 /*0.5*/, pub max_components_per_band: usize /*4*/, pub min_confidence: f64 /*0.3*/, pub compute_chroma: bool /*true*/ } with Default.
- pub fn analyze_region(buf: &AudioBuffer, region: Region, source: SourceRef, params: &AnalysisParams, progress: &dyn Fn(f32)) -> RbResult<AnalysisResult>  (region clamped to the buffer; region shorter than 2 s → RbError::InsufficientRhythm; progress called with 0..1 a few times).
- pub fn analyze_buffer(buf: &AudioBuffer, source: SourceRef, params: &AnalysisParams) -> RbResult<AnalysisResult> (whole buffer, no progress).
- pub struct Spectrogram { pub frame_rate: f64, pub bin_hz: f64, pub frames: Vec<Vec<f32>> /* magnitude per bin per frame */ } and pub fn stft(mono: &[f32], sample_rate: u32, fft_size: usize, hop: usize) -> Spectrogram (Hann window, realfft, frames centred with zero padding so frame i is at time i*hop/sr).
- pub struct BandEnvelopes { pub frame_rate: f64, pub energy_db: Vec<f32>, pub flux: Vec<f32> /* positive spectral flux, normalised 0..1 */, pub activity: f64 } and pub fn band_envelopes(spec: &Spectrogram, band: &Band) -> BandEnvelopes : energy = sum of magnitude² in the band per frame → dB relative to the frame maximum over the region (floor −90 dB); flux = Σ_bins max(0, log(1+γ·m[t][k]) − log(1+γ·m[t−1][k])) with γ ≈ 100, smoothed by a 3-frame mean, normalised so that the 99th percentile = 1 (floor so silence stays 0); activity = fraction of frames whose band energy is above −60 dBFS-equivalent (use the absolute magnitude scale, so silence gives activity ≈ 0).
- pub fn onset_peaks(flux: &[f32], frame_rate: f64) -> Vec<f64> : local maxima (±3 frames) above local mean (±0.4 s) + 0.08·max and above 0.1·max, minimum spacing 50 ms; returns seconds.
- pub struct Periodicity { pub spectrum: RhythmSpectrum, pub peaks: Vec<PeriodicityPeak>, pub windows: usize } and pub struct PeriodicityPeak { pub frequency_hz: f64, pub magnitude: f64 /* 0..1 of band max */, pub prominence: f64, pub persistence: f64 /* fraction of windows */, pub phase_seconds: f64 }.
- pub fn periodicity(envelope: &[f32], frame_rate: f64, params: &AnalysisParams) -> Periodicity : windows of params.window_seconds with params.window_overlap overlap (a region shorter than the window → one window = the whole region; at least 4 s needed else empty); per window: subtract the mean, Hann, zero-pad to the next power of two ≥ 8× the window length, real FFT magnitude; keep min_hz..max_hz; also the autocorrelation (via FFT of the mean-removed window, normalised to acf(0)=1) and combine: score(f) = |X(f)| / max|X| × (0.5 + 0.5·max(0, acf(lag=1/f) interpolated)); average score across windows → spectrum (normalised to 1). Peak picking on the averaged spectrum: local maxima with prominence ≥ 0.12 (relative to the higher of the two surrounding minima, as a fraction of the max) and magnitude ≥ 3× the spectrum median; parabolic interpolation for the frequency; persistence = fraction of windows that have a local maximum within ±3 % of f; keep the top params.max_components_per_band by magnitude·persistence. Phase: for each peak compute Σ env[n]·exp(−i2πf·n/frame_rate) over the WHOLE envelope; phase_seconds = time (within [0, period)) at which the envelope is maximal = (−arg/(2πf)) mod period; write a test proving the sign (a click train at times 0.1 + k/3 s must give phase_seconds ≈ 0.1).
- pub fn estimate_bpm(bands: &[BandAnalysis], full_flux: &[f32], frame_rate: f64, params: &AnalysisParams) -> Option<BpmEstimate> : tempo score over 60–200 BPM on a 0.5 BPM grid: T(bpm) = Σ_bands w_b · Σ_{m ∈ {1,2,4}} spectrum_b(m · bpm/60)/m where w = 2 for kick and bass bands, 1 for others, plus the full-band flux spectrum; choose the max; candidates = the top 5 local maxima with scores normalised to 1; confidence = (best − second best)/best clipped to 0..1, scaled by band activity; beat_phase_seconds from the kick-band phase at the beat frequency (or 0). Return None when all activity < 0.05.
- pub fn chroma(spec: &Spectrogram, sample_rate: u32) -> ChromaSummary : 12 pitch classes from bins between 55 Hz and 4 kHz (weight bins by magnitude, map bin centre frequency to the nearest pitch class), average over frames, normalise to sum 1; key by Krumhansl–Schmuckler correlation against the 24 major/minor profiles; key_confidence = (best − second)/|best| clipped 0..1; suggested_scale "major"/"minor"; suggested_notes = tonic triad + the scale degrees in the octave 60..71 (tonic first).
- Component assembly (components.rs): for each band with activity ≥ 0.1, each periodicity peak → RhythmicComponent { id: format!("{}_{}_{}", source.track.short().to_lowercase(), band.id, index), source, band: band.id, label: format!("{:.2} Hz — {}", f, descriptive label like "low-frequency pulse" / "percussion" / "mid-frequency repeating component" / "high-frequency rhythm" based on the band), frequency_hz, period_ms, phase_seconds, onsets = the band's onset peaks within ±15 % of the period from the component's grid, strength = magnitude × (band energy weight: the band's mean linear flux relative to the loudest band, floored at 0.2), confidence = persistence × min(1, prominence/0.4) × (activity ≥ 0.3 ? 1 : activity/0.3), time_range = first..last window where it persisted (region-relative), bpm_relation = Some(BpmRelation::describe(f, bpm)) when bpm is known, accent_pattern = 16-step weights of the onset envelope folded over one bar (4 beats of the bpm) if bpm is known (phase-aligned to beat_phase), harmonic_of: within the same band, if f ≈ m·f0 (m = 2,3,4, within 2.5 %) for a stronger (higher magnitude·persistence) peak f0 then Some(f0's id) — keep it in the list; manual false }. Sort components by strength·confidence descending; drop those with confidence < params.min_confidence/3 entirely. insufficient_rhythm = no component with confidence ≥ params.min_confidence; add messages like "No confident periodicity found in <band>" / "Insufficient rhythmic information — define a rhythm manually". Return AnalysisResult with bands: BandAnalysis { band, frame_rate, onset_envelope (downsample to ≤ 2000 points for display with max-pooling), energy_db (same downsampling), onsets, spectrum: RhythmSpectrum (frequencies_hz/magnitudes at the FFT-bin resolution restricted to min..max Hz, at most 1024 points — decimate by max-pooling if longer), peaks: SpectrumPeak{frequency_hz, magnitude, component_id}, activity }, bpm, chroma (if compute_chroma), analysis_sample_rate = params.sample_rate, region (clamped), known_parameters false. Mono conversion must use AudioBuffer::to_mono_max (avoids stereo phase cancellation) then resample to params.sample_rate with the rubato wrapper (identity when already equal).
- Use rayon across bands (6 bands) if it helps; keep results deterministic.

Tests (must exist and pass; build signals in the tests with simple synthesis, no files): (1) 2 s of digital silence and 20 s of white noise at 22.05 k → insufficient_rhythm == true, no component with confidence ≥ 0.3, no NaN; (2) 24 s signal with 2 Hz low-frequency clicks (60 Hz sine bursts, 40 ms) plus 6 Hz high clicks (2 kHz bursts, 10 ms) → a component within 1 % of 2.0 Hz in the kick band and within 1 % of 6.0 Hz in the synth band, both confidence ≥ 0.5; the kick band's 4 Hz and 6 Hz harmonics (if present as peaks) carry harmonic_of; (3) the same signal rendered at 44.1 k and 48 k gives frequencies within 0.5 % of each other; (4) phase sign test as above; (5) BPM: 4-on-the-floor 60 Hz bursts at 120 BPM with 2 kHz hats at 8 Hz → bpm within 1 % of 120 (allow 60/240 octave error to FAIL the test — it must be 120); (6) 170 BPM: kick pattern on steps 0,10 of a 16-step bar + hats every eighth → bpm 170 ± 2 % or 85 (document which octave you return and why; prefer 170 when the hat band's 2-per-beat periodicity supports it); (7) chroma of an A minor triad sum of sines → key "A minor"; (8) a region shorter than 2 s → Err; (9) runtime: analysing 32 s at 22.05 k takes < 2 s in dev profile.`,
    requirements: [
      'Stage A STFT (22.05 k, 2048, hop 256, Hann) with six configurable bands, per band: log energy, positive spectral flux, onset envelope, onset timestamps',
      'Stage B periodicity 0.5–20 Hz via FFT + autocorrelation over 8–16 s overlapping windows, parabolic peak interpolation, persistence/confidence, phase estimate with the proven sign convention',
      'Multiple simultaneous periodicities in different bands are detected within 1 %; harmonics of the same pulse in the same band are flagged with harmonic_of',
      'Silence and noise produce insufficient_rhythm and no confident components; no NaN anywhere',
      '44.1 k and 48 k inputs give the same frequencies; stereo phase cancellation avoided via to_mono_max',
      'BPM estimate correct for the 120 BPM 4/4 test and sane for the 170 BPM break test; candidates listed; confidence meaningful',
      'Chroma + Krumhansl key estimate; components carry bpm_relation, accent_pattern, onsets, time_range, strength, confidence',
      'Performance: 32 s region analysed in < 2 s dev / < 0.5 s release',
    ],
  },
  {
    key: 'export',
    crates: 'rb-export',
    dir: 'engine/export',
    brief: `Implement rb-export (${ENGINE}/export/src/): lib.rs, midi.rs, wav.rs, manifest.rs, strudel.rs, bundle.rs, json.rs. Replace the placeholder lib.rs. Dependencies declared: midly 0.5, hound 3.5, serde_json. This crate depends ONLY on rb-core (RenderedBridge is in rb_core::audio).

MIDI (midi.rs):
- pub struct MidiExportOptions { pub mode: MidiTimingMode, pub ppqn: u16 /*960*/, pub origin_seconds: f64 /* timeline time that becomes MIDI time 0 */, pub bpm_a: f64, pub bpm_b: f64, pub morph_window: (f64, f64) /* absolute timeline seconds, for the default tempo map */, pub channel: u8, pub track_name: String } with Default.
- pub struct TimeMap built from the options: pub fn beats_at(&self, timeline_seconds: f64) -> f64 and pub fn ticks_at(&self, t) -> u64. FixedHostTempo{bpm}: beats = (t − origin) · bpm/60 with bpm = Some(bpm) or bpm_a. TempoMap{points}: piecewise-linear BPM over time (points relative to origin; None → [(morph_start−origin, bpm_a), (morph_end−origin, bpm_b)] i.e. a linear ramp over the morph window, constant outside); beats = ∫ bpm(t)/60 dt computed exactly for linear segments ((b0+b1)/2·Δt/60). AbsoluteAudio: no MIDI (midi_bytes returns RbError::Export explaining that the stems carry the timing).
- pub fn midi_bytes(voice: &VoiceEvents, cfg: &VoiceConfig, opts: &MidiExportOptions) -> RbResult<Vec<u8>> : SMF format 0, PPQN opts.ppqn, meta track name, tempo meta event(s): one at tick 0 for fixed; for a tempo map emit tempo events at each point AND every 0.25 s along linear ramps (rounded to microseconds-per-quarter), then note on/off (channel opts.channel, note event.note, velocity event.velocity, off at ticks_at(time+duration), at least 1 tick after the on); events before the origin are dropped; if two note-offs/ons coincide order offs first; end-of-track meta. Pitched voices use event.note; percussion voices already carry the configured note.
- pub fn midi_combined(voices: &[(&VoiceEvents, &VoiceConfig)], opts: &MidiExportOptions) -> RbResult<Vec<u8>> : SMF format 1: track 0 = tempo/meta, one track per voice named by cfg.label.
- pub struct ParsedNote { pub note: u8, pub velocity: u8, pub on_seconds: f64, pub off_seconds: f64, pub track: usize } and pub fn parse_midi(bytes: &[u8]) -> RbResult<Vec<ParsedNote>> : read back with midly, converting ticks to seconds using the embedded tempo events (piecewise constant between tempo events) — used by tests and by the CLI "verify" step.
WAV (wav.rs): pub fn write_wav(buf: &AudioBuffer, path: &Path, bits: u16) -> RbResult<WavReport { pub frames: u64, pub clipped_samples: u64, pub peak: f32 }> : 16/24-bit int or 32-bit float, int samples clamped to ±1 and counted as clipped if |x| > 1.0; stereo expected (mono is upmixed). pub fn read_wav(path) -> RbResult<AudioBuffer> (for tests/verification).
Manifest (manifest.rs): pub struct BridgeManifest (Serialize) containing: engine version, config name, bpm_a, bpm_b, freq_a, freq_b, origin ("transition_start"/"audition_start"), origin_timeline_seconds, place_at_track_a_seconds (= timeline.a_transition_time(track_a_len) when origin is transition start; include track_a_len if given), track_b_launch_offset_seconds (relative to the origin), track_b_start_time, transition_duration, morph window (relative to origin), voice entrance/exit, midi_timing_mode + a plain-English explanation of the three timing modes and which one was used, sample_rate, bits, files: Vec<ManifestFile{ path, kind ("midi"|"stem"|"combined"|"audition_mix"|"strudel"|"sample"|"json"), voice }>, cycles summary per voice (index, start, duration, pattern.describe(), pulses, steps, frequency), notes, and warnings. pub fn build_manifest(plan: &TransitionPlan, cfg: &ExportConfig, track_a_len: Option<f64>, files: &[ManifestFile]) -> BridgeManifest.
Strudel (strudel.rs): pub struct StrudelOptions { pub use_samples: bool, pub sample_base_url: String /* "http://localhost:5432/" */, pub primary_sound: String /* "triangle" */, pub secondary_sound: String /* "hh" */, pub include_source_clicks: bool } with Default; pub fn strudel_code(plan: &TransitionPlan, opts: &StrudelOptions) -> String. Output a complete Strudel snippet: header comments (generated by Rhythmic Bridge, BPM A→B, frequencies), "setcps(1)" so one cycle = 1 s, for each bridge voice a const built with timeCat([weight, pattern], ...) where every CycleInfo becomes [cycle.duration, pattern-expression] and the voice's leading silence (entrance offset from the origin = plan.transition_start) becomes [offset, silence]; pattern-expression: for PatternKind::Euclidean{k,n,r} → s("sound").euclidRot(k, n, r); Straight{k} → s("sound").struct("x*k"); otherwise → s("sound").struct("x ~ x x ...") from pattern.bools() (x = active, ~ = rest); pitched voices add .note("a4") (from PitchSpec::Fixed via a midi→name helper) or .note("<a3 c4 e4>") for arpeggios; gain from gain_db (.gain(linear)); .decay(0.08).sustain(0) for synth sounds; whole voice .slow(total_seconds) where total_seconds = the sum of the weights so that the timeCat spans exactly its real duration in seconds; then "stack(primary, counter)" (or "$: " lines). With use_samples: samples({ primary: 'samples/primary.wav', counter: 'samples/counter.wav' }, opts.sample_base_url) and s("primary")/s("counter"). Also pub fn note_name(midi: u8) -> String ("a4", "c#3").
Bundle (bundle.rs): pub struct ExportReport { pub files: Vec<PathBuf>, pub warnings: Vec<String>, pub manifest: BridgeManifest, pub midi_mode_explanation: String } and pub fn export_bundle(plan: &TransitionPlan, bridge: &RenderedBridge, audition: Option<&AudioBuffer>, one_shots: &[(String, AudioBuffer)], dir: &Path, cfg: &ExportConfig, track_a_len: Option<f64>) -> RbResult<ExportReport> : creates dir; origin_seconds = plan.transition_start for TransitionStart or 0 for AuditionStart; stems: trim the bridge buffers to start at the origin (drop frames before it) and keep identical length = max(bridge length − origin, plan.total_duration − origin), resampled? NO — the caller renders at cfg.sample_rate; if bridge.sample_rate != cfg.sample_rate return RbError::Export. Writes Bridge_01_Primary.wav, Bridge_02_Counter.wav, Bridge_Combined.wav (bits cfg.bits), Bridge_01_Primary.mid, Bridge_02_Counter.mid (+ Bridge_Combined.mid when cfg.combined_midi) using midi options derived from the plan (bpm_a/bpm_b from plan.config, morph_window from plan.config.timeline.morph_window_abs(), origin_seconds, channel = cfg voice midi_channel, mode cfg.midi_mode; AbsoluteAudio → no .mid files, explanation in the report), Audition_Mix.wav only when cfg.include_audition_mix and audition is Some, plan.json (serde_json pretty of the plan), bridge_manifest.json, and when cfg.strudel: strudel/bridge.strudel.js (synth variant), strudel/bridge_samples.strudel.js (sample variant), strudel/samples/<name>.wav for each one-shot, strudel/README.md explaining how to open strudel.cc and serve samples with "npx @strudel/sampler" (a Node tool; no Python). Peak/clipping checks go into warnings. Never normalise stems.
JSON (json.rs): pub fn write_json<T: Serialize>(path: &Path, value: &T) -> RbResult<()> and pub fn read_json<T: DeserializeOwned>(path) -> RbResult<T>.

Tests (must exist and pass): build a synthetic VoiceEvents by hand (e.g. 12 events at 6 Hz from t=8.0 plus 8 events at 5.6667 Hz from t=20.0 with matching CycleInfo) and a TransitionPlan::default()-based plan: (1) fixed-tempo MIDI: parse_midi(midi_bytes(...)) returns on_seconds equal to event.time − origin within 1 ms and velocities/notes preserved, note-offs after note-ons; (2) tempo-map MIDI: with a ramp 120→170 the parsed seconds still equal the timeline seconds within 2 ms (this proves the time→beat→tick→time round trip under a changing host tempo); (3) PPQN 960 preserves 6 Hz spacing (tick deltas consistent); (4) AbsoluteAudio returns an explanatory Err; (5) write_wav/read_wav round trip for 24-bit and float, clipping counted; (6) export_bundle into a temp dir writes all files, the three stems have identical frame counts and the primary stem's first non-silent frame corresponds to the first event minus the origin within 1 ms, the combined stem equals primary+secondary; (7) strudel_code contains "setcps(1)", "euclidRot(12, 16" and "timeCat", and the weights sum to the voice's real duration; (8) manifest JSON serialises and contains the file list and explanation text.`,
    requirements: [
      'MIDI timing: absolute-second events convert to ticks through an explicit reference tempo or tempo map with PPQN ≥ 960 and round-trip within 1 ms (parse_midi proves it) for both fixed and ramped tempo',
      'Separate per-voice MIDI files plus a combined format-1 file; note on/off, pitch, velocity, duration preserved; no sixteenth-grid quantisation',
      'Stems: identical origin and length, leading silence included, 24-bit 48 kHz default, no per-stem normalisation, clipping reported, combined == sum',
      'Default export contains only generated material; Audition_Mix.wav only when explicitly requested and clearly named',
      'Manifest explains the timing modes and where to place the files; Strudel export reproduces the per-cycle Euclidean patterns with correct real-time durations',
      'No panics on empty plans / voices with no events',
    ],
  },
]

function reviewPrompt(c, impl) {
  const implText = impl ? JSON.stringify(impl, null, 2) : '(the implementer returned no structured report; inspect the crate directly)'
  return `You are the adversarial reviewer for ${c.crates} (${ROOT}/${c.dir}) of the Rhythmic Bridge engine (Rust workspace ${ENGINE}).

FIRST read ${ROOT}/CLAUDE.md, ${ROOT}/docs/ARCHITECTURE.md, every file in ${ENGINE}/core/src/, then EVERY file of the crate(s) under review, then the implementer's report below. Other agents are editing other crates concurrently; touch only ${c.dir}. "Blocking waiting for file lock" from cargo is normal: wait. Always use -p <crate>, never workspace-wide cargo commands. No Python.

Your job is to find REAL defects and fix them: wrong maths, off-by-one or sample-placement timing errors, sign errors, panics on edge inputs (empty buffers/event lists, zero or negative durations, NaN/inf/huge values, k > n), non-determinism, deviations from the API in ARCHITECTURE.md or the implementer brief, missing requirements from the checklist below, tests that are tautological or that do not actually check the requirement, slow tests, clippy warnings. Method: for each suspected defect write a failing test first when practical, then fix the code; keep the public API stable unless it is wrong (then document the change). Run "cargo test -p <crate>" and "cargo clippy -p <crate> --all-targets -- -D warnings" until both are clean. Also run the tests in release once to compare timing if a test is slow.

Requirements checklist (verify each explicitly, add a test where none exists):
${c.requirements.map((r, i) => (i + 1) + '. ' + r).join('\n')}

Implementer report:
${implText}

Report every issue you found (fixed or not), the final test and clippy state, any API changes, and the FINAL public API summary with exact signatures.`
}

const RESUME_NOTE = `IMPORTANT CONTEXT: an earlier agent working on this exact brief was interrupted part-way. Its partial work is on disk in your crate directory. Start by listing the crate's src/ files, reading them, and running cargo test -p <crate> to see the current state. Keep everything that is correct; complete what is missing against the brief below; do not rewrite working code from scratch.
WORKING STYLE (mandatory): act early and keep your reasoning brief; do not plan the whole crate in your head. Never put more than about 250 lines of code into a single Write/Edit/Bash call: create a file with its first part, then append or edit in further calls. Compile and test after each file. If you notice you have been reasoning for a long time without a tool call, stop and write code.

`
const REVIEW_STYLE = `
WORKING STYLE (mandatory): act early and keep your reasoning brief. Never put more than about 250 lines into a single Write/Edit/Bash call. Run the tests first, then read, then probe with small targeted tests.`

const ACTIVE = CRATES.filter(c => c.key !== 'rhythm-sequencer')
phase('Implement')
log('Finishing synthesis, analysis and export; audio goes straight to review')
const results = await pipeline(
  ACTIVE,
  c => c.key === 'audio'
    ? Promise.resolve({ crate: 'rb-audio', skipped_implementation: true, note: 'The implementation was completed and self-tested in an earlier run; review the crate as it is on disk.' })
    : agent(PREAMBLE + RESUME_NOTE + c.brief, { label: 'impl:' + c.key, phase: 'Implement', schema: IMPL_SCHEMA, effort: 'high' }),
  (impl, c) => agent(reviewPrompt(c, impl) + REVIEW_STYLE, { label: 'review:' + c.key, phase: 'Review', schema: REVIEW_SCHEMA, effort: 'high' })
    .then(review => ({ key: c.key, impl, review })),
)
const done = results.filter(Boolean)
log('Wave 1b complete: ' + done.length + '/' + ACTIVE.length + ' crates reported')
return done
