# Reel 07 — Dynamic Build teaser (with audio)

## Outputs (28 Nov 2026)

| File | Spec |
|------|------|
| `reel-07-dynamic-build-teaser-with-audio.mp4` | 1080×1920 9:16, 30 fps, H.264 + AAC 48 kHz stereo ~192 kbps, ~20.93 s, loudness ≈ −14 LUFS |
| `reel-07-dynamic-build-teaser-with-audio-4x5.mp4` | 1080×1350 4:5 center-crop of the same cut (feed/carousel) |
| `../brand/sources/static/reel-07-dynamic-build-teaser.silent-master.mp4` | Backup of the silent master used as video source |
| `../brand/sources/static/reel-07-dynamic-build-teaser.mp4` | Silent master (recipe output; **no audio track**) |
| `../brand/sources/static/reel-07-dynamic-build-teaser-with-audio.mp4` | Same as the reels 9:16 with-audio deliverable |

## What changed vs the old silent teaser

- Added a stereo AAC soundtrack bed (fade in 0.4 s / fade out 0.8 s).
- Loudness normalized to Meta-friendly ≈ −14 LUFS (measured −14.0 LUFS / −2.0 dBTP on the 9:16).
- Kept the existing visual edit and SRT timing (`docs/marketing/social/copy/reel-07-teaser.srt`).
- Added an optional 4:5 feed crop; did **not** upload to Meta or change live ads.

## Soundtrack provenance

- **Source:** audio track extracted from the existing Hollow marketing asset `docs/marketing/social/reels/promo-hollow-reels-9x16.mp4` (project kit; already used in Hollow social reels).
- **Processing:** trim to 20.93 s → soft fades → EBU R128-style `loudnorm` target I=−14 / TP=−1.5 → AAC 192 kbps.
- **No third-party stock library download** and no copyrighted commercial track was introduced.

## Rebuild

```bash
# Silent video (existing recipe)
just media-teaser   # or: ./docs/marketing/brand/sources/build_teaser.sh

# Then remux audio (see docs/marketing/_reel07_build/ for intermediate wavs)
# Or re-run the agent mux steps documented in this session.
```

## Open on Mac

```bash
open /Users/adminuser/hollow/docs/marketing/social/reels/reel-07-dynamic-build-teaser-with-audio.mp4
# or Quick Look:
qlmanage -p /Users/adminuser/hollow/docs/marketing/social/reels/reel-07-dynamic-build-teaser-with-audio.mp4
```
