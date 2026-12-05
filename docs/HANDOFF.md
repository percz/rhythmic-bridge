# Handoff — state on 5 December 2026, about 13:20

Work was paused on request to save credit. Everything below is committed.
Read `CLAUDE.md`, `docs/ARCHITECTURE.md` and `docs/MATHS.md` first.

## Done and green (`cd engine && cargo test --workspace`)

| Crate | Tests | State |
|---|---|---|
| `rb-core` | 35 | Shared types, config, morph maths. Final. |
| `rb-rhythm` | 23 | Bjorklund identical to Strudel's, patterns, counter, resolve. Final. |
| `rb-sequencer` | 29 + 2 ignored | Grid scheduling, locked counter, end-phase correction. Two open findings below. |
| `rb-audio` | 42 | WAV loading, resampling, band filter, cpal `Player`. Implemented and reviewed. |
| `rb-analysis` | 58 | STFT, bands, onsets, periodicity, BPM, chroma. Implemented; review was interrupted part-way. |
| `rb-synthesis` | 52 | Instruments, `render_plan`, `audition_mix`, demo tracks. Implemented; review interrupted. |
| `rb-export` | 43 | MIDI (fixed tempo and tempo map), WAV stems, manifest, first Strudel exporter. Implemented; review interrupted. |

Flutter (`app/`): FFI binding, `EngineController`, `TransportClock`, JSON
models, theme, five-region layout and test helpers exist and analyse clean.
The six panels are stubs. Docs, build scripts and the Klang `.k` instruments
(`integrations/klang/`) are written.

## Not started

1. `rb-transition` (relationships, candidates, `compose`) — placeholder crate.
2. `rb-ffi` (C ABI + JSON commands) and `rb-cli` — placeholder crates.
3. Strudel exporter corrections and the Klang `Bridge_Sequence.k` generator in `rb-export`.
4. End-to-end run of the CLI demo, measurements, `docs/ENGINE_VERIFICATION.md`.
5. Flutter panels (transport, source tracks, rhythm centre, controls, timeline and candidates), widget-test fixtures (`scripts/make_fixtures.sh` needs the CLI).
6. App integration test, screenshots, `docs/FEATURES.md`.
7. Stretch: stem import, live MIDI, Max for Live.

Detailed, ready-to-use specifications for every item are in
`docs/handoff/briefs/` (the `*_BRIEF` constants and panel briefs inside the
`.js` files are plain English). They were written as multi-agent workflow
scripts; they can equally be followed by one person or one agent, in the
order above. `engine_wave2_…js` holds the transition, export, FFI and CLI
specs and the final rhythm/sequencer API summary; `app_wave3_panels.js` the
five panel specs; `app_wave4_integration.js` the integration checklist.

## Open findings

The three findings from the pause (end-phase correction reference, unsorted
`align_start`, hi-hat timbre) were fixed on 5 Dec 2026.

## Decisions to keep

- Flutter talks to Rust through the C ABI in `rb-ffi` with JSON commands;
  `app/lib/engine/engine.dart` already encodes the command names it expects.
- Playback pre-renders the audition mix; the cpal sample counter is the clock.
- Strudel: `euclidRot` rotation and Bjorklund were verified against the local
  checkout at `~/Documents/CodeSpace/Strudle/strudel` and match `rb-rhythm`.
- No Python. `RiceDemoFiles/` must not be opened by an AI assistant, and
  analysis output derived from it must not be shown to one: run
  `scripts/run_local_bridge.sh` yourself; it writes the report to a file.
- Local checkpoint commits were made on `main` of a repository created for
  this project; nothing has been pushed anywhere.

## Cost note

The expensive part so far was fanning out many agents at maximum reasoning
effort. The remaining work is well specified; doing it inline, one crate or
panel at a time, with tests after each, is the economical path.
