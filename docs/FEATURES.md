# Feature status — 5 December 2026

**Works** means verified by an automated test or seen working in the running
app. **Partial** means implemented but not fully verified, or reduced in
scope. Nothing marked Works has been tried in Ableton Live, Strudel or Klang
Studio unless the row says so.

How it was checked: 311 Rust tests, 10 Flutter widget tests against real
engine output, and one macOS integration test that drives the real app and
engine end to end. The integration test covers the demo, playback, candidates,
recomposition, all seven mixes and export. Screenshots it rendered are in
`docs/screenshots/`.

## Single Euclidean bridge (default since 5 Dec 2026)

See `docs/SINGLE_BRIDGE.md`. Works: relationship and approximations, grid offset, steps, rotation, phase, cycle, entry/exit overlaps, optional gating, the Strudel arrangement, three-ring view, simplified controls, step-variation candidates with metrics, bridge/reference/generated-layer exports. Not listened to in Ableton yet.

## Rhythm engine (morph mode, now experimental)

| Feature | Status | Notes |
|---|---|---|
| Euclidean rhythms (Bjorklund, rotation, presets) | Works | Identical to Strudel's `bjork`; validated ranges. |
| Morph maths (K, N, cycle = K/f, curves) | Works | Linear, smoothstep, exponential, stepped, keyframes. |
| Phase-continuous scheduling | Works | No gaps, double hits or restarts, tested for every curve. |
| Start alignment to Track A, end landing on Track B | Works | Joins measure 0 ms offset on the demos. |
| Two bridge voices, locked counter K2 = round(K1·ratio) | Works | Actual ratio shown in the app. |
| Independent counter voice (own clock or exact fraction) | Works | Engine tests; selectable in the controls. |
| Rhythm types (auto, fixed, morph, extracted, straight, subdivision, polymetric, custom) | Works | All schedule in tests; extracted needs a component with onsets. |
| Swing, timing variation, accents, velocity, note length, fades | Works | Deterministic for a seed. |
| Pitch: fixed, arpeggio, percussion | Works | |

## Analysis and matching

| Feature | Status | Notes |
|---|---|---|
| STFT, six bands, onset envelopes, transients | Works | On synthetic audio. |
| Rhythmic periodicity 0.5–20 Hz, harmonics flagged | Works | Finds 6 Hz and 5.667 Hz in the demo audio. |
| BPM estimate | Works | 120.00 / 170.00 on the demo. Not tried on real recordings. |
| Silence and noise report insufficient rhythm | Works | Engine tests. |
| Chroma and key suggestion | Partial | Engine works; the suggestion appears only after audio analysis. |
| Relationships, ratios, phrase durations | Works | |
| Five candidate categories with explanations, locks respected | Works | The score is labelled a heuristic. |
| Regenerate respecting locks | Partial | Engine tested; UI button wired but not exercised by a test. |

## App

