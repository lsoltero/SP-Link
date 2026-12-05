#!/usr/bin/env python3
"""
dmg_background.py -- draw SP-Link's disk image backdrop.

    python3 tools/dmg_background.py [outdir]   # -> packaging/macos/dmg-background{,@2x}.png

The picture is StarPilot's banner (packaging/macos/art/starpilot-banner-2026.png,
the one on StarPilot's own disk image) across the top, then "Drag SP-Link into
your Applications folder" and an arrow from the app to the Applications link.
The slot positions here and in packaging/macos/make-dmg.sh must agree.

Adapted from StarPilot's tools/dmg_background.py (lsoltero/StarPilot): the same
band, banner fit, colours and arrow. Needs Pillow. The PNGs are committed, so a
build needs neither this script nor Pillow.
"""
import hashlib
import pathlib
import sys

from PIL import Image, ImageDraw, ImageFont

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "packaging/macos"
BANNER = ROOT / "packaging/macos/art/starpilot-banner-2026.png"
# A different file would quietly redraw the header; this says so instead.
BANNER_SHA256 = "a54559421699113c07f339cd586f092da9ba04100c89ebf3cdcafe8b57931054"

W, H = 640, 580           # the window's content area, in points
HEADER = 132              # the dark band the banner sits in
BANNER_INSET = 10         # band left above the banner
APP_XY = (160, 268)       # SP-Link.app
APPS_XY = (480, 268)      # the Applications link the arrow points at
# The second row (README_XY, LICENSE_XY in make-dmg.sh) carries no drawing.

INSTRUCTION = "Drag SP-Link into your Applications folder"
PALE = (244, 246, 249)
ARROW = (150, 158, 170)


def font(size):
    for path in ("/System/Library/Fonts/HelveticaNeue.ttc",
                 "/System/Library/Fonts/Helvetica.ttc"):
        if pathlib.Path(path).exists():
            try:
                return ImageFont.truetype(path, size)
            except OSError:
                pass
    return ImageFont.load_default()


def load_banner():
    data = BANNER.read_bytes()
    got = hashlib.sha256(data).hexdigest()
    if got != BANNER_SHA256:
        sys.exit(f"error: {BANNER} is not the recorded banner\n"
                 f"  expected {BANNER_SHA256}\n  got      {got}")
    with Image.open(BANNER) as im:
        return im.convert("RGB")


def edge_colour(banner):
    """The banner's left and right edges, median by brightness: the band is
    painted this colour so the join with the artwork doesn't show."""
    px = banner.load()
    edge = [px[x, y][:3] for x in (0, 1, banner.width - 2, banner.width - 1)
            for y in range(banner.height)]
    edge.sort(key=lambda c: c[0] + c[1] + c[2])
    return edge[len(edge) // 2]


def draw(scale, banner):
    w, h = W * scale, H * scale
    img = Image.new("RGB", (w, h), PALE)
    d = ImageDraw.Draw(img)

    # The band stops at the artwork's bottom edge (no black strip under it).
    band_h = HEADER - BANNER_INSET
    d.rectangle([0, 0, w, band_h * scale], fill=edge_colour(banner))
    bh = (HEADER - 2 * BANNER_INSET) * scale
    bw = round(banner.width * bh / banner.height)
    img.paste(banner.resize((bw, bh), Image.LANCZOS), ((w - bw) // 2, BANNER_INSET * scale))

    d.text((W // 2 * scale, (HEADER + 26) * scale), INSTRUCTION,
           font=font(15 * scale), fill=(96, 102, 114), anchor="ma")

    y = APP_XY[1] * scale
    x0, x1 = (APP_XY[0] + 78) * scale, (APPS_XY[0] - 78) * scale
    d.line([(x0, y), (x1 - 13 * scale, y)], fill=ARROW, width=max(2, 3 * scale // 2))
    d.polygon([(x1, y), (x1 - 15 * scale, y - 9 * scale), (x1 - 15 * scale, y + 9 * scale)],
              fill=ARROW)
    return img


def main():
    out = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else OUT
    out.mkdir(parents=True, exist_ok=True)
    banner = load_banner()
    for scale, suffix in ((1, ""), (2, "@2x")):
        path = out / f"dmg-background{suffix}.png"
        draw(scale, banner).save(path)
        print(f"  {path}  {W * scale}x{H * scale}")


if __name__ == "__main__":
    main()
