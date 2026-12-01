"""Clip editing and share-ready exports (hardware-encoded when available)."""

from __future__ import annotations

import logging
import re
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


def export_vertical(cfg: CaptureConfig, src: Path, out: Path, focus: float = 0.5) -> bool:
    """9:16 vertical video (1080x1920) for TikTok/Shorts/Reels. `focus` is the
    horizontal center of the crop as a fraction of the width (0.5 = middle)."""
    focus = min(1.0, max(0.0, focus))
    cw = "min(iw\\,ih*9/16)"
    x = f"max(0\\,min(iw-{cw}\\,iw*{focus:.4f}-{cw}/2))"
    return _run([cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-i", str(src),
                 "-vf", f"crop={cw}:ih:{x}:0,scale=1080:1920",
                 *_bitrate_args(cfg.encoder, 8000), "-c:a", "aac", "-b:a", "160k",
                 "-movflags", "+faststart", str(out)], out)


def probe(ffmpeg: str, src: Path) -> dict:
    """{'w', 'h', 'audio', 'duration'} from ffmpeg's banner."""
    err = run_quiet([ffmpeg, "-hide_banner", "-i", str(src)], timeout=15).stderr
    info = {"w": 1920, "h": 1080, "audio": "Audio:" in err, "duration": 0.0}
    m = re.search(r"Video:.*?, (\d{3,5})x(\d{3,5})", err)
    if m:
        info["w"], info["h"] = int(m[1]), int(m[2])
    m = re.search(r"Duration: (\d+):(\d+):(\d+(?:\.\d+)?)", err)
    if m:
        info["duration"] = int(m[1]) * 3600 + int(m[2]) * 60 + float(m[3])
    return info


def _filter_path(p: Path) -> str:
    """Escape a Windows path for use inside an FFmpeg filter option."""
    return str(p).replace("\\", "/").replace(":", "\\:").replace("'", "\\'")


FONT_BOLD = Path(r"C:\Windows\Fonts\segoeuib.ttf")
FONT = Path(r"C:\Windows\Fonts\segoeui.ttf")


def build_reel(cfg: CaptureConfig, clips: list, out: Path, work: Path,
               intro: tuple[str, str] | None = None) -> bool:
    """Join clips (in the given order) into one video, optionally starting with
    a 2.5 s title card. Re-encoded so clips of different sizes join cleanly.
    Each item is a Path, or (path, start, duration) to cut a range out of a long
    video (fast-seeked, so ranges late in a full game cost nothing extra)."""
    if not clips:
        return False
    work.mkdir(parents=True, exist_ok=True)
    clips = [c if isinstance(c, tuple) else (c, None, None) for c in clips]
    probes: dict = {}

    def info_of(path):
        if path not in probes:
            probes[path] = probe(cfg.ffmpeg, path)
        return probes[path]

    first = info_of(clips[0][0])
    w, h = first["w"] - first["w"] % 2, first["h"] - first["h"] % 2
    fps = cfg.fps
    args = [cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y"]
    chains, labels, n = [], [], 0

    if intro:
        title, sub = intro
        (work / "title.txt").write_text(title, encoding="utf-8")
        (work / "sub.txt").write_text(sub, encoding="utf-8")
        args += ["-f", "lavfi", "-i", f"color=c=0x0C0A15:s={w}x{h}:r={fps}:d=2.5",
                 "-f", "lavfi", "-t", "2.5", "-i", "anullsrc=r=48000:cl=stereo"]
        bar_w, bar_y = w // 5, h // 2 + h // 12
        chains.append(
            f"[0:v]drawtext=fontfile='{_filter_path(FONT_BOLD)}':textfile='{_filter_path(work / 'title.txt')}'"
            f":fontcolor=white:fontsize={h // 11}:x=(w-tw)/2:y=(h/2)-th-{h // 40},"
            f"drawbox=x={(w - bar_w) // 2}:y={bar_y - h // 30}:w={bar_w}:h={max(4, h // 180)}:color=0xEC4899:t=fill,"
            f"drawtext=fontfile='{_filter_path(FONT)}':textfile='{_filter_path(work / 'sub.txt')}'"
            f":fontcolor=0xC7C7CC:fontsize={h // 26}:x=(w-tw)/2:y={bar_y},"
            f"fade=t=in:st=0:d=0.4,fade=t=out:st=2.0:d=0.5,format=yuv420p,setsar=1[v{n}]")
        chains.append(f"[1:a]anull[a{n}]")
        labels.append(f"[v{n}][a{n}]")
        n += 1

    base = 2 if intro else 0
    for i, (clip, start, length) in enumerate(clips):
        info = info_of(clip)
        idx = base + i
        if start is not None:
            args += ["-ss", f"{start:.3f}", "-t", f"{length:.3f}"]
        args += ["-i", str(clip)]
        chains.append(f"[{idx}:v]scale={w}:{h}:force_original_aspect_ratio=decrease,"
                      f"pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps},format=yuv420p[v{n}]")
        if info["audio"]:
            chains.append(f"[{idx}:a]aresample=48000,aformat=channel_layouts=stereo[a{n}]")
        else:
            chains.append(f"anullsrc=r=48000:cl=stereo,atrim=0:{(length or info['duration']):.3f}[a{n}]")
        labels.append(f"[v{n}][a{n}]")
        n += 1

    graph = ";".join(chains) + ";" + "".join(labels) + f"concat=n={n}:v=1:a=1[v][a]"
    (work / "reel_graph.txt").write_text(graph, encoding="utf-8")
    return _run([*args, "-/filter_complex", str(work / "reel_graph.txt"),
                 "-map", "[v]", "-map", "[a]", *cfg.video_encode(), "-c:a", "aac", "-b:a", "160k",
                 "-movflags", "+faststart", str(out)], out)
