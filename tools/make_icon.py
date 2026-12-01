"""Render the app icon (same design as lolrec/ui/icon.svg) to assets/icon.ico
and lolrec/ui/icon.png using only the standard library."""

import math
import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SS = 4  # supersampling per axis


def lerp(a, b, t):
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(len(a)))


def over(dst, src):
    """Alpha-composite premultiplied-free RGBA floats (0..1)."""
    sa = src[3]
    da = dst[3] * (1 - sa)
    a = sa + da
    if a == 0:
        return (0, 0, 0, 0)
    return tuple((src[i] * sa + dst[i] * da) / a for i in range(3)) + (a,)


def hexc(h, a=1.0):
    return tuple(int(h[i:i + 2], 16) / 255 for i in (1, 3, 5)) + (a,)


def sample(x, y):
    """Colour at a point in the 256x256 design space."""
    px = (0, 0, 0, 0)
    # rounded square 8..248, radius 56
    lo, hi, r = 8, 248, 56
    cx = min(max(x, lo + r), hi - r)
    cy = min(max(y, lo + r), hi - r)
    if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
        px = lerp(hexc("#3a3a40"), hexc("#141416"), (y - lo) / (hi - lo))
    d = math.hypot(x - 128, y - 128)
    if 62 <= d <= 74:
        px = over(px, (1, 1, 1, 0.92))
    if d <= 44:
        t = min(1.0, math.hypot(x - 110, y - 113) / 66)
        px = over(px, lerp(hexc("#ff6b5e"), hexc("#e0241a"), t))
    return px


def render(n):
    rows = []
    scale = 256 / n
    for j in range(n):
        row = bytearray([0])
        for i in range(n):
            acc = [0.0, 0.0, 0.0, 0.0]
            for sj in range(SS):
                for si in range(SS):
                    c = sample((i + (si + .5) / SS) * scale, (j + (sj + .5) / SS) * scale)
                    for k in range(3):
                        acc[k] += c[k] * c[3]
                    acc[3] += c[3]
            a = acc[3] / (SS * SS)
            rgb = [acc[k] / acc[3] if acc[3] else 0 for k in range(3)]
            row += bytes(round(v * 255) for v in (*rgb, a))
        rows.append(bytes(row))
    raw = b"".join(rows)

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def main():
    sizes = [256, 64, 48, 32, 24, 16]
    pngs = {n: render(n) for n in sizes}
    (ROOT / "lolrec" / "ui" / "icon.png").write_bytes(pngs[256])
    header = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    entries = b""
    for n in sizes:
        entries += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(pngs[n]), offset)
        offset += len(pngs[n])
    (ROOT / "assets" / "icon.ico").write_bytes(header + entries + b"".join(pngs[n] for n in sizes))
    print("wrote assets/icon.ico and lolrec/ui/icon.png")


if __name__ == "__main__":
    main()
