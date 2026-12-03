"""Generate Cicora's built-in background tracks for highlight videos.

    python tools/make_music.py --ffmpeg <ffmpeg.exe>

Everything is synthesized here (no samples, no third-party music), so the
tracks are ours to ship under the project's MIT license. Each track is a
seamless loop; exports loop it for as long as the video runs.
"""

import argparse
import array
import math
import random
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "lolrec" / "music"
SR = 32000
TAU = 2 * math.pi
NOTE = {n: i for i, n in enumerate(["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"])}


def hz(name: str) -> float:
    """'A3' -> 220.0"""
    n, octave = name[:-1], int(name[-1])
    return 440.0 * 2 ** ((NOTE[n] + 12 * (octave + 1) - 69) / 12)


class Track:
    def __init__(self, bpm: float, bars: int):
        self.beat = 60 / bpm
        self.n = int(bars * 4 * self.beat * SR)
        self.l = array.array("f", bytes(4 * self.n))
        self.r = array.array("f", bytes(4 * self.n))

    def add(self, start_s: float, samples, gain: float = 1.0, pan: float = 0.0) -> None:
        """Mix mono samples in, wrapping around the end so the loop is seamless."""
        i0 = int(start_s * SR)
        gl, gr = gain * min(1, 1 - pan), gain * min(1, 1 + pan)
        n, L, R = self.n, self.l, self.r
        for k, v in enumerate(samples):
            j = (i0 + k) % n
            L[j] += v * gl
            R[j] += v * gr

    def at(self, bar: float, beat: float = 0) -> float:
        return (bar * 4 + beat) * self.beat


# -- instruments ---------------------------------------------------------------
def kick(punch=1.0, length=0.35):
    n = int(length * SR)
    out, ph = [], 0.0
    for i in range(n):
        t = i / SR
        f = 45 + 110 * math.exp(-t * 28) * punch
        ph += TAU * f / SR
        out.append(math.sin(ph) * math.exp(-t * 7) + (0.3 * math.exp(-t * 300) if i < 200 else 0))
    return out


def snare(length=0.22, tone=190, noise=0.8):
    rnd = random.Random(7)
    n = int(length * SR)
    return [(noise * (rnd.random() * 2 - 1) * math.exp(-i / SR * 18)
             + 0.5 * math.sin(TAU * tone * i / SR) * math.exp(-i / SR * 30)) for i in range(n)]


def clap(length=0.2):
    rnd = random.Random(3)
    n = int(length * SR)
    out = []
    for i in range(n):
        t = i / SR
        env = sum(math.exp(-(t - d) * 60) for d in (0, .011, .022) if t >= d)
        out.append((rnd.random() * 2 - 1) * env * 0.5)
    return _highpass(out, 0.7)


def hat(length=0.05, seed=1):
    rnd = random.Random(seed)
    n = int(length * SR)
    return _highpass([(rnd.random() * 2 - 1) * math.exp(-i / SR * 70) for i in range(n)], 0.92)


def _highpass(x, a):
    out, prev_x, prev_y = [], 0.0, 0.0
    for v in x:
        prev_y = a * (prev_y + v - prev_x)
        prev_x = v
        out.append(prev_y)
    return out


def _lowpass(x, a):
    out, y = [], 0.0
    for v in x:
        y += a * (v - y)
        out.append(y)
    return out


def saw_voice(f, length, detune=(-0.12, 0.0, 0.11), attack=0.02, release=0.15, cutoff=0.18, harmonics=14):
    """Detuned band-limited saws through a low-pass: pads and chords."""
    n = int(length * SR)
    hmax = max(1, min(harmonics, int(SR / 2 / (f * 1.02))))
    out = [0.0] * n
    for d in detune:
        ff = f * 2 ** (d / 12)
        w = TAU * ff / SR
        phase = random.random() * TAU
        for i in range(n):
            p = phase + w * i
            out[i] += sum(math.sin(h * p) / h for h in range(1, hmax + 1))
    k = 1 / len(detune)
    for i in range(n):
        t = i / SR
        env = min(1, t / attack) * min(1, (length - t) / release if length - t < release else 1)
        out[i] *= env * k * 0.5
    return _lowpass(out, cutoff)


