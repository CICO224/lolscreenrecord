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
import re
import threading
import time
from pathlib import Path

from .audio import LoopbackStream
from .ffmpeg import CaptureConfig, FFmpegProcess, run_quiet

log = logging.getLogger(__name__)


class CaptureSession:
    def __init__(self, cfg: CaptureConfig, work_dir: Path, ring_seconds: int | None,
                 game_audio: bool = True, microphone: str | None = None,
                 audio_pid: int | None = None, game_volume: int = 100):
        self.cfg = cfg
        self.game_volume = max(10, min(400, int(game_volume)))  # % of the game's own level
        self.work_dir = work_dir
        self.ring_seconds = ring_seconds  # None = keep everything (full game)
        self.game_audio = game_audio
        self.audio_pid = audio_pid  # record only this process's sound (None = everything)
        self.audio_scope: str | None = None  # "game" / "system" once started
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
        self.audio_scope = None
        if self.game_audio:
            # Prefer the game's own audio; fall back to everything you hear.
            for pid in ([self.audio_pid, None] if self.audio_pid else [None]):
                try:
                    self.loopback = LoopbackStream(pid=pid)
                    self.loopback.open()
                    inputs += self.loopback.ffmpeg_input_args()
                    audio_inputs += 1
                    self.audio_scope = "game" if pid else "system"
                    break
                except (RuntimeError, OSError) as exc:
                    self.loopback = None
                    self.audio_note = str(exc)
                    log.warning("audio (pid=%s): %s", pid, exc)
            if self.audio_scope == "system" and self.audio_pid:
                self.audio_note = "Couldn't isolate League audio — recording all sounds"
        if self.microphone:
            inputs += ["-f", "dshow", "-audio_buffer_size", "50", "-i", f"audio={self.microphone}"]
            audio_inputs += 1

        # game audio volume (boost or cut), with a limiter so boosted sound never distorts
        gain = self.game_volume / 100
        game_chain = f"volume={gain:.2f}" + (",alimiter=limit=0.97:level=false" if gain > 1 else "")
        maps = ["-map", "0:v"]
        if audio_inputs == 1 and self.audio_scope and gain != 1:
            maps = ["-filter_complex", f"[1:a]{game_chain}[a]", "-map", "0:v", "-map", "[a]"]
        elif audio_inputs == 1:
            maps += ["-map", "1:a"]
        elif audio_inputs == 2:
            maps = ["-filter_complex",
                    f"[1:a]{game_chain}[g];[g][2:a]amix=inputs=2:duration=first:dropout_transition=0:normalize=0[a]",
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

    def _segments(self) -> list[tuple[float, Path]]:
        """(end time, path) of every written segment, oldest first."""
        segs = []
        for p in self.work_dir.glob("seg*.ts"):
            try:
                st = p.stat()
            except OSError:
                continue
            if st.st_size:
                segs.append((st.st_mtime, p))
        return sorted(segs)

    def save_range(self, out: Path, start: float, end: float) -> float | None:
        """Save the wall-clock range [start, end]. Returns the clip's actual
        (segment-aligned) start time, or None on failure."""
        with self._lock:
            segs = [(t, p) for t, p in self._segments()
                    if t >= start and t - self.seg_seconds <= end + 0.5]
            if not segs or not concat(self.cfg.ffmpeg, [p for _, p in segs], out, self.work_dir):
                return None
            return segs[0][0] - self.seg_seconds

    def save_full(self, out: Path) -> bool:
        """Join every segment (call after stop())."""
        segs = [p for _, p in self._segments()]
        ok = bool(segs) and concat(self.cfg.ffmpeg, segs, out, self.work_dir)
        if ok:
            for p in segs:
                try:
                    p.unlink(missing_ok=True)
                except OSError:
                    pass  # still locked; the folder is cleaned up next start
        return ok


def concat(ffmpeg: str, files: list[Path], out: Path, tmp_dir: Path) -> bool:
    """Join files that share one encoding into `out`, without re-encoding."""
    tmp_dir.mkdir(parents=True, exist_ok=True)
    lst = tmp_dir / f"concat_{threading.get_ident()}.txt"
    lst.write_text("".join("file '" + p.resolve().as_posix().replace("'", "'\\''") + "'\n"
                           for p in files), encoding="utf-8")
    tmp = out.with_suffix(".part.mp4")
    r = run_quiet([ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
                   "-f", "concat", "-safe", "0", "-i", str(lst),
                   "-c", "copy", "-movflags", "+faststart", str(tmp)], timeout=600)
    lst.unlink(missing_ok=True)
    if r.returncode != 0 or not tmp.exists():
        log.error("concat failed: %s", r.stderr.strip()[-400:])
        tmp.unlink(missing_ok=True)
        return False
    tmp.replace(out)
    return True


def make_thumbnail(ffmpeg: str, video: Path, thumb: Path, at: float) -> None:
    thumb.parent.mkdir(parents=True, exist_ok=True)
    run_quiet([ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-ss", f"{max(0, at):.2f}",
               "-i", str(video), "-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "5", str(thumb)],
              timeout=30)


def probe_duration(ffmpeg: str, video: Path) -> float:
    """Read the duration from ffmpeg's own banner (no ffprobe needed)."""
    try:
        r = run_quiet([ffmpeg, "-hide_banner", "-i", str(video)], timeout=15)
    except OSError:
        return 0.0
    m = re.search(r"Duration: (\d+):(\d+):(\d+(?:\.\d+)?)", r.stderr)
    return int(m[1]) * 3600 + int(m[2]) * 60 + float(m[3]) if m else 0.0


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

    def meta(self, name: str) -> dict:
        with self._lock:
            return dict(self._load().get(Path(name).name, {}))

    def set_meta(self, name: str, **changes) -> None:
        with self._lock:
            data = self._load()
            data.setdefault(Path(name).name, {}).update(changes)
            self._save(data)

    # -- matches ----------------------------------------------------------------
    SIDECAR = ".clipco.json"

    def set_game(self, key: str, **info) -> None:
        with self._lock:
            data = self._load()
            game = data.setdefault("_games", {}).setdefault(key, {})
            game.update(info)
            self._save(data)
            self._write_sidecar(key, game)

    def _write_sidecar(self, key: str, game: dict) -> None:
        """Keep each match (stats, scoreboard, moments) in a JSON file next to its
        full-game video, so it survives without the library index and moves with it."""
        if not game.get("video"):
            return
        path = self.folder / (Path(game["video"]).stem + self.SIDECAR)
        try:
            tmp = path.with_suffix(".tmp")
            tmp.write_text(json.dumps({"clipco": 1, "key": key, "game": game}, indent=1), encoding="utf-8")
            tmp.replace(path)
        except OSError:
            log.warning("couldn't write %s", path.name)

    def import_sidecars(self) -> int:
        """Bring back matches whose JSON files exist but aren't in the index."""
        added = 0
        with self._lock:
            data = self._load()
            games = data.setdefault("_games", {})
            for f in self.folder.glob("*" + self.SIDECAR):
                try:
                    side = json.loads(f.read_text(encoding="utf-8"))
                except (OSError, ValueError):
                    continue
                key, game = side.get("key"), side.get("game")
                if not key or not isinstance(game, dict) or key in games:
                    continue
                if game.get("video") and not (self.folder / game["video"]).exists():
                    continue
                games[key] = game
                video = game.get("video")
                if video and video not in data:
                    data[video] = {"created": game.get("started", time.time()), "title": "Full game",
                                   "kind": "game", "champion": game.get("champion"), "game": key}
                added += 1
            if added:
                self._save(data)
        return added

    def upgrade_old_games(self) -> int:
        """Matches recorded before the editor existed: link their full-game video and
        turn their individual clips into moments on its timeline."""
        changed = 0
        with self._lock:
            data = self._load()
            games = data.get("_games", {})
            for key, g in games.items():
                if not isinstance(g, dict) or g.get("video") or g.get("discarded"):
                    continue
                full = next((n for n, m in data.items() if isinstance(m, dict) and m.get("game") == key
                             and m.get("kind") == "game" and (self.folder / n).exists()), None)
                if not full:
                    continue
                g["video"] = full
                # the recording starts about when the game was detected
                g.setdefault("video_t0", g.get("started") or data[full].get("created", 0) - data[full].get("duration", 0))
                if not g.get("moments"):
                    moments = []
                    for n, m in data.items():
                        if not isinstance(m, dict) or m.get("game") != key or m.get("kind") in ("game", "reel"):
                            continue
                        end = m.get("created", 0) - 2  # clips are saved a moment after they end
                        start = end - (m.get("duration") or 20)
                        moments.append({"id": n[:10], "start": start, "end": end, "key": end - 5,
                                        "title": m.get("title", "Moment"), "kind": m.get("kind", "kill"),
                                        "kinds": [m.get("kind", "kill")], "score": m.get("score"),
                                        "tags": m.get("tags", []), "game_time": m.get("game_time"),
                                        "picked": False, "imported": True})
                    g["moments"] = sorted(moments, key=lambda x: x["start"])
                self._write_sidecar(key, g)
                changed += 1
            if changed:
                self._save(data)
        return changed

    def add_game_point(self, key: str, point: dict) -> None:
        """Append a KDA/CS sample to a match's timeline (for the trend chart)."""
        with self._lock:
            data = self._load()
            g = data.setdefault("_games", {}).setdefault(key, {})
            tl = g.setdefault("timeline", [])
            if not tl or tl[-1].get("t") != point.get("t"):
                tl.append(point)
            self._save(data)

    def games_all(self) -> list[dict]:
        """Every match record, including ones without clips (e.g. discarded)."""
        with self._lock:
            games = self._load().get("_games", {})
        return [{"key": k, **v} for k, v in games.items() if isinstance(v, dict)]

    def games(self) -> list[dict]:
        """Matches (newest first) with the ids of their clips."""
        clips = self.items()
        with self._lock:
            games = self._load().get("_games", {})
        # the event logs are big and only Review/the editor's markers need them (/api/review)
        games = {k: {f: x for f, x in v.items() if f not in ("events", "events_client")}
                 for k, v in games.items() if isinstance(v, dict)}
        out = []
        for key, info in games.items():
            ids = [c["id"] for c in clips if c.get("game") == key]
            if info.get("edit_of"):  # a single clip opened in the editor
                if info.get("video") and (self.folder / info["video"]).exists():
                    out.append({"key": key, **info, "clips": []})
                continue
            if ids or info.get("board") or info.get("kills") is not None:  # stats stay after discarding
                if not info.get("started"):  # older records: the key is the start time
                    try:
                        info = {**info, "started": time.mktime(time.strptime(key[:15], "%Y%m%d-%H%M%S"))}
                    except ValueError:
                        pass
                out.append({"key": key, **info, "clips": ids})
        out.sort(key=lambda g: g.get("started", 0), reverse=True)
        return out

    def items(self) -> list[dict]:
        with self._lock:
            data = self._load()
            games = data.get("_games", {})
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
                    "score": m.get("score"),
                    "tags": m.get("tags", []),
                    "created": m.get("created", st.st_mtime),
                    "size": st.st_size,
                    "thumb": (self.thumbs / f"{p.stem}.jpg").exists(),
                    "fav": bool(m.get("fav")),
                    "game": m.get("game"),
                    "game_time": m.get("game_time"),
                    "folder": m.get("folder") or "",
                    "made": m.get("made") or "",  # "editor" for highlight videos made in the editor
                    "match_started": (games.get(m.get("game")) or {}).get("started"),
                })
            out.sort(key=lambda x: x["created"], reverse=True)
            return out

    def path(self, name: str) -> Path | None:
        """A video in the clips folder by file name; never a folder or anything outside it."""
        n = Path(str(name)).name
        if n in ("", ".", ".."):
            return None
        p = self.folder / n
        return p if p.parent == self.folder and p.is_file() else None

    def delete(self, name: str) -> None:
        n = Path(str(name)).name
        if n in ("", ".", ".."):
            return
        with self._lock:
            p = self.folder / n
            if p.is_file():  # (an entry whose video is already gone is still removed below)
                p.unlink()
            (self.thumbs / f"{p.stem}.jpg").unlink(missing_ok=True)
            (self.folder / (p.stem + self.SIDECAR)).unlink(missing_ok=True)
            data = self._load()
            data.pop(p.name, None)
            self._save(data)

    # -- folders (only in CLIPCO: the files stay where they are) -------------------
    def folders(self) -> list[str]:
        with self._lock:
            return list(self._load().get("_folders", []))

    def edit_folder(self, action: str, name: str, new: str = "") -> bool:
        name, new = name.strip()[:40], new.strip()[:40]
        with self._lock:
            data = self._load()
            folders = data.setdefault("_folders", [])
            if action == "add":
                if not name or name.casefold() in (f.casefold() for f in folders):
                    return False
                folders.append(name)
            elif action == "rename":
                if name not in folders or not new or new.casefold() in (
                        f.casefold() for f in folders if f != name):
                    return False
                folders[folders.index(name)] = new
                for m in data.values():
                    if isinstance(m, dict) and m.get("folder") == name:
                        m["folder"] = new
            elif action == "delete":  # its clips go back to "no folder"
                if name not in folders:
                    return False
                folders.remove(name)
                for m in data.values():
                    if isinstance(m, dict) and m.get("folder") == name:
                        m.pop("folder", None)
            else:
                return False
            self._save(data)
            return True

    def set_folder(self, names: list[str], folder: str) -> bool:
        with self._lock:
            data = self._load()
            if folder and folder not in data.get("_folders", []):
                return False
            for n in names:
                n = Path(n).name
                if not (self.folder / n).exists():
                    continue
                if folder:
                    data.setdefault(n, {})["folder"] = folder
                elif isinstance(data.get(n), dict):
                    data[n].pop("folder", None)
            self._save(data)
            return True

    def rename(self, name: str, title: str) -> None:
        with self._lock:
            data = self._load()
            data.setdefault(Path(name).name, {})["title"] = title.strip()[:120]
            self._save(data)

    def move_to(self, target: Path) -> int:
        """Move every video, thumbnail, export and the index into `target`
        (merging with anything already there). Returns how many videos moved."""
        import shutil
        target.mkdir(parents=True, exist_ok=True)
        moved = 0
        with self._lock:
            data = self._load()
            try:
                other = json.loads((target / ".library.json").read_text(encoding="utf-8"))
            except (OSError, ValueError):
                other = {}
            games = {**other.get("_games", {}), **data.get("_games", {})}
            merged = {**other, **data, "_games": games}
            for p in list(self.folder.glob("*.mp4")) + list(self.folder.glob("*" + self.SIDECAR)):
                dest = target / p.name
                if dest.exists():
                    continue
                shutil.move(str(p), str(dest))
                moved += 1
            for sub in (".thumbs", "Exports"):
                src = self.folder / sub
                if src.is_dir():
                    (target / sub).mkdir(exist_ok=True)
                    for f in src.iterdir():
                        if not (target / sub / f.name).exists():
                            shutil.move(str(f), str(target / sub / f.name))
            (target / ".library.json").write_text(json.dumps(merged, indent=1), encoding="utf-8")
            self.index_path.unlink(missing_ok=True)
            for sub in (".thumbs", "Exports"):
                try:
                    (self.folder / sub).rmdir()
                except OSError:
                    pass
        return moved

    def _favorites(self) -> set[str]:
        with self._lock:
            return {k for k, v in self._load().items() if isinstance(v, dict) and v.get("fav")}

    def _videos(self) -> list[Path]:
        return sorted((p for p in self.folder.glob("*.mp4") if not p.name.endswith(".part.mp4")),
                      key=lambda p: p.stat().st_mtime)

    def over_limit(self, max_bytes: int) -> int:
        """How many bytes the videos are over the limit (0 when they fit or there's no limit)."""
        if max_bytes <= 0:
            return 0
        return max(0, sum(p.stat().st_size for p in self._videos()) - max_bytes)

    def enforce_limit(self, max_bytes: int, order: str = "oldest", clips_only: bool = False,
                      keep: set[str] | None = None) -> int:
        """Delete non-favorite videos until the folder fits in max_bytes: oldest or biggest
        first, optionally only clips (never full games or reels). Videos in `keep` stay.
        Returns how many bytes are still over the limit."""
        if max_bytes <= 0:
            return 0
        favs, keep = self._favorites(), keep or set()
        files = self._videos()
        total = sum(p.stat().st_size for p in files)
        with self._lock:
            data = self._load()
        kind = lambda p: (data.get(p.name) or {}).get("kind", "clip")  # noqa: E731
        victims = [p for p in files if p.name not in favs and p.name not in keep
                   and not (clips_only and kind(p) in ("game", "reel"))]
        if order == "biggest":
            victims.sort(key=lambda p: p.stat().st_size, reverse=True)
        for victim in victims:
            if total <= max_bytes:
                break
            total -= victim.stat().st_size
            log.info("storage limit: deleting %s", victim.name)
            self.delete(victim.name)
        return max(0, total - max_bytes)

    def delete_older_than(self, days: int) -> int:
        """Delete non-favorite videos older than `days`. Returns how many."""
        if days <= 0:
            return 0
        cutoff = time.time() - days * 86400
        favs = self._favorites()
        old = [p for p in self._videos() if p.stat().st_mtime < cutoff and p.name not in favs]
        for p in old:
            log.info("auto-cleanup: deleting %s", p.name)
            self.delete(p.name)
        return len(old)
