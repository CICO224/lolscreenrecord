"""Render the app's icons and sounds using only the standard library.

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


def make_sampler(dot_from, dot_to, dot=True, tray=False):
    def sample(x, y):
        px = (0, 0, 0, 0)
        lo, hi, r = (8, 248, 56) if not tray else (4, 252, 64)
        cx = min(max(x, lo + r), hi - r)
        cy = min(max(y, lo + r), hi - r)
        if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
            px = lerp(hexc("#3a3a40"), hexc("#141416"), (y - lo) / (hi - lo))
        d = math.hypot(x - 128, y - 128)
        ring = (58, 78) if tray else (62, 74)
        if ring[0] <= d <= ring[1]:
            px = over(px, (1, 1, 1, 0.92))
        if dot and d <= (48 if tray else 44):
            t = min(1.0, math.hypot(x - 110, y - 113) / 66)
            px = over(px, lerp(hexc(dot_from), hexc(dot_to), t))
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
    app = make_sampler("#ff6b5e", "#e0241a")
    pngs = write_ico(ROOT / "assets" / "icon.ico", app, [256, 64, 48, 32, 24, 16])
    (UI / "icon.png").write_bytes(pngs[256])
    tray = [32, 24, 20, 16]
    write_ico(UI / "tray_rec.ico", make_sampler("#ff6b5e", "#e0241a", tray=True), tray)
    write_ico(UI / "tray_idle.ico", make_sampler("#c7c7cc", "#8e8e93", tray=True), tray)
    write_ico(UI / "tray_paused.ico", make_sampler("#000000", "#000000", dot=False, tray=True), tray)
    write_chime(UI / "saved.wav")
    print("wrote icons and chime")


if __name__ == "__main__":
    main()
