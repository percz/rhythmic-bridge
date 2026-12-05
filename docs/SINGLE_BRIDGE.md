# The single Euclidean bridge (default algorithm)

Refinement of 5 December 2026, following the Strudel experiments. The
earlier morph-plus-counter algorithm stays available as "Morph + counter
(experimental)"; it is no longer the default.

> Rather than continuously morphing between two rhythmic structures,
> generate a third rhythmic structure that can coexist with both of them.

## Layers

1. Track A at its native tempo (audition only).
2. Outgoing reference: Track A's selected rhythm, square synth, C4.
3. The Euclidean bridge: one pattern for the whole transition, square synth, C3.
4. Incoming reference: Track B's selected rhythm ÷ divider, square synth, C3.
5. Track B at its native tempo (audition only).

## Maths

```
FA = BPM_A × S_A / 60                     Track A's reference rate (or a selected component)
FB = (BPM_B × S_B / 60) / divider         S_B = the subdivision closest to FA (or a component)
k / n0 = FB / FA                          exact by GCD for integer BPMs, else bounded approximation
cycle = n0 / FA                           unchanged by the grid offset
N = max(k, n0 + GridOffset)               the bridge's own step count
bridge = E(k, N), step = cycle / N, average rate = k / cycle = FB
```

120 → 170, S_A = 3, divider 2: FA = 6 Hz, FB = 2.833 Hz, 17/36, GridOffset 5
→ **E(17,41)**, 6 s cycle, 146.3 ms steps (Track A's grid is 166.7 ms),
2.833 Hz on average. An exact average rate does not put every bridge note on
a Track B note: only the long-term rates agree.

When FB > FA (k > n0) the bridge simply has more pulses than the
relationship's steps and N is widened to at least k; no invalid pattern is
produced.

## Timing

- Cycles are anchored at Track B's launch plus an absolute phase and extend
  backwards, so the pattern never restarts when a track enters or leaves.
- Rotation moves onsets inside the pattern; phase moves the clock. They are
  independent.
- Entry overlap: outgoing reference × cos(P·π/2), bridge × sin(P·π/2) over the
  overlap starting at the bridge entrance (default 8 s = 4 bars of Track A).
- Exit overlap: bridge × cos, incoming reference × sin over the overlap
  ending at the bridge exit (default 0 = immediate handover).
- Gains are applied as velocity so the MIDI carries them too.
- Dynamic gating (optional, reference layers only): a reference note at t
  plays if its distance to the nearest tick of the other track's reference
  clock is ≤ `max − (max − min) · sin(progress · π)` (0 / 185 ms default).
  Skipped notes are kept in the plan as `gated` and drawn dimmed.

## Default arrangement (cycles of four Track A beats, 2 s at 120 BPM)

| Event | Time |
|---|---:|
| Track A starts, outgoing reference starts | 0 s |
| Bridge starts fading in | 16 s |
| Outgoing reference has faded out | 24 s |
| Track A ends | 48 s |
| Track B starts | 56 s (a bridge cycle starts here) |
| Bridge ends, incoming reference takes over | 84 s |
| End | 100 s |

The sources do not overlap; the bridge carries the 8 s between them.

## Acceptance (all checked by automated tests)

| Criterion | Test |
|---|---|
| FA = 6 Hz, FB = 2.833 Hz, 17/36, GridOffset 5 → E(17,41), 6 s cycle, 2.833 Hz | `single::tests::acceptance_numbers_for_the_default_demo` |
| Grid offsets give E(17,29)…E(17,45) with the same cycle and 17 notes per cycle; offset 0 sits on Track A's grid, offset 5 does not | `grid_offset_changes_note_timing_but_not_cycle_or_rate` |
| Rotation keeps the pulse count | `rotation_keeps_the_pulse_count` |
| One continuous pattern, cycle at Track B's launch, phase independent | `one_continuous_pattern_aligned_to_track_b_launch` |
| Strudel arrangement, equal-power entry overlap, references on C4/C3 | `arrangement_and_overlaps_match_the_strudel_reference` |
| Gating can be switched off; the bridge is never gated | `gating_skips_reference_notes_deterministically_and_can_be_disabled` |
| Changing BPM recalculates a valid relationship (95/145/180/200; faster B) | `changing_bpm_recalculates_a_valid_relationship` |
| Rings show 36 / 17 of 41 / 17 per cycle | app `models_test` |
| Bridge exported on its own (MIDI + stem), references and generated layer separately | CLI `verify`, FFI and app integration tests |
| Original recordings are only read | engine loads files read-only; exports never contain sources except the explicit audition mix |

## Not yet

- No listening test in Ableton, Strudel or Klang Studio from this side.
- Strudel and Klang exports contain the bridge only, not the reference layers.
- The morph chart in the rhythm panel is not meaningful for the single
  bridge (its lanes are constant); the rings and linear view are.
