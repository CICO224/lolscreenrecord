"""Replay buffer, clip saving, full-game assembly and the clip library.

FFmpeg writes short MPEG-TS segments. In clip-only mode they form a ring
(oldest overwritten), so disk use stays tiny. When full-game recording is on,
segments are kept and joined into one file when the game ends -- one encoder
serves both features. Clips are cut with stream copy: instant, no re-encode.
"""

from __future__ import annotations

import json
import logging
import math
import threading
import time
from pathlib import Path

from .audio import LoopbackStream
from .ffmpeg import CaptureConfig, FFmpegProcess, run_quiet

log = logging.getLogger(__name__)


class CaptureSession:
    def __init__(self, cfg: CaptureConfig, work_dir: Path, ring_seconds: int | None,
                 game_audio: bool = True, microphone: str | None = None):
        self.cfg = cfg
        self.work_dir = work_dir
        self.ring_seconds = ring_seconds  # None = keep everything (full game)
        self.game_audio = game_audio
        self.microphone = microphone
        self.process: FFmpegProcess | None = None
        self.loopback: LoopbackStream | None = None
        self.started_at: float | None = None
        self.audio_note: str | None = None
        self.mode = "clips"
        self._lock = threading.Lock()

    @property
    def seg_seconds(self) -> int:
        return self.cfg.keyframe_seconds

    def start(self) -> None:
        self.work_dir.mkdir(parents=True, exist_ok=True)
        for old in self.work_dir.glob("seg*.ts"):
            old.unlink(missing_ok=True)

        inputs = self.cfg.video_input()
        audio_inputs = 0
        self.audio_note = None
        if self.game_audio:
            try:
                self.loopback = LoopbackStream()
                self.loopback.open()
                inputs += self.loopback.ffmpeg_input_args()
                audio_inputs += 1
            except (RuntimeError, OSError) as exc:
                self.loopback = None
                self.audio_note = str(exc)
                log.warning("%s", exc)
        if self.microphone:
            inputs += ["-f", "dshow", "-audio_buffer_size", "50", "-i", f"audio={self.microphone}"]
            audio_inputs += 1

        maps = ["-map", "0:v"]
        if audio_inputs == 1:
            maps += ["-map", "1:a"]
        elif audio_inputs == 2:
            maps = ["-filter_complex",
                    "[1:a][2:a]amix=inputs=2:duration=first:dropout_transition=0:normalize=0[a]",
                    "-map", "0:v", "-map", "[a]"]
        audio_enc = ["-c:a", "aac", "-b:a", "160k"] if audio_inputs else []

        seg = ["-f", "segment", "-segment_time", str(self.seg_seconds),
               "-segment_format", "mpegts", "-reset_timestamps", "1"]
        if self.ring_seconds:
            seg += ["-segment_wrap", str(math.ceil(self.ring_seconds / self.seg_seconds) + 2)]

        args = [self.cfg.ffmpeg, "-hide_banner", "-loglevel", "warning", "-y",
                *inputs, *maps, *self.cfg.video_encode(), *audio_enc,
                *seg, str(self.work_dir / "seg%05d.ts")]
        log.info("ffmpeg: %s", " ".join(args))
        self.process = FFmpegProcess(args, self.work_dir / "ffmpeg.log")
        self.process.start()
        self.started_at = time.time()

    def stop(self) -> None:
        if self.process:
            self.process.stop()
            self.process = None
        if self.loopback:
            self.loopback.close()
            self.loopback = None
        self.started_at = None

    @property
    def running(self) -> bool:
        return bool(self.process and self.process.running)

    def last_error(self) -> str:
        try:
            lines = (self.work_dir / "ffmpeg.log").read_text(errors="replace").strip().splitlines()
            return lines[-1] if lines else ""
        except OSError:
            return ""

    def buffered_seconds(self) -> float:
        if not self.started_at:
            return 0.0
        elapsed = time.time() - self.started_at
        return min(elapsed, self.ring_seconds) if self.ring_seconds else elapsed

    def _segments(self, since: float | None = None) -> list[Path]:
        segs = []
        for p in self.work_dir.glob("seg*.ts"):
            try:
                st = p.stat()
            except OSError:
                continue
            if st.st_size and (since is None or st.st_mtime >= since):
                segs.append((st.st_mtime, p))
        return [p for _, p in sorted(segs)]

    def _concat(self, segments: list[Path], out: Path) -> bool:
        lst = self.work_dir / f"concat_{threading.get_ident()}.txt"
        lst.write_text("".join(f"file '{p.resolve().as_posix()}'\n" for p in segments), encoding="utf-8")
        tmp = out.with_suffix(".part.mp4")
        r = run_quiet([self.cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
                       "-f", "concat", "-safe", "0", "-i", str(lst),
                       "-c", "copy", "-movflags", "+faststart", str(tmp)], timeout=600)
        lst.unlink(missing_ok=True)
        if r.returncode != 0 or not tmp.exists():
            log.error("concat failed: %s", r.stderr.strip()[-400:])
            tmp.unlink(missing_ok=True)
            return False
        tmp.replace(out)
        return True

    def save_clip(self, out: Path, seconds: float) -> bool:
        with self._lock:
            segs = self._segments(since=time.time() - seconds - self.seg_seconds)
            return bool(segs) and self._concat(segs, out)

    def save_full(self, out: Path) -> bool:
        """Join every segment (call after stop())."""
        segs = self._segments()
        ok = bool(segs) and self._concat(segs, out)
        if ok:
            for p in segs:
                p.unlink(missing_ok=True)
        return ok


