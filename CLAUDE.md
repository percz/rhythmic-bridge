# Rhythmic Bridge — project rules (read before any work)

Generative musical transition sequencer for the Music Hackspace London
December 2026 hackathon (Halina Rice challenge). Philosophy: **match rhythmic
structures, not tempos**. The engine analyses two tracks and generates a new,
editable rhythmic layer (two bridge voices) that is compatible with the
outgoing track and morphs to be compatible with the incoming track. The
original tracks are never modified, stretched or resampled for tempo.

## Hard rules

- **No Python anywhere.** Not for scripts, tests, tooling, prototyping or
  build steps. Use Rust, Dart/Flutter, zsh/bash (`scripts/`), or C++.
- **`RiceDemoFiles/` is restricted artist material.** Never read, copy, hash,
  print, analyse by hand, summarise or commit anything from it. It is
  gitignored. Only the finished engine, run locally by the user, may process
  it. Develop and test with the synthetic demo tracks (`rb-synthesis::demo`).
- No network access at runtime, no telemetry, no cloud processing.
- The original audio files are only ever read. Exports contain only newly
  generated material unless the user explicitly asks for the audition mix.
- Don't do any tests yourself, generate the code and get me to feedback. Don't generate any audio.

## Layout

- `engine/` — Rust workspace (`cd engine && cargo build --workspace`).
  - `core/` (`rb-core`): shared types, config, maths (curves, morph, subdivision
    matching, phase integration), `AudioBuffer`. **The contract.** Read
    `engine/core/src/*.rs` before writing any other crate.
  - `rhythm/` (`rb-rhythm`): Bjorklund/Euclidean patterns, presets, counter
    rhythms, extracted/custom patterns, rotation/phase optimisation.
  - `sequencer/` (`rb-sequencer`): absolute-time event scheduling along a
    phase-continuous master clock; pattern changes at cycle boundaries.
  - `synthesis/` (`rb-synthesis`): bridge instruments, one-shot rendering,
    audition mix, synthetic demo tracks A (120 BPM) and B (170 BPM).
  - `audio/` (`rb-audio`): WAV loading, resampling, overviews, cpal playback
    transport (sample position is the authoritative clock).
  - `analysis/` (`rb-analysis`): STFT → bands → onset envelopes → rhythmic
    periodicity (FFT + autocorrelation) → `RhythmicComponent`s, BPM, chroma.
  - `transition/` (`rb-transition`): relationships, candidates, scoring,
    composing a `TransitionPlan` (events for both voices + morph table).
  - `export/` (`rb-export`): MIDI (midly), WAV stems (hound), JSON manifest,
    Strudel code + one-shot samples.
  - `midi/` (`rb-midi`): live MIDI out (midir / CoreMIDI) of the eight LED
    lanes (`rb-transition::leds`), locked to the player's transport clock.
  - `live/` (`rb-live`): optional link to Ableton Live (localhost OSC with the
    "Rhythmic Bridge Link" Max for Live device it generates); see docs/ABLETON_LIVE.md.
  - `ffi/` (`rb-ffi`): C ABI cdylib with JSON commands, used by Flutter.
  - `cli/` (`rb-cli`): standalone command-line driver for everything.
- `app/` — Flutter macOS desktop app (`cd app && flutter run -d macos`).
- `docs/` — ARCHITECTURE.md (read it), MATHS.md, BUILD.md, FEATURES.md.
- `scripts/` — zsh build/run/clean scripts.
- `examples/` — synthetic material and CLI example outputs.

## Conventions

- Times are `f64` seconds on the **audition timeline** (t = 0 is the start of
  the audition pre-roll; `transition_start = timeline.pre_roll`). Exporters
  subtract the chosen origin. Sample positions are `u64`.
- Audio is `f32`, interleaved, in `rb_core::AudioBuffer { sample_rate, channels, data }`.
- Every public type derives `serde::{Serialize, Deserialize}` and `Clone, Debug`;
  config structs use `#[serde(default)]` so partial JSON works.
- Library code never panics on user input: return `rb_core::RbError`.
- Generation is deterministic: all randomness goes through `rb_core::Rng` with a seed.
- Each crate has unit tests (`cargo test -p <crate>`); keep them fast (< 5 s).
- Do not add dependencies outside `[workspace.dependencies]` without a reason;
  verify an API against the downloaded source in `~/.cargo/registry` when unsure.
- Flutter: one file per panel under `app/lib/panels/`, painters under
  `app/lib/painters/`, engine binding under `app/lib/engine/`. Visuals must
  reflect the engine's actual events and transport position, never a decorative
  timer.
