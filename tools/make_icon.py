"""Render CLIPCO's icons and sounds using only the standard library.

    assets/icon.ico, lolrec/ui/icon.png   app icon (same design as icon.svg)
    lolrec/ui/tray_idle.ico               tray: waiting for a game (grey dot)
    lolrec/ui/tray_rec.ico                tray: recording (red dot)
    lolrec/ui/tray_paused.ico             tray: auto-record off (hollow ring)
    lolrec/ui/saved.wav                   "clip saved" chime
"""

import math
import struct
import wave
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UI = ROOT / "lolrec" / "ui"
SS = 4  # supersampling per axis


def lerp(a, b, t):
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(len(a)))


def over(dst, src):
    sa = src[3]
    da = dst[3] * (1 - sa)
    a = sa + da
    if a == 0:
        return (0, 0, 0, 0)
    return tuple((src[i] * sa + dst[i] * da) / a for i in range(3)) + (a,)


def hexc(h, a=1.0):
    return tuple(int(h[i:i + 2], 16) / 255 for i in (1, 3, 5)) + (a,)


def make_sampler(style: str = "color", tray: bool = False):
    """CLIPCO logo: a gradient "C" wrapped around a play button.
    style: color | idle (grey) | paused (grey C + pause bars)."""
    violet, pink, amber = hexc("#8B5CF6"), hexc("#EC4899"), hexc("#F59E0B")
    light, mid = hexc("#F2F2F7"), hexc("#8E8E93")
    gap = math.radians(40)
    r_mid, half = 72, 14
    caps = [(128 + r_mid * math.cos(a), 128 - r_mid * math.sin(a)) for a in (gap, -gap)]
    tri = [(110, 96), (110, 160), (164, 128)]

    def in_tri(x, y):
        (x1, y1), (x2, y2), (x3, y3) = tri
        d = (y2 - y3) * (x1 - x3) + (x3 - x2) * (y1 - y3)
        a = ((y2 - y3) * (x - x3) + (x3 - x2) * (y - y3)) / d
        b = ((y3 - y1) * (x - x3) + (x1 - x3) * (y - y3)) / d
        return a >= 0 and b >= 0 and a + b <= 1

    def sample(x, y):
        px = (0, 0, 0, 0)
        lo, hi, r = (8, 248, 56) if not tray else (2, 254, 60)
        cx = min(max(x, lo + r), hi - r)
        cy = min(max(y, lo + r), hi - r)
        if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
            px = lerp(hexc("#1E1A35"), hexc("#0C0A15"), (y - lo) / (hi - lo))
        d = math.hypot(x - 128, y - 128)
        ang = math.atan2(-(y - 128), x - 128)
        on_arc = abs(d - r_mid) <= half and abs(ang) >= gap
        on_cap = any(math.hypot(x - cx2, y - cy2) <= half for cx2, cy2 in caps)
        if on_arc or on_cap:
            t = min(1.0, max(0.0, ((x - 40) + (y - 40)) / 352))
            if style == "color":
                c = lerp(violet, pink, t / 0.55) if t < 0.55 else lerp(pink, amber, (t - 0.55) / 0.45)
            else:
                c = lerp(light, mid, t) if style == "idle" else mid
            px = over(px, c)
        if style == "paused":
            if 100 <= y <= 156 and (106 <= x <= 122 or 134 <= x <= 150):
                px = over(px, light)
        elif in_tri(x, y):
            px = over(px, (1, 1, 1, 1))
        return px
    return sample


def render(n, sample):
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

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b""))


def write_ico(path: Path, sample, sizes) -> dict:
    pngs = {n: render(n, sample) for n in sizes}
    header = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    entries = b""
    for n in sizes:
        entries += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(pngs[n]), offset)
        offset += len(pngs[n])
    path.write_bytes(header + entries + b"".join(pngs[n] for n in sizes))
    return pngs


def write_chime(path: Path) -> None:
    """Two soft rising sine notes (~0.25 s), like a camera 'saved' blip."""
    rate = 44100
    frames = bytearray()
    total = int(rate * 0.3)
    samples = [0.0] * total
    for freq, start, length in ((880.0, 0.0, 0.12), (1318.5, 0.09, 0.2)):
        s0 = int(start * rate)
        n = int(length * rate)
        for i in range(n):
            t = i / rate
            env = min(1.0, t / 0.005) * math.exp(-t * 18)
            if s0 + i < total:
                samples[s0 + i] += 0.35 * env * math.sin(2 * math.pi * freq * t)
    for v in samples:
        frames += struct.pack("<h", int(max(-1, min(1, v)) * 32767))
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(bytes(frames))


def main():
    pngs = write_ico(ROOT / "assets" / "icon.ico", make_sampler("color"), [256, 64, 48, 32, 24, 16])
    (UI / "icon.png").write_bytes(pngs[256])
    tray = [32, 24, 20, 16]
    write_ico(UI / "tray_rec.ico", make_sampler("color", tray=True), tray)
    write_ico(UI / "tray_idle.ico", make_sampler("idle", tray=True), tray)
    write_ico(UI / "tray_paused.ico", make_sampler("paused", tray=True), tray)
    write_chime(UI / "saved.wav")
    print("wrote icons and chime")


if __name__ == "__main__":
    main()
