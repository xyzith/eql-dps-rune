#!/usr/bin/env python3
"""Makes icon.ico from icon.png, both in this folder. Run it by hand after icon.png changes and
commit the result; no build or test needs it. It needs Pillow.

Sizes up to 128 px are stored as bitmaps, not PNG: the window loads those, and Windows would load
its PNG decoder before the first frame otherwise (see rune's `set_app_icon_resource`).
"""

import io
import struct
from pathlib import Path

from PIL import Image

BITMAPS = [16, 20, 24, 28, 32, 40, 48, 64, 128]
PNGS = [256]


def bitmap(image):
    size = image.width
    # The height counts the colours and the mask below them. Rows go bottom up.
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    colours = image.tobytes("raw", "BGRA", 0, -1)
    # One bit per pixel, set where the icon is see-through; each row is padded to 4 bytes.
    see_through = image.getchannel("A").point(lambda alpha: 255 * (alpha == 0), "1")
    mask = see_through.tobytes("raw", "1", (size + 31) // 32 * 4, -1)
    return header + colours + mask


def png(image):
    out = io.BytesIO()
    image.save(out, "PNG", optimize=True)
    return out.getvalue()


folder = Path(__file__).resolve().parent
source = Image.open(folder / "icon.png").convert("RGBA")
images = [
    (size, encode(source.resize((size, size), Image.Resampling.LANCZOS)))
    for sizes, encode in [(BITMAPS, bitmap), (PNGS, png)]
    for size in sizes
]
entries, data = b"", b""
for size, image in images:
    offset = 6 + 16 * len(images) + len(data)
    # 256 does not fit in the byte: it is written as 0.
    entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(image), offset)
    data += image
(folder / "icon.ico").write_bytes(struct.pack("<HHH", 0, 1, len(images)) + entries + data)
