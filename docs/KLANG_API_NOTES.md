# Klang API notes (for writing `.k` files)

Condensed from nash.audio/klang docs (Klang C++ 0.7.x) and `klang.h` on
GitHub (github.com/nashaudio/klang), gathered 2026-12-05. Nothing here was
compiled locally; Klang Studio's live compiler is the source of truth.

* `.k` file = C++17 with `#include <klang.h>` and `using namespace klang::optimised;`.
* Types: `signal` (audio-rate float), `param` (control-rate), `Pitch`,
  `Frequency`, `Amplitude`, `dB`; conversions via `->`:
  `const Frequency f(pitch -> Frequency);` `Pitch p(69 + 12 * log2(f/440))`.
* Sample rate: global `fs` (`fs`, `fs.f`, `fs.nyquist`, `fs.inv`). Delay
  times are in **samples**: `controls[0] * fs / 1000.f` converts ms.
* Routing: `a * b >> modifier(args) >> out;` `in` / `out` are the I/O signals;
  in `Stereo::Effect` they are `in.l/in.r`, `out.l/out.r`.
* Controls, declared in the constructor:
  `controls = { Dial("Name", min, max, initial), Toggle("Name", false), Menu("Name", "A", "B") };`
  read with `param x = controls[0];` or `int i = controls[2];` (Menu index).
  No step/resolution field; quantise in code. Grouped: `{ "Group", Dial(...), ... }`.
* Effect (mono): `struct X : Effect { X() { controls = {...}; } void process() { in * g >> out; } };`
  `prepare()` runs once per buffer, `process()` once per sample, continuously.
* Stereo effect: `struct X : Stereo::Effect { Stereo::Delay<192000> delay; ... }`
  with `delay.l(timeSamples)` to read a tap and `delay.l << sample` to write.
* Synth: `struct S : Synth { struct Voice : Note { ... }; S() { controls = {...}; notes.add<Voice>(16); } };`
  Voice handlers: `event on(Pitch pitch, Amplitude velocity) override`,
  `event off(Amplitude velocity) override` (default off ends the note),
  `void process() override { osc * env >> out; if (env.finished()) stop(); }`.
  Voices read the synth's `controls[i]`.
* Generators: `Sine`, `Triangle`, `Saw`, `Square`, `Noise` with `set(frequency)`;
  callable `lfo(3)` sets frequency and returns the signal.
* Envelopes: `ADSR env; env.set(a, d, s, r); env.release(); env.finished(); env.restart();`
  (times in seconds). `Envelope env = { {0,0}, {0.01,1}, {0.1,0} }; env++`.
* Filters: `LPF`, `HPF`, `BPF`, `APF` with `set(f)` / `set(f, Q)` or inline
  `>> lpf(f) >>`. `Delay<SIZE>` fixed size; `Delay<0>` resizable.
* `random(min, max)` with both args the same type; `random(seed)` seeds.
* Plugin hosting (JUCE template): stereo effects get `Stereo::buffer`, synths get
  MIDI via `input(status, b1, b2)` and render with `output(float**, n)`;
  parameters map 1:1 to `controls`. Klang Studio installs AU/VST ("Synth
  Studio", "Effect Studio") and opens a `.k` from its File menu.
* Not available: tempo, transport, beat position, MIDI clock. Self-sequencing
  must count samples itself (an Effect's `process()` runs every sample).
