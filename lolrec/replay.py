"""Step 3: replay buffer -- keep the last N seconds on disk and cut clips on demand.

FFmpeg continuously writes short MPEG-TS segments into a ring of files
(seg000.ts, seg001.ts, ... wrapping around). To save a clip we pick the
segments covering the wanted window and join them with the concat demuxer
using stream copy, so saving is instant and doesn't re-encode.
"""

from __future__ import annotations

import math
import subprocess
import threading
import time
from pathlib import Path

from .ffmpeg import CaptureSettings, FFmpegProcess


class ReplayBuffer:
    def __init__(self, settings: CaptureSettings, work_dir: Path,
                 buffer_seconds: int = 60, segment_seconds: int = 2):
        self.settings = settings
        self.work_dir = work_dir
        self.buffer_seconds = buffer_seconds
        self.segment_seconds = segment_seconds
        self.process: FFmpegProcess | None = None
        self._lock = threading.Lock()

    def start(self) -> None:
        self.work_dir.mkdir(parents=True, exist_ok=True)
        for old in self.work_dir.glob("seg*.ts"):
            old.unlink(missing_ok=True)
        wrap = math.ceil(self.buffer_seconds / self.segment_seconds) + 2
        args = [self.settings.ffmpeg, "-hide_banner", "-y",
                *self.settings.input_args(),
                *self.settings.encode_args(keyframe_seconds=self.segment_seconds),
                "-f", "segment",
                "-segment_time", str(self.segment_seconds),
                "-segment_wrap", str(wrap),
                "-segment_format", "mpegts",
                "-reset_timestamps", "1",
                str(self.work_dir / "seg%03d.ts")]
        self.process = FFmpegProcess(args, self.work_dir / "ffmpeg.log")
        self.process.start()

    def stop(self) -> None:
        if self.process:
            self.process.stop()
            self.process = None

    @property
    def running(self) -> bool:
        return bool(self.process and self.process.running)

    def save_clip(self, out_path: Path, seconds: float) -> Path | None:
        """Save roughly the last `seconds` seconds to out_path (mp4)."""
        seconds = min(seconds, self.buffer_seconds)
        with self._lock:
            cutoff = time.time() - seconds - self.segment_seconds
            segments = sorted(
                (p for p in self.work_dir.glob("seg*.ts")
                 if p.stat().st_size > 0 and p.stat().st_mtime >= cutoff),
                key=lambda p: p.stat().st_mtime)
            if not segments:
                return None

            out_path.parent.mkdir(parents=True, exist_ok=True)
            list_file = self.work_dir / "concat.txt"
            list_file.write_text(
                "".join(f"file '{p.resolve().as_posix()}'\n" for p in segments),
                encoding="utf-8")
            args = [self.settings.ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
                    "-f", "concat", "-safe", "0", "-i", str(list_file),
                    "-c", "copy", "-movflags", "+faststart", str(out_path)]
            result = subprocess.run(args, capture_output=True, text=True)
            if result.returncode != 0:
                print(f"  ! clip failed: {result.stderr.strip()[-300:]}")
                return None
            return out_path


class ClipScheduler:
    """Waits `post_seconds` after a trigger before saving, so the clip shows
    what happened after the kill too. Kills that land while a clip is pending
    extend that clip instead of producing overlapping ones (multikills end up
    in a single clip)."""

    def __init__(self, buffer: ReplayBuffer, out_dir: Path,
                 pre_seconds: float = 15, post_seconds: float = 5):
        self.buffer = buffer
        self.out_dir = out_dir
        self.pre = pre_seconds
        self.post = post_seconds
        self._lock = threading.Lock()
        self._timer: threading.Timer | None = None
        self._first: float | None = None
        self._label = "clip"

    def trigger(self, label: str) -> None:
        with self._lock:
            now = time.time()
            if self._timer:
                self._timer.cancel()
            else:
                self._first = now
            self._label = label
            length = (now - self._first) + self.pre + self.post
            self._timer = threading.Timer(self.post, self._save, args=(length, label))
            self._timer.daemon = True
            self._timer.start()

    def _save(self, length: float, label: str) -> None:
        with self._lock:
            self._timer = None
            self._first = None
        name = time.strftime("%Y%m%d_%H%M%S") + f"_{label}.mp4"
        path = self.buffer.save_clip(self.out_dir / name, length)
        if path:
            print(f"  -> saved clip {path} ({length:.0f}s)")

    def flush(self) -> None:
        """Save a pending clip immediately (e.g. when the game ends)."""
        with self._lock:
            timer, self._timer = self._timer, None
            first, self._first = self._first, None
            label = self._label
        if timer:
            timer.cancel()
            self._save(time.time() - first + self.pre, label)
