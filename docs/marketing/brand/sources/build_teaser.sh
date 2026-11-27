#!/usr/bin/env bash
# Reel 7 "Dynamic Build" teaser assembler.
# Sequence: cover (3.5s) -> stage cards 01-07 (1.8s each) -> trust-matrix repair (2.2s) -> cover CTA (2.6s).
# Output: 1080x1920 @30fps, H.264 yuv420p, +faststart.
set -euo pipefail
cd "$(dirname "$0")/static"

IN=""
SEG() { IN="$IN -loop 1 -t $2 -i $1"; }
SEG reel-07-dynamic-build-cover.png 3.5
for i in 01 02 03 04 05 06 07; do SEG "card-stage-$i.png" 1.8; done
SEG card-trust-matrix-repair.png 2.2
SEG reel-07-dynamic-build-cover.png 2.6

FC='[0:v]fps=30,setsar=1,fade=t=in:st=0:d=0.5,format=yuv420p[v0];'
n=1
for i in 01 02 03 04 05 06 07; do
  FC+="[$n:v]fps=30,scale=1000:-2,pad=1080:1920:(ow-iw)/2:(oh-ih)/2,setsar=1,fade=t=in:st=0:d=0.3,fade=t=out:st=1.5:d=0.3,format=yuv420p[v$n];"
  n=$((n+1))
done
FC+="[$n:v]fps=30,scale=1000:-2,pad=1080:1920:(ow-iw)/2:(oh-ih)/2,setsar=1,fade=t=in:st=0:d=0.3,fade=t=out:st=1.9:d=0.3,format=yuv420p[v$n];"
n=$((n+1))
FC+="[$n:v]fps=30,setsar=1,fade=t=in:st=0:d=0.4,format=yuv420p[v$n];"
CAT='[v0][v1][v2][v3][v4][v5][v6][v7][v8][v9]concat=n=10:v=1:a=0[vout]'

ffmpeg -y $IN -filter_complex "$FC$CAT" -map "[vout]" -r 30 \
  -c:v libx264 -preset medium -crf 20 -pix_fmt yuv420p -movflags +faststart \
  reel-07-dynamic-build-teaser.mp4 2> /tmp/teaser-ffmpeg.log

echo '--- teaser probe ---'
ffprobe -v error -show_entries format=duration,size -show_entries stream=codec_name,width,height,r_frame_rate -of default=noprint_wrappers=1 reel-07-dynamic-build-teaser.mp4