def pluck(f, length=0.3, bright=0.35):
    n = int(length * SR)
    out = []
    for i in range(n):
        t = i / SR
        p = TAU * f * t
        out.append((math.sin(p) + 0.5 * math.sin(2 * p) * math.exp(-t * 20) + 0.25 * math.sin(3 * p) * math.exp(-t * 30))
                   * math.exp(-t * 9))
    return _lowpass(out, bright)


def bass(f, length, shape="saw", decay=3.0, glide_from=None):
    n = int(length * SR)
    out, ph = [], 0.0
    for i in range(n):
        t = i / SR
        ff = f if glide_from is None else f + (glide_from - f) * math.exp(-t * 18)
        ph += TAU * ff / SR
        if shape == "sine":
            v = math.sin(ph) + 0.15 * math.sin(2 * ph)
        else:
            v = sum(math.sin(h * ph) / h for h in range(1, 6))
        rel = min(1, (length - t) / 0.03)
        out.append(v * math.exp(-t * decay) * rel * min(1, t / 0.004))
    return out if shape == "sine" else _lowpass(out, 0.12)


def keys(f, length):
    """Soft electric-piano-ish tone for the chill track."""
    n = int(length * SR)
    out = []
    for i in range(n):
        t = i / SR
        p = TAU * f * t
        trem = 1 + 0.08 * math.sin(TAU * 4.5 * t)
        out.append((math.sin(p) + 0.3 * math.sin(2 * p) * math.exp(-t * 3) + 0.1 * math.sin(4 * p) * math.exp(-t * 8))
                   * math.exp(-t * 1.6) * trem * min(1, (length - t) / 0.08))
    return out


# -- tracks --------------------------------------------------------------------
def rise() -> Track:
    """128 BPM, bright and driving: four-on-the-floor, supersaw chords, plucked arpeggio."""
    tr = Track(128, 16)
    chords = [["A3", "C4", "E4"], ["F3", "A3", "C4"], ["C4", "E4", "G4"], ["G3", "B3", "D4"]]
    roots = ["A1", "F1", "C2", "G1"]
    k, c, h, oh = kick(), clap(), hat(), hat(0.18, 5)
    for bar in range(16):
        ch = chords[bar % 4]
        for b in range(4):
            tr.add(tr.at(bar, b), k, 0.9)
            tr.add(tr.at(bar, b + .5), oh if bar >= 8 else h, 0.09, 0.2)
            if b in (1, 3):
                tr.add(tr.at(bar, b), c, 0.3)
            # off-beat bass, ducked under the kick
            tr.add(tr.at(bar, b + .5), bass(hz(roots[bar % 4]), tr.beat * .45, decay=6), 0.45)
        for note in ch:
            tr.add(tr.at(bar, 0), saw_voice(hz(note), tr.beat * 4, cutoff=0.14 if bar < 8 else 0.25), 0.24,
                   random.uniform(-.4, .4))
        if bar >= 4:
            arp = [ch[0], ch[1], ch[2], ch[1]]
            for s in range(8):
                n = arp[s % 4]
                tr.add(tr.at(bar, s / 2), pluck(hz(n[:-1] + str(int(n[-1]) + 1)), 0.28), 0.3, 0.35 if s % 2 else -0.35)
    return tr


def glide() -> Track:
    """88 BPM, laid back: swung drums, warm keys, round bass."""
    tr = Track(88, 8)
    chords = [["D3", "F3", "A3", "C4"], ["G3", "B3", "D4", "F4"], ["C3", "E3", "G3", "B3"], ["A2", "C3", "E3", "G3"]]
    roots = ["D2", "G1", "C2", "A1"]
    k, s = kick(0.6, 0.3), snare(0.18, 170, 0.5)
    swing = 0.08
    for bar in range(8):
        ch = chords[bar % 4]
        tr.add(tr.at(bar, 0), k, 0.75)
        tr.add(tr.at(bar, 2.5 + swing), k, 0.55)
        tr.add(tr.at(bar, 1), s, 0.22)
        tr.add(tr.at(bar, 3), s, 0.22)
        for e in range(8):
            tr.add(tr.at(bar, e / 2 + (swing if e % 2 else 0)), hat(0.04, e), 0.05 if e % 2 else 0.08, 0.25)
        for i, note in enumerate(ch):
            tr.add(tr.at(bar, 0) + i * 0.012, keys(hz(note), tr.beat * 3.8), 0.2, (i - 1.5) * 0.25)
        tr.add(tr.at(bar, 0), bass(hz(roots[bar % 4]), tr.beat * 1.8, "sine", decay=0.9), 0.4)
        tr.add(tr.at(bar, 2.5 + swing), bass(hz(roots[bar % 4]), tr.beat * 1.2, "sine", decay=1.2), 0.32)
    return tr


