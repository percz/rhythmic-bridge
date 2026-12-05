export const meta = {
  name: 'rb-engine-wave2',
  description: 'Compose layer (rb-transition) and Strudel/Klang export in parallel, then FFI and CLI, each adversarially reviewed, then an end-to-end verification pass',
  phases: [
    { title: 'Compose', detail: 'rb-transition and rb-export Strudel/Klang' },
    { title: 'Review compose', detail: 'adversarial review of transition and export' },
    { title: 'Integrate', detail: 'rb-ffi (C ABI) and rb-cli' },
    { title: 'Review integrate', detail: 'adversarial review of ffi and cli' },
    { title: 'End to end', detail: 'run the CLI demo, measure, fix integration bugs' },
  ],
}

const ROOT = '/Users/alan/Documents/CodeSpace/RhythmicBridge'
const ENGINE = ROOT + '/engine'
const apis = (args && args.apis) || {}

const SEQ_API = `rb-rhythm (engine/rhythm):
  pub const MAX_STEPS: u32 = 128;
  pub fn bjorklund(pulses: u32, steps: u32) -> RbResult<Vec<bool>>            // identical to Tidal/Strudel bjork
  pub fn euclidean(pulses: u32, steps: u32, rotation: i32) -> RbResult<Pattern> // rotation moves the pattern RIGHT
  pub fn rotate(pattern: &Pattern, rotation: i32) -> Pattern
  pub fn straight(pulses: u32) -> Pattern
  pub fn polymetric(pulses: u32, steps: u32, beats: f64) -> RbResult<Pattern>
  pub struct EuclidPreset { pub name: String, pub pulses: u32, pub steps: u32 }   pub fn presets() -> Vec<EuclidPreset>
  pub fn apply_accents(pattern: &mut Pattern, mode: AccentMode, steps_per_beat: f64)
  pub fn counter_pulses(primary_pulses: u32, ratio: Ratio) -> u32      pub fn actual_ratio(primary_pulses: u32, counter_pulses: u32) -> f64
  pub fn extracted_pattern(onsets: &[f64], period_start: f64, period_len: f64, steps: u32) -> Pattern
  pub fn resample_pattern(pattern: &Pattern, steps: u32) -> Pattern
  pub fn best_rotation(pattern: &Pattern, cycle_start: f64, cycle_len: f64, pulse_times: &[f64]) -> i32
  pub fn pattern_similarity(a: &Pattern, b: &Pattern) -> f64
  pub struct PatternContext { pub extracted_a: Option<Pattern>, pub extracted_b: Option<Pattern>, pub custom: Option<Pattern>, pub bar_beats: f64 } // Default: None, None, None, 4.0
  pub struct ResolvedPattern { pub pattern: Pattern, pub pulses: u32, pub steps: u32, pub rotation: i32, pub frequency_hz: f64, pub cycle_pulses: u32 }
  pub fn resolve_pattern(spec: &RhythmSpec, state: &MorphState, voice: &VoiceConfig, ctx: &PatternContext) -> RbResult<ResolvedPattern>
rb-sequencer (engine/sequencer):
  pub struct VoiceClock;  VoiceClock::new(spec: &MorphSpec, morph_window: (f64, f64)) -> VoiceClock
     .progress_at(t) -> f64  .state_at(t) -> MorphState  .freq_at(t)  .bpm_at(t)  .phase_at(t) -> f64  .time_at_phase(phase) -> Option<f64>  .spec()  .morph_window()
  pub struct GridRequest { pub voice: VoiceId, pub config: VoiceConfig, pub morph: MorphSpec, pub morph_window: (f64, f64) /*absolute*/, pub grid_window: (f64, f64) /*absolute span over which cycles are generated*/, pub align_start: Vec<f64> /*sorted reference times: cycle 0 starts on the first one at/after the grid start when config.auto_phase*/, pub align_end: Vec<f64> /*Track B pulses for the end-phase correction*/, pub context: PatternContext, pub end_phase_correction: bool }
  pub struct GridCycle { pub info: CycleInfo, pub step_times: Vec<f64> /* steps+1 entries */ }   .time_at(x: f64) -> f64   .spacing(i: usize) -> f64
  pub struct Grid { pub voice: VoiceId, pub cycles: Vec<GridCycle>, pub clock: VoiceClock, pub anchor: f64, pub end_correction_seconds: f64 }   .cycle_at(t)   .cycle_infos() -> Vec<CycleInfo>
  pub fn build_grid(req: &GridRequest) -> RbResult<Grid>
  pub fn voice_from_grid(grid: &Grid, cfg: &VoiceConfig, voice: VoiceId, window: (f64, f64) /*absolute entrance..exit*/, seed: u64) -> RbResult<VoiceEvents>
  pub struct CounterScheduleRequest { pub config: VoiceConfig, pub ratio: Ratio, pub rotation: i32, pub window: (f64, f64), pub seed: u64, pub context: PatternContext }
  pub fn counter_from_grid(grid: &Grid, req: &CounterScheduleRequest) -> RbResult<VoiceEvents>   // locked counter voice on the primary's exact step times
  pub struct VoiceScheduleRequest { pub grid: GridRequest, pub window: (f64, f64), pub seed: u64 }   pub fn schedule_voice(req: &VoiceScheduleRequest) -> RbResult<VoiceEvents>
  pub fn component_click_events(pulse_times: &[f64], window: (f64, f64), voice: VoiceId, note: u8, velocity: u8) -> Vec<NoteEvent>
  pub fn morph_table(clock: &VoiceClock, t0: f64, t1: f64, step: f64) -> Vec<MorphSample>
  pub fn check_continuity(events: &VoiceEvents) -> RbResult<()>      pub fn average_frequency(events: &VoiceEvents, t0: f64, t1: f64) -> f64`

const PREAMBLE = `You are implementing one part of the Rhythmic Bridge engine, a Rust workspace at ${ENGINE} (project root ${ROOT}). Rhythmic Bridge generates a new rhythmic layer (two "bridge voices") that morphs from being compatible with an outgoing track to being compatible with an incoming track, without modifying the original tracks.

FIRST read, in this order: ${ROOT}/CLAUDE.md, ${ROOT}/docs/ARCHITECTURE.md, ${ROOT}/docs/MATHS.md, EVERY file in ${ENGINE}/core/src/, and the public API (lib.rs and the modules it exposes) of every crate you call. The crates rb-rhythm, rb-sequencer, rb-synthesis, rb-audio, rb-analysis and rb-export are implemented, tested and reviewed. API summaries are included below for orientation, but the SOURCE is the truth: read the actual signatures before calling anything. Where ARCHITECTURE.md's sketch of a signature differs from the source, the source wins.

Rules:
- Only create or modify files inside your own crate directory unless your brief says otherwise. Never edit rb-core (if it lacks something, define it locally and report it).
- No Python, ever. No network. Deterministic output (rb_core::Rng with a seed).
- Other agents work concurrently in the same workspace and share the cargo target directory: "Blocking waiting for file lock on build directory" is normal, wait for it. Always use cargo with -p <crate>.
- From ${ENGINE} run: cargo test -p <crate>  and  cargo clippy -p <crate> --all-targets -- -D warnings; finish with both clean (including cargo's "unused dependency" warnings: remove unused deps from your Cargo.toml). The idiom !(x > 0.0) is deliberate NaN-safety in this codebase: allow clippy::neg_cmp_op_on_partial_ord at your crate root rather than rewriting it.
- Library code never panics on user input; return rb_core::RbError. Document every public item.
- Read dependency sources under ~/.cargo/registry/src/*/ when unsure of an API.
- Tests fast (< 10 s per crate in dev profile).
- WORKING STYLE (mandatory): act early and keep your reasoning brief; do not plan the whole crate in your head. Never put more than about 250 lines of code into a single Write/Edit/Bash call: create a file with its first part, then append or edit in further calls. Compile and test after each file.
- Your final output is parsed as data: fill the structured fields accurately with exact signatures; never claim tests pass unless you ran them and saw the result.

API summaries (orientation only):
--- rb-rhythm / rb-sequencer (final) ---
${SEQ_API}
--- rb-synthesis ---
${apis.synthesis || '(read the source)'}
--- rb-audio ---
${apis.audio || '(read the source)'}
--- rb-analysis ---
${apis.analysis || '(read the source)'}
--- rb-export ---
${apis.export || '(read the source)'}

`

