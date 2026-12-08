#!/usr/bin/env python3
"""
wix_banner.py -- draw the top banner of SP-Link's Windows installer.

    python3 tools/wix_banner.py [outdir]   # -> desktop/src-tauri/wix/banner.bmp

The banner is the strip across the top of the installer's inner pages
(Destination Folder, Ready to install, Installing...): 493x58 pixels, a 24-bit
BMP, as WiX's WixUIBannerBmp wants it. It is StarPilot's banner
(packaging/macos/art/starpilot-banner-2026.png, the one on the Mac disk image)
scaled to the strip's height, centred, with the strip's left and right filled
with black. desktop/src-tauri/wix/banner.wxs puts it in the installer.

The installer shows the strip 1:1 at 100% display scaling. At 125% or 150%,
Windows Installer stretches it to fit (about 616x73 or 740x87 pixels): it
cannot take a larger picture for those, so there it is a little softer.

Needs Pillow. The BMP is committed, so a build needs neither this script nor
Pillow.
"""
import hashlib
import pathlib
import sys

from PIL import Image, ImageFilter

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "desktop/src-tauri/wix"
BANNER = ROOT / "packaging/macos/art/starpilot-banner-2026.png"
# A different file would quietly redraw the banner; this says so instead.
BANNER_SHA256 = "a54559421699113c07f339cd586f092da9ba04100c89ebf3cdcafe8b57931054"

W, H = 493, 58            # WiX's banner bitmap, in pixels
WINGS = (0, 0, 0)         # left and right of the banner


def main():
    out = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else OUT
    data = BANNER.read_bytes()
    got = hashlib.sha256(data).hexdigest()
    if got != BANNER_SHA256:
        sys.exit(f"error: {BANNER.relative_to(ROOT)} has sha256 {got}, not {BANNER_SHA256}")

    src = Image.open(BANNER).convert("RGB")
    w = round(src.width * H / src.height)
    # A 6x reduction: Lanczos, then a light unsharp mask to win back some of
    # the detail it averages away (the "STARPATH" letters, the stars).
    small = src.resize((w, H), Image.LANCZOS)
    small = small.filter(ImageFilter.UnsharpMask(radius=0.8, percent=70, threshold=0))

    strip = Image.new("RGB", (W, H), WINGS)
    strip.paste(small, ((W - w) // 2, 0))

    out.mkdir(parents=True, exist_ok=True)
    path = out / "banner.bmp"
    strip.save(path, format="BMP")  # RGB -> 24 bits a pixel, uncompressed
    print(f"{path}  {W}x{H}, banner {w}x{H} at x={(W - w) // 2}")


if __name__ == "__main__":
    main()
