# Klang Studio bridge

`Bridge_Sequence.k` is a self-playing Klang Studio effect (https://nash.audio/klang) with this bridge baked in. Put **Effect Studio** on an empty audio track (or on Track A: the input passes through), open the file, and automate its **Run** toggle to switch on at the transition point: the bridge then plays in absolute time, independent of the Live Set tempo. Gain, Pitch, Decay, Counter Gain and Spacing (a live scale of the gaps between events: 1 = as generated) stay live.

The MIDI files work with the `BridgePrimary.k` / `BridgeCounter.k` synths in `integrations/klang/` too.

## MicroNudge suggestions

- Echo (ms) for a rhythmic echo at Track B's bridge period: 352.9
- Track A -28.5 ms at 16.195 s (Track A's pulse is 28.5 ms early; MicroNudge Track A by that much or leave it)
- Track B +28235.3 ms at 56.000 s (Track B's pulse is 28235.3 ms late; delay the bridge by that much or leave it)
