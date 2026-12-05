#!/bin/zsh
# Builds the Rust engine (release) and makes the FFI library available to the
# Flutter app. Usage: scripts/build_engine.sh [--debug] [--bundle]
#   --debug   build the dev profile instead of release
#   --bundle  also copy the dylib into the built macOS app bundle(s)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PROFILE=release
BUNDLE=0
for arg in "$@"; do
  case "$arg" in
    --debug) PROFILE=debug ;;
    --bundle) BUNDLE=1 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done
cd "$ROOT/engine"
if [[ "$PROFILE" == release ]]; then
  cargo build --release -p rb-ffi -p rb-cli
else
  cargo build -p rb-ffi -p rb-cli
fi
LIB="$ROOT/engine/target/$PROFILE/librb_ffi.dylib"
echo "engine library: $LIB"
if [[ $BUNDLE == 1 ]]; then
  for app in "$ROOT"/app/build/macos/Build/Products/*/"Rhythmic Bridge.app"; do
    [[ -d "$app" ]] || continue
    mkdir -p "$app/Contents/Frameworks"
    cp "$LIB" "$app/Contents/Frameworks/"
    echo "copied into $app/Contents/Frameworks/"
  done
fi
echo "The app also finds the library automatically at engine/target/$PROFILE when run from the repository."
