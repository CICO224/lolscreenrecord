"""Clip editing and share-ready exports (hardware-encoded when available)."""

from __future__ import annotations

import logging
import math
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


def export_kbps(w: int, h: int, fps: int) -> int:
    """Bitrate for GPU-encoded exports: ~0.15 bits per pixel per frame (about 19 Mb/s for
    1080p60). GPU encoders need far more bits than x264 for the same picture."""
    return int(min(40000, max(2500, w * h * max(fps, 24) * 0.15 / 1000)))


def _export_args(cfg: CaptureConfig, w: int, h: int) -> list[str]:
    """Encoder settings for exported videos (highlights, reels, trims). Out of game the engine
    asks for x264: on busy League footage, x264 "medium" at CRF 20 measured SSIM 0.977
    against the recording at about a third of the old export size (a 955 MB, 3:18 highlight
    becomes ~350 MB), where AMF needed ~30 Mb/s for the same. In game, the GPU encoder
    is kept (so exporting never costs frames) with a bitrate target and peaks of 1.5x.
    (Recording keeps its own fast constant-quality settings in CaptureConfig.video_encode.)"""
    if cfg.encoder == "libx264":  # 6 threads: same quality, far fewer frame buffers than one per core
        return ["-c:v", "libx264", "-preset", "medium", "-crf", "20", "-pix_fmt", "yuv420p", "-threads", "4",
                "-x264-params", "rc-lookahead=20", "-g", str(max(cfg.fps, 24) * 2)]
    k = export_kbps(w, h, cfg.fps)
    b, peak, buf = f"{k}k", f"{int(k * 1.5)}k", f"{k * 2}k"
    if cfg.encoder == "h264_amf":
        v = ["-c:v", "h264_amf", "-usage", "transcoding", "-quality", "quality", "-rc", "vbr_peak",
             "-b:v", b, "-maxrate", peak, "-bufsize", buf]
    elif cfg.encoder == "h264_nvenc":
        v = ["-c:v", "h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "21", "-b:v", b, "-maxrate", peak,
             "-bufsize", buf]
    elif cfg.encoder == "h264_qsv":
        v = ["-c:v", "h264_qsv", "-preset", "medium", "-b:v", b, "-maxrate", peak, "-bufsize", buf]
    else:
        v = ["-c:v", cfg.encoder, "-b:v", b, "-maxrate", peak, "-bufsize", buf]
    return v + ["-g", str(max(cfg.fps, 24) * 2)]


def _run(args: list[str], out: Path) -> bool:
    tmp = out.with_suffix(".part.mp4")
    r = run_quiet([*args[:-1], str(tmp)], timeout=1800, low_priority=True)  # keep the PC responsive
    if r.returncode != 0 or not tmp.exists():
        log.error("ffmpeg failed: %s", r.stderr.strip()[-500:])
        tmp.unlink(missing_ok=True)
        return False
    tmp.replace(out)
    return True


def trim(cfg: CaptureConfig, src: Path, out: Path, start: float, end: float) -> bool:
    """Frame-accurate cut (re-encoded on the GPU, so it takes a moment)."""
    info = probe(cfg.ffmpeg, src)
    return _run([cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
                 "-ss", f"{start:.3f}", "-i", str(src), "-t", f"{max(0.1, end - start):.3f}",
                 *_export_args(cfg, info["w"], info["h"]), "-c:a", "aac", "-b:a", "160k",
                 "-movflags", "+faststart", str(out)], out)


MIN_DISCORD_VIDEO_KBPS = 100  # below this a video isn't worth watching; ask for a shorter clip


class TooLongForDiscord(Exception):
    """The video can't fit under the limit at a watchable quality."""

    def __init__(self, max_seconds: float):
        super().__init__(f"too long for Discord (max {max_seconds:.0f} s)")
        self.max_seconds = max_seconds


def discord_max_seconds(limit_mb: float = DISCORD_LIMIT_MB) -> float:
    return limit_mb * 8000 * 0.92 / (MIN_DISCORD_VIDEO_KBPS + 48)


