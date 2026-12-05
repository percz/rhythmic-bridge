# Linking to Ableton Live (added 5 Dec 2026, not yet tried in Live)

The app stays standalone. The link is optional and lets the Track A and
Track B panels take their tracks from a Live set:

- **Track A (outgoing)** is the track playing in Live. The app *samples* it
  from an audio input while it plays, showing **SAMPLING** until enough is
  recorded (8–32 s, default 16 s). The recording then becomes Track A and is
  analysed.
- **Track B (incoming)** is the next track you choose from the set's clips.
  It isn't playing yet, so the app reads its clip's audio file (read only)
  and analyses that. **Launch in Live** starts the clip at Live's launch
  quantisation.

This assumes one finished track per Live track (a single audio clip, as with
the Halina Rice WAVs), not a song spread over stem tracks.

Each panel has two tabs: **Live** (this) and **Load** (open a file, as before).
The analysis, components and spectrum below work the same for both.

## Pieces

| Piece | Where | Does |
|---|---|---|
| Rhythmic Bridge Link (Max for Live audio effect) | `engine/live/device/rb_link.js`, built by `rb-live::device` | Reads the set through the Live API (tempo, tracks, clips and their files, playing and fired slots, meters) and sends it as OSC to `127.0.0.1:9017`. Launches or stops clips when the app asks on port 9018. Audio passes through unchanged. |
| Link | `engine/live` (`rb-live`) | Listens on localhost only, keeps the set's state, sends launches. |
| Input capture | `engine/audio/src/capture.rs` | Records one channel pair of an audio input into a 2-minute ring. |
| Commands | `engine/ffi/src/live.rs` | `live_*`, `audio_inputs`, `capture_*`, `sample_*` (see `engine/ffi/README.md`). |
| App | `app/lib/engine/live_controller.dart`, `app/lib/widgets/live_source.dart` | The Live tabs; starts the link the first time a Live tab is opened. |

No Python is involved: the device is a Max patch with a JavaScript `[js]`
object, and the `.amxd` file is written by Rust.

## Setting up

1. **Install the device.** In the app, open a **Live** tab and click
   **Install device…**, or run:

   ```bash
   engine/target/release/rb-cli live-device
   ```

   Either writes `Rhythmic Bridge Link.amxd` and `rb_link.js` to
   `~/Music/Ableton/User Library/Presets/Audio Effects/Max Audio Effect/Rhythmic Bridge/`
   (use `--out DIR` for another folder; keep the two files together).
2. **Add it to the set.** Drag it from Live's browser onto any track (the
   Master is fine). Its panel should read "Rhythmic Bridge Link: N tracks".
   The app's Live tab turns green: "Live 12.x · 124.0 BPM · …".
3. **Route Track A's audio to the app** (for sampling). Install a loopback
   device such as BlackHole 2ch. In Live, either
   - set the song track's **Audio To** to an output pair that goes to
     BlackHole (Live's output device set to an Aggregate Device of your
     interface + BlackHole), or
   - for a quick test, make BlackHole Live's output device.

   In the app's Track A Live tab, choose that device under **Input** and the
   channel pair.
4. **Play.** Launch the song in Live. With **auto** on, sampling starts as
   soon as a new clip plays on the chosen track ("Whichever track is
   playing" picks the loudest playing track that isn't Track B). **Use now**
   takes what has arrived (at least 4 s); **Sample now** starts again.
   **Use file** loads the clip's file instead, if you can't route the audio.
5. **Choose Track B** in the Track B Live tab. It loads and analyses the
   clip's file, and the bridge is recomposed. **Launch in Live** starts it.

macOS asks for microphone permission the first time an input is opened (the
app records only the input you choose; nothing leaves the Mac).

## What it does not do yet

- Not tried in Live. If the device loads but its panel stays at
  "starting", open it in Max and look at the Max console. If Max can't find
  `rb_link.js`, add its folder in Max's **Options › File Preferences**.
- Session view only: clips playing in Arrangement view are not reported.
- Track B's tempo: a **warped** clip plays at the set's tempo, while the app
  analyses the file at its own. The Live tab warns about this.
- The transition still plays in the app's own audition, not in Live. The
  bridge is not yet synced to Live's transport (Ableton Link would be the
  next step), and there is no MIDI or audio of the bridge into Live beyond
  the existing exports and MIDI out.
- Stems (several Live tracks making up one song) are not handled.
- The input choice is not remembered between runs.
- Ports 9017/9018 are fixed in the device; changing them means editing the
  patch.
