export const meta = {
  name: 'rb-app-wave4',
  description: 'Integrate the Flutter app with the finished Rust engine: build, run a real integration test, screenshot, fix, and write the honest feature table',
  phases: [
    { title: 'Integrate app', detail: 'build with the engine, integration test, run, screenshot, fix' },
    { title: 'Visual review', detail: 'independent review of the running app against the brief' },
  ],
}

const ROOT = '/Users/alan/Documents/CodeSpace/RhythmicBridge'
const APP = ROOT + '/app'
const ENGINE = ROOT + '/engine'

const INTEGRATION_SCHEMA = {
  type: 'object',
  properties: {
    build_ok: { type: 'boolean' },
    integration_test_passed: { type: 'boolean' },
    app_ran: { type: 'boolean' },
    screenshots: { type: 'array', items: { type: 'string' } },
    checks: { type: 'string', description: 'What was verified in the running app (demo loads, play works, visuals follow the transport, candidates, export) with observed values' },
    bugs_fixed: { type: 'array', items: { type: 'string' } },
    open_problems: { type: 'array', items: { type: 'string' } },
  },
  required: ['build_ok', 'integration_test_passed', 'app_ran', 'checks', 'bugs_fixed', 'open_problems'],
}

const REVIEW_SCHEMA = {
  type: 'object',
  properties: {
    findings: { type: 'array', items: { type: 'object', properties: { title: { type: 'string' }, severity: { type: 'string' }, fixed: { type: 'boolean' }, notes: { type: 'string' } }, required: ['title', 'severity', 'fixed'] } },
    screenshots: { type: 'array', items: { type: 'string' } },
    analyze_clean: { type: 'boolean' },
    tests_passed: { type: 'boolean' },
    remaining_concerns: { type: 'array', items: { type: 'string' } },
  },
  required: ['findings', 'analyze_clean', 'tests_passed', 'remaining_concerns'],
}

const STYLE = `WORKING STYLE (mandatory): act early and keep your reasoning brief. Never put more than about 250 lines into a single Write/Edit/Bash call. Dart/Flutter, Rust and zsh only: no Python. Never open or process anything under ${ROOT}/RiceDemoFiles. Never minimise, hide or force-quit unrelated applications.`

const INTEGRATION_BRIEF = `You are the integrator for the Rhythmic Bridge Flutter macOS app (${APP}) against the finished Rust engine (${ENGINE}). Read ${ROOT}/CLAUDE.md, ${ROOT}/docs/ARCHITECTURE.md, ${ENGINE}/ffi/README.md, ${APP}/lib/engine/engine.dart, ${APP}/lib/engine/rb_ffi.dart, ${APP}/lib/app_shell.dart and every panel under ${APP}/lib/panels/. No other agent is running; you may edit any app file. Do not change the engine's Rust unless a defect in rb-ffi blocks the app; then fix it minimally, keep its tests green (cargo test -p rb-ffi) and report it.
${STYLE}

Steps:
1. Build the engine: cd ${ENGINE} && cargo build --release -p rb-ffi -p rb-cli; confirm target/release/librb_ffi.dylib exists and exports rb_engine_command (nm -gU).
2. Compare ${APP}/lib/engine/engine.dart with ${ENGINE}/ffi/README.md command by command (names, request fields, response shapes, job handling, the top-level "warning" field) and fix every mismatch in engine.dart / models.dart. Then cd ${APP} && flutter analyze && flutter test; fix everything.
3. Real integration test: write ${APP}/integration_test/app_flow_test.dart using the integration_test package (add integration_test: {sdk: flutter} under dev_dependencies if missing). It launches the real app (the real dylib), waits for EngineController.isReady, calls setDemo(120, 170, mode 'known') through the controller, waits for a plan, asserts plan.totalDuration ≈ 32 and that the primary's first cycle is 12 pulses in 16 steps and the last is 8 in 16; presses the Play control, waits 1.5 s and asserts the transport position advanced (if the engine reports no audio device, assert that instead and skip the advance check); generates candidates and selects one; changes one config value (bpm_b 180 via the controller) and asserts the plan was recomposed (freq_b ≈ 6.0); switches the mix mode through all seven modes; exports to a temp directory and asserts Bridge_01_Primary.mid, Bridge_02_Counter.wav, bridge_manifest.json and strudel/bridge.strudel.js exist. Run it: cd ${APP} && RHYTHMIC_BRIDGE_LIB=${ENGINE}/target/release/librb_ffi.dylib flutter test integration_test/app_flow_test.dart -d macos . Fix failures in the app.
4. Launch the app for visual checks: RHYTHMIC_BRIDGE_LIB=${ENGINE}/target/release/librb_ffi.dylib flutter run -d macos --release in the background (or build with flutter build macos --release, run ${ROOT}/scripts/build_engine.sh --bundle and open the bundle). Use the macOS "screencapture -x <file>.png" CLI to take screenshots (whole screen is fine; if screen recording permission is denied, say so and rely on the integration test plus a golden-style widget capture instead). Take: after start (demo generated), while playing (two shots about 1 s apart so the playheads can be compared), after selecting a different candidate. Save them to ${ROOT}/docs/screenshots/ and LOOK at them (Read the PNG files). Check: the five regions are present; no overflow stripes or clipped text at the default window size and at 1440×900; the circular view shows the outer primary ring with 16 steps and 12 pulses at the start of the transition; the playhead moves between the two playing shots; the timeline shows the stages and the Track B launch; the candidates list is populated. Fix layout and wiring problems you see, rebuild and re-check. Quit the app afterwards (terminate the flutter run process you started, nothing else).
5. Make the default window usable: set a sensible minimum and initial window size for macOS (${APP}/macos/Runner/MainFlutterWindow.swift: initial content size about 1600×1000, minimum 1280×800) and the window title "Rhythmic Bridge".
6. When the engine has no plan yet (fresh start with no tracks), the app must offer an obvious first action: on first launch call setDemo with the default 120 → 170 known-parameters demo automatically after init (Demo Mode is a high-priority requirement) and show progress in the status bar.
7. Write ${ROOT}/docs/FEATURES.md: a table covering every requirement group of the hackathon brief that the app or engine addresses (rhythm engine, two bridge voices, morph maths, analysis, component selection, relationship matching, candidates, timeline, circular/linear/morph/spectrum/timeline visualisations, controls and locks, demo mode and audition modes, MIDI export and timing modes, stem export, Strudel, Klang Studio, Ableton integration, live MIDI, stem import, privacy/cleanup) with status Works / Partial / Not implemented and one line each on what exactly works or is missing. Be strictly honest: anything not verified in the running app or by a test is at most Partial.
Report: build/test status, screenshot paths, what you verified with observed values, bugs fixed, open problems.`