def export_discord(cfg: CaptureConfig, src: Path, out: Path, duration: float,
                   limit_mb: float = DISCORD_LIMIT_MB) -> bool:
    """Re-encode to fit under Discord's upload limit. Small targets use x264, which hits a
    bitrate closely (GPU encoders overshoot a lot when starved), and every retry aims by
    the last try's real size, so each one is smaller. Raises TooLongForDiscord when even
    a small, low-bitrate copy wouldn't fit."""
    limit = limit_mb * 1000 * 1000
    duration = max(float(duration or 0), 1.0)
    total_kbps = limit * 8 / 1000 * 0.92 / duration
    audio_kbps = 96 if total_kbps >= 600 else 64 if total_kbps >= 250 else 48
    video_kbps = total_kbps - audio_kbps
    if video_kbps < MIN_DISCORD_VIDEO_KBPS:
        raise TooLongForDiscord(discord_max_seconds(limit_mb))
    for _ in range(4):
        roomy = video_kbps >= 2500
        height = 1080 if video_kbps >= 3500 else 720 if video_kbps >= 1500 else 480 if video_kbps >= 500 else 360
        vf = f"scale=-2:'min({height},ih)'" + ("" if roomy else ",fps=30")
        ok = _run([cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-i", str(src), "-vf", vf,
                   *_bitrate_args(cfg.encoder if roomy else "libx264", int(video_kbps)),
                   "-c:a", "aac", "-b:a", f"{audio_kbps}k", "-movflags", "+faststart", str(out)], out)
        if not ok:
            return False
        size = out.stat().st_size
        if size <= limit:
            return True
        # aim the next try by how far this one overshot (audio size is predictable; video isn't)
        audio_bytes = audio_kbps * 1000 / 8 * duration
        video_kbps *= max(0.1, (limit * 0.94 - audio_bytes) / max(1.0, size - audio_bytes))
        log.info("discord export %.1f MB too big, retrying at %d kb/s", size / 1e6, video_kbps)
        if video_kbps < MIN_DISCORD_VIDEO_KBPS:
            break
    out.unlink(missing_ok=True)  # never leave an oversized "Discord" copy behind
    raise TooLongForDiscord(discord_max_seconds(limit_mb))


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


CARD_SECONDS = 3.0
TIER_COLORS = {"IRON": "0xA19D94", "BRONZE": "0xCD8B5A", "SILVER": "0xC3CCD6", "GOLD": "0xF0C04A",
               "PLATINUM": "0x4FD1C5", "EMERALD": "0x3DDC84", "DIAMOND": "0x7CB2FF", "MASTER": "0xC77DFF",
               "GRANDMASTER": "0xFF6B6B", "CHALLENGER": "0xFFE07A"}