const IMPL_SCHEMA = {
  type: 'object',
  properties: {
    crate: { type: 'string' },
    api_summary: { type: 'string' },
    files: { type: 'array', items: { type: 'string' } },
    tests_passed: { type: 'boolean' },
    test_summary: { type: 'string' },
    clippy_clean: { type: 'boolean' },
    limitations: { type: 'array', items: { type: 'string' } },
    notes_for_integrators: { type: 'string' },
  },
  required: ['crate', 'api_summary', 'tests_passed', 'test_summary', 'limitations', 'notes_for_integrators'],
}

const REVIEW_SCHEMA = {
  type: 'object',
  properties: {
    crate: { type: 'string' },
    issues: { type: 'array', items: { type: 'object', properties: { title: { type: 'string' }, severity: { type: 'string' }, fixed: { type: 'boolean' }, notes: { type: 'string' } }, required: ['title', 'severity', 'fixed'] } },
    tests_passed: { type: 'boolean' },
    test_summary: { type: 'string' },
    clippy_clean: { type: 'boolean' },
    api_changes: { type: 'array', items: { type: 'string' } },
    remaining_concerns: { type: 'array', items: { type: 'string' } },
    api_summary: { type: 'string' },
  },
  required: ['crate', 'issues', 'tests_passed', 'test_summary', 'api_summary'],
}

const E2E_SCHEMA = {
  type: 'object',
  properties: {
    commands_run: { type: 'array', items: { type: 'string' } },
    measurements: { type: 'string', description: 'The numbers: start/end frequency of the rendered stems as measured by rb-analysis, K/N at the ends, MIDI round-trip max error, peak levels, analysis BPM/components for the synthetic tracks in auto mode, timings' },
    bugs_fixed: { type: 'array', items: { type: 'string' } },
    open_problems: { type: 'array', items: { type: 'string' } },
    all_workspace_tests_pass: { type: 'boolean' },
    export_dir: { type: 'string' },
  },
  required: ['commands_run', 'measurements', 'bugs_fixed', 'open_problems', 'all_workspace_tests_pass'],
}