| Feature | Status | Notes |
|---|---|---|
| Transport, seek, loop, preview volume, space bar | Works | Integration test: position advances while playing. |
| Seven audition mixes | Works | All rendered in the integration test. |
| Duck Track A and Track B under the bridge (sidechain compression) | Untested | Audition mix only; `ducking.depth_a_db` / `depth_b_db`, 0 = off. |
| Bridge note matched to both tracks (common tone) | Untested | `single.match_note`, on by default; see MATHS.md §11. |
| Hi-hat is always unpitched percussion | Untested | Enforced by `TransitionConfig::normalize` (MIDI note 42 by default); no pitch-mode choice in the UI. |
| Snapping Rotation / Steps sliders and fitting bridge-note chips | Untested | `single.rotation_stops`, `step_stops`, `note_fits`; ⌥-drag or "any value" for free values; see MATHS.md §11–12. |
| Eight LEDs (bridge family) and live MIDI out | Untested | "Bridge out" panel, first tab; LEDs show without MIDI; CoreMIDI or virtual port. |
| Demo mode, presets, known/analyse switch, BPM fields | Works | Demo generates on first launch. |
| Load WAV/AIFF/FLAC/MP3 per track | Partial | Engine and FFI tested; file dialog not exercised by a test. |
| Ableton Live link (Live / Load tabs) | Built, not yet tried in Live | Max for Live device reports the set over localhost UDP; Track A sampled from an audio input (SAMPLING), Track B from its clip file, launched from the app. OSC, link and device-file unit tests only. See [ABLETON_LIVE.md](ABLETON_LIVE.md). |
| Bar alignment (12 o'clock on the tracks' bars) | Built, not yet listened to | Switch in Musical controls and Morph and transition, off by default; CLI `--align-bars`. Moves the cycles onto Track A's bar start and Track B's launch and start point onto a cycle start; beat 1 is the analysed beat phase, with a per-track shift. Unit tests written, not run. See [SINGLE_BRIDGE.md](SINGLE_BRIDGE.md). |
| Smooth pattern changes (morph) | Built, not yet listened to | Switch in Morph and transition, off by default; CLI `--smooth-pattern`. Between the two end Euclidean patterns the notes leave or arrive one at a time, softened for a cycle, instead of a fresh pattern per cycle. Unit tests written, not run. See [MATHS.md](MATHS.md) §4. |
| Waveform, analysis region drag, transition point | Partial | Region always highlighted (outside dimmed); defaults to the last 4 bars of A and first 4 bars of B; dragging not tested. |
| Component list, select for primary or secondary | Works | Widget test. |
| Audition a component (click / filtered preview) | Partial | Engine tested; not listened to from the app. |
| Manual rhythm entry (Hz) | Partial | Wired to the config; not tested from the UI. |
| Rhythmic spectrum with band and unit switch, click a peak | Works | Widget test renders it. |
| Circular rings with playhead and flashes: Track A, primary, secondary, Track B | Works | Matches the engine's cycle at the transport position (screenshots). |
| Tap/right-click a step to edit, steps/pulses/rotation, presets | Partial | Wired; tapping the ring is not covered by a test. |
| Linear sequencer and absolute-time view | Partial | Cycle view verified in screenshots; absolute view not checked. |
| Morph chart, scrubber, loop cycle/stage | Partial | Chart and scrubber shown; loop buttons not tested. |
| Transition timeline with draggable handles | Partial | Renders correctly; dragging not tested. |
| Musical controls and locks | Works | Widget test edits pulses and the counter ratio; other fields share the same mechanism. |
| Export with timing mode, rate, bit depth, Strudel + Klang | Works | Integration test exports through the app. |
| Send to Ableton | Not implemented | Disabled button with a tooltip. |
| Stem import | Not implemented | Disabled menu entry; the engine's data model supports stems. |

## Output and integration

| Feature | Status | Notes |
|---|---|---|
| Per-voice and combined MIDI, fixed tempo and tempo map | Works | Round trip within 0.26 ms. Not loaded into Ableton. |
| Absolute-time audio mode | Works | No MIDI, stems carry the timing. |
| 24-bit stems, identical length, combined = sum | Works | Verified on every demo. |
| Audition mix only on request, clearly named | Works | |
| Strudel code (synth and samples variants) | Partial | Checked against Strudel's source; not played on strudel.cc. |
| Klang Studio `Bridge_Sequence.k` and synths | Partial | Generated file compiles and plays against a mock; not opened in Klang Studio. |
| Max for Live, VST3/AU | Not implemented | Investigation notes in `integrations/ableton/README.md`. |
| Live MIDI output | Not implemented | |
| Source separation | Not implemented | Ableton's own stem separation is the intended route. |
| Cache cleanup | Works | `clean_caches` command and `scripts/clean_caches.sh`. |

## Known limitations

- The default Euclidean bridge starts on an 8 Hz grid with gaps rather than
  Track A's even 6 Hz triplets (see `docs/ENGINE_VERIFICATION.md`). The
  straight-pulse candidate matches both ends literally.
- Playback pre-renders the mix, so every edit re-renders (about 0.1 s).
- Only synthetic material has been analysed.
