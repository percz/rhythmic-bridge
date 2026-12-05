#!/bin/zsh
# Regenerates the Flutter widget-test fixtures from the real engine (CLI).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/app/test/fixtures"
TMP="$(mktemp -d)"
cd "$ROOT/engine" && cargo build --release -p rb-cli
"$ROOT/engine/target/release/rb-cli" demo --mode auto --out "$TMP/demo" --json-fixtures "$OUT"
echo "fixtures written to $OUT:"; ls -la "$OUT"
rm -rf "$TMP"