const TRANSITION_BRIEF = `Implement rb-transition (${ENGINE}/transition/src/): lib.rs, mapping.rs, relationships.rs, scoring.rs, candidates.rs, compose.rs, known.rs, nudges.rs. Replace the placeholder lib.rs. Dependencies declared: rb-core, rb-rhythm, rb-sequencer, rb-synthesis, serde, serde_json, thiserror (remove unused).

This crate turns analyses into music: it picks the rhythmic relationship, builds candidates, and composes the TransitionPlan (events, cycles, morph table, markers) by calling rb-rhythm and rb-sequencer. All plan times are audition-timeline seconds (ARCHITECTURE.md §2; use the TimelineConfig helpers in rb-core: abs(), morph_window_abs(), b_launch_abs(), a_to_timeline(), b_to_timeline(), analysis_region_a/b(), total_duration()).

API (exact):
- pub fn known_demo_analyses(bpm_a: f64, bpm_b: f64, seconds: f64) -> (AnalysisResult, AnalysisResult): from rb_synthesis::demo::known_components_a/b, with known_parameters = true, bpm = Some(BpmEstimate { bpm, confidence: 1.0, beat_phase_seconds: 0.0, candidates: vec![BpmCandidate { bpm, score: 1.0 }] }), region Region::new(0.0, seconds), source SourceRef::track(A/B), insufficient_rhythm false, bands empty, messages ["Known synthetic parameters (no audio analysis)"].
- pub struct ResolvedSource { pub component_a: Option<RhythmicComponent>, pub component_b: Option<RhythmicComponent>, pub freq_a: f64, pub freq_b: f64, pub pulse_times_a: Vec<f64>, pub pulse_times_b: Vec<f64>, pub beat_times_a: Vec<f64>, pub extracted_a: Option<Pattern>, pub extracted_b: Option<Pattern>, pub how: String }
- pub fn resolve_source(config: &TransitionConfig, voice: &VoiceConfig, a: Option<&AnalysisResult>, b: Option<&AnalysisResult>, track_a_len: Option<f64>, track_b_len: Option<f64>) -> RbResult<ResolvedSource>.
  Frequency precedence per side: voice.source.frequency_x (explicit, must be finite and > 0 else RbError::InvalidParameter) > voice.source.component_x id (RbError::NotFound if the id is missing from the analysis) > automatic: the top-scoring relationship (relationships() below) when both analyses exist and each has at least one component with confidence >= 0.3 and harmonic_of None > the strongest such component of that analysis alone (AnalysisResult::strongest) > subdivision fallback (A: 3 × bpm_a / 60, i.e. triplets; B: rb_core::best_subdivision(bpm_b, freq_a, &DEFAULT_SUBDIVISIONS).frequency_hz). "how" explains in plain English which rule applied for each side.
  Timeline mapping: pulse_times_a = comp.pulse_times(offset = timeline.a_to_timeline(region_a.start, track_a_len), window (−period, total_duration)) where region_a = the analysis result's region; pulse_times_b = comp.pulse_times(offset = timeline.b_to_timeline(region_b.start), window (0.0, total_duration)). Without a component, pulse times are a plain grid at the frequency anchored at the transition start (A) / b_launch_abs (B).
  beat_times_a = Track A's beat grid on the timeline: when analysis A has a BpmEstimate, beats at region_a.start + beat_phase_seconds + k × 60 / config.bpm_a mapped through a_to_timeline, covering (−one beat, total_duration); otherwise the same as pulse_times_a. This is the start alignment reference: the bridge's first virtual bar then begins on a Track A beat.
  Extracted patterns: rb_rhythm::extracted_pattern(&comp.onsets, 0.0, bar_len = config.morph.bar_beats × 60 / bpm_of_that_track, 16) with kind PatternKind::Extracted { component_id: comp.id.clone() } (None when the component has no onsets).
- pub fn relationships(a: &AnalysisResult, b: &AnalysisResult, bpm_a: f64, bpm_b: f64) -> Vec<Relationship>: every pair of components with confidence >= 0.2 (harmonics included, with their confidence halved). Fields: ratio = fb/fa, log_distance, relative_difference, simple_ratio = rb_core::closest_simple_ratio(fa, fb), phrase = rb_core::phrase_matches(bpm_a, bpm_b, 24, 0.03).first() (same for all pairs), phase_score = mean over the two components of grid regularity (fraction of the component's onsets within 10 % of a period from its ideal grid phase_seconds + k × period; 0.5 when a component has no onsets), accent_score = pattern similarity (rb_rhythm::pattern_similarity) of the two accent patterns turned into 16-step Patterns thresholded at 0.5 when both exist, else 0.5, confidence = sqrt(conf_a × conf_b).
  Scoring (scoring.rs, documented and unit-tested): rhythmic = max(exp(−log_distance / 0.25), 0.85 × exp(−deviation / 0.04) × simplicity) with simplicity = 2 / (num + den) for a simple ratio other than 1:1 (an exact 1:1 scores 1.0; a 5.6 % difference about 0.73; an exact 2:3 about 0.34); phase = Some(phase_score); accent = Some(accent_score) only when both components carry accent patterns, else None; energy = Some(1 − |strength_a − strength_b|); harmonic = Some(key compatibility) only when both analyses carry chroma with key_confidence >= 0.3 (same key 1.0, relative major/minor 0.85, a fifth apart 0.6, otherwise 0.25), else None; breakdown = ScoreBreakdown::compute(Some(rhythmic), phase, accent, energy, harmonic); score = breakdown.total × (0.5 + 0.5 × confidence). Add pub fn score_relationship(...) -> ScoreBreakdown so candidates can reuse it.
  explanation, e.g.: "Track A contains a 6.00 Hz repeating component in the synth band (eighth-note triplets at 120 BPM). Track B contains a 5.67 Hz component in the hats band (eighth notes at 170 BPM). The primary voice changes its average frequency by 5.6 %." plus a sentence when the closest simple ratio is not 1:1 with deviation < 0.06 ("The two rhythms sit close to a 2:3 relationship.") and a sentence citing the phrase match when one exists. id "rel_<a.id>_<b.id>". Sorted by score descending.
- pub struct CandidateOptions { pub max_candidates: usize /*5*/, pub min_confidence: f64 /*0.3*/ } with Default.
- pub fn generate_candidates(a: &AnalysisResult, b: &AnalysisResult, base: &TransitionConfig, opts: &CandidateOptions) -> Vec<Candidate>: up to five musically distinct candidates from the relationship list (prefer harmonic_of None and confidence >= min_confidence; relax to 0.1 if nothing qualifies; empty Vec when there are no relationships at all):
  1. ClosestFrequency: the relationship with the smallest log_distance; primary AutoEuclidean (keep base instrument), secondary CounterConfig::Locked { ratio 2:3, rotation 2 }.
  2. PhaseCompatible: the best by phase_score × confidence, a different component pair from candidate 1 when one exists; primary RhythmSpec::Straight (evenly spaced pulses that coincide exactly with the source rhythm at both ends: with the start aligned to Track A's beat grid and the end-phase correction onto Track B's pulses this is the most literal "same rhythm, gliding frequency" bridge); secondary Locked { ratio 1:2, rotation 1 }. Its explanation says that the pulses sit on the source grids at both ends.
  3. Polyrhythmic: the best relationship whose simple_ratio is not 1:1 with deviation < 0.06; the primary follows it (source components set); secondary CounterConfig::Independent { frequency_ratio: Some(Ratio { num, den } of that simple ratio) } with secondary.rhythm = RhythmSpec::Straight and secondary.instrument = InstrumentSpec::fm_metallic() so the two voices embody the polyrhythm.
  4. PhraseDuration: needs a phrase match; primary RhythmSpec::Straight at the beat (voice.source.frequency_a = bpm_a/60, frequency_b = bpm_b/60), timeline.morph_start/morph_end adjusted so that the morph window is a whole number of A-phrase durations (beats_a × 60 / bpm_a) that fits inside the transition and ends at or before b_launch (keep b_launch = morph_end), secondary Locked { ratio 3:4, rotation 0 }; the explanation cites both phrase durations in seconds.
  5. MinimalPercussive: the closest relationship; primary InstrumentSpec::noise_perc(), RhythmSpec::Straight, PitchSpec::Percussion { note: 37 }, gain −12 dB, entrance = max(0, morph_start − 1), exit = min(duration, morph_end + 2); secondary InstrumentSpec::hi_hat() Locked { ratio 1:2, rotation 0 }, entrance = morph_start, exit = min(duration, morph_end + 2); entirely unpitched.
  Each candidate config starts from base.clone() and keeps whatever base.locks locks: locks.primary → primary voice untouched; locks.secondary → secondary untouched; locks.instruments → both instruments and pitches untouched; locks.duration → timeline untouched; locks.curve → morph.curve untouched; locks.components → source component ids untouched; locks.counter_ratio → counter untouched; locks.pulses/steps/rotation → the voices' pulses_override/steps_override/rotation untouched. Set primary.source.component_a/b to the relationship's ids (explicit frequencies only for candidate 4). Drop a candidate whose (component pair, counter mode + ratio, primary rhythm name, primary instrument kind) duplicates an earlier one; if fewer than 3 remain and relationships exist, add variants (next-best relationships, counter ratios 1:3 and 3:4, the sine instrument) until there are 3. id "cand_<n>" (1-based), title "<category label>: <fa> Hz → <fb> Hz", explanation = relationship.explanation + a sentence describing the secondary voice, score = relationship.score (MinimalPercussive × 0.9), breakdown copied from the relationship scoring, relationship Some(..). The score is a heuristic for ordering, never a quality claim.
- pub fn compose(config: &TransitionConfig, a: Option<&AnalysisResult>, b: Option<&AnalysisResult>, track_a_len: Option<f64>, track_b_len: Option<f64>) -> RbResult<TransitionPlan>:
  1. config.validate()?; tl = &config.timeline; transition_start = tl.transition_start(); total = tl.total_duration().
  2. src = resolve_source(config, &config.primary, a, b, track_a_len, track_b_len)?.
  3. morph = MorphSpec { bpm_a: config.bpm_a, bpm_b: config.bpm_b, freq_a: src.freq_a, freq_b: src.freq_b, curve: config.morph.curve.clone(), min_steps: config.morph.min_steps, bar_beats: config.morph.bar_beats }; morph_window = tl.morph_window_abs().
  4. Windows: primary_window = (tl.abs(primary.entrance), tl.abs(primary.exit)), secondary_window likewise. grid_window = primary_window, widened to the union with secondary_window when the counter is Locked and the secondary is enabled. grid = rb_sequencer::build_grid(&GridRequest { voice: VoiceId::Primary, config: config.primary.clone(), morph, morph_window, grid_window, align_start: src.beat_times_a, align_end: src.pulse_times_b, context: PatternContext { extracted_a, extracted_b, custom: config.primary.custom_pattern.clone(), bar_beats }, end_phase_correction: config.morph.end_phase_correction })?; primary = rb_sequencer::voice_from_grid(&grid, &config.primary, VoiceId::Primary, primary_window, config.seed)? (a disabled voice yields cycles but no events, which is what the UI wants).
  5. Secondary: CounterConfig::Locked { ratio, rotation } → rb_sequencer::counter_from_grid(&grid, &CounterScheduleRequest { config: config.secondary.clone(), ratio, rotation, window: secondary_window, seed: config.seed.wrapping_add(1), context: PatternContext { custom: config.secondary.custom_pattern.clone(), ..same extracted patterns and bar_beats } })?. CounterConfig::Independent { frequency_ratio } → its own grid: when frequency_ratio is Some(r) the secondary's frequencies are the primary's × r.value() at both ends, otherwise resolve_source(config, &config.secondary, ...) (its own components/frequencies); build_grid with voice Secondary, config.secondary, that MorphSpec, grid_window = secondary_window, align_start = src.beat_times_a, align_end = the secondary's own pulse_times_b (empty when frequency_ratio is Some), then voice_from_grid(.., VoiceId::Secondary, secondary_window, seed + 1). secondary_actual_ratio = Some(first secondary cycle pulses / first primary cycle pulses) when Locked and both have cycles with primary pulses > 0, else None.
  6. source_a = VoiceEvents { voice: SourceA, events: component_click_events(&src.pulse_times_a, (0.0, a_end), VoiceId::SourceA, 37, 90), cycles: vec![] } where a_end = min(total, tl.abs(tl.gain_a.end_of_sound().unwrap_or(tl.duration))); source_b = clicks of src.pulse_times_b over (tl.b_launch_abs(), total) with VoiceId::SourceB, note 38.
  7. morph_table = rb_sequencer::morph_table(&grid.clock, 0.0, total, 0.05).
  8. markers (sorted by time): "Transition start"/"Transition end" (kind "track"), "Track B launch" at tl.b_launch_abs() (kind "track"), each voice entrance/exit (kind "voice"), "Morph start"/"Morph end" (kind "morph"), and the stage labels (kind "stage") "1 Establish outgoing" at the transition start, "2 Introduce secondary" at the secondary entrance, "3 Morph" at the morph start, "4 Establish incoming" at the Track B launch, "5 Remove layer" at the earlier voice fade-out start (exit − fade_out).
  9. Nudges (nudges.rs): pub struct NudgeSuggestion { pub track: TrackId, pub component_id: Option<String>, pub at_timeline_seconds: f64, pub offset_ms: f64, pub note: String } (Serialize/Deserialize) and pub fn plan_nudges(plan: &TransitionPlan) -> Vec<NudgeSuggestion> computed from the plan itself: Track A: at the first primary event, the signed offset (ms) from that event to the nearest source_a click; Track B: at the first primary event at or after the Track B launch, the signed offset to the nearest source_b click. offset_ms = click time − bridge event time (positive = the track's pulse is late relative to the bridge). compose() appends one line per suggestion to plan.notes in EXACTLY this format (the exporter parses it): "Nudge: Track A +0.0 ms at 8.000 s (<free text>)" / "Nudge: Track B -3.2 ms at 20.000 s (<free text>)" — sign always present, one decimal, three decimals for the time.
  10. Other notes (plain English, no "Nudge:" prefix): the source choice ("how"), frequencies and K/N and cycle seconds at both ends, the actual counter ratio, the curve, the end-phase correction applied (grid.end_correction_seconds in ms), any fallback used. Set plan.freq_a/freq_b, transition_start, total_duration, config: config.clone(), voices: vec![primary, secondary].
- pub fn summarize(plan: &TransitionPlan) -> String: multi-line human summary (used by the CLI).

Tests (must exist and pass): (1) known_demo_analyses(120, 170, 32) + TransitionConfig::default() → compose(.., Some(32.0), Some(32.0)): plan.freq_a == 6.0 within 1e-9 and freq_b within 1e-3 of 5.6667; primary cycle 0 starts at 8.0 with E(12,16) (pulses 12, steps 16) and the last cycle is E(8,16); rb_sequencer::check_continuity passes for both voices; secondary_actual_ratio ≈ 0.6667; a "Track B launch" marker at 20.0; morph_table spans 0..32 with strictly increasing phase; notes contain exactly two "Nudge:" lines in the exact format; after the morph every primary event is within 1 ms of a source_b click (end-phase correction onto Track B's 5.667 Hz grid). (2) bpm_b = 180 with known_demo_analyses(120, 180, 32) → freq_b 6.0, final K 8, last full cycle 1.3333 s. (3) generate_candidates on the known demo returns >= 3 candidates with distinct categories, unique ids, explanations containing "Hz", and every candidate config composes without error; with base.locks.primary = true every candidate's primary equals base.primary. (4) compose with no analyses uses the subdivision fallback (freq_a 6.0, freq_b 5.6667 for 120→170) and says so in notes. (5) timeline mapping: a component with phase_seconds 0.25 and 2 Hz from an A analysis region starting at 60 s on a 100 s track (default timeline: a_transition_time 84, timeline zero at A time 76) has pulses at timeline −15.75 + 0.5k, i.e. …, 0.25, 0.75, …; verify beat_times_a too. (6) Independent counter with frequency_ratio 2:3 → the secondary's first cycle frequency = 2/3 of the primary's. (7) secondary.enabled = false → no secondary events, plan still valid. (8) relationships() on the known demo: the best relationship pairs a 6 Hz component with a 5.667 Hz component and its explanation mentions both frequencies; scoring unit tests for the numbers quoted above. (9) determinism: compose twice → equal plans. (10) explicit frequency overrides win over components; an unknown component id → RbError::NotFound.`

