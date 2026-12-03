"""Render the setup wizard's images (24-bit BMP, as Inno Setup expects) into installer/.

    wizard-large-*.bmp   the tall image on the Welcome/Finish pages (164x314 at 100%)
    wizard-small-*.bmp   the icon in the top-right of the other pages (55x55 at 100%)
Both are generated at 100% and 200% so they stay sharp on high-DPI screens.
"""

import math
import struct
from pathlib import Path

from make_icon import _tile, hexc, in_squircle, lerp, over, paint_glyph

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "installer"
SS = 3


def write_bmp(path: Path, w: int, h: int, pixel) -> None:
    row_pad = (4 - (w * 3) % 4) % 4
    rows = []
    for y in range(h - 1, -1, -1):  # BMP rows go bottom-up
        row = bytearray()
        for x in range(w):
            acc = [0.0, 0.0, 0.0]
            for sy in range(SS):
                for sx in range(SS):
                    r, g, b = pixel(x + (sx + .5) / SS, y + (sy + .5) / SS)
                    acc[0] += r; acc[1] += g; acc[2] += b
            r, g, b = (min(255, round(v / (SS * SS) * 255)) for v in acc)
            row += bytes((b, g, r))
        rows.append(bytes(row) + b"\x00" * row_pad)
    data = b"".join(rows)
    header = struct.pack("<2sIHHI", b"BM", 54 + len(data), 0, 0, 54)
    info = struct.pack("<IiiHHIIiiII", 40, w, h, 1, 24, 0, len(data), 2835, 2835, 0, 0)
    path.write_bytes(header + info + data)


def large(scale: int):
    w, h = 164 * scale, 314 * scale
    top, bottom = hexc("#FFFFFF"), hexc("#E6E6EE")
    icon = 120 * scale  # glyph box size
    cx, cy = w / 2, h * 0.36

    def pixel(x, y):
        px = lerp(top, bottom, y / h)
        glow = max(0.0, 1 - math.hypot((x - cx) / (w * .9), (y - h * .2) / (h * .45)))
        px = over(px, (1, 1, 1, .5 * glow))
        # the clip stack, in 256-unit icon space
        gx, gy = (x - cx) / icon * 256 + 128, (y - cy) / icon * 256 + 128
        if -40 < gx < 296 and -40 < gy < 296:
            px = paint_glyph(px, gx, gy)
        return px[:3]
    return w, h, pixel


def small(scale: int):
    n = 55 * scale

    def pixel(x, y):
        gx, gy = x / n * 256, y / n * 256
        px = (1, 1, 1, 1)  # the wizard header is white
        if in_squircle(gx, gy, 10, 246):
            px = paint_glyph(_tile(gx, gy, 10, 246), gx, gy, detail=False)
        return px[:3]
    return n, n, pixel


def main():
    for scale in (1, 2):
        write_bmp(OUT / f"wizard-large-{164 * scale}.bmp", *large(scale))
        write_bmp(OUT / f"wizard-small-{55 * scale}.bmp", *small(scale))
    print("wrote", ", ".join(p.name for p in sorted(OUT.glob("wizard-*.bmp"))))


if __name__ == "__main__":
    main()
