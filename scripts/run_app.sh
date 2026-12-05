#!/bin/zsh
# Builds the engine (release) and runs the Flutter macOS app from the repo.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
"$ROOT/scripts/build_engine.sh"
cd "$ROOT/app"
export RHYTHMIC_BRIDGE_LIB="$ROOT/engine/target/release/librb_ffi.dylib"
flutter run -d macos "$@"