const EXPORT_BRIEF = `You now own rb-export (${ENGINE}/export): its implementer and reviewer are finished and it is green. Extend and correct it, keeping every existing test passing (adapt the Strudel tests to the corrected behaviour). Read ${ROOT}/docs/KLANG_API_NOTES.md, ${ROOT}/integrations/klang/README.md and the three .k files in that folder first, then all of export/src.

PART 1 — Strudel exporter corrections (strudel.rs). Facts verified from strudel.cc docs: stepcat([weight, pattern], ...) is the documented weighted concatenation (older versions call it timecat / timeCat); setcpm(60) gives one cycle per second; "silence" is a pattern; .slow(n) stretches; samples('http://localhost:5432/') loads what "npx @strudel/sampler" serves from the current folder, where FOLDER names become sound names; built-in synths are s("triangle"), s("sine"), s("sawtooth"), s("square") and noise s("white"); .decay(seconds).sustain(0), .gain(), .pan(0..1), .hpf(hz), .room(). Verified against the Strudel SOURCE in the user's local checkout (read /Users/alan/Documents/CodeSpace/Strudle/strudel/packages/pattern/euclid.mjs and util.mjs yourself; read-only, never edit that checkout): its bjorklund() is the same recursion as rb_rhythm::bjorklund, and euclidRot(pulses, steps, rotation) applies rotate(b, -rotation), i.e. it moves the pattern RIGHT by "rotation" steps, the same convention as rb_rhythm::euclidean; stepcat has the aliases timecat and timeCat; the sampler serves http://localhost:5432 and groups files by directory. Therefore:
- A cycle is emitted as s("<sound>").euclidRot(k, n, r) when ALL of these hold: its pattern kind is Euclidean { pulses: k, steps: n, rotation: r }; the pattern's active steps equal rb_rhythm::euclidean(k, n, r) (add rb-rhythm as a dependency of rb-export and call it, replacing the private Bjorklund helper in strudel.rs); and every active step of that cycle has an event in the plan (the voice window did not clip it). In every other case (custom, extracted, straight or polymetric patterns, cycles clipped by the voice window) emit the explicit structure s("<sound>").struct("x ~ x x ...") with one token per step, where step i is x iff an event with cycle == that cycle's index and step == i exists for that voice. Either way add a trailing JS comment with pattern.describe(). The Strudel output must match the exported MIDI note for note. A cycle with no events becomes [duration, silence].
- Arpeggio voices (PitchSpec::Arpeggio) need one note per pulse, which struct/euclidRot cannot express: for them emit the cycle as note("a3 ~ ~ c4 ~ ...").s("<sound>") with one token per step (the event's note name on event-bearing steps, ~ elsewhere).
- Timing: each voice is stepcat([seconds, pattern], ...).slow(total) where the weights are real seconds: leading silence from the export origin to the first cycle that has events, each cycle's duration, trailing silence up to the common total (export length = plan.total_duration − origin), so both voices have the same total and stay aligned when stacked. If the first event-bearing cycle starts before the origin, clip by replacing the whole pre-origin cycle with silence (document this).
- Header: comments (generated by Rhythmic Bridge, BPM A → B, frequencies A → B, origin, "velocities, accents and fades are in the MIDI and WAV exports"), then setcpm(60) with a comment "one cycle = one second".
- Sounds (synth variant, bridge.strudel.js): pitched kinds (triangle, sine, fm_metallic) → s("triangle") or s("sine") plus .note("<names>"): a fixed pitch gives one name; an arpeggio gives the cycle's actual event notes in order inside the note string; percussion kinds (hi_hat, noise_perc, click) → s("white").hpf(<filter_hz>) ; all voices .decay(<decay_ms/1000, 3 decimals>).sustain(0).gain(<linear from gain_db, 2 decimals>).pan(<(pan + 1) / 2, 2 decimals>) and .room(<reverb>) when reverb > 0.
- Sample variant (bridge_samples.strudel.js): first line samples('<opts.sample_base_url>'), sounds s("primary") / s("counter"); export_bundle writes the one-shots to strudel/samples/primary/primary.wav and strudel/samples/counter/counter.wav (folder per sound, as the sampler expects) and strudel/README.md says: "cd strudel/samples && npx @strudel/sampler" (Node.js; no Python), then paste bridge_samples.strudel.js into https://strudel.cc.
- Last line: stack(primary, counter).
- pub fn note_name stays. Update StrudelOptions if needed (keep Default). Tests: the output contains "setcpm(60)", "stepcat(", "euclidRot(12, 16, 0)" for a complete E(12,16) cycle, a ".struct(" with only the event-bearing steps as x for a cycle clipped by the voice window, a note("...") sequence for an arpeggio voice, the weights of each voice sum to the same total (parse the numbers back in the test), and both files end with "stack(primary, counter)". Add a test that for every (k, n, r) with n <= 16 a local re-implementation of Strudel's rotate(bjorklund(k, n), -r) written inside the test (straight port of the two JS functions) equals rb_rhythm::euclidean(k, n, r).

PART 2 — Klang Studio generator (klang.rs):
- pub struct KlangOptions { pub voices_per_part: usize /*8*/ } with Default.
- pub fn klang_code(plan: &TransitionPlan, origin_seconds: f64, opts: &KlangOptions) -> String generating "Bridge_Sequence.k": a complete Klang Stereo::Effect (first lines: #include <klang.h> and using namespace klang::optimised;) named BridgeSequence that plays the plan's two bridge voices sample-accurately in absolute time once its Run toggle goes high. Use ONLY these Klang facilities: the Stereo::Effect base class; controls = { Toggle("Run", false), Dial("Gain", 0.0, 1.0, 0.8), Dial("Pitch", -24.0, 24.0, 0.0), Dial("Decay", 0.25, 4.0, 1.0), Dial("Counter Gain", 0.0, 1.0, 0.6), }; reading controls[i] into float (float run = controls[0];); fs converted to float (float sr = fs;); in.l / in.r (passed through and mixed with the bridge); out.l / out.r assignment. Everything else is plain C++17 inside the struct: static constexpr int counts and static const float arrays per voice (event times in seconds from origin_seconds, sorted, events before the origin dropped; MIDI notes; velocities 0..1; durations in seconds), a voice bank of opts.voices_per_part voices per part using phase accumulators (primary: triangle wave at 440·2^((note + pitch − 69)/12), 2 ms linear attack, hold for the event duration, then exponential release ≈ 80 ms × Decay; counter: white noise from a 32-bit xorshift member (deterministic), one-pole high-pass ≈ 6 kHz, 60 ms exponential decay × Decay), round-robin voice allocation, a double sample-time counter reset to 0 when Run goes from off to on, per sample: trigger every event whose time <= t (index cursors per voice), advance t by 1/sr, sum the voices, equal-power pan per part from the plan's voice pan, scale by velocity and the part gain (primary: Gain; counter: Gain × Counter Gain) and by the plan's gain_db, add to the pass-through input. Top-of-file comments: what it is, how to use it (Effect Studio on an empty audio track, automate Run at the transition point), the origin, and the cycle table (index, start − origin, duration, pattern.describe(), K, N, frequency) for both voices. The generated text must be valid C++ apart from the Klang symbols: balanced braces, no trailing commas problems, float literals with an f suffix, arrays with at least one element (emit a single dummy element and a count of 0 for an empty voice).
- Mock-compile test: write export/klang_mock/klang.h, a tiny mock of the subset used (namespace klang { struct Control { float value; operator float() const; }; Control Dial(const char*, float, float, float); Control Toggle(const char*, bool); struct Controls { std::vector<Control> items; Controls& operator=(std::initializer_list<Control>); Control& operator[](int); }; struct SampleRate { float f; operator float() const; }; inline SampleRate fs{48000.f}; namespace Stereo { struct frame { float l, r; }; struct Effect { frame in, out; Controls controls; virtual void process() = 0; virtual ~Effect() = default; }; } namespace optimised { using namespace klang; } }) and export/klang_mock/harness.cpp, which is compiled with the generated file force-included, sets Run = 1 and Gain = 1, runs process() for N samples given on the command line with zero input and prints (a) the index of the first sample with |out.l| + |out.r| > 1e-4 and (b) the number of onsets found by a simple envelope-rise detector. A #[test] that first checks "clang++ --version" succeeds (if it does not, print a note and return): generate the .k for the test plan into a temp dir, run clang++ -std=c++17 -I <mock dir> -include <generated .k> harness.cpp -o <temp binary>, run it, and assert the first onset is within 1 ms of the first event time − origin and the onset count is within ±2 of the event count in the first seconds. No Python.
- Integrate into export_bundle: when cfg.strudel is true (the flag covers both live-coding exports; document it) also write dir/klang/Bridge_Sequence.k and dir/klang/README.md (how to load it; the MicroNudge values). Add a "klang" section to the manifest: the generated file's relative path, recommended_echo_ms = 1000 / plan.freq_b, and nudges parsed leniently from plan.notes lines that start with "Nudge: " in the format "Nudge: Track A +0.0 ms at 8.000 s (free text)" → { track: "a"|"b", offset_ms, at_timeline_seconds, text } (empty list if none; never fail the export on a malformed line).
Add tests: klang_code contains "struct BridgeSequence : Stereo::Effect" and the Run toggle and arrays with the right event counts and a first time value equal to the first event − origin; export_bundle writes klang/Bridge_Sequence.k; the manifest klang section parses two nudges from two well-formed lines and ignores a malformed one. Finish with cargo test -p rb-export and clippy clean.`

