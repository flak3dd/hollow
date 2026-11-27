# Dynamic Build Media Kit - Sources

Parametric brand-grounded masters. Midnight Atlas palette (BRAND-KIT.md):
void #08090C, plate #111319, rim #1B1E26, periwinkle #A3B8FF, indigo #5B79F2,
halo #7C9CFF, live #33DDA0, pearl #F6F8FC, amber #FFB454, veto #FF5C5C.
Fonts: Inter with Helvetica/Arial fallback; JetBrains Mono with Menlo fallback.

- gen.py           -> 17 SVG masters + static/*.png renders (7 compositions + 10 stage cards)
- gen_banners.py   -> email-banner-600, email-banner-wide, producthunt-gallery, twitter-card
- build_teaser.sh  -> reel-07-dynamic-build-teaser.mp4 (cover -> 7 stages -> repair -> CTA)

Regenerate everything:
    just media-render      # SVG masters -> PNGs
    just media-teaser      # re-render + rebuild the teaser MP4

Static deliverables live in static/. SVGs are the editable source of truth.
