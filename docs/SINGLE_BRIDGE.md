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

## Density (added 5 Dec 2026, not yet listened to)

`single.density` chooses how many notes the bridge plays per cycle. The
relationship still sets the cycle; only the note count changes.

| Value | Notes per cycle | 120 → 170 |
|---|---|---|
| `reference` (default) | k of the relationship: the average rate is Track B's reference | 17 → E(17,41), 170 per minute |
| `between` | nearest to √(BPM_A · BPM_B) per minute | 14 → E(14,41), 140 per minute |
| `target` | nearest to `density_bpm` per minute | e.g. 120 → 12 |

In one 6 s cycle Track A has 12 beats and Track B has 17, so 14 sits between
them. With `between` or `target` the average rate is no longer Track B's
reference. If the count exceeds the grid, the grid widens.

## Fill (added 5 Dec 2026, not yet listened to)

The fill is the secondary voice (a hi-hat by default) on the bridge's own
cycle and step grid, so it cannot drift from the bridge. `single.fill_mode`:

- `complement` (default): every step the bridge leaves empty. Bridge + fill
  then play every step: one even pulse (146.3 ms for E(17,41)).
- `every_step`: all steps.
- `every_other`: every second step (an odd grid drops its last step).

Its level follows the tracks: `fill_under_tracks` (default 0.4) while a track
is at full gain, rising to full level as both tracks' gain envelopes fall, so
it is loudest in the gap between Track A ending and Track B starting. It is
applied as velocity, so the MIDI carries it. Switch it off with
`secondary.enabled = false`. Exports: `Bridge_02_Fill.wav` / `.mid`, and it is
part of `Generated_Layer.wav` and `Bridge_Combined.mid`.

The "Track A + bridge" and "Track B + bridge" audition mixes contain the
bridge only; "Bridge" and "Full" include the fill, "Secondary" is the fill alone.

## Following the tracks' notes (added 5 Dec 2026, not yet listened to)

`single.follow_tracks` makes the bridge play Track A's strongest notes and
then change to Track B's. It takes precedence over `match_note`.

- The notes come from each track's chroma (the FFT-based pitch-class
  analysis of its region): the `follow_notes` strongest pitch classes
  (default 3), leaving out any weaker than half the strongest, placed in the
  octave nearest the configured bridge note.
- Each bridge note's place in the cycle picks its pitch (strongest first), so
  the figure repeats every cycle and a cycle starts on the strongest note.
- The change is at `note_change` between Track A's exit (0) and Track B's
  launch (1, the default).
- The outgoing and incoming references take their own track's strongest
  note, in their own octave.
- A track without a pitch analysis keeps the configured note. The synthetic
  demo has one only in "Analyse" mode.

### Note patterns

With `follow_pattern` (default on) the bridge plays the note each track has
at that position of its bars, not just its strongest notes in turn.

- Analysis: the same FFT peaks as the chroma, but summed per eighth-note step
  of the track's beat grid and folded over 4, 2 or 1 bars (the longest that
  repeats at least twice in the analysed region). A step's note is its
  strongest pitch class when that holds at least 30 % of the step's pitch
  energy and the step is not near-silent; otherwise the step has no note.
  Stored as `chroma.pattern` in the analysis result. It needs a BPM estimate.
- Playback: each bridge note's time is mapped to the track's own time (Track
  A's continues past its end, Track B's runs back before its launch), then to
  a step of the pattern. Steps without a note, and tracks without a pattern,
  use the strongest notes in turn.
- Limits: one note per step, usually the bass or the loudest line; 4/4 is
  assumed; a kick drum's pitch can win a step.

### In the morph algorithm

The same settings (`single.follow_tracks`, `follow_notes`, `follow_pattern`,
`note_change`) apply to "Morph + counter": every voice with a fixed pitch
(the primary, and the counter when it is pitched) plays Track A's notes and
then Track B's, each in its own register. Arpeggio and percussion voices are
left alone. The result is reported on the plan as `note_follow` for both
algorithms.