const FFI_BRIEF = `Implement rb-ffi (${ENGINE}/ffi/src/): lib.rs (C ABI entry points), engine.rs (state), commands.rs (JSON dispatch), jobs.rs (background jobs with progress), plus ffi/include/rb_ffi.h (hand-written C header) and ffi/README.md documenting EVERY command's request and response JSON (this README is what the Flutter developers implement against: be exhaustive and exact). The crate type is already cdylib + rlib. The Dart side already exists and calls exactly the commands below: read ${ROOT}/app/lib/engine/engine.dart and ${ROOT}/app/lib/model/models.dart so that names and JSON shapes match what it expects (they mirror the rb-core serde shapes).

C ABI (exact, all extern "C", #[no_mangle], panic-safe via std::panic::catch_unwind returning an error JSON / zero values):
  void* rb_engine_new(void); void rb_engine_free(void*); char* rb_engine_command(void*, const char* json_utf8); void rb_string_free(char*); uint64_t rb_transport_position(void*); double rb_transport_seconds(void*); uint32_t rb_transport_sample_rate(void*); int32_t rb_transport_is_playing(void*); double rb_transport_duration(void*).
The transport getters are called every UI frame: they must not take the engine mutex if a long command might hold it; keep an Arc to the player's shared atomics (or the Player itself behind its own Arc) outside the engine mutex.
Engine state (engine.rs): tracks a/b: Option<TrackState { path: Option<String>, is_demo: bool, buffer: Arc<AudioBuffer> (native rate), render_buffer: Option<Arc<AudioBuffer>> (resampled to the render rate, cached), analysis: Option<AnalysisResult>, analysis_region: Option<Region>, overview cache }>, demo: DemoState { bpm_a, bpm_b, seconds (32), mode: "known" | "auto" }, config: TransitionConfig, plan: Option<TransitionPlan>, bridge: Option<RenderedBridge>, candidates: Vec<Candidate>, selected_candidate: Option<String>, mix_mode: MixMode (Full), render_sample_rate: u32 (the player's device rate when a Player exists, else 48000), player: Option<rb_audio::Player> (None when no device: transport commands then return ok:true plus "warning":"no audio device" at the top level of the response), jobs. The Engine lives in Arc<Mutex<Engine>>; rb_engine_new boxes it. Long operations (load_track, analyze on real audio, export) run on a std::thread that clones its inputs, computes without holding the lock, then locks the engine briefly to store results; job progress is an Arc<AtomicU32> (0..1000) + state; job_status returns {state: "running" | "done" | "error", progress: 0..1, message, result?}.
Command protocol: request {"cmd": "<name>", ...}; response {"ok": true, "result": ...} or {"ok": false, "error": "..."}; job-starting commands return {"ok": true, "result": {"job": n}}. Commands (all required):
  version → {version, engine: "rhythmic-bridge", audio_device: bool, sample_rate}
  demo_presets → [{bpm_a, bpm_b, label}] from rb_synthesis::demo::DEMO_PRESETS
  set_demo {bpm_a, bpm_b, seconds?, mode?} → generates both demo tracks with rb_synthesis::demo at the render rate, keeps the user's current voices/timeline but sets bpm_a/bpm_b and the name (first call: TransitionConfig::demo), clears candidates, analyses according to mode ("known" → rb_transition::known_demo_analyses; "auto" → real rb_analysis::analyze_region on the generated audio over TimelineConfig::analysis_region_a/b — it must NOT receive the known parameters), composes and renders the current mix; returns {track_a: <track_info>, track_b: <track_info>, analysis_mode, plan_summary}. Synchronous (about a second).
  load_track {track: "a" | "b", path} (job) → rb_audio::load_audio, stores the track (is_demo false), computes the overview, clears that track's analysis, the candidates and the plan; result = track_info.
  track_info {track} → {loaded, path, is_demo, duration, sample_rate, channels, bpm (analysis estimate or null), analysis_region: [start, end] | null}
  waveform {track, bins} → [[min, max], ...] (rb_audio::overview)
  analyze {track, region?: [start, end], mode?} (job for real audio; immediate result for demo tracks in known mode) → stores the AnalysisResult (default region from TimelineConfig::analysis_region_a/b with the track length; an explicit region is also written into config.timeline.analysis_region_x), sets config.bpm_x from the estimate when the user has not overridden it (track whether bpm was user-set: a set_config containing bpm_a/bpm_b marks it user-set), recomposes if both tracks are analysed; result = {bpm, components: n, insufficient_rhythm, messages}.
  analysis {track} → the full AnalysisResult JSON ({"ok": false} when not analysed yet); components {track} → the components array
  relationships → rb_transition::relationships for the current analyses (error when either is missing)
  generate_candidates {max?} → stores and returns the candidates (needs both analyses); candidates → the stored list (empty array when none)
  select_candidate {id} → config = that candidate's config, recompose and re-render the current mix; returns plan_summary
  get_config → the TransitionConfig; set_config {config} → deep-merge the given JSON object over the current config (serialise current to serde_json::Value, merge objects recursively, null removes/sets None, then deserialise), validate (on error keep the old config and return ok:false with the message), recompose (rb_transition::compose with the current analyses and track lengths), re-render the bridge and the current mix, reload the player keeping its position and play state; returns plan_summary
  plan → the full TransitionPlan JSON (error when there is no plan); plan_summary → {freq_a, freq_b, total_duration, transition_start, primary: {events, cycles, first_pattern, last_pattern}, secondary: {events, cycles, first_pattern, last_pattern}, secondary_actual_ratio, markers, notes, nudges (rb_transition::plan_nudges)}
  render {mix} (alias set_mix) with mix ∈ track_a | track_b | crossfade | primary | secondary | bridge | full → sets mix_mode, builds rb_synthesis::audition_mix (tracks resampled to the render rate with rb_audio::resample and cached per track), loads the player keeping the position (clamped); returns {duration, mix}
  play, pause, stop, seek {seconds}, set_loop {enabled, start, end}, set_gain {db} → {} ; transport → {position, playing, duration, sample_rate, loop: {enabled, start, end}, mix}
  audition_component {track, component_id, mode: "click" | "filtered", seconds?: 8} → a looping preview: "click" = rb_sequencer::component_click_events at the component's pulse times over the window rendered with InstrumentSpec::click() through rb_synthesis::render_voice (use a VoiceEvents with those events); "filtered" = rb_audio::band_filter of the first "seconds" of that track's analysis region with the component band's edges (look the band up in rb_core::default_bands by id; unknown band → full band). Loads the player with loop on, position 0; returns {duration, mode}. This is a filtered preview, not an isolated stem: say so in the README. stop_audition → reloads the current mix with the loop off.
  export {dir, config?: partial ExportConfig, include_audition_mix?: bool} (job) → render the bridge at cfg.sample_rate when it differs from the render rate, one-shots via rb_synthesis::render_one_shot for both voices as [("primary", ..), ("counter", ..)], rb_export::export_bundle(...) with the audition mix only when include_audition_mix is true; result {files: [paths], warnings, manifest_path, midi_mode_explanation}
  export_strudel {dir} → writes only the Strudel files; clean_caches → removes the engine's temp directory (std::env::temp_dir()/rhythmic_bridge) and returns the removed paths
Everything uses the rb-core types' serde shapes directly; do not invent parallel structs for config, plan or analysis.
ffi/README.md: for each command the request JSON, the response shape and notes (jobs, errors, warnings); the C functions; transport semantics (position in frames at rb_transport_sample_rate).
Tests (ffi/tests/commands.rs; must pass with or without an audio device): drive everything through the public C functions with CString: version; set_demo 120/170 known → ok; analysis a/b → components present; relationships non-empty; generate_candidates → >= 3; select_candidate → plan_summary freq_a 6.0; set_demo mode "auto" → analyses have components and the plan composes (print the detected BPMs and the chosen frequencies; assert only that components exist and the plan has events); set_config {"config": {"bpm_b": 180}} in known mode → freq_b 6.0; an invalid config ({"config": {"timeline": {"morph_end": -1}}}) → ok:false and the old config is kept; plan → JSON with voices[0].cycles; render every mix mode → ok; transport → duration ≈ 32; seek/play/pause/stop → ok; audition_component click and filtered → ok; export to a temp dir (poll the job) → files include Bridge_01_Primary.mid/.wav, Bridge_02_Counter.mid/.wav, Bridge_Combined.wav, bridge_manifest.json, plan.json, strudel/bridge.strudel.js and klang/Bridge_Sequence.k; load_track of a WAV written by rb_audio::save_wav into the temp dir (poll the job) → track_info reflects it and analyze (job) completes; invalid JSON and an unknown cmd → ok:false with an error string; null pointers passed to every C function do not crash; rb_string_free on every returned string; rb_engine_free at the end. Finally run cargo build -p rb-ffi --release and confirm with: nm -gU target/release/librb_ffi.dylib | grep rb_engine_command (report the output).`

