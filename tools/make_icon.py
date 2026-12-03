"""Render Cicora's icons and sounds using only the standard library.

    assets/icon.ico, lolrec/ui/icon.png   app icon (same design as icon.svg)
    lolrec/ui/tray_idle.ico               tray: waiting for a game (grey "c")
    lolrec/ui/tray_rec.ico                tray: recording (red dot)
    lolrec/ui/tray_paused.ico             tray: auto-record off (pause badge)
    lolrec/ui/saved.wav                   "clip saved" chime

The design: the Cicora monogram, a lowercase "c" with a sparkle in its opening, in an indigo gradient
on a white squircle. Small sizes use a heavier stroke (under 48 px) and drop the sparkle (under 32 px and in the tray)
so they stay crisp. Inside the app
window the same logo is drawn in the user's accent color (lolrec/ui/index.html, .logo); the icon files,
tray and taskbar keep the indigo.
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


INDIGO = "#5E5CE6"
# The Cicora monogram (256-unit space): a lowercase "c" (a ring open on the right) and a sparkle in its
# opening, both with a light-to-deep gradient of the color, on a white tile.
R_MID, GAP = 70, math.radians(45)
SPARK = (184, 128, 28)


def _shade(color: str, x: float, y: float):
    """The glyph's gradient: lighter at the top left, deeper at the bottom right."""
    c = hexc(color)
    t = max(0.0, min(1.0, ((x - 58) + (y - 58)) / 280))
    return lerp(lerp(c, (1, 1, 1, 1), 0.30), lerp(c, (0, 0, 0, 1), 0.20), t)


def c_sd(x, y, half):
    """Signed distance to the "c": a ring of half-width `half` with round ends at the opening."""
    ang = math.atan2(-(y - 128), x - 128)
    ring = abs(math.hypot(x - 128, y - 128) - R_MID) - half if abs(ang) >= GAP else 1e9
    caps = min(math.hypot(x - (128 + R_MID * math.cos(a)), y - (128 - R_MID * math.sin(a))) for a in (GAP, -GAP)) - half
    return min(ring, caps)


def _in_sparkle(x, y, cx, cy, r):
    """A four-pointed sparkle: a superellipse with an exponent under 1 has concave sides."""
    return (abs(x - cx) / r) ** 0.55 + (abs(y - cy) / r) ** 0.55 <= 1


def paint_glyph(px, x, y, color=INDIGO, detail=True, sparkle=True):
    """Draw the monogram over px. Small sizes (detail=False) use a heavier stroke so it stays crisp."""
    half = 18 if detail else 23
    sx, sy, sr = SPARK if detail else (SPARK[0] + 2, SPARK[1], SPARK[2] - 4)
    sh = c_sd(x, y - 6, half)
    if sh < 10:  # soft shadow
        px = over(px, (0.05, 0.03, 0.2, 0.16 * max(0.0, min(1.0, (10 - sh) / 14))))
    if c_sd(x, y, half) <= 0 or (sparkle and _in_sparkle(x, y, sx, sy, sr)):
        px = over(px, _shade(color, x, y))
    return px


def _tile(x, y, lo, hi):
    """White tile with a hairline edge, so it still shows on white backgrounds."""
    px = lerp(hexc("#FFFFFF"), hexc("#ECECF2"), (y - lo) / (hi - lo))
    if not in_squircle(x, y, lo + 1.5, hi - 1.5):
        px = over(px, (0, 0, 0, 0.10))
    return px


def make_sampler(style: str = "color", tray: bool = False, detail: bool = True, sparkle: bool = True):
    """style: color | idle (grey "c") | paused (grey "c" and a pause badge)."""
    lo, hi = (10, 246) if not tray else (2, 254)
    color = INDIGO if style == "color" else "#8E8E93"

    def sample(x, y):
        if not in_squircle(x, y, lo, hi):
            return (0, 0, 0, 0)
        px = paint_glyph(_tile(x, y, lo, hi), x, y, color, detail, sparkle and not tray)
        if tray and style != "idle":  # badge: red dot while recording, pause bars while paused
            dd = math.hypot(x - 200, y - 200)
            if dd < 52:
                px = over(px, hexc("#FFFFFF"))
            if dd < 42:
                px = over(px, hexc("#FF3B30" if style == "color" else "#636366"))
            if style == "paused" and min(max(abs(x - 188) - 6, abs(y - 200) - 20), max(abs(x - 212) - 6, abs(y - 200) - 20)) <= 0:
                px = over(px, hexc("#FFFFFF"))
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


