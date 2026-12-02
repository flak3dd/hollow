# stark-groove.mp4 — brand promo build

**Deliverable:** `docs/marketing/social/reels/stark-groove.mp4`
**Spec:** 1920×1080 · 30 fps CFR · H.264 High yuv420p (libx264, CRF 17, preset medium) · AAC 192 kb/s, 48 kHz stereo · 23.53 s (706 frames) · `+faststart`

## Audio
- Source: the audio stream of `social/reels/_promo-build/stark-groove.mp4` (Opus 48 kHz stereo, 23.5265 s, −14.96 LUFS / −0.99 dBTP, LRA 6). The sibling `stark-groove.m4a` is corrupt (missing moov atom) and was **not** used. The carrier file itself was left untouched.

## Cut map — every cut on a detected spectral-flux onset (grid ≈ 129.2 BPM)
| Seg | Window (s) | Source | Frames | Motion |
|----|------------|--------|--------|--------|
| 00 | 0.00–2.10 | intro brand card | 63 | slow zoom-in + fade-in |
| 01 | 2.10–2.83 | feature-01 | 22 | zoom-in |
| 02 | 2.83–3.53 | alt-01 (blur-fill) | 21 | zoom-out |
| 03 | 3.53–4.23 | feature-02 | 21 | pan L→R |
| 04 | 4.23–5.17 | alt-02 (blur-fill) | 28 | zoom-in |
| 05 | 5.17–6.33 | feature-03 | 35 | diagonal TL |
| 06 | 6.33–8.20 | alt-03 (blur-fill) | 56 | slow zoom-out (breakdown hero) |
| 07 | 8.20–9.13 | feature-04 | 28 | pan R→L |
| 08 | 9.13–10.10 | alt-04 (blur-fill) | 29 | zoom-in |
| 09 | 10.10–11.03 | feature-05 | 28 | diagonal BR |
| 10 | 11.03–12.43 | alt-05 (blur-fill) | 42 | zoom-out |
| 11 | 12.43–13.37 | feature-06 | 28 | zoom-in |
| 12 | 13.37–14.30 | alt-06 (blur-fill) | 28 | zoom-out |
| 13 | 14.30–15.23 | feature-07 | 28 | pan L→R |
| 14 | 15.23–16.20 | alt-07 (blur-fill) | 29 | zoom-in |
| 15 | 16.20–17.10 | feature-08 | 27 | diagonal TL |
| 16 | 17.10–18.07 | alt-08 (blur-fill) | 29 | zoom-out |
| 17 | 18.07–18.53 | feature-09 | 14 | 1-beat flash, pan R→L |
| 18 | 18.53–19.47 | alt-09 (blur-fill) | 28 | zoom-in |
| 19 | 19.47–20.40 | feature-10 | 28 | diagonal BR |
| 20 | 20.40–20.87 | alt-10 (blur-fill) | 14 | 1-beat flash, zoom-out |
| 21 | 20.87–23.53 | outro brand card | 80 | slow zoom-in, fade-out (last 0.45 s) |

## Assets
- 10 × `feature-*.png` (1376×768) — full-bleed 16:9
- 10 × `alt-*.png` (896×1200, 3:4) — pre-rendered blur-fill masters at 2880×1620 (gblur σ44 background, darkened 8%) so `zoompan` moves without jitter
- `hollow-mark-color.svg` → intro glow card, outro card (HOLLOW / BROWSER wordmark), 88 px @ 32 % watermark, top-right of every content segment
- Palette from the logo SVGs: `#a3b8ff → #5b79f2`, glow `#7c9cff`, base `#08090c / #1b1e26`

## Build notes / reproduce
- Pipeline script: `/tmp/sg_work/build.py` (log: `/tmp/sg_work/build.log`). Segments encoded individually (uniform `video_track_timescale=15360`), joined with the concat demuxer (`-c copy`), then muxed with the source audio (`-shortest`, `+faststart`).
- This ffmpeg build has **no `drawtext`** — all type is rasterized via `rsvg-convert` (`/tmp/sg_work/title.svg`).
