#!/usr/bin/env bash
#
# Regenerates Resources/AppIcon.icns from Resources/AppIcon.svg.
#
# AppIcon.svg is the canonical Hollow mark: seven hexagons (one centre, six
# around) on the rounded-rect plate, matching the SF Symbol
# `circle.hexagongrid.fill` used by the in-app status band. Edit the SVG, then
# run this — do not hand-edit the .icns or the master PNG.
#
# Needs `rsvg-convert` (Homebrew: librsvg) and macOS's iconutil.
set -euo pipefail

# Scripts/ -> HollowApp/
RES="$(cd "$(dirname "${BASH_SOURCE[0]}")/../Resources" && pwd)"
SRC="$RES/AppIcon.svg"
OUT="$RES/AppIcon.icns"
SET="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$SET"

for s in 16 32 128 256 512; do
    rsvg-convert -w "$s"  -h "$s"  "$SRC" -o "$SET/icon_${s}x${s}.png"
    rsvg-convert -w $((s*2)) -h $((s*2)) "$SRC" -o "$SET/icon_${s}x${s}@2x.png"
done

iconutil -c icns "$SET" -o "$OUT"
# Fresh master PNG for docs/provenance while we are here.
rsvg-convert -w 1024 -h 1024 "$SRC" -o "$RES/hollow-icon-master.png"

echo "Regenerated $OUT"
