#!/bin/zsh
# Runs the bridge generator on two local audio files, entirely on this
# machine. Everything it prints (detected tempos, rhythmic components,
# candidates) is written to a report file inside the output folder rather
# than to the terminal, so derived analysis of restricted recordings stays on
# disk and is never pasted into a chat or an AI assistant by accident.
#
# Usage: scripts/run_local_bridge.sh "<track A.wav>" "<track B.wav>" <output dir> [extra rb-cli bridge flags]
# Example (consecutive tracks of a Live set; out/ is gitignored):
#   scripts/run_local_bridge.sh "RiceDemoFiles/Ableton Project Info/1) SPLIT.wav" \
#                               "RiceDemoFiles/Ableton Project Info/2) TERRAIN.wav" out/rice/1_to_2
set -uo pipefail
if [[ $# -lt 3 ]]; then
  sed -n '2,12p' "$0"
  exit 2
fi
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
A="$1"; B="$2"; OUT="$3"; shift 3
CLI="$ROOT/engine/target/release/rb-cli"
if [[ ! -x "$CLI" ]]; then
  (cd "$ROOT/engine" && cargo build --release -p rb-cli) || exit 1
fi
mkdir -p "$OUT"
"$CLI" bridge --a "$A" --b "$B" --out "$OUT" "$@" > "$OUT/report.txt" 2>&1
code=$?
if [[ $code -eq 0 ]]; then
  echo "done: exports and report.txt are in $OUT"
else
  echo "rb-cli bridge failed with exit code $code; see $OUT/report.txt"
fi
exit $code
