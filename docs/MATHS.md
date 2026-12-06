# Rhythmic Bridge — Mathematics

This is the maths the engine implements, written for a musician-engineer.
Everything below is in `engine/core` (`morph.rs`, `subdivision.rs`, `curve.rs`)
and `engine/sequencer`; the tests in those crates check each formula.

## 1. Rhythmic frequency

A rhythmic structure is described by how many events it produces per second,
not by the song's BPM. For a conventional subdivision of the beat:

```
F = BPM × S / 60          S = subdivisions per beat
```

| Track | BPM | Subdivision | F |
|---|---|---|---|
| A | 120 | eighth-note triplets, S = 3 | 6.000 Hz |
| B | 170 | straight eighths, S = 2 | 5.667 Hz |
| B' | 180 | straight eighths, S = 2 | 6.000 Hz |

The BPMs differ by 41.7 %, the secondary rhythms by 5.6 %. The bridge follows
the secondary structure, so the listener has something continuous to hold on
to while the dominant pulse changes around it.

## 2. Comparing two rhythmic frequencies

* Logarithmic distance: `d = |log2(F_B / F_A)|` (0 = identical, 1 = an octave).
* Relative difference: `|F_B − F_A| / F_A`.
* Simple integer relationships `F_B / F_A ≈ p/q` for
  `1:1, 1:2, 2:3, 3:4, 4:5, 5:7, …` with deviation `|log2((F_B/F_A)/(p/q))|`.
* Best subdivision of B for a target frequency: the `S ∈ {1,2,3,4,6,8}` that
  minimises `|log2((BPM_B × S / 60) / F_A)|`.
* Phrase durations: `n_A` beats at BPM A versus `n_B` beats at BPM B,
  `n × 60 / BPM`; pairs whose durations agree within a tolerance are reported
  (5 beats at 120 = 2.5 s ≈ 7 beats at 170 = 2.471 s; 12 beats at 120 = 6 s =
  17 beats at 170). Multiples of a reduced pair are dropped.

## 3. Euclidean rhythms

`E(K, N)` distributes `K` pulses as evenly as possible over `N` steps
(Bjorklund). Canonical forms start with a pulse: `E(3,8) = x..x..x.`,
`E(5,8) = x.xx.xx.`, `E(12,16) = x.xxx.xxx.xxx.xx`. Rotation by `r` moves the
pattern right by `r` steps. A manually edited pattern is a custom pattern.

The counter voice shares the grid: `K₂ = max(1, round(K₁ × ratio))` with a
default ratio of 2/3 and rotation 2 steps. Because `K₂` is an integer the
actual ratio `K₂/K₁` is displayed (12 → 8 gives exactly 2/3; 10 → 7 gives 0.7).

## 4. Dynamic morph

With transition progress `T ∈ [0,1]` (after the chosen curve, §6):

```
BPM(T) = BPM_A + (BPM_B − BPM_A) × T
F(T)   = F_A + (F_B − F_A) × T
K(T)   = max(1, round(F(T) × 240 / BPM(T)))      pulses per virtual 4-beat bar
N(T)   = max(16, K(T))                             steps
cycle  = K(T) / F(T)                               seconds
```

`cycle = K/F` is the important line: rounding `K` to an integer never changes
the intended average frequency, because the cycle length is stretched to
compensate. For 120 → 170:

| T | BPM | F (Hz) | K | N | cycle (s) |
|---|---|---|---|---|---|
| 0.00 | 120 | 6.000 | 12 | 16 | 2.000 |
| 0.25 | 132.5 | 5.917 | 11 | 16 | 1.859 |
| 0.50 | 145 | 5.833 | 10 | 16 | 1.714 |
| 0.75 | 157.5 | 5.750 | 9 | 16 | 1.565 |
| 1.00 | 170 | 5.667 | 8 | 16 | 1.412 |

The "virtual BPM" is a parameter of the generator only. Neither track is
retimed.

