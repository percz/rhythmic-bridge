# Linking to Ableton Live (added 5 Dec 2026, not yet tried in Live)

The app stays standalone. The link is optional and lets the Track A and
Track B panels take their tracks from a Live set:

- **Track A (outgoing)** is the track playing in Live. The app *samples* it
  while it plays, showing **SAMPLING** until enough is recorded (8–32 s,
  default 16 s). The recording then becomes Track A and is analysed. The
  audio comes straight from the Live track: the Rhythmic Bridge Link device
  on that track records it (`sfrecord~`) into a temporary file the app reads
  and then deletes. No loopback device or audio input is needed. (An audio
  input still works as a fallback for a track without the device.)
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
| Rhythmic Bridge Link (Max for Live audio effect) | `engine/live/device/rb_link.js`, built by `rb-live::device` | One on each song's track. Each records its own track when the app asks (an AIFF in the app's temporary folder). One of them (elected through a shared Max `Global`) reads the set through the Live API (tempo, tracks, clips and their files, playing and fired slots, meters), sends it as OSC to `127.0.0.1:9017` and launches clips. Whichever instance holds UDP port 9018 passes the app's commands to all of them through `[receive rb_link_cmd]`; every command carries an id so it is acted on once. Audio passes through unchanged. |
| Link | `engine/live` (`rb-live`) | Listens on localhost only, keeps the set's state, sends launches. |
| Input capture (fallback) | `engine/audio/src/capture.rs` | Records one channel pair of an audio input into a 2-minute ring. |
| Commands | `engine/ffi/src/live.rs` | `live_*` (including `live_record*`), `audio_inputs`, `capture_*`, `sample_*` (see `engine/ffi/README.md`). |
| App | `app/lib/engine/live_controller.dart`, `app/lib/widgets/live_source.dart` | The Live tabs; starts the link the first time a Live tab is opened. |

No Python is involved: the device is a Max patch with a JavaScript `[js]`
object, and the `.amxd` file is written by Rust.

## Setting up

1. **Install the device.** In the app choose **Setup › Install Ableton Live
   Device…**, or run:

   ```bash
   engine/target/release/rb-cli live-device
   ```

   Either writes `Rhythmic Bridge Link.amxd` and `rb_link.js` to
   `~/Music/Ableton/User Library/Presets/Audio Effects/Max Audio Effect/Rhythmic Bridge/`
   (use `--out DIR` for another folder), and `rb_link.js` again to
   `~/Documents/Max 9/Library` (and `Max 8`, if present). Max does not
   search a User Library device's own folder, but it always searches its
   user Library.
2. **Add it to each song's track.** Drag it from Live's browser onto every
   track that holds a song (after any effects you want in the sample). Each
   panel says which track it is on; one also says "reporting N tracks". The
   app's Live tab turns green ("Live 12.x · 124.0 BPM · …") and the track
   list marks tracks that have the device with "· device". If you installed
   an earlier version, replace the old devices: the patch has changed.
3. **(Only for tracks without the device)** route the track to a loopback
   device such as BlackHole and choose it in **Setup › Audio Input for
   Sampling…**.
4. **Play.** Launch the song in Live. With **auto** on, sampling starts as
   soon as a new clip plays on the chosen track ("Whichever track is
   playing" picks the loudest playing track that isn't Track B). **Use now**
   takes what has arrived (at least 4 s); **Sample now** starts again.
   **Use file** loads the clip's file instead, if you can't route the audio.
5. **Choose Track B** in the Track B Live tab. It loads and analyses the
   clip's file, and the bridge is recomposed. **Launch in Live** starts it.

macOS asks for microphone permission only if you use the audio-input
fallback (the app records only the input you choose; nothing leaves the Mac).
The direct route needs no permission: Live writes the file.

## What it does not do yet

- If the device's panel keeps saying "Waiting for rb_link.js", Max has not
  found the script: check that `~/Documents/Max 9/Library/rb_link.js` exists,
  then remove the device and add it again (or reload the set). Opening the
  device in Max shows the reason in the Max console.
- Direct recording is untried: if SAMPLING stays at "asking the Live
  device…", the device on that track did not answer (is it the new version?);
  if the recording comes back empty, check the Max console for `sfrecord~`
  errors about the file path.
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
