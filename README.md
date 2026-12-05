# Rhythmic Bridge

**Match rhythmic structures, not tempos.** Rather than morphing between two rhythmic structures, generate a third that can coexist with both. A generative musical transition
sequencer built for the Music Hackspace London hackathon (December 2026),
answering Halina Rice's challenge: transitions between tracks whose tempos
jump in ways beatmatching cannot handle (120 → 170 BPM).

Instead of stretching or re-timing either track, Rhythmic Bridge analyses the
rhythmic frequencies inside both pieces (not just their BPM), finds the
secondary structures that are surprisingly close (eighth-note triplets at 120
BPM are 6 Hz; straight eighths at 170 BPM are 5.667 Hz), and composes a new,
editable layer — two bridge voices built from Euclidean rhythms whose average
frequency and pattern morph from the outgoing structure to the incoming one on
a phase-continuous master clock. The originals keep their identity and tempo;
the bridge is a third structure through which their clocks can coexist.

Everything runs locally. Nothing is uploaded.

## What you get

* **Rust engine** (`engine/`): audio loading, two-stage spectral/rhythmic
  analysis, rhythmic-relationship matching, candidate generation with an
  interpretable score, Euclidean/Bjorklund patterns, phase-continuous
  scheduling, built-in audition instruments, synthetic demo tracks, playback,
  MIDI + WAV stem export, Strudel and Klang Studio export. Independently
  testable; a CLI drives all of it.
* **Flutter macOS app** (`app/`): transport, source-track panels with waveform,
  detected components and rhythmic-frequency spectrum, animated circular and
  linear Euclidean views with a morph scrubber, musical controls with
  parameter locks, transition timeline, candidates and export.
* **Non-destructive output**: separate MIDI clips and 24-bit stems for each
  bridge voice (plus a combined file), with identical origins and a manifest
  that explains the timing mode. Drag them into your Ableton Live set next to
  the untouched originals.
* **Klang Studio** instruments (`integrations/klang/`) that play the exported
  MIDI live in Ableton, a generated self-playing bridge, and a micro-nudge
  effect for the source tracks.

See `docs/BUILD.md` to build and run, `docs/ARCHITECTURE.md` for the design,
`docs/MATHS.md` for the maths, `docs/FEATURES.md` for what works and what is
future work, and `integrations/ableton/README.md` for the Ableton workflow.

## Quick start

```bash
cd engine && cargo build --workspace --release && target/release/rb-cli demo --mode known --out ../examples/demo
```

```bash
scripts/run_app.sh
```

## Rules of the house

No Python anywhere. The artist's recordings are processed locally only and
never enter the repository (`RiceDemoFiles/` is gitignored); develop with the
synthetic demo tracks. `scripts/clean_caches.sh` removes caches and generated
derivatives after the event.
