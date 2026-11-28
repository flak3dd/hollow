# Real-UI Proof Stills - Capture Protocol

All 5 real-UI proof stills are captured deterministically from native macOS `HollowApp` SwiftUI/AppKit views (`NSHostingView` Retina capture) and framed strictly inside the `y: 170–1540` Reels safe zone (`1080×1920`):

- `frame-01-engine-resolution.png` — `AppearanceView` (`Pinned Chrome for Testing 146.0.7680.31`) + `Server log` engine resolution
- `frame-02-branding-stamp.png` — `ProfileDetailView` + `Server log` `BrandStamp` verification line for the per-profile `.app` bundle
- `frame-03-trust-matrix-before.png` — `FingerprintView` pre-flight score `11.0 VETO` (`High friction risk`) with 3 flagged gates
- `frame-04-trust-matrix-after.png` — `FingerprintView` `76.6 READY` after one-click `Quick Fix Config` (`10/10` gates clear)
- `frame-05-observation-headers.png` — `CookiesView` passive WAF / `Set-Cookie` observer (`cf_clearance`, `_abck`, `datadome`, Grade A `94.0/100`)

## Regenerate End-to-End

```bash
(cd apps/HollowApp && HOLLOW_UI_SNAPSHOT_DIR=/tmp/hollow-proof-raw swift test --filter captureDynamicBuildProofFrames)
python3 docs/marketing/brand/sources/compose_frames.py /tmp/hollow-proof-raw
./docs/marketing/brand/sources/build_teaser.sh
```