const REVIEW_BRIEF = `You are an independent reviewer of the running Rhythmic Bridge Flutter macOS app (${APP}) and its engine (${ENGINE}). Read ${ROOT}/CLAUDE.md, ${ROOT}/docs/ARCHITECTURE.md §2 and §5, ${ROOT}/docs/FEATURES.md, the screenshots in ${ROOT}/docs/screenshots/ (Read the PNGs) and the panel sources under ${APP}/lib/panels and ${APP}/lib/painters. No other agent is running; you may edit app files.
${STYLE}

The hackathon brief demands: all implemented controls are functional (no fake analysis, simulated data or dead buttons presented as complete); the visualisation must correspond to the rhythms actually being heard (patterns from the engine's cycles/events, playheads from the engine's transport clock, never an independent Flutter timer); a compact, dark, professional music-software look.
Do:
1. Static audit: grep the app for Timer/AnimationController/Future.delayed used for musical timing or decorative motion, for hard-coded fake data, for TODO/placeholder/"pending" text, and for onPressed: null or empty handlers without a "not implemented" tooltip. Fix or label honestly.
2. Repaint audit: every per-frame painter must be inside a RepaintBoundary and driven by the TransportClock ValueListenable; nothing should repaint while playback is stopped and no data changed. Fix violations.
3. Run it: build the engine if needed (cargo build --release -p rb-ffi), launch the app with RHYTHMIC_BRIDGE_LIB set, take your own screenshots with screencapture -x into ${ROOT}/docs/screenshots/review_*.png at several moments (start, playing at about 10 s, 16 s and 22 s of the audition via seek, another demo preset 120 → 95), Read them and check: the circular pattern at each time equals the engine's cycle at that time (compare with target/release/rb-cli demo --mode known output: E(12,16) before the morph, K between 12 and 8 during it, E(8,16) after it), the linear rows and the morph scrubber agree, labels are legible, nothing overflows. Fix what is wrong, rebuild, re-check. Quit the app you started.
4. Update ${ROOT}/docs/FEATURES.md where your findings change a status.
5. cd ${APP} && flutter analyze && flutter test must be clean at the end.
Report findings (fixed or not), screenshots, final analyze/test state and remaining concerns.`

phase('Integrate app')
const integration = await agent(INTEGRATION_BRIEF, { label: 'integrate:app', phase: 'Integrate app', schema: INTEGRATION_SCHEMA, effort: 'high' })
phase('Visual review')
const review = await agent(REVIEW_BRIEF + '\n\nIntegrator report:\n' + JSON.stringify(integration, null, 2), { label: 'review:app', phase: 'Visual review', schema: REVIEW_SCHEMA, effort: 'high' })
return { integration, review }
