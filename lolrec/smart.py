"""How the Smart clipper builds a highlight video: tighter cuts from the game's loudness, a length
target, beat sync to the song's drops, and a small local "what you like" profile.

Everything here runs on this PC with FFmpeg and plain Python, no models: a loudness curve costs one
quick FFmpeg pass per highlight, a song's waveform about 2 MB of memory.
"""

from __future__ import annotations

import json
import logging
import math
import re
import statistics
import threading
from dataclasses import dataclass, field
from pathlib import Path

from .ffmpeg import run_quiet

log = logging.getLogger(__name__)

STEP = 0.1  # seconds per loudness sample


@dataclass
class Part:
    """One highlight in the video: `length` seconds of `path` from `start` (None = whole file)."""
    path: Path
    start: float
    length: float
    key: float                 # the play's key second, from the part's start
    score: float = 0.0
    kind: str = "kill"
    kinds: list = field(default_factory=list)
    manual: bool = False       # a clip you saved yourself: always in, never trimmed into nothing
    at: float = 0.0            # when it happened (wall clock), for game order
    room_before: float = 0.0   # extra footage available before `start` (for beat sync)
    room_after: float = 0.0    # and after the end

    def tuple(self) -> tuple:
        return (self.path, self.start, self.length)


# -- 2. tighter cuts -------------------------------------------------------------------------------
def loudness_curve(ffmpeg: str, path: Path, start: float, length: float) -> list[float]:
    """RMS loudness (dB) of the game sound every 0.1 s over [start, start + length]."""
    args = [ffmpeg, "-hide_banner", "-nostats", "-loglevel", "error"]
    if start:
        args += ["-ss", f"{max(0.0, start):.3f}"]
    args += ["-t", f"{length:.3f}", "-i", str(path), "-vn", "-ac", "1", "-af",
             "aresample=8000,asetnsamples=n=800:p=0,astats=metadata=1:reset=1,"
             "ametadata=print:key=lavfi.astats.Overall.RMS_level:file=-", "-f", "null", "-"]
    try:
        out = run_quiet(args, timeout=60).stdout
    except Exception:  # noqa: BLE001
        return []
    vals = []
    for m in re.finditer(r"RMS_level=(-?[\d.]+|-inf)", out or ""):
        vals.append(-90.0 if m[1] == "-inf" else max(-90.0, float(m[1])))
    return vals


def tighten(curve: list[float], key: float, length: float, before: float = 4.0, after: float = 2.0,
            min_len: float = 8.0) -> tuple[float, float]:
    """Where the action is: the louder-than-usual stretch around the key second (quiet gaps of up to 5 s
    inside it are fine: a fight has lulls), with a lead-in and a tail. Gentle on purpose: it removes at
    most half of the build-up, always keeps 6 s before and 3 s after the key second, and never makes a
    play shorter than `min_len`. Returns (start, end) inside [0, length]."""
    if len(curve) < 20:
        return 0.0, length
    floor = statistics.median(curve)
    loud = [v > floor + 3.0 for v in curve]
    k = min(len(curve) - 1, max(0, int(key / STEP)))
    gap = int(5.0 / STEP)

    def reach(step: int) -> int:
        edge, quiet, i = k, 0, k
        while 0 < i < len(curve) - 1 if step < 0 else i < len(curve) - 1:
            i += step
            quiet = 0 if loud[i] else quiet + 1
            if quiet > gap:
                break
            if loud[i]:
                edge = i
        return edge

    lo, hi = reach(-1), reach(+1)
    a = max(0.0, min(lo * STEP - before, key - 6.0, key * 0.5))
    b = min(length, max((hi + 1) * STEP + after, key + 3.0))
    if b - a < min_len:  # too short: grow around the key second
        grow = (min_len - (b - a)) / 2
        a, b = max(0.0, a - grow), min(length, b + grow)
        if b - a < min_len:
            a, b = (0.0, min(length, min_len)) if a == 0 else (max(0.0, length - min_len), length)
    return round(a, 2), round(b, 2)


def tighten_parts(ffmpeg: str, parts: list[Part]) -> list[Part]:
    for p in parts:
        if p.manual:
            continue  # your own clip: what you asked for
        curve = loudness_curve(ffmpeg, p.path, p.start, p.length)
        a, b = tighten(curve, p.key, p.length)
        if b - a < p.length - 0.3:
            p.room_before += a
            p.room_after += p.length - b
            p.start, p.length, p.key = p.start + a, b - a, p.key - a
    return parts


# -- 7. length target -------------------------------------------------------------------------------
def fit_length(parts: list[Part], target: float) -> list[Part]:
    """The best parts that fit in about `target` seconds (10% over is fine), your own clips first,
    then the highest scores; back in game order. 0 = no limit."""
    if not target or sum(p.length for p in parts) <= target * 1.1:
        return parts
    chosen, total = [], 0.0
    for p in sorted(parts, key=lambda p: (not p.manual, -(p.score or 0))):
        if total + p.length <= target * 1.1 or not chosen:
            chosen.append(p)
            total += p.length
    return sorted(chosen, key=lambda p: p.at)


# -- 4. beat sync -------------------------------------------------------------------------------------
RATE = 50  # waveform samples per second