const CLI_BRIEF = `Implement rb-cli (${ENGINE}/cli/src/main.rs plus cli/src/commands/*.rs) with clap derive. This is the standalone, Flutter-free driver of the whole engine and the tool used for listening tests. No anyhow: use Box<dyn std::error::Error> or rb_core::RbError.

Subcommands (exact):
- rb-cli demo [--bpm-a 120] [--bpm-b 170] [--seconds 32] [--mode known|auto] [--candidate 1] [--out DIR] [--all-mixes] [--json-fixtures FIXDIR] : generate the synthetic tracks (rb_synthesis::demo, 48 kHz), write DIR/sources/TrackA.wav and TrackB.wav (24-bit) clearly separate from the exports, analyse (known: rb_transition::known_demo_analyses; auto: rb_analysis::analyze_region on the generated audio over the default analysis regions — never pass the known parameters), print the BPM estimates and a components table per track (id, band, Hz, period ms, phase s, strength, confidence, relation label, harmonic_of), print the top 8 relationships with their explanations, generate candidates (print id, category, title, score with the breakdown weights, explanation), compose the chosen candidate (default 1; 0 = the plain default config without candidates), print rb_transition::summarize, the cycle table for both voices (index, start, duration, pattern.ascii(), describe(), K, N, f, bpm, progress), run rb_sequencer::check_continuity and print the average frequency over the first and last complete cycles of each voice, render the bridge (rb_synthesis::render_plan at 48 kHz), export the bundle to DIR/export (rb_export::export_bundle with ExportConfig::default() plus include_audition_mix = true, because the demo sources are synthetic), verify the MIDI round trip (rb_export::parse_midi against the plan's events: print the max absolute error in ms), print the peak dBFS of each stem and of the audition mix, and print the file list. --all-mixes also writes DIR/export/mixes/mix_<mode>.wav for every MixMode. --json-fixtures FIXDIR also writes FIXDIR/config.json (the composed TransitionConfig), plan.json (TransitionPlan), analysis_a.json, analysis_b.json (the AnalysisResults used) and candidates.json (the candidate list): these are the Flutter widget-test fixtures (${ROOT}/scripts/make_fixtures.sh calls this).
- rb-cli analyze FILE [--start S] [--end E] [--json OUT.json] [--bands] : load (rb_audio), analyse the region (default: the first 60 s from --start), print the tables; --bands prints per-band activity and the top rhythmic-spectrum peaks; --json writes the AnalysisResult.
- rb-cli bridge --a FILE --b FILE [--bpm-a X] [--bpm-b Y] [--a-transition SECONDS] [--b-start SECONDS] [--duration 16] [--candidate 1] [--config CONFIG.json] [--out DIR] [--audition] : the real-audio flow: load both files (print rb_audio info), build the TransitionConfig (defaults, then --config JSON merged over them, then flags), analyse the regions from TimelineConfig::analysis_region_a/b (print progress), take the BPMs from the analysis unless overridden by flags (print both the estimate and the value used), print relationships and candidates, compose, render, export to DIR (no audition mix unless --audition; with --audition print a warning that Audition_Mix.wav contains the source recordings and must not be shared), print the cycle table and the verification as in demo. Tracks are resampled to 48 kHz with rb_audio::resample for the audition mix only; the source files are never written to.
- rb-cli render --plan PLAN.json --out DIR : re-render and export an existing plan.json as is (its events and config; no analysis).
- rb-cli verify DIR : read DIR/plan.json and the exported MIDI/WAV files; check that the three stems have equal length, that Bridge_Combined equals the sum of the two stems within 1e-4, that MIDI timing matches the plan within 1 ms for the manifest's timing mode, that no stem clips; print a pass/fail report and exit with code 1 on any failure.
- rb-cli measure FILE [--start S] [--end E] : analyse a rendered WAV region with rb_analysis and print the strongest rhythmic frequencies per band (used to confirm what a stem actually plays).
- rb-cli presets : print the demo presets.
- rb-cli play FILE [--loop] : play a WAV through rb_audio::Player until it ends (poll the position; print "no audio device" and exit 0 if there is none).
Output is plain aligned text. Print a timing line for each stage (load, analyse, compose, render, export). Add cli/tests/demo.rs: run the binary (std::process::Command with env!("CARGO_BIN_EXE_rb-cli")) for "demo --mode known --out <tempdir>" and assert exit 0 and that the expected files exist, then "verify <tempdir>/export" exits 0; and "demo --mode auto --bpm-b 180 --out <tempdir2>" exits 0. Keep the test file under 30 s in dev profile.`

