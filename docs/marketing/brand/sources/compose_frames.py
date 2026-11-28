#!/usr/bin/env python3
"""Compose the 5 native HollowApp UI proof stills into 1080x1920 Reels frames
strictly bounded to the Reels safe zone (y: 170..1540) per frames/README.md.
"""

from __future__ import annotations

import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent
FRAMES_DIR = ROOT / "frames"

VOID = (8, 9, 12, 255)          # #08090C
PLATE = (17, 19, 25, 255)       # #111319
RIM = (38, 44, 62, 255)         # subtle bezel border
PEARL = (246, 248, 252, 255)    # #F6F8FC
DIM = (138, 147, 166, 255)      # #8A93A6
PERI = (163, 184, 255, 255)     # #A3B8FF
LIVE = (51, 221, 160, 255)      # #33DDA0
VETO = (255, 92, 92, 255)       # #FF5C5C

SPECS = [
    (
        "raw-frame-01-engine-resolution.png",
        "frame-01-engine-resolution.png",
        "STAGE 01 · ENGINE RESOLUTION",
        "VENDORED CHROME FOR TESTING 146.0.7680.31",
        PERI,
    ),
    (
        "raw-frame-02-branding-stamp.png",
        "frame-02-branding-stamp.png",
        "STAGE 02 · DYNAMIC BRANDING",
        "BRANDSTAMP VERIFIED PER-PROFILE .APP BUNDLE",
        PERI,
    ),
    (
        "raw-frame-03-trust-matrix-before.png",
        "frame-03-trust-matrix-before.png",
        "STAGE 06 · PRE-FLIGHT COHERENCE GATE",
        "11.0 / 100 VETO — 3 MISMATCHES CAUGHT PRE-SPAWN",
        VETO,
    ),
    (
        "raw-frame-04-trust-matrix-after.png",
        "frame-04-trust-matrix-after.png",
        "ONE-CLICK QUICK FIX REPAIR",
        "11.0 VETO -> 76.6 READY · 10/10 GATES CLEAR",
        LIVE,
    ),
    (
        "raw-frame-05-observation-headers.png",
        "frame-05-observation-headers.png",
        "STAGE 07 · PASSIVE WAF & COOKIE OBSERVER",
        "GRADE A 94/100 · CF_CLEARANCE / _ABCK / DATADOME",
        LIVE,
    ),
]


def load_font(size: int, mono: bool = False, bold: bool = False) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    candidates = (
        [
            "/System/Library/Fonts/SFNSMono.ttf",
            "/System/Library/Fonts/Menlo.ttc",
            "/Library/Fonts/Arial Unicode.ttf",
        ]
        if mono
        else [
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf" if bold else "/System/Library/Fonts/HelveticaNeue.ttc",
            "/System/Library/Fonts/Helvetica.ttc",
        ]
    )
    for path in candidates:
        if Path(path).exists():
            try:
                return ImageFont.truetype(path, size=size)
            except Exception:
                continue
    return ImageFont.load_default()


def rounded_mask(size: tuple[int, int], radius: int) -> Image.Image:
    mask = Image.new("L", size, 0)
    draw = ImageDraw.Draw(mask)
    draw.rounded_rectangle((0, 0, size[0] - 1, size[1] - 1), radius=radius, fill=255)
    return mask


def compose_one(raw_path: Path, out_path: Path, stage_kicker: str, badge_text: str, accent: tuple[int, int, int, int]) -> None:
    W, H = 1080, 1920
    # Safe zone strictly y: 170..1540 (height = 1370px)
    canvas = Image.new("RGBA", (W, H), VOID)
    draw = ImageDraw.Draw(canvas)

    font_kicker = load_font(22, mono=True, bold=True)
    font_sub = load_font(25, mono=False, bold=True)
    font_titlebar = load_font(17, mono=True, bold=False)

    # Kicker pill at y = 176..218 (strictly >= 170)
    kicker_bbox = draw.textbbox((0, 0), stage_kicker, font=font_kicker)
    pill_w = (kicker_bbox[2] - kicker_bbox[0]) + 36
    draw.rounded_rectangle((48, 174, 48 + pill_w, 214), radius=20, fill=PLATE, outline=accent, width=2)
    draw.text((66, 182), stage_kicker, font=font_kicker, fill=accent)

    # Subtitle at y = 224..256
    draw.text((50, 224), badge_text, font=font_sub, fill=PEARL)

    # Native macOS window card strictly within y = 266..1536 (<= 1540!)
    card_x, card_y = 44, 266
    card_w, card_h = 992, 1270
    titlebar_h = 38
    draw.rounded_rectangle(
        (card_x - 2, card_y - 2, card_x + card_w + 2, card_y + card_h + 2),
        radius=20,
        fill=PLATE,
        outline=RIM,
        width=2,
    )

    # macOS traffic lights + Hollow window chrome header
    card_img = Image.new("RGBA", (card_w, card_h), PLATE)
    cdraw = ImageDraw.Draw(card_img)
    cdraw.rectangle((0, 0, card_w, titlebar_h), fill=(14, 17, 26, 255))
    cdraw.line((0, titlebar_h, card_w, titlebar_h), fill=RIM, width=1)
    for idx, dot_col in enumerate([(255, 95, 86, 255), (255, 189, 46, 255), (39, 201, 63, 255)]):
        cx = 22 + idx * 20
        cy = titlebar_h // 2
        cdraw.ellipse((cx - 6, cy - 6, cx + 6, cy + 6), fill=dot_col)
    cdraw.text((98, 9), "Hollow.app — Local Workspace (127.0.0.1)", font=font_titlebar, fill=DIM)

    raw = Image.open(raw_path).convert("RGBA")
    body_h = card_h - titlebar_h
    # Fit raw 960x1180 (1920x2360 Retina) cleanly into 992x1232 preserving aspect ratio
    scale = min(card_w / raw.width, body_h / raw.height)
    new_w = int(round(raw.width * scale))
    new_h = int(round(raw.height * scale))
    resized = raw.resize((new_w, new_h), Image.Resampling.LANCZOS)
    ox = (card_w - new_w) // 2
    oy = titlebar_h + (body_h - new_h) // 2
    card_img.paste(resized, (ox, oy))

    mask = rounded_mask((card_w, card_h), radius=18)
    canvas.paste(card_img, (card_x, card_y), mask)
    draw.rounded_rectangle(
        (card_x, card_y, card_x + card_w - 1, card_y + card_h - 1),
        radius=18,
        outline=RIM,
        width=2,
    )

    out_path.parent.mkdir(parents=True, exist_ok=True)
    canvas.convert("RGB").save(out_path, format="PNG", optimize=True)


def main() -> int:
    raw_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("/tmp/hollow-proof-raw")
    for raw_name, out_name, kicker, sub, col in SPECS:
        raw_path = raw_dir / raw_name
        if not raw_path.is_file():
            raise FileNotFoundError(f"Missing raw UI capture: {raw_path}")
        out_path = FRAMES_DIR / out_name
        compose_one(raw_path, out_path, kicker, sub, col)
        with Image.open(out_path) as im:
            print(f"  wrote {out_path.name:<38} {im.size[0]}x{im.size[1]} ({out_path.stat().st_size}B)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