The change point is 0 = the earlier of Track A's exit and Track B's launch,
1 = the later (the default). With a gap between the tracks that runs from
Track A's exit to Track B's launch; when they overlap, as in the morph demo,
it runs from Track B's launch to Track A's exit.

Klang's exported sequence still uses the single configured note.

## Pick from both tracks (added 5 Dec 2026, off by default, not yet listened to)

The E(17,41) grid shares no factor with Track A's 36 pulses or Track B's 17,
so its notes fall between both tracks' pulses and the bridge floats. With
**Pick notes from both tracks' pulses** on (Musical controls; CLI
`--pick-tracks`; config `single.pick_from_tracks`), every note moves to a
pulse one of the tracks actually plays:

- Candidates are Track A's selected rhythm (36 per 6 s cycle) and Track B's
  full rhythm before the divider (34 per cycle), from the same clocks as the
  rings. A pulse both tracks play is one shared candidate.
- Cost of a move = distance in bridge steps, plus one step if the pulse
  belongs to the track that is not leading. Which track leads follows the
  gain envelopes (Track B's weight is `gain_b / (gain_a + gain_b)`); in the
  gap it hands over evenly from Track A's exit to Track B's launch. Shared
  pulses cost nothing extra.
- An order-preserving assignment (dynamic programming over notes × pulses)
  minimises the total cost: notes keep their order, never share a pulse, and
  a note stays on the grid only if every pulse costs more than two steps.
- The Euclidean pattern still sets the note count and roughly where notes
  go; the cycle, the count and the average rate are unchanged.
- The fill then takes pulses the bridge left free, the same way, so it also
  lands on the tracks' pulses.

The rings draw the moved notes at their real times (the step grid stays as
faint dots), Track B's ring shows its full rhythm in colour, and the plan's
notes say how many notes landed on each track. MIDI and stems have the moved
notes; the Strudel and Klang exports and the LED lanes still use the
Euclidean grid pattern.

## Bar alignment (added 6 Dec 2026, off by default, not yet listened to)

A Euclidean ring reads from 12 o'clock, so the bridge's cycle start should be
a bar start of whichever track is playing. Without alignment it is not: the
cycles are counted from Track B's launch, wherever that falls in Track A's
bar, and Track B starts from wherever its start point is in its own bar.
With **Line 12 o'clock up with the tracks' bars** on (Musical controls, and
the top of Morph and transition; CLI `--align-bars`; config `bars.align`):

- **Single bridge.** The cycle the bridge enters in moves onto Track A's
  nearest bar start (at most half a bar). A 6 s cycle is three bars of Track
  A at 120 BPM, so every cycle then starts on one. Track B's launch moves to
  the nearest cycle start (by no more than the cycles moved), and its audio
  starts from its own bar start nearest the configured start point, so its
  beat 1 enters exactly on a 12 o'clock. The cycle is 17 beats of Track B
  (4¼ bars at 170 BPM), so its bars meet 12 o'clock again every fourth cycle.
- **Morph.** The first cycle starts on Track A's bar start instead of any
  beat. Track B's launch moves (at most half of one of its bars) so that one
  of its bars starts on the first cycle after the morph, and its audio starts
  from its own bar start. The end-phase correction is not used: Track B is
  moved instead of the grid being warped.

The configuration is not changed: the plan carries the moved timeline
(`plan.config.timeline`, used by the audition and the exports) and says what
moved in `plan.bar_alignment` and in its notes. Both ring views mark each
track's bar starts with a radial tick, on or off.

**Beat 1 is a guess.** Downbeats are not detected: bar 1 beat 1 is the first
analysed beat of each track's analysis region, snapped to the selected
rhythm's nearest pulse. `bars.beat_shift_a` / `bars.beat_shift_b` (the two
"beat 1" steppers under the switch) move it by whole beats.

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
- With pick from both tracks on, Strudel, Klang and the LED lanes still
  follow the Euclidean grid, not the moved notes.
- The morph chart in the rhythm panel is not meaningful for the single
  bridge (its lanes are constant); the rings and linear view are.
