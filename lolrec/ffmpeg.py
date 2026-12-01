"""Step 2: capture the screen with FFmpeg.

Uses gdigrab (built into Windows FFmpeg builds). Run League in *Borderless*
or *Windowed* mode: exclusive fullscreen usually captures as a black frame.
"""

from __future__ import annotations

import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path


@dataclass
class CaptureSettings:
    fps: int = 30
    # "desktop" captures the whole primary screen; a window can be captured
    # with "title=League of Legends (TM) Client".
    source: str = "desktop"
    encoder: str = "libx264"  # or h264_nvenc (NVIDIA), h264_amf (AMD), h264_qsv (Intel)
    quality: int = 23  # CRF/CQ: lower = better quality, bigger files
    audio_device: str | None = None  # DirectShow device name, e.g. "Stereo Mix (Realtek(R) Audio)"
    ffmpeg: str = "ffmpeg"

    def input_args(self) -> list[str]:
        args = ["-f", "gdigrab", "-framerate", str(self.fps), "-draw_mouse", "1",
                "-i", self.source]
        if self.audio_device:
            args += ["-f", "dshow", "-i", f"audio={self.audio_device}"]
        return args

    def encode_args(self, keyframe_seconds: float = 2.0) -> list[str]:
        gop = str(max(1, round(self.fps * keyframe_seconds)))
        if self.encoder == "libx264":
            video = ["-c:v", "libx264", "-preset", "veryfast", "-crf", str(self.quality)]
        elif self.encoder == "h264_nvenc":
            video = ["-c:v", "h264_nvenc", "-preset", "p4", "-cq", str(self.quality)]
        elif self.encoder == "h264_qsv":
            video = ["-c:v", "h264_qsv", "-global_quality", str(self.quality)]
        else:
            video = ["-c:v", self.encoder]
        # Fixed keyframe interval so segments/clips can be cut without re-encoding.
        video += ["-pix_fmt", "yuv420p", "-g", gop, "-keyint_min", gop,
                  "-force_key_frames", f"expr:gte(t,n_forced*{keyframe_seconds})"]
        audio = ["-c:a", "aac", "-b:a", "160k"] if self.audio_device else []
        return video + audio


def require_ffmpeg(binary: str = "ffmpeg") -> str:
    path = shutil.which(binary)
    if not path:
        raise SystemExit(
            f"'{binary}' not found. Install FFmpeg (e.g. `winget install Gyan.FFmpeg`) "
            "and restart your terminal, or pass --ffmpeg C:\\path\\to\\ffmpeg.exe")
    return path


class FFmpegProcess:
    """A long-running ffmpeg process that can be stopped cleanly."""

    def __init__(self, args: list[str], log_path: Path | None = None):
        self.args = args
        self.log_path = log_path
        self.proc: subprocess.Popen | None = None
        self._log = None

    def start(self) -> None:
        if self.log_path:
            self.log_path.parent.mkdir(parents=True, exist_ok=True)
            self._log = open(self.log_path, "w", encoding="utf-8", errors="replace")
        self.proc = subprocess.Popen(
            self.args, stdin=subprocess.PIPE,
            stdout=subprocess.DEVNULL, stderr=self._log or subprocess.DEVNULL)

    @property
    def running(self) -> bool:
        return self.proc is not None and self.proc.poll() is None

    def stop(self, timeout: float = 10.0) -> None:
        if not self.proc:
            return
        if self.proc.poll() is None:
            try:
                # 'q' asks ffmpeg to finish writing and close the file properly.
                self.proc.stdin.write(b"q")
                self.proc.stdin.flush()
                self.proc.wait(timeout=timeout)
            except (OSError, subprocess.TimeoutExpired):
                self.proc.kill()
                self.proc.wait()
        if self._log:
            self._log.close()
            self._log = None
        self.proc = None


class GameRecorder:
    """Records the whole match to a single file."""

    def __init__(self, settings: CaptureSettings, out_dir: Path):
        self.settings = settings
        self.out_dir = out_dir
        self.process: FFmpegProcess | None = None
        self.current_file: Path | None = None

    def start(self, name: str) -> Path:
        self.out_dir.mkdir(parents=True, exist_ok=True)
        # MKV survives crashes/kills; remux to MP4 later if needed.
        self.current_file = self.out_dir / f"{name}.mkv"
        args = [self.settings.ffmpeg, "-hide_banner", "-y",
                *self.settings.input_args(), *self.settings.encode_args(),
                str(self.current_file)]
        self.process = FFmpegProcess(args, self.out_dir / f"{name}.ffmpeg.log")
        self.process.start()
        return self.current_file

    def stop(self) -> Path | None:
        if self.process:
            self.process.stop()
            self.process = None
        return self.current_file