### Smooth pattern changes (added 6 Dec 2026, off by default, not yet listened to)

The timing above is continuous, but the pattern is not: each cycle is a fresh
`E(K, N)`, which spreads its notes afresh, so several notes move each time
`K` changes by one. With **Change the pattern one note at a time**
on (Morph and transition; CLI `--smooth-pattern`; config
`morph.smooth_pattern`) the cycles in between are built from the two end
patterns `S = E(K_A, N)` and `E = E(K_B, N)` instead:

- notes in both `S` and `E` play for the whole morph;
- the notes only in `S` leave one at a time, the notes only in `E` arrive one
  at a time, and the cycle's pattern is the one with exactly `K(T)` notes
  (when notes both leave and arrive, `T` sets how many have arrived);
- the order: each time the most crowded note leaves (smallest distance to
  its neighbours on both sides), then the one furthest from those already
  gone, so the changes spread around the cycle. Arrivals are the same rule
  run backwards from `E`. For 12 → 8 of 16 steps, `E` is a subset of `S` and
  steps 3, 11, 7, 15 leave in that order;
- a note is played at half level in its last cycle before it leaves and its
  first after it arrives.

`K(T)`, `N` and the cycle length are unchanged, so the average frequency is
too. Only the two end patterns are Euclidean; the ones in between are shown
as `custom K/N`. It needs the same `N` at both ends (otherwise it is not
used, and the plan's notes say so), and applies to the automatic Euclidean
and Euclidean-morph rhythms of both voices, including a locked counter. The
default morph has about one cycle per value of `K`, so each note gets one
softened cycle; a longer morph gives the same changes more room.

## 5. Phase continuity

The master phase counts pulses:

```
Φ(t) = ∫₀ᵗ F(τ) dτ
```

For a linear morph of duration `D` this is `Φ(t) = F_A t + (F_B − F_A) t² / (2D)`;
for any other curve the engine integrates numerically (trapezoidal, 1 ms steps,
exact for the linear case). Cycle `c` starts at phase `Φ_c` and ends at
`Φ_c + K_c`; step `i` of a cycle with `N_c` steps fires when
`Φ(t) = Φ_c + K_c × i / N_c`. Because `Φ` is continuous and monotonic and the
pattern only changes at cycle boundaries:

* no step is skipped or doubled when `K` or `N` changes,
* the instantaneous frequency can change inside a cycle without a jump,
* the average pulse rate over any cycle is exactly the intended `F`.

Phase alignment: cycle 0 starts on the first Track A beat after the voice
entrance, so the bridge's first virtual bar coincides with A's beat grid
(the selected component's own pulses are the fallback when no beat grid is known). At the far end an optional correction adds
`δ × smoothstep(T)` to the phase, `|δ| ≤ ½ pulse`, so the final cycles land on
Track B's pulses; spread over the morph this is an inaudible frequency tweak.

## 6. Curves

`T = c(u)` with `u` the normalised time inside the morph window:
linear `u`; smoothstep `3u² − 2u³`; exponential `u^k`; stepped
`floor(u·s)/(s−1)` for `s` stages; keyframes piecewise-linear through user
points. The phase integral uses the curved frequency, so stepped morphs are
sequences of exact constant-frequency cycles.

## 7. Timeline

Stage times are relative to the transition start (default pre-roll 8 s,
duration 16 s, post-roll 8 s). Defaults: primary voice 0–16 s, secondary
3–15.5 s, morph 5–12 s, Track B launches at 12 s. Exports use the transition
start as origin so stems and MIDI can be dropped at the transition point in
Track A.

## 8. MIDI timing

Events are generated in absolute seconds and converted at export time:

```
beats = t × BPM_host / 60                      fixed host tempo
beats = ∫ BPM_host(t) / 60 dt                  known tempo-change timeline
ticks = beats × PPQN                           PPQN = 960
```

A MIDI clip in Ableton follows the Live Set tempo, so the chosen mode must
match what the set will do. The rendered stems (Warp off) are the only
representation that is independent of the host tempo.

## 9. Analysis (what the numbers mean)

Stage A: STFT at 22.05 kHz, 2048-point Hann, hop 256 (86 frames/s). Six
bands (20–100, 100–300, 300–1k, 1–4k, 4–8k, 8k–Nyquist Hz). Per band: log
energy, positive spectral flux (the onset envelope), onset times.

Stage B: for each band's onset envelope, overlapping 8–16 s windows, FFT
(zero-padded) and autocorrelation combined into a rhythmic spectrum over
0.5–20 Hz. Peaks are interpolated parabolically; persistence across windows and
prominence give confidence. Phase: `arg Σ env[n] e^{−i2πf n/fr}`. Peaks at
integer multiples of a stronger peak in the same band are flagged as harmonics.
Silence or noise yields "insufficient rhythmic information", not invented
rhythms.

## 10. Candidate scoring

Interpretable weights (renormalised when a feature is unavailable):
rhythmic compatibility 0.35, phase/onset alignment 0.25, accent compatibility
0.15, energy continuity 0.15, harmonic compatibility 0.10. The score orders
candidates; it is not a measurement of musical quality.

## 11. Bridge note (common-tone pedal)

With `single.match_note` (on by default) and a fixed bridge pitch, the bridge
note is chosen from the chroma of Track A's outgoing region and Track B's
incoming region (12 pitch-class shares `c[q]`, normalised to sum 1). For each
pitch class `p`:

    fit(p) = Σ_q c[q] · W(ic(p − q))

where `ic` is the interval class 0..6 and
`W = [1.0, −1.0, −0.3, 0.5, 0.5, 0.7, −0.6]` (unison, semitone, whole tone,
minor third, major third, fourth/fifth, tritone). The bridge takes
`argmax_p min(fit_A(p), fit_B(p))` (ties: the larger sum), so it fits both
harmonies rather than one, and usually lands on a tone the two keys share. It
is placed in the octave nearest the configured note. Without chroma for both
tracks (silence, unpitched material, known demo parameters) the configured
note is used. Code: `rb-transition::harmony`.

The same score ranks all 12 pitch classes (`harmony::rank_pitch_classes`,
reported as `single.note_fits`). When the note is set by hand, the app offers
only the classes with `min(fit_A, fit_B) ≥ 0`: a note that clashes with either
track is hidden unless "all notes" is chosen.

## 12. Suggested rotations and step counts

The Rotation and Steps sliders snap to values the engine reports in the
bridge summary. Hold ⌥ while dragging, or choose "any value", to reach the
others.

**Rotations** (`single.rotation_stops`, `rotation_stops` in
`rb-transition::single`). E(k, N) repeats after `N / gcd(k, N)` rotations, so
only those are considered (shown as 0..N−1). A rotation is suggested when:

- it puts a note on the cycle's first step (Track B's launch + phase), which
  is true of exactly k of the N rotations when k and N share no factor; or
- it puts the most notes within a quarter step of a track's reference ticks.
  The ticks are taken while that track plays (Track A from one cycle before
  the bridge meets it until its exit, Track B from its launch) and folded into
  one bridge cycle. One best rotation is reported for each track.

**Step counts** (`single.step_stops`, `step_stops`). A cycle of `C` seconds
holds `C · BPM / 60 · s` steps of a track's subdivision `s`
(1, 2, 3, 4, 6, 8 per beat). Wherever that is a whole number (within 0.05),
N equals it and every bridge step lands on that track's grid. In the 120 → 170
demo (6 s cycle) that gives 24, 36, 48, 72, 96 for Track A and 17, 34, 51, 68,
102 for Track B. The bridge's own grid `max(k, n0 + grid_offset)` (41 in the
demo) is always offered. Choosing it returns the count to the grid offset
(`steps = null`). Only counts in `k..=128` are listed.
