# Rhythmic Bridge — Strudel export

Two scripts for <https://strudel.cc>:

- `bridge.strudel.js` uses Strudel's built-in sounds: open strudel.cc, paste the file's contents into the editor and press play (Ctrl+Enter).
- `bridge_samples.strudel.js` plays the exported one-shots instead. One-shot samples in `samples/`: primary, counter.

## Serving the samples

Browsers cannot read local files, so serve this folder over HTTP with the Strudel sampler (a Node.js tool; no Python needed):

```
cd <this strudel folder>
npx @strudel/sampler
```

It serves the folder at `http://localhost:5432/`, which is the base URL in the script's `samples(...)` call; change that URL if you serve from somewhere else. Then paste `bridge_samples.strudel.js` into strudel.cc and press play.

## Timing

`setcps(1)` makes one Strudel cycle one second. Each voice is a `timeCat` whose weights are its cycle durations in seconds (plus the leading silence), slowed to its total length, so every cycle plays at the rendered timing. Time 0 is the transition start; the primary voice is Euclidean per cycle (`euclidRot(pulses, steps, rotation)`), the counter voice follows the same scheme.