const REVIEW_STYLE = `
WORKING STYLE (mandatory): act early and keep your reasoning brief. Never put more than about 250 lines into a single Write/Edit/Bash call. Run the tests first, then read, then probe with small targeted tests.`

function reviewPrompt(name, dir, brief, impl) {
  return `You are the adversarial reviewer for ${name} (${ROOT}/${dir}) of the Rhythmic Bridge engine (Rust workspace ${ENGINE}). FIRST read ${ROOT}/CLAUDE.md, ${ROOT}/docs/ARCHITECTURE.md, ${ROOT}/docs/MATHS.md, every file in ${ENGINE}/core/src/, then EVERY file of the crate under review and the implementer brief + report below. Other agents edit other crates concurrently; touch only ${dir}. "Blocking waiting for file lock" is normal. Always use -p <crate>. No Python.

Find REAL defects and fix them: wrong musical/mathematical behaviour against the brief and MATHS.md, timeline mapping errors (ARCHITECTURE.md §2: a_to_timeline, b_to_timeline, export origin handling), panics on edge inputs, non-determinism, missing commands/flags/tests from the brief, tautological tests, clippy warnings, slow tests. Write a failing test first when practical, then fix. Keep public APIs stable unless wrong (document changes). Run cargo test -p <crate> and cargo clippy -p <crate> --all-targets -- -D warnings until clean.

Implementer brief:
${brief}

Implementer report:
${impl ? JSON.stringify(impl, null, 2) : '(none: inspect the crate directly)'}

Report every issue (fixed or not), final test/clippy state, API changes, and the FINAL exact public API summary.` + REVIEW_STYLE
}

