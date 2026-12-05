# Engine verification — 5 December 2026

Release build of the Rust engine on an Apple M1. All numbers below come from
`engine/target/release/rb-cli`; each demo's full printout is in
`examples/<demo>/report.txt`. The rendered audio is not committed: regenerate
it with the commands below.

```bash
cd engine && cargo build --release -p rb-cli -p rb-ffi && cargo test --workspace
```

```bash
engine/target/release/rb-cli demo --mode known --out examples/demo_120_170_known --all-mixes
```

`--mode auto` analyses the generated audio instead of using the known
parameters; `--bpm-b 95|145|180|200` selects the other presets;
`--candidate 2` picks the straight-pulse candidate.

## Tests

311 tests pass across the ten crates (`cargo test --workspace`), and
`cargo clippy --workspace --all-targets -- -D warnings` is clean.

## The 120 → 170 BPM bridge

| Check | Known parameters | Automatic analysis |
|---|---|---|
| Detected BPM A / B | given: 120 / 170 | 120.00 / 170.00 |
| Chosen rhythm | a_synth 6.000 Hz → b_hats 5.667 Hz | 6.000 Hz (bass band) → 5.667 Hz (synth band) |
| First primary cycle | E(12,16), 2.000 s, 6.000 Hz | E(12,16), 2.000 s, 6.000 Hz |
| Last primary cycle | E(8,16), 1.412 s, 5.667 Hz | E(8,16), 1.412 s, 5.667 Hz |
| Event rate, first / last full cycle | 6.000 / 5.667 Hz | 6.000 / 5.667 Hz |
| Counter voice | E(8,16) rot 2 → E(5,16) rot 2, actual ratio 0.667 | same |
| Continuity (no gaps, double hits or resets) | pass | pass |
| End-phase correction | −29.4 ms spread over the morph | −24.3 ms |
| Track A / Track B offset at the joins | 0.0 / 0.0 ms | 0.0 / 0.0 ms |
| MIDI round trip, max error | 0.26 ms | 0.26 ms |
| Stems | equal length, combined = sum (1.2e-7), peak −8.5 dBFS, 24-bit 48 kHz | same |

Pattern sequence of the primary voice (known mode): E(12,16) ×3, E(11,16),
E(10,16), E(9,16), then E(8,16) from the end of the morph.

## What the stems actually play

`rb-cli measure` analyses a rendered stem the way the engine analyses a track.
Measured on the first and last 4.5 s of the primary voice (stem time 0 is the
transition start):

| Candidate | Start | End |
|---|---|---|
| 1, Euclidean morph (default) | 8.00 Hz and 2.00 Hz | 5.66 Hz |
| 2, straight pulse | 6.00 Hz | 5.66 Hz |
| 120 → 180, Euclidean morph | 8.00 Hz and 2.00 Hz | 5.99 Hz |

**The Euclidean candidate does not literally sound like Track A's 6 Hz
triplets at the start.** E(12,16) places 12 hits on a 16-step grid of 1/8 s,
so its average rate is 6 per second but the ear hears an 8 Hz grid with gaps,
repeating every 2 s bar. This is what the brief's formula (`N = max(16, K)`)
produces whenever K is below 16. The end, E(8,16), is an even 5.667 Hz and
matches Track B exactly. The straight-pulse candidate matches both ends
literally.

**Decision (5 Dec 2026, after listening):** the Euclidean morph stays the
default; the straight pulse remains available as candidate 2.

## Other presets (known parameters)

| Preset | Chosen rhythm | Change | K/N start → end | Verify |
|---|---|---|---|---|
| 120 → 95 | 4.000 → 3.167 Hz | 20.8 % | 8/16 → 8/16 (2.000 → 2.526 s) | pass |
| 120 → 145 | 4.000 → 4.833 Hz | 20.8 % | 8/16 → 8/16 (2.000 → 1.655 s) | pass |
| 120 → 170 | 6.000 → 5.667 Hz | 5.6 % | 12/16 → 8/16 | pass |
| 120 → 180 | 6.000 → 6.000 Hz | 0 % | 12/16 → 8/16 (2.000 → 1.333 s) | pass |
| 120 → 200 | 6.000 → 6.667 Hz | 11.1 % | 12/16 → 8/16 (2.000 → 1.200 s) | pass |

At 95 and 145 BPM the engine picks Track A's 4 Hz eighth-note bass instead of
the 6 Hz triplets. That is correct for this material: synthetic Track B only
has eighth notes, and 4 Hz is the closer match. The change is still about 21 %.

## Timings (release)

| Stage | Time |
|---|---|
| Generate two 32 s demo tracks | 125 ms |
| Analyse a 24–32 s region | 50–70 ms |
| Compose | under 3 ms |
| Render both voices | 85 ms |
| Export (stems, MIDI, Strudel, Klang, manifest) | 80 ms |

## Not verified

- **Ableton:** the MIDI files and stems have not been loaded into Live.
- **Strudel:** the snippets have not been played on strudel.cc. The Bjorklund
  algorithm and the euclidRot rotation were checked against Strudel's own
  source.
- **Klang:** `Bridge_Sequence.k` compiles and plays correctly against a mock
  of the Klang API (first onset within 1 ms, every event triggered). It has
  not been compiled in Klang Studio itself.
- **Real recordings:** only synthetic material was analysed. On the auto
  demo, the analysed phases are 6–33 ms late (onset-detection bias). The
  start alignment now snaps to the selected component's pulse, so the joins
  measure 0 ms offset. Real mixes may need the nudge suggestions.
- **The Flutter app:** it is not built against the engine yet.
