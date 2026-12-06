# rb-ffi — C ABI and JSON command protocol

The Flutter app (`app/lib/engine/engine.dart`) talks to the engine only
through this interface. Build: `cargo build --release -p rb-ffi` →
`engine/target/release/librb_ffi.dylib`. Header: `include/rb_ffi.h`.

## C functions

| Function | Notes |
|---|---|
| `rb_engine_new()` | Creates the engine and opens the default audio output (if any). |
| `rb_engine_free(e)` | Null is ignored. |
| `rb_engine_command(e, json)` | Runs one command, returns JSON; free with `rb_string_free`. |
| `rb_transport_position/seconds/sample_rate/is_playing/duration(e)` | Lock-free reads of the player's sample counter; this is the authoritative playback clock. Position is in frames at the device rate. All return 0 without a device. |

Every function is panic-safe and accepts null pointers.

## Protocol

Request `{"cmd": "<name>", ...}`. Response `{"ok": true, "result": ...}` or
`{"ok": false, "error": "..."}`, plus `"warning": "no audio device"` at the
top level for transport commands when there is no output device.

Job commands return `{"job": n}`; poll `{"cmd": "job_status", "job": n}` →
`{"state": "running"|"done"|"error", "progress": 0..1, "message": "", "result": ...}`.
Polling never waits for the engine lock.

JSON shapes of configs, plans, analyses, components, relationships and
candidates are exactly the serde shapes of the `rb-core` types
(`engine/core/src/{config,types}.rs`).

## Commands

| Command | Request fields | Result |
|---|---|---|
| `version` | — | `{version, engine: "rhythmic-bridge", audio_device, sample_rate}` |
| `demo_presets` | — | `[{bpm_a, bpm_b, label}]` |
| `set_demo` | `bpm_a?, bpm_b?, seconds? (8–300, default 32), mode?: "known"\|"auto"` | `{track_a, track_b, analysis_mode, plan_summary}`. Generates both synthetic tracks, analyses them (known parameters, or real audio analysis that never sees the known parameters), composes and renders the current mix. Synchronous, about a second. |
| `load_track` (job) | `track: "a"\|"b", path` | `track_info`. Reads the file only; clears that track's analysis, candidates and plan. |
| `track_info` | `track` | `{loaded, path, label, is_demo, duration, sample_rate, channels, bpm, analysis_region: [s,e]}`; `label` names a sampled track (no `path`). |
| `waveform` | `track, bins` | `[[min, max], ...]` |
| `analyze` | `track, region?: [s,e], mode?` | Demo tracks in known mode: immediate summary. Otherwise a job. Summary: `{bpm, components, insufficient_rhythm, messages}`. Adopts the BPM unless the user set one, drops component selections the new analysis lacks, recomposes when both tracks exist. |
| `analysis` / `components` | `track` | `AnalysisResult` / its components; error before analysis. |
| `relationships` | — | `[Relationship]`; error unless both tracks are analysed. |
| `generate_candidates` | `max?` | `[Candidate]` (stored); respects the config's locks. |
| `candidates` | — | stored list (may be empty) |
| `select_candidate` | `id` | `plan_summary`; the candidate's config becomes current. |
| `get_config` | — | `TransitionConfig` |
| `set_config` | `config: {...partial}` | `plan_summary`. Deep-merged over the current config, validated, recomposed and re-rendered; on any error the old config is kept and `ok:false` is returned. Setting `bpm_a`/`bpm_b` marks it user-set. |
| `plan` | — | `TransitionPlan` |
| `plan_summary` | — | `{freq_a, freq_b, total_duration, transition_start, primary: {events, cycles, first_pattern, last_pattern}, secondary: {...}, secondary_actual_ratio, markers, notes, nudges}` |
| `render` / `set_mix` | `mix`: `track_a\|track_b\|crossfade\|primary\|secondary\|bridge\|full` | `{duration, mix}`; loads the player keeping position and play state. |
| `play`, `pause`, `stop` | — | `{}` |
| `seek` | `seconds` | `{}` |
| `set_loop` | `enabled, start, end` | `{}` |
| `set_gain` | `db` | `{}` (preview volume only) |
| `transport` | — | `{position, playing, duration, sample_rate, loop: {enabled, start, end}, mix}` |
| `audition_component` | `track, component_id, mode: "click"\|"filtered", seconds? (default 8)` | `{duration, mode}`. Loops a click at the component's detected pulses, or a band-pass **filtered preview** of the analysed region. The filtered preview is not an isolated stem. |
| `stop_audition` | — | `{}`; reloads the current mix with the loop off. |
| `export` (job) | `dir, config?: partial ExportConfig, include_audition_mix?` | `{files, warnings, manifest_path, midi_mode_explanation}`. Renders at the export rate. The audition mix (which contains the source recordings) is written only when requested. |
| `export_strudel` | `dir` | `{files}` |
| `live_start` | `listen_port? (9017), send_port? (9018)` | `live_status`. Listens on 127.0.0.1 for the Rhythmic Bridge Link device (docs/ABLETON_LIVE.md). |
| `live_stop` | — | `live_status` |
| `live_status` | — | `{link: LiveState + {listen_port, send_port} \| null, capture: {device, sample_rate, device_channels, first_channel, ring_seconds, seconds, peak, dropped_frames, error} \| null, sampling: {track, seconds_needed, seconds_captured, label, ready} \| null}`. `peak` is the largest level since the previous call. |
| `live_fire` | `track_index, slot` | `{}`; launches the clip in Live. |
| `live_stop_track` | `track_index` | `{}` |
| `live_rescan` | — | `{}`; the device reports the set again. |
| `live_install_device` | `dir?` (default: Live's User Library) | `{dir, files}`; writes `Rhythmic Bridge Link.amxd` and `rb_link.js`. |
| `audio_inputs` | — | `[{name, channels, sample_rate, is_default}]` |
| `capture_open` | `device?` (name; null = default), `first_channel?` (0-based), `ring_seconds?` (120) | `live_status`; records that channel pair into a ring. |
| `capture_close` | — | `live_status` |
| `sample_start` | `track, seconds (4–120), label?` | `live_status`; counts from now. |
| `sample_cancel` | — | `live_status` |
| `sample_finish` (job) | `early?` | `track_info`. The recording becomes the track (named by `label`), is analysed whole and the plan is recomposed. Without `early`, an error until `seconds` are in. |
| `live_record` | `track, track_index, seconds (4–120), label?` | `live_status`. Asks the Rhythmic Bridge Link device on that Live track to record it into a temporary AIFF; progress is `link.recording` (`state`: requested, recording, done, unanswered; `elapsed`). Error if no device is on that track. |
| `live_record_stop` | — | `{}`; the device stops early and reports the file done. |
| `live_record_cancel` | — | `live_status`; stops, deletes the file, forgets it. |
| `live_record_finish` (job) | — | `track_info`. Once `done`: reads and deletes the file, then as `sample_finish`. |
| `clean_caches` | — | removed paths |