const E2E_BRIEF = `You are the end-to-end verifier for the Rhythmic Bridge engine (Rust workspace ${ENGINE}, project ${ROOT}). Read ${ROOT}/CLAUDE.md, ${ROOT}/docs/ARCHITECTURE.md and ${ROOT}/docs/MATHS.md first. All crates are implemented; you may edit ANY engine crate to fix integration bugs (keep each crate's tests green; add regression tests). No Python. No other agent is running now. Never open or process anything under ${ROOT}/RiceDemoFiles.
WORKING STYLE: act early, keep reasoning brief, small edits, re-run after each fix.

Do, in order, recording exact commands and numbers:
1. cd ${ENGINE} && cargo build --workspace --release && cargo test --workspace. Fix anything broken.
2. Run the CLI demo in known mode: target/release/rb-cli demo --mode known --out ${ROOT}/examples/demo_120_170_known --all-mixes ; in auto mode: target/release/rb-cli demo --mode auto --out ${ROOT}/examples/demo_120_170_auto ; and known mode for --bpm-b 95, 145, 180, 200 into ${ROOT}/examples/demo_120_<bpm>_known. Save each printed report to report.txt in its directory.
3. Listening-proxy measurement with "rb-cli measure": on examples/demo_120_170_known/export/Bridge_01_Primary.wav measure (a) the first 4 s after the first event and (b) the 3 s before the last event. Expect ≈ 6.0 Hz at the start and ≈ 5.667 Hz at the end (within 3 %). Do the same for Bridge_Combined.wav. If the analysis does not find them, determine whether the renderer, the scheduler or the analysis is at fault and fix it.
4. Auto-mode analysis of the synthetic tracks: Track A must report a confident component within 3 % of 6.0 Hz (the triplet synth) and a BPM within 2 % of 120; Track B a component within 3 % of 5.667 Hz and a BPM of 170 (or 85: report which and why). If auto mode fails these, improve rb-analysis (priority: real-audio analysis must work on obviously rhythmic material) and re-run. Also confirm the auto-mode plan picks a 6 Hz → 5.667 Hz style relationship or explain what it picked and why.
5. Run "rb-cli verify" on every export dir: MIDI max timing error < 1 ms, stems equal length, Bridge_Combined == Bridge_01 + Bridge_02 within 1e-4, 24-bit 48 kHz stereo, no clipping, leading silence present (the first non-silent frame of Bridge_01 corresponds to the first event minus the origin). Check that sources/ is not inside export/ and that export/ contains no source audio except the explicitly requested Audition_Mix.wav.
6. Strudel: read examples/demo_120_170_known/export/strudel/bridge.strudel.js: stepcat weights of both voices sum to the same total, and the first primary cycle is euclidRot(12, 16, 0) (or the explicit struct "x ~ x x x ~ x x x ~ x x x ~ x x" if the voice window clipped it). Klang: klang/Bridge_Sequence.k exists and the export crate's mock-compile test passes when clang++ is available.
7. Performance (release): time demo generation + compose + render + export, and the analysis of a 32 s track; report.
8. Regenerate the Flutter fixtures: ${ROOT}/scripts/make_fixtures.sh (it runs rb-cli demo --mode auto --json-fixtures ${ROOT}/app/test/fixtures); confirm the five JSON files exist and are valid JSON.
9. cargo clippy --workspace --all-targets -- -D warnings; fix.
10. Do not commit (the main session commits). Write ${ROOT}/docs/ENGINE_VERIFICATION.md with the measurements table, the commands, and any caveats.
Report precisely: measurements, bugs fixed, open problems.`

const COMPOSE = [
  { key: 'transition', name: 'rb-transition', dir: 'engine/transition', brief: TRANSITION_BRIEF },
  { key: 'export-ext', name: 'rb-export (Strudel corrections + Klang)', dir: 'engine/export', brief: EXPORT_BRIEF },
]
phase('Compose')
log('Composing: rb-transition and Strudel/Klang export in parallel')
const composeResults = await pipeline(
  COMPOSE,
  c => agent(PREAMBLE + c.brief, { label: 'impl:' + c.key, phase: 'Compose', schema: IMPL_SCHEMA, effort: 'high' }),
  (impl, c) => agent(reviewPrompt(c.name, c.dir, c.brief, impl), { label: 'review:' + c.key, phase: 'Review compose', schema: REVIEW_SCHEMA, effort: 'high' })
    .then(review => ({ key: c.key, impl, review })),
)
const transitionApi = composeResults[0] && composeResults[0].review ? composeResults[0].review.api_summary : '(read the source)'
const exportApi = composeResults[1] && composeResults[1].review ? composeResults[1].review.api_summary : '(read the source)'
log('Compose layer done; starting FFI and CLI')

const INTEGRATE = [
  { key: 'ffi', name: 'rb-ffi', dir: 'engine/ffi', brief: FFI_BRIEF },
  { key: 'cli', name: 'rb-cli', dir: 'engine/cli', brief: CLI_BRIEF },
]
phase('Integrate')
const integrateResults = await pipeline(
  INTEGRATE,
  c => agent(PREAMBLE + '--- rb-transition (final) ---\n' + transitionApi + '\n--- rb-export (final, with Strudel corrections and Klang) ---\n' + exportApi + '\n\n' + c.brief, { label: 'impl:' + c.key, phase: 'Integrate', schema: IMPL_SCHEMA, effort: 'high' }),
  (impl, c) => agent(reviewPrompt(c.name, c.dir, c.brief, impl), { label: 'review:' + c.key, phase: 'Review integrate', schema: REVIEW_SCHEMA, effort: 'high' })
    .then(review => ({ key: c.key, impl, review })),
)

phase('End to end')
log('Running end-to-end verification')
const e2e = await agent(E2E_BRIEF, { label: 'e2e:verify', phase: 'End to end', schema: E2E_SCHEMA, effort: 'high' })
return { compose: composeResults.filter(Boolean), integrate: integrateResults.filter(Boolean), e2e }