def glyph_svg(light: str, deep: str, prefix: str = "") -> str:
    """The monogram as SVG (no tile), shaded from `light` (top left) to `deep` (bottom right). They can be
    CSS values such as color-mix(in srgb, var(--accent) 70%, #fff): the app window's logo uses that."""
    sx, sy, sr = SPARK
    k = sr * 0.12  # sparkle waist
    spark = (f"M{sx} {sy - sr} C{sx + k} {sy - k} {sx + k} {sy - k} {sx + sr} {sy} "
             f"C{sx + k} {sy + k} {sx + k} {sy + k} {sx} {sy + sr} C{sx - k} {sy + k} {sx - k} {sy + k} {sx - sr} {sy} "
             f"C{sx - k} {sy - k} {sx - k} {sy - k} {sx} {sy - sr} Z")
    e = R_MID * math.cos(GAP)
    return (f'<defs><linearGradient id="{prefix}g" x1="58" y1="58" x2="198" y2="198" gradientUnits="userSpaceOnUse">'
            f'<stop offset="0" style="stop-color:{light}"/><stop offset="1" style="stop-color:{deep}"/></linearGradient>'
            f'<filter id="{prefix}sh" x="-30%" y="-30%" width="160%" height="160%"><feDropShadow dx="0" dy="6" '
            f'stdDeviation="6" flood-color="#0d0833" flood-opacity=".18"/></filter></defs>'
            f'<g filter="url(#{prefix}sh)" fill="url(#{prefix}g)"><path d="M{128 + e:.1f} {128 - e:.1f} A{R_MID} {R_MID} 0 1 0 '
            f'{128 + e:.1f} {128 + e:.1f}" fill="none" stroke="url(#{prefix}g)" stroke-width="36" stroke-linecap="round"/>'
            f'<path d="{spark}"/></g>')


def logo_svg(prefix: str) -> str:
    """The app window's logo (index.html): the monogram in the user's accent color, cropped to the tile."""
    return (f'<svg viewBox="10 10 236 236" aria-hidden="true">'
            + glyph_svg("color-mix(in srgb, var(--accent) 70%, #fff)", "color-mix(in srgb, var(--accent) 80%, #000)", prefix)
            + "</svg>")


def write_svg(path: Path) -> None:
    sq = squircle_path()
    path.write_text(f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
  <defs><linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#ececf2"/></linearGradient></defs>
  <path d="{sq}" fill="url(#bg)" stroke="#000" stroke-opacity=".1" stroke-width="2"/>
  {glyph_svg("#8E8DEE", "#4B4AB8")}
</svg>
""", encoding="utf-8")


def write_logos(html: Path) -> None:
    """Put the current logo into the app window's page (every <span class="logo">)."""
    import re
    text = html.read_text(encoding="utf-8")
    n = iter(range(1, 100))
    text = re.sub(r'(<span class="logo"[^>]*>)<svg.*?</svg>(</span>)', lambda m: m[1] + logo_svg(f"lg{next(n)}") + m[2], text)
    html.write_text(text, encoding="utf-8")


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


def write_ico(path: Path, sampler_for, sizes) -> dict:
    """sampler_for(n) gives the sampler for an n-pixel image (small sizes use the simple design)."""
    pngs = {n: render(n, sampler_for(n)) for n in sizes}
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
    pngs = write_ico(ROOT / "assets" / "icon.ico", lambda n: make_sampler("color", detail=n >= 48, sparkle=n >= 32),
                     [256, 64, 48, 32, 24, 16])
    (UI / "icon.png").write_bytes(pngs[256])
    write_svg(UI / "icon.svg")
    write_svg(ROOT / "assets" / "icon.svg")
    write_logos(UI / "index.html")
    tray = [32, 24, 20, 16]
    write_ico(UI / "tray_rec.ico", lambda n: make_sampler("color", tray=True, detail=False), tray)
    write_ico(UI / "tray_idle.ico", lambda n: make_sampler("idle", tray=True, detail=False), tray)
    write_ico(UI / "tray_paused.ico", lambda n: make_sampler("paused", tray=True, detail=False), tray)
    write_chime(UI / "saved.wav")
    print("wrote icons and chime")


if __name__ == "__main__":
    main()
