#!/bin/zsh
# Deletes analysis caches, temporary previews, generated derivatives and any
# imported artist material copies. Run after the hackathon.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
rm -rf "${TMPDIR:-/tmp}/rhythmic_bridge" "$ROOT/.rb_cache" "$ROOT/cache" "$ROOT/tmp" "$ROOT/out" "$ROOT/exports"
rm -rf "$ROOT"/examples/*/export "$ROOT"/examples/*/sources
echo "Caches and generated derivatives removed."
echo "Restricted artist material lives in $ROOT/RiceDemoFiles (gitignored); delete it by hand when required:"
echo "  rm -rf \"$ROOT/RiceDemoFiles\""