def clutch() -> Track:
    """140 BPM half-time, dark and heavy: sliding 808, rolling hats, minor pad."""
    tr = Track(140, 16)
    pad = [["C3", "D#3", "G3"], ["G#2", "C3", "D#3"], ["F2", "G#2", "C3"], ["G2", "B2", "D3"]]
    roots = ["C1", "G#0", "F1", "G1"]
    k, s = kick(1.2, 0.3), snare(0.25, 200, 0.9)
    for bar in range(16):
        r = roots[bar % 4]
        tr.add(tr.at(bar, 0), k, 0.9)
        tr.add(tr.at(bar, 2.75), k, 0.7)
        tr.add(tr.at(bar, 2), s, 0.32)
        tr.add(tr.at(bar, 0), bass(hz(r), tr.beat * 2.5, "sine", decay=0.7), 0.6)
        prev = roots[(bar - 1) % 4]
        tr.add(tr.at(bar, 2.75), bass(hz(r), tr.beat * 1.2, "sine", decay=1.0, glide_from=hz(prev)), 0.5)
        steps = 16 if bar % 4 != 3 else 12
        for st in range(steps):
            tr.add(tr.at(bar, st / 4), hat(0.035, st), 0.06 if st % 2 == 0 else 0.035, 0.3)
        if bar % 4 == 3:  # hat roll into the next phrase
            for st in range(8):
                tr.add(tr.at(bar, 3 + st / 8), hat(0.025, st + 20), 0.03 + st * 0.006, -0.3)
        for note in pad[bar % 4]:
            tr.add(tr.at(bar, 0), saw_voice(hz(note), tr.beat * 4, attack=0.4, release=0.5, cutoff=0.1), 0.24,
                   random.uniform(-.5, .5))
        if bar >= 8 and bar % 2 == 0:  # bell motif
            for i, n in enumerate(["G4", "D#4", "C4", "D#4"]):
                tr.add(tr.at(bar, i), pluck(hz(n), 0.6, 0.5), 0.22, 0.4 if i % 2 else -0.4)
    return tr


TRACKS = {"rise": ("Rise", rise), "glide": ("Glide", glide), "clutch": ("Clutch", clutch)}


def render(ff: str, key: str, make) -> Path:
    random.seed(key)
    tr = make()
    peak = max(max(map(abs, tr.l)), max(map(abs, tr.r))) or 1
    inter = array.array("f", bytes(8 * tr.n))
    inter[0::2], inter[1::2] = tr.l, tr.r
    for i in range(len(inter)):
        inter[i] /= peak
    OUT.mkdir(parents=True, exist_ok=True)
    out = OUT / f"{key}.m4a"
    # a little room and glue, then mastered to a steady loudness
    subprocess.run([ff, "-hide_banner", "-loglevel", "error", "-y", "-f", "f32le", "-ar", str(SR), "-ac", "2",
                    "-i", "-", "-af", "aresample=48000,aecho=0.8:0.5:60|97:0.18|0.12,"
                    "acompressor=threshold=-14dB:ratio=3:attack=10:release=120,loudnorm=I=-15:TP=-1.5:LRA=9,aresample=48000",
                    "-c:a", "aac", "-b:a", "160k", str(out)], input=inter.tobytes(), check=True)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ffmpeg", required=True)
    args = ap.parse_args()
    for key, (_, make) in TRACKS.items():
        print("rendered", render(args.ffmpeg, key, make))


if __name__ == "__main__":
    main()
