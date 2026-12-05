#!/bin/zsh
# Renders app/assets/icon/app_icon.svg into the macOS AppIcon set (needs Inkscape).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SVG="$ROOT/app/assets/icon/app_icon.svg"
OUT="$ROOT/app/macos/Runner/Assets.xcassets/AppIcon.appiconset"
for s in 16 32 64 128 256 512 1024; do
  inkscape "$SVG" -w $s -h $s -o "$OUT/app_icon_$s.png" >/dev/null 2>&1
  echo "app_icon_$s.png"
done
