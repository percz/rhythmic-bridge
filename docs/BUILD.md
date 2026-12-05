# Building and running Rhythmic Bridge

Target: macOS on Apple Silicon (Windows/Linux later). No Python anywhere.

## Prerequisites (verified versions)

| Tool | Version used |
|---|---|
| Rust / Cargo | 1.100 (rustup stable, aarch64-apple-darwin) |
| Flutter / Dart | 3.47.7 / 3.13.5 (stable), macOS desktop enabled |
| Xcode | 27.2 (command-line tools selected) |
| CMake | 4.5 (only needed by Flutter's macOS tooling) |

## Engine (Rust)

```bash
cd engine && cargo build --workspace --release
```

```bash
cd engine && cargo test --workspace
```

The command-line driver lives at `engine/target/release/rb-cli`:

```bash
engine/target/release/rb-cli demo --mode known --out examples/demo_120_170
```

`rb-cli demo --mode auto` analyses the synthetic audio instead of using the
known parameters. `rb-cli analyze file.wav`, `rb-cli bridge --a a.wav --b b.wav
--out dir`, `rb-cli verify dir` and `rb-cli presets` are the other commands;
`rb-cli --help` lists all flags.

## App (Flutter)

Build the engine library, then run the app from the repository:

```bash
scripts/run_app.sh
```

This runs `cargo build --release -p rb-ffi` and `flutter run -d macos` with
`RHYTHMIC_BRIDGE_LIB` pointing at `engine/target/release/librb_ffi.dylib`.
Without the variable the app also searches the app bundle's `Frameworks`
folder and `engine/target/{release,debug}` relative to the executable and the
working directory. For a self-contained bundle:

```bash
cd app && flutter build macos --release && ../scripts/build_engine.sh --bundle
```

The macOS sandbox entitlement is disabled so the app can open any audio file
the artist chooses and load the engine library during development.

## Exports

Exports go to the directory chosen in the app (or `--out` for the CLI):

```
Bridge_01_Primary.mid / .wav     primary bridge voice (MIDI + 24-bit 48 kHz stem)
Bridge_02_Counter.mid / .wav     secondary bridge voice
Bridge_Combined.mid / .wav       both voices
bridge_manifest.json             where to place the files, timing mode, cycles
plan.json                        the complete generated plan (events, cycles)
strudel/                         Strudel code + one-shot samples
klang/                           Klang Studio self-playing bridge
Audition_Mix.wav                 only when explicitly requested (contains sources)
```

## Cleaning up after the event

```bash
scripts/clean_caches.sh
```

removes caches, temporary previews and generated derivatives. The restricted
artist material in `RiceDemoFiles/` is gitignored and must be deleted by hand.
