#!/usr/bin/env python3
"""Rebuild SP-Link's app icons (macOS only: uses sips).

Sources, in desktop/src-tauri/icons/src/: SP-Link's icon (since 1.0.3), StarPilot's own "SP" icon
with the SP in red (#FF4D40) and a gold Texas outline holding a gold star in place of its star burst:
  SP-Link-1024.png  square 1024 px icon, for Windows and Linux
  SP-Link.icns      the macOS icon in Apple's shape (StarPilot's tile), used as is
Writes every icon tauri.conf.json and the Windows bundle use, plus icon.ico (PNG-in-ICO).
"""
import os, shutil, struct, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ICONS = os.path.join(HERE, '..', 'desktop', 'src-tauri', 'icons')
SRC = os.path.join(ICONS, 'src', 'SP-Link-1024.png')
ICNS = os.path.join(ICONS, 'src', 'SP-Link.icns')

PNGS = {'32x32.png': 32, '128x128.png': 128, '128x128@2x.png': 256, 'icon.png': 512,
        'Square30x30Logo.png': 30, 'Square44x44Logo.png': 44, 'Square71x71Logo.png': 71,
        'Square89x89Logo.png': 89, 'Square107x107Logo.png': 107, 'Square142x142Logo.png': 142,
        'Square150x150Logo.png': 150, 'Square284x284Logo.png': 284, 'Square310x310Logo.png': 310,
        'StoreLogo.png': 50}
ICO_SIZES = [16, 24, 32, 48, 64, 128, 256]


def resize(size, out):
    subprocess.run(['sips', '-z', str(size), str(size), SRC, '--out', out],
                   check=True, stdout=subprocess.DEVNULL)


def main():
    for name, size in PNGS.items():
        resize(size, os.path.join(ICONS, name))
    shutil.copyfile(ICNS, os.path.join(ICONS, 'icon.icns'))
    with tempfile.TemporaryDirectory() as tmp:
        images = []
        for size in ICO_SIZES:
            path = os.path.join(tmp, f'{size}.png')
            resize(size, path)
            with open(path, 'rb') as f:
                images.append((size, f.read()))
    # ICO: header, one 16-byte entry per image, then the PNG data (size 256 is written as 0).
    offset = 6 + 16 * len(images)
    out = struct.pack('<HHH', 0, 1, len(images))
    for size, data in images:
        out += struct.pack('<BBBBHHII', size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    out += b''.join(data for _, data in images)
    with open(os.path.join(ICONS, 'icon.ico'), 'wb') as f:
        f.write(out)
    print('icons written to', os.path.normpath(ICONS))


if __name__ == '__main__':
    sys.exit(main())
