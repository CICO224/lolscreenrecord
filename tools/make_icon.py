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


SQUIRCLE_N = 5.0  # superellipse exponent: the macOS app-icon shape


def in_squircle(x, y, lo, hi):
    c, r = (lo + hi) / 2, (hi - lo) / 2
    return abs((x - c) / r) ** SQUIRCLE_N + abs((y - c) / r) ** SQUIRCLE_N <= 1


def _sd_segment(px, py, ax, ay, bx, by):
    abx, aby, apx, apy = bx - ax, by - ay, px - ax, py - ay
    t = max(0.0, min(1.0, (apx * abx + apy * aby) / (abx * abx + aby * aby)))
    return math.hypot(apx - abx * t, apy - aby * t)


def _sd_triangle(px, py, pts):
    """Signed distance to a triangle (negative inside)."""
    d = min(_sd_segment(px, py, *pts[i], *pts[(i + 1) % 3]) for i in range(3))
    (x1, y1), (x2, y2), (x3, y3) = pts
    den = (y2 - y3) * (x1 - x3) + (x3 - x2) * (y1 - y3)
    a = ((y2 - y3) * (px - x3) + (x3 - x2) * (py - y3)) / den
    b = ((y3 - y1) * (px - x3) + (x1 - x3) * (py - y3)) / den
    return -d if (a >= 0 and b >= 0 and a + b <= 1) else d


GAP = math.radians(40)
R_MID, HALF = 70, 15
CAPS = [(128 + R_MID * math.cos(a), 128 - R_MID * math.sin(a)) for a in (GAP, -GAP)]
TRI = [(116, 103), (116, 153), (157, 128)]  # shrunk; corners rounded by ROUND
ROUND = 7


def glyph_sd(x, y):
    """Signed distance to the CLIPCO glyph: the "C" ring and the rounded play button."""
    d = math.hypot(x - 128, y - 128)
    ang = math.atan2(-(y - 128), x - 128)
    ring = abs(d - R_MID) - HALF if abs(ang) >= GAP else 1e9
    caps = min(math.hypot(x - cx, y - cy) for cx, cy in CAPS) - HALF
    tri = _sd_triangle(x, y, TRI) - ROUND
    return min(ring, caps, tri)


def make_sampler(style: str = "color", tray: bool = False):
    """CLIPCO, Apple style: a white "C" and play button on a soft indigo squircle.
    style: color | idle (grey tile) | paused (grey tile, pause bars)."""
    top, bottom = (hexc("#7C7CFF"), hexc("#4B3FD8")) if style == "color" else (hexc("#A1A1A8"), hexc("#6E6E76"))
    lo, hi = (10, 246) if not tray else (2, 254)

    def sample(x, y):
        if not in_squircle(x, y, lo, hi):
            return (0, 0, 0, 0)
        t = (y - lo) / (hi - lo)
        px = lerp(top, bottom, t)
        # soft light from the top, like Big Sur icons
        glow = max(0.0, 1 - math.hypot((x - 128) / 150, (y - 30) / 120))
        px = over(px, (1, 1, 1, 0.22 * glow))
        if style == "paused":
            sd = min(max(abs(x - 114) - 8, abs(y - 128) - 30), max(abs(x - 142) - 8, abs(y - 128) - 30)) - 2
        else:
            sd = glyph_sd(x, y)
        # drop shadow under the glyph
        sh = glyph_sd(x, y - 5) if style != "paused" else sd
        if sh < 8:
            px = over(px, (0.05, 0.02, 0.25, 0.28 * max(0.0, min(1.0, (8 - sh) / 8))))
        if sd <= 0:
            px = over(px, hexc("#FFFFFF"))
        elif sd < 1:  # anti-aliased edge
            px = over(px, (1, 1, 1, 1 - sd))
        if tray and style == "color":  # recording: red dot badge
            dd = math.hypot(x - 206, y - 206)
            if dd < 46:
                px = over(px, hexc("#FFFFFF"))
            if dd < 36:
                px = over(px, hexc("#FF3B30"))
        return px
    return sample


def squircle_path(lo=10, hi=246, steps=160) -> str:
    c, r = (lo + hi) / 2, (hi - lo) / 2
    pts = []
    for i in range(steps):
        a = 2 * math.pi * i / steps
        ca, sa = math.cos(a), math.sin(a)
        x = c + r * math.copysign(abs(ca) ** (2 / SQUIRCLE_N), ca)
        y = c + r * math.copysign(abs(sa) ** (2 / SQUIRCLE_N), sa)
        pts.append(f"{x:.2f} {y:.2f}")
    return "M" + " L".join(pts) + " Z"


def write_svg(path: Path) -> None:
    (cx1, cy1), (cx2, cy2) = CAPS
    (ax, ay), (bx, by), (tx, ty) = TRI
    path.write_text(f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#7C7CFF"/><stop offset="1" stop-color="#4B3FD8"/>
    </linearGradient>
    <radialGradient id="glow" cx="128" cy="30" r="150" gradientUnits="userSpaceOnUse" gradientTransform="translate(0 -6) scale(1 0.8)">
      <stop offset="0" stop-color="#fff" stop-opacity="0.22"/><stop offset="1" stop-color="#fff" stop-opacity="0"/>
    </radialGradient>
    <filter id="sh" x="-20%" y="-20%" width="140%" height="140%">
      <feDropShadow dx="0" dy="5" stdDeviation="4" flood-color="#0d0640" flood-opacity="0.35"/>
    </filter>
  </defs>
  <path d="{squircle_path()}" fill="url(#bg)"/>
  <path d="{squircle_path()}" fill="url(#glow)"/>
  <g filter="url(#sh)" fill="#fff" stroke="#fff">
    <path d="M{cx1:.2f} {cy1:.2f} A{R_MID} {R_MID} 0 1 0 {cx2:.2f} {cy2:.2f}" fill="none" stroke-width="{HALF * 2}" stroke-linecap="round"/>
    <path d="M{ax} {ay} L{bx} {by} L{tx} {ty} Z" stroke-width="{ROUND * 2}" stroke-linejoin="round"/>
  </g>
</svg>
""", encoding="utf-8")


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
    write_svg(UI / "icon.svg")
    write_svg(ROOT / "assets" / "icon.svg")
    tray = [32, 24, 20, 16]
    write_ico(UI / "tray_rec.ico", make_sampler("color", tray=True), tray)
    write_ico(UI / "tray_idle.ico", make_sampler("idle", tray=True), tray)
    write_ico(UI / "tray_paused.ico", make_sampler("paused", tray=True), tray)
    write_chime(UI / "saved.wav")
    print("wrote icons and chime")


if __name__ == "__main__":
    main()
