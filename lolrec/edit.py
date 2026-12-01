"""Clip editing and share-ready exports (hardware-encoded when available)."""

from __future__ import annotations

import logging
from pathlib import Path

from .ffmpeg import CaptureConfig, run_quiet

log = logging.getLogger(__name__)

DISCORD_LIMIT_MB = 10  # Discord's free upload limit


def _bitrate_args(encoder: str, kbps: int) -> list[str]:
    b, buf = f"{kbps}k", f"{kbps * 2}k"
    if encoder == "h264_amf":
        return ["-c:v", "h264_amf", "-usage", "transcoding", "-quality", "quality",
                "-rc", "vbr_peak", "-b:v", b, "-maxrate", b, "-bufsize", buf]
    if encoder == "h264_nvenc":
        return ["-c:v", "h264_nvenc", "-preset", "p5", "-rc", "vbr", "-b:v", b, "-maxrate", b,
                "-bufsize", buf]
    if encoder == "h264_qsv":
        return ["-c:v", "h264_qsv", "-b:v", b, "-maxrate", b, "-bufsize", buf]
    return ["-c:v", "libx264", "-preset", "medium", "-b:v", b, "-maxrate", b, "-bufsize", buf,
            "-pix_fmt", "yuv420p"]


def _run(args: list[str], out: Path) -> bool:
    tmp = out.with_suffix(".part.mp4")
    r = run_quiet([*args[:-1], str(tmp)], timeout=900)
    if r.returncode != 0 or not tmp.exists():
        log.error("ffmpeg failed: %s", r.stderr.strip()[-500:])
        tmp.unlink(missing_ok=True)
        return False
    tmp.replace(out)
    return True


def trim(cfg: CaptureConfig, src: Path, out: Path, start: float, end: float) -> bool:
    """Frame-accurate cut (re-encoded on the GPU, so it takes a moment)."""
    return _run([cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
                 "-ss", f"{start:.3f}", "-i", str(src), "-t", f"{max(0.1, end - start):.3f}",
                 *cfg.video_encode(), "-c:a", "aac", "-b:a", "160k",
                 "-movflags", "+faststart", str(out)], out)


def export_discord(cfg: CaptureConfig, src: Path, out: Path, duration: float,
                   limit_mb: float = DISCORD_LIMIT_MB) -> bool:
    """Re-encode to fit under Discord's upload limit, lowering resolution if needed."""
    audio_kbps = 96
    for factor in (0.92, 0.8, 0.65):
        total_kbps = limit_mb * 8 * 1000 * factor / max(duration, 1)
        video_kbps = max(250, int(total_kbps - audio_kbps))
        height = 1080 if video_kbps >= 3500 else 720 if video_kbps >= 1500 else 480
        ok = _run([cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-i", str(src),
                   "-vf", f"scale=-2:'min({height},ih)'", *_bitrate_args(cfg.encoder, video_kbps),
                   "-c:a", "aac", "-b:a", f"{audio_kbps}k", "-movflags", "+faststart", str(out)], out)
        if not ok:
            return False
        if out.stat().st_size <= limit_mb * 1000 * 1000:
            return True
        log.info("discord export %.1f MB too big, retrying smaller", out.stat().st_size / 1e6)
    return out.stat().st_size <= limit_mb * 1000 * 1000


def export_vertical(cfg: CaptureConfig, src: Path, out: Path) -> bool:
    """9:16 vertical video (1080x1920) cropped from the center, for TikTok/Shorts/Reels."""
    return _run([cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-i", str(src),
                 "-vf", "crop='min(iw,ih*9/16)':ih:(iw-min(iw\\,ih*9/16))/2:0,scale=1080:1920",
                 *_bitrate_args(cfg.encoder, 8000), "-c:a", "aac", "-b:a", "160k",
                 "-movflags", "+faststart", str(out)], out)