def make_thumbnail(ffmpeg: str, video: Path, thumb: Path, at: float) -> None:
    thumb.parent.mkdir(parents=True, exist_ok=True)
    run_quiet([ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-ss", f"{max(0, at):.2f}",
               "-i", str(video), "-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "5", str(thumb)],
              timeout=30)


def probe_duration(ffmpeg: str, video: Path) -> float:
    probe = Path(ffmpeg).with_name("ffprobe.exe")
    try:
        r = run_quiet([str(probe), "-v", "error", "-show_entries", "format=duration",
                       "-of", "csv=p=0", str(video)], timeout=15)
        return float(r.stdout.strip())
    except (ValueError, OSError):
        return 0.0


class Library:
    """Clips/games in the output folder plus a small JSON index of metadata."""

    def __init__(self, folder: Path):
        self.folder = folder
        self._lock = threading.Lock()
        self.version = 0

    @property
    def index_path(self) -> Path:
        return self.folder / ".library.json"

    @property
    def thumbs(self) -> Path:
        return self.folder / ".thumbs"

    def _load(self) -> dict:
        try:
            return json.loads(self.index_path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return {}

    def _save(self, data: dict) -> None:
        self.folder.mkdir(parents=True, exist_ok=True)
        tmp = self.index_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(data, indent=1), encoding="utf-8")
        tmp.replace(self.index_path)
        self.version += 1

    def add(self, file: Path, **meta) -> None:
        with self._lock:
            data = self._load()
            data[file.name] = {"created": time.time(), **meta}
            self._save(data)

    def items(self) -> list[dict]:
        with self._lock:
            data = self._load()
            out = []
            for p in self.folder.glob("*.mp4"):
                if p.name.endswith(".part.mp4"):
                    continue
                st = p.stat()
                m = data.get(p.name, {})
                out.append({
                    "id": p.name,
                    "title": m.get("title") or p.stem,
                    "kind": m.get("kind", "clip"),
                    "champion": m.get("champion"),
                    "duration": m.get("duration", 0),
                    "created": m.get("created", st.st_mtime),
                    "size": st.st_size,
                    "thumb": (self.thumbs / f"{p.stem}.jpg").exists(),
                })
            out.sort(key=lambda x: x["created"], reverse=True)
            return out

    def path(self, name: str) -> Path | None:
        p = (self.folder / Path(name).name)
        return p if p.exists() and p.parent == self.folder else None

    def delete(self, name: str) -> None:
        with self._lock:
            p = self.folder / Path(name).name
            p.unlink(missing_ok=True)
            (self.thumbs / f"{p.stem}.jpg").unlink(missing_ok=True)
            data = self._load()
            data.pop(p.name, None)
            self._save(data)

    def rename(self, name: str, title: str) -> None:
        with self._lock:
            data = self._load()
            data.setdefault(Path(name).name, {})["title"] = title.strip()[:120]
            self._save(data)

    def enforce_limit(self, max_bytes: int) -> None:
        """Delete the oldest videos until the folder fits in max_bytes."""
        if max_bytes <= 0:
            return
        files = sorted(self.folder.glob("*.mp4"), key=lambda p: p.stat().st_mtime)
        total = sum(p.stat().st_size for p in files)
        while files and total > max_bytes:
            victim = files.pop(0)
            total -= victim.stat().st_size
            log.info("storage limit: deleting %s", victim.name)
            self.delete(victim.name)


STREAK = {2: "Double kill", 3: "Triple kill", 4: "Quadra kill", 5: "Penta kill"}


class ClipScheduler:
    """Saves a clip `post` seconds after a trigger. Triggers while a clip is
    pending extend it, so a multikill becomes one clip titled by its best
    moment ("Triple kill")."""

    def __init__(self, save_fn, pre: float, post: float, max_seconds: float):
        self.save_fn = save_fn  # save_fn(seconds: float, meta: dict)
        self.pre, self.post, self.max_seconds = pre, post, max_seconds
        self._lock = threading.Lock()
        self._timer: threading.Timer | None = None
        self._first = 0.0
        self._meta: dict = {}

    def trigger(self, kind: str, victim: str | None = None, streak: int = 0) -> None:
        with self._lock:
            now = time.time()
            if self._timer:
                self._timer.cancel()
            else:
                self._first = now
                self._meta = {"kills": 0, "assists": 0, "deaths": 0, "streak": 0, "victims": []}
            m = self._meta
            if kind in ("kill", "assist", "death"):
                m[kind + "s"] += 1
            if victim and kind == "kill":
                m["victims"].append(victim)
            m["streak"] = max(m["streak"], streak)
            length = min((now - self._first) + self.pre + self.post, self.max_seconds)
            self._timer = threading.Timer(self.post, self._fire, args=(length,))
            self._timer.daemon = True
            self._timer.start()

    @staticmethod
    def title_for(m: dict) -> tuple[str, str]:
        if m["streak"] >= 2:
            return STREAK.get(m["streak"], f"{m['streak']}x kill"), "kill"
        if m["kills"] >= 2:
            return f"{m['kills']} kills", "kill"
        if m["kills"]:
            return "Kill", "kill"
        if m["assists"]:
            return ("Assist" if m["assists"] == 1 else f"{m['assists']} assists"), "assist"
        return "Death", "death"

    def _fire(self, length: float) -> None:
        with self._lock:
            self._timer = None
            meta = self._meta
        self.save_fn(length, meta)

    def flush(self) -> None:
        with self._lock:
            timer, self._timer = self._timer, None
            meta, first = self._meta, self._first
        if timer:
            timer.cancel()
            self.save_fn(min(time.time() - first + self.pre, self.max_seconds), meta)