def _title_card(intro: dict, w: int, h: int, fps: int, work: Path) -> tuple[list, str]:
    """Inputs and filter chain for the intro: the champion's splash art with a slow
    push-in, darkened toward the bottom-left, with the result, the champion's name
    in large type, an accent bar and the KDA / date line."""
    d = CARD_SECONDS
    texts = {"result": intro.get("result", "").upper(), "name": intro.get("name", ""), "sub": intro.get("sub", ""),
             "mode": intro.get("mode", "").upper(), "rank": intro.get("rank", "")}
    for k, v in texts.items():
        (work / f"card_{k}.txt").write_text(v, encoding="utf-8")
    tf = lambda k: _filter_path(work / f"card_{k}.txt")
    art = intro.get("art")
    if art and Path(art).exists():
        inputs = ["-loop", "1", "-framerate", str(fps), "-t", f"{d}", "-i", str(art)]
        frames = int(d * fps)
        bg = (f"[0:v]scale={w * 2}:{h * 2}:force_original_aspect_ratio=increase,crop={w * 2}:{h * 2},"
              f"zoompan=z='1+0.07*on/{frames}':x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)':d=1:s={w}x{h}:fps={fps},"
              f"eq=brightness=-0.06:saturation=1.12,vignette=angle=PI/3.6,format=rgba[bg];"
              f"gradients=s={w}x{h}:r={fps}:d={d}:c0=0x00000000:c1=0x000000E6:nb_colors=2"
              f":x0=0:y0={int(h * .30)}:x1=0:y1={h},format=rgba[shade];"
              f"[bg][shade]overlay=format=auto")
    else:
        inputs = ["-f", "lavfi", "-i", f"color=c=0x0C0A15:s={w}x{h}:r={fps}:d={d}"]
        bg = "[0:v]null"
    color = {"VICTORY": "0x5BD67A", "DEFEAT": "0xFF6B6B"}.get(texts["result"], "0xC7C7CC")
    x = w // 14
    name_size, small = min(h // 7, w // 8), min(h // 28, w // 24)  # min(): portrait frames are narrow
    name_y = h - h // 4 - name_size
    bar_y = name_y + int(name_size * 1.12)
    sub_y = bar_y + h // 30
    result_y = name_y - small - h // 40
    extra = ""
    if texts["mode"]:  # game mode, quietly above the result
        extra += (f"drawtext=fontfile='{_filter_path(FONT_BOLD)}':textfile='{tf('mode')}':fontcolor=0xFFFFFF@0.72"
                  f":fontsize={small}:x={x}:y={result_y - int(small * 1.45)}:alpha='min(1,max(0,(t-0.1)/0.4))',")
    if texts["rank"]:  # rank in its tier's color, under the KDA / date line
        tc = TIER_COLORS.get(intro.get("tier", "").upper(), "0xE5E5EA")
        extra += (f"drawtext=fontfile='{_filter_path(FONT_BOLD)}':textfile='{tf('rank')}':fontcolor={tc}"
                  f":fontsize={int(small * 1.2)}:x={x}:y={sub_y + int(small * 1.7)}:alpha='min(1,max(0,(t-0.65)/0.4))'"
                  f":shadowcolor=black@0.5:shadowx=0:shadowy=2,")
    chain = (
        f"{bg},"
        f"drawtext=fontfile='{_filter_path(FONT_BOLD)}':textfile='{tf('result')}':fontcolor={color}"
        f":fontsize={small}:x={x}:y={result_y}:alpha='min(1,max(0,(t-0.15)/0.4))',"
        f"{extra}"
        f"drawtext=fontfile='{_filter_path(FONT_BOLD)}':textfile='{tf('name')}':fontcolor=white"
        f":fontsize={name_size}:x='{x}-(1-min(1,t/0.6))*{w // 40}':y={name_y}:alpha='min(1,t/0.5)'"
        f":shadowcolor=black@0.5:shadowx=0:shadowy={max(2, h // 300)},"
        f"drawbox=x={x}:y={bar_y}:w='{w // 6}*min(1,max(0,(t-0.3)/0.5))':h={max(4, h // 150)}:color=0xEC4899:t=fill,"
        f"drawtext=fontfile='{_filter_path(FONT)}':textfile='{tf('sub')}':fontcolor=0xE5E5EA"
        f":fontsize={small}:x={x}:y={sub_y}:alpha='min(1,max(0,(t-0.5)/0.4))',"
        f"fade=t=in:st=0:d=0.35,fade=t=out:st={d - 0.5}:d=0.5,format=yuv420p,setsar=1")
    return inputs, chain


def game_loudness(ffmpeg: str, clips: list) -> float | None:
    """Average loudness (dBFS, RMS) of the game sound in these (path, start, length) ranges."""
    power = seconds = 0.0
    for path, start, length in clips:
        args = [ffmpeg, "-hide_banner", "-nostats"]
        if start is not None:
            args += ["-ss", f"{start:.3f}", "-t", f"{length:.3f}"]
        err = run_quiet([*args, "-i", str(path), "-vn", "-af", "volumedetect", "-f", "null", "-"], timeout=120).stderr
        m = re.search(r"mean_volume: (-?[\d.]+) dB", err)
        if m and length:
            power += 10 ** (float(m[1]) / 10) * length
            seconds += length
    return 10 * math.log10(power / seconds) if seconds and power > 0 else None


# Music ducking: the game's sound (scaled so its average sits at -18 dB) pushes the
# music down when it gets 2 dB louder than usual -- kills, ults, fights.
DUCK_THRESHOLD, DUCK_RATIO = 0.16, 10


def _prejoin(cfg: CaptureConfig, clips: list, work: Path, info_of) -> Path | None:
    """Cut each (path, start, length) into a near-lossless temporary part of the same size, frame rate and
    sound (one ffmpeg at a time), then join them without re-encoding. Returns the joined file."""
    first = info_of(clips[0][0])
    w, h = first["w"] - first["w"] % 2, first["h"] - first["h"] % 2
    fit = f"scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1"
    parts = []
    for i, (clip, start, length) in enumerate(clips):
        info = info_of(clip)
        dur = length if length is not None else info["duration"]
        part = work / f"part-{i:03d}.mp4"
        args = [cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-threads", "2"]
        if start is not None:
            args += ["-ss", f"{start:.3f}"]
        args += ["-t", f"{dur:.3f}", "-i", str(clip)]
        if not info["audio"]:
            args += ["-f", "lavfi", "-t", f"{dur:.3f}", "-i", "anullsrc=r=48000:cl=stereo"]
        args += ["-map", "0:v:0", "-map", "0:a:0" if info["audio"] else "1:a:0",
                 "-vf", f"{fit},fps={cfg.fps},format=yuv420p", "-af", "aresample=48000,aformat=channel_layouts=stereo",
                 "-c:v", "libx264", "-preset", "ultrafast", "-crf", "12", "-threads", "4",
                 "-c:a", "aac", "-b:a", "256k", "-shortest", str(part)]
        if run_quiet(args, timeout=600).returncode != 0 or not part.exists():
            return None
        parts.append(part)
    joined = work / "joined.mp4"
    lst = work / "parts.txt"
    lst.write_text("".join(f"file '{p.as_posix()}'\n" for p in parts), encoding="utf-8")
    r = run_quiet([cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0",
                   "-i", str(lst), "-c", "copy", str(joined)], timeout=600)
    lst.unlink(missing_ok=True)
    return joined if r.returncode == 0 and joined.exists() else None


def build_reel(cfg: CaptureConfig, clips: list, out: Path, work: Path,
               intro: dict | tuple | None = None, music: dict | None = None,
               vertical: float | None = None) -> bool:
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

    if len(clips) > 2:
        # One play at a time: each is cut into a temporary file of the same size, rate and sound, and
        # those are joined without re-encoding, so the final pass has one video input instead of one per
        # play (ffmpeg's memory no longer grows with the number of plays: 15 plays measured 592 MB).
        joined = _prejoin(cfg, clips, work, info_of)
        if not joined:
            return False
        try:
            return build_reel(cfg, [joined], out, work, intro, music, vertical)
        finally:
            for f in work.glob("part-*.mp4"):
                f.unlink(missing_ok=True)
            joined.unlink(missing_ok=True)

    first = info_of(clips[0][0])
    w, h = first["w"] - first["w"] % 2, first["h"] - first["h"] % 2
    if vertical is not None:  # 9:16 for TikTok / Shorts / Reels, cropped around `vertical` (0..1 across)
        w, h = 1080, 1920
        focus = min(1.0, max(0.0, float(vertical)))
        cw = "min(iw\\,ih*9/16)"
        fit = f"crop={cw}:ih:max(0\\,min(iw-{cw}\\,iw*{focus:.4f}-{cw}/2)):0,scale={w}:{h}"
    else:
        fit = f"scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"
    fps = cfg.fps
    args = [cfg.ffmpeg, "-hide_banner", "-loglevel", "error", "-y"]
    chains, labels, n = [], [], 0

    if intro:
        if isinstance(intro, tuple):
            intro = {"name": intro[0], "sub": intro[1]}
        inputs, chain = _title_card(intro, w, h, fps, work)
        args += [*inputs, "-f", "lavfi", "-t", f"{CARD_SECONDS}", "-i", "anullsrc=r=48000:cl=stereo"]
        chains.append(f"{chain}[v{n}]")
        chains.append(f"[1:a]anull[a{n}]")
        labels.append(f"[v{n}][a{n}]")
        n += 1

    base = 2 if intro else 0
    for i, (clip, start, length) in enumerate(clips):
        info = info_of(clip)
        idx = base + i
        if start is not None:
            args += ["-ss", f"{start:.3f}", "-t", f"{length:.3f}"]
        # every play is its own input (its own decoder): 1 thread each, or 10 plays of a 1080p
        # game would hold ~1 GB of decoder frames between them (measured: 932 MB -> under 500 MB)
        args += ["-threads", "1", "-i", str(clip)]
        chains.append(f"[{idx}:v]{fit},setsar=1,fps={fps},format=yuv420p[v{n}]")
        if info["audio"]:
            chains.append(f"[{idx}:a]aresample=48000,aformat=channel_layouts=stereo[a{n}]")
        else:
            chains.append(f"anullsrc=r=48000:cl=stereo,atrim=0:{(length or info['duration']):.3f}[a{n}]")
        labels.append(f"[v{n}][a{n}]")
        n += 1

    graph = ";".join(chains) + ";" + "".join(labels) + f"concat=n={n}:v=1:a=1[v][mix]"
    total = (CARD_SECONDS if intro else 0) + sum(
        length if length is not None else info_of(clip)["duration"] for clip, _, length in clips)
    if music and Path(music["path"]).exists():
        # The track loops under the video, fades in and out, with the game sound under it.
        # "start" skips into the song (to land its drop on a play); "at" is when in the
        # video the music comes in.
        m_idx = args.count("-i")
        args += ["-stream_loop", "-1", "-i", str(music["path"])]
        mv = max(0.0, min(1.5, float(music.get("volume", 0.6))))
        gv = max(0.0, min(1.5, float(music.get("game", 1.0))))
        skip = max(0.0, float(music.get("start", 0) or 0))
        at = max(0.0, min(max(0.0, total - 0.5), float(music.get("at", 0) or 0)))
        # starting mid-song (on a drop) only gets a short fade, so the hit still lands
        delay = f"adelay=delays={int(at * 1000)}:all=1," if at > 0 else ""
        graph += (f";[{m_idx}:a]aresample=48000,aformat=channel_layouts=stereo,"
                  f"atrim=start={skip:.3f}:duration={total - at:.3f},asetpts=N/SR/TB,afade=t=in:d={0.3 if skip else 1},{delay}"
                  f"afade=t=out:st={max(0, total - 2.5):.3f}:d=2.5,volume={mv:.2f}[mus];")
        loud = game_loudness(cfg.ffmpeg, clips) if music.get("duck") else None
        if loud is not None and loud > -80:
            key = 10 ** ((-18 - loud) / 20)
            graph += (f"[mix]asplit=2[g0][gk];[g0]volume={gv:.2f}[game];[gk]volume={key:.3f}[key];"
                      f"[mus][key]sidechaincompress=threshold={DUCK_THRESHOLD}:ratio={DUCK_RATIO}"
                      f":attack=15:release=450:detection=rms[musd];"
                      f"[game][musd]amix=inputs=2:duration=first:normalize=0[mixed]")
        else:
            graph += f"[mix]volume={gv:.2f}[game];[game][mus]amix=inputs=2:duration=first:normalize=0[mixed]"
        last = "mixed"
    else:
        last = "mix"
    # Even out the loudness: League is often recorded quietly, and a quiet track
    # turned up by the viewer sounds harsh. Normalize to a steady streaming level.
    graph += f";[{last}]loudnorm=I=-16:TP=-1.5:LRA=11,aresample=48000[a]"
    (work / "reel_graph.txt").write_text(graph, encoding="utf-8")
    return _run([*args, "-filter_complex_threads", "2", "-/filter_complex", str(work / "reel_graph.txt"),
                 "-map", "[v]", "-map", "[a]", *_export_args(cfg, w, h), "-c:a", "aac", "-b:a", "192k",
                 "-movflags", "+faststart", str(out)], out)