def song_peaks(ffmpeg: str, path: Path) -> tuple[list[float], float]:
    """The song's waveform as 50 peaks a second (normalised 0..1), and its length."""
    r = run_quiet([ffmpeg, "-hide_banner", "-loglevel", "error", "-i", str(path), "-vn", "-ac", "1",
                   "-ar", "2000", "-f", "s16le", "-"], timeout=60, binary=True)
    data = r.stdout or b""
    n = len(data) // 2
    if not n:
        return [], 0.0
    import array
    a = array.array("h")
    a.frombytes(data[:n * 2])
    step = 2000 // RATE
    peaks = [max(abs(x) for x in a[i:i + step]) for i in range(0, n, step)]
    top = max(peaks) or 1
    return [p / top for p in peaks], n / 2000


def song_drops(peaks: list[float], most: int = 40, gap: float = 1.5) -> list[float]:
    """Seconds where the song suddenly gets much louder (the beat or chorus coming in), strongest
    first, at least `gap` apart (the editor's ⚡ drops use the same rule)."""
    r, n = RATE, len(peaks)
    if n < 3 * r:
        return []
    acc = [0.0]
    for p in peaks:
        acc.append(acc[-1] + p * p)
    avg = lambda a, b: (acc[b] - acc[a]) / (b - a)  # noqa: E731
    cand = []
    for i in range(2 * r, n - r, 2):
        before, after = avg(i - 2 * r, i), avg(i, i + r)
        if after > 0.2:
            cand.append((i / r, after - before))
    cand.sort(key=lambda c: -c[1])
    picked: list[float] = []
    for t, sc in cand:
        if sc <= 0.02 or len(picked) >= most:
            break
        if all(abs(p - t) > gap for p in picked):
            picked.append(t)
    return picked


def beat_sync(parts: list[Part], drops: list[float], card: float) -> tuple[float, int]:
    """Cut the parts on the song's drops (the editor's ♪ Beat sync): every drop is tried as the one
    the first part starts on; the start that lands the most cuts on drops wins, preferring parts that
    already fit from one drop to the next. Then each part is trimmed (build-up first) or lengthened
    (after the play first, within the footage there is) to end on its drop. Changes the parts in
    place and returns (the drop the first part starts on, in song seconds; how many cuts are on a drop)."""
    drops = sorted(drops)
    if len(drops) < 2 or not parts:
        return 0.0, 0
    lims = []
    for p in parts:
        lo = max(3.0, min(p.length, (p.key + 2) - max(0.0, p.key - 3)))
        hi = p.length + min(12.0, p.room_after + min(p.room_before, 4.0))
        lims.append((lo, hi))
    best = None
    for d0 in drops:
        off = card - d0
        t, hits, cost, lens = card, 0, 0.0, []
        for p, (lo, hi) in zip(parts, lims):
            pick = None
            for d in drops:
                v = d + off - t
                if lo - 1e-6 <= v <= hi + 1e-6 and (pick is None or abs(v - p.length) < abs(pick - p.length)):
                    pick = v
            if pick is None:
                lens.append(p.length)
            else:
                hits += 1
                cost += abs(pick - p.length)
                lens.append(pick)
            t += lens[-1]
        score = hits * 10 - cost * .4
        if best is None or score > best[0]:
            best = (score, d0, lens, hits)
    _, d0, lens, hits = best
    if not hits:
        return 0.0, 0
    for p, new in zip(parts, lens):
        delta = new - p.length
        if abs(delta) < .02:
            continue
        if delta < 0:  # shorter: build-up first, then the end (never the play itself)
            cut = min(-delta, max(0.0, p.key - 3))
            p.start += cut
            p.key -= cut
            p.length = new
        else:  # longer: after the play first, then a little build-up
            add_after = min(delta, p.room_after)
            add_before = min(delta - add_after, p.room_before)
            p.room_after -= add_after
            p.room_before -= add_before
            p.start -= add_before
            p.key += add_before
            p.length += add_after + add_before
    return d0, hits


# -- 1. what you like ---------------------------------------------------------------------------------
KINDS = ("kill", "fight", "objective", "escape", "assist", "death")


class Taste:
    """What you keep, favorite, export and share (+) and what you delete or untick (-), per kind of
    play, kept in a small JSON file on this PC. Each kind's highlight scores are multiplied by
    0.6..1.6 from it, so the Smart clipper and the editor's pre-picks lean towards what you like."""

    def __init__(self, path: Path):
        self.path = path
        self._lock = threading.RLock()
        try:
            self.data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            self.data = {}

    def _save(self) -> None:
        try:
            self.path.parent.mkdir(parents=True, exist_ok=True)
            self.path.write_text(json.dumps(self.data), encoding="utf-8")
        except OSError:
            log.exception("taste")

    def note(self, kinds, weight: float) -> None:
        kinds = [k for k in (kinds if isinstance(kinds, (list, tuple, set)) else [kinds]) if k in KINDS]
        if not kinds:
            return
        with self._lock:
            for k in set(kinds):
                pos, neg = self.data.get(k, [0.0, 0.0])
                if weight > 0:
                    pos += weight
                else:
                    neg -= weight
                self.data[k] = [round(pos, 2), round(neg, 2)]
            self._save()

    def factor(self, kinds) -> float:
        """0.6..1.6: how much more (or less) you seem to like this kind of play than average."""
        kinds = [k for k in (kinds if isinstance(kinds, (list, tuple, set)) else [kinds]) if k in KINDS]
        if not kinds:
            return 1.0
        with self._lock:
            f = max(((self.data.get(k, [0, 0])[0] + 3) / (self.data.get(k, [0, 0])[1] + 3)) for k in kinds)
        return round(min(1.6, max(0.6, math.sqrt(f))), 2)

    def summary(self) -> dict:
        with self._lock:
            return {k: self.factor(k) for k in KINDS if k in self.data}

    def reset(self) -> None:
        with self._lock:
            self.data = {}
            self._save()
