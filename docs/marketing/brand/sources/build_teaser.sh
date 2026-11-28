#!/usr/bin/env bash
# Reel 7 "Dynamic Build" teaser assembler.
# Sequence: cover (3.5s) -> stages 01-07 (1.8s each) -> trust-matrix repair (2.2s) -> cover CTA (2.6s).
# Automatically substitutes real-UI proof stills from ../frames/ when present, keeping
# fallback to static/card-*.png when a slot has no real-UI override.
# Output: 1080x1920 @30fps, H.264 yuv420p, +faststart (20.9s matching reel-07-teaser.srt).
set -euo pipefail

SRC_DIR="$(cd "$(dirname "$0")" && pwd)"
FRAMES_DIR="$SRC_DIR/frames"
cd "$SRC_DIR/static"

slot_asset() {
  local preferred="$1"
  local fallback="$2"
  if [[ -f "$FRAMES_DIR/$preferred" ]]; then
    printf '%s' "$FRAMES_DIR/$preferred"
  else
    printf '%s' "$fallback"
  fi
}

S01="$(slot_asset frame-01-engine-resolution.png card-stage-01.png)"
S02="$(slot_asset frame-02-branding-stamp.png card-stage-02.png)"
S03="card-stage-03.png"
S04="card-stage-04.png"
S05="card-stage-05.png"
S06="$(slot_asset frame-03-trust-matrix-before.png card-stage-06.png)"
S07="$(slot_asset frame-05-observation-headers.png card-stage-07.png)"
REP="$(slot_asset frame-04-trust-matrix-after.png card-trust-matrix-repair.png)"

IN=()
SEG() { IN+=(-loop 1 -t "$2" -i "$1"); }
SEG "reel-07-dynamic-build-cover.png" 3.5
for asset in "$S01" "$S02" "$S03" "$S04" "$S05" "$S06" "$S07"; do
  SEG "$asset" 1.8
done
SEG "$REP" 2.2
SEG "reel-07-dynamic-build-cover.png" 2.6

# Scale/pad helper: 1080x1920 full-frame stills pass through 1:1; 1600x900 cards scale to 1000w centered.
seg_filter() {
  local idx="$1"
  local path="$2"
  local fade_out_st="$3"
  if [[ "$path" == "$FRAMES_DIR/"* ]]; then
    printf '[%d:v]fps=30,scale=1080:1920,setsar=1,fade=t=in:st=0:d=0.3,fade=t=out:st=%s:d=0.3,format=yuv420p[v%d];' "$idx" "$fade_out_st" "$idx"
  else
    printf '[%d:v]fps=30,scale=1000:-2,pad=1080:1920:(ow-iw)/2:(oh-ih)/2:#08090C,setsar=1,fade=t=in:st=0:d=0.3,fade=t=out:st=%s:d=0.3,format=yuv420p[v%d];' "$idx" "$fade_out_st" "$idx"
  fi
}

FC='[0:v]fps=30,setsar=1,fade=t=in:st=0:d=0.5,format=yuv420p[v0];'
n=1
for asset in "$S01" "$S02" "$S03" "$S04" "$S05" "$S06" "$S07"; do
  FC+="$(seg_filter "$n" "$asset" "1.5")"
  n=$((n+1))
done
FC+="$(seg_filter "$n" "$REP" "1.9")"
n=$((n+1))
FC+="[$n:v]fps=30,setsar=1,fade=t=in:st=0:d=0.4,format=yuv420p[v$n];"
CAT='[v0][v1][v2][v3][v4][v5][v6][v7][v8][v9]concat=n=10:v=1:a=0[vout]'

ffmpeg -y "${IN[@]}" -filter_complex "$FC$CAT" -map "[vout]" -r 30 \
  -c:v libx264 -preset medium -crf 20 -pix_fmt yuv420p -movflags +faststart \
  reel-07-dynamic-build-teaser.mp4 2> /tmp/teaser-ffmpeg.log

echo '--- teaser slots ---'
printf '  stage-01: %s\n  stage-02: %s\n  stage-06: %s\n  stage-07: %s\n  repair:   %s\n' \
  "$(basename "$S01")" "$(basename "$S02")" "$(basename "$S06")" "$(basename "$S07")" "$(basename "$REP")"
echo '--- teaser probe ---'
ffprobe -v error -show_entries format=duration,size -show_entries stream=codec_name,width,height,r_frame_rate -of default=noprint_wrappers=1 reel-07-dynamic-build-teaser.mp4
