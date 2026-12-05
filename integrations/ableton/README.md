# Ableton Live integration (current and future)

## Today: manual drag-and-drop (works)

1. Export from the app or `rb-cli` (see `docs/BUILD.md`). You get
   `Bridge_01_Primary.{mid,wav}`, `Bridge_02_Counter.{mid,wav}`,
   `Bridge_Combined.{mid,wav}` and `bridge_manifest.json`.
2. In the Live Set, add two MIDI tracks (or two audio tracks for the stems).
3. Place the files at the arrangement position given in the manifest
   (`place_at_track_a_seconds` is the point in Track A where the transition
   starts; Track B should start `track_b_launch_offset_seconds` later, from
   `track_b_start_time` inside Track B).
4. Timing modes (`bridge_manifest.json → midi_timing_mode`):
   * **fixed_host_tempo** — the MIDI was converted against one BPM (default
     Track A's). Correct while the set stays at that tempo.
   * **tempo_map** — converted through the intended tempo ramp (A → B over the
     morph window). Correct only if the Live Set tempo automation does the
     same ramp at the same arrangement time.
   * **absolute_audio** — use the WAV stems with **Warp off**; their timing
     is independent of the set tempo. This is the simplest guarantee.
   A MIDI clip in Session View follows the global tempo and does not carry
   embedded tempo changes; importing the file does not apply them.
5. Assign any instrument. The Klang Studio synths in `integrations/klang/`
   match the engine's audition sounds.

Nothing in this workflow modifies the artist's existing clips, stems, effects
or `.als` file.

## Stems from Ableton (works, manual)

Live 12.3+ can separate a clip into Drums / Bass / Vocals / Other locally.
Export those stems as WAV and load them as additional sources; the engine's
`SourceRef.stem` field and the component list are designed for this. The app's
stem selector is still a placeholder (full mix only) — see `docs/FEATURES.md`.

## Future: Max for Live adapter (investigated, not built)

A Max for Live device could talk to the native engine (the `rb_ffi` C ABI is
plain C, callable from a Max external, or over a local socket/OSC) and use the
documented Live Object Model:

| LOM call | Purpose | Notes to verify on the installed Live |
|---|---|---|
| `live_set tempo` / `current_song_time` | read host tempo and transport | observe `tempo` for the known-tempo-change timing mode |
| `ClipSlot.create_clip(length_in_beats)` | create an empty MIDI clip in an empty slot | only on MIDI tracks; slot must be empty |
| `Clip.add_new_notes({notes: [{pitch, start_time, duration, velocity, mute}]})` | insert the generated events (beats) | Live 11+ API; times are in beats, so convert with the chosen timing mode |
| `ClipSlot.create_audio_clip(path)` | create an audio clip from a rendered stem | Live 11.0+; Warp defaults follow preferences (set Warp off for absolute timing) |
| `Track`/`Song.create_midi_track(index)` | add tracks for the bridge voices | prefer explicitly selected empty tracks |
| `Clip.warping`, `Clip.start_marker` | distinguish a warped source clip's playback timing from its WAV timing | needed before analysing a warped source |

References: https://docs.cycling74.com/apiref/lom/ ,
https://docs.cycling74.com/apiref/lom/clipslot/ ,
https://docs.cycling74.com/apiref/lom/clip/ .
These calls have not been exercised against the installed Live/Max versions
in this repository; verify argument formats before relying on them.

Also worth evaluating: Live 12's **Max for Live MIDI Generator** devices,
which could run the Euclidean morph directly inside a MIDI clip; the engine's
rhythm crates are DAW-agnostic so the maths can be ported into a generator.

## Future: VST3 / Audio Unit

Candidates: JUCE (C++) wrapping the `rb_ffi` C ABI, or a Rust plugin framework
(nih-plug) using the engine crates directly. A plugin can act as a generative
MIDI sequencer/instrument; it cannot read arbitrary source tracks or Session
View clips, so Ableton-specific integration stays in the Max for Live adapter.
Real-time audio code must not allocate, block or touch files in the callback;
the current engine pre-renders, so a plugin would need a real-time voice path.
